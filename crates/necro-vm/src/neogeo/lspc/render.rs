//! The picture: the fix layer over the line buffer over the backdrop, through the palette, a pixel every two
//! ticks. The fix map has 40 columns of 32 tiles, top to bottom from $7000; its rows 2-29 are the picture's.
//! A map word is the palette (15-12) and the tile (11-0). Each column is read 8 pixels before it shows.
//!
//! A pixel of the frame buffer is a little-endian word with its colour, then one with its layer in bits 15-12
//! (0 blank, 1 the backdrop, 2 a sprite, 3 the fix layer), bit 11 set when the picture is darkened, and the
//! sprite's number (or the fix column) in bits 8-0.

use super::{Gfx, Lspc, PALETTE_BANK};
use crate::mem::be16;
use crate::neogeo::timing::{FIRST_BLANK, FIRST_PIXEL, FIRST_RASTER, FIRST_VISIBLE, PIXELS, WIDTH};
use crate::{Component, Reader, Writer};

pub const FIX_MAP: u16 = 0x7000;
/// The palette index of the backdrop, and of what the line buffers are cleared to.
pub const BACKDROP: u16 = 0xFFF;

/// The fix layer's 8 pixels being shown, and the next 8: a palette and a colour each, 0 transparent.
#[derive(Default)]
pub struct Fix {
    now: [u8; 8],
    next: [u8; 8],
}

impl Component for Fix {
    fn save(&self, w: &mut Writer) {
        self.now.iter().chain(&self.next).for_each(|b| w.u8(*b));
    }
    fn restore(&mut self, r: &mut Reader) {
        self.now.iter_mut().chain(&mut self.next).for_each(|b| *b = r.u8());
    }
}

/// Row `row` of an 8x8 fix tile: its colours, left to right.
pub fn fix_row(s: &[u8], tile: usize, row: usize) -> [u8; 8] {
    let mut out = [0; 8];
    for (pair, column) in [16, 24, 0, 8].into_iter().enumerate() {
        let b = s.get(tile * 32 + column + row).copied().unwrap_or(0);
        out[pair * 2] = b & 0xF;
        out[pair * 2 + 1] = b >> 4;
    }
    out
}

/// Row `row` of a 16x16 sprite tile: its colours, 4 bits each, the leftmost in the low bits. A number past
/// the ROM's end is taken modulo its size (its unused address lines are ignored).
pub fn sprite_row(c: &[u8], tile: u32, row: usize) -> u64 {
    let tiles = c.len() / 128;
    if tiles == 0 {
        return 0;
    }
    let tile = tile as usize & (tiles.next_power_of_two() - 1);
    let Some(tile) = c.get(tile * 128..tile * 128 + 128) else { return 0 };
    // the left half is the second 64 bytes; planes 0, 2, 1, 3 follow each other
    let half = |at: usize| {
        let b = &tile[at + row * 4..at + row * 4 + 4];
        spread(b[0]) | spread(b[2]) << 1 | spread(b[1]) << 2 | spread(b[3]) << 3
    };
    half(64) as u64 | (half(0) as u64) << 32
}

/// Bit n of `b` moved to bit 4n.
fn spread(b: u8) -> u32 {
    let mut x = b as u32;
    x = (x | x << 12) & 0x000F_000F;
    x = (x | x << 6) & 0x0303_0303;
    (x | x << 3) & 0x1111_1111
}

impl Lspc {
    /// The pixel `p` of the line, 0-383.
    pub(super) fn draw_pixel(&mut self, gfx: &Gfx, p: u32) {
        const FETCH: u32 = FIRST_PIXEL - 8;
        if !(FETCH..FIRST_PIXEL + WIDTH).contains(&p) {
            return;
        }
        let raster = self.raster();
        let visible = (FIRST_VISIBLE..FIRST_BLANK).contains(&raster);
        if visible && (p - FETCH).is_multiple_of(8) {
            self.fix.now = self.fix.next;
            let column = (p - FETCH) / 8;
            if column < WIDTH / 8 {
                let y = raster - 0x100;
                let word = self.word(FIX_MAP + column as u16 * 32 + (y >> 3));
                let palette = (word >> 12) as u8;
                self.fix.next = fix_row(gfx.s, word as usize & 0xFFF, y as usize & 7).map(|c| {
                    if c == 0 {
                        0
                    } else {
                        palette << 4 | c
                    }
                });
            }
        }
        if p < FIRST_PIXEL {
            return;
        }
        let x = p - FIRST_PIXEL;
        // showing a line clears its buffer
        let sprite = std::mem::take(&mut self.sprites.lines[self.line as usize & 1][x as usize]);
        if !visible {
            return;
        }
        let fix = self.fix.now[x as usize & 7];
        let (index, from) = if fix != 0 {
            (fix as u16, 3 << 12 | x / 8)
        } else if sprite != 0 {
            (sprite as u16 & 0xFFF, 2 << 12 | sprite >> 12 & 0x1FF)
        } else {
            (BACKDROP, 1 << 12)
        };
        let bank = if gfx.palette1 { PALETTE_BANK } else { 0 };
        let colour = be16(&self.palette, bank + index as usize * 2) as u32;
        let dark = (gfx.shadow as u32) << 11;
        self.frame_buffer.write32((self.line as u32 * PIXELS + p) as usize * 4, colour | (from | dark) << 16);
    }
}

/// A colour's red, green and blue, 0-255: 5 bits each and the dark bit they share, whose resistor pulls all
/// three down by half a step; `shadow` halves the picture.
pub fn rgb(colour: u16, shadow: bool) -> [u8; 3] {
    let part = |high: u16, low: u16| (colour >> high & 0xF) << 2 | (colour >> low & 1) << 1 | (!colour >> 15 & 1);
    [part(8, 14), part(4, 13), part(0, 12)].map(|v| {
        let v = v as u32 * 255 / 63;
        (if shadow { v / 2 } else { v }) as u8
    })
}

/// The picture in a frame buffer, 320x224: red, green and blue.
pub fn picture(frame: &[u8]) -> Vec<u8> {
    let first = (FIRST_VISIBLE - FIRST_RASTER) as usize;
    let mut out = Vec::with_capacity(320 * 224 * 3);
    for line in frame.chunks((PIXELS * 4) as usize).skip(first).take((FIRST_BLANK - FIRST_VISIBLE) as usize) {
        for p in line.chunks(4).skip(FIRST_PIXEL as usize).take(WIDTH as usize) {
            out.extend(rgb(u16::from_le_bytes([p[0], p[1]]), p[3] & 8 != 0));
        }
    }
    out
}

/// What a VRAM address holds.
pub fn vram_name(addr: u16) -> String {
    let n = addr & 0x1FF;
    match addr {
        0x0000..=0x6FFF => {
            format!(
                "sprite {} tile {} {}",
                addr >> 6,
                addr >> 1 & 31,
                if addr & 1 == 0 { "number" } else { "attributes" }
            )
        }
        0x7000..=0x74FF => format!("fix column {} row {}", (addr - FIX_MAP) >> 5, addr & 31),
        0x7500..=0x7FFF => "slow VRAM, unused".into(),
        0x8000..=0x81FF => format!("sprite {n} shrinking"),
        0x8200..=0x83FF => format!("sprite {n} Y, height"),
        0x8400..=0x85FF => format!("sprite {n} X"),
        0x8600..=0x867F => format!("even lines' list, entry {}", addr & 0x7F),
        0x8680..=0x86FF => format!("odd lines' list, entry {}", addr & 0x7F),
        0x8700..=0x87FF => "fast VRAM, unused".into(),
        _ => format!("mirror of ${:04X}", 0x8000 | addr & 0x7FF),
    }
}

/// The same with what the word written there means.
pub fn vram_value(addr: u16, v: u16) -> String {
    let what = vram_name(addr);
    let more = match addr {
        0x0000..=0x6FFF if addr & 1 != 0 => {
            let mut s = format!("palette {}", v >> 8);
            for (bit, t) in [
                (8, "8-tile animation"),
                (4, "4-tile animation"),
                (2, "flipped vertically"),
                (1, "flipped horizontally"),
            ] {
                if v & bit != 0 {
                    s += &format!(", {t}");
                }
            }
            s
        }
        0x7000..=0x74FF => format!("tile ${:03X} palette {}", v & 0xFFF, v >> 12),
        0x8000..=0x81FF => format!("{} pixels wide, {} of 256 lines", (v >> 8 & 15) + 1, (v & 0xFF) + 1),
        0x8200..=0x83FF if v & 0x40 != 0 => "chained to the one before".into(),
        0x8200..=0x83FF => format!("Y {}, line {}, {} tiles", v >> 7, 496 - (v >> 7) as i32, v & 0x3F),
        0x8400..=0x85FF => format!("X {}", v >> 7),
        _ => return what,
    };
    format!("{what}: {more}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use necroassembler::image::{fix_tiles, sprite_tiles, IndexedImage};

    /// A picture whose every pixel differs from its neighbours'.
    fn picture(size: usize) -> IndexedImage {
        let pixels = (0..size * size).map(|k| ((k * 7 + k / size * 3) % 16) as u8).collect();
        IndexedImage { width: size, height: size, pixels }
    }

    #[test]
    fn tiles_come_back_as_the_assembler_made_them() {
        let p = picture(16);
        let c = sprite_tiles(&p).unwrap();
        for y in 0..16 {
            let row = sprite_row(&c, 0, y);
            for x in 0..16 {
                assert_eq!((row >> (x * 4) & 15) as u8, p.pixels[y * 16 + x], "sprite {x},{y}");
            }
        }
        let p = picture(8);
        let s = fix_tiles(&p).unwrap();
        for y in 0..8 {
            assert_eq!(fix_row(&s, 0, y)[..], p.pixels[y * 8..y * 8 + 8], "fix row {y}");
        }
        assert_eq!(fix_row(&s, 1, 0), [0; 8], "past the ROM's end");
    }

    #[test]
    fn a_tile_past_the_rom_wraps() {
        let c: Vec<u8> = [vec![0; 128], vec![0xFF; 128]].concat();
        assert_eq!((sprite_row(&c, 2, 0), sprite_row(&c, 3, 0)), (0, u64::MAX));
        assert_eq!(sprite_row(&[], 5, 0), 0);
    }

    #[test]
    fn colours_have_five_bits_and_a_shared_one() {
        assert_eq!(rgb(0x7FFF, false), [255, 255, 255]);
        assert_eq!(rgb(0x8000, false), [0, 0, 0], "SNK's black has the dark bit");
        assert_eq!(rgb(0x4F00, false)[1..], rgb(0x0000, false)[1..]);
        assert!(rgb(0x4F00, false)[0] > rgb(0x0F00, false)[0], "bit 14 is red's lowest");
        assert_eq!(rgb(0x7FFF, true), [127, 127, 127]);
    }

    #[test]
    fn vram_addresses_have_names() {
        assert_eq!(vram_name(0x0043), "sprite 1 tile 1 attributes");
        assert_eq!(vram_name(0x7042), "fix column 2 row 2");
        assert_eq!(vram_value(0x8201, 496 << 7 | 2), "sprite 1 Y, height: Y 496, line 0, 2 tiles");
        assert_eq!(vram_name(0x8880), "mirror of $8080");
    }
}
