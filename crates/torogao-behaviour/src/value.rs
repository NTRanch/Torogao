//! The typed value model shared by the blackboard, expressions, and
//! event cargo. Values are data: they parse from and serialise to a
//! canonical literal form (see DESIGN.md §5.2).

use crate::error::LoadError;
use std::fmt;

/// A blackboard / cargo value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Value>),
}

/// The declared type of a blackboard variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeTag {
    Any,
    Nil,
    Bool,
    Int,
    Float,
    Str,
    List,
}

impl Value {
    pub fn tag(&self) -> TypeTag {
        match self {
            Value::Nil => TypeTag::Nil,
            Value::Bool(_) => TypeTag::Bool,
            Value::Int(_) => TypeTag::Int,
            Value::Float(_) => TypeTag::Float,
            Value::Str(_) => TypeTag::Str,
            Value::List(_) => TypeTag::List,
        }
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            Value::Nil => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::List(l) => !l.is_empty(),
        }
    }

    /// Numeric view for cross Int/Float comparisons and arithmetic.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// Canonical literal form. Floats use Rust's shortest-round-trip
    /// formatting; `-0.0` is normalised to `0`; non-finite floats are
    /// refused at load/write time and never reach serialisation.
    pub fn to_literal(&self) -> String {
        match self {
            Value::Nil => "nil".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => format_float(*f),
            Value::Str(s) => quote_str(s),
            Value::List(items) => {
                let parts: Vec<String> = items.iter().map(Value::to_literal).collect();
                format!("[{}]", parts.join(", "))
            }
        }
    }
}

impl TypeTag {
    pub fn parse(s: &str) -> Option<TypeTag> {
        match s {
            "any" => Some(TypeTag::Any),
            "nil" => Some(TypeTag::Nil),
            "bool" => Some(TypeTag::Bool),
            "int" => Some(TypeTag::Int),
            "float" => Some(TypeTag::Float),
            "str" => Some(TypeTag::Str),
            "list" => Some(TypeTag::List),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            TypeTag::Any => "any",
            TypeTag::Nil => "nil",
            TypeTag::Bool => "bool",
            TypeTag::Int => "int",
            TypeTag::Float => "float",
            TypeTag::Str => "str",
            TypeTag::List => "list",
        }
    }

    /// Whether a value of tag `found` may be written to a slot
    /// declared as `self`.
    pub fn accepts(&self, found: TypeTag) -> bool {
        *self == TypeTag::Any || *self == found
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_literal())
    }
}

pub fn format_float(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

pub fn quote_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A cursor over a token slice for literal parsing.
pub struct LiteralParser<'a> {
    pub tokens: &'a [String],
    pub pos: usize,
    pub line: usize,
}

impl<'a> LiteralParser<'a> {
    pub fn new(tokens: &'a [String], line: usize) -> Self {
        LiteralParser {
            tokens,
            pos: 0,
            line,
        }
    }

    pub fn peek(&self) -> Option<&str> {
        self.tokens.get(self.pos).map(String::as_str)
    }

    pub fn take(&mut self) -> Option<String> {
        let t = self.tokens.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    pub fn expect(&mut self, want: &str) -> Result<(), LoadError> {
        match self.take() {
            Some(ref t) if t == want => Ok(()),
            other => Err(LoadError::Syntax {
                line: self.line,
                message: format!(
                    "expected `{want}`, found `{}`",
                    other.as_deref().unwrap_or("<eof>")
                ),
            }),
        }
    }

    pub fn at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    /// Parse one value literal from the token stream. Strings arrive
    /// as single tokens including their quotes (the tokeniser keeps
    /// quoted strings intact).
    pub fn parse_value(&mut self) -> Result<Value, LoadError> {
        let line = self.line;
        let tok = self.take().ok_or_else(|| LoadError::Syntax {
            line,
            message: "expected a value, found end of line".to_string(),
        })?;
        parse_value_token(&tok, self)
    }
}

fn parse_value_token(tok: &str, p: &mut LiteralParser<'_>) -> Result<Value, LoadError> {
    match tok {
        "nil" => Ok(Value::Nil),
        "true" => Ok(Value::Bool(true)),
        "false" => Ok(Value::Bool(false)),
        "[" => {
            let mut items = Vec::new();
            if p.peek() == Some("]") {
                p.take();
                return Ok(Value::List(items));
            }
            loop {
                let v = p.parse_value()?;
                items.push(v);
                let line = p.line;
                match p.take().as_deref() {
                    Some(",") => continue,
                    Some("]") => break,
                    other => {
                        return Err(LoadError::Syntax {
                            line,
                            message: format!(
                                "expected `,` or `]` in list, found `{}`",
                                other.unwrap_or("<eof>")
                            ),
                        });
                    }
                }
            }
            Ok(Value::List(items))
        }
        _ => {
            if tok.starts_with('"') {
                return parse_quoted(tok, p.line);
            }
            if let Ok(i) = tok.parse::<i64>() {
                return Ok(Value::Int(i));
            }
            if let Ok(f) = tok.parse::<f64>() {
                if !f.is_finite() {
                    return Err(LoadError::Syntax {
                        line: p.line,
                        message: format!("non-finite float literal `{tok}` is refused"),
                    });
                }
                return Ok(Value::Float(if f == 0.0 { 0.0 } else { f }));
            }
            Err(LoadError::Syntax {
                line: p.line,
                message: format!("unrecognised value literal `{tok}`"),
            })
        }
    }
}

fn parse_quoted(tok: &str, line: usize) -> Result<Value, LoadError> {
    // The tokeniser guarantees the token is a complete quoted string.
    let inner = tok
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .ok_or_else(|| LoadError::Syntax {
            line,
            message: format!("malformed string literal `{tok}`"),
        })?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                let code = u32::from_str_radix(&hex, 16).map_err(|_| LoadError::Syntax {
                    line,
                    message: format!("bad \\u escape in `{tok}`"),
                })?;
                let ch = char::from_u32(code).ok_or_else(|| LoadError::Syntax {
                    line,
                    message: format!("bad \\u codepoint in `{tok}`"),
                })?;
                out.push(ch);
            }
            _ => {
                return Err(LoadError::Syntax {
                    line,
                    message: format!("bad escape in string literal `{tok}`"),
                });
            }
        }
    }
    Ok(Value::Str(out))
}

/// Tokenise one format line: whitespace-separated, but quoted
/// strings stay single tokens (quotes retained), and `[` `]` `,`
/// are separate tokens.
pub fn tokenise(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '[' || c == ']' || c == ',' {
            out.push(c.to_string());
            chars.next();
            continue;
        }
        if c == '"' {
            let mut tok = String::new();
            tok.push(chars.next().unwrap_or('"'));
            let mut escaped = false;
            for c2 in chars.by_ref() {
                tok.push(c2);
                if escaped {
                    escaped = false;
                } else if c2 == '\\' {
                    escaped = true;
                } else if c2 == '"' {
                    break;
                }
            }
            out.push(tok);
            continue;
        }
        let mut tok = String::new();
        while let Some(&c2) = chars.peek() {
            if c2.is_whitespace() || c2 == '[' || c2 == ']' || c2 == ',' {
                break;
            }
            tok.push(c2);
            chars.next();
        }
        out.push(tok);
    }
    out
}

/// Split an expression source string into tokens: identifiers,
/// numbers, string literals, comparison operators, parentheses,
/// commas.
pub fn tokenise_expr(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '(' || c == ')' || c == ',' {
            out.push(c.to_string());
            i += 1;
            continue;
        }
        if c == '"' {
            let mut tok = String::new();
            tok.push(c);
            i += 1;
            let mut escaped = false;
            while i < chars.len() {
                let c2 = chars[i];
                tok.push(c2);
                i += 1;
                if escaped {
                    escaped = false;
                } else if c2 == '\\' {
                    escaped = true;
                } else if c2 == '"' {
                    break;
                }
            }
            out.push(tok);
            continue;
        }
        if c == '=' || c == '!' || c == '<' || c == '>' {
            let mut tok = String::new();
            tok.push(c);
            i += 1;
            if i < chars.len() && chars[i] == '=' {
                tok.push('=');
                i += 1;
            }
            out.push(tok);
            continue;
        }
        let mut tok = String::new();
        while i < chars.len() {
            let c2 = chars[i];
            if c2.is_whitespace() || matches!(c2, '(' | ')' | ',' | '=' | '!' | '<' | '>') {
                break;
            }
            tok.push(c2);
            i += 1;
        }
        out.push(tok);
    }
    out
}
