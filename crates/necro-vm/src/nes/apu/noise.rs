//! The noise channel (the NESdev wiki's "APU Noise").
//!
//! - $400C `--LC VVVV`: length counter halt (= envelope loop), constant volume, volume/envelope.
//! - $400E `M--- PPPP`: the mode, the period (`timing::NOISE_PERIODS`, in CPU cycles).
//! - $400F `LLLL L---`: the length counter load; the write restarts the envelope.
//!
//! A 15-bit shift register, 1 at power-on, shifts right each time the timer reloads: the new bit
//! 14 is bit 0 XOR bit 1, or bit 0 XOR bit 6 in mode 1 (93- or 31-step sequences). The channel is
//! silent while bit 0 is 1.

use super::{Envelope, LENGTHS};
use crate::nes::timing::NOISE_PERIODS;
use crate::{Component, Reader, Writer};

/// The noise channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Noise {
    pub enabled: bool,
    pub halt: bool,
    pub envelope: Envelope,
    pub mode: bool,
    /// The period's index (0-15).
    pub rate: u8,
    /// The timer, in CPU cycles.
    pub timer: u16,
    pub shift: u16,
    pub length: u8,
}

impl Default for Noise {
    fn default() -> Noise {
        Noise {
            enabled: false,
            halt: false,
            envelope: Envelope::default(),
            mode: false,
            rate: 0,
            timer: 0,
            shift: 1,
            length: 0,
        }
    }
}

impl Noise {
    /// A write to its register `reg` (0, 2 or 3; $400D does nothing).
    pub fn write(&mut self, reg: u16, v: u8) {
        match reg {
            0 => {
                self.halt = v & 0x20 != 0;
                self.envelope.write(v);
            }
            2 => {
                self.mode = v & 0x80 != 0;
                self.rate = v & 0x0F;
            }
            3 => {
                if self.enabled {
                    self.length = LENGTHS[(v >> 3) as usize];
                }
                self.envelope.start = true;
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
            self.timer = NOISE_PERIODS[self.rate as usize] - 1;
            let other = if self.mode { 6 } else { 1 };
            let feedback = (self.shift ^ (self.shift >> other)) & 1;
            self.shift = (self.shift >> 1) | feedback << 14;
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
    }

    /// Its output, 0-15.
    pub fn output(&self) -> u8 {
        if self.length == 0 || self.shift & 1 != 0 {
            0
        } else {
            self.envelope.volume()
        }
    }
}

impl Component for Noise {
    fn save(&self, w: &mut Writer) {
        for b in [self.enabled, self.halt, self.mode] {
            w.bool(b);
        }
        w.u8(self.rate);
        w.u8(self.length);
        w.u16(self.timer);
        w.u16(self.shift);
        self.envelope.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in [&mut self.enabled, &mut self.halt, &mut self.mode] {
            *b = r.bool();
        }
        self.rate = r.u8();
        self.length = r.u8();
        self.timer = r.u16();
        self.shift = r.u16();
        self.envelope.restore(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shift register's period in mode `mode`.
    fn period(mode: bool) -> usize {
        let mut n = Noise { mode, ..Noise::default() };
        n.rate = 0;
        let start = n.shift;
        (1..40_000)
            .find(|_| {
                for _ in 0..4 {
                    n.clock_timer();
                }
                n.shift == start
            })
            .unwrap()
    }

    #[test]
    fn the_two_modes_repeat_after_32767_and_93_steps() {
        assert_eq!(period(false), 32767);
        // mode 1's sequence is 93 or 31 steps long depending on where it starts: the power-on
        // value 1 is in a 93-step one
        assert_eq!(period(true), 93);
    }
}
