//! The canonical JSON form of torogao-motion-clip/2 ("d-json"),
//! reimplemented zero-dependency from `torogao-format`'s
//! `jsonfmt::to_d_json` (the format owner of record):
//!
//! - object keys sorted at write time; compact separators;
//! - strings escape `"`, `\`, `/` (as `\/`), the C0 shorthands
//!   `\b \f \n \r \t`, and other control characters as `\u00XX`;
//! - integers print plain;
//! - floats print with C `%.18g` semantics, the digit sequence
//!   derived from Rust's `{:.17e}` formatting: fixed notation for
//!   decimal exponents in `-4..18`, scientific outside it, and a
//!   trailing `.0` when the result has neither `.` nor `e`.
//!
//! Conformance is gated against torogao-format's own golden
//! vectors (tests/golden/*.clip.json): strip the freeze block,
//! canonicalise, SHA-256, compare with the recorded freeze hash.
//!
//! Two hardenings over the camera-track-adapter copy this module
//! descends from (the writer is byte-identical; the parser is
//! stricter, and the differences are named here):
//! - the parser refuses nesting deeper than `MAX_DEPTH` (the
//!   adapter's recursive parser would overflow the stack on a
//!   hostile document; this importer parses untrusted files);
//! - the parser refuses duplicate object keys (JSON leaves their
//!   meaning implementation-defined; a contract file carrying the
//!   same key twice is ambiguous, and ambiguity is refused).

use std::collections::BTreeMap;
use std::fmt;

/// A JSON value. Objects keep insertion order in memory; the
/// canonical writer sorts keys, so construction order never
/// affects the emitted bytes.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn obj(fields: Vec<(&str, Value)>) -> Value {
        Value::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    /// Remove a top-level field (used to strip `freeze` before
    /// hashing, exactly as the format's canonical form defines).
    pub fn remove_field(&mut self, key: &str) {
        if let Value::Obj(fields) = self {
            fields.retain(|(k, _)| k != key);
        }
    }
}

/// Canonical d-json text of `value`.
pub fn to_d_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => out.push_str(&format_f64(*f)),
        Value::Str(s) => write_string(s, out),
        Value::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Obj(fields) => {
            let sorted: BTreeMap<&str, &Value> =
                fields.iter().map(|(k, v)| (k.as_str(), v)).collect();
            out.push('{');
            for (i, (k, v)) in sorted.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(k, out);
                out.push(':');
                write_value(v, out);
            }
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
            '/' => out.push_str("\\/"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// C `%.18g` semantics over the `{:.17e}` digit sequence, matching
/// torogao-format's measured writer pairs (0.3 prints as
/// `0.299999999999999989`, 1e17 as `100000000000000000.0`, 1e20 as
/// `1e+20`, -0.0 as `-0.0`).
pub fn format_f64(v: f64) -> String {
    assert!(v.is_finite(), "d-json cannot carry a non-finite float");
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    // {:.17e} yields e.g. "-1.23456789000000003e-5", "3.50000000000000000e1".
    let sci = format!("{v:.17e}");
    let (mantissa, exp) = sci.split_once('e').expect("{:.17e} always has an e");
    let exp: i32 = exp.parse().expect("{:.17e} exponent parses");
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", mantissa),
    };
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let len = digits.len() as i32;

    let mut out = String::new();
    out.push_str(sign);
    if (-4..18).contains(&exp) {
        // Fixed notation: the first digit sits at 10^exp.
        if exp >= 0 {
            if len > exp + 1 {
                out.push_str(&digits[..(exp + 1) as usize]);
                out.push('.');
                out.push_str(&digits[(exp + 1) as usize..]);
            } else {
                out.push_str(&digits);
                for _ in 0..(exp + 1 - len) {
                    out.push('0');
                }
                out.push_str(".0");
            }
        } else {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(&digits);
        }
    } else {
        // Scientific notation: d[.ddd]e±XX, exponent at least 2 digits.
        out.push_str(&digits[..1]);
        if len > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let mag = exp.abs();
        if mag < 10 {
            out.push('0');
        }
        out.push_str(&mag.to_string());
    }
    out
}

// ----------------------------------------------------------------
// Parser: the smallest JSON reader that covers the golden vectors
// and the adapter's own outputs. Numbers without '.', 'e' that fit
// i64 parse as Int; everything else numeric parses as Float.

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "JSON parse error at byte {}: {}",
            self.offset, self.message
        )
    }
}

impl std::error::Error for ParseError {}

/// Maximum nesting depth the parser accepts. Genuine action files
/// nest about six levels; 128 is generous headroom that still
/// bounds the recursion.
pub const MAX_DEPTH: usize = 128;

pub fn parse(text: &str) -> Result<Value, ParseError> {
    let mut p = Parser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    p.skip_ws();
    let value = p.value(0)?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(p.err("trailing characters after the document"));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn err(&self, message: &str) -> ParseError {
        ParseError {
            offset: self.pos,
            message: message.to_string(),
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self, depth: usize) -> Result<Value, ParseError> {
        if depth > MAX_DEPTH {
            return Err(self.err("nesting deeper than the parser limit"));
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            _ => Err(self.err("unexpected character")),
        }
    }

    fn literal(&mut self, word: &str, value: Value) -> Result<Value, ParseError> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(self.err("invalid literal"))
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, ParseError> {
        self.pos += 1; // '{'
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Obj(fields));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            if fields.iter().any(|(k, _)| *k == key) {
                return Err(self.err("duplicate object key"));
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected ':' in object"));
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.value(depth + 1)?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Obj(fields));
                }
                _ => return Err(self.err("expected ',' or '}' in object")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, ParseError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Arr(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Arr(items));
                }
                _ => return Err(self.err("expected ',' or ']' in array")),
            }
        }
    }

    fn string(&mut self) -> Result<String, ParseError> {
        if self.peek() != Some(b'"') {
            return Err(self.err("expected a string"));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let c = self.peek().ok_or_else(|| self.err("unterminated string"))?;
            self.pos += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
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
                            let hi = self.hex4()?;
                            if (0xd800..0xdc00).contains(&hi) {
                                // High surrogate: a low surrogate must follow.
                                if self.peek() == Some(b'\\') {
                                    self.pos += 1;
                                    if self.peek() == Some(b'u') {
                                        self.pos += 1;
                                        let lo = self.hex4()?;
                                        let cp = 0x10000
                                            + (((hi - 0xd800) as u32) << 10)
                                            + (lo as u32).saturating_sub(0xdc00);
                                        out.push(
                                            char::from_u32(cp).ok_or_else(|| {
                                                self.err("invalid surrogate pair")
                                            })?,
                                        );
                                        continue;
                                    }
                                }
                                return Err(self.err("lone high surrogate"));
                            }
                            out.push(
                                char::from_u32(hi as u32)
                                    .ok_or_else(|| self.err("invalid \\u escape"))?,
                            );
                        }
                        _ => return Err(self.err("unknown escape")),
                    }
                }
                _ => {
                    // Consume one UTF-8 encoded character.
                    let start = self.pos - 1;
                    let width = utf8_width(c);
                    if width == 0 || start + width > self.bytes.len() {
                        return Err(self.err("invalid UTF-8 in string"));
                    }
                    match std::str::from_utf8(&self.bytes[start..start + width]) {
                        Ok(s) => {
                            out.push_str(s);
                            self.pos = start + width;
                        }
                        Err(_) => return Err(self.err("invalid UTF-8 in string")),
                    }
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u16, ParseError> {
        if self.pos + 4 > self.bytes.len() {
            return Err(self.err("truncated \\u escape"));
        }
        let text = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| self.err("invalid \\u escape"))?;
        let value = u16::from_str_radix(text, 16).map_err(|_| self.err("invalid \\u escape"))?;
        self.pos += 4;
        Ok(value)
    }

    fn number(&mut self) -> Result<Value, ParseError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.pos += 1;
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.err("invalid number"))?;
        if text.is_empty() || text == "-" {
            return Err(self.err("invalid number"));
        }
        if !is_float && let Ok(i) = text.parse::<i64>() {
            return Ok(Value::Int(i));
        }
        text.parse::<f64>()
            .map(Value::Float)
            .map_err(|_| self.err("invalid number"))
    }
}

fn utf8_width(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if (0xc2..0xe0).contains(&first) {
        2
    } else if (0xe0..0xf0).contains(&first) {
        3
    } else if (0xf0..0xf5).contains(&first) {
        4
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_pairs_match_the_format_writers_measured_output() {
        // Pairs measured from torogao-format's jsonfmt tests.
        let pairs: [(f64, &str); 9] = [
            (0.3, "0.299999999999999989"),
            (1.0 / 3.0, "0.333333333333333315"),
            (1e20, "1e+20"),
            (100.0, "100.0"),
            (-0.0, "-0.0"),
            (1.23456789e-5, "1.23456789000000003e-05"),
            (0.0001, "0.000100000000000000005"),
            (1e17, "100000000000000000.0"),
            (0.15, "0.149999999999999994"),
        ];
        for (value, expected) in pairs {
            assert_eq!(format_f64(value), expected, "value {value}");
        }
    }

    #[test]
    fn canonical_form_sorts_keys_and_escapes() {
        let doc = Value::obj(vec![
            ("b", Value::Int(1)),
            ("a", Value::Str("x/y\"z".to_string())),
        ]);
        assert_eq!(to_d_json(&doc), "{\"a\":\"x\\/y\\\"z\",\"b\":1}");
    }

    #[test]
    fn parse_round_trips_through_the_writer() {
        let text = "{\"a\":[1,2.5,\"x\"],\"b\":{\"c\":null}}";
        let value = parse(text).expect("parses");
        assert_eq!(to_d_json(&value), text);
    }
}
