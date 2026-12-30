//! The SSG of Yamaha's OPN chips, a YM2149 inside: three square tones, a noise and an envelope, mixed into one
//! output. Written from Yamaha's YM2608 application manual, chapter 3, and the NeoGeo Development Wiki's SSG
//! page for the YM2610's.
//!
//! Everything counts in steps of 32 of the chip's clocks: a tone's output flips every TP steps (M / 64 TP),
//! the noise's register shifts every 2 NP (M / 64 NP), the envelope moves a level every EP (32 levels a
//! cycle, M / 1024 EP). The manual gives these rates; the wiki's page gives twice them, and MAME 0.276 agrees
//! with the manual (tests/vm/neogeo/ssg.s). A period of 0 counts as 1, and a new period is compared with the
//! count as it stands. ESTIMATE, from the YM2149's behaviour and as MAME plays it: the noise's register has 17
//! bits and takes the exclusive or of its bits 0 and 3.
//!
//! The levels are 1.5 dB steps, 31 of them, the two lowest the same (the manual): silence. A fixed level is
//! the odd one of its pair of envelope levels. An output is its level while high and 0 while low, as the chip's
//! terminal gives it; the owner takes the constant part away, as the console's capacitor does.

use crate::{Component, Reader, Writer};

/// The chip's clocks a step.
pub const STEP_CLOCKS: u32 = 32;
pub const REGISTERS: usize = 14;

/// The amplitude of the envelope's levels: 8192 at 31, 1.5 dB (the fourth root of 2) less a level.
pub const LEVELS: [i32; 32] = [
    0, 0, 54, 64, 76, 91, 108, 128, 152, 181, 215, 256, 304, 362, 431, 512, 609, 724, 861, 1024, 1218, 1448, 1722,
    2048, 2435, 2896, 3444, 4096, 4871, 5793, 6889, 8192,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ssg {
    pub regs: [u8; REGISTERS],
    /// Steps since each tone last flipped, and its output.
    count: [u16; 3],
    high: [bool; 3],
    /// Steps since the noise last shifted, and its register.
    noise_count: u8,
    lfsr: u32,
    /// Steps since the envelope last moved, and where it is: 0-31 in the first cycle, 32-63 in the second.
    envelope_count: u32,
    pub envelope: u8,
}

impl Default for Ssg {
    fn default() -> Ssg {
        Ssg {
            regs: [0; REGISTERS],
            count: [0; 3],
            high: [false; 3],
            noise_count: 0,
            lfsr: 1,
            envelope_count: 0,
            envelope: 0,
        }
    }
}

impl Ssg {
    pub fn write(&mut self, reg: u8, v: u8) {
        self.regs[reg as usize] = v;
        if reg == 13 {
            self.envelope = 0;
            self.envelope_count = 0;
        }
    }

    pub fn tone_period(&self, ch: usize) -> u16 {
        u16::from_le_bytes([self.regs[ch * 2], self.regs[ch * 2 + 1] & 15])
    }

    pub fn noise_period(&self) -> u8 {
        self.regs[6] & 31
    }

    pub fn envelope_period(&self) -> u16 {
        u16::from_le_bytes([self.regs[11], self.regs[12]])
    }

    /// Whether the shape stops after its first cycle: without CONT, or with HOLD.
    fn holds(&self) -> bool {
        self.regs[13] & 8 == 0 || self.regs[13] & 1 != 0
    }

    /// The envelope's level now, 0-31.
    pub fn envelope_level(&self) -> u8 {
        let shape = self.regs[13];
        let (cont, attack, alt, hold) = (shape & 8 != 0, shape & 4 != 0, shape & 2 != 0, shape & 1 != 0);
        let (second, at) = (self.envelope >= 32, self.envelope & 31);
        let up = |up: bool| if up { at } else { 31 - at };
        match (second, cont, hold) {
            (false, ..) => up(attack),
            (true, false, _) => 0,
            (true, true, true) => 31 * (attack != alt) as u8,
            (true, true, false) => up(attack != alt),
        }
    }

    /// Channel `ch`'s level now, 0-31.
    pub fn level(&self, ch: usize) -> u8 {
        let v = self.regs[8 + ch];
        if v & 0x10 != 0 {
            self.envelope_level()
        } else {
            (v & 15) * 2 + 1
        }
    }

    /// Whether channel `ch` is high: its tone and the noise, each counting as high while it is off.
    pub fn is_high(&self, ch: usize) -> bool {
        let off = self.regs[7] >> ch;
        (self.high[ch] || off & 1 != 0) && (self.lfsr & 1 != 0 || off & 8 != 0)
    }

    /// The three channels' sum, 0 to 3 x 8192.
    pub fn output(&self) -> i32 {
        (0..3).filter(|&ch| self.is_high(ch)).map(|ch| LEVELS[self.level(ch) as usize]).sum()
    }

    pub fn step(&mut self) {
        for ch in 0..3 {
            self.count[ch] += 1;
            if self.count[ch] >= self.tone_period(ch).max(1) {
                self.count[ch] = 0;
                self.high[ch] = !self.high[ch];
            }
        }
        self.noise_count += 1;
        if self.noise_count >= self.noise_period().max(1) * 2 {
            self.noise_count = 0;
            self.lfsr = self.lfsr >> 1 | ((self.lfsr ^ self.lfsr >> 3) & 1) << 16;
        }
        self.envelope_count += 1;
        if self.envelope_count >= self.envelope_period().max(1) as u32 {
            self.envelope_count = 0;
            if self.envelope < 32 || !self.holds() {
                // after the second cycle, the first again
                self.envelope = (self.envelope + 1) & 63;
            }
        }
    }
}

impl Component for Ssg {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
        for ch in 0..3 {
            w.u16(self.count[ch]);
            w.bool(self.high[ch]);
        }
        w.u8(self.noise_count);
        w.u32(self.lfsr);
        w.u32(self.envelope_count);
        w.u8(self.envelope);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
        for ch in 0..3 {
            self.count[ch] = r.u16();
            self.high[ch] = r.bool();
        }
        self.noise_count = r.u8();
        self.lfsr = r.u32();
        self.envelope_count = r.u32();
        self.envelope = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps at which `f` changes, over `n` steps.
    fn changes<T: PartialEq>(s: &mut Ssg, n: usize, f: impl Fn(&Ssg) -> T) -> Vec<usize> {
        (1..=n)
            .filter(|_| {
                let before = f(s);
                s.step();
                before != f(s)
            })
            .collect()
    }

    #[test]
    fn the_levels_are_a_decibel_and_a_half_apart() {
        for (n, v) in LEVELS.iter().enumerate().skip(2) {
            let want = 8192.0 * 2f64.powf((n as f64 - 31.0) / 4.0);
            assert!((*v as f64 - want).abs() <= 0.51, "{n}: {v}, {want}");
        }
        assert_eq!(LEVELS[..2], [0, 0], "0 and 1 are the same");
    }

    #[test]
    fn a_tone_flips_every_period() {
        for (period, every) in [(0u16, 1), (1, 1), (5, 5), (0xFFF, 0xFFF)] {
            let mut s = Ssg::default();
            s.write(7, 0b111110);
            s.write(8, 15);
            s.write(0, period as u8);
            s.write(1, (period >> 8) as u8 | 0xF0);
            let at = changes(&mut s, every * 4, Ssg::output);
            assert_eq!(at, [1, 2, 3, 4].map(|k| k * every), "{period}");
        }
    }

    #[test]
    fn the_noise_repeats_after_its_register_s_length() {
        let mut s = Ssg::default();
        let start = s.lfsr;
        let mut n = 0;
        loop {
            // period 0 counts as 1: a shift every other step
            s.step();
            s.step();
            n += 1;
            if s.lfsr == start {
                break;
            }
        }
        assert_eq!(n, (1 << 17) - 1);
        s.write(6, 31);
        s.noise_count = 0;
        assert_eq!(changes(&mut s, 186, |s| s.lfsr), [62, 124, 186]);
    }

    #[test]
    fn each_envelope_shape() {
        // each cycle by its first and last level
        let (down, up, low, high) = ((31, 0), (0, 31), (0, 0), (31, 31));
        for (shapes, cycles) in [
            (0..=3, [down, low, low]),
            (4..=7, [up, low, low]),
            (8..=8, [down, down, down]),
            (9..=9, [down, low, low]),
            (10..=10, [down, up, down]),
            (11..=11, [down, high, high]),
            (12..=12, [up, up, up]),
            (13..=13, [up, high, high]),
            (14..=14, [up, down, up]),
            (15..=15, [up, low, low]),
        ] {
            for shape in shapes {
                let mut s = Ssg::default();
                s.write(11, 3);
                s.write(13, shape);
                let levels: Vec<u8> = (0..96)
                    .map(|_| {
                        let v = s.envelope_level();
                        (0..3).for_each(|_| s.step());
                        v
                    })
                    .collect();
                let got: Vec<_> = levels.chunks(32).map(|c| (c[0], c[31])).collect();
                assert_eq!(got, cycles, "shape {shape}");
                assert!(levels.chunks(32).all(|c| c.windows(2).all(|w| w[0].abs_diff(w[1]) <= 1)), "{shape}");
            }
        }
    }

    #[test]
    fn the_mixer_joins_tone_and_noise() {
        let mut s = Ssg::default();
        s.write(9, 15);
        // both off: the level itself
        s.write(7, 0x3F);
        assert_eq!(s.output(), LEVELS[31]);
        for (mixer, tone, noise) in [(0b111101, true, false), (0b101111, false, true), (0b101101, true, true)] {
            s.write(7, mixer);
            for _ in 0..200 {
                s.step();
                assert_eq!(s.is_high(1), (!tone || s.high[1]) && (!noise || s.lfsr & 1 != 0), "{mixer:b}");
            }
        }
    }
}
