//! 串口后端（serialport crate）：枚举 / 打开 / 读线程 / 写 / DTR-RTS 复位 / 关闭。
//! 读线程按行切分后通过 Tauri 事件发给前端：
//!   - `serial-line`   { lv, msg }
//!   - `serial-closed` 错误文本

use crate::cmdgen;
use serde::Serialize;
use serialport::{SerialPort, SerialPortType};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortInfo {
    pub path: String,
    pub kind: String,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub serial_number: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialLine {
    pub lv: String,
    pub msg: String,
}

pub fn list_ports() -> Result<Vec<PortInfo>, String> {
    let ports = serialport::available_ports().map_err(|e| format!("枚举串口失败: {e}"))?;
    let mapped: Vec<PortInfo> = ports
        .into_iter()
        .map(|p| match p.port_type {
            SerialPortType::UsbPort(u) => PortInfo {
                path: p.port_name,
                kind: "usb".to_string(),
                vid: Some(u.vid),
                pid: Some(u.pid),
                serial_number: u.serial_number,
                manufacturer: u.manufacturer,
                product: u.product,
            },
            SerialPortType::PciPort => PortInfo {
                path: p.port_name,
                kind: "pci".to_string(),
                vid: None,
                pid: None,
                serial_number: None,
                manufacturer: None,
                product: None,
            },
            SerialPortType::BluetoothPort => PortInfo {
                path: p.port_name,
                kind: "bluetooth".to_string(),
                vid: None,
                pid: None,
                serial_number: None,
                manufacturer: None,
                product: None,
            },
            SerialPortType::Unknown => PortInfo {
                path: p.port_name,
                kind: "unknown".to_string(),
                vid: None,
                pid: None,
                serial_number: None,
                manufacturer: None,
                product: None,
            },
        })
        .collect();
    Ok(filter_ports(mapped))
}

/// 过滤 macOS 系统虚拟端口并排序：
/// - 去掉 `*debug-console` 与 `*Bluetooth-Incoming-Port`（非外设串口）
/// - macOS 上同一串口同时出现 `/dev/cu.X` 与 `/dev/tty.X`，只留 cu（call-out，读写用）
/// - USB 设备排最前，其次蓝牙，最后其它；同档按路径排序
pub fn filter_ports(ports: Vec<PortInfo>) -> Vec<PortInfo> {
    let paths: std::collections::HashSet<String> = ports.iter().map(|p| p.path.clone()).collect();
    let mut out: Vec<PortInfo> = ports
        .into_iter()
        .filter(|p| {
            let path = p.path.as_str();
            if path.ends_with("debug-console") || path.ends_with("Bluetooth-Incoming-Port") {
                return false;
            }
            if let Some(rest) = path.strip_prefix("/dev/tty.") {
                if paths.contains(&format!("/dev/cu.{rest}")) {
                    return false;
                }
            }
            true
        })
        .collect();
    let rank = |k: &str| match k {
        "usb" => 0,
        "bluetooth" => 1,
        _ => 2,
    };
    out.sort_by(|a, b| rank(&a.kind).cmp(&rank(&b.kind)).then_with(|| a.path.cmp(&b.path)));
    out
}

struct ActivePort {
    port: Arc<Mutex<Box<dyn SerialPort>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    path: String,
}

#[derive(Default)]
pub struct SerialState {
    inner: Mutex<Option<ActivePort>>,
}

impl SerialState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<ActivePort>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 去掉 ANSI 转义序列（ESP-IDF 彩色日志里的 `\x1b[0;31m` 等），只留可读文本。
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                // CSI：参数字节 0x30..=0x3F，中间字节 0x20..=0x2F，终止字节 0x40..=0x7E
                for c2 in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c2) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// 取出完整行（按 \n 切分，去 \r，去 ANSI 颜色码，空行丢弃），剩余半行留在 acc 里。
fn drain_lines(acc: &mut Vec<u8>) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(pos) = acc.iter().position(|&b| b == b'\n') {
        let mut line: Vec<u8> = acc.drain(..=pos).collect();
        line.pop(); // \n
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        let s = strip_ansi(&String::from_utf8_lossy(&line));
        if !s.is_empty() {
            out.push(s);
        }
    }
    out
}

fn emit_line(app: &AppHandle, msg: &str) {
    if msg.is_empty() {
        return;
    }
    let lv = cmdgen::classify_line(msg).to_string();
    let _ = app.emit(
        "serial-line",
        SerialLine {
            lv,
            msg: msg.to_string(),
        },
    );
}

pub fn open(
    state: &SerialState,
    app: &AppHandle,
    path: &str,
    baud_rate: u32,
) -> Result<(), String> {
    close(state)?;

    let port = serialport::new(path, baud_rate)
        .timeout(Duration::from_millis(100))
        .open()
        .map_err(|e| format!("打开 {path} 失败: {e}"))?;
    let mut reader = port
        .try_clone()
        .map_err(|e| format!("复制串口句柄失败: {e}"))?;

    let port = Arc::new(Mutex::new(port));
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let app_handle = app.clone();

    let handle = std::thread::spawn(move || {
        let mut acc: Vec<u8> = Vec::new();
        let mut last_data = Instant::now();
        let mut buf = [0u8; 4096];
        loop {
            if stop_thread.load(Ordering::Relaxed) {
                break;
            }
            match reader.read(&mut buf) {
                Ok(0) => continue,
                Ok(n) => {
                    acc.extend_from_slice(&buf[..n]);
                    last_data = Instant::now();
                    for line in drain_lines(&mut acc) {
                        emit_line(&app_handle, &line);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                    // 300ms 没有新字节：把残留半行当一行刷出去
                    if !acc.is_empty() && last_data.elapsed() > Duration::from_millis(300) {
                        let mut line = std::mem::take(&mut acc);
                        if line.last() == Some(&b'\r') {
                            line.pop();
                        }
                        let s = String::from_utf8_lossy(&line).into_owned();
                        emit_line(&app_handle, &s);
                    }
                }
                Err(e) => {
                    if !stop_thread.load(Ordering::Relaxed) {
                        let _ = app_handle.emit("serial-closed", format!("串口中断: {e}"));
                    }
                    break;
                }
            }
        }
    });

    let mut guard = state.lock();
    *guard = Some(ActivePort {
        port,
        stop,
        handle: Some(handle),
        path: path.to_string(),
    });
    Ok(())
}

pub fn close(state: &SerialState) -> Result<(), String> {
    let active = state.lock().take();
    if let Some(mut a) = active {
        a.stop.store(true, Ordering::Relaxed);
        if let Some(h) = a.handle.take() {
            let _ = h.join();
        }
        let _ = &a.path;
    }
    Ok(())
}

pub fn is_open(state: &SerialState) -> bool {
    state.lock().is_some()
}

pub fn write(state: &SerialState, data: &[u8]) -> Result<(), String> {
    let guard = state.lock();
    let active = guard.as_ref().ok_or_else(|| "未连接串口".to_string())?;
    let mut port = active
        .port
        .lock()
        .map_err(|_| "串口句柄锁失败".to_string())?;
    port.write_all(data).map_err(|e| format!("写入失败: {e}"))?;
    port.flush().map_err(|e| format!("flush 失败: {e}"))?;
    Ok(())
}

pub fn set_signals(state: &SerialState, dtr: bool, rts: bool) -> Result<(), String> {
    let guard = state.lock();
    let active = guard.as_ref().ok_or_else(|| "未连接串口".to_string())?;
    let mut port = active
        .port
        .lock()
        .map_err(|_| "串口句柄锁失败".to_string())?;
    port.write_data_terminal_ready(dtr)
        .map_err(|e| format!("设置 DTR 失败: {e}"))?;
    port.write_request_to_send(rts)
        .map_err(|e| format!("设置 RTS 失败: {e}"))?;
    Ok(())
}

/// 复位序列（实机 ESP32-C3 验证）：
///   DTR=false + RTS=false → 150ms → RTS=true（EN 拉低）→ 100ms → RTS=false（EN 释放，正常启动）
/// 全程保持 DTR=false，让 GPIO9(BOOT) 为高，避免复位后落进 ROM 下载模式（那样串口不会打印启动日志）。
pub fn reset(state: &SerialState) -> Result<(), String> {
    let port_arc = {
        let guard = state.lock();
        guard
            .as_ref()
            .ok_or_else(|| "未连接串口".to_string())?
            .port
            .clone()
    };
    {
        let mut p = port_arc.lock().map_err(|_| "串口句柄锁失败".to_string())?;
        p.write_data_terminal_ready(false)
            .map_err(|e| format!("设置 DTR 失败: {e}"))?;
        p.write_request_to_send(false)
            .map_err(|e| format!("设置 RTS 失败: {e}"))?;
    }
    std::thread::sleep(Duration::from_millis(150));
    {
        let mut p = port_arc.lock().map_err(|_| "串口句柄锁失败".to_string())?;
        p.write_request_to_send(true)
            .map_err(|e| format!("设置 RTS 失败: {e}"))?;
    }
    std::thread::sleep(Duration::from_millis(100));
    {
        let mut p = port_arc.lock().map_err(|_| "串口句柄锁失败".to_string())?;
        p.write_request_to_send(false)
            .map_err(|e| format!("设置 RTS 失败: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drain_lines_splits_and_drops_empty() {
        let mut acc = b"abc\r\ndef\n\nxyz".to_vec();
        let lines = drain_lines(&mut acc);
        assert_eq!(lines, vec!["abc".to_string(), "def".to_string()]);
        assert_eq!(acc, b"xyz".to_vec());
        acc.extend_from_slice(b"\n");
        assert_eq!(drain_lines(&mut acc), vec!["xyz".to_string()]);
        assert!(acc.is_empty());
    }

    #[test]
    fn drain_lines_handles_invalid_utf8_lossy() {
        let mut acc = vec![0xff, 0xfe, b'\n'];
        let lines = drain_lines(&mut acc);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains('\u{fffd}'));
    }

    #[test]
    fn drain_lines_strips_ansi_color() {
        // 实机 ESP32-C3 启动日志里的颜色码
        let mut acc = b"\x1b[0;31mE (356) i2c: i2c_driver_delete(438): i2c driver install error\x1b[0m\r\n".to_vec();
        let lines = drain_lines(&mut acc);
        assert_eq!(
            lines,
            vec!["E (356) i2c: i2c_driver_delete(438): i2c driver install error".to_string()]
        );
        assert!(acc.is_empty());
    }

    #[test]
    fn strip_ansi_keeps_plain_text() {
        assert_eq!(strip_ansi("ESP-ROM:esp32c3-api1-20210207"), "ESP-ROM:esp32c3-api1-20210207");
        assert_eq!(strip_ansi("\x1b[1;32mOK\x1b[0m"), "OK");
    }

    fn pi(path: &str, kind: &str) -> PortInfo {
        PortInfo {
            path: path.to_string(),
            kind: kind.to_string(),
            vid: None,
            pid: None,
            serial_number: None,
            manufacturer: None,
            product: None,
        }
    }

    #[test]
    fn filter_ports_drops_virtual_and_tty_dupes_and_sorts_usb_first() {
        let ports = vec![
            pi("/dev/cu.debug-console", "pci"),
            pi("/dev/tty.debug-console", "pci"),
            pi("/dev/cu.Bluetooth-Incoming-Port", "pci"),
            pi("/dev/tty.Bluetooth-Incoming-Port", "pci"),
            pi("/dev/tty.usbmodem31201", "usb"),
            pi("/dev/cu.usbmodem31201", "usb"),
            pi("/dev/cu.usbserial-0001", "usb"),
            pi("/dev/tty.wchusbserial1230", "unknown"),
        ];
        let got: Vec<String> = filter_ports(ports).into_iter().map(|p| p.path).collect();
        assert_eq!(
            got,
            vec![
                "/dev/cu.usbmodem31201".to_string(),
                "/dev/cu.usbserial-0001".to_string(),
                "/dev/tty.wchusbserial1230".to_string(),
            ]
        );
    }

    #[test]
    fn filter_ports_keeps_lone_tty_when_no_cu_pair() {
        let got = filter_ports(vec![pi("/dev/ttyUSB0", "usb")]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "/dev/ttyUSB0");
    }
}
