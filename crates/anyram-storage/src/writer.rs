//! Background storage writer.
//!
//! Samples are handed over through a bounded channel and written in
//! batches on a dedicated thread, so neither the sampler nor a UI thread
//! ever waits for disk I/O. If the database is unavailable (disk full,
//! locked, corrupt) live monitoring continues: the writer counts the lost
//! samples, records a gap once the database works again and exposes the
//! problem through [`StorageStatus`].

use crate::store::Store;
use anyram_analysis::AlertEvent;
use anyram_core::config::HistoryConfig;
use anyram_core::source::Sample;
use anyram_core::{PressureLevel, time::UtcTime};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

enum Msg {
    Sample(Box<Sample>, Option<PressureLevel>),
    Alert(AlertEvent),
    Flush(SyncSender<()>),
    DeleteAll(SyncSender<Result<(), String>>),
    Shutdown,
}

/// Health of the history writer, readable from any thread.
#[derive(Debug, Default)]
pub struct StorageStatus {
    pub written: AtomicU64,
    /// Samples lost because the channel was full or writes failed.
    pub lost: AtomicU64,
    pub degraded: AtomicBool,
    last_error: Mutex<Option<String>>,
}

impl StorageStatus {
    pub fn last_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_error(&self, e: Option<String>) {
        self.degraded.store(e.is_some(), Ordering::Relaxed);
        *self
            .last_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = e;
    }
}

#[derive(Debug)]
pub struct StorageWriter {
    tx: SyncSender<Msg>,
    status: Arc<StorageStatus>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Msg::Sample(..) => "Sample",
            Msg::Alert(_) => "Alert",
            Msg::Flush(_) => "Flush",
            Msg::DeleteAll(_) => "DeleteAll",
            Msg::Shutdown => "Shutdown",
        })
    }
}

const BATCH_MAX: usize = 30;
const BATCH_AGE: Duration = Duration::from_secs(10);
const MAINTAIN_EVERY: Duration = Duration::from_secs(15 * 60);

impl StorageWriter {
    /// Start the writer thread around an already opened store.
    pub fn spawn(store: Store, config: HistoryConfig) -> std::io::Result<Self> {
        let (tx, rx) = sync_channel(256);
        let status = Arc::new(StorageStatus::default());
        let st = Arc::clone(&status);
        let handle = std::thread::Builder::new()
            .name("anyram-storage".into())
            .spawn(move || run(store, config, rx, st))?;
        Ok(Self {
            tx,
            status,
            handle: Some(handle),
        })
    }

    pub fn status(&self) -> Arc<StorageStatus> {
        Arc::clone(&self.status)
    }

    /// Queue a sample; never blocks. Drops (and counts) when the queue is full.
    pub fn submit(&self, sample: Sample, level: Option<PressureLevel>) {
        match self.tx.try_send(Msg::Sample(Box::new(sample), level)) {
            Ok(()) => {}
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.status.lost.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    pub fn alert(&self, e: AlertEvent) {
        let _ = self.tx.try_send(Msg::Alert(e));
    }

    /// Write everything queued so far and wait (bounded) for completion.
    pub fn flush(&self, timeout: Duration) -> bool {
        let (tx, rx) = sync_channel(1);
        if self.tx.send(Msg::Flush(tx)).is_err() {
            return false;
        }
        rx.recv_timeout(timeout).is_ok()
    }

    /// Delete all stored history (explicit user action).
    pub fn delete_all(&self, timeout: Duration) -> Result<(), String> {
        let (tx, rx) = sync_channel(1);
        self.tx
            .send(Msg::DeleteAll(tx))
            .map_err(|_| "storage writer stopped".to_string())?;
        rx.recv_timeout(timeout)
            .map_err(|_| "timed out".to_string())?
    }

    /// Flush and stop the thread.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(h) = self.handle.take()
            && h.join().is_err()
        {
            tracing::error!("storage thread panicked");
        }
    }
}

impl Drop for StorageWriter {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(mut store: Store, cfg: HistoryConfig, rx: Receiver<Msg>, status: Arc<StorageStatus>) {
    let per_sample = usize::try_from(cfg.processes_per_sample).unwrap_or(50);
    let mut batch: Vec<(Sample, Option<PressureLevel>)> = Vec::new();
    let mut batch_started = Instant::now();
    let mut last_maintain = Instant::now();
    let mut lost_since_ok: u64 = 0;
    if let Err(e) = store.maintain(UtcTime::now(), &cfg) {
        tracing::warn!("history maintenance failed: {e}");
    }

    let write = |store: &mut Store,
                 batch: &mut Vec<(Sample, Option<PressureLevel>)>,
                 lost_since_ok: &mut u64| {
        if batch.is_empty() {
            return;
        }
        match store.insert_samples(batch, per_sample) {
            Ok(()) => {
                status
                    .written
                    .fetch_add(batch.len() as u64, Ordering::Relaxed);
                if *lost_since_ok > 0 {
                    let reason = format!("{} samples could not be written", lost_since_ok);
                    let _ = store.insert_gap(UtcTime::now(), &reason);
                    *lost_since_ok = 0;
                }
                status.set_error(None);
            }
            Err(e) => {
                tracing::warn!("history write failed: {e}");
                status.lost.fetch_add(batch.len() as u64, Ordering::Relaxed);
                *lost_since_ok += batch.len() as u64;
                status.set_error(Some(e.to_string()));
            }
        }
        batch.clear();
    };

    loop {
        let timeout = BATCH_AGE
            .saturating_sub(batch_started.elapsed())
            .max(Duration::from_millis(50));
        match rx.recv_timeout(timeout) {
            Ok(Msg::Sample(s, level)) => {
                if batch.is_empty() {
                    batch_started = Instant::now();
                }
                batch.push((*s, level));
                if batch.len() >= BATCH_MAX {
                    write(&mut store, &mut batch, &mut lost_since_ok);
                }
            }
            Ok(Msg::Alert(e)) => {
                if let Err(err) = store.insert_alert(&e) {
                    status.set_error(Some(err.to_string()));
                }
            }
            Ok(Msg::Flush(done)) => {
                write(&mut store, &mut batch, &mut lost_since_ok);
                let _ = done.send(());
            }
            Ok(Msg::DeleteAll(done)) => {
                batch.clear();
                let _ = done.send(store.delete_all().map_err(|e| e.to_string()));
            }
            Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                write(&mut store, &mut batch, &mut lost_since_ok);
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                if batch_started.elapsed() >= BATCH_AGE {
                    write(&mut store, &mut batch, &mut lost_since_ok);
                }
            }
        }
        if last_maintain.elapsed() >= MAINTAIN_EVERY {
            last_maintain = Instant::now();
            if let Err(e) = store.maintain(UtcTime::now(), &cfg) {
                tracing::warn!("history maintenance failed: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyram_core::SystemSnapshot;
    use anyram_core::metric::Metric;

    fn sample(t: i64) -> Sample {
        let mut s = SystemSnapshot::empty(UtcTime(t));
        s.total_bytes = Metric::exact(1, "t");
        Sample {
            seq: 0,
            system: s,
            processes: None,
            self_usage: None,
            gap_before: false,
            collect_micros: 0,
        }
    }

    #[test]
    fn batches_and_flushes_on_shutdown() {
        let now = UtcTime::now().as_millis();
        let path = std::env::temp_dir().join(format!("anyram-writer-{}/h.db", std::process::id()));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let w =
            StorageWriter::spawn(Store::open(&path).unwrap(), HistoryConfig::default()).unwrap();
        for i in 0..45 {
            w.submit(sample(now + i * 1000), None);
        }
        assert!(w.flush(Duration::from_secs(5)));
        assert_eq!(w.status().written.load(Ordering::Relaxed), 45);
        w.submit(sample(now + 100_000), None);
        let status = w.status();
        w.shutdown();
        assert_eq!(
            status.written.load(Ordering::Relaxed),
            46,
            "shutdown flushes"
        );
        let s = Store::open(&path).unwrap();
        assert_eq!(s.stats().unwrap().system_samples, 46);
        drop(s); // Windows cannot delete an open database
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn delete_all_through_writer() {
        let now = UtcTime::now().as_millis();
        let w = StorageWriter::spawn(Store::open_in_memory().unwrap(), HistoryConfig::default())
            .unwrap();
        w.submit(sample(now), None);
        assert!(w.flush(Duration::from_secs(5)));
        w.delete_all(Duration::from_secs(5)).unwrap();
        w.shutdown();
    }
}
