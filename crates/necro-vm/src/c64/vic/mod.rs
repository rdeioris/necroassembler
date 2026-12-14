//! The 6569 VIC-II (PAL), for now its registers only, a beam position and the raster IRQ: what
//! programs read and write, so that they run. Task 21 replaces this with the cycle-exact sequencer
//! (Bauer, *The MOS 6567/6569 video controller*): the phase-1 and phase-2 accesses through
//! `Memory::vic_read`, badlines and sprite DMA that pull BA (the CPU's RDY: `Vic::ba`), the border
//! flip-flops and the frame buffer.
//!
//! **The registers** ($D000-$D02E, mirrored every 64 bytes; Bauer §3.2): what is written is kept;
//! reads give the unused bits as 1 ($D016 bits 6-7, $D018 bit 0, $D019 bits 4-6, $D01A bits 4-7,
//! the colours' bits 4-7, and all of $D02F-$D03F). $D011 bit 7 and $D012 read the raster line and
//! write the raster compare line. $D019 reads the interrupt latches with bit 7 set if one is
//! enabled; writing 1s clears them. The collision registers $D01E/$D01F read 0 (no sprites yet).
//!
//! **The beam** counts 63 cycles a line and 312 lines a frame (`timing`), from line 0 cycle 0 at
//! power-on. **The raster IRQ** latches when a line starts whose number is the compare line (the
//! exact cycle, and line 0's cycle-1 case, come with the sequencer).
//!
//! **The placeholder picture** (`text_picture`): the text screen of the current registers, drawn
//! from screen RAM through the character generator the VIC sees, inside a border, as colour codes.
//! It ignores the other modes, the scroll registers and the sprites.

use super::bus::Memory;
use super::timing::{CYCLES_PER_LINE, LINES, TEXT_BORDER_X, TEXT_BORDER_Y, TEXT_HEIGHT, TEXT_WIDTH};
use crate::{Component, Reader, Writer};

/// The 16 colours as RGB: Philip "Pepto" Timmermann's published measurements of a PAL 6569.
pub const PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00], // black
    [0xFF, 0xFF, 0xFF], // white
    [0x68, 0x37, 0x2B], // red
    [0x70, 0xA4, 0xB2], // cyan
    [0x6F, 0x3D, 0x86], // purple
    [0x58, 0x8D, 0x43], // green
    [0x35, 0x28, 0x79], // blue
    [0xB8, 0xC7, 0x6F], // yellow
    [0x6F, 0x4F, 0x25], // orange
    [0x43, 0x39, 0x00], // brown
    [0x9A, 0x67, 0x59], // light red
    [0x44, 0x44, 0x44], // dark grey
    [0x6C, 0x6C, 0x6C], // grey
    [0x9A, 0xD2, 0x84], // light green
    [0x6C, 0x5E, 0xB5], // light blue
    [0x95, 0x95, 0x95], // light grey
];

/// The bits of a register that read as 1 whatever was written, $D000-$D03F.
fn unused_bits(reg: usize) -> u8 {
    match reg {
        0x16 => 0xC0,
        0x18 => 0x01,
        0x19 => 0x70,
        0x1A => 0xF0,
        0x20..=0x2E => 0xF0,
        0x2F..=0x3F => 0xFF,
        _ => 0x00,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vic {
    /// The registers as written ($D011 bit 7 and $D012 are the compare line's).
    pub regs: [u8; 0x40],
    /// The beam: the line and the cycle in it.
    pub raster: u16,
    pub cycle: u8,
    /// The raster compare line (9 bits).
    pub compare: u16,
    /// The interrupt latches ($D019 bits 0-3: raster, sprite-background, sprite-sprite, light pen).
    pub irq_latch: u8,
    /// Frames ended since power-on.
    pub frame_count: u64,
}

impl Default for Vic {
    fn default() -> Self {
        Vic::new()
    }
}

impl Vic {
    pub fn new() -> Vic {
        Vic { regs: [0; 0x40], raster: 0, cycle: 0, compare: 0, irq_latch: 0, frame_count: 0 }
    }

    /// The IRQ output: an enabled latch.
    pub fn irq(&self) -> bool {
        self.irq_latch & self.regs[0x1A] & 0x0F != 0
    }

    /// BA: high while the VIC leaves phase 2 to the CPU. The stub never takes it.
    pub fn ba(&self) -> bool {
        true
    }

    /// What holds RDY, for the stall lane.
    pub fn stall_cause(&self) -> &'static str {
        "VIC-II"
    }

    /// Register `reg` ($00-$3F) without side effects.
    pub fn peek(&self, reg: u8) -> u8 {
        let r = (reg & 0x3F) as usize;
        let v = match r {
            0x11 => (self.regs[0x11] & 0x7F) | ((self.raster >> 8) as u8) << 7,
            0x12 => self.raster as u8,
            0x19 => self.irq_latch | (self.irq() as u8) << 7,
            0x1E | 0x1F => 0,
            _ => self.regs[r],
        };
        v | unused_bits(r)
    }

    pub fn read(&mut self, reg: u8) -> u8 {
        self.peek(reg)
    }

    pub fn write(&mut self, reg: u8, v: u8) {
        let r = (reg & 0x3F) as usize;
        match r {
            0x11 => self.compare = (self.compare & 0xFF) | ((v as u16 & 0x80) << 1),
            0x12 => self.compare = (self.compare & 0x100) | v as u16,
            0x19 => self.irq_latch &= !(v & 0x0F),
            0x1E | 0x1F | 0x2F..=0x3F => return,
            _ => {}
        }
        self.regs[r] = v;
    }

    /// The end of a cycle: the beam moves; a new line's number is compared.
    pub fn step(&mut self) {
        self.cycle += 1;
        if self.cycle as u64 == CYCLES_PER_LINE {
            self.cycle = 0;
            self.raster += 1;
            if self.raster as u64 == LINES {
                self.raster = 0;
                self.frame_count += 1;
            }
            if self.raster == self.compare {
                self.irq_latch |= 0x01;
            }
        }
    }

    /// The text screen as colour codes, `TEXT_WIDTH` × `TEXT_HEIGHT`, a byte a pixel (the
    /// placeholder picture). `bank` is the VIC's 16 KB bank (0-3).
    pub fn text_picture(&self, mem: &Memory, bank: u8) -> Vec<u8> {
        let border = self.regs[0x20] & 0x0F;
        let background = self.regs[0x21] & 0x0F;
        let mut out = vec![border; TEXT_WIDTH * TEXT_HEIGHT];
        if self.regs[0x11] & 0x10 == 0 {
            return out; // DEN off: all border
        }
        let screen = (self.regs[0x18] as u16 >> 4) * 0x400;
        let chars = ((self.regs[0x18] as u16 >> 1) & 7) * 0x800;
        for row in 0..25u16 {
            for col in 0..40u16 {
                let at = row * 40 + col;
                let code = mem.vic_read(bank, screen + at) as u16;
                let colour = mem.colour.read8(at as usize) & 0x0F;
                for y in 0..8u16 {
                    let bits = mem.vic_read(bank, chars + code * 8 + y);
                    let line = (TEXT_BORDER_Y + (row * 8 + y) as usize) * TEXT_WIDTH + TEXT_BORDER_X;
                    for x in 0..8 {
                        let on = bits & 0x80 >> x != 0;
                        out[line + (col * 8) as usize + x] = if on { colour } else { background };
                    }
                }
            }
        }
        out
    }
}

impl Component for Vic {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
        w.u16(self.raster);
        w.u8(self.cycle);
        w.u16(self.compare);
        w.u8(self.irq_latch);
        w.u64(self.frame_count);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
        self.raster = r.u16();
        self.cycle = r.u8();
        self.compare = r.u16();
        self.irq_latch = r.u8();
        self.frame_count = r.u64();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_read_their_unused_bits_as_ones() {
        let mut v = Vic::new();
        v.write(0x16, 0x08);
        v.write(0x20, 0x0E);
        v.write(0x18, 0x14);
        assert_eq!((v.peek(0x16), v.peek(0x20), v.peek(0x18), v.peek(0x3F)), (0xC8, 0xFE, 0x15, 0xFF));
        assert_eq!(v.peek(0x60), 0xFE, "mirrored every 64");
    }

    #[test]
    fn the_raster_counts_and_its_compare_raises_the_irq() {
        let mut v = Vic::new();
        v.write(0x11, 0x9B);
        v.write(0x12, 0x05); // line $105
        v.write(0x1A, 0x01);
        for _ in 0..0x105 * 63 - 1 {
            v.step();
        }
        assert_eq!((v.raster, v.cycle, v.irq()), (0x104, 62, false));
        v.step();
        assert_eq!((v.peek(0x12), v.peek(0x11) & 0x80, v.peek(0x19)), (0x05, 0x80, 0xF1));
        assert!(v.irq());
        v.write(0x19, 0x01);
        assert!(!v.irq());
        for _ in 0..(312 - 0x105) * 63 {
            v.step();
        }
        assert_eq!((v.raster, v.cycle, v.frame_count), (0, 0, 1));
    }
}
