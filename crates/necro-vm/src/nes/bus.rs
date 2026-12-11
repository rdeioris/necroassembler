//! The CPU's memory map (after the NESdev wiki's "CPU memory map" and "Open bus behavior"):
//!
//! | Addresses     | What                                                                     |
//! |---------------|--------------------------------------------------------------------------|
//! | $0000-$07FF   | 2 KB of RAM, mirrored three times up to $1FFF (11 address lines)          |
//! | $2000-$2007   | the PPU's registers, mirrored every 8 bytes up to $3FFF                   |
//! | $4000-$4013   | the APU's channels (write-only)                                          |
//! | $4014         | OAM DMA (write)                                                          |
//! | $4015         | the APU's status (read) and channel enables (write)                      |
//! | $4016         | pad 1 (read); the pads' strobe (write)                                   |
//! | $4017         | pad 2 (read); the APU's frame counter (write)                            |
//! | $4018-$401F   | the 2A03's test registers, disabled: open bus                            |
//! | $4020-$FFFF   | the cartridge: PRG RAM at $6000, PRG ROM at $8000 through the mapper      |
//!
//! **Open bus.** The CPU's data bus keeps the last byte it carried, so a read nothing answers
//! returns it (often the high byte of the address just read, the instruction's operand). Every read
//! and write sets it, but a read of $4015: that register is inside the 2A03, and the NESdev wiki's
//! "APU" page says its read isn't seen on the external bus. Of $4016/$4017 the pads drive bits 0-4;
//! bits 5-7 are the open bus's.
//!
//! The bus also owns the chips, so it steps them after each CPU cycle (`after_cpu`): the PPU's three
//! dots, then the APU.
//!
//! **OAM DMA** (after the NESdev wiki's "DMA"). A write to $4014 schedules a copy of the 256 bytes
//! of page XX00 to $2004. From the next cycle the bus holds RDY low, which halts the CPU on its next
//! read cycle (writes go on: the NMOS 6502 doesn't stop on them). On each cycle the CPU is halted
//! (`Tick::Stalled`), `dma_cycle` does the DMA's work: first a halt cycle, then an alignment cycle
//! if this cycle isn't a get cycle (`timing::GET_PARITY`), then 256 get/put pairs (a read of
//! the page, a write to $2004), 513 or 514 cycles in all. The halt and alignment cycles do no
//! transfer, and on them the halted CPU's read goes out on the bus again (the wiki's examples
//! show it reading its address there), side effects included. The DMA's reads and writes are on
//! the CPU's bus too, so they set the open bus.
//!
//! **DMC DMA** fetches the DMC's sample bytes (`apu::dmc`). From the cycle the DMC asks for it,
//! RDY is low; on the cycles the CPU is halted it runs a halt cycle, a dummy cycle, an alignment
//! cycle if the next isn't a get cycle, then the get: 3 cycles for a load DMA (which halts on a get
//! cycle), 4 for a reload (on a put cycle). Both DMAs run side by side: the DMC's get takes the bus
//! from an OAM get, which then needs an alignment cycle, so a DMC fetch during OAM DMA costs about 2
//! cycles (1 or 3 near its end, as the wiki says, falls out of the same rules). On a cycle where
//! neither DMA uses the bus, the halted CPU's read repeats, so a halt on a $2007 read reads it
//! again (losing a byte of the buffer). The standard pads clock once per run of reads of their
//! register on consecutive cycles (the wiki: the NES-001 controller "sees only one clock" for
//! contiguous reads), so repeated $4016/$4017 reads don't clock them. When the DMC's playback stops
//! before its get, the DMA stops at once (the wiki's one-cycle aborted DMA is not emulated).

use super::apu::Apu;
use super::mapper::Cartridge;
use super::pad::Pads;
use super::ppu::Ppu;
use super::timing::DOTS_PER_CPU;
use crate::mos6502::Mos6502Bus;
use crate::{Component, PagedMem, Reader, Writer};

/// The system around the CPU.
#[derive(Clone)]
pub struct Bus {
    /// The 2 KB of work RAM.
    pub ram: PagedMem,
    pub ppu: Ppu,
    pub apu: Apu,
    pub pads: Pads,
    pub cart: Cartridge,
    /// The last byte on the CPU's data bus.
    pub open: u8,
    /// The CPU cycle running (the cycles before it, counted from power-on).
    pub cycle: u64,
    /// The last write changed a mapper's bank or mirroring (for the `mapper` lane and breakpoint).
    pub mapper_changed: bool,
    pub oam_dma: OamDma,
    /// The DMC DMA's progress: its halt and dummy cycles are done.
    pub dmc_halted: bool,
    pub dmc_dummy: bool,
    /// The cycle and address of the last read, for the pads' contiguous reads.
    pub last_read: (u64, u16),
}

/// An OAM DMA's progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OamDma {
    /// A DMA is scheduled or running: RDY is low.
    pub active: bool,
    /// The source page (the high byte of its address).
    pub page: u8,
    /// The halt cycle is done.
    pub halted: bool,
    /// Gets and puts done (0-512): an even count waits for a get, an odd one for a put.
    pub done: u16,
    /// The byte the last get read.
    pub data: u8,
}

/// What a DMA cycle did, for the lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaCycle {
    Halt,
    Dummy,
    Align,
    Get(u16),
    Put,
}

/// What each DMA did on a halted cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaWork {
    pub dmc: Option<DmaCycle>,
    pub oam: Option<DmaCycle>,
}

impl DmaWork {
    /// The stall lane's cause.
    pub fn cause(&self) -> &'static str {
        match (self.dmc, self.oam) {
            (Some(_), Some(_)) => "DMC DMA and OAM DMA",
            (Some(_), None) => "DMC DMA",
            _ => "OAM DMA",
        }
    }
}

impl Bus {
    pub fn new(cart: Cartridge) -> Bus {
        let four_screen = cart.header_mirroring == super::mapper::Mirroring::FourScreen;
        Bus {
            ram: PagedMem::new(0x800),
            ppu: Ppu::new(four_screen),
            apu: Apu::new(),
            pads: Pads::default(),
            cart,
            open: 0,
            cycle: 0,
            mapper_changed: false,
            oam_dma: OamDma::default(),
            dmc_halted: false,
            dmc_dummy: false,
            last_read: (u64::MAX, 0),
        }
    }

    /// The DMC wants its DMA now.
    fn dmc_due(&self) -> bool {
        matches!(self.apu.dmc.dma_at, Some(at) if self.cycle >= at)
    }

    /// The DMAs' work on a cycle the CPU is halted, `addr` being the read the CPU holds.
    pub fn dma_cycle(&mut self, addr: u16) -> DmaWork {
        use super::timing::GET_PARITY;
        let get = self.cycle % 2 == GET_PARITY;
        let mut work = DmaWork::default();
        let mut bus_used = false;
        if self.apu.dmc.dma_at.is_none() {
            (self.dmc_halted, self.dmc_dummy) = (false, false);
        }
        if self.dmc_due() {
            work.dmc = Some(if !self.dmc_halted {
                self.dmc_halted = true;
                DmaCycle::Halt
            } else if !self.dmc_dummy {
                self.dmc_dummy = true;
                DmaCycle::Dummy
            } else if !get {
                DmaCycle::Align
            } else {
                let from = self.apu.dmc.dma_addr();
                let byte = self.read(from);
                self.apu.dmc.fill(byte);
                (self.dmc_halted, self.dmc_dummy) = (false, false);
                bus_used = true;
                DmaCycle::Get(from)
            });
        }
        let d = self.oam_dma;
        if d.active {
            work.oam = Some(if !d.halted {
                self.oam_dma.halted = true;
                DmaCycle::Halt
            } else if d.done.is_multiple_of(2) {
                if get && !bus_used {
                    let from = ((d.page as u16) << 8) | (d.done / 2);
                    self.oam_dma.data = self.read(from);
                    self.oam_dma.done += 1;
                    bus_used = true;
                    DmaCycle::Get(from)
                } else {
                    DmaCycle::Align
                }
            } else {
                self.write(0x2004, d.data);
                self.oam_dma.done += 1;
                if self.oam_dma.done == 512 {
                    self.oam_dma.active = false;
                }
                bus_used = true;
                DmaCycle::Put
            });
        }
        if !bus_used {
            self.read(addr);
        }
        work
    }

    /// The chips' share of the CPU cycle that just ran: the PPU's three dots, then the APU. The NMI
    /// line the CPU sees next is the PPU's after the first dot (see `ppu`'s module doc).
    pub fn after_cpu(&mut self) {
        for dot in 0..DOTS_PER_CPU {
            self.ppu.step(&mut self.cart);
            if dot == 0 {
                self.ppu.sample_nmi();
            }
        }
        self.apu.tick(self.cycle);
        self.cycle += 1;
    }
}

impl Mos6502Bus for Bus {
    fn read(&mut self, addr: u16) -> u8 {
        let v = match addr {
            0x0000..=0x1FFF => self.ram.read8(addr as usize & 0x7FF),
            0x2000..=0x3FFF => self.ppu.cpu_read(addr & 7, &mut self.cart, self.cycle),
            // inside the 2A03: the external bus keeps its byte
            0x4015 => {
                self.last_read = (self.cycle, addr);
                return self.apu.read_status(self.open);
            }
            0x4016 | 0x4017 => {
                // a pad clocks once per run of reads on consecutive cycles
                let n = addr as usize & 1;
                let bit = if self.last_read == (self.cycle.wrapping_sub(1), addr) {
                    self.pads.peek(n)
                } else {
                    self.pads.read(n)
                };
                bit | (self.open & 0xE0)
            }
            0x4000..=0x401F => self.open,
            _ => self.cart.cpu_read(addr).unwrap_or(self.open),
        };
        self.last_read = (self.cycle, addr);
        self.open = v;
        v
    }

    fn write(&mut self, addr: u16, v: u8) {
        self.open = v;
        self.mapper_changed = false;
        match addr {
            0x0000..=0x1FFF => self.ram.write8(addr as usize & 0x7FF, v),
            0x2000..=0x3FFF => self.ppu.cpu_write(addr & 7, v, &mut self.cart, self.cycle),
            // OAM DMA comes with the sprites
            0x4014 => self.oam_dma = OamDma { active: true, page: v, ..OamDma::default() },
            0x4016 => self.pads.write(v),
            0x4000..=0x4017 => self.apu.write(addr, v, self.cycle),
            0x4018..=0x401F => {}
            _ => self.mapper_changed = self.cart.cpu_write(addr, v, self.cycle),
        }
    }

    fn rdy(&self) -> bool {
        !self.oam_dma.active && !self.dmc_due()
    }

    fn irq(&self) -> bool {
        self.apu.irq()
    }

    fn nmi(&self) -> bool {
        self.ppu.nmi()
    }

    fn peek(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x1FFF => self.ram.read8(addr as usize & 0x7FF),
            0x2000..=0x3FFF => self.ppu.peek(addr & 7, &self.cart),
            0x4015 => self.apu.peek_status(self.open),
            0x4016 | 0x4017 => self.pads.peek(addr as usize & 1) | (self.open & 0xE0),
            0x4000..=0x401F => self.open,
            _ => self.cart.cpu_read(addr).unwrap_or(self.open),
        }
    }
}

impl Component for Bus {
    fn save(&self, w: &mut Writer) {
        self.ppu.save(w);
        self.apu.save(w);
        self.pads.save(w);
        self.cart.save(w);
        w.u8(self.open);
        w.u64(self.cycle);
        w.bool(self.mapper_changed);
        let d = self.oam_dma;
        for b in [d.active, d.halted] {
            w.bool(b);
        }
        w.u8(d.page);
        w.u16(d.done);
        w.u8(d.data);
        w.bool(self.dmc_halted);
        w.bool(self.dmc_dummy);
        w.u64(self.last_read.0);
        w.u16(self.last_read.1);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.ppu.restore(r);
        self.apu.restore(r);
        self.pads.restore(r);
        self.cart.restore(r);
        self.open = r.u8();
        self.cycle = r.u64();
        self.mapper_changed = r.bool();
        self.oam_dma = OamDma { active: r.bool(), halted: r.bool(), page: r.u8(), done: r.u16(), data: r.u8() };
        self.dmc_halted = r.bool();
        self.dmc_dummy = r.bool();
        self.last_read = (r.u64(), r.u16());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bus() -> Bus {
        let mut f = b"NES\x1A\x01\x01\x00\x00".to_vec();
        f.resize(16, 0);
        f.extend((0..0x4000u32).map(|a| (a >> 8) as u8));
        f.resize(16 + 0x4000 + 0x2000, 0);
        Bus::new(Cartridge::from_ines(&f).unwrap())
    }

    #[test]
    fn ram_is_mirrored_to_1fff() {
        let mut b = bus();
        b.write(0x0123, 0x55);
        for a in [0x0123, 0x0923, 0x1123, 0x1923] {
            assert_eq!(b.read(a), 0x55, "{a:04X}");
        }
        b.write(0x1FFF, 0x66);
        assert_eq!(b.read(0x07FF), 0x66);
    }

    #[test]
    fn the_ppu_registers_are_mirrored_every_8_bytes() {
        let mut b = bus();
        b.write(0x3FFB, 0x12);
        assert_eq!(b.ppu.oam_addr, 0x12, "$3FFB is OAMADDR");
        b.write(0x200C, 0x34);
        assert_eq!(b.ppu.oam.read8(0x12), 0x34, "$200C is OAMDATA");
        assert_eq!(b.read(0x2FF3), 0x34, "$2FF3 is OAMADDR, write-only: the PPU's I/O latch");
    }

    #[test]
    fn nrom_16_kb_is_seen_twice_and_unmapped_reads_are_open_bus() {
        let mut b = bus();
        assert_eq!(b.read(0x8123), 0x01);
        assert_eq!(b.read(0xC123), 0x01);
        assert_eq!(b.read(0xFF00), 0x3F);
        assert_eq!(b.read(0x5000), 0x3F, "nothing at $5000: the last byte read");
        assert_eq!(b.read(0x4000), 0x3F, "the APU's registers are write-only");
        b.write(0x6000, 0x99);
        assert_eq!(b.read(0x6000), 0x99, "PRG RAM");
    }

    #[test]
    fn the_halt_and_alignment_cycles_read_the_held_address_again() {
        let mut b = bus();
        b.write(0x4014, 0x80);
        assert!(!b.rdy());
        // a halt held on a $2002 read: the read happens, clearing the vertical blank flag
        b.ppu.status = 0x80;
        b.cycle = 10;
        assert_eq!(b.dma_cycle(0x2002).oam, Some(DmaCycle::Halt));
        assert_eq!(b.ppu.status & 0x80, 0);
        assert_eq!(b.open & 0x80, 0x80, "the flag read went out on the bus");
        // cycle 11 isn't a get cycle: alignment, the same read again
        b.cycle = 11;
        b.ppu.status = 0x80;
        assert_eq!(b.dma_cycle(0x2002).oam, Some(DmaCycle::Align));
        assert_eq!(b.ppu.status & 0x80, 0);
        b.cycle = 12;
        assert_eq!(b.dma_cycle(0x2002).oam, Some(DmaCycle::Get(0x8000)));
        assert_eq!(b.open, 0x00, "the get read PRG $8000");
        b.cycle = 13;
        assert_eq!(b.dma_cycle(0x2002).oam, Some(DmaCycle::Put));
        assert_eq!(b.ppu.oam_addr, 1);
    }

    #[test]
    fn the_pads_drive_bits_0_to_4_and_4015_leaves_the_bus_alone() {
        let mut b = bus();
        b.pads.set(0, 1);
        b.write(0x4016, 1);
        b.write(0x4016, 0);
        b.read(0x8000 + 0x4000 - 1); // the bus holds $3F
        assert_eq!(b.read(0x4016), 0x21);
        assert_eq!(b.read(0x4017), 0x20);
        assert_eq!(b.read(0x4015), 0x20);
        assert_eq!(b.open, 0x20, "a $4015 read is not on the external bus");
    }
}
