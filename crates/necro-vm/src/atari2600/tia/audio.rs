//! The TIA's sound: two identical channels, each a 5-bit frequency divider (AUDF), a waveform
//! generator built from shift counters (AUDC) and a 4-bit volume (AUDV). Sources: the Stella
//! Programmer's Guide (the registers and the AUDC table), Eckhard Stolberg's "Sound Frequency and
//! Waveform Guide" (each mode's bit pattern and its length, measured on the console) and the
//! AtariAge analyses of the TIA's schematics (the audio clock's two pulses a line).
//!
//! **The clock.** The horizontal sync counter sends the channels two pulses a line
//! (`timing::AUDIO_CLOCKS`), 31,399 a second. Each pulse counts the channel's divider; when it has
//! counted AUDF + 1 pulses, the waveform generator takes a step (`Channel::clock`).
//!
//! **The waveforms** (`MODES`, the Stella guide's names, with Stolberg's patterns):
//!
//! | AUDC      | Waveform                                   | Steps a period |
//! |-----------|--------------------------------------------|----------------|
//! | 0, 11     | always 1 (AUDV alone sets the level)       | 1              |
//! | 1         | the 4-bit poly                             | 15             |
//! | 2         | the 4-bit poly, stepped on the div 31's edges (twice in 31) | 465 |
//! | 3         | the 4-bit poly, stepped when the 5-bit poly gives 1 | 465   |
//! | 4, 5      | a square wave: 01                          | 2              |
//! | 6, 10     | the div 31: 13 steps 1, 18 steps 0         | 31             |
//! | 7, 9      | the 5-bit poly                             | 31             |
//! | 8         | the 9-bit poly (white noise)               | 511            |
//! | 12, 13    | the square wave, stepped every 3rd time    | 6              |
//! | 14        | the div 31, stepped every 3rd time         | 93             |
//! | 15        | the 5-bit poly, stepped every 3rd time     | 93             |
//!
//! The polys are linear feedback shift registers shifting right: the 4-bit one feeds back
//! NOT (bit 0 XOR bit 1), the 5-bit one bit 0 XOR bit 2, the 9-bit one bit 0 XOR bit 4; each
//! outputs bit 0. The 4-bit and 5-bit taps are the ones that give Stolberg's patterns
//! (001010000111011 and 0010110011111000110111010100001, `tests`); the 9-bit poly's taps make a
//! 511-step sequence, which is all the guide says of it (ESTIMATE: the exact noise sequence).
//! Stolberg measured AUDC 7 to give the 5-bit poly's pattern, as AUDC 9 does, though the Stella
//! guide names it "5 bit poly → div 2"; this follows the measurement.
//!
//! **The output** is AUDV while the waveform's bit is 1, else 0; the sample is the two channels'
//! sum (0-30) scaled to 0-32767, linearly. (The console mixes the channels through resistors,
//! not quite linearly; that is the TV's side of the pin and isn't modelled.)

use super::super::timing::DIV31_HIGH;
use crate::{Reader, Writer};

/// The register offsets of channel 0 (channel 1's are one more).
pub const AUDC0: usize = 0x15;
pub const AUDF0: usize = 0x17;
pub const AUDV0: usize = 0x19;

/// Each AUDC value's waveform, as the Stella Programmer's Guide names it.
pub const MODES: [&str; 16] = [
    "set to 1",
    "4 bit poly",
    "div 15 → 4 bit poly",
    "5 bit poly → 4 bit poly",
    "div 2: pure tone",
    "div 2: pure tone",
    "div 31: pure tone",
    "5 bit poly → div 2",
    "9 bit poly (white noise)",
    "5 bit poly",
    "div 31: pure tone",
    "set last 4 bits to 1",
    "div 6: pure tone",
    "div 6: pure tone",
    "div 93: pure tone",
    "5 bit poly div 6",
];

/// The steps in one period of each AUDC value's waveform (Stolberg's lengths).
pub const PERIODS: [u32; 16] = [1, 15, 465, 465, 2, 2, 31, 31, 511, 31, 31, 1, 6, 6, 93, 93];

/// One channel's counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel {
    /// The frequency divider: audio clocks counted since its last step, 0 to AUDF.
    pub divider: u8,
    /// AUDC 12-15's divide by 3: steps counted, 0-2.
    pub prescale: u8,
    pub poly4: u8,
    pub poly5: u8,
    pub poly9: u16,
    /// The div 31's count, 0-30 (high below `DIV31_HIGH`).
    pub div31: u8,
    /// The square wave's level.
    pub square: bool,
    /// The waveform's bit now.
    pub out: bool,
}

impl Default for Channel {
    /// At power-on. ESTIMATE: the counters' power-on states aren't documented; the polys start
    /// all ones (the 4-bit one at 0, its XNOR feedback's equivalent), so every run is the same.
    fn default() -> Channel {
        Channel { divider: 0, prescale: 0, poly4: 0, poly5: 0x1F, poly9: 0x1FF, div31: 0, square: false, out: false }
    }
}

impl Channel {
    fn step4(&mut self) {
        let fb = !(self.poly4 ^ (self.poly4 >> 1)) & 1;
        self.poly4 = (self.poly4 >> 1) | (fb << 3);
    }

    fn step5(&mut self) {
        let fb = (self.poly5 ^ (self.poly5 >> 2)) & 1;
        self.poly5 = (self.poly5 >> 1) | (fb << 4);
    }

    fn step9(&mut self) {
        let fb = (self.poly9 ^ (self.poly9 >> 4)) & 1;
        self.poly9 = (self.poly9 >> 1) | (fb << 8);
    }

    fn div31_high(&self) -> bool {
        self.div31 < DIV31_HIGH
    }

    fn step31(&mut self) {
        self.div31 = if self.div31 == 30 { 0 } else { self.div31 + 1 };
    }

    /// One audio clock pulse with the channel's AUDC and AUDF: the divider counts, and every
    /// AUDF + 1 pulses the waveform steps.
    pub fn clock(&mut self, audc: u8, audf: u8) {
        // ESTIMATE: an AUDF written below the divider's count ends the count at once (a compare
        // of "reached or passed"), rather than letting the 5-bit counter wrap through 31
        if self.divider >= audf & 31 {
            self.divider = 0;
            self.step(audc);
        } else {
            self.divider += 1;
        }
    }

    /// The waveform's step (`MODES`).
    pub fn step(&mut self, audc: u8) {
        let mode = audc & 15;
        if mode >= 12 {
            self.prescale += 1;
            if self.prescale < 3 {
                return;
            }
            self.prescale = 0;
        }
        self.out = match mode {
            0 | 11 => true,
            1 => {
                self.step4();
                self.poly4 & 1 != 0
            }
            2 => {
                let was = self.div31_high();
                self.step31();
                if self.div31_high() != was {
                    self.step4();
                }
                self.poly4 & 1 != 0
            }
            3 => {
                self.step5();
                if self.poly5 & 1 != 0 {
                    self.step4();
                }
                self.poly4 & 1 != 0
            }
            4 | 5 | 12 | 13 => {
                self.square = !self.square;
                self.square
            }
            6 | 10 | 14 => {
                self.step31();
                self.div31_high()
            }
            8 => {
                self.step9();
                self.poly9 & 1 != 0
            }
            _ => {
                self.step5();
                self.poly5 & 1 != 0
            }
        };
    }

    /// The channel's level, 0-15, with volume `audv`.
    pub fn level(&self, audv: u8) -> u8 {
        if self.out {
            audv & 15
        } else {
            0
        }
    }

    fn save(&self, w: &mut Writer) {
        for b in [self.divider, self.prescale, self.poly4, self.poly5, self.div31] {
            w.u8(b);
        }
        w.u16(self.poly9);
        w.bool(self.square);
        w.bool(self.out);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.divider = r.u8();
        self.prescale = r.u8();
        self.poly4 = r.u8();
        self.poly5 = r.u8();
        self.div31 = r.u8();
        self.poly9 = r.u16();
        self.square = r.bool();
        self.out = r.bool();
    }
}

/// Both channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Audio {
    pub channels: [Channel; 2],
}

impl Audio {
    /// An audio clock pulse, with the TIA's register file `regs`.
    pub fn clock(&mut self, regs: &[u8]) {
        for (n, ch) in self.channels.iter_mut().enumerate() {
            ch.clock(regs[AUDC0 + n], regs[AUDF0 + n]);
        }
    }

    /// The two channels' levels summed, 0-30.
    pub fn level(&self, regs: &[u8]) -> u8 {
        self.channels.iter().enumerate().map(|(n, ch)| ch.level(regs[AUDV0 + n])).sum()
    }

    /// The level as a sample, 0-32767.
    pub fn sample(&self, regs: &[u8]) -> i16 {
        (self.level(regs) as i32 * 32767 / 30) as i16
    }

    pub fn save(&self, w: &mut Writer) {
        for ch in &self.channels {
            ch.save(w);
        }
    }

    pub fn restore(&mut self, r: &mut Reader) {
        for ch in &mut self.channels {
            ch.restore(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` steps of a channel in mode `audc`, its bit after each, from its 300th step on (the
    /// divide by 3 and the counters' power-on states make a few steps before the period settles).
    fn wave(audc: u8, n: usize) -> String {
        let mut ch = Channel::default();
        for _ in 0..300 {
            ch.step(audc);
        }
        (0..n)
            .map(|_| {
                ch.step(audc);
                if ch.out {
                    '1'
                } else {
                    '0'
                }
            })
            .collect()
    }

    /// The shortest period of `s`.
    fn period(s: &str) -> usize {
        let b = s.as_bytes();
        (1..=b.len() / 2).find(|&p| (0..b.len() - p).all(|i| b[i] == b[i + p])).unwrap_or(0)
    }

    #[test]
    fn every_mode_has_its_documented_period() {
        for audc in 0..16u8 {
            let s = wave(audc, 4 * 511);
            assert_eq!(period(&s) as u32, PERIODS[audc as usize], "AUDC {audc}: {}", &s[..64]);
        }
    }

    #[test]
    fn the_polys_and_the_div_31_give_stolbergs_patterns() {
        // one period, compared as a rotation (where the pattern starts isn't documented)
        let rotation = |audc: u8, want: &str| {
            let s = wave(audc, want.len());
            assert!(format!("{want}{want}").contains(&s), "AUDC {audc}: {s} isn't a rotation of {want}");
        };
        rotation(1, "001010000111011");
        rotation(9, "0010110011111000110111010100001");
        rotation(7, "0010110011111000110111010100001");
        rotation(6, "1111111111111000000000000000000");
        rotation(10, "1111111111111000000000000000000");
        rotation(4, "01");
        // AUDC 12: the square wave held for 3 steps
        rotation(12, "000111");
        // AUDC 15: the 5-bit poly with each bit held for 3 steps
        let p5: String = "0010110011111000110111010100001".chars().flat_map(|c| [c, c, c]).collect();
        rotation(15, &p5);
    }

    #[test]
    fn audf_divides_the_clock_by_its_value_plus_1() {
        let mut ch = Channel::default();
        let mut toggles = 0;
        let mut last = ch.out;
        for _ in 0..(10 * 32) {
            ch.clock(4, 9);
            if ch.out != last {
                toggles += 1;
                last = ch.out;
            }
        }
        assert_eq!(toggles, 32, "a step every 10 clocks");
    }

    #[test]
    fn the_level_is_audv_while_the_bit_is_1_and_the_channels_add() {
        let mut regs = [0u8; 0x40];
        regs[AUDV0] = 0x1F;
        regs[AUDV0 + 1] = 7;
        let mut a = Audio::default();
        assert_eq!(a.level(&regs), 0);
        a.channels[0].out = true;
        a.channels[1].out = true;
        assert_eq!(a.level(&regs), 22, "AUDV is 4 bits");
        regs[AUDV0] = 15;
        regs[AUDV0 + 1] = 15;
        assert_eq!(a.sample(&regs), 32767);
    }
}
