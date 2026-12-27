//! Text scene (`.tscn`, format 2 and 3) parser.
//!
//! Sections, resource tables, node sections with property lines,
//! and `[connection]` sections, producing the unified
//! [`crate::scene::Scene`] model. Property values go through a
//! bounded text-Variant parser covering the constructor forms the
//! corpus uses; a value outside the grammar is a named error, not
//! a silent skip.

use crate::scene::{Connection, Node, ResRef, Scene, SubResource};
use crate::variant::Variant;
use std::collections::HashMap;

pub const VALUE_DEPTH_MAX: usize = 64;

struct Section {
    kind: String,
    attrs: Vec<(String, String)>, // raw attribute values (unquoted text kept raw)
    lines: Vec<String>,
}

const SECTION_KINDS: [&str; 8] = [
    "gd_scene",
    "gd_resource",
    "ext_resource",
    "sub_resource",
    "node",
    "connection",
    "editable",
    "resource",
];

fn split_sections(text: &str) -> Result<Vec<Section>, String> {
    let mut sections = Vec::new();
    let mut current: Option<Section> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim_end();
        let is_header = line.starts_with('[')
            && line.ends_with(']')
            && SECTION_KINDS.iter().any(|k| {
                line[1..].starts_with(k)
                    && (line.len() == k.len() + 2 || line.as_bytes()[k.len() + 1] == b' ')
            });
        if is_header {
            if let Some(s) = current.take() {
                sections.push(s);
            }
            let inner = &line[1..line.len() - 1];
            let mut parts = inner.splitn(2, ' ');
            let kind = parts.next().unwrap_or("").to_string();
            let rest = parts.next().unwrap_or("");
            let attrs = parse_attrs(rest)?;
            current = Some(Section {
                kind,
                attrs,
                lines: Vec::new(),
            });
        } else if let Some(s) = current.as_mut() {
            s.lines.push(line.to_string());
        } else if !line.trim().is_empty() {
            return Err(format!("content before the first section header: {line:?}"));
        }
    }
    if let Some(s) = current.take() {
        sections.push(s);
    }
    Ok(sections)
}

/// Parse `key=value key="quoted value" ...` attribute text. Values
/// are returned with quotes stripped (escapes resolved) when
/// quoted, raw otherwise.
fn parse_attrs(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' && bytes[i] != b' ' {
            i += 1;
        }
        let key = &text[key_start..i];
        if i >= bytes.len() || bytes[i] != b'=' {
            return Err(format!("attribute without '=' near {key:?}"));
        }
        i += 1;
        if i < bytes.len() && bytes[i] == b'"' {
            // Quoted value, possibly containing escaped quotes.
            let mut value = String::new();
            i += 1;
            loop {
                if i >= bytes.len() {
                    return Err("unterminated quoted attribute value".to_string());
                }
                match bytes[i] {
                    b'\\' if i + 1 < bytes.len() => {
                        match bytes[i + 1] {
                            b'n' => value.push('\n'),
                            b't' => value.push('\t'),
                            b'r' => value.push('\r'),
                            other => value.push(other as char),
                        }
                        i += 2;
                    }
                    b'"' => {
                        i += 1;
                        break;
                    }
                    _ => {
                        // UTF-8 safe: copy the full char.
                        let ch_len = utf8_len(bytes[i]);
                        value.push_str(&text[i..i + ch_len]);
                        i += ch_len;
                    }
                }
            }
            out.push((key.to_string(), value));
        } else {
            // Unquoted value: runs to the next space at bracket
            // depth 0 (instance=ExtResource( 1 ) contains spaces).
            let val_start = i;
            let mut depth = 0i32;
            let mut in_str = false;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' if in_str => i += 1,
                    b'"' => in_str = !in_str,
                    b'(' | b'[' | b'{' if !in_str => depth += 1,
                    b')' | b']' | b'}' if !in_str => depth -= 1,
                    b' ' if !in_str && depth <= 0 => break,
                    _ => {}
                }
                i += 1;
            }
            out.push((key.to_string(), text[val_start..i].to_string()));
        }
    }
    Ok(out)
}

fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >> 5 == 0b110 {
        2
    } else if b >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

fn attr<'a>(section: &'a Section, key: &str) -> Option<&'a str> {
    section
        .attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

// ---------------------------------------------------------------------
// Text Variant values
// ---------------------------------------------------------------------

struct ValueParser<'a> {
    text: &'a str,
    pos: usize,
    ext_ids: &'a HashMap<String, usize>,
    sub_ids: &'a HashMap<String, usize>,
}

impl<'a> ValueParser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }
    fn skip_ws(&mut self) {
        while self.pos < self.text.len() && self.text.as_bytes()[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }
    fn expect(&mut self, c: u8) -> Result<(), String> {
        self.skip_ws();
        if self.peek() == Some(c) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!(
                "expected '{}' at {:?}",
                c as char,
                &self.rest()[..self.rest().len().min(24)]
            ))
        }
    }
    fn ident(&mut self) -> Result<String, String> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.text.len() {
            let b = self.text.as_bytes()[self.pos];
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(format!(
                "expected an identifier at {:?}",
                &self.rest()[..self.rest().len().min(24)]
            ));
        }
        Ok(self.text[start..self.pos].to_string())
    }
    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            if self.pos >= self.text.len() {
                return Err("unterminated string literal".to_string());
            }
            let b = self.text.as_bytes()[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    let e = self
                        .text
                        .as_bytes()
                        .get(self.pos + 1)
                        .copied()
                        .ok_or("dangling escape")?;
                    let (ch, adv) = match e {
                        b'n' => ('\n', 2),
                        b't' => ('\t', 2),
                        b'r' => ('\r', 2),
                        b'"' => ('"', 2),
                        b'\\' => ('\\', 2),
                        b'u' => {
                            let hex = self
                                .text
                                .get(self.pos + 2..self.pos + 6)
                                .ok_or("short \\u escape")?;
                            let v = u32::from_str_radix(hex, 16)
                                .map_err(|_| "bad \\u escape".to_string())?;
                            let c = char::from_u32(v).ok_or("bad \\u codepoint")?;
                            (c, 6)
                        }
                        _ => return Err(format!("unknown escape \\{}", e as char)),
                    };
                    out.push(ch);
                    self.pos += adv;
                }
                _ => {
                    let len = utf8_len(b);
                    out.push_str(&self.text[self.pos..self.pos + len]);
                    self.pos += len;
                }
            }
        }
    }
    fn number(&mut self) -> Result<Variant, String> {
        self.skip_ws();
        let start = self.pos;
        if self.peek() == Some(b'-') || self.peek() == Some(b'+') {
            self.pos += 1;
        }
        let mut is_float = false;
        while let Some(b) = self.peek() {
            match b {
                b'0'..=b'9' => self.pos += 1,
                b'.' | b'e' | b'E' => {
                    is_float = true;
                    self.pos += 1;
                }
                b'-' | b'+' => self.pos += 1, // exponent sign
                _ => break,
            }
        }
        let tok = &self.text[start..self.pos];
        if tok.is_empty() || tok == "-" || tok == "+" {
            return Err(format!("expected a number at {tok:?}"));
        }
        if is_float {
            tok.parse::<f64>()
                .map(Variant::Float)
                .map_err(|_| format!("bad float literal {tok:?}"))
        } else {
            tok.parse::<i64>()
                .map(Variant::Int)
                .map_err(|_| format!("bad int literal {tok:?}"))
        }
    }
    /// Comma-separated values up to (not consuming) `close`.
    fn value_list(&mut self, close: u8, depth: usize) -> Result<Vec<Variant>, String> {
        let mut out = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(close) {
                return Ok(out);
            }
            out.push(self.value(depth + 1)?);
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
            } else if self.peek() == Some(close) {
                return Ok(out);
            } else {
                return Err(format!(
                    "expected ',' or '{}' at {:?}",
                    close as char,
                    &self.rest()[..self.rest().len().min(24)]
                ));
            }
        }
    }
    fn value(&mut self, depth: usize) -> Result<Variant, String> {
        if depth > VALUE_DEPTH_MAX {
            return Err("text variant nesting exceeds the depth bound".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'"') => Ok(Variant::Str(self.string()?)),
            Some(b'[') => {
                self.pos += 1;
                let items = self.value_list(b']', depth)?;
                self.expect(b']')?;
                Ok(Variant::Array(items))
            }
            Some(b'{') => {
                self.pos += 1;
                let mut pairs = Vec::new();
                loop {
                    self.skip_ws();
                    if self.peek() == Some(b'}') {
                        self.pos += 1;
                        break;
                    }
                    let key = self.value(depth + 1)?;
                    self.skip_ws();
                    if self.peek() == Some(b':') || self.peek() == Some(b'=') {
                        self.pos += 1;
                    } else {
                        return Err("expected ':' in dictionary literal".to_string());
                    }
                    let value = self.value(depth + 1)?;
                    pairs.push((key, value));
                    self.skip_ws();
                    if self.peek() == Some(b',') {
                        self.pos += 1;
                    }
                }
                Ok(Variant::Dict(pairs))
            }
            Some(b'-') | Some(b'+') | Some(b'0'..=b'9') => self.number(),
            Some(_) => {
                let name = self.ident()?;
                match name.as_str() {
                    "true" => Ok(Variant::Bool(true)),
                    "false" => Ok(Variant::Bool(false)),
                    "null" | "Nil" => Ok(Variant::Nil),
                    "inf" => Ok(Variant::Float(f64::INFINITY)),
                    "inf_neg" => Ok(Variant::Float(f64::NEG_INFINITY)),
                    "nan" => Ok(Variant::Float(f64::NAN)),
                    _ => {
                        // Constructor call: Name( args )
                        self.expect(b'(')?;
                        self.constructor(&name, depth)
                    }
                }
            }
            None => Err("unexpected end of value".to_string()),
        }
    }
    fn floats(&mut self, close: u8) -> Result<Vec<f64>, String> {
        let mut out = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(close) {
                self.pos += 1;
                return Ok(out);
            }
            match self.number()? {
                Variant::Float(f) => out.push(f),
                Variant::Int(i) => out.push(i as f64),
                other => return Err(format!("expected a number, got {}", other.render())),
            }
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
            }
        }
    }
    fn resource_id(&mut self) -> Result<String, String> {
        self.skip_ws();
        if self.peek() == Some(b'"') {
            self.string()
        } else {
            // Bare numeric id (Godot 3 form): read the digits.
            let start = self.pos;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() || b == b'-' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            Ok(self.text[start..self.pos].to_string())
        }
    }
    fn constructor(&mut self, name: &str, depth: usize) -> Result<Variant, String> {
        match name {
            "Vector2" => {
                let f = self.floats(b')')?;
                if f.len() != 2 {
                    return Err("Vector2 needs 2 components".to_string());
                }
                Ok(Variant::Vector2([f[0], f[1]]))
            }
            "Vector2i" => {
                let items = self.value_list(b')', depth)?;
                self.expect(b')')?;
                let v = ints2(&items, "Vector2i")?;
                Ok(Variant::Vector2i(v))
            }
            "Vector3" => {
                let f = self.floats(b')')?;
                if f.len() != 3 {
                    return Err("Vector3 needs 3 components".to_string());
                }
                Ok(Variant::Vector3([f[0], f[1], f[2]]))
            }
            "Vector3i" => {
                let items = self.value_list(b')', depth)?;
                self.expect(b')')?;
                let v = ints3(&items, "Vector3i")?;
                Ok(Variant::Vector3i(v))
            }
            "Vector4" => {
                let f = self.floats(b')')?;
                if f.len() != 4 {
                    return Err("Vector4 needs 4 components".to_string());
                }
                Ok(Variant::Vector4([f[0], f[1], f[2], f[3]]))
            }
            "Vector4i" => {
                let items = self.value_list(b')', depth)?;
                self.expect(b')')?;
                let v = ints4(&items, "Vector4i")?;
                Ok(Variant::Vector4i(v))
            }
            "Rect2" => {
                let f = self.floats(b')')?;
                if f.len() != 4 {
                    return Err("Rect2 needs 4 components".to_string());
                }
                Ok(Variant::Rect2([f[0], f[1], f[2], f[3]]))
            }
            "Rect2i" => {
                let items = self.value_list(b')', depth)?;
                self.expect(b')')?;
                let v = ints4(&items, "Rect2i")?;
                Ok(Variant::Rect2i(v))
            }
            "Plane" => {
                let f = self.floats(b')')?;
                if f.len() != 4 {
                    return Err("Plane needs 4 components".to_string());
                }
                Ok(Variant::Plane([f[0], f[1], f[2], f[3]]))
            }
            "Color" => {
                let f = self.floats(b')')?;
                if f.len() != 4 {
                    return Err("Color needs 4 components".to_string());
                }
                Ok(Variant::Color([f[0], f[1], f[2], f[3]]))
            }
            "Transform2D" => {
                let f = self.floats(b')')?;
                if f.len() != 6 {
                    return Err("Transform2D needs 6 components".to_string());
                }
                Ok(Variant::Transform2d([f[0], f[1], f[2], f[3], f[4], f[5]]))
            }
            "Basis" => {
                // Basis( Vector3, Vector3, Vector3 ) or 9 floats.
                self.skip_ws();
                if self.peek() == Some(b'V') {
                    let mut vals = Vec::new();
                    for _ in 0..3 {
                        match self.value(depth + 1)? {
                            Variant::Vector3(v) => vals.extend_from_slice(&v),
                            other => {
                                return Err(format!(
                                    "Basis axis is {}, not Vector3",
                                    other.render()
                                ));
                            }
                        }
                        self.skip_ws();
                        if self.peek() == Some(b',') {
                            self.pos += 1;
                        }
                    }
                    self.expect(b')')?;
                    let mut a = [0.0; 9];
                    a.copy_from_slice(&vals);
                    Ok(Variant::Basis(a))
                } else {
                    let f = self.floats(b')')?;
                    if f.len() != 9 {
                        return Err("Basis needs 9 components".to_string());
                    }
                    let mut a = [0.0; 9];
                    a.copy_from_slice(&f);
                    Ok(Variant::Basis(a))
                }
            }
            "Transform" | "Transform3D" => {
                // Transform( Basis, Vector3 ) or 12 floats.
                self.skip_ws();
                if self.peek() == Some(b'B') {
                    let basis = match self.value(depth + 1)? {
                        Variant::Basis(b) => b,
                        other => {
                            return Err(format!(
                                "Transform basis is {}, not Basis",
                                other.render()
                            ));
                        }
                    };
                    self.expect(b',')?;
                    let origin = match self.value(depth + 1)? {
                        Variant::Vector3(v) => v,
                        other => {
                            return Err(format!(
                                "Transform origin is {}, not Vector3",
                                other.render()
                            ));
                        }
                    };
                    self.expect(b')')?;
                    let mut a = [0.0; 12];
                    a[..9].copy_from_slice(&basis);
                    a[9..].copy_from_slice(&origin);
                    Ok(Variant::Transform3d(a))
                } else {
                    let f = self.floats(b')')?;
                    if f.len() != 12 {
                        return Err("Transform needs 12 components".to_string());
                    }
                    let mut a = [0.0; 12];
                    a.copy_from_slice(&f);
                    Ok(Variant::Transform3d(a))
                }
            }
            "AABB" => {
                let f = self.floats(b')')?;
                if f.len() != 6 {
                    return Err("AABB needs 6 components".to_string());
                }
                Ok(Variant::Aabb([f[0], f[1], f[2], f[3], f[4], f[5]]))
            }
            "Quat" | "Quaternion" => {
                let f = self.floats(b')')?;
                if f.len() != 4 {
                    return Err("Quat needs 4 components".to_string());
                }
                Ok(Variant::Quaternion([f[0], f[1], f[2], f[3]]))
            }
            "NodePath" => {
                let s = self.string()?;
                self.expect(b')')?;
                Ok(parse_node_path(&s))
            }
            "StringName" => {
                let s = self.string()?;
                self.expect(b')')?;
                Ok(Variant::StringName(s))
            }
            "ExtResource" => {
                let id = self.resource_id()?;
                self.expect(b')')?;
                let idx = self
                    .ext_ids
                    .get(&id)
                    .ok_or_else(|| format!("ExtResource id {id:?} not in the resource table"))?;
                Ok(Variant::ObjectExternalIndex(*idx))
            }
            "SubResource" => {
                let id = self.resource_id()?;
                self.expect(b')')?;
                let idx = self
                    .sub_ids
                    .get(&id)
                    .ok_or_else(|| format!("SubResource id {id:?} not in the resource table"))?;
                Ok(Variant::ObjectInternal(*idx))
            }
            "PoolByteArray" | "PackedByteArray" => {
                let items = self.value_list(b')', depth)?;
                self.expect(b')')?;
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    match it {
                        Variant::Int(i) => out.push(i as u8),
                        other => return Err(format!("byte array element is {}", other.render())),
                    }
                }
                Ok(Variant::PackedBytes(out))
            }
            "PoolIntArray" | "PackedInt32Array" => {
                let items = self.value_list(b')', depth)?;
                self.expect(b')')?;
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    match it {
                        Variant::Int(i) => out.push(i as i32),
                        other => return Err(format!("int array element is {}", other.render())),
                    }
                }
                Ok(Variant::PackedI32(out))
            }
            "PoolInt64Array" | "PackedInt64Array" => {
                let items = self.value_list(b')', depth)?;
                self.expect(b')')?;
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    match it {
                        Variant::Int(i) => out.push(i),
                        other => return Err(format!("int array element is {}", other.render())),
                    }
                }
                Ok(Variant::PackedI64(out))
            }
            "PoolRealArray" | "PackedFloat32Array" => {
                let f = self.floats(b')')?;
                Ok(Variant::PackedF32(f.iter().map(|x| *x as f32).collect()))
            }
            "PackedFloat64Array" => {
                let f = self.floats(b')')?;
                Ok(Variant::PackedF64(f))
            }
            "PoolStringArray" | "PackedStringArray" => {
                let items = self.value_list(b')', depth)?;
                self.expect(b')')?;
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    match it {
                        Variant::Str(s) => out.push(s),
                        other => return Err(format!("string array element is {}", other.render())),
                    }
                }
                Ok(Variant::PackedStrings(out))
            }
            "PoolVector2Array" | "PackedVector2Array" => {
                let f = self.floats(b')')?;
                if f.len() % 2 != 0 {
                    return Err("Vector2 array has an odd component count".to_string());
                }
                Ok(Variant::PackedV2(
                    f.as_chunks::<2>().0.iter().map(|c| [c[0], c[1]]).collect(),
                ))
            }
            "PoolVector3Array" | "PackedVector3Array" => {
                let f = self.floats(b')')?;
                if f.len() % 3 != 0 {
                    return Err(
                        "Vector3 array has a component count not divisible by 3".to_string()
                    );
                }
                Ok(Variant::PackedV3(
                    f.as_chunks::<3>()
                        .0
                        .iter()
                        .map(|c| [c[0], c[1], c[2]])
                        .collect(),
                ))
            }
            "PackedVector4Array" => {
                let f = self.floats(b')')?;
                if f.len() % 4 != 0 {
                    return Err(
                        "Vector4 array has a component count not divisible by 4".to_string()
                    );
                }
                Ok(Variant::PackedV4(
                    f.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| [c[0], c[1], c[2], c[3]])
                        .collect(),
                ))
            }
            "PoolColorArray" | "PackedColorArray" => {
                let f = self.floats(b')')?;
                if f.len() % 4 != 0 {
                    return Err("Color array has a component count not divisible by 4".to_string());
                }
                Ok(Variant::PackedColors(
                    f.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| [c[0], c[1], c[2], c[3]])
                        .collect(),
                ))
            }
            "RID" => {
                self.skip_ws();
                self.expect(b')')?;
                Ok(Variant::Rid(0))
            }
            other => Err(format!(
                "constructor {other}(...) is outside this parser's grammar"
            )),
        }
    }
}

fn ints2(items: &[Variant], what: &str) -> Result<[i64; 2], String> {
    if items.len() != 2 {
        return Err(format!("{what} needs 2 components"));
    }
    match (&items[0], &items[1]) {
        (Variant::Int(a), Variant::Int(b)) => Ok([*a, *b]),
        _ => Err(format!("{what} components are not ints")),
    }
}
fn ints3(items: &[Variant], what: &str) -> Result<[i64; 3], String> {
    if items.len() != 3 {
        return Err(format!("{what} needs 3 components"));
    }
    match (&items[0], &items[1], &items[2]) {
        (Variant::Int(a), Variant::Int(b), Variant::Int(c)) => Ok([*a, *b, *c]),
        _ => Err(format!("{what} components are not ints")),
    }
}
fn ints4(items: &[Variant], what: &str) -> Result<[i64; 4], String> {
    if items.len() != 4 {
        return Err(format!("{what} needs 4 components"));
    }
    match (&items[0], &items[1], &items[2], &items[3]) {
        (Variant::Int(a), Variant::Int(b), Variant::Int(c), Variant::Int(d)) => {
            Ok([*a, *b, *c, *d])
        }
        _ => Err(format!("{what} components are not ints")),
    }
}

/// Parse the text form of a NodePath: `A/B:prop:sub`, `/abs/path`,
/// or `.` — into names/subnames.
pub fn parse_node_path(s: &str) -> Variant {
    let absolute = s.starts_with('/');
    let body = s.strip_prefix('/').unwrap_or(s);
    let (path_part, sub_part) = match body.split_once(':') {
        Some((p, rest)) => (p, Some(rest)),
        None => (body, None),
    };
    let names: Vec<String> = if path_part.is_empty() {
        Vec::new()
    } else {
        path_part.split('/').map(|p| p.to_string()).collect()
    };
    let subnames: Vec<String> = match sub_part {
        Some(rest) => rest.split(':').map(|p| p.to_string()).collect(),
        None => Vec::new(),
    };
    Variant::NodePath {
        names,
        subnames,
        absolute,
    }
}

/// Parse a section's property lines. Values may span lines
/// (dictionaries/arrays written multi-line); lines are joined
/// until the value parser consumes a complete value.
fn parse_properties(
    lines: &[String],
    ext_ids: &HashMap<String, usize>,
    sub_ids: &HashMap<String, usize>,
) -> Result<Vec<(String, Variant)>, String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i].trim();
        i += 1;
        if line.is_empty() {
            continue;
        }
        let Some(eq) = find_key_split(line) else {
            return Err(format!("property line without ' = ': {line:?}"));
        };
        let key = line[..eq].trim().to_string();
        let mut text = line[eq + 1..].trim().to_string();
        // Join continuation lines until the value parses fully.
        loop {
            let mut parser = ValueParser {
                text: &text,
                pos: 0,
                ext_ids,
                sub_ids,
            };
            match parser.value(0) {
                Ok(v) => {
                    parser.skip_ws();
                    if parser.pos == text.len() {
                        out.push((key.clone(), v));
                        break;
                    }
                    // Trailing content: treat as incomplete and
                    // join more, unless no lines remain.
                    if i >= lines.len() {
                        return Err(format!(
                            "property {key:?} value has trailing content {:?}",
                            &text[parser.pos..]
                        ));
                    }
                    text.push('\n');
                    text.push_str(lines[i].trim());
                    i += 1;
                }
                Err(_) => {
                    if i >= lines.len() {
                        return Err(format!("property {key:?} value does not parse: {text:?}"));
                    }
                    text.push('\n');
                    text.push_str(lines[i].trim());
                    i += 1;
                }
            }
        }
    }
    Ok(out)
}

/// The split point of `key = value`: the first `=` that is not
/// inside a string and is surrounded by spaces (the writer's
/// form). Falls back to the first bare `=`.
fn find_key_split(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut in_str = false;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'=' if !in_str => {
                // Property keys never contain '='; the first one
                // outside a string is the split.
                return Some(i);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Parse a complete `.tscn` document into the unified model.
pub fn parse(text: &str, source_path: &str) -> Result<Scene, String> {
    let sections = split_sections(text)?;
    let mut ext_resources: Vec<(String, String)> = Vec::new();
    let mut ext_ids: HashMap<String, usize> = HashMap::new();
    let mut sub_resources: Vec<SubResource> = Vec::new();
    let mut sub_ids: HashMap<String, usize> = HashMap::new();
    let mut node_sections: Vec<&Section> = Vec::new();
    let mut connection_sections: Vec<&Section> = Vec::new();

    for section in &sections {
        match section.kind.as_str() {
            "gd_scene" | "gd_resource" => {}
            "ext_resource" => {
                let id = attr(section, "id").ok_or("ext_resource without id")?;
                let class = attr(section, "type").unwrap_or("").to_string();
                let path = attr(section, "path").unwrap_or("").to_string();
                ext_ids.insert(id.to_string(), ext_resources.len());
                ext_resources.push((class, path));
            }
            "sub_resource" => {
                let id = attr(section, "id").ok_or("sub_resource without id")?;
                let class = attr(section, "type").unwrap_or("").to_string();
                sub_ids.insert(id.to_string(), sub_resources.len());
                sub_resources.push(SubResource {
                    class,
                    properties: Vec::new(),
                });
            }
            "node" => node_sections.push(section),
            "connection" => connection_sections.push(section),
            "editable" => {}
            other => {
                return Err(format!("unknown section [{other}] in text scene"));
            }
        }
    }
    // Sub-resource properties (parsed after the tables exist so
    // nested SubResource references resolve).
    let mut sub_idx = 0usize;
    for section in &sections {
        if section.kind == "sub_resource" {
            sub_resources[sub_idx].properties =
                parse_properties(&section.lines, &ext_ids, &sub_ids)?;
            sub_idx += 1;
        }
    }

    // Nodes: file order is tree order; parent paths assemble the
    // tree.
    struct FlatNode {
        path: String,
        parent_path: String,
        node: Node,
    }
    let mut flat: Vec<FlatNode> = Vec::new();
    for section in node_sections {
        let name = attr(section, "name")
            .ok_or("node section without name")?
            .to_string();
        let class = attr(section, "type").map(|s| s.to_string());
        let instance = match attr(section, "instance") {
            Some(raw) => {
                // instance=ExtResource( 1 ) — parse through the
                // value grammar for a uniform reference.
                let mut p = ValueParser {
                    text: raw,
                    pos: 0,
                    ext_ids: &ext_ids,
                    sub_ids: &sub_ids,
                };
                match p.value(0)? {
                    Variant::ObjectExternalIndex(i) => Some(ResRef::Ext(i)),
                    Variant::ObjectInternal(i) => Some(ResRef::Sub(i)),
                    other => {
                        return Err(format!(
                            "node instance attribute is {}, not a resource reference",
                            other.render()
                        ));
                    }
                }
            }
            None => None,
        };
        let groups: Vec<String> = match attr(section, "groups") {
            Some(raw) => {
                let mut p = ValueParser {
                    text: raw,
                    pos: 0,
                    ext_ids: &ext_ids,
                    sub_ids: &sub_ids,
                };
                match p.value(0)? {
                    Variant::Array(items) => items
                        .iter()
                        .map(|v| {
                            v.as_str()
                                .map(|s| s.to_string())
                                .ok_or_else(|| "group name is not a string".to_string())
                        })
                        .collect::<Result<_, _>>()?,
                    _ => return Err("node groups attribute is not an array".to_string()),
                }
            }
            None => Vec::new(),
        };
        let properties = parse_properties(&section.lines, &ext_ids, &sub_ids)?;
        let parent = attr(section, "parent");
        let (path, parent_path) = match parent {
            None => (".".to_string(), String::new()),
            Some(".") => (name.clone(), ".".to_string()),
            Some(p) => (format!("{p}/{name}"), p.to_string()),
        };
        flat.push(FlatNode {
            path,
            parent_path,
            node: Node {
                name,
                class,
                instance,
                properties,
                groups,
                children: Vec::new(),
            },
        });
    }
    if !flat.iter().any(|f| f.path == ".") {
        return Err("text scene has no root node".to_string());
    }
    // Rootedness: a node belongs to the file's own tree when its
    // parent chain reaches the root through other records in this
    // file. Records whose chain passes into an instanced scene's
    // interior are detached (editable-instance edits), not errors.
    let mut rooted: Vec<bool> = vec![false; flat.len()];
    loop {
        let mut progress = false;
        for i in 0..flat.len() {
            if rooted[i] {
                continue;
            }
            let parent = flat[i].parent_path.as_str();
            let parent_rooted = parent.is_empty()
                || parent == "."
                || flat
                    .iter()
                    .zip(rooted.iter())
                    .any(|(f, r)| *r && f.path == parent);
            if parent_rooted {
                rooted[i] = true;
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    // Assemble the rooted tree by path, in file order.
    fn take_node(flat: &mut Vec<FlatNode>, path: &str) -> Option<Node> {
        let pos = flat.iter().position(|f| f.path == path)?;
        Some(flat.remove(pos).node)
    }
    fn build(flat: &mut Vec<FlatNode>, path: &str) -> Option<Node> {
        let mut node = take_node(flat, path)?;
        let child_paths: Vec<String> = flat
            .iter()
            .filter(|f| f.parent_path == path || (path == "." && f.parent_path == "."))
            .map(|f| f.path.clone())
            .collect();
        for cp in child_paths {
            if let Some(child) = build(flat, &cp) {
                node.children.push(child);
            }
        }
        Some(node)
    }
    let mut rooted_flat: Vec<FlatNode> = Vec::new();
    let mut detached: Vec<crate::scene::DetachedNode> = Vec::new();
    for (f, r) in flat.into_iter().zip(rooted.iter()) {
        if *r {
            rooted_flat.push(f);
        } else {
            detached.push(crate::scene::DetachedNode {
                parent_path: f.parent_path.clone(),
                node: f.node,
            });
        }
    }
    let root = build(&mut rooted_flat, ".").ok_or("text scene root assembly failed")?;
    if !rooted_flat.is_empty() {
        return Err(format!(
            "text scene has {} rooted node(s) the assembly did not place",
            rooted_flat.len()
        ));
    }

    let mut connections = Vec::new();
    for section in connection_sections {
        let signal = attr(section, "signal").unwrap_or("").to_string();
        let from = attr(section, "from").unwrap_or(".").to_string();
        let to = attr(section, "to").unwrap_or(".").to_string();
        let method = attr(section, "method").unwrap_or("").to_string();
        let flags = attr(section, "flags")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let binds = match attr(section, "binds") {
            Some(raw) => {
                let mut p = ValueParser {
                    text: raw,
                    pos: 0,
                    ext_ids: &ext_ids,
                    sub_ids: &sub_ids,
                };
                match p.value(0)? {
                    Variant::Array(items) => items,
                    _ => return Err("connection binds attribute is not an array".to_string()),
                }
            }
            None => Vec::new(),
        };
        connections.push(Connection {
            signal,
            from_path: from,
            to_path: to,
            method,
            flags,
            binds,
            unbinds: 0,
        });
    }

    Ok(Scene {
        source_path: source_path.to_string(),
        ext_resources,
        sub_resources,
        root,
        connections,
        detached,
    })
}

/// Parse a text resource (`.tres`): a `[gd_resource]` header, any
/// ext/sub resource tables, and one `[resource]` section whose
/// property lines are the resource's properties.
pub fn parse_resource(text: &str) -> Result<SubResource, String> {
    let sections = split_sections(text)?;
    let mut class = String::new();
    let mut ext_ids: HashMap<String, usize> = HashMap::new();
    let mut sub_ids: HashMap<String, usize> = HashMap::new();
    let mut sub_count = 0usize;
    let mut resource_lines: Option<&Vec<String>> = None;
    for section in &sections {
        match section.kind.as_str() {
            "gd_resource" => {
                class = attr(section, "type").unwrap_or("").to_string();
            }
            "ext_resource" => {
                let id = attr(section, "id").ok_or("ext_resource without id")?;
                ext_ids.insert(id.to_string(), ext_ids.len());
            }
            "sub_resource" => {
                let id = attr(section, "id").ok_or("sub_resource without id")?;
                sub_ids.insert(id.to_string(), sub_count);
                sub_count += 1;
            }
            "resource" => resource_lines = Some(&section.lines),
            other => {
                return Err(format!(
                    "section [{other}] does not belong in a text resource"
                ));
            }
        }
    }
    let lines = resource_lines.ok_or("text resource has no [resource] section")?;
    let properties = parse_properties(lines, &ext_ids, &sub_ids)?;
    Ok(SubResource { class, properties })
}
