# ESP32 Multi-Series Debug Workbench

A native macOS desktop debug workbench for **ESP32-S3, ESP32-C3, ESP32-C6 and classic ESP32** — in the spirit of ESPConnect / Universal-Embedded-Workbench / ESP-Prog. It puts the firmware debug chain in one window: **identify chip → watch logs → flash → back up flash → inspect partitions → JTAG/GDB**, with built-in pin, JTAG, USB and strapping references per series.

Built with **Tauri v2**. The page (`web/index.html`) is only a view layer (HTML/CSS + DOM rendering); **everything else is Rust** — the ESP32 ROM serial protocol engine, chip and peripheral knowledge base, serial port I/O, log classification and diagnostics, and command generation for esptool / OpenOCD / GDB.

The UI is in Chinese (built for a Chinese-speaking operator); source code, docs and repository metadata are in English.

## Quick start

```bash
npm install                  # installs @tauri-apps/cli
npm run dev                  # run the app in dev mode
npm run build                # bundle the .app into src-tauri/target/release/bundle/macos/
```

`npm run build` produces `ESP32 Debug Bench.app` only — the DMG bundling step shells out to Finder via AppleScript and fails in headless sessions. Build a DMG manually:

```bash
cd src-tauri/target/release/bundle/macos
hdiutil create -volname "ESP32 Debug Bench" -srcfolder "ESP32 Debug Bench.app" \
  -ov -format UDZO "../dmg/ESP32 Debug Bench_0.1.0_aarch64.dmg"
```

Requirements: macOS, Rust stable (≥ 1.92 — Tauri 2.13 MSRV), Node 20+ for the Tauri CLI.

- **Connect a board** — plug in a USB cable with data lines, click **连接串口** (Connect serial) top-right, pick the device from the port list.
- **No hardware?** Click **演示模式** (Demo mode) to see the whole workbench with a simulated ESP32-C3 boot log.
- Opening `web/index.html` in a plain browser shows the UI only; protocol, command generation and serial need the Rust backend.

## Layout

```
web/index.html            view layer (Chinese UI, inline CSS, DOM rendering only)
src-tauri/
  src/main.rs             Tauri command surface (`invoke` handlers)
  src/proto.rs            SLIP, ROM command frames <BBHI>, XOR 0xEF checksum, response parsing,
                          ESP-IDF partition table, MD5, runtime 14-check self test
  src/chips.rs            S3 / C3 / C6 / classic ESP32 pinout & feature table, IMAGE_CHIP_ID map
  src/peripherals.rs      18-module compatibility matrix + serial-log subsystem diagnosis
  src/cmdgen.rs           esptool / OpenOCD / GDB command generation, log level classification
  src/serial.rs           serial backend (serialport crate): list (macOS virtual ports
                          filtered out, cu.* preferred, USB first) / open / reader thread /
                          write / DTR+RTS reset / close, emits `serial-line` & `serial-closed`
  tauri.conf.json         window, security, bundle targets (app only; DMG via hdiutil)
  capabilities/default.json
real-s3-log.txt           real ESP32-S3 boot log fixture (baseline for peripherals::analyze)
package.json              @tauri-apps/cli dev dependency
```

## Commands exposed to the UI (`invoke`)

| Area | Commands |
|---|---|
| Static data | `get_static_data` (chips, module matrix, subsystem info, 14-check self result) |
| Protocol | `slip_encode`, `slip_decode`, `checksum`, `build_rom_command`, `sync_payload`, `parse_rom_response`, `chip_from_image_id`, `parse_partition_table`, `md5_hex` |
| Logs | `classify_line`, `analyze_modules` |
| Commands | `build_flash_cmd`, `build_read_cmd`, `build_ident_cmds`, `build_jtag_cmds` |
| Serial | `serial_list`, `serial_open`, `serial_write`, `serial_set_signals`, `serial_reset`, `serial_close`, `serial_is_open` |
| Events (Rust → page) | `serial-line` `{ lv, msg }`, `serial-closed` `string` |

## Tests

```bash
cargo test --manifest-path src-tauri/Cargo.toml
# 22 tests: SLIP / checksum / command frame / response / chip id map / partition table /
#           MD5 vectors / protocol self_check (14 checks) / module matrix /
#           peripherals::analyze baseline / cmdgen (classify, flash+read+ident, jtag) /
#           serial line splitting / serial port filtering
```

`peripherals::analyze` is pinned to the numbers measured on `real-s3-log.txt` with the previous JS implementation: 109 non-empty lines, per-subsystem hits `5/6/6/0/35/0/20`, error lines `5/0/3/0/1/0/0`.

## Features

- **Overview / bench** — debug-chain overview, three typical debug paths, live self-check number.
- **Serial log console** — live UART / USB-Serial-JTAG stream from the Rust reader thread, level filters (E/W/I/D), keyword highlight, line counters, export, send a command / Ctrl-C / reset the device (DTR+RTS).
- **Chip identification** — chip series, package, revision, MAC, flash (ROM-direct path + esptool command path).
- **Flash / read** — esptool flash / backup command generator with offset (e.g. `0x20000` to keep NVS), flash parameters, `verify_flash`.
- **Partition table** — load a partition-table binary; parsed in Rust and rendered as a table.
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
- **Partition table format** (32-byte entries, magic `0x50AA`) and the label terminator (`0x00` or `0xFF`) follow ESP-IDF `gen_esp32part.py`.
- **ESP32-C6 chip reference** (HP RISC-V 160 MHz + LP RISC-V 20 MHz, 512 KB SRAM, 320 KB ROM, 30 GPIO on QFN40, Wi-Fi 6 / BT 5.3 / 802.15.4, TWAI, 12-bit ADC) cross-checked against the [ESP32-C6 datasheet](https://docs.espressif.com/projects/esp-hardware-design-guidelines/zh_CN/latest/esp32c6/esp-hardware-design-guidelines-zh_CN-master-esp32c6.pdf) and the [WeAct ESP32-C6-MINI pins/schematic](https://github.com/WeActStudio/WeActStudio.ESP32C6-MINI) / [Zephyr board docs](https://docs.zephyrproject.org/latest/boards/weact/esp32c6_mini/doc/index.html).

## Hardware validation

- **ESP32-S3** (QFN56 rev v0.2, 16 MB flash) over the built-in USB-Serial-JTAG (`/dev/cu.usbmodem31201`, VID:PID `303A:1001`): `esptool` matches the reference table in this README (crystal 40 MHz, MAC `8c:45:98:1f:40:e0`).
- **ESP32-C3** (QFN32 rev v0.4, 4 MB embedded flash; seen on a 天问 ESP32C3-PRO board through a WCH CH340 bridge at `/dev/cu.wchusbserial3120`): connecting in the app and pressing **复位设备** emits the real ROM banner — `ESP-ROM:esp32c3-api1-20210207`, `rst:0x1 (POWERON),boot:0xc (SPI_FAST_FLASH_BOOT)`, `entry 0x403cc710` — followed by ESP-IDF log lines.
- **ESP32-C6** (QFN40 rev v0.2, 16 MB flash, MAC `d4:05:92:b0:13:e4`, via a WCH CH340 bridge at `/dev/cu.wchusbserial5D2F0166551`): **复位设备** emits `ESP-ROM:esp32c6-20220919`, `Build:Sep 19 2022`, `rst:0x1 (POWERON),boot:0xc (SPI_FAST_FLASH_BOOT)`, `entry 0x4086c41a`, then the 2nd-stage bootloader log (`boot.esp32c6: SPI Speed : 80MHz`, partition table, `example: Turning the LED ON!` blink loop on GPIO8). `esptool chip-id` reports Wi-Fi 6 / BT 5 (LE) / IEEE 802.15.4 / single core + LP core 160 MHz, matching the reference table.
- **Reset sequence** used by `serial.rs::reset` (verified on both the ESP32-C3 and ESP32-C6 boards): `DTR=false, RTS=false` → 150 ms → `RTS=true` → 100 ms → `RTS=false`, keeping DTR low so GPIO9 (BOOT) stays high. The classic esptool-style toggle that ends with `DTR=true` leaves the chip in ROM download mode and the serial port prints nothing.
- ANSI colour codes from ESP-IDF (`\x1b[0;31m … \x1b[0m`) are stripped in the serial reader before lines reach the log console.
- Not verified on hardware: ROM-direct identify / raw flash read-write through the app (protocol layer is unit-tested only).

## Known limitations

- The ROM-direct identify / flash read-write protocol layer is unit-tested and exposed as Tauri commands, but the UI only exercises partition parsing; the full flashing path should go through esptool / PlatformIO / idf.py. Flash writing (block-by-block ROM protocol) is not implemented in the UI.
- The desktop app does not drive modules wired to the ESP32's own buses (I2C / I2S / …); peripheral debugging means parsing the serial log and generating self-test snippets, not reading sensors from the app.
- The esptool commands use `chip_id` / `flash_id` / `read_mac` spelling; these aliases still run on esptool v5.7 (verified) alongside the new hyphenated names (`chip-id` / `flash-id` / `read-mac`).
- Screens ≤ 820 px turn the sidebar into a horizontal scroller; the workbench targets desktop use.

## License

MIT — see [LICENSE](LICENSE).
