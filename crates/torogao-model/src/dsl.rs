//! The Sculta-Pipe evaluator: a small expression language over
//! the transactional [`Session`].
//!
//! A program is newline-separated statements (`#` comments to
//! end of line, never inside strings). A statement is an
//! assignment `name = expr`, a macro definition
//! `def name(p, q = expr) = expr`, or a bare expression.
//! Expressions are pipes of additive / multiplicative
//! arithmetic over atoms: numbers, strings, identifiers, lists,
//! tuples (a parenthesised comma list; three numbers make a
//! `Vec3` value), calls, indexing, and list comprehensions over
//! `range(...)` or a list value.
//!
//! One `eval_script` call is one transaction. Evaluation runs
//! against a working clone of the document (parts and vars
//! together, so a rollback restores both), a working copy of
//! the checkpoint table, and a working unit string. On success
//! the net difference between the base document and the working
//! document is committed as exactly ONE
//! [`Command::Composite`] — one `BindPart` / `ApplyStage` /
//! `RemovePart` child per touched part and one `SetVar` /
//! `RemoveVar` child per changed var — after the strict
//! invariant gate has passed over every touched part. On any
//! failure (parse, runtime refusal, gate) nothing changes: the
//! document, the vars, the checkpoints, the unit, and the stack
//! are all exactly as they were. Runtime refusal with rollback
//! is the transaction discipline; there is no total
//! pre-validation pass.
//!
//! This module uses only the coordinator-staged `tx`
//! surface: `Session::unit_symbol` / `set_unit_symbol`,
//! `is_strict`, `checkpoint_names`, and the `commit_working`
//! commit entry point. In-script `checkpoint()` snapshots are
//! script-local (a `rollback()` in the same script restores
//! them exactly); `rollback()` to a session checkpoint and
//! `undo()` are performed by `eval_script` on the real session
//! between statements and re-base the transaction (see
//! `eval_script`). DSL variables live in the
//! document as [`VarValue`]s; mesh values are parts, never
//! vars. `Bool` has no `VarValue` counterpart: a bool assigned
//! to a name is stored as `Num(1.0)` / `Num(0.0)` (documented
//! narrowing; bools exist in the language chiefly as keyword
//! arguments such as `exact=false`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use crate::command::Command;
use crate::csg::{BoolOp, boolean};
use crate::document::{Document, OpError, VarValue, extrude_faces, tag_faces};
use crate::export::unit_from;
use crate::import::{load_glb, load_obj, load_stl};
use crate::material::Material;
use crate::mesh::{Mesh, check_invariants};
use crate::ops::{self, AlignMode};
use crate::prims::{self, Axis};
use crate::selector::{EdgeClass, FaceDir, Selector, resolve_edges, resolve_faces};
use crate::skin::{
    AnimPath, AnimTarget, AnimValues, Animation, Channel, Interpolation, Joint, Skeleton,
    check_animation, check_channel_shape, check_skin_binding,
};
use crate::texture::GlbImage;
use crate::tx::Session;

// ---------------------------------------------------------------------------
// Budgets (named refusals past the cap; see DESIGN).

const MAX_STATEMENTS: usize = 4096;
const MAX_COMPREHENSION_STEPS: usize = 8192;
const MAX_PLACEMENTS: usize = 512;
const MAX_MACRO_CALLS: usize = 2048;
const MAX_MACRO_DEPTH: usize = 16;
const MAX_PARSER_DEPTH: usize = 128;
const MAX_RANGE_ITEMS: usize = 512;
const MAX_STRING_JOIN: usize = 16 * 1024 * 1024;
const MAX_CLEARANCE_FACES: usize = 20000;

// ---------------------------------------------------------------------------
// Public types.

/// What a committed script reports back: the part names it
/// bound, in binding order, and the post-commit observation
/// lines (the text of [`Session::observe`] with no argument,
/// split by line).
#[derive(Clone, Debug, PartialEq)]
pub struct EvalReport {
    pub bound: Vec<String>,
    pub observations: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EvalError {
    Parse { line: usize, msg: String },
    Runtime { line: usize, msg: String },
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EvalError::Parse { line, msg } => write!(f, "parse error at line {line}: {msg}"),
            EvalError::Runtime { line, msg } => {
                write!(f, "runtime error at line {line}: {msg}")
            }
        }
    }
}

impl std::error::Error for EvalError {}

/// An evaluator value. Meshes are shared immutable part values;
/// everything else is plain data.
/// Positional and keyword arguments of a call, as parsed.
type CallArgs = (Vec<Expr>, Vec<(String, Expr)>);

/// Loft sections: `(z, ring)` pairs, a ring being `(x, y)` points.
type SectionList = Vec<(f64, Vec<(f64, f64)>)>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Str(String),
    Bool(bool),
    List(Vec<Value>),
    Vec3([f64; 3]),
    Mesh(Arc<Mesh>),
}

fn var_to_value(v: &VarValue) -> Value {
    match v {
        VarValue::Num(n) => Value::Num(*n),
        VarValue::Str(s) => Value::Str(s.clone()),
        VarValue::List(items) => Value::List(items.iter().map(var_to_value).collect()),
        VarValue::Vec3(p) => Value::Vec3(*p),
    }
}

/// The document-side storage form of a value. Meshes have none
/// (they are parts); bools narrow to `Num(1.0)` / `Num(0.0)`.
fn value_to_var(v: &Value) -> Option<VarValue> {
    match v {
        Value::Num(n) => Some(VarValue::Num(*n)),
        Value::Str(s) => Some(VarValue::Str(s.clone())),
        Value::Bool(b) => Some(VarValue::Num(if *b { 1.0 } else { 0.0 })),
        Value::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(value_to_var(item)?);
            }
            Some(VarValue::List(out))
        }
        Value::Vec3(p) => Some(VarValue::Vec3(*p)),
        Value::Mesh(_) => None,
    }
}

/// Normalise a numeric result: `-0` becomes `0`, and a
/// non-finite result is an error naming the operation.
fn finite(line: usize, what: &str, v: f64) -> Result<f64, EvalError> {
    if !v.is_finite() {
        return Err(EvalError::Runtime {
            line,
            msg: format!("{what} produced a non-finite result"),
        });
    }
    Ok(if v == 0.0 { 0.0 } else { v })
}

fn rt(line: usize, msg: String) -> EvalError {
    EvalError::Runtime { line, msg }
}

// ---------------------------------------------------------------------------
// Lexer.

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Num(f64),
    Str(String),
    Ident(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Pipe,
    Plus,
    Minus,
    Star,
    Slash,
    FloorDiv,
    Percent,
    Eq,
}

fn tokenize(text: &str, line: usize) -> Result<Vec<Token>, EvalError> {
    let bytes = text.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i] as char;
        match c {
            ' ' | '\t' | '\r' => i += 1,
            '#' => break, // comment to end of line
            '(' => {
                toks.push(Token::LParen);
                i += 1;
            }
            ')' => {
                toks.push(Token::RParen);
                i += 1;
            }
            '[' => {
                toks.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                toks.push(Token::RBracket);
                i += 1;
            }
            ',' => {
                toks.push(Token::Comma);
                i += 1;
            }
            '|' => {
                toks.push(Token::Pipe);
                i += 1;
            }
            '+' => {
                toks.push(Token::Plus);
                i += 1;
            }
            '-' => {
                toks.push(Token::Minus);
                i += 1;
            }
            '*' => {
                toks.push(Token::Star);
                i += 1;
            }
            '%' => {
                toks.push(Token::Percent);
                i += 1;
            }
            '=' => {
                toks.push(Token::Eq);
                i += 1;
            }
            '/' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    toks.push(Token::FloorDiv);
                    i += 2;
                } else {
                    toks.push(Token::Slash);
                    i += 1;
                }
            }
            '"' => {
                let mut s = String::new();
                i += 1;
                let mut closed = false;
                while i < bytes.len() {
                    let ch = bytes[i] as char;
                    if ch == '"' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    if ch == '\\' && i + 1 < bytes.len() {
                        let esc = bytes[i + 1] as char;
                        match esc {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            'r' => s.push('\r'),
                            '"' => s.push('"'),
                            '\\' => s.push('\\'),
                            other => {
                                s.push('\\');
                                s.push(other);
                            }
                        }
                        i += 2;
                    } else {
                        // Copy one UTF-8 scalar at a time so
                        // multi-byte text survives intact.
                        let rest = &text[i..];
                        let ch = rest.chars().next().expect("i is in bounds");
                        s.push(ch);
                        i += ch.len_utf8();
                    }
                }
                if !closed {
                    return Err(EvalError::Parse {
                        line,
                        msg: "unterminated string literal".to_string(),
                    });
                }
                toks.push(Token::Str(s));
            }
            '0'..='9' | '.' => {
                let start = i;
                let mut seen_dot = false;
                while i < bytes.len() {
                    let d = bytes[i] as char;
                    if d.is_ascii_digit() {
                        i += 1;
                    } else if d == '.' && !seen_dot {
                        seen_dot = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                    let mut j = i + 1;
                    if j < bytes.len() && (bytes[j] == b'-' || bytes[j] == b'+') {
                        j += 1;
                    }
                    if j < bytes.len() && bytes[j].is_ascii_digit() {
                        while j < bytes.len() && bytes[j].is_ascii_digit() {
                            j += 1;
                        }
                        i = j;
                    }
                }
                let text_num = &text[start..i];
                match text_num.parse::<f64>() {
                    Ok(v) if v.is_finite() => toks.push(Token::Num(v)),
                    _ => {
                        return Err(EvalError::Parse {
                            line,
                            msg: format!("bad number literal '{text_num}'"),
                        });
                    }
                }
            }
            'a'..='z' | 'A'..='Z' | '_' => {
                let start = i;
                while i < bytes.len() {
                    let d = bytes[i] as char;
                    if d.is_ascii_alphanumeric() || d == '_' {
                        i += 1;
                    } else {
                        break;
                    }
                }
                toks.push(Token::Ident(text[start..i].to_string()));
            }
            other => {
                return Err(EvalError::Parse {
                    line,
                    msg: format!("unexpected character '{other}'"),
                });
            }
        }
    }
    Ok(toks)
}

/// One logical statement: physical lines joined while brackets
/// are open or the line ends with a pipe (multi-line pipes).
struct Stmt {
    line: usize,
    text: String,
}

/// Bracket-depth change of one physical line, ignoring
/// brackets inside strings and everything after a `#` comment.
fn depth_delta(text: &str) -> i64 {
    let mut delta: i64 = 0;
    let mut in_str = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_str {
            if c == '\\' {
                chars.next();
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '#' => break,
            '(' | '[' => delta += 1,
            ')' | ']' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn logical_lines(src: &str) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut start_line = 0usize;
    let mut depth: i64 = 0;
    let physical: Vec<&str> = src.lines().collect();
    for (idx, raw) in physical.iter().enumerate() {
        let line_no = idx + 1;
        if buf.is_empty() {
            if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
                continue;
            }
            start_line = line_no;
        }
        if !buf.is_empty() {
            buf.push(' ');
        }
        buf.push_str(raw.trim());
        depth += depth_delta(raw);
        // A statement continues while brackets are open, after
        // a trailing '|', or when the NEXT physical line begins
        // with '|' (leading-pipe continuation).
        let next_leads_pipe = physical
            .get(idx + 1)
            .map(|next| next.trim_start().starts_with('|'))
            .unwrap_or(false);
        let continues = depth > 0 || buf.trim_end().ends_with('|') || next_leads_pipe;
        if !continues {
            out.push(Stmt {
                line: start_line,
                text: std::mem::take(&mut buf),
            });
            depth = 0;
        }
    }
    if !buf.is_empty() {
        out.push(Stmt {
            line: start_line,
            text: buf,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// AST and parser.
//
// Precedence, lowest to highest: pipe > `+ -` > `* / // %` >
// unary `-` > postfix call/index > atom.

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Num(f64),
    Str(String),
    Bool(bool),
    Ident(String),
    List(Vec<Expr>),
    /// A parenthesised comma list with at least two elements
    /// (a one-element parenthesised expression is unwrapped by
    /// the parser, so this is always a genuine tuple).
    Tuple(Vec<Expr>),
    Comprehension {
        body: Box<Expr>,
        vars: Vec<String>,
        iter: Box<Expr>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
        kwargs: Vec<(String, Expr)>,
    },
    Pipe {
        value: Box<Expr>,
        stages: Vec<Expr>,
    },
    BinOp {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Neg(Box<Expr>),
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
}

impl BinOp {
    fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::FloorDiv => "//",
            BinOp::Mod => "%",
        }
    }
}

#[derive(Clone, Debug)]
struct MacroDef {
    params: Vec<(String, Option<Expr>)>,
    body: Expr,
}

enum Statement {
    Assign(String, Expr),
    Def(String, MacroDef),
    Bare(Expr),
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    line: usize,
    depth: usize,
}

impl Parser {
    fn new(toks: Vec<Token>, line: usize) -> Parser {
        Parser {
            toks,
            pos: 0,
            line,
            depth: 0,
        }
    }

    fn err(&self, msg: String) -> EvalError {
        EvalError::Parse {
            line: self.line,
            msg,
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.pos)
    }

    fn peek_at(&self, n: usize) -> Option<&Token> {
        self.toks.get(self.pos + n)
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.toks.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn expect(&mut self, want: &Token, what: &str) -> Result<(), EvalError> {
        if self.peek() == Some(want) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.err(format!("expected {what}")))
        }
    }

    fn expect_eof(&self) -> Result<(), EvalError> {
        if self.pos == self.toks.len() {
            Ok(())
        } else {
            Err(self.err("unexpected trailing tokens in statement".to_string()))
        }
    }

    fn enter(&mut self) -> Result<(), EvalError> {
        self.depth += 1;
        if self.depth > MAX_PARSER_DEPTH {
            return Err(self.err(format!(
                "parser nesting budget exceeded (limit {MAX_PARSER_DEPTH})"
            )));
        }
        Ok(())
    }

    fn parse_statement(&mut self) -> Result<Statement, EvalError> {
        // def name(p, q = default) = expr
        if matches!(self.peek(), Some(Token::Ident(k)) if k == "def") {
            self.pos += 1;
            let name = match self.next() {
                Some(Token::Ident(n)) => n,
                _ => return Err(self.err("def must be followed by a macro name".to_string())),
            };
            self.expect(&Token::LParen, "'(' after macro name")?;
            let mut params: Vec<(String, Option<Expr>)> = Vec::new();
            if self.peek() != Some(&Token::RParen) {
                loop {
                    let pname = match self.next() {
                        Some(Token::Ident(n)) => n,
                        _ => return Err(self.err("macro parameter must be a name".to_string())),
                    };
                    let default = if self.peek() == Some(&Token::Eq) {
                        self.pos += 1;
                        Some(self.parse_pipe()?)
                    } else {
                        None
                    };
                    params.push((pname, default));
                    if self.peek() == Some(&Token::Comma) {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
            }
            self.expect(&Token::RParen, "')' after macro parameters")?;
            self.expect(&Token::Eq, "'=' before macro body")?;
            let body = self.parse_pipe()?;
            self.expect_eof()?;
            return Ok(Statement::Def(name, MacroDef { params, body }));
        }
        // name = expr
        if let (Some(Token::Ident(name)), Some(Token::Eq)) = (self.peek(), self.peek_at(1)) {
            let name = name.clone();
            self.pos += 2;
            let value = self.parse_pipe()?;
            self.expect_eof()?;
            return Ok(Statement::Assign(name, value));
        }
        let value = self.parse_pipe()?;
        self.expect_eof()?;
        Ok(Statement::Bare(value))
    }

    fn parse_pipe(&mut self) -> Result<Expr, EvalError> {
        let lhs = self.parse_additive()?;
        if self.peek() != Some(&Token::Pipe) {
            return Ok(lhs);
        }
        let mut stages = Vec::new();
        while self.peek() == Some(&Token::Pipe) {
            self.pos += 1;
            stages.push(self.parse_stage()?);
        }
        Ok(Expr::Pipe {
            value: Box::new(lhs),
            stages,
        })
    }

    /// A pipe stage: a call, or a bare identifier (a zero-arg
    /// call; the evaluator refuses stage names that need more).
    fn parse_stage(&mut self) -> Result<Expr, EvalError> {
        match self.next() {
            Some(Token::Ident(name)) => {
                if self.peek() == Some(&Token::LParen) {
                    let (args, kwargs) = self.parse_call_args()?;
                    Ok(Expr::Call { name, args, kwargs })
                } else {
                    Ok(Expr::Call {
                        name,
                        args: Vec::new(),
                        kwargs: Vec::new(),
                    })
                }
            }
            _ => Err(self.err("pipe stage must be a call such as bevel(...)".to_string())),
        }
    }

    fn parse_additive(&mut self) -> Result<Expr, EvalError> {
        let mut lhs = self.parse_multiplicative()?;
        loop {
            let op = match self.peek() {
                Some(Token::Plus) => BinOp::Add,
                Some(Token::Minus) => BinOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_multiplicative()?;
            lhs = Expr::BinOp {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, EvalError> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => BinOp::Mul,
                Some(Token::Slash) => BinOp::Div,
                Some(Token::FloorDiv) => BinOp::FloorDiv,
                Some(Token::Percent) => BinOp::Mod,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_unary()?;
            lhs = Expr::BinOp {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, EvalError> {
        if self.peek() == Some(&Token::Minus) {
            self.pos += 1;
            let inner = self.parse_unary()?;
            return Ok(Expr::Neg(Box::new(inner)));
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, EvalError> {
        let mut expr = self.parse_atom()?;
        loop {
            match self.peek() {
                Some(Token::LParen) => {
                    let name = match &expr {
                        Expr::Ident(n) => n.clone(),
                        _ => {
                            return Err(self.err("only a named function can be called".to_string()));
                        }
                    };
                    let (args, kwargs) = self.parse_call_args()?;
                    expr = Expr::Call { name, args, kwargs };
                }
                Some(Token::LBracket) => {
                    self.pos += 1;
                    let index = self.parse_pipe()?;
                    self.expect(&Token::RBracket, "']' after index")?;
                    expr = Expr::Index {
                        base: Box::new(expr),
                        index: Box::new(index),
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    /// `(a, b, key=value, ...)` — the opening paren is current.
    fn parse_call_args(&mut self) -> Result<CallArgs, EvalError> {
        self.enter()?;
        self.expect(&Token::LParen, "'('")?;
        let mut args = Vec::new();
        let mut kwargs: Vec<(String, Expr)> = Vec::new();
        if self.peek() == Some(&Token::RParen) {
            self.pos += 1;
            self.depth -= 1;
            return Ok((args, kwargs));
        }
        loop {
            let is_kw = matches!(
                (self.peek(), self.peek_at(1)),
                (Some(Token::Ident(_)), Some(Token::Eq))
            );
            if is_kw {
                let key = match self.next() {
                    Some(Token::Ident(k)) => k,
                    _ => unreachable!("checked above"),
                };
                self.pos += 1; // '='
                let value = self.parse_pipe()?;
                if kwargs.iter().any(|(k, _)| *k == key) {
                    return Err(self.err(format!("duplicate keyword argument '{key}'")));
                }
                kwargs.push((key, value));
            } else {
                if !kwargs.is_empty() {
                    return Err(self.err("positional argument after keyword argument".to_string()));
                }
                args.push(self.parse_pipe()?);
            }
            if self.peek() == Some(&Token::Comma) {
                self.pos += 1;
                if self.peek() == Some(&Token::RParen) {
                    break;
                }
            } else {
                break;
            }
        }
        self.expect(&Token::RParen, "')' after arguments")?;
        self.depth -= 1;
        Ok((args, kwargs))
    }

    fn parse_atom(&mut self) -> Result<Expr, EvalError> {
        match self.next() {
            Some(Token::Num(v)) => Ok(Expr::Num(v)),
            Some(Token::Str(s)) => Ok(Expr::Str(s)),
            Some(Token::Ident(name)) => match name.as_str() {
                "true" => Ok(Expr::Bool(true)),
                "false" => Ok(Expr::Bool(false)),
                _ => Ok(Expr::Ident(name)),
            },
            Some(Token::LParen) => {
                self.enter()?;
                if self.peek() == Some(&Token::RParen) {
                    self.pos += 1;
                    self.depth -= 1;
                    return Err(self.err("empty parentheses are not a value".to_string()));
                }
                let first = self.parse_pipe()?;
                if self.peek() != Some(&Token::Comma) {
                    self.expect(&Token::RParen, "')'")?;
                    self.depth -= 1;
                    return Ok(first);
                }
                let mut items = vec![first];
                while self.peek() == Some(&Token::Comma) {
                    self.pos += 1;
                    if self.peek() == Some(&Token::RParen) {
                        break;
                    }
                    items.push(self.parse_pipe()?);
                }
                self.expect(&Token::RParen, "')' after tuple")?;
                self.depth -= 1;
                Ok(Expr::Tuple(items))
            }
            Some(Token::LBracket) => {
                self.enter()?;
                if self.peek() == Some(&Token::RBracket) {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Expr::List(Vec::new()));
                }
                let first = self.parse_pipe()?;
                if matches!(self.peek(), Some(Token::Ident(k)) if k == "for") {
                    self.pos += 1; // 'for'
                    let vars = self.parse_loop_vars()?;
                    match self.next() {
                        Some(Token::Ident(k)) if k == "in" => {}
                        _ => return Err(self.err("expected 'in' in comprehension".to_string())),
                    }
                    let iter = self.parse_pipe()?;
                    self.expect(&Token::RBracket, "']' after comprehension")?;
                    self.depth -= 1;
                    return Ok(Expr::Comprehension {
                        body: Box::new(first),
                        vars,
                        iter: Box::new(iter),
                    });
                }
                let mut items = vec![first];
                while self.peek() == Some(&Token::Comma) {
                    self.pos += 1;
                    if self.peek() == Some(&Token::RBracket) {
                        break;
                    }
                    items.push(self.parse_pipe()?);
                }
                self.expect(&Token::RBracket, "']' after list")?;
                self.depth -= 1;
                Ok(Expr::List(items))
            }
            Some(tok) => Err(self.err(format!("unexpected token {tok:?}"))),
            None => Err(self.err("unexpected end of statement".to_string())),
        }
    }

    /// Comprehension loop variables: `x` or `(a, b)` / `(a, b, c)`.
    fn parse_loop_vars(&mut self) -> Result<Vec<String>, EvalError> {
        match self.next() {
            Some(Token::Ident(n)) => Ok(vec![n]),
            Some(Token::LParen) => {
                let mut vars = Vec::new();
                loop {
                    match self.next() {
                        Some(Token::Ident(n)) => vars.push(n),
                        _ => return Err(self.err("loop variable must be a name".to_string())),
                    }
                    if self.peek() == Some(&Token::Comma) {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                self.expect(&Token::RParen, "')' after loop variables")?;
                if vars.len() < 2 || vars.len() > 3 {
                    return Err(self.err("loop destructuring takes 2 or 3 names".to_string()));
                }
                Ok(vars)
            }
            _ => Err(self.err("expected a loop variable after 'for'".to_string())),
        }
    }
}

// ---------------------------------------------------------------------------
// Evaluation context: the working state of one script.

struct Ctx {
    /// Working clone of the document (parts + vars + scalars).
    doc: Document,
    /// Local scopes, outermost first: frame 0 is the script
    /// scope (holds `_`-prefixed script-locals); macro and
    /// comprehension frames are pushed on top.
    scopes: Vec<BTreeMap<String, Value>>,
    macros: BTreeMap<String, MacroDef>,
    /// Script-local checkpoints: snapshots of the working
    /// document taken by `checkpoint()` during this script.
    /// (Session checkpoints set through `Session::checkpoint`
    /// between scripts are reached by name through
    /// `session_checkpoints` + `rollback_request`.)
    checkpoints: BTreeMap<String, Document>,
    /// Names of checkpoints held by the session itself.
    session_checkpoints: Vec<String>,
    /// Working unit symbol (validated against the unit table).
    unit: String,
    /// Set by `undo()` / by `rollback()` to a session
    /// checkpoint: `eval_script` performs the act on the real
    /// session after the statement and re-bases the working
    /// document onto the result (see eval_script).
    undo_requests: usize,
    rollback_request: Option<String>,
    /// Observation lines contributed by bare `section(...)`
    /// statements, appended to the report at commit.
    extra_observations: Vec<String>,
    /// Part names bound by assignment, in order, deduplicated.
    bound: Vec<String>,
    comprehension_steps: usize,
    macro_calls: usize,
    macro_depth: usize,
    line: usize,
}

impl Ctx {
    fn err(&self, msg: String) -> EvalError {
        rt(self.line, msg)
    }

    fn op_err(&self, e: OpError) -> EvalError {
        rt(self.line, format!("{e}"))
    }

    fn lookup(&self, name: &str) -> Option<Value> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.get(name) {
                return Some(v.clone());
            }
        }
        if let Some(v) = self.doc.var(name) {
            return Some(var_to_value(v));
        }
        if let Some(part) = self.doc.part(name) {
            return Some(Value::Mesh(part));
        }
        if let Some(s) = self.doc.scalar(name) {
            return Some(Value::Num(s));
        }
        if name == "pi" {
            return Some(Value::Num(std::f64::consts::PI));
        }
        None
    }
}

// ---------------------------------------------------------------------------
// The Session evaluator.

impl Session {
    /// Evaluate one Sculta-Pipe script as a single transaction
    /// (see the module docs for the commit discipline).
    pub fn eval_script(&mut self, src: &str) -> Result<EvalReport, EvalError> {
        let stmts = logical_lines(src);
        if stmts.len() > MAX_STATEMENTS {
            let line = stmts[MAX_STATEMENTS].line;
            return Err(EvalError::Parse {
                line,
                msg: format!(
                    "statement budget exceeded: {} statements (limit {MAX_STATEMENTS})",
                    stmts.len()
                ),
            });
        }
        // `base_doc` is the document the commit diff is taken
        // against. It is re-based if an in-script `undo()` or a
        // rollback to a session checkpoint goes through the
        // real session mid-script (those acts are stack acts of
        // the session itself; the working edits made earlier in
        // the same script are discarded by the re-base, and the
        // act is NOT undone if the script later fails — the
        // documented price of a stack act inside a transaction).
        let mut base_doc = self.document().clone();
        let mut ctx = Ctx {
            doc: base_doc.clone(),
            scopes: vec![BTreeMap::new()],
            macros: BTreeMap::new(),
            checkpoints: BTreeMap::new(),
            session_checkpoints: self
                .checkpoint_names()
                .iter()
                .map(|s| s.to_string())
                .collect(),
            unit: self.unit_symbol().to_string(),
            undo_requests: 0,
            rollback_request: None,
            extra_observations: Vec::new(),
            bound: Vec::new(),
            comprehension_steps: 0,
            macro_calls: 0,
            macro_depth: 0,
            line: 1,
        };
        for stmt in &stmts {
            ctx.line = stmt.line;
            let toks = tokenize(&stmt.text, stmt.line)?;
            if toks.is_empty() {
                continue;
            }
            let mut parser = Parser::new(toks, stmt.line);
            let statement = parser.parse_statement()?;
            match statement {
                Statement::Def(name, def) => {
                    ctx.macros.insert(name, def);
                }
                Statement::Assign(name, expr) => {
                    let value = eval_expr(&mut ctx, &expr)?;
                    bind_value(&mut ctx, &name, value)?;
                }
                Statement::Bare(expr) => {
                    // A bare `section(part, z)` statement also
                    // contributes an observation line (the
                    // section's own compact line) to the report.
                    let section_label = match &expr {
                        Expr::Call { name, args, .. } if name == "section" => {
                            Some(section_label(args))
                        }
                        _ => None,
                    };
                    let value = eval_expr(&mut ctx, &expr)?;
                    if let (Some(label), Value::Mesh(mesh)) = (section_label, &value) {
                        ctx.extra_observations.push(observe_line(&label, mesh));
                    }
                }
            }
            // Perform any stack act the statement requested and
            // re-base the transaction onto the result.
            if let Some(tag) = ctx.rollback_request.take() {
                if let Err(e) = self.restore_checkpoint(&tag) {
                    return Err(rt(ctx.line, format!("rollback(): {e}")));
                }
                base_doc = self.document().clone();
                ctx.doc = base_doc.clone();
                ctx.bound.clear();
            }
            while ctx.undo_requests > 0 {
                ctx.undo_requests -= 1;
                if !self.undo() {
                    return Err(rt(ctx.line, "undo(): nothing to undo".to_string()));
                }
                base_doc = self.document().clone();
                ctx.doc = base_doc.clone();
                ctx.bound.clear();
            }
        }

        // Commit: diff the working document against the base.
        let mut children: Vec<Command> = Vec::new();
        let mut touched: Vec<(String, Arc<Mesh>)> = Vec::new();
        let mut part_names: BTreeSet<&str> = BTreeSet::new();
        part_names.extend(base_doc.part_names());
        part_names.extend(ctx.doc.part_names());
        for name in part_names {
            let before = base_doc.part(name);
            let after = ctx.doc.part(name);
            match (before, after) {
                (None, Some(after)) => {
                    touched.push((name.to_string(), after.clone()));
                    children.push(Command::BindPart {
                        name: name.to_string(),
                        before: None,
                        after,
                    });
                }
                (Some(before), Some(after)) => {
                    if !Arc::ptr_eq(&before, &after) {
                        touched.push((name.to_string(), after.clone()));
                        children.push(Command::ApplyStage {
                            target: name.to_string(),
                            stage: "script".to_string(),
                            before: Some(before),
                            after,
                        });
                    }
                }
                (Some(before), None) => {
                    children.push(Command::RemovePart {
                        name: name.to_string(),
                        before,
                    });
                }
                (None, None) => {}
            }
        }
        // Texture-table diff: an `image()` bind or a GLB
        // import landing in this script commits as one
        // SetTextureTables child, so the bind undoes exactly.
        if base_doc.images() != ctx.doc.images() || base_doc.samplers() != ctx.doc.samplers() {
            children.push(Command::SetTextureTables {
                before_images: base_doc.images().to_vec(),
                before_samplers: base_doc.samplers().to_vec(),
                after_images: ctx.doc.images().to_vec(),
                after_samplers: ctx.doc.samplers().to_vec(),
            });
        }
        // Skeleton/animation-table diffs, same discipline:
        // a `skeleton()` / `animate()` bind or a GLB import
        // landing in this script commits as table children.
        if base_doc.skeletons() != ctx.doc.skeletons() {
            children.push(Command::SetSkeletonTables {
                before: base_doc.skeletons().to_vec(),
                after: ctx.doc.skeletons().to_vec(),
            });
        }
        if base_doc.animations() != ctx.doc.animations() {
            children.push(Command::SetAnimations {
                before: base_doc.animations().to_vec(),
                after: ctx.doc.animations().to_vec(),
            });
        }
        let mut var_names: BTreeSet<&str> = BTreeSet::new();
        var_names.extend(base_doc.var_names());
        var_names.extend(ctx.doc.var_names());
        for key in var_names {
            let before = base_doc.var(key).cloned();
            let after = ctx.doc.var(key).cloned();
            match (before, after) {
                (b, Some(a)) if b.as_ref() != Some(&a) => {
                    children.push(Command::SetVar {
                        key: key.to_string(),
                        before: b,
                        after: a,
                    });
                }
                (Some(b), None) => {
                    children.push(Command::RemoveVar {
                        key: key.to_string(),
                        before: b,
                    });
                }
                _ => {}
            }
        }

        // Strict invariant gate over every touched part.
        if self.is_strict() {
            for (name, mesh) in &touched {
                let report = check_invariants(mesh);
                if !report.ok() {
                    return Err(rt(
                        ctx.line,
                        format!(
                            "invariant gate refused part '{name}': {}",
                            report.failures.join("; ")
                        ),
                    ));
                }
            }
            // Document-visible validation: skin bindings
            // resolve against the skeleton table (joint
            // indices in range) and every animation channel
            // targets something that exists.
            for name in ctx.doc.part_names() {
                if let Some(mesh) = ctx.doc.part(name)
                    && let Err(e) =
                        check_skin_binding(name, mesh.as_ref(), ctx.doc.skeletons())
                {
                    return Err(rt(ctx.line, format!("invariant gate refused: {e}")));
                }
            }
            if !ctx.doc.animations().is_empty() {
                let lookup = |n: &str| ctx.doc.part(n);
                for anim in ctx.doc.animations() {
                    if let Err(e) = check_animation(anim, &lookup, ctx.doc.skeletons()) {
                        return Err(rt(ctx.line, format!("invariant gate refused: {e}")));
                    }
                }
            }
        }

        // Commit through the session's one entry point. A
        // script whose net document effect is empty (queries,
        // checkpoint-only, unit-only) does not touch the stack:
        // commit_working is called only when the working
        // document actually differs from the base (or carries
        // diff children), so the composite is never empty
        // noise. The unit change, when any, is applied through
        // the session's own accessor.
        if !children.is_empty() || ctx.doc != base_doc {
            let composite = Command::Composite {
                label: "eval-script".to_string(),
                children,
            };
            self.commit_working(ctx.doc.clone(), composite);
        }
        if ctx.unit != self.unit_symbol() {
            self.set_unit_symbol(ctx.unit.clone());
        }
        let mut observations: Vec<String> =
            self.observe(None).lines().map(|l| l.to_string()).collect();
        observations.extend(ctx.extra_observations.iter().cloned());
        Ok(EvalReport {
            bound: ctx.bound,
            observations,
        })
    }

    /// Compact per-part observation lines:
    /// `name V=<verts> F=<faces> vol=<v> bbox=<min>..<max> WT=ok|OPEN`.
    /// `WT=ok` exactly when [`check_invariants`] reports no
    /// failures for the part. With `part`, only that part's
    /// line (or a not-found line); without, every part in name
    /// order, or `parts=0` for an empty document.
    pub fn observe(&self, part: Option<&str>) -> String {
        let doc = self.document();
        match part {
            Some(name) => match doc.part(name) {
                Some(mesh) => observe_line(name, &mesh),
                None => format!("part {name} not found"),
            },
            None => {
                let mut lines = Vec::new();
                for name in doc.part_names() {
                    if let Some(mesh) = doc.part(name) {
                        lines.push(observe_line(name, &mesh));
                    }
                }
                if !doc.images().is_empty() || !doc.samplers().is_empty() {
                    let mut census = format!(
                        "images={} samplers={}",
                        doc.images().len(),
                        doc.samplers().len()
                    );
                    for img in doc.images() {
                        let dims = match img.dimensions() {
                            Some((w, h)) => format!("{w}x{h}"),
                            None => "?x?".to_string(),
                        };
                        census.push_str(&format!(
                            " [{}: {} {} {}B]",
                            img.name,
                            dims,
                            img.mime,
                            img.bytes.len()
                        ));
                    }
                    lines.push(census);
                }
                if !doc.skeletons().is_empty() {
                    let mut census = format!("skeletons={}", doc.skeletons().len());
                    for skel in doc.skeletons() {
                        census.push_str(&format!(
                            " [{}: joints={}]",
                            skel.name,
                            skel.joints.len()
                        ));
                    }
                    lines.push(census);
                }
                if !doc.animations().is_empty() {
                    let mut census = format!("animations={}", doc.animations().len());
                    for anim in doc.animations() {
                        census.push_str(&format!(
                            " [{}: channels={} dur={}]",
                            anim.name,
                            anim.channels.len(),
                            anim.duration()
                        ));
                    }
                    lines.push(census);
                }
                if lines.is_empty() {
                    "parts=0".to_string()
                } else {
                    lines.join("\n")
                }
            }
        }
    }
}

/// The observation label for a bare `section(part, z)`
/// statement: `section:<part>@<z>` when both read off the
/// syntax, else just `section`.
fn section_label(args: &[Expr]) -> String {
    let part = match args.first() {
        Some(Expr::Ident(name)) => name.clone(),
        Some(Expr::Str(name)) => name.clone(),
        _ => "part".to_string(),
    };
    match args.get(1) {
        Some(Expr::Num(z)) => format!("section:{part}@{z}"),
        _ => format!("section:{part}"),
    }
}

fn observe_line(name: &str, mesh: &Mesh) -> String {
    let report = check_invariants(mesh);
    let wt = if report.ok() { "ok" } else { "OPEN" };
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &mesh.verts {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(v[axis]);
            hi[axis] = hi[axis].max(v[axis]);
        }
    }
    if mesh.verts.is_empty() {
        lo = [0.0; 3];
        hi = [0.0; 3];
    }
    let uv = match &mesh.uvs {
        Some(uvs) => format!(" UV={}", uvs.len()),
        None => " UV=-".to_string(),
    };
    let uv1 = match &mesh.uvs1 {
        Some(uvs) => format!(" UV1={}", uvs.len()),
        None => String::new(),
    };
    // Skin census: `SKIN[<skeleton index>: bound=B unbound=U]`
    // (bound = rows with any influence; unbound = all-zero
    // rows).
    let mut skin_seg = String::new();
    if let Some(si) = mesh.skin {
        let (mut bound, mut unbound) = (0usize, 0usize);
        if let Some(rows) = &mesh.skin_weights {
            for row in rows {
                if row.iter().any(|w| *w != 0.0) {
                    bound += 1;
                } else {
                    unbound += 1;
                }
            }
        }
        skin_seg = format!(" SKIN[{si}: bound={bound} unbound={unbound}]");
    }
    // Per-material texture-slot census: `TEX[mat:base+mr+..]`.
    let mut tex = String::new();
    for mat in &mesh.materials {
        let mut slots: Vec<&str> = Vec::new();
        if mat.base_color_map.is_some() {
            slots.push("base");
        }
        if mat.metallic_roughness_map.is_some() {
            slots.push("mr");
        }
        if mat.normal_map.is_some() {
            slots.push("normal");
        }
        if mat.emissive_map.is_some() {
            slots.push("emissive");
        }
        if mat.occlusion_map.is_some() {
            slots.push("occlusion");
        }
        if !slots.is_empty() {
            tex.push_str(&format!(" TEX[{}:{}]", mat.name, slots.join("+")));
        }
    }
    // Morph census: `MORPH[name=w,...]` with the default
    // weights (0 when the weights vector is empty).
    let mut morph = String::new();
    if !mesh.targets.is_empty() {
        let parts: Vec<String> = mesh
            .targets
            .iter()
            .enumerate()
            .map(|(i, t)| format!("{}={}", t.name, mesh.weights.get(i).copied().unwrap_or(0.0)))
            .collect();
        morph = format!(" MORPH[{}]", parts.join(","));
    }
    format!(
        "{name} V={} F={} vol={:.6} bbox=({:.3},{:.3},{:.3})..({:.3},{:.3},{:.3}) WT={wt}{uv}{uv1}{tex}{morph}{skin_seg}",
        mesh.verts.len(),
        mesh.faces.len(),
        mesh.signed_volume(),
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
    )
}

/// Bind an evaluated assignment value: meshes become parts
/// (unless `_`-prefixed, which stays script-local), everything
/// else becomes a document var. Binding a name clears any
/// binding of the other kind under the same name.
fn bind_value(ctx: &mut Ctx, name: &str, value: Value) -> Result<(), EvalError> {
    if let Some(local) = name.strip_prefix('_') {
        let _ = local;
        ctx.scopes[0].insert(name.to_string(), value);
        return Ok(());
    }
    match value {
        Value::Mesh(mesh) => {
            ctx.doc.remove_var(name);
            ctx.doc.insert_part(name, mesh);
            if !ctx.bound.iter().any(|b| b == name) {
                ctx.bound.push(name.to_string());
            }
        }
        other => {
            let var = value_to_var(&other).ok_or_else(|| {
                ctx.err(format!("value for '{name}' cannot be stored as a variable"))
            })?;
            ctx.doc.remove_part(name);
            ctx.doc.set_var(name, var);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Expression evaluation.

fn eval_expr(ctx: &mut Ctx, expr: &Expr) -> Result<Value, EvalError> {
    match expr {
        Expr::Num(v) => Ok(Value::Num(*v)),
        Expr::Str(s) => Ok(Value::Str(s.clone())),
        Expr::Bool(b) => Ok(Value::Bool(*b)),
        Expr::Ident(name) => ctx
            .lookup(name)
            .ok_or_else(|| ctx.err(format!("unknown identifier '{name}'"))),
        Expr::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(eval_expr(ctx, item)?);
            }
            Ok(Value::List(out))
        }
        Expr::Tuple(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(eval_expr(ctx, item)?);
            }
            if out.len() == 3
                && let (Value::Num(x), Value::Num(y), Value::Num(z)) = (&out[0], &out[1], &out[2])
            {
                return Ok(Value::Vec3([*x, *y, *z]));
            }
            Ok(Value::List(out))
        }
        Expr::Comprehension { body, vars, iter } => {
            let iter_value = eval_expr(ctx, iter)?;
            let items = match iter_value {
                Value::List(items) => items,
                other => {
                    return Err(ctx.err(format!(
                        "comprehension iterates a list, got {}",
                        type_name(&other)
                    )));
                }
            };
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                ctx.comprehension_steps += 1;
                if ctx.comprehension_steps > MAX_COMPREHENSION_STEPS {
                    return Err(ctx.err(format!(
                        "comprehension step budget exceeded (limit {MAX_COMPREHENSION_STEPS})"
                    )));
                }
                let mut frame: BTreeMap<String, Value> = BTreeMap::new();
                if vars.len() == 1 {
                    frame.insert(vars[0].clone(), item);
                } else {
                    let parts: Vec<Value> = match &item {
                        Value::List(parts) => parts.clone(),
                        Value::Vec3(p) => p.iter().map(|c| Value::Num(*c)).collect(),
                        other => {
                            return Err(ctx.err(format!(
                                "comprehension cannot destructure {} into {} names",
                                type_name(other),
                                vars.len()
                            )));
                        }
                    };
                    if parts.len() != vars.len() {
                        return Err(ctx.err(format!(
                            "comprehension destructures {} values into {} names",
                            parts.len(),
                            vars.len()
                        )));
                    }
                    for (name, value) in vars.iter().zip(parts) {
                        frame.insert(name.clone(), value);
                    }
                }
                ctx.scopes.push(frame);
                let result = eval_expr(ctx, body);
                ctx.scopes.pop();
                out.push(result?);
            }
            Ok(Value::List(out))
        }
        Expr::Call { .. } => eval_call(ctx, expr, None),
        Expr::Pipe { value, stages } => {
            let mut current = eval_expr(ctx, value)?;
            for stage in stages {
                current = eval_call(ctx, stage, Some(current))?;
            }
            Ok(current)
        }
        Expr::Neg(inner) => match eval_expr(ctx, inner)? {
            Value::Num(v) => Ok(Value::Num(finite(ctx.line, "negation", -v)?)),
            Value::Vec3(p) => Ok(Value::Vec3([-p[0], -p[1], -p[2]])),
            other => Err(ctx.err(format!("cannot negate {}", type_name(&other)))),
        },
        Expr::BinOp { op, lhs, rhs } => {
            let l = eval_expr(ctx, lhs)?;
            let r = eval_expr(ctx, rhs)?;
            eval_binop(ctx, *op, l, r)
        }
        Expr::Index { base, index } => {
            let base = eval_expr(ctx, base)?;
            let index = eval_expr(ctx, index)?;
            let i = as_int(ctx, &index, "index")?;
            match &base {
                Value::List(items) => {
                    let idx = wrap_index(i, items.len()).ok_or_else(|| {
                        ctx.err(format!(
                            "index {i} out of range for list of length {}",
                            items.len()
                        ))
                    })?;
                    Ok(items[idx].clone())
                }
                Value::Vec3(p) => {
                    let idx = wrap_index(i, 3)
                        .ok_or_else(|| ctx.err(format!("index {i} out of range for a 3-vector")))?;
                    Ok(Value::Num(p[idx]))
                }
                other => Err(ctx.err(format!("cannot index {}", type_name(other)))),
            }
        }
    }
}

fn wrap_index(i: i64, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let len = len as i64;
    let idx = if i < 0 { len + i } else { i };
    if idx < 0 || idx >= len {
        None
    } else {
        Some(idx as usize)
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Num(_) => "a number",
        Value::Str(_) => "a string",
        Value::Bool(_) => "a bool",
        Value::List(_) => "a list",
        Value::Vec3(_) => "a vec3",
        Value::Mesh(_) => "a mesh",
    }
}

fn eval_binop(ctx: &mut Ctx, op: BinOp, l: Value, r: Value) -> Result<Value, EvalError> {
    // String concatenation: either side a string joins both.
    if op == BinOp::Add && (matches!(l, Value::Str(_)) || matches!(r, Value::Str(_))) {
        let joined = format!("{}{}", display_value(ctx, &l)?, display_value(ctx, &r)?);
        if joined.len() > MAX_STRING_JOIN {
            return Err(ctx.err(
                "string concatenation budget exceeded (limit 16 MiB of joined text)".to_string(),
            ));
        }
        return Ok(Value::Str(joined));
    }
    // List concatenation.
    if op == BinOp::Add
        && let (Value::List(a), Value::List(b)) = (&l, &r)
    {
        let mut out = a.clone();
        out.extend(b.iter().cloned());
        return Ok(Value::List(out));
    }
    match (&l, &r) {
        (Value::Num(a), Value::Num(b)) => {
            let v = num_binop(ctx, op, *a, *b)?;
            Ok(Value::Num(v))
        }
        (Value::Vec3(a), Value::Vec3(b)) => match op {
            BinOp::Add => Ok(Value::Vec3([
                finite(ctx.line, "+", a[0] + b[0])?,
                finite(ctx.line, "+", a[1] + b[1])?,
                finite(ctx.line, "+", a[2] + b[2])?,
            ])),
            BinOp::Sub => Ok(Value::Vec3([
                finite(ctx.line, "-", a[0] - b[0])?,
                finite(ctx.line, "-", a[1] - b[1])?,
                finite(ctx.line, "-", a[2] - b[2])?,
            ])),
            _ => Err(ctx.err(format!(
                "operator {} does not apply to two vec3 values",
                op.symbol()
            ))),
        },
        (Value::Vec3(a), Value::Num(s)) => match op {
            BinOp::Mul => Ok(Value::Vec3([
                finite(ctx.line, "*", a[0] * s)?,
                finite(ctx.line, "*", a[1] * s)?,
                finite(ctx.line, "*", a[2] * s)?,
            ])),
            BinOp::Div => {
                if *s == 0.0 {
                    return Err(ctx.err("division by zero".to_string()));
                }
                Ok(Value::Vec3([
                    finite(ctx.line, "/", a[0] / s)?,
                    finite(ctx.line, "/", a[1] / s)?,
                    finite(ctx.line, "/", a[2] / s)?,
                ]))
            }
            _ => Err(ctx.err(format!(
                "operator {} does not apply to a vec3 and a number",
                op.symbol()
            ))),
        },
        (Value::Num(s), Value::Vec3(b)) if op == BinOp::Mul => Ok(Value::Vec3([
            finite(ctx.line, "*", s * b[0])?,
            finite(ctx.line, "*", s * b[1])?,
            finite(ctx.line, "*", s * b[2])?,
        ])),
        _ => Err(ctx.err(format!(
            "operator {} does not apply to {} and {}",
            op.symbol(),
            type_name(&l),
            type_name(&r)
        ))),
    }
}

fn num_binop(ctx: &Ctx, op: BinOp, a: f64, b: f64) -> Result<f64, EvalError> {
    let v = match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => {
            if b == 0.0 {
                return Err(ctx.err("division by zero".to_string()));
            }
            a / b
        }
        BinOp::FloorDiv => {
            if b == 0.0 {
                return Err(ctx.err("floor division by zero".to_string()));
            }
            (a / b).floor()
        }
        BinOp::Mod => {
            if b == 0.0 {
                return Err(ctx.err("remainder by zero".to_string()));
            }
            // Floored remainder: the result takes the sign of b.
            a - b * (a / b).floor()
        }
    };
    finite(ctx.line, &format!("operator {}", op.symbol()), v)
}

/// How a value reads when joined into a string: integral
/// numbers print without a fraction.
fn display_value(ctx: &Ctx, v: &Value) -> Result<String, EvalError> {
    match v {
        Value::Str(s) => Ok(s.clone()),
        Value::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
                Ok(format!("{}", *n as i64))
            } else {
                Ok(format!("{n}"))
            }
        }
        Value::Bool(b) => Ok(b.to_string()),
        other => Err(ctx.err(format!("cannot join {} into a string", type_name(other)))),
    }
}

// ---------------------------------------------------------------------------
// Call arguments and value coercion.

struct Args {
    pos: Vec<Value>,
    kw: BTreeMap<String, Value>,
}

impl Args {
    fn check_kw(&self, ctx: &Ctx, fname: &str, allowed: &[&str]) -> Result<(), EvalError> {
        for key in self.kw.keys() {
            if !allowed.contains(&key.as_str()) {
                return Err(ctx.err(format!("{fname}() got unknown keyword argument '{key}'")));
            }
        }
        Ok(())
    }

    fn pos_num(&self, ctx: &Ctx, fname: &str, i: usize, arg: &str) -> Result<f64, EvalError> {
        match self.pos.get(i) {
            Some(v) => as_num(ctx, v, &format!("{fname}() argument '{arg}'")),
            None => Err(ctx.err(format!(
                "{fname}() is missing argument '{arg}' (position {})",
                i + 1
            ))),
        }
    }

    fn opt_pos_num(
        &self,
        ctx: &Ctx,
        fname: &str,
        i: usize,
        arg: &str,
    ) -> Result<Option<f64>, EvalError> {
        match self.pos.get(i) {
            Some(v) => Ok(Some(as_num(
                ctx,
                v,
                &format!("{fname}() argument '{arg}'"),
            )?)),
            None => Ok(None),
        }
    }

    fn kw_num(&self, ctx: &Ctx, fname: &str, key: &str, default: f64) -> Result<f64, EvalError> {
        match self.kw.get(key) {
            Some(v) => as_num(ctx, v, &format!("{fname}() argument '{key}'")),
            None => Ok(default),
        }
    }

    fn opt_kw_num(&self, ctx: &Ctx, fname: &str, key: &str) -> Result<Option<f64>, EvalError> {
        match self.kw.get(key) {
            Some(v) => Ok(Some(as_num(
                ctx,
                v,
                &format!("{fname}() argument '{key}'"),
            )?)),
            None => Ok(None),
        }
    }

    /// A count argument given positionally or by keyword
    /// (`segs`, `rings`, ...), with a default.
    fn count(
        &self,
        ctx: &Ctx,
        fname: &str,
        pos: usize,
        key: &str,
        default: u32,
    ) -> Result<u32, EvalError> {
        let v = if let Some(v) = self.pos.get(pos) {
            Some(v.clone())
        } else {
            self.kw.get(key).cloned()
        };
        match v {
            Some(v) => {
                let n = as_num(ctx, &v, &format!("{fname}() argument '{key}'"))?;
                if n.fract() != 0.0 || n < 0.0 || n > u32::MAX as f64 {
                    return Err(ctx.err(format!(
                        "{fname}() argument '{key}' must be a whole number in range, got {n}"
                    )));
                }
                Ok(n as u32)
            }
            None => Ok(default),
        }
    }

    fn kw_bool(&self, ctx: &Ctx, fname: &str, key: &str, default: bool) -> Result<bool, EvalError> {
        match self.kw.get(key) {
            Some(v) => as_bool(ctx, v, &format!("{fname}() argument '{key}'")),
            None => Ok(default),
        }
    }

    fn pos_bool_at(
        &self,
        ctx: &Ctx,
        fname: &str,
        i: usize,
        key: &str,
        default: bool,
    ) -> Result<bool, EvalError> {
        if let Some(v) = self.pos.get(i) {
            return as_bool(ctx, v, &format!("{fname}() argument '{key}'"));
        }
        self.kw_bool(ctx, fname, key, default)
    }
}

fn as_num(ctx: &Ctx, v: &Value, what: &str) -> Result<f64, EvalError> {
    match v {
        Value::Num(n) => Ok(*n),
        other => Err(ctx.err(format!("{what} must be a number, got {}", type_name(other)))),
    }
}

fn as_int(ctx: &Ctx, v: &Value, what: &str) -> Result<i64, EvalError> {
    let n = as_num(ctx, v, what)?;
    if n.fract() != 0.0 || n.abs() > 9_007_199_254_740_992.0 {
        return Err(ctx.err(format!("{what} must be a whole number, got {n}")));
    }
    Ok(n as i64)
}

fn as_bool(ctx: &Ctx, v: &Value, what: &str) -> Result<bool, EvalError> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::Num(n) => Ok(*n != 0.0),
        other => Err(ctx.err(format!("{what} must be a bool, got {}", type_name(other)))),
    }
}

fn as_str<'a>(ctx: &Ctx, v: &'a Value, what: &str) -> Result<&'a str, EvalError> {
    match v {
        Value::Str(s) => Ok(s),
        other => Err(ctx.err(format!("{what} must be a string, got {}", type_name(other)))),
    }
}

fn as_mesh(ctx: &Ctx, v: &Value, what: &str) -> Result<Arc<Mesh>, EvalError> {
    match v {
        Value::Mesh(m) => Ok(m.clone()),
        Value::Str(name) => match ctx.doc.part(name) {
            Some(m) => Ok(m),
            None => Err(ctx.err(format!("{what}: part '{name}' does not exist"))),
        },
        other => Err(ctx.err(format!(
            "{what} must be a mesh or a part name, got {}",
            type_name(other)
        ))),
    }
}

/// A 3D point from a Vec3 or a list of three numbers.
fn as_vec3(ctx: &Ctx, v: &Value, what: &str) -> Result<[f64; 3], EvalError> {
    match v {
        Value::Vec3(p) => Ok(*p),
        Value::List(items) if items.len() == 3 => Ok([
            as_num(ctx, &items[0], what)?,
            as_num(ctx, &items[1], what)?,
            as_num(ctx, &items[2], what)?,
        ]),
        other => Err(ctx.err(format!(
            "{what} must be a 3-coordinate point, got {}",
            type_name(other)
        ))),
    }
}

/// A 2D point from a list of two numbers.
fn as_vec2(ctx: &Ctx, v: &Value, what: &str) -> Result<(f64, f64), EvalError> {
    match v {
        Value::List(items) if items.len() == 2 => {
            Ok((as_num(ctx, &items[0], what)?, as_num(ctx, &items[1], what)?))
        }
        other => Err(ctx.err(format!(
            "{what} must be a 2-coordinate point, got {}",
            type_name(other)
        ))),
    }
}

fn as_points3(ctx: &Ctx, v: &Value, what: &str) -> Result<Vec<[f64; 3]>, EvalError> {
    match v {
        Value::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(as_vec3(ctx, item, what)?);
            }
            Ok(out)
        }
        other => Err(ctx.err(format!(
            "{what} must be a list of 3D points, got {}",
            type_name(other)
        ))),
    }
}

fn as_points2(ctx: &Ctx, v: &Value, what: &str) -> Result<Vec<(f64, f64)>, EvalError> {
    match v {
        Value::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(as_vec2(ctx, item, what)?);
            }
            Ok(out)
        }
        other => Err(ctx.err(format!(
            "{what} must be a list of 2D points, got {}",
            type_name(other)
        ))),
    }
}

fn axis_of(ctx: &Ctx, v: &Value, what: &str) -> Result<Axis, EvalError> {
    match as_str(ctx, v, what)? {
        "x" | "X" => Ok(Axis::X),
        "y" | "Y" => Ok(Axis::Y),
        "z" | "Z" => Ok(Axis::Z),
        other => Err(ctx.err(format!(
            "{what} must be \"x\", \"y\" or \"z\", got \"{other}\""
        ))),
    }
}

// ---------------------------------------------------------------------------
// Calls: special forms, macros, then builtins.

fn eval_call(ctx: &mut Ctx, expr: &Expr, piped: Option<Value>) -> Result<Value, EvalError> {
    let (name, arg_exprs, kw_exprs) = match expr {
        Expr::Call { name, args, kwargs } => (name.clone(), args, kwargs),
        _ => return Err(ctx.err("internal: call expected".to_string())),
    };

    // Special forms read their arguments as syntax, not values.
    match name.as_str() {
        "del" | "checkpoint" | "rollback" | "undo" | "units" if piped.is_none() => {
            return eval_special_form(ctx, &name, arg_exprs, kw_exprs);
        }
        _ => {}
    }

    // Macros shadow builtins and may run in pipe position (the
    // piped value becomes the first positional argument).
    if ctx.macros.contains_key(&name) {
        return eval_macro_call(ctx, &name, arg_exprs, kw_exprs, piped);
    }

    // Enum-valued arguments written bare (`axis=z`,
    // `align(z, min, 0)`) read as strings.
    let mut args = Args {
        pos: Vec::with_capacity(arg_exprs.len()),
        kw: BTreeMap::new(),
    };
    for (i, e) in arg_exprs.iter().enumerate() {
        let value = match (name.as_str(), i, e) {
            ("align", 0..=1, Expr::Ident(id)) => Value::Str(id.clone()),
            // Selector positions accept a bare identifier as
            // the selector name (`bevel(all, 0.004)`,
            // `extrude(top, 0.2)`, `mirror(x)`), equivalent to
            // the same string.
            (
                "bevel" | "extrude" | "inset" | "mirror" | "uv_project" | "bend" | "twist"
                | "taper",
                0,
                Expr::Ident(id),
            ) => Value::Str(id.clone()),
            _ => eval_expr(ctx, e)?,
        };
        args.pos.push(value);
    }
    for (key, e) in kw_exprs {
        let value = match (name.as_str(), key.as_str(), e) {
            ("cyl" | "radial" | "pattern_radial" | "uv_project", "axis", Expr::Ident(id)) => {
                Value::Str(id.clone())
            }
            ("mat", "faces", Expr::Ident(id)) => Value::Str(id.clone()),
            _ => eval_expr(ctx, e)?,
        };
        args.kw.insert(key.clone(), value);
    }

    if let Some(piped_value) = piped {
        let mesh = as_mesh(ctx, &piped_value, &format!("pipe input to {name}()"))?;
        return apply_stage(ctx, &name, mesh, &args);
    }
    call_builtin(ctx, &name, &args)
}

/// `del`, `checkpoint`, `rollback`, `undo`, `units`: statement
/// builtins that act on the working session state.
fn eval_special_form(
    ctx: &mut Ctx,
    name: &str,
    arg_exprs: &[Expr],
    kw_exprs: &[(String, Expr)],
) -> Result<Value, EvalError> {
    if !kw_exprs.is_empty() {
        return Err(ctx.err(format!("{name}() takes no keyword arguments")));
    }
    let one_string_arg = |ctx: &mut Ctx| -> Result<String, EvalError> {
        match arg_exprs {
            [Expr::Ident(id)] if name == "del" => Ok(id.clone()),
            [e] => {
                let v = eval_expr(ctx, e)?;
                Ok(as_str(ctx, &v, &format!("{name}() argument"))?.to_string())
            }
            _ => Err(ctx.err(format!("{name}() takes exactly one argument"))),
        }
    };
    match name {
        "del" => {
            let target = one_string_arg(ctx)?;
            if ctx.doc.part(&target).is_some() {
                ctx.doc.remove_part(&target);
            } else if ctx.doc.var(&target).is_some() {
                ctx.doc.remove_var(&target);
            } else if ctx.doc.scalar(&target).is_some() {
                ctx.doc.remove_scalar(&target);
            } else {
                return Err(ctx.err(format!("del(): nothing named '{target}' to delete")));
            }
            Ok(Value::Bool(true))
        }
        "checkpoint" => {
            let tag = one_string_arg(ctx)?;
            ctx.checkpoints.insert(tag, ctx.doc.clone());
            Ok(Value::Bool(true))
        }
        "rollback" => {
            let tag = one_string_arg(ctx)?;
            if let Some(snapshot) = ctx.checkpoints.get(&tag).cloned() {
                // A checkpoint set earlier in this same script:
                // restore the working document directly.
                ctx.doc = snapshot;
                Ok(Value::Bool(true))
            } else if ctx.session_checkpoints.iter().any(|t| t == &tag) {
                // A session checkpoint: eval_script performs the
                // restore on the real session after this
                // statement and re-bases the transaction.
                ctx.rollback_request = Some(tag);
                Ok(Value::Bool(true))
            } else {
                Err(ctx.err(format!("rollback(): checkpoint '{tag}' was never set")))
            }
        }
        "undo" => {
            if !arg_exprs.is_empty() {
                return Err(ctx.err("undo() takes no arguments".to_string()));
            }
            // Performed by eval_script on the real session after
            // this statement (a stack act; see eval_script).
            ctx.undo_requests += 1;
            Ok(Value::Bool(true))
        }
        "units" => {
            let symbol = one_string_arg(ctx)?;
            match unit_from(&symbol) {
                Some(_) => {
                    ctx.unit = symbol.to_lowercase();
                    Ok(Value::Bool(true))
                }
                None => Err(ctx.err(format!(
                    "units(): unknown unit '{symbol}' (want m, cm, mm, um, in or ft)"
                ))),
            }
        }
        _ => unreachable!("special forms are matched by name"),
    }
}

fn eval_macro_call(
    ctx: &mut Ctx,
    name: &str,
    arg_exprs: &[Expr],
    kw_exprs: &[(String, Expr)],
    piped: Option<Value>,
) -> Result<Value, EvalError> {
    ctx.macro_calls += 1;
    if ctx.macro_calls > MAX_MACRO_CALLS {
        return Err(ctx.err(format!(
            "macro call budget exceeded (limit {MAX_MACRO_CALLS})"
        )));
    }
    if ctx.macro_depth >= MAX_MACRO_DEPTH {
        return Err(ctx.err(format!(
            "macro nesting budget exceeded (limit {MAX_MACRO_DEPTH})"
        )));
    }
    let def = ctx.macros.get(name).expect("checked by caller").clone();
    let mut pos_values: Vec<Value> = Vec::new();
    if let Some(p) = piped {
        pos_values.push(p);
    }
    for e in arg_exprs {
        pos_values.push(eval_expr(ctx, e)?);
    }
    let mut kw_values: BTreeMap<String, Value> = BTreeMap::new();
    for (key, e) in kw_exprs {
        kw_values.insert(key.clone(), eval_expr(ctx, e)?);
    }
    let mut frame: BTreeMap<String, Value> = BTreeMap::new();
    for (i, (pname, default)) in def.params.iter().enumerate() {
        if let Some(v) = pos_values.get(i) {
            frame.insert(pname.clone(), v.clone());
        } else if let Some(v) = kw_values.remove(pname) {
            frame.insert(pname.clone(), v);
        } else if let Some(default_expr) = default {
            let v = eval_expr(ctx, default_expr)?;
            frame.insert(pname.clone(), v);
        } else {
            return Err(ctx.err(format!("macro {name}() is missing argument '{pname}'")));
        }
    }
    if pos_values.len() > def.params.len() {
        return Err(ctx.err(format!(
            "macro {name}() takes {} arguments, got {}",
            def.params.len(),
            pos_values.len()
        )));
    }
    if let Some((key, _)) = kw_values.iter().next() {
        return Err(ctx.err(format!(
            "macro {name}() got unknown keyword argument '{key}'"
        )));
    }
    ctx.macro_depth += 1;
    ctx.scopes.push(frame);
    let result = eval_expr(ctx, &def.body);
    ctx.scopes.pop();
    ctx.macro_depth -= 1;
    result
}

// ---------------------------------------------------------------------------
// Builtins in call position (no piped mesh).

fn call_builtin(ctx: &mut Ctx, name: &str, args: &Args) -> Result<Value, EvalError> {
    match name {
        // --- math -------------------------------------------------
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "abs" | "deg" | "rad"
        | "floor" | "ceil" | "round" => {
            let x = args.pos_num(ctx, name, 0, "x")?;
            let v = match name {
                "sqrt" => x.sqrt(),
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "asin" => x.asin(),
                "acos" => x.acos(),
                "atan" => x.atan(),
                "abs" => x.abs(),
                "deg" => x.to_degrees(),
                "rad" => x.to_radians(),
                "floor" => x.floor(),
                "ceil" => x.ceil(),
                // f64::round is half away from zero, as documented.
                "round" => x.round(),
                _ => unreachable!(),
            };
            Ok(Value::Num(finite(ctx.line, name, v)?))
        }
        "atan2" => {
            let y = args.pos_num(ctx, name, 0, "y")?;
            let x = args.pos_num(ctx, name, 1, "x")?;
            Ok(Value::Num(finite(ctx.line, name, y.atan2(x))?))
        }
        "pow" => {
            let base = args.pos_num(ctx, name, 0, "base")?;
            let exp = args.pos_num(ctx, name, 1, "exp")?;
            Ok(Value::Num(finite(ctx.line, name, base.powf(exp))?))
        }
        "min" | "max" => {
            let mut nums = Vec::new();
            for v in &args.pos {
                nums.push(as_num(ctx, v, &format!("{name}() argument"))?);
            }
            if let Some(v) = args.kw.get("xs").or_else(|| args.kw.get("list"))
                && let Value::List(items) = v
            {
                for item in items {
                    nums.push(as_num(ctx, item, &format!("{name}() argument"))?);
                }
            }
            if nums.len() < 2 {
                return Err(ctx.err(format!(
                    "{name}() needs at least two numbers, got {}",
                    nums.len()
                )));
            }
            let v = if name == "min" {
                nums.iter().copied().fold(f64::INFINITY, f64::min)
            } else {
                nums.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            };
            Ok(Value::Num(finite(ctx.line, name, v)?))
        }
        "clamp" => {
            let x = args.pos_num(ctx, name, 0, "x")?;
            let lo = args.pos_num(ctx, name, 1, "lo")?;
            let hi = args.pos_num(ctx, name, 2, "hi")?;
            if lo > hi {
                return Err(ctx.err(format!("clamp() needs lo <= hi, got lo={lo} hi={hi}")));
            }
            Ok(Value::Num(x.clamp(lo, hi)))
        }
        "len" => {
            let v = single_list_arg(ctx, name, args)?;
            match v {
                Value::List(items) => Ok(Value::Num(items.len() as f64)),
                Value::Str(s) => Ok(Value::Num(s.chars().count() as f64)),
                other => Err(ctx.err(format!(
                    "len() needs a list or a string, got {}",
                    type_name(&other)
                ))),
            }
        }
        "sum" => {
            let v = single_list_arg(ctx, name, args)?;
            match v {
                Value::List(items) => {
                    let mut total = 0.0f64;
                    for item in items {
                        total += as_num(ctx, &item, "sum() element")?;
                    }
                    Ok(Value::Num(finite(ctx.line, "sum", total)?))
                }
                other => Err(ctx.err(format!(
                    "sum() needs a list of numbers, got {}",
                    type_name(&other)
                ))),
            }
        }
        "range" => range_builtin(ctx, args),
        "rand" => rand_builtin(ctx, args),
        // --- sources ----------------------------------------------
        "box" | "cyl" | "cone" | "sphere" | "icosphere" | "torus" | "pipe" | "revolve"
        | "extrude2d" | "loft" | "tube" | "arc_tube" | "sweep" | "load" => {
            call_source(ctx, name, args)
        }
        // --- texture binding --------------------------------------
        // `image("name", "path.png")`: read a PNG/JPEG file,
        // validate it by magic bytes, and bind it into the
        // document image table under `name` for mat() maps.
        "image" => {
            args.check_kw(ctx, name, &[])?;
            let name_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("image() is missing argument 'name'".to_string()))?;
            let img_name = as_str(ctx, name_v, "image() argument 'name'")?.to_string();
            let path_v = args
                .pos
                .get(1)
                .ok_or_else(|| ctx.err("image() is missing argument 'path'".to_string()))?;
            let path = as_str(ctx, path_v, "image() argument 'path'")?.to_string();
            let bytes = std::fs::read(&path)
                .map_err(|e| ctx.err(format!("image(): cannot read '{path}': {e}")))?;
            let image = GlbImage::new(&img_name, None, bytes).map_err(|e| ctx.op_err(e))?;
            ctx.doc.bind_image(image);
            Ok(Value::Bool(true))
        }
        // --- skin and animation binding ---------------------------
        // `skeleton("name", [joint, ...])`: author a skeleton
        // as data and bind it into the document skeleton
        // table (a same-named skeleton is replaced in place).
        // Each joint is a tuple `(name, parent, (tx, ty, tz))`
        // — parent is the parent joint's name, or "" for a
        // root — optionally extended with a rotation
        // quaternion `(x, y, z, w)` and a scale `(sx, sy, sz)`
        // as 4th / 5th elements; or a record: a list of
        // (key, value) pairs with keys "name", "parent",
        // "t", "r", "s", "ibm" (ibm = 16 numbers, column-major).
        // A parent must be named by an earlier joint in the
        // list, so the hierarchy is acyclic by construction.
        "skeleton" => {
            args.check_kw(ctx, name, &[])?;
            let name_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("skeleton() is missing argument 'name'".to_string()))?;
            let skel_name = as_str(ctx, name_v, "skeleton() argument 'name'")?.to_string();
            let list_v = args
                .pos
                .get(1)
                .ok_or_else(|| ctx.err("skeleton() is missing argument 'joints'".to_string()))?;
            let Value::List(entries) = list_v else {
                return Err(ctx.err(
                    "skeleton() argument 'joints' must be a list of joint records".to_string(),
                ));
            };
            if entries.is_empty() {
                return Err(ctx.err(
                    "skeleton() refused: a skeleton needs at least one joint".to_string(),
                ));
            }
            let mut joints: Vec<Joint> = Vec::with_capacity(entries.len());
            for entry in entries {
                let joint = parse_joint(ctx, entry, &joints)?;
                if joints.iter().any(|j: &Joint| j.name == joint.name) {
                    return Err(ctx.err(format!(
                        "skeleton() refused: duplicate joint name '{}'",
                        joint.name
                    )));
                }
                joints.push(joint);
            }
            ctx.doc.bind_skeleton(Skeleton {
                name: skel_name,
                joints,
            });
            Ok(Value::Bool(true))
        }
        // `skin("part", skeleton="name")`: bind a part to a
        // skeleton in the document table, (re)creating its
        // per-vertex joint/weight arrays all-zero (every
        // vertex unbound until painted).
        "skin" => {
            args.check_kw(ctx, name, &["skeleton"])?;
            let part_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("skin() is missing argument 'part'".to_string()))?;
            let part_name = as_str(ctx, part_v, "skin() argument 'part'")?.to_string();
            let skel_v = args
                .kw
                .get("skeleton")
                .ok_or_else(|| ctx.err("skin() is missing argument 'skeleton'".to_string()))?;
            let skel_name = as_str(ctx, skel_v, "skin() argument 'skeleton'")?;
            let Some(skel_idx) = ctx.doc.skeleton_index(skel_name) else {
                return Err(ctx.err(format!(
                    "skin() refused: no skeleton named '{skel_name}' (author one with skeleton() first)"
                )));
            };
            let Some(mesh) = ctx.doc.part(&part_name) else {
                return Err(ctx.err(format!(
                    "skin() refused: no part named '{part_name}'"
                )));
            };
            let bound = ops::bind_skin(&mesh, skel_idx);
            ctx.doc.insert_part(&part_name, Arc::new(bound));
            Ok(Value::Bool(true))
        }
        // `animate("name", [channel, ...])`: author an
        // animation as data and bind it into the document
        // animation table (a same-named animation is replaced
        // in place). Each channel is a tuple
        // `(target, path, times, values)` with an optional
        // 5th element, the interpolation ("linear" default,
        // "step", "cubic"). Target is a tuple: ("part", name)
        // for a part's TRS, ("joint", skeleton, joint) for a
        // joint's TRS, ("morph", part) for a part's morph
        // weights. Values: (x, y, z) tuples for translation /
        // scale, (x, y, z, w) tuples for rotation, and for
        // weights a list of per-key weight lists. Targets
        // must exist; times must be strictly increasing.
        "animate" => {
            args.check_kw(ctx, name, &[])?;
            let name_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("animate() is missing argument 'name'".to_string()))?;
            let anim_name = as_str(ctx, name_v, "animate() argument 'name'")?.to_string();
            let list_v = args
                .pos
                .get(1)
                .ok_or_else(|| ctx.err("animate() is missing argument 'channels'".to_string()))?;
            let Value::List(entries) = list_v else {
                return Err(ctx.err(
                    "animate() argument 'channels' must be a list of channel tuples".to_string(),
                ));
            };
            let mut channels: Vec<Channel> = Vec::with_capacity(entries.len());
            for entry in entries {
                channels.push(parse_channel(ctx, entry)?);
            }
            let anim = Animation {
                name: anim_name,
                channels,
            };
            // Validate against the working document: shapes
            // and target existence, by name.
            let lookup = |n: &str| ctx.doc.part(n);
            check_animation(&anim, &lookup, ctx.doc.skeletons()).map_err(|e| ctx.op_err(e))?;
            ctx.doc.bind_animation(anim);
            Ok(Value::Bool(true))
        }
        // --- curve paths (values, not meshes) ----------------------
        "bezier" => bezier_builtin(ctx, args),
        "nurbs" => nurbs_builtin(ctx, args),
        // --- queries ------------------------------------------------
        "clearance" => {
            if args.pos.len() < 2 {
                return Err(ctx.err("clearance() needs two meshes".to_string()));
            }
            let a = as_mesh(ctx, &args.pos[0], "clearance() argument 'a'")?;
            let b = as_mesh(ctx, &args.pos[1], "clearance() argument 'b'")?;
            clearance(ctx, &a, &b).map(Value::Num)
        }
        "section" => {
            if args.pos.len() < 2 {
                return Err(ctx.err("section() needs a mesh and a z height".to_string()));
            }
            let mesh = as_mesh(ctx, &args.pos[0], "section() argument 'part'")?;
            let z = as_num(ctx, &args.pos[1], "section() argument 'z'")?;
            section(ctx, &mesh, z).map(|m| Value::Mesh(Arc::new(m)))
        }
        // --- stage-only names refuse in call position --------------
        "move" | "rot" | "scale" | "mirror" | "align" | "align_z0" | "on" | "add" | "cut"
        | "intersect" | "bevel" | "shell" | "subsurf" | "extrude" | "inset" | "mat" | "color"
        | "array" | "pattern_linear" | "radial" | "pattern_radial" | "tag" | "uv_project"
        | "uv_transform" | "add_target" | "set_weight" | "drop_target" | "bend" | "twist"
        | "taper" | "paint_weight" => Err(ctx.err(format!(
            "{name}() is a pipe stage; it needs a mesh on the left of '|'"
        ))),
        _ => Err(ctx.err(format!("unknown function '{name}'"))),
    }
}

/// `len` / `sum` take one input, positionally or as `xs=` /
/// `list=`.
fn single_list_arg(ctx: &Ctx, fname: &str, args: &Args) -> Result<Value, EvalError> {
    if let Some(v) = args.pos.first() {
        return Ok(v.clone());
    }
    if let Some(v) = args.kw.get("xs").or_else(|| args.kw.get("list")) {
        return Ok(v.clone());
    }
    Err(ctx.err(format!("{fname}() needs one argument")))
}

fn range_builtin(ctx: &Ctx, args: &Args) -> Result<Value, EvalError> {
    let mut nums = Vec::new();
    for v in &args.pos {
        nums.push(as_int(ctx, v, "range() argument")?);
    }
    let (start, stop, step) = match nums.as_slice() {
        [stop] => (0, *stop, 1),
        [a, b] => (*a, *b, 1),
        [a, b, s] => (*a, *b, *s),
        _ => {
            return Err(ctx.err(format!(
                "range() takes 1 to 3 arguments, got {}",
                nums.len()
            )));
        }
    };
    if step == 0 {
        return Err(ctx.err("range() step must not be zero".to_string()));
    }
    let mut out: Vec<Value> = Vec::new();
    let mut v = start;
    while (step > 0 && v < stop) || (step < 0 && v > stop) {
        if out.len() >= MAX_RANGE_ITEMS {
            return Err(ctx.err(format!(
                "range() budget exceeded: more than {MAX_RANGE_ITEMS} items"
            )));
        }
        out.push(Value::Num(v as f64));
        v += step;
    }
    Ok(Value::List(out))
}

/// SplitMix64 finaliser, exactly as documented.
fn splitmix64_mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn rand_builtin(ctx: &Ctx, args: &Args) -> Result<Value, EvalError> {
    let i = args.pos_num(ctx, "rand", 0, "i")?;
    let seed = if args.pos.len() > 1 {
        as_num(ctx, &args.pos[1], "rand() argument 'seed'")?
    } else {
        args.kw_num(ctx, "rand", "seed", 0.0)?
    };
    for (label, v) in [("i", i), ("seed", seed)] {
        if v.fract() != 0.0 || v < -4_294_967_296.0 || v > 4_294_967_296.0 {
            return Err(ctx.err(format!(
                "rand() argument '{label}' must be a whole number from -2^32 to 2^32, got {v}"
            )));
        }
    }
    // -0 is taken as 0 (the `finite` normalisation does this).
    let i_bits = finite(ctx.line, "rand", i)?.to_bits();
    let seed_bits = finite(ctx.line, "rand", seed)?.to_bits();
    let mixed = splitmix64_mix(i_bits ^ splitmix64_mix(seed_bits));
    Ok(Value::Num((mixed >> 11) as f64 / 9_007_199_254_740_992.0))
}

// ---------------------------------------------------------------------------
// Sources: primitives and imports. Every source honours the
// shared `at=` / `z0=` placement (see apply_placement).

fn call_source(ctx: &mut Ctx, name: &str, args: &Args) -> Result<Value, EvalError> {
    let mesh = match name {
        "box" => {
            args.check_kw(ctx, name, &["at", "z0"])?;
            let sx = args.pos_num(ctx, name, 0, "sx")?;
            let sy = args.pos_num(ctx, name, 1, "sy")?;
            let sz = args.pos_num(ctx, name, 2, "sz")?;
            if sx <= 0.0 || sy <= 0.0 || sz <= 0.0 {
                return Err(ctx.err(format!(
                    "box() sizes must be positive, got ({sx}, {sy}, {sz})"
                )));
            }
            Mesh::box_at([sx, sy, sz], [0.0, 0.0, 0.0])
        }
        "cyl" => {
            args.check_kw(ctx, name, &["at", "z0", "segs", "axis"])?;
            let r = args.pos_num(ctx, name, 0, "r")?;
            let h = args.pos_num(ctx, name, 1, "h")?;
            let segs = args.count(ctx, name, 2, "segs", 32)?;
            let axis = match args.kw.get("axis") {
                Some(v) => axis_of(ctx, v, "cyl() argument 'axis'")?,
                None => Axis::Z,
            };
            prims::cyl(r, h, segs, axis).map_err(|e| ctx.op_err(e))?
        }
        "cone" => {
            args.check_kw(ctx, name, &["at", "z0", "segs"])?;
            let r0 = args.pos_num(ctx, name, 0, "r0")?;
            let r1 = args.pos_num(ctx, name, 1, "r1")?;
            let h = args.pos_num(ctx, name, 2, "h")?;
            let segs = args.count(ctx, name, 3, "segs", 32)?;
            prims::cone(r0, r1, h, segs).map_err(|e| ctx.op_err(e))?
        }
        "sphere" => {
            args.check_kw(ctx, name, &["at", "z0", "segs", "rings"])?;
            let r = args.pos_num(ctx, name, 0, "r")?;
            let segs = args.count(ctx, name, 1, "segs", 32)?;
            let rings_default = (segs / 2).max(12);
            let rings = args.count(ctx, name, 2, "rings", rings_default)?;
            prims::sphere(r, segs, rings).map_err(|e| ctx.op_err(e))?
        }
        "icosphere" => {
            args.check_kw(ctx, name, &["at", "z0", "subdiv"])?;
            let r = args.pos_num(ctx, name, 0, "r")?;
            let subdiv = args.count(ctx, name, 1, "subdiv", 1)?;
            prims::icosphere(r, subdiv).map_err(|e| ctx.op_err(e))?
        }
        "torus" => {
            args.check_kw(ctx, name, &["at", "z0", "segs", "rings"])?;
            let major = args.pos_num(ctx, name, 0, "R")?;
            let minor = args.pos_num(ctx, name, 1, "r")?;
            let segs = args.count(ctx, name, 2, "segs", 32)?;
            let rings_default = (segs / 2).max(12);
            let rings = args.count(ctx, name, 3, "rings", rings_default)?;
            prims::torus(major, minor, segs, rings).map_err(|e| ctx.op_err(e))?
        }
        "pipe" => {
            args.check_kw(ctx, name, &["at", "z0", "segs"])?;
            let ro = args.pos_num(ctx, name, 0, "ro")?;
            let ri = args.pos_num(ctx, name, 1, "ri")?;
            let h = args.pos_num(ctx, name, 2, "h")?;
            let segs = args.count(ctx, name, 3, "segs", 32)?;
            prims::pipe(ro, ri, h, segs).map_err(|e| ctx.op_err(e))?
        }
        "revolve" => {
            args.check_kw(ctx, name, &["at", "z0", "segs"])?;
            let profile_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("revolve() is missing argument 'profile'".to_string()))?;
            let profile = as_points2(ctx, profile_v, "revolve() argument 'profile'")?;
            let segs = args.count(ctx, name, 1, "segs", 32)?;
            prims::revolve(&profile, segs).map_err(|e| ctx.op_err(e))?
        }
        "extrude2d" => {
            args.check_kw(ctx, name, &["at", "z0", "holes"])?;
            let poly_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("extrude2d() is missing argument 'poly'".to_string()))?;
            let poly = as_points2(ctx, poly_v, "extrude2d() argument 'poly'")?;
            // Positional z0/z1 here are the extrusion bounds,
            // not the placement z0: they win over the keyword.
            let z0 = args.opt_pos_num(ctx, name, 1, "z0")?;
            let z0 = match z0 {
                Some(v) => v,
                None => args.kw_num(ctx, name, "z0", 0.0)?,
            };
            let z1 = args.opt_pos_num(ctx, name, 2, "z1")?.unwrap_or(z0 + 1.0);
            let holes: Vec<Vec<(f64, f64)>> = match args.kw.get("holes") {
                Some(Value::List(loops)) => {
                    let mut out = Vec::with_capacity(loops.len());
                    for lp in loops {
                        out.push(as_points2(ctx, lp, "extrude2d() argument 'holes'")?);
                    }
                    out
                }
                Some(other) => {
                    return Err(ctx.err(format!(
                        "extrude2d() argument 'holes' must be a list of loops, got {}",
                        type_name(other)
                    )));
                }
                None => Vec::new(),
            };
            let built = prims::extrude2d(&poly, &holes, z0, z1).map_err(|e| ctx.op_err(e))?;
            // Placement was consumed by the bounds; only `at=`
            // still applies.
            return apply_at(ctx, built, args).map(|m| Value::Mesh(Arc::new(m)));
        }
        "loft" => {
            args.check_kw(ctx, name, &["at", "z0", "segs", "exact"])?;
            let sections_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("loft() is missing argument 'sections'".to_string()))?;
            let sections = parse_sections(ctx, sections_v)?;
            let segs = args.count(ctx, name, 1, "segs", 24)?;
            let exact = args.kw_bool(ctx, name, "exact", false)?;
            prims::loft(&sections, segs, exact).map_err(|e| ctx.op_err(e))?
        }
        "tube" => {
            args.check_kw(ctx, name, &["at", "z0", "r", "segs"])?;
            let path_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("tube() is missing argument 'path'".to_string()))?;
            let path = as_points3(ctx, path_v, "tube() argument 'path'")?;
            let r = match args.opt_pos_num(ctx, name, 1, "r")? {
                Some(v) => v,
                None => args.kw_num(ctx, name, "r", 0.08)?,
            };
            let segs = args.count(ctx, name, 2, "segs", 16)?;
            prims::tube(&path, r, segs).map_err(|e| ctx.op_err(e))?
        }
        "arc_tube" => {
            args.check_kw(
                ctx,
                name,
                &[
                    "at", "z0", "center", "rx", "rz", "start", "end", "r", "segs",
                ],
            )?;
            let center = match args.kw.get("center").or_else(|| args.pos.first()) {
                Some(v) => as_vec3(ctx, v, "arc_tube() argument 'center'")?,
                None => [0.0, 0.0, 0.0],
            };
            let rx = match args.kw.get("rx") {
                Some(v) => as_num(ctx, v, "arc_tube() argument 'rx'")?,
                None => args.pos_num(ctx, name, 1, "rx")?,
            };
            let rz = match args.kw.get("rz") {
                Some(v) => as_num(ctx, v, "arc_tube() argument 'rz'")?,
                None => args.pos_num(ctx, name, 2, "rz")?,
            };
            let start = args.kw_num(ctx, name, "start", -90.0)?;
            let end = args.kw_num(ctx, name, "end", 90.0)?;
            let r = args.kw_num(ctx, name, "r", 0.08)?;
            let segs = args.count(ctx, name, 3, "segs", 32)?;
            prims::arc_tube(center, rx, rz, start, end, r, segs).map_err(|e| ctx.op_err(e))?
        }
        "sweep" => {
            args.check_kw(ctx, name, &["at", "z0", "scale_end", "twist", "closed"])?;
            let profile_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("sweep() is missing argument 'profile'".to_string()))?;
            let profile = as_points2(ctx, profile_v, "sweep() argument 'profile'")?;
            let path_v = args
                .pos
                .get(1)
                .ok_or_else(|| ctx.err("sweep() is missing argument 'path'".to_string()))?;
            let path = as_points3(ctx, path_v, "sweep() argument 'path'")?;
            let scale_end = match args.opt_pos_num(ctx, name, 2, "scale_end")? {
                Some(v) => v,
                None => args.kw_num(ctx, name, "scale_end", 1.0)?,
            };
            let twist = match args.opt_pos_num(ctx, name, 3, "twist")? {
                Some(v) => v,
                None => args.kw_num(ctx, name, "twist", 0.0)?,
            };
            let closed = args.pos_bool_at(ctx, name, 4, "closed", false)?;
            prims::sweep(&profile, &path, scale_end, twist, closed).map_err(|e| ctx.op_err(e))?
        }
        "load" => {
            args.check_kw(ctx, name, &["at", "z0"])?;
            let path_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("load() is missing argument 'path'".to_string()))?;
            let path = as_str(ctx, path_v, "load() argument 'path'")?.to_string();
            load_source(ctx, &path)?
        }
        _ => unreachable!("call_source is only called for source names"),
    };
    let placed = apply_placement(ctx, mesh, args)?;
    Ok(Value::Mesh(Arc::new(placed)))
}

/// A number list from a DSL value: a `Vec3` or a list of
/// numbers, with exactly `n` elements.
fn as_num_list(ctx: &Ctx, v: &Value, n: usize, what: &str) -> Result<Vec<f64>, EvalError> {
    let items: Vec<f64> = match v {
        Value::Vec3(p) => p.to_vec(),
        Value::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(as_num(ctx, item, what)?);
            }
            out
        }
        other => {
            return Err(ctx.err(format!(
                "{what} must be a tuple of {n} numbers, got {}",
                type_name(other)
            )));
        }
    };
    if items.len() != n {
        return Err(ctx.err(format!(
            "{what} must have exactly {n} numbers, got {}",
            items.len()
        )));
    }
    Ok(items)
}

/// Parse one `skeleton()` joint entry against the joints
/// already parsed (a parent must be among them). Tuple form:
/// `(name, parent, t[, r[, s]])`; record form: a list of
/// `(key, value)` pairs. See the `skeleton()` builtin.
fn parse_joint(ctx: &Ctx, entry: &Value, earlier: &[Joint]) -> Result<Joint, EvalError> {
    let parent_index = |ctx: &Ctx, parent: &Value| -> Result<Option<u32>, EvalError> {
        match parent {
            Value::Str(s) if s.is_empty() || s == "none" => Ok(None),
            Value::Str(s) => match earlier.iter().position(|j| &j.name == s) {
                Some(i) => Ok(Some(i as u32)),
                None => Err(ctx.err(format!(
                    "skeleton() refused: parent joint '{s}' is not named by an earlier joint in the list"
                ))),
            },
            Value::Bool(false) => Ok(None),
            other => Err(ctx.err(format!(
                "skeleton() joint parent must be a joint name or \"\" for a root, got {}",
                type_name(other)
            ))),
        }
    };
    let Value::List(items) = entry else {
        return Err(ctx.err(
            "skeleton() joints are tuples (name, parent, (tx, ty, tz)) or (key, value) records"
                .to_string(),
        ));
    };
    // Record form: every element is a (key, value) pair.
    let is_record = items.iter().all(|it| matches!(it, Value::List(pair) if pair.len() == 2 && matches!(pair[0], Value::Str(_))));
    if is_record {
        let mut name: Option<String> = None;
        let mut parent: Option<Value> = None;
        let mut t: Option<[f64; 3]> = None;
        let mut r: Option<[f64; 4]> = None;
        let mut s: Option<[f64; 3]> = None;
        let mut ibm: Option<[f64; 16]> = None;
        for pair in items {
            let Value::List(pair) = pair else { unreachable!() };
            let key = as_str(ctx, &pair[0], "skeleton() joint record key")?;
            match key {
                "name" => {
                    name = Some(as_str(ctx, &pair[1], "skeleton() joint 'name'")?.to_string())
                }
                "parent" => parent = Some(pair[1].clone()),
                "t" => {
                    let v = as_num_list(ctx, &pair[1], 3, "skeleton() joint 't'")?;
                    t = Some([v[0], v[1], v[2]]);
                }
                "r" => {
                    let v = as_num_list(ctx, &pair[1], 4, "skeleton() joint 'r'")?;
                    r = Some([v[0], v[1], v[2], v[3]]);
                }
                "s" => {
                    let v = as_num_list(ctx, &pair[1], 3, "skeleton() joint 's'")?;
                    s = Some([v[0], v[1], v[2]]);
                }
                "ibm" => {
                    let v = as_num_list(ctx, &pair[1], 16, "skeleton() joint 'ibm'")?;
                    let mut arr = [0.0; 16];
                    arr.copy_from_slice(&v);
                    ibm = Some(arr);
                }
                other => {
                    return Err(ctx.err(format!(
                        "skeleton() joint record has unknown key '{other}' (want name, parent, t, r, s or ibm)"
                    )));
                }
            }
        }
        let name = name.ok_or_else(|| ctx.err("skeleton() joint record has no 'name'".to_string()))?;
        let parent = match &parent {
            Some(v) => parent_index(ctx, v)?,
            None => None,
        };
        return Ok(Joint {
            name,
            parent,
            translation: t.unwrap_or([0.0; 3]),
            rotation: r.unwrap_or([0.0, 0.0, 0.0, 1.0]),
            scale: s.unwrap_or([1.0; 3]),
            inverse_bind: ibm,
        });
    }
    // Tuple form.
    if items.len() < 3 || items.len() > 5 {
        return Err(ctx.err(format!(
            "skeleton() joint tuples are (name, parent, (tx, ty, tz)[, rotation[, scale]]), got {} elements",
            items.len()
        )));
    }
    let name = as_str(ctx, &items[0], "skeleton() joint name")?.to_string();
    if name.is_empty() {
        return Err(ctx.err("skeleton() refused: a joint name is empty".to_string()));
    }
    let parent = parent_index(ctx, &items[1])?;
    let tv = as_num_list(ctx, &items[2], 3, "skeleton() joint translation")?;
    let rotation = match items.get(3) {
        Some(v) => {
            let q = as_num_list(ctx, v, 4, "skeleton() joint rotation")?;
            [q[0], q[1], q[2], q[3]]
        }
        None => [0.0, 0.0, 0.0, 1.0],
    };
    let scale = match items.get(4) {
        Some(v) => {
            let s = as_num_list(ctx, v, 3, "skeleton() joint scale")?;
            [s[0], s[1], s[2]]
        }
        None => [1.0; 3],
    };
    Ok(Joint {
        name,
        parent,
        translation: [tv[0], tv[1], tv[2]],
        rotation,
        scale,
        inverse_bind: None,
    })
}

/// Parse one `animate()` channel tuple:
/// `(target, path, times, values[, interpolation])`.
/// See the `animate()` builtin for the shapes.
fn parse_channel(ctx: &Ctx, entry: &Value) -> Result<Channel, EvalError> {
    let Value::List(items) = entry else {
        return Err(ctx.err(
            "animate() channels are tuples (target, path, times, values[, interpolation])"
                .to_string(),
        ));
    };
    if items.len() < 4 || items.len() > 5 {
        return Err(ctx.err(format!(
            "animate() channel tuples are (target, path, times, values[, interpolation]), got {} elements",
            items.len()
        )));
    }
    // Target tuple.
    let Value::List(titems) = &items[0] else {
        return Err(ctx.err(
            "animate() channel target must be a tuple: (\"part\", name), (\"joint\", skeleton, joint) or (\"morph\", part)"
                .to_string(),
        ));
    };
    let tstrs: Vec<&str> = titems
        .iter()
        .map(|v| as_str(ctx, v, "animate() channel target"))
        .collect::<Result<_, _>>()?;
    let target = match tstrs.as_slice() {
        ["part", name] => AnimTarget::Part((*name).to_string()),
        ["morph", name] => AnimTarget::MorphWeights((*name).to_string()),
        ["joint", skel, joint] => AnimTarget::Joint((*skel).to_string(), (*joint).to_string()),
        _ => {
            return Err(ctx.err(
                "animate() channel target must be (\"part\", name), (\"joint\", skeleton, joint) or (\"morph\", part)"
                    .to_string(),
            ));
        }
    };
    let path_s = as_str(ctx, &items[1], "animate() channel path")?;
    let path = AnimPath::from_str(path_s).ok_or_else(|| {
        ctx.err(format!(
            "animate() channel path must be \"translation\", \"rotation\", \"scale\" or \"weights\", got \"{path_s}\""
        ))
    })?;
    if (matches!(target, AnimTarget::MorphWeights(_))) != (path == AnimPath::Weights) {
        return Err(ctx.err(
            "animate() refused: the weights path pairs with a (\"morph\", part) target, and TRS paths pair with part/joint targets"
                .to_string(),
        ));
    }
    // Times.
    let Value::List(time_items) = &items[2] else {
        return Err(ctx.err("animate() channel times must be a list of numbers".to_string()));
    };
    let mut times: Vec<f32> = Vec::with_capacity(time_items.len());
    for t in time_items {
        times.push(as_num(ctx, t, "animate() channel time")? as f32);
    }
    // Values, by path.
    let Value::List(value_items) = &items[3] else {
        return Err(ctx.err("animate() channel values must be a list".to_string()));
    };
    let (values, weight_count) = match path {
        AnimPath::Translation | AnimPath::Scale => {
            let mut vs = Vec::with_capacity(value_items.len());
            for v in value_items {
                let p = as_num_list(ctx, v, 3, "animate() channel value")?;
                vs.push([p[0] as f32, p[1] as f32, p[2] as f32]);
            }
            (AnimValues::Vec3s(vs), 0)
        }
        AnimPath::Rotation => {
            let mut vs = Vec::with_capacity(value_items.len());
            for v in value_items {
                let p = as_num_list(ctx, v, 4, "animate() channel value")?;
                vs.push([p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]);
            }
            (AnimValues::Quats(vs), 0)
        }
        AnimPath::Weights => {
            let mut flat: Vec<f32> = Vec::new();
            let mut count = 0usize;
            for v in value_items {
                let Value::List(row) = v else {
                    return Err(ctx.err(
                        "animate() weights values are per-key lists of weights".to_string(),
                    ));
                };
                if count == 0 {
                    count = row.len();
                } else if row.len() != count {
                    return Err(ctx.err(
                        "animate() refused: weights rows disagree on the per-key weight count"
                            .to_string(),
                    ));
                }
                for w in row {
                    flat.push(as_num(ctx, w, "animate() channel weight")? as f32);
                }
            }
            (AnimValues::Scalars(flat), count)
        }
    };
    let interpolation = match items.get(4) {
        Some(v) => match as_str(ctx, v, "animate() channel interpolation")? {
            "linear" => Interpolation::Linear,
            "step" => Interpolation::Step,
            "cubic" => Interpolation::CubicSpline,
            other => {
                return Err(ctx.err(format!(
                    "animate() interpolation must be \"linear\", \"step\" or \"cubic\", got \"{other}\""
                )));
            }
        },
        None => Interpolation::Linear,
    };
    let channel = Channel {
        target,
        path,
        times,
        values,
        weight_count,
        interpolation,
    };
    check_channel_shape(&channel).map_err(|e| ctx.op_err(e))?;
    Ok(channel)
}

fn parse_sections(ctx: &Ctx, v: &Value) -> Result<SectionList, EvalError> {
    let items = match v {
        Value::List(items) => items,
        other => {
            return Err(ctx.err(format!(
                "loft() argument 'sections' must be a list of (z, ring) pairs, got {}",
                type_name(other)
            )));
        }
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::List(pair) if pair.len() == 2 => {
                let z = as_num(ctx, &pair[0], "loft() section z")?;
                let ring = as_points2(ctx, &pair[1], "loft() section ring")?;
                out.push((z, ring));
            }
            other => {
                return Err(ctx.err(format!(
                    "loft() sections are (z, ring) pairs, got {}",
                    type_name(other)
                )));
            }
        }
    }
    Ok(out)
}

/// Read a mesh file through `crate::import`, by extension.
/// GLB imports arrive in meters and are scaled into scene
/// units (the session's current unit); OBJ/STL carry raw scene
/// units, as their formats have no unit field. A GLB's image
/// and sampler tables land in the working document (the
/// parts' texture slots are offset by the tables' prior
/// lengths), so a loaded textured mesh exports whole.
fn load_source(ctx: &mut Ctx, path: &str) -> Result<Mesh, EvalError> {
    let bytes =
        std::fs::read(path).map_err(|e| ctx.err(format!("load(): cannot read '{path}': {e}")))?;
    let lower = path.to_lowercase();
    if lower.ends_with(".obj") {
        let text = String::from_utf8(bytes)
            .map_err(|_| ctx.err(format!("load(): '{path}' is not valid UTF-8 OBJ text")))?;
        load_obj(&text).map_err(|e| ctx.op_err(e))
    } else if lower.ends_with(".stl") {
        load_stl(&bytes).map_err(|e| ctx.op_err(e))
    } else if lower.ends_with(".glb") {
        let scene = load_glb(&bytes).map_err(|e| ctx.op_err(e))?;
        for note in &scene.notes {
            ctx.extra_observations.push(note.clone());
        }
        if scene.parts.is_empty() {
            return Err(ctx.err(format!("load(): '{path}' contains no meshes")));
        }
        let img_base = ctx.doc.images().len() as u32;
        let smp_base = ctx.doc.samplers().len() as u32;
        let mut meshes: Vec<Mesh> = Vec::with_capacity(scene.parts.len());
        for (_, mut m) in scene.parts {
            if img_base != 0 || smp_base != 0 {
                for mat in &mut m.materials {
                    for tref in [
                        &mut mat.base_color_map,
                        &mut mat.metallic_roughness_map,
                        &mut mat.normal_map,
                        &mut mat.emissive_map,
                        &mut mat.occlusion_map,
                    ]
                    .into_iter()
                    .flatten()
                    {
                        tref.image += img_base;
                        if let Some(s) = &mut tref.sampler {
                            *s += smp_base;
                        }
                    }
                }
            }
            meshes.push(m);
        }
        for img in scene.images {
            ctx.doc.push_image(img);
        }
        for smp in scene.samplers {
            ctx.doc.push_sampler(smp);
        }
        // Skeletons and animations land in the document
        // tables; imported parts' skin indices offset by
        // the skeletons already present.
        let skel_base = ctx.doc.skeletons().len() as u32;
        if skel_base != 0 {
            for m in &mut meshes {
                if let Some(s) = &mut m.skin {
                    *s += skel_base;
                }
            }
        }
        for skel in scene.skeletons {
            ctx.doc.push_skeleton(skel);
        }
        for anim in scene.animations {
            ctx.doc.push_animation(anim);
        }
        let merged = ops::merge(&meshes).map_err(|e| ctx.op_err(e))?;
        let scale = unit_from(&ctx.unit)
            .map(|u| u.meters_per_unit)
            .unwrap_or(1.0);
        if scale != 1.0 {
            let f = 1.0 / scale;
            Ok(merged.scaled([f, f, f]))
        } else {
            Ok(merged)
        }
    } else {
        Err(ctx.err(format!(
            "load(): unsupported file extension in '{path}' (want .obj, .stl or .glb)"
        )))
    }
}

/// `z0=` placement then `at=` placement, shared by sources:
/// `z0` first translates so the mesh's base (bbox min z) sits
/// at `z0`; `at` then translates to a point, or merges one
/// translated copy per point of a list (512 placements max).
fn apply_placement(ctx: &Ctx, mesh: Mesh, args: &Args) -> Result<Mesh, EvalError> {
    let mesh = match args.opt_kw_num(ctx, "placement", "z0")? {
        Some(z0) => {
            let min_z = bbox(&mesh).0[2];
            mesh.translated([0.0, 0.0, z0 - min_z])
        }
        None => mesh,
    };
    apply_at(ctx, mesh, args)
}

fn apply_at(ctx: &Ctx, mesh: Mesh, args: &Args) -> Result<Mesh, EvalError> {
    match args.kw.get("at") {
        None => Ok(mesh),
        Some(Value::Vec3(p)) => Ok(mesh.translated(*p)),
        Some(Value::List(items)) => {
            if items.len() > MAX_PLACEMENTS {
                return Err(ctx.err(format!(
                    "placement budget exceeded: at=[...] has {} placements (limit {MAX_PLACEMENTS})",
                    items.len()
                )));
            }
            if items.is_empty() {
                return Err(ctx.err("at=[] places nothing; refusing".to_string()));
            }
            let mut copies = Vec::with_capacity(items.len());
            for item in items {
                let p = as_vec3(ctx, item, "at= placement")?;
                copies.push(mesh.translated(p));
            }
            ops::merge(&copies).map_err(|e| ctx.op_err(e))
        }
        Some(other) => {
            let p = as_vec3(ctx, other, "at= placement")?;
            Ok(mesh.translated(p))
        }
    }
}

/// (min, max) corners of a mesh's bounding box.
fn bbox(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &mesh.verts {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(v[axis]);
            hi[axis] = hi[axis].max(v[axis]);
        }
    }
    if mesh.verts.is_empty() {
        return ([0.0; 3], [0.0; 3]);
    }
    (lo, hi)
}

// ---------------------------------------------------------------------------
// Curve paths: bezier() and nurbs() return lists of Vec3.

fn bezier_builtin(ctx: &Ctx, args: &Args) -> Result<Value, EvalError> {
    args.check_kw(ctx, "bezier", &["segs"])?;
    let points_v = args
        .pos
        .first()
        .ok_or_else(|| ctx.err("bezier() is missing argument 'points'".to_string()))?;
    let points = as_points3(ctx, points_v, "bezier() argument 'points'")?;
    if points.len() < 2 {
        return Err(ctx.err("bezier() needs at least two control points".to_string()));
    }
    let segs = args.count(ctx, "bezier", 1, "segs", 24)?;
    if segs == 0 || segs > 4096 {
        return Err(ctx.err(format!("bezier() segs must be in 1..=4096, got {segs}")));
    }
    let mut out = Vec::with_capacity(segs as usize + 1);
    for i in 0..=segs {
        let t = i as f64 / segs as f64;
        out.push(Value::Vec3(bezier_point(&points, t)));
    }
    Ok(Value::List(out))
}

/// De Casteljau evaluation of a Bezier curve of any degree.
fn bezier_point(points: &[[f64; 3]], t: f64) -> [f64; 3] {
    let mut level: Vec<[f64; 3]> = points.to_vec();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len() - 1);
        for w in level.windows(2) {
            next.push([
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
                w[0][2] + (w[1][2] - w[0][2]) * t,
            ]);
        }
        level = next;
    }
    level[0]
}

fn nurbs_builtin(ctx: &Ctx, args: &Args) -> Result<Value, EvalError> {
    args.check_kw(ctx, "nurbs", &["degree", "segs", "weights"])?;
    let points_v = args
        .pos
        .first()
        .ok_or_else(|| ctx.err("nurbs() is missing argument 'points'".to_string()))?;
    let points = as_points3(ctx, points_v, "nurbs() argument 'points'")?;
    let degree = args.count(ctx, "nurbs", 1, "degree", 3)? as usize;
    let segs = args.count(ctx, "nurbs", 2, "segs", 32)?;
    if degree == 0 || degree >= points.len() {
        return Err(ctx.err(format!(
            "nurbs() degree must be in 1..{} for {} points, got {degree}",
            points.len().saturating_sub(1),
            points.len()
        )));
    }
    if segs == 0 || segs > 4096 {
        return Err(ctx.err(format!("nurbs() segs must be in 1..=4096, got {segs}")));
    }
    let weights: Vec<f64> = match args.kw.get("weights") {
        Some(Value::List(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(as_num(ctx, item, "nurbs() argument 'weights'")?);
            }
            out
        }
        Some(other) => {
            return Err(ctx.err(format!(
                "nurbs() argument 'weights' must be a list of numbers, got {}",
                type_name(other)
            )));
        }
        None => vec![1.0; points.len()],
    };
    if weights.len() != points.len() {
        return Err(ctx.err(format!(
            "nurbs() weights has {} entries for {} points",
            weights.len(),
            points.len()
        )));
    }
    if weights.iter().any(|w| *w <= 0.0 || !w.is_finite()) {
        return Err(ctx.err("nurbs() weights must be positive and finite".to_string()));
    }
    // Homogeneous control points for the rational curve.
    let homo: Vec<[f64; 4]> = points
        .iter()
        .zip(&weights)
        .map(|(p, w)| [p[0] * w, p[1] * w, p[2] * w, *w])
        .collect();
    let knots = clamped_uniform_knots(points.len(), degree);
    let mut out = Vec::with_capacity(segs as usize + 1);
    for i in 0..=segs {
        let u = i as f64 / segs as f64;
        let p = de_boor(&homo, &knots, degree, u);
        if p[3] == 0.0 {
            return Err(ctx.err("nurbs() evaluation hit a zero weight sum".to_string()));
        }
        out.push(Value::Vec3([p[0] / p[3], p[1] / p[3], p[2] / p[3]]));
    }
    Ok(Value::List(out))
}

/// Clamped uniform knot vector for `n` control points and the
/// given degree: degree+1 zeros, evenly spaced interior knots,
/// degree+1 ones.
fn clamped_uniform_knots(n: usize, degree: usize) -> Vec<f64> {
    let count = n + degree + 1;
    let mut knots = Vec::with_capacity(count);
    for i in 0..count {
        if i <= degree {
            knots.push(0.0);
        } else if i >= n {
            knots.push(1.0);
        } else {
            knots.push((i - degree) as f64 / (n - degree) as f64);
        }
    }
    knots
}

/// De Boor evaluation of a B-spline over 4D homogeneous
/// points at parameter `u` in [0, 1].
fn de_boor(points: &[[f64; 4]], knots: &[f64], degree: usize, u: f64) -> [f64; 4] {
    let n = points.len() - 1;
    if u >= 1.0 {
        return points[n];
    }
    // Find the knot span k with knots[k] <= u < knots[k+1].
    let mut k = degree;
    while k < n && knots[k + 1] <= u {
        k += 1;
    }
    let mut d: Vec<[f64; 4]> = Vec::with_capacity(degree + 1);
    for j in 0..=degree {
        d.push(points[k - degree + j]);
    }
    for r in 1..=degree {
        for j in (r..=degree).rev() {
            let i = k - degree + j;
            let denom = knots[i + degree - r + 1] - knots[i];
            let alpha = if denom == 0.0 {
                0.0
            } else {
                (u - knots[i]) / denom
            };
            for c in 0..4 {
                d[j][c] = (1.0 - alpha) * d[j - 1][c] + alpha * d[j][c];
            }
        }
    }
    d[degree]
}

// ---------------------------------------------------------------------------
// Queries: clearance and section.

/// Minimum distance between two surfaces, by vertex-to-triangle
/// distance in both directions. Bounded: refuses past
/// [`MAX_CLEARANCE_FACES`] faces on either side.
fn clearance(ctx: &Ctx, a: &Mesh, b: &Mesh) -> Result<f64, EvalError> {
    if a.faces.len() > MAX_CLEARANCE_FACES || b.faces.len() > MAX_CLEARANCE_FACES {
        return Err(ctx.err(format!(
            "clearance() refuses meshes over {MAX_CLEARANCE_FACES} faces (got {} and {})",
            a.faces.len(),
            b.faces.len()
        )));
    }
    let mut best = f64::INFINITY;
    for v in &a.verts {
        for f in &b.faces {
            let d = point_triangle_distance(
                *v,
                b.verts[f.verts[0] as usize],
                b.verts[f.verts[1] as usize],
                b.verts[f.verts[2] as usize],
            );
            if d < best {
                best = d;
            }
        }
    }
    for v in &b.verts {
        for f in &a.faces {
            let d = point_triangle_distance(
                *v,
                a.verts[f.verts[0] as usize],
                a.verts[f.verts[1] as usize],
                a.verts[f.verts[2] as usize],
            );
            if d < best {
                best = d;
            }
        }
    }
    finite(ctx.line, "clearance", best)
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Distance from a point to a triangle: distance to the
/// closest point of the triangle (interior via barycentric
/// projection, otherwise the nearest edge segment).
fn point_triangle_distance(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    let closest = if d1 <= 0.0 && d2 <= 0.0 {
        a
    } else {
        let bp = sub3(p, b);
        let d3 = dot3(ab, bp);
        let d4 = dot3(ac, bp);
        if d3 >= 0.0 && d4 <= d3 {
            b
        } else {
            let vc = d1 * d4 - d3 * d2;
            if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
                let v = d1 / (d1 - d3);
                [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v]
            } else {
                let cp = sub3(p, c);
                let d5 = dot3(ab, cp);
                let d6 = dot3(ac, cp);
                if d6 >= 0.0 && d5 <= d6 {
                    c
                } else {
                    let vb = d5 * d2 - d1 * d6;
                    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
                        let w = d2 / (d2 - d6);
                        [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w]
                    } else {
                        let va = d3 * d6 - d5 * d4;
                        if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
                            let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
                            let bc = sub3(c, b);
                            [b[0] + bc[0] * w, b[1] + bc[1] * w, b[2] + bc[2] * w]
                        } else {
                            let denom = 1.0 / (va + vb + vc);
                            let v = vb * denom;
                            let w = vc * denom;
                            [
                                a[0] + ab[0] * v + ac[0] * w,
                                a[1] + ab[1] * v + ac[1] * w,
                                a[2] + ab[2] * v + ac[2] * w,
                            ]
                        }
                    }
                }
            }
        }
    };
    let d = sub3(p, closest);
    dot3(d, d).sqrt()
}

/// The cross-section of a mesh at height `z`, as a thin
/// watertight sliver solid: the boolean intersection of the
/// mesh with a slab box spanning the mesh's XY bounds and
/// z in [z - 0.0005, z + 0.0005]. (Route documented in
/// DESIGN.md: a clipped-and-capped solid, returned as the
/// sliver itself.)
fn section(ctx: &Ctx, mesh: &Mesh, z: f64) -> Result<Mesh, EvalError> {
    if mesh.verts.is_empty() {
        return Err(ctx.err("section() of an empty mesh".to_string()));
    }
    let (lo, hi) = bbox(mesh);
    let cx = (lo[0] + hi[0]) / 2.0;
    let cy = (lo[1] + hi[1]) / 2.0;
    let slab = Mesh::box_at(
        [hi[0] - lo[0] + 2.0, hi[1] - lo[1] + 2.0, 0.001],
        [cx, cy, z],
    );
    boolean(mesh, &slab, BoolOp::Intersection).map_err(|e| ctx.op_err(e))
}

// ---------------------------------------------------------------------------
// Selector strings.

fn parse_face_selector(ctx: &Ctx, text: &str) -> Result<Selector, EvalError> {
    let sel = match text {
        "top" => Selector::Faces(FaceDir::Top),
        "bottom" => Selector::Faces(FaceDir::Bottom),
        "front" => Selector::Faces(FaceDir::Front),
        "back" => Selector::Faces(FaceDir::Back),
        "left" => Selector::Faces(FaceDir::Left),
        "right" => Selector::Faces(FaceDir::Right),
        "sides" => Selector::Faces(FaceDir::Sides),
        "all" => Selector::Faces(FaceDir::All),
        _ => {
            if let Some(tag) = text.strip_prefix("tagged:") {
                if tag.is_empty() {
                    return Err(ctx.err("face selector 'tagged:' needs a tag name".to_string()));
                }
                Selector::Tagged(tag.to_string())
            } else {
                return Err(ctx.err(format!(
                    "unknown face selector '{text}' (want top, bottom, front, back, left, right, sides, all or tagged:<name>)"
                )));
            }
        }
    };
    Ok(sel)
}

fn parse_edge_selector(ctx: &Ctx, text: &str) -> Result<Selector, EvalError> {
    let class = match text {
        "vertical" => EdgeClass::Vertical,
        "horizontal" => EdgeClass::Horizontal,
        "top_rim" => EdgeClass::TopRim,
        "bottom_rim" => EdgeClass::BottomRim,
        "outer_rim" => EdgeClass::OuterRim,
        "boundary" => EdgeClass::Boundary,
        "all" => EdgeClass::All,
        // Bare "sharp" uses a 30-degree threshold.
        "sharp" => EdgeClass::Sharp { degrees: 30.0 },
        _ => {
            if let Some(rest) = text.strip_prefix("sharp:") {
                match rest.parse::<f64>() {
                    Ok(degrees) if degrees.is_finite() && degrees >= 0.0 => {
                        EdgeClass::Sharp { degrees }
                    }
                    _ => {
                        return Err(ctx.err(format!(
                            "edge selector '{text}': 'sharp:' needs a degree count"
                        )));
                    }
                }
            } else {
                return Err(ctx.err(format!(
                    "unknown edge selector '{text}' (want vertical, horizontal, top_rim, bottom_rim, outer_rim, boundary, sharp, sharp:<deg> or all)"
                )));
            }
        }
    };
    Ok(Selector::Edges(class))
}

// ---------------------------------------------------------------------------
// Pipe stages.

fn apply_stage(
    ctx: &mut Ctx,
    name: &str,
    mesh: Arc<Mesh>,
    args: &Args,
) -> Result<Value, EvalError> {
    let had_uvs = mesh.uvs.is_some();
    let out: Mesh = match name {
        "move" => {
            let delta = if args.pos.len() == 1 {
                as_vec3(ctx, &args.pos[0], "move() argument")?
            } else {
                [
                    args.pos_num(ctx, name, 0, "x")?,
                    args.pos_num(ctx, name, 1, "y")?,
                    args.pos_num(ctx, name, 2, "z")?,
                ]
            };
            mesh.translated(delta)
        }
        "rot" => {
            let rx = args.pos_num(ctx, name, 0, "rx")?;
            let ry = args.pos_num(ctx, name, 1, "ry")?;
            let rz = args.pos_num(ctx, name, 2, "rz")?;
            ops::rotate(&mesh, rx, ry, rz).map_err(|e| ctx.op_err(e))?
        }
        "scale" => {
            let factor = if args.pos.len() == 1 {
                let s = args.pos_num(ctx, name, 0, "s")?;
                [s, s, s]
            } else {
                [
                    args.pos_num(ctx, name, 0, "sx")?,
                    args.pos_num(ctx, name, 1, "sy")?,
                    args.pos_num(ctx, name, 2, "sz")?,
                ]
            };
            mesh.scaled(factor)
        }
        "mirror" => {
            let axis_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("mirror() is missing argument 'axis'".to_string()))?;
            let axis = axis_of(ctx, axis_v, "mirror() argument 'axis'")?;
            ops::mirror(&mesh, axis).map_err(|e| ctx.op_err(e))?
        }
        "align" => {
            let axis_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("align() is missing argument 'axis'".to_string()))?;
            let axis = axis_of(ctx, axis_v, "align() argument 'axis'")?;
            let mode_v = args
                .pos
                .get(1)
                .ok_or_else(|| ctx.err("align() is missing argument 'mode'".to_string()))?;
            let mode = match as_str(ctx, mode_v, "align() argument 'mode'")? {
                "min" => AlignMode::Min,
                "center" => AlignMode::Center,
                "max" => AlignMode::Max,
                other => {
                    return Err(ctx.err(format!(
                        "align() mode must be \"min\", \"center\" or \"max\", got \"{other}\""
                    )));
                }
            };
            let val = args.pos_num(ctx, name, 2, "val")?;
            ops::align_to(&mesh, axis, mode, val).map_err(|e| ctx.op_err(e))?
        }
        "align_z0" => {
            let z = args.pos_num(ctx, name, 0, "z")?;
            ops::align_to(&mesh, Axis::Z, AlignMode::Min, z).map_err(|e| ctx.op_err(e))?
        }
        "on" => {
            args.check_kw(ctx, name, &["gap"])?;
            let base_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("on() is missing argument 'base'".to_string()))?;
            let base = as_mesh(ctx, base_v, "on() argument 'base'")?;
            let gap = match args.opt_pos_num(ctx, name, 1, "gap")? {
                Some(v) => v,
                None => args.kw_num(ctx, name, "gap", 0.0)?,
            };
            ops::on_top(&mesh, &base, gap).map_err(|e| ctx.op_err(e))?
        }
        "add" | "cut" | "intersect" => {
            args.check_kw(ctx, name, &["at"])?;
            let tool_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err(format!("{name}() is missing argument 'tool'")))?;
            let tool = as_mesh(ctx, tool_v, &format!("{name}() argument 'tool'"))?;
            let op = match name {
                "add" => BoolOp::Union,
                "cut" => BoolOp::Difference,
                _ => BoolOp::Intersection,
            };
            boolean_placed(ctx, &mesh, &tool, op, args, name)?
        }
        "bevel" => {
            let sel_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("bevel() is missing argument 'edges'".to_string()))?;
            let sel_text = as_str(ctx, sel_v, "bevel() argument 'edges'")?;
            let selector = parse_edge_selector(ctx, sel_text)?;
            let edges = resolve_edges(&mesh, &selector).map_err(|e| ctx.op_err(e.into()))?;
            let width = args.pos_num(ctx, name, 1, "w")?;
            let segs = args.count(ctx, name, 2, "segs", 1)?;
            ops::bevel(&mesh, &edges, width, segs).map_err(|e| ctx.op_err(e))?
        }
        "shell" => {
            let t = args.pos_num(ctx, name, 0, "t")?;
            let open_top = args.pos_bool_at(ctx, name, 1, "open_top", true)?;
            ops::shell(&mesh, t, open_top).map_err(|e| ctx.op_err(e))?
        }
        "subsurf" => {
            let levels = args.count(ctx, name, 0, "levels", 1)?;
            ops::subsurf(&mesh, levels).map_err(|e| ctx.op_err(e))?
        }
        "extrude" => {
            let sel_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("extrude() is missing argument 'faces'".to_string()))?;
            let sel_text = as_str(ctx, sel_v, "extrude() argument 'faces'")?;
            let selector = parse_face_selector(ctx, sel_text)?;
            let faces = resolve_faces(&mesh, &selector).map_err(|e| ctx.op_err(e.into()))?;
            let d = args.pos_num(ctx, name, 1, "d")?;
            extrude_faces(&mesh, &faces, d).map_err(|e| ctx.op_err(e))?
        }
        "inset" => {
            let sel_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("inset() is missing argument 'faces'".to_string()))?;
            let sel_text = as_str(ctx, sel_v, "inset() argument 'faces'")?;
            let selector = parse_face_selector(ctx, sel_text)?;
            let faces = resolve_faces(&mesh, &selector).map_err(|e| ctx.op_err(e.into()))?;
            let amt = args.pos_num(ctx, name, 1, "amt")?;
            let depth = match args.opt_pos_num(ctx, name, 2, "depth")? {
                Some(v) => v,
                None => args.kw_num(ctx, name, "depth", 0.0)?,
            };
            ops::inset_faces(&mesh, &faces, amt, depth).map_err(|e| ctx.op_err(e))?
        }
        "mat" => return apply_mat(ctx, &mesh, args).map(|m| Value::Mesh(Arc::new(m))),
        "color" => {
            let r = args.pos_num(ctx, name, 0, "r")?;
            let g = args.pos_num(ctx, name, 1, "g")?;
            let b = args.pos_num(ctx, name, 2, "b")?;
            let a = args.opt_pos_num(ctx, name, 3, "a")?.unwrap_or(1.0);
            let mut out = (*mesh).clone();
            let mut material = Material::new("color");
            material.base_color = [
                srgb_to_linear(r) as f32,
                srgb_to_linear(g) as f32,
                srgb_to_linear(b) as f32,
                a as f32,
            ];
            let idx = intern_material(&mut out, material);
            for face in &mut out.faces {
                face.mat = Some(idx);
            }
            out
        }
        "array" | "pattern_linear" => {
            let n = args.count(ctx, name, 0, "n", 0)?;
            if n == 0 {
                return Err(ctx.err(format!("{name}() is missing argument 'n'")));
            }
            let step_v = args
                .pos
                .get(1)
                .or_else(|| args.kw.get("step"))
                .ok_or_else(|| ctx.err(format!("{name}() is missing argument 'step'")))?;
            let step = as_vec3(ctx, step_v, &format!("{name}() argument 'step'"))?;
            ops::array(&mesh, n, step).map_err(|e| ctx.op_err(e))?
        }
        "radial" | "pattern_radial" => {
            args.check_kw(ctx, name, &["r", "axis"])?;
            let n = args.count(ctx, name, 0, "n", 0)?;
            if n == 0 {
                return Err(ctx.err(format!("{name}() is missing argument 'n'")));
            }
            let r = match args.opt_pos_num(ctx, name, 1, "r")? {
                Some(v) => v,
                None => match args.kw.get("r") {
                    Some(v) => as_num(ctx, v, &format!("{name}() argument 'r'"))?,
                    None => {
                        return Err(ctx.err(format!("{name}() is missing argument 'r'")));
                    }
                },
            };
            let axis = match args.kw.get("axis") {
                Some(v) => axis_of(ctx, v, &format!("{name}() argument 'axis'"))?,
                None => Axis::Z,
            };
            ops::radial(&mesh, n, r, axis).map_err(|e| ctx.op_err(e))?
        }
        "tag" => {
            let tag_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("tag() is missing argument 'name'".to_string()))?;
            let tag = as_str(ctx, tag_v, "tag() argument 'name'")?;
            let all: BTreeSet<usize> = (0..mesh.faces.len()).collect();
            if all.is_empty() {
                return Err(ctx.err("tag() on a mesh with no faces".to_string()));
            }
            tag_faces(&mesh, &all, tag)
        }
        "section" => {
            let z = args.pos_num(ctx, name, 0, "z")?;
            section(ctx, &mesh, z)?
        }
        "uv_project" => {
            args.check_kw(ctx, name, &["axis", "faces", "set"])?;
            let kind_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("uv_project() is missing argument 'kind'".to_string()))?;
            let kind = as_str(ctx, kind_v, "uv_project() argument 'kind'")?;
            let axis = match args.kw.get("axis") {
                Some(v) => axis_of(ctx, v, "uv_project() argument 'axis'")?,
                None => Axis::Z,
            };
            let projection = match kind {
                "planar" => ops::UvProjection::Planar(axis),
                "box" => ops::UvProjection::Box,
                "cylindrical" => ops::UvProjection::Cylindrical(axis),
                other => {
                    return Err(ctx.err(format!(
                        "uv_project() kind must be \"planar\", \"box\" or \"cylindrical\", got \"{other}\""
                    )));
                }
            };
            let selected = uv_face_selection(ctx, &mesh, args)?;
            let set = uv_set_kwarg(ctx, args)?;
            ops::uv_project(&mesh, projection, selected.as_ref(), set).map_err(|e| ctx.op_err(e))?
        }
        "uv_transform" => {
            args.check_kw(ctx, name, &["scale", "offset", "rotate", "flip", "faces", "set"])?;
            let (mut su, mut sv) = (1.0, 1.0);
            if let Some(v) = args.kw.get("scale") {
                match v {
                    Value::Num(s) => {
                        su = *s;
                        sv = *s;
                    }
                    other => {
                        let p = as_vec2(ctx, other, "uv_transform() argument 'scale'")?;
                        su = p.0;
                        sv = p.1;
                    }
                }
            }
            let (mut ou, mut ov) = (0.0, 0.0);
            if let Some(v) = args.kw.get("offset") {
                let p = as_vec2(ctx, v, "uv_transform() argument 'offset'")?;
                ou = p.0;
                ov = p.1;
            }
            let rotate = args.kw_num(ctx, name, "rotate", 0.0)?;
            let (mut flip_u, mut flip_v) = (false, false);
            if let Some(v) = args.kw.get("flip") {
                match as_str(ctx, v, "uv_transform() argument 'flip'")? {
                    "u" => flip_u = true,
                    "v" => flip_v = true,
                    "uv" | "both" => {
                        flip_u = true;
                        flip_v = true;
                    }
                    other => {
                        return Err(ctx.err(format!(
                            "uv_transform() flip must be \"u\", \"v\" or \"uv\", got \"{other}\""
                        )));
                    }
                }
            }
            let selected = uv_face_selection(ctx, &mesh, args)?;
            let set = uv_set_kwarg(ctx, args)?;
            ops::uv_transform(
                &mesh,
                [su, sv],
                [ou, ov],
                rotate,
                flip_u,
                flip_v,
                selected.as_ref(),
                set,
            )
            .map_err(|e| ctx.op_err(e))?
        }
        "add_target" => {
            args.check_kw(ctx, name, &["from"])?;
            let name_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("add_target() is missing argument 'name'".to_string()))?;
            let tname = as_str(ctx, name_v, "add_target() argument 'name'")?.to_string();
            let from_v = args
                .kw
                .get("from")
                .ok_or_else(|| ctx.err("add_target() is missing argument 'from'".to_string()))?;
            let posed = as_mesh(ctx, from_v, "add_target() argument 'from'")?;
            ops::add_target(&mesh, &posed, &tname).map_err(|e| ctx.op_err(e))?
        }
        "set_weight" => {
            let name_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("set_weight() is missing argument 'name'".to_string()))?;
            let tname = as_str(ctx, name_v, "set_weight() argument 'name'")?.to_string();
            let w = args.pos_num(ctx, name, 1, "w")?;
            ops::set_weight(&mesh, &tname, w).map_err(|e| ctx.op_err(e))?
        }
        // `paint_weight(joint="spine", w=1.0, faces="...")`:
        // hard-assign the named joint as the sole influence
        // for every vertex of the selected faces. v1 painting
        // is hard assignment, so `w` must be 1.0. The joint
        // resolves in the skeleton the mesh is bound to.
        "paint_weight" => {
            args.check_kw(ctx, name, &["joint", "w", "faces"])?;
            let joint_v = args
                .kw
                .get("joint")
                .ok_or_else(|| ctx.err("paint_weight() is missing argument 'joint'".to_string()))?;
            let joint = as_str(ctx, joint_v, "paint_weight() argument 'joint'")?.to_string();
            let w = args.kw_num(ctx, name, "w", 1.0)?;
            let Some(faces) = uv_face_selection(ctx, &mesh, args)? else {
                return Err(ctx.err(
                    "paint_weight() is missing argument 'faces' (a selector naming the faces to paint)"
                        .to_string(),
                ));
            };
            let Some(skel_idx) = mesh.skin else {
                return Err(ctx.err(
                    "paint_weight refused: the mesh is not bound to a skeleton (bind it with skin() first)"
                        .to_string(),
                ));
            };
            let Some(skeleton) = ctx.doc.skeletons().get(skel_idx as usize) else {
                return Err(ctx.err(format!(
                    "paint_weight refused: the mesh is bound to skeleton index {skel_idx}, which the document does not carry"
                )));
            };
            ops::paint_weight(&mesh, skeleton, &joint, w, &faces).map_err(|e| ctx.op_err(e))?
        }
        "drop_target" => {
            let name_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("drop_target() is missing argument 'name'".to_string()))?;
            let tname = as_str(ctx, name_v, "drop_target() argument 'name'")?.to_string();
            ops::drop_target(&mesh, &tname).map_err(|e| ctx.op_err(e))?
        }
        "bend" => {
            args.check_kw(ctx, name, &["axis", "angle", "center"])?;
            let axis_v = args
                .pos
                .first()
                .or_else(|| args.kw.get("axis"))
                .ok_or_else(|| ctx.err("bend() is missing argument 'axis'".to_string()))?;
            let axis = axis_of(ctx, axis_v, "bend() argument 'axis'")?;
            let angle = match args.opt_pos_num(ctx, name, 1, "angle")? {
                Some(v) => v,
                None => args
                    .opt_kw_num(ctx, name, "angle")?
                    .ok_or_else(|| ctx.err("bend() is missing argument 'angle'".to_string()))?,
            };
            let center = match args.kw.get("center") {
                Some(v) => Some(as_num(ctx, v, "bend() argument 'center'")?),
                None => args.opt_pos_num(ctx, name, 2, "center")?,
            };
            ops::bend(&mesh, axis, angle, center).map_err(|e| ctx.op_err(e))?
        }
        "twist" => {
            args.check_kw(ctx, name, &["axis", "angle", "from", "to"])?;
            let axis_v = args
                .pos
                .first()
                .or_else(|| args.kw.get("axis"))
                .ok_or_else(|| ctx.err("twist() is missing argument 'axis'".to_string()))?;
            let axis = axis_of(ctx, axis_v, "twist() argument 'axis'")?;
            let angle = match args.opt_pos_num(ctx, name, 1, "angle")? {
                Some(v) => v,
                None => args
                    .opt_kw_num(ctx, name, "angle")?
                    .ok_or_else(|| ctx.err("twist() is missing argument 'angle'".to_string()))?,
            };
            let from = match args.kw.get("from") {
                Some(v) => Some(as_num(ctx, v, "twist() argument 'from'")?),
                None => None,
            };
            let to = match args.kw.get("to") {
                Some(v) => Some(as_num(ctx, v, "twist() argument 'to'")?),
                None => None,
            };
            ops::twist(&mesh, axis, angle, from, to).map_err(|e| ctx.op_err(e))?
        }
        "taper" => {
            args.check_kw(ctx, name, &["axis", "from", "to"])?;
            let axis_v = args
                .pos
                .first()
                .ok_or_else(|| ctx.err("taper() is missing argument 'axis'".to_string()))?;
            let axis = axis_of(ctx, axis_v, "taper() argument 'axis'")?;
            let from_scale = args.pos_num(ctx, name, 1, "from_scale")?;
            let to_scale = args.pos_num(ctx, name, 2, "to_scale")?;
            let from = match args.kw.get("from") {
                Some(v) => Some(as_num(ctx, v, "taper() argument 'from'")?),
                None => None,
            };
            let to = match args.kw.get("to") {
                Some(v) => Some(as_num(ctx, v, "taper() argument 'to'")?),
                None => None,
            };
            ops::taper(&mesh, axis, from_scale, to_scale, from, to).map_err(|e| ctx.op_err(e))?
        }
        _ => {
            return Err(ctx.err(format!("unknown pipe stage '{name}'")));
        }
    };
    // A stage whose op clears the UV set (bevel, shell,
    // subsurf, booleans, section) must never do so silently:
    // the clear is reported in the eval observation lines.
    if had_uvs && out.uvs.is_none() {
        ctx.extra_observations.push(format!(
            "uv-cleared: stage '{name}' dropped the UV set (this operation does not preserve UVs)"
        ));
    }
    // The same never-silent discipline for morph targets: a
    // topology stage that clears them reports the clear.
    // (add_target / set_weight / drop_target manage targets
    // explicitly and are exempt.)
    let had_targets = !mesh.targets.is_empty();
    if had_targets
        && out.targets.is_empty()
        && !matches!(name, "add_target" | "set_weight" | "drop_target")
    {
        ctx.extra_observations.push(format!(
            "morph-cleared: stage '{name}' dropped the morph targets (this operation does not preserve morphs)"
        ));
    }
    // The same never-silent discipline for skins: a stage
    // that drops the skin binding reports the clear.
    // (paint_weight manages skin data explicitly.)
    if mesh.skin.is_some() && out.skin.is_none() && name != "paint_weight" {
        ctx.extra_observations.push(format!(
            "skin-cleared: stage '{name}' dropped the skin binding and joint/weight arrays (this operation does not preserve skins)"
        ));
    }
    Ok(Value::Mesh(Arc::new(out)))
}

/// The `set=` kwarg of the UV stages: 0 (default) targets
/// TEXCOORD_0 (`uvs`), 1 targets TEXCOORD_1 (`uvs1`).
fn uv_set_kwarg(ctx: &Ctx, args: &Args) -> Result<usize, EvalError> {
    match args.kw.get("set") {
        None => Ok(0),
        Some(v) => {
            let n = as_num(ctx, v, "uv stage argument 'set'")?;
            if n == 0.0 {
                Ok(0)
            } else if n == 1.0 {
                Ok(1)
            } else {
                Err(ctx.err(format!(
                    "uv stage refused: set must be 0 or 1, got {n}"
                )))
            }
        }
    }
}

/// The optional `faces=` selector shared by the UV stages:
/// the face set it resolves to, or `None` for the whole mesh.
fn uv_face_selection(
    ctx: &Ctx,
    mesh: &Mesh,
    args: &Args,
) -> Result<Option<BTreeSet<usize>>, EvalError> {
    match args.kw.get("faces") {
        Some(v) => {
            let text = as_str(ctx, v, "uv stage argument 'faces'")?;
            let selector = parse_face_selector(ctx, text)?;
            let set = resolve_faces(mesh, &selector).map_err(|e| ctx.op_err(e.into()))?;
            Ok(Some(set))
        }
        None => Ok(None),
    }
}

/// A boolean stage with `at=` placements: the tool is placed
/// at each point (a single untranslated placement when `at` is
/// absent) and the boolean applied per placement, 512 max.
fn boolean_placed(
    ctx: &Ctx,
    base: &Mesh,
    tool: &Mesh,
    op: BoolOp,
    args: &Args,
    fname: &str,
) -> Result<Mesh, EvalError> {
    let mut points: Vec<[f64; 3]> = Vec::new();
    match args.kw.get("at") {
        None => points.push([0.0, 0.0, 0.0]),
        Some(Value::Vec3(p)) => points.push(*p),
        Some(Value::List(items)) => {
            if items.len() > MAX_PLACEMENTS {
                return Err(ctx.err(format!(
                    "placement budget exceeded: {fname}() at=[...] has {} placements (limit {MAX_PLACEMENTS})",
                    items.len()
                )));
            }
            for item in items {
                points.push(as_vec3(ctx, item, &format!("{fname}() at= placement"))?);
            }
        }
        Some(other) => points.push(as_vec3(ctx, other, &format!("{fname}() at= placement"))?),
    }
    if points.is_empty() {
        return Err(ctx.err(format!("{fname}() at=[] places no tool; refusing")));
    }
    let mut result = base.clone();
    for p in points {
        let placed = tool.translated(p);
        result = boolean(&result, &placed, op).map_err(|e| ctx.op_err(e))?;
    }
    Ok(result)
}

/// Exact sRGB electro-optical transfer function (piecewise),
/// mapping a display component in 0..=1 to linear light.
fn srgb_to_linear(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_triple(ctx: &Ctx, v: &Value, what: &str) -> Result<[f64; 3], EvalError> {
    let p = as_vec3(ctx, v, what)?;
    Ok([
        srgb_to_linear(p[0]),
        srgb_to_linear(p[1]),
        srgb_to_linear(p[2]),
    ])
}

/// Append a material to a mesh's table, or replace the
/// same-named entry; returns its index.
fn intern_material(mesh: &mut Mesh, material: Material) -> u32 {
    if let Some(i) = mesh.materials.iter().position(|m| m.name == material.name) {
        mesh.materials[i] = material;
        return i as u32;
    }
    mesh.materials.push(material);
    (mesh.materials.len() - 1) as u32
}

/// `mat(name, color=(r,g,b[,a]), metallic=, roughness=,
/// emissive=(r,g,b), emissive_strength=, double_sided=,
/// map=, mr_map=, normal_map=, emissive_map=, occlusion_map=,
/// faces=)`: colour inputs are display sRGB and are stored
/// linear (exact sRGB EOTF). The `*_map` kwargs name an image
/// bound with `image()`; an unknown name refuses. The
/// material is appended to the mesh's table (or replaces a
/// same-named entry) and assigned to the selected faces
/// (default: all).
fn apply_mat(ctx: &Ctx, mesh: &Mesh, args: &Args) -> Result<Mesh, EvalError> {
    args.check_kw(
        ctx,
        "mat",
        &[
            "color",
            "metallic",
            "roughness",
            "alpha",
            "emissive",
            "emissive_strength",
            "double_sided",
            "faces",
            "map",
            "mr_map",
            "normal_map",
            "emissive_map",
            "occlusion_map",
        ],
    )?;
    let name_v = args
        .pos
        .first()
        .ok_or_else(|| ctx.err("mat() is missing argument 'name'".to_string()))?;
    let mat_name = as_str(ctx, name_v, "mat() argument 'name'")?.to_string();
    let mut material = Material::new(&mat_name);
    if let Some(color) = args.kw.get("color") {
        let (rgb, alpha) = match color {
            Value::Vec3(p) => ([p[0], p[1], p[2]], None),
            Value::List(items) if items.len() == 3 || items.len() == 4 => {
                let mut nums = Vec::with_capacity(items.len());
                for item in items {
                    nums.push(as_num(ctx, item, "mat() argument 'color'")?);
                }
                (
                    [nums[0], nums[1], nums[2]],
                    if nums.len() == 4 { Some(nums[3]) } else { None },
                )
            }
            other => {
                return Err(ctx.err(format!(
                    "mat() argument 'color' must be (r, g, b[, a]), got {}",
                    type_name(other)
                )));
            }
        };
        let linear = [
            srgb_to_linear(rgb[0]),
            srgb_to_linear(rgb[1]),
            srgb_to_linear(rgb[2]),
        ];
        material.base_color = [
            linear[0] as f32,
            linear[1] as f32,
            linear[2] as f32,
            alpha.unwrap_or(1.0) as f32,
        ];
    }
    if let Some(alpha) = args.opt_kw_num(ctx, "mat", "alpha")? {
        material.base_color[3] = alpha as f32;
    }
    material.metallic = args.kw_num(ctx, "mat", "metallic", 0.0)? as f32;
    material.roughness = args.kw_num(ctx, "mat", "roughness", 0.5)? as f32;
    if let Some(emissive) = args.kw.get("emissive") {
        let linear = srgb_triple(ctx, emissive, "mat() argument 'emissive'")?;
        material.emissive = [linear[0] as f32, linear[1] as f32, linear[2] as f32];
    }
    material.emissive_strength = args.kw_num(ctx, "mat", "emissive_strength", 1.0)? as f32;
    material.double_sided = args.kw_bool(ctx, "mat", "double_sided", false)?;
    // Texture slots: each kwarg names a bound image.
    let map_ref = |key: &str| -> Result<Option<crate::texture::TextureRef>, EvalError> {
        match args.kw.get(key) {
            Some(v) => {
                let img_name = as_str(ctx, v, &format!("mat() argument '{key}'"))?;
                let idx = ctx.doc.image_index(img_name).ok_or_else(|| {
                    ctx.err(format!(
                        "mat() argument '{key}' names unknown image '{img_name}' (bind it with image() first)"
                    ))
                })?;
                Ok(Some(crate::texture::TextureRef {
                    image: idx,
                    tex_coord: 0,
                    sampler: None,
                }))
            }
            None => Ok(None),
        }
    };
    material.base_color_map = map_ref("map")?;
    material.metallic_roughness_map = map_ref("mr_map")?;
    material.normal_map = map_ref("normal_map")?;
    material.emissive_map = map_ref("emissive_map")?;
    material.occlusion_map = map_ref("occlusion_map")?;
    let mut out = mesh.clone();
    let idx = intern_material(&mut out, material);
    let selected: BTreeSet<usize> = match args.kw.get("faces") {
        Some(v) => {
            let text = as_str(ctx, v, "mat() argument 'faces'")?;
            let selector = parse_face_selector(ctx, text)?;
            resolve_faces(&out, &selector).map_err(|e| ctx.op_err(e.into()))?
        }
        None => (0..out.faces.len()).collect(),
    };
    for fi in selected {
        out.faces[fi].mat = Some(idx);
    }
    Ok(out)
}
