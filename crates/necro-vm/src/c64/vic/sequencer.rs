//! The cycle table (Bauer §3.6.3, the 6569) and the video counters (§3.7.2).
//!
//! **Phase 1**, every line:
//!
//! | Cycles      | Access                                                               |
//! |-------------|----------------------------------------------------------------------|
//! | 58, 60, 62  | sprites 0-2's p-access (pointer at the video matrix + $3F8 + n)       |
//! | 1, 3, ... 9 | sprites 3-7's p-access                                               |
//! | the next    | the sprite's second s-access if its DMA is on, else idle             |
//! | 11-15       | refresh, at $3F00 + REF                                              |
//! | 16-55       | g-access (display state: the graphics; idle state: $3FFF / $39FF)    |
//! | others      | idle ($3FFF)                                                         |
//!
//! **Phase 2**: on a badline the c-accesses, cycles 15-54 (the video matrix at VC, and the
//! colour RAM's nibble, into the line buffer at VMLI); a sprite's first and third s-accesses, in
//! its p-access's cycle and the next. Otherwise the CPU's.
//!
//! **BA** goes low 3 cycles before the VIC's first phase-2 access and stays low through its last:
//! cycles 12-54 of a badline, cycles p - 3 to p + 1 for a sprite whose p-access is in cycle p.
//! The VIC has phase 2 (AEC) from BA's fourth low cycle; in the 3 before, a c-access reads $FF as
//! the screen code and the low nibble of what the CPU put on the bus as the colour (Bauer §3.14.6)
//! and a sprite's s-access reads $FF (ESTIMATE: Bauer describes the c-accesses only).
//!
//! **The badline condition**: a line from $30 to $F7, whose low 3 bits are YSCROLL, in a frame
//! where DEN was set on some cycle of line $30. It is checked every cycle, so a YSCROLL write makes
//! or unmakes one mid-line (FLD, FLI and the DMA delay come out of that).
//!
//! **The counters** (Bauer §3.7.2):
//! 1. VCBASE is cleared outside the badline range: in line 0 (Bauer: "presumably").
//! 2. In cycle 14, VC = VCBASE and VMLI = 0; on a badline RC = 0 too.
//! 3. The badline condition in cycles 12-54 holds BA low; the c-accesses fill the line buffer.
//! 4. A g-access in display state reads the buffer at VMLI; VC and VMLI count after it.
//! 5. In cycle 58, if RC = 7 the sequencer goes idle and VCBASE = VC; then, if it is in display
//!    state (always on a badline), RC counts.
//!
//! The badline condition puts the sequencer in display state at once, on any cycle.

use super::super::bus::Memory;
use super::super::timing::{
    BADLINE_FIRST, BADLINE_LAST, BA_BADLINE_FIRST, BA_TO_AEC, BORDER_CYCLE, C_ACCESS_FIRST, C_ACCESS_LAST, FIRST_X,
    FRAME_WIDTH, GFX_DELAY, G_ACCESS_FIRST, G_ACCESS_LAST, RC_CHECK_CYCLE, REFRESH_FIRST, REFRESH_LAST,
    SPRITE_P_CYCLES, VC_LOAD_CYCLE, X_WRAP,
};
use super::graphics::{g_address, idle_address, mode, pixels, FG};
use super::{Access, Stall, Vic};

/// The idle accesses' address.
const IDLE: u16 = 0x3FFF;

impl Vic {
    /// The video matrix's base (14 bits): $D018 bits 4-7.
    pub fn matrix_base(&self) -> u16 {
        (self.regs[0x18] as u16 >> 4) << 10
    }

    /// The badline condition, now.
    fn badline_condition(&self) -> bool {
        (BADLINE_FIRST..=BADLINE_LAST).contains(&self.line)
            && self.line & 7 == self.regs[0x11] as u16 & 7
            && self.den_seen
    }

    pub(super) fn sequence_phase1(&mut self, mem: &Memory, bank: u8) -> u8 {
        let c = self.cycle;
        if c == 1 && self.line == 0 {
            self.refresh = 0xFF;
            self.vcbase = 0;
            self.den_seen = false;
        }
        if self.line == BADLINE_FIRST && self.regs[0x11] & 0x10 != 0 {
            self.den_seen = true;
        }
        self.badline = self.badline_condition();
        if self.badline {
            self.display = true;
        }
        if c == VC_LOAD_CYCLE {
            self.vc = self.vcbase;
            self.vmli = 0;
            if self.badline {
                self.rc = 0;
            }
        }
        if c == RC_CHECK_CYCLE {
            if self.rc == 7 {
                self.display = self.badline;
                self.vcbase = self.vc;
            }
            if self.display {
                self.rc = (self.rc + 1) & 7;
            }
        }
        if c == BORDER_CYCLE {
            let d011 = self.regs[0x11];
            self.border.cycle63(self.line, d011 & 0x08 != 0, d011 & 0x10 != 0);
        }

        // BA
        let badline_ba = self.badline && (BA_BADLINE_FIRST..=C_ACCESS_LAST).contains(&c);
        self.stall = if badline_ba { Stall::Badline } else { self.sprite_ba(c) };
        self.ba_low = if self.stall == Stall::None { 0 } else { self.ba_low.saturating_add(1) };

        // the phase-1 access
        let gmode = mode(self.regs[0x11], self.regs[0x16]);
        let mut fetched = None;
        let (access, byte) = if (G_ACCESS_FIRST..=G_ACCESS_LAST).contains(&c) {
            let (addr, cdata) = if self.display {
                let cdata = self.matrix[self.vmli as usize % 40];
                (g_address(gmode, self.regs[0x18], cdata, self.vc, self.rc), cdata)
            } else {
                (idle_address(gmode), 0)
            };
            let g = mem.vic_read(bank, addr);
            if self.display {
                self.vc = (self.vc + 1) & 0x3FF;
                self.vmli += 1;
            }
            fetched = Some((g, cdata));
            (Access::G(addr), g)
        } else if (REFRESH_FIRST..=REFRESH_LAST).contains(&c) {
            let addr = 0x3F00 | self.refresh as u16;
            self.refresh = self.refresh.wrapping_sub(1);
            (Access::Refresh(addr), mem.vic_read(bank, addr))
        } else if let Some(n) = SPRITE_P_CYCLES.iter().position(|&p| p == c) {
            let addr = self.matrix_base() | 0x3F8 | n as u16;
            self.pointers[n] = mem.vic_read(bank, addr);
            (Access::P(n as u8, addr), self.pointers[n])
        } else if let Some(a) = self.sprite_phase1(mem, bank, c) {
            a
        } else {
            (Access::Idle(IDLE), mem.vic_read(bank, IDLE))
        };
        self.access = [access, Access::None];
        self.draw(gmode, fetched);
        byte
    }

    pub(super) fn sequence_phase2(&mut self, mem: &Memory, bank: u8, cpu_byte: u8) {
        let c = self.cycle;
        let aec = self.ba_low > BA_TO_AEC;
        if self.badline && (C_ACCESS_FIRST..=C_ACCESS_LAST).contains(&c) {
            let addr = self.matrix_base() | self.vc;
            self.matrix[self.vmli as usize % 40] = if aec {
                mem.vic_read(bank, addr) as u16 | (mem.vic_colour(self.vc) as u16) << 8
            } else {
                0xFF | (cpu_byte as u16 & 0x0F) << 8
            };
            self.access[1] = Access::C(addr);
        }
        self.sprite_phase2(mem, bank, c, aec);
    }

    /// The cycle's 8 pixels: the sequencer's (from this cycle's g-access, if any), through the
    /// delay line; the sprites over them; the border over all.
    fn draw(&mut self, gmode: u8, fetched: Option<(u8, u16)>) {
        let bg = [self.regs[0x21] & 15, self.regs[0x22] & 15, self.regs[0x23] & 15, self.regs[0x24] & 15];
        let mut seq = [bg[0]; 8];
        if let Some((g, cdata)) = fetched {
            pixels(gmode, g, cdata, bg, &mut seq);
        }
        self.pipe.push(&seq);
        let d011 = self.regs[0x11];
        let d016 = self.regs[0x16];
        let (csel, rsel, den) = (d016 & 0x08 != 0, d011 & 0x08 != 0, d011 & 0x10 != 0);
        let delay = GFX_DELAY + (d016 & 7) as u16;
        let border = self.regs[0x20] & 15;
        let x0 = (FIRST_X + (self.cycle as u16 - 1) * 8) % X_WRAP;
        let mut out = [0u8; 8];
        for (i, o) in out.iter_mut().enumerate() {
            let x = (x0 + i as u16) % X_WRAP;
            self.border.pixel(x, self.line, csel, rsel, den);
            // the vertical flip-flop makes the sequencer's output the background
            let g = if self.border.vertical { bg[0] } else { self.pipe.out(i, delay) };
            let p = self.sprite_pixel(x, g & 15, g & FG != 0);
            *o = if self.border.main { border } else { p };
        }
        self.pipe.advance();
        self.frame.write_slice(self.line as usize * FRAME_WIDTH + (self.cycle as usize - 1) * 8, &out);
    }

    // The sprites' hooks (no sprite DMA yet).

    /// The sprite holding BA in cycle `c`, if any.
    fn sprite_ba(&self, _c: u8) -> Stall {
        Stall::None
    }

    /// A sprite's second s-access, in phase 1 of cycle `c`.
    fn sprite_phase1(&mut self, _mem: &Memory, _bank: u8, _c: u8) -> Option<(Access, u8)> {
        None
    }

    /// The sprites' first and third s-accesses, in phase 2 of cycle `c`.
    fn sprite_phase2(&mut self, _mem: &Memory, _bank: u8, _c: u8, _aec: bool) {}

    /// The pixel at X `x` over the graphics' colour `g` (`fg`: a foreground pixel).
    #[inline]
    fn sprite_pixel(&mut self, _x: u16, g: u8, _fg: bool) -> u8 {
        g
    }
}
