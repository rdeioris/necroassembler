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
//!   `timing::LINE_START_PIXEL`, the left border's start, and the V counter earlier, at
//!   `timing::HINT_PIXEL`.
//! - **Interrupts.** VINT (level 6) is raised on line 224 (V28) at `VINT_PIXEL`. HINT (level 4)
//!   comes from a counter that counts lines 0-224 down at `HINT_PIXEL`: when it would go below 0,
//!   it reloads from register 10 and raises HINT; on lines 225-261 it reloads every line. Each is
//!   pending until the 68000 acknowledges its level, and drives IPL only while its enable bit is
//!   set. Both are points on the `IRQ` lane when raised, HINT only while enabled (disabled, it
//!   would mark every line). The external interrupt (level 2) is out. At the pixel VINT is raised
//!   the VDP also asserts the Z80's INT, whatever register 1 says, and holds it for
//!   `timing::Z80_INT_MCLK` master clocks from there (`z80_int`).
//!
//! - **Access slots and the FIFO** (`slots.rs`, `fifo.rs`): a slot is 2 pixels, and in each the
//!   VDP does one memory access. Data port writes go into the 4-entry FIFO and reach memory in
//!   the external slots; a write into a full FIFO, and a read before its word is there, hold the
//!   68000's bus cycle (`data_port_ready`, `data_read_ready`). Reads go through the read-ahead:
//!   after a command sets the address, and after each read, the VDP reads the word at the address
//!   in the next external slot with the FIFO empty, and a data port read takes that word.
//!   The `slots` lane shows each slot's kind, the `FIFO` lane each entry taken and drained, each
//!   read-ahead, and a span while the FIFO is full.
//!
//! - **DMA** (`dma.rs`): transfers from the 68000's bus, which go through the FIFO while the VDP
//!   holds the 68000's bus, and VRAM fills and copies, which use the external slots the FIFO
//!   leaves.
//!
//! - **Drawing** (`render.rs`): at `LINE_START_PIXEL`, when `line` steps onto an active line (0-223 in
//!   V28, 0-239 in V30), that line is drawn into `frame_buffer` from the VDP's state at that moment, so
//!   a change later in the line shows from the next line on. The line step is a beam event, so a
//!   switch of H32/H40 mid-line neither skips nor repeats a line. On the first line past the active
//!   ones, the frame buffer's lines below are cleared (a switch from V30 to V28 leaves none behind).
//!   The sprites' overflow and collision flags latch into the status as each line is drawn.

pub mod dma;
pub mod fifo;
pub mod ports;
pub mod render;
pub mod slots;

use self::dma::Dma;
use self::fifo::{Fifo, Mems};
use self::slots::Slot;
use super::timing::{
    ACTIVE_PIXELS, H40_SLOW_PIXELS, HINT_PIXEL, LINES, LINE_START_PIXEL, MCLK_PER_PIXEL, PIXELS, VINT_LINE, VINT_PIXEL,
    Z80_INT_MCLK,
};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub const VRAM_SIZE: usize = 64 * 1024;
pub const CRAM_SIZE: usize = 128;
pub const VSRAM_SIZE: usize = 80;

/// The beam events of a line, in their order (`Vdp::fired`).
const EV_VINT: u8 = 1;
const EV_HINT: u8 = 2;
const EV_LINE: u8 = 4;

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
    /// Only the status bits that latch until the status is read: bit 6 sprite overflow and bit 5
    /// collision, which the line renderer sets. The others are worked out when it is read: readers use
    /// `status_bits()` (no side effects) or `read_status()`, not this field.
    pub status: u16,
    /// The beam: line 0-261, pixel within the line (0-341 in H32, 0-419 in H40).
    pub line: u16,
    pub pixel: u16,
    /// Master clocks into the current pixel.
    pub mclk: u8,
    pub frame: u64,
    pub vint_pending: bool,
    pub hint_pending: bool,
    /// Master clocks the Z80's INT stays asserted for, from the end of this tick; 0 while it is
    /// not.
    pub z80_int: u32,
    /// Master clocks of the tick in progress after the pixel being entered (`tick`): not state,
    /// only read while a pixel's events are handled.
    tick_left: u32,
    pub hint_counter: u8,
    /// The HINT counter has not been loaded since power on: the first line that counts loads it
    /// from register 10 first, as if a blanking line had (the power-on beam starts at line 0).
    pub hint_unloaded: bool,
    /// The beam events already handled in this pass of the pixel counter (`EV_*`), so a change of
    /// H32/H40 in the middle of a line neither skips nor repeats one.
    pub fired: u8,
    /// The HV counter's value when register 0 bit 1 was set.
    pub hv_latched: Option<u16>,
    /// The data port's write FIFO.
    pub fifo: Fifo,
    /// The read-ahead: the word read at `addr` for the next data port read, once an external slot
    /// has read it. None after a command or a read, until then.
    pub read_buf: Option<u16>,
    /// The register the last control port write set, for `happened.vdp_reg`; the bus takes it
    /// straight away, so it is never set between cycles and isn't saved.
    pub last_reg: Option<u8>,
    /// The DMA in progress.
    pub dma: Option<Dma>,
    /// The last control port write started a DMA, for `happened.dma`; like `last_reg`, the bus
    /// takes it straight away and it isn't saved.
    pub dma_started: bool,
    /// The frame buffer (`render.rs`): 320x240 big-endian words, kept as pages (`Genesis::memories`)
    /// so snapshots save it with the other memories.
    pub frame_buffer: PagedMem,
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
            z80_int: 0,
            tick_left: 0,
            hint_counter: 0,
            hint_unloaded: true,
            fired: 0,
            hv_latched: None,
            fifo: Fifo::default(),
            read_buf: None,
            last_reg: None,
            dma: None,
            dma_started: false,
            frame_buffer: PagedMem::new(render::FB_BYTES),
        }
    }

    /// The Z80's INT line is asserted.
    pub fn z80_int(&self) -> bool {
        self.z80_int > 0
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

    /// Horizontal blanking: from the end of the active pixels to the line's end. ESTIMATE: the
    /// window `ACTIVE_PIXELS..LINE_START_PIXEL` (the right border and sync, not the left border);
    /// the status bit's real edges were not settled against BlastEm 1.0 (tools/vm/compare.py).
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
        self.z80_int = self.z80_int.saturating_sub(mclk);
        let mut left = mclk;
        while left > 0 {
            let len = self.pixel_mclk();
            let step = (len.saturating_sub(self.mclk) as u32).min(left);
            self.mclk += step as u8;
            left -= step;
            if self.mclk >= len {
                self.mclk = 0;
                self.tick_left = left;
                self.next_pixel(trace, cycle);
            }
        }
        if trace.enabled {
            self.trace_dma(trace, cycle);
            let slot = self.slot_now();
            trace.span(Lane::Slots, cycle, slot.name(), slot as u64, || format!("{} slot", slot.name()));
            if self.fifo.is_full() {
                trace.span(Lane::Fifo, cycle, "full", 0, || "FIFO full".to_string());
            }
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
            // the pass ends: an event a change of H32/H40 carried the beam past happens now
            self.beam_events(u16::MAX, trace, cycle);
            self.pixel = 0;
            self.fired = 0;
        }
        self.beam_events(self.pixel, trace, cycle);
        if self.pixel & 1 == 0 && self.slot_now() == Slot::External {
            self.external_slot(trace, cycle);
        }
    }

    /// The slots of this line: the blanking table in vertical blanking or with the display off.
    fn slot_table(&self) -> &'static [Slot] {
        slots::table(self.h40(), self.regs[1] & 0x40 != 0 && !self.in_vblank_lines())
    }

    /// The slot the beam is in: from the pixel counter, so a switch of H32/H40 keeps it in step.
    pub fn slot_now(&self) -> Slot {
        self.slot_table().get(self.pixel as usize / 2).copied().unwrap_or(Slot::Idle)
    }

    /// An external slot: drains the FIFO; with the FIFO empty, a fill or a copy takes it, or the
    /// read-ahead reads.
    fn external_slot(&mut self, trace: &mut Trace, cycle: u64) {
        if !self.fifo.is_empty() {
            let mut m = Mems { vram: &mut self.vram, cram: &mut self.cram, vsram: &mut self.vsram };
            self.fifo.drain(&mut m, trace, cycle);
        } else if !self.dma_slot(trace, cycle) && self.read_buf.is_none() && ports::is_read_code(self.code) {
            let v = self.read_memory();
            self.read_buf = Some(v);
            let (code, addr) = (self.code, self.addr);
            trace.point(Lane::Fifo, cycle, "read", || {
                format!("read-ahead: {} {addr:04X}h = {v:04X}h", ports::code_name(code))
            });
        }
        self.dma_done();
    }

    /// A data port write now would be taken (the FIFO has room); the bus answers
    /// `Wait("VDP FIFO full")` while this is false.
    pub fn data_port_ready(&self) -> bool {
        !self.fifo.is_full()
    }

    /// A data port read now would get its word: the FIFO is empty and the read-ahead has read it.
    /// With a code that doesn't read (a write code), nothing is read ahead and the read gives 0
    /// once the FIFO is empty, rather than holding the 68000 forever (UNVERIFIED: the hardware
    /// may hang).
    /// The bus answers `Wait("VDP read")` while this is false.
    pub fn data_read_ready(&self) -> bool {
        self.fifo.is_empty() && (self.read_buf.is_some() || !ports::is_read_code(self.code))
    }

    /// Handles, in their order in the line, the beam events at or before pixel `upto` that this
    /// pass has not handled yet. Events fire on crossing their pixel, not on reaching it exactly:
    /// a switch between H32 and H40 renumbers the pixels mid-line, and each event still happens
    /// once a pass.
    fn beam_events(&mut self, upto: u16, trace: &mut Trace, cycle: u64) {
        let m = self.mode();
        for (at, ev) in [(VINT_PIXEL[m], EV_VINT), (HINT_PIXEL[m], EV_HINT), (LINE_START_PIXEL[m], EV_LINE)] {
            if self.fired & ev != 0 || upto < at {
                continue;
            }
            self.fired |= ev;
            match ev {
                EV_VINT if self.line == VINT_LINE[self.v30() as usize] => {
                    self.vint_pending = true;
                    // held from this pixel: the clocks of this tick after it count already
                    self.z80_int = Z80_INT_MCLK.saturating_sub(self.tick_left);
                    let on = self.regs[1] & 0x20 != 0;
                    trace.point(Lane::Irq, cycle, "irq", || {
                        format!("VINT raised (level 6){}", if on { "" } else { ", disabled by reg 1" })
                    });
                }
                EV_HINT => self.count_hint(trace, cycle),
                EV_LINE => {
                    self.line += 1;
                    if self.line == LINES as u16 {
                        self.line = 0;
                        self.frame += 1;
                    }
                    self.draw_line(trace, cycle);
                }
                _ => {}
            }
        }
    }

    /// The line step: draws the line the beam starts if it is active, and latches the status bits
    /// its sprites set; on the first line past them, clears the frame buffer's lines from there
    /// down.
    fn draw_line(&mut self, trace: &mut Trace, cycle: u64) {
        let active = VINT_LINE[self.v30() as usize];
        if self.line < active {
            if self.line == 0 && self.regs[12] & 0x06 == 0x06 {
                trace.point(Lane::Vdp, cycle, "interlace", || {
                    "interlace mode 2 isn't emulated: drawn as mode 1".to_string()
                });
            }
            // the renderer reads the VDP and writes the frame buffer: take it out for the call
            // (an empty `PagedMem` allocates nothing)
            let mut fb = std::mem::replace(&mut self.frame_buffer, PagedMem::new(0));
            self.status |= render::line(self, self.line, &mut fb);
            self.frame_buffer = fb;
        } else if self.line == active {
            render::clear_below(active as usize, &mut self.frame_buffer);
        }
    }

    /// The HINT counter at `HINT_PIXEL`: counts down on the active lines and the one after them
    /// (0-224 in V28, 0-240 in V30), reloads on the others.
    fn count_hint(&mut self, trace: &mut Trace, cycle: u64) {
        if self.line > VINT_LINE[self.v30() as usize] {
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

/// For tests: the data port as the 68000 sees it through the bus, which waits on the FIFO and
/// the read-ahead.
#[cfg(test)]
impl Vdp {
    /// Ticks until the FIFO is empty.
    pub(crate) fn settle(&mut self) {
        while !self.fifo.is_empty() {
            self.tick(7, &mut Trace::default(), 0);
        }
    }

    /// Writes the data port once the FIFO has room.
    pub(crate) fn put(&mut self, v: u16, trace: &mut Trace) {
        while !self.data_port_ready() {
            self.tick(7, &mut Trace::default(), 0);
        }
        self.write_data(v, trace, 0);
    }

    /// Reads the data port once the read-ahead has its word.
    pub(crate) fn get(&mut self) -> u16 {
        while !self.data_read_ready() {
            self.tick(7, &mut Trace::default(), 0);
        }
        self.read_data()
    }
}

impl Component for Vdp {
    /// The memories are kept as pages (`Genesis::memories`); `last_reg` and `dma_started` are
    /// never set between cycles.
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
        w.u32(self.z80_int);
        w.u8(self.hint_counter);
        w.bool(self.hint_unloaded);
        w.u8(self.fired);
        w.bool(self.hv_latched.is_some());
        w.u16(self.hv_latched.unwrap_or(0));
        self.fifo.save(w);
        w.bool(self.read_buf.is_some());
        w.u16(self.read_buf.unwrap_or(0));
        dma::save(&self.dma, w);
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
        self.z80_int = r.u32();
        self.hint_counter = r.u8();
        self.hint_unloaded = r.bool();
        self.fired = r.u8();
        let latched = r.bool();
        let hv = r.u16();
        self.hv_latched = latched.then_some(hv);
        self.fifo.restore(r);
        let read = r.bool();
        let buf = r.u16();
        self.read_buf = read.then_some(buf);
        self.dma = dma::restore(r);
        self.last_reg = None;
        self.dma_started = false;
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

    #[test]
    fn the_z80s_int_is_asserted_for_z80_int_mclk_from_the_vint_even_with_vint_disabled() {
        // ticked a master clock at a time, the INT is held exactly Z80_INT_MCLK; 7 at a time
        // (a 68000 clock), the ticks whose end it covers
        for (step, want) in [(1, Z80_INT_MCLK..Z80_INT_MCLK + 1), (7, Z80_INT_MCLK / 7..Z80_INT_MCLK / 7 + 2)] {
            let mut v = Vdp::new();
            v.regs[1] = 0x44; // display on, VINT off
            v.regs[12] = 0x81;
            let mut t = Trace::default();
            let mut clocks = 0;
            let (mut from, mut asserted) = (None, 0u32);
            while clocks < 262 * MCLK_PER_LINE {
                let was = v.vint_pending;
                v.tick(step, &mut t, 0);
                clocks += step;
                if v.vint_pending && !was {
                    from = Some(clocks);
                    assert!(v.z80_int(), "INT with the VINT");
                }
                asserted += v.z80_int() as u32;
            }
            assert!(from.is_some());
            assert!(want.contains(&asserted), "{step}: {asserted} ticks, not {want:?}");
            assert!(!v.z80_int());
        }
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
        // NTSC V28: 00-EA, then E5-FF; the V counter steps at H counter A5h, so the frame's last
        // line already reads 00h at its end
        let expected: Vec<u8> = (0x00..=0xEA).chain(0xE5..=0xFF).chain([0x00]).collect();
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
        let runs: Vec<(&str, &str)> =
            t.runs.iter().filter(|r| r.lane == Lane::Line).map(|r| (r.kind, r.text.as_str())).collect();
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

    /// Runs `frames` frames with VINT and an every-line HINT on, switching between H32 and H40 at
    /// pixels where an event of one mode has passed and the other's has not (`switch` picks them),
    /// and counts the line steps, VINTs and HINTs.
    fn switching(switch: impl Fn(bool, u16) -> bool, frames: u64) -> (u32, usize, usize, u32) {
        let mut v = Vdp::new();
        v.regs[0] = 0x10;
        v.regs[1] = 0x64;
        v.regs[12] = 0x81;
        let mut t = Trace::on();
        let (mut steps, mut switches, mut last) = (0, 0, v.line);
        while v.frame < frames {
            v.tick(7, &mut t, 0);
            if v.line != last {
                steps += 1;
                last = v.line;
            }
            if switch(v.h40(), v.pixel) {
                v.regs[12] ^= 0x81;
                switches += 1;
            }
        }
        let count = |s: &str| t.points.iter().filter(|p| p.text.starts_with(s)).count();
        assert!(switches > 2 * 262, "the switches happened: {switches}");
        (steps, count("VINT raised"), count("HINT raised"), v.line as u32)
    }

    #[test]
    fn switching_h32_and_h40_mid_line_skips_and_repeats_nothing() {
        // H40 past H32's line start (342-406): H32 has no such pixel; H32 past its line start
        // (329) but before H40's (407)
        let line_start = |h40: bool, p: u16| if h40 { p == 380 } else { p == 335 };
        assert_eq!(switching(line_start, 3), (3 * 262, 3, 3 * 225, 0));
        // between the two modes' VINT pixels (H32 2, H40 4) and HINT pixels (H32 10Ah, H40 14Ah)
        let vint_hint = |h40: bool, p: u16| if h40 { p == 3 || p == 0x120 } else { p == 0x10B };
        assert_eq!(switching(vint_hint, 3), (3 * 262, 3, 3 * 225, 0));
        // H32 to H40 just before H32's events: H40's come later in the line, once
        let early = |h40: bool, p: u16| if h40 { p == 0x150 } else { p == 1 || p == 0x109 || p == 300 };
        assert_eq!(switching(early, 3), (3 * 262, 3, 3 * 225, 0));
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

    /// A VDP with the display on, H40, at line 10 (active) or 230 (vblank).
    fn at_line(line: u32) -> Vdp {
        let mut v = Vdp::new();
        v.regs[1] = 0x44;
        v.regs[12] = 0x81;
        v.regs[15] = 2;
        run_lines(&mut v, line);
        v
    }

    #[test]
    fn the_fifo_drains_only_in_external_slots_and_shows_in_the_status() {
        let mut t = Trace::on();
        let mut v = at_line(10);
        assert_eq!(v.status_bits() & 0x0300, 0x0200, "empty");
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0000, &mut t, 0);
        for k in 0..4 {
            v.write_data(0x1100 * (k + 1), &mut t, 0);
        }
        assert_eq!(v.status_bits() & 0x0300, 0x0100, "full");
        assert_eq!(v.addr, 8, "the address moved on as each word was taken");
        let mut drained = vec![];
        while !v.fifo.is_empty() {
            let before = v.fifo.entries().len();
            let slot = v.slot_now();
            v.tick(7, &mut t, 0);
            if v.fifo.entries().len() != before {
                drained.push(slot);
            }
        }
        assert_eq!(v.vram.bytes()[0..8], [0x11, 0x00, 0x22, 0x00, 0x33, 0x00, 0x44, 0x00]);
        let texts: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Fifo).map(|p| p.text.as_str()).collect();
        assert_eq!(texts[0], "VRAM write 0000h <- 1100h");
        assert_eq!(texts[4..6], ["VRAM 0000h = 11h", "VRAM 0001h = 00h"]);
        assert!(t.runs.iter().any(|r| r.lane == Lane::Fifo && r.text == "FIFO full"));
    }

    #[test]
    fn blanking_drains_the_fifo_faster_than_the_active_display() {
        let ticks_to_drain = |mut v: Vdp| {
            let mut t = Trace::default();
            v.write_control(0x4000, &mut t, 0);
            v.write_control(0x0000, &mut t, 0);
            for _ in 0..4 {
                v.write_data(0xFFFF, &mut t, 0);
            }
            let mut n = 0;
            while !v.fifo.is_empty() {
                v.tick(7, &mut t, 0);
                n += 1;
            }
            n
        };
        let active = ticks_to_drain(at_line(10));
        let blank = ticks_to_drain(at_line(230));
        // 8 bytes: a slot is 16 master clocks in blanking (H40), so about 8 x 16 / 7 clocks
        assert!(blank <= 20, "{blank}");
        assert!(active > 3 * blank, "active {active}, blank {blank}");
        let mut off = at_line(10);
        off.regs[1] = 0x04; // display off: blanking's slots
        assert!(ticks_to_drain(off) <= 20);
    }

    #[test]
    fn a_read_waits_for_the_fifo_then_the_read_ahead() {
        let mut t = Trace::on();
        let mut v = at_line(10);
        v.vram.write_slice(0x100, &[0xAB, 0xCD, 0x12, 0x34]);
        v.write_control(0x4100, &mut t, 0);
        v.write_control(0x0000, &mut t, 0);
        v.write_data(0x5678, &mut t, 0);
        v.write_control(0x0100, &mut t, 0); // VRAM read at 0100h
        v.write_control(0x0000, &mut t, 0);
        assert!(!v.data_read_ready());
        while !v.fifo.is_empty() {
            v.tick(7, &mut t, 0);
            assert!(!v.data_read_ready(), "the read-ahead waits for the FIFO");
        }
        assert_eq!(v.get(), 0x5678, "the write went first");
        assert!(!v.data_read_ready(), "the next word is read ahead in a slot");
        while !v.data_read_ready() {
            v.tick(7, &mut t, 0);
        }
        assert_eq!(v.read_data(), 0x1234);
        assert!(t.points.iter().any(|p| p.text == "read-ahead: VRAM read 0102h = 1234h"));
    }

    #[test]
    fn the_slots_lane_has_a_run_per_kind() {
        let mut v = at_line(10);
        let mut t = Trace::on();
        for c in 0..MCLK_PER_LINE as u64 / 7 {
            v.tick(7, &mut t, c);
        }
        let runs: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Slots).map(|r| r.kind).collect();
        assert!(runs.contains(&"external") && runs.contains(&"H-scroll") && runs.contains(&"refresh"));
        assert!(runs.windows(2).all(|w| w[0] != w[1]), "runs of the same kind merge");
    }

    #[test]
    fn save_and_restore_keep_the_fifo_and_the_read_ahead() {
        let mut t = Trace::default();
        let mut a = at_line(10);
        a.write_control(0x4000, &mut t, 0);
        a.write_control(0x0000, &mut t, 0);
        for k in 0..4 {
            a.write_data(k, &mut t, 0);
        }
        a.read_buf = Some(0x4242);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Vdp::new();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!((b.fifo.entries(), b.read_buf), (a.fifo.entries(), Some(0x4242)));
        a.settle();
        b.settle();
        assert_eq!(a.vram.bytes(), b.vram.bytes());
        assert_eq!((a.line, a.pixel, a.mclk), (b.line, b.pixel, b.mclk));
    }

    /// The frame buffer's pixel (x, y).
    fn fb_pixel(v: &Vdp, y: usize, x: usize) -> u16 {
        crate::genesis::be16(&v.frame_buffer, (y * render::FB_W + x) * 2)
    }

    #[test]
    fn each_active_line_is_drawn_as_it_starts_and_a_mid_line_change_shows_on_the_next() {
        let mut v = Vdp::new();
        v.regs[1] = 0x44; // display on, V28
        v.regs[12] = 0x81;
        crate::genesis::set_be16(&mut v.cram, 0, 0x00E); // background: red
        run_lines(&mut v, 10);
        let mut t = Trace::default();
        // into line 10, past its start: line 10 is drawn red; blue now shows from line 11
        while v.pixel != 100 {
            v.tick(1, &mut t, 0);
        }
        crate::genesis::set_be16(&mut v.cram, 0, 0xE00);
        run_lines(&mut v, 1);
        assert_eq!((fb_pixel(&v, 9, 0), fb_pixel(&v, 10, 319)), (0x007, 0x007));
        assert_eq!(fb_pixel(&v, 11, 0), 0x1C0);
        // the rest of the frame: lines to 223 drawn, 224-239 left at 0
        run_lines(&mut v, 262);
        assert_eq!((fb_pixel(&v, 0, 0), fb_pixel(&v, 223, 0), fb_pixel(&v, 224, 0)), (0x1C0, 0x1C0, 0));
        // V30 draws 240 lines; back to V28, lines 224-239 are cleared on line 224
        v.regs[1] = 0x4C;
        run_lines(&mut v, 262);
        assert_eq!(fb_pixel(&v, 239, 0), 0x1C0);
        v.regs[1] = 0x44;
        run_lines(&mut v, 262);
        assert_eq!((fb_pixel(&v, 223, 5), fb_pixel(&v, 224, 5), fb_pixel(&v, 239, 5)), (0x1C0, 0, 0));
    }

    #[test]
    fn switching_h32_and_h40_mid_line_draws_each_line_once() {
        // a line drawn twice in one pass would show the second colour on the line it switched on
        let mut v = Vdp::new();
        v.regs[1] = 0x44;
        v.regs[12] = 0x81;
        let mut t = Trace::default();
        run_lines(&mut v, 5);
        crate::genesis::set_be16(&mut v.cram, 0, 0x00E);
        let mut switches = 0;
        while v.line < 40 {
            let line = v.line;
            v.tick(1, &mut t, 0);
            if v.line != line {
                assert_eq!(v.line, line + 1);
                // the line just drawn is red; now blue: a second draw in this pass would be blue
                assert_eq!(fb_pixel(&v, v.line as usize, 0), 0x007, "line {}", v.line);
                crate::genesis::set_be16(&mut v.cram, 0, 0xE00);
            }
            match (v.h40(), v.pixel) {
                // red again before either mode's line start (H32 329, H40 407)
                (_, 300) => crate::genesis::set_be16(&mut v.cram, 0, 0x00E),
                // H40 past H32's line start, and H32 between the two
                (true, 380) | (false, 335) => {
                    v.regs[12] ^= 0x81;
                    switches += 1;
                }
                _ => {}
            }
        }
        assert!(switches > 35, "{switches}");
        assert_eq!(fb_pixel(&v, 39, 0), 0x007);
    }

    #[test]
    fn switching_h32_and_h40_mid_line_keeps_the_slots_in_step() {
        let mut v = Vdp::new();
        v.regs[1] = 0x44; // display on, H32
        run_lines(&mut v, 10);
        let mut t = Trace::default();
        while v.pixel != 0 {
            v.tick(1, &mut t, 0);
        }
        // one pass: H32 to pixel 200, H40 to pixel 380, then H32 again, past its last slot
        let (mut seen, mut last, mut idle) = (vec![0u16], 0, None);
        loop {
            v.tick(1, &mut t, 0);
            if v.pixel == last {
                continue;
            }
            last = v.pixel;
            if v.pixel == 0 {
                break;
            }
            if v.pixel & 1 == 0 {
                seen.push(v.pixel / 2);
            }
            match (v.h40(), v.pixel) {
                (false, 200) => v.regs[12] = 0x81,
                (true, 380) => {
                    v.regs[12] = 0;
                    idle = Some(v.slot_now());
                }
                _ => {}
            }
        }
        assert_eq!(idle, Some(Slot::Idle), "slot 190 is past H32's 171");
        assert_eq!(seen, (0..=190).collect::<Vec<u16>>(), "each slot once, in order, none skipped");
        // the next pass starts at slot 0 of H32's table
        assert_eq!((v.pixel, v.slot_now()), (0, slots::table(false, true)[0]));
    }
}
