//! SPU-ADPCM: sound RAM holds samples in 16-byte blocks of 28 4-bit samples. Byte 0 is the
//! shift (bits 0-3; 13-15 act as 9) and the filter (bits 4-6; 5-7 act as 4), byte 1 the flags
//! (bit 0 loop end, bit 1 repeat, bit 2 loop start), bytes 2-15 the samples, low nibble first.
//! A sample is the nibble, sign-extended into the top of 16 bits and shifted right, plus the two
//! previous samples weighted by the filter's pair /64 (psx-spx, XA-ADPCM), clamped to 16 bits.
//! The interpolation between decoded samples is psx-spx's 4-point Gaussian (table in gauss.rs).

use super::gauss::GAUSS;

/// Block flag: this is the last block of the loop or sample.
pub const FLAG_END: u8 = 1;
/// Block flag: at the end, jump back to the repeat address (otherwise the voice is silenced).
pub const FLAG_REPEAT: u8 = 2;
/// Block flag: this block starts a loop (its address becomes the repeat address).
pub const FLAG_START: u8 = 4;

const POS: [i32; 5] = [0, 60, 115, 98, 122];
const NEG: [i32; 5] = [0, 0, -52, -55, -60];

/// Decodes a block's 28 samples. `hist` is [previous, the one before], updated for the next block.
pub fn decode_block(block: &[u8; 16], hist: &mut [i16; 2]) -> [i16; 28] {
    let shift = match block[0] & 15 {
        s @ 0..=12 => s as u32,
        _ => 9,
    };
    let f = ((block[0] >> 4) & 7).min(4) as usize;
    let mut out = [0i16; 28];
    for (k, o) in out.iter_mut().enumerate() {
        let nib = (block[2 + k / 2] >> (4 * (k % 2))) & 15;
        let raw = ((nib as i16) << 12) as i32 >> shift;
        let v = raw + ((hist[0] as i32 * POS[f] + hist[1] as i32 * NEG[f] + 32) >> 6);
        let v = v.clamp(-0x8000, 0x7FFF) as i16;
        hist[1] = hist[0];
        hist[0] = v;
        *o = v;
    }
    out
}

/// psx-spx's 4-point Gaussian interpolation: `s` = oldest, older, old, new; `i` = pitch counter
/// bits 4-11.
pub fn interpolate(s: [i16; 4], i: u8) -> i16 {
    let i = i as usize;
    let mut out = (GAUSS[0xFF - i] as i32 * s[0] as i32) >> 15;
    out += (GAUSS[0x1FF - i] as i32 * s[1] as i32) >> 15;
    out += (GAUSS[0x100 + i] as i32 * s[2] as i32) >> 15;
    out += (GAUSS[i] as i32 * s[3] as i32) >> 15;
    out.clamp(-0x8000, 0x7FFF) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(shift_filter: u8, nibbles: &[u8]) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0] = shift_filter;
        for (k, n) in nibbles.iter().enumerate() {
            b[2 + k / 2] |= (n & 15) << (4 * (k % 2));
        }
        b
    }

    #[test]
    fn filter_0_is_the_nibble_shifted() {
        let mut h = [0, 0];
        let s = decode_block(&block(0x00, &[7, 8, 1]), &mut h); // shift 0
        assert_eq!(&s[..3], &[0x7000, -0x8000, 0x1000]);
        let s = decode_block(&block(0x04, &[7]), &mut [0, 0]); // shift 4
        assert_eq!(s[0], 0x0700);
    }

    #[test]
    fn shifts_13_to_15_act_as_9() {
        let a = decode_block(&block(0x09, &[7]), &mut [0, 0]);
        for sh in 13..=15 {
            assert_eq!(decode_block(&block(sh, &[7]), &mut [0, 0])[0], a[0], "shift {sh}");
        }
    }

    #[test]
    fn filters_use_the_two_previous_samples() {
        // filter 1: s + old*60/64 ; old = 1000, nibble 0
        let mut h = [1000, 0];
        assert_eq!(decode_block(&block(0x1C, &[0]), &mut h)[0], ((1000 * 60 + 32) >> 6) as i16);
        // filter 2: old*115 + older*-52
        let mut h = [1000, 500];
        assert_eq!(decode_block(&block(0x2C, &[0]), &mut h)[0], ((1000 * 115 - 500 * 52 + 32) >> 6) as i16);
        // the history carries on: after a block, hist = [last, one before]
        let mut h = [0, 0];
        let s = decode_block(&block(0x00, &[1, 2]), &mut h);
        assert_eq!(h, [s[27], s[26]]);
    }

    #[test]
    fn the_result_is_clamped() {
        let mut h = [0x7FFF, 0];
        assert_eq!(decode_block(&block(0x40, &[7]), &mut h)[0], 0x7FFF); // filter 4: 122/64
    }

    #[test]
    fn interpolation_at_0_is_close_to_the_old_sample() {
        // at i = 0 the weights are g[FF], g[1FF], g[100], g[0]: almost all on `old`
        let v = interpolate([0, 0, 0x4000, 0], 0);
        assert_eq!(v, ((GAUSS[0x100] as i32 * 0x4000) >> 15) as i16);
        let flat = interpolate([0x1000; 4], 0x80);
        assert!((0xFE8..=0x1000).contains(&flat), "{flat:X}");
    }
}
