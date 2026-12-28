//! A serializer byte-compatible with CPython `json.dumps` for
//! the value shapes the fixture generators produce.
//!
//! Three modes, matching the Python call sites:
//! - `dumps_default`: `json.dumps(v)` — separators `(", ", ": ")`.
//! - `dumps_compact`: `json.dumps(v, separators=(",", ":"))`.
//! - `dumps_indent1`: `json.dumps(v, indent=1)`.
//!
//! All modes use `ensure_ascii` (the Python default): characters
//! outside 0x20..=0x7e are escaped, with the short escapes for
//! `\b \f \n \r \t` and `\uXXXX` (surrogate pairs above the BMP)
//! for the rest. Object key order is the map's insertion order
//! (`serde_json` with `preserve_order`), as with Python dicts.
//! Numbers: integers print as integers; floats print with
//! CPython's `repr` rules (shortest round-trip digits, fixed
//! notation for decimal-point positions -3..=16, scientific
//! outside, exponent always signed and at least two digits).

use serde_json::Value;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Default,
    Compact,
    Indent1,
}

pub fn dumps_default(v: &Value) -> String {
    let mut s = String::new();
    write_value(&mut s, v, Mode::Default, 0);
    s
}

pub fn dumps_compact(v: &Value) -> String {
    let mut s = String::new();
    write_value(&mut s, v, Mode::Compact, 0);
    s
}

pub fn dumps_indent1(v: &Value) -> String {
    let mut s = String::new();
    write_value(&mut s, v, Mode::Indent1, 0);
    s
}

fn write_value(out: &mut String, v: &Value, mode: Mode, depth: usize) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => out.push_str(&py_number(n)),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                    if mode == Mode::Default {
                        out.push(' ');
                    }
                }
                if mode == Mode::Indent1 {
                    out.push('\n');
                    out.push_str(&" ".repeat(depth + 1));
                }
                write_value(out, item, mode, depth + 1);
            }
            if mode == Mode::Indent1 {
                out.push('\n');
                out.push_str(&" ".repeat(depth));
            }
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (key, val)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                    if mode == Mode::Default {
                        out.push(' ');
                    }
                }
                if mode == Mode::Indent1 {
                    out.push('\n');
                    out.push_str(&" ".repeat(depth + 1));
                }
                write_string(out, key);
                out.push(':');
                if mode != Mode::Compact {
                    out.push(' ');
                }
                write_value(out, val, mode, depth + 1);
            }
            if mode == Mode::Indent1 {
                out.push('\n');
                out.push_str(&" ".repeat(depth));
            }
            out.push('}');
        }
    }
}

fn write_string(out: &mut String, s: &str) {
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
            c if (' '..='~').contains(&c) => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

fn py_number(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    py_float(n.as_f64().expect("number"))
}

/// CPython `repr` for a finite f64 (JSON-relevant range).
pub fn py_float(f: f64) -> String {
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    if !f.is_finite() {
        // Python json emits these bare; they never occur in the fixtures.
        return if f.is_nan() {
            "NaN".into()
        } else if f > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    let neg = f < 0.0;
    // Shortest round-trip digits from ryu (via serde_json's
    // Number formatting), which agrees with CPython's repr on
    // the closest-candidate tie-breaks where Rust's `{:e}`
    // formatting does not. ryu emits either fixed ("123.45",
    // "0.001") or scientific ("1e16", "1.5e-5") form; both are
    // normalized here to a digit string + decpt (the position
    // of the decimal point: value = 0.digits * 10^decpt).
    let ryu = serde_json::Number::from_f64(f.abs())
        .expect("finite")
        .to_string();
    let (digits, decpt) = digits_and_decpt(&ryu);
    let digits = digits.as_str();
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    if !(-3..=16).contains(&decpt) {
        // Scientific: d[.ddd]e±XX, exponent at least two digits.
        s.push_str(&digits[0..1]);
        if digits.len() > 1 {
            s.push('.');
            s.push_str(&digits[1..]);
        }
        let e = decpt - 1;
        s.push('e');
        s.push(if e < 0 { '-' } else { '+' });
        s.push_str(&format!("{:02}", e.abs()));
        return s;
    }
    if decpt <= 0 {
        s.push_str("0.");
        for _ in 0..(-decpt) {
            s.push('0');
        }
        s.push_str(digits);
    } else if (decpt as usize) >= digits.len() {
        s.push_str(digits);
        for _ in 0..(decpt as usize - digits.len()) {
            s.push('0');
        }
        s.push_str(".0");
    } else {
        s.push_str(&digits[..decpt as usize]);
        s.push('.');
        s.push_str(&digits[decpt as usize..]);
    }
    s
}

/// Normalize a ryu-formatted positive float string to
/// (digits, decpt): value = 0.digits * 10^decpt, with digits
/// carrying no leading or trailing zeros.
fn digits_and_decpt(s: &str) -> (String, i32) {
    if let Some((mant, exp_s)) = s.split_once('e') {
        let exp: i32 = exp_s.parse().expect("exponent");
        let digits: String = mant.chars().filter(|c| *c != '.').collect();
        let digits = digits.trim_end_matches('0');
        // The mantissa is d.ddd, so decpt = exp + 1; leading-zero
        // trimming cannot occur (ryu mantissas start non-zero).
        return (
            if digits.is_empty() {
                "0".to_string()
            } else {
                digits.to_string()
            },
            exp + 1,
        );
    }
    let (int_part, frac_part) = match s.split_once('.') {
        Some((i, f)) => (i, f),
        None => (s, ""),
    };
    if int_part != "0" {
        let all = format!("{int_part}{frac_part}");
        let digits = all.trim_end_matches('0');
        return (digits.to_string(), int_part.len() as i32);
    }
    // 0.000ddd form: decpt goes negative by the leading zeros.
    let zeros = frac_part.chars().take_while(|c| *c == '0').count();
    let digits = frac_part[zeros..].trim_end_matches('0');
    (digits.to_string(), -(zeros as i32))
}

#[cfg(test)]
mod tests {
    use super::py_float;

    #[test]
    fn float_repr_matches_cpython() {
        // Cases drawn from CPython repr behaviour.
        let cases: &[(f64, &str)] = &[
            (0.0, "0.0"),
            (1.0, "1.0"),
            (0.5, "0.5"),
            (35.0, "35.0"),
            (0.15, "0.15"),
            (9.8, "9.8"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (123.456, "123.456"),
            (-0.5421999999999998, "-0.5421999999999998"),
            (0.5578000000000003, "0.5578000000000003"),
            (2.1422, "2.1422"),
            (4294967295.0, "4294967295.0"),
            (0.30000000000000004, "0.30000000000000004"),
        ];
        for (f, want) in cases {
            assert_eq!(&py_float(*f), want, "py_float({f})");
        }
    }
}
