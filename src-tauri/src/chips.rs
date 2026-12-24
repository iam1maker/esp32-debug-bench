//! 各系列芯片知识库（引脚/特性/JTAG/USB/下载模式）。
//! 数据来源见 README：引脚与特性为乐鑫官方文档值，IMAGE_CHIP_ID 为 esptool targets 值。

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbPins {
    pub dp: u8,
    pub dn: u8,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JtagPins {
    pub tms: u8,
    pub tck: u8,
    pub tdo: u8,
    pub tdi: u8,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chip {
    pub key: &'static str,
    pub name: &'static str,
    pub image_id: u8,
    pub arch: &'static str,
    pub cpu: &'static str,
    pub psram: &'static str,
    pub wifi: &'static str,
    pub bt: &'static str,
    pub usb: &'static str,
    pub usb_pins: Option<UsbPins>,
    pub jtag_pins: JtagPins,
    pub boot_pin: u8,
    pub strapping: Vec<u8>,
    pub usb_serial_jtag: bool,
    pub has_otg: bool,
    pub openocd: &'static str,
    pub tap_id: Option<&'static str>,
}

pub const CHIP_ORDER: [&str; 4] = ["esp32s3", "esp32c3", "esp32c6", "esp32"];

pub fn all() -> Vec<Chip> {
    vec![
        Chip {
            key: "esp32s3",
            name: "ESP32-S3",
            image_id: 9,
            arch: "Xtensa LX7 双核",
            cpu: "240 MHz",
            psram: "支持（最大 8MB）",
            wifi: "Wi-Fi 4 (2.4G)",
            bt: "Bluetooth 5 (LE)",
            usb: "USB-OTG (FS) + USB-Serial-JTAG",
            usb_pins: Some(UsbPins { dp: 20, dn: 19 }),
            jtag_pins: JtagPins {
                tms: 42,
                tck: 39,
                tdo: 40,
                tdi: 41,
            },
            boot_pin: 0,
            strapping: vec![0, 3, 45, 46],
            usb_serial_jtag: true,
            has_otg: true,
            openocd: "esp32s3-builtin.cfg",
            tap_id: Some("0x120034e5"),
        },
        Chip {
            key: "esp32c3",
            name: "ESP32-C3",
            image_id: 5,
            arch: "RISC-V 单核 (RV32IMC)",
            cpu: "160 MHz",
            psram: "无",
            wifi: "Wi-Fi 4 (2.4G)",
            bt: "Bluetooth 5 (LE)",
            usb: "USB-Serial-JTAG",
            usb_pins: Some(UsbPins { dp: 19, dn: 18 }),
            jtag_pins: JtagPins {
                tms: 4,
                tck: 6,
                tdo: 7,
                tdi: 5,
            },
            boot_pin: 9,
            strapping: vec![2, 8, 9],
            usb_serial_jtag: true,
            has_otg: false,
            openocd: "esp32c3-builtin.cfg",
            tap_id: None,
        },
        Chip {
            key: "esp32c6",
            name: "ESP32-C6",
            image_id: 13,
            arch: "RISC-V 单核 + LP 核",
            cpu: "160 MHz",
            psram: "无",
            wifi: "Wi-Fi 6 (2.4G)",
            bt: "Bluetooth 5 (LE) + 802.15.4",
            usb: "USB-Serial-JTAG",
            usb_pins: Some(UsbPins { dp: 13, dn: 12 }),
            jtag_pins: JtagPins {
                tms: 4,
                tck: 6,
                tdo: 7,
                tdi: 5,
            },
            boot_pin: 9,
            strapping: vec![8, 9, 15],
            usb_serial_jtag: true,
            has_otg: false,
            openocd: "esp32c6-builtin.cfg",
            tap_id: Some("0x0000dc25"),
        },
        Chip {
            key: "esp32",
            name: "ESP32",
            image_id: 0,
            arch: "Xtensa LX6 双核",
            cpu: "240 MHz",
            psram: "支持",
            wifi: "Wi-Fi 4 (2.4G)",
            bt: "Bluetooth 4.2 + BLE",
            usb: "无（需外接 USB-UART 桥）",
            usb_pins: None,
            jtag_pins: JtagPins {
                tms: 14,
                tck: 13,
                tdo: 15,
                tdi: 12,
            },
            boot_pin: 0,
            strapping: vec![0, 2, 5, 12, 15],
            usb_serial_jtag: false,
            has_otg: false,
            openocd: "esp32.cfg",
            tap_id: None,
        },
    ]
}

pub fn get(key: &str) -> Option<Chip> {
    all().into_iter().find(|c| c.key == key)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChipIdInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub arch: &'static str,
    pub id: u8,
}

/// IMAGE_CHIP_ID -> 芯片（esptool/targets/*.py 权威值：esp32=0, c3=5, s3=9, c6=13）。
pub fn chip_from_image_id(id: u8) -> Option<ChipIdInfo> {
    match id {
        0 => Some(ChipIdInfo {
            key: "esp32",
            name: "ESP32",
            arch: "Xtensa 双核 LX6",
            id: 0,
        }),
        5 => Some(ChipIdInfo {
            key: "esp32c3",
            name: "ESP32-C3",
            arch: "RISC-V 单核",
            id: 5,
        }),
        9 => Some(ChipIdInfo {
            key: "esp32s3",
            name: "ESP32-S3",
            arch: "Xtensa 双核 LX7",
            id: 9,
        }),
        13 => Some(ChipIdInfo {
            key: "esp32c6",
            name: "ESP32-C6",
            arch: "RISC-V 单核 + LP 核",
            id: 13,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_id_map() {
        assert_eq!(chip_from_image_id(0).unwrap().key, "esp32");
        assert_eq!(chip_from_image_id(5).unwrap().key, "esp32c3");
        assert_eq!(chip_from_image_id(9).unwrap().key, "esp32s3");
        assert_eq!(chip_from_image_id(13).unwrap().key, "esp32c6");
        assert!(chip_from_image_id(99).is_none());
    }

    #[test]
    fn chip_table_covers_order_and_ids() {
        let chips = all();
        assert_eq!(chips.len(), CHIP_ORDER.len());
        for (chip, key) in chips.iter().zip(CHIP_ORDER.iter()) {
            assert_eq!(chip.key, *key);
            let round = chip_from_image_id(chip.image_id).expect("image id mapped");
            assert_eq!(round.key, chip.key);
        }
    }
}
