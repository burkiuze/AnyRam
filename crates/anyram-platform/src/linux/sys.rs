//! Thin libc wrappers. Every `unsafe` block calls a libc function that
//! takes only plain integer arguments and has no memory-safety
//! preconditions; return values are checked for error sentinels.

pub(crate) fn clock_ticks() -> Option<u64> {
    // SAFETY: sysconf has no preconditions; -1 signals an error.
    let v = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    u64::try_from(v).ok().filter(|v| *v > 0)
}

pub(crate) fn page_size() -> Option<u64> {
    // SAFETY: as above.
    let v = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(v).ok().filter(|v| *v > 0)
}

pub(crate) fn current_uid() -> Option<u32> {
    // SAFETY: getuid cannot fail and has no preconditions.
    Some(unsafe { libc::getuid() })
}

/// Raise the calling thread's nice value by 10 so sampling yields to
/// interactive work. On Linux, `setpriority(PRIO_PROCESS, tid)` affects a
/// single thread. Failure is harmless and only logged.
pub(crate) fn lower_thread_priority() {
    // SAFETY: SYS_gettid takes no arguments and returns the caller's TID.
    let tid = unsafe { libc::syscall(libc::SYS_gettid) };
    let Ok(tid) = libc::id_t::try_from(tid) else {
        return;
    };
    // SAFETY: integer arguments only; returns -1 on error.
    let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, 10) };
    if rc != 0 {
        tracing::debug!("could not lower sampler thread priority");
    }
}
