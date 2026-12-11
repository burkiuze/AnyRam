//! Byte, size and duration helpers.
//!
//! All amounts are bytes in the backend. Presentation uses IEC binary units
//! (1 KiB = 1024 B) and always labels them explicitly.

use crate::error::CoreError;
use std::time::Duration;

pub const KIB: u64 = 1024;
pub const MIB: u64 = 1024 * KIB;
pub const GIB: u64 = 1024 * MIB;
pub const TIB: u64 = 1024 * GIB;

/// Convert a kibibyte count (as used by `/proc/meminfo`) to bytes without
/// overflowing. Returns `None` on overflow.
pub fn kib_to_bytes(kib: u64) -> Option<u64> {
    kib.checked_mul(KIB)
}

/// Convert a page count to bytes without overflowing.
pub fn pages_to_bytes(pages: u64, page_size: u64) -> Option<u64> {
    pages.checked_mul(page_size)
}

/// Format bytes with an IEC unit, e.g. `1.50 GiB`, `512 B`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < KIB {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else if value >= 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

/// Format an optional byte count, using `n/a` when missing.
pub fn format_opt_bytes(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "n/a".to_string(), format_bytes)
}

/// Format a signed byte rate in MiB per minute, e.g. `+3.20 MiB/min`.
pub fn format_mib_per_min(bytes_per_sec: f64) -> String {
    let v = bytes_per_sec * 60.0 / MIB as f64;
    format!("{v:+.2} MiB/min")
}

/// Parse a size such as `32MiB`, `1.5GiB`, `512K`, `100` (bytes).
/// Decimal suffixes (`MB`, `GB`) are accepted and treated as binary for
/// convenience only when explicitly written as `MB`/`GB` — they are
/// interpreted as SI (10^6, 10^9) to avoid ambiguity.
pub fn parse_size(input: &str) -> Result<u64, CoreError> {
    let s = input.trim();
    let err = |reason: &str| CoreError::Parse {
        value: input.to_string(),
        reason: reason.to_string(),
    };
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    if num.is_empty() {
        return Err(err("missing number"));
    }
    let value: f64 = num.parse().map_err(|_| err("not a number"))?;
    let mult: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "k" | "kib" => KIB as f64,
        "m" | "mib" => MIB as f64,
        "g" | "gib" => GIB as f64,
        "t" | "tib" => TIB as f64,
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        _ => return Err(err("unknown unit (use B, KiB, MiB, GiB, TiB)")),
    };
    let bytes = value * mult;
    if !bytes.is_finite() || bytes < 0.0 || bytes > u64::MAX as f64 {
        return Err(err("out of range"));
    }
    Ok(bytes.round() as u64)
}

/// Parse a duration such as `90s`, `10m`, `1h`, `1h30m`, `500ms`, `45`
/// (seconds).
pub fn parse_duration(input: &str) -> Result<Duration, CoreError> {
    let s = input.trim();
    let err = |reason: &str| CoreError::Parse {
        value: input.to_string(),
        reason: reason.to_string(),
    };
    if s.is_empty() {
        return Err(err("empty duration"));
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        let secs: u64 = s.parse().map_err(|_| err("out of range"))?;
        return Ok(Duration::from_secs(secs));
    }
    let mut total_ms: u128 = 0;
    let mut rest = s;
    while !rest.is_empty() {
        let n_end = rest
            .find(|c: char| !c.is_ascii_digit())
            .ok_or_else(|| err("missing unit"))?;
        if n_end == 0 {
            return Err(err("expected a number"));
        }
        let n: u128 = rest[..n_end].parse().map_err(|_| err("out of range"))?;
        rest = &rest[n_end..];
        let u_end = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len());
        let unit = &rest[..u_end];
        rest = &rest[u_end..];
        let mult: u128 = match unit {
            "ms" => 1,
            "s" => 1000,
            "m" | "min" => 60_000,
            "h" => 3_600_000,
            "d" => 86_400_000,
            _ => return Err(err("unknown unit (use ms, s, m, h, d)")),
        };
        total_ms = total_ms
            .checked_add(n.checked_mul(mult).ok_or_else(|| err("out of range"))?)
            .ok_or_else(|| err("out of range"))?;
    }
    let ms = u64::try_from(total_ms).map_err(|_| err("out of range"))?;
    Ok(Duration::from_millis(ms))
}

/// Format a duration compactly: `1h 05m`, `3m 20s`, `12s`.
pub fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 3600 {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else if secs > 0 {
        format!("{secs}s")
    } else {
        format!("{}ms", d.as_millis())
    }
}

/// Ratio `part / whole` in `[0, 1]`, or `None` when `whole == 0`.
pub fn ratio(part: u64, whole: u64) -> Option<f64> {
    if whole == 0 {
        None
    } else {
        Some((part as f64 / whole as f64).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_iec() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.00 KiB");
        assert_eq!(format_bytes(1536 * MIB), "1.50 GiB");
        assert_eq!(format_bytes(15 * GIB + GIB / 2), "15.5 GiB");
        assert_eq!(format_bytes(512 * GIB), "512 GiB");
        assert_eq!(format_bytes(u64::MAX), "16384 PiB");
    }

    #[test]
    fn kib_conversion_overflow() {
        assert_eq!(kib_to_bytes(2), Some(2048));
        assert_eq!(kib_to_bytes(u64::MAX), None);
        assert_eq!(pages_to_bytes(u64::MAX / 2, 4096), None);
    }

    #[test]
    fn parses_sizes() {
        assert_eq!(parse_size("32MiB").unwrap(), 32 * MIB);
        assert_eq!(parse_size("32 MiB").unwrap(), 32 * MIB);
        assert_eq!(parse_size("1.5GiB").unwrap(), 3 * GIB / 2);
        assert_eq!(parse_size("100").unwrap(), 100);
        assert_eq!(parse_size("1MB").unwrap(), 1_000_000);
        assert!(parse_size("abc").is_err());
        assert!(parse_size("12 parsecs").is_err());
        assert!(parse_size("99999999999999999999999TiB").is_err());
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("10m").unwrap(), Duration::from_secs(600));
        assert_eq!(parse_duration("60s").unwrap(), Duration::from_secs(60));
        assert_eq!(parse_duration("1h30m").unwrap(), Duration::from_secs(5400));
        assert_eq!(parse_duration("500ms").unwrap(), Duration::from_millis(500));
        assert_eq!(parse_duration("45").unwrap(), Duration::from_secs(45));
        assert!(parse_duration("").is_err());
        assert!(parse_duration("10x").is_err());
        assert!(parse_duration("m").is_err());
        assert!(parse_duration("99999999999999999999999d").is_err());
    }

    #[test]
    fn formats_rates_and_durations() {
        assert_eq!(format_mib_per_min(MIB as f64 / 60.0), "+1.00 MiB/min");
        assert_eq!(format_duration(Duration::from_secs(3900)), "1h 05m");
        assert_eq!(format_duration(Duration::from_secs(200)), "3m 20s");
        assert_eq!(format_duration(Duration::from_millis(20)), "20ms");
    }

    #[test]
    fn ratio_handles_zero() {
        assert_eq!(ratio(1, 0), None);
        assert_eq!(ratio(1, 4), Some(0.25));
        assert_eq!(ratio(8, 4), Some(1.0));
    }
}
