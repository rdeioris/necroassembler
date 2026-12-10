//! The Z80 disassembler, in necroassembler's own syntax (hex as `$1F`, `(IX+$05)`, jump targets
//! as absolute addresses). It is pure: it reads through a `peek` closure and builds one line.
//!
//! Every opcode is shown as the chip runs it, undocumented ones included: SLL, IXH/IXL/IYH/IYL,
//! `IN F,(C)`, `OUT (C),0`, the DDCB/FDCB register copies (`RLC (IX+$02),B`), and the mirrors of
//! NEG, RETN and IM in ED's table. A byte that does nothing is shown as `DB`: an ED opcode that
//! is a NOP is `DB $ED,$xx` (2 bytes), and a DD or FD prefix the next opcode does not use (it
//! does not touch HL, H, L or (HL), or is another prefix) is `DB $DD`, 1 byte, the instruction
//! after it being shown on its own, as the chip executes it.

#[derive(Clone, Copy, PartialEq)]
enum Ix {
    X,
    Y,
}

impl Ix {
    fn name(self) -> &'static str {
        match self {
            Ix::X => "IX",
            Ix::Y => "IY",
        }
    }
    fn half(self, low: bool) -> &'static str {
        match (self, low) {
            (Ix::X, false) => "IXH",
            (Ix::X, true) => "IXL",
            (Ix::Y, false) => "IYH",
            (Ix::Y, true) => "IYL",
        }
    }
}

const R8: [&str; 8] = ["B", "C", "D", "E", "H", "L", "(HL)", "A"];
const COND: [&str; 8] = ["NZ", "Z", "NC", "C", "PO", "PE", "P", "M"];
const ALU: [&str; 8] = ["ADD A,", "ADC A,", "SUB ", "SBC A,", "AND ", "XOR ", "OR ", "CP "];
const ROT: [&str; 8] = ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SLL", "SRL"];
const BLOCK: [[&str; 4]; 4] = [
    ["LDI", "CPI", "INI", "OUTI"],
    ["LDD", "CPD", "IND", "OUTD"],
    ["LDIR", "CPIR", "INIR", "OTIR"],
    ["LDDR", "CPDR", "INDR", "OTDR"],
];

struct D<F: Fn(u16) -> u8> {
    peek: F,
    pc: u16,
    len: u16,
    /// The index prefix was used by the opcode.
    used: bool,
}

fn hex8(v: u8) -> String {
    format!("${v:02X}")
}

fn disp(d: u8) -> String {
    let d = d as i8;
    if d < 0 {
        format!("-${:02X}", -(d as i16))
    } else {
        format!("+${d:02X}")
    }
}

impl<F: Fn(u16) -> u8> D<F> {
    fn byte(&mut self) -> u8 {
        let b = (self.peek)(self.pc.wrapping_add(self.len));
        self.len += 1;
        b
    }

    fn word(&mut self) -> String {
        let lo = self.byte() as u16;
        let hi = self.byte() as u16;
        format!("${:04X}", hi << 8 | lo)
    }

    /// The target of a relative jump: absolute, from the end of the instruction.
    fn rel(&mut self) -> String {
        let d = self.byte() as i8;
        format!("${:04X}", self.pc.wrapping_add(self.len).wrapping_add(d as u16))
    }

    /// Register `n` (0-7); with an index prefix, H and L are its halves and (HL) is (IX+d), whose
    /// displacement byte is read here. `plain` keeps H and L (the other operand of a LD with (IX+d)).
    fn r8(&mut self, n: u8, ix: Option<Ix>, plain: bool) -> String {
        match (n, ix) {
            (6, Some(ix)) => {
                self.used = true;
                let d = self.byte();
                format!("({}{})", ix.name(), disp(d))
            }
            (4 | 5, Some(ix)) if !plain => {
                self.used = true;
                ix.half(n == 5).to_string()
            }
            _ => R8[n as usize].to_string(),
        }
    }

    /// BC DE HL/IX SP (or AF).
    fn rp(&mut self, p: u8, ix: Option<Ix>, af: bool) -> String {
        match p {
            0 => "BC".into(),
            1 => "DE".into(),
            2 => match ix {
                Some(ix) => {
                    self.used = true;
                    ix.name().into()
                }
                None => "HL".into(),
            },
            _ if af => "AF".into(),
            _ => "SP".into(),
        }
    }

    fn unprefixed(&mut self, op: u8, ix: Option<Ix>) -> String {
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        match x {
            0 => match z {
                0 => match y {
                    0 => "NOP".into(),
                    1 => "EX AF,AF'".into(),
                    2 => format!("DJNZ {}", self.rel()),
                    3 => format!("JR {}", self.rel()),
                    _ => format!("JR {},{}", COND[y as usize - 4], self.rel()),
                },
                1 if q == 0 => {
                    let r = self.rp(p, ix, false);
                    format!("LD {r},{}", self.word())
                }
                1 => {
                    let r = self.rp(p, ix, false);
                    format!("ADD {},{r}", self.rp(2, ix, false))
                }
                2 => match (p, q) {
                    (0, 0) => "LD (BC),A".into(),
                    (0, 1) => "LD A,(BC)".into(),
                    (1, 0) => "LD (DE),A".into(),
                    (1, 1) => "LD A,(DE)".into(),
                    (2, 0) => {
                        let a = self.word();
                        format!("LD ({a}),{}", self.rp(2, ix, false))
                    }
                    (2, _) => {
                        let a = self.word();
                        format!("LD {},({a})", self.rp(2, ix, false))
                    }
                    (_, 0) => format!("LD ({}),A", self.word()),
                    _ => format!("LD A,({})", self.word()),
                },
                3 => format!("{} {}", if q == 0 { "INC" } else { "DEC" }, self.rp(p, ix, false)),
                4 | 5 => format!("{} {}", if z == 4 { "INC" } else { "DEC" }, self.r8(y, ix, false)),
                6 => {
                    let r = self.r8(y, ix, false);
                    format!("LD {r},{}", hex8(self.byte()))
                }
                _ => ["RLCA", "RRCA", "RLA", "RRA", "DAA", "CPL", "SCF", "CCF"][y as usize].into(),
            },
            1 if op == 0x76 => "HALT".into(),
            1 => {
                // with (IX+d) on one side, the other side is the plain register
                let mem = y == 6 || z == 6;
                let d = self.r8(y, ix, mem);
                format!("LD {d},{}", self.r8(z, ix, mem))
            }
            2 => format!("{}{}", ALU[y as usize], self.r8(z, ix, false)),
            _ => match z {
                0 => format!("RET {}", COND[y as usize]),
                1 if q == 0 => format!("POP {}", self.rp(p, ix, true)),
                1 => match p {
                    0 => "RET".into(),
                    1 => "EXX".into(),
                    2 => match ix {
                        Some(ix) => {
                            self.used = true;
                            format!("JP ({})", ix.name())
                        }
                        None => "JP (HL)".into(),
                    },
                    _ => format!("LD SP,{}", self.rp(2, ix, false)),
                },
                2 => format!("JP {},{}", COND[y as usize], self.word()),
                3 => match y {
                    0 => format!("JP {}", self.word()),
                    2 => format!("OUT ({}),A", hex8(self.byte())),
                    3 => format!("IN A,({})", hex8(self.byte())),
                    4 => format!("EX (SP),{}", self.rp(2, ix, false)),
                    5 => "EX DE,HL".into(),
                    6 => "DI".into(),
                    7 => "EI".into(),
                    _ => unreachable!("CB is decoded before the unprefixed table"),
                },
                4 => format!("CALL {},{}", COND[y as usize], self.word()),
                5 if q == 0 => format!("PUSH {}", self.rp(p, ix, true)),
                5 => format!("CALL {}", self.word()),
                6 => format!("{}{}", ALU[y as usize], hex8(self.byte())),
                _ => format!("RST {}", hex8(y << 3)),
            },
        }
    }

    /// CB xx, or DD CB d xx.
    fn cb(&mut self, ix: Option<Ix>) -> String {
        let d = ix.map(|_| self.byte());
        let op = self.byte();
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let target = match (ix, d) {
            (Some(ix), Some(d)) => format!("({}{})", ix.name(), disp(d)),
            _ => R8[z as usize].to_string(),
        };
        let copy = if ix.is_some() && z != 6 && x != 1 { format!(",{}", R8[z as usize]) } else { String::new() };
        match x {
            0 => format!("{} {target}{copy}", ROT[y as usize]),
            1 => format!("BIT {y},{target}"),
            2 => format!("RES {y},{target}{copy}"),
            _ => format!("SET {y},{target}{copy}"),
        }
    }

    fn ed(&mut self, op: u8) -> String {
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        let rp = |p: u8| ["BC", "DE", "HL", "SP"][p as usize];
        match x {
            1 => match z {
                0 if y == 6 => "IN F,(C)".into(),
                0 => format!("IN {},(C)", R8[y as usize]),
                1 if y == 6 => "OUT (C),0".into(),
                1 => format!("OUT (C),{}", R8[y as usize]),
                2 => format!("{} HL,{}", if q == 0 { "SBC" } else { "ADC" }, rp(p)),
                3 if q == 0 => format!("LD ({}),{}", self.word(), rp(p)),
                3 => format!("LD {},({})", rp(p), self.word()),
                4 => "NEG".into(),
                5 if y == 1 => "RETI".into(),
                5 => "RETN".into(),
                6 => format!("IM {}", [0, 0, 1, 2][y as usize & 3]),
                _ => ["LD I,A", "LD R,A", "LD A,I", "LD A,R", "RRD", "RLD", "", ""][y as usize].to_string(),
            },
            2 if y >= 4 && z < 4 => BLOCK[y as usize - 4][z as usize].into(),
            _ => String::new(),
        }
    }
}

/// Disassembles the instruction at `pc`, reading its bytes with `peek` (addresses wrap at 64 KiB).
/// Returns the text and the length in bytes.
pub fn dasm(peek: impl Fn(u16) -> u8, pc: u16) -> (String, u16) {
    let mut d = D { peek, pc, len: 0, used: false };
    let op = d.byte();
    let text = match op {
        0xCB => d.cb(None),
        0xED => {
            let op2 = d.byte();
            let t = d.ed(op2);
            if t.is_empty() {
                d.len = 2;
                format!("DB $ED,{}", hex8(op2))
            } else {
                t
            }
        }
        0xDD | 0xFD => {
            let ix = if op == 0xDD { Ix::X } else { Ix::Y };
            let op2 = d.byte();
            if op2 == 0xCB {
                d.cb(Some(ix))
            } else {
                let t = if matches!(op2, 0xDD | 0xED | 0xFD) { String::new() } else { d.unprefixed(op2, Some(ix)) };
                if d.used {
                    t
                } else {
                    d.len = 1;
                    format!("DB {}", hex8(op))
                }
            }
        }
        _ => d.unprefixed(op, None),
    };
    (text, d.len)
}

#[cfg(test)]
mod tests {
    use super::dasm;
    use necroassembler::{assemble_str, source::NoFs};

    fn at(bytes: &[u8], pc: u16) -> (String, u16) {
        dasm(|a| bytes.get(a.wrapping_sub(pc) as usize).copied().unwrap_or(0), pc)
    }

    fn d(bytes: &[u8]) -> (String, u16) {
        at(bytes, 0)
    }

    fn is(bytes: &[u8], text: &str) {
        let (t, len) = d(bytes);
        assert_eq!((t.as_str(), len as usize), (text, bytes.len()), "{bytes:02X?}");
    }

    #[test]
    fn unprefixed() {
        is(&[0x00], "NOP");
        is(&[0x08], "EX AF,AF'");
        is(&[0x01, 0x34, 0x12], "LD BC,$1234");
        is(&[0x09], "ADD HL,BC");
        is(&[0x02], "LD (BC),A");
        is(&[0x1A], "LD A,(DE)");
        is(&[0x22, 0x00, 0xC0], "LD ($C000),HL");
        is(&[0x3A, 0x34, 0x12], "LD A,($1234)");
        is(&[0x33], "INC SP");
        is(&[0x35], "DEC (HL)");
        is(&[0x36, 0x1F], "LD (HL),$1F");
        is(&[0x76], "HALT");
        is(&[0x41], "LD B,C");
        is(&[0x86], "ADD A,(HL)");
        is(&[0x90], "SUB B");
        is(&[0xFE, 0x0A], "CP $0A");
        is(&[0xC0], "RET NZ");
        is(&[0xF1], "POP AF");
        is(&[0xC5], "PUSH BC");
        is(&[0xC3, 0x00, 0x01], "JP $0100");
        is(&[0xFA, 0x00, 0x01], "JP M,$0100");
        is(&[0xCD, 0x38, 0x00], "CALL $0038");
        is(&[0xDC, 0x38, 0x00], "CALL C,$0038");
        is(&[0xFF], "RST $38");
        is(&[0xD3, 0xFE], "OUT ($FE),A");
        is(&[0xDB, 0xFE], "IN A,($FE)");
        is(&[0xE3], "EX (SP),HL");
        is(&[0xE9], "JP (HL)");
        is(&[0xF9], "LD SP,HL");
        is(&[0xEB], "EX DE,HL");
        is(&[0xD9], "EXX");
    }

    #[test]
    fn relative_jumps_show_the_absolute_target() {
        assert_eq!(at(&[0x18, 0xFE], 0x0100), ("JR $0100".to_string(), 2));
        assert_eq!(at(&[0x10, 0x05], 0x0100), ("DJNZ $0107".to_string(), 2));
        assert_eq!(at(&[0x20, 0xFB], 0x0100), ("JR NZ,$00FD".to_string(), 2));
        assert_eq!(at(&[0x38, 0x02], 0xFFFE), ("JR C,$0002".to_string(), 2));
    }

    #[test]
    fn cb_group() {
        is(&[0xCB, 0x00], "RLC B");
        is(&[0xCB, 0x3F], "SRL A");
        is(&[0xCB, 0x36], "SLL (HL)");
        is(&[0xCB, 0x46], "BIT 0,(HL)");
        is(&[0xCB, 0xBF], "RES 7,A");
        is(&[0xCB, 0xD1], "SET 2,C");
    }

    #[test]
    fn ed_group() {
        is(&[0xED, 0x40], "IN B,(C)");
        is(&[0xED, 0x70], "IN F,(C)");
        is(&[0xED, 0x41], "OUT (C),B");
        is(&[0xED, 0x71], "OUT (C),0");
        is(&[0xED, 0x42], "SBC HL,BC");
        is(&[0xED, 0x7A], "ADC HL,SP");
        is(&[0xED, 0x43, 0x34, 0x12], "LD ($1234),BC");
        is(&[0xED, 0x7B, 0x34, 0x12], "LD SP,($1234)");
        is(&[0xED, 0x44], "NEG");
        is(&[0xED, 0x45], "RETN");
        is(&[0xED, 0x4D], "RETI");
        is(&[0xED, 0x46], "IM 0");
        is(&[0xED, 0x56], "IM 1");
        is(&[0xED, 0x5E], "IM 2");
        is(&[0xED, 0x47], "LD I,A");
        is(&[0xED, 0x4F], "LD R,A");
        is(&[0xED, 0x57], "LD A,I");
        is(&[0xED, 0x5F], "LD A,R");
        is(&[0xED, 0x67], "RRD");
        is(&[0xED, 0x6F], "RLD");
        is(&[0xED, 0xA0], "LDI");
        is(&[0xED, 0xB1], "CPIR");
        is(&[0xED, 0xBB], "OTDR");
    }

    #[test]
    fn ed_mirrors_and_nops() {
        // the undocumented copies of NEG, RETN and IM run as them
        for op in [0x4C, 0x54, 0x5C, 0x64, 0x6C, 0x74, 0x7C] {
            is(&[0xED, op], "NEG");
        }
        for op in [0x55, 0x5D, 0x65, 0x6D, 0x75, 0x7D] {
            is(&[0xED, op], "RETN");
        }
        is(&[0xED, 0x4E], "IM 0");
        is(&[0xED, 0x6E], "IM 0");
        is(&[0xED, 0x76], "IM 1");
        is(&[0xED, 0x7E], "IM 2");
        // the rest of ED's table does nothing
        for op in [0x00, 0x3F, 0x77, 0x7F, 0x80, 0x9F, 0xA4, 0xA7, 0xAC, 0xB4, 0xBC, 0xBF, 0xC0, 0xFF] {
            is(&[0xED, op], &format!("DB $ED,${op:02X}"));
        }
    }

    #[test]
    fn index_registers() {
        is(&[0xDD, 0x21, 0x34, 0x12], "LD IX,$1234");
        is(&[0xFD, 0x09], "ADD IY,BC");
        is(&[0xDD, 0x29], "ADD IX,IX");
        is(&[0xDD, 0x2A, 0x00, 0xC0], "LD IX,($C000)");
        is(&[0xDD, 0x23], "INC IX");
        is(&[0xDD, 0x7E, 0x05], "LD A,(IX+$05)");
        is(&[0xFD, 0x77, 0xFF], "LD (IY-$01),A");
        is(&[0xDD, 0x36, 0x80, 0x12], "LD (IX-$80),$12");
        is(&[0xDD, 0x34, 0x01], "INC (IX+$01)");
        is(&[0xDD, 0x66, 0x01], "LD H,(IX+$01)");
        is(&[0xDD, 0x74, 0x01], "LD (IX+$01),H");
        is(&[0xDD, 0x86, 0x02], "ADD A,(IX+$02)");
        is(&[0xDD, 0xE1], "POP IX");
        is(&[0xFD, 0xE5], "PUSH IY");
        is(&[0xDD, 0xE3], "EX (SP),IX");
        is(&[0xFD, 0xE9], "JP (IY)");
        is(&[0xDD, 0xF9], "LD SP,IX");
    }

    #[test]
    fn index_halves() {
        is(&[0xDD, 0x67], "LD IXH,A");
        is(&[0xDD, 0x65], "LD IXH,IXL");
        is(&[0xFD, 0x44], "LD B,IYH");
        is(&[0xFD, 0x2E, 0x07], "LD IYL,$07");
        is(&[0xDD, 0x24], "INC IXH");
        is(&[0xDD, 0x2D], "DEC IXL");
        is(&[0xDD, 0x85], "ADD A,IXL");
        is(&[0xFD, 0xBC], "CP IYH");
    }

    #[test]
    fn index_cb() {
        is(&[0xDD, 0xCB, 0x05, 0x46], "BIT 0,(IX+$05)");
        is(&[0xFD, 0xCB, 0xFE, 0x7E], "BIT 7,(IY-$02)");
        is(&[0xDD, 0xCB, 0x05, 0x06], "RLC (IX+$05)");
        is(&[0xFD, 0xCB, 0x02, 0x00], "RLC (IY+$02),B");
        is(&[0xDD, 0xCB, 0x02, 0x37], "SLL (IX+$02),A");
        is(&[0xDD, 0xCB, 0x02, 0x86], "RES 0,(IX+$02)");
        is(&[0xDD, 0xCB, 0x02, 0xC3], "SET 0,(IX+$02),E");
        // BIT's register forms are the same test
        is(&[0xDD, 0xCB, 0x02, 0x41], "BIT 0,(IX+$02)");
    }

    #[test]
    fn a_prefix_that_does_nothing_is_one_db_byte() {
        assert_eq!(d(&[0xDD, 0x00]), ("DB $DD".to_string(), 1));
        assert_eq!(d(&[0xFD, 0x76]), ("DB $FD".to_string(), 1));
        assert_eq!(d(&[0xDD, 0xDD, 0x21]), ("DB $DD".to_string(), 1));
        assert_eq!(d(&[0xFD, 0xED, 0x44]), ("DB $FD".to_string(), 1));
        assert_eq!(d(&[0xDD, 0xEB]), ("DB $DD".to_string(), 1));
        assert_eq!(d(&[0xDD, 0x41]), ("DB $DD".to_string(), 1));
    }

    #[test]
    fn addresses_wrap() {
        let mem = |a: u16| match a {
            0xFFFF => 0xC3,
            0x0000 => 0x34,
            0x0001 => 0x12,
            _ => 0,
        };
        assert_eq!(dasm(mem, 0xFFFF), ("JP $1234".to_string(), 3));
    }

    /// Assembles one line at the address the disassembly was made for.
    fn assemble(text: &str, pc: u16) -> Option<Vec<u8>> {
        assemble_str(&format!(".org ${pc:04X}\n{text}\n"), "z80", &NoFs).ok().map(|o| o.bytes)
    }

    /// The bytes the assembler gives for the undocumented forms it spells one way.
    fn alias(prefix: &[u8], op: u8, want: &[u8]) -> Option<Vec<u8>> {
        match prefix {
            [0xED] => {
                let canonical = match op {
                    0x4C | 0x54 | 0x5C | 0x64 | 0x6C | 0x74 | 0x7C => 0x44,
                    0x55 | 0x5D | 0x65 | 0x6D | 0x75 | 0x7D => 0x45,
                    0x4E | 0x66 | 0x6E => 0x46,
                    0x76 => 0x56,
                    0x7E => 0x5E,
                    0x63 | 0x6B => return Some([&[if op == 0x63 { 0x22 } else { 0x2A }][..], &want[2..]].concat()),
                    _ => return None,
                };
                Some(vec![0xED, canonical])
            }
            // BIT's copies in the register slots test the same bit as the (IX+d) form
            [_, 0xCB] if op & 0xC0 == 0x40 && op & 7 != 6 => Some(vec![want[0], 0xCB, want[2], op & 0xF8 | 6]),
            _ => None,
        }
    }

    #[test]
    fn index_cb_copies_name_their_register() {
        for (prefix, name) in [(0xDD, "IX"), (0xFD, "IY")] {
            for op in 0..=255u8 {
                for d in [0x00, 0x05, 0x7F, 0x80, 0xFF] {
                    let (text, len) = at(&[prefix, 0xCB, d, op], 0);
                    assert_eq!(len, 4);
                    let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
                    let disp =
                        if (d as i8) < 0 { format!("-${:02X}", -(d as i8 as i16)) } else { format!("+${d:02X}") };
                    let mem = format!("({name}{disp})");
                    let copy = if z == 6 {
                        String::new()
                    } else {
                        format!(",{}", ["B", "C", "D", "E", "H", "L", "", "A"][z as usize])
                    };
                    let want = match x {
                        0 => format!(
                            "{} {mem}{copy}",
                            ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SLL", "SRL"][y as usize]
                        ),
                        1 => format!("BIT {y},{mem}"),
                        2 => format!("RES {y},{mem}{copy}"),
                        _ => format!("SET {y},{mem}{copy}"),
                    };
                    assert_eq!(text, want, "{prefix:02X} CB {d:02X} {op:02X}");
                }
            }
        }
    }

    #[test]
    fn every_opcode_assembles_back_to_its_bytes() {
        let pc = 0x0100u16;
        let tails: [[u8; 3]; 2] = [[0x05, 0x34, 0x12], [0xFB, 0xC0, 0x7F]];
        let mut checked = 0;
        let mut refused: Vec<String> = Vec::new();
        let mut copies = 0;
        for prefix in [&[][..], &[0xCB], &[0xED], &[0xDD], &[0xFD], &[0xDD, 0xCB], &[0xFD, 0xCB]] {
            for op in 0..=255u8 {
                for tail in tails {
                    // DDCB's opcode comes after its displacement
                    let bytes: Vec<u8> = if prefix.len() == 2 {
                        vec![prefix[0], 0xCB, tail[0], op]
                    } else {
                        prefix.iter().copied().chain([op]).chain(tail).collect()
                    };
                    let (text, len) = at(&bytes, pc);
                    let want = &bytes[..len as usize];
                    if text.starts_with("DB ") {
                        continue;
                    }
                    match assemble(&text, pc) {
                        Some(got) if got == want => checked += 1,
                        // the known aliases only, each assembling to its one canonical form
                        Some(got) if alias(prefix, op, want) == Some(got.clone()) => copies += 1,
                        other => refused.push(format!("{want:02X?} -> {text} -> {other:02X?}")),
                    }
                }
            }
        }
        assert!(checked > 1500, "only {checked} round trips");
        assert!(copies > 100, "{copies} copies");
        assert!(refused.is_empty(), "{refused:#?}");
    }
}
