//! Memory control (1F801000h-1F801023h): the base addresses of expansion areas 1 and 2, then the
//! delay and size registers of expansion 1, expansion 3, the BIOS ROM, the SPU, the CD-ROM and
//! expansion 2, and the common delay; and RAM_SIZE (1F801060h). They start as the BIOS leaves
//! them, so a program loaded without a BIOS sees the usual values. Only the delays are used
//! (timing::device_read and device_write).

use crate::{Component, Reader, Writer};

pub const EXP1: usize = 2;
pub const EXP3: usize = 3;
pub const BIOS: usize = 4;
pub const SPU: usize = 5;
pub const CDROM: usize = 6;
pub const EXP2: usize = 7;
pub const COM: usize = 8;

#[derive(Clone)]
pub struct MemCtrl {
    pub regs: [u32; 9],
    pub ram_size: u32,
}

impl Default for MemCtrl {
    fn default() -> Self {
        MemCtrl {
            regs: [
                0x1F00_0000, 0x1F80_2000, 0x0013_243F, 0x0000_3022, 0x0013_243F, 0x2009_31E1, 0x0002_0843,
                0x0007_0777, 0x0003_1125,
            ],
            ram_size: 0xB88,
        }
    }
}

impl MemCtrl {
    pub fn read(&self, off: u32) -> u32 {
        if off == 0x60 { self.ram_size } else { self.regs.get(off as usize / 4).copied().unwrap_or(0) }
    }
    pub fn write(&mut self, off: u32, v: u32) {
        if off == 0x60 {
            self.ram_size = v;
        } else if let Some(r) = self.regs.get_mut(off as usize / 4) {
            *r = v;
        }
    }
    pub fn delay(&self, i: usize) -> u32 {
        self.regs[i]
    }
}

impl Component for MemCtrl {
    fn save(&self, w: &mut Writer) {
        self.regs.iter().for_each(|&v| w.u32(v));
        w.u32(self.ram_size);
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u32();
        }
        self.ram_size = r.u32();
    }
}
