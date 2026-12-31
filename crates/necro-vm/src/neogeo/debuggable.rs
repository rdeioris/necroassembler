//! The Neo Geo as the debugger's session sees it.
//!
//! **Line keys.** Code in the P ROM's banks shares its addresses, so a line of the ROM is keyed by its offset
//! in the P ROM (the listing's `offset`: P comes first there), and code assembled to run in work RAM by
//! [`RAM_KEY`] | its address in the first 64 KB. The machine makes the key of the instruction it shows from
//! where its opcode is (`key_of`), so `line_key` is the identity.

use super::breakpoint::Breakpoint;
use super::lspc::FRAME_BYTES;
use super::NeoGeo;
use crate::session::Line;
use crate::{Debuggable, Lane};

/// The keys of code in work RAM: this | its address, $100000-$10FFFF.
pub const RAM_KEY: u32 = 0x0100_0000;

impl NeoGeo {
    /// The line key of the code at `pc`: none in the system ROM.
    pub fn key_of(&self, pc: u32) -> Option<u32> {
        let pc = pc & 0xFF_FFFF;
        if (0x10_0000..=0x1F_FFFF).contains(&pc) {
            return Some(RAM_KEY | 0x10_0000 | pc & 0xFFFF);
        }
        self.sys.cart.offset(pc).map(|o| o as u32)
    }
}

impl Debuggable for NeoGeo {
    const TARGET: &'static str = "neogeo";
    const CODE_STEP: u32 = 2;
    const SNAPSHOT_EVERY: u64 = 100_000;
    const EVENTS_MAX: u64 = 500_000;
    const FIND_BUDGET: u64 = crate::timeline::FIND_BUDGET;
    const SAMPLE_CYCLES: u64 = super::timing::TICKS_PER_SAMPLE as u64;
    /// The largest read: 1 MB, a bank of the P ROM or as much of the C ROM.
    const MEMORY_MAX: u32 = 0x10_0000;
    /// Line breakpoints are `rom:`, but for code assembled to run in work RAM (`lineBreakRam`), which is `pc:`.
    /// The audio's rate is the AES's: the state's `audiorate` is this machine's.
    const DESCRIPTION: Option<&'static str> = Some(concat!(
        r#"{"machine":"neogeo","#,
        r#""frames":[{"name":"retired","key":"cpu.retired"},{"name":"running","key":"cpu.instr"},{"name":"prefetched","key":"cpu.next"}],"#,
        r#""status":{"cycle":"cycle","frame":"frame","line":"scanline"},"#,
        r#""scopes":[{"name":"68000","keys":["cpu"]},"#,
        r#"{"name":"Status","keys":["options","frame","scanline","pixel","audiorate","irq","watchdog","cart","latch"]},"#,
        r#"{"name":"LSPC","keys":["lspc"]},{"name":"Z80","keys":["z80"]},{"name":"FM","keys":["ym.fm","ym.timers","ym.lfo"]},"#,
        r#"{"name":"SSG","keys":["ym.ssg"]},{"name":"ADPCM","keys":["ym.adpcma","ym.adpcmb"]},"#,
        r#"{"name":"System","keys":["pad","io","card","rtc"]}],"#,
        r#""breakpoints":[{"id":"unmapped","label":"Unmapped access","default":true},"#,
        r#"{"id":"vramfast","label":"VRAM access too soon","default":true},"#,
        r#"{"id":"watchdog","label":"Watchdog ran out","default":true},"#,
        r#"{"id":"exception","label":"Exception"},"#,
        r#"{"id":"irq","label":"Interrupt","condition":"1 vertical blank, 2 timer, 3 reset"},"#,
        r#"{"id":"timer","label":"Timer reached zero"},"#,
        r#"{"id":"read","label":"Memory read","condition":"68000 addresses, A-B (hex)"},"#,
        r#"{"id":"write","label":"Memory write","condition":"68000 addresses, A-B (hex)"},"#,
        r#"{"id":"vram","label":"VRAM write","condition":"VRAM words, A-B (hex)"},"#,
        r#"{"id":"lspcreg","label":"Video register write","condition":"Offset from $3C0000, 00-0E (hex)"},"#,
        r#"{"id":"spriteoverflow","label":"More than 96 sprites on a line"},"#,
        r#"{"id":"bank","label":"P ROM bank chosen"},"#,
        r#"{"id":"latch","label":"System latch write","condition":"The register without REG_, as PALBANK1"},"#,
        r#"{"id":"bios","label":"System call","condition":"Its name, as SYSTEM_IO"},"#,
        r#"{"id":"soundcmd","label":"Sound command"},{"id":"reply","label":"Z80 reply"},{"id":"nmi","label":"Z80 NMI"},"#,
        r#"{"id":"z80pc","label":"Z80 PC","condition":"Z80 address, 0000-FFFF (hex)"},"#,
        r#"{"id":"z80read","label":"Z80 memory read","condition":"Z80 addresses, A-B (hex)"},"#,
        r#"{"id":"z80write","label":"Z80 memory write","condition":"Z80 addresses, A-B (hex)"},"#,
        r#"{"id":"z80bank","label":"Z80 bank chosen"},"#,
        r#"{"id":"fmkey","label":"FM key on"},{"id":"adpcma","label":"ADPCM-A started"},"#,
        r#"{"id":"adpcmb","label":"ADPCM-B started"},{"id":"sampleend","label":"ADPCM sample ended"},"#,
        r#"{"id":"ymreg","label":"YM2610 register write","condition":"Half and register, 000-1FF (hex)"}],"#,
        r#""lineBreak":"rom","lineBreakRam":[1048576,2097152],"#,
        r#""step":{"call":"^(jsr|bsr)","returnAt":"cpu.retired.after","return":"^(rts|rtr|rte)","returnStack":"cpu.a.7"},"#,
        r#""memory":"cpu","endian":"big","chunk":202752,"eventsMax":500000,"#,
        r#""views":["lspc","z80","sound","system","pad","timeline"],"#,
        r#""memories":{"lspc":[["vram",69632],["palette",16384],["frame",405504],["srom",131072]],"#,
        r#""system":[["ram",65536],["card",2048]]},"fixed":["lo","crom","vrom"],"#,
        r#""disassembly":{"z80":"z80.instr.pc"},"#,
        r#""audio":{"cycles":216,"rate":55944}}"#
    ));
    fn lanes() -> Vec<Lane> {
        super::lanes()
    }
    fn line_key(key: u32) -> u32 {
        key
    }
    fn listing_key(l: &Line, k: u32) -> u32 {
        let addr = l.address + k;
        if (0x10_0000..=0x10_FFFF).contains(&addr) {
            RAM_KEY | addr
        } else {
            l.offset + k
        }
    }
    /// The P ROM's: the other ROMs' labels are places in them, not addresses of the 68000's.
    fn lists(&self, l: &Line) -> bool {
        (l.offset as usize) < self.sys.cart.p.len()
    }
    /// "cpu" is the 68000's 24 bits, with no side effect; "rom" the P ROM by offset; "ram" work RAM; "vram"
    /// VRAM's words, two bytes each, high byte first ($8000 at $10000); "palette" both banks; "z80" the
    /// Z80's 64 KB as it sees them; "mrom" the cartridge's sound program; "srom" the fix tiles in use, its
    /// own or the MVS board's; "crom" its sprite tiles; "vrom" its samples, V1 and then V2; "lo" the shrink
    /// table; "backup" the MVS's RAM; "card" the memory card's bytes; "frame" the frame buffer
    /// (`lspc/render.rs`).
    fn spaces() -> &'static [&'static str] {
        &[
            "cpu", "rom", "ram", "vram", "palette", "z80", "mrom", "srom", "crom", "vrom", "lo", "backup", "card",
            "frame",
        ]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        let s = &self.sys;
        let mem: &[u8] = match space {
            "rom" => &s.cart.p,
            "ram" => s.ram.bytes(),
            "vram" => s.lspc.vram.bytes(),
            "palette" => s.lspc.palette.bytes(),
            "z80" => return if a < 0x1_0000 { s.z80_peek(a as u16) } else { 0 },
            "mrom" => &s.cart.m,
            "vrom" => {
                let (v1, a) = (&s.cart.v1, a as usize);
                return v1.get(a).or_else(|| s.cart.v2.get(a - v1.len())).copied().unwrap_or(0);
            }
            "srom" if s.board_fix() => &s.board.sfix,
            "srom" => &s.cart.s,
            "lo" => &s.board.lo,
            "crom" => &s.cart.c,
            "backup" => s.backup.bytes(),
            "card" => s.card.mem.bytes(),
            "frame" => s.lspc.frame_buffer.bytes(),
            _ => return s.peek8(a),
        };
        mem.get(a as usize).copied().unwrap_or(0)
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        NeoGeo::state_json(self, line_of)
    }
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }
}

const _: () = assert!(FRAME_BYTES <= NeoGeo::MEMORY_MAX as usize);

#[cfg(test)]
mod tests {
    use super::super::{timing, Options, Roms};
    use super::*;

    /// The strings that follow `key` in the description.
    fn all<'a>(d: &'a str, key: &str) -> Vec<&'a str> {
        d.split(key).skip(1).map(|s| &s[..s.find('"').unwrap()]).collect()
    }

    fn machine() -> NeoGeo {
        let o = necroassembler::assembler_for("neogeo", &necroassembler::source::StdFs { include_paths: vec![] })
            .unwrap()
            .assemble_source("a.s", " dc.l $10F300,$C00402\n .org $100\n .cartridge start\nstart: bra.s start\n")
            .unwrap_or_else(|f| panic!("{:?}", f.diagnostics));
        NeoGeo::new(&o.bytes, Options::default(), Roms::default()).unwrap()
    }

    #[test]
    fn the_description_is_this_machines() {
        let d = NeoGeo::DESCRIPTION.unwrap();
        let m = machine();
        assert!(d.contains(&format!(r#""chunk":{},"#, timing::TICKS_PER_FRAME)));
        let rate = timing::audio_rate(super::super::Model::Aes);
        assert!(d.contains(&format!(r#""audio":{{"cycles":{},"rate":{rate}}}"#, NeoGeo::SAMPLE_CYCLES)), "{rate}");
        let v = &m.sys.lspc;
        for (space, mem) in [("vram", &v.vram), ("palette", &v.palette), ("frame", &v.frame_buffer)] {
            assert!(d.contains(&format!(r#"["{space}",{}]"#, mem.bytes().len())), "{space}: {}", mem.bytes().len());
        }
        // every key a scope shows is in the state
        let state = m.state_json(&|_| None);
        let keys = d.split(r#""keys":["#).skip(1).flat_map(|s| s[..s.find(']').unwrap()].split(','));
        for key in keys {
            for part in key.trim_matches('"').split('.') {
                assert!(state.contains(&format!("\"{part}\":")), "{key}");
            }
        }
    }

    #[test]
    fn every_offered_breakpoint_parses() {
        for id in all(NeoGeo::DESCRIPTION.unwrap(), r#"{"id":""#) {
            let arg = match id {
                "irq" => ":1",
                "read" | "write" => ":100000-1000FF",
                "vram" => ":8200-83FF",
                "z80read" | "z80write" => ":F800-FFFF",
                "lspcreg" => ":06",
                "latch" => ":PALBANK1",
                "bios" => ":SYSTEM_IO",
                "z80pc" => ":0066",
                "ymreg" => ":028",
                _ => "",
            };
            Breakpoint::parse(&format!("{id}{arg}")).unwrap();
        }
    }

    #[test]
    fn lines_are_keyed_by_the_p_roms_offset_and_ram_by_address() {
        let line = |address, offset| Line { file: "a.s".into(), line: 1, address, offset, length: 4, origin: None };
        assert_eq!(NeoGeo::listing_key(&line(0x20_0010, 0x20_0010), 2), 0x20_0012, "bank 2");
        assert_eq!(NeoGeo::listing_key(&line(0x10_2000, 0x400), 2), RAM_KEY | 0x10_2002);
        let m = machine();
        assert_eq!(m.key_of(0x200), Some(0x200));
        assert_eq!(m.key_of(0x13_2002), Some(RAM_KEY | 0x10_2002), "a mirror of work RAM");
        assert_eq!(m.key_of(0xC0_0402), None);
    }

    #[test]
    fn every_space_reads_its_memory() {
        let mut m = machine();
        let s = &mut m.sys;
        s.ram.write8(0x10, 1);
        s.lspc.vram.write8(0x1_0002, 2);
        s.lspc.palette.write8(0x2001, 3);
        s.z80.ram.write8(5, 4);
        s.backup.write8(6, 5);
        s.card.mem.write8(7, 6);
        s.lspc.frame_buffer.write8(8, 7);
        for (space, at, want) in [
            ("cpu", 0x10_0010, 1),
            ("ram", 0x10, 1),
            ("vram", 0x1_0002, 2),
            ("palette", 0x2001, 3),
            ("z80", 0xF805, 4),
            ("backup", 6, 5),
            ("card", 7, 6),
            ("frame", 8, 7),
            ("rom", 0x101, b'E'),
            ("ram", 0x1_0000, 0),
        ] {
            assert_eq!(<NeoGeo as Debuggable>::peek(&m, space, at), want, "{space}");
        }
        for space in ["mrom", "srom", "crom", "vrom"] {
            <NeoGeo as Debuggable>::peek(&m, space, 0);
            assert_eq!(<NeoGeo as Debuggable>::peek(&m, space, 0xFFF_FFFF), 0, "past {space}'s end");
        }
        assert!(NeoGeo::spaces().contains(&"card"));
    }
}
