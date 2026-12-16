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
    /// Call Stack entries (`frames`: the key of state()'s pipeline stages, shown last stage first),
    /// Variables scopes (the keys of state() each shows; an object or array among them is spread
    /// into its members), the breakpoint checkboxes, the status line's keys, how a call looks (for
    /// Step Over) and where it returns, and how many cycles one chunk of Continue runs (about a
    /// frame). `entry` is the breakpoint that marks the program's entry when booting a BIOS (the
    /// program is side-loaded there). `views`: the panels a front end may show; `memories`: for a
    /// view, the `memory()` space and size it draws from; `audio`: the audio log's CPU cycles per
    /// stereo sample (`SAMPLE_CYCLES`) and its sample rate, for playback and WAV files.
    const DESCRIPTION: Option<&'static str> = Some(
        r#"{"machine":"psx","frames":"stages","status":{"cycle":"cycle","frame":"frame","line":"scanline"},"scopes":[{"name":"CPU","keys":["pc","named","hi","lo"]},{"name":"COP0","keys":["cop0"]},{"name":"GTE","keys":["gte"]},{"name":"Interrupts and DMA","keys":["irq","dma"]},{"name":"Timers","keys":["timers"]},{"name":"GPU","keys":["gpustat","gpu"]},{"name":"SPU","keys":["spu"]}],"breakpoints":[{"id":"unmapped","label":"Unmapped access","default":true},{"id":"spuirq","label":"SPU IRQ"},{"id":"keyon","label":"SPU key on"},{"id":"voiceend","label":"SPU voice end"},{"id":"gpufull","label":"GPU FIFO full"},{"id":"irq","label":"Interrupt","condition":"IRQ number, 0-10"}],"step":{"call":"^(jalr?|bltzal|bgezal) ","returnAfter":8,"returnRegister":"named.ra"},"memory":"cpu","chunk":564480,"eventsMax":500000,"entry":"sideload","views":["gpu","spu","pad","timeline"],"memories":{"gpu":["vram",1048576],"spu":["spu",524288]},"audio":{"cycles":768,"rate":44100}}"#,
    );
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
