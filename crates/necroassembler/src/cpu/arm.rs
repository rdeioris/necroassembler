//! ARM7TDMI (ARMv4T), the CPU of the Game Boy Advance: both the ARM (32-bit) and the Thumb
//! (16-bit) instruction sets, in GNU as syntax.
//!
//! - `.arm` / `.thumb` (or `.code 32` / `.code 16`) switch instruction set. Target `arm`
//!   starts in ARM mode, target `thumb` in Thumb mode.
//! - Conditions and suffixes are accepted in both the old order (`addeqs`, `ldreqb`) and the
//!   unified one (`addseq`, `ldrbeq`).
//! - `ldr rd, =value` loads any 32-bit value: with `mov`/`mvn` when it fits, otherwise from a
//!   literal pool placed at the next `.ltorg` / `.pool`, or at the end of the source.
//! - As in GNU as, an immediate that does not fit may switch the instruction to its
//!   complement (`mov r0, #-1` is `mvn r0, #0`, `add r0, r1, #-4` is `sub r0, r1, #4`).
//! - Branch and PC-relative operands are target addresses.
//! - `.word` is 32 bits and `.hword` / `.short` 16; `.align n` aligns to 2^n bytes, `.balign`
//!   to n bytes. `@` starts a comment.

use crate::asm::{Ctx, Value};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::expr::Symbols;
use crate::lexer::{Dialect, Tok, Token};
use crate::parse::Operand;

pub struct Arm {
    thumb: bool,
}

pub static ARM: Arm = Arm { thumb: false };
pub static THUMB: Arm = Arm { thumb: true };

const MODE: &str = "arm_thumb";
const LITERALS: &str = "arm_literals";

fn set_mode(ctx: &mut Ctx, thumb: bool) -> Result<()> {
    ctx.flags.insert(MODE, thumb as i64);
    Ok(())
}

fn thumb_mode(ctx: &Ctx) -> bool {
    ctx.flags.get(MODE).copied().unwrap_or(0) != 0
}

// ------------------------------------------------------------------------------- operands

fn reg_name(s: &str) -> Option<u8> {
    let l = s.to_ascii_lowercase();
    match l.as_str() {
        "sp" => Some(13),
        "lr" => Some(14),
        "pc" => Some(15),
        "ip" => Some(12),
        "fp" => Some(11),
        "sl" => Some(10),
        "sb" => Some(9),
        _ => {
            let n = l.strip_prefix('r')?;
            if n.is_empty() || n.len() > 2 || !n.bytes().all(|b| b.is_ascii_digit()) || (n.len() == 2 && n.starts_with('0')) {
                return None;
            }
            let v: u8 = n.parse().ok()?;
            (v < 16).then_some(v)
        }
    }
}

fn reg_of(t: &[Token]) -> Option<u8> {
    match t {
        [x] => x.ident().and_then(reg_name),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ShiftKind {
    Lsl = 0,
    Lsr = 1,
    Asr = 2,
    Ror = 3,
    Rrx = 4,
}

fn shift_kind(s: &str) -> Option<ShiftKind> {
    Some(match s.to_ascii_lowercase().as_str() {
        "lsl" | "asl" => ShiftKind::Lsl,
        "lsr" => ShiftKind::Lsr,
        "asr" => ShiftKind::Asr,
        "ror" => ShiftKind::Ror,
        "rrx" => ShiftKind::Rrx,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug)]
enum Amount<'a> {
    None,
    Imm(&'a [Token]),
    Reg(u8),
}

#[derive(Clone, Copy, Debug)]
struct Shift<'a> {
    kind: ShiftKind,
    amount: Amount<'a>,
    span: Span,
}

fn parse_shift<'a>(t: &'a [Token], span: Span) -> Option<Shift<'a>> {
    let kind = shift_kind(t.first()?.ident()?)?;
    let rest = &t[1..];
    let amount = if rest.is_empty() {
        if kind != ShiftKind::Rrx {
            return None;
        }
        Amount::None
    } else if rest[0].is_punct("#") {
        Amount::Imm(&rest[1..])
    } else {
        let r = reg_of(rest)?;
        Amount::Reg(r)
    };
    if kind == ShiftKind::Rrx && !matches!(amount, Amount::None) {
        return None;
    }
    Some(Shift { kind, amount, span })
}

#[derive(Clone, Copy, Debug)]
enum Offset<'a> {
    None,
    Imm(&'a [Token], Span),
    Reg { neg: bool, rm: u8, shift: Option<Shift<'a>> },
}

#[derive(Clone, Copy, Debug)]
struct Mem<'a> {
    base: u8,
    offset: Offset<'a>,
    writeback: bool,
}

#[derive(Clone, Copy, Debug)]
enum Arg<'a> {
    Reg(u8),
    /// `r0!`
    RegWb(u8),
    /// `#expr`: the tokens after `#`
    Imm(&'a [Token]),
    /// `=expr`
    Lit(&'a [Token]),
    /// `{r0-r3, lr}`, with `^`
    List(u16, bool),
    Mem(Mem<'a>),
    Shift(Shift<'a>),
    /// `-r2` (post-indexed register offset)
    NegReg(u8),
    /// `cpsr` / `spsr_fc`: (spsr, field mask)
    Psr(bool, u8),
    /// A bare expression: a label or an address.
    Expr(&'a [Token]),
}

#[derive(Clone, Copy)]
struct A<'a> {
    arg: Arg<'a>,
    span: Span,
}

fn split_commas(t: &[Token]) -> Vec<&[Token]> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, tok) in t.iter().enumerate() {
        if let Tok::Punct(p) = tok.tok {
            match p {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                "," if depth == 0 => {
                    out.push(&t[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    out.push(&t[start..]);
    out
}

fn span_of(t: &[Token], fallback: Span) -> Span {
    match (t.first(), t.last()) {
        (Some(a), Some(b)) => a.span.to(b.span),
        _ => fallback,
    }
}

fn psr(s: &str) -> Option<(bool, u8)> {
    let l = s.to_ascii_lowercase();
    let (spsr, rest) = if let Some(r) = l.strip_prefix("cpsr") {
        (false, r)
    } else {
        let r = l.strip_prefix("spsr")?;
        (true, r)
    };
    let mask = match rest {
        "" | "_all" => 9,
        "_flg" => 8,
        "_ctl" => 1,
        _ => {
            let f = rest.strip_prefix('_')?;
            if f.is_empty() {
                return None;
            }
            let mut m = 0u8;
            for c in f.chars() {
                let bit = match c {
                    'c' => 1,
                    'x' => 2,
                    's' => 4,
                    'f' => 8,
                    _ => return None,
                };
                if m & bit != 0 {
                    return None;
                }
                m |= bit;
            }
            m
        }
    };
    Some((spsr, mask))
}

fn classify<'a>(op: &'a Operand, ctx: &Ctx) -> Result<A<'a>> {
    let t = &op.tokens[..];
    let span = op.span;
    let a = |arg| Ok(A { arg, span });
    if t.is_empty() {
        return Err(ctx.error(span, "missing operand"));
    }
    if t[0].is_punct("#") {
        return a(Arg::Imm(&t[1..]));
    }
    if t[0].is_punct("=") {
        return a(Arg::Lit(&t[1..]));
    }
    if t[0].is_punct("{") {
        let close = t.iter().rposition(|x| x.is_punct("}")).ok_or_else(|| ctx.error(span, "missing '}'"))?;
        let caret = match &t[close + 1..] {
            [] => false,
            [x] if x.is_punct("^") => true,
            _ => return Err(ctx.error(span, "unexpected text after the register list")),
        };
        let mut mask = 0u16;
        for part in split_commas(&t[1..close]) {
            let ps = span_of(part, span);
            let (lo, hi) = match part {
                [x] => {
                    let r = x.ident().and_then(reg_name).ok_or_else(|| ctx.error(ps, "expected a register"))?;
                    (r, r)
                }
                [x, dash, y] if dash.is_punct("-") => {
                    let r1 = x.ident().and_then(reg_name).ok_or_else(|| ctx.error(ps, "expected a register"))?;
                    let r2 = y.ident().and_then(reg_name).ok_or_else(|| ctx.error(ps, "expected a register"))?;
                    if r2 < r1 {
                        return Err(ctx.error(ps, "the register range goes backwards"));
                    }
                    (r1, r2)
                }
                _ => return Err(ctx.error(ps, "expected a register or a range like r0-r3")),
            };
            for r in lo..=hi {
                mask |= 1 << r;
            }
        }
        if mask == 0 {
            return Err(ctx.error(span, "empty register list"));
        }
        return a(Arg::List(mask, caret));
    }
    if t[0].is_punct("[") {
        let mut depth = 0;
        let mut close = None;
        for (i, x) in t.iter().enumerate() {
            if x.is_punct("[") {
                depth += 1;
            } else if x.is_punct("]") {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
        }
        let close = close.ok_or_else(|| ctx.error(span, "missing ']'"))?;
        let writeback = match &t[close + 1..] {
            [] => false,
            [x] if x.is_punct("!") => true,
            _ => return Err(ctx.error(span, "unexpected text after ']'")),
        };
        let parts = split_commas(&t[1..close]);
        let base = reg_of(parts[0]).ok_or_else(|| ctx.error(span_of(parts[0], span), "expected a base register"))?;
        let offset = match parts.len() {
            1 => Offset::None,
            2 | 3 => {
                let p = parts[1];
                let ps = span_of(p, span);
                if p.first().is_some_and(|x| x.is_punct("#")) {
                    if parts.len() == 3 {
                        return Err(ctx.error(span, "an immediate offset cannot be shifted"));
                    }
                    Offset::Imm(&p[1..], ps)
                } else {
                    let (neg, r) = match p.first() {
                        Some(x) if x.is_punct("-") => (true, &p[1..]),
                        Some(x) if x.is_punct("+") => (false, &p[1..]),
                        _ => (false, p),
                    };
                    let rm = reg_of(r).ok_or_else(|| ctx.error(ps, "expected '#offset' or a register"))?;
                    let shift = match parts.get(2) {
                        Some(s) => {
                            Some(parse_shift(s, span_of(s, span)).ok_or_else(|| ctx.error(span_of(s, span), "expected a shift"))?)
                        }
                        None => None,
                    };
                    Offset::Reg { neg, rm, shift }
                }
            }
            _ => return Err(ctx.error(span, "too many parts in the address")),
        };
        return a(Arg::Mem(Mem { base, offset, writeback }));
    }
    if let Some(r) = reg_of(t) {
        return a(Arg::Reg(r));
    }
    if let [x, bang] = t {
        if let Some(r) = x.ident().and_then(reg_name) {
            if bang.is_punct("!") {
                return a(Arg::RegWb(r));
            }
        }
    }
    if let [sign, x] = t {
        if let Some(r) = x.ident().and_then(reg_name) {
            if sign.is_punct("-") {
                return a(Arg::NegReg(r));
            }
            if sign.is_punct("+") {
                return a(Arg::Reg(r));
            }
        }
    }
    if let Some(s) = parse_shift(t, span) {
        return a(Arg::Shift(s));
    }
    if let [x] = t {
        if let Some((spsr, mask)) = x.ident().and_then(psr) {
            return a(Arg::Psr(spsr, mask));
        }
    }
    a(Arg::Expr(t))
}

fn eval(ctx: &mut Ctx, t: &[Token], span: Span) -> Result<Value> {
    if t.is_empty() {
        return Err(ctx.error(span, "missing value"));
    }
    ctx.value_of(t, span)
}

/// The 12-bit operand for an ARM immediate: an 8-bit value rotated right by an even amount.
fn arm_imm(v: u32) -> Option<u32> {
    (0..16).find_map(|rot| {
        let imm = v.rotate_left(2 * rot);
        (imm <= 0xFF).then_some(rot << 8 | imm)
    })
}

fn u32_value(ctx: &Ctx, v: Value, span: Span) -> Result<u32> {
    Ok(ctx.check_range(v, -(1 << 31), (1 << 32) - 1, span)? as u32)
}

// ------------------------------------------------------------------------------- literals

/// Address of the pool slot holding `v` (a new slot, or one with the same value).
fn literal(ctx: &mut Ctx, v: Value, span: Span) -> Result<Value> {
    let name = match ctx.pool.iter().find(|(_, x)| v.known && *x == v.v) {
        Some((n, _)) => n.clone(),
        None => {
            let n = ctx.flags.entry(LITERALS).or_insert(0);
            let name = format!("__literal{}", *n);
            *n += 1;
            ctx.pool.push((name.clone(), v.v));
            name
        }
    };
    let addr = ctx.lookup(&name, span)?;
    Ok(Value { v: addr.unwrap_or(0), known: addr.is_some() })
}

fn flush_pool(ctx: &mut Ctx, span: Span) -> Result<()> {
    if ctx.pool.is_empty() {
        return Ok(());
    }
    let pad = (4 - ctx.cursor().rem_euclid(4)) % 4;
    ctx.emit(&vec![0; pad as usize]);
    for (name, v) in std::mem::take(&mut ctx.pool) {
        let at = ctx.cursor();
        ctx.define(&name, at, span, true)?;
        ctx.emit_u32(v as u32);
    }
    Ok(())
}

// ------------------------------------------------------------------------------- ARM

const CONDS: &[(&str, u32)] = &[
    ("EQ", 0),
    ("NE", 1),
    ("CS", 2),
    ("HS", 2),
    ("CC", 3),
    ("LO", 3),
    ("MI", 4),
    ("PL", 5),
    ("VS", 6),
    ("VC", 7),
    ("HI", 8),
    ("LS", 9),
    ("GE", 10),
    ("LT", 11),
    ("GT", 12),
    ("LE", 13),
    ("AL", 14),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Dp(u32),
    Mul(bool),
    MulLong(bool, bool),
    Ldr(bool),
    Ldm(bool),
    Push,
    Pop,
    B(bool),
    Bx,
    Swi,
    Swp,
    Mrs,
    Msr,
    Nop,
    Adr,
    ShiftOp(ShiftKind),
    Neg,
}

const S: &[&str] = &["", "S"];
const NONE: &[&str] = &[""];
const LDR_SUFFIXES: &[&str] = &["", "B", "T", "BT", "H", "SB", "SH"];
const STR_SUFFIXES: &[&str] = &["", "B", "T", "BT", "H"];
const MODES: &[&str] = &["", "IA", "IB", "DA", "DB", "FD", "ED", "FA", "EA"];

const BASES: &[(&str, Kind, &[&str])] = &[
    ("AND", Kind::Dp(0), S),
    ("EOR", Kind::Dp(1), S),
    ("SUB", Kind::Dp(2), S),
    ("RSB", Kind::Dp(3), S),
    ("ADD", Kind::Dp(4), S),
    ("ADC", Kind::Dp(5), S),
    ("SBC", Kind::Dp(6), S),
    ("RSC", Kind::Dp(7), S),
    ("TST", Kind::Dp(8), S),
    ("TEQ", Kind::Dp(9), S),
    ("CMP", Kind::Dp(10), S),
    ("CMN", Kind::Dp(11), S),
    ("ORR", Kind::Dp(12), S),
    ("MOV", Kind::Dp(13), S),
    ("BIC", Kind::Dp(14), S),
    ("MVN", Kind::Dp(15), S),
    ("MUL", Kind::Mul(false), S),
    ("MLA", Kind::Mul(true), S),
    ("UMULL", Kind::MulLong(false, false), S),
    ("UMLAL", Kind::MulLong(false, true), S),
    ("SMULL", Kind::MulLong(true, false), S),
    ("SMLAL", Kind::MulLong(true, true), S),
    ("LDR", Kind::Ldr(true), LDR_SUFFIXES),
    ("STR", Kind::Ldr(false), STR_SUFFIXES),
    ("LDM", Kind::Ldm(true), MODES),
    ("STM", Kind::Ldm(false), MODES),
    ("PUSH", Kind::Push, NONE),
    ("POP", Kind::Pop, NONE),
    ("B", Kind::B(false), NONE),
    ("BL", Kind::B(true), NONE),
    ("BX", Kind::Bx, NONE),
    ("SWI", Kind::Swi, NONE),
    ("SVC", Kind::Swi, NONE),
    ("SWP", Kind::Swp, &["", "B"]),
    ("MRS", Kind::Mrs, NONE),
    ("MSR", Kind::Msr, NONE),
    ("NOP", Kind::Nop, NONE),
    ("ADR", Kind::Adr, NONE),
    ("LSL", Kind::ShiftOp(ShiftKind::Lsl), S),
    ("LSR", Kind::ShiftOp(ShiftKind::Lsr), S),
    ("ASR", Kind::ShiftOp(ShiftKind::Asr), S),
    ("ROR", Kind::ShiftOp(ShiftKind::Ror), S),
    ("RRX", Kind::ShiftOp(ShiftKind::Rrx), S),
    ("NEG", Kind::Neg, S),
];

/// Splits an ARM mnemonic into its base, condition and suffix (`LDREQB`, `LDRBEQ`).
fn parse_arm_mnemonic(m: &str) -> Option<(Kind, u32, &'static str)> {
    let mut bases: Vec<_> = BASES.iter().filter(|b| m.starts_with(b.0)).collect();
    bases.sort_by_key(|b| std::cmp::Reverse(b.0.len()));
    for (name, kind, suffixes) in bases {
        let rest = &m[name.len()..];
        for &suf in *suffixes {
            if rest == suf {
                return Some((*kind, 14, suf));
            }
            for &(c, code) in CONDS {
                if rest.len() == c.len() + suf.len()
                    && ((rest.starts_with(c) && rest.ends_with(suf)) || (rest.starts_with(suf) && rest.ends_with(c)))
                {
                    return Some((*kind, code, suf));
                }
            }
        }
    }
    None
}

struct ArmInsn<'a, 'c, 'd> {
    ctx: &'c mut Ctx<'d>,
    args: Vec<A<'a>>,
    span: Span,
    mnemonic: &'a str,
}

impl ArmInsn<'_, '_, '_> {
    fn bad(&self) -> crate::diag::Diagnostic {
        bad_operands(self.ctx, self.mnemonic, self.span)
    }

    fn reg(&self, i: usize) -> Result<u8> {
        match self.args.get(i).map(|a| a.arg) {
            Some(Arg::Reg(r)) => Ok(r),
            _ => Err(self.bad()),
        }
    }

    fn count(&self, n: usize) -> Result<()> {
        if self.args.len() != n {
            return Err(self.bad());
        }
        Ok(())
    }

    fn target(&mut self, i: usize) -> Result<Value> {
        let a = *self.args.get(i).ok_or_else(|| self.bad())?;
        match a.arg {
            Arg::Expr(t) => eval(self.ctx, t, a.span),
            _ => Err(self.bad()),
        }
    }

    fn emit(&mut self, cond: u32, bits: u32) -> Result<()> {
        self.ctx.emit_u32(cond << 28 | bits);
        Ok(())
    }

    /// Shift field of a register operand: bits 11..4 (and the register in 3..0).
    fn shift_bits(&mut self, rm: u8, shift: Option<Shift>, allow_reg: bool) -> Result<u32> {
        let Some(s) = shift else { return Ok(rm as u32) };
        match s.amount {
            Amount::None => Ok(3 << 5 | rm as u32), // RRX = ROR #0
            Amount::Reg(rs) => {
                if !allow_reg {
                    return Err(self.ctx.error(s.span, "a register-specified shift is not allowed here"));
                }
                Ok((rs as u32) << 8 | (s.kind as u32) << 5 | 1 << 4 | rm as u32)
            }
            Amount::Imm(t) => {
                let v = eval(self.ctx, t, s.span)?;
                let (min, max) = match s.kind {
                    ShiftKind::Lsl => (0, 31),
                    ShiftKind::Lsr | ShiftKind::Asr => (0, 32),
                    _ => (0, 31),
                };
                let n = self.ctx.check_range(v, min, max, s.span)? as u32;
                if n == 0 {
                    return Ok(rm as u32); // a shift by 0 is LSL #0
                }
                Ok((n & 31) << 7 | (s.kind as u32) << 5 | rm as u32)
            }
        }
    }

    /// Operand 2 of a data processing instruction from `args[i..]`: (I bit + 12 bits, immediate).
    fn op2(&mut self, i: usize) -> Result<(u32, Option<(Value, Span)>)> {
        match &self.args[i..] {
            [A { arg: Arg::Imm(t), span }] => {
                let (t, span) = (*t, *span);
                let v = eval(self.ctx, t, span)?;
                Ok((1 << 25, Some((v, span))))
            }
            [A { arg: Arg::Reg(rm), .. }] => Ok((*rm as u32, None)),
            [A { arg: Arg::Reg(rm), .. }, A { arg: Arg::Shift(s), .. }] => {
                let (rm, s) = (*rm, *s);
                Ok((self.shift_bits(rm, Some(s), true)?, None))
            }
            _ => Err(self.bad()),
        }
    }

    fn data_processing(&mut self, cond: u32, mut opcode: u32, s: bool) -> Result<()> {
        let test = (8..=11).contains(&opcode);
        let mov = opcode == 13 || opcode == 15;
        let (rd, rn, rest) = if test {
            (0, self.reg(0)?, 1)
        } else if mov {
            (self.reg(0)?, 0, 1)
        } else if self.args.len() >= 3 && matches!(self.args[1].arg, Arg::Reg(_)) && !matches!(self.args[2].arg, Arg::Shift(_)) {
            (self.reg(0)?, self.reg(1)?, 2)
        } else {
            let rd = self.reg(0)?;
            (rd, rd, 1)
        };
        if rest >= self.args.len() {
            return Err(self.bad());
        }
        let (mut bits, imm) = self.op2(rest)?;
        if let Some((v, span)) = imm {
            let x = u32_value(self.ctx, v, span)?;
            let field = match arm_imm(x) {
                Some(f) => Some(f),
                None if v.known => {
                    // the complementary instruction may take the value
                    let alt = match opcode {
                        13 => Some((15, !x)),
                        15 => Some((13, !x)),
                        0 => Some((14, !x)),
                        14 => Some((0, !x)),
                        4 => Some((2, x.wrapping_neg())),
                        2 => Some((4, x.wrapping_neg())),
                        5 => Some((6, !x)),
                        6 => Some((5, !x)),
                        10 => Some((11, x.wrapping_neg())),
                        11 => Some((10, x.wrapping_neg())),
                        _ => None,
                    };
                    alt.and_then(|(op, y)| {
                        arm_imm(y).inspect(|_| opcode = op)
                    })
                }
                None => Some(0),
            };
            match field {
                Some(f) => bits |= f,
                None if self.ctx.final_pass => {
                    return Err(self.ctx.error(span, format!("immediate 0x{:X} cannot be encoded (an 8-bit value rotated by an even amount)", x)))
                }
                None => {}
            }
        }
        let s = s || test;
        self.emit(cond, opcode << 21 | (s as u32) << 20 | (rn as u32) << 16 | (rd as u32) << 12 | bits)
    }

    /// `[rn, ...]` and the post-index operands after it, as (P, U, W, base, offset kind, value).
    fn load_store(&mut self, cond: u32, load: bool, suffix: &str) -> Result<()> {
        let rd = self.reg(0)?;
        if self.args.len() < 2 {
            return Err(self.bad());
        }
        let half = matches!(suffix, "H" | "SB" | "SH");
        let user = suffix.ends_with('T');
        let a1 = self.args[1];
        let here = self.ctx.pc();
        match a1.arg {
            Arg::Lit(t) => {
                if !load || !suffix.is_empty() || self.args.len() != 2 {
                    return Err(self.bad());
                }
                let v = eval(self.ctx, t, a1.span)?;
                let x = u32_value(self.ctx, v, a1.span)?;
                if v.known {
                    if let Some(f) = arm_imm(x) {
                        return self.emit(cond, 1 << 25 | 13 << 21 | (rd as u32) << 12 | f);
                    }
                    if let Some(f) = arm_imm(!x) {
                        return self.emit(cond, 1 << 25 | 15 << 21 | (rd as u32) << 12 | f);
                    }
                }
                let addr = literal(self.ctx, v, a1.span)?;
                let off = addr.v - (here + 8);
                let off = self.ctx.check_range(Value { v: off, known: addr.known }, -4095, 4095, a1.span).map_err(|_| {
                    self.ctx.error(a1.span, "the literal pool is out of range: add a .ltorg after this code")
                })?;
                let u = (off >= 0) as u32;
                self.emit(cond, 0x0400_0000 | 1 << 24 | u << 23 | 1 << 20 | 15 << 16 | (rd as u32) << 12 | off.unsigned_abs() as u32)
            }
            Arg::Expr(t) => {
                // PC-relative
                if user || self.args.len() != 2 {
                    return Err(self.bad());
                }
                let v = eval(self.ctx, t, a1.span)?;
                let off = v.v - (here + 8);
                let lim = if half { 255 } else { 4095 };
                let off = self.ctx.check_range(Value { v: off, known: v.known }, -lim, lim, a1.span)?;
                let mem = (true, off >= 0, false, 15u8, Off::Imm(off.unsigned_abs() as u32));
                self.finish_ls(cond, load, suffix, rd, mem)
            }
            Arg::Mem(m) => {
                let mem = if self.args.len() == 2 {
                    // pre-indexed (or [rn] alone)
                    let off = match m.offset {
                        Offset::None => Off::Imm(0),
                        Offset::Imm(t, span) => {
                            let v = eval(self.ctx, t, span)?;
                            let lim = if half { 255 } else { 4095 };
                            let n = self.ctx.check_range(v, -lim, lim, span)?;
                            if n < 0 {
                                Off::NegImm(n.unsigned_abs() as u32)
                            } else {
                                Off::Imm(n as u32)
                            }
                        }
                        Offset::Reg { neg, rm, shift } => {
                            if half && shift.is_some() {
                                return Err(self.ctx.error(a1.span, "halfword transfers take no shifted register offset"));
                            }
                            let bits = self.shift_bits(rm, shift, false)?;
                            Off::Reg(neg, bits)
                        }
                    };
                    if user {
                        // ldrt r0, [r1] is post-indexed
                        if m.writeback || !matches!(m.offset, Offset::None) {
                            return Err(self.ctx.error(a1.span, "LDRT/STRT take a post-indexed address"));
                        }
                        let (u, off) = off.split();
                        (false, u, true, m.base, off)
                    } else {
                        let (u, off) = off.split();
                        (true, u, m.writeback, m.base, off)
                    }
                } else {
                    // post-indexed: [rn], offset
                    if !matches!(m.offset, Offset::None) || m.writeback {
                        return Err(self.bad());
                    }
                    let off = match &self.args[2..] {
                        [A { arg: Arg::Imm(t), span }] => {
                            let (t, span) = (*t, *span);
                            let v = eval(self.ctx, t, span)?;
                            let lim = if half { 255 } else { 4095 };
                            let n = self.ctx.check_range(v, -lim, lim, span)?;
                            if n < 0 {
                                Off::NegImm(n.unsigned_abs() as u32)
                            } else {
                                Off::Imm(n as u32)
                            }
                        }
                        [A { arg: Arg::Reg(rm), .. }] => Off::Reg(false, *rm as u32),
                        [A { arg: Arg::NegReg(rm), .. }] => Off::Reg(true, *rm as u32),
                        [A { arg: Arg::Reg(rm), .. }, A { arg: Arg::Shift(s), span }] | [A { arg: Arg::NegReg(rm), .. }, A { arg: Arg::Shift(s), span }]
                            if !half =>
                        {
                            let neg = matches!(self.args[2].arg, Arg::NegReg(_));
                            let (rm, s, _span) = (*rm, *s, *span);
                            Off::Reg(neg, self.shift_bits(rm, Some(s), false)?)
                        }
                        _ => return Err(self.bad()),
                    };
                    let (u, off) = off.split();
                    (false, u, user, m.base, off)
                };
                self.finish_ls(cond, load, suffix, rd, mem)
            }
            _ => Err(self.bad()),
        }
    }

    fn finish_ls(&mut self, cond: u32, load: bool, suffix: &str, rd: u8, mem: (bool, bool, bool, u8, Off)) -> Result<()> {
        let (p, u, w, rn, off) = mem;
        let half = matches!(suffix, "H" | "SB" | "SH");
        let common = (p as u32) << 24 | (u as u32) << 23 | (w as u32) << 21 | (load as u32) << 20 | (rn as u32) << 16 | (rd as u32) << 12;
        if half {
            let sh = match suffix {
                "H" => 1,
                "SB" => 2,
                _ => 3,
            };
            let (i, low) = match off {
                Off::Imm(n) => (1, (n >> 4 & 0xF) << 8 | (n & 0xF)),
                Off::Reg(_, bits) => (0, bits),
                Off::NegImm(_) => unreachable!("split"),
            };
            return self.emit(cond, common | i << 22 | 1 << 7 | sh << 5 | 1 << 4 | low);
        }
        let byte = suffix.starts_with('B') as u32;
        let (i, low) = match off {
            Off::Imm(n) => (0, n),
            Off::Reg(_, bits) => (1, bits),
            Off::NegImm(_) => unreachable!("split"),
        };
        self.emit(cond, 0x0400_0000 | i << 25 | common | byte << 22 | low)
    }

    fn block(&mut self, cond: u32, load: bool, mode: &str) -> Result<()> {
        self.count(2)?;
        let (rn, w) = match self.args[0].arg {
            Arg::Reg(r) => (r, false),
            Arg::RegWb(r) => (r, true),
            _ => return Err(self.bad()),
        };
        let Arg::List(mask, caret) = self.args[1].arg else { return Err(self.bad()) };
        let (p, u) = match (mode, load) {
            ("" | "IA", _) | ("FD", true) | ("EA", false) => (0, 1),
            ("IB", _) | ("ED", true) | ("FA", false) => (1, 1),
            ("DA", _) | ("FA", true) | ("ED", false) => (0, 0),
            _ => (1, 0), // DB, EA (load), FD (store)
        };
        self.emit(cond, 0x0800_0000 | p << 24 | u << 23 | (caret as u32) << 22 | (w as u32) << 21 | (load as u32) << 20 | (rn as u32) << 16 | mask as u32)
    }
}

#[derive(Clone, Copy)]
enum Off {
    Imm(u32),
    NegImm(u32),
    /// (subtract, register and shift bits)
    Reg(bool, u32),
}

impl Off {
    /// (U bit, offset with the sign removed)
    fn split(self) -> (bool, Off) {
        match self {
            Off::Imm(n) => (true, Off::Imm(n)),
            Off::NegImm(n) => (false, Off::Imm(n)),
            Off::Reg(neg, bits) => (!neg, Off::Reg(neg, bits)),
        }
    }
}

fn encode_arm(mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    // the Thumb spellings of the signed loads work in ARM state too
    let mnemonic = match mnemonic {
        "LDSB" => "LDRSB",
        "LDSH" => "LDRSH",
        m => m,
    };
    let (kind, cond, suffix) = parse_arm_mnemonic(mnemonic).ok_or_else(|| ctx.error(span, format!("unknown instruction '{}'", mnemonic)))?;
    if ctx.cursor() % 4 != 0 {
        return Err(ctx.error(span, "ARM instructions must be word aligned (use .align 2)"));
    }
    let mut args = Vec::with_capacity(ops.len());
    for op in ops {
        args.push(classify(op, ctx)?);
    }
    let mut i = ArmInsn { ctx, args, span, mnemonic };
    let s = suffix == "S";
    match kind {
        Kind::Dp(op) => i.data_processing(cond, op, s),
        Kind::Mul(acc) => {
            // mul rd, rm is mul rd, rm, rd
            if !(acc || i.args.len() == 2) {
                i.count(3)?;
            } else if acc {
                i.count(4)?;
            }
            let (rd, rm) = (i.reg(0)?, i.reg(1)?);
            let rs = if i.args.len() == 2 { rd } else { i.reg(2)? };
            let rn = if acc { i.reg(3)? } else { 0 };
            i.emit(cond, (acc as u32) << 21 | (s as u32) << 20 | (rd as u32) << 16 | (rn as u32) << 12 | (rs as u32) << 8 | 0x90 | rm as u32)
        }
        Kind::MulLong(signed, acc) => {
            i.count(4)?;
            let (lo, hi, rm, rs) = (i.reg(0)?, i.reg(1)?, i.reg(2)?, i.reg(3)?);
            i.emit(
                cond,
                0x0080_0090 | (signed as u32) << 22 | (acc as u32) << 21 | (s as u32) << 20 | (hi as u32) << 16 | (lo as u32) << 12 | (rs as u32) << 8 | rm as u32,
            )
        }
        Kind::Ldr(load) => i.load_store(cond, load, suffix),
        Kind::Ldm(load) => i.block(cond, load, suffix),
        Kind::Push | Kind::Pop => {
            i.count(1)?;
            let Arg::List(mask, false) = i.args[0].arg else { return Err(i.bad()) };
            let push = kind == Kind::Push;
            if mask.count_ones() == 1 {
                // a single register: str rd, [sp, #-4]! / ldr rd, [sp], #4 (as GNU as)
                let rd = mask.trailing_zeros();
                let bits = if push { 0x052D_0004 } else { 0x049D_0004 };
                return i.emit(cond, bits | rd << 12);
            }
            let bits = if push { 0x092D_0000 } else { 0x08BD_0000 };
            i.emit(cond, bits | mask as u32)
        }
        Kind::B(link) => {
            i.count(1)?;
            let t = i.target(0)?;
            let off = t.v - (i.ctx.pc() + 8);
            if i.ctx.final_pass && off % 4 != 0 {
                return Err(i.ctx.error(span, "the branch target is not word aligned"));
            }
            let off = i.ctx.check_range(Value { v: off, known: t.known }, -(1 << 25), (1 << 25) - 4, i.args[0].span)?;
            i.emit(cond, 0x0A00_0000 | (link as u32) << 24 | ((off >> 2) as u32 & 0xFF_FFFF))
        }
        Kind::Bx => {
            i.count(1)?;
            let rm = i.reg(0)?;
            i.emit(cond, 0x012F_FF10 | rm as u32)
        }
        Kind::Swi => {
            i.count(1)?;
            let a = i.args[0];
            let v = match a.arg {
                Arg::Imm(t) | Arg::Expr(t) => eval(i.ctx, t, a.span)?,
                _ => return Err(i.bad()),
            };
            let n = i.ctx.check_range(v, 0, 0xFF_FFFF, a.span)?;
            i.emit(cond, 0x0F00_0000 | n as u32)
        }
        Kind::Swp => {
            i.count(3)?;
            let (rd, rm) = (i.reg(0)?, i.reg(1)?);
            let Arg::Mem(Mem { base, offset: Offset::None, writeback: false }) = i.args[2].arg else { return Err(i.bad()) };
            i.emit(cond, 0x0100_0090 | ((suffix == "B") as u32) << 22 | (base as u32) << 16 | (rd as u32) << 12 | rm as u32)
        }
        Kind::Mrs => {
            i.count(2)?;
            let rd = i.reg(0)?;
            let Arg::Psr(spsr, _) = i.args[1].arg else { return Err(i.bad()) };
            i.emit(cond, 0x010F_0000 | (spsr as u32) << 22 | (rd as u32) << 12)
        }
        Kind::Msr => {
            i.count(2)?;
            let Arg::Psr(spsr, mask) = i.args[0].arg else { return Err(i.bad()) };
            let fields = (spsr as u32) << 22 | (mask as u32) << 16;
            match i.args[1].arg {
                Arg::Reg(rm) => i.emit(cond, 0x0120_F000 | fields | rm as u32),
                Arg::Imm(t) => {
                    let sp = i.args[1].span;
                    let v = eval(i.ctx, t, sp)?;
                    let x = u32_value(i.ctx, v, sp)?;
                    let f = match arm_imm(x) {
                        Some(f) => f,
                        None if i.ctx.final_pass => return Err(i.ctx.error(sp, format!("immediate 0x{:X} cannot be encoded", x))),
                        None => 0,
                    };
                    i.emit(cond, 0x0320_F000 | fields | f)
                }
                _ => Err(i.bad()),
            }
        }
        Kind::Nop => {
            i.count(0)?;
            i.emit(cond, 0x01A0_0000)
        }
        Kind::Adr => {
            i.count(2)?;
            let rd = i.reg(0)?;
            let t = i.target(1)?;
            let off = t.v - (i.ctx.pc() + 8);
            let (op, x) = if off < 0 { (2, off.unsigned_abs() as u32) } else { (4, off as u32) };
            let f = match arm_imm(x) {
                Some(f) => f,
                None if i.ctx.final_pass && t.known => {
                    return Err(i.ctx.error(i.args[1].span, format!("ADR cannot reach the target ({} bytes away)", off)))
                }
                None => 0,
            };
            i.emit(cond, 1 << 25 | op << 21 | 15 << 16 | (rd as u32) << 12 | f)
        }
        Kind::ShiftOp(kind) => {
            // lsl rd, rm, #n / lsl rd, rm, rs / rrx rd, rm: MOV with a shifted register
            let rd = i.reg(0)?;
            let rm = i.reg(1)?;
            let shift = match (kind, &i.args[2..]) {
                (ShiftKind::Rrx, []) => Shift { kind, amount: Amount::None, span },
                (_, [A { arg: Arg::Imm(t), .. }]) if kind != ShiftKind::Rrx => Shift { kind, amount: Amount::Imm(t), span },
                (_, [A { arg: Arg::Reg(rs), .. }]) if kind != ShiftKind::Rrx => Shift { kind, amount: Amount::Reg(*rs), span },
                _ => return Err(i.bad()),
            };
            let bits = i.shift_bits(rm, Some(shift), true)?;
            i.emit(cond, 13 << 21 | (s as u32) << 20 | (rd as u32) << 12 | bits)
        }
        Kind::Neg => {
            i.count(2)?;
            let (rd, rm) = (i.reg(0)?, i.reg(1)?);
            i.emit(cond, 1 << 25 | 3 << 21 | (s as u32) << 20 | (rm as u32) << 16 | (rd as u32) << 12)
        }
    }
}

// ------------------------------------------------------------------------------- Thumb

struct T<'a, 'c, 'd> {
    ctx: &'c mut Ctx<'d>,
    args: Vec<A<'a>>,
    span: Span,
    mnemonic: &'a str,
}

impl<'a> T<'a, '_, '_> {
    fn bad(&self) -> crate::diag::Diagnostic {
        bad_operands(self.ctx, self.mnemonic, self.span)
    }

    fn low(&self, i: usize) -> Result<u16> {
        match self.args.get(i).map(|a| a.arg) {
            Some(Arg::Reg(r)) if r < 8 => Ok(r as u16),
            Some(Arg::Reg(_)) => Err(self.ctx.error(self.args[i].span, "Thumb allows only r0-r7 here")),
            _ => Err(self.bad()),
        }
    }

    fn reg(&self, i: usize) -> Option<u8> {
        match self.args.get(i).map(|a| a.arg) {
            Some(Arg::Reg(r)) => Some(r),
            _ => None,
        }
    }

    fn imm(&mut self, i: usize) -> Result<Option<(Value, Span)>> {
        match self.args.get(i).map(|a| (a.arg, a.span)) {
            Some((Arg::Imm(t), span)) => Ok(Some((eval(self.ctx, t, span)?, span))),
            _ => Ok(None),
        }
    }

    /// An immediate in `min..=max` that is a multiple of `scale`, divided by it.
    fn scaled(&self, v: Value, span: Span, max: i64, scale: i64) -> Result<u16> {
        let n = self.ctx.check_range(v, 0, max, span)?;
        if self.ctx.final_pass && n % scale != 0 {
            return Err(self.ctx.error(span, format!("the offset must be a multiple of {}", scale)));
        }
        Ok((n / scale) as u16)
    }

    fn out(&mut self, h: u16) -> Result<()> {
        self.ctx.emit_u16(h);
        Ok(())
    }

    /// Thumb PC-relative base: the instruction address + 4, word aligned.
    fn pc_base(&self) -> i64 {
        (self.ctx.pc() + 4) & !3
    }

    fn word_offset(&mut self, target: Value, span: Span) -> Result<u16> {
        let off = target.v - self.pc_base();
        let v = Value { v: off, known: target.known };
        if self.ctx.final_pass && !(0..=1020).contains(&off) {
            return Err(self.ctx.error(span, format!("the target is out of range ({} bytes from the aligned PC; 0..1020)", off)));
        }
        self.scaled(v, span, 1020, 4)
    }

    fn list(&self, i: usize, extra: u8) -> Result<(u16, bool)> {
        let Some(A { arg: Arg::List(mask, false), span }) = self.args.get(i).copied() else { return Err(self.bad()) };
        let has_extra = mask & (1 << extra) != 0;
        let low = mask & !(1 << extra);
        if low > 0xFF {
            return Err(self.ctx.error(span, "Thumb register lists take only r0-r7 (and lr for PUSH, pc for POP)"));
        }
        Ok((low, has_extra))
    }

    /// `[rb, ...]` operand
    fn mem(&self, i: usize) -> Result<Mem<'a>> {
        match self.args.get(i).map(|a| a.arg) {
            Some(Arg::Mem(m)) if !m.writeback => Ok(m),
            _ => Err(self.bad()),
        }
    }
}

const ALU: &[(&str, u16)] = &[
    ("AND", 0),
    ("EOR", 1),
    ("ADC", 5),
    ("SBC", 6),
    ("ROR", 7),
    ("TST", 8),
    ("NEG", 9),
    ("CMN", 11),
    ("ORR", 12),
    ("MUL", 13),
    ("BIC", 14),
    ("MVN", 15),
];

const THUMB_NAMES: &[&str] = &[
    "ADC", "ADD", "AND", "ASR", "B", "BIC", "BL", "BX", "CMN", "CMP", "EOR", "LDMIA", "LDM", "LDR", "LDRB", "LDRH", "LDSB", "LDSH",
    "LDRSB", "LDRSH", "LSL", "LSR", "MOV", "MUL", "MVN", "NEG", "ORR", "POP", "PUSH", "ROR", "SBC", "STMIA", "STM", "STR", "STRB",
    "STRH", "SUB", "SWI", "SVC", "TST", "NOP", "ADR",
];

/// Thumb mnemonics that may carry the unified-syntax `S` (they set the flags anyway).
const THUMB_S: &[&str] = &["ADC", "ADD", "AND", "ASR", "BIC", "EOR", "LSL", "LSR", "MOV", "MUL", "MVN", "NEG", "ORR", "ROR", "SBC", "SUB"];

fn encode_thumb(mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    if ctx.cursor() % 2 != 0 {
        return Err(ctx.error(span, "Thumb instructions must be halfword aligned"));
    }
    // condition of a conditional branch
    let mut cond = None;
    let base: &str = if THUMB_NAMES.contains(&mnemonic) {
        mnemonic
    } else if let Some(c) = mnemonic.strip_prefix('B').and_then(|c| CONDS.iter().find(|x| x.0 == c)) {
        cond = Some(c.1 as u16);
        "B"
    } else if let Some(b) = mnemonic.strip_suffix('S').filter(|b| THUMB_S.contains(b)) {
        b
    } else {
        return Err(ctx.error(span, format!("unknown Thumb instruction '{}'", mnemonic)));
    };
    let mut args = Vec::with_capacity(ops.len());
    for op in ops {
        args.push(classify(op, ctx)?);
    }
    let mut t = T { ctx, args, span, mnemonic };
    let n = t.args.len();
    let here = t.ctx.pc();
    match base {
        "LSL" | "LSR" | "ASR" => {
            let op = match base {
                "LSL" => 0,
                "LSR" => 1,
                _ => 2,
            };
            let rd = t.low(0)?;
            // rd, rs, #n / rd, #n / rd, rs
            let (rs, imm_at) = match n {
                3 => (t.low(1)?, 2),
                2 if matches!(t.args[1].arg, Arg::Imm(_)) => (rd, 1),
                2 => {
                    let rs = t.low(1)?;
                    let alu = [2u16, 3, 4][op as usize];
                    return t.out(0x4000 | alu << 6 | rs << 3 | rd);
                }
                _ => return Err(t.bad()),
            };
            let (v, sp) = t.imm(imm_at)?.ok_or_else(|| t.bad())?;
            let max = if op == 0 { 31 } else { 32 };
            let amount = t.ctx.check_range(v, 0, max, sp)? as u16;
            // a shift by 0 is LSL #0 (as GNU as)
            let op = if amount == 0 { 0 } else { op };
            t.out((op << 11) | (amount & 31) << 6 | rs << 3 | rd)
        }
        "ADD" | "SUB" => {
            let sub = base == "SUB";
            match n {
                3 => {
                    let rd = t.reg(0).ok_or_else(|| t.bad())?;
                    let rs = t.reg(1).ok_or_else(|| t.bad())?;
                    if let Some((v, sp)) = t.imm(2)? {
                        if rs == 13 || rs == 15 {
                            // add rd, sp/pc, #imm (and add sp, sp, #imm)
                            if rd == 13 && rs == 13 {
                                return thumb_sp_adjust(&mut t, v, sp, sub);
                            }
                            if rd > 7 {
                                return Err(t.bad());
                            }
                            // sub rd, sp, #-n is add rd, sp, #n
                            if (sub && v.v >= 0) || (!sub && v.v < 0) {
                                return Err(t.ctx.error(sp, "Thumb can only add a positive offset to sp or pc"));
                            }
                            let v = Value { v: v.v.abs(), known: v.known };
                            let imm = t.scaled(v, sp, 1020, 4)?;
                            let op = if rs == 13 { 0xA800 } else { 0xA000 };
                            return t.out(op | (rd as u16) << 8 | imm);
                        }
                        let (rd, rs) = (t.low(0)?, t.low(1)?);
                        let (sub, x) = if v.v < 0 { (!sub, -v.v) } else { (sub, v.v) };
                        let x = Value { v: x, known: v.known };
                        if rd != rs {
                            let imm = t.ctx.check_range(x, 0, 7, sp)? as u16;
                            return t.out(if sub { 0x1E00 } else { 0x1C00 } | imm << 6 | rs << 3 | rd);
                        }
                        let imm = t.ctx.check_range(x, 0, 255, sp)? as u16;
                        return t.out(if sub { 0x3800 } else { 0x3000 } | rd << 8 | imm);
                    }
                    let rn = t.reg(2).ok_or_else(|| t.bad())?;
                    if !sub && (rd > 7 || rs > 7 || rn > 7) {
                        // high registers: add rd, rd, rm / add rd, rm, rd
                        if rd == rs {
                            return t.out(0x4400 | hi_regs(rd, rn));
                        }
                        if rd == rn {
                            return t.out(0x4400 | hi_regs(rd, rs));
                        }
                        return Err(t.ctx.error(span, "with high registers, Thumb ADD needs the destination as one of the sources"));
                    }
                    let (rd, rs, rn) = (t.low(0)?, t.low(1)?, t.low(2)?);
                    t.out(if sub { 0x1A00 } else { 0x1800 } | rn << 6 | rs << 3 | rd)
                }
                2 => {
                    let rd = t.reg(0).ok_or_else(|| t.bad())?;
                    if let Some((v, sp)) = t.imm(1)? {
                        if rd == 13 {
                            return thumb_sp_adjust(&mut t, v, sp, sub);
                        }
                        let rd = t.low(0)?;
                        let (sub, x) = if v.v < 0 { (!sub, -v.v) } else { (sub, v.v) };
                        let imm = t.ctx.check_range(Value { v: x, known: v.known }, 0, 255, sp)? as u16;
                        return t.out(if sub { 0x3800 } else { 0x3000 } | rd << 8 | imm);
                    }
                    let rs = t.reg(1).ok_or_else(|| t.bad())?;
                    if rd < 8 && rs < 8 {
                        let (rd, rs) = (rd as u16, rs as u16);
                        return t.out(if sub { 0x1A00 } else { 0x1800 } | rs << 6 | rd << 3 | rd);
                    }
                    if sub {
                        return Err(t.ctx.error(span, "Thumb SUB takes only r0-r7"));
                    }
                    t.out(0x4400 | hi_regs(rd, rs))
                }
                _ => Err(t.bad()),
            }
        }
        "MOV" => {
            if n != 2 {
                return Err(t.bad());
            }
            let rd = t.reg(0).ok_or_else(|| t.bad())?;
            if let Some((v, sp)) = t.imm(1)? {
                let rd = t.low(0)?;
                let imm = t.ctx.check_range(v, 0, 255, sp)? as u16;
                return t.out(0x2000 | rd << 8 | imm);
            }
            let rs = t.reg(1).ok_or_else(|| t.bad())?;
            if rd < 8 && rs < 8 {
                // GNU as: add rd, rs, #0
                return t.out(0x1C00 | (rs as u16) << 3 | rd as u16);
            }
            t.out(0x4600 | hi_regs(rd, rs))
        }
        "CMP" => {
            if n != 2 {
                return Err(t.bad());
            }
            let rd = t.reg(0).ok_or_else(|| t.bad())?;
            if let Some((v, sp)) = t.imm(1)? {
                let rd = t.low(0)?;
                let imm = t.ctx.check_range(v, 0, 255, sp)? as u16;
                return t.out(0x2800 | rd << 8 | imm);
            }
            let rs = t.reg(1).ok_or_else(|| t.bad())?;
            if rd < 8 && rs < 8 {
                return t.out(0x4280 | (rs as u16) << 3 | rd as u16);
            }
            t.out(0x4500 | hi_regs(rd, rs))
        }
        "BX" => {
            if n != 1 {
                return Err(t.bad());
            }
            let rs = t.reg(0).ok_or_else(|| t.bad())? as u16;
            t.out(0x4700 | rs << 3)
        }
        "LDR" | "STR" | "LDRB" | "STRB" | "LDRH" | "STRH" | "LDSB" | "LDSH" | "LDRSB" | "LDRSH" => {
            if n != 2 {
                return Err(t.bad());
            }
            let load = base.starts_with("LD");
            let a1 = t.args[1];
            let rd = t.reg(0).ok_or_else(|| t.bad())?;
            if base == "LDR" {
                match a1.arg {
                    Arg::Lit(tk) => {
                        let rd = t.low(0)?;
                        let v = eval(t.ctx, tk, a1.span)?;
                        if v.known && (0..=255).contains(&v.v) {
                            return t.out(0x2000 | rd << 8 | v.v as u16);
                        }
                        let addr = literal(t.ctx, v, a1.span)?;
                        let off = t.word_offset(addr, a1.span).map_err(|_| {
                            t.ctx.error(a1.span, "the literal pool is out of range (0..1020 bytes ahead): add a .ltorg after this code")
                        })?;
                        return t.out(0x4800 | rd << 8 | off);
                    }
                    Arg::Expr(tk) => {
                        let rd = t.low(0)?;
                        let v = eval(t.ctx, tk, a1.span)?;
                        let off = t.word_offset(v, a1.span)?;
                        return t.out(0x4800 | rd << 8 | off);
                    }
                    _ => {}
                }
            }
            let m = t.mem(1)?;
            let rd = if rd < 8 { rd as u16 } else { return Err(t.ctx.error(t.args[0].span, "Thumb allows only r0-r7 here")) };
            let rb = m.base;
            match m.offset {
                Offset::Reg { neg: false, rm, shift: None } => {
                    if rb > 7 || rm > 7 {
                        return Err(t.ctx.error(a1.span, "Thumb allows only r0-r7 here"));
                    }
                    let op = match base {
                        "STR" => 0x5000,
                        "STRB" => 0x5400,
                        "LDR" => 0x5800,
                        "LDRB" => 0x5C00,
                        "STRH" => 0x5200,
                        "LDSB" | "LDRSB" => 0x5600,
                        "LDRH" => 0x5A00,
                        _ => 0x5E00,
                    };
                    t.out(op | (rm as u16) << 6 | (rb as u16) << 3 | rd)
                }
                Offset::None | Offset::Imm(..) => {
                    let (v, sp) = match m.offset {
                        Offset::Imm(tk, sp) => (eval(t.ctx, tk, sp)?, sp),
                        _ => (Value { v: 0, known: true }, a1.span),
                    };
                    match (base, rb) {
                        ("LDR", 15) => {
                            let off = t.scaled(v, sp, 1020, 4)?;
                            t.out(0x4800 | rd << 8 | off)
                        }
                        ("LDR" | "STR", 13) => {
                            let off = t.scaled(v, sp, 1020, 4)?;
                            t.out(if load { 0x9800 } else { 0x9000 } | rd << 8 | off)
                        }
                        (_, 0..=7) => {
                            let rb = rb as u16;
                            let (op, max, scale) = match base {
                                "STR" => (0x6000, 124, 4),
                                "LDR" => (0x6800, 124, 4),
                                "STRB" => (0x7000, 31, 1),
                                "LDRB" => (0x7800, 31, 1),
                                "STRH" => (0x8000, 62, 2),
                                "LDRH" => (0x8800, 62, 2),
                                _ => return Err(t.ctx.error(a1.span, "LDSB/LDSH take a register offset only")),
                            };
                            let off = t.scaled(v, sp, max, scale)?;
                            t.out(op | off << 6 | rb << 3 | rd)
                        }
                        _ => Err(t.ctx.error(a1.span, "Thumb allows only r0-r7 here (or sp / pc with LDR and STR)")),
                    }
                }
                _ => Err(t.bad()),
            }
        }
        "PUSH" | "POP" => {
            if n != 1 {
                return Err(t.bad());
            }
            let push = base == "PUSH";
            let (low, extra) = t.list(0, if push { 14 } else { 15 })?;
            t.out(if push { 0xB400 } else { 0xBC00 } | (extra as u16) << 8 | low)
        }
        "LDMIA" | "STMIA" | "LDM" | "STM" => {
            if n != 2 {
                return Err(t.bad());
            }
            let rb = match t.args[0].arg {
                Arg::RegWb(r) | Arg::Reg(r) if r < 8 => r as u16,
                _ => return Err(t.ctx.error(t.args[0].span, "expected a low register (r0!)")),
            };
            let Arg::List(mask, false) = t.args[1].arg else { return Err(t.bad()) };
            if mask > 0xFF {
                return Err(t.ctx.error(t.args[1].span, "Thumb register lists take only r0-r7"));
            }
            t.out(if base.starts_with("LD") { 0xC800 } else { 0xC000 } | rb << 8 | mask)
        }
        "B" => {
            if n != 1 {
                return Err(t.bad());
            }
            let a = t.args[0];
            let Arg::Expr(tk) = a.arg else { return Err(t.bad()) };
            let target = eval(t.ctx, tk, a.span)?;
            let off = target.v - (here + 4);
            if t.ctx.final_pass && off % 2 != 0 {
                return Err(t.ctx.error(a.span, "the branch target is not halfword aligned"));
            }
            let v = Value { v: off, known: target.known };
            match cond {
                Some(c) if c != 14 => {
                    let off = t.ctx.check_range(v, -256, 254, a.span)?;
                    t.out(0xD000 | c << 8 | ((off >> 1) as u16 & 0xFF))
                }
                _ => {
                    let off = t.ctx.check_range(v, -2048, 2046, a.span)?;
                    t.out(0xE000 | ((off >> 1) as u16 & 0x7FF))
                }
            }
        }
        "BL" => {
            if n != 1 {
                return Err(t.bad());
            }
            let a = t.args[0];
            let Arg::Expr(tk) = a.arg else { return Err(t.bad()) };
            let target = eval(t.ctx, tk, a.span)?;
            let off = target.v - (here + 4);
            if t.ctx.final_pass && off % 2 != 0 {
                return Err(t.ctx.error(a.span, "the branch target is not halfword aligned"));
            }
            let off = t.ctx.check_range(Value { v: off, known: target.known }, -(1 << 22), (1 << 22) - 2, a.span)?;
            t.out(0xF000 | ((off >> 12) as u16 & 0x7FF))?;
            t.out(0xF800 | ((off >> 1) as u16 & 0x7FF))
        }
        "SWI" | "SVC" => {
            if n != 1 {
                return Err(t.bad());
            }
            let a = t.args[0];
            let v = match a.arg {
                Arg::Imm(tk) | Arg::Expr(tk) => eval(t.ctx, tk, a.span)?,
                _ => return Err(t.bad()),
            };
            let x = t.ctx.check_range(v, 0, 255, a.span)? as u16;
            t.out(0xDF00 | x)
        }
        "NOP" => {
            if n != 0 {
                return Err(t.bad());
            }
            t.out(0x46C0)
        }
        "ADR" => {
            if n != 2 {
                return Err(t.bad());
            }
            let rd = t.low(0)?;
            let a = t.args[1];
            let Arg::Expr(tk) = a.arg else { return Err(t.bad()) };
            let v = eval(t.ctx, tk, a.span)?;
            let off = t.word_offset(v, a.span)?;
            t.out(0xA000 | rd << 8 | off)
        }
        _ => {
            // format 4: rd, rs (also rd, rs, rd for MUL and rd, rd, rs for the others)
            let op = ALU.iter().find(|a| a.0 == base).map(|a| a.1).ok_or_else(|| t.bad())?;
            // three operands: rd, rd, rm, or rd, rm, rd for the commutative operations
            let commutative = matches!(op, 0 | 1 | 5 | 12 | 13);
            let two_only = matches!(op, 8 | 9 | 11 | 15);
            let (rd, rs) = match n {
                2 => (t.low(0)?, t.low(1)?),
                3 if !two_only && t.reg(0) == t.reg(1) => (t.low(0)?, t.low(2)?),
                3 if commutative && t.reg(0) == t.reg(2) => (t.low(0)?, t.low(1)?),
                _ => return Err(t.bad()),
            };
            t.out(0x4000 | op << 6 | rs << 3 | rd)
        }
    }
}

fn hi_regs(rd: u8, rs: u8) -> u16 {
    let (rd, rs) = (rd as u16, rs as u16);
    (rd >> 3) << 7 | (rs >> 3) << 6 | (rs & 7) << 3 | (rd & 7)
}

/// add sp, #imm / sub sp, #imm
fn thumb_sp_adjust(t: &mut T, v: Value, sp: Span, sub: bool) -> Result<()> {
    let (sub, x) = if v.v < 0 { (!sub, -v.v) } else { (sub, v.v) };
    let imm = t.scaled(Value { v: x, known: v.known }, sp, 508, 4)?;
    t.out(0xB000 | (sub as u16) << 7 | imm)
}

// ------------------------------------------------------------------------------- the CPU

impl Cpu for Arm {
    fn name(&self) -> &'static str {
        if self.thumb {
            "thumb"
        } else {
            "arm"
        }
    }

    fn description(&self) -> &'static str {
        if self.thumb {
            "ARM7TDMI starting in Thumb mode (Game Boy Advance)"
        } else {
            "ARM7TDMI (ARMv4T): ARM and Thumb (Game Boy Advance, Nintendo DS)"
        }
    }

    fn dialect(&self) -> Dialect {
        // `;` stays a comment: ARM sources use it that way far more often than as GNU's separator
        Dialect { at_comment: true, numeric_labels: true, ..Dialect::default() }
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.flags.insert(MODE, self.thumb as i64);
    }

    fn finish(&self, ctx: &mut Ctx, span: Span) -> Result<()> {
        flush_pool(ctx, span)
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        if thumb_mode(ctx) {
            encode_thumb(mnemonic, ops, span, ctx)
        } else {
            encode_arm(mnemonic, ops, span, ctx)
        }
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "arm" | "code32" | "arm_func" => set_mode(ctx, false),
            "thumb" | "code16" | "force_thumb" => set_mode(ctx, true),
            "code" => match args.first().map(|a| ctx.value(a)) {
                Some(Ok(Value { v: 16, .. })) => set_mode(ctx, true),
                Some(Ok(Value { v: 32, .. })) => set_mode(ctx, false),
                Some(Err(e)) => Err(e),
                _ => Err(ctx.error(span, "'.code' takes 16 or 32")),
            },
            "ltorg" | "pool" => flush_pool(ctx, span),
            "word" | "long" | "int" | "4byte" => crate::directives::data(ctx, args, 4, span, name),
            "hword" | "short" | "half" | "2byte" => crate::directives::data(ctx, args, 2, span, name),
            "align" | "p2align" | "balign" => {
                let Some(a) = args.first() else { return Some(Err(ctx.error(span, format!("'.{}' takes an alignment", name)))) };
                let v = match ctx.value(a) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                if !v.known || v.v < 0 || (name != "balign" && v.v > 16) {
                    return Some(Err(ctx.error(a.span, "invalid alignment")));
                }
                let n = if name == "balign" { v.v.max(1) } else { 1 << v.v };
                let pad = (n - ctx.cursor().rem_euclid(n)) % n;
                ctx.emit(&vec![0; pad as usize]);
                Ok(())
            }
            // GNU as housekeeping with no effect on a flat binary
            "global" | "globl" | "syntax" | "cpu" | "arch" | "fpu" | "type" | "size" | "func" | "endfunc" | "text" | "data" | "bss"
            | "thumb_func" | "eabi_attribute" | "file" | "ident" | "fnstart" | "fnend" | "cantunwind" | "object_arch" | "weak" | "hidden" => {
                Ok(())
            }
            _ => return None,
        })
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = BASES.iter().map(|b| b.0).collect();
        v.extend(["LDMIA", "STMIA", "LDSB", "LDSH", "LDRB", "LDRH", "STRB", "STRH", "LDRSB", "LDRSH"]);
        v.sort_unstable();
        v.dedup();
        v
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn hex(src: &str, target: &str) -> String {
        match assemble_str(src, target, &NoFs) {
            Ok(o) => o.bytes.iter().map(|b| format!("{:02x}", b)).collect(),
            Err(e) => panic!("{}", e),
        }
    }

    /// ARM instructions as big-endian words, for readability.
    fn arm(src: &str) -> Vec<String> {
        let out = assemble_str(src, "arm", &NoFs).unwrap_or_else(|e| panic!("{}", e)).bytes;
        out.chunks(4).map(|w| format!("{:08x}", u32::from_le_bytes([w[0], w[1], w[2], w[3]]))).collect()
    }

    fn thumb(src: &str) -> Vec<String> {
        let out = assemble_str(src, "thumb", &NoFs).unwrap_or_else(|e| panic!("{}", e)).bytes;
        out.chunks(2).map(|w| format!("{:04x}", u16::from_le_bytes([w[0], w[1]]))).collect()
    }

    #[test]
    fn data_processing() {
        assert_eq!(arm("mov r0, #1"), ["e3a00001"]);
        assert_eq!(arm("movs r0, r1, lsl #2"), ["e1b00101"]);
        assert_eq!(arm("addeq r0, r1, r2"), ["00810002"]);
        assert_eq!(arm("addeqs r0, r1, #0xff000000"), ["029104ff"]);
        assert_eq!(arm("addseq r0, r1, #0xff000000"), ["029104ff"]);
        assert_eq!(arm("cmp r0, #-1"), ["e3700001"]);
        assert_eq!(arm("mov r0, #-1"), ["e3e00000"]);
        assert_eq!(arm("sub r0, r1, r2, asr r3"), ["e0410352"]);
        assert_eq!(arm("add r0, #4"), ["e2800004"]);
        assert_eq!(arm("bls 0"), ["9afffffe"]);
    }

    #[test]
    fn memory() {
        assert_eq!(arm("ldr r0, [r1, #4]"), ["e5910004"]);
        assert_eq!(arm("ldr r0, [r1, #-4]!"), ["e5310004"]);
        assert_eq!(arm("ldrb r0, [r1], #1"), ["e4d10001"]);
        assert_eq!(arm("str r0, [r1, -r2, lsl #2]"), ["e7010102"]);
        assert_eq!(arm("ldrh r0, [r1, #2]"), ["e1d100b2"]);
        assert_eq!(arm("ldreqsh r0, [r1, -r2]"), ["011100f2"]);
        // the Thumb spellings of the signed loads
        assert_eq!(arm("ldrsb r0, [r1, r2]
ldsb r0, [r1, r2]
ldsh r0, [r1, #2]"), ["e19100d2", "e19100d2", "e1d100f2"]);
        assert_eq!(arm("stmfd sp!, {r0-r3, lr}"), ["e92d400f"]);
        assert_eq!(arm("ldmia r0, {r1, r2}^"), ["e8d00006"]);
        assert_eq!(arm("push {r4, lr}\npop {r0}"), ["e92d4010", "e49d0004"]);
    }

    #[test]
    fn literal_pool() {
        // mov, mvn, then two pool loads sharing a slot, and the pool at the end
        assert_eq!(
            arm("ldr r0, =0xff\nldr r1, =0xffffff00\nldr r2, =0x12345678\nldr r3, =0x12345678\nbx lr"),
            ["e3a000ff", "e3e010ff", "e59f2004", "e59f3000", "e12fff1e", "12345678"]
        );
        assert_eq!(arm("ldr r0, =0x12345678\n.ltorg\nnop"), ["e51f0004", "12345678", "e1a00000"]);
        assert_eq!(thumb("ldr r0, =0x12345678\nldr r1, =255\nbx lr"), ["4801", "21ff", "4770", "0000", "5678", "1234"]);
    }

    #[test]
    fn thumb_forms() {
        assert_eq!(thumb("lsl r0, r1, #2"), ["0088"]);
        assert_eq!(thumb("add r0, r1, r2"), ["1888"]);
        assert_eq!(thumb("add r0, #200"), ["30c8"]);
        assert_eq!(thumb("add sp, #-8"), ["b082"]);
        assert_eq!(thumb("add r0, r8"), ["4440"]);
        assert_eq!(thumb("mov r8, r0"), ["4680"]);
        assert_eq!(thumb("push {r4-r7, lr}\npop {r4-r7, pc}"), ["b5f0", "bdf0"]);
        assert_eq!(thumb("ldr r0, [sp, #8]\nstrh r1, [r2, #6]"), ["9802", "80d1"]);
        assert_eq!(thumb("x: beq x\nb x\nbl x"), ["d0fe", "e7fd", "f7ff", "fffc"]);
        assert_eq!(thumb("bx lr\nnop\nswi 5"), ["4770", "46c0", "df05"]);
    }

    #[test]
    fn interworking() {
        assert_eq!(hex(".arm\nadd r0, pc, #1\nbx r0\n.thumb\nnop", "arm"), "01008fe210ff2fe1c046");
    }

    #[test]
    fn current_address() {
        assert_eq!(hex("nop\nb .", "arm"), hex("nop\nl: b l", "arm"));
        assert_eq!(hex("b .", "thumb"), "fee7");
    }

    #[test]
    fn errors() {
        assert!(assemble_str("mov r0, #0x101", "arm", &NoFs).is_err());
        assert!(assemble_str("ldr r0, [r1, #4096]", "arm", &NoFs).is_err());
        assert!(assemble_str("add r8, r1, #1", "thumb", &NoFs).is_err());
        assert!(assemble_str(".thumb\nnop\n.arm\nnop", "arm", &NoFs).is_err());
        assert!(assemble_str("b 3", "arm", &NoFs).is_err());
    }
}
