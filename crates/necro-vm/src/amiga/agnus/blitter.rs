//! The blitter (HRM, "Blitter Hardware"). In area mode it combines up to three sources, A, B and
//! C, into a destination D, a rectangle of `width` words by `height` rows, one word at a time.
//!
//! - BLTCON0: ASH (bits 15-12, A's shift), USEA, USEB, USEC, USED (bits 11-8, the channels) and
//!   LF (bits 7-0, the minterm: bit `a << 2 | b << 1 | c` of LF is D for those bits of A, B, C).
//! - BLTCON1: BSH (bits 15-12, B's shift), EFE (bit 4), IFE (bit 3), FCI (bit 2), DESC (bit 1:
//!   descending), LINE (bit 0: line mode, below).
//! - A's first word of each row is ANDed with BLTAFWM, its last with BLTALWM (both when the blit
//!   is one word wide), before the shift.
//! - A and B are shifted right by ASH and BSH (left when descending); the bits shifted out of a
//!   word go into the next one, also from the end of one row into the start of the next, which
//!   is why shifted blits use one more word and mask it with BLTALWM.
//! - A disabled source gives its BLTxDAT; an enabled one loads BLTxDAT from chip RAM. At the end
//!   of each row every enabled channel's pointer gets its modulo (subtracted when descending).
//! - BZERO (DMACONR bit 13) stays set while every word of D is zero, even with D disabled.
//! - Area fill (IFE or EFE) works on D, after the minterm, before the write: a fill carry starts
//!   each row as FCI and runs through each word from bit 0 to bit 15, the rows' words in the
//!   order they are processed, so from the rightmost word leftwards in the descending mode the
//!   HRM requires. A set bit of D toggles the carry. Inclusive fill sets the bits where the carry
//!   is set and keeps every edge bit; exclusive fill gives the carry after the toggle, so of a
//!   pair of edges the right one stays and the left one is cleared (the HRM's figure:
//!   `00100100` fills to `00111100` inclusive, `00011100` exclusive; blitter_fill.s's words match
//!   vAmiga v6.0b2's, MAME 0.276's and FS-UAE 3.1.66's). Fill takes no extra cycle here
//!   (ESTIMATE: the HRM gives no fill timing, and no program here measures one; unsettled).
//!
//! Line mode (BLTCON1's LINE) draws one pixel per step, `height` (BLTSIZE's, the line's major
//! length + 1) steps; the width must be 2 and is not used. The HRM's setup: C and D point at the
//! word of the first pixel, BLTCMOD (and BLTDMOD) is the plane's width in bytes, ASH is the
//! pixel's position in its word, BLTADAT $8000 (shifted by ASH it is the pixel's mask), BLTBDAT
//! the texture, BLTAPTL the decision term `4dy - 2dx` (dx the major and dy the minor delta) with
//! SIGN (BLTCON1 bit 6) set when it is negative, BLTAMOD `4(dy - dx)`, BLTBMOD `4dy`.
//!
//! - Each pixel: C reads the pixel's word, D = the minterm of A (the pixel's bit), B (all ones
//!   or all zeros, the texture's bit for this pixel) and C, and D writes it back ($4A: XOR).
//! - Then the pointer steps: one pixel along the major axis always, and along the minor axis too
//!   when SIGN is clear. The octant bits choose the directions: SUD (bit 4) makes the minor axis
//!   vertical (an x-major line), SUL (bit 3) makes the sometimes step up (x-major) or left
//!   (y-major), AUL (bit 2) makes the always step left (x-major) or up (y-major); this is the
//!   HRM's octant table (Table 6-3) read as directions. A pixel left or right moves ASH and, out
//!   of the word, the pointer by a word; a pixel up or down moves the pointer by BLTCMOD.
//! - The decision term in BLTAPTL (low word, signed) gets BLTBMOD while SIGN is set, else
//!   BLTAMOD (with the minor step), and SIGN follows its sign. D takes C's address each pixel
//!   (BLTDPT only matters for the first one). ESTIMATE (the HRM's setup makes both invisible):
//!   the term is BLTAPT's low 16 bits, signed, and BLTAFWM and BLTALWM are not applied in line
//!   mode; unsettled: blitter_line.s uses the HRM's setup (its star's words match vAmiga v6.0b2's,
//!   MAME 0.276's and FS-UAE 3.1.66's).
//! - Line mode is latched when the blit starts, as the channels are: a BLTCON1 write during a
//!   blit changes the octant, SING and SIGN of a line, or the fill and DESC of an area blit, but
//!   not the mode.
//! - The texture: the first pixel uses BLTBDAT's bit BSH (the HRM: "the bit number at which to
//!   start the line texture"), each next pixel the bit below it, wrapping from bit 0 to bit 15
//!   (BSH counts down). ESTIMATE: the direction; unsettled (blitter_line.s draws solid lines).
//! - SING (BLTCON1 bit 1, which is DESC in area mode) draws one pixel per row, for fills: a pixel
//!   that follows a step with no vertical move leaves its word unchanged (A is 0), so each row
//!   keeps its first pixel. ESTIMATE: which pixel of a row is kept; unsettled (no program here
//!   draws with SING).
//! - The HRM: "each pixel takes eight ticks", 4 CCKs: `LINE_PATTERN`, "C-D-" (ESTIMATE, matches
//!   vAmiga v6.0b2: its DMA debugger shows the same C and D slots, and blitter_line.s's star takes
//!   6,546 CCKs in both). Only C and D want the bus; the idle cycles pass without it.
//!
//! Each word takes the cycles of its channel combination (`PATTERN`). D's cycle writes the result
//! of the word before, so the first word's D is idle and one more D cycle follows the last word.
//! The channel set is latched when the blit starts: a BLTCON0 write during a blit changes LF and
//! ASH but not the pattern. The blitter wants the CCKs of its channel cycles; it takes any the
//! fixed slots, the bitplanes, the sprites and the copper leave (Agnus decides). Its idle cycles
//! ('-', and a D with nothing to write) pass without the bus, free for the 68000 and the other
//! DMA even with BLTPRI set. It finishes by requesting the BLIT interrupt. BBUSY (DMACONR bit 14)
//! reads set from `BBUSY_DELAY` CCKs after BLTSIZE is written; the blit starts with it.

use super::super::set_half;
use super::super::timing::{BBUSY_DELAY, CHIP_MASK};
use crate::mem::{be16, set_be16};
use crate::{Component, PagedMem, Reader, Writer};

/// Each channel combination's cycles per word (BLTCON0 bits 11-8 = USEA..USED), as the HRM's
/// "Typical blitter cycle sequence" table gives them; '-' is a cycle with no channel. D's cycle
/// writes the previous word's result, so the first pass's D is idle and one more D follows the
/// last word. ESTIMATE, matches vAmiga v6.0b2's DMA debugger for D, AD and ABCD (the others are
/// unchecked).
pub const PATTERN: [&str; 16] =
    ["--", "D-", "C-", "C-D", "B-", "B-D", "BC-", "BC-D", "A-", "AD", "AC", "ACD", "AB-", "ABD", "ABC", "ABCD"];

/// BLTCON0's channel enables.
pub const USEA: u16 = 1 << 11;
pub const USEB: u16 = 1 << 10;
pub const USEC: u16 = 1 << 9;
pub const USED: u16 = 1 << 8;
/// BLTCON1's descending mode.
pub const DESC: u16 = 1 << 1;
/// BLTCON1 in area mode: fill carry in, inclusive fill, exclusive fill.
pub const FCI: u16 = 1 << 2;
pub const IFE: u16 = 1 << 3;
pub const EFE: u16 = 1 << 4;
/// BLTCON1: line mode, and in line mode one pixel per row, the octant bits and the sign of the
/// decision term.
pub const LINE: u16 = 1 << 0;
pub const SING: u16 = 1 << 1;
pub const AUL: u16 = 1 << 2;
pub const SUL: u16 = 1 << 3;
pub const SUD: u16 = 1 << 4;
pub const SIGN: u16 = 1 << 6;

/// A line pixel's cycles: C reads the pixel's word, D writes it back. ESTIMATE, matches vAmiga
/// v6.0b2 (the HRM gives only the total, eight ticks a pixel).
pub const LINE_PATTERN: &str = "C-D-";

/// A blit as the blitter lane names it, from BLTCON0, BLTCON1 and BLTSIZE:
/// "ABCD lf=CA 2x3 asc", "AD lf=F0 20x768 desc fill incl", "line octant 3 x16". An area blit's
/// shifts follow as "ash=N", "bsh=N" when they are not 0.
pub fn blit_text(con0: u16, con1: u16, size: u16) -> String {
    let height = match size >> 6 {
        0 => 1024,
        h => h,
    };
    if con1 & LINE != 0 {
        return format!("line octant {} x{height}", con1 >> 2 & 7);
    }
    let width = match size & 63 {
        0 => 64,
        w => w,
    };
    let chans: String = "ABCD".chars().enumerate().filter(|(i, _)| con0 >> (11 - i) & 1 != 0).map(|(_, c)| c).collect();
    let chans = if chans.is_empty() { "-".to_string() } else { chans };
    let dir = if con1 & DESC != 0 { "desc" } else { "asc" };
    let mut s = format!("{chans} lf={:02X} {width}x{height} {dir}", con0 & 0xFF);
    for (name, shift) in [("ash", con0 >> 12), ("bsh", con1 >> 12)] {
        if shift != 0 {
            s += &format!(" {name}={shift}");
        }
    }
    if con1 & (IFE | EFE) != 0 {
        s += if con1 & IFE != 0 { " fill incl" } else { " fill excl" };
        if con1 & FCI != 0 {
            s += " FCI";
        }
    }
    s
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blitter {
    pub con0: u16,
    pub con1: u16,
    pub afwm: u16,
    pub alwm: u16,
    /// A, B, C, D.
    pub pt: [u32; 4],
    /// A, B, C, D (bit 0 ignored).
    pub modulo: [i16; 4],
    /// A, B, C (BLTxDAT).
    pub dat: [u16; 3],
    /// From BLTSIZE: width in words (1-64), height in rows (1-1024).
    pub width: u16,
    pub height: u16,
    pub busy: bool,
    pub zero: bool,
    /// CCKs left before BBUSY reads set and the blit starts.
    pub starting: u8,
    /// The channels (BLTCON0 bits 11-8), latched when the blit starts.
    pub chans: u8,
    /// The word in the row and the row.
    pub x: u16,
    pub y: u16,
    /// The cycle within the word's pattern.
    pub step: u8,
    /// The words are done: the last D cycle is left.
    pub flush: bool,
    /// The previous A word (masked) and B word, for the shifts.
    pub prev_a: u16,
    pub prev_b: u16,
    /// The result waiting for its D cycle, and whether it ends its row (D's modulo follows).
    pub d_pending: bool,
    pub d_hold: u16,
    pub d_row_end: bool,
    /// Area fill's carry, through the words of a row.
    pub fill_carry: bool,
    /// Line mode with SING: the last step did not move vertically, so the next pixel is not drawn.
    pub same_row: bool,
    /// BLTCON1's LINE, latched when the blit starts.
    pub line_mode: bool,
}

impl Default for Blitter {
    fn default() -> Self {
        Blitter::new()
    }
}

impl Blitter {
    /// At power-on: idle.
    pub fn new() -> Blitter {
        Blitter {
            con0: 0,
            con1: 0,
            afwm: 0,
            alwm: 0,
            pt: [0; 4],
            modulo: [0; 4],
            dat: [0; 3],
            width: 0,
            height: 0,
            busy: false,
            zero: false,
            starting: 0,
            chans: 0,
            x: 0,
            y: 0,
            step: 0,
            flush: false,
            prev_a: 0,
            prev_b: 0,
            d_pending: false,
            d_hold: 0,
            d_row_end: false,
            fill_carry: false,
            same_row: false,
            line_mode: false,
        }
    }

    /// A BLTSIZE write: height in bits 15-6 (0 is 1024), width in words in bits 5-0 (0 is 64).
    /// The blit starts `BBUSY_DELAY` CCKs later.
    pub fn start(&mut self, bltsize: u16) {
        self.height = match bltsize >> 6 {
            0 => 1024,
            h => h,
        };
        self.width = match bltsize & 63 {
            0 => 64,
            w => w,
        };
        self.busy = true;
        self.zero = true;
        self.starting = BBUSY_DELAY;
        self.chans = (self.con0 >> 8 & 15) as u8;
        (self.x, self.y, self.step, self.flush) = (0, 0, 0, false);
        (self.prev_a, self.prev_b) = (0, 0);
        (self.d_pending, self.d_row_end) = (false, false);
        (self.fill_carry, self.same_row) = (false, false);
        self.line_mode = self.con1 & LINE != 0;
    }

    /// Once a CCK, before Agnus decides its owner: counts down to the blit's start.
    pub fn step(&mut self) {
        self.starting = self.starting.saturating_sub(1);
    }

    /// DMACONR's BBUSY.
    pub fn bbusy(&self) -> bool {
        self.busy && self.starting == 0
    }

    /// The blitter wants this CCK: it is busy and its next cycle is a channel's (A, B or C, or a D
    /// with a word to write, as is the last D).
    pub fn wants(&self) -> bool {
        self.bbusy()
            && (self.flush && self.d_pending
                || match self.pattern()[self.step as usize] {
                    b'A' | b'B' => true,
                    b'C' => !self.line() || self.uses(USEC),
                    b'D' => self.d_pending,
                    _ => false,
                })
    }

    /// Its next cycle needs no bus: Agnus runs it without giving it the CCK.
    ///
    /// ESTIMATE, matches vAmiga v6.0b2: idle cycles do not hold the bus, but run only in a CCK
    /// no DMA channel took. Its DMA debugger shows the same pattern as the VM for a D-only clear
    /// (a D every other free CCK, moving one CCK on at each line's 4 refresh slots), an A-D copy,
    /// an ABCD blit ("C BBBB C" with the 68000 asking) and line mode.
    pub fn idle(&self) -> bool {
        self.bbusy() && !self.wants()
    }

    /// The cycle it runs next, for the debugger: 'A', 'B', 'C', 'D' or '-' (idle); None when no
    /// blit is running.
    pub fn channel(&self) -> Option<char> {
        if !self.bbusy() {
            None
        } else if self.flush {
            Some('D')
        } else {
            Some(self.pattern()[self.step as usize] as char)
        }
    }

    fn pattern(&self) -> &'static [u8] {
        if self.line() {
            LINE_PATTERN.as_bytes()
        } else {
            PATTERN[self.chans as usize].as_bytes()
        }
    }

    fn line(&self) -> bool {
        self.line_mode
    }

    fn uses(&self, channel: u16) -> bool {
        (self.chans as u16) << 8 & channel != 0
    }

    fn descending(&self) -> bool {
        self.con1 & DESC != 0 && !self.line_mode
    }

    /// Moves pointer `i` by `by` bytes (backwards when descending).
    fn advance(&mut self, i: usize, by: i32) {
        let by = if self.descending() { -by } else { by };
        self.pt[i] = (self.pt[i] as i32).wrapping_add(by) as u32 & CHIP_MASK;
    }

    /// Channel `i` (A, B or C) reads its next word into BLTxDAT.
    fn read(&mut self, chip: &PagedMem, i: usize) {
        self.dat[i] = be16(chip, (self.pt[i] & CHIP_MASK) as usize);
        self.advance(i, 2);
    }

    /// D writes the pending word: its address and value into `wrote`.
    fn write_d(&mut self, chip: &mut PagedMem, wrote: &mut Option<(u32, u16)>) {
        let at = self.pt[3] & CHIP_MASK;
        set_be16(chip, at as usize, self.d_hold);
        *wrote = Some((at, self.d_hold));
        self.advance(3, 2);
        if self.d_row_end {
            self.advance(3, self.modulo[3] as i32 & !1);
        }
        self.d_pending = false;
    }

    /// Runs one blitter cycle; a D write goes to chip RAM here. Returns true when the blit ends.
    pub fn cycle(&mut self, chip: &mut PagedMem) -> bool {
        self.cycle_with(chip, &mut None)
    }

    /// `cycle`, giving the D write's address and value in `wrote`.
    pub fn cycle_with(&mut self, chip: &mut PagedMem, wrote: &mut Option<(u32, u16)>) -> bool {
        if self.line() {
            return self.line_cycle(chip, wrote);
        }
        if self.flush {
            if self.d_pending {
                self.write_d(chip, wrote);
            }
            return self.finish();
        }
        let pattern = self.pattern();
        match pattern[self.step as usize] {
            b'A' => self.read(chip, 0),
            b'B' => self.read(chip, 1),
            b'C' => self.read(chip, 2),
            b'D' if self.d_pending => self.write_d(chip, wrote),
            _ => {}
        }
        self.step += 1;
        if (self.step as usize) < pattern.len() {
            return false;
        }
        self.step = 0;
        self.word();
        if self.y < self.height {
            return false;
        }
        if self.uses(USED) {
            self.flush = true;
            return false;
        }
        self.finish()
    }

    /// One cycle of a line pixel ("C-D-").
    fn line_cycle(&mut self, chip: &mut PagedMem, wrote: &mut Option<(u32, u16)>) -> bool {
        match self.step {
            0 => {
                if self.uses(USEC) {
                    self.dat[2] = be16(chip, (self.pt[2] & CHIP_MASK) as usize);
                }
                self.pixel();
            }
            2 if self.d_pending => {
                let at = self.pt[3] & CHIP_MASK;
                set_be16(chip, at as usize, self.d_hold);
                *wrote = Some((at, self.d_hold));
                self.d_pending = false;
            }
            3 => {
                self.line_step();
                self.step = 0;
                self.y += 1;
                return self.y >= self.height && self.finish();
            }
            _ => {}
        }
        self.step += 1;
        false
    }

    /// A line pixel's D, from its C word.
    fn pixel(&mut self) {
        let (ash, bsh) = (self.con0 >> 12, self.con1 >> 12);
        let a = if self.con1 & SING != 0 && self.same_row { 0 } else { self.dat[0] >> ash };
        let b = if self.dat[1] >> bsh & 1 != 0 { 0xFFFF } else { 0 };
        let d = Blitter::minterm(self.con0 as u8, a, b, self.dat[2]);
        if d != 0 {
            self.zero = false;
        }
        // the texture's next bit
        self.con1 = self.con1 & 0x0FFF | (bsh + 15 & 15) << 12;
        if self.uses(USED) {
            (self.d_pending, self.d_hold) = (true, d);
        }
    }

    /// The step to the next pixel: the decision term chooses whether the minor axis moves too.
    fn line_step(&mut self) {
        let minor = self.con1 & SIGN == 0;
        let term = (self.pt[0] as i16).wrapping_add(self.modulo[if minor { 0 } else { 1 }] & !1);
        self.pt[0] = (self.pt[0] & !0xFFFF | term as u16 as u32) & CHIP_MASK;
        self.con1 = if term < 0 { self.con1 | SIGN } else { self.con1 & !SIGN };
        let (sud, sul, aul) = (self.con1 & SUD != 0, self.con1 & SUL != 0, self.con1 & AUL != 0);
        // x-major (SUD): always left or right, sometimes up or down; y-major the other way round
        let vertical = if sud {
            self.line_x(aul);
            if minor {
                self.line_y(sul);
            }
            minor
        } else {
            self.line_y(aul);
            if minor {
                self.line_x(sul);
            }
            true
        };
        self.same_row = !vertical;
        self.pt[3] = self.pt[2];
    }

    /// One pixel left or right: ASH, and the C pointer when the pixel leaves its word.
    fn line_x(&mut self, left: bool) {
        let ash = self.con0 >> 12;
        let (ash, by) = match (left, ash) {
            (true, 0) => (15, -2),
            (true, _) => (ash - 1, 0),
            (false, 15) => (0, 2),
            (false, _) => (ash + 1, 0),
        };
        self.con0 = self.con0 & 0x0FFF | ash << 12;
        self.pt[2] = (self.pt[2] as i32).wrapping_add(by) as u32 & CHIP_MASK;
    }

    /// One pixel up or down: the C pointer by BLTCMOD.
    fn line_y(&mut self, up: bool) {
        let m = self.modulo[2] as i32 & !1;
        self.pt[2] = (self.pt[2] as i32).wrapping_add(if up { -m } else { m }) as u32 & CHIP_MASK;
    }

    fn finish(&mut self) -> bool {
        self.busy = false;
        self.flush = false;
        self.step = 0;
        true
    }

    /// The end of a word's cycles: D from the sources, then on to the next word.
    fn word(&mut self) {
        let (first, last) = (self.x == 0, self.x + 1 == self.width);
        let mut a = self.dat[0];
        if first {
            a &= self.afwm;
        }
        if last {
            a &= self.alwm;
        }
        let desc = self.descending();
        let a_shifted = Blitter::shift(self.prev_a, a, self.con0 >> 12, desc);
        let b_shifted = Blitter::shift(self.prev_b, self.dat[1], self.con1 >> 12, desc);
        (self.prev_a, self.prev_b) = (a, self.dat[1]);
        let mut d = Blitter::minterm(self.con0 as u8, a_shifted, b_shifted, self.dat[2]);
        if self.con1 & (IFE | EFE) != 0 {
            if first {
                self.fill_carry = self.con1 & FCI != 0;
            }
            d = self.fill(d);
        }
        if d != 0 {
            self.zero = false;
        }
        if self.uses(USED) {
            (self.d_pending, self.d_hold, self.d_row_end) = (true, d, last);
        }
        self.x += 1;
        if self.x == self.width {
            self.x = 0;
            self.y += 1;
            for (i, used) in [USEA, USEB, USEC].into_iter().enumerate() {
                if self.uses(used) {
                    self.advance(i, self.modulo[i] as i32 & !1);
                }
            }
        }
    }

    /// Area fill of one word of D, bit 0 first, the carry going on to the next word.
    fn fill(&mut self, d: u16) -> u16 {
        let exclusive = self.con1 & EFE != 0;
        let mut out = 0;
        for bit in 0..16 {
            let edge = d >> bit & 1 != 0;
            let was = self.fill_carry;
            self.fill_carry ^= edge;
            let set = if exclusive { self.fill_carry } else { was || edge };
            out |= (set as u16) << bit;
        }
        out
    }

    /// `word` shifted by `sh` with the previous word's bits coming in: right ascending, left
    /// descending.
    fn shift(prev: u16, word: u16, sh: u16, desc: bool) -> u16 {
        if desc {
            (((word as u32) << 16 | prev as u32) >> (16 - sh)) as u16
        } else {
            (((prev as u32) << 16 | word as u32) >> sh) as u16
        }
    }

    /// The word D gets: the minterm of A (shifted, masked), B (shifted) and C.
    pub fn minterm(lf: u8, a: u16, b: u16, c: u16) -> u16 {
        let mut d = 0;
        for i in 0..8 {
            if lf >> i & 1 != 0 {
                let pick = |bit: u8, v: u16| if i & bit != 0 { v } else { !v };
                d |= pick(4, a) & pick(2, b) & pick(1, c);
            }
        }
        d
    }

    /// A write to BLTxPTH (`low` false) or BLTxPTL for channel `i` (A 0, B 1, C 2, D 3).
    pub fn write_pt(&mut self, i: usize, low: bool, v: u16) {
        let pt = &mut self.pt[i];
        *pt = set_half(*pt, low, v);
    }
}

impl Component for Blitter {
    fn save(&self, w: &mut Writer) {
        for v in [self.con0, self.con1, self.afwm, self.alwm] {
            w.u16(v);
        }
        for p in self.pt {
            w.u32(p);
        }
        for m in self.modulo {
            w.u16(m as u16);
        }
        for d in self.dat {
            w.u16(d);
        }
        for v in [self.width, self.height, self.x, self.y, self.prev_a, self.prev_b, self.d_hold] {
            w.u16(v);
        }
        for b in [
            self.busy,
            self.zero,
            self.flush,
            self.d_pending,
            self.d_row_end,
            self.fill_carry,
            self.same_row,
            self.line_mode,
        ] {
            w.bool(b);
        }
        w.u8(self.starting);
        w.u8(self.step);
        w.u8(self.chans);
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in [&mut self.con0, &mut self.con1, &mut self.afwm, &mut self.alwm] {
            *v = r.u16();
        }
        for p in self.pt.iter_mut() {
            *p = r.u32();
        }
        for m in self.modulo.iter_mut() {
            *m = r.u16() as i16;
        }
        for d in self.dat.iter_mut() {
            *d = r.u16();
        }
        for v in [
            &mut self.width,
            &mut self.height,
            &mut self.x,
            &mut self.y,
            &mut self.prev_a,
            &mut self.prev_b,
            &mut self.d_hold,
        ] {
            *v = r.u16();
        }
        for b in [
            &mut self.busy,
            &mut self.zero,
            &mut self.flush,
            &mut self.d_pending,
            &mut self.d_row_end,
            &mut self.fill_carry,
            &mut self.same_row,
            &mut self.line_mode,
        ] {
            *b = r.bool();
        }
        self.starting = r.u8();
        self.step = r.u8();
        self.chans = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{dmacon, Agnus, Events, Owner};
    use super::*;
    use crate::amiga::paula::int;
    use crate::amiga::timing::{CHIP_RAM, REFRESH_SLOTS};

    #[test]
    fn the_blitter_lane_names_area_blits_and_lines() {
        assert_eq!(blit_text(0x0FCA, 0x0000, 3 << 6 | 2), "ABCD lf=CA 2x3 asc");
        assert_eq!(blit_text(0x09F0, 0x000A, 768 << 6 | 20), "AD lf=F0 20x768 desc fill incl");
        assert_eq!(blit_text(0x0BCA, 0x0001 | 6 << 2, 16 << 6 | 2), "line octant 6 x16");
        assert_eq!(blit_text(0x0100, 0, 0), "D lf=00 64x1024 asc", "0 is 64 words, 1024 rows");
    }

    /// The minterm one bit at a time: bit n of D is bit `a << 2 | b << 1 | c` of LF.
    fn reference(lf: u8, a: u16, b: u16, c: u16) -> u16 {
        (0..16).fold(0, |r, bit| {
            let (ab, bb, cb) = (a >> bit & 1, b >> bit & 1, c >> bit & 1);
            r | ((lf as u16) >> (ab << 2 | bb << 1 | cb) & 1) << bit
        })
    }

    #[test]
    fn the_minterm_is_the_truth_table_of_lf() {
        let values = [0x0000, 0xFFFF, 0xF0F0, 0xCCCC, 0xAAAA];
        for lf in 0..=255u8 {
            for a in values {
                for b in values {
                    for c in values {
                        assert_eq!(Blitter::minterm(lf, a, b, c), reference(lf, a, b, c), "LF {lf:02X}");
                    }
                }
            }
        }
        assert_eq!(Blitter::minterm(0xF0, 0x1234, 0, 0xFFFF), 0x1234, "$F0 copies A");
        assert_eq!(Blitter::minterm(0xCA, 0xFF00, 0x1234, 0xABCD), 0x12CD, "$CA: A ? B : C");
    }

    fn chip_with(at: usize, words: &[u16]) -> PagedMem {
        let mut chip = PagedMem::new(CHIP_RAM);
        poke(&mut chip, at, words);
        chip
    }

    fn poke(chip: &mut PagedMem, at: usize, words: &[u16]) {
        for (i, &w) in words.iter().enumerate() {
            set_be16(chip, at + 2 * i, w);
        }
    }

    fn peek(chip: &PagedMem, at: usize, n: usize) -> Vec<u16> {
        (0..n).map(|i| be16(chip, at + 2 * i)).collect()
    }

    /// Starts a blit and runs it to the end: the cycles it took.
    fn blit(b: &mut Blitter, chip: &mut PagedMem, bltsize: u16) -> usize {
        b.start(bltsize);
        b.starting = 0;
        for n in 1..=100_000 {
            assert!(b.busy);
            if b.cycle(chip) {
                assert!(!b.busy);
                return n;
            }
        }
        panic!("the blit never ended");
    }

    fn blitter(con0: u16, con1: u16) -> Blitter {
        Blitter { con0, con1, afwm: 0xFFFF, alwm: 0xFFFF, ..Blitter::new() }
    }

    #[test]
    fn a_copy_from_a_to_d_honours_the_modulos_and_takes_its_patterns_cycles() {
        // a 2 x 3 block from a 3-word-wide source into a 4-word-wide destination
        let src = [0x1111, 0x2222, 0xEEEE, 0x3333, 0x4444, 0xEEEE, 0x5555, 0x6666, 0xEEEE];
        let mut chip = chip_with(0x1000, &src);
        let mut b = blitter(USEA | USED | 0xF0, 0);
        (b.pt[0], b.pt[3]) = (0x1000, 0x2000);
        (b.modulo[0], b.modulo[3]) = (2, 4);
        let cycles = blit(&mut b, &mut chip, 3 << 6 | 2);
        assert_eq!(PATTERN[9], "AD");
        assert_eq!(cycles, 2 * 3 * 2 + 1, "two cycles a word, and the last D");
        let mut want = vec![0x1111, 0x2222, 0, 0, 0x3333, 0x4444, 0, 0, 0x5555, 0x6666, 0, 0];
        want.extend([0; 4]);
        assert_eq!(peek(&chip, 0x2000, 16), want);
        assert!(!b.zero);
        assert_eq!((b.pt[0], b.pt[3]), (0x1000 + 18, 0x2000 + 24), "past the last row's modulo");
    }

    #[test]
    fn ash_shifts_a_right_with_the_previous_words_bits_coming_in() {
        // two rows of two words, contiguous: the bits shifted out of a row's last word go into
        // the next row's first
        let mut chip = chip_with(0x1000, &[0x1234, 0x5678, 0x9ABC, 0xDEF0]);
        let mut b = blitter(4 << 12 | USEA | USED | 0xF0, 0);
        (b.pt[0], b.pt[3]) = (0x1000, 0x2000);
        blit(&mut b, &mut chip, 2 << 6 | 2);
        assert_eq!(peek(&chip, 0x2000, 4), [0x0123, 0x4567, 0x89AB, 0xCDEF]);
    }

    #[test]
    fn bsh_shifts_b_the_same_way() {
        let mut chip = chip_with(0x1000, &[0x1234, 0x5678, 0x9ABC, 0xDEF0]);
        let mut b = blitter(USEB | USED | 0xCC, 4 << 12); // D = B
        (b.pt[1], b.pt[3]) = (0x1000, 0x2000);
        let cycles = blit(&mut b, &mut chip, 2 << 6 | 2);
        assert_eq!(peek(&chip, 0x2000, 4), [0x0123, 0x4567, 0x89AB, 0xCDEF]);
        assert_eq!(cycles, 4 * 3 + 1, "B-D");
    }

    #[test]
    fn the_masks_apply_to_each_rows_first_and_last_words() {
        let mut chip = chip_with(0x1000, &[0xFFFF; 6]);
        let mut b = blitter(USEA | USED | 0xF0, 0);
        (b.afwm, b.alwm) = (0x0FFF, 0xFFF0);
        (b.pt[0], b.pt[3]) = (0x1000, 0x2000);
        blit(&mut b, &mut chip, 2 << 6 | 3);
        assert_eq!(peek(&chip, 0x2000, 6), [0x0FFF, 0xFFFF, 0xFFF0, 0x0FFF, 0xFFFF, 0xFFF0]);
        // one word wide: both masks
        let mut b = blitter(USEA | USED | 0xF0, 0);
        (b.afwm, b.alwm) = (0x0FFF, 0xFFF0);
        (b.pt[0], b.pt[3]) = (0x1000, 0x3000);
        blit(&mut b, &mut chip, 2 << 6 | 1);
        assert_eq!(peek(&chip, 0x3000, 2), [0x0FF0, 0x0FF0]);
    }

    #[test]
    fn descending_blits_go_backwards_shift_left_and_mask_the_first_and_last_words_processed() {
        // the same 2 x 2 block, its pointers at the last word
        let mut chip = chip_with(0x1000, &[0x1234, 0x5678, 0x9ABC, 0xDEF0]);
        let mut b = blitter(4 << 12 | USEA | USED | 0xF0, DESC);
        (b.pt[0], b.pt[3]) = (0x1006, 0x2006);
        blit(&mut b, &mut chip, 2 << 6 | 2);
        // DEF0 first (shifted left, nothing before it), then 9ABC with DEF0's high bits...
        assert_eq!(peek(&chip, 0x2000, 4), [0x2345, 0x6789, 0xABCD, 0xEF00]);
        assert_eq!((b.pt[0], b.pt[3]), (0x0FFE, 0x1FFE));
        // the masks: AFWM on the first word processed (the rightmost), ALWM on the last
        let mut chip = chip_with(0x1000, &[0xFFFF; 4]);
        let mut b = blitter(USEA | USED | 0xF0, DESC);
        (b.afwm, b.alwm) = (0xFFF0, 0x0FFF);
        (b.pt[0], b.pt[3], b.modulo[3]) = (0x1006, 0x200A, 4);
        blit(&mut b, &mut chip, 2 << 6 | 2);
        assert_eq!(peek(&chip, 0x2000, 8), [0x0FFF, 0xFFF0, 0, 0, 0x0FFF, 0xFFF0, 0, 0]);
    }

    #[test]
    fn bzero_says_whether_every_word_was_zero_even_without_d() {
        let mut chip = chip_with(0x1000, &[0x00F0, 0x0F00]);
        let mut b = blitter(USEA | USEB | 0xC0, 0); // A AND B, D off
        (b.pt[0], b.pt[1]) = (0x1000, 0x1002);
        blit(&mut b, &mut chip, 1 << 6 | 1);
        assert!(b.zero);
        let mut b = blitter(USEA | 0xF0, 0);
        b.pt[0] = 0x1000;
        blit(&mut b, &mut chip, 1 << 6 | 1);
        assert!(!b.zero);
        assert_eq!(peek(&chip, 0, 1), [0], "D off writes nothing");
        // a clear: only D, LF 0
        let mut b = blitter(USED, 0);
        b.pt[3] = 0x1000;
        assert_eq!(blit(&mut b, &mut chip, 1 << 6 | 2), 2 * 2 + 1);
        assert!(b.zero);
        assert_eq!(peek(&chip, 0x1000, 2), [0, 0]);
    }

    #[test]
    fn bltsize_zero_means_1024_rows_of_64_words() {
        let mut b = Blitter::new();
        b.start(0);
        assert_eq!((b.width, b.height), (64, 1024));
        b.start(3 << 6 | 5);
        assert_eq!((b.width, b.height), (5, 3));
    }

    /// Agnus with the blitter's DMA on and the beam at line 100, h $40.
    fn agnus() -> Agnus {
        let mut a = Agnus::new();
        a.write_dmacon(0x8000 | dmacon::DMAEN | dmacon::BLTEN);
        (a.v, a.h) = (100, 0x40);
        a
    }

    #[test]
    fn bbusy_reads_set_from_the_cck_after_bltsize_and_the_blit_ends_with_blit() {
        let mut a = agnus();
        let mut chip = PagedMem::new(CHIP_RAM);
        a.blitter.con0 = USEA | USED | 0xF0;
        (a.blitter.pt[0], a.blitter.pt[3]) = (0x2000, 0x1000);
        a.blitter.start(1 << 6 | 1);
        assert_eq!(a.dmaconr() & dmacon::BBUSY, 0, "not yet: the HRM's reason to test it twice");
        let mut e = Events::default();
        a.cck(false, 0, &mut chip, &mut e);
        assert_eq!(a.dmaconr() & dmacon::BBUSY, dmacon::BBUSY);
        assert_eq!(a.owner, Owner::Blitter, "the blit starts with BBUSY: A");
        let mut owners = vec![a.owner];
        while e.request & int::BLIT == 0 {
            e = Events::default();
            a.cck(false, 0, &mut chip, &mut e);
            owners.push(a.owner);
        }
        assert_eq!(owners, [Owner::Blitter, Owner::Free, Owner::Blitter], "A, the first D idle, the last D");
        assert_eq!(e.dma_write, Some((0x1000, 0)), "the D write, for write breakpoints");
        assert_eq!(a.dmaconr() & (dmacon::BBUSY | dmacon::BZERO), dmacon::BZERO);
    }

    #[test]
    fn the_blitter_waits_while_its_dma_is_off() {
        let mut a = agnus();
        let mut chip = PagedMem::new(CHIP_RAM);
        a.blitter.con0 = USED;
        a.blitter.start(1 << 6 | 1);
        a.write_dmacon(dmacon::BLTEN);
        for _ in 0..10 {
            a.cck(false, 0, &mut chip, &mut Events::default());
            assert_ne!(a.owner, Owner::Blitter);
        }
        assert!(a.blitter.busy);
    }

    /// Runs a long blit with the 68000 waiting for the bus throughout: the owners of the CCKs
    /// the blitter wanted (no refresh), until it ends.
    fn wanted_owners(nasty: bool) -> Vec<Owner> {
        let mut a = agnus();
        if nasty {
            a.write_dmacon(0x8000 | dmacon::BLTPRI);
        }
        let mut chip = PagedMem::new(CHIP_RAM);
        a.blitter.con0 = USEA | USEB | USEC | USED; // ABCD: no idle cycle but the first D
        a.blitter.start(10 << 6 | 20);
        a.blitter.starting = 0;
        let mut owners = vec![];
        while a.blitter.busy {
            let wanted = a.blitter.wants();
            a.cck(true, 0, &mut chip, &mut Events::default());
            if wanted && !REFRESH_SLOTS.contains(&a.h) {
                owners.push(a.owner);
                if a.owner == Owner::Blitter {
                    a.cpu_refused(); // as the bus does when the 68000 is told to wait
                }
            }
        }
        owners
    }

    #[test]
    fn without_bltpri_the_68000_gets_one_cck_after_the_blitter_has_taken_three() {
        let owners = wanted_owners(false);
        assert!(owners.len() > 100);
        // the 68000 asks from the start: three refusals, the first word's idle D (free, not
        // listed: the blitter does not want the bus), which restarts the count, three more, then
        // every fourth CCK is its own
        let first = owners.iter().position(|&o| o == Owner::Free).unwrap();
        assert_eq!(first, 6, "{owners:?}");
        for (i, o) in owners.iter().enumerate().skip(first) {
            let want = if (i - first) % 4 == 0 { Owner::Free } else { Owner::Blitter };
            assert_eq!(*o, want, "CCK {i}: {owners:?}");
        }
        let owners = wanted_owners(true);
        assert!(owners.iter().all(|&o| o == Owner::Blitter), "blitter nasty: none for the 68000");
    }

    #[test]
    fn idle_cycles_leave_the_bus_free_even_with_bltpri() {
        let mut a = agnus();
        a.write_dmacon(0x8000 | dmacon::BLTPRI);
        let mut chip = PagedMem::new(CHIP_RAM);
        a.blitter.con0 = USED; // D-: every other cycle idle
        a.blitter.start(1 << 6 | 4);
        let mut owners = vec![];
        while a.blitter.busy {
            a.cck(true, 0, &mut chip, &mut Events::default());
            owners.push(a.owner);
        }
        let b = Owner::Blitter;
        let f = Owner::Free;
        assert_eq!(owners, [f, f, b, f, b, f, b, f, b], "D idle, -, then D - per word, the last D");
    }

    #[test]
    fn a_bltcon0_write_during_a_blit_keeps_its_channels() {
        let mut chip = chip_with(0x1000, &[0x1234; 8]);
        let mut b = blitter(USEA | USEB | USEC | USED | 0xF0, 0);
        (b.pt[0], b.pt[3]) = (0x1000, 0x2000);
        b.start(1 << 6 | 4);
        b.starting = 0;
        for _ in 0..7 {
            assert!(!b.cycle(&mut chip));
        }
        b.con0 = USED; // a shorter pattern: the step is past its end
        let mut n = 7;
        while !b.cycle(&mut chip) {
            n += 1;
        }
        assert_eq!(n + 1, 4 * 4 + 1, "ABCD to the end");
    }

    /// A one-row fill of `word` through A (D = A), descending, with BLTCON1 `con1`.
    fn fill_one(con1: u16, word: u16) -> u16 {
        let mut chip = chip_with(0x1000, &[word]);
        let mut b = blitter(USEA | USED | 0xF0, DESC | con1);
        (b.pt[0], b.pt[3]) = (0x1000, 0x2000);
        blit(&mut b, &mut chip, 1 << 6 | 1);
        peek(&chip, 0x2000, 1)[0]
    }

    /// Bit `15 - col`: column 0 is a word's leftmost pixel.
    fn cols(range: std::ops::RangeInclusive<u16>) -> u16 {
        range.fold(0, |w, c| w | 0x8000 >> c)
    }

    #[test]
    fn inclusive_fill_keeps_both_edges_and_exclusive_fill_the_right_one() {
        let edges = cols(3..=3) | cols(9..=9);
        assert_eq!(fill_one(IFE, edges), cols(3..=9));
        assert_eq!(fill_one(EFE, edges), cols(4..=9));
        // the HRM's figure: 00100100 00011000
        assert_eq!(fill_one(IFE, 0x2418), 0x3C18);
        assert_eq!(fill_one(EFE, 0x2418), 0x1C08);
        // FCI: the row starts filled, from the right
        assert_eq!(fill_one(IFE | FCI, edges), cols(0..=3) | cols(9..=15));
        assert_eq!(fill_one(IFE | FCI, 0x2418), 0xE7FF);
        assert_eq!(fill_one(EFE | FCI, 0x2418), 0xE3F7);
        assert_eq!(fill_one(0, edges), edges, "no fill without IFE or EFE");
    }

    #[test]
    fn the_fill_carries_leftwards_across_a_rows_words_and_restarts_each_row() {
        // two rows of two words, descending from the last: row 0 has one edge in its right word,
        // so its carry leaves the row set; row 1 has none, and starts clear again
        let mut chip = chip_with(0x1000, &[0x0000, 0x0008, 0x0000, 0x0000]);
        let mut b = blitter(USEA | USED | 0xF0, DESC | IFE);
        (b.pt[0], b.pt[3]) = (0x1006, 0x2006);
        blit(&mut b, &mut chip, 2 << 6 | 2);
        assert_eq!(peek(&chip, 0x2000, 4), [0xFFFF, 0xFFF8, 0, 0]);
        assert!(!b.zero, "BZERO sees the filled D");
        // an edge in each word: the left word's edge closes the span the right one opened
        let mut chip = chip_with(0x1000, &[0x0800, 0x0008]);
        let mut b = blitter(USEA | USED | 0xF0, DESC | IFE);
        (b.pt[0], b.pt[3]) = (0x1002, 0x2002);
        blit(&mut b, &mut chip, 1 << 6 | 2);
        assert_eq!(peek(&chip, 0x2000, 2), [0x0FFF, 0xFFF8]);
        // FCI on every row
        let mut chip = chip_with(0x1000, &[0, 0, 0, 0]);
        let mut b = blitter(USEA | USED | 0xF0, DESC | IFE | FCI);
        (b.pt[0], b.pt[3]) = (0x1006, 0x2006);
        blit(&mut b, &mut chip, 2 << 6 | 2);
        assert_eq!(peek(&chip, 0x2000, 4), [0xFFFF; 4]);
    }

    /// The plane the lines are drawn in: 40 bytes (320 pixels) wide.
    const PLANE: usize = 0x4000;
    const ROW: i32 = 40;
    const ROWS: usize = 32;

    /// BLTCON1 bits 4-2 for octants 0-7, counterclockwise from east on the screen (octant 0 goes
    /// right and up, x-major): the HRM's Table 6-3 (its octants 2-7; 0 and 1 are the two codes
    /// the table leaves).
    const OCTANT_CODE: [u16; 8] = [0b110, 0b001, 0b011, 0b111, 0b101, 0b010, 0b000, 0b100];

    /// The octant of a line going (dx, dy), y down the screen.
    fn octant(dx: i32, dy: i32) -> usize {
        let (up, right, xmajor) = (dy < 0, dx > 0, dx.abs() >= dy.abs());
        match (up, right, xmajor) {
            (true, true, true) => 0,
            (true, true, false) => 1,
            (true, false, false) => 2,
            (true, false, true) => 3,
            (false, false, true) => 4,
            (false, false, false) => 5,
            (false, true, false) => 6,
            (false, true, true) => 7,
        }
    }

    /// The HRM's line setup from (x1, y1) to (x2, y2), texture `tex` from bit `bsh`, LF $4A.
    fn line(x1: i32, y1: i32, x2: i32, y2: i32, tex: u16, bsh: u16, sing: bool) -> (Blitter, u16) {
        let (dx, dy) = (x2 - x1, y2 - y1);
        let (major, minor) = (dx.abs().max(dy.abs()), dx.abs().min(dy.abs()));
        let term = 4 * minor - 2 * major;
        let mut con1 = bsh << 12 | OCTANT_CODE[octant(dx, dy)] << 2 | LINE;
        if term < 0 {
            con1 |= SIGN;
        }
        if sing {
            con1 |= SING;
        }
        let mut b = blitter(0x0B4A | ((x1 & 15) as u16) << 12, con1);
        let at = (PLANE as i32 + y1 * ROW + (x1 >> 4) * 2) as u32;
        b.write_pt(0, true, term as u16);
        (b.pt[2], b.pt[3]) = (at, at);
        (b.modulo[0], b.modulo[1], b.modulo[2], b.modulo[3]) =
            ((4 * (minor - major)) as i16, (4 * minor) as i16, ROW as i16, ROW as i16);
        (b.dat[0], b.dat[1]) = (0x8000, tex);
        (b, ((major + 1) as u16) << 6 | 2)
    }

    /// Bresenham, as the HRM's decision term runs: the line's pixels in order.
    fn bresenham(x1: i32, y1: i32, x2: i32, y2: i32) -> Vec<(i32, i32)> {
        let (dx, dy) = (x2 - x1, y2 - y1);
        let (sx, sy) = (dx.signum(), dy.signum());
        let xmajor = dx.abs() >= dy.abs();
        let (major, minor) = (dx.abs().max(dy.abs()), dx.abs().min(dy.abs()));
        let (mut x, mut y, mut d) = (x1, y1, 4 * minor - 2 * major);
        let mut out = vec![];
        for _ in 0..=major {
            out.push((x, y));
            let step_minor = d >= 0;
            d += if step_minor { 4 * (minor - major) } else { 4 * minor };
            if xmajor {
                x += sx;
                if step_minor {
                    y += sy;
                }
            } else {
                y += sy;
                if step_minor {
                    x += sx;
                }
            }
        }
        out
    }

    /// The plane with these pixels XORed in.
    fn plane_with(pixels: &[(i32, i32)]) -> Vec<u16> {
        let mut words = vec![0u16; ROWS * ROW as usize / 2];
        for &(x, y) in pixels {
            words[(y * ROW / 2 + x / 16) as usize] ^= 0x8000 >> (x & 15);
        }
        words
    }

    /// Draws the line into a cleared plane: the plane and the cycles it took.
    fn draw(x1: i32, y1: i32, x2: i32, y2: i32, tex: u16, bsh: u16, sing: bool) -> (Vec<u16>, usize) {
        let mut chip = PagedMem::new(CHIP_RAM);
        let (mut b, size) = line(x1, y1, x2, y2, tex, bsh, sing);
        let cycles = blit(&mut b, &mut chip, size);
        assert!(!b.zero);
        (peek(&chip, PLANE, ROWS * ROW as usize / 2), cycles)
    }

    #[test]
    fn line_mode_draws_bresenhams_pixels_in_every_octant() {
        let mut seen = [0; 8];
        for (major, minor) in [(9, 4), (6, 3), (8, 1), (5, 0)] {
            for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                for (dx, dy) in [(major * sx, minor * sy), (minor * sx, major * sy)] {
                    if dx == 0 || dy == 0 {
                        continue; // on an axis, between two octants
                    }
                    let (x2, y2) = (10 + dx, 10 + dy);
                    seen[octant(dx, dy)] += 1;
                    let (plane, cycles) = draw(10, 10, x2, y2, 0xFFFF, 0, false);
                    let want = plane_with(&bresenham(10, 10, x2, y2));
                    assert_eq!(plane, want, "(10, 10) to ({x2}, {y2}), octant {}", octant(dx, dy));
                    assert_eq!(cycles, 4 * (major as usize + 1), "C-D- a pixel");
                }
            }
        }
        assert!(seen.iter().all(|&n| n >= 3), "{seen:?}");
    }

    #[test]
    fn a_line_crosses_words_both_ways() {
        for (x1, x2) in [(12, 40), (40, 12)] {
            let (plane, _) = draw(x1, 3, x2, 9, 0xFFFF, 0, false);
            assert_eq!(plane, plane_with(&bresenham(x1, 3, x2, 9)));
        }
    }

    #[test]
    fn sing_draws_one_pixel_per_row_the_first() {
        let (plane, _) = draw(10, 10, 23, 14, 0xFFFF, 0, true);
        let pixels = bresenham(10, 10, 23, 14);
        let first: Vec<_> =
            pixels.iter().enumerate().filter(|(i, p)| *i == 0 || pixels[i - 1].1 != p.1).map(|(_, p)| *p).collect();
        assert_eq!(first.len(), 5, "one pixel on each of rows 10-14");
        assert_eq!(plane, plane_with(&first));
        // a y-major line has one pixel per row anyway
        let (plane, _) = draw(10, 10, 13, 20, 0xFFFF, 0, true);
        assert_eq!(plane, plane_with(&bresenham(10, 10, 13, 20)));
    }

    #[test]
    fn the_texture_starts_at_bit_bsh_and_its_zeros_leave_gaps() {
        // $FF0F from bit 11 down: pixels 0-3 bits 11-8 set, 4-7 bits 7-4 clear, 8-11 bits 3-0
        // set, 12-15 bits 15-12 (wrapped) set
        let (plane, _) = draw(4, 2, 19, 2, 0xFF0F, 11, false);
        let pixels = bresenham(4, 2, 19, 2);
        let drawn: Vec<_> = pixels.iter().enumerate().filter(|(i, _)| !(4..8).contains(i)).map(|(_, p)| *p).collect();
        assert_eq!(plane, plane_with(&drawn));
    }

    #[test]
    fn a_line_uses_the_bus_for_c_and_d_only() {
        let mut a = agnus();
        a.write_dmacon(0x8000 | dmacon::BLTPRI);
        let mut chip = PagedMem::new(CHIP_RAM);
        let (b, size) = line(10, 10, 12, 11, 0xFFFF, 0, false);
        a.blitter = b;
        a.blitter.start(size);
        let mut owners = vec![];
        let mut writes = 0;
        while a.blitter.busy {
            let mut e = Events::default();
            a.cck(true, 0, &mut chip, &mut e);
            owners.push(a.owner);
            writes += e.dma_write.is_some() as usize;
        }
        let (b, f) = (Owner::Blitter, Owner::Free);
        assert_eq!(owners, [b, f, b, f, b, f, b, f, b, f, b, f], "C-D- for each of 3 pixels");
        assert_eq!(writes, 3, "the D writes, for write breakpoints");
        assert_eq!(a.blitter.pt[3], a.blitter.pt[2], "D follows C");
    }

    #[test]
    fn a_bltcon1_write_during_a_blit_keeps_its_mode() {
        // LINE cleared at each step of a 3-pixel line: still a line, 12 cycles
        for at in 0..12 {
            let mut chip = PagedMem::new(CHIP_RAM);
            let (mut b, size) = line(10, 10, 12, 11, 0xFFFF, 0, false);
            b.start(size);
            b.starting = 0;
            let mut n = 0;
            loop {
                if n == at {
                    b.con1 &= !LINE;
                }
                n += 1;
                assert!(b.wants() || b.idle());
                if b.cycle(&mut chip) {
                    break;
                }
                assert!(n < 100, "the line never ended");
            }
            assert_eq!(n, 12, "LINE cleared at cycle {at}");
        }
        // LINE set at each cycle of an area blit (AD, 2 x 2 words, flush included): still 9
        for at in 0..9 {
            let mut chip = chip_with(0x1000, &[0x1234; 4]);
            let mut b = blitter(USEA | USED | 0xF0, 0);
            (b.pt[0], b.pt[3]) = (0x1000, 0x2000);
            b.start(2 << 6 | 2);
            b.starting = 0;
            let mut n = 0;
            loop {
                if n == at {
                    b.con1 |= LINE;
                }
                n += 1;
                assert!(b.wants() || b.idle());
                if b.cycle(&mut chip) {
                    break;
                }
                assert!(n < 100, "the area blit never ended");
            }
            assert_eq!(n, 9, "LINE set at cycle {at}");
            assert_eq!(peek(&chip, 0x2000, 4), [0x1234; 4]);
        }
    }

    #[test]
    fn save_and_restore_round_trip_mid_fill_and_mid_line() {
        let mut chip = chip_with(0x1000, &[0x0008; 8]);
        let mut b = blitter(USEA | USED | 0xF0, DESC | IFE | FCI);
        (b.pt[0], b.pt[3]) = (0x100E, 0x200E);
        b.start(2 << 6 | 4);
        b.starting = 0;
        for _ in 0..5 {
            b.cycle(&mut chip);
        }
        let (mut l, size) = line(10, 10, 23, 14, 0xF0F0, 3, true);
        l.start(size);
        l.starting = 0;
        for _ in 0..5 {
            l.cycle(&mut chip);
        }
        assert!(l.same_row);
        for b in [b, l] {
            let mut w = Writer::new();
            b.save(&mut w);
            let mut c = Blitter::new();
            let mut r = Reader::new(&w.buf);
            c.restore(&mut r);
            assert!(r.done());
            assert_eq!(c, b);
        }
    }

    #[test]
    fn save_and_restore_round_trip_mid_blit() {
        let mut chip = chip_with(0x1000, &[0x1234; 64]);
        let mut b = blitter(4 << 12 | USEA | USEB | USEC | USED | 0xCA, 3 << 12 | DESC);
        (b.pt, b.modulo, b.dat) = ([0x1040, 0x1080, 0x10C0, 0x2000], [2, -4, 6, 8], [1, 2, 3]);
        b.start(4 << 6 | 3);
        b.starting = 0;
        for _ in 0..13 {
            b.cycle(&mut chip);
        }
        let mut w = Writer::new();
        b.save(&mut w);
        let mut c = Blitter::new();
        let mut r = Reader::new(&w.buf);
        c.restore(&mut r);
        assert!(r.done());
        assert_eq!(c, b);
    }
}
