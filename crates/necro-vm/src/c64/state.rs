//! The C64's state at the cursor as JSON, for the debugger's right column and VS Code:
//!
//! - `machine` ("c64"), `cycle`, `frame` (frames ended), `scanline` and `h` (the raster line, 0-311,
//!   and the cycle in it, 1-63, that runs next), `float` (the last byte on the data bus);
//! - `cpu`: the 6502 (`mos6502::debug::cpu_json`);
//! - `vic`: `raster` (as $D012 reads it), `compare`, the sequencer (`badline`, `display`,
//!   `den_seen`, `vc`, `vcbase`, `rc`, `vmli`), `ba` and `ba_low` (the cycles it has been low),
//!   `stall` (what holds BA, or null), `access` (the last cycle's two half-cycle accesses: "c
//!   0400", "g 1000", "p0 07F8", "s3 0FC1", "refresh 3FFF", "idle 3FFF", or "cpu"), the interrupts
//!   (`irq`, `irq_latch`, `irq_mask`), the `collisions`, the `border` flip-flops, the registers
//!   decoded (`mode`, `yscroll`, `xscroll`, `rows`, `columns`, `den`; `bank` and, as offsets in it
//!   (the `vic` space), `screen` and `graphics`, which `graphics_rom` says is the character ROM;
//!   the `colours`), the 8 `sprites` (their registers and their counters and flags), and `regs`
//!   ($D000-$D02E as a read gives them);
//! - `sid`: the three `voices` (frequency, Hz, pulse width, waveform, gate, sync, ring, test, the
//!   envelope's level, phase and ADSR), the `filter`, `osc3`, `env3`, `bus` (what the write-only
//!   registers read), `output` (the last sample) and `regs` ($D400-$D418 as written);
//! - `cia1`, `cia2`: the ports (`pra`, `prb`, `ddra`, `ddrb` and the pins' levels `pa`, `pb`), the
//!   timers `ta` and `tb`, the TOD and its alarm, the ICR's `flags`, the `mask`, `irq` (/IRQ low),
//!   `sdr`; and CIA 2's `vic_bank`;
//! - `port`: the 6510's `ddr`, `data`, what $01 reads, LORAM, HIRAM and CHAREN, and what the CPU
//!   sees at $A000, $D000 and $E000;
//! - `input`: the joysticks and the keys down;
//! - `program`: the `load` and `start` addresses and the `length`; `rom`: "stub" or "commodore".

use super::cia::{Cia, Timer, CR_ONESHOT, CR_START};
use super::lanes::{
    area_name, flag_list, joystick_text, keys_down, mode_name, timer_b_input, tod_text, COLOURS, ICR_FLAGS,
};
use super::vic::graphics::mode;
use super::vic::{Access, Stall, Vic};
use super::C64;
use crate::json::{arr, obj, str};
use crate::mos6502::debug::{cpu_json, h2, h4};

fn b(v: bool) -> String {
    v.to_string()
}

/// A 9- or 10-bit value as 3 hex digits.
fn h3(v: u16) -> String {
    format!("\"{v:03X}\"")
}

/// A half-cycle's access, as the state shows it.
pub fn access_text(a: Access) -> String {
    match a {
        Access::None => "cpu".into(),
        Access::Idle(a) => format!("idle {a:04X}"),
        Access::Refresh(a) => format!("refresh {a:04X}"),
        Access::C(a) => format!("c {a:04X}"),
        Access::G(a) => format!("g {a:04X}"),
        Access::P(n, a) => format!("p{n} {a:04X}"),
        Access::S(n, a) => format!("s{n} {a:04X}"),
    }
}

fn colour(c: u8) -> String {
    obj(&[("n", (c & 15).to_string()), ("name", str(COLOURS[c as usize & 15]))])
}

fn vic_json(vic: &Vic, bank: u8) -> String {
    let r = &vic.regs;
    let gmode = mode(r[0x11], r[0x16]);
    let bit = |reg: usize, n: usize| b(r[reg] >> n & 1 != 0);
    let sprites = (0..8).map(|n| {
        let s = &vic.sprites[n];
        obj(&[
            ("x", vic.sprite_x(n).to_string()),
            ("y", r[2 * n + 1].to_string()),
            ("on", bit(0x15, n)),
            ("colour", colour(r[0x27 + n])),
            ("multicolour", bit(0x1C, n)),
            ("xexp", bit(0x1D, n)),
            ("yexp", bit(0x17, n)),
            ("behind", bit(0x1B, n)),
            ("pointer", h2(vic.pointers[n])),
            ("data", h4(vic.pointers[n] as u16 * 64)),
            ("dma", b(s.dma)),
            ("display", b(s.display)),
            ("mc", s.mc.to_string()),
            ("mcbase", s.mcbase.to_string()),
            ("exp_ff", b(s.exp_ff)),
        ])
    });
    let bitmap = gmode & 2 != 0;
    let graphics = if bitmap { (r[0x18] as u16 & 0x08) << 10 } else { (r[0x18] as u16 & 0x0E) << 10 };
    let colours = obj(&[
        ("border", colour(r[0x20])),
        ("background", arr((0..4).map(|i| colour(r[0x21 + i])))),
        ("sprite_multicolour", arr((0..2).map(|i| colour(r[0x25 + i])))),
    ]);
    let stall = match vic.stall {
        Stall::None => "null".into(),
        _ => str(vic.stall_cause()),
    };
    obj(&[
        ("raster", h3(vic.raster())),
        ("line", vic.line.to_string()),
        ("cycle", vic.cycle.to_string()),
        ("compare", h3(vic.compare)),
        ("badline", b(vic.badline)),
        ("display", b(vic.display)),
        ("den_seen", b(vic.den_seen)),
        ("vc", h3(vic.vc)),
        ("vcbase", h3(vic.vcbase)),
        ("rc", vic.rc.to_string()),
        ("vmli", vic.vmli.to_string()),
        ("ba", b(vic.ba())),
        ("ba_low", vic.ba_low.to_string()),
        ("stall", stall),
        ("access", arr(vic.access.iter().map(|&a| str(&access_text(a))))),
        ("irq", b(vic.irq())),
        ("irq_latch", h2(vic.irq_latch)),
        ("irq_mask", h2(r[0x1A] & 15)),
        ("irqs", str(&flag_list(vic.irq_latch, &super::lanes::VIC_IRQS))),
        ("collisions", obj(&[("sprite_sprite", h2(vic.mm_collision)), ("sprite_background", h2(vic.md_collision))])),
        ("border", obj(&[("main", b(vic.border.main)), ("vertical", b(vic.border.vertical))])),
        ("mode", str(mode_name(gmode))),
        ("yscroll", (r[0x11] & 7).to_string()),
        ("xscroll", (r[0x16] & 7).to_string()),
        ("rows", if r[0x11] & 8 != 0 { "25" } else { "24" }.into()),
        ("columns", if r[0x16] & 8 != 0 { "40" } else { "38" }.into()),
        ("den", bit(0x11, 4)),
        ("bank", bank.to_string()),
        ("screen", h4(vic.matrix_base())),
        ("graphics", h4(graphics)),
        ("graphics_rom", b(!bitmap && bank & 1 == 0 && graphics & 0x3000 == 0x1000)),
        ("colours", colours),
        ("sprites", arr(sprites)),
        ("regs", arr((0..0x2F).map(|i| h2(vic.peek(i))))),
    ])
}

fn sid_json(sid: &super::sid::Sid) -> String {
    let voices = (0..3).map(|n| {
        let v = sid.voice_state(n);
        obj(&[
            ("freq", h4(v.freq)),
            ("hz", format!("{:.2}", v.hz)),
            ("pw", h3(v.pw)),
            ("control", h2(v.control)),
            ("waveform", str(&v.waveform)),
            ("gate", b(v.gate)),
            ("sync", b(v.sync)),
            ("ring", b(v.ring)),
            ("test", b(v.test)),
            ("level", v.level.to_string()),
            ("phase", str(v.phase)),
            ("attack", v.adsr[0].to_string()),
            ("decay", v.adsr[1].to_string()),
            ("sustain", v.adsr[2].to_string()),
            ("release", v.adsr[3].to_string()),
        ])
    });
    let f = sid.filter_state();
    let filter = obj(&[
        ("fc", h3(f.fc)),
        ("hz", format!("{:.0}", f.hz)),
        ("resonance", f.resonance.to_string()),
        ("routing", arr((0..4).map(|n| b(f.routing >> n & 1 != 0)))),
        ("mode", str(&f.mode)),
        ("voice3_off", b(f.voice3_off)),
        ("volume", f.volume.to_string()),
    ]);
    obj(&[
        ("voices", arr(voices)),
        ("filter", filter),
        ("osc3", h2(sid.peek(0x1B))),
        ("env3", sid.peek(0x1C).to_string()),
        ("bus", h2(sid.bus_value)),
        ("output", sid.last.to_string()),
        ("regs", arr(sid.regs[..0x19].iter().map(|&v| h2(v)))),
    ])
}

fn timer_json(t: &Timer, b_input: Option<&str>) -> String {
    obj(&[
        ("counter", h4(t.counter)),
        ("latch", h4(t.latch)),
        ("cr", h2(t.cr)),
        ("started", b(t.cr & CR_START != 0)),
        ("running", b(t.running())),
        ("oneshot", b(t.cr & CR_ONESHOT != 0)),
        ("counts", str(b_input.unwrap_or(if t.cr & 0x20 != 0 { "CNT" } else { "φ2" }))),
    ])
}

fn cia_json(c: &Cia, pins: (u8, u8), extra: Vec<(&str, String)>) -> String {
    let mut f = vec![
        ("pra", h2(c.pra)),
        ("prb", h2(c.prb)),
        ("ddra", h2(c.ddra)),
        ("ddrb", h2(c.ddrb)),
        ("pa", h2(pins.0)),
        ("pb", h2(pins.1)),
        ("ta", timer_json(&c.ta, None)),
        ("tb", timer_json(&c.tb, Some(timer_b_input(c.tb.cr)))),
        ("tod", str(&tod_text(c.tod))),
        ("tod_running", b(c.tod_running)),
        ("alarm", str(&tod_text(c.alarm))),
        ("icr", h2(c.icr)),
        ("flags", str(&flag_list(c.icr, &ICR_FLAGS))),
        ("mask", h2(c.mask)),
        ("enabled", str(&flag_list(c.mask, &ICR_FLAGS))),
        ("irq", b(c.irq)),
        ("sdr", h2(c.sdr)),
    ];
    f.extend(extra);
    obj(&f)
}

impl C64 {
    /// The state as a JSON object; `line_of` gives the source file and line of an address.
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let bus = &self.bus;
        let vic = &bus.vic;
        let bank = bus.vic_bank();
        let cpu = cpu_json(&self.cpu, line_of, &|a| bus.peek_at(a));
        let lines = bus.port.lines();
        let [a000, d000, e000] = bus.banking().map(|a| str(area_name(a)));
        let port = obj(&[
            ("ddr", h2(bus.port.ddr)),
            ("data", h2(bus.port.data)),
            ("read", h2(bus.port.read())),
            ("loram", b(lines & 1 != 0)),
            ("hiram", b(lines & 2 != 0)),
            ("charen", b(lines & 4 != 0)),
            ("a000", a000),
            ("d000", d000),
            ("e000", e000),
        ]);
        let k = &bus.keyboard;
        let input = obj(&[
            ("joystick1", str(&joystick_text(k.joystick[0]))),
            ("joystick2", str(&joystick_text(k.joystick[1]))),
            ("keys", arr(keys_down(bus).into_iter().map(str))),
        ]);
        let program = obj(&[("load", h4(self.load)), ("start", h4(self.start)), ("length", self.length.to_string())]);
        obj(&[
            ("machine", str("c64")),
            ("cycle", bus.cycle.to_string()),
            ("frame", vic.frame_count.to_string()),
            ("scanline", vic.line.to_string()),
            ("h", vic.cycle.to_string()),
            ("float", h2(bus.float)),
            ("cpu", cpu),
            ("vic", vic_json(vic, bank)),
            ("sid", sid_json(&bus.sid)),
            ("cia1", cia_json(&bus.cia1, bus.cia1_pins(), vec![])),
            ("cia2", cia_json(&bus.cia2, bus.cia2_pins(), vec![("vic_bank", bank.to_string())])),
            ("port", port),
            ("input", input),
            ("program", program),
            ("rom", str(if self.real_kernal { "commodore" } else { "stub" })),
        ])
    }
}

#[cfg(test)]
mod tests {
    use crate::c64::tests::{prg, to_program};
    use crate::c64::{keyboard, Roms, C64};
    use crate::{Machine, Trace};

    #[test]
    fn the_state_has_every_part() {
        // LDA #$81; STA $D015 (sprites 0 and 7); LDA #$41; STA $D404; JSR $C00E; JMP *; $C00E: RTS
        let code =
            [0xA9, 0x81, 0x8D, 0x15, 0xD0, 0xA9, 0x41, 0x8D, 0x04, 0xD4, 0x20, 0x0F, 0xC0, 0x4C, 0x0D, 0xC0, 0x60];
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        m.input(1, 63 | keyboard::KEY_DOWN);
        m.input(0, 0x10);
        let mut t = Trace::default();
        while m.retired() != Some(0xC00A) {
            m.tick(&mut t);
        }
        let s = m.state_json(&|pc| (pc == 0xC00A).then(|| ("main.s".to_string(), 9)));
        assert!(s.starts_with(&format!("{{\"machine\":\"c64\",\"cycle\":{},\"frame\":", m.cycle())), "{s}");
        let retired = r#""retired":{"pc":"C00A","text":"JSR $C00F","after":"C00D","file":"main.s","line":9}"#;
        assert!(s.contains(retired), "{s}");
        for key in [
            "\"vic\":{\"raster\":",
            "\"mode\":\"standard text\",\"yscroll\":3,\"xscroll\":0,\"rows\":25,\"columns\":40,\"den\":true,\
             \"bank\":0,",
            "\"screen\":\"0400\",\"graphics\":\"1000\",\"graphics_rom\":true,",
            "\"sprites\":[{\"x\":0,\"y\":0,\"on\":true,",
            "\"sid\":{\"voices\":[{\"freq\":\"0000\",\"hz\":0.00,\"pw\":\"000\",\"control\":\"41\",\
             \"waveform\":\"pulse\",\"gate\":true,",
            "\"cia1\":{\"pra\":",
            "\"tod\":\"1:00:00.",
            "\"vic_bank\":0}",
            "\"port\":{\"ddr\":\"2F\",\"data\":\"37\",\"read\":\"37\",\"loram\":true,\"hiram\":true,\"charen\":true,\
             \"a000\":\"BASIC\",\"d000\":\"I/O\",\"e000\":\"KERNAL\"}",
            "\"input\":{\"joystick1\":\"centred\",\"joystick2\":\"fire\",\"keys\":[\"RUN/STOP\"]}",
            "\"program\":{\"load\":\"C000\",\"start\":\"C000\",\"length\":17},\"rom\":\"stub\"}",
        ] {
            assert!(s.contains(key), "{key} in {s}");
        }
        assert_eq!(s.matches('{').count(), s.matches('}').count());
        assert_eq!(s.matches('[').count(), s.matches(']').count());
    }
}
