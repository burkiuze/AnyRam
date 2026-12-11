//! The single shared sampler.
//!
//! Exactly one sampler thread drives a [`MemorySource`]. Consumers (CLI
//! commands, the TUI, the desktop backend, the storage writer) read from one
//! bounded channel; UI widgets never poll the OS themselves. When the
//! consumer falls behind, new samples are dropped and counted instead of
//! queuing without bound.

use crate::error::{CoreError, Result};
use crate::model::ProcessIdentity;
use crate::source::{MemorySource, Sample, SampleRequest};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Allowed sampling interval range.
pub const MIN_INTERVAL: Duration = Duration::from_secs(1);
pub const MAX_INTERVAL: Duration = Duration::from_secs(60);
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(2);

/// A tick whose actual spacing exceeds `interval * GAP_FACTOR` is flagged
/// as following a gap (suspend/resume or a stalled machine).
pub const GAP_FACTOR: f64 = 2.5;

#[derive(Debug, Clone)]
pub struct SamplerConfig {
    pub interval: Duration,
    /// Collect processes every N ticks (1 = every tick, 0 = never).
    pub process_every: u32,
    /// Collect expensive metrics for `deep_targets` every N ticks (0 = never).
    pub deep_every: u32,
    /// Capacity of the outgoing channel.
    pub channel_capacity: usize,
    /// Sample immediately on start instead of after one interval.
    pub sample_immediately: bool,
}

impl Default for SamplerConfig {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            process_every: 1,
            deep_every: 15,
            channel_capacity: 8,
            sample_immediately: true,
        }
    }
}

/// Clamp an interval to the supported 1–60 s range.
pub fn clamp_interval(d: Duration) -> Duration {
    d.clamp(MIN_INTERVAL, MAX_INTERVAL)
}

/// Counters describing sampler health.
#[derive(Debug, Default)]
pub struct SamplerStats {
    pub produced: AtomicU64,
    pub dropped: AtomicU64,
    pub gaps: AtomicU64,
    pub last_collect_micros: AtomicU64,
}

#[derive(Debug, Default)]
struct StopSignal {
    stopped: Mutex<bool>,
    cv: Condvar,
}

impl StopSignal {
    fn stop(&self) {
        let mut s = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        *s = true;
        self.cv.notify_all();
    }

    fn is_stopped(&self) -> bool {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sleep up to `d`; returns `true` if stopped meanwhile.
    fn sleep(&self, d: Duration) -> bool {
        let guard = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        let (guard, _) = self
            .cv
            .wait_timeout_while(guard, d, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner);
        *guard
    }

    /// Wake the sleeper without stopping (used after interval changes).
    fn nudge(&self) {
        self.cv.notify_all();
    }
}

/// Shared, runtime-adjustable sampler controls.
#[derive(Debug)]
pub struct SamplerControl {
    interval_ms: AtomicU64,
    paused: AtomicBool,
    deep_targets: Mutex<Vec<ProcessIdentity>>,
    signal: StopSignal,
    pub stats: SamplerStats,
}

impl SamplerControl {
    pub fn interval(&self) -> Duration {
        Duration::from_millis(self.interval_ms.load(Ordering::Relaxed))
    }

    /// Change the interval (clamped to 1–60 s); takes effect on the next tick.
    pub fn set_interval(&self, d: Duration) {
        let ms = u64::try_from(clamp_interval(d).as_millis()).unwrap_or(2000);
        self.interval_ms.store(ms, Ordering::Relaxed);
        self.signal.nudge();
    }

    /// Pause/resume collection without stopping the thread.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
        self.signal.nudge();
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Processes that should receive expensive metrics periodically.
    pub fn set_deep_targets(&self, targets: Vec<ProcessIdentity>) {
        *self
            .deep_targets
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = targets;
    }

    fn deep_targets(&self) -> Vec<ProcessIdentity> {
        self.deep_targets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Handle to the running sampler thread. Dropping it stops the thread.
#[derive(Debug)]
pub struct Sampler {
    rx: Receiver<Sample>,
    control: Arc<SamplerControl>,
    handle: Option<JoinHandle<()>>,
}

impl Sampler {
    /// Start the sampler thread.
    pub fn spawn(source: Box<dyn MemorySource>, config: SamplerConfig) -> Result<Self> {
        let interval = clamp_interval(config.interval);
        let control = Arc::new(SamplerControl {
            interval_ms: AtomicU64::new(u64::try_from(interval.as_millis()).unwrap_or(2000)),
            paused: AtomicBool::new(false),
            deep_targets: Mutex::new(Vec::new()),
            signal: StopSignal::default(),
            stats: SamplerStats::default(),
        });
        let (tx, rx) = sync_channel(config.channel_capacity.max(1));
        let ctl = Arc::clone(&control);
        let handle = std::thread::Builder::new()
            .name("anyram-sampler".into())
            .spawn(move || run(source, config, ctl, tx))
            .map_err(CoreError::Io)?;
        Ok(Self {
            rx,
            control,
            handle: Some(handle),
        })
    }

    pub fn control(&self) -> Arc<SamplerControl> {
        Arc::clone(&self.control)
    }

    /// Wait up to `timeout` for the next sample.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<Sample>> {
        match self.rx.recv_timeout(timeout) {
            Ok(s) => Ok(Some(s)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(CoreError::SamplerStopped),
        }
    }

    /// Drain everything currently queued.
    pub fn try_drain(&self) -> Vec<Sample> {
        self.rx.try_iter().collect()
    }

    /// Stop the thread and wait for it to finish.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.control.signal.stop();
        if let Some(h) = self.handle.take()
            && h.join().is_err()
        {
            tracing::error!("sampler thread panicked");
        }
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run(
    mut source: Box<dyn MemorySource>,
    config: SamplerConfig,
    ctl: Arc<SamplerControl>,
    tx: SyncSender<Sample>,
) {
    source.on_sampler_thread_start();
    let mut seq: u64 = 0;
    let mut tick: u64 = 0;
    // (start of the previous tick, interval that was in effect after it)
    let mut last_tick: Option<(Instant, Duration)> = None;
    if !config.sample_immediately && ctl.signal.sleep(ctl.interval()) {
        return;
    }
    loop {
        if ctl.signal.is_stopped() {
            return;
        }
        let interval = ctl.interval();
        if ctl.is_paused() {
            // Paused: do not collect, and treat the resume as a gap.
            last_tick = None;
            if ctl.signal.sleep(interval) {
                return;
            }
            continue;
        }
        let started = Instant::now();
        // Judge the spacing against the longer of the old and new interval,
        // so switching e.g. from 10 s to 2 s is not mistaken for a gap.
        let gap = last_tick.is_some_and(|(prev, prev_interval)| {
            started.duration_since(prev).as_secs_f64()
                > interval.max(prev_interval).as_secs_f64() * GAP_FACTOR
        });
        last_tick = Some((started, interval));

        let processes = config.process_every > 0 && tick % u64::from(config.process_every) == 0;
        let deep = if processes && config.deep_every > 0 && tick % u64::from(config.deep_every) == 0
        {
            ctl.deep_targets()
        } else {
            Vec::new()
        };
        let req = SampleRequest { processes, deep };
        let mut sample = source.sample(&req);
        sample.seq = seq;
        sample.gap_before = gap;
        seq = seq.wrapping_add(1);
        tick = tick.wrapping_add(1);
        if gap {
            ctl.stats.gaps.fetch_add(1, Ordering::Relaxed);
        }
        ctl.stats
            .last_collect_micros
            .store(sample.collect_micros, Ordering::Relaxed);

        match tx.try_send(sample) {
            Ok(()) => {
                ctl.stats.produced.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Full(_)) => {
                ctl.stats.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => return,
        }

        // Sleep until the next tick, measured from the start of this one so
        // collection cost does not stretch the interval.
        let elapsed = started.elapsed();
        let wait = interval.saturating_sub(elapsed);
        if ctl.signal.sleep(wait) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metric::Metric;
    use crate::model::*;
    use crate::time::UtcTime;
    use std::sync::atomic::AtomicUsize;

    struct FakeSource {
        calls: Arc<AtomicUsize>,
        delay: Duration,
    }

    impl MemorySource for FakeSource {
        fn platform(&self) -> PlatformInfo {
            PlatformInfo {
                os: OsFamily::Other,
                os_version: None,
                kernel_version: None,
                arch: "test".into(),
                logical_cpus: 1,
                page_size: None,
                adapter: "fake".into(),
            }
        }
        fn capabilities(&mut self) -> Vec<Capability> {
            Vec::new()
        }
        fn system(&mut self) -> SystemSnapshot {
            self.calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            let mut s = SystemSnapshot::empty(UtcTime::now());
            s.total_bytes = Metric::exact(100, "fake");
            s
        }
        fn processes(&mut self) -> Result<Vec<ProcessSample>> {
            Ok(Vec::new())
        }
        fn inspect(&mut self, identity: ProcessIdentity) -> Result<ProcessSample> {
            Err(CoreError::ProcessNotFound { pid: identity.pid })
        }
        fn identify(&mut self, pid: u32) -> Result<ProcessIdentity> {
            Err(CoreError::ProcessNotFound { pid })
        }
        fn self_usage(&mut self) -> Option<SelfUsage> {
            None
        }
    }

    fn fast_config() -> SamplerConfig {
        SamplerConfig {
            interval: Duration::from_millis(1),
            channel_capacity: 2,
            ..SamplerConfig::default()
        }
    }

    #[test]
    fn interval_is_clamped() {
        assert_eq!(clamp_interval(Duration::from_millis(10)), MIN_INTERVAL);
        assert_eq!(clamp_interval(Duration::from_secs(600)), MAX_INTERVAL);
        assert_eq!(
            clamp_interval(Duration::from_secs(5)),
            Duration::from_secs(5)
        );
    }

    #[test]
    fn produces_first_sample_immediately_and_stops_promptly() {
        let calls = Arc::new(AtomicUsize::new(0));
        let s = Sampler::spawn(
            Box::new(FakeSource {
                calls: Arc::clone(&calls),
                delay: Duration::ZERO,
            }),
            fast_config(),
        )
        .unwrap();
        let first = s.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(first.seq, 0);
        assert_eq!(first.system.total_bytes.value(), Some(100));
        let t = Instant::now();
        s.stop();
        // Interval is clamped to 1 s, but stop must interrupt the sleep.
        assert!(
            t.elapsed() < Duration::from_millis(900),
            "{:?}",
            t.elapsed()
        );
    }

    #[test]
    fn slow_consumer_drops_instead_of_queuing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let s = Sampler::spawn(
            Box::new(FakeSource {
                calls: Arc::clone(&calls),
                delay: Duration::ZERO,
            }),
            fast_config(),
        )
        .unwrap();
        let ctl = s.control();
        // Force a very short interval by bypassing the clamp for the test.
        ctl.interval_ms.store(1, Ordering::Relaxed);
        ctl.signal.nudge();
        let deadline = Instant::now() + Duration::from_secs(5);
        while ctl.stats.dropped.load(Ordering::Relaxed) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ctl.stats.dropped.load(Ordering::Relaxed) > 0);
        assert!(s.try_drain().len() <= 2, "channel must stay bounded");
        s.stop();
    }

    #[test]
    fn pause_stops_collection() {
        let calls = Arc::new(AtomicUsize::new(0));
        let s = Sampler::spawn(
            Box::new(FakeSource {
                calls: Arc::clone(&calls),
                delay: Duration::ZERO,
            }),
            fast_config(),
        )
        .unwrap();
        let ctl = s.control();
        let _ = s.recv_timeout(Duration::from_secs(5)).unwrap();
        ctl.set_paused(true);
        ctl.interval_ms.store(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(20));
        let before = calls.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        assert!(calls.load(Ordering::SeqCst) <= before + 1);
        assert!(ctl.is_paused());
        drop(s); // Drop also stops the thread.
    }

    #[test]
    fn gap_is_flagged_after_stall() {
        let calls = Arc::new(AtomicUsize::new(0));
        // Collection takes longer than 2.5x the (forced) interval.
        let s = Sampler::spawn(
            Box::new(FakeSource {
                calls: Arc::clone(&calls),
                delay: Duration::from_millis(30),
            }),
            SamplerConfig {
                channel_capacity: 16,
                ..fast_config()
            },
        )
        .unwrap();
        let ctl = s.control();
        ctl.interval_ms.store(5, Ordering::Relaxed);
        let mut saw_gap = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw_gap && Instant::now() < deadline {
            if let Some(sample) = s.recv_timeout(Duration::from_millis(500)).unwrap() {
                saw_gap |= sample.gap_before;
            }
        }
        assert!(saw_gap);
        s.stop();
    }

    #[test]
    fn shortening_the_interval_is_not_a_gap() {
        let calls = Arc::new(AtomicUsize::new(0));
        let s = Sampler::spawn(
            Box::new(FakeSource {
                calls: Arc::clone(&calls),
                delay: Duration::ZERO,
            }),
            SamplerConfig {
                interval: Duration::from_secs(3),
                channel_capacity: 16,
                ..SamplerConfig::default()
            },
        )
        .unwrap();
        let ctl = s.control();
        let first = s.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert!(!first.gap_before);
        // Wait well past 2.5 x the *new* interval, then shorten it: the
        // next sample follows the old 3 s schedule and is not a gap.
        std::thread::sleep(Duration::from_millis(2700));
        ctl.set_interval(Duration::from_secs(1));
        let next = s.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert!(
            !next.gap_before,
            "interval change must not be flagged as a gap"
        );
        assert_eq!(ctl.stats.gaps.load(Ordering::Relaxed), 0);
        s.stop();
    }
}
