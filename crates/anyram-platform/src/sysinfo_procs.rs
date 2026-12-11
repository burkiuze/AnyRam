//! Process enumeration through the `sysinfo` crate, used on Windows, macOS
//! and other platforms. (Linux uses its own procfs scanner for precise
//! start times and anonymous/swap breakdowns.)

#![cfg_attr(target_os = "linux", allow(dead_code))]

use anyram_core::{AccessStatus, ProcessIdentity, ProcessSample};
use sysinfo::{
    CpuRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, Uid,
    UpdateKind,
};

#[derive(Debug)]
pub(crate) struct SysinfoProcs {
    pub(crate) sys: System,
    ncpu: usize,
    self_uid: Option<Uid>,
}

impl SysinfoProcs {
    pub(crate) fn new() -> Option<Self> {
        let sys =
            System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing()))
                .ok()?;
        let ncpu = match sys.cpus().len() {
            0 => std::thread::available_parallelism().map_or(1, usize::from),
            n => n,
        };
        let mut me = Self {
            sys,
            ncpu,
            self_uid: None,
        };
        let self_pid = Pid::from_u32(std::process::id());
        me.sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[self_pid]),
            false,
            Self::kind(),
        );
        me.self_uid = me.sys.process(self_pid).and_then(|p| p.user_id().cloned());
        Some(me)
    }

    fn kind() -> ProcessRefreshKind {
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_user(UpdateKind::OnlyIfNotSet)
            .without_tasks()
    }

    pub(crate) fn ncpu(&self) -> usize {
        self.ncpu
    }

    /// Refresh every process and return the base samples. `start_time_ms`
    /// comes from sysinfo (second precision); adapters may replace it.
    pub(crate) fn refresh_all(&mut self) -> Vec<ProcessSample> {
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::All, true, Self::kind());
        self.collect(None)
    }

    pub(crate) fn refresh_one(&mut self, pid: u32) -> Option<ProcessSample> {
        let p = Pid::from_u32(pid);
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::Some(&[p]), true, Self::kind());
        self.collect(Some(p)).into_iter().next()
    }

    fn collect(&self, only: Option<Pid>) -> Vec<ProcessSample> {
        let ncpu = self.ncpu.max(1) as f32;
        let mut out = Vec::with_capacity(self.sys.processes().len());
        for (pid, p) in self.sys.processes() {
            if only.is_some_and(|o| o != *pid) {
                continue;
            }
            let start = p.start_time();
            let identity = ProcessIdentity {
                pid: pid.as_u32(),
                start_time_ms: (start > 0)
                    .then(|| i64::try_from(start).unwrap_or(i64::MAX / 1000) * 1000),
            };
            let mut s = ProcessSample::new(identity, p.name().to_string_lossy());
            s.parent_pid = p.parent().map(|pp| pp.as_u32());
            // sysinfo reports 0 when it could not read memory; never pass a
            // fabricated zero on as a measurement.
            let rss = p.memory();
            s.rss_bytes = (rss > 0).then_some(rss);
            let virt = p.virtual_memory();
            s.virtual_bytes = (virt > 0).then_some(virt);
            let cpu = p.cpu_usage();
            s.cpu_percent = (cpu.is_finite()).then(|| (cpu / ncpu).clamp(0.0, 100.0));
            s.status = Some(p.status().to_string());
            s.owned_by_current_user = match (p.user_id(), &self.self_uid) {
                (Some(u), Some(me)) => Some(u == me),
                _ => None,
            };
            if s.rss_bytes.is_none() {
                s.access = AccessStatus::Partial;
            }
            out.push(s);
        }
        out
    }
}
