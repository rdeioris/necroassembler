//! A SID voice's oscillator and waveform generator (the 6581 datasheet; Bob Yannes' interview; the
//! documented descriptions of the chip), with its envelope (`envelope`).
//!
//! **The oscillator** is a 24-bit phase accumulator: each cycle it adds the 16-bit FREQ, so the
//! voice's frequency is FREQ × 985,248 / 2^24 Hz (0.0587 Hz a step on the PAL C64). Its top bits
//! make the waveforms, 12 bits each:
//!
//! - **sawtooth**: the accumulator's top 12 bits;
//! - **triangle**: bits 22-12 shifted up one, inverted while bit 23 (the MSB) is set: up then down,
//!   twice the sawtooth's slope. With **ring modulation** (control bit 2) the MSB that inverts it is
//!   this voice's XOR the previous voice's (voice 1's is voice 3's), which makes the bell tones;
//! - **pulse**: all ones while the top 12 bits are at or above the 12-bit pulse width PW, else 0
//!   (so PW $800 is a square wave, PW 0 a constant high); the test bit holds it high;
//! - **noise**: 8 bits of a 23-bit linear feedback shift register (taps 22 and 17, shifted left),
//!   which shifts each time the accumulator's bit 19 rises: bits 22, 20, 16, 13, 11, 7, 4 and 2
//!   are the output's bits 11-4.
//!
//! **Combined waveforms.** More than one waveform bit set gives, on the chip, a mix that depends
//! on its transistors; it is approximated as the AND of the selected waveforms (ESTIMATE: the
//! real 6581 output is quieter and differs bit by bit). Noise selected with another waveform
//! clears the shift register's output bits where the AND gives 0, so it falls silent as on the
//! chip (ESTIMATE). No waveform gives 0 (ESTIMATE: the chip's DAC holds the last level a while).
//!
//! **Hard sync** (control bit 1): the voice's accumulator goes to 0 when the previous voice's MSB
//! rises (voice 1's is voice 3's), after all three have counted (`Sid::clock`).
//!
//! **The test bit** (control bit 3) resets the accumulator to 0 and holds it there while set, and
//! resets the noise register (ESTIMATE: to all ones at once; on the chip it fills with ones over
//! time).
//!
//! The voice's output is (waveform - $800) × envelope level: a 12-bit DAC centred on 0, scaled by
//! the envelope's 8 bits.

use super::envelope::Envelope;

/// The control register's bits.
pub const GATE: u8 = 0x01;
pub const SYNC: u8 = 0x02;
pub const RING: u8 = 0x04;
pub const TEST: u8 = 0x08;
pub const TRIANGLE: u8 = 0x10;
pub const SAWTOOTH: u8 = 0x20;
pub const PULSE: u8 = 0x40;
pub const NOISE: u8 = 0x80;

/// ESTIMATE: the noise register at power-on, as descriptions of the chip give it (its low 3 bits
/// clear).
pub const NOISE_SEED: u32 = 0x7F_FFF8;
const LFSR_MASK: u32 = 0x7F_FFFF;
/// The noise register's bits that are the output's bits 11 down to 4.
pub const NOISE_TAPS: [u32; 8] = [22, 20, 16, 13, 11, 7, 4, 2];

/// One voice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    /// The registers (`Sid::write` keeps them): FREQ, PW (12 bits) and the control byte.
    pub freq: u16,
    pub pw: u16,
    pub control: u8,
    /// The 24-bit phase accumulator.
    pub acc: u32,
    /// The 23-bit noise register.
    pub lfsr: u32,
    /// The accumulator's MSB rose in the last cycle (the next voice's sync).
    pub msb_rose: bool,
    pub env: Envelope,
}

impl Default for Voice {
    fn default() -> Voice {
        Voice { freq: 0, pw: 0, control: 0, acc: 0, lfsr: NOISE_SEED, msb_rose: false, env: Envelope::default() }
    }
}

impl Voice {
    /// A write of the control register: the gate's edges start the attack or the release; the test
    /// bit resets the oscillator.
    pub fn set_control(&mut self, v: u8) {
        if (v ^ self.control) & GATE != 0 {
            self.env.gate(v & GATE != 0);
        }
        self.control = v;
        if v & TEST != 0 {
            self.acc = 0;
            self.lfsr = LFSR_MASK;
        }
    }

    /// One cycle of the accumulator (the noise register shifting when bit 19 rises).
    pub fn clock(&mut self) {
        if self.control & TEST != 0 {
            self.msb_rose = false;
            return;
        }
        let was = self.acc;
        self.acc = (was + self.freq as u32) & 0xFF_FFFF;
        let rose = !was & self.acc;
        self.msb_rose = rose & 0x80_0000 != 0;
        if rose & 0x08_0000 != 0 {
            let bit = ((self.lfsr >> 22) ^ (self.lfsr >> 17)) & 1;
            self.lfsr = ((self.lfsr << 1) | bit) & LFSR_MASK;
        }
    }

    /// The noise waveform: 8 of the register's bits as the output's bits 11-4.
    pub fn noise(&self) -> u16 {
        NOISE_TAPS.iter().enumerate().fold(0, |out, (i, &b)| out | (((self.lfsr >> b) & 1) << (11 - i)) as u16)
    }

    /// The 12-bit waveform, `ring_msb` being the ring modulation source's MSB (the previous voice's).
    pub fn waveform(&self, ring_msb: bool) -> u16 {
        let c = self.control;
        if c & 0xF0 == 0 {
            return 0;
        }
        let top = (self.acc >> 12) as u16;
        let mut out = 0xFFF;
        if c & TRIANGLE != 0 {
            let msb = self.acc & 0x80_0000 != 0;
            let invert = if c & RING != 0 { msb != ring_msb } else { msb };
            let x = if invert { !self.acc } else { self.acc };
            out &= ((x >> 11) & 0xFFE) as u16;
        }
        if c & SAWTOOTH != 0 {
            out &= top;
        }
        if c & PULSE != 0 && c & TEST == 0 && top < self.pw {
            out = 0;
        }
        if c & NOISE != 0 {
            out &= self.noise();
        }
        out
    }

    /// Noise combined with another waveform: the register's output bits where the AND is 0 are
    /// cleared (ESTIMATE).
    pub fn combine_noise(&mut self, waveform: u16) {
        for (i, &b) in NOISE_TAPS.iter().enumerate() {
            if waveform & (1 << (11 - i)) == 0 {
                self.lfsr &= !(1 << b);
            }
        }
    }

    /// The voice's output: (waveform - $800) × the envelope's level.
    pub fn output(&self, waveform: u16) -> i32 {
        (waveform as i32 - 0x800) * self.env.level as i32
    }

    /// The waveform bits' names, joined with "+" ("pulse", "triangle+sawtooth"), or "none".
    pub fn waveform_name(&self) -> String {
        let names = [(TRIANGLE, "triangle"), (SAWTOOTH, "sawtooth"), (PULSE, "pulse"), (NOISE, "noise")];
        let on: Vec<&str> = names.iter().filter(|(b, _)| self.control & b != 0).map(|(_, n)| *n).collect();
        if on.is_empty() {
            "none".into()
        } else {
            on.join("+")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::c64::timing::CPU_HZ;

    /// FREQ $1CD6 (7382) is 7382 × 985,248 / 2^24 = 433.5 Hz: the MSB rises that many times a
    /// second (433 or 434 in any one second).
    #[test]
    fn the_oscillator_runs_at_freq_times_the_clock_over_2_to_the_24() {
        let mut v = Voice { freq: 0x1CD6, ..Default::default() };
        let mut rises = 0;
        for _ in 0..CPU_HZ {
            v.clock();
            rises += v.msb_rose as u32;
        }
        let hz = 0x1CD6 as f64 * CPU_HZ as f64 / 16_777_216.0;
        assert!((rises as f64 - hz).abs() < 1.0, "{rises} rises, {hz} Hz");
        assert_eq!(v.acc as u64, (0x1CD6 * CPU_HZ) & 0xFF_FFFF);
    }

    #[test]
    fn the_waveforms_from_the_accumulator() {
        let mut v = Voice { acc: 0x40_0000, pw: 0x800, ..Default::default() };
        v.control = SAWTOOTH;
        assert_eq!(v.waveform(false), 0x400);
        v.control = TRIANGLE;
        assert_eq!(v.waveform(false), 0x800, "a quarter of the way: half up");
        v.acc = 0xC0_0000;
        assert_eq!(v.waveform(false), 0x7FE, "three quarters: half down");
        v.control = TRIANGLE | RING;
        assert_eq!(v.waveform(true), 0x800, "the ring source's MSB flips it back");
        v.control = PULSE;
        assert_eq!(v.waveform(false), 0xFFF, "$C00 >= PW $800");
        v.acc = 0x7F_F000;
        assert_eq!(v.waveform(false), 0, "$7FF < PW");
        v.control = PULSE | SAWTOOTH;
        v.acc = 0x93_4000;
        assert_eq!(v.waveform(false), 0x934, "the AND: pulse high, so the sawtooth");
        v.control = 0;
        assert_eq!(v.waveform(false), 0);
        assert_eq!(v.output(0xFFF), 0);
        v.env.level = 255;
        assert_eq!((v.output(0xFFF), v.output(0)), (0x7FF * 255, -0x800 * 255));
    }

    /// The noise register's first shifts from the power-on seed, worked by hand from the taps
    /// (bit 0 takes bit 22 XOR bit 17): $7FFFF8, $7FFFF0, $7FFFE0, $7FFFC0, $7FFF80, $7FFF00...
    /// six shifts of zeros in while bit 17's ones last; and the noise output's bits from them.
    /// The register's period is 2^23 - 1, the taps' polynomial x^23 + x^18 + 1 being primitive.
    #[test]
    fn the_noise_sequence_starts_from_its_seed() {
        let mut v = Voice { control: NOISE, freq: 0x8000, ..Default::default() };
        // $7FFFF8: bits 22, 20, 16, 13, 11, 7 and 4 set, bit 2 clear
        assert_eq!(v.noise(), 0xFE0);
        let mut seen = vec![v.lfsr];
        while seen.len() < 7 {
            let before = v.lfsr;
            v.clock();
            if v.lfsr != before {
                seen.push(v.lfsr);
            }
        }
        assert_eq!(seen, [0x7FFFF8, 0x7FFFF0, 0x7FFFE0, 0x7FFFC0, 0x7FFF80, 0x7FFF00, 0x7FFE00]);
        assert_eq!(v.noise(), 0xF80, "bits 7, 4 and 2 now clear");
        // it shifts once per rise of bit 19: FREQ $8000 makes one every 16 cycles
        let mut n = 0;
        let start = v.lfsr;
        for _ in 0..160 {
            v.clock();
            n += (v.lfsr != start) as u32;
        }
        assert!(n > 0);
        let mut r = NOISE_SEED;
        let mut period = 0u32;
        loop {
            r = ((r << 1) | (((r >> 22) ^ (r >> 17)) & 1)) & LFSR_MASK;
            period += 1;
            if r == NOISE_SEED {
                break;
            }
        }
        assert_eq!(period, (1 << 23) - 1);
    }

    #[test]
    fn the_test_bit_resets_and_holds_the_oscillator() {
        let mut v = Voice { freq: 0x1234, ..Default::default() };
        for _ in 0..1000 {
            v.clock();
        }
        assert_ne!(v.acc, 0);
        v.set_control(TEST | PULSE);
        v.pw = 0xFFF;
        for _ in 0..1000 {
            v.clock();
        }
        assert_eq!((v.acc, v.lfsr), (0, LFSR_MASK));
        assert_eq!(v.waveform(false), 0xFFF, "the pulse held high");
        v.set_control(PULSE);
        v.clock();
        assert_eq!(v.acc, 0x1234);
    }
}
