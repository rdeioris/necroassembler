//! The PPU's eight registers as the CPU reads and writes them (after the NESdev wiki's "PPU
//! registers" and "PPU scrolling"):
//!
//! - $2000 PPUCTRL: NMI enable (7), sprite size (5), background and sprite pattern tables (4, 3),
//!   the +1/+32 increment (2), the base nametable (1-0, into t's bits 10-11).
//! - $2001 PPUMASK: emphasis (7-5), sprites and background on (4, 3), their left 8 pixels (2, 1),
//!   greyscale (0).
//! - $2002 PPUSTATUS (read): the three flags in bits 7-5, the I/O latch in 4-0; the read clears the
//!   vertical blank flag and the write toggle w (the race with the flag is in `mod.rs`).
//! - $2003 OAMADDR, $2004 OAMDATA: a write stores at OAMADDR and increments it; during rendering a
//!   write doesn't reach OAM but bumps OAMADDR's high 6 bits. An attribute byte (OAMADDR & 3 = 2)
//!   has no bits 2-4: a write (the CPU's or OAM DMA's) stores them as 0, so neither reads, sprite
//!   evaluation, secondary OAM nor the overflow scan ever see them. A read returns the byte at
//!   OAMADDR; during rendering, the sprite evaluation's internal bus (`sprites.rs`).
//! - $2005 PPUSCROLL, $2006 PPUADDR, with loopy's v, t, x and w:
//!   - $2005 first write: t's coarse X = d7-3, x = d2-0; second: t's fine Y = d2-0, coarse Y = d7-3.
//!   - $2006 first write: t's bits 13-8 = d5-0, bit 14 cleared; second: t's low byte, then v = t.
//!   - Each write flips w; reading $2002 clears it.
//! - $2007 PPUDATA: the access at v, then v += 1 or 32 (or, on a line that fetches with rendering
//!   on, the coarse X and Y increments both). A read below $3F00 returns the read buffer and fills
//!   it from v; a palette read returns the palette byte at once (bits 7-6 the I/O latch's) and fills
//!   the buffer with the nametable byte under it ($2F00-$2FFF's mirror).
//!
//! **The I/O latch.** Every write to a register, and every read of $2004 and $2007, drives the
//! PPU's data bus to the CPU, which keeps that byte; reads of $2002 drive bits 7-5 only, palette
//! reads bits 5-0. Reads of the write-only registers return the latch. Each bit decays to 0 a while
//! after it was last driven: the wiki says it "decays after 3ms to 30ms, faster when the PPU is
//! warm" (`timing::PPU_OPEN_BUS_DECAY`).
//!
//! The internal reset signal after power-on ignores writes to $2000, $2001, $2005 and $2006, and w
//! doesn't flip (see `mod.rs`).

use super::Ppu;
use crate::nes::mapper::Cartridge;
use crate::nes::timing::PPU_OPEN_BUS_DECAY;

impl Ppu {
    /// The I/O latch at CPU cycle `cycle`, its decayed bits cleared.
    pub fn io_latch(&self, cycle: u64) -> u8 {
        (0..8)
            .filter(|&b| self.io & 1 << b != 0 && cycle.saturating_sub(self.io_driven[b]) < PPU_OPEN_BUS_DECAY)
            .fold(0, |v, b| v | 1 << b)
    }

    /// Drives the latch's `bits` with `v`'s at `cycle`.
    fn drive(&mut self, v: u8, bits: u8, cycle: u64) {
        self.io = (self.io_latch(cycle) & !bits) | (v & bits);
        for b in 0..8 {
            if bits & 1 << b != 0 {
                self.io_driven[b] = cycle;
            }
        }
    }

    /// $2007's increment of v after an access.
    fn advance_v(&mut self) {
        if self.rendering() && self.fetch_line() {
            self.inc_coarse_x();
            self.inc_y();
        } else {
            self.v = (self.v + if self.ctrl & 0x04 != 0 { 32 } else { 1 }) & 0x7FFF;
        }
    }

    /// A CPU read of register `reg` (0-7) in CPU cycle `cycle`.
    pub fn cpu_read(&mut self, reg: u16, cart: &mut Cartridge, cycle: u64) -> u8 {
        use crate::nes::timing::VBLANK_LINE;
        match reg & 7 {
            2 => {
                // the dot before the flag rises: it reads clear and doesn't rise this frame
                if self.line == VBLANK_LINE && self.dot == 1 {
                    self.skip_vblank = true;
                }
                let v = self.status;
                self.status &= !0x80;
                self.w = false;
                self.drive(v, 0xE0, cycle);
                self.io
            }
            4 => {
                let v = self.peek(4, cart);
                self.drive(v, 0xFF, cycle);
                v
            }
            7 => {
                let addr = self.v & 0x3FFF;
                let v = if addr >= 0x3F00 {
                    let mut p = self.mem_read(cart, addr);
                    if self.mask & 0x01 != 0 {
                        p &= 0x30;
                    }
                    self.read_buffer = self.mem_read(cart, addr - 0x1000);
                    self.drive(p, 0x3F, cycle);
                    self.io
                } else {
                    let v = self.read_buffer;
                    self.read_buffer = self.mem_read(cart, addr);
                    self.drive(v, 0xFF, cycle);
                    v
                };
                self.advance_v();
                v
            }
            _ => self.io_latch(cycle),
        }
    }

    /// A CPU write of `v` to register `reg` (0-7) in CPU cycle `cycle`.
    pub fn cpu_write(&mut self, reg: u16, v: u8, cart: &mut Cartridge, cycle: u64) {
        self.drive(v, 0xFF, cycle);
        let reg = reg & 7;
        if self.resetting && matches!(reg, 0 | 1 | 5 | 6) {
            return;
        }
        match reg {
            0 => {
                self.ctrl = v;
                self.t = (self.t & !0x0C00) | (v as u16 & 3) << 10;
            }
            1 => self.mask = v,
            3 => self.oam_addr = v,
            4 => {
                if self.rendering() && self.fetch_line() {
                    self.oam_addr = self.oam_addr.wrapping_add(4);
                } else {
                    // an attribute byte has no bits 2-4: they are never stored
                    let v = if self.oam_addr & 3 == 2 { v & 0xE3 } else { v };
                    self.oam.write8(self.oam_addr as usize, v);
                    self.oam_addr = self.oam_addr.wrapping_add(1);
                }
            }
            5 => {
                if !self.w {
                    self.t = (self.t & !0x001F) | (v >> 3) as u16;
                    self.x = v & 7;
                } else {
                    self.t = (self.t & !0x73E0) | (v as u16 & 7) << 12 | (v as u16 >> 3) << 5;
                }
                self.w = !self.w;
            }
            6 => {
                if !self.w {
                    self.t = (self.t & 0x00FF) | (v as u16 & 0x3F) << 8;
                } else {
                    self.t = (self.t & 0x7F00) | v as u16;
                    self.v = self.t;
                }
                self.w = !self.w;
            }
            7 => {
                self.mem_write(cart, self.v, v);
                self.advance_v();
            }
            _ => {}
        }
    }

    /// What a read of `reg` would return, without its side effects (at the latch's last value).
    pub fn peek(&self, reg: u16, cart: &Cartridge) -> u8 {
        match reg & 7 {
            2 => (self.status & 0xE0) | (self.io & 0x1F),
            // during rendering: the sprite evaluation's internal bus
            4 if self.rendering() && self.fetch_line() => self.sprites.oam_bus,
            4 => self.oam.read8(self.oam_addr as usize),
            7 if self.v & 0x3FFF >= 0x3F00 => {
                let p = self.mem_read(cart, self.v) & if self.mask & 0x01 != 0 { 0x30 } else { 0x3F };
                p | (self.io & 0xC0)
            }
            7 => self.read_buffer,
            _ => self.io,
        }
    }
}
