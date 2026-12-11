//! macOS adapter: `sysinfo` for memory totals and processes, plus the
//! kernel's native pressure level via `sysctl`.
//!
//! Limitations in this release (documented in the capability matrix):
//! compressed memory, file cache and per-process physical footprint are not
//! read; processes of other users may be invisible without elevation.
//! This adapter has been compiled for macOS targets but not run on a Mac by
//! the AnyRAM CI of this release; see docs/platform-matrix.md.

use crate::sysinfo_procs::SysinfoProcs;
use anyram_core::metric::Metric;
use anyram_core::{
    Availability, Capability, CoreError, MemorySource, NativePressure, OsFamily, PlatformInfo,
    ProcessIdentity, ProcessSample, Result, SelfUsage, SystemSnapshot, time::UtcTime,
};
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

#[derive(Debug)]
pub struct MacSource {
    mem: Option<System>,
    procs: Option<SysinfoProcs>,
    platform: PlatformInfo,
}

/// Read `kern.memorystatus_vm_pressure_level` (1 normal, 2 warning, 4 critical).
fn native_pressure() -> Option<NativePressure> {
    let name = c"kern.memorystatus_vm_pressure_level";
    let mut value: libc::c_int = 0;
    let mut len: libc::size_t = size_of::<libc::c_int>();
    // SAFETY: `name` is a valid NUL-terminated C string; `value` and `len`
    // are valid writable pointers and `len` holds the buffer size. No new
    // value is written (null/0).
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast::<libc::c_void>(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    match value {
        1 => Some(NativePressure::Normal),
        2 => Some(NativePressure::Warning),
        4 => Some(NativePressure::Critical),
        _ => None,
    }
}

impl MacSource {
    pub fn new() -> Self {
        let procs = SysinfoProcs::new();
        let ncpu = procs.as_ref().map_or_else(
            || std::thread::available_parallelism().map_or(1, usize::from),
            SysinfoProcs::ncpu,
        );
        Self {
            mem: System::new_with_specifics(
                RefreshKind::nothing().with_memory(MemoryRefreshKind::everything()),
            )
            .ok(),
            procs,
            platform: PlatformInfo {
                os: OsFamily::Macos,
                os_version: System::long_os_version().ok(),
                kernel_version: System::kernel_version().ok(),
                arch: std::env::consts::ARCH.to_string(),
                logical_cpus: ncpu,
                page_size: None,
                adapter: "macos-sysinfo-sysctl".into(),
            },
        }
    }
}

impl Default for MacSource {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySource for MacSource {
    fn platform(&self) -> PlatformInfo {
        self.platform.clone()
    }

    fn capabilities(&mut self) -> Vec<Capability> {
        use Availability::*;
        vec![
            Capability::new("total_bytes", Available, Some("sysinfo (hw.memsize)"), None),
            Capability::new(
                "available_bytes",
                Available,
                Some("sysinfo (host VM statistics)"),
                Some("sysinfo's estimate; differs from Activity Monitor's 'Memory Used'"),
            ),
            Capability::new("free_bytes", Available, Some("sysinfo"), None),
            Capability::new(
                "cache_bytes",
                Unsupported,
                None,
                Some("file-backed page counts are not read in this release"),
            ),
            Capability::new(
                "swap",
                Available,
                Some("sysinfo (vm.swapusage)"),
                Some("macOS grows swap dynamically; usage alone is not a problem"),
            ),
            Capability::new(
                "commit",
                Unsupported,
                None,
                Some("macOS has no commit limit concept"),
            ),
            Capability::new(
                "native_pressure",
                if native_pressure().is_some() {
                    Available
                } else {
                    Unsupported
                },
                Some("sysctl kern.memorystatus_vm_pressure_level"),
                None,
            ),
            Capability::new(
                "compressed_bytes",
                Unsupported,
                None,
                Some("compressor page count is not read in this release"),
            ),
            Capability::new("psi", Unsupported, None, Some("Linux-only")),
            Capability::new(
                "paging",
                Unsupported,
                None,
                Some("not read in this release"),
            ),
            Capability::new("cgroup", Unsupported, None, Some("Linux-only")),
            Capability::new(
                "process.rss_bytes",
                Available,
                Some("sysinfo (proc_pidinfo)"),
                Some("RSS, not physical footprint as shown by Activity Monitor"),
            ),
            Capability::new(
                "process.physical_footprint",
                Unsupported,
                None,
                Some("needs proc_pid_rusage; not read in this release"),
            ),
            Capability::new(
                "process.cpu_percent",
                Available,
                Some("sysinfo"),
                Some("percentage of all logical CPUs"),
            ),
            Capability::new(
                "process.access",
                Available,
                Some("sysinfo"),
                Some(
                    "processes of other users may report no memory without elevation; they are marked partial, not zero",
                ),
            ),
        ]
    }

    fn system(&mut self) -> SystemSnapshot {
        let mut snap = SystemSnapshot::empty(UtcTime::now());
        match self.mem.as_mut() {
            Some(sys) => {
                sys.refresh_memory_specifics(MemoryRefreshKind::everything());
                let total = sys.total_memory();
                if total > 0 {
                    snap.total_bytes = Metric::exact(total, "sysinfo total_memory (hw.memsize)");
                    snap.available_bytes =
                        Metric::exact(sys.available_memory(), "sysinfo available_memory");
                    snap.free_bytes = Metric::exact(sys.free_memory(), "sysinfo free_memory");
                    snap.swap_total_bytes =
                        Metric::exact(sys.total_swap(), "sysinfo total_swap (vm.swapusage)");
                    snap.swap_used_bytes =
                        Metric::exact(sys.used_swap(), "sysinfo used_swap (vm.swapusage)");
                } else {
                    snap.total_bytes = Metric::error("sysinfo returned no memory information");
                }
            }
            None => snap.total_bytes = Metric::error("sysinfo initialisation failed"),
        }
        snap.derive_used_estimate();
        snap.cache_bytes = Metric::unsupported("file cache is not read on macOS in this release");
        snap.commit_used_bytes = Metric::unsupported("macOS has no commit charge");
        snap.commit_limit_bytes = Metric::unsupported("macOS has no commit limit");
        snap.compressed_bytes = Metric::unsupported("compressor size is not read in this release");
        snap.psi = Metric::unsupported("PSI is Linux-only");
        snap.paging = Metric::unsupported("paging counters are not read in this release");
        snap.native_pressure = match native_pressure() {
            Some(p) => Metric::exact(p, "sysctl kern.memorystatus_vm_pressure_level"),
            None => Metric::unsupported("kern.memorystatus_vm_pressure_level unavailable"),
        };
        snap
    }

    fn processes(&mut self) -> Result<Vec<ProcessSample>> {
        let procs = self
            .procs
            .as_mut()
            .ok_or_else(|| CoreError::Platform("process enumeration unavailable".into()))?;
        Ok(procs.refresh_all())
    }

    fn inspect(&mut self, identity: ProcessIdentity) -> Result<ProcessSample> {
        let procs = self
            .procs
            .as_mut()
            .ok_or_else(|| CoreError::Platform("process enumeration unavailable".into()))?;
        let s = procs
            .refresh_one(identity.pid)
            .ok_or(CoreError::ProcessNotFound { pid: identity.pid })?;
        if identity.start_time_ms.is_some() && s.identity.start_time_ms != identity.start_time_ms {
            return Err(CoreError::ProcessNotFound { pid: identity.pid });
        }
        Ok(s)
    }

    fn identify(&mut self, pid: u32) -> Result<ProcessIdentity> {
        let procs = self
            .procs
            .as_mut()
            .ok_or_else(|| CoreError::Platform("process enumeration unavailable".into()))?;
        procs
            .refresh_one(pid)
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
