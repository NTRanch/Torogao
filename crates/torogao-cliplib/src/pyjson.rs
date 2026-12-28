//! Python-`json`-compatible serialisation for `serde_json::Value`:
//! the Python originals define their output bytes through
//! `json.dump`/`json.dumps`, so the ports write through these
//! helpers instead of serde's own writers. Floats use Python
//! `repr` (shortest round-trip, `1.0` keeps its point, exponent
//! form outside `1e-4 <= |v| < 1e16`); strings use Python's
//! `ensure_ascii` escaping; object order is the value's insertion
//! order (the crate enables serde_json's `preserve_order`).

use serde_json::Value;

/// Python `repr` of an f64 (also `str(float)`).
pub fn repr_f64(v: f64) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    // Shortest round-trip digits via the std exponent form: "d.dddde<exp>".
    let sci = format!("{:e}", v);
    let (mant, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.' && *c != '-').collect();
    let neg = v < 0.0;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if (-4..16).contains(&exp) {
        // Fixed notation.
        let nd = digits.len() as i32;
        if exp >= nd - 1 {
            out.push_str(&digits);
            for _ in 0..(exp - (nd - 1)) {
                out.push('0');
            }
            out.push_str(".0");
        } else if exp >= 0 {
            let split = (exp + 1) as usize;
            out.push_str(&digits[..split]);
            out.push('.');
            out.push_str(&digits[split..]);
        } else {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(&digits);
        }
    } else {
        // Exponent notation: d[.ddd]e±XX (sign always, >= 2 digits).
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let ae = exp.abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
    }
    out
}

fn write_string_ascii(s: &str, out: &mut String) {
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
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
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

fn write_number(v: &serde_json::Number, out: &mut String) {
    if let Some(i) = v.as_i64() {
        out.push_str(&i.to_string());
    } else if let Some(u) = v.as_u64() {
        out.push_str(&u.to_string());
    } else {
        out.push_str(&repr_f64(v.as_f64().unwrap()));
    }
}

/// `json.dumps(value)` — compact separators `(",", ":")`, ensure_ascii.
pub fn dumps_compact(v: &Value) -> String {
    let mut out = String::new();
    write_compact(v, &mut out);
    out
}

fn write_compact(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_number(n, out),
        Value::String(s) => write_string_ascii(s, out),
        Value::Array(a) => {
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_compact(item, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            out.push('{');
            for (i, (k, item)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string_ascii(k, out);
                out.push(':');
                write_compact(item, out);
            }
            out.push('}');
        }
    }
}

/// `json.dumps(value, indent=N)` — Python's pretty form: item
/// separator `,` + newline, key separator `": "`, empty containers
/// stay `[]` / `{}`.
pub fn dumps_pretty(v: &Value, indent: usize) -> String {
    let mut out = String::new();
    write_pretty(v, indent, 0, &mut out);
    out
}

fn write_pretty(v: &Value, indent: usize, level: usize, out: &mut String) {
    match v {
        Value::Array(a) if !a.is_empty() => {
            out.push_str("[\n");
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&" ".repeat(indent * (level + 1)));
                write_pretty(item, indent, level + 1, out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(indent * level));
            out.push(']');
        }
        Value::Object(m) if !m.is_empty() => {
            out.push_str("{\n");
            for (i, (k, item)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&" ".repeat(indent * (level + 1)));
                write_string_ascii(k, out);
                out.push_str(": ");
                write_pretty(item, indent, level + 1, out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(indent * level));
            out.push('}');
        }
        _ => write_compact(v, out),
    }
}
