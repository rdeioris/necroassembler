//! The controllers and the console's switches, as the machine's input ports give them:
//!
//! - **Port 0, the joysticks:** bits 0-4 joystick 0's up, down, left, right and fire, bits 8-12
//!   joystick 1's, 1 = pressed. The directions reach the RIOT's port A (SWCHA), the fire buttons
//!   the TIA's INPT4 and INPT5.
//! - **Port 1, the switches:** bit 0 RESET held, bit 1 SELECT held, bit 2 the TV type at B/W, bits
//!   3 and 4 the left and right difficulty at A (pro). They reach the RIOT's port B (SWCHB). All 0,
//!   the default, is a colour TV and both difficulties at B.
//!
//! On the hardware every one of these lines reads 0 while its switch is closed (the Stella
//! Programmer's Guide's SWCHA, SWCHB and INPT4/5).

use crate::{Component, Reader, Writer};

/// Joystick bits (joystick 1's are these shifted left by 8).
pub const UP: u16 = 1;
pub const DOWN: u16 = 2;
pub const LEFT: u16 = 4;
pub const RIGHT: u16 = 8;
pub const FIRE: u16 = 16;
/// Switch bits.
pub const RESET: u8 = 1;
pub const SELECT: u8 = 2;
pub const BW: u8 = 4;
pub const LEFT_PRO: u8 = 8;
pub const RIGHT_PRO: u8 = 16;

/// What is pressed and set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    /// Port 0.
    pub joysticks: u16,
    /// Port 1.
    pub switches: u8,
}

impl Input {
    /// Port A's lines from the joysticks: bits 7-4 joystick 0's right, left, down and up, bits 3-0
    /// joystick 1's, 0 = pressed.
    pub fn port_a(&self) -> u8 {
        let nibble = |j: u16| {
            let mut n = 0;
            for (bit, mask) in [(3, RIGHT), (2, LEFT), (1, DOWN), (0, UP)] {
                if j & mask == 0 {
                    n |= 1 << bit;
                }
            }
            n
        };
        (nibble(self.joysticks) << 4) | nibble(self.joysticks >> 8)
    }

    /// Port B's lines from the switches: bit 0 RESET (0 held), 1 SELECT (0 held), 3 colour (1) or
    /// B/W (0), 6 and 7 the left and right difficulty (1 = A). Bits 2, 4 and 5 are not connected.
    /// ESTIMATE: they read 1 here (the Stella guide marks them unused without their level).
    pub fn port_b(&self) -> u8 {
        let s = self.switches;
        let mut b = 0b0011_0100;
        if s & RESET == 0 {
            b |= 1;
        }
        if s & SELECT == 0 {
            b |= 2;
        }
        if s & BW == 0 {
            b |= 8;
        }
        if s & LEFT_PRO != 0 {
            b |= 0x40;
        }
        if s & RIGHT_PRO != 0 {
            b |= 0x80;
        }
        b
    }

    /// Joystick `n`'s fire button is pressed.
    pub fn fire(&self, n: usize) -> bool {
        self.joysticks & (FIRE << (8 * n)) != 0
    }
}

impl Component for Input {
    fn save(&self, w: &mut Writer) {
        w.u16(self.joysticks);
        w.u8(self.switches);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.joysticks = r.u16();
        self.switches = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_read_0_while_pressed() {
        let mut i = Input::default();
        assert_eq!(i.port_a(), 0xFF);
        assert_eq!(i.port_b(), 0x3F);
        i.joysticks = RIGHT | FIRE | (UP << 8);
        assert_eq!(i.port_a(), 0x7E);
        assert!(i.fire(0) && !i.fire(1));
        i.switches = RESET | BW | RIGHT_PRO;
        assert_eq!(i.port_b(), 0b1011_0110);
    }
}
