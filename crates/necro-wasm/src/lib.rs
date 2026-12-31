//! JavaScript API for the browser:
//!
//! ```js
//! import init, { assemble, targets } from "./pkg/necro_wasm.js";
//! await init();
//! const r = assemble("LDA #$11", "6502", { "inc.s": "NOP" });
//! if (r.ok) download(r.bytes); else showErrors(r.diagnostics);
//! ```
//!
//! `files` may also be a function that reads a file when `.include` or `.incbin` asks for it, and a
//! fourth argument names the source and predefines symbols (as the command line's `-D`):
//!
//! ```js
//! const read = (path, from) => ({ name: resolved, data: bytes });   // or null if it is missing
//! assemble(text, "nes", read, { name: "/home/me/game.s", defines: { DEBUG: 1 } });
//! ```
//!
//! `compile_ghoul` turns a Ghoul program into source for `assemble`, taking the same arguments:
//!
//! ```js
//! const g = compile_ghoul(text, "nes", files, {});      // { ok, asm, warnings } or { ok, diagnostics }
//! const r = g.ok ? assemble(g.asm, "nes", files, {}) : g;  // its listing gives the Ghoul lines
//! ```
//!
//! `Debugger` runs an assembled PlayStation, Mega Drive or Amiga program cycle by cycle, with
//! stepping both ways, breakpoints, state, memory and event queries (see `debugger.rs`).

mod amiga;
mod debugger;
pub use amiga::{amiga_rom, runtime_addresses};
pub use debugger::{last_panic, Debugger};

use necroassembler::source::{FileProvider, MemoryFs};
use necroassembler::{assembler_for, Diagnostic, Severity};
use js_sys::{Array, Object, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;

fn set(obj: &Object, key: &str, value: impl Into<JsValue>) {
    let _ = Reflect::set(obj, &JsValue::from_str(key), &value.into());
}

fn diag(d: &Diagnostic, files: &[String]) -> Object {
    let o = Object::new();
    set(&o, "severity", if d.severity == Severity::Error { "error" } else { "warning" });
    set(&o, "file", files.get(d.span.file as usize).cloned().unwrap_or_default());
    set(&o, "line", d.span.line);
    set(&o, "column", d.span.col);
    set(&o, "length", d.span.len);
    set(&o, "message", d.message.clone());
    set(&o, "text", d.render(files));
    o
}

/// Builds the in-memory filesystem from `{ name: string | Uint8Array }`.
fn files_from(js: &JsValue) -> MemoryFs {
    let mut fs = MemoryFs::new();
    if js.is_object() {
        for entry in Object::entries(&Object::from(js.clone())).iter() {
            let pair = Array::from(&entry);
            let Some(name) = pair.get(0).as_string() else { continue };
            let value = pair.get(1);
            if let Some(text) = value.as_string() {
                fs.insert(name, text.into_bytes());
            } else if value.is_instance_of::<Uint8Array>() {
                fs.insert(name, Uint8Array::from(value).to_vec());
            }
        }
    }
    fs
}

/// Reads files through a JavaScript function `(path, from) => { name, data } | string |
/// Uint8Array | null`, where `from` is the file that names `path` (null for the main source).
struct JsFs(js_sys::Function);

impl FileProvider for JsFs {
    fn read(&self, path: &str, from: Option<&str>) -> Result<(String, Vec<u8>), String> {
        let missing = || format!("cannot open file '{}'", path);
        let from = from.map(JsValue::from_str).unwrap_or(JsValue::NULL);
        let got = self.0.call2(&JsValue::NULL, &JsValue::from_str(path), &from).map_err(|e| e.as_string().unwrap_or_else(missing))?;
        let (name, data) = if got.is_object() && !got.is_instance_of::<Uint8Array>() {
            (Reflect::get(&got, &JsValue::from_str("name")).ok().and_then(|n| n.as_string()).unwrap_or_else(|| path.to_string()), Reflect::get(&got, &JsValue::from_str("data")).unwrap_or(JsValue::NULL))
        } else {
            (path.to_string(), got)
        };
        if let Some(text) = data.as_string() {
            Ok((name, text.into_bytes()))
        } else if data.is_instance_of::<Uint8Array>() {
            Ok((name, Uint8Array::from(data).to_vec()))
        } else {
            Err(missing())
        }
    }
}

/// Calls `f` with the files JavaScript gave, by name or through a function.
fn with_files<T>(files: JsValue, f: impl FnOnce(&dyn FileProvider) -> T) -> T {
    if files.is_function() {
        f(&JsFs(files.unchecked_into()))
    } else {
        f(&files_from(&files))
    }
}

/// `options.name`, or `default`.
fn name_from(options: &JsValue, default: &str) -> String {
    Reflect::get(options, &JsValue::from_str("name")).ok().and_then(|n| n.as_string()).unwrap_or_else(|| default.into())
}

fn diags(list: &[Diagnostic], files: &[String]) -> Array {
    list.iter().map(|d| diag(d, files)).collect()
}

/// `{ name: value }` as the assembler's predefined symbols.
fn defines_from(options: &JsValue) -> Vec<(String, i64)> {
    let Ok(d) = Reflect::get(options, &JsValue::from_str("defines")) else { return vec![] };
    if !d.is_object() {
        return vec![];
    }
    Object::entries(&Object::from(d))
        .iter()
        .filter_map(|entry| {
            let pair = Array::from(&entry);
            Some((pair.get(0).as_string()?, pair.get(1).as_f64()? as i64))
        })
        .collect()
}

/// Assembles `source` for `target`. `files` maps names used by `.include`/`.incbin` to their
/// contents, or is a function that reads them (see above). `options`: `{ name, defines }`.
/// Returns `{ ok, bytes, symbols, listing, warnings }` or `{ ok: false, diagnostics }`; each listing
/// entry is `{ file, line, address, offset, length, section }`, `section` being the Amiga hunk the
/// address is in (0 for single-section targets), and `cpu: "z80"` on the lines of a `.z80` file, whose
/// `address` is the Z80's. A target whose file holds the program's bytes in another order (a `.neo`)
/// also gives `image`, the bytes as the program wrote them: the listing's `offset`s are then into it.
/// address is in (0 for single-section targets). An entry under a `.srcline` also has `originFile` and
/// `originLine`, the line of the source it was generated from.
#[wasm_bindgen]
pub fn assemble(source: &str, target: &str, files: JsValue, options: JsValue) -> Result<JsValue, JsValue> {
    with_files(files, |fs| assemble_with(source, target, fs, &options))
}

fn assemble_with(source: &str, target: &str, fs: &dyn FileProvider, options: &JsValue) -> Result<JsValue, JsValue> {
    let mut asm = assembler_for(target, fs).ok_or_else(|| JsValue::from_str(&format!("unknown target '{}'", target)))?;
    asm.defines = defines_from(options);
    let out = Object::new();
    match asm.assemble_source(&name_from(options, "main.s"), source) {
        Ok(o) => {
            set(&out, "ok", true);
            set(&out, "bytes", Uint8Array::from(&o.bytes[..]));
            if let Some(image) = &o.image {
                set(&out, "image", Uint8Array::from(&image[..]));
            }
            let syms = Object::new();
            for (k, v) in &o.symbols {
                set(&syms, k, *v as f64);
            }
            set(&out, "symbols", syms);
            let listing = Array::new();
            for l in &o.listing {
                let e = Object::new();
                set(&e, "file", o.files.get(l.span.file as usize).cloned().unwrap_or_default());
                set(&e, "line", l.span.line);
                set(&e, "address", l.address as f64);
                set(&e, "offset", l.offset as u32);
                set(&e, "length", l.len as u32);
                set(&e, "section", l.section as u32);
                if let Some(origin) = l.origin {
                    set(&e, "originFile", o.files.get(origin.file as usize).cloned().unwrap_or_default());
                    set(&e, "originLine", origin.line);
                }
                if let Some(cpu) = l.cpu {
                    set(&e, "cpu", cpu);
                }
                listing.push(&e);
            }
            set(&out, "listing", listing);
            set(&out, "warnings", diags(&o.warnings, &o.files));
        }
        Err(f) => {
            set(&out, "ok", false);
            set(&out, "diagnostics", diags(&f.diagnostics, &f.files));
        }
    }
    Ok(out.into())
}

/// Compiles the Ghoul program `source` for `target`. `files` and `options` are as in `assemble`; the
/// name is `main.ghoul` unless given. Returns `{ ok, asm, warnings }`, `asm` being source for
/// `assemble`, or `{ ok: false, diagnostics }`.
#[wasm_bindgen]
pub fn compile_ghoul(source: &str, target: &str, files: JsValue, options: JsValue) -> JsValue {
    let (name, defines) = (name_from(&options, "main.ghoul"), defines_from(&options));
    let out = Object::new();
    match with_files(files, |fs| ghoul::compile(&name, source, target, &defines, fs)) {
        Ok(c) => {
            set(&out, "ok", true);
            set(&out, "asm", c.asm);
            set(&out, "warnings", diags(&c.warnings, &c.files));
        }
        Err(f) => {
            set(&out, "ok", false);
            set(&out, "diagnostics", diags(&f.diagnostics, &f.files));
        }
    }
    out.into()
}

/// `[{ name, description, isPlatform, ghoul }]`, `ghoul` being whether Ghoul compiles for it.
#[wasm_bindgen]
pub fn targets() -> JsValue {
    let arr = Array::new();
    for t in necroassembler::targets() {
        let o = Object::new();
        set(&o, "name", t.name);
        set(&o, "description", t.description);
        set(&o, "isPlatform", t.is_platform);
        set(&o, "ghoul", ghoul::supports(t.name));
        arr.push(&o);
    }
    arr.into()
}

/// Mnemonics of a CPU or platform target (for syntax highlighting).
#[wasm_bindgen]
pub fn mnemonics(target: &str) -> Result<JsValue, JsValue> {
    let cpu = necroassembler::platform::by_name(target)
        .map(|p| p.cpu())
        .or_else(|| necroassembler::cpu::by_name(target))
        .ok_or_else(|| JsValue::from_str(&format!("unknown target '{}'", target)))?;
    let arr = Array::new();
    for m in cpu.mnemonics() {
        arr.push(&JsValue::from_str(m));
    }
    Ok(arr.into())
}

/// A platform's predefined hardware register names: `[[name, value]]` (empty for a CPU).
#[wasm_bindgen]
pub fn symbols(target: &str) -> JsValue {
    let arr = Array::new();
    if let Some(p) = necroassembler::platform::by_name(target) {
        for (name, value) in p.symbols() {
            let pair = Array::new();
            pair.push(&JsValue::from_str(name));
            pair.push(&JsValue::from_f64(*value as f64));
            arr.push(&pair);
        }
    }
    arr.into()
}

#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
