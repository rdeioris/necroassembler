// web/apple2-view.js: the picture coloured from the scanner's bytes and modes as the Rust side's
// render.rs does (its own tests' patterns, and whole frames of the examples against its hashes),
// the pages in memory, the keyboard's keys; and the windows on the real WASM running
// examples/apple2.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import {
  APPLE2, KINDS, PALETTE, textDots, ascii, stubGlyph, lineDots, lineColours, frameRgba, modeText, textRowAddress,
  hiresLineAddress, pageFrame, textPage, asciiOf, keyOf, speakerLines, COLUMNS, DOTS, FRAME_SIZE, MODE_OFFSET, MODE_TEXT,
  MODE_GRAPHICS, MODE_HIRES, MODE_SHOWS_HIRES, MODE_FLASH, MODE_MIXED,
} from "../../../web/apple2-view.js";
import { FONT8X8_BASIC, glyphRow } from "../../../web/font8x8.js";
import { padInput } from "../../../web/pad.js";
import { createSession } from "../../../web/debugger.js";
import { PANELS } from "../../../web/panels/index.js";
import { defaultLayout, MODE_OF } from "../../../web/desk/docks.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const HIRES = MODE_HIRES | MODE_GRAPHICS | MODE_SHOWS_HIRES;

/** A frame whose line 0 has `mode` and starts with `bytes`. */
function frame(mode, bytes) {
  const f = new Uint8Array(FRAME_SIZE);
  f.set(bytes);
  f[MODE_OFFSET] = mode;
  return f;
}
/** Line 0's colour numbers, as render.rs's tests read them back. */
const colours = (f, glyph = () => 0) => {
  const { dots, colour } = lineDots(f, 0, glyph);
  return [...lineColours(dots, colour)];
};
const hash = (px) => {
  let h = 0;
  for (let i = 0; i < px.length; i++) if (i % 4 !== 3) h = (Math.imul(h, 31) + px[i]) >>> 0;
  return h;
};

test("apple2 view: the palette and font8x8 are the Rust side's", () => {
  assertEqual(PALETTE[0], [0, 0, 0], "black");
  assertEqual(PALETTE[1], [0xDD, 0x00, 0x33], "magenta $D03");
  assertEqual(PALETTE[9], [0xFF, 0x66, 0x00], "orange $F60");
  assertEqual(PALETTE[15], [255, 255, 255], "white");
  assertEqual(FONT8X8_BASIC.length, 128 * 8, "128 glyphs");
  assertEqual([0, 1, 2, 3, 4, 5, 6, 7].map((r) => glyphRow(65, r)), [0x0C, 0x1E, 0x33, 0x33, 0x3F, 0x33, 0x33, 0x00], "A");
  assertEqual(glyphRow(65 | 0x80, 0), 0x0C, "bit 7 ignored");
  assertEqual([ascii(0x00), ascii(0xA1), ascii(0xC1), ascii(0x41)], [64, 33, 65, 65], "@, !, A, A");
  assertEqual(stubGlyph(0xC1, 1), 0x1E, "the stub's A");
});

test("apple2 view: lo-res blocks show their colour (render.rs's test)", () => {
  const c = colours(frame(MODE_GRAPHICS, [0x09, 0x0D, 0x06]));
  assert(c.slice(1, 12).every((n) => n === 9), c.slice(0, 14).join());
  assert(c.slice(15, 26).every((n) => n === 13), c.slice(14, 28).join());
  assert(c.slice(29, 40).every((n) => n === 6), "blue");
  // lines 4-7 of the row show the high nibble
  const f = frame(MODE_GRAPHICS, []);
  f[5 * COLUMNS] = 0x90;
  f[MODE_OFFSET + 5] = MODE_GRAPHICS;
  const px = frameRgba(f);
  assertEqual([...px.slice((5 * DOTS + 5) * 4, (5 * DOTS + 5) * 4 + 3)], PALETTE[9], "orange on line 5");
  // drawn again into the same output: an unchanged frame isn't recoloured, a changed one is
  px.fill(7);
  frameRgba(Uint8Array.from(f), undefined, px);
  assertEqual(px[0], 7, "unchanged: left alone");
  f[5 * COLUMNS] = 0x10;
  frameRgba(f, undefined, px);
  assertEqual([...px.slice((5 * DOTS + 5) * 4, (5 * DOTS + 5) * 4 + 3)], PALETTE[1], "changed: redrawn (magenta)");
});

test("apple2 view: hi-res lone dots are the four colours and pairs white (render.rs's test)", () => {
  assertEqual(colours(frame(HIRES, [0x01]))[1], 3, "even column: violet");
  assertEqual(colours(frame(HIRES, [0x02]))[3], 12, "odd column: green");
  assertEqual(colours(frame(HIRES, [0x81]))[2], 6, "delayed even: blue");
  assertEqual(colours(frame(HIRES, [0x82]))[4], 9, "delayed odd: orange");
  let c = colours(frame(HIRES, [0x55, 0x2A]));
  assert(c.slice(1, 13).every((n) => n === 3), "$55 a violet band: " + c.slice(0, 14).join());
  c = colours(frame(HIRES, [0x2A, 0x55]));
  assert(c.slice(3, 25).every((n) => n === 12), "$2A $55 green: " + c.slice(0, 28).join());
  assertEqual(colours(frame(HIRES, [0x03])).slice(0, 4), [7, 15, 14, 12], "two dots: white in the middle, fringed");
  c = colours(frame(HIRES, [0x7F, 0x7F]));
  assert(c.slice(1, 26).every((n) => n === 15), "a run is white");
});

test("apple2 view: the palette bit extends an undelayed byte's last dot (render.rs's test)", () => {
  let { dots, colour } = lineDots(frame(HIRES, [0x40, 0x80]), 0);
  assert(colour, "graphics is in colour");
  assertEqual([...dots.slice(12, 16)], [1, 1, 1, 0], "dot 6 held a clock into the next byte");
  ({ dots } = lineDots(frame(HIRES, [0xC0, 0x00]), 0));
  assertEqual([...dots.slice(12, 16)], [0, 1, 0, 0], "a delayed dot 6 cut to half");
});

test("apple2 view: text is white, inverse and flashing (render.rs's test)", () => {
  const glyph = (c, row) => (row === 0 && ascii(c) === 65 ? 0x0C : 0);
  const f = frame(MODE_TEXT, [0xC1, 0x01, 0x41, 0xA0]);
  const { dots, colour } = lineDots(f, 0, glyph);
  assert(!colour, "a TEXT line is monochrome");
  const cell = (d, col) => [0, 1, 2, 3, 4, 5, 6].map((b) => d[col * 14 + 2 * b]);
  assertEqual(cell(dots, 0), [0, 0, 1, 1, 0, 0, 0], "normal");
  assertEqual(cell(dots, 1), [1, 1, 0, 0, 1, 1, 1], "inverse");
  assertEqual(cell(dots, 2), [0, 0, 1, 1, 0, 0, 0], "flashing, shown normal");
  f[MODE_OFFSET] |= MODE_FLASH;
  assert(!lineDots(f, 0, glyph).dots[2 * 14 + 4], "flashing, shown inverse");
  assertEqual(textDots(0x20, 0, false), 0x7F, "an inverse space is all lit");
  f[MODE_OFFSET] = MODE_TEXT;
  assertEqual([...frameRgba(f, glyph).slice(4 * 4, 4 * 4 + 3)], PALETTE[15], "white");
  assertEqual(modeText(HIRES | MODE_MIXED | 8), "hi-res (mixed), page 2", "a mode byte");
});

test("apple2 view: the pages' addresses, and a page read from memory", () => {
  assertEqual([0, 1, 8, 23].map((r) => textRowAddress(r).toString(16)), ["400", "480", "428", "7d0"], "text rows");
  assertEqual(textRowAddress(0, 2), 0x800, "page 2");
  assertEqual([0, 1, 8, 64, 191].map((y) => hiresLineAddress(y).toString(16)), ["2000", "2400", "2080", "2028", "3fd0"], "hi-res lines");
  const mem = new Uint8Array(0x10000);
  mem.set([0xC8, 0xC9, 0x01], 0x400);
  assertEqual(textPage(mem)[0].slice(0, 4), "HIa@", "normal, then inverse in lower case");
  const f = pageFrame(mem, "text");
  assertEqual([f[0], f[MODE_OFFSET], f[MODE_OFFSET + 191]], [0xC8, MODE_TEXT, MODE_TEXT], "a page made a frame");
  mem[0x2000] = 0x7F;
  assertEqual(pageFrame(mem, "hi-res")[0], 0x7F, "the hi-res page");
});

test("apple2 keyboard: typed keys are upper case ASCII, RETURN $0D", () => {
  assertEqual(["a", "A", "1", " ", "Enter", "ArrowLeft", "ArrowRight", "Escape", "Shift", "F1"].map((k) => asciiOf(k)),
    [0x41, 0x41, 0x31, 0x20, 0x0D, 0x08, 0x15, 0x1B, null, null], "keys");
  assertEqual(["]", "^", "@", "[", "\\", "_", "`", "{", "|", "}", "~", "Tab"].map((k) => asciiOf(k)),
    [0x5D, 0x5E, 0x40, null, null, null, null, null, null, null, null, null], "only what the II+ keyboard has");
  assertEqual([asciiOf("a", true), asciiOf("Z", true), asciiOf("1", true)], [0x01, 0x1A, null], "Ctrl+A-Z");
  assertEqual(keyOf({ key: "g", ctrlKey: true }, true), [[0, 0x07]], "Ctrl+G is BEL");
  assertEqual(keyOf({ key: "q" }, true), [[0, 0x51]], "a press is input(0, ascii)");
  assertEqual(keyOf({ key: "q" }, false), [], "letting go sends nothing");
  assertEqual(keyOf({ key: "F2" }, true), null, "a key the Apple hasn't");
  const p = padInput("apple2");
  assert(!p.key("ArrowUp", true) && p.held() === 0, "no pad");
  const gamepad = { buttons: Array.from({ length: 16 }, () => ({ pressed: true, value: 1 })), axes: [-1, -1] };
  assertEqual(p.held([gamepad]), 0, "a gamepad connected holds nothing, and doesn't throw");
});

test("apple2 view: kinds, menus, stop windows and layout", () => {
  assertEqual(KINDS[0], ["", "any event"], "any first");
  assert(KINDS.some(([k]) => k === "toggle"), "speaker toggles");
  assertEqual(APPLE2.breakMenu[0].args[0], ["C050", "TXTCLR"], "the display switches");
  assertEqual(APPLE2.stopWindow({ text: "TXTCLR read at C050" }), "apple2-video", "a switch");
  assertEqual(APPLE2.stopWindow({ text: "KBDSTRB read at C010" }), "apple2-video", "the keyboard");
  assertEqual(APPLE2.stopWindow({ text: "speaker high at line 3 cycle 12" }), "apple2-speaker", "speaker");
  assertEqual(APPLE2.stopWindow({ text: "SPKR read at C030" }), "apple2-speaker", "switch:C030");
  assertEqual(APPLE2.stopWindow({ text: "breakpoint at 0803" }), null, "a line's");
  assertEqual(APPLE2.position({ frame: 1, scanline: 20, h: 3 }), "frame 1 · line 20·3", "position");
  assertEqual(speakerLines({ level: true, output: 5, toggles: 2, last_frame: 9, last_toggle: null })[2], "last toggle at cycle —", "never");
  assertEqual(MODE_OF.apple2, "apple2", "the mode");
  const l = defaultLayout("apple2");
  assertEqual(l.areas.center.tabs.map((t) => t.kind), ["apple2-video"], "the video in the middle");
  assertEqual(l.areas.right.tabs.map((t) => t.kind), ["registers", "keyboard", "apple2-speaker"], "the CPU, the keyboard, the speaker");
  for (const k of ["apple2-video", "apple2-speaker", "keyboard"]) assert(PANELS[k].modes.includes("apple2"), k);
});

test("apple2 view: the examples' frames are coloured as the Rust side colours them", () => {
  // render::rgb's hash (h = h * 31 + c over r, g, b) of each frame, 40 frames in
  const rust = { hires: 4288652784, lores: 2465649252, text: 3955135840 };
  for (const [name, h] of Object.entries(rust)) {
    const r = check("apple2", readFileSync(join(root, `examples/apple2/${name}.s`), "utf8"));
    const d = necro.Debugger.load("apple2", r.bytes, r.listing, {});
    d.run(17030 * 40);
    assertEqual(hash(frameRgba(d.memory(0, FRAME_SIZE, "frame"))), h, name);
    d.free();
  }
});

/** A session on examples/apple2/<name>.s; `frame` runs what a run asks for at once unless given. */
function a2Session(name, frame = (fn) => fn()) {
  const r = check("apple2", readFileSync(join(root, `examples/apple2/${name}.s`), "utf8"));
  const s = createSession({
    Debugger: necro.Debugger, target: "apple2", exe: r.bytes, listing: r.listing, desc: APPLE2, emit: () => {}, frame,
  });
  s.restart();
  return s;
}

test("apple2 session: the starter program echoes typed keys, one a frame", () => {
  const app = readFileSync(join(root, "web/app.js"), "utf8");
  const starter = JSON.parse(/^ {2}"apple2": ("(?:[^"\\]|\\.)*"),$/m.exec(app)[1]);
  const r = check("apple2", starter);
  const frames = [];
  const s = createSession({
    Debugger: necro.Debugger, target: "apple2", exe: r.bytes, listing: r.listing, desc: APPLE2, emit: () => {},
    frame: (fn) => frames.push(fn),
  });
  s.restart();
  assert(!s.typeKeys([[0, 0x41]]), "paused: not typed");
  s.run();
  frames.shift()();
  assert(s.typeKeys([...keyOf({ key: "o" }, true), ...keyOf({ key: "k" }, true)]), "running: typed");
  frames.shift()();
  frames.shift()();
  frames.shift()();
  s.stop();
  assertEqual(s.dbg.cycle(), 4 * APPLE2.runChunk, "four frames of a sixtieth of a second");
  assertEqual(textPage(s.dbg.memory(0, 0x1000, "cpu"))[0].slice(0, 8), "HELLO OK", "both keys, each on a frame of its own");
  s.close();
});

test("apple2 session: the keyboard example, the video and the CPU windows", () => {
  const s = a2Session("keyboard", () => {});
  s.dbg.run(17030 * 10);
  s.dbg.input(0, 0x5A);
  s.dbg.run(17030 * 2);
  s.refresh();
  const st = s.state;
  assertEqual(st.keyboard.key, "'Z'", "the last key");
  assert(APPLE2.keyboardLines(st)[0].includes("KBD reads 5A"), "taken: " + APPLE2.keyboardLines(st)[0]);
  const sections = APPLE2.cpuSections(st, null);
  assertEqual(sections.map((x) => x.title), ["6502", "Registers", "System"], "the CPU window");
  assert(sections[2].html.includes("keyboard: 'Z' (KBD 5A)"), sections[2].html);
  assert(textPage(s.dbg.memory(0, 0x1000, "cpu")).some((row) => row.includes("Z")), "echoed on the screen");
  const frame = s.dbg.memory(0, FRAME_SIZE, "frame");
  assertEqual(frame[MODE_OFFSET] & MODE_GRAPHICS, 0, "text");
  s.close();
});

test("apple2 session: the speaker plays at 44,370 Hz and breaks on its toggles", () => {
  const s = a2Session("speaker");
  assertEqual(s.sampling, { cycles: 23, rate: 44370 }, "the rate");
  s.dbg.run(17030 * 20);
  s.refresh();
  assert(s.state.speaker.last_frame > 0, "toggles in the last frame");
  const all = s.dbg.audio(0, s.state.cycle);
  assert(all.length > 0 && all.some((v) => v !== 0), "sound");
  s.setExtraBreakpoints(["speaker"], "apple2-speaker");
  const res = JSON.parse(s.dbg.run(17030 * 2));
  assert(/^speaker (high|low) at line/.test(res.stop?.text ?? ""), "a toggle stops: " + JSON.stringify(res.stop));
  assertEqual(APPLE2.stopWindow(res.stop), "apple2-speaker", "in the speaker's window");
  s.close();
});

test("apple2 session: Ctrl+A typed into the keyboard is $01; elsewhere Ctrl stays the browser's", () => {
  const frames = [];
  const s = a2Session("keyboard", (fn) => frames.push(fn));
  frames.length = 0;
  s.run();
  const e = { code: "KeyA", key: "a", ctrlKey: true };
  assert(s.takesCtrl(e, true), "typed to the machine");
  assert(!s.takesCtrl(e, false), "outside the keyboard: the browser's");
  assert(s.keyDown(e, true), "typed");
  frames.shift()();
  s.refresh();
  assertEqual(s.state.keyboard.latch, "81", "Ctrl+A with the strobe bit");
  s.stop();
  s.close();
});

test("apple2 view: Apple's ROMs, when found, are load options", () => {
  assertEqual(Object.keys(APPLE2.romFiles), ["rom", "charrom"], "the ROM and the character ROM");
  assertEqual(APPLE2.options({ roms: { rom: 1 }, useRoms: true }), { rom: 1 }, "asked for");
  assertEqual(APPLE2.options({ roms: { rom: 1 } }), {}, "the stub by default");
});
