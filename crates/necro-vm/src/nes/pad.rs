//! The two standard controllers (after the NESdev wiki's "Standard controller" and "Controller
//! reading"). Each pad is a 4021 shift register of its eight buttons. Writing $4016 bit 0 drives
//! both pads' strobe: while it is 1 the registers reload the buttons continuously (a read returns
//! A); when it falls they keep the buttons of that moment, and each read of $4016 (pad 1) or $4017
//! (pad 2) returns the next one in bit 0, in the order A, B, Select, Start, Up, Down, Left, Right,
//! then 1s (an official pad shifts 1s in). A pressed button reads 1. The port drives bits 0-4 (bits
//! 1-4 are 0 with nothing else plugged in); bits 5-7 are the CPU's open bus.

use crate::{Component, Reader, Writer};

/// The buttons' bits in `Pad::buttons` and in `Machine::input`'s value: the order they shift out.
pub const A: u8 = 0x01;
pub const B: u8 = 0x02;
pub const SELECT: u8 = 0x04;
pub const START: u8 = 0x08;
pub const UP: u8 = 0x10;
pub const DOWN: u8 = 0x20;
pub const LEFT: u8 = 0x40;
pub const RIGHT: u8 = 0x80;

/// One standard pad.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    /// The buttons held now, 1 = pressed.
    pub buttons: u8,
    /// The shift register: bit 0 is the next read's.
    pub shift: u8,
}

/// Both ports and the strobe they share.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pads {
    pub pads: [Pad; 2],
    /// $4016 bit 0 as last written.
    pub strobe: bool,
}

impl Pads {
    /// A write to $4016.
    pub fn write(&mut self, v: u8) {
        self.strobe = v & 1 != 0;
        if self.strobe {
            for p in &mut self.pads {
                p.shift = p.buttons;
            }
        }
    }

    /// A read of pad `n`'s port: its bit 0 (bits 1-4 are 0); the read clocks the register.
    pub fn read(&mut self, n: usize) -> u8 {
        let p = &mut self.pads[n];
        if self.strobe {
            p.shift = p.buttons;
            return p.buttons & 1;
        }
        let bit = p.shift & 1;
        p.shift = p.shift >> 1 | 0x80;
        bit
    }

    /// What a read would return, without clocking the register.
    pub fn peek(&self, n: usize) -> u8 {
        let p = &self.pads[n];
        if self.strobe {
            p.buttons & 1
        } else {
            p.shift & 1
        }
    }

    /// A pad's buttons change (`Machine::input`).
    pub fn set(&mut self, n: usize, buttons: u8) {
        self.pads[n].buttons = buttons;
        if self.strobe {
            self.pads[n].shift = buttons;
        }
    }
}

impl Component for Pads {
    fn save(&self, w: &mut Writer) {
        w.bool(self.strobe);
        for p in &self.pads {
            w.u8(p.buttons);
            w.u8(p.shift);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.strobe = r.bool();
        for p in &mut self.pads {
            p.buttons = r.u8();
            p.shift = r.u8();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_shift_out_in_order_then_ones() {
        let mut p = Pads::default();
        p.set(0, A | START | LEFT);
        p.write(1);
        assert_eq!(p.read(0), 1, "A while the strobe is high");
        assert_eq!(p.read(0), 1, "and again: the register reloads");
        p.write(0);
        let bits: Vec<u8> = (0..10).map(|_| p.read(0)).collect();
        assert_eq!(bits, [1, 0, 0, 1, 0, 0, 1, 0, 1, 1]);
        assert_eq!(p.read(1), 0, "pad 2 holds nothing");
    }

    #[test]
    fn a_change_after_the_strobe_falls_waits_for_the_next_strobe() {
        let mut p = Pads::default();
        p.write(1);
        p.write(0);
        p.set(0, A);
        assert_eq!(p.read(0), 0);
        p.write(1);
        p.write(0);
        assert_eq!(p.read(0), 1);
    }
}
