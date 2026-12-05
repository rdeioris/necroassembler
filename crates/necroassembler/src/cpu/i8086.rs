//! Intel 8086 / 8088, in NASM syntax: `mov ax, [bx+si+4]`, `mov byte [es:di], 0`,
//! `jmp short label`, `call far [bx]`, `jmp 0xf000:0xfff0`, and NASM's directives without a
//! dot (`db`, `dw`, `dd`, `resb`, `times`, `org`, `bits 16`, `cpu 8086`, `align`, `incbin`).
//!
//! Like NASM, it picks the shortest encoding: a sign-extended 8-bit immediate (`83 /n ib`)
//! where the value allows it, 8-bit displacements, `jmp short` when the target is near.

use crate::asm::{Ctx, Value};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::{Dialect, Tok, Token};
use crate::parse::{wrapped, Operand};

pub struct I8086;

const REG8: [&str; 8] = ["al", "cl", "dl", "bl", "ah", "ch", "dh", "bh"];
const REG16: [&str; 8] = ["ax", "cx", "dx", "bx", "sp", "bp", "si", "di"];
const SREG: [&str; 4] = ["es", "cs", "ss", "ds"];

fn index_of(names: &[&str], t: &Token) -> Option<u8> {
    let s = t.ident()?;
    names.iter().position(|n| s.eq_ignore_ascii_case(n)).map(|i| i as u8)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Size {
    Any,
    Byte,
    Word,
    Dword,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dist {
    Any,
    Short,
    Near,
    Far,
}

#[derive(Clone, Debug)]
struct Mem {
    seg: Option<u8>,
    /// The r/m field for the registers in the address; None for a direct address.
    rm: Option<u8>,
    disp: Option<Value>,
    span: Span,
}

#[derive(Clone, Debug)]
enum Kind {
    R8(u8),
    R16(u8),
    Sreg(u8),
    Mem(Mem),
    Imm(Value),
    /// `segment:offset`
    Far(Value, Value),
}

#[derive(Clone, Debug)]
struct Arg {
    kind: Kind,
    size: Size,
    dist: Dist,
    span: Span,
}

impl Arg {
    /// The operand's size: from its register, or from `byte`/`word` in front of memory.
    fn size(&self) -> Size {
        match self.kind {
            Kind::R8(_) => Size::Byte,
            Kind::R16(_) | Kind::Sreg(_) => Size::Word,
            _ => self.size,
        }
    }

    fn is_rm(&self) -> bool {
        matches!(self.kind, Kind::R8(_) | Kind::R16(_) | Kind::Mem(_))
    }

    fn imm(&self) -> Option<Value> {
        match self.kind {
            Kind::Imm(v) => Some(v),
            _ => None,
        }
    }
}

/// Splits the inside of `[...]` into terms at the `+` and `-` between them, with their sign.
fn terms(tokens: &[Token]) -> Vec<(Option<&Token>, &[Token])> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    let mut sign: Option<&Token> = None;
    for (i, t) in tokens.iter().enumerate() {
        match t.tok {
            Tok::Punct("(") | Tok::Punct("[") => depth += 1,
            Tok::Punct(")") | Tok::Punct("]") => depth -= 1,
            Tok::Punct("+") | Tok::Punct("-") if depth == 0 => {
                // binary when something that ends a value comes before it
                if i == 0 {
                    sign = Some(t);
                    start = 1;
                } else if tokens[i - 1].ends_value() {
                    out.push((sign, &tokens[start..i]));
                    sign = Some(t);
                    start = i + 1;
                }
            }
            _ => {}
        }
    }
    out.push((sign, &tokens[start..]));
    out
}

fn parse_mem(ctx: &mut Ctx, mut inner: &[Token], mut seg: Option<u8>, span: Span) -> Result<Mem> {
    if inner.len() >= 2 && inner[1].is_punct(":") {
        if let Some(s) = index_of(&SREG, &inner[0]) {
            if seg.is_some() {
                return Err(ctx.error(span, "two segment overrides"));
            }
            seg = Some(s);
            inner = &inner[2..];
        }
    }
    let (mut base, mut index) = (None, None);
    let mut disp: Vec<Token> = Vec::new();
    for (sign, term) in terms(inner) {
        if term.is_empty() {
            return Err(ctx.error(span, "invalid address"));
        }
        if term.len() == 1 {
            if let Some(r) = index_of(&REG16, &term[0]).or_else(|| index_of(&REG8, &term[0]).map(|_| 0xff)).or_else(|| index_of(&SREG, &term[0]).map(|_| 0xff)) {
                let slot = match r {
                    3 | 5 => &mut base,
                    6 | 7 => &mut index,
                    _ => return Err(ctx.error(term[0].span, "only BX, BP, SI and DI can address memory on the 8086")),
                };
                if sign.is_some_and(|s| s.is_punct("-")) {
                    return Err(ctx.error(term[0].span, "a register cannot be subtracted in an address"));
                }
                if slot.is_some() {
                    return Err(ctx.error(term[0].span, "an address has at most one of BX and BP, and one of SI and DI"));
                }
                *slot = Some(r);
                continue;
            }
        }
        if let Some(s) = sign {
            if s.is_punct("-") || !disp.is_empty() {
                disp.push(s.clone());
            }
        }
        disp.extend_from_slice(term);
    }
    let rm = match (base, index) {
        (Some(3), Some(6)) => Some(0),
        (Some(3), Some(7)) => Some(1),
        (Some(5), Some(6)) => Some(2),
        (Some(5), Some(7)) => Some(3),
        (None, Some(6)) => Some(4),
        (None, Some(7)) => Some(5),
        (Some(5), None) => Some(6),
        (Some(3), None) => Some(7),
        _ => None,
    };
    let disp = if disp.is_empty() { None } else { Some(ctx.value_of(&disp, span)?) };
    if rm.is_none() && disp.is_none() {
        return Err(ctx.error(span, "invalid address"));
    }
    Ok(Mem { seg, rm, disp, span })
}

fn parse_arg(ctx: &mut Ctx, op: &Operand) -> Result<Arg> {
    let mut toks = &op.tokens[..];
    let mut size = Size::Any;
    let mut dist = Dist::Any;
    while toks.len() > 1 {
        let Some(word) = toks[0].ident().map(|s| s.to_ascii_lowercase()) else { break };
        match word.as_str() {
            "byte" => size = Size::Byte,
            "word" => size = Size::Word,
            "dword" => size = Size::Dword,
            "short" => dist = Dist::Short,
            "near" => dist = Dist::Near,
            "far" => dist = Dist::Far,
            _ => break,
        }
        toks = &toks[1..];
    }
    let span = op.span;
    let mk = |kind| Ok(Arg { kind, size, dist, span });
    // es:[bx], the MASM way of writing a segment override
    let mut seg = None;
    if toks.len() > 2 && toks[1].is_punct(":") && toks[2].is_punct("[") {
        if let Some(s) = index_of(&SREG, &toks[0]) {
            seg = Some(s);
            toks = &toks[2..];
        }
    }
    if let Some(inner) = wrapped(toks, "[", "]") {
        return mk(Kind::Mem(parse_mem(ctx, inner, seg, span)?));
    }
    if toks.len() == 1 {
        if let Some(r) = index_of(&REG8, &toks[0]) {
            return mk(Kind::R8(r));
        }
        if let Some(r) = index_of(&REG16, &toks[0]) {
            return mk(Kind::R16(r));
        }
        if let Some(r) = index_of(&SREG, &toks[0]) {
            return mk(Kind::Sreg(r));
        }
    }
    // segment:offset
    let mut depth = 0;
    for (i, t) in toks.iter().enumerate() {
        match t.tok {
            Tok::Punct("(") => depth += 1,
            Tok::Punct(")") => depth -= 1,
            Tok::Punct(":") if depth == 0 && i > 0 => {
                let s = ctx.value_of(&toks[..i], span)?;
                let o = ctx.value_of(&toks[i + 1..], span)?;
                return mk(Kind::Far(s, o));
            }
            _ => {}
        }
    }
    let v = ctx.value_of(toks, span)?;
    mk(Kind::Imm(v))
}

const SEG_PREFIX: [u8; 4] = [0x26, 0x2e, 0x36, 0x3e];

/// Emits a ModR/M byte (and displacement) for `rm` with `reg` in the middle field.
fn modrm(ctx: &mut Ctx, reg: u8, rm: &Arg) -> Result<()> {
    match &rm.kind {
        Kind::R8(r) | Kind::R16(r) => ctx.emit_u8(0xc0 | reg << 3 | r),
        Kind::Mem(m) => match m.rm {
            None => {
                ctx.emit_u8(reg << 3 | 6);
                let w = ctx.word(m.disp.unwrap(), m.span)?;
                ctx.emit_u16(w);
            }
            Some(r) => match m.disp {
                None if r != 6 => ctx.emit_u8(reg << 3 | r),
                Some(d) if d.known && d.v == 0 && r != 6 => ctx.emit_u8(reg << 3 | r),
                None => ctx.emit(&[0x40 | reg << 3 | r, 0]),
                Some(d) if d.known && (-128..=127).contains(&d.v) => ctx.emit(&[0x40 | reg << 3 | r, d.v as u8]),
                Some(d) => {
                    ctx.emit_u8(0x80 | reg << 3 | r);
                    let w = ctx.word(d, m.span)?;
                    ctx.emit_u16(w);
                }
            },
        },
        _ => unreachable!(),
    }
    Ok(())
}

/// Segment prefix, opcode and ModR/M.
fn op_rm(ctx: &mut Ctx, opcode: u8, reg: u8, rm: &Arg) -> Result<()> {
    if let Kind::Mem(Mem { seg: Some(s), .. }) = rm.kind {
        ctx.emit_u8(SEG_PREFIX[s as usize]);
    }
    ctx.emit_u8(opcode);
    modrm(ctx, reg, rm)
}

fn imm8(ctx: &mut Ctx, v: Value, span: Span) -> Result<()> {
    let b = ctx.byte(v, span)?;
    ctx.emit_u8(b);
    Ok(())
}

fn imm16(ctx: &mut Ctx, v: Value, span: Span) -> Result<()> {
    let w = ctx.word(v, span)?;
    ctx.emit_u16(w);
    Ok(())
}

/// An immediate that `83 /n ib` can hold: -128..127 once taken as 16 bits.
fn sbyte(v: Value) -> bool {
    let w = v.v & 0xffff;
    v.known && !(0x80..0xff80).contains(&w)
}

/// The size of a two-operand instruction: both sides must agree, and at least one must say.
fn pair_size(ctx: &Ctx, m: &str, a: &Arg, b: &Arg, span: Span) -> Result<bool> {
    let (x, y) = (a.size(), b.size());
    let s = match (x, y) {
        (Size::Any, Size::Any) => return Err(ctx.error(span, format!("{}: say byte or word", m))),
        (Size::Any, s) | (s, Size::Any) => s,
        (s, t) if s == t => s,
        _ => return Err(ctx.error(span, format!("{}: the operands have different sizes", m))),
    };
    match s {
        Size::Byte => Ok(false),
        Size::Word => Ok(true),
        _ => Err(bad_operands(ctx, m, span)),
    }
}

/// The size of a one-operand instruction on r/m.
fn one_size(ctx: &Ctx, m: &str, a: &Arg, span: Span) -> Result<bool> {
    match a.size() {
        Size::Byte => Ok(false),
        Size::Word => Ok(true),
        Size::Any => Err(ctx.error(span, format!("{}: say byte or word", m))),
        Size::Dword => Err(bad_operands(ctx, m, span)),
    }
}

const ALU: [&str; 8] = ["ADD", "OR", "ADC", "SBB", "AND", "SUB", "XOR", "CMP"];
const SHIFTS: [&str; 8] = ["ROL", "ROR", "RCL", "RCR", "SHL", "SHR", "SAL", "SAR"];
const UNARY: [(&str, u8); 6] = [("NOT", 2), ("NEG", 3), ("MUL", 4), ("IMUL", 5), ("DIV", 6), ("IDIV", 7)];

const JCC: [(&str, u8); 30] = [
    ("JO", 0x70), ("JNO", 0x71), ("JB", 0x72), ("JC", 0x72), ("JNAE", 0x72), ("JNB", 0x73), ("JNC", 0x73),
    ("JAE", 0x73), ("JE", 0x74), ("JZ", 0x74), ("JNE", 0x75), ("JNZ", 0x75), ("JBE", 0x76), ("JNA", 0x76),
    ("JA", 0x77), ("JNBE", 0x77), ("JS", 0x78), ("JNS", 0x79), ("JP", 0x7a), ("JPE", 0x7a), ("JNP", 0x7b),
    ("JPO", 0x7b), ("JL", 0x7c), ("JNGE", 0x7c), ("JGE", 0x7d), ("JNL", 0x7d), ("JLE", 0x7e), ("JNG", 0x7e),
    ("JG", 0x7f), ("JNLE", 0x7f),
];

const SHORT_ONLY: [(&str, u8); 6] =
    [("LOOP", 0xe2), ("LOOPE", 0xe1), ("LOOPZ", 0xe1), ("LOOPNE", 0xe0), ("LOOPNZ", 0xe0), ("JCXZ", 0xe3)];

const SIMPLE: [(&str, &[u8]); 39] = [
    ("NOP", &[0x90]), ("HLT", &[0xf4]), ("CMC", &[0xf5]), ("CLC", &[0xf8]), ("STC", &[0xf9]), ("CLI", &[0xfa]),
    ("STI", &[0xfb]), ("CLD", &[0xfc]), ("STD", &[0xfd]), ("PUSHF", &[0x9c]), ("POPF", &[0x9d]), ("SAHF", &[0x9e]),
    ("LAHF", &[0x9f]), ("CBW", &[0x98]), ("CWD", &[0x99]), ("DAA", &[0x27]), ("DAS", &[0x2f]), ("AAA", &[0x37]),
    ("AAS", &[0x3f]), ("XLAT", &[0xd7]), ("XLATB", &[0xd7]), ("WAIT", &[0x9b]), ("FWAIT", &[0x9b]), ("INT3", &[0xcc]),
    ("INTO", &[0xce]), ("IRET", &[0xcf]), ("MOVSB", &[0xa4]), ("MOVSW", &[0xa5]), ("CMPSB", &[0xa6]),
    ("CMPSW", &[0xa7]), ("STOSB", &[0xaa]), ("STOSW", &[0xab]), ("LODSB", &[0xac]), ("LODSW", &[0xad]),
    ("SCASB", &[0xae]), ("SCASW", &[0xaf]), ("PUSHFW", &[0x9c]), ("POPFW", &[0x9d]), ("IRETW", &[0xcf]),
];

const PREFIXES: [(&str, u8); 10] = [
    ("REP", 0xf3), ("REPE", 0xf3), ("REPZ", 0xf3), ("REPNE", 0xf2), ("REPNZ", 0xf2), ("LOCK", 0xf0), ("ES", 0x26),
    ("CS", 0x2e), ("SS", 0x36), ("DS", 0x3e),
];

const OTHERS: [&str; 33] = [
    "MOV", "XCHG", "TEST", "INC", "DEC", "PUSH", "POP", "LEA", "LDS", "LES", "JMP", "CALL", "RET", "RETN", "RETF",
    "INT", "IN", "OUT", "AAM", "AAD", "DB", "DW", "DD", "RESB", "RESW", "RESD", "TIMES", "ORG", "BITS", "CPU",
    "ALIGN", "INCBIN", "USE16",
];

fn lookup<T: Copy>(table: &[(&str, T)], m: &str) -> Option<T> {
    table.iter().find(|(n, _)| *n == m).map(|(_, v)| *v)
}

fn is_mnemonic(m: &str) -> bool {
    ALU.contains(&m)
        || SHIFTS.contains(&m)
        || lookup(&UNARY, m).is_some()
        || lookup(&JCC, m).is_some()
        || lookup(&SHORT_ONLY, m).is_some()
        || lookup(&SIMPLE, m).is_some()
        || lookup(&PREFIXES, m).is_some()
        || OTHERS.contains(&m)
}

/// The rest of a line after a prefix or a `times` count, as a mnemonic and its operands:
/// `ops[0]` holds the mnemonic and maybe its first operand.
fn inner_statement(first: &[Token], rest: &[Operand]) -> Option<(String, Vec<Operand>)> {
    let m = first.first()?.ident()?.to_ascii_uppercase();
    let mut ops = Vec::new();
    if first.len() > 1 {
        ops.push(Operand::new(first[1..].to_vec()));
    }
    ops.extend(rest.iter().cloned());
    Some((m, ops))
}

fn jump_rel8(ctx: &mut Ctx, opcode: u8, target: Value, span: Span) -> Result<()> {
    let pc = ctx.cursor();
    let d = ctx.rel8(target, pc + 2, span)?;
    ctx.emit(&[opcode, d]);
    Ok(())
}

fn jump_rel16(ctx: &mut Ctx, opcode: u8, target: Value) {
    let pc = ctx.cursor();
    ctx.emit_u8(opcode);
    ctx.emit_u16((target.v - (pc + 3)) as u16);
}

fn encode(m: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    let bad = |ctx: &Ctx| Err(bad_operands(ctx, m, span));

    // prefixes, alone or in front of an instruction on the same line
    if let Some(p) = lookup(&PREFIXES, m) {
        ctx.emit_u8(p);
        if let Some(first) = ops.first() {
            let Some((inner, inner_ops)) = inner_statement(&first.tokens, &ops[1..]) else { return bad(ctx) };
            return encode(&inner, &inner_ops, span, ctx);
        }
        return Ok(());
    }
    if let Some(bytes) = lookup(&SIMPLE, m) {
        if !ops.is_empty() {
            return bad(ctx);
        }
        ctx.emit(bytes);
        return Ok(());
    }

    match m {
        "DB" => return crate::directives::data(ctx, ops, 1, span, "db"),
        "DW" => return crate::directives::data(ctx, ops, 2, span, "dw"),
        "DD" => return crate::directives::data(ctx, ops, 4, span, "dd"),
        "RESB" | "RESW" | "RESD" => {
            let [n] = ops else { return bad(ctx) };
            let v = ctx.value(n)?;
            let unit = match m {
                "RESB" => 1,
                "RESW" => 2,
                _ => 4,
            };
            let n = ctx.check_range(v, 0, 0x10_0000, n.span)?;
            ctx.emit(&vec![0; (n * unit) as usize]);
            return Ok(());
        }
        "TIMES" => {
            // `times count instruction`: the count ends where the instruction's name starts
            let Some(first) = ops.first() else { return bad(ctx) };
            let t = &first.tokens;
            let Some(i) = (1..t.len()).find(|&i| {
                t[i].space_before && t[i - 1].ends_value() && t[i].ident().is_some_and(|s| is_mnemonic(&s.to_ascii_uppercase()))
            }) else {
                return Err(ctx.error(span, "times: expected a count and an instruction"));
            };
            let count = ctx.value_of(&t[..i], first.span)?;
            let count = if count.known { ctx.check_range(count, 0, 0x10_0000, first.span)? } else { 0 };
            let Some((inner, inner_ops)) = inner_statement(&t[i..], &ops[1..]) else { return bad(ctx) };
            for _ in 0..count {
                encode(&inner, &inner_ops, span, ctx)?;
            }
            return Ok(());
        }
        "ORG" => {
            let [a] = ops else { return bad(ctx) };
            let v = ctx.value(a)?;
            if !v.known {
                return Err(ctx.error(a.span, "the org address must be known"));
            }
            if ctx.cursor() != ctx.region_start() {
                return Err(ctx.error(span, "org must come before the code"));
            }
            return ctx.set_org(v.v, None, span);
        }
        "BITS" | "USE16" => {
            if m == "BITS" && !(ops.len() == 1 && ctx.value(&ops[0])?.v == 16) {
                return Err(ctx.error(span, "the 8086 has only 16-bit code: bits 16"));
            }
            return Ok(());
        }
        "CPU" => {
            let ok = match ops {
                [a] => {
                    let v = ctx.value(a)?;
                    v.v == 8086 || v.v == 8088
                }
                _ => false,
            };
            if !ok {
                return Err(ctx.error(span, "only cpu 8086 (or 8088) is supported"));
            }
            return Ok(());
        }
        "ALIGN" => {
            let [a] = ops else { return bad(ctx) };
            let v = ctx.value(a)?;
            if !v.known || v.v <= 0 || v.v & (v.v - 1) != 0 {
                return Err(ctx.error(a.span, "align needs a power of 2"));
            }
            let pad = (v.v - ctx.cursor().rem_euclid(v.v)) % v.v;
            ctx.emit(&vec![0x90; pad as usize]); // NOPs, as NASM pads code
            return Ok(());
        }
        "INCBIN" => return crate::directives::core_directive("incbin", ops, span, ctx),
        _ => {}
    }

    let args: Vec<Arg> = ops.iter().map(|o| parse_arg(ctx, o)).collect::<Result<_>>()?;

    if let Some(n) = ALU.iter().position(|x| *x == m) {
        let n = n as u8;
        let [a, b] = &args[..] else { return bad(ctx) };
        if let Some(v) = b.imm() {
            if !a.is_rm() {
                return bad(ctx);
            }
            let w = one_size(ctx, m, a, span)?;
            match (&a.kind, w) {
                (Kind::R8(0), false) => {
                    ctx.emit_u8(n << 3 | 4);
                    return imm8(ctx, v, b.span);
                }
                _ if w && sbyte(v) => {
                    op_rm(ctx, 0x83, n, a)?;
                    ctx.emit_u8(v.v as u8);
                    return Ok(());
                }
                (Kind::R16(0), true) => {
                    ctx.emit_u8(n << 3 | 5);
                    return imm16(ctx, v, b.span);
                }
                (_, false) => {
                    op_rm(ctx, 0x80, n, a)?;
                    return imm8(ctx, v, b.span);
                }
                (_, true) => {
                    op_rm(ctx, 0x81, n, a)?;
                    return imm16(ctx, v, b.span);
                }
            }
        }
        return reg_rm(ctx, m, n << 3, a, b, span, true);
    }

    if let Some(n) = SHIFTS.iter().position(|x| *x == m) {
        let n = if m == "SAL" { 4 } else { n as u8 };
        let [a, b] = &args[..] else { return bad(ctx) };
        if !a.is_rm() {
            return bad(ctx);
        }
        let w = one_size(ctx, m, a, span)? as u8;
        return match b.kind {
            Kind::Imm(v) if v.known && v.v == 1 => op_rm(ctx, 0xd0 | w, n, a),
            Kind::R8(1) => op_rm(ctx, 0xd2 | w, n, a),
            Kind::Imm(_) => Err(ctx.error(b.span, format!("{}: the 8086 shifts by 1 or by CL", m))),
            _ => bad(ctx),
        };
    }

    if let Some(n) = lookup(&UNARY, m) {
        let [a] = &args[..] else { return bad(ctx) };
        if !a.is_rm() {
            return bad(ctx);
        }
        let w = one_size(ctx, m, a, span)? as u8;
        return op_rm(ctx, 0xf6 | w, n, a);
    }

    if let Some(op) = lookup(&JCC, m).or_else(|| lookup(&SHORT_ONLY, m)) {
        let [a] = &args[..] else { return bad(ctx) };
        let (Some(t), Dist::Any | Dist::Short) = (a.imm(), a.dist) else { return bad(ctx) };
        return jump_rel8(ctx, op, t, a.span);
    }

    match m {
        "MOV" => {
            let [a, b] = &args[..] else { return bad(ctx) };
            match (&a.kind, &b.kind) {
                (Kind::Sreg(s), _) if b.is_rm() && b.size() != Size::Byte && b.size() != Size::Dword => op_rm(ctx, 0x8e, *s, b),
                (_, Kind::Sreg(s)) if a.is_rm() && a.size() != Size::Byte && a.size() != Size::Dword => op_rm(ctx, 0x8c, *s, a),
                // AL/AX to and from a direct address
                (Kind::R8(0) | Kind::R16(0), Kind::Mem(mem @ Mem { rm: None, .. })) if b.size() == Size::Any || b.size() == a.size() => {
                    moffs(ctx, 0xa0 | matches!(a.kind, Kind::R16(_)) as u8, mem)
                }
                (Kind::Mem(mem @ Mem { rm: None, .. }), Kind::R8(0) | Kind::R16(0)) if a.size() == Size::Any || a.size() == b.size() => {
                    moffs(ctx, 0xa2 | matches!(b.kind, Kind::R16(_)) as u8, mem)
                }
                (Kind::R8(r), Kind::Imm(v)) if a.size == Size::Any || a.size == Size::Byte => {
                    ctx.emit_u8(0xb0 | r);
                    imm8(ctx, *v, b.span)
                }
                (Kind::R16(r), Kind::Imm(v)) if a.size == Size::Any || a.size == Size::Word => {
                    ctx.emit_u8(0xb8 | r);
                    imm16(ctx, *v, b.span)
                }
                (Kind::Mem(_), Kind::Imm(v)) => {
                    let w = one_size(ctx, m, a, span)?;
                    op_rm(ctx, 0xc6 | w as u8, 0, a)?;
                    if w {
                        imm16(ctx, *v, b.span)
                    } else {
                        imm8(ctx, *v, b.span)
                    }
                }
                _ => reg_rm(ctx, m, 0x88, a, b, span, true),
            }
        }
        "XCHG" => {
            let [a, b] = &args[..] else { return bad(ctx) };
            match (&a.kind, &b.kind) {
                (Kind::R16(0), Kind::R16(r)) | (Kind::R16(r), Kind::R16(0)) => {
                    ctx.emit_u8(0x90 | r);
                    Ok(())
                }
                _ => reg_rm(ctx, m, 0x86, a, b, span, false),
            }
        }
        "TEST" => {
            let [a, b] = &args[..] else { return bad(ctx) };
            if let Some(v) = b.imm() {
                if !a.is_rm() {
                    return bad(ctx);
                }
                let w = one_size(ctx, m, a, span)?;
                return match (&a.kind, w) {
                    (Kind::R8(0), false) => {
                        ctx.emit_u8(0xa8);
                        imm8(ctx, v, b.span)
                    }
                    (Kind::R16(0), true) => {
                        ctx.emit_u8(0xa9);
                        imm16(ctx, v, b.span)
                    }
                    (_, false) => {
                        op_rm(ctx, 0xf6, 0, a)?;
                        imm8(ctx, v, b.span)
                    }
                    (_, true) => {
                        op_rm(ctx, 0xf7, 0, a)?;
                        imm16(ctx, v, b.span)
                    }
                };
            }
            reg_rm(ctx, m, 0x84, a, b, span, false)
        }
        "INC" | "DEC" => {
            let [a] = &args[..] else { return bad(ctx) };
            let n = (m == "DEC") as u8;
            match a.kind {
                Kind::R16(r) => {
                    ctx.emit_u8(0x40 | n << 3 | r);
                    Ok(())
                }
                _ if a.is_rm() => {
                    let w = one_size(ctx, m, a, span)? as u8;
                    op_rm(ctx, 0xfe | w, n, a)
                }
                _ => bad(ctx),
            }
        }
        "PUSH" | "POP" => {
            let [a] = &args[..] else { return bad(ctx) };
            let pop = m == "POP";
            match a.kind {
                Kind::R16(r) => {
                    ctx.emit_u8(if pop { 0x58 } else { 0x50 } | r);
                    Ok(())
                }
                Kind::Sreg(1) if pop => Err(ctx.error(a.span, "pop cs does not exist")),
                Kind::Sreg(s) => {
                    ctx.emit_u8(s << 3 | 6 | pop as u8);
                    Ok(())
                }
                Kind::Mem(_) if matches!(a.size, Size::Any | Size::Word) => {
                    if pop {
                        op_rm(ctx, 0x8f, 0, a)
                    } else {
                        op_rm(ctx, 0xff, 6, a)
                    }
                }
                Kind::Imm(_) => Err(ctx.error(a.span, "pushing an immediate needs an 80186")),
                _ => bad(ctx),
            }
        }
        "LEA" | "LDS" | "LES" => {
            let [a, b] = &args[..] else { return bad(ctx) };
            let (Kind::R16(r), Kind::Mem(_)) = (&a.kind, &b.kind) else { return bad(ctx) };
            let op = match m {
                "LEA" => 0x8d,
                "LDS" => 0xc5,
                _ => 0xc4,
            };
            op_rm(ctx, op, *r, b)
        }
        "JMP" | "CALL" => {
            let [a] = &args[..] else { return bad(ctx) };
            let call = m == "CALL";
            match (&a.kind, a.dist) {
                (Kind::Imm(t), Dist::Short) if !call => jump_rel8(ctx, 0xeb, *t, a.span),
                (Kind::Imm(t), Dist::Any) if !call => {
                    let next = ctx.cursor() + 2;
                    if t.known && (-128..=127).contains(&(t.v - next)) {
                        jump_rel8(ctx, 0xeb, *t, a.span)
                    } else {
                        jump_rel16(ctx, 0xe9, *t);
                        Ok(())
                    }
                }
                (Kind::Imm(t), Dist::Any | Dist::Near) => {
                    jump_rel16(ctx, if call { 0xe8 } else { 0xe9 }, *t);
                    Ok(())
                }
                (Kind::Far(s, o), Dist::Any | Dist::Far) => {
                    ctx.emit_u8(if call { 0x9a } else { 0xea });
                    imm16(ctx, *o, a.span)?;
                    imm16(ctx, *s, a.span)
                }
                (Kind::R16(_), Dist::Any | Dist::Near) => op_rm(ctx, 0xff, if call { 2 } else { 4 }, a),
                (Kind::Mem(_), Dist::Any | Dist::Near) if matches!(a.size, Size::Any | Size::Word) => {
                    op_rm(ctx, 0xff, if call { 2 } else { 4 }, a)
                }
                (Kind::Mem(_), Dist::Far) if matches!(a.size, Size::Any | Size::Dword) => op_rm(ctx, 0xff, if call { 3 } else { 5 }, a),
                _ => bad(ctx),
            }
        }
        "RET" | "RETN" | "RETF" => {
            let far = (m == "RETF") as u8;
            match &args[..] {
                [] => {
                    ctx.emit_u8(0xc3 | far << 3);
                    Ok(())
                }
                [a] => {
                    let Some(v) = a.imm() else { return bad(ctx) };
                    ctx.emit_u8(0xc2 | far << 3);
                    imm16(ctx, v, a.span)
                }
                _ => bad(ctx),
            }
        }
        "INT" => {
            let [a] = &args[..] else { return bad(ctx) };
            let Some(v) = a.imm() else { return bad(ctx) };
            ctx.emit_u8(0xcd);
            let b = ctx.check_range(v, 0, 255, a.span)?;
            ctx.emit_u8(b as u8);
            Ok(())
        }
        "AAM" | "AAD" => {
            let op = if m == "AAM" { 0xd4 } else { 0xd5 };
            let v = match &args[..] {
                [] => Value { v: 10, known: true },
                [a] => a.imm().ok_or_else(|| bad_operands(ctx, m, span))?,
                _ => return bad(ctx),
            };
            ctx.emit_u8(op);
            imm8(ctx, v, span)
        }
        "IN" => {
            let [a, b] = &args[..] else { return bad(ctx) };
            let w = match a.kind {
                Kind::R8(0) => 0,
                Kind::R16(0) => 1,
                _ => return bad(ctx),
            };
            match b.kind {
                Kind::R16(2) => {
                    ctx.emit_u8(0xec | w);
                    Ok(())
                }
                Kind::Imm(v) => {
                    ctx.emit_u8(0xe4 | w);
                    let p = ctx.check_range(v, 0, 255, b.span)?;
                    ctx.emit_u8(p as u8);
                    Ok(())
                }
                _ => bad(ctx),
            }
        }
        "OUT" => {
            let [a, b] = &args[..] else { return bad(ctx) };
            let w = match b.kind {
                Kind::R8(0) => 0,
                Kind::R16(0) => 1,
                _ => return bad(ctx),
            };
            match a.kind {
                Kind::R16(2) => {
                    ctx.emit_u8(0xee | w);
                    Ok(())
                }
                Kind::Imm(v) => {
                    ctx.emit_u8(0xe6 | w);
                    let p = ctx.check_range(v, 0, 255, a.span)?;
                    ctx.emit_u8(p as u8);
                    Ok(())
                }
                _ => bad(ctx),
            }
        }
        _ => Err(ctx.error(span, format!("unknown instruction '{}'", m.to_ascii_lowercase()))),
    }
}

fn moffs(ctx: &mut Ctx, opcode: u8, mem: &Mem) -> Result<()> {
    if let Some(s) = mem.seg {
        ctx.emit_u8(SEG_PREFIX[s as usize]);
    }
    ctx.emit_u8(opcode);
    imm16(ctx, mem.disp.unwrap(), mem.span)
}

/// `op r/m, reg` (opcode `base` + w) and, when `swappable`, `op reg, mem` (`base` + 2 + w).
/// Without it (XCHG, TEST) the register goes in the reg field whichever side it is on.
fn reg_rm(ctx: &mut Ctx, m: &str, base: u8, a: &Arg, b: &Arg, span: Span, swappable: bool) -> Result<()> {
    let w = pair_size(ctx, m, a, b, span)? as u8;
    match (&a.kind, &b.kind) {
        (_, Kind::R8(r) | Kind::R16(r)) if a.is_rm() => op_rm(ctx, base | w, *r, a),
        (Kind::R8(r) | Kind::R16(r), Kind::Mem(_)) => op_rm(ctx, base | if swappable { 2 } else { 0 } | w, *r, b),
        _ => Err(bad_operands(ctx, m, span)),
    }
}

impl Cpu for I8086 {
    fn name(&self) -> &'static str {
        "8086"
    }

    fn description(&self) -> &'static str {
        "Intel 8086 / 8088, NASM syntax"
    }

    fn dialect(&self) -> Dialect {
        Dialect { dollar_hex: false, percent_bin: false, suffixes: true, nasm: true, ..Dialect::default() }
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        encode(mnemonic, ops, span, ctx)
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = ALU.to_vec();
        v.extend(SHIFTS);
        v.extend(UNARY.iter().map(|x| x.0));
        v.extend(JCC.iter().map(|x| x.0));
        v.extend(SHORT_ONLY.iter().map(|x| x.0));
        v.extend(SIMPLE.iter().map(|x| x.0));
        v.extend(PREFIXES.iter().map(|x| x.0));
        v.extend(OTHERS);
        v
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn b(src: &str) -> Vec<u8> {
        match assemble_str(src, "8086", &NoFs) {
            Ok(o) => o.bytes,
            Err(e) => panic!("{}: {}", src, e.render()),
        }
    }

    fn hex(src: &str) -> String {
        b(src).iter().map(|x| format!("{:02X}", x)).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn nasm_choices() {
        assert_eq!(hex("add ax, 5"), "83 C0 05");
        assert_eq!(hex("add ax, 1000"), "05 E8 03");
        assert_eq!(hex("add ax, 0xffff"), "83 C0 FF");
        assert_eq!(hex("add al, 5"), "04 05");
        assert_eq!(hex("add ax, bx"), "01 D8");
        assert_eq!(hex("add bx, [si]"), "03 1C");
        assert_eq!(hex("xchg ax, ax"), "90");
        assert_eq!(hex("xchg bx, ax"), "93");
        assert_eq!(hex("xchg bx, cx"), "87 CB");
        assert_eq!(hex("xchg al, bl"), "86 D8");
        assert_eq!(hex("xchg [bx], ax"), "87 07");
        assert_eq!(hex("int 3"), "CD 03");
        assert_eq!(hex("mov al, [1234h]"), "A0 34 12");
        assert_eq!(hex("mov [ds:bx], al"), "3E 88 07");
        assert_eq!(hex("mov [bp], al"), "88 46 00");
        assert_eq!(hex("mov [bx+0], al"), "88 07");
        assert_eq!(hex("test ax, bx"), "85 D8");
        assert_eq!(hex("sal al, 1"), "D0 E0");
        assert_eq!(hex("push word [bx]"), "FF 37");
        assert_eq!(hex("mov ax, cs"), "8C C8");
        assert_eq!(hex("rep movsb"), "F3 A4");
        assert_eq!(hex("es lodsb"), "26 AC");
        assert_eq!(hex("label: jmp label"), "EB FE");
        assert_eq!(hex("label: jmp near label"), "E9 FD FF");
        assert_eq!(hex("call far [bx]"), "FF 1F");
        assert_eq!(hex("jmp 1234h:5678h"), "EA 78 56 34 12");
    }

    #[test]
    fn addresses() {
        assert_eq!(hex("mov ax, [bx+si+4]"), "8B 40 04");
        assert_eq!(hex("mov ax, [si+bx-4]"), "8B 40 FC");
        assert_eq!(hex("mov ax, [bp+di+300]"), "8B 83 2C 01");
        assert_eq!(hex("mov byte [es:di], 7"), "26 C6 05 07");
        assert_eq!(hex("mov word es:[di], 7"), "26 C7 05 07 00");
        assert!(assemble_str("mov [bx], 5", "8086", &NoFs).is_err());
        assert!(assemble_str("mov ax, [bx+bp]", "8086", &NoFs).is_err());
        assert!(assemble_str("mov ax, [ax]", "8086", &NoFs).is_err());
        assert!(assemble_str("mov ax, bl", "8086", &NoFs).is_err());
    }

    #[test]
    fn nasm_source() {
        let src = "bits 16\ncpu 8086\norg 100h\nstart: mov dx, msg\n.again: jmp .again\nmsg db 'Hi$', 13, 10\ntimes 4-($-$$) % 4 db 0";
        let out = b(src);
        assert_eq!(&out[..5], &[0xba, 0x05, 0x01, 0xeb, 0xfe]);
        assert_eq!(&out[5..10], b"Hi$\r\n");
        assert_eq!(out.len() % 4, 0);
    }
}
