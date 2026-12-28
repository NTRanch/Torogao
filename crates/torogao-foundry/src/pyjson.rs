//! Python-`json` semantics over `serde_json::Value`, so the Rust
//! ports emit byte-identical output to the Python originals:
//! `json.dump(..., indent=1, sort_keys=True)` with `ensure_ascii`,
//! CPython float `repr`, and Python int/float arithmetic typing
//! (int op int stays int; any float operand makes a float).

use serde_json::{Map, Number, Value};

/// CPython `repr(float)`: shortest round-trip digits (Rust's float
/// formatting produces the same shortest digits), rendered decimal
/// unless the decimal point position is <= -4 or > 16, where
/// CPython switches to scientific with a signed 2+ digit exponent.
pub fn fmt_f64(x: f64) -> String {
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
    let neg = x < 0.0;
    let s = format!("{:e}", x.abs()); // "d[.ddd]e<exp>"
    let (mant, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let decpt = exp + 1; // value = 0.digits * 10^decpt in CPython terms
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if decpt <= -4 || decpt > 16 {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        let e = decpt - 1;
        out.push(if e < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", e.abs()));
    } else if decpt >= digits.len() as i32 {
        out.push_str(&digits);
        for _ in 0..(decpt - digits.len() as i32) {
            out.push('0');
        }
        out.push_str(".0");
    } else if decpt > 0 {
        out.push_str(&digits[..decpt as usize]);
        out.push('.');
        out.push_str(&digits[decpt as usize..]);
    } else {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    }
    out
}

fn escape_into(s: &str, out: &mut String) {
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
            c if (c as u32) < 0x7f => out.push(c),
            c => {
                let n = c as u32;
                if n <= 0xffff {
                    out.push_str(&format!("\\u{:04x}", n));
                } else {
                    let v = n - 0x10000;
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        0xd800 + (v >> 10),
                        0xdc00 + (v & 0x3ff)
                    ));
                }
            }
        }
    }
    out.push('"');
}

fn dump_into(v: &Value, level: usize, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if n.is_f64() {
                    // json.dump writes Infinity/NaN bare
                    if f.is_nan() {
                        out.push_str("NaN");
                    } else if f.is_infinite() {
                        out.push_str(if f > 0.0 { "Infinity" } else { "-Infinity" });
                    } else {
                        out.push_str(&fmt_f64(f));
                    }
                    return;
                }
            }
            out.push_str(&n.to_string());
        }
        Value::String(s) => escape_into(s, out),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            let ind = " ".repeat(level + 1);
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&ind);
                dump_into(item, level + 1, out);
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
            // sort_keys=True: sort explicitly (the map's own order
            // depends on the preserve_order feature unification).
            let mut items: Vec<(&String, &Value)> = m.iter().collect();
            items.sort_by(|a, b| a.0.cmp(b.0));
            out.push_str("{\n");
            let ind = " ".repeat(level + 1);
            for (i, (k, item)) in items.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&ind);
                escape_into(k, out);
                out.push_str(": ");
                dump_into(item, level + 1, out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(level));
            out.push('}');
        }
    }
}

/// `json.dumps(v, indent=1, sort_keys=True)` (no trailing newline).
pub fn dumps(v: &Value) -> String {
    let mut s = String::new();
    dump_into(v, 0, &mut s);
    s
}

/// Python `repr` of a string (single quotes; our strings are
/// printable, so only quote/backslash escapes arise in practice).
pub fn repr_str(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Python `str(value)` for the value shapes the gates format into
/// detail strings (lists of numbers/strings, flat dicts, scalars).
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(n) => {
            if n.is_f64() {
                fmt_f64(n.as_f64().unwrap())
            } else {
                n.to_string()
            }
        }
        Value::String(s) => s.clone(),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, val)| format!("{}: {}", repr_str(k), py_repr(val)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Python `repr(value)` (used inside container `str`).
pub fn py_repr(v: &Value) -> String {
    match v {
        Value::String(s) => repr_str(s),
        _ => py_str(v),
    }
}

/// Python `round(x, 5)`: correct decimal rounding, half-even, of
/// the exact binary value (Rust's precision formatting rounds the
/// same way), parsed back to the nearest float.
pub fn round5(x: f64) -> f64 {
    format!("{:.5}", x).parse().unwrap()
}

// Python `round(x)` to an integer value is not needed; `round(x, n)`
// for the gate's 5-place use is `round5`.
pub fn fnum(x: f64) -> Value {
    Value::Number(Number::from_f64(x).expect("finite float"))
}

pub fn as_f64(v: &Value) -> f64 {
    v.as_f64().expect("number")
}

fn is_int(n: &Number) -> bool {
    n.is_i64() || n.is_u64()
}

/// Python `a * b` over JSON numbers (int*int -> int, else float).
pub fn mul(a: &Value, b: &Value) -> Value {
    let (na, nb) = (a.as_number().unwrap(), b.as_number().unwrap());
    if is_int(na) && is_int(nb) {
        if let (Some(x), Some(y)) = (na.as_i64(), nb.as_i64()) {
            if let Some(p) = x.checked_mul(y) {
                return Value::Number(p.into());
            }
        }
    }
    fnum(na.as_f64().unwrap() * nb.as_f64().unwrap())
}

/// Python `a + b` over JSON numbers.
pub fn add(a: &Value, b: &Value) -> Value {
    let (na, nb) = (a.as_number().unwrap(), b.as_number().unwrap());
    if is_int(na) && is_int(nb) {
        if let (Some(x), Some(y)) = (na.as_i64(), nb.as_i64()) {
            if let Some(p) = x.checked_add(y) {
                return Value::Number(p.into());
            }
        }
    }
    fnum(na.as_f64().unwrap() + nb.as_f64().unwrap())
}

pub fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

pub fn arr(items: Vec<Value>) -> Value {
    Value::Array(items)
}

pub fn strv(s: &str) -> Value {
    Value::String(s.to_string())
}

/// f64 array -> JSON array of floats.
pub fn farr(xs: &[f64]) -> Value {
    Value::Array(xs.iter().map(|x| fnum(*x)).collect())
}

/// Extract a Vec<f64> from a JSON array of numbers.
pub fn vec_f64(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

/// Extract rows (array of arrays of numbers) as Vec<Vec<f64>>.
pub fn rows_f64(v: &Value) -> Vec<Vec<f64>> {
    v.as_array().unwrap().iter().map(vec_f64).collect()
}
