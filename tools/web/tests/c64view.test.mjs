// web/c64-view.js: the colours, the frame's visible area, the screen decoded in each mode from
// the VIC's memory (and against the frame the Rust side drew), the characters and the sprites;
// the SID's and the CIAs' text; the joystick and the keyboard matrix; and the windows on the
// real WASM running examples/c64.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import {
  C64, KINDS, PALETTE, codesRgba, visibleRgba, modeOf, screenCodes, charsetCodes, spritePixels, spriteBox, columnOfX,
  columnOfCycle, vicLines, sidHtml, ciaLines, noteName, KEY_NAMES, KEY_DOWN, keyOf, padOf, FRAME_WIDTH, VISIBLE_WIDTH,
  VISIBLE_HEIGHT, VISIBLE_LINES,
} from "../../../web/c64-view.js";
import { PADS, padInput, heldNames } from "../../../web/pad.js";
import { createSession } from "../../../web/debugger.js";
import { PANELS } from "../../../web/panels/index.js";
import { defaultLayout, MODE_OF } from "../../../web/desk/docks.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");

test("c64 view: the 16 colours are vic::PALETTE, and the frame's visible area", () => {
  assertEqual(PALETTE.length, 16, "16");
  assertEqual(PALETTE[2], [0x68, 0x37, 0x2B], "red");
  assertEqual(PALETTE[14], [0x6C, 0x5E, 0xB5], "light blue");
  assertEqual([...codesRgba(Uint8Array.of(0x16))], [0x35, 0x28, 0x79, 255], "the low nibble: blue");
  const frame = new Uint8Array(504 * 312);
  frame[16 * 504 + 76] = 1; // the visible area's top left
  frame[299 * 504 + 76 + 402] = 7; // its bottom right
  const d = visibleRgba(frame);
  assertEqual(d.length, VISIBLE_WIDTH * VISIBLE_HEIGHT * 4, "403 x 284");
  assertEqual([...d.slice(0, 4)], [255, 255, 255, 255], "white top left");
  assertEqual([...d.slice(-4)], [0xB8, 0xC7, 0x6F, 255], "yellow bottom right");
  const lines = frame.subarray(VISIBLE_LINES[0], VISIBLE_LINES[0] + VISIBLE_LINES[1]);
  assertEqual([...visibleRgba(lines, undefined, 16)], [...d], "from the visible lines alone");
  assertEqual([columnOfX(0x194), columnOfX(0x1E0), columnOfX(24), columnOfX(0)], [0, 76, 124, 100], "X to column");
  assertEqual(columnOfCycle(1), 0, "cycle 1 at column 0");
});

/** VIC memory with the screen at $0400, characters at $1000 and a bitmap at $2000. */
function memories() {
  const vic = new Uint8Array(0x4000), color = new Uint8Array(1024), regs = new Array(0x2F).fill(0);
  regs[0x21] = 6; regs[0x22] = 2; regs[0x23] = 5; regs[0x24] = 7;
  vic[0x400] = 1; // character 1
  vic.set([0x81, 0x1B], 0x1008); // its row 0: 10000001, row 1: 00011011
  color[0] = 14;
  vic[0x2000] = 0xF0; vic[0x2001] = 0x1B; // the bitmap's first cell, rows 0 and 1
  return { vic, color, regs };
}
const row = (codes, y, n = 8) => [...codes.slice(y * 320, y * 320 + n)];

test("c64 view: the screen in each mode (vic/graphics.rs's table)", () => {
  const { vic, color, regs } = memories();
  assertEqual([modeOf(0x1B, 0xC8), modeOf(0x1B, 0xD8), modeOf(0x3B, 0xC8), modeOf(0x3B, 0xD8), modeOf(0x5B, 0xC8), modeOf(0x7B, 0xD8)],
    [0, 1, 2, 3, 4, 7], "ECM, BMM, MCM");
  regs[0x11] = 0x1B; regs[0x16] = 0xC8;
  let c = screenCodes(vic, color, regs, 0x400, 0x1000);
  assertEqual(row(c, 0), [14, 6, 6, 6, 6, 6, 6, 14], "standard text: the colour on b0");
  assertEqual(row(c, 0, 9)[8], 6, "the next cell's character 0 is blank");
  regs[0x16] = 0xD8; // multicolour text: colour 14 has bit 3, so pairs
  c = screenCodes(vic, color, regs, 0x400, 0x1000);
  assertEqual(row(c, 1), [6, 6, 2, 2, 5, 5, 6, 6], "MC text row 1: 00 01 10 11 → b0 b1 b2 colour&7");
  color[0] = 3; // colour 0-7: hi-res
  assertEqual(row(screenCodes(vic, color, regs, 0x400, 0x1000), 0), [3, 6, 6, 6, 6, 6, 6, 3], "MC text, colour < 8: standard");
  regs[0x11] = 0x3B; regs[0x16] = 0xC8; // standard bitmap: 1 the code's high nibble, 0 its low
  c = screenCodes(vic, color, regs, 0x400, 0x2000);
  assertEqual(row(c, 0), [0, 0, 0, 0, 1, 1, 1, 1], "code 01: high 0 (set bits), low 1");
  regs[0x16] = 0xD8; // multicolour bitmap
  c = screenCodes(vic, color, regs, 0x400, 0x2000);
  assertEqual(row(c, 1), [6, 6, 0, 0, 1, 1, 3, 3], "00 b0, 01 high nibble, 10 low, 11 colour RAM");
  regs[0x11] = 0x5B; regs[0x16] = 0xC8; // ECM: the code's top bits pick the background
  vic[0x400] = 0x41; vic.set([0x81], 0x1008);
  assertEqual(row(screenCodes(vic, color, regs, 0x400, 0x1000), 0), [3, 2, 2, 2, 2, 2, 2, 3], "ECM: code $41 is character 1 on b1");
  regs[0x11] = 0x7B;
  assert(screenCodes(vic, color, regs, 0x400, 0x1000).every((v) => v === 0), "an invalid mode is black");
});

test("c64 view: the characters and the sprites", () => {
  const { vic } = memories();
  const cs = charsetCodes(vic, 0x1000, 1, 6);
  assertEqual([...cs.slice(8, 16)], [1, 6, 6, 6, 6, 6, 6, 1], "character 1 at (8, 0)");
  vic.set([0x80, 0x00, 0x01, 0x1B], 0x0800); // sprite data at $0800: row 0 then row 1's first byte
  let px = spritePixels(vic, 0x800, 2, false, 5, 7);
  assertEqual([px[0], px[1], px[23]], [3, 0, 3], "hi-res: colour + 1, 0 transparent");
  px = spritePixels(vic, 0x800, 2, true, 5, 7);
  assertEqual([...px.slice(24, 32)], [0, 0, 6, 6, 3, 3, 8, 8], "multicolour row 1: 00 none, 01 mc0, 10 colour, 11 mc1");
  assertEqual(spriteBox({ x: 24, y: 50, xexp: true, yexp: false }), { x: 124, y: 51, w: 48, h: 21 }, "its box in the frame");
});

test("c64 view: the VIC-II's, the SID's and the CIAs' text", () => {
  assertEqual(noteName(440), "A4", "A4");
  const voice = (more) => ({ freq: "1CD6", hz: 440, pw: "800", control: "41", waveform: "pulse", gate: true, sync: false, ring: false,
    test: false, level: 200, phase: "decay", attack: 0, decay: 9, sustain: 10, release: 15, ...more });
  const sid = {
    voices: [voice(), voice({ level: 0, gate: false }), voice({ ring: true })],
    filter: { fc: "400", hz: 3000, resonance: 8, routing: [true, false, false, false], mode: "low-pass", voice3_off: false, volume: 15 },
    osc3: "80", env3: 0, bus: "00", output: 0, regs: Array(25).fill("00"),
  };
  const html = sidHtml(sid);
  assertEqual((html.match(/<tr/g) ?? []).length, 3, "three voices");
  assert(html.includes('class="snd-ch off" data-voice="2"'), "a silent voice dimmed");
  assert(html.includes("440.00 Hz A4") && html.includes("ADSR 09AF"), "frequency, note, ADSR");
  assert(html.includes("voices 1 filtered"), "the routing");
  const t = { counter: "4025", latch: "4025", cr: "01", started: true, running: true, oneshot: false, counts: "φ2" };
  const cia = { pra: "7F", prb: "FF", ddra: "FF", ddrb: "00", pa: "7F", pb: "FF", ta: t, tb: { ...t, started: false }, tod: "1:00:00.0 AM",
    tod_running: true, alarm: "0:00:00.0 AM", icr: "01", flags: "timer A", mask: "01", enabled: "timer A", irq: true, sdr: "00", vic_bank: 0 };
  const l1 = ciaLines(cia, 1), l2 = ciaLines(cia, 2);
  assert(l1[1].startsWith("timer A 4025 (latch 4025) continuous"), l1[1]);
  assert(l1[4].endsWith("IRQ line low") && l2[4].endsWith("NMI line low"), "the lines");
  assert(l2[0].includes("VIC bank 0") && !l1[0].includes("VIC bank"), "CIA 2's VIC bank");
});

test("c64 keyboard and joystick: positions to matrix codes, the arrows and Ctrl on joystick 2", () => {
  assertEqual(KEY_NAMES.indexOf("A"), 10, "A is column 1, row 2");
  assertEqual(keyOf({ code: "KeyA" }, true), [[1, 10 | KEY_DOWN]], "A down");
  assertEqual(keyOf({ code: "KeyA" }, false), [[1, 10]], "A up");
  assertEqual(keyOf({ code: "Digit2", key: '"' }, true), [[1, 59 | KEY_DOWN]], "by position: Shift+2 is the C64's \"");
  assertEqual(keyOf({ code: "Enter" }, true), [[1, 1 | KEY_DOWN]], "RETURN");
  assertEqual(keyOf({ code: "ArrowUp" }, true), [[1, 52 | KEY_DOWN], [1, 7 | KEY_DOWN]], "up: RIGHT SHIFT and CRSR DOWN");
  assertEqual(keyOf({ code: "ArrowUp" }, false), [[1, 7], [1, 52]], "let go in reverse");
  assertEqual(keyOf({ code: "KeyA", repeat: true }, true), [], "a repeat holds");
  assertEqual(keyOf({ code: "ControlLeft" }, true), null, "Ctrl is the joystick's");
  assertEqual(PADS.c64.buttons, ["Up", "Down", "Left", "Right", "Fire"], "bits 0-4 of port 0");
  const p = padInput("c64");
  p.key("ArrowLeft", true); p.key("ControlLeft", true);
  assertEqual(p.held(), 0x14, "left and fire");
  assertEqual(heldNames(0x14, "c64"), "Left Fire", "names");
  assertEqual(padOf({ input: { joystick2: "left, fire" } }), 0x14, "from the state's text");
  assertEqual(padOf({ input: { joystick2: "centred" } }), 0, "centred");
});

test("c64 view: kinds, menus, stop windows and layout", () => {
  assertEqual(KINDS[0], ["", "any event"], "any first");
  for (const k of ["badline", "raster", "gate", "underflow", "bank"]) assert(KINDS.some(([x]) => x === k), k);
  assertEqual(C64.breakMenu.find((m) => m.id === "raster").args.length, 312, "every raster line");
  assertEqual(C64.ciaBreakMenu.find((m) => m.id === "cia2").args[13], ["D", "CI2ICR"], "CIA 2's ICR");
  for (const [text, win] of [
    ["SCROLY written at D011", "c64-vic"], ["raster line 030", "c64-vic"], ["badline 033 from cycle 12", "c64-vic"],
    ["SIGVOL written at D418", "c64-sid"], ["voice 2 gate on", "c64-sid"], ["CIAICR read at DC0D", "c64-cia"],
    ["CIA 2 timer A underflow", "c64-cia"], ["banking RAM, I/O, KERNAL; VIC bank 1", "c64-cia"],
    ["IRQ taken → EA31", "c64-cia"], ["NMI taken → FE43", "c64-cia"], ["breakpoint at 080D", null],
  ]) assertEqual(C64.stopWindow({ text }), win, text);
  assertEqual(C64.position({ frame: 2, scanline: 51, h: 14 }), "frame 2 · line 51·14", "position");
  assertEqual(MODE_OF.c64, "c64", "the mode");
  const l = defaultLayout("c64");
  assertEqual(l.areas.center.tabs.map((t) => t.kind), ["c64-vic"], "the VIC-II in the middle");
  assertEqual(l.areas.right.tabs.map((t) => t.kind), ["registers", "c64-sid", "c64-cia", "keyboard", "pad"], "the right");
  for (const k of ["c64-vic", "c64-sid", "c64-cia", "keyboard", "pad"]) assert(PANELS[k].modes.includes("c64"), k);
});

/** A loaded example, run `frames` PAL frames. */
function loaded(name, frames) {
  const r = check("c64", readFileSync(join(root, `examples/c64/${name}.s`), "utf8"));
  const d = necro.Debugger.load("c64", r.bytes, r.listing, {});
  d.run(19656 * frames);
  return d;
}

test("c64 view: the screen decoded from memory is what the VIC-II drew (text and bitmap)", () => {
  for (const name of ["input", "bitmap"]) {
    const d = loaded(name, 60), s = JSON.parse(d.state());
    const codes = screenCodes(d.memory(0, 0x4000, "vic"), d.memory(0, 1024, "color"), s.vic.regs.map((v) => parseInt(v, 16)),
      parseInt(s.vic.screen, 16), parseInt(s.vic.graphics, 16));
    const f = d.memory(0, FRAME_WIDTH * 312, "frame"), top = 0x30 + s.vic.yscroll, left = columnOfX(24 + s.vic.xscroll);
    let diff = 0;
    for (let y = 0; y < 200; y++) for (let x = 0; x < 320; x++) if (f[(top + y) * FRAME_WIDTH + left + x] !== codes[y * 320 + x]) diff++;
    assertEqual(diff, 0, `${name} (${s.vic.mode}): the display window pixel for pixel`);
    assert(new Set(codes).size > 1, name + " isn't one colour");
    d.free();
  }
});

/** A session on examples/c64/<name>.s; `frame` runs what a run asks for at once unless given. */
function c64Session(name, frame = () => {}) {
  const r = check("c64", readFileSync(join(root, `examples/c64/${name}.s`), "utf8"));
  const s = createSession({ Debugger: necro.Debugger, target: "c64", exe: r.bytes, listing: r.listing, desc: C64, emit: () => {}, frame });
  s.restart();
  return s;
}

test("c64 session: the starter program, the joystick's fire and a typed key reach the machine", () => {
  const app = readFileSync(join(root, "web/app.js"), "utf8");
  const starter = JSON.parse(/^ {2}"c64": ("(?:[^"\\]|\\.)*"),$/m.exec(app)[1]);
  const r = check("c64", starter);
  const frames = [];
  const s = createSession({
    Debugger: necro.Debugger, target: "c64", exe: r.bytes, listing: r.listing, desc: C64, emit: () => {},
    frame: (fn) => frames.push(fn),
  });
  s.restart();
  s.run();
  for (let i = 0; i < 120; i++) frames.shift()();
  s.stop();
  s.refresh();
  const border = s.state.vic.colours.border.n;
  assert(border !== 14, "the border changes a frame");
  s.togglePad("Fire");
  assertEqual(s.padShown(s.state), 0x10, "fire held from the cursor on");
  const at = s.state.cycle;
  s.dbg.run(19656 * 5);
  s.refresh();
  assertEqual(s.state.vic.colours.border.n, border, "fire held: the border stays");
  assertEqual(padOf(s.state), 0x10, "the machine has it");
  // a key typed while running: down on one frame, up on the next
  frames.length = 0; // the last run's tick, which does nothing now
  s.run();
  assert(s.typeKeys([...keyOf({ code: "KeyQ" }, true)]), "typed");
  frames.shift()();
  s.refresh({ light: true });
  assertEqual(s.state.input.keys, ["Q"], "Q down in the matrix");
  s.typeKeys(keyOf({ code: "KeyQ" }, false));
  frames.shift()();
  s.stop();
  s.refresh();
  assertEqual(s.state.input.keys, [], "and up");
  assert(s.state.cycle > at, "ran on");
  s.close();
});

test("c64 session: the VIC-II's state, the CPU window and the frame", () => {
  const s = c64Session("sprites");
  s.dbg.run(19656 * 30);
  s.refresh();
  const st = s.state;
  const lines = vicLines(st);
  assert(lines[0].startsWith("standard text · 25 rows, 40 columns"), lines[0]);
  assert(lines[3].includes("raster "), lines[3]);
  assertEqual(st.vic.sprites.filter((sp) => sp.on).length, 8, "eight sprites on");
  const sections = C64.cpuSections(st, null);
  assertEqual(sections.map((x) => x.title), ["6510", "Registers", "System"], "the CPU window");
  assert(sections[2].html.includes("VIC bank 0"), sections[2].html);
  const px = visibleRgba(s.dbg.memory(0, FRAME_WIDTH * 312, "frame"));
  assert(px.some((v, i) => i % 4 !== 3 && v !== px[i % 4]), "the frame isn't one colour");
  s.setExtraBreakpoints(["raster:080"], "c64-vic");
  const res = JSON.parse(s.dbg.run(19656 * 2));
  assertEqual(res.stop?.text, "raster line 080", "a raster breakpoint");
  assertEqual(C64.stopWindow(res.stop), "c64-vic", "in the VIC-II's window");
  s.close();
});

test("c64 session: the SID plays at 44,784 Hz and breaks on a gate", () => {
  const s = c64Session("sid");
  assertEqual(s.sampling, { cycles: 22, rate: 44784 }, "the rate");
  s.dbg.run(19656 * 50);
  s.refresh();
  const all = s.dbg.audio(0, s.state.cycle);
  assert(all.length > 0 && all.some((v) => v !== 0), "sound");
  assert(sidHtml(s.state.sid).includes("voice 1"), "the voices");
  s.setExtraBreakpoints(["gate:1"], "c64-sid");
  const res = JSON.parse(s.dbg.run(19656 * 100));
  assertEqual(res.stop?.text, "voice 1 gate on", "a gate breakpoint");
  assertEqual(C64.stopWindow(res.stop), "c64-sid", "in the SID's window");
  s.setExtraBreakpoints([], "c64-sid");
  s.setExtraBreakpoints(["underflow:1A"], "c64-cia");
  const u = JSON.parse(s.dbg.run(19656 * 2));
  assertEqual(u.stop?.text, "CIA 1 timer A underflow", "a CIA breakpoint");
  assertEqual(C64.stopWindow(u.stop), "c64-cia", "in the CIAs' window");
  s.close();
});

test("c64 session: a run goes a PAL frame at a time, so the picture's seam stays put", () => {
  const frames = [];
  const s = c64Session("sprites", (fn) => frames.push(fn));
  frames.length = 0;
  s.run();
  frames.shift()();
  frames.shift()();
  assertEqual(s.dbg.cycle(), 2 * 63 * 312, "two frames");
  s.stop();
  s.close();
});

test("c64 session: each key goes up where it went down, and none stays held", () => {
  const frames = [];
  const s = c64Session("input", (fn) => frames.push(fn));
  const tick = (n = 1) => { for (let i = 0; i < n; i++) frames.shift()(); };
  const keys = () => { s.refresh(); return s.state.input.keys; };
  frames.length = 0;
  assert(!s.keyDown({ code: "KeyA" }, true), "paused: no key is the machine's");
  s.run();
  // an arrow outside the Keyboard window is the joystick, and its release goes to the pad, not
  // to the keyboard's cursor keys, wherever the focus is by then
  assert(s.keyDown({ code: "ArrowRight" }, false), "the joystick");
  assertEqual(s.pad.held(), 8, "right held");
  assert(s.keyUp({ code: "ArrowRight" }), "let go");
  assertEqual(s.pad.held(), 0, "right let go");
  tick(2);
  assertEqual(keys(), [], "no cursor key typed");
  // Ctrl+key past the browser's shortcuts only for the keys the machine takes
  assert(s.takesCtrl({ code: "ArrowUp", ctrlKey: true }, false), "a joystick direction with fire held");
  assert(!s.takesCtrl({ code: "KeyR", ctrlKey: true }, false), "Ctrl+R outside the keyboard: the browser's");
  assert(s.takesCtrl({ code: "KeyR", ctrlKey: true }, true), "Ctrl+R typed to the machine");
  // fire held, then a direction: both on the joystick
  assert(s.keyDown({ code: "ControlLeft", ctrlKey: true }, false) && s.keyDown({ code: "ArrowUp", ctrlKey: true }, false), "fire and up");
  assertEqual(s.pad.held(), 0x11, "fire and up held");
  s.keyUp({ code: "ArrowUp" });
  s.keyUp({ code: "ControlLeft" });
  assertEqual(s.pad.held(), 0, "both let go");
  // a key typed, the run stopped (a breakpoint, F5): its release still reaches the machine
  assert(s.keyDown({ code: "KeyQ" }, true), "typed");
  tick();
  assertEqual(keys(), ["Q"], "Q down");
  s.stop();
  frames.length = 0; // the stopped run's tick
  assert(!s.keyUp({ code: "KeyQ" }), "the stop already let it go");
  s.run();
  tick();
  assertEqual(keys(), [], "Q up on the next run");
  // and a key let go after a stop it outlasted, or on blur
  s.keyDown({ code: "KeyW" }, true);
  tick();
  s.releaseKeys();
  tick();
  assertEqual(keys(), [], "blur lets W go");
  // Shift over the timeline isn't the pad's (Shift+drag selects there)
  s.stop();
  frames.length = 0;
  s.run();
  s.timelineHover = true;
  assert(!s.keyDown({ code: "ShiftLeft" }, false), "Shift over the timeline");
  s.timelineHover = false;
  s.stop();
  s.close();
});

test("c64 session: the real ROMs found are loaded only when asked for", () => {
  assertEqual(C64.options({ roms: { chargen: 1 }, useRoms: false }), {}, "not asked: the stubs");
  assertEqual(C64.options({ roms: { chargen: 1 }, useRoms: true }), { chargen: 1 }, "asked");
  assertEqual(C64.options({ roms: null, useRoms: true }), {}, "none found");
  assertEqual(Object.keys(C64.romFiles), ["kernal", "basic", "chargen"], "Commodore's three");
  const r = check("c64", readFileSync(join(root, "examples/c64/text.s"), "utf8"));
  const notes = [];
  const s = createSession({
    Debugger: necro.Debugger, target: "c64", exe: r.bytes, listing: r.listing, desc: C64, frame: () => {},
    emit: (ev, v) => { if (ev === "message") notes.push(v.text); }, options: { roms: { chargen: new Uint8Array(10) }, useRoms: true },
  });
  s.restart();
  assert(notes.some((t) => t.includes("4096")), "the ROM given is the one loaded: " + notes.join(" | "));
  s.restart({ ...s.options, useRoms: false });
  assert(s.dbg, "without it, the stubs");
  s.close();
});
