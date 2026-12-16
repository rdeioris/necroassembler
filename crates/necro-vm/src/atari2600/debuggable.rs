//! The Atari 2600 as the debugger's session sees it.

use super::breakpoint::Breakpoint;
use super::timing::{LINES_MAX, SAMPLE_CYCLES, WIDTH};
use super::Atari2600;
use crate::{Debuggable, Lane};

impl Debuggable for Atari2600 {
    const TARGET: &'static str = "atari2600";
    const CODE_STEP: u32 = 1;
    /// About 84 ms of the 2600's time (the spec's interval for every 6502 machine).
    const SNAPSHOT_EVERY: u64 = 100_000;
    /// 150,000 cycles (seven and a half frames), as the NES's: every cycle is a run on the bus
    /// lane, and most a run or a point on another, so the default 500,000 would replay into more
    /// runs than the playground's WASM builds and sends in one go.
    const EVENTS_MAX: u64 = 150_000;
    /// 1,193,182 / 38 = 31,399 Hz: two samples a line.
    const SAMPLE_CYCLES: u64 = SAMPLE_CYCLES;
    /// The frame buffer's size, the largest space.
    const MEMORY_MAX: u32 = (WIDTH * LINES_MAX) as u32;
    /// As the NES's (see there): `frames` the retired, running and next instruction; `step` a JSR
    /// runs to the address after it, Step Out to a `return:SS` from S. `irq` and `nmi` aren't
    /// listed (the 6507 has no interrupt pins), nor `jam` (always on). The disassembly is in
    /// upper case. `memory` is read little-endian, its addresses 4 hex digits (`addressDigits`);
    /// `chunk` is a frame of CPU cycles (262 lines of 76). The TIA view draws from the registers' space and the frame (160 × 312 colour bytes).
    /// The audio log: a sample every 38 CPU cycles.
    const DESCRIPTION: Option<&'static str> = Some(concat!(
        r#"{"machine":"atari2600","#,
        r#""frames":[{"name":"retired","key":"cpu.retired"},{"name":"running","key":"cpu.running"},{"name":"next","key":"cpu.next"}],"#,
        r#""status":{"cycle":"cycle","frame":"frame","line":"scanline"},"#,
        r#""scopes":[{"name":"6502","keys":["cpu"]},{"name":"Status","keys":["frame","scanline","clock","open"]},"#,
        r#"{"name":"TIA","keys":["tia"]},{"name":"Audio","keys":["audio"]},{"name":"RIOT","keys":["riot"]},"#,
        r#"{"name":"Input","keys":["input"]}],"#,
        r#""breakpoints":[{"id":"tiareg","label":"TIA register write","condition":"TIA register, 00-3F (hex)"},"#,
        r#"{"id":"wsync","label":"WSYNC"},{"id":"vsync","label":"Frame end (VSYNC)"},"#,
        r#"{"id":"timer","label":"RIOT timer underflow"},{"id":"collision","label":"Collision"}],"#,
        r#""step":{"call":"^JSR","returnAt":"cpu.instr.after","return":"^(RTS|RTI)","returnStack":"cpu.s"},"#,
        r#""memory":"cpu","endian":"little","addressDigits":4,"chunk":19912,"eventsMax":150000,"#,
        r#""views":["tia","audio","pad","timeline"],"#,
        r#""memories":{"tia":[["tia",64],["frame",49920]]},"#,
        r#""audio":{"cycles":38,"rate":31399}}"#
    ));
    fn lanes() -> Vec<Lane> {
        super::lanes::lanes()
    }
    /// Every address is 16 bits (the cartridge's code is assembled at $F000-$FFFF).
    fn line_key(addr: u32) -> u32 {
        addr & 0xFFFF
    }
    /// "cpu" is the 6507's view without side effects (its 13 address lines, so each 8 KB of the
    /// 64 KB is the same); "tia" the 64 write registers as last written (the strobes' values too);
    /// "frame" the 160 × 312 colour bytes (`palette::rgb`).
    fn spaces() -> &'static [&'static str] {
        &["cpu", "tia", "frame"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        let t = &self.bus.tia;
        match space {
            "tia" => t.regs.get(a as usize).copied().unwrap_or(0),
            "frame" => t.frame.bytes().get(a as usize).copied().unwrap_or(0),
            _ => {
                if a < 0x1_0000 {
                    self.bus.peek_at(a as u16)
                } else {
                    0
                }
            }
        }
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        Atari2600::state_json(self, line_of)
    }
    /// The list replaces the breakpoints (`jam` stays on).
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        let parsed: Vec<Breakpoint> = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        self.set_breakpoint_list(parsed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atari2600::tests::rom;
    use crate::mos6502::debug::{description_paths, CommonBreak};
    use crate::session::Session;
    use crate::Machine;

    #[test]
    fn every_space_reads_its_memory() {
        let mut m = Atari2600::new(&rom(&[0x4C, 0x00, 0xF0])).unwrap();
        m.bus.riot.ram.write8(0x10, 0xAB);
        m.bus.tia.regs[0x09] = 0x42;
        m.bus.tia.frame.write8(7, 0x66);
        let p = |m: &Atari2600, s: &str, a: u32| <Atari2600 as Debuggable>::peek(m, s, a);
        assert_eq!(p(&m, "cpu", 0x0090), 0xAB);
        assert_eq!(p(&m, "cpu", 0x0190), 0xAB, "the RAM's mirror");
        assert_eq!(p(&m, "cpu", 0xFFFD), 0xF0, "the reset vector");
        assert_eq!(p(&m, "cpu", 0x1FFD), 0xF0, "13 address lines");
        assert_eq!(p(&m, "tia", 0x09), 0x42);
        assert_eq!(p(&m, "tia", 0x40), 0);
        assert_eq!(p(&m, "frame", 7), 0x66);
        assert_eq!(p(&m, "cpu", 0x1_0000), 0);
        assert_eq!(Atari2600::MEMORY_MAX, 49_920);
    }

    #[test]
    fn breakpoints_are_replaced_by_the_list() {
        let mut m = Atari2600::new(&rom(&[0x4C, 0x00, 0xF0])).unwrap();
        m.set_breakpoints(&["pc:F000".to_string(), "wsync".to_string(), "jam".to_string()]).unwrap();
        assert_eq!(m.common, [CommonBreak::Jam, CommonBreak::Pc(0xF000)], "jam once, always");
        assert_eq!(m.chips, [Breakpoint::Wsync]);
        assert!(m.set_breakpoints(&["nonsense".to_string()]).is_err());
        assert_eq!((m.common.len(), m.chips.len()), (2, 1), "unchanged by a bad list");
        m.set_breakpoints(&[]).unwrap();
        assert_eq!((m.common.as_slice(), m.chips.len()), (&[CommonBreak::Jam][..], 0));
    }

    #[test]
    fn the_description_names_the_machine_and_its_audio() {
        let d = Atari2600::DESCRIPTION.unwrap();
        assert!(d.starts_with("{\"machine\":\"atari2600\","));
        assert!(d.contains("\"audio\":{\"cycles\":38,\"rate\":31399}"));
        assert!(d.contains("\"chunk\":19912"));
        assert_eq!(19912, super::super::timing::LINES_NTSC * super::super::timing::CPU_PER_LINE);
        assert_eq!(d.matches('{').count(), d.matches('}').count());
        assert_eq!(d.matches('[').count(), d.matches(']').count());
        assert!(!d.contains("\"jam\"") && !d.contains("\"irq\""), "not listed");
        for id in ["tiareg:2A", "wsync", "vsync", "timer", "collision"] {
            assert!(Breakpoint::parse(id).is_ok(), "{id}");
            assert!(d.contains(&format!("\"id\":\"{}\"", id.split(':').next().unwrap())), "{id}");
        }
        for space in ["tia", "frame"] {
            assert!(Atari2600::spaces().contains(&space));
        }
        assert_eq!(<Atari2600 as Debuggable>::SAMPLE_CYCLES * 31_399, 1_193_162, "within a cycle of a second");
    }

    #[test]
    fn every_path_in_the_description_is_in_the_state() {
        let code = [0x20, 0x10, 0xF0, 0x4C, 0x03, 0xF0];
        let mut s = Session::new(Atari2600::new(&rom(&code)).unwrap(), &[]);
        while s.t.m.retired() != Some(0xF000) {
            s.step_cycle(1);
        }
        let n = description_paths::check(Atari2600::DESCRIPTION.unwrap(), &s.state());
        assert!(n > 10, "{n} paths");
        // stopped inside the JSR, returnAt still names the address after it
        let mut s = Session::new(Atari2600::new(&rom(&code)).unwrap(), &[]);
        while s.t.m.cpu.running.pc != 0xF000 || s.t.m.cpu.running.cycles < 3 {
            s.step_cycle(1);
        }
        let state = description_paths::json(&s.state());
        let after = description_paths::at(&state, "cpu.instr.after").unwrap();
        assert!(matches!(after, description_paths::Json::Str(a) if a == "F003"), "{after:?}");
    }
}
