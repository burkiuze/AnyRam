//! Tauri commands. Every input is validated here before it reaches the
//! engine; every output is a typed DTO from `dto.rs`.

use crate::bench;
use crate::dto::*;
use crate::engine::{Engine, Shared, lock};
use anyram_analysis::benchmark::{BenchmarkReport, compare};
use anyram_analysis::gaming::{
    CaptureBuilder, WorkloadCapture, background_candidates, compare_captures,
};
use anyram_analysis::history::SystemPoint;
use anyram_analysis::leak::analyze_series;
use anyram_core::ProcessIdentity;
use anyram_core::config::Config;
use anyram_core::time::UtcTime;
use anyram_storage::Store;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

const MAX_CHART_POINTS: usize = 360;
const MAX_IMPORT_BYTES: usize = 32 * 1024 * 1024;
const MAX_WORKLOAD_NAMES: usize = 8;
const MAX_NAME_LEN: usize = 64;
const MAX_CAPTURES: usize = 10;
const EXPORT_WARNING: &str =
    "The file contains process names and memory figures of this computer. Share it with care.";

fn history_status(s: &Shared) -> HistoryStatus {
    let enabled = lock(&s.config).history.enabled;
    let st = lock(&s.storage);
    match &st.writer {
        Some(w) => {
            let status = w.status();
            HistoryStatus {
                enabled,
                writing: true,
                written: status.written.load(Ordering::Relaxed),
                lost: status.lost.load(Ordering::Relaxed),
                degraded: status.degraded.load(Ordering::Relaxed),
                error: status.last_error(),
            }
        }
        None => HistoryStatus {
            enabled,
            writing: false,
            written: 0,
            lost: 0,
            degraded: false,
            error: st.error.clone(),
        },
    }
}

fn sampler_status(s: &Shared) -> SamplerStatus {
    let c = &s.control;
    SamplerStatus {
        interval_ms: u64::try_from(c.interval().as_millis()).unwrap_or(u64::MAX),
        paused: c.is_paused(),
        visible: s.visible.load(Ordering::Relaxed),
        produced: c.stats.produced.load(Ordering::Relaxed),
        dropped: c.stats.dropped.load(Ordering::Relaxed),
        gaps: c.stats.gaps.load(Ordering::Relaxed),
        last_collect_micros: c.stats.last_collect_micros.load(Ordering::Relaxed),
        last_sample_at: *lock(&s.last_sample),
    }
}

/// Keep at most `max` points: min/max of `used_estimate` per bucket, so
/// spikes survive downsampling. Gap markers are preserved.
pub fn downsample_points(points: &[SystemPoint], max: usize) -> Vec<SystemPoint> {
    if points.len() <= max || max < 4 {
        return points.to_vec();
    }
    let buckets = max / 2;
    let size = points.len().div_ceil(buckets);
    let mut out = Vec::with_capacity(max + 2);
    for chunk in points.chunks(size) {
        let key = |p: &&SystemPoint| p.used_estimate.unwrap_or(0);
        let (Some(lo), Some(hi)) = (chunk.iter().min_by_key(key), chunk.iter().max_by_key(key))
        else {
            continue;
        };
        let gap = chunk.iter().any(|p| p.gap_before);
        let (a, b) = if lo.t <= hi.t { (lo, hi) } else { (hi, lo) };
        let mut a = *a;
        a.gap_before = gap;
        out.push(a);
        if b.t != a.t {
            out.push(*b);
        }
    }
    out
}

fn downsample_series(points: &[(i64, u64)], max: usize) -> Vec<(i64, u64)> {
    let step = points.len().div_ceil(max.max(1)).max(1);
    let mut v: Vec<(i64, u64)> = points.iter().step_by(step).copied().collect();
    if let (Some(last), Some(tail)) = (points.last(), v.last())
        && last != tail
    {
        v.push(*last);
    }
    v
}

fn export_dir() -> IpcResult<PathBuf> {
    let dir = directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(PathBuf::from))
        .or_else(|| anyram_storage::paths::data_dir().map(|d| d.join("exports")))
        .ok_or_else(|| IpcError::new("unavailable", "no folder is available for exports"))?;
    std::fs::create_dir_all(&dir).map_err(|e| IpcError::new("io", e.to_string()))?;
    Ok(dir)
}

fn export_file(stem: &str, ext: &str, text: &str) -> IpcResult<String> {
    let stamp: String = UtcTime::now()
        .to_rfc3339()
        .chars()
        .filter(char::is_ascii_digit)
        .take(14)
        .collect();
    let path = export_dir()?.join(format!("anyram-{stem}-{stamp}.{ext}"));
    std::fs::write(&path, text)
        .map_err(|e| IpcError::new("io", format!("{}: {e}", path.display())))?;
    Ok(path.display().to_string())
}

fn clean_name(s: &str) -> IpcResult<String> {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > MAX_NAME_LEN || t.chars().any(char::is_control) {
        return Err(IpcError::invalid(format!(
            "names must be 1–{MAX_NAME_LEN} printable characters"
        )));
    }
    Ok(t.to_string())
}

// ---------------------------------------------------------------- general

pub fn app_info(engine: &Engine) -> AppInfo {
    let s = &engine.shared;
    AppInfo {
        anyram_version: anyram_core::ANYRAM_VERSION.into(),
        schema_version: anyram_core::SCHEMA_VERSION.into(),
        platform: s.platform.clone(),
        capabilities: s.capabilities.clone(),
        config_path: s.config_path.as_ref().map(|p| p.display().to_string()),
        config_error: s.config_error.clone(),
        database_path: lock(&s.storage)
            .db_path
            .as_ref()
            .map(|p| p.display().to_string()),
        self_pid: std::process::id(),
    }
}

pub fn overview(engine: &Engine, window_secs: u64, top: usize) -> IpcResult<Overview> {
    if !(30..=3600).contains(&window_secs) {
        return Err(IpcError::invalid("window must be 30–3600 s"));
    }
    let s = &engine.shared;
    let a = lock(&s.analyzer);
    let points = a
        .system_history()
        .window(i64::try_from(window_secs).unwrap_or(3600) * 1000);
    Ok(Overview {
        snapshot: a.latest_snapshot().cloned(),
        pressure: a.pressure().cloned(),
        prediction: a.prediction(),
        history: downsample_points(&points, MAX_CHART_POINTS),
        window_secs,
        top_processes: a.top_processes(top.min(50)),
        self_usage: a.self_usage(),
        sampler: sampler_status(s),
        history_status: {
            drop(a);
            history_status(s)
        },
    })
}

pub fn processes(engine: &Engine) -> ProcessesPayload {
    let s = &engine.shared;
    let a = lock(&s.analyzer);
    let n = a.latest_processes().map_or(0, <[_]>::len);
    let unverifiable = a.process_history().untracked_unverifiable;
    ProcessesPayload {
        timestamp: a.latest_snapshot().map(|x| x.timestamp),
        processes: a.top_processes(n),
        note: (unverifiable > 0).then(|| {
            format!("{unverifiable} process(es) have no readable start time; they are shown but never tracked or suggested.")
        }),
    }
}

fn detail(s: &Shared, id: ProcessIdentity) -> ProcessDetail {
    // A separate, short-lived source: the sampler keeps its own state.
    let mut source = anyram_platform::default_source();
    let (sample, error) = match source.inspect(id) {
        Ok(p) => (Some(p), None),
        Err(e) => (None, Some(e.to_string())),
    };
    let a = lock(&s.analyzer);
    let series = a.process_history().get(&id);
    ProcessDetail {
        sample,
        error,
        metric: series.map(|x| x.metric),
        series: series
            .map(|x| {
                downsample_series(
                    &x.points.iter().copied().collect::<Vec<_>>(),
                    MAX_CHART_POINTS,
                )
            })
            .unwrap_or_default(),
        growth: series.map(|x| analyze_series(x, &a.config().leak)),
    }
}

pub fn inspect_process(engine: &Engine, pid: u32, start_time_ms: Option<i64>) -> ProcessDetail {
    detail(&engine.shared, ProcessIdentity { pid, start_time_ms })
}

pub fn health(engine: &Engine) -> HealthPayload {
    let s = &engine.shared;
    let a = lock(&s.analyzer);
    HealthPayload {
        pressure: a.pressure().cloned(),
        prediction: a.prediction(),
        growth: a.growth_analysis(),
        alerts: a.alerts(),
        observed_secs: a.observation().span_secs,
        min_duration_secs: a.config().leak.min_duration_secs,
    }
}

pub fn recommendations(engine: &Engine) -> RecommendationsPayload {
    let s = &engine.shared;
    let a = lock(&s.analyzer);
    RecommendationsPayload {
        generated_at: UtcTime::now(),
        pressure_level: a.pressure().map(|p| p.level),
        recommendations: a.recommendations(),
        automatic_actions: false,
    }
}

pub fn set_paused(engine: &Engine, paused: bool) -> SamplerStatus {
    let s = &engine.shared;
    s.control.set_paused(paused);
    sampler_status(s)
}

pub fn set_visible(engine: &Engine, visible: bool) {
    engine.set_visible(visible);
}

// ---------------------------------------------------------------- settings

pub fn get_config(engine: &Engine) -> ConfigPayload {
    let s = &engine.shared;
    ConfigPayload {
        config: lock(&s.config).clone(),
        path: s.config_path.as_ref().map(|p| p.display().to_string()),
        error: s.config_error.clone(),
    }
}

pub fn save_config(engine: &Engine, config: Config) -> IpcResult<ConfigPayload> {
    config
        .validate()
        .map_err(|e| IpcError::invalid(e.to_string()))?;
    let s = &engine.shared;
    if let Some(path) = &s.config_path {
        config
            .save(path)
            .map_err(|e| IpcError::new("io", format!("could not save settings: {e}")))?;
    }
    engine.apply_config(&config);
    Ok(get_config(engine))
}

pub fn acknowledge_privacy(engine: &Engine) -> IpcResult<ConfigPayload> {
    let mut cfg = lock(&engine.shared.config).clone();
    cfg.ui.privacy_notice_acknowledged = true;
    save_config(engine, cfg)
}

// ---------------------------------------------------------------- history

fn open_reader(s: &Shared) -> IpcResult<Store> {
    let path = lock(&s.storage)
        .db_path
        .clone()
        .ok_or_else(|| IpcError::new("unavailable", "no history database path"))?;
    if !path.exists() {
        return Err(IpcError::new(
            "not_found",
            "no history has been recorded yet",
        ));
    }
    Store::open(&path).map_err(|e| IpcError::new("storage", e.to_string()))
}

pub fn history_stats(engine: &Engine) -> HistoryStatsPayload {
    let s = &engine.shared;
    let cfg = lock(&s.config).history.clone();
    HistoryStatsPayload {
        stats: open_reader(s).ok().and_then(|st| st.stats().ok()),
        status: history_status(s),
        retention_days: cfg.retention_days,
        quota_mib: u64::from(cfg.quota_mib),
    }
}

pub fn history_delete(engine: &Engine, confirm: bool) -> IpcResult<HistoryStatsPayload> {
    if !confirm {
        return Err(IpcError::invalid(
            "deleting history needs explicit confirmation",
        ));
    }
    let s = &engine.shared;
    let via_writer = {
        let st = lock(&s.storage);
        st.writer
            .as_ref()
            .map(|w| w.delete_all(Duration::from_secs(10)))
    };
    match via_writer {
        Some(r) => r.map_err(|e| IpcError::new("storage", e))?,
        None => match open_reader(s) {
            Ok(mut st) => st
                .delete_all()
                .map_err(|e| IpcError::new("storage", e.to_string()))?,
            Err(e) if e.code == "not_found" => {}
            Err(e) => return Err(e),
        },
    }
    Ok(history_stats(engine))
}

pub fn history_export(engine: &Engine, format: ExportFormat) -> IpcResult<ExportResult> {
    let s = &engine.shared;
    if let Some(w) = &lock(&s.storage).writer {
        w.flush(Duration::from_secs(5));
    }
    let store = open_reader(s)?;
    let paths = match format {
        ExportFormat::Json => {
            let v = store
                .export_json()
                .map_err(|e| IpcError::new("storage", e.to_string()))?;
            let text =
                serde_json::to_string_pretty(&v).map_err(|e| IpcError::new("io", e.to_string()))?;
            vec![export_file("history", "json", &text)?]
        }
        ExportFormat::Csv => {
            let (sys, procs) = store
                .export_csv()
                .map_err(|e| IpcError::new("storage", e.to_string()))?;
            vec![
                export_file("history-system", "csv", &sys)?,
                export_file("history-processes", "csv", &procs)?,
            ]
        }
    };
    Ok(ExportResult {
        paths,
        warning: EXPORT_WARNING.into(),
    })
}

pub fn history_trend(engine: &Engine, hours: u32) -> IpcResult<TrendPayload> {
    if !(1..=24 * 31).contains(&hours) {
        return Err(IpcError::invalid("hours must be 1–744"));
    }
    let s = &engine.shared;
    let store = open_reader(s)?;
    let to = UtcTime::now();
    let from = to.add_millis(-i64::from(hours) * 3_600_000);
    let err = |e: anyram_storage::StorageError| IpcError::new("storage", e.to_string());
    let mut points: Vec<TrendPoint> = store
        .minutes_range(from, to)
        .map_err(err)?
        .into_iter()
        .map(|m| TrendPoint {
            t: m.minute,
            used_avg: m.used_avg,
            used_max: m.used_max,
            available_min: m.available_min,
            swap_max: m.swap_used_max,
        })
        .collect();
    // Recent raw rows (not yet downsampled), bucketed per minute.
    let raw = store.system_range(from, to).map_err(err)?;
    let mut bucket: Option<(i64, Vec<&anyram_storage::StoredSystemPoint>)> = None;
    let flush = |b: &(i64, Vec<&anyram_storage::StoredSystemPoint>), out: &mut Vec<TrendPoint>| {
        let used: Vec<u64> = b.1.iter().filter_map(|r| r.used_estimate).collect();
        out.push(TrendPoint {
            t: UtcTime(b.0),
            used_avg: (!used.is_empty()).then(|| used.iter().sum::<u64>() / used.len() as u64),
            used_max: used.iter().copied().max(),
            available_min: b.1.iter().filter_map(|r| r.available).min(),
            swap_max: b.1.iter().filter_map(|r| r.swap_used).max(),
        });
    };
    let mut raw_points = Vec::new();
    for r in &raw {
        let m = r.t.as_millis() - r.t.as_millis().rem_euclid(60_000);
        match bucket.as_mut() {
            Some(b) if b.0 == m => b.1.push(r),
            _ => {
                if let Some(b) = &bucket {
                    flush(b, &mut raw_points);
                }
                bucket = Some((m, vec![r]));
            }
        }
    }
    if let Some(b) = &bucket {
        flush(b, &mut raw_points);
    }
    // Minute rows cover older data; skip raw minutes that already exist.
    let have: std::collections::BTreeSet<i64> = points.iter().map(|p| p.t.as_millis()).collect();
    points.extend(
        raw_points
            .into_iter()
            .filter(|p| !have.contains(&p.t.as_millis())),
    );
    points.sort_by_key(|p| p.t);
    let step = points.len().div_ceil(MAX_CHART_POINTS).max(1);
    let points = if step > 1 {
        points
            .chunks(step)
            .map(|c| TrendPoint {
                t: c[0].t,
                used_avg: {
                    let v: Vec<u64> = c.iter().filter_map(|p| p.used_avg).collect();
                    (!v.is_empty()).then(|| v.iter().sum::<u64>() / v.len() as u64)
                },
                used_max: c.iter().filter_map(|p| p.used_max).max(),
                available_min: c.iter().filter_map(|p| p.available_min).min(),
                swap_max: c.iter().filter_map(|p| p.swap_max).max(),
            })
            .collect()
    } else {
        points
    };
    Ok(TrendPayload {
        hours,
        points,
        source: "local history (per-minute aggregates)",
    })
}

pub fn export_report(engine: &Engine) -> IpcResult<ExportResult> {
    let s = &engine.shared;
    let report = lock(&s.analyzer)
        .report(s.capabilities.clone(), 25)
        .ok_or_else(|| IpcError::new("unavailable", "no sample has been collected yet"))?;
    let text =
        serde_json::to_string_pretty(&report).map_err(|e| IpcError::new("io", e.to_string()))?;
    Ok(ExportResult {
        paths: vec![export_file("report", "json", &text)?],
        warning: EXPORT_WARNING.into(),
    })
}

// ---------------------------------------------------------------- developer

pub fn developer_status(engine: &Engine) -> DeveloperStatus {
    let s = &engine.shared;
    bench::reap_finished(s);
    let watched_identity = *lock(&s.watched);
    let (running, last_report) = {
        let st = lock(&s.bench);
        (
            st.running.as_ref().map(bench::progress),
            st.last_report.clone(),
        )
    };
    DeveloperStatus {
        watched: watched_identity.map(|id| detail(s, id)),
        watched_identity,
        running,
        last_report,
    }
}

pub fn watch_process(
    engine: &Engine,
    pid: Option<u32>,
    start_time_ms: Option<i64>,
) -> IpcResult<DeveloperStatus> {
    let s = &engine.shared;
    let id = match pid {
        Some(pid) => {
            if start_time_ms.is_none() {
                return Err(IpcError::invalid(
                    "this process has no readable start time, so it cannot be tracked safely",
                ));
            }
            Some(ProcessIdentity { pid, start_time_ms })
        }
        None => None,
    };
    *lock(&s.watched) = id;
    // Expensive metrics (PSS/USS) are collected for the watched process.
    s.control.set_deep_targets(id.into_iter().collect());
    Ok(developer_status(engine))
}

pub fn start_benchmark(engine: &Engine, request: BenchmarkRequest) -> IpcResult<BenchProgress> {
    bench::start(&engine.shared, &request)
}

pub fn stop_benchmark(engine: &Engine) -> DeveloperStatus {
    bench::stop_running(&engine.shared, Duration::from_secs(3));
    developer_status(engine)
}

pub fn export_benchmark(engine: &Engine, format: ExportFormat) -> IpcResult<ExportResult> {
    let report = lock(&engine.shared.bench)
        .last_report
        .clone()
        .ok_or_else(|| IpcError::new("unavailable", "no finished measurement to export"))?;
    let path = match format {
        ExportFormat::Json => {
            let text = serde_json::to_string_pretty(&report)
                .map_err(|e| IpcError::new("io", e.to_string()))?;
            export_file("benchmark", "json", &text)?
        }
        ExportFormat::Csv => export_file("benchmark", "csv", &report.to_csv())?,
    };
    Ok(ExportResult {
        paths: vec![path],
        warning: EXPORT_WARNING.into(),
    })
}

/// Compare two report files the user picked. Both must be AnyRAM JSON of
/// the same kind; content is parsed strictly and never executed.
pub fn compare_texts(
    a: &str,
    b: &str,
    a_label: &str,
    b_label: &str,
) -> IpcResult<ComparisonPayload> {
    if a.len() > MAX_IMPORT_BYTES || b.len() > MAX_IMPORT_BYTES {
        return Err(IpcError::invalid("file is too large (limit 32 MiB)"));
    }
    let kind = |t: &str| -> IpcResult<String> {
        let v: serde_json::Value = serde_json::from_str(t)
            .map_err(|e| IpcError::invalid(format!("not valid JSON: {e}")))?;
        Ok(v.get("kind")
            .and_then(|k| k.as_str())
            .unwrap_or_default()
            .to_string())
    };
    let (ka, kb) = (kind(a)?, kind(b)?);
    if ka != kb {
        return Err(IpcError::invalid(format!(
            "cannot compare a `{ka}` file with a `{kb}` file"
        )));
    }
    let bad = |e: serde_json::Error| IpcError::invalid(format!("unexpected file layout: {e}"));
    match ka.as_str() {
        "benchmark" => {
            let ra: BenchmarkReport = serde_json::from_str(a).map_err(bad)?;
            let rb: BenchmarkReport = serde_json::from_str(b).map_err(bad)?;
            Ok(ComparisonPayload::Benchmark(compare(
                &ra, &rb, a_label, b_label,
            )))
        }
        "workload_capture" => {
            let ca: WorkloadCapture = serde_json::from_str(a).map_err(bad)?;
            let cb: WorkloadCapture = serde_json::from_str(b).map_err(bad)?;
            Ok(ComparisonPayload::WorkloadCapture(compare_captures(
                &ca, &cb,
            )))
        }
        other => Err(IpcError::invalid(format!(
            "unsupported file kind `{other}` (expected an AnyRAM benchmark or workload capture)"
        ))),
    }
}

pub fn compare_reports(
    a: String,
    b: String,
    a_label: String,
    b_label: String,
) -> IpcResult<ComparisonPayload> {
    let label = |l: &str| clean_name(l).unwrap_or_else(|_| "file".into());
    compare_texts(&a, &b, &label(&a_label), &label(&b_label))
}

// ---------------------------------------------------------------- gaming

fn validate_workload(names: &[String]) -> IpcResult<Vec<String>> {
    if names.len() > MAX_WORKLOAD_NAMES {
        return Err(IpcError::invalid(format!(
            "at most {MAX_WORKLOAD_NAMES} workload names"
        )));
    }
    names.iter().map(|n| clean_name(n)).collect()
}

pub fn gaming_status(engine: &Engine, workload: Vec<String>) -> IpcResult<GamingStatus> {
    let workload = validate_workload(&workload)?;
    let s = &engine.shared;
    let (background, running) = {
        let a = lock(&s.analyzer);
        let procs = a.latest_processes().unwrap_or(&[]);
        let running: Vec<String> = workload
            .iter()
            .filter(|w| procs.iter().any(|p| p.name.eq_ignore_ascii_case(w)))
            .cloned()
            .collect();
        (
            background_candidates(procs, &workload, s.platform.os, std::process::id(), 12),
            running,
        )
    };
    let g = lock(&s.gaming);
    let comparison = match g.finished.as_slice() {
        [.., before, after] => Some(compare_captures(before, after)),
        _ => None,
    };
    Ok(GamingStatus {
        background,
        workload_running: running,
        active: g.active.as_ref().map(|c| CaptureStatus {
            label: c.label.clone(),
            workload: c.workload.clone(),
            started: c.started,
        }),
        captures: g.finished.clone(),
        comparison,
        notes: vec![
            "AnyRAM never closes, suspends or re-prioritises processes; the list is a suggestion you act on yourself.".into(),
            "Freeing memory does not guarantee higher frame rates.".into(),
            "Process memory values include shared pages and must not be summed.".into(),
        ],
    })
}

pub fn start_capture(engine: &Engine, request: CaptureRequest) -> IpcResult<GamingStatus> {
    let label = clean_name(&request.label)?;
    let workload = validate_workload(&request.workload)?;
    {
        let mut g = lock(&engine.shared.gaming);
        if g.active.is_some() {
            return Err(IpcError::new("busy", "a capture is already running"));
        }
        g.active = Some(crate::engine::ActiveCapture {
            label,
            workload: workload.clone(),
            started: UtcTime::now(),
            builder: CaptureBuilder::default(),
        });
    }
    gaming_status(engine, workload)
}

pub fn stop_capture(engine: &Engine) -> IpcResult<GamingStatus> {
    let s = &engine.shared;
    let interval_ms = u64::try_from(s.control.interval().as_millis()).unwrap_or(2000);
    let workload = {
        let mut g = lock(&s.gaming);
        let c = g
            .active
            .take()
            .ok_or_else(|| IpcError::new("unavailable", "no capture is running"))?;
        let w = c.workload.clone();
        let cap = c.builder.finish(
            &c.label,
            &c.workload,
            interval_ms,
            s.platform.os,
            std::process::id(),
        );
        g.finished.push(cap);
        if g.finished.len() > MAX_CAPTURES {
            g.finished.remove(0);
        }
        w
    };
    gaming_status(engine, workload)
}

pub fn export_capture(engine: &Engine, index: usize) -> IpcResult<ExportResult> {
    let cap = lock(&engine.shared.gaming)
        .finished
        .get(index)
        .cloned()
        .ok_or_else(|| IpcError::new("not_found", "no such capture"))?;
    let text =
        serde_json::to_string_pretty(&cap).map_err(|e| IpcError::new("io", e.to_string()))?;
    Ok(ExportResult {
        paths: vec![export_file("capture", "json", &text)?],
        warning: EXPORT_WARNING.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(t: i64, used: u64, gap: bool) -> SystemPoint {
        SystemPoint {
            t: UtcTime(t),
            total: Some(100),
            available: Some(100 - used),
            used_estimate: Some(used),
            cache: None,
            swap_used: None,
            gap_before: gap,
        }
    }

    #[test]
    fn downsampling_keeps_spikes_gaps_and_bounds() {
        let mut pts: Vec<SystemPoint> = (0..1800).map(|i| pt(i * 2000, 10, false)).collect();
        pts[900].used_estimate = Some(90);
        pts[1200].gap_before = true;
        let d = downsample_points(&pts, 360);
        assert!(d.len() <= 362, "{}", d.len());
        assert!(d.iter().any(|p| p.used_estimate == Some(90)), "spike kept");
        assert!(d.iter().any(|p| p.gap_before), "gap kept");
        assert!(d.windows(2).all(|w| w[0].t < w[1].t), "ordered");
        assert_eq!(downsample_points(&pts[..10], 360).len(), 10);
    }

    #[test]
    fn names_are_validated() {
        assert!(clean_name("game.exe").is_ok());
        assert!(clean_name("  ").is_err());
        assert!(clean_name("a\u{7}b").is_err());
        assert!(clean_name(&"x".repeat(65)).is_err());
        assert!(validate_workload(&vec!["a".into(); 9]).is_err());
    }

    #[test]
    fn compare_rejects_mismatched_or_foreign_files() {
        assert!(compare_texts("{", "{}", "a", "b").is_err());
        assert!(
            compare_texts(
                r#"{"kind":"benchmark"}"#,
                r#"{"kind":"workload_capture"}"#,
                "a",
                "b"
            )
            .is_err()
        );
        assert!(compare_texts(r#"{"kind":"other"}"#, r#"{"kind":"other"}"#, "a", "b").is_err());
        // Right kind, wrong layout: a clear error, never a panic.
        assert!(
            compare_texts(
                r#"{"kind":"benchmark"}"#,
                r#"{"kind":"benchmark"}"#,
                "a",
                "b"
            )
            .is_err()
        );
    }
}
