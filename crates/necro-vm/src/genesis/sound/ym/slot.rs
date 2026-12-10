//! One operator slot of the YM2612's pipeline: its state, which the pipeline steps one slot at a
//! time, and the phase generator.
//!
//! The phase is a 20-bit accumulator; its top 10 bits address the sine. Each sample it advances by
//! the increment, built as Yamaha's OPN manual describes it from the F-number (11 bits), the block
//! (3 bits), the detune and the multiple:
//!
//! 1. `(F << block) >> 1`: 17 bits.
//! 2. The detune from [`DETUNE`] by DT bits 1-0 and the key code of block and F-number
//!    ([`key_code`]), added if DT bit 2 is clear and subtracted if it is set. The sum wraps at 17
//!    bits: a negative detune on a low note (where the detune is larger than step 1's value)
//!    wraps it to a very high pitch, as the public hardware tests (Nemesis's on SpritesMind) found.
//! 3. × MUL ($30 bits 3-0), where MUL 0 is ½: 20 bits, wrapping.
//!
//! PM moves the F-number (by [`Lfo::pm`](super::lfo::Lfo::pm)) before step 1; the key code comes
//! from the F-number as written.
//!
//! ESTIMATE (the documentation is silent; Task 14 settles them by recording): the 17-bit wrap of
//! step 2 (its width is the hardware tests', not a manual's), that a PM'd F-number keeps a 12th
//! bit into step 1 rather than wrapping at 11 (so at block 7 near the top a positive PM can reach
//! the 17-bit wrap), and that the detune's key code ignores PM.

use super::tables::{key_code, DETUNE};

/// Bits of the phase accumulator.
pub const PHASE_BITS: u32 = 20;
const PHASE_MASK: u32 = (1 << PHASE_BITS) - 1;

/// An operator slot's state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// The 20-bit phase accumulator.
    pub phase: u32,
}

impl Slot {
    /// Advance the phase by one sample's increment.
    pub fn step_phase(&mut self, inc: u32) {
        self.phase = (self.phase + inc) & PHASE_MASK;
    }
}

/// The phase increment per sample of an 11-bit F-number at a block, with detune `dt` ($30 bits
/// 6-4), multiple `mul` ($30 bits 3-0) and the LFO's PM offset `pm` to the F-number.
pub fn phase_increment(fnum: u16, block: u8, dt: u8, mul: u8, pm: i16) -> u32 {
    let f = (fnum as i32 + pm as i32) as u32 & 0xFFF;
    let base = (f << (block & 7)) >> 1;
    let d = DETUNE[(dt & 3) as usize][key_code(block, fnum) as usize] as u32;
    let detuned = if dt & 4 != 0 { base.wrapping_sub(d) } else { base + d } & 0x1FFFF;
    let mul = (mul & 15) as u32;
    (if mul == 0 { detuned >> 1 } else { detuned * mul }) & PHASE_MASK
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: (u16, u8) = (1081, 4);

    #[test]
    fn a4_advances_by_8648_a_sample() {
        assert_eq!(phase_increment(A4.0, A4.1, 0, 1, 0), 8648);
        // 8648 / 2^20 of a turn at 53,267 Hz is 439.3 Hz
        let hz = 8648.0 * 53267.0 / (1u32 << 20) as f64;
        assert!((hz - 440.0).abs() < 1.0, "{hz}");
    }

    #[test]
    fn detune_adds_or_subtracts_by_its_sign_bit() {
        // A4's key code is 18: detunes 3, 6 and 9
        assert_eq!(phase_increment(A4.0, A4.1, 1, 1, 0), 8648 + 3);
        assert_eq!(phase_increment(A4.0, A4.1, 2, 1, 0), 8648 + 6);
        assert_eq!(phase_increment(A4.0, A4.1, 3, 1, 0), 8648 + 9);
        assert_eq!(phase_increment(A4.0, A4.1, 4, 1, 0), 8648, "-0");
        assert_eq!(phase_increment(A4.0, A4.1, 5, 1, 0), 8648 - 3);
        assert_eq!(phase_increment(A4.0, A4.1, 6, 1, 0), 8648 - 6);
        assert_eq!(phase_increment(A4.0, A4.1, 7, 1, 0), 8648 - 9);
        // the detune is added before the multiple
        assert_eq!(phase_increment(A4.0, A4.1, 3, 2, 0), (8648 + 9) * 2);
    }

    #[test]
    fn a_negative_detune_below_the_lowest_note_wraps_at_17_bits() {
        // F-number 1 at block 0 is 0 after the shift; key code 0's DT 3 is 2
        assert_eq!(phase_increment(1, 0, 7, 1, 0), 0x1FFFE);
        assert_eq!(phase_increment(1, 0, 7, 0, 0), 0xFFFF);
        // the 20-bit product of a wrapped value wraps too
        assert_eq!(phase_increment(1, 0, 7, 15, 0), 0x1FFFE * 15 & 0xFFFFF);
    }

    #[test]
    fn mul_0_is_a_half_and_15_the_most() {
        assert_eq!(phase_increment(A4.0, A4.1, 0, 0, 0), 4324);
        assert_eq!(phase_increment(A4.0, A4.1, 0, 15, 0), 8648 * 15);
        // the top note at MUL 15 fills the 20 bits
        assert_eq!(phase_increment(0x7FF, 7, 0, 15, 0), (0x7FF << 6) * 15 & 0xFFFFF);
    }

    #[test]
    fn pm_moves_the_fnum_but_not_the_key_code() {
        assert_eq!(phase_increment(A4.0, A4.1, 0, 1, 10), (1091 << 4) >> 1);
        assert_eq!(phase_increment(A4.0, A4.1, 0, 1, -10), (1071 << 4) >> 1);
        // key code 18 still: detune 9
        assert_eq!(phase_increment(A4.0, A4.1, 3, 1, -10), ((1071 << 4) >> 1) + 9);
    }

    #[test]
    fn the_phase_wraps_at_20_bits() {
        let mut s = Slot { phase: 0xFFFF0 };
        s.step_phase(0x20);
        assert_eq!(s.phase, 0x10);
    }
}
