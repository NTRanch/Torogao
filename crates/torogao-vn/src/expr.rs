//! The bounded expression language: the subset of Python
//! expression forms the corpus census found inside Ren'Py
//! scripts' `$` lines, conditions, and defaults — and nothing
//! else. Values are Tier 1 only (no floats). Parsing refuses
//! anything outside the grammar by name; evaluation refuses type
//! errors by name. There is no attribute access except the
//! `persistent.<name>` store path, no method calls, and exactly
//! one callable form: `len(x)`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// A Tier-1 value: the only shapes sim state may hold.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    /// Python `None`.
    Null,
    /// A boolean.
    Bool(bool),
    /// An integer (the only numeric shape; floats are refused).
    Int(i64),
    /// A string.
    Str(String),
    /// A list of values.
    List(Vec<Value>),
    /// A string-keyed dict.
    Dict(BTreeMap<String, Value>),
    /// An opaque presentation object (a transition, a
    /// transform, a UI object): a value the script carries
    /// into presentation positions but never computes on.
    /// The payload is the source text of its definition.
    /// Arithmetic, indexing, and `len()` on it refuse by
    /// type; equality compares the source text.
    Opaque(String),
}

impl Value {
    /// Python truthiness: None, False, 0, and empty containers
    /// are falsy; everything else is truthy.
    #[must_use]
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Str(s) => !s.is_empty(),
            Value::List(l) => !l.is_empty(),
            Value::Dict(d) => !d.is_empty(),
            Value::Opaque(_) => true,
        }
    }

    /// The display form used by text interpolation: Python's
    /// `str()` for the shapes this language holds (True/False
    /// capitalised, None as `None`).
    #[must_use]
    pub fn display(&self) -> String {
        match self {
            Value::Null => "None".to_string(),
            Value::Bool(b) => {
                if *b {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            Value::Int(i) => i.to_string(),
            Value::Str(s) => s.clone(),
            Value::List(l) => {
                let parts: Vec<String> = l.iter().map(|v| v.repr()).collect();
                format!("[{}]", parts.join(", "))
            }
            Value::Dict(d) => {
                let parts: Vec<String> = d
                    .iter()
                    .map(|(k, v)| format!("{}: {}", Value::Str(k.clone()).repr(), v.repr()))
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
            Value::Opaque(text) => text.clone(),
        }
    }

    /// The repr form (strings quoted) used inside containers.
    fn repr(&self) -> String {
        match self {
            Value::Str(s) => format!("'{s}'"),
            other => other.display(),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display())
    }
}

/// Binary operators of the bounded grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `//`
    DivFloor,
    /// `%`
    Rem,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `in`
    In,
    /// `not in`
    NotIn,
    /// `and`
    And,
    /// `or`
    Or,
}

/// Unary operators of the bounded grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnOp {
    /// `not`
    Not,
    /// `-`
    Neg,
}

/// A bounded expression. Names are store paths: a plain name
/// reads the variable store; `persistent.<name>` (the only
/// dotted form the grammar admits) reads the persistent store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expr {
    /// A literal value.
    Lit(Value),
    /// A store read: `name` or `persistent.name`.
    Name(String),
    /// Indexing: `base[index]`.
    Index {
        /// The indexed value.
        base: Box<Expr>,
        /// The index.
        index: Box<Expr>,
    },
    /// A binary operation.
    Bin {
        /// The operator.
        op: BinOp,
        /// Left operand.
        lhs: Box<Expr>,
        /// Right operand.
        rhs: Box<Expr>,
    },
    /// A unary operation.
    Un {
        /// The operator.
        op: UnOp,
        /// The operand.
        arg: Box<Expr>,
    },
    /// `len(x)` — the one callable form.
    Len(Box<Expr>),
    /// A string method: `.strip()`, `.lower()`, `.upper()`
    /// (zero arguments — the input-handling methods the census
    /// found around `renpy.input`), or `.replace(a, b)` (the
    /// chained-replace shape the census found in the title's
    /// own string functions). Names and arities are validated
    /// at parse time against exactly those four.
    StrMethod {
        /// The string expression.
        base: Box<Expr>,
        /// `strip`, `lower`, `upper`, or `replace`.
        method: String,
        /// Method arguments (empty except for `replace`,
        /// which takes exactly two).
        args: Vec<Expr>,
    },
    /// A slice: `base[lo:hi]`, either bound optional.
    Slice {
        /// The sliced value (string or list).
        base: Box<Expr>,
        /// Lower bound expression, if written.
        lo: Option<Box<Expr>>,
        /// Upper bound expression, if written.
        hi: Option<Box<Expr>>,
    },
    /// `renpy.variant("name")`: the platform-variant
    /// predicate. This runtime presents as the PC build:
    /// true only for `"pc"`.
    Variant(String),
}

/// Why an expression was refused, at parse or at run time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprError(pub String);

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExprError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ExprError> {
    Err(ExprError(msg.into()))
}

/// The two stores an expression reads from.
pub struct Stores<'a> {
    /// The variable store (defaults + `$` assignments).
    pub vars: &'a BTreeMap<String, Value>,
    /// The persistent store (`persistent.<name>`).
    pub persistent: &'a BTreeMap<String, Value>,
    /// Character id → display-name template. Text
    /// interpolation of a character id (`[mikmc]`) yields
    /// the character's name, itself interpolated — the
    /// Ren'Py rule that a character's string form is its
    /// (dynamic) name. Consulted by [`interpolate`] only;
    /// a character id in a real expression still refuses.
    pub characters: &'a BTreeMap<String, String>,
}

/// An empty character map for contexts without a script.
pub static NO_CHARACTERS: BTreeMap<String, String> = BTreeMap::new();

impl Expr {
    /// Evaluates the expression against the stores.
    ///
    /// # Errors
    ///
    /// Returns a named refusal for an unknown name, a bad index,
    /// or a type error — never a panic, never a guessed value.
    pub fn eval(&self, stores: &Stores<'_>) -> Result<Value, ExprError> {
        match self {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Name(path) => {
                if let Some(rest) = path.strip_prefix("persistent.") {
                    // Ren'Py semantics: an unset persistent
                    // field reads as None, never an error.
                    Ok(stores.persistent.get(rest).cloned().unwrap_or(Value::Null))
                } else {
                    stores
                        .vars
                        .get(path)
                        .cloned()
                        .ok_or_else(|| ExprError(format!("unknown name '{path}'")))
                }
            }
            Expr::Index { base, index } => {
                let base = base.eval(stores)?;
                let index = index.eval(stores)?;
                index_into(&base, &index)
            }
            Expr::StrMethod { base, method, args } => {
                let base = base.eval(stores)?;
                let Value::Str(text) = base else {
                    return err(format!(".{method}() on {}", type_name(&base)));
                };
                Ok(Value::Str(match method.as_str() {
                    "strip" => text.trim().to_string(),
                    "lower" => text.to_lowercase(),
                    "upper" => text.to_uppercase(),
                    "replace" => {
                        let mut values = Vec::with_capacity(args.len());
                        for arg in args {
                            match arg.eval(stores)? {
                                Value::Str(v) => values.push(v),
                                other => {
                                    return err(format!(
                                        ".replace() argument is {}",
                                        type_name(&other)
                                    ));
                                }
                            }
                        }
                        if values.len() != 2 {
                            return err(".replace() takes exactly two arguments");
                        }
                        text.replace(&values[0], &values[1])
                    }
                    _ => return err(format!("unknown string method '{method}'")),
                }))
            }
            Expr::Slice { base, lo, hi } => {
                let base = base.eval(stores)?;
                let bound = |e: &Option<Box<Expr>>| -> Result<Option<i64>, ExprError> {
                    match e {
                        Some(e) => match e.eval(stores)? {
                            Value::Int(n) => Ok(Some(n)),
                            other => err(format!("slice bound is {}", type_name(&other))),
                        },
                        None => Ok(None),
                    }
                };
                slice_value(&base, bound(lo)?, bound(hi)?)
            }
            Expr::Variant(name) => Ok(Value::Bool(name == "pc")),
            Expr::Len(arg) => match arg.eval(stores)? {
                Value::Str(s) => Ok(Value::Int(s.chars().count() as i64)),
                Value::List(l) => Ok(Value::Int(l.len() as i64)),
                Value::Dict(d) => Ok(Value::Int(d.len() as i64)),
                other => err(format!("len() of {}", type_name(&other))),
            },
            Expr::Un { op, arg } => {
                let v = arg.eval(stores)?;
                match op {
                    UnOp::Not => Ok(Value::Bool(!v.truthy())),
                    UnOp::Neg => match v {
                        Value::Int(i) => Ok(Value::Int(-i)),
                        other => err(format!("unary - on {}", type_name(&other))),
                    },
                }
            }
            Expr::Bin { op, lhs, rhs } => {
                match op {
                    BinOp::And => {
                        let l = lhs.eval(stores)?;
                        if !l.truthy() {
                            return Ok(l);
                        }
                        return rhs.eval(stores);
                    }
                    BinOp::Or => {
                        let l = lhs.eval(stores)?;
                        if l.truthy() {
                            return Ok(l);
                        }
                        return rhs.eval(stores);
                    }
                    _ => {}
                }
                let l = lhs.eval(stores)?;
                let r = rhs.eval(stores)?;
                eval_bin(*op, &l, &r)
            }
        }
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "None",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Str(_) => "str",
        Value::List(_) => "list",
        Value::Dict(_) => "dict",
        Value::Opaque(_) => "presentation object",
    }
}

fn index_into(base: &Value, index: &Value) -> Result<Value, ExprError> {
    match (base, index) {
        (Value::List(l), Value::Int(i)) => {
            let idx = if *i < 0 { l.len() as i64 + i } else { *i };
            if idx < 0 || idx as usize >= l.len() {
                return err(format!("list index {i} out of range (len {})", l.len()));
            }
            Ok(l[idx as usize].clone())
        }
        (Value::Dict(d), Value::Str(k)) => d
            .get(k)
            .cloned()
            .ok_or_else(|| ExprError(format!("dict has no key '{k}'"))),
        (Value::Str(s), Value::Int(i)) => {
            let chars: Vec<char> = s.chars().collect();
            let idx = if *i < 0 { chars.len() as i64 + i } else { *i };
            if idx < 0 || idx as usize >= chars.len() {
                return err(format!("string index {i} out of range"));
            }
            Ok(Value::Str(chars[idx as usize].to_string()))
        }
        _ => err(format!(
            "cannot index {} with {}",
            type_name(base),
            type_name(index)
        )),
    }
}

/// Python slice semantics over strings (by char) and lists:
/// negative bounds wrap, bounds clamp, an inverted range is
/// empty.
fn slice_value(base: &Value, lo: Option<i64>, hi: Option<i64>) -> Result<Value, ExprError> {
    fn clamp(bound: Option<i64>, default: i64, len: i64) -> usize {
        let v = bound.unwrap_or(default);
        let v = if v < 0 { len + v } else { v };
        v.clamp(0, len) as usize
    }
    match base {
        Value::Str(text) => {
            let chars: Vec<char> = text.chars().collect();
            let len = chars.len() as i64;
            let (a, b) = (clamp(lo, 0, len), clamp(hi, len, len));
            let out: String = if a >= b {
                String::new()
            } else {
                chars[a..b].iter().collect()
            };
            Ok(Value::Str(out))
        }
        Value::List(items) => {
            let len = items.len() as i64;
            let (a, b) = (clamp(lo, 0, len), clamp(hi, len, len));
            let out = if a >= b {
                Vec::new()
            } else {
                items[a..b].to_vec()
            };
            Ok(Value::List(out))
        }
        other => err(format!("slice of {}", type_name(other))),
    }
}

fn eval_bin(op: BinOp, l: &Value, r: &Value) -> Result<Value, ExprError> {
    match op {
        BinOp::Eq => Ok(Value::Bool(l == r)),
        BinOp::Ne => Ok(Value::Bool(l != r)),
        BinOp::In | BinOp::NotIn => {
            let found = match (l, r) {
                (Value::Str(needle), Value::Str(hay)) => hay.contains(needle.as_str()),
                (needle, Value::List(items)) => items.iter().any(|x| x == needle),
                (Value::Str(k), Value::Dict(d)) => d.contains_key(k),
                _ => {
                    return err(format!(
                        "'in' between {} and {}",
                        type_name(l),
                        type_name(r)
                    ));
                }
            };
            Ok(Value::Bool(if op == BinOp::In { found } else { !found }))
        }
        BinOp::Add => match (l, r) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a + b)),
            (Value::Str(a), Value::Str(b)) => Ok(Value::Str(format!("{a}{b}"))),
            (Value::List(a), Value::List(b)) => {
                let mut out = a.clone();
                out.extend(b.iter().cloned());
                Ok(Value::List(out))
            }
            _ => err(format!("+ between {} and {}", type_name(l), type_name(r))),
        },
        BinOp::Sub => int_bin(l, r, |a, b| a - b, "-"),
        BinOp::Mul => match (l, r) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a * b)),
            (Value::Str(s), Value::Int(n)) | (Value::Int(n), Value::Str(s)) => {
                if *n < 0 {
                    err("string repetition by a negative count")
                } else {
                    Ok(Value::Str(s.repeat(*n as usize)))
                }
            }
            _ => err(format!("* between {} and {}", type_name(l), type_name(r))),
        },
        BinOp::DivFloor => {
            if let (Value::Int(_), Value::Int(0)) = (l, r) {
                return err("integer division by zero");
            }
            int_bin(l, r, |a, b| a.div_euclid(b), "//")
        }
        BinOp::Rem => {
            if let (Value::Int(_), Value::Int(0)) = (l, r) {
                return err("integer modulo by zero");
            }
            int_bin(l, r, |a, b| a.rem_euclid(b), "%")
        }
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            let ord = match (l, r) {
                (Value::Int(a), Value::Int(b)) => a.cmp(b),
                (Value::Str(a), Value::Str(b)) => a.cmp(b),
                _ => {
                    return err(format!(
                        "ordering between {} and {}",
                        type_name(l),
                        type_name(r)
                    ));
                }
            };
            Ok(Value::Bool(match op {
                BinOp::Lt => ord == std::cmp::Ordering::Less,
                BinOp::Le => ord != std::cmp::Ordering::Greater,
                BinOp::Gt => ord == std::cmp::Ordering::Greater,
                _ => ord != std::cmp::Ordering::Less,
            }))
        }
        BinOp::And | BinOp::Or => unreachable!("short-circuit ops handled in eval"),
    }
}

fn int_bin(
    l: &Value,
    r: &Value,
    f: impl Fn(i64, i64) -> i64,
    sym: &str,
) -> Result<Value, ExprError> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => Ok(Value::Int(f(*a, *b))),
        _ => err(format!(
            "{sym} between {} and {}",
            type_name(l),
            type_name(r)
        )),
    }
}

// ---------------------------------------------------------------------------
// Lexer + parser for the bounded grammar, over Python-shaped source.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Int(i64),
    Str(String),
    Name(String),
    Op(&'static str),
    Punct(char),
    End,
}

fn lex(src: &str) -> Result<Vec<Tok>, ExprError> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '#' {
            break;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '_') {
                j += 1;
            }
            let text: String = chars[i..j].iter().collect::<String>().replace('_', "");
            if j < chars.len() && (chars[j] == '.' || chars[j] == 'e' || chars[j] == 'E') {
                return err(format!(
                    "float literal '{text}…' is outside the bounded grammar (Tier 1 is integer-only)"
                ));
            }
            let value: i64 = text
                .parse()
                .map_err(|_| ExprError(format!("integer literal '{text}' out of range")))?;
            out.push(Tok::Int(value));
            i = j;
            continue;
        }
        if c == '"' || c == '\'' {
            let (value, next) = parse_string(&chars, i)?;
            out.push(Tok::Str(value));
            i = next;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            out.push(Tok::Name(word));
            i = j;
            continue;
        }
        let two: String = chars[i..usize::min(i + 2, chars.len())].iter().collect();
        match two.as_str() {
            "==" => {
                out.push(Tok::Op("=="));
                i += 2;
            }
            "!=" => {
                out.push(Tok::Op("!="));
                i += 2;
            }
            "<=" => {
                out.push(Tok::Op("<="));
                i += 2;
            }
            ">=" => {
                out.push(Tok::Op(">="));
                i += 2;
            }
            "//" => {
                out.push(Tok::Op("//"));
                i += 2;
            }
            _ => match c {
                '+' | '-' | '*' | '%' | '<' | '>' => {
                    out.push(Tok::Op(match c {
                        '+' => "+",
                        '-' => "-",
                        '*' => "*",
                        '%' => "%",
                        '<' => "<",
                        _ => ">",
                    }));
                    i += 1;
                }
                '/' => {
                    return err(
                        "'/' (float division) is outside the bounded grammar; '//' is the integer form",
                    );
                }
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | ':' | '.' => {
                    out.push(Tok::Punct(c));
                    i += 1;
                }
                _ => return err(format!("character '{c}' is outside the bounded grammar")),
            },
        }
    }
    out.push(Tok::End);
    Ok(out)
}

/// Parses a Python string literal starting at `chars[start]` (a
/// quote). Handles single/double quotes, triple quotes, the
/// `u`/`r` prefixes are the caller's concern, and the standard
/// backslash escapes. Returns the value and the index just past
/// the closing quote.
pub fn parse_string(chars: &[char], start: usize) -> Result<(String, usize), ExprError> {
    let quote = chars[start];
    let triple = start + 2 < chars.len() && chars[start + 1] == quote && chars[start + 2] == quote;
    let mut i = if triple { start + 3 } else { start + 1 };
    let mut out = String::new();
    while i < chars.len() {
        let c = chars[i];
        if triple {
            if c == quote && i + 2 < chars.len() && chars[i + 1] == quote && chars[i + 2] == quote {
                return Ok((out, i + 3));
            }
        } else {
            if c == quote {
                return Ok((out, i + 1));
            }
            if c == '\n' {
                return err("unterminated string literal");
            }
        }
        if c == '\\' && i + 1 < chars.len() {
            let e = chars[i + 1];
            match e {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '\\' => out.push('\\'),
                '\'' => out.push('\''),
                '"' => out.push('"'),
                '0' => out.push('\0'),
                'x' => {
                    let hex: String = chars[i + 2..usize::min(i + 4, chars.len())]
                        .iter()
                        .collect();
                    let v = u32::from_str_radix(&hex, 16)
                        .map_err(|_| ExprError("bad \\x escape".to_string()))?;
                    out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                    i += 2;
                }
                'u' => {
                    let hex: String = chars[i + 2..usize::min(i + 6, chars.len())]
                        .iter()
                        .collect();
                    let v = u32::from_str_radix(&hex, 16)
                        .map_err(|_| ExprError("bad \\u escape".to_string()))?;
                    out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                    i += 4;
                }
                '\n' => {}
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
    err("unterminated string literal")
}

/// Tuples and list/dict literals hold literals only in the
/// bounded grammar; this is the check.
fn literal_of(expr: Expr) -> Result<Value, ExprError> {
    match expr {
        Expr::Lit(v) => Ok(v),
        _ => err("tuple literals in the bounded grammar hold literals only"),
    }
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    macros: std::collections::HashMap<String, (String, Expr)>,
}

/// Substitutes `arg` for every read of `param` in `body`
/// (macro expansion for the importer's inlined title
/// functions).
fn substitute(body: &Expr, param: &str, arg: &Expr) -> Expr {
    match body {
        Expr::Name(name) if name == param => arg.clone(),
        Expr::Index { base, index } => Expr::Index {
            base: Box::new(substitute(base, param, arg)),
            index: Box::new(substitute(index, param, arg)),
        },
        Expr::Bin { op, lhs, rhs } => Expr::Bin {
            op: *op,
            lhs: Box::new(substitute(lhs, param, arg)),
            rhs: Box::new(substitute(rhs, param, arg)),
        },
        Expr::Un { op, arg: inner } => Expr::Un {
            op: *op,
            arg: Box::new(substitute(inner, param, arg)),
        },
        Expr::Len(inner) => Expr::Len(Box::new(substitute(inner, param, arg))),
        Expr::StrMethod { base, method, args } => Expr::StrMethod {
            base: Box::new(substitute(base, param, arg)),
            method: method.clone(),
            args: args.iter().map(|a| substitute(a, param, arg)).collect(),
        },
        Expr::Slice { base, lo, hi } => Expr::Slice {
            base: Box::new(substitute(base, param, arg)),
            lo: lo.as_ref().map(|e| Box::new(substitute(e, param, arg))),
            hi: hi.as_ref().map(|e| Box::new(substitute(e, param, arg))),
        },
        other => other.clone(),
    }
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos]
    }

    fn next(&mut self) -> Tok {
        let t = self.toks[self.pos].clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn eat_punct(&mut self, c: char) -> bool {
        if *self.peek() == Tok::Punct(c) {
            self.next();
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, c: char) -> Result<(), ExprError> {
        if self.eat_punct(c) {
            Ok(())
        } else {
            err(format!("expected '{c}' in expression"))
        }
    }

    fn eat_name(&mut self, word: &str) -> bool {
        if matches!(self.peek(), Tok::Name(w) if w == word) {
            self.next();
            true
        } else {
            false
        }
    }

    fn parse_expr(&mut self) -> Result<Expr, ExprError> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, ExprError> {
        let mut lhs = self.parse_and()?;
        while self.eat_name("or") {
            let rhs = self.parse_and()?;
            lhs = Expr::Bin {
                op: BinOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, ExprError> {
        let mut lhs = self.parse_not()?;
        while self.eat_name("and") {
            let rhs = self.parse_not()?;
            lhs = Expr::Bin {
                op: BinOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_not(&mut self) -> Result<Expr, ExprError> {
        if self.eat_name("not") {
            if self.eat_name("in") {
                return err("'not in' without a left operand");
            }
            let arg = self.parse_not()?;
            return Ok(Expr::Un {
                op: UnOp::Not,
                arg: Box::new(arg),
            });
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Expr, ExprError> {
        let mut lhs = self.parse_additive()?;
        loop {
            let op = if self.eat_op("==") {
                Some(BinOp::Eq)
            } else if self.eat_op("!=") {
                Some(BinOp::Ne)
            } else if self.eat_op("<=") {
                Some(BinOp::Le)
            } else if self.eat_op(">=") {
                Some(BinOp::Ge)
            } else if self.eat_op("<") {
                Some(BinOp::Lt)
            } else if self.eat_op(">") {
                Some(BinOp::Gt)
            } else if matches!(self.peek(), Tok::Name(w) if w == "in") {
                self.next();
                Some(BinOp::In)
            } else if matches!(self.peek(), Tok::Name(w) if w == "not") {
                // `x not in y`: only valid as the pair.
                let save = self.pos;
                self.next();
                if self.eat_name("in") {
                    Some(BinOp::NotIn)
                } else {
                    self.pos = save;
                    None
                }
            } else {
                None
            };
            match op {
                Some(op) => {
                    let rhs = self.parse_additive()?;
                    lhs = Expr::Bin {
                        op,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    };
                }
                None => return Ok(lhs),
            }
        }
    }

    fn eat_op(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Tok::Op(o) if *o == op) {
            self.next();
            true
        } else {
            false
        }
    }

    fn parse_additive(&mut self) -> Result<Expr, ExprError> {
        let mut lhs = self.parse_term()?;
        loop {
            let op = if self.eat_op("+") {
                BinOp::Add
            } else if self.eat_op("-") {
                BinOp::Sub
            } else {
                break;
            };
            let rhs = self.parse_term()?;
            lhs = Expr::Bin {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_term(&mut self) -> Result<Expr, ExprError> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = if self.eat_op("*") {
                BinOp::Mul
            } else if self.eat_op("//") {
                BinOp::DivFloor
            } else if self.eat_op("%") {
                BinOp::Rem
            } else {
                break;
            };
            let rhs = self.parse_unary()?;
            lhs = Expr::Bin {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, ExprError> {
        if self.eat_op("-") {
            let arg = self.parse_unary()?;
            return Ok(Expr::Un {
                op: UnOp::Neg,
                arg: Box::new(arg),
            });
        }
        if self.eat_op("+") {
            return self.parse_unary();
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, ExprError> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.eat_punct('[') {
                let lo = if matches!(self.peek(), Tok::Punct(':') | Tok::Punct(']')) {
                    None
                } else {
                    Some(Box::new(self.parse_expr()?))
                };
                if self.eat_punct(':') {
                    let hi = if matches!(self.peek(), Tok::Punct(']')) {
                        None
                    } else {
                        Some(Box::new(self.parse_expr()?))
                    };
                    self.expect_punct(']')?;
                    expr = Expr::Slice {
                        base: Box::new(expr),
                        lo,
                        hi,
                    };
                } else {
                    self.expect_punct(']')?;
                    let Some(index) = lo else {
                        return err("empty subscript");
                    };
                    expr = Expr::Index {
                        base: Box::new(expr),
                        index,
                    };
                }
                continue;
            }
            if matches!(self.peek(), Tok::Punct('.')) {
                // The admitted dotted forms are the leading
                // `persistent.<name>` (folded in parse_primary)
                // and the zero-argument string methods.
                let save = self.pos;
                self.next();
                let method = match self.next() {
                    Tok::Name(word) => word,
                    _ => {
                        self.pos = save;
                        return err(
                            "attribute access is outside the bounded grammar (only persistent.<name> is admitted)",
                        );
                    }
                };
                if !["strip", "lower", "upper", "replace"].contains(&method.as_str()) {
                    return err(format!(
                        "method '.{method}()' is outside the bounded grammar (only .strip()/.lower()/.upper()/.replace() are admitted)"
                    ));
                }
                self.expect_punct('(')?;
                let mut args = Vec::new();
                if !matches!(self.peek(), Tok::Punct(')')) {
                    loop {
                        args.push(self.parse_expr()?);
                        if self.eat_punct(',') {
                            continue;
                        }
                        break;
                    }
                }
                self.expect_punct(')')?;
                let want = if method == "replace" { 2 } else { 0 };
                if args.len() != want {
                    return err(format!(
                        ".{method}() takes {want} argument(s), got {}",
                        args.len()
                    ));
                }
                expr = Expr::StrMethod {
                    base: Box::new(expr),
                    method,
                    args,
                };
                continue;
            }
            if matches!(self.peek(), Tok::Punct('(')) {
                return err(
                    "function calls are outside the bounded grammar (only len(x) is admitted)",
                );
            }
            break;
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ExprError> {
        match self.next() {
            Tok::Int(v) => Ok(Expr::Lit(Value::Int(v))),
            Tok::Str(s) => Ok(Expr::Lit(Value::Str(s))),
            Tok::Name(word)
                if self.macros.contains_key(&word) && matches!(self.peek(), Tok::Punct('(')) =>
            {
                // A call to an inlined title function (the
                // importer's macro table): expand by
                // substitution.
                let (param, body) = self.macros.get(&word).cloned().unwrap();
                self.expect_punct('(')?;
                let arg = self.parse_expr()?;
                self.expect_punct(')')?;
                Ok(substitute(&body, &param, &arg))
            }
            Tok::Name(word) => match word.as_str() {
                // String-literal prefixes: u"..." / r"..." are
                // the literal itself in this grammar.
                "u" | "r" | "b" => match self.peek().clone() {
                    Tok::Str(text) => {
                        self.next();
                        Ok(Expr::Lit(Value::Str(text)))
                    }
                    _ => Ok(Expr::Name(word)),
                },
                "store" => {
                    // `store.<name>` is the plain store path.
                    if self.eat_punct('.') {
                        match self.next() {
                            Tok::Name(field) => Ok(Expr::Name(field)),
                            _ => err("expected a field name after 'store.'"),
                        }
                    } else {
                        Ok(Expr::Name(word))
                    }
                }
                "True" => Ok(Expr::Lit(Value::Bool(true))),
                "False" => Ok(Expr::Lit(Value::Bool(false))),
                "None" => Ok(Expr::Lit(Value::Null)),
                "len" => {
                    self.expect_punct('(')?;
                    let arg = self.parse_expr()?;
                    self.expect_punct(')')?;
                    Ok(Expr::Len(Box::new(arg)))
                }
                "renpy" => {
                    // The one renpy.* form admitted in
                    // expressions: the variant predicate.
                    if !self.eat_punct('.') {
                        return err("'renpy' must be read as renpy.variant(...)");
                    }
                    match self.next() {
                        Tok::Name(word) if word == "variant" => {}
                        _ => {
                            return err(
                                "only renpy.variant(...) is admitted from the renpy namespace in expressions",
                            );
                        }
                    }
                    self.expect_punct('(')?;
                    let name = match self.next() {
                        Tok::Str(s) => s,
                        _ => return err("renpy.variant takes a string literal"),
                    };
                    self.expect_punct(')')?;
                    Ok(Expr::Variant(name))
                }
                "persistent" => {
                    if self.eat_punct('.') {
                        match self.next() {
                            Tok::Name(field) => Ok(Expr::Name(format!("persistent.{field}"))),
                            _ => err("expected a field name after 'persistent.'"),
                        }
                    } else {
                        err("'persistent' must be read as persistent.<name>")
                    }
                }
                _ => Ok(Expr::Name(word)),
            },
            Tok::Punct('(') => {
                // A parenthesised expression, or a tuple:
                // `(a, b, …)` folds to a List of literals
                // (the data-table shape the census found in
                // init-python assignments).
                if self.eat_punct(')') {
                    return Ok(Expr::Lit(Value::List(Vec::new())));
                }
                let first = self.parse_expr()?;
                if self.eat_punct(',') {
                    let mut items = vec![literal_of(first)?];
                    while !matches!(self.peek(), Tok::Punct(')')) {
                        items.push(literal_of(self.parse_expr()?)?);
                        if !self.eat_punct(',') {
                            break;
                        }
                    }
                    self.expect_punct(')')?;
                    return Ok(Expr::Lit(Value::List(items)));
                }
                self.expect_punct(')')?;
                Ok(first)
            }
            Tok::Punct('[') => {
                let mut items = Vec::new();
                if !self.eat_punct(']') {
                    loop {
                        items.push(self.parse_expr()?);
                        if self.eat_punct(',') {
                            if self.eat_punct(']') {
                                break;
                            }
                            continue;
                        }
                        self.expect_punct(']')?;
                        break;
                    }
                }
                Ok(Expr::Lit(Value::List(
                    items
                        .into_iter()
                        .map(|e| match e {
                            Expr::Lit(v) => Ok(v),
                            _ => Err(ExprError(
                                "list literals in the bounded grammar hold literals only"
                                    .to_string(),
                            )),
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                )))
            }
            Tok::Punct('{') => {
                let mut map = BTreeMap::new();
                if !self.eat_punct('}') {
                    loop {
                        let key = match self.next() {
                            Tok::Str(s) => s,
                            Tok::Int(v) => v.to_string(),
                            _ => return err("dict literal keys must be strings or integers"),
                        };
                        self.expect_punct(':')?;
                        let value = match self.parse_expr()? {
                            Expr::Lit(v) => v,
                            _ => {
                                return err(
                                    "dict literals in the bounded grammar hold literals only",
                                );
                            }
                        };
                        map.insert(key, value);
                        if self.eat_punct(',') {
                            if self.eat_punct('}') {
                                break;
                            }
                            continue;
                        }
                        self.expect_punct('}')?;
                        break;
                    }
                }
                Ok(Expr::Lit(Value::Dict(map)))
            }
            Tok::End => err("unexpected end of expression"),
            other => err(format!("unexpected token {other:?} in expression")),
        }
    }
}

/// Parses one bounded expression from source text. The whole
/// text must be the expression.
///
/// # Errors
///
/// Returns a named refusal for anything outside the grammar.
pub fn parse_expr(src: &str) -> Result<Expr, ExprError> {
    parse_expr_with_macros(src, &std::collections::HashMap::new())
}

/// Parses one bounded expression with a macro table: calls
/// to the table's names (single-parameter, single-return
/// title functions the importer inlined) expand by
/// substitution. Everything else is [`parse_expr`].
///
/// # Errors
///
/// Returns a named refusal for anything outside the grammar.
pub fn parse_expr_with_macros(
    src: &str,
    macros: &std::collections::HashMap<String, (String, Expr)>,
) -> Result<Expr, ExprError> {
    let toks = lex(src)?;
    let mut parser = Parser {
        toks,
        pos: 0,
        macros: macros.clone(),
    };
    let expr = parser.parse_expr()?;
    if *parser.peek() != Tok::End {
        return err(format!(
            "trailing tokens after expression: {:?}",
            parser.peek()
        ));
    }
    Ok(expr)
}

/// Evaluates `[expr]` interpolations in a say-text string
/// against the stores. `[[` is an escaped literal bracket;
/// `{tags}` pass through untouched (they are the presentation
/// layer's business, not the sim's).
///
/// # Errors
///
/// Returns the inner expression's refusal, or a named refusal
/// for an unterminated interpolation.
pub fn interpolate(text: &str, stores: &Stores<'_>) -> Result<String, ExprError> {
    interpolate_d(text, stores, 0)
}

fn interpolate_d(text: &str, stores: &Stores<'_>, depth: usize) -> Result<String, ExprError> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '[' {
            if i + 1 < chars.len() && chars[i + 1] == '[' {
                out.push('[');
                i += 2;
                continue;
            }
            // Find the matching ']' (no nesting in Ren'Py text
            // interpolation; a ']' inside a string literal is
            // not expected in corpus text, and would refuse).
            let mut j = i + 1;
            let mut nesting = 0;
            while j < chars.len() {
                match chars[j] {
                    '[' => nesting += 1,
                    ']' => {
                        if nesting == 0 {
                            break;
                        }
                        nesting -= 1;
                    }
                    _ => {}
                }
                j += 1;
            }
            if j >= chars.len() {
                return err(format!("unterminated '[' interpolation in text: {text}"));
            }
            let inner: String = chars[i + 1..j].iter().collect();
            // Strip a trailing !r/!s/!q conversion flag.
            let inner = inner.trim();
            // Strip a trailing conversion-flag run: `!`
            // followed by letters (!r, !s, !q, !cl, …).
            let inner = match inner.rfind('!') {
                Some(pos)
                    if pos + 1 < inner.len()
                        && inner[pos + 1..].chars().all(|c| c.is_ascii_alphabetic()) =>
                {
                    inner[..pos].trim()
                }
                _ => inner,
            };
            let expr = parse_expr(inner)?;
            // A character id in text is the character's
            // name: interpolate its display template (which
            // may itself reference store names, e.g.
            // Character("[mcf]")) against the live stores.
            let value = match &expr {
                Expr::Name(path)
                    if depth < 4
                        && !path.contains('.')
                        && !stores.vars.contains_key(path)
                        && stores.characters.contains_key(path) =>
                {
                    Value::Str(interpolate_d(&stores.characters[path], stores, depth + 1)?)
                }
                _ => expr.eval(stores)?,
            };
            out.push_str(&value.display());
            i = j + 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stores() -> (BTreeMap<String, Value>, BTreeMap<String, Value>) {
        let mut vars = BTreeMap::new();
        vars.insert("points".to_string(), Value::Int(7));
        vars.insert("name".to_string(), Value::Str("Aki".to_string()));
        vars.insert(
            "snacks".to_string(),
            Value::List(vec![Value::Str("nuts".to_string())]),
        );
        let mut persistent = BTreeMap::new();
        persistent.insert("seen".to_string(), Value::Bool(true));
        (vars, persistent)
    }

    fn eval(src: &str) -> Result<Value, ExprError> {
        let (vars, persistent) = stores();
        let stores = Stores {
            vars: &vars,
            persistent: &persistent,
            characters: &NO_CHARACTERS,
        };
        parse_expr(src)?.eval(&stores)
    }

    #[test]
    fn census_shapes_evaluate() {
        assert_eq!(eval("points").unwrap(), Value::Int(7));
        assert_eq!(
            eval("points >= 5 and not persistent.seen").unwrap(),
            Value::Bool(false)
        );
        assert_eq!(eval("persistent.seen").unwrap(), Value::Bool(true));
        assert_eq!(eval("\"nuts\" in snacks").unwrap(), Value::Bool(true));
        assert_eq!(
            eval("\"pretzels\" not in snacks").unwrap(),
            Value::Bool(true)
        );
        assert_eq!(eval("len(snacks) == 1").unwrap(), Value::Bool(true));
        assert_eq!(eval("name == \"Aki\"").unwrap(), Value::Bool(true));
        assert_eq!(eval("snacks[0]").unwrap(), Value::Str("nuts".to_string()));
        assert_eq!(eval("points + 3 * 2").unwrap(), Value::Int(13));
        assert_eq!(eval("[1, 2, 3][1]").unwrap(), Value::Int(2));
    }

    #[test]
    fn string_methods_slices_and_variant() {
        assert_eq!(
            eval("\"  Aki \".strip()").unwrap(),
            Value::Str("Aki".to_string())
        );
        assert_eq!(eval("name.lower()").unwrap(), Value::Str("aki".to_string()));
        assert_eq!(eval("name[:1]").unwrap(), Value::Str("A".to_string()));
        assert_eq!(eval("name[1:]").unwrap(), Value::Str("ki".to_string()));
        assert_eq!(
            eval("snacks[:1]").unwrap(),
            Value::List(vec![Value::Str("nuts".to_string())])
        );
        assert_eq!(
            eval("\"sassy\".replace(\"s\", \"th\")").unwrap(),
            Value::Str("thaththy".to_string())
        );
        assert_eq!(eval("renpy.variant(\"pc\")").unwrap(), Value::Bool(true));
        assert_eq!(
            eval("renpy.variant(\"android\")").unwrap(),
            Value::Bool(false)
        );
        assert!(eval("name.title()").is_err());
        assert!(eval("foo.bar").is_err());
    }

    #[test]
    fn refusals_are_named() {
        assert!(eval("foo.bar").is_err());
        assert!(eval("renpy.pause()").is_err());
        assert!(eval("1.5").is_err());
        assert!(eval("4 / 2").is_err());
        assert!(eval("missing_name").is_err());
        assert!(eval("points + \"x\"").is_err());
    }

    #[test]
    fn interpolation_works() {
        let (vars, persistent) = stores();
        let stores = Stores {
            vars: &vars,
            persistent: &persistent,
            characters: &NO_CHARACTERS,
        };
        assert_eq!(
            interpolate("Hey, [name]. You have [points] points.", &stores).unwrap(),
            "Hey, Aki. You have 7 points."
        );
        assert_eq!(interpolate("[[not a var]", &stores).unwrap(), "[not a var]");
        assert!(interpolate("[missing]", &stores).is_err());
    }
}
