//! The assembly engine: runs passes over the statements until every label address is
//! stable, then a final strict pass that reports errors and produces the output.

use std::collections::HashMap;

use crate::cpu::{z80::Z80, Cpu};
use crate::diag::{Diagnostic, Result, Severity, Span};
use crate::expr::{Expr, Symbols};
use crate::parse::{Operand, Preprocessor, Stmt, StmtKind, Z80_BEGIN, Z80_END};
use crate::platform::Platform;
use crate::source::FileProvider;

/// A value from an expression, with whether every symbol in it was known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value {
    pub v: i64,
    pub known: bool,
}

/// A named part of the output with its own addresses (Amiga hunks). Sections exist only when
/// the platform creates them; otherwise all code goes to one implicit output.
#[derive(Clone, Debug, Default)]
pub struct Section {
    pub name: String,
    /// "code", "data" or "bss"
    pub kind: String,
    /// Platform-specific memory attributes (e.g. Amiga chip or fast RAM).
    pub mem: u32,
    /// Address of the section's first byte in this pass.
    pub base: i64,
    pub pc: i64,
    pub bytes: Vec<u8>,
    /// Relocations: (offset of a 32-bit address, index of the section it points into).
    pub relocs: Vec<(u32, usize)>,
}

/// One statement of the final pass, for listings and editor integration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListingEntry {
    pub span: Span,
    pub address: i64,
    /// Offset of the statement's bytes in the output (in [`Output::image`] when there is one); the output's length for a statement whose bytes
    /// the output does not hold (an Amiga bss hunk), so reading `offset..offset + len` must allow for that.
    pub offset: usize,
    pub len: usize,
    /// The index of the section (an Amiga hunk) the statement is in, in the order the hunks are written;
    /// 0 for single-section targets.
    pub section: usize,
    /// The line of another source the statement was generated from (`.srcline`): column 1, length 0.
    pub origin: Option<Span>,
    /// The CPU of a statement assembled for another than the target's: "z80" in a `.z80` file, whose
    /// `address` is then the Z80's.
    pub cpu: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub struct Output {
    pub bytes: Vec<u8>,
    /// The program's bytes in the order it wrote them, when the output file holds them in another (a Neo
    /// Geo `.neo` file, whose 68000 program is byte-swapped): the listing's offsets are then into this.
    pub image: Option<Vec<u8>>,
    /// Labels and assignments, sorted by name.
    pub symbols: Vec<(String, i64)>,
    pub listing: Vec<ListingEntry>,
    pub warnings: Vec<Diagnostic>,
    /// File names indexed by `Span::file`: the assembled ones, then those only `.srcline` names.
    pub files: Vec<String>,
    pub passes: u32,
}

impl Output {
    /// The bytes the listing's offsets are into.
    pub fn listed(&self) -> &[u8] {
        self.image.as_deref().unwrap_or(&self.bytes)
    }
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub diagnostics: Vec<Diagnostic>,
    pub files: Vec<String>,
}

impl Failure {
    pub fn render(&self) -> String {
        self.diagnostics.iter().map(|d| d.render(&self.files)).collect::<Vec<_>>().join("\n")
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.render())
    }
}

impl std::error::Error for Failure {}

const MAX_ERRORS: usize = 200;

fn mnemonics(cpu: &dyn Cpu) -> std::collections::HashSet<String> {
    cpu.mnemonics().iter().map(|m| m.to_string()).collect()
}

fn is_z80_bracket(kind: &StmtKind) -> bool {
    matches!(kind, StmtKind::Directive(n, _) if n == Z80_BEGIN || n == Z80_END)
}

struct Cond {
    active: bool,
    taken: bool,
    parent_active: bool,
}

/// An open `.logical` block, or `.z80` file.
struct Logical {
    /// Where the bytes really go, and the address they are assembled for there. An `.org` in the block moves
    /// both to where it is written: it changes the second only.
    real: i64,
    address: i64,
    /// The address the block began at.
    start: i64,
    /// The `.org` region around the block, whose addresses are the real ones, and where it began.
    region: Option<(i64, i64)>,
    region_start: i64,
}

/// State of one pass. CPU encoders and platform hooks receive it as their context.
pub struct Ctx<'a> {
    pub final_pass: bool,
    pub pass: u32,
    pub bytes: Vec<u8>,
    pc: i64,
    /// Address of the statement being assembled (`$`).
    stmt_pc: i64,
    region: Option<(i64, i64)>,
    region_start: i64,
    /// Open `.logical` blocks, the innermost last.
    logical: Vec<Logical>,
    symbols: HashMap<String, i64>,
    prev: &'a HashMap<String, i64>,
    vars: &'a std::collections::HashSet<String>,
    assigned: HashMap<String, u32>,
    /// Names defined as labels in this pass and the previous one.
    labels: std::collections::HashSet<String>,
    /// The labels at the current address: nothing was emitted since them.
    here: Vec<String>,
    prev_labels: &'a std::collections::HashSet<String>,
    predefined: &'a HashMap<String, i64>,
    unknown_used: bool,
    scope: String,
    pub(crate) errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    pub(crate) listing: Vec<ListingEntry>,
    /// The section each listing entry's bytes are in (its offset is into that section's bytes).
    listing_sections: Vec<usize>,
    conds: Vec<Cond>,
    fs: &'a dyn FileProvider,
    files: &'a [String],
    file_cache: &'a mut HashMap<String, Vec<u8>>,
    pub big_endian: bool,
    /// The CPU the code is assembled for now.
    cpu: &'a dyn Cpu,
    /// Free-form per-pass state for platforms (e.g. "header emitted").
    pub flags: HashMap<&'static str, i64>,
    /// Literals waiting for the next pool, as (symbol, value) (ARM `ldr rd, =value`).
    pub pool: Vec<(String, i64)>,
    /// Where the code starts in this pass (0, or the relocation probe address).
    pub base: i64,
    /// Sections created by the platform; `section` is the current one.
    pub sections: Vec<Section>,
    pub section: usize,
    current_stmt: Option<Stmt>,
    /// The statement being assembled, by its index, and the statements that had to take
    /// their long form in this pass and the ones before (see `keep_long`).
    stmt_index: usize,
    long: std::collections::HashSet<usize>,
    prev_long: &'a std::collections::HashSet<usize>,
}

impl Symbols for Ctx<'_> {
    fn lookup(&self, name: &str, span: Span) -> Result<Option<i64>> {
        if name == "$$" {
            return Ok(Some(self.region_start));
        }
        let full = self.full_name(name);
        if let Some(v) = self.symbols.get(&full) {
            return Ok(Some(*v));
        }
        // Symbols assigned more than once are variables: only their value so far counts.
        if self.vars.contains(&full) {
            if self.final_pass {
                return Err(self.error(span, format!("'{}' is used before it is assigned", name)));
            }
            return Ok(None);
        }
        if let Some(v) = self.prev.get(&full) {
            return Ok(Some(*v));
        }
        if let Some(v) = self.predefined.get(&full).or_else(|| self.predefined.get(&name.to_ascii_uppercase())) {
            return Ok(Some(*v));
        }
        if self.final_pass {
            return Err(self.error(span, format!("undefined symbol '{}'", name)));
        }
        Ok(None)
    }
}

impl<'a> Ctx<'a> {
    /// Address of the current statement (`$`).
    #[allow(clippy::misnamed_getters)] // `pc` is where the next byte goes: see `cursor`
    pub fn pc(&self) -> i64 {
        self.stmt_pc
    }

    /// Address where the next byte will go.
    /// For an instruction that chooses between a short and a long form by itself: true if it
    /// must be long now (`long`), or had to be in an earlier pass. Without this, a form that
    /// changes the address it depends on can flip between short and long forever (a 68000
    /// `bra` to the next instruction: short, it would jump 0 bytes, which only .W can encode).
    pub fn keep_long(&mut self, long: bool) -> bool {
        let long = long || self.prev_long.contains(&self.stmt_index);
        if long {
            self.long.insert(self.stmt_index);
        }
        long
    }

    pub fn cursor(&self) -> i64 {
        self.pc
    }

    fn full_name(&self, name: &str) -> String {
        if (name.starts_with('.') || name.starts_with('@')) && !self.scope.is_empty() {
            format!("{}{}", self.scope, name)
        } else {
            name.to_string()
        }
    }

    /// An error carrying the current macro/repeat expansion chain.
    pub fn error(&self, span: Span, msg: impl Into<String>) -> Diagnostic {
        match &self.current_stmt {
            Some(s) => s.error(span, msg),
            None => Diagnostic::error(span, msg),
        }
    }

    pub fn warn(&mut self, span: Span, msg: impl Into<String>) {
        if self.final_pass {
            let mut d = self.error(span, msg);
            d.severity = Severity::Warning;
            self.warnings.push(d);
        }
    }

    pub fn eval(&mut self, e: &Expr) -> Result<Value> {
        let pc = self.stmt_pc;
        match e.eval(self, pc)? {
            Some(v) => Ok(Value { v, known: true }),
            None => {
                self.unknown_used = true;
                Ok(Value { v: 0, known: false })
            }
        }
    }

    /// True if the tokens refer to a label or to the current address, i.e. their value moves
    /// with the code (relocatable output must not pick instruction sizes from such values).
    pub fn mentions_label(&self, tokens: &[crate::lexer::Token]) -> bool {
        tokens.iter().any(|t| match &t.tok {
            crate::lexer::Tok::Ident(name) if name == "$$" => true,
            crate::lexer::Tok::Ident(name) => {
                let full = self.full_name(name);
                self.labels.contains(&full) || self.prev_labels.contains(&full)
            }
            crate::lexer::Tok::Punct("$") => true,
            _ => false,
        })
    }

    /// Parses and evaluates an operand as an expression.
    pub fn value(&mut self, op: &Operand) -> Result<Value> {
        let e = op.expr().map_err(|d| self.error(d.span, d.message))?;
        self.eval(&e)
    }

    /// Evaluates tokens as an expression.
    pub fn value_of(&mut self, tokens: &[crate::lexer::Token], whole: Span) -> Result<Value> {
        let e = crate::expr::parse_expr(tokens, whole).map_err(|d| self.error(d.span, d.message))?;
        self.eval(&e)
    }

    /// Checks `min <= v <= max` (final pass only; earlier passes may see stale values).
    pub fn check_range(&self, v: Value, min: i64, max: i64, span: Span) -> Result<i64> {
        if self.final_pass && (v.v < min || v.v > max) {
            return Err(self.error(span, format!("value {} is out of range ({}..{})", v.v, min, max)));
        }
        Ok(v.v)
    }

    /// A byte: accepts -128..255.
    pub fn byte(&self, v: Value, span: Span) -> Result<u8> {
        Ok(self.check_range(v, -128, 255, span)? as u8)
    }

    /// A 16-bit word: accepts -32768..65535.
    pub fn word(&self, v: Value, span: Span) -> Result<u16> {
        Ok(self.check_range(v, -32768, 65535, span)? as u16)
    }

    /// Signed 8-bit displacement from `base` to `target`.
    pub fn rel8(&self, target: Value, base: i64, span: Span) -> Result<u8> {
        let d = target.v - base;
        if self.final_pass && !(-128..=127).contains(&d) {
            return Err(self.error(span, format!("branch target out of range ({} bytes away, limit is -128..127)", d)));
        }
        Ok(d as u8)
    }

    pub fn emit(&mut self, data: &[u8]) {
        if !data.is_empty() {
            self.here.clear();
        }
        self.bytes.extend_from_slice(data);
        self.pc += data.len() as i64;
    }

    pub fn emit_u8(&mut self, b: u8) {
        self.emit(&[b]);
    }

    pub fn emit_u16(&mut self, v: u16) {
        if self.big_endian {
            self.emit(&v.to_be_bytes())
        } else {
            self.emit(&v.to_le_bytes())
        }
    }

    pub fn emit_u32(&mut self, v: u32) {
        if self.big_endian {
            self.emit(&v.to_be_bytes())
        } else {
            self.emit(&v.to_le_bytes())
        }
    }

    /// Moves the address forward without emitting bytes (reserved RAM).
    pub fn skip(&mut self, n: i64) {
        if n != 0 {
            self.here.clear();
        }
        self.pc += n;
    }

    /// Fills up to `address` before data that must start there, and brings the labels written just
    /// before it along (`shot: .adpcm_a "shot.wav"` names the sample, not the filling).
    pub(crate) fn start_at(&mut self, address: i64) {
        let gap = address - self.pc;
        debug_assert!(gap >= 0);
        let labels = std::mem::take(&mut self.here);
        self.emit(&vec![0; gap as usize]);
        for l in &labels {
            self.symbols.insert(l.clone(), address);
        }
        self.here = labels;
    }

    /// Reads a file for `.incbin` and friends (cached across passes).
    pub fn read_file(&mut self, path: &str, span: Span) -> Result<Vec<u8>> {
        // a path is relative to the file that names it: for generated code, the one it came from
        let origin = self.current_stmt.as_ref().and_then(|s| s.origin);
        let from = self.files.get(origin.unwrap_or(span).file as usize).map(String::as_str);
        let key = format!("{}\0{}", from.unwrap_or_default(), path);
        if let Some(d) = self.file_cache.get(&key) {
            return Ok(d.clone());
        }
        match self.fs.read(path, from) {
            Ok((_, data)) => {
                self.file_cache.insert(key, data.clone());
                Ok(data)
            }
            Err(msg) => Err(self.error(span, msg)),
        }
    }

    pub(crate) fn define(&mut self, name: &str, value: i64, span: Span, is_label: bool) -> Result<()> {
        if is_label && !name.starts_with('.') && !name.starts_with('@') {
            self.scope = name.to_string();
        }
        let full = self.full_name(name);
        if is_label && self.symbols.contains_key(&full) {
            return Err(self.error(span, format!("label '{}' is already defined", name)));
        }
        if is_label {
            self.labels.insert(full.clone());
            self.here.push(full.clone());
        } else {
            *self.assigned.entry(full.clone()).or_insert(0) += 1;
        }
        self.symbols.insert(full, value);
        Ok(())
    }

    pub(crate) fn finish_region(&mut self, span: Span) -> Result<()> {
        if let Some((_, end)) = self.region.take() {
            if self.pc > end.saturating_add(1) {
                return Err(self.error(span, format!("code overflows the .org region (ends at ${:X}, reached ${:X})", end, self.pc - 1)));
            }
            let fill = self.flags.get("fill").copied().unwrap_or(0) as u8;
            self.pad(end.saturating_add(1).saturating_sub(self.pc), fill, span)?;
        }
        Ok(())
    }

    /// An error when no ROM is as big as `n` bytes of filling: a mistyped size or address must not take all the
    /// memory there is.
    pub(crate) fn check_fill(&self, n: i64, span: Span) -> Result<()> {
        const MOST: i64 = 256 << 20;
        if n > MOST {
            return Err(self.error(span, format!("this would fill ${n:X} bytes: is the number right?")));
        }
        Ok(())
    }

    /// `n` bytes of `fill`, if they are not too many.
    pub(crate) fn pad(&mut self, n: i64, fill: u8, span: Span) -> Result<()> {
        self.check_fill(n, span)?;
        self.emit(&vec![fill; n as usize]);
        Ok(())
    }

    fn active(&self) -> bool {
        self.conds.last().is_none_or(|c| c.active)
    }
}

struct Assembled {
    bytes: Vec<u8>,
    sections: Vec<Section>,
    symbols: HashMap<String, i64>,
    pub(crate) listing: Vec<ListingEntry>,
    listing_sections: Vec<usize>,
    warnings: Vec<Diagnostic>,
    passes: u32,
}

/// Load address used to find relocations (see [`Platform::relocatable`]).
const RELOC_PROBE: i64 = 0x1234_5670;

/// Distance between the probe addresses of consecutive sections.
pub(crate) const SECTION_STRIDE: i64 = 0x0100_0000;

/// Offsets of the big-endian 32-bit values that differ by exactly one of `deltas` (how far
/// each section moved) between the two images, with the index of that section. Any other
/// difference means an address was used in a way no loader can fix.
fn find_relocations(a: &[u8], b: &[u8], deltas: &[u32]) -> std::result::Result<Vec<(u32, usize)>, String> {
    if a.len() != b.len() {
        return Err("the code size depends on the load address, so it cannot be relocated (avoid .if or sizes computed from label addresses)".into());
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < a.len() {
        if a[i] == b[i] {
            i += 1;
            continue;
        }
        let found = (i.saturating_sub(3)..=i).find_map(|j| {
            if j + 4 > a.len() || out.last().is_some_and(|&(l, _): &(u32, usize)| j < l as usize + 4) {
                return None;
            }
            let d = u32::from_be_bytes(b[j..j + 4].try_into().unwrap()).wrapping_sub(u32::from_be_bytes(a[j..j + 4].try_into().unwrap()));
            deltas.iter().position(|&x| x == d).map(|t| (j, t))
        });
        match found {
            Some((j, t)) => {
                out.push((j as u32, t));
                i = j + 4;
            }
            None => {
                return Err(format!(
                    "the byte at offset ${:X} depends on where the program is loaded, but is not a 32-bit address the loader can relocate (e.g. label>>16 or a 16-bit absolute address)",
                    i
                ))
            }
        }
    }
    Ok(out)
}

/// Assembles source code for one CPU (and optionally one platform).
pub struct Assembler<'a> {
    pub cpu: &'a dyn Cpu,
    pub platform: Option<&'a dyn Platform>,
    pub fs: &'a dyn FileProvider,
    pub max_passes: u32,
    /// Extra constants, e.g. from `-D NAME=VALUE`.
    pub defines: Vec<(String, i64)>,
}

impl<'a> Assembler<'a> {
    pub fn new(cpu: &'a dyn Cpu, fs: &'a dyn FileProvider) -> Self {
        Assembler { cpu, platform: None, fs, max_passes: 32, defines: Vec::new() }
    }

    pub fn for_platform(platform: &'a dyn Platform, fs: &'a dyn FileProvider) -> Self {
        Assembler { cpu: platform.cpu(), platform: Some(platform), fs, max_passes: 32, defines: Vec::new() }
    }

    /// Assembles a file read through the file provider.
    pub fn assemble_file(&self, path: &str) -> std::result::Result<Output, Failure> {
        match self.fs.read(path, None) {
            Ok((name, data)) => self.assemble_source(&name, &String::from_utf8_lossy(&data)),
            Err(msg) => Err(Failure { diagnostics: vec![Diagnostic::error(Span::default(), msg)], files: vec![path.to_string()] }),
        }
    }

    pub fn assemble_source(&self, name: &str, text: &str) -> std::result::Result<Output, Failure> {
        let mut pre = Preprocessor::new(self.cpu.dialect(), self.fs);
        pre.mnemonics = mnemonics(self.cpu);
        if self.platform.is_some_and(|p| p.has_z80()) {
            pre.z80 = Some((Z80.dialect(), mnemonics(&Z80)));
        }
        let mut stmts = Vec::new();
        pre.run(name, text, &mut stmts);
        let origins = pre.take_origins();
        let files = pre.files.clone();
        if pre.errors.is_empty() {
            pre.errors = crate::parse::resolve_local_labels(&mut stmts, &pre.dialect);
        }
        if !pre.errors.is_empty() {
            pre.errors.iter_mut().for_each(|d| origins.apply(d));
            return Err(Failure { diagnostics: pre.errors, files });
        }

        if !origins.is_empty() {
            for s in &mut stmts {
                s.origin = origins.find(s.span, &s.expanded_from);
            }
        }

        let mut predefined: HashMap<String, i64> = HashMap::new();
        if let Some(p) = self.platform {
            for (k, v) in p.symbols() {
                predefined.insert(k.to_string(), *v);
            }
        }
        for (k, v) in &self.defines {
            predefined.insert(k.clone(), *v);
        }

        let fail = |mut diagnostics: Vec<Diagnostic>| {
            diagnostics.truncate(MAX_ERRORS);
            diagnostics.iter_mut().for_each(|d| origins.apply(d));
            Failure { diagnostics, files: files.clone() }
        };
        let done = self.assemble_at(&stmts, &files, &predefined, 0).map_err(fail)?;
        let mut bytes = done.bytes;
        let mut image = None;
        let mut listing = done.listing;
        let err = |m: String| fail(vec![Diagnostic::error(Span::default(), m)]);
        let mut sections = done.sections;
        if self.platform.is_some_and(|p| p.relocatable()) {
            // Assemble again with every address moved by RELOC_PROBE: the 32-bit values that
            // moved by exactly that much are the ones the loader has to relocate.
            let moved = self.assemble_at(&stmts, &files, &predefined, RELOC_PROBE).map_err(|mut d| {
                for e in &mut d {
                    e.message = format!("{} (with the code loaded at ${:X})", e.message, RELOC_PROBE);
                }
                fail(d)
            })?;
            let one = |bytes: Vec<u8>, base: i64| vec![Section { kind: "code".into(), base, bytes, ..Default::default() }];
            let mut a = if sections.is_empty() { one(std::mem::take(&mut bytes), 0) } else { sections };
            let b = if moved.sections.is_empty() { one(moved.bytes, RELOC_PROBE) } else { moved.sections };
            if a.len() != b.len() {
                return Err(err("the sections depend on the load address".into()));
            }
            let deltas: Vec<u32> = a.iter().zip(&b).map(|(x, y)| (y.base - x.base) as u32).collect();
            for (x, y) in a.iter_mut().zip(&b) {
                let name = if x.name.is_empty() { String::new() } else { format!(" in section '{}'", x.name) };
                x.relocs = find_relocations(&x.bytes, &y.bytes, &deltas).map_err(|m| err(format!("{}{}", m, name)))?;
            }
            sections = a;
        }
        if let Some(p) = self.platform.filter(|_| !sections.is_empty()) {
            let package = p.package(sections).map_err(err)?;
            (bytes, image) = (package.bytes, package.image);
            let end = image.as_ref().unwrap_or(&bytes).len();
            // the listing's offsets are into each section's bytes: move them to where the
            // package put that section; the lines of a section the file holds none of (bss) keep
            // what they reserve, at the file's end, where there are no bytes to read
            for (l, &sec) in listing.iter_mut().zip(&done.listing_sections) {
                l.offset = match package.placed.get(sec).copied().flatten() {
                    Some(at) => l.offset + at,
                    None => end,
                };
            }
        }
        let mut symbols: Vec<(String, i64)> =
            done.symbols.into_iter().filter(|(k, _)| !crate::parse::is_numeric_label_name(k)).collect();
        symbols.sort();
        let mut warnings = done.warnings;
        warnings.iter_mut().for_each(|d| origins.apply(d));
        Ok(Output { bytes, image, symbols, listing, warnings, files, passes: done.passes })
    }

    /// Runs passes until the symbols settle, then the final pass, with the code starting at `base`.
    fn assemble_at(
        &self,
        stmts: &[Stmt],
        files: &[String],
        predefined: &HashMap<String, i64>,
        base: i64,
    ) -> std::result::Result<Assembled, Vec<Diagnostic>> {
        let mut file_cache = HashMap::new();
        let mut prev: HashMap<String, i64> = HashMap::new();
        let mut vars: std::collections::HashSet<String> = Default::default();
        let mut labels: std::collections::HashSet<String> = Default::default();
        let mut long: std::collections::HashSet<usize> = Default::default();
        let mut pass = 1;
        loop {
            let (ctx_symbols, unknown, assigned, new_labels, new_long) = {
                let ctx = self.run_pass(stmts, &prev, &vars, &labels, &long, predefined, files, &mut file_cache, pass, false, base);
                (ctx.symbols, ctx.unknown_used, ctx.assigned, ctx.labels, ctx.long)
            };
            labels = new_labels;
            let new_vars: std::collections::HashSet<String> =
                assigned.into_iter().filter(|(_, n)| *n > 1).map(|(k, _)| k).collect();
            let stable = !unknown && ctx_symbols == prev && new_vars == vars && new_long == long;
            prev = ctx_symbols;
            vars = new_vars;
            long = new_long;
            if stable || pass >= self.max_passes {
                break;
            }
            pass += 1;
        }
        let mut ctx = self.run_pass(stmts, &prev, &vars, &labels, &long, predefined, files, &mut file_cache, pass + 1, true, base);
        let mut errors = ctx.errors;
        if errors.is_empty() && ctx.symbols != prev {
            errors.push(Diagnostic::error(Span::default(), "label addresses did not settle; check for code whose size depends on its own position"));
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        // an empty implicit section before the first `section` directive is not written (see the Amiga
        // package), so the sections after it shift down to be the hunks' indexes
        if ctx.sections.len() > 1 && ctx.sections[0].name.is_empty() && ctx.sections[0].bytes.is_empty() {
            for e in &mut ctx.listing {
                e.section = e.section.saturating_sub(1);
            }
        }
        Ok(Assembled { bytes: ctx.bytes, sections: ctx.sections, symbols: ctx.symbols, listing: ctx.listing, listing_sections: ctx.listing_sections, warnings: ctx.warnings, passes: pass + 1 })
    }

    #[allow(clippy::too_many_arguments)]
    fn run_pass<'b>(
        &self,
        stmts: &[Stmt],
        prev: &'b HashMap<String, i64>,
        vars: &'b std::collections::HashSet<String>,
        prev_labels: &'b std::collections::HashSet<String>,
        prev_long: &'b std::collections::HashSet<usize>,
        predefined: &'b HashMap<String, i64>,
        files: &'b [String],
        file_cache: &'b mut HashMap<String, Vec<u8>>,
        pass: u32,
        final_pass: bool,
        base: i64,
    ) -> Ctx<'b>
    where
        'a: 'b,
    {
        let mut ctx = Ctx {
            final_pass,
            pass,
            bytes: Vec::new(),
            pc: base,
            stmt_pc: base,
            region: None,
            region_start: base,
            logical: Vec::new(),
            symbols: HashMap::new(),
            prev,
            vars,
            assigned: HashMap::new(),
            labels: Default::default(),
            here: Vec::new(),
            prev_labels,
            predefined,
            unknown_used: false,
            scope: String::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
            listing: Vec::new(),
            listing_sections: Vec::new(),
            conds: Vec::new(),
            fs: self.fs,
            files,
            file_cache,
            big_endian: self.cpu.big_endian(),
            cpu: self.cpu,
            flags: HashMap::new(),
            pool: Vec::new(),
            base,
            sections: Vec::new(),
            section: 0,
            current_stmt: None,
            stmt_index: 0,
            long: Default::default(),
            prev_long,
        };
        self.cpu.begin(&mut ctx);
        if let Some(p) = self.platform {
            p.begin(&mut ctx);
        }
        for (index, s) in stmts.iter().enumerate() {
            if ctx.errors.len() >= MAX_ERRORS {
                break;
            }
            ctx.stmt_index = index;
            ctx.stmt_pc = ctx.pc;
            ctx.current_stmt = Some(s.clone());
            let offset = ctx.bytes.len();
            let section = ctx.section;
            let cpu = (ctx.cpu.name() != self.cpu.name()).then(|| ctx.cpu.name());
            let res = self.statement(s, &mut ctx);
            if let Err(e) = res {
                ctx.errors.push(e);
            }
            if final_pass && ctx.active() && !matches!(&s.kind, StmtKind::Label(_)) && !is_z80_bracket(&s.kind) {
                ctx.listing.push(ListingEntry { span: s.span, address: ctx.stmt_pc, offset, section, origin: s.origin, cpu, len: if ctx.section == section { ctx.bytes.len() - offset } else { 0 } });
                ctx.listing_sections.push(section);
            }
        }
        ctx.current_stmt = None;
        let end_span = stmts.last().map(|s| s.span).unwrap_or_default();
        if !ctx.conds.is_empty() {
            let e = ctx.error(end_span, "'.if' without '.endif'");
            ctx.errors.push(e);
        }
        if !ctx.logical.is_empty() {
            let e = ctx.error(end_span, "'.logical' without '.endlogical'");
            ctx.errors.push(e);
        }
        if let Err(e) = self.cpu.finish(&mut ctx, end_span) {
            ctx.errors.push(e);
        }
        if let Err(e) = ctx.finish_region(end_span) {
            ctx.errors.push(e);
        }
        if let Some(p) = self.platform {
            if let Err(e) = p.finish(&mut ctx) {
                ctx.errors.push(e);
            }
        }
        if !ctx.sections.is_empty() {
            let cur = ctx.section;
            ctx.sections[cur].bytes = std::mem::take(&mut ctx.bytes);
            ctx.sections[cur].pc = ctx.pc;
        }
        ctx
    }

    fn statement(&self, s: &Stmt, ctx: &mut Ctx) -> Result<()> {
        // conditional assembly
        if let StmtKind::Directive(name, args) = &s.kind {
            match name.as_str() {
                "if" | "ifdef" | "ifndef" => {
                    let parent_active = ctx.active();
                    let cond = if !parent_active {
                        false
                    } else {
                        self.condition(name, args, s.span, ctx)?
                    };
                    ctx.conds.push(Cond { active: parent_active && cond, taken: cond, parent_active });
                    return Ok(());
                }
                "elif" | "elseif" => {
                    let Some(top) = ctx.conds.last() else { return Err(ctx.error(s.span, "'.elif' without '.if'")) };
                    let (parent_active, taken) = (top.parent_active, top.taken);
                    let cond = if parent_active && !taken { self.condition("if", args, s.span, ctx)? } else { false };
                    let top = ctx.conds.last_mut().unwrap();
                    top.active = parent_active && cond;
                    top.taken |= cond;
                    return Ok(());
                }
                "else" => {
                    let Some(top) = ctx.conds.last_mut() else { return Err(ctx.error(s.span, "'.else' without '.if'")) };
                    top.active = top.parent_active && !top.taken;
                    top.taken = true;
                    return Ok(());
                }
                "endif" => {
                    if ctx.conds.pop().is_none() {
                        return Err(ctx.error(s.span, "'.endif' without '.if'"));
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        if !ctx.active() {
            return Ok(());
        }
        match &s.kind {
            StmtKind::Label(name) => {
                let pc = ctx.pc;
                ctx.define(name, pc, s.span, true)
            }
            StmtKind::Assign(name, op) => {
                let v = ctx.value(op)?;
                if v.known {
                    ctx.define(name, v.v, s.span, false)?;
                }
                Ok(())
            }
            StmtKind::Instruction(m, ops) => {
                if let Some(p) = self.platform {
                    p.check_instruction(m, ctx).map_err(|e| ctx.error(s.span, e))?;
                }
                ctx.cpu.encode(m, ops, s.span, ctx)
            }
            StmtKind::Directive(name, args) if name == Z80_BEGIN => self.z80_begin(args, s.span, ctx),
            StmtKind::Directive(name, _) if name == Z80_END => self.z80_end(s.span, ctx),
            StmtKind::Directive(name, args) => {
                if let Some(p) = self.platform {
                    if let Some(r) = p.directive(name, args, s.span, ctx) {
                        return r;
                    }
                }
                if let Some(r) = ctx.cpu.directive(name, args, s.span, ctx) {
                    return r;
                }
                crate::directives::core_directive(name, args, s.span, ctx)
            }
        }
    }

    /// The start of a `.z80` file: the Z80's code, at the address the platform gives it.
    fn z80_begin(&self, args: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        let address = match args.first() {
            Some(a) => {
                let v = ctx.value(a)?;
                Some(ctx.check_range(v, 0, 0xFFFF, a.span)?)
            }
            None => None,
        };
        let p = self.platform.expect("only a platform has '.z80'");
        // the CPU switches even after an error, so that the file isn't read as the main CPU's code
        let start = p.z80_start(address, ctx).map_err(|m| ctx.error(span, m));
        ctx.cpu = &Z80;
        ctx.big_endian = false;
        let (at, err) = match start {
            Ok(at) => (at, None),
            Err(e) => (0, Some(e)),
        };
        ctx.begin_logical(at);
        ctx.region_start = at;
        err.map_or(Ok(()), Err)
    }

    fn z80_end(&self, span: Span, ctx: &mut Ctx) -> Result<()> {
        let p = self.platform.expect("only a platform has '.z80'");
        ctx.cpu = p.cpu();
        ctx.big_endian = p.cpu().big_endian();
        let start = ctx.logical.last().map_or(0, |l| l.start);
        let region = ctx.finish_region(span);
        let end = ctx.pc;
        ctx.end_logical(span)?;
        region?;
        p.z80_check(start, end - start).map_err(|m| ctx.error(span, m))
    }

    fn condition(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Result<bool> {
        if args.len() != 1 {
            return Err(ctx.error(span, format!("'.{}' takes one argument", name)));
        }
        match name {
            "ifdef" | "ifndef" => {
                let Some(sym) = args[0].ident() else { return Err(ctx.error(args[0].span, "expected a symbol name")) };
                let full = ctx.full_name(sym);
                let defined = ctx.symbols.contains_key(&full) || ctx.prev.contains_key(&full) || ctx.predefined.contains_key(&full);
                Ok(defined == (name == "ifdef"))
            }
            _ => {
                let v = ctx.value(&args[0])?;
                if !v.known {
                    if ctx.final_pass {
                        return Err(ctx.error(args[0].span, "the '.if' condition must be known"));
                    }
                    return Ok(false);
                }
                Ok(v.v != 0)
            }
        }
    }
}

// Accessors used by core directives.
impl Ctx<'_> {
    pub(crate) fn set_org(&mut self, start: i64, end: Option<i64>, span: Span) -> Result<()> {
        self.finish_region(span)?;
        self.here.clear();
        if let Some(l) = self.logical.last_mut() {
            (l.real, l.address) = (l.real + (self.pc - l.address), start);
        }
        self.pc = start;
        self.stmt_pc = start;
        self.region_start = start;
        if let Some(end) = end {
            if end < start {
                return Err(self.error(span, "the .org end address is lower than the start address"));
            }
            self.region = Some((start, end));
        }
        Ok(())
    }

    /// `.logical addr`: the code that follows is assembled for `addr`, while its bytes still go
    /// where they were going (code copied elsewhere before it runs). An `.org` region around the block waits
    /// for its end, as its addresses are the real ones.
    pub(crate) fn begin_logical(&mut self, addr: i64) {
        self.here.clear();
        self.logical.push(Logical {
            real: self.pc,
            address: addr,
            start: addr,
            region: self.region.take(),
            region_start: self.region_start,
        });
        self.pc = addr;
        self.stmt_pc = addr;
    }

    /// `.endlogical`: back to the real address, past the bytes of the block, and to the region around it. A
    /// region open in the block ends with it.
    pub(crate) fn end_logical(&mut self, span: Span) -> Result<()> {
        if self.logical.is_empty() {
            return Err(self.error(span, "'.endlogical' without '.logical'"));
        }
        let inner = self.finish_region(span);
        let l = self.logical.pop().expect("a block is open");
        self.here.clear();
        self.pc = l.real + (self.pc - l.address);
        self.stmt_pc = self.pc;
        (self.region, self.region_start) = (l.region, l.region_start);
        inner
    }

    /// Whether the code being assembled is a `.z80` file's.
    pub(crate) fn in_z80(&self) -> bool {
        self.cpu.name() == Z80.name()
    }

    /// Whether a `.logical` block (or a `.z80` file) is open.
    pub(crate) fn in_logical(&self) -> bool {
        !self.logical.is_empty()
    }

    pub(crate) fn region_start(&self) -> i64 {
        self.region_start
    }

    /// Switches to the section called `name`, creating it with `kind` and `mem` if needed.
    /// The code before the first switch forms an implicit section described by `first`.
    /// When this pass looks for relocations (base != 0), every section gets its own base
    /// address, `stride` apart, so that an address shows which section it points into.
    pub(crate) fn enter_section(&mut self, name: &str, kind: &str, mem: u32, first: (&str, u32), stride: i64) {
        if self.sections.is_empty() {
            self.sections.push(Section { name: String::new(), kind: first.0.into(), mem: first.1, base: self.base, ..Default::default() });
            self.section = 0;
        }
        self.here.clear();
        let cur = self.section;
        self.sections[cur].bytes = std::mem::take(&mut self.bytes);
        self.sections[cur].pc = self.pc;
        let idx = match self.sections.iter().position(|s| !s.name.is_empty() && s.name == name) {
            Some(i) => i,
            None => {
                let k = self.sections.len() as i64;
                let base = if self.base == 0 { 0 } else { self.base + k * stride };
                self.sections.push(Section { name: name.into(), kind: kind.into(), mem, base, pc: base, ..Default::default() });
                self.sections.len() - 1
            }
        };
        self.bytes = std::mem::take(&mut self.sections[idx].bytes);
        self.pc = self.sections[idx].pc;
        self.stmt_pc = self.pc;
        self.section = idx;
    }
}
