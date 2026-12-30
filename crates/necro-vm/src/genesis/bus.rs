//! The 68000's bus on the Mega Drive: address decoding, open bus and the IACK cycle.
//!
//! | Addresses           | What answers                                                        |
//! |---------------------|---------------------------------------------------------------------|
//! | $000000-$3FFFFF     | the cartridge ROM; past its end, open bus                            |
//! | $A00000-$A0FFFF     | the Z80's space, while the 68000 holds the Z80's bus: its RAM, the YM2612, the bank register, the PSG |
//! | $A10000-$A1001F     | the I/O chip: the version register, the ports                        |
//! | $A11100, $A11200    | the Z80's BUSREQ and RESET                                           |
//! | $A14000-$A14003     | TMSS                                                                 |
//! | $C00000-$C0001F     | the VDP: data $C00000/2, control $C00004/6, HV counter $C00008-$C0000F; the PSG at $C00011/3; locked until TMSS sees `'SEGA'` |
//! | $E00000-$FFFFFF     | 64 KB of work RAM, mirrored every 64 KB                              |
//!
//! Nothing else answers: on the console the 68000 waits for a DTACK that never comes and hangs.
//! Here the access completes with the open bus value and `happened.unmapped` says where, which
//! the `unmapped` breakpoint (always on) turns into a stop. Open bus is the last word a read
//! carried.
//!
//! The VDP drives IPL (VINT at 6, HINT at 4) and answers the interrupt acknowledge with VPA, so the
//! 68000 takes the autovector: the IACK cycle answers `FFFFh` after `IACK_VPA_WAIT` wait clocks,
//! the E clock's synchronisation, and the VDP clears the pending interrupt of the level on A3-A1.
//!
//! The VDP's data port holds the 68000's bus cycle: a write while the VDP's FIFO is full waits
//! (`VDP FIFO full`) until an external slot drains an entry, and a read waits (`VDP read`) until
//! the FIFO is empty and the read-ahead has read the word. The VDP ticks before the 68000 each
//! clock, so a slot that frees the FIFO ends the wait on the same clock. ESTIMATE: that the
//! 68000 sees DTACK on the very clock the slot frees the FIFO (or reads the word) is this order's
//! consequence, not a measured figure; the comparison with BlastEm 1.0 (tools/vm/compare.py) could
//! not settle it (see timing.rs, the FIFO).
//!
//! A byte written to the VDP's data or control port is written to both halves of the word; a byte
//! read takes its half of the word. A long access is two word accesses, the high word first (the
//! 68000 makes them).
//!
//! The VDP's DMA from the 68000's bus asserts BR (`bus_requested`); once the 68000 has granted
//! it, the system reads a word for the VDP each clock the VDP asks for one (`dma_cycle`), from
//! ROM or work RAM. The read is the VDP's bus cycle, on the `bus` lane as "VDP DMA".
//!
//! TAS's write is lost on work RAM: the 68000 keeps AS asserted from the read to the write of its
//! read-modify-write cycle, and the Mega Drive's RAM does not take a write in such a cycle (games
//! that rely on TAS break there). The write half of an `rmw` access to $E00000-$FFFFFF is dropped,
//! with a point on the `bus` lane; the flags TAS sets come from its read, as always. The lost write
//! still sets `happened.write`, so a write watchpoint fires for it: the 68000 drives the cycle.
//!
//! ROM and RAM answer at once, except after a DRAM refresh: a refresh comes every
//! `REFRESH_EVERY` clocks, and the first access to ROM or work RAM that starts on or after one
//! waits `REFRESH_CLOCKS` (`DRAM refresh`), once however many went by since the last such access.
//! The rest of the bus (the VDP, I/O, the Z80's space) doesn't wait for it.
//!
//! The Z80 (`z80.rs`, its bus in `z80bus.rs`) ticks here too, once every 15 master clocks
//! (`z80_tick`). Its bank window takes the 68000's bus: while it holds it (and for
//! `timing::M68K_BANK_STALL` clocks from the take) the bus is requested from the 68000, whose next
//! bus cycle waits with the cause "Z80 bank access", as it does for a DMA.

use super::io::Io;
use super::sound::Sound;
use super::timing::{IACK_VPA_WAIT, MCLK_PER_CPU, REFRESH_CLOCKS, REFRESH_EVERY, REFRESH_FIRST};
use super::vdp::Vdp;
use super::z80::{BankAccess, RAM_SIZE as Z80_RAM_SIZE, Z80};
use super::z80bus::Z80Side;
use crate::m68k::bus::{Access, CpuBus, Kind, Reply};
use crate::m68k::causes::{REFRESH, VDP_FIFO_FULL, VDP_READ, VPA, Z80_BANK, Z80_VDP_PORT};
use crate::m68k::timing::DTACK_CLOCK;
use crate::m68k::{kind_name, BUS_GRANTED};
use crate::mem::{be16, set_be16};
use crate::z80::{dasm::dasm, Program, Tick, Wait};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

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
    /// A VDP register written.
    pub vdp_reg: Option<u8>,
    /// A VDP DMA started.
    pub dma: bool,
    /// The address of the Z80 instruction that retired.
    pub z80_pc: Option<u16>,
    /// The Z80 took an interrupt: its handler's address.
    pub z80_int: Option<u16>,
    /// The Z80 accessed the 68000's bus through its bank window: its address, the 68000 address
    /// and whether it wrote.
    pub z80_bank: Option<(u16, u32, bool)>,
    /// A YM2612 sample ended: the operators keyed on in it (bit channel × 4 + operator) and the
    /// timers that overflowed at its end (bit 0 A, bit 1 B).
    pub ym_key_on: u32,
    pub ym_overflow: u8,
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
    /// The clock the last access to ROM or work RAM started on: a refresh after it delays the next.
    dram_start: u64,
    /// Wait clocks given so far to a refresh.
    refresh_waited: u8,
}

const RAM_SIZE: usize = 64 * 1024;
pub const TMSS_LOCKED: &str = "VDP accessed before 'SEGA' was written to A14000h (TMSS)";
/// $A07F00-$A07FFF is the Z80's window on the VDP (its ports and the PSG at 7F11h); the 68000
/// reaching it through the Z80's bus locks a console up (BlastEm 1.0 stops there too).
const VDP_WINDOW: &str = "the Z80's window on the VDP: a real console locks up (write the PSG at $C00011)";

impl System {
    /// A system with `rom` in the cartridge slot (no mapper).
    pub fn new(rom: &[u8]) -> System {
        System {
            rom: rom.to_vec(),
            ram: PagedMem::new(RAM_SIZE),
            io: Io::new(),
            z80: Z80::default(),
            vdp: Vdp::new(),
            sound: Sound::default(),
            happened: Happened::default(),
            open_bus: 0,
            waited: 0,
            dram_start: 0,
            refresh_waited: 0,
        }
    }

    /// The byte the 68000 sees at `addr` without side effects, for the debugger: ROM, work RAM and
    /// the Z80's RAM while the 68000 holds the Z80's bus (otherwise a real read there is flagged
    /// unmapped); anything else (the VDP's ports, I/O, past the ROM's end) reads 0.
    pub fn peek8(&self, addr: u32) -> u8 {
        let addr = addr & 0xFF_FFFF;
        match addr {
            0..=0x3F_FFFF => self.rom.get(addr as usize).copied().unwrap_or(0),
            0xA0_0000..=0xA0_3FFF if self.z80.bus_held_by_68k() => {
                self.z80.ram.read8(addr as usize & (Z80_RAM_SIZE - 1))
            }
            0xE0_0000..=0xFF_FFFF => self.ram.read8(addr as usize & (RAM_SIZE - 1)),
            _ => 0,
        }
    }

    /// The VDP's DMA from the 68000's bus, once a clock while the 68000 has granted its bus
    /// (`granted`): reads the word the VDP asks for and hands it over.
    pub fn dma_cycle(&mut self, granted: bool, trace: &mut Trace, cycle: u64) {
        if !granted {
            return;
        }
        let Some(addr) = self.vdp.dma_source() else { return };
        let word = self.dma_read(addr);
        trace.span(Lane::Bus, cycle, "dma", cycle, || format!("VDP DMA read.w {addr:06X} = {word:04X}"));
        self.vdp.dma_word(word, trace, cycle);
    }

    /// A DMA source word: ROM or work RAM, the word carried on the data bus. UNVERIFIED: a source
    /// anywhere else (the Z80's space, I/O, the VDP itself, nothing) reads the open bus here, with
    /// no side effect and no `unmapped` flag; on the console the VDP would drive a real read there.
    fn dma_read(&mut self, addr: u32) -> u16 {
        let addr = addr & 0xFF_FFFE;
        let word = match addr {
            0..=0x3F_FFFF => {
                let a = addr as usize;
                match (self.rom.get(a), self.rom.get(a + 1)) {
                    (Some(&h), Some(&l)) => u16::from_be_bytes([h, l]),
                    (Some(&h), None) => (h as u16) << 8 | (self.open_bus & 0xFF),
                    _ => self.open_bus,
                }
            }
            0xE0_0000..=0xFF_FFFF => be16(&self.ram, addr as usize & (RAM_SIZE - 1)),
            _ => self.open_bus,
        };
        self.open_bus = word;
        word
    }

    /// The byte the Z80 sees at `addr` without side effects, for the disassembler and the
    /// debugger: its RAM, the bank window as the 68000's `peek8` sees it; $FF elsewhere.
    pub fn z80_peek(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x3FFF => self.z80.ram.read8(addr as usize & (Z80_RAM_SIZE - 1)),
            0x8000..=0xFFFF => self.peek8(self.z80.bank_address() | (addr as u32 & 0x7FFF)),
            _ => 0xFF,
        }
    }

    /// One 68000 clock's worth of the Z80: 7 master clocks, a T-state for every 15. `m68k_free`:
    /// the 68000 is between bus cycles and no DMA holds its bus, so a bank window access may take
    /// it. A Z80 held in reset doesn't run (its clock does).
    pub fn z80_tick(&mut self, m68k_free: bool, trace: &mut Trace, cycle: u64) {
        let due = self.z80.due(MCLK_PER_CPU);
        // the PSG runs on the Z80's clock whether or not the Z80 is held in reset
        for _ in 0..due {
            self.sound.psg_step();
        }
        if self.z80.reset {
            return;
        }
        for _ in 0..due {
            // the core is copied out while it runs, so its bus can have the rest of the system
            let mut core = self.z80.core.clone();
            let program = core.program();
            let tick = core.tick(&mut Z80Side { sys: self, m68k_free, trace, cycle });
            self.z80.core = core;
            match tick {
                // a HALT's idle cycles ended: an interrupt's processing starts
                Tick::Busy if program == Program::Halted && self.z80.core.program() != Program::Halted => {
                    self.z80.run_start = cycle + 1;
                }
                Tick::Busy => {}
                Tick::BusStopped => {
                    if self.z80.stopped() {
                        let pc = self.z80.core.instr_pc();
                        trace.point(Lane::Z80, cycle, "z80", || {
                            format!("BUSREQ granted: the Z80 stopped before its next bus cycle, at ${pc:04X}")
                        });
                    }
                }
                Tick::Retired { pc } => {
                    self.happened.z80_pc = Some(pc);
                    self.z80.run_start = cycle + 1;
                }
                Tick::Interrupt { vector } => {
                    self.happened.z80_int = Some(vector);
                    self.z80.run_start = cycle + 1;
                    let name = match program {
                        Program::Int(m) => format!("mode {m} interrupt"),
                        _ => "NMI".to_string(),
                    };
                    trace.point(Lane::Z80, cycle, "int", || {
                        format!("interrupt taken: {name}, handler at ${vector:04X}")
                    });
                }
            }
        }
        self.z80_lane(trace, cycle);
    }

    /// The `Z80` lane at this clock: the instruction running (a run each), the Z80 stopped for
    /// the bus request, or its bank window or VDP port access waiting for the 68000's bus or
    /// holding it.
    fn z80_lane(&self, trace: &mut Trace, cycle: u64) {
        if !trace.enabled {
            return;
        }
        let z = &self.z80;
        match (z.core.wait, z.bank_access) {
            (Some(Wait::BusReq), _) => {
                trace.span(Lane::Z80, cycle, "busreq", 0, || "stopped: the 68000 has the Z80's bus".to_string())
            }
            (_, BankAccess::Waiting) => trace.span(Lane::Z80, cycle, "wait", 1, || {
                format!("{}: waiting for the 68000 to end its bus cycle", z.bus_via())
            }),
            (_, BankAccess::Holding(_)) => {
                trace.span(Lane::Z80, cycle, "wait", 2, || format!("{}: holding the 68000's bus", z.bus_via()))
            }
            _ => trace.span(Lane::Z80, cycle, "instr", z.run_start, || self.z80_instr_text()),
        }
    }

    /// The Z80's instruction running, as the `Z80` lane shows it: `$0038 RST $38`, or the
    /// interrupt being processed.
    pub fn z80_instr_text(&self) -> String {
        let core = &self.z80.core;
        let pc = core.instr_pc();
        match core.program() {
            Program::Int(_) | Program::Nmi => core.program_name(),
            Program::Halted => format!("${pc:04X} HALT (halted, waiting for an interrupt)"),
            _ => format!("${pc:04X} {}", dasm(|a| self.z80_peek(a), pc).0),
        }
    }

    /// The first refresh after clock `after`.
    fn next_refresh(after: u64) -> u64 {
        match after.checked_sub(REFRESH_FIRST) {
            None => REFRESH_FIRST,
            Some(d) => REFRESH_FIRST + (d / REFRESH_EVERY + 1) * REFRESH_EVERY,
        }
    }

    /// An access to ROM or work RAM, whose DTACK clock is `cycle`: whether it waits for a refresh.
    fn refresh_wait(&mut self, cycle: u64) -> bool {
        if self.refresh_waited > 0 && self.refresh_waited < REFRESH_CLOCKS {
            self.refresh_waited += 1;
            return true;
        }
        let start = cycle.saturating_sub(DTACK_CLOCK as u64);
        let waited = std::mem::take(&mut self.refresh_waited) > 0;
        let refreshed = Self::next_refresh(self.dram_start) <= start;
        self.dram_start = start;
        if refreshed && !waited && REFRESH_CLOCKS > 0 {
            self.refresh_waited = 1;
            return true;
        }
        false
    }

    /// The 68000 was reset: an IACK cycle in progress is abandoned.
    pub fn cpu_reset(&mut self) {
        self.waited = 0;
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

    /// The Z80's space seen from the 68000: nothing answers while the Z80 has its own bus.
    fn z80_space_unmapped(&mut self, kind: Kind, addr: u32) -> bool {
        if self.z80.bus_held_by_68k() {
            return false;
        }
        self.unmapped(
            kind,
            addr,
            "Z80 space while the Z80 has its own bus (request it first: write $0100 to $A11100 and wait for bit 8 to read 0)",
        );
        true
    }

    /// A read at `raw`, with its side effects: the word at `raw & !1`; a byte read takes its half.
    /// The Z80's 8-bit bus answers a word read with the byte at `raw` on both halves.
    pub(super) fn read_word(&mut self, kind: Kind, raw: u32, trace: &mut Trace, cycle: u64) -> u16 {
        let addr = raw & !1;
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
                if self.z80_space_unmapped(kind, raw) {
                    return self.open_bus;
                }
                match addr {
                    0xA0_0000..=0xA0_3FFF => {
                        let b = self.z80.ram.read8(raw as usize & (Z80_RAM_SIZE - 1));
                        u16::from_be_bytes([b, b])
                    }
                    0xA0_4000..=0xA0_4003 => {
                        let b = self.sound.ym_status();
                        u16::from_be_bytes([b, b])
                    }
                    0xA0_7F00..=0xA0_7FFF => {
                        self.unmapped(kind, raw, VDP_WINDOW);
                        self.open_bus
                    }
                    _ => self.open_bus,
                }
            }
            // UNVERIFIED: the I/O chip's byte registers on both halves of a word read
            0xA1_0000..=0xA1_001F => {
                let v = self.io.read(addr | 1, trace, cycle);
                u16::from_be_bytes([v, v])
            }
            // UNVERIFIED: the bits other than bit 8 of both registers are open bus
            0xA1_1100 => self.open_bus & !0x0100 | self.z80.read_busreq(),
            0xA1_1200 => self.open_bus & !0x0100 | self.z80.read_reset(),
            // TMSS is write-only
            0xA1_4000..=0xA1_4003 => self.open_bus,
            0xC0_0000..=0xC0_001F => {
                self.vdp_access();
                match addr & 0x1F {
                    0x00 | 0x02 => self.vdp.read_data(),
                    // bits 15-10 are not driven: open bus
                    0x04 | 0x06 => self.open_bus & 0xFC00 | self.vdp.read_status(),
                    0x08..=0x0E => self.vdp.hv(),
                    // UNVERIFIED: the PSG and the test registers read as 0
                    _ => 0,
                }
            }
            0xE0_0000..=0xFF_FFFF => be16(&self.ram, addr as usize & (RAM_SIZE - 1)),
            _ => {
                self.unmapped(kind, addr, "nothing answers there (a real console hangs)");
                self.open_bus
            }
        }
    }

    /// The Z80's BUSREQ ($A11100) or RESET ($A11200) written. Only bit 8 means anything, the high
    /// half of the data bus: a byte at the even address, or a word. UNVERIFIED: a byte at the odd
    /// address carries no bit 8 and is ignored.
    fn z80_control(&mut self, reset: bool, addr: u32, byte: bool, value: u16, trace: &mut Trace, cycle: u64) {
        let word = if !byte {
            value
        } else if addr & 1 == 0 {
            value << 8
        } else {
            return;
        };
        if !reset {
            self.z80.write_busreq(word);
            let (asked, granted, reset) = (self.z80.busreq, self.z80.granted, self.z80.reset);
            trace.point(Lane::Z80, cycle, "z80", || {
                match (asked, granted, reset) {
                    (true, true, _) => "BUSREQ: asked again, still granted",
                    (true, false, true) => {
                        "BUSREQ: asked, but the Z80 is held in reset: not granted until it is released"
                    }
                    (true, false, false) => "BUSREQ: asked, granted when the Z80 stops before its next bus cycle",
                    _ => "BUSREQ: the Z80 has its bus back",
                }
                .to_string()
            });
        } else {
            if self.z80.write_reset(word) {
                let asked = self.z80.busreq;
                trace.point(Lane::Z80, cycle, "z80", || {
                    let text = "Z80 released from reset: it runs from $0000";
                    if asked {
                        format!("{text}, and stops for the pending bus request at its first fetch")
                    } else {
                        text.to_string()
                    }
                });
            } else {
                let held = self.z80.reset;
                trace.point(Lane::Z80, cycle, "z80", || {
                    if held { "RESET: the Z80 is held in reset" } else { "RESET: released again" }.to_string()
                });
            }
        }
    }

    /// A write into the Z80's space: its RAM, the YM2612, the bank register and the PSG. The Z80's
    /// 8-bit bus takes a byte at `addr`; of a word, the high byte at the even address (UNVERIFIED).
    fn z80_space_write(&mut self, addr: u32, byte: bool, value: u16, trace: &mut Trace, cycle: u64) {
        if self.z80_space_unmapped(Kind::Write, addr) {
            return;
        }
        let (addr, b) = if byte { (addr, value as u8) } else { (addr & !1, (value >> 8) as u8) };
        match addr {
            0xA0_0000..=0xA0_3FFF => self.z80.ram.write8(addr as usize & (Z80_RAM_SIZE - 1), b),
            0xA0_4000..=0xA0_4003 => self.sound.ym_write((addr & 3) as u8, b, trace, cycle),
            0xA0_6000..=0xA0_60FF => {
                self.z80.write_bank(b);
                let bank = self.z80.bank_address();
                trace.point(Lane::Z80, cycle, "z80", || format!("bank {bank:X}h"));
            }
            0xA0_7F00..=0xA0_7FFF => self.unmapped(Kind::Write, addr, VDP_WINDOW),
            // nothing there
            _ => {}
        }
    }

    /// A write: a byte (in the low 8 bits of `value`) or a word at `addr`.
    pub(super) fn write(&mut self, addr: u32, byte: bool, value: u16, trace: &mut Trace, cycle: u64) {
        match addr {
            // no mapper: the cartridge ignores writes
            0..=0x3F_FFFF => {}
            0xA0_0000..=0xA0_FFFF => self.z80_space_write(addr, byte, value, trace, cycle),
            // a byte at the even address of a register is its other half: nothing there
            0xA1_0000..=0xA1_001F if byte && addr & 1 == 0 => {}
            0xA1_0000..=0xA1_001F => self.io.write(addr | 1, value as u8, trace, cycle),
            0xA1_1100 | 0xA1_1101 => self.z80_control(false, addr, byte, value, trace, cycle),
            0xA1_1200 | 0xA1_1201 => self.z80_control(true, addr, byte, value, trace, cycle),
            0xA1_4000..=0xA1_4003 if byte => self.io.write_tmss(addr, value as u8),
            0xA1_4000..=0xA1_4003 => {
                self.io.write_tmss(addr, (value >> 8) as u8);
                self.io.write_tmss(addr + 1, value as u8);
            }
            0xC0_0000..=0xC0_001F => {
                self.vdp_access();
                // a byte reaches the VDP's ports on both halves of the bus
                let word = if byte { (value & 0xFF) * 0x0101 } else { value };
                match addr & 0x1F {
                    0x00..=0x03 => self.vdp.write_data(word, trace, cycle),
                    0x04..=0x07 => {
                        self.vdp.write_control(word, trace, cycle);
                        self.happened.vdp_reg = self.vdp.last_reg.take();
                        self.happened.dma |= std::mem::take(&mut self.vdp.dma_started);
                    }
                    // the PSG: a byte at $C00011 or $C00013, or a word whose low byte lands there
                    0x11 | 0x13 if byte => self.sound.psg_write(value as u8, trace, cycle),
                    0x10 | 0x12 if !byte => self.sound.psg_write(value as u8, trace, cycle),
                    // the HV counter is read-only; the test registers do nothing here
                    _ => {}
                }
            }
            0xE0_0000..=0xFF_FFFF if byte => self.ram.write8(addr as usize & (RAM_SIZE - 1), value as u8),
            0xE0_0000..=0xFF_FFFF => set_be16(&mut self.ram, addr as usize & (RAM_SIZE - 1), value),
            _ => self.unmapped(Kind::Write, addr, "nothing answers there (a real console hangs)"),
        }
    }
}

impl CpuBus for System {
    fn access(&mut self, a: &Access, trace: &mut Trace, cycle: u64) -> Reply {
        if a.kind == Kind::Iack {
            if self.waited < IACK_VPA_WAIT {
                self.waited += 1;
                return Reply::Wait(VPA);
            }
            self.waited = 0;
            let level = (a.addr >> 1 & 7) as u8;
            self.vdp.acknowledge(level);
            trace.point(Lane::Irq, cycle, "iack", || format!("level {level} acknowledged"));
            return Reply::Ready(0xFFFF);
        }
        let addr = a.addr & 0xFF_FFFF;
        if (0xC0_0000..=0xC0_0003).contains(&addr) {
            let wait = match a.kind {
                Kind::Write if !self.vdp.data_port_ready() => Some(VDP_FIFO_FULL),
                Kind::Read | Kind::Fetch if !self.vdp.data_read_ready() => Some(VDP_READ),
                _ => None,
            };
            if let Some(cause) = wait {
                self.vdp_access();
                return Reply::Wait(cause);
            }
        }
        if !(0x40_0000..0xE0_0000).contains(&addr) && self.refresh_wait(cycle) {
            return Reply::Wait(REFRESH);
        }
        let range = Some((addr, if a.byte { addr } else { addr + 1 }));
        match a.kind {
            Kind::Write => {
                self.happened.write = range;
                if a.rmw && addr >= 0xE0_0000 {
                    // the 68000 holds AS from TAS's read to its write; the Mega Drive's work RAM
                    // does not take a write in such a cycle, so the byte stays as it was read
                    trace.point(Lane::Bus, cycle, "tas", || "TAS write lost, as on the Mega Drive".to_string());
                } else {
                    self.write(addr, a.byte, a.value, trace, cycle);
                }
                Reply::Ready(a.value)
            }
            kind => {
                if kind == Kind::Read {
                    self.happened.read = range;
                }
                let word = self.read_word(kind, addr, trace, cycle);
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

    /// The VDP's VINT (6) and HINT (4).
    fn ipl(&self) -> u8 {
        self.vdp.ipl()
    }

    /// The VDP's DMA from the 68000's bus, or the Z80's bank window or VDP port access.
    fn bus_requested(&self) -> bool {
        self.vdp.wants_bus() || self.z80.holds_68k_bus()
    }

    fn bus_request_cause(&self) -> &'static str {
        if self.z80.holds_68k_bus() {
            if self.z80.vdp_port {
                Z80_VDP_PORT
            } else {
                Z80_BANK
            }
        } else {
            BUS_GRANTED
        }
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
        self.z80.save(w);
        self.sound.save(w);
        w.u16(self.open_bus);
        w.u8(self.waited);
        w.u64(self.dram_start);
        w.u8(self.refresh_waited);
        self.vdp.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.io.restore(r);
        self.z80.restore(r);
        self.sound.restore(r);
        self.open_bus = r.u16();
        self.waited = r.u8();
        self.dram_start = r.u64();
        self.refresh_waited = r.u8();
        self.vdp.restore(r);
        self.happened = Happened::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis::timing::YM_BUSY_TICKS;
    use crate::m68k::bus::{Access, Kind};
    use crate::m68k::causes::CAUSES;

    #[test]
    fn every_wait_the_mega_drive_gives_is_in_causes() {
        for c in [VPA, VDP_FIFO_FULL, VDP_READ, REFRESH, BUS_GRANTED, Z80_BANK, Z80_VDP_PORT] {
            assert!(CAUSES.contains(&c), "{c}");
        }
    }

    fn read(sys: &mut System, addr: u32, byte: bool) -> u16 {
        let a = Access { kind: Kind::Read, addr, byte, fc: 5, value: 0, rmw: false };
        // a wait lets the VDP tick, as the machine does between the 68000's clocks
        loop {
            match sys.access(&a, &mut Trace::default(), 0) {
                Reply::Ready(v) => return v,
                Reply::Wait(_) => sys.vdp.tick(7, &mut Trace::default(), 0),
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
    fn iack_acknowledges_the_vdp_s_interrupt_of_its_level() {
        let mut sys = System::new(&[0; 0x200]);
        sys.vdp.regs[0] = 0x10;
        sys.vdp.regs[1] = 0x20;
        sys.vdp.vint_pending = true;
        sys.vdp.hint_pending = true;
        assert_eq!(sys.ipl(), 6);
        let mut t = Trace::on();
        let a = Access { kind: Kind::Iack, addr: 0xFF_FFF1 | 6 << 1, byte: true, fc: 7, value: 0, rmw: false };
        while sys.access(&a, &mut t, 0) != Reply::Ready(0xFFFF) {}
        assert_eq!(sys.ipl(), 4, "VINT acknowledged, HINT still pending");
        assert_eq!(t.points.last().unwrap().text, "level 6 acknowledged");
        sys.cpu_reset();
        assert_eq!(sys.access(&a, &mut t, 0), Reply::Wait(VPA));
        sys.cpu_reset();
        assert_eq!(sys.waited, 0, "a 68000 reset abandons the IACK");
    }

    #[test]
    fn the_vdp_s_ports_on_the_bus() {
        let mut sys = System::new(&[0; 0x200]);
        sys.io.tmss_unlocked = true;
        let mut t = Trace::on();
        write(&mut sys, 0xC0_0004, false, 0x8F02, &mut t);
        assert_eq!(sys.happened.vdp_reg, Some(15));
        assert!(sys.vdp.last_reg.is_none(), "the bus took it");
        write(&mut sys, 0xC0_0006, true, 0x81, &mut t); // a byte on both halves: 8181h, reg 1 = 81h
        assert_eq!(sys.vdp.regs[1], 0x81);
        // a long write is two word writes (the 68000 makes them): VRAM write at 0
        write(&mut sys, 0xC0_0004, false, 0x4000, &mut t);
        write(&mut sys, 0xC0_0006, false, 0x0000, &mut t);
        write(&mut sys, 0xC0_0000, false, 0x1234, &mut t);
        write(&mut sys, 0xC0_0002, true, 0x56, &mut t);
        sys.vdp.settle();
        assert_eq!(sys.vdp.vram.bytes()[0..4], [0x12, 0x34, 0x56, 0x56]);
        write(&mut sys, 0xC0_0004, false, 0x0000, &mut t);
        write(&mut sys, 0xC0_0004, false, 0x0000, &mut t);
        assert_eq!(read(&mut sys, 0xC0_0000, false), 0x1234);
        assert_eq!(read(&mut sys, 0xC0_0003, true), 0x56, "a byte read takes its half and moves on");
        sys.open_bus = 0xFFFF;
        assert_eq!(read(&mut sys, 0xC0_0004, false), 0xFE08, "open bus above the status's 10 bits");
        // the beam back at its power-on place: the waits above ticked it
        (sys.vdp.line, sys.vdp.pixel, sys.vdp.mclk, sys.vdp.fired) = (0, 0, 0, 0);
        sys.vdp.tick(3420 * 3 + 100, &mut t, 0);
        assert_eq!(read(&mut sys, 0xC0_0008, false), sys.vdp.hv());
        assert_eq!(read(&mut sys, 0xC0_0008, true), 3, "the V counter");
        assert_eq!(read(&mut sys, 0xC0_0009, true), 5, "the H counter: 100 master clocks are 10 pixels");
        assert_eq!(sys.peek(0xC0_0008), Some(0), "peek leaves the VDP alone");
        assert!(sys.happened.tmss.is_none() && sys.happened.unmapped.is_none());
    }

    #[test]
    fn a_tas_write_to_work_ram_is_lost() {
        let mut sys = System::new(&[0; 0x200]);
        sys.ram.write8(0x1234, 0x05);
        let mut t = Trace::on();
        let a = Access { kind: Kind::Write, addr: 0xFF_1234, byte: true, fc: 5, value: 0x85, rmw: true };
        assert_eq!(sys.access(&a, &mut t, 7), Reply::Ready(0x85));
        assert_eq!(sys.ram.read8(0x1234), 0x05, "the byte as it was read");
        assert!(t
            .points
            .iter()
            .any(|p| p.lane == Lane::Bus && p.cycle == 7 && p.text == "TAS write lost, as on the Mega Drive"));
        // an ordinary write still lands
        let a = Access { rmw: false, ..a };
        sys.access(&a, &mut t, 8);
        assert_eq!(sys.ram.read8(0x1234), 0x85);
    }

    #[test]
    fn peek_has_no_side_effects() {
        let mut rom = vec![0u8; 0x200];
        rom[0x1FE] = 0x4E;
        rom[0x1FF] = 0x71;
        let mut sys = System::new(&rom);
        sys.ram.write8(0xFFFF, 0x99);
        sys.z80.ram.write8(0x10, 0x77);
        sys.z80.reset = false;
        assert_eq!(sys.peek8(0xA0_0010), 0, "the Z80 has its own bus: the 68000 sees nothing");
        sys.z80.write_busreq(0x0100);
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

    fn write(sys: &mut System, addr: u32, byte: bool, value: u16, trace: &mut Trace) {
        let a = Access { kind: Kind::Write, addr, byte, fc: 5, value, rmw: false };
        assert_eq!(sys.access(&a, trace, 0), Reply::Ready(value));
    }

    #[test]
    fn the_z80s_space_is_the_68000s_only_while_it_holds_the_bus() {
        let mut sys = System::new(&[0; 0x200]);
        let mut t = Trace::on();
        sys.z80.reset = false; // running: it has its own bus
        read(&mut sys, 0xA0_0010, true);
        let why = sys.happened.unmapped.take().unwrap();
        assert!(why.contains("A00010") && why.contains("Z80"), "{why}");
        write(&mut sys, 0xA0_0010, true, 0x5A, &mut t);
        assert!(sys.happened.unmapped.take().is_some());
        assert_eq!(sys.z80.ram.read8(0x10), 0, "the write did not land");
        assert_eq!(sys.peek8(0xA0_0010), 0, "peek agrees");

        write(&mut sys, 0xA1_1100, true, 0x01, &mut t); // byte write of 1 to the high byte
        assert_eq!(read(&mut sys, 0xA1_1100, false) & 0x0100, 0x0100, "the Z80 hasn't stopped yet");
        // the Z80 stops at its next bus cycle: its first fetch, a T-state or so in
        for k in 0..4 {
            sys.z80_tick(true, &mut t, k);
        }
        assert_eq!(read(&mut sys, 0xA1_1100, false) & 0x0100, 0, "granted");
        write(&mut sys, 0xA0_0010, true, 0x5A, &mut t);
        write(&mut sys, 0xA0_2011, true, 0xA5, &mut t); // the mirror
        assert!(sys.happened.unmapped.is_none());
        assert_eq!(read(&mut sys, 0xA0_0010, true), 0x5A);
        assert_eq!(read(&mut sys, 0xA0_0011, true), 0xA5);
        assert_eq!(read(&mut sys, 0xA0_0010, false), 0x5A5A, "a word read: one byte on both halves");
        assert_eq!(sys.peek8(0xA0_0010), 0x5A, "peek agrees");

        write(&mut sys, 0xA1_1101, true, 0x00, &mut t); // the odd byte of the register is not bit 8
        assert!(sys.happened.unmapped.is_none(), "matched on the even address");
        assert!(sys.z80.busreq);
        write(&mut sys, 0xA1_1100, false, 0x0000, &mut t);
        assert!(!sys.z80.busreq);
    }

    #[test]
    fn the_psg_is_stepped_by_z80_ticks_in_reset_and_out_of_it() {
        let mut t = Trace::default();
        let mut sys = System::new(&[0; 0x200]);
        assert!(sys.z80.reset);
        for _ in 0..15 * 16 * 10 {
            sys.z80_tick(false, &mut t, 0);
        }
        let in_reset = sys.sound.synth.count;
        // 7/15 of a Z80 clock per tick, 16 clocks per PSG step: 15*16*10 ticks are 70 steps
        assert!((69..=71).contains(&in_reset), "{in_reset}");
        sys.z80.reset = false;
        for _ in 0..15 * 16 * 10 {
            sys.z80_tick(false, &mut t, 0);
        }
        let both = sys.sound.synth.count;
        assert!((139..=141).contains(&both), "{both}");
    }
    #[test]
    fn the_yms_ports_the_bank_and_the_psg_are_reached_and_traced() {
        let mut sys = System::new(&[0; 0x200]);
        let mut t = Trace::on();
        assert!(sys.z80.reset && !sys.z80.busreq, "in reset: the 68000 may use the space");
        write(&mut sys, 0xA0_4000, true, 0x28, &mut t);
        write(&mut sys, 0xA0_4001, true, 0x01, &mut t);
        write(&mut sys, 0xA0_4002, true, 0xB4, &mut t);
        write(&mut sys, 0xA0_4003, true, 0xC0, &mut t);
        assert_eq!((sys.sound.ym.regs[0][0x28], sys.sound.ym.regs[1][0xB4]), (1, 0xC0));
        assert_eq!(read(&mut sys, 0xA0_4000, true), 0x80, "status: busy after a data write");
        assert_eq!(read(&mut sys, 0xA0_4003, true), 0x80, "the same at port 1's addresses");
        for _ in 0..YM_BUSY_TICKS {
            sys.sound.ym_tick(&mut Trace::default(), 0);
        }
        assert_eq!(read(&mut sys, 0xA0_4002, false), 0x0000, "status: not busy, on both halves of a word");
        for b in [0u16, 0, 0, 1, 1, 1, 1, 1, 1] {
            write(&mut sys, 0xA0_6000, true, b, &mut t);
        }
        assert_eq!(sys.z80.bank, 0x1F8);
        write(&mut sys, 0xA0_7F11, true, 0x9F, &mut t);
        assert!(sys.happened.unmapped.take().unwrap().contains("locks up"), "the Z80's window on the VDP");
        write(&mut sys, 0xC0_0011, true, 0x9F, &mut t);
        write(&mut sys, 0xC0_0011, true, 0xBF, &mut t);
        write(&mut sys, 0xC0_0010, false, 0x00DF, &mut t);
        assert_eq!(sys.sound.psg[4..7], [15, 15, 15]);
        write(&mut sys, 0xA1_1200, false, 0x0100, &mut t);
        let texts: Vec<&str> = t.points.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts[0], "key off ch2");
        assert!(texts.contains(&"bank FC0000h"), "{texts:?}");
        assert!(texts.last().unwrap().starts_with("Z80 released from reset"), "{texts:?}");
        assert!(!texts.last().unwrap().contains("granted"), "no bus request was pending: {texts:?}");
        assert!(t.points.iter().filter(|p| p.lane == Lane::Z80).count() == 10);
    }

    #[test]
    fn a_release_from_reset_says_when_it_grants_a_pending_bus_request() {
        let mut sys = System::new(&[0; 0x200]);
        let mut t = Trace::on();
        write(&mut sys, 0xA1_1100, false, 0x0100, &mut t);
        assert!(sys.z80.busreq && !sys.z80.granted, "held in reset: not granted");
        write(&mut sys, 0xA1_1200, false, 0x0100, &mut t);
        assert_eq!(
            t.points.last().unwrap().text,
            "Z80 released from reset: it runs from $0000, and stops for the pending bus request at its first fetch"
        );
        assert!(!sys.z80.granted, "not before the Z80 has stopped");
        for k in 0..4 {
            sys.z80_tick(true, &mut t, k);
        }
        assert!(sys.z80.granted);
        assert_eq!(
            t.points.last().unwrap().text,
            "BUSREQ granted: the Z80 stopped before its next bus cycle, at $0000"
        );
        assert_eq!(sys.z80.core.pc, 0, "stopped before its first fetch");
    }

    #[test]
    fn a_pad_read_goes_through_the_bus() {
        let mut sys = System::new(&[0; 0x200]);
        let mut t = Trace::default();
        sys.io.pad = 0x01;
        write(&mut sys, 0xA1_0009, true, 0x40, &mut t);
        write(&mut sys, 0xA1_0003, true, 0x40, &mut t);
        assert_eq!(read(&mut sys, 0xA1_0003, true) & 0x3F, 0x3E);
        assert_eq!(read(&mut sys, 0xA1_0002, false), 0x7E7E, "UNVERIFIED: the register on both halves");
    }

    #[test]
    fn the_data_port_holds_the_68000_while_the_fifo_is_full_and_until_a_read_is_there() {
        let mut sys = System::new(&[0; 0x200]);
        sys.io.tmss_unlocked = true;
        let mut t = Trace::default();
        (sys.vdp.regs[1], sys.vdp.regs[12], sys.vdp.regs[15]) = (0x44, 0x81, 2); // display on, H40
        write(&mut sys, 0xC0_0004, false, 0x4000, &mut t);
        write(&mut sys, 0xC0_0006, false, 0x0000, &mut t);
        for k in 1..=4 {
            write(&mut sys, 0xC0_0000, false, k, &mut t);
        }
        sys.happened = Happened::default();
        let a = Access { kind: Kind::Write, addr: 0xC0_0000, byte: false, fc: 5, value: 5, rmw: false };
        assert_eq!(sys.access(&a, &mut t, 0), Reply::Wait(VDP_FIFO_FULL));
        assert_eq!(sys.happened.write, None, "not taken yet");
        while sys.access(&a, &mut t, 0) != Reply::Ready(5) {
            sys.vdp.tick(7, &mut t, 0);
        }
        assert_eq!(sys.happened.write, Some((0xC0_0000, 0xC0_0001)));
        assert_eq!(sys.vdp.fifo.entries().last(), Some(&(1, 8, 5)));
        write(&mut sys, 0xC0_0004, false, 0x0000, &mut t); // VRAM read at 0
        write(&mut sys, 0xC0_0006, false, 0x0000, &mut t);
        let r = Access { kind: Kind::Read, addr: 0xC0_0000, byte: false, fc: 5, value: 0, rmw: false };
        assert_eq!(sys.access(&r, &mut t, 0), Reply::Wait(VDP_READ));
        assert_eq!(read(&mut sys, 0xC0_0000, false), 1, "after the writes");
        assert_eq!(read(&mut sys, 0xC0_0000, false), 2);
    }

    /// Accesses `a` on DTACK clock `cycle` until it is answered: (the wait clocks, the reply).
    fn answer(sys: &mut System, a: &Access, mut cycle: u64) -> (u64, Reply) {
        let mut waited = 0;
        loop {
            match sys.access(a, &mut Trace::default(), cycle) {
                Reply::Wait(cause) => {
                    assert_eq!(cause, REFRESH);
                    waited += 1;
                    cycle += 1;
                }
                r => return (waited, r),
            }
        }
    }

    #[test]
    fn a_dram_access_after_a_refresh_waits_two_clocks_once() {
        let mut sys = System::new(&[0; 0x400]);
        let rom = Access { kind: Kind::Fetch, addr: 0x200, byte: false, fc: 6, value: 0, rmw: false };
        let ram = Access { kind: Kind::Read, addr: 0xFF_0000, byte: false, fc: 5, value: 0, rmw: false };
        // the accesses start 2 clocks before their DTACK clock; the first refresh is at 148
        assert_eq!(answer(&mut sys, &rom, 100 + 2).0, 0, "before the first refresh");
        assert_eq!(answer(&mut sys, &rom, 147 + 2).0, 0);
        assert_eq!(answer(&mut sys, &ram, 150 + 2).0, 2, "the first access on or after it");
        assert_eq!(answer(&mut sys, &rom, 156 + 2).0, 0, "once");
        // three refreshes go by without an access: still one wait of 2
        assert_eq!(answer(&mut sys, &rom, 148 + 3 * 128 + 5 + 2).0, 2);
    }

    #[test]
    fn the_vdp_io_and_z80_areas_dont_wait_for_a_refresh() {
        let mut sys = System::new(&[0; 0x400]);
        sys.z80.write_busreq(0x0100);
        for addr in [0xC0_0008, 0xA1_0000, 0xA0_0000] {
            let a = Access { kind: Kind::Read, addr, byte: false, fc: 5, value: 0, rmw: false };
            assert_eq!(answer(&mut sys, &a, 148 + 2 + 128).0, 0, "{addr:06X}");
        }
        // and they don't count as the access the refresh delays: the next ROM access waits
        let rom = Access { kind: Kind::Fetch, addr: 0x200, byte: false, fc: 6, value: 0, rmw: false };
        assert_eq!(answer(&mut sys, &rom, 148 + 2 + 130).0, 2);
    }

    #[test]
    fn the_z80s_window_on_the_vdp_is_unmapped_for_the_68000() {
        let mut sys = System::new(&[0; 0x200]);
        sys.z80.write_busreq(0x0100);
        sys.z80.write_reset(0x0100);
        sys.open_bus = 0x1234;
        assert_eq!(read(&mut sys, 0xA0_7F11, true), 0x34, "open bus");
        assert!(sys.happened.unmapped.take().unwrap().contains("locks up"));
        assert_eq!(read(&mut sys, 0xA0_7F00, false), 0x1234);
        assert!(sys.happened.unmapped.is_some());
    }
}
