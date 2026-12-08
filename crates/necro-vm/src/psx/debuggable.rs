//! The PlayStation as the debugger's session sees it.

use super::breakpoint::Breakpoint;
use super::bus::physical;
use super::Psx;
use crate::{Debuggable, Lane};

impl Debuggable for Psx {
    const TARGET: &'static str = "psx";
    const CODE_STEP: u32 = 4;
    const SAMPLE_CYCLES: u64 = super::spu::SAMPLE_CYCLES;
    /// VRAM's size, the largest space.
    const MEMORY_MAX: u32 = 1024 * 1024;
    fn lanes() -> Vec<Lane> {
        super::lanes()
    }
    fn line_key(addr: u32) -> u32 {
        physical(addr)
    }
    /// "cpu" is the CPU's address space (RAM and its mirrors, the scratchpad, the BIOS ROM;
    /// anything else reads 0), "vram" and "spu" are offsets into VRAM and sound RAM.
    fn spaces() -> &'static [&'static str] {
        &["cpu", "vram", "spu"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        match space {
            "vram" => self.sys.gpu.vram.bytes().get(a as usize).copied().unwrap_or(0),
            "spu" => self.sys.spu.ram.bytes().get(a as usize).copied().unwrap_or(0),
            _ => match physical(a) {
                ph @ 0..=0x7F_FFFF => self.sys.ram.read8((ph & 0x1F_FFFF) as usize),
                ph @ 0x1F80_0000..=0x1F80_03FF => self.cpu.scratch.read8((ph & 0x3FF) as usize),
                ph @ 0x1FC0_0000..=0x1FC7_FFFF => self.sys.bios.get((ph & 0x7_FFFF) as usize).copied().unwrap_or(0),
                _ => 0,
            },
        }
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        Psx::state_json(self, line_of)
    }
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }
}
