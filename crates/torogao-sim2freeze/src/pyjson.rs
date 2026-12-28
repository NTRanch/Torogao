//! Python-compatible JSON writing: float repr and string escaping
//! matching CPython's `json` module, so Rust output is byte-identical
//! to the Python originals this crate replaces.
//!
//! Two float flavours are needed:
//! - `repr_py`: CPython `repr(float)` — exponent form carries a sign
//!   and a zero-padded two-digit exponent (`1e+16`, `1.5e-07`).
//! - canonical: the rig-engine `canonical_bytes` rule — integral
//!   floats below 1e16 in decimal form, otherwise repr with the
//!   exponent normalised (`1e16`, `1.5e-7`).

/// Shortest-round-trip digits + decimal exponent of `f` (f > 0, finite),
/// via Rust's `{:e}` formatting, which is also shortest-round-trip.
fn digits_exp(f: f64) -> (String, i32) {
    let s = format!("{:e}", f);
    let (mant, exp) = s.split_once('e').expect("lower-exp has e");
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    (digits, exp.parse().expect("exp parses"))
}

fn decimal_form(digits: &str, exp: i32) -> String {
    let n = digits.len() as i32;
    if exp >= n - 1 {
        // integral: digits, zero padding, ".0"
        let mut out = String::from(digits);
        for _ in 0..(exp - (n - 1)) {
            out.push('0');
        }
        out.push_str(".0");
        out
    } else if exp >= 0 {
        let split = (exp + 1) as usize;
        format!("{}.{}", &digits[..split], &digits[split..])
    } else {
        let mut out = String::from("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(digits);
        out
    }
}

fn sci_form(digits: &str, exp: i32, py_style: bool) -> String {
    let mut out = String::new();
    out.push_str(&digits[..1]);
    if digits.len() > 1 {
        out.push('.');
        out.push_str(&digits[1..]);
    }
    if py_style {
        // CPython repr: sign always, exponent zero-padded to 2 digits.
        out.push_str(&format!("e{exp:+03}"));
    } else {
        out.push_str(&format!("e{exp}"));
    }
    out
}

fn float_form(f: f64, py_style: bool) -> String {
    if f.is_nan() || f.is_infinite() {
        return "null".into();
    }
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let (digits, exp) = digits_exp(f.abs());
    let body = if (-4..16).contains(&exp) {
        decimal_form(&digits, exp)
    } else {
        sci_form(&digits, exp, py_style)
    };
    if f < 0.0 { format!("-{body}") } else { body }
}

/// CPython `repr` for a float, as used by `json.dump`.
pub fn repr_py(f: f64) -> String {
    float_form(f, true)
}

/// The rig-engine canonical float rule (see module docs).
pub fn canonical_float(f: f64) -> String {
    if f.is_nan() || f.is_infinite() {
        return "null".into();
    }
    if f == f.trunc() && f.abs() < 1e16 {
        // decimal form; float_form's decimal branch covers |exp| < 16
        // and integral values below 1e16 always land there (or are 0).
        return float_form(f, false);
    }
    float_form(f, false)
}

fn escape_into(out: &mut String, s: &str, ascii_only: bool) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ascii_only && (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

use serde_json::Value;

fn number_form(n: &serde_json::Number, canonical: bool) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().expect("number is i64, u64 or f64");
    if canonical {
        canonical_float(f)
    } else {
        repr_py(f)
    }
}

/// serde_json-compatible canonical bytes, as the Python
/// `canonical_bytes` defined them: sorted keys, compact separators,
/// canonical floats, non-ASCII kept raw (ensure_ascii=False).
pub fn canonical_bytes(v: &Value) -> Vec<u8> {
    let mut out = String::new();
    write_canonical(&mut out, v);
    out.into_bytes()
}

fn write_canonical(out: &mut String, v: &Value) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => out.push_str(&number_form(n, true)),
        Value::String(s) => escape_into(out, s, false),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                escape_into(out, k, false);
                out.push(':');
                write_canonical(out, &map[*k]);
            }
            out.push('}');
        }
    }
}

/// CPython `json.dumps` with default settings: insertion-order keys,
/// `, ` / `: ` separators, ensure_ascii=True, repr floats.
pub fn dumps(v: &Value) -> String {
    let mut out = String::new();
    write_dumps(&mut out, v, None, 0);
    out
}

/// CPython `json.dumps` with `sort_keys=True` (the sim2freeze
/// converter's file format).
pub fn dumps_sorted(v: &Value) -> String {
    let mut out = String::new();
    write_sorted(&mut out, v);
    out
}

/// CPython `json.dumps(..., indent=1)`: insertion-order keys, one
/// extra space of indent per level.
pub fn dumps_indent1(v: &Value) -> String {
    let mut out = String::new();
    write_dumps(&mut out, v, Some(1), 0);
    out
}

fn write_sorted(out: &mut String, v: &Value) {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                escape_into(out, k, true);
                out.push_str(": ");
                write_sorted(out, &map[*k]);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_sorted(out, item);
            }
            out.push(']');
        }
        Value::String(s) => escape_into(out, s, true),
        Value::Number(n) => out.push_str(&number_form(n, false)),
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
    }
}

fn write_dumps(out: &mut String, v: &Value, indent: Option<usize>, level: usize) {
    match v {
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, val)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(ind) = indent {
                    out.push('\n');
                    out.push_str(&" ".repeat(ind * (level + 1)));
                } else if i > 0 {
                    out.push(' ');
                }
                escape_into(out, k, true);
                out.push_str(": ");
                write_dumps(out, val, indent, level + 1);
            }
            if let Some(ind) = indent {
                out.push('\n');
                out.push_str(&" ".repeat(ind * level));
            }
            out.push('}');
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(ind) = indent {
                    out.push('\n');
                    out.push_str(&" ".repeat(ind * (level + 1)));
                } else if i > 0 {
                    out.push(' ');
                }
                write_dumps(out, item, indent, level + 1);
            }
            if let Some(ind) = indent {
                out.push('\n');
                out.push_str(&" ".repeat(ind * level));
            }
            out.push(']');
        }
        Value::String(s) => escape_into(out, s, true),
        Value::Number(n) => out.push_str(&number_form(n, false)),
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
    }
}
