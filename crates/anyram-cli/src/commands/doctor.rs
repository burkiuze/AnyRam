use crate::JsonArgs;
use crate::output::{Align, Style, envelope, print_json, table};
use crate::runtime::{CliResult, Ctx};
use anyram_core::units::format_opt_bytes;
use anyram_core::{Availability, SampleRequest};
use std::time::{Duration, Instant};

fn is_elevated() -> Option<bool> {
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no preconditions and cannot fail.
        Some(unsafe { libc::geteuid() } == 0)
    }
    #[cfg(not(unix))]
    {
        None
    }
}

pub fn run(ctx: &Ctx, args: &JsonArgs, style: Style) -> CliResult {
    let mut source = anyram_platform::default_source();
    let platform = source.platform();
    let caps = source.capabilities();

    // Measure AnyRAM's own collection cost.
    let t = Instant::now();
    let _ = source.system();
    let system_cost = t.elapsed();
    let _ = source.processes();
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    let procs = source.processes().unwrap_or_default();
    let process_cost = t.elapsed();
    let sample = source.sample(&SampleRequest {
        processes: true,
        deep: Vec::new(),
    });
    let partial = procs
        .iter()
        .filter(|p| p.access != anyram_core::AccessStatus::Full)
        .count();

    let db_path = anyram_storage::paths::database_path();
    let db = match &db_path {
        Some(p) if p.exists() => match anyram_storage::Store::open(p) {
            Ok(s) => s.stats().map_or_else(
                |e| format!("error: {e}"),
                |st| {
                    format!(
                        "ok, {} rows",
                        st.system_samples + st.system_minutes + st.process_samples
                    )
                },
            ),
            Err(e) => format!("unavailable: {e}"),
        },
        Some(_) => "not created yet".into(),
        None => "no data directory".into(),
    };
    let config_status = match ctx.config.validate() {
        Ok(()) => "valid".to_string(),
        Err(e) => format!("invalid: {e}"),
    };

    let mut limits = Vec::new();
    if partial > 0 {
        limits.push(format!(
            "{partial} of {} processes are only partially visible (usually other users' or protected processes). AnyRAM does not request elevation.",
            procs.len()
        ));
    }
    for c in &caps {
        if c.status == Availability::PermissionDenied {
            limits.push(format!("{}: permission denied", c.name));
        }
    }
    if args.json {
        print_json(&envelope(
            "doctor",
            serde_json::json!({
                "platform": platform,
                "elevated": is_elevated(),
                "capabilities": caps,
                "limitations": limits,
                "collection_cost": {
                    "system_snapshot_micros": system_cost.as_micros() as u64,
                    "process_scan_micros": process_cost.as_micros() as u64,
                    "processes_visible": procs.len(),
                },
                "self_usage": sample.self_usage,
                "paths": {
                    "config": ctx.config_path,
                    "config_status": config_status,
                    "database": db_path,
                    "database_status": db,
                },
                "privacy": {
                    "telemetry": false,
                    "network_access": false,
                    "collects_command_lines": false,
                    "collects_user_names": false,
                },
            }),
        ))?;
        return Ok(());
    }
    print!("{}", super::render::header(&platform, style));
    println!(
        "  kernel {}  page size {}  running as {}",
        platform.kernel_version.as_deref().unwrap_or("?"),
        platform.page_size.map_or("?".into(), |p| format!("{p} B")),
        match is_elevated() {
            Some(true) => "root (not required)",
            Some(false) => "normal user",
            None => "normal user (elevation not checked)",
        }
    );
    println!("\n{}", style.bold("Capabilities"));
    let rows: Vec<Vec<String>> = caps
        .iter()
        .map(|c| {
            let status = match c.status {
                Availability::Available => style.green("available"),
                Availability::NotCollected => "on demand".into(),
                Availability::Unsupported => style.dim("unsupported"),
                Availability::PermissionDenied => style.yellow("denied"),
                Availability::Error => style.red("error"),
            };
            vec![
                c.name.clone(),
                status,
                c.source.clone().unwrap_or_default(),
                c.note.clone().unwrap_or_default(),
            ]
        })
        .collect();
    print!(
        "{}",
        table(
            &["METRIC", "STATUS", "SOURCE", "NOTE"],
            &rows,
            &[Align::Left, Align::Left, Align::Left, Align::Left]
        )
    );
    println!("\n{}", style.bold("Permissions and limitations"));
    if limits.is_empty() {
        println!("  none detected");
    }
    for l in &limits {
        println!("  • {l}");
    }
    println!("\n{}", style.bold("AnyRAM's own cost"));
    println!("  system snapshot  {:?}", system_cost);
    println!(
        "  process scan     {:?} for {} processes",
        process_cost,
        procs.len()
    );
    if let Some(u) = sample.self_usage {
        println!("  this process     {} RSS", format_opt_bytes(u.rss_bytes));
    }
    println!("\n{}", style.bold("Files"));
    println!(
        "  config    {} ({config_status})",
        ctx.config_path
            .as_ref()
            .map_or("-".into(), |p| p.display().to_string())
    );
    println!(
        "  history   {} ({db})",
        db_path
            .as_ref()
            .map_or("-".into(), |p| p.display().to_string())
    );
    println!(
        "\n{}",
        style.dim(
            "Privacy: no telemetry, no network access, no command lines or user names collected."
        )
    );
    Ok(())
}
