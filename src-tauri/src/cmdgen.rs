//! esptool / OpenOCD / GDB 命令生成 + 日志级别分级。

use crate::chips;
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;

static RE_E_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bE \(").unwrap());
static RE_E_ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bERROR\b|E \(\d+\)").unwrap());
static RE_W_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bW \(").unwrap());
static RE_W_ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bWARN\w*\b").unwrap());
static RE_D_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bD \(").unwrap());
static RE_D_ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bDEBUG\b").unwrap());

/// 把一行 ESP-IDF 日志分成 E / W / I / D 四级。
pub fn classify_line(line: &str) -> &'static str {
    if RE_E_LINE.is_match(line) || RE_E_ANY.is_match(line) {
        "E"
    } else if RE_W_LINE.is_match(line) || RE_W_ANY.is_match(line) {
        "W"
    } else if RE_D_LINE.is_match(line) || RE_D_ANY.is_match(line) {
        "D"
    } else {
        "I"
    }
}

pub fn build_flash_cmd(
    port: &str,
    flash_mode: &str,
    flash_freq: &str,
    flash_size: &str,
    offset: &str,
    bin: &str,
) -> String {
    format!(
        "esptool --port {port} --before default_reset --after hard_reset write_flash \
         --flash_mode {flash_mode} --flash_freq {flash_freq} --flash_size {flash_size} \
         {offset} {bin}"
    )
}

pub fn build_read_cmd(port: &str, addr: &str, size: &str, out: &str) -> String {
    format!("esptool --port {port} read_flash {addr} {size} {out}")
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentCmds {
    pub chip_id: String,
    pub flash_id: String,
    pub read_mac: String,
    pub erase_flash: String,
    pub verify_flash: String,
}

pub fn build_ident_cmds(port: &str) -> IdentCmds {
    IdentCmds {
        chip_id: format!("esptool --port {port} chip_id"),
        flash_id: format!("esptool --port {port} flash_id"),
        read_mac: format!("esptool --port {port} read_mac"),
        erase_flash: format!("esptool --port {port} erase_flash"),
        verify_flash: format!(
            "esptool --port {port} verify_flash --diff=yes 0x20000 firmware.bin"
        ),
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JtagCmds {
    pub openocd: String,
    pub gdb: String,
    pub steps: Vec<Step>,
}

pub fn build_jtag_cmds(chip_key: &str, probe: &str) -> Result<JtagCmds, String> {
    let chip = chips::get(chip_key).ok_or_else(|| format!("未知芯片: {chip_key}"))?;
    let openocd = if probe == "builtin" {
        format!("openocd -f board/{}", chip.openocd)
    } else {
        format!(
            "openocd -f interface/ftdi/esp_ftdi.cfg -f target/{}",
            chip.openocd.replace("-builtin", "")
        )
    };
    let toolchain = match chip_key {
        "esp32s3" => "xtensa-esp32s3-elf-gdb",
        "esp32" => "xtensa-esp-elf-gdb",
        _ => "riscv32-esp-elf-gdb",
    };
    let gdb = format!(
        "{toolchain} build/firmware.elf -ex \"target remote :3333\" -ex \"monitor reset halt\" -ex \"break app_main\" -ex \"continue\""
    );
    let steps = vec![
        Step {
            title: "按住 BOOT".to_string(),
            detail: format!("GPIO{} 拉低进下载模式", chip.boot_pin),
        },
        Step {
            title: "点按 RESET / EN".to_string(),
            detail: "保持 BOOT 按住".to_string(),
        },
        Step {
            title: "松开 BOOT".to_string(),
            detail: "看到 ESP-ROM 标识即进入 Bootloader".to_string(),
        },
        Step {
            title: "Strapping 引脚".to_string(),
            detail: format!(
                "GPIO{}（上下电需注意电平）",
                chip.strapping
                    .iter()
                    .map(|g| g.to_string())
                    .collect::<Vec<_>>()
                    .join(" / GPIO")
            ),
        },
    ];
    Ok(JtagCmds {
        openocd,
        gdb,
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_matches_js_rules() {
        assert_eq!(classify_line("E (212) es8311: i2c read timeout"), "E");
        assert_eq!(classify_line("W (61) flash_read: fallback"), "W");
        assert_eq!(classify_line("I (28) boot: ESP-IDF"), "I");
        assert_eq!(classify_line("D (140) port_buttons: raw=1834"), "D");
        assert_eq!(classify_line("ERROR: something"), "E");
        assert_eq!(classify_line("WARNING: low heap"), "W");
        assert_eq!(classify_line("plain line"), "I");
    }

    #[test]
    fn flash_and_read_cmd_text() {
        let c = build_flash_cmd("/dev/cu.usbmodemXXXX", "dio", "80m", "8MB", "0x20000", "firmware.bin");
        assert_eq!(
            c,
            "esptool --port /dev/cu.usbmodemXXXX --before default_reset --after hard_reset write_flash --flash_mode dio --flash_freq 80m --flash_size 8MB 0x20000 firmware.bin"
        );
        assert_eq!(
            build_read_cmd("/dev/ttyUSB0", "0x0", "0x400000", "backup.bin"),
            "esptool --port /dev/ttyUSB0 read_flash 0x0 0x400000 backup.bin"
        );
        let id = build_ident_cmds("/dev/cu.usbmodem31201");
        assert_eq!(id.chip_id, "esptool --port /dev/cu.usbmodem31201 chip_id");
        assert_eq!(
            id.verify_flash,
            "esptool --port /dev/cu.usbmodem31201 verify_flash --diff=yes 0x20000 firmware.bin"
        );
    }

    #[test]
    fn jtag_cmds_per_chip_and_probe() {
        let c3 = build_jtag_cmds("esp32c3", "builtin").unwrap();
        assert_eq!(c3.openocd, "openocd -f board/esp32c3-builtin.cfg");
        assert!(c3.gdb.starts_with("riscv32-esp-elf-gdb build/firmware.elf"));
        assert_eq!(c3.steps.len(), 4);
        assert_eq!(c3.steps[0].detail, "GPIO9 拉低进下载模式");
        assert_eq!(c3.steps[3].detail, "GPIO2 / GPIO8 / GPIO9（上下电需注意电平）");

        let s3 = build_jtag_cmds("esp32s3", "espprog").unwrap();
        assert_eq!(
            s3.openocd,
            "openocd -f interface/ftdi/esp_ftdi.cfg -f target/esp32s3.cfg"
        );
        assert!(s3.gdb.starts_with("xtensa-esp32s3-elf-gdb"));

        let classic = build_jtag_cmds("esp32", "builtin").unwrap();
        assert_eq!(classic.openocd, "openocd -f board/esp32.cfg");
        assert!(classic.gdb.starts_with("xtensa-esp-elf-gdb"));

        assert!(build_jtag_cmds("nope", "builtin").is_err());
    }
}
