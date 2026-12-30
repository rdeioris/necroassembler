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
    BADLINE_FIRST, BADLINE_LAST, BA_BADLINE_FIRST, BA_TO_AEC, BORDER_CYCLE, BORDER_LEFT, BORDER_RIGHT, C_ACCESS_FIRST,
    C_ACCESS_LAST, CYCLES_PER_LINE, FIRST_X, FRAME_WIDTH, GFX_DELAY, G_ACCESS_FIRST, G_ACCESS_LAST, RC_CHECK_CYCLE, REFRESH_FIRST,
    REFRESH_LAST, SPRITE_P_CYCLES, VC_LOAD_CYCLE, X_WRAP,
};
use super::graphics::{g_address, idle_address, mode, pixels, resolve, BG, FG};
use super::{Access, Stall, Vic};

/// The idle accesses' address.
const IDLE: u16 = 0x3FFF;

/// What a cycle's phase 1 holds, by cycle (`PHASE1[c]`, c = 1-63; the table of the module doc).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase1 {
    Idle,
    Refresh,
    G,
    /// Sprite n's p-access.
    P(u8),
    /// Sprite n's second s-access (if its DMA is on).
    S(u8),
}

/// What a cycle's phase 2 may hold besides the CPU's access, by cycle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase2 {
    Cpu,
    /// A c-access, on a badline.
    C,
    /// Sprite n's first (0) or third (2) s-access, if its DMA is on.
    S(u8, u32),
}

const PHASE1: [Phase1; 64] = {
    let mut t = [Phase1::Idle; 64];
    let mut c = REFRESH_FIRST;
    while c <= REFRESH_LAST {
        t[c as usize] = Phase1::Refresh;
        c += 1;
    }
    c = G_ACCESS_FIRST;
    while c <= G_ACCESS_LAST {
        t[c as usize] = Phase1::G;
        c += 1;
    }
    let mut n = 0;
    while n < 8 {
        let p = SPRITE_P_CYCLES[n];
        t[p as usize] = Phase1::P(n as u8);
        t[(p as u64 % CYCLES_PER_LINE + 1) as usize] = Phase1::S(n as u8);
        n += 1;
    }
    t
};

const PHASE2: [Phase2; 64] = {
    let mut t = [Phase2::Cpu; 64];
    let mut c = C_ACCESS_FIRST;
    while c <= C_ACCESS_LAST {
        t[c as usize] = Phase2::C;
        c += 1;
    }
    let mut n = 0;
    while n < 8 {
        let p = SPRITE_P_CYCLES[n];
        t[p as usize] = Phase2::S(n as u8, 0);
        t[(p as u64 % CYCLES_PER_LINE + 1) as usize] = Phase2::S(n as u8, 2);
        n += 1;
    }
    t
};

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
        self.sprite_checks(c);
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
        let (access, byte) = match PHASE1[c as usize] {
            Phase1::G => {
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
            }
            Phase1::Refresh => {
                let addr = 0x3F00 | self.refresh as u16;
                self.refresh = self.refresh.wrapping_sub(1);
                (Access::Refresh(addr), mem.vic_read(bank, addr))
            }
            Phase1::P(n) => {
                let addr = self.matrix_base() | 0x3F8 | n as u16;
                self.pointers[n as usize] = mem.vic_read(bank, addr);
                (Access::P(n, addr), self.pointers[n as usize])
            }
            Phase1::S(n) if self.sprites[n as usize].dma => self.s_access(mem, bank, n as usize, 1, true),
            _ => (Access::Idle(IDLE), mem.vic_read(bank, IDLE)),
        };
        self.access = [access, Access::None];
        self.draw(gmode, fetched);
        byte
    }

    pub(super) fn sequence_phase2(&mut self, mem: &Memory, bank: u8, cpu_byte: u8) {
        let c = self.cycle;
        let aec = self.ba_low > BA_TO_AEC;
        match PHASE2[c as usize] {
            Phase2::C if self.badline => {
                let addr = self.matrix_base() | self.vc;
                self.matrix[self.vmli as usize % 40] = if aec {
                    mem.vic_read(bank, addr) as u16 | (mem.vic_colour(self.vc) as u16) << 8
                } else {
                    0xFF | (cpu_byte as u16 & 0x0F) << 8
                };
                self.access[1] = Access::C(addr);
            }
            Phase2::S(n, k) if self.sprites[n as usize].dma => {
                self.access[1] = self.s_access(mem, bank, n as usize, k, aec).0;
            }
            _ => {}
        }
    }

    /// The cycle's 8 pixels: the sequencer's (from this cycle's g-access, if any), through the
    /// delay line; the sprites over them; the border over all. They are drawn in phase 1, so a
    /// register the CPU writes in a cycle shows from the next cycle's first pixel (ESTIMATE: Bauer
    /// doesn't give the pixel a write takes effect on).
    fn draw(&mut self, gmode: u8, fetched: Option<(u8, u16)>) {
        let mut seq = [BG; 8];
        if let Some((g, cdata)) = fetched {
            pixels(gmode, g, cdata, &mut seq);
        }
        self.pipe.push(&seq);
        let d011 = self.regs[0x11];
        let d016 = self.regs[0x16];
        let (csel, rsel, den) = (d016 & 0x08 != 0, d011 & 0x08 != 0, d011 & 0x10 != 0);
        let delay = GFX_DELAY + (d016 & 7) as u16;
        let border = self.regs[0x20] & 15;
        let x0 = (FIRST_X + (self.cycle as u16 - 1) * 8) % X_WRAP;
        let live = self.sprites_live(x0);
        let in_cycle = |x: u16| (x + X_WRAP - x0) % X_WRAP < 8;
        let compares = in_cycle(BORDER_LEFT[csel as usize]) || in_cycle(BORDER_RIGHT[csel as usize]);
        let mut out = [0u8; 8];
        if live == 0 && !compares {
            // nothing changes the border in this cycle and no sprite draws: the border, or the
            // graphics alone
            if self.border.main {
                out = [border; 8];
            } else if self.border.vertical {
                out = [resolve(BG, &self.regs); 8];
            } else {
                for (i, o) in out.iter_mut().enumerate() {
                    *o = resolve(self.pipe.out(i, delay), &self.regs);
                }
            }
            self.pipe.advance();
            self.frame.write_slice(self.line as usize * FRAME_WIDTH + (self.cycle as usize - 1) * 8, &out);
            return;
        }
        for (i, o) in out.iter_mut().enumerate() {
            let x = (x0 + i as u16) % X_WRAP;
            self.border.pixel(x, self.line, csel, rsel, den);
            // the vertical flip-flop makes the sequencer's output the background
            let g = if self.border.vertical { BG } else { self.pipe.out(i, delay) };
            let colour = resolve(g, &self.regs);
            let p = if live != 0 { self.sprite_pixel(live, x, colour, g & FG != 0) } else { colour };
            *o = if self.border.main { border } else { p };
        }
        self.pipe.advance();
        self.frame.write_slice(self.line as usize * FRAME_WIDTH + (self.cycle as usize - 1) * 8, &out);
    }
}
