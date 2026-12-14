//! The 6507's bus (after the Stella Programmer's Guide's memory map): 13 address lines, so every
//! address is seen modulo $2000, and three chips told apart by A12, A9 and A7:
//!
//! | Lines              | What                                                        |
//! |--------------------|-------------------------------------------------------------|
//! | A12 = 1            | the cartridge: $1000-$1FFF (a 2 KB one seen twice)          |
//! | A12 = 0, A7 = 0    | the TIA: writes decode A0-A5, reads A0-A3                   |
//! | A12, A9 = 0, A7 = 1| the RIOT's 128 bytes of RAM (A0-A6), the zero page's top    |
//! | A12 = 0, A9, A7 = 1| the RIOT's ports and timer                                  |
//!
//! **Open bus.** The data bus keeps the last byte it carried. The TIA drives only bits 7-6 of its
//! reads; bits 5-0 are the bus's last byte, usually the instruction's operand (the address read).
//!
//! The bus owns the chips and steps them after each CPU cycle (`after_cpu`): the TIA's three colour
//! clocks, then the RIOT's cycle; every `timing::SAMPLE_CYCLES` cycles, the TIA's audio level is the
//! cycle's sample. The 6507 has no IRQ or NMI pin.

use super::input::Input;
use super::riot::Riot;
use super::tia::Tia;
use super::timing::SAMPLE_CYCLES;
use crate::mos6502::Mos6502Bus;
use crate::{Component, PagedMem, Reader, Writer};

/// The system around the CPU.
#[derive(Clone)]
pub struct Bus {
    pub tia: Tia,
    pub riot: Riot,
    pub input: Input,
    /// The cartridge's ROM, 2 or 4 KB (not machine state).
    pub rom: Vec<u8>,
    /// The last byte on the data bus.
    pub open: u8,
    /// The CPU cycle running (the cycles before it, counted from power-on).
    pub cycle: u64,
}

/// What an address selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoded {
    Cartridge(u16),
    Tia(u8),
    Ram(u8),
    Riot(u16),
}

/// The chip an address reaches.
pub fn decode(addr: u16) -> Decoded {
    let a = addr & 0x1FFF;
    if a & 0x1000 != 0 {
        Decoded::Cartridge(a & 0x0FFF)
    } else if a & 0x80 == 0 {
        Decoded::Tia(a as u8 & 0x3F)
    } else if a & 0x200 == 0 {
        Decoded::Ram(a as u8 & 0x7F)
    } else {
        Decoded::Riot(a & 0x2FF)
    }
}

impl Bus {
    /// The console with the cartridge `rom` (2 or 4 KB).
    pub fn new(rom: Vec<u8>) -> Bus {
        Bus { tia: Tia::new(), riot: Riot::new(), input: Input::default(), rom, open: 0, cycle: 0 }
    }

    fn rom_byte(&self, a: u16) -> u8 {
        self.rom[a as usize & (self.rom.len() - 1)]
    }

    /// The chips' share of the cycle, after the CPU's access.
    pub fn after_cpu(&mut self) {
        self.tia.step(&self.input);
        self.riot.step(&self.input);
        if (self.cycle + 1).is_multiple_of(SAMPLE_CYCLES) {
            let s = self.tia.audio.sample(&self.tia.regs);
            self.tia.sample = Some((s, s));
        }
        self.cycle += 1;
    }

    fn read_at(&mut self, addr: u16) -> u8 {
        match decode(addr) {
            Decoded::Riot(a) => self.riot.read(a, &self.input),
            _ => self.peek_at(addr),
        }
    }

    /// A read without side effects.
    pub fn peek_at(&self, addr: u16) -> u8 {
        match decode(addr) {
            Decoded::Cartridge(a) => self.rom_byte(a),
            Decoded::Tia(a) => self.tia.read(a, &self.input) | (self.open & 0x3F),
            Decoded::Ram(a) => self.riot.ram.read8(a as usize),
            Decoded::Riot(a) => self.riot.peek(a, &self.input),
        }
    }
}

impl Mos6502Bus for Bus {
    fn read(&mut self, addr: u16) -> u8 {
        let v = self.read_at(addr);
        self.open = v;
        v
    }

    fn write(&mut self, addr: u16, v: u8) {
        self.open = v;
        match decode(addr) {
            Decoded::Cartridge(_) => {}
            Decoded::Tia(a) => self.tia.write(a, v),
            Decoded::Ram(a) => self.riot.ram.write8(a as usize, v),
            Decoded::Riot(a) => self.riot.write(a, v),
        }
    }

    /// WSYNC holds RDY low until the line ends.
    fn rdy(&self) -> bool {
        !self.tia.wsync
    }

    fn irq(&self) -> bool {
        false
    }

    fn nmi(&self) -> bool {
        false
    }

    fn peek(&self, addr: u16) -> u8 {
        self.peek_at(addr)
    }
}

impl Component for Bus {
    fn save(&self, w: &mut Writer) {
        self.tia.save(w);
        self.riot.save(w);
        self.input.save(w);
        w.u8(self.open);
        w.u64(self.cycle);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.tia.restore(r);
        self.riot.restore(r);
        self.input.restore(r);
        self.open = r.u8();
        self.cycle = r.u64();
    }
}

impl Bus {
    /// RIOT RAM, then the frame.
    pub fn memories(&self) -> Vec<&PagedMem> {
        let mut m = vec![&self.riot.ram];
        m.extend(self.tia.memories());
        m
    }

    pub fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        let mut m = vec![&mut self.riot.ram];
        m.extend(self.tia.memories_mut());
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_13_bit_map() {
        assert_eq!(decode(0xF000), Decoded::Cartridge(0));
        assert_eq!(decode(0x1FFC), Decoded::Cartridge(0xFFC));
        assert_eq!(decode(0x0009), Decoded::Tia(9));
        assert_eq!(decode(0x0049), Decoded::Tia(9));
        assert_eq!(decode(0x0080), Decoded::Ram(0));
        assert_eq!(decode(0x01FF), Decoded::Ram(0x7F), "the stack page is RAM too");
        assert_eq!(decode(0x0284), Decoded::Riot(0x284));
        assert_eq!(decode(0x2280), Decoded::Riot(0x280), "A13-A15 aren't wired");
    }

    #[test]
    fn a_2k_cartridge_is_seen_twice_and_tia_reads_keep_the_open_bus() {
        let mut rom = vec![0; 0x800];
        rom[0x7FC] = 0x12;
        let mut b = Bus::new(rom);
        assert_eq!(b.read(0xFFFC), 0x12);
        assert_eq!(b.read(0xF7FC), 0x12);
        b.open = 0x3D;
        // CXM0P with no collision: the open bus's bits 5-0
        assert_eq!(b.read(0x0000), 0x3D);
        b.tia.collisions[0] = 0x80;
        b.open = 0xFF;
        assert_eq!(b.read(0x0030), 0xBF);
    }
}
