//! Python-`json` compatible serialization for the crate's tools.
//!
//! The posed-envelope3 artefact manifests were historically written
//! by Python tools using `json.dump(..., indent=1, sort_keys=True)`.
//! The Rust ports of those tools must emit byte-identical files, so
//! this module reproduces that exact layout: one-space indent,
//! sorted keys, `": "` key separator, empty containers inline, and
//! CPython `repr` float formatting (shortest round-trip digits,
//! scientific notation below 1e-4 and at or above 1e16, exponents
//! signed and zero-padded to two digits).

use serde_json::Value;

/// Format an `f64` exactly as CPython's `repr` / `json` encoder does.
pub fn py_float(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0" } else { "0.0" }.to_string();
    }
    // Shortest round-trip digits from the scientific formatter:
    // "d[.ddd]e<exp>" with value = d.ddd * 10^exp.
    let sci = format!("{:e}", v);
    let (mant, exp_s) = sci.split_once('e').expect("scientific form has e");
    let exp: i32 = exp_s.parse().expect("scientific exponent parses");
    let (sign, mant) = match mant.strip_prefix('-') {
        Some(m) => ("-", m),
        None => ("", mant),
    };
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    assert!(!digits.is_empty());
    let mut out = String::from(sign);
    if (-4..16).contains(&exp) {
        let ndig = digits.len() as i32;
        if exp >= ndig - 1 {
            out.push_str(&digits);
            for _ in 0..(exp - (ndig - 1)) {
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
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let ae = exp.unsigned_abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
    }
    out
}

fn escape_into(s: &str, out: &mut String) {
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
            c if (c as u32) < 0x20 || (0x7f..0x10000).contains(&(c as u32)) => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if (c as u32) >= 0x10000 => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(v: &Value, level: usize, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else {
                out.push_str(&py_float(n.as_f64().expect("number is f64")));
            }
        }
        Value::String(s) => escape_into(s, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&" ".repeat(level + 1));
                write_value(item, level + 1, out);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(level));
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            // serde_json's default Map is a BTreeMap: keys iterate in
            // sorted order, matching Python's sort_keys=True.
            let total = map.len();
            for (i, (key, val)) in map.iter().enumerate() {
                out.push_str(&" ".repeat(level + 1));
                escape_into(key, out);
                out.push_str(": ");
                write_value(val, level + 1, out);
                if i + 1 < total {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(level));
            out.push('}');
        }
    }
}

/// Serialize like Python `json.dump(value, indent=1, sort_keys=True)`
/// (no trailing newline; callers add one where the Python tool did).
pub fn dump_pyjson(v: &Value) -> String {
    let mut out = String::new();
    write_value(v, 0, &mut out);
    out
}
