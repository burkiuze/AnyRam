use crate::GamingCmd;
use crate::output::{Style, envelope, print_json};
use crate::runtime::{CliResult, Ctx, observe, quick_samples};
use anyram_analysis::Analyzer;
use anyram_analysis::gaming::{CaptureBuilder, background_candidates};
use anyram_core::units::{format_bytes, format_opt_bytes};
use std::time::Duration;

pub fn run(ctx: &Ctx, cmd: GamingCmd, style: Style) -> CliResult {
    match cmd {
        GamingCmd::Check { workload, json } => {
            let mut source = anyram_platform::default_source();
            let platform = source.platform();
            let (a, b) = quick_samples(source.as_mut(), true);
            let mut analyzer = Analyzer::new(&ctx.config, &platform);
            analyzer.ingest(a);
            analyzer.ingest(b);
            let procs = analyzer.latest_processes().unwrap_or(&[]);
            let bg = background_candidates(procs, &workload, platform.os, std::process::id(), 10);
            let snap = analyzer.latest_snapshot();
            let pressure = analyzer.pressure();
            if json {
                print_json(&envelope(
                    "gaming_check",
                    serde_json::json!({
                        "workload": workload,
                        "available_bytes": snap.and_then(|s| s.available_bytes.value()),
                        "pressure": pressure,
                        "background_candidates": bg,
                        "actions_taken": [],
                        "notes": [
                            "AnyRAM never closes, suspends or re-prioritises processes and does not clear caches.",
                            "Closing applications may not raise frame rates; compare with `gaming capture` before and after."
                        ],
                    }),
                ))?;
                return Ok(());
            }
            println!(
                "{}  available {}  pressure {}",
                style.bold("Gaming check"),
                format_opt_bytes(snap.and_then(|s| s.available_bytes.value())),
                pressure.map_or_else(|| "?".into(), |p| style.level(p.level))
            );
            if bg.is_empty() {
                println!("  no large background applications of yours were found");
            } else {
                println!("  background applications you could close yourself (largest first):");
                for p in &bg {
                    println!(
                        "    {:>7}  {:<28} {}",
                        p.pid,
                        crate::output::trunc(&p.name, 28),
                        format_opt_bytes(p.rss_bytes)
                    );
                }
            }
            println!(
                "  {}",
                style.dim("AnyRAM changes nothing. Save your work before closing anything. Gains are not guaranteed.")
            );
            Ok(())
        }
        GamingCmd::Capture {
            label,
            workload,
            duration,
            output,
        } => {
            let source = anyram_platform::default_source();
            let platform = source.platform();
            let interval = Duration::from_secs(u64::from(ctx.config.sampling.interval_secs));
            let mut analyzer = Analyzer::new(&ctx.config, &platform);
            let mut builder = CaptureBuilder::default();
            eprintln!("capturing `{label}` for {:?}…", duration);
            observe(source, &mut analyzer, interval, duration, |s, a| {
                let level = a
                    .pressure()
                    .map_or(anyram_core::PressureLevel::Unknown, |p| p.level);
                builder.add(&s.system, level, a.latest_processes());
            })?;
            let cap = builder.finish(
                &label,
                &workload,
                u64::try_from(interval.as_millis()).unwrap_or(2000),
                platform.os,
                std::process::id(),
            );
            std::fs::write(&output, serde_json::to_string_pretty(&cap)?)?;
            eprintln!(
                "wrote {} — {} samples, median available {}",
                output.display(),
                cap.samples,
                cap.system
                    .available_median_bytes
                    .map_or("n/a".into(), format_bytes)
            );
            Ok(())
        }
    }
}
