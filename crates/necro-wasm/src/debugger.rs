//! The debugger behind the playground's Debug button (web/debugger.js): a session on a
//! PlayStation, Mega Drive, Neo Geo, Amiga, Master System, NES, Atari 2600, Apple II or Commodore 64
//! program, cycle by cycle, with snapshots for going back. Cycles are
//! numbers; state, run results and events are JSON text (JSON.parse them). See necro_vm::session.
//!
//! ```js
//! const r = assemble(source, "psx", {});
//! const d = Debugger.load("psx", r.bytes, r.listing, {});   // or { bios: { rom, symbols } }
//! Debugger.lanes("psx");                                    // the timeline's lane names
//! d.set_breakpoints(["unmapped", "pc:80010010"]);
//! JSON.parse(d.run(1_000_000));   // { cycle, stop: null | { kind, text } }
//! d.step_instr(-1);               // one instruction back
//! d.step_line("main.ghoul", 12, 500_000); // a generated program: to another line of its source
//! d.audio(0, 768 * 100);            // an Int16Array: 44.1 kHz stereo, interleaved L,R
//! d.audio_peaks(0, 768 * 100, 400); // per pixel: minL, maxL, minR, maxR
//! JSON.parse(d.state());          // registers, the GTE, the 5 stages, bus, timers, DMA...
//!
//! const md = Debugger.load("genesis", rom.bytes, rom.listing, {}); // a Mega Drive cartridge
//! md.memory(0, 128, "cram");      // spaces: Debugger.spaces("genesis")
//! JSON.parse(md.z80_dasm(0x38, 4)); // [{ pc: "0038", bytes: "F3", text: "DI" }, ...]
//!
//! JSON.parse(Debugger.sms_defaults(rom.bytes)); // { model: "sms2", video: "ntsc", ... }
//! const sms = Debugger.load("sms", rom.bytes, rom.listing, { model: "gg" }); // the region from the header
//! JSON.parse(sms.z80_dasm(0, 4));  // from its "cpu" space
//! Debugger.load("neogeo", neo.bytes, neo.listing, { model: "mvs" }); // a .neo file; model, region, dips, roms
//! Debugger.load("nes", rom.bytes, rom.listing, {});       // an iNES cartridge
//! Debugger.load("atari2600", rom.bytes, rom.listing, {}); // a 2K or 4K cartridge
//! Debugger.load("apple2", bin.bytes, bin.listing, {});    // or { rom, charrom }: Uint8Arrays
//! Debugger.load("c64", prg.bytes, prg.listing, {});       // or { kernal, basic, chargen }
//!
//! const r = assemble(source, "amiga", {});
//! const listing = Debugger.listing("amiga", r.bytes, r.listing); // runtime addresses
//! const a = Debugger.load("amiga", r.bytes, listing, {});        // or { rom: Uint8Array }
//! a.audio(0, 161 * 100);          // 44,061 Hz stereo on the Amiga: a sample every 161 cycles
//! ```

use crate::amiga::{amiga_rom, runtime_addresses};
use js_sys::{Array, Object, Reflect, Uint8Array};
use necro_vm::amiga::Amiga;
use necro_vm::apple2::Apple2;
use necro_vm::atari2600::Atari2600;
use necro_vm::c64::{Roms, C64};
use necro_vm::genesis::Genesis;
use necro_vm::json::{arr, obj, str};
use necro_vm::neogeo::{self, NeoGeo};
use necro_vm::nes::Nes;
use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::{Bios, Psx};
use necro_vm::session::{Line, Session};
use necro_vm::sms::{Model, Options as SmsOptions, Region, Sms, Video};
use necro_vm::timeline::Found;
use necro_vm::Debuggable;
use wasm_bindgen::prelude::*;

fn get(o: &JsValue, key: &str) -> JsValue {
    Reflect::get(o, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

/// The targets the debugger knows, for its errors.
const TARGETS: &str = "psx, genesis, neogeo, sms, nes, atari2600, apple2, c64 and amiga";

/// The error for a target the debugger does not run.
fn unknown(target: &str) -> JsValue {
    JsValue::from_str(&format!("the debugger knows {TARGETS}, not '{target}'"))
}

/// `options[key]` as bytes when it is given (a Uint8Array or an array of numbers), else None; an
/// error for anything else (a number would make a zero-filled ROM of that size).
fn bytes_option(options: &JsValue, key: &str) -> Result<Option<Vec<u8>>, String> {
    if !options.is_object() {
        return Ok(None);
    }
    let v = get(options, key);
    if v.is_undefined() || v.is_null() {
        Ok(None)
    } else if v.is_instance_of::<Uint8Array>() || Array::is_array(&v) {
        Ok(Some(Uint8Array::new(&v).to_vec()))
    } else {
        Err(format!("{key}: expected bytes"))
    }
}

/// What `f` gives for the machine `target` names, as a generic call on its type; None for a
/// target the debugger doesn't know.
macro_rules! per_machine {
    ($target:expr, $f:ident) => {
        match $target {
            "psx" => Some($f::<Psx>()),
            "genesis" => Some($f::<Genesis>()),
            "neogeo" => Some($f::<NeoGeo>()),
            "amiga" => Some($f::<Amiga>()),
            "sms" => Some($f::<Sms>()),
            "nes" => Some($f::<Nes>()),
            "atari2600" => Some($f::<Atari2600>()),
            "apple2" => Some($f::<Apple2>()),
            "c64" => Some($f::<C64>()),
            _ => None,
        }
    };
}

fn lane_names<M: Debuggable>() -> Vec<String> {
    M::lanes().iter().map(|l| l.name()).collect()
}

fn space_names<M: Debuggable>() -> Vec<String> {
    M::spaces().iter().map(|s| s.to_string()).collect()
}

fn description<M: Debuggable>() -> Option<&'static str> {
    M::DESCRIPTION
}

/// The Master System's options: `options`' `model`, `video`, `region` and `fm`, each missing one
/// from `rom`'s header (`Options::from_header`, `Options::with_overrides`: a Game Gear chosen
/// alone takes NTSC and no FM).
fn sms_options(rom: &[u8], options: &JsValue) -> Result<SmsOptions, String> {
    let o = SmsOptions::from_header(rom);
    if !options.is_object() {
        return Ok(o);
    }
    let model = get(options, "model").as_string().map(|m| Model::parse(&m)).transpose()?;
    let video = get(options, "video").as_string().map(|v| Video::parse(&v)).transpose()?;
    let region = get(options, "region").as_string().map(|r| Region::parse(&r)).transpose()?;
    Ok(o.with_overrides(model, video, region, get(options, "fm").as_bool()))
}

/// The Neo Geo's options: `options`' `model`, `region` and `dips` (a number, for the MVS), each missing one the
/// AES's default, and the real ROMs of `roms`.
fn neogeo_options(options: &JsValue) -> Result<(neogeo::Options, neogeo::Roms), String> {
    let mut o = neogeo::Options::default();
    if !options.is_object() {
        return Ok((o, neogeo::Roms::default()));
    }
    if let Some(m) = get(options, "model").as_string() {
        o.model = neogeo::Model::parse(&m)?;
    }
    if let Some(r) = get(options, "region").as_string() {
        o.region = neogeo::Region::parse(&r)?;
    }
    o.dips = match get(options, "dips").as_f64() {
        Some(d) if d.fract() == 0.0 && (0.0..256.0).contains(&d) => Some(d as u8),
        Some(d) => return Err(format!("dips: expected a byte, not {d}")),
        None => None,
    };
    let roms = get(options, "roms");
    let [system, sm1, sfix, lo] = ["system", "sm1", "sfix", "lo"].map(|k| bytes_option(&roms, k));
    Ok((o, neogeo::Roms { system: system?, sm1: sm1?, sfix: sfix?, lo: lo? }))
}

/// What the bindings need from a session, whatever the machine.
trait DebugSession {
    fn run(&mut self, max: u64) -> String;
    fn run_back(&mut self) -> String;
    fn step_cycle(&mut self, n: i64) -> u64;
    fn step_instr(&mut self, n: i64) -> u64;
    fn step_line(&mut self, file: &str, line: u32, max: u64) -> String;
    fn seek(&mut self, c: u64);
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String>;
    fn state(&self) -> String;
    fn memory(&self, addr: u32, len: u32, space: &str) -> Vec<u8>;
    fn audio(&self, from: u64, to: u64) -> Vec<i16>;
    fn audio_peaks(&self, from: u64, to: u64, width: u32) -> Vec<i16>;
    fn events(&mut self, from: u64, to: u64, lanes: &[String], width: u32) -> String;
    fn find(&mut self, kind: &str, query: &str, from: u64, forward: bool) -> Found;
    fn set_input(&mut self, port: u32, value: u32);
    fn cycle(&self) -> u64;
    fn frontier(&self) -> u64;
}

impl<M: Debuggable> DebugSession for Session<M> {
    fn run(&mut self, max: u64) -> String { Session::run(self, max) }
    fn run_back(&mut self) -> String { Session::run_back(self) }
    fn step_cycle(&mut self, n: i64) -> u64 { Session::step_cycle(self, n) }
    fn step_instr(&mut self, n: i64) -> u64 { Session::step_instr(self, n) }
    fn step_line(&mut self, f: &str, l: u32, max: u64) -> String { Session::step_line(self, f, l, max) }
    fn seek(&mut self, c: u64) { Session::seek(self, c) }
    fn set_breakpoints(&mut self, l: &[String]) -> Result<(), String> { Session::set_breakpoints(self, l) }
    fn state(&self) -> String { Session::state(self) }
    fn memory(&self, a: u32, n: u32, s: &str) -> Vec<u8> { Session::memory(self, a, n, s) }
    fn audio(&self, f: u64, t: u64) -> Vec<i16> { Session::audio(self, f, t) }
    fn audio_peaks(&self, f: u64, t: u64, w: u32) -> Vec<i16> { Session::audio_peaks(self, f, t, w) }
    fn events(&mut self, f: u64, t: u64, l: &[String], w: u32) -> String { Session::events(self, f, t, l, w) }
    fn find(&mut self, k: &str, q: &str, f: u64, fw: bool) -> Found { Session::find(self, k, q, f, fw) }
    fn set_input(&mut self, p: u32, v: u32) { Session::set_input(self, p, v) }
    fn cycle(&self) -> u64 { self.t.cycle() }
    fn frontier(&self) -> u64 { self.t.frontier() }
}

thread_local! {
    static LAST_PANIC: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Keeps the text of a panic, which reaches JS only as `RuntimeError: unreachable`, for `last_panic`.
fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let text = info.to_string();
            LAST_PANIC.with(|p| *p.borrow_mut() = Some(text));
        }));
    });
}

/// The message of the last panic in the module, if any: after a call throws
/// `WebAssembly.RuntimeError`, this says why. The debugger cannot go on after one.
#[wasm_bindgen]
pub fn last_panic() -> Option<String> {
    LAST_PANIC.with(|p| p.borrow().clone())
}

#[wasm_bindgen]
pub struct Debugger {
    s: Box<dyn DebugSession>,
    /// Where the last search stopped short, to go on from.
    resume: Option<u64>,
    /// The memory space holding the machine's Z80's 64 KB (`z80` on the Mega Drive and the Neo Geo, `cpu` on the
    /// Master System), the one `z80_dasm` reads by default; none without a Z80.
    z80: Option<&'static str>,
}

#[wasm_bindgen]
impl Debugger {
    /// A session on `exe`: a PS-X EXE for "psx", a cartridge ROM for "genesis" and "sms", a .neo file
    /// for "neogeo", an AmigaOS
    /// hunk executable for "amiga", an iNES file for "nes", a 2K or 4K cartridge for "atari2600", a
    /// DOS 3.3 binary (4-byte header) for "apple2", a PRG file for "c64". `listing` is assemble()'s,
    /// for source lines (for "amiga", `Debugger.listing`'s: it must already hold runtime addresses).
    /// The options, each left out for the built-in stand-in:
    /// - "psx": `bios`, `{ rom: Uint8Array, symbols: string }`, boots OpenBIOS first;
    /// - "amiga": `rom` (a Uint8Array, 256 or 512 KB) boots that ROM and ignores `exe`; otherwise the
    ///   stand-in Kickstart is built around `exe` (`amiga_rom`);
    /// - "apple2": `rom` (Apple's 12 KB for $D000-$FFFF) and `charrom` (512 or 2,048 bytes);
    /// - "c64": `kernal` and `basic` (8 KB each) and `chargen` (4 KB);
    /// - "sms": `{ model: "sms1" | "sms2" | "gg", video: "ntsc" | "pal", region: "export" | "japan",
    ///   fm: bool }`, each missing one from the ROM's header (`sms_defaults`), but NTSC and no FM
    ///   for a Game Gear when they are missing; one the model can't have (PAL or FM chosen on the
    ///   Game Gear) is an error saying so;
    /// - "neogeo": `{ model: "aes" | "mvs", region: "japan" | "us" | "europe", dips: number, roms: { system,
    ///   sm1, sfix, lo } }`: an American AES without them; `dips` (switch 1 in bit 0, 1 on) is for the MVS;
    ///   each of `roms` is a Uint8Array in place of the project's own.
    pub fn load(target: &str, exe: &[u8], listing: JsValue, options: JsValue) -> Result<Debugger, JsValue> {
        install_panic_hook();
        let lines: Vec<Line> = if Array::is_array(&listing) {
            Array::from(&listing)
                .iter()
                .filter(|e| get(e, "cpu").is_undefined()) // the second CPU's code has other addresses
                .filter_map(|e| {
                    Some(Line {
                        file: get(&e, "file").as_string()?,
                        line: get(&e, "line").as_f64()? as u32,
                        address: get(&e, "address").as_f64()? as u32,
                        offset: get(&e, "offset").as_f64().unwrap_or(0.0) as u32,
                        length: get(&e, "length").as_f64()? as u32,
                        origin: get(&e, "originFile")
                            .as_string()
                            .zip(get(&e, "originLine").as_f64())
                            .map(|(file, line)| (file, line as u32)),
                    })
                })
                .collect()
        } else {
            vec![]
        };
        let err = |e: String| JsValue::from_str(&e);
        let s: Box<dyn DebugSession> = match target {
            "psx" => {
                let b = if options.is_object() { get(&options, "bios") } else { JsValue::UNDEFINED };
                let bios = b.is_object().then(|| Bios {
                    rom: Uint8Array::new(&get(&b, "rom")).to_vec(),
                    symbols: Symbols::parse(&get(&b, "symbols").as_string().unwrap_or_default()),
                });
                Box::new(Session::new(Psx::new(exe, bios).map_err(err)?, &lines))
            }
            "genesis" => Box::new(Session::new(Genesis::new(exe).map_err(err)?, &lines)),
            "amiga" => {
                let r = if options.is_object() { get(&options, "rom") } else { JsValue::UNDEFINED };
                let rom = if r.is_object() { Uint8Array::new(&r).to_vec() } else { amiga_rom(exe)? };
                Box::new(Session::new(Amiga::new(&rom).map_err(err)?, &lines))
            }
            "sms" => Box::new(Session::new(Sms::new(exe, sms_options(exe, &options).map_err(err)?).map_err(err)?, &lines)),
            "neogeo" => {
                let (opts, roms) = neogeo_options(&options).map_err(err)?;
                Box::new(Session::new(NeoGeo::new(exe, opts, roms).map_err(err)?, &lines))
            }
            "nes" => Box::new(Session::new(Nes::new(exe).map_err(err)?, &lines)),
            "atari2600" => Box::new(Session::new(Atari2600::new(exe).map_err(err)?, &lines)),
            "apple2" => {
                let (rom, charrom) = (bytes_option(&options, "rom").map_err(err)?, bytes_option(&options, "charrom").map_err(err)?);
                Box::new(Session::new(Apple2::new(exe, rom.as_deref(), charrom.as_deref()).map_err(err)?, &lines))
            }
            "c64" => {
                let [kernal, basic, chargen] = ["kernal", "basic", "chargen"].map(|k| bytes_option(&options, k));
                let [kernal, basic, chargen] = [kernal.map_err(err)?, basic.map_err(err)?, chargen.map_err(err)?];
                let roms = Roms { kernal: kernal.as_deref(), basic: basic.as_deref(), chargen: chargen.as_deref() };
                Box::new(Session::new(C64::new(exe, roms).map_err(err)?, &lines))
            }
            _ => return Err(unknown(target)),
        };
        let z80 = match target {
            "genesis" | "neogeo" => Some("z80"),
            "sms" => Some("cpu"),
            _ => None,
        };
        Ok(Debugger { s, resume: None, z80 })
    }

    /// A copy of assemble()'s `listing` with each entry's `address` the one the CPU sees: for
    /// "amiga", the hunk's load address added to the entry's address in its `section` (entries
    /// outside the hunks are dropped); for "neogeo", the same without the 68000's entries outside the
    /// P ROM, which it never runs; for every other target, the same entries.
    pub fn listing(target: &str, exe: &[u8], listing: JsValue) -> Result<Array, JsValue> {
        let entries: Vec<JsValue> = if Array::is_array(&listing) { Array::from(&listing).to_vec() } else { vec![] };
        let at: Vec<(usize, u32)> = entries
            .iter()
            .map(|e| {
                (get(e, "section").as_f64().unwrap_or(0.0) as usize, get(e, "address").as_f64().unwrap_or(0.0) as u32)
            })
            .collect();
        if per_machine!(target, description).is_none() {
            return Err(unknown(target));
        }
        let runtime = runtime_addresses(target, exe, &at).map_err(|e| JsValue::from_str(&e))?;
        let out = Array::new();
        // a .neo file says its P ROM's size after its first four bytes
        let prom = match exe.get(4..8) {
            Some(b) if target == "neogeo" => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
            _ => f64::INFINITY,
        };
        for (e, address) in entries.iter().zip(runtime) {
            let Some(address) = address else { continue };
            if get(e, "cpu").is_undefined() && get(e, "offset").as_f64().is_some_and(|o| o >= prom) {
                continue;
            }
            let copy = Object::assign(&Object::new(), &Object::from(e.clone()));
            Reflect::set(&copy, &JsValue::from_str("address"), &JsValue::from_f64(address as f64))?;
            out.push(&copy);
        }
        Ok(out)
    }

    /// The Master System options `rom`'s header asks for (what `load` takes for a missing one), as
    /// JSON `{ model, video, region, fm }`.
    pub fn sms_defaults(rom: &[u8]) -> String {
        let o = SmsOptions::from_header(rom);
        obj(&[
            ("model", str(o.model.name())),
            ("video", str(o.video.name())),
            ("region", str(o.region.name())),
            ("fm", o.fm.to_string()),
        ])
    }

    /// The timeline's lane names for `target`, in display order (empty for an unknown target).
    pub fn lanes(target: &str) -> Vec<String> {
        per_machine!(target, lane_names).unwrap_or_default()
    }

    /// The memory spaces `memory()` can read for `target` (empty for an unknown target).
    pub fn spaces(target: &str) -> Vec<String> {
        per_machine!(target, space_names).unwrap_or_default()
    }

    /// Back to the last breakpoint hit before the cursor (JSON like run()); with none, the start.
    pub fn run_back(&mut self) -> String {
        self.s.run_back()
    }

    /// The machine description for `target`, as JSON (see `Debuggable::DESCRIPTION`): what the
    /// VS Code debugger shows and how it steps, and the audio log's rate.
    pub fn describe(target: &str) -> Result<String, JsValue> {
        let d = per_machine!(target, description).ok_or_else(|| unknown(target))?;
        d.map(str::to_string)
            .ok_or_else(|| JsValue::from_str(&format!("the VS Code debugger does not describe '{target}' yet")))
    }

    /// Runs up to `max_cycles`; JSON `{ cycle, stop }`.
    pub fn run(&mut self, max_cycles: f64) -> String {
        self.s.run(max_cycles as u64)
    }

    /// Steps `n` cycles, backwards when negative; the new cycle.
    pub fn step_cycle(&mut self, n: i32) -> f64 {
        self.s.step_cycle(n as i64) as f64
    }

    /// Steps `n` instructions (to where each one finishes), backwards when negative.
    pub fn step_instr(&mut self, n: i32) -> f64 {
        self.s.step_instr(n as i64) as f64
    }

    /// Steps by line of the source a program was generated from (`originFile` and `originLine` in its
    /// listing): runs until an instruction of a line other than `line` of `file` finishes, up to
    /// `max_cycles`; JSON `{ cycle, stop, done }`, `done` being that it got to one. Code of no line is
    /// run through.
    pub fn step_line(&mut self, file: &str, line: u32, max_cycles: f64) -> String {
        self.s.step_line(file, line, max_cycles as u64)
    }

    /// Port 1's pad from the cursor on: its buttons, 1 = pressed, as the machine's `Machine::input`
    /// for port 0 reads them (the PlayStation: bit 0 Select ... 15 Square; the Mega Drive: bit 0
    /// Up ... 7 Start; the Master System: bit 0 Up ... 5 button 2; the NES: bit 0 A ... 7 Right). The press is recorded, so replays see it; whatever was recorded after the
    /// cursor is gone.
    pub fn set_buttons(&mut self, buttons: u32) {
        self.s.set_input(0, buttons & 0xFFFF)
    }

    /// Input `value` on `port` from the cursor on (what it means depends on the machine; the Master
    /// System: 0 pad 1, 1 pad 2, 2 the console's buttons, bit 0 Pause (Start on the Game Gear),
    /// bit 1 Reset).
    pub fn input(&mut self, port: u32, value: u32) {
        self.s.set_input(port, value)
    }

    pub fn seek(&mut self, cycle: f64) {
        self.s.seek(cycle as u64)
    }

    /// `["unmapped", "pc:80010010", "write:801F0000-801F0003", "irq:0", "dma:2", "gp0:28", ...]`
    pub fn set_breakpoints(&mut self, list: Vec<String>) -> Result<(), JsValue> {
        self.s.set_breakpoints(&list).map_err(|e| JsValue::from_str(&e))
    }

    /// The machine's state. For a program generated from another source it has `origins`, `[{ file,
    /// line, originFile, originLine }]`: where each line of the listing it names comes from.
    pub fn state(&self) -> String {
        self.s.state()
    }

    /// `len` bytes at `addr` in `space`, "cpu" (the default) or one of the machine's other spaces as
    /// `Debugger.spaces(target)` lists them (the PlayStation's vram and spu, the Mega Drive's vram,
    /// cram, vsram, z80 and frame, the Amiga's chip, rom, custom, frame and slots, the Master System's
    /// rom, ram, cartram, vram, cram and frame, the NES's ppu, oam, palette and frame...).
    pub fn memory(&self, addr: u32, len: u32, space: Option<String>) -> Vec<u8> {
        self.s.memory(addr, len, space.as_deref().unwrap_or("cpu"))
    }

    /// `n` (up to 256) Z80 instructions from `addr`, one after the other, read from `space` (the
    /// Z80's 64 KB as it sees them: `z80` on the Mega Drive, `cpu` on the Master System, when not
    /// given) and disassembled by the machine's own disassembler: JSON `[{ pc, bytes, text }]`, `pc`
    /// 4 hex digits, `bytes` the instruction's in hex. Not on the PlayStation, which has no Z80.
    pub fn z80_dasm(&self, addr: u32, n: u32, space: Option<String>) -> Result<String, JsValue> {
        let Some(own) = self.z80 else {
            return Err(JsValue::from_str("this machine has no Z80"));
        };
        let space = space.as_deref().unwrap_or(own);
        let peek = |a: u16| self.s.memory(a as u32, 1, space).first().copied().unwrap_or(0xFF);
        let mut pc = addr as u16;
        let mut lines = Vec::new();
        for _ in 0..n.min(256) {
            let (text, len) = necro_vm::z80::dasm::dasm(peek, pc);
            let bytes: Vec<String> = (0..len).map(|k| format!("{:02X}", peek(pc.wrapping_add(k)))).collect();
            let at = format!("{pc:04X}");
            lines.push(obj(&[("pc", str(&at)), ("bytes", str(&bytes.join(" "))), ("text", str(&text))]));
            pc = pc.wrapping_add(len.max(1));
        }
        Ok(arr(lines))
    }

    /// The audio made in cycles `from..to`: stereo, interleaved (an Int16Array), at the
    /// description's `audio.rate` (the PlayStation's 44.1 kHz, ...), or the state's `audiorate` when it has one
    /// (7,093,790 / 161 = 44,061 Hz on the Amiga: a sample every 161 cycles).
    pub fn audio(&self, from: f64, to: f64) -> Vec<i16> {
        self.s.audio(from as u64, to as u64)
    }

    /// For the Audio lane: per pixel, the lowest and highest left and right sample, at the machine's
    /// rate (as `audio`).
    pub fn audio_peaks(&self, from: f64, to: f64, width: u32) -> Vec<i16> {
        self.s.audio_peaks(from as u64, to as u64, width)
    }

    /// JSON `{ runs: [{lane, from, to, kind, text}], points: [{lane, cycle, kind, text}], too_wide }`.
    pub fn events(&mut self, from: f64, to: f64, lanes: Vec<String>, width: u32) -> String {
        self.s.events(from as u64, to as u64, &lanes, width)
    }

    /// The cycle just after the next (or previous) matching event, or undefined. One call
    /// replays a bounded number of cycles: when it found nothing, `resume()` says whether there
    /// is more to search.
    pub fn find(&mut self, kind: &str, query: &str, from: f64, forward: bool) -> Option<f64> {
        let (at, resume) = match self.s.find(kind, query, from as u64, forward) {
            Found::At(c) => (Some(c as f64), None),
            Found::Stopped(c) => (None, Some(c)),
            Found::NotFound => (None, None),
        };
        self.resume = resume;
        at
    }

    /// After a `find` that returned undefined: the `from` that goes on with the search where it
    /// stopped (forwards it searched the cycles before it; backwards the cycles from one before
    /// it on), or undefined when there is nothing more to search.
    pub fn resume(&self) -> Option<f64> {
        self.resume.map(|c| c as f64)
    }

    pub fn cycle(&self) -> f64 {
        self.s.cycle() as f64
    }

    pub fn frontier(&self) -> f64 {
        self.s.frontier() as f64
    }
}
