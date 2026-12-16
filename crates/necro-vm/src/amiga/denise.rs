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
//! which the HRM does not settle (unsettled: denise.s's HAM scene is not on screen when the
//! references take their screenshots).
//!
//! The low-res pixel counter is `2 * h + half`, in DIW units: a fetch unit starting at CCK s shows
//! its first pixel at `2 * s + DDF_TO_PIXEL` (the HRM's formula; the exact pixel is an ESTIMATE,
//! see `timing::DDF_TO_PIXEL`).
//! The frame buffer `frame` holds FRAME_W x FRAME_H 12-bit colours (little-endian, two bytes a
//! high-res pixel) from low-res pixel FRAME_X0 and line FRAME_Y0, two rows a line: with
//! interlace (BPLCON0's LACE) a long frame fills each line's odd row and a short frame its even
//! row (ESTIMATE: which field goes on which row; unsettled: no program here shows an interlaced
//! picture); without, a line fills both. A line ends at pixel $1C5 (h $E2, its second tick), so the
//! buffer's last 6 low-res columns ($1C6-$1CB) are never drawn.
//!
//! Sprites (HRM, "Sprites"): eight, 16 low-res pixels wide, in any resolution. Denise sees only
//! their horizontal side: Agnus's sprite DMA (or the 68000, or the copper) writes SPRxPOS,
//! SPRxCTL, SPRxDATA and SPRxDATB, and Agnus decides the lines. A write to DATA arms the sprite,
//! one to CTL disarms it. An armed sprite loads DATA and DATB into its shifters when the pixel
//! counter reaches its HSTART (POS bits 7-0 as HSTART's bits 8-1, CTL bit 0 as bit 0, in low-res
//! pixels) plus `SPRITE_TO_PIXEL` (see there), every line until it is disarmed, and shows 16
//! pixels, MSB first: DATA gives each pixel's bit 0, DATB its bit 1. Value 0 is transparent; 1-3
//! are COLOR17-19 for sprites 0 and 1, 21-23 for 2 and 3, 25-27 for 4 and 5, 29-31 for 6 and 7.
//! An odd sprite whose CTL has ATT (bit 7) is attached to the even one before it: the pair's four
//! bits (the odd sprite's in bits 3-2) make one 15-colour sprite, COLOR17-31.
//!
//! Priorities: a lower-numbered sprite is in front of a higher one. BPLCON2's PF1P (bits 2-0) and
//! PF2P (bits 5-3) put each playfield behind that many sprite pairs (0: in front of every sprite,
//! 4: behind all; 5-7 act as 4 here, an ESTIMATE); a playfield's pixel of colour 0 is
//! transparent. A single playfield takes PF2P (an ESTIMATE: the HRM leaves it open; unsettled:
//! sprites.s, whose picture matches vAmiga v6.0b2's, sets PF1P and PF2P alike).
//! Sprites show only inside the display window: the HRM's ECS chapter adds BPLCON3's BRDRSPRT
//! precisely so that sprites can show in the border, outside the window, which the original
//! Denise cannot do.
//!
//! Collisions: CLXDAT collects, until a read clears it, the collisions CLXCON enables. A
//! playfield "matches" at a pixel when each of its planes that CLXCON's ENBP1-6 (bits 11-6)
//! enables has the value of its MVBP1-6 bit (bits 5-0); with no plane enabled it always matches.
//! The odd planes are one playfield, the even planes the other, in either mode. A sprite group is
//! the even sprite, and the odd one too if CLXCON's ENSP1/3/5/7 (bits 12-15) includes it. Bit 0:
//! the odd and even planes match together; bits 1-4: the odd planes and group 0, 2, 4, 6, where
//! the even planes must match too; bits 5-8: the even planes and each group; bits 9-14: groups
//! 0-2, 0-4, 0-6, 2-4, 2-6, 4-6. That the odd planes' bits need the even planes' match is not
//! the HRM's (which has each playfield on its own, as MAME 0.276 does): it matches vAmiga v6.0b2
//! and FS-UAE 3.1.66, which agree on five CLXCON settings over one plane ($0041, $0042, $0081,
//! $0082, $00C3), where a sprite over the odd planes with no odd plane enabled, or with the even
//! ones never matching, collides with nothing. Denise checks collisions inside the display window
//! only (an ESTIMATE; no reference shows otherwise). CLXDAT's bit 15 reads 1 (the HRM lists it as
//! "not used"): ESTIMATE, matches vAmiga v6.0b2, MAME 0.276 and FS-UAE 3.1.66.

use super::timing::{BPLDAT_TO_PIXEL, FRAME_H, FRAME_LINES, FRAME_LORES, FRAME_W, FRAME_X0, FRAME_Y0, SPRITE_TO_PIXEL};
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

/// A sprite's registers as Denise holds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sprite {
    pub pos: u16,
    pub ctl: u16,
    pub data: u16,
    pub datb: u16,
    /// DATA was written since CTL: the sprite shows at HSTART.
    pub armed: bool,
}

impl Sprite {
    /// HSTART, 9 bits, in low-res pixels.
    pub fn hstart(&self) -> u16 {
        (self.pos & 0xFF) << 1 | self.ctl & 1
    }
}

/// CLXDAT's bit 15, "not used" in the HRM, which reads 1.
const CLXDAT_UNUSED: u16 = 0x8000;

/// CLXDAT's bits 9-14: the sprite groups that collide with each other.
const GROUP_PAIRS: [(u16, u16); 6] = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];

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
    /// SPR0-SPR7's registers.
    pub sprites: [Sprite; 8],
    /// CLXCON.
    pub clxcon: u16,
    /// The collisions since CLXDAT was last read.
    pub clx: u16,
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
    /// The sprites' shift registers: DATA's and DATB's.
    spr_a: [u16; 8],
    spr_b: [u16; 8],
    /// Each sprite's pixels left to shift out.
    spr_left: [u8; 8],
    /// The sprites shifting out pixels, one bit each.
    spr_live: u8,
    /// The armed sprites, one bit each (`Sprite::armed`).
    spr_armed: u8,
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
            sprites: [Sprite::default(); 8],
            clxcon: 0,
            clx: 0,
            frame: PagedMem::new(FRAME_W * FRAME_H * 2),
            shifter: [0; 6],
            delay: [0; 6],
            hold: 0,
            x: 0,
            spr_a: [0; 8],
            spr_b: [0; 8],
            spr_left: [0; 8],
            spr_live: 0,
            spr_armed: 0,
        }
    }

    /// A write to sprite `n`'s register `reg`: 0 POS, 1 CTL (disarms), 2 DATA (arms), 3 DATB.
    pub fn write_sprite(&mut self, n: u8, reg: u8, v: u16) {
        let s = &mut self.sprites[n as usize];
        match reg {
            0 => s.pos = v,
            1 => (s.ctl, s.armed) = (v, false),
            2 => (s.data, s.armed) = (v, true),
            _ => s.datb = v,
        }
        self.spr_armed = self.spr_armed & !(1 << n) | (s.armed as u8) << n;
    }

    /// A CLXDAT read: the collisions since the last read, which it clears.
    pub fn clxdat(&mut self) -> u16 {
        let value = self.clxdat_peek();
        self.clx = 0;
        value
    }

    /// CLXDAT's value without clearing it (the debugger's view). Bit 15, "not used" in the HRM,
    /// reads 1: ESTIMATE, matches vAmiga v6.0b2 (and MAME 0.276 and FS-UAE 3.1.66).
    pub fn clxdat_peek(&self) -> u16 {
        self.clx | CLXDAT_UNUSED
    }

    /// The sprites' pixels at counter `x`: sprite n's 2-bit value in bits 2n+1-2n. An armed
    /// sprite whose HSTART comes up loads its shifters first.
    fn sprite_pixels(&mut self, x: u16) -> u16 {
        let mut armed = self.spr_armed;
        while armed != 0 {
            let n = armed.trailing_zeros() as usize;
            armed &= armed - 1;
            let s = &self.sprites[n];
            if s.hstart() + SPRITE_TO_PIXEL == x {
                (self.spr_a[n], self.spr_b[n], self.spr_left[n]) = (s.data, s.datb, 16);
                self.spr_live |= 1 << n;
            }
        }
        let mut out = 0u16;
        let mut live = self.spr_live;
        while live != 0 {
            let n = live.trailing_zeros() as usize;
            live &= live - 1;
            let (a, b) = (self.spr_a[n], self.spr_b[n]);
            out |= (a >> 15 | b >> 15 << 1) << (2 * n);
            (self.spr_a[n], self.spr_b[n]) = (a << 1, b << 1);
            self.spr_left[n] -= 1;
            if self.spr_left[n] == 0 {
                self.spr_live &= !(1 << n);
            }
        }
        out
    }

    /// The front sprite among `spr`'s pixels (as `sprite_pixels` gives them): its pair (0-3)
    /// and its colour, if any is not transparent.
    fn front_sprite(&self, spr: u16) -> Option<(u16, u16)> {
        (0..4).find_map(|p| {
            let (even, odd) = (spr >> (4 * p) & 3, spr >> (4 * p + 2) & 3);
            let colour = if self.sprites[2 * p as usize + 1].ctl & 0x80 != 0 {
                (even | odd << 2 != 0).then_some(16 + (even | odd << 2))
            } else if even != 0 {
                Some(16 + 4 * p + even)
            } else {
                (odd != 0).then_some(16 + 4 * p + odd)
            };
            colour.map(|c| (p, self.color[c as usize]))
        })
    }

    /// The playfield pixel of index `i` (masked to the planes shown) is in front of sprite pair
    /// `pair`.
    fn playfield_in_front(&self, i: u8, pair: u16) -> bool {
        if i == 0 {
            return false;
        }
        let (pf1p, pf2p) = (self.bplcon2 & 7, self.bplcon2 >> 3 & 7);
        let code = if self.bplcon0 & bplcon0::DBLPF != 0 {
            let (pf1, pf2) = (i & 0x15 != 0, i & 0x2A != 0);
            if pf2 && (!pf1 || self.bplcon2 & PF2PRI != 0) {
                pf2p
            } else {
                pf1p
            }
        } else {
            pf2p
        };
        pair >= code
    }

    /// The odd and the even planes of index `i` match CLXCON's enabled planes.
    fn planes_match(&self, i: u8) -> (bool, bool) {
        let (enbp, mvbp) = ((self.clxcon >> 6 & 0x3F) as u8, (self.clxcon & 0x3F) as u8);
        let m = (i ^ mvbp) & enbp;
        (m & 0x15 == 0, m & 0x2A == 0)
    }

    /// Collects the collisions of a pixel inside the window: playfield indexes `i0` and `i1`
    /// (the two high-res halves; equal in low-res), sprite pixels `spr`.
    fn collide(&mut self, i0: u8, i1: u8, spr: u16) {
        // without sprites only bit 0 can change, and it stays set until a read clears it
        if spr == 0 && self.clx & 1 != 0 {
            return;
        }
        let (o0, e0) = self.planes_match(i0);
        // the odd planes collide with a sprite only where the even planes match too (vAmiga)
        let (odd, even) = if i1 == i0 {
            (o0 && e0, e0)
        } else {
            let (o1, e1) = self.planes_match(i1);
            self.clx |= (o1 && e1) as u16;
            (o0 && e0 || o1 && e1, e0 || e1)
        };
        self.clx |= (o0 && e0) as u16;
        if spr == 0 {
            return;
        }
        let mut hit = [false; 4];
        for (g, h) in hit.iter_mut().enumerate() {
            let odd_on = self.clxcon >> (12 + g) & 1 != 0;
            *h = spr >> (4 * g) & 3 != 0 || odd_on && spr >> (4 * g + 2) & 3 != 0;
            if *h {
                self.clx |= (odd as u16) << (1 + g) | (even as u16) << (5 + g);
            }
        }
        for (k, &(a, b)) in GROUP_PAIRS.iter().enumerate() {
            if hit[a as usize] && hit[b as usize] {
                self.clx |= 1 << (9 + k);
            }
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
    // reported as a 4-plane fetch with a 6-plane display (unsettled: no program here sets it)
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
            let (pf1, pf2) = ((self.bplcon1 & 15) as u32, (self.bplcon1 >> 4 & 15) as u32);
            // each plane's bit pair from `back` low-res pixels ago: two bits a pixel
            let back = [2 * (BPLDAT_TO_PIXEL as u32 + pf1), 2 * (BPLDAT_TO_PIXEL as u32 + pf2)];
            for p in 0..6 {
                let s = self.shifter[p];
                let (bits, rest) = if hires { (s >> 14, s << 2) } else { ((s >> 15) * 3, s << 1) };
                self.shifter[p] = rest;
                let d = self.delay[p] << 2 | bits as u64;
                self.delay[p] = d;
                let pair = (d >> back[p % 2]) as u8 & 3;
                i0 |= (pair >> 1) << p;
                i1 |= (pair & 1) << p;
            }
        }
        // the sprites shift whether or not the window shows them
        let spr = if self.spr_armed | self.spr_live != 0 { self.sprite_pixels(x) } else { 0 };
        let (c0, c1) = if self.in_lines(v) && self.in_columns(x) {
            let planes = self.planes();
            let mask = ((1u16 << planes) - 1) as u8;
            let (i0, i1) = (i0 & mask, i1 & mask);
            let mut c0 = self.colour(i0, planes);
            // low-res pixels have i0 == i1; HAM's second pass would give the same colour
            let mut c1 = if i1 == i0 { c0 } else { self.colour(i1, planes) };
            self.collide(i0, i1, spr);
            if let Some((pair, colour)) = if spr != 0 { self.front_sprite(spr) } else { None } {
                if !self.playfield_in_front(i0, pair) {
                    c0 = colour;
                }
                if !self.playfield_in_front(i1, pair) {
                    c1 = colour;
                }
            }
            (c0, c1)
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
        // ESTIMATE, unsettled (no interlaced picture here): the long frame is the odd row
        let rows = match (self.bplcon0 & bplcon0::LACE != 0, lof) {
            (true, true) => 1..2,
            (true, false) => 0..1,
            (false, _) => 0..2,
        };
        let pair = c0 as u32 | (c1 as u32) << 16;
        for row in rows {
            // a write marks the page dirty for the next snapshot: only when the pixels change
            let at = ((y + row) * FRAME_W + col) * 2;
            if self.frame.read32(at) != pair {
                self.frame.write32(at, pair);
            }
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
        for s in &self.sprites {
            for v in [s.pos, s.ctl, s.data, s.datb] {
                w.u16(v);
            }
            w.bool(s.armed);
        }
        w.u16(self.clxcon);
        w.u16(self.clx);
        for n in 0..8 {
            w.u16(self.spr_a[n]);
            w.u16(self.spr_b[n]);
            w.u8(self.spr_left[n]);
        }
        w.u8(self.spr_live);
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
        self.spr_armed = 0;
        for (n, s) in self.sprites.iter_mut().enumerate() {
            (s.pos, s.ctl, s.data, s.datb) = (r.u16(), r.u16(), r.u16(), r.u16());
            s.armed = r.bool();
            self.spr_armed |= (s.armed as u8) << n;
        }
        self.clxcon = r.u16();
        self.clx = r.u16();
        for n in 0..8 {
            self.spr_a[n] = r.u16();
            self.spr_b[n] = r.u16();
            self.spr_left[n] = r.u8();
        }
        self.spr_live = r.u8();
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

    /// Sets sprite `n` at HSTART `hstart` with `data` and `datb`, armed.
    fn sprite(d: &mut Denise, n: u8, hstart: u16, data: u16, datb: u16) {
        d.write_sprite(n, 0, 0x3000 | hstart >> 1);
        d.write_sprite(n, 1, 0x4000 | hstart & 1 | d.sprites[n as usize].ctl & 0x80);
        d.write_sprite(n, 3, datb);
        d.write_sprite(n, 2, data);
    }

    /// Sprite colours: COLOR16 + k = $A00 + k.
    fn sprite_colours(d: &mut Denise) {
        for k in 0..16 {
            d.color[16 + k] = 0xA00 + k as u16;
        }
    }

    #[test]
    fn an_armed_sprite_shows_16_pixels_from_hstart_every_line_until_ctl_disarms_it() {
        let mut d = denise(0x0200);
        sprite_colours(&mut d);
        // pixels: 1, 2, 3, then 0 (transparent) x 12, then 3
        sprite(&mut d, 0, 0x90, 0xA001, 0x6001);
        assert!(d.sprites[0].armed);
        assert_eq!(d.sprites[0].hstart(), 0x90);
        let first = 0x90 + SPRITE_TO_PIXEL;
        for v in [0x40, 0x41] {
            line(&mut d, v, &[]);
            let got: Vec<u16> = (first - 1..first + 17).map(|x| lores(&d, x, v, 0)).collect();
            let mut want = vec![BLACK; 18];
            (want[1], want[2], want[3], want[16]) = (0xA01, 0xA02, 0xA03, 0xA03);
            assert_eq!(got, want, "line {v:#X}");
        }
        // HSTART's bit 0 is CTL's bit 0: an odd position
        sprite(&mut d, 0, 0x91, 0x8000, 0);
        line(&mut d, 0x42, &[]);
        assert_eq!((lores(&d, first, 0x42, 0), lores(&d, first + 1, 0x42, 0)), (BLACK, 0xA01));
        d.write_sprite(0, 1, 0);
        assert!(!d.sprites[0].armed, "CTL disarms");
        line(&mut d, 0x43, &[]);
        assert_eq!(lores(&d, first + 1, 0x43, 0), BLACK);
        // the sprite pairs' colours: sprite n takes 17 + 4 * (n / 2)
        for n in 0..8u8 {
            let mut d = denise(0x0200);
            sprite_colours(&mut d);
            sprite(&mut d, n, 0xA0, 0xC000, 0xA000);
            line(&mut d, 0x40, &[]);
            let got: Vec<u16> = (0..3).map(|k| lores(&d, 0xA0 + SPRITE_TO_PIXEL + k, 0x40, 0)).collect();
            let c = 0xA00 + 4 * (n as u16 / 2);
            assert_eq!(got, [c + 3, c + 1, c + 2], "sprite {n}");
        }
        // only inside the window
        let mut d = denise(0x0200);
        sprite_colours(&mut d);
        sprite(&mut d, 3, 0x78, 0xFFFF, 0);
        line(&mut d, 0x40, &[]);
        let got: Vec<u16> = (0x7F..0x83).map(|x| lores(&d, x, 0x40, 0)).collect();
        assert_eq!(got, [BLACK, BLACK, 0xA05, 0xA05]);
        line(&mut d, 0x2B, &[]);
        assert_eq!(lores(&d, 0x81, 0x2B, 0), BLACK, "above the window");
    }

    #[test]
    fn an_attached_pair_makes_15_colours_from_16_to_31() {
        let mut d = denise(0x0200);
        sprite_colours(&mut d);
        d.write_sprite(3, 1, 0x80); // ATT on sprite 3
                                    // values 1, 2, 4, 8, 15, 0: sprite 2 has bits 0-1, sprite 3 bits 2-3
        sprite(&mut d, 2, 0x90, 0b1000_1000_0000_0000, 0b0100_1000_0000_0000);
        sprite(&mut d, 3, 0x90, 0b0010_1000_0000_0000, 0b0001_1000_0000_0000);
        assert_eq!(d.sprites[3].ctl & 0x80, 0x80);
        line(&mut d, 0x40, &[]);
        let got: Vec<u16> = (0..6).map(|k| lores(&d, 0x90 + SPRITE_TO_PIXEL + k, 0x40, 0)).collect();
        assert_eq!(got, [0xA01, 0xA02, 0xA04, 0xA08, 0xA0F, BLACK]);
    }

    #[test]
    fn lower_sprites_are_in_front_and_bplcon2_puts_playfields_in_front_of_sprite_pairs() {
        let mut d = denise(0x1200);
        sprite_colours(&mut d);
        let x = FIRST;
        let s = x - SPRITE_TO_PIXEL;
        // sprites 5 and 2 over pixel x; sprite 5 alone over x + 1 and x + 2; the plane under x
        // and x + 1
        sprite(&mut d, 5, s, 0xE000, 0);
        sprite(&mut d, 2, s, 0x8000, 0);
        let unit = [(UNIT, [0xC000, 0, 0, 0, 0, 0])];
        let pixels = |d: &mut Denise| {
            line(d, 0x40, &unit);
            [x, x + 1, x + 2].map(|x| lores(d, x, 0x40, 0))
        };
        // PF2P (a single playfield) = 4: behind every pair
        d.bplcon2 = 4 << 3;
        assert_eq!(pixels(&mut d), [0xA05, 0xA09, 0xA09], "sprite 2 in front of sprite 5");
        d.bplcon2 = 2 << 3;
        assert_eq!(pixels(&mut d), [0xA05, RED, 0xA09], "behind pairs 0-1, in front of 2-3");
        d.bplcon2 = 1 << 3;
        assert_eq!(pixels(&mut d), [RED, RED, 0xA09], "in front of pair 1 too");
        d.bplcon2 = 0;
        assert_eq!(pixels(&mut d), [RED, RED, 0xA09], "colour 0 is transparent");
        // dual playfield: PF1 (plane 1) behind every pair, PF2 (plane 2) in front of every pair
        let mut d = denise(0x2600);
        sprite_colours(&mut d);
        d.color[9] = 0x0F0;
        d.bplcon2 = 4;
        sprite(&mut d, 0, s, 0xF000, 0);
        line(&mut d, 0x40, &[(UNIT, [0xC000, 0x3000, 0, 0, 0, 0])]);
        let got: Vec<u16> = (0..5).map(|k| lores(&d, x + k, 0x40, 0)).collect();
        assert_eq!(got, [0xA01, 0xA01, 0x0F0, 0x0F0, BLACK]);
    }

    #[test]
    fn clxdat_collects_the_collisions_clxcon_enables_and_a_read_clears_it() {
        let mut d = denise(0x2200);
        let s = FIRST - SPRITE_TO_PIXEL;
        // ENBP1, MVBP1: plane 1 set matches the odd planes; ENBP2 MVBP2 the even ones
        d.clxcon = 0x0003 << 6 | 0x0003;
        let run = |d: &mut Denise, planes: [u16; 6]| {
            line(d, 0x40, &[(UNIT, planes)]);
            d.clxdat()
        };
        sprite(&mut d, 0, s, 0x8000, 0);
        assert_eq!(run(&mut d, [0x8000, 0, 0, 0, 0, 0]), 0x8000, "the odd planes alone: no collision (vAmiga)");
        assert_eq!(d.clxdat(), 0x8000, "the read cleared it; bit 15 reads 1");
        d.clxcon = 0x0001 << 6 | 0x0001;
        sprite(&mut d, 0, s, 0x8000, 0);
        let both = 1 | 1 << 1 | 1 << 5;
        assert_eq!(run(&mut d, [0x8000, 0, 0, 0, 0, 0]), 0x8000 | both, "ENBP1 only: the even planes always match");
        d.clxcon = 0x0003 << 6 | 0x0003;
        sprite(&mut d, 0, s, 0x8000, 0);
        assert_eq!(run(&mut d, [0x8000, 0x8000, 0, 0, 0, 0]), 0x8000 | both, "both playfields");
        sprite(&mut d, 0, s, 0x8000, 0);
        assert_eq!(run(&mut d, [0x4000, 0, 0, 0, 0, 0]), 0x8000, "no overlap");
        // sprite 1 counts for group 0 only with ENSP1 (plane 1 alone matches both playfields: bit 0)
        d.clxcon = 0x0001 << 6 | 0x0001;
        d.write_sprite(0, 1, 0);
        sprite(&mut d, 1, s + 1, 0x8000, 0);
        assert_eq!(run(&mut d, [0x4000, 0, 0, 0, 0, 0]), 0x8001);
        d.clxcon |= 1 << 12;
        sprite(&mut d, 1, s + 1, 0x8000, 0);
        assert_eq!(run(&mut d, [0x4000, 0, 0, 0, 0, 0]), 0x8000 | both);
        // sprites 2 and 6 overlap: groups 1 and 3, CLXDAT bit 13
        d.clxcon = 0x0003 << 6 | 0x0003;
        sprite(&mut d, 2, s + 40, 0x8000, 0);
        sprite(&mut d, 6, s + 40, 0x8000, 0);
        assert_eq!(run(&mut d, [0; 6]), 0x8000 | 1 << 13);
        // no plane enabled: the playfields always match, even with no planes
        for n in 0..8 {
            d.write_sprite(n, 1, 0);
        }
        d.clxcon = 0;
        sprite(&mut d, 4, s + 40, 0x8000, 0);
        assert_eq!(run(&mut d, [0; 6]), 0x8000 | 1 | 1 << 3 | 1 << 7);
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut d = denise(0x6A04);
        sprite(&mut d, 6, 0x101, 0x1234, 0x5678);
        d.clxcon = 0xF0F0;
        d.clx = 0x0402;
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
