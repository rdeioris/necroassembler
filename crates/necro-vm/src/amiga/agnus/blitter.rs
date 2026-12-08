//! The blitter in area mode (HRM, "Blitter Hardware"): it combines up to three sources, A, B and
//! C, into a destination D, a rectangle of `width` words by `height` rows, one word at a time.
//!
//! - BLTCON0: ASH (bits 15-12, A's shift), USEA, USEB, USEC, USED (bits 11-8, the channels) and
//!   LF (bits 7-0, the minterm: bit `a << 2 | b << 1 | c` of LF is D for those bits of A, B, C).
//! - BLTCON1: BSH (bits 15-12, B's shift), DESC (bit 1: descending). Fill and line mode are the
//!   next task's.
//! - A's first word of each row is ANDed with BLTAFWM, its last with BLTALWM (both when the blit
//!   is one word wide), before the shift.
//! - A and B are shifted right by ASH and BSH (left when descending); the bits shifted out of a
//!   word go into the next one, also from the end of one row into the start of the next, which
//!   is why shifted blits use one more word and mask it with BLTALWM.
//! - A disabled source gives its BLTxDAT; an enabled one loads BLTxDAT from chip RAM. At the end
//!   of each row every enabled channel's pointer gets its modulo (subtracted when descending).
//! - BZERO (DMACONR bit 13) stays set while every word of D is zero, even with D disabled.
//!
//! Each word takes the cycles of its channel combination (`PATTERN`). D's cycle writes the result
//! of the word before, so the first word's D is idle and one more D cycle follows the last word.
//! The channel set is latched when the blit starts: a BLTCON0 write during a blit changes LF and
//! ASH but not the pattern. The blitter wants the CCKs of its channel cycles; it takes any the
//! fixed slots, the bitplanes, the sprites and the copper leave (Agnus decides). Its idle cycles
//! ('-', and a D with nothing to write) pass without the bus, free for the 68000 and the other
//! DMA even with BLTPRI set. It finishes by requesting the BLIT interrupt. BBUSY (DMACONR bit 14)
//! reads set from `BBUSY_DELAY` CCKs after BLTSIZE is written; the blit starts with it.

use super::super::timing::BBUSY_DELAY;
use super::super::{be16, set_be16};
use crate::{Component, PagedMem, Reader, Writer};

/// Each channel combination's cycles per word (BLTCON0 bits 11-8 = USEA..USED), as the HRM's
/// "Typical blitter cycle sequence" table gives them; '-' is a cycle with no channel. D's cycle
/// writes the previous word's result, so the first pass's D is idle and one more D follows the
/// last word. ESTIMATE where vAmiga differs (Task 24).
pub const PATTERN: [&str; 16] =
    ["--", "D-", "C-", "C-D", "B-", "B-D", "BC-", "BC-D", "A-", "AD", "AC", "ACD", "AB-", "ABD", "ABC", "ABCD"];

/// BLTCON0's channel enables.
pub const USEA: u16 = 1 << 11;
pub const USEB: u16 = 1 << 10;
pub const USEC: u16 = 1 << 9;
pub const USED: u16 = 1 << 8;
/// BLTCON1's descending mode.
pub const DESC: u16 = 1 << 1;

/// A blitter pointer: 512 KB of chip RAM, word-aligned.
const PT_MASK: u32 = 0x7_FFFE;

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
                    b'A' | b'B' | b'C' => true,
                    b'D' => self.d_pending,
                    _ => false,
                })
    }

    /// Its next cycle needs no bus: Agnus runs it without giving it the CCK.
    ///
    /// ESTIMATE: idle cycles do not hold the bus. The D phase that follows from it (a D-only
    /// clear with BLTPRI set leaves the 68000 about 4 DMACONR polls, because its D cycles settle
    /// on even CCKs) is to be checked against vAmiga in Task 24.
    pub fn idle(&self) -> bool {
        self.bbusy() && !self.wants()
    }

    fn pattern(&self) -> &'static [u8] {
        PATTERN[self.chans as usize].as_bytes()
    }

    fn uses(&self, channel: u16) -> bool {
        (self.chans as u16) << 8 & channel != 0
    }

    fn descending(&self) -> bool {
        self.con1 & DESC != 0
    }

    /// Moves pointer `i` by `by` bytes (backwards when descending).
    fn advance(&mut self, i: usize, by: i32) {
        let by = if self.descending() { -by } else { by };
        self.pt[i] = (self.pt[i] as i32).wrapping_add(by) as u32 & PT_MASK;
    }

    /// Channel `i` (A, B or C) reads its next word into BLTxDAT.
    fn read(&mut self, chip: &PagedMem, i: usize) {
        self.dat[i] = be16(chip, (self.pt[i] & PT_MASK) as usize);
        self.advance(i, 2);
    }

    /// D writes the pending word: its address and value into `wrote`.
    fn write_d(&mut self, chip: &mut PagedMem, wrote: &mut Option<(u32, u16)>) {
        let at = self.pt[3] & PT_MASK;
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
        let d = Blitter::minterm(self.con0 as u8, a_shifted, b_shifted, self.dat[2]);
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
        *pt = if low { *pt & 0xFFFF_0000 | v as u32 } else { *pt & 0xFFFF | (v as u32) << 16 } & PT_MASK;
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
        for b in [self.busy, self.zero, self.flush, self.d_pending, self.d_row_end] {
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
        for b in [&mut self.busy, &mut self.zero, &mut self.flush, &mut self.d_pending, &mut self.d_row_end] {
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
        a.cck(false, &mut chip, &mut e);
        assert_eq!(a.dmaconr() & dmacon::BBUSY, dmacon::BBUSY);
        assert_eq!(a.owner, Owner::Blitter, "the blit starts with BBUSY: A");
        let mut owners = vec![a.owner];
        while e.request & int::BLIT == 0 {
            e = Events::default();
            a.cck(false, &mut chip, &mut e);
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
            a.cck(false, &mut chip, &mut Events::default());
            assert_ne!(a.owner, Owner::Blitter);
        }
        assert!(a.blitter.busy);
    }

    /// Runs a long blit with the 68000 waiting for the bus throughout: the owners of the even
    /// CCKs the blitter wanted (no refresh), until it ends.
    fn even_owners(nasty: bool) -> Vec<Owner> {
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
            a.cck(true, &mut chip, &mut Events::default());
            if wanted && a.h & 1 == 0 && !REFRESH_SLOTS.contains(&a.h) {
                owners.push(a.owner);
                if a.owner == Owner::Blitter {
                    a.cpu_refused(); // as the bus does when the 68000 is told to wait
                }
            }
        }
        owners
    }

    #[test]
    fn without_bltpri_the_68000_gets_one_even_cck_after_the_blitter_has_taken_three() {
        let owners = even_owners(false);
        assert!(owners.len() > 100);
        // the first word's idle D is a free even CCK the 68000 takes, so the count restarts there:
        // from the first CCK left to the 68000 on, every fourth
        let first = owners.iter().position(|&o| o == Owner::Free).unwrap();
        assert_eq!(first, 4, "one refusal, the free idle D, then three: {owners:?}");
        for (i, o) in owners.iter().enumerate().skip(first) {
            let want = if (i - first) % 4 == 0 { Owner::Free } else { Owner::Blitter };
            assert_eq!(*o, want, "even CCK {i}");
        }
        let owners = even_owners(true);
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
            a.cck(true, &mut chip, &mut Events::default());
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
