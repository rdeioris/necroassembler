//! Sharp LR35902 / SM83 (Game Boy, Game Boy Color).

use crate::asm::Ctx;
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::{Dialect, Tok, Token};
use crate::parse::Operand;

pub struct Lr35902;

/// Operand helpers shared with the Z80 back end.
pub(crate) mod ops {
    use super::*;

    pub fn indirect(op: &Operand) -> Option<&[Token]> {
        op.wrapped("(", ")").or_else(|| op.wrapped("[", "]"))
    }

    pub fn inner_is(op: &Operand, names: &[&str]) -> bool {
        match indirect(op) {
            Some([t]) => names.iter().any(|n| t.is_ident_ci(n)),
            _ => false,
        }
    }

    pub fn inner_tokens(op: &Operand) -> Option<Vec<String>> {
        indirect(op).map(|ts| {
            ts.iter()
                .map(|t| match &t.tok {
                    Tok::Ident(s) => s.to_ascii_uppercase(),
                    Tok::Punct(p) => p.to_string(),
                    Tok::Num(n) => n.to_string(),
                    _ => "?".to_string(),
                })
                .collect()
        })
    }

    pub fn sub(op: &Operand, tokens: &[Token]) -> Operand {
        let span = match (tokens.first(), tokens.last()) {
            (Some(a), Some(b)) => a.span.to(b.span),
            _ => op.span,
        };
        Operand { tokens: tokens.to_vec(), span }
    }

    /// B C D E H L (HL) A → 0..7
    pub fn reg8(op: &Operand) -> Option<u8> {
        if inner_is(op, &["HL"]) {
            return Some(6);
        }
        let n = op.ident()?.to_ascii_uppercase();
        ["B", "C", "D", "E", "H", "L", "", "A"].iter().position(|r| *r == n && !r.is_empty()).map(|i| i as u8)
    }

    /// BC DE HL SP → 0..3 (or AF in place of SP when `af` is set)
    pub fn reg16(op: &Operand, af: bool) -> Option<u8> {
        let n = op.ident()?.to_ascii_uppercase();
        let last = if af { "AF" } else { "SP" };
        ["BC", "DE", "HL", last].iter().position(|r| *r == n).map(|i| i as u8)
    }

    /// NZ Z NC C (PO PE P M on the Z80) → 0..7
    pub fn cond(op: &Operand, max: usize) -> Option<u8> {
        let n = op.ident()?.to_ascii_uppercase();
        ["NZ", "Z", "NC", "C", "PO", "PE", "P", "M"][..max].iter().position(|r| *r == n).map(|i| i as u8)
    }

    /// An operand that is a plain expression (not a register, not indirect, not immediate syntax).
    pub fn is_value(op: &Operand, reserved: &[&str]) -> bool {
        if indirect(op).is_some() {
            return false;
        }
        match op.ident() {
            Some(s) => !reserved.iter().any(|r| r.eq_ignore_ascii_case(s)),
            None => true,
        }
    }
}

use ops::*;

const RESERVED: &[&str] = &["A", "B", "C", "D", "E", "H", "L", "AF", "BC", "DE", "HL", "SP", "NZ", "Z", "NC", "HLI", "HLD"];

const ALU: &[&str] = &["ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP"];
const CB_ROT: &[&str] = &["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SWAP", "SRL"];

const SIMPLE: &[(&str, &[u8])] = &[
    ("NOP", &[0x00]),
    ("HALT", &[0x76]),
    ("DI", &[0xF3]),
    ("EI", &[0xFB]),
    ("RLCA", &[0x07]),
    ("RRCA", &[0x0F]),
    ("RLA", &[0x17]),
    ("RRA", &[0x1F]),
    ("DAA", &[0x27]),
    ("CPL", &[0x2F]),
    ("SCF", &[0x37]),
    ("CCF", &[0x3F]),
    ("RETI", &[0xD9]),
];

/// `(HL+)` → Some(true), `(HL-)` → Some(false). Also `(HLI)`/`(HLD)`.
fn hl_incdec(op: &Operand) -> Option<bool> {
    let t = inner_tokens(op)?;
    match t.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["HL", "+"] | ["HLI"] => Some(true),
        ["HL", "-"] | ["HLD"] => Some(false),
        _ => None,
    }
}

/// `(C)` or `($FF00+C)`
fn is_c_port(op: &Operand) -> bool {
    match inner_tokens(op) {
        Some(t) => {
            let t: Vec<&str> = t.iter().map(String::as_str).collect();
            t == ["C"] || t == ["65280", "+", "C"]
        }
        None => false,
    }
}

/// `SP+e` / `SP-e` / `SP`
fn sp_offset(op: &Operand) -> Option<Operand> {
    let t = &op.tokens;
    if t.len() >= 3 && t[0].is_ident_ci("SP") && (t[1].is_punct("+") || t[1].is_punct("-")) {
        let start = if t[1].is_punct("+") { 2 } else { 1 };
        return Some(sub(op, &t[start..]));
    }
    None
}

impl Lr35902 {
    fn imm8(&self, ctx: &mut Ctx, op: &Operand) -> Result<u8> {
        let v = ctx.value(op)?;
        ctx.byte(v, op.span)
    }

    fn imm16(&self, ctx: &mut Ctx, op: &Operand) -> Result<[u8; 2]> {
        let v = ctx.value(op)?;
        Ok(ctx.word(v, op.span)?.to_le_bytes())
    }

    fn simm8(&self, ctx: &mut Ctx, op: &Operand) -> Result<u8> {
        let v = ctx.value(op)?;
        Ok(ctx.check_range(v, -128, 127, op.span)? as u8)
    }

    /// High-page address for LDH: accepts $00-$FF or $FF00-$FFFF.
    fn high_page(&self, ctx: &mut Ctx, op: &Operand) -> Result<u8> {
        let v = ctx.value(op)?;
        if v.v >= 0xFF00 && v.v <= 0xFFFF {
            return Ok((v.v & 0xff) as u8);
        }
        Ok(ctx.check_range(v, 0, 0xff, op.span)? as u8)
    }

    /// A jump/call target: parentheses would mean memory indirection, which does not exist.
    fn target(&self, ctx: &mut Ctx, op: &Operand) -> Result<[u8; 2]> {
        if !is_value(op, RESERVED) {
            return Err(ctx.error(op.span, "expected an address"));
        }
        self.imm16(ctx, op)
    }

    fn rel(&self, ctx: &mut Ctx, op: &Operand) -> Result<u8> {
        if !is_value(op, RESERVED) {
            return Err(ctx.error(op.span, "expected an address"));
        }
        let v = ctx.value(op)?;
        let base = ctx.pc() + 2;
        ctx.rel8(v, base, op.span)
    }

    fn ld(&self, ctx: &mut Ctx, a: &Operand, b: &Operand, m: &str, span: Span) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        // LD r,r' / LD r,n
        if let Some(d) = reg8(a) {
            if let Some(s) = reg8(b) {
                if d == 6 && s == 6 {
                    return Err(ctx.error(span, "LD (HL),(HL) does not exist (that opcode is HALT)"));
                }
                return Ok(vec![0x40 | d << 3 | s]);
            }
            if d == 7 {
                if inner_is(b, &["BC"]) {
                    return Ok(vec![0x0A]);
                }
                if inner_is(b, &["DE"]) {
                    return Ok(vec![0x1A]);
                }
                if let Some(inc) = hl_incdec(b) {
                    return Ok(vec![if inc { 0x2A } else { 0x3A }]);
                }
                if is_c_port(b) {
                    return Ok(vec![0xF2]);
                }
                if let Some(inner) = indirect(b) {
                    out.push(0xFA);
                    let e = sub(b, inner);
                    out.extend(self.imm16(ctx, &e)?);
                    return Ok(out);
                }
            }
            if is_value(b, RESERVED) {
                return Ok(vec![0x06 | d << 3, self.imm8(ctx, b)?]);
            }
            return Err(bad_operands(ctx, m, span));
        }
        // stores of A
        if b.is("A") {
            if inner_is(a, &["BC"]) {
                return Ok(vec![0x02]);
            }
            if inner_is(a, &["DE"]) {
                return Ok(vec![0x12]);
            }
            if let Some(inc) = hl_incdec(a) {
                return Ok(vec![if inc { 0x22 } else { 0x32 }]);
            }
            if is_c_port(a) {
                return Ok(vec![0xE2]);
            }
            if let Some(inner) = indirect(a) {
                let e = sub(a, inner);
                let mut out = vec![0xEA];
                out.extend(self.imm16(ctx, &e)?);
                return Ok(out);
            }
        }
        // LD (nn),SP
        if b.is("SP") {
            if let Some(inner) = indirect(a) {
                let e = sub(a, inner);
                let mut out = vec![0x08];
                out.extend(self.imm16(ctx, &e)?);
                return Ok(out);
            }
        }
        if a.is("SP") && b.is("HL") {
            return Ok(vec![0xF9]);
        }
        if a.is("HL") {
            if let Some(e) = sp_offset(b) {
                let neg = b.tokens[1].is_punct("-");
                let mut e = e;
                if neg {
                    // keep the sign: re-parse "-expr"
                    e = sub(b, &b.tokens[1..]);
                }
                return Ok(vec![0xF8, self.simm8(ctx, &e)?]);
            }
        }
        if let Some(rr) = reg16(a, false) {
            if is_value(b, RESERVED) {
                let mut out = vec![0x01 | rr << 4];
                out.extend(self.imm16(ctx, b)?);
                return Ok(out);
            }
        }
        Err(bad_operands(ctx, m, span))
    }
}

impl Cpu for Lr35902 {
    fn name(&self) -> &'static str {
        "lr35902"
    }

    fn description(&self) -> &'static str {
        "Sharp LR35902 / SM83 (Game Boy)"
    }

    fn dialect(&self) -> Dialect {
        Dialect { dollar_hex: true, percent_bin: true, at_octal: true, suffixes: true, ..Dialect::default() }
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = SIMPLE.iter().map(|s| s.0).collect();
        v.extend_from_slice(ALU);
        v.extend_from_slice(CB_ROT);
        v.extend_from_slice(&[
            "LD", "LDI", "LDD", "LDH", "LDHL", "INC", "DEC", "PUSH", "POP", "JP", "JR", "CALL", "RET", "RST", "BIT", "RES",
            "SET", "STOP",
        ]);
        v
    }

    fn encode(&self, m: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        let bytes: Vec<u8> = match (m, ops) {
            (_, []) if SIMPLE.iter().any(|s| s.0 == m) => SIMPLE.iter().find(|s| s.0 == m).unwrap().1.to_vec(),
            ("STOP", []) => vec![0x10, 0x00],
            ("STOP", [n]) => vec![0x10, self.imm8(ctx, n)?],
            ("LD", [a, b]) => self.ld(ctx, a, b, m, span)?,
            ("LDI", [a, b]) | ("LDD", [a, b]) => {
                let inc = m == "LDI";
                if a.is("A") && inner_is(b, &["HL"]) {
                    vec![if inc { 0x2A } else { 0x3A }]
                } else if b.is("A") && inner_is(a, &["HL"]) {
                    vec![if inc { 0x22 } else { 0x32 }]
                } else {
                    return Err(bad_operands(ctx, m, span));
                }
            }
            ("LDH", [a, b]) => {
                if b.is("A") {
                    if is_c_port(a) {
                        vec![0xE2]
                    } else if let Some(inner) = indirect(a) {
                        let e = sub(a, inner);
                        vec![0xE0, self.high_page(ctx, &e)?]
                    } else {
                        return Err(bad_operands(ctx, m, span));
                    }
                } else if a.is("A") {
                    if is_c_port(b) {
                        vec![0xF2]
                    } else if let Some(inner) = indirect(b) {
                        let e = sub(b, inner);
                        vec![0xF0, self.high_page(ctx, &e)?]
                    } else {
                        return Err(bad_operands(ctx, m, span));
                    }
                } else {
                    return Err(bad_operands(ctx, m, span));
                }
            }
            ("LDHL", [a, b]) if a.is("SP") && is_value(b, RESERVED) => vec![0xF8, self.simm8(ctx, b)?],
            ("PUSH", [r]) | ("POP", [r]) => {
                let rr = reg16(r, true).ok_or_else(|| bad_operands(ctx, m, span))?;
                vec![if m == "PUSH" { 0xC5 } else { 0xC1 } | rr << 4]
            }
            ("ADD", [a, b]) if a.is("HL") => {
                let rr = reg16(b, false).ok_or_else(|| bad_operands(ctx, m, span))?;
                vec![0x09 | rr << 4]
            }
            ("ADD", [a, b]) if a.is("SP") && is_value(b, RESERVED) => vec![0xE8, self.simm8(ctx, b)?],
            (_, [a, b]) if ALU.contains(&m) && a.is("A") => self.alu(ctx, m, b, span)?,
            (_, [b]) if ALU.contains(&m) => self.alu(ctx, m, b, span)?,
            ("INC", [r]) | ("DEC", [r]) => {
                let dec = m == "DEC";
                if let Some(r) = reg8(r) {
                    vec![if dec { 0x05 } else { 0x04 } | r << 3]
                } else if let Some(rr) = reg16(r, false) {
                    vec![if dec { 0x0B } else { 0x03 } | rr << 4]
                } else {
                    return Err(bad_operands(ctx, m, span));
                }
            }
            ("JP", [t]) if t.is("HL") || inner_is(t, &["HL"]) => vec![0xE9],
            ("JP", [t]) => {
                let mut v = vec![0xC3];
                v.extend(self.target(ctx, t)?);
                v
            }
            ("JP", [c, t]) => {
                let c = cond(c, 4).ok_or_else(|| bad_operands(ctx, m, span))?;
                let mut v = vec![0xC2 | c << 3];
                v.extend(self.target(ctx, t)?);
                v
            }
            ("CALL", [t]) => {
                let mut v = vec![0xCD];
                v.extend(self.target(ctx, t)?);
                v
            }
            ("CALL", [c, t]) => {
                let c = cond(c, 4).ok_or_else(|| bad_operands(ctx, m, span))?;
                let mut v = vec![0xC4 | c << 3];
                v.extend(self.target(ctx, t)?);
                v
            }
            ("JR", [t]) => vec![0x18, self.rel(ctx, t)?],
            ("JR", [c, t]) => {
                let c = cond(c, 4).ok_or_else(|| bad_operands(ctx, m, span))?;
                vec![0x20 | c << 3, self.rel(ctx, t)?]
            }
            ("RET", []) => vec![0xC9],
            ("RET", [c]) => {
                let c = cond(c, 4).ok_or_else(|| bad_operands(ctx, m, span))?;
                vec![0xC0 | c << 3]
            }
            ("RST", [n]) => {
                let v = ctx.value(n)?;
                if ctx.final_pass && !(v.v >= 0 && v.v <= 0x38 && v.v % 8 == 0) {
                    return Err(ctx.error(n.span, "RST vector must be one of $00, $08, ... $38"));
                }
                vec![0xC7 | (v.v as u8 & 0x38)]
            }
            (_, [r]) if CB_ROT.contains(&m) => {
                let r = reg8(r).ok_or_else(|| bad_operands(ctx, m, span))?;
                let op = CB_ROT.iter().position(|x| *x == m).unwrap() as u8;
                vec![0xCB, op << 3 | r]
            }
            ("BIT", [b, r]) | ("RES", [b, r]) | ("SET", [b, r]) => {
                let r = reg8(r).ok_or_else(|| bad_operands(ctx, m, span))?;
                let bv = ctx.value(b)?;
                let bit = ctx.check_range(bv, 0, 7, b.span)? as u8;
                let base = match m {
                    "BIT" => 0x40,
                    "RES" => 0x80,
                    _ => 0xC0,
                };
                vec![0xCB, base | bit << 3 | r]
            }
            _ => {
                if self.mnemonics().contains(&m) {
                    return Err(bad_operands(ctx, m, span));
                }
                return Err(ctx.error(span, format!("unknown instruction '{}'", m)));
            }
        };
        ctx.emit(&bytes);
        Ok(())
    }
}

impl Lr35902 {
    fn alu(&self, ctx: &mut Ctx, m: &str, b: &Operand, span: Span) -> Result<Vec<u8>> {
        let op = ALU.iter().position(|x| *x == m).unwrap() as u8;
        if let Some(r) = reg8(b) {
            return Ok(vec![0x80 | op << 3 | r]);
        }
        if is_value(b, RESERVED) {
            return Ok(vec![0xC6 | op << 3, self.imm8(ctx, b)?]);
        }
        Err(bad_operands(ctx, m, span))
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn asm(s: &str) -> Vec<u8> {
        match assemble_str(s, "lr35902", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}", f.render()),
        }
    }

    fn fails(s: &str) {
        assert!(assemble_str(s, "lr35902", &NoFs).is_err(), "should fail: {}", s);
    }

    #[test]
    fn loads() {
        assert_eq!(asm("LD A,B"), [0x78]);
        assert_eq!(asm("LD (HL),$12"), [0x36, 0x12]);
        assert_eq!(asm("LD [HL],A"), [0x77]);
        assert_eq!(asm("LD A,(HL+)"), [0x2A]);
        assert_eq!(asm("LD (HLD),A"), [0x32]);
        assert_eq!(asm("LDI A,(HL)"), [0x2A]);
        assert_eq!(asm("LD A,($FF00+C)"), [0xF2]);
        assert_eq!(asm("LD ($FF00+C),A"), [0xE2]);
        assert_eq!(asm("LDH ($FF44),A"), [0xE0, 0x44]);
        assert_eq!(asm("LDH A,($44)"), [0xF0, 0x44]);
        assert_eq!(asm("LD HL,SP+5"), [0xF8, 0x05]);
        assert_eq!(asm("LD HL,SP-2"), [0xF8, 0xFE]);
        assert_eq!(asm("LD ($C000),SP"), [0x08, 0x00, 0xC0]);
        assert_eq!(asm("LD (0),A"), [0xEA, 0x00, 0x00]);
    }

    #[test]
    fn rejects_garbage() {
        fails("LD (F),A");
        fails("RLC (H)");
        fails("LD A,SP+5");
        fails("LD (HL),(HL)");
        fails("BRA");
    }

    #[test]
    fn misc() {
        assert_eq!(asm("CP A,5"), [0xFE, 5]);
        assert_eq!(asm("CP 5"), [0xFE, 5]);
        assert_eq!(asm("AND A,B"), [0xA0]);
        assert_eq!(asm("JP HL"), [0xE9]);
        assert_eq!(asm("RST $38"), [0xFF]);
        assert_eq!(asm("ADD SP,-4"), [0xE8, 0xFC]);
        assert_eq!(asm("STOP"), [0x10, 0x00]);
        assert_eq!(asm("SWAP A"), [0xCB, 0x37]);
        assert_eq!(asm("BIT 7,(HL)"), [0xCB, 0x7E]);
        assert_eq!(asm("loop: JR NZ,loop"), [0x20, 0xFE]);
    }
}
