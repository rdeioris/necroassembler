//! The C64 as the debugger's session sees it.

use super::breakpoint::Breakpoint;
use super::timing::{FRAME_HEIGHT, FRAME_WIDTH, SAMPLE_CYCLES};
use super::C64;
use crate::{Debuggable, Lane};

impl Debuggable for C64 {
    const TARGET: &'static str = "c64";
    const CODE_STEP: u32 = 1;
    /// About 100 ms of the C64's time (the spec's interval for every 6502 machine).
    const SNAPSHOT_EVERY: u64 = 100_000;
    /// 150,000 cycles (almost eight frames), as the other 6502 machines': every cycle is a run on
    /// the bus lane, so the default 500,000 would replay into more runs than the playground's WASM
    /// builds and sends in one go.
    const EVENTS_MAX: u64 = 150_000;
    /// 985,248 / 22 = 44,784 Hz (`timing::SAMPLE_RATE`).
    const SAMPLE_CYCLES: u64 = SAMPLE_CYCLES;
    /// The frame, the largest space.
    const MEMORY_MAX: u32 = (FRAME_WIDTH * FRAME_HEIGHT) as u32;
    /// As the NES's (see there): `frames` the retired, running and next instruction; `step` a JSR
    /// runs to the address after it, Step Out to a `return:SS` from S. `jam` isn't listed (always
    /// on). `cia1` and `cia2` take a register (VS Code's filters with a condition need one); their
    /// interrupts are `irq` (CIA 1, and the VIC-II's) and `nmi` (CIA 2). The disassembly is in upper
    /// case. `memory` is read little-endian, its addresses 4 hex digits (`addressDigits`); `chunk`
    /// is a frame of CPU cycles (312 lines of 63).
    /// The VIC-II view draws from the frame (504 x 312 colour codes, `timing::VISIBLE_*` the
    /// visible part) and reads the screen, the characters and the sprites through the `vic` space
    /// and the colours through `color`. The pad is joystick 2 (input port 0). The audio log: a
    /// sample every 22 CPU cycles.
    const DESCRIPTION: Option<&'static str> = Some(concat!(
        r#"{"machine":"c64","#,
        r#""frames":[{"name":"retired","key":"cpu.retired"},{"name":"running","key":"cpu.running"},{"name":"next","key":"cpu.next"}],"#,
        r#""status":{"cycle":"cycle","frame":"frame","line":"scanline"},"#,
        r#""scopes":[{"name":"6502","keys":["cpu"]},{"name":"Status","keys":["frame","scanline","h","float"]},"#,
        r#"{"name":"VIC-II","keys":["vic"]},{"name":"SID","keys":["sid"]},"#,
        r#"{"name":"CIA 1","keys":["cia1"]},{"name":"CIA 2","keys":["cia2"]},"#,
        r#"{"name":"Banking","keys":["port"]},{"name":"Input","keys":["input"]},{"name":"Program","keys":["program","rom"]}],"#,
        r#""breakpoints":[{"id":"irq","label":"IRQ taken"},{"id":"nmi","label":"NMI taken"},"#,
        r#"{"id":"vicreg","label":"VIC-II register access","condition":"VIC-II register, 00-3F (hex)"},"#,
        r#"{"id":"raster","label":"Raster line","condition":"raster line, 000-137 (hex)"},"#,
        r#"{"id":"badline","label":"Badline"},"#,
        r#"{"id":"sidreg","label":"SID register access","condition":"SID register, 00-1F (hex)"},"#,
        r#"{"id":"gate","label":"SID gate on","condition":"voice, 1-3"},"#,
        r#"{"id":"cia1","label":"CIA 1 register access","condition":"CIA 1 register, 0-F (hex)"},"#,
        r#"{"id":"cia2","label":"CIA 2 register access","condition":"CIA 2 register, 0-F (hex)"},"#,
        r#"{"id":"underflow","label":"CIA timer underflow","condition":"1A, 1B, 2A or 2B"},"#,
        r#"{"id":"bank","label":"Banking change"}],"#,
        r#""step":{"call":"^JSR","returnAt":"cpu.instr.after","return":"^(RTS|RTI)","returnStack":"cpu.s"},"#,
        r#""memory":"cpu","endian":"little","addressDigits":4,"chunk":19656,"eventsMax":150000,"#,
        r#""views":["vic","sid","cia","keyboard","pad","timeline"],"#,
        r#""memories":{"vic":[["frame",157248],["vic",16384],["color",1024]]},"#,
        r#""audio":{"cycles":22,"rate":44784}}"#
    ));
    fn lanes() -> Vec<Lane> {
        super::lanes::lanes()
    }
    /// Every address is 16 bits.
    fn line_key(addr: u32) -> u32 {
        addr & 0xFFFF
    }
    /// "cpu" is the 6510's 64 KB with the banking it has now, without side effects (the chips'
    /// registers as `peek` reads them); "ram" the 64 KB of RAM under the ROMs and the I/O; "vic" the
    /// VIC-II's 16 KB as it sees them now (its bank, the character ROM at $1000-$1FFF of banks 0
    /// and 2); "color" the colour RAM's 1,024 nibbles; "frame" the VIC-II's 504 x 312 colour codes.
    fn spaces() -> &'static [&'static str] {
        &["cpu", "ram", "vic", "color", "frame"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        let mem = &self.bus.mem;
        let at = |m: &crate::PagedMem| m.bytes().get(a as usize).copied().unwrap_or(0);
        match space {
            "ram" => at(&mem.ram),
            "vic" if a < 0x4000 => mem.vic_read(self.bus.vic_bank(), a as u16),
            "color" => at(&mem.colour),
            "frame" => at(&self.bus.vic.frame),
            "cpu" if a < 0x1_0000 => self.bus.peek_at(a as u16),
            _ => 0,
        }
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        C64::state_json(self, line_of)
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
    use crate::c64::bus::COLOUR_SIZE;
    use crate::c64::tests::{prg, to_program};
    use crate::c64::timing::CYCLES_PER_FRAME;
    use crate::c64::Roms;
    use crate::mos6502::debug::{description_paths, CommonBreak};
    use crate::session::Session;
    use crate::Machine;

    #[test]
    fn every_space_reads_its_memory() {
        let mut m = C64::new(&prg(&[0x4C, 0x00, 0xC0]), Roms::default()).unwrap();
        m.bus.mem.ram.write8(0xD020, 0x99);
        m.bus.mem.ram.write8(0x4400, 0x12);
        m.bus.mem.colour.write8(5, 0x07);
        m.bus.vic.frame.write8(7, 0x0E);
        let p = |m: &C64, s: &str, a: u32| <C64 as Debuggable>::peek(m, s, a);
        assert_eq!(p(&m, "cpu", 0xC000), 0x4C);
        assert_eq!(p(&m, "cpu", 0xD020), 0xF0, "the VIC's register, its unused bits set");
        assert_eq!(p(&m, "ram", 0xD020), 0x99, "the RAM under the I/O");
        assert_eq!(p(&m, "cpu", 0xD805) & 0x0F, 0x07);
        assert_eq!(p(&m, "color", 5), 0x07);
        assert_eq!(p(&m, "frame", 7), 0x0E);
        assert_eq!(p(&m, "vic", 0x1000), m.bus.mem.chargen[0], "the character ROM in bank 0");
        // bank 1: CIA 2's PA0-1 = 2
        m.bus.cia2.ddra = 3;
        m.bus.cia2.pra = 2;
        assert_eq!(p(&m, "vic", 0x0400), 0x12);
        assert_eq!(p(&m, "vic", 0x4000), 0);
        assert_eq!(p(&m, "cpu", 0x1_0000), 0);
        assert_eq!(p(&m, "frame", C64::MEMORY_MAX), 0);
    }

    #[test]
    fn breakpoints_are_replaced_by_the_list() {
        let mut m = C64::new(&prg(&[0x4C, 0x00, 0xC0]), Roms::default()).unwrap();
        m.set_breakpoints(&["pc:C000".to_string(), "badline".to_string(), "jam".to_string()]).unwrap();
        assert_eq!(m.common, [CommonBreak::Jam, CommonBreak::Pc(0xC000)], "jam once, always");
        assert_eq!(m.chips, [Breakpoint::Badline]);
        assert!(m.set_breakpoints(&["nonsense".to_string()]).is_err());
        assert_eq!((m.common.len(), m.chips.len()), (2, 1), "unchanged by a bad list");
        m.set_breakpoints(&[]).unwrap();
        assert_eq!((m.common.as_slice(), m.chips.len()), (&[CommonBreak::Jam][..], 0));
    }

    #[test]
    fn the_description_names_the_machine_and_its_audio() {
        let d = C64::DESCRIPTION.unwrap();
        assert!(d.starts_with("{\"machine\":\"c64\","));
        assert!(d.contains("\"audio\":{\"cycles\":22,\"rate\":44784}"));
        assert!(d.contains(&format!("\"chunk\":{CYCLES_PER_FRAME}")));
        assert!(d.contains(&format!("[\"frame\",{}]", C64::MEMORY_MAX)));
        assert!(d.contains(&format!("[\"color\",{COLOUR_SIZE}]")));
        assert_eq!(d.matches('{').count(), d.matches('}').count());
        assert_eq!(d.matches('[').count(), d.matches(']').count());
        assert!(!d.contains("\"jam\""), "not listed");
        let ids = ["irq", "nmi", "vicreg:20", "raster:100", "badline", "sidreg:18", "gate:1", "cia1:D", "cia2:0"];
        for id in ids.into_iter().chain(["underflow:1A", "bank"]) {
            assert!(Breakpoint::parse(id).is_ok(), "{id}");
            assert!(d.contains(&format!("\"id\":\"{}\"", id.split(':').next().unwrap())), "{id}");
        }
        for space in ["frame", "vic", "color"] {
            assert!(C64::spaces().contains(&space));
        }
        assert_eq!(<C64 as Debuggable>::SAMPLE_CYCLES * 44_784, 985_248);
    }

    #[test]
    fn every_path_in_the_description_is_in_the_state() {
        // JSR $C006; JMP *; $C006: RTS
        let code = [0x20, 0x06, 0xC0, 0x4C, 0x03, 0xC0, 0x60];
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        let mut s = Session::new(m, &[]);
        while s.t.m.retired() != Some(0xC000) {
            s.step_cycle(1);
        }
        let n = description_paths::check(C64::DESCRIPTION.unwrap(), &s.state());
        assert!(n > 10, "{n} paths");
        // stopped inside the JSR, returnAt still names the address after it
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        let mut s = Session::new(m, &[]);
        while s.t.m.cpu.running.pc != 0xC000 || s.t.m.cpu.running.cycles < 3 {
            s.step_cycle(1);
        }
        let state = description_paths::json(&s.state());
        let after = description_paths::at(&state, "cpu.instr.after").unwrap();
        assert!(matches!(after, description_paths::Json::Str(a) if a == "C003"), "{after:?}");
    }
}
