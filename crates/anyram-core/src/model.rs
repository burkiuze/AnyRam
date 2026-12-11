//! Domain types shared by every AnyRAM component.

use crate::metric::{Availability, Metric};
use crate::time::UtcTime;
use serde::{Deserialize, Serialize};

/// Operating system family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsFamily {
    Linux,
    Windows,
    Macos,
    Other,
}

impl OsFamily {
    pub const fn current() -> Self {
        if cfg!(target_os = "linux") {
            OsFamily::Linux
        } else if cfg!(target_os = "windows") {
            OsFamily::Windows
        } else if cfg!(target_os = "macos") {
            OsFamily::Macos
        } else {
            OsFamily::Other
        }
    }
}

/// Static facts about the machine the sampler runs on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlatformInfo {
    pub os: OsFamily,
    /// Human readable OS name and version, if known.
    pub os_version: Option<String>,
    pub kernel_version: Option<String>,
    pub arch: String,
    pub logical_cpus: usize,
    /// Page size in bytes, if known.
    pub page_size: Option<u64>,
    /// Name of the adapter producing the data, e.g. `linux-procfs`.
    pub adapter: String,
}

/// Linux Pressure Stall Information for memory (`/proc/pressure/memory`).
///
/// `some` = share of time at least one task stalled on memory;
/// `full` = share of time all non-idle tasks stalled simultaneously.
/// Averages are percentages over 10 s, 60 s and 300 s windows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PsiMemory {
    pub some_avg10: f64,
    pub some_avg60: f64,
    pub some_avg300: f64,
    pub some_total_us: u64,
    pub full_avg10: Option<f64>,
    pub full_avg60: Option<f64>,
    pub full_avg300: Option<f64>,
    pub full_total_us: Option<u64>,
}

/// Native OS memory pressure level (macOS `kern.memorystatus_vm_pressure_level`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativePressure {
    Normal,
    Warning,
    Critical,
}

/// Memory limits of the control group (cgroup v2) AnyRAM runs in.
///
/// When a limit exists the host's memory is *not* fully available to the
/// workload; AnyRAM reports host and container figures separately.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CgroupMemory {
    /// cgroup path relative to the cgroup2 mount, e.g. `/user.slice`.
    pub path: String,
    /// `memory.max`; `None` means `max` (no limit).
    pub limit_bytes: Option<u64>,
    /// `memory.high` throttling threshold; `None` means `max`.
    pub high_bytes: Option<u64>,
    /// `memory.current`.
    pub current_bytes: Option<u64>,
    /// `memory.swap.max`; `None` means unlimited or unavailable.
    pub swap_limit_bytes: Option<u64>,
    /// `memory.swap.current`.
    pub swap_current_bytes: Option<u64>,
}

impl CgroupMemory {
    /// A limit counts only if it is smaller than the host total.
    pub fn effective_limit(&self, host_total: Option<u64>) -> Option<u64> {
        match (self.limit_bytes, host_total) {
            (Some(l), Some(t)) if l < t => Some(l),
            (Some(l), None) => Some(l),
            _ => None,
        }
    }
}

/// Cumulative paging counters (Linux `/proc/vmstat`). Rates are computed
/// by comparing consecutive snapshots; a single snapshot carries no rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PagingCounters {
    /// Pages swapped in since boot (`pswpin`).
    pub swap_in_pages: u64,
    /// Pages swapped out since boot (`pswpout`).
    pub swap_out_pages: u64,
    /// Major page faults since boot (`pgmajfault`). A major fault required
    /// I/O, but not necessarily swap I/O (it includes file-backed reads).
    pub major_faults: u64,
}

/// A point-in-time view of system memory.
///
/// Fields are intentionally *not* derived from each other unless documented:
/// `cache_bytes` overlaps `available_bytes` on most systems, so the three
/// figures must never be stacked to 100 %.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub timestamp: UtcTime,
    /// Installed physical memory visible to the OS.
    pub total_bytes: Metric<u64>,
    /// Memory the OS estimates can be given to new allocations without
    /// swapping (Linux `MemAvailable`, Windows `ullAvailPhys`).
    pub available_bytes: Metric<u64>,
    /// Completely unused memory. Usually much smaller than `available`;
    /// low `free` alone is *not* a problem.
    pub free_bytes: Metric<u64>,
    /// File/page cache. Largely reclaimable; overlaps `available`.
    pub cache_bytes: Metric<u64>,
    /// `total - available`, a platform-defined estimate of memory in use.
    pub used_estimate_bytes: Metric<u64>,
    pub swap_total_bytes: Metric<u64>,
    pub swap_used_bytes: Metric<u64>,
    /// Committed virtual memory (Windows commit charge, Linux `Committed_AS`).
    pub commit_used_bytes: Metric<u64>,
    /// Commit limit (Windows commit limit, Linux `CommitLimit`; the latter
    /// is only enforced with `vm.overcommit_memory=2`).
    pub commit_limit_bytes: Metric<u64>,
    /// Whether exceeding the commit limit makes allocations fail
    /// (always on Windows; on Linux only with `vm.overcommit_memory=2`).
    /// Commit ratios are only used as a pressure signal when `Some(true)`.
    pub commit_limit_enforced: Option<bool>,
    /// Memory held by the compressor (macOS, Windows memory compression).
    pub compressed_bytes: Metric<u64>,
    pub psi: Metric<PsiMemory>,
    pub native_pressure: Metric<NativePressure>,
    pub paging: Metric<PagingCounters>,
    /// cgroup v2 limits, when AnyRAM runs inside a limited cgroup.
    pub cgroup: Option<CgroupMemory>,
    pub process_count: Option<u64>,
}

impl SystemSnapshot {
    /// An empty snapshot where every metric is `not_collected`.
    pub fn empty(timestamp: UtcTime) -> Self {
        let nc = || Metric::not_collected("not collected");
        Self {
            timestamp,
            total_bytes: nc(),
            available_bytes: nc(),
            free_bytes: nc(),
            cache_bytes: nc(),
            used_estimate_bytes: nc(),
            swap_total_bytes: nc(),
            swap_used_bytes: nc(),
            commit_used_bytes: nc(),
            commit_limit_bytes: nc(),
            commit_limit_enforced: None,
            compressed_bytes: Metric::not_collected("not collected"),
            psi: Metric::not_collected("not collected"),
            native_pressure: Metric::not_collected("not collected"),
            paging: Metric::not_collected("not collected"),
            cgroup: None,
            process_count: None,
        }
    }

    /// Fill `used_estimate_bytes` from total and available, labelled as derived.
    pub fn derive_used_estimate(&mut self) {
        if let (Some(t), Some(a)) = (self.total_bytes.value(), self.available_bytes.value()) {
            self.used_estimate_bytes =
                Metric::derived(t.saturating_sub(a), "total_bytes - available_bytes");
        } else {
            self.used_estimate_bytes =
                Metric::unsupported("requires both total_bytes and available_bytes");
        }
    }

    /// The share of memory that is available, relative to the effective
    /// limit (cgroup limit when smaller than host total).
    pub fn available_ratio(&self) -> Option<f64> {
        let total = self.total_bytes.value()?;
        if let Some(cg) = &self.cgroup
            && let (Some(limit), Some(cur)) = (cg.effective_limit(Some(total)), cg.current_bytes)
        {
            let cg_avail = limit.saturating_sub(cur);
            let host_avail = self.available_bytes.value().unwrap_or(u64::MAX);
            return crate::units::ratio(cg_avail.min(host_avail), limit);
        }
        crate::units::ratio(self.available_bytes.value()?, total)
    }
}

/// Stable identity of a process: a PID alone is reused by the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// Process start time, milliseconds since the Unix epoch. `None` when
    /// it could not be read; such identities are never merged across
    /// samples and never targeted by actions.
    pub start_time_ms: Option<i64>,
}

impl ProcessIdentity {
    pub fn is_verifiable(&self) -> bool {
        self.start_time_ms.is_some()
    }
}

/// How much of a process could be inspected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessStatus {
    /// Every metric this platform supports was readable.
    Full,
    /// Some metrics were denied or failed (often processes of other users).
    Partial,
    /// Only the PID/name were visible.
    Denied,
}

/// Which per-process memory figure a value refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessMetricKind {
    /// Resident set / working set: includes shared pages.
    Rss,
    /// Linux `RssAnon + VmSwap`: anonymous memory, resident or swapped.
    Anon,
    /// Windows private bytes (`PrivateUsage`): committed private memory.
    PrivateCommit,
    /// Linux proportional set size from `smaps_rollup`.
    Pss,
    /// Unique set size (Linux `Private_Clean + Private_Dirty`).
    Uss,
}

impl ProcessMetricKind {
    /// Whether the metric excludes (or proportionally splits) shared pages,
    /// which makes growth trends more trustworthy.
    pub fn excludes_shared(self) -> bool {
        !matches!(self, ProcessMetricKind::Rss)
    }

    pub fn label(self) -> &'static str {
        match self {
            ProcessMetricKind::Rss => "RSS / working set",
            ProcessMetricKind::Anon => "anonymous (RssAnon + swap)",
            ProcessMetricKind::PrivateCommit => "private bytes (commit)",
            ProcessMetricKind::Pss => "PSS",
            ProcessMetricKind::Uss => "USS (private resident)",
        }
    }
}

/// One process at one point in time. Optional fields are `None` when the
/// platform does not provide them or access was denied; consult
/// `access` and the platform capability matrix to tell the two apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessSample {
    pub identity: ProcessIdentity,
    pub parent_pid: Option<u32>,
    /// Short executable name. Full paths and command lines are not
    /// collected by default (privacy).
    pub name: String,
    /// Resident set size (Linux `VmRSS`, macOS RSS, Windows working set).
    pub rss_bytes: Option<u64>,
    /// Virtual address space size. Rarely meaningful for "how much RAM".
    pub virtual_bytes: Option<u64>,
    /// Linux `RssAnon`.
    pub anon_rss_bytes: Option<u64>,
    /// Linux `VmSwap`.
    pub swap_bytes: Option<u64>,
    /// Windows `PrivateUsage` (private committed bytes; may be paged out).
    pub private_commit_bytes: Option<u64>,
    /// Windows `PrivateWorkingSetSize` (private resident bytes).
    pub private_working_set_bytes: Option<u64>,
    /// Linux PSS (expensive; collected on demand only).
    pub pss_bytes: Option<u64>,
    /// Linux USS = `Private_Clean + Private_Dirty` (on demand only).
    pub uss_bytes: Option<u64>,
    /// Cumulative page faults (Windows; soft + hard, not disk I/O).
    pub page_faults: Option<u64>,
    /// CPU usage as a percentage of **all logical CPUs** (0–100).
    pub cpu_percent: Option<f32>,
    pub status: Option<String>,
    /// Whether the process belongs to the user running AnyRAM. User names
    /// are not collected.
    pub owned_by_current_user: Option<bool>,
    pub access: AccessStatus,
}

impl ProcessSample {
    pub fn new(identity: ProcessIdentity, name: impl Into<String>) -> Self {
        Self {
            identity,
            parent_pid: None,
            name: name.into(),
            rss_bytes: None,
            virtual_bytes: None,
            anon_rss_bytes: None,
            swap_bytes: None,
            private_commit_bytes: None,
            private_working_set_bytes: None,
            pss_bytes: None,
            uss_bytes: None,
            page_faults: None,
            cpu_percent: None,
            status: None,
            owned_by_current_user: None,
            access: AccessStatus::Full,
        }
    }

    pub fn pid(&self) -> u32 {
        self.identity.pid
    }

    /// The best available figure for tracking *growth* of this process,
    /// preferring metrics that exclude shared pages.
    pub fn growth_metric(&self) -> Option<(ProcessMetricKind, u64)> {
        if let Some(v) = self.private_commit_bytes {
            return Some((ProcessMetricKind::PrivateCommit, v));
        }
        if let Some(a) = self.anon_rss_bytes {
            return Some((
                ProcessMetricKind::Anon,
                a.saturating_add(self.swap_bytes.unwrap_or(0)),
            ));
        }
        self.rss_bytes.map(|v| (ProcessMetricKind::Rss, v))
    }

    /// The figure used for "how much memory" sorting: resident memory.
    pub fn memory_for_sort(&self) -> u64 {
        self.rss_bytes.unwrap_or(0)
    }
}

/// AnyRAM's own resource usage, reported alongside every sample so users
/// can see the monitor's overhead.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SelfUsage {
    pub pid: u32,
    pub rss_bytes: Option<u64>,
    /// Percentage of all logical CPUs.
    pub cpu_percent: Option<f32>,
}

/// One entry of the platform capability matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capability {
    /// Metric or feature name, e.g. `psi` or `process.pss_bytes`.
    pub name: String,
    pub status: Availability,
    /// Where the value comes from on this platform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Caveats or the reason it is unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Capability {
    pub fn new(name: &str, status: Availability, source: Option<&str>, note: Option<&str>) -> Self {
        Self {
            name: name.to_string(),
            status,
            source: source.map(str::to_string),
            note: note.map(str::to_string),
        }
    }
}

/// Severity of a recommendation or alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Notice,
    Warning,
    Critical,
}

/// Confidence attached to heuristic findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// Memory pressure classification. `Unknown` is used when the signals
/// needed to judge are missing; it is not the same as `Normal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PressureLevel {
    Unknown,
    Normal,
    Elevated,
    High,
    Critical,
}

impl PressureLevel {
    pub fn label(self) -> &'static str {
        match self {
            PressureLevel::Unknown => "Unknown",
            PressureLevel::Normal => "Normal",
            PressureLevel::Elevated => "Elevated",
            PressureLevel::High => "High",
            PressureLevel::Critical => "Critical",
        }
    }

    /// Numeric rank for comparisons where `Unknown` sorts lowest.
    pub fn rank(self) -> u8 {
        self as u8
    }
}

/// A suggested manual action. AnyRAM never executes these itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SuggestedAction {
    /// Machine-readable kind, e.g. `close_application`, `restart_application`.
    pub kind: String,
    /// What the user could do, in plain words.
    pub description: String,
    /// The process the action concerns, by full identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ProcessIdentity>,
    /// Whether the action could lose unsaved user data.
    pub may_lose_data: bool,
    /// Always `false` in this release: actions are suggestions only.
    pub automatic: bool,
}

/// An explainable, evidence-backed suggestion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recommendation {
    /// Stable rule identifier, e.g. `pressure.close_top_consumer`.
    pub id: String,
    pub severity: Severity,
    pub title: String,
    /// Measurements that triggered the rule.
    pub evidence: Vec<String>,
    pub explanation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<SuggestedAction>,
    /// What this recommendation cannot know or promise.
    pub limitations: Vec<String>,
    /// Expected benefit, stated with its uncertainty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_benefit: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(total: u64, avail: u64) -> SystemSnapshot {
        let mut s = SystemSnapshot::empty(UtcTime(0));
        s.total_bytes = Metric::exact(total, "test");
        s.available_bytes = Metric::exact(avail, "test");
        s
    }

    #[test]
    fn used_estimate_is_derived() {
        let mut s = snap(100, 30);
        s.derive_used_estimate();
        assert_eq!(s.used_estimate_bytes.value(), Some(70));
        assert_eq!(s.used_estimate_bytes.quality, Some(crate::Quality::Derived));
    }

    #[test]
    fn used_estimate_unsupported_without_available() {
        let mut s = SystemSnapshot::empty(UtcTime(0));
        s.total_bytes = Metric::exact(100, "t");
        s.derive_used_estimate();
        assert_eq!(s.used_estimate_bytes.status, Availability::Unsupported);
    }

    #[test]
    fn available_ratio_respects_cgroup_limit() {
        let mut s = snap(16_000, 12_000);
        assert_eq!(s.available_ratio(), Some(0.75));
        s.cgroup = Some(CgroupMemory {
            path: "/test".into(),
            limit_bytes: Some(1000),
            high_bytes: None,
            current_bytes: Some(900),
            swap_limit_bytes: None,
            swap_current_bytes: None,
        });
        let r = s.available_ratio().unwrap();
        assert!((r - 0.1).abs() < 1e-9, "{r}");
    }

    #[test]
    fn cgroup_limit_above_host_is_ignored() {
        let cg = CgroupMemory {
            path: "/".into(),
            limit_bytes: Some(u64::MAX),
            high_bytes: None,
            current_bytes: Some(1),
            swap_limit_bytes: None,
            swap_current_bytes: None,
        };
        assert_eq!(cg.effective_limit(Some(1000)), None);
    }

    #[test]
    fn growth_metric_prefers_private() {
        let id = ProcessIdentity {
            pid: 1,
            start_time_ms: Some(5),
        };
        let mut p = ProcessSample::new(id, "x");
        p.rss_bytes = Some(100);
        assert_eq!(p.growth_metric(), Some((ProcessMetricKind::Rss, 100)));
        p.anon_rss_bytes = Some(40);
        p.swap_bytes = Some(10);
        assert_eq!(p.growth_metric(), Some((ProcessMetricKind::Anon, 50)));
        p.private_commit_bytes = Some(70);
        assert_eq!(
            p.growth_metric(),
            Some((ProcessMetricKind::PrivateCommit, 70))
        );
    }

    #[test]
    fn pressure_ordering() {
        assert!(PressureLevel::Critical > PressureLevel::High);
        assert!(PressureLevel::Normal > PressureLevel::Unknown);
    }
}
