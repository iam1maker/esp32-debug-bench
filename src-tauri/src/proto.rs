//! ESP32 ROM 串口协议引擎。
//!
//! 协议常量逐条核对自 esptool 源码（esp-idf v6.1.1 的 esptool/loader.py），非凭记忆：
//!   - 帧结构 struct.pack(b"<BBHI", 0x00, op, len(data), chk) + data   (loader.py:594)
//!   - ESP_CHECKSUM_MAGIC = 0xEF，checksum = 逐字节 XOR                (loader.py:564-567)
//!   - SLIP：包界 0xC0；转义 0xDB->0xDB 0xDD，0xC0->0xDB 0xDC          (loader.py:541-545)
//!   - ESP_CMDS 命令码表                                             (loader.py:289-336)
//!   - FLASH_WRITE_SIZE = 0x400, ESP_RAM_BLOCK = 0x1800
//! 芯片 IMAGE_CHIP_ID 来自 esptool/targets/*.py（esp32=0, c3=5, s3=9, c6=13）。

use serde::Serialize;

// ---- SLIP ----
pub const SLIP_END: u8 = 0xc0;
pub const SLIP_ESC: u8 = 0xdb;
pub const SLIP_ESC_END: u8 = 0xdc;
pub const SLIP_ESC_ESC: u8 = 0xdd;

// ---- ROM 命令码 ----
#[allow(dead_code)] // 码表完整保留（协议参考 / 前端可经 build_rom_command 调用）
pub mod cmd {
    pub const FLASH_BEGIN: u8 = 0x02;
    pub const FLASH_DATA: u8 = 0x03;
    pub const FLASH_END: u8 = 0x04;
    pub const MEM_BEGIN: u8 = 0x05;
    pub const MEM_END: u8 = 0x06;
    pub const MEM_DATA: u8 = 0x07;
    pub const SYNC: u8 = 0x08;
    pub const WRITE_REG: u8 = 0x09;
    pub const READ_REG: u8 = 0x0a;
    pub const SPI_SET_PARAMS: u8 = 0x0b;
    pub const SPI_ATTACH: u8 = 0x0d;
    pub const READ_FLASH_SLOW: u8 = 0x0e;
    pub const CHANGE_BAUDRATE: u8 = 0x0f;
    pub const FLASH_DEFL_BEGIN: u8 = 0x10;
    pub const FLASH_DEFL_DATA: u8 = 0x11;
    pub const FLASH_DEFL_END: u8 = 0x12;
    pub const SPI_FLASH_MD5: u8 = 0x13;
    pub const GET_SECURITY_INFO: u8 = 0x14;
    pub const ERASE_FLASH: u8 = 0xd0;
    pub const ERASE_REGION: u8 = 0xd1;
    pub const READ_FLASH: u8 = 0xd2;
    pub const RUN_USER_CODE: u8 = 0xd3;
    pub const ROM_INVALID_RECV_MSG: u8 = 0x05;
}

pub const CHECKSUM_MAGIC: u8 = 0xef;
#[allow(dead_code)]
pub const FLASH_WRITE_SIZE: u32 = 0x400;
#[allow(dead_code)]
pub const ESP_RAM_BLOCK: u32 = 0x1800;

/// 单个 payload -> 一个完整 SLIP 帧（首尾各 0xC0，内部转义）。
pub fn slip_encode(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.push(SLIP_END);
    for &b in payload {
        match b {
            SLIP_ESC => out.extend_from_slice(&[SLIP_ESC, SLIP_ESC_ESC]),
            SLIP_END => out.extend_from_slice(&[SLIP_ESC, SLIP_ESC_END]),
            _ => out.push(b),
        }
    }
    out.push(SLIP_END);
    out
}

/// 从字节流里切出所有 SLIP 帧（剥离 0xC0、反转义）。残留的不完整尾巴丢弃。
pub fn slip_decode(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut esc = false;
    for &b in bytes {
        if b == SLIP_END {
            if !cur.is_empty() {
                frames.push(std::mem::take(&mut cur));
            }
            esc = false;
            continue;
        }
        if esc {
            match b {
                SLIP_ESC_ESC => cur.push(SLIP_ESC),
                SLIP_ESC_END => cur.push(SLIP_END),
                other => cur.push(other), // 容错：非法转义按字面保留
            }
            esc = false;
        } else if b == SLIP_ESC {
            esc = true;
        } else {
            cur.push(b);
        }
    }
    frames
}

/// XOR 校验：初始值 0xEF，逐字节异或。
pub fn checksum(data: &[u8], state: u8) -> u8 {
    data.iter().fold(state, |s, &b| s ^ b)
}

/// 构造 ROM 命令裸帧（未 SLIP 编码）：`<BBHI` dir/op/len/chk + data。
pub fn build_command(op: u8, data: &[u8], want_chk: bool) -> Vec<u8> {
    let chk: u32 = if want_chk {
        checksum(data, CHECKSUM_MAGIC) as u32
    } else {
        0
    };
    let mut out = Vec::with_capacity(8 + data.len());
    out.push(0x00); // direction: 请求
    out.push(op);
    out.extend_from_slice(&(data.len() as u16).to_le_bytes());
    out.extend_from_slice(&chk.to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// SYNC payload：0x07 0x07 0x12 0x20 + 32×0x55（esptool 标准握手）。
pub fn sync_payload() -> Vec<u8> {
    let mut p = vec![0x07, 0x07, 0x12, 0x20];
    p.extend(std::iter::repeat(0x55).take(32));
    p
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RomResponse {
    pub dir: u8,
    pub op: u8,
    pub len: u16,
    pub value: u32,
    pub data: Vec<u8>,
}

/// 解析 ROM 响应裸帧。
pub fn parse_response(frame: &[u8]) -> Option<RomResponse> {
    if frame.len() < 8 {
        return None;
    }
    let dir = frame[0];
    let op = frame[1];
    let len = u16::from_le_bytes([frame[2], frame[3]]);
    let value = u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
    let end = (8 + len as usize).min(frame.len());
    let data = frame[8..end].to_vec();
    Some(RomResponse {
        dir,
        op,
        len,
        value,
        data,
    })
}

// ---- ESP-IDF 分区表解析 ----
// 每条目 32B：magic u16(0x50AA) | type u8 | subtype u8 | offset u32 | size u32 | label[16] | flags u32
pub const PART_MAGIC: u16 = 0x50aa;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartitionEntry {
    pub label: String,
    #[serde(rename = "type")]
    pub part_type: u8,
    pub subtype: u8,
    pub type_label: String,
    pub offset: u32,
    pub size: u32,
    pub flags: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartitionTable {
    pub base: u32,
    pub entries: Vec<PartitionEntry>,
}

pub fn part_type_label(part_type: u8, subtype: u8) -> String {
    if part_type == 0 {
        let sub = match subtype {
            0 => "factory".to_string(),
            0x10 => "ota_0".to_string(),
            0x11 => "ota_1".to_string(),
            0x20 => "test".to_string(),
            other => format!("0x{:x}", other),
        };
        format!("app/{}", sub)
    } else if part_type == 1 {
        let sub = match subtype {
            0 => "ota".to_string(),
            1 => "phy".to_string(),
            2 => "nvs".to_string(),
            3 => "coredump".to_string(),
            4 => "nvs_keys".to_string(),
            5 => "efuse".to_string(),
            6 => "undefined".to_string(),
            0x80 => "esphttpd".to_string(),
            0x81 => "fat".to_string(),
            0x82 => "spiffs".to_string(),
            0x83 => "littlefs".to_string(),
            other => format!("0x{:x}", other),
        };
        format!("data/{}", sub)
    } else {
        format!("0x{:x}/0x{:x}", part_type, subtype)
    }
}

pub fn parse_partition_table(bytes: &[u8], base_addr: Option<u32>) -> PartitionTable {
    let base = base_addr.unwrap_or(0x8000);
    let mut entries = Vec::new();
    let mut off = 0usize;
    while off + 32 <= bytes.len() {
        let magic = u16::from_le_bytes([bytes[off], bytes[off + 1]]);
        if magic == 0xffff || magic == 0x0000 {
            break;
        }
        if magic != PART_MAGIC {
            off += 32;
            continue;
        }
        let part_type = bytes[off + 2];
        let subtype = bytes[off + 3];
        let poff = u32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]);
        let size = u32::from_le_bytes([
            bytes[off + 8],
            bytes[off + 9],
            bytes[off + 10],
            bytes[off + 11],
        ]);
        let mut label = String::new();
        for &lb in &bytes[off + 12..off + 28] {
            if lb == 0x00 || lb == 0xff {
                break; // null 结尾或擦除填充值即停
            }
            label.push(lb as char);
        }
        let flags = u32::from_le_bytes([
            bytes[off + 28],
            bytes[off + 29],
            bytes[off + 30],
            bytes[off + 31],
        ]);
        entries.push(PartitionEntry {
            label,
            part_type,
            subtype,
            type_label: part_type_label(part_type, subtype),
            offset: poff,
            size,
            flags,
        });
        off += 32;
    }
    PartitionTable { base, entries }
}

/// MD5（RFC1321 标准向量自检）。
pub fn md5_hex(data: &[u8]) -> String {
    use md5::{Digest, Md5};
    let mut h = Md5::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

/// 运行时协议自检（概览页「协议测试」卡片的数字来源，与 `cargo test` 的断言一致）。
pub fn self_check() -> (u32, u32) {
    let mut passed = 0u32;
    let mut total = 0u32;
    macro_rules! check {
        ($cond:expr) => {{
            total += 1;
            if $cond {
                passed += 1;
            }
        }};
    }

    // 1 SLIP 转义 + 封帧
    {
        let payload = [0x08u8, 0xc0, 0xdb, 0x55, 0x00];
        let enc = slip_encode(&payload);
        let frames = slip_decode(&enc);
        check!(enc.first() == Some(&SLIP_END)
            && enc.last() == Some(&SLIP_END)
            && frames.len() == 1
            && frames[0] == payload);
    }
    // 2 多帧切分 + 保留 0 字节
    {
        let mut stream = slip_encode(&[1u8, 2, 3]);
        stream.extend(slip_encode(&[0x00u8, 0xc0]));
        let frames = slip_decode(&stream);
        check!(frames.len() == 2 && frames[1] == vec![0x00u8, 0xc0]);
    }
    // 3 非法转义按字面保留
    {
        let frames = slip_decode(&[0xc0u8, 0xdb, 0x99, 0xc0]);
        check!(frames.len() == 1 && frames[0] == vec![0x99u8]);
    }
    // 4 checksum 空数据 = 0xEF
    check!(checksum(&[], CHECKSUM_MAGIC) == 0xef);
    // 5 checksum 单字节 XOR
    check!(checksum(&[0x01u8], CHECKSUM_MAGIC) == 0xee);
    // 6 checksum 多字节 XOR
    check!(checksum(&[0xffu8, 0x0f], CHECKSUM_MAGIC) == 0xef ^ 0xff ^ 0x0f);
    // 7 帧头字段（dir/op/len/chk）字节级正确
    {
        let data = [0x11u8, 0x22];
        let f = build_command(cmd::READ_REG, &data, true);
        check!(f[0] == 0x00
            && f[1] == cmd::READ_REG
            && u16::from_le_bytes([f[2], f[3]]) == 2
            && u32::from_le_bytes([f[4], f[5], f[6], f[7]])
                == checksum(&data, CHECKSUM_MAGIC) as u32
            && f[8..] == data
            && f.len() == 10);
    }
    // 8 want_chk=false 时校验为 0
    {
        let f = build_command(cmd::SYNC, &[], false);
        check!(u32::from_le_bytes([f[4], f[5], f[6], f[7]]) == 0);
    }
    // 9 响应解析 value/data
    {
        let mut raw = vec![0u8; 10];
        raw[0] = 0x01;
        raw[1] = 0x0a;
        raw[2..4].copy_from_slice(&2u16.to_le_bytes());
        raw[4..8].copy_from_slice(&0x12345678u32.to_le_bytes());
        raw[8] = 0xaa;
        raw[9] = 0xbb;
        match parse_response(&raw) {
            Some(r) => check!(r.value == 0x12345678 && r.data == vec![0xaa, 0xbb]),
            None => check!(false),
        }
    }
    // 10 芯片 IMAGE_CHIP_ID 0/5/9/13 映射
    check!(
        crate::chips::chip_from_image_id(0).map(|c| c.key) == Some("esp32")
            && crate::chips::chip_from_image_id(5).map(|c| c.key) == Some("esp32c3")
            && crate::chips::chip_from_image_id(9).map(|c| c.key) == Some("esp32s3")
            && crate::chips::chip_from_image_id(13).map(|c| c.key) == Some("esp32c6")
    );
    // 11 未知 id 返回 None
    check!(crate::chips::chip_from_image_id(99).is_none());
    // 12 分区表解析（2 条目 + 0xFFFF 结束）
    {
        let mut buf = vec![0xffu8; 32 * 3];
        let mut put = |off: usize, label: &str, ty: u8, sub: u8, poff: u32, size: u32| {
            buf[off..off + 2].copy_from_slice(&0x50aau16.to_le_bytes());
            buf[off + 2] = ty;
            buf[off + 3] = sub;
            buf[off + 4..off + 8].copy_from_slice(&poff.to_le_bytes());
            buf[off + 8..off + 12].copy_from_slice(&size.to_le_bytes());
            buf[off + 12..off + 12 + label.len()].copy_from_slice(label.as_bytes());
        };
        put(0, "nvs", 1, 2, 0x9000, 0x6000);
        put(32, "factory", 0, 0, 0x20000, 0x1f0000);
        let res = parse_partition_table(&buf, None);
        check!(res.entries.len() == 2
            && res.entries[0].label == "nvs"
            && res.entries[0].type_label == "data/nvs"
            && res.entries[0].offset == 0x9000
            && res.entries[1].label == "factory"
            && res.entries[1].type_label == "app/factory"
            && res.entries[1].size == 0x1f0000);
    }
    // 13 MD5("") 标准向量
    check!(md5_hex(&[]) == "d41d8cd98f00b204e9800998ecf8427e");
    // 14 MD5("abc") 标准向量
    check!(md5_hex(b"abc") == "900150983cd24fb0d6963f7d28e17f72");

    (passed, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slip_roundtrip_escapes_and_frames() {
        let payload = [0x08u8, 0xc0, 0xdb, 0x55, 0x00];
        let enc = slip_encode(&payload);
        assert_eq!(enc[0], SLIP_END);
        assert_eq!(enc[enc.len() - 1], SLIP_END);
        // 0xC0 -> 0xDB 0xDC ; 0xDB -> 0xDB 0xDD
        assert!(enc.windows(2).any(|w| w == [SLIP_ESC, SLIP_ESC_END]));
        assert!(enc.windows(2).any(|w| w == [SLIP_ESC, SLIP_ESC_ESC]));
        let frames = slip_decode(&enc);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0], payload);
    }

    #[test]
    fn slip_decode_multiframe_keeps_zero() {
        let mut stream = slip_encode(&[1u8, 2, 3]);
        stream.extend(slip_encode(&[0x00u8, 0xc0]));
        let frames = slip_decode(&stream);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1], vec![0x00u8, 0xc0]);
    }

    #[test]
    fn slip_decode_invalid_escape_literal() {
        let frames = slip_decode(&[0xc0u8, 0xdb, 0x99, 0xc0]);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0], vec![0x99u8]);
    }

    #[test]
    fn checksum_vectors() {
        assert_eq!(checksum(&[], CHECKSUM_MAGIC), 0xef);
        assert_eq!(checksum(&[0x01], CHECKSUM_MAGIC), 0xee);
        assert_eq!(
            checksum(&[0xff, 0x0f], CHECKSUM_MAGIC),
            0xef ^ 0xff ^ 0x0f
        );
    }

    #[test]
    fn command_frame_layout() {
        let data = [0x11u8, 0x22];
        let f = build_command(cmd::READ_REG, &data, true);
        assert_eq!(f[0], 0x00, "direction=0x00");
        assert_eq!(f[1], cmd::READ_REG);
        assert_eq!(u16::from_le_bytes([f[2], f[3]]), 2, "len=2");
        assert_eq!(
            u32::from_le_bytes([f[4], f[5], f[6], f[7]]),
            checksum(&data, CHECKSUM_MAGIC) as u32,
            "chk=XOR"
        );
        assert_eq!(&f[8..], &data, "payload 附后");
        assert_eq!(f.len(), 8 + 2);

        let f2 = build_command(cmd::SYNC, &[], false);
        assert_eq!(u32::from_le_bytes([f2[4], f2[5], f2[6], f2[7]]), 0);
    }

    #[test]
    fn parse_response_value_and_data() {
        let mut raw = vec![0u8; 10];
        raw[0] = 0x01;
        raw[1] = 0x0a;
        raw[2..4].copy_from_slice(&2u16.to_le_bytes());
        raw[4..8].copy_from_slice(&0x12345678u32.to_le_bytes());
        raw[8] = 0xaa;
        raw[9] = 0xbb;
        let r = parse_response(&raw).expect("should parse");
        assert_eq!(r.value, 0x12345678);
        assert_eq!(r.data, vec![0xaa, 0xbb]);
        assert!(parse_response(&[0u8; 7]).is_none());
    }

    #[test]
    fn sync_payload_shape() {
        let p = sync_payload();
        assert_eq!(p.len(), 36);
        assert_eq!(&p[..4], &[0x07, 0x07, 0x12, 0x20]);
        assert!(p[4..].iter().all(|&b| b == 0x55));
    }

    #[test]
    fn partition_table_parses_and_stops_at_ffff() {
        let mut buf = vec![0xffu8; 32 * 3];
        let mut put = |off: usize, label: &str, ty: u8, sub: u8, poff: u32, size: u32| {
            buf[off..off + 2].copy_from_slice(&0x50aau16.to_le_bytes());
            buf[off + 2] = ty;
            buf[off + 3] = sub;
            buf[off + 4..off + 8].copy_from_slice(&poff.to_le_bytes());
            buf[off + 8..off + 12].copy_from_slice(&size.to_le_bytes());
            buf[off + 12..off + 12 + label.len()].copy_from_slice(label.as_bytes());
        };
        put(0, "nvs", 1, 2, 0x9000, 0x6000);
        put(32, "factory", 0, 0, 0x20000, 0x1f0000);
        let res = parse_partition_table(&buf, None);
        assert_eq!(res.base, 0x8000);
        assert_eq!(res.entries.len(), 2);
        assert_eq!(res.entries[0].label, "nvs");
        assert_eq!(res.entries[0].type_label, "data/nvs");
        assert_eq!(res.entries[0].offset, 0x9000);
        assert_eq!(res.entries[1].label, "factory");
        assert_eq!(res.entries[1].type_label, "app/factory");
        assert_eq!(res.entries[1].size, 0x1f0000);
    }

    #[test]
    fn md5_standard_vectors() {
        assert_eq!(md5_hex(&[]), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn self_check_all_pass() {
        let (passed, total) = self_check();
        assert_eq!(progress(passed, total), 14);
        assert_eq!(passed, total);
    }

    fn progress(passed: u32, total: u32) -> u32 {
        assert_eq!(passed, total, "self_check failed: {passed}/{total}");
        total
    }
}
