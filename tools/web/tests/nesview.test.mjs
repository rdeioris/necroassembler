// web/nes-view.js: the 2C02's colours against the Rust side's, the frame buffer, pattern tiles,
// attributes, nametables, the scroll, OAM, the PPU's and APU's text; the NES's pad; and the
// windows on the real WASM running examples/nes.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import {
  NES, KINDS, ntscRgb, PALETTE, frameRgba, tilePixel, tilePixels, attribute, nametablePixels, scrollOf, paletteTable,
  oamList, ppuLines, apuHtml, apuRows, noteName, pulseHz, channelSilent,
} from "../../../web/nes-view.js";
import { PADS, bit, heldNames, padInput } from "../../../web/pad.js";
import { createSession, RUN_CHUNK } from "../../../web/debugger.js";
import { MD } from "../../../web/md-view.js";
import { PSX } from "../../../web/psx-view.js";
import { PANELS } from "../../../web/panels/index.js";
import { defaultLayout, MODE_OF } from "../../../web/desk/docks.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");

test("nes view: the palette is the Rust side's (nes/palette.rs), emphasis included", () => {
  // printed from necro_vm::nes::palette::rgb(pixel), pixel = index | emphasis << 6
  const rust = [
    [0x000, [98, 98, 98]], [0x001, [0, 31, 178]], [0x00F, [0, 0, 0]], [0x012, [85, 42, 255]],
    [0x016, [194, 52, 0]], [0x01D, [0, 0, 0]], [0x020, [255, 255, 255]], [0x02A, [54, 246, 50]],
    [0x030, [255, 255, 255]], [0x03D, [184, 184, 184]], [0x056, [197, 39, 0]], [0x0AA, [15, 245, 11]],
    [0x112, [76, 28, 255]], [0x1F0, [189, 189, 189]], [0x1CE, [0, 0, 0]],
  ];
  for (const [p, rgb] of rust) {
    assertEqual(ntscRgb(p & 0x3F, p >> 6), rgb, "colour " + p.toString(16));
    assertEqual([...PALETTE.subarray(p * 3, p * 3 + 3)], rgb, "the table's " + p.toString(16));
  }
  // the whole table hashes as the Rust one does (h = h * 31 + c over the 512 colours' r, g, b)
  let h = 0;
  for (const c of PALETTE) h = (Math.imul(h, 31) + c) >>> 0;
  assertEqual(h, 1491597750, "all 512 colours");
});

test("nes view: the frame buffer's little-endian pixels become RGBA", () => {
  const bytes = new Uint8Array(256 * 240 * 2);
  bytes.set([0x16, 0x00, 0x56, 0x00, 0x0F, 0x00], 0); // red, red with red emphasis (bit 6), black
  const d = frameRgba(bytes);
  assertEqual([...d.slice(0, 12)], [194, 52, 0, 255, 197, 39, 0, 255, 0, 0, 0, 255], "three pixels");
  assertEqual([...d.slice(256 * 4, 256 * 4 + 4)], [98, 98, 98, 255], "colour 00 on the next row");
});

test("nes view: a pattern tile's pixels from its two planes", () => {
  const chr = new Uint8Array(0x2000);
  // tile 1 of the left table: row 0 plane 0 = 10000001, plane 1 = 11000000
  chr[16] = 0x81; chr[24] = 0xC0;
  assertEqual([...tilePixels(chr, 1).slice(0, 8)], [3, 2, 0, 0, 0, 0, 0, 1], "row 0: left pixel in bit 7");
  // tile $101 is the right table's tile 1, row 7
  chr[0x1010 + 7] = 0x01; chr[0x1018 + 7] = 0x01;
  assertEqual(tilePixel(chr, 0x101, 7, 7), 3, "both planes");
  assertEqual(tilePixel(chr, 0x101, 6, 7), 0, "neither");
});

test("nes view: attributes pick a palette per 2x2 tiles, and the nametables draw with them", () => {
  const vram = new Uint8Array(0x1000), chr = new Uint8Array(0x2000);
  // nametable 0's first attribute byte: top left 1, top right 2, bottom left 3, bottom right 0
  vram[0x3C0] = 0b00_11_10_01;
  assertEqual([attribute(vram, 0, 0, 0), attribute(vram, 0, 2, 0), attribute(vram, 0, 1, 3), attribute(vram, 0, 3, 3)], [1, 2, 3, 0], "quadrants");
  vram[0x400 + 0x3C0 + 9] = 0b01_00_00_00; // nametable 1, tiles 4-7 x 4-7: bottom right 1
  assertEqual(attribute(vram, 0x400, 7, 7), 1, "another table, another byte");
  // tile 1 all colour 3 in the right table; nametable 1's tile (6,6) is it
  chr.fill(0xFF, 0x1010, 0x1020);
  vram[0x400 + 6 * 32 + 6] = 1;
  const px = nametablePixels(vram, chr, 0x1000);
  assertEqual(px[(6 * 8) * 512 + 256 + 6 * 8], 1 * 4 + 3, "palette 1 colour 3 at (304, 48)");
  assertEqual(px[0], 0, "transparent is the backdrop, 0");
  assertEqual(nametablePixels(vram, chr, 0)[(6 * 8) * 512 + 256 + 6 * 8], 0, "the left table's tile 1 is empty");
});

test("nes view: the scroll from loopy's t and x", () => {
  // nametable 3, coarse X 5, coarse Y 7, fine Y 2, fine x 3
  const t = (2 << 12) | (3 << 10) | (7 << 5) | 5;
  assertEqual(scrollOf(t, 3), { x: 256 + 40 + 3, y: 240 + 56 + 2 }, "in the bottom right table");
  assertEqual(scrollOf(0, 0), { x: 0, y: 0 }, "home");
});

test("nes view: palette RAM, OAM and the PPU's lines", () => {
  const pal = new Uint8Array(32);
  pal[0] = 0x0F; pal[5] = 0x56; // $56: colour $16 (the top bits ignored)
  const t = paletteTable(pal);
  assertEqual([...t.subarray(0, 3)], [0, 0, 0], "backdrop black");
  assertEqual([...t.subarray(15, 18)], [194, 52, 0], "palette 1 colour 1");
  assertEqual([...paletteTable(pal, 1).subarray(15, 18)], [197, 39, 0], "with red emphasis");
  const oam = new Uint8Array(256);
  oam.set([0x1F, 0x21, 0xE3, 0x40], 4); // sprite 1: y 31, tile $21, palette 3, behind, flipped both ways, x 64
  const [, s1] = oamList(oam, false, 0x1000);
  assertEqual(s1, { n: 1, x: 64, y: 32, tile: 0x121, pal: 3, behind: true, hflip: true, vflip: true, h: 8 }, "8x8");
  assertEqual(oamList(oam, true, 0)[1].tile, 0x120, "8x16: bit 0 picks the left table, the top tile even");
  oam[9] = 0x21; // sprite 2's tile
  assertEqual(oamList(oam, true, 0)[2].tile, 0x100 | 0x20, "8x16: an odd number is the right table");
  const lines = ppuLines({
    ctrl: "90", mask: "1E", status: "80", decoded: { ctrl: "NMI on", mask: "BG on", status: "vblank" },
    v: "2C05", t: "0C05", x: 3, w: true, oam_addr: "00", read_buffer: "12", io: "80", line: 241, line_kind: "vblank",
    dot: 5, odd: true, rendering: false, resetting: false, nmi: true, fetch: "idle", sprites_next: 0, sprites_line: 0, sprite0_line: false,
  });
  assertEqual(lines[0], "PPUCTRL 90: NMI on", "PPUCTRL");
  assert(lines[3].includes("scroll 299,240"), "the scroll: " + lines[3]);
  assertEqual(lines.at(-1), "dot's fetch: idle", "the fetch last");
});

test("nes view: the APU's channels, notes and silence", () => {
  assertEqual(noteName(440), "A4", "A4");
  assertEqual(noteName(pulseHz(253)), "A4", "pulse period 253 is 440.4 Hz");
  assertEqual(noteName(5), "", "below hearing");
  const env = { volume: 15, constant: true, loop: false, param: 15, decay: 0 };
  const pulse = (more = {}) => ({ enabled: true, duty: "50%", period: 253, timer: 0, length: 10, halt: false, envelope: env,
    sweep: { enabled: false, period: 0, negate: false, shift: 0, target: 253 }, muted: false, output: 15, ...more });
  const apu = {
    pulse1: pulse(), pulse2: pulse({ length: 0 }),
    triangle: { enabled: true, period: 100, timer: 0, length: 5, control: false, linear: 0, linear_period: 10, step: 3, output: 12 },
    noise: { enabled: true, mode: "long", period: 4, length: 3, halt: false, envelope: env, shift: "0001", output: 15 },
    dmc: { playing: false, irq_enabled: false, loop: false, rate: 428, level: 64, sample_addr: "C000", sample_len: 1, addr: "C000",
      remaining: 0, buffer: null, bits: 0, silent: true, irq: false },
    frame: { mode: "4-step", inhibit: true, irq: false, counter: 100 },
    status: "0D", regs: Array(24).fill("00"),
  };
  const rows = apuRows(apu).split("<tr").slice(1);
  assertEqual(rows.map((r) => /data-ch="(\w+)"/.exec(r)[1]), ["pulse1", "pulse2", "triangle", "noise", "dmc"], "five channels");
  assertEqual(rows.map((r) => r.includes('class="apu-ch off"')), [false, true, true, false, true], "the silent ones dimmed");
  assert(rows[0].includes("A4 440.40 Hz"), "the note: " + rows[0]);
  assert(channelSilent("triangle", apu.triangle), "a triangle with its linear counter at 0 holds");
  assert(apuHtml(apu).includes("frame counter 4-step · IRQ inhibited"), "the frame counter");
});

test("nes view: the description's kinds, menus and stop windows", () => {
  assertEqual(KINDS[0], ["", "any event"], "any first");
  assert(KINDS.some(([k]) => k === "sprite0"), "sprite 0");
  assertEqual(NES.stopWindow({ kind: "breakpoint", text: "APU register 4015 read" }), "nes-apu", "apureg");
  assertEqual(NES.stopWindow({ kind: "breakpoint", text: "DMC IRQ" }), "nes-apu", "dmcirq");
  assertEqual(NES.stopWindow({ kind: "breakpoint", text: "PPUSTATUS read at 2002" }), "nes-ppu", "ppureg");
  assertEqual(NES.stopWindow({ kind: "breakpoint", text: "OAMDATA written at 2004" }), "nes-ppu", "ppureg 4");
  assertEqual(NES.stopWindow({ kind: "breakpoint", text: "vertical blank" }), "nes-ppu", "vblank");
  assertEqual(NES.stopWindow({ kind: "breakpoint", text: "breakpoint at C000" }), null, "a line's");
  assertEqual(NES.soundBreakMenu[0].args.length, 22, "APU registers 00-13, 15 and 17");
  assertEqual(NES.position({ frame: 3, scanline: 241, dot: 1 }), "frame 3 · line 241·1", "position");
});

test("nes pad: the arrows, Z (A), X (B), Enter (Start) and Shift (Select), in the machine's bit order", () => {
  assertEqual(PADS.nes.buttons, ["A", "B", "Select", "Start", "Up", "Down", "Left", "Right"], "bits 0-7");
  const p = padInput("nes");
  for (const k of ["KeyZ", "KeyX", "ShiftLeft", "Enter", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"]) p.key(k, true);
  assertEqual(p.held(), 0xFF, "every button");
  p.key("ShiftLeft", false);
  assertEqual(p.held(), 0xFB, "Shift let go: Select");
  assertEqual(bit("Right", "nes"), 0x80, "Right is bit 7");
  assertEqual(heldNames(0x09, "nes"), "A Start", "names");
  assert(!p.key("KeyC", true), "C is nothing on the NES");
});

test("nes windows: registered for the nes mode, in its layout", () => {
  assertEqual(MODE_OF.nes, "nes", "the mode");
  assertEqual(PANELS["nes-ppu"].modes, ["nes"], "the PPU");
  assertEqual(PANELS["nes-apu"].modes, ["nes"], "the APU");
  const l = defaultLayout("nes");
  assertEqual(l.areas.center.tabs.map((t) => t.kind), ["nes-ppu"], "the PPU in the middle");
  assertEqual(l.areas.right.tabs.map((t) => t.kind), ["registers", "nes-apu", "pad"], "the CPU, the APU and the pad");
});

/** A session on examples/nes/<name>.s, with frames run at once. */
function nesSession(name) {
  const r = check("nes", readFileSync(join(root, `examples/nes/${name}.s`), "utf8"));
  const events = [];
  const s = createSession({
    Debugger: necro.Debugger, target: "nes", exe: r.bytes, listing: r.listing, desc: NES,
    emit: (e, v) => events.push([e, v]), frame: (fn) => fn(),
  });
  s.restart();
  return { r, s, events };
}

test("nes session: the starter program and the examples run, the pad is read from the state", () => {
  // the starter program app.js gives the nes target
  const app = readFileSync(join(root, "web/app.js"), "utf8");
  const starter = JSON.parse(/^ {2}"nes": ("(?:[^"\\]|\\.)*"),$/m.exec(app)[1]);
  const r = check("nes", starter);
  const d = necro.Debugger.load("nes", r.bytes, r.listing, {});
  assertEqual(JSON.parse(d.run(29781 * 3)).stop, null, "three frames without a stop");
  const st = JSON.parse(d.state());
  assertEqual(st.cpu.instr.text, "JMP $C005", "in its loop");
  assertEqual(NES.focusLine(st), st.cpu.instr.line, "its line");
  d.free();
  // the input example, with A pressed from the pad window while paused
  const { s } = nesSession("input");
  s.dbg.run(29781 * 5);
  s.refresh();
  assertEqual(s.padShown(s.state), 0, "nothing held");
  s.togglePad("A");
  assertEqual(s.padShown(s.state), 1, "A held from the cursor on");
  s.dbg.run(29781);
  s.refresh();
  assertEqual(NES.padOf(s.state), 1, "the machine has it");
  const sections = NES.cpuSections(s.state, null);
  assertEqual(sections.map((x) => x.title), ["6502", "Registers", "System"], "the CPU window");
  assert(sections[2].html.includes("pad 1: A"), "the pad shown: " + sections[2].html);
  s.close();
});

test("nes session: the PPU's memories decode into a frame, and the APU plays", () => {
  const { s } = nesSession("audio");
  // $4015 (SND_CHN) is written once, at init: an APU breakpoint set before it stops there
  s.setExtraBreakpoints(["apureg:15"], "nes-apu");
  const res = JSON.parse(s.dbg.run(29781 * 10));
  assert(/^APU register/.test(res.stop?.text ?? ""), "an APU breakpoint is taken: " + JSON.stringify(res.stop));
  assertEqual(NES.stopWindow(res.stop), "nes-apu", "in the APU's window");
  s.setExtraBreakpoints([], "nes-apu");
  s.dbg.run(29781 * 60);
  s.refresh();
  const st = s.state;
  const frame = frameRgba(s.dbg.memory(0, 256 * 240 * 2, "frame"));
  assert(frame.some((v, i) => i % 4 !== 3 && v !== frame[i % 4]), "the frame isn't one colour");
  const pal = s.dbg.memory(0x3F00, 32, "ppu");
  assertEqual(pal.length, 32, "palette RAM");
  assert(/^frame counter /.test(apuHtml(st.apu).replace(/^<pre[^>]*>/, "")), "the APU's header");
  s.selection = [0, st.cycle];
  const a = s.audio("view");
  assert(a.length > 0 && a.some((v) => v !== 0), "sound");
  assertEqual(s.sampling, { cycles: 40, rate: 44744 }, "at 44,744 Hz");
  s.close();
});

test("nes session: a run goes a frame at a time; the PSX and the Mega Drive keep RUN_CHUNK", () => {
  const r = check("nes", readFileSync(join(root, "examples/nes/audio.s"), "utf8"));
  const frames = [];
  const s = createSession({
    Debugger: necro.Debugger, target: "nes", exe: r.bytes, listing: r.listing, desc: NES, emit: () => {},
    frame: (fn) => frames.push(fn),
  });
  s.restart();
  frames.length = 0;
  s.run();
  frames.shift()();
  assertEqual(s.dbg.cycle(), 29_781, "one NTSC frame");
  assertEqual(s.eventsMax, 150_000, "the timeline's widest view, from the Rust side's description");
  s.stop();
  s.close();
  assertEqual([PSX.runChunk, MD.runChunk, RUN_CHUNK], [undefined, undefined, 500_000], "the others' run size");
});
