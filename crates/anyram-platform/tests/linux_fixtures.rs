//! Runs the Linux adapter against synthetic procfs/sysfs trees.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use anyram_core::units::{KIB, MIB};
use anyram_core::{AccessStatus, Availability, MemorySource, ProcessIdentity};
use anyram_platform::linux::LinuxSource;
use std::path::PathBuf;

fn fixture(name: &str) -> LinuxSource {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/linux")
        .join(name);
    LinuxSource::with_roots(root.join("proc"), root.join("sys"))
}

#[test]
fn desktop_system_snapshot() {
    let mut src = fixture("desktop");
    let s = src.system();
    assert_eq!(s.total_bytes.value(), Some(16_303_428 * KIB));
    assert_eq!(s.available_bytes.value(), Some(9_876_544 * KIB));
    assert_eq!(
        s.used_estimate_bytes.value(),
        Some((16_303_428 - 9_876_544) * KIB)
    );
    assert_eq!(
        s.cache_bytes.value(),
        Some((8_000_000 + 123_456 + 400_000 - 500_000) * KIB)
    );
    assert_eq!(s.swap_used_bytes.value(), Some(97_148 * KIB));
    assert_eq!(s.commit_used_bytes.value(), Some(12_000_000 * KIB));
    let psi = s.psi.value().unwrap();
    assert_eq!(psi.some_avg10, 2.5);
    assert_eq!(psi.full_avg10, Some(0.3));
    assert_eq!(s.paging.value().unwrap().swap_in_pages, 1200);
    let cg = s.cgroup.unwrap();
    assert_eq!(cg.path, "/user.slice");
    assert_eq!(cg.limit_bytes, None, "memory.max = max means no limit");
    assert_eq!(s.native_pressure.status, Availability::Unsupported);
    assert_eq!(s.compressed_bytes.status, Availability::Unsupported);
    assert_eq!(s.process_count, Some(4));
}

#[test]
fn desktop_processes() {
    let mut src = fixture("desktop");
    let procs = src.processes().unwrap();
    let pids: Vec<u32> = procs.iter().map(|p| p.pid()).collect();
    assert_eq!(
        pids,
        vec![1000, 1001, 1002],
        "kernel thread 2 must be skipped"
    );

    let editor = &procs[0];
    assert_eq!(editor.name, "editor");
    assert_eq!(editor.rss_bytes, Some(204_800 * KIB));
    assert_eq!(editor.anon_rss_bytes, Some(150 * MIB));
    assert_eq!(editor.swap_bytes, Some(2 * MIB));
    assert_eq!(editor.pss_bytes, None, "PSS is only collected on demand");
    assert_eq!(editor.virtual_bytes, Some(2_147_483_648));
    assert_eq!(editor.cpu_percent, None, "first sample has no CPU delta");
    assert_eq!(editor.status.as_deref(), Some("sleeping"));
    // btime 1700000000 + 360000 ticks / CLK_TCK (100 on Linux) = +3600 s
    assert_eq!(editor.identity.start_time_ms, Some(1_700_003_600_000));

    let odd = &procs[1];
    assert_eq!(odd.name, "my (odd) app");
    assert_eq!(odd.parent_pid, Some(1000));

    let zombie = &procs[2];
    assert_eq!(
        zombie.rss_bytes, None,
        "no memory lines must stay None, not 0"
    );
    assert_eq!(zombie.access, AccessStatus::Full);
}

#[test]
fn second_pass_yields_cpu_percent() {
    let mut src = fixture("desktop");
    let _ = src.processes().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(80));
    let procs = src.processes().unwrap();
    // Fixture counters do not change, so CPU usage is exactly 0 — but it is
    // now a measured value rather than missing.
    assert_eq!(procs[0].cpu_percent, Some(0.0));
}

#[test]
fn desktop_inspect_reads_smaps_and_checks_identity() {
    let mut src = fixture("desktop");
    let id = src.identify(1000).unwrap();
    let p = src.inspect(id).unwrap();
    assert_eq!(p.pss_bytes, Some(170_000 * KIB));
    assert_eq!(p.uss_bytes, Some(160_000 * KIB));
    let reused = ProcessIdentity {
        pid: 1000,
        start_time_ms: Some(1),
    };
    assert!(src.inspect(reused).is_err(), "PID reuse must be detected");
    assert!(
        src.inspect(ProcessIdentity {
            pid: 999_999,
            start_time_ms: None
        })
        .is_err()
    );
}

#[test]
fn desktop_capabilities() {
    let mut src = fixture("desktop");
    let caps = src.capabilities();
    let get = |n: &str| caps.iter().find(|c| c.name == n).unwrap();
    assert_eq!(get("psi").status, Availability::Available);
    assert_eq!(get("cgroup").status, Availability::Available);
    assert_eq!(get("available_bytes").status, Availability::Available);
}

#[test]
fn old_kernel_reports_missing_not_zero() {
    let mut src = fixture("old-kernel");
    let s = src.system();
    assert_eq!(s.total_bytes.value(), Some(4_000_000 * KIB));
    assert_eq!(s.available_bytes.status, Availability::Unsupported);
    assert_eq!(s.available_bytes.value, None);
    assert_eq!(s.used_estimate_bytes.status, Availability::Unsupported);
    assert_eq!(
        s.commit_used_bytes.status,
        Availability::Error,
        "malformed line"
    );
    assert_eq!(s.commit_limit_bytes.value(), Some(2_000_000 * KIB));
    assert_eq!(s.psi.status, Availability::Unsupported);
    assert_eq!(s.paging.status, Availability::Unsupported);
    assert!(s.cgroup.is_none(), "cgroup v1 is not interpreted");
    assert_eq!(s.available_ratio(), None);
    let caps = src.capabilities();
    assert_eq!(
        caps.iter().find(|c| c.name == "psi").unwrap().status,
        Availability::Unsupported
    );
    let procs = src.processes().unwrap();
    assert_eq!(procs.len(), 1);
    assert_eq!(procs[0].anon_rss_bytes, None);
    assert_eq!(
        procs[0].growth_metric().unwrap().0,
        anyram_core::ProcessMetricKind::Rss
    );
}

#[test]
fn container_limit_is_separate_from_host() {
    let mut src = fixture("container");
    let s = src.system();
    assert_eq!(
        s.total_bytes.value(),
        Some(65_000_000 * KIB),
        "host total stays host total"
    );
    let cg = s.cgroup.clone().unwrap();
    assert_eq!(cg.limit_bytes, Some(512 * MIB));
    assert_eq!(cg.current_bytes, Some(450 * MIB));
    assert_eq!(cg.swap_limit_bytes, Some(0));
    // Effective availability is computed against the container limit.
    let r = s.available_ratio().unwrap();
    assert!((r - 62.0 / 512.0).abs() < 1e-9, "{r}");
}

#[test]
fn missing_root_is_an_error_not_a_panic() {
    let mut src = LinuxSource::with_roots("/nonexistent/proc", "/nonexistent/sys");
    let s = src.system();
    assert_eq!(s.total_bytes.status, Availability::Error);
    assert!(src.processes().is_err());
    assert!(src.self_usage().is_none());
}
