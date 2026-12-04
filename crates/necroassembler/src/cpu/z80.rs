//! Zilog Z80 (Master System, Game Gear, ZX Spectrum, MSX, CPC), including the widely used
//! undocumented forms (IXH/IXL/IYH/IYL, SLL, `IN F,(C)`, `OUT (C),0`, DDCB copy forms).

use crate::asm::Ctx;
use crate::cpu::lr35902::ops::{cond, indirect, inner_is, sub};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::Dialect;
use crate::parse::Operand;

pub struct Z80;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ix {
    X,
    Y,
}

impl Ix {
    fn prefix(self) -> u8 {
        match self {
            Ix::X => 0xDD,
            Ix::Y => 0xFD,
        }
    }
}

/// An 8-bit register operand.
#[derive(Clone, Debug)]
struct R8 {
    code: u8,
    ix: Option<Ix>,
    /// Displacement expression for `(IX+d)`.
    disp: Option<Operand>,
    /// IXH/IXL/IYH/IYL
    half: bool,
    /// (HL) or (IX+d)
    mem: bool,
    /// Plain H or L (cannot be combined with an index prefix)
    plain_hl: bool,
}

const RESERVED: &[&str] = &[
    "A", "B", "C", "D", "E", "H", "L", "I", "R", "AF", "AF'", "BC", "DE", "HL", "SP", "IX", "IY", "IXH", "IXL", "IYH", "IYL",
    "NZ", "Z", "NC", "PO", "PE", "P", "M",
];

fn is_value(op: &Operand) -> bool {
    crate::cpu::lr35902::ops::is_value(op, RESERVED)
}

fn ix_name(s: &str) -> Option<Ix> {
    match s.to_ascii_uppercase().as_str() {
        "IX" => Some(Ix::X),
        "IY" => Some(Ix::Y),
        _ => None,
    }
}

/// `(IX)`, `(IX+d)`, `(IX-d)` → index and displacement
fn index_mem(op: &Operand) -> Option<(Ix, Option<Operand>)> {
    let inner = indirect(op)?;
    let ix = ix_name(inner.first()?.ident()?)?;
    match inner.len() {
        1 => Some((ix, None)),
        _ if inner[1].is_punct("+") && inner.len() > 2 => Some((ix, Some(sub(op, &inner[2..])))),
        _ if inner[1].is_punct("-") && inner.len() > 2 => Some((ix, Some(sub(op, &inner[1..])))),
        _ => None,
    }
}

fn r8(op: &Operand) -> Option<R8> {
    let plain = |code, plain_hl| R8 { code, ix: None, disp: None, half: false, mem: false, plain_hl };
    if inner_is(op, &["HL"]) {
        return Some(R8 { code: 6, ix: None, disp: None, half: false, mem: true, plain_hl: false });
    }
    if let Some((ix, disp)) = index_mem(op) {
        return Some(R8 { code: 6, ix: Some(ix), disp, half: false, mem: true, plain_hl: false });
    }
    let n = op.ident()?.to_ascii_uppercase();
    Some(match n.as_str() {
        "B" => plain(0, false),
        "C" => plain(1, false),
        "D" => plain(2, false),
        "E" => plain(3, false),
        "H" => plain(4, true),
        "L" => plain(5, true),
        "A" => plain(7, false),
        "IXH" | "HX" => R8 { code: 4, ix: Some(Ix::X), disp: None, half: true, mem: false, plain_hl: false },
        "IXL" | "LX" => R8 { code: 5, ix: Some(Ix::X), disp: None, half: true, mem: false, plain_hl: false },
        "IYH" | "HY" => R8 { code: 4, ix: Some(Ix::Y), disp: None, half: true, mem: false, plain_hl: false },
        "IYL" | "LY" => R8 { code: 5, ix: Some(Ix::Y), disp: None, half: true, mem: false, plain_hl: false },
        _ => return None,
    })
}

/// BC DE HL/IX/IY SP(or AF) → (code, index)
fn r16(op: &Operand, af: bool) -> Option<(u8, Option<Ix>)> {
    let n = op.ident()?.to_ascii_uppercase();
    Some(match n.as_str() {
        "BC" => (0, None),
        "DE" => (1, None),
        "HL" => (2, None),
        "IX" => (2, Some(Ix::X)),
        "IY" => (2, Some(Ix::Y)),
        "SP" if !af => (3, None),
        "AF" if af => (3, None),
        _ => return None,
    })
}

const ALU: &[&str] = &["ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP"];
const ROT: &[&str] = &["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SLL", "SRL"];

const SIMPLE: &[(&str, &[u8])] = &[
    ("NOP", &[0x00]),
    ("HALT", &[0x76]),
    ("DI", &[0xF3]),
    ("EI", &[0xFB]),
    ("EXX", &[0xD9]),
    ("RLCA", &[0x07]),
    ("RRCA", &[0x0F]),
    ("RLA", &[0x17]),
    ("RRA", &[0x1F]),
    ("DAA", &[0x27]),
    ("CPL", &[0x2F]),
    ("SCF", &[0x37]),
    ("CCF", &[0x3F]),
    ("NEG", &[0xED, 0x44]),
    ("RETN", &[0xED, 0x45]),
    ("RETI", &[0xED, 0x4D]),
    ("RRD", &[0xED, 0x67]),
    ("RLD", &[0xED, 0x6F]),
    ("LDI", &[0xED, 0xA0]),
    ("CPI", &[0xED, 0xA1]),
    ("INI", &[0xED, 0xA2]),
    ("OUTI", &[0xED, 0xA3]),
    ("LDD", &[0xED, 0xA8]),
    ("CPD", &[0xED, 0xA9]),
    ("IND", &[0xED, 0xAA]),
    ("OUTD", &[0xED, 0xAB]),
    ("LDIR", &[0xED, 0xB0]),
    ("CPIR", &[0xED, 0xB1]),
    ("INIR", &[0xED, 0xB2]),
    ("OTIR", &[0xED, 0xB3]),
    ("LDDR", &[0xED, 0xB8]),
    ("CPDR", &[0xED, 0xB9]),
    ("INDR", &[0xED, 0xBA]),
    ("OTDR", &[0xED, 0xBB]),
];

struct Enc<'c, 'a> {
    ctx: &'c mut Ctx<'a>,
    m: &'c str,
    span: Span,
}

impl Enc<'_, '_> {
    fn bad(&self) -> crate::diag::Diagnostic {
        bad_operands(self.ctx, self.m, self.span)
    }

    fn imm8(&mut self, op: &Operand) -> Result<u8> {
        let v = self.ctx.value(op)?;
        self.ctx.byte(v, op.span)
    }

    fn imm16(&mut self, op: &Operand) -> Result<[u8; 2]> {
        let v = self.ctx.value(op)?;
        Ok(self.ctx.word(v, op.span)?.to_le_bytes())
    }

    fn disp(&mut self, d: &Option<Operand>) -> Result<u8> {
        match d {
            None => Ok(0),
            Some(op) => {
                let v = self.ctx.value(op)?;
                Ok(self.ctx.check_range(v, -128, 127, op.span)? as u8)
            }
        }
    }

    /// A jump/call target: parentheses would mean memory indirection, which does not exist.
    fn target(&mut self, op: &Operand) -> Result<[u8; 2]> {
        if indirect(op).is_some() || !is_value(op) {
            return Err(self.bad());
        }
        self.imm16(op)
    }

    fn rel(&mut self, op: &Operand) -> Result<u8> {
        if indirect(op).is_some() || !is_value(op) {
            return Err(self.bad());
        }
        let v = self.ctx.value(op)?;
        let base = self.ctx.pc() + 2;
        self.ctx.rel8(v, base, op.span)
    }

    /// Checks that two 8-bit operands can be used together and returns the shared index.
    fn combine(&self, a: &R8, b: &R8) -> Result<Option<Ix>> {
        if a.mem && b.mem {
            return Err(self.bad());
        }
        let ix = match (a.ix, b.ix) {
            (Some(x), Some(y)) if x != y => return Err(self.bad()),
            (x, y) => x.or(y),
        };
        if ix.is_some() {
            let (idx, other) = if a.ix.is_some() { (a, b) } else { (b, a) };
            if idx.mem && other.half {
                return Err(self.bad());
            }
            if idx.half && (other.plain_hl || other.mem) {
                return Err(self.bad());
            }
        }
        Ok(ix)
    }

    /// prefix? opcode disp? tail
    fn with_index(&mut self, r: &R8, opcode: u8, tail: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        if let Some(ix) = r.ix {
            out.push(ix.prefix());
        }
        out.push(opcode);
        if r.ix.is_some() && r.mem {
            out.push(self.disp(&r.disp)?);
        }
        out.extend_from_slice(tail);
        Ok(out)
    }

    fn prefixed(ix: Option<Ix>, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(ix) = ix {
            out.push(ix.prefix());
        }
        out.extend_from_slice(bytes);
        out
    }

    fn ld(&mut self, a: &Operand, b: &Operand) -> Result<Vec<u8>> {
        // special registers
        if a.is("A") && b.is("I") {
            return Ok(vec![0xED, 0x57]);
        }
        if a.is("A") && b.is("R") {
            return Ok(vec![0xED, 0x5F]);
        }
        if a.is("I") && b.is("A") {
            return Ok(vec![0xED, 0x47]);
        }
        if a.is("R") && b.is("A") {
            return Ok(vec![0xED, 0x4F]);
        }
        if let Some(d) = r8(a) {
            if let Some(s) = r8(b) {
                if d.mem && s.mem {
                    return Err(self.bad());
                }
                let ix = self.combine(&d, &s)?;
                let mem = if d.mem { &d } else { &s };
                let mut r = mem.clone();
                r.ix = ix;
                return self.with_index(&r, 0x40 | d.code << 3 | s.code, &[]);
            }
            if d.code == 7 && !d.mem && !d.half {
                if inner_is(b, &["BC"]) {
                    return Ok(vec![0x0A]);
                }
                if inner_is(b, &["DE"]) {
                    return Ok(vec![0x1A]);
                }
                if let Some(inner) = indirect(b) {
                    let e = sub(b, inner);
                    let mut out = vec![0x3A];
                    out.extend(self.imm16(&e)?);
                    return Ok(out);
                }
            }
            if is_value(b) {
                let n = self.imm8(b)?;
                return self.with_index(&d, 0x06 | d.code << 3, &[n]);
            }
            return Err(self.bad());
        }
        if b.is("A") {
            if inner_is(a, &["BC"]) {
                return Ok(vec![0x02]);
            }
            if inner_is(a, &["DE"]) {
                return Ok(vec![0x12]);
            }
        }
        // 16-bit
        if let Some((rr, ix)) = r16(a, false) {
            if rr == 3 {
                if let Some((2, six)) = r16(b, false) {
                    return Ok(Self::prefixed(six, &[0xF9]));
                }
            }
            if let Some(inner) = indirect(b) {
                let e = sub(b, inner);
                let addr = self.imm16(&e)?;
                return Ok(if rr == 2 {
                    Self::prefixed(ix, &[0x2A, addr[0], addr[1]])
                } else {
                    vec![0xED, 0x4B | rr << 4, addr[0], addr[1]]
                });
            }
            if is_value(b) {
                let v = self.imm16(b)?;
                return Ok(Self::prefixed(ix, &[0x01 | rr << 4, v[0], v[1]]));
            }
            return Err(self.bad());
        }
        if let Some(inner) = indirect(a) {
            let e = sub(a, inner);
            if b.is("A") {
                let addr = self.imm16(&e)?;
                return Ok(vec![0x32, addr[0], addr[1]]);
            }
            if let Some((rr, ix)) = r16(b, false) {
                let addr = self.imm16(&e)?;
                return Ok(if rr == 2 {
                    Self::prefixed(ix, &[0x22, addr[0], addr[1]])
                } else {
                    vec![0xED, 0x43 | rr << 4, addr[0], addr[1]]
                });
            }
        }
        Err(self.bad())
    }

    fn alu(&mut self, b: &Operand) -> Result<Vec<u8>> {
        let op = ALU.iter().position(|x| *x == self.m).unwrap() as u8;
        if let Some(r) = r8(b) {
            return self.with_index(&r, 0x80 | op << 3 | r.code, &[]);
        }
        if is_value(b) {
            return Ok(vec![0xC6 | op << 3, self.imm8(b)?]);
        }
        Err(self.bad())
    }

    /// RLC..SRL, BIT/RES/SET. `copy` is the undocumented DDCB destination register.
    fn cb(&mut self, base: u8, r: &Operand, copy: Option<&Operand>) -> Result<Vec<u8>> {
        let r = r8(r).ok_or_else(|| self.bad())?;
        if r.half {
            return Err(self.bad());
        }
        match (r.ix, copy) {
            (None, None) => Ok(vec![0xCB, base | r.code]),
            (Some(ix), copy) => {
                let low = match copy {
                    None => 6,
                    Some(c) => match r8(c) {
                        Some(c) if c.ix.is_none() && !c.mem => c.code,
                        _ => return Err(self.bad()),
                    },
                };
                let d = self.disp(&r.disp)?;
                Ok(vec![ix.prefix(), 0xCB, d, base | low])
            }
            (None, Some(_)) => Err(self.bad()),
        }
    }

    fn bit_number(&mut self, b: &Operand) -> Result<u8> {
        let v = self.ctx.value(b)?;
        Ok(self.ctx.check_range(v, 0, 7, b.span)? as u8)
    }

    fn encode(&mut self, ops: &[Operand]) -> Result<Vec<u8>> {
        let m = self.m;
        Ok(match (m, ops) {
            (_, []) if SIMPLE.iter().any(|s| s.0 == m) => SIMPLE.iter().find(|s| s.0 == m).unwrap().1.to_vec(),
            ("LD", [a, b]) => self.ld(a, b)?,
            ("EX", [a, b]) => {
                if a.is("AF") && (b.is("AF'") || b.is("AF")) {
                    vec![0x08]
                } else if a.is("DE") && b.is("HL") {
                    vec![0xEB]
                } else if inner_is(a, &["SP"]) {
                    match r16(b, false) {
                        Some((2, ix)) => Self::prefixed(ix, &[0xE3]),
                        _ => return Err(self.bad()),
                    }
                } else {
                    return Err(self.bad());
                }
            }
            ("PUSH", [r]) | ("POP", [r]) => {
                let (rr, ix) = r16(r, true).ok_or_else(|| self.bad())?;
                Self::prefixed(ix, &[if m == "PUSH" { 0xC5 } else { 0xC1 } | rr << 4])
            }
            ("ADD", [a, b]) if r16(a, false).is_some_and(|(c, _)| c == 2) => {
                let (_, dix) = r16(a, false).unwrap();
                let (rr, six) = r16(b, false).ok_or_else(|| self.bad())?;
                if rr == 2 && six != dix {
                    return Err(self.bad());
                }
                Self::prefixed(dix, &[0x09 | rr << 4])
            }
            ("ADC", [a, b]) | ("SBC", [a, b]) if a.is("HL") => {
                let (rr, ix) = r16(b, false).ok_or_else(|| self.bad())?;
                if ix.is_some() {
                    return Err(self.bad());
                }
                vec![0xED, if m == "ADC" { 0x4A } else { 0x42 } | rr << 4]
            }
            (_, [a, b]) if ALU.contains(&m) && a.is("A") => self.alu(b)?,
            (_, [b]) if ALU.contains(&m) => self.alu(b)?,
            ("INC", [r]) | ("DEC", [r]) => {
                let dec = m == "DEC";
                if let Some(r) = r8(r) {
                    self.with_index(&r, if dec { 0x05 } else { 0x04 } | r.code << 3, &[])?
                } else if let Some((rr, ix)) = r16(r, false) {
                    Self::prefixed(ix, &[if dec { 0x0B } else { 0x03 } | rr << 4])
                } else {
                    return Err(self.bad());
                }
            }
            (_, [r]) if ROT.contains(&m) || m == "SL1" => {
                let op = if m == "SL1" { 6 } else { ROT.iter().position(|x| *x == m).unwrap() as u8 };
                self.cb(op << 3, r, None)?
            }
            (_, [r, c]) if ROT.contains(&m) || m == "SL1" => {
                let op = if m == "SL1" { 6 } else { ROT.iter().position(|x| *x == m).unwrap() as u8 };
                self.cb(op << 3, r, Some(c))?
            }
            ("BIT", [b, r]) => {
                let bit = self.bit_number(b)?;
                self.cb(0x40 | bit << 3, r, None)?
            }
            ("RES", [b, r]) | ("SET", [b, r]) => {
                let bit = self.bit_number(b)?;
                self.cb(if m == "RES" { 0x80 } else { 0xC0 } | bit << 3, r, None)?
            }
            ("RES", [b, r, c]) | ("SET", [b, r, c]) => {
                let bit = self.bit_number(b)?;
                self.cb(if m == "RES" { 0x80 } else { 0xC0 } | bit << 3, r, Some(c))?
            }
            ("JP", [t]) => {
                let target = indirect(t).map(|i| sub(t, i));
                let reg = target.as_ref().unwrap_or(t);
                match r16(reg, false) {
                    Some((2, ix)) => Self::prefixed(ix, &[0xE9]),
                    _ if indirect(t).is_some() => return Err(self.bad()),
                    _ => {
                        let v = self.target(t)?;
                        vec![0xC3, v[0], v[1]]
                    }
                }
            }
            ("JP", [c, t]) => {
                let c = cond(c, 8).ok_or_else(|| self.bad())?;
                let v = self.target(t)?;
                vec![0xC2 | c << 3, v[0], v[1]]
            }
            ("CALL", [t]) => {
                let v = self.target(t)?;
                vec![0xCD, v[0], v[1]]
            }
            ("CALL", [c, t]) => {
                let c = cond(c, 8).ok_or_else(|| self.bad())?;
                let v = self.target(t)?;
                vec![0xC4 | c << 3, v[0], v[1]]
            }
            ("JR", [t]) => vec![0x18, self.rel(t)?],
            ("JR", [c, t]) => {
                let c = cond(c, 4).ok_or_else(|| self.bad())?;
                vec![0x20 | c << 3, self.rel(t)?]
            }
            ("DJNZ", [t]) => vec![0x10, self.rel(t)?],
            ("RET", []) => vec![0xC9],
            ("RET", [c]) => {
                let c = cond(c, 8).ok_or_else(|| self.bad())?;
                vec![0xC0 | c << 3]
            }
            ("RST", [n]) => {
                let v = self.ctx.value(n)?;
                if self.ctx.final_pass && !(v.v >= 0 && v.v <= 0x38 && v.v % 8 == 0) {
                    return Err(self.ctx.error(n.span, "RST vector must be one of $00, $08, ... $38"));
                }
                vec![0xC7 | (v.v as u8 & 0x38)]
            }
            ("IM", [n]) => {
                let v = self.ctx.value(n)?;
                match v.v {
                    0 => vec![0xED, 0x46],
                    1 => vec![0xED, 0x56],
                    2 => vec![0xED, 0x5E],
                    _ if !self.ctx.final_pass => vec![0xED, 0x46],
                    _ => return Err(self.ctx.error(n.span, "IM takes 0, 1 or 2")),
                }
            }
            ("IN", [p]) if inner_is(p, &["C"]) => vec![0xED, 0x70],
            ("IN", [r, p]) if inner_is(p, &["C"]) => {
                if r.is("F") {
                    vec![0xED, 0x70]
                } else {
                    match r8(r) {
                        Some(r) if !r.mem && r.ix.is_none() => vec![0xED, 0x40 | r.code << 3],
                        _ => return Err(self.bad()),
                    }
                }
            }
            ("IN", [a, p]) if a.is("A") && indirect(p).is_some() => {
                let e = sub(p, indirect(p).unwrap());
                vec![0xDB, self.imm8(&e)?]
            }
            ("OUT", [p, r]) if inner_is(p, &["C"]) => {
                if is_value(r) {
                    let v = self.ctx.value(r)?;
                    if self.ctx.final_pass && v.v != 0 {
                        return Err(self.ctx.error(r.span, "OUT (C) only accepts a register or 0"));
                    }
                    vec![0xED, 0x71]
                } else {
                    match r8(r) {
                        Some(r) if !r.mem && r.ix.is_none() => vec![0xED, 0x41 | r.code << 3],
                        _ => return Err(self.bad()),
                    }
                }
            }
            ("OUT", [p, a]) if a.is("A") && indirect(p).is_some() => {
                let e = sub(p, indirect(p).unwrap());
                vec![0xD3, self.imm8(&e)?]
            }
            _ => {
                if MNEMONICS.contains(&m) {
                    return Err(self.bad());
                }
                return Err(self.ctx.error(self.span, format!("unknown instruction '{}'", m)));
            }
        })
    }
}

const MNEMONICS: &[&str] = &[
    "LD", "EX", "PUSH", "POP", "ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP", "INC", "DEC", "RLC", "RRC", "RL",
    "RR", "SLA", "SRA", "SLL", "SL1", "SRL", "BIT", "RES", "SET", "JP", "JR", "DJNZ", "CALL", "RET", "RST", "IM", "IN",
    "OUT",
];

impl Cpu for Z80 {
    fn name(&self) -> &'static str {
        "z80"
    }

    fn description(&self) -> &'static str {
        "Zilog Z80 (Master System, Game Gear, ZX Spectrum, MSX)"
    }

    fn dialect(&self) -> Dialect {
        Dialect { dollar_hex: true, percent_bin: true, suffixes: true, ident_quote_suffix: true, ..Dialect::default() }
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = SIMPLE.iter().map(|s| s.0).collect();
        v.extend_from_slice(MNEMONICS);
        v
    }

    fn encode(&self, m: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        let bytes = Enc { ctx, m, span }.encode(ops)?;
        ctx.emit(&bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn asm(s: &str) -> Vec<u8> {
        match assemble_str(s, "z80", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}: {}", s, f.render()),
        }
    }

    fn fails(s: &str) {
        assert!(assemble_str(s, "z80", &NoFs).is_err(), "should fail: {}", s);
    }

    #[test]
    fn index_registers() {
        assert_eq!(asm("LD A,(IX+5)"), [0xDD, 0x7E, 0x05]);
        assert_eq!(asm("LD (IX+5),A"), [0xDD, 0x77, 0x05]);
        assert_eq!(asm("LD (IY-1),$12"), [0xFD, 0x36, 0xFF, 0x12]);
        assert_eq!(asm("LD (IX+5),$12"), [0xDD, 0x36, 0x05, 0x12]);
        assert_eq!(asm("LD H,(IX+1)"), [0xDD, 0x66, 0x01]);
        assert_eq!(asm("LD IXH,A"), [0xDD, 0x67]);
        assert_eq!(asm("LD IXH,IXL"), [0xDD, 0x65]);
        assert_eq!(asm("BIT 0,(IX+5)"), [0xDD, 0xCB, 0x05, 0x46]);
        assert_eq!(asm("RLC (IY+2),B"), [0xFD, 0xCB, 0x02, 0x00]);
        assert_eq!(asm("LD A,(IX)"), [0xDD, 0x7E, 0x00]);
        assert_eq!(asm("ADD IX,IX"), [0xDD, 0x29]);
        assert_eq!(asm("JP (IY)"), [0xFD, 0xE9]);
        assert_eq!(asm("EX (SP),IX"), [0xDD, 0xE3]);
        fails("LD IXH,H");
        fails("LD IXH,IYL");
        fails("LD (IX+1),IXH");
        fails("ADD IX,HL");
        fails("LD A,(IX+128)");
    }

    #[test]
    fn misc() {
        assert_eq!(asm("EX AF,AF'\nNOP"), [0x08, 0x00]);
        assert_eq!(asm("LD A,10H"), [0x3E, 0x10]);
        assert_eq!(asm("RST $38"), [0xFF]);
        assert_eq!(asm("RST 08H"), [0xCF]);
        assert_eq!(asm("IM 2"), [0xED, 0x5E]);
        assert_eq!(asm("IN F,(C)"), [0xED, 0x70]);
        assert_eq!(asm("OUT (C),0"), [0xED, 0x71]);
        assert_eq!(asm("LD BC,($1234)"), [0xED, 0x4B, 0x34, 0x12]);
        assert_eq!(asm("LD ($1234),HL"), [0x22, 0x34, 0x12]);
        assert_eq!(asm("loop: DJNZ loop"), [0x10, 0xFE]);
        fails("LD HL,(IX+5)");
        fails("OUT (IX+5),A");
    }
}
