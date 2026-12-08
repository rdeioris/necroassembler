//! The 68000's instructions as programs of bus cycles and computations. Every program has
//! exactly one `Ir`, right before its last `Np`: the prefetch queue holds the next opcode in IRC
//! by then, and the last prefetch refills it.

use super::Op;

/// The program of the instruction whose opcode is `op`.
pub fn decode(op: u16) -> Vec<Op> {
    match op {
        // NOP: nothing but the prefetch of the next word.
        0x4E71 => vec![Op::Ir, Op::Np],
        // Line 1010 and line 1111 emulators: exceptions 10 and 11.
        0xA000..=0xAFFF => vec![Op::Do(|c| c.raise(10))],
        0xF000..=0xFFFF => vec![Op::Do(|c| c.raise(11))],
        _ => vec![Op::Do(|c| c.halted = Some(format!("{:04X} at {:06X} is not emulated yet", c.ird, c.ird_pc)))],
    }
}
