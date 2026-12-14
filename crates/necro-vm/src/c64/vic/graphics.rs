//! The graphics data sequencer (Bauer §3.7.3): the g-access's address in each mode, and the 8
//! pixels a fetched byte makes with its c-data (the screen code, 8 bits, and the colour nibble).
//!
//! **The modes** (ECM, BMM: $D011 bits 6 and 5; MCM: $D016 bit 4). "fg" marks the foreground
//! pixels, the ones that hide sprites behind them and make sprite-graphics collisions; b0-b3 are
//! the background registers $D021-$D024.
//!
//! | ECM BMM MCM | Mode                  | g-address              | Pixels                                   |
//! |-------------|-----------------------|------------------------|------------------------------------------|
//! | 0 0 0       | standard text         | CB13-11, code, RC      | 0: b0; 1: colour (fg)                    |
//! | 0 0 1       | multicolour text      | the same               | colour bit 3 clear: as standard with     |
//! |             |                       |                        | colour 0-7; set: pairs 00 b0, 01 b1,     |
//! |             |                       |                        | 10 b2 (fg), 11 colour 0-7 (fg)           |
//! | 0 1 0       | standard bitmap       | CB13, VC, RC           | 0: code's low nibble; 1: its high (fg)   |
//! | 0 1 1       | multicolour bitmap    | the same               | 00 b0, 01 code's high nibble, 10 its low |
//! |             |                       |                        | (fg), 11 colour (fg)                     |
//! | 1 0 0       | ECM text              | code bits 0-5          | 0: b0-b3 by code bits 6-7; 1: colour (fg)|
//! | 1 0 1       | invalid text          | as ECM                 | black; fg as multicolour text            |
//! | 1 1 0       | invalid bitmap 1      | as bitmap, bits 9-10 0 | black; fg as standard bitmap             |
//! | 1 1 1       | invalid bitmap 2      | the same               | black; fg as multicolour bitmap          |
//!
//! ECM holds address lines 9 and 10 low in every g-access. **The idle state** fetches $3FFF
//! ($39FF with ECM) and draws it as if the c-data were 0.
//!
//! **The pipeline.** A g-access's 8 pixels are made in its cycle (with the mode and colours of that
//! moment) and come out `GFX_DELAY` + XSCROLL pixels after the cycle's first (`Pipeline`): the
//! byte fetched in cycle 16 starts at X $18 with XSCROLL 0. A cycle without a g-access makes 8
//! background pixels (b0). While the vertical border flip-flop is set, the sequencer's output is
//! the background colour (b0 as it is then), not a foreground pixel.

use crate::{Reader, Writer};

/// A pixel out of the sequencer: the colour (bits 0-3) and the foreground flag.
pub const FG: u8 = 0x10;

/// The mode bits ECM, BMM and MCM as 4, 2 and 1.
#[inline]
pub fn mode(d011: u8, d016: u8) -> u8 {
    (d011 >> 4 & 6) | (d016 >> 4 & 1)
}

/// The g-access's address (14 bits) in display state: `cdata` is the c-access's (code | colour
/// << 8), `d018` the memory pointers.
#[inline]
pub fn g_address(mode: u8, d018: u8, cdata: u16, vc: u16, rc: u8) -> u16 {
    let a = if mode & 2 != 0 {
        ((d018 as u16 & 0x08) << 10) | (vc & 0x3FF) << 3 | rc as u16
    } else {
        ((d018 as u16 & 0x0E) << 10) | (cdata & 0xFF) << 3 | rc as u16
    };
    if mode & 4 != 0 {
        a & 0x39FF
    } else {
        a
    }
}

/// The idle state's g-access address.
#[inline]
pub fn idle_address(mode: u8) -> u16 {
    if mode & 4 != 0 {
        0x39FF
    } else {
        0x3FFF
    }
}

/// The 8 pixels (colour | `FG`) of byte `g` with c-data `cdata` in `mode`; `bg` is $D021-$D024.
pub fn pixels(mode: u8, g: u8, cdata: u16, bg: [u8; 4], out: &mut [u8; 8]) {
    let code = cdata as u8;
    let colour = (cdata >> 8) as u8 & 0x0F;
    let black = mode >= 5;
    for (i, o) in out.iter_mut().enumerate() {
        let bit = g >> (7 - i) & 1 != 0;
        let pair = g >> (6 - (i & 6)) & 3;
        let (c, fg) = match mode & 3 {
            // standard and ECM text, and invalid text when colour bit 3 is clear
            0 | 1 if mode & 1 == 0 || colour & 8 == 0 => {
                let fgc = if mode & 1 != 0 { colour & 7 } else { colour };
                let bgc = if mode & 4 != 0 { bg[(code >> 6) as usize] } else { bg[0] };
                if bit {
                    (fgc, true)
                } else {
                    (bgc, false)
                }
            }
            1 => match pair {
                0 => (bg[0], false),
                1 => (bg[1], false),
                2 => (bg[2], true),
                _ => (colour & 7, true),
            },
            2 => {
                if bit {
                    (code >> 4, true)
                } else {
                    (code & 15, false)
                }
            }
            _ => match pair {
                0 => (bg[0], false),
                1 => (code >> 4, false),
                2 => (code & 15, true),
                _ => (colour, true),
            },
        };
        *o = if black { 0 } else { c & 15 } | (fg as u8) << 4;
    }
}

/// The delay line between the sequencer and the output: 32 pixels, written 8 a cycle at `at` and
/// read `GFX_DELAY` + XSCROLL behind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pipeline {
    pub ring: [u8; 32],
    pub at: u8,
}

impl Pipeline {
    pub fn new() -> Pipeline {
        Pipeline::default()
    }

    /// Puts a cycle's 8 pixels in.
    #[inline]
    pub fn push(&mut self, px: &[u8; 8]) {
        for (i, &p) in px.iter().enumerate() {
            self.ring[(self.at as usize + i) & 31] = p;
        }
    }

    /// The pixel `i` (0-7) of this cycle's output, `delay` pixels behind.
    #[inline]
    pub fn out(&self, i: usize, delay: u16) -> u8 {
        self.ring[(self.at as usize + i + 32 - delay as usize) & 31]
    }

    /// The end of the cycle.
    #[inline]
    pub fn advance(&mut self) {
        self.at = (self.at + 8) & 31;
    }

    pub fn save(&self, w: &mut Writer) {
        w.bytes(&self.ring);
        w.u8(self.at);
    }

    pub fn restore(&mut self, r: &mut Reader) {
        self.ring.copy_from_slice(r.bytes());
        self.at = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: [u8; 4] = [6, 7, 8, 9];

    fn px(mode: u8, g: u8, cdata: u16) -> [u8; 8] {
        let mut out = [0; 8];
        pixels(mode, g, cdata, BG, &mut out);
        out
    }

    #[test]
    fn every_mode_colours_its_pixels() {
        let f = |c: u8| c | FG;
        // standard text: colour 1 on b0
        assert_eq!(px(0, 0b1010_0000, 0x0141), [f(1), 6, f(1), 6, 6, 6, 6, 6]);
        // multicolour text: colour bit 3 set -> pairs; clear -> hires with colours 0-7
        assert_eq!(px(1, 0b00_01_10_11, 0x0D00), [6, 6, 7, 7, f(8), f(8), f(5), f(5)]);
        assert_eq!(px(1, 0b1000_0001, 0x0500), [f(5), 6, 6, 6, 6, 6, 6, f(5)]);
        // standard bitmap: the screen code's nibbles
        assert_eq!(px(2, 0b1100_0000, 0x00A3), [f(10), f(10), 3, 3, 3, 3, 3, 3]);
        // multicolour bitmap: b0, high nibble, low nibble, colour RAM
        assert_eq!(px(3, 0b00_01_10_11, 0x04A3), [6, 6, 10, 10, f(3), f(3), f(4), f(4)]);
        // ECM: code bits 6-7 choose the background
        assert_eq!(px(4, 0b0000_0001, 0x02C1), [9, 9, 9, 9, 9, 9, 9, f(2)]);
        // the invalid modes: black, the foreground still told apart
        assert_eq!(px(5, 0b00_01_10_11, 0x0D00), [0, 0, 0, 0, FG, FG, FG, FG]);
        assert_eq!(px(6, 0b1000_0000, 0x00A3), [FG, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(px(7, 0b00_01_10_11, 0x04A3), [0, 0, 0, 0, FG, FG, FG, FG]);
    }

    #[test]
    fn the_idle_state_reads_as_c_data_0() {
        // a $3FFF byte of $81 in standard text: black dots on b0; multicolour bitmap: black but 00
        assert_eq!(px(0, 0x81, 0), [FG, 6, 6, 6, 6, 6, 6, FG]);
        assert_eq!(px(3, 0b00_01_10_11, 0), [6, 6, 0, 0, FG, FG, FG, FG]);
        assert_eq!((idle_address(0), idle_address(4)), (0x3FFF, 0x39FF));
    }

    #[test]
    fn the_addresses() {
        // $D018 = $14: characters at $1000; code $41, RC 3
        assert_eq!(g_address(0, 0x14, 0x0141, 0, 3), 0x1000 + 0x41 * 8 + 3);
        // ECM: bits 9 and 10 low (code bits 6-7)
        assert_eq!(g_address(4, 0x14, 0x01C1, 0, 3), 0x1000 + 8 + 3, "code $01's glyph");
        // bitmap at $2000: VC 41, RC 2
        assert_eq!(g_address(2, 0x18, 0, 41, 2), 0x2000 + 41 * 8 + 2);
        assert_eq!(g_address(6, 0x18, 0, 41, 2), (0x2000 + 41 * 8 + 2) & 0x39FF);
        assert_eq!(mode(0x7B, 0xD8), 7);
    }
}
