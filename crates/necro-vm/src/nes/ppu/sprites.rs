//! Sprites, dot by dot (after the NESdev wiki's "PPU sprite evaluation", "PPU OAM", "PPU rendering"
//! and "PPU registers"). All of it runs only with rendering on, on the lines that fetch.
//!
//! **Secondary OAM** (32 bytes, the 8 sprites of the next line) is cleared to $FF over dots 1-64 of
//! a visible line, a byte every 2 dots.
//!
//! **Evaluation** (dots 65-256 of a visible line) walks OAM from sprite 0, a read on odd dots and a
//! write to secondary OAM on even ones. A sprite whose Y puts the current line in its 8 or 16 rows
//! is copied (4 bytes, 8 dots); one out of range takes 2 dots. After 8 sprites, the overflow check
//! looks at the following sprites' bytes as Y values, but with the hardware's bug: after a byte out
//! of range it moves both to the next sprite and to the next byte (m + 1, without carry), so it
//! scans diagonally through tiles, attributes and X positions, which gives false positives and
//! false negatives. A byte in range sets the overflow flag and the check reads three more bytes,
//! then stops. Evaluation finds sprites for the next line: a sprite is drawn one line below its Y.
//!
//! **The fetches** (dots 257-320 of a visible or the pre-render line): 8 dots a slot, reading its Y,
//! tile, attribute and X from secondary OAM, then X again; the pattern planes on the slot's 6th
//! and 8th dots, where the slot is loaded (flipped horizontally by its attribute bit 6; bit 7
//! flips vertically; 8×16 sprites take their table from the tile's bit 0). Empty slots load
//! transparent patterns. OAMADDR is set to 0 on each of these dots. The pre-render line fetches what
//! line 239 found, but loads no sprite: none is drawn on line 0.
//!
//! **$2004 reads during rendering** see the evaluation's internal bus (`oam_bus`): $FF while
//! secondary OAM is cleared, the byte just read from OAM during evaluation, the secondary OAM byte
//! being fetched over 257-320, and secondary OAM's first byte over 321-340 and dot 0.
//!
//! **Drawing.** The first slot (lowest OAM index) with an opaque pixel at x wins; it is drawn over
//! the background unless its attribute bit 5 puts it behind an opaque background pixel. Sprites
//! are hidden in x 0-7 when PPUMASK bit 2 is clear. **Sprite 0 hit** sets when an opaque pixel of
//! sprite 0 overlaps an opaque background pixel, both shown, not at x = 255; the flag sets on the
//! dot after the pixel's, dot x + 2. ESTIMATE: "PPU rendering" says only that a hit is "treated as
//! starting at cycle 2" (x = 0); the same one-dot lag is assumed for every x, until checked
//! against MAME.

use super::Ppu;
use crate::nes::mapper::Cartridge;
use crate::{Component, Reader, Writer};

/// Where evaluation is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Eval {
    /// Copying in-range sprites (fewer than 8 found).
    #[default]
    Scan,
    /// 8 found: the buggy overflow check.
    Overflow,
    /// The overflow check found one: reading this many more bytes.
    OverflowCopy(u8),
    /// Done until the next line (it goes on reading OAM, to no effect).
    Done,
}

/// A slot of the line being drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// The row's pattern planes, already flipped horizontally if the sprite is.
    pub low: u8,
    pub high: u8,
    pub attr: u8,
    pub x: u8,
}

/// The sprite unit's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sprites {
    /// Secondary OAM.
    pub secondary: [u8; 32],
    /// Evaluation's sprite (0-63) and byte (0-3), the sprites found, the next secondary OAM byte.
    pub n: u8,
    pub m: u8,
    pub found: u8,
    pub sec_addr: u8,
    pub eval: Eval,
    /// The byte on the evaluation's bus (what $2004 reads during rendering).
    pub oam_bus: u8,
    /// Sprite 0 is among the sprites found for the next line.
    pub zero_next: bool,
    /// The line being drawn: its slots, how many hold a sprite, whether slot 0 is sprite 0.
    pub slots: [Slot; 8],
    pub count: u8,
    pub zero_line: bool,
    /// A sprite 0 hit on the last dot's pixel: the flag sets on this dot.
    pub hit_pending: bool,
}

impl Default for Sprites {
    fn default() -> Sprites {
        Sprites {
            secondary: [0xFF; 32],
            n: 0,
            m: 0,
            found: 0,
            sec_addr: 0,
            eval: Eval::Scan,
            oam_bus: 0xFF,
            zero_next: false,
            slots: [Slot::default(); 8],
            count: 0,
            zero_line: false,
            hit_pending: false,
        }
    }
}

impl Ppu {
    /// 8 or 16, from PPUCTRL bit 5.
    pub fn sprite_height(&self) -> u16 {
        if self.ctrl & 0x20 != 0 {
            16
        } else {
            8
        }
    }

    fn in_range(&self, y: u8) -> bool {
        (self.line as i32 - y as i32) >= 0 && (self.line as i32 - y as i32) < self.sprite_height() as i32
    }

    /// Evaluation moves to the next sprite (step 2).
    fn next_sprite(&mut self) {
        let s = &mut self.sprites;
        s.n += 1;
        if s.n == 64 {
            s.n = 0;
            s.eval = Eval::Done;
        } else if s.found == 8 {
            s.eval = Eval::Overflow;
        }
    }

    /// An even dot of evaluation: acts on the byte the odd dot read.
    fn evaluate(&mut self) {
        let v = self.sprites.oam_bus;
        match self.sprites.eval {
            Eval::Scan => {
                let s = &mut self.sprites;
                s.secondary[s.sec_addr as usize & 31] = v;
                if s.m == 0 {
                    if self.in_range(v) {
                        let s = &mut self.sprites;
                        s.zero_next |= s.n == 0;
                        s.m = 1;
                        s.sec_addr += 1;
                    } else {
                        self.next_sprite();
                    }
                } else {
                    s.m += 1;
                    s.sec_addr += 1;
                    if s.m == 4 {
                        s.m = 0;
                        s.found += 1;
                        self.next_sprite();
                    }
                }
            }
            Eval::Overflow => {
                if self.in_range(v) {
                    self.status |= 0x20;
                    self.sprites.eval = Eval::OverflowCopy(3);
                    self.overflow_byte();
                } else {
                    // the bug: n and m both move on, m without carry
                    let s = &mut self.sprites;
                    s.m = (s.m + 1) & 3;
                    s.n += 1;
                    if s.n == 64 {
                        s.n = 0;
                        s.eval = Eval::Done;
                    }
                }
            }
            Eval::OverflowCopy(k) => {
                self.overflow_byte();
                self.sprites.eval = if k > 1 { Eval::OverflowCopy(k - 1) } else { Eval::Done };
            }
            Eval::Done => self.sprites.n = (self.sprites.n + 1) & 63,
        }
    }

    /// The overflow check's next byte: m + 1, carrying into n.
    fn overflow_byte(&mut self) {
        let s = &mut self.sprites;
        s.m += 1;
        if s.m == 4 {
            s.m = 0;
            s.n = (s.n + 1) & 63;
        }
    }

    /// The pattern address of slot `i`'s row on this line, plane 0.
    pub(super) fn sprite_pattern(&self, i: usize) -> u16 {
        let sec = &self.sprites.secondary[i * 4..i * 4 + 4];
        let (y, tile, attr) = (sec[0], sec[1], sec[2]);
        let h = self.sprite_height();
        let mut row = self.line.wrapping_sub(y as u16) & (h - 1);
        if attr & 0x80 != 0 {
            row = h - 1 - row;
        }
        if h == 16 {
            ((tile & 1) as u16) << 12 | ((tile & 0xFE) as u16 + (row >> 3)) << 4 | (row & 7)
        } else {
            let table = if self.ctrl & 0x08 != 0 { 0x1000 } else { 0 };
            table | (tile as u16) << 4 | row
        }
    }

    /// The sprite unit's work on this dot (rendering on, a line that fetches).
    pub(super) fn sprite_dot(&mut self, cart: &Cartridge) {
        let dot = self.dot;
        let visible = self.line < super::HEIGHT as u16;
        match dot {
            1..=64 if visible => {
                self.sprites.oam_bus = 0xFF;
                if dot.is_multiple_of(2) {
                    self.sprites.secondary[(dot / 2 - 1) as usize] = 0xFF;
                }
            }
            65..=256 if visible => {
                if dot == 65 {
                    let s = &mut self.sprites;
                    (s.n, s.m, s.found, s.sec_addr, s.eval, s.zero_next) = (0, 0, 0, 0, Eval::Scan, false);
                }
                if dot % 2 == 1 {
                    let s = &self.sprites;
                    let at = if s.eval == Eval::Done { s.n * 4 } else { s.n * 4 + s.m };
                    self.sprites.oam_bus = self.oam.read8(at as usize);
                } else {
                    self.evaluate();
                }
            }
            257..=320 => {
                self.oam_addr = 0;
                let (i, sub) = (((dot - 257) / 8) as usize, (dot - 257) % 8);
                self.sprites.oam_bus = self.sprites.secondary[i * 4 + sub.min(3) as usize];
                if sub == 7 {
                    let addr = self.sprite_pattern(i);
                    let (mut low, mut high) = (self.mem_read(cart, addr), self.mem_read(cart, addr + 8));
                    let attr = self.sprites.secondary[i * 4 + 2];
                    let used = visible && (i as u8) < self.sprites.found;
                    if !used {
                        (low, high) = (0, 0);
                    } else if attr & 0x40 != 0 {
                        (low, high) = (low.reverse_bits(), high.reverse_bits());
                    }
                    self.sprites.slots[i] = Slot { low, high, attr, x: self.sprites.secondary[i * 4 + 3] };
                    if i == 7 {
                        self.sprites.count = if visible { self.sprites.found } else { 0 };
                        self.sprites.zero_line = visible && self.sprites.zero_next;
                    }
                }
            }
            321..=340 | 0 => self.sprites.oam_bus = self.sprites.secondary[0],
            _ => {}
        }
    }

    /// The sprite pixel at x on the line being drawn: (colour 1-3, palette 0-3, behind the
    /// background, it is sprite 0), or None if every slot is transparent there.
    pub(super) fn sprite_pixel(&self, x: u16) -> Option<(u8, u8, bool, bool)> {
        let s = &self.sprites;
        s.slots[..s.count as usize].iter().enumerate().find_map(|(i, slot)| {
            let dx = x.wrapping_sub(slot.x as u16);
            if dx >= 8 {
                return None;
            }
            let bit = 7 - dx;
            let colour = ((slot.high >> bit) & 1) << 1 | ((slot.low >> bit) & 1);
            (colour != 0).then_some((colour, slot.attr & 3, slot.attr & 0x20 != 0, i == 0 && s.zero_line))
        })
    }
}

impl Component for Sprites {
    fn save(&self, w: &mut Writer) {
        for &b in &self.secondary {
            w.u8(b);
        }
        for v in [self.n, self.m, self.found, self.sec_addr, self.oam_bus, self.count] {
            w.u8(v);
        }
        let (kind, k) = match self.eval {
            Eval::Scan => (0, 0),
            Eval::Overflow => (1, 0),
            Eval::OverflowCopy(k) => (2, k),
            Eval::Done => (3, 0),
        };
        w.u8(kind);
        w.u8(k);
        for s in &self.slots {
            for v in [s.low, s.high, s.attr, s.x] {
                w.u8(v);
            }
        }
        for b in [self.zero_next, self.zero_line, self.hit_pending] {
            w.bool(b);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in &mut self.secondary {
            *b = r.u8();
        }
        for v in [&mut self.n, &mut self.m, &mut self.found, &mut self.sec_addr, &mut self.oam_bus, &mut self.count] {
            *v = r.u8();
        }
        let (kind, k) = (r.u8(), r.u8());
        self.eval = match kind {
            0 => Eval::Scan,
            1 => Eval::Overflow,
            2 => Eval::OverflowCopy(k),
            _ => Eval::Done,
        };
        for s in &mut self.slots {
            *s = Slot { low: r.u8(), high: r.u8(), attr: r.u8(), x: r.u8() };
        }
        for b in [&mut self.zero_next, &mut self.zero_line, &mut self.hit_pending] {
            *b = r.bool();
        }
    }
}
