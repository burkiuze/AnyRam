//! A measured value together with the reason it may be missing.

use serde::{Deserialize, Serialize};

/// Why a metric does or does not carry a value.
///
/// AnyRAM never substitutes `0` for a value it could not read: the four
/// non-`Available` states are reported separately so that the user can tell
/// "this platform does not have it" from "you lack permission" from "this
/// read failed just now".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    /// The value was measured.
    Available,
    /// The platform, kernel or configuration does not provide this metric.
    Unsupported,
    /// The metric exists but the current user is not allowed to read it.
    PermissionDenied,
    /// The metric is supported but was not collected in this sample (for
    /// example an expensive metric collected only on request).
    NotCollected,
    /// The read failed transiently (process exited, I/O error, parse error).
    Error,
}

/// How directly the value reflects what the operating system reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// Read verbatim from an OS counter.
    Exact,
    /// Computed from OS counters with a documented formula
    /// (e.g. `used_estimate = total - available`).
    Derived,
    /// A heuristic approximation; treat with care.
    Estimated,
}

/// A value plus the information needed to interpret its absence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric<T> {
    /// The measured value; `null` whenever `status != available`.
    pub value: Option<T>,
    pub status: Availability,
    /// Where the value came from, e.g. `/proc/meminfo:MemAvailable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<Quality>,
    /// Human readable explanation when the value is missing or derived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl<T> Metric<T> {
    /// A value read directly from the OS.
    pub fn exact(value: T, source: impl Into<String>) -> Self {
        Self {
            value: Some(value),
            status: Availability::Available,
            source: Some(source.into()),
            quality: Some(Quality::Exact),
            reason: None,
        }
    }

    /// A value computed from other values with a documented formula.
    pub fn derived(value: T, formula: impl Into<String>) -> Self {
        Self {
            value: Some(value),
            status: Availability::Available,
            source: None,
            quality: Some(Quality::Derived),
            reason: Some(formula.into()),
        }
    }

    /// A heuristic estimate.
    pub fn estimated(value: T, how: impl Into<String>) -> Self {
        Self {
            value: Some(value),
            status: Availability::Available,
            source: None,
            quality: Some(Quality::Estimated),
            reason: Some(how.into()),
        }
    }

    /// A metric without a value. `status` must not be `Available`.
    pub fn missing(status: Availability, reason: impl Into<String>) -> Self {
        debug_assert!(status != Availability::Available);
        Self {
            value: None,
            status,
            source: None,
            quality: None,
            reason: Some(reason.into()),
        }
    }

    pub fn unsupported(reason: impl Into<String>) -> Self {
        Self::missing(Availability::Unsupported, reason)
    }

    pub fn denied(reason: impl Into<String>) -> Self {
        Self::missing(Availability::PermissionDenied, reason)
    }

    pub fn not_collected(reason: impl Into<String>) -> Self {
        Self::missing(Availability::NotCollected, reason)
    }

    pub fn error(reason: impl Into<String>) -> Self {
        Self::missing(Availability::Error, reason)
    }

    pub fn is_available(&self) -> bool {
        self.status == Availability::Available && self.value.is_some()
    }

    /// Borrow the value if present.
    pub fn get(&self) -> Option<&T> {
        self.value.as_ref()
    }

    /// Transform the value, keeping provenance.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Metric<U> {
        Metric {
            value: self.value.map(f),
            status: self.status,
            source: self.source,
            quality: self.quality,
            reason: self.reason,
        }
    }
}

impl<T: Copy> Metric<T> {
    /// Copy the value out if present.
    pub fn value(&self) -> Option<T> {
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_metric_serializes_null_not_zero() {
        let m: Metric<u64> = Metric::unsupported("no PSI on this kernel");
        let json = serde_json::to_value(&m).unwrap();
        assert!(json["value"].is_null());
        assert_eq!(json["status"], "unsupported");
        assert_eq!(json["reason"], "no PSI on this kernel");
    }

    #[test]
    fn exact_metric_roundtrip() {
        let m = Metric::exact(42u64, "/proc/meminfo:MemTotal");
        let s = serde_json::to_string(&m).unwrap();
        let back: Metric<u64> = serde_json::from_str(&s).unwrap();
        assert_eq!(back, m);
        assert!(back.is_available());
        assert_eq!(back.value(), Some(42));
    }

    #[test]
    fn map_keeps_status() {
        let m: Metric<u64> = Metric::denied("needs root");
        let mapped = m.map(|v| v * 2);
        assert_eq!(mapped.status, Availability::PermissionDenied);
        assert_eq!(mapped.value, None);
    }
}
