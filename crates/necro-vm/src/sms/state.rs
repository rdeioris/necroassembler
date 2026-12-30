//! The Master System's state at the cursor as JSON, for the debugger's windows and VS Code:
//!
//! - `machine` "sms", `cycle`, `options` (model, video, region, fm), `frame`, `scanline` (the
//!   VDP's line, 0 the first active one), `pixel` (0 the first active one) and `audiorate` (the
//!   audio log's rate on this video standard, `timing::audio_rate`).
//! - `cpu`: the Z80 core's registers (`Z80::state_json`: `af`... `sp`, `pc`, `i`, `r`, `im`,
//!   `iff1`, `iff2`, `memptr`, `flags`, `halted`, `wait`) and, as the Mega Drive's `z80` has them,
//!   `instr` (the instruction running: `pc`, `text` as the `Z80` lane shows it, its source line),
//!   `next` (the one after it in address order), `int` and `nmi` (the lines); `retired`, the
//!   instruction that retired on this cycle (where a breakpoint or a step stops): `pc`, `text` (the
//!   disassembly alone), `after` (the address after it, where a call returns), where it came from
//!   (`source`, `bank`) and its source line, or null; and `source` and `bank` for the instruction
//!   running: `ROM bank 3`, `ROM`, `RAM`, `cartridge RAM`, and the ROM bank's number or null.
//! - `mapper`: the registers $FFFC-$FFFF, whether there is a mapper, the banks the ROM decodes,
//!   each slot's bank and the cartridge RAM's mapping; `memctl` (port $3E) and `ioctl` (port $3F),
//!   their values decoded.
//! - `vdp`: the registers raw and decoded, the mode and height, the control port's latch, the
//!   address and code, the read buffer, the Game Gear's CRAM latch, the status, the V and H
//!   counters and the H latch, the line counter, the pending interrupts and the INT line, the beam
//!   and its line's kind, the slot in progress and the data port access waiting for a slot.
//! - `sound`: `psg` (as the Mega Drive's: the tones, the noise, the latch; with `stereo`, the Game
//!   Gear's port $06, and each channel's `left` and `right`), `fm` (null without the FM unit; `on`
//!   whether it is heard, `regs`, `addr`, `rhythm`, the nine channels with their instrument,
//!   volume, F-number, block, note, key, sustain and two operators, the user instrument decoded)
//!   and `control` ($F2).
//! - `pad`: both pads' buttons (1 = pressed), Pause, Reset and Start.
//!
//! Line keys: a source line is looked up by where the instruction's bytes come from
//! (`debuggable::line_key_of`): its ROM offset, or the RAM's key for code in RAM.

use super::debuggable::line_key_of;
use super::io::buttons_text;
use super::mapper::Source;
use super::options::Model;
use super::sound::Sound;
use super::timing::audio_rate;
use super::vdp::counters::line_kind;
use super::vdp::slots::Access;
use super::vdp::{status_text, REGS};
use super::Sms;
use crate::chips::ym2413::{hz, note_name, RHYTHM_NAMES};
use crate::json::{arr, obj, str};
use crate::z80::dasm::dasm;
use crate::z80::Program;
use crate::Machine;

fn h2(v: u8) -> String {
    format!("\"{v:02X}\"")
}

fn h4(v: u16) -> String {
    format!("\"{v:04X}\"")
}

fn num(v: f64) -> String {
    format!("{v:.2}")
}

/// A JSON object `o` with `fields` added at its end.
fn extend(o: &str, fields: &[(&str, String)]) -> String {
    let more = obj(fields);
    format!("{},{}", &o[..o.len() - 1], &more[1..])
}

/// Where code at a source comes from, in words, and its ROM bank: `ROM bank 3` (with a mapper),
/// `ROM`, `RAM`, `cartridge RAM`, `nothing`.
fn source_text(m: &Sms, s: Source) -> (String, String) {
    match s {
        Source::Rom(o) if m.sys.mapper.present => (format!("ROM bank {}", o / 0x4000), (o / 0x4000).to_string()),
        Source::Rom(o) => ("ROM".into(), (o / 0x4000).to_string()),
        Source::Ram(_) => ("RAM".into(), "null".into()),
        Source::CartRam(_) => ("cartridge RAM".into(), "null".into()),
        Source::None => ("nothing".into(), "null".into()),
    }
}

impl Sms {
    /// The state as a JSON object; `line_of` gives the source file and line of a line key
    /// (`Debuggable::listing_key`'s: a ROM offset, or the RAM's key).
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let cpu = &self.cpu;
        let sys = &self.sys;
        let line = |f: &mut Vec<(&str, String)>, src: Source| {
            if let Some((file, line)) = line_key_of(src).and_then(line_of) {
                f.push(("file", str(&file)));
                f.push(("line", line.to_string()));
            }
        };
        // the instruction running came from where its opcode was fetched; before its fetch, from
        // where the PC points now
        let pc = cpu.instr_pc();
        let src = match cpu.program() {
            Program::Instr(..) => sys.instr_source,
            _ => sys.source(pc),
        };
        let (where_, bank) = source_text(self, src);
        let mut instr = vec![("pc", h4(pc)), ("text", str(&self.instr_text()))];
        line(&mut instr, src);
        let next_pc = pc.wrapping_add(dasm(|a| sys.peek(a), pc).1);
        let next =
            obj(&[("pc", h4(next_pc)), ("text", str(&format!("${next_pc:04X} {}", dasm(|a| sys.peek(a), next_pc).0)))]);
        let retired = match (self.retired(), self.retired_source()) {
            (Some(at), Some(src)) => {
                let at = at as u16;
                let (text, len) = dasm(|a| sys.peek(a), at);
                let (where_, bank) = source_text(self, src);
                let mut f = vec![
                    ("pc", h4(at)),
                    ("text", str(&text)),
                    ("after", h4(at.wrapping_add(len))),
                    ("source", str(&where_)),
                    ("bank", bank),
                ];
                line(&mut f, src);
                obj(&f)
            }
            _ => "null".to_string(),
        };
        let cpu_json = extend(
            &cpu.state_json(),
            &[
                ("instr", obj(&instr)),
                ("next", next),
                ("retired", retired),
                ("source", str(&where_)),
                ("bank", bank),
                ("int", sys.vdp.int().to_string()),
                ("nmi", sys.io.nmi(&self.opts).to_string()),
            ],
        );
        let o = &self.opts;
        let options = obj(&[
            ("model", str(o.model.name())),
            ("video", str(o.video.name())),
            ("region", str(o.region.name())),
            ("fm", o.fm.to_string()),
        ]);
        let mp = &sys.mapper;
        let mapper = obj(&[
            ("regs", arr(mp.regs.iter().map(|&v| h2(v)))),
            ("present", mp.present.to_string()),
            ("banks", mp.banks.to_string()),
            ("slots", arr((0..3).map(|n| mp.slot_bank(n).to_string()))),
            ("slot2ram", mp.ram_in_slot2().map_or("null".into(), |b| b.to_string())),
            ("c000ram", mp.ram_over_c000().to_string()),
            ("romwrites", (mp.present && mp.regs[0] & 0x80 != 0).to_string()),
        ]);
        let gg = o.model == Model::Gg;
        let memctl = obj(&[
            ("value", h2(sys.memctl)),
            ("ignored", gg.to_string()),
            ("cartridge", sys.cart_on().to_string()),
            ("ram", sys.ram_on().to_string()),
            ("io", sys.io_on().to_string()),
        ]);
        let ioctl = obj(&[("value", h2(sys.io.ctl)), ("text", str(&super::io::Io::ctl_text(sys.io.ctl)))]);
        let console = sys.io.console;
        let pad = obj(&[
            ("pads", arr(sys.io.pads.iter().map(|p| p.to_string()))),
            ("held", arr(sys.io.pads.iter().map(|&p| str(&buttons_text(p))))),
            ("pause", (!gg && console & 1 != 0).to_string()),
            ("reset", (!gg && console & 2 != 0).to_string()),
            ("start", (gg && console & 1 != 0).to_string()),
        ]);
        obj(&[
            ("machine", str("sms")),
            ("cycle", self.cycle().to_string()),
            ("options", options),
            ("frame", (self.cycle() / self.frame_ticks()).to_string()),
            ("scanline", sys.vdp.line.to_string()),
            ("pixel", sys.vdp.pixel.to_string()),
            ("audiorate", audio_rate(o.video).to_string()),
            ("cpu", cpu_json),
            ("mapper", mapper),
            ("memctl", memctl),
            ("ioctl", ioctl),
            ("vdp", self.vdp_json()),
            ("sound", sound_json(&sys.sound)),
            ("pad", pad),
        ])
    }

    fn vdp_json(&self) -> String {
        let v = &self.sys.vdp;
        let (slot, what) = v.slot_now();
        let pending = match v.pending {
            None => "null".to_string(),
            Some(p) => {
                let access = match p.access {
                    Access::Read => "read".to_string(),
                    Access::Vram(b) => format!("VRAM write {b:02X}h"),
                    Access::Cram(b) => format!("CRAM write {b:02X}h"),
                };
                obj(&[("access", str(&access)), ("addr", h4(p.addr)), ("wait", p.wait.to_string())])
            }
        };
        let status = v.peek_status();
        obj(&[
            ("regs", arr(v.regs.iter().map(|&r| h2(r)))),
            ("decoded", arr((0..REGS as u8).map(|n| str(&v.reg_text(n, v.regs[n as usize]))))),
            ("mode", str(v.mode().name())),
            ("height", v.height().to_string()),
            ("latch", v.latch.to_string()),
            ("addr", h4(v.addr)),
            ("code", v.code.to_string()),
            ("buffer", h2(v.buffer)),
            ("cramlatch", h2(v.cram_latch)),
            ("status", h2(status)),
            ("statustext", str(status_text(status).trim_start_matches(": "))),
            ("vcounter", h2(v.v_counter())),
            ("hcounter", h2(v.h_counter())),
            ("hlatch", v.h_latch.map_or("null".into(), h2)),
            ("linecounter", v.line_counter.to_string()),
            ("framepending", (status & 0x80 != 0).to_string()),
            ("linepending", v.line_pending.to_string()),
            ("int", v.int().to_string()),
            ("line", v.line.to_string()),
            ("pixel", v.pixel.to_string()),
            ("linekind", str(line_kind(v.line, v.height(), v.opts.video).name())),
            ("slot", obj(&[("n", slot.to_string()), ("text", str(&what.text()))])),
            ("pending", pending),
        ])
    }
}

/// The sound chips' state.
fn sound_json(s: &Sound) -> String {
    let p = &s.psg;
    let stereo = p.stereo();
    let pan = |ch: usize| {
        [("left", (stereo >> (ch + 4) & 1 != 0).to_string()), ("right", (stereo >> ch & 1 != 0).to_string())]
    };
    let tone_hz = |period: u16| s.clock / 32.0 / period.max(1) as f64;
    let tones = arr((0..3).map(|ch| {
        let [l, r] = pan(ch);
        obj(&[
            ("period", p.period(ch).to_string()),
            ("hz", num(tone_hz(p.period(ch)))),
            ("volume", p.volume(ch).to_string()),
            l,
            r,
        ])
    }));
    let noise = p.noise();
    let rate = match noise & 3 {
        3 => "tone 2".to_string(),
        r => (0x10u16 << r).to_string(),
    };
    let [l, r] = pan(3);
    let psg = obj(&[
        ("tones", tones),
        (
            "noise",
            obj(&[
                ("mode", str(if noise & 4 != 0 { "white" } else { "periodic" })),
                ("rate", str(&rate)),
                ("volume", p.volume(3).to_string()),
                l,
                r,
            ]),
        ),
        ("latch", h2(p.latch())),
        ("stereo", h2(stereo)),
        ("on", s.psg_on().to_string()),
    ]);
    let fm = match &s.fm {
        None => "null".to_string(),
        Some(y) => {
            let channels = arr((0..9).map(|ch| {
                let c = y.channel(ch);
                let f = hz(c.fnum, c.block, s.clock);
                let ops = arr(c.ops.iter().map(|op| {
                    obj(&[
                        ("phase", str(op.phase.name())),
                        ("level", op.level.to_string()),
                        ("attenuation", op.attenuation.to_string()),
                        ("position", op.position.to_string()),
                    ])
                }));
                obj(&[
                    ("instrument", c.instrument.to_string()),
                    ("name", str(c.name)),
                    ("volume", c.volume.to_string()),
                    ("fnum", c.fnum.to_string()),
                    ("block", c.block.to_string()),
                    ("note", obj(&[("name", str(&note_name(f))), ("hz", num(f))])),
                    ("key", c.key.to_string()),
                    ("sustain", c.sustain.to_string()),
                    ("rhythm", y.is_rhythm(ch).to_string()),
                    ("output", y.channel_output(ch).to_string()),
                    ("operators", ops),
                ])
            }));
            let user = arr(y.user_instrument().iter().map(|o| {
                obj(&[
                    ("am", o.am.to_string()),
                    ("vib", o.vib.to_string()),
                    ("sustained", o.sustained.to_string()),
                    ("ksr", o.ksr.to_string()),
                    ("mul", o.mul.to_string()),
                    ("ksl", o.ksl.to_string()),
                    ("tl", o.tl.to_string()),
                    ("halfsine", o.half_sine.to_string()),
                    ("fb", o.fb.to_string()),
                    ("ar", o.ar.to_string()),
                    ("dr", o.dr.to_string()),
                    ("sl", o.sl.to_string()),
                    ("rr", o.rr.to_string()),
                ])
            }));
            let r = y.regs[0x0E];
            let keys = RHYTHM_NAMES.iter().enumerate().filter(|(i, _)| r >> (4 - i) & 1 != 0).map(|(_, n)| str(n));
            obj(&[
                ("on", s.fm_on().to_string()),
                ("regs", arr(y.regs.iter().map(|&v| h2(v)))),
                ("addr", h2(y.addr)),
                ("rhythm", obj(&[("on", y.rhythm().to_string()), ("keys", arr(keys))])),
                ("channels", channels),
                ("user", user),
            ])
        }
    };
    let control = obj(&[("value", h2(s.control)), ("text", str(Sound::control_text(s.control)))]);
    obj(&[("psg", psg), ("fm", fm), ("control", control)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sms::{Options, Region, Video};
    use crate::Trace;

    /// LD A,1; CALL $0010; JR $; at $0010: NOP; RET.
    fn rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[..7].copy_from_slice(&[0x3E, 0x01, 0xCD, 0x10, 0x00, 0x18, 0xFE]);
        rom[0x10..0x12].copy_from_slice(&[0x00, 0xC9]);
        rom
    }

    fn keys(s: &str, wanted: &[&str]) {
        for k in wanted {
            assert!(s.contains(&format!("\"{k}\":")), "{k} in {s}");
        }
    }

    #[test]
    fn the_state_has_every_part() {
        let mut m = Sms::new(&rom(), Options::default()).unwrap();
        let mut t = Trace::default();
        for _ in 0..300 {
            m.tick(&mut t);
        }
        let s = m.state_json(&|_| None);
        assert!(s.starts_with("{\"machine\":\"sms\",\"cycle\":300,"), "{s}");
        assert!(
            s.contains(
                "\"options\":{\"model\":\"sms2\",\"video\":\"ntsc\",\"region\":\"export\",\"fm\":false},\"frame\":0,"
            ),
            "{s}"
        );
        assert!(s.contains("\"audiorate\":49716,\"cpu\":{\"af\":"), "{s}");
        keys(&s, &["mapper", "memctl", "ioctl", "vdp", "sound", "psg", "fm", "control", "pad", "retired"]);
        keys(&s, &["instr", "next", "int", "nmi", "source", "bank", "sp", "iff1", "flags", "halted"]);
        keys(&s, &["regs", "decoded", "latch", "buffer", "status", "vcounter", "hcounter", "hlatch", "linecounter"]);
        keys(&s, &["slot", "pending", "tones", "noise", "stereo", "pads", "pause", "reset", "start"]);
        assert!(s.contains("\"fm\":null,\"control\":{\"value\":\"00\",\"text\":\"the PSG only\"}"), "{s}");
        assert!(s.contains("\"slots\":[0,1,0],"), "a 32 KB ROM decodes 2 banks: {s}");
        assert!(s.contains("\"decoded\":[\"reg 0 = 04h: mode 4, line int off\""), "{s}");
        assert_eq!(s.matches('{').count(), s.matches('}').count());
        assert_eq!(s.matches('[').count(), s.matches(']').count());
        let pal = Options { video: Video::Pal, region: Region::Japan, fm: true, model: Model::Sms1 };
        let s = Sms::new(&rom(), pal).unwrap().state_json(&|_| None);
        assert!(s.contains("\"audiorate\":49262,"), "{s}");
        assert!(s.contains("\"fm\":{\"on\":false,\"regs\":[\"00\","), "{s}");
        keys(&s, &["rhythm", "channels", "instrument", "note", "operators", "phase", "user"]);
        assert!(s.contains("\"name\":\"user\""), "{s}");
    }

    #[test]
    fn the_retired_instruction_its_source_line_and_what_follows_it() {
        let mut m = Sms::new(&rom(), Options::default()).unwrap();
        let mut t = Trace::default();
        assert!(m.state_json(&|_| None).contains("\"retired\":null"));
        while m.retired() != Some(2) {
            m.tick(&mut t);
        }
        let s = m.state_json(&|k| (k == 2).then(|| ("main.s".to_string(), 4)));
        assert!(
            s.contains(
                "\"retired\":{\"pc\":\"0002\",\"text\":\"CALL $0010\",\"after\":\"0005\",\"source\":\"ROM\",\"bank\":0,\"file\":\"main.s\",\"line\":4}"
            ),
            "{s}"
        );
        assert!(s.contains("\"sp\":\"DFEE\""), "Step Out's stack pointer: {s}");
        assert!(s.contains("\"instr\":{\"pc\":\"0010\",\"text\":\"$0010 NOP\"}"), "{s}");
        assert!(s.contains("\"next\":{\"pc\":\"0011\",\"text\":\"$0011 RET\"}"), "{s}");
    }
}
