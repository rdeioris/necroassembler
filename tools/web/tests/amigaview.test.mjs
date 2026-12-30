// web/m68k-view.js and web/amiga-view.js: the 68000 shared with the Mega Drive, and the Amiga's
// description: DMA slots, the copper list, minterms, bitplanes, the frame buffer, Paula, the
// System section and the windows a stop is about.
import { test, assert, assertEqual } from "../harness.mjs";
import { m68kSections } from "../../../web/m68k-view.js";
import {
  AMIGA, KINDS, SAMPLE_RATE, SAMPLE_CYCLES, slotName, slotColour, copperList, minterm, decodePlanes, frameToRgba,
  paulaHeader, channelRows, systemLines, displayHover, slotsHover, planeWidth, beamPixel, spriteData, spritePixels,
  blitterLines, copperStatus, colourTable, planePalette, ehb, paulaBreakpoints, blockStrip,
} from "../../../web/amiga-view.js";
import { PANELS } from "../../../web/panels/index.js";
import { portsOf } from "../../../web/pad.js";
import { playheadAt, playRange } from "../../../web/audio.js";
import * as docks from "../../../web/desk/docks.js";
import { PAULA_CLOCK } from "../../../web/tools/amiga/paula.js";
import { PINNED, PINNED_PREV, PINNED_68000, PINNED_REGISTERS } from "./fixtures-md.mjs";

test("amiga view: the 68000's sections are the Mega Drive's, character for character", () => {
  const out = m68kSections(PINNED.cpu, PINNED_PREV.cpu).map((x) => x.title + "\n" + x.html).join("\n");
  assertEqual(out, PINNED_68000 + "\n" + PINNED_REGISTERS, "68000 and Registers");
});

test("amiga view: DMA slots by owner code", () => {
  assertEqual(slotName(0), "free", "0");
  assertEqual(slotName(1), "refresh", "1");
  assertEqual(slotName(4), "audio 1", "4");
  assertEqual(slotName(14), "sprite 7", "14");
  assertEqual(slotName(15), "bitplane 1", "15");
  assertEqual(slotName(21), "copper", "21");
  assertEqual(slotName(23), "CPU", "23");
  const colours = Array.from({ length: 24 }, (_, i) => slotColour(i));
  assertEqual(new Set(colours).size, 24, "24 distinct colours");
});

test("amiga view: the copper list reads MOVE, WAIT and SKIP", () => {
  const l = copperList(new Uint8Array([0x01, 0x80, 0x0F, 0x00, 0x2C, 0x07, 0xFF, 0xFE, 0xFF, 0xFF, 0xFF, 0xFE]), 0x1000, 0x1004);
  assertEqual(l.map((x) => x.text).join("|"), "MOVE COLOR00,$0F00|WAIT $2C,$06|WAIT $FF,$FE (end)", "texts");
  assertEqual(l.map((x) => x.addr).join(), [0x1000, 0x1004, 0x1008].join(), "addresses");
  assertEqual(l.map((x) => x.here).join(), "false,true,false", "here");
  assertEqual(copperList(new Uint8Array([0x40, 0x01, 0xFF, 0x01]), 0, 0)[0].text, "SKIP $40,$00 mask $FF,$00", "skip, horizontal position not compared");
  assertEqual(copperList(new Uint8Array([0x40, 0x01, 0xFF, 0xFF]), 0, 0)[0].text, "SKIP $40,$00", "skip, every bit compared");
  assertEqual(copperList(new Uint8Array([0x40, 0x01, 0x80, 0x00]), 0, 0)[0].text, "WAIT $40,$00 mask $80,$00", "no bit compared");
});

test("amiga view: minterms as expressions", () => {
  assertEqual(minterm(0xCA), "AB + aC", "$CA");
  assertEqual(minterm(0xF0), "A", "$F0");
  assertEqual(minterm(0x00), "0", "$00");
});

test("amiga view: bitplanes decode to colour indices", () => {
  const chip = new Uint8Array(0x100);
  chip.set([0x80, 0x00, 0x00, 0x01], 0x10); // plane 1: $8000, $0001
  chip.set([0xC0, 0x00, 0x00, 0x00], 0x40); // plane 2: $C000, $0000
  const px = decodePlanes(chip, [0x10, 0x40], [0, 0], 2, 16, 2);
  assertEqual(px.length, 32, "w x h");
  assertEqual([px[0], px[1], px[2], px[16 + 15]].join(), "3,2,0,1", "pixels");
});

test("amiga view: the frame buffer's 0RGB words become RGBA", () => {
  assertEqual([...frameToRgba(new Uint8Array([0x00, 0x0F, 0xF0, 0x00]), 2, 1)].join(), "255,0,0,255,0,255,0,255", "red, green");
});

const channel = (over = {}) => ({
  dma: false, state: "idle", lc: "000000", len: 0, per: 0, vol: 0, dat: "0000", pt: "000000", left: 0, count: 0, output: 0, ...over,
});
const PAULA = {
  intena: { value: "4021", inten: true, bits: ["TBE", "VERTB"] },
  intreq: { value: "0020", bits: ["VERTB"] },
  level: 3,
  adkcon: "0000",
  channels: [channel({ dma: true, state: "high byte", lc: "0257C4", len: 16, per: 428, vol: 64, pt: "0257CA", left: 13, output: 90 }),
    channel(), channel(), channel()],
};

test("amiga view: Paula's header and channels", () => {
  assertEqual(paulaHeader(PAULA), "INTENA INTEN TBE VERTB · INTREQ VERTB · level 3 · ADKCON 0000", "header");
  const r = channelRows(PAULA);
  assertEqual(r.length, 4, "four channels");
  assertEqual(r[0].hz, Math.round(PAULA_CLOCK.pal / 428), "the period's rate");
  assertEqual(r[0].dma + "," + r[1].dma, "true,false", "DMA");
  assertEqual(r[0].n + " " + r[0].state + " " + r[0].lc + " " + r[0].len + " " + r[0].vol + " " + r[0].left, "0 high byte 0257C4 16 64 13", "fields");
  assertEqual(r[1].hz, 0, "no period, no rate");
  assertEqual(paulaHeader({ ...PAULA, intena: { value: "0000", inten: false, bits: [] }, intreq: { value: "0000", bits: [] } }),
    "INTENA - · INTREQ - · level 3 · ADKCON 0000", "nothing enabled");
});

const timer = (count, latch, running) => ({ count, latch, cr: running ? "01" : "00", running, oneshot: false });
const cia = (over = {}) => ({
  pra: "FF", prb: "FF", ddra: "00", ddrb: "00", ta: timer("0000", "0000", false), tb: timer("0000", "0000", false),
  tod: "000000", tod_latched: null, tod_stopped: false, alarm: "000000", sdr: "00", icr: [], mask: [], irq: false, ...over,
});
const AMIGA_STATE = {
  machine: "amiga", cycle: 3000000, frame: 21, scanline: 34, pixel: 422,
  cpu: PINNED.cpu, halted: null, beam: { v: 34, h: 211, lof: true },
  paula: PAULA,
  cia_a: cia({ pra: "7C", ta: timer("1234", "FFFF", true), icr: ["TA"], mask: ["TA", "FLG"], tod: "000123" }),
  cia_b: cia(),
  overlay: false,
  input: { joystick: ["up", "fire"], mouse_x: 12, mouse_y: 250, left: true, right: false },
  pad: 17,
};

test("amiga view: the CPU tab's System section", () => {
  assertEqual(AMIGA.cpuSections(AMIGA_STATE, null).map((x) => x.title).join(), "68000,Registers,System", "sections");
  const lines = systemLines(AMIGA_STATE);
  assertEqual(lines[0], "INTENA INTEN TBE VERTB · INTREQ VERTB · IPL 3", "interrupts");
  assertEqual(lines[1], "CIA-A TA $1234/$FFFF running · TB stopped · ICR TA · mask TA FLG · TOD 000123", "CIA-A");
  assertEqual(lines[2], "CIA-B TA stopped · TB stopped · ICR - · mask - · TOD 000000", "CIA-B");
  assertEqual(lines[3], "overlay off · LED on", "overlay and LED");
  assertEqual(lines[4], "joystick: Up Fire · mouse 12,250 · left", "controllers");
  assertEqual(lines[5], "frame 21 · line 34 · h 211", "beam");
  assertEqual(lines.length, 6, "not halted");
  const text = AMIGA.cpuSections(AMIGA_STATE, null)[2].html;
  assertEqual(text.includes("overlay off") && text.includes("joystick: Up Fire"), true, "the System text");
  const halted = systemLines({ ...AMIGA_STATE, halted: "double bus fault", pad: 0, input: { ...AMIGA_STATE.input, left: false } });
  assertEqual(halted[4], "joystick: none · mouse 12,250", "nothing held");
  assertEqual(halted.at(-1), "halted: double bus fault", "halted");
});

test("amiga view: the description", () => {
  assertEqual(AMIGA.target + " " + AMIGA.cpu, "amiga 68000", "target");
  assertEqual(AMIGA.spaces.join(), "cpu,chip,rom,custom,frame,slots", "spaces");
  assertEqual(AMIGA.spaces.every((s) => AMIGA.labels[s]), true, "every space labelled");
  assertEqual(AMIGA.spaceAddress("cpu") + " " + AMIGA.spaceAddress("chip") + " " + AMIGA.spaceAddress("rom"), "00020000 00020000 00000000", "addresses");
  assertEqual(AMIGA.stopWindow({ text: "AUD2 requested" }), "amiga-paula", "Paula");
  assertEqual(AMIGA.stopWindow({ text: "blit started: BLTSIZE ..." }), "amiga-chipset", "a blit");
  assertEqual(AMIGA.stopWindow({ text: "copper instruction at 022A2C" }), "amiga-chipset", "the copper");
  assertEqual(AMIGA.stopWindow({ text: "write at 000100" }), null, "a watchpoint");
  assertEqual(AMIGA.position(AMIGA_STATE), "frame 21 · line 34", "position");
  assertEqual(AMIGA.focusLine(AMIGA_STATE), 7, "focus");
  assertEqual(JSON.stringify(portsOf(0x11, 0, "amiga")) + " " + AMIGA.mousePort, "[[1,17]] 0", "ports: the joystick on 1, the mouse on 0");
  assertEqual(SAMPLE_RATE + " " + SAMPLE_CYCLES, "44061 161", "audio");
  assertEqual(AMIGA.audio.rate + " " + AMIGA.audio.cycles, "44061 161", "audio in the description");
});

test("amiga view: the search's event kinds", () => {
  const kinds = KINDS.map(([k]) => k);
  assertEqual(kinds[0], "", "any event first");
  const want = [
    // the core's
    "instr", "exception", "fetch", "read", "write", "tas", "iack", "wait", "int", "ipl", "line", "vblank", "window", "input",
    // Task 18b's
    "MOVE", "WAIT", "SKIP", "waiting", "blit", "custom", "block", "on", "off", "dat", "underflow", "alarm", "icr",
    "port", "reg", "dma", "cpu",
  ];
  assertEqual(want.filter((k) => !kinds.includes(k)).join(), "", "every kind");
  assertEqual(new Set(kinds).size, kinds.length, "no kind twice");
});

const denise = (strt, stop, hires) => ({ bplcon0: { hires }, ddf: { strt, stop } });

test("amiga view: the chipset panel's pixels: the display, the slot map, the planes' width", () => {
  assertEqual(displayHover(0, 0), { line: 0x1A, x: 0x3C }, "the frame's origin");
  assertEqual(displayHover(8, 2), { line: 0x1B, x: 0x40 }, "two rows a line, two high-res columns a low-res pixel");
  assertEqual(slotsHover(227 * 44 + 20), { line: 44, h: 20 }, "227 CCKs a line");
  assertEqual(planeWidth(denise("0038", "00D0", false)), 320, "low-res $38-$D0");
  assertEqual(planeWidth(denise("003C", "00D4", true)), 640, "high-res $3C-$D4");
  assertEqual(planeWidth(denise("00D0", "0038", false)), 0, "stop before start: nothing");
  assertEqual(beamPixel({ v: 0x1B, h: 0x20 }), { x: 8, y: 2 }, "the beam: CCK h is low-res pixel 2h");
});

test("amiga view: the chipset panel is registered for the Amiga, in the centre", () => {
  assertEqual(PANELS["amiga-chipset"]?.modes, ["amiga"], "modes");
  assertEqual(PANELS["amiga-chipset"].title, "Chipset", "title");
  assertEqual(docks.HOME["amiga-chipset"], "center", "home");
});

const sprite = (over = {}) => ({ pt: "001000", vstart: 0x40, vstop: 0x50, dma: "control", ...over });

test("amiga view: where a sprite's data is, from its pointer and its DMA state", () => {
  assertEqual(spriteData(sprite(), 0x10), { addr: 0x1004, rows: 16 }, "before its control words");
  assertEqual(spriteData(sprite({ dma: "waiting" }), 0x30), { addr: 0x1000, rows: 16 }, "control words read");
  assertEqual(spriteData(sprite({ dma: "data", pt: "001010" }), 0x44), { addr: 0x1000, rows: 16 }, "four rows in");
  assertEqual(spriteData(sprite({ pt: "001040" }), 0x60), { addr: 0x1000, rows: 16 }, "shown, at the next control words");
  assertEqual(spriteData(sprite({ dma: "done", pt: "001044" }), 0x60), { addr: 0x1000, rows: 16 }, "after the end");
  assertEqual(spriteData(sprite({ vstart: 0x50, vstop: 0x40 }), 0x10).rows, 0, "no lines");
  const chip = new Uint8Array(0x20);
  chip.set([0x80, 0x01, 0xC0, 0x00], 4); // row 0: DATA $8001, DATB $C000
  const px = spritePixels(chip, 4, 1);
  assertEqual([px[0], px[1], px[2], px[15]].join(), "3,2,0,1", "DATA the low bit, DATB the high");
});

test("amiga view: the blitter's and the copper's text", () => {
  const b = {
    bltcon0: "09F0", bltcon1: "0000", ash: 0, bsh: 0, use: "AD", minterm: "F0", mode: "area", desc: false, fill: "none", fci: false,
    afwm: "FFFF", alwm: "FFFF", pt: ["001000", "000000", "000000", "002000"], mod: [0, 0, 0, 0], dat: ["0000", "0000", "0000"],
    width: 20, height: 200, busy: true, starting: false, zero: true, line_mode: false, x: 3, y: 10, channel: "A",
  };
  const t = blitterLines(b).join("\n");
  assert(t.includes("minterm $F0 = A"), "the minterm: " + t);
  assert(t.includes("word 3 of 20, row 10 of 200"), "the position: " + t);
  assert(t.includes("channel A"), "the channel");
  assert(t.includes("area"), "the mode");
  assert(t.includes("D: pointer 002000 · modulo 0\n"), "D has no data register: " + t);
  assertEqual(copperStatus({ state: "stopped", waiting_for: null, lc1: "001000", lc2: "000000", pc: "001008", ir1: "0180", ir2: "0F00" }),
    "stopped · PC 001008 · COP1LC 001000 · COP2LC 000000 · IR $0180,$0F00", "stopped");
  const w = copperStatus({ state: "waiting", waiting_for: { v: 44, h: 6, vmask: "FF", hmask: "FE", blitter: true }, lc1: "001000", lc2: "000000", pc: "001008", ir1: "2C07", ir2: "7FFE" });
  assert(w.includes("waiting for line $2C h $06 and the blitter"), w);
  assertEqual([...colourTable(["F80", "00F"]).slice(0, 6)].join(), "255,136,0,0,0,255", "12-bit colours, each component times 17");
});

// A stand-in page for the chipset panel's pointer lock: elements keep their listeners, the canvas
// takes the pointer when asked, and animation frames run when the test says.
function lockPage() {
  const frames = [];
  const listeners = (o) => {
    const on = {};
    o.addEventListener = (type, fn) => { (on[type] ??= []).push(fn); };
    o.fire = (type, e = {}) => { for (const fn of on[type] ?? []) fn({ preventDefault() {}, ...e }); };
    return o;
  };
  const view = { ImageData: class {}, requestAnimationFrame: (fn) => frames.push(fn), cancelAnimationFrame() {} };
  const doc = listeners({ defaultView: view, pointerLockElement: null });
  doc.exitPointerLock = () => { doc.pointerLockElement = null; doc.fire("pointerlockchange"); };
  const found = new Map();
  const element = () => listeners({
    ownerDocument: doc, hidden: false, style: {}, dataset: {}, textContent: "", innerHTML: "",
    classList: { add() {}, toggle() {} }, getContext: () => ({}),
    querySelector(sel) {
      if (!found.has(sel)) found.set(sel, element());
      return found.get(sel);
    },
    querySelectorAll: () => [],
  });
  const root = element();
  return { root, doc, frames, canvas: () => root.querySelector("#dbgamcanvas") };
}

test("amiga chipset panel: a click on the Display takes the pointer, whose moves and buttons are the mouse", () => {
  const page = lockPage(), calls = [], ac = new AbortController();
  const session = { dbg: {}, state: null, mouse: (...a) => calls.push(a) };
  const ctx = { state: {}, signal: ac.signal, session: () => session, on() {} };
  const mounted = PANELS["amiga-chipset"].mount(page.root, ctx);
  const canvas = page.canvas();
  canvas.requestPointerLock = () => { page.doc.pointerLockElement = canvas; page.doc.fire("pointerlockchange"); };
  canvas.fire("mousedown", { button: 0 });
  assertEqual(calls, [], "not locked: a button is not the Amiga's");
  canvas.fire("click");
  assertEqual(page.doc.pointerLockElement === canvas, true, "locked");
  canvas.fire("mousedown", { button: 0 });
  canvas.fire("mousemove", { movementX: 5, movementY: -2 });
  canvas.fire("mousemove", { movementX: 1, movementY: 0 });
  assertEqual(calls, [[0, 0, 1]], "the left button at once, the moves kept for the frame");
  page.frames.shift()();
  canvas.fire("mousedown", { button: 2 });
  canvas.fire("mouseup", { button: 0 });
  assertEqual(calls.slice(1), [[6, -2, 1], [0, 0, 3], [0, 0, 2]], "the moves summed; the right button bit 1");
  page.doc.exitPointerLock(); // Escape
  assertEqual(calls.at(-1), [0, 0, 0], "giving the pointer back lets go of the buttons");
  assertEqual(mounted.state(), { tab: "display" }, "state");
  ac.abort();
  mounted.unmount();
  assertEqual(calls.length, 5, "nothing more on unmount");
});

test("amiga chipset panel: only the Display takes the pointer", () => {
  const page = lockPage(), ac = new AbortController();
  const ctx = { state: { tab: "dma" }, signal: ac.signal, session: () => ({ dbg: {}, state: null, mouse() {} }), on() {} };
  const mounted = PANELS["amiga-chipset"].mount(page.root, ctx);
  let asked = false;
  page.canvas().requestPointerLock = () => { asked = true; };
  page.canvas().fire("click");
  assertEqual(asked, false, "the DMA tab");
  assertEqual(mounted.state(), { tab: "dma" }, "the tab kept");
  ac.abort();
  mounted.unmount();
});

test("amiga view: extra half-brite halves each component", () => {
  assertEqual(ehb("F80"), 0x740, "$F80");
  const pal = planePalette(["FFF", "F80"]);
  assertEqual(pal.length, 64 * 3, "64 colours");
  assertEqual([...pal.slice(96, 102)].join(), [7 * 17, 7 * 17, 7 * 17, 7 * 17, 4 * 17, 0].join(), "COLOR32 and 33: COLOR00 and 01 halved");
});

test("amiga chipset panel: where the page may not lock the pointer, the picture captures it", async () => {
  const page = lockPage(), calls = [], ac = new AbortController();
  const session = { dbg: {}, state: null, mouse: (...a) => calls.push(a) };
  const mounted = PANELS["amiga-chipset"].mount(page.root, { state: {}, signal: ac.signal, session: () => session, on() {} });
  const canvas = page.canvas();
  canvas.requestPointerLock = () => Promise.reject(new Error("WrongDocumentError"));
  canvas.fire("click");
  await new Promise((r) => setTimeout(r, 0));
  assertEqual(canvas.style.cursor, "none", "captured: the cursor hidden");
  canvas.fire("mousedown", { button: 0 });
  canvas.fire("mousemove", { movementX: 3, movementY: 4 });
  page.frames.shift()();
  assertEqual(calls, [[0, 0, 1], [3, 4, 1]], "the button at once, the moves once a frame");
  canvas.fire("mouseleave");
  assertEqual(calls.at(-1), [0, 0, 0], "leaving the picture lets go of the button");
  assertEqual(canvas.style.cursor, "crosshair", "the cursor back");
  canvas.fire("mousemove", { movementX: 9, movementY: 9 });
  assertEqual(page.frames.length, 0, "not captured: moves are not the Amiga's");
  // again, then Escape
  canvas.fire("click");
  await new Promise((r) => setTimeout(r, 0));
  canvas.fire("mousedown", { button: 2 });
  page.doc.fire("keydown", { key: "Escape" });
  assertEqual(calls.slice(-2), [[0, 0, 2], [0, 0, 0]], "Escape lets go of the right button");
  assertEqual(canvas.style.cursor, "crosshair", "released");
  // no requestPointerLock at all: captured at once
  delete canvas.requestPointerLock;
  canvas.fire("click");
  assertEqual(canvas.style.cursor, "none", "captured without asking");
  ac.abort();
  mounted.unmount();
});

test("amiga chipset panel: a click on the Display does nothing with no debugger running", () => {
  const page = lockPage(), calls = [], ac = new AbortController();
  for (const session of [null, { dbg: null, state: null, mouse: (...a) => calls.push(a) }]) {
    const mounted = PANELS["amiga-chipset"].mount(page.root, { state: {}, signal: ac.signal, session: () => session, on() {} });
    let asked = false;
    page.canvas().requestPointerLock = () => { asked = true; };
    page.canvas().fire("click");
    page.canvas().fire("mousedown", { button: 0 });
    assertEqual([asked, page.canvas().style.cursor, calls.length], [false, "crosshair", 0], session ? "no debugger" : "no session");
    mounted.unmount();
  }
  ac.abort();
});

test("amiga view: the Paula panel's breakpoints, playhead and block strip", () => {
  assertEqual(paulaBreakpoints({ AUD0: true, AUD3: true }), ["int:AUD0", "int:AUD3"], "checked channels");
  assertEqual(paulaBreakpoints({ AUD1: false }), [], "none checked");
  assertEqual(playheadAt([1000, 3000], 0.01, AMIGA.audio), Math.min(3000, 1000 + Math.round(0.01 * 44061 * 161)), "capped");
  assertEqual(playheadAt([1000, 1e9], 0.01, AMIGA.audio), 1000 + Math.round(0.01 * 44061 * 161), "a second's hundredth in");
  assertEqual(playheadAt([1000, 3000], null, AMIGA.audio), null, "ended");
  const bytes = new Uint8Array([0x10, 0xF0, 0x7F, 0x80, 0x00, 0x01, 0xFF, 0x02]);
  assertEqual(Array.from(blockStrip(bytes, 4)), [-16, 16, -128, 127, 0, 1, -1, 2], "min and max signed byte per column");
  assertEqual(Array.from(blockStrip(new Uint8Array([0x05, 0xFB]), 4)), [5, 5, 5, 5, -5, -5, -5, -5], "fewer bytes than columns");
  assertEqual(Array.from(blockStrip(new Uint8Array(0), 2)), [0, 0, 0, 0], "no block");
});

test("amiga view: the Paula panel is registered for the Amiga, on the right", () => {
  assertEqual(PANELS["amiga-paula"]?.modes, ["amiga"], "modes");
  assertEqual(PANELS["amiga-paula"].title, "Paula", "title");
  assertEqual(PANELS["amiga-paula"].multi, false, "one");
  assertEqual(docks.HOME["amiga-paula"], "right", "home");
});

// A stand-in page for the Paula panel: elements by id or selector, each keeping its listeners.
function paulaPage(audioContexts) {
  const el = (extra = {}) => {
    const on = {};
    return {
      addEventListener: (type, fn) => { (on[type] ??= []).push(fn); },
      fire: (type) => { for (const fn of on[type] ?? []) fn({}); },
      classList: { add() {}, toggle() {} }, dataset: {}, checked: false, textContent: "", innerHTML: "", ...extra,
    };
  };
  const view = {
    AudioContext: class {
      constructor(o) { audioContexts.push(this); this.rate = o.sampleRate; this.currentTime = 0; this.state = "running"; this.destination = {}; }
      resume() { return Promise.resolve(); }
      close() { return Promise.resolve(); }
      createBuffer(ch, n, rate) { return { rate, getChannelData: () => new Float32Array(n) }; }
      createBufferSource() { return { connect() {}, start() {}, stop() {} }; }
    },
  };
  const ids = new Map(), boxes = ["AUD0", "AUD1", "AUD2", "AUD3"].map((n) => el({ dataset: { bp: n } }));
  const chans = [0, 1, 2, 3].map(() => {
    const strokes = [];
    const g = { fillRect: (...a) => strokes.push(a) };
    const ch = el({ row: el(), canvas: el({ width: 512, height: 28, getContext: () => g, strokes }) });
    ch.row.parentElement = ch;
    ch.querySelector = (s) => (s === ".row" ? ch.row : ch.canvas);
    return ch;
  });
  const root = el({
    ownerDocument: { defaultView: view },
    offsetParent: {},
    querySelector: (sel) => { if (!ids.has(sel)) ids.set(sel, el()); return ids.get(sel); },
    querySelectorAll: (sel) => (sel === "[data-bp]" ? boxes : chans),
  });
  return { root, boxes, chans, id: (x) => root.querySelector("#" + x) };
}

test("amiga paula panel: break on the audio interrupts, a channel's strip, playing at Paula's rate", () => {
  const contexts = [], page = paulaPage(contexts), ac = new AbortController();
  const set = [], opened = [], reads = [];
  const session = {
    state: { ...AMIGA_STATE, audiofull: false },
    dbg: {
      memory: (a, n, space) => { reads.push([a, n, space]); return new Uint8Array(n).fill(0x40); },
      audio: () => new Int16Array(200),
    },
    audioRange: () => [1000, 5000],
    // as web/debugger.js's session plays: the range at the run's rate (`sampling`), the playback kept
    sampling: AMIGA.audio,
    play(which, out, { loop = false } = {}) {
      const r = session.audioRange(which);
      return (session.playback = playRange(session.dbg.audio(r[0], r[1]), r, session.sampling, out, { loop }));
    },
    playback: null,
    setExtraBreakpoints: (l) => set.push(l),
  };
  const handlers = {};
  const ctx = { state: {}, signal: ac.signal, session: () => session, on: (ev, fn) => { handlers[ev] = fn; },
    open: (...a) => opened.push(a), app: { toast() {} } };
  const mounted = PANELS["amiga-paula"].mount(page.root, ctx);
  assertEqual(page.id("dbgpaulahead").textContent, paulaHeader(PAULA), "the header");
  assertEqual(reads[0], [0x257C4, 32, "chip"], "the playing channel's block: LEN words from LC");
  assertEqual(reads.slice(1), [[0, 0x20000, "chip"], [0, 0x20000, "chip"], [0, 0x20000, "chip"]], "LEN 0 is 65,536 words");
  assert(page.chans[0].row.innerHTML.includes("LC 0257C4"), "channel 0's row");
  page.boxes[0].checked = page.boxes[2].checked = true;
  page.boxes[2].fire("change");
  assertEqual(set, [["int:AUD0", "int:AUD2"]], "the checked interrupts");
  page.chans[0].canvas.fire("click");
  assertEqual(opened, [["memory", { space: "chip", addr: 0x257C4 }, { reuse: true }]], "a click opens chip RAM at LC");
  page.id("dbgpaulaplay").fire("click");
  assertEqual(contexts.map((c) => c.rate), [44061], "played at Paula's rate");
  assertEqual([session.playback.from, session.playback.to, session.playback.cycle()], [1000, 5000, 1000], "the playhead");
  ac.abort();
  mounted.unmount();
  assertEqual(set.at(-1), [], "unmounting clears its breakpoints");
});
