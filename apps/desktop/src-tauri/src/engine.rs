//! The desktop engine: one sampler thread, one analysis worker, an optional
//! history writer. Everything the UI shows is read from here through typed
//! commands; the worker only emits a small, throttled "tick" event.

use crate::bench::BenchState;
use crate::dto::{AlertPayload, TickPayload};
use anyram_analysis::Analyzer;
use anyram_analysis::gaming::{CaptureBuilder, WorkloadCapture};
use anyram_core::config::Config;
use anyram_core::sampler::{Sampler, SamplerConfig, SamplerControl};
use anyram_core::source::Sample;
use anyram_core::time::UtcTime;
use anyram_core::{Capability, PlatformInfo, ProcessIdentity};
use anyram_storage::{StorageWriter, Store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// Name of the only event the backend emits.
pub const TICK_EVENT: &str = "anyram://tick";

/// Receives ticks; abstracted so the engine is testable without a window.
pub trait TickSink: Send + Sync + 'static {
    fn tick(&self, payload: TickPayload);
}

/// History persistence state.
#[derive(Debug, Default)]
pub struct StorageState {
    pub writer: Option<StorageWriter>,
    pub db_path: Option<PathBuf>,
    /// Why history is not being written, when it is not.
    pub error: Option<String>,
}

/// An in-progress gaming/workload capture.
#[derive(Debug)]
pub struct ActiveCapture {
    pub label: String,
    pub workload: Vec<String>,
    pub started: UtcTime,
    pub builder: CaptureBuilder,
}

#[derive(Debug, Default)]
pub struct GamingState {
    pub active: Option<ActiveCapture>,
    /// Finished captures of this session, newest last (bounded).
    pub finished: Vec<WorkloadCapture>,
}

pub struct Shared {
    pub platform: PlatformInfo,
    pub capabilities: Vec<Capability>,
    pub control: Arc<SamplerControl>,
    pub analyzer: Mutex<Analyzer>,
    pub config: Mutex<Config>,
    pub config_path: Option<PathBuf>,
    /// Set when the config file could not be read; defaults are in use.
    pub config_error: Option<String>,
    pub storage: Mutex<StorageState>,
    pub gaming: Mutex<GamingState>,
    pub bench: Mutex<BenchState>,
    pub watched: Mutex<Option<ProcessIdentity>>,
    pub visible: AtomicBool,
    pub last_sample: Mutex<Option<UtcTime>>,
    pub stop: AtomicBool,
}

/// Lock a mutex, recovering the data if a panicking thread poisoned it:
/// every value guarded here stays internally consistent between statements.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct Engine {
    pub shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Engine {
    /// Start sampling. Fails only if the sampler thread cannot be spawned.
    pub fn start(
        config: Config,
        config_path: Option<PathBuf>,
        config_error: Option<String>,
        db_path: Option<PathBuf>,
        sink: Arc<dyn TickSink>,
    ) -> Result<Self, String> {
        let mut source = anyram_platform::default_source();
        let platform = source.platform();
        let capabilities = source.capabilities();
        let analyzer = Analyzer::new(&config, &platform);
        let sampler = Sampler::spawn(
            source,
            SamplerConfig {
                interval: Duration::from_secs(u64::from(config.sampling.interval_secs)),
                process_every: 1,
                ..SamplerConfig::default()
            },
        )
        .map_err(|e| format!("could not start the sampler: {e}"))?;
        let control = sampler.control();
        let storage = open_storage(&config, db_path);
        let shared = Arc::new(Shared {
            platform,
            capabilities,
            control,
            analyzer: Mutex::new(analyzer),
            config: Mutex::new(config),
            config_path,
            config_error,
            storage: Mutex::new(storage),
            gaming: Mutex::new(GamingState::default()),
            bench: Mutex::new(BenchState::default()),
            watched: Mutex::new(None),
            visible: AtomicBool::new(true),
            last_sample: Mutex::new(None),
            stop: AtomicBool::new(false),
        });
        let worker_shared = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("anyram-analysis".into())
            .spawn(move || worker_loop(&worker_shared, sampler, sink.as_ref()))
            .map_err(|e| format!("could not start the analysis worker: {e}"))?;
        Ok(Self {
            shared,
            worker: Mutex::new(Some(worker)),
        })
    }

    /// Stop sampling, finish a running benchmark and flush history.
    /// Idempotent; called when the app exits.
    pub fn shutdown(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        crate::bench::stop_running(&self.shared, Duration::from_secs(3));
        if let Some(h) = lock(&self.worker).take() {
            let _ = h.join();
        }
        let writer = lock(&self.shared.storage).writer.take();
        if let Some(w) = writer {
            w.flush(Duration::from_secs(5));
            w.shutdown();
        }
    }

    /// Apply a validated configuration to the running engine.
    pub fn apply_config(&self, config: &Config) {
        let s = &self.shared;
        lock(&s.analyzer).set_config(config);
        let visible = s.visible.load(Ordering::Relaxed);
        s.control.set_interval(effective_interval(config, visible));
        let mut st = lock(&s.storage);
        if config.history.enabled {
            if st.writer.is_none() {
                let db = st.db_path.clone();
                *st = open_storage(config, db);
            }
        } else if let Some(w) = st.writer.take() {
            w.flush(Duration::from_secs(5));
            w.shutdown();
            st.error = None;
        }
        *lock(&s.config) = config.clone();
    }

    /// Window shown/hidden: sample less often while nobody is looking.
    pub fn set_visible(&self, visible: bool) {
        let s = &self.shared;
        s.visible.store(visible, Ordering::Relaxed);
        let cfg = lock(&s.config).clone();
        s.control.set_interval(effective_interval(&cfg, visible));
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn effective_interval(cfg: &Config, visible: bool) -> Duration {
    let secs = if visible {
        cfg.sampling.interval_secs
    } else {
        cfg.sampling
            .low_power_interval_secs
            .max(cfg.sampling.interval_secs)
    };
    Duration::from_secs(u64::from(secs))
}

fn open_storage(config: &Config, db_path: Option<PathBuf>) -> StorageState {
    if !config.history.enabled {
        return StorageState {
            writer: None,
            db_path,
            error: None,
        };
    }
    let Some(path) = db_path.clone() else {
        return StorageState {
            writer: None,
            db_path,
            error: Some("no application data directory is available".into()),
        };
    };
    // A broken or locked database never stops live monitoring and is never
    // deleted automatically.
    let result = Store::open(&path)
        .map_err(|e| e.to_string())
        .and_then(|store| {
            StorageWriter::spawn(store, config.history.clone()).map_err(|e| e.to_string())
        });
    match result {
        Ok(w) => StorageState {
            writer: Some(w),
            db_path,
            error: None,
        },
        Err(e) => {
            tracing::warn!("history disabled for this session: {e}");
            StorageState {
                writer: None,
                db_path,
                error: Some(e),
            }
        }
    }
}

fn worker_loop(s: &Shared, sampler: Sampler, sink: &dyn TickSink) {
    while !s.stop.load(Ordering::Relaxed) {
        match sampler.recv_timeout(Duration::from_millis(250)) {
            Ok(Some(sample)) => handle_sample(s, sample, sink),
            Ok(None) => {}
            Err(e) => {
                tracing::error!("sampler stopped: {e}");
                break;
            }
        }
    }
    sampler.stop();
}

fn handle_sample(s: &Shared, sample: Sample, sink: &dyn TickSink) {
    let seq = sample.seq;
    let gap = sample.gap_before;
    let t = sample.system.timestamp;
    let for_storage = sample.clone();
    let (event, level, gaming_input) = {
        let mut a = lock(&s.analyzer);
        let event = a.ingest(sample);
        let level = a.pressure().map(|p| p.level);
        let gaming_input = level.and_then(|lvl| {
            a.latest_snapshot()
                .map(|snap| (snap.clone(), lvl, a.latest_processes().map(<[_]>::to_vec)))
        });
        (event, level, gaming_input)
    };
    *lock(&s.last_sample) = Some(t);
    {
        let st = lock(&s.storage);
        if let Some(w) = &st.writer {
            w.submit(for_storage, level);
            if let Some(e) = &event {
                w.alert(e.clone());
            }
        }
    }
    if let Some((snap, lvl, procs)) = gaming_input {
        let mut g = lock(&s.gaming);
        if let Some(c) = g.active.as_mut() {
            c.builder.add(&snap, lvl, procs.as_deref());
        }
    }
    // Ticks are tiny and at most one per sample; skipped while hidden unless
    // the pressure level changed.
    if s.visible.load(Ordering::Relaxed) || event.is_some() {
        sink.tick(TickPayload {
            seq,
            t,
            gap_before: gap,
            level,
            alert: event.map(AlertPayload::from),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    struct ChannelSink(Mutex<mpsc::Sender<TickPayload>>);
    impl TickSink for ChannelSink {
        fn tick(&self, payload: TickPayload) {
            let _ = lock(&self.0).send(payload);
        }
    }

    #[test]
    fn engine_samples_ticks_and_shuts_down_cleanly() {
        let (tx, rx) = mpsc::channel();
        let mut cfg = Config::default();
        cfg.history.enabled = false;
        cfg.sampling.interval_secs = 1;
        let engine = Engine::start(
            cfg.clone(),
            None,
            None,
            None,
            Arc::new(ChannelSink(Mutex::new(tx))),
        )
        .expect("engine starts");
        let first = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("first tick");
        assert_eq!(first.seq, 0);
        let second = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("second tick");
        assert!(second.seq > first.seq);
        assert!(lock(&engine.shared.analyzer).latest_snapshot().is_some());

        // Hidden: sampling slows down and ticks stop (no level change).
        engine.set_visible(false);
        assert_eq!(engine.shared.control.interval(), Duration::from_secs(10));
        engine.set_visible(true);
        assert_eq!(engine.shared.control.interval(), Duration::from_secs(1));

        cfg.sampling.interval_secs = 3;
        engine.apply_config(&cfg);
        assert_eq!(engine.shared.control.interval(), Duration::from_secs(3));

        engine.shutdown();
        engine.shutdown(); // idempotent
        // The sampler is gone: no further ticks arrive.
        while rx.try_recv().is_ok() {}
        assert!(rx.recv_timeout(Duration::from_millis(1500)).is_err());
    }

    #[test]
    fn history_enabled_writes_and_survives_toggle() {
        let dir = std::env::temp_dir().join(format!("anyram-desktop-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let db = dir.join("history.db");
        let (tx, rx) = mpsc::channel();
        let mut cfg = Config::default();
        cfg.sampling.interval_secs = 1;
        let engine = Engine::start(
            cfg.clone(),
            None,
            None,
            Some(db.clone()),
            Arc::new(ChannelSink(Mutex::new(tx))),
        )
        .expect("engine starts");
        assert!(lock(&engine.shared.storage).writer.is_some());
        rx.recv_timeout(Duration::from_secs(10)).expect("tick");
        rx.recv_timeout(Duration::from_secs(10)).expect("tick");
        cfg.history.enabled = false;
        engine.apply_config(&cfg);
        assert!(lock(&engine.shared.storage).writer.is_none());
        let stats = Store::open(&db).expect("open").stats().expect("stats");
        assert!(stats.system_samples >= 1, "flushed on disable: {stats:?}");
        cfg.history.enabled = true;
        engine.apply_config(&cfg);
        assert!(lock(&engine.shared.storage).writer.is_some());
        engine.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
