//! The border unit (Bauer §3.9): two flip-flops. The main one, while set, shows the border colour
//! over everything (the graphics and the sprites). The vertical one, while set, keeps the main one
//! from being reset and makes the graphics data sequencer output the background colour (so there
//! are no sprite-graphics collisions there either).
//!
//! The comparisons (`timing::BORDER_*`: the top and bottom lines by RSEL, the left and right X
//! coordinates by CSEL), in Bauer's order:
//! 1. X reaches the right value: the main flip-flop is set.
//! 2. In cycle 63, the line is the bottom value: the vertical flip-flop is set.
//! 3. In cycle 63, the line is the top value and DEN is set: the vertical flip-flop is reset.
//! 4. X reaches the left value and the line is the bottom value: the vertical flip-flop is set.
//! 5. X reaches the left value, the line is the top value and DEN is set: it is reset.
//! 6. X reaches the left value and the vertical flip-flop is clear: the main flip-flop is reset.
//!
//! So switching RSEL from 1 to 0 on lines $F7-$FA keeps line $FB from setting the vertical
//! flip-flop (the bottom value is $F7 then, already passed) and the border stays open until the
//! next frame's top; CSEL switched to 0 in the cycle where X passes $158 opens the side border.

use super::super::timing::{BORDER_BOTTOM, BORDER_LEFT, BORDER_RIGHT, BORDER_TOP};
use crate::{Reader, Writer};

/// The two flip-flops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Border {
    /// The main flip-flop: the border colour is shown.
    pub main: bool,
    /// The vertical flip-flop: the main one can't be reset; the graphics are the background.
    pub vertical: bool,
}

impl Default for Border {
    fn default() -> Self {
        Border::new()
    }
}

impl Border {
    /// At power-on both are set (ESTIMATE: Bauer doesn't say; the first frame's top resets them).
    pub fn new() -> Border {
        Border { main: true, vertical: true }
    }

    /// Rules 2 and 3, in cycle 63 of `line`: `rsel` and `den` from $D011.
    pub fn cycle63(&mut self, line: u16, rsel: bool, den: bool) {
        self.vertical_compare(line, rsel, den);
    }

    fn vertical_compare(&mut self, line: u16, rsel: bool, den: bool) {
        if line == BORDER_BOTTOM[rsel as usize] {
            self.vertical = true;
        } else if line == BORDER_TOP[rsel as usize] && den {
            self.vertical = false;
        }
    }

    /// Rules 1, 4, 5 and 6 at X coordinate `x` of `line`, before its pixel is drawn.
    #[inline]
    pub fn pixel(&mut self, x: u16, line: u16, csel: bool, rsel: bool, den: bool) {
        if x == BORDER_RIGHT[csel as usize] {
            self.main = true;
        } else if x == BORDER_LEFT[csel as usize] {
            self.vertical_compare(line, rsel, den);
            if !self.vertical {
                self.main = false;
            }
        }
    }

    /// Saves both flip-flops.
    pub fn save(&self, w: &mut Writer) {
        w.bool(self.main);
        w.bool(self.vertical);
    }

    /// Restores what `save` wrote.
    pub fn restore(&mut self, r: &mut Reader) {
        self.main = r.bool();
        self.vertical = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One line's pixels from X $194 round to $193: where the main flip-flop is set.
    fn line(b: &mut Border, line: u16, csel: bool, rsel: bool, den: bool) -> Vec<bool> {
        (0..504u16)
            .map(|i| {
                let x = (0x194 + i) % 0x1F8;
                b.pixel(x, line, csel, rsel, den);
                b.main
            })
            .collect()
    }

    #[test]
    fn the_window_opens_at_the_compare_values() {
        let mut b = Border::new();
        b.cycle63(0x32, true, true);
        assert!(b.vertical, "not yet the top");
        b.cycle63(0x33, true, true);
        assert!(!b.vertical, "the top line ($33 with RSEL)");
        let px = line(&mut b, 0x34, true, true, true);
        // X $18 is index $18 + $1F8 - $194 = $7C; $158 is $1BC
        assert!(px[0x7B] && !px[0x7C] && !px[0x1BB] && px[0x1BC]);
        let px = line(&mut b, 0x34, false, true, true);
        assert!(px[0x82] && !px[0x83] && !px[0x1B2] && px[0x1B3], "38 columns: $1F to $14E");
        // the bottom: line $FB in cycle 63; the next line is all border
        b.cycle63(0xFB, true, true);
        assert!(line(&mut b, 0xFC, true, true, true).iter().all(|&m| m));
    }

    #[test]
    fn den_off_keeps_the_border_closed_and_rsel_opens_the_bottom() {
        let mut b = Border::new();
        b.cycle63(0x33, true, false);
        assert!(b.vertical);
        assert!(line(&mut b, 0x40, true, true, false).iter().all(|&m| m));
        // RSEL cleared on line $F9: the bottom compare is $F7, passed; line $FB doesn't set it
        let mut b = Border::new();
        b.cycle63(0x33, true, true);
        b.cycle63(0xF9, false, true);
        b.cycle63(0xFB, false, true);
        assert!(!b.vertical);
        assert!(!line(&mut b, 0x110, true, false, true)[0x100], "the lower border open");
    }
}
