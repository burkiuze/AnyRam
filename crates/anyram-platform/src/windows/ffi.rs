//! Windows native calls. All `unsafe` in the Windows adapter lives here.
//!
//! Each wrapper zero-initialises the output struct, sets its `cb`/`dwLength`
//! size field as the API requires, checks the BOOL result and returns
//! `None` on failure. Process handles are owned by [`ProcessHandle`], which
//! closes them on drop (RAII).

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::ProcessStatus::{
    GetPerformanceInfo, GetProcessMemoryInfo, PERFORMANCE_INFORMATION, PROCESS_MEMORY_COUNTERS,
    PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

/// Physical memory and commit as reported by `GlobalMemoryStatusEx`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MemoryStatus {
    pub total_phys: u64,
    pub avail_phys: u64,
}

pub(crate) fn global_memory_status() -> Option<MemoryStatus> {
    let mut m = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?,
        ..Default::default()
    };
    // SAFETY: `m` is a properly sized, writable MEMORYSTATUSEX with
    // dwLength set, as the API requires.
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) };
    (ok != 0).then_some(MemoryStatus {
        total_phys: m.ullTotalPhys,
        avail_phys: m.ullAvailPhys,
    })
}

/// Fields of `PERFORMANCE_INFORMATION`, converted from pages to bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PerfInfo {
    pub commit_total: Option<u64>,
    pub commit_limit: Option<u64>,
    pub system_cache: Option<u64>,
    pub page_size: u64,
    pub process_count: u32,
}

pub(crate) fn performance_info() -> Option<PerfInfo> {
    let cb = u32::try_from(size_of::<PERFORMANCE_INFORMATION>()).ok()?;
    let mut p = PERFORMANCE_INFORMATION {
        cb,
        ..Default::default()
    };
    // SAFETY: `p` is a writable PERFORMANCE_INFORMATION and `cb` is its size.
    let ok = unsafe { GetPerformanceInfo(&mut p, cb) };
    if ok == 0 {
        return None;
    }
    let ps = p.PageSize as u64;
    let b = |pages: usize| (pages as u64).checked_mul(ps);
    Some(PerfInfo {
        commit_total: b(p.CommitTotal),
        commit_limit: b(p.CommitLimit),
        system_cache: b(p.SystemCache),
        page_size: ps,
        process_count: p.ProcessCount,
    })
}

/// An owned process handle, closed on drop.
#[derive(Debug)]
pub(crate) struct ProcessHandle(HANDLE);

impl ProcessHandle {
    /// Open with `PROCESS_QUERY_LIMITED_INFORMATION`, which suffices for
    /// memory counters and times and is granted for most processes of the
    /// same user. Returns `None` (access denied, process gone) otherwise.
    pub(crate) fn open_limited(pid: u32) -> Option<Self> {
        // SAFETY: OpenProcess takes plain values; a null handle means failure.
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!h.is_null()).then_some(ProcessHandle(h))
    }

    /// Memory counters. Tries the EX2 layout (Windows 10 1809+, includes
    /// the private working set) and falls back to EX.
    pub(crate) fn memory_counters(&self) -> Option<ProcessMemory> {
        let cb2 = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX2>()).ok()?;
        let mut c2 = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: cb2,
            ..Default::default()
        };
        // SAFETY: the handle is valid for the lifetime of `self`; the
        // buffer is a writable EX2 struct whose size is passed as `cb`.
        // The API declares the parameter as PROCESS_MEMORY_COUNTERS* and
        // accepts larger layouts identified by `cb`.
        let ok = unsafe {
            GetProcessMemoryInfo(self.0, (&raw mut c2).cast::<PROCESS_MEMORY_COUNTERS>(), cb2)
        };
        if ok != 0 {
            return Some(ProcessMemory {
                working_set: c2.WorkingSetSize as u64,
                private_usage: c2.PrivateUsage as u64,
                private_working_set: Some(c2.PrivateWorkingSetSize as u64),
                page_faults: u64::from(c2.PageFaultCount),
            });
        }
        let cb1 = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).ok()?;
        let mut c1 = PROCESS_MEMORY_COUNTERS_EX {
            cb: cb1,
            ..Default::default()
        };
        // SAFETY: as above with the EX layout.
        let ok = unsafe {
            GetProcessMemoryInfo(self.0, (&raw mut c1).cast::<PROCESS_MEMORY_COUNTERS>(), cb1)
        };
        (ok != 0).then_some(ProcessMemory {
            working_set: c1.WorkingSetSize as u64,
            private_usage: c1.PrivateUsage as u64,
            private_working_set: None,
            page_faults: u64::from(c1.PageFaultCount),
        })
    }

    /// Creation time in milliseconds since the Unix epoch.
    pub(crate) fn creation_time_ms(&self) -> Option<i64> {
        let mut create = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: valid handle; four writable FILETIME out-parameters.
        let ok = unsafe { GetProcessTimes(self.0, &mut create, &mut exit, &mut kernel, &mut user) };
        if ok == 0 {
            return None;
        }
        let ticks = (u64::from(create.dwHighDateTime) << 32) | u64::from(create.dwLowDateTime);
        filetime_to_unix_ms(ticks)
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by OpenProcess, is non-null and
        // is closed exactly once here.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// FILETIME (100 ns ticks since 1601-01-01) → Unix milliseconds.
pub(crate) fn filetime_to_unix_ms(ticks: u64) -> Option<i64> {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    if ticks == 0 {
        return None;
    }
    i64::try_from(ticks.checked_sub(EPOCH_DIFF_100NS)? / 10_000).ok()
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProcessMemory {
    pub working_set: u64,
    pub private_usage: u64,
    pub private_working_set: Option<u64>,
    pub page_faults: u64,
}

pub(crate) fn lower_thread_priority() {
    // SAFETY: GetCurrentThread returns a pseudo-handle that needs no
    // closing; SetThreadPriority takes plain values.
    let ok = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    if ok == 0 {
        tracing::debug!("could not lower sampler thread priority");
    }
}
