//! Safe CSV writing.
//!
//! Text cells that a spreadsheet could interpret as a formula (starting
//! with `=`, `+`, `-`, `@`, tab or carriage return) are prefixed with a
//! single quote (OWASP CSV-injection guidance). All cells are quoted when
//! they contain separators, quotes or newlines.

/// Escape one text cell.
pub fn csv_text(s: &str) -> String {
    let needs_guard = s
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r'));
    let body = if needs_guard {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if body.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", body.replace('"', "\"\""))
    } else {
        body
    }
}

/// Format an optional number cell (empty when missing — never `0`).
pub fn csv_num<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map(|x| x.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_formulas() {
        assert_eq!(csv_text("=cmd|' /C calc'!A0"), "'=cmd|' /C calc'!A0");
        assert_eq!(csv_text("+1"), "'+1");
        assert_eq!(csv_text("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(csv_text("-2"), "'-2");
        assert_eq!(csv_text("firefox"), "firefox");
    }

    #[test]
    fn quotes_separators() {
        assert_eq!(csv_text("a,b"), "\"a,b\"");
        assert_eq!(csv_text("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_text("=a,b"), "\"'=a,b\"");
        assert_eq!(csv_num::<u64>(None), "");
        assert_eq!(csv_num(Some(5)), "5");
    }
}
