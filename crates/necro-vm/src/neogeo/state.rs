//! The Neo Geo's state at the cursor as JSON, for the debugger's windows: the options, the beam, the 68000
//! (`crate::m68k::state::cpu_json`), the cartridge and its bank, the latch, the video chip, the inputs and
//! outputs, the watchdog.

use super::lspc::{mode_text, render, sprites};
use super::timing::{audio_rate, master_hz, TICKS_PER_SAMPLE};
use super::z80bus::WINDOWS;
use super::{latch, NeoGeo};
use crate::chips::upd4990a::COMMANDS;
use crate::json::{arr, obj, str};
use crate::z80::dasm::dasm;

fn h2(v: u8) -> String {
    format!("\"{v:02X}\"")
}

fn h4(v: u16) -> String {
    format!("\"{v:04X}\"")
}

impl NeoGeo {
    /// The state; `line_of` gives the source line of a line key (`debuggable.rs`).
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let sys = &self.sys;
        let cpu = crate::m68k::state::cpu_json(&self.cpu, sys, &|pc| line_of(self.key_of(pc)?));
        let o = &sys.opts;
        let options = obj(&[
            ("model", str(o.model.name())),
            ("region", str(o.region.name())),
            ("dips", o.dips.map_or("null".into(), |d| d.to_string())),
            ("system", str(if sys.board.ours { "ours" } else { "real" })),
        ]);
        let c = &sys.cart;
        let cart = obj(&[
            ("name", str(&c.name)),
            ("maker", str(&c.maker)),
            ("p", c.p.len().to_string()),
            ("s", c.s.len().to_string()),
            ("m", c.m.len().to_string()),
            ("v", c.v1.len().to_string()),
            ("c", c.c.len().to_string()),
            ("banks", c.banks().to_string()),
            ("bank", if c.banks() > 0 { (c.bank as usize + 1).to_string() } else { "null".into() }),
        ]);
        let latches = obj(&[
            ("bits", h2(sys.latch.bits)),
            ("on", arr((0..8).map(|b| str(latch::NAMES[b as usize | (sys.latch.on(b) as usize) << 3])))),
        ]);
        let io = &sys.io;
        let pad = obj(&[("pads", arr(io.pads.iter().map(|p| p.to_string())))]);
        let io = obj(&[
            ("cabinet", io.cabinet.to_string()),
            ("outputs", h2(io.outputs)),
            ("cardbank", io.card_bank.to_string()),
            ("slot", io.slot.to_string()),
            ("leds", arr(io.leds.iter().map(|v| h2(*v)))),
            ("coinoutputs", io.coin_outputs.to_string()),
        ]);
        let card = obj(&[
            ("inserted", sys.card.inserted.to_string()),
            ("protected", sys.card.protected.to_string()),
            ("unlocked", sys.latch.card_unlocked().to_string()),
        ]);
        obj(&[
            ("machine", str("neogeo")),
            ("cycle", self.cycle.to_string()),
            ("options", options),
            ("frame", sys.lspc.frame.to_string()),
            ("scanline", sys.lspc.line.to_string()),
            ("pixel", sys.lspc.pixel().to_string()),
            ("audiorate", audio_rate(o.model).to_string()),
            ("cpu", cpu),
            ("cart", cart),
            ("latch", latches),
            ("lspc", self.lspc_json()),
            ("irq", obj(&[("ipl", sys.lspc.ipl().to_string()), ("pending", sys.lspc.irq.to_string())])),
            ("z80", self.z80_json()),
            ("ym", sys.ym.state_json(master_hz(o.model) as f64 / (2 * TICKS_PER_SAMPLE) as f64)),
            ("pad", pad),
            ("io", io),
            ("card", card),
            ("rtc", self.rtc_json()),
            ("watchdog", sys.watchdog.to_string()),
        ])
    }

    /// The core's registers, then the instruction running and the next in address order, the windows and the
    /// line to the 68000.
    fn z80_json(&self) -> String {
        let sys = &self.sys;
        let z = &sys.z80;
        let core = z.core.state_json();
        let pc = z.core.instr_pc();
        let next = pc.wrapping_add(dasm(|a| sys.z80_peek(a), pc).1);
        let at = |pc: u16, text: String| obj(&[("pc", h4(pc)), ("text", str(&text))]);
        let banks = arr(WINDOWS.iter().zip(z.banks).map(|(&(start, size), bank)| {
            obj(&[
                ("start", h4(start)),
                ("bank", bank.to_string()),
                ("offset", (bank as usize * size).to_string()),
                ("size", size.to_string()),
            ])
        }));
        let more = obj(&[
            ("instr", at(pc, sys.z80_instr_text())),
            ("next", at(next, format!("${next:04X} {}", dasm(|a| sys.z80_peek(a), next).0))),
            ("banks", banks),
            ("rom", str(if sys.mvs() && !sys.latch.on(latch::CART_ROMS) { "board" } else { "cartridge" })),
            ("command", h2(z.command)),
            ("reply", h2(z.reply)),
            ("pending", z.pending.to_string()),
            ("nmi", z.nmi_on.to_string()),
            ("int", sys.ym.irq().to_string()),
        ]);
        format!("{},{}", core.trim_end_matches('}'), &more[1..])
    }

    /// The MVS's clock chip.
    fn rtc_json(&self) -> String {
        if !self.sys.mvs() {
            return "null".into();
        }
        let c = &self.sys.rtc;
        let t = c.time;
        let day = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        obj(&[
            ("date", str(&format!("{:02}-{:02}-{:02}", t.year, t.month, t.day))),
            ("weekday", str(day.get(t.weekday as usize).unwrap_or(&"none"))),
            ("time", str(&format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second))),
            ("mode", str(COMMANDS[c.mode as usize])),
            ("pulse", str(COMMANDS[c.pulse as usize])),
            ("shift", format!("\"{:012X}\"", c.shift)),
            ("command", c.command.to_string()),
            ("out", c.data_out().to_string()),
            ("tp", c.tp().to_string()),
        ])
    }

    fn lspc_json(&self) -> String {
        let v = &self.sys.lspc;
        let list = |line: u16| {
            let at = sprites::LISTS | line << 7 & 0x80;
            arr((0..sprites::LIST_SIZE).map(|k| v.word(at | k) & 0x1FF).take_while(|n| *n != 0).map(|n| n.to_string()))
        };
        obj(&[
            ("addr", h4(v.addr)),
            ("at", str(&render::vram_name(v.addr))),
            ("modulo", (v.modulo as i16).to_string()),
            ("buffer", h4(v.buffer[(v.addr >> 15) as usize])),
            ("waiting", v.write.map_or("null".into(), |w| obj(&[("addr", h4(w.addr)), ("value", h4(w.value))]))),
            ("mode", h4(v.mode)),
            ("modetext", str(&mode_text(v.mode))),
            ("status", h4(v.status())),
            ("raster", format!("\"{:03X}\"", v.raster())),
            ("animation", v.animation.to_string()),
            ("animationtimer", v.animation_timer.to_string()),
            ("timer", v.timer.to_string()),
            ("reload", v.reload.to_string()),
            ("timerstop", (v.timer_stop & 1).to_string()),
            // the list the line being drawn into a buffer comes from
            ("list", list(v.raster() + 1)),
            ("crossing", v.sprites.found.0.to_string()),
            ("dropped", v.sprites.found.1.to_string()),
        ])
    }
}
