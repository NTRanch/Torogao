//! Minimal ordered JSON value, a parser with CPython `json`
//! semantics, and writers that reproduce CPython's `json.dumps`
//! byte format (the GLB chunk's `separators=(",", ":")` form,
//! the default-separators form, and the `indent=1` pretty form,
//! all with `repr` float formatting). The Python tools' outputs
//! are the ground truth of record, so the port's serialisation
//! must match them byte for byte; serde_json's own writer does
//! not (key order and float formatting differ).
//!
//! Parser notes, mirroring CPython: object keys keep first
//! insertion order and a repeated key replaces the value in
//! place (dict semantics); a number with no fraction/exponent
//! is an integer, anything else a float; the literals `NaN`,
//! `Infinity`, `-Infinity` are accepted. Integers beyond i64
//! fall back to float (CPython would keep a bignum; GLB
//! documents carry no such values). Lone-surrogate `\u` escapes
//! are rejected — a Rust `String` cannot hold them, and the
//! documents these tools process contain none.

use crate::T2aError;

/// Ordered JSON value. Object entries keep insertion order,
/// like a Python dict.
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

    pub fn get_mut(&mut self, key: &str) -> Option<&mut JVal> {
        match self {
            JVal::Obj(entries) => entries.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Python dict `d[key] = value`: replace in place when the
    /// key exists, append at the end otherwise.
    pub fn set(&mut self, key: &str, value: JVal) {
        match self {
            JVal::Obj(entries) => {
                if let Some(slot) = entries.iter_mut().find(|(k, _)| k == key) {
                    slot.1 = value;
                } else {
                    entries.push((key.to_string(), value));
                }
            }
            _ => panic!("set on non-object JVal"),
        }
    }

    /// Python dict `setdefault`: insert `value` when the key is
    /// absent; either way return a mutable reference to the
    /// entry's value.
    pub fn set_default(&mut self, key: &str, value: JVal) -> &mut JVal {
        let entries = match self {
            JVal::Obj(entries) => entries,
            _ => panic!("set_default on non-object JVal"),
        };
        if let Some(pos) = entries.iter().position(|(k, _)| k == key) {
            &mut entries[pos].1
        } else {
            entries.push((key.to_string(), value));
            let pos = entries.len() - 1;
            &mut entries[pos].1
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            JVal::Float(v) => Some(*v),
            JVal::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            JVal::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_usize(&self) -> Option<usize> {
        self.as_i64().and_then(|v| usize::try_from(v).ok())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            JVal::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&Vec<JVal>> {
        match self {
            JVal::Arr(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_arr_mut(&mut self) -> Option<&mut Vec<JVal>> {
        match self {
            JVal::Arr(items) => Some(items),
            _ => None,
        }
    }

    /// Read a `[f64; N]` from an array of numbers (node TRS,
    /// patch vectors). `None` on any shape mismatch.
    pub fn as_f64_array<const N: usize>(&self) -> Option<[f64; N]> {
        let items = self.as_arr()?;
        if items.len() != N {
            return None;
        }
        let mut out = [0.0; N];
        for (slot, item) in out.iter_mut().zip(items.iter()) {
            *slot = item.as_f64()?;
        }
        Some(out)
    }
}

// ---------------------------------------------------------------------
// Parser (CPython `json.loads` semantics; see the module note)
// ---------------------------------------------------------------------

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

pub fn parse(text: &str) -> Result<JVal, T2aError> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.value()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(T2aError::Json(format!(
            "trailing characters at byte {}",
            parser.pos
        )));
    }
    Ok(value)
}

impl<'a> Parser<'a> {
    fn err(&self, msg: &str) -> T2aError {
        T2aError::Json(format!("{msg} at byte {}", self.pos))
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self) -> Result<JVal, T2aError> {
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(JVal::Str(self.string()?)),
            Some(b't') => self.literal("true", JVal::Bool(true)),
            Some(b'f') => self.literal("false", JVal::Bool(false)),
            Some(b'n') => self.literal("null", JVal::Null),
            Some(b'N') => self.literal("NaN", JVal::Float(f64::NAN)),
            Some(b'I') => self.literal("Infinity", JVal::Float(f64::INFINITY)),
            Some(b'-') => {
                if self.bytes[self.pos..].starts_with(b"-Infinity") {
                    self.pos += "-Infinity".len();
                    Ok(JVal::Float(f64::NEG_INFINITY))
                } else {
                    self.number()
                }
            }
            Some(b'0'..=b'9') => self.number(),
            _ => Err(self.err("unexpected character")),
        }
    }

    fn literal(&mut self, text: &str, value: JVal) -> Result<JVal, T2aError> {
        if self.bytes[self.pos..].starts_with(text.as_bytes()) {
            self.pos += text.len();
            Ok(value)
        } else {
            Err(self.err("invalid literal"))
        }
    }

    fn object(&mut self) -> Result<JVal, T2aError> {
        self.pos += 1; // '{'
        let mut entries: Vec<(String, JVal)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JVal::Obj(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("object key must be a string"));
            }
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected ':' in object"));
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.value()?;
            // Dict semantics: a repeated key replaces in place.
            if let Some(slot) = entries.iter_mut().find(|(k, _)| *k == key) {
                slot.1 = value;
            } else {
                entries.push((key, value));
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JVal::Obj(entries));
                }
                _ => return Err(self.err("expected ',' or '}' in object")),
            }
        }
    }

    fn array(&mut self) -> Result<JVal, T2aError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JVal::Arr(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JVal::Arr(items));
                }
                _ => return Err(self.err("expected ',' or ']' in array")),
            }
        }
    }

    fn string(&mut self) -> Result<String, T2aError> {
        // Caller has checked the opening quote.
        self.pos += 1;
        let mut out = String::new();
        loop {
            let byte = self.peek().ok_or_else(|| self.err("unterminated string"))?;
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self.peek().ok_or_else(|| self.err("unterminated escape"))?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let unit = self.hex4()?;
                            if (0xd800..0xdc00).contains(&unit) {
                                // High surrogate: a low surrogate
                                // must follow.
                                if self.peek() == Some(b'\\')
                                    && self.bytes.get(self.pos + 1) == Some(&b'u')
                                {
                                    self.pos += 2;
                                    let low = self.hex4()?;
                                    if !(0xdc00..0xe000).contains(&low) {
                                        return Err(self.err("invalid low surrogate"));
                                    }
                                    let c = 0x10000
                                        + (((unit as u32 - 0xd800) << 10) | (low as u32 - 0xdc00));
                                    out.push(
                                        char::from_u32(c)
                                            .ok_or_else(|| self.err("invalid code point"))?,
                                    );
                                } else {
                                    return Err(self.err("lone surrogate escape"));
                                }
                            } else if (0xdc00..0xe000).contains(&unit) {
                                return Err(self.err("lone surrogate escape"));
                            } else {
                                out.push(
                                    char::from_u32(unit as u32)
                                        .ok_or_else(|| self.err("invalid code point"))?,
                                );
                            }
                        }
                        _ => return Err(self.err("invalid escape")),
                    }
                }
                _ => {
                    // Raw run up to the next quote or backslash.
                    // Input is a &str, and both delimiters are
                    // ASCII, so byte-slicing keeps UTF-8 intact.
                    let start = self.pos;
                    let mut end = start;
                    while let Some(&b) = self.bytes.get(end) {
                        if b == b'"' || b == b'\\' {
                            break;
                        }
                        if b < 0x20 {
                            return Err(self.err("raw control character in string"));
                        }
                        end += 1;
                    }
                    out.push_str(
                        std::str::from_utf8(&self.bytes[start..end])
                            .map_err(|_| self.err("invalid utf-8 in string"))?,
                    );
                    self.pos = end;
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u16, T2aError> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let byte = self.peek().ok_or_else(|| self.err("short \\u escape"))?;
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return Err(self.err("invalid \\u escape")),
            };
            value = (value << 4) | digit as u16;
            self.pos += 1;
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<JVal, T2aError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        // Integer part.
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("invalid number")),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("invalid number fraction"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("invalid number exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.err("invalid number text"))?;
        if !is_float {
            if let Ok(v) = text.parse::<i64>() {
                return Ok(JVal::Int(v));
            }
            // CPython would keep a bignum; fall back to float
            // (see the module note).
        }
        text.parse::<f64>()
            .map(JVal::Float)
            .map_err(|_| self.err("number out of range"))
    }
}

// ---------------------------------------------------------------------
// Writers (CPython `json.dumps` byte format)
// ---------------------------------------------------------------------

/// CPython `repr` of a float: shortest round-trip digits (via
/// the `{:e}` form, which is also shortest), reformatted with
/// CPython's fixed/scientific switch (scientific when the
/// decimal point position is <= -4 or > 16) and two-digit
/// exponents.
pub fn py_float_repr(x: f64) -> String {
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    if !x.is_finite() {
        // CPython json emits these literals for non-finite
        // floats (allow_nan is the default).
        return if x.is_nan() {
            "NaN".to_string()
        } else if x > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    let neg = x < 0.0;
    // CPython's repr picks the shortest digit string that
    // round-trips, rounding the exact binary value with
    // ties-to-even on the last digit. Rust's `{:e}` shortest
    // form rounds an exact tie up (…4063 where CPython prints
    // …4062), so scan precision forms instead: `{:.*e}` rounds
    // the exact value ties-to-even, and the first precision
    // whose digits parse back to x is the CPython digit string.
    let abs = x.abs();
    let mut sci = format!("{:e}", abs);
    for k in 1..=17usize {
        let cand = format!("{:.*e}", k - 1, abs);
        if cand.parse::<f64>() == Ok(abs) {
            sci = cand;
            break;
        }
    }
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

/// Separator style for the compact writers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sep {
    /// `separators=(",", ":")` — the GLB JSON chunk form.
    Tight,
    /// CPython's default separators `(", ", ": ")`.
    Default,
}

fn write_compact(v: &JVal, sep: Sep, sort_keys: bool, out: &mut String) {
    let (item_sep, key_sep) = match sep {
        Sep::Tight => (",", ":"),
        Sep::Default => (", ", ": "),
    };
    match v {
        JVal::Null => out.push_str("null"),
        JVal::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JVal::Int(i) => out.push_str(&i.to_string()),
        JVal::Float(f) => out.push_str(&py_float_repr(*f)),
        JVal::Str(s) => escape_into(s, out),
        JVal::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                write_compact(item, sep, sort_keys, out);
            }
            out.push(']');
        }
        JVal::Obj(entries) => {
            out.push('{');
            let ordered = ordered_entries(entries, sort_keys);
            for (i, (k, val)) in ordered.iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                escape_into(k, out);
                out.push_str(key_sep);
                write_compact(val, sep, sort_keys, out);
            }
            out.push('}');
        }
    }
}

fn ordered_entries(entries: &[(String, JVal)], sort_keys: bool) -> Vec<&(String, JVal)> {
    let mut v: Vec<&(String, JVal)> = entries.iter().collect();
    if sort_keys {
        v.sort_by(|a, b| a.0.cmp(&b.0));
    }
    v
}

fn write_indent1(v: &JVal, level: usize, sort_keys: bool, out: &mut String) {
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
            out.push_str("[\n");
            let pad = " ".repeat(level + 1);
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad);
                write_indent1(item, level + 1, sort_keys, out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(level));
            out.push(']');
        }
        JVal::Obj(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            let pad = " ".repeat(level + 1);
            let ordered = ordered_entries(entries, sort_keys);
            for (i, (k, val)) in ordered.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad);
                escape_into(k, out);
                out.push_str(": ");
                write_indent1(val, level + 1, sort_keys, out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(level));
            out.push('}');
        }
    }
}

/// `json.dumps(v, separators=(",", ":"))` — the GLB chunk form.
pub fn dump_tight(v: &JVal) -> String {
    let mut s = String::new();
    write_compact(v, Sep::Tight, false, &mut s);
    s
}

/// `json.dumps(v)` — CPython's default separators.
pub fn dump_default(v: &JVal) -> String {
    let mut s = String::new();
    write_compact(v, Sep::Default, false, &mut s);
    s
}

/// `json.dumps(v, indent=1, sort_keys=...)` — the proof
/// report form.
pub fn dump_indent1(v: &JVal, sort_keys: bool) -> String {
    let mut s = String::new();
    write_indent1(v, 0, sort_keys, &mut s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // The tie-case literals below are the exact decimal
    // expansions of the f64 values under test — that precision
    // is the point of the test, not excess.
    #[allow(clippy::excessive_precision)]
    #[test]
    fn float_repr_matches_cpython() {
        // Values whose CPython reprs are of record (the proof
        // report of the tranche-2 carrier, CPython 3.14.10).
        let cases: [(f64, &str); 12] = [
            (0.5555555555555556, "0.5555555555555556"),
            (5.587935669737476e-07, "5.587935669737476e-07"),
            (9.93410750993462e-07, "9.93410750993462e-07"),
            (25.00000099341075, "25.00000099341075"),
            (7.631268600622798, "7.631268600622798"),
            (0.8333333333333334, "0.8333333333333334"),
            (1.0, "1.0"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (15.0, "15.0"),
            (1e16, "1e+16"),
            (0.0001, "0.0001"),
        ];
        for (value, want) in cases {
            assert_eq!(py_float_repr(value), want, "repr of {value:e}");
        }
        assert_eq!(py_float_repr(1e-5), "1e-05");
        assert_eq!(py_float_repr(1234567890123456.0), "1234567890123456.0");
        assert_eq!(py_float_repr(12345678901234567.0), "1.2345678901234568e+16");
        // Exact-tie cases from the carrier GLB: the f64 is
        // exactly halfway between the two 17-digit candidates;
        // CPython rounds the last digit to even where Rust's
        // plain `{:e}` rounds up.
        assert_eq!(
            py_float_repr(-2.98023223876953125e-08),
            "-2.9802322387695312e-08"
        );
        assert_eq!(
            py_float_repr(0.00125217437744140625),
            "0.0012521743774414062"
        );
        assert_eq!(
            py_float_repr(0.00110721588134765625),
            "0.0011072158813476562"
        );
    }

    #[test]
    fn parse_and_dump_round_trip() {
        let text = r#"{"a": 1, "b": [1.0, 2, -0.0, 1e2], "c": {"x": "y"}, "a": 3}"#;
        let v = parse(text).unwrap();
        // Repeated key replaces in place (dict semantics).
        assert_eq!(v.get("a"), Some(&JVal::Int(3)));
        assert_eq!(
            dump_tight(&v),
            r#"{"a":3,"b":[1.0,2,-0.0,100.0],"c":{"x":"y"}}"#
        );
        assert_eq!(
            dump_default(&v),
            r#"{"a": 3, "b": [1.0, 2, -0.0, 100.0], "c": {"x": "y"}}"#
        );
    }

    #[test]
    fn indent1_sorted_dump() {
        let v = JVal::obj(vec![
            ("b", JVal::Int(1)),
            ("a", JVal::Arr(vec![JVal::Bool(true), JVal::Float(0.5)])),
            ("e", JVal::obj(vec![])),
        ]);
        assert_eq!(
            dump_indent1(&v, true),
            "{\n \"a\": [\n  true,\n  0.5\n ],\n \"b\": 1,\n \"e\": {}\n}"
        );
    }
}
