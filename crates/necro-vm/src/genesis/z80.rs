//! The Z80's side of the bus: a stub with its 8 KB of RAM, the bus request, the reset line and the
//! bank register. The Z80 itself does not run.
//!
//! The 68000 sees the Z80's space at $A00000-$A0FFFF only while it holds the Z80's bus. It asks
//! for it by writing 1 to bit 8 of $A11100 and reads bit 8 back as 0 once it is granted; it holds
//! the Z80 in reset by writing 0 to bit 8 of $A11200 and releases it with 1. A Z80 held in reset
//! has let go of the bus, so the 68000 may use the space then too.
//!
//! The Z80 sees the cartridge through a 32 KB window at $8000-$FFFF. Which 32 KB is chosen by the
//! 9-bit bank register at $6000: each write shifts its bit 0 in from the top, so nine writes load
//! it, lowest address bit first.

use crate::{Component, PagedMem, Reader, Writer};

/// Size of the Z80's RAM.
pub const RAM_SIZE: usize = 8 * 1024;

pub struct Z80 {
    /// The Z80's 8 KB of RAM, in address order.
    pub ram: PagedMem,
    /// The 68000 asked for the Z80's bus ($A11100 bit 8 written 1).
    pub busreq: bool,
    /// The Z80 is held in reset ($A11200 bit 8 written 0). True at power on.
    pub reset: bool,
    /// The 9-bit bank register ($A06000), shifted in one bit per write.
    pub bank: u16,
    /// The bus is granted: requested while the Z80 was out of reset, and not returned since.
    pub granted: bool,
}

impl Default for Z80 {
    fn default() -> Z80 {
        Z80 { ram: PagedMem::new(RAM_SIZE), busreq: false, reset: true, bank: 0, granted: false }
    }
}

impl Z80 {
    /// The 68000 may use the Z80's space: it holds the bus (or the Z80 is in reset).
    pub fn bus_held_by_68k(&self) -> bool {
        self.busreq || self.reset
    }

    /// $A11100 as a word: bit 8 reads 0 once the bus is granted, 1 otherwise. A Z80 held in reset
    /// doesn't grant it: the bit reads 1 until the reset is released (BlastEm 1.0 and MAME 0.276
    /// agree); once granted, holding the Z80 in reset again doesn't take the grant back (BlastEm
    /// 1.0; tests/vm/genesis/z80_bus.s). The grant takes `timing::BUSREQ_GRANT_CLOCKS`, none
    /// here, so a request is granted at once.
    pub fn read_busreq(&self) -> u16 {
        if self.granted {
            0
        } else {
            0x0100
        }
    }

    /// A word written to $A11100: bit 8 requests (1) or returns (0) the bus.
    pub fn write_busreq(&mut self, v: u16) {
        self.busreq = v & 0x0100 != 0;
        self.granted = self.busreq && (self.granted || !self.reset);
    }

    /// $A11200 as a word: bit 8 is 1 while the Z80 is running, 0 in reset. UNVERIFIED: the
    /// hardware's read-back of this register is not documented.
    pub fn read_reset(&self) -> u16 {
        if self.reset {
            0
        } else {
            0x0100
        }
    }

    /// A word written to $A11200: bit 8 releases (1) or holds (0) the reset line. Returns true
    /// when this released the Z80 from reset.
    pub fn write_reset(&mut self, v: u16) -> bool {
        let was = self.reset;
        self.reset = v & 0x0100 == 0;
        self.granted |= self.busreq && !self.reset;
        was && !self.reset
    }

    /// A write to the bank register: bit 0 enters at the top of the nine bits.
    pub fn write_bank(&mut self, v: u8) {
        self.bank = (self.bank >> 1 | (v as u16 & 1) << 8) & 0x1FF;
    }

    /// The 68000 address the Z80's $8000 window starts at.
    pub fn bank_address(&self) -> u32 {
        (self.bank as u32) << 15
    }
}

impl Component for Z80 {
    /// The RAM is kept as pages: it is not here.
    fn save(&self, w: &mut Writer) {
        w.bool(self.busreq);
        w.bool(self.reset);
        w.u16(self.bank);
        w.bool(self.granted);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.busreq = r.bool();
        self.reset = r.bool();
        self.bank = r.u16();
        self.granted = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_68000_gets_the_z80s_bus_when_it_asks() {
        let mut z = Z80::default();
        assert!(z.reset && !z.busreq);
        z.write_busreq(0x0100);
        assert_eq!(z.read_busreq() & 0x0100, 0x0100, "held in reset: not granted");
        z.write_reset(0x0100);
        assert_eq!(z.read_busreq() & 0x0100, 0, "granted: bit 8 reads 0");
        z.write_reset(0x0000);
        assert_eq!(z.read_busreq() & 0x0100, 0, "reset again: still granted");
        z.write_busreq(0x0000);
        assert_eq!(z.read_busreq() & 0x0100, 0x0100, "released");
    }

    #[test]
    fn the_space_is_the_68000s_while_it_holds_the_bus_or_the_z80_is_in_reset() {
        let mut z = Z80::default();
        assert!(z.bus_held_by_68k(), "in reset at power on");
        assert!(z.write_reset(0x0100), "released");
        assert!(!z.write_reset(0x0100), "already running");
        assert!(!z.bus_held_by_68k());
        z.write_busreq(0x0100);
        assert!(z.bus_held_by_68k());
        z.write_busreq(0);
        assert!(!z.write_reset(0));
        assert!(z.bus_held_by_68k());
    }

    #[test]
    fn the_bank_register_shifts_in_from_the_top() {
        let mut z = Z80::default();
        // 1F8000h >> 15 = 3Fh = 0 0011 1111, lowest bit first
        for b in [1, 1, 1, 1, 1, 1, 0, 0, 0] {
            z.write_bank(b);
        }
        assert_eq!(z.bank, 0x3F);
        assert_eq!(z.bank_address(), 0x1F_8000);
        z.write_bank(0xFE); // only bit 0 counts
        assert_eq!(z.bank, 0x1F);
    }

    #[test]
    fn save_and_restore() {
        let a = Z80 { busreq: true, reset: false, bank: 0x123, granted: true, ..Z80::default() };
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Z80::default();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!((b.busreq, b.reset, b.bank), (true, false, 0x123));
    }
}
