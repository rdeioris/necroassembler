//! The Apple II's video scanner and its soft switches (Sather, chapters 3, 5 and 8).
//!
//! **The scanner** is a 16-bit counter: the horizontal section (65 states, $00 then $40-$7F) and
//! the vertical one (262 states, $FA-$1FF); see `timing`. It steps once a cycle. In the first half
//! of every cycle (PHASE 1, while the CPU doesn't use the bus) the video reads the RAM byte the
//! scanner addresses; the CPU's access comes in the second half. So a cycle's video byte is the RAM
//! as it was before the CPU's write in that cycle, and a soft switch the CPU flips takes effect on
//! the next cycle's fetch.
//!
//! **The address** (Sather, chapter 5). A0-A2 are H0-H2. A3-A6 are a 4-bit sum that maps each
//! third of the screen into its 40 bytes of a 128-byte segment:
//!
//! ```text
//!       1    1    0    1
//!          H5   H4   H3
//!  +  V4   V3   V4   V3
//!     A6   A5   A4   A3     (mod 16)
//! ```
//!
//! A7-A9 are V0-V2. In text and lo-res, A10 is page 1, A11 page 2 ($0400 or $0800) and A12 is HBL:
//! during horizontal blanking the scanner reads $1000 higher ($1400-$17FF, $1800-$1BFF), which
//! helps refresh the RAM. In hi-res, A10-A12 are VA-VC, A13 page 1 and A14 page 2 ($2000, $4000),
//! with no HBL bit. A line shows hi-res when HIRES is set and TEXT isn't, except, with MIXED set,
//! the lines where V4 and V2 are both set: text rows 20-23 (and rows of VBL nobody sees).
//!
//! **The floating bus.** Nothing drives the data bus on a read of most soft switches or of an empty
//! slot, so the CPU reads what is left on it: the byte the video just fetched (`byte`).
//!
//! **The soft switches** at $C050-$C05F (Apple II Reference Manual): even addresses clear, odd ones
//! set, TEXT, MIXED, PAGE2, HIRES and annunciators 0-3, on any access, read or write.
//!
//! **The frame** keeps what the scanner fetched on each displayed cycle, as the view needs it: 192
//! lines of 40 bytes, then a mode byte per line (`MODE_*`), the switches as the line's first
//! displayed byte was fetched. The view (and `render`) colours them.

use super::timing::*;
use crate::{Component, PagedMem, Reader, Writer};

/// The frame's mode bytes start here, one a line.
pub const MODE_OFFSET: usize = COLUMNS * ROWS;
/// The frame's size.
pub const FRAME_SIZE: usize = MODE_OFFSET + ROWS;
/// Mode bits: the switches...
pub const MODE_TEXT: u8 = 1;
pub const MODE_MIXED: u8 = 2;
pub const MODE_HIRES: u8 = 4;
pub const MODE_PAGE2: u8 = 8;
/// ...the flashing characters showing inverse...
pub const MODE_FLASH: u8 = 0x10;
/// ...and what the line shows: graphics (else text), and among graphics hi-res (else lo-res).
pub const MODE_GRAPHICS: u8 = 0x20;
pub const MODE_SHOWS_HIRES: u8 = 0x40;

/// The scanner, the video soft switches and the frame.
#[derive(Clone)]
pub struct Video {
    pub text: bool,
    pub mixed: bool,
    pub page2: bool,
    pub hires: bool,
    /// AN0-AN3, bit n for annunciator n.
    pub annunciators: u8,
    /// The horizontal counter: $00 (the long cycle) or $40-$7F.
    pub h: u8,
    /// The vertical counter: $FA-$1FF.
    pub v: u16,
    /// The byte the scanner fetched this cycle, what the floating bus holds.
    pub byte: u8,
    /// Frames whose picture is complete (the scanner entered VBL).
    pub frame_count: u64,
    pub frame: PagedMem,
}

impl Default for Video {
    fn default() -> Video {
        Video::new()
    }
}

impl Video {
    /// At power-on: text, page 1, lo-res, the annunciators off; the scanner at `timing::POWER_ON_*`.
    pub fn new() -> Video {
        Video {
            text: true,
            mixed: false,
            page2: false,
            hires: false,
            annunciators: 0,
            h: POWER_ON_H,
            v: POWER_ON_V,
            byte: 0,
            frame_count: 0,
            frame: PagedMem::new(FRAME_SIZE),
        }
    }

    /// The line in the frame: the displayed ones 0-191 ($100-$1BF), then VBL 192-261 ($1C0-$1FF,
    /// then $FA-$FF).
    pub fn line(&self) -> u16 {
        if self.v >= V_VISIBLE {
            self.v - V_VISIBLE
        } else {
            self.v - V_FIRST + (V_LAST + 1 - V_VISIBLE)
        }
    }

    /// The cycle in the line: 0 for the long cycle ($00), then 1-64 for $40-$7F.
    pub fn hpos(&self) -> u8 {
        if self.h == H_LONG {
            0
        } else {
            self.h - H_FIRST + 1
        }
    }

    /// Horizontal blanking: the long cycle and $40-$57.
    pub fn hbl(&self) -> bool {
        self.h < H_VISIBLE
    }

    /// Vertical blanking: V4 and V3 set.
    pub fn vbl(&self) -> bool {
        self.v & 0xC0 == 0xC0
    }

    /// The column shown on this cycle, if it is a displayed one.
    pub fn column(&self) -> Option<usize> {
        (!self.hbl() && !self.vbl()).then(|| (self.h - H_VISIBLE) as usize)
    }

    /// This line shows hi-res memory (see the module doc).
    pub fn shows_hires(&self) -> bool {
        self.shows_graphics() && self.hires
    }

    /// This line shows graphics: TEXT clear, and not the text window of the mixed mode.
    pub fn shows_graphics(&self) -> bool {
        let v4v2 = self.v & 0xA0 == 0xA0;
        !self.text && !(self.mixed && v4v2)
    }

    /// The address the scanner reads this cycle.
    pub fn address(&self) -> u16 {
        let (h, v) = (self.h as u16, self.v);
        let bit = |x: u16, n: u32| (x >> n) & 1;
        let (v3, v4) = (bit(v, 6), bit(v, 7));
        let sum = (0b1101 + ((h >> 3) & 7) + (v4 << 3 | v3 << 2 | v4 << 1 | v3)) & 15;
        let low = (h & 7) | sum << 3 | ((v >> 3) & 7) << 7;
        if self.shows_hires() {
            low | (v & 7) << 10 | if self.page2 { 0x4000 } else { 0x2000 }
        } else {
            low | if self.page2 { 0x0800 } else { 0x0400 } | if self.hbl() { 0x1000 } else { 0 }
        }
    }

    /// The line's mode byte as it stands.
    pub fn mode(&self) -> u8 {
        let mut m = 0;
        for (on, bit) in
            [(self.text, MODE_TEXT), (self.mixed, MODE_MIXED), (self.hires, MODE_HIRES), (self.page2, MODE_PAGE2)]
        {
            if on {
                m |= bit;
            }
        }
        if (self.frame_count / FLASH_FRAMES) % 2 == 1 {
            m |= MODE_FLASH;
        }
        if self.shows_graphics() {
            m |= MODE_GRAPHICS;
        }
        if self.shows_hires() {
            m |= MODE_SHOWS_HIRES;
        }
        m
    }

    /// The cycle's fetch (PHASE 1, before the CPU's access): `ram` at the scanner's address, kept in
    /// the frame on a displayed cycle.
    pub fn fetch(&mut self, ram: &PagedMem) {
        self.byte = ram.read8(self.address() as usize);
        if let Some(x) = self.column() {
            let line = self.line() as usize;
            self.frame.write8(line * COLUMNS + x, self.byte);
            if x == 0 {
                self.frame.write8(MODE_OFFSET + line, self.mode());
            }
        }
    }

    /// The scanner's step at the end of the cycle; true when a frame's picture is complete.
    pub fn step(&mut self) -> bool {
        match self.h {
            H_LONG => self.h = H_FIRST,
            H_LAST => {
                self.h = H_LONG;
                self.v = if self.v == V_LAST { V_FIRST } else { self.v + 1 };
                if self.v == V_BLANK {
                    self.frame_count += 1;
                    return true;
                }
            }
            h => self.h = h + 1,
        }
        false
    }

    /// An access to $C050-$C05F.
    pub fn switch(&mut self, a: u16) {
        let on = a & 1 != 0;
        match (a >> 1) & 7 {
            0 => self.text = on,
            1 => self.mixed = on,
            2 => self.page2 = on,
            3 => self.hires = on,
            n => {
                let bit = 1 << (n - 4);
                self.annunciators = if on { self.annunciators | bit } else { self.annunciators & !bit };
            }
        }
    }

    /// The frame buffer, the video's memory that changes.
    pub fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.frame]
    }

    pub fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.frame]
    }
}

impl Component for Video {
    fn save(&self, w: &mut Writer) {
        w.bool(self.text);
        w.bool(self.mixed);
        w.bool(self.page2);
        w.bool(self.hires);
        w.u8(self.annunciators);
        w.u8(self.h);
        w.u16(self.v);
        w.u8(self.byte);
        w.u64(self.frame_count);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.text = r.bool();
        self.mixed = r.bool();
        self.page2 = r.bool();
        self.hires = r.bool();
        self.annunciators = r.u8();
        self.h = r.u8();
        self.v = r.u16();
        self.byte = r.u8();
        self.frame_count = r.u64();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(v: u16, h: u8) -> Video {
        Video { v, h, ..Video::new() }
    }

    #[test]
    fn a_frame_is_262_lines_of_65_cycles() {
        let mut vid = Video::new();
        let mut ends = vec![];
        for c in 1..=3 * CYCLES_PER_FRAME {
            if vid.step() {
                ends.push(c);
            }
        }
        assert_eq!(ends, [CYCLES_PER_FRAME, 2 * CYCLES_PER_FRAME, 3 * CYCLES_PER_FRAME]);
        assert_eq!((vid.h, vid.v), (POWER_ON_H, POWER_ON_V));
        // the line's states: the long cycle, then $40-$7F; the vertical count moves into the long one
        let mut vid = at(0x100, 0x7E);
        let mut seen = vec![];
        for _ in 0..4 {
            vid.step();
            seen.push((vid.v, vid.h));
        }
        assert_eq!(seen, [(0x100, 0x7F), (0x101, 0x00), (0x101, 0x40), (0x101, 0x41)]);
        let mut vid = at(0x1FF, 0x7F);
        vid.step();
        assert_eq!((vid.v, vid.line()), (0xFA, 256));
    }

    #[test]
    fn text_addresses_follow_the_rows_and_hbl_reads_1000_higher() {
        // row 0 column 0, row 8 (the second third), row 23 column 39, page 2
        assert_eq!(at(0x100, 0x58).address(), 0x0400);
        assert_eq!(at(0x100 + 8 * 8, 0x58).address(), 0x0428);
        assert_eq!(at(0x100 + 16 * 8 + 3, 0x5A).address(), 0x0452, "a row's 8 lines read the same bytes");
        assert_eq!(at(0x100 + 23 * 8 + 7, 0x7F).address(), 0x07F7);
        let mut p2 = at(0x100 + 7 * 8, 0x58);
        p2.page2 = true;
        assert_eq!(p2.address(), 0x0B80);
        // HBL: the 25 bytes before a row's 40, $1000 up; the long cycle reads as $40 does
        assert_eq!(at(0x100, 0x57).address(), 0x147F);
        assert_eq!(at(0x100, 0x40).address(), 0x1468);
        assert_eq!(at(0x100, 0x00).address(), at(0x100, 0x40).address());
    }

    #[test]
    fn hires_addresses_and_the_mixed_text_window() {
        let mut v = at(0x100, 0x58);
        (v.text, v.hires) = (false, true);
        assert_eq!(v.address(), 0x2000);
        v.v = 0x101;
        assert_eq!(v.address(), 0x2400, "lines 1024 bytes apart");
        v.v = 0x100 + 63;
        assert_eq!(v.address(), 0x3F80);
        v.v = 0x100 + 64;
        assert_eq!(v.address(), 0x2028);
        v.h = 0x57;
        assert_eq!(v.address(), 0x2027, "no HBL bit in hi-res");
        v.page2 = true;
        v.h = 0x58;
        assert_eq!(v.address(), 0x4028);
        // mixed: from line 160 the text rows 20-23
        v.mixed = true;
        v.page2 = false;
        v.v = 0x100 + 159;
        assert!(v.shows_hires());
        v.v = 0x100 + 160;
        assert!(!v.shows_hires() && !v.shows_graphics());
        assert_eq!(v.address(), 0x0650, "text row 20");
        v.text = true;
        v.v = 0x100;
        assert_eq!(v.address(), 0x0400);
    }

    #[test]
    fn the_switches_set_on_odd_addresses() {
        let mut v = Video::new();
        for a in [0xC050, 0xC053, 0xC055, 0xC057, 0xC059, 0xC05F] {
            v.switch(a);
        }
        assert_eq!((v.text, v.mixed, v.page2, v.hires, v.annunciators), (false, true, true, true, 0b1001));
        assert_eq!(v.mode() & 0x0F, MODE_MIXED | MODE_HIRES | MODE_PAGE2);
        v.switch(0xC05E);
        assert_eq!(v.annunciators, 1);
    }

    #[test]
    fn displayed_fetches_go_to_the_frame() {
        let mut ram = PagedMem::new(0xC000);
        ram.write8(0x0428, 0xC1);
        ram.write8(0x1468, 0x99);
        let mut v = at(0x100 + 64, 0x58);
        v.fetch(&ram);
        assert_eq!((v.byte, v.frame.read8(64 * COLUMNS)), (0xC1, 0xC1));
        assert_eq!(v.frame.read8(MODE_OFFSET + 64), MODE_TEXT);
        let mut v = at(0x100, 0x40);
        v.fetch(&ram);
        assert_eq!(v.byte, 0x99, "HBL: the floating bus still has the byte");
        assert!(v.frame.bytes().iter().all(|&b| b == 0), "nothing displayed");
    }
}
