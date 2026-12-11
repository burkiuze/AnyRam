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

/// Collect `path.key` entries for every object key, following the first
/// element of arrays.
fn keys(v: &Value, prefix: &str, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                let p = format!("{prefix}.{k}");
                out.insert(p.clone());
                keys(x, &p, out);
            }
        }
        Value::Array(a) => {
            if let Some(first) = a.first() {
                let p = format!("{prefix}[]");
                out.insert(p.clone());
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
    let (mut a, mut b) = (
        BTreeSet::from([name.to_string()]),
        BTreeSet::from([name.to_string()]),
    );
    keys(&v, name, &mut a);
    keys(&fixture, name, &mut b);
    // Keys only present in one side because a value was null/empty on this
    // machine are tolerated; keys that exist in both trees must match.
    let missing: Vec<_> = b.difference(&a).filter(|k| parent_present(k, &a)).collect();
    let extra: Vec<_> = a.difference(&b).filter(|k| parent_present(k, &b)).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "{name}: IPC contract changed.\n  missing now: {missing:?}\n  new: {extra:?}\n\
         Update src/ipc/types.ts and regenerate with ANYRAM_UPDATE_CONTRACT=1"
    );
}

/// A key counts as missing/extra only if its parent object exists on the
/// other side too (otherwise the parent was null or an empty array there).
fn parent_present(key: &str, set: &BTreeSet<String>) -> bool {
    key.rfind('.').is_none_or(|i| set.contains(&key[..i]))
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
