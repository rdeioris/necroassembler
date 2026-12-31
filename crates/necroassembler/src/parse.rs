//! Splits token streams into statements and expands `.include`, `.macro`, `.repeat`
//! and `.define` before assembly.

use std::collections::HashMap;

use crate::diag::{err, Diagnostic, Result, Span};
use crate::expr::{parse_expr, Symbols};
use crate::lexer::{tokenize, Dialect, Tok, Token};
use crate::source::FileProvider;

/// One comma-separated operand (or directive argument), as raw tokens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operand {
    pub tokens: Vec<Token>,
    pub span: Span,
}

impl Operand {
    pub(crate) fn new(tokens: Vec<Token>) -> Self {
        let span = match (tokens.first(), tokens.last()) {
            (Some(a), Some(b)) => a.span.to(b.span),
            _ => Span::default(),
        };
        Operand { tokens, span }
    }

    /// The identifier, if the operand is exactly one identifier.
    pub fn ident(&self) -> Option<&str> {
        match self.tokens.as_slice() {
            [t] => t.ident(),
            _ => None,
        }
    }

    /// True if the operand is exactly the identifier `name` (case-insensitive).
    pub fn is(&self, name: &str) -> bool {
        self.ident().is_some_and(|s| s.eq_ignore_ascii_case(name))
    }

    /// The string literal, if the operand is exactly one string.
    pub fn string(&self) -> Option<&[u8]> {
        match self.tokens.as_slice() {
            [Token { tok: Tok::Str(s), .. }] => Some(s),
            _ => None,
        }
    }

    pub fn starts_with(&self, punct: &str) -> bool {
        self.tokens.first().is_some_and(|t| t.is_punct(punct))
    }

    /// If the operand is `open ... close` with the closing bracket matching the opening one,
    /// returns the tokens inside.
    pub fn wrapped(&self, open: &str, close: &str) -> Option<&[Token]> {
        wrapped(&self.tokens, open, close)
    }

    pub fn expr(&self) -> Result<crate::expr::Expr> {
        parse_expr(&self.tokens, self.span)
    }
}

/// `open ... close` where the bracket opened by the first token closes at the last token.
pub fn wrapped<'a>(tokens: &'a [Token], open: &str, close: &str) -> Option<&'a [Token]> {
    if tokens.len() < 2 || !tokens[0].is_punct(open) || !tokens[tokens.len() - 1].is_punct(close) {
        return None;
    }
    let mut depth = 0i32;
    for (i, t) in tokens.iter().enumerate() {
        if let Tok::Punct(p) = t.tok {
            match p {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 && i != tokens.len() - 1 {
                        return None;
                    }
                }
                _ => {}
            }
        }
    }
    Some(&tokens[1..tokens.len() - 1])
}

/// Splits tokens at commas that are not inside brackets.
pub fn split_commas(tokens: &[Token]) -> Vec<&[Token]> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, t) in tokens.iter().enumerate() {
        if let Tok::Punct(p) = t.tok {
            match p {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                "," if depth == 0 => {
                    out.push(&tokens[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    if start < tokens.len() || !out.is_empty() {
        out.push(&tokens[start..]);
    }
    out
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Label(String),
    /// `name = expr`
    Assign(String, Operand),
    /// Directive name is lowercase without the leading dot.
    Directive(String, Vec<Operand>),
    /// Mnemonic is uppercase.
    Instruction(String, Vec<Operand>),
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
    pub expanded_from: Vec<Span>,
    /// The line of another source this statement was generated from (`.srcline`).
    pub origin: Option<Span>,
}

impl Stmt {
    pub fn error(&self, span: Span, msg: impl Into<String>) -> Diagnostic {
        let mut d = Diagnostic::error(span, msg);
        d.expanded_from = self.expanded_from.clone();
        d
    }
}

/// Splits directive arguments at commas and, for compatibility with the old syntax
/// (`.org $0000 $7fff`), between two values separated only by whitespace.
fn split_directive_args(tokens: &[Token]) -> Vec<Operand> {
    let mut out = Vec::new();
    for part in split_commas(tokens) {
        let mut cur: Vec<Token> = Vec::new();
        let mut depth = 0i32;
        for t in part {
            let starts_value = matches!(&t.tok, Tok::Ident(_) | Tok::Num(_) | Tok::Str(_))
                || t.is_punct("(")
                || t.is_punct("$")
                || t.is_punct("#");
            if depth == 0 && t.space_before && starts_value && cur.last().is_some_and(|p| p.ends_value()) {
                out.push(Operand::new(std::mem::take(&mut cur)));
            }
            if let Tok::Punct(p) = t.tok {
                match p {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth -= 1,
                    _ => {}
                }
            }
            cur.push(t.clone());
        }
        if !cur.is_empty() {
            out.push(Operand::new(cur));
        }
    }
    out
}

fn line_span(line: &[Token]) -> Span {
    match (line.first(), line.last()) {
        (Some(a), Some(b)) => a.span.to(b.span),
        _ => Span::default(),
    }
}

/// NASM data directives, which a label without a colon may come before.
const NASM_DATA: &[&str] = &["db", "dw", "dd", "dq", "resb", "resw", "resd", "resq", "times", "incbin"];

/// Parses one line (without its Newline) into statements: leading labels, then at most one
/// directive, assignment or instruction. With `nasm`, a name before a data directive is a
/// label even without a colon.
pub fn parse_line(line: &[Token], expanded_from: &[Span], nasm: bool, out: &mut Vec<Stmt>) -> Result<()> {
    let mut i = 0;
    let mk = |kind, span| Stmt { kind, span, expanded_from: expanded_from.to_vec(), origin: None };
    // labels: `name:`, and `1:` (numeric labels, given unique names later)
    while i + 1 < line.len() && line[i + 1].is_punct(":") {
        let name = match &line[i].tok {
            Tok::Ident(s) => s.clone(),
            Tok::Num(n) if *n >= 0 => n.to_string(),
            _ => break,
        };
        out.push(mk(StmtKind::Label(name), line[i].span));
        i += 2;
    }
    let is_data = |t: &Token| t.ident().is_some_and(|s| NASM_DATA.iter().any(|d| s.eq_ignore_ascii_case(d)));
    if nasm && i + 1 < line.len() && line[i].ident().is_some() && !is_data(&line[i]) && is_data(&line[i + 1]) {
        out.push(mk(StmtKind::Label(line[i].ident().unwrap().to_string()), line[i].span));
        i += 1;
    }
    let rest = &line[i..];
    if rest.is_empty() {
        return Ok(());
    }
    let span = line_span(rest);
    let Some(head) = rest[0].ident() else {
        return err(rest[0].span, "expected an instruction, directive or label");
    };
    // `name = expr`, `name equ expr`, `name .equ expr`, `name .set expr`
    if rest.len() >= 2 {
        let is_assign = rest[1].is_punct("=")
            || rest[1].ident().is_some_and(|s| {
                let s = s.to_ascii_lowercase();
                s == "equ" || s == ".equ" || s == ".set"
            });
        // `bra .set` and `jmp .equ`: an instruction whose operand is a local label named
        // like the directive, as nothing follows it
        let bare_name = rest.len() == 2 && rest[1].ident().is_some();
        if is_assign && !bare_name {
            if rest.len() < 3 {
                return err(rest[1].span, "expected a value after the assignment");
            }
            out.push(mk(StmtKind::Assign(head.to_string(), Operand::new(rest[2..].to_vec())), span));
            return Ok(());
        }
    }
    if let Some(name) = head.strip_prefix('.') {
        let args = split_directive_args(&rest[1..]);
        out.push(mk(StmtKind::Directive(name.to_ascii_lowercase(), args), span));
    } else {
        let ops = if rest.len() > 1 {
            let parts = split_commas(&rest[1..]);
            for p in &parts {
                if p.is_empty() {
                    return err(span, "empty operand");
                }
            }
            parts.into_iter().map(|p| Operand::new(p.to_vec())).collect()
        } else {
            Vec::new()
        };
        out.push(mk(StmtKind::Instruction(head.to_ascii_uppercase(), ops), span));
    }
    Ok(())
}

/// The name a numeric label gets for its n-th definition: it cannot be written in a source.
fn numeric_label_name(digits: &str, n: u32) -> String {
    format!("{}\u{1}{}", digits, n)
}

/// True for the names that numeric labels get, which are left out of symbol listings.
pub fn is_numeric_label_name(name: &str) -> bool {
    name.contains('\u{1}')
}

fn operands_mut(kind: &mut StmtKind) -> Vec<&mut Operand> {
    match kind {
        StmtKind::Label(_) => Vec::new(),
        StmtKind::Assign(_, op) => vec![op],
        StmtKind::Directive(_, ops) | StmtKind::Instruction(_, ops) => ops.iter_mut().collect(),
    }
}

/// Gives numeric labels (`1:`, referred to as `1b` and `1f`) unique names. Runs on the
/// expanded statements, so labels in macros work too.
pub fn resolve_local_labels(stmts: &mut [Stmt], dialect: &Dialect) -> Vec<Diagnostic> {
    let mut errors = Vec::new();
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if dialect.numeric_labels {
        let mut total: HashMap<String, u32> = HashMap::new();
        for s in stmts.iter() {
            if let StmtKind::Label(n) = &s.kind {
                if numeric(n) {
                    *total.entry(n.clone()).or_default() += 1;
                }
            }
        }
        let mut seen: HashMap<String, u32> = HashMap::new();
        for s in stmts.iter_mut() {
            if let StmtKind::Label(n) = &mut s.kind {
                if numeric(n) {
                    let k = seen.entry(n.clone()).or_default();
                    *n = numeric_label_name(n, *k);
                    *k += 1;
                }
                continue;
            }
            let expanded_from = s.expanded_from.clone();
            for op in operands_mut(&mut s.kind) {
                for t in op.tokens.iter_mut() {
                    let Tok::Ident(id) = &t.tok else { continue };
                    let (digits, dir) = id.split_at(id.len() - 1);
                    if !numeric(digits) || !(dir == "b" || dir == "f") {
                        continue;
                    }
                    let k = seen.get(digits).copied().unwrap_or(0);
                    let name = if dir == "b" {
                        (k > 0).then(|| numeric_label_name(digits, k - 1))
                    } else {
                        (k < total.get(digits).copied().unwrap_or(0)).then(|| numeric_label_name(digits, k))
                    };
                    match name {
                        Some(name) => t.tok = Tok::Ident(name),
                        None => {
                            let place = if dir == "b" { "before" } else { "after" };
                            let mut d = Diagnostic::error(t.span, format!("no label '{}:' {} this point", digits, place));
                            d.expanded_from = expanded_from.clone();
                            errors.push(d);
                        }
                    }
                }
            }
        }
    }
    errors
}

fn split_lines(tokens: Vec<Token>) -> Vec<Vec<Token>> {
    let mut lines = Vec::new();
    let mut cur = Vec::new();
    for t in tokens {
        if t.tok == Tok::Newline {
            lines.push(std::mem::take(&mut cur));
        } else {
            cur.push(t);
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The `.srcline "file", n` marks of the assembled files: which line of another source (the one the
/// assembly was generated from) each line of assembly belongs to.
#[derive(Default)]
pub struct Origins {
    /// For each file, the marks in line order: (line of the mark, where the lines after it come from).
    marks: HashMap<u32, Vec<(u32, Option<Span>)>>,
}

impl Origins {
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// Where the line of `span` comes from.
    fn at(&self, span: Span) -> Option<Span> {
        let marks = self.marks.get(&span.file)?;
        let after = marks.partition_point(|(line, _)| *line < span.line);
        marks[..after].last()?.1
    }

    /// Where a statement comes from: its own line, or the innermost expansion that has an origin.
    pub fn find(&self, span: Span, expanded_from: &[Span]) -> Option<Span> {
        self.at(span).or_else(|| expanded_from.iter().find_map(|s| self.at(*s)))
    }

    /// Moves a diagnostic to where its line comes from, keeping the assembly's position after it.
    pub fn apply(&self, d: &mut Diagnostic) {
        if let Some(origin) = self.find(d.span, &d.expanded_from) {
            d.expanded_from.insert(0, d.span);
            d.span = origin;
        }
    }
}

/// The arguments of a `.srcline` line: the file and line it names, or None when it has none.
fn srcline_args(line: &[Token]) -> Result<Option<(String, u32)>> {
    let args: Vec<&Tok> = line.iter().skip(1).map(|t| &t.tok).collect();
    match args.as_slice() {
        [] => Ok(None),
        [Tok::Str(name), Tok::Punct(","), Tok::Num(n)] if (1..=u32::MAX as i64).contains(n) => {
            Ok(Some((String::from_utf8_lossy(name).into_owned(), *n as u32)))
        }
        _ => err(line_span(line), "'.srcline' takes a file name in quotes and a line number, or nothing"),
    }
}

fn is_srcline(line: &[Token]) -> bool {
    line.first().is_some_and(|t| t.is_ident_ci(".srcline"))
}

struct Macro {
    params: Vec<String>,
    /// Motorola macros have no named parameters: `\1`..`\9`, `\0` (the size) and `NARG`.
    positional: bool,
    body: Vec<Vec<Token>>,
}

/// Text of an argument when it is glued into an identifier (`label_\1`).
fn tokens_text(tokens: &[Token]) -> Option<String> {
    let mut s = String::new();
    for t in tokens {
        match &t.tok {
            Tok::Ident(i) => s.push_str(i),
            Tok::Num(n) => s.push_str(&n.to_string()),
            _ => return None,
        }
    }
    Some(s)
}

/// From a line of a file on, the file and line it came from; None ends the mapping.
type Mark = (u32, Option<(String, u32)>);

/// Expands includes, macros, repeats and textual defines into a flat statement list.
pub struct Preprocessor<'a> {
    pub dialect: Dialect,
    pub fs: &'a dyn FileProvider,
    pub files: Vec<String>,
    macros: HashMap<String, Macro>,
    defines: HashMap<String, Vec<Token>>,
    /// `name = expr` constants seen so far, for `.repeat` counts.
    consts: HashMap<String, i64>,
    unique: u64,
    pub errors: Vec<Diagnostic>,
    /// The CPU's mnemonics: in Motorola format an unindented mnemonic is not taken for a label.
    pub mnemonics: std::collections::HashSet<String>,
    /// Set by `end`: the rest of the source is ignored.
    ended: bool,
    /// `incdir` directories, searched by `include` and `incbin` after the usual places.
    incdirs: Vec<String>,
    /// Motorola `name equr d0` / `name reg d0-d3/a0` aliases.
    aliases: HashMap<String, Vec<Token>>,
    /// The `.srcline` marks of each file.
    marks: HashMap<u32, Vec<Mark>>,
    /// The Z80's dialect and mnemonics, where the platform has `.z80 "file"`.
    pub z80: Option<(Dialect, std::collections::HashSet<String>)>,
    /// Inside a `.z80` file.
    in_z80: bool,
}

/// The statements around a `.z80` file's: no source can write these names (they hold a space). The
/// first has the `.z80` line's address argument, if any.
pub const Z80_BEGIN: &str = "z80 begin";
pub const Z80_END: &str = "z80 end";

struct ConstLookup<'a>(&'a HashMap<String, i64>);

impl Symbols for ConstLookup<'_> {
    fn lookup(&self, name: &str, span: Span) -> Result<Option<i64>> {
        match self.0.get(name) {
            Some(v) => Ok(Some(*v)),
            None => err(span, format!("'{}' must be a constant defined before this point", name)),
        }
    }
}

const MAX_DEPTH: usize = 64;

impl<'a> Preprocessor<'a> {
    pub fn new(dialect: Dialect, fs: &'a dyn FileProvider) -> Self {
        Preprocessor {
            dialect,
            fs,
            files: Vec::new(),
            macros: HashMap::new(),
            defines: HashMap::new(),
            consts: HashMap::new(),
            unique: 0,
            errors: Vec::new(),
            mnemonics: Default::default(),
            ended: false,
            incdirs: Vec::new(),
            aliases: HashMap::new(),
            marks: HashMap::new(),
            z80: None,
            in_z80: false,
        }
    }

    /// Tokenizes a file into lines, keeping its `.srcline` marks (also when it has a lexical error,
    /// which may be in a line that has an origin).
    fn tokenize_file(&mut self, text: &str, id: u32) -> Result<Vec<Vec<Token>>> {
        let result = tokenize(text, id, &self.dialect).map(split_lines);
        let mut marks = Vec::new();
        let mut mark = |line: &[Token], n: u32| {
            if let (true, Ok(origin)) = (is_srcline(line), srcline_args(line)) {
                marks.push((n, origin));
            }
        };
        match &result {
            Ok(lines) => lines.iter().filter(|l| !l.is_empty()).for_each(|l| mark(l, l[0].span.line)),
            Err(_) => {
                for (n, l) in text.lines().enumerate() {
                    let start = l.trim_start();
                    if start.get(..8).is_some_and(|s| s.eq_ignore_ascii_case(".srcline")) {
                        if let Ok(line) = tokenize(l, id, &self.dialect).map(split_lines) {
                            line.first().into_iter().for_each(|l| mark(l, n as u32 + 1));
                        }
                    }
                }
            }
        }
        if !marks.is_empty() {
            self.marks.insert(id, marks);
        }
        result
    }

    /// The file whose directory a line's own file names are relative to: the one it comes from.
    fn origin_file(&self, span: Span) -> Option<String> {
        let marked = self.marks.get(&span.file).and_then(|m| {
            m.iter().take_while(|(line, _)| *line < span.line).last().and_then(|(_, o)| o.as_ref()).map(|(f, _)| f.clone())
        });
        marked.or_else(|| self.files.get(span.file as usize).cloned())
    }

    /// The origins of everything assembled. Their files are added after the assembler's own.
    pub fn take_origins(&mut self) -> Origins {
        let mut origins = Origins::default();
        let own = self.files.len();
        for (file, marks) in std::mem::take(&mut self.marks) {
            let mut resolved = Vec::with_capacity(marks.len());
            for (line, origin) in marks {
                let origin = origin.map(|(name, n)| {
                    let known = self.files[own..].iter().position(|f| *f == name).map(|i| own + i);
                    let file = known.map_or_else(|| self.add_file(&name), |i| i as u32);
                    Span { file, line: n, col: 1, len: 0 }
                });
                resolved.push((line, origin));
            }
            origins.marks.insert(file, resolved);
        }
        origins
    }

    pub fn add_file(&mut self, name: &str) -> u32 {
        self.files.push(name.to_string());
        (self.files.len() - 1) as u32
    }

    /// Tokenizes and expands a source text.
    pub fn run(&mut self, name: &str, text: &str, out: &mut Vec<Stmt>) {
        let id = self.add_file(name);
        match self.tokenize_file(text, id) {
            Ok(lines) => {
                self.lines(&lines, &[], 0, out);
            }
            Err(e) => self.errors.push(e),
        }
    }

    /// Replaces `equr` / `reg` names with their registers.
    fn substitute_aliases(&self, line: &[Token]) -> Vec<Token> {
        let mut out = Vec::with_capacity(line.len());
        for (k, t) in line.iter().enumerate() {
            // not the name being (re)defined
            let defining = k == 0 && line.get(1).and_then(|n| n.ident()).is_some_and(|w| w.eq_ignore_ascii_case("equr") || w.eq_ignore_ascii_case("reg"));
            match t.ident().and_then(|name| self.aliases.get(name)) {
                Some(rep) if !defining => {
                    for (j, r) in rep.iter().enumerate() {
                        out.push(Token { tok: r.tok.clone(), span: t.span, space_before: if j == 0 { t.space_before } else { r.space_before } });
                    }
                }
                _ => out.push(t.clone()),
            }
        }
        out
    }

    /// `path` itself if it can be read, otherwise the first `incdir` directory that has it.
    fn resolve_incdir(&self, path: &str, from: Option<&str>) -> String {
        if self.incdirs.is_empty() || self.fs.read(path, from).is_ok() {
            return path.to_string();
        }
        for dir in &self.incdirs {
            let candidate = format!("{}/{}", dir.trim_end_matches(['/', '\\']), path);
            if self.fs.read(&candidate, from).is_ok() {
                return candidate;
            }
        }
        path.to_string()
    }

    fn substitute_defines(&self, line: &[Token]) -> Vec<Token> {
        if self.defines.is_empty() {
            return line.to_vec();
        }
        let mut out = Vec::with_capacity(line.len());
        for (i, t) in line.iter().enumerate() {
            // don't rewrite the name in `.define NAME`/`.undef NAME`
            let is_define_name = i == 1 && line[0].ident().is_some_and(|s| {
                s.eq_ignore_ascii_case(".define") || s.eq_ignore_ascii_case(".undef") || s.eq_ignore_ascii_case(".ifdef") || s.eq_ignore_ascii_case(".ifndef")
            });
            match t.ident().and_then(|s| self.defines.get(s)) {
                Some(rep) if !is_define_name => {
                    for (j, r) in rep.iter().enumerate() {
                        let mut r = r.clone();
                        r.span = t.span;
                        r.space_before = if j == 0 { t.space_before } else { r.space_before };
                        out.push(r);
                    }
                }
                _ => out.push(t.clone()),
            }
        }
        out
    }

    fn directive_name(line: &[Token]) -> Option<String> {
        // skip leading labels
        let mut i = 0;
        while i + 1 < line.len() && line[i].ident().is_some() && line[i + 1].is_punct(":") {
            i += 2;
        }
        let name = line.get(i)?.ident().filter(|s| s.starts_with('.'))?[1..].to_ascii_lowercase();
        // GNU as closes a macro with `.endm`
        Some(if name == "endm" { "endmacro".to_string() } else { name })
    }

    /// Finds the line index of the `end` directive matching a block opened at `start`.
    fn find_block_end(lines: &[Vec<Token>], start: usize, open: &[&str], close: &str) -> Option<usize> {
        let mut depth = 0;
        for (i, l) in lines.iter().enumerate().skip(start + 1) {
            if let Some(name) = Self::directive_name(l) {
                if open.contains(&name.as_str()) {
                    depth += 1;
                } else if name == close {
                    if depth == 0 {
                        return Some(i);
                    }
                    depth -= 1;
                }
            }
        }
        None
    }

    /// `.z80 "path"`: the file's statements, read with the Z80's syntax, between the two that switch
    /// the CPU. An `end` in the file ends the file only.
    fn z80_file(&mut self, path: &str, address: Vec<Operand>, span: Span, from: &[Span], depth: usize, out: &mut Vec<Stmt>) {
        let from_file = self.origin_file(span);
        let path = self.resolve_incdir(path, from_file.as_deref());
        let (name, data) = match self.fs.read(&path, from_file.as_deref()) {
            Ok(f) => f,
            Err(msg) => return self.push_error(span, from, msg),
        };
        let id = self.add_file(&name);
        let (dialect, mnemonics) = self.z80.clone().expect("checked by the caller");
        let toks = match tokenize(&String::from_utf8_lossy(&data), id, &dialect) {
            Ok(t) => t,
            Err(e) => return self.push_diag(e, from),
        };
        let main = (
            std::mem::replace(&mut self.dialect, dialect),
            std::mem::replace(&mut self.mnemonics, mnemonics),
            std::mem::take(&mut self.aliases),
        );
        self.in_z80 = true;
        let mk = |name: &str, args| Stmt { kind: StmtKind::Directive(name.into(), args), span, expanded_from: from.to_vec(), origin: None };
        out.push(mk(Z80_BEGIN, address));
        let mut inner_from = vec![span];
        inner_from.extend_from_slice(from);
        self.lines(&split_lines(toks), &inner_from, depth + 1, out);
        out.push(mk(Z80_END, vec![]));
        (self.dialect, self.mnemonics, self.aliases) = main;
        self.in_z80 = false;
        self.ended = false;
    }

    fn lines(&mut self, lines: &[Vec<Token>], from: &[Span], depth: usize, out: &mut Vec<Stmt>) {
        let normalized: Vec<Vec<Token>>;
        let lines = if self.dialect.motorola {
            normalized = lines.iter().map(|l| crate::motorola::normalize(l, &self.mnemonics)).collect();
            &normalized
        } else {
            lines
        };
        let mut i = 0;
        while i < lines.len() {
            if self.ended {
                return;
            }
            let aliased;
            let raw = if self.aliases.is_empty() {
                &lines[i]
            } else {
                aliased = self.substitute_aliases(&lines[i]);
                &aliased
            };
            if raw.is_empty() {
                i += 1;
                continue;
            }
            // name equr d0 / name reg d0-d7/a0-a6
            if self.dialect.motorola {
                if let (Some(name), Some(kw)) = (raw[0].ident(), raw.get(1).and_then(|t| t.ident())) {
                    if kw.eq_ignore_ascii_case("equr") || kw.eq_ignore_ascii_case("reg") {
                        if raw.len() < 3 {
                            self.push_error(line_span(raw), from, format!("'{}' needs a register", kw));
                        } else {
                            self.aliases.insert(name.to_string(), raw[2..].to_vec());
                        }
                        i += 1;
                        continue;
                    }
                }
            }
            let span = line_span(raw);
            if depth > MAX_DEPTH {
                self.push_error(span, from, "macro/include/repeat nesting is too deep (recursive expansion?)");
                return;
            }
            let dname = Self::directive_name(raw);
            match dname.as_deref() {
                Some("macro") => {
                    let Some(end) = Self::find_block_end(lines, i, &[], "endmacro") else {
                        self.push_error(span, from, "'.macro' without '.endmacro'");
                        return;
                    };
                    let header = split_directive_args(&raw[1..]);
                    let mut names = header.iter().map(|o| o.ident().map(str::to_string));
                    match names.next().flatten() {
                        Some(name) => {
                            let params: Option<Vec<String>> = names.collect();
                            match params {
                                Some(params) => {
                                    let positional = self.dialect.motorola && params.is_empty();
                                    self.macros.insert(name.to_ascii_uppercase(), Macro { params, positional, body: lines[i + 1..end].to_vec() });
                                }
                                None => self.push_error(span, from, "macro parameters must be plain names"),
                            }
                        }
                        None => self.push_error(span, from, "'.macro' needs a name"),
                    }
                    i = end + 1;
                    continue;
                }
                // `.end name` closes a function in GNU as for MIPS
                Some("end") if !(self.dialect.end_names_function && !raw.last().is_some_and(|t| t.ident().is_some_and(|s| s.eq_ignore_ascii_case(".end")))) => {
                    self.ended = true;
                    return;
                }
                Some("endmacro") => {
                    self.push_error(span, from, "'.endmacro' without '.macro'");
                    i += 1;
                    continue;
                }
                Some("repeat") | Some("rept") => {
                    let Some(end) = Self::find_block_end(lines, i, &["repeat", "rept"], "endrepeat").or_else(|| Self::find_block_end(lines, i, &["repeat", "rept"], "endr")) else {
                        self.push_error(span, from, "'.repeat' without '.endrepeat'");
                        return;
                    };
                    let line = self.substitute_defines(raw);
                    let args = split_directive_args(&line[1..]);
                    let count = match args.first().map(|a| a.expr().and_then(|e| e.eval(&ConstLookup(&self.consts), 0))) {
                        Some(Ok(Some(n))) if n >= 0 => n,
                        Some(Err(e)) => {
                            self.push_diag(e, from);
                            i = end + 1;
                            continue;
                        }
                        _ => {
                            self.push_error(span, from, "'.repeat' needs a non-negative count");
                            i = end + 1;
                            continue;
                        }
                    };
                    let var = args.get(1).and_then(|a| a.ident()).map(str::to_string);
                    let body = &lines[i + 1..end];
                    let mut inner_from = vec![span];
                    inner_from.extend_from_slice(from);
                    for n in 0..count {
                        let mut subst: HashMap<String, Vec<Token>> = HashMap::new();
                        if let Some(v) = &var {
                            subst.insert(v.clone(), vec![Token { tok: Tok::Num(n), span, space_before: true }]);
                        }
                        let expanded = self.expand_body(body, &subst);
                        self.lines(&expanded, &inner_from, depth + 1, out);
                    }
                    i = end + 1;
                    continue;
                }
                Some("srcline") => {
                    // its marks were taken with the file's lines
                    if !is_srcline(raw) {
                        self.push_error(span, from, "'.srcline' cannot follow a label on its line");
                    } else if let Err(e) = srcline_args(raw) {
                        self.push_diag(e, from);
                    }
                    i += 1;
                    continue;
                }
                Some("endrepeat") | Some("endr") => {
                    self.push_error(span, from, "'.endrepeat' without '.repeat'");
                    i += 1;
                    continue;
                }
                Some("define") => {
                    let line = self.substitute_defines(raw);
                    match line.get(1).and_then(|t| t.ident()) {
                        Some(name) => {
                            let name = name.to_string();
                            let value = line[2..].to_vec();
                            self.defines.insert(name, value);
                        }
                        None => self.push_error(span, from, "'.define' needs a name"),
                    }
                    i += 1;
                    continue;
                }
                Some("undef") => {
                    if let Some(name) = raw.get(1).and_then(|t| t.ident()) {
                        self.defines.remove(name);
                    }
                    i += 1;
                    continue;
                }
                Some("incdir") => {
                    for a in split_directive_args(&raw[1..]) {
                        match a.string() {
                            Some(s) => self.incdirs.push(String::from_utf8_lossy(s).into_owned()),
                            None => self.push_error(a.span, from, "'incdir' takes directory names in quotes"),
                        }
                    }
                    i += 1;
                    continue;
                }
                Some("z80") if self.z80.is_some() => {
                    let mut at = 0; // past the labels, which are the code's address in the main CPU's ROM
                    while raw.get(at + 1).is_some_and(|t| t.is_punct(":")) {
                        at += 2;
                    }
                    if let Err(e) = parse_line(&raw[..at], from, self.dialect.nasm, out) {
                        self.push_diag(e, from);
                    }
                    let line = self.substitute_defines(&raw[at..]);
                    let args = split_directive_args(&line[1..]);
                    if self.in_z80 {
                        self.push_error(span, from, "'.z80' inside Z80 code");
                    } else if let (1..=2, Some(path)) = (args.len(), args.first().and_then(|a| a.string())) {
                        let path = String::from_utf8_lossy(path).into_owned();
                        self.z80_file(&path, args[1..].to_vec(), span, from, depth, out);
                    } else {
                        self.push_error(span, from, "'.z80' needs one file name in quotes");
                    }
                    i += 1;
                    continue;
                }
                Some("include") => {
                    let line = self.substitute_defines(raw);
                    match line.get(1).map(|t| &t.tok) {
                        Some(Tok::Str(path)) if line.len() == 2 => {
                            let path = String::from_utf8_lossy(path).into_owned();
                            let from_file = self.origin_file(span);
                            let path = self.resolve_incdir(&path, from_file.as_deref());
                            match self.fs.read(&path, from_file.as_deref()) {
                                Ok((name, data)) => {
                                    let id = self.add_file(&name);
                                    let text = String::from_utf8_lossy(&data).into_owned();
                                    match self.tokenize_file(&text, id) {
                                        Ok(inc) => {
                                            let mut inner_from = vec![span];
                                            inner_from.extend_from_slice(from);
                                            self.lines(&inc, &inner_from, depth + 1, out);
                                        }
                                        Err(e) => self.push_diag(e, from),
                                    }
                                }
                                Err(msg) => self.push_error(span, from, msg),
                            }
                        }
                        _ => self.push_error(span, from, "'.include' needs one file name in quotes"),
                    }
                    i += 1;
                    continue;
                }
                _ => {}
            }

            let mut line = self.substitute_defines(raw);
            if dname.as_deref() == Some("incbin") && !self.incdirs.is_empty() {
                // incbin "file": look in the incdir directories too
                let from_file = self.origin_file(span);
                if let Some(Token { tok: Tok::Str(path), .. }) = line.get(1) {
                    let p = String::from_utf8_lossy(path).into_owned();
                    let resolved = self.resolve_incdir(&p, from_file.as_deref()).into_bytes();
                    line[1].tok = Tok::Str(resolved);
                }
            }
            let start = out.len();
            if let Err(e) = parse_line(&line, from, self.dialect.nasm, out) {
                self.push_diag(e, from);
                i += 1;
                continue;
            }
            // Motorola word and longword data starts at an even address, as in Devpac and
            // vasm, with the line's labels: an even before them (it does nothing when even)
            if self.dialect.motorola {
                let word_data = out[start..].iter().any(|s| match &s.kind {
                    StmtKind::Directive(n, _) => matches!(n.as_str(), "dc.w" | "dc.l" | "ds.w" | "ds.l" | "dcb.w" | "dcb.l"),
                    StmtKind::Instruction(n, _) => matches!(n.as_str(), "DC.W" | "DC.L" | "DS.W" | "DS.L" | "DCB.W" | "DCB.L"),
                    _ => false,
                });
                if word_data {
                    let even = Stmt { kind: StmtKind::Directive("even".into(), Vec::new()), span, expanded_from: from.to_vec(), origin: None };
                    out.insert(start, even);
                }
            }
            // record constants for `.repeat` counts
            if let Some(Stmt { kind: StmtKind::Assign(name, op), .. }) = out.last() {
                if let Ok(Some(v)) = op.expr().and_then(|e| e.eval(&ConstLookup(&self.consts), 0)) {
                    self.consts.insert(name.clone(), v);
                }
            }
            // macro invocation
            if let Some(Stmt { kind: StmtKind::Instruction(m, ops), span, .. }) = out.last().cloned() {
                // Motorola macros may be called with a size: `PUSH.L d0` (`\0` is `L`)
                let (name, size) = match m.rsplit_once('.') {
                    Some((base, size)) if !self.macros.contains_key(&m) && self.macros.get(base).is_some_and(|x| x.positional) => {
                        (base.to_string(), Some(size.to_string()))
                    }
                    _ => (m.clone(), None),
                };
                if self.macros.contains_key(&name) {
                    out.truncate(out.len() - 1);
                    let mac = &self.macros[&name];
                    if mac.positional {
                        let mut subst: HashMap<String, Vec<Token>> = HashMap::new();
                        let tok = |t: Tok| Token { tok: t, span, space_before: true };
                        for n in 1..=9 {
                            subst.insert(format!("\\{}", n), ops.get(n - 1).map(|o| o.tokens.clone()).unwrap_or_default());
                        }
                        subst.insert("\\0".into(), size.map(|s| vec![tok(Tok::Ident(s))]).unwrap_or_default());
                        subst.insert("NARG".into(), vec![tok(Tok::Num(ops.len() as i64))]);
                        subst.insert("narg".into(), vec![tok(Tok::Num(ops.len() as i64))]);
                        let body = mac.body.clone();
                        let expanded = self.expand_body(&body, &subst);
                        let mut inner_from = vec![span];
                        inner_from.extend_from_slice(from);
                        self.lines(&expanded, &inner_from, depth + 1, out);
                    } else if ops.len() != mac.params.len() {
                        self.push_error(span, from, format!("macro '{}' takes {} argument(s), {} given", name, mac.params.len(), ops.len()));
                    } else {
                        let subst: HashMap<String, Vec<Token>> =
                            mac.params.iter().cloned().zip(ops.iter().map(|o| o.tokens.clone())).collect();
                        let body = mac.body.clone();
                        let expanded = self.expand_body(&body, &subst);
                        let mut inner_from = vec![span];
                        inner_from.extend_from_slice(from);
                        self.lines(&expanded, &inner_from, depth + 1, out);
                    }
                }
            }
            let _ = start;
            i += 1;
        }
    }

    /// Copies a macro/repeat body, replacing parameter names and `\@`.
    fn expand_body(&mut self, body: &[Vec<Token>], subst: &HashMap<String, Vec<Token>>) -> Vec<Vec<Token>> {
        self.unique += 1;
        let uid = format!("_{}", self.unique);
        body.iter()
            .map(|line| {
                let mut out = Vec::new();
                let mut k = 0;
                while k < line.len() {
                    let t = &line[k];
                    k += 1;
                    // GNU as spells a parameter `\name`: the same as `name`
                    if t.is_punct("\\") {
                        if let Some(next) = line.get(k).filter(|n| !n.space_before && n.ident().is_some_and(|w| subst.contains_key(w))) {
                            for (j, r) in subst[next.ident().unwrap()].iter().enumerate() {
                                let mut r = r.clone();
                                if j == 0 {
                                    r.space_before = t.space_before;
                                }
                                out.push(r);
                            }
                            k += 1;
                            continue;
                        }
                    }
                    match t.ident() {
                        Some(name) if subst.contains_key(name) => {
                            for (j, r) in subst[name].iter().enumerate() {
                                let mut r = r.clone();
                                if j == 0 {
                                    r.space_before = t.space_before;
                                }
                                out.push(r);
                            }
                        }
                        Some(name) if name.contains('\\') => {
                            // `\@` and parameters glued into an identifier: `.loop\@`, `move.\0`
                            let mut text = name.replace("\\@", &uid);
                            for n in 0..=9 {
                                let key = format!("\\{}", n);
                                if text.contains(&key) {
                                    if let Some(v) = subst.get(&key).and_then(|v| tokens_text(v)) {
                                        text = text.replace(&key, &v);
                                    }
                                }
                            }
                            let mut t = t.clone();
                            // `move.\0` with no size given becomes `move`
                            if let Some(stripped) = text.strip_suffix('.') {
                                text = stripped.to_string();
                            }
                            t.tok = Tok::Ident(text);
                            out.push(t);
                        }
                        _ => out.push(t.clone()),
                    }
                }
                out
            })
            .collect()
    }

    fn push_error(&mut self, span: Span, from: &[Span], msg: impl Into<String>) {
        self.push_diag(Diagnostic::error(span, msg), from);
    }

    fn push_diag(&mut self, mut d: Diagnostic, from: &[Span]) {
        if d.expanded_from.is_empty() {
            d.expanded_from = from.to_vec();
        }
        self.errors.push(d);
    }
}

#[cfg(test)]
mod srcline_tests {
    use crate::source::{MemoryFs, NoFs};
    use crate::{assemble_str, assembler_for, Output};

    /// `assembly line <- file:line` for every listing entry.
    fn origins(o: &Output) -> Vec<String> {
        let at = |s: crate::Span| format!("{}:{}", o.files[s.file as usize], s.line);
        o.listing.iter().map(|l| format!("{} <- {}", l.span.line, l.origin.map_or("-".into(), at))).collect()
    }

    fn errors(src: &str, target: &str) -> Vec<String> {
        let f = assemble_str(src, target, &NoFs).unwrap_err();
        f.diagnostics.iter().map(|d| d.render(&f.files)).collect()
    }

    #[test]
    fn maps_lines_until_the_next_mark() {
        let src = "NOP\n.srcline \"a.ghoul\", 7\nNOP\nx: INX\n.srcline \"b.ghoul\", 2\nNOP\n.srcline \"a.ghoul\", 8\nNOP\n.srcline\nNOP";
        let o = assemble_str(src, "6502", &NoFs).unwrap();
        assert_eq!(o.bytes, [0xEA, 0xEA, 0xE8, 0xEA, 0xEA, 0xEA]);
        assert_eq!(origins(&o), ["1 <- -", "3 <- a.ghoul:7", "4 <- a.ghoul:7", "6 <- b.ghoul:2", "8 <- a.ghoul:8", "10 <- -"]);
        assert_eq!(o.files, ["<input>", "a.ghoul", "b.ghoul"]);
    }

    #[test]
    fn errors_are_reported_where_the_line_comes_from() {
        let mark = ".srcline \"a.ghoul\", 7\n";
        let from = "\n  expanded from <input>:2:";
        // while assembling, while parsing and while reading characters
        assert_eq!(errors(&format!("{mark}LDA #300"), "6502"), [format!("a.ghoul:7:1: error: value 300 is out of range (-128..255){from}6")]);
        assert_eq!(errors(&format!("{mark}LDA #1,,2"), "6502"), [format!("a.ghoul:7:1: error: empty operand{from}1")]);
        assert_eq!(errors(&format!("{mark}LDA `1"), "6502"), [format!("a.ghoul:7:1: error: unexpected character '`'{from}5")]);
        // a mark that was cleared
        assert!(errors(&format!("{mark}.srcline\nLDA #300"), "6502")[0].starts_with("<input>:3:6: error"));
    }

    #[test]
    fn warnings_move_too() {
        let o = assemble_str(".srcline \"a.ghoul\", 3\n.warning \"careful\"", "6502", &NoFs).unwrap();
        assert_eq!((o.warnings[0].span.file, o.warnings[0].span.line), (1, 3));
    }

    #[test]
    fn a_macro_belongs_to_the_line_that_calls_it() {
        let src = ".macro two\nNOP\nNOP\n.endmacro\n.srcline \"a.ghoul\", 9\ntwo";
        assert_eq!(origins(&assemble_str(src, "6502", &NoFs).unwrap()), ["2 <- a.ghoul:9", "3 <- a.ghoul:9"]);
    }

    #[test]
    fn works_in_motorola_syntax_and_sections() {
        let src = "\tsection a,code_c\n.srcline \"a.ghoul\", 4\n\tmoveq #0,d0\n.line\trts\n\tbra.s .line\n\tsection b,bss_c\n.srcline \"a.ghoul\", 5\n\tds.w 1";
        let o = assemble_str(src, "amiga", &NoFs).unwrap();
        let got = origins(&o);
        assert!(got.contains(&"3 <- a.ghoul:4".to_string()) && got.contains(&"4 <- a.ghoul:4".to_string()), "{got:?}");
        assert!(got.contains(&"8 <- a.ghoul:5".to_string()), "{got:?}");
    }

    #[test]
    fn files_are_found_beside_the_origin() {
        let mut fs = MemoryFs::new();
        fs.insert("one/x.bin", [1]);
        fs.insert("two/x.bin", [2]);
        let src = ".srcline \"one/a.ghoul\", 1\n.incbin \"x.bin\"\n.srcline \"two/a.ghoul\", 1\n.incbin \"x.bin\"";
        assert_eq!(assembler_for("6502", &fs).unwrap().assemble_source("out.s", src).unwrap().bytes, [1, 2]);
    }

    #[test]
    fn bad_arguments() {
        let e = "'.srcline' takes a file name in quotes and a line number, or nothing";
        for src in [".srcline 4", ".srcline \"a\"", ".srcline \"a\", 0", ".srcline \"a\", 1, 2"] {
            assert!(errors(src, "6502")[0].ends_with(e), "{src}");
        }
        assert!(errors("x: .srcline \"a\", 1", "6502")[0].ends_with("'.srcline' cannot follow a label on its line"));
    }
}
