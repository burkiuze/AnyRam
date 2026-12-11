use crate::MonitorArgs;
use crate::output::{Style, print_ndjson};
use crate::runtime::{CliError, CliResult, Ctx, interrupted};
use anyram_analysis::Analyzer;
use anyram_core::sampler::{Sampler, SamplerConfig};
use anyram_core::units::{format_bytes, format_opt_bytes};
use anyram_storage::{StorageWriter, Store};
use std::time::Duration;

pub fn run(ctx: &Ctx, args: &MonitorArgs, style: Style) -> CliResult {
    let interval = args.interval.unwrap_or(Duration::from_secs(u64::from(
        ctx.config.sampling.interval_secs,
    )));
    let source = anyram_platform::default_source();
    let platform = source.platform();
    let mut analyzer = Analyzer::new(&ctx.config, &platform);

    let writer = if args.record {
        if !ctx.config.history.enabled {
            return Err(CliError::Usage(
                "history is disabled in the configuration (history.enabled = false)".into(),
            ));
        }
        let path = anyram_storage::paths::database_path()
            .ok_or(anyram_storage::StorageError::NoDataDir)?;
        match Store::open(&path) {
            Ok(store) => {
                eprintln!("recording history to {}", path.display());
                Some(StorageWriter::spawn(store, ctx.config.history.clone())?)
            }
            Err(e) => {
                // Live monitoring continues without persistence.
                eprintln!("anyram: warning: history disabled for this run: {e}");
                None
            }
        }
    } else {
        None
    };
    let want_processes = args.processes.is_some() || writer.is_some();
    let sampler = Sampler::spawn(
        source,
        SamplerConfig {
            interval,
            process_every: if want_processes { 1 } else { 0 },
            ..SamplerConfig::default()
        },
    )?;
    if !args.json {
        eprintln!(
            "{}",
            style.dim(&format!(
                "sampling every {:?}; press Ctrl+C to stop",
                interval
            ))
        );
    }
    let mut n: u64 = 0;
    while !interrupted() {
        let Some(sample) = sampler.recv_timeout(Duration::from_millis(100))? else {
            continue;
        };
        let event = analyzer.ingest(sample.clone());
        let pressure = analyzer.pressure().cloned();
        if let Some(w) = &writer {
            w.submit(sample.clone(), pressure.as_ref().map(|p| p.level));
            if let Some(e) = &event {
                w.alert(e.clone());
            }
        }
        if args.json {
            let top = args.processes.map(|k| analyzer.top_processes(k));
            print_ndjson(&serde_json::json!({
                "schema_version": anyram_core::SCHEMA_VERSION,
                "kind": "monitor_sample",
                "seq": sample.seq,
                "gap_before": sample.gap_before,
                "snapshot": sample.system,
                "pressure": pressure,
                "alert": event,
                "top_processes": top,
                "self_usage": sample.self_usage,
                "collect_micros": sample.collect_micros,
            }))?;
        } else {
            let s = &sample.system;
            let level = pressure
                .as_ref()
                .map_or_else(|| "?".into(), |p| style.level(p.level));
            let used = match (s.used_estimate_bytes.value(), s.total_bytes.value()) {
                (Some(u), Some(t)) if t > 0 => {
                    format!("{} ({:.1}%)", format_bytes(u), u as f64 / t as f64 * 100.0)
                }
                _ => "n/a".into(),
            };
            let gap = if sample.gap_before {
                style.yellow(" [gap]")
            } else {
                String::new()
            };
            println!(
                "{}  used {:<20} avail {:<10} cache {:<10} swap {:<10} {}{}",
                &s.timestamp.to_rfc3339()[11..19],
                used,
                format_opt_bytes(s.available_bytes.value()),
                format_opt_bytes(s.cache_bytes.value()),
                format_opt_bytes(s.swap_used_bytes.value()),
                level,
                gap
            );
            if let Some(e) = &event {
                println!(
                    "  {} {} → {}: {}",
                    style.bold("pressure changed"),
                    e.from.label(),
                    e.to.label(),
                    e.explanation
                );
            }
            if let Some(k) = args.processes {
                for v in analyzer.top_processes(k) {
                    println!(
                        "    {:>7} {:<24} {}",
                        v.sample.pid(),
                        crate::output::trunc(&v.sample.name, 24),
                        format_opt_bytes(v.sample.rss_bytes)
                    );
                }
            }
        }
        n += 1;
        if args.count.is_some_and(|c| n >= c) {
            break;
        }
    }
    sampler.stop();
    if let Some(w) = writer {
        let status = w.status();
        w.flush(Duration::from_secs(5));
        w.shutdown();
        if !args.json {
            eprintln!(
                "history: {} samples written, {} lost",
                status.written.load(std::sync::atomic::Ordering::Relaxed),
                status.lost.load(std::sync::atomic::Ordering::Relaxed)
            );
        }
    }
    Ok(())
}
