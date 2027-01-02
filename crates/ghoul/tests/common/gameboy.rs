//! What a Ghoul program for the Game Boy, or the Game Boy Color, needs to run without the console: the SM83, its memory
//! and a cartridge that switches banks, the vertical blank, and of the LCD, the DMAs and the buttons only what the
//! programs here use. It keeps what a program writes to video memory, and draws nothing. It is strict where the
//! console loses what is written: video memory is only open in the blank or with the LCD off.

use necro_vm::sm83::{Bus, Cpu};

/// In half cycles of the CPU at its first speed.
const LINE: u64 = 228;
const LINES: u64 = 154;

pub struct Board {
    /// All of the CPU's memory but the cartridge and video memory.
    ram: Vec<u8>,
    rom: Vec<u8>,
    bank: usize,
    /// Two banks of 8 KB.
    pub vram: Vec<u8>,
    /// The background's 32 colours and the sprites'.
    pub colours: [u8; 128],
    color: bool,
    time: u64,
    /// Bit 0 right, left, up, down, and from bit 4 A, B, Select, Start.
    pub pad: u8,
    wild: Option<u16>,
}

impl Board {
    fn line(&self) -> u64 {
        if self.ram[0xFF40] & 0x80 == 0 {
            return 0;
        }
        self.time / LINE % LINES
    }

    fn vram_at(&mut self, at: u16) -> usize {
        if self.ram[0xFF40] & 0x80 != 0 && self.line() < 144 {
            self.wild.get_or_insert(at);
        }
        (self.ram[0xFF4F] & self.color as u8) as usize * 0x2000 + at as usize - 0x8000
    }

    fn register(&mut self, at: u16, v: u8) {
        let low = at as usize;
        match at {
            0xFF46 => {
                for i in 0..160 {
                    self.ram[0xFE00 + i as usize] = self.read((v as u16) << 8 | i);
                }
            }
            0xFF55 => {
                let pair = |s: &Self, at: usize| u16::from_be_bytes([s.ram[at], s.ram[at + 1]]);
                let (from, to) = (pair(self, 0xFF51) & 0xFFF0, 0x8000 | pair(self, 0xFF53) & 0x1FF0);
                for i in 0..(v as u16 + 1) * 16 {
                    let (b, to) = (self.read(from + i), self.vram_at(to + i));
                    self.vram[to] = b;
                    self.time += (i & 1) as u64 * 2;
                }
                return;
            }
            0xFF69 | 0xFF6B => {
                let place = self.ram[low - 1];
                self.colours[(place & 63) as usize + (at as usize - 0xFF69) * 32] = v;
                if place & 0x80 != 0 {
                    self.ram[low - 1] = place & 0xC0 | (place + 1) & 63;
                }
            }
            _ => {}
        }
        self.ram[low] = v;
    }
}

impl Bus for Board {
    fn read(&mut self, at: u16) -> u8 {
        match at {
            0..0x4000 => self.rom[at as usize],
            0x4000..0x8000 => self.rom[self.bank * 0x4000 % self.rom.len() + at as usize - 0x4000],
            0x8000..0xA000 => {
                let i = self.vram_at(at);
                self.vram[i]
            }
            0xC000..0xE000 | 0xFE00..0xFEA0 | 0xFF80.. => self.ram[at as usize],
            0xFF00 => match self.ram[0xFF00] & 0x30 {
                0x20 => 0xE0 | !self.pad & 15,
                0x10 => 0xD0 | !(self.pad >> 4) & 15,
                _ => 0xFF,
            },
            0xFF44 => self.line() as u8,
            0xFF4F if self.color => 0xFE | self.ram[0xFF4F],
            0xFF4F => 0xFF,
            0xFF10..0xFF80 => self.ram[at as usize],
            _ => {
                self.wild.get_or_insert(at);
                0xFF
            }
        }
    }

    fn write(&mut self, at: u16, v: u8) {
        match at {
            0x2000..0x3000 => self.bank = v as usize,
            0x8000..0xA000 => {
                let i = self.vram_at(at);
                self.vram[i] = v;
            }
            0xC000..0xE000 | 0xFE00..0xFEA0 | 0xFF80.. => self.ram[at as usize] = v,
            0xFF00..0xFF80 => self.register(at, v),
            _ => {
                self.wild.get_or_insert(at);
            }
        }
    }
}

pub struct GameBoy {
    cpu: Cpu,
    pub board: Board,
    pub frames: u64,
}

impl GameBoy {
    pub fn new(rom: &[u8], color: bool) -> GameBoy {
        let mut board = Board {
            ram: vec![0xA5; 0x1_0000],
            rom: rom.to_vec(),
            bank: 1,
            vram: vec![0xA5; 0x4000],
            colours: [0xA5; 128],
            color,
            time: 0,
            pad: 0,
            wild: None,
        };
        // as the console's own ROM leaves them
        for (at, v) in [(0xFF40, 0x91), (0xFF0F, 0), (0xFFFF, 0), (0xFF4D, 0), (0xFF4F, 0)] {
            board.ram[at] = v;
        }
        let mut cpu = Cpu::new();
        cpu.ime = false;
        GameBoy { cpu, board, frames: 0 }
    }

    /// Runs until so many vertical blanks have started, with the LCD on or off.
    pub fn run(&mut self, frames: u64) {
        while self.frames < frames {
            let (at, before) = (self.cpu.pc, self.cpu.cycles);
            self.cpu.step(&mut self.board);
            let b = &mut self.board;
            assert!(b.wild.is_none(), "an access of ${:X} at ${at:X}, on line {}", b.wild.unwrap(), b.line());
            if self.cpu.stopped {
                assert!(b.ram[0xFF4D] & 1 != 0, "a STOP that isn't for the speed at ${at:X}");
                b.ram[0xFF4D] ^= 0x81;
                self.cpu.stopped = false;
            }
            let fast = b.color && b.ram[0xFF4D] & 0x80 != 0;
            b.time += (self.cpu.cycles - before) * if fast { 1 } else { 2 };
            if (b.time + LINE * (LINES - 144)) / (LINE * LINES) > self.frames {
                self.frames += 1;
                if b.ram[0xFF40] & 0x80 != 0 {
                    b.ram[0xFF0F] |= 1;
                }
            }
            if b.ram[0xFF0F] & b.ram[0xFFFF] & 1 != 0 {
                self.cpu.halted = false;
                if self.cpu.ime {
                    b.ram[0xFF0F] &= !1;
                    self.cpu.interrupt(&mut self.board, 0x40);
                }
            }
        }
    }

    /// Memory from $C000 up.
    pub fn bytes(&self, at: u16, len: usize) -> &[u8] {
        &self.board.ram[at as usize..][..len]
    }

    pub fn word(&self, at: u16) -> u16 {
        u16::from_le_bytes(self.bytes(at, 2).try_into().unwrap())
    }

    /// Changes a byte of the program's memory.
    #[allow(dead_code)] // not every test does
    pub fn set(&mut self, at: u16, v: u8) {
        self.board.ram[at as usize] = v;
    }
}
