//! Pure parsers for Linux procfs/sysfs text formats.
//!
//! Kept free of I/O so they can be tested against fixtures from any OS.
//! Every parser tolerates unknown, missing and malformed lines: a bad line
//! makes the corresponding field `None`, never zero, and never panics.

use anyram_core::units::kib_to_bytes;
use anyram_core::{PagingCounters, PsiMemory};
use std::collections::HashMap;

/// Selected `/proc/meminfo` fields, in bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemInfo {
    pub mem_total: Option<u64>,
    pub mem_free: Option<u64>,
    /// Absent on kernels older than 3.14.
    pub mem_available: Option<u64>,
    pub buffers: Option<u64>,
    pub cached: Option<u64>,
    pub s_reclaimable: Option<u64>,
    pub shmem: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_free: Option<u64>,
    pub committed_as: Option<u64>,
    pub commit_limit: Option<u64>,
}

impl MemInfo {
    /// Page cache as most tools show it: `Cached + Buffers + SReclaimable - Shmem`.
    /// `Shmem` (tmpfs, shared memory) is counted in `Cached` but is not
    /// reclaimable without swapping, so it is excluded.
    pub fn cache(&self) -> Option<u64> {
        let cached = self.cached?;
        let total = cached
            .saturating_add(self.buffers.unwrap_or(0))
            .saturating_add(self.s_reclaimable.unwrap_or(0));
        Some(total.saturating_sub(self.shmem.unwrap_or(0)))
    }

    pub fn swap_used(&self) -> Option<u64> {
        Some(self.swap_total?.saturating_sub(self.swap_free?))
    }
}

/// Parse a `Key:   123 kB` style file into a map of key → bytes. Lines
/// without the `kB` unit are stored as raw numbers.
fn parse_kv_kib(text: &str) -> HashMap<&str, u64> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let Some(num) = parts.next().and_then(|n| n.parse::<u64>().ok()) else {
            continue;
        };
        let value = match parts.next() {
            Some(u) if u.eq_ignore_ascii_case("kb") => match kib_to_bytes(num) {
                Some(v) => v,
                None => continue, // overflow: treat as malformed
            },
            Some(_) => continue,
            None => num,
        };
        out.insert(key.trim(), value);
    }
    out
}

pub fn parse_meminfo(text: &str) -> MemInfo {
    let kv = parse_kv_kib(text);
    let g = |k: &str| kv.get(k).copied();
    MemInfo {
        mem_total: g("MemTotal"),
        mem_free: g("MemFree"),
        mem_available: g("MemAvailable"),
        buffers: g("Buffers"),
        cached: g("Cached"),
        s_reclaimable: g("SReclaimable"),
        shmem: g("Shmem"),
        swap_total: g("SwapTotal"),
        swap_free: g("SwapFree"),
        committed_as: g("Committed_AS"),
        commit_limit: g("CommitLimit"),
    }
}

/// Parse `/proc/pressure/memory`:
/// ```text
/// some avg10=0.00 avg60=0.00 avg300=0.00 total=0
/// full avg10=0.00 avg60=0.00 avg300=0.00 total=0
/// ```
/// Returns `None` if the `some` line is missing or malformed. The `full`
/// line is optional.
pub fn parse_psi(text: &str) -> Option<PsiMemory> {
    struct Line {
        a10: f64,
        a60: f64,
        a300: f64,
        total: u64,
    }
    fn parse_line(rest: &str) -> Option<Line> {
        let mut a10 = None;
        let mut a60 = None;
        let mut a300 = None;
        let mut total = None;
        for field in rest.split_whitespace() {
            let (k, v) = field.split_once('=')?;
            match k {
                "avg10" => a10 = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0),
                "avg60" => a60 = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0),
                "avg300" => a300 = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0),
                "total" => total = v.parse::<u64>().ok(),
                _ => {}
            }
        }
        Some(Line {
            a10: a10?,
            a60: a60?,
            a300: a300?,
            total: total?,
        })
    }
    let mut some = None;
    let mut full = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("some ") {
            some = parse_line(rest);
        } else if let Some(rest) = line.strip_prefix("full ") {
            full = parse_line(rest);
        }
    }
    let some = some?;
    Some(PsiMemory {
        some_avg10: some.a10,
        some_avg60: some.a60,
        some_avg300: some.a300,
        some_total_us: some.total,
        full_avg10: full.as_ref().map(|f| f.a10),
        full_avg60: full.as_ref().map(|f| f.a60),
        full_avg300: full.as_ref().map(|f| f.a300),
        full_total_us: full.as_ref().map(|f| f.total),
    })
}

/// Parse the paging counters from `/proc/vmstat`.
pub fn parse_vmstat(text: &str) -> Option<PagingCounters> {
    let mut pswpin = None;
    let mut pswpout = None;
    let mut majflt = None;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else {
            continue;
        };
        let v = v.parse::<u64>().ok();
        match k {
            "pswpin" => pswpin = v,
            "pswpout" => pswpout = v,
            "pgmajfault" => majflt = v,
            _ => {}
        }
    }
    Some(PagingCounters {
        swap_in_pages: pswpin?,
        swap_out_pages: pswpout?,
        major_faults: majflt?,
    })
}

/// Selected `/proc/<pid>/status` fields, bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcStatus {
    pub name: Option<String>,
    pub vm_rss: Option<u64>,
    pub rss_anon: Option<u64>,
    pub rss_file: Option<u64>,
    pub rss_shmem: Option<u64>,
    pub vm_swap: Option<u64>,
    pub vm_size: Option<u64>,
    pub ppid: Option<u32>,
}

pub fn parse_proc_status(text: &str) -> ProcStatus {
    let mut name = None;
    let mut ppid = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Name:") {
            name = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("PPid:") {
            ppid = v.trim().parse().ok();
        }
    }
    let kv = parse_kv_kib(text);
    let g = |k: &str| kv.get(k).copied();
    ProcStatus {
        name,
        vm_rss: g("VmRSS"),
        rss_anon: g("RssAnon"),
        rss_file: g("RssFile"),
        rss_shmem: g("RssShmem"),
        vm_swap: g("VmSwap"),
        vm_size: g("VmSize"),
        ppid,
    }
}

/// Selected `/proc/<pid>/smaps_rollup` fields, bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SmapsRollup {
    pub rss: Option<u64>,
    pub pss: Option<u64>,
    pub private_clean: Option<u64>,
    pub private_dirty: Option<u64>,
    pub swap: Option<u64>,
    pub swap_pss: Option<u64>,
}

impl SmapsRollup {
    /// Unique set size: pages mapped only by this process.
    pub fn uss(&self) -> Option<u64> {
        Some(self.private_clean?.saturating_add(self.private_dirty?))
    }
}

pub fn parse_smaps_rollup(text: &str) -> SmapsRollup {
    let kv = parse_kv_kib(text);
    let g = |k: &str| kv.get(k).copied();
    SmapsRollup {
        rss: g("Rss"),
        pss: g("Pss"),
        private_clean: g("Private_Clean"),
        private_dirty: g("Private_Dirty"),
        swap: g("Swap"),
        swap_pss: g("SwapPss"),
    }
}

/// From `/proc/self/cgroup`, return the cgroup v2 path (`0::<path>`).
/// Returns `None` for pure cgroup v1 hierarchies.
pub fn parse_self_cgroup_v2(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("0::"))
        .map(|p| p.trim().to_string())
        .filter(|p| p.starts_with('/'))
}

/// A cgroup limit file value: `max` → `Ok(None)` (unlimited), a number →
/// `Ok(Some(n))`, anything else → `Err(())`.
#[allow(clippy::result_unit_err)]
pub fn parse_cgroup_limit(text: &str) -> Result<Option<u64>, ()> {
    let t = text.trim();
    if t == "max" {
        Ok(None)
    } else {
        t.parse::<u64>().map(Some).map_err(|_| ())
    }
}

/// From `/proc/<pid>/stat`, the process start time in clock ticks since
/// boot (field 22). The command name (field 2) may contain spaces and
/// parentheses, so parsing starts after the *last* `)`.
pub fn parse_stat_starttime(text: &str) -> Option<u64> {
    let after = &text[text.rfind(')')? + 1..];
    // after = " S ppid pgrp ..." : state is field 3, starttime is field 22.
    after.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyram_core::units::{KIB, MIB};

    const MEMINFO: &str = "MemTotal:       16303428 kB\nMemFree:          612340 kB\nMemAvailable:    9876544 kB\nBuffers:          123456 kB\nCached:          8000000 kB\nSwapCached:            0 kB\nShmem:            500000 kB\nSReclaimable:     400000 kB\nSwapTotal:       2097148 kB\nSwapFree:        2000000 kB\nCommitLimit:    10249860 kB\nCommitted_AS:   12000000 kB\nHugePages_Total:       0\n";

    #[test]
    fn meminfo_basic() {
        let m = parse_meminfo(MEMINFO);
        assert_eq!(m.mem_total, Some(16_303_428 * KIB));
        assert_eq!(m.mem_available, Some(9_876_544 * KIB));
        assert_eq!(m.swap_used(), Some((2_097_148 - 2_000_000) * KIB));
        assert_eq!(
            m.cache(),
            Some((8_000_000 + 123_456 + 400_000 - 500_000) * KIB)
        );
        assert_eq!(m.committed_as, Some(12_000_000 * KIB));
    }

    #[test]
    fn meminfo_missing_and_malformed_lines() {
        let m = parse_meminfo("MemTotal: abc kB\nMemFree: 10 kB\ngarbage\nCached: 5 MB\n:\n");
        assert_eq!(m.mem_total, None);
        assert_eq!(m.mem_free, Some(10 * KIB));
        assert_eq!(m.cached, None, "unknown unit must not be guessed");
        assert_eq!(m.mem_available, None);
        assert_eq!(m.cache(), None);
    }

    #[test]
    fn meminfo_overflow_is_rejected() {
        let m = parse_meminfo("MemTotal: 18446744073709551615 kB\n");
        assert_eq!(m.mem_total, None);
    }

    #[test]
    fn psi_full_and_some() {
        let p = parse_psi(
            "some avg10=1.50 avg60=0.75 avg300=0.10 total=123456\nfull avg10=0.20 avg60=0.10 avg300=0.00 total=5000\n",
        )
        .unwrap();
        assert_eq!(p.some_avg10, 1.5);
        assert_eq!(p.full_avg10, Some(0.2));
        assert_eq!(p.full_total_us, Some(5000));
    }

    #[test]
    fn psi_without_full_and_garbage() {
        let p = parse_psi("some avg10=0.00 avg60=0.00 avg300=0.00 total=0\n").unwrap();
        assert_eq!(p.full_avg10, None);
        assert!(parse_psi("").is_none());
        assert!(parse_psi("some avg10=x avg60=0 avg300=0 total=0").is_none());
        assert!(parse_psi("some avg10=NaN avg60=0 avg300=0 total=0").is_none());
    }

    #[test]
    fn vmstat_counters() {
        let v = parse_vmstat("nr_free_pages 1\npswpin 10\npswpout 20\npgmajfault 30\n").unwrap();
        assert_eq!(v.swap_in_pages, 10);
        assert_eq!(v.major_faults, 30);
        assert!(parse_vmstat("pswpin 10\n").is_none());
    }

    #[test]
    fn proc_status_fields() {
        let s = parse_proc_status(
            "Name:\tfirefox\nPPid:\t1\nVmSize:\t 2000 kB\nVmRSS:\t 1024 kB\nRssAnon:\t 512 kB\nRssFile:\t 256 kB\nRssShmem:\t 256 kB\nVmSwap:\t 8 kB\n",
        );
        assert_eq!(s.name.as_deref(), Some("firefox"));
        assert_eq!(s.ppid, Some(1));
        assert_eq!(s.vm_rss, Some(MIB));
        assert_eq!(s.rss_anon, Some(512 * KIB));
        assert_eq!(s.vm_swap, Some(8 * KIB));
    }

    #[test]
    fn kernel_thread_status_has_no_rss() {
        let s = parse_proc_status("Name:\tkthreadd\nState:\tS (sleeping)\nPPid:\t0\n");
        assert_eq!(s.vm_rss, None);
        assert_eq!(s.rss_anon, None);
    }

    #[test]
    fn smaps_rollup_uss() {
        let s = parse_smaps_rollup(
            "55d0-7ffd ---p 00000000 00:00 0 [rollup]\nRss: 1000 kB\nPss: 600 kB\nPrivate_Clean: 100 kB\nPrivate_Dirty: 300 kB\nSwap: 0 kB\nSwapPss: 0 kB\n",
        );
        assert_eq!(s.pss, Some(600 * KIB));
        assert_eq!(s.uss(), Some(400 * KIB));
    }

    #[test]
    fn cgroup_parsing() {
        assert_eq!(
            parse_self_cgroup_v2("12:cpu:/foo\n0::/user.slice/app.scope\n"),
            Some("/user.slice/app.scope".into())
        );
        assert_eq!(parse_self_cgroup_v2("12:memory:/docker/abc\n"), None);
        assert_eq!(parse_cgroup_limit("max\n"), Ok(None));
        assert_eq!(parse_cgroup_limit("1073741824\n"), Ok(Some(1 << 30)));
        assert!(parse_cgroup_limit("lots").is_err());
    }

    #[test]
    fn stat_starttime_with_tricky_comm() {
        let line = "1234 (my (weird) prog) S 1 1234 1234 0 -1 4194560 100 0 0 0 5 3 0 0 20 0 1 0 987654 1000000 200 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0";
        assert_eq!(parse_stat_starttime(line), Some(987_654));
        assert_eq!(parse_stat_starttime("garbage"), None);
    }
}
