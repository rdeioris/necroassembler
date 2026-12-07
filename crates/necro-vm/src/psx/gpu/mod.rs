//! The GPU: it draws into VRAM (1024x512 16-bit pixels) from the GP0 command words it is sent.
//!
//! Words go into a 16-word FIFO ([`FIFO_WORDS`]); a CPU write to a full FIFO is lost, and the bus
//! tells the breakpoints (`gpufull`). In its own tick (one CPU cycle) the GPU runs down its busy
//! time and, when idle, starts a command once the FIFO holds all of it. A command is drawn when it
//! starts and then keeps the GPU busy for its cost (draw-then-busy): the costs are in timing.rs, in
//! GPU cycles, which are ESTIMATEs; busy time is counted in 1/7 GPU cycle, so 11 units go by each
//! CPU cycle; a command's busy time is overwritten, not added, when it starts and the tick takes
//! whole CPU cycles off it, so a command lasts ceil(7g/11) CPU cycles for g GPU cycles and the
//! rounding remainder is not carried over. A CPU-to-VRAM upload (A0h) stays one drawing until its last word; VRAM-to-CPU reads
//! (C0h) are fetched with GPUREAD, and copies (80h) read each row whole before writing it.
//!
//! GPUSTAT's ready bits follow the FIFO and the busy time: bit 26 (ready for a command) when idle,
//! bit 27 when a read is ready, bit 28 (FIFO not full, ready for DMA) and bit 25 by the direction
//! of GP1(04h); bit 24 is the interrupt GP0(1Fh) asks for, until GP1(02h).
//!
//! Submodules: `command` decodes words (names, roles, parameters), `raster` draws triangles and
//! quads (Gouraud, UV interpolation), `line` lines and polylines, `rect` rectangles, fills and
//! copies, `pixel` the pixel path (modulate, clamp, dither, 5-bit cut, 5-bit blend, mask, write;
//! raw texture only for textured primitives) and `vram` the pixel store.
//!
//! Known gaps: the texture and CLUT caches are not modelled (every fetch reads VRAM), interlace is
//! not drawn, GP1(09h) is ignored, and the timing constants are estimates.

use std::collections::VecDeque;

use super::timing;
use super::video::{self, Video};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub mod command;
pub mod line;
pub mod pixel;
pub mod raster;
pub mod rect;
pub mod vram;

use command::{describe, name, params, roles, vertex_at, xy, Xfer};
use crate::json::{arr, hex, obj, str};
use pixel::{Env, Shade};
use raster::Vertex;

/// Words the GP0 FIFO holds.
pub const FIFO_WORDS: usize = 16;

/// What a command asks of the GPU, for its cost: the lines it spans and the pixels it draws.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Work {
    pub lines: u32,
    pub pixels: u32,
}

/// What the GPU is drawing: its text, and what the debugger outlines.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Drawing {
    pub text: String,
    pub outline: Vec<(i32, i32)>,
    pub page: Option<(i32, i32)>,
    pub clut: Option<(i32, i32)>,
}

/// A polyline in progress: its command word and its last point (colour, position).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Polyline {
    pub cmd: u32,
    pub colour: u32,
    pub xy: u32,
}

/// The display settings the debugger's view draws from (GP1(03h), 05h, 06h, 07h, 08h).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    /// The top-left VRAM pixel shown (GP1(05h)).
    pub start: (i32, i32),
    /// The displayed width in pixels: 256, 320, 512, 640 or 368 (GP1(08h)).
    pub width: i32,
    /// The displayed height in lines: 240, or 480 when interlaced (GP1(08h)).
    pub height: i32,
    /// True for 24-bit colour, false for 15-bit (GP1(08h)).
    pub depth24: bool,
    /// False while the display is blanked (GP1(03h)).
    pub on: bool,
    /// The horizontal range of the screen in dot clocks, start and end (GP1(06h)).
    pub hrange: (u32, u32),
    /// The vertical range of the screen in lines, start and end (GP1(07h)).
    pub vrange: (u32, u32),
}

pub struct Gpu {
    pub vram: PagedMem,
    /// GP0 words waiting, oldest first.
    pub(crate) fifo: VecDeque<u32>,
    /// Units (1/7 GPU cycle) of the current command still to go; 11 go by each CPU cycle.
    pub(crate) busy: u32,
    /// Counts the commands started, so two in a row are two runs on the GPU lane.
    seq: u64,
    /// Odd while the FIFO holds words, and one more each time that changes: the key of the FIFO's run on
    /// the timeline, so a run lasts from the FIFO's first word to its empty (its text shows the depth at
    /// its start).
    fifo_run: u64,
    /// The command being drawn, for the lane and the debugger.
    drawing: Option<Drawing>,
    /// A polyline between its command and its terminator.
    pub(crate) polyline: Option<Polyline>,
    upload: Option<Xfer>,
    download: Option<Xfer>,
    /// E1h..E6h as last written.
    pub(crate) e: [u32; 6],
    display_on: bool,
    dma_dir: u32,
    display_mode: u32,
    display_start: u32,
    hrange_reg: u32,
    vrange_reg: u32,
    read_latch: u32,
    irq: bool,
    irq_raised: bool,
    /// A GP0 write was lost this cycle (the FIFO was full); the bus takes it.
    pub lost: bool,
    pub started0: Option<u8>,
    pub started1: Option<u8>,
}

impl Gpu {
    pub fn new() -> Gpu {
        let mut g = Gpu {
            vram: PagedMem::new(1024 * 512 * 2),
            fifo: VecDeque::new(),
            busy: 0,
            seq: 0,
            fifo_run: 0,
            drawing: None,
            polyline: None,
            upload: None,
            download: None,
            e: [0; 6],
            display_on: false,
            dma_dir: 0,
            display_mode: 0,
            display_start: 0,
            hrange_reg: 0,
            vrange_reg: 0,
            read_latch: 0,
            irq: false,
            irq_raised: false,
            lost: false,
            started0: None,
            started1: None,
        };
        g.reset();
        g
    }

    fn reset(&mut self) {
        self.fifo.clear();
        self.busy = 0;
        self.drawing = None;
        self.polyline = None;
        self.upload = None;
        self.download = None;
        self.e = [0; 6];
        self.display_on = false;
        self.dma_dir = 0;
        self.display_mode = 0;
        self.display_start = 0;
        self.hrange_reg = 0x200 | (0xC00 << 12);
        self.vrange_reg = 0x10 | (0x100 << 10);
        self.irq = false;
        self.irq_raised = false;
    }

    /// A GP0 write by the CPU or DMA: it only queues the word. A full FIFO loses it.
    pub fn gp0(&mut self, w: u32, c: u64, trace: &mut Trace) {
        if self.fifo.len() == FIFO_WORDS {
            self.lost = true;
            trace.point(Lane::Gpu, c, "lost", || format!("GP0 write lost: FIFO full ({w:08X})"));
            return;
        }
        self.fifo.push_back(w);
    }

    /// One CPU cycle of the GPU: the busy time runs down, and an idle GPU starts its next work.
    pub fn tick(&mut self, c: u64, trace: &mut Trace) {
        self.busy = self.busy.saturating_sub(video::UNITS_PER_CPU_CYCLE);
        if self.busy == 0 {
            // an upload is one run, from its command to its last word
            if self.upload.is_none() {
                self.drawing = None;
            }
            self.next(c, trace);
        }
        if let Some(d) = &self.drawing {
            let (seq, text) = (self.seq, &d.text);
            trace.span(Lane::Gpu, c, "draw", seq, || text.clone());
        }
        let n = self.fifo.len();
        if (n > 0) == self.fifo_run.is_multiple_of(2) {
            self.fifo_run += 1;
        }
        if n > 0 {
            trace.span(Lane::GpuFifo, c, "fifo", self.fifo_run, || format!("FIFO {n}/{FIFO_WORDS}"));
        }
    }

    /// Starts the next piece of work, if the FIFO holds it whole.
    fn next(&mut self, c: u64, trace: &mut Trace) {
        if let Some(mut x) = self.upload {
            let Some(w) = self.fifo.pop_front() else { return };
            // E6h applies to each halfword: with "check" a pixel already marked is kept, with "set" the
            // new one is marked (only the fill, 02h, ignores them)
            let (set, check) = (self.e[5] & 1 != 0, self.e[5] & 2 != 0);
            for half in [w & 0xFFFF, w >> 16] {
                let (a, done) = x.next();
                if !(check && self.vram.read16(a) & 0x8000 != 0) {
                    self.vram.write16(a, half as u16 | if set { 0x8000 } else { 0 });
                }
                if done {
                    self.upload = None;
                    return self.busy_for(timing::GPU_UPLOAD_WORD);
                }
            }
            self.upload = Some(x);
            return self.busy_for(timing::GPU_UPLOAD_WORD);
        }
        if let Some(p) = self.polyline {
            return self.polyline_next(p);
        }
        let Some(&w0) = self.fifo.front() else { return };
        let cmd = w0 >> 24;
        let need = params(cmd).min(polyline_start(cmd));
        if self.fifo.len() < need {
            return;
        }
        // a command queued behind a C0h download starts and draws while the download is still pending
        // (what hardware does there is unverified)
        let words: Vec<u32> = self.fifo.drain(..need).collect();
        self.started0 = Some(cmd as u8);
        self.seq += 1;
        trace.point(Lane::Gpu, c, "gp0", || describe(&words));
        let (gpu_cycles, drawing) = self.execute(&words);
        self.drawing = Some(drawing);
        self.busy_for(gpu_cycles);
    }

    /// A command's busy time in units; the tick takes 11 units off whole, so a command lasts
    /// ceil(7 * gpu_cycles / 11) CPU cycles and the remainder is dropped (no carry to the next one).
    fn busy_for(&mut self, gpu_cycles: u32) {
        self.busy = gpu_cycles * 7;
    }

    /// The next point of a polyline, or its terminator.
    fn polyline_next(&mut self, p: Polyline) {
        let gouraud = p.cmd & 0x1000_0000 != 0;
        let Some(&head) = self.fifo.front() else { return };
        if head & 0xF000_F000 == 0x5000_5000 {
            self.fifo.pop_front();
            self.polyline = None;
            return self.busy_for(timing::GPU_COMMAND);
        }
        if self.fifo.len() < 1 + gouraud as usize {
            return;
        }
        let colour = if gouraud { self.fifo.pop_front().unwrap() } else { p.colour };
        let to = self.fifo.pop_front().unwrap();
        self.seq += 1;
        let (cost, outline) = self.draw_line(p.cmd, p.colour, p.xy, colour, to);
        self.drawing = Some(Drawing {
            text: format!("{} polyline segment {} {}", if gouraud { "Gouraud" } else { "Flat" }, xy(p.xy), xy(to)),
            outline,
            ..Default::default()
        });
        self.polyline = Some(Polyline { colour, xy: to, ..p });
        self.busy_for(cost);
    }

    /// Draws one line (a single line, or a polyline segment) and returns its cost in GPU cycles and
    /// its end points for the outline.
    fn draw_line(&mut self, cmd: u32, c0: u32, xy0: u32, c1: u32, xy1: u32) -> (u32, Vec<(i32, i32)>) {
        let env = Env::from(&self.e);
        let vertex = |c: u32, p: u32| Vertex {
            x: sext11(p) + env.offset.0,
            y: sext11(p >> 16) + env.offset.1,
            rgb: rgb8(c),
            uv: (0, 0),
        };
        let (a, b) = (vertex(c0, xy0), vertex(c1, xy1));
        let s = Shade { semi: cmd & 0x0200_0000 != 0, dither: env.dither, blend: env.blend, ..Default::default() };
        let work = line::line(&mut self.vram, &env, &s, a, b);
        (timing::GPU_LINE_SETUP + work.pixels * pixel_cost(&s), vec![(a.x, a.y), (b.x, b.y)])
    }

    /// Does a command's work and returns its cost in GPU cycles and what to show for it.
    fn execute(&mut self, words: &[u32]) -> (u32, Drawing) {
        let w0 = words[0];
        let mut cost = timing::GPU_COMMAND;
        let mut outline = Vec::new();
        match w0 >> 24 {
            0x02 => {
                let work = rect::fill(&mut self.vram, words);
                let (x, y) = ((words[1] & 0x3F0) as i32, ((words[1] >> 16) & 0x1FF) as i32);
                let (w, h) = ((((words[2] & 0x3FF) + 0xF) & !0xF) as i32, ((words[2] >> 16) & 0x1FF) as i32);
                outline = vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                cost = timing::GPU_FILL_SETUP + work.lines * timing::GPU_PER_LINE + work.pixels * timing::GPU_PIXEL;
            }
            0x1F => self.irq = true,
            0x20..=0x3F => {
                let cmd = w0 >> 24;
                let (g, q, t) = (cmd & 0x10 != 0, cmd & 8 != 0, cmd & 4 != 0);
                let n = if q { 4 } else { 3 };
                let offset = Env::from(&self.e).offset;
                let mut vs = [Vertex::default(); 4];
                let mut clut = (0, 0);
                for (k, v) in vs.iter_mut().enumerate().take(n) {
                    let i = vertex_at(cmd, k);
                    let colour = if g && k > 0 { words[i - 1] } else { w0 };
                    let uvw = if t { words[i + 1] } else { 0 };
                    *v = Vertex {
                        x: sext11(words[i]) + offset.0,
                        y: sext11(words[i] >> 16) + offset.1,
                        rgb: rgb8(colour),
                        uv: (uvw as u8, (uvw >> 8) as u8),
                    };
                    if t && k == 0 {
                        clut = pixel::clut_attr(uvw >> 16);
                    }
                    if t && k == 1 {
                        // the polygon's texture page becomes the drawing mode's (and GPUSTAT's)
                        self.e[0] = (self.e[0] & !0x9FF) | ((uvw >> 16) & 0x9FF);
                    }
                }
                let env = Env::from(&self.e);
                let s = Shade {
                    textured: t,
                    raw: t && cmd & 1 != 0,
                    semi: cmd & 2 != 0,
                    dither: env.dither && (g || (t && cmd & 1 == 0)),
                    page: env.page,
                    clut,
                    depth: env.depth,
                    blend: env.blend,
                };
                let mut work = raster::triangle(&mut self.vram, &env, &s, [vs[0], vs[1], vs[2]]);
                if q {
                    let w2 = raster::triangle(&mut self.vram, &env, &s, [vs[1], vs[2], vs[3]]);
                    work = Work { lines: work.lines + w2.lines, pixels: work.pixels + w2.pixels };
                }
                let per = timing::GPU_POLY_SETUP
                    + if g { timing::GPU_GOURAUD_SETUP } else { 0 }
                    + if t { timing::GPU_TEXTURE_SETUP } else { 0 };
                let cost = (n as u32 - 2) * per + work.lines * timing::GPU_PER_LINE + work.pixels * pixel_cost(&s);
                let outline = vs[..n].iter().map(|p| (p.x, p.y)).collect();
                return (cost, Drawing { text: describe(words), outline, page: t.then_some(env.page), clut: t.then_some(clut) });
            }
            0x40..=0x5F => {
                let poly = w0 & 0x0800_0000 != 0;
                let g = w0 & 0x1000_0000 != 0;
                // flat: cmd, xy0, xy1.  Gouraud: cmd(colour0), xy0, colour1, xy1.
                let (c1, xy1) = if g { (words[2], words[3]) } else { (w0, words[2]) };
                let (cost, outline) = self.draw_line(w0, w0, words[1], c1, xy1);
                if poly {
                    self.polyline = Some(Polyline { cmd: w0, colour: c1, xy: xy1 });
                }
                return (cost, Drawing { text: describe(words), outline, ..Default::default() });
            }
            0x60..=0x7F => {
                let cmd = w0 >> 24;
                let env = Env::from(&self.e);
                let t = cmd & 4 != 0;
                let (x, y) = (sext11(words[1]) + env.offset.0, sext11(words[1] >> 16) + env.offset.1);
                let (w, h) = match (cmd >> 3) & 3 {
                    0 => {
                        let s = words[2 + t as usize];
                        ((s & 0x3FF) as i32, ((s >> 16) & 0x1FF) as i32)
                    }
                    1 => (1, 1),
                    2 => (8, 8),
                    _ => (16, 16),
                };
                let uvw = if t { words[2] } else { 0 };
                // plot() takes dither, blend, page and depth from the Shade, so the E1h settings are
                // folded in here; rectangles are never dithered.
                let s = Shade {
                    textured: t,
                    raw: t && cmd & 1 != 0,
                    semi: cmd & 2 != 0,
                    dither: false,
                    page: env.page,
                    clut: pixel::clut_attr(uvw >> 16),
                    depth: env.depth,
                    blend: env.blend,
                };
                let work = rect::rectangle(&mut self.vram, &env, &s, x, y, w, h, rgb8(w0), ((uvw & 0xFF) as u8, ((uvw >> 8) & 0xFF) as u8));
                cost = timing::GPU_RECT_SETUP + work.lines * timing::GPU_PER_LINE + work.pixels * pixel_cost(&s);
                let d = Drawing {
                    text: describe(words),
                    outline: vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
                    page: t.then_some(env.page),
                    clut: t.then_some(s.clut),
                };
                return (cost, d);
            }
            0x80..=0x9F => {
                let work = rect::copy(&mut self.vram, &Env::from(&self.e), words);
                let (x, y) = ((words[2] & 0x3FF) as i32, ((words[2] >> 16) & 0x1FF) as i32);
                let (w, h) = command::size_of(words[3]);
                let (w, h) = (w as i32, h as i32);
                outline = vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                cost = timing::GPU_COPY_SETUP + work.lines * timing::GPU_PER_LINE + work.pixels * timing::GPU_COPY_PIXEL;
            }
            0xA0..=0xBF => self.upload = Some(Xfer::from(words)),
            0xC0..=0xDF => {
                self.download = Some(Xfer::from(words));
                cost = timing::GPU_DOWNLOAD_SETUP;
            }
            c @ 0xE1..=0xE6 => self.e[(c - 0xE1) as usize] = w0 & 0xFF_FFFF,
            _ => {}
        }
        (cost, Drawing { text: describe(words), outline, ..Default::default() })
    }

    pub fn gp1(&mut self, w: u32, c: u64, trace: &mut Trace) {
        let cmd = (w >> 24) & 0x3F;
        self.started1 = Some(cmd as u8);
        let text = match cmd {
            0x00 => {
                self.reset();
                "reset".to_string()
            }
            0x01 => {
                self.fifo.clear();
                self.polyline = None;
                self.upload = None;
                self.download = None;
                "reset command buffer".into()
            }
            0x02 => {
                self.irq = false;
                self.irq_raised = false;
                "acknowledge interrupt".into()
            }
            0x03 => {
                self.display_on = w & 1 == 0;
                format!("display {}", if self.display_on { "on" } else { "off" })
            }
            0x04 => {
                self.dma_dir = w & 3;
                format!("DMA direction {}", ["off", "FIFO", "CPU to GPU", "GPU to CPU"][self.dma_dir as usize])
            }
            0x05 => {
                self.display_start = w & 0x7FFFF;
                format!("display start ({},{})", w & 0x3FF, (w >> 10) & 0x1FF)
            }
            0x06 => {
                self.hrange_reg = w & 0xFF_FFFF;
                format!("horizontal display range {}..{}", w & 0xFFF, (w >> 12) & 0xFFF)
            }
            0x07 => {
                self.vrange_reg = w & 0xF_FFFF;
                format!("vertical display range {}..{}", w & 0x3FF, (w >> 10) & 0x3FF)
            }
            0x08 => {
                self.display_mode = w & 0xFF;
                format!("display mode {}x{}", display_width(w), display_height(w))
            }
            0x10..=0x1F => {
                self.read_latch = match w & 7 {
                    2 => self.e[1] & 0xF_FFFF,
                    3 => self.e[2] & 0xF_FFFF,
                    4 => self.e[3] & 0xF_FFFF,
                    5 => self.e[4] & 0x3F_FFFF,
                    7 => 2,
                    _ => self.read_latch,
                };
                "get GPU info".into()
            }
            c => format!("unknown command {c:02X}h"),
        };
        trace.point(Lane::Gpu, c, "gp1", || format!("GP1 {text}"));
    }

    pub fn gpuread(&mut self) -> u32 {
        let Some(mut x) = self.download else { return self.read_latch };
        let mut v = 0;
        for k in 0..2 {
            let (a, done) = x.next();
            v |= (self.vram.read16(a) as u32) << (16 * k);
            if done {
                self.download = None;
                return v;
            }
        }
        self.download = Some(x);
        v
    }

    pub fn stat(&self, video: &Video) -> u32 {
        let e1 = self.e[0];
        let m = self.display_mode;
        let mut s = e1 & 0x7FF;
        s |= (self.e[5] & 3) << 11;
        s |= ((e1 >> 11) & 1) << 15;
        s |= ((m >> 6) & 1) << 16 | (m & 3) << 17 | ((m >> 2) & 1) << 19 | ((m >> 3) & 1) << 20;
        s |= ((m >> 4) & 1) << 21 | ((m >> 5) & 1) << 22;
        s |= (!self.display_on as u32) << 23;
        s |= (self.irq as u32) << 24;
        let idle = self.busy == 0;
        s |= (self.dma_request() as u32) << 25 | ((self.fifo.is_empty() && idle) as u32) << 26;
        s |= ((self.download.is_some() && idle) as u32) << 27 | ((self.fifo.len() < FIFO_WORDS) as u32) << 28;
        s |= self.dma_dir << 29;
        s |= (video.odd as u32) << 31;
        s
    }

    /// GPUSTAT bit 25, by the DMA direction (GP1(04h)): off, the FIFO isn't full, ready for a DMA
    /// block (bit 28), ready to send VRAM (bit 27).
    pub fn dma_request(&self) -> bool {
        match self.dma_dir {
            0 => false,
            1 | 2 => self.fifo.len() < FIFO_WORDS,
            _ => self.download.is_some() && self.busy == 0,
        }
    }

    /// True when nothing is queued and nothing is being worked on.
    pub fn idle(&self) -> bool {
        self.fifo.is_empty() && self.busy == 0
    }

    /// True when a GP0 write would be lost: the FIFO holds `FIFO_WORDS` words.
    pub fn stat_fifo_full(&self) -> bool {
        self.fifo.len() == FIFO_WORDS
    }

    /// CPU cycles until the current command is done.
    pub fn busy_cycles(&self) -> u32 {
        self.busy.div_ceil(video::UNITS_PER_CPU_CYCLE)
    }

    pub fn read(&mut self, off: u32, video: &Video) -> u32 {
        if off < 4 { self.gpuread() } else { self.stat(video) }
    }

    pub fn write(&mut self, off: u32, v: u32, c: u64, trace: &mut Trace) {
        if off < 4 { self.gp0(v, c, trace) } else { self.gp1(v, c, trace) }
    }

    pub fn dot_divider(&self) -> u32 {
        let m = self.display_mode;
        if m & 0x40 != 0 { 7 } else { [10, 8, 5, 4][(m & 3) as usize] }
    }

    pub fn vrange(&self) -> (u32, u32) {
        (self.vrange_reg & 0x3FF, (self.vrange_reg >> 10) & 0x3FF)
    }

    /// The display settings as the debugger's view draws them.
    pub fn display(&self) -> Display {
        let m = self.display_mode;
        Display {
            start: ((self.display_start & 0x3FF) as i32, ((self.display_start >> 10) & 0x1FF) as i32),
            width: display_width(m),
            height: display_height(m),
            depth24: m & 0x10 != 0,
            on: self.display_on,
            hrange: (self.hrange_reg & 0xFFF, (self.hrange_reg >> 12) & 0xFFF),
            vrange: self.vrange(),
        }
    }

    /// The GPU as the debugger's state JSON: drawing settings, display, the FIFO grouped by command
    /// with each word's role, the command being drawn and any transfer in progress.
    pub fn state_json(&self) -> String {
        let env = Env::from(&self.e);
        let d = self.display();
        let pair = |(a, b): (i32, i32)| arr([a.to_string(), b.to_string()]);
        let quad = |(a, b, c, d): (i32, i32, i32, i32)| arr([a, b, c, d].map(|v| v.to_string()));
        let flag = |b: bool| b.to_string();
        let env_json = obj(&[
            ("page", pair(env.page)),
            ("depth", str(["4-bit", "8-bit", "15-bit"][env.depth as usize])),
            ("blend", env.blend.to_string()),
            ("dither", flag(env.dither)),
            ("flip", arr([flag(env.flip.0), flag(env.flip.1)])),
            ("window", arr([env.window.0, env.window.1, env.window.2, env.window.3].map(|v| v.to_string()))),
            ("area", quad(env.area)),
            ("offset", pair(env.offset)),
            ("mask", obj(&[("set", flag(env.set_mask)), ("check", flag(env.check_mask))])),
        ]);
        let range = |(a, b): (u32, u32)| arr([a.to_string(), b.to_string()]);
        let display = obj(&[
            ("start", pair(d.start)),
            ("width", d.width.to_string()),
            ("height", d.height.to_string()),
            ("depth24", flag(d.depth24)),
            ("on", flag(d.on)),
            ("hrange", range(d.hrange)),
            ("vrange", range(d.vrange)),
            ("dma", self.dma_dir.to_string()),
        ]);
        let drawing = match &self.drawing {
            None => "null".to_string(),
            Some(d) => obj(&[
                ("text", str(&d.text)),
                ("cycles_left", self.busy_cycles().to_string()),
                ("outline", arr(d.outline.iter().map(|&p| pair(p)))),
                ("page", d.page.map_or("null".to_string(), pair)),
                ("clut", d.clut.map_or("null".to_string(), pair)),
            ]),
        };
        let transfer = |x: &Option<Xfer>, what: &str| match x {
            None => "null".to_string(),
            Some(x) => obj(&[
                ("text", str(&format!("{what} ({},{}) {}x{}", x.x, x.y, x.w, x.h))),
                ("done", x.i.to_string()),
                ("total", (x.w * x.h).to_string()),
            ]),
        };
        obj(&[
            ("env", env_json),
            ("display", display),
            ("depth", self.fifo.len().to_string()),
            ("fifo", self.fifo_json()),
            ("drawing", drawing),
            ("upload", transfer(&self.upload, "CPU to VRAM")),
            ("download", transfer(&self.download, "VRAM to CPU")),
        ])
    }

    /// The FIFO from its head, grouped: the rest of an upload's pixels, the rest of a polyline's
    /// points, then one group per command with the words it still misses.
    fn fifo_json(&self) -> String {
        enum Next {
            Command,
            Pixels(usize),
            Points(bool),
        }
        let words: Vec<u32> = self.fifo.iter().copied().collect();
        let mut next = match (&self.upload, &self.polyline) {
            (Some(x), _) => Next::Pixels(((x.w * x.h - x.i) as usize).div_ceil(2)),
            (None, Some(p)) => Next::Points(p.cmd & 0x1000_0000 != 0),
            _ => Next::Command,
        };
        let group = |name: &str, missing: usize, chunk: &[u32], roles: Vec<String>| {
            let ws = chunk.iter().zip(roles).map(|(&w, role)| obj(&[("hex", hex(w)), ("role", str(&role))]));
            obj(&[("name", str(name)), ("missing", missing.to_string()), ("words", arr(ws))])
        };
        let mut groups = Vec::new();
        let mut pos = 0;
        while pos < words.len() {
            let rest = &words[pos..];
            match next {
                Next::Pixels(left) => {
                    let n = left.min(rest.len());
                    let roles = rest[..n].iter().map(|w| format!("pixels {:04X} {:04X}", w & 0xFFFF, w >> 16)).collect();
                    groups.push(group("CPU to VRAM data", left - n, &rest[..n], roles));
                    pos += n;
                    next = Next::Command;
                }
                Next::Points(_) if rest[0] & 0xF000_F000 == 0x5000_5000 => {
                    groups.push(group("Polyline terminator", 0, &rest[..1], vec!["terminator".into()]));
                    pos += 1;
                    next = Next::Command;
                }
                Next::Points(g) => {
                    let need = 1 + g as usize;
                    let n = need.min(rest.len());
                    let roles = if g { vec!["colour", "next point"] } else { vec!["next point"] };
                    let roles = roles.into_iter().take(n).map(String::from).collect();
                    groups.push(group("Polyline point", need - n, &rest[..n], roles));
                    pos += n;
                }
                Next::Command => {
                    let cmd = rest[0] >> 24;
                    let need = params(cmd).min(polyline_start(cmd));
                    let n = need.min(rest.len());
                    groups.push(group(&name(cmd), need - n, &rest[..n], roles(&rest[..n])));
                    pos += n;
                    if n == need {
                        next = match cmd {
                            0xA0..=0xBF => {
                                let x = Xfer::from(rest);
                                Next::Pixels(((x.w * x.h) as usize).div_ceil(2))
                            }
                            _ if polyline_start(cmd) != usize::MAX => Next::Points(cmd & 0x10 != 0),
                            _ => Next::Command,
                        };
                    }
                }
            }
        }
        arr(groups)
    }

    /// True once when GP0(1Fh) asks for an interrupt; GPUSTAT bit 24 stays until GP1(02h).
    pub fn take_irq(&mut self) -> bool {
        let new = self.irq && !self.irq_raised;
        self.irq_raised = self.irq;
        new
    }
}

/// The displayed width for a GP1(08h) mode: bit 6 selects 368, else bits 0-1 pick 256, 320, 512 or 640.
fn display_width(mode: u32) -> i32 {
    if mode & 0x40 != 0 { 368 } else { [256, 320, 512, 640][(mode & 3) as usize] }
}

/// The displayed height for a GP1(08h) mode: 480 only when bit 2 (480 lines) and bit 5 (interlace) are both set.
fn display_height(mode: u32) -> i32 {
    if mode & 0x24 == 0x24 { 480 } else { 240 }
}

/// The first words of a polyline (command, first point, second point); usize::MAX otherwise.
fn polyline_start(cmd: u32) -> usize {
    match cmd {
        0x48..=0x4F => 3,
        0x58..=0x5F => 4,
        _ => usize::MAX,
    }
}

/// An 11-bit signed coordinate from the low bits.
fn sext11(v: u32) -> i32 {
    ((v & 0x7FF) as i32) << 21 >> 21
}

/// A command or colour word's 24-bit colour as 8-bit channels.
fn rgb8(w: u32) -> [u8; 3] {
    [w as u8, (w >> 8) as u8, (w >> 16) as u8]
}

/// GPU cycles one pixel of a primitive costs.
fn pixel_cost(s: &Shade) -> u32 {
    let base = if s.textured { timing::GPU_PIXEL_TEXTURED } else { timing::GPU_PIXEL };
    base + if s.semi { timing::GPU_PIXEL_BLEND } else { 0 }
}

fn put_xfer(w: &mut Writer, x: &Option<Xfer>) {
    w.bool(x.is_some());
    let x = x.unwrap_or_default();
    for v in [x.x, x.y, x.w, x.h, x.i] {
        w.u32(v);
    }
}

fn get_xfer(r: &mut Reader) -> Option<Xfer> {
    let some = r.bool();
    let x = Xfer { x: r.u32(), y: r.u32(), w: r.u32(), h: r.u32(), i: r.u32() };
    some.then_some(x)
}

fn pack(p: Option<(i32, i32)>) -> Option<u32> {
    p.map(|(x, y)| (x as u32) << 16 | (y as u32 & 0xFFFF))
}

fn unpack(v: Option<u32>) -> Option<(i32, i32)> {
    v.map(|v| ((v >> 16) as i16 as i32, v as u16 as i16 as i32))
}

impl Component for Gpu {
    fn save(&self, w: &mut Writer) {
        w.u32(self.fifo.len() as u32);
        self.fifo.iter().for_each(|&v| w.u32(v));
        w.u32(self.busy);
        w.u64(self.seq);
        w.u64(self.fifo_run);
        w.bool(self.drawing.is_some());
        if let Some(d) = &self.drawing {
            w.bytes(d.text.as_bytes());
            w.u32(d.outline.len() as u32);
            for &(x, y) in &d.outline {
                w.u32(x as u32);
                w.u32(y as u32);
            }
            w.opt_u32(pack(d.page));
            w.opt_u32(pack(d.clut));
        }
        w.bool(self.polyline.is_some());
        let p = self.polyline.unwrap_or(Polyline { cmd: 0, colour: 0, xy: 0 });
        for v in [p.cmd, p.colour, p.xy] {
            w.u32(v);
        }
        put_xfer(w, &self.upload);
        put_xfer(w, &self.download);
        self.e.iter().for_each(|&v| w.u32(v));
        w.bool(self.display_on);
        for v in [self.dma_dir, self.display_mode, self.display_start, self.hrange_reg, self.vrange_reg, self.read_latch] {
            w.u32(v);
        }
        w.bool(self.irq);
        w.bool(self.irq_raised);
    }
    fn restore(&mut self, r: &mut Reader) {
        let n = r.u32();
        self.fifo = (0..n).map(|_| r.u32()).collect();
        self.busy = r.u32();
        self.seq = r.u64();
        self.fifo_run = r.u64();
        self.drawing = r.bool().then(|| {
            let text = String::from_utf8_lossy(r.bytes()).into_owned();
            let n = r.u32();
            let outline = (0..n).map(|_| (r.u32() as i32, r.u32() as i32)).collect();
            Drawing { text, outline, page: unpack(r.opt_u32()), clut: unpack(r.opt_u32()) }
        });
        let some = r.bool();
        let p = Polyline { cmd: r.u32(), colour: r.u32(), xy: r.u32() };
        self.polyline = some.then_some(p);
        self.upload = get_xfer(r);
        self.download = get_xfer(r);
        for v in &mut self.e {
            *v = r.u32();
        }
        self.display_on = r.bool();
        self.dma_dir = r.u32();
        self.display_mode = r.u32();
        self.display_start = r.u32();
        self.hrange_reg = r.u32();
        self.vrange_reg = r.u32();
        self.read_latch = r.u32();
        self.irq = r.bool();
        self.irq_raised = r.bool();
        self.lost = false;
        self.started0 = None;
        self.started1 = None;
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::Gpu;
    use crate::Trace;

    /// Writes each word as the CPU would, waiting while the FIFO is full, then runs the GPU until
    /// it is idle with an empty FIFO. Returns the cycles it took.
    pub(crate) fn feed(g: &mut Gpu, words: &[u32]) -> u64 {
        let mut t = Trace::default();
        let mut c = 0u64;
        for &w in words {
            while g.fifo.len() == super::FIFO_WORDS {
                g.tick(c, &mut t);
                c += 1;
            }
            g.gp0(w, c, &mut t);
        }
        while !g.fifo.is_empty() || g.busy > 0 {
            g.tick(c, &mut t);
            c += 1;
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::testing::feed;
    use super::*;
    use crate::psx::timing;
    use crate::psx::video::Video;
    use crate::{Lane, Trace};

    #[test]
    fn counts_parameters_and_reports_each_command() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for w in [0x2800_00FF, 0, 0x0000_0010, 0x0010_0000, 0x0010_0010] {
            g.gp0(w, 7, &mut t);
        }
        g.tick(8, &mut t);
        assert_eq!(t.points.len(), 1);
        assert_eq!(t.points[0].text, "Flat quad (0,0) (16,0) (0,16) (16,16)");
        assert_eq!(g.started0, Some(0x28));
    }

    #[test]
    fn uploads_and_downloads_vram() {
        let mut g = Gpu::new();
        feed(&mut g, &[0xA000_0000, 0x0002_0004, 0x0002_0002, 0x2222_1111, 0x4444_3333]);
        assert_eq!(g.vram.read16((2 * 1024 + 4) * 2), 0x1111);
        assert_eq!(g.vram.read16((3 * 1024 + 5) * 2), 0x4444);
        feed(&mut g, &[0xC000_0000, 0x0002_0004, 0x0002_0002]);
        assert_ne!(g.stat(&Video::default()) & (1 << 27), 0, "ready to send VRAM");
        assert_eq!(g.gpuread(), 0x2222_1111);
        assert_eq!(g.gpuread(), 0x4444_3333);
        assert_eq!(g.stat(&Video::default()) & (1 << 27), 0);
    }

    #[test]
    fn polylines_end_at_the_terminator() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        let words = [0x4800_FFFF, 0, 0x0010_0010, 0x0020_0000, 0x5555_5555, 0x0200_0000, 0, 0x0001_0001];
        for &w in &words {
            g.gp0(w, 0, &mut t);
        }
        for c in 0..300 {
            g.tick(c, &mut t);
        }
        assert_eq!(t.points[0].text, "Flat polyline from (0,0)");
        assert_eq!(t.points[1].text, "Fill (0,0) 16x1 with colour 000000");
    }

    #[test]
    fn status_and_settings() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        let v = Video::default();
        assert_ne!(g.stat(&v) & (1 << 23), 0, "display off after reset");
        g.gp1(0x0300_0000, 0, &mut t);
        g.gp1(0x0400_0002, 0, &mut t);
        g.gp1(0x0800_0001, 0, &mut t);
        let s = g.stat(&v);
        assert_eq!(s & (1 << 23), 0);
        assert_eq!((s >> 29) & 3, 2);
        assert_eq!((s >> 17) & 3, 1);
        assert_eq!(s & ((1 << 26) | (1 << 28)), (1 << 26) | (1 << 28));
        assert_eq!(g.dot_divider(), 8);
        feed(&mut g, &[0x1F00_0000]);
        assert!(g.take_irq());
        assert!(!g.take_irq(), "raised once");
        assert_ne!(g.stat(&v) & (1 << 24), 0, "the flag stays");
        g.gp1(0x0200_0000, 0, &mut t);
        assert_eq!(g.stat(&v) & (1 << 24), 0);
    }

    #[test]
    fn a_command_waits_in_the_fifo_until_the_gpu_ticks() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for w in [0x0200_00FF, 0x0000_0000, 0x0001_0010] {
            g.gp0(w, 0, &mut t);
        }
        assert_eq!(g.vram.read16(0), 0, "nothing drawn before the tick");
        assert_eq!(g.fifo.len(), 3);
        g.tick(1, &mut t);
        assert_eq!(g.vram.read16(0), 0x001F, "drawn when it starts");
        assert!(g.fifo.is_empty());
        assert!(g.busy > 0, "then busy");
        assert_eq!(t.points[0].text, "Fill (0,0) 16x1 with colour 0000FF");
    }

    #[test]
    fn a_fill_stays_busy_for_its_cost() {
        let mut g = Gpu::new();
        // 16x2: setup + 2 lines + 32 pixels, in GPU cycles; 7 units each, 11 units per CPU cycle
        let gpu = timing::GPU_FILL_SETUP + 2 * timing::GPU_PER_LINE + 32 * timing::GPU_PIXEL;
        let cycles = feed(&mut g, &[0x0200_0000, 0, 0x0002_0010]);
        // the writes take no cycle in feed(); one tick starts the fill, then the busy time runs out
        assert_eq!(cycles, 1 + (gpu as u64 * 7).div_ceil(11));
    }

    #[test]
    fn gpustat_ready_bits_follow_the_fifo_and_the_busy_time() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        let v = Video::default();
        let s = g.stat(&v);
        assert_ne!(s & (1 << 26), 0, "idle: ready for a command");
        assert_ne!(s & (1 << 28), 0, "ready for DMA");
        g.gp0(0x0200_0000, 0, &mut t);
        assert_eq!(g.stat(&v) & (1 << 26), 0, "a word in the FIFO");
        for w in [0, 0x0010_0010] {
            g.gp0(w, 0, &mut t);
        }
        g.tick(1, &mut t);
        assert_eq!(g.stat(&v) & (1 << 26), 0, "busy");
        for _ in 0..16 {
            g.gp0(0xE100_0000, 0, &mut t);
        }
        assert_eq!(g.stat(&v) & (1 << 28), 0, "FIFO full");
        g.gp1(0x0400_0001, 0, &mut t);
        assert!(!g.dma_request(), "direction 1: the FIFO is full");
        g.gp1(0x0100_0000, 0, &mut t);
        assert!(g.dma_request(), "GP1(01h) emptied it");
    }

    #[test]
    fn a_write_to_a_full_fifo_is_lost_and_flagged() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for _ in 0..16 {
            g.gp0(0xE100_0000, 0, &mut t);
        }
        assert!(!g.lost);
        g.gp0(0xE200_0000, 5, &mut t);
        assert!(g.lost);
        assert_eq!(g.fifo.len(), 16);
        assert!(t.points.iter().any(|p| p.kind == "lost" && p.text == "GP0 write lost: FIFO full (E2000000)"));
    }

    #[test]
    fn an_upload_streams_through_the_fifo() {
        let mut g = Gpu::new();
        let words = [0xA000_0000, 0x0002_0004, 0x0002_0002, 0x2222_1111, 0x4444_3333];
        feed(&mut g, &words);
        assert_eq!(g.vram.read16((2 * 1024 + 4) * 2), 0x1111);
        assert_eq!(g.vram.read16((3 * 1024 + 5) * 2), 0x4444);
    }

    #[test]
    fn a_download_is_ready_after_its_setup() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        let v = Video::default();
        feed(&mut g, &[0xA000_0000, 0, 0x0001_0002, 0x2222_1111]);
        for w in [0xC000_0000, 0, 0x0001_0002] {
            g.gp0(w, 0, &mut t);
        }
        g.tick(0, &mut t);
        assert_eq!(g.stat(&v) & (1 << 27), 0, "not yet");
        while g.busy > 0 {
            g.tick(0, &mut t);
        }
        assert_ne!(g.stat(&v) & (1 << 27), 0);
        assert_eq!(g.gpuread(), 0x2222_1111);
    }

    #[test]
    fn the_gpu_lane_shows_each_command_for_its_busy_time() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for w in [0x0200_0000, 0, 0x0001_0010, 0xE100_0000] {
            g.gp0(w, 0, &mut t);
        }
        for c in 1..200 {
            g.tick(c, &mut t);
        }
        let runs: Vec<_> = t.runs.iter().filter(|r| r.lane == Lane::Gpu).collect();
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(runs[0].kind, "draw");
        assert!(runs[0].text.starts_with("Fill"));
        assert!(runs[1].from > runs[0].to, "the second starts after the first is done");
        assert!(t.runs.iter().any(|r| r.lane == Lane::GpuFifo && r.text == "FIFO 1/16"), "the E1h waits");
    }

    #[test]
    fn the_fifo_is_one_run_while_it_holds_words_and_shows_its_first_depth() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        let mut c = 0;
        // DMA keeps topping the FIFO up, so its depth changes every cycle but it is never empty
        for w in [0xE100_0000u32, 0xE100_0000, 0xE100_0000, 0xE100_0000] {
            g.gp0(w, c, &mut t);
            g.tick(c, &mut t);
            c += 1;
        }
        for _ in 0..40 {
            g.tick(c, &mut t);
            c += 1;
        }
        for _ in 0..2 {
            g.gp0(0xE100_0000, c, &mut t);
        }
        g.tick(c, &mut t);
        let runs: Vec<_> = t.runs.iter().filter(|r| r.lane == Lane::GpuFifo).collect();
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(runs[0].text, "FIFO 1/16");
    }

    #[test]
    fn an_upload_is_one_run_on_the_gpu_lane() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for w in [0xA000_0000, 0, 0x0001_0008, 1, 2, 3, 4] {
            g.gp0(w, 0, &mut t);
        }
        for c in 1..100 {
            g.tick(c, &mut t);
        }
        let runs: Vec<_> = t.runs.iter().filter(|r| r.lane == Lane::Gpu).collect();
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert!(runs[0].text.starts_with("CPU to VRAM"));
        assert!(g.drawing.is_none(), "cleared when the transfer is done");
    }

    #[test]
    fn gp1_10h_reports_the_drawing_settings_and_the_version() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        feed(&mut g, &[0xE200_1234, 0xE300_5678, 0xE400_9ABC, 0xE500_0DEF]);
        for (index, want) in [(2, 0x0000_1234), (3, 0x0000_5678), (4, 0x0000_9ABC), (5, 0x0000_0DEF), (7, 2)] {
            g.gp1(0x1000_0000 | index, 0, &mut t);
            assert_eq!(g.gpuread(), want, "index {index}");
        }
    }

    #[test]
    fn the_display_follows_gp1() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        g.gp1(0x0500_0000 | (240 << 10) | 320, 0, &mut t);
        g.gp1(0x0800_0011, 0, &mut t); // 320 wide, 24-bit
        g.gp1(0x0300_0000, 0, &mut t);
        let d = g.display();
        assert_eq!((d.start, d.width, d.height, d.depth24, d.on), ((320, 240), 320, 240, true, true));
    }

    #[test]
    fn the_state_groups_the_fifo_by_command() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        for w in [0xE100_0000, 0x2800_00FF, 0x0000_0000, 0x0000_0010] {
            g.gp0(w, 0, &mut t);
        }
        let s = g.state_json();
        assert!(s.contains("\"depth\":4"), "{s}");
        assert!(s.contains("{\"name\":\"Draw mode\",\"missing\":0"), "{s}");
        assert!(s.contains("{\"name\":\"Flat quad\",\"missing\":2"), "{s}");
        assert!(s.contains("\"role\":\"vertex 1 (16,0)\""), "{s}");
        assert!(s.contains("\"drawing\":null"), "{s}");
    }

    #[test]
    fn the_state_shows_the_command_being_drawn() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        for w in [0x0200_0000, 0, 0x0010_0010] {
            g.gp0(w, 0, &mut t);
        }
        g.tick(0, &mut t);
        let s = g.state_json();
        assert!(s.contains("\"drawing\":{\"text\":\"Fill (0,0) 16x16 with colour 000000\""), "{s}");
        assert!(s.contains("\"outline\":[[0,0],[16,0],[16,16],[0,16]]"), "{s}");
    }

    #[test]
    fn the_state_names_upload_pixels_and_polyline_points() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        for w in [0xA000_0000, 0, 0x0002_0004, 0x2222_1111] {
            g.gp0(w, 0, &mut t);
        }
        let s = g.state_json();
        assert!(s.contains("{\"name\":\"CPU to VRAM data\",\"missing\":3"), "{s}");
        assert!(s.contains("\"role\":\"pixels 1111 2222\""), "{s}");
        g.tick(0, &mut t);
        let s = g.state_json();
        assert!(s.contains("\"upload\":{\"text\":\"CPU to VRAM (0,0) 4x2\",\"done\":0,\"total\":8}"), "{s}");
        let mut g = Gpu::new();
        for w in [0x4800_FFFF, 0, 0x0010_0010, 0x0020_0000, 0x5555_5555] {
            g.gp0(w, 0, &mut t);
        }
        let s = g.state_json();
        assert!(s.contains("\"name\":\"Flat polyline\",\"missing\":0"), "{s}");
        assert!(s.contains("\"role\":\"next point\""), "{s}");
        assert!(s.contains("\"role\":\"terminator\""), "{s}");
    }

    /// The GPU as a timeline snapshot holds it: its own state through save and restore, and a copy
    /// of VRAM, which the machine saves apart from the GPU.
    fn restored(g: &Gpu) -> Gpu {
        let mut w = Writer::new();
        g.save(&mut w);
        let mut r = Gpu::new();
        r.vram.write_slice(0, g.vram.bytes());
        r.restore(&mut Reader::new(&w.buf));
        r
    }

    /// Sends the same words to both, runs them to idle, then compares VRAM, the state, GPUSTAT and
    /// what the CPU reads back.
    fn same_after(mut a: Gpu, mut b: Gpu, words: &[u32]) {
        let mut t = Trace::default();
        assert_eq!(a.state_json(), b.state_json(), "the state at the snapshot");
        // in step for a while, so the timing matches as well as the end state
        for c in 0..300 {
            a.tick(c, &mut t);
            b.tick(c, &mut t);
            assert_eq!(a.state_json(), b.state_json(), "cycle {c} after the snapshot");
        }
        feed(&mut a, words);
        feed(&mut b, words);
        assert!(a.vram.bytes() == b.vram.bytes(), "VRAM differs");
        assert_eq!(a.state_json(), b.state_json());
        let v = Video::default();
        assert_eq!(a.stat(&v), b.stat(&v));
        let (ra, rb): (Vec<u32>, Vec<u32>) = ((0..64).map(|_| a.gpuread()).collect(), (0..64).map(|_| b.gpuread()).collect());
        assert_eq!(ra, rb, "GPUREAD");
    }

    #[test]
    fn a_snapshot_mid_polyline_draws_the_same() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        // a Gouraud polyline: its command and first two points, then two more points queued behind
        for w in [0x5800_0000, 0x0000_0000, 0x0000_FF00, 0x0010_0000, 0x00FF_0000, 0x0010_0010, 0x0000_00FF, 0x0020_0020] {
            g.gp0(w, 0, &mut t);
        }
        g.tick(0, &mut t);
        assert!(g.polyline.is_some(), "the polyline is open");
        assert!(g.busy > 0, "mid-segment");
        assert_eq!(g.fifo.len(), 4);
        let r = restored(&g);
        same_after(g, r, &[0x5555_5555]);
    }

    #[test]
    fn a_snapshot_mid_download_reads_the_same() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        let pixels: Vec<u32> = (0..128u32).map(|i| i.wrapping_mul(0x9E37_79B9) ^ 0x1234_5678).collect();
        feed(&mut g, &[&[0xA000_0000, 0, 0x0010_0010][..], &pixels[..]].concat());
        // a download, with a command queued behind it that waits while the setup runs
        for w in [0xC000_0000, 0, 0x0010_0010, 0xE100_0000] {
            g.gp0(w, 0, &mut t);
        }
        g.tick(0, &mut t);
        assert!(g.download.is_some(), "the download is set up");
        assert!(g.busy > 0, "still in its setup");
        assert_eq!(g.fifo.len(), 1);
        for _ in 0..10 {
            g.gpuread();
        }
        assert!(g.download.is_some(), "mid-download");
        let r = restored(&g);
        same_after(g, r, &[]);
    }

    #[test]
    fn a_snapshot_mid_upload_takes_the_same_words() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        let pixels: Vec<u32> = (0..128u32).map(|i| i.wrapping_mul(0x9E37_79B9) ^ 0x1234_5678).collect();
        for w in [0xA000_0000, 0, 0x0010_0010] {
            g.gp0(w, 0, &mut t);
        }
        for &w in &pixels[..3] {
            g.gp0(w, 0, &mut t);
        }
        g.tick(0, &mut t); // the upload starts
        let mut c = 1;
        while g.fifo.len() == 3 {
            g.tick(c, &mut t); // until its first word is written
            c += 1;
        }
        assert!(g.upload.is_some(), "mid-upload");
        assert!(g.busy > 0, "mid-word");
        assert_eq!(g.fifo.len(), 2, "words still in the FIFO");
        let r = restored(&g);
        same_after(g, r, &pixels[3..]);
    }

    #[test]
    fn an_upload_sets_the_mask_bit_when_asked() {
        let mut g = Gpu::new();
        feed(&mut g, &[0xE600_0001, 0xA000_0000, 0, 0x0001_0002, 0x0002_0001]);
        assert_eq!([0, 1].map(|x| g.vram.read16(x * 2)), [0x8001, 0x8002]);
    }

    #[test]
    fn an_upload_keeps_marked_pixels_when_checking() {
        let mut g = Gpu::new();
        g.vram.write16(2, 0x8123);
        feed(&mut g, &[0xE600_0002, 0xA000_0000, 0, 0x0001_0002, 0x0002_0001]);
        assert_eq!([0, 1].map(|x| g.vram.read16(x * 2)), [0x0001, 0x8123], "the marked pixel is kept");
    }

    #[test]
    fn an_upload_can_check_and_set_together() {
        let mut g = Gpu::new();
        g.vram.write16(0, 0x8123);
        feed(&mut g, &[0xE600_0003, 0xA000_0000, 0, 0x0001_0002, 0x0002_0001]);
        assert_eq!([0, 1].map(|x| g.vram.read16(x * 2)), [0x8123, 0x8002]);
    }

    #[test]
    fn an_upload_ignores_the_mask_settings_by_default_and_a_fill_always_does() {
        let mut g = Gpu::new();
        g.vram.write16(0, 0x8123);
        feed(&mut g, &[0xA000_0000, 0, 0x0001_0002, 0x0002_0001]);
        assert_eq!([0, 1].map(|x| g.vram.read16(x * 2)), [0x0001, 0x0002]);
        feed(&mut g, &[0xE600_0002, 0x0200_00FF, 0x0000_0000, 0x0001_0010]);
        assert_eq!(g.vram.read16(0), 0x001F, "a fill overwrites marked pixels");
    }

    #[test]
    fn gp1_10h_index_2_is_masked_like_the_others() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        feed(&mut g, &[0xE2FF_FFFF]); // the word holds 24 bits, the setting 20
        g.gp1(0x1000_0002, 0, &mut t);
        assert_eq!(g.gpuread(), 0xF_FFFF);
    }

    #[test]
    fn gp1_01h_ends_a_download() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        g.vram.write16(0, 0x1234);
        feed(&mut g, &[0xC000_0000, 0, 0x0001_0002]);
        assert!(g.download.is_some());
        g.gp1(0x0100_0000, 0, &mut t);
        assert!(g.download.is_none());
        assert_eq!(g.gpuread(), g.read_latch, "nothing left to read");
    }

    #[test]
    fn a_lone_gouraud_polyline_colour_is_named_as_a_colour() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        for w in [0x5800_FFFF, 0, 0x0000_FF00, 0x0010_0010, 0x00FF_0000] {
            g.gp0(w, 0, &mut t);
        }
        g.tick(0, &mut t);
        let s = g.state_json();
        assert!(s.contains("{\"name\":\"Polyline point\",\"missing\":1,\"words\":[{\"hex\":\"00FF0000\",\"role\":\"colour\"}"), "{s}");
    }
}
