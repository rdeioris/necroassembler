//! The 68000's instructions as text, in necroassembler's syntax: lower-case mnemonics and
//! registers (A7 is `sp`), `$` hex for addresses and immediates, signed displacements in
//! decimal below 16 and in hex from there (`8(a0,d1.w)`, `-2(a6)`, `$1c(a0)`, `-$80(a6)`),
//! register lists such as `d0-d3/a0`, and branch and PC-relative targets as 24-bit addresses
//! (`bra.s $001234`, `$001240(pc)`), since only A23-A1 reach the bus. Absolute addresses carry
//! their size (`$1234.w`, `$123456.l`), so the text assembles back to the same encoding.
//!
//! An opcode the 68000 treats as illegal (line A and line F included) is a data word,
//! `dc.w $xxxx`; ILLEGAL itself ($4AFC) is `illegal`. The legal encodings are exactly those
//! `exec::decode` gives a program to: the tests check every one of the 65536 opcodes.
//!
//! A few legal encodings have no text the assembler turns back into the same bytes, and are shown
//! as what they do: `0(a0)` (assembled as `(a0)`), `move.l #$00000001,d0` (assembled as MOVEQ),
//! `add.w #$0002,d0` with the immediate as an ordinary source operand (OR, SUB, CMP, AND and ADD
//! have that encoding; the assembler picks ADDQ or ADDI), a short branch to an odd address, a
//! bit number above 31, and the bits the 68000 ignores (a byte immediate's high byte, bits 10-8 of
//! an index word). A MOVEM with an empty register list moves nothing and has no syntax: it is
//! shown as its words, `dc.w $48d0,$0000`.

/// The instruction at `pc` in necroassembler's syntax, and its length in bytes. `word` reads the
/// program's words (big-endian, at even addresses).
pub fn disasm(pc: u32, word: &dyn Fn(u32) -> u16) -> (String, u32) {
    let mut r = Reader { pc, len: 0, word };
    let op = r.next();
    let text = match decode(op, &mut r) {
        Some(Text::Insn(t)) => t,
        Some(Text::Raw) => {
            let words: Vec<String> = (0..r.len / 2).map(|i| format!("${:04x}", word(pc.wrapping_add(i * 2)))).collect();
            format!("dc.w {}", words.join(","))
        }
        None => {
            r.len = 2;
            format!("dc.w ${op:04x}")
        }
    };
    (text, r.len)
}

enum Text {
    Insn(String),
    /// A legal instruction with no syntax: its words as data.
    Raw,
}

struct Reader<'a> {
    pc: u32,
    /// Bytes read so far.
    len: u32,
    word: &'a dyn Fn(u32) -> u16,
}

impl Reader<'_> {
    /// The address of the next word.
    fn at(&self) -> u32 {
        self.pc.wrapping_add(self.len)
    }

    fn next(&mut self) -> u16 {
        let w = (self.word)(self.at());
        self.len += 2;
        w
    }

    fn long(&mut self) -> u32 {
        let hi = self.next() as u32;
        hi << 16 | self.next() as u32
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Size {
    B,
    W,
    L,
}

impl Size {
    /// The usual size field (bits 7-6): 00 byte, 01 word, 10 long.
    fn field(op: u16) -> Option<Size> {
        match op >> 6 & 3 {
            0 => Some(Size::B),
            1 => Some(Size::W),
            2 => Some(Size::L),
            _ => None,
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Size::B => ".b",
            Size::W => ".w",
            Size::L => ".l",
        }
    }
}

// Addressing mode classes, one bit per mode (as in the assembler).
const DN: u16 = 1;
const AN: u16 = 2;
const IND: u16 = 4;
const POST: u16 = 8;
const PRE: u16 = 16;
const DISP: u16 = 32;
const IDX: u16 = 64;
const ABSW: u16 = 128;
const ABSL: u16 = 256;
const PCD: u16 = 512;
const PCI: u16 = 1024;
const IMM: u16 = 2048;
const ALL: u16 = 0xFFF;
const DATA: u16 = ALL & !AN;
const ALT: u16 = ALL & !(PCD | PCI | IMM);
const DALT: u16 = DATA & ALT;
const MALT: u16 = DALT & !DN;
const CTRL: u16 = IND | DISP | IDX | ABSW | ABSL | PCD | PCI;
const CALT: u16 = CTRL & ALT;

/// The class bit of the mode in an opcode's low six bits; 0 for the unused mode 7 registers.
fn class(ea: u16) -> u16 {
    match ea >> 3 & 7 {
        7 => match ea & 7 {
            0 => ABSW,
            1 => ABSL,
            2 => PCD,
            3 => PCI,
            4 => IMM,
            _ => 0,
        },
        m => 1 << m,
    }
}

/// The opcode's effective address (low six bits) is one of `modes`.
fn is(op: u16, modes: u16) -> bool {
    class(op) & modes != 0
}

const AREG: [&str; 8] = ["a0", "a1", "a2", "a3", "a4", "a5", "a6", "sp"];

fn dreg(r: u16) -> String {
    format!("d{}", r & 7)
}

fn areg(r: u16) -> &'static str {
    AREG[(r & 7) as usize]
}

/// A 24-bit address, as a branch or PC-relative target.
fn addr24(a: u32) -> String {
    format!("${:06x}", a & 0xFF_FFFF)
}

/// A displacement: decimal below 16, signed `$` hex from there (`8`, `-2`, `$100`, `-$20`).
fn disp(d: i32) -> String {
    match d {
        -15..=15 => d.to_string(),
        d if d < 0 => format!("-${:x}", -d),
        d => format!("${d:x}"),
    }
}

fn imm(v: u32, size: Size) -> String {
    match size {
        Size::B => format!("#${:02x}", v as u8),
        Size::W => format!("#${:04x}", v as u16),
        Size::L => format!("#${v:08x}"),
    }
}

/// The 8-bit displacement and index register of a brief extension word: `8(a0,d1.w)`. Bits 10-8
/// are not looked at by the 68000.
fn index(r: &mut Reader, base: &str) -> String {
    let ext = r.next();
    let x = if ext & 0x8000 != 0 { areg(ext >> 12).to_string() } else { dreg(ext >> 12) };
    let sz = if ext & 0x800 != 0 { "l" } else { "w" };
    format!("{}({base},{x}.{sz})", disp(ext as u8 as i8 as i32))
}

/// The operand named by an opcode's low six bits (`ea`), reading its extension words; `size` is
/// the operand's size, for an immediate.
fn operand(r: &mut Reader, ea: u16, size: Size) -> String {
    let reg = ea & 7;
    match ea >> 3 & 7 {
        0 => dreg(reg),
        1 => areg(reg).to_string(),
        2 => format!("({})", areg(reg)),
        3 => format!("({})+", areg(reg)),
        4 => format!("-({})", areg(reg)),
        5 => format!("{}({})", disp(r.next() as i16 as i32), areg(reg)),
        6 => index(r, areg(reg)),
        _ => match reg {
            0 => {
                let w = r.next() as i16 as i32 as u32;
                if w >= 0x8000 {
                    format!("${w:08x}.w")
                } else {
                    format!("${w:04x}.w")
                }
            }
            1 => {
                let l = r.long();
                if l > 0xFF_FFFF {
                    format!("${l:08x}.l")
                } else {
                    format!("${l:06x}.l")
                }
            }
            2 => {
                let at = r.at();
                let d = r.next() as i16 as i32 as u32;
                format!("{}(pc)", addr24(at.wrapping_add(d)))
            }
            3 => {
                let at = r.at();
                let ext = (r.word)(at);
                let target = addr24(at.wrapping_add(ext as u8 as i8 as i32 as u32));
                // the index text with the target in place of the displacement
                let t = index(r, "pc");
                let regs = &t[t.find('(').unwrap()..];
                format!("{target}{regs}")
            }
            _ => match size {
                Size::L => imm(r.long(), size),
                _ => imm(r.next() as u32, size),
            },
        },
    }
}

/// `d0-d3/a0/a5-a6`: bit 0 is D0, bit 15 A7.
fn reg_list(mask: u16) -> String {
    let mut parts = vec![];
    for (bank, name) in [(0, 'd'), (8, 'a')] {
        let mut i = 0;
        while i < 8 {
            if mask >> (bank + i) & 1 == 0 {
                i += 1;
                continue;
            }
            let first = i;
            while i + 1 < 8 && mask >> (bank + i + 1) & 1 != 0 {
                i += 1;
            }
            parts.push(if i == first { format!("{name}{first}") } else { format!("{name}{first}-{name}{i}") });
            i += 1;
        }
    }
    parts.join("/")
}

const CONDS: [&str; 16] =
    ["t", "f", "hi", "ls", "cc", "cs", "ne", "eq", "vc", "vs", "pl", "mi", "ge", "lt", "gt", "le"];

fn insn(s: String) -> Option<Text> {
    Some(Text::Insn(s))
}

fn decode(op: u16, r: &mut Reader) -> Option<Text> {
    let ea = op & 0x3F;
    let rx = op >> 9 & 7;
    match op >> 12 {
        0 => line0(op, r),
        1..=3 => {
            let size = match op >> 12 {
                1 => Size::B,
                3 => Size::W,
                _ => Size::L,
            };
            let dst = (op >> 3 & 0x38) | rx;
            if !is(op, ALL) || (size == Size::B && is(op, AN)) {
                return None;
            }
            if is(dst, AN) {
                if size == Size::B {
                    return None;
                }
                let src = operand(r, ea, size);
                return insn(format!("movea{} {src},{}", size.suffix(), areg(rx)));
            }
            if !is(dst, DALT) {
                return None;
            }
            let src = operand(r, ea, size);
            let d = operand(r, dst, size);
            insn(format!("move{} {src},{d}", size.suffix()))
        }
        4 => line4(op, r),
        5 => {
            if let Some(size) = Size::field(op) {
                if !is(op, ALT) || (size == Size::B && is(op, AN)) {
                    return None;
                }
                let q = if rx == 0 { 8 } else { rx };
                let name = if op & 0x100 != 0 { "subq" } else { "addq" };
                return insn(format!("{name}{} #{q},{}", size.suffix(), operand(r, ea, size)));
            }
            let cc = CONDS[(op >> 8 & 15) as usize];
            if op & 0x38 == 0x08 {
                let at = r.at();
                let d = r.next() as i16 as i32 as u32;
                let name = if cc == "f" { "ra" } else { cc };
                return insn(format!("db{name} {},{}", dreg(op), addr24(at.wrapping_add(d))));
            }
            if !is(op, DALT) {
                return None;
            }
            insn(format!("s{cc} {}", operand(r, ea, Size::B)))
        }
        6 => {
            let cond = op >> 8 & 15;
            let name = match cond {
                0 => "bra",
                1 => "bsr",
                c => [
                    "", "", "bhi", "bls", "bcc", "bcs", "bne", "beq", "bvc", "bvs", "bpl", "bmi", "bge", "blt", "bgt",
                    "ble",
                ][c as usize],
            };
            let base = r.at();
            if op & 0xFF == 0 {
                let d = r.next() as i16 as i32 as u32;
                insn(format!("{name}.w {}", addr24(base.wrapping_add(d))))
            } else {
                let d = op as u8 as i8 as i32 as u32;
                insn(format!("{name}.s {}", addr24(base.wrapping_add(d))))
            }
        }
        7 => {
            if op & 0x100 != 0 {
                return None;
            }
            insn(format!("moveq #{},{}", op as u8 as i8, dreg(rx)))
        }
        8 | 9 | 0xB | 0xC | 0xD => arith(op, r),
        0xE => shift(op, r),
        _ => None,
    }
}

/// Bit operations, MOVEP and the immediate instructions.
fn line0(op: u16, r: &mut Reader) -> Option<Text> {
    let ea = op & 0x3F;
    let rx = op >> 9 & 7;
    const BITS: [&str; 4] = ["btst", "bchg", "bclr", "bset"];
    let bit_name = BITS[(op >> 6 & 3) as usize];
    if op & 0x100 != 0 {
        if op & 0x38 == 0x08 {
            // MOVEP: opmode 4-7 = word/long, memory to register / register to memory
            let size = if op & 0x40 != 0 { ".l" } else { ".w" };
            let mem = format!("{}({})", disp(r.next() as i16 as i32), areg(op));
            return insn(if op & 0x80 != 0 {
                format!("movep{size} {},{mem}", dreg(rx))
            } else {
                format!("movep{size} {mem},{}", dreg(rx))
            });
        }
        // BTST Dn,<ea> also reads an immediate; the others need an alterable operand
        let modes = if op & 0xC0 == 0 { DATA } else { DALT };
        if !is(op, modes) {
            return None;
        }
        return insn(format!("{bit_name} {},{}", dreg(rx), operand(r, ea, Size::B)));
    }
    if op & 0xF00 == 0x800 {
        let modes = if op & 0xC0 == 0 { DATA & !IMM } else { DALT };
        if !is(op, modes) {
            return None;
        }
        let n = r.next() as u8;
        return insn(format!("{bit_name} #{n},{}", operand(r, ea, Size::B)));
    }
    let name = match rx {
        0 => "ori",
        1 => "andi",
        2 => "subi",
        3 => "addi",
        5 => "eori",
        6 => "cmpi",
        _ => return None,
    };
    if matches!(rx, 0 | 1 | 5) && (ea == 0x3C) && op & 0xC0 != 0xC0 {
        // to CCR (byte) and to SR (word)
        return match op >> 6 & 3 {
            0 => insn(format!("{name}.b {},ccr", imm(r.next() as u32, Size::B))),
            1 => insn(format!("{name}.w {},sr", imm(r.next() as u32, Size::W))),
            _ => None,
        };
    }
    let size = Size::field(op)?;
    if !is(op, DALT) {
        return None;
    }
    let src = match size {
        Size::L => imm(r.long(), size),
        _ => imm(r.next() as u32, size),
    };
    insn(format!("{name}{} {src},{}", size.suffix(), operand(r, ea, size)))
}

/// The miscellaneous instructions.
fn line4(op: u16, r: &mut Reader) -> Option<Text> {
    let ea = op & 0x3F;
    let rx = op >> 9 & 7;
    let fixed = match op {
        0x4AFC => Some("illegal"),
        0x4E70 => Some("reset"),
        0x4E71 => Some("nop"),
        0x4E73 => Some("rte"),
        0x4E75 => Some("rts"),
        0x4E76 => Some("trapv"),
        0x4E77 => Some("rtr"),
        _ => None,
    };
    if let Some(name) = fixed {
        return insn(name.to_string());
    }
    if op & 0x100 != 0 {
        // CHK.W (opmode 110) and LEA (111); opmode 100 is the 68020's CHK.L
        return match op >> 6 & 7 {
            6 if is(op, DATA) => insn(format!("chk {},{}", operand(r, ea, Size::W), dreg(rx))),
            7 if is(op, CTRL) => insn(format!("lea {},{}", operand(r, ea, Size::L), areg(rx))),
            _ => None,
        };
    }
    match op >> 8 & 0xF {
        0x0 | 0x2 | 0x4 | 0x6 => {
            let name = ["negx", "clr", "neg", "not"][(op >> 9 & 3) as usize];
            match Size::field(op) {
                Some(size) if is(op, DALT) => insn(format!("{name}{} {}", size.suffix(), operand(r, ea, size))),
                Some(_) => None,
                // MOVE from SR, MOVE to CCR, MOVE to SR (MOVE from CCR is the 68010's)
                None => match op >> 9 & 3 {
                    0 if is(op, DALT) => insn(format!("move.w sr,{}", operand(r, ea, Size::W))),
                    2 if is(op, DATA) => insn(format!("move.w {},ccr", operand(r, ea, Size::W))),
                    3 if is(op, DATA) => insn(format!("move.w {},sr", operand(r, ea, Size::W))),
                    _ => None,
                },
            }
        }
        0x8 => match op >> 6 & 3 {
            0 if is(op, DALT) => insn(format!("nbcd {}", operand(r, ea, Size::B))),
            1 if op & 0x38 == 0 => insn(format!("swap {}", dreg(op))),
            1 if is(op, CTRL) => insn(format!("pea {}", operand(r, ea, Size::L))),
            s @ (2 | 3) if op & 0x38 == 0 => insn(format!("ext{} {}", if s == 2 { ".w" } else { ".l" }, dreg(op))),
            s @ (2 | 3) if is(op, CALT | PRE) => {
                let mask = r.next();
                let size = if s == 2 { ".w" } else { ".l" };
                let dst = operand(r, ea, Size::W);
                // -(An) lists the registers in reverse: bit 0 is A7
                let mask = if is(op, PRE) { mask.reverse_bits() } else { mask };
                if mask == 0 {
                    return Some(Text::Raw);
                }
                insn(format!("movem{size} {},{dst}", reg_list(mask)))
            }
            _ => None,
        },
        0xA => match Size::field(op) {
            Some(size) if is(op, DALT) => insn(format!("tst{} {}", size.suffix(), operand(r, ea, size))),
            None if is(op, DALT) => insn(format!("tas {}", operand(r, ea, Size::B))),
            _ => None,
        },
        0xC => match op >> 6 & 3 {
            s @ (2 | 3) if is(op, CTRL | POST) => {
                let mask = r.next();
                let size = if s == 2 { ".w" } else { ".l" };
                let src = operand(r, ea, Size::W);
                if mask == 0 {
                    return Some(Text::Raw);
                }
                insn(format!("movem{size} {src},{}", reg_list(mask)))
            }
            _ => None,
        },
        0xE => match op >> 3 & 0x1F {
            0x08 | 0x09 => insn(format!("trap #{}", op & 15)),
            0x0A => {
                let d = r.next() as i16;
                insn(format!("link {},#{d}", areg(op)))
            }
            0x0B => insn(format!("unlk {}", areg(op))),
            0x0C => insn(format!("move.l {},usp", areg(op))),
            0x0D => insn(format!("move.l usp,{}", areg(op))),
            0x0E if op == 0x4E72 => insn(format!("stop {}", imm(r.next() as u32, Size::W))),
            0x10..=0x17 if is(op, CTRL) => insn(format!("jsr {}", operand(r, ea, Size::L))),
            0x18..=0x1F if is(op, CTRL) => insn(format!("jmp {}", operand(r, ea, Size::L))),
            _ => None,
        },
        _ => None,
    }
}

/// OR, SUB, CMP, EOR, AND, ADD and the instructions that share their lines: DIVU, DIVS, SBCD,
/// SUBX, SUBA, CMPM, CMPA, MULU, MULS, ABCD, EXG, ADDX, ADDA.
fn arith(op: u16, r: &mut Reader) -> Option<Text> {
    let ea = op & 0x3F;
    let rx = op >> 9 & 7;
    let line = op >> 12;
    let opmode = op >> 6 & 7;
    let name = match line {
        0x8 => "or",
        0x9 => "sub",
        0xB => "cmp",
        0xC => "and",
        _ => "add",
    };
    let logic = matches!(line, 0x8 | 0xC);
    // the word-sized opmodes 3 and 7: DIVU/DIVS, MULU/MULS, or the address forms
    if opmode == 3 || opmode == 7 {
        if logic {
            if !is(op, DATA) {
                return None;
            }
            let signed = opmode == 7;
            let name = match (line, signed) {
                (0x8, false) => "divu",
                (0x8, true) => "divs",
                (_, false) => "mulu",
                (_, true) => "muls",
            };
            return insn(format!("{name}.w {},{}", operand(r, ea, Size::W), dreg(rx)));
        }
        if !is(op, ALL) {
            return None;
        }
        let size = if opmode == 3 { Size::W } else { Size::L };
        return insn(format!("{name}a{} {},{}", size.suffix(), operand(r, ea, size), areg(rx)));
    }
    let size = Size::field(op)?;
    if opmode < 3 {
        // <ea>,Dn
        let modes = if logic { DATA } else { ALL };
        if !is(op, modes) || (size == Size::B && is(op, AN)) {
            return None;
        }
        return insn(format!("{name}{} {},{}", size.suffix(), operand(r, ea, size), dreg(rx)));
    }
    // Dn,<ea> and the register-pair forms
    let regs = op >> 3 & 7;
    let pair = |n: &str| {
        if op & 8 == 0 {
            format!("{n} {},{}", dreg(op), dreg(rx))
        } else {
            format!("{n} -({}),-({})", areg(op), areg(rx))
        }
    };
    match line {
        0x8 | 0xC if regs <= 1 => match (line, opmode, regs) {
            (_, 4, _) => insn(pair(if line == 0x8 { "sbcd" } else { "abcd" })),
            (0xC, 5, 0) => insn(format!("exg {},{}", dreg(rx), dreg(op))),
            (0xC, 5, 1) => insn(format!("exg {},{}", areg(rx), areg(op))),
            (0xC, 6, 1) => insn(format!("exg {},{}", dreg(rx), areg(op))),
            _ => None,
        },
        0x9 | 0xD if regs <= 1 => insn(pair(&format!("{name}x{}", size.suffix()))),
        0xB if regs == 1 => insn(format!("cmpm{} ({})+,({})+", size.suffix(), areg(op), areg(rx))),
        0xB => {
            if !is(op, DALT) {
                return None;
            }
            insn(format!("eor{} {},{}", size.suffix(), dreg(rx), operand(r, ea, size)))
        }
        _ => {
            if !is(op, MALT) {
                return None;
            }
            insn(format!("{name}{} {},{}", size.suffix(), dreg(rx), operand(r, ea, size)))
        }
    }
}

/// The shifts and rotates, on a register or (by one bit, a word) on memory.
fn shift(op: u16, r: &mut Reader) -> Option<Text> {
    const NAMES: [&str; 4] = ["as", "ls", "rox", "ro"];
    let dir = if op & 0x100 != 0 { "l" } else { "r" };
    match Size::field(op) {
        None => {
            // bits 11-9 above 3 are the 68020's bit fields
            if op & 0x800 != 0 || !is(op, MALT) {
                return None;
            }
            let name = NAMES[(op >> 9 & 3) as usize];
            insn(format!("{name}{dir}.w {}", operand(r, op & 0x3F, Size::W)))
        }
        Some(size) => {
            let name = NAMES[(op >> 3 & 3) as usize];
            let n = op >> 9 & 7;
            let count = if op & 0x20 != 0 { dreg(n) } else { format!("#{}", if n == 0 { 8 } else { n }) };
            insn(format!("{name}{dir}{} {count},{}", size.suffix(), dreg(op)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testbus::TestBus;
    use super::super::{exceptions, M68k, Program};
    use super::*;
    use crate::Trace;

    /// The instruction `words` at $1000.
    fn dis(words: &[u16]) -> (String, u32) {
        dis_at(0x1000, words)
    }

    /// The instruction `words` at `pc`.
    fn dis_at(pc: u32, words: &[u16]) -> (String, u32) {
        let w = words.to_vec();
        disasm(pc, &move |a: u32| w.get((a.wrapping_sub(pc) / 2) as usize).copied().unwrap_or(0))
    }

    #[test]
    fn instructions_in_necroassembler_syntax() {
        let cases: &[(&[u16], &str, u32)] = &[
            (&[0x4E71], "nop", 2),
            (&[0x3010], "move.w (a0),d0", 2),
            (&[0x2F00], "move.l d0,-(sp)", 2),
            (&[0x13FC, 0x0012, 0x00FF, 0x0000], "move.b #$12,$ff0000.l", 8),
            (&[0x3230, 0x1808], "move.w 8(a0,d1.l),d1", 4),
            (&[0x4268, 0xFFFE], "clr.w -2(a0)", 4),
            (&[0x4268, 0x001C], "clr.w $1c(a0)", 4),
            (&[0x4230, 0x00F0], "clr.b -$10(a0,d0.w)", 4),
            (&[0x2D40, 0xFF80], "move.l d0,-$80(a6)", 4),
            (&[0x3038, 0x8000], "move.w $ffff8000.w,d0", 4),
            (&[0x41FA, 0x0010], "lea $001012(pc),a0", 4),
            (&[0x303B, 0x0006], "move.w $001008(pc,d0.w),d0", 4),
            (&[0x48E7, 0xF080], "movem.l d0-d3/a0,-(sp)", 4),
            (&[0x4CDF, 0x010F], "movem.l (sp)+,d0-d3/a0", 4),
            (&[0x4C90, 0x0000], "dc.w $4c90,$0000", 4),
            (&[0x60FE], "bra.s $001000", 2),
            (&[0x6700, 0x0010], "beq.w $001012", 4),
            (&[0x51C8, 0xFFFE], "dbra d0,$001000", 4),
            (&[0x7EFF], "moveq #-1,d7", 2),
            (&[0x5F48], "subq.w #7,a0", 2),
            (&[0xE148], "lsl.w #8,d0", 2),
            (&[0xE3A9], "lsl.l d1,d1", 2),
            (&[0xE7D0], "rol.w (a0)", 2),
            (&[0x0A3C, 0x0001], "eori.b #$01,ccr", 4),
            (&[0x0280, 0xFFFF, 0x0000], "andi.l #$ffff0000,d0", 6),
            (&[0x0838, 0x0003, 0x1234], "btst #3,$1234.w", 6),
            (&[0x4E56, 0xFFF8], "link a6,#-8", 4),
            (&[0x4E72, 0x2700], "stop #$2700", 4),
            (&[0x4E4F], "trap #15", 2),
            (&[0xC34F], "exg a1,sp", 2),
            (&[0xC188], "exg d0,a0", 2),
            (&[0xB549], "cmpm.w (a1)+,(a2)+", 2),
            (&[0xD389], "addx.l -(a1),-(a1)", 2),
            (&[0x81C0], "divs.w d0,d0", 2),
            (&[0x4AFC], "illegal", 2),
            (&[0x4AC0], "tas d0", 2),
            (&[0xA000], "dc.w $a000", 2),
            (&[0x4E7A], "dc.w $4e7a", 2),
        ];
        for &(words, text, len) in cases {
            assert_eq!(dis(words), (text.to_string(), len), "{words:04X?}");
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
            assert_eq!(assemble(text), Ok(bytes), "{text}");
        }
    }

    /// Whether the 68000 runs `op` (in supervisor mode, so that no privilege violation hides it):
    /// an illegal opcode raises its exception on the first clock.
    fn legal(op: u16) -> bool {
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.begin_at(0x1000, op, 0x0002);
        cpu.tick(&mut TestBus::default(), &mut Trace::default(), 0);
        !matches!(cpu.prog, Program::Exception(exceptions::ILLEGAL | 10 | 11))
    }

    #[test]
    fn the_legal_opcodes_are_the_ones_the_68000_runs() {
        let mut wrong = vec![];
        for op in 0..=0xFFFFu16 {
            let text = dis(&[op, 2, 2, 2, 2]).0;
            let shown_legal = !text.starts_with("dc.w") || text.contains(',');
            if shown_legal != legal(op) && op != 0x4AFC {
                wrong.push(format!("{op:04X} {text}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} opcodes disagree: {:?}",
            wrong.len(),
            wrong.iter().map(|w| &w[..w.len().min(40)]).collect::<Vec<_>>()
        );
    }

    /// `text` assembled at $1000.
    fn assemble(text: &str) -> Result<Vec<u8>, String> {
        assemble_at(0x1000, text)
    }

    /// `text` assembled at `org`.
    fn assemble_at(org: u32, text: &str) -> Result<Vec<u8>, String> {
        use necroassembler::{assemble_str, source::NoFs};
        assemble_str(&format!(" org ${org:x}\n {text}\n"), "68000", &NoFs).map(|o| o.bytes).map_err(|e| e.render())
    }

    /// Every legal opcode, with extension words of 2, then of $00F0 (hex displacements, a
    /// negative index displacement, a long register list), then of $9800 (an An.l index with a
    /// zero displacement, a negative d16 and abs.W, A-bank MOVEM masks, reversed for -(An)),
    /// assembles back to the same words, except for the encodings the module's documentation
    /// lists.
    #[test]
    fn every_legal_opcode_assembles_back() {
        assembles_back(2);
        assembles_back(0x00F0);
        assembles_back(0x9800);
    }

    /// The text has a byte immediate (`#$xx`, two digits).
    fn byte_immediate(text: &str) -> bool {
        text.split("#$").skip(1).any(|s| s.len() >= 2 && !s[2..].starts_with(|c: char| c.is_ascii_hexdigit()))
    }

    fn assembles_back(ext: u16) {
        let mut wrong = vec![];
        for op in 0..=0xFFFFu16 {
            let words = [op, ext, ext, ext, ext];
            // at $10000, so that a negative PC-relative or branch displacement stays above 0
            let (text, len) = dis_at(0x10000, &words);
            if text.starts_with("dc.w") {
                continue;
            }
            // a short branch to an odd address
            if op >> 12 == 6 && op & 1 != 0 {
                continue;
            }
            // OR, SUB, CMP, AND, ADD #imm,Dn: the assembler uses the I or Q forms
            if matches!(op >> 12, 0x8 | 0x9 | 0xB | 0xC | 0xD)
                && op & 0x100 == 0
                && op & 0x3F == 0x3C
                && op & 0xC0 != 0xC0
            {
                continue;
            }
            // a bit number above 31 (the 68000 takes it modulo 32 or 8)
            if op & 0xFF00 == 0x0800 && ext > 31 {
                continue;
            }
            // a byte immediate's high byte, which the 68000 ignores (the text shows the low byte)
            if ext > 0xFF && byte_immediate(&text) {
                continue;
            }
            let bytes: Vec<u8> = words[..len as usize / 2].iter().flat_map(|w| w.to_be_bytes()).collect();
            match assemble_at(0x10000, &text) {
                Ok(b) if b == bytes => {}
                Ok(b) => wrong.push(format!("{op:04X} {text}: {b:02X?}")),
                Err(_) => wrong.push(format!("{op:04X} {text}: refused")),
            }
        }
        assert!(
            wrong.is_empty(),
            "{} opcodes: {:?}",
            wrong.len(),
            wrong.iter().map(|w| &w[..w.len().min(40)]).collect::<Vec<_>>()
        );
    }
}
