//! The Z80's side of the machine: its 8 KB of RAM, the bus request, the reset line, the bank
//! register, and the Z80 itself (`crate::z80`), clocked from the master clock.
//!
//! The 68000 sees the Z80's space at $A00000-$A0FFFF only while it holds the Z80's bus. It asks
//! for it by writing 1 to bit 8 of $A11100 and reads bit 8 back as 0 once it is granted; it holds
//! the Z80 in reset by writing 0 to bit 8 of $A11200 and releases it with 1. A Z80 held in reset
//! has let go of the bus, so the 68000 may use the space then too.
//!
//! The grant follows from the Z80: it is given when the Z80, asked for its bus, stops before its
//! next memory or I/O cycle (the core reports `BusStopped`), and latched: holding the Z80 in reset
//! afterwards doesn't take it back, returning the bus does. A Z80 held in reset doesn't run, so it
//! doesn't grant a request made then until it is released (BlastEm 1.0 and MAME 0.276 agree);
//! released, it starts at $0000 and grants at its first fetch.
//!
//! The Z80 runs at master / 15: each 68000 clock adds 7 master clocks to `mclk`, and each 15 of
//! them is a T-state. Asserting reset resets the core and holds it.
//!
//! The Z80 sees the cartridge through a 32 KB window at $8000-$FFFF (`z80bus.rs`). Which 32 KB is
//! chosen by the 9-bit bank register at $6000: each write shifts its bit 0 in from the top, so nine
//! writes load it, lowest address bit first. An access through the window, or to the VDP's ports
//! at $7F00-$7F1F (`vdp_port`), takes the 68000's bus: it waits for the 68000 to end the bus cycle
//! it is in (`BankAccess::Waiting`), then holds the bus for `timing::Z80_BANK_WAIT` wait states
//! (`Holding`), and keeps the 68000 off it for `timing::M68K_BANK_STALL` clocks from the take and
//! at least until the access ends (`stall`).

use super::timing::{M68K_BANK_STALL, MCLK_PER_Z80, Z80_BANK_WAIT};
use crate::z80::Z80 as Core;
use crate::{Component, PagedMem, Reader, Writer};

/// Size of the Z80's RAM.
pub const RAM_SIZE: usize = 8 * 1024;

/// Where an access to the 68000's bus (through the bank window or to the VDP's ports) is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankAccess {
    /// None in progress.
    Idle,
    /// Waiting for the 68000 to end the bus cycle it is in.
    Waiting,
    /// The Z80 has the 68000's bus; the wait states left before the access is made.
    Holding(u8),
}

pub struct Z80 {
    /// The Z80's 8 KB of RAM, in address order.
    pub ram: PagedMem,
    /// The 68000 asked for the Z80's bus ($A11100 bit 8 written 1).
    pub busreq: bool,
    /// The Z80 is held in reset ($A11200 bit 8 written 0). True at power on.
    pub reset: bool,
    /// The 9-bit bank register ($A06000), shifted in one bit per write.
    pub bank: u16,
    /// The bus is granted: the Z80 stopped for the request, which hasn't been withdrawn since.
    pub granted: bool,
    /// The Z80 itself.
    pub core: Core,
    /// Master clocks not yet making a T-state (0-14).
    pub mclk: u8,
    /// The access to the 68000's bus in progress: through the bank window, or to the VDP's ports
    /// at $7F00 (`vdp_port`), which take the 68000's bus the same way.
    pub bank_access: BankAccess,
    /// The access in `bank_access` is to the VDP's ports at $7F00-$7F1F, not through the bank
    /// window.
    pub vdp_port: bool,
    /// 68000 clocks the 68000 is still kept off its bus by the last bank window or VDP port access.
    pub stall: u8,
    /// The cycle the instruction on the `Z80` lane began on: the key of its run.
    pub run_start: u64,
}

impl Default for Z80 {
    fn default() -> Z80 {
        Z80 {
            ram: PagedMem::new(RAM_SIZE),
            busreq: false,
            reset: true,
            bank: 0,
            granted: false,
            core: Core::new(),
            mclk: 0,
            bank_access: BankAccess::Idle,
            vdp_port: false,
            stall: 0,
            run_start: 0,
        }
    }
}

impl Z80 {
    /// The 68000 may use the Z80's space: it holds the bus (or the Z80 is in reset).
    pub fn bus_held_by_68k(&self) -> bool {
        self.busreq || self.reset
    }

    /// Adds `mclk` master clocks: the T-states they complete.
    pub fn due(&mut self, mclk: u32) -> u32 {
        let total = self.mclk as u32 + mclk;
        self.mclk = (total % MCLK_PER_Z80) as u8;
        total / MCLK_PER_Z80
    }

    /// $A11100 as a word: bit 8 reads 0 once the bus is granted, 1 otherwise.
    pub fn read_busreq(&self) -> u16 {
        if self.granted {
            0
        } else {
            0x0100
        }
    }

    /// A word written to $A11100: bit 8 requests (1) or returns (0) the bus. A request is granted
    /// when the Z80 stops for it (`stopped`).
    pub fn write_busreq(&mut self, v: u16) {
        self.busreq = v & 0x0100 != 0;
        self.granted &= self.busreq;
    }

    /// The Z80 reported it is stopped before a bus cycle: true when this grants the request.
    pub fn stopped(&mut self) -> bool {
        let grants = self.busreq && !self.granted;
        self.granted |= self.busreq;
        grants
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

    /// A word written to $A11200: bit 8 releases (1) or holds (0) the reset line. Asserting it
    /// resets the Z80 and drops a bank window access in progress. Returns true when this released
    /// the Z80 from reset.
    pub fn write_reset(&mut self, v: u16) -> bool {
        let was = self.reset;
        self.reset = v & 0x0100 == 0;
        if self.reset && !was {
            self.core.reset();
            self.bank_access = BankAccess::Idle;
        }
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

    /// The Z80 has the 68000's bus, or keeps the 68000 off it: the 68000's next bus cycle waits.
    pub fn holds_68k_bus(&self) -> bool {
        matches!(self.bank_access, BankAccess::Holding(_)) || self.stall > 0
    }

    /// What the access to the 68000's bus in progress goes through, for the lanes and the state:
    /// "bank window" or "VDP port".
    pub fn bus_via(&self) -> &'static str {
        if self.vdp_port {
            "VDP port"
        } else {
            "bank window"
        }
    }

    /// A bank window or VDP port access takes the 68000's bus.
    pub fn take_68k_bus(&mut self) {
        self.bank_access = BankAccess::Holding(Z80_BANK_WAIT);
        self.stall = M68K_BANK_STALL;
    }

    /// A 68000 clock went by.
    pub fn stall_tick(&mut self) {
        self.stall = self.stall.saturating_sub(1);
    }
}

impl Component for Z80 {
    /// The RAM is kept as pages: it is not here.
    fn save(&self, w: &mut Writer) {
        w.bool(self.busreq);
        w.bool(self.reset);
        w.u16(self.bank);
        w.bool(self.granted);
        self.core.save(w);
        w.u8(self.mclk);
        let (kind, left) = match self.bank_access {
            BankAccess::Idle => (0, 0),
            BankAccess::Waiting => (1, 0),
            BankAccess::Holding(n) => (2, n),
        };
        w.u8(kind | (self.vdp_port as u8) << 4);
        w.u8(left);
        w.u8(self.stall);
        w.u64(self.run_start);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.busreq = r.bool();
        self.reset = r.bool();
        self.bank = r.u16();
        self.granted = r.bool();
        self.core.restore(r);
        self.mclk = r.u8();
        let (kind, left) = (r.u8(), r.u8());
        self.vdp_port = kind & 0x10 != 0;
        self.bank_access = match kind & 0x0F {
            0 => BankAccess::Idle,
            1 => BankAccess::Waiting,
            _ => BankAccess::Holding(left),
        };
        self.stall = r.u8();
        self.run_start = r.u64();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_68000_gets_the_z80s_bus_once_the_z80_stops_for_it() {
        let mut z = Z80::default();
        assert!(z.reset && !z.busreq);
        z.write_busreq(0x0100);
        assert_eq!(z.read_busreq() & 0x0100, 0x0100, "held in reset: not granted");
        z.write_reset(0x0100);
        assert_eq!(z.read_busreq() & 0x0100, 0x0100, "running, not stopped yet");
        assert!(z.stopped(), "the Z80 stops before its next bus cycle: granted");
        assert!(!z.stopped(), "once");
        assert_eq!(z.read_busreq() & 0x0100, 0, "granted: bit 8 reads 0");
        z.write_reset(0x0000);
        assert_eq!(z.read_busreq() & 0x0100, 0, "reset again: still granted");
        z.write_busreq(0x0000);
        assert_eq!(z.read_busreq() & 0x0100, 0x0100, "released");
        assert!(!z.stopped(), "no request: nothing to grant");
        assert!(!z.granted);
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
    fn seven_t_states_every_fifteen_68000_clocks() {
        let mut z = Z80::default();
        let mut total = 0;
        for k in 0..15_000u32 {
            let n = z.due(7);
            assert!(n <= 1);
            total += n;
            if k % 15 == 14 {
                assert_eq!(total, (k + 1) / 15 * 7, "no drift");
            }
        }
        assert_eq!(total, 7_000);
        assert_eq!(z.mclk, 0);
    }

    #[test]
    fn asserting_reset_resets_the_z80_and_drops_a_bank_access() {
        let mut z = Z80::default();
        z.write_reset(0x0100);
        z.core.pc = 0x1234;
        z.core.iff1 = true;
        z.take_68k_bus();
        assert!(z.holds_68k_bus());
        z.write_reset(0);
        assert_eq!((z.core.pc, z.core.iff1, z.core.sp), (0, false, 0xFFFF));
        assert_eq!(z.bank_access, BankAccess::Idle);
        for _ in 0..M68K_BANK_STALL {
            assert!(z.holds_68k_bus(), "the 68000 stays off its bus for the stall");
            z.stall_tick();
        }
        assert!(!z.holds_68k_bus());
    }

    #[test]
    fn save_and_restore() {
        let mut a = Z80 {
            busreq: true,
            reset: false,
            bank: 0x123,
            granted: true,
            mclk: 9,
            bank_access: BankAccess::Holding(2),
            vdp_port: true,
            stall: 5,
            run_start: 777,
            ..Z80::default()
        };
        a.core.pc = 0x4321;
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Z80::default();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!((b.busreq, b.reset, b.bank, b.granted), (true, false, 0x123, true));
        assert_eq!((b.mclk, b.bank_access, b.stall, b.run_start), (9, BankAccess::Holding(2), 5, 777));
        assert!(b.vdp_port, "a VDP port access, not the bank window");
        assert_eq!(b.core, a.core);
    }
}
