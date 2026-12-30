//! The Apple II as the debugger's session sees it.

use super::breakpoint::Breakpoint;
use super::timing::SAMPLE_CYCLES;
use super::Apple2;
use crate::{Debuggable, Lane};

impl Debuggable for Apple2 {
    const TARGET: &'static str = "apple2";
    const CODE_STEP: u32 = 1;
    /// About 98 ms of the Apple's time (the spec's interval for every 6502 machine).
    const SNAPSHOT_EVERY: u64 = 100_000;
    /// 150,000 cycles (almost nine frames), as the NES's and the 2600's: every cycle is a run on
    /// the bus lane, so the default 500,000 would replay into more runs than the playground's WASM
    /// builds and sends in one go.
    const EVENTS_MAX: u64 = 150_000;
    /// 1,020,484 / 23 = 44,368.9 Hz, played at 44,370 (`timing::SAMPLE_RATE`).
    const SAMPLE_CYCLES: u64 = SAMPLE_CYCLES;
    /// The CPU's 64 KB, the largest space.
    const MEMORY_MAX: u32 = 0x1_0000;
    /// As the NES's (see there): `frames` the retired, running and next instruction; `step` a JSR
    /// runs to the address after it, Step Out to a `return:SS` from S. `irq` and `nmi` aren't
    /// listed (no card in a slot raises them), nor `jam` (always on). The disassembly is in upper
    /// case. `memory` is read little-endian, its addresses 4 hex digits (`addressDigits`); `chunk`
    /// is a frame of CPU cycles (262 lines of 65).
    /// The video view draws from the frame (40 × 192 scanner bytes, then 192 mode bytes; see
    /// `video.rs` and `render.rs`) and reads the text and graphics pages through the cpu space (its
    /// first 24 KB, which hold them). The audio log: a sample every 23 CPU cycles.
    const DESCRIPTION: Option<&'static str> = Some(concat!(
        r#"{"machine":"apple2","#,
        r#""frames":[{"name":"retired","key":"cpu.retired"},{"name":"running","key":"cpu.running"},{"name":"next","key":"cpu.next"}],"#,
        r#""status":{"cycle":"cycle","frame":"frame","line":"scanline"},"#,
        r#""scopes":[{"name":"6502","keys":["cpu"]},{"name":"Status","keys":["frame","scanline","h","float"]},"#,
        r#"{"name":"Video","keys":["video"]},{"name":"Speaker","keys":["speaker"]},"#,
        r#"{"name":"Input","keys":["keyboard"]},{"name":"Program","keys":["program","rom"]}],"#,
        r#""breakpoints":[{"id":"switch","label":"Soft switch access","condition":"soft switch, C000-C07F (hex)"},"#,
        r#"{"id":"speaker","label":"Speaker toggle"}],"#,
        r#""step":{"call":"^JSR","returnAt":"cpu.instr.after","return":"^(RTS|RTI)","returnStack":"cpu.s"},"#,
        r#""memory":"cpu","endian":"little","addressDigits":4,"chunk":17030,"eventsMax":150000,"#,
        r#""views":["video","speaker","keyboard","timeline"],"#,
        r#""memories":{"video":[["frame",7872],["cpu",24576]]},"#,
        r#""audio":{"cycles":23,"rate":44370}}"#
    ));
    fn lanes() -> Vec<Lane> {
        super::lanes::lanes()
    }
    /// Every address is 16 bits.
    fn line_key(addr: u32) -> u32 {
        addr & 0xFFFF
    }
    /// "cpu" is the 6502's 64 KB without side effects (a soft switch reads as the floating bus,
    /// KBD as the keyboard's latch); "frame" the scanner's bytes and the lines' modes
    /// (`video::FRAME_SIZE`).
    fn spaces() -> &'static [&'static str] {
        &["cpu", "frame"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        match space {
            "frame" => self.bus.video.frame.bytes().get(a as usize).copied().unwrap_or(0),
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
        Apple2::state_json(self, line_of)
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
    use crate::apple2::tests::bin;
    use crate::apple2::timing::CYCLES_PER_FRAME;
    use crate::apple2::video::FRAME_SIZE;
    use crate::mos6502::debug::{description_paths, CommonBreak};
    use crate::session::Session;
    use crate::Machine;

    #[test]
    fn every_space_reads_its_memory() {
        let mut m = Apple2::new(&bin(&[0x4C, 0x03, 0x08]), None, None).unwrap();
        m.bus.video.frame.write8(7, 0x66);
        m.bus.video.byte = 0x5A;
        m.input(0, b'A' as u32);
        let p = |m: &Apple2, s: &str, a: u32| <Apple2 as Debuggable>::peek(m, s, a);
        assert_eq!(p(&m, "cpu", 0x0803), 0x4C);
        assert_eq!(p(&m, "cpu", 0xFFFD), 0xFF, "the stub's reset vector");
        assert_eq!(p(&m, "cpu", 0xC000), 0xC1);
        assert_eq!(p(&m, "cpu", 0xC050), 0x5A, "the floating bus, the switch untouched");
        assert!(m.bus.video.text);
        assert_eq!(p(&m, "frame", 7), 0x66);
        assert_eq!(p(&m, "frame", FRAME_SIZE as u32), 0);
        assert_eq!(p(&m, "cpu", 0x1_0000), 0);
    }

    #[test]
    fn breakpoints_are_replaced_by_the_list() {
        let mut m = Apple2::new(&bin(&[0x4C, 0x03, 0x08]), None, None).unwrap();
        m.set_breakpoints(&["pc:0803".to_string(), "speaker".to_string(), "jam".to_string()]).unwrap();
        assert_eq!(m.common, [CommonBreak::Jam, CommonBreak::Pc(0x0803)], "jam once, always");
        assert_eq!(m.chips, [Breakpoint::Speaker]);
        assert!(m.set_breakpoints(&["nonsense".to_string()]).is_err());
        assert_eq!((m.common.len(), m.chips.len()), (2, 1), "unchanged by a bad list");
        m.set_breakpoints(&[]).unwrap();
        assert_eq!((m.common.as_slice(), m.chips.len()), (&[CommonBreak::Jam][..], 0));
    }

    #[test]
    fn the_description_names_the_machine_and_its_audio() {
        let d = Apple2::DESCRIPTION.unwrap();
        assert!(d.starts_with("{\"machine\":\"apple2\","));
        assert!(d.contains("\"audio\":{\"cycles\":23,\"rate\":44370}"));
        assert!(d.contains(&format!("\"chunk\":{CYCLES_PER_FRAME}")));
        assert!(d.contains(&format!("[\"frame\",{FRAME_SIZE}]")));
        assert!(d.contains("[\"cpu\",24576]"), "the text and graphics pages, $0400-$5FFF");
        assert_eq!(d.matches('{').count(), d.matches('}').count());
        assert_eq!(d.matches('[').count(), d.matches(']').count());
        assert!(!d.contains("\"jam\"") && !d.contains("\"irq\""), "not listed");
        for id in ["switch:C050", "speaker"] {
            assert!(Breakpoint::parse(id).is_ok(), "{id}");
            assert!(d.contains(&format!("\"id\":\"{}\"", id.split(':').next().unwrap())), "{id}");
        }
        assert!(Apple2::spaces().contains(&"frame"));
        assert_eq!(<Apple2 as Debuggable>::SAMPLE_CYCLES * 44_370, 1_020_510, "within 26 cycles of a second");
    }

    #[test]
    fn every_path_in_the_description_is_in_the_state() {
        // JSR $0809; JMP *; $0809: RTS
        let code = [0x20, 0x09, 0x08, 0x4C, 0x06, 0x08, 0xEA, 0xEA, 0xEA, 0x60];
        let mut s = Session::new(Apple2::new(&bin(&code), None, None).unwrap(), &[]);
        while s.t.m.retired() != Some(0x0803) {
            s.step_cycle(1);
        }
        let n = description_paths::check(Apple2::DESCRIPTION.unwrap(), &s.state());
        assert!(n > 10, "{n} paths");
        // stopped inside the JSR, returnAt still names the address after it
        let mut s = Session::new(Apple2::new(&bin(&code), None, None).unwrap(), &[]);
        while s.t.m.cpu.running.pc != 0x0803 || s.t.m.cpu.running.cycles < 3 {
            s.step_cycle(1);
        }
        let state = description_paths::json(&s.state());
        let after = description_paths::at(&state, "cpu.instr.after").unwrap();
        assert!(matches!(after, description_paths::Json::Str(a) if a == "0806"), "{after:?}");
    }
}
