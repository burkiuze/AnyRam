//! Read-only recommendation engine (`anyram optimize --preview`).
//!
//! Rules only *suggest* manual actions; nothing is executed. System,
//! security and other users' processes are never suggested for closing.
//! Every recommendation carries its evidence, an explanation, an expected
//! benefit with its uncertainty, and limitations.

use crate::leak::LeakFinding;
use crate::pressure::PressureAssessment;
use crate::protected::is_protected;
use anyram_core::units::{format_bytes, ratio};
use anyram_core::{
    Confidence, OsFamily, PressureLevel, ProcessSample, Recommendation, Severity, SuggestedAction,
    SystemSnapshot,
};

#[derive(Debug)]
pub struct RecommendInput<'a> {
    pub snapshot: &'a SystemSnapshot,
    pub processes: Option<&'a [ProcessSample]>,
    pub pressure: &'a PressureAssessment,
    pub leaks: &'a [LeakFinding],
    pub os: OsFamily,
    pub self_pid: u32,
}

/// PIDs of `pid`'s ancestors (the shell/terminal that launched AnyRAM,
/// and so on), following `parent_pid` links within `processes`.
fn ancestors(processes: &[ProcessSample], pid: u32) -> std::collections::HashSet<u32> {
    let parent: std::collections::HashMap<u32, u32> = processes
        .iter()
        .filter_map(|p| p.parent_pid.map(|pp| (p.pid(), pp)))
        .collect();
    let mut out = std::collections::HashSet::new();
    let mut cur = pid;
    while let Some(&pp) = parent.get(&cur) {
        if pp == 0 || !out.insert(pp) {
            break;
        }
        cur = pp;
    }
    out
}

/// Init-like PIDs that are never suggested regardless of their name.
fn is_reserved_pid(pid: u32, os: OsFamily) -> bool {
    match os {
        OsFamily::Windows => pid == 0 || pid == 4,
        _ => pid <= 1,
    }
}

/// Processes the user could reasonably close themselves: owned by the
/// current user, not protected, not AnyRAM or the terminal that started
/// it, identity verifiable.
pub fn closable_candidates<'a>(
    processes: &'a [ProcessSample],
    os: OsFamily,
    self_pid: u32,
    exclude_names: &[String],
) -> Vec<&'a ProcessSample> {
    let ancestors = ancestors(processes, self_pid);
    let mut v: Vec<&ProcessSample> = processes
        .iter()
        .filter(|p| p.pid() != self_pid)
        .filter(|p| !ancestors.contains(&p.pid()))
        .filter(|p| !is_reserved_pid(p.pid(), os))
        .filter(|p| p.owned_by_current_user == Some(true))
        .filter(|p| p.identity.is_verifiable())
        .filter(|p| !is_protected(&p.name, os))
        .filter(|p| {
            !exclude_names
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&p.name))
        })
        .filter(|p| p.rss_bytes.is_some())
        .collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.memory_for_sort()));
    v
}

pub fn recommend(input: &RecommendInput<'_>) -> Vec<Recommendation> {
    let mut out = Vec::new();
    let snap = input.snapshot;
    let level = input.pressure.level;

    if level == PressureLevel::Unknown {
        out.push(Recommendation {
            id: "pressure.unknown".into(),
            severity: Severity::Info,
            title: "Memory pressure could not be assessed".into(),
            evidence: input.pressure.missing.clone(),
            explanation: "AnyRAM did not have enough signals to judge memory pressure, so it makes no suggestions about closing applications.".into(),
            action: None,
            limitations: vec!["Collect a few samples (e.g. `anyram monitor`) or check `anyram doctor` for unsupported metrics.".into()],
            expected_benefit: None,
        });
    }

    if level >= PressureLevel::High
        && let Some(procs) = input.processes
    {
        let candidates = closable_candidates(procs, input.os, input.self_pid, &[]);
        let severity = if level == PressureLevel::Critical {
            Severity::Critical
        } else {
            Severity::Warning
        };
        for p in candidates.iter().take(3) {
            let rss = p.memory_for_sort();
            let mut evidence = vec![
                format!("memory pressure is {}", level.label()),
                format!(
                    "{} (PID {}) uses {} resident memory",
                    p.name,
                    p.pid(),
                    format_bytes(rss)
                ),
            ];
            if let Some(priv_b) = p.private_commit_bytes.or(p.anon_rss_bytes) {
                evidence.push(format!(
                    "of which about {} is private/anonymous",
                    format_bytes(priv_b)
                ));
            }
            out.push(Recommendation {
                id: "pressure.close_large_application".into(),
                severity,
                title: format!("Consider closing {} if you are not using it", p.name),
                evidence,
                explanation: "Under memory pressure the OS starts reclaiming cache and swapping. Closing an application you do not need, through its normal Quit/Close command, returns its private memory.".into(),
                action: Some(SuggestedAction {
                    kind: "close_application".into(),
                    description: format!("Save your work in {} and close it normally.", p.name),
                    target: Some(p.identity),
                    may_lose_data: true,
                    automatic: false,
                }),
                limitations: vec![
                    "Resident memory includes shared pages; the real gain is likely smaller than the figure shown.".into(),
                    "Reopening the application later costs time and reloads its caches.".into(),
                    "Freed memory does not by itself make other programs faster.".into(),
                ],
                expected_benefit: Some(format!(
                    "Up to ~{} returned to the OS (likely less because of shared pages).",
                    format_bytes(p.private_commit_bytes.or(p.anon_rss_bytes).unwrap_or(rss))
                )),
            });
        }
    }

    for leak in input.leaks.iter().filter(|l| l.is_suspected()) {
        let conf = leak.confidence.unwrap_or(Confidence::Low);
        let mine = input
            .processes
            .and_then(|ps| ps.iter().find(|p| p.identity == leak.identity))
            .is_some_and(|p| {
                p.owned_by_current_user == Some(true) && !is_protected(&p.name, input.os)
            });
        out.push(Recommendation {
            id: "growth.restart_when_convenient".into(),
            severity: if conf >= Confidence::Medium { Severity::Notice } else { Severity::Info },
            title: format!("{}: {} ({:?} confidence)", leak.name, crate::leak::SUSPECTED_LABEL, conf),
            evidence: leak.evidence.clone(),
            explanation: "The process's memory floor has risen steadily. If it keeps growing, restarting it at a convenient time returns the memory; reporting it to the application's developers helps them fix a possible leak.".into(),
            action: mine.then(|| SuggestedAction {
                kind: "restart_application".into(),
                description: format!("Save your work, close {} normally and reopen it when convenient.", leak.name),
                target: Some(leak.identity),
                may_lose_data: true,
                automatic: false,
            }),
            limitations: leak.limitations.clone(),
            expected_benefit: leak.growth_bytes.filter(|g| *g > 0).map(|g| {
                format!("Roughly the observed growth of {} if the growth is not needed by the application.", format_bytes(g as u64))
            }),
        });
    }

    if let Some(cg) = &snap.cgroup
        && let (Some(limit), Some(cur)) = (
            cg.effective_limit(snap.total_bytes.value()),
            cg.current_bytes,
        )
        && let Some(r) = ratio(cur, limit)
        && r >= 0.8
    {
        out.push(Recommendation {
            id: "cgroup.near_limit".into(),
            severity: if r >= 0.95 { Severity::Critical } else { Severity::Warning },
            title: "The container/cgroup is close to its memory limit".into(),
            evidence: vec![format!(
                "{} of {} limit used ({:.0}%) in cgroup {}",
                format_bytes(cur),
                format_bytes(limit),
                r * 100.0,
                cg.path
            )],
            explanation: "Inside a memory-limited cgroup the OOM killer acts at the cgroup limit, even if the host has free memory.".into(),
            action: None,
            limitations: vec!["cgroup usage includes page cache, part of which is reclaimable.".into()],
            expected_benefit: None,
        });
    }

    if let (Some(used), Some(limit), Some(true)) = (
        snap.commit_used_bytes.value(),
        snap.commit_limit_bytes.value(),
        snap.commit_limit_enforced,
    ) && let Some(r) = ratio(used, limit)
        && r >= 0.9
    {
        out.push(Recommendation {
            id: "commit.near_limit".into(),
            severity: if r >= 0.97 { Severity::Critical } else { Severity::Warning },
            title: "Commit charge is close to the commit limit".into(),
            evidence: vec![format!("{} of {} committed ({:.0}%)", format_bytes(used), format_bytes(limit), r * 100.0)],
            explanation: "When the commit limit is reached, new allocations fail and applications may crash, even if physical memory looks available. Closing applications lowers the commit charge.".into(),
            action: None,
            limitations: vec!["AnyRAM does not change page file or swap settings; adjust them yourself only if you understand the trade-offs.".into()],
            expected_benefit: None,
        });
    }

    let swap_rate_calm = input
        .pressure
        .signals
        .iter()
        .find(|s| s.id == "swap_in_rate")
        .map(|s| s.level <= PressureLevel::Normal);
    if let Some(swap) = snap.swap_used_bytes.value().filter(|s| *s > 0)
        && swap_rate_calm == Some(true)
    {
        out.push(Recommendation {
            id: "swap.in_use_but_idle".into(),
            severity: Severity::Info,
            title: "Swap is in use, but nothing is being swapped in".into(),
            evidence: vec![format!("{} of swap in use", format_bytes(swap)), "swap-in rate is within normal range".into()],
            explanation: "The OS moved rarely used pages to swap to make room for more useful data. That is healthy; it only hurts when pages are actively swapped back in.".into(),
            action: None,
            limitations: vec![],
            expected_benefit: Some("None — no action needed.".into()),
        });
    }

    if let (Some(cache), Some(total)) = (snap.cache_bytes.value(), snap.total_bytes.value())
        && level <= PressureLevel::Elevated
        && level != PressureLevel::Unknown
        && ratio(cache, total).unwrap_or(0.0) >= 0.25
    {
        out.push(Recommendation {
            id: "cache.do_not_clear".into(),
            severity: Severity::Info,
            title: "The file cache is large — and that is good".into(),
            evidence: vec![format!("{} ({:.0}% of RAM) is file cache", format_bytes(cache), ratio(cache, total).unwrap_or(0.0) * 100.0)],
            explanation: "The OS keeps recently used files in otherwise idle memory and gives it back instantly when programs need it. \"Cleaning\" it only forces files to be read from disk again.".into(),
            action: None,
            limitations: vec![],
            expected_benefit: Some("Clearing the cache would make things slower, not faster.".into()),
        });
    }

    if out.iter().all(|r| r.severity <= Severity::Info) && level == PressureLevel::Normal {
        out.insert(
            0,
            Recommendation {
                id: "pressure.normal".into(),
                severity: Severity::Info,
                title: "No action needed".into(),
                evidence: vec![input.pressure.explanation.clone()],
                explanation: "Memory pressure is normal. High RAM usage by itself is not a problem: unused RAM is wasted RAM.".into(),
                action: None,
                limitations: vec![],
                expected_benefit: None,
            },
        );
    }

    out.sort_by_key(|r| std::cmp::Reverse(r.severity));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pressure::PressureSignal;
    use anyram_core::metric::Metric;
    use anyram_core::units::{GIB, MIB};
    use anyram_core::{ProcessIdentity, time::UtcTime};

    fn assessment(level: PressureLevel) -> PressureAssessment {
        PressureAssessment {
            level,
            raw_level: level,
            signals: vec![PressureSignal {
                id: "swap_in_rate".into(),
                value: 0.0,
                unit: "B/s".into(),
                level: PressureLevel::Normal,
                detail: String::new(),
            }],
            missing: vec![],
            explanation: "test".into(),
            capped_single_signal: false,
        }
    }

    fn proc(pid: u32, name: &str, rss: u64, mine: bool) -> ProcessSample {
        let mut p = ProcessSample::new(
            ProcessIdentity {
                pid,
                start_time_ms: Some(1),
            },
            name,
        );
        p.rss_bytes = Some(rss);
        p.owned_by_current_user = Some(mine);
        p
    }

    fn snapshot() -> SystemSnapshot {
        let mut s = SystemSnapshot::empty(UtcTime(0));
        s.total_bytes = Metric::exact(16 * GIB, "t");
        s.available_bytes = Metric::exact(8 * GIB, "t");
        s.cache_bytes = Metric::exact(6 * GIB, "t");
        s.swap_used_bytes = Metric::exact(100 * MIB, "t");
        s
    }

    #[test]
    fn normal_pressure_says_no_action_and_keeps_cache() {
        let s = snapshot();
        let p = assessment(PressureLevel::Normal);
        let recs = recommend(&RecommendInput {
            snapshot: &s,
            processes: None,
            pressure: &p,
            leaks: &[],
            os: OsFamily::Linux,
            self_pid: 1,
        });
        let ids: Vec<&str> = recs.iter().map(|r| r.id.as_str()).collect();
        assert!(ids.contains(&"pressure.normal"));
        assert!(ids.contains(&"cache.do_not_clear"));
        assert!(ids.contains(&"swap.in_use_but_idle"));
        assert!(recs.iter().all(|r| r.action.is_none()));
    }

    #[test]
    fn high_pressure_suggests_only_safe_user_processes() {
        let s = snapshot();
        let p = assessment(PressureLevel::High);
        let procs = vec![
            proc(10, "browser", 3 * GIB, true),
            proc(11, "systemd", 4 * GIB, true),
            proc(12, "database", 5 * GIB, false),
            proc(13, "anyram", 6 * GIB, true),
            proc(14, "editor", GIB, true),
            proc(99, "self-renamed", 7 * GIB, true),
        ];
        let recs = recommend(&RecommendInput {
            snapshot: &s,
            processes: Some(&procs),
            pressure: &p,
            leaks: &[],
            os: OsFamily::Linux,
            self_pid: 99,
        });
        let targets: Vec<u32> = recs
            .iter()
            .filter_map(|r| r.action.as_ref())
            .filter_map(|a| a.target)
            .map(|t| t.pid)
            .collect();
        assert_eq!(targets, vec![10, 14]);
        for r in recs.iter().filter(|r| r.action.is_some()) {
            let a = r.action.as_ref().unwrap();
            assert!(!a.automatic);
            assert!(a.may_lose_data);
            assert!(!r.limitations.is_empty());
            assert!(r.expected_benefit.is_some());
        }
        assert!(recs.iter().all(|r| r.id != "pressure.normal"));
        assert!(recs.iter().all(|r| r.id != "cache.do_not_clear"));
    }

    #[test]
    fn launching_shell_and_init_are_excluded() {
        let mut shell = proc(50, "bash", 2 * GIB, true);
        shell.parent_pid = Some(40);
        let mut term = proc(40, "terminal", 3 * GIB, true);
        term.parent_pid = Some(1);
        let mut me = proc(60, "anyram-x", GIB, true);
        me.parent_pid = Some(50);
        let init = proc(1, "init-ish", 4 * GIB, true);
        let other = proc(70, "editor", GIB, true);
        let all = vec![shell, term, me, init, other];
        let c = closable_candidates(&all, OsFamily::Linux, 60, &[]);
        assert_eq!(c.iter().map(|p| p.pid()).collect::<Vec<_>>(), vec![70]);
    }

    #[test]
    fn unverifiable_identity_is_never_targeted() {
        let s = snapshot();
        let p = assessment(PressureLevel::Critical);
        let mut x = proc(10, "browser", 3 * GIB, true);
        x.identity.start_time_ms = None;
        let recs = recommend(&RecommendInput {
            snapshot: &s,
            processes: Some(std::slice::from_ref(&x)),
            pressure: &p,
            leaks: &[],
            os: OsFamily::Linux,
            self_pid: 1,
        });
        assert!(recs.iter().all(|r| r.action.is_none()));
    }

    #[test]
    fn unknown_pressure_is_explained() {
        let s = SystemSnapshot::empty(UtcTime(0));
        let mut p = assessment(PressureLevel::Unknown);
        p.signals.clear();
        let recs = recommend(&RecommendInput {
            snapshot: &s,
            processes: None,
            pressure: &p,
            leaks: &[],
            os: OsFamily::Windows,
            self_pid: 1,
        });
        assert_eq!(recs[0].id, "pressure.unknown");
    }
}
