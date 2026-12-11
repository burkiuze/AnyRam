//! AnyRAM desktop app.
//!
//! One engine (one sampler thread + one analysis worker) is created at
//! startup and shut down when the app exits, so a running GUI never adds a
//! second sampler and leaves no thread behind.

mod bench;
mod commands;
#[cfg(test)]
mod contract;
mod dto;
mod engine;
mod ipc;

use dto::TickPayload;
use engine::{Engine, TICK_EVENT, TickSink};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, RunEvent};

struct WindowSink(AppHandle);

impl TickSink for WindowSink {
    fn tick(&self, payload: TickPayload) {
        if let Err(e) = self.0.emit(TICK_EVENT, payload) {
            tracing::debug!("tick not delivered: {e}");
        }
    }
}

fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_env("ANYRAM_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

fn start_engine(app: &AppHandle) -> Result<Engine, String> {
    let config_path = anyram_storage::paths::config_path();
    let (config, config_error) = match &config_path {
        Some(p) => match anyram_core::config::Config::load(p) {
            Ok(c) => (c, None),
            Err(e) => {
                // Never overwrite the user's file silently: run on defaults
                // and show the problem in Settings.
                tracing::warn!("invalid configuration {}: {e}", p.display());
                (
                    anyram_core::config::Config::default(),
                    Some(format!(
                        "{} could not be used ({e}); defaults are active",
                        p.display()
                    )),
                )
            }
        },
        None => (anyram_core::config::Config::default(), None),
    };
    Engine::start(
        config,
        config_path,
        config_error,
        anyram_storage::paths::database_path(),
        Arc::new(WindowSink(app.clone())),
    )
}

pub fn run() {
    init_logging();
    let app = tauri::Builder::default()
        .setup(|app| {
            let engine = start_engine(app.handle())?;
            app.manage(engine);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ipc::app_info,
            ipc::overview,
            ipc::processes,
            ipc::inspect_process,
            ipc::health,
            ipc::recommendations,
            ipc::set_paused,
            ipc::set_visible,
            ipc::get_config,
            ipc::save_config,
            ipc::acknowledge_privacy,
            ipc::history_stats,
            ipc::history_delete,
            ipc::history_export,
            ipc::history_trend,
            ipc::export_report,
            ipc::developer_status,
            ipc::watch_process,
            ipc::start_benchmark,
            ipc::stop_benchmark,
            ipc::export_benchmark,
            ipc::compare_reports,
            ipc::gaming_status,
            ipc::start_capture,
            ipc::stop_capture,
            ipc::export_capture,
        ])
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            eprintln!("anyram: could not start the desktop app: {e}");
            std::process::exit(1);
        }
    };
    app.run(|handle, event| {
        // Closing the last window quits the app (no hidden background mode);
        // stop sampling and flush history before the process ends.
        if let RunEvent::Exit = event
            && let Some(engine) = handle.try_state::<Engine>()
        {
            engine.shutdown();
        }
    });
}
