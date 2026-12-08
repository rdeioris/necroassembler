//! Paula's interrupt controller. Fourteen sources set bits in INTREQ; INTENA enables them, and
//! INTEN (bit 14) is the master switch. The 68000's three IPL lines carry the highest level of
//! any source that is requested and enabled:
//!
//! - level 1: TBE, DSKBLK, SOFT
//! - level 2: PORTS (CIA-A's /IRQ)
//! - level 3: COPER, VERTB, BLIT
//! - level 4: AUD0-AUD3
//! - level 5: RBF, DSKSYN
//! - level 6: EXTER (CIA-B's /IRQ)
//!
//! INTENA and INTREQ are written with the set/clear convention: bit 15 set sets the other bits
//! given, bit 15 clear clears them. The CIAs' lines are level-triggered: while one is low, its
//! INTREQ bit is set again on every tick, so clearing it in INTREQ does not stick until the CIA
//! has been serviced. The level reaches the 68000 `IPL_DELAY` ticks after it changes.

use super::timing::IPL_DELAY;
use crate::{Component, Reader, Writer};

/// The INTREQ/INTENA bits.
pub mod int {
    pub const TBE: u16 = 1 << 0;
    pub const DSKBLK: u16 = 1 << 1;
    pub const SOFT: u16 = 1 << 2;
    pub const PORTS: u16 = 1 << 3;
    pub const COPER: u16 = 1 << 4;
    pub const VERTB: u16 = 1 << 5;
    pub const BLIT: u16 = 1 << 6;
    pub const AUD0: u16 = 1 << 7;
    pub const RBF: u16 = 1 << 11;
    pub const DSKSYN: u16 = 1 << 12;
    pub const EXTER: u16 = 1 << 13;
    /// The master enable, in INTENA only.
    pub const INTEN: u16 = 1 << 14;
    /// The sources' names by bit number.
    pub const NAMES: [&str; 14] = [
        "TBE", "DSKBLK", "SOFT", "PORTS", "COPER", "VERTB", "BLIT", "AUD0", "AUD1", "AUD2", "AUD3", "RBF", "DSKSYN",
        "EXTER",
    ];
}

/// The level each source (by bit number) interrupts at.
const LEVELS: [u8; 14] = [1, 1, 1, 2, 3, 3, 3, 4, 4, 4, 4, 5, 5, 6];

/// The source bits: INTREQ has no bit 14.
const SOURCES: u16 = 0x3FFF;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paula {
    /// INTENA, with INTEN in bit 14.
    pub intena: u16,
    /// INTREQ.
    pub intreq: u16,
    /// The level the 68000 sees on IPL.
    ipl_seen: u8,
    /// Ticks the level has differed from `ipl_seen`.
    ipl_delay: u8,
}

/// `old` with `v` written the set/clear way.
fn set_clear(old: u16, v: u16, mask: u16) -> u16 {
    if v & 0x8000 != 0 {
        old | v & mask
    } else {
        old & !(v & mask)
    }
}

impl Paula {
    pub fn new() -> Paula {
        Paula::default()
    }

    /// An INTENA write: bit 15 set -> enable the other bits given, clear -> disable them.
    pub fn write_intena(&mut self, v: u16) {
        self.intena = set_clear(self.intena, v, SOURCES | int::INTEN);
    }

    /// An INTREQ write: bit 15 set -> request the other bits given, clear -> clear them.
    pub fn write_intreq(&mut self, v: u16) {
        self.intreq = set_clear(self.intreq, v, SOURCES);
    }

    /// Raises sources (from the chipset).
    pub fn request(&mut self, bits: u16) {
        self.intreq |= bits & SOURCES;
    }

    /// The level the requested and enabled sources give now (0 if INTEN is off).
    pub fn level(&self) -> u8 {
        if self.intena & int::INTEN == 0 {
            return 0;
        }
        let live = self.intreq & self.intena & SOURCES;
        (0..14).filter(|i| live >> i & 1 != 0).map(|i| LEVELS[i]).max().unwrap_or(0)
    }

    /// Once per tick: the CIA lines (CIA-A to PORTS, CIA-B to EXTER) are level-triggered, then
    /// the level on IPL follows `level()` after `IPL_DELAY` ticks.
    pub fn tick(&mut self, ports: bool, exter: bool) {
        if ports {
            self.request(int::PORTS);
        }
        if exter {
            self.request(int::EXTER);
        }
        let level = self.level();
        if level == self.ipl_seen {
            self.ipl_delay = 0;
        } else {
            self.ipl_delay += 1;
            if self.ipl_delay >= IPL_DELAY {
                self.ipl_seen = level;
                self.ipl_delay = 0;
            }
        }
    }

    /// The level on the 68000's IPL lines.
    pub fn ipl(&self) -> u8 {
        self.ipl_seen
    }
}

impl Component for Paula {
    fn save(&self, w: &mut Writer) {
        w.u16(self.intena);
        w.u16(self.intreq);
        w.u8(self.ipl_seen);
        w.u8(self.ipl_delay);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.intena = r.u16();
        self.intreq = r.u16();
        self.ipl_seen = r.u8();
        self.ipl_delay = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> Paula {
        let mut p = Paula::new();
        p.write_intena(0xC000 | 0x3FFF);
        p
    }

    #[test]
    fn each_source_alone_gives_its_level() {
        for (i, want) in LEVELS.iter().enumerate() {
            let mut p = enabled();
            p.write_intreq(0x8000 | 1 << i);
            assert_eq!(p.level(), *want, "{}", int::NAMES[i]);
        }
        let mut p = enabled();
        p.write_intreq(0x8000 | int::TBE | int::EXTER);
        assert_eq!(p.level(), 6);
    }

    #[test]
    fn nothing_without_inten_or_the_sources_enable() {
        let mut p = Paula::new();
        p.write_intreq(0x8000 | int::VERTB);
        p.write_intena(0x8000 | int::VERTB);
        assert_eq!(p.level(), 0, "INTEN off");
        p.write_intena(0x8000 | int::INTEN);
        assert_eq!(p.level(), 3);
        p.write_intena(int::VERTB);
        assert_eq!(p.level(), 0, "VERTB disabled");
        assert_eq!(p.intena, int::INTEN);
    }

    #[test]
    fn intreq_sets_and_clears_with_bit_15() {
        let mut p = Paula::new();
        p.write_intreq(0x8020);
        assert_eq!(p.intreq, int::VERTB);
        p.write_intreq(0x0020);
        assert_eq!(p.intreq, 0);
        p.write_intreq(0xFFFF);
        assert_eq!(p.intreq, 0x3FFF, "there is no bit 14");
    }

    #[test]
    fn ipl_follows_the_level_after_the_delay() {
        let mut p = enabled();
        p.write_intreq(0x8000 | int::COPER);
        for _ in 0..IPL_DELAY - 1 {
            p.tick(false, false);
            assert_eq!(p.ipl(), 0);
        }
        p.tick(false, false);
        assert_eq!(p.ipl(), 3);
        p.write_intreq(int::COPER);
        for _ in 0..IPL_DELAY - 1 {
            p.tick(false, false);
            assert_eq!(p.ipl(), 3);
        }
        p.tick(false, false);
        assert_eq!(p.ipl(), 0);
    }

    #[test]
    fn the_cia_lines_are_level_triggered() {
        let mut p = enabled();
        p.tick(true, false);
        assert_eq!(p.intreq, int::PORTS);
        p.write_intreq(int::PORTS);
        assert_eq!(p.intreq, 0);
        p.tick(true, false);
        assert_eq!(p.intreq, int::PORTS, "the line is still low");
        p.tick(false, false);
        p.write_intreq(int::PORTS);
        p.tick(false, false);
        assert_eq!(p.intreq, 0, "the line is released");
        p.tick(false, true);
        assert_eq!(p.intreq, int::EXTER);
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut p = enabled();
        p.write_intreq(0x8000 | int::BLIT);
        p.tick(false, false);
        let mut w = Writer::new();
        p.save(&mut w);
        let mut q = Paula::new();
        let mut r = Reader::new(&w.buf);
        q.restore(&mut r);
        assert!(r.done());
        assert_eq!(p, q);
    }
}
