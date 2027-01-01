//! MOS 6502 (NES, Commodore 64, Atari 2600/8-bit, Apple II, BBC Micro).
//!
//! Besides the 151 documented opcodes, the NMOS chip's stable and unstable undocumented ones are
//! assembled under the names of "NMOS 6510 Unintended Opcodes": SLO, RLA, SRE, RRA, SAX, LAX, DCP,
//! ISC, ANC, ALR, ARR, SBX, LAS, SHA, SHX, SHY, TAS, ANE, LXA, JAM, and NOP with an operand.

use crate::asm::{Ctx, Value};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::Dialect;
use crate::parse::{split_commas, Operand};

pub struct Mos6502;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Imm,
    Zp,
    ZpX,
    ZpY,
    Abs,
    AbsX,
    AbsY,
    Ind,
    IndX,
    IndY,
    Acc,
    Imp,
    Rel,
}

/// Opcode per mode, in the order of [`MODES`]; `-1` means the mode does not exist.
type Row = (&'static str, [i16; 13]);

const MODES: [Mode; 13] = [
    Mode::Imm,
    Mode::Zp,
    Mode::ZpX,
    Mode::ZpY,
    Mode::Abs,
    Mode::AbsX,
    Mode::AbsY,
    Mode::Ind,
    Mode::IndX,
    Mode::IndY,
    Mode::Acc,
    Mode::Imp,
    Mode::Rel,
];

const N: i16 = -1;

#[rustfmt::skip]
const TABLE: &[Row] = &[
    //        IMM   ZP   ZPX  ZPY  ABS  ABSX ABSY IND  INDX INDY ACC  IMP  REL
    ("ADC", [0x69,0x65,0x75,N,   0x6D,0x7D,0x79,N,   0x61,0x71,N,   N,   N   ]),
    ("AND", [0x29,0x25,0x35,N,   0x2D,0x3D,0x39,N,   0x21,0x31,N,   N,   N   ]),
    ("ASL", [N,   0x06,0x16,N,   0x0E,0x1E,N,   N,   N,   N,   0x0A,N,   N   ]),
    ("BCC", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x90]),
    ("BCS", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xB0]),
    ("BEQ", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xF0]),
    ("BIT", [N,   0x24,N,   N,   0x2C,N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("BMI", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x30]),
    ("BNE", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xD0]),
    ("BPL", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x10]),
    ("BRK", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x00,N   ]),
    ("BVC", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x50]),
    ("BVS", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x70]),
    ("CLC", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x18,N   ]),
    ("CLD", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xD8,N   ]),
    ("CLI", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x58,N   ]),
    ("CLV", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xB8,N   ]),
    ("CMP", [0xC9,0xC5,0xD5,N,   0xCD,0xDD,0xD9,N,   0xC1,0xD1,N,   N,   N   ]),
    ("CPX", [0xE0,0xE4,N,   N,   0xEC,N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("CPY", [0xC0,0xC4,N,   N,   0xCC,N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("DEC", [N,   0xC6,0xD6,N,   0xCE,0xDE,N,   N,   N,   N,   N,   N,   N   ]),
    ("DEX", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xCA,N   ]),
    ("DEY", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x88,N   ]),
    ("EOR", [0x49,0x45,0x55,N,   0x4D,0x5D,0x59,N,   0x41,0x51,N,   N,   N   ]),
    ("INC", [N,   0xE6,0xF6,N,   0xEE,0xFE,N,   N,   N,   N,   N,   N,   N   ]),
    ("INX", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xE8,N   ]),
    ("INY", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xC8,N   ]),
    ("JMP", [N,   N,   N,   N,   0x4C,N,   N,   0x6C,N,   N,   N,   N,   N   ]),
    ("JSR", [N,   N,   N,   N,   0x20,N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("LDA", [0xA9,0xA5,0xB5,N,   0xAD,0xBD,0xB9,N,   0xA1,0xB1,N,   N,   N   ]),
    ("LDX", [0xA2,0xA6,N,   0xB6,0xAE,N,   0xBE,N,   N,   N,   N,   N,   N   ]),
    ("LDY", [0xA0,0xA4,0xB4,N,   0xAC,0xBC,N,   N,   N,   N,   N,   N,   N   ]),
    ("LSR", [N,   0x46,0x56,N,   0x4E,0x5E,N,   N,   N,   N,   0x4A,N,   N   ]),
    ("NOP", [0x80,0x04,0x14,N,   0x0C,0x1C,N,   N,   N,   N,   N,   0xEA,N   ]),
    ("ORA", [0x09,0x05,0x15,N,   0x0D,0x1D,0x19,N,   0x01,0x11,N,   N,   N   ]),
    ("PHA", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x48,N   ]),
    ("PHP", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x08,N   ]),
    ("PLA", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x68,N   ]),
    ("PLP", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x28,N   ]),
    ("ROL", [N,   0x26,0x36,N,   0x2E,0x3E,N,   N,   N,   N,   0x2A,N,   N   ]),
    ("ROR", [N,   0x66,0x76,N,   0x6E,0x7E,N,   N,   N,   N,   0x6A,N,   N   ]),
    ("RTI", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x40,N   ]),
    ("RTS", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x60,N   ]),
    ("SBC", [0xE9,0xE5,0xF5,N,   0xED,0xFD,0xF9,N,   0xE1,0xF1,N,   N,   N   ]),
    ("SEC", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x38,N   ]),
    ("SED", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xF8,N   ]),
    ("SEI", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x78,N   ]),
    ("STA", [N,   0x85,0x95,N,   0x8D,0x9D,0x99,N,   0x81,0x91,N,   N,   N   ]),
    ("STX", [N,   0x86,N,   0x96,0x8E,N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("STY", [N,   0x84,0x94,N,   0x8C,N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("TAX", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xAA,N   ]),
    ("TAY", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xA8,N   ]),
    ("TSX", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0xBA,N   ]),
    ("TXA", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x8A,N   ]),
    ("TXS", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x9A,N   ]),
    ("TYA", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x98,N   ]),
    // The NMOS undocumented opcodes, named and laid out as in "NMOS 6510 Unintended Opcodes"
    // ("No More Secrets"). NOP's operand forms are in its row above; the duplicate encodings
    // ($EB = SBC #imm, $2B = ANC #imm, $1A/$3A/... = NOP, the other JAMs) are not assembled.
    //        IMM   ZP   ZPX  ZPY  ABS  ABSX ABSY IND  INDX INDY ACC  IMP  REL
    ("SLO", [N,   0x07,0x17,N,   0x0F,0x1F,0x1B,N,   0x03,0x13,N,   N,   N   ]),
    ("RLA", [N,   0x27,0x37,N,   0x2F,0x3F,0x3B,N,   0x23,0x33,N,   N,   N   ]),
    ("SRE", [N,   0x47,0x57,N,   0x4F,0x5F,0x5B,N,   0x43,0x53,N,   N,   N   ]),
    ("RRA", [N,   0x67,0x77,N,   0x6F,0x7F,0x7B,N,   0x63,0x73,N,   N,   N   ]),
    ("SAX", [N,   0x87,N,   0x97,0x8F,N,   N,   N,   0x83,N,   N,   N,   N   ]),
    ("LAX", [N,   0xA7,N,   0xB7,0xAF,N,   0xBF,N,   0xA3,0xB3,N,   N,   N   ]),
    ("DCP", [N,   0xC7,0xD7,N,   0xCF,0xDF,0xDB,N,   0xC3,0xD3,N,   N,   N   ]),
    ("ISC", [N,   0xE7,0xF7,N,   0xEF,0xFF,0xFB,N,   0xE3,0xF3,N,   N,   N   ]),
    ("ANC", [0x0B,N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("ALR", [0x4B,N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("ARR", [0x6B,N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("SBX", [0xCB,N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("ANE", [0x8B,N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("LXA", [0xAB,N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N   ]),
    ("LAS", [N,   N,   N,   N,   N,   N,   0xBB,N,   N,   N,   N,   N,   N   ]),
    ("TAS", [N,   N,   N,   N,   N,   N,   0x9B,N,   N,   N,   N,   N,   N   ]),
    ("SHA", [N,   N,   N,   N,   N,   N,   0x9F,N,   N,   0x93,N,   N,   N   ]),
    ("SHX", [N,   N,   N,   N,   N,   N,   0x9E,N,   N,   N,   N,   N,   N   ]),
    ("SHY", [N,   N,   N,   N,   N,   0x9C,N,   N,   N,   N,   N,   N,   N   ]),
    ("JAM", [N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   N,   0x02,N   ]),
];

fn opcode(row: &Row, mode: Mode) -> Option<u8> {
    let i = MODES.iter().position(|m| *m == mode).unwrap();
    (row.1[i] >= 0).then_some(row.1[i] as u8)
}

/// Syntactic operand shapes before zero page / absolute selection.
enum Shape {
    None,
    Acc,
    Imm(Operand),
    Addr(Operand),
    AddrX(Operand),
    AddrY(Operand),
    Ind(Operand),
    IndX(Operand),
    IndY(Operand),
}

/// Strips an `a:` / `z:` size override (ca65 style) or `.w`/`.b` suffix on the mnemonic.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Force {
    None,
    Abs,
    Zp,
}

fn sub(op: &Operand, tokens: &[crate::lexer::Token]) -> Operand {
    let span = match (tokens.first(), tokens.last()) {
        (Some(a), Some(b)) => a.span.to(b.span),
        _ => op.span,
    };
    Operand { tokens: tokens.to_vec(), span }
}

fn classify(ops: &[Operand], ctx: &Ctx, m: &str, span: Span) -> Result<Shape> {
    Ok(match ops {
        [] => Shape::None,
        [a] if a.is("A") => Shape::Acc,
        [a] if a.starts_with("#") => Shape::Imm(sub(a, &a.tokens[1..])),
        [a] => match a.wrapped("(", ")") {
            Some(inner) => {
                let parts = split_commas(inner);
                match parts.as_slice() {
                    [e] => Shape::Ind(sub(a, e)),
                    [e, x] if x.len() == 1 && x[0].is_ident_ci("X") => Shape::IndX(sub(a, e)),
                    _ => return Err(bad_operands(ctx, m, span)),
                }
            }
            None => Shape::Addr(a.clone()),
        },
        [a, r] if r.is("Y") => match a.wrapped("(", ")") {
            Some(inner) if split_commas(inner).len() == 1 => Shape::IndY(sub(a, inner)),
            _ => Shape::AddrY(a.clone()),
        },
        [a, r] if r.is("X") => Shape::AddrX(a.clone()),
        _ => return Err(bad_operands(ctx, m, span)),
    })
}

impl Mos6502 {
    #[allow(clippy::too_many_arguments)]
    fn emit_addr(&self, ctx: &mut Ctx, row: &Row, zp: Mode, abs: Mode, op: &Operand, force: Force, m: &str, span: Span) -> Result<()> {
        let v = ctx.value(op)?;
        let zp_op = opcode(row, zp);
        let abs_op = opcode(row, abs);
        let fits_zp = v.known && (0..=0xff).contains(&v.v);
        let use_zp = match (zp_op, abs_op) {
            // STX abs,Y and STY abs,X don't exist: say so, rather than that the value is too big
            (Some(_), None) if v.known && !fits_zp => {
                return Err(ctx.error(op.span, format!("{} has no absolute form for this addressing mode, only zero page: ${:X} is not in $00-$FF", m, v.v)));
            }
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(_), Some(_)) => match force {
                Force::Zp => true,
                Force::Abs => false,
                Force::None => fits_zp,
            },
            (None, None) => return Err(bad_operands(ctx, m, span)),
        };
        if use_zp {
            if force == Force::Abs && abs_op.is_none() {
                return Err(ctx.error(span, format!("{} has no absolute form for this addressing mode", m)));
            }
            ctx.emit_u8(zp_op.unwrap());
            let b = ctx.check_range(v, 0, 0xff, op.span)?;
            ctx.emit_u8(b as u8);
        } else {
            ctx.emit_u8(abs_op.unwrap());
            let w = ctx.check_range(v, 0, 0xffff, op.span)?;
            ctx.emit(&(w as u16).to_le_bytes());
        }
        Ok(())
    }
}

impl Cpu for Mos6502 {
    fn name(&self) -> &'static str {
        "6502"
    }

    fn description(&self) -> &'static str {
        "MOS 6502 (NES, C64, Atari, Apple II)"
    }

    fn dialect(&self) -> Dialect {
        Dialect { dollar_hex: true, percent_bin: true, at_octal: true, ..Dialect::default() }
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        TABLE.iter().map(|r| r.0).collect()
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        // size overrides: `LDA.w $12` / `LDA.b label`
        let (m, mut force) = match mnemonic.split_once('.') {
            Some((m, "W")) | Some((m, "A")) => (m, Force::Abs),
            Some((m, "B")) | Some((m, "Z")) => (m, Force::Zp),
            _ => (mnemonic, Force::None),
        };
        let Some(row) = TABLE.iter().find(|r| r.0 == m) else {
            return Err(ctx.error(span, format!("unknown instruction '{}'", mnemonic)));
        };
        // ca65-style `a:addr` / `z:addr` prefixes
        let mut ops = ops.to_vec();
        if let Some(first) = ops.first_mut() {
            if first.tokens.len() > 2 && first.tokens[1].is_punct(":") {
                if first.tokens[0].is_ident_ci("a") {
                    force = Force::Abs;
                    first.tokens.drain(..2);
                } else if first.tokens[0].is_ident_ci("z") {
                    force = Force::Zp;
                    first.tokens.drain(..2);
                }
            }
        }
        let shape = classify(&ops, ctx, m, span)?;
        if let Some(rel) = opcode(row, Mode::Rel) {
            let Shape::Addr(target) = shape else { return Err(bad_operands(ctx, m, span)) };
            let t = ctx.value(&target)?;
            let base = ctx.pc() + 2;
            let d = ctx.rel8(t, base, target.span)?;
            ctx.emit(&[rel, d]);
            return Ok(());
        }
        match shape {
            Shape::None => {
                if let Some(o) = opcode(row, Mode::Imp).or_else(|| opcode(row, Mode::Acc)) {
                    ctx.emit_u8(o);
                    Ok(())
                } else {
                    Err(ctx.error(span, format!("{} needs an operand", m)))
                }
            }
            Shape::Acc => match opcode(row, Mode::Acc) {
                Some(o) => {
                    ctx.emit_u8(o);
                    Ok(())
                }
                // `LDA A` etc: treat A as a symbol
                None => self.emit_addr(ctx, row, Mode::Zp, Mode::Abs, &ops[0], force, m, span),
            },
            Shape::Imm(e) => {
                let o = opcode(row, Mode::Imm).ok_or_else(|| ctx.error(span, format!("{} has no immediate mode", m)))?;
                let v = ctx.value(&e)?;
                let b = ctx.byte(v, e.span)?;
                ctx.emit(&[o, b]);
                Ok(())
            }
            Shape::Addr(e) => self.emit_addr(ctx, row, Mode::Zp, Mode::Abs, &e, force, m, span),
            Shape::AddrX(e) => self.emit_addr(ctx, row, Mode::ZpX, Mode::AbsX, &e, force, m, span),
            Shape::AddrY(e) => self.emit_addr(ctx, row, Mode::ZpY, Mode::AbsY, &e, force, m, span),
            Shape::Ind(e) => {
                let o = opcode(row, Mode::Ind).ok_or_else(|| bad_operands(ctx, m, span))?;
                let v: Value = ctx.value(&e)?;
                let w = ctx.word(v, e.span)?;
                if ctx.final_pass && (w & 0xff) == 0xff {
                    ctx.warn(e.span, "JMP ($xxFF) reads the high byte from $xx00 on the NMOS 6502");
                }
                ctx.emit_u8(o);
                ctx.emit(&w.to_le_bytes());
                Ok(())
            }
            Shape::IndX(e) => self.emit_zp_indirect(ctx, row, Mode::IndX, &e, m, span),
            Shape::IndY(e) => self.emit_zp_indirect(ctx, row, Mode::IndY, &e, m, span),
        }
    }
}

impl Mos6502 {
    fn emit_zp_indirect(&self, ctx: &mut Ctx, row: &Row, mode: Mode, e: &Operand, m: &str, span: Span) -> Result<()> {
        {
            {
                let o = opcode(row, mode).ok_or_else(|| bad_operands(ctx, m, span))?;
                let v = ctx.value(e)?;
                let b = ctx.check_range(v, 0, 0xff, e.span)?;
                ctx.emit(&[o, b as u8]);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn asm(s: &str) -> Vec<u8> {
        match assemble_str(s, "6502", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}", f.render()),
        }
    }

    #[test]
    fn missing_absolute_form_is_named() {
        let e = assemble_str("STY $1234,X", "6502", &NoFs).unwrap_err().render();
        assert!(e.contains("STY has no absolute form"), "{}", e);
        assert_eq!(asm("STY $12,X"), [0x94, 0x12]);
    }

    #[test]
    fn local_labels_named_like_directives() {
        assert_eq!(asm("x: JMP .set\n.set: RTS"), [0x4C, 0x03, 0x00, 0x60]);
        assert_eq!(asm("v .set 3\n.byte v"), [3]);
    }

    #[test]
    fn gnu_style_macro_parameters() {
        assert_eq!(asm(".macro store reg, val\n LDA #\\val\n STA \\reg\n.endm\n store $10, 5"), [0xA9, 5, 0x85, 0x10]);
    }

    #[test]
    fn basics() {
        assert_eq!(asm("LDA #17\nSTA $1111"), [0xA9, 0x11, 0x8D, 0x11, 0x11]);
        assert_eq!(asm("LDA ($10),Y"), [0xB1, 0x10]);
        assert_eq!(asm("LDA ($10,X)"), [0xA1, 0x10]);
        assert_eq!(asm("JMP ($1234)"), [0x6C, 0x34, 0x12]);
        assert_eq!(asm("LDA $12,Y"), [0xB9, 0x12, 0x00]);
        assert_eq!(asm("ASL"), [0x0A]);
        assert_eq!(asm("ASL A"), [0x0A]);
        assert_eq!(asm("LDA (2+3)*4"), [0xA5, 20]);
    }

    #[test]
    fn forward_zero_page_shrinks() {
        assert_eq!(asm("LDA fwd\nfwd = $10"), [0xA5, 0x10]);
        assert_eq!(asm("LDA (zp),Y\nzp = $10"), [0xB1, 0x10]);
        assert_eq!(asm("LDA.w $10"), [0xAD, 0x10, 0x00]);
        assert_eq!(asm("LDA a:$10"), [0xAD, 0x10, 0x00]);
    }

    #[test]
    fn branches() {
        assert_eq!(asm(".org $1000\nloop: BNE loop"), [0xD0, 0xFE]);
        assert_eq!(asm(".org $1000\nBNE $1000"), [0xD0, 0xFE]);
        assert!(assemble_str("BNE $12,X", "6502", &NoFs).is_err());
        assert!(assemble_str(".org 0\nBNE 200", "6502", &NoFs).is_err());
    }

    #[test]
    fn repeat_relocations_fixed() {
        assert_eq!(asm(".org $1000\n.repeat 2\nJMP end\n.endrepeat\nend: NOP"), [0x4C, 0x06, 0x10, 0x4C, 0x06, 0x10, 0xEA]);
    }

    /// Every undocumented opcode in every mode it has, against the opcode matrix of
    /// "NMOS 6510 Unintended Opcodes".
    #[test]
    fn undocumented_opcodes() {
        #[rustfmt::skip]
        let rmw: &[(&str, [u8; 7])] = &[
            //        zp    zp,X  abs   abs,X abs,Y (zp,X) (zp),Y
            ("SLO", [0x07, 0x17, 0x0F, 0x1F, 0x1B, 0x03, 0x13]),
            ("RLA", [0x27, 0x37, 0x2F, 0x3F, 0x3B, 0x23, 0x33]),
            ("SRE", [0x47, 0x57, 0x4F, 0x5F, 0x5B, 0x43, 0x53]),
            ("RRA", [0x67, 0x77, 0x6F, 0x7F, 0x7B, 0x63, 0x73]),
            ("DCP", [0xC7, 0xD7, 0xCF, 0xDF, 0xDB, 0xC3, 0xD3]),
            ("ISC", [0xE7, 0xF7, 0xEF, 0xFF, 0xFB, 0xE3, 0xF3]),
        ];
        for (m, o) in rmw {
            assert_eq!(asm(&format!("{} $12", m)), [o[0], 0x12], "{} zp", m);
            assert_eq!(asm(&format!("{} $12,X", m)), [o[1], 0x12], "{} zp,X", m);
            assert_eq!(asm(&format!("{} $1234", m)), [o[2], 0x34, 0x12], "{} abs", m);
            assert_eq!(asm(&format!("{} $1234,X", m)), [o[3], 0x34, 0x12], "{} abs,X", m);
            assert_eq!(asm(&format!("{} $1234,Y", m)), [o[4], 0x34, 0x12], "{} abs,Y", m);
            // abs,Y has no zero page form: a small address still takes two bytes
            assert_eq!(asm(&format!("{} $12,Y", m)), [o[4], 0x12, 0x00], "{} abs,Y from zp", m);
            assert_eq!(asm(&format!("{} ($12,X)", m)), [o[5], 0x12], "{} (zp,X)", m);
            assert_eq!(asm(&format!("{} ($12),Y", m)), [o[6], 0x12], "{} (zp),Y", m);
        }

        assert_eq!(asm("SAX $12"), [0x87, 0x12]);
        assert_eq!(asm("SAX $12,Y"), [0x97, 0x12]);
        assert_eq!(asm("SAX $1234"), [0x8F, 0x34, 0x12]);
        assert_eq!(asm("SAX ($12,X)"), [0x83, 0x12]);
        assert!(assemble_str("SAX $1234,Y", "6502", &NoFs).is_err());
        assert!(assemble_str("SAX #1", "6502", &NoFs).is_err());

        assert_eq!(asm("LAX $12"), [0xA7, 0x12]);
        assert_eq!(asm("LAX $12,Y"), [0xB7, 0x12]);
        assert_eq!(asm("LAX $1234"), [0xAF, 0x34, 0x12]);
        assert_eq!(asm("LAX $1234,Y"), [0xBF, 0x34, 0x12]);
        assert_eq!(asm("LAX ($12,X)"), [0xA3, 0x12]);
        assert_eq!(asm("LAX ($12),Y"), [0xB3, 0x12]);
        assert!(assemble_str("LAX $12,X", "6502", &NoFs).is_err());
        assert!(assemble_str("LAX #1", "6502", &NoFs).is_err()); // that is LXA

        assert_eq!(asm("ANC #$12"), [0x0B, 0x12]);
        assert_eq!(asm("ALR #$12"), [0x4B, 0x12]);
        assert_eq!(asm("ARR #$12"), [0x6B, 0x12]);
        assert_eq!(asm("SBX #$12"), [0xCB, 0x12]);
        assert_eq!(asm("ANE #$12"), [0x8B, 0x12]);
        assert_eq!(asm("LXA #$12"), [0xAB, 0x12]);
        assert!(assemble_str("ANC $12", "6502", &NoFs).is_err());

        assert_eq!(asm("LAS $1234,Y"), [0xBB, 0x34, 0x12]);
        assert_eq!(asm("TAS $1234,Y"), [0x9B, 0x34, 0x12]);
        assert_eq!(asm("SHA $1234,Y"), [0x9F, 0x34, 0x12]);
        assert_eq!(asm("SHA ($12),Y"), [0x93, 0x12]);
        assert_eq!(asm("SHX $1234,Y"), [0x9E, 0x34, 0x12]);
        assert_eq!(asm("SHX $12,Y"), [0x9E, 0x12, 0x00]);
        assert_eq!(asm("SHY $1234,X"), [0x9C, 0x34, 0x12]);
        assert_eq!(asm("SHY $12,X"), [0x9C, 0x12, 0x00]);
        assert!(assemble_str("SHX $1234,X", "6502", &NoFs).is_err());
        assert!(assemble_str("SHY $1234,Y", "6502", &NoFs).is_err());

        assert_eq!(asm("JAM"), [0x02]);

        assert_eq!(asm("NOP"), [0xEA]);
        assert_eq!(asm("NOP #$12"), [0x80, 0x12]);
        assert_eq!(asm("NOP $12"), [0x04, 0x12]);
        assert_eq!(asm("NOP $12,X"), [0x14, 0x12]);
        assert_eq!(asm("NOP $1234"), [0x0C, 0x34, 0x12]);
        assert_eq!(asm("NOP $1234,X"), [0x1C, 0x34, 0x12]);
        assert_eq!(asm("NOP a:$12"), [0x0C, 0x12, 0x00]);
    }

    #[test]
    fn org_region_with_include_like_layout() {
        assert_eq!(asm(".org $0 $7\nNOP\nNOP"), [0xEA, 0xEA, 0, 0, 0, 0, 0, 0]);
        assert!(assemble_str(".org $0 $1\nNOP\nNOP\nNOP", "6502", &NoFs).is_err());
    }

    #[test]
    fn org_regions_and_logical_blocks() {
        // a region around a block waits for it: its addresses are the real ones
        let src = ".org $8000,$8007\nNOP\n.logical $200\na: JMP a\n.endlogical\nb: JMP b";
        assert_eq!(asm(src), [0xEA, 0x4C, 0, 2, 0x4C, 4, 0x80, 0]);
        // one in the block is filled at its end, and the region around goes on
        let src = ".org $8000,$800B\nNOP\n.logical $200\nNOP\n.org $210,$213\na: JMP a\n.endlogical\nb: JMP b";
        assert_eq!(asm(src), [0xEA, 0xEA, 0x4C, 0x10, 2, 0, 0x4C, 6, 0x80, 0, 0, 0]);
        // an .org in a block changes only the address its code is assembled for
        let src = ".org $8000\n.logical $200\nNOP\n.org $210\na: JMP a\n.endlogical\nb: JMP b";
        assert_eq!(asm(src), [0xEA, 0x4C, 0x10, 2, 0x4C, 4, 0x80]);
        // blocks in blocks
        let src = ".org $8000,$800B\n.logical $200\n.org $300,$305\nNOP\n.logical $400\n.org $500,$501\nNOP\n.endlogical\n\
                   c: JMP c\n.endlogical\nb: JMP b";
        assert_eq!(asm(src), [0xEA, 0xEA, 0, 0x4C, 3, 3, 0x4C, 6, 0x80, 0, 0, 0]);
        // both regions are still checked, each with its own addresses
        let error = |src: &str| assemble_str(src, "6502", &NoFs).unwrap_err().render();
        let e = error(".org $8000,$80FF\n.logical $200\n.org $210,$211\nJMP $1234\n.endlogical");
        assert!(e.contains("ends at $211, reached $212"), "{e}");
        let e = error(".org $8000,$8003\n.logical $200\n.org $210,$213\nNOP\n.endlogical\nNOP");
        assert!(e.contains("ends at $8003, reached $8004"), "{e}");
    }

    #[test]
    fn huge_fillings_are_errors() {
        // a mistyped number must not take all the memory: the assembler would stop there
        for (cpu, src) in [
            ("6502", ".fill 0x3FFFFFFFFFFFFFFF"),
            ("6502", "NOP\n.align 0x3FFFFFFFFFFFFFFF"),
            ("6502", ".goto 0x3FFFFFFFFFFFFFFF"),
            ("6502", ".org $100\n.upto 0x7FFFFFFFFFFFFFFF"),
            ("6502", ".org 0,0x7FFFFFFFFFFFFFFF"),
            ("arm", ".byte 1\n.balign 0x3FFFFFFFFFFFFFFF"),
            ("mips", ".byte 1\n.balign 0x3FFFFFFFFFFFFFFF"),
            ("ppc", ".byte 1\n.balign 0x3FFFFFFFFFFFFFFF"),
            ("sh2", ".byte 1\n.balign 0x3FFFFFFFFFFFFFFF"),
            ("68000", " nop\n cnop 0,$3FFFFFFFFFFFFFFF"),
            ("8086", "nop\nalign 0x4000000000000000"),
        ] {
            let e = assemble_str(src, cpu, &NoFs).unwrap_err().render();
            assert!(e.contains("is the number right?"), "{cpu} {src}: {e}");
        }
        assert_eq!(asm(".fill 2,1\n.align 4\n.goto 6,2"), [1, 1, 0, 0, 2, 2]);
    }
}
