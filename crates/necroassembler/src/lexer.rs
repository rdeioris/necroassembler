//! Turns source text into tokens. Number syntax is configurable per CPU via [`Dialect`].

use crate::diag::{err, Result, Span};

/// Per-CPU lexical conventions.
#[derive(Clone, Debug)]
pub struct Dialect {
    /// `$FF` is a hex number (6502, Z80, 68000). A bare `$` is always the current address.
    pub dollar_hex: bool,
    /// `$t0` is an identifier (MIPS register names).
    pub dollar_ident: bool,
    /// `%1010` is a binary number when it appears where a value is expected.
    pub percent_bin: bool,
    /// `@17` is an octal number.
    pub at_octal: bool,
    /// Intel-style suffixes: `0FFh`, `1010b`, `17o`/`17q`, `10d`.
    pub suffixes: bool,
    /// An identifier may end with `'` (`AF'` on the Z80).
    pub ident_quote_suffix: bool,
    /// Motorola source conventions (68000): `*` comment lines, `'strings'`, `\1` macro
    /// parameters, labels in column 1 without a colon, directives without a dot and comments
    /// after the operands without `;`.
    pub motorola: bool,
    /// `@` starts a comment (GNU as for ARM).
    pub at_comment: bool,
    /// `#` starts a comment (GNU as for MIPS).
    pub hash_comment: bool,
    /// `!` starts a comment, and so does `#` as the first thing on a line (GNU as for SuperH,
    /// where `#` elsewhere marks an immediate).
    pub bang_comment: bool,
    /// `.end name` closes a function instead of ending the source (GNU as for MIPS).
    pub end_names_function: bool,
    /// `;` separates statements (GNU as), except as the first thing on a line, where it still
    /// starts a comment.
    pub semicolon_separator: bool,
    /// GNU numeric labels: `1:` can be defined many times and `1b` / `1f` refer to the nearest
    /// one before / after.
    pub numeric_labels: bool,
    /// NASM conventions: `$$` (the start of the section), `'strings'` of any length, and a
    /// label without a colon in front of data (`msg db 'hello'`).
    pub nasm: bool,
}

impl Default for Dialect {
    fn default() -> Self {
        Dialect {
            dollar_hex: true,
            dollar_ident: false,
            percent_bin: true,
            at_octal: false,
            suffixes: false,
            ident_quote_suffix: false,
            motorola: false,
            at_comment: false,
            hash_comment: false,
            bang_comment: false,
            end_names_function: false,
            semicolon_separator: false,
            numeric_labels: false,
            nasm: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tok {
    Ident(String),
    Num(i64),
    Str(Vec<u8>),
    /// Operators and punctuation, including the bare `$` (current address).
    Punct(&'static str),
    Newline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
    /// Whether whitespace separates this token from the previous one on the same line.
    pub space_before: bool,
}

impl Token {
    pub fn is_punct(&self, p: &str) -> bool {
        matches!(&self.tok, Tok::Punct(q) if *q == p)
    }

    pub fn ident(&self) -> Option<&str> {
        match &self.tok {
            Tok::Ident(s) => Some(s),
            _ => None,
        }
    }

    pub fn is_ident_ci(&self, name: &str) -> bool {
        self.ident().is_some_and(|s| s.eq_ignore_ascii_case(name))
    }

    /// True for tokens that can end a value (used to tell binary `%` from modulo, etc).
    pub fn ends_value(&self) -> bool {
        match &self.tok {
            Tok::Ident(_) | Tok::Num(_) | Tok::Str(_) => true,
            Tok::Punct(p) => matches!(*p, ")" | "]" | "$"),
            Tok::Newline => false,
        }
    }
}

const PUNCT2: &[&str] = &["<<", ">>", "<=", ">=", "==", "!=", "&&", "||"];
const PUNCT1: &[&str] = &[
    "+", "-", "*", "/", "%", "&", "|", "^", "~", "!", "<", ">", "(", ")", "[", "]", "{", "}", ",", ":", "=", "#",
    "$", "@", "?", "\\",
];

pub fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '.'
}

pub fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.'
}

pub struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: u32,
    line_start: usize,
    file: u32,
    dialect: &'a Dialect,
    out: Vec<Token>,
    space: bool,
}

/// Tokenizes a whole file. Every line, including the last one, ends with a `Newline` token.
pub fn tokenize(src: &str, file: u32, dialect: &Dialect) -> Result<Vec<Token>> {
    let mut lx = Lexer {
        src: src.as_bytes(),
        pos: 0,
        line: 1,
        line_start: 0,
        file,
        dialect,
        out: Vec::new(),
        space: false,
    };
    lx.run()?;
    Ok(lx.out)
}

impl<'a> Lexer<'a> {
    fn peek(&self, off: usize) -> char {
        self.src.get(self.pos + off).map(|&b| b as char).unwrap_or('\0')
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
        self.out.push(Token { tok, span, space_before: self.space });
        self.space = false;
    }

    fn at_line_start(&self) -> bool {
        self.out.last().is_none_or(|t| t.tok == Tok::Newline)
    }

    /// `\1`..`\9` (and `\0`, the size) are macro parameters in Motorola syntax.
    fn macro_param_here(&self) -> bool {
        self.dialect.motorola && self.peek(0) == '\\' && self.peek(1).is_ascii_digit()
    }

    /// Digits followed by `b` or `f` and nothing more of an identifier.
    fn numeric_label_ref(&self) -> bool {
        let mut i = 0;
        while self.peek(i).is_ascii_digit() {
            i += 1;
        }
        matches!(self.peek(i), 'b' | 'f') && !is_ident_char(self.peek(i + 1))
    }

    fn prev_ends_value(&self) -> bool {
        self.out.last().is_some_and(|t| t.ends_value() && t.span.line == self.line)
    }

    /// Motorola format: after the operand field, whatever follows whitespace is a comment
    /// (`move.l d0,d1  don't touch`). The operand field ends when a value, a `*`, or an
    /// operator glued to what follows it (`-1..1`, `(copy)`) comes after a complete value
    /// with only whitespace between them; statements without operands end at once.
    /// `1 + 2`, with spaces on both sides of the operator, stays an expression.
    fn motorola_comment_here(&self, c: char) -> bool {
        if !self.dialect.motorola || !self.space {
            return false;
        }
        let starts_value = c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '\'' | '"' | '$' | '@' | '\\' | '%' | '?' | '!');
        let next = self.peek(1);
        let glued_punct = !matches!(c, ',' | ';' | ' ' | '\t' | '\r' | '\n') && !matches!(next, ' ' | '\t' | '\r' | '\n' | '\0');
        if !(starts_value || c == '*' || glued_punct) {
            return false;
        }
        let line_start = self.out.iter().rposition(|t| t.tok == Tok::Newline).map_or(0, |i| i + 1);
        let line = &self.out[line_start..];
        // labels: an identifier in column 1, `name:` anywhere
        let mut i = 0;
        if line.first().is_some_and(|t| t.span.col == 1 && t.ident().is_some()) {
            i = 1;
        }
        while i < line.len() && line[i].is_punct(":") {
            i += 1;
        }
        while i + 1 < line.len() && line[i].ident().is_some() && line[i + 1].is_punct(":") {
            i += 2;
        }
        let rest = &line[i..];
        // `name equ value`, `name rs.w 1`: the second word is the statement
        let head_len = match rest.get(1).and_then(|t| t.ident()) {
            Some(w) if matches!(w.to_ascii_lowercase().as_str(), "equ" | "set" | ".set" | ".equ" | "macro" | "rs.b" | "rs.w" | "rs.l" | "equr" | "reg") => 2,
            _ => 1,
        };
        if rest.len() < head_len {
            return false;
        }
        if rest.len() == head_len {
            let head = rest[head_len - 1].ident().unwrap_or("").trim_start_matches('.').to_ascii_uppercase();
            let base = head.split('.').next().unwrap_or("");
            return crate::motorola::NO_OPERANDS.contains(&base);
        }
        let last = &rest[rest.len() - 1];
        last.ends_value() || (last.is_punct("+") && rest.len() >= 2 && rest[rest.len() - 2].is_punct(")"))
    }

    fn run(&mut self) -> Result<()> {
        while self.pos < self.src.len() {
            let c = self.peek(0);
            let start = self.pos;
            if self.motorola_comment_here(c) {
                self.skip_comment();
                continue;
            }
            match c {
                ' ' | '\t' | '\x0c' => {
                    self.pos += 1;
                    self.space = true;
                }
                '\r' => {
                    self.pos += 1;
                }
                '\n' => {
                    self.pos += 1;
                    self.push(Tok::Newline, start);
                    self.line += 1;
                    self.line_start = self.pos;
                    self.space = false;
                }
                ';' if self.dialect.semicolon_separator && !self.at_line_start() => {
                    self.pos += 1;
                    self.push(Tok::Newline, start);
                    self.space = false;
                }
                ';' => self.skip_comment(),
                '@' if self.dialect.at_comment => self.skip_comment(),
                '#' if self.dialect.hash_comment => self.skip_comment(),
                '!' if self.dialect.bang_comment => self.skip_comment(),
                '#' if self.dialect.bang_comment && self.at_line_start() => self.skip_comment(),
                '*' if self.dialect.motorola && self.at_line_start() => self.skip_comment(),
                '/' if self.peek(1) == '/' => self.skip_comment(),
                '/' if self.peek(1) == '*' => self.skip_block_comment()?,
                '"' => {
                    let s = self.string('"')?;
                    self.push(Tok::Str(s), start);
                }
                '\'' => {
                    let glued = !self.space && self.out.last().is_some_and(|t| t.ident().is_some() && t.span.line == self.line);
                    if self.dialect.ident_quote_suffix && glued && !self.looks_like_char_literal() {
                        self.pos += 1;
                        let last = self.out.last_mut().unwrap();
                        if let Tok::Ident(s) = &mut last.tok {
                            s.push('\'');
                        }
                        last.span.len += 1;
                    } else if self.dialect.motorola || self.dialect.nasm {
                        // 'text' is a string; in expressions up to 4 characters make a number
                        let s = self.string('\'')?;
                        match s.len() {
                            1 => self.push(Tok::Num(s[0] as i64), start),
                            _ => self.push(Tok::Str(s), start),
                        }
                    } else {
                        let s = self.string('\'')?;
                        if s.len() != 1 {
                            return err(self.span(start), "a character literal must contain exactly one character");
                        }
                        self.push(Tok::Num(s[0] as i64), start);
                    }
                }
                '0'..='9' if self.dialect.numeric_labels && self.numeric_label_ref() => {
                    // `1b`, `1f`: a numeric label before or after
                    while self.peek(0).is_ascii_digit() {
                        self.pos += 1;
                    }
                    self.pos += 1;
                    let s = String::from_utf8_lossy(&self.src[start..self.pos]).into_owned();
                    self.push(Tok::Ident(s), start);
                }
                '0'..='9' => {
                    let n = self.number(start)?;
                    self.push(Tok::Num(n), start);
                }
                '$' if self.dialect.nasm && self.peek(1) == '$' => {
                    // `$$`: where the section starts
                    self.pos += 2;
                    self.push(Tok::Ident("$$".into()), start);
                }
                '$' if self.dialect.dollar_hex && self.peek(1).is_ascii_hexdigit() => {
                    self.pos += 1;
                    let n = self.radix_digits(16, start)?;
                    self.push(Tok::Num(n), start);
                }
                '$' if self.dialect.dollar_ident && is_ident_char(self.peek(1)) => {
                    self.pos += 1;
                    while is_ident_char(self.peek(0)) {
                        self.pos += 1;
                    }
                    let s = String::from_utf8_lossy(&self.src[start..self.pos]).into_owned();
                    self.push(Tok::Ident(s), start);
                }
                // `%101` is binary where a value is expected; after a value it is modulo
                // unless written as `x %101` (space before, none after), the old list syntax.
                '%' if self.dialect.percent_bin
                    && matches!(self.peek(1), '0' | '1')
                    && (!self.prev_ends_value() || self.space) =>
                {
                    self.pos += 1;
                    let n = self.radix_digits(2, start)?;
                    self.push(Tok::Num(n), start);
                }
                '@' if self.dialect.at_octal && ('0'..='7').contains(&self.peek(1)) && !self.prev_ends_value() => {
                    self.pos += 1;
                    let n = self.radix_digits(8, start)?;
                    self.push(Tok::Num(n), start);
                }
                '@' if is_ident_start(self.peek(1)) || self.peek(1) == '@' => {
                    // `@local` style labels
                    self.pos += 1;
                    self.ident_rest();
                    let s = String::from_utf8_lossy(&self.src[start..self.pos]).into_owned();
                    self.push(Tok::Ident(s), start);
                }
                '\\' if self.peek(1) == '@' || self.macro_param_here() => {
                    // `\@` (unique id inside macros/repeats) glued into an identifier
                    self.ident_rest();
                    let s = String::from_utf8_lossy(&self.src[start..self.pos]).into_owned();
                    self.push(Tok::Ident(s), start);
                }
                c if is_ident_start(c) => {
                    self.pos += 1;
                    self.ident_rest();
                    let s = String::from_utf8_lossy(&self.src[start..self.pos]).into_owned();
                    self.push(Tok::Ident(s), start);
                }
                _ => {
                    let two: String = [c, self.peek(1)].iter().collect();
                    if let Some(p) = PUNCT2.iter().find(|p| **p == two) {
                        self.pos += 2;
                        self.push(Tok::Punct(p), start);
                    } else if let Some(p) = PUNCT1.iter().find(|p| p.starts_with(c)) {
                        self.pos += 1;
                        self.push(Tok::Punct(p), start);
                    } else {
                        self.pos += c.len_utf8().max(1);
                        return err(self.span(start), format!("unexpected character '{}'", c));
                    }
                }
            }
        }
        let start = self.pos;
        if self.out.last().map(|t| &t.tok) != Some(&Tok::Newline) {
            self.push(Tok::Newline, start);
        }
        Ok(())
    }

    /// Identifier characters, plus `\@` sequences used for unique labels in macros.
    fn ident_rest(&mut self) {
        loop {
            let c = self.peek(0);
            if is_ident_char(c) {
                self.pos += 1;
            } else if (c == '\\' && self.peek(1) == '@') || self.macro_param_here() {
                self.pos += 2;
            } else {
                break;
            }
        }
    }

    /// For `AF'`: a following `'x'` would be a char literal; anything else is the suffix.
    fn looks_like_char_literal(&self) -> bool {
        // 'x' or '\x'
        (self.peek(2) == '\'' && self.peek(1) != '\'') || (self.peek(1) == '\\' && self.peek(3) == '\'')
    }

    fn skip_comment(&mut self) {
        while self.pos < self.src.len() && self.peek(0) != '\n' {
            self.pos += 1;
        }
    }

    fn skip_block_comment(&mut self) -> Result<()> {
        let start = self.pos;
        self.pos += 2;
        while self.pos < self.src.len() {
            if self.peek(0) == '*' && self.peek(1) == '/' {
                self.pos += 2;
                return Ok(());
            }
            if self.peek(0) == '\n' {
                self.line += 1;
                self.line_start = self.pos + 1;
            }
            self.pos += 1;
        }
        err(Span { file: self.file, line: self.line, col: 1, len: 1 }.to(self.span(start)), "unterminated block comment")
    }

    fn string(&mut self, quote: char) -> Result<Vec<u8>> {
        let start = self.pos;
        self.pos += 1;
        let mut out = Vec::new();
        loop {
            let c = self.peek(0);
            if self.pos >= self.src.len() || c == '\n' {
                return err(self.span(start), "unterminated string");
            }
            self.pos += 1;
            if c == quote {
                // Motorola: a doubled quote stands for itself ('it''s')
                if self.dialect.motorola && self.peek(0) == quote {
                    self.pos += 1;
                    out.push(quote as u8);
                    continue;
                }
                return Ok(out);
            }
            if c != '\\' {
                out.push(self.src[self.pos - 1]);
                continue;
            }
            let e = self.peek(0);
            self.pos += 1;
            match e {
                'n' => out.push(b'\n'),
                'r' => out.push(b'\r'),
                't' => out.push(b'\t'),
                '0' => out.push(0),
                'e' => out.push(0x1b),
                '\\' | '"' | '\'' => out.push(e as u8),
                'x' => {
                    let h: String = [self.peek(0), self.peek(1)].iter().collect();
                    match u8::from_str_radix(&h, 16) {
                        Ok(v) => {
                            out.push(v);
                            self.pos += 2;
                        }
                        Err(_) => return err(self.span(start), "invalid \\x escape (needs two hex digits)"),
                    }
                }
                _ => return err(self.span(self.pos - 2), format!("unknown escape sequence '\\{}'", e)),
            }
        }
    }

    fn radix_digits(&mut self, radix: u32, start: usize) -> Result<i64> {
        let digits_start = self.pos;
        while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == '_' {
            self.pos += 1;
        }
        let text: String = String::from_utf8_lossy(&self.src[digits_start..self.pos]).replace('_', "");
        parse_radix(&text, radix).ok_or_else(|| crate::diag::Diagnostic::error(self.span(start), "invalid number"))
    }

    fn number(&mut self, start: usize) -> Result<i64> {
        while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == '_' {
            self.pos += 1;
        }
        let text: String = String::from_utf8_lossy(&self.src[start..self.pos]).replace('_', "");
        let lower = text.to_ascii_lowercase();
        let bad = || crate::diag::Diagnostic::error(self.span(start), format!("invalid number '{}'", text));
        let v = if let Some(rest) = lower.strip_prefix("0x") {
            parse_radix(rest, 16)
        } else if let Some(rest) = lower.strip_prefix("0b").filter(|r| !r.is_empty() && r.chars().all(|c| c == '0' || c == '1')) {
            parse_radix(rest, 2)
        } else if let Some(rest) = lower.strip_prefix("0o") {
            parse_radix(rest, 8)
        } else if lower.chars().all(|c| c.is_ascii_digit()) {
            parse_radix(&lower, 10)
        } else if self.dialect.suffixes {
            let (body, suffix) = lower.split_at(lower.len() - 1);
            match suffix {
                "h" => parse_radix(body, 16),
                "b" => parse_radix(body, 2),
                "o" | "q" => parse_radix(body, 8),
                "d" => parse_radix(body, 10),
                _ => None,
            }
        } else {
            None
        };
        v.ok_or_else(bad)
    }
}

fn parse_radix(s: &str, radix: u32) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    u64::from_str_radix(s, radix).ok().map(|v| v as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(src: &str, d: &Dialect) -> Vec<Tok> {
        tokenize(src, 0, d).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn numbers() {
        let d = Dialect { suffixes: true, ..Dialect::default() };
        assert_eq!(
            toks("$ff 0x10 %101 0FFh 1010b 17q 10 'A' 0b11", &d),
            vec![
                Tok::Num(255),
                Tok::Num(16),
                Tok::Num(5),
                Tok::Num(255),
                Tok::Num(10),
                Tok::Num(15),
                Tok::Num(10),
                Tok::Num(65),
                Tok::Num(3),
                Tok::Newline
            ]
        );
    }

    #[test]
    fn modulo_vs_binary() {
        let d = Dialect::default();
        assert_eq!(toks("7 % 10", &d), vec![Tok::Num(7), Tok::Punct("%"), Tok::Num(10), Tok::Newline]);
        assert_eq!(toks("7%10", &d), vec![Tok::Num(7), Tok::Punct("%"), Tok::Num(10), Tok::Newline]);
    }

    #[test]
    fn z80_af_quote() {
        let d = Dialect { ident_quote_suffix: true, ..Dialect::default() };
        assert_eq!(
            toks("EX AF,AF'\nNOP", &d),
            vec![
                Tok::Ident("EX".into()),
                Tok::Ident("AF".into()),
                Tok::Punct(","),
                Tok::Ident("AF'".into()),
                Tok::Newline,
                Tok::Ident("NOP".into()),
                Tok::Newline
            ]
        );
    }

    #[test]
    fn strings_and_comments() {
        let d = Dialect::default();
        assert_eq!(toks(r#".db "a\nb" ; c'omment"#, &d), vec![Tok::Ident(".db".into()), Tok::Str(b"a\nb".to_vec()), Tok::Newline]);
    }
}
