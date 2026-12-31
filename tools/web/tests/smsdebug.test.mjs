// The Master System's debugger in the playground: the WASM Debugger's "sms" (load with its options
// from the header or the Debug menu, lanes, spaces, describe, z80_dasm, input), web/sms-view.js's
// decoding (CRAM, tiles, the name table, sprites, the frame buffer, the TMS9918 modes, the
// sound), the pads (web/pad.js) and the windows: the VDP's (web/panels/sms-vdp.js), the Z80's
// (web/panels/z80.js with SMS.z80View) and the Sound window (web/panels/sms-sound.js), on stubs
// and on the real machine running examples/sms.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import {
  SMS, KINDS, geometry, frameRgba, fbWord, cramTable, tmsTable, tilePixel, tilePixels, nameEntry, layout, namePixels, scrollWindow,
  spriteList, lineSprites, pixelSource, legacyPixels, vdpLines, psgRows, fmRows, soundHtml, menuOptions, FB_WIDTH, FB_LINES,
} from "../../../web/sms-view.js";
import { MD } from "../../../web/md-view.js";
import { createSession } from "../../../web/debugger.js";
import { bit, PADS, portsOf, heldOf, padInput, padHtml, gamepadButtons, smsPadKind } from "../../../web/pad.js";
import { z80Window } from "../../../web/panels/z80.js";
import mdZ80 from "../../../web/panels/z80.js";
import vdpPanel from "../../../web/panels/sms-vdp.js";
import soundPanel from "../../../web/panels/sms-sound.js";
import padPanel from "../../../web/panels/pad.js";
import { PANELS } from "../../../web/panels/index.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const FRAME = 59_736, PAL_FRAME = 71_364;
const D = necro.Debugger;

// ---- the WASM API ----

/** A 32 KB ROM with a "TMR SEGA" header whose region code is `code`. */
function headed(code) {
  const rom = new Uint8Array(0x8000);
  rom.set([0xF3, 0x18, 0xFE]); // DI; JR $
  rom.set([..."TMR SEGA"].map((c) => c.charCodeAt(0)), 0x7FF0);
  rom[0x7FFF] = (code << 4) | 0x0C;
  return rom;
}

test("sms wasm: the options default from the header; one the model can't have is an error", () => {
  const def = (code) => JSON.parse(D.sms_defaults(headed(code)));
  assertEqual(def(3), { model: "sms1", video: "ntsc", region: "japan", fm: true }, "SMS Japan");
  assertEqual(def(4), { model: "sms2", video: "ntsc", region: "export", fm: false }, "SMS export");
  assertEqual(def(5), { model: "gg", video: "ntsc", region: "japan", fm: false }, "GG Japan");
  assertEqual(def(7), { model: "gg", video: "ntsc", region: "export", fm: false }, "GG international");
  assertEqual(JSON.parse(D.sms_defaults(new Uint8Array(0x100))).model, "sms2", "no header");
  const load = (rom, o) => { const d = D.load("sms", rom, [], o); const s = JSON.parse(d.state()); d.free(); return s.options; };
  assertEqual(load(headed(6), {}), { model: "gg", video: "ntsc", region: "export", fm: false }, "from the header");
  assertEqual(load(headed(6), { model: "sms1", fm: true }), { model: "sms1", video: "ntsc", region: "export", fm: true }, "the menu's over it");
  assertEqual(load(headed(4), { video: "pal" }).video, "pal", "PAL");
  assertEqual(load(headed(3), { model: "gg" }), { model: "gg", video: "ntsc", region: "japan", fm: false }, "a Game Gear alone has no FM, whatever the header");
  const small = new Uint8Array(0x2000);
  small.set([..."TMR SEGA"].map((c) => c.charCodeAt(0)), 0x1FF0);
  small[0x1FFF] = 0x6C;
  assertEqual(JSON.parse(D.sms_defaults(small)).model, "gg", "an 8 KB ROM's header at $1FF0");
  for (const [o, want, code] of [[{ model: "gg", video: "pal" }, "no PAL", 4], [{ model: "gg", fm: true }, "no FM", 4], [{ model: "gg", fm: true }, "no FM", 3], [{ model: "sms3" }, "unknown model", 4]]) {
    let err = "";
    try { D.load("sms", headed(code), [], o); } catch (e) { err = String(e); }
    assert(err.includes(want), `${JSON.stringify(o)}: ${err}`);
  }
});

test("sms wasm: lanes, spaces, the description, the Z80's disassembly from cpu", () => {
  assertEqual(D.lanes("sms"), ["Z80", "bus", "IRQ", "VDP", "slots", "line", "mapper", "PSG", "FM", "Audio", "pad"], "lanes");
  assertEqual(D.spaces("sms"), SMS.spaces, "the spaces the memory window offers");
  const desc = JSON.parse(D.describe("sms"));
  assertEqual([desc.machine, desc.lineBreak, desc.lineBreakRomBelow, desc.audio.rate], ["sms", "rom", 0xC000, 49716], "describe");
  const d = D.load("sms", headed(4), [], {});
  assertEqual(JSON.parse(d.z80_dasm(0, 2)), [{ pc: "0000", bytes: "F3", text: "DI" }, { pc: "0001", bytes: "18 FE", text: "JR $0001" }], "cpu by default");
  assertEqual(d.z80_dasm(0, 2, "cpu"), d.z80_dasm(0, 2), "the same with cpu given");
  d.free();
  let err = "";
  try { D.describe("snes"); } catch (e) { err = String(e); }
  assert(err.includes("psx, genesis, neogeo, sms, nes"), err);
});

// ---- the pads ----

const gp = (pressed, axes = [0, 0]) => ({ buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i), value: pressed.includes(i) ? 1 : 0 })), axes });

test("sms pad: the pad and the console buttons on their ports, pad 2 on its keys and the second gamepad", () => {
  assertEqual([bit("Up", "sms"), bit("2", "sms"), bit("Pause", "sms"), bit("Reset", "sms")], [1, 0x20, 0x40, 0x80], "bits");
  assertEqual(portsOf(bit("1", "sms") | bit("Pause", "sms") | bit("Reset", "sms"), bit("Left", "sms"), "sms"), [[0, 0x10], [2, 3], [1, 4]], "ports 0, 2 and 1");
  assertEqual(portsOf(bit("Start", "gg"), 0, "gg"), [[0, 0], [2, 1]], "the Game Gear's Start is port 2 bit 0");
  assertEqual(portsOf(0x1234, 0, "genesis"), [[0, 0x1234]], "the Mega Drive: port 0, as before");
  const p = padInput("sms");
  p.key("KeyZ", true); p.key("Enter", true); p.key("KeyJ", true); p.key("KeyM", true);
  assertEqual([p.held(), p.held2()], [bit("1", "sms") | bit("Pause", "sms"), bit("Left", "sms") | bit("2", "sms")], "the keyboard's two mappings");
  p.release();
  assertEqual([p.held([gp([0]), gp([1, 9])]), p.held2([gp([0]), gp([1, 9])])], [bit("1", "sms"), bit("2", "sms")], "a gamepad each; pad 2 has no Pause");
  assertEqual(gamepadButtons(gp([9, 8]), "sms"), bit("Pause", "sms") | bit("Reset", "sms"), "Start and Select are Pause and Reset");
  assertEqual(padInput("gg").held2([gp([]), gp([0])]), 0, "no pad 2 on the Game Gear");
  assertEqual((padHtml("sms").match(/data-button=/g) || []).length, 8, "pad 1 and the console");
  assertEqual((padHtml("sms", 2).match(/data-button=/g) || []).length, 6, "pad 2");
  assertEqual((padHtml("gg").match(/data-button=/g) || []).length, 7, "the Game Gear: Start, no Reset");
  assert(!PADS.gg.pad2, "the Game Gear has one pad");
  // only the first Master System has Reset
  assertEqual(["sms1", "sms2", "gg", undefined].map(smsPadKind), ["sms", "sms2", "gg", "sms2"], "the table for each model");
  assertEqual([SMS.padKind({ options: { model: "sms1" } }), SMS.padKind({ options: { model: "sms2" } })], ["sms", "sms2"], "the view's");
  assertEqual((padHtml("sms2").match(/data-button=/g) || []).length, 7, "the Master System II: Pause, no Reset");
  assert(!padHtml("sms2").includes("Reset") && padHtml("sms2", 2) === padHtml("sms", 2), "its pad 2 is the Master System's");
  assertEqual(portsOf(bit("1", "sms2") | bit("Pause", "sms2"), bit("Left", "sms2"), "sms2"), [[0, 0x10], [2, 1], [1, 4]], "Pause on port 2 bit 0");
  assertEqual(gamepadButtons(gp([9, 8]), "sms2"), bit("Pause", "sms2"), "Select is nothing");
  assertEqual(heldOf({ pads: [0x11, 0], pause: true, reset: true }, "sms2"), 0x51, "a Reset in the state isn't shown");
  const st = { pads: [0x11, 0x04], held: [], pause: true, reset: false, start: false };
  assertEqual([heldOf(st, "sms"), heldOf(st, "sms", 2), heldOf({ ...st, pause: false, start: true }, "gg"), heldOf(5, "genesis")], [0x51, 4, 0x51, 5], "from the state");
});

// ---- decoding ----

test("sms view: CRAM's colours on both machines, and the TMS9918 modes' palette", () => {
  const cram = new Uint8Array(64);
  cram[1] = 0x03; cram[2] = 0x0C; cram[3] = 0x30; cram[31] = 0x3F;
  const t = cramTable(cram, false);
  assertEqual([...t.slice(3, 12)], [255, 0, 0, 0, 255, 0, 0, 0, 255], "00BBGGRR, 2 bits each");
  assertEqual([...t.slice(93, 96)], [255, 255, 255], "white");
  const g = new Uint8Array(64);
  g[2] = 0x5F; g[3] = 0x0A; // colour 1: B=A G=5 R=F
  assertEqual([...cramTable(g, true).slice(3, 6)], [255, 85, 170], "----BBBBGGGGRRRR, little-endian");
  assertEqual([...tmsTable(cram, false).slice(15 * 3)], [255, 255, 255], "TMS colour 15 white");
  assertEqual([...tmsTable(g, true).slice(0, 3)], [...cramTable(g, true).slice(48, 51)], "the Game Gear's colours 16-31");
});

test("sms view: a tile's four bitplanes, the name table's words, flips and palettes", () => {
  const vram = new Uint8Array(0x4000);
  // tile 1, row 0: plane 0 = 1000_0001, plane 3 = 1000_0000 -> pixel 0 colour 9, pixel 7 colour 1
  vram.set([0x81, 0x00, 0x00, 0x80], 32);
  assertEqual([tilePixel(vram, 1, 0, 0), tilePixel(vram, 1, 7, 0), tilePixel(vram, 1, 3, 0)], [9, 1, 0], "planes");
  assertEqual(tilePixels(vram, 1).slice(0, 8).join(), "9,0,0,0,0,0,0,1", "a row");
  assertEqual(nameEntry(0x1A01), { tile: 1, hflip: true, vflip: false, pal: 1, pri: true }, "---pcvhnnnnnnnnn");
  const L = layout([0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB, 0, 0, 0, 0xFF]);
  assertEqual([L.names, L.rows, L.sprites, L.spritePatterns], [0x3800, 28, 0x3F00, 0], "192 lines");
  assertEqual(layout([0, 0, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0], 224).names, 0x3700, "224 lines: bits 3-2, + $700");
  // cell (1, 0) = tile 1 flipped horizontally in the sprite palette
  vram[0x3802] = 0x01; vram[0x3803] = 0x0A;
  const p = namePixels(vram, 0x3800, 28);
  assertEqual([p.width, p.height], [256, 224], "32 x 28 cells");
  assertEqual([p.pixels[8], p.pixels[15]], [16 + 1, 16 + 9], "flipped, palette 1");
  assertEqual(scrollWindow({ hscroll: 0, vscroll: 0 }, 192), [[0, 0, 256, 192]], "no scroll");
  assertEqual(scrollWindow({ hscroll: 8, vscroll: 100 }, 192), [[248, 100, 8, 124], [248, 0, 8, 68], [0, 100, 248, 124], [0, 0, 248, 68]], "wrapping both ways");
});

test("sms view: the sprite table in order to $D0, the line's eight, the pixel's source", () => {
  const vram = new Uint8Array(0x4000);
  const L = layout([0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB, 0, 0, 0, 0xFF].map((v, i) => (i === 1 ? 0x40 : v)));
  for (let n = 0; n < 10; n++) { vram[0x3F00 + n] = 49; vram[0x3F80 + n * 2] = n * 10; vram[0x3F81 + n * 2] = 1; }
  vram[0x3F00 + 10] = 0xD0;
  const list = spriteList(vram, L);
  assertEqual(list.length, 10, "ends at $D0");
  assertEqual(list[3], { n: 3, x: 30, y: 50, w: 8, h: 8, tile: 1 }, "Y + 1");
  assertEqual(lineSprites(list, 52).map((s) => s.n), [0, 1, 2, 3, 4, 5, 6, 7], "the first eight on the line");
  assertEqual(lineSprites(list, 49).length, 0, "not on the line before");
  vram.set([0xFF, 0, 0, 0], 32); // tile 1 row 0: colour 1
  const q = pixelSource(vram, L, list, 30, 50);
  assertEqual([q.layer, q.colour, q.pal], ["sprite 3", 1, 1], "a sprite's pixel");
  assertEqual(pixelSource(vram, L, list, 30, 120).layer, "background", "the background elsewhere");
  assertEqual(pixelSource(vram, layout([0x20, 0x40, 0xFF, 0, 0, 0xFF, 0, 0, 0, 0, 0]), [], 3, 3).layer, "backdrop (left column blanked)", "the left column");
});

test("sms view: the frame buffer with its borders or cropped, the TMS9918 modes' screen", () => {
  const g = geometry("ntsc", 192, true);
  assertEqual([g.width, g.height, g.ax, g.ay], [284, 27 + 192 + 24, 13, 27], "borders: 13 + 256 + 15, 27 + 192 + 24");
  assertEqual([g.rowOf(0), g.rowOf(27), g.yOf(0), g.yOf(261), g.yOf(220)], [235, 0, 27, 26, -1], "the top border is the frame's last lines");
  const c = geometry("pal", 224, false);
  assertEqual([c.width, c.height, c.x0, c.rowOf(5)], [256, 224, 13, 5], "cropped");
  const fb = new Uint8Array(FB_WIDTH * FB_LINES * 2);
  const a = (0 * FB_WIDTH + 13) * 2;
  fb[a] = 0x0F; fb[a + 1] = 0x2F; // active, RGB F0F... bits 11-0 = $F0F: red F, green 0, blue F
  assertEqual(fbWord(fb, a), 0x2F0F, "little-endian");
  const px = frameRgba(fb, c);
  assertEqual([...px.slice(0, 4)], [255, 0, 255, 255], "BBBBGGGGRRRR");
  // Graphic I: name 0 everywhere, pattern 0 row 0 = $F0, colour $41 (fg 4, bg 1)
  const vram = new Uint8Array(0x4000), r = [0, 0, 0x0E, 0x80, 0x00, 0x7E, 0, 0, 0, 0, 0];
  vram[0] = 0xF0; vram[0x2000] = 0x41;
  const s = legacyPixels(vram, r, "Graphic I");
  assertEqual([s[0], s[4], s[8]], [4, 1, 4], "the colour table's nibbles");
});

test("sms view: the VDP's lines, the sound, the stops, the menus, the search", () => {
  const vdp = { regs: ["24", "E0", "FF", "FF", "FF", "FF", "FB", "00", "00", "00", "FF"], decoded: ["reg 0 = 24h: mode 4"], mode: "mode 4", height: 192,
    latch: true, addr: "3F00", code: 1, buffer: "00", cramlatch: "00", status: "80", statustext: "frame int", vcounter: "C1", hcounter: "F9", hlatch: null,
    linecounter: 12, framepending: true, linepending: false, int: true, line: 193, pixel: 4, linekind: "bottom border", slot: { n: 5, text: "CPU" }, pending: null };
  const t = vdpLines(vdp).join("\n");
  for (const want of ["mode 4 · 192 lines · display on · frame int on", "first byte written", "address 3F00", "VRAM write", "V counter C1",
    "line counter 12", "slot 5: CPU", "reg 0 = 24h"]) assert(t.includes(want), want + " in " + t);
  const psg = { tones: [{ period: 254, hz: 440.4, volume: 0, left: true, right: false }, { period: 0, hz: 0, volume: 15, left: true, right: true },
    { period: 9, hz: 1, volume: 2, left: false, right: false }], noise: { mode: "white", rate: "16", volume: 15, left: true, right: true } };
  const rows = psgRows(psg, true);
  assert(/>L<\/td>/.test(rows) && rows.includes("440.40 Hz"), "the Game Gear's pan");
  assertEqual((rows.match(/ off"/g) || []).length, 3, "silent: off, panned nowhere, the noise off");
  assert(!/>L<\/td>/.test(psgRows(psg, false)), "no pan on the Master System");
  const op = (att) => ({ phase: att < 127 ? "decay" : "release", level: 1, attenuation: att, position: 0 });
  const ch = (n, more = {}) => ({ instrument: 3, name: "piano", volume: 0, fnum: 290, block: 4, note: { name: "A4", hz: 439.99 }, key: true,
    sustain: false, rhythm: n >= 6, output: 0, operators: [op(40), op(n ? 127 : 3)], ...more });
  const fm = { on: true, addr: "0E", rhythm: { on: true, keys: ["BD"] }, channels: Array.from({ length: 9 }, (_, n) => ch(n)),
    user: [{ am: true, vib: false, sustained: true, ksr: false, mul: 1, ksl: 0, tl: 20, halfsine: false, fb: 3, ar: 15, dr: 2, sl: 3, rr: 4 },
      { am: false, vib: false, sustained: false, ksr: false, mul: 2, ksl: 1, tl: 0, halfsine: true, fb: 0, ar: 14, dr: 3, sl: 2, rr: 5 }] };
  const f = fmRows(fm);
  assertEqual((f.match(/class="fm-ch"/g) || []).length, 4, "ch1 heard, ch7-9's modulators heard as rhythm");
  assert(f.includes("A4 439.99 Hz") && f.includes("3 piano") && f.includes("ch7 (rhythm)"), "instrument, note, rhythm");
  const html = soundHtml({ psg, fm, control: { value: "03", text: "the PSG and the FM" } }, false);
  assert(html.includes("$F2 = 03") && html.includes("rhythm on: BD") && html.includes("TL 20 · FB 3") && html.includes("half sine"), "the user instrument");
  assert(soundHtml({ psg, fm: null, control: { value: "00", text: "" } }).includes("no FM sound unit"), "without the unit");
  assertEqual(SMS.stopWindow({ text: "pc:0038" }), "sms-z80", "a Z80 window line");
  assertEqual(SMS.stopWindow({ text: "step: $0039 retired" }), "sms-z80", "Step Z80");
  assertEqual(SMS.stopWindow({ text: "vdplost" }), "sms-vdp", "a lost access");
  assertEqual(SMS.stopWindow({ text: "fmkey:BD" }), "sms-sound", "a key on");
  assertEqual(SMS.stopWindow({ text: "rom:000123" }), "sms-z80", "a source line in the cartridge (the gutter)");
  assertEqual(SMS.alwaysBreak, ["unmapped", "vdplost"], "on by default");
  for (const k of ["instr", "lost", "mapper", "key", "rhythm", "buttons"]) assert(KINDS.some(([kind]) => kind === k), "the search finds " + k);
  assertEqual(menuOptions({ model: "sms2", video: "ntsc", region: "export", fm: false }, { video: "pal" }).options.video, "pal", "chosen over the header");
  assertEqual(menuOptions({ model: "gg", video: "ntsc", region: "japan", fm: false }, { video: "pal", fm: true }),
    { options: { model: "gg", video: "ntsc", region: "japan", fm: false }, disabled: { pal: true, fm: true } }, "no PAL or FM on the Game Gear");
  assertEqual(SMS.options({ model: "gg", video: "", fm: false }), { model: "gg", fm: false }, "the load's options");
});

// ---- the windows, on stubs ----

function el() {
  return {
    innerHTML: "", textContent: "", value: "", checked: false, title: "", hidden: false, dataset: {}, listeners: {},
    classList: { add() {}, toggle() {} }, offsetParent: {},
    addEventListener(t, f) { (this.listeners[t] ||= []).push(f); },
    fire(t, e) { for (const f of this.listeners[t] || []) f(e); },
  };
}
/** A 2D context that records what is drawn over the picture. */
function fakeG() {
  const g = { puts: [], strokes: [], fills: [], strokeStyle: "", fillStyle: "" };
  g.putImageData = (img) => g.puts.push(img);
  g.strokeRect = (x, y, w, h) => g.strokes.push([x, y, w, h, g.strokeStyle]);
  g.fillRect = (x, y, w, h) => g.fills.push([x, y, w, h, g.fillStyle]);
  return g;
}
function fakeRoot(win = {}) {
  const els = new Map(), g = fakeG();
  const r = el();
  win.ImageData ??= class { constructor(w, h) { this.width = w; this.height = h; this.data = new Uint8ClampedArray(w * h * 4); } };
  r.ownerDocument = { defaultView: win };
  const find = (sel) => {
    if (!els.has(sel)) {
      const e = el();
      e.querySelector = find;
      e.querySelectorAll = () => [];
      e.getContext = () => g;
      e.width = 0; e.height = 0;
      els.set(sel, e);
    }
    return els.get(sel);
  };
  r.querySelector = find;
  r.querySelectorAll = () => [];
  r.g = g;
  return r;
}
const on = (attrs) => ({ target: { closest: (sel) => { const k = sel.match(/\[data-(\w+)\]/)[1]; return k in attrs ? { dataset: { [k]: attrs[k] } } : null; } } });
function mount(panel, session, state = {}, win = {}) {
  const handlers = {}, opened = [];
  const ctx = {
    state, signal: new AbortController().signal, session: () => session, app: { toast() {} },
    on: (ev, fn) => { (handlers[ev] ||= []).push(fn); }, setTitle() {}, open: (...a) => opened.push(a),
  };
  const r = fakeRoot(win);
  const m = panel.mount(r, ctx);
  return { m, root: r, opened, emit: (ev, v) => (handlers[ev] || []).forEach((f) => f(v)) };
}

const smsZ80 = PANELS["sms-z80"];

test("sms z80 window: pc: lines and a one-shot step, the code's source, from the cpu space", () => {
  assertEqual([smsZ80.kind, smsZ80.modes], ["sms-z80", ["sms"]], "registered");
  const sets = [], spaces = [];
  const z = { af: "0000", bc: "0000", de: "0000", hl: "0000", af2: "0000", bc2: "0000", de2: "0000", hl2: "0000", ix: "0000", iy: "0000", sp: "DFF0",
    pc: "0039", i: "00", r: "00", im: 1, iff1: false, iff2: false, memptr: "0000", flags: "", halted: false, wait: null,
    instr: { pc: "0038", text: "$0038 DI" }, next: { pc: "0039", text: "$0039 PUSH AF" }, source: "ROM", bank: 2, int: false, nmi: false };
  const s = {
    running: false, runs: 0, state: { cycle: 1, cpu: z },
    dbg: { z80_dasm: (a, n, space) => { spaces.push(space); return JSON.stringify(Array.from({ length: n }, (_, k) => ({ pc: ((a + k) & 0xFFFF).toString(16).toUpperCase().padStart(4, "0"), bytes: "00", text: "NOP" }))); } },
    setExtraBreakpoints: (list, owner) => sets.push([owner, list]), run() { this.runs++; },
  };
  const { root, emit, opened } = mount(smsZ80, s);
  const body = root.querySelector("#dbgz80body");
  assert(spaces.length && spaces.every((x) => x === "cpu"), "from cpu");
  assert(body.innerHTML.includes("ROM bank 2") && !body.innerHTML.includes("68000"), "the code's source, not the bank window");
  body.fire("click", on({ pc: "0038" }));
  assertEqual(sets.at(-1), ["sms-z80", ["pc:0038"]], "a line is pc:");
  root.querySelector("#dbgz80step").fire("click", {});
  assertEqual(sets.at(-1), ["sms-z80", ["pc:0038", "step"]], "Step Z80 is step");
  emit("running", false);
  assertEqual(sets.at(-1), ["sms-z80", ["pc:0038"]], "one-shot");
  root.querySelector("#dbgz80break").fire("change", { target: { dataset: { break: "mapper" }, checked: true } });
  assertEqual(sets.at(-1), ["sms-z80", ["mapper", "pc:0038"]], "the menu's");
  body.fire("click", on({ addr: "C000" }));
  assertEqual(opened.at(-1), ["memory", { space: "cpu", addr: 0xC000 }, { reuse: true }], "an address opens cpu");
  // the Mega Drive's keeps its forms
  const md = [];
  const { root: r2 } = mount(mdZ80, { state: { z80: { ...z, bank: "000000", reset: false } }, dbg: s.dbg, setExtraBreakpoints: (l, o) => md.push([o, l]), run() {} });
  r2.querySelector("#dbgz80body").fire("click", on({ pc: "0038" }));
  r2.querySelector("#dbgz80step").fire("click", {});
  assertEqual(md.at(-1), ["md-z80", ["z80pc:0038", "z80step"]], "the Mega Drive's z80pc: and z80step");
  assertEqual(MD.z80View.kind, "md-z80", "unchanged");
});

// ---- the real machine ----

function session(path, options = {}, target = "sms") {
  const r = check(target, readFileSync(join(root, path), "utf8"));
  const queue = [], events = [];
  const s = createSession({ Debugger: D, target, exe: r.bytes, listing: r.listing, desc: SMS,
    emit: (ev, arg) => events.push([ev, arg]), frame: (f) => queue.push(f), options });
  s.restart();
  const flush = (n = 5000) => { while (queue.length && n-- > 0) queue.shift()(); };
  return { s, r, events, flush, last: (ev) => events.filter((e) => e[0] === ev).map((e) => e[1]).pop() };
}
const lineOf = (src, re) => src.split("\n").findIndex((l) => re.test(l)) + 1;

test("sms session: a source line's breakpoint, step back, state() and events()", () => {
  const h = session("examples/sms/sprites.s");
  const src = readFileSync(join(root, "examples/sms/sprites.s"), "utf8");
  const line = lineOf(src, /^loop:\s+HALT/);
  h.s.toggleBreakpoint(line);
  h.s.run();
  h.flush();
  assertEqual(h.last("stop")?.text.slice(0, 4), "rom:", "stopped on the line's rom: breakpoint");
  const s = h.s.state;
  assertEqual(s.cpu.retired?.line ?? s.cpu.instr?.line, line, "at the line");
  assertEqual(s.machine, "sms", "the state");
  const at = s.cycle;
  h.s.stepInstr(-1);
  h.flush();
  assert(h.s.state.cycle < at, "one instruction back");
  const ev = JSON.parse(h.s.dbg.events(Math.max(0, at - FRAME), at, ["Z80", "VDP", "IRQ"], 1000));
  assert(ev.runs.some((r) => r.lane === "Z80") && ev.points.some((p) => p.lane === "IRQ" || p.lane === "VDP"), "events");
  h.s.close();
});

test("sms session: the sprites decoded from VRAM are the ones the frame shows; the VDP window draws them", () => {
  const h = session("examples/sms/sprites.s");
  h.s.dbg.run(FRAME * 30);
  h.s.refresh();
  const s = h.s.state, d = h.s.dbg;
  const r = s.vdp.regs.map((x) => parseInt(x, 16)), L = layout(r, s.vdp.height);
  assert(L.display, "the display is on: " + s.vdp.decoded[1]);
  const vram = d.memory(0, 0x4000, "vram"), fb = d.memory(0, FB_WIDTH * FB_LINES * 2, "frame"), pal = cramTable(d.memory(0, 64, "cram"), false);
  const list = spriteList(vram, L, s.vdp.height);
  assert(list.length >= 8, "the ghosts: " + list.length);
  // every active pixel of the finished lines, decoded from VRAM and CRAM, has the frame buffer's colour
  let same = 0, n = 0;
  const top = s.vdp.line < 192 ? s.vdp.line - 1 : 191;
  for (let y = 0; y < top; y += 3) {
    for (let x = 0; x < 256; x += 5) {
      const w = fbWord(fb, (y * FB_WIDTH + 13 + x) * 2), q = pixelSource(vram, L, list, x, y, s.vdp.height);
      const c = (q.pal * 16 + q.colour) * 3, rgb = [(w & 15) * 17, ((w >> 4) & 15) * 17, ((w >> 8) & 15) * 17];
      n++;
      if (rgb[0] === pal[c] && rgb[1] === pal[c + 1] && rgb[2] === pal[c + 2]) same++;
    }
  }
  assert(same > n * 0.98, `the decoding matches the picture: ${same}/${n}`);
  // the window
  const { root, m } = mount(vdpPanel, h.s, { tab: "sprites" });
  const g = root.g;
  assert(g.puts.length >= 1 && g.puts.at(-1).width === 284, "the frame with its borders");
  assert(g.strokes.length >= list.length, "the sprites outlined");
  assert(root.querySelector("#dbgsmssprites").innerHTML.includes("tile"), "listed in table order");
  assert(root.querySelector("#dbgsmsvdplines").textContent.includes("mode 4 · 192 lines"), "the registers decoded");
  root.querySelector("#dbgsmscrop").checked = true;
  root.querySelector('[data-tab="names"]').fire("click", {});
  // tab clicks go through querySelectorAll in a real DOM: draw the name table by its layout state instead
  const { root: r2 } = mount(vdpPanel, h.s, { tab: "names" });
  assertEqual([r2.g.puts.at(-1).width, r2.g.puts.at(-1).height], [256, 224], "the name table, 32 x 28");
  assert(r2.g.strokes.some((st) => st[4] === "#ffd84f"), "the scroll window outlined");
  const { root: r3 } = mount(vdpPanel, h.s, { tab: "tiles" });
  assertEqual([r3.g.puts.at(-1).width, r3.g.puts.at(-1).height], [256, 128], "512 tiles");
  const { root: r4 } = mount(vdpPanel, h.s, { tab: "display", crop: true });
  assertEqual([r4.g.puts.at(-1).width, r4.g.puts.at(-1).height], [256, 192], "cropped to the active display");
  assertEqual(m.state().tab, "sprites", "kept in the layout");
  h.s.close();
});

/** An audio context whose clock is set by hand. */
function fakeAudio(sampleRate) {
  const a = { currentTime: 10, state: "running", closed: 0, source: null, sampleRate, rates: [] };
  Object.assign(a, {
    resume: () => Promise.resolve(), close() { a.state = "closed"; a.closed++; return Promise.resolve(); },
    createBuffer: (ch, n, rate) => { a.rates.push(rate); return { n, data: [new Float32Array(n), new Float32Array(n)], getChannelData(k) { return this.data[k]; } }; },
    createBufferSource: () => (a.source = { connect() {}, start() {}, stop() { a.source.onended?.(); } }), destination: {},
  });
  return a;
}
function fakeWindow() {
  const win = { contexts: [], saved: [] };
  win.AudioContext = function ({ sampleRate }) { const a = fakeAudio(sampleRate); win.contexts.push(a); return a; };
  win.Blob = function (parts) { this.bytes = parts[0]; };
  win.URL = { createObjectURL: (b) => { win.saved.push({ blob: b }); return "blob:" + win.saved.length; }, revokeObjectURL() {} };
  win.setTimeout = () => {};
  win.document = { createElement: () => ({ click() { win.saved[win.saved.length - 1].name = this.download; } }) };
  return win;
}

test("sms sound window: draws the PSG, plays and saves at the state's rate, NTSC and PAL", () => {
  for (const [video, rate, frame] of [["ntsc", 49716, FRAME], ["pal", 49262, PAL_FRAME]]) {
    const h = session("examples/sms/audio.s", { video });
    h.s.dbg.run(frame * 30);
    h.s.refresh();
    assertEqual(h.s.state.audiorate, rate, "the state's rate");
    assertEqual(h.s.sampling, { cycles: 72, rate }, "the run's audio");
    const win = fakeWindow(), { root } = mount(soundPanel, h.s, {}, win);
    const body = root.querySelector("#dbgsndbody").innerHTML;
    assert(body.includes("<h3>PSG</h3>") && body.includes("tone 0") && body.includes(`audio ${rate} Hz`), "drawn");
    h.s.selection = [0, 72 * 1000];
    root.querySelector("#dbgsndplay").fire("click", {});
    const ctx = win.contexts[0];
    assertEqual([ctx.sampleRate, ctx.rates[0], ctx.source.buffer.n], [rate, rate, 1000], "a sample every 72 T-states at the rate");
    root.querySelector("#dbgsndstop").fire("click", {});
    h.s.selection = [0, h.s.state.frontier];
    root.querySelector("#dbgsndwav").fire("click", {});
    const { blob, name } = win.saved[0], dv = new DataView(blob.bytes.buffer);
    assertEqual([name.slice(0, 6), dv.getUint32(24, true)], ["sms-0-", rate], "the WAV's rate");
    let loud = 0;
    for (let i = 44; i < blob.bytes.length; i += 2) loud = Math.max(loud, Math.abs(dv.getInt16(i, true)));
    assert(loud > 500, `${video}: sound in it: ${loud}`);
    h.s.close();
  }
});

test("sms sound window: the YM2413 with the FM unit, and break on its key on", () => {
  const h = session("tests/vm/sms/fm.s", { model: "sms1", region: "japan", fm: true });
  const sets = [];
  const real = h.s.setExtraBreakpoints;
  h.s.setExtraBreakpoints = (l, o) => { sets.push([o, l]); real(l, o); };
  const { root, m } = mount(soundPanel, h.s);
  root.querySelector("#dbgsndbreak").fire("change", { target: { dataset: { break: "fmkey" }, checked: true } });
  assertEqual(sets.at(-1), ["sms-sound", ["fmkey"]], "fmkey");
  h.s.run();
  h.flush();
  assertEqual(h.last("stop")?.text, "fmkey (fmkey:1)", "stopped at the key on");
  m.resized();
  assert(root.querySelector("#dbgsndbody").innerHTML.includes("<h3>YM2413</h3>"), "the YM2413");
  assert(root.querySelector("#dbgsndbody").innerHTML.includes("3 piano"), "channel 1's instrument");
  h.s.close();
});

test("sms session: a pad press made paused is replayed; pad 2 and Pause on their ports", () => {
  const h = session("examples/sms/input.s");
  h.s.dbg.run(FRAME * 2);
  h.s.refresh();
  const at = h.s.state.cycle;
  h.s.togglePad("1");
  h.s.togglePad("Left", 2);
  h.s.togglePad("Pause");
  assertEqual([h.s.padShown(h.s.state), h.s.padShown(h.s.state, 2)], [bit("1", "sms") | bit("Pause", "sms"), bit("Left", "sms")], "shown at once");
  h.s.dbg.run(at + FRAME);
  h.s.refresh();
  const pad = h.s.state.pad;
  assertEqual([pad.pads[0], pad.pads[1], pad.pause], [0x10, 0x04, true], "the machine has them");
  h.s.seek(0);
  h.s.seek(at + FRAME);
  assertEqual(h.s.state.pad.pads, [0x10, 0x04], "replayed after going back");
  const ev = JSON.parse(h.s.dbg.events(at - 10, at + FRAME, ["pad"], 1000));
  assert(ev.points.some((p) => /pad 1 buttons held: 1|Pause pressed/.test(p.text)), "on the pad lane: " + ev.points.map((p) => p.text).join(" / "));
  // the pad window draws both pads
  const { root } = mount(padPanel, h.s);
  assert(root.innerHTML.includes('data-pad="2"') && root.innerHTML.includes("Pause"), "pad 1, the console buttons and pad 2");
  assertEqual(h.s.padKind, "sms2", "the Master System II's table");
  assert(!root.innerHTML.includes("Reset"), "the Master System II has no Reset");
  h.s.close();
});

test("sms session: the Game Gear's Start, and its pad table", () => {
  const h = session("tests/vm/sms/gg.s", { model: "gg" });
  assertEqual(h.s.padKind, "gg", "the Game Gear's table");
  h.s.togglePad("Start");
  h.s.dbg.run(h.s.state.cycle + 1000);
  h.s.refresh();
  assertEqual(h.s.state.pad.start, true, "port 2 bit 0 is Start");
  h.s.close();
});

test("sms session: Reset on the first Master System only, its pad table and pad lane", () => {
  for (const [model, kind, reset] of [["sms1", "sms", true], ["sms2", "sms2", false]]) {
    const h = session("examples/sms/input.s", { model });
    assertEqual(h.s.padKind, kind, model + "'s table");
    const at = h.s.state.cycle;
    h.s.dbg.input(2, 2); // port 2's bit 1, Reset's
    h.s.dbg.run(at + FRAME);
    h.s.refresh();
    const ev = JSON.parse(h.s.dbg.events(0, at + FRAME, ["pad"], 1000));
    assertEqual(ev.points.some((p) => /Reset pressed/.test(p.text)), reset, model + " on the pad lane: " + ev.points.map((p) => p.text).join(" / "));
    const { root } = mount(padPanel, h.s);
    assertEqual(root.innerHTML.includes("Reset"), reset, model + "'s pad window");
    h.s.close();
  }
});

test("sms session: the Z80 window's pc: and step on the machine", () => {
  const h = session("examples/sms/interrupts.s");
  h.s.setExtraBreakpoints(["pc:0038"], "sms-z80");
  h.s.run();
  h.flush();
  assertEqual(h.last("stop")?.text, "pc:0038", "the interrupt handler");
  assertEqual(SMS.stopWindow(h.last("stop")), "sms-z80", "brings the Z80 window forward");
  h.s.setExtraBreakpoints(["step"], "sms-z80");
  h.s.run();
  h.flush();
  assert(/^step: \$[0-9A-F]{4} retired$/.test(h.last("stop")?.text), "one instruction: " + h.last("stop")?.text);
  h.s.close();
});

test("sms session: the TMS9918 modes' tables decode to the picture the machine drew", () => {
  const h = session("tests/vm/sms/vdp_legacy.s");
  h.s.setExtraBreakpoints([], "x");
  const seen = new Set();
  for (const f of [17, 20, 23]) {
    h.s.dbg.run(FRAME * (f + 1) - 228 * 70 - h.s.dbg.cycle());
    h.s.refresh();
    const s = h.s.state, d = h.s.dbg, r = s.vdp.regs.map((x) => parseInt(x, 16));
    seen.add(s.vdp.mode);
    const vram = d.memory(0, 0x4000, "vram"), fb = d.memory(0, FB_WIDTH * FB_LINES * 2, "frame"), pal = tmsTable(d.memory(0, 64, "cram"), false);
    const px = legacyPixels(vram, r, s.vdp.mode), bg = r[7] & 15;
    let same = 0, n = 0;
    for (let y = 0; y < 150; y += 2) {
      for (let x = 0; x < 256; x += 3) {
        const w = fbWord(fb, (y * FB_WIDTH + 13 + x) * 2);
        if (w >> 14 === 2) continue; // a sprite's
        const c = (px[y * 256 + x] || bg) * 3;
        n++;
        if ((w & 15) * 17 === pal[c] && ((w >> 4) & 15) * 17 === pal[c + 1] && ((w >> 8) & 15) * 17 === pal[c + 2]) same++;
      }
    }
    assertEqual(same, n, s.vdp.mode);
  }
  assertEqual([...seen], ["Text", "Graphic II", "Multicolor"], "three modes");
  h.s.close();
});
