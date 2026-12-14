//! The Apple II's state at the cursor as JSON, for the debugger's right column and VS Code:
//!
//! - `machine` ("apple2"), `cycle`, `frame` (frames whose picture is complete), `scanline` (0-191 the
//!   picture, 192-261 vertical blanking), `h` (the cycle in the line, 0 the long one, 1-64),
//!   `float` (the floating bus: the byte the video fetched last, what a soft switch reads);
//! - `cpu`: the 6502 (`mos6502::debug::cpu_json`);
//! - `video`: `mode` ("text", "lo-res" or "hi-res", "+ text" when mixed), the switches (`text`,
//!   `mixed`, `page`, `hires`), `annunciators`, `flash` (flashing characters shown inverse), and
//!   `scanner`: its counters (`h`, `v`, hex), `line`, `cycle`, the `address` it reads, the `byte`
//!   it read, `visible`, `hbl`, `vbl`;
//! - `speaker`: the cone's `level`, the `output` (the filter's), `toggles` in this frame and in the
//!   last (`last_frame`), the cycle of the `last_toggle`;
//! - `keyboard`: the `latch` as KBD reads it, the `strobe`, the `key`;
//! - `program`: the `load` address and `length`; `rom`: "stub" or "apple".

use super::keyboard::key_text;
use super::Apple2;
use crate::json::{arr, obj, str};
use crate::mos6502::debug::{cpu_json, h2, h4};

fn b(v: bool) -> String {
    v.to_string()
}

impl Apple2 {
    /// The display mode by name: the switches as the scanner's line uses them.
    pub fn mode_name(&self) -> String {
        let v = &self.bus.video;
        let graphics = if v.hires { "hi-res" } else { "lo-res" };
        match (v.text, v.mixed) {
            (true, _) => "text".into(),
            (false, false) => graphics.into(),
            (false, true) => format!("{graphics} + text"),
        }
    }

    /// The state as a JSON object; `line_of` gives the source file and line of an address.
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let bus = &self.bus;
        let v = &bus.video;
        let cpu = cpu_json(&self.cpu, line_of, &|a| bus.peek_at(a));
        let scanner = obj(&[
            ("h", h2(v.h)),
            ("v", format!("\"{:03X}\"", v.v)),
            ("line", v.line().to_string()),
            ("cycle", v.hpos().to_string()),
            ("address", h4(v.address())),
            ("byte", h2(v.byte)),
            ("visible", b(v.column().is_some())),
            ("hbl", b(v.hbl())),
            ("vbl", b(v.vbl())),
        ]);
        let video = obj(&[
            ("mode", str(&self.mode_name())),
            ("text", b(v.text)),
            ("mixed", b(v.mixed)),
            ("page", if v.page2 { "2" } else { "1" }.into()),
            ("hires", b(v.hires)),
            ("annunciators", arr((0..4).map(|n| b(v.annunciators >> n & 1 != 0)))),
            ("flash", b(v.mode() & super::video::MODE_FLASH != 0)),
            ("scanner", scanner),
        ]);
        let s = &bus.speaker;
        let speaker = obj(&[
            ("level", b(s.level)),
            ("output", s.output().to_string()),
            ("toggles", s.toggles.to_string()),
            ("last_frame", s.frame_toggles.to_string()),
            ("last_toggle", s.last_toggle.map_or_else(|| "null".into(), |c| c.to_string())),
        ]);
        let k = &bus.keyboard;
        let keyboard = obj(&[("latch", h2(k.data())), ("strobe", b(k.strobe)), ("key", str(&key_text(k.code)))]);
        obj(&[
            ("machine", str("apple2")),
            ("cycle", bus.cycle.to_string()),
            ("frame", v.frame_count.to_string()),
            ("scanline", v.line().to_string()),
            ("h", v.hpos().to_string()),
            ("float", h2(v.byte)),
            ("cpu", cpu),
            ("video", video),
            ("speaker", speaker),
            ("keyboard", keyboard),
            ("program", obj(&[("load", h4(self.load)), ("length", self.length.to_string())])),
            ("rom", str(if bus.real_rom { "apple" } else { "stub" })),
        ])
    }
}

#[cfg(test)]
mod tests {
    use crate::apple2::tests::{bin, STUB_CYCLES};
    use crate::apple2::Apple2;
    use crate::{Machine, Trace};

    #[test]
    fn the_state_has_every_part() {
        // BIT TXTCLR; BIT MIXSET; BIT HIRES; JSR $0812; JMP *; $0812: RTS
        let code = [0x2C, 0x50, 0xC0, 0x2C, 0x53, 0xC0, 0x2C, 0x57, 0xC0, 0x20, 0x12, 0x08, 0x4C, 0x0F, 0x08, 0x60];
        let mut m = Apple2::new(&bin(&code), None, None).unwrap();
        m.input(0, b'k' as u32);
        let mut t = Trace::default();
        while m.retired() != Some(0x080C) {
            m.tick(&mut t);
        }
        let s = m.state_json(&|pc| (pc == 0x080C).then(|| ("main.s".to_string(), 7)));
        let cycle = STUB_CYCLES + 4 * 3 + 6;
        assert!(s.starts_with(&format!("{{\"machine\":\"apple2\",\"cycle\":{cycle},\"frame\":0,\"scanline\":")), "{s}");
        let retired = r#""retired":{"pc":"080C","text":"JSR $0812","after":"080F","file":"main.s","line":7}"#;
        assert!(s.contains(retired), "{s}");
        for key in [
            "\"video\":{\"mode\":\"hi-res + text\",\"text\":false,\"mixed\":true,\"page\":1,\"hires\":true,",
            "\"annunciators\":[false,false,false,false]",
            "\"scanner\":{\"h\":",
            "\"speaker\":{\"level\":false,\"output\":0,\"toggles\":0,\"last_frame\":0,\"last_toggle\":null}",
            "\"keyboard\":{\"latch\":\"CB\",\"strobe\":true,\"key\":\"'K'\"}",
            "\"program\":{\"load\":\"0803\",\"length\":16},\"rom\":\"stub\"}",
        ] {
            assert!(s.contains(key), "{key} in {s}");
        }
        assert_eq!(s.matches('{').count(), s.matches('}').count());
    }
}
