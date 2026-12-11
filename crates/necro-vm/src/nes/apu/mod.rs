//! The 2A03's APU, $4000-$4013, $4015 and $4017 (writes). For now a register file that only stores
//! what is written: the channels, the frame counter, its IRQ and DMC DMA come later.

use crate::{Component, Reader, Writer};

/// The APU's registers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Apu {
    /// $4000-$4017 as last written ($4014 and $4016 are not the APU's and stay 0).
    pub regs: [u8; 0x18],
}

impl Apu {
    pub fn new() -> Apu {
        Apu::default()
    }

    /// A write to $4000-$4013, $4015 or $4017.
    pub fn write(&mut self, addr: u16, v: u8) {
        self.regs[(addr & 0x1F) as usize] = v;
    }

    /// A read of $4015: the channels' status in bits 0-4 and 6-7 (nothing plays yet); bit 5 is
    /// not driven, so it is `open`'s.
    pub fn read_status(&mut self, open: u8) -> u8 {
        open & 0x20
    }

    /// The APU's IRQ line (the frame counter's and the DMC's).
    pub fn irq(&self) -> bool {
        false
    }

    /// One CPU cycle.
    pub fn tick(&mut self) {}
}

impl Component for Apu {
    fn save(&self, w: &mut Writer) {
        for &r in &self.regs {
            w.u8(r);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u8();
        }
    }
}
