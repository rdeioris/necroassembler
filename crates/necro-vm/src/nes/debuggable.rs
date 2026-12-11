//! The NES as the debugger's session sees it.

use super::breakpoint::Breakpoint;
use super::ppu::{HEIGHT, WIDTH};
use super::timing::SAMPLE_CYCLES;
use super::Nes;
use crate::mos6502::Mos6502Bus;
use crate::{Debuggable, Lane};

impl Debuggable for Nes {
    const TARGET: &'static str = "nes";
    const CODE_STEP: u32 = 1;
    /// About 56 ms of NES time (the spec's interval for every 6502 machine); the events window and
    /// the search budget are the defaults.
    const SNAPSHOT_EVERY: u64 = 100_000;
    /// 1,789,773 / 40 = 44,744 Hz.
    const SAMPLE_CYCLES: u64 = SAMPLE_CYCLES;
    /// The frame buffer's size, the largest space.
    const MEMORY_MAX: u32 = (WIDTH * HEIGHT * 2) as u32;
    /// As the Mega Drive's (see there). `frames`: the instruction that retired on this cycle (where
    /// a breakpoint or a step stops), the one still running when stopped inside it (one of the two
    /// is null), and the next one once it is known. `step`: a JSR runs to `returnAt`, the address
    /// after the JSR that retired; Step Out runs to a `return:SS` breakpoint with S from
    /// `returnStack` (an RTS or RTI that leaves S above it), or, stopped on an RTS or RTI, steps
    /// once. The disassembly is in upper case. `memory` is read little-endian; `chunk` is a frame
    /// of CPU cycles (`timing::CPU_PER_FRAME`). The PPU view draws from the PPU's 16 KB, OAM,
    /// palette RAM and the frame. The audio log: a sample every 40 CPU cycles.
    const DESCRIPTION: Option<&'static str> = Some(concat!(
        r#"{"machine":"nes","#,
        r#""frames":[{"name":"retired","key":"cpu.retired"},{"name":"running","key":"cpu.running"},{"name":"next","key":"cpu.next"}],"#,
        r#""status":{"cycle":"cycle","frame":"frame","line":"scanline"},"#,
        r#""scopes":[{"name":"6502","keys":["cpu"]},{"name":"Status","keys":["frame","scanline","dot","open","dma","mapper"]},"#,
        r#"{"name":"PPU","keys":["ppu"]},{"name":"APU","keys":["apu"]},{"name":"Pad","keys":["pad"]}],"#,
        r#""breakpoints":[{"id":"jam","label":"JAM opcode","default":true},"#,
        r#"{"id":"irq","label":"IRQ taken"},{"id":"nmi","label":"NMI taken"},"#,
        r#"{"id":"ppureg","label":"PPU register access","condition":"PPU register, 0-7"},"#,
        r#"{"id":"vblank","label":"Vertical blank"},{"id":"sprite0","label":"Sprite 0 hit"},"#,
        r#"{"id":"oamdma","label":"OAM DMA"},"#,
        r#"{"id":"apureg","label":"APU register access","condition":"APU register, 00-13, 15 or 17 (hex)"},"#,
        r#"{"id":"frameirq","label":"APU frame IRQ"},{"id":"dmcirq","label":"DMC IRQ"},"#,
        r#"{"id":"mapper","label":"Mapper bank switch"}],"#,
        r#""step":{"call":"^JSR","returnAt":"cpu.retired.after","return":"^(RTS|RTI)","returnStack":"cpu.s"},"#,
        r#""memory":"cpu","endian":"little","chunk":29781,"#,
        r#""views":["ppu","apu","pad","timeline"],"#,
        r#""memories":{"ppu":[["ppu",16384],["oam",256],["palette",32],["frame",122880]]},"#,
        r#""audio":{"cycles":40,"rate":44744}}"#
    ));
    fn lanes() -> Vec<Lane> {
        super::lanes::lanes()
    }
    /// Every address is 16 bits.
    fn line_key(addr: u32) -> u32 {
        addr & 0xFFFF
    }
    /// "cpu" is the CPU's 64 KB as `Bus::peek` sees it (the registers read without their side
    /// effects); "ppu" the PPU's 16 KB as it sees them (CHR through the mapper, the nametables
    /// through the mirroring, palette RAM and its mirrors); the others are offsets into OAM,
    /// palette RAM's 32 bytes and the frame buffer (`ppu::pixel`, little-endian u16s).
    fn spaces() -> &'static [&'static str] {
        &["cpu", "ppu", "oam", "palette", "frame"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        let ppu = &self.bus.ppu;
        let mem = match space {
            "ppu" => return if a < 0x4000 { ppu.mem_read(&self.bus.cart, a as u16) } else { 0 },
            "oam" => &ppu.oam,
            "palette" => &ppu.palette,
            "frame" => &ppu.frame,
            _ => return if a < 0x1_0000 { self.bus.peek(a as u16) } else { 0 },
        };
        mem.bytes().get(a as usize).copied().unwrap_or(0)
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        Nes::state_json(self, line_of)
    }
    /// The list replaces the breakpoints; the view adds `jam` itself (on by default).
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mos6502::debug::CommonBreak;
    use crate::nes::tests::rom;
    use crate::session::Session;
    use crate::Machine;

    #[test]
    fn every_space_reads_its_memory() {
        let mut n = Nes::new(&rom(&[0x4C, 0x00, 0xC0])).unwrap();
        n.bus.ram.write8(0x10, 0xAB);
        n.bus.ppu.vram.write8(0x005, 0x77);
        n.bus.ppu.palette.write8(0, 0x0F);
        n.bus.ppu.oam.write8(3, 0x55);
        n.bus.ppu.frame.write8(7, 0x66);
        n.bus.ppu.status = 0x80;
        let p = |n: &Nes, s: &str, a: u32| <Nes as Debuggable>::peek(n, s, a);
        assert_eq!(p(&n, "cpu", 0x0810), 0xAB, "RAM's mirror");
        assert_eq!(p(&n, "cpu", 0xFFFD), 0xC0, "the reset vector");
        assert_eq!(p(&n, "cpu", 0x2002) & 0x80, 0x80);
        assert_eq!(n.bus.ppu.status, 0x80, "the peek left the flag alone");
        assert_eq!(p(&n, "ppu", 0x2005), 0x77);
        assert_eq!(p(&n, "ppu", 0x2405), 0x77, "horizontal mirroring");
        assert_eq!(p(&n, "ppu", 0x3F10), 0x0F, "$3F10 is $3F00");
        assert_eq!(p(&n, "oam", 3), 0x55);
        assert_eq!(p(&n, "palette", 0), 0x0F);
        assert_eq!(p(&n, "frame", 7), 0x66);
        assert_eq!(p(&n, "ppu", 0x4000), 0);
        assert_eq!(p(&n, "cpu", 0x1_0000), 0);
        assert_eq!(Nes::MEMORY_MAX, 122_880);
        assert_eq!(Nes::line_key(0x1_C000), 0xC000);
    }

    #[test]
    fn breakpoints_are_replaced_by_the_list() {
        let mut n = Nes::new(&rom(&[0x4C, 0x00, 0xC0])).unwrap();
        n.set_breakpoints(&["pc:C000".to_string(), "vblank".to_string()]).unwrap();
        assert_eq!(n.breakpoints, [Breakpoint::Common(CommonBreak::Pc(0xC000)), Breakpoint::Vblank]);
        assert!(n.set_breakpoints(&["nonsense".to_string()]).is_err());
        assert_eq!(n.breakpoints.len(), 2, "unchanged by a bad list");
    }

    #[test]
    fn the_description_names_the_machine_and_its_audio() {
        let d = Nes::DESCRIPTION.unwrap();
        assert!(d.starts_with("{\"machine\":\"nes\","));
        assert!(d.contains("\"audio\":{\"cycles\":40,\"rate\":44744}"));
        assert!(d.contains("\"chunk\":29781"));
        assert_eq!(d.matches('{').count(), d.matches('}').count());
        assert_eq!(d.matches('[').count(), d.matches(']').count());
        // every breakpoint id parses (with a condition where it takes one)
        for id in [
            "jam",
            "irq",
            "nmi",
            "ppureg:2",
            "vblank",
            "sprite0",
            "oamdma",
            "apureg:15",
            "frameirq",
            "dmcirq",
            "mapper",
        ] {
            assert!(Breakpoint::parse(id).is_ok(), "{id}");
            assert!(d.contains(&format!("\"id\":\"{}\"", id.split(':').next().unwrap())), "{id}");
        }
        for space in ["ppu", "oam", "palette", "frame"] {
            assert!(Nes::spaces().contains(&space));
        }
    }

    /// VS Code's Step Over and Step Out on a session, as session.mjs drives them: a JSR that
    /// retired runs to `cpu.retired.after`; inside the callee, a `return:SS` with S from the state
    /// stops on its RTS.
    #[test]
    fn step_over_and_step_out_as_vs_code_does_them() {
        // $C000: JSR f; NOP; JMP $C004 ... f ($C010): JSR g; NOP; RTS ... g ($C020): RTS
        let mut code = vec![0x20, 0x10, 0xC0, 0xEA, 0x4C, 0x04, 0xC0];
        code.resize(0x10, 0xEA);
        code.extend([0x20, 0x20, 0xC0, 0xEA, 0x60]);
        code.resize(0x20, 0xEA);
        code.push(0x60);
        let mut s = Session::new(Nes::new(&rom(&code)).unwrap(), &[]);
        let field = |json: &str, key: &str| -> String {
            let at = json.find(key).unwrap_or_else(|| panic!("{key} in {json}")) + key.len();
            json[at..].split('"').nth(1).unwrap().to_string()
        };
        while s.t.m.retired() != Some(0xC000) {
            s.step_cycle(1);
        }
        // Step Over: the JSR retired, so run to the address after it
        let state = s.state();
        assert_eq!(field(&state, "\"retired\":{\"pc\":\"C000\",\"text\":\"JSR $C010\",\"after\""), "C003");
        // Step In went to f; Step Out from there, with S from the state
        let sp = field(&state, "\"s\":");
        assert_eq!(sp, "FB");
        s.set_breakpoints(&[format!("return:000000{sp}")]).unwrap();
        let r = s.run(10_000);
        assert!(r.contains("returned at C014"), "f's RTS, not g's: {r}");
        assert!(s.state().contains("\"next\":{\"pc\":\"C003\""), "{}", s.state());
    }
}
