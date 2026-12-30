// The WASM Debugger on a real example: run to a breakpoint, step back, read state and events.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import { AMIGA } from "../../../web/amiga-view.js";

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
  assert(necro.Debugger.lanes("psx").includes("DMA2"), "lanes");
  d.free();
});

test("debugger: chained searches go from run to run, and a long one goes on where it stopped", () => {
  const { d } = session();
  d.run(300_000);
  // the first stalls are instruction cache misses at cycles 1-7, 12-18...: Next goes to where
  // each one starts, not one cycle further into the same stall
  const a = d.find("stall", "", 0, true);
  const b = d.find("stall", "", a, true);
  const c = d.find("stall", "", b, true);
  assertEqual([a, b], [2, 13], "the first stalls");
  assert(c > b + 1, `the third stall at ${c}`);
  assertEqual(d.find("stall", "", c, false), b, "Previous goes back to the start of the one before");
  // nothing matches: each call searches 20 snapshot intervals (2,000,000 cycles), then says
  // where to go on from, up to 50 intervals past the furthest the cursor has been (300,000)
  assertEqual(d.find("irq", "no such event", 0, true), undefined, "not found yet");
  assertEqual(d.resume(), 2_000_000, "forwards it stopped at");
  assertEqual(d.find("irq", "no such event", 2_000_000, true), undefined, "not found yet");
  assertEqual(d.resume(), 4_000_000, "and then at");
  assertEqual(d.find("irq", "no such event", 4_000_000, true), undefined, "not found at all");
  assertEqual(d.resume(), undefined, "50 intervals past the cursor is as far as it goes");
  assertEqual(d.find("stall", "", 2, false), undefined, "nothing before the first");
  assertEqual(d.resume(), undefined, "and nothing more to search");
  assertEqual(d.cycle(), 300_000, "the cursor stays");
  d.free();
});

test("debugger: the events window is at most 500,000 cycles wide", () => {
  const { d } = session();
  d.run(600_000);
  assertEqual(JSON.parse(d.events(0, 500_001, ["WB"], 800)).too_wide, true, "wider");
  const ev = JSON.parse(d.events(0, 500_000, lanes(), 800));
  assertEqual(ev.too_wide, false, "the widest");
  assert(ev.runs.length > 0 && ev.runs.length < 100_000, `runs merged to the width: ${ev.runs.length}`);
  d.free();
});

test("debugger: known targets only, lanes and spaces per target, bad breakpoints refused", () => {
  let err = "";
  try { necro.Debugger.load("gameboy", new Uint8Array(4), [], {}); } catch (e) { err = String(e); }
  assert(err.includes("gameboy"), "an unknown target is refused: " + err);
  err = "";
  try { necro.Debugger.load("nes", new Uint8Array(4), [], {}); } catch (e) { err = String(e); }
  assert(err.length > 0, "a file that isn't an iNES cartridge is refused");
  assertEqual(necro.Debugger.lanes("psx")[0], "IF", "PlayStation lanes");
  assertEqual(necro.Debugger.spaces("psx").join(), "cpu,vram,spu", "PlayStation spaces");
  const { d } = session();
  let bad = "";
  try { d.set_breakpoints(["nonsense"]); } catch (e) { bad = String(e); }
  assert(bad.length > 0, "refused");
  d.free();
});

test("debugger: the GTE runs, shows its registers and its commands are found", () => {
  const r = check("psx", readFileSync(join(root, "examples/psx/cube.s"), "utf8"));
  const d = necro.Debugger.load("psx", r.bytes, r.listing, {});
  const res = JSON.parse(d.run(2 * 571_212));
  assertEqual(res.stop, null, "two frames without a stop");
  const s = JSON.parse(d.state());
  assertEqual(Object.keys(s.gte.regs).length, 64, "64 registers");
  assertEqual(Object.keys(s.gte.regs)[63], "flag", "FLAG last");
  assert(Array.isArray(s.gte.flag) && typeof s.gte.busy === "number", "FLAG's bits and the countdown");
  const c = d.find("gte", "RTPT", 0, true);
  assert(c > 0, `an RTPT found at ${c}`);
  d.seek(c);
  const at = JSON.parse(d.state());
  assert(at.gte.busy > 0 && at.gte.op.startsWith("RTPT"), `busy with ${at.gte.op}`);
  assertEqual(necro.Debugger.lanes("psx").indexOf("GTE"), 5, "the GTE lane after the pipeline");
  d.free();
});

import { lineAddresses, lineBreakpoints, zoom, dumpLines, colourOf, searchStart, stoppedText, EVENTS_MAX } from "../../../web/debugger.js";
import { gteLines } from "../../../web/psx-view.js";
const lanes = () => necro.Debugger.lanes("psx");

test("debugger view: helpers", () => {
  const m = lineAddresses([
    { file: "main.s", line: 3, address: 0x80010000, length: 0 },
    { file: "main.s", line: 3, address: 0x80010000, length: 8 },
    { file: "main.s", line: 4, address: 0x80010008, length: 4 },
    { file: "lib.s", line: 1, address: 0x8001000c, length: 4 },
  ]);
  assertEqual([...m], [[3, 0x80010000], [4, 0x80010008]], "main.s lines with code");
  const banked = [
    { file: "main.s", line: 3, address: 0x8000, offset: 0x8000, length: 0 },
    { file: "main.s", line: 3, address: 0x8000, offset: 0x8000, length: 2 },
    { file: "main.s", line: 7, address: 0x8000, offset: 0x1c000, length: 3 },
    { file: "lib.s", line: 1, address: 0x8010, offset: 0x8010, length: 1 },
  ];
  assertEqual([...lineBreakpoints(banked)], [[3, "pc:00008000"], [7, "pc:00008000"]], "pc: and the address by default");
  assertEqual([...lineBreakpoints(banked, "rom")], [[3, "rom:008000"], [7, "rom:01C000"]], "rom: and the offset for banked code");
  const sms = { lineBreak: "rom", lineBreakRomBelow: 0xc000 };
  const ram = [...banked, { file: "main.s", line: 9, address: 0xc010, offset: 0x200, length: 2 }];
  assertEqual([...lineBreakpoints(ram, sms)], [[3, "rom:008000"], [7, "rom:01C000"], [9, "pc:0000C010"]], "code run from RAM is pc: its address");
  const neogeo = { lineBreak: "rom", lineBreakRam: [0x100000, 0x200000] };
  const banks = [[1, 0x200, 0x200], [2, 0x100100, 0x300], [3, 0x200000, 0x100000], [4, 0x200000, 0x200000]]
    .map(([line, address, offset]) => ({ file: "main.s", line, address, offset, length: 2 }));
  assertEqual([...lineBreakpoints(banks, neogeo)], [[1, "rom:000200"], [2, "pc:00100100"], [3, "rom:100000"], [4, "rom:200000"]], "RAM below the banks");
  const z80 = [{ file: "main.s", line: 5, address: 0x38, offset: 0x238, length: 2, cpu: "z80" }];
  assertEqual([lineBreakpoints(z80).size, lineAddresses(z80).size], [0, 0], "a line of Z80 code has no address of the main CPU's");
  assertEqual(zoom([0, 1000], 500, 0.5, 10_000), [250, 750], "zoom in around the mouse");
  assertEqual(zoom([0, 1000], 0, 2, 1500), [0, 2000], "zoom out, clamped at 0");
  assertEqual(dumpLines(0x80010000, new Uint8Array([0x41, 0x42, 0, 0xff])), ["80010000  41 42 00 ff  AB.."], "dump");
  assertEqual(dumpLines(0x0200, new Uint8Array([0x41]), 4), ["0200  41  A"], "the 6502 machines' 4 digits");
  assertEqual(dumpLines(0x12340, new Uint8Array([0x41]), 4), ["12340  41  A"], "more where the address needs them");
  assertEqual(colourOf("stall"), "#ff6b5b", "stalls are red");
  assertEqual(colourOf("gp0"), colourOf("gp0"), "stable colours");
  assertEqual(EVENTS_MAX, 500_000, "the same widest view as necro-vm's");
  const s = { kind: "stall", query: "", forward: true, cursor: 100 };
  assertEqual(searchStart(null, s), 100, "a new search starts at the cursor");
  assertEqual(searchStart({ ...s, resume: 2_000_100 }, s), 2_000_100, "searching again goes on");
  assertEqual(searchStart({ ...s, resume: 2_000_100 }, { ...s, cursor: 5 }), 5, "the cursor moved: start again");
  assertEqual(searchStart({ ...s, resume: 2_000_100 }, { ...s, forward: false }), 100, "the other way: start again");
  assertEqual(stoppedText(true, 2_000_100), "not found up to cycle 2000100 — search again to continue", "forwards");
  assertEqual(stoppedText(false, 1_000_002), "not found back to cycle 1000001 — search again to continue", "backwards");
  const regs = Object.fromEntries(Array.from({ length: 64 }, (_, k) => [k === 63 ? "flag" : `r${k}`, "00000000"]));
  regs.flag = "80020000";
  const g = gteLines({ regs, flag: ["error", "divide"], busy: 12, op: "RTPT sf=1 lm=0" });
  assertEqual(g[0], "GTE busy 12: RTPT sf=1 lm=0  FLAG 80020000 (error divide)", "the GTE's first line");
  assertEqual(g.length, 17, "16 lines of 4 registers");
  assertEqual(g[1], "r0       00000000  r1       00000000  r2       00000000  r3       00000000", "a line of registers");
  assertEqual(gteLines({ regs, flag: [], busy: 0, op: null })[0], "GTE idle  FLAG 80020000", "idle");
});

test("debugger: the polygons example draws into VRAM and shows the GPU's state", () => {
  const r = check("psx", readFileSync(join(root, "examples/psx/polygons.s"), "utf8"));
  const d = necro.Debugger.load("psx", r.bytes, r.listing, {});
  d.set_breakpoints(["unmapped", "gpufull"]);
  const res = JSON.parse(d.run(2 * 571_212));
  assertEqual(res.stop, null, "no stop");
  const s = JSON.parse(d.state());
  assert(s.gpu && s.gpu.env && s.gpu.display, "a gpu object");
  assertEqual(s.gpu.display.on, true, "display on");
  const [x, y] = s.gpu.display.start;
  const bytes = d.memory(0, 1024 * 512 * 2, "vram");
  let lit = 0;
  for (let yy = y; yy < y + s.gpu.display.height; yy++) {
    for (let xx = x; xx < x + s.gpu.display.width; xx++) {
      const a = (yy * 1024 + xx) * 2;
      if (bytes[a] | bytes[a + 1]) lit++;
    }
  }
  assert(lit > 1000, `the shown frame has drawing in it (${lit} pixels)`);
  d.free();
});

test("debugger: the audio log has a stereo sample every 768 cycles", () => {
  const r = check("psx", readFileSync(join(root, "examples/psx/audio.s"), "utf8"));
  const d = necro.Debugger.load("psx", r.bytes, r.listing, {});
  d.run(768 * 1000);
  const a = d.audio(0, 768 * 1000);
  assertEqual(a.length, 2000, "samples");
  assertEqual(d.audio_peaks(0, 768 * 1000, 10).length, 40, "peaks");
  assert(necro.Debugger.lanes("psx").includes("Audio"), "Audio lane");
  const s = JSON.parse(d.state());
  assertEqual(s.spu.voices.length, 24, "voices");
  d.free();
});

test("debugger: runs back to the previous breakpoint, and describes the machine", () => {
  const { r, d } = session();
  d.set_breakpoints(["pc:" + hex8(r.symbols.handler)]);
  JSON.parse(d.run(3_000_000));
  const hit = d.cycle();
  d.set_breakpoints([]);
  d.run(1_000);
  d.set_breakpoints(["pc:" + hex8(r.symbols.handler)]);
  const back = JSON.parse(d.run_back());
  assertEqual(back.stop?.kind, "breakpoint", "stop");
  assertEqual(d.cycle(), hit, "the same cycle");
  const desc = JSON.parse(necro.Debugger.describe("psx"));
  assertEqual(desc.machine, "psx");
  assertEqual(desc.views, ["gpu", "spu", "pad", "timeline"]);
  assertEqual(desc.memories.gpu, ["vram", 1048576]);
  assert(desc.breakpoints.some((b) => b.id === "unmapped" && b.default), "unmapped on by default");
  assertEqual(desc.audio, { cycles: 768, rate: 44100 }, "the SPU's audio log");
  assertEqual(JSON.parse(necro.Debugger.describe("genesis")).audio, { cycles: 144, rate: 53267 }, "the YM2612's");
  let threw = false;
  try { necro.Debugger.describe("gameboy"); } catch { threw = true; }
  assert(threw, "an unknown target throws");
  d.free();
});

function mdSession(example = "sprites") {
  const r = check("genesis", readFileSync(join(root, `examples/genesis/${example}.s`), "utf8"));
  return { r, d: necro.Debugger.load("genesis", r.bytes, r.listing, {}) };
}

test("debugger (Mega Drive): runs to the vblank handler, steps back, reads memory and events", () => {
  const { r, d } = mdSession();
  assertEqual(necro.Debugger.lanes("genesis")[0], "68k", "lanes");
  assertEqual(necro.Debugger.spaces("genesis").join(), "cpu,vram,cram,vsram,z80,frame", "spaces");
  d.set_breakpoints(["unmapped", "tmss", "pc:" + r.symbols.vblank.toString(16).toUpperCase().padStart(6, "0")]);
  // the first entry is the VINT left pending while the setup ran, taken as soon as `move.w #$8174`
  // enables it; the second is a frame's own vblank
  const first = JSON.parse(d.run(2_000_000));
  assertEqual(first.stop?.kind, "breakpoint", "stopped at the handler");
  const res = JSON.parse(d.run(2_000_000));
  assertEqual(res.stop?.kind, "breakpoint", "stopped at the handler again");
  const s = JSON.parse(d.state());
  assertEqual(s.machine, "genesis", "machine");
  assertEqual(s.cpu.instr.file, "main.s", "source file");
  assert(s.scanline >= 224, "in vblank: line " + s.scanline);
  const back = d.step_instr(-1);
  assert(back < res.cycle, "stepped back");
  assertEqual(d.memory(0, 4, "cram").length, 4, "CRAM");
  const ev = JSON.parse(d.events(back - 200, back, ["68k", "bus", "VDP"], 200));
  assert(ev.runs.some((x) => x.lane === "bus"), "bus cycles on the timeline");
  d.free();
});

test("debugger (Mega Drive): the pad is recorded and replayed", () => {
  // input.s is in its setup until about frame 4 (600,000 cycles); by 700,000 its main loop has
  // read the pad into D7 and set the ball's palette at FF0006h (A: PAL1, 2000h)
  const ballPal = (d) => Array.from(d.memory(0xff0006, 2, "cpu")).map((b) => b.toString(16).padStart(2, "0")).join("");
  // live: pressed at 200,000 and run on
  const { d: live } = mdSession("input");
  live.run(200_000);
  live.input(0, 0x40); // A
  live.run(500_000);
  const l = JSON.parse(live.state());
  assertEqual(l.cycle, 700_000, "ran on");
  live.free();
  // replayed: pressed at 200,000, then back before the press and its snapshot, so going on to
  // 700,000 replays it from the recording alone (no snapshot after the press exists)
  const { d } = mdSession("input");
  d.run(200_000);
  d.input(0, 0x40);
  d.seek(100_000);
  assertEqual(JSON.parse(d.state()).pad, 0, "not pressed yet");
  d.seek(700_000);
  const s1 = JSON.parse(d.state());
  assertEqual(s1.pad, 0x40, "the press replayed");
  assertEqual(s1.cpu.d, l.cpu.d, "the same registers as the live run");
  assertEqual(s1.cpu.d[7].slice(-2), "40", "the program read A");
  assertEqual(ballPal(d), "2000", "A turned the ball red");
  d.free();
  // never pressed
  const { d: none } = mdSession("input");
  none.run(700_000);
  const s0 = JSON.parse(none.state());
  assertEqual(s0.pad, 0, "no press");
  assertEqual(s0.cpu.d[7].slice(-2), "00", "nothing read");
  assertEqual(ballPal(none), "0000", "the ball's palette unchanged");
  none.free();
});

function amigaSession(example = "copperlist") {
  const r = check("amiga", readFileSync(join(root, `examples/amiga/${example}.s`), "utf8"));
  const listing = necro.Debugger.listing("amiga", r.bytes, r.listing);
  return { r, listing, d: necro.Debugger.load("amiga", r.bytes, listing, {}) };
}

test("debugger (Amiga): loads, runs to a custom register write, steps back", () => {
  const lanes = necro.Debugger.lanes("amiga");
  assertEqual(lanes[0], "68k", "first lane");
  assert(lanes.includes("Paula") && lanes.includes("Audio"), "Paula and Audio lanes");
  assertEqual(necro.Debugger.spaces("amiga").join(), "cpu,chip,rom,custom,frame,slots", "spaces");
  const { d } = amigaSession("copperlist");
  d.set_breakpoints(["custom:180"]);
  const res = JSON.parse(d.run(3_000_000));
  assertEqual(res.stop?.kind, "breakpoint", "stopped");
  assertEqual(res.stop.text, "COLOR00 (180) written", "the register");
  const s = JSON.parse(d.state());
  assertEqual(s.machine, "amiga", "machine");
  assertEqual(typeof s.copper.state, "string", "the copper's state");
  const back = d.step_instr(-1);
  assert(back < res.cycle, "stepped back");
  // the copper runs its list from just after: its first MOVEs are in the window from 2,000
  // cycles before to a little past the instruction (the first COLOR00 MOVE is after `back`)
  const ev = JSON.parse(d.events(back - 2000, back + 400, ["copper", "custom", "slots"], 200));
  assert(ev.points.some((x) => x.lane === "copper"), "a copper point");
  assertEqual(Array.from(d.memory(0, 4, "rom")), [0x00, 0x08, 0x00, 0x00], "the ROM's first long");
  d.free();
});

test("debugger (Amiga): every event kind is one the description knows", () => {
  const { d } = amigaSession("copper");
  d.run(300_000);
  const ev = JSON.parse(d.events(150_000, 290_000, necro.Debugger.lanes("amiga"), 5000));
  assertEqual(ev.too_wide, false, "too_wide");
  const known = new Set(AMIGA.kinds.map((k) => k[0]));
  known.add("many"); // the timeline's merge of several events into one run
  assert(ev.runs.length > 0, "runs");
  for (const x of [...ev.runs, ...ev.points]) assert(known.has(x.kind), `unknown kind ${x.kind} (${x.lane})`);
  d.free();
});

test("debugger (Amiga): the audio log has a stereo sample every 161 cycles", () => {
  const { d } = amigaSession("audio");
  d.run(161 * 1000);
  assertEqual(d.audio(0, 161 * 1000).length, 2000, "two values a sample");
  d.free();
});

test("debugger (Amiga): the joystick and the mouse are recorded and replayed", () => {
  const sprites = (d) => JSON.parse(d.state()).denise.sprites;
  const start = () => {
    const { d } = amigaSession("input");
    // the setup is done when the main loop first reads JOY1DAT; the inputs start after it
    d.set_breakpoints(["read:DFF00C-DFF00D"]);
    assertEqual(JSON.parse(d.run(3_000_000)).stop?.kind, "breakpoint", "reached the loop");
    d.set_breakpoints([]);
    return d;
  };
  // 5 frames on (frames are 140,000 cycles), at a cycle when the sprite lists have been read
  const AT = 760_000;
  const live = start();
  const from = live.cycle();
  live.input(1, 8); // joystick: right
  live.input(0, 20); // mouse: +20, 0
  live.run(AT);
  assertEqual(live.cycle(), from + AT, "ran on");
  const l = JSON.parse(live.state());
  assertEqual(l.input.joystick, ["right"], "the joystick");
  assertEqual(l.input.mouse_x, 20, "the mouse");
  live.free();
  // no input at the same cycle
  const none = start();
  none.run(AT);
  assertEqual(none.cycle(), from + AT, "the same cycle");
  const n = JSON.parse(none.state());
  // sprite 0 is the mouse's pointer (+20 counts), sprite 2 the joystick's smiley (2 pixels a frame
  // for 5 frames: +10); each moves by its own input alone
  assertEqual(l.denise.sprites[0].hstart - n.denise.sprites[0].hstart, 20, "the mouse's sprite");
  assertEqual(l.denise.sprites[2].hstart - n.denise.sprites[2].hstart, 10, "the joystick's sprite");
  assertEqual(n.input.joystick, [], "no joystick");
  none.free();
  // replayed: back before the inputs, then forward again from the recording alone
  const d = start();
  d.input(1, 8);
  d.input(0, 20);
  d.run(AT);
  d.seek(from - 100_000);
  assertEqual(JSON.parse(d.state()).input.mouse_x, 0, "not moved yet");
  d.seek(from + AT);
  const r = JSON.parse(d.state());
  assertEqual(r.cpu, l.cpu, "the same cpu");
  assertEqual(r.denise.sprites, l.denise.sprites, "the same sprites");
  assertEqual(r.input, l.input, "the same input");
  assertEqual(sprites(d), l.denise.sprites, "and again");
  d.free();
});

test("debugger (Amiga): no VS Code description, listings at the hunks' addresses", () => {
  let threw = "";
  try { necro.Debugger.describe("amiga"); } catch (e) { threw = String(e); }
  assert(threw.includes("amiga"), "describe throws: " + threw);
  const { listing } = amigaSession("copperlist");
  assert(listing.length > 0, "a listing");
  for (const e of listing) assert(e.address >= 0x20000, `address ${e.address.toString(16)} below the hunks' load address`);
  let err = "";
  try { necro.Debugger.load("gameboy", new Uint8Array(4), [], {}); } catch (e) { err = String(e); }
  assert(err.includes("amiga"), "the known targets name amiga: " + err);
});

// The 6502 machines: each loads an example as the playground assembles it, runs a frame, and has
// its state, its description and its audio.
const MOS6502 = [
  // [target, example, the description's audio, a lane of its own, its spaces]
  ["nes", "audio", { cycles: 40, rate: 44744 }, "PPU", "cpu,ppu,oam,palette,frame"],
  ["atari2600", "sound", { cycles: 38, rate: 31399 }, "TIA", "cpu,tia,frame"],
  ["apple2", "speaker", { cycles: 23, rate: 44370 }, "speaker", "cpu,frame"],
  ["c64", "sid", { cycles: 22, rate: 44784 }, "SID", "cpu,ram,vic,color,frame"],
];

for (const [target, example, audio, lane, spaces] of MOS6502) {
  test(`debugger (${target}): loads ${example}.s, runs a frame, has its state and audio`, () => {
    const r = check(target, readFileSync(join(root, `examples/${target}/${example}.s`), "utf8"));
    const d = necro.Debugger.load(target, r.bytes, r.listing, {});
    const desc = JSON.parse(necro.Debugger.describe(target));
    assertEqual(desc.machine, target, "described");
    assertEqual(desc.audio, audio, "the audio log's rate");
    assertEqual(desc.endian, "little", "little-endian");
    assert(necro.Debugger.lanes(target).includes(lane), `the ${lane} lane`);
    assertEqual(necro.Debugger.lanes(target)[0], "6502", "the 6502's lane first");
    assertEqual(necro.Debugger.spaces(target).join(), spaces, "spaces");
    const res = JSON.parse(d.run(desc.chunk));
    assertEqual(res.stop, null, "a frame without a stop");
    const s = JSON.parse(d.state());
    assertEqual(s.machine, target, "machine");
    assertEqual(s.cycle, desc.chunk, "cycle");
    assert(/^[0-9A-F]{4}$/.test(s.cpu.pc), "the 6502's PC: " + s.cpu.pc);
    // more frames, so every example has started its sound
    d.run(desc.chunk * 30);
    const to = d.cycle(), a = d.audio(0, to);
    assertEqual(a.length, 2 * Math.floor(to / audio.cycles), "a stereo sample every " + audio.cycles + " cycles");
    assert(a.some((v) => v !== 0), "not silent");
    assertEqual(d.memory(0, 16, "cpu").length, 16, "memory");
    d.free();
  });
}

test("debugger (apple2, c64): ROM options of the wrong size are refused", () => {
  const a2 = check("apple2", readFileSync(join(root, "examples/apple2/text.s"), "utf8"));
  let err = "";
  try { necro.Debugger.load("apple2", a2.bytes, a2.listing, { rom: new Uint8Array(100) }); } catch (e) { err = String(e); }
  assert(err.includes("12288"), "the Apple II's ROM: " + err);
  err = "";
  try { necro.Debugger.load("apple2", a2.bytes, a2.listing, { charrom: new Uint8Array(100) }); } catch (e) { err = String(e); }
  assert(err.includes("512 or 2048"), "the character ROM: " + err);
  const c64 = check("c64", readFileSync(join(root, "examples/c64/text.s"), "utf8"));
  for (const [key, size] of [["kernal", 8192], ["basic", 8192], ["chargen", 4096]]) {
    err = "";
    try { necro.Debugger.load("c64", c64.bytes, c64.listing, { [key]: new Uint8Array(10) }); } catch (e) { err = String(e); }
    assert(err.includes(String(size)), `${key}: ${err}`);
  }
  // a character ROM of the right size is taken, as an array too
  necro.Debugger.load("c64", c64.bytes, c64.listing, { chargen: new Uint8Array(4096), kernal: null }).free();
  necro.Debugger.load("c64", c64.bytes, c64.listing, { chargen: Array(4096).fill(0) }).free();
});

test("debugger (apple2, c64): a ROM option that isn't bytes is refused, not zero-filled", () => {
  const a2 = check("apple2", readFileSync(join(root, "examples/apple2/text.s"), "utf8"));
  const c64 = check("c64", readFileSync(join(root, "examples/c64/text.s"), "utf8"));
  for (const [target, bin, key, value] of [["apple2", a2, "rom", 12288], ["apple2", a2, "charrom", "2048"],
    ["c64", c64, "kernal", 8192], ["c64", c64, "chargen", { length: 4096 }]]) {
    let err = "";
    try { necro.Debugger.load(target, bin.bytes, bin.listing, { [key]: value }); } catch (e) { err = String(e); }
    assert(err.includes(`${key}: expected bytes`), `${target} ${key} = ${JSON.stringify(value)}: ${err}`);
  }
});
