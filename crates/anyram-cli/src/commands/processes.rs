use super::render;
use crate::output::{Style, envelope, print_json};
use crate::runtime::{CliError, CliResult, Ctx, quick_samples};
use crate::{InspectArgs, ProcessesArgs, SortKey};
use anyram_core::ProcessSample;
use anyram_core::units::format_opt_bytes;

pub fn list(_ctx: &Ctx, args: &ProcessesArgs, style: Style) -> CliResult {
    let mut source = anyram_platform::default_source();
    let (_, second) = quick_samples(source.as_mut(), true);
    let mut procs = second
        .processes
        .ok_or_else(|| CliError::Runtime("process enumeration failed".into()))?;
    let total = procs.len();
    if let Some(f) = &args.filter {
        let f = f.to_lowercase();
        procs.retain(|p| p.name.to_lowercase().contains(&f));
    }
    if args.mine {
        procs.retain(|p| p.owned_by_current_user == Some(true));
    }
    sort(&mut procs, args.sort);
    let shown: Vec<&ProcessSample> = if args.limit == 0 {
        procs.iter().collect()
    } else {
        procs.iter().take(args.limit).collect()
    };
    if args.json {
        print_json(&envelope(
            "processes",
            serde_json::json!({
                "sort": format!("{:?}", args.sort).to_lowercase(),
                "total_visible": total,
                "matched": procs.len(),
                "cpu_scale": "percent of all logical CPUs",
                "notes": ["rss_bytes includes shared pages; do not sum across processes"],
                "processes": shown,
            }),
        ))?;
        return Ok(());
    }
    print!("{}", render::process_table(&shown, None));
    let denied = procs
        .iter()
        .filter(|p| p.access != anyram_core::AccessStatus::Full)
        .count();
    eprintln!(
        "{}",
        style.dim(&format!(
            "{} of {} processes shown; {} with partial access. RSS includes shared pages; do not sum.",
            shown.len(),
            procs.len(),
            denied
        ))
    );
    Ok(())
}

fn sort(procs: &mut [ProcessSample], key: SortKey) {
    match key {
        SortKey::Memory => procs.sort_by_key(|p| std::cmp::Reverse(p.rss_bytes.unwrap_or(0))),
        SortKey::Private => procs.sort_by_key(|p| {
            std::cmp::Reverse(p.private_commit_bytes.or(p.anon_rss_bytes).unwrap_or(0))
        }),
        SortKey::Cpu => procs.sort_by(|a, b| {
            b.cpu_percent
                .unwrap_or(-1.0)
                .total_cmp(&a.cpu_percent.unwrap_or(-1.0))
        }),
        SortKey::Pid => procs.sort_by_key(ProcessSample::pid),
        SortKey::Name => procs.sort_by_key(|p| p.name.to_lowercase()),
    }
}

pub fn inspect(_ctx: &Ctx, args: &InspectArgs, style: Style) -> CliResult {
    let mut source = anyram_platform::default_source();
    let id = source
        .identify(args.pid)
        .map_err(|_| CliError::Runtime(format!("process {} not found", args.pid)))?;
    // Two reads so CPU% is available.
    let _ = source.inspect(id);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let p = source.inspect(id).map_err(|_| {
        CliError::Runtime(format!("process {} exited or its PID was reused", args.pid))
    })?;
    let caps: Vec<_> = source
        .capabilities()
        .into_iter()
        .filter(|c| c.name.starts_with("process."))
        .collect();
    if args.json {
        print_json(&envelope(
            "process",
            serde_json::json!({ "process": p, "capabilities": caps }),
        ))?;
        return Ok(());
    }
    let row = |label: &str, v: String, meaning: &str| {
        println!("  {label:<22}{v:<26}{}", style.dim(meaning));
    };
    println!("{} {} (PID {})", style.bold("Process"), p.name, p.pid());
    row(
        "start time",
        p.identity.start_time_ms.map_or("unknown".into(), |t| {
            anyram_core::time::UtcTime(t).to_rfc3339()
        }),
        "PID + start time identify the process",
    );
    row(
        "parent PID",
        p.parent_pid.map_or("n/a".into(), |v| v.to_string()),
        "",
    );
    row(
        "status",
        p.status.clone().unwrap_or_else(|| "n/a".into()),
        "",
    );
    row(
        "access",
        format!("{:?}", p.access).to_lowercase(),
        "partial = some metrics need more privileges",
    );
    row(
        "owned by you",
        p.owned_by_current_user
            .map_or("unknown".into(), |b| b.to_string()),
        "",
    );
    row(
        "rss",
        format_opt_bytes(p.rss_bytes),
        "resident/working set, includes shared pages",
    );
    row(
        "anon rss",
        format_opt_bytes(p.anon_rss_bytes),
        "Linux anonymous resident memory",
    );
    row(
        "swap",
        format_opt_bytes(p.swap_bytes),
        "Linux: this process's swapped-out memory",
    );
    row(
        "pss",
        format_opt_bytes(p.pss_bytes),
        "Linux: shared pages divided among sharers",
    );
    row(
        "uss",
        format_opt_bytes(p.uss_bytes),
        "Linux: pages only this process maps",
    );
    row(
        "private bytes",
        format_opt_bytes(p.private_commit_bytes),
        "Windows: committed private memory",
    );
    row(
        "private working set",
        format_opt_bytes(p.private_working_set_bytes),
        "Windows: private resident memory",
    );
    row(
        "virtual",
        format_opt_bytes(p.virtual_bytes),
        "address space; rarely meaningful",
    );
    row(
        "page faults",
        p.page_faults.map_or("n/a".into(), |v| v.to_string()),
        "Windows: soft+hard faults, not disk I/O",
    );
    row(
        "cpu",
        crate::output::opt_pct(p.cpu_percent),
        "% of all logical CPUs",
    );
    if let Some((kind, v)) = p.growth_metric() {
        println!(
            "\n  {}",
            style.dim(&format!(
                "growth tracking uses {} ({}) for this process",
                kind.label(),
                anyram_core::units::format_bytes(v)
            ))
        );
    }
    Ok(())
}
