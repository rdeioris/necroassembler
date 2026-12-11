//! The TMS9918 modes: Graphic I (mode 0), Text (1), Graphic II (2) and Multicolor (3), with the
//! TMS9918's sprites, as the TMS9918A data manual (Texas Instruments, 1984, section 2: "Display
//! modes", "Sprites", the status register) gives them, and the Master System's VDPs differ from it
//! as Charles MacDonald's msvdp.txt (SMS Power, Development/Documents) and SMS Power's Palette page
//! say. The slots that fetch them are `slots.rs`'s `LEGACY` and `TEXT`.
//!
//! **The mode** (msvdp.txt section 6's chart, M1 register 1 bit 4, M2 register 0 bit 1, M3
//! register 1 bit 3, M4 register 0 bit 2): without M4, M1 is Text, M3 Multicolor, M2 Graphic II,
//! none Graphic I. msvdp.txt calls modes 1+2, 1+3, 2+3 and 1+2+3 "simply variations of the above,
//! they are not unique"; which variation each is is an ESTIMATE: M1 wins (Text), then M3
//! (Multicolor), and M2 with either splits the pattern table in thirds as Graphic II does. With M4:
//! mode 4, except M4 + M1 without M2 (M3 either way) is the "invalid text mode" on every model, and
//! on the 315-5124 M4 + M2 + M1 is too (with or without M3: the first Master System has no 224- or
//! 240-line modes). msvdp.txt: the invalid text mode "is identical to TMS9918 text mode" but takes
//! its colours from CRAM; it adds that each tile is repeated four times and that the scroll
//! registers move the tiles within their cells, which are not modelled (ESTIMATE: drawn as Text with
//! CRAM's colours 16-31).
//!
//! **The tables** (the TMS9918A data manual; register numbers as the Master System's):
//! - the name table at register 2 bits 3-0 × $400: 32 × 24 bytes, 40 × 24 in Text;
//! - the pattern table at register 4 bits 2-0 × $800, 8 bytes a pattern, a byte a row;
//! - the colour table at register 3 × $40: in Graphic I a byte for each 8 patterns (name / 8), its
//!   high nibble the colour of a pattern's 1 bits, the low nibble of its 0 bits;
//! - Graphic II: the screen's thirds (lines 0-63, 64-127, 128-191) each take their own 256 patterns
//!   and colours: the index is third × 256 + name, the pattern at register 4 bit 2 × $2000 and the
//!   colour row at register 3 bit 7 × $2000, a colour byte for each pattern row. The manual has
//!   register 3's other bits and register 4's bits 1-0 set; those clear AND the index's high bits
//!   (register 4 bits 1-0 over the index's bits 9-8, register 3 bits 6-0 over its bits 10-3 of the
//!   colour row's address), the TMS9918's own address masking, as msvdp.txt section 15 says of the
//!   TMS9918 ("the unused bits ... work like an AND mask"). msvdp.txt also says the 315-5246 and
//!   the Game Gear ignore *unused* bits in the TMS9918 modes: these are used ones, so every model
//!   masks (ESTIMATE);
//! - Multicolor: the name picks a pattern whose bytes are colour pairs, 4 × 4-pixel blocks: byte
//!   `(row / 4) mod 8` of it on each line (two bytes for each row of names, four lines each), its
//!   high nibble the left four pixels';
//! - Text: 40 columns of 6 pixels, a pattern row's bits 7-2, register 7's high nibble the colour of
//!   1 bits, its low nibble of 0 bits; 240 pixels in the 256-pixel active display, the 8 at each
//!   side in the backdrop colour (ESTIMATE: the manual draws Text's 240 pixels centred and gives no
//!   pixel count for the sides; `TEXT_LEFT`).
//! - Colour 0 is transparent: the backdrop (register 7's low nibble) shows.
//!
//! **Sprites** (the TMS9918A data manual, "Sprites"; none in Text): 32 entries of 4 bytes at
//! register 5 bits 6-0 × $80: Y, X, the pattern number, and the early clock bit (7) with the colour
//! (bits 3-0). The patterns at register 6 bits 2-0 × $800. A sprite is on line L if `L - Y - 1`
//! (8 bits) is under its height: 8 or 16 by register 1 bit 1, doubled by the magnify bit (register
//! 1 bit 0), which doubles its width too. A 16 × 16 sprite takes the four patterns from its number
//! with bits 1-0 clear: the left column's 16 rows, then the right's. A Y of $D0 ends the list. The
//! search goes on the fetch line, as mode 4's (`render.rs`), a sprite a Y slot: the first four on
//! the line are kept; the fifth sets the fifth sprite flag (status bit 6) and puts its number in
//! status bits 4-0, and ends the search; without a fifth sprite bits 4-0 take the number of the
//! last sprite checked ($D0's, or 31). The manual gives the fifth sprite's number; the rest is
//! ESTIMATE: Sean Young's TMS9918A notes (tms9918a.txt, which SMS Power's Palette page cites) say
//! the last sprite checked, and msvdp.txt says the Master System leaves the bits as garbage in mode
//! 4, so `STATUS_LOW_START` stands until a TMS9918 mode's search sets them. The flag and number are
//! set only while the flag is clear, the status read clearing it (the manual). The early clock bit
//! shifts a sprite 32 pixels left (the manual), register 0 bit 3 a further 8 (msvdp.txt: it "also
//! affects sprites in the TMS9918 modes, by the same amount of 8 pixels"). Lower-numbered sprites
//! are in front; a transparent sprite (colour 0) lets the one behind it show. Two sprites' 1 bits
//! on one pixel set the collision flag (status bit 5), whatever their colours (ESTIMATE, as Sean
//! Young's notes have it: the manual says "two sprites coincide"), as the pixel is drawn, in the
//! active display. Sprites are always in front of the patterns.
//!
//! **Colours.** The first Master System and the Master System II show the TMS9918 modes in a fixed
//! palette, CRAM unused (SMS Power's Palette page: "the TMS9918a modes use a fixed palette, but the
//! CRAM is updated"; msvdp.txt: the SMS 2's "hardwired palette that is independant of the colors
//! defined in CRAM"): `TMS_PALETTE`. The Game Gear has none: it shows TMS9918 colour c as CRAM
//! colour 16 + c (msvdp.txt section 14: "all background and sprite graphics are shown using colors
//! 16-31"; the Palette page: "The Game Gear maps the TMS9918a colours to the corresponding palette
//! indices"), in its 12-bit format. The invalid text mode takes CRAM's too, on every model.

use super::render::{rgb12, SPRITE_COLLISION};
use super::slots::next_line;
use super::Vdp;
use crate::sms::options::Model;

/// The display mode, from M1-M4 and the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Mode4,
    /// Graphic I (mode 0).
    Graphic1,
    /// Graphic II (mode 2).
    Graphic2,
    /// Multicolor (mode 3); `thirds` with M2 (mode 2+3).
    Multicolor {
        thirds: bool,
    },
    /// Text (mode 1); `thirds` with M2 (modes 1+2, 1+2+3).
    Text {
        thirds: bool,
    },
    /// M4 with M1 where msvdp.txt's chart has it.
    InvalidText,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Mode4 => "mode 4",
            Mode::Graphic1 => "Graphic I",
            Mode::Graphic2 => "Graphic II",
            Mode::Multicolor { thirds: false } => "Multicolor",
            Mode::Multicolor { thirds: true } => "Multicolor (mode 2+3)",
            Mode::Text { thirds: false } => "Text",
            Mode::Text { thirds: true } => "Text (mode 1+2)",
            Mode::InvalidText => "invalid text mode",
        }
    }
}

/// The mode registers 0 and 1 select on `model`.
pub fn mode(model: Model, reg0: u8, reg1: u8) -> Mode {
    let (m4, m2, m1, m3) = (reg0 & 0x04 != 0, reg0 & 0x02 != 0, reg1 & 0x10 != 0, reg1 & 0x08 != 0);
    if m4 {
        if m1 && (!m2 || model == Model::Sms1) {
            Mode::InvalidText
        } else {
            Mode::Mode4
        }
    } else if m1 {
        Mode::Text { thirds: m2 }
    } else if m3 {
        Mode::Multicolor { thirds: m2 }
    } else if m2 {
        Mode::Graphic2
    } else {
        Mode::Graphic1
    }
}

/// The fixed palette of the TMS9918 modes on the Master Systems: TMS9918 colour c as a Master
/// System colour `00BBGGRR`, every entry from SMS Power's Palette page (Development/Palette, its
/// TMS9918a table, the "SMS2 Colour" column; the TMS9918A colours' names from the TMS9918A data
/// manual). The page notes the 315-5124 shows the first level of blue a little brighter: an analog
/// difference the 12-bit frame buffer doesn't keep, so the first Master System takes the same
/// values (ESTIMATE).
pub const TMS_PALETTE: [u8; 16] = [
    0x00, // 0 transparent (the backdrop's, when register 7 selects it: black)
    0x00, // 1 black
    0x08, // 2 medium green
    0x0C, // 3 light green
    0x10, // 4 dark blue
    0x30, // 5 light blue
    0x01, // 6 dark red
    0x3C, // 7 cyan
    0x02, // 8 medium red
    0x03, // 9 light red
    0x05, // 10 dark yellow
    0x0F, // 11 light yellow
    0x04, // 12 dark green
    0x33, // 13 magenta
    0x15, // 14 grey
    0x3F, // 15 white
];

pub use crate::sms::timing::{EARLY_CLOCK_SHIFT, TEXT_LEFT};

/// `Picture::spr`'s bit in the TMS9918 modes: a sprite's 1 bit is here (its colour may be 0).
pub const SPRITE_PRESENT: u8 = 0x20;

impl Vdp {
    /// The display mode now.
    pub fn mode(&self) -> Mode {
        mode(self.opts.model, self.regs[0], self.regs[1])
    }

    /// TMS9918 colour `c` (0-15) as 12-bit RGB on this model.
    pub fn tms_rgb(&self, c: u8) -> u16 {
        if self.gg() || self.mode() == Mode::InvalidText {
            self.colour(16 | (c & 0x0F))
        } else {
            rgb12(TMS_PALETTE[c as usize & 0x0F])
        }
    }

    /// The name table's base in the TMS9918 modes.
    fn tms_names(&self) -> usize {
        (self.regs[2] as usize & 0x0F) << 10
    }

    /// The pattern address of index `i` (third × 256 + name, or the name), row `row`: Graphic II's
    /// split and mask where `thirds`.
    fn tms_pattern(&self, i: usize, row: usize, thirds: bool) -> usize {
        let r4 = self.regs[4] as usize;
        if thirds {
            (r4 & 0x04) << 11 | ((i << 3 | row) & ((r4 & 0x03) << 11 | 0x7FF))
        } else {
            ((r4 & 0x07) << 11) + (i & 0xFF) * 8 + row
        }
    }

    /// A name slot in a TMS9918 mode: column `k`'s name, for the fetch line.
    pub(super) fn legacy_name(&mut self, k: u8) {
        let line = self.fetch_line() as usize;
        let mode = self.mode();
        let (a, row) = match mode {
            Mode::Text { .. } | Mode::InvalidText => (self.tms_names() + (line / 8) * 40 + k as usize, line & 7),
            Mode::Multicolor { .. } => (self.tms_names() + (line / 8) * 32 + k as usize, (line >> 2) & 7),
            _ => (self.tms_names() + (line / 8) * 32 + k as usize, line & 7),
        };
        let thirds = matches!(mode, Mode::Graphic2 | Mode::Multicolor { thirds: true } | Mode::Text { thirds: true });
        let third = if thirds { (line / 64).min(3) } else { 0 };
        self.pic.name = self.vram.read8(a & 0x3FFF) as u16 | (third as u16) << 8;
        self.pic.row = row as u8;
    }

    /// A pattern slot in a TMS9918 mode: half 0 fetches column `k`'s pattern byte (and decodes it
    /// in Text), half 1 its colour byte, decoding the column into the line's pixels.
    pub(super) fn legacy_pattern(&mut self, k: u8, h: u8) {
        let mode = self.mode();
        let (i, row) = (self.pic.name as usize, self.pic.row as usize);
        let thirds = matches!(mode, Mode::Graphic2 | Mode::Multicolor { thirds: true } | Mode::Text { thirds: true });
        if h == 0 {
            let p = self.vram.read8(self.tms_pattern(i, row, thirds) & 0x3FFF);
            self.pic.pat[0] = p;
            if let Mode::Text { .. } | Mode::InvalidText = mode {
                let (fg, bg) = (self.regs[7] >> 4, self.regs[7] & 0x0F);
                let x0 = TEXT_LEFT + 6 * k as usize;
                if k == 0 {
                    self.pic.bg[..TEXT_LEFT].fill(0);
                    self.pic.bg[256 - TEXT_LEFT..].fill(0);
                }
                for x in 0..6 {
                    self.pic.bg[x0 + x] = if p >> (7 - x) & 1 != 0 { fg } else { bg };
                }
            }
            return;
        }
        let p = self.pic.pat[0];
        let x0 = 8 * k as usize;
        match mode {
            Mode::Multicolor { .. } => {
                for x in 0..8 {
                    self.pic.bg[x0 + x] = if x < 4 { p >> 4 } else { p & 0x0F };
                }
            }
            Mode::Graphic1 | Mode::Graphic2 => {
                let r3 = self.regs[3] as usize;
                let a = if mode == Mode::Graphic2 {
                    (r3 & 0x80) << 6 | ((i << 3 | row) & ((r3 & 0x7F) << 6 | 0x3F))
                } else {
                    (r3 << 6) + (i & 0xFF) / 8
                };
                let c = self.vram.read8(a & 0x3FFF);
                self.pic.pat[1] = c;
                for x in 0..8 {
                    self.pic.bg[x0 + x] = if p >> (7 - x) & 1 != 0 { c >> 4 } else { c & 0x0F };
                }
            }
            _ => {}
        }
    }

    /// The sprite attribute table's address in the TMS9918 modes.
    fn tms_sat(&self) -> usize {
        (self.regs[5] as usize & 0x7F) << 7
    }

    /// The TMS9918 sprites' height on screen: 8 or 16, doubled when magnified.
    fn tms_sprite_height(&self) -> u8 {
        (if self.regs[1] & 0x02 != 0 { 16 } else { 8 }) << (self.regs[1] & 1)
    }

    /// The status's bits 4-0 take `n`, while the fifth sprite flag is clear.
    fn fifth_number(&mut self, n: u8) {
        if self.status & 0x40 == 0 {
            self.status = self.status & 0xE0 | n;
        }
    }

    /// A Y slot in a TMS9918 mode: sprite `i` checked against the line after the fetch line.
    pub(super) fn legacy_search(&mut self, i: u8) {
        if self.pic.search_done || matches!(self.mode(), Mode::Text { .. } | Mode::InvalidText) {
            return;
        }
        let target = next_line(self.fetch_line(), self.opts.video) as u8;
        let y = self.vram.read8(self.tms_sat() + i as usize * 4);
        if y == 0xD0 {
            self.pic.search_done = true;
            self.fifth_number(i);
            return;
        }
        let row = target.wrapping_sub(y).wrapping_sub(1);
        if row < self.tms_sprite_height() {
            if self.pic.found_n == 4 {
                if self.status & 0x40 == 0 {
                    self.status = self.status & 0xA0 | 0x40 | i;
                }
                self.pic.search_done = true;
                return;
            }
            self.pic.found[self.pic.found_n as usize] = (i, row >> (self.regs[1] & 1));
            self.pic.found_n += 1;
        }
        if i == 31 {
            self.pic.search_done = true;
            self.fifth_number(31);
        }
    }

    /// A sprite X slot in a TMS9918 mode: the line's sprite `j`'s X, pattern number and colour
    /// byte (kept in its pattern row's byte 3).
    pub(super) fn legacy_sprite_x(&mut self, j: u8) {
        if j >= self.pic.found_n {
            return;
        }
        let a = self.tms_sat() + self.pic.found[j as usize].0 as usize * 4;
        let (x, n, c) = (self.vram.read8(a + 1), self.vram.read8(a + 2), self.vram.read8(a + 3));
        let s = &mut self.pic.sprites[j as usize];
        s.0 = x;
        s.1 = n;
        s.2 = [0, 0, 0, c];
    }

    /// A sprite pattern slot in a TMS9918 mode: the line's sprite `j`'s left (`h` 0) or right (1,
    /// 16 × 16 only) pattern byte.
    pub(super) fn legacy_sprite_pattern(&mut self, j: u8, h: u8) {
        if j >= self.pic.found_n {
            return;
        }
        let big = self.regs[1] & 0x02 != 0;
        if h == 0 || big {
            let n = self.pic.sprites[j as usize].1 as usize & if big { 0xFC } else { 0xFF };
            let a = ((self.regs[6] as usize & 0x07) << 11)
                + n * 8
                + self.pic.found[j as usize].1 as usize
                + h as usize * 16;
            self.pic.sprites[j as usize].2[h as usize] = self.vram.read8(a & 0x3FFF);
        }
        if h == 1 {
            self.pic.fetched = j + 1;
        }
    }

    /// After the sprite slots, in a TMS9918 mode: the next line's sprite pixels.
    pub(super) fn legacy_lay_out(&mut self) {
        let pic = &mut self.pic;
        pic.spr = [0; 256];
        let mag = (self.regs[1] & 1) as usize;
        let wide = if self.regs[1] & 0x02 != 0 { 16 } else { 8 };
        for j in 0..pic.fetched as usize {
            let (x, _, p) = pic.sprites[j];
            let colour = p[3] & 0x0F;
            let shift =
                if self.regs[0] & 0x08 != 0 { 8 } else { 0 } + if p[3] & 0x80 != 0 { EARLY_CLOCK_SHIFT } else { 0 };
            for dx in 0..wide << mag {
                let at = x as isize - shift + dx as isize;
                if !(0..256).contains(&at) {
                    continue;
                }
                let b = dx >> mag;
                if p[b / 8] >> (7 - b % 8) & 1 == 0 {
                    continue;
                }
                let s = &mut pic.spr[at as usize];
                if *s & SPRITE_PRESENT != 0 {
                    *s |= SPRITE_COLLISION;
                }
                *s |= SPRITE_PRESENT;
                if *s & 0x0F == 0 {
                    *s |= colour;
                }
            }
        }
        pic.fetched = 0;
    }

    /// An active display pixel in a TMS9918 mode (the display on): its colour and source bits.
    pub(super) fn legacy_pixel(&mut self, p: usize) -> u16 {
        use super::render::{FROM_BACKDROP, FROM_BACKGROUND, FROM_SPRITE};
        let text = matches!(self.mode(), Mode::Text { .. } | Mode::InvalidText);
        let s = if text { 0 } else { self.pic.spr[p] };
        if s & SPRITE_COLLISION != 0 {
            self.status |= 0x20;
        }
        if s & 0x0F != 0 {
            return FROM_SPRITE | self.tms_rgb(s & 0x0F);
        }
        match self.pic.bg[p] & 0x0F {
            0 => FROM_BACKDROP | self.tms_rgb(self.regs[7] & 0x0F),
            c => FROM_BACKGROUND | self.tms_rgb(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::render::{FB_ACTIVE_X, FROM_BACKDROP, FROM_BACKGROUND, FROM_SPRITE, KIND_ACTIVE};
    use super::super::slots::Slot;
    use super::super::slots::{LEGACY, SLOTS, TEXT};
    use super::*;
    use crate::sms::options::{Options, Video};
    use crate::sms::timing::lines;
    use crate::{Reader, Trace, Writer};

    #[test]
    fn the_first_frame_finds_no_sprites_the_start_missed() {
        // Graphic I, the display on from the first tick, sprite 0's Y $D0 ending the list and the
        // others' 0 (on line 1): the start is in the middle of line 0's fetch line, past sprites
        // 0-7's Y slots, so its search would find sprites 8-11 and a false fifth, 12
        for model in [Model::Sms1, Model::Sms2, Model::Gg] {
            let mut v = vdp(model, 0x00, 0x40);
            v.vram.write8(0x3F00, 0xD0);
            let mut t = Trace::default();
            for c in 0..lines(v.opts.video) as u64 * 228 {
                v.tick(&mut t, c);
                assert_eq!(v.status & 0x40, 0, "{model:?}: no fifth sprite, cycle {c}");
            }
            assert_eq!(v.status & 0x1F, 0, "{model:?}: the search ends at sprite 0's $D0");
        }
    }

    fn vdp(model: Model, r0: u8, r1: u8) -> Vdp {
        let mut v = Vdp::new(Options { model, ..Options::default() });
        // names $3800, colours $2000 (Graphic I) or $2000 masked to all (Graphic II), patterns $0000,
        // sprites at $3F00, their patterns at $1800
        v.regs = [r0, r1, 0x0E, 0x80, 0x00, 0x7E, 0x03, 0x04, 0, 0, 0xFF];
        v
    }

    fn frame(v: &mut Vdp) {
        let mut t = Trace::default();
        for c in 0..2 * lines(v.opts.video) as u64 * 228 {
            v.tick(&mut t, c);
        }
    }

    fn px(v: &Vdp, x: usize, y: usize) -> u16 {
        let w = v.fb(x + FB_ACTIVE_X, y);
        assert_eq!(w & 0x3000, KIND_ACTIVE, "({x}, {y})");
        w & !0x3000
    }

    fn bg(v: &Vdp, c: u8) -> u16 {
        FROM_BACKGROUND | v.tms_rgb(c)
    }

    fn spr(v: &Vdp, c: u8) -> u16 {
        FROM_SPRITE | v.tms_rgb(c)
    }

    fn backdrop(v: &Vdp) -> u16 {
        FROM_BACKDROP | v.tms_rgb(v.regs[7] & 0x0F)
    }

    #[test]
    fn the_modes_each_model_decodes() {
        use Mode::*;
        // (reg 0, reg 1): M4 M3 M2 M1 as msvdp.txt's chart lists them
        let chart = [
            (0x00, 0x00, Graphic1, Graphic1),
            (0x00, 0x10, Text { thirds: false }, Text { thirds: false }),
            (0x02, 0x00, Graphic2, Graphic2),
            (0x02, 0x10, Text { thirds: true }, Text { thirds: true }),
            (0x00, 0x08, Multicolor { thirds: false }, Multicolor { thirds: false }),
            (0x00, 0x18, Text { thirds: false }, Text { thirds: false }),
            (0x02, 0x08, Multicolor { thirds: true }, Multicolor { thirds: true }),
            (0x02, 0x18, Text { thirds: true }, Text { thirds: true }),
            (0x04, 0x00, Mode4, Mode4),
            (0x04, 0x10, InvalidText, InvalidText),
            (0x06, 0x00, Mode4, Mode4),
            (0x06, 0x10, InvalidText, Mode4),
            (0x04, 0x08, Mode4, Mode4),
            (0x04, 0x18, InvalidText, InvalidText),
            (0x06, 0x08, Mode4, Mode4),
            (0x06, 0x18, InvalidText, Mode4),
        ];
        for (r0, r1, sms1, later) in chart {
            assert_eq!(mode(Model::Sms1, r0, r1), sms1, "{r0:02X} {r1:02X}");
            assert_eq!(mode(Model::Sms2, r0, r1), later, "{r0:02X} {r1:02X}");
            assert_eq!(mode(Model::Gg, r0, r1), later, "{r0:02X} {r1:02X}");
        }
    }

    #[test]
    fn the_tables_cpu_slots() {
        let count = |t: &[Slot; SLOTS], f: &dyn Fn(Slot) -> bool| t.iter().filter(|&&s| f(s)).count();
        assert_eq!(count(&LEGACY, &|s| s == Slot::Cpu), 31);
        assert_eq!(count(&LEGACY, &|s| matches!(s, Slot::SpriteY(_))), 32, "a Y slot a sprite");
        assert_eq!(count(&LEGACY, &|s| matches!(s, Slot::SpriteX(_))), 4, "four sprites a line");
        assert_eq!(count(&LEGACY, &|s| matches!(s, Slot::SpritePattern(..))), 8);
        assert_eq!(count(&TEXT, &|s| s == Slot::Cpu), 65);
        assert_eq!(count(&TEXT, &|s| matches!(s, Slot::Name(_))), 40);
        assert_eq!(count(&TEXT, &|s| matches!(s, Slot::SpriteY(_) | Slot::SpriteX(_))), 0, "no sprites in Text");
        // the largest gaps between CPU slots: 16 (6 µs) and 4 (1.5 µs), within the manual's 8 and 2
        for (t, want) in [(&LEGACY, 16), (&TEXT, 4)] {
            let cpu: Vec<usize> = (0..SLOTS).filter(|&s| t[s] == Slot::Cpu).collect();
            let gap = cpu.iter().zip(cpu.iter().cycle().skip(1)).map(|(a, b)| (b + SLOTS - a) % SLOTS).max();
            assert_eq!(gap, Some(want));
        }
        // Text's column k: its pattern row fetched 8 pixels before its first, 8 + 6k
        for k in 0..40usize {
            let s = (0..SLOTS).find(|&s| TEXT[s] == Slot::Pattern(k as u8, 0)).unwrap();
            assert_eq!((2 * s + 2 + 8) % 342, 8 + 6 * k, "column {k}");
        }
    }

    /// Graphic I: pattern 1 a checkerboard rows, colours from the colour table's byte for 0-7.
    #[test]
    fn graphic_i() {
        // (the Game Gear shows these pixels' place blank: render.rs's `the_game_gears_window`)
        for model in [Model::Sms1, Model::Sms2] {
            let mut v = vdp(model, 0x00, 0x40);
            v.regs[3] = 0x80; // colours at $2000
            v.vram.write_slice(8, &[0xF0, 0x0F, 0xAA, 0x55, 0xFF, 0x00, 0x81, 0x18]);
            v.vram.write8(0x2000, 0x6B); // patterns 0-7: 1 bits dark red, 0 bits light yellow
            v.vram.write8(0x2001, 0x30); // patterns 8-15: 0 bits transparent
            v.vram.write_slice(0x0040, &[0xFF; 8]); // pattern 8: all 1s
            v.vram.write8(0x3800 + 33, 1); // row 1, column 1
            v.vram.write8(0x3800 + 34, 9); // row 1, column 2
            frame(&mut v);
            assert_eq!(px(&v, 8, 8), bg(&v, 6), "{model:?}");
            assert_eq!(px(&v, 12, 8), bg(&v, 11));
            assert_eq!(px(&v, 9, 10), bg(&v, 11));
            assert_eq!(px(&v, 8, 0), bg(&v, 11), "pattern 0 is 0s");
            assert_eq!(px(&v, 16, 8), backdrop(&v), "pattern 9's 0s are transparent");
            v.vram.write8(0x0048, 0xFF);
            frame(&mut v);
            assert_eq!(px(&v, 16, 8), bg(&v, 3));
        }
    }

    #[test]
    fn graphic_ii_thirds_and_the_masks() {
        let mut v = vdp(Model::Sms2, 0x02, 0x40);
        v.regs[3] = 0xFF; // colours at $2000, unmasked
        v.regs[4] = 0x03; // patterns at $0000, unmasked
                          // name 5 in each third: its own pattern and colour row
        for third in 0..3 {
            v.vram.write8(0x3800 + third * 256, 5);
            v.vram.write8((third * 256 + 5) * 8, 0x80);
            v.vram.write8(0x2000 + (third * 256 + 5) * 8, 0x21 + third as u8 * 0x10);
        }
        frame(&mut v);
        assert_eq!((px(&v, 0, 0), px(&v, 1, 0)), (bg(&v, 2), bg(&v, 1)));
        assert_eq!(px(&v, 0, 64), bg(&v, 3));
        assert_eq!(px(&v, 0, 128), bg(&v, 4));
        // register 4 bits 1-0 clear: every third takes the first third's patterns
        v.regs[4] = 0x00;
        v.vram.write8(5 * 8, 0x40);
        frame(&mut v);
        assert_eq!((px(&v, 0, 128), px(&v, 1, 128)), (bg(&v, 1), bg(&v, 4)));
        // register 3 = $80: the colour row's address keeps bits 5-0 only (name 5's row 0: $28), so
        // every third takes the first third's colours
        v.regs[3] = 0x80;
        v.vram.write8(0x2028, 0xE7);
        frame(&mut v);
        assert_eq!((px(&v, 0, 64), px(&v, 1, 64)), (bg(&v, 7), bg(&v, 14)));
        // register 4 bit 2: the patterns at $2000
        v.regs[4] = 0x03;
        assert_eq!(v.tms_pattern(0x105, 3, true), 0x082B);
        v.regs[4] = 0x07;
        assert_eq!(v.tms_pattern(0x105, 3, true), 0x282B);
    }

    #[test]
    fn multicolor_blocks() {
        let mut v = vdp(Model::Sms1, 0x00, 0x48);
        v.vram.write8(0x3800, 2); // row 0 column 0: pattern 2
        v.vram.write8(0x3800 + 32, 2); // row 1 column 0
        v.vram.write_slice(16, &[0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0]);
        frame(&mut v);
        // row 0 of names: bytes 0 and 1, four lines each
        assert_eq!((px(&v, 0, 0), px(&v, 4, 3)), (bg(&v, 1), bg(&v, 2)));
        assert_eq!((px(&v, 3, 4), px(&v, 7, 7)), (bg(&v, 3), bg(&v, 4)));
        // row 1: bytes 2 and 3
        assert_eq!((px(&v, 0, 8), px(&v, 4, 12)), (bg(&v, 5), bg(&v, 8)));
    }

    #[test]
    fn text_forty_columns_of_six() {
        for (model, r0, r1) in [(Model::Sms1, 0x00, 0x50), (Model::Sms2, 0x04, 0x50)] {
            let mut v = vdp(model, r0, r1);
            for i in 0..v.cram.len() {
                v.cram.write8(i, i as u8 * 2 + 1);
            }
            v.regs[7] = 0xF4; // white on dark blue
            v.vram.write_slice(8, &[0xFC, 0x84, 0, 0, 0, 0, 0, 0]);
            v.vram.write8(0x3800, 1);
            v.vram.write8(0x3800 + 39, 1);
            v.vram.write8(0x3800 + 40, 1); // row 1's column 0
            frame(&mut v);
            let (fg, b) = (bg(&v, 15), bg(&v, 4));
            for x in 0..8 {
                assert_eq!(px(&v, x, 0), backdrop(&v), "{model:?}: the left side");
                assert_eq!(px(&v, 248 + x, 0), backdrop(&v), "the right side");
            }
            assert_eq!((0..6).map(|x| px(&v, 8 + x, 0)).collect::<Vec<_>>(), [fg; 6]);
            assert_eq!(px(&v, 8, 1), fg);
            assert_eq!(px(&v, 9, 1), b);
            assert_eq!(px(&v, 13, 1), fg);
            assert_eq!(px(&v, 14, 0), b, "column 1");
            assert_eq!(px(&v, 8 + 39 * 6, 0), fg, "column 39");
            assert_eq!(px(&v, 8, 8), fg, "row 1 at name 40");
            if r0 & 0x04 != 0 {
                assert_eq!(v.mode(), Mode::InvalidText);
                assert_eq!(fg & 0xFFF, v.colour(31), "the invalid text mode's colours are CRAM's");
            } else {
                assert_eq!(fg & 0xFFF, 0xFFF, "white from the fixed palette");
                assert_eq!(b & 0xFFF, 0x500, "dark blue: $10");
            }
        }
    }

    /// Sprite `i` at (x, Y), pattern `n`, colour byte `c` (SAT at $3F00).
    fn sprite(v: &mut Vdp, i: usize, x: u8, y: u8, n: u8, c: u8) {
        v.vram.write_slice(0x3F00 + 4 * i, &[y, x, n, c]);
    }

    fn sprites_vdp() -> Vdp {
        let mut v = vdp(Model::Sms2, 0x00, 0x40);
        v.vram.write_slice(0x1800 + 8, &[0xFF; 8]); // sprite pattern 1: solid
        v.vram.write_slice(0x1800 + 16, &[0xF0; 8]); // 2: the left half
        v
    }

    #[test]
    fn four_sprites_a_line_and_the_fifths_number() {
        let mut v = sprites_vdp();
        for i in 0..6 {
            sprite(&mut v, i, 20 * i as u8, 49, 1, 2 + i as u8);
        }
        sprite(&mut v, 6, 0, 0xD0, 1, 15);
        // (the VDP starts after line 0's search began: a frame first)
        frame(&mut v);
        v.status = 0;
        frame(&mut v);
        assert_eq!(v.status & 0x5F, 0x40 | 4, "the fifth sprite flag, and its number, 4");
        assert_eq!(px(&v, 60, 50), spr(&v, 5), "the fourth drawn");
        assert_eq!(px(&v, 80, 50), backdrop(&v), "the fifth not");
        assert_eq!(px(&v, 0, 49), backdrop(&v), "a line below its Y");
        // the flag set, the number stays until the status read
        let mut t = Trace::default();
        v.read_status(&mut t, 0);
        assert_eq!(v.status & 0x5F, 4);
        // four: no flag; the number is the $D0's, 6
        sprite(&mut v, 4, 0, 0xD0, 1, 15);
        frame(&mut v);
        assert_eq!(v.status & 0x5F, 4, "line 191's search ended at sprite 4's $D0");
        sprite(&mut v, 4, 0, 0xE0, 1, 15);
        sprite(&mut v, 5, 0, 0xE0, 1, 15);
        frame(&mut v);
        assert_eq!(v.status & 0x5F, 6);
        // without a $D0: the last checked, 31
        for i in 6..32 {
            sprite(&mut v, i, 0, 0xE0, 1, 15);
        }
        frame(&mut v);
        assert_eq!(v.status & 0x5F, 31);
    }

    #[test]
    fn size_magnify_early_clock_and_transparency() {
        let mut v = sprites_vdp();
        // 16 x 16 from pattern 4: patterns 4-7 the quadrants
        v.vram.write_slice(0x1800 + 32, &[0x80; 32]);
        v.vram.write8(0x1800 + 32 + 16, 0x01); // the right column's row 0: its last pixel
        v.regs[1] = 0x42;
        sprite(&mut v, 0, 100, 9, 5, 9);
        sprite(&mut v, 1, 0, 0xD0, 0, 0);
        frame(&mut v);
        assert_eq!((px(&v, 100, 10), px(&v, 115, 10), px(&v, 101, 10)), (spr(&v, 9), spr(&v, 9), backdrop(&v)));
        assert_eq!((px(&v, 100, 25), px(&v, 100, 26)), (spr(&v, 9), backdrop(&v)), "16 lines");
        // magnified: 32 x 32, each pixel doubled
        v.regs[1] = 0x43;
        frame(&mut v);
        assert_eq!((px(&v, 101, 11), px(&v, 102, 10), px(&v, 131, 10)), (spr(&v, 9), backdrop(&v), spr(&v, 9)));
        assert_eq!((px(&v, 100, 41), px(&v, 100, 42)), (spr(&v, 9), backdrop(&v)));
        // the early clock bit: 32 left, register 0 bit 3 a further 8
        v.regs[1] = 0x40;
        sprite(&mut v, 0, 100, 9, 1, 0x89);
        frame(&mut v);
        assert_eq!((px(&v, 67, 10), px(&v, 68, 10), px(&v, 75, 10)), (backdrop(&v), spr(&v, 9), spr(&v, 9)));
        v.regs[0] = 0x08;
        frame(&mut v);
        assert_eq!((px(&v, 60, 10), px(&v, 67, 10), px(&v, 68, 10)), (spr(&v, 9), spr(&v, 9), backdrop(&v)));
        // a transparent sprite in front lets the one behind show, and collides with it
        v.regs[0] = 0x00;
        sprite(&mut v, 0, 100, 9, 1, 0x00);
        sprite(&mut v, 1, 104, 9, 1, 0x0C);
        sprite(&mut v, 2, 0, 0xD0, 0, 0);
        v.status = 0;
        frame(&mut v);
        assert_eq!((px(&v, 100, 10), px(&v, 104, 10)), (backdrop(&v), spr(&v, 12)));
        assert_eq!(v.status & 0x20, 0x20, "collision");
        // apart: none
        sprite(&mut v, 1, 120, 9, 1, 0x0C);
        v.status = 0;
        frame(&mut v);
        assert_eq!(v.status & 0x20, 0);
        // the first in front
        sprite(&mut v, 0, 100, 9, 2, 0x03);
        sprite(&mut v, 1, 102, 9, 1, 0x0C);
        frame(&mut v);
        assert_eq!((px(&v, 103, 10), px(&v, 104, 10)), (spr(&v, 3), spr(&v, 12)));
    }

    #[test]
    fn text_has_no_sprites_and_leaves_the_status() {
        let mut v = sprites_vdp();
        v.regs[1] = 0x50;
        for i in 0..6 {
            sprite(&mut v, i, 20 * i as u8, 49, 1, 2);
        }
        v.status = 0x1F;
        frame(&mut v);
        assert_eq!(v.status & 0x7F, 0x1F);
        assert_eq!(px(&v, 20, 50), bg(&v, 4), "Text's 0 bits");
    }

    #[test]
    fn the_fixed_palette_and_the_game_gears_cram() {
        let mut s = vdp(Model::Sms1, 0, 0);
        assert_eq!(s.tms_rgb(15), 0xFFF);
        assert_eq!(s.tms_rgb(13), 0xF0F, "magenta $33");
        assert_eq!(s.tms_rgb(14), 0x555, "grey $15");
        s.cram.write8(16 + 13, 0x01);
        assert_eq!(s.tms_rgb(13), 0xF0F, "CRAM unused");
        let mut g = vdp(Model::Gg, 0, 0);
        g.cram.write16(2 * (16 + 13), 0x0ABC);
        assert_eq!(g.tms_rgb(13), 0xABC, "the Game Gear: CRAM colour 16 + c");
    }

    #[test]
    fn a_legacy_frame_replays_mid_line() {
        for at in [60, 140, 300, 330] {
            let mut a = sprites_vdp();
            a.regs[1] = 0x41;
            a.regs[0] = 0x02;
            a.regs[3] = 0xFF;
            a.regs[4] = 0x03;
            for i in 0..0x1800 {
                a.vram.write8(i, (i * 37 % 251) as u8);
            }
            for i in 0..8 {
                sprite(&mut a, i, 30 * i as u8, 40 + (i as u8 & 1) * 3, 1 + (i as u8 & 1), 2 + i as u8);
            }
            sprite(&mut a, 8, 0, 0xD0, 0, 0);
            let mut t = Trace::default();
            let mut c = 0;
            while !(a.line == 44 && a.pixel >= at && a.pixel < at + 2) {
                a.tick(&mut t, c);
                c += 1;
            }
            let mut w = Writer::new();
            crate::Component::save(&a, &mut w);
            let mut b = Vdp::new(Options { model: Model::Sms2, video: Video::Ntsc, ..Options::default() });
            crate::Component::restore(&mut b, &mut Reader::new(&w.buf));
            b.vram.write_slice(0, a.vram.bytes());
            b.cram.write_slice(0, a.cram.bytes());
            b.frame.write_slice(0, a.frame.bytes());
            for _ in 0..4 * 228 {
                a.tick(&mut t, c);
                b.tick(&mut t, c);
                c += 1;
            }
            assert_eq!(a.frame.bytes(), b.frame.bytes(), "{at}");
            assert_eq!(a.status, b.status);
        }
    }
}
