//! The 6532 RIOT (after its datasheet and the Stella Programmer's Guide): 128 bytes of RAM, two
//! 8-bit I/O ports and an interval timer. Its IRQ pin isn't connected on the 2600.
//!
//! **Registers** (A7 = 1 and A9 = 1; A2 picks the ports or the timer):
//!
//! | Address | Read                                  | Write                                   |
//! |---------|---------------------------------------|-----------------------------------------|
//! | $280    | SWCHA: port A (the joysticks)         | port A's output register                |
//! | $281    | SWACNT: port A's direction (1 = out)  | the same                                |
//! | $282    | SWCHB: port B (the switches)          | port B's output register                |
//! | $283    | SWBCNT: port B's direction            | the same                                |
//! | $284    | INTIM: the timer (clears its flag)    | A4 = 0: PA7's edge (A0 rising), A4 = 1: |
//! | $285    | TIMINT: bit 7 timer, bit 6 PA7 flags  | the timer: TIM1T ... T1024T by A1-A0    |
//!
//! Reads of the timer side decode only A0 (INTIM at even addresses, the flags at odd ones).
//!
//! **The timer** (`timing::TIMER_FIRST_DECREMENT`): a write loads it and picks its interval; it
//! counts down once per interval; the decrement past 0 sets the flag, wraps to $FF and from then
//! the timer counts every cycle, so a program can tell how long ago it expired. Reading INTIM
//! clears the flag; writing the timer clears it and restores the interval.
//!
//! **The ports.** A bit set in the direction register drives the pin from the output register. On
//! port A the joystick's switches pull their lines to 0, so a pin reads its output bit ANDed with
//! the line; on port B an output bit reads back the output register.

use super::input::Input;
use super::timing::{TIMER_FIRST_DECREMENT, TIMER_INTERVALS};
use crate::{Component, PagedMem, Reader, Writer};

/// The chip.
#[derive(Clone)]
pub struct Riot {
    /// The 128 bytes of RAM, at $80-$FF (and their mirrors).
    pub ram: PagedMem,
    /// The timer's count.
    pub timer: u8,
    /// Its interval in cycles (1, 8, 64 or 1024).
    pub interval: u16,
    /// Cycles left to the next decrement.
    pub prescale: u16,
    /// The timer went past 0: it counts every cycle until written.
    pub expired: bool,
    /// The timer's flag (TIMINT bit 7).
    pub flag: bool,
    /// PA7's edge flag (TIMINT bit 6), and the edge that sets it (true = rising).
    pub pa7_flag: bool,
    pub pa7_rising: bool,
    /// PA7's level last cycle.
    pub pa7_was: bool,
    /// The output and direction registers.
    pub ora: u8,
    pub ddra: u8,
    pub orb: u8,
    pub ddrb: u8,
}

impl Default for Riot {
    fn default() -> Riot {
        Riot::new()
    }
}

impl Riot {
    /// At power-on: RAM 0, the timer at 0 counting by 1024 (ESTIMATE: the datasheet leaves the
    /// timer's power-on state undefined; any program sets it before it reads it).
    pub fn new() -> Riot {
        Riot {
            ram: PagedMem::new(128),
            timer: 0,
            interval: 1024,
            prescale: 1024,
            expired: false,
            flag: false,
            pa7_flag: false,
            pa7_rising: false,
            pa7_was: true,
            ora: 0,
            ddra: 0,
            orb: 0,
            ddrb: 0,
        }
    }

    /// Port A's pins.
    pub fn port_a(&self, input: &Input) -> u8 {
        (self.ora | !self.ddra) & input.port_a()
    }

    /// Port B's pins.
    pub fn port_b(&self, input: &Input) -> u8 {
        (self.orb & self.ddrb) | (input.port_b() & !self.ddrb)
    }

    /// A read of the I/O and timer side without side effects.
    pub fn peek(&self, addr: u16, input: &Input) -> u8 {
        if addr & 4 == 0 {
            return match addr & 3 {
                0 => self.port_a(input),
                1 => self.ddra,
                2 => self.port_b(input),
                _ => self.ddrb,
            };
        }
        if addr & 1 == 0 {
            self.timer
        } else {
            ((self.flag as u8) << 7) | ((self.pa7_flag as u8) << 6)
        }
    }

    /// A read of the I/O and timer side: INTIM clears the timer's flag, TIMINT PA7's.
    pub fn read(&mut self, addr: u16, input: &Input) -> u8 {
        let v = self.peek(addr, input);
        if addr & 4 != 0 {
            if addr & 1 == 0 {
                self.flag = false;
            } else {
                self.pa7_flag = false;
            }
        }
        v
    }

    /// A write of the I/O and timer side.
    pub fn write(&mut self, addr: u16, v: u8) {
        if addr & 4 == 0 {
            match addr & 3 {
                0 => self.ora = v,
                1 => self.ddra = v,
                2 => self.orb = v,
                _ => self.ddrb = v,
            }
        } else if addr & 0x10 != 0 {
            self.timer = v;
            self.interval = TIMER_INTERVALS[(addr & 3) as usize];
            self.prescale = TIMER_FIRST_DECREMENT;
            self.expired = false;
            self.flag = false;
        } else {
            self.pa7_rising = addr & 1 != 0;
        }
    }

    /// The chip's cycle, after the CPU's access.
    pub fn step(&mut self, input: &Input) {
        self.prescale -= 1;
        if self.prescale == 0 {
            if self.timer == 0 {
                self.expired = true;
                self.flag = true;
            }
            self.timer = self.timer.wrapping_sub(1);
            self.prescale = if self.expired { 1 } else { self.interval };
        }
        let pa7 = self.port_a(input) & 0x80 != 0;
        if pa7 != self.pa7_was && pa7 == self.pa7_rising {
            self.pa7_flag = true;
        }
        self.pa7_was = pa7;
    }
}

impl Component for Riot {
    fn save(&self, w: &mut Writer) {
        w.u8(self.timer);
        w.u16(self.interval);
        w.u16(self.prescale);
        for b in [self.expired, self.flag, self.pa7_flag, self.pa7_rising, self.pa7_was] {
            w.bool(b);
        }
        for b in [self.ora, self.ddra, self.orb, self.ddrb] {
            w.u8(b);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.timer = r.u8();
        self.interval = r.u16();
        self.prescale = r.u16();
        self.expired = r.bool();
        self.flag = r.bool();
        self.pa7_flag = r.bool();
        self.pa7_rising = r.bool();
        self.pa7_was = r.bool();
        self.ora = r.u8();
        self.ddra = r.u8();
        self.orb = r.u8();
        self.ddrb = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes `v` to the timer at `addr` (as the CPU's write cycle, then that cycle's step), then
    /// steps; the timer and flag read after each of `cycles` more cycles.
    fn run(addr: u16, v: u8, cycles: usize) -> Vec<(u8, bool)> {
        let mut r = Riot::new();
        let i = Input::default();
        r.write(addr, v);
        r.step(&i);
        let mut out = vec![(r.timer, r.flag)];
        for _ in 0..cycles {
            r.step(&i);
            out.push((r.timer, r.flag));
        }
        out
    }

    #[test]
    fn the_timer_decrements_after_the_write_then_once_per_interval() {
        let t = run(0x296, 3, 200);
        // read on the cycle after the write's: 2
        assert_eq!(t[0], (2, false));
        assert_eq!(t[63], (2, false));
        assert_eq!(t[64], (1, false));
        assert_eq!(t[128], (0, false));
        assert_eq!(t[191], (0, false));
        // the flag 3 × 64 + 1 cycles after the write
        assert_eq!(t[192], (0xFF, true));
    }

    #[test]
    fn after_its_underflow_the_timer_counts_every_cycle_until_written() {
        let t = run(0x295, 1, 20);
        assert_eq!(t[0], (0, false));
        assert_eq!(t[8], (0xFF, true));
        assert_eq!(t[9], (0xFE, true));
        assert_eq!(t[12], (0xFB, true));
        let mut r = Riot::new();
        let i = Input::default();
        r.write(0x294, 0);
        r.step(&i);
        assert!(r.flag && r.expired);
        assert_eq!(r.peek(0x284, &i), 0xFF);
        assert!(r.flag, "a peek leaves the flag");
        assert_eq!(r.read(0x285, &i), 0x80);
        assert_eq!(r.read(0x284, &i), 0xFF);
        assert!(!r.flag, "INTIM's read clears it");
        r.step(&i);
        assert_eq!(r.timer, 0xFE, "still every cycle");
        r.write(0x297, 2);
        assert!(!r.expired && r.interval == 1024);
    }

    #[test]
    fn the_ports_read_their_lines_or_their_outputs() {
        let mut r = Riot::new();
        let i = Input { joysticks: super::super::input::LEFT, switches: 0 };
        assert_eq!(r.read(0x280, &i), 0xBF);
        r.write(0x281, 0x0F);
        r.write(0x280, 0x05);
        assert_eq!(r.read(0x280, &i), 0xB5);
        r.write(0x283, 0x01);
        r.write(0x282, 0x00);
        assert_eq!(r.read(0x282, &i), 0x3E);
    }
}
