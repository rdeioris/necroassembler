//! The 68000's bus on the Mega Drive: address decoding, open bus and the IACK cycle.
//!
//! | Addresses           | What answers                                                        |
//! |---------------------|---------------------------------------------------------------------|
//! | $000000-$3FFFFF     | the cartridge ROM; past its end, open bus                            |
//! | $A00000-$A0FFFF     | the Z80's space (Task 17)                                            |
//! | $A10000-$A1001F     | the I/O chip: the version register, the ports (Task 17)              |
//! | $A11100, $A11200    | the Z80's BUSREQ and RESET (Task 17)                                 |
//! | $A14000-$A14003     | TMSS                                                                 |
//! | $C00000-$C0001F     | the VDP (Task 18), locked until TMSS sees `'SEGA'`                   |
//! | $E00000-$FFFFFF     | 64 KB of work RAM, mirrored every 64 KB                              |
//!
//! Nothing else answers: on the console the 68000 waits for a DTACK that never comes and hangs.
//! Here the access completes with the open bus value and `happened.unmapped` says where, which
//! the `unmapped` breakpoint (always on) turns into a stop. Open bus is the last word a read
//! carried.
//!
//! The VDP answers the interrupt acknowledge with VPA, so the 68000 takes the autovector: the
//! IACK cycle answers `FFFFh` after `IACK_VPA_WAIT` wait clocks, the E clock's synchronisation.
//!
//! ROM and RAM answer at once; DRAM refresh (`REFRESH_EVERY`, `REFRESH_CLOCKS`) is applied here
//! once Task 26 has measured it.

use super::io::Io;
use super::m68k::bus::{Access, CpuBus, Kind, Reply};
use super::m68k::VPA;
use super::timing::IACK_VPA_WAIT;
use super::{be16, set_be16};
use crate::{Component, PagedMem, Reader, Trace, Writer};

/// The Z80: a placeholder with its 8 KB of RAM until Task 17.
pub struct Z80 {
    pub ram: PagedMem,
}

/// The VDP: a placeholder until Task 18. Reads give 0, writes are dropped.
#[derive(Default)]
pub struct Vdp;

/// The YM2612 and the PSG: a placeholder until Task 17.
#[derive(Default)]
pub struct Sound;

/// What the last cycle did that breakpoints look at. Cleared at the start of every tick.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Happened {
    /// A read's first and last byte address (instruction fetches and IACK not included).
    pub read: Option<(u32, u32)>,
    pub write: Option<(u32, u32)>,
    /// An access nothing answers, and what it was.
    pub unmapped: Option<String>,
    /// The VDP touched before TMSS was unlocked.
    pub tmss: Option<String>,
    /// A VDP register written (Task 18).
    pub vdp_reg: Option<u8>,
    /// A VDP DMA started (Task 18).
    pub dma: bool,
}

pub struct System {
    /// The cartridge, read-only, never saved.
    pub rom: Vec<u8>,
    /// 64 KB work RAM, at $FF0000 and mirrored from $E00000.
    pub ram: PagedMem,
    pub io: Io,
    pub z80: Z80,
    pub vdp: Vdp,
    pub sound: Sound,
    /// What the last cycle did that breakpoints look at.
    pub happened: Happened,
    /// The last word a read carried: what a read nothing drives (past the ROM's end) gives.
    pub open_bus: u16,
    /// Wait clocks given so far to the IACK cycle in progress.
    waited: u8,
}

const RAM_SIZE: usize = 64 * 1024;
const Z80_RAM_SIZE: usize = 8 * 1024;
pub const TMSS_LOCKED: &str = "VDP accessed before 'SEGA' was written to A14000h (TMSS)";

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Fetch => "fetch",
        Kind::Read => "read",
        Kind::Write => "write",
        Kind::Iack => "iack",
    }
}

impl System {
    /// A system with `rom` in the cartridge slot (no mapper).
    pub fn new(rom: &[u8]) -> System {
        System {
            rom: rom.to_vec(),
            ram: PagedMem::new(RAM_SIZE),
            io: Io::new(),
            z80: Z80 { ram: PagedMem::new(Z80_RAM_SIZE) },
            vdp: Vdp,
            sound: Sound,
            happened: Happened::default(),
            open_bus: 0,
            waited: 0,
        }
    }

    /// The byte the 68000 sees at `addr` without side effects, for the debugger: ROM, work RAM and
    /// the Z80's RAM; anything else (the VDP's ports, I/O, past the ROM's end) reads 0.
    pub fn peek8(&self, addr: u32) -> u8 {
        let addr = addr & 0xFF_FFFF;
        match addr {
            0..=0x3F_FFFF => self.rom.get(addr as usize).copied().unwrap_or(0),
            0xA0_0000..=0xA0_3FFF => self.z80.ram.read8(addr as usize & (Z80_RAM_SIZE - 1)),
            0xE0_0000..=0xFF_FFFF => self.ram.read8(addr as usize & (RAM_SIZE - 1)),
            _ => 0,
        }
    }

    fn unmapped(&mut self, kind: Kind, addr: u32, what: &str) {
        self.happened.unmapped = Some(format!("{} at {addr:06X}: {what}", kind_name(kind)));
    }

    /// The VDP is touched: flagged while TMSS is locked.
    fn vdp_access(&mut self) {
        if !self.io.tmss_unlocked {
            self.happened.tmss = Some(TMSS_LOCKED.to_string());
        }
    }

    /// A read of the word at `addr` (even), with its side effects. A byte read takes its half.
    fn read_word(&mut self, kind: Kind, addr: u32) -> u16 {
        match addr {
            0..=0x3F_FFFF => {
                let a = addr as usize;
                match (self.rom.get(a), self.rom.get(a + 1)) {
                    (Some(&h), Some(&l)) => u16::from_be_bytes([h, l]),
                    // an odd-sized ROM's last byte with open bus beside it
                    (Some(&h), None) => (h as u16) << 8 | (self.open_bus & 0xFF),
                    _ => self.open_bus,
                }
            }
            0xA0_0000..=0xA0_FFFF => {
                self.unmapped(kind, addr, "the Z80's space is not emulated yet");
                self.open_bus
            }
            // UNVERIFIED: the I/O chip's byte registers on both halves of a word read
            0xA1_0000..=0xA1_001F => {
                let v = self.io.read(addr | 1);
                u16::from_be_bytes([v, v])
            }
            0xA1_1100 | 0xA1_1200 => {
                self.unmapped(kind, addr, "the Z80's BUSREQ and RESET are not emulated yet");
                self.open_bus
            }
            // TMSS is write-only
            0xA1_4000..=0xA1_4003 => self.open_bus,
            0xC0_0000..=0xC0_001F => {
                self.vdp_access();
                0
            }
            0xE0_0000..=0xFF_FFFF => be16(&self.ram, addr as usize & (RAM_SIZE - 1)),
            _ => {
                self.unmapped(kind, addr, "nothing answers there (a real console hangs)");
                self.open_bus
            }
        }
    }

    /// A write: a byte (in the low 8 bits of `value`) or a word at `addr`.
    fn write(&mut self, addr: u32, byte: bool, value: u16) {
        match addr {
            // no mapper: the cartridge ignores writes
            0..=0x3F_FFFF => {}
            0xA0_0000..=0xA0_FFFF => self.unmapped(Kind::Write, addr, "the Z80's space is not emulated yet"),
            0xA1_0000..=0xA1_001F => self.io.write(addr | 1, value as u8),
            0xA1_1100 | 0xA1_1200 => {
                self.unmapped(Kind::Write, addr, "the Z80's BUSREQ and RESET are not emulated yet")
            }
            0xA1_4000..=0xA1_4003 if byte => self.io.write_tmss(addr, value as u8),
            0xA1_4000..=0xA1_4003 => {
                self.io.write_tmss(addr, (value >> 8) as u8);
                self.io.write_tmss(addr + 1, value as u8);
            }
            0xC0_0000..=0xC0_001F => self.vdp_access(),
            0xE0_0000..=0xFF_FFFF if byte => self.ram.write8(addr as usize & (RAM_SIZE - 1), value as u8),
            0xE0_0000..=0xFF_FFFF => set_be16(&mut self.ram, addr as usize & (RAM_SIZE - 1), value),
            _ => self.unmapped(Kind::Write, addr, "nothing answers there (a real console hangs)"),
        }
    }
}

impl CpuBus for System {
    fn access(&mut self, a: &Access, _trace: &mut Trace, _cycle: u64) -> Reply {
        if a.kind == Kind::Iack {
            if self.waited < IACK_VPA_WAIT {
                self.waited += 1;
                return Reply::Wait(VPA);
            }
            self.waited = 0;
            return Reply::Ready(0xFFFF);
        }
        let addr = a.addr & 0xFF_FFFF;
        let range = Some((addr, if a.byte { addr } else { addr + 1 }));
        match a.kind {
            Kind::Write => {
                self.happened.write = range;
                self.write(addr, a.byte, a.value);
                Reply::Ready(a.value)
            }
            kind => {
                if kind == Kind::Read {
                    self.happened.read = range;
                }
                let word = self.read_word(kind, addr & !1);
                if !a.byte {
                    self.open_bus = word;
                    return Reply::Ready(word);
                }
                // a byte read drives only its half of the data bus
                if addr & 1 == 0 {
                    self.open_bus = (word & 0xFF00) | (self.open_bus & 0xFF);
                    Reply::Ready(word >> 8)
                } else {
                    self.open_bus = (self.open_bus & 0xFF00) | (word & 0xFF);
                    Reply::Ready(word & 0xFF)
                }
            }
        }
    }

    /// No interrupt sources until the VDP (Task 18).
    fn ipl(&self) -> u8 {
        0
    }

    /// No other bus master until the VDP's DMA (Task 18).
    fn bus_requested(&self) -> bool {
        false
    }

    fn peek(&self, addr: u32) -> Option<u16> {
        Some(u16::from_be_bytes([self.peek8(addr), self.peek8(addr.wrapping_add(1))]))
    }
}

impl Component for System {
    /// The ROM never changes and the memories are kept as pages: neither is here. `happened` is
    /// cleared at the start of every tick, so it isn't either.
    fn save(&self, w: &mut Writer) {
        self.io.save(w);
        w.u16(self.open_bus);
        w.u8(self.waited);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.io.restore(r);
        self.open_bus = r.u16();
        self.waited = r.u8();
        self.happened = Happened::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis::m68k::bus::{Access, Kind};

    fn read(sys: &mut System, addr: u32, byte: bool) -> u16 {
        let a = Access { kind: Kind::Read, addr, byte, fc: 5, value: 0, rmw: false };
        loop {
            if let Reply::Ready(v) = sys.access(&a, &mut Trace::default(), 0) {
                return v;
            }
        }
    }

    #[test]
    fn the_memory_map() {
        let mut rom = vec![0u8; 0x400];
        rom[0x100] = 0x12;
        rom[0x101] = 0x34;
        let mut sys = System::new(&rom);
        assert_eq!(read(&mut sys, 0x100, false), 0x1234, "ROM, big-endian");
        assert_eq!(read(&mut sys, 0x101, true), 0x34, "a byte at an odd address is the low half");
        sys.ram.write8(0x10, 0xAB);
        assert_eq!(read(&mut sys, 0xFF_0010, true), 0xAB, "work RAM");
        assert_eq!(read(&mut sys, 0xE0_0010, true), 0xAB, "mirrored from E00000h");
        assert_eq!(read(&mut sys, 0xA1_0001, true), 0xA1, "version: overseas NTSC, no expansion, TMSS");
        read(&mut sys, 0x50_0000, false);
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("500000"), "nothing answers there");
    }

    #[test]
    fn the_vdp_is_locked_until_sega_is_written_to_tmss() {
        let mut sys = System::new(&[0; 0x200]);
        read(&mut sys, 0xC0_0004, false);
        assert!(sys.happened.tmss.is_some(), "the VDP before the unlock");
        let w = |sys: &mut System, addr: u32, value: u16| {
            let a = Access { kind: Kind::Write, addr, byte: false, fc: 5, value, rmw: false };
            while sys.access(&a, &mut Trace::default(), 0) != Reply::Ready(value) {}
        };
        w(&mut sys, 0xA1_4000, 0x5345); // 'SE'
        w(&mut sys, 0xA1_4002, 0x4741); // 'GA'
        sys.happened = Happened::default();
        read(&mut sys, 0xC0_0004, false);
        assert!(sys.happened.tmss.is_none(), "unlocked");
    }

    #[test]
    fn past_the_rom_s_end_reads_the_last_word_the_bus_carried() {
        let mut sys = System::new(&[0x12, 0x34, 0x56]);
        assert_eq!(read(&mut sys, 0, false), 0x1234);
        assert_eq!(read(&mut sys, 0x1000, false), 0x1234, "open bus");
        assert_eq!(read(&mut sys, 0x2, false), 0x5634, "the odd last byte, open bus beside it");
        assert!(sys.happened.unmapped.is_none(), "inside the cartridge's range: no stop");
    }

    #[test]
    fn writes_reach_ram_and_record_their_range() {
        let mut sys = System::new(&[0; 0x200]);
        let a = Access { kind: Kind::Write, addr: 0xFF_1234, byte: false, fc: 5, value: 0xBEEF, rmw: false };
        assert_eq!(sys.access(&a, &mut Trace::default(), 0), Reply::Ready(0xBEEF));
        assert_eq!(be16(&sys.ram, 0x1234), 0xBEEF);
        assert_eq!(sys.ram.read8(0x1234), 0xBE, "big-endian, in address order");
        assert_eq!(sys.happened.write, Some((0xFF_1234, 0xFF_1235)));
        let a = Access { kind: Kind::Write, addr: 0xE0_1235, byte: true, fc: 5, value: 0x42, rmw: false };
        sys.access(&a, &mut Trace::default(), 0);
        assert_eq!(be16(&sys.ram, 0x1234), 0xBE42);
        assert_eq!(sys.happened.write, Some((0xE0_1235, 0xE0_1235)));
    }

    #[test]
    fn iack_is_answered_with_vpa_after_the_e_clock_wait() {
        let mut sys = System::new(&[0; 0x200]);
        let a = Access { kind: Kind::Iack, addr: 0xFF_FFFD, byte: true, fc: 7, value: 0, rmw: false };
        for _ in 0..IACK_VPA_WAIT {
            assert_eq!(sys.access(&a, &mut Trace::default(), 0), Reply::Wait(VPA));
        }
        assert_eq!(sys.access(&a, &mut Trace::default(), 0), Reply::Ready(0xFFFF), "the autovector");
        assert_eq!(sys.access(&a, &mut Trace::default(), 0), Reply::Wait(VPA), "the next IACK waits again");
    }

    #[test]
    fn peek_has_no_side_effects() {
        let mut rom = vec![0u8; 0x200];
        rom[0x1FE] = 0x4E;
        rom[0x1FF] = 0x71;
        let mut sys = System::new(&rom);
        sys.ram.write8(0xFFFF, 0x99);
        sys.z80.ram.write8(0x10, 0x77);
        assert_eq!(sys.peek(0x1FE), Some(0x4E71));
        assert_eq!(sys.peek(0x200), Some(0), "past the ROM's end");
        assert_eq!(sys.peek(0xFF_FFFE), Some(0x0099));
        assert_eq!(sys.peek8(0xA0_0010), 0x77, "the Z80's RAM");
        assert_eq!(sys.peek(0xC0_0004), Some(0), "the VDP's ports");
        assert_eq!(sys.peek(0xA1_0000), Some(0), "I/O");
        assert_eq!(sys.peek(0x50_0000), Some(0));
        assert_eq!(sys.happened, Happened::default(), "nothing flagged");
        assert_eq!(sys.open_bus, 0);
    }
}
