//! The trait every platform adapter implements.

use crate::error::Result;
use crate::model::{
    Capability, PlatformInfo, ProcessIdentity, ProcessSample, SelfUsage, SystemSnapshot,
};
use crate::time::UtcTime;
use serde::{Deserialize, Serialize};

/// What a single sampling pass should collect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SampleRequest {
    /// Enumerate processes (cheap-ish; skip when only system totals are needed).
    pub processes: bool,
    /// Processes for which expensive metrics (Linux `smaps_rollup` PSS/USS)
    /// should be collected in this pass. Identities whose start time does
    /// not match the live process are skipped.
    pub deep: Vec<ProcessIdentity>,
}

/// The result of one sampling pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Monotonically increasing sequence number within one sampler.
    pub seq: u64,
    pub system: SystemSnapshot,
    /// `None` when processes were not requested in this pass.
    pub processes: Option<Vec<ProcessSample>>,
    pub self_usage: Option<SelfUsage>,
    /// `true` when the time since the previous sample was much longer than
    /// the configured interval (suspend/resume, stall). Rates spanning a
    /// gap must not be computed.
    pub gap_before: bool,
    /// Wall time spent collecting this sample, in microseconds.
    pub collect_micros: u64,
}

impl Sample {
    pub fn timestamp(&self) -> UtcTime {
        self.system.timestamp
    }
}

/// A source of memory measurements for one operating system.
///
/// Implementations must be cheap to call every few seconds, must not panic
/// on permission errors or vanished processes, and must report unsupported
/// metrics as such rather than as zero.
pub trait MemorySource: Send {
    /// Static platform facts.
    fn platform(&self) -> PlatformInfo;

    /// Capability matrix as probed on this machine right now.
    fn capabilities(&mut self) -> Vec<Capability>;

    /// System-wide memory snapshot.
    fn system(&mut self) -> SystemSnapshot;

    /// All visible processes with the standard (non-expensive) metrics.
    ///
    /// CPU percentages need two calls separated by time; the first call
    /// returns `cpu_percent: None`.
    fn processes(&mut self) -> Result<Vec<ProcessSample>>;

    /// One process with every metric available, including expensive ones.
    /// Fails with `ProcessNotFound` if the PID is gone or its start time no
    /// longer matches `identity` (PID reuse).
    fn inspect(&mut self, identity: ProcessIdentity) -> Result<ProcessSample>;

    /// Resolve a bare PID to its current identity.
    fn identify(&mut self, pid: u32) -> Result<ProcessIdentity>;

    /// AnyRAM's own resource usage.
    fn self_usage(&mut self) -> Option<SelfUsage>;

    /// Called once on the sampler thread before the first sample; adapters
    /// use it to lower the thread's scheduling priority.
    fn on_sampler_thread_start(&mut self) {}

    /// Collect one full sample.
    fn sample(&mut self, req: &SampleRequest) -> Sample {
        let started = std::time::Instant::now();
        let system = self.system();
        let processes = if req.processes {
            match self.processes() {
                Ok(mut list) => {
                    for id in &req.deep {
                        if let Ok(deep) = self.inspect(*id)
                            && let Some(p) = list.iter_mut().find(|p| p.identity == *id)
                        {
                            p.pss_bytes = deep.pss_bytes;
                            p.uss_bytes = deep.uss_bytes;
                        }
                    }
                    Some(list)
                }
                Err(e) => {
                    tracing::warn!("process enumeration failed: {e}");
                    None
                }
            }
        } else {
            None
        };
        let self_usage = match &processes {
            Some(list) => {
                let me = std::process::id();
                list.iter().find(|p| p.pid() == me).map(|p| SelfUsage {
                    pid: me,
                    rss_bytes: p.rss_bytes,
                    cpu_percent: p.cpu_percent,
                })
            }
            None => self.self_usage(),
        };
        Sample {
            seq: 0,
            system,
            processes,
            self_usage,
            gap_before: false,
            collect_micros: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
        }
    }
}
