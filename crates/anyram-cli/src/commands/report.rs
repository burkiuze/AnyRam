use super::render;
use crate::output::{Style, print_json};
use crate::runtime::{CliError, CliResult, Ctx, observe};
use crate::{AnalyzeArgs, OptimizeArgs, ReportArgs, ReportFormat};
use anyram_analysis::{AnalysisReport, Analyzer, PredictionOutcome};
use anyram_core::Severity;
use anyram_core::units::{format_bytes, format_duration, format_mib_per_min, format_opt_bytes};
use std::time::Duration;

fn collect(
    ctx: &Ctx,
    duration: Duration,
    interval: Option<Duration>,
    quiet: bool,
) -> CliResult<AnalysisReport> {
    let mut source = anyram_platform::default_source();
    let caps = source.capabilities();
    let platform = source.platform();
    let interval = interval.unwrap_or(Duration::from_secs(u64::from(
        ctx.config.sampling.interval_secs,
    )));
    let mut analyzer = Analyzer::new(&ctx.config, &platform);
    if !quiet {
        eprintln!(
            "observing for {} (Ctrl+C to finish early)…",
            format_duration(duration)
        );
    }
    observe(
        source,
        &mut analyzer,
        interval,
        duration.max(interval),
        |_, _| {},
    )?;
    analyzer
        .report(caps, 15)
        .ok_or_else(|| CliError::Runtime("no samples were collected".into()))
}

pub fn analyze(ctx: &Ctx, args: &AnalyzeArgs, style: Style) -> CliResult {
    let report = collect(ctx, args.duration, args.interval, args.json)?;
    if args.json {
        print_json(&report)?;
        return Ok(());
    }
    print!("{}", render_report(&report, style));
    Ok(())
}

pub fn optimize(ctx: &Ctx, args: &OptimizeArgs, style: Style) -> CliResult {
    let report = collect(ctx, args.duration, None, args.json)?;
    if args.json {
        print_json(&crate::output::envelope(
            "optimize_preview",
            serde_json::json!({
                "preview": true,
                "changes_applied": false,
                "pressure": report.pressure,
                "recommendations": report.recommendations,
                "notes": [
                    "AnyRAM made no changes. Recommendations are suggestions for manual action.",
                    "Freed memory is not the same as faster performance."
                ],
            }),
        ))?;
        return Ok(());
    }
    println!(
        "{}",
        style.bold("Optimize preview — read-only, nothing was changed")
    );
    println!(
        "{}\n",
        style.dim(&format!("pressure: {}", report.pressure.explanation))
    );
    print!("{}", render_recommendations(&report, style));
    Ok(())
}

pub fn render_recommendations(r: &AnalysisReport, style: Style) -> String {
    let mut out = String::new();
    for rec in &r.recommendations {
        let sev = match rec.severity {
            Severity::Critical => style.red("[critical]"),
            Severity::Warning => style.yellow("[warning]"),
            Severity::Notice => style.yellow("[notice]"),
            Severity::Info => style.dim("[info]"),
        };
        out.push_str(&format!("{sev} {}\n", style.bold(&rec.title)));
        out.push_str(&format!("  {}\n", rec.explanation));
        for e in &rec.evidence {
            out.push_str(&format!("  • {e}\n"));
        }
        if let Some(a) = &rec.action {
            out.push_str(&format!(
                "  suggested (manual): {}{}\n",
                a.description,
                if a.may_lose_data {
                    " — unsaved work could be lost"
                } else {
                    ""
                }
            ));
        }
        if let Some(b) = &rec.expected_benefit {
            out.push_str(&format!("  expected benefit: {b}\n"));
        }
        for l in &rec.limitations {
            out.push_str(&format!("  {}\n", style.dim(&format!("limitation: {l}"))));
        }
        out.push('\n');
    }
    out
}

pub fn render_report(r: &AnalysisReport, style: Style) -> String {
    let mut out = render::header(&r.platform, style);
    out.push_str(&style.dim(&format!(
        "observed {} samples over {:.0} s ({} gaps)\n\n",
        r.observation.samples, r.observation.span_secs, r.observation.gaps
    )));
    out.push_str(&render::snapshot(&r.snapshot, style));
    out.push_str(&render::pressure(&r.pressure, style));
    out.push_str(&format!("\n{}\n", style.bold("Projection")));
    match &r.prediction {
        PredictionOutcome::Available {
            projections,
            slope_bytes_per_sec,
            assumptions,
            ..
        } => {
            out.push_str(&format!(
                "  trend {}\n",
                format_mib_per_min(*slope_bytes_per_sec)
            ));
            for p in projections {
                out.push_str(&format!(
                    "  in {:>3} min: used ≈ {} (range {} – {})\n",
                    p.horizon_secs / 60,
                    format_bytes(p.used_bytes),
                    format_bytes(p.used_low_bytes),
                    format_bytes(p.used_high_bytes)
                ));
            }
            for a in assumptions {
                out.push_str(&format!("  {}\n", style.dim(&format!("assumes: {a}"))));
            }
        }
        PredictionOutcome::Unavailable { reason } => out.push_str(&format!(
            "  {}\n",
            style.dim(&format!("not shown: {reason}"))
        )),
    }
    out.push_str(&format!("\n{}\n", style.bold("Sustained memory growth")));
    if r.growth.is_empty() {
        out.push_str(&format!(
            "  none suspected among {} tracked processes\n",
            r.growth_candidates_tracked
        ));
    }
    for g in &r.growth {
        out.push_str(&format!(
            "  {} (PID {}): {} — {} over {}, confidence {:?}\n",
            g.name,
            g.identity.pid,
            g.label,
            g.rate_bytes_per_sec
                .map_or("n/a".into(), format_mib_per_min),
            format_duration(Duration::from_secs_f64(g.duration_secs)),
            g.confidence.unwrap_or(anyram_core::Confidence::Low)
        ));
    }
    out.push_str(&format!(
        "\n{}\n",
        style.bold("Recommendations (read-only)")
    ));
    out.push_str(&render_recommendations(r, style));
    out.push_str(&style.bold("Top processes by resident memory\n"));
    let list: Vec<&anyram_core::ProcessSample> =
        r.top_processes.iter().map(|v| &v.sample).collect();
    out.push_str(&render::process_table(&list, Some(&r.top_processes)));
    for n in &r.notes {
        out.push_str(&format!("{}\n", style.dim(&format!("note: {n}"))));
    }
    out.push_str(&render::self_usage(r.self_usage, style));
    out
}

fn markdown(r: &AnalysisReport) -> String {
    let mut md = String::new();
    md.push_str("# AnyRAM report\n\n");
    md.push_str(&format!(
        "Generated {} by AnyRAM {} on {} ({}, {}). Observed {} samples over {:.0} s.\n\n",
        r.generated_at,
        r.anyram_version,
        r.platform.adapter,
        r.platform.os_version.as_deref().unwrap_or("unknown OS"),
        r.platform.arch,
        r.observation.samples,
        r.observation.span_secs
    ));
    md.push_str("## Memory\n\n| Metric | Value | Status |\n|---|---|---|\n");
    let s = &r.snapshot;
    for (name, m) in [
        ("Total", &s.total_bytes),
        ("Available", &s.available_bytes),
        ("Used (estimate)", &s.used_estimate_bytes),
        ("Free", &s.free_bytes),
        ("Cache", &s.cache_bytes),
        ("Swap used", &s.swap_used_bytes),
        ("Commit used", &s.commit_used_bytes),
        ("Commit limit", &s.commit_limit_bytes),
    ] {
        md.push_str(&format!(
            "| {name} | {} | {:?} |\n",
            format_opt_bytes(m.value()),
            m.status
        ));
    }
    md.push_str(&format!(
        "\n## Pressure: {}\n\n{}\n\n",
        r.pressure.level.label(),
        r.pressure.explanation
    ));
    for m in &r.pressure.missing {
        md.push_str(&format!("- missing: {m}\n"));
    }
    md.push_str("\n## Recommendations (nothing was changed)\n\n");
    for rec in &r.recommendations {
        md.push_str(&format!(
            "### {} ({:?})\n\n{}\n\n",
            rec.title, rec.severity, rec.explanation
        ));
        for e in &rec.evidence {
            md.push_str(&format!("- {e}\n"));
        }
        for l in &rec.limitations {
            md.push_str(&format!("- *Limitation:* {l}\n"));
        }
        md.push('\n');
    }
    md.push_str("## Top processes\n\nRSS includes shared pages; do not sum.\n\n| PID | Name | RSS | Private/anon | CPU % |\n|---|---|---|---|---|\n");
    for v in &r.top_processes {
        let p = &v.sample;
        md.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            p.pid(),
            p.name.replace('|', "\\|"),
            format_opt_bytes(p.rss_bytes),
            format_opt_bytes(p.private_commit_bytes.or(p.anon_rss_bytes)),
            crate::output::opt_pct(p.cpu_percent)
        ));
    }
    md
}

fn csv(r: &AnalysisReport) -> String {
    use anyram_analysis::export::{csv_num, csv_text};
    let mut out = String::from(
        "pid,start_time_ms,name,rss_bytes,anon_rss_bytes,private_commit_bytes,swap_bytes,cpu_percent,access\n",
    );
    for v in &r.top_processes {
        let p = &v.sample;
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            p.pid(),
            csv_num(p.identity.start_time_ms),
            csv_text(&p.name),
            csv_num(p.rss_bytes),
            csv_num(p.anon_rss_bytes),
            csv_num(p.private_commit_bytes),
            csv_num(p.swap_bytes),
            csv_num(p.cpu_percent.map(|c| format!("{c:.2}"))),
            format!("{:?}", p.access).to_lowercase()
        ));
    }
    out
}

pub fn write(ctx: &Ctx, args: &ReportArgs) -> CliResult {
    let report = collect(ctx, args.duration, None, false)?;
    let text = match args.format {
        ReportFormat::Json => serde_json::to_string_pretty(&report)?,
        ReportFormat::Md => markdown(&report),
        ReportFormat::Csv => csv(&report),
    };
    std::fs::write(&args.output, text)?;
    eprintln!(
        "wrote {} (contains process names of this computer; share with care)",
        args.output.display()
    );
    Ok(())
}
