//! Denise: the bitplane shifters, the colour registers and the display window (HRM, "Playfield
//! Hardware" and "Interface Hardware"). Denise turns the words Agnus fetches into pixels, one
//! low-res pixel (two high-res ones) a tick, into the frame buffer.
//!
//! Agnus's bitplane DMA writes BPL1DAT-BPL6DAT; the 68000 or the copper can write them too. A
//! write to BPL1DAT loads every plane's data register into its 16-bit shifter at once, so plane 1
//! comes last in each fetch unit. Each tick the shifters move out one bit (low-res) or two
//! (high-res), MSB first, into a delay line per plane; the pixel shown takes each plane's bit from
//! `BPLDAT_TO_PIXEL` low-res pixels back, plus the scroll: BPLCON1's PF1H (bits 3-0) delays the
//! odd planes, PF2H (bits 7-4) the even ones, by 0-15 low-res pixels.
//!
//! The planes make a colour index, plane 1 in bit 0, which becomes a 12-bit colour by BPLCON0's
//! mode:
//!
//! - normal: COLOR(index), the planes BPU enables (up to 6 in low-res, 4 in high-res);
//! - extra half-brite, 6 low-res planes: an index of 32-63 is COLOR(index - 32) at half brightness;
//! - hold-and-modify (HOMOD), 5 or 6 low-res planes: planes 5 and 6 are a control code: 00 takes
//!   COLOR(planes 1-4); 01 keeps the previous pixel's colour with its blue replaced by planes 1-4,
//!   10 its red, 11 its green;
//! - dual playfield (DBLPF): planes 1, 3 and 5 are playfield 1 (COLOR00-07), planes 2, 4 and 6
//!   playfield 2 (COLOR08-15). An index of 0 is transparent and shows the other playfield, or
//!   COLOR00 when both are; playfield 1 is in front unless BPLCON2's PF2PRI (bit 6) is set.
//!
//! The display window: horizontally from DIWSTRT's H7-H0 up to, not including, DIWSTOP's
//! (H8 = 1), in low-res pixels; vertically from DIWSTRT's V7-V0 (V8 = 0) up to DIWSTOP's
//! (V8 = NOT V7). Outside it the border shows COLOR00. A colour register written in the middle of a
//! line changes the pixels from the one Denise outputs on the tick of the write. Outside the window
//! HAM's held colour is reset to COLOR00, so a line's first HAM pixel modifies COLOR00: a choice,
//! which the HRM does not settle (Task 24 checks it against vAmiga).
//!
//! The low-res pixel counter is `2 * h + half`, in DIW units: a fetch unit starting at CCK s shows
//! its first pixel at `2 * s + DDF_TO_PIXEL` (the HRM's formula; the exact pixel is an ESTIMATE).
//! The frame buffer `frame` holds FRAME_W x FRAME_H 12-bit colours (little-endian, two bytes a
//! high-res pixel) from low-res pixel FRAME_X0 and line FRAME_Y0, two rows a line: with
//! interlace (BPLCON0's LACE) a long frame fills each line's odd row and a short frame its even
//! row (ESTIMATE: which field goes on which row; Task 24 settles it with a two-field interlace
//! scene); without, a line fills both. A line ends at pixel $1C5 (h $E2, its second tick), so the
//! buffer's last 6 low-res columns ($1C6-$1CB) are never drawn.

use super::timing::{BPLDAT_TO_PIXEL, FRAME_H, FRAME_LINES, FRAME_LORES, FRAME_W, FRAME_X0, FRAME_Y0};
use crate::{Component, PagedMem, Reader, Writer};

/// BPLCON0's bits Denise uses.
pub mod bplcon0 {
    pub const HIRES: u16 = 1 << 15;
    /// Hold-and-modify.
    pub const HOMOD: u16 = 1 << 11;
    /// Dual playfield.
    pub const DBLPF: u16 = 1 << 10;
    /// Interlace.
    pub const LACE: u16 = 1 << 2;
}

/// BPLCON2's playfield 2 priority bit.
pub const PF2PRI: u16 = 1 << 6;

pub struct Denise {
    pub bplcon0: u16,
    pub bplcon1: u16,
    pub bplcon2: u16,
    /// BPL1DAT-BPL6DAT.
    pub bpldat: [u16; 6],
    /// COLOR00-COLOR31, 12 bits each.
    pub color: [u16; 32],
    pub diwstrt: u16,
    pub diwstop: u16,
    /// FRAME_W * FRAME_H 12-bit colours, little-endian.
    pub frame: PagedMem,
    /// The planes' shift registers.
    shifter: [u16; 6],
    /// Each plane's bits shifted out, two a tick (one per high-res pixel, the first in the higher
    /// bit; a low-res pixel's bit twice), the newest in bits 1-0: the scroll's delay lines.
    delay: [u64; 6],
    /// The last pixel's colour, which HAM modifies.
    hold: u16,
    /// The low-res pixel counter of the last tick (DIW units).
    pub x: u16,
}

impl Default for Denise {
    fn default() -> Self {
        Denise::new()
    }
}

impl Denise {
    /// At power-on: every register clear, a black frame.
    pub fn new() -> Denise {
        Denise {
            bplcon0: 0,
            bplcon1: 0,
            bplcon2: 0,
            bpldat: [0; 6],
            color: [0; 32],
            diwstrt: 0,
            diwstop: 0,
            frame: PagedMem::new(FRAME_W * FRAME_H * 2),
            shifter: [0; 6],
            delay: [0; 6],
            hold: 0,
            x: 0,
        }
    }

    /// A BPLxDAT write (by DMA or the 68000); BPL1DAT loads every plane into the shifters.
    pub fn write_bpldat(&mut self, plane: u8, v: u16) {
        self.bpldat[(plane - 1) as usize] = v;
        if plane == 1 {
            self.shifter = self.bpldat;
        }
    }

    /// A COLORxx write (`n` 0-31): 12 bits.
    pub fn write_color(&mut self, n: usize, v: u16) {
        self.color[n] = v & 0xFFF;
    }

    /// The window's vertical span contains line `v`.
    fn in_lines(&self, v: u16) -> bool {
        let start = self.diwstrt >> 8;
        let stop = self.diwstop >> 8 | (!self.diwstop >> 15 & 1) << 8;
        (start..stop).contains(&v)
    }

    /// The window's horizontal span contains low-res pixel `x`.
    fn in_columns(&self, x: u16) -> bool {
        (self.diwstrt & 0xFF..self.diwstop & 0xFF | 0x100).contains(&x)
    }

    /// The planes the mode shows: BPU, at most 6 in low-res and 4 in high-res.
    // ESTIMATE: BPU 7 is undocumented in the HRM; treated as 6 here and in Agnus; it is commonly
    // reported as a 4-plane fetch with a 6-plane display (Task 24 checks it against vAmiga)
    fn planes(&self) -> u8 {
        let bpu = (self.bplcon0 >> 12 & 7) as u8;
        bpu.min(if self.bplcon0 & bplcon0::HIRES != 0 { 4 } else { 6 })
    }

    /// The colour of a pixel of colour index `i` (planes 1-6 in bits 0-5, only the `planes` the
    /// mode shows), in the mode BPLCON0 sets; HAM modifies `self.hold`.
    fn colour(&mut self, i: u8, planes: u8) -> u16 {
        let con = self.bplcon0;
        let lores = con & bplcon0::HIRES == 0;
        if con & bplcon0::DBLPF != 0 {
            let pf1 = i & 1 | i >> 1 & 2 | i >> 2 & 4;
            let pf2 = i >> 1 & 1 | i >> 2 & 2 | i >> 3 & 4;
            let front2 = self.bplcon2 & PF2PRI != 0;
            return match (pf1, pf2) {
                (0, 0) => self.color[0],
                (p, 0) => self.color[p as usize],
                (0, q) => self.color[8 + q as usize],
                (_, q) if front2 => self.color[8 + q as usize],
                (p, _) => self.color[p as usize],
            };
        }
        if con & bplcon0::HOMOD != 0 && lores && planes >= 5 {
            let data = (i & 15) as u16;
            self.hold = match i >> 4 {
                0 => self.color[data as usize],
                1 => self.hold & 0xFF0 | data,
                2 => self.hold & 0x0FF | data << 8,
                _ => self.hold & 0xF0F | data << 4,
            };
            return self.hold;
        }
        if i >= 32 {
            // extra half-brite: 6 low-res planes, neither HAM nor dual playfield
            return self.color[(i - 32) as usize] >> 1 & 0x777;
        }
        self.color[i as usize]
    }

    /// One tick: outputs one low-res pixel (two high-res) at beam (v, h, half).
    pub fn tick(&mut self, v: u16, h: u16, half: bool, lof: bool) {
        let x = 2 * h + half as u16;
        self.x = x;
        let (mut i0, mut i1) = (0u8, 0u8);
        // with nothing in the shifters or the delay lines (no bitplanes) every index is 0
        if self.shifter != [0; 6] || self.delay != [0; 6] {
            let hires = self.bplcon0 & bplcon0::HIRES != 0;
            for p in 0..6 {
                let s = self.shifter[p];
                let bits = if hires { s >> 14 } else { (s >> 15) * 3 };
                self.shifter[p] = if hires { s << 2 } else { s << 1 };
                self.delay[p] = self.delay[p] << 2 | bits as u64;
            }
            let (pf1, pf2) = ((self.bplcon1 & 15) as u32, (self.bplcon1 >> 4 & 15) as u32);
            for p in 0..6 {
                let back = BPLDAT_TO_PIXEL as u32 + if p % 2 == 0 { pf1 } else { pf2 };
                let pair = (self.delay[p] >> (2 * back)) as u8 & 3;
                i0 |= (pair >> 1) << p;
                i1 |= (pair & 1) << p;
            }
        }
        let (c0, c1) = if self.in_lines(v) && self.in_columns(x) {
            let planes = self.planes();
            let mask = ((1u16 << planes) - 1) as u8;
            let (i0, i1) = (i0 & mask, i1 & mask);
            let c0 = self.colour(i0, planes);
            // low-res pixels have i0 == i1; HAM's second pass would give the same colour
            (c0, if i1 == i0 { c0 } else { self.colour(i1, planes) })
        } else {
            // a choice the HRM does not settle: HAM's held colour is COLOR00 outside the window
            self.hold = self.color[0];
            (self.color[0], self.color[0])
        };
        if !(FRAME_Y0..FRAME_Y0 + FRAME_LINES as u16).contains(&v)
            || !(FRAME_X0..FRAME_X0 + FRAME_LORES as u16).contains(&x)
        {
            return;
        }
        let (y, col) = ((v - FRAME_Y0) as usize * 2, (x - FRAME_X0) as usize * 2);
        // ESTIMATE (Task 24, a two-field interlace scene): the long frame is the odd row
        let rows = match (self.bplcon0 & bplcon0::LACE != 0, lof) {
            (true, true) => 1..2,
            (true, false) => 0..1,
            (false, _) => 0..2,
        };
        let pair = c0 as u32 | (c1 as u32) << 16;
        for row in rows {
            self.frame.write32(((y + row) * FRAME_W + col) * 2, pair);
        }
    }

    /// The colour at column `x` (0..FRAME_W) of row `y` (0..FRAME_H) of the frame buffer.
    pub fn pixel(&self, x: usize, y: usize) -> u16 {
        self.frame.read16((y * FRAME_W + x) * 2)
    }
}

impl Component for Denise {
    fn save(&self, w: &mut Writer) {
        w.u16(self.bplcon0);
        w.u16(self.bplcon1);
        w.u16(self.bplcon2);
        for v in self.bpldat.iter().chain(&self.color).chain(&self.shifter) {
            w.u16(*v);
        }
        w.u16(self.diwstrt);
        w.u16(self.diwstop);
        for d in self.delay {
            w.u64(d);
        }
        w.u16(self.hold);
        w.u16(self.x);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.bplcon0 = r.u16();
        self.bplcon1 = r.u16();
        self.bplcon2 = r.u16();
        for v in self.bpldat.iter_mut().chain(self.color.iter_mut()).chain(self.shifter.iter_mut()) {
            *v = r.u16();
        }
        self.diwstrt = r.u16();
        self.diwstop = r.u16();
        for d in self.delay.iter_mut() {
            *d = r.u64();
        }
        self.hold = r.u16();
        self.x = r.u16();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amiga::timing::DDF_TO_PIXEL;

    const BLACK: u16 = 0x111;
    const RED: u16 = 0xF00;

    /// The standard PAL low-res window, `con0` in BPLCON0, COLOR00 = BLACK, COLOR01 = RED.
    fn denise(con0: u16) -> Denise {
        let mut d = Denise { bplcon0: con0, diwstrt: 0x2C81, diwstop: 0x2CC1, ..Denise::new() };
        d.color[0] = BLACK;
        d.color[1] = RED;
        d
    }

    /// Runs line `v` (a long frame); at CCK h of each `(h, words)`, writes BPL6DAT-BPL1DAT
    /// (plane 1 last, as in a fetch unit). `at` runs before each tick with its pixel counter.
    fn line_with(d: &mut Denise, v: u16, units: &[(u16, [u16; 6])], at: &mut dyn FnMut(&mut Denise, u16)) {
        for h in 0..227 {
            if let Some((_, w)) = units.iter().find(|u| u.0 == h) {
                for p in (1..=6).rev() {
                    d.write_bpldat(p, w[(p - 1) as usize]);
                }
            }
            for half in [false, true] {
                at(d, 2 * h + half as u16);
                d.tick(v, h, half, true);
            }
        }
    }

    fn line(d: &mut Denise, v: u16, units: &[(u16, [u16; 6])]) {
        line_with(d, v, units, &mut |_, _| {});
    }

    /// The colour of low-res pixel `x` (DIW units) on line `v`, row `row`; its two high-res
    /// columns must agree.
    fn lores(d: &Denise, x: u16, v: u16, row: usize) -> u16 {
        let (col, y) = ((x - FRAME_X0) as usize * 2, (v - FRAME_Y0) as usize * 2 + row);
        assert_eq!(d.pixel(col, y), d.pixel(col + 1, y), "a low-res pixel at {x:#X}");
        d.pixel(col, y)
    }

    /// The plane words that make `pixels` (colour indexes, the first in the MSB).
    fn words(pixels: &[u8]) -> [u16; 6] {
        let mut w = [0u16; 6];
        for (k, &i) in pixels.iter().enumerate() {
            for (p, word) in w.iter_mut().enumerate() {
                *word |= ((i >> p & 1) as u16) << (15 - k);
            }
        }
        w
    }

    /// A low-res fetch unit starting at DDFSTRT $38: plane 1 is fetched on its 8th CCK.
    const UNIT: u16 = 0x38 + 7;
    /// The unit's first pixel.
    const FIRST: u16 = 2 * 0x38 + DDF_TO_PIXEL;

    #[test]
    fn a_fetch_unit_at_ddfstrt_38_shows_from_pixel_81_msb_first_inside_the_window() {
        assert_eq!(FIRST, 0x81);
        let mut d = denise(0x1200);
        line(&mut d, 0x40, &[(UNIT, [0xC001, 0, 0, 0, 0, 0])]);
        let got: Vec<u16> = (0x80..0x92).map(|x| lores(&d, x, 0x40, 0)).collect();
        let mut want = vec![BLACK; 18];
        (want[1], want[2], want[16]) = (RED, RED, RED);
        assert_eq!(got, want);
        assert_eq!(lores(&d, 0x81, 0x40, 1), RED, "both rows without interlace");
        // the window cuts the unit's first pixel, and its lines
        let mut d = Denise { diwstrt: 0x2C82, ..denise(0x1200) };
        line(&mut d, 0x40, &[(UNIT, [0xC001, 0, 0, 0, 0, 0])]);
        assert_eq!((lores(&d, 0x81, 0x40, 0), lores(&d, 0x82, 0x40, 0)), (BLACK, RED));
        let mut d = denise(0x1200);
        line(&mut d, 0x2B, &[(UNIT, [0xC001, 0, 0, 0, 0, 0])]);
        assert_eq!(lores(&d, 0x81, 0x2B, 0), BLACK, "above the window");
        d.color[0] = 0x123;
        line(&mut d, 0x12C, &[(UNIT, [0xC001, 0, 0, 0, 0, 0])]);
        assert_eq!(lores(&d, 0x81, 0x12C, 0), 0x123, "DIWSTOP's line $2C is line $12C: V8 = NOT V7");
        assert_eq!(lores(&d, 0x50, 0x12C, 0), 0x123, "the border");
    }

    #[test]
    fn the_pixels_end_at_diwstops_column() {
        let mut d = denise(0x1200);
        let units: Vec<(u16, [u16; 6])> = (0..20).map(|k| (UNIT + 8 * k, [0xFFFF, 0, 0, 0, 0, 0])).collect();
        line(&mut d, 0x40, &units);
        assert_eq!(lores(&d, 0x80, 0x40, 0), BLACK);
        assert!((0x81..0x1C1).all(|x| lores(&d, x, 0x40, 0) == RED), "320 pixels");
        assert_eq!(lores(&d, 0x1C1, 0x40, 0), BLACK);
    }

    #[test]
    fn bplcon1_delays_the_odd_planes_by_pf1h_and_the_even_ones_by_pf2h() {
        let unit = [(UNIT, [0x8000, 0x8000, 0, 0, 0, 0])];
        let mut d = denise(0x2200);
        d.color[2] = 0x0F0;
        d.color[3] = 0x00F;
        line(&mut d, 0x40, &unit);
        assert_eq!(lores(&d, 0x81, 0x40, 0), 0x00F, "no scroll: colour 3");
        d.bplcon1 = 0x0003;
        line(&mut d, 0x40, &unit);
        let got: Vec<u16> = (0x81..0x86).map(|x| lores(&d, x, 0x40, 0)).collect();
        assert_eq!(got, [0x0F0, BLACK, BLACK, RED, BLACK], "plane 1 three pixels right");
        d.bplcon1 = 0x00F0;
        line(&mut d, 0x40, &unit);
        assert_eq!(lores(&d, 0x81, 0x40, 0), RED);
        assert_eq!(lores(&d, 0x81 + 15, 0x40, 0), 0x0F0, "plane 2 fifteen pixels right");
    }

    #[test]
    fn extra_half_brite_halves_colours_32_to_63() {
        let mut d = denise(0x6200);
        d.color[1] = 0xFA5;
        d.color[31] = 0x0FF;
        line(&mut d, 0x40, &[(UNIT, words(&[1, 33, 63, 31, 32]))]);
        let got: Vec<u16> = (0..5).map(|k| lores(&d, FIRST + k, 0x40, 0)).collect();
        assert_eq!(got, [0xFA5, 0x752, 0x077, 0x0FF, (BLACK >> 1) & 0x777]);
    }

    #[test]
    fn ham6_takes_a_register_or_modifies_blue_red_or_green_of_the_last_pixel() {
        let mut d = denise(0x6A00);
        d.color[3] = 0x123;
        // 00: COLOR03; 01: blue A; 10: red 5; 11: green 7; 00: COLOR00; 01 blue F
        line(&mut d, 0x40, &[(UNIT, words(&[3, 0x10 | 0xA, 0x20 | 5, 0x30 | 7, 0, 0x1F]))]);
        let got: Vec<u16> = (0..6).map(|k| lores(&d, FIRST + k, 0x40, 0)).collect();
        assert_eq!(got, [0x123, 0x12A, 0x52A, 0x57A, BLACK, 0x11F]);
        // the window's first pixel modifies the border's colour
        let mut d = denise(0x6A00);
        line(&mut d, 0x40, &[(UNIT, words(&[0x2F]))]);
        assert_eq!(lores(&d, FIRST, 0x40, 0), 0xF11);
    }

    #[test]
    fn dual_playfield_shows_the_front_playfield_and_sees_through_transparent_pixels() {
        // indexes: plane bits p1 p2 p3 p4 p5 p6 = bit 0..5. PF1 = planes 1,3,5; PF2 = planes 2,4,6.
        let pf = |a: u8, b: u8| {
            (a & 1) | (a >> 1 & 1) << 2 | (a >> 2 & 1) << 4 | (b & 1) << 1 | (b >> 1 & 1) << 3 | (b >> 2 & 1) << 5
        };
        let mut d = denise(0x6600);
        for n in 0..16 {
            d.color[n] = 0x100 + n as u16;
        }
        d.color[0] = BLACK;
        let unit = [(UNIT, words(&[pf(0, 0), pf(5, 0), pf(0, 3), pf(2, 7)]))];
        line(&mut d, 0x40, &unit);
        let got: Vec<u16> = (0..4).map(|k| lores(&d, FIRST + k, 0x40, 0)).collect();
        assert_eq!(got, [BLACK, 0x105, 0x10B, 0x102], "PF1 in front");
        d.bplcon2 = PF2PRI;
        line(&mut d, 0x40, &unit);
        let got: Vec<u16> = (0..4).map(|k| lores(&d, FIRST + k, 0x40, 0)).collect();
        assert_eq!(got, [BLACK, 0x105, 0x10B, 0x10F], "PF2 in front");
    }

    #[test]
    fn high_res_shows_two_pixels_a_tick() {
        let mut d = denise(0x9200);
        // a high-res unit starting at $3C: plane 1 on its 4th CCK; first pixel 2 * $3C + 9
        let x = 2 * 0x3C + 9;
        line(&mut d, 0x40, &[(0x3C + 3, [0xA001, 0, 0, 0, 0, 0])]);
        let col = (x - FRAME_X0) as usize * 2;
        let y = (0x40 - FRAME_Y0) as usize * 2;
        let got: Vec<u16> = (col - 1..col + 17).map(|c| d.pixel(c, y)).collect();
        let mut want = vec![BLACK; 18];
        (want[1], want[3], want[16]) = (RED, RED, RED);
        assert_eq!(got, want);
    }

    #[test]
    fn a_colour_write_mid_line_changes_the_pixels_from_where_it_lands() {
        let mut d = denise(0x1200);
        line_with(&mut d, 0x40, &[], &mut |d, x| {
            if x == 0x108 {
                d.write_color(0, 0x0F0);
            }
        });
        assert_eq!(lores(&d, 0x107, 0x40, 0), BLACK);
        assert_eq!(lores(&d, 0x108, 0x40, 0), 0x0F0);
        assert_eq!(lores(&d, 0x1C5, 0x40, 0), 0x0F0, "to the end of the line");
    }

    #[test]
    fn interlace_fills_the_odd_row_on_a_long_frame_and_the_even_row_on_a_short_one() {
        let mut d = denise(0x1204);
        let y = (0x40 - FRAME_Y0) as usize * 2;
        for h in 0..227 {
            d.tick(0x40, h, false, true);
            d.tick(0x40, h, true, true);
        }
        assert_eq!((d.pixel(100, y), d.pixel(100, y + 1)), (0, BLACK), "long frame: the odd row");
        d.color[0] = 0x222;
        for h in 0..227 {
            d.tick(0x40, h, false, false);
            d.tick(0x40, h, true, false);
        }
        assert_eq!((d.pixel(100, y), d.pixel(100, y + 1)), (0x222, BLACK), "short frame: the even row");
        d.bplcon0 = 0x1200;
        d.color[0] = 0x333;
        for h in 0..227 {
            d.tick(0x40, h, false, false);
            d.tick(0x40, h, true, false);
        }
        assert_eq!((d.pixel(100, y), d.pixel(100, y + 1)), (0x333, 0x333), "no interlace: both");
    }

    #[test]
    fn the_frame_buffer_covers_its_lines_and_columns_only() {
        let mut d = denise(0x1200);
        d.color[0] = 0xABC;
        for v in [FRAME_Y0 - 1, FRAME_Y0, FRAME_Y0 + FRAME_LINES as u16 - 1, FRAME_Y0 + FRAME_LINES as u16] {
            line(&mut d, v, &[]);
        }
        assert_eq!(d.pixel(0, 0), 0xABC);
        // the line's last pixel is $1C5 (h $E2, the second tick): the buffer's last 6 low-res
        // columns, $1C6-$1CB, stay as they were
        let last = (2 * 0xE2 + 1 - FRAME_X0) as usize * 2 + 1;
        assert_eq!(d.pixel(last, FRAME_H - 1), 0xABC);
        assert_eq!(d.pixel(last + 1, FRAME_H - 1), 0);
        assert_eq!(d.frame.bytes().len(), FRAME_W * FRAME_H * 2);
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut d = denise(0x6A04);
        (d.bplcon1, d.bplcon2) = (0x35, PF2PRI);
        d.color[17] = 0x987;
        line(&mut d, 0x40, &[(UNIT, words(&[0x3F, 7, 0x11]))]);
        d.write_bpldat(3, 0x5A5A);
        let mut w = Writer::new();
        d.save(&mut w);
        let mut e = Denise::new();
        let mut r = Reader::new(&w.buf);
        e.restore(&mut r);
        assert!(r.done());
        let mut w2 = Writer::new();
        e.save(&mut w2);
        assert_eq!(w.buf, w2.buf);
        assert_eq!((e.bpldat[2], e.color[17], e.x), (0x5A5A, 0x987, d.x));
    }
}
