//! A minimal deterministic JSON writer: fixed key order (the
//! caller emits in order), shortest-round-trip floats, full string
//! escaping. Frozen estate artefacts must serialise identically on
//! every run and every host — no map iteration order is involved.

/// Escape a string for JSON output (with surrounding quotes).
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Format an f64 deterministically (Rust's Display is
/// shortest-round-trip for finite values; non-finite values are
/// refused by assertion — geometry facts are finite by contract).
pub fn number(value: f64) -> String {
    assert!(value.is_finite(), "json: non-finite number {value}");
    if value == 0.0 {
        return "0".to_string();
    }
    format!("{value}")
}
