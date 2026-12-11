//! The debugger behind the playground's Debug button (web/debugger.js): a session on a
//! PlayStation, Mega Drive or Amiga program, cycle by cycle, with snapshots for going back. Cycles are
//! numbers; state, run results and events are JSON text (JSON.parse them). See necro_vm::session.
//!
//! ```js
//! const r = assemble(source, "psx", {});
//! const d = Debugger.load("psx", r.bytes, r.listing, {});   // or { bios: { rom, symbols } }
//! Debugger.lanes("psx");                                    // the timeline's lane names
//! d.set_breakpoints(["unmapped", "pc:80010010"]);
//! JSON.parse(d.run(1_000_000));   // { cycle, stop: null | { kind, text } }
//! d.step_instr(-1);               // one instruction back
//! d.audio(0, 768 * 100);            // an Int16Array: 44.1 kHz stereo, interleaved L,R
//! d.audio_peaks(0, 768 * 100, 400); // per pixel: minL, maxL, minR, maxR
//! JSON.parse(d.state());          // registers, the GTE, the 5 stages, bus, timers, DMA...
//!
//! const md = Debugger.load("genesis", rom.bytes, rom.listing, {}); // a Mega Drive cartridge
//! md.memory(0, 128, "cram");      // spaces: Debugger.spaces("genesis")
//!
//! const r = assemble(source, "amiga", {});
//! const listing = Debugger.listing("amiga", r.bytes, r.listing); // runtime addresses
//! const a = Debugger.load("amiga", r.bytes, listing, {});        // or { rom: Uint8Array }
//! a.audio(0, 161 * 100);          // 44,061 Hz stereo on the Amiga: a sample every 161 cycles
//! ```

use crate::amiga::{amiga_rom, runtime_addresses};
use js_sys::{Array, Object, Reflect, Uint8Array};
use necro_vm::amiga::Amiga;
use necro_vm::session::{Line, Session};
use necro_vm::Debuggable;
use necro_vm::genesis::Genesis;
use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::{Bios, Psx};
use necro_vm::timeline::Found;
use wasm_bindgen::prelude::*;

fn get(o: &JsValue, key: &str) -> JsValue {
    Reflect::get(o, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

/// The error for a target the debugger does not run.
fn unknown(target: &str) -> JsValue {
    JsValue::from_str(&format!("the debugger knows psx, genesis and amiga, not '{target}'"))
}

/// What the bindings need from a session, whatever the machine.
trait DebugSession {
    fn run(&mut self, max: u64) -> String;
    fn run_back(&mut self) -> String;
    fn step_cycle(&mut self, n: i64) -> u64;
    fn step_instr(&mut self, n: i64) -> u64;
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
}

#[wasm_bindgen]
impl Debugger {
    /// A session on `exe`: a PS-X EXE for "psx", a cartridge ROM for "genesis", an AmigaOS hunk
    /// executable for "amiga". `listing` is assemble()'s, for source lines (for "amiga",
    /// `Debugger.listing`'s: it must already hold runtime addresses). For "psx", `options.bios`,
    /// `{ rom: Uint8Array, symbols: string }`, boots OpenBIOS first. For "amiga", `options.rom` (a
    /// Uint8Array, 256 or 512 KB) boots that ROM and ignores `exe`; otherwise the stand-in
    /// Kickstart is built around `exe` (`amiga_rom`).
    pub fn load(target: &str, exe: &[u8], listing: JsValue, options: JsValue) -> Result<Debugger, JsValue> {
        install_panic_hook();
        let lines: Vec<Line> = if Array::is_array(&listing) {
            Array::from(&listing)
                .iter()
                .filter_map(|e| {
                    Some(Line {
                        file: get(&e, "file").as_string()?,
                        line: get(&e, "line").as_f64()? as u32,
                        address: get(&e, "address").as_f64()? as u32,
                        length: get(&e, "length").as_f64()? as u32,
                    })
                })
                .collect()
        } else {
            vec![]
        };
        let option = |key: &str| if options.is_object() { get(&options, key) } else { JsValue::UNDEFINED };
        let s: Box<dyn DebugSession> = match target {
            "psx" => {
                let b = option("bios");
                let bios = b.is_object().then(|| Bios {
                    rom: Uint8Array::new(&get(&b, "rom")).to_vec(),
                    symbols: Symbols::parse(&get(&b, "symbols").as_string().unwrap_or_default()),
                });
                let psx = Psx::new(exe, bios).map_err(|e| JsValue::from_str(&e))?;
                Box::new(Session::new(psx, &lines))
            }
            "genesis" => {
                let md = Genesis::new(exe).map_err(|e| JsValue::from_str(&e))?;
                Box::new(Session::new(md, &lines))
            }
            "amiga" => {
                let r = option("rom");
                let rom = if r.is_object() { Uint8Array::new(&r).to_vec() } else { amiga_rom(exe)? };
                let a = Amiga::new(&rom).map_err(|e| JsValue::from_str(&e))?;
                Box::new(Session::new(a, &lines))
            }
            _ => return Err(unknown(target)),
        };
        Ok(Debugger { s, resume: None })
    }

    /// A copy of assemble()'s `listing` with each entry's `address` the one the CPU sees: for
    /// "amiga", the hunk's load address added to the entry's address in its `section` (entries
    /// outside the hunks are dropped); for "psx" and "genesis", the same entries.
    pub fn listing(target: &str, exe: &[u8], listing: JsValue) -> Result<Array, JsValue> {
        let entries: Vec<JsValue> = if Array::is_array(&listing) { Array::from(&listing).to_vec() } else { vec![] };
        let at: Vec<(usize, u32)> = entries
            .iter()
            .map(|e| {
                (get(e, "section").as_f64().unwrap_or(0.0) as usize, get(e, "address").as_f64().unwrap_or(0.0) as u32)
            })
            .collect();
        let runtime = match target {
            "psx" | "genesis" | "amiga" => runtime_addresses(target, exe, &at).map_err(|e| JsValue::from_str(&e))?,
            _ => return Err(unknown(target)),
        };
        let out = Array::new();
        for (e, address) in entries.iter().zip(runtime) {
            let Some(address) = address else { continue };
            let copy = Object::assign(&Object::new(), &Object::from(e.clone()));
            Reflect::set(&copy, &JsValue::from_str("address"), &JsValue::from_f64(address as f64))?;
            out.push(&copy);
        }
        Ok(out)
    }

    /// The timeline's lane names for `target`, in display order (empty for an unknown target).
    pub fn lanes(target: &str) -> Vec<String> {
        match target {
            "psx" => <Psx as Debuggable>::lanes().iter().map(|l| l.name()).collect(),
            "genesis" => <Genesis as Debuggable>::lanes().iter().map(|l| l.name()).collect(),
            "amiga" => <Amiga as Debuggable>::lanes().iter().map(|l| l.name()).collect(),
            _ => vec![],
        }
    }

    /// The memory spaces `memory()` can read for `target` (empty for an unknown target).
    pub fn spaces(target: &str) -> Vec<String> {
        match target {
            "psx" => <Psx as Debuggable>::spaces().iter().map(|s| s.to_string()).collect(),
            "genesis" => <Genesis as Debuggable>::spaces().iter().map(|s| s.to_string()).collect(),
            "amiga" => <Amiga as Debuggable>::spaces().iter().map(|s| s.to_string()).collect(),
            _ => vec![],
        }
    }

    /// Back to the last breakpoint hit before the cursor (JSON like run()); with none, the start.
    pub fn run_back(&mut self) -> String {
        self.s.run_back()
    }

    /// The machine description for `target`, as JSON (see `Debuggable::DESCRIPTION`): what the
    /// VS Code debugger shows and how it steps. The Mega Drive and the Amiga have none yet.
    pub fn describe(target: &str) -> Result<String, JsValue> {
        let d = match target {
            "psx" => <Psx as Debuggable>::DESCRIPTION,
            "genesis" => <Genesis as Debuggable>::DESCRIPTION,
            "amiga" => <Amiga as Debuggable>::DESCRIPTION,
            _ => return Err(unknown(target)),
        };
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

    /// Port 1's pad from the cursor on: its buttons, 1 = pressed, as the machine's `Machine::input`
    /// for port 0 reads them (the PlayStation: bit 0 Select ... 15 Square; the Mega Drive: bit 0
    /// Up ... 7 Start). The press is recorded, so replays see it; whatever was recorded after the
    /// cursor is gone.
    pub fn set_buttons(&mut self, buttons: u32) {
        self.s.set_input(0, buttons & 0xFFFF)
    }

    /// Input `value` on `port` from the cursor on (what it means depends on the machine).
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

    pub fn state(&self) -> String {
        self.s.state()
    }

    /// `len` bytes at `addr` in `space`, "cpu" (the default) or one of the machine's other spaces as
    /// `Debugger.spaces(target)` lists them (the PlayStation's vram and spu, the Mega Drive's vram,
    /// cram, vsram, z80 and frame, the Amiga's chip, rom, custom, frame and slots).
    pub fn memory(&self, addr: u32, len: u32, space: Option<String>) -> Vec<u8> {
        self.s.memory(addr, len, space.as_deref().unwrap_or("cpu"))
    }

    /// The audio made in cycles `from..to`: stereo, interleaved (an Int16Array), at the machine's
    /// rate (44,100 Hz on the PlayStation, 7,093,790 / 161 = 44,061 Hz on the Amiga).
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
