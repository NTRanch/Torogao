//! A Python-value model with Python surface semantics: repr, str,
//! truthiness, equality, and the `json.dumps(..., indent=1)` writer the
//! harnesses' outputs are byte-compared against.

use std::collections::HashSet;

#[derive(Clone, Debug)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    Set(Vec<Value>),
    Dict(Vec<(Value, Value)>),
    Builtin(&'static str),
    Module(&'static str),
}

pub type PResult<T> = Result<T, String>;

impl Value {
    pub fn truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::Bytes(b) => !b.is_empty(),
            Value::List(v) | Value::Tuple(v) | Value::Set(v) => !v.is_empty(),
            Value::Dict(d) => !d.is_empty(),
            Value::Builtin(_) | Value::Module(_) => true,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Bool(b) => Some(if *b { 1 } else { 0 }),
            Value::Float(f) if f.fract() == 0.0 && *f >= i64::MIN as f64 && *f <= i64::MAX as f64 => {
                Some(*f as i64)
            }
            _ => None,
        }
    }

    pub fn dict_get(&self, key: &Value) -> Option<&Value> {
        match self {
            Value::Dict(d) => d.iter().find(|(k, _)| py_eq(k, key)).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn dict_get_str(&self, key: &str) -> Option<&Value> {
        self.dict_get(&Value::Str(key.to_string()))
    }

    pub fn dict_insert(&mut self, key: Value, val: Value) {
        if let Value::Dict(d) = self {
            if let Some(slot) = d.iter_mut().find(|(k, _)| py_eq(k, &key)) {
                slot.1 = val;
            } else {
                d.push((key, val));
            }
        }
    }

    pub fn dict_update(&mut self, other: &Value) {
        if let (Value::Dict(_), Value::Dict(src)) = (&*self, other) {
            for (k, v) in src.clone() {
                self.dict_insert(k, v);
            }
        }
    }

    /// Iterate like Python: dict -> keys, str -> 1-char strings, else items.
    pub fn iter_values(&self) -> PResult<Vec<Value>> {
        match self {
            Value::List(v) | Value::Tuple(v) | Value::Set(v) => Ok(v.clone()),
            Value::Dict(d) => Ok(d.iter().map(|(k, _)| k.clone()).collect()),
            Value::Str(s) => Ok(s.chars().map(|c| Value::Str(c.to_string())).collect()),
            _ => Err(format!("value {} is not iterable", self.py_type())),
        }
    }

    pub fn contains(&self, item: &Value) -> PResult<bool> {
        match self {
            Value::Dict(_) => Ok(self.dict_get(item).is_some()),
            Value::List(v) | Value::Tuple(v) | Value::Set(v) => {
                Ok(v.iter().any(|x| py_eq(x, item)))
            }
            Value::Str(s) => match item {
                Value::Str(sub) => Ok(s.contains(sub.as_str())),
                _ => Err("substring test needs a string".to_string()),
            },
            _ => Err(format!("argument of type {} is not iterable", self.py_type())),
        }
    }

    pub fn py_type(&self) -> &'static str {
        match self {
            Value::None => "NoneType",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::Bytes(_) => "bytes",
            Value::List(_) => "list",
            Value::Tuple(_) => "tuple",
            Value::Set(_) => "set",
            Value::Dict(_) => "dict",
            Value::Builtin(_) => "builtin_function_or_method",
            Value::Module(_) => "module",
        }
    }
}

/// Python `==` (see py_eq) backs the standard operators so harness
/// code compares values the way the Python originals did.
impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        py_eq(self, other)
    }
}

/// Python `==` for the value kinds the data layer carries.
pub fn py_eq(a: &Value, b: &Value) -> bool {
    use Value::*;
    match (a, b) {
        (None, None) => true,
        (Bool(x), Bool(y)) => x == y,
        (Int(x), Int(y)) => x == y,
        (Float(x), Float(y)) => x == y,
        (Int(x), Float(y)) | (Float(y), Int(x)) => (*x as f64) == *y,
        (Bool(x), Int(y)) => (*x as i64) == *y,
        (Int(x), Bool(y)) => *x == (*y as i64),
        (Bool(x), Float(y)) => (*x as i64 as f64) == *y,
        (Float(x), Bool(y)) => *x == (*y as i64 as f64),
        (Str(x), Str(y)) => x == y,
        (Bytes(x), Bytes(y)) => x == y,
        (List(x), List(y)) | (Tuple(x), Tuple(y)) | (List(x), Tuple(y)) | (Tuple(x), List(y)) => {
            // Python: list == tuple is False; but the evaluators never
            // compare across the two, and the manifest compares only
            // same-shaped values. Keep Python's rule:
            matches!((a, b), (List(_), List(_)) | (Tuple(_), Tuple(_)))
                && x.len() == y.len()
                && x.iter().zip(y.iter()).all(|(u, v)| py_eq(u, v))
        }
        (Set(x), Set(y)) => {
            x.len() == y.len() && x.iter().all(|u| y.iter().any(|v| py_eq(u, v)))
        }
        (Dict(x), Dict(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, v)| match b.dict_get(k) {
                    Some(w) => py_eq(v, w),
                    Option::None => false,
                })
        }
        _ => false,
    }
}

/// Python ordering for numbers and strings and same-shaped sequences.
pub fn py_cmp(a: &Value, b: &Value) -> PResult<std::cmp::Ordering> {
    use std::cmp::Ordering;
    use Value::*;
    let num = |v: &Value| v.as_f64();
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return x.partial_cmp(&y).ok_or_else(|| "NaN ordering".to_string());
    }
    match (a, b) {
        (Str(x), Str(y)) => Ok(x.cmp(y)),
        (List(x), List(y)) | (Tuple(x), Tuple(y)) => {
            for (u, v) in x.iter().zip(y.iter()) {
                let c = py_cmp(u, v)?;
                if c != Ordering::Equal {
                    return Ok(c);
                }
            }
            Ok(x.len().cmp(&y.len()))
        }
        _ => Err(format!(
            "unorderable types: {} < {}",
            a.py_type(),
            b.py_type()
        )),
    }
}

/// CPython float repr: shortest round-trip digits, Python's
/// fixed-vs-scientific choice (fixed for -4 <= exp10 < 16).
pub fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf".to_string() } else { "inf".to_string() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let neg = x < 0.0;
    // Rust's LowerExp gives the shortest round-trip mantissa: "d.ddddde<exp>".
    let sci = format!("{:e}", x.abs());
    let (mant, exp_s) = sci.split_once('e').unwrap();
    let exp: i32 = exp_s.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if (-4..16).contains(&exp) {
        // fixed notation: value = digits[0].digits[1..] * 10^exp
        let nd = digits.len() as i32;
        if exp >= nd - 1 {
            out.push_str(digits);
            for _ in 0..(exp - (nd - 1)) {
                out.push('0');
            }
            out.push_str(".0");
        } else if exp >= 0 {
            let cut = (exp + 1) as usize;
            out.push_str(&digits[..cut]);
            out.push('.');
            out.push_str(&digits[cut..]);
        } else {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(digits);
        }
    } else {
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

/// Python `format(x, ".Ne")` for the gparts chamfer column.
pub fn py_format_e(x: f64, prec: usize) -> String {
    let s = format!("{:.*e}", prec, x);
    let (mant, exp_s) = s.split_once('e').unwrap();
    let exp: i32 = exp_s.parse().unwrap();
    format!(
        "{}e{}{:02}",
        mant,
        if exp < 0 { "-" } else { "+" },
        exp.abs()
    )
}

fn py_str_repr(s: &str) -> String {
    let has_single = s.contains('\'');
    let has_double = s.contains('"');
    let quote = if has_single && !has_double { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c if !py_printable(c) => {
                let n = c as u32;
                if n <= 0xff {
                    out.push_str(&format!("\\x{:02x}", n));
                } else if n <= 0xffff {
                    out.push_str(&format!("\\u{:04x}", n));
                } else {
                    out.push_str(&format!("\\U{:08x}", n));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_printable(c: char) -> bool {
    // Approximation of str.isprintable() good for the registry's text:
    // ASCII printable plus the general-printable Unicode ranges; the
    // combining/zero-width and separator classes are treated printable
    // only when they are ordinary letters/marks in running text.
    let n = c as u32;
    if n < 0x7f {
        return n >= 0x20;
    }
    !matches!(n,
        0x00ad | 0x061c | 0x180e | 0x200b..=0x200f | 0x2028 | 0x2029
        | 0x202a..=0x202e | 0x2060..=0x2064 | 0x206a..=0x206f | 0xfeff
        | 0xfff9..=0xfffc)
}

fn py_bytes_repr(b: &[u8]) -> String {
    let mut out = String::from("b'");
    for &x in b {
        match x {
            b'\\' => out.push_str("\\\\"),
            b'\'' => out.push_str("\\'"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(x as char),
            _ => out.push_str(&format!("\\x{:02x}", x)),
        }
    }
    out.push('\'');
    out
}

/// Python repr().
pub fn py_repr(v: &Value) -> String {
    match v {
        Value::None => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => py_float_repr(*f),
        Value::Str(s) => py_str_repr(s),
        Value::Bytes(b) => py_bytes_repr(b),
        Value::List(items) => {
            let inner: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Tuple(items) => {
            if items.len() == 1 {
                format!("({},)", py_repr(&items[0]))
            } else {
                let inner: Vec<String> = items.iter().map(py_repr).collect();
                format!("({})", inner.join(", "))
            }
        }
        Value::Set(items) => {
            if items.is_empty() {
                "set()".to_string()
            } else {
                let inner: Vec<String> = items.iter().map(py_repr).collect();
                format!("{{{}}}", inner.join(", "))
            }
        }
        Value::Dict(d) => {
            let inner: Vec<String> = d
                .iter()
                .map(|(k, val)| format!("{}: {}", py_repr(k), py_repr(val)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
        Value::Builtin(name) => format!("<built-in function {}>", name),
        Value::Module(name) => format!("<module '{}'>", name),
    }
}

/// Python str().
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Bytes(b) => py_bytes_repr(b),
        other => py_repr(other),
    }
}

/// The extractors' `jsonable`/`enc` transform.
pub fn jsonable(v: &Value) -> Value {
    match v {
        Value::Tuple(items) => Value::Dict(vec![(
            Value::Str("$tuple".to_string()),
            Value::List(items.iter().map(jsonable).collect()),
        )]),
        Value::Set(items) => {
            let mut enc: Vec<Value> = items.iter().map(jsonable).collect();
            enc.sort_by_key(py_repr);
            Value::Dict(vec![(Value::Str("$set".to_string()), Value::List(enc))])
        }
        Value::Dict(d) => {
            if d.iter().all(|(k, _)| matches!(k, Value::Str(_))) {
                Value::Dict(
                    d.iter()
                        .map(|(k, val)| (k.clone(), jsonable(val)))
                        .collect(),
                )
            } else {
                let pairs: Vec<Value> = d
                    .iter()
                    .map(|(k, val)| Value::List(vec![jsonable(k), jsonable(val)]))
                    .collect();
                Value::Dict(vec![(Value::Str("$dict".to_string()), Value::List(pairs))])
            }
        }
        Value::List(items) => Value::List(items.iter().map(jsonable).collect()),
        other => other.clone(),
    }
}

fn json_escape(s: &str, ensure_ascii: bool) -> String {
    let mut out = String::from("\"");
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
            c if ensure_ascii && (c as u32) > 0x7e => {
                let n = c as u32;
                if n <= 0xffff {
                    out.push_str(&format!("\\u{:04x}", n));
                } else {
                    let n = n - 0x10000;
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        0xd800 + (n >> 10),
                        0xdc00 + (n & 0x3ff)
                    ));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `json.dumps(v, sort_keys=True, indent=1)` (+ trailing newline is the
/// caller's, as in the Python scripts' write_text).
pub fn py_json_dumps(v: &Value, ensure_ascii: bool) -> String {
    let mut out = String::new();
    dump_into(v, 0, ensure_ascii, true, &mut out);
    out
}

/// `json.dumps(v, indent=1)` with insertion order preserved (the
/// run_gval --dump writer).
pub fn py_json_dumps_ordered(v: &Value, ensure_ascii: bool) -> String {
    let mut out = String::new();
    dump_into(v, 0, ensure_ascii, false, &mut out);
    out
}

fn dump_into(v: &Value, depth: usize, ensure_ascii: bool, sort: bool, out: &mut String) {
    match v {
        Value::None => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => out.push_str(&py_float_repr(*f)),
        Value::Str(s) => out.push_str(&json_escape(s, ensure_ascii)),
        Value::List(items) | Value::Tuple(items) | Value::Set(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&" ".repeat(depth + 1));
                dump_into(item, depth + 1, ensure_ascii, sort, out);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(depth));
            out.push(']');
        }
        Value::Dict(d) => {
            if d.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut entries: Vec<&(Value, Value)> = d.iter().collect();
            if sort {
                entries.sort_by(|a, b| match (&a.0, &b.0) {
                    (Value::Str(x), Value::Str(y)) => x.cmp(y),
                    _ => py_repr(&a.0).cmp(&py_repr(&b.0)),
                });
            }
            out.push_str("{\n");
            for (i, (k, val)) in entries.iter().enumerate() {
                out.push_str(&" ".repeat(depth + 1));
                match k {
                    Value::Str(s) => out.push_str(&json_escape(s, ensure_ascii)),
                    other => out.push_str(&json_escape(&py_str(other), ensure_ascii)),
                }
                out.push_str(": ");
                dump_into(val, depth + 1, ensure_ascii, sort, out);
                if i + 1 < entries.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(depth));
            out.push('}');
        }
        other => out.push_str(&json_escape(&py_str(other), ensure_ascii)),
    }
}

/// `json.dumps(v)` with default separators and insertion order (the
/// run_gparts corrupt-ledger writer).
pub fn py_json_dumps_compact(v: &Value, ensure_ascii: bool) -> String {
    let mut out = String::new();
    compact_into(v, ensure_ascii, &mut out);
    out
}

fn compact_into(v: &Value, ensure_ascii: bool, out: &mut String) {
    match v {
        Value::None => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => out.push_str(&py_float_repr(*f)),
        Value::Str(s) => out.push_str(&json_escape(s, ensure_ascii)),
        Value::List(items) | Value::Tuple(items) | Value::Set(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                compact_into(item, ensure_ascii, out);
            }
            out.push(']');
        }
        Value::Dict(d) => {
            out.push('{');
            for (i, (k, val)) in d.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                match k {
                    Value::Str(s) => out.push_str(&json_escape(s, ensure_ascii)),
                    other => out.push_str(&json_escape(&py_str(other), ensure_ascii)),
                }
                out.push_str(": ");
                compact_into(val, ensure_ascii, out);
            }
            out.push('}');
        }
        other => out.push_str(&json_escape(&py_str(other), ensure_ascii)),
    }
}

/// A small order-preserving JSON parser producing Values (objects keep
/// document order; numbers split int/float like Python's json).
pub fn parse_json(text: &str) -> PResult<Value> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let v = parse_value(bytes, &mut pos)?;
    skip_ws(bytes, &mut pos);
    if pos != bytes.len() {
        return Err("trailing characters after JSON value".to_string());
    }
    Ok(v)
}

fn skip_ws(b: &[u8], pos: &mut usize) {
    while *pos < b.len() && matches!(b[*pos], b' ' | b'\t' | b'\n' | b'\r') {
        *pos += 1;
    }
}

fn parse_value(b: &[u8], pos: &mut usize) -> PResult<Value> {
    skip_ws(b, pos);
    if *pos >= b.len() {
        return Err("unexpected end of JSON".to_string());
    }
    match b[*pos] {
        b'{' => {
            *pos += 1;
            let mut d = Vec::new();
            skip_ws(b, pos);
            if *pos < b.len() && b[*pos] == b'}' {
                *pos += 1;
                return Ok(Value::Dict(d));
            }
            loop {
                skip_ws(b, pos);
                let k = parse_value(b, pos)?;
                skip_ws(b, pos);
                if *pos >= b.len() || b[*pos] != b':' {
                    return Err("expected ':' in object".to_string());
                }
                *pos += 1;
                let v = parse_value(b, pos)?;
                d.push((k, v));
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b'}') => {
                        *pos += 1;
                        return Ok(Value::Dict(d));
                    }
                    _ => return Err("expected ',' or '}' in object".to_string()),
                }
            }
        }
        b'[' => {
            *pos += 1;
            let mut items = Vec::new();
            skip_ws(b, pos);
            if *pos < b.len() && b[*pos] == b']' {
                *pos += 1;
                return Ok(Value::List(items));
            }
            loop {
                let v = parse_value(b, pos)?;
                items.push(v);
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b']') => {
                        *pos += 1;
                        return Ok(Value::List(items));
                    }
                    _ => return Err("expected ',' or ']' in array".to_string()),
                }
            }
        }
        b'"' => Ok(Value::Str(parse_json_string(b, pos)?)),
        b't' => {
            expect_lit(b, pos, "true")?;
            Ok(Value::Bool(true))
        }
        b'f' => {
            expect_lit(b, pos, "false")?;
            Ok(Value::Bool(false))
        }
        b'n' => {
            expect_lit(b, pos, "null")?;
            Ok(Value::None)
        }
        _ => parse_json_number(b, pos),
    }
}

fn expect_lit(b: &[u8], pos: &mut usize, lit: &str) -> PResult<()> {
    if b[*pos..].starts_with(lit.as_bytes()) {
        *pos += lit.len();
        Ok(())
    } else {
        Err(format!("invalid JSON literal at {}", pos))
    }
}

fn parse_json_string(b: &[u8], pos: &mut usize) -> PResult<String> {
    // b[*pos] == '"'
    *pos += 1;
    let mut out = String::new();
    loop {
        if *pos >= b.len() {
            return Err("unterminated JSON string".to_string());
        }
        let c = b[*pos];
        *pos += 1;
        match c {
            b'"' => return Ok(out),
            b'\\' => {
                if *pos >= b.len() {
                    return Err("unterminated escape".to_string());
                }
                let e = b[*pos];
                *pos += 1;
                match e {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hi = parse_hex4(b, pos)?;
                        if (0xd800..0xdc00).contains(&hi) {
                            if b[*pos] == b'\\' && b.get(*pos + 1) == Some(&b'u') {
                                *pos += 2;
                                let lo = parse_hex4(b, pos)?;
                                let n = 0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00);
                                out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
                            } else {
                                out.push('\u{fffd}');
                            }
                        } else {
                            out.push(char::from_u32(hi).unwrap_or('\u{fffd}'));
                        }
                    }
                    _ => return Err("bad JSON escape".to_string()),
                }
            }
            _ => {
                // copy one UTF-8 char
                let start = *pos - 1;
                let mut end = *pos;
                while end < b.len() && (b[end] & 0xc0) == 0x80 {
                    end += 1;
                }
                out.push_str(std::str::from_utf8(&b[start..end]).map_err(|_| "bad utf8")?);
                *pos = end;
            }
        }
    }
}

fn parse_hex4(b: &[u8], pos: &mut usize) -> PResult<u32> {
    if *pos + 4 > b.len() {
        return Err("short \\u escape".to_string());
    }
    let s = std::str::from_utf8(&b[*pos..*pos + 4]).map_err(|_| "bad hex")?;
    let v = u32::from_str_radix(s, 16).map_err(|_| "bad hex")?;
    *pos += 4;
    Ok(v)
}

fn parse_json_number(b: &[u8], pos: &mut usize) -> PResult<Value> {
    let start = *pos;
    while *pos < b.len() && matches!(b[*pos], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
        *pos += 1;
    }
    let s = std::str::from_utf8(&b[start..*pos]).map_err(|_| "bad number")?;
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s.parse::<f64>()
            .map(Value::Float)
            .map_err(|_| format!("bad number {s}"))
    } else {
        match s.parse::<i64>() {
            Ok(i) => Ok(Value::Int(i)),
            Err(_) => s
                .parse::<f64>()
                .map(Value::Float)
                .map_err(|_| format!("bad number {s}")),
        }
    }
}

/// Python's float->str for the f-string / format() paths with no spec.
/// Unique temp directory helper (the harnesses' TemporaryDirectory).
pub fn temp_dir(tag: &str) -> PResult<std::path::PathBuf> {
    let base = std::env::temp_dir();
    for n in 0..1000u32 {
        let p = base.join(format!("gf-tools-{tag}-{}-{n}", std::process::id()));
        if std::fs::create_dir(&p).is_ok() {
            return Ok(p);
        }
    }
    Err("could not create a temp dir".to_string())
}

/// Last `n` chars of a string (Python's s[-n:]).
pub fn tail_chars(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        return s.to_string();
    }
    s.chars().skip(count - n).collect()
}

/// A set of already-seen string keys, for duplicate detection.
pub fn str_set(items: &[Value]) -> HashSet<String> {
    items
        .iter()
        .filter_map(|v| v.as_str().map(|s| s.to_string()))
        .collect()
}
