//! The C64's keyboard and joysticks, as CIA 1 sees them (C64 Programmer's Reference Guide, the
//! keyboard matrix; "Mapping the Commodore 64", $DC00-$DC01).
//!
//! **The keyboard** is a matrix of 8 columns (CIA 1's port A, PA0-PA7) and 8 rows (port B,
//! PB0-PB7): a key down connects its column's line to its row's line, so a column driven low pulls
//! the rows of its keys down, and a row driven low pulls their columns down. A key's **matrix code**
//! is column × 8 + row (`KEY_NAMES`). RESTORE isn't in the matrix (it is wired to NMI) and isn't
//! modelled; nor is SHIFT LOCK, which is a latching left SHIFT. Only one step of the matrix is
//! followed: the "ghost" keys three keys down make are not.
//!
//! **The joysticks** pull port lines low, five each: bit 0 up, 1 down, 2 left, 3 right, 4 fire.
//! Joystick 2 is on port A, joystick 1 on port B, the same lines as the keyboard.
//!
//! **The inputs** (`Machine::input`): port 0 is joystick 2 and port 2 joystick 1, their five bits
//! set while pressed; port 1 is a key event, bits 0-5 the matrix code and bit 8 set for down, clear
//! for up.

use crate::{Component, Reader, Writer};

/// The keys by matrix code (column × 8 + row).
pub const KEY_NAMES: [&str; 64] = [
    "INST/DEL", "RETURN", "CRSR RIGHT", "F7", "F1", "F3", "F5", "CRSR DOWN", // column 0
    "3", "W", "A", "4", "Z", "S", "E", "LEFT SHIFT", // 1
    "5", "R", "D", "6", "C", "F", "T", "X", // 2
    "7", "Y", "G", "8", "B", "H", "U", "V", // 3
    "9", "I", "J", "0", "M", "K", "O", "N", // 4
    "+", "P", "L", "-", ".", ":", "@", ",", // 5
    "POUND", "*", ";", "CLR/HOME", "RIGHT SHIFT", "=", "UP ARROW", "/", // 6
    "1", "LEFT ARROW", "CTRL", "2", "SPACE", "C=", "Q", "RUN/STOP", // 7
];

/// A key event's down flag in `input(1, ...)`.
pub const KEY_DOWN: u32 = 0x100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keyboard {
    /// The keys down, a byte per column, a bit per row.
    pub columns: [u8; 8],
    /// The joysticks' directions and fire, bits 0-4 set while pressed: [joystick 1, joystick 2].
    pub joystick: [u8; 2],
}

impl Keyboard {
    /// A key event (`input(1, value)`).
    pub fn key(&mut self, value: u32) {
        let code = (value & 0x3F) as usize;
        let bit = 1 << (code & 7);
        if value & KEY_DOWN != 0 {
            self.columns[code >> 3] |= bit;
        } else {
            self.columns[code >> 3] &= !bit;
        }
    }

    /// The key with matrix code `code` is down.
    pub fn is_down(&self, code: u8) -> bool {
        self.columns[(code as usize >> 3) & 7] & 1 << (code & 7) != 0
    }

    /// CIA 1's pins, from what it drives (`pa`, `pb`: outputs at their level, inputs high): the
    /// joysticks' pulls, then the matrix's in both directions. Returns (port A, port B).
    pub fn pins(&self, pa: u8, pb: u8) -> (u8, u8) {
        let pa_driven = pa & !(self.joystick[1] & 0x1F);
        let pb_driven = pb & !(self.joystick[0] & 0x1F);
        let (mut pa_pins, mut pb_pins) = (pa_driven, pb_driven);
        for (c, &rows) in self.columns.iter().enumerate() {
            if pa_driven & 1 << c == 0 {
                pb_pins &= !rows;
            }
            if rows & !pb_driven != 0 {
                pa_pins &= !(1 << c);
            }
        }
        (pa_pins, pb_pins)
    }
}

impl Component for Keyboard {
    fn save(&self, w: &mut Writer) {
        for v in self.columns.iter().chain(&self.joystick) {
            w.u8(*v);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in self.columns.iter_mut().chain(self.joystick.iter_mut()) {
            *v = r.u8();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_connects_its_column_and_row() {
        let mut k = Keyboard::default();
        let a = KEY_NAMES.iter().position(|&n| n == "A").unwrap() as u32;
        assert_eq!(a, 10, "column 1, row 2");
        k.key(a | KEY_DOWN);
        assert!(k.is_down(10));
        // column 1 driven low: row 2 reads low
        assert_eq!(k.pins(0xFD, 0xFF), (0xFD, 0xFB));
        // another column: nothing
        assert_eq!(k.pins(0xFE, 0xFF), (0xFE, 0xFF));
        // the other way: row 2 driven low pulls column 1
        assert_eq!(k.pins(0xFF, 0xFB), (0xFD, 0xFB));
        k.key(a);
        assert_eq!(k.pins(0xFD, 0xFF), (0xFD, 0xFF));
    }

    #[test]
    fn the_joysticks_pull_their_ports() {
        let mut k = Keyboard { joystick: [0x01, 0x14], ..Default::default() };
        // joystick 2: left and fire on port A; joystick 1: up on port B
        assert_eq!(k.pins(0xFF, 0xFF), (0xEB, 0xFE));
        // and they read as keys: joystick 1's up is row 0, so column 7 driven low sees "1"
        k.joystick = [0, 0];
        k.key(56 | KEY_DOWN);
        assert_eq!(k.pins(0x7F, 0xFF).1, 0xFE);
    }
}
