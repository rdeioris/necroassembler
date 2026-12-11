//! The 6502's disassembler, in necroassembler's own syntax so its text assembles back to the same
//! bytes: upper case, `$` hex, `LDA #$12`, `LDA $12,X`, `LDA ($12),Y`, `ASL A`, a branch's target as
//! an absolute address (`BNE $C012`). The undocumented opcodes take the names of "NMOS 6510
//! Unintended Opcodes" (SLO, LAX, SHA, JAM, NOP with an operand...), as the assembler does.
//!
//! An absolute operand below $0100 is written `a:$0012`: the assembler would otherwise pick the
//! zero-page form, a different opcode. Duplicate encodings ($EB is SBC #, $2B is ANC #, the NOPs and
//! JAMs other than $80/$04/$14/$0C/$1C/$EA and $02) disassemble to the canonical one's text, which
//! the assembler turns into the canonical opcode.
//!
//! The opcode's bits are %aaabbbcc, as in `ops.rs`: `cc` picks the column group, `aaa` (the row) the
//! operation and `bbb` the addressing mode.

/// How an instruction's operand is written, and its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// No operand (`NOP`, `BRK`, `JAM`).
    Imp,
    /// `ASL A`.
    Acc,
    /// `#$12`.
    Imm,
    /// `$12`.
    Zp,
    /// `$12,X`.
    ZpX,
    /// `$12,Y`.
    ZpY,
    /// `$1234`.
    Abs,
    /// `$1234,X`.
    AbsX,
    /// `$1234,Y`.
    AbsY,
    /// `($1234)`: JMP only.
    Ind,
    /// `($12,X)`.
    IndX,
    /// `($12),Y`.
    IndY,
    /// A branch's offset, written as its target.
    Rel,
}

impl Mode {
    /// The instruction's length in bytes, the opcode included.
    pub fn bytes(self) -> u8 {
        match self {
            Mode::Imp | Mode::Acc => 1,
            Mode::Abs | Mode::AbsX | Mode::AbsY | Mode::Ind => 3,
            _ => 2,
        }
    }
}

use Mode::*;

/// The modes of the ALU column (%aaabbb01) and its undocumented twin (%aaabbb11), by `bbb`.
const ALU_MODES: [Mode; 8] = [IndX, Zp, Imm, Abs, IndY, ZpX, AbsY, AbsX];

/// An opcode's mnemonic and addressing mode.
pub fn decode(op: u8) -> (&'static str, Mode) {
    let row = (op >> 5) as usize;
    let bbb = (op >> 2 & 7) as usize;
    match op & 3 {
        1 => match (row, ALU_MODES[bbb]) {
            (4, Imm) => ("NOP", Imm),
            (_, mode) => (["ORA", "AND", "EOR", "ADC", "STA", "LDA", "CMP", "SBC"][row], mode),
        },
        3 => match (row, ALU_MODES[bbb]) {
            (_, Imm) => (["ANC", "ANC", "ALR", "ARR", "ANE", "LXA", "SBX", "SBC"][row], Imm),
            (4, IndY) => ("SHA", IndY),
            (4, AbsY) => ("TAS", AbsY),
            (5, AbsY) => ("LAS", AbsY),
            // SAX and LAX take X as an operand: their X-indexed slots index with Y
            (4, AbsX) => ("SHA", AbsY),
            (5, AbsX) => ("LAX", AbsY),
            (4 | 5, ZpX) => (["SAX", "LAX"][row - 4], ZpY),
            (_, mode) => (["SLO", "RLA", "SRE", "RRA", "SAX", "LAX", "DCP", "ISC"][row], mode),
        },
        2 => match (row, bbb) {
            (5, 0) => ("LDX", Imm),
            (4 | 6 | 7, 0) => ("NOP", Imm),
            (_, 0 | 4) => ("JAM", Imp),
            (0..=3, 2) => (["ASL", "ROL", "LSR", "ROR"][row], Acc),
            (_, 2) => (["TXA", "TAX", "DEX", "NOP"][row - 4], Imp),
            (_, 6) => (["NOP", "NOP", "NOP", "NOP", "TXS", "TSX", "NOP", "NOP"][row], Imp),
            (4, 7) => ("SHX", AbsY),
            // STX and LDX can't index with X: their X-indexed slots index with Y
            (4 | 5, _) => (["STX", "LDX"][row - 4], [Zp, Zp, Zp, Abs, Zp, ZpY, Zp, AbsY][bbb]),
            (_, _) => {
                let name = ["ASL", "ROL", "LSR", "ROR", "", "", "DEC", "INC"][row];
                (name, [Zp, Zp, Zp, Abs, Zp, ZpX, Zp, AbsX][bbb])
            }
        },
        _ => match (row, bbb) {
            (0, 0) => ("BRK", Imp),
            (1, 0) => ("JSR", Abs),
            (2, 0) => ("RTI", Imp),
            (3, 0) => ("RTS", Imp),
            (_, 4) => (["BPL", "BMI", "BVC", "BVS", "BCC", "BCS", "BNE", "BEQ"][row], Rel),
            (_, 2) => (["PHP", "PLP", "PHA", "PLA", "DEY", "TAY", "INY", "INX"][row], Imp),
            (_, 6) => (["CLC", "SEC", "CLI", "SEI", "TYA", "CLV", "CLD", "SED"][row], Imp),
            (2, 3) => ("JMP", Abs),
            (3, 3) => ("JMP", Ind),
            (4, 7) => ("SHY", AbsX),
            (_, _) => {
                let mode = [Imm, Zp, Imm, Abs, Imm, ZpX, Imm, AbsX][bbb];
                let name = match (row, mode) {
                    (1, Zp | Abs) => "BIT",
                    (4, Zp | Abs | ZpX) => "STY",
                    (5, _) => "LDY",
                    (6, Imm | Zp | Abs) => "CPY",
                    (7, Imm | Zp | Abs) => "CPX",
                    _ => "NOP",
                };
                (name, mode)
            }
        },
    }
}

/// The instruction at `pc` as text, and its length. `peek` reads memory without side effects.
pub fn disasm(peek: impl Fn(u16) -> u8, pc: u16) -> (String, u8) {
    let (name, mode) = decode(peek(pc));
    let b = peek(pc.wrapping_add(1));
    let w = u16::from_le_bytes([b, peek(pc.wrapping_add(2))]);
    // an absolute address that would fit in page 0 keeps its absolute form
    let abs = if w < 0x100 { format!("a:${w:04X}") } else { format!("${w:04X}") };
    let operand = match mode {
        Imp => String::new(),
        Acc => "A".into(),
        Imm => format!("#${b:02X}"),
        Zp => format!("${b:02X}"),
        ZpX => format!("${b:02X},X"),
        ZpY => format!("${b:02X},Y"),
        Abs => abs,
        AbsX => format!("{abs},X"),
        AbsY => format!("{abs},Y"),
        Ind => format!("(${w:04X})"),
        IndX => format!("(${b:02X},X)"),
        IndY => format!("(${b:02X}),Y"),
        Rel => format!("${:04X}", pc.wrapping_add(2).wrapping_add(b as i8 as u16)),
    };
    let text = if operand.is_empty() { name.to_string() } else { format!("{name} {operand}") };
    (text, mode.bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use necroassembler::assemble_str;
    use necroassembler::source::NoFs;

    fn dis(bytes: &[u8], pc: u16) -> (String, u8) {
        disasm(|a| bytes.get(a.wrapping_sub(pc) as usize).copied().unwrap_or(0), pc)
    }

    #[test]
    fn the_forms_read_as_the_examples_write_them() {
        assert_eq!(dis(&[0xA9, 0x12], 0), ("LDA #$12".into(), 2));
        assert_eq!(dis(&[0xB1, 0x20], 0), ("LDA ($20),Y".into(), 2));
        assert_eq!(dis(&[0xA1, 0x20], 0), ("LDA ($20,X)".into(), 2));
        assert_eq!(dis(&[0xBD, 0x34, 0x12], 0), ("LDA $1234,X".into(), 3));
        assert_eq!(dis(&[0xAD, 0x12, 0x00], 0), ("LDA a:$0012".into(), 3));
        assert_eq!(dis(&[0x6C, 0xFF, 0x10], 0), ("JMP ($10FF)".into(), 3));
        assert_eq!(dis(&[0x0A], 0), ("ASL A".into(), 1));
        assert_eq!(dis(&[0xD0, 0x10], 0xC000), ("BNE $C012".into(), 2));
        assert_eq!(dis(&[0xD0, 0xFE], 0xC000), ("BNE $C000".into(), 2));
        assert_eq!(dis(&[0xB6, 0x10], 0), ("LDX $10,Y".into(), 2));
        assert_eq!(dis(&[0xBF, 0x34, 0x12], 0), ("LAX $1234,Y".into(), 3));
        assert_eq!(dis(&[0x9E, 0x34, 0x12], 0), ("SHX $1234,Y".into(), 3));
        assert_eq!(dis(&[0x92], 0), ("JAM".into(), 1));
        assert_eq!(dis(&[0xEB, 0x01], 0), ("SBC #$01".into(), 2));
    }

    /// The encodings the assembler doesn't make: it writes their text with the canonical opcode.
    const DUPLICATES: [u8; 35] = [
        0xEB, 0x2B, // SBC #, ANC #
        0x1A, 0x3A, 0x5A, 0x7A, 0xDA, 0xFA, // NOP
        0x82, 0x89, 0xC2, 0xE2, // NOP #
        0x44, 0x64, // NOP zp
        0x34, 0x54, 0x74, 0xD4, 0xF4, // NOP zp,X
        0x3C, 0x5C, 0x7C, 0xDC, 0xFC, // NOP abs,X
        0x12, 0x22, 0x32, 0x42, 0x52, 0x62, 0x72, 0x92, 0xB2, 0xD2, 0xF2, // JAM
    ];

    #[test]
    fn every_opcode_assembles_back_from_its_text() {
        let pc = 0xC000u16;
        for op in 0..=255u8 {
            for operand in [[0x34, 0x12], [0x80, 0x00], [0xF0, 0xFF]] {
                let bytes = [op, operand[0], operand[1]];
                let (text, len) = dis(&bytes, pc);
                let src = format!(".org ${pc:04X}\n{text}\n");
                let out = match assemble_str(&src, "6502", &NoFs) {
                    Ok(o) => o.bytes,
                    Err(f) => panic!("{op:02X} `{text}`: {}", f.render()),
                };
                assert_eq!(out.len(), len as usize, "{op:02X} `{text}`: the length");
                if DUPLICATES.contains(&op) {
                    assert_ne!(out[0], op, "{op:02X} `{text}` is not a duplicate");
                    assert_eq!(dis(&out, pc).0, text, "{op:02X}: the canonical opcode reads the same");
                    assert_eq!(&out[1..], &bytes[1..len as usize], "{op:02X} `{text}`: the operand");
                } else {
                    assert_eq!(out, bytes[..len as usize], "{op:02X} `{text}`");
                }
            }
        }
    }
}
