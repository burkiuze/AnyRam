//! Human-readable rendering shared by several commands.

use crate::output::{Align, Style, bar, opt_pct, table, trunc};
use anyram_analysis::{PressureAssessment, ProcessView};
use anyram_core::units::{format_bytes, format_opt_bytes, ratio};
use anyram_core::{Metric, PlatformInfo, ProcessSample, SelfUsage, SystemSnapshot};

pub fn header(p: &PlatformInfo, style: Style) -> String {
    format!(
        "{} {} — {} ({}, {}, {} logical CPUs)\n",
        style.bold("AnyRAM"),
        anyram_core::ANYRAM_VERSION,
        p.adapter,
        p.os_version.as_deref().unwrap_or("unknown OS version"),
        p.arch,
        p.logical_cpus
    )
}

fn metric_line(label: &str, m: &Metric<u64>, note: &str, style: Style) -> String {
    let value = match m.value() {
        Some(v) => format_bytes(v),
        None => style.dim(&format!(
            "n/a ({})",
            m.reason.as_deref().unwrap_or("unavailable")
        )),
    };
    if note.is_empty() || m.value().is_none() {
        format!("  {label:<14}{value}\n")
    } else {
        format!("  {label:<14}{value:<12}{}\n", style.dim(note))
    }
}

pub fn snapshot(s: &SystemSnapshot, style: Style) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{}  {}\n",
        style.bold("Memory"),
        s.total_bytes
            .value()
            .map_or("total unknown".into(), |t| format!(
                "{} total",
                format_bytes(t)
            ))
    ));
    if let (Some(used), Some(total)) = (s.used_estimate_bytes.value(), s.total_bytes.value()) {
        let r = ratio(used, total).unwrap_or(0.0);
        out.push_str(&format!(
            "  {:<14}{:<12}{} {:>5.1}%  {}\n",
            "Used (est.)",
            format_bytes(used),
            bar(r, 20),
            r * 100.0,
            style.dim("total − available")
        ));
    } else {
        out.push_str(&metric_line(
            "Used (est.)",
            &s.used_estimate_bytes,
            "",
            style,
        ));
    }
    out.push_str(&metric_line(
        "Available",
        &s.available_bytes,
        "can be given to programs without swapping",
        style,
    ));
    out.push_str(&metric_line(
        "Free",
        &s.free_bytes,
        "completely unused; low is normal",
        style,
    ));
    out.push_str(&metric_line(
        "Cache",
        &s.cache_bytes,
        "reclaimable; overlaps available",
        style,
    ));
    if s.compressed_bytes.is_available() {
        out.push_str(&metric_line("Compressed", &s.compressed_bytes, "", style));
    }
    match (s.swap_used_bytes.value(), s.swap_total_bytes.value()) {
        (Some(u), Some(t)) => out.push_str(&format!(
            "{}    {} of {} {}\n",
            style.bold("Swap"),
            format_bytes(u),
            format_bytes(t),
            style.dim("(swap in use alone is not a problem)")
        )),
        _ => out.push_str(&format!(
            "{}    {}\n",
            style.bold("Swap"),
            style.dim(s.swap_used_bytes.reason.as_deref().unwrap_or("n/a"))
        )),
    }
    if let (Some(u), Some(l)) = (s.commit_used_bytes.value(), s.commit_limit_bytes.value()) {
        let note = match s.commit_limit_enforced {
            Some(true) => "limit enforced",
            Some(false) => "limit not enforced (overcommit)",
            None => "",
        };
        out.push_str(&format!(
            "{}  {} of {} {}\n",
            style.bold("Commit"),
            format_bytes(u),
            format_bytes(l),
            style.dim(note)
        ));
    }
    if let Some(cg) = &s.cgroup {
        let limit = cg
            .effective_limit(s.total_bytes.value())
            .map_or("no memory limit".to_string(), |l| {
                format!("limit {}", format_bytes(l))
            });
        out.push_str(&format!(
            "{}  {} — {}, using {}\n",
            style.bold("cgroup"),
            cg.path,
            limit,
            format_opt_bytes(cg.current_bytes)
        ));
    }
    out
}

pub fn pressure(a: &PressureAssessment, style: Style) -> String {
    let mut out = format!("{} {}\n", style.bold("Pressure"), style.level(a.level));
    out.push_str(&format!("  {}\n", a.explanation));
    for s in &a.signals {
        out.push_str(&format!(
            "  {} {}: {}\n",
            style.dim("signal"),
            s.id,
            s.detail
        ));
    }
    for m in &a.missing {
        out.push_str(&format!("  {} {}\n", style.dim("missing"), style.dim(m)));
    }
    out
}

pub fn process_table(list: &[&ProcessSample], trends: Option<&[ProcessView]>) -> String {
    let rows: Vec<Vec<String>> = list
        .iter()
        .map(|p| {
            let private = p
                .private_commit_bytes
                .or(p.anon_rss_bytes)
                .map_or("n/a".into(), format_bytes);
            let trend = trends
                .and_then(|t| t.iter().find(|v| v.sample.identity == p.identity))
                .and_then(|v| v.trend)
                .map_or("", |t| match t {
                    anyram_analysis::history::Trend::Rising => "↑ rising",
                    anyram_analysis::history::Trend::Stable => "→ stable",
                    anyram_analysis::history::Trend::Falling => "↓ falling",
                });
            vec![
                p.pid().to_string(),
                trunc(&p.name, 28),
                format_opt_bytes(p.rss_bytes),
                private,
                opt_pct(p.cpu_percent),
                format!("{:?}", p.access).to_lowercase(),
                trend.to_string(),
            ]
        })
        .collect();
    table(
        &[
            "PID",
            "NAME",
            "RSS",
            "PRIVATE/ANON",
            "CPU%",
            "ACCESS",
            "TREND",
        ],
        &rows,
        &[
            Align::Right,
            Align::Left,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Left,
            Align::Left,
        ],
    )
}

pub fn self_usage(u: Option<SelfUsage>, style: Style) -> String {
    match u {
        Some(u) => style.dim(&format!(
            "AnyRAM itself (PID {}): {} RSS, {} CPU (% of all CPUs)\n",
            u.pid,
            format_opt_bytes(u.rss_bytes),
            opt_pct(u.cpu_percent)
        )),
        None => String::new(),
    }
}
