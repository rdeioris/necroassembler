//! The debugger behind the playground's Debug button (web/debugger.js): a session on a
//! PlayStation program, cycle by cycle, with snapshots for going back. Cycles are numbers;
//! state, run results and events are JSON text (JSON.parse them). See necro_vm::psx::session.
//!
//! ```js
//! const r = assemble(source, "psx", {});
//! const d = Debugger.load("psx", r.bytes, r.listing, {});   // or { bios: { rom, symbols } }
//! d.set_breakpoints(["unmapped", "pc:80010010"]);
//! JSON.parse(d.run(1_000_000));   // { cycle, stop: null | { kind, text } }
//! d.step_instr(-1);               // one instruction back
//! d.audio(0, 768 * 100);            // an Int16Array: 44.1 kHz stereo, interleaved L,R
//! d.audio_peaks(0, 768 * 100, 400); // per pixel: minL, maxL, minR, maxR
//! JSON.parse(d.state());          // registers, the GTE, the 5 stages, bus, timers, DMA...
//! ```

use js_sys::{Array, Reflect, Uint8Array};
use necro_vm::psx::session::{Line, Session};
use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::Bios;
use necro_vm::timeline::Found;
use necro_vm::Lane;
use wasm_bindgen::prelude::*;

fn get(o: &JsValue, key: &str) -> JsValue {
    Reflect::get(o, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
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
    s: Session,
    /// Where the last search stopped short, to go on from.
    resume: Option<u64>,
}

#[wasm_bindgen]
impl Debugger {
    /// A session on `exe` (a PS-X EXE). `listing` is assemble()'s, for source lines.
    /// `options.bios`, `{ rom: Uint8Array, symbols: string }`, boots OpenBIOS first.
    pub fn load(target: &str, exe: &[u8], listing: JsValue, options: JsValue) -> Result<Debugger, JsValue> {
        install_panic_hook();
        if target != "psx" {
            return Err(JsValue::from_str(&format!("the debugger only knows the PlayStation (psx) so far, not '{target}'")));
        }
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
        let b = if options.is_object() { get(&options, "bios") } else { JsValue::UNDEFINED };
        let bios = b.is_object().then(|| Bios {
            rom: Uint8Array::new(&get(&b, "rom")).to_vec(),
            symbols: Symbols::parse(&get(&b, "symbols").as_string().unwrap_or_default()),
        });
        Session::new(exe, bios, &lines).map(|s| Debugger { s, resume: None }).map_err(|e| JsValue::from_str(&e))
    }

    /// The timeline's lane names, in display order.
    pub fn lanes() -> Vec<String> {
        Lane::all().iter().map(|l| l.name()).collect()
    }

    /// Back to the last breakpoint hit before the cursor (JSON like run()); with none, the start.
    pub fn run_back(&mut self) -> String {
        self.s.run_back()
    }

    /// The machine description for `target`, as JSON (see necro_vm::psx::session::DESCRIPTION).
    pub fn describe(target: &str) -> Result<String, JsValue> {
        match target {
            "psx" => Ok(necro_vm::psx::session::DESCRIPTION.to_string()),
            _ => Err(JsValue::from_str(&format!("the debugger only knows the PlayStation (psx) so far, not '{target}'"))),
        }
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

    /// Port 1's pad from the cursor on: its buttons, 1 = pressed (bit 0 Select ... 15 Square).
    /// The press is recorded, so replays see it; whatever was recorded after the cursor is gone.
    pub fn set_buttons(&mut self, buttons: u32) {
        self.s.t.set_input(0, buttons & 0xFFFF)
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

    /// `len` bytes at `addr`; `space` is "cpu" (the default), "vram" or "spu".
    pub fn memory(&self, addr: u32, len: u32, space: Option<String>) -> Vec<u8> {
        self.s.memory(addr, len, space.as_deref().unwrap_or("cpu"))
    }

    /// The audio made in cycles `from..to`: 44.1 kHz stereo, interleaved (an Int16Array).
    pub fn audio(&self, from: f64, to: f64) -> Vec<i16> {
        self.s.audio(from as u64, to as u64)
    }

    /// For the Audio lane: per pixel, the lowest and highest left and right sample.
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
        self.s.t.cycle() as f64
    }

    pub fn frontier(&self) -> f64 {
        self.s.t.frontier() as f64
    }
}
