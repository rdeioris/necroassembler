//! The Master System and the Game Gear as the debugger's session sees them.
//!
//! **Line keys.** One Z80 address holds different code in different banks, so the line table is
//! keyed by where an instruction's bytes come from, not by its address: a listing line below
//! $C000 by its ROM offset (the listing's `offset`: the bytes' place in the cartridge), a line at
//! $C000 or above (code assembled to run in RAM) by [`RAM_KEY`] | its address in $C000-$DFFF (the
//! mirror at $E000 folded onto it). ROM offsets stay below 16 MiB, so the two never collide. The
//! machine computes the key of the instruction it shows from where its opcode was fetched
//! (`line_key_of`), so `line_key` is the identity. Code in the cartridge RAM has no key: the
//! listing can't say what was copied there.

use super::breakpoint::Breakpoint;
use super::mapper::Source;
use super::vdp::render::FB_SIZE;
use super::Sms;
use crate::session::Line;
use crate::{Debuggable, Lane};

/// The line keys of code in RAM: this | its address in $C000-$DFFF.
pub const RAM_KEY: u32 = 0x0100_0000;

/// The line key of an instruction whose bytes come from `src`.
pub fn line_key_of(src: Source) -> Option<u32> {
    match src {
        Source::Rom(o) => Some(o),
        Source::Ram(o) => Some(RAM_KEY | 0xC000 | (o as u32 & 0x1FFF)),
        Source::CartRam(_) | Source::None => None,
    }
}

impl Debuggable for Sms {
    const TARGET: &'static str = "sms";
    /// Z80 instructions are 1 to 4 bytes: every byte of a line is keyed.
    const CODE_STEP: u32 = 1;
    /// About 28 ms of Master System time; the events window and the search budget are the other
    /// machines' (the spec's starting point, to be tuned if a frame replays too slowly).
    const SNAPSHOT_EVERY: u64 = 100_000;
    const EVENTS_MAX: u64 = 500_000;
    const FIND_BUDGET: u64 = crate::timeline::FIND_BUDGET;
    /// The YM2413's sample: 72 T-states (the PSG mixed in), with or without the FM unit.
    const SAMPLE_CYCLES: u64 = super::sound::SAMPLE_TICKS;
    /// As the Mega Drive's (see there), for the Z80 that returns through the stack. `frames`: the
    /// instruction that retired (where a breakpoint or a step stops) and the one running.
    /// `lineBreak: "rom"`: a source line's breakpoint is `rom:` and its offset in the cartridge
    /// (one address holds code of several banks), but `pc:` and its address for code assembled to
    /// run from RAM, at `lineBreakRomBelow` ($C000) or above (keyed by address). `step`: a call (`CALL`, `RST`) runs to
    /// `returnAt`, the address after it; Step Out runs to a `return:SP` breakpoint with SP from
    /// `returnStack`, or, stopped on a return, steps once. `memory` is the Z80's 64 KB, read
    /// little-endian; `chunk` is an NTSC frame. The VDP view draws from VRAM, CRAM (64 bytes on
    /// the Game Gear, 32 read on the Master System) and the frame buffer; `disassembly`: the state
    /// path of the PC the Z80 window disassembles around. The audio log: 72 T-states a sample,
    /// 3,579,545 / 72 = 49,716 Hz on NTSC (the state's `audiorate` gives PAL's 49,262).
    const DESCRIPTION: Option<&'static str> = Some(concat!(
        r#"{"machine":"sms","#,
        r#""frames":[{"name":"retired","key":"cpu.retired"},{"name":"running","key":"cpu.instr"}],"#,
        r#""status":{"cycle":"cycle","frame":"frame","line":"scanline"},"#,
        r#""scopes":[{"name":"Z80","keys":["cpu"]},{"name":"Mapper","keys":["mapper","memctl"]},"#,
        r#"{"name":"VDP","keys":["vdp"]},{"name":"PSG","keys":["sound.psg"]},{"name":"YM2413","keys":["sound.fm","sound.control"]},"#,
        r#"{"name":"Pad","keys":["pad","ioctl"]},{"name":"Status","keys":["options","frame","scanline","pixel","audiorate"]}],"#,
        r#""breakpoints":[{"id":"unmapped","label":"Unmapped access","default":true},"#,
        r#"{"id":"vdplost","label":"VDP access lost","default":true},"#,
        r#"{"id":"int","label":"Interrupt taken"},{"id":"nmi","label":"NMI taken (Pause)"},"#,
        r#"{"id":"vdpint","label":"VDP interrupt raised","condition":"frame or line"},"#,
        r#"{"id":"vdpreg","label":"VDP register write","condition":"VDP register, 00-0A (hex)"},"#,
        r#"{"id":"mapper","label":"Mapper register write"},{"id":"fmkey","label":"YM2413 key on"},"#,
        r#"{"id":"read","label":"Memory read","condition":"Z80 addresses, A-B (hex)"},"#,
        r#"{"id":"write","label":"Memory write","condition":"Z80 addresses, A-B (hex)"},"#,
        r#"{"id":"in","label":"Port read","condition":"Ports, P or P-P (hex)"},"#,
        r#"{"id":"out","label":"Port write","condition":"Ports, P or P-P (hex)"}],"#,
        r#""lineBreak":"rom","lineBreakRomBelow":49152,"#,
        r#""step":{"call":"^(CALL|RST)","returnAt":"cpu.retired.after","return":"^(RET|RETI|RETN)","returnStack":"cpu.sp"},"#,
        r#""memory":"cpu","endian":"little","chunk":59736,"#,
        r#""views":["vdp","z80","sound","pad","timeline"],"#,
        r#""memories":{"vdp":[["vram",16384],["cram",64],["frame",214092]]},"#,
        r#""disassembly":{"z80":"cpu.instr.pc"},"#,
        r#""audio":{"cycles":72,"rate":49716}}"#
    ));
    /// The frame buffer's size, the largest space.
    const MEMORY_MAX: u32 = FB_SIZE as u32;
    fn lanes() -> Vec<Lane> {
        super::lanes()
    }
    /// The keys are made by `listing_key` and `line_key_of`: left as they are.
    fn line_key(key: u32) -> u32 {
        key
    }
    /// A line below $C000 by its ROM offset, one at $C000 or above by `RAM_KEY` (module doc).
    fn listing_key(l: &Line, k: u32) -> u32 {
        let addr = l.address.wrapping_add(k);
        if (0xC000..0x1_0000).contains(&addr) {
            RAM_KEY | 0xC000 | (addr & 0x1FFF)
        } else {
            l.offset.wrapping_add(k)
        }
    }
    /// "cpu" is the Z80's 64 KB as it sees them now, without side effects (the mapper's banks,
    /// port $3E's enables; its registers read the RAM under them; ports are not memory); "rom" the
    /// cartridge by offset; "ram" the 8 KB; "cartram" the cartridge's 32 KB; the others are offsets
    /// into VRAM, CRAM and the frame buffer.
    fn spaces() -> &'static [&'static str] {
        &["cpu", "rom", "ram", "cartram", "vram", "cram", "frame"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        let s = &self.sys;
        let mem = match space {
            "cpu" => return if a < 0x1_0000 { s.peek(a as u16) } else { 0 },
            "rom" => return s.rom.get(a as usize).copied().unwrap_or(0),
            "ram" => &s.ram,
            "cartram" => &s.cart_ram,
            "vram" => &s.vdp.vram,
            "cram" => &s.vdp.cram,
            "frame" => &s.vdp.frame,
            _ => return 0,
        };
        mem.bytes().get(a as usize).copied().unwrap_or(0)
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        Sms::state_json(self, line_of)
    }
    /// The list replaces the breakpoints; the views add `unmapped` and `vdplost` themselves. A
    /// `step` in it is one-shot: the machine drops it once an instruction has retired.
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sms::timing::{audio_rate, ticks_per_frame};
    use crate::sms::{Options, Video};

    fn rom() -> Vec<u8> {
        let mut rom: Vec<u8> = (0..0x10000u32).map(|k| (k / 0x4000) as u8 * 0x10 + 1).collect();
        rom[0..2].copy_from_slice(&[0x18, 0xFE]);
        rom
    }

    fn peek(m: &Sms, space: &str, a: u32) -> u8 {
        <Sms as Debuggable>::peek(m, space, a)
    }

    #[test]
    fn every_space_reads_its_memory() {
        let mut m = Sms::new(&rom(), Options::default()).unwrap();
        m.sys.ram.write8(0x10, 0xAB);
        m.sys.cart_ram.write8(0x4001, 0xCD);
        m.sys.vdp.vram.write8(0x3FFF, 0x12);
        m.sys.vdp.cram.write8(31, 0x3F);
        m.sys.vdp.frame.write8(FB_SIZE - 1, 0x66);
        assert_eq!(peek(&m, "cpu", 0), 0x18);
        assert_eq!(peek(&m, "cpu", 0x8000), 0x21, "slot 2 shows bank 2");
        assert_eq!(peek(&m, "cpu", 0xC010), 0xAB);
        assert_eq!(peek(&m, "cpu", 0xE010), 0xAB, "the RAM's mirror");
        assert_eq!(peek(&m, "cpu", 0xFFFF), 2, "the mapper's register reads the RAM under it");
        assert_eq!(peek(&m, "cpu", 0x1_0000), 0, "past the Z80's 64 KB");
        assert_eq!(peek(&m, "rom", 0xC000), 0x31);
        assert_eq!(peek(&m, "rom", 0x1_0000), 0, "past the ROM");
        assert_eq!(peek(&m, "ram", 0x10), 0xAB);
        assert_eq!(peek(&m, "cartram", 0x4001), 0xCD);
        assert_eq!(peek(&m, "vram", 0x3FFF), 0x12);
        assert_eq!(peek(&m, "cram", 31), 0x3F);
        assert_eq!(peek(&m, "cram", 32), 0, "32 bytes on the Master System");
        assert_eq!(peek(&m, "frame", FB_SIZE as u32 - 1), 0x66);
        assert_eq!(peek(&m, "nothing", 0), 0);
        assert_eq!(Sms::MEMORY_MAX, 214_092);
        // cartridge RAM in slot 2
        m.sys.mapper.regs[0] = 0x0C;
        assert_eq!(peek(&m, "cpu", 0x8001), 0xCD, "its bank 1");
    }

    #[test]
    fn rom_lines_key_by_offset_and_ram_lines_by_address() {
        let line = |address, offset| Line { file: "a.s".into(), line: 1, address, offset, length: 3, origin: None };
        assert_eq!(Sms::listing_key(&line(0x8000, 0xC000), 2), 0xC002, "bank 3 at slot 2");
        assert_eq!(Sms::listing_key(&line(0x0100, 0x0100), 0), 0x0100);
        assert_eq!(Sms::listing_key(&line(0xC100, 0x2000), 1), RAM_KEY | 0xC101, "code that runs in RAM");
        assert_eq!(Sms::listing_key(&line(0xE100, 0x2000), 0), RAM_KEY | 0xC100, "the mirror folded");
        assert_eq!(line_key_of(Source::Rom(0xC002)), Some(0xC002));
        assert_eq!(line_key_of(Source::Ram(0x101)), Some(RAM_KEY | 0xC101));
        assert_eq!(line_key_of(Source::CartRam(0)), None);
        assert_eq!(Sms::line_key(RAM_KEY | 0xC101), RAM_KEY | 0xC101, "the identity");
        assert!(0x40_0000 < RAM_KEY, "a 4 MB cartridge's offsets stay below the RAM's keys");
    }

    #[test]
    fn the_description_gives_the_audio_logs_rate_and_a_frame_a_chunk() {
        let d = Sms::DESCRIPTION.unwrap();
        assert_eq!(Sms::SAMPLE_CYCLES, 72);
        let rate = audio_rate(Video::Ntsc);
        assert!(d.contains(&format!(r#""audio":{{"cycles":{},"rate":{rate}}}"#, Sms::SAMPLE_CYCLES)), "{d}");
        assert!(d.contains(&format!(r#""chunk":{},"#, ticks_per_frame(Video::Ntsc))), "{d}");
    }

    #[test]
    fn the_description_is_what_vs_code_needs() {
        let d = Sms::DESCRIPTION.unwrap();
        assert!(d.starts_with(r#"{"machine":"sms","#) && d.ends_with('}'), "{d}");
        assert_eq!(d.matches('{').count(), d.matches('}').count());
        assert_eq!(d.matches('[').count(), d.matches(']').count());
        for scope in ["Z80", "Mapper", "VDP", "PSG", "YM2413", "Pad", "Status"] {
            assert!(d.contains(&format!(r#"{{"name":"{scope}","keys":["#)), "the {scope} scope");
        }
        assert!(d.contains(r#""lineBreak":"rom","lineBreakRomBelow":49152,"#), "{d}");
        assert!(d.contains(r#""views":["vdp","z80","sound","pad","timeline"]"#), "{d}");
        assert!(d.contains(r#""step":{"call":"^(CALL|RST)","returnAt":"cpu.retired.after""#), "{d}");
        assert!(d.contains(r#""returnStack":"cpu.sp""#), "{d}");
        assert!(d.contains(r#""memory":"cpu","endian":"little""#), "{d}");
        assert!(Breakpoint::parse("return:0000DFEE").is_ok(), "the breakpoint Step Out sets");
        assert!(Breakpoint::parse("rom:01A2C0").is_ok(), "the gutter's");
        // every breakpoint it offers parses, with a condition where it asks for one
        let offered = [
            ("unmapped", ""),
            ("vdplost", ""),
            ("int", ""),
            ("nmi", ""),
            ("vdpint", "frame"),
            ("vdpreg", "01"),
            ("mapper", ""),
            ("fmkey", ""),
            ("read", "C000-C0FF"),
            ("write", "C000-C0FF"),
            ("in", "7E-7F"),
            ("out", "BF"),
        ];
        for (id, condition) in offered {
            assert!(d.contains(&format!(r#"{{"id":"{id}","label":"#)), "{id} offered");
            let spec = if condition.is_empty() { id.to_string() } else { format!("{id}:{condition}") };
            assert!(Breakpoint::parse(&spec).is_ok(), "{spec}");
        }
        assert_eq!(d.matches(r#"{"id":"#).count(), offered.len(), "no other breakpoint");
        assert_eq!(d.matches(r#""default":true"#).count(), 2, "unmapped and vdplost");
        // the VDP view's memories are spaces it can read, none larger than MEMORY_MAX
        for (space, size) in [("vram", 16384), ("cram", 64), ("frame", 214_092)] {
            assert!(d.contains(&format!(r#"["{space}",{size}]"#)), "{space}");
            assert!(<Sms as Debuggable>::spaces().contains(&space) && size <= Sms::MEMORY_MAX);
        }
        // the state paths it names are in the state
        let s = Sms::new(&rom(), Options::default()).unwrap().state_json(&|_| None);
        for key in ["\"cpu\":", "\"instr\":", "\"retired\":", "\"sp\":", "\"scanline\":", "\"frame\":", "\"psg\":"] {
            assert!(s.contains(key), "{key} in {s}");
        }
    }

    #[test]
    fn breakpoints_are_replaced_by_the_list() {
        let mut m = Sms::new(&rom(), Options::default()).unwrap();
        m.set_breakpoints(&["rom:00C000".to_string(), "step".to_string()]).unwrap();
        assert_eq!(m.breakpoints, [Breakpoint::Rom(0xC000), Breakpoint::Step]);
        let e = m.set_breakpoints(&["int".to_string(), "nonsense".to_string()]).unwrap_err();
        assert!(e.contains("'nonsense'"), "{e}");
        assert_eq!(m.breakpoints, [Breakpoint::Rom(0xC000), Breakpoint::Step], "nothing changed");
    }
}
