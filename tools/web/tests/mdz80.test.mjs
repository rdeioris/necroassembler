// The Mega Drive's Z80 window (web/panels/md-z80.js) and what web/md-view.js decodes for it: the
// registers and the bus state from a state fixture, the disassembly around the PC, the z80pc
// breakpoints a click on a line toggles, Step Z80's z80step and the menu's breakpoints; then the
// same on the real WASM Debugger running examples/genesis/z80.s.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import { MD, z80Bus, z80Html, dasmAround, KINDS } from "../../../web/md-view.js";
import { createSession } from "../../../web/debugger.js";
import z80Panel from "../../../web/panels/md-z80.js";
import { PANELS } from "../../../web/panels/index.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");

const Z = {
  af: "1234", bc: "0001", de: "4000", hl: "1F00", af2: "FFFF", bc2: "AAAA", de2: "BBBB", hl2: "CCCC",
  ix: "0102", iy: "0304", sp: "1FF0", pc: "0039", i: "00", r: "7F", im: "1", iff1: "true", iff2: "false",
  memptr: "0038", flags: "s-h-pnc", halted: "false", instr: { pc: "0038", text: "$0038 DI" },
  next: { pc: "0039", text: "$0039 PUSH AF" }, int: "true", wait: null,
  busreq: "false", granted: "false", reset: "false", bank: "000000",
};
// the Rust state's booleans are JSON booleans
const fixture = (more = {}) => JSON.parse(JSON.stringify({ ...Z, iff1: true, iff2: false, halted: false, int: true,
  busreq: false, granted: false, reset: false, ...more }));

test("md z80: the bus state, from running to held in reset", () => {
  assertEqual(z80Bus(fixture()), "running", "running");
  assertEqual(z80Bus(fixture({ halted: true })), "halted, waiting for an interrupt", "HALT");
  assertEqual(z80Bus(fixture({ wait: "busreq", busreq: true, granted: true })),
    "stopped by the bus request: the 68000 has its bus", "BUSREQ");
  assertEqual(z80Bus(fixture({ wait: "bank window: the 68000's bus cycle" })),
    "waiting for the 68000's bus (bank window): the 68000 ends its bus cycle", "waiting for the 68000");
  assertEqual(z80Bus(fixture({ wait: "VDP port: wait states" })),
    "holding the 68000's bus (VDP port): wait states", "the VDP port");
  assertEqual(z80Bus(fixture({ reset: true, busreq: true })), "held in reset", "reset wins");
  assertEqual(z80Bus(fixture({ busreq: true })), "running, asked for its bus: stops before its next bus cycle", "asked");
});

test("md z80: the registers, the alternate set, I, R, IM, the enables and MEMPTR from a state", () => {
  const html = z80Html(fixture(), fixture({ af: "0000" }), [], new Set());
  for (const want of ["1234", "0001", "4000", "1F00", "FFFF", "AAAA", "BBBB", "CCCC", "0102", "0304", "1FF0", "0039",
    "7F", "0038", "s-h-pnc", "$0038 DI", "$0039 PUSH AF"]) assert(html.includes(want), "shows " + want);
  for (const name of ["af'", "bc'", "de'", "hl'", "ix", "iy", "sp", "pc", "memptr"]) assert(html.includes(name), "names " + name);
  assert(/IM 1/.test(html) && /IFF1 1/.test(html) && /IFF2 0/.test(html), "IM and the enables");
  assert(/INT asserted/.test(html), "the INT line");
  assert(/<span class="chg">af\s+1234<\/span>/.test(html), "a changed register is lit");
  assert(/data-addr="1F00"/.test(html), "a register's address opens memory");
});

test("md z80: the disassembly marks the current line and the breakpoints", () => {
  const lines = [{ pc: "0038", bytes: "F3", text: "DI" }, { pc: "0039", bytes: "F5", text: "PUSH AF" }];
  const html = z80Html(fixture(), null, lines, new Set([0x39]));
  assert(/<tr data-pc="0038" class="cur">/.test(html), "the instruction running is marked");
  assert(/<tr data-pc="0039" class="bp">/.test(html), "a breakpoint");
  assert(/data-addr="0038"/.test(html), "the address opens memory");
  assert(html.includes("PUSH AF") && html.includes("F5"), "text and bytes");
});

test("md z80: the disassembly starts before the PC on an instruction boundary", () => {
  // a fake memory of 1-, 2- and 3-byte instructions: length from the byte's low 2 bits (0 -> 1)
  const mem = new Uint8Array(0x10000);
  for (let a = 0; a < 0x100;) { const n = [1, 1, 2, 3][a % 4]; mem[a] = n; a += n; }
  const dasm = (addr, n) => {
    const out = [];
    for (let a = addr, k = 0; k < n; k++) { const len = Math.max(1, mem[a & 0xFFFF]); out.push({ pc: (a & 0xFFFF).toString(16).toUpperCase().padStart(4, "0"), bytes: "", text: "op" }); a += len; }
    return out;
  };
  const lines = dasmAround(dasm, 0x40, 8, 24);
  assertEqual(lines.length, 24, "24 lines");
  const at = lines.findIndex((l) => l.pc === "0040");
  assertEqual(at, 8, "8 before the PC");
  const near = dasmAround(dasm, 2, 8, 24);
  assertEqual(near[0].pc, "0000", "nothing before 0");
  assertEqual(near.findIndex((l) => l.pc === "0002"), 2, "the PC after what fits");
});

test("md z80: the menu's breakpoints, the stops it brings forward, the search's kinds", () => {
  assertEqual(MD.breakMenu.map((m) => m.id), ["z80int", "z80bank", "ymkey", "ymtimer"], "the menu");
  assertEqual(MD.breakMenu.find((m) => m.id === "ymkey").args.map(([v]) => v), ["", "1", "2", "3", "4", "5", "6"], "ymkey:N");
  assertEqual(MD.breakMenu.find((m) => m.id === "ymtimer").args.map(([v]) => v), ["", "A", "B"], "ymtimer:A/B");
  assertEqual(MD.stopWindow({ kind: "breakpoint", text: "Z80 breakpoint at $0038" }), "md-z80", "z80pc");
  assertEqual(MD.stopWindow({ kind: "breakpoint", text: "Z80 step: the instruction at $0038 retired" }), "md-z80", "z80step");
  assertEqual(MD.stopWindow({ kind: "breakpoint", text: "VDP DMA started" }), null, "not the Z80's");
  for (const k of ["busreq", "int", "key", "timer"]) assert(KINDS.some(([kind]) => kind === k), "the search finds " + k);
  assertEqual(MD.labels.z80, "Z80 (RAM, bank window)", "the memory window's z80 space");
  assertEqual(PANELS["md-z80"].modes, ["md"], "for the Mega Drive");
});

test("md view: the System line says how the Z80's bus stands and who owns the 68000's", () => {
  const s = {
    cpu: { d: [], a: [], sr: "2700", flags: "" }, irq: { ipl: 0 }, vdp: {}, pad: 0, tmss: false, frame: 0, scanline: 0, pixel: 0,
    busowner: "Z80 VDP port", z80: fixture({ busreq: true, reset: true }),
  };
  const system = () => MD.cpuSections(s, null).find((x) => x.title === "System").html;
  assert(system().includes("bus owner the Z80, at the VDP's ports ($7F00)"), "the VDP port owner");
  assert(system().includes("bus asked for: no grant while held in reset"), "reset holds the grant back");
  s.busowner = "Z80 bank window";
  s.z80 = fixture({ busreq: true });
  assert(system().includes("bus owner the Z80, through its bank window"), "the bank window owner");
  assert(system().includes("bus asked for, granted when it stops before its next bus cycle"), "not granted yet");
  s.z80 = fixture({ busreq: true, granted: true });
  assert(system().includes("bus taken by the 68000"), "granted");
});

// A window body for the panel: elements found by selector are stubs that keep their listeners and
// what was written into them.
function fakeRoot() {
  const els = new Map();
  const el = () => ({
    innerHTML: "", textContent: "", value: "", checked: false, title: "", disabled: false, dataset: {}, listeners: {},
    classList: { add() {}, toggle() {} }, offsetParent: {},
    addEventListener(t, f) { (this.listeners[t] ||= []).push(f); },
    fire(t, e) { for (const f of this.listeners[t] || []) f(e); },
  });
  const r = el();
  r.ownerDocument = { defaultView: {} };
  r.querySelector = (sel) => { if (!els.has(sel)) els.set(sel, el()); return els.get(sel); };
  r.els = els;
  return r;
}
// an event on an element inside the window, found by closest()
const on = (attrs) => ({ target: { closest: (sel) => { const k = sel.match(/\[data-(\w+)\]/)[1]; return k in attrs ? { dataset: { [k]: attrs[k] } } : null; } } });

function mountFake(session, state = {}) {
  const handlers = {}, opened = [];
  const ctx = {
    state, signal: new AbortController().signal, session: () => session,
    on: (ev, fn) => { (handlers[ev] ||= []).push(fn); }, setTitle() {}, open: (...a) => opened.push(a),
  };
  const rootEl = fakeRoot();
  const m = z80Panel.mount(rootEl, ctx);
  return { m, root: rootEl, emit: (ev, v) => (handlers[ev] || []).forEach((f) => f(v)), opened };
}

function fakeSession() {
  const sets = [];
  const s = {
    running: false, runs: 0, state: { cycle: 1, z80: fixture() },
    dbg: { z80_dasm: (a, n) => JSON.stringify(Array.from({ length: n }, (_, k) => ({ pc: ((a + k) & 0xFFFF).toString(16).toUpperCase().padStart(4, "0"), bytes: "00", text: "NOP" }))) },
    setExtraBreakpoints: (list, owner) => sets.push([owner, list]),
    run() { this.runs++; },
  };
  return { s, sets, last: () => sets[sets.length - 1] };
}

test("md z80 window: renders the registers and the disassembly from the state", () => {
  const { s } = fakeSession();
  const { root } = mountFake(s);
  const body = root.querySelector("#dbgz80body").innerHTML;
  assert(body.includes("1F00") && body.includes("s-h-pnc"), "registers");
  assert(/<tr data-pc="0038" class="cur">/.test(body), "the line running, marked");
});

test("md z80 window: a click on a line toggles its z80pc breakpoint", () => {
  const { s, last } = fakeSession();
  const { root, m } = mountFake(s);
  const body = root.querySelector("#dbgz80body");
  body.fire("click", on({ pc: "0038" }));
  assertEqual(last(), ["md-z80", ["z80pc:0038"]], "set");
  assert(/<tr data-pc="0038" class="cur bp">/.test(body.innerHTML), "drawn");
  assertEqual(m.state().bps, ["0038"], "kept in the layout");
  body.fire("click", on({ pc: "0038" }));
  assertEqual(last(), ["md-z80", []], "cleared");
});

test("md z80 window: an address opens the memory window's z80 space", () => {
  const { s } = fakeSession();
  const { root, opened } = mountFake(s);
  root.querySelector("#dbgz80body").fire("click", on({ addr: "1F00", pc: "0038" }));
  assertEqual(opened, [["memory", { space: "z80", addr: 0x1F00 }, { reuse: true }]], "opened");
});

test("md z80 window: Step Z80 adds z80step and runs; the stop takes it away", () => {
  const { s, last } = fakeSession();
  const { root, emit } = mountFake(s, { bps: ["0100"] });
  assertEqual(last(), ["md-z80", ["z80pc:0100"]], "the layout's breakpoints on mount");
  root.querySelector("#dbgz80step").fire("click", {});
  assertEqual(last(), ["md-z80", ["z80pc:0100", "z80step"]], "z80step");
  assertEqual(s.runs, 1, "runs");
  emit("running", true);
  assertEqual(last()[1].includes("z80step"), true, "kept while running");
  emit("running", false);
  assertEqual(last(), ["md-z80", ["z80pc:0100"]], "one-shot");
});

test("md z80 window: the menu's checkboxes and their channel or timer", () => {
  const { s, last } = fakeSession();
  const { root, m } = mountFake(s);
  const menu = root.querySelector("#dbgz80break");
  menu.fire("change", { target: { dataset: { arg: "ymkey" }, value: "3" } });
  menu.fire("change", { target: { dataset: { break: "ymkey" }, checked: true } });
  assertEqual(last(), ["md-z80", ["ymkey:3"]], "ymkey:3");
  menu.fire("change", { target: { dataset: { break: "z80int" }, checked: true } });
  menu.fire("change", { target: { dataset: { break: "ymtimer" }, checked: true } });
  assertEqual(last(), ["md-z80", ["z80int", "ymkey:3", "ymtimer"]], "in the menu's order");
  menu.fire("change", { target: { dataset: { arg: "ymkey" }, value: "" } });
  assertEqual(last(), ["md-z80", ["z80int", "ymkey", "ymtimer"]], "any channel");
  menu.fire("change", { target: { dataset: { break: "z80int" }, checked: false } });
  assertEqual(m.state().breaks, { ymkey: "", ymtimer: "" }, "kept in the layout");
  m.unmount();
  assertEqual(last(), ["md-z80", []], "closing the window takes them away");
});

// the real thing
function md() {
  const r = check("genesis", readFileSync(join(root, "examples/genesis/z80.s"), "utf8"));
  const events = [], frames = [];
  const s = createSession({
    Debugger: necro.Debugger, target: "genesis", exe: r.bytes, listing: r.listing, desc: MD,
    emit: (ev, v) => events.push([ev, v]), frame: (f) => frames.push(f),
  });
  const flush = () => { let n = 0; while (frames.length && n++ < 2000) frames.shift()(); };
  return { s, events, flush, last: (ev) => events.filter((e) => e[0] === ev).map((e) => e[1]).pop() };
}

test("md z80: the WASM disassembles the Z80's space, its RAM and the bank window", () => {
  const h = md();
  h.s.restart();
  h.s.setExtraBreakpoints(["z80pc:0038"], "md-z80");
  h.s.run();
  h.flush();
  assertEqual(h.last("stop")?.text, "Z80 breakpoint at $0038", "the interrupt handler");
  const lines = JSON.parse(h.s.dbg.z80_dasm(0x38, 3));
  assertEqual(lines.length, 3, "three");
  assertEqual(lines[0].pc, "0038", "from the address");
  assertEqual(lines[1].pc, (0x38 + lines[0].bytes.split(" ").length).toString(16).toUpperCase().padStart(4, "0"), "one after the other");
  assertEqual(h.s.dbg.memory(0x38, 1, "z80")[0], parseInt(lines[0].bytes.slice(0, 2), 16), "the same bytes as the memory window");
  assertEqual(h.s.dbg.memory(0x4000, 1, "z80")[0], 0xFF, "the YM2612 isn't read");
  assertEqual(h.s.dbg.memory(0x8000, 4, "z80").join(), h.s.dbg.memory(0, 4, "cpu").join(), "bank 0: the cartridge");
  let err = "";
  const psx = necro.Debugger.load("psx", check("psx", "nop\n").bytes, [], {});
  try { psx.z80_dasm(0, 1); } catch (e) { err = String(e); }
  assert(err.includes("no Z80"), "the PlayStation has none: " + err);
  psx.free();
  h.s.close();
});

test("md z80: Step Z80 on the machine stops after one Z80 instruction", () => {
  const h = md();
  h.s.restart();
  h.s.setExtraBreakpoints(["z80pc:0038"], "md-z80");
  h.s.run();
  h.flush();
  const at = h.s.state.cycle;
  h.s.setExtraBreakpoints(["z80step"], "md-z80");
  h.s.run();
  h.flush();
  // the stop at $0038 came as it retired: the step retires the one after it
  const next = (0x38 + JSON.parse(h.s.dbg.z80_dasm(0x38, 1))[0].bytes.split(" ").length).toString(16).toUpperCase().padStart(4, "0");
  assertEqual(h.last("stop")?.text, `Z80 step: the instruction at $${next} retired`, "one instruction");
  assert(h.s.state.cycle > at, "moved on");
  h.s.close();
});

test("session: each window's extra breakpoints are kept apart", () => {
  const h = md();
  h.s.restart();
  h.s.setExtraBreakpoints(["z80int"], "md-z80");
  h.s.setExtraBreakpoints(["z80int"], "md-sound");
  h.s.setExtraBreakpoints(["z80pc:0038"], "md-z80");
  h.s.run();
  h.flush();
  assert(h.last("stop")?.text.startsWith("Z80 interrupt taken"), "the other window's list stays: " + h.last("stop")?.text);
  h.s.setExtraBreakpoints([], "md-sound");
  h.s.run();
  h.flush();
  assertEqual(h.last("stop")?.text, "Z80 breakpoint at $0038", "a window's list replaces only its own");
  h.s.close();
});
