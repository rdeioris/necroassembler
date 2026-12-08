//! The Amiga 500 (OCS, PAL, 512 KB of chip RAM) around the 68000 the Mega Drive uses. One
//! timeline cycle is one 68000 clock: a quarter of the 28.375 MHz master clock, half a colour
//! clock. At power-on the overlay maps the ROM at $000000, so the 68000's reset reads its stack
//! and its PC from the ROM; the ROM then clears CIA-A's OVL bit and chip RAM appears there.
//! There is no Kickstart: tests boot the project's stand-in ROM (`tests/emulator/support/amiga_boot.s`).

pub mod breakpoint;
pub mod bus;
pub mod cia;
pub mod hunks;
pub mod custom;
pub mod timing;

pub use self::breakpoint::Breakpoint;
pub use self::bus::{Happened, System};

use crate::genesis::m68k::M68k;
use crate::{Component, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// The big-endian word at `a` (even): the 68000's view of memory.
pub fn be16(m: &PagedMem, a: usize) -> u16 {
    (m.read8(a) as u16) << 8 | m.read8(a + 1) as u16
}

/// Writes a big-endian word at `a` (even), the high byte first.
pub fn set_be16(m: &mut PagedMem, a: usize, v: u16) {
    m.write8(a, (v >> 8) as u8);
    m.write8(a + 1, v as u8);
}

pub struct Amiga {
    pub cpu: M68k,
    pub sys: System,
    /// Settings, not machine state: neither saved nor restored.
    pub breakpoints: Vec<Breakpoint>,
    cycle: u64,
    stop: Option<Stop>,
    /// An instruction's program was running at the end of the last tick (to see one start).
    was_instr: bool,
}

impl Amiga {
    /// A machine with `rom` (256 or 512 KB) at $F80000, powered on: overlay on, 68000 in reset.
    pub fn new(rom: &[u8]) -> Result<Amiga, String> {
        if rom.len() != 256 * 1024 && rom.len() != 512 * 1024 {
            return Err(format!("the ROM is {} bytes: it must be 256 or 512 KB", rom.len()));
        }
        let mut cpu = M68k::new();
        cpu.reset();
        Ok(Amiga { cpu, sys: System::new(rom), breakpoints: vec![], cycle: 0, stop: None, was_instr: false })
    }

    /// An instruction's program started on this tick: one is running now and, on the last tick,
    /// none was, or one retired (a program that ends starts the next one on the same tick).
    fn instr_started(&mut self) -> bool {
        let running = self.cpu.opcode().is_some();
        let started = running && (!self.was_instr || self.cpu.retired.is_some());
        self.was_instr = running;
        started
    }

    fn check_breakpoints(&mut self) {
        let started = self.instr_started();
        if let Some(why) = self.breakpoints.iter().find_map(|b| b.hit(self, started)) {
            self.stop = Some(Stop::Breakpoint(why));
        }
    }
}

impl Machine for Amiga {
    fn cycle(&self) -> u64 {
        self.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.cpu.halted.is_some() {
            return;
        }
        let c = self.cycle;
        self.sys.cycle = c;
        self.sys.happened = Happened::default();
        // Agnus, Denise, Paula, the CIAs: grows task by task
        self.sys.chipset(trace);
        self.cpu.tick(&mut self.sys, trace, c);
        self.check_breakpoints();
        self.cycle += 1;
    }

    fn retired(&self) -> Option<u32> {
        self.cpu.retired
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn halted(&self) -> Option<String> {
        self.cpu.halted.clone()
    }

    fn save(&self, w: &mut Writer) {
        w.u64(self.cycle);
        self.cpu.save(w);
        self.sys.save(w);
        w.bool(self.was_instr);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cycle = r.u64();
        self.cpu.restore(r);
        self.sys.restore(r);
        self.was_instr = r.bool();
        self.stop = None;
    }

    /// Chip RAM.
    fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.sys.chip]
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.sys.chip]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Machine, Trace};

    #[test]
    fn the_rom_boots_through_the_overlay() {
        // SSP 80000h, PC FC0010h: moveq #5,d0 ; bra.s *
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        rom[0x10..0x14].copy_from_slice(&[0x70, 0x05, 0x60, 0xFE]);
        let mut m = Amiga::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..200 {
            m.tick(&mut t);
        }
        assert_eq!(m.cpu.d[0], 5);
        assert_eq!(m.cpu.a[7], 0x0008_0000);
    }

    #[test]
    fn a_rom_of_another_size_is_refused() {
        assert!(Amiga::new(&[0; 1000]).is_err());
    }

    #[test]
    fn a_restored_snapshot_runs_on_identically() {
        // SSP 80000h, PC FC0010h: clear OVL, then count in d0 and store it at $100 forever
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        #[rustfmt::skip]
        let code = [
            0x13, 0xFC, 0x00, 0x03, 0x00, 0xBF, 0xE2, 0x01, // move.b #3,$BFE201
            0x13, 0xFC, 0x00, 0x02, 0x00, 0xBF, 0xE0, 0x01, // move.b #2,$BFE001
            0x52, 0x80,                                     // addq.l #1,d0
            0x31, 0xC0, 0x01, 0x00,                         // move.w d0,$100.w
            0x60, 0xF8,                                     // bra.s the addq
        ];
        rom[0x10..0x10 + code.len()].copy_from_slice(&code);
        let mut m = Amiga::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..333 {
            m.tick(&mut t);
        }
        let mut w = Writer::new();
        m.save(&mut w);
        let chip = m.sys.chip.clone();
        for _ in 0..777 {
            m.tick(&mut t);
        }
        let after = m.state_hash();
        assert!(!m.sys.overlay());
        assert_ne!(be16(&m.sys.chip, 0x100), 0);
        let mut n = Amiga::new(&rom).unwrap();
        let mut r = Reader::new(&w.buf);
        n.restore(&mut r);
        assert!(r.done());
        n.sys.chip = chip;
        for _ in 0..777 {
            n.tick(&mut t);
        }
        assert_eq!(n.state_hash(), after);
    }
}
