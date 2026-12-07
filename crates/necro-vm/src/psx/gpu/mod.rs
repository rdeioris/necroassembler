//! GPU stub: it doesn't draw, but takes every GP0 and GP1 command, counts its parameters and
//! reports it as readable text ("Gouraud triangle (10,20) (300,40) (160,220)"). VRAM (1024x512
//! 16-bit pixels) holds what is uploaded (GP0(A0h)), filled (02h) or copied (80h), and can be read
//! back (C0h, then GPUREAD). GPUSTAT always says ready for commands and DMA.

use super::video::Video;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub mod command;
pub mod vram;

use command::{describe, params, rgb15, Xfer};

pub struct Gpu {
    pub vram: PagedMem,
    fifo: Vec<u32>,
    need: usize,
    polyline: bool,
    upload: Option<Xfer>,
    download: Option<Xfer>,
    /// E1h..E6h as last written.
    e: [u32; 6],
    display_on: bool,
    dma_dir: u32,
    display_mode: u32,
    vrange_reg: u32,
    read_latch: u32,
    irq: bool,
    irq_raised: bool,
    pub started0: Option<u8>,
    pub started1: Option<u8>,
}

impl Gpu {
    pub fn new() -> Gpu {
        let mut g = Gpu {
            vram: PagedMem::new(1024 * 512 * 2),
            fifo: vec![],
            need: 0,
            polyline: false,
            upload: None,
            download: None,
            e: [0; 6],
            display_on: false,
            dma_dir: 0,
            display_mode: 0,
            vrange_reg: 0,
            read_latch: 0,
            irq: false,
            irq_raised: false,
            started0: None,
            started1: None,
        };
        g.reset();
        g
    }

    fn reset(&mut self) {
        self.fifo.clear();
        self.polyline = false;
        self.upload = None;
        self.download = None;
        self.e = [0; 6];
        self.display_on = false;
        self.dma_dir = 0;
        self.display_mode = 0;
        self.vrange_reg = 0x10 | (0x100 << 10);
        self.irq = false;
        self.irq_raised = false;
    }

    pub fn gp0(&mut self, w: u32, c: u64, trace: &mut Trace) {
        if let Some(mut x) = self.upload {
            for half in [w & 0xFFFF, w >> 16] {
                let (a, done) = x.next();
                self.vram.write16(a, half as u16);
                if done {
                    self.upload = None;
                    return;
                }
            }
            self.upload = Some(x);
            return;
        }
        if self.polyline {
            if w & 0xF000_F000 == 0x5000_5000 && self.fifo.len() >= 3 {
                let words = std::mem::take(&mut self.fifo);
                trace.point(Lane::Gpu, c, "gp0", || describe(&words));
                self.polyline = false;
            } else {
                self.fifo.push(w);
            }
            return;
        }
        if self.fifo.is_empty() {
            let cmd = w >> 24;
            self.need = params(cmd);
            self.started0 = Some(cmd as u8);
            self.polyline = self.need == usize::MAX;
        }
        self.fifo.push(w);
        if self.fifo.len() == self.need {
            let words = std::mem::take(&mut self.fifo);
            trace.point(Lane::Gpu, c, "gp0", || describe(&words));
            self.execute(&words);
        }
    }

    fn execute(&mut self, words: &[u32]) {
        let w0 = words[0];
        match w0 >> 24 {
            0x02 => {
                let (x0, y0) = (words[1] & 0x3F0, (words[1] >> 16) & 0x1FF);
                let (w, h) = (((words[2] & 0x3FF) + 0xF) & !0xF, (words[2] >> 16) & 0x1FF);
                let colour = rgb15(w0);
                for y in 0..h {
                    for x in 0..w {
                        self.vram.write16(vram::at((x0 + x) as i32, (y0 + y) as i32), colour);
                    }
                }
            }
            0x1F => self.irq = true,
            0x80..=0x9F => {
                let (sx, sy) = (words[1] & 0x3FF, (words[1] >> 16) & 0x1FF);
                let (dx, dy) = (words[2] & 0x3FF, (words[2] >> 16) & 0x1FF);
                let w = ((words[3] & 0xFFFF).wrapping_sub(1) & 0x3FF) + 1;
                let h = ((words[3] >> 16).wrapping_sub(1) & 0x1FF) + 1;
                for y in 0..h {
                    for x in 0..w {
                        let v = self.vram.read16(vram::at((sx + x) as i32, (sy + y) as i32));
                        self.vram.write16(vram::at((dx + x) as i32, (dy + y) as i32), v);
                    }
                }
            }
            0xA0..=0xBF => self.upload = Some(Xfer::from(words)),
            0xC0..=0xDF => self.download = Some(Xfer::from(words)),
            c @ 0xE1..=0xE6 => self.e[(c - 0xE1) as usize] = w0 & 0xFF_FFFF,
            _ => {}
        }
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
                self.polyline = false;
                self.upload = None;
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
            0x05 => format!("display start ({},{})", w & 0x3FF, (w >> 10) & 0x1FF),
            0x06 => format!("horizontal display range {}..{}", w & 0xFFF, (w >> 12) & 0xFFF),
            0x07 => {
                self.vrange_reg = w & 0xF_FFFF;
                format!("vertical display range {}..{}", w & 0x3FF, (w >> 10) & 0x3FF)
            }
            0x08 => {
                self.display_mode = w & 0xFF;
                let width = if w & 0x40 != 0 { 368 } else { [256, 320, 512, 640][(w & 3) as usize] };
                format!("display mode {width}x{}", if w & 4 != 0 { 480 } else { 240 })
            }
            0x10..=0x1F => {
                self.read_latch = match w & 7 {
                    2 => self.e[1],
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
        let request = match self.dma_dir {
            0 => 0,
            3 => self.download.is_some() as u32,
            _ => 1,
        };
        s |= request << 25 | 1 << 26 | (self.download.is_some() as u32) << 27 | 1 << 28;
        s |= self.dma_dir << 29;
        s |= (video.odd as u32) << 31;
        s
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

    /// True once when GP0(1Fh) asks for an interrupt; GPUSTAT bit 24 stays until GP1(02h).
    pub fn take_irq(&mut self) -> bool {
        let new = self.irq && !self.irq_raised;
        self.irq_raised = self.irq;
        new
    }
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

impl Component for Gpu {
    fn save(&self, w: &mut Writer) {
        w.u32(self.fifo.len() as u32);
        self.fifo.iter().for_each(|&v| w.u32(v));
        w.u64(self.need as u64);
        w.bool(self.polyline);
        put_xfer(w, &self.upload);
        put_xfer(w, &self.download);
        self.e.iter().for_each(|&v| w.u32(v));
        w.bool(self.display_on);
        for v in [self.dma_dir, self.display_mode, self.vrange_reg, self.read_latch] {
            w.u32(v);
        }
        w.bool(self.irq);
        w.bool(self.irq_raised);
    }
    fn restore(&mut self, r: &mut Reader) {
        let n = r.u32();
        self.fifo = (0..n).map(|_| r.u32()).collect();
        self.need = r.u64() as usize;
        self.polyline = r.bool();
        self.upload = get_xfer(r);
        self.download = get_xfer(r);
        for v in &mut self.e {
            *v = r.u32();
        }
        self.display_on = r.bool();
        self.dma_dir = r.u32();
        self.display_mode = r.u32();
        self.vrange_reg = r.u32();
        self.read_latch = r.u32();
        self.irq = r.bool();
        self.irq_raised = r.bool();
        self.started0 = None;
        self.started1 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::video::Video;
    use crate::Trace;

    #[test]
    fn counts_parameters_and_reports_each_command() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for w in [0x2800_00FF, 0, 0x0000_0010, 0x0010_0000, 0x0010_0010] {
            g.gp0(w, 7, &mut t);
        }
        assert_eq!(t.points.len(), 1);
        assert_eq!(t.points[0].text, "Flat quad (0,0) (16,0) (0,16) (16,16)");
        assert_eq!(g.started0, Some(0x28));
    }

    #[test]
    fn uploads_and_downloads_vram() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        for w in [0xA000_0000, 0x0002_0004, 0x0002_0002, 0x2222_1111, 0x4444_3333] {
            g.gp0(w, 0, &mut t);
        }
        assert_eq!(g.vram.read16((2 * 1024 + 4) * 2), 0x1111);
        assert_eq!(g.vram.read16((3 * 1024 + 5) * 2), 0x4444);
        for w in [0xC000_0000, 0x0002_0004, 0x0002_0002] {
            g.gp0(w, 0, &mut t);
        }
        assert_ne!(g.stat(&Video::default()) & (1 << 27), 0, "ready to send VRAM");
        assert_eq!(g.gpuread(), 0x2222_1111);
        assert_eq!(g.gpuread(), 0x4444_3333);
        assert_eq!(g.stat(&Video::default()) & (1 << 27), 0);
    }

    #[test]
    fn polylines_end_at_the_terminator() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for w in [0x4800_FFFF, 0, 0x0010_0010, 0x0020_0000, 0x5555_5555, 0x0200_0000, 0, 0x0001_0001] {
            g.gp0(w, 0, &mut t);
        }
        assert_eq!(t.points[0].text, "Flat polyline, 3 points");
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
        g.gp0(0x1F00_0000, 0, &mut t);
        assert!(g.take_irq());
        assert!(!g.take_irq(), "raised once");
        assert_ne!(g.stat(&v) & (1 << 24), 0, "the flag stays");
        g.gp1(0x0200_0000, 0, &mut t);
        assert_eq!(g.stat(&v) & (1 << 24), 0);
    }
}
