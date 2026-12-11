//! Linux adapter: reads procfs and cgroup v2 directly.
//!
//! The root directories are configurable so the whole adapter can be run
//! against fixture trees in tests (`tests/fixtures/linux`).

pub mod parse;
mod sys;

use anyram_core::metric::Metric;
use anyram_core::{
    AccessStatus, Availability, Capability, CgroupMemory, CoreError, MemorySource, OsFamily,
    PlatformInfo, ProcessIdentity, ProcessSample, Result, SelfUsage, SystemSnapshot, time::UtcTime,
};
use parse::*;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Flag in `/proc/<pid>/stat` field 9 marking kernel threads.
const PF_KTHREAD: u64 = 0x0020_0000;

#[derive(Debug)]
pub struct LinuxSource {
    proc_root: PathBuf,
    sys_root: PathBuf,
    clk_tck: u64,
    ncpu: usize,
    uid: Option<u32>,
    boot_time_s: Option<u64>,
    /// Previous CPU tick totals per identity for CPU% deltas.
    cpu_prev: HashMap<(u32, u64), (u64, Instant)>,
    platform: PlatformInfo,
}

/// Fields from one `/proc/<pid>/stat` line.
#[derive(Debug, Clone, Default)]
struct Stat {
    comm: String,
    state: char,
    ppid: u32,
    flags: u64,
    cpu_ticks: u64,
    starttime: u64,
    vsize: u64,
}

fn parse_stat(text: &str) -> Option<Stat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let f: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // f[0] = state (field 3) ... field N is f[N-3].
    let g = |n: usize| f.get(n - 3).and_then(|v| v.parse::<u64>().ok());
    Some(Stat {
        comm,
        state: f.first()?.chars().next()?,
        ppid: u32::try_from(g(4)?).ok()?,
        flags: g(9)?,
        cpu_ticks: g(14)?.saturating_add(g(15)?),
        starttime: g(22)?,
        vsize: g(23)?,
    })
}

fn read(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

fn state_name(c: char) -> &'static str {
    match c {
        'R' => "running",
        'S' => "sleeping",
        'D' => "disk sleep",
        'Z' => "zombie",
        'T' => "stopped",
        't' => "tracing stop",
        'X' | 'x' => "dead",
        'I' => "idle",
        'K' => "wakekill",
        'W' => "waking",
        'P' => "parked",
        _ => "unknown",
    }
}

impl LinuxSource {
    /// Adapter reading the real `/proc` and `/sys`.
    pub fn new() -> Self {
        Self::with_roots("/proc", "/sys")
    }

    /// Adapter reading alternative roots (fixtures).
    pub fn with_roots(proc_root: impl Into<PathBuf>, sys_root: impl Into<PathBuf>) -> Self {
        let proc_root = proc_root.into();
        let sys_root = sys_root.into();
        let clk_tck = sys::clock_ticks().unwrap_or(100);
        let page_size = sys::page_size().unwrap_or(4096);
        let ncpu = std::thread::available_parallelism().map_or(1, usize::from);
        let boot_time_s = read(&proc_root.join("stat")).ok().and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("btime "))
                .and_then(|v| v.trim().parse().ok())
        });
        let kernel_version = read(&proc_root.join("sys/kernel/osrelease"))
            .ok()
            .map(|s| s.trim().to_string());
        let os_version = read(Path::new("/etc/os-release")).ok().and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string())
        });
        Self {
            platform: PlatformInfo {
                os: OsFamily::Linux,
                os_version,
                kernel_version,
                arch: std::env::consts::ARCH.to_string(),
                logical_cpus: ncpu,
                page_size: Some(page_size),
                adapter: "linux-procfs".into(),
            },
            proc_root,
            sys_root,
            clk_tck,
            ncpu,
            uid: sys::current_uid(),
            boot_time_s,
            cpu_prev: HashMap::new(),
        }
    }

    fn start_time_ms(&self, starttime_ticks: u64) -> Option<i64> {
        let boot = i64::try_from(self.boot_time_s?).ok()?;
        let ms_since_boot =
            i64::try_from(starttime_ticks.checked_mul(1000)? / self.clk_tck.max(1)).ok()?;
        boot.checked_mul(1000)?.checked_add(ms_since_boot)
    }

    fn cgroup(&self) -> Option<CgroupMemory> {
        let path = parse_self_cgroup_v2(&read(&self.proc_root.join("self/cgroup")).ok()?)?;
        let dir = self
            .sys_root
            .join("fs/cgroup")
            .join(path.trim_start_matches('/'));
        let limit_file = |name: &str| {
            read(&dir.join(name))
                .ok()
                .and_then(|t| parse_cgroup_limit(&t).ok())
        };
        let max = limit_file("memory.max")?; // no memory controller → None
        Some(CgroupMemory {
            path,
            limit_bytes: max,
            high_bytes: limit_file("memory.high").flatten(),
            current_bytes: limit_file("memory.current").flatten(),
            swap_limit_bytes: limit_file("memory.swap.max").flatten(),
            swap_current_bytes: limit_file("memory.swap.current").flatten(),
        })
    }

    fn read_process(&mut self, pid: u32, deep: bool, now: Instant) -> Option<ProcessSample> {
        let dir = self.proc_root.join(pid.to_string());
        let stat = parse_stat(&read(&dir.join("stat")).ok()?)?;
        if stat.flags & PF_KTHREAD != 0 {
            return None; // kernel threads have no user memory
        }
        let identity = ProcessIdentity {
            pid,
            start_time_ms: self.start_time_ms(stat.starttime),
        };
        let mut s = ProcessSample::new(identity, stat.comm.clone());
        s.parent_pid = Some(stat.ppid);
        s.status = Some(state_name(stat.state).to_string());
        s.virtual_bytes = (stat.vsize > 0).then_some(stat.vsize);

        // CPU% over the interval since the previous sample of the *same*
        // identity, normalised to all logical CPUs.
        let key = (pid, stat.starttime);
        if let Some((prev_ticks, prev_t)) = self.cpu_prev.get(&key) {
            let dt = now.duration_since(*prev_t).as_secs_f64();
            if dt > 0.05 && stat.cpu_ticks >= *prev_ticks {
                let used = (stat.cpu_ticks - prev_ticks) as f64 / self.clk_tck as f64;
                let pct = used / dt / self.ncpu.max(1) as f64 * 100.0;
                s.cpu_percent = Some(pct.clamp(0.0, 100.0) as f32);
            }
        }
        self.cpu_prev.insert(key, (stat.cpu_ticks, now));

        match read(&dir.join("status")) {
            Ok(text) => {
                let st = parse_proc_status(&text);
                s.rss_bytes = st.vm_rss;
                s.anon_rss_bytes = st.rss_anon;
                s.swap_bytes = st.vm_swap;
                if let Some(uid) = text
                    .lines()
                    .find_map(|l| l.strip_prefix("Uid:"))
                    .and_then(|v| v.split_whitespace().next())
                    .and_then(|v| v.parse::<u32>().ok())
                {
                    s.owned_by_current_user = self.uid.map(|me| me == uid);
                }
                if st.vm_rss.is_none() && stat.state != 'Z' {
                    s.access = AccessStatus::Partial;
                }
            }
            Err(e) if e.kind() == ErrorKind::PermissionDenied => s.access = AccessStatus::Denied,
            Err(_) => return None, // exited between reads
        }

        if deep {
            match read(&dir.join("smaps_rollup")) {
                Ok(text) => {
                    let r = parse_smaps_rollup(&text);
                    s.pss_bytes = r.pss;
                    s.uss_bytes = r.uss();
                }
                Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                    if s.access == AccessStatus::Full {
                        s.access = AccessStatus::Partial;
                    }
                }
                Err(_) => {}
            }
        }
        Some(s)
    }

    fn list_pids(&self) -> Result<Vec<u32>> {
        let mut pids = Vec::new();
        for entry in std::fs::read_dir(&self.proc_root)? {
            let Ok(entry) = entry else { continue };
            if let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            {
                pids.push(pid);
            }
        }
        pids.sort_unstable();
        Ok(pids)
    }
}

impl Default for LinuxSource {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySource for LinuxSource {
    fn platform(&self) -> PlatformInfo {
        self.platform.clone()
    }

    fn capabilities(&mut self) -> Vec<Capability> {
        use Availability::*;
        let meminfo = read(&self.proc_root.join("meminfo"))
            .ok()
            .map(|t| parse_meminfo(&t));
        let has = |p: &str| self.proc_root.join(p).exists();
        let psi = read(&self.proc_root.join("pressure/memory"));
        let overcommit = read(&self.proc_root.join("sys/vm/overcommit_memory"))
            .ok()
            .map(|s| s.trim().to_string());
        let cg = self.cgroup();
        let mut caps = vec![
            Capability::new(
                "total_bytes",
                if meminfo.as_ref().and_then(|m| m.mem_total).is_some() {
                    Available
                } else {
                    Error
                },
                Some("/proc/meminfo:MemTotal"),
                None,
            ),
            Capability::new(
                "available_bytes",
                if meminfo.as_ref().and_then(|m| m.mem_available).is_some() {
                    Available
                } else {
                    Unsupported
                },
                Some("/proc/meminfo:MemAvailable"),
                Some("kernel estimate of memory available without swapping (Linux >= 3.14)"),
            ),
            Capability::new(
                "free_bytes",
                Available,
                Some("/proc/meminfo:MemFree"),
                Some("unused memory; low values are normal"),
            ),
            Capability::new(
                "cache_bytes",
                Available,
                Some("/proc/meminfo:Cached+Buffers+SReclaimable-Shmem"),
                Some("largely reclaimable; overlaps available_bytes"),
            ),
            Capability::new(
                "swap",
                Available,
                Some("/proc/meminfo:SwapTotal,SwapFree"),
                Some("swap in use alone is not a problem"),
            ),
            Capability::new(
                "commit",
                Available,
                Some("/proc/meminfo:Committed_AS,CommitLimit"),
                Some(match overcommit.as_deref() {
                    Some("2") => "CommitLimit is enforced (vm.overcommit_memory=2)",
                    _ => "CommitLimit is informational; the kernel overcommits by default",
                }),
            ),
            match &psi {
                Ok(t) if parse_psi(t).is_some() => {
                    Capability::new("psi", Available, Some("/proc/pressure/memory"), None)
                }
                Ok(_) => Capability::new(
                    "psi",
                    Error,
                    Some("/proc/pressure/memory"),
                    Some("file present but unparsable"),
                ),
                Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                    Capability::new("psi", PermissionDenied, Some("/proc/pressure/memory"), None)
                }
                Err(_) => Capability::new(
                    "psi",
                    Unsupported,
                    None,
                    Some(
                        "kernel without PSI (CONFIG_PSI, Linux >= 4.20, or psi=0); pressure falls back to available ratio and swap activity",
                    ),
                ),
            },
            Capability::new(
                "paging",
                if has("vmstat") {
                    Available
                } else {
                    Unsupported
                },
                Some("/proc/vmstat:pswpin,pswpout,pgmajfault"),
                Some("major faults include file reads, not only swap"),
            ),
            Capability::new(
                "native_pressure",
                Unsupported,
                None,
                Some("Linux exposes PSI instead"),
            ),
            Capability::new(
                "compressed_bytes",
                Unsupported,
                None,
                Some("zram/zswap accounting is not reported in this release"),
            ),
            Capability::new(
                "cgroup",
                if cg.is_some() { Available } else { Unsupported },
                Some("/proc/self/cgroup + /sys/fs/cgroup/<path>/memory.*"),
                Some(match &cg {
                    Some(c) if c.limit_bytes.is_some() => {
                        "running in a memory-limited cgroup v2; container and host figures are shown separately"
                    }
                    Some(_) => "cgroup v2 without a memory limit",
                    None => "cgroup v2 memory controller not found (cgroup v1 is not supported)",
                }),
            ),
            Capability::new(
                "process.rss_bytes",
                Available,
                Some("/proc/<pid>/status:VmRSS"),
                Some("includes shared pages; do not sum across processes"),
            ),
            Capability::new(
                "process.anon_rss_bytes",
                Available,
                Some("/proc/<pid>/status:RssAnon"),
                Some("Linux >= 4.5"),
            ),
            Capability::new(
                "process.swap_bytes",
                Available,
                Some("/proc/<pid>/status:VmSwap"),
                None,
            ),
            Capability::new(
                "process.pss_bytes",
                if has("self/smaps_rollup") {
                    NotCollected
                } else {
                    Unsupported
                },
                Some("/proc/<pid>/smaps_rollup"),
                Some(
                    "expensive; collected on demand (inspect, benchmark, growth candidates). Other users' processes need elevated access",
                ),
            ),
            Capability::new(
                "process.private_commit_bytes",
                Unsupported,
                None,
                Some("Windows-only concept"),
            ),
            Capability::new(
                "process.cpu_percent",
                Available,
                Some("/proc/<pid>/stat:utime+stime"),
                Some("percentage of all logical CPUs; needs two samples"),
            ),
            Capability::new(
                "process.name",
                Available,
                Some("/proc/<pid>/stat:comm"),
                Some("kernel truncates to 15 characters; command lines are not collected"),
            ),
        ];
        if self.boot_time_s.is_none() {
            caps.push(Capability::new(
                "process.start_time",
                Error,
                Some("/proc/stat:btime"),
                Some("boot time unreadable; process history cannot be merged safely"),
            ));
        }
        caps
    }

    fn system(&mut self) -> SystemSnapshot {
        let mut snap = SystemSnapshot::empty(UtcTime::now());
        match read(&self.proc_root.join("meminfo")) {
            Ok(text) => {
                let m = parse_meminfo(&text);
                let src = |k: &str| format!("/proc/meminfo:{k}");
                let put = |v: Option<u64>, k: &str| match v {
                    Some(v) => Metric::exact(v, src(k)),
                    None => Metric::error(format!("{k} missing or malformed in /proc/meminfo")),
                };
                snap.total_bytes = put(m.mem_total, "MemTotal");
                snap.free_bytes = put(m.mem_free, "MemFree");
                snap.available_bytes = match m.mem_available {
                    Some(v) => Metric::exact(v, src("MemAvailable")),
                    None => {
                        Metric::unsupported("MemAvailable not provided by this kernel (< 3.14)")
                    }
                };
                snap.cache_bytes = match m.cache() {
                    Some(v) => Metric::derived(
                        v,
                        "Cached + Buffers + SReclaimable - Shmem (/proc/meminfo)",
                    ),
                    None => Metric::error("Cached missing in /proc/meminfo"),
                };
                snap.swap_total_bytes = put(m.swap_total, "SwapTotal");
                snap.swap_used_bytes = match m.swap_used() {
                    Some(v) => Metric::derived(v, "SwapTotal - SwapFree (/proc/meminfo)"),
                    None => Metric::error("SwapTotal/SwapFree missing"),
                };
                snap.commit_used_bytes = put(m.committed_as, "Committed_AS");
                snap.commit_limit_bytes = put(m.commit_limit, "CommitLimit");
            }
            Err(e) => {
                let status = if e.kind() == ErrorKind::PermissionDenied {
                    Availability::PermissionDenied
                } else {
                    Availability::Error
                };
                let reason = format!("cannot read /proc/meminfo: {e}");
                for m in [
                    &mut snap.total_bytes,
                    &mut snap.free_bytes,
                    &mut snap.available_bytes,
                    &mut snap.cache_bytes,
                    &mut snap.swap_total_bytes,
                    &mut snap.swap_used_bytes,
                    &mut snap.commit_used_bytes,
                    &mut snap.commit_limit_bytes,
                ] {
                    *m = Metric::missing(status, reason.clone());
                }
            }
        }
        snap.derive_used_estimate();
        snap.commit_limit_enforced = read(&self.proc_root.join("sys/vm/overcommit_memory"))
            .ok()
            .map(|v| v.trim() == "2");
        snap.compressed_bytes =
            Metric::unsupported("zram/zswap accounting is not reported in this release");
        snap.native_pressure =
            Metric::unsupported("Linux exposes PSI instead of a native pressure level");
        snap.psi = match read(&self.proc_root.join("pressure/memory")) {
            Ok(t) => match parse_psi(&t) {
                Some(p) => Metric::exact(p, "/proc/pressure/memory"),
                None => Metric::error("unparsable /proc/pressure/memory"),
            },
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                Metric::denied("/proc/pressure/memory not readable")
            }
            Err(_) => {
                Metric::unsupported("PSI not available (kernel < 4.20, CONFIG_PSI off or psi=0)")
            }
        };
        snap.paging = match read(&self.proc_root.join("vmstat"))
            .ok()
            .and_then(|t| parse_vmstat(&t))
        {
            Some(p) => Metric::exact(p, "/proc/vmstat"),
            None => Metric::unsupported("/proc/vmstat paging counters not available"),
        };
        snap.cgroup = self.cgroup();
        snap.process_count = self.list_pids().ok().map(|p| p.len() as u64);
        snap
    }

    fn processes(&mut self) -> Result<Vec<ProcessSample>> {
        let now = Instant::now();
        let pids = self.list_pids()?;
        let mut out = Vec::with_capacity(pids.len());
        for pid in pids {
            if let Some(p) = self.read_process(pid, false, now) {
                out.push(p);
            }
        }
        // Forget CPU baselines of processes that are gone.
        let live: std::collections::HashSet<(u32, u64)> = self
            .cpu_prev
            .iter()
            .filter(|(_, (_, t))| *t == now)
            .map(|(k, _)| *k)
            .collect();
        self.cpu_prev.retain(|k, _| live.contains(k));
        Ok(out)
    }

    fn inspect(&mut self, identity: ProcessIdentity) -> Result<ProcessSample> {
        let s = self
            .read_process(identity.pid, true, Instant::now())
            .ok_or(CoreError::ProcessNotFound { pid: identity.pid })?;
        if identity.start_time_ms.is_some() && s.identity.start_time_ms != identity.start_time_ms {
            return Err(CoreError::ProcessNotFound { pid: identity.pid });
        }
        Ok(s)
    }

    fn identify(&mut self, pid: u32) -> Result<ProcessIdentity> {
        let text = read(&self.proc_root.join(pid.to_string()).join("stat"))
            .map_err(|_| CoreError::ProcessNotFound { pid })?;
        let stat = parse_stat(&text).ok_or(CoreError::ProcessNotFound { pid })?;
        Ok(ProcessIdentity {
            pid,
            start_time_ms: self.start_time_ms(stat.starttime),
        })
    }

    fn self_usage(&mut self) -> Option<SelfUsage> {
        let pid = std::process::id();
        let s = self.read_process(pid, false, Instant::now())?;
        Some(SelfUsage {
            pid,
            rss_bytes: s.rss_bytes,
            cpu_percent: s.cpu_percent,
        })
    }

    fn on_sampler_thread_start(&mut self) {
        sys::lower_thread_priority();
    }
}

/// Bytes per page (exposed for tests and the doctor command).
pub fn page_size() -> u64 {
    sys::page_size().unwrap_or(4096)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_parsing() {
        let s =
            parse_stat("42 (a) b) R 1 42 42 0 -1 4194304 0 0 0 0 7 3 0 0 20 0 1 0 5000 123456 10")
                .unwrap();
        assert_eq!(s.comm, "a) b");
        assert_eq!(s.state, 'R');
        assert_eq!(s.ppid, 1);
        assert_eq!(s.cpu_ticks, 10);
        assert_eq!(s.starttime, 5000);
        assert_eq!(s.vsize, 123_456);
        assert!(parse_stat("42 (x) R 1").is_none());
    }

    #[test]
    fn real_proc_smoke() {
        if !Path::new("/proc/meminfo").exists() {
            return;
        }
        let mut src = LinuxSource::new();
        let snap = src.system();
        assert!(snap.total_bytes.is_available());
        let procs = src.processes().unwrap();
        let me = procs
            .iter()
            .find(|p| p.pid() == std::process::id())
            .expect("self listed");
        assert!(me.rss_bytes.unwrap_or(0) > 0);
        assert!(me.identity.start_time_ms.is_some());
        assert_eq!(me.owned_by_current_user, Some(true));
        let id = src.identify(std::process::id()).unwrap();
        assert_eq!(id, me.identity);
        let deep = src.inspect(id).unwrap();
        assert!(deep.pss_bytes.is_some() || !Path::new("/proc/self/smaps_rollup").exists());
        // PID reuse protection: a wrong start time must not match.
        let wrong = ProcessIdentity {
            pid: id.pid,
            start_time_ms: id.start_time_ms.map(|t| t - 10_000),
        };
        assert!(src.inspect(wrong).is_err());
    }
}
