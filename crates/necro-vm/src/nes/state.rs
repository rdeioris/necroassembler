//! The NES's state at the cursor as JSON, for the debugger's right column and VS Code:
//!
//! - `machine` ("nes"), `cycle`, `frame` (frames begun), `scanline` and `dot` (the dot the PPU runs
//!   next), `open` (the CPU's open bus);
//! - `cpu`: the 6502 (`mos6502::debug::cpu_json`);
//! - `ppu`: PPUCTRL, PPUMASK and PPUSTATUS raw and `decoded`, loopy's `v t x w`, OAMADDR, the read
//!   buffer, the I/O latch, the odd frame, rendering, the NMI line, `fetch` (what the next dot
//!   fetches), the sprites found for the next line and whether sprite 0 is on this one;
//! - `apu`: each channel (`pulse1`, `pulse2`, `triangle`, `noise`, `dmc`), the `frame` counter,
//!   `status` ($4015 as a read would see it) and the registers as last written;
//! - `dma`: the OAM DMA's progress and the DMC's wanted fetch;
//! - `mapper`: its number, its registers, the mirroring;
//! - `pad`: the strobe and each pad's buttons and shift register.

use super::lanes::{buttons_text, ctrl_text, line_kind, mask_text, status_text};
use super::ppu::Ppu;
use super::timing::{DMC_RATES, NOISE_PERIODS, PRE_RENDER_LINE, VISIBLE_LINES};
use super::Nes;
use crate::json::{arr, obj, str};
use crate::mos6502::debug::cpu_json;
use crate::mos6502::Mos6502Bus;

fn h2(v: u8) -> String {
    format!("\"{v:02X}\"")
}

fn h4(v: u16) -> String {
    format!("\"{v:04X}\"")
}

fn b(v: bool) -> String {
    v.to_string()
}

/// What the PPU's dot `dot` of `line` fetches, from the state before it.
pub fn fetch_text(ppu: &Ppu, cart: &super::Cartridge) -> String {
    let (line, dot) = (ppu.line, ppu.dot);
    if !ppu.rendering() || !(line < VISIBLE_LINES || line == PRE_RENDER_LINE) {
        return "idle".into();
    }
    let v = ppu.v;
    let nt = 0x2000 | (v & 0x0FFF);
    let at = 0x23C0 | (v & 0x0C00) | ((v >> 4) & 0x38) | ((v >> 2) & 0x07);
    let pt = |plane: u16| {
        (if ppu.ctrl & 0x10 != 0 { 0x1000 } else { 0 }) | (ppu.bg.tile as u16) << 4 | plane << 3 | (v >> 12) & 7
    };
    let visible = line < VISIBLE_LINES;
    let pair = |d: u16| ((d - 1) % 8) / 2;
    match dot {
        0 => "idle".into(),
        1..=256 | 321..=336 => {
            let bg = match pair(dot) {
                0 => format!("NT {nt:04X} = {:02X}", ppu.mem_read(cart, nt)),
                1 => format!("AT {at:04X}"),
                2 => format!("PT low {:04X}", pt(0)),
                _ => format!("PT high {:04X}", pt(1)),
            };
            match dot {
                1..=64 if visible => format!("{bg}; secondary OAM clear"),
                65..=256 if visible => {
                    let s = &ppu.sprites;
                    format!("{bg}; sprite evaluation, OAM sprite {} byte {}", s.n, s.m)
                }
                _ => bg,
            }
        }
        257..=320 => {
            let (i, sub) = (((dot - 257) / 8) as usize, (dot - 257) % 8);
            match sub / 2 {
                0 => format!("sprite slot {i}: unused NT fetch"),
                1 => format!("sprite slot {i}: unused AT fetch"),
                2 => format!("sprite slot {i}: PT low {:04X}", ppu.sprite_pattern(i)),
                _ => format!("sprite slot {i}: PT high {:04X}", ppu.sprite_pattern(i) + 8),
            }
        }
        _ => format!("NT {nt:04X} (unused)"),
    }
}

impl Nes {
    /// The state as a JSON object; `line_of` gives the source file and line of an address.
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let bus = &self.bus;
        let ppu = &bus.ppu;
        let apu = &bus.apu;
        let cpu = cpu_json(&self.cpu, line_of, &|a| bus.peek(a));
        let ppu_json = obj(&[
            ("ctrl", h2(ppu.ctrl)),
            ("mask", h2(ppu.mask)),
            ("status", h2(ppu.status)),
            (
                "decoded",
                obj(&[
                    ("ctrl", str(&ctrl_text(ppu.ctrl))),
                    ("mask", str(&mask_text(ppu.mask))),
                    ("status", str(&status_text(ppu.status))),
                ]),
            ),
            ("v", h4(ppu.v)),
            ("t", h4(ppu.t)),
            ("x", ppu.x.to_string()),
            ("w", b(ppu.w)),
            ("oam_addr", h2(ppu.oam_addr)),
            ("read_buffer", h2(ppu.read_buffer)),
            ("io", h2(ppu.io_latch(bus.cycle))),
            ("line", ppu.line.to_string()),
            ("line_kind", str(line_kind(ppu.line))),
            ("dot", ppu.dot.to_string()),
            ("odd", b(ppu.odd)),
            ("rendering", b(ppu.rendering())),
            ("resetting", b(ppu.resetting)),
            ("nmi", b(ppu.nmi_line())),
            ("fetch", str(&fetch_text(ppu, &bus.cart))),
            ("sprites_next", ppu.sprites.found.min(8).to_string()),
            ("sprites_line", ppu.sprites.count.to_string()),
            ("sprite0_line", b(ppu.sprites.zero_line)),
        ]);
        let envelope = |e: &super::apu::Envelope| {
            obj(&[
                ("volume", e.volume().to_string()),
                ("constant", b(e.constant)),
                ("loop", b(e.looping)),
                ("param", e.param.to_string()),
                ("decay", e.decay.to_string()),
            ])
        };
        let pulse = |p: &super::apu::pulse::Pulse| {
            obj(&[
                ("enabled", b(p.enabled)),
                ("duty", str(["12.5%", "25%", "50%", "75%"][p.duty as usize & 3])),
                ("period", p.period.to_string()),
                ("timer", p.timer.to_string()),
                ("length", p.length.to_string()),
                ("halt", b(p.halt)),
                ("envelope", envelope(&p.envelope)),
                (
                    "sweep",
                    obj(&[
                        ("enabled", b(p.sweep_enabled)),
                        ("period", p.sweep_period.to_string()),
                        ("negate", b(p.sweep_negate)),
                        ("shift", p.sweep_shift.to_string()),
                        ("target", p.target().to_string()),
                    ]),
                ),
                ("muted", b(p.muted())),
                ("output", p.output().to_string()),
            ])
        };
        let tri = &apu.triangle;
        let noise = &apu.noise;
        let dmc = &apu.dmc;
        let f = &apu.frame;
        let apu_json = obj(&[
            ("pulse1", pulse(&apu.pulse[0])),
            ("pulse2", pulse(&apu.pulse[1])),
            (
                "triangle",
                obj(&[
                    ("enabled", b(tri.enabled)),
                    ("period", tri.period.to_string()),
                    ("timer", tri.timer.to_string()),
                    ("length", tri.length.to_string()),
                    ("control", b(tri.control)),
                    ("linear", tri.linear.to_string()),
                    ("linear_period", tri.linear_period.to_string()),
                    ("step", tri.step.to_string()),
                    ("output", tri.output().to_string()),
                ]),
            ),
            (
                "noise",
                obj(&[
                    ("enabled", b(noise.enabled)),
                    ("mode", str(if noise.mode { "short" } else { "long" })),
                    ("period", NOISE_PERIODS[noise.rate as usize & 15].to_string()),
                    ("length", noise.length.to_string()),
                    ("halt", b(noise.halt)),
                    ("envelope", envelope(&noise.envelope)),
                    ("shift", h4(noise.shift)),
                    ("output", noise.output().to_string()),
                ]),
            ),
            (
                "dmc",
                obj(&[
                    ("playing", b(dmc.remaining > 0)),
                    ("irq_enabled", b(dmc.irq_enabled)),
                    ("loop", b(dmc.looping)),
                    ("rate", DMC_RATES[dmc.rate as usize & 15].to_string()),
                    ("level", dmc.level.to_string()),
                    ("sample_addr", h4(dmc.sample_addr)),
                    ("sample_len", dmc.sample_len.to_string()),
                    ("addr", h4(dmc.addr)),
                    ("remaining", dmc.remaining.to_string()),
                    ("buffer", dmc.buffer.map_or_else(|| "null".into(), h2)),
                    ("bits", dmc.bits.to_string()),
                    ("silent", b(dmc.silent)),
                    ("irq", b(dmc.irq)),
                ]),
            ),
            (
                "frame",
                obj(&[
                    ("mode", str(if f.five_step { "5-step" } else { "4-step" })),
                    ("inhibit", b(f.inhibit)),
                    ("irq", b(f.irq)),
                    ("counter", f.counter.to_string()),
                ]),
            ),
            ("status", h2(apu.peek_status(bus.open))),
            ("regs", arr(apu.regs.iter().map(|&r| h2(r)))),
        ]);
        let oam = bus.oam_dma;
        let dma = obj(&[
            (
                "oam",
                obj(&[
                    ("active", b(oam.active)),
                    ("page", h2(oam.page)),
                    ("halted", b(oam.halted)),
                    ("done", oam.done.to_string()),
                ]),
            ),
            (
                "dmc",
                obj(&[("wanted", dmc.dma_at.map_or_else(|| "null".into(), |c| c.to_string())), ("addr", h4(dmc.addr))]),
            ),
        ]);
        let cart = &bus.cart;
        let mapper = obj(&[
            ("number", cart.number.to_string()),
            ("submapper", cart.submapper.to_string()),
            ("registers", str(&cart.mapper.describe())),
            ("mirroring", str(cart.mirroring().name())),
        ]);
        let pads = arr(bus.pads.pads.iter().map(|p| {
            obj(&[("buttons", h2(p.buttons)), ("held", str(&buttons_text(p.buttons))), ("shift", h2(p.shift))])
        }));
        let pad = obj(&[("strobe", b(bus.pads.strobe)), ("pads", pads)]);
        obj(&[
            ("machine", str("nes")),
            ("cycle", bus.cycle.to_string()),
            ("frame", ppu.frame_count.to_string()),
            ("scanline", ppu.line.to_string()),
            ("dot", ppu.dot.to_string()),
            ("open", h2(bus.open)),
            ("cpu", cpu),
            ("ppu", ppu_json),
            ("apu", apu_json),
            ("dma", dma),
            ("mapper", mapper),
            ("pad", pad),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::tests::rom;
    use crate::{Machine, Trace};

    #[test]
    fn the_state_has_every_part() {
        // JSR $C010; ... $C010: LDA #$90; RTS
        let mut code = vec![0x20, 0x10, 0xC0, 0x4C, 0x03, 0xC0];
        code.resize(0x10, 0xEA);
        code.extend([0xA9, 0x90, 0x60]);
        let mut n = Nes::new(&rom(&code)).unwrap();
        let mut t = Trace::default();
        while n.retired() != Some(0xC000) {
            n.tick(&mut t);
        }
        let s = n.state_json(&|pc| (pc == 0xC000).then(|| ("main.s".to_string(), 3)));
        assert!(s.starts_with("{\"machine\":\"nes\",\"cycle\":13,\"frame\":0,"), "{s}");
        let retired = r#""retired":{"pc":"C000","text":"JSR $C010","after":"C003","file":"main.s","line":3}"#;
        assert!(s.contains(retired), "{s}");
        assert!(s.contains("\"s\":\"FB\""), "the 2A03 resets S to FD, the JSR pushed two: {s}");
        for key in [
            "\"ppu\":{\"ctrl\":\"00\"",
            "\"apu\":{\"pulse1\":{",
            "\"dma\":{\"oam\":{\"active\":false",
            "\"mapper\":{\"number\":0,",
            "\"pad\":{\"strobe\":false",
            "\"decoded\":{\"ctrl\":\"NMI off,",
            "\"fetch\":\"idle\"",
            "\"frame\":{\"mode\":\"4-step\"",
            "\"regs\":[\"00\",",
        ] {
            assert!(s.contains(key), "{key} in {s}");
        }
        assert_eq!(s.matches('{').count(), s.matches('}').count());
    }

    #[test]
    fn the_fetch_names_the_dots_access() {
        let mut n = Nes::new(&rom(&[0x4C, 0x00, 0xC0])).unwrap();
        let p = &mut n.bus.ppu;
        (p.mask, p.line, p.v, p.ctrl) = (0x18, 10, 0x0042, 0x10);
        p.bg.tile = 0x12;
        let cart = n.bus.cart.clone();
        let mut f = |dot: u16| {
            n.bus.ppu.dot = dot;
            fetch_text(&n.bus.ppu, &cart)
        };
        assert_eq!(f(0), "idle");
        assert_eq!(f(1), "NT 2042 = 00; secondary OAM clear");
        assert_eq!(f(3), "AT 23C0; secondary OAM clear");
        assert_eq!(f(5), "PT low 1120; secondary OAM clear");
        assert_eq!(f(335), "PT high 1128");
        assert!(f(100).contains("; sprite evaluation, OAM sprite "));
        assert_eq!(f(259), "sprite slot 0: unused AT fetch");
        assert_eq!(f(338), "NT 2042 (unused)");
        n.bus.ppu.mask = 0;
        assert_eq!(fetch_text(&n.bus.ppu, &cart), "idle", "rendering off");
    }
}
