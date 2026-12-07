//! NTSC video timing. The video clock is 53.693 MHz, 11/7 of the CPU clock: positions are kept
//! in units of 1/7 video cycle, so a CPU cycle is exactly 11 units and nothing drifts. A line is
//! 3413 video cycles and a frame 263 lines. Vblank is outside the GPU's vertical display range
//! (GP1(07h), lines 16-256 by default). The dot clock divides the video clock by 10, 8, 5, 4 or 7
//! (256, 320, 512, 640 or 368 pixels wide); timer 0 can count it.

use crate::{Component, Reader, Trace, Writer};

pub const UNITS_PER_CPU_CYCLE: u32 = 11;
pub const LINE_UNITS: u32 = 3413 * 7;
pub const LINES: u32 = 263;
/// Hblank starts at video cycle 2560 of the line. ESTIMATE: it follows the GPU's horizontal
/// display range (GP1(06h)), not modelled.
pub const HBLANK_UNITS: u32 = 2560 * 7;

#[derive(Clone)]
pub struct Video {
    pub units: u32,
    pub line: u32,
    pub frame: u64,
    dot_acc: u32,
    /// Dots this cycle (0 or 1).
    pub dots: u32,
    pub hblank: bool,
    pub vblank: bool,
    pub hblank_start: bool,
    pub vblank_start: bool,
    /// Odd line (GPUSTAT bit 31).
    pub odd: bool,
}

impl Default for Video {
    /// Starts at line 0, which is inside vblank (it is before the display range).
    fn default() -> Self {
        Video {
            units: 0,
            line: 0,
            frame: 0,
            dot_acc: 0,
            dots: 0,
            hblank: false,
            vblank: true,
            hblank_start: false,
            vblank_start: false,
            odd: false,
        }
    }
}

impl Video {
    pub fn tick(&mut self, divider: u32, (y1, y2): (u32, u32), _c: u64, _trace: &mut Trace) {
        self.vblank_start = false;
        self.units += UNITS_PER_CPU_CYCLE;
        self.dot_acc += UNITS_PER_CPU_CYCLE;
        self.dots = 0;
        while self.dot_acc >= divider * 7 {
            self.dot_acc -= divider * 7;
            self.dots += 1;
        }
        let hb = self.units >= HBLANK_UNITS;
        self.hblank_start = hb && !self.hblank;
        self.hblank = hb;
        if self.units >= LINE_UNITS {
            self.units -= LINE_UNITS;
            self.hblank = false;
            self.line += 1;
            if self.line == LINES {
                self.line = 0;
                self.frame += 1;
            }
            let vb = self.line < y1 || self.line >= y2;
            self.vblank_start = vb && !self.vblank;
            self.vblank = vb;
            self.odd = self.line & 1 == 1;
        }
    }
}

impl Component for Video {
    fn save(&self, w: &mut Writer) {
        w.u32(self.units);
        w.u32(self.line);
        w.u64(self.frame);
        w.u32(self.dot_acc);
        w.u32(self.dots);
        for b in [self.hblank, self.vblank, self.hblank_start, self.vblank_start, self.odd] {
            w.bool(b);
        }
    }
    fn restore(&mut self, r: &mut Reader) {
        self.units = r.u32();
        self.line = r.u32();
        self.frame = r.u64();
        self.dot_acc = r.u32();
        self.dots = r.u32();
        self.hblank = r.bool();
        self.vblank = r.bool();
        self.hblank_start = r.bool();
        self.vblank_start = r.bool();
        self.odd = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn a_frame_is_263_lines_of_3413_video_cycles() {
        let mut v = Video::default();
        let mut t = Trace::default();
        let mut vblanks = vec![];
        let mut dots = 0u64;
        for c in 0..2 * 571_212u64 {
            v.tick(8, (16, 256), c, &mut t);
            dots += v.dots as u64;
            if v.vblank_start {
                vblanks.push(c);
            }
        }
        // 263 * 3413 * 7 / 11 = 571,212.4 CPU cycles a frame; vblank starts at line 256
        assert_eq!(vblanks.len(), 2);
        assert!((vblanks[1] - vblanks[0]).abs_diff(571_212) <= 1);
        // 320 pixels wide: a dot every 8 video cycles
        assert!((dots as i64 - 2 * 571_212 * 11 / 7 / 8).abs() <= 1);
    }
}
