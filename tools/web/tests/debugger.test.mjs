// The WASM Debugger on a real example: run to a breakpoint, step back, read state and events.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");

function session() {
  const r = check("psx", readFileSync(join(root, "examples/psx/interrupts.s"), "utf8"));
  return { r, d: necro.Debugger.load("psx", r.bytes, r.listing, {}) };
}

test("debugger: runs to a breakpoint on the interrupt handler", () => {
  const { r, d } = session();
  d.set_breakpoints(["unmapped", "pc:" + hex8(r.symbols.handler)]);
  const res = JSON.parse(d.run(3_000_000));
  assertEqual(res.stop?.kind, "breakpoint", "stop");
  const s = JSON.parse(d.state());
  assertEqual(s.stages[4].pc, hex8(r.symbols.handler), "WB");
  assertEqual(s.stages[4].file, "main.s", "file");
  assert(s.stages[4].line > 0, "a source line");
  assertEqual(s.frontier, d.cycle(), "frontier");
  d.free();
});

test("debugger: steps back and forth by instruction and by cycle", () => {
  const { d } = session();
  d.run(100_000);
  const here = JSON.parse(d.state());
  const back = d.step_instr(-1);
  assert(back < 100_000, "went back");
  const fwd = d.step_instr(1);
  assertEqual(fwd >= back, true, "forward again");
  d.seek(100_000);
  assertEqual(JSON.parse(d.state()).regs, here.regs, "the same registers after coming back");
  assertEqual(d.step_cycle(-7), 99_993, "a cycle step");
  d.free();
});

test("debugger: events, search and memory", () => {
  const { r, d } = session();
  d.run(700_000); // past the first vblank
  const ev = JSON.parse(d.events(1_000, 1_400, ["IF", "WB", "stall", "bus"], 200));
  assert(ev.runs.some((x) => x.lane === "WB"), "WB runs");
  assertEqual(ev.too_wide, false, "too_wide");
  const c = d.find("irq", "vblank", 0, true);
  assert(c > 0 && c <= 700_000, `vblank found at ${c}`);
  const code = d.memory(0x80010000, 4, "cpu");
  assertEqual(Array.from(code), Array.from(r.bytes.subarray(0x800, 0x804)), "RAM holds the code");
  assert(necro.Debugger.lanes().includes("DMA2"), "lanes");
  d.free();
});

test("debugger: only the PlayStation, and bad breakpoints are refused", () => {
  let err = null;
  try { necro.Debugger.load("nes", new Uint8Array(16), [], {}); } catch (e) { err = String(e); }
  assert(err && err.includes("psx"), err);
  const { d } = session();
  err = null;
  try { d.set_breakpoints(["bogus"]); } catch (e) { err = String(e); }
  assert(err && err.includes("bogus"), err);
  d.free();
});

import { lineAddresses, zoom, dumpLines, colourOf } from "../../../web/debugger.js";

test("debugger view: helpers", () => {
  const m = lineAddresses([
    { file: "main.s", line: 3, address: 0x80010000, length: 0 },
    { file: "main.s", line: 3, address: 0x80010000, length: 8 },
    { file: "main.s", line: 4, address: 0x80010008, length: 4 },
    { file: "lib.s", line: 1, address: 0x8001000c, length: 4 },
  ]);
  assertEqual([...m], [[3, 0x80010000], [4, 0x80010008]], "main.s lines with code");
  assertEqual(zoom([0, 1000], 500, 0.5, 10_000), [250, 750], "zoom in around the mouse");
  assertEqual(zoom([0, 1000], 0, 2, 1500), [0, 2000], "zoom out, clamped at 0");
  assertEqual(dumpLines(0x80010000, new Uint8Array([0x41, 0x42, 0, 0xff])), ["80010000  41 42 00 ff  AB.."], "dump");
  assertEqual(colourOf("stall"), "#ff6b5b", "stalls are red");
  assertEqual(colourOf("gp0"), colourOf("gp0"), "stable colours");
});
