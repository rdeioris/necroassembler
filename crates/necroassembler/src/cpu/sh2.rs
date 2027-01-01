//! Hitachi SH-2 (SH7604), the two CPUs of the Sega Saturn and of the 32X, in GNU as syntax,
//! big-endian.
//!
//! - Registers are `r0`..`r15` (`sp` is `r15`), with `sr`, `gbr`, `vbr`, `mach`, `macl` and
//!   `pr` for `ldc`/`stc`/`lds`/`sts`.
//! - Operands: `#imm`, `@rn`, `@rn+`, `@-rn`, `@(disp,rn)`, `@(r0,rn)`, `@(disp,gbr)`,
//!   `@(r0,gbr)` and `@(disp,pc)`. Displacements are in bytes and scaled by the operand size;
//!   `@(disp,pc)` counts from the instruction's own address.
//! - Branch targets and the label of `mov.w label,rn`, `mov.l label,rn` and `mova label,r0`
//!   are addresses.
//! - `mov.l #value, rn` and `mov.w #value, rn` load any constant from a literal pool, placed at
//!   the next `.ltorg` / `.pool` or at the end of the source (put the pool where it is not
//!   executed, e.g. after a `bra` and its delay slot).
//! - Delay slots are never filled or checked: the instruction after a delayed branch runs
//!   before the branch is taken, as on the hardware.
//! - `!` starts a comment, and so does `#` at the start of a line; `.word`/`.short` are 16
//!   bits, `.long` 32; `.align n` aligns to 2^n bytes, filling code with `nop`.

use crate::asm::{Ctx, Value};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::expr::Symbols;
use crate::lexer::{Dialect, Token};
use crate::parse::{split_commas, Operand};

pub struct Sh2;

const LITERALS: &str = "sh2_literals";
/// Address of the last instruction that loads from the pending pool: the pool must start at
/// least 4 bytes after it, since PC-relative loads only reach from PC + 4.
const LAST_POOL_LOAD: &str = "sh2_last_pool_load";

// ------------------------------------------------------------------------------- operands

#[derive(Clone, Copy, Debug)]
enum Arg<'a> {
    Reg(u16),
    /// `sr`, `gbr`, `vbr`, `mach`, `macl`, `pr`.
    Sys(&'static str),
    Imm(&'a [Token]),
    /// `@rn`
    Ind(u16),
    /// `@rn+`
    Inc(u16),
    /// `@-rn`
    Dec(u16),
    /// `@(disp,rn)`
    Disp(&'a [Token], u16),
    /// `@(r0,rn)`
    Idx(u16),
    /// `@(disp,gbr)`
    Gbr(&'a [Token]),
    /// `@(r0,gbr)`
    IdxGbr,
    /// `@(disp,pc)`
    Pc(&'a [Token]),
    /// A label or address (branch target, PC-relative load).
    Addr(&'a [Token]),
}

const SYS: [&str; 6] = ["sr", "gbr", "vbr", "mach", "macl", "pr"];

fn reg(t: &Token) -> Option<u16> {
    let s = t.ident()?.to_ascii_lowercase();
    if s == "sp" {
        return Some(15);
    }
    let n = s.strip_prefix('r')?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) || (n.len() > 1 && n.starts_with('0')) {
        return None;
    }
    let v: u16 = n.parse().ok()?;
    (v < 16).then_some(v)
}

fn sys(t: &Token) -> Option<&'static str> {
    let s = t.ident()?.to_ascii_lowercase();
    SYS.iter().find(|x| **x == s).copied()
}

fn classify<'a>(t: &'a [Token], span: Span, ctx: &Ctx) -> Result<Arg<'a>> {
    match t {
        [] => Err(ctx.error(span, "missing operand")),
        [x] if reg(x).is_some() => Ok(Arg::Reg(reg(x).unwrap())),
        [x] if sys(x).is_some() => Ok(Arg::Sys(sys(x).unwrap())),
        // `@r1` lexes as one identifier (`@name` is a local label elsewhere)
        [x, rest @ ..] if x.ident().is_some_and(|s| s.starts_with('@') && s.len() > 1) => {
            let name = &x.ident().unwrap()[1..];
            let r = reg(&Token { tok: crate::lexer::Tok::Ident(name.to_string()), ..x.clone() });
            match (r, rest) {
                (Some(r), []) => Ok(Arg::Ind(r)),
                (Some(r), [p]) if p.is_punct("+") => Ok(Arg::Inc(r)),
                _ => Err(ctx.error(span, "invalid memory operand")),
            }
        }
        [h, rest @ ..] if h.is_punct("#") => {
            if rest.is_empty() {
                return Err(ctx.error(span, "missing value after '#'"));
            }
            Ok(Arg::Imm(rest))
        }
        [a, rest @ ..] if a.is_punct("@") => {
            match rest {
                [r] if reg(r).is_some() => return Ok(Arg::Ind(reg(r).unwrap())),
                [r, p] if reg(r).is_some() && p.is_punct("+") => return Ok(Arg::Inc(reg(r).unwrap())),
                [m, r] if m.is_punct("-") && reg(r).is_some() => return Ok(Arg::Dec(reg(r).unwrap())),
                _ => {}
            }
            if let Some(inner) = crate::parse::wrapped(rest, "(", ")") {
                let parts = split_commas(inner);
                if let [d, [b]] = parts.as_slice() {
                    let r0 = matches!(d, [x] if reg(x) == Some(0));
                    if let Some(r) = reg(b) {
                        return Ok(if r0 { Arg::Idx(r) } else { Arg::Disp(d, r) });
                    }
                    if b.ident().is_some_and(|s| s.eq_ignore_ascii_case("gbr")) {
                        return Ok(if r0 { Arg::IdxGbr } else { Arg::Gbr(d) });
                    }
                    if b.ident().is_some_and(|s| s.eq_ignore_ascii_case("pc")) && !d.is_empty() {
                        return Ok(Arg::Pc(d));
                    }
                }
            }
            Err(ctx.error(span, "invalid memory operand"))
        }
        _ => Ok(Arg::Addr(t)),
    }
}

// ------------------------------------------------------------------------------- table

/// (mnemonic, operands, opcode). Operand patterns:
/// `n` / `m`: a register in bits 8-11 / 4-7; `@n`, `@n+`, `@-n` (and `m`): indirect forms;
/// `@(d,n)`: a 4-bit scaled displacement; `@(r0,n)`; `@(d,gbr)`: an 8-bit scaled displacement;
/// `@(r0,gbr)`; `r0`, `sr`...: that register; `#i`: an 8-bit immediate; `pc`: PC-relative
/// (`mov.w`/`mov.l`/`mova`); `b8` / `b12`: branch targets.
const TABLE: &[(&str, &str, u16)] = &[
    // data transfer
    ("MOV", "#i,n", 0xE000),
    ("MOV.W", "pc,n", 0x9000),
    ("MOV.L", "pc,n", 0xD000),
    ("MOV", "m,n", 0x6003),
    ("MOV.B", "m,@n", 0x2000),
    ("MOV.W", "m,@n", 0x2001),
    ("MOV.L", "m,@n", 0x2002),
    ("MOV.B", "@m,n", 0x6000),
    ("MOV.W", "@m,n", 0x6001),
    ("MOV.L", "@m,n", 0x6002),
    ("MOV.B", "m,@-n", 0x2004),
    ("MOV.W", "m,@-n", 0x2005),
    ("MOV.L", "m,@-n", 0x2006),
    ("MOV.B", "@m+,n", 0x6004),
    ("MOV.W", "@m+,n", 0x6005),
    ("MOV.L", "@m+,n", 0x6006),
    ("MOV.B", "r0,@(d,m)", 0x8000),
    ("MOV.W", "r0,@(d,m)", 0x8100),
    ("MOV.L", "m,@(d,n)", 0x1000),
    ("MOV.B", "@(d,m),r0", 0x8400),
    ("MOV.W", "@(d,m),r0", 0x8500),
    ("MOV.L", "@(d,m),n", 0x5000),
    ("MOV.B", "m,@(r0,n)", 0x0004),
    ("MOV.W", "m,@(r0,n)", 0x0005),
    ("MOV.L", "m,@(r0,n)", 0x0006),
    ("MOV.B", "@(r0,m),n", 0x000C),
    ("MOV.W", "@(r0,m),n", 0x000D),
    ("MOV.L", "@(r0,m),n", 0x000E),
    ("MOV.B", "r0,@(d,gbr)", 0xC000),
    ("MOV.W", "r0,@(d,gbr)", 0xC100),
    ("MOV.L", "r0,@(d,gbr)", 0xC200),
    ("MOV.B", "@(d,gbr),r0", 0xC400),
    ("MOV.W", "@(d,gbr),r0", 0xC500),
    ("MOV.L", "@(d,gbr),r0", 0xC600),
    ("MOVA", "pc,r0", 0xC700),
    ("MOVT", "n", 0x0029),
    ("SWAP.B", "m,n", 0x6008),
    ("SWAP.W", "m,n", 0x6009),
    ("XTRCT", "m,n", 0x200D),
    // arithmetic
    ("ADD", "m,n", 0x300C),
    ("ADD", "#i,n", 0x7000),
    ("ADDC", "m,n", 0x300E),
    ("ADDV", "m,n", 0x300F),
    ("CMP/EQ", "#i,r0", 0x8800),
    ("CMP/EQ", "m,n", 0x3000),
    ("CMP/HS", "m,n", 0x3002),
    ("CMP/GE", "m,n", 0x3003),
    ("CMP/HI", "m,n", 0x3006),
    ("CMP/GT", "m,n", 0x3007),
    ("CMP/PZ", "n", 0x4011),
    ("CMP/PL", "n", 0x4015),
    ("CMP/STR", "m,n", 0x200C),
    ("DIV1", "m,n", 0x3004),
    ("DIV0S", "m,n", 0x2007),
    ("DIV0U", "", 0x0019),
    ("DMULS.L", "m,n", 0x300D),
    ("DMULU.L", "m,n", 0x3005),
    ("DT", "n", 0x4010),
    ("EXTS.B", "m,n", 0x600E),
    ("EXTS.W", "m,n", 0x600F),
    ("EXTU.B", "m,n", 0x600C),
    ("EXTU.W", "m,n", 0x600D),
    ("MAC.L", "@m+,@n+", 0x000F),
    ("MAC.W", "@m+,@n+", 0x400F),
    ("MUL.L", "m,n", 0x0007),
    ("MULS.W", "m,n", 0x200F),
    ("MULU.W", "m,n", 0x200E),
    ("NEG", "m,n", 0x600B),
    ("NEGC", "m,n", 0x600A),
    ("SUB", "m,n", 0x3008),
    ("SUBC", "m,n", 0x300A),
    ("SUBV", "m,n", 0x300B),
    // logic
    ("AND", "m,n", 0x2009),
    ("AND", "#i,r0", 0xC900),
    ("AND.B", "#i,@(r0,gbr)", 0xCD00),
    ("NOT", "m,n", 0x6007),
    ("OR", "m,n", 0x200B),
    ("OR", "#i,r0", 0xCB00),
    ("OR.B", "#i,@(r0,gbr)", 0xCF00),
    ("TAS.B", "@n", 0x401B),
    ("TST", "m,n", 0x2008),
    ("TST", "#i,r0", 0xC800),
    ("TST.B", "#i,@(r0,gbr)", 0xCC00),
    ("XOR", "m,n", 0x200A),
    ("XOR", "#i,r0", 0xCA00),
    ("XOR.B", "#i,@(r0,gbr)", 0xCE00),
    // shifts
    ("ROTL", "n", 0x4004),
    ("ROTR", "n", 0x4005),
    ("ROTCL", "n", 0x4024),
    ("ROTCR", "n", 0x4025),
    ("SHAL", "n", 0x4020),
    ("SHAR", "n", 0x4021),
    ("SHLL", "n", 0x4000),
    ("SHLR", "n", 0x4001),
    ("SHLL2", "n", 0x4008),
    ("SHLR2", "n", 0x4009),
    ("SHLL8", "n", 0x4018),
    ("SHLR8", "n", 0x4019),
    ("SHLL16", "n", 0x4028),
    ("SHLR16", "n", 0x4029),
    // branches
    ("BF", "b8", 0x8B00),
    ("BF/S", "b8", 0x8F00),
    ("BT", "b8", 0x8900),
    ("BT/S", "b8", 0x8D00),
    ("BRA", "b12", 0xA000),
    ("BSR", "b12", 0xB000),
    ("BRAF", "n", 0x0023),
    ("BSRF", "n", 0x0003),
    ("JMP", "@n", 0x402B),
    ("JSR", "@n", 0x400B),
    ("RTS", "", 0x000B),
    // system
    ("CLRMAC", "", 0x0028),
    ("CLRT", "", 0x0008),
    ("SETT", "", 0x0018),
    ("NOP", "", 0x0009),
    ("RTE", "", 0x002B),
    ("SLEEP", "", 0x001B),
    ("LDC", "n,sr", 0x400E),
    ("LDC", "n,gbr", 0x401E),
    ("LDC", "n,vbr", 0x402E),
    ("LDC.L", "@n+,sr", 0x4007),
    ("LDC.L", "@n+,gbr", 0x4017),
    ("LDC.L", "@n+,vbr", 0x4027),
    ("LDS", "n,mach", 0x400A),
    ("LDS", "n,macl", 0x401A),
    ("LDS", "n,pr", 0x402A),
    ("LDS.L", "@n+,mach", 0x4006),
    ("LDS.L", "@n+,macl", 0x4016),
    ("LDS.L", "@n+,pr", 0x4026),
    ("STC", "sr,n", 0x0002),
    ("STC", "gbr,n", 0x0012),
    ("STC", "vbr,n", 0x0022),
    ("STC.L", "sr,@-n", 0x4003),
    ("STC.L", "gbr,@-n", 0x4013),
    ("STC.L", "vbr,@-n", 0x4023),
    ("STS", "mach,n", 0x000A),
    ("STS", "macl,n", 0x001A),
    ("STS", "pr,n", 0x002A),
    ("STS.L", "mach,@-n", 0x4002),
    ("STS.L", "macl,@-n", 0x4012),
    ("STS.L", "pr,@-n", 0x4022),
    ("TRAPA", "#i", 0xC300),
];

/// Other names for the same instructions (as in the Hitachi manuals and GNU as).
fn alias(m: &str) -> &str {
    match m {
        "MAC" => "MAC.W",
        "MULS" => "MULS.W",
        "MULU" => "MULU.W",
        "TAS" => "TAS.B",
        "BT.S" => "BT/S",
        "BF.S" => "BF/S",
        other => other,
    }
}

fn fits(pat: &str, a: &Arg) -> bool {
    match (pat, a) {
        ("n" | "m", Arg::Reg(_)) => true,
        ("r0", Arg::Reg(0)) => true,
        ("@n" | "@m", Arg::Ind(_)) => true,
        ("@n+" | "@m+", Arg::Inc(_)) => true,
        ("@-n", Arg::Dec(_)) => true,
        ("@(d,n)" | "@(d,m)", Arg::Disp(..)) => true,
        ("@(r0,n)" | "@(r0,m)", Arg::Idx(_)) => true,
        ("@(d,gbr)", Arg::Gbr(_)) => true,
        ("@(r0,gbr)", Arg::IdxGbr) => true,
        ("#i", Arg::Imm(_)) => true,
        ("pc", Arg::Pc(_) | Arg::Addr(_)) => true,
        ("b8" | "b12", Arg::Addr(_)) => true,
        (s, Arg::Sys(x)) => s == *x,
        _ => false,
    }
}

fn size_of(m: &str) -> i64 {
    if m.ends_with(".B") {
        1
    } else if m.ends_with(".W") {
        2
    } else {
        4
    }
}

// ------------------------------------------------------------------------------- encoder

struct Op<'a> {
    arg: Arg<'a>,
    span: Span,
}

/// Reads `cmp/eq` and `bf/s`: the parser sees the mnemonic `CMP` and an operand starting with
/// `/ eq`.
fn split_mnemonic<'a>(mnemonic: &str, ops: &'a [Operand]) -> (String, Vec<(&'a [Token], Span)>) {
    let mut out: Vec<(&[Token], Span)> = ops.iter().map(|o| (&o.tokens[..], o.span)).collect();
    let mut m = mnemonic.to_string();
    if let Some((first, span)) = out.first().copied() {
        if let [slash, name, ..] = first {
            if slash.is_punct("/") && !name.space_before {
                if let Some(n) = name.ident() {
                    m = format!("{}/{}", m, n.to_ascii_uppercase());
                    let rest = &first[2..];
                    let span = rest.first().map_or(span, |a| a.span.to(rest[rest.len() - 1].span));
                    if rest.is_empty() {
                        out.remove(0);
                    } else {
                        out[0] = (rest, span);
                    }
                }
            }
        }
    }
    (m, out)
}

fn literal(ctx: &mut Ctx, v: Value, long: bool, span: Span) -> Result<Value> {
    let kind = if long { 'l' } else { 'w' };
    let found = ctx.pool.iter().find(|(n, x)| v.known && *x == v.v && n.starts_with(&format!("__sh2_{}", kind))).map(|(n, _)| n.clone());
    let name = match found {
        Some(n) => n,
        None => {
            let n = ctx.flags.entry(LITERALS).or_insert(0);
            let name = format!("__sh2_{}{}", kind, *n);
            *n += 1;
            ctx.pool.push((name.clone(), v.v));
            name
        }
    };
    let addr = ctx.lookup(&name, span)?;
    Ok(Value { v: addr.unwrap_or(0), known: addr.is_some() })
}

/// Places the literal pool: the 32-bit values (aligned) first, then the 16-bit ones.
fn flush_pool(ctx: &mut Ctx, span: Span) -> Result<()> {
    let ours: Vec<(String, i64)> = ctx.pool.iter().filter(|(n, _)| n.starts_with("__sh2_")).cloned().collect();
    if ours.is_empty() {
        return Ok(());
    }
    ctx.pool.retain(|(n, _)| !n.starts_with("__sh2_"));
    let reach_from = ctx.flags.remove(LAST_POOL_LOAD).map(|a| a + 4).unwrap_or(0);
    let longs: Vec<_> = ours.iter().filter(|(n, _)| n.starts_with("__sh2_l")).collect();
    let words: Vec<_> = ours.iter().filter(|(n, _)| n.starts_with("__sh2_w")).collect();
    if !longs.is_empty() {
        align(ctx, 4, span)?;
    } else if ctx.cursor() % 2 != 0 {
        ctx.emit_u8(0);
    }
    // a mov.w right before a pool of words cannot reach it: leave a gap (aligned longs always
    // are in reach, since mov.l counts from PC + 4 rounded down to 4)
    while longs.is_empty() && ctx.cursor() < reach_from {
        ctx.emit_u16(0x0009); // NOP
    }
    for (name, v) in longs {
        let at = ctx.cursor();
        ctx.define(name, at, span, true)?;
        ctx.emit_u32(*v as u32);
    }
    for (name, v) in words {
        let at = ctx.cursor();
        ctx.define(name, at, span, true)?;
        ctx.emit_u16(*v as u16);
    }
    Ok(())
}

/// Pads to a multiple of `n` with `nop`s (and a zero byte at an odd address).
fn align(ctx: &mut Ctx, n: i64, span: Span) -> Result<()> {
    let mut pad = (n - ctx.cursor().rem_euclid(n)) % n;
    ctx.check_fill(pad, span)?;
    if pad % 2 == 1 {
        ctx.emit_u8(0);
        pad -= 1;
    }
    for _ in 0..pad / 2 {
        ctx.emit_u16(0x0009);
    }
    Ok(())
}

fn encode(mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    let (m, raw) = split_mnemonic(mnemonic, ops);
    let m = alias(&m).to_string();
    let mut args = Vec::with_capacity(raw.len());
    for (t, s) in &raw {
        args.push(Op { arg: classify(t, *s, ctx)?, span: *s });
    }
    let here = ctx.pc();
    if ctx.final_pass && here % 2 != 0 {
        return Err(ctx.error(span, "instructions must be at an even address"));
    }

    // literal pool loads
    if (m == "MOV.L" || m == "MOV.W") && args.len() == 2 {
        if let (Arg::Imm(t), Arg::Reg(rn)) = (args[0].arg, args[1].arg) {
            let long = m == "MOV.L";
            let v = ctx.value_of(t, args[0].span)?;
            let v = if long {
                Value { v: ctx.check_range(v, -(1 << 31), (1 << 32) - 1, args[0].span)?, ..v }
            } else {
                Value { v: ctx.check_range(v, -32768, 65535, args[0].span)?, ..v }
            };
            let addr = literal(ctx, v, long, args[0].span)?;
            ctx.flags.insert(LAST_POOL_LOAD, here);
            let field = pc_field(ctx, addr, here, long, args[0].span, true)?;
            ctx.emit_u16((if long { 0xD000 } else { 0x9000 }) | rn << 8 | field);
            return Ok(());
        }
    }

    let known = TABLE.iter().any(|e| e.0 == m);
    if !known {
        return Err(ctx.error(span, format!("unknown instruction '{}'", m.to_ascii_lowercase())));
    }
    let entry = TABLE.iter().find(|(name, pat, _)| {
        if *name != m {
            return false;
        }
        let pats: Vec<&str> = if pat.is_empty() { vec![] } else { split_pattern(pat) };
        pats.len() == args.len() && pats.iter().zip(&args).all(|(p, a)| fits(p, &a.arg))
    });
    let Some(&(_, pat, opcode)) = entry else {
        if m == "MOV" && matches!(args.first().map(|a| a.arg), Some(Arg::Imm(_))) {
            return Err(ctx.error(span, "invalid operands for mov (a constant that does not fit in 8 bits needs mov.l #value)"));
        }
        return Err(bad_operands(ctx, &m.to_ascii_lowercase(), span));
    };
    let pats: Vec<&str> = if pat.is_empty() { vec![] } else { split_pattern(pat) };
    let scale = size_of(&m);
    let mut w = opcode;
    for (p, a) in pats.iter().zip(&args) {
        let s = a.span;
        match (*p, a.arg) {
            ("n" | "@n" | "@n+" | "@-n", Arg::Reg(r) | Arg::Ind(r) | Arg::Inc(r) | Arg::Dec(r)) => w |= r << 8,
            ("m" | "@m" | "@m+", Arg::Reg(r) | Arg::Ind(r) | Arg::Inc(r)) => w |= r << 4,
            ("@(r0,n)", Arg::Idx(r)) => w |= r << 8,
            ("@(r0,m)", Arg::Idx(r)) => w |= r << 4,
            ("@(d,n)" | "@(d,m)", Arg::Disp(t, r)) => {
                w |= r << if *p == "@(d,n)" { 8 } else { 4 };
                w |= disp(ctx, t, s, scale, 15)?;
            }
            ("@(d,gbr)", Arg::Gbr(t)) => w |= disp(ctx, t, s, scale, 255)?,
            ("#i", Arg::Imm(t)) => {
                let v = ctx.value_of(t, s)?;
                w |= ctx.check_range(v, -128, 255, s)? as u16 & 0xFF;
            }
            ("pc", arg) => {
                let long = m != "MOV.W";
                let target = match arg {
                    Arg::Pc(t) => {
                        let d = ctx.value_of(t, s)?;
                        Value { v: here + d.v, known: d.known }
                    }
                    Arg::Addr(t) => ctx.value_of(t, s)?,
                    _ => unreachable!(),
                };
                w |= pc_field(ctx, target, here, long, s, false)?;
            }
            ("b8", Arg::Addr(t)) => {
                let v = ctx.value_of(t, s)?;
                w |= branch(ctx, v, here, 8, s)?;
            }
            ("b12", Arg::Addr(t)) => {
                let v = ctx.value_of(t, s)?;
                w |= branch(ctx, v, here, 12, s)?;
            }
            _ => {}
        }
    }
    ctx.emit_u16(w);
    Ok(())
}

/// Splits `@(d,n),r0` at the top-level commas.
fn split_pattern(p: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, c) in p.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&p[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&p[start..]);
    out
}

/// A displacement in bytes, scaled by the operand size into a field of 0..=`max`.
fn disp(ctx: &mut Ctx, t: &[Token], span: Span, scale: i64, max: i64) -> Result<u16> {
    let v = if t.is_empty() { Value { v: 0, known: true } } else { ctx.value_of(t, span)? };
    if ctx.final_pass && v.v % scale != 0 {
        return Err(ctx.error(span, format!("the displacement must be a multiple of {}", scale)));
    }
    let f = ctx.check_range(v, 0, max * scale, span).map_err(|_| ctx.error(span, format!("displacement {} out of range (0..{})", v.v, max * scale)))?;
    Ok((f / scale) as u16)
}

/// The field of a PC-relative load: from `(pc & ~3) + 4` for longs, `pc + 4` for words.
fn pc_field(ctx: &Ctx, target: Value, here: i64, long: bool, span: Span, pool: bool) -> Result<u16> {
    let (base, scale) = if long { ((here & !3) + 4, 4) } else { (here + 4, 2) };
    let off = target.v - base;
    if ctx.final_pass && target.known {
        if off % scale != 0 {
            return Err(ctx.error(span, format!("the PC-relative address is not a multiple of {}", scale)));
        }
        if !(0..=255 * scale).contains(&off) {
            return Err(ctx.error(
                span,
                if pool {
                    format!("the literal pool is out of range (0..{} bytes ahead): add a .ltorg after this code", 255 * scale)
                } else {
                    format!("PC-relative address out of range ({} bytes ahead, limit is 0..{})", off, 255 * scale)
                },
            ));
        }
    }
    Ok(((off / scale) & 0xFF) as u16)
}

/// A branch from `pc + 4` with an 8- or 12-bit signed halfword displacement.
fn branch(ctx: &Ctx, target: Value, here: i64, bits: u32, span: Span) -> Result<u16> {
    let off = target.v - (here + 4);
    if ctx.final_pass && target.known {
        if off % 2 != 0 {
            return Err(ctx.error(span, "the branch target is not at an even address"));
        }
        let lim = 1i64 << bits;
        if !(-lim..lim - 1).contains(&off) && off != lim - 2 {
            return Err(ctx.error(span, format!("branch target out of range ({} bytes away, limit is {}..{})", off, -lim, lim - 2)));
        }
    }
    Ok(((off >> 1) as u16) & ((1 << bits) - 1) as u16)
}

impl Cpu for Sh2 {
    fn name(&self) -> &'static str {
        "sh2"
    }

    fn description(&self) -> &'static str {
        "Hitachi SH-2 (Sega Saturn, 32X), GNU as syntax"
    }

    fn dialect(&self) -> Dialect {
        Dialect {
            dollar_hex: false,
            percent_bin: false,
            bang_comment: true,
            semicolon_separator: true,
            numeric_labels: true,
            ..Dialect::default()
        }
    }

    fn big_endian(&self) -> bool {
        true
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        encode(mnemonic, ops, span, ctx)
    }

    fn finish(&self, ctx: &mut Ctx, span: Span) -> Result<()> {
        flush_pool(ctx, span)
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "ltorg" | "pool" => flush_pool(ctx, span),
            "long" | "int" | "4byte" => crate::directives::data(ctx, args, 4, span, name),
            "word" | "short" | "hword" | "half" | "2byte" | "uaword" => crate::directives::data(ctx, args, 2, span, name),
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
                align(ctx, n, span)
            }
            "globl" | "global" | "type" | "size" | "text" | "data" | "bss" | "file" | "ident" | "weak" | "hidden" | "local" | "extern" | "section"
            | "previous" | "little" | "big" => Ok(()),
            _ => return None,
        })
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = TABLE.iter().map(|e| e.0).collect();
        v.extend(["MAC", "MULS", "MULU", "TAS"]);
        v.dedup();
        v
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn sh(s: &str) -> Vec<u8> {
        match assemble_str(s, "sh2", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}", f.render()),
        }
    }

    #[test]
    fn alignment_is_filled_with_nops() {
        assert_eq!(sh(".byte 1\n.balign 8"), [1, 0, 0, 9, 0, 9, 0, 9]);
    }

    #[test]
    fn encodings() {
        assert_eq!(sh("mov #-1,r3"), [0xE3, 0xFF]);
        assert_eq!(sh("mov.l @(8,r2),r1"), [0x51, 0x22]);
        assert_eq!(sh("mov.b r0,@(3,r4)"), [0x80, 0x43]);
        assert_eq!(sh("mov.w @(r0,r5),r6"), [0x06, 0x5D]);
        assert_eq!(sh("mov.l r1,@-r15"), [0x2F, 0x16]);
        assert_eq!(sh("cmp/eq #5,r0"), [0x88, 0x05]);
        assert_eq!(sh("cmp/pz r2 ! a comment"), [0x42, 0x11]);
        assert_eq!(sh("mac.l @r1+,@r2+"), [0x02, 0x1F]);
        assert_eq!(sh("lds.l @r15+,pr"), [0x4F, 0x26]);
        assert_eq!(sh("sts.l pr,@-r15"), [0x4F, 0x22]);
        assert_eq!(sh("and.b #0x0F,@(r0,gbr)"), [0xCD, 0x0F]);
        assert_eq!(sh("mov.l r0,@(8,gbr)"), [0xC2, 0x02]);
    }

    #[test]
    fn branches_and_pool() {
        assert_eq!(sh("1: bra 1b\nnop"), [0xAF, 0xFE, 0x00, 0x09]);
        assert_eq!(sh("bf/s 2f\nnop\n2: nop"), [0x8F, 0x00, 0x00, 0x09, 0x00, 0x09]);
        // mov.l from (pc & ~3) + 4
        assert_eq!(sh("nop\nmov.l x,r2\nnop\nnop\nx: .long 1"), [0x00, 0x09, 0xD2, 0x01, 0x00, 0x09, 0x00, 0x09, 0, 0, 0, 1]);
        // the pool: aligned, values shared
        assert_eq!(
            sh("mov.l #0x12345678,r1\nmov.l #0x12345678,r2\nmov.w #0x1234,r3\nrts\nnop\n.pool"),
            [0xD1, 0x02, 0xD2, 0x02, 0x93, 0x04, 0x00, 0x0B, 0x00, 0x09, 0x00, 0x09, 0x12, 0x34, 0x56, 0x78, 0x12, 0x34]
        );        // a mov.w just before a pool of words: the pool moves past a NOP into reach (PC + 4)
        assert_eq!(sh("mov.w #1000,r1"), [0x91, 0x00, 0x00, 0x09, 0x03, 0xE8]);
        assert_eq!(sh("nop
mov.w #1000,r1
.pool
nop"), [0x00, 0x09, 0x91, 0x00, 0x00, 0x09, 0x03, 0xE8, 0x00, 0x09]);
        // a mov.l just before the pool needs no gap at either alignment
        assert_eq!(sh("mov.l #1,r1"), [0xD1, 0x00, 0x00, 0x09, 0, 0, 0, 1]);
        assert_eq!(sh("nop
mov.l #1,r1"), [0x00, 0x09, 0xD1, 0x00, 0, 0, 0, 1]);
    }
}
