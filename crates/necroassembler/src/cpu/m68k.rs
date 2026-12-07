//! Motorola 68000 (Mega Drive / Genesis, Amiga, Atari ST, Neo Geo).
//!
//! Motorola syntax: `MOVE.L D0,(A1)+`, `LEA table(PC),A0`, `MOVEM.L D0-D7/A0-A6,-(SP)`,
//! `MOVE.W 4(A0,D1.W),D2`, `(8,A0,D1.L)` and `%d0`-style register prefixes are also accepted.
//!
//! Size and form choices follow GNU as so that output can be compared byte for byte:
//! absolute addresses that fit in a sign-extended word use the short form (`$1000.L` forces
//! the long one), `0(An)` becomes `(An)`, `ADD`/`SUB #1..8` become `ADDQ`/`SUBQ`,
//! `MOVE.L #-128..127,Dn` becomes `MOVEQ`, and an unsized branch is short when it can be.
//!
//! As for branches on the other CPUs, a numeric branch or PC-relative operand is a target
//! address, not a raw displacement.

use super::{bad_operands, Cpu};
use crate::asm::{Ctx, Value};
use crate::diag::{Result, Span};
use crate::lexer::{Dialect, Tok, Token};
use crate::parse::{split_commas, Operand};

pub struct M68k;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Size {
    B,
    W,
    L,
}

impl Size {
    /// The usual 2-bit size field (bits 7-6).
    fn bits(self) -> u16 {
        match self {
            Size::B => 0,
            Size::W => 1,
            Size::L => 2,
        }
    }
}

/// Index register of `d8(An,Xn)`.
#[derive(Clone, Copy, Debug)]
struct Xn {
    /// 0-7 data, 8-15 address registers.
    reg: u8,
    long: bool,
}

#[derive(Clone, Debug)]
enum Ea {
    D(u8),
    A(u8),
    Ind(u8),
    Post(u8),
    Pre(u8),
    Disp(u8, Value, Span),
    Idx(u8, Value, Xn, Span),
    AbsW(Value, Span),
    AbsL(Value, Span),
    /// The value is the target address.
    PcDisp(Value, Span),
    PcIdx(Value, Xn, Span),
    /// The flag is set when the value moves with the code in relocatable output.
    Imm(Value, Span, bool),
    Sr,
    Ccr,
    Usp,
    /// A MOVEM register list with more than one register (bit 0 = D0 ... bit 15 = A7).
    List(u16),
}

// Addressing mode classes.
const DN: u16 = 1;
const AN: u16 = 2;
const IND: u16 = 4;
const POST: u16 = 8;
const PRE: u16 = 16;
const DISP: u16 = 32;
const IDX: u16 = 64;
const ABSW: u16 = 128;
const ABSL: u16 = 256;
const PCD: u16 = 512;
const PCI: u16 = 1024;
const IMM: u16 = 2048;
const ALL: u16 = 0xFFF;
const DATA: u16 = ALL & !AN;
const MEM: u16 = DATA & !DN;
const CTRL: u16 = IND | DISP | IDX | ABSW | ABSL | PCD | PCI;
const ALT: u16 = ALL & !(PCD | PCI | IMM);
const DALT: u16 = DATA & ALT;
const MALT: u16 = MEM & ALT;
const CALT: u16 = CTRL & ALT;

impl Ea {
    fn class(&self) -> u16 {
        match self {
            Ea::D(_) => DN,
            Ea::A(_) => AN,
            Ea::Ind(_) => IND,
            Ea::Post(_) => POST,
            Ea::Pre(_) => PRE,
            Ea::Disp(..) => DISP,
            Ea::Idx(..) => IDX,
            Ea::AbsW(..) => ABSW,
            Ea::AbsL(..) => ABSL,
            Ea::PcDisp(..) => PCD,
            Ea::PcIdx(..) => PCI,
            Ea::Imm(..) => IMM,
            _ => 0,
        }
    }

    fn is(&self, class: u16) -> bool {
        self.class() & class != 0
    }

    /// The 6-bit mode/register field.
    fn field(&self) -> u16 {
        match self {
            Ea::D(r) => *r as u16,
            Ea::A(r) => 0o10 | *r as u16,
            Ea::Ind(r) => 0o20 | *r as u16,
            Ea::Post(r) => 0o30 | *r as u16,
            Ea::Pre(r) => 0o40 | *r as u16,
            Ea::Disp(r, ..) => 0o50 | *r as u16,
            Ea::Idx(r, ..) => 0o60 | *r as u16,
            Ea::AbsW(..) => 0o70,
            Ea::AbsL(..) => 0o71,
            Ea::PcDisp(..) => 0o72,
            Ea::PcIdx(..) => 0o73,
            Ea::Imm(..) => 0o74,
            _ => 0,
        }
    }

    /// MOVE's destination field has register and mode swapped.
    fn move_dest_field(&self) -> u16 {
        let f = self.field();
        ((f & 7) << 3) | (f >> 3)
    }
}

fn reg_name(s: &str) -> Option<(bool, u8)> {
    let l = s.to_ascii_lowercase();
    if l == "sp" {
        return Some((true, 7));
    }
    let b = l.as_bytes();
    if b.len() == 2 && (b[0] == b'd' || b[0] == b'a') && (b'0'..=b'7').contains(&b[1]) {
        return Some((b[0] == b'a', b[1] - b'0'));
    }
    None
}

fn tok_reg(t: &Token) -> Option<(bool, u8)> {
    t.ident().and_then(reg_name)
}

fn is_ident(t: &Token, name: &str) -> bool {
    t.ident().is_some_and(|s| s.eq_ignore_ascii_case(name))
}

/// `D0`, `A1.W`, `D2.L` (index registers). One token since `.` is an identifier character.
fn index_reg(tokens: &[Token]) -> Option<Xn> {
    let [t] = tokens else { return None };
    let s = t.ident()?;
    let (name, long) = match s.len() {
        2 => (s, false),
        4 if s[2..].eq_ignore_ascii_case(".w") => (&s[..2], false),
        4 if s[2..].eq_ignore_ascii_case(".l") => (&s[..2], true),
        _ => return None,
    };
    let (a, r) = reg_name(name)?;
    Some(Xn { reg: r + if a { 8 } else { 0 }, long })
}

/// `D0-D3/A0/A5-A6`. Returns `None` if the tokens are not a register list.
fn reg_list(tokens: &[Token]) -> Option<u16> {
    let mut mask = 0u16;
    let mut i = 0;
    let bit = |t: &Token| tok_reg(t).map(|(a, r)| r + if a { 8 } else { 0 });
    loop {
        let first = bit(tokens.get(i)?)?;
        i += 1;
        let mut last = first;
        if tokens.get(i).is_some_and(|t| t.is_punct("-")) {
            last = bit(tokens.get(i + 1)?)?;
            i += 2;
            if last < first {
                return None;
            }
        }
        for r in first..=last {
            mask |= 1 << r;
        }
        match tokens.get(i) {
            None => return Some(mask),
            Some(t) if t.is_punct("/") => i += 1,
            _ => return None,
        }
    }
}

/// Removes the optional `%` before register names (`%d0`, `%sp`).
fn strip_prefixes(tokens: &[Token]) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    for (i, t) in tokens.iter().enumerate() {
        if t.is_punct("%") {
            if let Some(n) = tokens.get(i + 1) {
                let named = n.ident().is_some_and(|s| {
                    let s = s.split('.').next().unwrap_or("");
                    reg_name(s).is_some() || ["pc", "sr", "ccr", "usp", "fp"].iter().any(|r| s.eq_ignore_ascii_case(r))
                });
                if named && !n.space_before {
                    continue;
                }
            }
        }
        out.push(t.clone());
    }
    out
}

/// Inner part of a trailing `(...)` group: returns (tokens before it, tokens inside).
fn trailing_group(tokens: &[Token]) -> Option<(&[Token], &[Token])> {
    if !tokens.last()?.is_punct(")") {
        return None;
    }
    let mut depth = 0;
    for i in (0..tokens.len()).rev() {
        if let Tok::Punct(p) = tokens[i].tok {
            match p {
                ")" | "]" => depth += 1,
                "(" | "[" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((&tokens[..i], &tokens[i + 1..tokens.len() - 1]));
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn span_of(tokens: &[Token], fallback: Span) -> Span {
    match (tokens.first(), tokens.last()) {
        (Some(a), Some(b)) => a.span.to(b.span),
        _ => fallback,
    }
}

fn fits_short(v: i64) -> bool {
    (-0x8000..=0x7FFF).contains(&v) || (0xFFFF_8000..=0xFFFF_FFFF).contains(&v)
}

fn parse_ea(op: &Operand, ctx: &mut Ctx) -> Result<Ea> {
    let toks = strip_prefixes(&op.tokens);
    let t = toks.as_slice();
    let span = op.span;
    if let [one] = t {
        if let Some((a, r)) = tok_reg(one) {
            return Ok(if a { Ea::A(r) } else { Ea::D(r) });
        }
        if is_ident(one, "sr") {
            return Ok(Ea::Sr);
        }
        if is_ident(one, "ccr") {
            return Ok(Ea::Ccr);
        }
        if is_ident(one, "usp") {
            return Ok(Ea::Usp);
        }
        if is_ident(one, "pc") {
            return Err(ctx.error(span, "PC can only be used as a base register"));
        }
    }
    if t.first().is_some_and(|x| x.is_punct("#")) {
        if t.len() == 1 {
            return Err(ctx.error(span, "expected a value after '#'"));
        }
        let v = ctx.value_of(&t[1..], span)?;
        let moves = ctx.flags.get("m68k_abs_long").copied().unwrap_or(0) != 0 && ctx.mentions_label(&t[1..]);
        return Ok(Ea::Imm(v, span, moves));
    }
    // -(An)
    if t.len() == 4 && t[0].is_punct("-") && t[1].is_punct("(") && t[3].is_punct(")") {
        if let Some((true, r)) = tok_reg(&t[2]) {
            return Ok(Ea::Pre(r));
        }
    }
    // (An)+
    if t.len() == 4 && t[0].is_punct("(") && t[2].is_punct(")") && t[3].is_punct("+") {
        if let Some((true, r)) = tok_reg(&t[1]) {
            return Ok(Ea::Post(r));
        }
    }
    if t.iter().any(|x| x.is_punct("/")) || (t.len() == 3 && t[1].is_punct("-") && tok_reg(&t[0]).is_some()) {
        if let Some(mask) = reg_list(t) {
            return Ok(Ea::List(mask));
        }
    }
    if let Some((outer, inner)) = trailing_group(t) {
        let parts = split_commas(inner);
        // base register position: `d(An,Xn)` has it first, `(d,An,Xn)` second
        let (disp_tokens, base_idx): (&[Token], usize) =
            if outer.is_empty() && parts.len() >= 2 && base_reg(parts[1]).is_some() && base_reg(parts[0]).is_none() {
                (parts[0], 1)
            } else {
                (outer, 0)
            };
        if let Some(base) = parts.get(base_idx).and_then(|p| base_reg(p)) {
            let rest = &parts[base_idx + 1..];
            let xn = match rest {
                [] => None,
                [x] => Some(index_reg(x).ok_or_else(|| ctx.error(span_of(x, span), "expected an index register (Dn or An, optionally .W or .L)"))?),
                _ => return Err(ctx.error(span, "too many registers in the addressing mode")),
            };
            let dspan = span_of(disp_tokens, span);
            let disp = if disp_tokens.is_empty() { None } else { Some(ctx.value_of(disp_tokens, dspan)?) };
            return Ok(match (base, xn) {
                (Base::Pc, None) => match disp {
                    Some(d) => Ea::PcDisp(d, dspan),
                    None => return Err(ctx.error(span, "(PC) needs a target: write label(PC)")),
                },
                (Base::Pc, Some(x)) => match disp {
                    Some(d) => Ea::PcIdx(d, x, dspan),
                    None => return Err(ctx.error(span, "(PC,Xn) needs a target: write label(PC,Xn)")),
                },
                (Base::A(r), None) => match disp {
                    None => Ea::Ind(r),
                    Some(d) if d.known && d.v == 0 => Ea::Ind(r),
                    Some(d) => Ea::Disp(r, d, dspan),
                },
                (Base::A(r), Some(x)) => Ea::Idx(r, disp.unwrap_or(Value { v: 0, known: true }), x, dspan),
            });
        }
        if parts.len() > 1 || parts.first().is_some_and(|p| index_reg(p).is_some()) {
            return Err(ctx.error(span, "invalid addressing mode"));
        }
    }
    // absolute address, optionally sized: `$1000.W`, `label.L`
    let mut body = t.to_vec();
    let mut force = None;
    if let Some(last) = body.last() {
        if let Some(s) = last.ident() {
            let lower = s.to_ascii_lowercase();
            let suffix = if lower.ends_with(".w") { Some(Size::W) } else if lower.ends_with(".l") { Some(Size::L) } else { None };
            if let Some(sz) = suffix {
                force = Some(sz);
                if s.len() == 2 {
                    body.pop();
                } else {
                    let name = s[..s.len() - 2].to_string();
                    let n = body.len() - 1;
                    body[n].tok = Tok::Ident(name);
                }
            }
        }
    }
    if body.is_empty() {
        return Err(ctx.error(span, "expected an operand"));
    }
    if body.iter().any(|x| tok_reg(x).is_some()) && body.len() > 1 {
        return Err(ctx.error(span, "invalid addressing mode"));
    }
    let v = ctx.value_of(&body, span)?;
    let auto_long = ctx.flags.get("m68k_abs_long").copied().unwrap_or(0) != 0;
    let short = match force {
        Some(Size::W) => true,
        Some(_) => false,
        None => v.known && fits_short(v.v) && !auto_long,
    };
    Ok(if short { Ea::AbsW(v, span) } else { Ea::AbsL(v, span) })
}

#[derive(Clone, Copy)]
enum Base {
    A(u8),
    Pc,
}

fn base_reg(tokens: &[Token]) -> Option<Base> {
    let [t] = tokens else { return None };
    if is_ident(t, "pc") {
        return Some(Base::Pc);
    }
    match tok_reg(t) {
        Some((true, r)) => Some(Base::A(r)),
        _ => None,
    }
}

/// Splits `MOVE.L` into `MOVE` and `L`.
fn split_mnemonic(m: &str) -> (&str, Option<char>) {
    if let Some(dot) = m.rfind('.') {
        let suffix = &m[dot + 1..];
        if suffix.len() == 1 {
            return (&m[..dot], suffix.chars().next());
        }
    }
    (m, None)
}

fn cond(s: &str) -> Option<u16> {
    Some(match s {
        "T" => 0,
        "F" => 1,
        "HI" => 2,
        "LS" => 3,
        "CC" | "HS" => 4,
        "CS" | "LO" => 5,
        "NE" => 6,
        "EQ" => 7,
        "VC" => 8,
        "VS" => 9,
        "PL" => 10,
        "MI" => 11,
        "GE" => 12,
        "LT" => 13,
        "GT" => 14,
        "LE" => 15,
        _ => return None,
    })
}

const CONDS: [&str; 18] = ["T", "F", "HI", "LS", "CC", "HS", "CS", "LO", "NE", "EQ", "VC", "VS", "PL", "MI", "GE", "LT", "GT", "LE"];

struct Insn<'a, 'c> {
    ctx: &'a mut Ctx<'c>,
    mnemonic: &'a str,
    span: Span,
}

impl Insn<'_, '_> {
    fn bad(&self) -> crate::diag::Diagnostic {
        bad_operands(self.ctx, self.mnemonic, self.span)
    }

    fn size(&self, suffix: Option<char>, default: Size, allowed: &[Size]) -> Result<Size> {
        let s = match suffix {
            None => default,
            Some('B') => Size::B,
            Some('W') => Size::W,
            Some('L') => Size::L,
            Some(c) => return Err(self.ctx.error(self.span, format!("invalid size .{} for {}", c, self.mnemonic))),
        };
        if !allowed.contains(&s) {
            return Err(self.ctx.error(self.span, format!("{} cannot be used with size .{:?}", self.mnemonic, s)));
        }
        Ok(s)
    }

    fn want(&self, ea: &Ea, class: u16) -> Result<()> {
        if ea.is(class) {
            Ok(())
        } else {
            Err(self.bad())
        }
    }

    fn no_byte_an(&self, ea: &Ea, size: Size) -> Result<()> {
        if size == Size::B && matches!(ea, Ea::A(_)) {
            return Err(self.ctx.error(self.span, "byte size cannot be used with an address register"));
        }
        Ok(())
    }

    fn op(&mut self, w: u16) {
        self.ctx.emit_u16(w);
    }

    fn imm(&mut self, v: Value, span: Span, size: Size) -> Result<()> {
        match size {
            Size::B => {
                let b = self.ctx.byte(v, span)?;
                self.ctx.emit_u16(b as u16);
            }
            Size::W => {
                let w = self.ctx.word(v, span)?;
                self.ctx.emit_u16(w);
            }
            Size::L => {
                let l = self.ctx.check_range(v, -(1 << 31), (1 << 32) - 1, span)?;
                self.ctx.emit_u32(l as u32);
            }
        }
        Ok(())
    }

    fn index_word(&mut self, x: Xn, d: i64, span: Span) -> Result<()> {
        if self.ctx.final_pass && !(-128..=127).contains(&d) {
            return Err(self.ctx.error(span, format!("displacement {} is out of range (-128..127)", d)));
        }
        let w = ((x.reg as u16) << 12) | if x.long { 0x800 } else { 0 } | (d as u8 as u16);
        self.ctx.emit_u16(w);
        Ok(())
    }

    /// Extension words of an effective address. `size` is the operand size (for immediates).
    fn ext(&mut self, ea: &Ea, size: Size) -> Result<()> {
        match ea {
            Ea::Disp(_, d, s) => {
                let v = self.ctx.check_range(*d, -0x8000, 0x7FFF, *s)?;
                self.ctx.emit_u16(v as u16);
            }
            Ea::Idx(_, d, x, s) => self.index_word(*x, d.v, *s)?,
            Ea::AbsW(v, s) => {
                if self.ctx.final_pass && !fits_short(v.v) {
                    return Err(self.ctx.error(*s, format!("address ${:X} does not fit in a short absolute address", v.v)));
                }
                self.ctx.emit_u16(v.v as u16);
            }
            Ea::AbsL(v, s) => {
                let l = self.ctx.check_range(*v, -(1 << 31), (1 << 32) - 1, *s)?;
                self.ctx.emit_u32(l as u32);
            }
            Ea::PcDisp(t, s) => {
                let d = t.v - self.ctx.cursor();
                if self.ctx.final_pass && !(-0x8000..=0x7FFF).contains(&d) {
                    return Err(self.ctx.error(*s, format!("PC-relative target out of range ({} bytes away, limit is -32768..32767)", d)));
                }
                self.ctx.emit_u16(d as u16);
            }
            Ea::PcIdx(t, x, s) => {
                let d = t.v - self.ctx.cursor();
                self.index_word(*x, d, *s)?;
            }
            Ea::Imm(v, s, _) => self.imm(*v, *s, size)?,
            _ => {}
        }
        Ok(())
    }

    /// One-word opcode with one effective address.
    fn single(&mut self, opcode: u16, ea: &Ea, size: Size) -> Result<()> {
        self.op(opcode | ea.field());
        self.ext(ea, size)
    }

    fn quick(&self, v: &Value, span: Span, min: i64, max: i64) -> Result<i64> {
        self.ctx.check_range(*v, min, max, span)
    }
}

/// An immediate value; `fixed` is false when it moves with the code (no size optimization then).
fn imm_value(ea: &Ea) -> Option<(Value, Span, bool)> {
    match ea {
        Ea::Imm(v, s, moves) => Some((*v, *s, !moves)),
        _ => None,
    }
}

impl Cpu for M68k {
    fn name(&self) -> &'static str {
        "68000"
    }

    fn description(&self) -> &'static str {
        "Motorola 68000 (Mega Drive / Genesis, Amiga, Atari ST, Neo Geo)"
    }

    fn dialect(&self) -> Dialect {
        Dialect { motorola: true, ..Dialect::default() }
    }

    fn big_endian(&self) -> bool {
        true
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        match name {
            "even" => Some((|| {
                if !args.is_empty() {
                    return Err(ctx.error(span, "even takes no arguments"));
                }
                if ctx.cursor() & 1 != 0 {
                    ctx.emit_u8(0);
                }
                Ok(())
            })()),
            "ds.b" | "ds.w" | "ds.l" | "dcb.b" | "dcb.w" | "dcb.l" => Some(data_block(name, args, span, ctx)),
            "cnop" => Some(cnop(args, span, ctx)),
            // a single flat image: sections and linker symbols have nothing to do
            "section" | "xdef" | "xref" | "public" | "opt" | "idnt" | "ttl" | "list" | "nolist" | "page" | "spc" | "machine"
            | "mc68000" | "output" => Some(Ok(())),
            _ => None,
        }
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        // Motorola-style data lines without a leading dot
        match mnemonic {
            "DC.B" | "DC.W" | "DC.L" | "DS.B" | "DS.W" | "DS.L" | "DCB.B" | "DCB.W" | "DCB.L" | "EVEN" => {
                let name = mnemonic.to_ascii_lowercase();
                if let Some(r) = self.directive(&name, ops, span, ctx) {
                    return r;
                }
                return crate::directives::core_directive(&name, ops, span, ctx);
            }
            _ => {}
        }
        if ctx.final_pass && ctx.cursor() & 1 != 0 {
            return Err(ctx.error(span, "instruction at an odd address (add .even before it)"));
        }
        let (base, suffix) = split_mnemonic(mnemonic);
        let mut eas = Vec::with_capacity(ops.len());
        for o in ops {
            eas.push(parse_ea(o, ctx)?);
        }
        let mut i = Insn { ctx, mnemonic, span };
        encode(&mut i, base, suffix, &eas)
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        all_mnemonics().clone()
    }
}

fn all_mnemonics() -> &'static Vec<&'static str> {
    static LIST: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let mut v: Vec<&'static str> = vec![
            "ABCD", "ADD", "ADDA", "ADDI", "ADDQ", "ADDX", "AND", "ANDI", "ASL", "ASR", "BCHG", "BCLR", "BRA", "BSET", "BSR", "BTST",
            "CHK", "CLR", "CMP", "CMPA", "CMPI", "CMPM", "DBRA", "DIVS", "DIVU", "EOR", "EORI", "EXG", "EXT", "ILLEGAL", "JMP", "JSR",
            "LEA", "LINK", "LSL", "LSR", "MOVE", "MOVEA", "MOVEM", "MOVEP", "MOVEQ", "MULS", "MULU", "NBCD", "NEG", "NEGX", "NOP",
            "NOT", "OR", "ORI", "PEA", "RESET", "ROL", "ROR", "ROXL", "ROXR", "RTE", "RTR", "RTS", "SBCD", "STOP", "SUB", "SUBA",
            "SUBI", "SUBQ", "SUBX", "SWAP", "TAS", "TRAP", "TRAPV", "TST", "UNLK", "DC", "DS", "DCB", "EVEN",
        ];
        for c in CONDS {
            for prefix in ["B", "DB", "S"] {
                if prefix == "B" && (c == "T" || c == "F") {
                    continue;
                }
                v.push(Box::leak(format!("{}{}", prefix, c).into_boxed_str()));
            }
        }
        v
    })
}

/// `cnop offset,alignment`: pads with zeros up to the next address that is `offset` past a
/// multiple of `alignment`.
fn cnop(args: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    let [off, align] = args else { return Err(ctx.error(span, "cnop expects an offset and an alignment")) };
    let off = ctx.value(off)?.v;
    let a = ctx.value(align)?;
    if a.v <= 0 {
        return Err(ctx.error(align.span, "the alignment must be positive"));
    }
    let pad = (off - ctx.cursor()).rem_euclid(a.v);
    ctx.emit(&vec![0; pad as usize]);
    Ok(())
}

/// `ds.w 4` (4 zero words) and `dcb.w 4,$FFFF` (4 copies of a value).
fn data_block(name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    let unit: usize = match name.as_bytes()[name.len() - 1] {
        b'b' => 1,
        b'w' => 2,
        _ => 4,
    };
    let fill = name.starts_with("dcb");
    if args.is_empty() || args.len() > if fill { 2 } else { 1 } {
        return Err(ctx.error(span, format!("{} expects a count{}", name, if fill { " and a value" } else { "" })));
    }
    let n = ctx.value(&args[0])?;
    if !n.known && ctx.final_pass || n.v < 0 {
        return Err(ctx.error(args[0].span, "the count must be a known, non-negative value"));
    }
    let v = match args.get(1) {
        Some(a) => ctx.value(a)?.v,
        None => 0,
    };
    let bytes: Vec<u8> = match unit {
        1 => vec![v as u8],
        2 => (v as u16).to_be_bytes().to_vec(),
        _ => (v as u32).to_be_bytes().to_vec(),
    };
    for _ in 0..n.v {
        ctx.emit(&bytes);
    }
    Ok(())
}

const ALL_SIZES: &[Size] = &[Size::B, Size::W, Size::L];
const WL: &[Size] = &[Size::W, Size::L];

fn encode(i: &mut Insn, base: &str, suffix: Option<char>, ops: &[Ea]) -> Result<()> {
    // branches first: they take .S
    if let Some(r) = branch(i, base, suffix, ops) {
        return r;
    }
    if suffix == Some('S') {
        return Err(i.ctx.error(i.span, format!("invalid size .S for {}", i.mnemonic)));
    }
    match (base, ops) {
        ("NOP", []) => no_size(i, suffix, 0x4E71),
        ("RTS", []) => no_size(i, suffix, 0x4E75),
        ("RTE", []) => no_size(i, suffix, 0x4E73),
        ("RTR", []) => no_size(i, suffix, 0x4E77),
        ("RESET", []) => no_size(i, suffix, 0x4E70),
        ("TRAPV", []) => no_size(i, suffix, 0x4E76),
        ("ILLEGAL", []) => no_size(i, suffix, 0x4AFC),
        ("STOP", [Ea::Imm(v, s, _)]) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.op(0x4E72);
            i.imm(*v, *s, Size::W)
        }
        ("TRAP", [Ea::Imm(v, s, _)]) => {
            no_suffix(i, suffix)?;
            let n = i.quick(v, *s, 0, 15)?;
            i.op(0x4E40 | n as u16);
            Ok(())
        }
        ("SWAP", [Ea::D(r)]) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.op(0x4840 | *r as u16);
            Ok(())
        }
        ("EXT", [Ea::D(r)]) => {
            let s = i.size(suffix, Size::W, WL)?;
            i.op(if s == Size::W { 0x4880 } else { 0x48C0 } | *r as u16);
            Ok(())
        }
        ("UNLK", [Ea::A(r)]) => {
            no_suffix(i, suffix)?;
            i.op(0x4E58 | *r as u16);
            Ok(())
        }
        ("LINK", [Ea::A(r), Ea::Imm(v, s, _)]) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.op(0x4E50 | *r as u16);
            let d = i.ctx.check_range(*v, -0x8000, 0x7FFF, *s)?;
            i.ctx.emit_u16(d as u16);
            Ok(())
        }
        ("EXG", [a, b]) => {
            i.size(suffix, Size::L, &[Size::L])?;
            let w = match (a, b) {
                (Ea::D(x), Ea::D(y)) => 0xC140 | (*x as u16) << 9 | *y as u16,
                (Ea::A(x), Ea::A(y)) => 0xC148 | (*x as u16) << 9 | *y as u16,
                (Ea::D(x), Ea::A(y)) | (Ea::A(y), Ea::D(x)) => 0xC188 | (*x as u16) << 9 | *y as u16,
                _ => return Err(i.bad()),
            };
            i.op(w);
            Ok(())
        }
        ("NEGX" | "CLR" | "NEG" | "NOT" | "TST", [ea]) => {
            let s = i.size(suffix, Size::W, ALL_SIZES)?;
            i.want(ea, DALT)?;
            let opc = match base {
                "NEGX" => 0x4000,
                "CLR" => 0x4200,
                "NEG" => 0x4400,
                "NOT" => 0x4600,
                _ => 0x4A00,
            };
            i.single(opc | s.bits() << 6, ea, s)
        }
        ("NBCD" | "TAS", [ea]) => {
            i.size(suffix, Size::B, &[Size::B])?;
            i.want(ea, DALT)?;
            i.single(if base == "NBCD" { 0x4800 } else { 0x4AC0 }, ea, Size::B)
        }
        ("PEA", [ea]) => {
            i.size(suffix, Size::L, &[Size::L])?;
            i.want(ea, CTRL)?;
            i.single(0x4840, ea, Size::L)
        }
        ("JMP" | "JSR", [ea]) => {
            i.size(suffix, Size::L, &[Size::L])?;
            i.want(ea, CTRL)?;
            i.single(if base == "JMP" { 0x4EC0 } else { 0x4E80 }, ea, Size::L)
        }
        ("LEA", [ea, Ea::A(r)]) => {
            i.size(suffix, Size::L, &[Size::L])?;
            i.want(ea, CTRL)?;
            i.single(0x41C0 | (*r as u16) << 9, ea, Size::L)
        }
        ("CHK", [ea, Ea::D(r)]) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.want(ea, DATA)?;
            i.single(0x4180 | (*r as u16) << 9, ea, Size::W)
        }
        ("MULU" | "MULS" | "DIVU" | "DIVS", [ea, Ea::D(r)]) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.want(ea, DATA)?;
            let opc = match base {
                "MULU" => 0xC0C0,
                "MULS" => 0xC1C0,
                "DIVU" => 0x80C0,
                _ => 0x81C0,
            };
            i.single(opc | (*r as u16) << 9, ea, Size::W)
        }
        ("ABCD" | "SBCD" | "ADDX" | "SUBX", [a, b]) => {
            let s = if base.ends_with('X') { i.size(suffix, Size::W, ALL_SIZES)? } else { i.size(suffix, Size::B, &[Size::B])? };
            let opc: u16 = match base {
                "ABCD" => 0xC100,
                "SBCD" => 0x8100,
                "ADDX" => 0xD100 | s.bits() << 6,
                _ => 0x9100 | s.bits() << 6,
            };
            let w = match (a, b) {
                (Ea::D(y), Ea::D(x)) => opc | (*x as u16) << 9 | *y as u16,
                (Ea::Pre(y), Ea::Pre(x)) => opc | 8 | (*x as u16) << 9 | *y as u16,
                _ => return Err(i.bad()),
            };
            i.op(w);
            Ok(())
        }
        ("CMPM", [Ea::Post(y), Ea::Post(x)]) => {
            let s = i.size(suffix, Size::W, ALL_SIZES)?;
            i.op(0xB108 | (*x as u16) << 9 | s.bits() << 6 | *y as u16);
            Ok(())
        }
        ("ORI" | "ANDI" | "SUBI" | "ADDI" | "EORI" | "CMPI", [Ea::Imm(v, s, _), dst]) => imm_form(i, base, suffix, *v, *s, dst),
        ("ADDQ" | "SUBQ", [Ea::Imm(v, s, _), dst]) => {
            let sz = i.size(suffix, Size::W, ALL_SIZES)?;
            quick_form(i, base == "SUBQ", sz, *v, *s, dst)
        }
        ("ADDA" | "SUBA" | "CMPA", [src, Ea::A(r)]) => {
            let s = i.size(suffix, Size::W, WL)?;
            addr_form(i, &base[..base.len() - 1], s, src, *r)
        }
        ("ADD" | "SUB" | "AND" | "OR" | "EOR" | "CMP", [src, dst]) => arith(i, base, suffix, src, dst),
        ("MOVE", [src, dst]) => mov(i, suffix, src, dst),
        ("MOVEA", [src, Ea::A(r)]) => {
            let s = i.size(suffix, Size::W, WL)?;
            i.want(src, ALL)?;
            i.op(if s == Size::W { 0x3040 } else { 0x2040 } | (*r as u16) << 9 | src.field());
            i.ext(src, s)
        }
        ("MOVEQ", [Ea::Imm(v, s, _), Ea::D(r)]) => {
            i.size(suffix, Size::L, &[Size::L])?;
            let n = i.quick(v, *s, -128, 127)?;
            i.op(0x7000 | (*r as u16) << 9 | (n as u8 as u16));
            Ok(())
        }
        ("MOVEM", [src, dst]) => movem(i, suffix, src, dst),
        ("MOVEP", [src, dst]) => movep(i, suffix, src, dst),
        ("BTST" | "BCHG" | "BCLR" | "BSET", [src, dst]) => bitop(i, base, suffix, src, dst),
        ("ASL" | "ASR" | "LSL" | "LSR" | "ROL" | "ROR" | "ROXL" | "ROXR", _) => shift(i, base, suffix, ops),
        _ => {
            if base.len() >= 2 && base.starts_with('S') && cond(&base[1..]).is_some() {
                if let [ea] = ops {
                    i.size(suffix, Size::B, &[Size::B])?;
                    i.want(ea, DALT)?;
                    return i.single(0x50C0 | cond(&base[1..]).unwrap() << 8, ea, Size::B);
                }
                return Err(i.bad());
            }
            if is_known(base) {
                Err(i.bad())
            } else {
                Err(i.ctx.error(i.span, format!("unknown instruction '{}'", i.mnemonic)))
            }
        }
    }
}

fn is_known(base: &str) -> bool {
    all_mnemonics().contains(&base)
}

fn no_suffix(i: &Insn, suffix: Option<char>) -> Result<()> {
    match suffix {
        None => Ok(()),
        Some(c) => Err(i.ctx.error(i.span, format!("{} takes no size (.{})", i.mnemonic, c))),
    }
}

fn no_size(i: &mut Insn, suffix: Option<char>, w: u16) -> Result<()> {
    no_suffix(i, suffix)?;
    i.op(w);
    Ok(())
}

/// ORI/ANDI/SUBI/ADDI/EORI/CMPI, including the CCR and SR forms.
fn imm_form(i: &mut Insn, base: &str, suffix: Option<char>, v: Value, vs: Span, dst: &Ea) -> Result<()> {
    let opc: u16 = match base {
        "ORI" => 0x0000,
        "ANDI" => 0x0200,
        "SUBI" => 0x0400,
        "ADDI" => 0x0600,
        "EORI" => 0x0A00,
        _ => 0x0C00,
    };
    match dst {
        Ea::Ccr | Ea::Sr if matches!(base, "ORI" | "ANDI" | "EORI") => {
            let ccr = matches!(dst, Ea::Ccr);
            i.size(suffix, if ccr { Size::B } else { Size::W }, if ccr { &[Size::B] } else { &[Size::W] })?;
            i.op(opc | if ccr { 0x3C } else { 0x7C });
            i.imm(v, vs, if ccr { Size::B } else { Size::W })
        }
        _ => {
            let s = i.size(suffix, Size::W, ALL_SIZES)?;
            i.want(dst, DALT)?;
            i.op(opc | s.bits() << 6 | dst.field());
            i.imm(v, vs, s)?;
            i.ext(dst, s)
        }
    }
}

fn quick_form(i: &mut Insn, sub: bool, s: Size, v: Value, vs: Span, dst: &Ea) -> Result<()> {
    i.want(dst, ALT)?;
    i.no_byte_an(dst, s)?;
    let n = i.quick(&v, vs, 1, 8)?;
    i.op(0x5000 | if sub { 0x100 } else { 0 } | ((n & 7) as u16) << 9 | s.bits() << 6 | dst.field());
    i.ext(dst, s)
}

/// ADDA/SUBA/CMPA. `kind` is ADD, SUB or CMP.
fn addr_form(i: &mut Insn, kind: &str, s: Size, src: &Ea, r: u8) -> Result<()> {
    i.want(src, ALL)?;
    let opc: u16 = match kind {
        "ADD" => 0xD0C0,
        "SUB" => 0x90C0,
        _ => 0xB0C0,
    };
    i.op(opc | if s == Size::L { 0x100 } else { 0 } | (r as u16) << 9 | src.field());
    i.ext(src, s)
}

fn arith(i: &mut Insn, base: &str, suffix: Option<char>, src: &Ea, dst: &Ea) -> Result<()> {
    // immediate source: the I/Q/A forms
    if let Some((v, vs, fixed)) = imm_value(src) {
        match base {
            "ADD" | "SUB" => {
                let s = i.size(suffix, Size::W, ALL_SIZES)?;
                if fixed && v.known && (1..=8).contains(&v.v) && dst.is(ALT) {
                    return quick_form(i, base == "SUB", s, v, vs, dst);
                }
                if let Ea::A(r) = dst {
                    if s == Size::B {
                        return Err(i.ctx.error(i.span, "byte size cannot be used with an address register"));
                    }
                    return addr_form(i, base, s, src, *r);
                }
                return imm_form(i, if base == "ADD" { "ADDI" } else { "SUBI" }, suffix, v, vs, dst);
            }
            "CMP" => {
                if let Ea::A(r) = dst {
                    let s = i.size(suffix, Size::W, WL)?;
                    return addr_form(i, "CMP", s, src, *r);
                }
                return imm_form(i, "CMPI", suffix, v, vs, dst);
            }
            _ => {
                let name = match base {
                    "AND" => "ANDI",
                    "OR" => "ORI",
                    _ => "EORI",
                };
                if matches!(dst, Ea::D(_) | Ea::Ccr | Ea::Sr) || dst.is(MALT) {
                    return imm_form(i, name, suffix, v, vs, dst);
                }
                return Err(i.bad());
            }
        }
    }
    if base == "CMP" {
        if let (Ea::Post(_), Ea::Post(_)) = (src, dst) {
            let s = i.size(suffix, Size::W, ALL_SIZES)?;
            let (Ea::Post(y), Ea::Post(x)) = (src, dst) else { unreachable!() };
            i.op(0xB108 | (*x as u16) << 9 | s.bits() << 6 | *y as u16);
            return Ok(());
        }
    }
    if let Ea::A(r) = dst {
        if matches!(base, "ADD" | "SUB" | "CMP") {
            let s = i.size(suffix, Size::W, WL)?;
            return addr_form(i, base, s, src, *r);
        }
        return Err(i.bad());
    }
    let s = i.size(suffix, Size::W, ALL_SIZES)?;
    let opc: u16 = match base {
        "OR" => 0x8000,
        "SUB" => 0x9000,
        "CMP" => 0xB000,
        "EOR" => 0xB100,
        "AND" => 0xC000,
        _ => 0xD000,
    };
    if base == "EOR" {
        // only Dn -> <ea>
        let Ea::D(r) = src else { return Err(i.bad()) };
        i.want(dst, DALT)?;
        i.op(opc | (*r as u16) << 9 | s.bits() << 6 | dst.field());
        return i.ext(dst, s);
    }
    if let Ea::D(r) = dst {
        // <ea> -> Dn
        let class = if matches!(base, "OR" | "AND") { DATA } else { ALL };
        i.want(src, class)?;
        i.no_byte_an(src, s)?;
        i.op(opc | (*r as u16) << 9 | s.bits() << 6 | src.field());
        return i.ext(src, s);
    }
    // Dn -> <ea>
    if base == "CMP" {
        return Err(i.bad());
    }
    let Ea::D(r) = src else { return Err(i.bad()) };
    i.want(dst, MALT)?;
    i.op(opc | 0x100 | (*r as u16) << 9 | s.bits() << 6 | dst.field());
    i.ext(dst, s)
}

fn mov(i: &mut Insn, suffix: Option<char>, src: &Ea, dst: &Ea) -> Result<()> {
    match (src, dst) {
        (_, Ea::Ccr) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.want(src, DATA)?;
            return i.single(0x44C0, src, Size::W);
        }
        (_, Ea::Sr) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.want(src, DATA)?;
            return i.single(0x46C0, src, Size::W);
        }
        (Ea::Sr, _) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.want(dst, DALT)?;
            return i.single(0x40C0, dst, Size::W);
        }
        (Ea::Ccr, _) => return Err(i.ctx.error(i.span, "MOVE from CCR needs a 68010 or later")),
        (Ea::Usp, Ea::A(r)) => {
            i.size(suffix, Size::L, &[Size::L])?;
            i.op(0x4E68 | *r as u16);
            return Ok(());
        }
        (Ea::A(r), Ea::Usp) => {
            i.size(suffix, Size::L, &[Size::L])?;
            i.op(0x4E60 | *r as u16);
            return Ok(());
        }
        (_, Ea::A(r)) => {
            let s = i.size(suffix, Size::W, WL)?;
            i.want(src, ALL)?;
            i.op(if s == Size::W { 0x3040 } else { 0x2040 } | (*r as u16) << 9 | src.field());
            return i.ext(src, s);
        }
        _ => {}
    }
    let s = i.size(suffix, Size::W, ALL_SIZES)?;
    if let (Ea::Imm(v, _, false), Ea::D(r)) = (src, dst) {
        if s == Size::L && v.known && (-128..=127).contains(&v.v) {
            i.op(0x7000 | (*r as u16) << 9 | (v.v as u8 as u16));
            return Ok(());
        }
    }
    i.want(src, ALL)?;
    i.want(dst, DALT)?;
    i.no_byte_an(src, s)?;
    let code: u16 = match s {
        Size::B => 0x1000,
        Size::W => 0x3000,
        Size::L => 0x2000,
    };
    i.op(code | dst.move_dest_field() << 6 | src.field());
    i.ext(src, s)?;
    i.ext(dst, s)
}

fn single_reg_mask(ea: &Ea) -> Option<u16> {
    match ea {
        Ea::List(m) => Some(*m),
        Ea::D(r) => Some(1 << r),
        Ea::A(r) => Some(1 << (r + 8)),
        _ => None,
    }
}

fn movem(i: &mut Insn, suffix: Option<char>, src: &Ea, dst: &Ea) -> Result<()> {
    let s = i.size(suffix, Size::W, WL)?;
    let szbit = if s == Size::L { 0x40 } else { 0 };
    if let Some(mask) = single_reg_mask(src) {
        if dst.is(CALT | PRE) {
            let mask = if matches!(dst, Ea::Pre(_)) { mask.reverse_bits() } else { mask };
            i.op(0x4880 | szbit | dst.field());
            i.op(mask);
            return i.ext(dst, s);
        }
    }
    if let Some(mask) = single_reg_mask(dst) {
        if src.is(CTRL | POST) {
            i.op(0x4C80 | szbit | src.field());
            i.op(mask);
            return i.ext(src, s);
        }
    }
    Err(i.bad())
}

fn movep(i: &mut Insn, suffix: Option<char>, src: &Ea, dst: &Ea) -> Result<()> {
    let s = i.size(suffix, Size::W, WL)?;
    let mem = |e: &Ea| match e {
        Ea::Ind(a) => Some((*a, Value { v: 0, known: true }, Span::default())),
        Ea::Disp(a, d, sp) => Some((*a, *d, *sp)),
        _ => None,
    };
    let (opmode, d, (a, disp, dspan)) = match (src, dst) {
        (Ea::D(d), m) if mem(m).is_some() => (if s == Size::W { 6 } else { 7 }, *d, mem(m).unwrap()),
        (m, Ea::D(d)) if mem(m).is_some() => (if s == Size::W { 4 } else { 5 }, *d, mem(m).unwrap()),
        _ => return Err(i.bad()),
    };
    i.op(0x0008 | (d as u16) << 9 | opmode << 6 | a as u16);
    let v = i.ctx.check_range(disp, -0x8000, 0x7FFF, dspan)?;
    i.ctx.emit_u16(v as u16);
    Ok(())
}

fn bitop(i: &mut Insn, base: &str, suffix: Option<char>, src: &Ea, dst: &Ea) -> Result<()> {
    let t: u16 = match base {
        "BTST" => 0,
        "BCHG" => 1,
        "BCLR" => 2,
        _ => 3,
    };
    let reg = matches!(dst, Ea::D(_));
    if reg {
        i.size(suffix, Size::L, &[Size::L])?;
    } else {
        i.size(suffix, Size::B, &[Size::B])?;
    }
    match src {
        Ea::D(r) => {
            i.want(dst, if t == 0 { DATA } else { DALT })?;
            i.op(0x0100 | (*r as u16) << 9 | t << 6 | dst.field());
            i.ext(dst, Size::B)
        }
        Ea::Imm(v, s, _) => {
            i.want(dst, if t == 0 { DATA & !IMM } else { DALT })?;
            let n = i.quick(v, *s, 0, if reg { 31 } else { 7 })?;
            i.op(0x0800 | t << 6 | dst.field());
            i.ctx.emit_u16(n as u16);
            i.ext(dst, Size::B)
        }
        _ => Err(i.bad()),
    }
}

fn shift(i: &mut Insn, base: &str, suffix: Option<char>, ops: &[Ea]) -> Result<()> {
    let (kind, rest) = if let Some(r) = base.strip_prefix("ROX") {
        (2u16, r)
    } else if let Some(r) = base.strip_prefix("RO") {
        (3, r)
    } else if let Some(r) = base.strip_prefix("LS") {
        (1, r)
    } else {
        (0, &base[2..])
    };
    let left: u16 = if rest == "L" { 1 } else { 0 };
    match ops {
        [ea] if !matches!(ea, Ea::D(_)) => {
            i.size(suffix, Size::W, &[Size::W])?;
            i.want(ea, MALT)?;
            i.single(0xE0C0 | kind << 9 | left << 8, ea, Size::W)
        }
        [Ea::D(r)] => {
            let s = i.size(suffix, Size::W, ALL_SIZES)?;
            i.op(0xE000 | 1 << 9 | left << 8 | s.bits() << 6 | kind << 3 | *r as u16);
            Ok(())
        }
        [Ea::Imm(v, vs, _), Ea::D(r)] => {
            let s = i.size(suffix, Size::W, ALL_SIZES)?;
            let n = i.quick(v, *vs, 1, 8)?;
            i.op(0xE000 | ((n & 7) as u16) << 9 | left << 8 | s.bits() << 6 | kind << 3 | *r as u16);
            Ok(())
        }
        [Ea::D(c), Ea::D(r)] => {
            let s = i.size(suffix, Size::W, ALL_SIZES)?;
            i.op(0xE020 | (*c as u16) << 9 | left << 8 | s.bits() << 6 | kind << 3 | *r as u16);
            Ok(())
        }
        _ => Err(i.bad()),
    }
}

/// Bcc, BRA, BSR and DBcc. Returns `None` if the mnemonic is not a branch.
fn branch(i: &mut Insn, base: &str, suffix: Option<char>, ops: &[Ea]) -> Option<Result<()>> {
    if let Some(c) = base.strip_prefix("DB") {
        let cc = if c == "RA" { 1 } else { cond(c)? };
        return Some((|| {
            no_suffix_or_w(i, suffix)?;
            let [Ea::D(r), target] = ops else { return Err(i.bad()) };
            let (t, ts) = target_of(i, target)?;
            i.op(0x50C8 | cc << 8 | *r as u16);
            let d = t.v - i.ctx.cursor();
            word_disp(i, d, ts, t)
        })());
    }
    let cc = match base {
        "BRA" => 0,
        "BSR" => 1,
        _ => match base.strip_prefix('B').and_then(cond) {
            Some(c) if c >= 2 => c,
            _ => return None,
        },
    };
    Some((|| {
        let [target] = ops else { return Err(i.bad()) };
        let (t, ts) = target_of(i, target)?;
        let pc = i.ctx.cursor() + 2;
        let d = t.v - pc;
        let short = match suffix {
            Some('S') | Some('B') => true,
            Some('W') => false,
            None => t.known && (-128..=127).contains(&d) && !i.ctx.keep_long(d == 0),
            Some(c) => return Err(i.ctx.error(i.span, format!("invalid size .{} for {} (the 68000 has .S and .W branches)", c, i.mnemonic))),
        };
        let opc = 0x6000 | cc << 8;
        if short {
            if i.ctx.final_pass && d == 0 {
                return Err(i.ctx.error(ts, "a short branch cannot jump to the next instruction (use .W)"));
            }
            let b = i.ctx.rel8(t, pc, ts)?;
            i.op(opc | b as u16);
            check_even(i, t, ts)
        } else {
            i.op(opc);
            word_disp(i, d, ts, t)
        }
    })())
}

fn no_suffix_or_w(i: &Insn, suffix: Option<char>) -> Result<()> {
    match suffix {
        None | Some('W') => Ok(()),
        Some(c) => Err(i.ctx.error(i.span, format!("invalid size .{} for {}", c, i.mnemonic))),
    }
}

fn target_of(i: &Insn, ea: &Ea) -> Result<(Value, Span)> {
    match ea {
        Ea::AbsW(v, s) | Ea::AbsL(v, s) => Ok((*v, *s)),
        _ => Err(i.ctx.error(i.span, format!("{} needs a target address", i.mnemonic))),
    }
}

fn word_disp(i: &mut Insn, d: i64, ts: Span, t: Value) -> Result<()> {
    if i.ctx.final_pass && !(-0x8000..=0x7FFF).contains(&d) {
        return Err(i.ctx.error(ts, format!("branch target out of range ({} bytes away, limit is -32768..32767)", d)));
    }
    i.ctx.emit_u16(d as u16);
    check_even(i, t, ts)
}

fn check_even(i: &Insn, t: Value, ts: Span) -> Result<()> {
    if i.ctx.final_pass && t.v & 1 != 0 {
        return Err(i.ctx.error(ts, "branch target is at an odd address"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::assemble_str;
    use crate::source::NoFs;

    fn asm(src: &str) -> Vec<u8> {
        match assemble_str(src, "68000", &NoFs) {
            Ok(b) => b.bytes,
            Err(e) => panic!("{}: {}", src, e.render()),
        }
    }

    fn hex(src: &str) -> String {
        asm(src).iter().map(|b| format!("{:02x}", b)).collect()
    }

    #[test]
    fn branch_to_the_next_instruction_settles_on_the_word_form() {
        assert_eq!(hex(" nop\n bra next\nnext rts"), "4e71600000024e75");
        // a short skip over one instruction stays short
        assert_eq!(hex(" bra skip\n nop\nskip rts"), "60024e714e75");
    }

    #[test]
    fn word_data_starts_at_an_even_address_with_its_labels() {
        let out = crate::assemble_str(" dc.b 1\nwords dc.w $1234\n dc.l words\n dc.b 2\n ds.w 1", "68000", &crate::source::NoFs).unwrap();
        assert_eq!(out.bytes, [1, 0, 0x12, 0x34, 0, 0, 0, 2, 2, 0, 0, 0]);
        assert_eq!(out.symbols.iter().find(|(n, _)| n == "words").map(|s| s.1), Some(2));
    }

    #[test]
    fn local_labels_named_like_directives() {
        assert_eq!(hex("start bra.s .end\n nop\n.end rts"), "60024e714e75");
        assert_eq!(hex("start bra.s .fill\n nop\n.fill rts\n dc.b 1,2"), "60024e714e750102");
    }

    #[test]
    fn a_lone_comma_after_the_operands_starts_a_comment() {
        assert_eq!(hex(" dc.b 1,2\t\t, three"), "0102");
        assert_eq!(hex(" dc.b 1 ,2"), "0102");
    }

    #[test]
    fn devpac_conveniences() {
        // `*` after the operands, or at the start of a line, is a comment
        assert_eq!(hex("move.l d0,d1 * copy
* a comment line
 nop"), "22004e71");
        // register aliases
        assert_eq!(hex("count equr d2
 moveq #3,count
 add.w count,count"), "7403d442");
        assert_eq!(hex("saved reg d0-d1/a0
 movem.l saved,-(sp)"), "48e7c080");
        // include directories, for include and incbin
        let mut fs = crate::source::MemoryFs::new();
        fs.insert("inc/defs.i", "VALUE equ 5
");
        fs.insert("bin/data.bin", vec![1u8, 2]);
        let src = " incdir \"inc\"
 incdir \"bin/\"
 include \"defs.i\"
 moveq #VALUE,d0
 incbin \"data.bin\"";
        let out = assemble_str(src, "68000", &fs).unwrap_or_else(|e| panic!("{}", e.render()));
        assert_eq!(out.bytes, [0x70, 5, 1, 2]);
    }

    #[test]
    fn moves() {
        assert_eq!(hex("move.l $1000,d0"), "20381000");
        assert_eq!(hex("move.l $12345,d0"), "203900012345");
        assert_eq!(hex("move.l #1,d0"), "7001");
        assert_eq!(hex("move.l #128,d0"), "203c00000080");
        assert_eq!(hex("move.w #1,d0"), "303c0001");
        assert_eq!(hex("move.l d0,a1"), "2240");
        assert_eq!(hex("move.w (a0,d0.w),d1"), "32300000");
        assert_eq!(hex("move.b -(a0),(a1)+"), "12e0");
        assert_eq!(hex("move usp,a0"), "4e68");
        assert_eq!(hex("move sr,d0"), "40c0");
        assert_eq!(hex("move.w d0,sr"), "46c0");
        assert_eq!(hex("moveq #-1,d0"), "70ff");
        assert_eq!(hex("move.l $1000.l,d0"), "203900001000");
        assert_eq!(hex("move.l %d0,%a1"), "2240");
    }

    #[test]
    fn arithmetic() {
        assert_eq!(hex("add.l #1,d0"), "5280");
        assert_eq!(hex("add.w #300,d0"), "0640012c");
        assert_eq!(hex("cmp.w #5,d1"), "0c410005");
        assert_eq!(hex("sub.l d0,a1"), "93c0");
        assert_eq!(hex("add.l #1,a0"), "5288");
        assert_eq!(hex("sub.w #8,(a0)"), "5150");
        assert_eq!(hex("cmp.w d0,a1"), "b2c0");
        assert_eq!(hex("cmp.w (a0)+,(a1)+"), "b348");
        assert_eq!(hex("eor.w d0,d1"), "b141");
        assert_eq!(hex("and.w #1,d0"), "02400001");
        assert_eq!(hex("or.b #1,ccr"), "003c0001");
        assert_eq!(hex("exg a1,d0"), "c189");
    }

    #[test]
    fn control() {
        assert_eq!(hex("lea 8(a0),a1\nlea 0(a0),a1"), "43e8000843d0");
        assert_eq!(hex("jsr (a0)"), "4e90");
        assert_eq!(hex("movem.l d0-d3/a0,-(sp)"), "48e7f080");
        assert_eq!(hex("movem.w (a0)+,d0/a1"), "4c980201");
        assert_eq!(hex("link a6,#-8"), "4e56fff8");
        assert_eq!(hex("btst #3,d0\nbtst d1,(a0)"), "080000030310");
        assert_eq!(hex("asl.w #1,d0\nasl.w (a0)\nlsl.l d1,d2"), "e340e1d0e3aa");
        assert_eq!(hex("loop: bra.s loop"), "60fe");
        assert_eq!(hex("bra next\nnop\nnext: rts"), "60024e714e75");
        assert_eq!(hex("bra.w next\nnext: rts"), "600000024e75");
        assert_eq!(hex("loop: dbra d0,loop"), "51c8fffe");
        assert_eq!(hex("lea data(pc),a0\ndata: dc.w 1"), "41fa00020001");
    }

    #[test]
    fn data() {
        assert_eq!(hex("dc.w 1,2\ndc.l $12345678\ndc.b 1\neven\nds.w 1\ndcb.b 2,$ff"), "000100021234567801000000ffff");
    }

    #[test]
    fn motorola_source() {
        let src = "\
* Devpac-style source
CUSTOM\tequ\t$dff000
\trsreset
obj_x\trs.w\t1
obj_y\trs.w\t1
obj_size rs.b\t0

PUSH\tmacro
\tmove.\\0\t\\1,-(sp)
\tendm

\torg\t$1000
start\tlea\tCUSTOM,a6\t\tpoint at the chips
\tPUSH.l\td0
\tmove.w\t#obj_y,d1
\tifeq\tobj_size-4
\tmoveq\t#1,d2
\telse
\tmoveq\t#2,d2
\tendc
.loop\tdbra\td2,.loop
\trts\t\tand return
\tdc.b\t'Hi',0
\teven
\tdc.l\t'DOS'<<8
\tend
\tthis is not assembled
";
        assert_eq!(hex(src), "4df900dff0002f00323c0002740151cafffe4e7548690000444f5300");
        // comments may contain anything once the operands are complete
        assert_eq!(hex("\tmove.l d0,d1  don't 9A (sic)\n\tnop  it's \"fine\"\nx\tequ 3 isn't it\n\tdc.b 'it''s',x"), "22004e716974277303");
        // labels named like instructions
        assert_eq!(hex("sub\tmoveq #1,d0\n\tbra.s sub\nadd\n\trts"), "700160fc4e75");
        assert_eq!(hex("move.l d0,d1\nrts"), "22004e75");
    }

    #[test]
    fn motorola_semicolon_comments_still_work() {
        assert_eq!(hex("start:\tmoveq #1,d0 ; one\n\tbra.s start\t; loop"), "700160fc");
    }

    #[test]
    fn errors() {
        for bad in ["moveq #200,d0", "add.b a0,d0", "lea d0,a0", "bra.s next\nnext:", "nop\ndc.b 1\nnop", "jmp d0", "bset #9,(a0)"] {
            assert!(assemble_str(bad, "68000", &NoFs).is_err(), "{}", bad);
        }
    }
}
