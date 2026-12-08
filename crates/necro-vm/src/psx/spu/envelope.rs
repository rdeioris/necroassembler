//! The SPU's envelope engine (psx-spx, "SPU ADSR Generator"), shared by the voices' ADSR and the
//! volume sweeps. A rate is a mode (linear or exponential), a direction, a phase (negative
//! sweeps), a shift 0..31 and a step 0..3 (+7..+4 increasing, -8..-5 decreasing). Each 44.1 kHz
//! tick adds a counter increment `8000h >> max(0, shift-11)`; when the counter reaches bit 15 it
//! goes back to 0 and the level moves by `(7-step) << max(0, 11-shift)` (negated when
//! decreasing). Exponential decrease scales the step by level/8000h (an arithmetic shift, so it
//! still reaches 0); exponential increase above 6000h is slower (step >> 2 below shift 10,
//! increment >> 2 from 11, both >> 1 at 10). A rate of all ones (shift 31, step 3) never steps.
//!
//! ADSR: key on starts attack (increasing, exponential if ADSR1 bit 15) at level 0 up to 7FFFh;
//! decay (exponential decrease, shift ADSR1 bits 4-7, step -8) down to the sustain level
//! (ADSR1 bits 0-3 + 1) * 800h; sustain (ADSR2 bits 6-15) until key off; release (ADSR2 bits
//! 0-5, step -8) down to 0, then off.

use crate::{Reader, Writer};

/// One envelope rate: how often and by how much the level moves.
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub exp: bool,
    pub dec: bool,
    pub neg: bool,
    pub shift: u8,
    pub step: u8,
}

/// One tick of the envelope at `level`; returns the new level.
pub fn step(level: i16, counter: &mut u16, r: Rate) -> i16 {
    let shift = r.shift as i32;
    let mut st: i32 = 7 - r.step as i32;
    if r.dec != r.neg {
        st = !st;
    }
    st <<= (11 - shift).max(0);
    let mut ci: i32 = 0x8000 >> (shift - 11).max(0);
    let lv = level as i32;
    if r.exp && !r.dec && lv > 0x6000 {
        if shift < 10 {
            st >>= 2;
        } else if shift >= 11 {
            ci >>= 2;
        } else {
            st >>= 1;
            ci >>= 1;
        }
    } else if r.exp && r.dec {
        // psx-spx's AdsrStep*AdsrLevel/8000h as an arithmetic shift: it rounds toward -inf, so
        // every step moves the level by at least 1 and a decrease reaches 0.
        st = (st * lv) >> 15;
    }
    if (r.step as i32 | (shift << 2)) != 0x7F {
        ci = ci.max(1);
    }
    let next = *counter as i32 + ci;
    if next & 0x8000 == 0 {
        *counter = next as u16;
        return level;
    }
    *counter = 0;
    let v = lv + st;
    (if !r.dec {
        v.clamp(-0x8000, 0x7FFF)
    } else if r.neg {
        v.clamp(-0x8000, 0)
    } else {
        v.max(0)
    }) as i16
}

/// Where a voice is in its ADSR envelope.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Phase {
    Attack,
    Decay,
    Sustain,
    Release,
    #[default]
    Off,
}

impl Phase {
    /// The phase's lowercase name, for the debugger.
    pub fn name(self) -> &'static str {
        ["attack", "decay", "sustain", "release", "off"][self as usize]
    }
}

/// A voice's ADSR envelope generator.
#[derive(Clone, Copy, Default, Debug)]
pub struct Adsr {
    pub phase: Phase,
    pub level: i16,
    pub counter: u16,
}

impl Adsr {
    /// Starts the attack phase from level 0.
    pub fn key_on(&mut self) {
        *self = Adsr { phase: Phase::Attack, level: 0, counter: 0 };
    }

    /// Starts the release phase unless the voice is already off.
    pub fn key_off(&mut self) {
        if self.phase != Phase::Off {
            self.phase = Phase::Release;
            self.counter = 0;
        }
    }

    /// One 44.1 kHz tick with the voice's ADSR1 and ADSR2 registers.
    pub fn tick(&mut self, adsr1: u16, adsr2: u16) {
        let rate = match self.phase {
            Phase::Off => return,
            Phase::Attack => Rate {
                exp: adsr1 & 0x8000 != 0,
                dec: false,
                neg: false,
                shift: ((adsr1 >> 10) & 31) as u8,
                step: ((adsr1 >> 8) & 3) as u8,
            },
            Phase::Decay => Rate { exp: true, dec: true, neg: false, shift: ((adsr1 >> 4) & 15) as u8, step: 0 },
            Phase::Sustain => Rate {
                exp: adsr2 & 0x8000 != 0,
                dec: adsr2 & 0x4000 != 0,
                neg: false,
                shift: ((adsr2 >> 8) & 31) as u8,
                step: ((adsr2 >> 6) & 3) as u8,
            },
            Phase::Release => {
                Rate { exp: adsr2 & 0x20 != 0, dec: true, neg: false, shift: (adsr2 & 31) as u8, step: 0 }
            }
        };
        self.level = step(self.level, &mut self.counter, rate);
        let sustain = (((adsr1 & 15) as i32 + 1) * 0x800).min(0x7FFF) as i16;
        let next = match self.phase {
            Phase::Attack if self.level == 0x7FFF => Phase::Decay,
            Phase::Decay if self.level <= sustain => Phase::Sustain,
            Phase::Release if self.level <= 0 => Phase::Off,
            p => p,
        };
        if next != self.phase {
            self.phase = next;
            self.counter = 0;
            if next == Phase::Off {
                self.level = 0;
            }
        }
    }

    /// Writes the envelope state to a save state.
    pub fn save(&self, w: &mut Writer) {
        w.u8(self.phase as u8);
        w.u16(self.level as u16);
        w.u16(self.counter);
    }

    /// Reads the envelope state back from a save state.
    pub fn restore(&mut self, r: &mut Reader) {
        self.phase = [Phase::Attack, Phase::Decay, Phase::Sustain, Phase::Release, Phase::Off][r.u8() as usize];
        self.level = r.u16() as i16;
        self.counter = r.u16();
    }
}

/// A volume register's current level: fixed (bit 15 clear: level = bits 0-14 << 1) or a sweep
/// (bit 15 set: bit 14 exponential, 13 decreasing, 12 negative phase, 2-6 shift, 0-1 step).
#[derive(Clone, Copy, Default, Debug)]
pub struct Sweep {
    pub level: i16,
    pub counter: u16,
}

impl Sweep {
    /// One 44.1 kHz tick with the volume register `reg`.
    pub fn tick(&mut self, reg: u16) {
        if reg & 0x8000 == 0 {
            self.level = (reg << 1) as i16;
            self.counter = 0;
            return;
        }
        let r = Rate {
            exp: reg & 0x4000 != 0,
            dec: reg & 0x2000 != 0,
            neg: reg & 0x1000 != 0,
            shift: ((reg >> 2) & 31) as u8,
            step: (reg & 3) as u8,
        };
        self.level = step(self.level, &mut self.counter, r);
    }

    /// Writes the sweep state to a save state.
    pub fn save(&self, w: &mut Writer) {
        w.u16(self.level as u16);
        w.u16(self.counter);
    }

    /// Reads the sweep state back from a save state.
    pub fn restore(&mut self, r: &mut Reader) {
        self.level = r.u16() as i16;
        self.counter = r.u16();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks_until(a: &mut Adsr, adsr1: u16, adsr2: u16, until: impl Fn(&Adsr) -> bool) -> u32 {
        (1..=2_000_000)
            .find(|_| {
                a.tick(adsr1, adsr2);
                until(a)
            })
            .expect("never")
    }

    #[test]
    fn linear_attack_at_shift_0_step_0_adds_7_shifted_11_each_tick() {
        let mut a = Adsr::default();
        a.key_on();
        a.tick(0x0000, 0);
        assert_eq!(a.level, 7 << 11);
        assert_eq!(a.phase, Phase::Attack);
    }

    #[test]
    fn attack_reaches_7fff_then_decays_to_the_sustain_level() {
        let mut a = Adsr::default();
        a.key_on();
        ticks_until(&mut a, 0x0007, 0, |a| a.phase == Phase::Decay);
        assert_eq!(a.level, 0x7FFF);
        ticks_until(&mut a, 0x0007, 0, |a| a.phase == Phase::Sustain);
        assert!(a.level <= 0x4000, "{:X}", a.level);
    }

    #[test]
    fn slow_rates_step_only_every_so_many_ticks() {
        let mut a = Adsr::default();
        a.key_on();
        let r = Rate { exp: false, dec: false, neg: false, shift: 13, step: 0 };
        let mut c = a.counter;
        let l: Vec<i16> = (0..4).map(|_| step(0, &mut c, r)).collect();
        assert_eq!(l, vec![0, 0, 0, 7]);
    }

    #[test]
    fn exponential_increase_slows_above_6000h() {
        let r = Rate { exp: true, dec: false, neg: false, shift: 0, step: 0 };
        let mut c = 0;
        assert_eq!(step(0x4000, &mut c, r), 0x4000 + (7 << 11));
        assert_eq!(step(0x6001, &mut c, r), 0x6001 + ((7 << 11) >> 2));
    }

    #[test]
    fn exponential_decrease_is_proportional_to_the_level() {
        let r = Rate { exp: true, dec: true, neg: false, shift: 0, step: 0 };
        let mut c = 0;
        assert_eq!(step(0x4000, &mut c, r), 0x4000 - 8192);
    }

    #[test]
    fn release_goes_to_0_and_the_voice_is_off() {
        let mut a = Adsr { phase: Phase::Sustain, level: 0x3000, counter: 0 };
        a.key_off();
        ticks_until(&mut a, 0, 0, |a| a.phase == Phase::Off);
        assert_eq!(a.level, 0);
    }

    #[test]
    fn an_exponential_release_reaches_0_and_the_voice_is_off() {
        let mut a = Adsr { phase: Phase::Sustain, level: 0x3000, counter: 0 };
        a.key_off();
        ticks_until(&mut a, 0, 0x0020, |a| a.phase == Phase::Off);
        assert_eq!(a.level, 0);
    }

    #[test]
    fn an_exponential_decay_at_shift_11_to_15_reaches_sustain_level_0() {
        for shift in 11..=15u16 {
            let mut a = Adsr { phase: Phase::Decay, level: 0x7FFF, counter: 0 };
            ticks_until(&mut a, shift << 4, 0, |a| a.phase == Phase::Sustain);
            assert!(a.level <= 0x800, "shift {shift}: {:X}", a.level);
        }
    }

    #[test]
    fn an_exponential_decrease_sweep_reaches_0() {
        for shift in [0u16, 11, 15] {
            let mut s = Sweep { level: 0x7FFE, counter: 0 };
            let reg = 0xE000 | shift << 2;
            (0..2_000_000).find(|_| {
                s.tick(reg);
                s.level == 0
            });
            assert_eq!(s.level, 0, "shift {shift}");
        }
    }

    #[test]
    fn sustain_follows_its_direction_until_key_off() {
        let mut a = Adsr { phase: Phase::Sustain, level: 0x1000, counter: 0 };
        a.tick(0, 0x0000);
        assert_eq!(a.level, 0x1000 + (7 << 11));
        let mut a = Adsr { phase: Phase::Sustain, level: 0x1000, counter: 0 };
        a.tick(0, 0x4000);
        assert_eq!(a.level, 0);
    }

    #[test]
    fn a_volume_in_fixed_mode_is_twice_the_register() {
        let mut s = Sweep::default();
        s.tick(0x3FFF);
        assert_eq!(s.level, 0x7FFE);
        s.tick(0x4000);
        assert_eq!(s.level, -0x8000);
    }

    #[test]
    fn a_sweep_steps_from_the_current_volume() {
        let mut s = Sweep { level: 0x1000, counter: 0 };
        s.tick(0x8000);
        assert_eq!(s.level, 0x1000 + (7 << 11));
        s.tick(0xA000);
        assert_eq!(s.level, 0x0800);
    }
}
