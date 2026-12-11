//! The 68000's instructions as programs of bus cycles and computations. Every program has
//! exactly one `Ir`, right before its last `Np`: the prefetch queue holds the next opcode in IRC
//! by then, and the last prefetch refills it. A computation that needs the instruction's own
//! fields (a register number, MOVEQ's data) reads them from `M68k::opcode`, not from IRD, which
//! holds the next opcode once `Ir` has run.

/// `[f::<A.., 0>, f::<A.., 1>, f::<A.., 2>]`: a computation's three sizes, as a `PerSize`.
macro_rules! per_size {
    ($f:ident, $($a:expr),+) => {
        [$f::<$($a,)+ 0>, $f::<$($a,)+ 1>, $f::<$($a,)+ 2>]
    };
}

pub mod arith;
pub mod bcd;
pub mod flow;
pub mod logic;
pub mod moves;
pub mod muldiv;
pub mod shift;

use super::ea::Size;
use super::exceptions::{ILLEGAL, PRIVILEGE};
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
        _ => flow::decode(op)
            .or_else(|| moves::decode(op))
            .or_else(|| arith::decode(op))
            .or_else(|| logic::decode(op))
            .or_else(|| shift::decode(op))
            .or_else(|| muldiv::decode(op))
            .or_else(|| bcd::decode(op))
            // every other opcode (ILLEGAL, 4AFC, among them) is an illegal instruction
            .unwrap_or_else(|| vec![Op::Do(|c| c.raise(ILLEGAL))]),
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

/// A computation per operand size (byte, word, long), indexed by `Size as usize`.
pub type PerSize = [fn(&mut M68k); 3];

/// A privileged instruction in user mode raises a privilege violation (vector 8) before anything.
pub fn privileged(ops: &mut Vec<Op>) {
    ops.push(Op::Do(|c| {
        if !c.supervisor() {
            c.raise(PRIVILEGE);
        }
    }));
}

/// The end of an instruction that changes SR: the prefetch queue is refilled from the next
/// instruction's address, under the new SR's function codes.
pub fn refill(ops: &mut Vec<Op>) {
    ops.extend([Op::Do(|c| c.pc = c.pc.wrapping_sub(2)), Op::Np, Op::Ir, Op::Np]);
}

/// Whether condition `cc` (an opcode's 4-bit condition field: Scc, Bcc, DBcc) holds on SR's
/// flags: T, F, HI, LS, CC, CS, NE, EQ, VC, VS, PL, MI, GE, LT, GT, LE.
pub fn condition(c: &M68k, cc: u16) -> bool {
    let f = |b: u16| c.sr & b != 0;
    let (n, z, v, cy) = (f(N), f(Z), f(V), f(C));
    match cc & 0xF {
        0 => true,
        1 => false,
        2 => !cy && !z,
        3 => cy || z,
        4 => !cy,
        5 => cy,
        6 => !z,
        7 => z,
        8 => !v,
        9 => v,
        10 => !n,
        11 => n,
        12 => n == v,
        13 => n != v,
        14 => !z && n == v,
        _ => z || n != v,
    }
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
pub const FLAGS_LOGIC: PerSize = [logic::<0>, logic::<1>, logic::<2>];
