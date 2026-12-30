//! The YM2612's lookup tables, generated from the formulas Yamaha's OPN documentation gives and
//! the public descriptions of the OPN-family ROMs, or written from the documentation's tables.
//!
//! - The log-sine table: a quarter of a sine wave as attenuation, 256 entries of 12 bits:
//!   `round(−log2(sin((i + ½)·π/512))·256)`, in 1/256ths of a halving (the ½ centres each entry in
//!   its step, so the quarter never reaches 0 or π/2 exactly). It runs from 2137 ($859) down to 0.
//! - The exponent table: `2^(i/256)`, 256 entries of 11 bits whose top bit is always set (the ROM
//!   holds the low 10; the 1 is implied): `round(2^(i/256)·1024)`, from 1024 to 2042.
//!
//! Both are rounded to the nearest integer. No entry of either lies within 0.0003 of a half, so
//! the rounding mode doesn't matter and the floating point of any platform gives the same tables;
//! the formulas reproduce the documented endpoints ($859 and 0, $400 and $7FA) this way. They are
//! generated once, on first use.
//!
//! The detune table is the OPN manual's 32 × 4 table of detune by key code, in units of the
//! phase increment; the key code is the block and the note the manual derives from F-number bits
//! 11-8 (bits 10-7 here, counting from 0): [`key_code`].
//!
//! The envelope generator's increments ([`eg_increment`]) are the table of the OPN-family envelope
//! as the YM2612 hardware tests on SpritesMind use it (Nemesis's "authoritative reference" thread)
//! for the 64 rates; no manual prints the patterns (and the references' recordings don't time an
//! envelope to the EG clock: `timing.rs`): each rate below 48 updates every `2^(11 − rate/4)` EG
//! clocks by one of four 8-step patterns of 0s and 1s chosen by the rate's low two bits (rates 0
//! and 1 never update; 2 and 3 take rate 0's pattern); from 48 every EG clock updates, by the same
//! kind of patterns of 1s and 2s, doubling every four rates, up to 8 every step from rate 60.

use std::sync::OnceLock;

/// The 256-entry quarter-wave log-sine table and the 256-entry exponent table.
pub struct Tables {
    pub log_sin: [u16; 256],
    pub exp: [u16; 256],
}

/// The tables, generated on first use.
pub fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = Tables { log_sin: [0; 256], exp: [0; 256] };
        for i in 0..256 {
            let x = (i as f64 + 0.5) * std::f64::consts::PI / 512.0;
            t.log_sin[i] = (-x.sin().log2() * 256.0).round() as u16;
            t.exp[i] = ((i as f64 / 256.0).exp2() * 1024.0).round() as u16;
        }
        t
    })
}

/// Detune in phase-increment units, `DETUNE[dt & 3][key code]` (DT bit 2 is the sign), from the
/// OPN manual's table. DT 0 is no detune.
pub const DETUNE: [[u8; 32]; 4] = [
    [0; 32],
    [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 8, 8],
    [1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 16, 16, 16],
    [2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 20, 22, 22, 22, 22],
];

/// The 5-bit key code of a block (0-7) and 11-bit F-number, as the OPN manual derives it: the
/// block above the note N4 N3, where N4 is F11 (the F-number's top bit) and
/// N3 = F11·(F10 + F9 + F8) + ¬F11·F10·F9·F8.
pub fn key_code(block: u8, fnum: u16) -> u8 {
    let f = |n: u16| fnum >> (n - 1) & 1 != 0; // the manual counts F1-F11
    let n4 = f(11);
    let n3 = (n4 && (f(10) || f(9) || f(8))) || (!n4 && f(10) && f(9) && f(8));
    (block & 7) << 2 | (n4 as u8) << 1 | n3 as u8
}

/// The 8-step increment patterns of rates 4n to 4n + 3 below 48.
const EG_LOW: [[u8; 8]; 4] =
    [[0, 1, 0, 1, 0, 1, 0, 1], [0, 1, 0, 1, 1, 1, 0, 1], [0, 1, 1, 1, 0, 1, 1, 1], [0, 1, 1, 1, 1, 1, 1, 1]];
/// The 8-step increment patterns of rates 48-51, doubled every four rates up to 59.
const EG_HIGH: [[u8; 8]; 4] =
    [[1, 1, 1, 1, 1, 1, 1, 1], [1, 1, 1, 2, 1, 1, 1, 2], [1, 2, 1, 2, 1, 2, 1, 2], [1, 2, 2, 2, 1, 2, 2, 2]];

/// The EG clocks between a rate's (0-63) updates, as a shift: it updates when the global counter's
/// low `eg_shift` bits are 0.
pub fn eg_shift(rate: u8) -> u32 {
    if rate < 48 {
        11 - (rate / 4) as u32
    } else {
        0
    }
}

/// The attenuation increment of a rate (0-63) at an update, by the global counter (the 8-step
/// pattern's index is the counter's 3 bits above [`eg_shift`]).
pub fn eg_increment(rate: u8, counter: u16) -> u8 {
    let step = (counter >> eg_shift(rate) & 7) as usize;
    match rate {
        0 | 1 => 0,
        2 | 3 => EG_LOW[0][step],
        4..=47 => EG_LOW[(rate & 3) as usize][step],
        48..=59 => EG_HIGH[(rate & 3) as usize][step] << ((rate - 48) / 4),
        _ => 8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_sine_table_runs_from_859h_to_0_in_12_bits() {
        let t = tables();
        assert_eq!((t.log_sin[0], t.log_sin[255]), (0x859, 0));
        assert!(t.log_sin.windows(2).all(|w| w[0] >= w[1]), "falls as the sine rises");
        assert!(t.log_sin.iter().all(|&v| v < 1 << 12));
    }

    #[test]
    fn the_exponent_table_runs_from_400h_to_7fah_with_its_top_bit_set() {
        let t = tables();
        assert_eq!((t.exp[0], t.exp[255]), (0x400, 0x7FA));
        assert!(t.exp.windows(2).all(|w| w[0] <= w[1]));
        assert!(t.exp.iter().all(|&v| v >> 10 == 1), "11 bits, the top one implied");
        // halfway: 2^½ · 1024
        assert_eq!(t.exp[128], 1448);
    }

    #[test]
    fn the_detune_table_has_the_manuals_endpoints() {
        assert_eq!(DETUNE[0], [0; 32]);
        assert_eq!((DETUNE[1][0], DETUNE[1][31]), (0, 8));
        assert_eq!((DETUNE[2][0], DETUNE[2][31]), (1, 16));
        assert_eq!((DETUNE[3][0], DETUNE[3][31]), (2, 22));
        // mid-table values, read off the manual's table: key codes 8, 16 and 24
        assert_eq!([1, 2, 3].map(|dt| DETUNE[dt][8]), [1, 2, 4]);
        assert_eq!([1, 2, 3].map(|dt| DETUNE[dt][16]), [2, 5, 8]);
        assert_eq!([1, 2, 3].map(|dt| DETUNE[dt][24]), [5, 11, 16]);
        for row in &DETUNE {
            assert!(row.windows(2).all(|w| w[0] <= w[1]));
        }
    }

    #[test]
    fn the_key_code_follows_the_manuals_note_rule() {
        // F11 clear: N3 only when F10, F9 and F8 are all set
        assert_eq!(key_code(0, 0x000), 0);
        assert_eq!(key_code(0, 0x380), 1); // F10 F9 F8
        assert_eq!(key_code(0, 0x300), 0); // F10 F9

        // F11 set: N3 when any of F10, F9, F8 is set
        assert_eq!(key_code(0, 0x400), 2);
        assert_eq!(key_code(0, 0x480), 3);
        assert_eq!(key_code(0, 0x500), 3);
        assert_eq!(key_code(0, 0x600), 3);
        // A4 at block 4: F-number 1081 is F11 alone of the top four
        assert_eq!(key_code(4, 1081), 18);
        assert_eq!(key_code(7, 0x7FF), 31);
    }

    #[test]
    fn the_eg_rates_double_every_four_rates_in_quarter_steps() {
        // the OPN manual's rates: each 4 rates doubles the speed, and the 4 between step by a
        // quarter of it. The mean increment per EG clock over all 8 steps of a rate's pattern, in
        // 1/2^14ths: (sum of the 8 steps) × 2^(11 − shift)
        let mean = |rate: u8| -> u32 {
            let period = 1u32 << eg_shift(rate);
            (0..8u32).map(|i| eg_increment(rate, (i * period) as u16) as u32).sum::<u32>() << (11 - eg_shift(rate))
        };
        for rate in (4..=56).step_by(4) {
            assert_eq!(mean(rate + 4), 2 * mean(rate), "rate {rate}");
            for k in 1..4 {
                assert_eq!(mean(rate + k) * 4, mean(rate) * (4 + k as u32), "rate {}", rate + k);
            }
        }
        assert_eq!(mean(48), 8 << 11, "1 at every EG clock");
        assert_eq!([60, 61, 62, 63].map(mean), [64 << 11; 4], "8 at every EG clock from 60");
        assert_eq!([0, 1].map(mean), [0, 0], "rates 0 and 1 never update");
        assert_eq!(mean(2), mean(4) / 2, "2 and 3 at half rate 4's");
        assert_eq!(mean(3), mean(2));
        // the shifts: 11 at rates 0-3 down to 0 at 44 and above
        assert_eq!([0, 3, 4, 43, 44, 47, 48, 63].map(eg_shift), [11, 11, 10, 1, 0, 0, 0, 0]);
        // a few published rows (Nemesis's thread), step by step
        let row = |rate| (0..8u16).map(|i| eg_increment(rate, i << eg_shift(rate))).collect::<Vec<_>>();
        assert_eq!(row(5), [0, 1, 0, 1, 1, 1, 0, 1]);
        assert_eq!(row(53), [2, 2, 2, 4, 2, 2, 2, 4]);
    }
}
