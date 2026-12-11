use crate::output::{Align, Style, print_json, table};
use crate::runtime::{CliError, CliResult, Ctx, interrupted, sleep_interruptible};
use crate::{BenchFormat, BenchmarkArgs, CompareArgs};
use anyram_analysis::benchmark::{
    BenchEnvironment, BenchSample, BenchTarget, BenchmarkReport, ComparisonRow, EndReason,
    compare as compare_reports, summarize,
};
use anyram_analysis::gaming::{WorkloadCapture, compare_captures};
use anyram_core::ProcessIdentity;
use anyram_core::time::UtcTime;
use anyram_core::units::{format_bytes, format_duration, format_mib_per_min};
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

pub fn run(_ctx: &Ctx, args: &BenchmarkArgs, style: Style) -> CliResult {
    if args.pid.is_none() && args.command.is_empty() {
        return Err(CliError::Usage(
            "give either --pid <PID> or a command after `--` (e.g. `anyram benchmark -- myprogram arg1`)".into(),
        ));
    }
    if args.kill_on_timeout && args.pid.is_some() {
        return Err(CliError::Usage(
            "--kill-on-timeout only applies to commands launched by AnyRAM, never to --pid targets"
                .into(),
        ));
    }
    let mut source = anyram_platform::default_source();
    let platform = source.platform();
    let total_mem = source.system().total_bytes.value();

    let mut child: Option<Child> = None;
    let (identity, target) = if let Some(pid) = args.pid {
        let id = source
            .identify(pid)
            .map_err(|_| CliError::Runtime(format!("process {pid} not found")))?;
        let name = source
            .inspect(id)
            .map(|p| p.name)
            .unwrap_or_else(|_| format!("pid {pid}"));
        (
            id,
            BenchTarget {
                pid,
                start_time_ms: id.start_time_ms,
                name,
                launched_by_anyram: false,
                program: None,
                arg_count: None,
            },
        )
    } else {
        // Executed directly with an argv vector: no shell, no string joining.
        let program = &args.command[0];
        let c = Command::new(program)
            .args(&args.command[1..])
            .spawn()
            .map_err(|e| CliError::Runtime(format!("could not start `{program}`: {e}")))?;
        let pid = c.id();
        let id = source.identify(pid).unwrap_or(ProcessIdentity {
            pid,
            start_time_ms: None,
        });
        let short = Path::new(program)
            .file_name()
            .map_or_else(|| program.clone(), |n| n.to_string_lossy().into_owned());
        child = Some(c);
        (
            id,
            BenchTarget {
                pid,
                start_time_ms: id.start_time_ms,
                name: short.clone(),
                launched_by_anyram: true,
                program: Some(short),
                arg_count: Some(args.command.len() - 1),
            },
        )
    };
    eprintln!(
        "measuring {} (PID {}) for {} every {:?} — Ctrl+C to stop",
        target.name,
        target.pid,
        format_duration(args.duration),
        args.interval
    );

    let started_at = UtcTime::now();
    let t0 = Instant::now();
    let mut next_tick = t0;
    let mut samples: Vec<BenchSample> = Vec::new();
    let mut metric = None;
    let mut exit_code = None;
    let mut notes = Vec::new();
    let end_reason = loop {
        if let Some(c) = child.as_mut()
            && let Ok(Some(status)) = c.try_wait()
        {
            exit_code = status.code();
            break EndReason::TargetExited;
        }
        match source.inspect(identity) {
            Ok(p) => {
                let gm = p.growth_metric();
                if metric.is_none() {
                    metric = gm.map(|g| g.0);
                }
                samples.push(BenchSample {
                    t_ms: u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX),
                    rss_bytes: p.rss_bytes,
                    growth_metric_bytes: gm.filter(|g| Some(g.0) == metric).map(|g| g.1),
                    pss_bytes: p.pss_bytes,
                    cpu_percent: p.cpu_percent,
                });
            }
            Err(_) if child.is_none() => break EndReason::TargetExited,
            Err(_) => {}
        }
        if t0.elapsed() >= args.duration {
            break if let (Some(c), true) = (child.as_mut(), args.kill_on_timeout) {
                let _ = c.kill();
                let _ = c.wait();
                EndReason::TimeoutKilled
            } else {
                EndReason::DurationElapsed
            };
        }
        // Fixed-rate schedule on the monotonic clock.
        next_tick += args.interval;
        let now = Instant::now();
        while next_tick <= now {
            next_tick += args.interval; // fell behind: skip missed ticks
        }
        let remaining = args.duration.saturating_sub(t0.elapsed());
        if sleep_interruptible(
            (next_tick - now)
                .min(remaining)
                .max(Duration::from_millis(10)),
        ) {
            break EndReason::Interrupted;
        }
    };
    if interrupted() && end_reason != EndReason::Interrupted {
        notes.push("Ctrl+C was pressed during the final sample".to_string());
    }
    if matches!(
        end_reason,
        EndReason::DurationElapsed | EndReason::Interrupted
    ) && let Some(c) = child.as_mut()
        && matches!(c.try_wait(), Ok(None))
    {
        notes.push(format!(
            "the launched command is still running (PID {}); AnyRAM stopped measuring but did not terminate it",
            target.pid
        ));
    }
    if target.start_time_ms.is_none() {
        notes.push("process start time could not be read; PID reuse could not be ruled out".into());
    }
    notes.push("only the target process is measured, not its child processes".into());

    let report = BenchmarkReport {
        schema_version: anyram_core::SCHEMA_VERSION.into(),
        kind: "benchmark".into(),
        generated_at: UtcTime::now(),
        started_at,
        target,
        interval_ms: u64::try_from(args.interval.as_millis()).unwrap_or(u64::MAX),
        requested_duration_secs: args.duration.as_secs_f64(),
        end_reason,
        exit_code,
        environment: BenchEnvironment {
            os: format!("{:?}", platform.os).to_lowercase(),
            os_version: platform.os_version.clone(),
            arch: platform.arch.clone(),
            logical_cpus: platform.logical_cpus,
            total_memory_bytes: total_mem,
            adapter: platform.adapter.clone(),
            anyram_version: anyram_core::ANYRAM_VERSION.into(),
        },
        summary: summarize(&samples, metric),
        samples,
        notes,
    };
    if let Some(out) = &args.output {
        let text = match args.format {
            BenchFormat::Json => serde_json::to_string_pretty(&report)?,
            BenchFormat::Csv => report.to_csv(),
        };
        std::fs::write(out, text)?;
        eprintln!("wrote {}", out.display());
    }
    if args.json {
        print_json(&report)?;
    } else {
        print_summary(&report, style);
    }
    Ok(())
}

fn print_summary(r: &BenchmarkReport, style: Style) {
    let s = &r.summary;
    println!(
        "{} {} (PID {}) — {:?}, {} samples over {:.1} s",
        style.bold("Benchmark"),
        r.target.name,
        r.target.pid,
        r.end_reason,
        s.sample_count,
        s.duration_secs
    );
    if let Some(code) = r.exit_code {
        println!("  exit code {code}");
    }
    let dist = |label: &str, d: &Option<anyram_analysis::benchmark::Distribution>| {
        if let Some(d) = d {
            println!(
                "  {label:<16} peak {:<10} median {:<10} p95 {:<10} start {:<10} end {}",
                format_bytes(d.peak),
                format_bytes(d.median),
                format_bytes(d.p95),
                format_bytes(d.start),
                format_bytes(d.end)
            );
        }
    };
    dist("RSS", &s.rss);
    dist(
        s.metric.map_or("growth metric", |m| m.label()),
        &s.growth_metric,
    );
    dist("PSS", &s.pss);
    println!(
        "  growth rate      {}",
        s.growth_rate_bytes_per_sec
            .map_or("n/a (too few samples)".into(), format_mib_per_min)
    );
    println!(
        "  CPU              median {} peak {} (% of all CPUs)",
        crate::output::opt_pct(s.cpu_median_percent),
        crate::output::opt_pct(s.cpu_peak_percent)
    );
    for n in &r.notes {
        println!("  {}", style.dim(&format!("note: {n}")));
    }
}

fn fmt_val(v: Option<f64>, unit: &str) -> String {
    match (v, unit) {
        (None, _) => "n/a".into(),
        (Some(x), "bytes") => {
            if x < 0.0 {
                format!("-{}", format_bytes((-x) as u64))
            } else {
                format_bytes(x as u64)
            }
        }
        (Some(x), "bytes/s") => format_mib_per_min(x),
        (Some(x), _) => format!("{x:.2}"),
    }
}

fn print_rows(rows: &[ComparisonRow], a: &str, b: &str) {
    let body: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            vec![
                r.metric.clone(),
                fmt_val(r.a, &r.unit),
                fmt_val(r.b, &r.unit),
                fmt_val(r.delta, &r.unit),
                r.delta_percent.map_or("".into(), |p| format!("{p:+.1}%")),
            ]
        })
        .collect();
    print!(
        "{}",
        table(
            &["METRIC", a, b, "DELTA", "DELTA %"],
            &body,
            &[
                Align::Left,
                Align::Right,
                Align::Right,
                Align::Right,
                Align::Right
            ]
        )
    );
}

pub fn compare(args: &CompareArgs, style: Style) -> CliResult {
    let read = |p: &Path| -> CliResult<serde_json::Value> {
        let text = std::fs::read_to_string(p)
            .map_err(|e| CliError::Runtime(format!("{}: {e}", p.display())))?;
        serde_json::from_str(&text)
            .map_err(|e| CliError::Usage(format!("{}: not a JSON report: {e}", p.display())))
    };
    let (va, vb) = (read(&args.a)?, read(&args.b)?);
    let kind = |v: &serde_json::Value| v["kind"].as_str().unwrap_or("").to_string();
    let label = |p: &Path| {
        p.file_stem()
            .map_or("?".into(), |s| s.to_string_lossy().into_owned())
    };
    match (kind(&va).as_str(), kind(&vb).as_str()) {
        ("benchmark", "benchmark") => {
            let a: BenchmarkReport = serde_json::from_value(va)?;
            let b: BenchmarkReport = serde_json::from_value(vb)?;
            let c = compare_reports(&a, &b, &label(&args.a), &label(&args.b));
            if args.json {
                print_json(&c)?;
            } else {
                print_rows(&c.rows, &c.a_label, &c.b_label);
                for w in &c.warnings {
                    println!("{}", style.yellow(&format!("warning: {w}")));
                }
            }
        }
        ("workload_capture", "workload_capture") => {
            let a: WorkloadCapture = serde_json::from_value(va)?;
            let b: WorkloadCapture = serde_json::from_value(vb)?;
            let c = compare_captures(&a, &b);
            if args.json {
                print_json(&c)?;
            } else {
                print_rows(&c.rows, &c.before, &c.after);
                for w in &c.caveats {
                    println!("{}", style.dim(&format!("caveat: {w}")));
                }
            }
        }
        (x, y) => {
            return Err(CliError::Usage(format!(
                "cannot compare kinds `{x}` and `{y}`; both files must be benchmark reports or both gaming captures"
            )));
        }
    }
    Ok(())
}
