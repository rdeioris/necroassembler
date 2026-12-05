//! WDC 65C816 (Super Nintendo, Apple IIgs), in ca65 syntax.
//!
//! The width of an immediate depends on the M and X flags, which the assembler cannot see:
//! `.a8`/`.a16` and `.i8`/`.i16` say what they are, and after `.smart` the assembler follows
//! `rep` and `sep` with constant operands. Addresses take the shortest form that holds their
//! value (direct page, absolute, long); `z:`, `a:` and `f:` before the operand, or `.b`, `.w`
//! and `.l` after the mnemonic, force one.

use crate::asm::{Ctx, Value};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::Dialect;
use crate::parse::{split_commas, Operand};

pub struct W65816;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Acc,
    Imm,
    Dp,
    DpX,
    DpY,
    Abs,
    AbsX,
    AbsY,
    Long,
    LongX,
    DpInd,
    DpIndX,
    DpIndY,
    DpIndL,
    DpIndLY,
    Sr,
    SrIndY,
    AbsInd,
    AbsIndX,
    AbsIndL,
    RelL,
    Block,
}
use Mode::*;

/// ORA AND EOR ADC STA LDA CMP SBC: the opcode is the group's base plus the mode's offset.
const GROUP1: [(&str, u8); 8] =
    [("ORA", 0x00), ("AND", 0x20), ("EOR", 0x40), ("ADC", 0x60), ("STA", 0x80), ("LDA", 0xA0), ("CMP", 0xC0), ("SBC", 0xE0)];
const GROUP1_MODES: [(Mode, u8); 15] = [
    (DpIndX, 0x01),
    (Sr, 0x03),
    (Dp, 0x05),
    (DpIndL, 0x07),
    (Imm, 0x09),
    (Abs, 0x0D),
    (Long, 0x0F),
    (DpIndY, 0x11),
    (DpInd, 0x12),
    (SrIndY, 0x13),
    (DpX, 0x15),
    (DpIndLY, 0x17),
    (AbsY, 0x19),
    (AbsX, 0x1D),
    (LongX, 0x1F),
];

#[rustfmt::skip]
const OTHERS: &[(&str, &[(Mode, u8)])] = &[
    ("ASL", &[(Acc, 0x0A), (Dp, 0x06), (Abs, 0x0E), (DpX, 0x16), (AbsX, 0x1E)]),
    ("ROL", &[(Acc, 0x2A), (Dp, 0x26), (Abs, 0x2E), (DpX, 0x36), (AbsX, 0x3E)]),
    ("LSR", &[(Acc, 0x4A), (Dp, 0x46), (Abs, 0x4E), (DpX, 0x56), (AbsX, 0x5E)]),
    ("ROR", &[(Acc, 0x6A), (Dp, 0x66), (Abs, 0x6E), (DpX, 0x76), (AbsX, 0x7E)]),
    ("INC", &[(Acc, 0x1A), (Dp, 0xE6), (Abs, 0xEE), (DpX, 0xF6), (AbsX, 0xFE)]),
    ("DEC", &[(Acc, 0x3A), (Dp, 0xC6), (Abs, 0xCE), (DpX, 0xD6), (AbsX, 0xDE)]),
    ("BIT", &[(Imm, 0x89), (Dp, 0x24), (Abs, 0x2C), (DpX, 0x34), (AbsX, 0x3C)]),
    ("TSB", &[(Dp, 0x04), (Abs, 0x0C)]),
    ("TRB", &[(Dp, 0x14), (Abs, 0x1C)]),
    ("STZ", &[(Dp, 0x64), (DpX, 0x74), (Abs, 0x9C), (AbsX, 0x9E)]),
    ("LDX", &[(Imm, 0xA2), (Dp, 0xA6), (Abs, 0xAE), (DpY, 0xB6), (AbsY, 0xBE)]),
    ("LDY", &[(Imm, 0xA0), (Dp, 0xA4), (Abs, 0xAC), (DpX, 0xB4), (AbsX, 0xBC)]),
    ("STX", &[(Dp, 0x86), (Abs, 0x8E), (DpY, 0x96)]),
    ("STY", &[(Dp, 0x84), (Abs, 0x8C), (DpX, 0x94)]),
    ("CPX", &[(Imm, 0xE0), (Dp, 0xE4), (Abs, 0xEC)]),
    ("CPY", &[(Imm, 0xC0), (Dp, 0xC4), (Abs, 0xCC)]),
    ("JMP", &[(Abs, 0x4C), (Long, 0x5C), (AbsInd, 0x6C), (AbsIndX, 0x7C), (AbsIndL, 0xDC)]),
    ("JML", &[(Long, 0x5C), (AbsIndL, 0xDC)]),
    ("JSR", &[(Abs, 0x20), (Long, 0x22), (AbsIndX, 0xFC)]),
    ("JSL", &[(Long, 0x22)]),
    ("BRL", &[(RelL, 0x82)]),
    ("PER", &[(RelL, 0x62)]),
    ("PEA", &[(Abs, 0xF4)]),
    ("PEI", &[(DpInd, 0xD4)]),
    ("MVN", &[(Block, 0x54)]),
    ("MVP", &[(Block, 0x44)]),
];

const BRANCHES: [(&str, u8); 11] = [
    ("BPL", 0x10),
    ("BMI", 0x30),
    ("BVC", 0x50),
    ("BVS", 0x70),
    ("BCC", 0x90),
    ("BLT", 0x90),
    ("BCS", 0xB0),
    ("BGE", 0xB0),
    ("BNE", 0xD0),
    ("BEQ", 0xF0),
    ("BRA", 0x80),
];

/// Instructions with an 8-bit immediate whatever the flags.
const BYTE_IMM: [(&str, u8); 5] = [("REP", 0xC2), ("SEP", 0xE2), ("COP", 0x02), ("WDM", 0x42), ("BRK", 0x00)];

#[rustfmt::skip]
const IMPLIED: &[(&str, u8)] = &[
    ("CLC", 0x18), ("CLD", 0xD8), ("CLI", 0x58), ("CLV", 0xB8), ("SEC", 0x38), ("SED", 0xF8), ("SEI", 0x78),
    ("DEX", 0xCA), ("DEY", 0x88), ("INX", 0xE8), ("INY", 0xC8), ("NOP", 0xEA), ("PHA", 0x48), ("PHB", 0x8B),
    ("PHD", 0x0B), ("PHK", 0x4B), ("PHP", 0x08), ("PHX", 0xDA), ("PHY", 0x5A), ("PLA", 0x68), ("PLB", 0xAB),
    ("PLD", 0x2B), ("PLP", 0x28), ("PLX", 0xFA), ("PLY", 0x7A), ("RTI", 0x40), ("RTL", 0x6B), ("RTS", 0x60),
    ("STP", 0xDB), ("TAX", 0xAA), ("TAY", 0xA8), ("TCD", 0x5B), ("TCS", 0x1B), ("TDC", 0x7B), ("TSC", 0x3B),
    ("TSX", 0xBA), ("TXA", 0x8A), ("TXS", 0x9A), ("TXY", 0x9B), ("TYA", 0x98), ("TYX", 0xBB), ("WAI", 0xCB),
    ("XBA", 0xEB), ("XCE", 0xFB),
    // other names in use
    ("TAD", 0x5B), ("TAS", 0x1B), ("TDA", 0x7B), ("TSA", 0x3B), ("SWA", 0xEB), ("INA", 0x1A), ("DEA", 0x3A),
];

fn lookup<T: Copy>(table: &[(&str, T)], m: &str) -> Option<T> {
    table.iter().find(|(n, _)| *n == m).map(|(_, v)| *v)
}

/// The modes of an instruction with operands.
fn modes(m: &str) -> Option<Vec<(Mode, u8)>> {
    if let Some(base) = lookup(&GROUP1, m) {
        let mut v: Vec<(Mode, u8)> = GROUP1_MODES.iter().map(|(md, o)| (*md, base + o)).collect();
        if m == "STA" {
            v.retain(|(md, _)| *md != Imm);
        }
        return Some(v);
    }
    lookup(OTHERS, m).map(|v| v.to_vec())
}

/// What the immediate's width depends on.
fn imm_width(m: &str, ctx: &Ctx) -> usize {
    let flag = match m {
        "LDX" | "LDY" | "CPX" | "CPY" => "w65816_i16",
        _ => "w65816_a16",
    };
    if ctx.flags.get(flag).copied().unwrap_or(0) != 0 {
        2
    } else {
        1
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Force {
    None,
    Dp,
    Abs,
    Long,
}

/// The operand forms before the address size is chosen.
enum Shape {
    None,
    Acc,
    Imm(Operand),
    Addr(Operand),
    AddrX(Operand),
    AddrY(Operand),
    Sr(Operand),
    Ind(Operand),
    IndX(Operand),
    IndY(Operand),
    SrIndY(Operand),
    IndL(Operand),
    IndLY(Operand),
    Block(Operand, Operand),
}

fn sub(op: &Operand, tokens: &[crate::lexer::Token]) -> Operand {
    let span = match (tokens.first(), tokens.last()) {
        (Some(a), Some(b)) => a.span.to(b.span),
        _ => op.span,
    };
    Operand { tokens: tokens.to_vec(), span }
}

fn classify(ops: &[Operand], ctx: &Ctx, m: &str, span: Span) -> Result<Shape> {
    let bad = || bad_operands(ctx, m, span);
    let ind = |a: &Operand| -> Option<Vec<Vec<crate::lexer::Token>>> {
        a.wrapped("(", ")").map(|inner| split_commas(inner).into_iter().map(|t| t.to_vec()).collect())
    };
    Ok(match ops {
        [] => Shape::None,
        [a] if a.is("A") => Shape::Acc,
        [a] if a.starts_with("#") => Shape::Imm(sub(a, &a.tokens[1..])),
        [a] => {
            if let Some(inner) = a.wrapped("[", "]") {
                Shape::IndL(sub(a, inner))
            } else if let Some(parts) = ind(a) {
                match parts.as_slice() {
                    [e] => Shape::Ind(sub(a, e)),
                    [e, x] if x.len() == 1 && x[0].is_ident_ci("X") => Shape::IndX(sub(a, e)),
                    _ => return Err(bad()),
                }
            } else {
                Shape::Addr(a.clone())
            }
        }
        [a, r] if r.is("Y") => {
            if let Some(inner) = a.wrapped("[", "]") {
                Shape::IndLY(sub(a, inner))
            } else if let Some(parts) = ind(a) {
                match parts.as_slice() {
                    [e] => Shape::IndY(sub(a, e)),
                    [e, s] if s.len() == 1 && s[0].is_ident_ci("S") => Shape::SrIndY(sub(a, e)),
                    _ => return Err(bad()),
                }
            } else {
                Shape::AddrY(a.clone())
            }
        }
        [a, r] if r.is("X") => Shape::AddrX(a.clone()),
        [a, r] if r.is("S") => Shape::Sr(a.clone()),
        [a, b] if m == "MVN" || m == "MVP" => Shape::Block(a.clone(), b.clone()),
        _ => return Err(bad()),
    })
}

/// A block move operand: `#n` is bank n; an address gives its bank (as in ca65).
fn bank(ctx: &mut Ctx, op: &Operand) -> Result<u8> {
    if op.starts_with("#") {
        let e = sub(op, &op.tokens[1..]);
        let v = ctx.value(&e)?;
        return ctx.byte(v, e.span);
    }
    let v = ctx.value(op)?;
    if v.known && ctx.final_pass && (1..=0xff).contains(&v.v) {
        ctx.warn(op.span, format!("this is an address in bank 0: write #${:02X} for bank ${:02X}", v.v, v.v));
    }
    let a = ctx.check_range(v, 0, 0xff_ffff, op.span)?;
    Ok((a >> 16) as u8)
}

fn set_flag(ctx: &mut Ctx, flag: &'static str, on: bool) -> Result<()> {
    ctx.flags.insert(flag, on as i64);
    Ok(())
}

impl W65816 {
    /// Picks the shortest of `choices` (direct page, absolute, long) that the instruction has and
    /// the value fits, and emits it.
    #[allow(clippy::too_many_arguments)]
    fn address(&self, ctx: &mut Ctx, table: &[(Mode, u8)], choices: [Option<Mode>; 3], op: &Operand, force: Force, m: &str, span: Span) -> Result<()> {
        let mut v = ctx.value(op)?;
        // `jmp`/`jsr` to the bank the code runs in: the 16-bit form, not a long jump
        if matches!(m, "JMP" | "JSR") && force == Force::None && v.known && v.v > 0xffff && v.v >> 16 == ctx.pc() >> 16 {
            v.v &= 0xffff;
        }
        let need = match force {
            Force::Dp => 0,
            Force::Abs => 1,
            Force::Long => 2,
            Force::None if !v.known => 1,
            Force::None if (0..=0xff).contains(&v.v) => 0,
            Force::None if (0..=0xffff).contains(&v.v) => 1,
            Force::None => 2,
        };
        let have = |md: Option<Mode>| md.and_then(|md| table.iter().find(|(x, _)| *x == md).map(|(_, o)| *o));
        let pick = if force == Force::None {
            (need..3).find_map(|i| have(choices[i]).map(|o| (i, o)))
        } else {
            have(choices[need]).map(|o| (need, o))
        };
        let Some((size, opcode)) = pick else {
            return Err(if (0..3).any(|i| have(choices[i]).is_some()) {
                ctx.error(op.span, format!("{} has no form for this address size", m))
            } else {
                bad_operands(ctx, m, span)
            });
        };
        let max = [0xff, 0xffff, 0xff_ffff][size];
        let a = ctx.check_range(v, 0, max, op.span)?;
        ctx.emit_u8(opcode);
        ctx.emit(&a.to_le_bytes()[..size + 1]);
        Ok(())
    }
}

impl Cpu for W65816 {
    fn name(&self) -> &'static str {
        "65816"
    }

    fn description(&self) -> &'static str {
        "WDC 65C816 (Super Nintendo, Apple IIgs)"
    }

    fn dialect(&self) -> Dialect {
        Dialect { dollar_hex: true, percent_bin: true, at_octal: true, ..Dialect::default() }
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = GROUP1.iter().map(|x| x.0).collect();
        v.extend(OTHERS.iter().map(|x| x.0));
        v.extend(BRANCHES.iter().map(|x| x.0));
        v.extend(BYTE_IMM.iter().map(|x| x.0));
        v.extend(IMPLIED.iter().map(|x| x.0));
        v
    }

    fn begin(&self, ctx: &mut Ctx) {
        for f in ["w65816_a16", "w65816_i16", "w65816_smart", "spc700"] {
            ctx.flags.insert(f, 0);
        }
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        let on_off = |ctx: &mut Ctx, args: &[Operand]| -> Result<bool> {
            match args {
                [] => Ok(true),
                [a] if a.is("on") || a.starts_with("+") => Ok(true),
                [a] if a.is("off") || a.starts_with("-") => Ok(false),
                _ => Err(ctx.error(span, format!("'.{}' takes on or off", name))),
            }
        };
        let width = |ctx: &mut Ctx, args: &[Operand]| -> Result<bool> {
            match args.first().map(|a| ctx.value(a)) {
                Some(Ok(Value { v: 8, .. })) if args.len() == 1 => Ok(false),
                Some(Ok(Value { v: 16, .. })) if args.len() == 1 => Ok(true),
                Some(Err(e)) => Err(e),
                _ => Err(ctx.error(span, format!("'.{}' takes 8 or 16", name))),
            }
        };
        Some(match name {
            "a8" => set_flag(ctx, "w65816_a16", false),
            "a16" => set_flag(ctx, "w65816_a16", true),
            "i8" => set_flag(ctx, "w65816_i16", false),
            "i16" => set_flag(ctx, "w65816_i16", true),
            "accu" => width(ctx, args).and_then(|w| set_flag(ctx, "w65816_a16", w)),
            "index" => width(ctx, args).and_then(|w| set_flag(ctx, "w65816_i16", w)),
            "smart" => on_off(ctx, args).and_then(|s| set_flag(ctx, "w65816_smart", s)),
            "p816" => set_flag(ctx, "spc700", false),
            "spc700" => set_flag(ctx, "spc700", true),
            _ => return None,
        })
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        if ctx.flags.get("spc700").copied().unwrap_or(0) != 0 {
            return crate::cpu::spc700::encode(mnemonic, ops, span, ctx);
        }
        let (m, mut force) = match mnemonic.split_once('.') {
            Some((m, "B" | "Z")) => (m, Force::Dp),
            Some((m, "W" | "A")) => (m, Force::Abs),
            Some((m, "L" | "F")) => (m, Force::Long),
            _ => (mnemonic, Force::None),
        };
        let mut ops = ops.to_vec();
        if let Some(first) = ops.first_mut() {
            if first.tokens.len() > 2 && first.tokens[1].is_punct(":") {
                let f = [("z", Force::Dp), ("a", Force::Abs), ("f", Force::Long)]
                    .into_iter()
                    .find(|(p, _)| first.tokens[0].is_ident_ci(p));
                if let Some((_, f)) = f {
                    force = f;
                    first.tokens.drain(..2);
                }
            }
        }

        if let Some(o) = lookup(IMPLIED, m) {
            if !ops.is_empty() {
                return Err(bad_operands(ctx, m, span));
            }
            ctx.emit_u8(o);
            return Ok(());
        }
        let unsized_op = lookup(&BRANCHES, m).is_some() || lookup(&BYTE_IMM, m).is_some() || m == "BRL" || m == "PER";
        if force != Force::None && unsized_op {
            return Err(ctx.error(span, format!("{} takes no address size", m)));
        }
        if let Some(o) = lookup(&BRANCHES, m) {
            let [t] = &ops[..] else { return Err(bad_operands(ctx, m, span)) };
            let t = ctx.value(t)?;
            let d = ctx.rel8(t, ctx.pc() + 2, ops[0].span)?;
            ctx.emit(&[o, d]);
            return Ok(());
        }
        if let Some(o) = lookup(&BYTE_IMM, m) {
            let v = match &ops[..] {
                [] if m == "BRK" => None,
                [a] if a.starts_with("#") => Some(sub(a, &a.tokens[1..])),
                [a] if m != "REP" && m != "SEP" => Some(a.clone()),
                _ => return Err(bad_operands(ctx, m, span)),
            };
            ctx.emit_u8(o);
            if let Some(e) = v {
                let v = ctx.value(&e)?;
                let b = ctx.byte(v, e.span)?;
                ctx.emit_u8(b);
                if (m == "REP" || m == "SEP") && v.known && ctx.flags.get("w65816_smart").copied().unwrap_or(0) != 0 {
                    let on = m == "REP";
                    if b & 0x20 != 0 {
                        ctx.flags.insert("w65816_a16", on as i64);
                    }
                    if b & 0x10 != 0 {
                        ctx.flags.insert("w65816_i16", on as i64);
                    }
                }
            }
            return Ok(());
        }

        let Some(table) = modes(m) else {
            return Err(ctx.error(span, format!("unknown instruction '{}'", mnemonic)));
        };
        let has = |md: Mode| table.iter().find(|(x, _)| *x == md).map(|(_, o)| *o);
        let shape = match classify(&ops, ctx, m, span)? {
            // ca65 reads `jml (addr)` as the indirect long jump
            Shape::Ind(e) if m == "JML" => Shape::IndL(e),
            // `brl (x)`: the parentheses only group (elsewhere they look like an indirect mode
            // the instruction does not have, and are an error)
            Shape::Ind(_) if has(RelL).is_some() => Shape::Addr(ops[0].clone()),
            other => other,
        };
        match shape {
            Shape::None | Shape::Acc if has(Acc).is_some() => {
                ctx.emit_u8(has(Acc).unwrap());
                Ok(())
            }
            Shape::None => Err(ctx.error(span, format!("{} needs an operand", m))),
            Shape::Acc => self.address(ctx, &table, [Some(Dp), Some(Abs), Some(Long)], &ops[0], force, m, span),
            Shape::Imm(e) => {
                let o = has(Imm).ok_or_else(|| ctx.error(span, format!("{} has no immediate mode", m)))?;
                let v = ctx.value(&e)?;
                ctx.emit_u8(o);
                if imm_width(m, ctx) == 2 {
                    let w = ctx.word(v, e.span)?;
                    ctx.emit(&w.to_le_bytes());
                } else {
                    let b = ctx.byte(v, e.span)?;
                    ctx.emit_u8(b);
                }
                Ok(())
            }
            Shape::Addr(e) if has(RelL).is_some() => {
                let t = ctx.value(&e)?;
                let d = t.v - (ctx.pc() + 3);
                if t.known && ctx.final_pass && !(-0x8000..=0x7fff).contains(&d) {
                    return Err(ctx.error(e.span, format!("the target is out of range ({} bytes)", d)));
                }
                ctx.emit_u8(has(RelL).unwrap());
                ctx.emit(&(d as u16).to_le_bytes());
                Ok(())
            }
            Shape::Addr(e) => self.address(ctx, &table, [Some(Dp), Some(Abs), Some(Long)], &e, force, m, span),
            Shape::AddrX(e) => self.address(ctx, &table, [Some(DpX), Some(AbsX), Some(LongX)], &e, force, m, span),
            Shape::AddrY(e) => self.address(ctx, &table, [Some(DpY), Some(AbsY), None], &e, force, m, span),
            Shape::Ind(e) => self.address(ctx, &table, [Some(DpInd), Some(AbsInd), None], &e, force, m, span),
            Shape::IndX(e) => self.address(ctx, &table, [Some(DpIndX), Some(AbsIndX), None], &e, force, m, span),
            Shape::IndL(e) => self.address(ctx, &table, [Some(DpIndL), Some(AbsIndL), None], &e, force, m, span),
            Shape::IndY(e) => self.address(ctx, &table, [Some(DpIndY), None, None], &e, Force::Dp, m, span),
            Shape::IndLY(e) => self.address(ctx, &table, [Some(DpIndLY), None, None], &e, Force::Dp, m, span),
            Shape::Sr(e) => self.address(ctx, &table, [Some(Sr), None, None], &e, Force::Dp, m, span),
            Shape::SrIndY(e) => self.address(ctx, &table, [Some(SrIndY), None, None], &e, Force::Dp, m, span),
            Shape::Block(src, dst) => {
                let o = has(Block).ok_or_else(|| bad_operands(ctx, m, span))?;
                let s = bank(ctx, &src)?;
                let d = bank(ctx, &dst)?;
                ctx.emit(&[o, d, s]);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn asm(s: &str) -> Vec<u8> {
        match assemble_str(s, "65816", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}", f.render()),
        }
    }

    #[test]
    fn address_sizes() {
        assert_eq!(asm("lda $12"), [0xA5, 0x12]);
        assert_eq!(asm("lda $1234"), [0xAD, 0x34, 0x12]);
        assert_eq!(asm("lda $123456"), [0xAF, 0x56, 0x34, 0x12]);
        assert_eq!(asm("lda $123456,x"), [0xBF, 0x56, 0x34, 0x12]);
        assert_eq!(asm("lda a:$12"), [0xAD, 0x12, 0x00]);
        assert_eq!(asm("lda f:$12"), [0xAF, 0x12, 0x00, 0x00]);
        assert_eq!(asm("lda.l $1234"), [0xAF, 0x34, 0x12, 0x00]);
        assert_eq!(asm("jmp $12"), [0x4C, 0x12, 0x00]);
        // in the same bank, jmp and jsr stay 16-bit; in another one they become long
        assert_eq!(asm(".org $808000\nl: jsr l\njmp ($8100,x)\njmp $818000"), [0x20, 0x00, 0x80, 0x7C, 0x00, 0x81, 0x5C, 0x00, 0x80, 0x81]);
        assert!(assemble_str("lda $123456,y", "65816", &NoFs).is_err());
    }

    #[test]
    fn modes() {
        assert_eq!(asm("lda [$12],y"), [0xB7, 0x12]);
        assert_eq!(asm("lda ($12,s),y"), [0xB3, 0x12]);
        assert_eq!(asm("lda $12,s"), [0xA3, 0x12]);
        assert_eq!(asm("jml [$1234]"), [0xDC, 0x34, 0x12]);
        assert_eq!(asm("jsr ($1234,x)"), [0xFC, 0x34, 0x12]);
        assert_eq!(asm("jsl $123456"), [0x22, 0x56, 0x34, 0x12]);
        assert_eq!(asm("mvn #$01,#$02"), [0x54, 0x02, 0x01]);
        assert_eq!(asm("mvn $7E0000,$7F1234"), [0x54, 0x7F, 0x7E]);
        assert_eq!(asm("jml ($1234)"), [0xDC, 0x34, 0x12]);
        assert_eq!(asm("pei ($12)"), [0xD4, 0x12]);
        assert_eq!(asm(".org $8000\nbrl $8000"), [0x82, 0xFD, 0xFF]);
        assert_eq!(asm("inc"), [0x1A]);
        assert_eq!(asm("xba"), [0xEB]);
    }

    #[test]
    fn sound_cpu() {
        // SPC700 code assembled for $0200 of the sound RAM, stored after the 65816 code
        let src = "nop\n.spc700\n.logical $200\nl: bra l\n.endlogical\n.p816\nm: bra m";
        let out = assemble_str(src, "65816", &NoFs).unwrap();
        assert_eq!(out.bytes, [0xEA, 0x2F, 0xFE, 0x80, 0xFE]);
        assert!(out.symbols.contains(&("l".to_string(), 0x200)));
        assert!(out.symbols.contains(&("m".to_string(), 3)));
    }

    #[test]
    fn immediate_widths() {
        assert_eq!(asm("lda #$12"), [0xA9, 0x12]);
        assert_eq!(asm(".a16\nlda #$1234\nldx #$12"), [0xA9, 0x34, 0x12, 0xA2, 0x12]);
        assert_eq!(asm(".i16\nldx #$1234\n.i8\nldy #1"), [0xA2, 0x34, 0x12, 0xA0, 0x01]);
        assert!(assemble_str("lda #$1234", "65816", &NoFs).is_err());
        // .smart follows rep and sep
        assert_eq!(asm(".smart\nrep #$30\nlda #1\nldx #2\nsep #$20\nlda #3"), [0xC2, 0x30, 0xA9, 1, 0, 0xA2, 2, 0, 0xE2, 0x20, 0xA9, 3]);
        assert_eq!(asm("rep #$30\nlda #1"), [0xC2, 0x30, 0xA9, 1]);
    }
}
