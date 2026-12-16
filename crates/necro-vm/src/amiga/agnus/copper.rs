//! The copper: Agnus's co-processor, which runs a list of two-word instructions in chip RAM in
//! step with the beam (HRM, "Coprocessor Hardware"). It reads one word per colour clock, on even
//! CCKs only, when no channel of higher priority (refresh, disk, audio, bitplanes, sprites) has
//! the slot.
//!
//! - MOVE (first word bit 0 = 0): writes the second word to the custom register `ir1 & $1FE`. A
//!   register below $40 always stops the copper; $40-$7E only with COPCON's danger bit (CDANG,
//!   OCS), otherwise the copper stops there too.
//! - WAIT (first word bit 0 = 1, second word bit 0 = 0): waits until the beam's position, masked
//!   by the second word, reaches the first word's (vertical first, then horizontal). The vertical
//!   comparison has 8 bits: line 256 compares as 0. With the blitter-finished-disable bit (BFD,
//!   second word bit 15) clear, the blitter must also be finished. "Finished" is `Blitter::busy`,
//!   which is set by the BLTSIZE write itself, while DMACONR's BBUSY reads set only `BBUSY_DELAY`
//!   CCKs later: the copper sees the blit start that much before the 68000 does. ESTIMATE: which
//!   moment the copper's test follows; unsettled (no program here waits for the blitter with the
//!   copper).
//! - SKIP (both bit 0s set): the same comparison; if it holds, the next instruction is skipped.
//!   It compares once, in the CCK of its second word, not from the second CCK after it as a WAIT
//!   does. ESTIMATE, unsettled: no program here uses SKIP.
//!
//! A WAIT compares from the second CCK after its second word, and after it matches the copper's
//! next fetch comes `COPPER_WAKE` CCKs later (0: in the CCK the WAIT matches, if it is the
//! copper's: a WAIT for h $50 fetches the MOVE at $50 and writes at $52). The copper's CCKs are
//! the even ones, but $E1 instead of $E0. ESTIMATE, matches vAmiga v6.0b2's DMA debugger, and
//! makes the HRM's `$FFDF,$FFFE` work: the WAIT after it, read at $DE and $E1 on line 255, first
//! compares on line 256.
//!
//! COPJMP1 and COPJMP2 restart it at COP1LC or COP2LC, and so does the start of every frame, at
//! COP1LC.

use super::super::custom;
use super::super::set_half;
use super::super::timing::{CHIP_MASK, COPPER_WAKE};
use crate::mem::be16;
use crate::{Component, PagedMem, Reader, Writer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopState {
    /// Its next CCK reads the instruction's first word.
    Fetch1,
    /// Its next CCK reads the second word and runs the instruction.
    Fetch2,
    /// A WAIT just read: it starts comparing in the next CCK.
    WaitRead,
    /// A WAIT: the beam has not reached the position.
    Waiting,
    /// A WAIT matched: CCKs left before it fetches again. Unreached while `COPPER_WAKE` is 0
    /// (apart from restoring an older snapshot); kept so the constant can be tuned again.
    Wake(u8),
    /// A MOVE to a register it may not write: nothing until a jump.
    Stopped,
}

impl CopState {
    fn code(self) -> u8 {
        match self {
            CopState::Fetch1 => 0,
            CopState::Fetch2 => 1,
            CopState::Waiting => 2,
            CopState::Wake(n) => 3 + n,
            CopState::WaitRead => 0xFE,
            CopState::Stopped => 0xFF,
        }
    }

    fn from_code(c: u8) -> CopState {
        match c {
            0 => CopState::Fetch1,
            1 => CopState::Fetch2,
            2 => CopState::Waiting,
            0xFE => CopState::WaitRead,
            0xFF => CopState::Stopped,
            n => CopState::Wake(n - 3),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copper {
    /// COP1LC and COP2LC.
    pub lc1: u32,
    pub lc2: u32,
    /// The address of the next word it reads.
    pub pc: u32,
    /// COPCON's CDANG: MOVEs may reach $40-$7E.
    pub danger: bool,
    /// The instruction's two words.
    pub ir1: u16,
    pub ir2: u16,
    pub state: CopState,
    /// A SKIP matched: the next instruction is skipped.
    pub skip: bool,
}

impl Default for Copper {
    fn default() -> Self {
        Copper::new()
    }
}

impl Copper {
    /// At power-on: stopped until a jump or the next frame.
    pub fn new() -> Copper {
        Copper { lc1: 0, lc2: 0, pc: 0, danger: false, ir1: 0, ir2: 0, state: CopState::Stopped, skip: false }
    }

    /// It wants the CCK at `h` for a fetch (Agnus checks COPEN and priority): the even CCKs but
    /// $E0, which is $E1 instead (ESTIMATE, matches vAmiga v6.0b2, whose DMA debugger shows a
    /// WAIT read at $DE and $E1 after a WAIT for $DE).
    pub fn wants(&self, h: u16) -> bool {
        let slot = if h >= 0xE0 { h == 0xE1 } else { h & 1 == 0 };
        slot && matches!(self.state, CopState::Fetch1 | CopState::Fetch2)
    }

    /// Once a CCK, before Agnus decides its owner, with the beam at (v, h): a waiting copper
    /// compares, and a woken one counts down to its next fetch. It runs whether or not COPEN is
    /// on: with the copper's DMA off a WAIT still matches and wakes it, and it fetches once COPEN
    /// is set again.
    pub fn step(&mut self, v: u16, h: u16, blitter_busy: bool) {
        match self.state {
            CopState::Waiting if Copper::matches(v, h, self.ir1, self.ir2, blitter_busy) => {
                self.state = if COPPER_WAKE == 0 { CopState::Fetch1 } else { CopState::Wake(COPPER_WAKE) };
            }
            CopState::WaitRead => self.state = CopState::Waiting,
            CopState::Wake(n) if n <= 1 => self.state = CopState::Fetch1,
            CopState::Wake(n) => self.state = CopState::Wake(n - 1),
            _ => {}
        }
    }

    /// Runs the copper's half of a CCK it owns, with the beam at (v, h): a fetch, and a MOVE's
    /// write as `Some((reg, value))`.
    pub fn cycle(&mut self, chip: &PagedMem, v: u16, h: u16, blitter_busy: bool) -> Option<(u16, u16)> {
        let word = be16(chip, (self.pc & CHIP_MASK) as usize);
        self.pc = self.pc.wrapping_add(2) & CHIP_MASK;
        match self.state {
            CopState::Fetch1 => {
                self.ir1 = word;
                self.state = CopState::Fetch2;
                None
            }
            CopState::Fetch2 => {
                self.ir2 = word;
                self.state = CopState::Fetch1;
                if std::mem::take(&mut self.skip) {
                    return None;
                }
                if self.ir1 & 1 == 0 {
                    let reg = self.ir1 & 0x1FE;
                    if reg < 0x40 || reg < 0x80 && !self.danger {
                        self.state = CopState::Stopped;
                        return None;
                    }
                    Some((reg, self.ir2))
                } else if self.ir2 & 1 == 0 {
                    self.state = CopState::WaitRead;
                    None
                } else {
                    self.skip = Copper::matches(v, h, self.ir1, self.ir2, blitter_busy);
                    None
                }
            }
            // Agnus only gives it the CCKs it wants
            _ => unreachable!("the copper ran while {:?}", self.state),
        }
    }

    /// The beam position matches a WAIT's (or SKIP's) masked position.
    pub fn matches(v: u16, h: u16, ir1: u16, ir2: u16, blitter_busy: bool) -> bool {
        let vm = 0x80 | (ir2 >> 8 & 0x7F);
        let hm = ir2 & 0xFE;
        let beam = (v & 0xFF & vm) << 8 | (h & hm);
        let pos = ((ir1 >> 8) & vm) << 8 | (ir1 & hm);
        beam >= pos && (ir2 & 0x8000 != 0 || !blitter_busy)
    }

    /// COPJMP1 or COPJMP2 (`which` 1 or 2), and COP1LC at every frame: restarts at that location.
    pub fn jump(&mut self, which: u8) {
        self.pc = if which == 2 { self.lc2 } else { self.lc1 };
        self.state = CopState::Fetch1;
        self.skip = false;
    }

    /// A write to COPxLCH (`low` false) or COPxLCL for location `which` (1 or 2).
    pub fn write_lc(&mut self, which: u8, low: bool, v: u16) {
        let lc = if which == 2 { &mut self.lc2 } else { &mut self.lc1 };
        *lc = set_half(*lc, low, v);
    }
}

/// An instruction as the copper lane names it: "MOVE COLOR00=0F00", "WAIT v=2C h=06",
/// "WAIT v=2C h=06 blitter" (BFD clear), "SKIP v=40 h=00". The masks follow as "mask v=.. h=.."
/// when they leave out a bit the position has.
pub fn copper_text(ir1: u16, ir2: u16) -> String {
    if ir1 & 1 == 0 {
        let reg = ir1 & 0x1FE;
        return match custom::reg(reg) {
            Some(r) => format!("MOVE {}={ir2:04X}", r.name),
            None => format!("MOVE {reg:03X}={ir2:04X}"),
        };
    }
    let op = if ir2 & 1 == 0 { "WAIT" } else { "SKIP" };
    let mut s = format!("{op} v={:02X} h={:02X}", ir1 >> 8, ir1 & 0xFE);
    let (vm, hm) = (0x80 | (ir2 >> 8 & 0x7F), ir2 & 0xFE);
    if ir1 >> 8 & !vm != 0 || ir1 & 0xFE & !hm != 0 {
        s += &format!(" mask v={vm:02X} h={hm:02X}");
    }
    if ir2 & 0x8000 == 0 {
        s += " blitter";
    }
    s
}

impl Component for Copper {
    fn save(&self, w: &mut Writer) {
        w.u32(self.lc1);
        w.u32(self.lc2);
        w.u32(self.pc);
        w.bool(self.danger);
        w.u16(self.ir1);
        w.u16(self.ir2);
        w.u8(self.state.code());
        w.bool(self.skip);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.lc1 = r.u32();
        self.lc2 = r.u32();
        self.pc = r.u32();
        self.danger = r.bool();
        self.ir1 = r.u16();
        self.ir2 = r.u16();
        self.state = CopState::from_code(r.u8());
        self.skip = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{dmacon, Agnus, Events};
    use super::*;
    use crate::amiga::timing::{CCKS_PER_LINE, CHIP_RAM};
    use crate::mem::set_be16;

    #[test]
    fn a_wait_compares_the_masked_beam_position_vertical_first() {
        // WAIT v=$2C h=$40 (first word $2C41), full masks (second word $FFFE)
        assert!(!Copper::matches(0x2B, 0xE0, 0x2C41, 0xFFFE, false));
        assert!(!Copper::matches(0x2C, 0x3E, 0x2C41, 0xFFFE, false));
        assert!(Copper::matches(0x2C, 0x40, 0x2C41, 0xFFFE, false));
        assert!(Copper::matches(0x2D, 0x00, 0x2C41, 0xFFFE, false));
        // the horizontal mask off: any h on line $2C
        assert!(Copper::matches(0x2C, 0x00, 0x2C41, 0xFF00, false));
        // BFD clear: the blitter must be finished too
        assert!(!Copper::matches(0x2D, 0x00, 0x2C41, 0x7FFE, true));
        assert!(Copper::matches(0x2D, 0x00, 0x2C41, 0xFFFE, true));
    }

    #[test]
    fn the_copper_lane_names_moves_waits_and_skips() {
        assert_eq!(copper_text(0x0180, 0x0F00), "MOVE COLOR00=0F00");
        assert_eq!(copper_text(0x2C07, 0xFFFE), "WAIT v=2C h=06");
        assert_eq!(copper_text(0x2C07, 0x7FFE), "WAIT v=2C h=06 blitter");
        assert_eq!(copper_text(0x4001, 0xFF01), "SKIP v=40 h=00");
        assert_eq!(copper_text(0x0F41, 0x8F00), "WAIT v=0F h=40 mask v=8F h=00", "every 16th line");
    }

    #[test]
    fn lines_past_255_compare_their_low_eight_bits() {
        assert!(!Copper::matches(0x100, 0x10, 0xFFDF, 0xFFFE, false), "line 256 reads as 0");
        assert!(Copper::matches(0xFF, 0xDE, 0xFFDF, 0xFFFE, false));
    }

    const LIST: u32 = 0x1000;
    const LIST2: u32 = 0x2000;

    /// Agnus with the copper's DMA on (bitplanes off), `list` at LIST and `list2` at LIST2 (COP1LC
    /// and COP2LC), the copper jumped to COP1LC and the beam about to start line `v`.
    fn agnus(list: &[u16], list2: &[u16], v: u16) -> (Agnus, PagedMem) {
        let mut chip = PagedMem::new(CHIP_RAM);
        for (base, words) in [(LIST, list), (LIST2, list2)] {
            for (i, &w) in words.iter().enumerate() {
                set_be16(&mut chip, base as usize + 2 * i, w);
            }
        }
        let mut a = Agnus::new();
        a.write_dmacon(0x8000 | dmacon::DMAEN | dmacon::COPEN);
        (a.copper.lc1, a.copper.lc2) = (LIST, LIST2);
        a.copper.jump(1);
        (a.v, a.h) = (v.wrapping_sub(1), CCKS_PER_LINE - 1);
        (a, chip)
    }

    /// Runs `n` CCKs: the copper's writes, each with the beam (v, h) of its CCK.
    fn run(a: &mut Agnus, chip: &mut PagedMem, n: usize) -> Vec<(u16, u16, u16, u16)> {
        let mut out = vec![];
        for _ in 0..n {
            let mut e = Events::default();
            a.cck(false, 0, chip, &mut e);
            if let Some((reg, value)) = e.copper_move {
                out.push((a.v, a.h, reg, value));
            }
        }
        out
    }

    const COLOR00: u16 = 0x180;

    #[test]
    fn a_list_moves_and_waits_for_the_beam() {
        let list = [COLOR00, 0x0F00, 0x2C07, 0xFFFE, COLOR00, 0x00F0, 0xFFFF, 0xFFFE];
        let (mut a, mut chip) = agnus(&list, &[], 0x2B);
        let writes = run(&mut a, &mut chip, 3 * CCKS_PER_LINE as usize);
        assert_eq!(writes.len(), 2, "{writes:X?}");
        assert_eq!((writes[0].0, writes[0].2, writes[0].3), (0x2B, COLOR00, 0x0F00));
        let (v, h, reg, value) = writes[1];
        assert_eq!((reg, value), (COLOR00, 0x00F0));
        assert_eq!(v, 0x2C);
        assert!(h >= 0x06 + COPPER_WAKE as u16, "written at h {h:02X}");
        assert_eq!(h, 0x08, "matched at $06, fetched at $06 and $08");
        assert_eq!(a.copper.state, CopState::Waiting, "$FFFF,$FFFE never comes");
        assert_eq!(a.slots.read8(0x2C * 227 + 0x06), super::super::Owner::Copper.code());
    }

    #[test]
    fn a_move_below_40_always_stops_the_copper() {
        let list = [0x03E, 0x1234, COLOR00, 0x0F00, 0xFFFF, 0xFFFE];
        for danger in [false, true] {
            let (mut a, mut chip) = agnus(&list, &[], 0x10);
            a.copper.danger = danger;
            assert_eq!(run(&mut a, &mut chip, 100), vec![], "danger {danger}");
            assert_eq!(a.copper.state, CopState::Stopped);
        }
    }

    #[test]
    fn a_move_to_40_needs_the_danger_bit() {
        let list = [0x040, 0x09F0, COLOR00, 0x0F00, 0xFFFF, 0xFFFE];
        let (mut a, mut chip) = agnus(&list, &[], 0x10);
        assert_eq!(run(&mut a, &mut chip, 100), vec![]);
        assert_eq!(a.copper.state, CopState::Stopped);
        let (mut a, mut chip) = agnus(&list, &[], 0x10);
        a.copper.danger = true;
        let writes: Vec<_> = run(&mut a, &mut chip, 100).iter().map(|w| (w.2, w.3)).collect();
        assert_eq!(writes, vec![(0x040, 0x09F0), (COLOR00, 0x0F00)]);
    }

    #[test]
    fn a_skip_that_matches_skips_the_following_move() {
        // SKIP line 0 (already reached), then two MOVEs
        let list = [0x0001, 0xFFFF, COLOR00, 0x0F00, 0x0182, 0x00F0, 0xFFFF, 0xFFFE];
        let (mut a, mut chip) = agnus(&list, &[], 0x10);
        let writes: Vec<_> = run(&mut a, &mut chip, 100).iter().map(|w| (w.2, w.3)).collect();
        assert_eq!(writes, vec![(0x182, 0x00F0)]);
        // SKIP line $FF, not reached: nothing skipped
        let list = [0xFF01, 0xFFFF, COLOR00, 0x0F00, 0x0182, 0x00F0, 0xFFFF, 0xFFFE];
        let (mut a, mut chip) = agnus(&list, &[], 0x10);
        assert_eq!(run(&mut a, &mut chip, 100).len(), 2);
    }

    #[test]
    fn copjmp2_restarts_at_cop2lc() {
        let (mut a, mut chip) = agnus(&[COLOR00, 0x0F00, 0xFFFF, 0xFFFE], &[0x0182, 0x0123, 0xFFFF, 0xFFFE], 0x10);
        run(&mut a, &mut chip, 20);
        a.copper.jump(2);
        assert_eq!(a.copper.pc, LIST2);
        let writes: Vec<_> = run(&mut a, &mut chip, 20).iter().map(|w| (w.2, w.3)).collect();
        assert_eq!(writes, vec![(0x182, 0x0123)]);
    }

    #[test]
    fn at_line_0_the_copper_restarts_at_cop1lc() {
        let (mut a, mut chip) = agnus(&[COLOR00, 0x0F00, 0xFFFF, 0xFFFE], &[], 312);
        a.copper.state = CopState::Stopped;
        let writes = run(&mut a, &mut chip, 2 * CCKS_PER_LINE as usize);
        assert_eq!(writes, vec![(0, 2, COLOR00, 0x0F00)], "fetched at h 0 and 2 of the new frame");
    }

    #[test]
    fn the_copper_waits_for_its_even_cck_and_without_copen_does_nothing() {
        let list = [COLOR00, 0x0F00, 0xFFFF, 0xFFFE];
        let (mut a, mut chip) = agnus(&list, &[], 0x10);
        a.write_dmacon(dmacon::COPEN);
        assert_eq!(run(&mut a, &mut chip, 100), vec![]);
        assert_eq!(a.copper.state, CopState::Fetch1);
        a.write_dmacon(0x8000 | dmacon::COPEN);
        let writes = run(&mut a, &mut chip, 4);
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].1 % 2, 0, "on an even CCK");
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut c = Copper::new();
        (c.lc1, c.lc2, c.pc, c.danger, c.ir1, c.ir2, c.skip) = (0x1000, 0x2000, 0x1234, true, 0x2C07, 0xFFFE, true);
        for state in [
            CopState::Fetch1,
            CopState::Fetch2,
            CopState::WaitRead,
            CopState::Waiting,
            CopState::Wake(2),
            CopState::Stopped,
        ] {
            c.state = state;
            let mut w = Writer::new();
            c.save(&mut w);
            let mut d = Copper::new();
            let mut r = Reader::new(&w.buf);
            d.restore(&mut r);
            assert!(r.done());
            assert_eq!(d, c);
        }
    }
}
