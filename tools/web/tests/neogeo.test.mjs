// The Neo Geo in the playground: what web/neogeo-view.js decodes from its memories, checked against programs
// run on the real WASM Debugger; its windows (web/panels/neogeo-*.js) on a stub page; the pads and the
// cabinet; the Debug menu's options; and what the tools know of it.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import * as view from "../../../web/neogeo-view.js";
import { createSession } from "../../../web/debugger.js";
import { portsOf, heldOf, padInput, bit } from "../../../web/pad.js";
import { memoryMap } from "../../../web/tools/common/memmap.js";
import { COLOR_FORMATS } from "../../../web/tools/image.js";
import { TILE_FORMATS } from "../../../web/tools/tiles.js";

const { NEOGEO } = view;
const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const dir = join(root, "tests", "vm", "neogeo");
const files = (names) => Object.fromEntries(names.map((n) => [n, /\.(s|inc)$/.test(n) ? readFileSync(join(dir, n), "utf8") : new Uint8Array(readFileSync(join(dir, n)))]));
/** A test program, assembled once. */
const programs = new Map();
function program(name, more = []) {
  if (programs.has(name)) return programs.get(name);
  const font = "../../../crates/necroassembler/src/platform/neogeo_font.bin";
  programs.set(name, check("neogeo", readFileSync(join(dir, name), "utf8"), files(["test.inc", "draw.inc", "digits.bmp", font, ...more])));
  return programs.get(name);
}
/** A session on `r`, its frames run by hand. */
function open(r, options = {}) {
  const queue = [], events = [];
  const s = createSession({ Debugger: necro.Debugger, target: "neogeo", exe: r.bytes, listing: r.listing, desc: NEOGEO,
    emit: (event, value) => events.push([event, value]), frame: (fn) => queue.push(fn), options });
  s.restart(options);
  if (!s.state) throw new Error(s.note.text);
  return { s, events, frames(n) { while (n-- && queue.length) queue.shift()(); } };
}
const FRAME = NEOGEO.runChunk;

test("neogeo: colours, as the machine's", () => {
  assertEqual(view.rgb(0x7FFF), [255, 255, 255], "white");
  assertEqual(view.rgb(0x8000), [0, 0, 0], "black");
  assertEqual(view.rgb(0x7FFF, true), [127, 127, 127], "darkened");
});

test("neogeo: the sprites of a program, their tiles, the frame and the fix map", () => {
  const { s } = open(program("sprites.s"));
  s.dbg.run(FRAME * 30);
  const st = JSON.parse(s.dbg.state()), vram = s.dbg.memory(0, 0x11000, "vram"), frame = s.dbg.memory(0, 384 * 264 * 4, "frame");
  const lo = s.dbg.memory(0, 0x10000, "lo"), crom = s.dbg.memory(0, 0x40000, "crom"), palette = s.dbg.memory(0, 0x4000, "palette");
  const list = view.spriteList(vram), of = (n) => list.find((sp) => sp.n === n);
  assertEqual([of(1).x, of(1).y, of(1).w, of(1).tiles, of(1).shrink], [16, 16, 16, 2, 255], "sprite 1");
  assertEqual(of(8).x, -8, "past the left edge");
  assertEqual(of(10).y, -8, "above the picture");
  assert(!of(12), "a sprite of no tiles isn't listed");
  // every sprite pixel of the frame is what the decoder makes of VRAM and the C ROM
  let seen = 0;
  for (let y = 0; y < view.HEIGHT; y++) {
    for (let x = 0; x < view.WIDTH; x++) {
      const p = view.framePixel(frame, x + view.LEFT, y + view.TOP);
      if (p.layer !== "sprite") continue;
      seen++;
      const sp = of(p.n), t = view.spriteAt(vram, lo, sp, y);
      const col = (x - sp.x) & 511, c = view.spriteNibble(crom, t.tile * 128, t.hflip ? 15 - col : col, t.row);
      const at = (t.palette * 16 + c) * 2;
      assertEqual(p.colour, (palette[at] << 8) | palette[at + 1], `(${x},${y}) sprite ${p.n}`);
    }
  }
  assert(seen > 1000, "sprites on the picture: " + seen);
  assert(view.lspcLines(st).some((l) => l.startsWith("mode $")), "the registers' lines");
});

test("neogeo: a chain is one outline", () => {
  const { s } = open(program("chain.s"));
  s.dbg.run(FRAME * 30);
  const list = view.spriteList(s.dbg.memory(0, 0x11000, "vram")), chains = view.chainsOf(list);
  const c = chains.find((k) => k.count > 1);
  assert(c, "a chain");
  const members = list.filter((sp) => sp.head === c.head);
  assertEqual([c.count, c.w], [members.length, members.reduce((w, sp) => w + sp.w, 0)], "its sprites and width");
  assert(members.slice(1).every((sp) => sp.chained && sp.y === members[0].y && sp.tiles === members[0].tiles), "all at the first one's place");
});

test("neogeo: the fix map draws what the frame shows", () => {
  const { s } = open(program("fix.s"));
  s.dbg.run(FRAME * 30);
  const st = JSON.parse(s.dbg.state()), frame = s.dbg.memory(0, 384 * 264 * 4, "frame");
  const out = new Uint8ClampedArray(320 * 256 * 4);
  view.fixMapRgba(s.dbg.memory(0, 0x11000, "vram"), s.dbg.memory(0, 0x20000, "srom"), s.dbg.memory(0, 0x4000, "palette"), view.bankBase(st), out);
  let seen = 0;
  for (let y = 0; y < 224; y++) {
    for (let x = 0; x < 320; x++) {
      const p = view.framePixel(frame, x + view.LEFT, y + view.TOP);
      if (p.layer !== "fix") continue;
      seen++;
      const o = ((y + 16) * 320 + x) * 4;
      assertEqual([...out.subarray(o, o + 3)], view.rgb(p.colour), `(${x},${y})`);
    }
  }
  assert(seen > 100, "fix pixels: " + seen);
});

test("neogeo: a run to a breakpoint and back", () => {
  const r = program("sprites.s"), h = open(r);
  const line = readFileSync(join(dir, "sprites.s"), "utf8").split("\n").findIndex((l) => /bsr\.w\s+shown/.test(l)) + 1;
  h.s.toggleBreakpoint(line);
  assertEqual(h.s.breakpoints.length, 1, "a breakpoint on the line");
  h.s.run();
  h.frames(60);
  assert(!h.s.running, "stopped");
  assertEqual(h.s.state.cpu.retired.line, line, "after the line");
  const at = h.s.state.cycle;
  h.s.seek(1000);
  assertEqual(h.s.state.cycle, 1000, "back");
  h.s.run();
  h.frames(60);
  assertEqual(h.s.state.cycle, at, "and there again");
});

test("neogeo: the options reach the machine", () => {
  const h = open(program("sprites.s"));
  assertEqual([h.s.state.options.model, h.s.state.options.region, h.s.state.audiorate], ["aes", "us", 55944], "the AES");
  h.s.restart({ model: "mvs", region: "japan", dips: 0x41 });
  assertEqual([h.s.state.options.model, h.s.state.options.region, h.s.state.options.dips, h.s.padKind], ["mvs", "japan", 0x41, "neogeomvs"], "the MVS");
  assertEqual(view.menuOptions({ model: "aes", dips: 3 }).dips, undefined, "no switches on the AES");
  const roms = { system_aes: 1, system_mvs: 2, lo: 3 };
  assertEqual(NEOGEO.options({ model: "mvs", roms, useRoms: true }).roms, { lo: 3, system: 2 }, "the model's system ROM");
  assertEqual(NEOGEO.options({ model: "mvs", roms, useRoms: false }).roms, undefined, "ours when off");
});

test("neogeo: the pads' ports, and a coin on the timeline", () => {
  const held = bit("A", "neogeo") | bit("Select", "neogeo");
  assertEqual(portsOf(held, 0x101, "neogeo"), [[0, 0x210], [1, 0x101]], "two pads");
  assertEqual(heldOf({ pads: [5, 6] }, "neogeo", 2), 6, "read back");
  const p = padInput("neogeomvs");
  p.key("KeyV", true);
  p.key("KeyP", true);
  assertEqual([p.held(), p.held2()], [0x80, 0x100], "D, and pad 2's Start");
  const h = open(program("mvs_io.s"), { model: "mvs" });
  h.s.dbg.run(FRAME * 10);
  h.s.setInput(2, 1, "coin");
  h.s.stepCycle(10);
  h.frames(1);
  assertEqual(NEOGEO.switchesOf(h.s.state), 1, "the coin is in");
  const at = h.s.state.cycle;
  h.s.seek(at - 20);
  assertEqual(NEOGEO.switchesOf(h.s.state), 0, "not yet");
  h.s.seek(at);
  assertEqual(NEOGEO.switchesOf(h.s.state), 1, "replayed");
});

test("neogeo: a memory card from a file, and back", () => {
  const h = open(program("sprites.s")), bytes = Uint8Array.from({ length: 2048 }, (_, i) => (i * 7) & 255);
  h.s.setInputs(view.cardInputs(bytes), "a card is in");
  assertEqual(h.s.inputShown(view.CARD_PORT, h.s.state, 0), 1, "shown at once");
  h.s.stepCycle(1);
  h.frames(1);
  assert(h.s.state.card.inserted, "in");
  assertEqual(h.s.dbg.memory(0, 2048, "card"), bytes, "its bytes");
  h.s.seek(0);
  assert(!h.s.state.card.inserted, "out before");
});

test("neogeo: the system's lines and variables", () => {
  const h = open(program("sprites.s"), { model: "mvs", dips: 0x40 });
  h.s.dbg.run(FRAME * 20);
  const s = JSON.parse(h.s.dbg.state()), lines = view.systemLines(s).join("\n");
  for (const want of ["MVS", "7 free play", "watchdog", "clock 90-", "SWPROM"]) assert(lines.includes(want), "says " + want + "\n" + lines);
  assert(/in 1,6[12]\d,\d{3} cycles/.test(lines) || /in 1.6[12]\d.\d{3} cycles/.test(lines), "the watchdog's time left, just fed");
  const rows = view.variableRows(h.s.dbg.memory(0, 0x10000, "ram"));
  assert(/BIOS_MVS_FLAG<\/td><td class="t-dim">\$10FD82<\/td><td>\$80<\/td><td>MVS/.test(rows), "the MVS flag");
  // the addresses are the assembler's
  const symbols = Object.fromEntries(necro.symbols("neogeo"));
  for (const [name, addr] of view.VARIABLES) assertEqual(symbols[name], addr, name);
});

test("neogeo: a stop opens its window", () => {
  const of = (text) => NEOGEO.stopWindow({ text });
  assertEqual(["Z80 breakpoint at $0100", "the Z80 read $F800", "command $03 to the Z80"].map(of), Array(3).fill("neogeo-z80"), "Z80");
  assertEqual(["FM 1 key on 1 2", "ADPCM-B ended", "YM2610 register $28 of A written"].map(of), Array(3).fill("neogeo-sound"), "sound");
  assertEqual(["VRAM $7000 written", "VRAM: a read 8 clocks after", "97 sprites on picture line 3: 1 dropped", "the timer reached zero"].map(of), Array(4).fill("neogeo-lspc"), "video");
  assertEqual(["REG_SHADOW written", "P ROM bank 2 at $200000", "system call SYSTEM_IO"].map(of), Array(3).fill("neogeo-system"), "system");
  assertEqual(of("breakpoint at 000400"), null, "the 68000's: none");
});

test("neogeo: every breakpoint the menus offer is one", () => {
  const { s } = open(program("sprites.s"));
  const menus = [NEOGEO.breakMenu, NEOGEO.videoBreakMenu, NEOGEO.soundBreakMenu, NEOGEO.systemBreakMenu].flat();
  for (const m of menus) for (const [a] of m.args ?? [["", ""]]) s.dbg.set_breakpoints([a ? `${m.id}:${a}` : m.id]);
});

test("neogeo: every event kind the machine makes can be searched for", () => {
  const known = new Set(NEOGEO.kinds.map(([k]) => k)), made = new Set();
  for (const [name, more] of [["sprites.s", []], ["mix.s", ["mix_sound.s", "sound.inc", "driver.inc", "tone_a.wav", "tone_b.wav"]]]) {
    const { s } = open(program(name, more), { model: "mvs" });
    s.dbg.run(FRAME * 12);
    for (const at of [0, FRAME * 4, FRAME * 11]) {
      const e = JSON.parse(s.dbg.events(at, at + 400_000, s.lanes, 2000));
      for (const p of [...e.points, ...e.runs]) made.add(p.kind);
    }
  }
  assert(made.size > 8, "kinds seen: " + [...made]);
  // "many" is runs merged; the slots, the line and a busy chip are shown, not searched
  const shown = new Set(["many", "busy", "pending", "sync", "hblank", "picture", "border", "blank", "tas"]);
  const missing = [...made].filter((k) => k && !known.has(k) && !shown.has(k));
  assertEqual(missing, [], "kinds not offered");
});

test("neogeo tools: colours, fix tiles and the cartridge's map", () => {
  const f = COLOR_FORMATS.neogeo16;
  for (const v of [0x0000, 0x7FFF, 0x8000, 0x4F00, 0x1234, 0xA5C3]) {
    assertEqual(f.decode(v), view.rgb(v), "as the machine: " + v.toString(16));
    assertEqual(f.decode(f.encode(f.decode(v))), f.decode(v), "there and back: " + v.toString(16));
  }
  const px = Uint8Array.from({ length: 64 }, (_, i) => (i * 7) & 15), tile = TILE_FORMATS.neofix.encode(px);
  assertEqual(TILE_FORMATS.neofix.decode(tile), px, "a fix tile there and back");
  for (let i = 0; i < 64; i++) assertEqual(view.fixNibble(tile, 0, i & 7, i >> 3), px[i], "as the machine reads it");
  const source = "    nop\n    .crom\nart:\n    dc.b 1,2\n    .vrom\nhit:\n    dc.b 4\n", map = memoryMap(check("neogeo", source), { "main.s": source }, "neogeo");
  assertEqual(map.segments.map((sg) => [map.spaces[sg.space].name, sg.size]), [["P ROM", 2], ["V ROM", 1], ["C ROM", 2]], "a segment a ROM");
  assertEqual(map.labels.map((l) => [l.name, map.spaces[l.space].name]), [["hit", "V ROM"], ["art", "C ROM"]], "labels in theirs");
  const main = "start:\n    nop\n    .mrom\n    .z80 \"z.s\"\n", z = "    di\nplay:\n    ret\n";
  const both = memoryMap(check("neogeo", main, { "z.s": z }), { "main.s": main, "z.s": z }, "neogeo");
  assertEqual(both.labels.map((l) => [l.name, both.spaces[l.space].name]), [["start", "P ROM"], ["play", "M ROM"]], "the Z80 file's in the M ROM");
});

test("neogeo: only the P ROM's lines are the 68000's, and the Z80's stay", () => {
  const main = "    nop\nfar: nop\n    .vrom\n    .fill $100010,1\nhit:\n    dc.b 1\n    .mrom\n    .z80 \"z.s\"\n";
  const src = "    dcb.l 64,0\n    .cartridge 0\n" + main, r = check("neogeo", src, { "z.s": "    di\n    ret\n" });
  const lines = necro.Debugger.listing("neogeo", r.bytes, r.listing).filter((e) => e.length > 0);
  const at = (cpu, file) => lines.filter((e) => (e.cpu ?? "") === cpu && e.file === file).map((e) => e.line);
  assert(at("", "main.s").includes(4), "the code's");
  assert(!at("", "main.s").some((l) => l >= 6), "not the samples'");
  assertEqual(at("z80", "z.s"), [1, 2], "the Z80's");
});
