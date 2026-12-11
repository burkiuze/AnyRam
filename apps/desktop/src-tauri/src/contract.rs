//! IPC contract test. Real payloads from a running engine are compared, key
//! by key, with the fixtures in `src/ipc/__contract__/`, which the frontend
//! tests validate against its TypeScript-side expectations. A renamed or
//! removed field therefore fails on both sides.
//!
//! Regenerate after an intentional change:
//! `ANYRAM_UPDATE_CONTRACT=1 cargo test contract`

use crate::commands;
use crate::dto::TickPayload;
use crate::engine::{Engine, TickSink, lock};
use anyram_core::config::Config;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Sink(Mutex<mpsc::Sender<TickPayload>>);
impl TickSink for Sink {
    fn tick(&self, payload: TickPayload) {
        let _ = lock(&self.0).send(payload);
    }
}

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/ipc/__contract__")
}

/// Replace machine-specific strings so fixtures contain no local details.
fn anonymize(v: &mut Value, key: Option<&str>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                anonymize(x, Some(k));
            }
        }
        Value::Array(a) => {
            a.truncate(3);
            for x in a {
                anonymize(x, key);
            }
        }
        Value::String(s) => {
            let replace = matches!(
                key,
                Some(
                    "name"
                        | "os_version"
                        | "kernel_version"
                        | "path"
                        | "config_path"
                        | "database_path"
                        | "label"
                        | "before"
                        | "after"
                )
            );
            if replace {
                *s = "example".into();
            }
        }
        _ => {}
    }
}

/// Keys of one payload: every `path.key` (following the first element of
/// arrays), and the subset of paths whose value is a non-empty container.
#[derive(Default)]
struct Shape {
    keys: BTreeSet<String>,
    containers: BTreeSet<String>,
}

fn keys(v: &Value, prefix: &str, out: &mut Shape) {
    match v {
        Value::Object(m) => {
            out.containers.insert(prefix.to_string());
            for (k, x) in m {
                let p = format!("{prefix}.{k}");
                out.keys.insert(p.clone());
                keys(x, &p, out);
            }
        }
        Value::Array(a) => {
            if let Some(first) = a.first() {
                out.containers.insert(prefix.to_string());
                let p = format!("{prefix}[]");
                out.keys.insert(p.clone());
                keys(first, &p, out);
            }
        }
        _ => {}
    }
}

fn check(name: &str, value: &impl serde::Serialize) {
    let mut v = serde_json::to_value(value).expect("serializable");
    anonymize(&mut v, None);
    let path = fixture_dir().join(format!("{name}.json"));
    if std::env::var_os("ANYRAM_UPDATE_CONTRACT").is_some() {
        std::fs::create_dir_all(fixture_dir()).expect("fixture dir");
        let text = serde_json::to_string_pretty(&v).expect("json") + "\n";
        std::fs::write(&path, text).expect("write fixture");
        return;
    }
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}; run with ANYRAM_UPDATE_CONTRACT=1", path.display()));
    let fixture: Value = serde_json::from_str(&text).expect("fixture json");
    let (missing, extra) = diff(name, &v, &fixture);
    assert!(
        missing.is_empty() && extra.is_empty(),
        "{name}: IPC contract changed.\n  missing now: {missing:?}\n  new: {extra:?}\n\
         Update src/ipc/types.ts and regenerate with ANYRAM_UPDATE_CONTRACT=1"
    );
}

/// Keys missing from `live` and keys new in `live`, compared with `fixture`.
/// Keys only present on one side because a value was null or empty on the
/// other machine (e.g. no cgroup limit) are tolerated; keys under
/// containers present on both sides must match.
fn diff(name: &str, live: &Value, fixture: &Value) -> (Vec<String>, Vec<String>) {
    let (mut a, mut b) = (Shape::default(), Shape::default());
    keys(live, name, &mut a);
    keys(fixture, name, &mut b);
    let missing = b
        .keys
        .difference(&a.keys)
        .filter(|k| parent_present(k, &a.containers))
        .cloned()
        .collect();
    let extra = a
        .keys
        .difference(&b.keys)
        .filter(|k| parent_present(k, &b.containers))
        .cloned()
        .collect();
    (missing, extra)
}

/// A key counts as missing/extra only if its parent is a non-empty object or
/// array on the other side too (otherwise it was null or empty there).
fn parent_present(key: &str, containers: &BTreeSet<String>) -> bool {
    let parent = match (key.rfind('.'), key.ends_with("[]")) {
        (_, true) => &key[..key.len() - 2],
        (Some(i), false) => &key[..i],
        (None, false) => return true,
    };
    containers.contains(parent)
}

#[test]
fn diff_tolerates_null_containers_but_not_renames() {
    let fixture = serde_json::json!({"a": 1, "c": null, "l": [], "o": {"x": 1}});
    let live = serde_json::json!({"a": 1, "c": {"y": 2}, "l": [{"z": 1}], "o": {"x": 1}});
    assert_eq!(diff("t", &live, &fixture), (vec![], vec![]));
    assert_eq!(diff("t", &fixture, &live), (vec![], vec![]));
    let renamed = serde_json::json!({"b": 1, "c": null, "l": [], "o": {"w": 1}});
    let (missing, extra) = diff("t", &renamed, &fixture);
    assert_eq!(missing, vec!["t.a".to_string(), "t.o.x".to_string()]);
    assert_eq!(extra, vec!["t.b".to_string(), "t.o.w".to_string()]);
}

#[test]
fn contract_payloads_match_fixtures() {
    let dir = std::env::temp_dir().join(format!("anyram-contract-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let (tx, rx) = mpsc::channel();
    let mut cfg = Config::default();
    cfg.sampling.interval_secs = 1;
    let engine = Engine::start(
        cfg,
        None,
        None,
        Some(dir.join("history.db")),
        Arc::new(Sink(Mutex::new(tx))),
    )
    .expect("engine");
    let tick = rx.recv_timeout(Duration::from_secs(10)).expect("tick");
    rx.recv_timeout(Duration::from_secs(10)).expect("tick");
    check("tick", &tick);
    check("app_info", &commands::app_info(&engine));
    check(
        "overview",
        &commands::overview(&engine, 300, 5).expect("overview"),
    );
    let procs = commands::processes(&engine);
    check("processes", &procs);
    let me = std::process::id();
    let mine = procs
        .processes
        .iter()
        .find(|p| p.sample.pid() == me)
        .map(|p| p.sample.identity)
        .expect("own process is listed");
    check(
        "inspect_process",
        &commands::inspect_process(&engine, mine.pid, mine.start_time_ms),
    );
    check("health", &commands::health(&engine));
    check("recommendations", &commands::recommendations(&engine));
    check("config", &commands::get_config(&engine));
    check(
        "developer_status",
        &commands::watch_process(&engine, Some(mine.pid), mine.start_time_ms).expect("watch"),
    );
    check(
        "gaming_status",
        &commands::gaming_status(&engine, vec!["example".into()]).expect("gaming"),
    );
    lock(&engine.shared.storage)
        .writer
        .as_ref()
        .expect("writer")
        .flush(Duration::from_secs(5));
    check("history_stats", &commands::history_stats(&engine));
    check(
        "trend",
        &commands::history_trend(&engine, 1).expect("trend"),
    );
    engine.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
