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
        }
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
        self.apu.tick();
        self.cycle += 1;
    }
}

impl Mos6502Bus for Bus {
    fn read(&mut self, addr: u16) -> u8 {
        let v = match addr {
            0x0000..=0x1FFF => self.ram.read8(addr as usize & 0x7FF),
            0x2000..=0x3FFF => self.ppu.cpu_read(addr & 7, &mut self.cart, self.cycle),
            // inside the 2A03: the external bus keeps its byte
            0x4015 => return self.apu.read_status(self.open),
            0x4016 | 0x4017 => self.pads.read(addr as usize & 1) | (self.open & 0xE0),
            0x4000..=0x401F => self.open,
            _ => self.cart.cpu_read(addr).unwrap_or(self.open),
        };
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
            0x4014 => {}
            0x4016 => self.pads.write(v),
            0x4000..=0x4017 => self.apu.write(addr, v),
            0x4018..=0x401F => {}
            _ => self.mapper_changed = self.cart.cpu_write(addr, v, self.cycle),
        }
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
            0x4015 => self.open & 0x20,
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
    }

    fn restore(&mut self, r: &mut Reader) {
        self.ppu.restore(r);
        self.apu.restore(r);
        self.pads.restore(r);
        self.cart.restore(r);
        self.open = r.u8();
        self.cycle = r.u64();
        self.mapper_changed = r.bool();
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
