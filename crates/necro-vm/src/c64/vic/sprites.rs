//! The sprites (Bauer §3.8). Each has a 6-bit data counter MC and its base MCBASE, a DMA flag, a
//! display flag, Y expansion's flip-flop, and a 24-bit shift register that its three s-accesses
//! a line fill. In Bauer's order (cycles in `timing`):
//!
//! 1. The expansion flip-flop is set while MxYE ($D017) is clear.
//! 2. In cycle 55, if MxYE is set, the flip-flop flips.
//! 3. In cycles 55 and 56, a sprite enabled in $D015 whose Y equals RASTER's low 8 bits, its DMA
//!    off, gets its DMA on, MCBASE = 0, and with MxYE set the flip-flop cleared.
//! 4. In cycle 58, MC = MCBASE; with the DMA on and Y equal to RASTER, the display goes on.
//! 5. With the DMA on, the three s-accesses (pointer * 64 + MC; MC counts after each) fill the
//!    shift register's high, middle and low bytes; the p-access is made either way.
//! 6. When the X coordinate equals the sprite's X ($D000 + 2n, bit 8 in $D010) and its display is
//!    on, the shift register starts to shift out: 24 pixels (48 with MxXE, $D01D), or 12 pairs in
//!    multicolour ($D01C: 01 $D025, 10 the sprite's colour, 11 $D026; 00 is transparent).
//! 7. In cycle 15, if the flip-flop is set, MCBASE += 2.
//! 8. In cycle 16, if the flip-flop is set, MCBASE += 1; then, if MCBASE is 63, the DMA goes off.
//!
//! ESTIMATE (rule 8): Bauer turns the display off with the DMA in cycle 16; that would cut the
//! sprite's 21st line at X $14 (its data, fetched the line before, shifts out during that line), so
//! here the display goes off in cycle 58 of a line where the DMA is off, after the line is drawn.
//!
//! A sprite whose Y is RASTER on line Y is fetched from that line's cycle 55 on and shows from line
//! Y + 1: sprites 0-2's s-accesses are in cycles 58-63 (X $164-$193), sprites 3-7's in cycles 1-10
//! of the next line, all before the X coordinates of the display window.
//!
//! **Priority**: of the sprites with a pixel there, the lowest-numbered wins; if its bit in $D01B
//! is set and the graphics' pixel is foreground, the graphics show instead. **Collisions**: two or
//! more sprites' pixels at one X set their bits in $D01E; a sprite's pixel on a foreground pixel
//! sets its bit in $D01F. A register going from 0 to not 0 sets $D019 bit 2 (sprite-sprite) or bit
//! 1 (sprite-background); reading a register clears it. Collisions count under the border too
//! (ESTIMATE: Bauer says sprite-sprite collisions happen outside the visible area, and that there
//! are no sprite-graphics ones under the vertical border, where the graphics are background; the
//! main border isn't said to stop either).

use super::super::bus::Memory;
use super::super::timing::{MCBASE_CYCLES, SPRITE_DISPLAY_CYCLE, SPRITE_DMA_CYCLES, SPRITE_P_CYCLES};
use super::{Access, Stall, Vic};
use crate::{Reader, Writer};

/// One sprite's state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sprite {
    /// The data counter (6 bits): the next s-access's byte.
    pub mc: u8,
    /// Its base, where each line's MC starts.
    pub mcbase: u8,
    /// The s-accesses are made (and BA pulled for them).
    pub dma: bool,
    /// The shift register shifts out when X matches.
    pub display: bool,
    /// Y expansion's flip-flop.
    pub exp_ff: bool,
    /// The shift register: 24 bits, the first pixel in bit 23.
    pub data: u32,
    /// It is shifting out...
    pub shifting: bool,
    /// ...with this many pixels done.
    pub pos: u8,
}

impl Sprite {
    /// Saves every field.
    pub fn save(&self, w: &mut Writer) {
        w.u8(self.mc);
        w.u8(self.mcbase);
        w.bool(self.dma);
        w.bool(self.display);
        w.bool(self.exp_ff);
        w.u32(self.data);
        w.bool(self.shifting);
        w.u8(self.pos);
    }

    /// Restores what `save` wrote.
    pub fn restore(&mut self, r: &mut Reader) {
        self.mc = r.u8();
        self.mcbase = r.u8();
        self.dma = r.bool();
        self.display = r.bool();
        self.exp_ff = r.bool();
        self.data = r.u32();
        self.shifting = r.bool();
        self.pos = r.u8();
    }
}

/// The sprite whose s-accesses are in cycle `c` and the next, if `c` is a p-access's cycle.
fn p_cycle(c: u8) -> Option<usize> {
    SPRITE_P_CYCLES.iter().position(|&p| p == c)
}

/// The sprite whose second and third s-accesses are in cycle `c`.
fn s_cycle(c: u8) -> Option<usize> {
    SPRITE_P_CYCLES.iter().position(|&p| p % 63 + 1 == c)
}

impl Vic {
    /// Sprite `n`'s X coordinate (9 bits).
    pub fn sprite_x(&self, n: usize) -> u16 {
        self.regs[2 * n] as u16 | ((self.regs[0x10] as u16 >> n) & 1) << 8
    }

    /// Rules 1-4, 7 and 8, in phase 1 of cycle `c`, before BA is worked out.
    pub(super) fn sprite_checks(&mut self, c: u8) {
        let (enable, yexp) = (self.regs[0x15], self.regs[0x17]);
        let raster = self.line as u8;
        for n in 0..8 {
            let bit = 1 << n;
            let y = self.regs[2 * n + 1];
            let s = &mut self.sprites[n];
            if yexp & bit == 0 {
                s.exp_ff = true;
            }
            if c == MCBASE_CYCLES[0] && s.exp_ff {
                s.mcbase = (s.mcbase + 2) & 63;
            } else if c == MCBASE_CYCLES[1] {
                if s.exp_ff {
                    s.mcbase = (s.mcbase + 1) & 63;
                }
                if s.mcbase == 63 {
                    s.dma = false;
                }
            } else if SPRITE_DMA_CYCLES.contains(&c) {
                if c == SPRITE_DMA_CYCLES[0] && yexp & bit != 0 {
                    s.exp_ff = !s.exp_ff;
                }
                if enable & bit != 0 && y == raster && !s.dma {
                    s.dma = true;
                    s.mcbase = 0;
                    if yexp & bit != 0 {
                        s.exp_ff = false;
                    }
                }
            } else if c == SPRITE_DISPLAY_CYCLE {
                s.mc = s.mcbase;
                if !s.dma {
                    s.display = false;
                } else if y == raster {
                    s.display = true;
                }
            }
        }
    }

    /// The sprite holding BA in cycle `c`: of those with their DMA on whose p-access is 0-4
    /// cycles away (BA low from 3 cycles before to the cycle after it), the one whose accesses
    /// come first.
    pub(super) fn sprite_ba(&self, c: u8) -> Stall {
        let mut best: Option<(u8, u8)> = None;
        for (n, &p) in SPRITE_P_CYCLES.iter().enumerate() {
            let ahead = (p + 63 + 1 - c) % 63; // cycles from c to the sprite's last access
            if self.sprites[n].dma && ahead < 5 && best.is_none_or(|(a, _)| ahead < a) {
                best = Some((ahead, n as u8));
            }
        }
        best.map_or(Stall::None, |(_, n)| Stall::Sprite(n))
    }

    /// Loads byte `k` (0-2) of sprite `n`'s shift register from its s-access.
    fn s_access(&mut self, mem: &Memory, bank: u8, n: usize, k: u32, valid: bool) -> (Access, u8) {
        let addr = (self.pointers[n] as u16) << 6 | self.sprites[n].mc as u16;
        // ESTIMATE: without AEC (BA low for fewer than 3 cycles) the VIC reads $FF
        let v = if valid { mem.vic_read(bank, addr) } else { 0xFF };
        let s = &mut self.sprites[n];
        let shift = 16 - 8 * k;
        s.data = (s.data & !(0xFF << shift)) | (v as u32) << shift;
        s.mc = (s.mc + 1) & 63;
        (Access::S(n as u8, addr), v)
    }

    /// A sprite's second s-access, in phase 1 of cycle `c`.
    pub(super) fn sprite_phase1(&mut self, mem: &Memory, bank: u8, c: u8) -> Option<(Access, u8)> {
        let n = s_cycle(c)?;
        self.sprites[n].dma.then(|| self.s_access(mem, bank, n, 1, true))
    }

    /// The sprites' first and third s-accesses, in phase 2 of cycle `c`.
    pub(super) fn sprite_phase2(&mut self, mem: &Memory, bank: u8, c: u8, aec: bool) {
        let n_k = p_cycle(c).map(|n| (n, 0)).or_else(|| s_cycle(c).map(|n| (n, 2)));
        if let Some((n, k)) = n_k {
            if self.sprites[n].dma {
                self.access[1] = self.s_access(mem, bank, n, k, aec).0;
            }
        }
    }

    /// Whether a sprite may draw this cycle.
    pub(super) fn sprites_live(&self) -> bool {
        self.sprites.iter().any(|s| s.display || s.shifting)
    }

    /// The pixel at X `x`: the sprites over the graphics' colour `g` (`fg`: a foreground pixel),
    /// and their collisions.
    pub(super) fn sprite_pixel(&mut self, x: u16, g: u8, fg: bool) -> u8 {
        let (xexp, multi, prio) = (self.regs[0x1D], self.regs[0x1C], self.regs[0x1B]);
        let mut mask = 0u8;
        let mut top = None;
        for n in 0..8 {
            let bit = 1 << n;
            if !self.sprites[n].shifting {
                if !(self.sprites[n].display && x == self.sprite_x(n)) {
                    continue;
                }
                self.sprites[n].shifting = true;
                self.sprites[n].pos = 0;
            }
            let s = &mut self.sprites[n];
            let wide = xexp & bit != 0;
            let i = if wide { s.pos >> 1 } else { s.pos } as u32;
            let colour = if multi & bit != 0 {
                match s.data >> (22 - (i & !1)) & 3 {
                    0 => None,
                    1 => Some(self.regs[0x25]),
                    2 => Some(self.regs[0x27 + n]),
                    _ => Some(self.regs[0x26]),
                }
            } else {
                (s.data >> (23 - i) & 1 != 0).then_some(self.regs[0x27 + n])
            };
            s.pos += 1;
            if s.pos == if wide { 48 } else { 24 } {
                s.shifting = false;
            }
            if let Some(c) = colour {
                mask |= bit;
                if top.is_none() {
                    top = Some((bit, c & 15));
                }
            }
        }
        if mask & mask.wrapping_sub(1) != 0 {
            if self.mm_collision == 0 {
                self.irq_latch |= 0x04;
            }
            self.mm_collision |= mask;
        }
        if mask != 0 && fg {
            if self.md_collision == 0 {
                self.irq_latch |= 0x02;
            }
            self.md_collision |= mask;
        }
        match top {
            Some((bit, c)) if !(prio & bit != 0 && fg) => c,
            _ => g,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::bus::Bus;
    use super::super::tests::{px, screen};

    /// Sprite `n` at (`x`, `y`) in colour `colour`, its shape in block $80 ($2000): `rows` (3 bytes
    /// each), the rest 0. The screen is spaces of RAM characters (all 0: background 6).
    fn sprite(b: &mut Bus, n: usize, x: u16, y: u8, colour: u8, block: u8, rows: &[[u8; 3]]) {
        b.vic.write(2 * n as u8, x as u8);
        let msb = b.vic.regs[0x10] & !(1 << n) | ((x >> 8) as u8) << n;
        b.vic.write(0x10, msb);
        b.vic.write(2 * n as u8 + 1, y);
        b.vic.write(0x27 + n as u8, colour);
        b.vic.write(0x15, b.vic.regs[0x15] | 1 << n);
        b.mem.ram.write8(0x07F8 + n, block);
        for (i, r) in rows.iter().enumerate() {
            b.mem.ram.write_slice(block as usize * 64 + i * 3, r);
        }
    }

    fn row(b: &Bus, line: u16, x: u16, n: u16) -> Vec<u8> {
        (0..n).map(|i| px(b, line, x + i)).collect()
    }

    #[test]
    fn a_sprite_shows_from_the_line_after_its_y_for_21_lines() {
        let b = screen(0x1B, 0x08, |b| {
            let mut rows = [[0x00, 0x00, 0x00]; 21];
            rows[0] = [0xFF, 0x00, 0x81];
            rows[20] = [0x80, 0x00, 0x01];
            sprite(b, 0, 0x18, 0x32, 5, 0x80, &rows);
        });
        let mut want = vec![5; 8];
        want.extend([6; 8]);
        want.extend([5, 6, 6, 6, 6, 6, 6, 5]);
        assert_eq!(row(&b, 0x33, 0x18, 24), want);
        assert_eq!(row(&b, 0x32, 0x18, 24), vec![14; 24], "the border above");
        assert_eq!((px(&b, 0x33 + 20, 0x18), px(&b, 0x33 + 20, 0x2F)), (5, 5), "the 21st line, whole");
        assert_eq!(row(&b, 0x33 + 21, 0x18, 24), vec![6; 24], "no 22nd");
    }

    /// Sprites 0-2 load their next line in cycles 58-63 (X $164-$193): one whose pixels run past
    /// there keeps the new line's data.
    #[test]
    fn a_sprite_ending_after_its_fetch_keeps_the_next_line() {
        let b = screen(0x1B, 0x08, |b| {
            sprite(b, 0, 0x150, 0x40, 5, 0x80, &[[0xFF, 0xFF, 0xFF]; 21]);
            b.vic.write(0x1D, 0x01); // 48 wide: to X $17F
            sprite(b, 1, 0x140, 0x40, 7, 0x81, &[[0xFF, 0xFF, 0xFF]; 21]);
        });
        for line in 0x41..0x41 + 21 {
            assert_eq!((px(&b, line, 0x140), px(&b, line, 0x150), px(&b, line, 0x157)), (7, 5, 5), "line {line:X}");
        }
        assert_eq!(px(&b, 0x41 + 21, 0x150), 6);
    }

    #[test]
    fn expansion_and_multicolour() {
        let b = screen(0x1B, 0x08, |b| {
            sprite(b, 1, 0x40, 0x40, 2, 0x81, &[[0b00_01_10_11, 0x00, 0x01]; 21]);
            b.vic.write(0x1D, 0x02); // twice as wide
            b.vic.write(0x17, 0x02); // twice as tall
            b.vic.write(0x1C, 0x02); // multicolour
            b.vic.write(0x25, 10);
            b.vic.write(0x26, 11);
        });
        // pairs 4 pixels wide: transparent, $D025, the colour, $D026; the last pair (01) at 44-47
        let r = row(&b, 0x41, 0x40, 48);
        assert_eq!(&r[..16], &[6, 6, 6, 6, 10, 10, 10, 10, 2, 2, 2, 2, 11, 11, 11, 11]);
        assert_eq!(&r[40..], &[6, 6, 6, 6, 10, 10, 10, 10]);
        assert_eq!(px(&b, 0x41, 0x40 + 48), 6);
        // 42 lines tall
        assert_eq!((px(&b, 0x41 + 41, 0x44), px(&b, 0x41 + 42, 0x44)), (10, 6));
    }

    #[test]
    fn priority_and_collisions() {
        let mut b = screen(0x1B, 0x08, |b| {
            // a character dot at X $40 of line $41 (column 5, row 1, its line 6: $3008 + 6)
            b.mem.ram.write8(0x0400 + 45, 1);
            b.mem.colour.write8(45, 1);
            b.mem.ram.write8(0x3008 + 6, 0x80);
            // sprite 2 behind the graphics, its dot on the character's; sprite 3 on sprite 2
            sprite(b, 2, 0x40, 0x40, 2, 0x80, &[[0xC0, 0, 0]; 21]);
            sprite(b, 3, 0x41, 0x40, 3, 0x80, &[[0xC0, 0, 0]; 21]);
            b.vic.write(0x1B, 0x04);
            b.vic.write(0x1A, 0x06);
        });
        // X $40: the character's dot over sprite 2; $41: sprite 2 over sprite 3; $42: sprite 3
        assert_eq!(row(&b, 0x41, 0x40, 4), [1, 2, 3, 6]);
        assert_eq!(row(&b, 0x42, 0x40, 4), [2, 2, 3, 6], "no dot on this line");
        assert_eq!((b.vic.peek(0x1E), b.vic.peek(0x1F)), (0x0C, 0x04));
        // both collision latches (the raster one too: line 0 is the compare line), the IRQ out
        assert_eq!((b.vic.peek(0x19) & 0x06, b.vic.irq()), (0x06, true));
        assert_eq!((b.vic.read(0x1E), b.vic.read(0x1E), b.vic.read(0x1F), b.vic.peek(0x1F)), (0x0C, 0, 0x04, 0));
    }
}
