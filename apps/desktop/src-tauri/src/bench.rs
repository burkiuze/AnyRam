//! Developer Mode: measure one existing process at a fixed rate.
//!
//! The desktop app only measures processes that are already running; it
//! never launches programs (use `anyram benchmark -- prog args` for that)
//! and never terminates anything when a measurement ends.

use crate::dto::{BenchProgress, BenchmarkRequest, IpcError, IpcResult};
use crate::engine::{Shared, lock};
use anyram_analysis::benchmark::{
    BenchEnvironment, BenchSample, BenchTarget, BenchmarkReport, EndReason, summarize,
};
use anyram_core::ProcessIdentity;
use anyram_core::time::UtcTime;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const MIN_INTERVAL_MS: u64 = 250;
pub const MAX_INTERVAL_MS: u64 = 60_000;
pub const MIN_DURATION_SECS: u64 = 5;
pub const MAX_DURATION_SECS: u64 = 4 * 3600;
/// Upper bound on stored samples (4 h at 1 s ≈ 14 400).
const MAX_SAMPLES: usize = 20_000;

#[derive(Debug)]
pub struct RunningBench {
    pub target: ProcessIdentity,
    pub name: String,
    pub started_at: UtcTime,
    pub started: Instant,
    pub interval_ms: u64,
    pub duration_secs: u64,
    pub samples: Arc<Mutex<Vec<BenchSample>>>,
    pub stop: Arc<AtomicBool>,
    pub handle: Option<JoinHandle<()>>,
}

#[derive(Debug, Default)]
pub struct BenchState {
    pub running: Option<RunningBench>,
    pub last_report: Option<BenchmarkReport>,
}

pub fn validate(req: &BenchmarkRequest) -> IpcResult<()> {
    if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&req.interval_ms) {
        return Err(IpcError::invalid(format!(
            "interval must be {MIN_INTERVAL_MS}–{MAX_INTERVAL_MS} ms"
        )));
    }
    if !(MIN_DURATION_SECS..=MAX_DURATION_SECS).contains(&req.duration_secs) {
        return Err(IpcError::invalid(format!(
            "duration must be {MIN_DURATION_SECS}–{MAX_DURATION_SECS} s"
        )));
    }
    if req.start_time_ms.is_none() {
        return Err(IpcError::invalid(
            "this process has no readable start time, so PID reuse cannot be ruled out",
        ));
    }
    Ok(())
}

pub fn progress(r: &RunningBench) -> BenchProgress {
    let samples = lock(&r.samples);
    // Keep the IPC payload bounded: at most ~600 points for the live chart.
    let step = (samples.len() / 600).max(1);
    BenchProgress {
        target: r.target,
        name: r.name.clone(),
        started_at: r.started_at,
        interval_ms: r.interval_ms,
        duration_secs: r.duration_secs,
        elapsed_secs: r.started.elapsed().as_secs_f64(),
        samples: samples.iter().step_by(step).cloned().collect(),
    }
}

/// Start measuring `req`'s process. Fails if one is already running.
pub fn start(shared: &Arc<Shared>, req: &BenchmarkRequest) -> IpcResult<BenchProgress> {
    validate(req)?;
    let mut st = lock(&shared.bench);
    if st
        .running
        .as_ref()
        .is_some_and(|r| r.handle.as_ref().is_some_and(|h| !h.is_finished()))
    {
        return Err(IpcError::new("busy", "a measurement is already running"));
    }
    let id = ProcessIdentity {
        pid: req.pid,
        start_time_ms: req.start_time_ms,
    };
    let mut source = anyram_platform::default_source();
    let first = source
        .inspect(id)
        .map_err(|e| IpcError::new("not_found", format!("cannot measure PID {}: {e}", req.pid)))?;
    let samples = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let started_at = UtcTime::now();
    let interval = Duration::from_millis(req.interval_ms);
    let duration = Duration::from_secs(req.duration_secs);
    let name = first.name.clone();
    let handle = {
        let samples = Arc::clone(&samples);
        let stop = Arc::clone(&stop);
        let shared = Arc::clone(shared);
        let name = name.clone();
        let interval_ms = req.interval_ms;
        std::thread::Builder::new()
            .name("anyram-benchmark".into())
            .spawn(move || {
                source.on_sampler_thread_start();
                let mut metric = None;
                let mut next = started;
                let end = loop {
                    if stop.load(Ordering::Relaxed) {
                        break EndReason::Interrupted;
                    }
                    match source.inspect(id) {
                        Ok(p) => {
                            let gm = p.growth_metric();
                            if metric.is_none() {
                                metric = gm.map(|g| g.0);
                            }
                            let mut v = lock(&samples);
                            if v.len() < MAX_SAMPLES {
                                v.push(BenchSample {
                                    t_ms: u64::try_from(started.elapsed().as_millis())
                                        .unwrap_or(u64::MAX),
                                    rss_bytes: p.rss_bytes,
                                    growth_metric_bytes: gm
                                        .filter(|g| Some(g.0) == metric)
                                        .map(|g| g.1),
                                    pss_bytes: p.pss_bytes,
                                    cpu_percent: p.cpu_percent,
                                });
                            }
                        }
                        Err(_) => break EndReason::TargetExited,
                    }
                    if started.elapsed() >= duration {
                        break EndReason::DurationElapsed;
                    }
                    next += interval;
                    let now = Instant::now();
                    while next <= now {
                        next += interval;
                    }
                    // Sleep in short slices so Stop reacts quickly.
                    while Instant::now() < next && !stop.load(Ordering::Relaxed) {
                        std::thread::sleep((next - Instant::now()).min(Duration::from_millis(100)));
                    }
                };
                let samples = std::mem::take(&mut *lock(&samples));
                let report = build_report(
                    &shared,
                    id,
                    &name,
                    started_at,
                    interval_ms,
                    duration,
                    end,
                    samples,
                    metric,
                );
                lock(&shared.bench).last_report = Some(report);
            })
            .map_err(|e| IpcError::new("unavailable", format!("could not start: {e}")))?
    };
    let running = RunningBench {
        target: id,
        name,
        started_at,
        started,
        interval_ms: req.interval_ms,
        duration_secs: req.duration_secs,
        samples,
        stop,
        handle: Some(handle),
    };
    let p = progress(&running);
    st.running = Some(running);
    Ok(p)
}

#[allow(clippy::too_many_arguments)]
fn build_report(
    shared: &Shared,
    id: ProcessIdentity,
    name: &str,
    started_at: UtcTime,
    interval_ms: u64,
    duration: Duration,
    end: EndReason,
    samples: Vec<BenchSample>,
    metric: Option<anyram_core::ProcessMetricKind>,
) -> BenchmarkReport {
    let platform = &shared.platform;
    let total = lock(&shared.analyzer)
        .latest_snapshot()
        .and_then(|s| s.total_bytes.value());
    let mut notes = vec![
        "Measured from the AnyRAM desktop app; the process was already running.".to_string(),
        "Only the target process is measured, not its child processes.".to_string(),
        "AnyRAM did not terminate or modify the process.".to_string(),
    ];
    if end == EndReason::Interrupted {
        notes.push("Stopped by the user before the requested duration.".into());
    }
    BenchmarkReport {
        schema_version: anyram_core::SCHEMA_VERSION.into(),
        kind: "benchmark".into(),
        generated_at: UtcTime::now(),
        started_at,
        target: BenchTarget {
            pid: id.pid,
            start_time_ms: id.start_time_ms,
            name: name.into(),
            launched_by_anyram: false,
            program: None,
            arg_count: None,
        },
        interval_ms,
        requested_duration_secs: duration.as_secs_f64(),
        end_reason: end,
        exit_code: None,
        environment: BenchEnvironment {
            os: format!("{:?}", platform.os).to_lowercase(),
            os_version: platform.os_version.clone(),
            arch: platform.arch.clone(),
            logical_cpus: platform.logical_cpus,
            total_memory_bytes: total,
            adapter: platform.adapter.clone(),
            anyram_version: anyram_core::ANYRAM_VERSION.into(),
        },
        summary: summarize(&samples, metric),
        samples,
        notes,
    }
}

/// Ask a running measurement to stop and wait up to `timeout` for its report.
pub fn stop_running(shared: &Shared, timeout: Duration) {
    let handle = {
        let mut st = lock(&shared.bench);
        let Some(r) = st.running.as_mut() else {
            return;
        };
        r.stop.store(true, Ordering::Relaxed);
        r.handle.take()
    };
    if let Some(h) = handle {
        let deadline = Instant::now() + timeout;
        while !h.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if h.is_finished() {
            let _ = h.join();
        }
    }
    lock(&shared.bench).running = None;
}

/// Clear a finished run so the status shows only the report.
pub fn reap_finished(shared: &Shared) {
    let mut st = lock(&shared.bench);
    let finished = st
        .running
        .as_ref()
        .is_some_and(|r| r.handle.as_ref().is_none_or(JoinHandle::is_finished));
    if finished
        && st.last_report.is_some()
        && let Some(mut r) = st.running.take()
        && let Some(h) = r.handle.take()
    {
        let _ = h.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(interval_ms: u64, duration_secs: u64, start: Option<i64>) -> BenchmarkRequest {
        BenchmarkRequest {
            pid: 1,
            start_time_ms: start,
            duration_secs,
            interval_ms,
        }
    }

    #[test]
    fn request_validation() {
        assert!(validate(&req(1000, 60, Some(1))).is_ok());
        assert!(validate(&req(100, 60, Some(1))).is_err());
        assert!(validate(&req(1000, 1, Some(1))).is_err());
        assert!(validate(&req(1000, 60, None)).is_err());
        assert!(validate(&req(1000, MAX_DURATION_SECS + 1, Some(1))).is_err());
    }
}
