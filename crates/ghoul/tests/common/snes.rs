//! What a Ghoul program for the Super Nintendo needs to run without the console: the 65816, its memory and
//! cartridge, and of the PPU, DMA and the pads only what the programs here use. It keeps what a program
//! writes to video memory, and draws nothing. The sound chip only takes its program, as the one in its own ROM
//! does, and then answers each command with its number.

use necro_vm::w65816::{Bus, Cpu, Interrupt};

/// Cycles from one vertical blank to the next, as many as the slowest memory leaves.
const FRAME: u64 = 44_600;

pub struct Board {
    ram: Vec<u8>,
    rom: Vec<u8>,
    pub vram: Vec<u8>,
    pub colours: [u8; 512],
    pub sprites: [u8; 544],
    /// The last write to each of the registers from $2100 to $43FF.
    pub registers: Vec<u8>,
    /// Background offsets, written in two halves.
    pub scroll: [u16; 8],
    half: u8,
    colour_at: usize,
    sprite_at: usize,
    pub pad: u16,
    /// The sound chip's program, and the commands that it got since.
    pub sound: Vec<u8>,
    pub commands: Vec<u8>,
    sound_port: u8,
    sound_runs: bool,
    blank: bool,
    wild: Option<u32>,
}

impl Board {
    fn register(&mut self, at: u16, v: u8) {
        self.registers[at as usize - 0x2100] = v;
        let word = |s: &Self, low: u16| u16::from_le_bytes([s.reg(low), s.reg(low + 1)]);
        match at {
            0x2102 | 0x2103 => self.sprite_at = (word(self, 0x2102) as usize & 0x1FF) * 2,
            0x2104 => {
                self.sprites[self.sprite_at % 544] = v;
                self.sprite_at += 1;
            }
            0x210D..=0x2114 => {
                let i = at as usize - 0x210D;
                self.scroll[i] = u16::from_le_bytes([self.half, v]);
                self.half = v;
            }
            0x2118 | 0x2119 => {
                let to = word(self, 0x2116);
                self.vram[to as usize * 2 % 0x1_0000 + (at & 1) as usize] = v;
                let high = self.reg(0x2115) & 0x80 != 0;
                if high == (at == 0x2119) {
                    let by = if self.reg(0x2115) & 3 == 1 { 32 } else { 1 };
                    let [low, high] = to.wrapping_add(by).to_le_bytes();
                    (self.registers[0x16], self.registers[0x17]) = (low, high);
                }
            }
            0x2121 => self.colour_at = v as usize * 2,
            0x2122 => {
                self.colours[self.colour_at % 512] = v;
                self.colour_at += 1;
            }
            0x2140 => self.sound_port(v),
            0x420B => (0..8).filter(|n| v >> n & 1 != 0).for_each(|n| self.transfer(0x4300 + 16 * n)),
            _ => {}
        }
    }

    pub fn reg(&self, at: u16) -> u8 {
        self.registers[at as usize - 0x2100]
    }

    fn transfer(&mut self, channel: u16) {
        let r = |n: u16| self.reg(channel + n) as u32;
        let (how, to) = (r(0), 0x2100 + r(1) as u16);
        let (mut from, bank, len) = (r(2) | r(3) << 8, r(4) << 16, r(5) | r(6) << 8);
        assert!(how & 0xF0 == 0 && matches!(how & 7, 0 | 1), "DMA of another kind: {how:x}");
        for n in 0..if len == 0 { 0x1_0000 } else { len } {
            let v = self.read(bank | from);
            self.write((to + (n & how & 1) as u16) as u32, v);
            from = if how & 8 == 0 { (from + 1) & 0xFFFF } else { from };
        }
    }

    /// A write to the first port: the number of a byte or of a command, which is in the second.
    fn sound_port(&mut self, v: u8) {
        let (next, data) = (self.sound_port.wrapping_add(1), self.reg(0x2141));
        self.sound_port = v;
        if self.sound_runs {
            if v != 0 {
                self.commands.push(data);
            }
        } else if v == 0xCC && self.sound.is_empty() {
            // where it goes
        } else if v as usize == self.sound.len() & 0xFF && (v == next || v == 0) {
            self.sound.push(data);
        } else {
            self.sound_runs = true;
        }
    }

    fn ram(at: u32) -> Option<usize> {
        match at {
            0..0x2000 => Some(at as usize),
            0x7E_0000..0x80_0000 => Some(at as usize - 0x7E_0000),
            _ => None,
        }
    }
}

impl Bus for Board {
    fn read(&mut self, at: u32) -> u8 {
        let at = at & 0x7F_FFFF; // the faster banks are the same
        if let Some(i) = Board::ram(at) {
            return self.ram[i];
        }
        match at {
            _ if at & 0x8000 != 0 => *self.rom.get((at >> 16 << 15 | at & 0x7FFF) as usize).unwrap_or(&0),
            0x2140 if self.sound_runs && self.commands.is_empty() => {
                // once the number that starts the program, and then its 0
                std::mem::replace(&mut self.sound_port, 0)
            }
            0x2140 => self.sound_port,
            0x2141 => 0xBB,
            0x4210 => (std::mem::take(&mut self.blank) as u8) << 7 | 2,
            0x4212 => 0,
            0x4218 => self.pad as u8,
            0x4219 => (self.pad >> 8) as u8,
            0x421A | 0x421B => 0,
            _ => {
                self.wild.get_or_insert(at);
                0
            }
        }
    }

    fn write(&mut self, at: u32, v: u8) {
        let at = at & 0x7F_FFFF;
        match (Board::ram(at), at) {
            (Some(i), _) => self.ram[i] = v,
            (_, 0x2100..0x2134 | 0x2140..0x2144 | 0x4200..0x420E | 0x4300..0x4380) => self.register(at as u16, v),
            _ => {
                self.wild.get_or_insert(at);
            }
        }
    }
}

pub struct Snes {
    cpu: Cpu,
    pub board: Board,
    pub frames: u64,
}

impl Snes {
    pub fn new(rom: &[u8]) -> Snes {
        let mut board = Board {
            ram: vec![0xA5; 0x2_0000],
            rom: rom.to_vec(),
            vram: vec![0xA5; 0x1_0000],
            colours: [0xA5; 512],
            sprites: [0xA5; 544],
            registers: vec![0xA5; 0x2300],
            scroll: [0; 8],
            half: 0,
            colour_at: 0,
            sprite_at: 0,
            pad: 0,
            sound: vec![],
            commands: vec![],
            sound_port: 0xAA,
            sound_runs: false,
            blank: false,
            wild: None,
        };
        // no interrupts are on from reset
        board.registers[0x2100] = 0;
        let cpu = Cpu::new(&mut board);
        Snes { cpu, board, frames: 0 }
    }

    /// Runs until so many vertical blanks have started.
    pub fn run(&mut self, frames: u64) {
        while self.frames < frames {
            let at = self.cpu.at();
            self.cpu.step(&mut self.board);
            assert!(self.board.wild.is_none(), "an access of ${:X} at ${at:X}", self.board.wild.unwrap());
            if self.cpu.cycles / FRAME > self.frames {
                self.frames += 1;
                self.board.blank = true;
                if self.board.reg(0x4200) & 0x80 != 0 {
                    self.cpu.interrupt(&mut self.board, Interrupt::Nmi);
                }
            }
        }
    }

    pub fn bytes(&self, at: u32, len: usize) -> &[u8] {
        &self.board.ram[Board::ram(at).expect("an address in RAM")..][..len]
    }

    pub fn word(&self, at: u32) -> u16 {
        u16::from_le_bytes(self.bytes(at, 2).try_into().unwrap())
    }

    /// Changes a byte of the program's memory.
    #[allow(dead_code)] // not every test does
    pub fn set(&mut self, at: u32, v: u8) {
        self.board.ram[Board::ram(at).expect("an address in RAM")] = v;
    }
}
