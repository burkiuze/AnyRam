//! Generic adapter for platforms without a dedicated implementation:
//! `sysinfo` only, every platform-specific metric reported as unsupported.

use crate::sysinfo_procs::SysinfoProcs;
use anyram_core::metric::Metric;
use anyram_core::{
    Availability, Capability, CoreError, MemorySource, OsFamily, PlatformInfo, ProcessIdentity,
    ProcessSample, Result, SelfUsage, SystemSnapshot, time::UtcTime,
};
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

#[derive(Debug)]
pub struct GenericSource {
    mem: Option<System>,
    procs: Option<SysinfoProcs>,
}

impl GenericSource {
    pub fn new() -> Self {
        Self {
            mem: System::new_with_specifics(
                RefreshKind::nothing().with_memory(MemoryRefreshKind::everything()),
            )
            .ok(),
            procs: SysinfoProcs::new(),
        }
    }
}

impl Default for GenericSource {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySource for GenericSource {
    fn platform(&self) -> PlatformInfo {
        PlatformInfo {
            os: OsFamily::current(),
            os_version: System::long_os_version().ok(),
            kernel_version: System::kernel_version().ok(),
            arch: std::env::consts::ARCH.to_string(),
            logical_cpus: self.procs.as_ref().map_or(1, SysinfoProcs::ncpu),
            page_size: None,
            adapter: "generic-sysinfo".into(),
        }
    }

    fn capabilities(&mut self) -> Vec<Capability> {
        vec![
            Capability::new(
                "total_bytes",
                Availability::Available,
                Some("sysinfo"),
                None,
            ),
            Capability::new(
                "available_bytes",
                Availability::Available,
                Some("sysinfo"),
                Some("definition depends on the platform"),
            ),
            Capability::new(
                "platform_specific",
                Availability::Unsupported,
                None,
                Some("no dedicated adapter for this OS"),
            ),
        ]
    }

    fn system(&mut self) -> SystemSnapshot {
        let mut snap = SystemSnapshot::empty(UtcTime::now());
        if let Some(sys) = self.mem.as_mut() {
            sys.refresh_memory_specifics(MemoryRefreshKind::everything());
            if sys.total_memory() > 0 {
                snap.total_bytes = Metric::exact(sys.total_memory(), "sysinfo");
                snap.available_bytes = Metric::exact(sys.available_memory(), "sysinfo");
                snap.free_bytes = Metric::exact(sys.free_memory(), "sysinfo");
                snap.swap_total_bytes = Metric::exact(sys.total_swap(), "sysinfo");
                snap.swap_used_bytes = Metric::exact(sys.used_swap(), "sysinfo");
            }
        }
        snap.derive_used_estimate();
        let u = || Metric::unsupported("no dedicated adapter for this OS");
        snap.cache_bytes = u();
        snap.commit_used_bytes = u();
        snap.commit_limit_bytes = u();
        snap.compressed_bytes = u();
        snap.psi = Metric::unsupported("no dedicated adapter for this OS");
        snap.native_pressure = Metric::unsupported("no dedicated adapter for this OS");
        snap.paging = Metric::unsupported("no dedicated adapter for this OS");
        snap
    }

    fn processes(&mut self) -> Result<Vec<ProcessSample>> {
        Ok(self
            .procs
            .as_mut()
            .ok_or_else(|| CoreError::Platform("process enumeration unavailable".into()))?
            .refresh_all())
    }

    fn inspect(&mut self, identity: ProcessIdentity) -> Result<ProcessSample> {
        let s = self
            .procs
            .as_mut()
            .and_then(|p| p.refresh_one(identity.pid))
            .ok_or(CoreError::ProcessNotFound { pid: identity.pid })?;
        if identity.start_time_ms.is_some() && s.identity.start_time_ms != identity.start_time_ms {
            return Err(CoreError::ProcessNotFound { pid: identity.pid });
        }
        Ok(s)
    }

    fn identify(&mut self, pid: u32) -> Result<ProcessIdentity> {
        self.procs
            .as_mut()
            .and_then(|p| p.refresh_one(pid))
            .map(|s| s.identity)
            .ok_or(CoreError::ProcessNotFound { pid })
    }

    fn self_usage(&mut self) -> Option<SelfUsage> {
        let pid = std::process::id();
        let s = self.procs.as_mut()?.refresh_one(pid)?;
        Some(SelfUsage {
            pid,
            rss_bytes: s.rss_bytes,
            cpu_percent: s.cpu_percent,
        })
    }
}
