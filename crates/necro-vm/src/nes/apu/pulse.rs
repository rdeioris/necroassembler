//! The two pulse channels (the NESdev wiki's "APU Pulse" and "APU Sweep").
//!
//! - $4000/$4004 `DDLC VVVV`: duty, length counter halt (= envelope loop), constant volume, the
//!   volume or the envelope's period.
//! - $4001/$4005 `EPPP NSSS`: the sweep: enable, divider period, negate, shift.
//! - $4002/$4006: the timer's low 8 bits; $4003/$4007 `LLLL LTTT`: the length counter load and the
//!   timer's high 3 bits; the write restarts the envelope and the duty sequence.
//!
//! The 11-bit timer counts APU cycles (every other CPU cycle); each time it reloads, the 8-step
//! duty sequencer steps. **The sweep** computes a target period continuously: the period plus or
//! minus the period shifted right; pulse 1 negates in ones' complement (period - change - 1),
//! pulse 2 in two's complement, a negative sum clamped to 0. A period under 8 or a target over
//! $7FF mutes the channel, the sweep enabled or not. On a half frame the sweep's divider counts;
//! when it reaches 0 with the sweep enabled, a shift above 0 and the channel not muted, the period
//! becomes the target. A write to the sweep register reloads the divider on the next half frame.

use super::{Envelope, LENGTHS};
use crate::{Component, Reader, Writer};

const DUTY: [[u8; 8]; 4] =
    [[0, 1, 0, 0, 0, 0, 0, 0], [0, 1, 1, 0, 0, 0, 0, 0], [0, 1, 1, 1, 1, 0, 0, 0], [1, 0, 0, 1, 1, 1, 1, 1]];

/// A pulse channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pulse {
    /// Pulse 1 (ones' complement negate) or 2.
    pub ones_complement: bool,
    pub enabled: bool,
    pub duty: u8,
    /// The duty sequencer's step (0-7), counting down.
    pub step: u8,
    pub period: u16,
    pub timer: u16,
    pub length: u8,
    pub halt: bool,
    pub envelope: Envelope,
    pub sweep_enabled: bool,
    pub sweep_period: u8,
    pub sweep_negate: bool,
    pub sweep_shift: u8,
    pub sweep_divider: u8,
    pub sweep_reload: bool,
}

impl Pulse {
    pub fn new(ones_complement: bool) -> Pulse {
        Pulse { ones_complement, ..Pulse::default() }
    }

    /// A write to its register `reg` (0-3).
    pub fn write(&mut self, reg: u16, v: u8) {
        match reg {
            0 => {
                self.duty = v >> 6;
                self.halt = v & 0x20 != 0;
                self.envelope.write(v);
            }
            1 => {
                self.sweep_enabled = v & 0x80 != 0;
                self.sweep_period = (v >> 4) & 7;
                self.sweep_negate = v & 0x08 != 0;
                self.sweep_shift = v & 7;
                self.sweep_reload = true;
            }
            2 => self.period = (self.period & 0x700) | v as u16,
            _ => {
                self.period = (self.period & 0xFF) | ((v as u16 & 7) << 8);
                if self.enabled {
                    self.length = LENGTHS[(v >> 3) as usize];
                }
                self.step = 0;
                self.envelope.start = true;
            }
        }
    }

    /// $4015's bit for it: disabling clears the length counter.
    pub fn enable(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.length = 0;
        }
    }

    /// The sweep's target period.
    pub fn target(&self) -> u16 {
        let change = self.period >> self.sweep_shift;
        if !self.sweep_negate {
            self.period + change
        } else if self.ones_complement {
            self.period.saturating_sub(change + 1)
        } else {
            self.period - change
        }
    }

    /// The sweep mutes the channel.
    pub fn muted(&self) -> bool {
        self.period < 8 || self.target() > 0x7FF
    }

    /// An APU cycle of its timer.
    pub fn clock_timer(&mut self) {
        if self.timer == 0 {
            self.timer = self.period;
            self.step = (self.step + 7) & 7;
        } else {
            self.timer -= 1;
        }
    }

    pub fn quarter_frame(&mut self) {
        self.envelope.clock();
    }

    pub fn half_frame(&mut self) {
        if self.length > 0 && !self.halt {
            self.length -= 1;
        }
        if self.sweep_divider == 0 && self.sweep_enabled && self.sweep_shift > 0 && !self.muted() {
            self.period = self.target();
        }
        if self.sweep_divider == 0 || self.sweep_reload {
            self.sweep_divider = self.sweep_period;
            self.sweep_reload = false;
        } else {
            self.sweep_divider -= 1;
        }
    }

    /// Its output, 0-15.
    pub fn output(&self) -> u8 {
        if self.length == 0 || self.muted() || DUTY[self.duty as usize][self.step as usize] == 0 {
            0
        } else {
            self.envelope.volume()
        }
    }
}

impl Component for Pulse {
    fn save(&self, w: &mut Writer) {
        for b in
            [self.ones_complement, self.enabled, self.halt, self.sweep_enabled, self.sweep_negate, self.sweep_reload]
        {
            w.bool(b);
        }
        for v in [self.duty, self.step, self.length, self.sweep_period, self.sweep_shift, self.sweep_divider] {
            w.u8(v);
        }
        w.u16(self.period);
        w.u16(self.timer);
        self.envelope.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in [
            &mut self.ones_complement,
            &mut self.enabled,
            &mut self.halt,
            &mut self.sweep_enabled,
            &mut self.sweep_negate,
            &mut self.sweep_reload,
        ] {
            *b = r.bool();
        }
        for v in [
            &mut self.duty,
            &mut self.step,
            &mut self.length,
            &mut self.sweep_period,
            &mut self.sweep_shift,
            &mut self.sweep_divider,
        ] {
            *v = r.u8();
        }
        self.period = r.u16();
        self.timer = r.u16();
        self.envelope.restore(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sweep_negates_in_ones_complement_on_pulse_1_and_mutes() {
        let (mut p1, mut p2) = (Pulse::new(true), Pulse::new(false));
        for p in [&mut p1, &mut p2] {
            p.period = 0x100;
            p.write(1, 0x8B); // enabled, period 0, negate, shift 3
        }
        assert_eq!((p1.target(), p2.target()), (0x100 - 0x20 - 1, 0x100 - 0x20));
        // negate with shift 0: pulse 1's -1 clamps to 0, it doesn't mute
        p1.write(1, 0x08);
        assert_eq!((p1.target(), p1.muted()), (0, false));
        // a target over $7FF mutes, even with the sweep off
        p2.write(1, 0x01);
        p2.period = 0x700;
        assert!(p2.muted());
        p2.period = 7;
        assert!(p2.muted(), "a period under 8");
        p2.period = 0x400;
        p2.write(1, 0x02);
        assert!(!p2.muted());
    }

    #[test]
    fn the_sweep_updates_the_period_on_its_divider() {
        let mut p = Pulse::new(false);
        p.enable(true);
        p.write(2, 0x00);
        p.write(3, 0x01); // period $100
        p.write(1, 0x91); // enabled, divider period 1, shift 1

        // the divider is at 0: the period becomes the target, and the divider reloads 1
        p.half_frame();
        assert_eq!((p.period, p.sweep_divider), (0x180, 1));
        p.half_frame(); // 1 -> 0
        assert_eq!(p.period, 0x180);
        p.half_frame(); // at 0 again
        assert_eq!(p.period, 0x240);
    }

    #[test]
    fn the_length_counter_loads_only_when_enabled_and_counts_down() {
        let mut p = Pulse::new(false);
        p.write(3, 0x08); // index 1: 254
        assert_eq!(p.length, 0, "disabled");
        p.enable(true);
        p.write(3, 0x18); // index 3: 2
        assert_eq!(p.length, 2);
        p.half_frame();
        p.half_frame();
        p.half_frame();
        assert_eq!(p.length, 0);
        p.write(3, 0x08);
        p.enable(false);
        assert_eq!(p.length, 0);
    }
}
