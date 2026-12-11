//! The triangle channel (the NESdev wiki's "APU Triangle").
//!
//! - $4008 `CRRR RRRR`: the control flag (length counter halt, and the linear counter's reload flag
//!   kept), the linear counter's reload value.
//! - $400A: the timer's low 8 bits; $400B `LLLL LTTT`: the length counter load, the timer's high 3
//!   bits; the write sets the linear counter's reload flag.
//!
//! The timer counts CPU cycles; each time it reloads, with both the length and the linear
//! counters above 0, the 32-step sequencer (15 down to 0, 0 up to 15) steps. Silenced, it holds
//! its step, so the output stays at its last level. On a quarter frame the linear counter reloads
//! if its flag is set, or counts down; the flag clears then unless the control flag is set.

use super::LENGTHS;
use crate::{Component, Reader, Writer};

/// The triangle channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Triangle {
    pub enabled: bool,
    pub control: bool,
    pub linear_period: u8,
    pub linear: u8,
    pub linear_reload: bool,
    pub period: u16,
    pub timer: u16,
    /// The sequencer's step (0-31).
    pub step: u8,
    pub length: u8,
}

impl Triangle {
    /// A write to its register `reg` (0, 2 or 3; $4009 does nothing).
    pub fn write(&mut self, reg: u16, v: u8) {
        match reg {
            0 => {
                self.control = v & 0x80 != 0;
                self.linear_period = v & 0x7F;
            }
            2 => self.period = (self.period & 0x700) | v as u16,
            3 => {
                self.period = (self.period & 0xFF) | ((v as u16 & 7) << 8);
                if self.enabled {
                    self.length = LENGTHS[(v >> 3) as usize];
                }
                self.linear_reload = true;
            }
            _ => {}
        }
    }

    pub fn enable(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.length = 0;
        }
    }

    /// A CPU cycle of its timer.
    pub fn clock_timer(&mut self) {
        if self.timer == 0 {
            self.timer = self.period;
            if self.length > 0 && self.linear > 0 {
                self.step = (self.step + 1) & 31;
            }
        } else {
            self.timer -= 1;
        }
    }

    pub fn quarter_frame(&mut self) {
        if self.linear_reload {
            self.linear = self.linear_period;
        } else if self.linear > 0 {
            self.linear -= 1;
        }
        if !self.control {
            self.linear_reload = false;
        }
    }

    pub fn half_frame(&mut self) {
        if self.length > 0 && !self.control {
            self.length -= 1;
        }
    }

    /// Its output, 0-15.
    pub fn output(&self) -> u8 {
        if self.step < 16 {
            15 - self.step
        } else {
            self.step - 16
        }
    }
}

impl Component for Triangle {
    fn save(&self, w: &mut Writer) {
        for b in [self.enabled, self.control, self.linear_reload] {
            w.bool(b);
        }
        for v in [self.linear_period, self.linear, self.step, self.length] {
            w.u8(v);
        }
        w.u16(self.period);
        w.u16(self.timer);
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in [&mut self.enabled, &mut self.control, &mut self.linear_reload] {
            *b = r.bool();
        }
        for v in [&mut self.linear_period, &mut self.linear, &mut self.step, &mut self.length] {
            *v = r.u8();
        }
        self.period = r.u16();
        self.timer = r.u16();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_steps_only_with_both_counters_running() {
        let mut t = Triangle::default();
        t.enable(true);
        t.write(0, 0x05);
        t.write(2, 0x00);
        t.write(3, 0x00); // period 0, length 10, reload flag
        t.clock_timer();
        assert_eq!(t.step, 0, "the linear counter is 0 until a quarter frame");
        t.quarter_frame();
        assert_eq!((t.linear, t.linear_reload), (5, false));
        t.clock_timer();
        t.clock_timer();
        assert_eq!((t.step, t.output()), (2, 13));
        for _ in 0..5 {
            t.quarter_frame();
        }
        t.clock_timer();
        assert_eq!(t.step, 2, "the linear counter ran out: it holds");
    }
}
