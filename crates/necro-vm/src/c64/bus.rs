//! The C64's bus ("Mapping the Commodore 64"; the C64 Programmer's Reference Guide, the memory
//! map): 64 KB of RAM under three ROMs and the I/O, chosen by the 6510's port through the PLA.
//!
//! **The 6510's port.** $00 is its direction register (1 = output), $01 its data. The lines that
//! matter here are bit 0 LORAM, bit 1 HIRAM and bit 2 CHAREN; as inputs they are pulled high, so
//! a line is its data bit when an output and 1 otherwise (at power-on, $00 = 0: all three high).
//! Bits 3-5 drive the cassette (bit 4, the sense switch, reads 1: no button pressed). A read of $01
//! gives the data bits of the outputs and the inputs' levels: 1 for bits 0-2 and 4, ESTIMATE 0 for
//! bits 3 and 5-7 (bits 6-7 aren't pins: on the chip they hold what was last written for a while,
//! not modelled). A write to $00 or $01 also writes the RAM under it, with the floating bus's byte
//! (ESTIMATE: the CPU doesn't drive the data bus for its own port; the byte is the last on the bus).
//!
//! **The PLA** (the cartridge's GAME and EXROM inactive: the 8 modes of the 3 lines):
//!
//! | CHAREN HIRAM LORAM | $A000-$BFFF | $D000-$DFFF | $E000-$FFFF |
//! |--------------------|-------------|-------------|-------------|
//! | x 0 0              | RAM         | RAM         | RAM         |
//! | 0 0 1              | RAM         | CHARGEN     | RAM         |
//! | 0 1 0              | RAM         | CHARGEN     | KERNAL      |
//! | 0 1 1              | BASIC       | CHARGEN     | KERNAL      |
//! | 1 0 1              | RAM         | I/O         | RAM         |
//! | 1 1 0              | RAM         | I/O         | KERNAL      |
//! | 1 1 1              | BASIC       | I/O         | KERNAL      |
//!
//! A write where a ROM is seen goes to the RAM under it (CHARGEN's included); a write to the I/O
//! goes to the I/O only. The VIC-II sees neither the ROMs nor the I/O: it sees the RAM in 16 KB
//! banks (CIA 2's PA0-1, inverted), with the character ROM at $1000-$1FFF of banks 0 and 2
//! (`Memory::vic_read`).
//!
//! **The I/O area**, $D000-$DFFF:
//!
//! | Addresses   | What                                                                   |
//! |-------------|------------------------------------------------------------------------|
//! | $D000-$D3FF | the VIC-II, its 64 registers mirrored                                  |
//! | $D400-$D7FF | the SID, its 32 registers mirrored                                     |
//! | $D800-$DBFF | the colour RAM: 1 K of 4 bits; the high nibble reads the floating bus   |
//! | $DC00-$DCFF | CIA 1, its 16 registers mirrored                                       |
//! | $DD00-$DDFF | CIA 2, the same                                                        |
//! | $DE00-$DFFF | I/O 1 and I/O 2, the expansion port's: nothing; reads float            |
//!
//! **The floating bus** (`float`) is the last byte on the data bus: the byte the VIC-II fetched in
//! the cycle's phase 1, then the CPU's access if it made one. So a read of the open bus or the
//! colour RAM's high nibble gives the VIC's byte, as on the machine.
//!
//! **A cycle** (`C64::tick`): `before_cpu` (the VIC-II's phase 1: its fetch and BA, which is the
//! CPU's RDY), the CPU's access in phase 2 (or, with BA low and the CPU held, the VIC's own phase-2
//! access, which `after_cpu` makes), then `after_cpu`: the VIC-II's step, the CIAs' tick (with the
//! TOD's 50 Hz pulse), the SID's (its sample every 22 cycles). **The interrupt lines**: IRQ is CIA
//! 1's /IRQ or the VIC-II's; NMI is CIA 2's.

use super::cia::Cia;
use super::keyboard::Keyboard;
use super::sid::Sid;
use super::stub;
use super::timing::{CPU_HZ, TOD_HZ};
use super::vic::Vic;
use crate::mos6502::Mos6502Bus;
use crate::{Component, PagedMem, Reader, Writer};

/// RAM's size.
pub const RAM_SIZE: usize = 0x1_0000;
/// The colour RAM's size: 1 K nibbles.
pub const COLOUR_SIZE: usize = 0x400;

/// What the CPU sees in one of the PLA's switched areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// The RAM under it.
    Ram,
    /// The BASIC ROM ($A000-$BFFF).
    Basic,
    /// The KERNAL ROM ($E000-$FFFF).
    Kernal,
    /// The character ROM ($D000-$DFFF).
    Chargen,
    /// The I/O chips and the colour RAM ($D000-$DFFF).
    Io,
}

/// What $A000-$BFFF, $D000-$DFFF and $E000-$FFFF are for the port's lines (bit 0 LORAM, bit 1
/// HIRAM, bit 2 CHAREN).
pub fn banking(lines: u8) -> [Area; 3] {
    let (loram, hiram, charen) = (lines & 1 != 0, lines & 2 != 0, lines & 4 != 0);
    let basic = if loram && hiram { Area::Basic } else { Area::Ram };
    let d000 = match (loram || hiram, charen) {
        (false, _) => Area::Ram,
        (true, false) => Area::Chargen,
        (true, true) => Area::Io,
    };
    let kernal = if hiram { Area::Kernal } else { Area::Ram };
    [basic, d000, kernal]
}

/// The 6510's I/O port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Port {
    /// $00: 1 = output.
    pub ddr: u8,
    /// $01: the output register.
    pub data: u8,
}

impl Port {
    /// The pins' levels as inputs: LORAM, HIRAM and CHAREN pulled up, the cassette sense open.
    const INPUTS: u8 = 0x17;

    /// What a read of $01 gives.
    pub fn read(&self) -> u8 {
        (self.data & self.ddr) | (Self::INPUTS & !self.ddr)
    }

    /// LORAM, HIRAM and CHAREN as the PLA sees them (bits 0-2).
    pub fn lines(&self) -> u8 {
        self.read() & 7
    }
}

/// The memories and ROMs, apart from the chips so the VIC-II can read them while the bus owns it.
#[derive(Clone)]
pub struct Memory {
    pub ram: PagedMem,
    /// 1 K nibbles, each in a byte's low half.
    pub colour: PagedMem,
    /// The ROMs (not machine state): the given ones or the stubs.
    pub kernal: Vec<u8>,
    pub basic: Vec<u8>,
    pub chargen: Vec<u8>,
}

impl Memory {
    /// The byte the VIC-II reads at `addr` (14 bits) of bank `bank` (0-3): the RAM, or the
    /// character ROM at $1000-$1FFF of banks 0 and 2.
    pub fn vic_read(&self, bank: u8, addr: u16) -> u8 {
        let addr = addr & 0x3FFF;
        if bank & 1 == 0 && addr & 0x3000 == 0x1000 {
            self.chargen[(addr & 0x0FFF) as usize]
        } else {
            self.ram.read8(((bank as usize & 3) << 14) | addr as usize)
        }
    }

    /// The colour RAM's nibble the VIC-II reads with a screen code (10 bits of address).
    pub fn vic_colour(&self, addr: u16) -> u8 {
        self.colour.read8((addr & 0x3FF) as usize) & 0x0F
    }
}

/// The system around the CPU.
#[derive(Clone)]
pub struct Bus {
    pub mem: Memory,
    pub port: Port,
    pub cia1: Cia,
    pub cia2: Cia,
    pub vic: Vic,
    pub sid: Sid,
    pub keyboard: Keyboard,
    /// The last byte on the data bus.
    pub float: u8,
    /// The TOD input's phase: `TOD_HZ` added a cycle, a pulse each time it passes `CPU_HZ`.
    pub mains: u64,
    /// The CPU cycle running (the cycles before it, counted from power-on).
    pub cycle: u64,
}

impl Bus {
    /// The machine with these ROMs (`stub` sizes), its RAM clear.
    pub fn new(kernal: Vec<u8>, basic: Vec<u8>, chargen: Vec<u8>) -> Bus {
        let sizes = (kernal.len(), basic.len(), chargen.len());
        assert_eq!(sizes, (stub::KERNAL_SIZE, stub::BASIC_SIZE, stub::CHARGEN_SIZE));
        Bus {
            mem: Memory {
                ram: PagedMem::new(RAM_SIZE),
                colour: PagedMem::new(COLOUR_SIZE),
                kernal,
                basic,
                chargen,
            },
            port: Port::default(),
            cia1: Cia::new(),
            cia2: Cia::new(),
            vic: Vic::new(),
            sid: Sid::default(),
            keyboard: Keyboard::default(),
            float: 0,
            mains: 0,
            cycle: 0,
        }
    }

    /// The VIC-II's 16 KB bank: CIA 2's PA0-1, inverted.
    pub fn vic_bank(&self) -> u8 {
        !self.cia2.pa_out() & 3
    }

    /// What the CPU sees in the three switched areas now.
    pub fn banking(&self) -> [Area; 3] {
        banking(self.port.lines())
    }

    /// The VIC-II's phase 1 and BA, before the CPU's access: its fetch is the floating bus's byte.
    pub fn before_cpu(&mut self) {
        let bank = self.vic_bank();
        self.float = self.vic.phase1(&self.mem, bank);
    }

    /// The chips' share of the cycle, after the CPU's access.
    pub fn after_cpu(&mut self) {
        let bank = self.vic_bank();
        self.vic.step(&self.mem, bank, self.float);
        self.mains += TOD_HZ;
        let pulse = self.mains >= CPU_HZ;
        if pulse {
            self.mains -= CPU_HZ;
        }
        self.cia1.tick(pulse);
        self.cia2.tick(pulse);
        self.sid.clock();
        self.cycle += 1;
    }

    /// CIA 1's port pins: what it drives, the joysticks and the keyboard matrix.
    pub fn cia1_pins(&self) -> (u8, u8) {
        self.keyboard.pins(self.cia1.pa_out(), self.cia1.pb_out())
    }

    /// CIA 2's port pins. Port A: PA0-5 as driven; PA6 and PA7 read the serial bus's CLK and DATA
    /// lines, which only the C64 pulls (PA4 and PA5 through inverters: nothing else is plugged in).
    /// Port B, the user port: as driven.
    pub fn cia2_pins(&self) -> (u8, u8) {
        let pa = self.cia2.pa_out();
        let lines = (!pa >> 4 & 3) << 6;
        ((pa & 0x3F) | lines, self.cia2.pb_out())
    }

    /// The I/O area's byte at `a`, without side effects.
    fn io_peek(&self, a: u16) -> u8 {
        let reg = a as u8;
        match a & 0x0F00 {
            0x000..=0x300 => self.vic.peek(reg),
            0x400..=0x700 => self.sid.peek(reg),
            0x800..=0xB00 => (self.float & 0xF0) | self.mem.vic_colour(a),
            0xC00 => self.cia1.peek(reg, if reg & 1 == 0 { self.cia1_pins().0 } else { self.cia1_pins().1 }),
            0xD00 => self.cia2.peek(reg, if reg & 1 == 0 { self.cia2_pins().0 } else { self.cia2_pins().1 }),
            _ => self.float,
        }
    }

    fn io_read(&mut self, a: u16) -> u8 {
        let reg = a as u8;
        match a & 0x0F00 {
            0x000..=0x300 => self.vic.read(reg),
            0x400..=0x700 => self.sid.read(reg),
            0xC00 => {
                let (pa, pb) = self.cia1_pins();
                self.cia1.read(reg, if reg & 1 == 0 { pa } else { pb })
            }
            0xD00 => {
                let (pa, pb) = self.cia2_pins();
                self.cia2.read(reg, if reg & 1 == 0 { pa } else { pb })
            }
            _ => self.io_peek(a),
        }
    }

    fn io_write(&mut self, a: u16, v: u8) {
        let reg = a as u8;
        match a & 0x0F00 {
            0x000..=0x300 => self.vic.write(reg, v),
            0x400..=0x700 => self.sid.write(reg, v),
            0x800..=0xB00 => self.mem.colour.write8((a & 0x3FF) as usize, v & 0x0F),
            0xC00 => self.cia1.write(reg, v),
            0xD00 => self.cia2.write(reg, v),
            _ => {}
        }
    }

    /// The CPU's view of `a` without side effects.
    pub fn peek_at(&self, a: u16) -> u8 {
        let [basic, d000, kernal] = self.banking();
        match a {
            0x0000 => self.port.ddr,
            0x0001 => self.port.read(),
            0xA000..=0xBFFF if basic == Area::Basic => self.mem.basic[(a - 0xA000) as usize],
            0xD000..=0xDFFF if d000 == Area::Io => self.io_peek(a),
            0xD000..=0xDFFF if d000 == Area::Chargen => self.mem.chargen[(a - 0xD000) as usize],
            0xE000..=0xFFFF if kernal == Area::Kernal => self.mem.kernal[(a - 0xE000) as usize],
            _ => self.mem.ram.read8(a as usize),
        }
    }

    /// What a snapshot keeps of the memories (not the ROMs): the RAM, the colour RAM and the
    /// VIC-II's frame.
    pub fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.mem.ram, &self.mem.colour, &self.vic.frame]
    }

    /// The same, to restore them.
    pub fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.mem.ram, &mut self.mem.colour, &mut self.vic.frame]
    }
}

impl Mos6502Bus for Bus {
    fn read(&mut self, a: u16) -> u8 {
        let v = if (0xD000..=0xDFFF).contains(&a) && self.banking()[1] == Area::Io {
            self.io_read(a)
        } else {
            self.peek_at(a)
        };
        self.float = v;
        v
    }

    fn write(&mut self, a: u16, v: u8) {
        match a {
            0x0000 | 0x0001 => {
                if a == 0 {
                    self.port.ddr = v;
                } else {
                    self.port.data = v;
                }
                self.mem.ram.write8(a as usize, self.float);
            }
            0xD000..=0xDFFF if self.banking()[1] == Area::Io => self.io_write(a, v),
            _ => self.mem.ram.write8(a as usize, v),
        }
        self.float = v;
    }

    fn rdy(&self) -> bool {
        self.vic.ba()
    }

    fn irq(&self) -> bool {
        self.cia1.irq || self.vic.irq()
    }

    fn nmi(&self) -> bool {
        self.cia2.irq
    }

    fn peek(&self, a: u16) -> u8 {
        self.peek_at(a)
    }
}

impl Component for Bus {
    fn save(&self, w: &mut Writer) {
        w.u8(self.port.ddr);
        w.u8(self.port.data);
        self.cia1.save(w);
        self.cia2.save(w);
        self.vic.save(w);
        self.sid.save(w);
        self.keyboard.save(w);
        w.u8(self.float);
        w.u64(self.mains);
        w.u64(self.cycle);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.port.ddr = r.u8();
        self.port.data = r.u8();
        self.cia1.restore(r);
        self.cia2.restore(r);
        self.vic.restore(r);
        self.sid.restore(r);
        self.keyboard.restore(r);
        self.float = r.u8();
        self.mains = r.u64();
        self.cycle = r.u64();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bus() -> Bus {
        let mut kernal = stub::kernal(0x0801);
        kernal[0] = 0x4B; // $E000, to tell the KERNAL from the RAM
        let mut basic = stub::basic();
        basic[0x1FFF] = 0xBA; // $BFFF
        Bus::new(kernal, basic, stub::chargen())
    }

    #[test]
    fn the_banking_table_for_the_8_port_values() {
        use Area::*;
        let table = [
            [Ram, Ram, Ram],
            [Ram, Chargen, Ram],
            [Ram, Chargen, Kernal],
            [Basic, Chargen, Kernal],
            [Ram, Ram, Ram],
            [Ram, Io, Ram],
            [Ram, Io, Kernal],
            [Basic, Io, Kernal],
        ];
        for (lines, want) in table.iter().enumerate() {
            assert_eq!(banking(lines as u8), *want, "lines {lines}");
            // through the port, the RAM holding a marker under each area
            let mut b = bus();
            b.mem.ram.write8(0xBFFF, 0x11);
            b.mem.ram.write8(0xD000, 0x22);
            b.mem.ram.write8(0xE000, 0x33);
            b.write(0x0000, 0x07);
            b.write(0x0001, lines as u8);
            let got = [b.read(0xBFFF), b.read(0xD000), b.read(0xE000)];
            let expected = [
                if want[0] == Basic { 0xBA } else { 0x11 },
                match want[1] {
                    Ram => 0x22,
                    Chargen => stub::chargen()[0],
                    _ => b.vic.peek(0),
                },
                if want[2] == Kernal { 0x4B } else { 0x33 },
            ];
            assert_eq!(got, expected, "lines {lines}");
            // writes under ROM go to the RAM
            b.write(0xBFFF, 0x44);
            b.write(0xE000, 0x55);
            assert_eq!((b.mem.ram.read8(0xBFFF), b.mem.ram.read8(0xE000)), (0x44, 0x55));
            b.write(0xD000, 0x66);
            assert_eq!(b.mem.ram.read8(0xD000) == 0x66, want[1] != Io, "lines {lines}");
        }
    }

    #[test]
    fn the_port_pulls_its_inputs_high() {
        let mut b = bus();
        assert_eq!(b.port.lines(), 7, "power-on: all inputs, all high");
        assert_eq!(b.banking(), [Area::Basic, Area::Io, Area::Kernal]);
        b.write(0x0001, 0x00);
        assert_eq!(b.port.lines(), 7, "the data register doesn't matter while they are inputs");
        b.write(0x0000, 0x2F);
        assert_eq!((b.read(0x0000), b.read(0x0001)), (0x2F, 0x10));
        b.write(0x0001, 0x37);
        assert_eq!(b.read(0x0001), 0x37);
        b.write(0x0001, 0x35);
        assert_eq!(b.banking(), [Area::Ram, Area::Io, Area::Ram]);
        // the RAM under the port took the floating byte: the last read's
        assert_eq!(b.mem.ram.read8(1), 0x37);
    }

    #[test]
    fn io_mirrors_colour_nibbles_and_open_bus() {
        let mut b = bus();
        b.write(0xD020, 0x0E);
        assert_eq!(b.read(0xD060), 0xFE, "the VIC every 64");
        assert_eq!(b.read(0xD3E0), 0xFE);
        b.write(0xD418, 0x0F);
        assert_eq!(b.sid.regs[0x18], 0x0F);
        b.write(0xD7F8, 0x07);
        assert_eq!(b.sid.regs[0x18], 0x07, "the SID every 32");
        assert_eq!(b.read(0xD419), 0xFF);
        b.write(0xD800, 0xA5);
        assert_eq!(b.mem.colour.read8(0), 0x05);
        b.float = 0x9C;
        assert_eq!(b.read(0xD800), 0x95, "the high nibble floats");
        b.write(0xDC14, 0x34);
        assert_eq!(b.cia1.ta.latch & 0xFF, 0x34, "CIA 1 every 16");
        b.write(0xDDF2, 0x3F);
        assert_eq!(b.cia2.ddra, 0x3F);
        b.float = 0x5A;
        assert_eq!(b.read(0xDE00), 0x5A);
        assert_eq!(b.read(0xDFFF), 0x5A, "and again: the previous read's");
    }

    #[test]
    fn the_vic_bank_and_its_character_rom() {
        let mut b = bus();
        assert_eq!(b.vic_bank(), 0, "CIA 2's PA as inputs: high, bank 0");
        b.mem.ram.write8(0x1000, 0x77);
        b.mem.ram.write8(0x5000, 0x88);
        b.mem.ram.write8(0x9000, 0x99);
        assert_eq!(b.mem.vic_read(0, 0x1000), b.mem.chargen[0]);
        assert_eq!(b.mem.vic_read(1, 0x1000), 0x88);
        assert_eq!(b.mem.vic_read(2, 0x1008), b.mem.chargen[8]);
        b.write(0xDD02, 0x03);
        b.write(0xDD00, 0x02);
        assert_eq!(b.vic_bank(), 1);
        b.write(0xDD00, 0x00);
        assert_eq!(b.vic_bank(), 3);
        assert_eq!(b.mem.vic_read(3, 0x0000), b.mem.ram.read8(0xC000));
    }

    #[test]
    fn the_keyboard_and_joysticks_read_through_cia1() {
        let mut b = bus();
        b.write(0xDC02, 0xFF);
        b.write(0xDC03, 0x00);
        b.keyboard.key(10 | super::super::keyboard::KEY_DOWN); // A: column 1, row 2
        b.write(0xDC00, 0xFD);
        assert_eq!(b.read(0xDC01), 0xFB);
        b.write(0xDC00, 0xFE);
        assert_eq!(b.read(0xDC01), 0xFF);
        b.keyboard.joystick[1] = 0x10;
        b.write(0xDC00, 0xFF);
        assert_eq!(b.read(0xDC00), 0xEF, "joystick 2's fire on PA4");
        b.keyboard.joystick[0] = 0x01;
        assert_eq!(b.read(0xDC01), 0xFE, "joystick 1's up on PB0");
        // CIA 2's serial inputs follow its outputs through the inverters
        b.write(0xDD02, 0x3F);
        b.write(0xDD00, 0x17);
        assert_eq!(b.read(0xDD00), 0x97, "CLK pulled low (PA4), DATA released (PA7 high)");
    }

    #[test]
    fn the_interrupt_lines() {
        let mut b = bus();
        assert!(!b.irq() && !b.nmi());
        b.cia1.irq = true;
        assert!(b.irq());
        b.cia1.irq = false;
        b.cia2.irq = true;
        assert!(b.nmi() && !b.irq());
    }
}
