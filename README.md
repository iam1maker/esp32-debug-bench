# ESP32 Multi-Series Debug Workbench

A self-contained, browser-based ESP32 debug workbench (in the spirit of ESPConnect / Universal-Embedded-Workbench / ESP-Prog). It puts the firmware debug chain in one interface — **identify chip → watch logs → flash → back up flash → inspect partitions → JTAG/GDB** — with built-in pin, JTAG and USB references for **ESP32-S3, ESP32-C3, ESP32-C6 and classic ESP32**.

The UI is in Chinese (built for a Chinese-speaking operator); source code, docs and repository metadata are in English.

## Quick start

```bash
open index.html        # or double-click index.html
```

- **Connect a board** — plug in a USB cable with data lines, click **连接串口** (Connect serial) top-right, pick the device.
- **No hardware?** Click **演示模式** (Demo mode) to see the whole workbench with a simulated ESP32-C3 boot log.
- **Web Serial needs a secure context** (`file://` or localhost). If your browser blocks it, serve the folder
  ```bash
  python3 -m http.server 8080    # then open the URL it prints
  ```
  Everything except the live serial connection — command generators, identification, partition parsing, pin references — works without Web Serial.

## Files

| File | Purpose |
|---|---|
| `index.html` | Main workbench UI (self-contained: inline CSS + UI logic) |
| `esp-proto.js` | ESP32 ROM serial protocol engine + per-series knowledge base (pure functions, browser + Node) |
| `test-proto.js` | Unit tests for the protocol engine |
| `real-s3-log.txt` | Real ESP32-S3 boot log captured on hardware (112 lines), used to exercise the log pipeline |
| `README.md` | This file |

## Run the protocol tests

```bash
node test-proto.js
# 全部通过：pass=14 fail=0
```

Covered: SLIP encode/decode (escape, multi-frame, tolerance), ROM command frame `<BBHI>`, XOR checksum (0xEF), response parsing, `IMAGE_CHIP_ID` mapping, ESP-IDF partition table parsing, MD5 (RFC 1321 vectors).

## Features

- **Overview / bench** — debug-chain overview and three typical debug paths.
- **Serial log console** — live UART / USB-Serial-JTAG stream, level filters (E/W/I/D), keyword highlight, line counters, export, send a command / Ctrl-C / reset the device.
- **Chip identification** — chip series, package, revision, MAC, flash (ROM-direct path + esptool command path).
- **Flash / read** — esptool flash / backup command generator with offset (e.g. `0x20000` to keep NVS), flash parameters, `verify_flash`.
- **Partition table** — upload a partition-table binary; rendered as a visual layout.
- **JTAG / GDB** — OpenOCD + gdb launch commands per chip and probe, with download-mode steps.
- **Pin references** — capabilities, JTAG, USB and strapping pins for S3 / C3 / C6 / classic ESP32.
- **Breadboard / wiring** — interactive breadboard hole map, connectivity rules, ESP32 hookup guide.
- **Peripheral modules** — 18-module compatibility matrix (I2S / I2C / 1-wire / SPI / analog), serial-log based subsystem diagnostics, and an I2C scan snippet.

## Per-series pinout quick reference

| | ESP32-S3 | ESP32-C3 | ESP32-C6 | ESP32 (classic) |
|---|---|---|---|---|
| **USB D+ / D-** | GPIO20 / GPIO19 | GPIO19 / GPIO18 | GPIO13 / GPIO12 | none (USB-UART bridge) |
| **JTAG TMS/TCK/TDO/TDI** | 42/39/40/41 | 4/6/7/5 | 4/6/7/5 | 14/13/15/12 |
| **BOOT pin** | GPIO0 | GPIO9 | GPIO9 | GPIO0 |
| **Strapping** | 0/3/45/46 | 2/8/9 | 8/9/15 | 0/2/5/12/15 |
| **Built-in USB-JTAG** | yes | yes | yes | no |
| **IMAGE_CHIP_ID** | 9 | 5 | 13 | 0 |
| **GDB toolchain** | `xtensa-esp32s3-elf-gdb` | `riscv32-esp-elf-gdb` | `riscv32-esp-elf-gdb` | `xtensa-esp-elf-gdb` |

**Download mode**: hold `BOOT` → tap `RESET/EN` (keep `BOOT` held) → release `BOOT`; wait for the `ESP-ROM` banner. USB-Serial-JTAG uses VID:PID `303A:1001` (same on C3/S3/C6); CH340 / CP210x bridges have no JTAG and need an ESP-Prog or UART0.

## Data sources and reproducibility

- **Protocol constants** verified line by line against esptool source (ESP-IDF v6.1.1 `esptool/loader.py`): command code table, frame `struct.pack(b"<BBHI", 0x00, op, len, chk)`, `ESP_CHECKSUM_MAGIC = 0xEF` (XOR), SLIP escaping (`0xC0`/`0xDB` → `0xDB 0xDC`/`0xDB 0xDD`), `FLASH_WRITE_SIZE = 0x400`.
- **Chip `IMAGE_CHIP_ID`** from esptool `targets/esp32*.py` (esp32=0, c3=5, s3=9, c6=13).
- **Pin / feature / strapping values** are Espressif documentation values (ESP-Prog pinout, built-in JTAG configuration guide, USB-Serial-JTAG peripheral docs), not measured locally.

## Known limitations

- The ROM-direct identify / flash read-write protocol layer is unit-tested but **not hardware-validated** (no device was attached when it was written). Prefer the esptool commands for real work — the full flashing path should go through esptool / PlatformIO / idf.py.
- A browser cannot drive modules wired to the ESP32's own buses (I2C / I2S / …); peripheral debugging means parsing the serial log and generating self-test snippets, not reading sensors from the page.
- Screens ≤ 820 px turn the sidebar into a horizontal scroller; the workbench targets desktop use.

## License

MIT — see [LICENSE](LICENSE).
