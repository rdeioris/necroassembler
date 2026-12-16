//! The 8520 CIA (Complex Interface Adapter). The A500 has two: CIA-A on D7-D0 at $BFE001 (odd
//! bytes; interrupts on level 2) and CIA-B on D15-D8 at $BFD000 (even bytes; level 6). Each has
//! sixteen registers, selected by A11-A8.
//!
//! The ports: PRA and PRB, each with a data direction register (DDRA, DDRB; a 1 bit is an
//! output). Reading a port gives the output latch for the output bits and the pins for the
//! inputs. CIA-A's PRA bit 0 drives OVL, which maps the ROM at $000000 while it is high: at reset
//! DDRA is 0, so the pin floats high (pulled up) and the overlay is on. Inputs read the pins (`pins_a`, `pins_b`), which
//! are pulled up.
//!
//! Timers A and B count E clocks (one tick in ten) and underflow into the ICR; the 24-bit TOD
//! counter counts pulses from outside (a frame for CIA-A, a line for CIA-B) and can raise an alarm;
//! the ICR holds the requests and reads back clearing them. Nothing here talks to the serial line:
//! the SDR is a plain register.

use crate::{Component, Reader, Writer};

/// Register numbers (A11-A8).
pub const PRA: u8 = 0;
pub const PRB: u8 = 1;
pub const DDRA: u8 = 2;
pub const DDRB: u8 = 3;

/// One 8520.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cia {
    /// The ports' output latches.
    pub pra: u8,
    pub prb: u8,
    /// The data directions: 1 = output.
    pub ddra: u8,
    pub ddrb: u8,
    /// Timer A and B: the counters and the latches they reload from.
    pub ta: u16,
    pub ta_latch: u16,
    pub tb: u16,
    pub tb_latch: u16,
    /// The control registers.
    pub cra: u8,
    pub crb: u8,
    /// The 24-bit time of day counter, its read latch, whether it is held by a write, the alarm.
    pub tod: u32,
    pub tod_latch: Option<u32>,
    pub tod_stopped: bool,
    pub alarm: u32,
    /// The serial data register.
    pub sdr: u8,
    /// The interrupt requests (bits 0-4) and the enabled sources.
    pub icr: u8,
    pub mask: u8,
    /// What drives port A's and port B's pins from outside.
    pub pins_a: u8,
    pub pins_b: u8,
    /// Not saved: the ICR bits the timers and TOD raised since the bus last took them, for the
    /// CIA lanes.
    pub events: u8,
}

impl Default for Cia {
    fn default() -> Cia {
        Cia {
            pra: 0,
            prb: 0,
            ddra: 0,
            ddrb: 0,
            ta: 0,
            ta_latch: 0,
            tb: 0,
            tb_latch: 0,
            cra: 0,
            crb: 0,
            tod: 0,
            tod_latch: None,
            tod_stopped: false,
            alarm: 0,
            sdr: 0,
            icr: 0,
            mask: 0,
            // pulled up: OVL and LED read back high as inputs, /CHNG /WPRO /TK0 /RDY are inactive
            // and the fire buttons are released
            pins_a: 0xFF,
            pins_b: 0xFF,
            events: 0,
        }
    }
}

impl Cia {
    pub fn new() -> Cia {
        Cia::default()
    }

    /// One E clock: the timers count. Timer A counts E clocks (CRA bit 5 would select the CNT pin,
    /// which nothing pulses on the A500 here, so it then stands still); timer B counts E clocks,
    /// timer A's underflows (CRB bits 6-5 = 10, or 11 with CNT high, as it is here), or CNT.
    /// A timer at 0 underflows: it requests its ICR bit, reloads from its latch, and in one-shot
    /// mode (bit 3) stops. The start delay after START is taken as 0 E clocks: ESTIMATE, unsettled (no program here
    /// measures it).
    pub fn e_tick(&mut self) {
        let mut a_underflow = false;
        if self.cra & 0x01 != 0 && self.cra & 0x20 == 0 {
            a_underflow = self.count_a();
        }
        if self.crb & 0x01 != 0 {
            let counts = match self.crb >> 5 & 3 {
                0 => true,
                2 | 3 => a_underflow,
                _ => false,
            };
            if counts {
                if self.tb == 0 {
                    self.icr |= 2;
                    self.events |= 2;
                    self.tb = self.tb_latch;
                    if self.crb & 0x08 != 0 {
                        self.crb &= !1;
                    }
                } else {
                    self.tb -= 1;
                }
            }
        }
    }

    fn count_a(&mut self) -> bool {
        if self.ta == 0 {
            self.icr |= 1;
            self.events |= 1;
            self.ta = self.ta_latch;
            if self.cra & 0x08 != 0 {
                self.cra &= !1;
            }
            true
        } else {
            self.ta -= 1;
            false
        }
    }

    /// A TOD input pulse (CIA-A: once a frame; CIA-B: once a line). Held while the counter is
    /// being written; reaching the alarm requests bit 2.
    pub fn tod_tick(&mut self) {
        if self.tod_stopped {
            return;
        }
        self.tod = self.tod.wrapping_add(1) & 0xFF_FFFF;
        if self.tod == self.alarm {
            self.icr |= 4;
            self.events |= 4;
        }
    }

    /// The /IRQ line: a request that is also enabled.
    pub fn irq(&self) -> bool {
        self.icr & self.mask & 0x1F != 0
    }

    /// The ICR as a read sees it: the requests, with bit 7 when an enabled one is set.
    fn icr_value(&self) -> u8 {
        (self.icr & 0x1F) | if self.irq() { 0x80 } else { 0 }
    }

    /// The levels on port A's and port B's pins from outside.
    fn pins(&self, port: u8) -> u8 {
        if port == 0 {
            self.pins_a
        } else {
            self.pins_b
        }
    }

    /// Register `reg` (0-15) without a read's side effects.
    pub fn peek(&self, reg: u8) -> u8 {
        let tod = self.tod_latch.unwrap_or(self.tod);
        match reg & 15 {
            PRA => (self.pra & self.ddra) | (self.pins(0) & !self.ddra),
            PRB => (self.prb & self.ddrb) | (self.pins(1) & !self.ddrb),
            DDRA => self.ddra,
            DDRB => self.ddrb,
            4 => self.ta as u8,
            5 => (self.ta >> 8) as u8,
            6 => self.tb as u8,
            7 => (self.tb >> 8) as u8,
            8 => tod as u8,
            9 => (tod >> 8) as u8,
            0xA => (tod >> 16) as u8,
            0xC => self.sdr,
            0xD => self.icr_value(),
            0xE => self.cra & !0x10,
            0xF => self.crb & !0x10,
            _ => 0,
        }
    }

    /// Register `reg` (0-15) as the 68000 reads it: reading the ICR returns and clears the
    /// requests; reading TOD's high byte latches the counter until the low byte is read.
    pub fn read(&mut self, reg: u8) -> u8 {
        match reg & 15 {
            0xA => {
                self.tod_latch.get_or_insert(self.tod);
                self.peek(reg)
            }
            8 => {
                let v = self.peek(reg);
                self.tod_latch = None;
                v
            }
            0xD => {
                let v = self.icr_value();
                self.icr = 0;
                v
            }
            _ => self.peek(reg),
        }
    }

    /// A write of register `reg` (0-15).
    pub fn write(&mut self, reg: u8, v: u8) {
        match reg & 15 {
            PRA => self.pra = v,
            PRB => self.prb = v,
            DDRA => self.ddra = v,
            DDRB => self.ddrb = v,
            4 => self.ta_latch = self.ta_latch & 0xFF00 | v as u16,
            5 => {
                self.ta_latch = self.ta_latch & 0xFF | (v as u16) << 8;
                if self.cra & 1 == 0 {
                    self.ta = self.ta_latch;
                    if self.cra & 0x08 != 0 {
                        self.cra |= 1;
                    }
                }
            }
            6 => self.tb_latch = self.tb_latch & 0xFF00 | v as u16,
            7 => {
                self.tb_latch = self.tb_latch & 0xFF | (v as u16) << 8;
                if self.crb & 1 == 0 {
                    self.tb = self.tb_latch;
                    if self.crb & 0x08 != 0 {
                        self.crb |= 1;
                    }
                }
            }
            8..=0xA => {
                let shift = (reg & 15) - 8;
                let set = |x: u32| x & !(0xFF << (8 * shift as u32)) | (v as u32) << (8 * shift as u32);
                if self.crb & 0x80 != 0 {
                    self.alarm = set(self.alarm);
                } else {
                    self.tod = set(self.tod);
                    // the high byte holds the counter until the low byte is written
                    match shift {
                        2 => self.tod_stopped = true,
                        0 => self.tod_stopped = false,
                        _ => {}
                    }
                }
            }
            0xC => self.sdr = v,
            0xD => {
                if v & 0x80 != 0 {
                    self.mask |= v & 0x1F;
                } else {
                    self.mask &= !(v & 0x1F);
                }
            }
            0xE => {
                if v & 0x10 != 0 {
                    self.ta = self.ta_latch;
                }
                self.cra = v & !0x10;
            }
            0xF => {
                if v & 0x10 != 0 {
                    self.tb = self.tb_latch;
                }
                self.crb = v & !0x10;
            }
            _ => {}
        }
    }
}

impl Component for Cia {
    fn save(&self, w: &mut Writer) {
        for v in [self.pra, self.prb, self.ddra, self.ddrb] {
            w.u8(v);
        }
        for v in [self.ta, self.ta_latch, self.tb, self.tb_latch] {
            w.u16(v);
        }
        w.u8(self.cra);
        w.u8(self.crb);
        w.u32(self.tod);
        w.bool(self.tod_latch.is_some());
        w.u32(self.tod_latch.unwrap_or(0));
        w.bool(self.tod_stopped);
        w.u32(self.alarm);
        for v in [self.sdr, self.icr, self.mask, self.pins_a, self.pins_b] {
            w.u8(v);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.pra = r.u8();
        self.prb = r.u8();
        self.ddra = r.u8();
        self.ddrb = r.u8();
        self.ta = r.u16();
        self.ta_latch = r.u16();
        self.tb = r.u16();
        self.tb_latch = r.u16();
        self.cra = r.u8();
        self.crb = r.u8();
        self.tod = r.u32();
        let some = r.bool();
        let latch = r.u32();
        self.tod_latch = some.then_some(latch);
        self.tod_stopped = r.bool();
        self.alarm = r.u32();
        self.sdr = r.u8();
        self.icr = r.u8();
        self.mask = r.u8();
        self.pins_a = r.u8();
        self.pins_b = r.u8();
        self.events = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_reads_its_latch_on_outputs_and_the_pins_on_inputs() {
        let mut c = Cia::new();
        c.write(PRA, 0x00);
        assert_eq!(c.read(PRA), 0xFF, "all inputs: pulled up");
        c.write(DDRA, 0x03);
        assert_eq!(c.read(PRA), 0xFC);
        c.write(PRB, 0x5A);
        c.write(DDRB, 0xFF);
        assert_eq!(c.read(PRB), 0x5A);
        assert_eq!(c.read(DDRA), 0x03);
    }

    #[test]
    fn timer_a_counts_e_clocks_and_reloads_from_its_latch_in_continuous_mode() {
        let mut c = Cia::default();
        c.write(4, 3); // TALO
        c.write(5, 0); // TAHI: stopped, so the counter loads
        c.write(0xE, 0x01); // CRA: START, continuous
        let mut underflows = 0;
        for _ in 0..8 {
            c.e_tick();
            underflows += c.icr & 1;
            c.icr = 0;
        }
        assert_eq!(underflows, 2, "3, 2, 1, 0 -> underflow, reload 3, ...");
    }

    #[test]
    fn writing_the_high_byte_starts_a_one_shot_timer() {
        let mut c = Cia::default();
        c.write(0xE, 0x08); // RUNMODE one-shot, stopped
        c.write(4, 2);
        c.write(5, 0);
        assert_eq!(c.cra & 1, 1, "the 8520 starts a one-shot timer on the high-byte write");
        for _ in 0..3 {
            c.e_tick();
        }
        assert_eq!(c.icr & 1, 1);
        assert_eq!(c.cra & 1, 0, "a one-shot stops at its underflow");
        assert_eq!(c.ta, 2, "and reloads");
    }

    #[test]
    fn reading_icr_returns_and_clears_the_requests_with_bit_7_for_an_enabled_one() {
        let mut c = Cia::default();
        c.write(0xD, 0x81); // enable TA
        c.icr = 0x01;
        assert!(c.irq());
        assert_eq!(c.peek(0xD), 0x81, "peek leaves it");
        assert_eq!(c.read(0xD), 0x81);
        assert_eq!(c.read(0xD), 0x00);
        assert!(!c.irq());
        c.write(0xD, 0x01); // clear the enable
        assert_eq!(c.mask, 0);
    }

    #[test]
    fn tod_latches_on_its_high_byte_and_stops_while_written() {
        let mut c = Cia::default();
        c.tod = 0x01_02_03;
        assert_eq!(c.read(0xA), 0x01);
        c.tod_tick();
        assert_eq!(c.read(9), 0x02);
        assert_eq!(c.read(8), 0x03, "latched until the low byte is read");
        assert_eq!(c.read(8), 0x04);
        c.write(0xA, 0);
        c.tod_tick();
        assert_eq!(c.tod, 0x00_02_04, "stopped by the high-byte write");
        c.write(8, 0);
        c.tod_tick();
        assert_eq!(c.tod, 0x00_02_01);
    }

    #[test]
    fn the_alarm_is_written_with_crb_bit_7_and_requests_bit_2() {
        let mut c = Cia::default();
        c.write(0xF, 0x80);
        c.write(0xA, 0);
        c.write(9, 0);
        c.write(8, 2);
        c.write(0xF, 0x00);
        c.write(8, 1);
        c.tod_tick();
        assert_eq!(c.icr & 4, 4);
    }

    #[test]
    fn timer_b_counts_timer_a_underflows() {
        let mut c = Cia::default();
        c.write(4, 1);
        c.write(5, 0);
        c.write(6, 2);
        c.write(7, 0);
        c.write(0xF, 0x41); // START, counts TA underflows
        c.write(0xE, 0x01);
        // TA underflows every 2 ticks; TB 2 -> 1 -> 0 -> underflow on the third of those
        for _ in 0..6 {
            c.e_tick();
        }
        assert_eq!(c.icr & 2, 2);
        assert_eq!(c.icr & 1, 1);
    }

    #[test]
    fn force_load_is_a_strobe_that_reads_back_zero() {
        let mut c = Cia::default();
        c.write(4, 9);
        c.write(5, 0);
        c.write(0xE, 0x01);
        c.e_tick();
        assert_eq!(c.ta, 8);
        c.write(0xE, 0x11);
        assert_eq!(c.ta, 9);
        assert_eq!(c.read(0xE), 0x01);
    }

    #[test]
    fn peek_has_no_side_effects() {
        let mut c = Cia::default();
        c.tod = 0x0A0B0C;
        c.icr = 3;
        let before = c.clone();
        for r in 0..16 {
            c.peek(r);
        }
        assert_eq!(c, before);
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut c = Cia::new();
        c.write(PRA, 1);
        c.write(PRB, 2);
        c.write(DDRA, 3);
        c.write(DDRB, 4);
        c.write(4, 7);
        c.write(5, 1);
        c.write(0xE, 1);
        c.tod = 0x123456;
        c.read(0xA);
        c.alarm = 9;
        c.sdr = 5;
        c.icr = 6;
        c.mask = 3;
        let mut w = Writer::new();
        c.save(&mut w);
        let mut d = Cia::new();
        let mut r = Reader::new(&w.buf);
        d.restore(&mut r);
        assert!(r.done());
        assert_eq!(c, d);
    }
}
