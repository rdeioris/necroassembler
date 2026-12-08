//! The interrupt controller: I_STAT (1F801070h) has a bit per source, set when the source
//! fires and cleared by writing 0 to it; I_MASK (1F801074h) selects the ones that reach the
//! CPU, as its hardware interrupt 2 (Cause bit 10).

use crate::{Component, Lane, Reader, Trace, Writer};

pub const VBLANK: usize = 0;
pub const GPU: usize = 1;
pub const CDROM: usize = 2;
pub const DMA: usize = 3;
pub const TIMER0: usize = 4;
pub const PAD: usize = 7;
pub const SPU: usize = 9;
pub const NAMES: [&str; 11] =
    ["vblank", "GPU", "CD-ROM", "DMA", "timer 0", "timer 1", "timer 2", "pad and memory card", "SIO", "SPU", "lightpen"];

#[derive(Default, Clone)]
pub struct Irq {
    pub stat: u32,
    pub mask: u32,
    raised: u32,
}

impl Irq {
    pub fn raise(&mut self, n: usize, c: u64, trace: &mut Trace) {
        if self.stat & (1 << n) == 0 {
            trace.point(Lane::Irq, c, "irq", || format!("IRQ {n} ({}) raised", NAMES[n]));
        }
        self.stat |= 1 << n;
        self.raised |= 1 << n;
    }
    /// The sources raised since the last call (for breakpoints).
    pub fn take_raised(&mut self) -> u16 {
        std::mem::take(&mut self.raised) as u16
    }
    pub fn read(&self, off: u32) -> u32 {
        if off == 0 { self.stat } else { self.mask }
    }
    pub fn write(&mut self, off: u32, v: u32) {
        if off == 0 {
            self.stat &= v;
        } else {
            self.mask = v & 0x7FF;
        }
    }
    /// The line into the CPU.
    pub fn line(&self) -> bool {
        self.stat & self.mask != 0
    }
}

impl Component for Irq {
    fn save(&self, w: &mut Writer) {
        w.u32(self.stat);
        w.u32(self.mask);
        w.u32(self.raised);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.stat = r.u32();
        self.mask = r.u32();
        self.raised = r.u32();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn raise_acknowledge_and_mask() {
        let mut i = Irq::default();
        let mut t = Trace::on();
        i.raise(VBLANK, 5, &mut t);
        i.raise(VBLANK, 6, &mut t); // already set: one event only
        assert_eq!(t.points.len(), 1);
        assert_eq!(t.points[0].text, "IRQ 0 (vblank) raised");
        assert!(!i.line(), "masked");
        i.write(4, 1);
        assert!(i.line());
        i.write(0, !1); // writing 0 to a bit acknowledges it
        assert_eq!(i.read(0), 0);
        assert!(!i.line());
        assert_eq!(i.take_raised(), 1);
        assert_eq!(i.take_raised(), 0);
    }
}
