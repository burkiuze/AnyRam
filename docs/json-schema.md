# JSON output (schema version 1.0)

Every JSON document written by the CLI starts with the same envelope:

```json
{
  "schema_version": "1.0",
  "kind": "status",
  "anyram_version": "0.1.0",
  "generated_at": "2026-12-11T22:53:20.963Z"
}
```

`schema_version` follows semantic versioning: adding fields is a minor
change; renaming/removing fields or changing their meaning is a major
change. Consumers should ignore unknown fields.

| `kind` | Produced by | Main fields |
|---|---|---|
| `status` | `anyram status --json` | `platform`, `snapshot`, `pressure`, `top_processes`, `self_usage`, `notes` |
| `monitor_sample` | `anyram monitor --json` (NDJSON, one per line) | `seq`, `gap_before`, `snapshot`, `pressure`, `alert`, `top_processes`, `collect_micros` |
| `analysis` | `anyram analyze --json`, `report --format json` | `snapshot`, `pressure`, `prediction`, `growth`, `recommendations`, `top_processes`, `alerts`, `observation`, `capabilities`, `notes` |
| `processes` | `anyram processes --json` | `processes`, `sort`, `matched`, `total_visible`, `cpu_scale`, `notes` |
| `process` | `anyram inspect --json` | `process` (every available metric), `capabilities` |
| `growth_analysis` | `anyram leaks --json` | `findings`, `suspected`, `insufficient_data`, `tracked`, `thresholds`, `label_policy`, `notes` |
| `benchmark` | `anyram benchmark --output x.json` | `target`, `interval_ms`, `end_reason`, `environment`, `summary`, `samples`, `notes` |
| `benchmark_comparison` | `anyram compare a.json b.json --json` | `rows` (`metric`, `unit`, `a`, `b`, `delta`, `delta_percent`), `warnings` |
| `workload_capture` | `anyram gaming capture` | `label`, `workload`, `system`, `background`, `notes` |
| `workload_comparison` | `anyram compare before.json after.json` | `rows`, `caveats` |
| `doctor` | `anyram doctor --json` | `platform`, `capabilities`, `collection_cost`, `self_usage`, `elevated`, `paths`, `privacy`, `limitations` |

Conventions:

- Bytes are integers. `null` means "not available"; the corresponding
  `Metric` carries `status` and `reason`.
- Timestamps are RFC 3339 UTC strings with millisecond precision.
- `cpu_percent` is relative to all logical CPUs (100 = whole machine).
- Pressure levels: `unknown`, `normal`, `elevated`, `high`, `critical`.
- Growth verdicts: `suspected_sustained_growth`, `no_sustained_growth`,
  `insufficient_data` (with `reason`).

The exact field lists are defined by the Rust types in
`crates/anyram-core/src/model.rs` and `crates/anyram-analysis/src/*.rs`;
`crates/anyram-cli/tests/cli.rs` checks the envelope and key fields.
