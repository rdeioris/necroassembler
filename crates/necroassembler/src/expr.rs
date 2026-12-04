//! Expressions: parsing (C-like precedence) and evaluation.

use crate::diag::{err, Diagnostic, Result, Span};
use crate::lexer::{Tok, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    BitNot,
    LogicNot,
    /// `<expr`: low byte
    Lo,
    /// `>expr`: high byte
    Hi,
    /// `^expr`: bank byte (bits 16-23)
    Bank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Mul,
    Div,
    Mod,
    Add,
    Sub,
    Shl,
    Shr,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    And,
    Xor,
    Or,
    LogicAnd,
    LogicOr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    Num(i64),
    Sym(String, Span),
    /// `$`: address of the current statement.
    Pc,
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
}

/// Looks up symbol values while evaluating. `Ok(None)` means "not known yet" (forward reference
/// in an early pass).
pub trait Symbols {
    fn lookup(&self, name: &str, span: Span) -> Result<Option<i64>>;
}

impl Expr {
    /// Evaluates the expression. Returns `Ok(None)` if some symbol is not known yet.
    pub fn eval(&self, syms: &dyn Symbols, pc: i64) -> Result<Option<i64>> {
        Ok(match self {
            Expr::Num(n) => Some(*n),
            Expr::Pc => Some(pc),
            Expr::Sym(name, span) => syms.lookup(name, *span)?,
            Expr::Unary(op, e) => e.eval(syms, pc)?.map(|v| match op {
                UnOp::Neg => v.wrapping_neg(),
                UnOp::BitNot => !v,
                UnOp::LogicNot => (v == 0) as i64,
                UnOp::Lo => v & 0xff,
                UnOp::Hi => (v >> 8) & 0xff,
                UnOp::Bank => (v >> 16) & 0xff,
            }),
            Expr::Binary(op, a, b) => {
                let (a, b) = match (a.eval(syms, pc)?, b.eval(syms, pc)?) {
                    (Some(a), Some(b)) => (a, b),
                    _ => return Ok(None),
                };
                Some(match op {
                    BinOp::Mul => a.wrapping_mul(b),
                    BinOp::Div | BinOp::Mod if b == 0 => return err(self.span().unwrap_or_default(), "division by zero"),
                    BinOp::Div => a.wrapping_div(b),
                    BinOp::Mod => a.wrapping_rem(b),
                    BinOp::Add => a.wrapping_add(b),
                    BinOp::Sub => a.wrapping_sub(b),
                    BinOp::Shl => a.wrapping_shl(b as u32),
                    BinOp::Shr => a.wrapping_shr(b as u32),
                    BinOp::Lt => (a < b) as i64,
                    BinOp::Gt => (a > b) as i64,
                    BinOp::Le => (a <= b) as i64,
                    BinOp::Ge => (a >= b) as i64,
                    BinOp::Eq => (a == b) as i64,
                    BinOp::Ne => (a != b) as i64,
                    BinOp::And => a & b,
                    BinOp::Xor => a ^ b,
                    BinOp::Or => a | b,
                    BinOp::LogicAnd => (a != 0 && b != 0) as i64,
                    BinOp::LogicOr => (a != 0 || b != 0) as i64,
                })
            }
        })
    }

    /// Span of the first symbol in the expression, if any (for error messages).
    pub fn span(&self) -> Option<Span> {
        match self {
            Expr::Sym(_, s) => Some(*s),
            Expr::Unary(_, e) => e.span(),
            Expr::Binary(_, a, b) => a.span().or_else(|| b.span()),
            _ => None,
        }
    }

    /// The symbol name if the expression is just a bare identifier.
    pub fn as_ident(&self) -> Option<&str> {
        match self {
            Expr::Sym(s, _) => Some(s),
            _ => None,
        }
    }
}

/// Parses a complete expression from `tokens`; every token must be consumed.
pub fn parse_expr(tokens: &[Token], whole: Span) -> Result<Expr> {
    if tokens.is_empty() {
        return err(whole, "expected an expression");
    }
    let mut p = Parser { toks: tokens, pos: 0, whole };
    let e = p.expr(0)?;
    if p.pos < tokens.len() {
        return err(tokens[p.pos].span, "unexpected token in expression");
    }
    Ok(e)
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    whole: Span,
}

fn binop(t: &Token) -> Option<(BinOp, u8)> {
    let p = match &t.tok {
        Tok::Punct(p) => *p,
        _ => return None,
    };
    Some(match p {
        "||" => (BinOp::LogicOr, 1),
        "&&" => (BinOp::LogicAnd, 2),
        "|" => (BinOp::Or, 3),
        "^" => (BinOp::Xor, 4),
        "&" => (BinOp::And, 5),
        "==" => (BinOp::Eq, 6),
        "!=" => (BinOp::Ne, 6),
        "<" => (BinOp::Lt, 7),
        ">" => (BinOp::Gt, 7),
        "<=" => (BinOp::Le, 7),
        ">=" => (BinOp::Ge, 7),
        "<<" => (BinOp::Shl, 8),
        ">>" => (BinOp::Shr, 8),
        "+" => (BinOp::Add, 9),
        "-" => (BinOp::Sub, 9),
        "*" => (BinOp::Mul, 10),
        "/" => (BinOp::Div, 10),
        "%" => (BinOp::Mod, 10),
        _ => return None,
    })
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.toks.get(self.pos)
    }

    fn expr(&mut self, min_prec: u8) -> Result<Expr> {
        let mut lhs = self.unary()?;
        while let Some(t) = self.peek() {
            let Some((op, prec)) = binop(t) else { break };
            if prec < min_prec {
                break;
            }
            self.pos += 1;
            let rhs = self.expr(prec + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr> {
        let Some(t) = self.peek() else {
            let at = self.toks.last().map(|t| t.span).unwrap_or(self.whole);
            return err(at, "expected a value");
        };
        let op = match &t.tok {
            Tok::Punct("-") => Some(UnOp::Neg),
            Tok::Punct("+") => None,
            Tok::Punct("~") => Some(UnOp::BitNot),
            Tok::Punct("!") => Some(UnOp::LogicNot),
            Tok::Punct("<") => Some(UnOp::Lo),
            Tok::Punct(">") => Some(UnOp::Hi),
            Tok::Punct("^") => Some(UnOp::Bank),
            _ => return self.primary(),
        };
        self.pos += 1;
        let e = self.unary()?;
        Ok(match op {
            Some(op) => Expr::Unary(op, Box::new(e)),
            None => e,
        })
    }

    fn primary(&mut self) -> Result<Expr> {
        let t = self.peek().unwrap();
        self.pos += 1;
        match &t.tok {
            Tok::Num(n) => Ok(Expr::Num(*n)),
            // a lone `.` is the current address, as in GNU as
            Tok::Ident(s) if s == "." => Ok(Expr::Pc),
            Tok::Ident(s) => Ok(Expr::Sym(s.clone(), t.span)),
            Tok::Punct("$") | Tok::Punct("*") => Ok(Expr::Pc),
            Tok::Punct("(") => {
                let e = self.expr(0)?;
                match self.peek() {
                    Some(c) if c.is_punct(")") => {
                        self.pos += 1;
                        Ok(e)
                    }
                    _ => err(t.span, "unbalanced '('"),
                }
            }
            // 'A' or, Motorola style, up to four characters packed big-endian ('DOS' + 0)
            Tok::Str(s) if (1..=4).contains(&s.len()) => Ok(Expr::Num(s.iter().fold(0i64, |a, b| a << 8 | *b as i64))),
            _ => Err(Diagnostic::error(t.span, "expected a value")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::{tokenize, Dialect};

    struct NoSyms;
    impl Symbols for NoSyms {
        fn lookup(&self, _: &str, _: Span) -> Result<Option<i64>> {
            Ok(Some(0x1234))
        }
    }

    fn ev(s: &str) -> i64 {
        let mut toks = tokenize(s, 0, &Dialect::default()).unwrap();
        toks.pop();
        parse_expr(&toks, Span::default()).unwrap().eval(&NoSyms, 0x100).unwrap().unwrap()
    }

    #[test]
    fn precedence() {
        assert_eq!(ev("2+3*4"), 14);
        assert_eq!(ev("(2+3)*4"), 20);
        assert_eq!(ev("1<<4|1"), 17);
        assert_eq!(ev("-2+5"), 3);
        assert_eq!(ev("10-4-3"), 3);
    }

    #[test]
    fn bytes_and_pc() {
        assert_eq!(ev("<lbl"), 0x34);
        assert_eq!(ev(">lbl"), 0x12);
        assert_eq!(ev("$+2"), 0x102);
        assert_eq!(ev("5+lbl"), 0x1239);
    }
}
