//! COP0, the system control coprocessor: Status (12: interrupt enable and mode stack in bits
//! 0-5, interrupt mask in 8-15, cache isolation in 16, boot vectors in 22), Cause (13: exception
//! code in 2-6, pending interrupts in 8-15 (bit 10 is the interrupt controller's line), branch
//! delay in 31), EPC (14), BadVaddr (8). An exception pushes the mode stack and jumps to 80000080h
//! (BFC00180h with BEV); RFE pops it.

use crate::{Component, Reader, Writer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exc {
    Int = 0,
    AdEL = 4,
    AdES = 5,
    Ibe = 6,
    Dbe = 7,
    Sys = 8,
    Bp = 9,
    Ri = 10,
    CpU = 11,
    Ov = 12,
}

impl Exc {
    pub fn name(self) -> &'static str {
        match self {
            Exc::Int => "interrupt",
            Exc::AdEL => "address error on load or fetch",
            Exc::AdES => "address error on store",
            Exc::Ibe => "bus error on fetch",
            Exc::Dbe => "bus error on data",
            Exc::Sys => "syscall",
            Exc::Bp => "break",
            Exc::Ri => "reserved instruction",
            Exc::CpU => "coprocessor unusable",
            Exc::Ov => "overflow",
        }
    }
}

#[derive(Clone, Default)]
pub struct Cop0 {
    pub sr: u32,
    pub cause: u32,
    pub epc: u32,
    pub badvaddr: u32,
    other: [u32; 16],
}

impl Cop0 {
    pub fn read(&self, r: usize) -> u32 {
        match r {
            8 => self.badvaddr,
            12 => self.sr,
            13 => self.cause,
            14 => self.epc,
            15 => 2,
            _ => self.other[r & 15],
        }
    }

    pub fn write(&mut self, r: usize, v: u32) {
        match r {
            12 => self.sr = v,
            13 => self.cause = (self.cause & !0x300) | (v & 0x300),
            8 | 14 | 15 => {}
            _ => self.other[r & 15] = v,
        }
    }

    /// Takes an exception at `pc` (in a branch delay slot: EPC is the branch); returns the
    /// vector.
    pub fn enter(&mut self, e: Exc, pc: u32, delay: bool, ce: u32) -> u32 {
        self.cause = (self.cause & !0xB000_007C) | ((e as u32) << 2) | ((ce & 3) << 28) | if delay { 1 << 31 } else { 0 };
        self.epc = if delay { pc.wrapping_sub(4) } else { pc };
        self.sr = (self.sr & !0x3F) | ((self.sr << 2) & 0x3F);
        if self.sr & (1 << 22) != 0 { 0xBFC0_0180 } else { 0x8000_0080 }
    }

    pub fn rfe(&mut self) {
        self.sr = (self.sr & !0x0F) | ((self.sr >> 2) & 0x0F);
    }

    /// Sets Cause bit 10 from the interrupt controller's line; true when an interrupt is taken.
    pub fn irq(&mut self, line: bool) -> bool {
        if line {
            self.cause |= 1 << 10;
        } else {
            self.cause &= !(1 << 10);
        }
        self.sr & 1 != 0 && self.sr & self.cause & 0xFF00 != 0
    }

    /// Status bit 16: stores go to the cache, not memory.
    pub fn isolated(&self) -> bool {
        self.sr & (1 << 16) != 0
    }
}

impl Component for Cop0 {
    fn save(&self, w: &mut Writer) {
        for v in [self.sr, self.cause, self.epc, self.badvaddr] {
            w.u32(v);
        }
        self.other.iter().for_each(|&v| w.u32(v));
    }
    fn restore(&mut self, r: &mut Reader) {
        self.sr = r.u32();
        self.cause = r.u32();
        self.epc = r.u32();
        self.badvaddr = r.u32();
        for v in &mut self.other {
            *v = r.u32();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_an_exception_saves_where_and_why() {
        let mut c = Cop0::default();
        c.sr = 0b0001; // interrupts on, kernel mode
        assert_eq!(c.enter(Exc::Sys, 0x8001_0010, false, 0), 0x8000_0080);
        assert_eq!(c.epc, 0x8001_0010);
        assert_eq!((c.cause >> 2) & 0x1F, 8);
        assert_eq!(c.sr & 0x3F, 0b0100, "the mode stack pushed: interrupts off");
        c.rfe();
        assert_eq!(c.sr & 0x3F, 0b0001);
    }

    #[test]
    fn in_a_delay_slot_epc_is_the_branch() {
        let mut c = Cop0::default();
        c.enter(Exc::Ov, 0x8001_0014, true, 0);
        assert_eq!(c.epc, 0x8001_0010);
        assert_ne!(c.cause & (1 << 31), 0);
        c.sr |= 1 << 22;
        assert_eq!(c.enter(Exc::Bp, 0, false, 0), 0xBFC0_0180, "BEV: the ROM vector");
    }

    #[test]
    fn interrupts_need_enable_mask_and_line() {
        let mut c = Cop0::default();
        assert!(!c.irq(true));
        c.sr = 1 | (1 << 10);
        assert!(c.irq(true));
        assert!(!c.irq(false));
        c.write(13, 1 << 8); // software interrupt 0, not enabled
        assert!(!c.irq(false));
        c.sr |= 1 << 8;
        assert!(c.irq(false));
        assert_eq!(c.read(15), 2, "PRId");
    }
}
