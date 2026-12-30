//! The memory card: SNK's NEO-IC8, 2 KB of battery-backed RAM on the lower half of the data bus, at every other
//! byte of $800000-$BFFFFF, over and over.
//!
//! The slot answers words and even bytes only (the wiki's Memory card page: its enable is the 68000's /UDS). The
//! upper half of a word reads $FF; ESTIMATE, as is an odd byte's $FF. Writes need both of the latch's locks off
//! and a card that isn't protected. The registers REG_CRDREGSEL chooses are not on this card: they read $FF.
//!
//! Inserting, removing and filling a card are inputs (`INPUT_CARD`, `INPUT_BYTES`), so a replay has them.

use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub const SIZE: usize = 0x800;
/// The input port of the slot: bit 0 a card is in, bit 1 it is write-protected.
pub const INPUT_CARD: u32 = 3;
/// The input ports that set the card's bytes: this one the first, a port each, since the timeline keeps one
/// input a port and cycle.
pub const INPUT_BYTES: u32 = 0x1000;

pub struct Card {
    pub mem: PagedMem,
    pub inserted: bool,
    pub protected: bool,
    /// `inserted` and `protected` as the timeline last had them.
    seen: (bool, bool),
}

impl Default for Card {
    fn default() -> Card {
        Card { mem: PagedMem::new(SIZE), inserted: false, protected: false, seen: (false, false) }
    }
}

impl Card {
    pub fn input(&mut self, port: u32, value: u32) {
        match port {
            INPUT_CARD => (self.inserted, self.protected) = (value & 1 != 0, value & 3 == 3),
            _ => {
                let at = port.wrapping_sub(INPUT_BYTES) as usize;
                if at < SIZE {
                    self.mem.write8(at, value as u8);
                }
            }
        }
    }

    /// Puts a card that went in or out on the `pad` lane (`input` has no trace).
    pub fn trace_inputs(&mut self, trace: &mut Trace, cycle: u64) {
        let now = (self.inserted, self.protected);
        if now != self.seen {
            self.seen = now;
            trace.point(Lane::Pad, cycle, "card", || {
                match now {
                    (true, false) => "the memory card goes in",
                    (true, true) => "a write-protected memory card goes in",
                    _ => "the memory card comes out",
                }
                .into()
            });
        }
    }

    /// REG_STATUS_B's bits 6-4: protected, then the two detect lines, low with a card in. ESTIMATE: the
    /// protection reads 1 without one.
    pub fn status(&self) -> u8 {
        if self.inserted {
            (self.protected as u8) << 6
        } else {
            0x70
        }
    }

    pub fn offset(addr: u32) -> usize {
        (addr >> 1) as usize & (SIZE - 1)
    }

    /// The word at `addr`; `memory` is the latch's choice of the card's memory.
    pub fn read(&self, addr: u32, memory: bool) -> u16 {
        if self.inserted && memory {
            0xFF00 | self.mem.read8(Card::offset(addr)) as u16
        } else {
            0xFFFF
        }
    }
}

impl Component for Card {
    /// The memory is kept as pages: it is not here.
    fn save(&self, w: &mut Writer) {
        w.bool(self.inserted);
        w.bool(self.protected);
        w.bool(self.seen.0);
        w.bool(self.seen.1);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.inserted = r.bool();
        self.protected = r.bool();
        self.seen = (r.bool(), r.bool());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_answers_on_the_low_byte() {
        let mut c = Card::default();
        assert_eq!((c.status(), c.read(0x80_0000, true)), (0x70, 0xFFFF));
        c.input(INPUT_BYTES + 5, 0x42);
        c.input(INPUT_CARD, 1);
        assert_eq!((c.status(), c.read(0x80_000A, true)), (0, 0xFF42));
        assert_eq!(c.read(0xBF_F00A, true), 0xFF42, "it repeats");
        assert_eq!(c.read(0x80_000A, false), 0xFFFF, "no registers");
        c.input(INPUT_CARD, 3);
        assert_eq!(c.status(), 0x40);
        c.input(INPUT_CARD, 2);
        assert!(!c.inserted && !c.protected);
    }

    #[test]
    fn going_in_and_out_is_on_the_timeline_once() {
        let (mut c, mut t) = (Card::default(), Trace::on());
        for (cycle, v) in [(0, 0), (1, 1), (2, 1), (3, 0), (4, 3)] {
            c.input(INPUT_CARD, v);
            c.trace_inputs(&mut t, cycle);
        }
        let got: Vec<_> = t.points.iter().map(|p| (p.cycle, p.kind)).collect();
        assert_eq!(got, [(1, "card"), (3, "card"), (4, "card")]);
    }
}
