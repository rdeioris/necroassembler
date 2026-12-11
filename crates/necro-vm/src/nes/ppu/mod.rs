//! The 2C02 PPU (NTSC), dot by dot, after the NESdev wiki's "PPU registers", "PPU memory map",
//! "PPU rendering", "PPU scrolling", "PPU frame timing" and "PPU power up state".
//!
//! **The frame.** 262 lines of 341 dots: lines 0-239 are drawn, 240 is idle, the vertical blank
//! flag rises on line 241's dot 1 and falls on the pre-render line's (261) dot 1, with the sprite 0
//! and overflow flags. With rendering on (PPUMASK bit 3 or 4), an odd frame skips the pre-render
//! line's last dot: (339, 261) is followed by (0, 0). `line` and `dot` name the dot `step` runs
//! next.
//!
//! **The PPU's memory** (14 bits): the cartridge's CHR at $0000-$1FFF; the nametables at
//! $2000-$2FFF, mirrored at $3000-$3EFF, in the console's 2 KB of VRAM as the cartridge's mirroring
//! arranges them (4 KB with a four-screen cartridge); 32 bytes of palette RAM at $3F00, mirrored up
//! to $3FFF, its $3F10/$3F14/$3F18/$3F1C being $3F00/$3F04/$3F08/$3F0C. Palette RAM holds 6 bits.
//!
//! **The CPU's registers** are in `regs.rs`, the background and the pixel in `render.rs`, the sprites
//! in `sprites.rs`.
//!
//! **NMI.** The PPU pulls NMI while the vertical blank flag and PPUCTRL bit 7 are both set. The
//! CPU's cycle comes first in a machine tick and the PPU's three dots after it (`Bus::after_cpu`);
//! the line the CPU sees at the top of its next cycle is the one the PPU drove after the first of
//! those dots (`sample_nmi`). That alignment is the one the wiki's "PPU frame timing" studies (a read
//! sees a flag change if and only if it starts at or after the dot that changes it), and with it the
//! $2002 race comes out as that page describes: a read on the dot before the flag rises reads it
//! clear and stops it rising (no NMI this frame); a read on the dot it rises or the one after reads
//! it set and clears it before the CPU has seen the NMI; a read later reads it set and the NMI is
//! taken.
//!
//! **Power-on.** PPUCTRL, PPUMASK, the scroll registers, OAMADDR and the read buffer are 0, the
//! odd-frame flag clear; PPUSTATUS is $A0 (the vertical blank and overflow flags "often set", the
//! power up page's "+0+"); palette RAM, VRAM and OAM are 0 (unspecified on the console). An internal
//! reset signal ignores writes to PPUCTRL, PPUMASK, PPUSCROLL and PPUADDR until the pre-render
//! line's dot 1.

pub mod regs;
pub mod render;
pub mod sprites;

use super::mapper::Cartridge;
use super::timing::{DOTS, LINES, POWER_ON_DOT};
use crate::{Component, PagedMem, Reader, Writer};

/// The picture's size: 256 × 240 pixels, each a little-endian u16 (`pixel`).
pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 240;

/// A frame buffer pixel: the palette index (bits 0-5, after greyscale) and PPUMASK's emphasis bits
/// (bits 6-8: red, green, blue).
pub fn pixel(index: u8, mask: u8) -> u16 {
    (index & 0x3F) as u16 | ((mask >> 5) as u16 & 7) << 6
}

/// The PPU.
#[derive(Clone)]
pub struct Ppu {
    /// PPUCTRL ($2000).
    pub ctrl: u8,
    /// PPUMASK ($2001).
    pub mask: u8,
    /// PPUSTATUS's flags ($2002 bits 7-5): vertical blank, sprite 0 hit, sprite overflow.
    pub status: u8,
    /// OAMADDR ($2003).
    pub oam_addr: u8,
    /// Loopy's registers: the VRAM address (15 bits), the temporary address, fine X (3 bits) and the
    /// write toggle of $2005/$2006.
    pub v: u16,
    pub t: u16,
    pub x: u8,
    pub w: bool,
    /// PPUDATA's read buffer.
    pub read_buffer: u8,
    /// The I/O latch (the PPU's open bus), and the CPU cycle each of its bits was last driven.
    pub io: u8,
    pub io_driven: [u64; 8],
    /// The dot `step` runs next: its line (0-261) and dot (0-340).
    pub line: u16,
    pub dot: u16,
    /// Frames begun since power-on (a frame begins at line 0 dot 0).
    pub frame_count: u64,
    /// This frame is odd (its pre-render line may be a dot short).
    pub odd: bool,
    /// The internal reset signal: writes to $2000, $2001, $2005 and $2006 are ignored.
    pub resetting: bool,
    /// A $2002 read on the dot before line 241 dot 1: the flag doesn't rise this frame.
    pub skip_vblank: bool,
    /// The NMI line as the CPU sees it (`sample_nmi`).
    pub nmi_out: bool,
    /// The background pipeline (`render.rs`).
    pub bg: render::Background,
    /// The sprite unit (`sprites.rs`).
    pub sprites: sprites::Sprites,
    /// The nametables: 2 KB, or 4 KB with a four-screen cartridge.
    pub vram: PagedMem,
    /// 32 bytes of palette RAM.
    pub palette: PagedMem,
    /// 256 bytes of sprite attributes.
    pub oam: PagedMem,
    /// The picture: 256 × 240 pixels (`pixel`), row by row.
    pub frame: PagedMem,
}

impl Ppu {
    /// The PPU at power-on.
    pub fn new(four_screen: bool) -> Ppu {
        Ppu {
            ctrl: 0,
            mask: 0,
            status: 0xA0,
            oam_addr: 0,
            v: 0,
            t: 0,
            x: 0,
            w: false,
            read_buffer: 0,
            io: 0,
            io_driven: [0; 8],
            line: (POWER_ON_DOT / DOTS as u32) as u16,
            dot: (POWER_ON_DOT % DOTS as u32) as u16,
            frame_count: 0,
            odd: false,
            resetting: true,
            skip_vblank: false,
            nmi_out: false,
            bg: render::Background::default(),
            sprites: sprites::Sprites::default(),
            vram: PagedMem::new(if four_screen { 4096 } else { 2048 }),
            palette: PagedMem::new(32),
            oam: PagedMem::new(256),
            frame: PagedMem::new(WIDTH * HEIGHT * 2),
        }
    }

    /// Rendering is on: the background or the sprites are shown.
    pub fn rendering(&self) -> bool {
        self.mask & 0x18 != 0
    }

    /// The line fetches tiles when rendering is on: a visible line or the pre-render line.
    pub fn fetch_line(&self) -> bool {
        self.line < super::timing::VISIBLE_LINES || self.line == super::timing::PRE_RENDER_LINE
    }

    /// The NMI line the CPU sees.
    pub fn nmi(&self) -> bool {
        self.nmi_out
    }

    /// The NMI line the PPU drives now.
    pub fn nmi_line(&self) -> bool {
        self.status & 0x80 != 0 && self.ctrl & 0x80 != 0
    }

    /// Latches the NMI line for the CPU's next cycle; `Bus::after_cpu` calls it after the first of
    /// the cycle's three dots (see the module doc).
    pub fn sample_nmi(&mut self) {
        self.nmi_out = self.nmi_line();
    }

    /// Palette RAM's offset for a PPU address in $3F00-$3FFF.
    pub fn palette_index(addr: u16) -> usize {
        let a = addr as usize & 0x1F;
        if a & 0x13 == 0x10 {
            a & 0x0F
        } else {
            a
        }
    }

    /// A read of the PPU's memory.
    pub fn mem_read(&self, cart: &Cartridge, addr: u16) -> u8 {
        let addr = addr & 0x3FFF;
        match addr {
            0x0000..=0x1FFF => cart.ppu_read(addr),
            0x2000..=0x3EFF => self.vram.read8(cart.mirroring().vram(addr) % self.vram.len()),
            _ => self.palette.read8(Ppu::palette_index(addr)),
        }
    }

    /// A write to the PPU's memory.
    pub fn mem_write(&mut self, cart: &mut Cartridge, addr: u16, v: u8) {
        let addr = addr & 0x3FFF;
        match addr {
            0x0000..=0x1FFF => cart.ppu_write(addr, v),
            0x2000..=0x3EFF => {
                let a = cart.mirroring().vram(addr) % self.vram.len();
                self.vram.write8(a, v)
            }
            _ => self.palette.write8(Ppu::palette_index(addr), v & 0x3F),
        }
    }

    /// One dot: the drawing and fetches (`render.rs`), the flags, then on to the next dot.
    pub fn step(&mut self, cart: &mut Cartridge) {
        use super::timing::{ODD_FRAME_SKIP_DOT, PRE_RENDER_LINE, VBLANK_LINE};
        self.render_dot(cart);
        match (self.line, self.dot) {
            (VBLANK_LINE, 1) => {
                if !self.skip_vblank {
                    self.status |= 0x80;
                }
                self.skip_vblank = false;
            }
            (PRE_RENDER_LINE, 1) => {
                self.status &= !0xE0;
                self.resetting = false;
            }
            _ => {}
        }
        let skip = self.line == PRE_RENDER_LINE && self.dot == ODD_FRAME_SKIP_DOT && self.odd && self.rendering();
        self.dot += 1;
        if self.dot == DOTS || skip {
            self.dot = 0;
            self.line += 1;
            if self.line == LINES {
                self.line = 0;
                self.frame_count += 1;
                self.odd = !self.odd;
            }
        }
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
        for v in [self.ctrl, self.mask, self.status, self.oam_addr, self.x, self.read_buffer, self.io] {
            w.u8(v);
        }
        w.u16(self.v);
        w.u16(self.t);
        for &c in &self.io_driven {
            w.u64(c);
        }
        w.u16(self.line);
        w.u16(self.dot);
        w.u64(self.frame_count);
        for b in [self.w, self.odd, self.resetting, self.skip_vblank, self.nmi_out] {
            w.bool(b);
        }
        self.bg.save(w);
        self.sprites.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in [
            &mut self.ctrl,
            &mut self.mask,
            &mut self.status,
            &mut self.oam_addr,
            &mut self.x,
            &mut self.read_buffer,
            &mut self.io,
        ] {
            *v = r.u8();
        }
        self.v = r.u16();
        self.t = r.u16();
        for c in &mut self.io_driven {
            *c = r.u64();
        }
        self.line = r.u16();
        self.dot = r.u16();
        self.frame_count = r.u64();
        for b in [&mut self.w, &mut self.odd, &mut self.resetting, &mut self.skip_vblank, &mut self.nmi_out] {
            *b = r.bool();
        }
        self.bg.restore(r);
        self.sprites.restore(r);
    }
}

#[cfg(test)]
mod tests;
