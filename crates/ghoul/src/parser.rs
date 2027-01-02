//! Builds the syntax tree. After an error it goes on at the next statement or the next top-level
//! item, so that one run reports several.

use crate::ast::*;
use crate::lexer::{tokenize, Tok, Token, KEYWORDS};
use necroassembler::diag::{err, Diagnostic, Result, Span};
use necroassembler::source::FileProvider;

/// A program's items with the files they came from (`Span::file` counts them).
pub struct Parsed {
    pub items: Vec<Item>,
    pub files: Vec<String>,
    /// What each file holds.
    pub texts: Vec<String>,
    pub errors: Vec<Diagnostic>,
}

/// Parses `source` and every file it uses, each once. `comment` starts a comment in `asm` blocks.
pub fn parse(name: &str, source: &str, comment: char, fs: &dyn FileProvider) -> Parsed {
    let (files, texts) = (vec![name.to_string()], vec![source.to_string()]);
    let mut parsed = Parsed { items: Vec::new(), files, texts, errors: Vec::new() };
    file(source, 0, comment, fs, &mut parsed);
    parsed
}

fn file(source: &str, id: u32, comment: char, fs: &dyn FileProvider, parsed: &mut Parsed) {
    let toks = match tokenize(source, id, comment) {
        Ok(toks) => toks,
        Err(e) => return parsed.errors.push(e),
    };
    let mut p = Parser { toks, pos: 0, errors: Vec::new(), no_struct: false, depth: 0 };
    while p.peek() != &Tok::End {
        if p.eat_newline() {
            continue;
        }
        if p.is_word("use") {
            match p.use_file() {
                Ok((path, span)) => match fs.read(&path, parsed.files.get(id as usize).map(String::as_str)) {
                    Ok((name, _)) if parsed.files.contains(&name) => {}
                    Ok((name, data)) => {
                        parsed.files.push(name);
                        let id = parsed.files.len() as u32 - 1;
                        let text = String::from_utf8_lossy(&data).into_owned();
                        parsed.texts.push(text.clone());
                        file(&text, id, comment, fs, parsed);
                    }
                    Err(e) => p.errors.push(Diagnostic::error(span, e)),
                },
                Err(e) => p.recover_item(e),
            }
            continue;
        }
        match p.item() {
            Ok(item) => parsed.items.push(item),
            Err(e) => p.recover_item(e),
        }
    }
    parsed.errors.append(&mut p.errors);
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    errors: Vec<Diagnostic>,
    /// In the header of an `if`, `while` or `for`, where `name {` starts the body.
    no_struct: bool,
    /// How many brackets, prefixes and blocks are open around the current token.
    depth: u32,
}

/// Far beyond what anyone writes, and what the stack can take.
const MAX_DEPTH: u32 = 64;

const ITEMS: &[&str] = &["cartridge", "use", "struct", "const", "let", "fn", "interrupt"];

/// How tightly an operator binds; higher is tighter.
fn precedence(op: &str) -> Option<(u8, BinOp)> {
    use BinOp::*;
    Some(match op {
        "||" => (1, Either),
        "&&" => (2, Both),
        "==" => (3, Eq),
        "!=" => (3, Ne),
        "<" => (3, Lt),
        "<=" => (3, Le),
        ">" => (3, Gt),
        ">=" => (3, Ge),
        "|" => (4, Or),
        "^" => (5, Xor),
        "&" => (6, And),
        "<<" => (7, Shl),
        ">>" => (7, Shr),
        "+" => (8, Add),
        "-" => (8, Sub),
        "*" => (9, Mul),
        "/" => (9, Div),
        "%" => (9, Rem),
        _ => return None,
    })
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }

    fn peek_at(&self, off: usize) -> &Tok {
        &self.toks[(self.pos + off).min(self.toks.len() - 1)].tok
    }

    fn span(&self) -> Span {
        self.toks[self.pos].span
    }

    fn last_span(&self) -> Span {
        self.toks[self.pos.saturating_sub(1)].span
    }

    fn next(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if t.tok != Tok::End {
            self.pos += 1;
        }
        t
    }

    fn is(&self, op: &str) -> bool {
        matches!(self.peek(), Tok::Op(o) if *o == op)
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::Name(n) if n == word)
    }

    fn eat(&mut self, op: &str) -> bool {
        let is = self.is(op);
        self.pos += is as usize;
        is
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let is = self.is_word(word);
        self.pos += is as usize;
        is
    }

    /// Parses something that can hold more of its kind.
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth == MAX_DEPTH {
            return err(self.span(), "this is nested too deeply");
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn eat_newline(&mut self) -> bool {
        let is = self.peek() == &Tok::Newline;
        self.pos += is as usize;
        is
    }

    fn skip_newlines(&mut self) {
        while self.eat_newline() {}
    }

    /// The current token as the user would recognise it.
    fn found(&self) -> String {
        match self.peek() {
            Tok::Name(n) => format!("'{n}'"),
            Tok::Num(n) => format!("'{n}'"),
            Tok::Str(s) => format!("\"{s}\""),
            Tok::Op(o) => format!("'{o}'"),
            Tok::Asm(_) => "an asm block".into(),
            Tok::Newline => "the end of the line".into(),
            Tok::End => "the end of the file".into(),
        }
    }

    fn expected<T>(&self, what: &str) -> Result<T> {
        err(self.span(), format!("expected {what}, found {}", self.found()))
    }

    fn need(&mut self, op: &str) -> Result<Span> {
        if self.is(op) {
            Ok(self.next().span)
        } else {
            self.expected(&format!("'{op}'"))
        }
    }

    fn name(&mut self, what: &str) -> Result<Name> {
        match self.peek() {
            Tok::Name(n) if KEYWORDS.contains(&n.as_str()) => {
                err(self.span(), format!("expected {what}, found '{n}', which is a word of the language"))
            }
            Tok::Name(n) => {
                let text = n.clone();
                Ok(Name { text, span: self.next().span })
            }
            _ => self.expected(what),
        }
    }

    fn end_of_statement(&mut self) -> Result<()> {
        if self.eat_newline() || self.is("}") || self.peek() == &Tok::End {
            Ok(())
        } else {
            self.expected("the end of the line")
        }
    }

    /// Skips to the next line that starts a top-level item.
    fn recover_item(&mut self, e: Diagnostic) {
        self.errors.push(e);
        self.no_struct = false;
        loop {
            match self.peek() {
                Tok::End => return,
                Tok::Newline => {
                    self.pos += 1;
                    if matches!(self.peek(), Tok::Name(n) if ITEMS.contains(&n.as_str())) && self.span().col == 1 {
                        return;
                    }
                }
                _ => self.pos += 1,
            }
        }
    }

    /// Skips the rest of a statement, with any block it opens.
    fn recover_statement(&mut self, e: Diagnostic) {
        self.errors.push(e);
        self.no_struct = false;
        let mut depth = 0;
        loop {
            match self.peek() {
                Tok::End => return,
                Tok::Newline if depth == 0 => {
                    self.pos += 1;
                    return;
                }
                Tok::Op("{") => depth += 1,
                Tok::Op("}") if depth == 0 => return,
                Tok::Op("}") => depth -= 1,
                _ => {}
            }
            self.pos += 1;
        }
    }

    // --- top level ------------------------------------------------------------------------------

    fn use_file(&mut self) -> Result<(String, Span)> {
        self.next();
        let span = self.span();
        let Tok::Str(path) = self.peek() else { return self.expected("a file name in quotes") };
        let path = path.clone();
        self.next();
        self.end_of_statement()?;
        Ok((path, span))
    }

    fn item(&mut self) -> Result<Item> {
        let span = self.span();
        let word = match self.peek() {
            Tok::Name(n) => n.clone(),
            _ => String::new(),
        };
        let item = match word.as_str() {
            "cartridge" => {
                self.next();
                self.need("{")?;
                Item::Cartridge(self.fields("a field's name", Self::expr)?, span)
            }
            "struct" => {
                self.next();
                let name = self.name("the struct's name")?;
                self.need("{")?;
                Item::Struct(Struct { name, fields: self.fields("a field's name", Self::ty)? })
            }
            "const" => {
                self.next();
                let name = self.name("the constant's name")?;
                let (ty, at, place, bank) = self.declared()?;
                self.need("=")?;
                Item::Const(Const { name, ty, at, place, bank, value: self.expr()? })
            }
            "let" => Item::Let(self.let_decl()?),
            "fn" => {
                self.next();
                Item::Fn(self.function()?)
            }
            "interrupt" => {
                self.next();
                let name = self.name("the handler's name")?;
                if self.is("(") {
                    return err(self.span(), "a handler takes no parameters: interrupt name @ $address { ... }");
                }
                if !self.eat("@") {
                    return self.expected("'@' and the address of the handler's vector");
                }
                let at = self.header()?;
                Item::Interrupt(Interrupt { name, at, body: self.block()? })
            }
            _ => return self.expected("cartridge, use, struct, const, let, fn or interrupt"),
        };
        self.end_of_statement()?;
        Ok(item)
    }

    /// `name: value, ...` up to the closing brace.
    fn fields<T>(&mut self, what: &str, value: fn(&mut Self) -> Result<T>) -> Result<Vec<(Name, T)>> {
        let mut fields = Vec::new();
        loop {
            self.skip_newlines();
            if self.eat("}") {
                return Ok(fields);
            }
            let name = self.name(what)?;
            self.need(":")?;
            fields.push((name, value(self)?));
            self.skip_newlines();
            if !self.eat(",") && !self.is("}") {
                return self.expected("',' or '}'");
            }
        }
    }

    /// What may follow a declared name: `: type`, `@ address`, `in place`, with the number of a bank.
    #[allow(clippy::type_complexity)]
    fn declared(&mut self) -> Result<(Option<Type>, Option<Expr>, Option<Name>, Option<Expr>)> {
        let ty = if self.eat(":") { Some(self.ty()?) } else { None };
        let at = if self.eat("@") { Some(self.expr()?) } else { None };
        let place = self.place()?;
        let bank = if place.as_ref().is_some_and(|p| p.text == "bank") {
            if !self.eat("(") {
                return self.expected("the bank's number, as in 'in bank(2)'");
            }
            let bank = self.expr()?;
            self.need(")")?;
            Some(bank)
        } else {
            None
        };
        Ok((ty, at, place, bank))
    }

    fn place(&mut self) -> Result<Option<Name>> {
        if self.eat_word("in") {
            Ok(Some(self.name("a register, 'zp', 'far', 'bank' or 'chr'")?))
        } else {
            Ok(None)
        }
    }

    fn let_decl(&mut self) -> Result<Let> {
        self.next();
        let name = self.name("the variable's name")?;
        let (ty, at, place, _) = self.declared()?;
        let value = if self.eat("=") { Some(self.expr()?) } else { None };
        if ty.is_none() && value.is_none() {
            return err(name.span, format!("'{}' needs a type or a value", name.text));
        }
        Ok(Let { name, ty, at, place, value })
    }

    fn function(&mut self) -> Result<Fn> {
        let name = self.name("the function's name")?;
        self.need("(")?;
        let mut params = Vec::new();
        while !self.eat(")") {
            let name = self.name("a parameter's name")?;
            self.need(":")?;
            let ty = self.ty()?;
            params.push(Param { name, ty, pin: self.place()? });
            if !self.eat(",") && !self.is(")") {
                return self.expected("',' or ')'");
            }
        }
        let ret = if self.eat("->") {
            let ty = self.ty()?;
            Some((ty, self.place()?))
        } else {
            None
        };
        Ok(Fn { name, params, ret, body: self.block()? })
    }

    fn ty(&mut self) -> Result<Type> {
        self.nested(Self::ty_inside)
    }

    fn ty_inside(&mut self) -> Result<Type> {
        let start = self.span();
        let kind = if self.eat("*") {
            if self.is_far() {
                self.next();
                TypeKind::Far(Box::new(self.ty()?))
            } else {
                TypeKind::Ptr(Box::new(self.ty()?))
            }
        } else if self.eat("[") {
            let item = self.ty()?;
            if !self.eat(";") {
                return self.expected("';' and the array's length");
            }
            let len = if self.is("]") { None } else { Some(Box::new(self.expr()?)) };
            self.need("]")?;
            TypeKind::Array(Box::new(item), len)
        } else {
            TypeKind::Name(self.name("a type")?.text)
        };
        Ok(Type { kind, span: start.to(self.last_span()) })
    }

    /// True at the `far` of `*far T`, rather than at a struct of that name.
    fn is_far(&self) -> bool {
        self.is_word("far")
            && match self.peek_at(1) {
                Tok::Name(n) => !KEYWORDS.contains(&n.as_str()),
                next => matches!(next, Tok::Op("*" | "[")),
            }
    }

    // --- statements -----------------------------------------------------------------------------

    fn block(&mut self) -> Result<Block> {
        self.nested(Self::block_inside)
    }

    fn block_inside(&mut self) -> Result<Block> {
        self.need("{")?;
        let mut stmts = Vec::new();
        loop {
            self.skip_newlines();
            if self.is("}") {
                return Ok(Block { stmts, end: self.next().span });
            }
            if self.peek() == &Tok::End {
                return self.expected("'}'");
            }
            match self.stmt().and_then(|s| self.end_of_statement().map(|_| s)) {
                Ok(s) => stmts.push(s),
                Err(e) => self.recover_statement(e),
            }
        }
    }

    /// The condition or range before a body.
    fn header(&mut self) -> Result<Expr> {
        let before = std::mem::replace(&mut self.no_struct, true);
        let e = self.expr();
        self.no_struct = before;
        e
    }

    fn stmt(&mut self) -> Result<Stmt> {
        let start = self.span();
        let word = match self.peek() {
            Tok::Name(n) => n.clone(),
            _ => String::new(),
        };
        let kind = match word.as_str() {
            "let" => StmtKind::Let(self.let_decl()?),
            "if" => self.if_stmt()?,
            "while" => {
                self.next();
                let cond = self.header()?;
                StmtKind::While(cond, self.block()?)
            }
            "for" => {
                self.next();
                let name = self.name("the loop's variable")?;
                if !self.eat_word("in") {
                    return self.expected("'in'");
                }
                let from = self.header()?;
                if self.eat("..") {
                    let to = self.header()?;
                    StmtKind::ForRange(name, from, to, self.block()?)
                } else {
                    StmtKind::ForEach(name, from, self.block()?)
                }
            }
            "break" => {
                self.next();
                StmtKind::Break
            }
            "continue" => {
                self.next();
                StmtKind::Continue
            }
            "return" => {
                self.next();
                let none = matches!(self.peek(), Tok::Newline | Tok::End) || self.is("}");
                StmtKind::Return(if none { None } else { Some(self.expr()?) })
            }
            "const" | "struct" | "fn" | "interrupt" | "use" | "cartridge" => {
                return err(start, format!("'{word}' belongs at the top level, outside functions"));
            }
            _ => self.simple_stmt()?,
        };
        Ok(Stmt { kind, span: start.to(self.last_span()) })
    }

    fn if_stmt(&mut self) -> Result<StmtKind> {
        self.next();
        let cond = self.header()?;
        let yes = self.block()?;
        // `else` may start the line after the closing brace
        let mut ahead = 0;
        while self.peek_at(ahead) == &Tok::Newline {
            ahead += 1;
        }
        if !matches!(self.peek_at(ahead), Tok::Name(n) if n == "else") {
            return Ok(StmtKind::If(cond, yes, None));
        }
        self.pos += ahead + 1;
        let no = if self.is_word("if") {
            let span = self.span();
            let kind = self.if_stmt()?;
            let end = self.last_span();
            Block { stmts: vec![Stmt { kind, span: span.to(end) }], end }
        } else {
            self.block()?
        };
        Ok(StmtKind::If(cond, yes, Some(no)))
    }

    fn simple_stmt(&mut self) -> Result<StmtKind> {
        if let Tok::Asm(a) = self.peek() {
            let a = a.clone();
            self.next();
            return Ok(StmtKind::Asm(a));
        }
        if self.is("{") {
            return Ok(StmtKind::Block(self.block()?));
        }
        let target = self.expr()?;
        let Tok::Op(op) = *self.peek() else { return self.expr_stmt(target) };
        let assign = match op {
            "=" => None,
            "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=" => {
                precedence(&op[..op.len() - 1]).map(|p| p.1)
            }
            _ => return self.expr_stmt(target),
        };
        self.next();
        Ok(StmtKind::Assign(target, assign, self.expr()?))
    }

    fn expr_stmt(&self, e: Expr) -> Result<StmtKind> {
        match e.kind {
            ExprKind::Call(..) => Ok(StmtKind::Expr(e)),
            _ if matches!(self.peek(), Tok::Newline | Tok::End | Tok::Op("}")) => {
                err(e.span, "this value is not used: a statement is an assignment, a call or a keyword's")
            }
            _ => self.expected("the end of the line"),
        }
    }

    // --- expressions ----------------------------------------------------------------------------

    fn expr(&mut self) -> Result<Expr> {
        self.binary(0)
    }

    fn binary(&mut self, min: u8) -> Result<Expr> {
        let mut left = self.cast()?;
        let mut compared = false;
        loop {
            let Tok::Op(op) = *self.peek() else { return Ok(left) };
            let Some((level, op)) = precedence(op).filter(|p| p.0 > min) else { return Ok(left) };
            if compared && op.compares() {
                return err(self.span(), "comparisons can't be chained: join them with '&&'");
            }
            compared = op.compares();
            self.next();
            let right = self.binary(level)?;
            let span = left.span.to(right.span);
            left = Expr { kind: ExprKind::Binary(op, Box::new(left), Box::new(right)), span };
        }
    }

    fn cast(&mut self) -> Result<Expr> {
        let mut e = self.unary()?;
        while self.eat_word("as") {
            let ty = self.ty()?;
            let span = e.span.to(ty.span);
            e = Expr { kind: ExprKind::Cast(Box::new(e), ty), span };
        }
        Ok(e)
    }

    fn unary(&mut self) -> Result<Expr> {
        self.nested(Self::unary_inside)
    }

    fn unary_inside(&mut self) -> Result<Expr> {
        let start = self.span();
        let Tok::Op(op) = *self.peek() else { return self.postfix() };
        let make: fn(Box<Expr>) -> ExprKind = match op {
            "-" => |e| ExprKind::Unary(UnOp::Neg, e),
            "~" => |e| ExprKind::Unary(UnOp::BitNot, e),
            "!" => |e| ExprKind::Unary(UnOp::Not, e),
            "*" => ExprKind::Deref,
            "&" => ExprKind::AddrOf,
            // `&&x`: the address of an address
            "&&" => return err(start, "'&&' joins two conditions, and an address has no address of its own"),
            _ => return self.postfix(),
        };
        self.next();
        let e = self.unary()?;
        let span = start.to(e.span);
        Ok(Expr { kind: make(Box::new(e)), span })
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.primary()?;
        loop {
            let start = e.span;
            let kind = if self.eat(".") {
                ExprKind::Field(Box::new(e), self.name("a field's name")?)
            } else if self.eat("->") {
                ExprKind::Arrow(Box::new(e), self.name("a field's name")?)
            } else if self.eat("[") {
                let index = self.bracketed(Self::expr)?;
                self.need("]")?;
                ExprKind::Index(Box::new(e), Box::new(index))
            } else {
                return Ok(e);
            };
            e = Expr { kind, span: start.to(self.last_span()) };
        }
    }

    /// Parses inside brackets, where `name {` is a struct value again.
    fn bracketed<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let before = std::mem::replace(&mut self.no_struct, false);
        let r = f(self);
        self.no_struct = before;
        r
    }

    /// Expressions separated by commas, up to `close`.
    fn list(&mut self, close: &str) -> Result<Vec<Expr>> {
        self.bracketed(|p| {
            let mut items = Vec::new();
            while !p.eat(close) {
                items.push(p.expr()?);
                if !p.eat(",") && !p.is(close) {
                    return p.expected(&format!("',' or '{close}'"));
                }
            }
            Ok(items)
        })
    }

    fn primary(&mut self) -> Result<Expr> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::Num(n) => {
                self.next();
                ExprKind::Num(n)
            }
            Tok::Str(s) => {
                self.next();
                ExprKind::Str(s)
            }
            Tok::Asm(a) => {
                self.next();
                ExprKind::Asm(a)
            }
            Tok::Op("(") => {
                self.next();
                let e = self.bracketed(Self::expr)?;
                self.need(")")?;
                return Ok(Expr { kind: e.kind, span: start.to(self.last_span()) });
            }
            Tok::Op("[") => {
                self.next();
                ExprKind::Array(self.list("]")?)
            }
            Tok::Name(n) => match n.as_str() {
                "true" | "false" => {
                    self.next();
                    ExprKind::Bool(n == "true")
                }
                "sizeof" => {
                    self.next();
                    self.need("(")?;
                    let ty = self.ty()?;
                    self.need(")")?;
                    ExprKind::SizeOf(ty)
                }
                "offsetof" => {
                    self.next();
                    self.need("(")?;
                    let ty = self.ty()?;
                    self.need(",")?;
                    let field = self.name("a field's name")?;
                    self.need(")")?;
                    ExprKind::OffsetOf(ty, field)
                }
                _ => {
                    let name = self.name("a value")?;
                    if self.eat("(") {
                        ExprKind::Call(name, self.list(")")?)
                    } else if self.is("{") && !self.no_struct {
                        self.next();
                        ExprKind::Struct(name, self.bracketed(|p| p.fields("a field's name", Self::expr))?)
                    } else {
                        ExprKind::Name(name.text)
                    }
                }
            },
            _ => return self.expected("a value"),
        };
        Ok(Expr { kind, span: start.to(self.last_span()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use necroassembler::source::{MemoryFs, NoFs};

    /// An expression with every bracket written out.
    fn dump(e: &Expr) -> String {
        let list = |l: &[Expr]| l.iter().map(dump).collect::<Vec<_>>().join(", ");
        match &e.kind {
            ExprKind::Num(n) => n.to_string(),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Str(s) => format!("{s:?}"),
            ExprKind::Name(n) => n.clone(),
            ExprKind::Unary(op, e) => format!("({}{})", op.text(), dump(e)),
            ExprKind::Binary(op, a, b) => format!("({} {} {})", dump(a), op.text(), dump(b)),
            ExprKind::Deref(e) => format!("(*{})", dump(e)),
            ExprKind::AddrOf(e) => format!("(&{})", dump(e)),
            ExprKind::Cast(e, t) => format!("({} as {})", dump(e), ty(t)),
            ExprKind::Field(e, n) => format!("{}.{}", dump(e), n.text),
            ExprKind::Arrow(e, n) => format!("{}->{}", dump(e), n.text),
            ExprKind::Index(e, i) => format!("{}[{}]", dump(e), dump(i)),
            ExprKind::Call(n, a) => format!("{}({})", n.text, list(a)),
            ExprKind::Struct(n, f) => {
                let f: Vec<String> = f.iter().map(|(n, e)| format!("{}: {}", n.text, dump(e))).collect();
                format!("{} {{ {} }}", n.text, f.join(", "))
            }
            ExprKind::Array(a) => format!("[{}]", list(a)),
            ExprKind::Asm(a) => format!("asm {:?}", a.text.trim()),
            ExprKind::SizeOf(t) => format!("sizeof({})", ty(t)),
            ExprKind::OffsetOf(t, n) => format!("offsetof({}, {})", ty(t), n.text),
        }
    }

    fn ty(t: &Type) -> String {
        match &t.kind {
            TypeKind::Name(n) => n.clone(),
            TypeKind::Ptr(t) => format!("*{}", ty(t)),
            TypeKind::Far(t) => format!("*far {}", ty(t)),
            TypeKind::Array(t, n) => format!("[{}; {}]", ty(t), n.as_ref().map_or(String::new(), |n| dump(n))),
        }
    }

    fn block(b: &Block) -> String {
        format!("{{{}}}", b.stmts.iter().map(|s| stmt(&s.kind)).collect::<Vec<_>>().join("; "))
    }

    fn stmt(s: &StmtKind) -> String {
        match s {
            StmtKind::Let(l) => {
                let mut s = format!("let {}", l.name.text);
                l.ty.iter().for_each(|t| s += &format!(": {}", ty(t)));
                l.at.iter().for_each(|e| s += &format!(" @ {}", dump(e)));
                l.place.iter().for_each(|p| s += &format!(" in {}", p.text));
                l.value.iter().for_each(|e| s += &format!(" = {}", dump(e)));
                s
            }
            StmtKind::Assign(t, op, v) => format!("{} {}= {}", dump(t), op.map_or("", |o| o.text()), dump(v)),
            StmtKind::Expr(e) => dump(e),
            StmtKind::If(c, y, n) => {
                format!(
                    "if {} {}{}",
                    dump(c),
                    block(y),
                    n.as_ref().map_or(String::new(), |n| format!(" else {}", block(n)))
                )
            }
            StmtKind::While(c, b) => format!("while {} {}", dump(c), block(b)),
            StmtKind::ForRange(n, a, b, body) => format!("for {} in {}..{} {}", n.text, dump(a), dump(b), block(body)),
            StmtKind::ForEach(n, e, body) => format!("for {} in {} {}", n.text, dump(e), block(body)),
            StmtKind::Break => "break".into(),
            StmtKind::Continue => "continue".into(),
            StmtKind::Return(e) => e.as_ref().map_or("return".into(), |e| format!("return {}", dump(e))),
            StmtKind::Asm(a) => format!("asm {:?}", a.text.trim()),
            StmtKind::Block(b) => block(b),
        }
    }

    fn body(src: &str) -> String {
        let p = parse("t.ghoul", &format!("fn f() {{\n{src}\n}}"), ';', &NoFs);
        assert!(p.errors.is_empty(), "{src}: {:?}", p.errors);
        let Item::Fn(f) = &p.items[0] else { panic!() };
        f.body.stmts.iter().map(|s| stmt(&s.kind)).collect::<Vec<_>>().join("\n")
    }

    fn expr(src: &str) -> String {
        body(&format!("x = {src}")).strip_prefix("x = ").unwrap().to_string()
    }

    fn errors(src: &str) -> Vec<String> {
        parse("t.ghoul", src, ';', &NoFs).errors.iter().map(|e| e.to_string()).collect()
    }

    #[test]
    fn precedence_from_loosest_to_tightest() {
        assert_eq!(
            expr("a || b && c == d | e ^ f & g << h + i * -j as u8"),
            "(a || (b && (c == (d | (e ^ (f & (g << (h + (i * ((-j) as u8))))))))))"
        );
        assert_eq!(expr("flags & 1 == 0"), "((flags & 1) == 0)");
        assert_eq!(expr("a - b - c"), "((a - b) - c)");
        assert_eq!(expr("a << 1 >> 2"), "((a << 1) >> 2)");
        assert_eq!(expr("(a < b) == c"), "((a < b) == c)");
    }

    #[test]
    fn prefixes_and_places() {
        assert_eq!(expr("*p as u16"), "((*p) as u16)");
        assert_eq!(expr("&a.b[1]"), "(&a.b[1])");
        assert_eq!(expr("*p->next"), "(*p->next)");
        assert_eq!(expr("-!~x"), "(-(!(~x)))");
        assert_eq!(expr("a[i * 2 + 1].x"), "a[((i * 2) + 1)].x");
        assert_eq!(expr("f(1, [2, 3,], g())"), "f(1, [2, 3], g())");
        assert_eq!(expr("Ball { x: 1, y: Q { a: 2 }, }"), "Ball { x: 1, y: Q { a: 2 } }");
        assert_eq!(expr("sizeof([*u8; 4]) + offsetof(Ball, y)"), "(sizeof([*u8; 4]) + offsetof(Ball, y))");
        assert_eq!(expr("$FFFA as *addr"), "(65530 as *addr)");
    }

    #[test]
    fn statements() {
        assert_eq!(
            body("let a: u8 in x = 1\nlet b: *u8 in zp\nlet c = d"),
            "let a: u8 in x = 1\nlet b: *u8 in zp\nlet c = d"
        );
        assert_eq!(body("*VDP = 1\na[1] <<= 2\nb->c -= d\nf(x)"), "(*VDP) = 1\na[1] <<= 2\nb->c -= d\nf(x)");
        assert_eq!(
            body("if a { b = 1 }\n\nelse if c { }\nelse { return }"),
            "if a {b = 1} else {if c {} else {return}}"
        );
        assert_eq!(
            body("while a == b {}\nfor i in 0..n + 1 { break }\nfor e in list { continue }"),
            "while (a == b) {}\nfor i in 0..(n + 1) {break}\nfor e in list {continue}"
        );
        assert_eq!(body("if (P { x: 1 }).x == 1 { return 2 }"), "if (P { x: 1 }.x == 1) {return 2}");
        assert_eq!(body("asm {\n  LDA #1\n}\n{ a = 1 }"), "asm \"LDA #1\"\n{a = 1}");
        assert_eq!(body("a = b +\n    c\nf(\n  1,\n  2\n)"), "a = (b + c)\nf(1, 2)");
    }

    #[test]
    fn items() {
        let src = "cartridge {\n  title: \"X\",\n  prg_roms: 1\n}\nstruct P { x: i16, y: i16 }\n\
                   const T: [u8; 64] @ $2000 = asm { .incbin \"t\" }\nconst F: [u8; 16] in chr = [0]\nlet o: [u8; 256] @ $0200\n\
                   fn put(t: u8 in a, col: u8 in x) -> u8 in a { return t }\ninterrupt nmi @ $FFFA { f() }";
        let p = parse("t.ghoul", src, ';', &NoFs);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert_eq!(p.items.len(), 7);
        let Item::Fn(f) = &p.items[5] else { panic!() };
        assert_eq!(f.params[1].pin.as_ref().unwrap().text, "x");
        assert_eq!(f.ret.as_ref().unwrap().1.as_ref().unwrap().text, "a");
        let Item::Interrupt(i) = &p.items[6] else { panic!() };
        assert_eq!((i.name.text.as_str(), dump(&i.at)), ("nmi", "65530".into()));
    }

    #[test]
    fn files_are_used_once() {
        let mut fs = MemoryFs::new();
        fs.insert("a.ghoul", "use \"b.ghoul\"\nlet a: u8");
        fs.insert("b.ghoul", "use \"a.ghoul\"\nlet b: u8 =");
        let p = parse("main.ghoul", "use \"a.ghoul\"\nuse \"b.ghoul\"\nuse \"c.ghoul\"\nlet m: u8", ';', &fs);
        assert_eq!(p.files, ["main.ghoul", "a.ghoul", "b.ghoul"]);
        let e: Vec<String> = p.errors.iter().map(|e| e.render(&p.files)).collect();
        assert_eq!(
            e,
            [
                "b.ghoul:2:12: error: expected a value, found the end of the line",
                "main.ghoul:3:5: error: cannot open file 'c.ghoul'"
            ]
        );
        assert_eq!(p.items.len(), 2);
    }

    #[test]
    fn several_errors_in_one_run() {
        let src = "fn f() {\n  x = = 1\n  y = 2\n  if a b { z = 1 }\n  a < b < c\n  a + b\n}\nlet\nconst c = 1\nint x\nfn g() { let q }";
        assert_eq!(
            errors(src),
            [
                "2:7: expected a value, found '='",
                "4:8: expected '{', found 'b'",
                "5:9: comparisons can't be chained: join them with '&&'",
                "6:3: this value is not used: a statement is an assignment, a call or a keyword's",
                "8:4: expected the variable's name, found the end of the line",
                "10:1: expected cartridge, use, struct, const, let, fn or interrupt, found 'int'",
                "11:14: 'q' needs a type or a value",
            ]
        );
    }

    #[test]
    fn errors_that_explain() {
        assert_eq!(
            errors("interrupt v() @ $78 {}"),
            ["1:12: a handler takes no parameters: interrupt name @ $address { ... }"]
        );
        assert_eq!(errors("interrupt v {}"), ["1:13: expected '@' and the address of the handler's vector, found '{'"]);
        assert_eq!(
            errors("fn if() {}"),
            ["1:4: expected the function's name, found 'if', which is a word of the language"]
        );
        assert_eq!(errors("fn f() { const a = 1 }"), ["1:10: 'const' belongs at the top level, outside functions"]);
        assert_eq!(errors("fn f() { a = 1; b = 2 }"), ["1:15: expected the end of the line, found ';'"]);
        let deep = format!("fn f() {{ a = {}1{} }}", "(".repeat(5000), ")".repeat(5000));
        assert_eq!(errors(&deep), ["1:77: this is nested too deeply"]);
        assert_eq!(
            errors("fn f() { a = &&b }"),
            ["1:14: '&&' joins two conditions, and an address has no address of its own"]
        );
    }
}
