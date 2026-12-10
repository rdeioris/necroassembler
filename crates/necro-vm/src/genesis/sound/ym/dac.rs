//! The YM2612's output stage: the DAC channel (register $2A's 8-bit value, switched in by $2B bit
//! 7 in place of channel 6), the 9-bit output, the ladder distortion and the L/R pan.
//!
//! The chip has a single 9-bit DAC that it multiplexes over the six channels, each in turn (Sega's
//! Genesis Software Manual, sound chapter; Yamaha's OPN2 manual). Each channel's 14-bit output is
//! truncated to its top 9 bits ([`to_9bit`]); with the DAC switched on, channel 6's output is
//! the DAC register's value made signed and placed in the top 8 of the 14 bits,
//! `($2A − 128) << 6` ([`dac_sample`]).
//!
//! The ladder distortion: the DAC's 8 magnitude bits drive a resistor matrix of 256 levels and the
//! 9th, the sign, switches the matrix's references between the supply and ground (HardWareMan's die
//! reading, quoted by Eke, SpritesMind, "New Documentation: An authoritative reference on the
//! YM2612", p=19743, May 2013: "Analog value matrix is 8x32 (256 levels). 9th bit is a sign"), so
//! the step between −1 and 0 is not one level like the others: positive and negative outputs sit
//! apart by an offset ([`ladder`], [`YM_LADDER`] added to an output ≥ 0 and [`YM_LADDER_NEGATIVE`]
//! subtracted from one < 0). The offset is there for every channel's slot of the multiplex, a
//! silent one's included: "when you mute a channel, you still ear the distorted part at lower
//! volume" (Aly James, the same thread, p=19907, May 2013). That post puts a just-negative output
//! about 1/50 of a channel's full scale below silence (about 5 levels), but as a setting of his
//! emulator that "can be adjusted", not a measurement. Silence (an output of 0) sits at
//! +[`YM_LADDER`] and the mix takes it away, so −1 lands `1 + YM_LADDER + YM_LADDER_NEGATIVE`
//! levels below silence: 8 (about 1/32 of full scale), the size MAME 0.276 and BlastEm 1.0 agree
//! on (recorded, `timing.rs`), which is followed rather than Aly's setting.
//! In this model a silent channel adds only the constant offset, which the mix removes, so it is
//! not heard distorted unless its output dithers between 0 and −1 (which the two's-complement
//! negative half doesn't give), short of Aly's observation. ESTIMATE: whether a panned-off side
//! carries the offset of the channel's sign (MAME's doesn't, as here; BlastEm's does).
//!
//! Each channel goes to the left and right outputs by $B4 bits 7 (L) and 6 (R); a side a channel
//! is panned off gives the multiplex's silent value there (an output of 0, with its ladder offset)
//! ([`mix`]). The six are summed per side, and the silence of six channels (six offsets) is taken
//! away, as the output's coupling capacitor takes the constant away: silence is 0.

use crate::genesis::timing::{YM_LADDER, YM_LADDER_NEGATIVE};

/// Channel 6's output while the DAC is on: register $2A as a signed 8-bit value in the top 8 of
/// the 14 bits.
pub fn dac_sample(value: u8) -> i16 {
    (value as i16 - 128) << 6
}

/// A channel's 14-bit output truncated to the DAC's 9 bits (−256 to 255).
pub fn to_9bit(out: i16) -> i16 {
    out >> 5
}

/// A 9-bit output as the DAC produces it: [`YM_LADDER`] added if it is ≥ 0,
/// [`YM_LADDER_NEGATIVE`] taken away if not.
pub fn ladder(v: i16) -> i32 {
    if v >= 0 {
        v as i32 + YM_LADDER
    } else {
        v as i32 - YM_LADDER_NEGATIVE
    }
}

/// The left and right outputs, in 9-bit DAC levels, of the six channels' 14-bit outputs `out`,
/// each panned by its $B4 bits 7-6 `pan` (bit 1 left, bit 0 right): each channel through the ladder
/// on a side it is panned to, the silent value on a side it isn't, summed, the six channels'
/// silence taken away.
pub fn mix(out: [i16; 6], pan: [u8; 6]) -> (i32, i32) {
    let silent = ladder(0);
    let (mut l, mut r) = (0, 0);
    for ch in 0..6 {
        let v = ladder(to_9bit(out[ch]));
        l += if pan[ch] & 2 != 0 { v } else { silent };
        r += if pan[ch] & 1 != 0 { v } else { silent };
    }
    (l - 6 * silent, r - 6 * silent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dac_value_is_signed_and_in_the_top_8_bits() {
        assert_eq!(dac_sample(0x80), 0);
        assert_eq!(dac_sample(0xFF), 127 << 6);
        assert_eq!(dac_sample(0x00), -128 << 6);
        assert_eq!(to_9bit(dac_sample(0x81)), 2, "one DAC step is two 9-bit levels");
        assert_eq!(to_9bit(dac_sample(0x00)), -256);
    }

    #[test]
    fn nine_bits_truncate_and_the_ladder_parts_the_signs() {
        assert_eq!(to_9bit(8191), 255);
        assert_eq!(to_9bit(-8192), -256);
        assert_eq!(to_9bit(31), 0);
        assert_eq!(to_9bit(-1), -1, "a flooring truncation");
        assert_eq!(ladder(0), YM_LADDER);
        assert_eq!(ladder(-1), -1 - YM_LADDER_NEGATIVE);
        assert_eq!(ladder(0) - ladder(-1), 8, "the step across zero: 8 levels, MAME's and BlastEm's");
        assert_eq!(ladder(5) - ladder(4), 1);
        assert_eq!(ladder(-4) - ladder(-5), 1);
        // the recordings' DAC squares (tools/vm/compare.py --wav, sound_levels.s): $7F-$80 is 4.5
        // times $80-$81, and $00-$FF is (510 + 7) / 2 times it
        let step = |a: u8, b: u8| ladder(to_9bit(dac_sample(b))) - ladder(to_9bit(dac_sample(a)));
        assert_eq!((step(0x7F, 0x80), step(0x80, 0x81), step(0x7E, 0x7F)), (9, 2, 2));
        assert_eq!(step(0x00, 0xFF), 517);
    }

    #[test]
    fn silence_is_zero_and_pan_masks_a_side() {
        assert_eq!(mix([0; 6], [3; 6]), (0, 0));
        assert_eq!(mix([0; 6], [0; 6]), (0, 0));
        let out = [8191, 0, 0, 0, 0, -8192];
        assert_eq!(mix(out, [2, 3, 3, 3, 3, 1]), (255, -256 - YM_LADDER - YM_LADDER_NEGATIVE));
        assert_eq!(mix(out, [0; 6]), (0, 0), "panned off: nothing but the silence");
    }
}
