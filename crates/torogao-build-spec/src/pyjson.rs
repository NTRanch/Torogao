//! Python-`json`/`repr` compatibility layer.
//!
//! The Python originals bind hashes over a canonical JSON form and
//! print values with Python formatting; a byte-identical port must
//! reproduce those spellings exactly: sorted-key compact canonical
//! JSON, `json.dumps(indent=1)` pretty JSON, Python float `repr`
//! (shortest digits, scientific iff decimal exponent < -4 or >= 16),
//! `round(x, n)` (round-half-even on the exact binary value, which
//! Rust's fixed-precision formatting also performs), and Python
//! `repr` for strings / lists / dicts as they appear in messages.

use serde_json::Value;
use sha2::{Digest, Sha256};

pub fn sha256_hex(b: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(b);
    format!("{:x}", h.finalize())
}

/// Shortest decimal digits + decimal exponent for a finite, non-zero
/// f64, taken from Rust's shortest-round-trip exponential formatting.
fn digits_exp(x: f64) -> (String, i32) {
    let s = format!("{:e}", x.abs());
    let (mant, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    (digits, exp)
}

/// Python `repr(float)` (== `str(float)`), finite case.
pub fn py_float(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let sign = if x < 0.0 { "-" } else { "" };
    let (digits, e) = digits_exp(x);
    let d = digits.as_bytes();
    let mut out = String::from(sign);
    if !(-4..16).contains(&e) {
        out.push(d[0] as char);
        if d.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if e < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", e.abs()));
    } else if e >= 0 {
        let e = e as usize;
        if digits.len() > e + 1 {
            out.push_str(&digits[..=e]);
            out.push('.');
            out.push_str(&digits[e + 1..]);
        } else {
            out.push_str(&digits);
            for _ in 0..(e + 1 - digits.len()) {
                out.push('0');
            }
            out.push_str(".0");
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-e - 1) {
            out.push('0');
        }
        out.push_str(&digits);
    }
    out
}

/// Python `json` float spelling: repr, except Infinity/NaN names.
fn py_json_float(x: f64) -> String {
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if x > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        }
    } else {
        py_float(x)
    }
}

/// Python `round(x, n)` for the small n used by the tools.
pub fn py_round(x: f64, n: usize) -> f64 {
    format!("{:.*}", n, x).parse::<f64>().unwrap_or(x)
}

/// Python `round(x)` (no ndigits) -> int, half-even.
pub fn py_round_int(x: f64) -> i64 {
    format!("{:.0}", x).parse::<i64>().unwrap_or(0)
}

/// Python `format(x, '.<n>f')`.
pub fn py_fmt_f(x: f64, n: usize) -> String {
    format!("{:.*}", n, x)
}

/// Python `format(x, '.<n>e')`: exponent always signed, >= 2 digits.
pub fn py_fmt_e(x: f64, n: usize) -> String {
    let s = format!("{:.*e}", n, x);
    let (mant, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    format!(
        "{}e{}{:02}",
        mant,
        if exp < 0 { "-" } else { "+" },
        exp.abs()
    )
}

/// Python json string escaping with ensure_ascii=False.
pub fn py_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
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
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => if *b { "true" } else { "false" }.into(),
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if n.is_f64() {
                    py_json_float(f)
                } else {
                    n.to_string()
                }
            } else {
                n.to_string()
            }
        }
        Value::String(s) => py_json_string(s),
        _ => unreachable!(),
    }
}

/// Canonical JSON: sorted keys, compact separators, UTF-8 (canon()).
pub fn canon(v: &Value) -> Vec<u8> {
    let mut out = String::new();
    canon_into(v, &mut out);
    out.into_bytes()
}

fn canon_into(v: &Value, out: &mut String) {
    match v {
        Value::Array(a) => {
            out.push('[');
            for (i, e) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canon_into(e, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&py_json_string(k));
                out.push(':');
                canon_into(&m[*k], out);
            }
            out.push('}');
        }
        _ => out.push_str(&scalar(v)),
    }
}

/// `json.dumps(v, indent=1, ensure_ascii=False)` (insertion order).
pub fn pretty(v: &Value) -> String {
    let mut out = String::new();
    pretty_into(v, 0, &mut out);
    out
}

fn pretty_into(v: &Value, level: usize, out: &mut String) {
    match v {
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, e) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&" ".repeat(level + 1));
                pretty_into(e, level + 1, out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(level));
            out.push(']');
        }
        Value::Object(m) => {
            if m.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (i, (k, e)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&" ".repeat(level + 1));
                out.push_str(&py_json_string(k));
                out.push_str(": ");
                pretty_into(e, level + 1, out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(level));
            out.push('}');
        }
        _ => out.push_str(&scalar(v)),
    }
}

/// Python `repr(str)`.
pub fn py_str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        if c == quote || c == '\\' {
            out.push('\\');
            out.push(c);
        } else if c == '\n' {
            out.push_str("\\n");
        } else if c == '\r' {
            out.push_str("\\r");
        } else if c == '\t' {
            out.push_str("\\t");
        } else if c.is_control() {
            let n = c as u32;
            if n <= 0xff {
                out.push_str(&format!("\\x{:02x}", n));
            } else if n <= 0xffff {
                out.push_str(&format!("\\u{:04x}", n));
            } else {
                out.push_str(&format!("\\U{:08x}", n));
            }
        } else {
            out.push(c);
        }
    }
    out.push(quote);
    out
}

/// Python `repr(value)` for JSON-shaped values.
pub fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => {
            if n.is_f64() {
                py_float(n.as_f64().unwrap())
            } else {
                n.to_string()
            }
        }
        Value::String(s) => py_str_repr(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, e)| format!("{}: {}", py_str_repr(k), py_repr(e)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Python `str(value)` / f-string `{value}` interpolation.
pub fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(_) | Value::Object(_) => py_repr(v),
        _ => py_repr(v),
    }
}

/// Python `repr` of a tuple of strings, e.g. `('a',)` / `('a', 'b')`.
pub fn py_tuple_repr(items: &[&str]) -> String {
    let parts: Vec<String> = items.iter().map(|s| py_str_repr(s)).collect();
    if parts.len() == 1 {
        format!("({},)", parts[0])
    } else {
        format!("({})", parts.join(", "))
    }
}

/// Python truthiness for JSON-shaped values.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(m)) => !m.is_empty(),
    }
}

/// Python `float(v)` over JSON values (numbers and numeric strings).
pub fn as_f64(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::String(s) => s.trim().parse::<f64>().unwrap_or(f64::NAN),
        _ => 0.0,
    }
}

/// Python `int(v)`: truncation toward zero for floats.
pub fn py_int(v: &Value) -> i64 {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                u as i64
            } else {
                n.as_f64().unwrap_or(0.0) as i64
            }
        }
        Value::Bool(b) => *b as i64,
        Value::String(s) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// Python `isinstance(v, int)` (bool is an int subclass in Python).
pub fn is_py_int(v: &Value) -> bool {
    v.is_i64() || v.is_u64() || v.is_boolean()
}

/// Python `==` over JSON values: numeric-aware (1 == 1.0 == True).
pub fn py_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_))
        | (Value::Number(_), Value::Bool(_))
        | (Value::Bool(_), Value::Number(_))
        | (Value::Bool(_), Value::Bool(_)) => as_f64(a) == as_f64(b),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, p)| y.get(k).map(|q| py_eq(p, q)).unwrap_or(false))
        }
        _ => a == b,
    }
}

pub fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object().and_then(|m| m.get(key))
}

pub fn fnum(x: f64) -> Value {
    serde_json::Number::from_f64(x)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

pub fn inum(x: i64) -> Value {
    Value::Number(x.into())
}

/// Build an object from (key, value) pairs in insertion order.
pub fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = serde_json::Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

pub fn s(x: &str) -> Value {
    Value::String(x.to_string())
}

pub fn arr(items: Vec<Value>) -> Value {
    Value::Array(items)
}
