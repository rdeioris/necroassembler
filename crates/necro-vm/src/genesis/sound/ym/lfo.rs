//! The YM2612's LFO: register $22 (bit 3 enables it, bits 2-0 pick one of eight rates), a 7-bit
//! counter stepped every [`LFO_PERIODS`]`[rate]` samples, and the two outputs taken from it.
//!
//! - AM: a triangle over the counter's 128 steps, from 126 attenuation units (0.09375 dB) at
//!   counter 0 down to 0 and back, scaled by the channel's AMS ($B4 bits 5-4) to the OPN manual's
//!   depths: 0, 1.4, 5.9 and 11.8 dB (shifts of 8, 3, 1 and 0: 0, 15, 63 and 126 units at the
//!   peak).
//! - PM: the counter's top 5 bits are 32 steps of a triangle, a quarter wave of 8 steps rising,
//!   8 falling, then the same negated. The offset is applied to F-number bits 10-4 (the low four
//!   don't take part): `(F >> 4) × depth × [0, 0, 2, 3, 4, 4, 5, 6][q] / 6 / 256` for quarter-wave
//!   step `q` (0-7), where the depth at the peak is the OPN manual's for the channel's FMS ($B4
//!   bits 2-0): 0, 3.4, 6.7, 10, 14, 20, 40 and 80 cents, as `round(4096 × (2^(cents/1200) − 1))`
//!   ([`PM_DEPTH`]), but FMS 7's as recorded (192, 3/4 of bits 10-4: 79.4 cents).
//!
//! The rates' periods (108, 77, 71, 67, 62, 44, 8 and 5 samples a step, 3.85 Hz to 83.2 Hz for the
//! whole wave at 53,267 Hz) are the documented ones.
//!
//! The documentation gives only the depths and frequencies; the rest is as MAME 0.276 and BlastEm
//! 1.0 play it (tests/vm/genesis/sound_levels.s recorded with tools/vm/compare.py --wav; the
//! numbers are in `timing.rs`): the PM steps' shape at FMS 7 for F-numbers 1024 and 2047, and the
//! AM triangle starting at its peak, so an AM-on operator is attenuated by its AMS's full depth
//! while the LFO has never run.
//! ESTIMATE: a disabled LFO resets its counter (and the samples towards the next step) to 0 and
//! holds it there, so PM is 0 and AM at its peak while it is off. Both references play a disable
//! mid-tremolo so, but Eke, relaying Nemesis's hardware tests (SpritesMind p=9175, 2009), has the
//! counter held where it stopped and reset only when enabled again; the references are followed.
//! Also ESTIMATE: the PM shape at FMS 1-6 and at other F-numbers (scaled in proportion here).

use crate::{Reader, Writer};

/// Samples per step of the LFO's counter, by rate ($22 bits 2-0).
pub const LFO_PERIODS: [u8; 8] = [108, 77, 71, 67, 62, 44, 8, 5];

/// The PM depth at the peak of the wave by FMS, in 1/4096ths of the F-number: the OPN manual's
/// depths in cents, `round(4096 × (2^(cents/1200) − 1))`, but FMS 7's as MAME 0.276 and BlastEm
/// 1.0 play it (192, not 194: `timing.rs`).
pub const PM_DEPTH: [u16; 8] = [0, 8, 16, 24, 33, 48, 96, 192];

/// The PM quarter wave's eight steps, in sixths of the depth at its peak (recorded, see the
/// module doc).
const PM_SHAPE: [u32; 8] = [0, 0, 2, 3, 4, 4, 5, 6];

/// The AM shift by AMS: depths 0, 1.4, 5.9 and 11.8 dB.
const AM_SHIFT: [u8; 4] = [8, 3, 1, 0];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lfo {
    /// The 7-bit counter.
    pub counter: u8,
    /// Samples counted towards the next step.
    div: u8,
}

impl Lfo {
    /// The end of a sample, with $22's value.
    pub fn sample(&mut self, reg22: u8) {
        if reg22 & 8 == 0 {
            self.counter = 0;
            self.div = 0;
            return;
        }
        self.div += 1;
        if self.div >= LFO_PERIODS[(reg22 & 7) as usize] {
            self.div = 0;
            self.counter = (self.counter + 1) & 0x7F;
        }
    }

    /// The AM attenuation (in 10-bit envelope units) for a channel's AMS (0-3).
    pub fn am(&self, ams: u8) -> u16 {
        let t = self.counter & 0x3F;
        let tri = if self.counter & 0x40 != 0 { t } else { 0x3F - t };
        (tri as u16) << 1 >> AM_SHIFT[(ams & 3) as usize]
    }

    /// The PM offset to add to an 11-bit F-number for a channel's FMS (0-7).
    pub fn pm(&self, fnum: u16, fms: u8) -> i16 {
        let step = self.counter >> 2;
        let q = if step & 8 != 0 { 7 - (step & 7) } else { step & 7 };
        let top = (fnum >> 4 & 0x7F) as u32;
        let v = (top * PM_DEPTH[(fms & 7) as usize] as u32 * PM_SHAPE[q as usize] / 6 >> 8) as i16;
        if step & 0x10 != 0 {
            -v
        } else {
            v
        }
    }

    pub fn save(&self, w: &mut Writer) {
        w.u8(self.counter);
        w.u8(self.div);
    }

    pub fn restore(&mut self, r: &mut Reader) {
        self.counter = r.u8();
        self.div = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pm_depths_follow_the_documented_cents() {
        for (d, cents) in PM_DEPTH.iter().zip([0.0, 3.4, 6.7, 10.0, 14.0, 20.0, 40.0]) {
            assert_eq!(*d, (4096.0 * ((cents / 1200.0f64).exp2() - 1.0)).round() as u16);
        }
        // FMS 7's as recorded: 3/4 of F-number bits 10-4 at the peak, 79.4 cents (80 documented)
        assert_eq!(PM_DEPTH[7], 192);
    }

    #[test]
    fn each_rate_steps_the_counter_at_its_documented_period() {
        for rate in 0..8u8 {
            let mut l = Lfo::default();
            let reg = 8 | rate;
            let period = LFO_PERIODS[rate as usize] as u32;
            // from enabling: the first step comes a full period later, and so does each after it
            let mut last = 0;
            for n in 1..=period * 4 {
                l.sample(reg);
                if l.counter != last {
                    assert_eq!(n % period, 0, "rate {rate}: a step at sample {n}");
                    last = l.counter;
                }
            }
            assert_eq!(l.counter, 4, "rate {rate}");
        }
        assert_eq!(LFO_PERIODS, [108, 77, 71, 67, 62, 44, 8, 5]);
        // the counter is 7 bits
        let mut l = Lfo { counter: 0x7F, div: 4 };
        l.sample(8 | 7);
        assert_eq!(l.counter, 0);
    }

    #[test]
    fn a_disabled_lfo_holds_at_0() {
        let mut l = Lfo::default();
        for _ in 0..500 {
            l.sample(8 | 7);
        }
        assert_ne!(l.counter, 0);
        l.sample(7);
        assert_eq!(l, Lfo::default());
        // held at 0, the AM triangle's peak: an AM-on operator is attenuated by AMS's full depth
        assert_eq!((l.am(3), l.pm(0x7FF, 7)), (126, 0));
    }

    #[test]
    fn am_is_a_triangle_scaled_by_ams() {
        let at = |counter| Lfo { counter, div: 0 };
        // starting at its peak and falling (MAME 0.276 and BlastEm 1.0, recorded: timing.rs)
        assert_eq!(at(0).am(3), 126);
        assert_eq!(at(1).am(3), 124);
        assert_eq!(at(0x3F).am(3), 0);
        assert_eq!(at(0x40).am(3), 0);
        assert_eq!(at(0x41).am(3), 2);
        assert_eq!(at(0x7F).am(3), 126);
        // the documented depths at the peak: 0, 1.4, 5.9, 11.8 dB
        assert_eq!([0, 1, 2, 3].map(|ams| at(0).am(ams)), [0, 15, 63, 126]);
    }

    #[test]
    fn pm_at_fms_7_on_a_high_fnum() {
        let at = |counter| Lfo { counter, div: 0 };
        // F-number 2047: bits 10-4 are 127; the peak is 127 × 192 / 256 = 95 (79 cents)
        assert_eq!(at(0).pm(0x7FF, 7), 0);
        assert_eq!(at(7 << 2).pm(0x7FF, 7), 95, "the quarter wave's peak");
        assert_eq!(at(8 << 2).pm(0x7FF, 7), 95);
        assert_eq!(at(15 << 2).pm(0x7FF, 7), 0);
        assert_eq!(at(23 << 2).pm(0x7FF, 7), -95, "the negative half");
        let cents = 1200.0 * ((2047.0 + 95.0) / 2047.0f64).log2();
        assert!((cents - 80.0).abs() < 2.0, "{cents} cents");
        // the counter's low two bits don't move PM
        assert_eq!(at(7 << 2 | 3).pm(0x7FF, 7), 95);
        // only bits 10-4 count
        assert_eq!(at(7 << 2).pm(0x00F, 7), 0);
        assert_eq!(at(7 << 2).pm(0x7F0, 7), 95);
        // the quarter wave's steps as MAME 0.276 and BlastEm 1.0 play them (sound_levels.s,
        // timing.rs): 0, 0, 2, 3, 4, 4, 5 and 6 sixths of the peak; F-number 1024 moves by 0, 0,
        // 16, 24, 32, 32, 40, 48 and F-number 2047 by 0, 0, 31, 47, 63, 63, 79, 95
        let steps = |f| (0..8u8).map(|q| at(q << 2).pm(f, 7)).collect::<Vec<_>>();
        assert_eq!(steps(0x400), [0, 0, 16, 24, 32, 32, 40, 48]);
        assert_eq!(steps(0x7FF), [0, 0, 31, 47, 63, 63, 79, 95]);
        // and falling back
        assert_eq!((8..16u8).map(|q| at(q << 2).pm(0x400, 7)).collect::<Vec<_>>(), [48, 40, 32, 32, 24, 16, 0, 0]);
        // smaller depths
        assert_eq!(at(7 << 2).pm(0x7FF, 1), 3);
        assert_eq!(at(7 << 2).pm(0x7FF, 0), 0);
    }
}
