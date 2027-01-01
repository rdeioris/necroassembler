//! Turns Ghoul source into tokens.
//!
//! Newlines end statements, so they are tokens too, except where the statement plainly goes on: inside
//! `(` or `[`, and after an operator, a comma or an opening brace. An `asm { ... }` block is one token
//! that holds its text untouched.

use necroassembler::diag::{err, Result, Span};
use necroassembler::Diagnostic;

/// The text between the braces of an `asm` block. Its first line is padded with spaces, so a column in
/// the text is the column in the source, and its line `n` (from 0) is the source's line `line + n`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsmText {
    pub text: String,
    pub file: u32,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tok {
    /// A name or a keyword.
    Name(String),
    /// `123`, `0x7F`, `$7F`, `0b1010` or `'A'`.
    Num(i64),
    Str(String),
    Op(&'static str),
    Asm(AsmText),
    Newline,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

pub const KEYWORDS: &[&str] = &[
    "as",
    "asm",
    "break",
    "cartridge",
    "const",
    "continue",
    "else",
    "false",
    "fn",
    "for",
    "if",
    "in",
    "interrupt",
    "let",
    "offsetof",
    "return",
    "sizeof",
    "struct",
    "true",
    "use",
    "while",
];

/// Longest first, so that `<<=` is not read as `<<` and `=`.
const OPS: &[&str] = &[
    "<<=", ">>=", "->", "..", "&&", "||", "==", "!=", "<=", ">=", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "&=", "|=",
    "^=", "+", "-", "*", "/", "%", "&", "|", "^", "~", "!", "<", ">", "=", "(", ")", "[", "]", "{", "}", ",", ":", ".",
    "@", ";",
];

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    file: u32,
    line: u32,
    line_start: usize,
    /// What starts a comment in `asm` blocks.
    comment: u8,
    /// The brackets that are open, innermost last.
    open: Vec<u8>,
    out: Vec<Token>,
}

/// The tokens of a file. `comment` starts a comment in its `asm` blocks.
pub fn tokenize(src: &str, file: u32, comment: char) -> Result<Vec<Token>> {
    let (src, comment) = (src.as_bytes(), comment as u8);
    let mut lx = Lexer { src, pos: 0, file, line: 1, line_start: 0, comment, open: Vec::new(), out: Vec::new() };
    lx.run()?;
    Ok(lx.out)
}

fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

impl Lexer<'_> {
    fn peek(&self, off: usize) -> u8 {
        self.src.get(self.pos + off).copied().unwrap_or(0)
    }

    fn span(&self, start: usize) -> Span {
        Span {
            file: self.file,
            line: self.line,
            col: (start - self.line_start + 1) as u32,
            len: (self.pos - start).max(1) as u32,
        }
    }

    fn push(&mut self, tok: Tok, start: usize) {
        let span = self.span(start);
        self.out.push(Token { tok, span });
    }

    fn text(&self, start: usize) -> String {
        String::from_utf8_lossy(&self.src[start..self.pos]).into_owned()
    }

    fn new_line(&mut self) {
        self.pos += 1;
        self.line += 1;
        self.line_start = self.pos;
    }

    /// True if the statement goes on after a line break here.
    fn goes_on(&self) -> bool {
        if matches!(self.open.last(), Some(b'(' | b'[')) {
            return true;
        }
        match self.out.last().map(|t| &t.tok) {
            None | Some(Tok::Newline) => true,
            Some(Tok::Op(op)) => !matches!(*op, ")" | "]" | "}" | ";"),
            _ => false,
        }
    }

    fn run(&mut self) -> Result<()> {
        while self.pos < self.src.len() {
            let start = self.pos;
            match self.peek(0) {
                b'\n' => {
                    if !self.goes_on() {
                        self.pos += 1;
                        self.push(Tok::Newline, start);
                        self.pos -= 1;
                    }
                    self.new_line();
                }
                b' ' | b'\t' | b'\r' => self.pos += 1,
                b'/' if self.peek(1) == b'/' => self.skip_line(),
                b'/' if self.peek(1) == b'*' => self.skip_block()?,
                b'0'..=b'9' => {
                    let n = self.number(start)?;
                    self.push(Tok::Num(n), start);
                }
                b'$' => {
                    self.pos += 1;
                    let n = self.digits(16, start)?;
                    self.push(Tok::Num(n), start);
                }
                b'\'' => {
                    let s = self.quoted(b'\'')?;
                    match s.as_slice() {
                        [c] => self.push(Tok::Num(*c as i64), start),
                        _ => {
                            return err(self.span(start), "a character needs exactly one character between its quotes")
                        }
                    }
                }
                b'"' => {
                    let s = self.quoted(b'"')?;
                    self.push(Tok::Str(String::from_utf8_lossy(&s).into_owned()), start);
                }
                c if is_name_start(c) => {
                    while is_name_char(self.peek(0)) {
                        self.pos += 1;
                    }
                    let name = self.text(start);
                    if name == "asm" {
                        self.asm(start)?;
                    } else {
                        self.push(Tok::Name(name), start);
                    }
                }
                c => {
                    let rest = &self.src[self.pos..];
                    let Some(op) = OPS.iter().find(|op| rest.starts_with(op.as_bytes())) else {
                        let c = String::from_utf8_lossy(rest).chars().next().unwrap_or(c as char);
                        return err(self.span(start), format!("unexpected character '{c}'"));
                    };
                    self.pos += op.len();
                    match *op {
                        "(" | "[" | "{" => self.open.push(c),
                        ")" | "]" | "}" => {
                            self.open.pop();
                        }
                        _ => {}
                    }
                    self.push(Tok::Op(op), start);
                }
            }
        }
        let start = self.pos;
        if self.out.last().is_some_and(|t| t.tok != Tok::Newline) {
            self.push(Tok::Newline, start);
        }
        self.push(Tok::End, start);
        Ok(())
    }

    fn skip_line(&mut self) {
        while self.pos < self.src.len() && self.peek(0) != b'\n' {
            self.pos += 1;
        }
    }

    /// `/* ... */`. The line breaks in it end no statement.
    fn skip_block(&mut self) -> Result<()> {
        let mut open = self.span(self.pos);
        open.len = 2;
        self.pos += 2;
        while self.pos < self.src.len() {
            match (self.peek(0), self.peek(1)) {
                (b'*', b'/') => {
                    self.pos += 2;
                    return Ok(());
                }
                (b'\n', _) => self.new_line(),
                _ => self.pos += 1,
            }
        }
        err(open, "this comment is not closed")
    }

    fn number(&mut self, start: usize) -> Result<i64> {
        match (self.peek(0), self.peek(1)) {
            (b'0', b'x') => {
                self.pos += 2;
                self.digits(16, start)
            }
            (b'0', b'b') => {
                self.pos += 2;
                self.digits(2, start)
            }
            _ => self.digits(10, start),
        }
    }

    fn digits(&mut self, radix: u32, start: usize) -> Result<i64> {
        let from = self.pos;
        while is_name_char(self.peek(0)) {
            self.pos += 1;
        }
        let digits: String = self.text(from).chars().filter(|c| *c != '_').collect();
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return err(self.span(start), format!("'{}' is not a number", self.text(start)));
        }
        match u32::from_str_radix(&digits, radix) {
            Ok(n) => Ok(n as i64),
            Err(_) => err(self.span(start), format!("'{}' does not fit in 32 bits", self.text(start))),
        }
    }

    fn quoted(&mut self, quote: u8) -> Result<Vec<u8>> {
        let start = self.pos;
        self.pos += 1;
        let mut out = Vec::new();
        loop {
            let c = self.peek(0);
            if self.pos >= self.src.len() || c == b'\n' {
                return err(self.span(start), "this quote is not closed");
            }
            self.pos += 1;
            match c {
                c if c == quote => return Ok(out),
                b'\\' => {
                    let e = self.peek(0);
                    self.pos += 1;
                    out.push(match e {
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'0' => 0,
                        b'\\' | b'"' | b'\'' => e,
                        _ => return err(self.span(self.pos - 2), "the escapes are \\n \\r \\t \\0 \\\\ \\\" and \\'"),
                    });
                }
                c => out.push(c),
            }
        }
    }

    /// True if nothing comes before this on its line, or in the block that starts at `from`: the
    /// assembler takes a `;` there for a comment even where it separates instructions.
    fn starts_line(&self, from: usize) -> bool {
        self.src[self.line_start.max(from)..self.pos].iter().all(u8::is_ascii_whitespace)
    }

    /// `asm { ... }`, from after the keyword.
    fn asm(&mut self, start: usize) -> Result<()> {
        let mut span = self.span(start);
        while matches!(self.peek(0), b' ' | b'\t' | b'\r' | b'\n') {
            if self.peek(0) == b'\n' {
                self.new_line();
            } else {
                self.pos += 1;
            }
        }
        if self.peek(0) != b'{' {
            return err(span, "'asm' needs a block: asm { ... }");
        }
        self.pos += 1;
        let (line, from) = (self.line, self.pos);
        let pad = self.pos - self.line_start;
        let mut depth = 1;
        while self.pos < self.src.len() {
            match self.peek(0) {
                b'\n' => {
                    self.new_line();
                    continue;
                }
                c if c == self.comment || c == b';' && self.starts_line(from) => {
                    self.skip_line();
                    continue;
                }
                b'/' if self.peek(1) == b'/' => {
                    self.skip_line();
                    continue;
                }
                b'/' if self.peek(1) == b'*' => {
                    self.skip_block()?;
                    continue;
                }
                // a string ends on its line, so that the apostrophe of a comment does no harm
                q @ (b'"' | b'\'') => {
                    let mut end = 1;
                    while !matches!(self.peek(end), b'\n' | 0) && self.peek(end) != q {
                        end += if self.peek(end) == b'\\' && self.peek(end + 1) != b'\n' { 2 } else { 1 };
                    }
                    if self.peek(end) == q {
                        self.pos += end;
                    }
                }
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        let text = format!("{}{}", " ".repeat(pad), self.text(from));
                        self.pos += 1;
                        if span.line == self.line {
                            span = self.span(start);
                        }
                        self.out.push(Token { tok: Tok::Asm(AsmText { text, file: self.file, line }), span });
                        return Ok(());
                    }
                }
                _ => {}
            }
            self.pos += 1;
        }
        Err(Diagnostic::error(span, "this asm block is not closed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(src: &str) -> Vec<Tok> {
        tokenize(src, 0, ';').unwrap().into_iter().map(|t| t.tok).collect()
    }

    fn error(src: &str) -> String {
        tokenize(src, 0, ';').unwrap_err().to_string()
    }

    fn name(s: &str) -> Tok {
        Tok::Name(s.into())
    }

    #[test]
    fn numbers_addresses_and_text() {
        use Tok::*;
        assert_eq!(
            toks("12 0x7F 0b1010 1_000 $C000_04 'A' '\\n' \"a\\\"b\" 0xFFFFFFFF"),
            [
                Num(12),
                Num(127),
                Num(10),
                Num(1000),
                Num(0xC00004),
                Num(65),
                Num(10),
                Str("a\"b".into()),
                Num(0xFFFF_FFFF),
                Newline,
                End
            ]
        );
    }

    #[test]
    fn operators() {
        use Tok::*;
        assert_eq!(
            toks("a->b 0..8 x<<=2 y>>1 @ !z"),
            [
                name("a"),
                Op("->"),
                name("b"),
                Num(0),
                Op(".."),
                Num(8),
                name("x"),
                Op("<<="),
                Num(2),
                name("y"),
                Op(">>"),
                Num(1),
                Op("@"),
                Op("!"),
                name("z"),
                Newline,
                End
            ]
        );
    }

    #[test]
    fn a_line_break_ends_a_statement_unless_it_goes_on() {
        let lines = |s: &str| toks(s).iter().filter(|t| **t == Tok::Newline).count();
        assert_eq!(lines("a\n\n\nb"), 2);
        assert_eq!(lines("a +\nb"), 1);
        assert_eq!(lines("f(a\n,b\n)"), 1);
        assert_eq!(lines("[1,\n2\n]\nb"), 2);
        assert_eq!(lines("{\na\n}\n"), 2);
        // a block inside brackets has its own statements
        assert_eq!(lines("a // +\nb /* \n */ c"), 2);
    }

    #[test]
    fn asm_is_kept_as_text() {
        let src = "x\n  asm { LDA #'}' ; }\n    STA \"}\"\n  { don't }\n} y";
        let t = tokenize(src, 3, ';').unwrap();
        let Tok::Asm(a) = &t[2].tok else { panic!("{t:?}") };
        assert_eq!(a.text, "        LDA #'}' ; }\n    STA \"}\"\n  { don't }\n");
        assert_eq!((a.file, a.line), (3, 2));
        assert_eq!((t[3].tok.clone(), t[3].span.line), (name("y"), 5));
    }

    /// On MIPS a `#` starts a comment, and a `;` only does as the first thing on a line.
    #[test]
    fn asm_of_mips() {
        let block = |src: &str| match &tokenize(src, 0, '#').unwrap()[0].tok {
            Tok::Asm(a) => a.text.trim().to_string(),
            t => panic!("{t:?}"),
        };
        assert_eq!(block("asm { nop # don't }\n }"), "nop # don't }");
        assert_eq!(block("asm { nop; nop }"), "nop; nop");
        assert_eq!(block("asm {\n ; }\n nop }"), "; }\n nop");
    }

    #[test]
    fn errors() {
        assert_eq!(error("a\n 12z"), "2:2: '12z' is not a number");
        assert_eq!(error("0x1_0000_0000"), "1:1: '0x1_0000_0000' does not fit in 32 bits");
        assert_eq!(error("$"), "1:1: '$' is not a number");
        assert_eq!(error("a ` b"), "1:3: unexpected character '`'");
        assert_eq!(error("'ab'"), "1:1: a character needs exactly one character between its quotes");
        assert_eq!(error("\"ab"), "1:1: this quote is not closed");
        assert_eq!(error("a /* b"), "1:3: this comment is not closed");
        assert_eq!(error("asm LDA"), "1:1: 'asm' needs a block: asm { ... }");
        assert_eq!(error("asm { LDA ; }\n"), "1:1: this asm block is not closed");
    }
}
