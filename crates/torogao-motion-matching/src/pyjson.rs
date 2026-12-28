//! Minimal ordered JSON value + a writer that reproduces CPython's
//! `json.dump` byte format (indent=1 pretty form, the default
//! separators for the compact form, `repr` float formatting, and
//! Python's `round` semantics). The Python tools' outputs are the
//! ground truth of record, so the port's serialisation must match
//! them byte for byte; serde_json's own writer does not (key order
//! and float formatting differ).

/// Ordered JSON value. Object entries keep insertion order, like a
/// Python dict.
#[derive(Debug, Clone, PartialEq)]
pub enum JVal {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(Vec<(String, JVal)>),
}

impl JVal {
    pub fn obj(entries: Vec<(&str, JVal)>) -> JVal {
        JVal::Obj(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<&JVal> {
        match self {
            JVal::Obj(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            JVal::Float(v) => Some(*v),
            JVal::Int(v) => Some(*v as f64),
            _ => None,
        }
    }
}

/// Convert a parsed serde_json document into a JVal (used for the
/// mocap emit document, whose keys are then sorted at dump time by
/// the caller, mirroring `json.dump(..., sort_keys=True)`).
pub fn from_serde(v: &serde_json::Value) -> JVal {
    match v {
        serde_json::Value::Null => JVal::Null,
        serde_json::Value::Bool(b) => JVal::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                JVal::Int(i)
            } else if let Some(u) = n.as_u64() {
                JVal::Int(u as i64)
            } else {
                JVal::Float(n.as_f64().unwrap_or(0.0))
            }
        }
        serde_json::Value::String(s) => JVal::Str(s.clone()),
        serde_json::Value::Array(a) => JVal::Arr(a.iter().map(from_serde).collect()),
        serde_json::Value::Object(m) => {
            JVal::Obj(m.iter().map(|(k, v)| (k.clone(), from_serde(v))).collect())
        }
    }
}

/// Convert a JVal back to a serde_json value (test/diagnostic
/// use: numeric deep-compare against parsed documents).
pub fn to_serde(v: &JVal) -> serde_json::Value {
    match v {
        JVal::Null => serde_json::Value::Null,
        JVal::Bool(b) => serde_json::Value::Bool(*b),
        JVal::Int(i) => serde_json::Value::Number((*i).into()),
        JVal::Float(f) => serde_json::Number::from_f64(*f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        JVal::Str(s) => serde_json::Value::String(s.clone()),
        JVal::Arr(a) => serde_json::Value::Array(a.iter().map(to_serde).collect()),
        JVal::Obj(entries) => {
            let mut map = serde_json::Map::new();
            for (k, val) in entries {
                map.insert(k.clone(), to_serde(val));
            }
            serde_json::Value::Object(map)
        }
    }
}

/// CPython `repr` of a float: shortest round-trip digits (via the
/// `{:e}` form, which is also shortest), reformatted with CPython's
/// fixed/scientific switch (scientific when the decimal point
/// position is <= -4 or > 16) and two-digit exponents.
pub fn py_float_repr(x: f64) -> String {
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    if !x.is_finite() {
        // Never produced by the tools' data; keep a defined output.
        return if x.is_nan() {
            "NaN".to_string()
        } else if x > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    let neg = x < 0.0;
    let sci = format!("{:e}", x.abs());
    let (mant, exp) = match sci.split_once('e') {
        Some((m, e)) => (m.to_string(), e.parse::<i32>().unwrap_or(0)),
        None => (sci.clone(), 0),
    };
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let decpt = exp + 1; // value = 0.digits * 10^decpt
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if decpt <= -4 || decpt > 16 {
        // Scientific: d[.ddd]e±XX
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let e = decpt - 1;
        out.push('e');
        out.push(if e < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", e.abs()));
        return out;
    }
    if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    } else if (decpt as usize) >= digits.len() {
        out.push_str(&digits);
        for _ in 0..(decpt as usize - digits.len()) {
            out.push('0');
        }
        out.push_str(".0");
    } else {
        let dp = decpt as usize;
        out.push_str(&digits[..dp]);
        out.push('.');
        out.push_str(&digits[dp..]);
    }
    out
}

/// Python `round(x, ndigits)`: correct decimal rounding of the exact
/// binary value, ties to even. Rust's fixed-precision formatting is
/// also correctly rounded on the exact value, so format + reparse
/// reproduces it.
pub fn py_round(x: f64, ndigits: usize) -> f64 {
    let s = format!("{:.*}", ndigits, x);
    s.parse::<f64>().unwrap_or(x)
}

/// numpy percentile, linear interpolation (the default method).
pub fn percentile(values: &[f64], p: f64) -> f64 {
    assert!(!values.is_empty(), "percentile of empty input");
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    if n == 1 {
        return sorted[0];
    }
    let rank = (p / 100.0) * (n - 1) as f64;
    let lo = rank.floor() as usize;
    let frac = rank - lo as f64;
    if lo + 1 < n {
        sorted[lo] * (1.0 - frac) + sorted[lo + 1] * frac
    } else {
        sorted[lo]
    }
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
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) > 0x7e => {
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

fn sorted(entries: &[(String, JVal)]) -> Vec<&(String, JVal)> {
    let mut v: Vec<&(String, JVal)> = entries.iter().collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn write_val(v: &JVal, indent: Option<usize>, level: usize, sort_keys: bool, out: &mut String) {
    match v {
        JVal::Null => out.push_str("null"),
        JVal::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JVal::Int(i) => out.push_str(&i.to_string()),
        JVal::Float(f) => out.push_str(&py_float_repr(*f)),
        JVal::Str(s) => escape_into(s, out),
        JVal::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            match indent {
                None => {
                    out.push('[');
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        write_val(item, None, level, sort_keys, out);
                    }
                    out.push(']');
                }
                Some(step) => {
                    out.push_str("[\n");
                    let pad = " ".repeat(step * (level + 1));
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            out.push_str(",\n");
                        }
                        out.push_str(&pad);
                        write_val(item, indent, level + 1, sort_keys, out);
                    }
                    out.push('\n');
                    out.push_str(&" ".repeat(step * level));
                    out.push(']');
                }
            }
        }
        JVal::Obj(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            let ordered: Vec<&(String, JVal)> = if sort_keys {
                sorted(entries)
            } else {
                entries.iter().collect()
            };
            match indent {
                None => {
                    out.push('{');
                    for (i, (k, val)) in ordered.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        escape_into(k, out);
                        out.push_str(": ");
                        write_val(val, None, level, sort_keys, out);
                    }
                    out.push('}');
                }
                Some(step) => {
                    out.push_str("{\n");
                    let pad = " ".repeat(step * (level + 1));
                    for (i, (k, val)) in ordered.iter().enumerate() {
                        if i > 0 {
                            out.push_str(",\n");
                        }
                        out.push_str(&pad);
                        escape_into(k, out);
                        out.push_str(": ");
                        write_val(val, indent, level + 1, sort_keys, out);
                    }
                    out.push('\n');
                    out.push_str(&" ".repeat(step * level));
                    out.push('}');
                }
            }
        }
    }
}

/// `json.dump(v, indent=1)` form.
pub fn dump_indent1(v: &JVal) -> String {
    let mut s = String::new();
    write_val(v, Some(1), 0, false, &mut s);
    s
}

/// `json.dump(v)` compact form (default separators), optionally
/// with `sort_keys=True`.
pub fn dump_compact(v: &JVal, sort_keys: bool) -> String {
    let mut s = String::new();
    write_val(v, None, 0, sort_keys, &mut s);
    s
}
