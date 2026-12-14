//! The 6581 SID, for now its registers only (Task 23 replaces this with the voices, envelopes and
//! filter). It decodes 5 address lines: $D400-$D41F, mirrored every 32 bytes up to $D7FF.
//!
//! Writes are kept ($D400-$D418). Reads: POTX and POTY ($D419/$D41A) give $FF (no paddles);
//! OSC3 and ENV3 ($D41B/$D41C) give 0 (no oscillator yet); the write-only registers give 0 (on the
//! chip, the last byte written, fading).

use crate::{Component, Reader, Writer};

/// The SID's registers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sid {
    /// $D400-$D418 as written.
    pub regs: [u8; 0x20],
}

impl Sid {
    /// Register `reg` (mirrored every 32) without side effects.
    pub fn peek(&self, reg: u8) -> u8 {
        match reg & 0x1F {
            0x19 | 0x1A => 0xFF,
            _ => 0,
        }
    }

    /// A read of register `reg`.
    pub fn read(&mut self, reg: u8) -> u8 {
        self.peek(reg)
    }

    /// A write of register `reg`: the write-only ones keep it.
    pub fn write(&mut self, reg: u8, v: u8) {
        let r = (reg & 0x1F) as usize;
        if r <= 0x18 {
            self.regs[r] = v;
        }
    }
}

impl Component for Sid {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
    }
}
