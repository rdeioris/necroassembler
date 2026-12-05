//! Sony SPC700, the sound CPU of the Super Nintendo, in the usual syntax (as WLA-DX and
//! bass): `!addr` is an absolute address, a plain one is on the direct page when it fits
//! (`$12+x`, `[$12+x]`, `[$12]+y`, `(x)+`, `$12.3` for a bit, `/$123.4` for its complement).
//!
//! SNES sources switch to it with `.spc700` and back with `.p816`; `.logical` assembles the
//! code for the address it will be copied to in the sound RAM.

use crate::asm::{Ctx, Value};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::{Dialect, Tok, Token};
use crate::parse::Operand;

pub struct Spc700;

/// OR AND EOR CMP ADC SBC share their modes; the opcode is the base plus the offset.
const ALU: [(&str, u8); 6] = [("OR", 0x00), ("AND", 0x20), ("EOR", 0x40), ("CMP", 0x60), ("ADC", 0x80), ("SBC", 0xA0)];
const ALU_MODES: [(&str, u8); 12] = [
    ("A,d", 0x04),
    ("A,!a", 0x05),
    ("A,(X)", 0x06),
    ("A,[d+X]", 0x07),
    ("A,#i", 0x08),
    ("d,d", 0x09),
    ("A,d+X", 0x14),
    ("A,!a+X", 0x15),
    ("A,!a+Y", 0x16),
    ("A,[d]+Y", 0x17),
    ("d,#i", 0x18),
    ("(X),(Y)", 0x19),
];

#[rustfmt::skip]
const TABLE: &[(&str, &str, u8)] = &[
    ("CMP", "X,!a", 0x1E), ("CMP", "X,d", 0x3E), ("CMP", "Y,!a", 0x5E), ("CMP", "Y,d", 0x7E),
    ("CMP", "Y,#i", 0xAD), ("CMP", "X,#i", 0xC8),
    ("OR1", "C,m.b", 0x0A), ("OR1", "C,/m.b", 0x2A), ("AND1", "C,m.b", 0x4A), ("AND1", "C,/m.b", 0x6A),
    ("EOR1", "C,m.b", 0x8A), ("MOV1", "C,m.b", 0xAA), ("MOV1", "m.b,C", 0xCA), ("NOT1", "m.b", 0xEA),
    ("ASL", "d", 0x0B), ("ASL", "!a", 0x0C), ("ASL", "d+X", 0x1B), ("ASL", "A", 0x1C),
    ("ROL", "d", 0x2B), ("ROL", "!a", 0x2C), ("ROL", "d+X", 0x3B), ("ROL", "A", 0x3C),
    ("LSR", "d", 0x4B), ("LSR", "!a", 0x4C), ("LSR", "d+X", 0x5B), ("LSR", "A", 0x5C),
    ("ROR", "d", 0x6B), ("ROR", "!a", 0x6C), ("ROR", "d+X", 0x7B), ("ROR", "A", 0x7C),
    ("DEC", "d", 0x8B), ("DEC", "!a", 0x8C), ("DEC", "d+X", 0x9B), ("DEC", "A", 0x9C), ("DEC", "X", 0x1D), ("DEC", "Y", 0xDC),
    ("INC", "d", 0xAB), ("INC", "!a", 0xAC), ("INC", "d+X", 0xBB), ("INC", "A", 0xBC), ("INC", "X", 0x3D), ("INC", "Y", 0xFC),
    ("PUSH", "PSW", 0x0D), ("PUSH", "A", 0x2D), ("PUSH", "X", 0x4D), ("PUSH", "Y", 0x6D),
    ("POP", "PSW", 0x8E), ("POP", "A", 0xAE), ("POP", "X", 0xCE), ("POP", "Y", 0xEE),
    ("TSET1", "!a", 0x0E), ("TCLR1", "!a", 0x4E),
    ("DECW", "d", 0x1A), ("INCW", "d", 0x3A), ("CMPW", "YA,d", 0x5A), ("ADDW", "YA,d", 0x7A),
    ("SUBW", "YA,d", 0x9A), ("MOVW", "YA,d", 0xBA), ("MOVW", "d,YA", 0xDA),
    ("JMP", "[!a+X]", 0x1F), ("JMP", "!a", 0x5F), ("CALL", "!a", 0x3F), ("PCALL", "u", 0x4F), ("TCALL", "n", 0x01),
    ("SET1", "d.b", 0x02), ("CLR1", "d.b", 0x12), ("BBS", "d.b,r", 0x03), ("BBC", "d.b,r", 0x13),
    ("CBNE", "d,r", 0x2E), ("CBNE", "d+X,r", 0xDE), ("DBNZ", "d,r", 0x6E), ("DBNZ", "Y,r", 0xFE),
    ("BPL", "r", 0x10), ("BMI", "r", 0x30), ("BVC", "r", 0x50), ("BVS", "r", 0x70),
    ("BCC", "r", 0x90), ("BCS", "r", 0xB0), ("BNE", "r", 0xD0), ("BEQ", "r", 0xF0), ("BRA", "r", 0x2F),
    ("NOP", "", 0x00), ("CLRP", "", 0x20), ("SETP", "", 0x40), ("CLRC", "", 0x60), ("SETC", "", 0x80),
    ("EI", "", 0xA0), ("DI", "", 0xC0), ("CLRV", "", 0xE0), ("RET", "", 0x6F), ("RETI", "", 0x7F),
    ("NOTC", "", 0xED), ("SLEEP", "", 0xEF), ("STOP", "", 0xFF), ("BRK", "", 0x0F),
    ("MUL", "YA", 0xCF), ("DIV", "YA,X", 0x9E), ("XCN", "A", 0x9F), ("DAS", "A", 0xBE), ("DAA", "A", 0xDF),
    ("MOV", "X,A", 0x5D), ("MOV", "A,X", 0x7D), ("MOV", "X,SP", 0x9D), ("MOV", "SP,X", 0xBD),
    ("MOV", "A,Y", 0xDD), ("MOV", "Y,A", 0xFD),
    ("MOV", "Y,#i", 0x8D), ("MOV", "d,#i", 0x8F), ("MOV", "X,#i", 0xCD), ("MOV", "A,#i", 0xE8),
    ("MOV", "(X)+,A", 0xAF), ("MOV", "A,(X)+", 0xBF),
    ("MOV", "d,A", 0xC4), ("MOV", "!a,A", 0xC5), ("MOV", "(X),A", 0xC6), ("MOV", "[d+X],A", 0xC7),
    ("MOV", "!a,X", 0xC9), ("MOV", "d,Y", 0xCB), ("MOV", "!a,Y", 0xCC),
    ("MOV", "d+X,A", 0xD4), ("MOV", "!a+X,A", 0xD5), ("MOV", "!a+Y,A", 0xD6), ("MOV", "[d]+Y,A", 0xD7),
    ("MOV", "d,X", 0xD8), ("MOV", "d+Y,X", 0xD9), ("MOV", "d+X,Y", 0xDB),
    ("MOV", "A,d", 0xE4), ("MOV", "A,!a", 0xE5), ("MOV", "A,(X)", 0xE6), ("MOV", "A,[d+X]", 0xE7),
    ("MOV", "X,!a", 0xE9), ("MOV", "Y,d", 0xEB), ("MOV", "Y,!a", 0xEC),
    ("MOV", "A,d+X", 0xF4), ("MOV", "A,!a+X", 0xF5), ("MOV", "A,!a+Y", 0xF6), ("MOV", "A,[d]+Y", 0xF7),
    ("MOV", "X,d", 0xF8), ("MOV", "X,d+Y", 0xF9), ("MOV", "d,d", 0xFA), ("MOV", "Y,d+X", 0xFB),
];

/// Every form of an instruction: (operand patterns, opcode).
fn forms(m: &str) -> Vec<(&'static str, u8)> {
    let mut v: Vec<(&'static str, u8)> = TABLE.iter().filter(|e| e.0 == m).map(|e| (e.1, e.2)).collect();
    if let Some((_, base)) = ALU.iter().find(|a| a.0 == m) {
        v.extend(ALU_MODES.iter().map(|(p, o)| (*p, base + o)));
    }
    v
}

/// An operand as written.
#[derive(Clone)]
enum Arg {
    Reg(&'static str),
    Imm(Operand, Value),
    /// an address without `!`: direct page when it fits; `index` is X or Y after `+`
    Plain(Operand, Value, Option<&'static str>),
    Abs(Operand, Value, Option<&'static str>),
    IndX,
    IndXInc,
    IndY,
    DpIndX(Operand, Value),
    AbsIndX(Operand, Value),
    DpIndY(Operand, Value),
    Bit(Operand, Value, Operand, Value, bool),
}

const REGS: [&str; 7] = ["A", "X", "Y", "YA", "SP", "PSW", "C"];

fn sub(tokens: &[Token], whole: &Operand) -> Operand {
    let span = match (tokens.first(), tokens.last()) {
        (Some(a), Some(b)) => a.span.to(b.span),
        _ => whole.span,
    };
    Operand { tokens: tokens.to_vec(), span }
}

fn ident(t: &Token, name: &str) -> bool {
    t.is_ident_ci(name)
}

/// `... + X` or `... + Y` at the end.
fn index_of(t: &[Token]) -> Option<&'static str> {
    if t.len() >= 3 && t[t.len() - 2].is_punct("+") {
        for r in ["X", "Y"] {
            if ident(&t[t.len() - 1], r) {
                return Some(r);
            }
        }
    }
    None
}

/// `addr.bit`: the lexer reads `$12.3` as `$12` and `.3`, and `flags.3` as one name.
fn split_bit(t: &[Token]) -> Option<(Vec<Token>, i64)> {
    let last = t.last()?;
    let Tok::Ident(name) = &last.tok else { return None };
    let (head, digits) = name.rsplit_once('.')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut addr = t[..t.len() - 1].to_vec();
    if !head.is_empty() {
        addr.push(Token { tok: Tok::Ident(head.to_string()), span: last.span, space_before: last.space_before });
    }
    (!addr.is_empty()).then(|| (addr, digits.parse().unwrap_or(99)))
}

fn parse_arg(op: &Operand, ctx: &mut Ctx, m: &str, span: Span) -> Result<Arg> {
    let t = &op.tokens[..];
    let bad = |ctx: &Ctx| bad_operands(ctx, m, span);
    if t.len() == 1 {
        if let Some(r) = REGS.iter().find(|r| ident(&t[0], r)) {
            return Ok(Arg::Reg(r));
        }
    }
    if op.starts_with("#") {
        let e = sub(&t[1..], op);
        let v = ctx.value(&e)?;
        return Ok(Arg::Imm(e, v));
    }
    // (X) (X)+ (Y)
    if t.len() >= 3 && t[0].is_punct("(") && t[2].is_punct(")") {
        match (t.len(), ident(&t[1], "X"), ident(&t[1], "Y")) {
            (3, true, _) => return Ok(Arg::IndX),
            (4, true, _) if t[3].is_punct("+") => return Ok(Arg::IndXInc),
            (3, _, true) => return Ok(Arg::IndY),
            _ => {}
        }
    }
    if t.first().is_some_and(|x| x.is_punct("[")) {
        // [d]+Y
        if t.len() >= 5 && t[t.len() - 3].is_punct("]") && t[t.len() - 2].is_punct("+") && ident(&t[t.len() - 1], "Y") {
            let e = sub(&t[1..t.len() - 3], op);
            let v = ctx.value(&e)?;
            return Ok(Arg::DpIndY(e, v));
        }
        // [d+X] [!a+X]
        if t.len() >= 5 && t[t.len() - 1].is_punct("]") && index_of(&t[..t.len() - 1]) == Some("X") {
            let inner = &t[1..t.len() - 3];
            if inner.first().is_some_and(|x| x.is_punct("!")) {
                let e = sub(&inner[1..], op);
                let v = ctx.value(&e)?;
                return Ok(Arg::AbsIndX(e, v));
            }
            let e = sub(inner, op);
            let v = ctx.value(&e)?;
            return Ok(Arg::DpIndX(e, v));
        }
        return Err(bad(ctx));
    }
    // addr.bit and /addr.bit
    let not = op.starts_with("/");
    let body = if not { &t[1..] } else { t };
    if let Some((addr, bit)) = split_bit(body) {
        let addr = if addr.first().is_some_and(|x| x.is_punct("!")) { addr[1..].to_vec() } else { addr };
        let e = sub(&addr, op);
        let b = sub(&body[body.len() - 1..], op);
        let v = ctx.value(&e)?;
        return Ok(Arg::Bit(e, v, b, Value { v: bit, known: true }, not));
    }
    if not {
        return Err(bad(ctx));
    }
    let abs = op.starts_with("!");
    let body = if abs { &t[1..] } else { t };
    let index = index_of(body);
    let e = sub(if index.is_some() { &body[..body.len() - 2] } else { body }, op);
    let v = ctx.value(&e)?;
    Ok(if abs { Arg::Abs(e, v, index) } else { Arg::Plain(e, v, index) })
}

fn small(v: &Value) -> bool {
    v.known && (0..=0xff).contains(&v.v)
}

/// Does `arg` fit `pat`? `strict`: a plain address only goes on the direct page when it fits.
/// `has_dp`: the instruction has direct page forms, so a plain address that fits one is on the
/// direct page (which `setp` can move to page 1) and is never taken as absolute.
fn fits(pat: &str, arg: &Arg, strict: bool, has_dp: bool) -> bool {
    let plain = |v: &Value, idx: &Option<&str>, want: Option<&str>| *idx == want && (!strict || small(v));
    let abs_ok = |v: &Value| !has_dp || !small(v);
    match (pat, arg) {
        (p, Arg::Reg(r)) => p == *r,
        ("#i", Arg::Imm(..)) => true,
        ("d", Arg::Plain(_, v, i)) => plain(v, i, None),
        ("d+X", Arg::Plain(_, v, i)) => plain(v, i, Some("X")),
        ("d+Y", Arg::Plain(_, v, i)) => plain(v, i, Some("Y")),
        ("!a", Arg::Abs(_, _, None)) | ("!a+X", Arg::Abs(_, _, Some("X"))) | ("!a+Y", Arg::Abs(_, _, Some("Y"))) => true,
        ("!a", Arg::Plain(_, v, None)) | ("!a+X", Arg::Plain(_, v, Some("X"))) | ("!a+Y", Arg::Plain(_, v, Some("Y"))) => abs_ok(v),
        ("r" | "n" | "u", Arg::Plain(_, _, None)) => true,
        ("(X)", Arg::IndX) | ("(X)+", Arg::IndXInc) | ("(Y)", Arg::IndY) => true,
        ("[d+X]", Arg::DpIndX(..)) | ("[!a+X]", Arg::AbsIndX(..)) | ("[d]+Y", Arg::DpIndY(..)) => true,
        ("m.b", Arg::Bit(.., false)) | ("/m.b", Arg::Bit(.., true)) | ("d.b", Arg::Bit(.., false)) => true,
        _ => false,
    }
}

/// Bytes an operand of this pattern takes.
fn size(pat: &str) -> i64 {
    match pat {
        "#i" | "d" | "d+X" | "d+Y" | "[d+X]" | "[d]+Y" | "d.b" | "u" | "r" => 1,
        "!a" | "!a+X" | "!a+Y" | "[!a+X]" | "m.b" | "/m.b" => 2,
        _ => 0,
    }
}

fn arg_value(arg: &Arg) -> Option<(&Operand, Value)> {
    match arg {
        Arg::Imm(e, v) | Arg::Plain(e, v, _) | Arg::Abs(e, v, _) | Arg::DpIndX(e, v) | Arg::AbsIndX(e, v) | Arg::DpIndY(e, v) => Some((e, *v)),
        Arg::Bit(e, v, ..) => Some((e, *v)),
        _ => None,
    }
}

pub(crate) fn encode(mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    let table = forms(mnemonic);
    if table.is_empty() {
        return Err(ctx.error(span, format!("unknown instruction '{}'", mnemonic)));
    }
    let args = ops.iter().map(|o| parse_arg(o, ctx, mnemonic, span)).collect::<Result<Vec<_>>>()?;
    let has_dp = table.iter().any(|(p, _)| p.split(',').any(|p| matches!(p, "d" | "d+X" | "d+Y" | "[d+X]" | "[d]+Y" | "d.b")));
    let pick = |strict: bool| {
        table
            .iter()
            .filter(|(p, _)| {
                let pats: Vec<&str> = if p.is_empty() { vec![] } else { p.split(',').collect() };
                pats.len() == args.len() && pats.iter().zip(&args).all(|(p, a)| fits(p, a, strict, has_dp))
            })
            .min_by_key(|(p, _)| p.split(',').map(size).sum::<i64>())
            .copied()
    };
    let Some((pat, mut opcode)) = pick(true).or_else(|| pick(false)) else {
        if let Some(Arg::Plain(e, v, _)) = args.iter().find(|a| matches!(a, Arg::Plain(_, v, _) if small(v))) {
            if has_dp {
                return Err(ctx.error(e.span, format!("{} has no direct page form here: write !${:X} for an absolute address", mnemonic, v.v)));
            }
        }
        return Err(bad_operands(ctx, mnemonic, span));
    };
    let pats: Vec<&str> = if pat.is_empty() { vec![] } else { pat.split(',').collect() };
    let len = 1 + pats.iter().map(|p| size(p)).sum::<i64>();
    let mut parts: Vec<Vec<u8>> = Vec::new();
    for (p, a) in pats.iter().zip(&args) {
        let mut b = Vec::new();
        match *p {
            "#i" | "d" | "d+X" | "d+Y" | "[d+X]" | "[d]+Y" | "u" => {
                let (e, v) = arg_value(a).unwrap();
                let x = if *p == "#i" { ctx.byte(v, e.span)? } else { ctx.check_range(v, 0, 0xff, e.span)? as u8 };
                b.push(x);
            }
            "!a" | "!a+X" | "!a+Y" | "[!a+X]" => {
                let (e, v) = arg_value(a).unwrap();
                b.extend((ctx.check_range(v, 0, 0xffff, e.span)? as u16).to_le_bytes());
            }
            "m.b" | "/m.b" | "d.b" => {
                let Arg::Bit(e, v, be, bv, _) = a else { unreachable!() };
                let bit = ctx.check_range(*bv, 0, 7, be.span)?;
                if *p == "d.b" {
                    b.push(ctx.check_range(*v, 0, 0xff, e.span)? as u8);
                    opcode |= (bit as u8) << 5;
                } else {
                    let addr = ctx.check_range(*v, 0, 0x1fff, e.span)?;
                    b.extend(((addr | bit << 13) as u16).to_le_bytes());
                }
            }
            "n" => {
                let (e, v) = arg_value(a).unwrap();
                opcode |= (ctx.check_range(v, 0, 15, e.span)? as u8) << 4;
            }
            "r" => {
                let (e, v) = arg_value(a).unwrap();
                let pc = ctx.pc();
                b.push(ctx.rel8(v, pc + len, e.span)?);
            }
            _ => {}
        }
        parts.push(b);
    }
    // with two operands that both take bytes, the second comes first (`mov $12, #$34`: 8F 34 12)
    if parts.len() == 2 && !parts[0].is_empty() && !parts[1].is_empty() && pats[1] != "r" {
        parts.swap(0, 1);
    }
    ctx.emit_u8(opcode);
    for p in parts {
        ctx.emit(&p);
    }
    Ok(())
}

pub(crate) fn mnemonics() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = ALU.iter().map(|a| a.0).collect();
    for e in TABLE {
        if !v.contains(&e.0) {
            v.push(e.0);
        }
    }
    v
}

impl Cpu for Spc700 {
    fn name(&self) -> &'static str {
        "spc700"
    }

    fn description(&self) -> &'static str {
        "Sony SPC700 (Super Nintendo sound CPU)"
    }

    fn dialect(&self) -> Dialect {
        Dialect { dollar_hex: true, percent_bin: true, ..Dialect::default() }
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        mnemonics()
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        encode(mnemonic, ops, span, ctx)
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn asm(s: &str) -> Vec<u8> {
        match assemble_str(s, "spc700", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}", f.render()),
        }
    }

    #[test]
    fn modes() {
        // the same lines as WLA-DX
        let src = "mov a,#$12\nmov a,!$1234\nmov a,$12\nmov a,$12+x\nmov a,(x)\nmov a,(x)+\nmov a,[$12+x]\n\
                   mov a,[$12]+y\nmov $12,#$34\nset1 $12.3\nmov1 c,$123.5\ncall !$1234\ntcall 3\nmovw ya,$12";
        assert_eq!(
            asm(src),
            [
                0xE8, 0x12, 0xE5, 0x34, 0x12, 0xE4, 0x12, 0xF4, 0x12, 0xE6, 0xBF, 0xE7, 0x12, 0xF7, 0x12, 0x8F, 0x34, 0x12, 0x62,
                0x12, 0xAA, 0x23, 0xA1, 0x3F, 0x34, 0x12, 0x31, 0xBA, 0x12
            ]
        );
        assert_eq!(asm("mov a,$1234"), [0xE5, 0x34, 0x12]);
        assert_eq!(asm("mov $12,$34"), [0xFA, 0x34, 0x12]);
        assert_eq!(asm("jmp [!$1234+x]"), [0x1F, 0x34, 0x12]);
        assert_eq!(asm("and1 c,/$123.5"), [0x6A, 0x23, 0xA1]);
        assert_eq!(asm("flags = $20\nset1 flags.7\nmov1 c, !flags.1"),[0xE2, 0x20, 0xAA, 0x20, 0x20]);
    }

    #[test]
    fn branches() {
        assert_eq!(asm(".org $200\nl: bbs $12.3, l"), [0x63, 0x12, 0xFD]);
        assert_eq!(asm(".org $200\nl: dbnz y, l"), [0xFE, 0xFE]);
        assert_eq!(asm(".org $200\nl: cbne $12+x, l"), [0xDE, 0x12, 0xFD]);
        assert!(assemble_str("tcall 16", "spc700", &NoFs).is_err());
        // no direct page form with Y: an absolute address has to say so
        assert!(assemble_str("mov a,$12+y", "spc700", &NoFs).is_err());
        assert_eq!(asm("mov a,!$12+y"), [0xF6, 0x12, 0x00]);
        assert_eq!(asm("jmp $12"), [0x5F, 0x12, 0x00]);
    }
}
