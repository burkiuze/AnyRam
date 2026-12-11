use crate::output::{Style, envelope, print_json};
use crate::runtime::{CliError, CliResult, Ctx};
use crate::{ExportFormat, HistoryCmd};
use anyram_core::time::UtcTime;
use anyram_core::units::format_bytes;
use anyram_storage::{StorageError, Store, paths};

fn open() -> CliResult<Store> {
    let path = paths::database_path().ok_or(StorageError::NoDataDir)?;
    if !path.exists() {
        return Err(CliError::Runtime(format!(
            "no history database yet at {} (record with `anyram monitor --record` or the desktop app)",
            path.display()
        )));
    }
    Ok(Store::open(&path)?)
}

pub fn run(ctx: &Ctx, cmd: HistoryCmd, style: Style) -> CliResult {
    match cmd {
        HistoryCmd::Stats(a) => {
            let st = open()?.stats()?;
            if a.json {
                print_json(&envelope("history_stats", serde_json::to_value(&st)?))?;
            } else {
                println!(
                    "{}  {}",
                    style.bold("database"),
                    st.path.as_deref().unwrap_or("(memory)")
                );
                println!("  schema version   {}", st.schema_version);
                println!(
                    "  size             {} (quota {} MiB)",
                    format_bytes(st.size_bytes),
                    ctx.config.history.quota_mib
                );
                println!(
                    "  system samples   {} raw, {} per-minute",
                    st.system_samples, st.system_minutes
                );
                println!("  process samples  {}", st.process_samples);
                println!("  alerts           {}   gaps {}", st.alerts, st.gaps);
                println!(
                    "  range            {} → {}",
                    st.oldest.map_or("-".into(), |t| t.to_rfc3339()),
                    st.newest.map_or("-".into(), |t| t.to_rfc3339())
                );
                println!(
                    "  {}",
                    style.dim(&format!(
                        "retention: raw {} h, per-minute {} days, processes {} h",
                        ctx.config.history.raw_system_retention_hours,
                        ctx.config.history.retention_days,
                        ctx.config.history.process_retention_hours
                    ))
                );
            }
            Ok(())
        }
        HistoryCmd::Export { format, output } => {
            let store = open()?;
            eprintln!(
                "{}",
                style.yellow("warning: the export contains process names and memory usage of this computer; share with care")
            );
            match format {
                ExportFormat::Json => {
                    std::fs::write(
                        &output,
                        serde_json::to_string_pretty(&store.export_json()?)?,
                    )?;
                    eprintln!("wrote {}", output.display());
                }
                ExportFormat::Csv => {
                    let (sys, procs) = store.export_csv()?;
                    let stem = output.with_extension("");
                    let sys_path =
                        std::path::PathBuf::from(format!("{}-system.csv", stem.display()));
                    let proc_path =
                        std::path::PathBuf::from(format!("{}-processes.csv", stem.display()));
                    std::fs::write(&sys_path, sys)?;
                    std::fs::write(&proc_path, procs)?;
                    eprintln!("wrote {} and {}", sys_path.display(), proc_path.display());
                }
            }
            Ok(())
        }
        HistoryCmd::Delete { yes } => {
            if !yes {
                return Err(CliError::Usage(
                    "this deletes all stored history; run `anyram history delete --yes` to confirm"
                        .into(),
                ));
            }
            open()?.delete_all()?;
            println!("history deleted");
            Ok(())
        }
        HistoryCmd::Prune => {
            let rep = open()?.maintain(UtcTime::now(), &ctx.config.history)?;
            print_json(&envelope(
                "history_maintenance",
                serde_json::to_value(&rep)?,
            ))?;
            Ok(())
        }
    }
}
