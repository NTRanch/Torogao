//! Shared tree-sitter plumbing for the two evaluators: node walking,
//! Python literal decoding (numbers, strings), and the format-spec
//! subset the f-string / str.format paths exercise.

use tree_sitter::Node;
use torogao_geofunc::program::Program;

use crate::value::{py_repr, py_str, PResult, Value};

pub fn children<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    // Named children, comments excluded: Python's ast has no comment
    // nodes, and tree-sitter surfaces comments inside containers
    // (dict displays, argument lists) where ast never sees them.
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|c| c.kind() != "comment")
        .collect()
}

pub fn all_children<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

pub fn field<'a>(node: Node<'a>, name: &str) -> Option<Node<'a>> {
    node.child_by_field_name(name)
}

pub fn text<'a>(prog: &'a Program, node: Node<'a>) -> &'a str {
    prog.text(node)
}

/// ast.walk order (breadth-first), self first.
pub fn walk_bfs<'a>(prog: &Program, root: Node<'a>) -> Vec<Node<'a>> {
    let mut out = Vec::new();
    let mut queue = vec![root];
    let mut head = 0;
    while head < queue.len() {
        let n = queue[head];
        head += 1;
        out.push(n);
        queue.extend(prog.children(n));
    }
    out
}

/// Depth-first pre-order (the evaluators' error paths don't depend on
/// order; used where a plain descendant scan is wanted).
pub fn walk_dfs<'a>(prog: &Program, root: Node<'a>) -> Vec<Node<'a>> {
    prog.walk(root)
}

pub fn is_call_to(prog: &Program, node: Node, name: &str) -> bool {
    if node.kind() != "call" {
        return false;
    }
    match field(node, "function") {
        Some(f) => f.kind() == "identifier" && text(prog, f) == name,
        None => false,
    }
}

pub fn parse_int_literal(s: &str) -> PResult<i64> {
    let t: String = s.chars().filter(|c| *c != '_').collect();
    let (sign, body) = if let Some(rest) = t.strip_prefix('-') {
        (-1i64, rest.to_string())
    } else if let Some(rest) = t.strip_prefix('+') {
        (1i64, rest.to_string())
    } else {
        (1i64, t.clone())
    };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i64::from_str_radix(h, 16)
    } else if let Some(o) = body.strip_prefix("0o").or_else(|| body.strip_prefix("0O")) {
        i64::from_str_radix(o, 8)
    } else if let Some(b) = body.strip_prefix("0b").or_else(|| body.strip_prefix("0B")) {
        i64::from_str_radix(b, 2)
    } else {
        body.parse::<i64>()
    };
    v.map(|x| x * sign).map_err(|_| format!("bad int literal {s}"))
}

pub fn parse_float_literal(s: &str) -> PResult<f64> {
    let t: String = s.chars().filter(|c| *c != '_').collect();
    t.parse::<f64>().map_err(|_| format!("bad float literal {s}"))
}

/// Split a string node's source into (prefix, quote, raw inner text).
fn split_string_literal(src: &str) -> PResult<(String, String, String)> {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i] as char).is_ascii_alphabetic() {
        i += 1;
    }
    let prefix = src[..i].to_lowercase();
    let rest = &src[i..];
    let quote = if rest.starts_with("\"\"\"") || rest.starts_with("'''") {
        rest[..3].to_string()
    } else if rest.starts_with('"') || rest.starts_with('\'') {
        rest[..1].to_string()
    } else {
        return Err(format!("bad string literal {src}"));
    };
    if !src.ends_with(&quote) || src.len() < i + 2 * quote.len() {
        return Err(format!("unterminated string literal {src}"));
    }
    let inner = &src[i + quote.len()..src.len() - quote.len()];
    Ok((prefix, quote, inner.to_string()))
}

pub fn decode_escapes(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let e = match chars.next() {
            Some(e) => e,
            None => {
                out.push('\\');
                break;
            }
        };
        match e {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'a' => out.push('\u{07}'),
            'b' => out.push('\u{08}'),
            'f' => out.push('\u{0c}'),
            'v' => out.push('\u{0b}'),
            '\\' => out.push('\\'),
            '\'' => out.push('\''),
            '"' => out.push('"'),
            '\n' => {}
            'x' => {
                let h: String = chars.by_ref().take(2).collect();
                if let Ok(n) = u32::from_str_radix(&h, 16) {
                    if let Some(c) = char::from_u32(n) {
                        out.push(c);
                    }
                } else {
                    out.push_str("\\x");
                    out.push_str(&h);
                }
            }
            'u' => {
                let h: String = chars.by_ref().take(4).collect();
                match u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => {
                        out.push_str("\\u");
                        out.push_str(&h);
                    }
                }
            }
            'U' => {
                let h: String = chars.by_ref().take(8).collect();
                match u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => {
                        out.push_str("\\U");
                        out.push_str(&h);
                    }
                }
            }
            '0'..='7' => {
                let mut digits = String::new();
                digits.push(e);
                for _ in 0..2 {
                    match chars.peek() {
                        Some(d) if ('0'..='7').contains(d) => {
                            digits.push(*d);
                            chars.next();
                        }
                        _ => break,
                    }
                }
                if let Ok(n) = u32::from_str_radix(&digits, 8) {
                    if let Some(c) = char::from_u32(n) {
                        out.push(c);
                    }
                }
            }
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

/// Decode a plain (non-f) string node to its value. Returns None when
/// the node is an f-string (carries interpolation children).
pub fn plain_string_value(prog: &Program, node: Node) -> PResult<Option<Value>> {
    if children(node).iter().any(|c| c.kind() == "interpolation") {
        return Ok(None);
    }
    let src = text(prog, node);
    let (prefix, _quote, inner) = split_string_literal(src)?;
    if prefix.contains('b') {
        let raw: Vec<u8> = if prefix.contains('r') {
            inner.as_bytes().to_vec()
        } else {
            decode_escapes(&inner).into_bytes()
        };
        return Ok(Some(Value::Bytes(raw)));
    }
    let val = if prefix.contains('r') {
        inner
    } else {
        decode_escapes(&inner)
    };
    Ok(Some(Value::Str(val)))
}



pub fn string_is_raw(prog: &Program, node: Node) -> bool {
    let src = text(prog, node);
    let mut prefix = String::new();
    for c in src.chars() {
        if c.is_ascii_alphabetic() {
            prefix.push(c);
        } else {
            break;
        }
    }
    prefix.to_lowercase().contains('r')
}

/// The raw content segment of an f-string between interpolations:
/// string_content node text with escapes decoded (unless raw).
pub fn fstring_content(prog: &Program, node: Node, raw: bool) -> String {
    let t = text(prog, node);
    if raw {
        t.to_string()
    } else {
        decode_escapes(t)
    }
}

/// Slice node -> [start, stop, step] expression nodes (None = omitted).
pub fn slice_parts<'a>(prog: &Program, node: Node<'a>) -> Vec<Option<Node<'a>>> {
    let mut parts: Vec<Option<Node<'a>>> = vec![None];
    for child in all_children(node) {
        if child.is_named() {
            let last = parts.len() - 1;
            parts[last] = Some(child);
        } else if prog.text(child) == ":" {
            parts.push(None);
        }
    }
    parts
}

/// Apply a slice to a sequence value with Python index arithmetic.
pub fn apply_slice(
    seq: &Value,
    start: Option<&Value>,
    stop: Option<&Value>,
    step: Option<&Value>,
) -> PResult<Value> {
    let step_i = match step {
        Some(v) => v.as_i64().ok_or("slice step must be an int")?,
        None => 1,
    };
    if step_i == 0 {
        return Err("slice step cannot be zero".to_string());
    }
    let items: Vec<Value> = match seq {
        Value::List(v) | Value::Tuple(v) => v.clone(),
        Value::Str(s) => s.chars().map(|c| Value::Str(c.to_string())).collect(),
        _ => return Err(format!("{} is not sliceable", seq.py_type())),
    };
    let n = items.len() as i64;
    let norm = |v: Option<&Value>, default_pos: i64, default_neg: i64| -> PResult<i64> {
        match v {
            None => Ok(if step_i > 0 { default_pos } else { default_neg }),
            Some(x) => {
                let mut i = x.as_i64().ok_or("slice index must be an int")?;
                if i < 0 {
                    i += n;
                }
                Ok(i)
            }
        }
    };
    let mut idxs: Vec<usize> = Vec::new();
    if step_i > 0 {
        let lo = norm(start, 0, 0)?.clamp(0, n);
        let hi = norm(stop, n, n)?.clamp(0, n);
        let mut i = lo;
        while i < hi {
            idxs.push(i as usize);
            i += step_i;
        }
    } else {
        let hi = norm(start, n - 1, n - 1)?.clamp(-1, n - 1);
        let lo = norm(stop, -1, -1)?.clamp(-1, n - 1);
        let mut i = hi;
        while i > lo {
            idxs.push(i as usize);
            i += step_i;
        }
    }
    match seq {
        Value::Str(_) => {
            let s: String = idxs
                .iter()
                .map(|&i| match &items[i] {
                    Value::Str(c) => c.clone(),
                    _ => String::new(),
                })
                .collect();
            Ok(Value::Str(s))
        }
        Value::Tuple(_) => Ok(Value::Tuple(idxs.iter().map(|&i| items[i].clone()).collect())),
        _ => Ok(Value::List(idxs.iter().map(|&i| items[i].clone()).collect())),
    }
}

/// Index a sequence/dict with a single key (no slice).
pub fn apply_index(seq: &Value, key: &Value) -> PResult<Value> {
    match seq {
        Value::Dict(_) => seq
            .dict_get(key)
            .cloned()
            .ok_or_else(|| format!("KeyError: {}", py_repr(key))),
        Value::List(v) | Value::Tuple(v) => {
            let i = key.as_i64().ok_or("index must be an int")?;
            let n = v.len() as i64;
            let j = if i < 0 { i + n } else { i };
            if j < 0 || j >= n {
                return Err("index out of range".to_string());
            }
            Ok(v[j as usize].clone())
        }
        Value::Str(s) => {
            let i = key.as_i64().ok_or("string index must be an int")?;
            let chars: Vec<char> = s.chars().collect();
            let n = chars.len() as i64;
            let j = if i < 0 { i + n } else { i };
            if j < 0 || j >= n {
                return Err("string index out of range".to_string());
            }
            Ok(Value::Str(chars[j as usize].to_string()))
        }
        _ => Err(format!("{} is not subscriptable", seq.py_type())),
    }
}

/// Python's format(value, spec) for the subset the corpus exercises:
/// [[fill]align][sign][#][0][width][,][.prec][type] with types s,d,f,e,g,%.
pub fn py_format(v: &Value, spec: &str) -> PResult<String> {
    if spec.is_empty() {
        return Ok(py_str(v));
    }
    let chars: Vec<char> = spec.chars().collect();
    let mut i = 0usize;
    let mut fill = ' ';
    let mut align: Option<char> = None;
    if chars.len() >= 2 && matches!(chars[1], '<' | '>' | '^' | '=') {
        fill = chars[0];
        align = Some(chars[1]);
        i = 2;
    } else if !chars.is_empty() && matches!(chars[0], '<' | '>' | '^' | '=') {
        align = Some(chars[0]);
        i = 1;
    }
    let mut sign = '-';
    if i < chars.len() && matches!(chars[i], '+' | '-' | ' ') {
        sign = chars[i];
        i += 1;
    }
    let mut alt = false;
    if i < chars.len() && chars[i] == '#' {
        alt = true;
        i += 1;
    }
    let mut zero = false;
    if i < chars.len() && chars[i] == '0' {
        zero = true;
        i += 1;
    }
    let mut width_s = String::new();
    while i < chars.len() && chars[i].is_ascii_digit() {
        width_s.push(chars[i]);
        i += 1;
    }
    let width: usize = width_s.parse().unwrap_or(0);
    let mut grouping = false;
    if i < chars.len() && (chars[i] == ',' || chars[i] == '_') {
        grouping = true;
        i += 1;
    }
    let mut prec: Option<usize> = None;
    if i < chars.len() && chars[i] == '.' {
        i += 1;
        let mut p = String::new();
        while i < chars.len() && chars[i].is_ascii_digit() {
            p.push(chars[i]);
            i += 1;
        }
        prec = Some(p.parse().unwrap_or(0));
    }
    let typ = if i < chars.len() { Some(chars[i]) } else { None };

    let is_num = matches!(v, Value::Int(_) | Value::Float(_));
    let body: String = match (v, typ) {
        (Value::Str(s), _) => {
            
            match prec {
                Some(p) => s.chars().take(p).collect::<String>(),
                None => s.clone(),
            }
        }
        (Value::Int(n), Some('d') | None) | (Value::Int(n), Some('b')) => {
            let mag = if typ == Some('b') {
                format!("{:b}", n.unsigned_abs())
            } else {
                n.unsigned_abs().to_string()
            };
            let mag = if grouping { group_digits(&mag) } else { mag };
            let prefix = if alt && typ == Some('b') { "0b" } else { "" };
            let sign_s = if *n < 0 {
                "-"
            } else if sign == '+' {
                "+"
            } else if sign == ' ' {
                " "
            } else {
                ""
            };
            format!("{sign_s}{prefix}{mag}")
        }
        (Value::Int(n), Some('x')) => format!("{:x}", n),
        (Value::Int(n), Some('X')) => format!("{:X}", n),
        (Value::Int(n), Some('o')) => format!("{:o}", n),
        (Value::Int(n), Some('c')) => {
            char::from_u32(*n as u32).unwrap_or('\u{fffd}').to_string()
        }
        (_, Some('f')) | (_, Some('F')) => {
            let x = v.as_f64().ok_or("not a number")?;
            let p = prec.unwrap_or(6);
            let s = format!("{:.*}", p, x.abs());
            let s = if grouping { group_float_int(&s) } else { s };
            with_sign(x, sign, s)
        }
        (_, Some('e')) | (_, Some('E')) => {
            let x = v.as_f64().ok_or("not a number")?;
            let p = prec.unwrap_or(6);
            let s = format!("{:.*e}", p, x.abs());
            let s = if typ == Some('E') { s.to_uppercase() } else { s };
            with_sign(x, sign, s)
        }
        (_, Some('g')) | (_, Some('G')) | (_, None) if is_num => {
            let x = v.as_f64().ok_or("not a number")?;
            let p = prec.unwrap_or(6).max(1);
            let s = format_g(x.abs(), p, alt);
            let s = if typ == Some('G') { s.to_uppercase() } else { s };
            with_sign(x, sign, s)
        }
        (_, Some('%')) => {
            let x = v.as_f64().ok_or("not a number")? * 100.0;
            let p = prec.unwrap_or(6);
            let s = format!("{:.*}", p, x.abs());
            format!("{}%", with_sign(x, sign, s))
        }
        (_, Some('s')) => py_str(v),
        _ => py_str(v),
    };

    let align = align.unwrap_or(if is_num { '>' } else { '<' });
    if body.chars().count() >= width {
        return Ok(body);
    }
    let pad = width - body.chars().count();
    if zero && is_num && align == '>' {
        // zero padding goes after any sign
        let (head, tail) = if let Some(rest) = body.strip_prefix('-') {
            ("-", rest)
        } else if let Some(rest) = body.strip_prefix('+') {
            ("+", rest)
        } else if let Some(rest) = body.strip_prefix(' ') {
            (" ", rest)
        } else {
            ("", body.as_str())
        };
        return Ok(format!("{}{}{}", head, "0".repeat(pad), tail));
    }
    let f: String = std::iter::repeat_n(fill, pad).collect();
    Ok(match align {
        '<' => format!("{}{}", body, f),
        '^' => {
            let left = pad / 2;
            let right = pad - left;
            format!(
                "{}{}{}",
                std::iter::repeat_n(fill, left).collect::<String>(),
                body,
                std::iter::repeat_n(fill, right).collect::<String>()
            )
        }
        _ => format!("{}{}", f, body),
    })
}

fn with_sign(x: f64, sign: char, mag: String) -> String {
    if x < 0.0 || x.is_sign_negative() {
        format!("-{mag}")
    } else if sign == '+' {
        format!("+{mag}")
    } else if sign == ' ' {
        format!(" {mag}")
    } else {
        mag
    }
}

fn group_digits(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.chars().rev().collect()
}

fn group_float_int(s: &str) -> String {
    match s.split_once('.') {
        Some((a, b)) => format!("{}.{}", group_digits(a), b),
        None => group_digits(s),
    }
}

/// Python %g-style formatting (shortest of fixed/scientific at prec
/// significant digits), trailing zeros stripped unless alt (#).
pub fn format_g(x: f64, prec: usize, alt: bool) -> String {
    if x == 0.0 {
        return if alt {
            format!("0.{}", "0".repeat(prec - 1))
        } else {
            "0".to_string()
        };
    }
    let exp = x.log10().floor() as i32;
    if exp < -4 || exp >= prec as i32 {
        let s = format!("{:.*e}", prec - 1, x);
        let (mant, e) = s.split_once('e').unwrap();
        let mant = if alt {
            if mant.contains('.') { mant.to_string() } else { format!("{mant}.") }
        } else {
            strip_zeros(mant)
        };
        let ev: i32 = e.parse().unwrap_or(0);
        format!("{}e{}{:02}", mant, if ev < 0 { "-" } else { "+" }, ev.abs())
    } else {
        let decimals = (prec as i32 - 1 - exp).max(0) as usize;
        let s = format!("{:.*}", decimals, x);
        if alt {
            s
        } else {
            strip_zeros(&s)
        }
    }
}

fn strip_zeros(s: &str) -> String {
    if s.contains('.') {
        let t = s.trim_end_matches('0');
        t.trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

/// str.format(): the subset the conformance texts use — {}, {0},
/// {name}, with !r/!s/!a and :spec (no nested fields in specs).
pub fn py_str_format(template: &str, args: &[Value], kw: &[(String, Value)]) -> PResult<String> {
    let mut out = String::new();
    let mut auto = 0usize;
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                if chars.peek() == Some(&'{') {
                    chars.next();
                    out.push('{');
                    continue;
                }
                let mut field = String::new();
                let mut depth = 0i32;
                for c2 in chars.by_ref() {
                    if c2 == '{' {
                        depth += 1;
                        field.push(c2);
                    } else if c2 == '}' {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                        field.push(c2);
                    } else {
                        field.push(c2);
                    }
                }
                // split field into name / !conv / :spec (spec may hold {})
                let (head, spec) = match field.find(':') {
                    Some(p) => (field[..p].to_string(), Some(field[p + 1..].to_string())),
                    None => (field.clone(), None),
                };
                let (name, conv) = match head.find('!') {
                    Some(p) => (head[..p].to_string(), Some(head[p + 1..].to_string())),
                    None => (head, None),
                };
                // attribute/index suffixes are not part of the corpus'
                // format use; a bare name or index is.
                let value = if name.is_empty() {
                    let v = args.get(auto).ok_or("format index out of range")?;
                    auto += 1;
                    v.clone()
                } else if let Ok(idx) = name.parse::<usize>() {
                    args.get(idx).ok_or("format index out of range")?.clone()
                } else {
                    kw.iter()
                        .find(|(k, _)| *k == name)
                        .map(|(_, v)| v.clone())
                        .ok_or_else(|| format!("format key {name} missing"))?
                };
                let spec_str = match &spec {
                    Some(s) if s.contains('{') => py_str_format(s, args, kw)?,
                    Some(s) => s.clone(),
                    None => String::new(),
                };
                let rendered = match conv.as_deref() {
                    Some("r") => py_repr(&value),
                    Some("s") => py_str(&value),
                    Some("a") => ascii_repr(&value),
                    _ => py_format(&value, &spec_str)?,
                };
                if conv.is_some() && spec.is_some() {
                    out.push_str(&py_format(&Value::Str(rendered), &spec_str)?);
                } else {
                    out.push_str(&rendered);
                }
            }
            '}' => {
                if chars.peek() == Some(&'}') {
                    chars.next();
                    out.push('}');
                } else {
                    return Err("single '}' in format string".to_string());
                }
            }
            c => out.push(c),
        }
    }
    Ok(out)
}

fn ascii_repr(v: &Value) -> String {
    let r = py_repr(v);
    let mut out = String::new();
    for c in r.chars() {
        if (c as u32) < 0x7f {
            out.push(c);
        } else {
            let n = c as u32;
            if n <= 0xff {
                out.push_str(&format!("\\x{:02x}", n));
            } else if n <= 0xffff {
                out.push_str(&format!("\\u{:04x}", n));
            } else {
                out.push_str(&format!("\\U{:08x}", n));
            }
        }
    }
    out
}

