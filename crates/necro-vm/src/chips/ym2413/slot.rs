//! One operator slot of the YM2413: its state, which the pipeline steps one slot at a time, and
//! its phase generator.
//!
//! The YM2413's behaviour here is written from Yamaha's YM2413 application manual and Wouter
//! Vermaelen's measurements of a real chip (SMS Power, "YM2413 Reverse Engineering Notes",
//! 2015-2018; their text and data in github.com/andete/ym2413, results/), cited by date.
//!
//! # Phase
//!
//! The phase is a 19-bit counter, 10 integer bits (the position in the 1024-step sine) above 9
//! fractional ones (2015-03-16: "Phase-counter is a 10.9-fixed-point counter"; the die has 18
//! chains of 19 flip-flops for it). Each sample it advances by
//!
//! `step = (((2·F + pm) × ML[MULTI]) << block) >> 2`
//!
//! with F the channel's 9-bit F-number, the block 3 bits, [`ML`] the application manual's multiple
//! table doubled (½, 1, 2, ..., 10, 10, 12, 12, 15, 15 as 1, 2, 4, ..., 30) and `pm` the vibrato's
//! offset, 0 without vibrato, when the formula is the 2015-03-16 note's `((F × ML) << block) >> 1`
//! (2015-12-01 adds the vibrato). The step can take 20 bits; its top bit falls off the 19-bit
//! counter, which wraps.
//!
//! The vibrato ([`pm_offset`]) takes its row from the F-number's top 3 bits and its column from
//! the LFO's position, which advances every 1024 samples through 8 columns (6.1 Hz at 3.58 MHz,
//! where the manual says 6.4): the third column is the F-number's top 3 bits, the second and
//! fourth half of it, the first and fifth 0, the last three the first three negated (2015-12-01:
//! the row for 7 measured as 0, 3, 7, 3, 0, −3, −7, −3, about 14 cents).

use crate::{Reader, Writer};

/// Bits of the phase counter.
pub const PHASE_BITS: u32 = 19;
const PHASE_MASK: u32 = (1 << PHASE_BITS) - 1;

/// The multiple of MULTI 0-15, doubled: the manual's ½, 1, 2, ..., 10, 10, 12, 12, 15, 15 × 2.
pub const ML: [u32; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];

/// The vibrato's offset to `2·F` for a 9-bit F-number at the LFO's position `step` (0-7).
pub fn pm_offset(fnum: u16, step: u8) -> i32 {
    let row = (fnum >> 6 & 7) as i32;
    let v = match step & 3 {
        0 => 0,
        2 => row,
        _ => row >> 1,
    };
    if step & 4 != 0 {
        -v
    } else {
        v
    }
}

/// The phase step per sample of a 9-bit F-number at a block, with MULTI `mul` and the vibrato's
/// offset `pm` (0 without vibrato).
pub fn phase_increment(fnum: u16, block: u8, mul: u8, pm: i32) -> u32 {
    let f = 2 * (fnum & 0x1FF) as i32 + pm;
    (((f.max(0) as u32 * ML[(mul & 15) as usize]) << (block & 7)) >> 2) & PHASE_MASK
}

/// An operator slot's state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// The 19-bit phase counter: 10.9 fixed point.
    pub phase: u32,
}

impl Slot {
    /// Advance the phase by one sample's step.
    pub fn step_phase(&mut self, inc: u32) {
        self.phase = (self.phase + inc) & PHASE_MASK;
    }

    /// The phase's integer part: the position in the 1024-step sine.
    pub fn phase10(&self) -> u32 {
        self.phase >> 9
    }

    pub fn save(&self, w: &mut Writer) {
        w.u32(self.phase);
    }

    pub fn restore(&mut self, r: &mut Reader) {
        self.phase = r.u32();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_double_with_each_block_and_follow_the_multiple() {
        // 2015-03-16's table: MULTI 0 (½), F-number 256: $80 at block 0, doubling to $4000 at 7
        for block in 0..8 {
            assert_eq!(phase_increment(256, block, 0, 0), 0x80 << block, "block {block}");
        }
        // block 7: MULTI 1 is $8000, 2 $10000, 3 $18000, ... 8 $40000 (two samples a period)
        for (mul, step) in [(1, 0x8000), (2, 0x10000), (3, 0x18000), (4, 0x20000), (7, 0x38000), (8, 0x40000)] {
            assert_eq!(phase_increment(256, 7, mul, 0), step, "MULTI {mul}");
        }
        // the 20-bit step of the top note at MULTI 15, $EF880, loses its top bit
        assert_eq!(phase_increment(511, 7, 15, 0), 0x6F880);
    }

    #[test]
    fn small_steps_lose_the_shifted_out_bit() {
        // MULTI 0 at block 0: F-number 1 doesn't move, 2 and 3 both step by 1, 4 by 2
        assert_eq!([0, 1, 2, 3, 4, 8].map(|f| phase_increment(f, 0, 0, 0)), [0, 0, 1, 1, 2, 4]);
        // block 1 or MULTI 1 keeps it: 3 steps by 3, so an entry lasts 512 / 3 samples
        assert_eq!(phase_increment(3, 1, 0, 0), 3);
        assert_eq!(phase_increment(3, 0, 1, 0), 3);
        assert_eq!(phase_increment(3, 1, 1, 0), 6);
    }

    #[test]
    fn the_multiples_are_the_manuals_table() {
        // ½, 1, 2, ..., 9, 10, 10, 12, 12, 15, 15 in units of MULTI 1
        let x2 = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];
        for mul in 0..16 {
            assert_eq!(phase_increment(0x100, 4, mul, 0), (0x100 << 4) * x2[mul as usize] / 2, "MULTI {mul}");
        }
    }

    #[test]
    fn vibrato_moves_2f_by_the_rows_of_the_f_numbers_top_bits() {
        assert_eq!((0..8).map(|s| pm_offset(0x1C0, s)).collect::<Vec<_>>(), [0, 3, 7, 3, 0, -3, -7, -3]);
        assert_eq!((0..8).map(|s| pm_offset(0x0C0, s)).collect::<Vec<_>>(), [0, 1, 3, 1, 0, -1, -3, -1]);
        assert_eq!((0..8).map(|s| pm_offset(0x040, s)).collect::<Vec<_>>(), [0, 0, 1, 0, 0, 0, -1, 0]);
        assert!((0..8).all(|s| pm_offset(0x03F, s) == 0), "below $40 there's none");
        // 2015-12-01's example: F-number $1C0, block 6, MULTI 1 steps 28672 and 28896 at the peak,
        // 1.0078: about 14 cents
        assert_eq!(phase_increment(0x1C0, 6, 1, 0), 28672);
        assert_eq!(phase_increment(0x1C0, 6, 1, pm_offset(0x1C0, 2)), 28896);
        assert_eq!(phase_increment(0x1C0, 6, 1, pm_offset(0x1C0, 6)), 28448);
        assert_eq!(phase_increment(0x1C0, 6, 1, pm_offset(0x1C0, 1)), 28768);
    }

    #[test]
    fn the_phase_wraps_at_19_bits() {
        let mut s = Slot { phase: 0x7FFF0 };
        s.step_phase(0x20);
        assert_eq!(s.phase, 0x10);
        s.step_phase(0x6F880);
        assert_eq!(s.phase10(), 0x6F890 >> 9);
    }
}
