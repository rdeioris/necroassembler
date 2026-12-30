// Test helpers for the playground's tools, under node:
//
//   import { assemble, check, test } from "../harness.mjs";
//   test("nes chr", () => { const r = check("nes", source); ... });
//
// assemble() is the same WASM module the playground uses (build it with tools/build-web.sh).

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const pkg = join(root, "web", "pkg");
const wasm = await import("file://" + join(pkg, "necro_wasm.js").replace(/\\/g, "/"));
await wasm.default({ module_or_path: readFileSync(join(pkg, "necro_wasm_bg.wasm")) });

/** The WASM module itself (mnemonics(), symbols(), targets()…). */
export const necro = wasm;

/** Assembles source for target; files: { name: string | Uint8Array }. */
export function assemble(source, target, files = {}) {
  return wasm.assemble(source, target, files);
}

/** Assembles and throws with the diagnostics if it fails. Returns the result. */
export function check(target, source, files = {}) {
  const r = assemble(source, target, files);
  if (!r.ok) {
    const lines = source.split("\n");
    const msg = r.diagnostics.map((d) => `${d.text}\n    > ${lines[d.line - 1] ?? ""}`).join("\n");
    throw new Error(`does not assemble for ${target}:\n${msg}`);
  }
  return r;
}

/** The assembled output in the program's byte order: a Neo Geo cartridge's file has the P ROM's words swapped, as
 *  dumps do. */
export function inOrder(target, bytes) {
  if (target !== "neogeo") return bytes;
  const out = bytes.slice(), end = 4096 + new DataView(out.buffer, out.byteOffset).getUint32(4, true);
  for (let i = 4096; i < end; i += 2) [out[i], out[i + 1]] = [out[i + 1], out[i]];
  return out;
}

const tests = [];
/** Registers a test; run with tools/web/run_tests.mjs. */
export function test(name, fn) { tests.push([name, fn]); }

export function assertEqual(actual, expected, what = "value") {
  const a = JSON.stringify(Array.from ? (ArrayBuffer.isView(actual) ? Array.from(actual) : actual) : actual);
  const e = JSON.stringify(ArrayBuffer.isView(expected) ? Array.from(expected) : expected);
  if (a !== e) throw new Error(`${what}: expected ${e.slice(0, 300)}, got ${a.slice(0, 300)}`);
}

export function assert(cond, msg = "assertion failed") { if (!cond) throw new Error(msg); }

/** Finds `bytes` in the assembled output (to check a table landed intact). */
export function contains(haystack, needle) {
  outer: for (let i = 0; i + needle.length <= haystack.length; i++) {
    for (let j = 0; j < needle.length; j++) if (haystack[i + j] !== needle[j]) continue outer;
    return true;
  }
  return false;
}

export async function runTests() {
  let failed = 0;
  for (const [name, fn] of tests) {
    try { await fn(); console.log(`PASS ${name}`); } catch (e) { failed++; console.log(`FAIL ${name}\n  ${String(e.stack || e).split("\n").slice(0, 6).join("\n  ")}`); }
  }
  console.log(`${tests.length - failed}/${tests.length} passed`);
  return failed;
}

// a minimal stand-in for browser globals some modules touch when loaded
globalThis.ImageData ??= class ImageData {
  // new ImageData(w, h) or new ImageData(data, w, h)
  constructor(a, b, c) {
    if (typeof a === "number") { this.width = a; this.height = b; this.data = new Uint8ClampedArray(a * b * 4); }
    else { this.data = a; this.width = b; this.height = c ?? a.length / 4 / b; }
  }
};
// symbol values come back from the assembler as unsigned 32-bit numbers: compare with (x >>> 0)
