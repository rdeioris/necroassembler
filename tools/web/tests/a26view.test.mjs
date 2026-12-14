// web/a26-view.js: the TIA's colours against the Rust side's, the frame buffer, the playfield and
// a line's objects, the TIA's and the sound's text; the 2600's joystick and switches; and the
// windows on the real WASM running examples/atari2600.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import {
  A26, KINDS, tiaRgb, PALETTE, frameRgba, frameRows, playfieldBit, playfieldText, playerMode, lineObjects, tiaLines,
  audioHtml, channelClock, padOf, switchesOf,
} from "../../../web/a26-view.js";
import { PADS, bit, heldNames, padInput, switchBit } from "../../../web/pad.js";
import { createSession } from "../../../web/debugger.js";
import { PANELS } from "../../../web/panels/index.js";
import { defaultLayout, MODE_OF } from "../../../web/desk/docks.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");

test("a26 view: the palette is the Rust side's (atari2600/palette.rs)", () => {
  // printed from necro_vm::atari2600::palette::rgb(colour)
  const rust = [
    [0x00, [0, 0, 0]], [0x02, [51, 51, 51]], [0x0E, [235, 235, 235]], [0x1C, [204, 222, 111]], [0x46, [162, 92, 83]],
    [0x4E, [255, 215, 206]], [0x7E, [255, 204, 255]], [0x86, [123, 89, 203]], [0xA2, [20, 52, 126]], [0xC6, [60, 137, 122]],
    [0xD2, [1, 82, 22]], [0xF0, [0, 48, 0]],
  ];
  for (const [c, rgb] of rust) {
    assertEqual(tiaRgb(c), rgb, "colour " + c.toString(16));
    assertEqual(tiaRgb(c | 1), rgb, "bit 0 ignored");
    assertEqual([...PALETTE.subarray(c * 3, c * 3 + 3)], rgb, "the table's " + c.toString(16));
  }
  // all 256 bytes hash as the Rust side's (h = h * 31 + c over r, g, b)
  let h = 0;
  for (const c of PALETTE) h = (Math.imul(h, 31) + c) >>> 0;
  assertEqual(h, 654282144, "all 256 colour bytes");
});

test("a26 view: the frame's colour bytes become RGBA, two pixels wide", () => {
  const bytes = new Uint8Array(160 * 312);
  bytes[0] = 0x46; bytes[1] = 0x0E;
  const d = frameRgba(bytes, 262);
  assertEqual(d.length, 320 * 262 * 4, "320 x 262");
  assertEqual([...d.slice(0, 16)], [162, 92, 83, 255, 162, 92, 83, 255, 235, 235, 235, 255, 235, 235, 235, 255], "doubled");
  assertEqual(frameRows(bytes), 262, "an NTSC frame");
  bytes[300 * 160] = 2;
  assertEqual(frameRows(bytes), 312, "drawn past line 262: all of it");
});

test("a26 view: the playfield's 40 bits, repeated and reflected", () => {
  // PF0 bits 4-7, then PF1 bits 7-0, then PF2 bits 0-7
  const pf = [0x10, 0x80, 0x01];
  assertEqual(playfieldText(pf, false), "#...#.......#......." + "#...#.......#.......", "repeated");
  assertEqual(playfieldText(pf, true), "#...#.......#......." + ".......#.......#...#", "reflected");
  assert(playfieldBit([0, 0, 0x80], false, 19), "PF2 bit 7 is bit 19");
});

test("a26 view: a line's objects from NUSIZ, REFP, the graphics and the positions", () => {
  assertEqual(playerMode(3), [[16, 32], 1], "three copies close");
  assertEqual(playerMode(7), [[], 4], "quad");
  const regs = new Array(64).fill(0);
  regs[0x04] = 0x01; // P0: two copies close
  regs[0x05] = 0x25; // P1: double, missile 4 px
  regs[0x0B] = 8; // REFP0
  regs[0x1D] = 2; regs[0x1E] = 2; // ENAM0, ENAM1
  regs[0x0A] = 0x10; // ball 2 px
  regs[0x06] = 0x46;
  const tia = {
    objects: [["P0", 10], ["P1", 150], ["M0", 0], ["M1", 158], ["BL", 80]].map(([name, position]) => ({ name, position })),
    registers: { vdel: { p0: false, p1: true, bl: false }, grp_new: ["C0", "FF"], grp_old: ["00", "81"], enabl: { new: true, old: false } },
  };
  const [p0, p1, m0, m1, bl] = lineObjects(regs, tia);
  const on = (o) => [...o.pixels.keys()].filter((x) => o.pixels[x]);
  assertEqual(on(p0), [16, 17, 32, 33], "GRP0 C0 reflected: its bits 6-7 at the right, and the copy 16 on");
  assertEqual(p0.colour, 0x46, "COLUP0");
  assertEqual(on(p1), [4, 5, 150, 151], "VDELP1: the old graphics 81, double, its last pixel wrapping round the line");
  assertEqual(on(m0), [0, 16], "M0 1 px, with P0's copy");
  assertEqual(on(m1), [0, 1, 158, 159], "M1 4 px wrapping");
  assertEqual(on(bl), [80, 81], "the ball 2 px");
  regs[0x28] = 2; // RESMP0: the missile locked to its player, not drawn
  assertEqual(on(lineObjects(regs, tia)[2]), [], "RESMP0 hides M0");
});

test("a26 view: the description's kinds, menus, stop windows and position", () => {
  assertEqual(KINDS[0], ["", "any event"], "any first");
  for (const k of ["collision", "underflow", "vsync"]) assert(KINDS.some(([x]) => x === k), k);
  assertEqual(A26.stopWindow({ text: "COLUBK written at 0009" }), "a26-tia", "tiareg");
  assertEqual(A26.stopWindow({ text: "AUDV0 written at 0019" }), "a26-audio", "a sound register");
  assertEqual(A26.stopWindow({ text: "WSYNC at line 3 clock 12" }), "a26-tia", "wsync");
  assertEqual(A26.stopWindow({ text: "frame 4 ends" }), "a26-tia", "vsync");
  assertEqual(A26.stopWindow({ text: "timer underflow" }), "a26-tia", "timer");
  assertEqual(A26.stopWindow({ text: "collision P0-P1 at line 0 clock 0" }), "a26-tia", "collision");
  assertEqual(A26.stopWindow({ text: "breakpoint at F000" }), null, "a line's");
  assertEqual(A26.soundBreakMenu[0].args.map(([, n]) => n), ["AUDC0", "AUDC1", "AUDF0", "AUDF1", "AUDV0", "AUDV1"], "sound");
  const tiareg = A26.breakMenu.find((m) => m.id === "tiareg");
  assertEqual(tiareg.args[0], ["00", "VSYNC"], "the TIA's registers from VSYNC");
  assert(!tiareg.args.some(([, n]) => n.startsWith("AUD")), "the sound's in its own window");
  assertEqual(A26.position({ frame: 2, line: 40, clock: 68 }), "frame 2 · line 40·68", "position");
  assertEqual(channelClock(0), 31399, "AUDF 0");
});

test("a26 pad: the arrows and Space for joystick 0, and the console switches", () => {
  assertEqual(PADS.atari2600.buttons, ["Up", "Down", "Left", "Right", "Fire"], "bits 0-4 of port 0");
  const p = padInput("atari2600");
  for (const k of ["ArrowUp", "ArrowRight", "Space"]) p.key(k, true);
  assertEqual(p.held(), 0x19, "up, right and fire");
  assertEqual(heldNames(0x19, "atari2600"), "Up Right Fire", "names");
  assert(!p.key("KeyZ", true), "Z is nothing on the 2600");
  assertEqual(bit("Fire", "atari2600"), 16, "fire is bit 4");
  assertEqual(["RESET", "SELECT", "B/W", "left A", "right A"].map((l) => switchBit(l, "atari2600")), [1, 2, 4, 8, 16], "port 1's bits");
  assertEqual(padOf({ input: { joysticks: "0110" } }), 0x10, "joystick 0 from the state");
  assertEqual(switchesOf({ input: { switches: "05" } }), 5, "the switches from the state");
});

test("a26 windows: registered for the a26 mode, in its layout", () => {
  assertEqual(MODE_OF.atari2600, "a26", "the mode");
  assertEqual(PANELS["a26-tia"].modes, ["a26"], "the TIA");
  assertEqual(PANELS["a26-audio"].modes, ["a26"], "the sound");
  const l = defaultLayout("a26");
  assertEqual(l.areas.center.tabs.map((t) => t.kind), ["a26-tia"], "the TIA in the middle");
  assertEqual(l.areas.right.tabs.map((t) => t.kind), ["registers", "a26-audio", "pad"], "the CPU, the sound and the pad");
});

/** A session on examples/atari2600/<name>.s; `frame` runs what a run asks for at once unless given. */
function a26Session(name, frame = (fn) => fn()) {
  const r = check("atari2600", readFileSync(join(root, `examples/atari2600/${name}.s`), "utf8"));
  const events = [];
  const s = createSession({
    Debugger: necro.Debugger, target: "atari2600", exe: r.bytes, listing: r.listing, desc: A26,
    emit: (e, v) => events.push([e, v]), frame,
  });
  s.restart();
  return { r, s, events };
}

test("a26 session: the starter program runs a frame of 262 lines", () => {
  const app = readFileSync(join(root, "web/app.js"), "utf8");
  const starter = JSON.parse(/^ {2}"atari2600": ("(?:[^"\\]|\\.)*"),$/m.exec(app)[1]);
  const r = check("atari2600", starter);
  const d = necro.Debugger.load("atari2600", r.bytes, r.listing, {});
  d.set_breakpoints(["vsync"]);
  JSON.parse(d.run(100_000));
  const a = JSON.parse(d.state()).cycle;
  assert(/^frame \d+ ends$/.test(JSON.parse(d.run(100_000)).stop.text), "a frame ends");
  assertEqual(JSON.parse(d.state()).cycle - a, 262 * 76, "262 lines of 76 cycles");
  const frame = d.memory(0, 160 * 312, "frame");
  assert(new Set(frame).size > 10, "the lines have their colours");
  d.free();
});

test("a26 session: the joystick and the switches reach the machine, the TIA's window decodes", () => {
  const { s } = a26Session("players");
  s.dbg.run(19912 * 3);
  s.refresh();
  assertEqual(s.padShown(s.state), 0, "nothing held");
  s.togglePad("Right");
  assertEqual(s.padShown(s.state), 8, "Right held from the cursor on");
  const x0 = s.dbg.memory(0x80, 1, "cpu")[0];
  s.dbg.run(19912 * 10);
  s.refresh();
  assertEqual(padOf(s.state), 8, "the machine has it");
  assert(s.dbg.memory(0x80, 1, "cpu")[0] > x0, "player 0 moved right");
  assertEqual(s.state.riot.swcha, "7F", "SWCHA: right pressed reads 0");
  s.setInput(1, 4, "switches B/W on");
  assertEqual(s.inputShown(1, s.state, switchesOf(s.state)), 4, "shown at the cursor before the machine takes it");
  s.dbg.run(10);
  s.refresh();
  assertEqual(switchesOf(s.state), 4, "B/W");
  assertEqual(s.state.riot.swchb, "37", "SWCHB bit 3 clear");
  const sections = A26.cpuSections(s.state, null);
  assertEqual(sections.map((x) => x.title), ["6507", "Registers", "System"], "the CPU window");
  assert(sections[2].html.includes("joystick 0: right"), "the joystick shown: " + sections[2].html);
  const lines = tiaLines(s.state);
  assert(lines[0].startsWith("VSYNC "), lines[0]);
  assert(lines.some((l) => /^P0 at \d+/.test(l)), "the positions: " + lines.join("\n"));
  const regs = s.state.tia.regs.map((v) => parseInt(v, 16));
  assertEqual(lineObjects(regs, s.state.tia).length, 5, "five objects");
  const rgba = frameRgba(s.dbg.memory(0, 160 * 312, "frame"), 262);
  assert(rgba.some((v, i) => i % 4 !== 3 && v !== 0), "the frame isn't black");
  s.close();
});

test("a26 session: the sound plays at 31,399 Hz and its registers break", () => {
  const { s } = a26Session("sound");
  assertEqual(s.sampling, { cycles: 38, rate: 31399 }, "the rate");
  s.dbg.run(19912 * 30);
  s.refresh();
  const a = s.audio("cursor") ?? [];
  const all = s.dbg.audio(0, s.state.cycle);
  assert(all.length > 0 && all.some((v) => v !== 0), "sound");
  assert(Array.isArray(a), "the cursor's range");
  assert(audioHtml(s.state.audio).includes("channel 0"), "the channels");
  s.setExtraBreakpoints(["tiareg:19"], "a26-audio");
  const res = JSON.parse(s.dbg.run(19912 * 2));
  assert(/^AUDV0 written/.test(res.stop?.text ?? ""), "an AUDV0 write stops: " + JSON.stringify(res.stop));
  assertEqual(A26.stopWindow(res.stop), "a26-audio", "in the sound's window");
  s.close();
});

test("a26 session: a run goes a sixtieth of a second a frame", () => {
  const frames = [];
  const { s } = a26Session("playfield", (fn) => frames.push(fn));
  frames.length = 0;
  s.run();
  frames.shift()();
  assertEqual(s.dbg.cycle(), A26.runChunk, "one chunk");
  s.stop();
  s.close();
});
