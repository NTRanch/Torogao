//! A parser for the Godot 4 text resource format (`.tscn` /
//! `.tres`).
//!
//! The grammar is small: a file is a sequence of bracketed
//! sections; each section has attributes on its header line and
//! `key = value` property lines below it. Values nest (arrays,
//! dictionaries, constructor calls) and may span lines, so the
//! parser first splits the file into logical lines by bracket
//! depth, then parses each value with a recursive-descent
//! reader. Work is bounded: section count, value depth, and
//! total value count all carry explicit caps, and every failure
//! is a named [`ParseError`] with a line number — never a panic.

use crate::value::{Colour, Value, Vec2};

/// The largest number of sections one file may declare.
pub const MAX_SECTIONS: usize = 100_000;
/// The deepest a value may nest.
pub const MAX_VALUE_DEPTH: usize = 64;
/// The largest total number of values one file may contain.
pub const MAX_VALUES: usize = 4_000_000;

/// A parse failure: what went wrong, and on which line.
#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

/// One bracketed section of a text resource file.
#[derive(Clone, Debug, PartialEq)]
pub struct RawSection {
    /// Section kind: `gd_scene`, `gd_resource`, `ext_resource`,
    /// `sub_resource`, `node`, `connection`, `editable`, or any
    /// other kind the file declares (kept, not rejected).
    pub kind: String,
    /// Header attributes, in file order.
    pub attrs: Vec<(String, Value)>,
    /// Property lines, in file order.
    pub props: Vec<(String, Value)>,
    /// The 1-based line the section header starts on.
    pub line: usize,
}

impl RawSection {
    /// The attribute `key`, when present.
    pub fn attr(&self, key: &str) -> Option<&Value> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The property `key`, when present.
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

/// A parsed text resource file.
#[derive(Clone, Debug, PartialEq)]
pub struct RawFile {
    /// `gd_scene` or `gd_resource`, from the header section.
    pub kind: String,
    /// Every section, header first.
    pub sections: Vec<RawSection>,
}

/// Parse a whole text resource file.
pub fn parse(text: &str) -> Result<RawFile, ParseError> {
    let logical = logical_lines(text)?;
    let mut sections: Vec<RawSection> = Vec::new();
    let mut values_seen: usize = 0;
    for (line_no, line) in &logical {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') {
            if sections.len() >= MAX_SECTIONS {
                return Err(ParseError {
                    line: *line_no,
                    message: format!("section count exceeds the cap of {MAX_SECTIONS}"),
                });
            }
            sections.push(parse_section_header(trimmed, *line_no, &mut values_seen)?);
        } else {
            let Some(section) = sections.last_mut() else {
                return Err(ParseError {
                    line: *line_no,
                    message: "property line before any section header".to_string(),
                });
            };
            let Some(eq) = trimmed.find('=') else {
                return Err(ParseError {
                    line: *line_no,
                    message: format!("property line has no '=': {trimmed:?}"),
                });
            };
            let key = trimmed[..eq].trim().to_string();
            let mut reader = Reader::new(&trimmed[eq + 1..], *line_no);
            let value = reader.parse_value(0, &mut values_seen)?;
            reader.expect_end()?;
            section.props.push((key, value));
        }
    }
    let Some(header) = sections.first() else {
        return Err(ParseError {
            line: 1,
            message: "empty file: no header section".to_string(),
        });
    };
    if header.kind != "gd_scene" && header.kind != "gd_resource" {
        return Err(ParseError {
            line: header.line,
            message: format!(
                "first section must be gd_scene or gd_resource, found {:?}",
                header.kind
            ),
        });
    }
    Ok(RawFile {
        kind: header.kind.clone(),
        sections,
    })
}

/// Split the file into logical lines: a line ends at a newline
/// only when every bracket opened on it has closed. Returns
/// (1-based start line, text) pairs.
fn logical_lines(text: &str) -> Result<Vec<(usize, String)>, ParseError> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut current = String::new();
    let mut start_line = 1usize;
    let mut line_no = 1usize;
    let mut depth: i64 = 0;
    let mut in_string = false;
    let mut escaped = false;
    for ch in text.chars() {
        if ch == '\n' {
            line_no += 1;
            if depth <= 0 && !in_string {
                out.push((start_line, std::mem::take(&mut current)));
                start_line = line_no;
                continue;
            }
            current.push(ch);
            continue;
        }
        current.push(ch);
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '[' | '{' | '(' => depth += 1,
            ']' | '}' | ')' => depth -= 1,
            _ => {}
        }
    }
    if in_string {
        return Err(ParseError {
            line: start_line,
            message: "unterminated string at end of file".to_string(),
        });
    }
    if depth != 0 {
        return Err(ParseError {
            line: start_line,
            message: format!("unbalanced brackets at end of file (depth {depth})"),
        });
    }
    let tail = current.trim();
    if !tail.is_empty() {
        out.push((start_line, current));
    }
    Ok(out)
}

/// Parse one section header line: `[kind attr=value ...]`.
fn parse_section_header(
    line: &str,
    line_no: usize,
    values_seen: &mut usize,
) -> Result<RawSection, ParseError> {
    let inner = line
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| ParseError {
            line: line_no,
            message: format!("malformed section header: {line:?}"),
        })?;
    let mut reader = Reader::new(inner, line_no);
    let kind = reader.parse_identifier()?;
    let mut attrs = Vec::new();
    loop {
        reader.skip_ws();
        if reader.at_end() {
            break;
        }
        let key = reader.parse_attr_key()?;
        reader.skip_ws();
        reader.expect_char('=')?;
        let value = reader.parse_value(0, values_seen)?;
        attrs.push((key, value));
    }
    Ok(RawSection {
        kind,
        attrs,
        props: Vec::new(),
        line: line_no,
    })
}

/// A cursor over one value's text.
struct Reader<'a> {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    _src: &'a str,
}

impl<'a> Reader<'a> {
    fn new(src: &'a str, line: usize) -> Reader<'a> {
        Reader {
            chars: src.chars().collect(),
            pos: 0,
            line,
            _src: src,
        }
    }

    fn err(&self, message: impl Into<String>) -> ParseError {
        ParseError {
            line: self.line,
            message: message.into(),
        }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek();
        if ch.is_some() {
            self.pos += 1;
        }
        ch
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn expect_end(&mut self) -> Result<(), ParseError> {
        self.skip_ws();
        if self.at_end() {
            Ok(())
        } else {
            Err(self.err(format!(
                "trailing characters after value at column {}",
                self.pos
            )))
        }
    }

    fn expect_char(&mut self, want: char) -> Result<(), ParseError> {
        self.skip_ws();
        if self.bump() == Some(want) {
            Ok(())
        } else {
            Err(self.err(format!("expected {want:?} at column {}", self.pos)))
        }
    }

    fn parse_identifier(&mut self) -> Result<String, ParseError> {
        self.skip_ws();
        let start = self.pos;
        while matches!(self.peek(), Some(c) if c.is_alphanumeric() || c == '_') {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.err(format!("expected an identifier at column {start}")));
        }
        Ok(self.chars[start..self.pos].iter().collect())
    }

    /// Attribute keys run to the next `=` or whitespace.
    fn parse_attr_key(&mut self) -> Result<String, ParseError> {
        self.skip_ws();
        let start = self.pos;
        while matches!(self.peek(), Some(c) if !c.is_whitespace() && c != '=') {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.err(format!("expected an attribute key at column {start}")));
        }
        Ok(self.chars[start..self.pos].iter().collect())
    }

    fn parse_value(
        &mut self,
        depth: usize,
        values_seen: &mut usize,
    ) -> Result<Value, ParseError> {
        if depth > MAX_VALUE_DEPTH {
            return Err(self.err(format!("value nesting exceeds the cap of {MAX_VALUE_DEPTH}")));
        }
        *values_seen += 1;
        if *values_seen > MAX_VALUES {
            return Err(self.err(format!("value count exceeds the cap of {MAX_VALUES}")));
        }
        self.skip_ws();
        match self.peek() {
            None => Err(self.err("unexpected end of value")),
            Some('"') => Ok(Value::Str(self.parse_string()?)),
            Some('&') => {
                self.bump();
                if self.peek() == Some('"') {
                    Ok(Value::StringName(self.parse_string()?))
                } else {
                    let name = self.parse_identifier()?;
                    Ok(Value::StringName(name))
                }
            }
            Some('[') => {
                self.bump();
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    if self.peek() == Some(']') {
                        self.bump();
                        break;
                    }
                    items.push(self.parse_value(depth + 1, values_seen)?);
                    self.skip_ws();
                    match self.bump() {
                        Some(',') => {}
                        Some(']') => break,
                        other => {
                            return Err(self.err(format!(
                                "expected ',' or ']' in array, found {other:?}"
                            )))
                        }
                    }
                }
                Ok(Value::Array(items))
            }
            Some('{') => {
                self.bump();
                let mut entries = Vec::new();
                loop {
                    self.skip_ws();
                    if self.peek() == Some('}') {
                        self.bump();
                        break;
                    }
                    let key = self.parse_value(depth + 1, values_seen)?;
                    self.expect_char(':')?;
                    let value = self.parse_value(depth + 1, values_seen)?;
                    entries.push((key, value));
                    self.skip_ws();
                    match self.bump() {
                        Some(',') => {}
                        Some('}') => break,
                        other => {
                            return Err(self.err(format!(
                                "expected ',' or '}}' in dictionary, found {other:?}"
                            )))
                        }
                    }
                }
                Ok(Value::Dict(entries))
            }
            Some(c) if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() => {
                self.parse_number()
            }
            Some(c) if c.is_alphabetic() || c == '_' => {
                let name = self.parse_identifier()?;
                self.finish_word(name, depth, values_seen)
            }
            Some(c) => Err(self.err(format!("unexpected character {c:?} in value"))),
        }
    }

    /// After a bare word: a keyword, a constructor call, or an
    /// enum name.
    fn finish_word(
        &mut self,
        name: String,
        depth: usize,
        values_seen: &mut usize,
    ) -> Result<Value, ParseError> {
        match name.as_str() {
            "true" => return Ok(Value::Bool(true)),
            "false" => return Ok(Value::Bool(false)),
            "null" => return Ok(Value::Null),
            "inf" => return Ok(Value::Float(f64::INFINITY)),
            "nan" => return Ok(Value::Float(f64::NAN)),
            _ => {}
        }
        self.skip_ws();
        // Typed-array sugar: Array[NodePath("..")]([ ... ]) — the
        // bracketed part is a type annotation; the value is the
        // parenthesised array that follows.
        if self.peek() == Some('[') {
            self.skip_balanced('[', ']')?;
            self.skip_ws();
        }
        if self.peek() != Some('(') {
            return Ok(Value::EnumName(name));
        }
        self.bump();
        let mut args = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(')') {
                self.bump();
                break;
            }
            args.push(self.parse_value(depth + 1, values_seen)?);
            self.skip_ws();
            match self.bump() {
                Some(',') => {}
                Some(')') => break,
                other => {
                    return Err(self.err(format!(
                        "expected ',' or ')' in {name}(...), found {other:?}"
                    )))
                }
            }
        }
        constructor(&name, args, self.line)
    }

    fn skip_balanced(&mut self, open: char, close: char) -> Result<(), ParseError> {
        let mut depth = 0i64;
        let mut in_string = false;
        let mut escaped = false;
        while let Some(ch) = self.bump() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                c if c == open => depth += 1,
                c if c == close => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        Err(self.err(format!("unbalanced {open}{close} in type annotation")))
    }

    fn parse_string(&mut self) -> Result<String, ParseError> {
        // Caller has peeked the opening quote.
        self.bump();
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return Err(self.err("unterminated string")),
                Some('"') => return Ok(out),
                Some('\\') => match self.bump() {
                    None => return Err(self.err("unterminated escape in string")),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('0') => out.push('\0'),
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('\'') => out.push('\''),
                    Some('u') => {
                        let mut code: u32 = 0;
                        for _ in 0..4 {
                            let Some(c) = self.bump() else {
                                return Err(self.err("short \\u escape in string"));
                            };
                            let Some(d) = c.to_digit(16) else {
                                return Err(self.err(format!("bad hex digit {c:?} in \\u escape")));
                            };
                            code = code * 16 + d;
                        }
                        match char::from_u32(code) {
                            Some(c) => out.push(c),
                            None => {
                                return Err(self.err(format!("invalid unicode scalar {code:#x}")))
                            }
                        }
                    }
                    Some(other) => {
                        return Err(self.err(format!("unknown escape \\{other} in string")))
                    }
                },
                Some(c) => out.push(c),
            }
        }
    }

    fn parse_number(&mut self) -> Result<Value, ParseError> {
        let start = self.pos;
        if matches!(self.peek(), Some('-') | Some('+')) {
            self.pos += 1;
        }
        // `inf` / `nan` written after a sign.
        if matches!(self.peek(), Some(c) if c.is_alphabetic()) {
            let word = self.parse_identifier()?;
            return match word.as_str() {
                "inf" => Ok(Value::Float(
                    if self.chars[start] == '-' {
                        f64::NEG_INFINITY
                    } else {
                        f64::INFINITY
                    },
                )),
                "nan" => Ok(Value::Float(f64::NAN)),
                _ => Err(self.err(format!("unknown numeric literal {word:?}"))),
            };
        }
        let mut is_float = false;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.peek() == Some('.') {
            is_float = true;
            self.pos += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some('e') | Some('E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some('-') | Some('+')) {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        if text.is_empty() || text == "-" || text == "+" || text == "." {
            return Err(self.err(format!("malformed number at column {start}")));
        }
        if is_float {
            text
                .parse::<f64>()
                .map(Value::Float)
                .map_err(|_| self.err(format!("malformed float {text:?}")))
        } else {
            text
                .parse::<i64>()
                .map(Value::Int)
                .map_err(|_| self.err(format!("malformed integer {text:?}")))
        }
    }
}

/// A short description of a value for error messages: the
/// debug form truncated so a megabyte string cannot flood a
/// report (a proof log carried exactly that flood before this
/// bound existed).
fn describe(value: &Value) -> String {
    let full = format!("{value:?}");
    if full.chars().count() > 48 {
        let head: String = full.chars().take(48).collect();
        format!("{head}… ({} chars total)", full.chars().count())
    } else {
        full
    }
}

/// Decode standard base64 (with padding) — the written form
/// of large PackedByteArrays. Bounded: the input length caps
/// the output at 3/4 of it, and any non-alphabet byte is a
/// named error.
fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    fn sextet(b: u8) -> Result<u32, String> {
        match b {
            b'A'..=b'Z' => Ok((b - b'A') as u32),
            b'a'..=b'z' => Ok((b - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((b - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte 0x{b:02x}")),
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return Err(format!(
            "base64 length {} is not a positive multiple of 4",
            bytes.len()
        ));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks_exact(4) {
        let pad = chunk.iter().filter(|b| **b == b'=').count();
        if pad > 2 {
            return Err("base64 padding exceeds two bytes".to_string());
        }
        let mut acc: u32 = 0;
        for (i, b) in chunk.iter().enumerate() {
            let v = if *b == b'=' { 0 } else { sextet(*b)? };
            acc |= v << (18 - 6 * i);
        }
        out.push((acc >> 16) as u8);
        if pad < 2 {
            out.push((acc >> 8) as u8);
        }
        if pad < 1 {
            out.push(acc as u8);
        }
    }
    Ok(out)
}

/// Map a constructor call to its typed value. Unknown
/// constructors are a named parse error — the parser never
/// silently drops a shape it does not understand.
fn constructor(name: &str, args: Vec<Value>, line: usize) -> Result<Value, ParseError> {
    let err = |message: String| ParseError {
        line,
        message,
    };
    let nums = |args: &[Value], want: usize| -> Result<Vec<f64>, ParseError> {
        if args.len() != want {
            return Err(err(format!(
                "{name} takes {want} numeric arguments, found {}",
                args.len()
            )));
        }
        args.iter()
            .map(|a| {
                a.as_f64()
                    .ok_or_else(|| err(format!("{name} argument is not numeric: {a:?}")))
            })
            .collect()
    };
    let one_string = |args: &[Value]| -> Result<String, ParseError> {
        match args {
            [Value::Str(s)] => Ok(s.clone()),
            [Value::StringName(s)] => Ok(s.clone()),
            other => Err(err(format!(
                "{name} takes one string argument, found {} arguments",
                other.len()
            ))),
        }
    };
    let ints = |args: &[Value], want: usize| -> Result<Vec<i64>, ParseError> {
        if args.len() != want {
            return Err(err(format!(
                "{name} takes {want} integer arguments, found {}",
                args.len()
            )));
        }
        args.iter()
            .map(|a| match a {
                Value::Int(i) => Ok(*i),
                other => Err(err(format!("{name} argument is not an integer: {other:?}"))),
            })
            .collect()
    };
    match name {
        "Array" => match args.len() {
            // Array(...) wraps one array literal (the typed
            // form Array[T]([ ... ]) lands here too, the type
            // annotation already skipped by the caller).
            1 => match args.into_iter().next() {
                Some(Value::Array(items)) => Ok(Value::Array(items)),
                Some(other) => Ok(Value::Array(vec![other])),
                None => unreachable!(),
            },
            _ => Ok(Value::Array(args)),
        },
        "Dictionary" => match args.len() {
            // Dictionary[K, V]({ ... }): the argument is the
            // dictionary literal itself.
            1 => match args.into_iter().next() {
                Some(d @ Value::Dict(_)) => Ok(d),
                Some(other) => Err(err(format!(
                    "Dictionary argument is not a dictionary: {other:?}"
                ))),
                None => unreachable!(),
            },
            n => Err(err(format!(
                "Dictionary takes one dictionary argument, found {n}"
            ))),
        },
        "Vector2" => {
            let n = nums(&args, 2)?;
            Ok(Value::Vector2(Vec2 { x: n[0], y: n[1] }))
        }
        "Vector2i" => {
            let n = ints(&args, 2)?;
            Ok(Value::Vector2i([n[0], n[1]]))
        }
        "Vector3i" => {
            let n = ints(&args, 3)?;
            Ok(Value::Vector3i([n[0], n[1], n[2]]))
        }
        "Vector3" => {
            let n = nums(&args, 3)?;
            Ok(Value::Vector3([n[0], n[1], n[2]]))
        }
        "Vector4" => {
            let n = nums(&args, 4)?;
            Ok(Value::Vector4([n[0], n[1], n[2], n[3]]))
        }
        "Color" => {
            let n = nums(&args, 4)?;
            Ok(Value::Colour(Colour {
                r: n[0],
                g: n[1],
                b: n[2],
                a: n[3],
            }))
        }
        "Rect2" => {
            let n = nums(&args, 4)?;
            Ok(Value::Rect2 {
                pos: Vec2 { x: n[0], y: n[1] },
                size: Vec2 { x: n[2], y: n[3] },
            })
        }
        "Transform2D" => {
            let n = nums(&args, 6)?;
            Ok(Value::Transform2D([n[0], n[1], n[2], n[3], n[4], n[5]]))
        }
        "AABB" => {
            let n = nums(&args, 6)?;
            Ok(Value::Aabb([n[0], n[1], n[2], n[3], n[4], n[5]]))
        }
        "NodePath" => Ok(Value::NodePath(one_string(&args)?)),
        "ExtResource" => Ok(Value::ExtResource(one_string(&args)?)),
        "SubResource" => Ok(Value::SubResource(one_string(&args)?)),
        "PackedFloat32Array" | "PackedFloat64Array" | "PackedInt32Array" | "PackedInt64Array" => {
            let mut out = Vec::with_capacity(args.len());
            for a in &args {
                out.push(
                    a.as_f64()
                        .ok_or_else(|| err(format!("{name} element is not numeric: {a:?}")))?,
                );
            }
            Ok(Value::PackedFloat32Array(out))
        }
        "PackedByteArray" => {
            // Two written forms: a numeric element list, and a
            // single base64 string (the form Godot writes for
            // large arrays).
            if let [Value::Str(s)] = &args[..] {
                let bytes = base64_decode(s).map_err(err)?;
                return Ok(Value::PackedByteArray(bytes));
            }
            let mut out = Vec::with_capacity(args.len());
            for a in &args {
                match a {
                    Value::Int(i) if (0..=255).contains(i) => out.push(*i as u8),
                    other => {
                        return Err(err(format!(
                            "PackedByteArray element is not a byte: {}",
                            describe(other)
                        )))
                    }
                }
            }
            Ok(Value::PackedByteArray(out))
        }
        "PackedStringArray" => {
            let mut out = Vec::with_capacity(args.len());
            for a in &args {
                match a.as_str() {
                    Some(s) => out.push(s.to_string()),
                    None => {
                        return Err(err(format!(
                            "PackedStringArray element is not a string: {a:?}"
                        )))
                    }
                }
            }
            Ok(Value::PackedStringArray(out))
        }
        "PackedColorArray" => {
            // Two written forms exist in the wild: Color(...)
            // elements, and flat numeric components (four per
            // colour). Both are accepted, and may mix: a
            // numeric run flushes whenever a Color element
            // arrives or four components accumulate.
            let mut out = Vec::new();
            let mut pending: Vec<f64> = Vec::new();
            for a in &args {
                match a {
                    Value::Colour(c) => {
                        if !pending.is_empty() {
                            return Err(err(
                                "PackedColorArray mixes a partial numeric colour with Color elements"
                                    .to_string(),
                            ));
                        }
                        out.push(*c);
                    }
                    other => {
                        let v = other.as_f64().ok_or_else(|| {
                            err(format!("PackedColorArray element is not a Color: {other:?}"))
                        })?;
                        pending.push(v);
                        if pending.len() == 4 {
                            out.push(Colour {
                                r: pending[0],
                                g: pending[1],
                                b: pending[2],
                                a: pending[3],
                            });
                            pending.clear();
                        }
                    }
                }
            }
            if !pending.is_empty() {
                return Err(err(format!(
                    "PackedColorArray numeric form has {} trailing components (not a multiple of 4)",
                    pending.len()
                )));
            }
            Ok(Value::PackedColourArray(out))
        }
        "PackedVector2Array" | "PackedVector3Array" | "PackedVector4Array" => {
            // Kept as a flat float array: the runtime core does
            // not yet give packed vector arrays their own shape.
            let mut out = Vec::new();
            for a in &args {
                match a {
                    Value::Vector2(v) => {
                        out.push(v.x);
                        out.push(v.y);
                    }
                    Value::Vector3(v) => out.extend_from_slice(v),
                    Value::Vector4(v) => out.extend_from_slice(v),
                    // The flat numeric written form: components
                    // are already in array order.
                    other => match other.as_f64() {
                        Some(v) => out.push(v),
                        None => {
                            return Err(err(format!(
                                "{name} element is not a vector: {other:?}"
                            )))
                        }
                    },
                }
            }
            Ok(Value::PackedFloat32Array(out))
        }
        other => Err(err(format!("unknown constructor {other}(...)"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(text: &str) -> RawFile {
        match parse(text) {
            Ok(f) => f,
            Err(e) => panic!("expected parse success, got {e}"),
        }
    }

    #[test]
    fn parses_a_minimal_scene() {
        let file = parse_ok(
            "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node2D\"]\nposition = Vector2(1, 2)\n",
        );
        assert_eq!(file.kind, "gd_scene");
        assert_eq!(file.sections.len(), 2);
        let node = &file.sections[1];
        assert_eq!(node.kind, "node");
        assert_eq!(
            node.prop("position"),
            Some(&Value::Vector2(Vec2 { x: 1.0, y: 2.0 }))
        );
    }

    #[test]
    fn parses_multiline_animation_keys() {
        let text = "[gd_scene format=3]\n\n[sub_resource type=\"Animation\" id=\"Animation_a\"]\nlength = 1.0\ntracks/0/keys = {\n\"times\": PackedFloat32Array(0, 0.5),\n\"values\": [Vector2(0, 0), Vector2(3, 4)]\n}\n";
        let file = parse_ok(text);
        let sub = &file.sections[1];
        let keys = sub.prop("tracks/0/keys").expect("keys prop");
        assert_eq!(
            keys.dict_get("times"),
            Some(&Value::PackedFloat32Array(vec![0.0, 0.5]))
        );
    }

    #[test]
    fn parses_string_names_and_resource_refs() {
        let file = parse_ok(
            "[gd_scene format=3]\n\n[node name=\"P\" type=\"AnimationPlayer\"]\nautoplay = &\"idle\"\nlibraries/ = SubResource(\"AnimationLibrary_x\")\nscript = ExtResource(\"1_ab\")\n",
        );
        let node = &file.sections[1];
        assert_eq!(
            node.prop("autoplay"),
            Some(&Value::StringName("idle".to_string()))
        );
        assert_eq!(
            node.prop("libraries/"),
            Some(&Value::SubResource("AnimationLibrary_x".to_string()))
        );
    }

    #[test]
    fn parses_the_wild_constructor_forms() {
        // The forms the title corpus actually writes: typed
        // Dictionary, typed Array, Vector2i, and a
        // PackedColorArray written as flat components.
        let file = parse_ok(
            "[gd_scene format=3]\n\n[node name=\"R\" type=\"Control\"]\nparts = Dictionary[String, NodePath]({\n\"A\": NodePath(\"X\")\n})\ntex = Array[Texture2D]([ExtResource(\"4_fk\")])\ncell = Vector2i(3, -2)\ncols = PackedColorArray(1, 0.5, 0.25, 1, 0, 0, 0, 1)\n",
        );
        let node = &file.sections[1];
        let parts = node.prop("parts").expect("parts");
        assert_eq!(
            parts.dict_get("A"),
            Some(&Value::NodePath("X".to_string()))
        );
        assert_eq!(
            node.prop("tex"),
            Some(&Value::Array(vec![Value::ExtResource("4_fk".to_string())]))
        );
        assert_eq!(node.prop("cell"), Some(&Value::Vector2i([3, -2])));
        assert_eq!(
            node.prop("cols"),
            Some(&Value::PackedColourArray(vec![
                Colour {
                    r: 1.0,
                    g: 0.5,
                    b: 0.25,
                    a: 1.0
                },
                Colour {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0
                },
            ]))
        );
    }

    #[test]
    fn parses_base64_packed_byte_array() {
        // "hello" in base64, the written form for large arrays.
        let file = parse_ok(
            "[gd_scene format=3]\n\n[node name=\"R\" type=\"Node\"]\ndata = PackedByteArray(\"aGVsbG8=\")\n",
        );
        assert_eq!(
            file.sections[1].prop("data"),
            Some(&Value::PackedByteArray(b"hello".to_vec()))
        );
    }

    #[test]
    fn invalid_base64_is_refused() {
        let bad = "[gd_scene format=3]\n\n[node name=\"R\" type=\"Node\"]\ndata = PackedByteArray(\"aGVsbG8\")\n";
        assert!(parse(bad).is_err());
    }

    #[test]
    fn ragged_packed_color_components_are_refused() {
        let bad = "[gd_scene format=3]\n\n[node name=\"R\" type=\"Node\"]\ncols = PackedColorArray(1, 0.5, 0.25)\n";
        let err = parse(bad).unwrap_err();
        assert!(err.message.contains("PackedColorArray"), "{err:?}");
    }

    #[test]
    fn truncated_file_is_refused() {
        let bad = "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node2D\"]\nposition = Vector2(1,\n";
        assert!(parse(bad).is_err());
    }

    #[test]
    fn unbalanced_brackets_are_refused() {
        let bad = "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node2D\"]\nx = [1, 2\n";
        assert!(parse(bad).is_err());
    }

    #[test]
    fn unknown_constructor_is_refused_by_name() {
        let bad = "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node2D\"]\nx = Wobble(1)\n";
        let err = parse(bad).expect_err("must refuse");
        assert!(err.message.contains("Wobble"), "got: {}", err.message);
    }

    #[test]
    fn property_before_any_section_is_refused() {
        assert!(parse("x = 1\n").is_err());
    }
}
