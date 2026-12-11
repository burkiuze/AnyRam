//! UTC wall-clock timestamps serialized as RFC 3339.
//!
//! Wall-clock time is only used to *label* samples. Intervals, rates and
//! timeouts are measured with [`std::time::Instant`] (monotonic) so that clock
//! adjustments cannot produce negative or inflated durations.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since the Unix epoch, UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct UtcTime(pub i64);

impl UtcTime {
    pub fn now() -> Self {
        let ms = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
            // Clock set before 1970: represent as negative offset.
            Err(e) => -i64::try_from(e.duration().as_millis()).unwrap_or(i64::MAX),
        };
        UtcTime(ms)
    }

    pub fn from_unix_secs(secs: u64) -> Self {
        UtcTime(
            i64::try_from(secs)
                .unwrap_or(i64::MAX / 1000)
                .saturating_mul(1000),
        )
    }

    pub fn as_millis(self) -> i64 {
        self.0
    }

    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / 1000.0
    }

    /// Signed difference `self - earlier` in milliseconds.
    pub fn millis_since(self, earlier: UtcTime) -> i64 {
        self.0.saturating_sub(earlier.0)
    }

    pub fn add_millis(self, ms: i64) -> Self {
        UtcTime(self.0.saturating_add(ms))
    }

    /// Format as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
    pub fn to_rfc3339(self) -> String {
        let ms = self.0.rem_euclid(1000);
        let secs = self.0.div_euclid(1000);
        let days = secs.div_euclid(86_400);
        let sod = secs.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
            sod / 3600,
            (sod % 3600) / 60,
            sod % 60
        )
    }

    /// Parse the subset of RFC 3339 produced by [`UtcTime::to_rfc3339`]
    /// (fractional seconds optional, `Z` or `+00:00` offset).
    pub fn parse_rfc3339(s: &str) -> Option<Self> {
        let s = s.trim();
        let (body, offset_secs) = if let Some(b) = s.strip_suffix('Z') {
            (b, 0i64)
        } else if s.len() > 6 {
            let (b, off) = s.split_at(s.len() - 6);
            let sign = match off.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let oh: i64 = off.get(1..3)?.parse().ok()?;
            let om: i64 = off.get(4..6)?.parse().ok()?;
            (b, sign * (oh * 3600 + om * 60))
        } else {
            return None;
        };
        let (date, time) = body.split_once('T')?;
        let mut dp = date.split('-');
        let y: i64 = dp.next()?.parse().ok()?;
        let mo: u32 = dp.next()?.parse().ok()?;
        let d: u32 = dp.next()?.parse().ok()?;
        let (hms, frac) = match time.split_once('.') {
            Some((a, b)) => (a, Some(b)),
            None => (time, None),
        };
        let mut tp = hms.split(':');
        let h: i64 = tp.next()?.parse().ok()?;
        let mi: i64 = tp.next()?.parse().ok()?;
        let se: i64 = tp.next()?.parse().ok()?;
        if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
            return None;
        }
        let ms: i64 = match frac {
            Some(f) if !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()) => {
                let mut padded = f.chars().take(3).collect::<String>();
                while padded.len() < 3 {
                    padded.push('0');
                }
                padded.parse().ok()?
            }
            Some(_) => return None,
            None => 0,
        };
        let days = days_from_civil(y, mo, d);
        let secs = days * 86_400 + h * 3600 + mi * 60 + se - offset_secs;
        Some(UtcTime(secs * 1000 + ms))
    }
}

impl fmt::Display for UtcTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

impl Serialize for UtcTime {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_rfc3339())
    }
}

impl<'de> Deserialize<'de> for UtcTime {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        UtcTime::parse_rfc3339(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid RFC 3339 timestamp: {s}")))
    }
}

// Howard Hinnant's civil calendar algorithms (public domain).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_formats() {
        assert_eq!(UtcTime(0).to_rfc3339(), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn known_date_formats() {
        // 2024-02-29T12:34:56.789Z (leap day)
        let t = UtcTime(1_709_210_096_789);
        assert_eq!(t.to_rfc3339(), "2024-02-29T12:34:56.789Z");
    }

    #[test]
    fn roundtrip_many() {
        for ms in [
            0i64,
            1,
            999,
            86_399_999,
            951_782_400_000,
            4_102_444_800_123,
            -1,
            -86_400_001,
        ] {
            let t = UtcTime(ms);
            assert_eq!(UtcTime::parse_rfc3339(&t.to_rfc3339()), Some(t), "{ms}");
        }
    }

    #[test]
    fn parses_offsets_and_no_fraction() {
        let a = UtcTime::parse_rfc3339("2024-01-01T03:00:00+03:00").unwrap();
        let b = UtcTime::parse_rfc3339("2024-01-01T00:00:00Z").unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn rejects_garbage() {
        assert!(UtcTime::parse_rfc3339("yesterday").is_none());
        assert!(UtcTime::parse_rfc3339("2024-13-01T00:00:00Z").is_none());
        assert!(UtcTime::parse_rfc3339("2024-01-01T00:00:00.x1Z").is_none());
    }

    #[test]
    fn serde_uses_string() {
        let json = serde_json::to_string(&UtcTime(0)).unwrap();
        assert_eq!(json, "\"1970-01-01T00:00:00.000Z\"");
    }
}
