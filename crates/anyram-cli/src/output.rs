//! Terminal output helpers: colour (respecting NO_COLOR and non-TTY),
//! tables and JSON envelopes. Machine output goes to stdout only; logs and
//! progress go to stderr.

use anyram_core::PressureLevel;
use anyram_core::time::UtcTime;
use serde::Serialize;
use std::io::{IsTerminal, Write};

#[derive(Debug, Clone, Copy)]
pub struct Style {
    color: bool,
}

impl Style {
    pub fn detect(no_color_flag: bool) -> Self {
        let no_color_env = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        Self {
            color: !no_color_flag && !no_color_env && std::io::stdout().is_terminal(),
        }
    }

    fn paint(&self, s: &str, code: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }

    pub fn bold(&self, s: &str) -> String {
        self.paint(s, "1")
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint(s, "2")
    }
    pub fn green(&self, s: &str) -> String {
        self.paint(s, "32")
    }
    pub fn yellow(&self, s: &str) -> String {
        self.paint(s, "33")
    }
    pub fn red(&self, s: &str) -> String {
        self.paint(s, "31")
    }

    /// Pressure label with colour *and* a text marker, so meaning never
    /// depends on colour alone.
    pub fn level(&self, l: PressureLevel) -> String {
        let text = match l {
            PressureLevel::Unknown => "? Unknown",
            PressureLevel::Normal => "● Normal",
            PressureLevel::Elevated => "▲ Elevated",
            PressureLevel::High => "▲▲ High",
            PressureLevel::Critical => "■ Critical",
        };
        match l {
            PressureLevel::Unknown => self.dim(text),
            PressureLevel::Normal => self.green(text),
            PressureLevel::Elevated | PressureLevel::High => self.yellow(text),
            PressureLevel::Critical => self.red(text),
        }
    }
}

/// Wrap a payload in the standard envelope.
pub fn envelope(kind: &str, payload: serde_json::Value) -> serde_json::Value {
    let mut obj = serde_json::json!({
        "schema_version": anyram_core::SCHEMA_VERSION,
        "kind": kind,
        "anyram_version": anyram_core::ANYRAM_VERSION,
        "generated_at": UtcTime::now(),
    });
    if let (Some(o), serde_json::Value::Object(p)) = (obj.as_object_mut(), payload) {
        for (k, v) in p {
            o.insert(k, v);
        }
    }
    obj
}

/// Print one pretty JSON document to stdout.
pub fn print_json<T: Serialize>(value: &T) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, value)?;
    writeln!(out)?;
    out.flush()
}

/// Print one compact JSON line (NDJSON) to stdout and flush.
pub fn print_ndjson<T: Serialize>(value: &T) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, value)?;
    writeln!(out)?;
    out.flush()
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Right,
}

/// Render a plain-text table.
pub fn table(headers: &[&str], rows: &[Vec<String>], align: &[Align]) -> String {
    let n = headers.len();
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for r in rows {
        for (i, c) in r.iter().enumerate().take(n) {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    let fmt_row = |cells: &[String]| -> String {
        let mut line = String::new();
        for (i, width) in widths.iter().enumerate() {
            let c = cells.get(i).map_or("", String::as_str);
            let pad = width.saturating_sub(c.chars().count());
            let a = align.get(i).copied().unwrap_or(Align::Left);
            if i > 0 {
                line.push_str("  ");
            }
            match a {
                Align::Left => {
                    line.push_str(c);
                    if i + 1 < n {
                        line.push_str(&" ".repeat(pad));
                    }
                }
                Align::Right => {
                    line.push_str(&" ".repeat(pad));
                    line.push_str(c);
                }
            }
        }
        line
    };
    let mut out = fmt_row(&headers.iter().map(|h| h.to_string()).collect::<Vec<_>>());
    out.push('\n');
    for r in rows {
        out.push_str(&fmt_row(r));
        out.push('\n');
    }
    out
}

/// A text bar of `width` cells for a ratio in 0..1.
pub fn bar(ratio: f64, width: usize) -> String {
    let filled = ((ratio.clamp(0.0, 1.0) * width as f64).round() as usize).min(width);
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

pub fn opt_pct(v: Option<f32>) -> String {
    v.map_or_else(|| "n/a".into(), |p| format!("{p:.1}"))
}

/// Truncate to `max` characters with an ellipsis.
pub fn trunc(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_alignment() {
        let t = table(
            &["A", "NUM"],
            &[
                vec!["x".into(), "1".into()],
                vec!["long".into(), "100".into()],
            ],
            &[Align::Left, Align::Right],
        );
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines[0], "A     NUM");
        assert_eq!(lines[1], "x       1");
        assert_eq!(lines[2], "long  100");
    }

    #[test]
    fn bar_and_trunc() {
        assert_eq!(bar(0.5, 4), "██░░");
        assert_eq!(bar(2.0, 2), "██");
        assert_eq!(trunc("abcdef", 4), "abc…");
        assert_eq!(trunc("ab", 4), "ab");
    }

    #[test]
    fn envelope_merges() {
        let v = envelope("status", serde_json::json!({"a": 1}));
        assert_eq!(v["kind"], "status");
        assert_eq!(v["a"], 1);
        assert_eq!(v["schema_version"], anyram_core::SCHEMA_VERSION);
    }
}
