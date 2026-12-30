//! The PSG, synthesised: Sega's SN76489 variant, three tone channels and a noise channel.
//!
//! It is clocked from the Z80's clock (the master clock / 15) and divides it by 16 again, so one
//! internal step comes every 16 calls of [`Psg::step`]. Each tone counter reloads from its 10-bit
//! period and counts one down per internal step; when it runs out it reloads and the channel's
//! output flips. A period of 0 counts as 1, and Sega's chip holds a tone high for periods 0 and 1
//! (a constant +1, the way sampled-volume tricks are played). MAME 0.276 and BlastEm 1.0 play
//! periods 0 and 1 the same way (tests/vm/genesis/sound_levels.s, `timing.rs`).
//!
//! The noise channel has a 16-bit shift register, starting at $8000. Its counter reloads from
//! $10, $20 or $40 (rates 0-2) or from tone 2's period (rate 3) and flips a flip-flop each time; the
//! register shifts on every other reload (so a shift takes twice the counter's period). White
//! noise feeds bits 0 and 3 XORed into bit 15, periodic noise feeds bit 0 alone; the output is
//! bit 0. Writing the noise control resets the register.
//!
//! The volumes are 2 dB steps down from the loudest (0), 15 is off. A channel's output is its
//! volume while high and 0 while low; [`Psg::output`] is the four channels' sum.
//!
//! Every internal step adds the output to a running sum and counts it, for the audio mixer to
//! average over its sample ([`Psg::take_average`]). The mixer takes the centred average
//! ([`Psg::take_centred`]): each channel counted as + its volume while high and − its volume while
//! low, so a channel's output swings around 0 (the DC of the unipolar output taken away, as the
//! console's output capacitor takes it), and a silent or constant one adds its level only.
//!
//! The Game Gear's chip has a stereo register (port $06, [`Psg::set_stereo`]): bit n+4 sends
//! channel n to the left, bit n to the right (0-2 the tones, 3 the noise). It powers up $FF, every
//! channel on both sides. [`Psg::output_lr`], [`Psg::take_average_lr`] and
//! [`Psg::take_centred_lr`] are the left and right versions of the mono output and averages, each
//! side the sum of the channels it is given; with $FF both sides are the mono values. The other
//! machines never write it.

use crate::{Component, Reader, Writer};

/// The Z80 clocks of one internal step.
pub const DIVIDER: u8 = 16;

/// The amplitude of each volume setting: 4096 at 0, 2 dB less for each step, 0 at 15.
pub const VOLUME: [i32; 16] = [4096, 3254, 2584, 2053, 1631, 1295, 1029, 817, 649, 516, 410, 325, 258, 205, 163, 0];

/// The initial and reset value of the noise's shift register.
const LFSR_START: u16 = 0x8000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Psg {
    /// The last latch byte.
    latch: u8,
    /// The tone periods (10 bits).
    period: [u16; 3],
    /// The noise control: bit 2 white (1) or periodic (0), bits 1-0 the rate.
    noise: u8,
    /// The volumes: tones 0-2 and the noise.
    volume: [u8; 4],
    /// The tone counters and their outputs.
    counter: [u16; 3],
    high: [bool; 3],
    /// The noise's counter, its flip-flop and its shift register.
    noise_counter: u16,
    noise_flip: bool,
    lfsr: u16,
    /// Z80 clocks since the last internal step.
    divider: u8,
    /// The outputs added up and counted since the last [`Psg::take_average`].
    pub sum: i64,
    pub count: u32,
    /// The centred outputs added up since the last take.
    pub centred_sum: i64,
    /// The Game Gear's stereo register: bit n+4 channel n to the left, bit n to the right.
    stereo: u8,
    /// The left and right outputs, and the centred ones, added up since the last take.
    pub sum_lr: [i64; 2],
    pub centred_lr: [i64; 2],
}

impl Default for Psg {
    fn default() -> Psg {
        Psg {
            latch: 0,
            period: [0; 3],
            noise: 0,
            volume: [15; 4],
            counter: [1; 3],
            high: [false; 3],
            noise_counter: 0x10,
            noise_flip: false,
            lfsr: LFSR_START,
            divider: 0,
            sum: 0,
            count: 0,
            centred_sum: 0,
            stereo: 0xFF,
            sum_lr: [0; 2],
            centred_lr: [0; 2],
        }
    }
}

impl Psg {
    /// A byte written to the chip: a latch byte (`1cctdddd`) or a data byte (`0xdddddd`).
    pub fn write(&mut self, v: u8) {
        if v & 0x80 != 0 {
            self.latch = v;
        }
        let ch = (self.latch >> 5 & 3) as usize;
        if self.latch & 0x10 != 0 {
            self.volume[ch] = v & 15;
        } else if ch == 3 {
            self.noise = v & 7;
            self.lfsr = LFSR_START;
        } else if v & 0x80 != 0 {
            self.period[ch] = self.period[ch] & 0x3F0 | (v & 15) as u16;
        } else {
            self.period[ch] = self.period[ch] & 15 | ((v & 0x3F) as u16) << 4;
        }
    }

    /// One Z80 clock: every 16th is an internal step.
    pub fn step(&mut self) {
        self.divider += 1;
        if self.divider < DIVIDER {
            return;
        }
        self.divider = 0;
        for ch in 0..3 {
            self.counter[ch] = self.counter[ch].saturating_sub(1);
            if self.counter[ch] == 0 {
                self.counter[ch] = self.period[ch].max(1);
                self.high[ch] = !self.high[ch];
            }
        }
        self.noise_counter = self.noise_counter.saturating_sub(1);
        if self.noise_counter == 0 {
            self.noise_counter = self.noise_period();
            self.noise_flip = !self.noise_flip;
            if self.noise_flip {
                let fb = if self.noise & 4 != 0 { (self.lfsr ^ self.lfsr >> 3) & 1 } else { self.lfsr & 1 };
                self.lfsr = self.lfsr >> 1 | fb << 15;
            }
        }
        let out = self.output();
        self.sum += out as i64;
        self.centred_sum += (2 * out - self.levels()) as i64;
        let (l, r) = self.output_lr();
        let (ll, lr) = self.levels_lr();
        self.sum_lr[0] += l as i64;
        self.sum_lr[1] += r as i64;
        self.centred_lr[0] += (2 * l - ll) as i64;
        self.centred_lr[1] += (2 * r - lr) as i64;
        self.count += 1;
    }

    /// The four channels' volumes added up: the output with every channel high.
    fn levels(&self) -> i32 {
        self.volume.iter().map(|&v| VOLUME[v as usize]).sum()
    }

    /// The volumes of the channels on each side added up: the left and right with every channel
    /// high.
    fn levels_lr(&self) -> (i32, i32) {
        let (mut l, mut r) = (0, 0);
        for ch in 0..4 {
            let level = VOLUME[self.volume[ch] as usize];
            if self.left(ch) {
                l += level;
            }
            if self.right(ch) {
                r += level;
            }
        }
        (l, r)
    }

    /// The Game Gear's stereo register (port $06).
    pub fn stereo(&self) -> u8 {
        self.stereo
    }

    /// A write to the Game Gear's stereo register: bit n+4 channel n to the left, bit n to the
    /// right.
    pub fn set_stereo(&mut self, v: u8) {
        self.stereo = v;
    }

    /// Whether channel `ch` (0-2 the tones, 3 the noise) goes to the left.
    fn left(&self, ch: usize) -> bool {
        self.stereo >> (ch + 4) & 1 != 0
    }

    /// Whether channel `ch` goes to the right.
    fn right(&self, ch: usize) -> bool {
        self.stereo >> ch & 1 != 0
    }

    /// Tone `ch`'s (0-2) period, 10 bits.
    pub fn period(&self, ch: usize) -> u16 {
        self.period[ch]
    }

    /// Channel `ch`'s volume (0 loudest, 15 off): tones 0-2, 3 the noise.
    pub fn volume(&self, ch: usize) -> u8 {
        self.volume[ch]
    }

    /// The noise control: bit 2 white, bits 1-0 the rate.
    pub fn noise(&self) -> u8 {
        self.noise
    }

    /// The last latch byte.
    pub fn latch(&self) -> u8 {
        self.latch
    }

    /// The noise counter's reload value.
    fn noise_period(&self) -> u16 {
        match self.noise & 3 {
            3 => self.period[2].max(1),
            r => 0x10 << r,
        }
    }

    /// Tone `ch`'s level: high for the constant +1 of periods 0 and 1.
    fn tone_high(&self, ch: usize) -> bool {
        self.period[ch] <= 1 || self.high[ch]
    }

    /// Channel `ch`'s output now (0-2 the tones, 3 the noise): its volume while high, 0 while low.
    fn channel_output(&self, ch: usize) -> i32 {
        let high = if ch < 3 { self.tone_high(ch) } else { self.lfsr & 1 != 0 };
        if high {
            VOLUME[self.volume[ch] as usize]
        } else {
            0
        }
    }

    /// The four channels' sum now.
    pub fn output(&self) -> i32 {
        (0..4).map(|ch| self.channel_output(ch)).sum()
    }

    /// The left and right outputs now: each the sum of the channels the stereo register gives it.
    pub fn output_lr(&self) -> (i32, i32) {
        let (mut l, mut r) = (0, 0);
        for ch in 0..4 {
            let out = self.channel_output(ch);
            if self.left(ch) {
                l += out;
            }
            if self.right(ch) {
                r += out;
            }
        }
        (l, r)
    }

    /// The sums and count start again.
    fn clear_sums(&mut self) {
        self.sum = 0;
        self.count = 0;
        self.centred_sum = 0;
        self.sum_lr = [0; 2];
        self.centred_lr = [0; 2];
    }

    /// The average output since the last call (the current output if no step has run since), and
    /// the sum and count start again.
    pub fn take_average(&mut self) -> i32 {
        let avg = if self.count == 0 { self.output() } else { (self.sum / self.count as i64) as i32 };
        self.clear_sums();
        avg
    }

    /// The left and right average outputs since the last take, as [`Psg::take_average`].
    pub fn take_average_lr(&mut self) -> (i32, i32) {
        let avg = if self.count == 0 {
            self.output_lr()
        } else {
            let n = self.count as i64;
            ((self.sum_lr[0] / n) as i32, (self.sum_lr[1] / n) as i32)
        };
        self.clear_sums();
        avg
    }

    /// The centred average since the last take (the current centred output if no step has run
    /// since), from −16384 to 16384, and the sums and count start again.
    pub fn take_centred(&mut self) -> i32 {
        let avg = if self.count == 0 {
            2 * self.output() - self.levels()
        } else {
            (self.centred_sum / self.count as i64) as i32
        };
        self.clear_sums();
        avg
    }

    /// The left and right centred averages since the last take, as [`Psg::take_centred`]: each
    /// side's channels counted + their volume while high and − while low.
    pub fn take_centred_lr(&mut self) -> (i32, i32) {
        let avg = if self.count == 0 {
            let ((l, r), (ll, lr)) = (self.output_lr(), self.levels_lr());
            (2 * l - ll, 2 * r - lr)
        } else {
            let n = self.count as i64;
            ((self.centred_lr[0] / n) as i32, (self.centred_lr[1] / n) as i32)
        };
        self.clear_sums();
        avg
    }
}

impl Component for Psg {
    fn save(&self, w: &mut Writer) {
        w.u8(self.latch);
        for p in self.period {
            w.u16(p);
        }
        w.u8(self.noise);
        w.bytes(&self.volume);
        for c in self.counter {
            w.u16(c);
        }
        for h in self.high {
            w.bool(h);
        }
        w.u16(self.noise_counter);
        w.bool(self.noise_flip);
        w.u16(self.lfsr);
        w.u8(self.divider);
        w.u64(self.sum as u64);
        w.u32(self.count);
        w.u64(self.centred_sum as u64);
        w.u8(self.stereo);
        for v in self.sum_lr.iter().chain(&self.centred_lr) {
            w.u64(*v as u64);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.latch = r.u8();
        for p in self.period.iter_mut() {
            *p = r.u16();
        }
        self.noise = r.u8();
        self.volume.copy_from_slice(r.bytes());
        for c in self.counter.iter_mut() {
            *c = r.u16();
        }
        for h in self.high.iter_mut() {
            *h = r.bool();
        }
        self.noise_counter = r.u16();
        self.noise_flip = r.bool();
        self.lfsr = r.u16();
        self.divider = r.u8();
        self.sum = r.u64() as i64;
        self.count = r.u32();
        self.centred_sum = r.u64() as i64;
        self.stereo = r.u8();
        for v in self.sum_lr.iter_mut().chain(self.centred_lr.iter_mut()) {
            *v = r.u64() as i64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run `n` internal steps.
    fn run(p: &mut Psg, n: u32) {
        for _ in 0..n * DIVIDER as u32 {
            p.step();
        }
    }

    fn tone_0(p: &mut Psg, period: u16, volume: u8) {
        p.write(0x80 | (period & 15) as u8);
        p.write((period >> 4) as u8);
        p.write(0x90 | volume);
    }

    #[test]
    fn a_tone_of_period_254_toggles_every_254_psg_clocks() {
        let mut p = Psg::default();
        tone_0(&mut p, 254, 0);
        // the counter starts at 1: the first reload comes at once, then every 254 internal steps
        run(&mut p, 1);
        let start = p.high[0];
        for _ in 0..3 {
            run(&mut p, 253);
            assert_eq!(p.high[0], start);
            run(&mut p, 1);
            assert_ne!(p.high[0], start);
            let start2 = p.high[0];
            run(&mut p, 253);
            assert_eq!(p.high[0], start2);
            run(&mut p, 1);
            assert_eq!(p.high[0], start);
        }
        // and the steps take 16 Z80 clocks each
        let mut q = Psg::default();
        tone_0(&mut q, 254, 0);
        for _ in 0..DIVIDER - 1 {
            q.step();
        }
        assert_eq!((q.count, q.divider), (0, DIVIDER - 1));
        q.step();
        assert_eq!(q.count, 1);
    }

    #[test]
    fn the_volume_table_is_2_db_steps_with_15_off() {
        for v in 0..15 {
            let ideal = 4096.0 * 10f64.powf(-0.1 * v as f64);
            assert!((VOLUME[v] as f64 - ideal).abs() <= 0.6, "volume {v}");
        }
        assert_eq!(VOLUME[0], 4096);
        assert_eq!(VOLUME[15], 0);
        let mut p = Psg::default();
        assert_eq!(p.output(), 0);
        // period 0 is a constant +1: the output is the volume
        for v in 0..16 {
            p.write(0x90 | v);
            assert_eq!(p.output(), VOLUME[v as usize]);
        }
    }

    #[test]
    fn periods_0_and_1_hold_a_constant_high_and_the_others_swing() {
        let mut p = Psg::default();
        for period in [0, 1] {
            tone_0(&mut p, period, 0);
            for _ in 0..40 {
                run(&mut p, 1);
                assert_eq!(p.output(), 4096);
            }
        }
        tone_0(&mut p, 2, 0);
        let seen: Vec<i32> = (0..8)
            .map(|_| {
                run(&mut p, 1);
                p.output()
            })
            .collect();
        assert!(seen.contains(&0) && seen.contains(&4096));
    }

    /// The register's reference sequence from $8000.
    #[test]
    fn white_noise_starts_with_the_documented_sequence() {
        let mut p = Psg::default();
        p.write(0xE4); // white, rate 0
        p.write(0xF0); // noise volume 0
        let mut got = vec![];
        let mut last_flip = p.noise_flip;
        while got.len() < 32 {
            got.push((p.lfsr & 1) as u8);
            // advance to the next shift
            loop {
                run(&mut p, 1);
                if p.noise_flip != last_flip {
                    last_flip = p.noise_flip;
                    if p.noise_flip {
                        break;
                    }
                }
            }
        }
        // $8000 shifted with bit 0 ^ bit 3 fed into bit 15: 15 zeros, a one, 12 zeros, 1001
        let want = "00000000000000010000000000001001";
        let got: String = got.iter().map(|b| char::from(b'0' + b)).collect();
        assert_eq!(got, want);
        // the output follows bit 0 at the noise volume
        assert_eq!(p.output() > 0, p.lfsr & 1 != 0);
    }

    #[test]
    fn periodic_noise_repeats_after_16_shifts_and_the_rate_follows_tone_2() {
        let mut p = Psg::default();
        p.write(0xE0); // periodic, rate 0
        let mut seq = vec![];
        let mut shifts = 0;
        let mut flip = p.noise_flip;
        while shifts < 40 {
            seq.push((p.lfsr & 1) as u8);
            loop {
                run(&mut p, 1);
                if p.noise_flip != flip {
                    flip = p.noise_flip;
                    if flip {
                        break;
                    }
                }
            }
            shifts += 1;
        }
        // a single 1 walking round the 16 bits
        let one_period = [0u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        assert_eq!(&seq[..16], &one_period);
        assert_eq!(&seq[..16], &seq[16..32]);
        // the rates: counter reloads of $10, $20, $40, then tone 2's period
        for (v, want) in [(0xE0, 0x10), (0xE1, 0x20), (0xE2, 0x40)] {
            p.write(v);
            assert_eq!(p.noise_period(), want);
        }
        p.write(0xC0 | 0x0B);
        p.write(0x02); // tone 2 period $2B
        p.write(0xE3);
        assert_eq!(p.noise_period(), 0x2B);
    }

    #[test]
    fn writing_the_noise_control_resets_the_register() {
        let mut p = Psg::default();
        p.write(0xE5);
        run(&mut p, 200);
        assert_ne!(p.lfsr, 0x8000);
        p.write(0xE5);
        assert_eq!(p.lfsr, 0x8000);
    }

    #[test]
    fn the_latch_and_data_bytes_set_periods_volumes_and_noise() {
        let mut p = Psg::default();
        for b in [0x8C, 0x1A, 0xBA, 0xE5, 0xDF, 0xC1, 0x02] {
            p.write(b);
        }
        assert_eq!((p.period[0], p.period[2]), (0x1AC, 0x21));
        assert_eq!((p.volume[1], p.volume[2], p.noise), (10, 15, 5));
        // a data byte after a volume latch sets the volume again
        p.write(0x95);
        p.write(0x03);
        assert_eq!(p.volume[0], 3);
    }

    #[test]
    fn the_average_is_the_sum_over_the_steps() {
        let mut p = Psg::default();
        tone_0(&mut p, 0, 0);
        run(&mut p, 4);
        assert_eq!((p.sum, p.count), (4 * 4096, 4));
        assert_eq!(p.take_average(), 4096);
        assert_eq!((p.sum, p.count), (0, 0));
        assert_eq!(p.take_average(), 4096); // no steps: the current output
    }

    #[test]
    fn the_centred_average_swings_around_zero() {
        let mut p = Psg::default();
        assert_eq!(p.take_centred(), 0, "silent");
        // a held tone (period 0) is its level; the noise is silent
        tone_0(&mut p, 0, 0);
        run(&mut p, 4);
        assert_eq!(p.take_centred(), 4096);
        assert_eq!((p.sum, p.count, p.centred_sum), (0, 0, 0));
        // a square of period 8 at volume 2: +2584 for 8 steps, −2584 for 8
        tone_0(&mut p, 8, 2);
        let mut levels = vec![];
        for _ in 0..32 {
            run(&mut p, 1);
            levels.push(p.take_centred());
        }
        assert!(levels.iter().all(|&v| v == 2584 || v == -2584), "{levels:?}");
        assert_eq!(levels.iter().sum::<i32>(), 0, "no DC over whole periods");
        run(&mut p, 16);
        assert_eq!(p.take_centred(), 0, "the average over a whole period");
    }

    #[test]
    fn save_and_restore_mid_period_replay_identically() {
        let mut a = Psg::default();
        tone_0(&mut a, 37, 2);
        a.write(0xE5);
        a.write(0xF1);
        a.set_stereo(0x9C);
        for _ in 0..1234 {
            a.step();
        }
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Psg::default();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!(a, b);
        assert_eq!(b.stereo(), 0x9C);
        for _ in 0..50_000 {
            a.step();
            b.step();
            assert_eq!(a.output(), b.output());
            assert_eq!(a.output_lr(), b.output_lr());
        }
        assert_eq!(a, b);
        assert_eq!(a.take_centred_lr(), b.take_centred_lr());
    }

    /// Every channel at volume 0: tones 0-2 held high (period 0), the noise's bit 0 set.
    fn all_channels_high() -> Psg {
        let mut p = Psg::default();
        for ch in 0..4u8 {
            p.write(0x90 | ch << 5);
        }
        p.lfsr = 1;
        p
    }

    #[test]
    fn the_stereo_register_sends_each_channel_to_its_sides() {
        let mut p = all_channels_high();
        assert_eq!(p.stereo(), 0xFF, "power-up: every channel on both sides");
        for ch in 0..4 {
            p.set_stereo(0x10 << ch);
            assert_eq!(p.output_lr(), (4096, 0), "channel {ch} left only");
            assert_eq!(p.take_centred_lr(), (4096, 0));
            p.set_stereo(1 << ch);
            assert_eq!(p.output_lr(), (0, 4096), "channel {ch} right only");
            assert_eq!(p.take_average_lr(), (0, 4096));
        }
        p.set_stereo(0);
        assert_eq!(p.output_lr(), (0, 0));
        // tone 1 at volume 2 left, tone 0 right, the noise both sides
        p.write(0xB2);
        p.set_stereo(0x20 | 0x01 | 0x88);
        assert_eq!(p.output_lr(), (2584 + 4096, 4096 + 4096));
        assert_eq!(p.output(), 3 * 4096 + 2584, "mono ignores the register");
        // a channel low counts − its volume on its sides in the centred average
        p.lfsr = 0;
        p.set_stereo(0x80);
        assert_eq!(p.take_centred_lr(), (-4096, 0));
    }

    #[test]
    fn with_stereo_ff_both_sides_are_the_mono_output() {
        let mut p = Psg::default();
        tone_0(&mut p, 37, 2);
        for b in [0xA5, 0x07, 0xB4, 0xC9, 0x11, 0xD7, 0xE4, 0xF3] {
            p.write(b);
        }
        for i in 0..20_000 {
            p.step();
            let out = p.output();
            assert_eq!(p.output_lr(), (out, out));
            assert_eq!((p.sum_lr, p.centred_lr), ([p.sum; 2], [p.centred_sum; 2]));
            if i % 77 == 0 {
                let mut q = p.clone();
                let avg = p.take_average();
                assert_eq!(q.take_average_lr(), (avg, avg));
                for _ in 0..37 {
                    p.step();
                }
                let mut q = p.clone();
                let c = p.take_centred();
                assert_eq!(q.take_centred_lr(), (c, c));
            }
        }
    }
}
