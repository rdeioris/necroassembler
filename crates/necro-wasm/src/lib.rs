//! JavaScript API for the browser:
//!
//! ```js
//! import init, { assemble, targets } from "./pkg/necro_wasm.js";
//! await init();
//! const r = assemble("LDA #$11", "6502", { "inc.s": "NOP" });
//! if (r.ok) download(r.bytes); else showErrors(r.diagnostics);
//! ```

use necroassembler::source::MemoryFs;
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

/// Assembles `source` for `target`. `files` maps names used by `.include`/`.incbin` to their
/// contents. Returns `{ ok, bytes, symbols, listing, warnings }` or `{ ok: false, diagnostics }`.
#[wasm_bindgen]
pub fn assemble(source: &str, target: &str, files: JsValue) -> Result<JsValue, JsValue> {
    let fs = files_from(&files);
    let asm = assembler_for(target, &fs).ok_or_else(|| JsValue::from_str(&format!("unknown target '{}'", target)))?;
    let out = Object::new();
    match asm.assemble_source("main.s", source) {
        Ok(o) => {
            set(&out, "ok", true);
            set(&out, "bytes", Uint8Array::from(&o.bytes[..]));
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
                listing.push(&e);
            }
            set(&out, "listing", listing);
            let warnings = Array::new();
            for w in &o.warnings {
                warnings.push(&diag(w, &o.files));
            }
            set(&out, "warnings", warnings);
        }
        Err(f) => {
            set(&out, "ok", false);
            let diags = Array::new();
            for d in &f.diagnostics {
                diags.push(&diag(d, &f.files));
            }
            set(&out, "diagnostics", diags);
        }
    }
    Ok(out.into())
}

/// `[{ name, description, isPlatform }]`
#[wasm_bindgen]
pub fn targets() -> JsValue {
    let arr = Array::new();
    for t in necroassembler::targets() {
        let o = Object::new();
        set(&o, "name", t.name);
        set(&o, "description", t.description);
        set(&o, "isPlatform", t.is_platform);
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
