//! End-to-end tests of the `anyram` binary: JSON contracts, NDJSON, exit
//! codes, history handling and clean Ctrl+C shutdown.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_anyram")
}

/// A private data/config directory per test so tests never touch the
/// user's real history.
fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("anyram-cli-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cmd(dir: &Path) -> Command {
    let mut c = Command::new(bin());
    c.env("ANYRAM_DATA_DIR", dir.join("data"))
        .env("ANYRAM_CONFIG_DIR", dir.join("config"))
        .env("NO_COLOR", "1")
        .env_remove("ANYRAM_LOG");
    c
}

fn run(dir: &Path, args: &[&str]) -> Output {
    cmd(dir).args(args).output().expect("run anyram")
}

fn json(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "exit {:?}\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout is not one JSON document: {e}\n{}",
            String::from_utf8_lossy(&out.stdout)
        )
    })
}

fn assert_envelope(v: &Value, kind: &str) {
    assert_eq!(v["schema_version"], "1.0");
    assert_eq!(v["kind"], kind);
    assert!(v["generated_at"].as_str().unwrap().ends_with('Z'));
}

/// A metric object always has `value` and `status`; a missing value is
/// `null`, never a fabricated zero.
fn assert_metric(m: &Value) {
    let status = m["status"].as_str().expect("metric.status");
    if status == "available" {
        // Numbers, structured values, or an enum such as macOS's native
        // pressure level ("normal").
        assert!(!m["value"].is_null(), "available metric needs a value: {m}");
    } else {
        assert!(m["value"].is_null(), "unavailable metric must be null: {m}");
        assert!(
            m["reason"].is_string(),
            "unavailable metric needs a reason: {m}"
        );
    }
}

#[test]
fn version_and_help_exit_zero() {
    let d = sandbox("version");
    let out = run(&d, &["--version"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("anyram "));
    assert_eq!(run(&d, &["--help"]).status.code(), Some(0));
    assert_eq!(run(&d, &["benchmark", "--help"]).status.code(), Some(0));
}

#[test]
fn usage_errors_exit_two() {
    let d = sandbox("usage");
    assert_eq!(run(&d, &["no-such-command"]).status.code(), Some(2));
    assert_eq!(
        run(&d, &["monitor", "--interval", "0s"]).status.code(),
        Some(2)
    );
    assert_eq!(
        run(&d, &["monitor", "--interval", "61s"]).status.code(),
        Some(2)
    );
    assert_eq!(
        run(&d, &["processes", "--sort", "colour"]).status.code(),
        Some(2)
    );
    assert_eq!(
        run(&d, &["benchmark", "--duration", "1s"]).status.code(),
        Some(2)
    );
    assert_eq!(
        run(&d, &["benchmark", "--pid", "1", "--kill-on-timeout"])
            .status
            .code(),
        Some(2),
        "--kill-on-timeout must never apply to --pid targets"
    );
}

#[test]
fn runtime_errors_exit_one() {
    let d = sandbox("runtime");
    let out = run(&d, &["inspect", "--pid", "4294967294"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty(), "errors go to stderr");
    assert!(String::from_utf8_lossy(&out.stderr).contains("not found"));
    assert_eq!(
        run(&d, &["history", "stats"]).status.code(),
        Some(1),
        "no database yet"
    );
}

#[test]
fn invalid_config_is_a_usage_error() {
    let d = sandbox("badcfg");
    let cfg = d.join("bad.json");
    std::fs::write(&cfg, r#"{"sampling":{"interval_secs":0}}"#).unwrap();
    let out = run(&d, &["--config", cfg.to_str().unwrap(), "status"]);
    assert_eq!(out.status.code(), Some(2));
    std::fs::write(&cfg, "not json").unwrap();
    assert_eq!(
        run(&d, &["--config", cfg.to_str().unwrap(), "status"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn status_json_contract() {
    let d = sandbox("status");
    let v = json(&run(&d, &["status", "--json"]));
    assert_envelope(&v, "status");
    let snap = &v["snapshot"];
    for key in [
        "total_bytes",
        "available_bytes",
        "free_bytes",
        "cache_bytes",
        "used_estimate_bytes",
        "swap_total_bytes",
        "swap_used_bytes",
        "commit_used_bytes",
        "commit_limit_bytes",
        "compressed_bytes",
        "psi",
        "native_pressure",
        "paging",
    ] {
        assert_metric(&snap[key]);
    }
    assert!(snap["total_bytes"]["value"].as_u64().unwrap() > 0);
    let level = v["pressure"]["level"].as_str().unwrap();
    assert!(["unknown", "normal", "elevated", "high", "critical"].contains(&level));
    assert!(v["top_processes"].as_array().unwrap().len() <= 5);
    assert!(v["platform"]["logical_cpus"].as_u64().unwrap() >= 1);
}

#[test]
fn status_text_has_no_ansi_codes_when_not_a_tty() {
    let d = sandbox("ansi");
    let out = run(&d, &["status"]);
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains('\u{1b}'));
}

#[test]
fn monitor_emits_ndjson() {
    let d = sandbox("ndjson");
    let out = run(
        &d,
        &[
            "monitor",
            "--json",
            "--interval",
            "1s",
            "--count",
            "3",
            "--processes",
            "2",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "one object per sample:\n{text}");
    for (i, l) in lines.iter().enumerate() {
        let v: Value = serde_json::from_str(l).unwrap();
        assert_eq!(v["kind"], "monitor_sample");
        assert_eq!(v["seq"].as_u64(), Some(i as u64));
        assert!(v["top_processes"].as_array().unwrap().len() <= 2);
        assert!(v["snapshot"]["timestamp"].is_string());
    }
}

#[test]
fn processes_and_inspect_json() {
    let d = sandbox("procs");
    let v = json(&run(
        &d,
        &["processes", "--json", "--limit", "3", "--sort", "memory"],
    ));
    assert_envelope(&v, "processes");
    let list = v["processes"].as_array().unwrap();
    assert!(!list.is_empty() && list.len() <= 3);
    let rss: Vec<u64> = list
        .iter()
        .map(|p| p["rss_bytes"].as_u64().unwrap_or(0))
        .collect();
    assert!(
        rss.windows(2).all(|w| w[0] >= w[1]),
        "sorted by memory: {rss:?}"
    );

    let me = std::process::id().to_string();
    let v = json(&run(&d, &["inspect", "--pid", &me, "--json"]));
    assert_envelope(&v, "process");
    assert_eq!(
        v["process"]["identity"]["pid"]
            .as_u64()
            .unwrap()
            .to_string(),
        me
    );
}

#[test]
fn optimize_preview_changes_nothing() {
    let d = sandbox("optimize");
    let v = json(&run(
        &d,
        &["optimize", "--preview", "--json", "--duration", "2s"],
    ));
    assert_envelope(&v, "optimize_preview");
    assert_eq!(v["changes_applied"], false);
    for r in v["recommendations"].as_array().unwrap() {
        if let Some(a) = r.get("action").filter(|a| !a.is_null()) {
            assert_eq!(a["automatic"], false);
        }
        assert!(r["limitations"].is_array());
    }
    assert!(!d.join("data").exists(), "optimize must not create history");
}

#[test]
fn analyze_report_contract_and_formats() {
    let d = sandbox("report");
    let v = json(&run(&d, &["analyze", "--json", "--duration", "2s"]));
    assert_eq!(v["schema_version"], "1.0");
    assert_eq!(v["kind"], "analysis");
    assert!(v["prediction"]["status"].is_string());
    assert!(v["capabilities"].as_array().unwrap().len() > 3);
    let text = serde_json::to_string(&v).unwrap().to_lowercase();
    assert!(!text.contains("confirmed leak"));

    for (fmt, needle) in [("md", "# AnyRAM report"), ("csv", "pid,start_time_ms,name")] {
        let path = d.join(format!("r.{fmt}"));
        let out = run(
            &d,
            &[
                "report",
                "--format",
                fmt,
                "--output",
                path.to_str().unwrap(),
                "--duration",
                "1s",
            ],
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(std::fs::read_to_string(&path).unwrap().contains(needle));
    }
}

#[test]
fn leaks_short_run_reports_insufficient_data_honestly() {
    let d = sandbox("leaks");
    let v = json(&run(
        &d,
        &[
            "leaks",
            "--json",
            "--duration",
            "3s",
            "--interval",
            "1s",
            "--all",
        ],
    ));
    assert_envelope(&v, "growth_analysis");
    assert_eq!(v["suspected"].as_u64(), Some(0));
    assert!(
        !v["notes"].as_array().unwrap().is_empty(),
        "short run must be flagged"
    );
}

#[test]
fn record_history_export_and_delete() {
    let d = sandbox("history");
    let out = run(
        &d,
        &["monitor", "--record", "--interval", "1s", "--count", "2"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let st = json(&run(&d, &["history", "stats", "--json"]));
    assert_eq!(st["system_samples"].as_u64(), Some(2));
    let exp = d.join("export.json");
    let out = run(
        &d,
        &[
            "history",
            "export",
            "--format",
            "json",
            "--output",
            exp.to_str().unwrap(),
        ],
    );
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("share with care"));
    let ev: Value = serde_json::from_str(&std::fs::read_to_string(&exp).unwrap()).unwrap();
    assert_eq!(ev["system_samples"].as_array().unwrap().len(), 2);

    assert_eq!(
        run(&d, &["history", "delete"]).status.code(),
        Some(2),
        "needs --yes"
    );
    assert!(run(&d, &["history", "delete", "--yes"]).status.success());
    let st = json(&run(&d, &["history", "stats", "--json"]));
    assert_eq!(st["system_samples"].as_u64(), Some(0));
}

#[test]
fn history_disabled_in_config_is_respected() {
    let d = sandbox("nohistory");
    let cfg = d.join("c.json");
    std::fs::write(&cfg, r#"{"history":{"enabled":false}}"#).unwrap();
    let out = run(
        &d,
        &[
            "--config",
            cfg.to_str().unwrap(),
            "monitor",
            "--record",
            "--count",
            "1",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(!d.join("data").exists());
}

#[test]
fn benchmark_command_and_compare() {
    let d = sandbox("bench");
    let (prog, args): (&str, Vec<&str>) = if cfg!(windows) {
        ("cmd", vec!["/C", "ping", "-n", "3", "127.0.0.1"])
    } else {
        ("sleep", vec!["2"])
    };
    let mut reports = Vec::new();
    for name in ["a", "b"] {
        let path = d.join(format!("{name}.json"));
        let mut argv = vec![
            "benchmark",
            "--duration",
            "10s",
            "--interval",
            "200ms",
            "--output",
            path.to_str().unwrap(),
            "--",
        ];
        argv.push(prog);
        argv.extend(args.iter().copied());
        let out = run(&d, &argv);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["kind"], "benchmark");
        assert_eq!(v["end_reason"], "target_exited");
        assert_eq!(v["exit_code"], 0);
        assert_eq!(v["target"]["launched_by_anyram"], true);
        assert!(v["summary"]["sample_count"].as_u64().unwrap() >= 3);
        reports.push(path);
    }
    let v = json(&run(
        &d,
        &[
            "compare",
            reports[0].to_str().unwrap(),
            reports[1].to_str().unwrap(),
            "--json",
        ],
    ));
    assert_eq!(v["kind"], "benchmark_comparison");
    assert!(
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["metric"] == "rss_peak")
    );
    // Comparing incompatible files is a usage error.
    let bogus = d.join("bogus.json");
    std::fs::write(&bogus, r#"{"kind":"something"}"#).unwrap();
    assert_eq!(
        run(
            &d,
            &[
                "compare",
                reports[0].to_str().unwrap(),
                bogus.to_str().unwrap()
            ]
        )
        .status
        .code(),
        Some(2)
    );
}

/// Alive and not a zombie (an orphan may stay a zombie where PID 1 does not
/// reap, e.g. in some containers).
#[cfg(unix)]
fn is_running(pid: u64) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("run ps");
    let stat = String::from_utf8_lossy(&out.stdout);
    out.status.success() && !stat.trim().is_empty() && !stat.trim_start().starts_with('Z')
}

#[cfg(not(unix))]
fn is_running(_pid: u64) -> bool {
    true
}

#[test]
fn benchmark_timeout_leaves_command_running_by_default() {
    if cfg!(windows) {
        return;
    }
    let d = sandbox("bench-timeout");
    let path = d.join("t.json");
    let out = run(
        &d,
        &[
            "benchmark",
            "--duration",
            "1s",
            "--interval",
            "200ms",
            "--output",
            path.to_str().unwrap(),
            "--",
            "sh",
            "-c",
            // Detach the child's output from our pipes, otherwise
            // `output()` waits for the child to exit.
            "exec sleep 30 >/dev/null 2>&1",
        ],
    );
    assert!(out.status.success());
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["end_reason"], "duration_elapsed");
    let pid = v["target"]["pid"].as_u64().unwrap();
    assert!(is_running(pid), "child must keep running");
    let _ = Command::new("kill").arg(pid.to_string()).status();

    let out = run(
        &d,
        &[
            "benchmark",
            "--duration",
            "1s",
            "--interval",
            "200ms",
            "--kill-on-timeout",
            "--output",
            path.to_str().unwrap(),
            "--",
            "sh",
            "-c",
            "exec sleep 30 >/dev/null 2>&1",
        ],
    );
    assert!(out.status.success());
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["end_reason"], "timeout_killed");
}

#[test]
fn gaming_capture_and_check() {
    let d = sandbox("gaming");
    let v = json(&run(
        &d,
        &["gaming", "check", "--json", "--workload", "game.exe"],
    ));
    assert_envelope(&v, "gaming_check");
    assert_eq!(v["actions_taken"].as_array().unwrap().len(), 0);
    let me = std::process::id();
    for b in v["background_candidates"].as_array().unwrap() {
        assert_ne!(
            b["pid"].as_u64(),
            Some(u64::from(me)),
            "the test runner launched anyram"
        );
    }
    let cap = d.join("before.json");
    let out = run(
        &d,
        &[
            "gaming",
            "capture",
            "--label",
            "before",
            "--duration",
            "2s",
            "--output",
            cap.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c: Value = serde_json::from_str(&std::fs::read_to_string(&cap).unwrap()).unwrap();
    assert_eq!(c["kind"], "workload_capture");
    let v = json(&run(
        &d,
        &[
            "compare",
            cap.to_str().unwrap(),
            cap.to_str().unwrap(),
            "--json",
        ],
    ));
    assert_eq!(v["kind"], "workload_comparison");
}

#[test]
fn doctor_and_config() {
    let d = sandbox("doctor");
    let v = json(&run(&d, &["doctor", "--json"]));
    assert_envelope(&v, "doctor");
    assert_eq!(v["privacy"]["telemetry"], false);
    assert!(
        v["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["status"].is_string())
    );
    let v = json(&run(&d, &["config", "show"]));
    assert_eq!(v["sampling"]["interval_secs"], 2);
    assert!(run(&d, &["config", "init"]).status.success());
    assert_eq!(
        run(&d, &["config", "init"]).status.code(),
        Some(2),
        "refuses to overwrite"
    );
}

#[cfg(unix)]
#[test]
fn ctrl_c_shuts_down_cleanly_and_flushes_history() {
    let d = sandbox("sigint");
    let child = cmd(&d)
        .args(["monitor", "--record", "--interval", "1s"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2500));
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let st = json(&run(&d, &["history", "stats", "--json"]));
    assert!(
        st["system_samples"].as_u64().unwrap() >= 2,
        "samples flushed on Ctrl+C: {st}"
    );
}
