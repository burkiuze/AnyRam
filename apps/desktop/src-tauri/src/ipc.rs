//! Thin `#[tauri::command]` wrappers; the logic lives in `commands.rs`
//! so it can be tested without a window.

use crate::commands;
use crate::dto::*;
use crate::engine::Engine;
use anyram_core::config::Config;
use tauri::State;

#[tauri::command]
pub fn app_info(engine: State<'_, Engine>) -> AppInfo {
    commands::app_info(&engine)
}

#[tauri::command]
pub fn overview(engine: State<'_, Engine>, window_secs: u64, top: usize) -> IpcResult<Overview> {
    commands::overview(&engine, window_secs, top)
}

#[tauri::command]
pub fn processes(engine: State<'_, Engine>) -> ProcessesPayload {
    commands::processes(&engine)
}

#[tauri::command]
pub fn inspect_process(
    engine: State<'_, Engine>,
    pid: u32,
    start_time_ms: Option<i64>,
) -> ProcessDetail {
    commands::inspect_process(&engine, pid, start_time_ms)
}

#[tauri::command]
pub fn health(engine: State<'_, Engine>) -> HealthPayload {
    commands::health(&engine)
}

#[tauri::command]
pub fn recommendations(engine: State<'_, Engine>) -> RecommendationsPayload {
    commands::recommendations(&engine)
}

#[tauri::command]
pub fn set_paused(engine: State<'_, Engine>, paused: bool) -> SamplerStatus {
    commands::set_paused(&engine, paused)
}

#[tauri::command]
pub fn set_visible(engine: State<'_, Engine>, visible: bool) {
    commands::set_visible(&engine, visible)
}

#[tauri::command]
pub fn get_config(engine: State<'_, Engine>) -> ConfigPayload {
    commands::get_config(&engine)
}

#[tauri::command]
pub fn save_config(engine: State<'_, Engine>, config: Config) -> IpcResult<ConfigPayload> {
    commands::save_config(&engine, config)
}

#[tauri::command]
pub fn acknowledge_privacy(engine: State<'_, Engine>) -> IpcResult<ConfigPayload> {
    commands::acknowledge_privacy(&engine)
}

#[tauri::command]
pub fn history_stats(engine: State<'_, Engine>) -> HistoryStatsPayload {
    commands::history_stats(&engine)
}

#[tauri::command]
pub fn history_delete(engine: State<'_, Engine>, confirm: bool) -> IpcResult<HistoryStatsPayload> {
    commands::history_delete(&engine, confirm)
}

#[tauri::command]
pub fn history_export(engine: State<'_, Engine>, format: ExportFormat) -> IpcResult<ExportResult> {
    commands::history_export(&engine, format)
}

#[tauri::command]
pub fn history_trend(engine: State<'_, Engine>, hours: u32) -> IpcResult<TrendPayload> {
    commands::history_trend(&engine, hours)
}

#[tauri::command]
pub fn export_report(engine: State<'_, Engine>) -> IpcResult<ExportResult> {
    commands::export_report(&engine)
}

#[tauri::command]
pub fn developer_status(engine: State<'_, Engine>) -> DeveloperStatus {
    commands::developer_status(&engine)
}

#[tauri::command]
pub fn watch_process(
    engine: State<'_, Engine>,
    pid: Option<u32>,
    start_time_ms: Option<i64>,
) -> IpcResult<DeveloperStatus> {
    commands::watch_process(&engine, pid, start_time_ms)
}

#[tauri::command]
pub fn start_benchmark(
    engine: State<'_, Engine>,
    request: BenchmarkRequest,
) -> IpcResult<BenchProgress> {
    commands::start_benchmark(&engine, request)
}

#[tauri::command]
pub fn stop_benchmark(engine: State<'_, Engine>) -> DeveloperStatus {
    commands::stop_benchmark(&engine)
}

#[tauri::command]
pub fn export_benchmark(
    engine: State<'_, Engine>,
    format: ExportFormat,
) -> IpcResult<ExportResult> {
    commands::export_benchmark(&engine, format)
}

#[tauri::command]
pub fn compare_reports(
    a: String,
    b: String,
    a_label: String,
    b_label: String,
) -> IpcResult<ComparisonPayload> {
    commands::compare_reports(a, b, a_label, b_label)
}

#[tauri::command]
pub fn gaming_status(engine: State<'_, Engine>, workload: Vec<String>) -> IpcResult<GamingStatus> {
    commands::gaming_status(&engine, workload)
}

#[tauri::command]
pub fn start_capture(
    engine: State<'_, Engine>,
    request: CaptureRequest,
) -> IpcResult<GamingStatus> {
    commands::start_capture(&engine, request)
}

#[tauri::command]
pub fn stop_capture(engine: State<'_, Engine>) -> IpcResult<GamingStatus> {
    commands::stop_capture(&engine)
}

#[tauri::command]
pub fn export_capture(engine: State<'_, Engine>, index: usize) -> IpcResult<ExportResult> {
    commands::export_capture(&engine, index)
}
