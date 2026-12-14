//! The Atari 2600's state at the cursor as JSON, for the debugger's right column and VS Code:
//!
//! - `machine` ("atari2600"), `cycle`, `frame` (frames ended), `scanline` (the frame's row), `clock`
//!   (the colour clock the TIA runs next, 0-227), `open` (the data bus's last byte);
//! - `cpu`: the 6507 (`mos6502::debug::cpu_json`);
//! - `tia`: the registers decoded (`vsync`, `vblank`, `nusiz`, the colours, `ctrlpf`, `pf`,
//!   `grp` new and old, the enables, `hm` with each object's motion, `vdel`, `resmp`), `objects`
//!   (each one's position, counter and HMOVE latch), `beam` (clock, line, pixel, HBLANK and its
//!   end, WSYNC), `collisions` (the latches and their names), `hmove` (the latch and the compare
//!   clock), `pending` (a write waiting for its clock) and `regs`, the 64 write registers raw;
//! - `audio`: each channel's AUDC (and its waveform's name), AUDF, AUDV, the divider, the polys,
//!   the waveform's bit and level;
//! - `riot`: the timer, its interval, the cycles to its next decrement, the flags, the ports
//!   (their pins, output and direction registers);
//! - `input`: the joysticks and switches as the input ports hold them.

use super::lanes::{
    collision_names, colour_text, ctrlpf_text, joystick_text, line_kind, motion, nusiz_text, position, switches_text,
    OBJECTS,
};
use super::tia::audio::{AUDC0, AUDF0, AUDV0, MODES};
use super::tia::reg;
use super::timing::HBLANK_CLOCKS;
use super::Atari2600;
use crate::json::{arr, obj, str};
use crate::mos6502::debug::{cpu_json, h2, h4};

fn b(v: bool) -> String {
    v.to_string()
}

impl Atari2600 {
    /// The state as a JSON object; `line_of` gives the source file and line of an address.
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let bus = &self.bus;
        let t = &bus.tia;
        let r = |a: u8| t.regs[a as usize];
        let cpu = cpu_json(&self.cpu, line_of, &|a| bus.peek_at(a));
        let pair = |a: u8, f: &dyn Fn(u8) -> String| arr([f(r(a)), f(r(a + 1))]);
        let registers = obj(&[
            ("vsync", b(r(reg::VSYNC) & 2 != 0)),
            ("vblank", b(r(reg::VBLANK) & 2 != 0)),
            ("latch_fire", b(r(reg::VBLANK) & 0x40 != 0)),
            ("nusiz", pair(reg::NUSIZ0, &|v| str(&nusiz_text(v)))),
            (
                "colours",
                obj(&[
                    ("p0", h2(r(reg::COLUP0))),
                    ("p1", h2(r(reg::COLUP1))),
                    ("pf", h2(r(reg::COLUPF))),
                    ("bk", h2(r(reg::COLUBK))),
                    ("bk_text", str(&colour_text(r(reg::COLUBK)))),
                ]),
            ),
            ("ctrlpf", str(&ctrlpf_text(r(reg::CTRLPF)))),
            ("refp", pair(reg::REFP0, &|v| b(v & 8 != 0))),
            ("pf", arr([h2(r(reg::PF0)), h2(r(reg::PF1)), h2(r(reg::PF2))])),
            ("grp_new", arr(t.grp_new.iter().map(|&v| h2(v)))),
            ("grp_old", arr(t.grp_old.iter().map(|&v| h2(v)))),
            ("enam", pair(reg::ENAM0, &|v| b(v & 2 != 0))),
            ("enabl", obj(&[("new", b(t.enabl_new)), ("old", b(t.enabl_old))])),
            (
                "hm",
                obj(&OBJECTS
                    .iter()
                    .enumerate()
                    .map(|(o, n)| (*n, motion(r(reg::HMP0 + o as u8)).to_string()))
                    .collect::<Vec<_>>()),
            ),
            (
                "vdel",
                obj(&[
                    ("p0", b(r(reg::VDELP0) & 1 != 0)),
                    ("p1", b(r(0x26) & 1 != 0)),
                    ("bl", b(r(reg::VDELBL) & 1 != 0)),
                ]),
            ),
            ("resmp", pair(reg::RESMP0, &|v| b(v & 2 != 0))),
        ]);
        let objects = arr(OBJECTS.iter().enumerate().map(|(o, n)| {
            let ob = &t.objects[o];
            obj(&[
                ("name", str(n)),
                ("position", position(t, o).to_string()),
                ("count", ob.count.to_string()),
                ("armed", b(ob.armed)),
                ("moving", b(ob.moving)),
            ])
        }));
        let pixel = if t.hclock >= HBLANK_CLOCKS { (t.hclock - HBLANK_CLOCKS).to_string() } else { "null".into() };
        let beam = obj(&[
            ("clock", t.hclock.to_string()),
            ("line", t.line.to_string()),
            ("line_kind", str(line_kind(r(reg::VSYNC) & 2 != 0, r(reg::VBLANK) & 2 != 0))),
            ("pixel", pixel),
            ("hblank", b(t.hblank)),
            ("hblank_end", t.hblank_end.to_string()),
            ("wsync", b(t.wsync)),
        ]);
        let collisions = obj(&[
            ("latches", arr(t.collisions.iter().map(|&v| h2(v)))),
            ("set", arr(collision_names(&t.collisions).into_iter().map(str))),
        ]);
        let hmove = obj(&[
            ("latch", b(t.hmove_latch)),
            ("clock", t.hmove_clock.map_or_else(|| "null".into(), |c| c.to_string())),
        ]);
        let pending = t.pending.map_or_else(|| "null".into(), |(a, v)| obj(&[("reg", h2(a)), ("value", h2(v))]));
        let tia = obj(&[
            ("registers", registers),
            ("objects", objects),
            ("beam", beam),
            ("collisions", collisions),
            ("hmove", hmove),
            ("pending", pending),
            ("fire_latch", arr(t.fire_latch.iter().map(|&l| b(l)))),
            ("regs", arr(t.regs.iter().map(|&v| h2(v)))),
        ]);
        let channels = arr(t.audio.channels.iter().enumerate().map(|(n, ch)| {
            let audc = t.regs[AUDC0 + n] & 15;
            let audv = t.regs[AUDV0 + n] & 15;
            obj(&[
                ("audc", audc.to_string()),
                ("mode", str(MODES[audc as usize])),
                ("audf", (t.regs[AUDF0 + n] & 31).to_string()),
                ("audv", audv.to_string()),
                ("divider", ch.divider.to_string()),
                ("prescale", ch.prescale.to_string()),
                ("poly4", h2(ch.poly4)),
                ("poly5", h2(ch.poly5)),
                ("poly9", h4(ch.poly9)),
                ("div31", ch.div31.to_string()),
                ("bit", b(ch.out)),
                ("level", ch.level(audv).to_string()),
            ])
        }));
        let audio = obj(&[("channels", channels), ("level", t.audio.level(&t.regs).to_string())]);
        let ri = &bus.riot;
        let riot = obj(&[
            ("timer", h2(ri.timer)),
            ("interval", ri.interval.to_string()),
            ("prescale", ri.prescale.to_string()),
            ("expired", b(ri.expired)),
            ("flag", b(ri.flag)),
            ("pa7_flag", b(ri.pa7_flag)),
            ("pa7_edge", str(if ri.pa7_rising { "rising" } else { "falling" })),
            ("swcha", h2(ri.port_a(&bus.input))),
            ("swacnt", h2(ri.ddra)),
            ("ora", h2(ri.ora)),
            ("swchb", h2(ri.port_b(&bus.input))),
            ("swbcnt", h2(ri.ddrb)),
            ("orb", h2(ri.orb)),
        ]);
        let i = &bus.input;
        let input = obj(&[
            ("joysticks", h4(i.joysticks)),
            ("joystick0", str(&joystick_text(i.joysticks & 0xFF))),
            ("joystick1", str(&joystick_text(i.joysticks >> 8))),
            ("switches", h2(i.switches)),
            ("switches_text", str(&switches_text(i.switches))),
        ]);
        obj(&[
            ("machine", str("atari2600")),
            ("cycle", bus.cycle.to_string()),
            ("frame", t.frame_count.to_string()),
            ("scanline", t.line.to_string()),
            ("clock", t.hclock.to_string()),
            ("open", h2(bus.open)),
            ("cpu", cpu),
            ("tia", tia),
            ("audio", audio),
            ("riot", riot),
            ("input", input),
        ])
    }
}

#[cfg(test)]
mod tests {
    use crate::atari2600::tests::rom;
    use crate::atari2600::Atari2600;
    use crate::{Machine, Trace};

    #[test]
    fn the_state_has_every_part() {
        // JSR $F010; ... $F010: LDA #$90; RTS
        let mut code = vec![0x20, 0x10, 0xF0, 0x4C, 0x03, 0xF0];
        code.resize(0x10, 0xEA);
        code.extend([0xA9, 0x90, 0x60]);
        let mut m = Atari2600::new(&rom(&code)).unwrap();
        let mut t = Trace::default();
        while m.retired() != Some(0xF000) {
            m.tick(&mut t);
        }
        let s = m.state_json(&|pc| (pc == 0xF000).then(|| ("main.s".to_string(), 3)));
        assert!(s.starts_with("{\"machine\":\"atari2600\",\"cycle\":13,\"frame\":0,\"scanline\":0,\"clock\":39,"), "{s}");
        let retired = r#""retired":{"pc":"F000","text":"JSR $F010","after":"F003","file":"main.s","line":3}"#;
        assert!(s.contains(retired), "{s}");
        for key in [
            "\"tia\":{\"registers\":{\"vsync\":false",
            "\"objects\":[{\"name\":\"P0\",\"position\":",
            "\"beam\":{\"clock\":39,\"line\":0,\"line_kind\":\"visible\",\"pixel\":null,\"hblank\":true",
            "\"collisions\":{\"latches\":[\"00\",",
            "\"hmove\":{\"latch\":false,\"clock\":null}",
            "\"audio\":{\"channels\":[{\"audc\":0,\"mode\":\"set to 1\"",
            "\"riot\":{\"timer\":",
            "\"input\":{\"joysticks\":\"0000\"",
            "\"regs\":[\"00\",",
        ] {
            assert!(s.contains(key), "{key} in {s}");
        }
        assert_eq!(s.matches('{').count(), s.matches('}').count());
    }
}
