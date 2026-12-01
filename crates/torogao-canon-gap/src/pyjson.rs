//! Byte-exact re-implementation of the Python serialization the foundry
//! spec convention uses: `json.dumps(value, indent=1)` with the default
//! `ensure_ascii=True`, no trailing newline. The canon-gap acceptance
//! trial (the Lux fills) is defined byte-for-byte against this format, so
//! every rule here mirrors CPython's `json` encoder:
//!
//! - one-space indent per level, `": "` after object keys, items on
//!   separate lines, empty containers as `{}` / `[]`;
//! - strings escape `"`, `\`, the C0 controls (short forms where Python
//!   has them), DEL, and every non-ASCII code point as `\uXXXX`
//!   (surrogate pairs above U+FFFF), hex lowercase;
//! - floats print with Python's `repr` rules: the shortest digit string
//!   that round-trips (via `ryu`), fixed notation for decimal exponents
//!   in `[-4, 16)`, scientific otherwise, integral values keep `.0`.

use serde_json::Value;

/// Serialize `value` exactly as CPython `json.dumps(value, indent=1)`.
pub fn dumps(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, 0, &mut out);
    out
}

fn write_indent(level: usize, out: &mut String) {
    for _ in 0..level {
        out.push(' ');
    }
}

fn write_value(value: &Value, level: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else if let Some(f) = n.as_f64() {
                out.push_str(&py_float_repr(f));
            } else {
                out.push_str(&n.to_string());
            }
        }
        Value::String(s) => write_string(s, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                write_indent(level + 1, out);
                write_value(item, level + 1, out);
            }
            out.push('\n');
            write_indent(level, out);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (i, (key, val)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                write_indent(level + 1, out);
                write_string(key, out);
                out.push_str(": ");
                write_value(val, level + 1, out);
            }
            out.push('\n');
            write_indent(level, out);
            out.push('}');
        }
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if (c as u32) < 0x7f => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
        }
    }
    out.push('"');
}

/// Python `repr` for an f64: shortest round-trip digits, Python's
/// fixed/scientific cut-over, `e+NN` exponents of at least two digits.
pub fn py_float_repr(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    let neg = f < 0.0;
    // ryu's shortest form, e.g. "3.48e-4", "82.79", "1e21", "0.653".
    let raw = ryu::Buffer::new().format_finite(f.abs()).to_string();
    // Decompose into digit string D and exponent E with value = D[0].D[1..] * 10^E.
    let (mantissa, exp_part) = match raw.split_once(['e', 'E']) {
        Some((m, e)) => (m.to_string(), e.parse::<i32>().unwrap_or(0)),
        None => (raw.clone(), 0),
    };
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let digits = digits.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let int_len = mantissa.split('.').next().map(|s| s.len()).unwrap_or(1) as i32;
    let e = compute_exp(&raw, exp_part, int_len);
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    if (-4..16).contains(&e) {
        // Fixed notation.
        if e >= 0 {
            let point = (e + 1) as usize;
            if digits.len() > point {
                s.push_str(&digits[..point]);
                s.push('.');
                s.push_str(&digits[point..]);
            } else {
                s.push_str(digits);
                for _ in 0..(point - digits.len()) {
                    s.push('0');
                }
                s.push_str(".0");
            }
        } else {
            s.push_str("0.");
            for _ in 0..(-e - 1) {
                s.push('0');
            }
            s.push_str(digits);
        }
    } else {
        // Scientific notation.
        s.push_str(&digits[..1]);
        if digits.len() > 1 {
            s.push('.');
            s.push_str(&digits[1..]);
        }
        s.push('e');
        if e < 0 {
            s.push('-');
        } else {
            s.push('+');
        }
        let ae = e.abs();
        if ae < 10 {
            s.push('0');
        }
        s.push_str(&ae.to_string());
    }
    s
}

fn compute_exp(raw: &str, exp_part: i32, int_len: i32) -> i32 {
    // E is the exponent of the first significant digit:
    // value = D[0].D[1..] * 10^E.
    if raw.contains(['e', 'E']) {
        // ryu scientific form normalizes to one digit before the point.
        return exp_part + int_len - 1;
    }
    let int_part = raw.split('.').next().unwrap_or("");
    if int_part != "0" {
        return int_len - 1;
    }
    // "0.000348" form: first significant digit sits below the point.
    let frac = raw.split('.').nth(1).unwrap_or("");
    let zeros = frac.chars().take_while(|c| *c == '0').count() as i32;
    -(zeros + 1)
}

/// Python `round(x, 4)`: round-half-even at the fourth decimal, returned
/// as the nearest f64 (what CPython produces and then `repr`s).
pub fn py_round4(x: f64) -> f64 {
    // Rust's precision formatting is correctly rounded (round-half-even
    // on the exact binary value), matching CPython's round().
    format!("{x:.4}").parse::<f64>().unwrap_or(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_repr_matches_python() {
        let cases: &[(f64, &str)] = &[
            (1.0, "1.0"),
            (0.0, "0.0"),
            (2.7451, "2.7451"),
            (0.000348, "0.000348"),
            (82.79, "82.79"),
            (0.653, "0.653"),
            (100.0, "100.0"),
            (0.6039, "0.6039"),
            (0.413, "0.413"),
            (3.87, "3.87"),
            (20.82, "20.82"),
            (1e16, "1e+16"),
            (1e-5, "1e-05"),
            (0.0001, "0.0001"),
            (1234.5678, "1234.5678"),
            (-0.5, "-0.5"),
            (0.1, "0.1"),
            (72.79, "72.79"),
        ];
        for (v, want) in cases {
            assert_eq!(&py_float_repr(*v), want, "repr of {v}");
        }
    }

    #[test]
    fn round4_matches_python() {
        // Vectors computed with CPython round(x, 4).
        assert_eq!(py_round4(0.603_949_21), 0.6039);
        assert_eq!(py_round4(0.12505), 0.125);
        assert_eq!(py_round4(1.00005), 1.0001);
        assert_eq!(py_round4(0.49995), 0.5);
        assert_eq!(py_round4(0.41304), 0.413);
    }
}
