use crate::LeaksArgs;
use crate::output::{Style, envelope, print_json};
use crate::runtime::{CliError, CliResult, Ctx, observe};
use anyram_analysis::Analyzer;
use anyram_analysis::history::ProcessSeries;
use anyram_analysis::leak::{LeakFinding, LeakVerdict, analyze_series};
use anyram_core::units::{format_bytes, format_duration, format_mib_per_min};
use anyram_core::{ProcessMetricKind, time::UtcTime};
use std::collections::VecDeque;
use std::time::Duration;

pub fn run(ctx: &Ctx, args: &LeaksArgs, style: Style) -> CliResult {
    let mut thresholds = ctx.config.leak.clone();
    if let Some(g) = args.min_growth {
        thresholds.min_growth_bytes = g;
    }
    let mut notes: Vec<String> = Vec::new();
    // An observation shorter than the configured minimum would never
    // qualify; scale the minimum down (confidence is lowered accordingly
    // by the detector) and say so.
    let secs = args.duration.as_secs();
    if secs < thresholds.min_duration_secs {
        let adjusted = (secs * 95 / 100).max(60);
        notes.push(format!(
            "observation ({}) is shorter than the configured minimum ({}); using {} — results are less reliable",
            format_duration(args.duration),
            format_duration(Duration::from_secs(thresholds.min_duration_secs)),
            format_duration(Duration::from_secs(adjusted))
        ));
        thresholds.min_duration_secs = adjusted;
    } else {
        // Leave room for the first and last sample.
        thresholds.min_duration_secs = thresholds.min_duration_secs.min(secs * 95 / 100);
    }
    let interval = args.interval.unwrap_or(Duration::from_secs(u64::from(
        ctx.config.sampling.interval_secs,
    )));
    let expected = (secs / interval.as_secs().max(1)) as usize;
    if expected < thresholds.min_samples {
        thresholds.min_samples = (expected * 9 / 10).max(10);
        notes.push(format!(
            "minimum sample count lowered to {} for this run",
            thresholds.min_samples
        ));
    }

    let findings: Vec<LeakFinding> = if args.from_history {
        from_history(ctx, args.duration, &thresholds)?
    } else {
        let source = anyram_platform::default_source();
        let platform = source.platform();
        let mut cfg = ctx.config.clone();
        cfg.leak = thresholds.clone();
        let mut analyzer = Analyzer::new(&cfg, &platform);
        if !args.json {
            eprintln!(
                "observing all processes for {} at {:?} intervals (Ctrl+C to finish early)…",
                format_duration(args.duration),
                interval
            );
        }
        let early = observe(source, &mut analyzer, interval, args.duration, |s, _| {
            if !args.json && s.seq % 30 == 29 {
                eprintln!("  … {} samples", s.seq + 1);
            }
        })?;
        if early {
            notes.push("stopped early by Ctrl+C".into());
        }
        analyzer.growth_analysis()
    };

    let suspected: Vec<&LeakFinding> = findings.iter().filter(|f| f.is_suspected()).collect();
    let insufficient = findings
        .iter()
        .filter(|f| matches!(f.verdict, LeakVerdict::InsufficientData { .. }))
        .count();
    if args.json {
        let shown: Vec<&LeakFinding> = if args.all {
            findings.iter().collect()
        } else {
            suspected.clone()
        };
        print_json(&envelope(
            "growth_analysis",
            serde_json::json!({
                "label_policy": "AnyRAM reports 'Suspected sustained memory growth', never a confirmed leak.",
                "thresholds": thresholds,
                "tracked": findings.len(),
                "suspected": suspected.len(),
                "insufficient_data": insufficient,
                "findings": shown,
                "notes": notes,
            }),
        ))?;
        return Ok(());
    }
    for n in &notes {
        eprintln!("{}", style.yellow(&format!("note: {n}")));
    }
    println!(
        "{}: {} of {} tracked processes ({} with insufficient data)",
        style.bold(anyram_analysis::SUSPECTED_LABEL),
        suspected.len(),
        findings.len(),
        insufficient
    );
    let list: Vec<&LeakFinding> = if args.all {
        findings.iter().collect()
    } else {
        suspected
    };
    for f in list {
        println!(
            "\n{} (PID {}) — {}",
            style.bold(&f.name),
            f.identity.pid,
            match &f.verdict {
                LeakVerdict::SuspectedSustainedGrowth => style.yellow(&format!(
                    "{}, {:?} confidence",
                    f.label,
                    f.confidence.unwrap_or(anyram_core::Confidence::Low)
                )),
                LeakVerdict::NoSustainedGrowth { reason } =>
                    style.dim(&format!("no sustained growth: {reason}")),
                LeakVerdict::InsufficientData { reason } =>
                    style.dim(&format!("insufficient data: {reason}")),
            }
        );
        if f.is_suspected() {
            println!(
                "  rate {}, growth {}, metric {}, {} samples over {}",
                f.rate_bytes_per_sec
                    .map_or("n/a".into(), format_mib_per_min),
                f.growth_bytes
                    .map_or("n/a".into(), |g| format_bytes(g.max(0) as u64)),
                f.metric.label(),
                f.samples,
                format_duration(Duration::from_secs_f64(f.duration_secs))
            );
            for e in &f.evidence {
                println!("  • {e}");
            }
            for l in &f.limitations {
                println!("  {}", style.dim(&format!("limitation: {l}")));
            }
        }
    }
    Ok(())
}

fn from_history(
    _ctx: &Ctx,
    window: Duration,
    t: &anyram_core::config::LeakThresholds,
) -> CliResult<Vec<LeakFinding>> {
    let path =
        anyram_storage::paths::database_path().ok_or(anyram_storage::StorageError::NoDataDir)?;
    if !path.exists() {
        return Err(CliError::Runtime(format!(
            "no history database at {} (record with `anyram monitor --record` or the desktop app)",
            path.display()
        )));
    }
    let store = anyram_storage::Store::open(&path)?;
    let from = UtcTime::now().add_millis(-(i64::try_from(window.as_millis()).unwrap_or(i64::MAX)));
    let mut out = Vec::new();
    for (id, name, kind) in store.process_identities_since(from)? {
        let pts = store.process_series(id, from)?;
        let metric = match kind.as_deref() {
            Some("anon") => ProcessMetricKind::Anon,
            Some("private_commit") => ProcessMetricKind::PrivateCommit,
            _ => ProcessMetricKind::Rss,
        };
        let points: VecDeque<(i64, u64)> = pts
            .iter()
            .filter_map(|(ts, g, _)| Some((*ts, (*g)?)))
            .collect();
        let series = ProcessSeries {
            identity: id,
            name,
            metric,
            last_seen: UtcTime(points.back().map_or(0, |p| p.0)),
            latest_rss: pts.last().and_then(|p| p.2).unwrap_or(0),
            points,
            gaps: 0,
        };
        out.push(analyze_series(&series, t));
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.is_suspected()));
    Ok(out)
}
