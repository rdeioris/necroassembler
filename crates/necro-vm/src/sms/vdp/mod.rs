//! The VDP: the Master System's 315-5124, the Master System II's 315-5246 and the Game Gear's
//! 315-5378, as Charles MacDonald's msvdp.txt (SMS Power, Development/Documents) describes them.
//!
//! - **Memories.** 16 KB of VRAM; CRAM, 32 bytes (one `00BBGGRR` colour each) on the Master
//!   System, 64 on the Game Gear (32 little-endian `----BBBBGGGGRRRR` colours).
//! - **The control port** ($BF written) takes two-byte commands. The first byte sets the low 8 bits
//!   of the address at once (msvdp.txt: "the lower 8 bits of the address register are updated");
//!   the second sets its top 6 bits and the 2-bit code: 0 reads VRAM (the byte at the address goes
//!   into the read buffer and the address increments), 1 writes VRAM, 2 writes the register its
//!   low 4 bits name with the first byte (the address and code are set as for the others; numbers
//!   11-15 do nothing), 3 writes CRAM.
//! - **The data port** ($BE): a read returns the read buffer, then refills it from VRAM at the
//!   address, which increments; a write goes to VRAM (codes 0-2) or CRAM (3), loads the read
//!   buffer with the written byte (msvdp.txt) and increments the address. The address wraps at
//!   16 KB; CRAM takes its low 5 bits (6 on the Game Gear). On the Game Gear a CRAM write to an
//!   even address only latches the byte; the odd one writes both bytes of the colour.
//! - **The status** ($BF read): bit 7 the frame interrupt pending, bit 6 sprite overflow, bit 5
//!   sprite collision (bit 6 is the fifth sprite flag in the TMS9918 modes), bits 4-0 the fifth
//!   sprite's number (`legacy.rs`: set by the TMS9918 modes' sprite search; `STATUS_LOW_START` until
//!   one does). A read clears bits 7-5 and the line interrupt pending flag
//!   (msvdp.txt: both stay set "until the control port is read").
//! - Reading the status or the data port, and writing the data port, clears the command latch.
//!
//! - **The beam** (`counters.rs`): the VDP counts master clocks, 15 a tick, and steps a pixel every
//!   10, so 1.5 pixels a tick, the remainder kept (`mclk`); a line is 342 pixels, 228 ticks. A
//!   line starts (`line` steps, and the V counter with it) at `timing::LINE_START_PIXEL`, the left
//!   border's first pixel; `pixel` counts from the active display's first. The beam starts so that
//!   line 0 starts in the first tick (`Vdp::new`): every line starts in a tick 228 × its number
//!   after a frame's start, and a frame's first tick is a multiple of the frame's ticks.
//! - **Interrupts.** The frame interrupt (status bit 7) is raised as line height + 1 starts ($C1 in
//!   192 lines: `timing::FRAME_INT_LINES_AFTER`, `FRAME_INT_PIXEL`). The line counter counts at
//!   `timing::LINE_COUNTER_PIXEL`: on the active lines and the line after them it is decremented,
//!   and when it would go below 0 it is reloaded from register 10 and the line interrupt is raised
//!   (pending, not in the status); on the other lines it is reloaded. The INT line is (the frame
//!   interrupt pending and register 1 bit 5) or (the line interrupt pending and register 0 bit 4):
//!   level-sensitive, it stays asserted until the status read clears both pending flags or the
//!   enables are cleared. The `IRQ` lane has a point when each is raised (the line interrupt only
//!   while enabled: disabled, it would mark every line), and when INT is asserted and cleared;
//!   the machine draws those (`Sms::tick`, from `int_line`).
//!
//! - **Access slots** (`slots.rs`): data port accesses wait for a CPU slot, and one that comes
//!   while another waits is lost; the fetches of the picture have their slots.
//! - **Drawing** (`render.rs`): each pixel into the frame buffer as the beam enters it; the
//!   TMS9918 modes' (`legacy.rs`) and the Game Gear's window there too.
//!
//! Port accesses and register writes are points on the `VDP` lane, decoded ("reg 1 = E2h: display on, frame int on, 8x16
//! sprites"). The `line` lane has a run for each part of each line: the left border, the active
//! display, the right border and the horizontal blanking of an active line; the border, blanking or
//! sync lines with their blanking; each with the line number and the V counter.

pub mod counters;
pub mod legacy;
pub mod render;
pub mod slots;

use self::counters::{h_counter, height, line_kind, segment, v_counter, LineKind};
use self::render::{Picture, FB_SIZE, H_SCROLL_LATCH};
use self::slots::{Access, Pending, PHASE_START_PIXEL, SPRITES_FETCHED_PIXEL};
use super::options::{Model, Options};
use super::timing::{
    lines, FRAME_INT_LINES_AFTER, FRAME_INT_PIXEL, H_LATCH_START, LINE_COUNTER_PIXEL, LINE_START_PIXEL, MCLK_PER_PIXEL,
    MCLK_PER_TICK, PIXELS_PER_LINE, STATUS_LOW_START, TICKS_PER_LINE,
};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub const VRAM_SIZE: usize = 16 * 1024;
/// CRAM's size on the Master System and on the Game Gear.
pub const CRAM_SIZE_SMS: usize = 32;
pub const CRAM_SIZE_GG: usize = 64;
/// The registers 0-10.
pub const REGS: usize = 11;

/// The control port's codes.
pub const CODE_VRAM_READ: u8 = 0;
pub const CODE_VRAM_WRITE: u8 = 1;
pub const CODE_REG: u8 = 2;
pub const CODE_CRAM: u8 = 3;

/// `Vdp::raised`'s bits: the interrupts raised in the last tick.
pub const RAISED_FRAME: u8 = 1;
pub const RAISED_LINE: u8 = 2;

/// CRAM's size on `model`.
pub fn cram_size(model: Model) -> usize {
    if model == Model::Gg {
        CRAM_SIZE_GG
    } else {
        CRAM_SIZE_SMS
    }
}

pub struct Vdp {
    /// A copy of the machine's options: the model and the video standard.
    pub opts: Options,
    /// 16 KB, in address order.
    pub vram: PagedMem,
    /// 32 bytes (64 on the Game Gear), in address order.
    pub cram: PagedMem,
    pub regs: [u8; REGS],
    /// The control port's latch: a first byte was written and waits for its second.
    pub latch: bool,
    /// The 14-bit address and the 2-bit code.
    pub addr: u16,
    pub code: u8,
    /// The read buffer.
    pub buffer: u8,
    /// The Game Gear's CRAM latch: the byte written to the last even CRAM address.
    pub cram_latch: u8,
    /// The status: bits 7-5 the flags, bits 4-0 the fifth sprite field.
    pub status: u8,
    /// The beam: the line (0 the first active one), the pixel (0-341, 0 the first active one) and
    /// the master clocks spent in it (0-10: at 10 the pixel is done and the next is entered with
    /// the next master clock).
    pub line: u16,
    pub pixel: u16,
    pub mclk: u8,
    /// The H counter as TH last latched it; none before the first latch.
    pub h_latch: Option<u8>,
    /// The line counter, and the line interrupt pending.
    pub line_counter: u8,
    pub line_pending: bool,
    /// The INT line as the `IRQ` lane last showed it.
    pub int_line: bool,
    /// The interrupts raised in the last tick (`RAISED_*`), for the breakpoints: cleared as each
    /// tick starts, so not saved.
    pub raised: u8,
    /// The register the last control port write set, for `Happened::vdp_reg`: the machine takes it
    /// at the end of the tick, so it isn't saved.
    pub last_reg: Option<u8>,
    /// The frame buffer (`render.rs`), kept as pages (`Sms::memories`).
    pub frame: PagedMem,
    /// What the drawing keeps between pixels.
    pub pic: Picture,
    /// The data port access waiting for a CPU slot.
    pub pending: Option<Pending>,
    /// A data port access was lost in the last tick (`slots.rs`): cleared as each tick starts, so
    /// not saved.
    pub lost: bool,
}

impl Vdp {
    pub fn new(opts: Options) -> Vdp {
        Vdp {
            opts,
            vram: PagedMem::new(VRAM_SIZE),
            cram: PagedMem::new(cram_size(opts.model)),
            regs: [0; REGS],
            latch: false,
            addr: 0,
            code: 0,
            buffer: 0,
            cram_latch: 0,
            status: STATUS_LOW_START,
            // the pixel before line 0's first, spent: line 0 starts with the first master clock
            line: lines(opts.video) as u16 - 1,
            pixel: LINE_START_PIXEL - 1,
            mclk: MCLK_PER_PIXEL as u8,
            h_latch: None,
            line_counter: 0,
            line_pending: false,
            int_line: false,
            raised: 0,
            last_reg: None,
            frame: PagedMem::new(FB_SIZE),
            // the fetch line in progress started on the reset VDP, its display off: no search
            pic: Picture { search_done: true, ..Picture::default() },
            pending: None,
            lost: false,
        }
    }

    /// The INT line: an interrupt pending and enabled.
    pub fn int(&self) -> bool {
        (self.status & 0x80 != 0 && self.regs[1] & 0x20 != 0) || (self.line_pending && self.regs[0] & 0x10 != 0)
    }

    /// What drives INT, for the `IRQ` lane: `frame interrupt`, `line interrupt` or both.
    pub fn int_text(&self) -> &'static str {
        match (self.status & 0x80 != 0 && self.regs[1] & 0x20 != 0, self.line_pending && self.regs[0] & 0x10 != 0) {
            (true, true) => "frame and line interrupts",
            (true, false) => "frame interrupt",
            _ => "line interrupt",
        }
    }

    /// The active display's lines now.
    pub fn height(&self) -> u16 {
        height(self.opts.model, self.regs[0], self.regs[1])
    }

    /// The V counter now.
    pub fn v_counter(&self) -> u8 {
        v_counter(self.line, self.height(), self.opts.video)
    }

    /// The H counter now (the running one: port $7F reads `h_latched`).
    pub fn h_counter(&self) -> u8 {
        h_counter(self.pixel)
    }

    /// What port $7F reads: the H counter as TH last latched it.
    pub fn h_latched(&self) -> u8 {
        self.h_latch.unwrap_or(H_LATCH_START)
    }

    /// TH rose: the H counter is latched.
    pub fn latch_h(&mut self) {
        self.h_latch = Some(self.h_counter());
    }

    /// One tick: 15 master clocks.
    pub fn tick(&mut self, trace: &mut Trace, cycle: u64) {
        self.raised = 0;
        self.lost = false;
        let mut left = MCLK_PER_TICK as u8;
        while left > 0 {
            if self.mclk == MCLK_PER_PIXEL as u8 {
                self.mclk = 0;
                self.next_pixel(trace, cycle);
            }
            let step = (MCLK_PER_PIXEL as u8 - self.mclk).min(left);
            self.mclk += step;
            left -= step;
        }
        if trace.enabled {
            self.trace_line(trace, cycle);
            self.trace_slots(trace, cycle);
        }
    }

    /// Enters the next pixel.
    fn next_pixel(&mut self, trace: &mut Trace, cycle: u64) {
        self.pixel += 1;
        if self.pixel == PIXELS_PER_LINE as u16 {
            self.pixel = 0;
        }
        if self.pixel == LINE_START_PIXEL {
            self.line += 1;
            if self.line == lines(self.opts.video) as u16 {
                self.line = 0;
            }
        }
        self.pending_pixel();
        match self.pixel {
            H_SCROLL_LATCH => self.latch_scroll(),
            SPRITES_FETCHED_PIXEL => self.lay_out_sprites(),
            PHASE_START_PIXEL => self.start_search(),
            _ => {}
        }
        if self.pixel & 1 == 0 {
            self.slot(trace, cycle);
        }
        self.draw();
        if self.pixel == LINE_COUNTER_PIXEL {
            self.count_line(trace, cycle);
        }
        if self.pixel == FRAME_INT_PIXEL && self.line == self.height() + FRAME_INT_LINES_AFTER {
            self.status |= 0x80;
            self.raised |= RAISED_FRAME;
            let (line, v, on) = (self.line, self.v_counter(), self.regs[1] & 0x20 != 0);
            trace.point(Lane::Irq, cycle, "frame", || {
                format!(
                    "frame interrupt raised on line {line} (V {v:02X}h){}",
                    if on { "" } else { ", disabled by reg 1" }
                )
            });
        }
    }

    /// The line counter's step: decremented on the active lines and the one after, reloaded on
    /// the others; its underflow raises the line interrupt.
    fn count_line(&mut self, trace: &mut Trace, cycle: u64) {
        if self.line > self.height() {
            self.line_counter = self.regs[10];
        } else if self.line_counter > 0 {
            self.line_counter -= 1;
        } else {
            self.line_counter = self.regs[10];
            self.line_pending = true;
            self.raised |= RAISED_LINE;
            if self.regs[0] & 0x10 != 0 {
                let (line, v) = (self.line, self.v_counter());
                trace.point(Lane::Irq, cycle, "line", || format!("line interrupt raised on line {line} (V {v:02X}h)"));
            }
        }
    }

    /// The `line` lane: a run for each part of the line.
    fn trace_line(&self, trace: &mut Trace, cycle: u64) {
        let height = self.height();
        let kind = line_kind(self.line, height, self.opts.video);
        let seg = segment(self.pixel);
        let (run, what) = match (kind, seg) {
            (LineKind::Active, 0) => ("border", "left border"),
            (LineKind::Active, 1) => ("active", "active display"),
            (LineKind::Active, 2) => ("border", "right border"),
            (_, 3) => ("blank", "horizontal blanking"),
            (LineKind::BottomBorder | LineKind::TopBorder, _) => ("border", kind.name()),
            (LineKind::Sync, _) => ("sync", kind.name()),
            _ => ("blank", kind.name()),
        };
        // every line starts in a tick 228 × its number from the start
        let key = cycle / TICKS_PER_LINE as u64 * 4 + seg as u64;
        let (line, v, n) = (self.line, self.v_counter(), self.line_counter);
        trace.span(Lane::Line, cycle, run, key, || format!("line {line} (V {v:02X}h): {what}, line counter {n}"));
    }

    pub(crate) fn gg(&self) -> bool {
        self.opts.model == Model::Gg
    }

    /// Mode 4 (register 0 bit 2, M4, but not the invalid text mode: `legacy.rs`), rather than one
    /// of the TMS9918's modes.
    pub fn mode4(&self) -> bool {
        self.mode() == legacy::Mode::Mode4
    }

    fn step(&mut self) {
        self.addr = (self.addr + 1) & (VRAM_SIZE as u16 - 1);
    }

    /// A write to the control port.
    pub fn write_ctrl(&mut self, v: u8, trace: &mut Trace, cycle: u64) {
        if !self.latch {
            self.latch = true;
            self.addr = (self.addr & 0x3F00) | v as u16;
            trace.point(Lane::Vdp, cycle, "ctrl", || format!("control byte 1 = {v:02X}h: address low byte"));
            return;
        }
        self.latch = false;
        let low = self.addr as u8;
        self.addr = ((v as u16 & 0x3F) << 8) | low as u16;
        self.code = v >> 6;
        match self.code {
            CODE_VRAM_READ => {
                let at = self.addr;
                let what = || format!("VRAM read at {at:04X}h");
                if self.queue(Access::Read, what, trace, cycle) {
                    trace.point(Lane::Vdp, cycle, "ctrl", || format!("{}: buffer refill queued", what()));
                }
            }
            CODE_REG => {
                let n = v & 0x0F;
                if (n as usize) < REGS {
                    self.regs[n as usize] = low;
                    self.last_reg = Some(n);
                    trace.point(Lane::Vdp, cycle, "reg", || self.reg_text(n, low));
                } else {
                    trace
                        .point(Lane::Vdp, cycle, "reg", || format!("reg {n} = {low:02X}h: no such register (ignored)"));
                }
            }
            code => {
                let at = self.addr;
                let what = if code == CODE_CRAM { "CRAM write" } else { "VRAM write" };
                trace.point(Lane::Vdp, cycle, "ctrl", || format!("{what} at {at:04X}h"));
            }
        }
    }

    /// A write to the data port: queued for a CPU slot (`slots.rs`), or lost.
    pub fn write_data(&mut self, v: u8, trace: &mut Trace, cycle: u64) {
        self.latch = false;
        let at = self.addr;
        let (access, what): (Access, Box<dyn Fn() -> String>) = if self.code == CODE_CRAM {
            let a = at as usize & (self.cram.len() - 1);
            let what: Box<dyn Fn() -> String> = if self.gg() && a & 1 == 0 {
                Box::new(move || format!("CRAM {a:02X}h = {v:02X}h (latched)"))
            } else if self.gg() {
                let c = (v as u16) << 8 | self.cram_latch as u16;
                Box::new(move || format!("CRAM {:02X}h = {c:04X}h (colour {})", a - 1, a / 2))
            } else {
                Box::new(move || format!("CRAM {a:02X}h = {v:02X}h"))
            };
            (Access::Cram(v), what)
        } else {
            (Access::Vram(v), Box::new(move || format!("VRAM {at:04X}h = {v:02X}h")))
        };
        if self.queue(access, &what, trace, cycle) {
            trace.point(Lane::Vdp, cycle, "data", || what());
        }
    }

    /// A read of the data port: the buffer, its refill queued for a CPU slot (or lost).
    pub fn read_data(&mut self, trace: &mut Trace, cycle: u64) -> u8 {
        self.latch = false;
        let v = self.buffer;
        let at = self.addr;
        let what = || format!("data read = {v:02X}h, refill from {at:04X}h");
        if self.queue(Access::Read, what, trace, cycle) {
            trace.point(Lane::Vdp, cycle, "data", || format!("{} queued", what()));
        }
        v
    }

    /// The status as a read would return it, without the read's side effects.
    pub fn peek_status(&self) -> u8 {
        self.status
    }

    /// A read of the status: clears the flags and the latch.
    pub fn read_status(&mut self, trace: &mut Trace, cycle: u64) -> u8 {
        let v = self.peek_status();
        self.status &= 0x1F;
        self.line_pending = false;
        self.latch = false;
        trace.point(Lane::Vdp, cycle, "status", || format!("status = {v:02X}h{}", status_text(v)));
        v
    }

    /// Register `n`'s value `v`, decoded for the `VDP` lane.
    pub fn reg_text(&self, n: u8, v: u8) -> String {
        let bit = |b: u8| v >> b & 1 != 0;
        let on = |b: u8| if bit(b) { "on" } else { "off" };
        let mode4 = if n == 0 { bit(2) } else { self.mode4() };
        let mut parts: Vec<String> = vec![];
        match n {
            0 => {
                parts.push(if bit(2) { "mode 4".into() } else { "TMS9918 modes".into() });
                if bit(1) {
                    parts.push("M2".into());
                }
                parts.push(format!("line int {}", on(4)));
                for (b, what) in [
                    (3, "sprites shifted left 8"),
                    (5, "left column blank"),
                    (6, "top 2 rows don't scroll"),
                    (7, "right 8 columns don't scroll"),
                    (0, "no sync"),
                ] {
                    if bit(b) {
                        parts.push(what.into());
                    }
                }
            }
            1 => {
                parts.push(format!("display {}", on(6)));
                parts.push(format!("frame int {}", on(5)));
                if bit(4) {
                    parts.push("M1".into());
                }
                if bit(3) {
                    parts.push("M3".into());
                }
                parts.push(if bit(1) { "8x16 sprites".into() } else { "8x8 sprites".into() });
                if bit(0) {
                    parts.push("zoomed".into());
                }
            }
            2 if mode4 => parts.push(format!("name table at {:04X}h", (v as u16 & 0x0E) << 10)),
            2 => parts.push(format!("name table at {:04X}h", (v as u16 & 0x0F) << 10)),
            3 if mode4 => parts.push("colour table (unused in mode 4)".into()),
            3 => parts.push(format!("colour table at {:04X}h", (v as u16) << 6)),
            4 if mode4 => parts.push("pattern table (unused in mode 4)".into()),
            4 => parts.push(format!("pattern table at {:04X}h", (v as u16 & 0x07) << 11)),
            5 if mode4 => parts.push(format!("sprite attribute table at {:04X}h", (v as u16 & 0x7E) << 7)),
            5 => parts.push(format!("sprite attribute table at {:04X}h", (v as u16 & 0x7F) << 7)),
            6 if mode4 => parts.push(format!("sprite patterns at {:04X}h", (v as u16 & 0x04) << 11)),
            6 => parts.push(format!("sprite patterns at {:04X}h", (v as u16 & 0x07) << 11)),
            7 if mode4 => parts.push(format!("backdrop: sprite colour {}", v & 0x0F)),
            7 => parts.push(format!("backdrop colour {}, text colour {}", v & 0x0F, v >> 4)),
            8 => parts.push(format!("horizontal scroll {v}")),
            9 => parts.push(format!("vertical scroll {v}")),
            _ => parts.push(format!("line counter reload {v}")),
        }
        format!("reg {n} = {v:02X}h: {}", parts.join(", "))
    }
}

/// The status flags set in `v`, for the lanes: `: frame int, collision`, or nothing.
pub fn status_text(v: u8) -> String {
    let names: Vec<&str> = [(7, "frame int"), (6, "overflow"), (5, "collision")]
        .iter()
        .filter(|(b, _)| v >> b & 1 != 0)
        .map(|p| p.1)
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!(": {}", names.join(", "))
    }
}

impl Component for Vdp {
    /// VRAM, CRAM and the frame buffer are kept as pages (`Sms::memories`): not here.
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
        w.bool(self.latch);
        w.u16(self.addr);
        w.u8(self.code);
        w.u8(self.buffer);
        w.u8(self.cram_latch);
        w.u8(self.status);
        w.u16(self.line);
        w.u16(self.pixel);
        w.u8(self.mclk);
        w.bool(self.h_latch.is_some());
        w.u8(self.h_latched());
        w.u8(self.line_counter);
        w.bool(self.line_pending);
        w.bool(self.int_line);
        w.bool(self.pending.is_some());
        let p = self.pending.unwrap_or(Pending { access: Access::Read, addr: 0, wait: 0 });
        let (kind, v) = match p.access {
            Access::Read => (0, 0),
            Access::Vram(v) => (1, v),
            Access::Cram(v) => (2, v),
        };
        w.u8(kind);
        w.u8(v);
        w.u16(p.addr);
        w.u8(p.wait);
        self.pic.save(w);
    }

    /// Takes the model from `opts`, set before: CRAM is sized for it.
    fn restore(&mut self, r: &mut Reader) {
        if self.cram.len() != cram_size(self.opts.model) {
            self.cram = PagedMem::new(cram_size(self.opts.model));
        }
        self.regs.copy_from_slice(r.bytes());
        self.latch = r.bool();
        self.addr = r.u16();
        self.code = r.u8();
        self.buffer = r.u8();
        self.cram_latch = r.u8();
        self.status = r.u8();
        self.line = r.u16();
        self.pixel = r.u16();
        self.mclk = r.u8();
        let latched = r.bool();
        let h = r.u8();
        self.h_latch = latched.then_some(h);
        self.line_counter = r.u8();
        self.line_pending = r.bool();
        self.int_line = r.bool();
        let pending = r.bool();
        let (kind, v, addr, wait) = (r.u8(), r.u8(), r.u16(), r.u8());
        let access = match kind {
            0 => Access::Read,
            1 => Access::Vram(v),
            _ => Access::Cram(v),
        };
        self.pending = pending.then_some(Pending { access, addr, wait });
        self.pic.restore(r);
        self.raised = 0;
        self.last_reg = None;
        self.lost = false;
    }
}

#[cfg(test)]
mod tests {
    use super::super::options::Video;
    use super::counters::{h_counter, v_counter};
    use super::*;

    fn vdp(model: Model) -> Vdp {
        Vdp::new(Options { model, ..Options::default() })
    }

    /// Sets the address and code with two control port writes, and lets a read's refill land.
    fn command(v: &mut Vdp, t: &mut Trace, addr: u16, code: u8) {
        v.write_ctrl(addr as u8, t, 0);
        v.write_ctrl((addr >> 8) as u8 & 0x3F | code << 6, t, 0);
        settle(v, t);
    }

    /// Ticks until the access waiting has been served.
    fn settle(v: &mut Vdp, t: &mut Trace) {
        while v.pending.is_some() {
            v.tick(t, 0);
        }
    }

    /// A data port write, served.
    fn out(v: &mut Vdp, t: &mut Trace, b: u8) {
        v.write_data(b, t, 0);
        settle(v, t);
    }

    /// A data port read, its refill served.
    fn inp(v: &mut Vdp, t: &mut Trace) -> u8 {
        let b = v.read_data(t, 0);
        settle(v, t);
        b
    }

    #[test]
    fn vram_writes_increment_and_wrap() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::default();
        command(&mut v, &mut t, 0x3FFE, CODE_VRAM_WRITE);
        for b in [1, 2, 3] {
            out(&mut v, &mut t, b);
        }
        assert_eq!((v.vram.read8(0x3FFE), v.vram.read8(0x3FFF), v.vram.read8(0)), (1, 2, 3));
        assert_eq!(v.addr, 1);
        assert_eq!(v.buffer, 3, "a write loads the buffer");
    }

    #[test]
    fn code_0_prefetches_and_reads_go_through_the_buffer() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::default();
        v.vram.write_slice(0x1000, &[0x11, 0x22, 0x33]);
        command(&mut v, &mut t, 0x1000, CODE_VRAM_READ);
        assert_eq!((v.buffer, v.addr), (0x11, 0x1001), "filled at once, the address incremented");
        assert_eq!(inp(&mut v, &mut t), 0x11);
        assert_eq!(inp(&mut v, &mut t), 0x22);
        assert_eq!((v.buffer, v.addr), (0x33, 0x1003));
        // a write in between: the next read gives the written byte, not VRAM's
        out(&mut v, &mut t, 0x99);
        assert_eq!(v.vram.read8(0x1003), 0x99);
        assert_eq!(inp(&mut v, &mut t), 0x99);
    }

    #[test]
    fn the_first_control_byte_sets_the_low_address_at_once() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::default();
        command(&mut v, &mut t, 0x2345, CODE_VRAM_WRITE);
        v.write_ctrl(0x77, &mut t, 0);
        assert!(v.latch);
        assert_eq!(v.addr, 0x2377);
        assert_eq!(v.code, CODE_VRAM_WRITE, "the code waits for the second byte");
    }

    #[test]
    fn the_status_read_clears_the_flags_and_the_latch() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::default();
        v.status = 0xE0 | STATUS_LOW_START;
        v.write_ctrl(0x12, &mut t, 0);
        assert_eq!(v.read_status(&mut t, 0), 0xE0 | STATUS_LOW_START);
        assert_eq!(v.status, STATUS_LOW_START);
        assert!(!v.latch);
        // so this is a first byte again
        v.write_ctrl(0x34, &mut t, 0);
        assert!(v.latch);
        assert_eq!(v.addr & 0xFF, 0x34);
    }

    #[test]
    fn data_port_accesses_clear_the_latch() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::default();
        v.write_ctrl(0x12, &mut t, 0);
        inp(&mut v, &mut t);
        assert!(!v.latch);
        v.write_ctrl(0x12, &mut t, 0);
        out(&mut v, &mut t, 0);
        assert!(!v.latch);
    }

    #[test]
    fn register_writes_set_the_register_and_the_address() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::on();
        v.write_ctrl(0xE2, &mut t, 0);
        v.write_ctrl(0x81, &mut t, 0);
        assert_eq!(v.regs[1], 0xE2);
        assert_eq!((v.addr, v.code, v.last_reg), (0x01E2, CODE_REG, Some(1)));
        // data writes with code 2 go to VRAM
        out(&mut v, &mut t, 0x5A);
        assert_eq!(v.vram.read8(0x01E2), 0x5A);
        v.write_ctrl(0x55, &mut t, 0);
        v.write_ctrl(0x8B, &mut t, 0);
        assert_eq!(v.regs, [0, 0xE2, 0, 0, 0, 0, 0, 0, 0, 0, 0], "register 11 doesn't exist");
        let texts: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Vdp).map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "control byte 1 = E2h: address low byte",
                "reg 1 = E2h: display on, frame int on, 8x16 sprites",
                "VRAM 01E2h = 5Ah",
                "control byte 1 = 55h: address low byte",
                "reg 11 = 55h: no such register (ignored)",
            ]
        );
    }

    #[test]
    fn registers_decoded() {
        let mut v = vdp(Model::Sms2);
        v.regs[0] = 0x06;
        let text = |n, x| v.reg_text(n, x);
        assert_eq!(text(0, 0x36), "reg 0 = 36h: mode 4, M2, line int on, left column blank");
        assert_eq!(
            text(0, 0xC0),
            "reg 0 = C0h: TMS9918 modes, line int off, top 2 rows don't scroll, right 8 columns don't scroll"
        );
        assert_eq!(text(1, 0x91), "reg 1 = 91h: display off, frame int off, M1, 8x8 sprites, zoomed");
        assert_eq!(text(2, 0xFF), "reg 2 = FFh: name table at 3800h");
        assert_eq!(text(3, 0xFF), "reg 3 = FFh: colour table (unused in mode 4)");
        assert_eq!(text(5, 0xFF), "reg 5 = FFh: sprite attribute table at 3F00h");
        assert_eq!(text(6, 0xFB), "reg 6 = FBh: sprite patterns at 0000h");
        assert_eq!(text(7, 0xF3), "reg 7 = F3h: backdrop: sprite colour 3");
        assert_eq!(text(8, 0x10), "reg 8 = 10h: horizontal scroll 16");
        assert_eq!(text(9, 0x20), "reg 9 = 20h: vertical scroll 32");
        assert_eq!(text(10, 0xFF), "reg 10 = FFh: line counter reload 255");
        v.regs[0] = 0;
        let text = |n, x| v.reg_text(n, x);
        assert_eq!(text(2, 0x0E), "reg 2 = 0Eh: name table at 3800h");
        assert_eq!(text(3, 0xFF), "reg 3 = FFh: colour table at 3FC0h");
        assert_eq!(text(4, 0x03), "reg 4 = 03h: pattern table at 1800h");
        assert_eq!(text(7, 0xF4), "reg 7 = F4h: backdrop colour 4, text colour 15");
    }

    #[test]
    fn cram_on_the_master_system() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::default();
        command(&mut v, &mut t, 0x001F, CODE_CRAM);
        out(&mut v, &mut t, 0x3F);
        out(&mut v, &mut t, 0x15);
        assert_eq!((v.cram.read8(0x1F), v.cram.read8(0)), (0x3F, 0x15), "CRAM takes the address's low 5 bits");
        assert_eq!(v.addr, 0x21, "the address itself goes on");
        assert_eq!(v.cram.len(), 32);
    }

    #[test]
    fn the_game_gears_cram_latch() {
        let mut v = vdp(Model::Gg);
        let mut t = Trace::on();
        assert_eq!(v.cram.len(), 64);
        command(&mut v, &mut t, 0x0002, CODE_CRAM);
        out(&mut v, &mut t, 0x34);
        assert_eq!(v.cram.read8(2), 0, "an even byte is only latched");
        out(&mut v, &mut t, 0x0F);
        assert_eq!((v.cram.read8(2), v.cram.read8(3)), (0x34, 0x0F), "the odd one writes both");
        // an odd write alone commits whatever the latch holds
        command(&mut v, &mut t, 0x0007, CODE_CRAM);
        out(&mut v, &mut t, 0x01);
        assert_eq!((v.cram.read8(6), v.cram.read8(7)), (0x34, 0x01));
        // and the address wraps past $3F
        command(&mut v, &mut t, 0x003E, CODE_CRAM);
        for b in [0xAA, 0x0B, 0xCC, 0x0D] {
            out(&mut v, &mut t, b);
        }
        assert_eq!(v.cram.bytes()[0x3E..], [0xAA, 0x0B]);
        assert_eq!(v.cram.bytes()[..2], [0xCC, 0x0D]);
        let texts: Vec<&str> = t.points.iter().filter(|p| p.kind == "data").map(|p| p.text.as_str()).collect();
        assert_eq!(texts[..2], ["CRAM 02h = 34h (latched)", "CRAM 02h = 0F34h (colour 1)"]);
    }

    #[test]
    fn the_beam_steps_a_pixel_and_a_half_a_tick_and_lines_start_every_228() {
        for video in [Video::Ntsc, Video::Pal] {
            let mut v = Vdp::new(Options { video, ..Options::default() });
            let mut t = Trace::default();
            let lines = lines(video) as u64;
            let mut starts = vec![];
            let mut before = v.line;
            for c in 0..lines * 228 + 1 {
                v.tick(&mut t, c);
                if v.line != before {
                    starts.push((c, v.line));
                    before = v.line;
                }
            }
            assert_eq!(starts.len() as u64, lines + 1);
            for (k, &(c, line)) in starts.iter().enumerate() {
                assert_eq!((c, line as u64), (k as u64 * 228, k as u64 % lines), "{video:?}");
            }
            // 3 pixels every 2 ticks: from line 0's start (pixel 329, mid-tick 0)
            let mut v = Vdp::new(Options { video, ..Options::default() });
            let pixels: Vec<(u16, u8)> = (0..4)
                .map(|c| {
                    v.tick(&mut t, c);
                    (v.pixel, v.mclk)
                })
                .collect();
            assert_eq!(pixels, [(330, 5), (331, 10), (333, 5), (334, 10)]);
        }
    }

    #[test]
    fn the_h_latch_and_the_v_counter() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::default();
        assert_eq!(v.h_latched(), H_LATCH_START);
        // 101 ticks enter the pixels that start in their 1515 master clocks: 152 from 329, so 138
        for c in 0..101 {
            v.tick(&mut t, c);
        }
        assert_eq!((v.line, v.pixel), (0, 138));
        v.latch_h();
        assert_eq!(v.h_latched(), 69);
        for c in 101..1000 {
            v.tick(&mut t, c);
        }
        assert_eq!(v.h_latched(), 69, "held");
        // line 218 ($DA), then $D5 on NTSC 192
        while v.line != 219 {
            v.tick(&mut t, 0);
        }
        assert_eq!(v.v_counter(), 0xD5);
        v.regs[0] = 0x06;
        v.regs[1] = 0x10;
        assert_eq!(v.v_counter(), 0xDB, "224 lines: no jump yet");
    }

    #[test]
    fn the_line_lane() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::on();
        for c in 0..228 * 2 {
            v.tick(&mut t, c);
        }
        let runs: Vec<(u64, u64, &str, &str)> =
            t.runs.iter().filter(|r| r.lane == Lane::Line).map(|r| (r.from, r.to, r.kind, r.text.as_str())).collect();
        assert_eq!(
            runs[..5],
            [
                (0, 7, "border", "line 0 (V 00h): left border, line counter 0"),
                (8, 178, "active", "line 0 (V 00h): active display, line counter 0"),
                (179, 188, "border", "line 0 (V 00h): right border, line counter 0"),
                (189, 227, "blank", "line 0 (V 00h): horizontal blanking, line counter 0"),
                (228, 235, "border", "line 1 (V 01h): left border, line counter 0"),
            ]
        );
        assert_eq!(runs.len(), 8);
    }

    /// Runs `v` a frame from its start (its first tick), and returns the cycles each interrupt
    /// was raised in, with the line.
    fn frame_of_interrupts(v: &mut Vdp) -> (Vec<(u64, u16)>, Vec<(u64, u16)>) {
        let mut t = Trace::default();
        let (mut frame, mut line) = (vec![], vec![]);
        for c in 0..lines(v.opts.video) as u64 * 228 {
            v.tick(&mut t, c);
            if v.raised & RAISED_FRAME != 0 {
                frame.push((c, v.line));
            }
            if v.raised & RAISED_LINE != 0 {
                line.push((c, v.line));
            }
        }
        (frame, line)
    }

    #[test]
    fn the_frame_interrupt_is_raised_as_line_193_starts() {
        for (model, video, r0, r1, line) in [
            (Model::Sms2, Video::Ntsc, 0x04, 0x00, 193),
            (Model::Sms2, Video::Pal, 0x04, 0x00, 193),
            (Model::Sms2, Video::Ntsc, 0x06, 0x10, 225),
            (Model::Sms2, Video::Pal, 0x06, 0x08, 241),
            (Model::Sms1, Video::Ntsc, 0x06, 0x10, 193),
        ] {
            let mut v = Vdp::new(Options { model, video, ..Options::default() });
            (v.regs[0], v.regs[1]) = (r0, r1);
            let (frame, _) = frame_of_interrupts(&mut v);
            assert_eq!(frame, [(line as u64 * 228, line)], "{model:?} {video:?} {r0:02X} {r1:02X}");
            let want = [0xC1, 0xE1, 0xF1][[193, 225, 241].iter().position(|&l| l == line).unwrap()];
            assert_eq!(v_counter(line, v.height(), video), want);
            assert_eq!(v.status & 0x80, 0x80);
            assert!(!v.int(), "disabled");
            v.regs[1] |= 0x20;
            assert!(v.int());
            let mut t = Trace::default();
            v.read_status(&mut t, 0);
            assert!(!v.int(), "the status read clears it");
        }
    }

    #[test]
    fn the_line_counter() {
        // register 10 = N: raised on lines N, 2N + 1, ... up to 192, the line after the active
        // display, at the end of each line's active display (pixel 256, 13 + 256 pixels from the
        // line's start: 179 ticks into the line, as line 0 starts in tick 0)
        for (n, want) in [
            (0u8, (0..=192).collect::<Vec<u16>>()),
            (1, (1..=192).step_by(2).collect()),
            (5, (5..=192).step_by(6).collect()),
            (95, vec![95, 191]),
            (192, vec![192]),
            (193, vec![]),
        ] {
            let mut v = vdp(Model::Sms2);
            v.regs[10] = n;
            v.line_counter = n;
            let (_, line) = frame_of_interrupts(&mut v);
            let lines: Vec<u16> = line.iter().map(|p| p.1).collect();
            assert_eq!(lines, want, "reg 10 = {n}");
            for (c, l) in line {
                assert_eq!(c, l as u64 * 228 + 179, "pixel 256 of line {l}");
                assert_eq!(h_counter(LINE_COUNTER_PIXEL), 0x80);
            }
        }
    }

    #[test]
    fn register_10_is_taken_at_the_next_reload_or_underflow() {
        let mut v = vdp(Model::Sms2);
        v.regs[10] = 3;
        v.line_counter = 3;
        let mut t = Trace::default();
        let mut c = 0;
        while v.raised & RAISED_LINE == 0 {
            v.tick(&mut t, c);
            c += 1;
        }
        assert_eq!(v.line, 3);
        v.regs[10] = 10;
        assert_eq!(v.line_counter, 3, "reloaded from the old value at the underflow");
        let (mut first, mut c) = (None, c);
        while first.is_none() {
            v.tick(&mut t, c);
            c += 1;
            if v.raised & RAISED_LINE != 0 {
                first = Some(v.line);
            }
        }
        assert_eq!(first, Some(7), "3 more lines, then the new value");
    }

    #[test]
    fn int_follows_the_enables_and_the_status_read() {
        let mut v = vdp(Model::Sms2);
        let mut t = Trace::default();
        v.line_pending = true;
        assert!(!v.int());
        v.regs[0] = 0x10;
        assert!(v.int());
        assert_eq!(v.int_text(), "line interrupt");
        v.status |= 0x80;
        v.regs[1] = 0x20;
        assert_eq!(v.int_text(), "frame and line interrupts");
        v.regs[0] = 0;
        assert!(v.int());
        assert_eq!(v.int_text(), "frame interrupt");
        v.regs[1] = 0;
        assert!(!v.int(), "disabling releases INT, the flags stay pending");
        assert!(v.line_pending && v.status & 0x80 != 0);
        assert_eq!(v.read_status(&mut t, 0) & 0x80, 0x80);
        assert!(!v.line_pending && v.status & 0x80 == 0, "the status read clears both");
    }

    #[test]
    fn save_and_restore_mid_command() {
        let mut a = vdp(Model::Gg);
        let mut t = Trace::default();
        command(&mut a, &mut t, 0x0004, CODE_CRAM);
        a.write_data(0x56, &mut t, 0);
        a.regs = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
        a.status = 0xA3;
        for _ in 0..1001 {
            a.tick(&mut t, 0);
        }
        // an access waiting for its slot
        a.write_data(0x0F, &mut t, 0);
        a.write_ctrl(0x99, &mut t, 0);
        a.latch_h();
        (a.line_counter, a.line_pending, a.int_line) = (7, true, true);
        let mut w = Writer::new();
        a.save(&mut w);
        // restored into a Master System's VDP set to the Game Gear: CRAM resized
        let mut b = vdp(Model::Sms1);
        b.opts = a.opts;
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!(b.cram.len(), 64);
        assert_eq!(
            (b.regs, b.latch, b.addr, b.code, b.buffer, b.cram_latch, b.status),
            (a.regs, true, a.addr, CODE_CRAM, 0x56, 0x56, 0xA3)
        );
        assert_eq!((b.line, b.pixel, b.mclk, b.h_latch), (a.line, a.pixel, a.mclk, a.h_latch));
        assert_eq!((b.line_counter, b.line_pending, b.int_line), (7, true, true));
        assert_eq!(b.pending, a.pending);
        assert_eq!(a.pending.map(|p| (p.access, p.addr)), Some((Access::Cram(0x0F), 5)));
        assert_eq!(a.mclk, 5, "mid-pixel");
    }
}
