//! The 68000's instructions as programs of bus cycles and computations. Every program has
//! exactly one `Ir`, right before its last `Np`: the prefetch queue holds the next opcode in IRC
//! by then, and the last prefetch refills it.

use super::Op;

/// The program of the instruction whose opcode is `op`.
pub fn decode(op: u16) -> Vec<Op> {
    match op {
        // NOP: nothing but the prefetch of the next word.
        0x4E71 => vec![Op::Ir, Op::Np],
        _ => vec![Op::Do(|c| c.halted = Some(format!("{:04X} at {:06X} is not emulated yet", c.ird, c.ird_pc)))],
    }
}
