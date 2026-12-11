//! Drawing: every pixel of every line into the frame buffer as the beam enters it, from the VDP's
//! state at that pixel and what the slots (`slots.rs`) fetched.
//!
//! **The frame buffer** (`Vdp::frame`, the space `frame`): `FB_LINES` rows of `FB_WIDTH` pixels,
//! 2 bytes each, little-endian, whatever the model and video (a frame of 262 lines leaves the last
//! 51 rows as they were). Row `y` is line `y` (0 the first active line, as `Vdp::line` counts);
//! column `x` is the line's `x`th pixel from its start, the left border's first pixel: 0-12 the
//! left border, 13-268 the active display, 269-283 the right border, 284-341 the blanking and sync.
//! A pixel's word:
//!
//! - bits 11-0: its colour as 12-bit RGB, `BBBBGGGGRRRR` (the Game Gear's CRAM format; a Master
//!   System's 2-bit components are scaled by 5: 0, 5, 10, 15), so the debugger draws it without CRAM;
//! - bits 13-12: what the beam was in: `KIND_BLANK` (0: blanking and sync, drawn black, the colour
//!   0), `KIND_BORDER` (1: the border, in the backdrop colour), `KIND_ACTIVE` (2: the active display);
//! - bits 15-14: where an active pixel's colour came from: `FROM_BACKDROP` (0: the backdrop, as
//!   with the display off, the left column blanked, or left of the fine-scrolled first column),
//!   `FROM_BACKGROUND` (1), `FROM_SPRITE` (2).
//!
//! **Mode 4's background** (msvdp.txt section 9): register 8 is latched for the line as its first
//! name fetch starts (`H_SCROLL_LATCH`), 0 on lines 0-15 with register 0 bit 6; register 9 as line
//! 0's first name fetch starts (msvdp.txt: changes in the active display wait for its end). The
//! column counter `k` (0-31) is drawn from pixel `fine + 8k`; its name table column is `k` less
//! the scroll's top five bits (mod 32); pixels left of `fine` show the backdrop (msvdp.txt: the SMS
//! VDP doesn't show the column scrolled in there). The row is the line plus the vertical scroll
//! (0 for columns 24-31 with register 0 bit 7), mod 224 in 192 lines, mod 256 in 224 and 240. The
//! name table is at register 2 bits 3-1 (x $800) for 192 lines, the 315-5124 ANDing the row's bit
//! 4 with register 2 bit 0; at register 2 bits 3-2 (x $1000) + $700 for 224 and 240 (msvdp.txt
//! section 7). A name word `---pcvhnnnnnnnnn`: priority, palette, flips, the pattern. Register 0
//! bit 5 blanks pixels 0-7 with the backdrop. The backdrop is register 7's colour of the sprite
//! palette (CRAM 16-31). Each column's name and pattern row come from their slots, so VRAM written
//! during the line shows where the fetches meet it; CRAM is read as each pixel is drawn.
//!
//! The legacy modes (Task 14) draw the backdrop until they have their own; the Game Gear's window
//! (Task 15) is not cut out yet.

use super::super::options::Model;
use super::counters::{line_kind, segment, LineKind};
use super::slots::FIRST_NAME_PIXEL;
use super::Vdp;
use crate::{Reader, Writer};

/// The frame buffer's pixels a row: a whole line.
pub const FB_WIDTH: usize = 342;
/// The frame buffer's rows: a PAL frame's lines.
pub const FB_LINES: usize = 313;
/// The frame buffer's size in bytes.
pub const FB_SIZE: usize = FB_WIDTH * FB_LINES * 2;
/// The frame buffer column of the line's first pixel (`LINE_START_PIXEL`): the active display's
/// first pixel is column `FB_ACTIVE_X`.
pub const FB_ACTIVE_X: usize = 13;

pub const KIND_BLANK: u16 = 0;
pub const KIND_BORDER: u16 = 1 << 12;
pub const KIND_ACTIVE: u16 = 2 << 12;
pub const FROM_BACKDROP: u16 = 0;
pub const FROM_BACKGROUND: u16 = 1 << 14;
pub const FROM_SPRITE: u16 = 2 << 14;

/// Where register 8 is latched for a line: as its first name fetch starts.
pub const H_SCROLL_LATCH: u16 = FIRST_NAME_PIXEL;

/// `Picture::bg`'s bits: the colour (0-15), the palette, the priority.
const BG_PALETTE: u8 = 0x10;
const BG_PRIORITY: u8 = 0x20;

/// What the drawing keeps between pixels: the scroll latches, the line's background pixels as
/// their fetches decoded them, the fetch latches.
#[derive(Clone)]
pub struct Picture {
    /// Register 8 as latched for the line (0 on a locked line), register 9 for the frame.
    pub hscroll: u8,
    pub vscroll: u8,
    /// The line's 256 background pixels (`BG_*` bits), written as each column's pattern row comes.
    pub bg: [u8; 256],
    /// The name word of the column being fetched, the row in its pattern, the pattern row's bytes.
    pub name: u16,
    pub row: u8,
    pub pat: [u8; 4],
}

impl Default for Picture {
    fn default() -> Picture {
        Picture { hscroll: 0, vscroll: 0, bg: [0; 256], name: 0, row: 0, pat: [0; 4] }
    }
}

impl Picture {
    pub fn save(&self, w: &mut Writer) {
        w.u8(self.hscroll);
        w.u8(self.vscroll);
        w.bytes(&self.bg);
        w.u16(self.name);
        w.u8(self.row);
        w.bytes(&self.pat);
    }

    pub fn restore(&mut self, r: &mut Reader) {
        self.hscroll = r.u8();
        self.vscroll = r.u8();
        self.bg.copy_from_slice(r.bytes());
        self.name = r.u16();
        self.row = r.u8();
        self.pat.copy_from_slice(r.bytes());
    }
}

/// A Master System CRAM byte `00BBGGRR` as 12-bit RGB.
pub fn rgb12(c: u8) -> u16 {
    let k = |v: u8| (v & 3) as u16 * 5;
    k(c) | k(c >> 2) << 4 | k(c >> 4) << 8
}

impl Vdp {
    /// CRAM's colour `i` (0-31) as 12-bit RGB.
    pub fn colour(&self, i: u8) -> u16 {
        if self.gg() {
            self.cram.read16(i as usize * 2) & 0x0FFF
        } else {
            rgb12(self.cram.read8(i as usize))
        }
    }

    /// The backdrop's CRAM entry: register 7's colour of the sprite palette.
    fn backdrop(&self) -> u8 {
        16 | (self.regs[7] & 0x0F)
    }

    /// The scroll latches, as the background's first name fetch of a line starts.
    pub(super) fn latch_scroll(&mut self) {
        let line = self.fetch_line();
        self.pic.hscroll = if line < 16 && self.regs[0] & 0x40 != 0 { 0 } else { self.regs[8] };
        if line == 0 {
            self.pic.vscroll = self.regs[9];
        }
    }

    /// The name table address of `row` (0-27, or 0-31 in 224 and 240 lines), `column`.
    pub fn name_addr(&self, row: u16, column: u16) -> usize {
        let r2 = self.regs[2] as u16;
        let a = if self.height() == 192 {
            let mut a = (r2 & 0x0E) << 10 | row << 6 | column << 1;
            if self.opts.model == Model::Sms1 && r2 & 1 == 0 {
                a &= !0x0400;
            }
            a
        } else {
            ((r2 & 0x0C) << 10 | 0x0700) + (row << 6) + (column << 1)
        };
        a as usize & 0x3FFF
    }

    /// A name table slot: column `k`'s name word, for the fetch line.
    pub(super) fn fetch_name(&mut self, k: u8) {
        if !self.mode4() {
            return;
        }
        let line = self.fetch_line();
        let vs = if k >= 24 && self.regs[0] & 0x80 != 0 { 0 } else { self.pic.vscroll as u16 };
        let y = if self.height() == 192 { (line + vs) % 224 } else { (line + vs) & 0xFF };
        let column = (k as u16).wrapping_sub(self.pic.hscroll as u16 >> 3) & 31;
        let a = self.name_addr(y >> 3, column);
        self.pic.name = self.vram.read8(a) as u16 | (self.vram.read8(a | 1) as u16) << 8;
        self.pic.row = (y & 7) as u8;
    }

    /// A pattern slot: half `h` of column `k`'s pattern row; the second decodes the column into
    /// the line's background pixels.
    pub(super) fn fetch_pattern(&mut self, k: u8, h: u8) {
        if !self.mode4() {
            return;
        }
        let name = self.pic.name;
        let row = if name & 0x0400 != 0 { 7 - self.pic.row } else { self.pic.row };
        let a = (name as usize & 0x1FF) * 32 + row as usize * 4 + h as usize * 2;
        self.pic.pat[h as usize * 2] = self.vram.read8(a);
        self.pic.pat[h as usize * 2 + 1] = self.vram.read8(a + 1);
        if h == 0 {
            return;
        }
        let attr = if name & 0x0800 != 0 { BG_PALETTE } else { 0 } | if name & 0x1000 != 0 { BG_PRIORITY } else { 0 };
        let x0 = (self.pic.hscroll & 7) as usize + k as usize * 8;
        let p = self.pic.pat;
        for x in 0..8 {
            if x0 + x > 255 {
                break;
            }
            let bit = if name & 0x0200 != 0 { x } else { 7 - x };
            let c = (p[0] >> bit & 1) | (p[1] >> bit & 1) << 1 | (p[2] >> bit & 1) << 2 | (p[3] >> bit & 1) << 3;
            self.pic.bg[x0 + x] = c | attr;
        }
    }

    /// Draws the pixel the beam just entered.
    pub(super) fn draw(&mut self) {
        let x = (self.pixel as usize + FB_ACTIVE_X) % FB_WIDTH;
        let word = match (line_kind(self.line, self.height(), self.opts.video), segment(self.pixel)) {
            (_, 3) | (LineKind::BottomBlank | LineKind::Sync | LineKind::TopBlank, _) => KIND_BLANK,
            (LineKind::Active, 1) => KIND_ACTIVE | self.active_pixel(),
            _ => KIND_BORDER | self.colour(self.backdrop()),
        };
        self.frame.write16((self.line as usize * FB_WIDTH + x) * 2, word);
    }

    /// An active display pixel: its colour and where it came from.
    fn active_pixel(&mut self) -> u16 {
        let p = self.pixel as usize;
        let backdrop = FROM_BACKDROP | self.colour(self.backdrop());
        if self.regs[1] & 0x40 == 0 || !self.mode4() {
            // the display off, or a legacy mode (Task 14)
            return backdrop;
        }
        if p < 8 && self.regs[0] & 0x20 != 0 {
            return backdrop;
        }
        if p < (self.pic.hscroll & 7) as usize {
            return backdrop;
        }
        let b = self.pic.bg[p];
        FROM_BACKGROUND | self.colour(b & 0x0F | if b & BG_PALETTE != 0 { 16 } else { 0 })
    }

    /// The frame buffer's pixel at row `y`, column `x`.
    pub fn fb(&self, x: usize, y: usize) -> u16 {
        self.frame.read16((y * FB_WIDTH + x) * 2)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::options::{Options, Video};
    use super::super::super::timing::lines;
    use super::*;
    use crate::Trace;

    fn vdp(model: Model) -> Vdp {
        let mut v = Vdp::new(Options { model, ..Options::default() });
        v.regs = [0x04, 0x40, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB, 0x00, 0, 0, 0xFF];
        v
    }

    /// Runs `v` two whole frames from a frame's start: the first takes the scroll registers
    /// (latched before line 0's pixels), the second draws with them.
    fn frame(v: &mut Vdp) {
        let mut t = Trace::default();
        for c in 0..2 * lines(v.opts.video) as u64 * 228 {
            v.tick(&mut t, c);
        }
    }

    /// The active display's pixel (x, y): its colour and source bits.
    fn px(v: &Vdp, x: usize, y: usize) -> u16 {
        let w = v.fb(x + FB_ACTIVE_X, y);
        assert_eq!(w & 0x3000, KIND_ACTIVE, "({x}, {y})");
        w & !0x3000
    }

    /// CRAM: colour i = i (as 00BBGGRR: 16 distinct values from the 64), so each entry is told
    /// apart by its 12-bit RGB.
    fn palette(v: &mut Vdp) {
        for i in 0..32 {
            v.cram.write8(i, (i as u8 * 2 + 1) & 0x3F);
        }
    }

    fn bgc(v: &Vdp, i: u8) -> u16 {
        FROM_BACKGROUND | v.colour(i)
    }

    /// Pattern `n` row by row: each row's pixels as 4-bit colours, left first.
    fn pattern(v: &mut Vdp, n: usize, rows: [[u8; 8]; 8]) {
        for (r, row) in rows.iter().enumerate() {
            for plane in 0..4 {
                let b = row.iter().fold(0u8, |acc, &c| acc << 1 | (c >> plane & 1));
                v.vram.write8(n * 32 + r * 4 + plane, b);
            }
        }
    }

    /// A pattern whose pixel (x, y) is colour (x + y) % 15 + 1 (never 0).
    fn ramp() -> [[u8; 8]; 8] {
        let mut p = [[0; 8]; 8];
        for (y, row) in p.iter_mut().enumerate() {
            for (x, c) in row.iter_mut().enumerate() {
                *c = ((x + y) % 15 + 1) as u8;
            }
        }
        p
    }

    fn name(v: &mut Vdp, row: usize, col: usize, word: u16) {
        let a = v.name_addr(row as u16, col as u16);
        v.vram.write8(a, word as u8);
        v.vram.write8(a + 1, (word >> 8) as u8);
    }

    #[test]
    fn the_frame_buffers_rows_borders_and_blanking() {
        let mut v = vdp(Model::Sms2);
        palette(&mut v);
        v.regs[7] = 0x03;
        frame(&mut v);
        let border = KIND_BORDER | v.colour(19);
        // an active line: 13 left border, 256 active, 15 right border, 58 blank
        let row: Vec<u16> = (0..FB_WIDTH).map(|x| v.fb(x, 10) & 0x3000).collect();
        let runs = |r: &[u16]| {
            let mut out: Vec<(u16, usize)> = vec![];
            for &k in r {
                match out.last_mut() {
                    Some((kk, n)) if *kk == k => *n += 1,
                    _ => out.push((k, 1)),
                }
            }
            out
        };
        assert_eq!(runs(&row), [(KIND_BORDER, 13), (KIND_ACTIVE, 256), (KIND_BORDER, 15), (KIND_BLANK, 58)]);
        assert_eq!(v.fb(0, 10), border);
        assert_eq!(v.fb(300, 10), 0, "blanking is black");
        // the bottom border's lines, then the blanking's
        assert_eq!(v.fb(100, 200), border);
        assert_eq!(v.fb(300, 200), 0);
        assert!((0..FB_WIDTH).all(|x| v.fb(x, 220) == 0), "the bottom blanking");
        assert_eq!(v.fb(100, 261), border, "the top border");
        // the display off: the backdrop over the active display too
        v.regs[1] = 0;
        frame(&mut v);
        assert_eq!(px(&v, 100, 50), FROM_BACKDROP | v.colour(19));
        assert_eq!(FB_SIZE, 342 * 313 * 2);
        assert_eq!(v.frame.len(), FB_SIZE);
        let pal = Vdp::new(Options { video: Video::Pal, ..Options::default() });
        assert_eq!(pal.frame.len(), FB_SIZE, "the same size whatever the video");
    }

    #[test]
    fn rgb12_scales_two_bits_to_four() {
        assert_eq!(rgb12(0x00), 0x000);
        assert_eq!(rgb12(0x3F), 0xFFF);
        assert_eq!(rgb12(0x01), 0x005);
        assert_eq!(rgb12(0x0C), 0x0F0);
        assert_eq!(rgb12(0x20), 0xA00);
    }

    #[test]
    fn tiles_flips_palette_and_the_name_table() {
        let mut v = vdp(Model::Sms2);
        palette(&mut v);
        pattern(&mut v, 1, ramp());
        name(&mut v, 0, 0, 0x0001);
        name(&mut v, 0, 1, 0x0201); // h flip
        name(&mut v, 0, 2, 0x0401); // v flip
        name(&mut v, 0, 3, 0x0801); // palette 1
        name(&mut v, 1, 0, 0x0001); // the second row
        frame(&mut v);
        let c = |x: usize, y: usize| ((x + y) % 15 + 1) as u8;
        for y in 0..8 {
            for x in 0..8 {
                assert_eq!(px(&v, x, y), bgc(&v, c(x, y)), "({x}, {y})");
                assert_eq!(px(&v, 8 + x, y), bgc(&v, c(7 - x, y)), "h flip ({x}, {y})");
                assert_eq!(px(&v, 16 + x, y), bgc(&v, c(x, 7 - y)), "v flip ({x}, {y})");
                assert_eq!(px(&v, 24 + x, y), bgc(&v, 16 + c(x, y)), "palette 1 ({x}, {y})");
                assert_eq!(px(&v, x, 8 + y), bgc(&v, c(x, y)), "row 1 ({x}, {y})");
            }
        }
        // pattern 0 is all 0s: colour 0 of the background palette, not the backdrop
        assert_eq!(px(&v, 40, 0), bgc(&v, 0));
    }

    #[test]
    fn horizontal_scroll_and_the_blank_left_of_the_first_column() {
        let mut v = vdp(Model::Sms2);
        palette(&mut v);
        v.regs[7] = 0x05;
        pattern(&mut v, 1, ramp());
        name(&mut v, 0, 30, 0x0001);
        // 19 = 2 columns and 3 pixels: name column 30 is the column counter's 0, from pixel 3
        v.regs[8] = 19;
        frame(&mut v);
        for x in 0..3 {
            assert_eq!(px(&v, x, 0), FROM_BACKDROP | v.colour(21), "left of the first column");
        }
        for x in 0..8 {
            assert_eq!(px(&v, 3 + x, 0), bgc(&v, ((x % 15) + 1) as u8), "pixel {x}");
        }
        assert_eq!(px(&v, 11, 0), bgc(&v, 0));
        // the column counter's last column, 31, is cut at the right edge
        name(&mut v, 0, 29, 0x0001);
        frame(&mut v);
        for x in 0..5 {
            assert_eq!(px(&v, 251 + x, 0), bgc(&v, x as u8 + 1));
        }
    }

    #[test]
    fn the_top_two_rows_lock_and_the_left_column_blank() {
        let mut v = vdp(Model::Sms2);
        palette(&mut v);
        pattern(&mut v, 1, ramp());
        for row in 0..3 {
            name(&mut v, row, 0, 0x0001);
        }
        v.regs[0] = 0x44; // lines 0-15 don't scroll
        v.regs[8] = 8; // one column right
        frame(&mut v);
        assert_eq!(px(&v, 0, 15), bgc(&v, ((7 % 15) + 1) as u8), "line 15: not scrolled");
        assert_eq!(px(&v, 8, 16), bgc(&v, 1), "line 16: scrolled a column");
        v.regs[0] = 0x24; // the left column blank
        v.regs[8] = 0;
        v.regs[7] = 0x02;
        frame(&mut v);
        for x in 0..8 {
            assert_eq!(px(&v, x, 0), FROM_BACKDROP | v.colour(18));
        }
        assert_eq!(px(&v, 8, 0), bgc(&v, 0));
    }

    #[test]
    fn vertical_scroll_wraps_at_224_and_the_right_columns_lock() {
        let mut v = vdp(Model::Sms2);
        palette(&mut v);
        pattern(&mut v, 1, ramp());
        name(&mut v, 0, 0, 0x0001);
        name(&mut v, 0, 31, 0x0001);
        // scrolled up 4 lines: line 0 shows row 0's line 4
        v.regs[9] = 4;
        frame(&mut v);
        assert_eq!(px(&v, 0, 0), bgc(&v, 5));
        // 224 - 4 down: row 0 shows on line 4 (the 28-row table wraps at 224)
        v.regs[9] = 220;
        frame(&mut v);
        assert_eq!(px(&v, 0, 4), bgc(&v, 1));
        assert_eq!(px(&v, 248, 4), bgc(&v, 1));
        // columns 24-31 don't scroll: column 31 shows row 0 on line 0
        v.regs[0] = 0x84;
        frame(&mut v);
        assert_eq!(px(&v, 248, 0), bgc(&v, 1));
        assert_eq!(px(&v, 0, 4), bgc(&v, 1), "column 0 still scrolled");
    }

    #[test]
    fn the_vertical_scroll_waits_for_the_next_frame() {
        let mut v = vdp(Model::Sms2);
        palette(&mut v);
        pattern(&mut v, 1, ramp());
        name(&mut v, 0, 0, 0x0001);
        name(&mut v, 1, 0, 0x0001);
        frame(&mut v);
        // written mid-frame: this frame's lines below don't move
        let mut t = Trace::default();
        for c in 0..100 * 228 {
            v.tick(&mut t, c);
        }
        v.regs[9] = 8;
        for c in 0..(lines(v.opts.video) as u64 - 100) * 228 {
            v.tick(&mut t, c);
        }
        assert_eq!(px(&v, 0, 8), bgc(&v, 1), "row 1 still on line 8");
        frame(&mut v);
        assert_eq!(px(&v, 0, 0), bgc(&v, 1), "row 1 on line 0 the frame after");
        assert_eq!(px(&v, 0, 8), bgc(&v, 0));
    }

    #[test]
    fn the_name_table_in_224_lines_and_the_315_5124s_mask() {
        let mut v = vdp(Model::Sms2);
        v.regs[0] = 0x06;
        v.regs[1] = 0x50;
        assert_eq!(v.height(), 224);
        assert_eq!(v.name_addr(0, 0), 0x3700, "register 2 = $FF: $3700");
        assert_eq!(v.name_addr(31, 31), 0x3700 + 31 * 64 + 62);
        v.regs[2] = 0x03;
        assert_eq!(v.name_addr(0, 0), 0x0700);
        palette(&mut v);
        pattern(&mut v, 1, ramp());
        name(&mut v, 29, 0, 0x0001);
        frame(&mut v);
        name(&mut v, 27, 0, 0x0001);
        frame(&mut v);
        assert_eq!(px(&v, 0, 216), bgc(&v, 1), "row 27 on line 216");
        // the 32-row table wraps at 256: scrolled 224, line 0 shows row 28
        name(&mut v, 28, 0, 0x0001);
        v.regs[9] = 224;
        frame(&mut v);
        assert_eq!(px(&v, 0, 0), bgc(&v, 1));
        // the 315-5124: register 2 bit 0 clear forces the row's bit 4 to 0
        let mut s = vdp(Model::Sms1);
        s.regs[2] = 0x0E;
        assert_eq!(s.name_addr(16, 0), 0x3800, "row 16 mirrors row 0");
        s.regs[2] = 0x0F;
        assert_eq!(s.name_addr(16, 0), 0x3C00);
        let mut s2 = vdp(Model::Sms2);
        s2.regs[2] = 0x0E;
        assert_eq!(s2.name_addr(16, 0), 0x3C00, "the 315-5246 ignores bit 0");
    }

    #[test]
    fn a_mid_line_cram_write_shows_from_where_it_lands() {
        let mut v = vdp(Model::Sms2);
        palette(&mut v);
        let mut t = Trace::default();
        let mut c = 0;
        while !(v.line == 50 && (100..256).contains(&v.pixel)) {
            v.tick(&mut t, c);
            c += 1;
        }
        v.cram.write8(0, 0x3F);
        let at = v.pixel as usize;
        while v.line == 50 {
            v.tick(&mut t, c);
            c += 1;
        }
        assert_eq!(px(&v, at - 1, 50), bgc(&v, 0) & !0xFFF | rgb12(1));
        assert_eq!(px(&v, at + 1, 50), FROM_BACKGROUND | 0xFFF);
    }

    #[test]
    fn vram_written_during_the_line_shows_where_the_fetches_meet_it() {
        let mut v = vdp(Model::Sms2);
        palette(&mut v);
        pattern(&mut v, 1, ramp());
        let mut t = Trace::default();
        let mut c = 0;
        // into line 60's active display, near pixel 128 (column 16's fetch is done by then)
        while !(v.line == 60 && (128..256).contains(&v.pixel)) {
            v.tick(&mut t, c);
            c += 1;
        }
        for col in [10, 30] {
            name(&mut v, 7, col, 0x0001);
        }
        while v.line == 60 {
            v.tick(&mut t, c);
            c += 1;
        }
        assert_eq!(px(&v, 80, 60), bgc(&v, 0), "column 10 was fetched before the write");
        assert_eq!(px(&v, 240, 60), bgc(&v, 5), "column 30 after it: row 4 of the pattern");
    }

    #[test]
    fn the_picture_replays_mid_line() {
        let mut a = vdp(Model::Sms2);
        palette(&mut a);
        pattern(&mut a, 1, ramp());
        for col in 0..32 {
            name(&mut a, 3, col, 0x0001 | (col as u16 & 1) << 9);
        }
        a.regs[8] = 13;
        let mut t = Trace::default();
        let mut c = 0;
        while !(a.line == 27 && (140..256).contains(&a.pixel)) {
            a.tick(&mut t, c);
            c += 1;
        }
        let mut w = Writer::new();
        crate::Component::save(&a, &mut w);
        let mut b = vdp(Model::Sms2);
        crate::Component::restore(&mut b, &mut Reader::new(&w.buf));
        b.vram.write_slice(0, a.vram.bytes());
        b.cram.write_slice(0, a.cram.bytes());
        b.frame.write_slice(0, a.frame.bytes());
        for _ in 0..3 * 228 {
            a.tick(&mut t, c);
            b.tick(&mut t, c);
            c += 1;
        }
        assert_eq!(a.frame.bytes(), b.frame.bytes());
    }
}
