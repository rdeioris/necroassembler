//! The background, dot by dot (after the NESdev wiki's "PPU rendering" and "PPU scrolling").
//!
//! **The fetches.** On a line that fetches (0-239 and the pre-render line 261) with rendering on,
//! every 8 dots of 1-256 and 321-336 fetch one tile in four 2-dot accesses: the nametable byte at
//! $2000 | (v & $0FFF), the attribute byte at $23C0 | (v & $0C00) | (coarse Y / 4) << 3 | coarse
//! X / 4, then the tile's pattern low and high planes at the PPUCTRL bit 4 table + tile × 16 + fine
//! Y. Each access is made on its second dot. Dots 337-340 fetch the nametable byte twice more,
//! unused.
//!
//! **The shifters.** Two 16-bit pattern shifters and two attribute shifters (the palette's two
//! bits, spread over 8 pixels) shift one bit a dot over 1-256 and 321-336; the tile just fetched
//! enters their low 8 bits on the eighth dot of its fetch, after that dot's shift (the wiki's
//! reload on dots 9, 17, ... 257, at the start of the next dot). So the two tiles fetched over
//! 321-336 are in place for the next line's dot 1, and a pixel is bit 15 - x of the shifters.
//!
//! **v's updates** (rendering on, on a line that fetches): coarse X increments after each tile's
//! last fetch (dots 8, 16, ... 256, 328, 336), wrapping into the horizontal nametable bit; Y
//! increments on dot 256, fine Y then coarse Y, 29 wrapping to 0 into the vertical nametable bit
//! (31 wraps without it); dot 257 copies t's horizontal bits into v; the pre-render line's dots
//! 280-304 copy its vertical bits.
//!
//! **The pixel.** Dots 1-256 of lines 0-239 put pixel dot - 1 in the frame buffer: the background's
//! 2-bit colour and palette (0 when the background is off, or in the left 8 pixels with PPUMASK bit
//! 1 clear), colour 0 being the backdrop ($3F00); greyscale keeps the index's bits 5-4. With
//! rendering off the PPU draws the backdrop, or the palette entry v points at when v is in
//! $3F00-$3FFF. The pixel is the palette index with PPUMASK's emphasis bits (`super::pixel`).
//! Sprites are mixed in as `sprites.rs` says. The output pipeline's delay (the wiki: the first
//! pixel comes out on dot 4) shifts the picture, not what is in it, so pixels go to the frame
//! buffer on their dot.

use super::{pixel, Ppu, WIDTH};
use crate::nes::mapper::Cartridge;
use crate::{Component, Reader, Writer};

/// The background pipeline: the bytes fetched for the next tile and the shifters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Background {
    /// The next tile's nametable byte, its palette (from the attribute byte, 0-3), its pattern
    /// planes.
    pub tile: u8,
    pub attr: u8,
    pub low: u8,
    pub high: u8,
    /// The shifters: pattern planes, palette bits 0 and 1.
    pub shift_low: u16,
    pub shift_high: u16,
    pub shift_attr0: u16,
    pub shift_attr1: u16,
}

impl Background {
    fn shift(&mut self) {
        self.shift_low <<= 1;
        self.shift_high <<= 1;
        self.shift_attr0 <<= 1;
        self.shift_attr1 <<= 1;
    }

    fn reload(&mut self) {
        let spread = |bit: bool| if bit { 0xFF } else { 0x00 };
        self.shift_low = (self.shift_low & 0xFF00) | self.low as u16;
        self.shift_high = (self.shift_high & 0xFF00) | self.high as u16;
        self.shift_attr0 = (self.shift_attr0 & 0xFF00) | spread(self.attr & 1 != 0);
        self.shift_attr1 = (self.shift_attr1 & 0xFF00) | spread(self.attr & 2 != 0);
    }

    /// The background's colour (0-3) and palette (0-3) at fine X `x`.
    fn pixel(&self, x: u8) -> (u8, u8) {
        let bit = 15 - x as u16;
        let colour = ((self.shift_high >> bit) & 1) << 1 | ((self.shift_low >> bit) & 1);
        let palette = ((self.shift_attr1 >> bit) & 1) << 1 | ((self.shift_attr0 >> bit) & 1);
        (colour as u8, palette as u8)
    }
}

impl Component for Background {
    fn save(&self, w: &mut Writer) {
        for v in [self.tile, self.attr, self.low, self.high] {
            w.u8(v);
        }
        for v in [self.shift_low, self.shift_high, self.shift_attr0, self.shift_attr1] {
            w.u16(v);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in [&mut self.tile, &mut self.attr, &mut self.low, &mut self.high] {
            *v = r.u8();
        }
        for v in [&mut self.shift_low, &mut self.shift_high, &mut self.shift_attr0, &mut self.shift_attr1] {
            *v = r.u16();
        }
    }
}

impl Ppu {
    /// v's coarse X + 1, from 31 to 0 into the other horizontal nametable.
    pub fn inc_coarse_x(&mut self) {
        if self.v & 0x001F == 31 {
            self.v = (self.v & !0x001F) ^ 0x0400;
        } else {
            self.v += 1;
        }
    }

    /// v's fine Y + 1, carrying into coarse Y; coarse Y wraps from 29 to 0 into the other vertical
    /// nametable, and from 31 to 0 without (an attribute row used as tiles).
    pub fn inc_y(&mut self) {
        if self.v & 0x7000 != 0x7000 {
            self.v += 0x1000;
            return;
        }
        self.v &= !0x7000;
        let y = match (self.v >> 5) & 31 {
            29 => {
                self.v ^= 0x0800;
                0
            }
            31 => 0,
            y => y + 1,
        };
        self.v = (self.v & !0x03E0) | y << 5;
    }

    /// The pattern address of the tile fetched, plane `plane`.
    fn pattern_addr(&self, plane: u16) -> u16 {
        let table = if self.ctrl & 0x10 != 0 { 0x1000 } else { 0 };
        table | (self.bg.tile as u16) << 4 | plane << 3 | (self.v >> 12) & 7
    }

    /// The dot's background fetch, if it makes one (the access on the second dot of each pair).
    fn fetch(&mut self, cart: &Cartridge) {
        match self.dot % 8 {
            2 => self.bg.tile = self.mem_read(cart, 0x2000 | (self.v & 0x0FFF)),
            4 => {
                let v = self.v;
                let at = self.mem_read(cart, 0x23C0 | (v & 0x0C00) | ((v >> 4) & 0x38) | ((v >> 2) & 0x07));
                let shift = ((v >> 4) & 4) | (v & 2);
                self.bg.attr = (at >> shift) & 3;
            }
            6 => self.bg.low = self.mem_read(cart, self.pattern_addr(0)),
            0 => {
                self.bg.high = self.mem_read(cart, self.pattern_addr(1));
                self.bg.reload();
                self.inc_coarse_x();
            }
            _ => {}
        }
    }

    /// The pixel of dot `self.dot` (1-256) on a visible line.
    fn output(&mut self) {
        let x = self.dot - 1;
        let index = if self.rendering() {
            let show_bg = self.mask & 0x08 != 0 && (x >= 8 || self.mask & 0x02 != 0);
            let show_sprites = self.mask & 0x10 != 0 && (x >= 8 || self.mask & 0x04 != 0);
            let (colour, palette) = if show_bg { self.bg.pixel(self.x) } else { (0, 0) };
            let sprite = if show_sprites { self.sprite_pixel(x) } else { None };
            let entry = match sprite {
                Some((c, p, behind, zero)) => {
                    if zero && colour != 0 && x != 255 && self.status & 0x40 == 0 && self.sprites.hit_pending == 0 {
                        self.sprites.hit_pending = crate::nes::timing::SPRITE0_HIT_LAG;
                    }
                    if colour == 0 || !behind {
                        0x10 | (p << 2 | c) as usize
                    } else {
                        (palette << 2 | colour) as usize
                    }
                }
                None if colour == 0 => 0,
                None => (palette << 2 | colour) as usize,
            };
            self.palette.read8(entry)
        } else if self.v & 0x3F00 == 0x3F00 {
            self.palette.read8(Ppu::palette_index(self.v))
        } else {
            self.palette.read8(0)
        };
        let index = if self.mask & 0x01 != 0 { index & 0x30 } else { index };
        let at = (self.line as usize * WIDTH + x as usize) * 2;
        self.frame.write16(at, pixel(index, self.mask));
    }

    /// The dot's drawing, fetches and v updates; `step` then moves on.
    pub(super) fn render_dot(&mut self, cart: &mut Cartridge) {
        let dot = self.dot;
        if self.sprites.hit_pending > 0 {
            self.sprites.hit_pending -= 1;
            if self.sprites.hit_pending == 0 {
                self.status |= 0x40;
            }
        }
        if self.line < super::HEIGHT as u16 && (1..=256).contains(&dot) {
            self.output();
        }
        if !self.rendering() || !self.fetch_line() {
            return;
        }
        self.sprite_dot(cart);
        if (1..=256).contains(&dot) || (321..=336).contains(&dot) {
            self.bg.shift();
            self.fetch(cart);
        }
        match dot {
            256 => self.inc_y(),
            257 => self.v = (self.v & !0x041F) | (self.t & 0x041F),
            280..=304 if self.line == crate::nes::timing::PRE_RENDER_LINE => {
                self.v = (self.v & !0x7BE0) | (self.t & 0x7BE0)
            }
            338 | 340 => self.bg.tile = self.mem_read(cart, 0x2000 | (self.v & 0x0FFF)),
            _ => {}
        }
    }
}
