//! MDEC stub: commands written to 1F801820h (or by DMA 0) are reported, and their data words
//! skipped: 1 decode macroblocks (bits 0-15: data words; 27-28: 4, 8, 24 or 15-bit output),
//! 2 set quant tables (bit 0: luma and chroma), 3 set the scale table (32 words). Nothing is
//! decoded: reads (1F801820h, DMA 1) give zeros, as many as asked. Status (1F801824h): data-out
//! FIFO empty, busy while data is owed, DMA requests as enabled by control bits 30 and 29.

use crate::{Component, Lane, Reader, Trace, Writer};

#[derive(Default, Clone)]
pub struct Mdec {
    remaining: u32,
    control: u32,
}

impl Mdec {
    pub fn read(&self, off: u32) -> u32 {
        if off < 4 {
            return 0;
        }
        let mut s = 1 << 31;
        if self.remaining > 0 {
            s |= 1 << 29;
        }
        if self.control & (1 << 30) != 0 {
            s |= 1 << 28;
        }
        if self.control & (1 << 29) != 0 {
            s |= 1 << 27;
        }
        s | (self.remaining.wrapping_sub(1) & 0xFFFF)
    }

    pub fn write(&mut self, off: u32, v: u32, c: u64, trace: &mut Trace) {
        if off < 4 {
            return self.dma_write(v, c, trace);
        }
        if v & (1 << 31) != 0 {
            self.remaining = 0;
            trace.point(Lane::Mdec, c, "reset", || "MDEC reset".into());
        }
        self.control = v;
    }

    pub fn dma_write(&mut self, w: u32, c: u64, trace: &mut Trace) {
        if self.remaining > 0 {
            self.remaining -= 1;
            return;
        }
        let (text, n) = match w >> 29 {
            1 => {
                let depth = ["4-bit", "8-bit", "24-bit", "15-bit"][((w >> 27) & 3) as usize];
                (format!("MDEC decode macroblocks: {} words of data, {depth} output", w & 0xFFFF), w & 0xFFFF)
            }
            2 => {
                let both = w & 1 != 0;
                let which = if both { "luma and chroma" } else { "luma" };
                (format!("MDEC set quant tables ({which})"), if both { 32 } else { 16 })
            }
            3 => ("MDEC set scale table".to_string(), 32),
            n => (format!("MDEC command {n}: nothing"), 0),
        };
        self.remaining = n;
        trace.point(Lane::Mdec, c, "command", || text);
    }

    pub fn dma_read(&mut self) -> u32 {
        0
    }
}

impl Component for Mdec {
    fn save(&self, w: &mut Writer) {
        w.u32(self.remaining);
        w.u32(self.control);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.remaining = r.u32();
        self.control = r.u32();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn records_commands_and_skips_their_data() {
        let mut m = Mdec::default();
        let mut t = Trace::on();
        m.write(0, 0x3800_0004, 0, &mut t); // decode, 15-bit, 4 words
        assert_eq!(t.points[0].text, "MDEC decode macroblocks: 4 words of data, 15-bit output");
        assert_ne!(m.read(4) & (1 << 29), 0, "busy");
        for _ in 0..4 {
            m.dma_write(0x1234, 1, &mut t);
        }
        assert_eq!(t.points.len(), 1, "data words are not commands");
        assert_eq!(m.read(4) & (1 << 29), 0);
        m.write(0, 0x4000_0001, 2, &mut t);
        assert_eq!(t.points[1].text, "MDEC set quant tables (luma and chroma)");
    }
}
