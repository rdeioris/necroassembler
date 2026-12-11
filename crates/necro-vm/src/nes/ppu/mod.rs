//! The 2C02 PPU, $2000-$2007 (mirrored to $3FFF). For now a register file that only stores what is
//! written: the timing, the scroll registers and the picture come later.

use super::mapper::Cartridge;
use crate::{Component, PagedMem, Reader, Writer};

/// The PPU.
#[derive(Clone)]
pub struct Ppu {
    /// $2000-$2007 as last written.
    pub regs: [u8; 8],
    /// The nametables: 2 KB, or 4 KB with a four-screen cartridge.
    pub vram: PagedMem,
    /// 32 bytes of palette RAM.
    pub palette: PagedMem,
    /// 256 bytes of sprite attributes.
    pub oam: PagedMem,
    /// The picture: 256 × 240 pixels.
    pub frame: PagedMem,
}

impl Ppu {
    pub fn new(four_screen: bool) -> Ppu {
        Ppu {
            regs: [0; 8],
            vram: PagedMem::new(if four_screen { 4096 } else { 2048 }),
            palette: PagedMem::new(32),
            oam: PagedMem::new(256),
            frame: PagedMem::new(256 * 240 * 2),
        }
    }

    /// A CPU read of register `reg` (0-7).
    pub fn cpu_read(&mut self, reg: u16, _cart: &mut Cartridge, _cycle: u64) -> u8 {
        self.regs[reg as usize & 7]
    }

    /// A CPU write of register `reg` (0-7).
    pub fn cpu_write(&mut self, reg: u16, v: u8, _cart: &mut Cartridge, _cycle: u64) {
        self.regs[reg as usize & 7] = v;
    }

    /// What a read of `reg` would return, without its side effects.
    pub fn peek(&self, reg: u16, _cart: &Cartridge) -> u8 {
        self.regs[reg as usize & 7]
    }

    /// One dot.
    pub fn step(&mut self, _cart: &mut Cartridge) {}

    /// The NMI line the CPU sees.
    pub fn nmi(&self) -> bool {
        false
    }

    pub fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.vram, &self.palette, &self.oam, &self.frame]
    }

    pub fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.vram, &mut self.palette, &mut self.oam, &mut self.frame]
    }
}

impl Component for Ppu {
    fn save(&self, w: &mut Writer) {
        for &r in &self.regs {
            w.u8(r);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u8();
        }
    }
}
