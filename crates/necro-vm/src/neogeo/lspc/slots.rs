//! A line's VRAM slots. The slow and the fast VRAM each run the same round 96 times a line, 16 master
//! clocks long (NeoGeo Development Wiki, Rendering logic):
//!
//! - the slow part has four equal slots: the two words of a sprite's tile, the 68000's, the fix map's;
//! - the fast part has five that go through SCB3 and fill the next list, then the entry of the list being
//!   drawn, its three attributes, and the 68000's.
//!
//! The sprites' slots are taken together on the round's first tick (`sprites.rs`), the fix map's as the beam
//! needs it (`render.rs`). ESTIMATE: that moves a read by less than a round. The 68000's keep their place.

use super::{Gfx, Lspc};
use crate::neogeo::timing::{FIRST_RASTER, FIRST_VISIBLE, LINES, VRAM_SYNC};
use crate::{Lane, Trace};

impl Lspc {
    /// Round `n` of the line: the sprites' slots.
    pub(super) fn round(&mut self, gfx: &Gfx, n: u32, trace: &mut Trace, cycle: u64) {
        let first = self.sprites.next;
        let listed = self.sprites.count;
        let drawn = self.draw_entry(gfx, n as u16);
        self.parse();
        if !trace.enabled {
            return;
        }
        let s = &self.sprites;
        let picture = |ahead: u16| {
            let raster = FIRST_RASTER + (self.line + ahead) % LINES as u16;
            format!("raster ${raster:03X}")
        };
        trace.span(Lane::Slots, cycle, if drawn != 0 { "draw" } else { "parse" }, cycle, String::new);
        let text = {
            let mut t = match (first, s.next) {
                (a, b) if a < b => format!("for {}: SCB3 of sprites {a}-{}", picture(2), b - 1),
                _ if listed < s.count => format!("for {}: the list filled up with 0", picture(2)),
                _ => format!("for {}: idle", picture(2)),
            };
            if listed < s.count && first < s.next {
                t += &format!(", {} listed", s.count - listed);
            }
            t += &format!("; for {}: ", picture(1));
            t += &if drawn != 0 { format!("sprite {drawn} drawn") } else { "entry 0, no sprite".to_string() };
            t
        };
        if let Some(r) = trace.runs.last_mut().filter(|r| r.lane == Lane::Slots && r.from == cycle) {
            r.text = text;
            r.to = cycle + super::TICKS_PER_ROUND as u64 - 1;
        }
        if n == 0 {
            self.trace_list(trace, cycle);
        }
    }

    /// The `sprites` lane: during the line that draws a list, how many are on it.
    fn trace_list(&self, trace: &mut Trace, cycle: u64) {
        let raster = FIRST_RASTER + (self.line + 1) % LINES as u16;
        let (count, dropped) = self.sprites.found;
        if count == 0 || raster < FIRST_VISIBLE {
            return;
        }
        let last = self.sprites.first_dropped;
        trace.point(Lane::Sprites, cycle, if dropped > 0 { "dropped" } else { "list" }, || {
            let line = raster - FIRST_VISIBLE;
            if dropped > 0 {
                format!("picture line {line}: {count} sprites, {dropped} dropped from sprite {last} on")
            } else {
                format!("picture line {line}: {count} sprites")
            }
        });
    }

    /// The 68000's slot of the fast or the slow VRAM: the write waiting for it, or the word at the address.
    pub(super) fn serve(&mut self, fast: bool, cycle: u64) {
        match self.write {
            Some(w) if (w.addr & 0x8000 != 0) == fast => {
                if cycle >= w.at + VRAM_SYNC {
                    self.set_word(w.addr, w.value);
                    self.write = None;
                }
            }
            _ => {
                if (self.addr & 0x8000 != 0) == fast && cycle >= self.addr_at + VRAM_SYNC {
                    self.buffer[fast as usize] = self.word(self.addr);
                }
            }
        }
    }
}
