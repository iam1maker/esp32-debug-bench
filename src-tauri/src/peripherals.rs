//! 外设模块兼容性矩阵 + 串口日志诊断（按子系统归类）。
//! 模块规格为数据手册典型值；诊断基于串口输出关键词匹配，仅作定位参考。

use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleRow {
    pub category: &'static str,
    pub name: &'static str,
    pub interface: &'static str,
    pub voltage: &'static str,
    pub pins: &'static str,
    pub driver: &'static str,
    pub note: &'static str,
}

pub const MODULE_CATS: [&str; 7] = [
    "全部",
    "音频输入",
    "音频输出",
    "温湿度",
    "显示",
    "运动/IMU",
    "其他",
];

macro_rules! row {
    ($cat:expr, $name:expr, $iface:expr, $volt:expr, $pins:expr, $drv:expr, $note:expr) => {
        ModuleRow {
            category: $cat,
            name: $name,
            interface: $iface,
            voltage: $volt,
            pins: $pins,
            driver: $drv,
            note: $note,
        }
    };
}

pub fn modules() -> Vec<ModuleRow> {
    vec![
        row!("音频输入", "INMP441", "I2S", "3.3V", "SCK/WS/SD", "I2S std", "数字麦，3 线；避 strapping 脚"),
        row!("音频输入", "MAX9814", "模拟 ADC", "3.3–5V", "1×ADC", "ADC", "模拟麦带 AGC；接 ADC 引脚"),
        row!("音频输入", "MSM261", "I2S", "3.3V", "SCK/WS/SD", "I2S std", "同 INMP441"),
        row!("音频输出", "MAX98357A", "I2S", "3.3–5V", "BCLK/LRC/DIN", "I2S std", "I2S 功放，直推小喇叭"),
        row!("音频输出", "TM8211", "I2S DAC", "3.3–5V", "BCK/WS/DIN", "I2S", "I2S 转模拟输出"),
        row!("音频输出", "PAM8403", "模拟", "5V", "DAC/PWM→功放", "LEDC/DAC", "需 DAC/PWM + 功放，5V 供电"),
        row!("温湿度", "DHT22 / AM2302", "1-wire 单 GPIO", "3.3–5V", "1×GPIO", "bit-bang", "需 10k 上拉；时序敏感"),
        row!("温湿度", "AHT20", "I2C", "3.3V", "SDA/SCL", "I2C 0x38", "地址 0x38"),
        row!("温湿度", "SHT30 / SHT31", "I2C", "3.3V", "SDA/SCL", "I2C 0x44/45", "地址 0x44/0x45"),
        row!("温湿度", "BME280", "I2C / SPI", "3.3V", "SDA/SCL", "I2C 0x76/77", "温湿气压；0x76/0x77"),
        row!("温湿度", "DS18B20", "1-wire 单 GPIO", "3.3–5V", "1×GPIO", "1-wire", "4.7k 上拉"),
        row!("显示", "SSD1306 OLED", "I2C", "3.3V", "SDA/SCL", "u8g2/esp_lcd", "128×64；地址 0x3C/0x3D"),
        row!("显示", "SH1106", "I2C / SPI", "3.3V", "SDA/SCL", "u8g2", "132×64"),
        row!("显示", "ST7789", "SPI", "3.3V", "SCK/MOSI/CS/DC/RST", "esp_lcd", "彩屏，需 SPI 多脚"),
        row!("运动/IMU", "MPU6050", "I2C", "3.3V", "SDA/SCL", "I2C 0x68/69", "六轴；地址 0x68/0x69"),
        row!("运动/IMU", "BMI160", "I2C / SPI", "3.3V", "SDA/SCL", "I2C", "六轴"),
        row!("其他", "WS2812 / NeoPixel", "单 GPIO", "5V（数据或需电平转换）", "1×GPIO", "RMT/led_strip", "5V 供电；3.3V 数据偶尔不稳"),
        row!("其他", "RC522 RFID", "SPI", "3.3V", "SCK/MOSI/MISO/CS", "SPI", "13.56MHz"),
    ]
}

pub struct SubsysDef {
    pub name: &'static str,
    pub re: Regex,
    pub hint: &'static str,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubsysInfo {
    pub name: &'static str,
    pub hint: &'static str,
}

static SUBSYS: LazyLock<Vec<SubsysDef>> = LazyLock::new(|| {
    let defs: [(&'static str, &'static str, &'static str); 7] = [
        (
            "I2C 总线",
            r"(?i)i2c",
            "I2C 异常(NACK/超时)：查 SDA/SCL 接线、4.7k 上拉、器件地址、3.3V 供电",
        ),
        (
            "音频 I2S/Codec",
            r"(?i)i2s|audio|codec|es8311|max98357|inmp441|msm261|nau88|es7210",
            "音频链路异常：查 I2S BCLK/WS/DIN 接线、时钟配置、codec 初始化",
        ),
        (
            "显示",
            r"(?i)ssd1306|sh1106|st7789|lcd|display|oled|panel",
            "显示初始化失败：查 I2C/SPI 接线、地址(0x3C)、驱动型号匹配",
        ),
        (
            "传感器/IMU",
            r"(?i)dht|aht|sht|bme|bmp|sensor|mpu|imu|temp|humid|imu6050",
            "传感器读取异常：查接线、上拉、地址、供电、采样时序",
        ),
        (
            "Wi-Fi/网络",
            r"(?i)wifi|80211|netif|tcpip|dhcp",
            "网络异常：查 SSID/密码、信号强度、DHCP",
        ),
        (
            "蓝牙 BLE",
            r"(?i)\bbt\b|\bble\b|nimble|bluedroid",
            "蓝牙异常：查天线、供电、协议栈配置",
        ),
        (
            "Flash/PSRAM",
            r"(?i)flash|psram|spiram|spi_flash",
            "存储异常：查 flash 型号/容量配置、PSRAM 初始化",
        ),
    ];
    defs.iter()
        .map(|(name, pat, hint)| SubsysDef {
            name,
            re: Regex::new(pat).expect("valid subsystem regex"),
            hint,
        })
        .collect()
});

static IS_ERR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\bE \()|(?i:NACK|FAIL|fail|timeout|error|无法|失败|not found|no such)")
        .expect("valid error regex")
});

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagGroup {
    pub name: &'static str,
    pub hint: &'static str,
    pub count: u32,
    pub errors: Vec<String>,
}

pub fn subsys_info() -> Vec<SubsysInfo> {
    SUBSYS
        .iter()
        .map(|s| SubsysInfo {
            name: s.name,
            hint: s.hint,
        })
        .collect()
}

/// 按子系统统计命中条数，并收集每个子系统前 6 条错误行。
pub fn analyze(lines: &[String]) -> Vec<DiagGroup> {
    let mut groups: Vec<DiagGroup> = SUBSYS
        .iter()
        .map(|s| DiagGroup {
            name: s.name,
            hint: s.hint,
            count: 0,
            errors: Vec::new(),
        })
        .collect();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        for (i, def) in SUBSYS.iter().enumerate() {
            if def.re.is_match(line) {
                let g = &mut groups[i];
                g.count += 1;
                if g.errors.len() < 6 && IS_ERR.is_match(line) {
                    g.errors.push(line.trim().to_string());
                }
            }
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_matrix_has_18_rows() {
        let m = modules();
        assert_eq!(m.len(), 18);
        for r in &m {
            assert!(MODULE_CATS[1..].contains(&r.category));
        }
    }

    /// 基线来自 JS 版 analyzeModules 在同一份日志上的实测输出（迁移前后必须一致）。
    #[test]
    fn analyze_matches_js_baseline_on_real_s3_log() {
        let raw = include_str!("../../real-s3-log.txt");
        let lines: Vec<String> = raw
            .split('\n')
            .map(|l| l.trim_end_matches('\r').to_string())
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(lines.len(), 109, "非空日志行数");

        let groups = analyze(&lines);
        let counts: Vec<u32> = groups.iter().map(|g| g.count).collect();
        let errs: Vec<usize> = groups.iter().map(|g| g.errors.len()).collect();
        assert_eq!(groups.len(), 7);
        assert_eq!(counts, vec![5, 6, 6, 0, 35, 0, 20], "命中条数");
        assert_eq!(errs, vec![5, 0, 3, 0, 1, 0, 0], "错误条数");
    }

    #[test]
    fn analyze_handles_empty_and_trim() {
        assert!(analyze(&[]).iter().all(|g| g.count == 0));
        let g = analyze(&["E (12) i2c probe failed".to_string()]);
        assert_eq!(g[0].count, 1);
        assert_eq!(g[0].errors, vec!["E (12) i2c probe failed".to_string()]);
    }
}
