//! The Mega Drive as the debugger's session sees it.

use super::breakpoint::Breakpoint;
use super::vdp::render::{FB_H, FB_W};
use super::Genesis;
use crate::{Debuggable, Lane};

impl Debuggable for Genesis {
    const TARGET: &'static str = "genesis";
    const CODE_STEP: u32 = 2;
    /// About 13 ms of Mega Drive time; the events window and the search budget are the
    /// PlayStation's (the spec's starting point, to be tuned if a frame replays too slowly).
    const SNAPSHOT_EVERY: u64 = 100_000;
    const EVENTS_MAX: u64 = 500_000;
    const FIND_BUDGET: u64 = crate::timeline::FIND_BUDGET;
    /// The YM2612's sample: 144 68000 clocks, about 53,267 Hz.
    const SAMPLE_CYCLES: u64 = super::sound::ym::SAMPLE_TICKS as u64;
    /// For now only the audio log's cycles per sample and rate (53,693,175 / 7 / 144, rounded);
    /// the rest of the VS Code description comes later.
    const DESCRIPTION: Option<&'static str> = Some(r#"{"audio":{"cycles":144,"rate":53267}}"#);
    /// The frame buffer's size, the largest space.
    const MEMORY_MAX: u32 = (FB_W * FB_H * 2) as u32;
    fn lanes() -> Vec<Lane> {
        super::lanes()
    }
    /// Only A23-A1 go out: code at $FFxxxx runs with a PC of $00FFxxxx or $FFFFxxxx.
    fn line_key(addr: u32) -> u32 {
        addr & 0xFF_FFFF
    }
    /// "cpu" is the 68000's 24-bit space as `Genesis::peek` sees it (the VDP's ports and I/O read
    /// 0); "z80" is the Z80's 64 KB as it sees them, without side effects: its RAM at $0000-$1FFF
    /// (mirrored at $2000), the 68000's space through the bank window at $8000-$FFFF, and $FF for
    /// the YM2612, the bank register, the PSG and the VDP's ports at $4000-$7FFF, which can't be
    /// read without touching them; the others are offsets into VRAM, CRAM, VSRAM and the frame
    /// buffer.
    fn spaces() -> &'static [&'static str] {
        &["cpu", "vram", "cram", "vsram", "z80", "frame"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        let v = &self.sys.vdp;
        let mem = match space {
            "vram" => &v.vram,
            "cram" => &v.cram,
            "vsram" => &v.vsram,
            "z80" => return if a < 0x1_0000 { self.sys.z80_peek(a as u16) } else { 0 },
            "frame" => &v.frame_buffer,
            _ => return Genesis::peek(self, a),
        };
        mem.bytes().get(a as usize).copied().unwrap_or(0)
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        Genesis::state_json(self, line_of)
    }
    /// The list replaces the breakpoints; the view adds `unmapped` and `tmss` itself. A `z80step`
    /// in it is one-shot: the machine drops it once a Z80 instruction has retired.
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis::set_be16;

    fn rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        rom[0x200..0x204].copy_from_slice(&[0x70, 0x05, 0x60, 0xFE]);
        rom
    }

    #[test]
    fn every_space_reads_its_memory() {
        let mut g = Genesis::new(&rom()).unwrap();
        g.sys.ram.write8(0x10, 0xAB);
        set_be16(&mut g.sys.vdp.vram, 0x100, 0x1234);
        set_be16(&mut g.sys.vdp.cram, 2, 0x0EEE);
        g.sys.vdp.vsram.write8(1, 0x77);
        g.sys.z80.ram.write8(3, 0x55);
        g.sys.vdp.frame_buffer.write8(5, 0x66);
        assert_eq!(<Genesis as Debuggable>::peek(&g, "cpu", 6), 0x02, "the ROM's vectors");
        assert_eq!(<Genesis as Debuggable>::peek(&g, "cpu", 0xFFFF_0010), 0xAB, "RAM through 24 bits");
        assert_eq!(<Genesis as Debuggable>::peek(&g, "vram", 0x100), 0x12, "big-endian in address order");
        assert_eq!(<Genesis as Debuggable>::peek(&g, "cram", 3), 0xEE);
        assert_eq!(<Genesis as Debuggable>::peek(&g, "vsram", 1), 0x77);
        assert_eq!(<Genesis as Debuggable>::peek(&g, "z80", 3), 0x55);
        assert_eq!(<Genesis as Debuggable>::peek(&g, "z80", 0x2003), 0x55, "the RAM's mirror");
        assert_eq!(<Genesis as Debuggable>::peek(&g, "z80", 0x4000), 0xFF, "the YM2612 isn't read");
        assert_eq!(<Genesis as Debuggable>::peek(&g, "z80", 0x8006), 0x02, "bank 0: the ROM's vectors");
        assert_eq!(<Genesis as Debuggable>::peek(&g, "z80", 0x1_0000), 0, "past the Z80's 64 KB");
        assert_eq!(<Genesis as Debuggable>::peek(&g, "frame", 5), 0x66);
        assert_eq!(<Genesis as Debuggable>::peek(&g, "cram", 0x1000), 0, "past the end");
        assert_eq!(Genesis::MEMORY_MAX, 153_600);
        assert_eq!(Genesis::line_key(0xFFFF_0100), 0xFF_0100);
    }

    #[test]
    fn the_description_gives_the_audio_logs_rate() {
        let d = Genesis::DESCRIPTION.unwrap();
        let hz = (crate::genesis::timing::MASTER_HZ as f64 / 7.0 / Genesis::SAMPLE_CYCLES as f64).round();
        assert_eq!(hz, 53_267.0);
        assert!(d.contains(&format!(r#""audio":{{"cycles":{},"rate":{hz}}}"#, Genesis::SAMPLE_CYCLES)), "{d}");
    }

    #[test]
    fn breakpoints_are_replaced_by_the_list() {
        let mut g = Genesis::new(&rom()).unwrap();
        g.set_breakpoints(&["pc:000202".to_string(), "dma".to_string()]).unwrap();
        assert_eq!(g.breakpoints, [Breakpoint::Pc(0x202), Breakpoint::Dma]);
        g.set_breakpoints(&["z80pc:0038".to_string(), "z80bank:FF0000-FFFFFF".to_string(), "z80step".to_string()])
            .unwrap();
        assert_eq!(
            g.breakpoints,
            [Breakpoint::Z80Pc(0x38), Breakpoint::Z80Bank(Some((0xFF_0000, 0xFF_FFFF))), Breakpoint::Z80Step]
        );
        assert!(g.set_breakpoints(&["nonsense".to_string()]).is_err());
    }
}
