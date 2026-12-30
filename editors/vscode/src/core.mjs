// The extension's use of the assembler, without anything of VS Code so that it can be tested under
// node: the WASM build of necroassembler (the playground's), which target a file is for, where its
// output goes, how .include and .incbin find files, and the address, bytes and cycles of each line.
// tools/editors/build.mjs copies what this needs into lib/.

import { readFileSync } from "node:fs";
import { dirname, join, isAbsolute, basename } from "node:path";
import { fileURLToPath } from "node:url";
import init, * as necro from "../lib/necro_wasm.js";
import { mnemonicOf, matchForm, formCycles, sumCycles } from "../lib/cycles.js";

const lib = join(dirname(fileURLToPath(import.meta.url)), "..", "lib");
await init({ module_or_path: readFileSync(join(lib, "necro_wasm_bg.wasm")) });
/** The WASM module itself, for the debugger (Debugger.load, Debugger.describe). */
export { necro };

/** language id -> { targets, comment } */
export const languages = JSON.parse(readFileSync(join(lib, "languages.json"), "utf8"));
const cycleTable = JSON.parse(readFileSync(join(lib, "cycles.json"), "utf8"));
const targetNames = new Set(necro.targets().map((t) => t.name));

export const version = necro.version();
export const targets = () => necro.targets();
export { sumCycles };

/** The extension of each target's output; a plain binary for the rest. */
export const OUTPUT_EXTENSIONS = { gameboy: "gb", nes: "nes", atari2600: "a26", apple2: "bin", c64: "prg", sms: "sms", genesis: "md", neogeo: "neo", amiga: "exe", gba: "gba", psx: "exe", gamecube: "dol", dos: "com", snes: "sfc", saturn: "bin" };

/** The target a file is assembled for: the setting, the file name (`game.nes.s`), the language. */
export function targetFor(fileName, languageId, setting = "") {
  if (setting && targetNames.has(setting)) return setting;
  const parts = basename(fileName).toLowerCase().split(".");
  const named = parts.slice(1, -1).reverse().find((p) => targetNames.has(p));
  if (named) return named;
  const lang = languages[languageId];
  return lang ? lang.targets[lang.targets.length > 1 ? 1 : 0] : null;
}

/** Where the output of a file goes: `game.nes.s` -> `game.nes`, `demo.amiga.s` -> `demo.exe`. */
export function outputFor(fileName, target) {
  const ext = OUTPUT_EXTENSIONS[target] || "bin";
  const dir = dirname(fileName);
  let base = basename(fileName).replace(/\.[^.]*$/, "");
  if (base.toLowerCase().endsWith("." + target)) base = base.slice(0, -target.length - 1);
  return join(dir, `${base}.${ext}`);
}

/**
 * The reader `.include` and `.incbin` go through: a path is tried next to the file that names it,
 * then in each include directory. `open(path)` gives the text of a file being edited (unsaved
 * changes included) or null; `readFile` defaults to the disk.
 */
export function reader({ includePaths = [], open = () => null, readFile = (p) => readFileSync(p) } = {}) {
  return (path, from) => {
    const candidates = isAbsolute(path) ? [path] : [...(from ? [join(dirname(from), path)] : []), ...includePaths.map((d) => join(d, path))];
    for (const c of candidates) {
      const text = open(c);
      if (text != null) return { name: c, data: text };
      try {
        return { name: c, data: new Uint8Array(readFile(c)) };
      } catch {
        // try the next place
      }
    }
    return null;
  };
}

/**
 * Assembles `source` (the text of `fileName`) for `target`. Returns the assembler's result with
 * `problems`: its errors or warnings as { severity, file, line, column, length, message }.
 */
export function assemble(source, target, fileName, { read = reader(), defines = {} } = {}) {
  const r = necro.assemble(source, target, read, { name: fileName, defines });
  r.problems = (r.ok ? r.warnings : r.diagnostics).map((d) => ({ severity: d.severity, file: d.file, line: d.line, column: d.column, length: d.length, message: d.message }));
  return r;
}

/**
 * What each line of `fileName` assembled to: Map(line -> { address, bytes, cycles, unit }).
 * `text(file)` gives the lines' source (for the cycle counts); ARM code may switch to Thumb.
 */
export function lineInfo(r, target, fileName, text) {
  const info = new Map();
  if (!r.ok) return info;
  const cpus = cycleTable.targets[target] || [];
  const comment = (Object.values(languages).find((l) => l.targets.includes(target)) || { comment: ";" }).comment;
  const lines = (text(fileName) ?? "").split(/\r?\n/);
  let cpu = cpus[0];
  const states = lines.map((l) => {
    if (/^\s*\.(thumb|code\s+16)\b/i.test(l)) cpu = "thumb";
    else if (/^\s*\.(arm|code\s+32)\b/i.test(l)) cpu = "arm";
    return cpu;
  });
  for (const e of r.listing) {
    if (e.file !== fileName || !e.length) continue;
    const bytes = (r.image || r.bytes).subarray(e.offset, e.offset + e.length);
    const lineCpu = e.cpu || states[e.line - 1];
    const table = lineCpu && cycleTable.cpus[lineCpu];
    let cycles = "";
    const w = table ? mnemonicOf(lines[e.line - 1] ?? "", comment) : null;
    if (w) {
      const m = matchForm(table, lineCpu, w.words, w.rests, bytes);
      if (m) cycles = formCycles(m.form, m.word);
    }
    const prev = info.get(e.line);
    // a line may emit more than once (a macro, .rept): keep the first address, add the bytes up
    if (prev) { prev.bytes = Uint8Array.from([...prev.bytes, ...bytes]); continue; }
    info.set(e.line, { address: e.address, bytes, cycles, unit: table?.unit || "Cycles" });
  }
  return info;
}

/** The cycles of lines a..b of a lineInfo() map, as text, or "". */
export function cyclesOf(info, a, b) {
  const sel = [];
  for (let l = a; l <= b; l++) { const i = info.get(l); if (i && i.cycles) sel.push(i); }
  if (!sel.length) return "";
  return `${sumCycles(sel.map((i) => i.cycles))} ${sel[0].unit.toLowerCase()}`;
}
