// ESP32 多系列调试台 — Tauri v2 桌面端（页面只做 DOM 渲染，协议/数据/串口/命令生成全在 Rust）
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chips;
mod cmdgen;
mod peripherals;
mod proto;
mod serial;

use serde::Serialize;
use tauri::State;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SelfCheck {
    passed: u32,
    total: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StaticData {
    chips: Vec<chips::Chip>,
    chip_order: Vec<&'static str>,
    modules: Vec<peripherals::ModuleRow>,
    module_cats: Vec<&'static str>,
    module_subsys: Vec<peripherals::SubsysInfo>,
    self_check: SelfCheck,
}

#[tauri::command]
fn get_static_data() -> StaticData {
    let (passed, total) = proto::self_check();
    StaticData {
        chips: chips::all(),
        chip_order: chips::CHIP_ORDER.to_vec(),
        modules: peripherals::modules(),
        module_cats: peripherals::MODULE_CATS.to_vec(),
        module_subsys: peripherals::subsys_info(),
        self_check: SelfCheck { passed, total },
    }
}

#[tauri::command]
fn classify_line(line: String) -> String {
    cmdgen::classify_line(&line).to_string()
}

#[tauri::command]
fn analyze_modules(lines: Vec<String>) -> Vec<peripherals::DiagGroup> {
    peripherals::analyze(&lines)
}

#[tauri::command]
fn build_flash_cmd(
    port: String,
    flash_mode: String,
    flash_freq: String,
    flash_size: String,
    offset: String,
    bin: String,
) -> String {
    cmdgen::build_flash_cmd(&port, &flash_mode, &flash_freq, &flash_size, &offset, &bin)
}

#[tauri::command]
fn build_read_cmd(port: String, addr: String, size: String, out: String) -> String {
    cmdgen::build_read_cmd(&port, &addr, &size, &out)
}

#[tauri::command]
fn build_ident_cmds(port: String) -> cmdgen::IdentCmds {
    cmdgen::build_ident_cmds(&port)
}

#[tauri::command]
fn build_jtag_cmds(chip_key: String, probe: String) -> Result<cmdgen::JtagCmds, String> {
    cmdgen::build_jtag_cmds(&chip_key, &probe)
}

#[tauri::command]
fn parse_partition_table(data: Vec<u8>) -> proto::PartitionTable {
    proto::parse_partition_table(&data, None)
}

#[tauri::command]
fn md5_hex(data: Vec<u8>) -> String {
    proto::md5_hex(&data)
}

#[tauri::command]
fn slip_encode(data: Vec<u8>) -> Vec<u8> {
    proto::slip_encode(&data)
}

#[tauri::command]
fn slip_decode(data: Vec<u8>) -> Vec<Vec<u8>> {
    proto::slip_decode(&data)
}

#[tauri::command]
fn checksum(data: Vec<u8>, state: Option<u8>) -> u8 {
    proto::checksum(&data, state.unwrap_or(proto::CHECKSUM_MAGIC))
}

#[tauri::command]
fn build_rom_command(op: u8, data: Vec<u8>, want_chk: bool) -> Vec<u8> {
    proto::build_command(op, &data, want_chk)
}

#[tauri::command]
fn sync_payload() -> Vec<u8> {
    proto::sync_payload()
}

#[tauri::command]
fn parse_rom_response(frame: Vec<u8>) -> Option<proto::RomResponse> {
    proto::parse_response(&frame)
}

#[tauri::command]
fn chip_from_image_id(id: u8) -> Option<chips::ChipIdInfo> {
    chips::chip_from_image_id(id)
}

// ---- 串口 ----

#[tauri::command]
fn serial_list() -> Result<Vec<serial::PortInfo>, String> {
    serial::list_ports()
}

#[tauri::command]
fn serial_open(
    app: tauri::AppHandle,
    state: State<'_, serial::SerialState>,
    path: String,
    baud_rate: u32,
) -> Result<(), String> {
    serial::open(state.inner(), &app, &path, baud_rate)
}

#[tauri::command]
fn serial_write(state: State<'_, serial::SerialState>, data: Vec<u8>) -> Result<(), String> {
    serial::write(state.inner(), &data)
}

#[tauri::command]
fn serial_set_signals(
    state: State<'_, serial::SerialState>,
    dtr: bool,
    rts: bool,
) -> Result<(), String> {
    serial::set_signals(state.inner(), dtr, rts)
}

#[tauri::command]
async fn serial_reset(state: State<'_, serial::SerialState>) -> Result<(), String> {
    serial::reset(state.inner())
}

#[tauri::command]
fn serial_close(state: State<'_, serial::SerialState>) -> Result<(), String> {
    serial::close(state.inner())
}

#[tauri::command]
fn serial_is_open(state: State<'_, serial::SerialState>) -> bool {
    serial::is_open(state.inner())
}

fn main() {
    tauri::Builder::default()
        .manage(serial::SerialState::default())
        .invoke_handler(tauri::generate_handler![
            get_static_data,
            classify_line,
            analyze_modules,
            build_flash_cmd,
            build_read_cmd,
            build_ident_cmds,
            build_jtag_cmds,
            parse_partition_table,
            md5_hex,
            slip_encode,
            slip_decode,
            checksum,
            build_rom_command,
            sync_payload,
            parse_rom_response,
            chip_from_image_id,
            serial_list,
            serial_open,
            serial_write,
            serial_set_signals,
            serial_reset,
            serial_close,
            serial_is_open,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ESP32 Debug Bench");
}
