//! Windows adapter: native memory APIs plus `sysinfo` for enumeration/CPU.
//!
//! Semantics (see `docs/metrics.md`):
//! * `rss_bytes` = working set (`WorkingSetSize`), includes shared pages;
//! * `private_commit_bytes` = private bytes (`PrivateUsage`), committed
//!   private memory that may be paged out — not the same as working set;
//! * `private_working_set_bytes` = `PrivateWorkingSetSize` (1809+);
//! * `page_faults` counts soft and hard faults; it is **not** disk I/O.

mod ffi;

use crate::sysinfo_procs::SysinfoProcs;
use anyram_core::metric::Metric;
use anyram_core::{
    AccessStatus, Availability, Capability, CoreError, MemorySource, OsFamily, PlatformInfo,
    ProcessIdentity, ProcessSample, Result, SelfUsage, SystemSnapshot, time::UtcTime,
};

#[derive(Debug)]
pub struct WindowsSource {
    procs: Option<SysinfoProcs>,
    platform: PlatformInfo,
}

impl WindowsSource {
    pub fn new() -> Self {
        let procs = SysinfoProcs::new();
        let ncpu = procs.as_ref().map_or_else(
            || std::thread::available_parallelism().map_or(1, usize::from),
            SysinfoProcs::ncpu,
        );
        let page_size = ffi::performance_info().map(|p| p.page_size);
        Self {
            platform: PlatformInfo {
                os: OsFamily::Windows,
                os_version: sysinfo::System::long_os_version().ok(),
                kernel_version: sysinfo::System::kernel_version().ok(),
                arch: std::env::consts::ARCH.to_string(),
                logical_cpus: ncpu,
                page_size,
                adapter: "windows-native".into(),
            },
            procs,
        }
    }

    fn enrich(s: &mut ProcessSample) {
        let Some(h) = ffi::ProcessHandle::open_limited(s.pid()) else {
            s.rss_bytes = None;
            s.virtual_bytes = None;
            s.identity.start_time_ms = None;
            s.access = AccessStatus::Denied;
            return;
        };
        s.identity.start_time_ms = h.creation_time_ms();
        match h.memory_counters() {
            Some(m) => {
                s.rss_bytes = Some(m.working_set);
                s.private_commit_bytes = Some(m.private_usage);
                s.private_working_set_bytes = m.private_working_set;
                s.page_faults = Some(m.page_faults);
                s.access = AccessStatus::Full;
            }
            None => s.access = AccessStatus::Partial,
        }
    }
}

impl Default for WindowsSource {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySource for WindowsSource {
    fn platform(&self) -> PlatformInfo {
        self.platform.clone()
    }

    fn capabilities(&mut self) -> Vec<Capability> {
        use Availability::*;
        vec![
            Capability::new(
                "total_bytes",
                Available,
                Some("GlobalMemoryStatusEx.ullTotalPhys"),
                None,
            ),
            Capability::new(
                "available_bytes",
                Available,
                Some("GlobalMemoryStatusEx.ullAvailPhys"),
                Some("standby + free + zero page lists"),
            ),
            Capability::new(
                "free_bytes",
                Unsupported,
                None,
                Some(
                    "free/zero page list sizes need NtQuerySystemInformation; not read in this release",
                ),
            ),
            Capability::new(
                "cache_bytes",
                Available,
                Some("GetPerformanceInfo.SystemCache"),
                Some("standby list + system working set; overlaps available_bytes"),
            ),
            Capability::new(
                "commit",
                Available,
                Some("GetPerformanceInfo.CommitTotal/CommitLimit"),
                Some("commit limit = RAM + page files; reaching it causes allocation failures"),
            ),
            Capability::new(
                "swap",
                Unsupported,
                None,
                Some(
                    "Windows exposes commit charge, not a swap figure; page file usage is not read in this release",
                ),
            ),
            Capability::new("psi", Unsupported, None, Some("Linux-only")),
            Capability::new(
                "native_pressure",
                Unsupported,
                None,
                Some(
                    "no documented system-wide pressure API is used; pressure is derived from available memory and commit",
                ),
            ),
            Capability::new(
                "paging",
                Unsupported,
                None,
                Some("paging rates need performance counters; not read in this release"),
            ),
            Capability::new(
                "compressed_bytes",
                Unsupported,
                None,
                Some("memory compression store size is not read in this release"),
            ),
            Capability::new("cgroup", Unsupported, None, Some("Linux-only")),
            Capability::new(
                "process.rss_bytes",
                Available,
                Some("GetProcessMemoryInfo.WorkingSetSize"),
                Some("working set includes shared pages"),
            ),
            Capability::new(
                "process.private_commit_bytes",
                Available,
                Some("GetProcessMemoryInfo.PrivateUsage"),
                Some("private bytes; may be paged out, differs from working set"),
            ),
            Capability::new(
                "process.private_working_set_bytes",
                Available,
                Some("PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize"),
                Some("Windows 10 1809+"),
            ),
            Capability::new(
                "process.page_faults",
                Available,
                Some("PageFaultCount"),
                Some("soft + hard faults; not disk I/O"),
            ),
            Capability::new("process.pss_bytes", Unsupported, None, Some("Linux-only")),
            Capability::new(
                "process.cpu_percent",
                Available,
                Some("sysinfo"),
                Some("percentage of all logical CPUs"),
            ),
            Capability::new(
                "process.access",
                Available,
                Some("OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)"),
                Some(
                    "protected and other users' processes may be partially visible without elevation; AnyRAM does not request elevation",
                ),
            ),
        ]
    }

    fn system(&mut self) -> SystemSnapshot {
        let mut snap = SystemSnapshot::empty(UtcTime::now());
        match ffi::global_memory_status() {
            Some(m) => {
                snap.total_bytes = Metric::exact(m.total_phys, "GlobalMemoryStatusEx.ullTotalPhys");
                snap.available_bytes =
                    Metric::exact(m.avail_phys, "GlobalMemoryStatusEx.ullAvailPhys");
            }
            None => {
                snap.total_bytes = Metric::error("GlobalMemoryStatusEx failed");
                snap.available_bytes = Metric::error("GlobalMemoryStatusEx failed");
            }
        }
        snap.derive_used_estimate();
        snap.free_bytes = Metric::unsupported("free/zero page lists are not read in this release");
        match ffi::performance_info() {
            Some(p) => {
                let put = |v: Option<u64>, src: &str| match v {
                    Some(v) => Metric::exact(v, src),
                    None => Metric::error(format!("{src} overflowed")),
                };
                snap.commit_used_bytes = put(p.commit_total, "GetPerformanceInfo.CommitTotal");
                snap.commit_limit_bytes = put(p.commit_limit, "GetPerformanceInfo.CommitLimit");
                snap.cache_bytes = put(p.system_cache, "GetPerformanceInfo.SystemCache");
                snap.process_count = Some(u64::from(p.process_count));
                snap.commit_limit_enforced = Some(true);
            }
            None => {
                snap.commit_used_bytes = Metric::error("GetPerformanceInfo failed");
                snap.commit_limit_bytes = Metric::error("GetPerformanceInfo failed");
                snap.cache_bytes = Metric::error("GetPerformanceInfo failed");
            }
        }
        let swap = "Windows reports commit charge instead of swap; see commit_used_bytes";
        snap.swap_total_bytes = Metric::unsupported(swap);
        snap.swap_used_bytes = Metric::unsupported(swap);
        snap.compressed_bytes =
            Metric::unsupported("memory compression store size is not read in this release");
        snap.psi = Metric::unsupported("PSI is Linux-only");
        snap.native_pressure =
            Metric::unsupported("no system-wide pressure API is used on Windows");
        snap.paging = Metric::unsupported("paging rates need performance counters");
        snap
    }

    fn processes(&mut self) -> Result<Vec<ProcessSample>> {
        let procs = self
            .procs
            .as_mut()
            .ok_or_else(|| CoreError::Platform("process enumeration unavailable".into()))?;
        let mut list = procs.refresh_all();
        for s in &mut list {
            if s.pid() == 0 || s.pid() == 4 {
                // System Idle Process and System: not openable, kernel-owned.
                s.rss_bytes = None;
                s.identity.start_time_ms = None;
                s.access = AccessStatus::Denied;
                continue;
            }
            Self::enrich(s);
        }
        Ok(list)
    }

    fn inspect(&mut self, identity: ProcessIdentity) -> Result<ProcessSample> {
        let procs = self
            .procs
            .as_mut()
            .ok_or_else(|| CoreError::Platform("process enumeration unavailable".into()))?;
        let mut s = procs
            .refresh_one(identity.pid)
            .ok_or(CoreError::ProcessNotFound { pid: identity.pid })?;
        Self::enrich(&mut s);
        if identity.start_time_ms.is_some() && s.identity.start_time_ms != identity.start_time_ms {
            return Err(CoreError::ProcessNotFound { pid: identity.pid });
        }
        Ok(s)
    }

    fn identify(&mut self, pid: u32) -> Result<ProcessIdentity> {
        let h = ffi::ProcessHandle::open_limited(pid).ok_or(CoreError::ProcessNotFound { pid })?;
        Ok(ProcessIdentity {
            pid,
            start_time_ms: h.creation_time_ms(),
        })
    }

    fn self_usage(&mut self) -> Option<SelfUsage> {
        let pid = std::process::id();
        let mut s = self.procs.as_mut()?.refresh_one(pid)?;
        Self::enrich(&mut s);
        Some(SelfUsage {
            pid,
            rss_bytes: s.rss_bytes,
            cpu_percent: s.cpu_percent,
        })
    }

    fn on_sampler_thread_start(&mut self) {
        ffi::lower_thread_priority();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_conversion() {
        assert_eq!(ffi::filetime_to_unix_ms(116_444_736_000_000_000), Some(0));
        assert_eq!(
            ffi::filetime_to_unix_ms(116_444_736_000_000_000 + 10_000),
            Some(1)
        );
        assert_eq!(ffi::filetime_to_unix_ms(0), None);
        assert_eq!(ffi::filetime_to_unix_ms(1), None);
    }

    #[test]
    fn real_windows_smoke() {
        let mut src = WindowsSource::new();
        let snap = src.system();
        assert!(snap.total_bytes.is_available());
        assert!(snap.commit_limit_bytes.is_available());
        let procs = src.processes().unwrap();
        let me = procs
            .iter()
            .find(|p| p.pid() == std::process::id())
            .unwrap();
        assert!(me.rss_bytes.is_some());
        assert!(me.private_commit_bytes.is_some());
        assert!(me.identity.start_time_ms.is_some());
    }
}
