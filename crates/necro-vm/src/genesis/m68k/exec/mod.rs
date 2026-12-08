//! The 68000's instructions as programs of bus cycles and computations. Every program has
//! exactly one `Ir`, right before its last `Np`: the prefetch queue holds the next opcode in IRC
//! by then, and the last prefetch refills it. A computation that needs the instruction's own
//! fields (a register number, MOVEQ's data) reads them from `M68k::opcode`, not from IRD, which
//! holds the next opcode once `Ir` has run.

pub mod arith;
pub mod moves;

use super::ea::Size;
use super::{M68k, Op};

/// SR's condition codes.
pub const X: u16 = 0x10;
pub const N: u16 = 0x08;
pub const Z: u16 = 0x04;
pub const V: u16 = 0x02;
pub const C: u16 = 0x01;

/// The program of the instruction whose opcode is `op`.
pub fn decode(op: u16) -> Vec<Op> {
    match op {
        // NOP: nothing but the prefetch of the next word.
        0x4E71 => vec![Op::Ir, Op::Np],
        // Line 1010 and line 1111 emulators: exceptions 10 and 11.
        0xA000..=0xAFFF => vec![Op::Do(|c| c.raise(10))],
        0xF000..=0xFFFF => vec![Op::Do(|c| c.raise(11))],
        _ => moves::decode(op).or_else(|| arith::decode(op)).unwrap_or_else(|| {
            vec![Op::Do(|c| c.halted = Some(format!("{:04X} at {:06X} is not emulated yet", opcode(c), c.ird_pc)))]
        }),
    }
}

/// The opcode of the instruction running, for its computations.
pub fn opcode(c: &M68k) -> u16 {
    c.opcode().expect("an instruction's program")
}

/// The register in bits 11-9 of the opcode.
pub fn reg_x(c: &M68k) -> usize {
    (opcode(c) >> 9 & 7) as usize
}

/// The register in bits 2-0 of the opcode.
pub fn reg_y(c: &M68k) -> usize {
    (opcode(c) & 7) as usize
}

/// N and Z from `v` at `size`, V and C cleared, X kept: the flags of a move or a logic operation.
pub fn set_logic(c: &mut M68k, v: u32, size: Size) {
    let v = v & size.mask();
    let mut sr = c.sr & !(N | Z | V | C);
    if v & size.msb() != 0 {
        sr |= N;
    }
    if v == 0 {
        sr |= Z;
    }
    c.sr = sr;
}

fn logic<const S: u8>(c: &mut M68k) {
    let size = [Size::B, Size::W, Size::L][S as usize];
    set_logic(c, c.t.data, size);
}

/// `set_logic` on `t.data`, by size.
pub const FLAGS_LOGIC: [fn(&mut M68k); 3] = [logic::<0>, logic::<1>, logic::<2>];
