//! MIPS I (R3000A), the CPU of the PlayStation, in GNU as syntax, little-endian.
//!
//! - Registers are written `$0`..`$31` or by name (`$zero`, `$at`, `$v0`, `$a0`, `$t0`,
//!   `$s0`, `$k0`, `$gp`, `$sp`, `$fp`/`$s8`, `$ra`).
//! - Instructions are emitted in source order: branch and load delay slots are never filled
//!   or reordered, as with GNU's `.set noreorder`.
//! - The GNU macros are available and expand to the same instructions: `nop`, `move`, `li`,
//!   `la`, `neg(u)`, `not`, `abs`, `mul`, `b`, `bal`, `beqz`/`bnez`, `blt`/`ble`/`bgt`/`bge`
//!   (and their `u` forms), `seq`/`sne`/`sgt`/`sle`/`sge`(`u`), `rol`/`ror`, `ulw`/`usw`,
//!   loads and stores from a label or a 32-bit address, ALU instructions with an immediate
//!   that does not fit. They use `$at` when they need a scratch register.
//! - `%hi(x)` and `%lo(x)` give the halves of an address for `lui` and a 16-bit offset (`%hi`
//!   rounds up when bit 15 is set, as the offset is sign-extended).
//! - `div rs, rt` and `divu rs, rt` are the plain instructions (GNU as adds a divide-by-zero
//!   check to the two-operand form; `div $0, rs, rt` is the same in both).
//! - The GTE (geometry coprocessor) commands are available by name (`rtps`, `rtpt`, `nclip`,
//!   `avsz3`, `mvmva sf, mx, v, cv, lm`...), as well as `cop2 n`, `mfc2`/`mtc2`/`cfc2`/`ctc2`
//!   and `lwc2`/`swc2`.
//! - Branch and jump operands are target addresses. `#` starts a comment; `.word` is 32 bits,
//!   `.half` 16; `.align n` aligns to 2^n bytes.

use crate::asm::{Ctx, Value};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::{Dialect, Token};
use crate::parse::Operand;

pub struct Mips;

pub static MIPS: Mips = Mips;

const AT: u32 = 1;
const RA: u32 = 31;

const NAMES: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "s0", "s1", "s2", "s3", "s4", "s5", "s6",
    "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp", "ra",
];

fn reg_name(s: &str) -> Option<u32> {
    let n = s.strip_prefix('$')?.to_ascii_lowercase();
    if n.bytes().all(|b| b.is_ascii_digit()) && !n.is_empty() {
        if n.len() > 1 && n.starts_with('0') {
            return None;
        }
        let v: u32 = n.parse().ok()?;
        return (v < 32).then_some(v);
    }
    if n == "s8" {
        return Some(30);
    }
    NAMES.iter().position(|x| *x == n).map(|i| i as u32)
}

// ------------------------------------------------------------------------------- operands

#[derive(Clone, Copy, Debug)]
enum Arg<'a> {
    Reg(u32),
    /// An expression: a value, an address or a branch target (possibly `%hi(x)`/`%lo(x)`).
    Imm(&'a [Token]),
    /// `offset($base)`; the offset may be empty.
    Mem(&'a [Token], u32),
}

#[derive(Clone, Copy)]
struct A<'a> {
    arg: Arg<'a>,
    span: Span,
}

fn classify<'a>(op: &'a Operand, ctx: &Ctx) -> Result<A<'a>> {
    let t = &op.tokens[..];
    let span = op.span;
    if t.is_empty() {
        return Err(ctx.error(span, "missing operand"));
    }
    if let [x] = t {
        if let Some(r) = x.ident().and_then(reg_name) {
            return Ok(A { arg: Arg::Reg(r), span });
        }
        if x.ident().is_some_and(|s| s.starts_with('$')) {
            return Err(ctx.error(span, format!("unknown register '{}'", x.ident().unwrap())));
        }
    }
    // offset($reg)
    if let [.., open, r, close] = t {
        if open.is_punct("(") && close.is_punct(")") {
            if let Some(base) = r.ident().and_then(reg_name) {
                return Ok(A { arg: Arg::Mem(&t[..t.len() - 3], base), span });
            }
        }
    }
    Ok(A { arg: Arg::Imm(t), span })
}

/// How a 16-bit field was written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Half {
    /// A plain value, range checked.
    Plain,
    /// `%hi(x)` or `%lo(x)`: already reduced to 16 bits.
    Part,
}

fn split_reloc(t: &[Token]) -> Option<(&str, &[Token])> {
    match t {
        [p, name, open, inner @ .., close] if p.is_punct("%") && open.is_punct("(") && close.is_punct(")") => {
            let n = name.ident()?;
            let n = if n.eq_ignore_ascii_case("hi") {
                "hi"
            } else if n.eq_ignore_ascii_case("lo") {
                "lo"
            } else {
                return None;
            };
            Some((n, inner))
        }
        _ => None,
    }
}

/// High half for `lui` when the low half is added sign-extended.
fn hi(v: i64) -> u32 {
    ((v as u32).wrapping_add(0x8000) >> 16) & 0xFFFF
}

fn lo(v: i64) -> u32 {
    v as u32 & 0xFFFF
}

struct Ins<'c, 'a, 'b> {
    ctx: &'c mut Ctx<'b>,
    args: Vec<A<'a>>,
    span: Span,
    m: &'c str,
}

impl<'c, 'a, 'b> Ins<'c, 'a, 'b> {
    fn bad(&self) -> crate::diag::Diagnostic {
        bad_operands(self.ctx, self.m, self.span)
    }

    fn count(&self, n: usize) -> Result<()> {
        if self.args.len() != n {
            return Err(self.ctx.error(self.span, format!("{} takes {} operand{}", self.m.to_ascii_lowercase(), n, if n == 1 { "" } else { "s" })));
        }
        Ok(())
    }

    fn reg(&self, i: usize) -> Result<u32> {
        match self.args.get(i).map(|a| a.arg) {
            Some(Arg::Reg(r)) => Ok(r),
            Some(_) => Err(self.ctx.error(self.args[i].span, "expected a register")),
            None => Err(self.bad()),
        }
    }

    fn is_reg(&self, i: usize) -> bool {
        matches!(self.args.get(i).map(|a| a.arg), Some(Arg::Reg(_)))
    }

    fn is_imm(&self, i: usize) -> bool {
        matches!(self.args.get(i).map(|a| a.arg), Some(Arg::Imm(_)))
    }

    /// A coprocessor register: `$n` or a plain number 0..31.
    fn creg(&mut self, i: usize) -> Result<u32> {
        match self.args.get(i).map(|a| a.arg) {
            Some(Arg::Reg(r)) => Ok(r),
            Some(Arg::Imm(t)) => {
                let v = self.ctx.value_of(t, self.args[i].span)?;
                Ok(self.ctx.check_range(v, 0, 31, self.args[i].span)? as u32)
            }
            _ => Err(self.bad()),
        }
    }

    fn value(&mut self, i: usize) -> Result<Value> {
        match self.args[i].arg {
            Arg::Imm(t) => self.ctx.value_of(t, self.args[i].span),
            _ => Err(self.ctx.error(self.args[i].span, "expected a value")),
        }
    }

    fn labelled(&self, i: usize) -> bool {
        match self.args[i].arg {
            Arg::Imm(t) | Arg::Mem(t, _) => self.ctx.mentions_label(t),
            Arg::Reg(_) => false,
        }
    }

    /// A 16-bit immediate field: `%hi`/`%lo`, or a value checked against `min..=max`.
    fn half(&mut self, t: &[Token], span: Span, min: i64, max: i64) -> Result<(u32, Half)> {
        if t.is_empty() {
            return Ok((0, Half::Plain));
        }
        if let Some((kind, inner)) = split_reloc(t) {
            let v = self.ctx.value_of(inner, span)?;
            return Ok((if kind == "hi" { hi(v.v) } else { lo(v.v) }, Half::Part));
        }
        let v = self.ctx.value_of(t, span)?;
        Ok((self.ctx.check_range(v, min, max, span)? as u32 & 0xFFFF, Half::Plain))
    }

    fn emit(&mut self, w: u32) {
        self.ctx.emit_u32(w);
    }

    fn r(&mut self, funct: u32, rs: u32, rt: u32, rd: u32, sa: u32) {
        self.emit(rs << 21 | rt << 16 | rd << 11 | sa << 6 | funct);
    }

    fn i(&mut self, op: u32, rs: u32, rt: u32, imm: u32) {
        self.emit(op << 26 | rs << 21 | rt << 16 | (imm & 0xFFFF));
    }

    /// A branch from the next instruction's address to `target`.
    fn branch(&mut self, op: u32, rs: u32, rt: u32, target: Value, span: Span) -> Result<()> {
        let off = target.v - (self.ctx.cursor() + 4);
        if self.ctx.final_pass && off % 4 != 0 {
            return Err(self.ctx.error(span, "the branch target is not word aligned"));
        }
        let off = self.ctx.check_range(Value { v: off, known: target.known }, -0x20000, 0x1FFFC, span).map_err(|_| {
            self.ctx.error(span, format!("branch target out of range ({} bytes away, limit is -131072..131068)", off))
        })?;
        self.i(op, rs, rt, (off >> 2) as u32);
        Ok(())
    }

    fn target(&mut self, i: usize) -> Result<Value> {
        match self.args.get(i).map(|a| a.arg) {
            Some(Arg::Imm(t)) => self.ctx.value_of(t, self.args[i].span),
            _ => Err(self.ctx.error(self.args.get(i).map_or(self.span, |a| a.span), "expected a branch target")),
        }
    }

    /// `li rd, v` for a constant, with the shortest sequence.
    fn li(&mut self, rd: u32, v: i64) {
        let s = v as u32 as i32 as i64;
        let u = v as u32;
        if (-0x8000..0x8000).contains(&s) {
            self.i(0x09, 0, rd, s as u32);
        } else if u <= 0xFFFF {
            self.i(0x0D, 0, rd, u);
        } else if u & 0xFFFF == 0 {
            self.i(0x0F, 0, rd, u >> 16);
        } else {
            self.i(0x0F, 0, rd, u >> 16);
            self.i(0x0D, rd, rd, u & 0xFFFF);
        }
    }

    /// `li` for a value that may be a label: labels always take `lui` + `addiu`, so that the
    /// size does not depend on where the code ends up.
    fn load(&mut self, rd: u32, v: i64, labelled: bool) {
        if labelled {
            self.i(0x0F, 0, rd, hi(v));
            self.i(0x09, rd, rd, lo(v));
        } else {
            self.li(rd, v);
        }
    }

    fn u32_value(&self, v: Value, span: Span) -> Result<i64> {
        self.ctx.check_range(v, -(1 << 31), (1 << 32) - 1, span)
    }
}

// ------------------------------------------------------------------------------- encoder

/// R-type ALU instructions with three registers: (name, funct, immediate opcode, the
/// immediate is unsigned, the immediate form negates the value).
const ALU: &[(&str, u32, Option<u32>, bool, bool)] = &[
    ("ADD", 0x20, Some(0x08), false, false),
    ("ADDU", 0x21, Some(0x09), false, false),
    ("SUB", 0x22, Some(0x08), false, true),
    ("SUBU", 0x23, Some(0x09), false, true),
    ("AND", 0x24, Some(0x0C), true, false),
    ("OR", 0x25, Some(0x0D), true, false),
    ("XOR", 0x26, Some(0x0E), true, false),
    ("NOR", 0x27, None, true, false),
    ("SLT", 0x2A, Some(0x0A), false, false),
    ("SLTU", 0x2B, Some(0x0B), false, false),
];

/// I-type ALU instructions: (name, opcode, unsigned immediate).
const ALU_IMM: &[(&str, u32, bool)] = &[
    ("ADDI", 0x08, false),
    ("ADDIU", 0x09, false),
    ("SLTI", 0x0A, false),
    ("SLTIU", 0x0B, false),
    ("ANDI", 0x0C, true),
    ("ORI", 0x0D, true),
    ("XORI", 0x0E, true),
];

/// Loads and stores: (name, opcode, is a load into a general register, coprocessor 2 register).
const MEM: &[(&str, u32, bool, bool)] = &[
    ("LB", 0x20, true, false),
    ("LH", 0x21, true, false),
    // lwl/lwr merge into the target register, so it cannot hold the address
    ("LWL", 0x22, false, false),
    ("LW", 0x23, true, false),
    ("LBU", 0x24, true, false),
    ("LHU", 0x25, true, false),
    ("LWR", 0x26, false, false),
    ("SB", 0x28, false, false),
    ("SH", 0x29, false, false),
    ("SWL", 0x2A, false, false),
    ("SW", 0x2B, false, false),
    ("SWR", 0x2E, false, false),
    ("LWC2", 0x32, false, true),
    ("SWC2", 0x3A, false, true),
];

/// Branches on one register: (name, opcode, rt field).
const BRANCH1: &[(&str, u32, u32)] = &[("BLTZ", 1, 0), ("BGEZ", 1, 1), ("BLTZAL", 1, 0x10), ("BGEZAL", 1, 0x11), ("BLEZ", 6, 0), ("BGTZ", 7, 0)];

/// GTE commands: (name, command number, takes `sf`/`lm` operands). The `sf` bit defaults to
/// 1 (results shifted by 12 bits), `lm` to 0.
const GTE: &[(&str, u32, bool)] = &[
    ("RTPS", 0x01, true),
    ("NCLIP", 0x06, false),
    ("OP", 0x0C, true),
    ("DPCS", 0x10, true),
    ("INTPL", 0x11, true),
    ("NCDS", 0x13, true),
    ("CDP", 0x14, true),
    ("NCDT", 0x16, true),
    ("NCCS", 0x1B, true),
    ("CC", 0x1C, true),
    ("NCS", 0x1E, true),
    ("NCT", 0x20, true),
    ("SQR", 0x28, true),
    ("DCPL", 0x29, true),
    ("DPCT", 0x2A, true),
    ("AVSZ3", 0x2D, false),
    ("AVSZ4", 0x2E, false),
    ("RTPT", 0x30, true),
    ("GPF", 0x3D, true),
    ("GPL", 0x3E, true),
    ("NCCT", 0x3F, true),
];

const OTHERS: &[&str] = &[
    "SLL", "SRL", "SRA", "SLLV", "SRLV", "SRAV", "JR", "JALR", "SYSCALL", "BREAK", "MFHI", "MTHI", "MFLO", "MTLO", "MULT", "MULTU", "DIV", "DIVU", "J",
    "JAL", "BEQ", "BNE", "LUI", "MFC0", "MTC0", "RFE", "MFC2", "MTC2", "CFC2", "CTC2", "COP2", "MVMVA", "NOP", "MOVE", "LI", "LA", "NEG", "NEGU", "NOT",
    "ABS", "MUL", "B", "BAL", "BEQZ", "BNEZ", "BLT", "BLE", "BGT", "BGE", "BLTU", "BLEU", "BGTU", "BGEU", "SEQ", "SNE", "SGT", "SLE", "SGE", "SGTU",
    "SLEU", "SGEU", "ROL", "ROR", "ULW", "USW",
];

/// Branches and jumps, real and macro: the instruction after them is in their delay slot.
fn is_jump(m: &str) -> bool {
    (m.starts_with('B') && m != "BREAK") || matches!(m, "J" | "JAL" | "JR" | "JALR")
}

fn encode(m: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    let mut args = Vec::with_capacity(ops.len());
    for o in ops {
        args.push(classify(o, ctx)?);
    }
    let mut i = Ins { ctx, args, span, m };

    if let Some(&(_, funct, imm_op, unsigned, negate)) = ALU.iter().find(|a| a.0 == m) {
        return alu(&mut i, funct, imm_op, unsigned, negate);
    }
    if let Some(&(_, op, unsigned)) = ALU_IMM.iter().find(|a| a.0 == m) {
        let (rt, rs, k) = match i.args.len() {
            3 => (i.reg(0)?, i.reg(1)?, 2),
            2 => (i.reg(0)?, i.reg(0)?, 1),
            _ => return Err(i.bad()),
        };
        let Arg::Imm(t) = i.args[k].arg else { return Err(i.bad()) };
        let (min, max) = if unsigned { (0, 0xFFFF) } else { (-0x8000, 0x7FFF) };
        let (v, _) = i.half(t, i.args[k].span, min, max)?;
        i.i(op, rs, rt, v);
        return Ok(());
    }
    if let Some(&(_, op, load, cop)) = MEM.iter().find(|a| a.0 == m) {
        i.count(2)?;
        let rt = if cop { i.creg(0)? } else { i.reg(0)? };
        return memory(&mut i, op, rt, if load && !cop && rt != 0 { rt } else { AT });
    }
    if let Some(&(_, op, rt)) = BRANCH1.iter().find(|a| a.0 == m) {
        i.count(2)?;
        let rs = i.reg(0)?;
        let t = i.target(1)?;
        return i.branch(op, rs, rt, t, i.args[1].span);
    }
    if let Some(&(_, cmd, flags)) = GTE.iter().find(|a| a.0 == m) {
        let (sf, lm) = if flags {
            let sf = if i.args.is_empty() { 1 } else { gte_field(&mut i, 0, 1)? };
            let lm = if i.args.len() > 1 { gte_field(&mut i, 1, 1)? } else { 0 };
            if i.args.len() > 2 {
                return Err(i.bad());
            }
            (sf, lm)
        } else {
            i.count(0)?;
            (0, 0)
        };
        i.emit(0x4A00_0000 | sf << 19 | lm << 10 | cmd);
        return Ok(());
    }

    match m {
        "SLL" | "SRL" | "SRA" => {
            let funct = match m {
                "SLL" => 0,
                "SRL" => 2,
                _ => 3,
            };
            let (rd, rt, k) = match i.args.len() {
                3 => (i.reg(0)?, i.reg(1)?, 2),
                2 => (i.reg(0)?, i.reg(0)?, 1),
                _ => return Err(i.bad()),
            };
            if let Arg::Reg(rs) = i.args[k].arg {
                i.r(funct + 4, rs, rt, rd, 0);
            } else {
                let v = i.value(k)?;
                let sa = i.ctx.check_range(v, 0, 31, i.args[k].span)? as u32;
                i.r(funct, 0, rt, rd, sa);
            }
        }
        "SLLV" | "SRLV" | "SRAV" => {
            let funct = match m {
                "SLLV" => 4,
                "SRLV" => 6,
                _ => 7,
            };
            let (rd, rt, rs) = match i.args.len() {
                3 => (i.reg(0)?, i.reg(1)?, i.reg(2)?),
                2 => (i.reg(0)?, i.reg(0)?, i.reg(1)?),
                _ => return Err(i.bad()),
            };
            i.r(funct, rs, rt, rd, 0);
        }
        "ROL" | "ROR" => {
            i.count(3)?;
            let (rd, rs) = (i.reg(0)?, i.reg(1)?);
            let (left, right) = if m == "ROL" { (0, 2) } else { (2, 0) };
            if let Arg::Reg(rt) = i.args[2].arg {
                i.r(0x23, 0, rt, AT, 0); // negu $at, rt
                i.r(right + 4, AT, rs, AT, 0);
                i.r(left + 4, rt, rs, rd, 0);
            } else {
                let v = i.value(2)?;
                let n = i.ctx.check_range(v, 0, 31, i.args[2].span)? as u32;
                if n == 0 {
                    i.r(2, 0, rs, rd, 0); // srl rd, rs, 0
                    return Ok(());
                }
                i.r(left, 0, rs, AT, n);
                i.r(right, 0, rs, rd, 32 - n);
            }
            i.r(0x25, rd, AT, rd, 0);
        }
        "JR" => {
            i.count(1)?;
            let rs = i.reg(0)?;
            i.r(0x08, rs, 0, 0, 0);
        }
        "JALR" => {
            let (rd, rs) = match i.args.len() {
                1 => (RA, i.reg(0)?),
                2 => (i.reg(0)?, i.reg(1)?),
                _ => return Err(i.bad()),
            };
            jalr(&mut i, rd, rs)?;
        }
        "SYSCALL" | "BREAK" => {
            let funct = if m == "SYSCALL" { 0x0C } else { 0x0D };
            let mut code = 0u32;
            match i.args.len() {
                0 => {}
                1 => {
                    let v = i.value(0)?;
                    let max = if m == "SYSCALL" { 0xF_FFFF } else { 0x3FF };
                    let n = i.ctx.check_range(v, 0, max, i.args[0].span)? as u32;
                    code = if m == "SYSCALL" { n << 6 } else { n << 16 };
                }
                2 if m == "BREAK" => {
                    let a = i.value(0)?;
                    let a = i.ctx.check_range(a, 0, 0x3FF, i.args[0].span)? as u32;
                    let b = i.value(1)?;
                    let b = i.ctx.check_range(b, 0, 0x3FF, i.args[1].span)? as u32;
                    code = a << 16 | b << 6;
                }
                _ => return Err(i.bad()),
            }
            i.emit(code | funct);
        }
        "MFHI" | "MFLO" => {
            i.count(1)?;
            let rd = i.reg(0)?;
            i.r(if m == "MFHI" { 0x10 } else { 0x12 }, 0, 0, rd, 0);
        }
        "MTHI" | "MTLO" => {
            i.count(1)?;
            let rs = i.reg(0)?;
            i.r(if m == "MTHI" { 0x11 } else { 0x13 }, rs, 0, 0, 0);
        }
        "MULT" | "MULTU" | "DIV" | "DIVU" => {
            let funct = match m {
                "MULT" => 0x18,
                "MULTU" => 0x19,
                "DIV" => 0x1A,
                _ => 0x1B,
            };
            let (rs, rt) = match i.args.len() {
                2 => (i.reg(0)?, i.reg(1)?),
                3 if i.is_reg(0) && i.reg(0)? == 0 => (i.reg(1)?, i.reg(2)?),
                3 => {
                    return Err(i.ctx.error(span, format!("{} has two operands: the result is in hi and lo (use mflo)", m.to_ascii_lowercase())));
                }
                _ => return Err(i.bad()),
            };
            i.r(funct, rs, rt, 0, 0);
        }
        "MUL" => {
            i.count(3)?;
            let (rd, rs, rt) = (i.reg(0)?, i.reg(1)?, i.reg(2)?);
            i.r(0x19, rs, rt, 0, 0);
            i.r(0x12, 0, 0, rd, 0);
        }
        "J" | "JAL" => {
            if i.is_reg(0) {
                return match (m, i.args.len()) {
                    ("J", 1) => {
                        let rs = i.reg(0)?;
                        i.r(0x08, rs, 0, 0, 0);
                        Ok(())
                    }
                    ("JAL", 1) => {
                        let rs = i.reg(0)?;
                        jalr(&mut i, RA, rs)
                    }
                    ("JAL", 2) => {
                        let (rd, rs) = (i.reg(0)?, i.reg(1)?);
                        jalr(&mut i, rd, rs)
                    }
                    _ => Err(i.bad()),
                };
            }
            i.count(1)?;
            let t = i.target(0)?;
            let a = i.u32_value(t, i.args[0].span)? as u32;
            let next = (i.ctx.cursor() + 4) as u32;
            if i.ctx.final_pass {
                if !a.is_multiple_of(4) {
                    return Err(i.ctx.error(i.args[0].span, "the jump target is not word aligned"));
                }
                if a & 0xF000_0000 != next & 0xF000_0000 {
                    return Err(i.ctx.error(i.args[0].span, "the jump target is in another 256 MiB region (use jr)"));
                }
            }
            i.emit((if m == "J" { 2 } else { 3 }) << 26 | (a & 0x0FFF_FFFF) >> 2);
        }
        "BEQ" | "BNE" => {
            i.count(3)?;
            let op = if m == "BEQ" { 4 } else { 5 };
            let rs = i.reg(0)?;
            let rt = compare_reg(&mut i, 1)?;
            let t = i.target(2)?;
            i.branch(op, rs, rt, t, i.args[2].span)?;
        }
        "B" => {
            i.count(1)?;
            let t = i.target(0)?;
            i.branch(4, 0, 0, t, i.args[0].span)?;
        }
        "BAL" => {
            i.count(1)?;
            let t = i.target(0)?;
            i.branch(1, 0, 0x11, t, i.args[0].span)?;
        }
        "BEQZ" | "BNEZ" => {
            i.count(2)?;
            let rs = i.reg(0)?;
            let t = i.target(1)?;
            i.branch(if m == "BEQZ" { 4 } else { 5 }, rs, 0, t, i.args[1].span)?;
        }
        "BLT" | "BLE" | "BGT" | "BGE" | "BLTU" | "BLEU" | "BGTU" | "BGEU" => compare_branch(&mut i)?,
        "SEQ" | "SNE" | "SGT" | "SLE" | "SGE" | "SGTU" | "SLEU" | "SGEU" => {
            i.count(3)?;
            let (rd, rs, rt) = (i.reg(0)?, i.reg(1)?, i.reg(2)?);
            let slt = if m.ends_with('U') { 0x2B } else { 0x2A };
            match m {
                "SEQ" => {
                    i.r(0x26, rs, rt, rd, 0);
                    i.i(0x0B, rd, rd, 1);
                }
                "SNE" => {
                    i.r(0x26, rs, rt, rd, 0);
                    i.r(0x2B, 0, rd, rd, 0);
                }
                "SGT" | "SGTU" => i.r(slt, rt, rs, rd, 0),
                "SLE" | "SLEU" => {
                    i.r(slt, rt, rs, rd, 0);
                    i.i(0x0E, rd, rd, 1);
                }
                _ => {
                    i.r(slt, rs, rt, rd, 0);
                    i.i(0x0E, rd, rd, 1);
                }
            }
        }
        "LUI" => {
            i.count(2)?;
            let rt = i.reg(0)?;
            let Arg::Imm(t) = i.args[1].arg else { return Err(i.bad()) };
            let (v, _) = i.half(t, i.args[1].span, 0, 0xFFFF)?;
            i.i(0x0F, 0, rt, v);
        }
        "LI" | "LA" => {
            i.count(2)?;
            let rd = i.reg(0)?;
            match i.args[1].arg {
                Arg::Imm(t) => {
                    let v = i.ctx.value_of(t, i.args[1].span)?;
                    let v = i.u32_value(v, i.args[1].span)?;
                    let l = i.labelled(1);
                    i.load(rd, v, l);
                }
                Arg::Mem(t, base) if m == "LA" => {
                    let v = if t.is_empty() { Value { v: 0, known: true } } else { i.ctx.value_of(t, i.args[1].span)? };
                    let v = i.u32_value(v, i.args[1].span)?;
                    let s = v as u32 as i32 as i64;
                    if !i.labelled(1) && (-0x8000..0x8000).contains(&s) {
                        i.i(0x09, base, rd, s as u32);
                    } else {
                        let tmp = if rd == base { AT } else { rd };
                        let l = i.labelled(1);
                        i.load(tmp, v, l);
                        i.r(0x21, tmp, base, rd, 0);
                    }
                }
                _ => return Err(i.bad()),
            }
        }
        "MOVE" => {
            i.count(2)?;
            let (rd, rs) = (i.reg(0)?, i.reg(1)?);
            i.r(0x25, rs, 0, rd, 0);
        }
        "NEG" | "NEGU" | "NOT" => {
            let (rd, rs) = match i.args.len() {
                2 => (i.reg(0)?, i.reg(1)?),
                1 => (i.reg(0)?, i.reg(0)?),
                _ => return Err(i.bad()),
            };
            match m {
                "NEG" => i.r(0x22, 0, rs, rd, 0),
                "NEGU" => i.r(0x23, 0, rs, rd, 0),
                _ => i.r(0x27, rs, 0, rd, 0),
            }
        }
        "ABS" => {
            let (rd, rs) = match i.args.len() {
                2 => (i.reg(0)?, i.reg(1)?),
                1 => (i.reg(0)?, i.reg(0)?),
                _ => return Err(i.bad()),
            };
            if rd == rs {
                i.i(1, rs, 1, 2); // bgez rs, past the neg
                i.emit(0); // nop
            } else {
                i.i(1, rs, 1, 2);
                i.r(0x25, rs, 0, rd, 0); // move in the delay slot
            }
            i.r(0x22, 0, rs, rd, 0);
        }
        "ULW" | "USW" => {
            i.count(2)?;
            let rt = i.reg(0)?;
            let Arg::Mem(t, base) = i.args[1].arg else { return Err(i.bad()) };
            let v = if t.is_empty() { Value { v: 0, known: true } } else { i.ctx.value_of(t, i.args[1].span)? };
            let off = i.ctx.check_range(v, -0x8000, 0x7FFC, i.args[1].span)?;
            let (left, right) = if m == "ULW" { (0x22, 0x26) } else { (0x2A, 0x2E) };
            i.i(left, base, rt, (off + 3) as u32);
            i.i(right, base, rt, off as u32);
        }
        "MFC0" | "MTC0" | "MFC2" | "MTC2" | "CFC2" | "CTC2" => {
            i.count(2)?;
            let rt = i.reg(0)?;
            let rd = i.creg(1)?;
            let (cop, sub) = match m {
                "MFC0" => (0x10, 0),
                "MTC0" => (0x10, 4),
                "MFC2" => (0x12, 0),
                "CFC2" => (0x12, 2),
                "MTC2" => (0x12, 4),
                _ => (0x12, 6),
            };
            i.emit(cop << 26 | sub << 21 | rt << 16 | rd << 11);
        }
        "RFE" => {
            i.count(0)?;
            i.emit(0x4200_0010);
        }
        "COP2" | "C2" => {
            i.count(1)?;
            let v = i.value(0)?;
            let n = i.ctx.check_range(v, 0, 0x1FF_FFFF, i.args[0].span)? as u32;
            i.emit(0x4A00_0000 | n);
        }
        "MVMVA" => {
            // mvmva sf, mx, v, cv, lm
            i.count(5)?;
            let sf = gte_field(&mut i, 0, 1)?;
            let mx = gte_field(&mut i, 1, 3)?;
            let v = gte_field(&mut i, 2, 3)?;
            let cv = gte_field(&mut i, 3, 3)?;
            let lm = gte_field(&mut i, 4, 1)?;
            i.emit(0x4A00_0000 | sf << 19 | mx << 17 | v << 15 | cv << 13 | lm << 10 | 0x12);
        }
        "NOP" => {
            i.count(0)?;
            i.emit(0);
        }
        _ => return Err(i.ctx.error(span, format!("unknown instruction '{}'", m.to_ascii_lowercase()))),
    }
    Ok(())
}

fn jalr(i: &mut Ins, rd: u32, rs: u32) -> Result<()> {
    if rd == rs {
        return Err(i.ctx.error(i.span, "jalr cannot link into the register it jumps through"));
    }
    i.r(0x09, rs, 0, rd, 0);
    Ok(())
}

fn gte_field(i: &mut Ins, k: usize, max: i64) -> Result<u32> {
    let v = i.value(k)?;
    Ok(i.ctx.check_range(v, 0, max, i.args[k].span)? as u32)
}

/// The register a value is compared with: a register, `$0` for zero, or `$at` loaded with
/// the value.
fn compare_reg(i: &mut Ins, k: usize) -> Result<u32> {
    match i.args[k].arg {
        Arg::Reg(r) => Ok(r),
        Arg::Imm(_) => {
            let v = i.value(k)?;
            let v = i.u32_value(v, i.args[k].span)?;
            let l = i.labelled(k);
            if v == 0 && !l {
                return Ok(0);
            }
            i.load(AT, v, l);
            Ok(AT)
        }
        Arg::Mem(..) => Err(i.bad()),
    }
}

fn alu(i: &mut Ins, funct: u32, imm_op: Option<u32>, unsigned: bool, negate: bool) -> Result<()> {
    let (rd, rs, k) = match i.args.len() {
        3 => (i.reg(0)?, i.reg(1)?, 2),
        2 => (i.reg(0)?, i.reg(0)?, 1),
        _ => return Err(i.bad()),
    };
    match i.args[k].arg {
        Arg::Reg(rt) => i.r(funct, rs, rt, rd, 0),
        Arg::Imm(t) => {
            if let (Some(op), Some(_)) = (imm_op, split_reloc(t)) {
                let (v, _) = i.half(t, i.args[k].span, 0, 0)?;
                i.i(op, rs, rd, v);
                return Ok(());
            }
            let v = i.ctx.value_of(t, i.args[k].span)?;
            let v = i.u32_value(v, i.args[k].span)?;
            let n = if negate { (v as u32).wrapping_neg() as i64 } else { v };
            let s = n as u32 as i32 as i64;
            let fits = if unsigned { (0..=0xFFFF).contains(&n) } else { (-0x8000..0x8000).contains(&s) };
            match imm_op {
                Some(op) if fits && !i.labelled(k) => i.i(op, rs, rd, n as u32),
                // nor with an immediate: ori, then invert
                None if (0..=0xFFFF).contains(&n) && !i.labelled(k) => {
                    i.i(0x0D, rs, rd, n as u32);
                    i.r(funct, rd, 0, rd, 0);
                }
                _ => {
                    let l = i.labelled(k);
                    i.load(AT, v, l);
                    i.r(funct, rs, AT, rd, 0);
                }
            }
        }
        Arg::Mem(..) => return Err(i.bad()),
    }
    Ok(())
}

/// `lw rt, ...`: `off(base)`, `(base)`, an address, or `label(base)`. `tmp` is the scratch
/// register for the address when it needs `lui` (the target register for loads, as GNU as).
fn memory(i: &mut Ins, op: u32, rt: u32, tmp: u32) -> Result<()> {
    let (t, base) = match i.args[1].arg {
        Arg::Mem(t, base) => (t, base),
        Arg::Imm(t) => (t, 0),
        Arg::Reg(_) => return Err(i.bad()),
    };
    let span = i.args[1].span;
    if split_reloc(t).is_some() {
        let (v, _) = i.half(t, span, 0, 0)?;
        i.i(op, base, rt, v);
        return Ok(());
    }
    let v = if t.is_empty() { Value { v: 0, known: true } } else { i.ctx.value_of(t, span)? };
    let v = i.u32_value(v, span)?;
    let s = v as u32 as i32 as i64;
    if !i.labelled(1) && (-0x8000..0x8000).contains(&s) {
        i.i(op, base, rt, s as u32);
        return Ok(());
    }
    i.i(0x0F, 0, tmp, hi(v));
    if base != 0 {
        i.r(0x21, tmp, base, tmp, 0);
    }
    i.i(op, tmp, rt, lo(v));
    Ok(())
}

/// `blt rs, rt|imm, target` and friends, through `slt`/`sltu` into `$at`; comparisons whose
/// result is known, or that are with zero, take a single instruction (or a `nop` for a branch
/// that is never taken).
fn compare_branch(i: &mut Ins) -> Result<()> {
    i.count(3)?;
    let m = i.m;
    let unsigned = m.ends_with('U');
    let kind = &m[1..3]; // LT, LE, GT, GE
    let rs = i.reg(0)?;
    let t = i.target(2)?;
    let tspan = i.args[2].span;
    if i.is_reg(1) {
        let rt = i.reg(1)?;
        if rt == 0 || rs == 0 {
            let (r, k) = if rt == 0 { (rs, kind) } else { (rt, flip(kind)) };
            return zero_branch(i, r, k, unsigned, rt != 0, t, tspan);
        }
        let slt = if unsigned { 0x2B } else { 0x2A };
        let (a, b) = if kind == "LT" || kind == "GE" { (rs, rt) } else { (rt, rs) };
        i.r(slt, a, b, AT, 0);
        let op = if kind == "LT" || kind == "GT" { 5 } else { 4 };
        return i.branch(op, AT, 0, t, tspan);
    }
    if !i.is_imm(1) {
        return Err(i.bad());
    }
    let labelled = i.labelled(1);
    let v = i.value(1)?;
    let v = i.u32_value(v, i.args[1].span)?;
    let v = if unsigned { v as u32 as i64 } else { v as u32 as i32 as i64 };
    if !labelled {
        if v == 0 {
            return zero_branch(i, rs, kind, unsigned, false, t, tspan);
        }
        if (kind == "LE" || kind == "GT") && v == if unsigned { 0xFFFF_FFFF } else { 0x7FFF_FFFF } {
            // always (LE) or never (GT) true
            return if kind == "LE" { i.branch(4, 0, 0, t, tspan) } else { i.emit(0); Ok(()) };
        }
        if !unsigned && v == -1 && (kind == "LE" || kind == "GT") {
            // rs <= -1 is rs < 0
            return zero_branch(i, rs, if kind == "LE" { "LT" } else { "GE" }, false, false, t, tspan);
        }
    }
    // rs <= v  is  rs < v + 1
    let (limit, take_if_less) = match kind {
        "LT" => (v, true),
        "GE" => (v, false),
        "LE" => (v + 1, true),
        _ => (v + 1, false),
    };
    // the immediate of slti/sltiu is sign-extended, also for the unsigned comparison
    let s = limit as u32 as i32 as i64;
    if (-0x8000..0x8000).contains(&s) && !labelled {
        i.i(if unsigned { 0x0B } else { 0x0A }, rs, AT, s as u32);
    } else {
        i.load(AT, limit, labelled);
        i.r(if unsigned { 0x2B } else { 0x2A }, rs, AT, AT, 0);
    }
    i.branch(if take_if_less { 5 } else { 4 }, AT, 0, t, tspan)
}

/// `r` compared with zero (`zero_first`: written `$0, r`, which beq/bne keep).
fn zero_branch(i: &mut Ins, r: u32, kind: &str, unsigned: bool, zero_first: bool, t: Value, span: Span) -> Result<()> {
    if unsigned {
        let (rs, rt) = if zero_first { (0, r) } else { (r, 0) };
        return match kind {
            "LT" => {
                i.emit(0); // never
                Ok(())
            }
            "GE" => i.branch(4, 0, 0, t, span), // always
            "LE" => i.branch(4, rs, rt, t, span),
            _ => i.branch(5, rs, rt, t, span),
        };
    }
    let (op, rt) = match kind {
        "LT" => (1, 0),
        "GE" => (1, 1),
        "GT" => (7, 0),
        _ => (6, 0),
    };
    i.branch(op, r, rt, t, span)
}

fn flip(k: &str) -> &'static str {
    match k {
        "LT" => "GT",
        "GT" => "LT",
        "LE" => "GE",
        _ => "LE",
    }
}

impl Cpu for Mips {
    fn name(&self) -> &'static str {
        "mips"
    }

    fn description(&self) -> &'static str {
        "MIPS I / R3000A, little-endian, with the GTE (PlayStation)"
    }

    fn dialect(&self) -> Dialect {
        Dialect {
            dollar_hex: false,
            dollar_ident: true,
            percent_bin: false,
            hash_comment: true,
            end_names_function: true,
            semicolon_separator: true,
            numeric_labels: true,
            ..Dialect::default()
        }
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        let start = ctx.cursor();
        let in_delay_slot = ctx.flags.get("mips_delay_slot") == Some(&start);
        encode(mnemonic, ops, span, ctx)?;
        let words = (ctx.cursor() - start) / 4;
        // a macro that becomes several instructions in a delay slot only has its first one
        // run before the jump (GNU as warns too)
        if in_delay_slot && words > 1 && ctx.final_pass {
            ctx.warn(span, format!("'{}' is {} instructions here: only the first is in the delay slot, the rest run after the branch", mnemonic.to_ascii_lowercase(), words));
        }
        if is_jump(mnemonic) {
            ctx.flags.insert("mips_delay_slot", ctx.cursor());
        }
        Ok(())
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "word" | "long" | "int" | "4byte" => crate::directives::data(ctx, args, 4, span, name),
            "half" | "hword" | "short" | "2byte" => crate::directives::data(ctx, args, 2, span, name),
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
            "set" if args.len() == 1 && args[0].tokens.len() == 1 && args[0].tokens[0].ident().is_some() => {
                match args[0].tokens[0].ident().unwrap().to_ascii_lowercase().as_str() {
                    "reorder" => {
                        ctx.warn(span, "necroassembler never reorders instructions: fill the delay slots yourself");
                        Ok(())
                    }
                    "noreorder" | "at" | "noat" | "macro" | "nomacro" | "volatile" | "novolatile" | "nomips16" | "mips1" | "push" | "pop" => Ok(()),
                    other => Err(ctx.error(args[0].span, format!("unknown option '.set {}'", other))),
                }
            }
            // `.end name` (the source end is handled by the preprocessor)
            "end" => Ok(()),
            // GNU as housekeeping with no effect on a flat binary
            "globl" | "global" | "ent" | "frame" | "mask" | "fmask" | "type" | "size" | "text" | "data" | "rdata" | "bss" | "file" | "ident" | "weak"
            | "hidden" | "abicalls" | "option" | "module" | "gnu_attribute" | "previous" | "local" | "extern" => Ok(()),
            _ => return None,
        })
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = ALU.iter().map(|a| a.0).collect();
        v.extend(ALU_IMM.iter().map(|a| a.0));
        v.extend(MEM.iter().map(|a| a.0));
        v.extend(BRANCH1.iter().map(|a| a.0));
        v.extend(GTE.iter().map(|a| a.0));
        v.extend(OTHERS);
        v.sort_unstable();
        v.dedup();
        v
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn words(src: &str) -> Vec<u32> {
        match assemble_str(src, "mips", &NoFs) {
            Ok(o) => o.bytes.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect(),
            Err(e) => panic!("{}: {}", src, e.render()),
        }
    }

    fn w(src: &str) -> u32 {
        let v = words(src);
        assert_eq!(v.len(), 1, "{}", src);
        v[0]
    }

    #[test]
    fn macros_of_several_instructions_in_a_delay_slot_warn() {
        let warnings = |src: &str| assemble_str(src, "mips", &NoFs).unwrap().warnings.len();
        assert_eq!(warnings("x: jal x\n li $t1, 0x12345678\n b x\n la $a0, x"), 2);
        assert_eq!(warnings("x: jal x\n li $t1, 5\n nop\n li $t2, 0x12345678"), 0);
    }

    #[test]
    fn basic() {
        assert_eq!(w("addu $v0, $v1, $a0"), 0x0064_1021);
        assert_eq!(w("addiu $sp, $sp, -16"), 0x27BD_FFF0);
        // swl/swr: unaligned stores of the left and right parts of a word
        assert_eq!(w("swl $t0, 3($a0)"), 0xA888_0003);
        assert_eq!(w("swr $t0, 0($a0)"), 0xB888_0000);
        assert_eq!(w("lw $ra, 12($sp)"), 0x8FBF_000C);
        assert_eq!(w("sb $t0, ($a0)"), 0xA088_0000);
        assert_eq!(w("lui $t0, 0x1f80"), 0x3C08_1F80);
        assert_eq!(w("ori $t0, $t0, 0xffff"), 0x3508_FFFF);
        assert_eq!(w("sll $t0, $t1, 4"), 0x0009_4100);
        assert_eq!(w("jr $ra"), 0x03E0_0008);
        assert_eq!(w("jalr $t0"), 0x0100_F809);
        assert_eq!(w("syscall"), 0x0000_000C);
        assert_eq!(w("break 7"), 0x0007_000D);
        assert_eq!(w("mfc0 $v0, $12"), 0x4002_6000);
        assert_eq!(w("rfe"), 0x4200_0010);
        assert_eq!(w("div $a0, $a1"), 0x0085_001A);
        assert_eq!(w("nop"), 0);
        assert_eq!(w("move $v0, $v1"), 0x0060_1025);
    }

    #[test]
    fn branches_and_jumps() {
        // offsets count from the instruction after the branch
        assert_eq!(words("x: nop\nbeq $t0, $zero, x"), vec![0, 0x1100_FFFE]);
        assert_eq!(words("b y\nnop\ny: nop"), vec![0x1000_0001, 0, 0]);
        assert_eq!(w(".org 0x80010000\nj 0x80010100"), 0x0800_4040);
        assert_eq!(w(".org 0x80010000\njal 0x80010100"), 0x0C00_4040);
        assert_eq!(words("x: blt $t0, $t1, x"), vec![0x0109_082A, 0x1420_FFFE]);
        assert_eq!(words("x: bgt $t0, $zero, x"), vec![0x1D00_FFFF]);
        assert!(assemble_str(".org 0x80010000\nj 0x90000000", "mips", &NoFs).is_err());
    }

    #[test]
    fn macros() {
        assert_eq!(words("li $v0, 5"), vec![0x2402_0005]);
        assert_eq!(words("li $v0, 0x8000"), vec![0x3402_8000]);
        assert_eq!(words("li $v0, 0x12340000"), vec![0x3C02_1234]);
        assert_eq!(words("li $v0, 0x12345678"), vec![0x3C02_1234, 0x3442_5678]);
        assert_eq!(words("li $v0, -1"), vec![0x2402_FFFF]);
        // labels always take lui + addiu, with %hi rounded for the sign-extended %lo
        assert_eq!(words(".org 0x80018000\nx: la $a0, x"), vec![0x3C04_8002, 0x2484_8000]);
        assert_eq!(words(".org 0x80018000\nx: lw $t0, x"), vec![0x3C08_8002, 0x8D08_8000]);
        assert_eq!(words(".org 0x80018000\nx: sw $t0, x($t1)"), vec![0x3C01_8002, 0x0029_0821, 0xAC28_8000]);
        assert_eq!(words("lui $a0, %hi(0x12348000)\naddiu $a0, $a0, %lo(0x12348000)"), vec![0x3C04_1235, 0x2484_8000]);
        assert_eq!(words("addu $v0, $v1, 0x12345"), vec![0x3C01_0001, 0x3421_2345, 0x0061_1021]);
        assert_eq!(words("subu $v0, $v1, 5"), vec![0x2462_FFFB]);
        assert_eq!(words("mul $v0, $v1, $a0"), vec![0x0064_0019, 0x0000_1012]);
    }

    #[test]
    fn gte() {
        assert_eq!(w("rtps"), 0x4A08_0001);
        assert_eq!(w("nclip"), 0x4A00_0006);
        assert_eq!(w("avsz3"), 0x4A00_002D);
        assert_eq!(w("sqr 0"), 0x4A00_0028);
        assert_eq!(w("mvmva 1, 0, 0, 0, 0"), 0x4A08_0012);
        assert_eq!(w("cop2 0x180001"), 0x4A18_0001);
        assert_eq!(w("mtc2 $t0, $9"), 0x4888_4800);
        assert_eq!(w("ctc2 $t0, $26"), 0x48C8_D000);
        assert_eq!(w("lwc2 $0, 0($a0)"), 0xC880_0000);
        assert_eq!(w("swc2 $24, 4($a1)"), 0xE8B8_0004);
    }

    #[test]
    fn source_format() {
        // # comments, .word, .end with a function name, . as the current address
        assert_eq!(words("f: nop # comment\n.word 1\n.end f\nb ."), vec![0, 1, 0x1000_FFFF]);
        assert_eq!(words(".set noreorder\n.half 1, 2"), vec![0x0002_0001]);
    }

    #[test]
    fn errors() {
        for src in ["addiu $t0, $t0, 0x8000", "andi $t0, $t0, -1", "lw $t0, 0x8000($t1)x", "sll $t0, $t0, 32", "div $v0, $v1, $a0", "addu $t0, $t10, $t1", "b 2"] {
            assert!(assemble_str(src, "mips", &NoFs).is_err(), "{}", src);
        }
    }
}
