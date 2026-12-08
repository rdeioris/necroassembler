//! The two controller ports. Port 1 (the left connector) holds a mouse, port 2 a joystick; the
//! HRM's encodings, as the chips present them:
//!
//! - JOY0DAT is the mouse's counters: the vertical counter in bits 15-8, the horizontal one in
//!   bits 7-0. Each counts quadrature pulses and wraps at 8 bits; the 68000 reads the difference
//!   between two reads.
//! - JOY1DAT shows a digital joystick as the same two counters' low bits: right is bit 1, left
//!   is bit 9, forward (up) is bit 8 XOR bit 9 and back (down) is bit 0 XOR bit 1.
//! - JOYTEST writes bits 15-10 and 7-2 of every counter at once (the two low bits of each stay).
//! - The fire buttons are CIA-A's PA7 (port 2) and PA6 (port 1's left button), 0 when pressed.
//!   The right mouse button is the pot pin DATLY: POTGOR bit 10, 0 when pressed. POTGO's OUTxx
//!   bits make a pot pin an output, which then reads back the DATxx bit written.

use crate::{Component, Reader, Writer};

/// Port 2's joystick directions and fire, as `Machine::input` sends them.
pub const UP: u8 = 1;
pub const DOWN: u8 = 2;
pub const LEFT: u8 = 4;
pub const RIGHT: u8 = 8;
pub const FIRE: u8 = 16;

/// The mouse in port 1 and the joystick in port 2.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Input {
    /// The joystick's directions and fire (`UP` ... `FIRE`).
    pub joy: u8,
    /// The mouse's horizontal and vertical counters.
    pub mouse_x: u8,
    pub mouse_y: u8,
    pub lmb: bool,
    pub rmb: bool,
    /// The last word written to POTGO.
    pub potgo: u16,
    /// What JOYTEST wrote to the joystick's counters, until the joystick next changes.
    pub joy1_counter: Option<u16>,
}

impl Input {
    pub fn new() -> Input {
        Input::default()
    }

    /// An input change: port 0 is the mouse (bits 7-0 dx as an i8, 15-8 dy, bit 16 the left
    /// button, bit 17 the right), port 1 the joystick (bit 0 up, 1 down, 2 left, 3 right, 4 fire).
    pub fn apply(&mut self, port: u32, value: u32) {
        match port {
            0 => {
                self.mouse_x = self.mouse_x.wrapping_add(value as u8);
                self.mouse_y = self.mouse_y.wrapping_add((value >> 8) as u8);
                self.lmb = value >> 16 & 1 != 0;
                self.rmb = value >> 17 & 1 != 0;
            }
            1 => {
                self.joy = value as u8 & 0x1F;
                self.joy1_counter = None;
            }
            _ => {}
        }
    }

    /// A line for the pad lane describing a change, as `apply` took it.
    pub fn describe(port: u32, value: u32) -> String {
        if port == 0 {
            let (dx, dy) = (value as u8 as i8, (value >> 8) as u8 as i8);
            let mut s = format!("mouse {dx:+},{dy:+}");
            for (bit, name) in [(16, "left"), (17, "right")] {
                if value >> bit & 1 != 0 {
                    s += " ";
                    s += name;
                }
            }
            s
        } else {
            let names: Vec<&str> = [(UP, "up"), (DOWN, "down"), (LEFT, "left"), (RIGHT, "right"), (FIRE, "fire")]
                .iter()
                .filter(|(bit, _)| value as u8 & bit != 0)
                .map(|(_, n)| *n)
                .collect();
            if names.is_empty() {
                "joystick centred".into()
            } else {
                format!("joystick {}", names.join(" "))
            }
        }
    }

    /// JOY0DAT: the mouse's counters.
    pub fn joy0dat(&self) -> u16 {
        (self.mouse_y as u16) << 8 | self.mouse_x as u16
    }

    /// JOY1DAT: the joystick's directions as counter bits (or what JOYTEST wrote).
    pub fn joy1dat(&self) -> u16 {
        if let Some(v) = self.joy1_counter {
            return v;
        }
        // a simplification: the real counters count quadrature steps, so a direction change keeps
        // a JOYTEST-written upper part; here JOY1DAT is re-derived from the directions alone
        let bit = |b: u8| (self.joy & b != 0) as u16;
        let (up, down, left, right) = (bit(UP), bit(DOWN), bit(LEFT), bit(RIGHT));
        left << 9 | (up ^ left) << 8 | right << 1 | (down ^ right)
    }

    /// JOYTEST: bits 15-10 and 7-2 of the mouse's and the joystick's counters.
    pub fn joytest(&mut self, v: u16) {
        let mask = 0xFCFC;
        let mouse = (self.joy0dat() & !mask) | (v & mask);
        self.mouse_x = mouse as u8;
        self.mouse_y = (mouse >> 8) as u8;
        self.joy1_counter = Some((self.joy1dat() & !mask) | (v & mask));
    }

    /// POTGOR: each pot pin reads its DATxx bit if POTGO made it an output, else the pin: high,
    /// except DATLY (bit 10), which is low while the mouse's right button is pressed.
    pub fn potgor(&self) -> u16 {
        let pins = 0x5500 & !if self.rmb { 0x0400 } else { 0 };
        let mut out = 0;
        // the OUTxx bits are 15, 13, 11, 9; each DATxx is the bit below
        for out_bit in [15, 13, 11, 9] {
            out |= self.potgo & (1 << out_bit);
            let dat = 1 << (out_bit - 1);
            out |= if self.potgo >> out_bit & 1 != 0 { self.potgo & dat } else { pins & dat };
        }
        out
    }

    /// CIA-A's port A pins: PA7 is port 2's fire, PA6 port 1's left button, both 0 when pressed;
    /// the others are not driven from here and float high.
    pub fn fire_bits(&self) -> u8 {
        0x3F | if self.joy & FIRE != 0 { 0 } else { 0x80 } | if self.lmb { 0 } else { 0x40 }
    }
}

impl Component for Input {
    fn save(&self, w: &mut Writer) {
        w.u8(self.joy);
        w.u8(self.mouse_x);
        w.u8(self.mouse_y);
        w.bool(self.lmb);
        w.bool(self.rmb);
        w.u16(self.potgo);
        w.bool(self.joy1_counter.is_some());
        w.u16(self.joy1_counter.unwrap_or(0));
    }

    fn restore(&mut self, r: &mut Reader) {
        self.joy = r.u8();
        self.mouse_x = r.u8();
        self.mouse_y = r.u8();
        self.lmb = r.bool();
        self.rmb = r.bool();
        self.potgo = r.u16();
        let some = r.bool();
        let v = r.u16();
        self.joy1_counter = some.then_some(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joy(bits: u8) -> u16 {
        let mut i = Input::new();
        i.apply(1, bits as u32);
        i.joy1dat()
    }

    #[test]
    fn every_direction_and_diagonal_gives_the_hrms_bits() {
        assert_eq!(joy(0), 0);
        assert_eq!(joy(UP), 0x0100);
        assert_eq!(joy(DOWN), 0x0001);
        assert_eq!(joy(LEFT), 0x0300);
        assert_eq!(joy(RIGHT), 0x0003);
        assert_eq!(joy(UP | LEFT), 0x0200);
        assert_eq!(joy(UP | RIGHT), 0x0103);
        assert_eq!(joy(DOWN | LEFT), 0x0301);
        assert_eq!(joy(DOWN | RIGHT), 0x0002);
        assert_eq!(joy(FIRE), 0, "fire is not in the counters");
    }

    #[test]
    fn mouse_deltas_move_the_counters_and_wrap() {
        let mut i = Input::new();
        i.apply(0, 3 | (-1i8 as u8 as u32) << 8);
        assert_eq!(i.joy0dat(), 0xFF03);
        i.apply(0, 0xFE | 5 << 8);
        assert_eq!(i.joy0dat(), 0x0401, "x wrapped past 255, y past 0");
    }

    #[test]
    fn joytest_writes_both_counters_but_the_low_two_bits() {
        let mut i = Input::new();
        i.apply(0, 3 | 1 << 8);
        i.apply(1, RIGHT as u32);
        i.joytest(0xA5F7);
        assert_eq!(i.joy0dat(), 0xA5F7);
        assert_eq!(i.joy1dat(), 0xA4F7);
        i.apply(1, 0);
        assert_eq!(i.joy1dat(), 0, "the joystick changing ends the override");
    }

    #[test]
    fn buttons_read_low_in_cia_a_and_potgor() {
        let mut i = Input::new();
        assert_eq!(i.fire_bits() & 0xC0, 0xC0);
        assert_eq!(i.potgor() & 0x0400, 0x0400);
        i.apply(0, 1 << 16 | 1 << 17);
        i.apply(1, FIRE as u32);
        assert_eq!(i.fire_bits() & 0xC0, 0);
        assert_eq!(i.potgor() & 0x0400, 0);
        i.apply(0, 1 << 16);
        i.apply(1, 0);
        assert_eq!(i.fire_bits() & 0xC0, 0x80);
        assert_eq!(i.potgor() & 0x0400, 0x0400);
    }

    #[test]
    fn potgo_makes_a_pin_an_output_that_reads_back() {
        let mut i = Input::new();
        i.apply(0, 1 << 17);
        i.potgo = 0x0800; // OUTLY set, DATLY 0
        assert_eq!(i.potgor() & 0x0C00, 0x0800);
        i.potgo = 0x0C00; // DATLY 1
        assert_eq!(i.potgor() & 0x0C00, 0x0C00);
        i.potgo = 0x0400; // OUTLY clear: the pin again (pressed: 0)
        assert_eq!(i.potgor() & 0x0C00, 0);
    }

    #[test]
    fn a_snapshot_round_trips() {
        let mut i = Input::new();
        i.apply(0, 7 | 1 << 16);
        i.apply(1, UP as u32);
        i.joytest(0x1234);
        i.potgo = 0x0F00;
        let mut w = Writer::new();
        i.save(&mut w);
        let mut j = Input::new();
        j.restore(&mut Reader::new(&w.buf));
        assert_eq!(i, j);
    }
}
