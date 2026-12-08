//! The VDP (Sega 315-5313): its memories, its registers, the beam and its interrupts.
//!
//! - **Memories.** 64 KB of VRAM, CRAM (64 colours, each a big-endian word `0000BBB0GGG0RRR0`) and
//!   VSRAM (40 words of 10 bits), all in address order.
//! - **Ports** (`ports.rs`): the control port takes register writes and two-word commands, the data
//!   port reads and writes the memory the command chose, the status register and the HV counter.
//! - **The beam.** The VDP counts master clocks, 7 a 68000 clock: a pixel is 10 of them in H32 and 8
//!   in H40 (with 30 slower pixels in H40's sync, `timing::H40_SLOW_PIXELS`), so a line is 3420
//!   master clocks in both modes, 342 or 420 pixels. A frame is 262 lines (NTSC). `pixel` counts
//!   from the pixel where the H counter reads 00h, the first drawn pixel; `line` increments at
//!   `timing::LINE_START_PIXEL`, the left border's start, and the V counter as the H counter passes
//!   00h.
//! - **Interrupts.** VINT (level 6) is raised on line 224 (V28) at `VINT_PIXEL`. HINT (level 4)
//!   comes from a counter that counts lines 0-224 down at `HINT_PIXEL`: when it would go below 0,
//!   it reloads from register 10 and raises HINT; on lines 225-261 it reloads every line. Each is
//!   pending until the 68000 acknowledges its level, and drives IPL only while its enable bit is
//!   set. Both are points on the `IRQ` lane when raised, HINT only while enabled (disabled, it
//!   would mark every line). The external interrupt (level 2) is out.
//!
//! The FIFO (Task 19), DMA (Task 20) and drawing (Task 21) come later: data port writes land in
//! memory at once.

pub mod ports;

use super::timing::{
    ACTIVE_PIXELS, H40_SLOW_PIXELS, HINT_PIXEL, LINES, LINE_START_PIXEL, MCLK_PER_PIXEL, PIXELS, VINT_LINE, VINT_PIXEL,
};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub const VRAM_SIZE: usize = 64 * 1024;
pub const CRAM_SIZE: usize = 128;
pub const VSRAM_SIZE: usize = 80;

pub struct Vdp {
    /// 64 KB, bytes in address order.
    pub vram: PagedMem,
    /// 128 bytes: 64 colours, big-endian words `0000BBB0GGG0RRR0`.
    pub cram: PagedMem,
    /// 80 bytes: 40 big-endian words of 10 bits.
    pub vsram: PagedMem,
    pub regs: [u8; 24],
    /// The command latch: a first control word is waiting for its second.
    pub pending: bool,
    /// The access code CD5-CD0 and the 16-bit address.
    pub code: u8,
    pub addr: u16,
    /// The status bits that latch until the status is read: 6 sprite overflow and 5 collision
    /// (Task 22 sets them). The others are worked out when it is read (`status_bits`).
    pub status: u16,
    /// The beam: line 0-261, pixel within the line (0-341 in H32, 0-419 in H40).
    pub line: u16,
    pub pixel: u16,
    /// Master clocks into the current pixel.
    pub mclk: u8,
    pub frame: u64,
    pub vint_pending: bool,
    pub hint_pending: bool,
    pub hint_counter: u8,
    /// The HINT counter has not been loaded since power on: the first line that counts loads it
    /// from register 10 first, as if a blanking line had (the power-on beam starts at line 0).
    pub hint_unloaded: bool,
    /// The HV counter's value when register 0 bit 1 was set.
    pub hv_latched: Option<u16>,
    /// The register the last control port write set, for `happened.vdp_reg`; the bus takes it
    /// straight away, so it is never set between cycles and isn't saved.
    pub last_reg: Option<u8>,
}

impl Default for Vdp {
    fn default() -> Vdp {
        Vdp::new()
    }
}

impl Vdp {
    pub fn new() -> Vdp {
        Vdp {
            vram: PagedMem::new(VRAM_SIZE),
            cram: PagedMem::new(CRAM_SIZE),
            vsram: PagedMem::new(VSRAM_SIZE),
            regs: [0; 24],
            pending: false,
            code: 0,
            addr: 0,
            status: 0,
            line: 0,
            pixel: 0,
            mclk: 0,
            frame: 0,
            vint_pending: false,
            hint_pending: false,
            hint_counter: 0,
            hint_unloaded: true,
            hv_latched: None,
            last_reg: None,
        }
    }

    /// H40 (320 pixels wide): register 12's RS1 bit. UNVERIFIED: the RS0 bit (bit 7) is set with
    /// it in practice; a mix of the two is not modelled.
    pub fn h40(&self) -> bool {
        self.regs[12] & 0x01 != 0
    }

    /// 0 for H32, 1 for H40: the index into `timing`'s pairs.
    fn mode(&self) -> usize {
        self.h40() as usize
    }

    /// V30 (240 lines): register 1 bit 3.
    pub fn v30(&self) -> bool {
        self.regs[1] & 0x08 != 0
    }

    /// The lines of vertical blanking: from line 224 (V28) or 240 (V30) to the frame's end.
    pub fn in_vblank_lines(&self) -> bool {
        self.line >= VINT_LINE[self.v30() as usize]
    }

    /// Horizontal blanking: from the end of the active pixels to the line's end.
    pub fn in_hblank(&self) -> bool {
        let m = self.mode();
        self.pixel >= ACTIVE_PIXELS[m] && self.pixel < LINE_START_PIXEL[m]
    }

    fn pixel_mclk(&self) -> u8 {
        if self.h40() && (H40_SLOW_PIXELS.0..H40_SLOW_PIXELS.1).contains(&self.pixel) {
            10
        } else {
            MCLK_PER_PIXEL[self.mode()]
        }
    }

    /// Advances `mclk` master clocks.
    pub fn tick(&mut self, mclk: u32, trace: &mut Trace, cycle: u64) {
        let mut left = mclk;
        while left > 0 {
            let len = self.pixel_mclk();
            let step = (len.saturating_sub(self.mclk) as u32).min(left);
            self.mclk += step as u8;
            left -= step;
            if self.mclk >= len {
                self.mclk = 0;
                self.next_pixel(trace, cycle);
            }
        }
        if trace.enabled {
            let line = self.line;
            let key = self.frame * LINES as u64 + line as u64;
            if self.in_hblank() {
                trace.span(Lane::Line, cycle, "hblank", key, || format!("hblank, line {line}"));
            } else {
                let kind = if self.in_vblank_lines() { "vblank" } else { "active" };
                trace.span(Lane::Line, cycle, kind, key, || format!("line {line}"));
            }
        }
    }

    fn next_pixel(&mut self, trace: &mut Trace, cycle: u64) {
        let m = self.mode();
        self.pixel += 1;
        if self.pixel >= PIXELS[m] {
            self.pixel = 0;
        }
        let p = self.pixel;
        if p == LINE_START_PIXEL[m] {
            self.line += 1;
            if self.line == LINES as u16 {
                self.line = 0;
                self.frame += 1;
            }
        }
        if p == VINT_PIXEL[m] && self.line == VINT_LINE[self.v30() as usize] {
            self.vint_pending = true;
            let on = self.regs[1] & 0x20 != 0;
            trace.point(Lane::Irq, cycle, "irq", || {
                format!("VINT raised (level 6){}", if on { "" } else { ", disabled by reg 1" })
            });
        }
        if p == HINT_PIXEL[m] {
            self.count_hint(trace, cycle);
        }
    }

    /// The HINT counter at `HINT_PIXEL`: counts down on lines 0-224, reloads on the others.
    fn count_hint(&mut self, trace: &mut Trace, cycle: u64) {
        if self.line > 224 {
            self.hint_counter = self.regs[10];
            self.hint_unloaded = false;
            return;
        }
        if self.hint_unloaded {
            self.hint_counter = self.regs[10];
            self.hint_unloaded = false;
        }
        if self.hint_counter > 0 {
            self.hint_counter -= 1;
            return;
        }
        self.hint_counter = self.regs[10];
        self.hint_pending = true;
        // only an enabled HINT is shown: disabled, it would mark every line
        if self.regs[0] & 0x10 != 0 {
            let line = self.line;
            trace.point(Lane::Irq, cycle, "irq", || format!("HINT raised (level 4) on line {line}"));
        }
    }

    /// The interrupt level the VDP drives (6, 4 or 0).
    pub fn ipl(&self) -> u8 {
        if self.vint_pending && self.regs[1] & 0x20 != 0 {
            6
        } else if self.hint_pending && self.regs[0] & 0x10 != 0 {
            4
        } else {
            0
        }
    }

    /// The 68000 acknowledged `level`: clears its pending flag.
    pub fn acknowledge(&mut self, level: u8) {
        match level {
            6 => self.vint_pending = false,
            4 => self.hint_pending = false,
            _ => {}
        }
    }
}

impl Component for Vdp {
    /// The memories are kept as pages (`Genesis::memories`); `last_reg` is never set between
    /// cycles.
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
        w.bool(self.pending);
        w.u8(self.code);
        w.u16(self.addr);
        w.u16(self.status);
        w.u16(self.line);
        w.u16(self.pixel);
        w.u8(self.mclk);
        w.u64(self.frame);
        w.bool(self.vint_pending);
        w.bool(self.hint_pending);
        w.u8(self.hint_counter);
        w.bool(self.hint_unloaded);
        w.bool(self.hv_latched.is_some());
        w.u16(self.hv_latched.unwrap_or(0));
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
        self.pending = r.bool();
        self.code = r.u8();
        self.addr = r.u16();
        self.status = r.u16();
        self.line = r.u16();
        self.pixel = r.u16();
        self.mclk = r.u8();
        self.frame = r.u64();
        self.vint_pending = r.bool();
        self.hint_pending = r.bool();
        self.hint_counter = r.u8();
        self.hint_unloaded = r.bool();
        let latched = r.bool();
        let hv = r.u16();
        self.hv_latched = latched.then_some(hv);
        self.last_reg = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis::timing::MCLK_PER_LINE;

    fn run_lines(v: &mut Vdp, lines: u32) {
        let mut t = Trace::default();
        for _ in 0..lines * MCLK_PER_LINE / 7 {
            v.tick(7, &mut t, 0);
        }
    }

    #[test]
    fn a_frame_is_262_lines_and_vint_comes_at_line_224() {
        let mut v = Vdp::new();
        v.regs[1] = 0x64; // display on, VINT on, V28
        v.regs[12] = 0x81; // H40
        run_lines(&mut v, 224);
        assert!(!v.vint_pending);
        run_lines(&mut v, 1);
        assert!(v.vint_pending);
        assert_eq!(v.ipl(), 6);
        v.acknowledge(6);
        assert_eq!(v.ipl(), 0);
        run_lines(&mut v, 262 - 225);
        assert_eq!((v.frame, v.line), (1, 0));
    }

    /// The V counters seen over a frame, a value each time it changes.
    fn counters(h40: bool, byte: impl Fn(u16) -> u8, ticks: u32) -> Vec<u8> {
        let mut v = Vdp::new();
        v.regs[12] = if h40 { 0x81 } else { 0 };
        let mut vs = vec![];
        let mut t = Trace::default();
        for _ in 0..ticks {
            v.tick(7, &mut t, 0);
            let c = byte(v.hv());
            if vs.last() != Some(&c) {
                vs.push(c);
            }
        }
        vs
    }

    #[test]
    fn the_hv_counter_jumps_where_it_should() {
        let mut v = Vdp::new();
        v.regs[12] = 0x81; // H40
        let mut vs = vec![];
        let mut t = Trace::default();
        for _ in 0..262 * MCLK_PER_LINE / 7 {
            v.tick(7, &mut t, 0);
            let vc = (v.hv() >> 8) as u8;
            if vs.last() != Some(&vc) {
                vs.push(vc);
            }
        }
        // NTSC V28: 00-EA, then E5-FF
        let expected: Vec<u8> = (0x00..=0xEA).chain(0xE5..=0xFF).collect();
        assert_eq!(vs, expected);
    }

    #[test]
    fn the_h_counter_jumps_where_it_should() {
        // one line less its last 4 master clocks: every H counter value once, in pixel pairs
        let ticks = MCLK_PER_LINE / 7;
        let h40: Vec<u8> = (0x00..=0xB6).chain(0xE4..=0xFF).collect();
        assert_eq!(counters(true, |hv| hv as u8, ticks), h40[..].to_vec());
        let h32: Vec<u8> = (0x00..=0x93).chain(0xE9..=0xFF).collect();
        assert_eq!(counters(false, |hv| hv as u8, ticks), h32[..].to_vec());
    }

    #[test]
    fn a_line_is_3420_master_clocks_in_both_modes() {
        for h40 in [false, true] {
            let mut v = Vdp::new();
            v.regs[12] = if h40 { 0x81 } else { 0 };
            let mut t = Trace::default();
            v.tick(MCLK_PER_LINE, &mut t, 0);
            assert_eq!((v.line, v.pixel, v.mclk), (1, 0, 0), "h40 {h40}");
        }
    }

    #[test]
    fn hint_counts_lines_down_from_register_10() {
        let mut v = Vdp::new();
        v.regs[0] = 0x14; // HINT on
        v.regs[10] = 3; // every 4th line
        run_lines(&mut v, 3);
        assert!(!v.hint_pending);
        run_lines(&mut v, 1);
        assert!(v.hint_pending);
        assert_eq!(v.ipl(), 4);
    }

    #[test]
    fn hint_comes_every_line_with_0_and_reloads_in_vblank() {
        let mut v = Vdp::new();
        v.regs[0] = 0x14;
        let mut t = Trace::on();
        for _ in 0..262 * MCLK_PER_LINE / 7 {
            v.tick(7, &mut t, 0);
        }
        let hints = t.points.iter().filter(|p| p.text.starts_with("HINT raised")).count();
        assert_eq!(hints, 225, "lines 0-224");
        // with 1, every other line: the counter reloaded in vblank starts line 0 at 1
        let mut v = Vdp::new();
        v.regs[0] = 0x14;
        v.regs[10] = 1;
        let mut t = Trace::on();
        for _ in 0..2 * 262 * MCLK_PER_LINE / 7 {
            v.tick(7, &mut t, 0);
        }
        let lines: Vec<&str> =
            t.points.iter().filter_map(|p| p.text.strip_prefix("HINT raised (level 4) on line ")).collect();
        assert_eq!(lines[..3], ["1", "3", "5"]);
        assert_eq!(lines.len(), 2 * 112, "lines 1, 3, ... 223 in each frame");
    }

    #[test]
    fn vint_has_priority_and_each_level_is_acknowledged_on_its_own() {
        let mut v = Vdp::new();
        v.regs[0] = 0x14;
        v.regs[1] = 0x20;
        v.vint_pending = true;
        v.hint_pending = true;
        assert_eq!(v.ipl(), 6);
        v.acknowledge(6);
        assert_eq!(v.ipl(), 4);
        v.regs[0] = 0;
        assert_eq!(v.ipl(), 0, "HINT disabled: pending but not driven");
        assert!(v.hint_pending);
    }

    #[test]
    fn the_line_lane_shows_lines_and_hblank() {
        let mut v = Vdp::new();
        v.regs[12] = 0x81;
        let mut t = Trace::on();
        for c in 0..2 * MCLK_PER_LINE as u64 / 7 {
            v.tick(7, &mut t, c);
        }
        let runs: Vec<(&str, &str)> = t.runs.iter().map(|r| (r.kind, r.text.as_str())).collect();
        assert_eq!(
            runs,
            [
                ("active", "line 0"),
                ("hblank", "hblank, line 0"),
                ("active", "line 1"),
                ("hblank", "hblank, line 1"),
                ("active", "line 2")
            ]
        );
    }

    #[test]
    fn save_and_restore_keep_the_beam() {
        let mut a = Vdp::new();
        a.regs[12] = 0x81;
        a.regs[10] = 5;
        a.regs[0] = 0x16;
        a.hv_latched = Some(0x1234);
        run_lines(&mut a, 300);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Vdp::new();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        let mut w2 = Writer::new();
        b.save(&mut w2);
        assert_eq!(w.buf, w2.buf);
        run_lines(&mut a, 7);
        run_lines(&mut b, 7);
        assert_eq!((a.line, a.pixel, a.mclk, a.hint_counter), (b.line, b.pixel, b.mclk, b.hint_counter));
    }
}
