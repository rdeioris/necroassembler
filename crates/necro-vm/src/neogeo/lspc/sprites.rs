//! Sprites: a strip of up to 32 tiles, 16 pixels wide. For each line the chip goes through sprites 1-381 in
//! order and lists the first 96 that cross it, then draws the list, later sprites over earlier ones.
//!
//! - SCB3 ($8200): Y in bits 15-7 (the top is picture line 496 - Y), the chain bit 6, the height in tiles 5-0.
//! - SCB4 ($8400): X in bits 15-7. SCB2 ($8000): the horizontal shrinking in bits 11-8, the vertical in 7-0.
//! - SCB1 ($0000, 64 words a sprite): each tile's number, then its palette (15-8), the number's bits 19-16
//!   (7-4), the 8-tile and the 4-tile animation (3, 2), and the vertical and the horizontal flip (1, 0).
//!
//! A chained sprite takes the Y, the height and the vertical shrinking of the one before it, and starts where
//! that one ended. Entry 0 fills the list up: sprite 0 is drawn there if its attributes put it on the line.

use super::render::sprite_row;
use super::{Gfx, Lspc, ANIMATION_OFF};
use crate::neogeo::timing::{FIRST_BLANK, FIRST_RASTER, FIRST_VISIBLE, LINES, WIDTH};
use crate::{Component, Reader, Writer};

pub const SCB2: u16 = 0x8000;
pub const SCB3: u16 = 0x8200;
pub const SCB4: u16 = 0x8400;
/// The lists of the even and the odd lines' sprites.
pub const LISTS: u16 = 0x8600;
pub const LIST_SIZE: u16 = 96;
/// The last sprite the chip looks at.
pub const LAST: u16 = 381;

const CHAIN: u16 = 0x40;
/// A line buffer's pixel: something is there; the sprite in bits 20-12; the palette and the colour.
const OPAQUE: u32 = 1 << 31;

/// Which of a tile line's 16 pixels each horizontal shrinking keeps, the leftmost in bit 15 (the wiki's
/// Sprite shrinking page).
const KEPT: [u16; 16] = [
    0b0000_0000_1000_0000,
    0b0000_1000_1000_0000,
    0b0000_1000_1000_1000,
    0b0010_1000_1000_1000,
    0b0010_1000_1000_1010,
    0b0010_1010_1000_1010,
    0b0010_1010_1010_1010,
    0b1010_1010_1010_1010,
    0b1010_1010_1110_1010,
    0b1011_1010_1110_1010,
    0b1011_1010_1110_1011,
    0b1011_1011_1110_1011,
    0b1011_1011_1110_1111,
    0b1111_1011_1110_1111,
    0b1111_1011_1111_1111,
    0b1111_1111_1111_1111,
];

pub struct Sprites {
    /// The next sprite to look at (`LAST` + 1 when done), and the entries written.
    pub next: u16,
    pub count: u16,
    /// The sprite before the next one crosses the line: a chained one follows it.
    crosses: bool,
    /// A sprite found, to be written to the list in the next slot; 0 none.
    pending: u16,
    /// Of the line being gone through: the sprites that cross it, those past the list's end, and the first
    /// of them. Then `found` and `first_dropped`, the same of the line being drawn.
    matched: u16,
    dropped: u16,
    drop_first: u16,
    pub found: (u16, u16),
    pub first_dropped: u16,
    /// The driving sprite's SCB3 and vertical shrinking, and where a chained one starts.
    y: u16,
    shrink: u8,
    x: u16,
    /// The two line buffers, by the line's parity.
    pub lines: Box<[[u32; WIDTH as usize]; 2]>,
}

impl Default for Sprites {
    fn default() -> Sprites {
        Sprites {
            next: 1,
            count: 0,
            crosses: false,
            pending: 0,
            matched: 0,
            dropped: 0,
            drop_first: 0,
            found: (0, 0),
            first_dropped: 0,
            y: 0,
            shrink: 0,
            x: 0,
            lines: Box::new([[0; WIDTH as usize]; 2]),
        }
    }
}

impl Sprites {
    pub(super) fn start_line(&mut self, _line: u16) {
        self.found = (self.matched, self.dropped);
        self.first_dropped = self.drop_first;
        (self.next, self.count, self.crosses, self.pending) = (1, 0, false, 0);
        (self.matched, self.dropped, self.drop_first) = (0, 0, 0);
        (self.y, self.shrink, self.x) = (0, 0, 0);
    }
}

/// The sprite's line at `raster`, from its top, whether or not its height reaches it.
fn sprite_line(scb3: u16, raster: u16) -> u16 {
    (scb3 >> 7).wrapping_add(raster).wrapping_add(0x100) & 0x1FF
}

/// SCB3's height, in lines. Past 32 tiles a sprite covers all 512 lines.
fn height(scb3: u16) -> u16 {
    (scb3 & 0x3F).min(32) * 16
}

/// The tile (0-31) and the row in it that line `line` of a sprite shows. The shrink table's 256 lines for
/// `shrink` give the upper 16 tiles; the lower 16 read it backwards, with both numbers complemented. A height
/// of 33 repeats the lines kept, the upper tiles' then the lower's, down from the top and up from the bottom
/// (ESTIMATE where the two meet, at line 256: no document says; MAME 0.276's picture agrees).
pub fn tile_row(lo: &[u8], shrink: u8, tiles: u16, line: u16) -> (u16, u16) {
    let kept = shrink as u16 + 1;
    let (mut index, mut lower) = if line < 256 { (line, false) } else { (511 - line, true) };
    if tiles > 32 {
        index %= kept * 2;
        if index >= kept {
            (index, lower) = (kept * 2 - 1 - index, !lower);
        }
    }
    let b = lo[(shrink as usize) << 8 | index as usize] as u16;
    let flip = if lower { (0x1F, 0xF) } else { (0, 0) };
    (b >> 4 ^ flip.0, b & 0xF ^ flip.1)
}

impl Lspc {
    fn list(line: u16, entry: u16) -> u16 {
        LISTS | (FIRST_RASTER + line) << 7 & 0x80 | entry
    }

    /// A round's five slots that build the list for two lines ahead.
    pub(super) fn parse(&mut self) {
        let line = (self.line + 2) % LINES as u16;
        let raster = FIRST_RASTER + line;
        for _ in 0..5 {
            if self.sprites.pending != 0 {
                let (entry, n) = (self.sprites.count, self.sprites.pending);
                self.set_word(Self::list(line, entry), n);
                self.sprites.count += 1;
                self.sprites.pending = 0;
            } else if self.sprites.next <= LAST {
                let n = self.sprites.next;
                let scb3 = self.word(SCB3 | n);
                let s = &mut self.sprites;
                s.next += 1;
                if scb3 & CHAIN == 0 {
                    s.crosses = sprite_line(scb3, raster) < height(scb3);
                }
                if s.crosses {
                    s.matched += 1;
                    if s.count < LIST_SIZE {
                        s.pending = n;
                    } else {
                        s.dropped += 1;
                        if s.dropped == 1 {
                            s.drop_first = n;
                        }
                    }
                }
                if s.next > LAST && s.dropped > 0 && (FIRST_VISIBLE..FIRST_BLANK).contains(&raster) {
                    self.events.overflow = Some((raster, s.dropped));
                }
            } else if self.sprites.count < LIST_SIZE {
                self.set_word(Self::list(line, self.sprites.count), 0);
                self.sprites.count += 1;
            } else {
                break;
            }
        }
    }

    /// Draws entry `entry` of the next line's list into its buffer: the sprite's number, 0 when nothing was
    /// there to draw.
    pub(super) fn draw_entry(&mut self, gfx: &Gfx, entry: u16) -> u16 {
        let line = (self.line + 1) % LINES as u16;
        let raster = FIRST_RASTER + line;
        if !(FIRST_VISIBLE..FIRST_BLANK).contains(&raster) {
            return 0;
        }
        let n = self.word(Self::list(line, entry)) & 0x1FF;
        let (scb2, scb3) = (self.word(SCB2 | n), self.word(SCB3 | n));
        if scb3 & CHAIN == 0 || entry == 0 {
            (self.sprites.y, self.sprites.shrink, self.sprites.x) = (scb3, scb2 as u8, self.word(SCB4 | n) >> 7);
        }
        let wide = (scb2 >> 8 & 0xF) as usize;
        let (y, shrink, x) = (self.sprites.y, self.sprites.shrink, self.sprites.x);
        self.sprites.x = (x + wide as u16 + 1) & 0x1FF;
        let at = sprite_line(y, raster);
        if at >= height(y) {
            return 0;
        }
        let (tile, mut row) = tile_row(gfx.lo, shrink, y & 0x3F, at);
        let map = n << 6 | tile << 1;
        let (number, attr) = (self.word(map), self.word(map | 1));
        let mut code = number as u32 | (attr as u32 & 0xF0) << 12;
        if self.mode & ANIMATION_OFF == 0 {
            let steps = if attr & 8 != 0 { 7 } else { (attr & 4) as u32 * 3 / 4 };
            code = code & !steps | self.animation as u32 & steps;
        }
        if attr & 2 != 0 {
            row ^= 15;
        }
        let pixels = sprite_row(gfx.c, code, row as usize);
        if pixels == 0 {
            return n;
        }
        let kept = KEPT[wide];
        let colour = OPAQUE | (n as u32) << 12 | (attr as u32 & 0xFF00) >> 4;
        let buffer = &mut self.sprites.lines[line as usize & 1];
        let mut x = x as usize;
        for k in 0..16 {
            if kept << k & 0x8000 == 0 {
                continue;
            }
            // the tile is flipped before pixels are dropped
            let from = if attr & 1 != 0 { 15 - k } else { k };
            let c = (pixels >> (from * 4) & 0xF) as u32;
            if c != 0 {
                if let Some(p) = buffer.get_mut(x) {
                    *p = colour | c;
                }
            }
            x = (x + 1) & 0x1FF;
        }
        n
    }
}

impl Component for Sprites {
    fn save(&self, w: &mut Writer) {
        for v in [
            self.next,
            self.count,
            self.pending,
            self.matched,
            self.dropped,
            self.drop_first,
            self.found.0,
            self.found.1,
            self.first_dropped,
            self.y,
            self.x,
        ] {
            w.u16(v);
        }
        w.bool(self.crosses);
        w.u8(self.shrink);
        for p in self.lines.iter().flatten() {
            w.u32(*p);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in [
            &mut self.next,
            &mut self.count,
            &mut self.pending,
            &mut self.matched,
            &mut self.dropped,
            &mut self.drop_first,
            &mut self.found.0,
            &mut self.found.1,
            &mut self.first_dropped,
            &mut self.y,
            &mut self.x,
        ] {
            *v = r.u16();
        }
        self.crosses = r.bool();
        self.shrink = r.u8();
        for p in self.lines.iter_mut().flatten() {
            *p = r.u32();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::neogeo::system::shrink_table;

    #[test]
    fn each_horizontal_shrinking_keeps_one_pixel_more() {
        for (n, k) in KEPT.iter().enumerate() {
            assert_eq!(k.count_ones() as usize, n + 1, "{n}");
        }
    }

    #[test]
    fn y_496_is_the_pictures_top() {
        assert_eq!(sprite_line(496 << 7, FIRST_VISIBLE), 0);
        assert_eq!(sprite_line(495 << 7, FIRST_VISIBLE), 511, "one line below: not there yet");
        assert_eq!(sprite_line(495 << 7, FIRST_VISIBLE + 1), 0);
        assert_eq!(sprite_line(0, FIRST_VISIBLE), 16, "Y wraps: 0 starts 16 lines above");
    }

    #[test]
    fn unshrunk_lines_are_the_tiles_own() {
        let lo = shrink_table();
        for line in 0..512 {
            assert_eq!(tile_row(&lo, 0xFF, 32, line), (line / 16, line % 16), "{line}");
            assert_eq!(tile_row(&lo, 0xFF, 33, line), (line / 16, line % 16), "{line}, looping");
        }
    }

    #[test]
    fn a_shrunk_sprite_repeats_its_last_line_or_loops() {
        let lo = shrink_table();
        // the wiki's example, $1B: 28 lines of the upper tiles, then the padding's tile 15, row 15
        assert_eq!(tile_row(&lo, 0x1B, 32, 0), (0, 0));
        assert_eq!(tile_row(&lo, 0x1B, 32, 26), (14, 8));
        assert_eq!(tile_row(&lo, 0x1B, 32, 27), (15, 8));
        assert_eq!(tile_row(&lo, 0x1B, 32, 28), (15, 15));
        assert_eq!(tile_row(&lo, 0x1B, 32, 511), (31, 15), "the lower tiles end at the bottom");
        // at 33 the lower half follows at once, and the whole repeats every 56 lines
        assert_eq!(tile_row(&lo, 0x1B, 33, 28), (16, 7));
        assert_eq!(tile_row(&lo, 0x1B, 33, 55), (31, 15));
        assert_eq!(tile_row(&lo, 0x1B, 33, 56), (0, 0));
        // and from the bottom up
        assert_eq!(tile_row(&lo, 0x1B, 33, 511), (31, 15));
        assert_eq!(tile_row(&lo, 0x1B, 33, 511 - 28), (15, 8));
    }
}
