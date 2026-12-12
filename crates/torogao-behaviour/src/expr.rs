//! The deterministic guard/check expression language (DESIGN.md
//! §6/C6): comparisons between a blackboard variable and a literal,
//! combined with all/any/not. Guards are data; no arbitrary code
//! evaluation exists in this crate.

use crate::error::LoadError;
use crate::value::{LiteralParser, Value, tokenise_expr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CmpOp {
    pub fn parse(s: &str) -> Option<CmpOp> {
        match s {
            "==" => Some(CmpOp::Eq),
            "!=" => Some(CmpOp::Ne),
            "<" => Some(CmpOp::Lt),
            "<=" => Some(CmpOp::Le),
            ">" => Some(CmpOp::Gt),
            ">=" => Some(CmpOp::Ge),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
        }
    }
}

/// Compare two values. Cross Int/Float comparisons are numeric.
/// Ordering across non-numeric or mismatched types is false;
/// equality across mismatched types is false (and `!=` true).
pub fn compare(op: CmpOp, left: &Value, right: &Value) -> bool {
    if let (Some(l), Some(r)) = (left.as_f64(), right.as_f64()) {
        return match op {
            CmpOp::Eq => l == r,
            CmpOp::Ne => l != r,
            CmpOp::Lt => l < r,
            CmpOp::Le => l <= r,
            CmpOp::Gt => l > r,
            CmpOp::Ge => l >= r,
        };
    }
    match op {
        CmpOp::Eq => left == right,
        CmpOp::Ne => left != right,
        CmpOp::Lt | CmpOp::Le | CmpOp::Gt | CmpOp::Ge => {
            if let (Value::Str(a), Value::Str(b)) = (left, right) {
                match op {
                    CmpOp::Lt => a < b,
                    CmpOp::Le => a <= b,
                    CmpOp::Gt => a > b,
                    CmpOp::Ge => a >= b,
                    _ => unreachable!(),
                }
            } else {
                false
            }
        }
    }
}

/// A guard expression. `Cmp` reads the named variable through the
/// resolver; a missing variable makes the comparison false.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Cmp {
        var: String,
        op: CmpOp,
        value: Value,
    },
    All(Vec<Expr>),
    Any(Vec<Expr>),
    Not(Box<Expr>),
    Const(bool),
}

impl Expr {
    pub fn eval(&self, resolve: &dyn Fn(&str) -> Option<Value>) -> bool {
        match self {
            Expr::Cmp { var, op, value } => match resolve(var) {
                Some(v) => compare(*op, &v, value),
                None => false,
            },
            Expr::All(items) => items.iter().all(|e| e.eval(resolve)),
            Expr::Any(items) => items.iter().any(|e| e.eval(resolve)),
            Expr::Not(inner) => !inner.eval(resolve),
            Expr::Const(b) => *b,
        }
    }

    /// Canonical text form.
    pub fn to_source(&self) -> String {
        match self {
            Expr::Cmp { var, op, value } => format!("{var} {} {}", op.name(), value.to_literal()),
            Expr::All(items) => {
                let parts: Vec<String> = items.iter().map(Expr::to_source).collect();
                format!("all({})", parts.join(", "))
            }
            Expr::Any(items) => {
                let parts: Vec<String> = items.iter().map(Expr::to_source).collect();
                format!("any({})", parts.join(", "))
            }
            Expr::Not(inner) => format!("not({})", inner.to_source()),
            Expr::Const(b) => b.to_string(),
        }
    }

    /// Parse an expression from source text (the part of a format
    /// line after `guard`, `condition`, etc.).
    pub fn parse(src: &str, line: usize) -> Result<Expr, LoadError> {
        let tokens = tokenise_expr(src);
        let mut p = ExprParser {
            tokens: &tokens,
            pos: 0,
            line,
        };
        let e = p.parse_expr()?;
        if p.pos != tokens.len() {
            return Err(LoadError::Syntax {
                line,
                message: "trailing tokens after expression".to_string(),
            });
        }
        Ok(e)
    }
}

struct ExprParser<'a> {
    tokens: &'a [String],
    pos: usize,
    line: usize,
}

impl<'a> ExprParser<'a> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.pos).map(String::as_str)
    }

    fn take(&mut self) -> Option<&str> {
        let t = self.tokens.get(self.pos).map(String::as_str);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn err(&self, message: &str) -> LoadError {
        LoadError::Syntax {
            line: self.line,
            message: message.to_string(),
        }
    }

    fn parse_expr(&mut self) -> Result<Expr, LoadError> {
        match self.peek() {
            Some("all") | Some("any") => {
                let is_all = self.take() == Some("all");
                if self.take() != Some("(") {
                    return Err(self.err("expected `(` after all/any"));
                }
                let mut items = Vec::new();
                if self.peek() == Some(")") {
                    self.take();
                } else {
                    loop {
                        items.push(self.parse_expr()?);
                        match self.take() {
                            Some(",") => continue,
                            Some(")") => break,
                            _ => return Err(self.err("expected `,` or `)` in guard combinator")),
                        }
                    }
                }
                Ok(if is_all {
                    Expr::All(items)
                } else {
                    Expr::Any(items)
                })
            }
            Some("not") => {
                self.take();
                if self.take() != Some("(") {
                    return Err(self.err("expected `(` after not"));
                }
                let inner = self.parse_expr()?;
                if self.take() != Some(")") {
                    return Err(self.err("expected `)` after not(...)"));
                }
                Ok(Expr::Not(Box::new(inner)))
            }
            Some("true") => {
                self.take();
                Ok(Expr::Const(true))
            }
            Some("false") => {
                self.take();
                Ok(Expr::Const(false))
            }
            Some(_) => {
                let var = self.take().unwrap_or("").to_string();
                let line = self.line;
                let op_tok = self.take().ok_or_else(|| LoadError::Syntax {
                    line,
                    message: "expected comparison operator".to_string(),
                })?;
                let op = CmpOp::parse(op_tok)
                    .ok_or_else(|| self.err("expected one of == != < <= > >="))?;
                // Reuse the literal parser over the remaining tokens
                // by collecting a window: literals here are single
                // values; lists may span multiple tokens.
                let rest: Vec<String> = self.tokens[self.pos..].to_vec();
                let mut lp = LiteralParser::new(&rest, self.line);
                let value = lp.parse_value()?;
                self.pos += lp.pos;
                Ok(Expr::Cmp { var, op, value })
            }
            None => Err(self.err("empty expression")),
        }
    }
}
