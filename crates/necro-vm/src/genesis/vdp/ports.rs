//! The VDP's ports, as the 68000 sees them at $C00000-$C0000F.
//!
//! - **Control** ($C00004): a word `10rrrrr vvvvvvvv` while no command is pending writes register
//!   `r`. Anything else is a command's first word, `CD1 CD0 A13-A0`, and sets the pending flag; the
//!   next control word is its second, `0000 0000 CD5-CD2 00 A15 A14`. The access code says what the
//!   data port reaches: 1 VRAM write, 3 CRAM write, 5 VSRAM write, 0 VRAM read, 8 CRAM read, 4
//!   VSRAM read, C an 8-bit VRAM read (undocumented); CD5 starts a DMA. Reading the status or using
//!   the data port clears the pending flag.
//! - **Data** ($C00000): a word read or written at the address, which then moves on by the
//!   auto-increment (register 15). A write goes into the FIFO (`fifo.rs`), which writes VRAM a
//!   byte at a time: a word at an odd address lands on its even word, bytes swapped (genvdp). A
//!   read takes the word the read-ahead read (`Vdp::read_buf`), which ignores A0 in VRAM.
//! - **Status** ($C00004, read): bit 9 FIFO empty, 8 FIFO full, 7 VINT pending, 6 sprite overflow,
//!   5 sprite collision, 4 odd frame (interlace), 3 vblank, 2 hblank, 1 DMA busy, 0 PAL. The 68000
//!   reads the open bus in bits 15-10 (the bus adds them).
//! - **HV counter** ($C00008): the V counter in the high byte, the H counter (pixel pairs) in the
//!   low byte, each with its jump; frozen while register 0 bit 1 is set (no light gun pulls HL,
//!   so nothing else latches it).

use super::{Vdp, CRAM_SIZE, VSRAM_SIZE};
use crate::genesis::be16;
use crate::genesis::timing::{H_JUMP, LINES};
use crate::{Lane, Trace};

/// A code the data port reads with: VRAM, VSRAM, CRAM or the 8-bit VRAM read.
pub(super) fn is_read_code(code: u8) -> bool {
    matches!(code & 0xF, 0 | 4 | 8 | 0xC)
}

/// The name of an access code (CD3-CD0).
pub(super) fn code_name(code: u8) -> &'static str {
    match code & 0xF {
        0 => "VRAM read",
        1 => "VRAM write",
        3 => "CRAM write",
        4 => "VSRAM read",
        5 => "VSRAM write",
        8 => "CRAM read",
        0xC => "VRAM 8-bit read",
        _ => "invalid access",
    }
}

fn on(v: u8, bit: u8) -> &'static str {
    if v & bit != 0 {
        "on"
    } else {
        "off"
    }
}

impl Vdp {
    /// The 24 registers in words, for the panels: `reg 1 = 74h: display on, ...`.
    pub fn decoded(&self) -> Vec<String> {
        (0..24).map(|n| self.reg_text(n, self.regs[n])).collect()
    }

    /// Register `n` just written, in words.
    fn reg_text(&self, n: usize, v: u8) -> String {
        let r = &self.regs;
        let meaning = match n {
            0 => format!(
                "HINT {}, HV counter {}{}",
                on(v, 0x10),
                if v & 0x02 != 0 { "latched" } else { "running" },
                if v & 0x20 != 0 { ", left 8 pixels blanked" } else { "" }
            ),
            1 => format!(
                "display {}, VINT {}, DMA {}, {}{}",
                on(v, 0x40),
                on(v, 0x20),
                on(v, 0x10),
                if v & 0x08 != 0 { "V30" } else { "V28" },
                if v & 0x04 == 0 { ", mode 4" } else { "" }
            ),
            2 => format!("plane A at {:04X}h", (v as u32 & 0x38) << 10),
            3 => format!("window at {:04X}h", (v as u32 & 0x3E) << 10),
            4 => format!("plane B at {:04X}h", (v as u32 & 0x07) << 13),
            5 => format!("sprites at {:04X}h", (v as u32 & 0x7F) << 9),
            6 | 14 => "pattern bank for 128 KB of VRAM (ignored)".to_string(),
            7 => format!("background colour: palette {}, colour {}", v >> 4 & 3, v & 0xF),
            8 | 9 => "mode 4 scroll (ignored)".to_string(),
            10 => format!("HINT counter {v}: every {} lines", v as u32 + 1),
            11 => format!(
                "external interrupt {}, V-scroll {}, H-scroll {}",
                on(v, 0x08),
                if v & 0x04 != 0 { "per 2 cells" } else { "full" },
                ["full", "invalid", "per cell", "per line"][(v & 3) as usize]
            ),
            12 => format!(
                "{}, shadow/highlight {}, {}",
                if v & 0x01 != 0 { "H40" } else { "H32" },
                on(v, 0x08),
                ["no interlace", "interlace", "no interlace (invalid)", "double interlace"][(v >> 1 & 3) as usize]
            ),
            13 => format!("H-scroll table at {:04X}h", (v as u32 & 0x3F) << 10),
            15 => format!("auto-increment {v}"),
            16 => {
                let size = |s: u8| ["32", "64", "invalid", "128"][(s & 3) as usize];
                format!("planes {} x {} cells", size(v), size(v >> 4))
            }
            17 => {
                let x = (v & 0x1F) as u32 * 16;
                if v & 0x80 != 0 {
                    format!("window from x={x} to the right edge")
                } else {
                    format!("window from the left edge to x={x}")
                }
            }
            18 => {
                let y = (v & 0x1F) as u32 * 8;
                if v & 0x80 != 0 {
                    format!("window from y={y} to the bottom")
                } else {
                    format!("window from the top to y={y}")
                }
            }
            19 | 20 => format!("DMA length {:04X}h", (r[20] as u32) << 8 | r[19] as u32),
            21..=23 => match r[23] >> 6 {
                2 => "DMA: VRAM fill".to_string(),
                3 => format!("DMA: VRAM copy from {:04X}h", (r[22] as u32) << 8 | r[21] as u32),
                _ => format!(
                    "DMA: 68000 transfer from {:06X}h",
                    (r[23] as u32 & 0x7F) << 17 | (r[22] as u32) << 9 | (r[21] as u32) << 1
                ),
            },
            _ => unreachable!("registers 0-23"),
        };
        format!("reg {n} = {v:02X}h: {meaning}")
    }

    /// A word written to the control port.
    pub fn write_control(&mut self, v: u16, trace: &mut Trace, cycle: u64) {
        if !self.pending && v & 0xC000 == 0x8000 {
            let n = (v >> 8 & 0x1F) as usize;
            // as on the hardware, a register write clears the access code
            self.code = 0;
            self.read_buf = None;
            if n >= self.regs.len() {
                trace.point(Lane::Vdp, cycle, "reg", || format!("reg {n}: no such register (ignored)"));
                return;
            }
            let was = self.regs[n];
            self.regs[n] = v as u8;
            if n == 0 {
                match (was & 0x02 != 0, v & 0x02 != 0) {
                    (false, true) => self.hv_latched = Some(self.hv_live()),
                    (true, false) => self.hv_latched = None,
                    _ => {}
                }
            }
            self.last_reg = Some(n as u8);
            trace.point(Lane::Vdp, cycle, "reg", || self.reg_text(n, v as u8));
            return;
        }
        if !self.pending {
            self.code = self.code & 0x3C | (v >> 14) as u8;
            self.addr = self.addr & 0xC000 | v & 0x3FFF;
            self.pending = true;
            self.read_buf = None;
            return;
        }
        // the second word: CD5-CD2 in bits 7-4, A15-A14 in bits 1-0
        self.addr = self.addr & 0x3FFF | (v & 3) << 14;
        self.code = self.code & 3 | (v >> 2 & 0x3C) as u8;
        self.pending = false;
        // the read-ahead reads at the new address in the next external slot
        self.read_buf = None;
        let (code, addr) = (self.code, self.addr);
        trace.point(Lane::Vdp, cycle, "command", || format!("{} at {addr:04X}h", code_name(code)));
        if code & 0x20 != 0 && self.regs[1] & 0x10 != 0 {
            self.start_dma(trace, cycle);
        }
    }

    /// The status bits 9-0, without reading them (nothing is cleared).
    pub fn status_bits(&self) -> u16 {
        let mut s = self.status & 0x0060;
        if self.fifo.is_empty() {
            s |= 0x0200;
        }
        if self.fifo.is_full() {
            s |= 0x0100;
        }
        if self.vint_pending {
            s |= 0x0080;
        }
        if self.regs[12] & 0x02 != 0 && self.frame & 1 != 0 {
            s |= 0x0010;
        }
        if self.in_vblank_lines() || self.regs[1] & 0x40 == 0 {
            s |= 0x0008;
        }
        if self.in_hblank() {
            s |= 0x0004;
        }
        if self.dma.is_some() {
            s |= 0x0002;
        }
        s
    }

    /// The status register read: clears the pending command and the sprite flags.
    pub fn read_status(&mut self) -> u16 {
        let s = self.status_bits();
        self.status &= !0x0060;
        self.pending = false;
        s
    }

    /// A word written to the data port: into the FIFO, with the code and address it was written
    /// at. The bus calls it only while `data_port_ready()`; a write into a full FIFO is lost.
    pub fn write_data(&mut self, v: u16, trace: &mut Trace, cycle: u64) {
        self.pending = false;
        let (code, addr) = (self.code, self.addr);
        if !matches!(code & 0xF, 1 | 3 | 5) {
            let what = code_name(code);
            trace.point(Lane::Vdp, cycle, "data", || format!("data write with a {what} command (ignored)"));
        }
        if self.fifo.push(code, addr, v) {
            trace.point(Lane::Fifo, cycle, "push", || format!("{} {addr:04X}h <- {v:04X}h", code_name(code)));
            // a fill waiting for its data starts with this word; a word lost to a full FIFO
            // starts nothing
            self.dma_data_written(v);
        } else {
            trace.point(Lane::Fifo, cycle, "push", || format!("{v:04X}h written into a full FIFO (lost)"));
        }
        self.addr = self.addr.wrapping_add(self.regs[15] as u16);
        // UNVERIFIED: a write invalidates the read-ahead, so a later read doesn't return a word
        // read at the address before it
        self.read_buf = None;
    }

    /// The word at the address, as the read-ahead reads it for the access code.
    pub(super) fn read_memory(&self) -> u16 {
        let a = self.addr as usize;
        match self.code & 0xF {
            0 => be16(&self.vram, a & !1),
            // the unused bits come from the FIFO's next entry: 0 here (UNVERIFIED)
            8 => be16(&self.cram, a & (CRAM_SIZE - 2)) & 0x0EEE,
            // UNVERIFIED: past VSRAM's 40 words reads 0
            4 if a & 0x7E < VSRAM_SIZE => be16(&self.vsram, a & 0x7E) & 0x03FF,
            4 => 0,
            // undocumented: the byte at the address in the low half (UNVERIFIED which byte)
            0xC => self.vram.read8(a) as u16,
            // a read with a write command: UNVERIFIED, the hardware hangs or returns garbage
            _ => 0,
        }
    }

    /// A word read from the data port: the read-ahead's word; the address moves on and the next
    /// word is read ahead. The bus calls it only while `data_read_ready()`.
    pub fn read_data(&mut self) -> u16 {
        self.pending = false;
        let v = self.read_buf.take().unwrap_or(0);
        self.addr = self.addr.wrapping_add(self.regs[15] as u16);
        v
    }

    /// The V counter, with the NTSC jump: V28 counts 00-EA then E5-FF, V30 00-FF then 00-05.
    fn v_counter(&self) -> u8 {
        // the V counter steps at `HINT_PIXEL`, ahead of `line` (see timing.rs)
        let m = self.mode();
        let mut line = self.line as u32;
        if self.pixel >= crate::genesis::timing::HINT_PIXEL[m]
            && self.pixel < crate::genesis::timing::LINE_START_PIXEL[m]
        {
            line = (line + 1) % LINES;
        }
        if !self.v30() && line > 0xEA {
            (line - 6) as u8
        } else {
            line as u8
        }
    }

    /// The H counter: bits 8-1 of the 9-bit pixel counter, which jumps partway through the line.
    fn h_counter(&self) -> u8 {
        let (last, to) = H_JUMP[self.mode()];
        let c = if self.pixel <= last { self.pixel } else { self.pixel - last - 1 + to };
        // past the line's end after a switch from H40 to H32, until the next pixel wraps
        (c.min(0x1FF) >> 1) as u8
    }

    fn hv_live(&self) -> u16 {
        (self.v_counter() as u16) << 8 | self.h_counter() as u16
    }

    /// The HV counter: the latched value while register 0 bit 1 is set.
    pub fn hv(&self) -> u16 {
        match self.hv_latched {
            Some(v) if self.regs[0] & 0x02 != 0 => v,
            _ => self.hv_live(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_register_write_and_a_two_word_command() {
        let mut v = Vdp::new();
        let mut t = Trace::on();
        v.write_control(0x8174, &mut t, 0); // reg 1 = 74h
        assert_eq!(v.regs[1], 0x74);
        assert!(t.points.iter().any(|p| p.text.contains("reg 1 = 74h: display on, VINT on, DMA on, V28")));
        v.write_control(0x8F02, &mut t, 0); // auto-increment 2
        v.write_control(0x4000, &mut t, 0); // VRAM write at 0000h, first word
        assert!(v.pending);
        v.write_control(0x0000, &mut t, 0);
        assert!(!v.pending);
        v.put(0x1234, &mut t);
        v.put(0x5678, &mut t);
        v.settle();
        assert_eq!(v.vram.bytes()[0..4], [0x12, 0x34, 0x56, 0x78]);
        v.write_control(0xC000, &mut t, 0); // CRAM write at 0
        v.write_control(0x0000, &mut t, 0);
        v.put(0x0EEE, &mut t);
        v.settle();
        assert_eq!(v.cram.bytes()[0..2], [0x0E, 0xEE]);
        v.write_control(0x0000, &mut t, 0); // VRAM read at 0
        v.write_control(0x0000, &mut t, 0);
        assert_eq!(v.get(), 0x1234);
    }

    #[test]
    fn reading_the_status_clears_a_pending_command() {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.write_control(0x4000, &mut t, 0);
        v.read_status();
        assert!(!v.pending);
    }

    #[test]
    fn a_register_write_while_a_command_is_pending_is_its_second_word() {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x8F04, &mut t, 0);
        assert_eq!(v.regs[15], 0, "not a register write");
        assert!(!v.pending);
        assert_eq!(v.last_reg, None);
        v.write_control(0x8F04, &mut t, 0);
        assert_eq!((v.regs[15], v.code, v.last_reg), (4, 0, Some(15)));
    }

    #[test]
    fn the_second_word_carries_cd5_to_cd2_in_bits_7_to_4() {
        let mut v = Vdp::new();
        let mut t = Trace::on();
        for (first, second, code, addr) in [
            (0x0000u16, 0x0020u16, 8u8, 0x0000u16), // CRAM read
            (0x0000, 0x0010, 4, 0x0000),            // VSRAM read
            (0x4000, 0x0010, 5, 0x0000),            // VSRAM write
            (0xC000, 0x0000, 3, 0x0000),            // CRAM write
            (0x7FFE, 0x0003, 1, 0xFFFE),            // VRAM write at FFFEh
            (0x4000, 0x0080, 0x21, 0x0000),         // VRAM write with DMA
        ] {
            v.write_control(first, &mut t, 0);
            v.write_control(second, &mut t, 0);
            assert_eq!((v.code, v.addr), (code, addr), "{first:04X} {second:04X}");
        }
        assert!(!t.points.iter().any(|p| p.text.contains("DMA requested")), "DMA disabled in reg 1");
        v.write_control(0x8114, &mut t, 0);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        assert!(t.points.iter().any(|p| p.text == "DMA: 68000→VRAM 000000h→0000h, 65536 words"), "length 0: 64K");
    }

    #[test]
    fn vram_cram_and_vsram_through_the_data_port() {
        let mut v = Vdp::new();
        let mut t = Trace::on();
        let command = |v: &mut Vdp, t: &mut Trace, code: u8, addr: u16| {
            v.write_control((code as u16 & 3) << 14 | addr & 0x3FFF, t, 0);
            v.write_control((code as u16 & 0x3C) << 2 | addr >> 14, t, 0);
        };
        v.regs[15] = 1;
        command(&mut v, &mut t, 1, 0x0010);
        v.put(0xAABB, &mut t);
        v.put(0xCCDD, &mut t); // odd address: the word at 10h, bytes swapped
        v.settle();
        assert_eq!(v.vram.bytes()[0x10..0x12], [0xDD, 0xCC]);
        v.regs[15] = 2;
        command(&mut v, &mut t, 0, 0x0011);
        assert_eq!(v.get(), 0xDDCC, "a read ignores A0");
        command(&mut v, &mut t, 0xC, 0x0011);
        assert_eq!(v.get(), 0x00CC, "the 8-bit read");
        command(&mut v, &mut t, 3, 0x0080); // CRAM wraps at 128 bytes
        v.put(0xFFFF, &mut t);
        command(&mut v, &mut t, 8, 0x0000);
        assert_eq!(v.get(), 0x0EEE, "9 bits of colour");
        v.regs[15] = 4;
        command(&mut v, &mut t, 5, 0x004C);
        v.put(0xFFFF, &mut t); // 4Ch: the 39th word
        v.put(0x1234, &mut t); // 50h: past the 40 words
        command(&mut v, &mut t, 4, 0x004C);
        assert_eq!((v.get(), v.get()), (0x03FF, 0), "10 bits; nothing past 40 words");
        assert_eq!(v.addr, 0x54);
        command(&mut v, &mut t, 0, 0);
        v.put(0x5555, &mut t);
        v.settle();
        assert_eq!(v.vram.bytes()[0..2], [0, 0]);
        assert!(t.points.iter().any(|p| p.text == "data write with a VRAM read command (ignored)"));
    }

    #[test]
    fn the_status_register() {
        let mut v = Vdp::new();
        assert_eq!(v.read_status(), 0x0208, "FIFO empty; display off reads as vblank");
        v.regs[1] = 0x44;
        v.status = 0x0060;
        v.vint_pending = true;
        assert_eq!(v.read_status(), 0x02E0);
        assert_eq!(v.read_status(), 0x0280, "reading cleared overflow and collision");
        v.pixel = 300; // H32's right border
        v.line = 230;
        assert_eq!(v.status_bits(), 0x028C, "vblank and hblank");
        v.regs[12] = 0x02;
        v.frame = 1;
        assert_eq!(v.status_bits() & 0x10, 0x10, "odd frame in interlace");
    }

    #[test]
    fn the_hv_counter_latches_while_register_0_bit_1_is_set() {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.regs[12] = 0x81;
        v.tick(800, &mut t, 0);
        let at = v.hv();
        v.write_control(0x8002, &mut t, 0);
        v.tick(800, &mut t, 0);
        assert_eq!(v.hv(), at);
        v.write_control(0x8000, &mut t, 0);
        assert_ne!(v.hv(), at);
        assert_eq!(v.hv_latched, None);
    }

    #[test]
    fn every_register_is_decoded() {
        let mut v = Vdp::new();
        let mut t = Trace::on();
        for n in 0..24u16 {
            v.write_control(0x8000 | n << 8 | 0xFF, &mut t, 0);
        }
        v.write_control(0x9F00, &mut t, 0);
        let texts: Vec<&str> = t.points.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts.len(), 25);
        assert_eq!(texts[2], "reg 2 = FFh: plane A at E000h");
        assert_eq!(texts[12], "reg 12 = FFh: H40, shadow/highlight on, double interlace");
        assert_eq!(texts[23], "reg 23 = FFh: DMA: VRAM copy from FFFFh");
        assert_eq!(texts[24], "reg 31: no such register (ignored)");
    }
}
