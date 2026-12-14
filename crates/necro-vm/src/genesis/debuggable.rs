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
    /// As the PlayStation's (see there), for a 68000 that returns through the stack. `frames`: the
    /// state paths of the instruction that retired (where a breakpoint or a step stops, as the
    /// PlayStation's WB stage), the one running and the one prefetched, top first. `scopes` keys
    /// may be paths (`sound.ym`). `step`: a call (`jsr`, `bsr`) runs to `returnAt`, the address
    /// after the call that retired; Step Out runs to a `return:SP` breakpoint with SP from
    /// `returnStack` (A7), or, stopped on a `return` (`rts`, `rtr`, `rte`), steps once.
    /// `memory` is read big-endian (`endian`); `chunk` is a frame (`CPU_PER_FRAME`). The VDP view
    /// draws from four memories; `disassembly`: for a view, the state path of the Z80 PC the
    /// panel disassembles around (`z80_dasm`). The audio log: 144 68000 clocks a sample,
    /// 53,693,175 / 7 / 144 = 53,267 Hz, rounded.
    const DESCRIPTION: Option<&'static str> = Some(concat!(
        r#"{"machine":"genesis","#,
        r#""frames":[{"name":"retired","key":"cpu.retired"},{"name":"running","key":"cpu.instr"},{"name":"prefetched","key":"cpu.next"}],"#,
        r#""status":{"cycle":"cycle","frame":"frame","line":"scanline"},"#,
        r#""scopes":[{"name":"68000","keys":["cpu"]},{"name":"Status","keys":["frame","scanline","pixel","busowner","irq","tmss"]},"#,
        r#"{"name":"VDP","keys":["vdp"]},{"name":"Z80","keys":["z80"]},{"name":"YM2612","keys":["sound.ym"]},"#,
        r#"{"name":"PSG","keys":["sound.psg"]},{"name":"Pad","keys":["pad"]}],"#,
        r#""breakpoints":[{"id":"unmapped","label":"Unmapped access","default":true},"#,
        r#"{"id":"tmss","label":"VDP used while TMSS is locked","default":true},"#,
        r#"{"id":"irq","label":"Interrupt","condition":"Interrupt level, 1-7"},"#,
        r#"{"id":"vdpreg","label":"VDP register write","condition":"VDP register, 00-17 (hex)"},"#,
        r#"{"id":"dma","label":"VDP DMA"},{"id":"z80pc","label":"Z80 PC","condition":"Z80 address, 0000-FFFF (hex)"},"#,
        r#"{"id":"z80int","label":"Z80 interrupt"},{"id":"z80bank","label":"Z80 bank window access"},"#,
        r#"{"id":"ymkey","label":"YM2612 key on"},{"id":"ymtimer","label":"YM2612 timer overflow"}],"#,
        r#""step":{"call":"^(jsr|bsr)","returnAt":"cpu.retired.after","return":"^(rts|rtr|rte)","returnStack":"cpu.a.7"},"#,
        r#""memory":"cpu","endian":"big","chunk":128005,"eventsMax":500000,"#,
        r#""views":["vdp","z80","sound","pad","timeline"],"#,
        r#""memories":{"vdp":[["vram",65536],["cram",128],["vsram",80],["frame",153600]]},"#,
        r#""disassembly":{"z80":"z80.instr.pc"},"#,
        r#""audio":{"cycles":144,"rate":53267}}"#
    ));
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
    fn the_description_is_what_vs_code_needs() {
        let d = Genesis::DESCRIPTION.unwrap();
        assert!(d.starts_with(r#"{"machine":"genesis","#) && d.ends_with('}'), "{d}");
        assert_eq!(d.matches('{').count(), d.matches('}').count());
        assert_eq!(d.matches('[').count(), d.matches(']').count());
        for scope in ["68000", "Status", "VDP", "Z80", "YM2612", "PSG", "Pad"] {
            assert!(d.contains(&format!(r#"{{"name":"{scope}","keys":["#)), "the {scope} scope");
        }
        assert!(d.contains(r#""views":["vdp","z80","sound","pad","timeline"]"#), "{d}");
        assert!(d.contains(r#""step":{"call":"^(jsr|bsr)","returnAt":"cpu.retired.after""#), "{d}");
        assert!(d.contains(r#""returnStack":"cpu.a.7""#), "Step Out's stack pointer: {d}");
        assert!(Breakpoint::parse("return:00FFFE00").is_ok(), "the breakpoint Step Out sets");
        assert!(d.contains(&format!(r#""chunk":{},"#, crate::genesis::timing::CPU_PER_FRAME)), "a frame a chunk");
        // every breakpoint it offers parses, with a condition where it asks for one
        for (id, condition) in [
            ("unmapped", ""),
            ("tmss", ""),
            ("irq", "6"),
            ("vdpreg", "01"),
            ("dma", ""),
            ("z80pc", "0038"),
            ("z80int", ""),
            ("z80bank", ""),
            ("ymkey", ""),
            ("ymtimer", ""),
        ] {
            assert!(d.contains(&format!(r#"{{"id":"{id}","label":"#)), "{id} offered");
            let spec = if condition.is_empty() { id.to_string() } else { format!("{id}:{condition}") };
            assert!(Breakpoint::parse(&spec).is_ok(), "{spec}");
        }
        assert_eq!(d.matches(r#"{"id":"#).count(), 10, "no other breakpoint");
        // the VDP view's memories are spaces it can read, none larger than MEMORY_MAX
        for (space, size) in [("vram", 65536), ("cram", 128), ("vsram", 80), ("frame", 153_600)] {
            assert!(d.contains(&format!(r#"["{space}",{size}]"#)), "{space}");
            assert!(<Genesis as Debuggable>::spaces().contains(&space) && size <= Genesis::MEMORY_MAX);
        }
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
