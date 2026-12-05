import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { allTools, packWords } from "../../../web/tools/core.js";
import {
  convertVdp2, vdp2Source, vdp2Files, bitmapBytes, bitmapRegisters, cellData, cellRegisters, renderCells, cramBytes,
  solve, validate, registers, slotsFromRegisters, cgWindow, cgReads, demoCycleConfig, explainCycles, cycleSource,
  newCommand, commandWords, commandTable, vdp1Source, gouraudWords, rgb15,
  newSlot, slotWords, slotFromWords, pitchFor, slotRate, envelopeAt, renderSlot, soundRamBytes, slotSource,
  ipSource, ipProblems,
} from "../../../web/tools/saturn.js";

const img = (w, h, fn) => {
  const data = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) data.set(fn(x, y), (y * w + x) * 4);
  return { width: w, height: h, data };
};
const words = (bytes) => Array.from({ length: bytes.length / 2 }, (_, i) => (bytes[i * 2] << 8) | bytes[i * 2 + 1]);
const pairs = (regs) => regs.flatMap(([, v]) => v);

test("saturn: tools register", () => {
  const ids = allTools().map((t) => t.id);
  for (const id of ["sat-vdp2", "sat-cycles", "sat-vdp1", "sat-scsp", "sat-ipbin"]) assert(ids.includes(id), `${id} missing`);
});

test("saturn: the cycle calculator reproduces the logo demo", () => {
  const r = solve(demoCycleConfig());
  assert(r.ok, r.errors.join("; "));
  assertEqual([r.regs.CYCA0L, r.regs.CYCA0U, r.regs.CYCB0L, r.regs.CYCB0U, r.regs.CYCA1L, r.regs.CYCB1L], [0x44FF, 0xFFFF, 0x55FF, 0xFFFF, 0xFFFF, 0xFFFF], "demo registers");
  // and the demo's registers check out
  assertEqual(validate(demoCycleConfig(), slotsFromRegisters({ CYCA0L: 0x44FF, CYCA0U: 0xFFFF, CYCB0L: 0x55FF, CYCB0U: 0xFFFF })), [], "demo values valid");
  const src = cycleSource("saturn", demoCycleConfig(), r);
  const a = check("saturn", "start: bra start\nnop\n" + src);
  assert(contains(a.bytes, [0x25, 0xF8, 0x00, 0x10, 0, 0, 0x44, 0xFF]), "CYCA0L pair");
  assert(explainCycles(demoCycleConfig(), r).includes("N0CG"), "explanation");
});

test("saturn: cycle pattern rules", () => {
  // table 3.4
  assertEqual(cgWindow(0), [0, 1, 2, 4, 5, 6, 7], "PN T0");
  assertEqual(cgWindow(5), [1, 2, 3], "PN T5");
  assertEqual(cgWindow(2, true, 1), [0, 2, 3], "hi-res T2 1x1");
  assertEqual(cgWindow(2, true, 2), [2, 3], "hi-res T2 2x2");
  // table 3.3
  assertEqual([cgReads(16), cgReads(256), cgReads(2048), cgReads(32768), cgReads(16777216), cgReads(16, 4), cgReads(256, 2), cgReads(256, 4)], [1, 2, 4, 4, 8, 4, 4, null], "reads");
  const off = { on: false };
  // the manual's example (figure 3.8) validates, with its own values
  const ex = { hires: false, splitA: true, splitB: true, cpuA: true, layers: [
    { on: true, colors: 256, reduction: 2, pnBank: "A0", cgBanks: ["B0", "B1"] },
    { on: true, colors: 256, vcs: true, pnBank: ["A0", "A1"], cgBanks: ["B0", "B1"], vcsBank: "A0" }, off,
    { on: true, colors: 16, pnBank: "A1", cgBanks: ["A1", "B0"] }] };
  const manual = { A0: [0xD, 0, 1, 0, 0xF, 0xE, 0xE, 0xF], A1: [3, 0xF, 1, 0xF, 0xF, 0xE, 0xE, 7], B0: [4, 4, 5, 5, 0xF, 4, 4, 7], B1: [4, 4, 5, 5, 0xF, 4, 4, 0xF] };
  assertEqual(validate(ex, manual), [], "manual example");
  const r = solve(ex);
  assert(r.ok, "solver handles the manual's example: " + r.errors.join("; "));
  assertEqual(validate(ex, r.slots), [], "solver output valid");
  // a broken pattern is caught: NBG0 cells, PN at T6, CG at T0 is outside T2-T3
  const cells = { hires: false, splitA: false, splitB: false, layers: [{ on: true, colors: 16, pnBank: "A0", cgBanks: ["B0"] }, off, off, off] };
  const bad = { A0: [0xF, 0xF, 0xF, 0xF, 0xF, 0xF, 0, 0xF], A1: new Array(8).fill(15), B0: [4, 15, 15, 15, 15, 15, 15, 15], B1: new Array(8).fill(15) };
  assert(validate(cells, bad).some((p) => p.includes("outside the window")), "window violation");
  // too many reads for one bank
  const full = { hires: false, splitA: false, splitB: false, layers: [{ on: true, bitmap: true, colors: 16777216, cgBanks: ["A0"] }, off, off, off] };
  assert(solve(full).ok, "16M colours: 8 reads fill bank A");
  const two = { hires: false, splitA: false, splitB: false, layers: [{ on: true, bitmap: true, colors: 32768, cgBanks: ["A0"] }, { on: true, bitmap: true, colors: 32768, cgBanks: ["A0"] }, off, off] };
  assert(solve(two).ok, "two RGB bitmaps fill bank A");
  const over = { hires: false, splitA: false, splitB: false, layers: [{ on: true, bitmap: true, colors: 256, cgBanks: ["A0"] }, { on: true, bitmap: true, colors: 32768, cgBanks: ["A0"] }, { on: true, colors: 256, pnBank: "A0", cgBanks: ["A0"] }, off] };
  const ro = solve(over);
  assert(!ro.ok && ro.errors.some((e) => e.includes("only 8 slots")), "nine reads do not fit one bank");
  // four 16-colour cell layers in two banks
  const four = { hires: false, splitA: false, splitB: false, cpuA: true, layers: [0, 1, 2, 3].map((k) => ({ on: true, colors: 16, pnBank: "A0", cgBanks: ["B0"], charSize: 1 })) };
  const r4 = solve(four);
  assert(r4.ok, "four layers: " + r4.errors.join("; "));
  assertEqual(validate(four, r4.slots), [], "four layers valid");
  assertEqual(slotsFromRegisters(registers(r4.slots)), r4.slots, "register round trip");
  // four 256-colour cell layers: every slot of B0 and B1 is a character read (needs the right PN order)
  const C = (cg) => ({ on: true, colors: 256, pnBank: "A0", cgBanks: cg, charSize: 1 });
  const tight = { hires: false, splitA: true, splitB: true, layers: [C(["B0", "B1", "A1"]), C(["B0", "B1", "A1"]), C(["B0", "B1"]), C(["B0", "B1"])] };
  const t0 = Date.now(), rt = solve(tight);
  assert(rt.ok, "tight: " + rt.errors.join("; "));
  assertEqual(validate(tight, rt.slots), [], "tight valid");
  assert(Date.now() - t0 < 2000, "tight search is quick");
});

test("saturn: VDP2 bitmap", () => {
  const im = img(16, 4, (x, y) => [x * 16, y * 60, 128, 255]);
  const st = { mode: "bitmap", layer: 1, colors: 256, size: "1024x256", address: 0x40000, palette: 1, craMode: 0, transparent: false };
  const conv = convertVdp2(im, st);
  assertEqual(conv.errors, [], "no errors");
  assertEqual(conv.data.length, 1024 * 256, "bitmap size");
  assertEqual(conv.banks, ["B0", "B1"], "banks");
  const regs = Object.fromEntries(conv.regs.map(([r, v]) => [r, v]));
  assertEqual(regs.CHCTLA, 0x1A00, "CHCTLA as the demo's NBG1");
  assertEqual(regs.MPOFN, 0x0020, "MPOFN as the demo's NBG1");
  assertEqual(regs.BMPNA, 0x0100, "BMPNA");
  assertEqual(bitmapRegisters({ layer: 0, colors: 256, size: "512x256", address: 0 }).find((r) => r[0] === "CHCTLA")[1], 0x0012, "CHCTLA as the demo's NBG0");
  const f = vdp2Files(st, conv, "pic");
  const src = vdp2Source("saturn", st, conv, "pic");
  const a = check("saturn", "start: bra start\nnop\n" + src, f.files);
  assert(contains(a.bytes, Array.from(conv.data.slice(0, 64))), "bitmap lands");
  assert(contains(a.bytes, Array.from(conv.cram.slice(0, 32))), "colours land");
  assert(contains(a.bytes, [0x25, 0xF8, 0x00, 0x28, 0, 0, 0x1A, 0x00]), "CHCTLA pair");
  // 4bpp packing, high nibble first; RGB with bit 15 on opaque dots
  const b4 = bitmapBytes({ width: 2, height: 1, indices: [1, 2], colors: 16, size: "512x256" });
  assertEqual(b4[0], 0x12, "4bpp");
  const rgb = bitmapBytes({ width: 2, height: 1, rgba: [255, 0, 0, 255, 0, 0, 0, 0], colors: 32768, size: "512x256" });
  assertEqual(words(rgb.slice(0, 4)), [0x801F, 0x0000], "RGB dots");
  assertEqual(words(cramBytes([[255, 0, 0], [0, 0, 255]], 0)), [0x001F, 0x7C00], "colour RAM mode 0");
  assertEqual(Array.from(cramBytes([[1, 2, 3]], 2)), [0, 3, 2, 1], "colour RAM mode 2: 0x00BBGGRR");
});

test("saturn: VDP2 cells and pattern names", () => {
  // a 32x16 image of 4 distinct 8x8 tiles, one repeated flipped
  const tile = (x, y) => ((x >> 3) === 1 ? ((7 - (x & 7)) + (y & 7)) & 3 : (x >> 3) === 0 ? ((x & 7) + (y & 7)) & 3 : ((x * y) & 3) + 4) + 1;
  const indices = new Uint8Array(32 * 16);
  for (let y = 0; y < 16; y++) for (let x = 0; x < 32; x++) indices[y * 32 + x] = tile(x, y);
  const base = { width: 32, height: 16, indices, colors: 16, charSize: 1, plane: "1x1", palette: 5, flips: true };
  // two-word names
  const c2 = cellData({ ...base, pnWords: 2, cnsm: 0, charAddr: 0x1000 });
  assertEqual(c2.errors, [], "no errors");
  assert(c2.charCount < 1 + 8, "flipped tile reused");
  const w = words(c2.map.slice(0, 8));
  assertEqual(w[0] & 127, 5, "palette in word 0");
  assertEqual(w[1], 0x1000 / 32 + 1, "character number = address / 32");
  assertEqual(w[2] & 0x4000, 0x4000, "second cell flipped horizontally");
  assertEqual(c2.map.length, 64 * 64 * 4, "a page of two-word names");
  // one-word, CNSM 0, characters above 0x8000 bytes: supplement bits 14-10
  const c1 = cellData({ ...base, pnWords: 1, cnsm: 0, charAddr: 0x8000 });
  assertEqual(c1.errors, [], "shared supplement");
  assertEqual(c1.supplement, (0x8000 / 32) >> 10, "supplement");
  assertEqual(c1.pncn & 0x8000, 0x8000, "PNB: one word");
  assertEqual((c1.pncn >> 5) & 7, 0, "supplementary palette bits 6-4 of palette 5");
  const p0 = words(c1.map.slice(0, 2))[0];
  assertEqual(p0 >> 12, 5, "palette bits 3-0");
  assertEqual(p0 & 0x3FF, (0x8000 / 32 + 1) & 0x3FF, "character number bits 9-0");
  // the preview decodes the names back to the image
  const pal = Array.from({ length: 16 }, (_, i) => [i * 16, 0, 0]);
  const r = renderCells({ ...c1, charSize: 1, colors: 16, pnWords: 1, cnsm: 0, charAddr: 0x8000 }, pal);
  for (const [x, y] of [[0, 0], [9, 3], [20, 7], [31, 15]]) assertEqual(r.data[(y * r.width + x) * 4], indices[y * 32 + x] * 16, `pixel ${x},${y}`);
  // 2x2 characters, 256 colours, CNSM 1
  const c3 = cellData({ ...base, colors: 256, charSize: 2, pnWords: 1, cnsm: 1, charAddr: 0x20000, palette: 2 });
  assertEqual(c3.errors, [], "2x2 errors");
  const r3 = renderCells({ ...c3, charSize: 2, colors: 256, pnWords: 1, cnsm: 1, charAddr: 0x20000 }, Array.from({ length: 256 }, (_, i) => [i, 0, 0]));
  for (const [x, y] of [[0, 0], [9, 3], [20, 7], [31, 15]]) assertEqual(r3.data[(y * r3.width + x) * 4], indices[y * 32 + x], `2x2 pixel ${x},${y}`);
  assertEqual(words(c3.map.slice(0, 2))[0] >> 12, 2, "256-colour palette bits 6-4");
  // registers
  const regs = Object.fromEntries(cellRegisters({ layer: 2, colors: 16, charSize: 1, pnWords: 1, cnsm: 0, plane: "2x1", mapAddr: 0x44000, pncn: c1.pncn }).map(([r, v]) => [r, v]));
  assertEqual(regs.PLSZ, 1 << 4, "PLSZ NBG2 2x1");
  assertEqual(regs.MPABN2, (0x22 & 63) | ((0x22 & 63) << 8), "plane page number");
  assertEqual(regs.MPOFN, 0, "map offset");
  assertEqual(regs.CHCTLB, 0, "CHCTLB 16 colours 1x1");
  // the whole conversion assembles
  const im = img(32, 16, (x, y) => [tile(x, y) * 30, 50, 90, 255]);
  const st = { mode: "cells", layer: 0, colors: 16, charSize: 1, pnWords: 2, cnsm: 0, plane: "1x1", charAddr: 0, mapAddr: 0x40000, palette: 0, craMode: 1, flips: true, transparent: true };
  const conv = convertVdp2(im, st);
  assertEqual(conv.errors, [], "conversion");
  const f = vdp2Files(st, conv, "bg");
  const a = check("saturn", "start: bra start\nnop\n" + vdp2Source("saturn", st, conv, "bg"), f.files);
  assert(contains(a.bytes, Array.from(conv.chars)), "characters land");
  assert(contains(a.bytes, Array.from(conv.map.slice(0, 256))), "map lands");
});

test("saturn: VDP1 commands", () => {
  const p = { ...newCommand("polygon"), color: [255, 0, 0], ccalc: 4, pts: { A: [10, 20], B: [100, 20], C: [100, -5], D: [10, 90] } };
  const w = commandWords(p, 0x100);
  assertEqual(w[0], 0x0004, "CMDCTRL polygon");
  assertEqual(w[2], 0x0004, "CMDPMOD gouraud");
  assertEqual(w[3], 0x801F, "CMDCOLR RGB red");
  assertEqual(w.slice(6, 14), [10, 20, 100, 20, 100, 0xFFFB, 10, 90], "vertices");
  assertEqual(w[14], 0x20, "CMDGRDA");
  const s = { ...newCommand("normal"), colorMode: 4, bank: 0x100, srcAddr: 0x2000, width: 32, height: 24, flipH: true, ecd: false, spd: true };
  const ws = commandWords(s);
  assertEqual(ws[0], 0x0010, "normal sprite, flipped H");
  assertEqual(ws[2], (4 << 3) | 0x80 | 0x40, "CMDPMOD: 256-colour bank, ECD off, SPD");
  assertEqual([ws[3], ws[4], ws[5]], [0x100, 0x400, (4 << 8) | 24], "colour, source, size");
  const z = { ...newCommand("scaled"), zp: 10, pts: { A: [160, 112], B: [64, 48], C: [0, 0], D: [0, 0] } };
  assertEqual(commandWords(z)[0], 0x0A01, "scaled sprite, zoom point centre");
  assertEqual(commandWords(z).slice(6, 10), [160, 112, 64, 48], "zoom point and size");
  assertEqual(commandWords({ kind: "end" })[0], 0x8000, "end");
  assertEqual(commandWords(newCommand("sysclip")).slice(10, 12), [319, 223], "system clipping");
  const t = commandTable([newCommand("sysclip"), p]);
  assertEqual(t.words.length, 3 * 16 + 4, "three commands and a gouraud table");
  assertEqual(t.gouraudAt[1], 3 * 32, "gouraud table after the list");
  assertEqual(t.words[16 + 14], (3 * 32) >> 3, "CMDGRDA points at it");
  assertEqual(gouraudWords([[31, 16, 0]]), [(0 << 10) | (16 << 5) | 31], "gouraud entry");
  const src = vdp1Source("saturn", [newCommand("sysclip"), newCommand("local"), p, s]);
  const a = check("saturn", "start: bra start\nnop\n" + src);
  assert(contains(a.bytes, packWords(commandTable([newCommand("sysclip"), newCommand("local"), p, s]).words, 2, true)), "table lands");
  assertEqual(rgb15([0, 0, 255]), 0xFC00, "rgb15");
});

test("saturn: SCSP slots", () => {
  // the demo's bass: LOOP, saw at 0, LEA 64, AR 31, KRS off, RR 22, DISDL 7
  const s = { ...newSlot(), lpctl: 1, sa: 0, lsa: 0, lea: 64, ar: 31, krs: 15, rr: 22, tl: 0x18, disdl: 7 };
  assertEqual(slotWords(s), [0x0020, 0, 0, 64, 0x001F, 0x3C00 | 22, 0x18, 0, 0, 0, 0, 0xE000], "the demo's bass words");
  const lead = { ...s, sa: 0x100, tl: 8, plfows: 2, plfos: 2, lfof: 0x12, dipan: 0x16 };
  const lw = slotWords(lead);
  assertEqual([lw[1], lw[9], lw[11]], [0x100, 0x4A40, 0xE000 | 0x1600], "the demo's lead: SA, LFO, pan");
  assertEqual(slotFromWords(lw).plfos, 2, "words round trip");
  // OCT/FNS: the demo's table for a 64-sample waveform, note 0 and note 69
  const f = (n) => 64 * 440 * Math.pow(2, (n - 69) / 12);
  assertEqual(pitchFor(f(0), 0, 0).word, 0x4A13, "note 0");
  assertEqual(pitchFor(f(12), 12, 12).word, 0x5213, "note 12");
  assertEqual(pitchFor(f(69), 69, 69).word, ({ oct: 0, ...pitchFor(f(69), 69, 69) }).word, "note 69");
  assertEqual(pitchFor(44100, 60, 60).word, 0, "native rate: OCT 0, FNS 0");
  assert(Math.abs(slotRate({ oct: 15, fns: 512 }) - 44100 * 0.5 * 1.5) < 1e-6, "rate with negative OCT");
  // envelope: instant attack reaches 0 attenuation, release goes to silence
  assertEqual(envelopeAt(s, 0.01), 0, "attack done");
  assert(envelopeAt(s, 10, 0.5) >= 1023, "released");
  const pcm = Float32Array.from({ length: 64 }, (_, i) => -0.5 + i / 64);
  const out = renderSlot({ ...s, oct: 0, fns: 0 }, pcm, 0.2, 0.1);
  assert(out.some((v) => Math.abs(v) > 0.1), "sound rendered");
  assertEqual(Array.from(soundRamBytes([0.5, -0.5], 16)), [0x40, 0x00, 0xC0, 0x01], "16-bit big-endian");
  assertEqual(Array.from(soundRamBytes([0.5, -1], 8)), [64, 0x81], "8-bit signed");
  const bytes = soundRamBytes(pcm, 16);
  const src = slotSource("saturn", s, { label: "bass", n: 3, sample: bytes, sampleFile: "bass.pcm" });
  const a = check("saturn", "start: bra start\nnop\n" + src, { "bass.pcm": bytes });
  assert(contains(a.bytes, packWords(slotWords(s), 2, true)), "slot words land");
  assert(contains(a.bytes, Array.from(bytes)), "sample lands");
  check("saturn", "start: bra start\nnop\n" + slotSource("saturn", s, { label: "v" }));
});

test("saturn: IP.BIN header", () => {
  const f = { title: "NECRO TEST", product: "NECRO-0042", version: "V1.002", date: "20261205", area: "JUE", stack: "06100000", slaveStack: "06080000" };
  assertEqual(ipProblems(f), [], "valid");
  const a = check("saturn", ipSource("saturn", f) + "start: bra start\nnop\n");
  const b = a.bytes;
  const str = (o, n) => String.fromCharCode(...b.slice(o, o + n));
  assertEqual(str(0x60, 10), "NECRO TEST", "title");
  assertEqual(str(0x20, 10), "NECRO-0042", "product");
  assertEqual(str(0x2A, 6), "V1.002", "version");
  assertEqual(str(0x30, 8), "20261205", "date");
  assertEqual(str(0x40, 3), "JUE", "area");
  assertEqual(Array.from(b.slice(0xE8, 0xF0)), [0x06, 0x10, 0, 0, 0x06, 0x08, 0, 0], "stacks");
  assert(ipProblems({ ...f, version: "1.0", date: "2026", area: "XZ" }).length === 3, "problems found");
});
