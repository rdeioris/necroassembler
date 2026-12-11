//! The 2A03's APU (the NESdev wiki's "APU" and the pages of its units): two pulse channels, the
//! triangle, noise and the DMC, the frame counter that clocks their envelopes, length counters and
//! sweeps, and the mixer.
//!
//! - $4000-$4013: the channels' registers (`pulse.rs`, `triangle.rs`, `noise.rs`, `dmc.rs`).
//! - $4015 write `---D NT21`: the channels' enables; a disabled channel's length counter is
//!   cleared (the DMC's bytes remaining), an enabled DMC with none left restarts its sample. The
//!   write clears the DMC's IRQ flag.
//! - $4015 read `IF-D NT21`: the DMC IRQ flag, the frame IRQ flag, the DMC playing (bytes remain),
//!   each length counter above 0; bit 5 is open bus. The read clears the frame IRQ flag.
//! - $4017 write: the frame counter (`frame.rs`).
//!
//! **Timing.** `tick` runs once a CPU cycle, after the CPU's access: the frame counter, then the
//! channels' timers. The triangle's, the noise's and the DMC's timers count CPU cycles; the pulses'
//! count APU cycles, on the get cycles (`timing::GET_PARITY`). The APU's IRQ line is the frame flag
//! or the DMC flag.
//!
//! **The mixer** is the wiki's ("APU Mixer") non-linear formulas, with the channels' 4-bit outputs
//! and the DMC's 7-bit level:
//!
//! - pulse = 95.88 / (8128 / (p1 + p2) + 100);
//! - tnd = 159.79 / (1 / (t / 8227 + n / 12241 + d / 22638) + 100);
//!
//! each 0 when its inputs are all 0. Their sum (0 to about 1) is averaged over the 40 cycles of an
//! audio sample (`timing::SAMPLE_CYCLES`) and scaled to an i16 (1.0 = 32767), left = right. The sum
//! is in f64, whose +, -, × and / are exact IEEE operations on every target.
//!
//! The pulse half is a table of its 31 values (`PULSE_MIX`), computed at compile time from the same
//! formula. The tnd half isn't a function of one index (the wiki's 203-entry table approximates it
//! with 3t + 2n + d), so the mixer's output is kept from the last cycle and only recomputed when a
//! channel's output changes, which most cycles it doesn't: the same values, bit for bit.

pub mod dmc;
pub mod frame;
pub mod noise;
pub mod pulse;
pub mod triangle;

use self::dmc::Dmc;
use self::frame::FrameCounter;
use self::noise::Noise;
use self::pulse::Pulse;
use self::triangle::Triangle;
use crate::nes::timing::{GET_PARITY, SAMPLE_CYCLES};
use crate::{Component, Reader, Writer};

/// The length counter's load values, by the 5-bit index written.
pub const LENGTHS: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22, 192, 24, 72, 26, 16,
    28, 32, 30,
];

/// The envelope of a pulse or noise channel (the wiki's "APU Envelope"): on a quarter frame, after
/// a restart it goes to 15; otherwise its divider counts the period down and each time it runs out
/// the level steps down, looping from 0 to 15 if the loop flag (the length halt) is set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Envelope {
    pub start: bool,
    pub looping: bool,
    pub constant: bool,
    /// The constant volume or the divider's period.
    pub param: u8,
    pub divider: u8,
    pub decay: u8,
}

impl Envelope {
    /// The channel's first register: `--LC VVVV`.
    pub fn write(&mut self, v: u8) {
        self.looping = v & 0x20 != 0;
        self.constant = v & 0x10 != 0;
        self.param = v & 0x0F;
    }

    pub fn clock(&mut self) {
        if self.start {
            self.start = false;
            self.decay = 15;
            self.divider = self.param;
        } else if self.divider == 0 {
            self.divider = self.param;
            if self.decay > 0 {
                self.decay -= 1;
            } else if self.looping {
                self.decay = 15;
            }
        } else {
            self.divider -= 1;
        }
    }

    pub fn volume(&self) -> u8 {
        if self.constant {
            self.param
        } else {
            self.decay
        }
    }
}

impl Component for Envelope {
    fn save(&self, w: &mut Writer) {
        for b in [self.start, self.looping, self.constant] {
            w.bool(b);
        }
        for v in [self.param, self.divider, self.decay] {
            w.u8(v);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in [&mut self.start, &mut self.looping, &mut self.constant] {
            *b = r.bool();
        }
        for v in [&mut self.param, &mut self.divider, &mut self.decay] {
            *v = r.u8();
        }
    }
}

/// The pulse half of the mixer for p1 + p2 (0-30).
pub const PULSE_MIX: [f64; 31] = {
    let mut t = [0.0; 31];
    let mut p = 1;
    while p < 31 {
        t[p] = 95.88 / (8128.0 / p as f64 + 100.0);
        p += 1;
    }
    t
};

/// The mixer's output for the channels' levels (pulses and triangle and noise 0-15, DMC 0-127).
pub fn mix(p1: u8, p2: u8, t: u8, n: u8, d: u8) -> f64 {
    let pulse = PULSE_MIX[(p1 + p2) as usize];
    let tnd_in = t as f64 / 8227.0 + n as f64 / 12241.0 + d as f64 / 22638.0;
    let tnd = if tnd_in == 0.0 { 0.0 } else { 159.79 / (1.0 / tnd_in + 100.0) };
    pulse + tnd
}

/// The APU.
#[derive(Clone, Debug, PartialEq)]
pub struct Apu {
    pub pulse: [Pulse; 2],
    pub triangle: Triangle,
    pub noise: Noise,
    pub dmc: Dmc,
    pub frame: FrameCounter,
    /// $4000-$4017 as last written ($4014 and $4016 are not the APU's and stay 0), for the panels.
    pub regs: [u8; 0x18],
    /// The mixer's output summed over the sample being made.
    pub sum: f64,
    /// The sample the last tick finished; taken in the same cycle, so not saved.
    pub sample: Option<(i16, i16)>,
    /// The mixer's last inputs (`NO_MIX` for none) and its output for them: a cache, not saved.
    pub mix_key: u32,
    pub mix_out: f64,
}

/// No mixer inputs cached.
const NO_MIX: u32 = u32::MAX;

impl Default for Apu {
    fn default() -> Apu {
        Apu::new()
    }
}

impl Apu {
    pub fn new() -> Apu {
        Apu {
            pulse: [Pulse::new(true), Pulse::new(false)],
            triangle: Triangle::default(),
            noise: Noise::default(),
            dmc: Dmc::default(),
            frame: FrameCounter::default(),
            regs: [0; 0x18],
            sum: 0.0,
            sample: None,
            mix_key: NO_MIX,
            mix_out: 0.0,
        }
    }

    /// A write to $4000-$4013, $4015 or $4017 in CPU cycle `cycle`.
    pub fn write(&mut self, addr: u16, v: u8, cycle: u64) {
        self.regs[(addr & 0x1F) as usize] = v;
        let reg = addr & 3;
        match addr {
            0x4000..=0x4003 => self.pulse[0].write(reg, v),
            0x4004..=0x4007 => self.pulse[1].write(reg, v),
            0x4008..=0x400B => self.triangle.write(reg, v),
            0x400C..=0x400F => self.noise.write(reg, v),
            0x4010..=0x4013 => self.dmc.write(reg, v),
            0x4015 => {
                self.pulse[0].enable(v & 0x01 != 0);
                self.pulse[1].enable(v & 0x02 != 0);
                self.triangle.enable(v & 0x04 != 0);
                self.noise.enable(v & 0x08 != 0);
                self.dmc.enable(v & 0x10 != 0, cycle);
            }
            0x4017 => self.frame.write(v, cycle),
            _ => {}
        }
    }

    /// $4015 as a read would return it, `open` giving bit 5.
    pub fn peek_status(&self, open: u8) -> u8 {
        let mut v = open & 0x20;
        for (bit, on) in [
            self.pulse[0].length > 0,
            self.pulse[1].length > 0,
            self.triangle.length > 0,
            self.noise.length > 0,
            self.dmc.remaining > 0,
        ]
        .into_iter()
        .enumerate()
        {
            v |= (on as u8) << bit;
        }
        v | (self.frame.irq as u8) << 6 | (self.dmc.irq as u8) << 7
    }

    /// A read of $4015: it clears the frame IRQ flag.
    pub fn read_status(&mut self, open: u8) -> u8 {
        let v = self.peek_status(open);
        self.frame.irq = false;
        v
    }

    /// The APU's IRQ line.
    pub fn irq(&self) -> bool {
        self.frame.irq || self.dmc.irq
    }

    /// The mixer's output now.
    pub fn output(&self) -> f64 {
        mix(self.pulse[0].output(), self.pulse[1].output(), self.triangle.output(), self.noise.output(), self.dmc.level)
    }

    /// The mixer's output now, recomputed only when a channel's output has changed.
    fn mixed(&mut self) -> f64 {
        let (p1, p2) = (self.pulse[0].output(), self.pulse[1].output());
        let (t, n, d) = (self.triangle.output(), self.noise.output(), self.dmc.level);
        let key = (p1 as u32) << 19 | (p2 as u32) << 15 | (t as u32) << 11 | (n as u32) << 7 | d as u32;
        if key != self.mix_key {
            self.mix_key = key;
            self.mix_out = mix(p1, p2, t, n, d);
        }
        self.mix_out
    }

    /// One CPU cycle, `cycle`.
    pub fn tick(&mut self, cycle: u64) {
        let clocks = self.frame.tick(cycle);
        if clocks.quarter {
            self.pulse[0].quarter_frame();
            self.pulse[1].quarter_frame();
            self.triangle.quarter_frame();
            self.noise.quarter_frame();
        }
        if clocks.half {
            self.pulse[0].half_frame();
            self.pulse[1].half_frame();
            self.triangle.half_frame();
            self.noise.half_frame();
        }
        if cycle % 2 == GET_PARITY {
            self.pulse[0].clock_timer();
            self.pulse[1].clock_timer();
        }
        self.triangle.clock_timer();
        self.noise.clock_timer();
        self.dmc.tick(cycle);
        self.sum += self.mixed();
        if (cycle + 1).is_multiple_of(SAMPLE_CYCLES) {
            let s = (self.sum / SAMPLE_CYCLES as f64 * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
            self.sample = Some((s, s));
            self.sum = 0.0;
        }
    }
}

impl Component for Apu {
    fn save(&self, w: &mut Writer) {
        self.pulse[0].save(w);
        self.pulse[1].save(w);
        self.triangle.save(w);
        self.noise.save(w);
        self.dmc.save(w);
        self.frame.save(w);
        for &r in &self.regs {
            w.u8(r);
        }
        w.u64(self.sum.to_bits());
    }

    fn restore(&mut self, r: &mut Reader) {
        self.pulse[0].restore(r);
        self.pulse[1].restore(r);
        self.triangle.restore(r);
        self.noise.restore(r);
        self.dmc.restore(r);
        self.frame.restore(r);
        for v in &mut self.regs {
            *v = r.u8();
        }
        self.sum = f64::from_bits(r.u64());
        self.sample = None;
        self.mix_key = NO_MIX;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_table() {
        assert_eq!(LENGTHS[0x00], 10);
        assert_eq!(LENGTHS[0x01], 254);
        assert_eq!(LENGTHS[0x1F], 30);
        assert_eq!(LENGTHS[0x18], 192);
        assert_eq!(LENGTHS.iter().filter(|&&l| l % 2 == 1).count(), 0);
    }

    #[test]
    fn the_mixer_follows_the_formulas() {
        assert_eq!(mix(0, 0, 0, 0, 0), 0.0);
        assert!((mix(15, 15, 0, 0, 0) - 95.88 / (8128.0 / 30.0 + 100.0)).abs() < 1e-12);
        let full = mix(15, 15, 15, 15, 127);
        assert!(full > 0.99 && full < 1.02, "{full}");
        // non-linear: two pulses at 15 are less than twice one
        assert!(mix(15, 15, 0, 0, 0) < 2.0 * mix(15, 0, 0, 0, 0));
        // the table is the formula, bit for bit
        for (p, v) in PULSE_MIX.iter().enumerate().skip(1) {
            assert_eq!(v.to_bits(), (95.88 / (8128.0 / p as f64 + 100.0)).to_bits());
        }
        assert_eq!(PULSE_MIX[0], 0.0);
    }

    #[test]
    fn status_reads_the_lengths_and_clears_the_frame_irq() {
        let mut a = Apu::new();
        a.write(0x4015, 0x0F, 0);
        a.write(0x4003, 0x08, 0);
        a.write(0x400F, 0x08, 0);
        a.frame.irq = true;
        a.dmc.irq = true;
        assert_eq!(a.read_status(0x20), 0x20 | 0x01 | 0x08 | 0x40 | 0x80);
        assert_eq!(a.read_status(0x00), 0x01 | 0x08 | 0x80, "the frame flag cleared, the DMC's not");
        a.write(0x4015, 0x00, 0);
        assert_eq!(a.read_status(0x00), 0, "disabled: lengths 0, the DMC flag cleared by the write");
    }

    #[test]
    fn a_sample_every_40_cycles_is_the_mean_of_their_output() {
        let mut a = Apu::new();
        a.dmc.level = 127;
        let mut samples = vec![];
        for c in 0..120 {
            a.tick(c);
            if let Some(s) = a.sample.take() {
                samples.push((c, s));
            }
        }
        let v = (mix(0, 0, 15, 0, 127) * 32767.0).round() as i16;
        assert_eq!(samples, [(39, (v, v)), (79, (v, v)), (119, (v, v))]);
    }
}
