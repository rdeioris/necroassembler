//! A SID voice's envelope generator (the 6581 datasheet; Bob Yannes' description of the chip): an
//! 8-bit level that the voice's waveform is multiplied by, stepped by a rate counter.
//!
//! **The rate counter** is 15 bits and counts every cycle. When it equals the period of the rate in
//! use (`timing::SID_RATE_PERIODS`, by the attack, decay or release nibble), it goes back to 0 and
//! the envelope takes a step. It isn't reset when the rate changes, so a period set below its count
//! makes it run through its 32,767 states and wrap before the next step: the "ADSR delay bug", up
//! to 33 ms (`timing::SID_RATE_LAST`: on the die an LFSR, so the wrap skips 0, ESTIMATE).
//!
//! **The phases.** Setting the gate starts the attack: the level rises by 1 each step, linearly,
//! to 255, then the decay starts. The decay steps down to the sustain level (the sustain nibble
//! repeated, $00-$FF in steps of $11) and stays there while the gate is set. Clearing the gate
//! starts the release, down to 0. The gate is the only trigger: the attack can start at any level
//! (from a release, it rises from where the release got to).
//!
//! **The exponential counter.** The decay and the release step down only once every N rate
//! periods, N set when the level reaches 255, 93, 54, 26, 14 or 6 (1, 2, 4, 8, 16, 30;
//! `timing::SID_EXP_PERIODS`), in either direction, which bends their line into the curve of a
//! discharging capacitor: they take three times as long as an attack at the same rate.
//!
//! **Zero.** A decay or release that reaches 0 stays there (it doesn't wrap) until the next
//! attack, as does one that starts at 0 (a gate set and cleared before the attack's first step). A sustain level raised above the level during the decay isn't climbed to: the decay
//! goes on, as the chip's compare is an equality, to 0 (ESTIMATE: as descriptions of the chip have
//! it).

use super::super::timing::{SID_EXP_PERIODS, SID_RATE_LAST, SID_RATE_PERIODS};

/// Where the envelope is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Attack,
    /// The decay, then the sustain once the level is down to it.
    DecaySustain,
    Release,
}

/// One voice's envelope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    /// The output, 0-255 (ENV3 reads voice 3's).
    pub level: u8,
    pub phase: Phase,
    /// The 15-bit rate counter.
    pub rate_counter: u16,
    /// Rate periods counted towards the next decay or release step, and how many make one.
    pub exp_counter: u8,
    pub exp_period: u8,
    /// Reached 0 in a decay or release: frozen until the next attack.
    pub hold_zero: bool,
    /// The four nibbles: attack, decay, sustain, release (from $D405/$D406).
    pub attack: u8,
    pub decay: u8,
    pub sustain: u8,
    pub release: u8,
}

impl Default for Envelope {
    /// At power-on: released at 0 (ESTIMATE: as the chip's reset leaves it).
    fn default() -> Envelope {
        Envelope {
            level: 0,
            phase: Phase::Release,
            rate_counter: 0,
            exp_counter: 0,
            exp_period: 1,
            hold_zero: true,
            attack: 0,
            decay: 0,
            sustain: 0,
            release: 0,
        }
    }
}

impl Envelope {
    /// The attack/decay register ($D405 and the like).
    pub fn set_ad(&mut self, v: u8) {
        self.attack = v >> 4;
        self.decay = v & 15;
    }

    /// The sustain/release register ($D406 and the like).
    pub fn set_sr(&mut self, v: u8) {
        self.sustain = v >> 4;
        self.release = v & 15;
    }

    /// The gate bit changed to `on`: the attack starts, or the release.
    pub fn gate(&mut self, on: bool) {
        if on {
            self.phase = Phase::Attack;
            self.hold_zero = false;
        } else {
            self.phase = Phase::Release;
        }
    }

    /// The level the decay stops at.
    pub fn sustain_level(&self) -> u8 {
        self.sustain * 0x11
    }

    /// The rate nibble in use.
    pub fn rate(&self) -> u8 {
        match self.phase {
            Phase::Attack => self.attack,
            Phase::DecaySustain => self.decay,
            Phase::Release => self.release,
        }
    }

    /// The phase's name: "attack", "decay", "sustain" or "release".
    pub fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Attack => "attack",
            Phase::DecaySustain if self.level == self.sustain_level() => "sustain",
            Phase::DecaySustain => "decay",
            Phase::Release => "release",
        }
    }

    /// One cycle.
    pub fn clock(&mut self) {
        self.rate_counter = if self.rate_counter == SID_RATE_LAST { 1 } else { self.rate_counter + 1 };
        if self.rate_counter != SID_RATE_PERIODS[self.rate() as usize] {
            return;
        }
        self.rate_counter = 0;
        if self.phase == Phase::Attack {
            self.level = self.level.saturating_add(1);
            if self.level == 0xFF {
                self.phase = Phase::DecaySustain;
            }
            self.set_exp_period();
            return;
        }
        self.exp_counter += 1;
        if self.exp_counter < self.exp_period {
            return;
        }
        self.exp_counter = 0;
        if self.hold_zero || (self.phase == Phase::DecaySustain && self.level == self.sustain_level()) {
            return;
        }
        if self.level == 0 {
            // a gate set and cleared before the attack's first step: already at 0, it holds
            self.hold_zero = true;
            return;
        }
        self.level -= 1;
        self.set_exp_period();
        self.hold_zero = self.level == 0;
    }

    /// The exponential counter's period, if the level is at one of its thresholds.
    fn set_exp_period(&mut self) {
        if let Some(&(_, p)) = SID_EXP_PERIODS.iter().find(|&&(l, _)| l == self.level) {
            self.exp_period = p;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cycles from the gate's change until `done` holds, checking every cycle.
    fn cycles_until(e: &mut Envelope, done: impl Fn(&Envelope) -> bool) -> u64 {
        let mut n = 0;
        while !done(e) {
            e.clock();
            n += 1;
            assert!(n < 50_000_000, "never");
        }
        n
    }

    /// The datasheet's attack times (at 1.0 MHz: a cycle is a microsecond), from 0 to 255: rate 2
    /// is 16 ms, rate 8 100 ms, rate 12 1 s. The first step comes a period after the gate, the
    /// rate counter having been at 0.
    #[test]
    fn the_attack_takes_the_datasheets_time() {
        for (rate, ms) in [(2, 16.0), (8, 100.0), (12, 1000.0)] {
            let mut e = Envelope::default();
            e.set_ad(rate << 4);
            e.gate(true);
            let n = cycles_until(&mut e, |e| e.level == 255);
            assert_eq!(n, 255 * SID_RATE_PERIODS[rate as usize] as u64);
            assert!((n as f64 / 1000.0 / ms - 1.0).abs() < 0.01, "attack {rate}: {n} cycles, not {ms} ms");
            assert_eq!(e.phase_name(), "decay");
        }
    }

    /// Decay 8 to sustain 10 ($AA), and after the gate release 8 to 0: the release from 255 takes
    /// 756 rate periods through the exponential counter (162 x 1, 39 x 2, 28 x 4, 12 x 8, 8 x 16,
    /// 6 x 30), 296,352 cycles, the datasheet's 300 ms within 2%.
    #[test]
    fn sustain_holds_and_release_reaches_zero_in_the_documented_time() {
        let mut e = Envelope::default();
        e.set_ad(0x08);
        e.set_sr(0xA8);
        e.gate(true);
        cycles_until(&mut e, |e| e.level == 255);
        // 255 down to 170: 85 steps of a period each (the exponential counter at 1 above 93)
        let n = cycles_until(&mut e, |e| e.level == 0xAA);
        assert_eq!(n, 85 * 392);
        assert_eq!(e.phase_name(), "sustain");
        for _ in 0..1_000_000 {
            e.clock();
        }
        assert_eq!(e.level, 0xAA, "held while the gate is set");
        // the release from the top
        let mut e = Envelope::default();
        e.set_ad(0x00);
        e.set_sr(0xF8);
        e.gate(true);
        cycles_until(&mut e, |e| e.level == 255);
        e.gate(false);
        let start = e.rate_counter as u64;
        let n = cycles_until(&mut e, |e| e.level == 0) + start;
        assert_eq!(n, 756 * 392);
        assert!((n as f64 / 300_000.0 - 1.0).abs() < 0.02, "{n}");
        for _ in 0..100_000 {
            e.clock();
        }
        assert_eq!((e.level, e.phase_name()), (0, "release"), "frozen at 0");
    }

    /// A gate set and cleared before the attack took its first step: the release starts at 0 and
    /// stays there (no wrap to 255).
    #[test]
    fn a_release_from_zero_stays_at_zero() {
        let mut e = Envelope::default();
        e.set_ad(0xF0); // attack 15: a step every 31,251 cycles
        e.gate(true);
        for _ in 0..100 {
            e.clock();
        }
        assert_eq!(e.level, 0);
        e.gate(false);
        for _ in 0..40_000 {
            e.clock();
            assert_eq!(e.level, 0);
        }
        assert!(e.hold_zero);
    }

    /// The rate counter isn't reset: a fast rate set while the counter is past its period waits
    /// for it to wrap through its 32,767 states.
    #[test]
    fn the_adsr_delay_bug() {
        let mut e = Envelope::default();
        e.set_sr(0x0F); // release 15: period 31,251
        e.level = 10;
        e.hold_zero = false;
        for _ in 0..1000 {
            e.clock();
        }
        assert_eq!(e.rate_counter, 1000);
        e.set_ad(0x00); // attack 0: period 9
        e.gate(true);
        let n = cycles_until(&mut e, |e| e.level == 11);
        assert_eq!(n, 32_767 - 1000 + 9);
        let n = cycles_until(&mut e, |e| e.level == 12);
        assert_eq!(n, 9, "then at its own rate");
    }
}
