//! User configuration shared by the CLI, TUI and desktop app.
//!
//! Stored as JSON (`config.json` in the OS config directory). Every field
//! has a default, so partial files are valid. All thresholds are
//! *heuristic starting points*, not validated universal limits.

use crate::error::{CoreError, Result};
use crate::units::MIB;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub sampling: SamplingConfig,
    pub history: HistoryConfig,
    pub pressure: PressureThresholds,
    pub leak: LeakThresholds,
    pub prediction: PredictionConfig,
    pub ui: UiConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SamplingConfig {
    /// System + process sampling interval, 1–60 seconds.
    pub interval_secs: u32,
    /// Interval for expensive per-process metrics (PSS), seconds.
    pub deep_interval_secs: u32,
    /// Interval used when the OS reports a low-power/battery-saver state.
    pub low_power_interval_secs: u32,
}

impl Default for SamplingConfig {
    fn default() -> Self {
        Self {
            interval_secs: 2,
            deep_interval_secs: 30,
            low_power_interval_secs: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryConfig {
    /// Persist samples to the local SQLite database.
    pub enabled: bool,
    /// Keep per-minute system aggregates this long.
    pub retention_days: u32,
    /// Keep raw (per-sample) system rows this long before downsampling.
    pub raw_system_retention_hours: u32,
    /// Keep per-process rows this long.
    pub process_retention_hours: u32,
    /// Only the top N processes by resident memory are persisted per sample.
    pub processes_per_sample: u32,
    /// Target maximum database size including WAL, MiB.
    pub quota_mib: u32,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            retention_days: 7,
            raw_system_retention_hours: 24,
            process_retention_hours: 24,
            processes_per_sample: 50,
            quota_mib: 100,
        }
    }
}

/// Starting thresholds for memory pressure. Each signal is classified
/// independently; see `anyram-analysis::pressure` for how they combine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PressureThresholds {
    /// Available/total below these ratios → Elevated / High / Critical.
    pub available_ratio: [f64; 3],
    /// PSI `some avg10` (%) at or above → Elevated / High / Critical.
    pub psi_some_avg10: [f64; 3],
    /// PSI `full avg10` (%) at or above → Elevated / High / Critical.
    pub psi_full_avg10: [f64; 3],
    /// Commit used/limit at or above → Elevated / High / Critical.
    pub commit_ratio: [f64; 3],
    /// Swap-in rate (bytes/s) at or above → Elevated / High / Critical.
    pub swap_in_bytes_per_sec: [f64; 3],
    /// Consecutive samples required before the level changes.
    pub consecutive_samples: u32,
    /// Relative margin applied to thresholds when de-escalating, so a
    /// value hovering around a threshold does not flap.
    pub hysteresis_margin: f64,
}

impl Default for PressureThresholds {
    fn default() -> Self {
        Self {
            available_ratio: [0.20, 0.10, 0.05],
            psi_some_avg10: [5.0, 15.0, 30.0],
            psi_full_avg10: [1.0, 5.0, 15.0],
            commit_ratio: [0.80, 0.90, 0.97],
            swap_in_bytes_per_sec: [(MIB) as f64, (10 * MIB) as f64, (50 * MIB) as f64],
            consecutive_samples: 3,
            hysteresis_margin: 0.15,
        }
    }
}

/// Filters for "suspected sustained memory growth". Defaults are initial
/// heuristics, not validated universal thresholds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeakThresholds {
    /// Minimum observation span, seconds.
    pub min_duration_secs: u64,
    /// Minimum number of valid samples.
    pub min_samples: usize,
    /// Minimum growth between the start and end windows, bytes.
    pub min_growth_bytes: u64,
    /// Ignore samples taken within this many seconds of process start
    /// (start-up allocations, cache warm-up).
    pub warmup_secs: u64,
    /// Minimum share of rising segments (0–1).
    pub min_rising_fraction: f64,
    /// Maximum drawdown relative to total growth (0–1).
    pub max_drawdown_fraction: f64,
    /// Growth in the second half must be at least this share of the first
    /// half's rate; a plateau suggests warm-up rather than a leak.
    pub min_late_rate_fraction: f64,
}

impl Default for LeakThresholds {
    fn default() -> Self {
        Self {
            min_duration_secs: 600,
            min_samples: 100,
            min_growth_bytes: 32 * MIB,
            warmup_secs: 120,
            min_rising_fraction: 0.6,
            max_drawdown_fraction: 0.5,
            min_late_rate_fraction: 0.3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PredictionConfig {
    /// Minimum history needed before any projection is shown, seconds.
    pub min_window_secs: u64,
    /// Maximum history considered, seconds.
    pub max_window_secs: u64,
    /// Projection horizons, seconds.
    pub horizons_secs: Vec<u64>,
}

impl Default for PredictionConfig {
    fn default() -> Self {
        Self {
            min_window_secs: 15 * 60,
            max_window_secs: 60 * 60,
            horizons_secs: vec![5 * 60, 15 * 60],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// `system`, `dark` or `light`.
    pub theme: String,
    /// BCP 47 language tag; `en` and `tr` ship today.
    pub language: String,
    /// What closing the main window does: `quit` (default) or `minimize`.
    /// AnyRAM never keeps running hidden without telling the user.
    pub close_behavior: String,
    /// Set once the first-run privacy notice has been acknowledged.
    pub privacy_notice_acknowledged: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            language: "en".into(),
            close_behavior: "quit".into(),
            privacy_notice_acknowledged: false,
        }
    }
}

fn check_ascending(name: &str, t: &[f64; 3]) -> Result<()> {
    if t.iter().any(|v| !v.is_finite() || *v < 0.0) || !(t[0] <= t[1] && t[1] <= t[2]) {
        return Err(CoreError::InvalidConfig(format!(
            "{name} must be three non-negative ascending values"
        )));
    }
    Ok(())
}

impl Config {
    /// Validate ranges; returns the first problem found.
    pub fn validate(&self) -> Result<()> {
        let s = &self.sampling;
        if !(1..=60).contains(&s.interval_secs) {
            return Err(CoreError::InvalidConfig(
                "sampling.interval_secs must be between 1 and 60".into(),
            ));
        }
        if !(1..=3600).contains(&s.deep_interval_secs)
            || !(1..=60).contains(&s.low_power_interval_secs)
        {
            return Err(CoreError::InvalidConfig(
                "sampling intervals out of range".into(),
            ));
        }
        let h = &self.history;
        if h.retention_days == 0 || h.retention_days > 365 {
            return Err(CoreError::InvalidConfig(
                "history.retention_days must be 1–365".into(),
            ));
        }
        if h.process_retention_hours == 0 || h.raw_system_retention_hours == 0 {
            return Err(CoreError::InvalidConfig(
                "history retention hours must be > 0".into(),
            ));
        }
        if h.quota_mib < 8 {
            return Err(CoreError::InvalidConfig(
                "history.quota_mib must be at least 8".into(),
            ));
        }
        let p = &self.pressure;
        let a = p.available_ratio;
        if a.iter().any(|v| !(0.0..=1.0).contains(v)) || !(a[0] >= a[1] && a[1] >= a[2]) {
            return Err(CoreError::InvalidConfig(
                "pressure.available_ratio must be three descending ratios in 0..1".into(),
            ));
        }
        check_ascending("pressure.psi_some_avg10", &p.psi_some_avg10)?;
        check_ascending("pressure.psi_full_avg10", &p.psi_full_avg10)?;
        check_ascending("pressure.commit_ratio", &p.commit_ratio)?;
        check_ascending("pressure.swap_in_bytes_per_sec", &p.swap_in_bytes_per_sec)?;
        if p.consecutive_samples == 0 || p.consecutive_samples > 100 {
            return Err(CoreError::InvalidConfig(
                "pressure.consecutive_samples must be 1–100".into(),
            ));
        }
        if !(0.0..0.9).contains(&p.hysteresis_margin) {
            return Err(CoreError::InvalidConfig(
                "pressure.hysteresis_margin must be in 0..0.9".into(),
            ));
        }
        let l = &self.leak;
        if l.min_samples < 10 || l.min_duration_secs < 60 {
            return Err(CoreError::InvalidConfig(
                "leak.min_samples >= 10 and leak.min_duration_secs >= 60 required".into(),
            ));
        }
        for (name, v) in [
            ("leak.min_rising_fraction", l.min_rising_fraction),
            ("leak.max_drawdown_fraction", l.max_drawdown_fraction),
            ("leak.min_late_rate_fraction", l.min_late_rate_fraction),
        ] {
            if !(0.0..=1.0).contains(&v) {
                return Err(CoreError::InvalidConfig(format!("{name} must be in 0..1")));
            }
        }
        if !matches!(self.ui.theme.as_str(), "system" | "dark" | "light") {
            return Err(CoreError::InvalidConfig(
                "ui.theme must be system, dark or light".into(),
            ));
        }
        if !matches!(self.ui.close_behavior.as_str(), "quit" | "minimize") {
            return Err(CoreError::InvalidConfig(
                "ui.close_behavior must be quit or minimize".into(),
            ));
        }
        Ok(())
    }

    /// Load from `path`; a missing file yields defaults.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let cfg: Config = serde_json::from_str(&text)?;
                cfg.validate()?;
                Ok(cfg)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Validate and atomically write to `path` (write temp file, rename).
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        Config::default().validate().unwrap();
    }

    #[test]
    fn partial_json_uses_defaults() {
        let cfg: Config = serde_json::from_str(r#"{"sampling":{"interval_secs":5}}"#).unwrap();
        assert_eq!(cfg.sampling.interval_secs, 5);
        assert_eq!(cfg.history.retention_days, 7);
        cfg.validate().unwrap();
    }

    #[test]
    fn rejects_out_of_range_interval() {
        let mut cfg = Config::default();
        cfg.sampling.interval_secs = 0;
        assert!(cfg.validate().is_err());
        cfg.sampling.interval_secs = 61;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn rejects_bad_thresholds() {
        let mut cfg = Config::default();
        cfg.pressure.available_ratio = [0.05, 0.10, 0.20];
        assert!(cfg.validate().is_err());
        let mut cfg = Config::default();
        cfg.pressure.psi_some_avg10 = [10.0, 5.0, 30.0];
        assert!(cfg.validate().is_err());
        let mut cfg = Config::default();
        cfg.ui.theme = "neon".into();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("anyram-cfg-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let mut cfg = Config::default();
        cfg.ui.language = "tr".into();
        cfg.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), cfg);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(Config::load(&path).unwrap(), Config::default());
    }
}
