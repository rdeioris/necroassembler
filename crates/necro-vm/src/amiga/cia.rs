//! The 8520 CIA (Complex Interface Adapter). The A500 has two: CIA-A on D7-D0 at $BFE001 (odd
//! bytes; interrupts on level 2) and CIA-B on D15-D8 at $BFD000 (even bytes; level 6). Each has
//! sixteen registers, selected by A11-A8.
//!
//! The ports: PRA and PRB, each with a data direction register (DDRA, DDRB; a 1 bit is an
//! output). Reading a port gives the output latch for the output bits and the pins for the
//! inputs. CIA-A's PRA bit 0 drives OVL, which maps the ROM at $000000 while it is high: at reset
//! DDRA is 0, so the pin floats high (pulled up) and the overlay is on. Nothing drives the pins
//! yet: inputs read high.
//!
//! The timers, the TOD counter, the ICR and the serial register come next (Task 4).

use crate::{Component, Reader, Writer};

/// Register numbers (A11-A8).
pub const PRA: u8 = 0;
pub const PRB: u8 = 1;
pub const DDRA: u8 = 2;
pub const DDRB: u8 = 3;

/// One 8520.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cia {
    /// The ports' output latches.
    pub pra: u8,
    pub prb: u8,
    /// The data directions: 1 = output.
    pub ddra: u8,
    pub ddrb: u8,
}

impl Cia {
    pub fn new() -> Cia {
        Cia::default()
    }

    /// The levels on port A's and port B's pins from outside (pulled up: high when nothing drives
    /// them).
    fn pins(&self, _port: u8) -> u8 {
        0xFF
    }

    /// Register `reg` (0-15) as the 68000 reads it.
    pub fn read(&self, reg: u8) -> u8 {
        match reg & 15 {
            PRA => (self.pra & self.ddra) | (self.pins(0) & !self.ddra),
            PRB => (self.prb & self.ddrb) | (self.pins(1) & !self.ddrb),
            DDRA => self.ddra,
            DDRB => self.ddrb,
            _ => 0,
        }
    }

    /// A write of register `reg` (0-15).
    pub fn write(&mut self, reg: u8, v: u8) {
        match reg & 15 {
            PRA => self.pra = v,
            PRB => self.prb = v,
            DDRA => self.ddra = v,
            DDRB => self.ddrb = v,
            _ => {}
        }
    }
}

impl Component for Cia {
    fn save(&self, w: &mut Writer) {
        for v in [self.pra, self.prb, self.ddra, self.ddrb] {
            w.u8(v);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.pra = r.u8();
        self.prb = r.u8();
        self.ddra = r.u8();
        self.ddrb = r.u8();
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
    fn save_and_restore_round_trip() {
        let mut c = Cia::new();
        c.write(PRA, 1);
        c.write(PRB, 2);
        c.write(DDRA, 3);
        c.write(DDRB, 4);
        let mut w = Writer::new();
        c.save(&mut w);
        let mut d = Cia::new();
        let mut r = Reader::new(&w.buf);
        d.restore(&mut r);
        assert!(r.done());
        assert_eq!(c, d);
    }
}
