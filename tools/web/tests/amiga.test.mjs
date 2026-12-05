// Tests for the Amiga tools (web/tools/amiga.js and web/tools/amiga/*).
import { test, check, assemble, assertEqual, assert, contains } from "../harness.mjs";
import { allTools, toolsFor, packWords } from "../../../web/tools/core.js";
import { parseIFF, parseILBM, writeILBM, packByteRun1, unpackByteRun1, parse8SVX, write8SVX, fibDecode, fibEncode, CAMG } from "../../../web/tools/amiga/iff.js";
import { toBitplanes, fromBitplanes, renderPixels, encodeHAM6, convertImage, displaySetup, halfBright, ehbPalette } from "../../../web/tools/amiga/gfx.js";
import { parseMoves, copperProgram, copperSource, copperWords, addGradient, gradient, simulateCopper } from "../../../web/tools/amiga/copper.js";
import { bltcon, blitRect, blitLine, blitterSource, mintermExpr, MINTERMS } from "../../../web/tools/amiga/blitter.js";
import { toPaula, periodFor, sampleSource, periodTableSource, PT_PERIODS, previewSamples } from "../../../web/tools/amiga/paula.js";
import { parseMOD, renderMOD, buildMOD, modSource, patternText } from "../../../web/tools/amiga/mod.js";
import { parseHunks, longAt } from "../../../web/tools/amiga/hunks.js";
import { regOffset, regRef } from "../../../web/tools/amiga/regs.js";
import { pictureSource, paletteSource } from "../../../web/tools/amiga.js";

// --------------------------------------------------------------------------- registration

test("amiga: tools register", () => {
  const ids = toolsFor("amiga").map((t) => t.id);
  for (const id of ["amiga-ilbm", "amiga-copper", "amiga-blitter", "amiga-sample", "amiga-mod", "amiga-hunks"]) assert(ids.includes(id), `${id} missing`);
  for (const t of allTools().filter((t) => t.id.startsWith("amiga-"))) assert(typeof t.open === "function" && t.group && t.name, `${t.id} incomplete`);
});

// ----------------------------------------------------------------------------- IFF ILBM

test("amiga: ByteRun1 packs and unpacks", () => {
  const rows = [
    Uint8Array.from([1, 1, 1, 1, 2, 3, 4, 4, 4, 5]),
    new Uint8Array(200),
    Uint8Array.from({ length: 300 }, (_, i) => (i * 37) & 255),
    Uint8Array.from([7]),
  ];
  for (const r of rows) assertEqual(unpackByteRun1(packByteRun1(r), r.length).out, r, "round trip");
  assertEqual(Array.from(packByteRun1(Uint8Array.from([1, 1, 1, 1, 2, 3]))), [0xFD, 1, 1, 2, 3], "run then literals");
  assertEqual(Array.from(unpackByteRun1(Uint8Array.from([0x80, 0xFE, 9, 1, 5, 6]), 5).out), [9, 9, 9, 5, 6], "nop, run, literal");
});

test("amiga: ILBM write and read back, compressed and not, with HAM and EHB modes", () => {
  const w = 37, h = 5;
  const indices = Uint8Array.from({ length: w * h }, (_, i) => (i * 7) % 32);
  const palette = Array.from({ length: 32 }, (_, i) => [i * 8, 255 - i * 8, (i * 50) & 255].map((v) => (v >> 4) * 17));
  for (const compress of [true, false]) {
    const f = writeILBM({ width: w, height: h, depth: 5, palette, indices, compress });
    const p = parseILBM(f);
    assertEqual([p.width, p.height, p.depth, p.compression], [w, h, 5, compress ? 1 : 0], "header");
    assertEqual(p.indices, indices, "pixels");
    assertEqual(p.palette.slice(0, 32), palette, "palette");
    assertEqual(p.mode, "normal", "mode");
  }
  const ham = writeILBM({ width: 16, height: 1, depth: 6, palette, indices: new Uint8Array(16).fill(0x3F), camg: CAMG.HAM });
  const ph = parseILBM(ham);
  assertEqual([ph.mode, ph.palette.length], ["ham", 16], "HAM CMAP has 16 colours");
  assertEqual(parseILBM(writeILBM({ width: 8, height: 1, depth: 6, palette, indices: new Uint8Array(8), camg: CAMG.EHB })).mode, "ehb", "EHB");
  // a mask plane (masking 1)
  const mask = Uint8Array.from({ length: w * h }, (_, i) => i & 1);
  const pm = parseILBM(writeILBM({ width: w, height: h, depth: 5, palette, indices, mask }));
  assertEqual([pm.masking, Array.from(pm.mask)], [1, Array.from(mask)], "mask plane");
  assertEqual(pm.indices, indices, "pixels with a mask");
});

test("amiga: ILBM BODY layout matches the spec byte for byte", () => {
  // 16x1, 2 planes, pixel 0 = colour 1, pixel 1 = colour 2, pixel 15 = colour 3
  const idx = new Uint8Array(16); idx[0] = 1; idx[1] = 2; idx[15] = 3;
  const f = writeILBM({ width: 16, height: 1, depth: 2, palette: [[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]], indices: idx, compress: false });
  const { chunks } = parseIFF(f);
  const body = chunks.find((c) => c.id === "BODY").data;
  assertEqual(Array.from(body), [0x80, 0x01, 0x40, 0x01], "plane 1 row, plane 2 row");
  const bmhd = chunks.find((c) => c.id === "BMHD").data;
  assertEqual(Array.from(bmhd.subarray(0, 11)), [0, 16, 0, 1, 0, 0, 0, 0, 2, 0, 0], "BMHD");
  // old 4-bit CMAPs ($F0) are stretched to $FF
  const old = parseILBM(writeILBM({ width: 16, height: 1, depth: 1, palette: [[240, 0, 0], [0, 240, 16 * 5]], indices: idx.map((v) => v & 1) }));
  assertEqual(old.palette, [[255, 0, 0], [0, 255, 85]], "4-bit CMAP");
});

test("amiga: bitplanes interleaved and back to back", () => {
  const w = 20, h = 3, depth = 3;
  const idx = Uint8Array.from({ length: w * h }, (_, i) => i % 8);
  for (const layout of ["interleaved", "planes"]) assertEqual(fromBitplanes(toBitplanes(idx, w, h, depth, layout), w, h, depth, layout), idx, layout);
  const one = new Uint8Array(32); one[0] = 3; one[16] = 1;   // 16x2, 2 planes
  assertEqual(Array.from(toBitplanes(one, 16, 2, 2, "interleaved")), [0x80, 0, 0x80, 0, 0x80, 0, 0, 0], "interleaved: row 0 p1, row 0 p2, row 1 p1, row 1 p2");
  assertEqual(Array.from(toBitplanes(one, 16, 2, 2, "planes")), [0x80, 0, 0x80, 0, 0x80, 0, 0, 0], "planes: p1 r0, p1 r1, p2 r0, p2 r1");
  const two = new Uint8Array(32); two[0] = 2;
  assertEqual(Array.from(toBitplanes(two, 16, 2, 2, "planes")), [0, 0, 0, 0, 0x80, 0, 0, 0], "plane 2 after plane 1");
  assertEqual(Array.from(toBitplanes(two, 16, 2, 2, "interleaved")), [0, 0, 0x80, 0, 0, 0, 0, 0], "plane 2 in row 0");
});

test("amiga: EHB and HAM6 rendering and encoding", () => {
  assertEqual(halfBright([255, 136, 17]), [119, 68, 0], "half-bright halves 4-bit components ($F81 -> $740)");
  assertEqual(ehbPalette([[255, 255, 255]])[32], [119, 119, 119], "EHB entry 32");
  const pal = [[0, 0, 0], [255, 0, 0]];
  // HAM: palette 1 (red), then blue = $F, then green = $8, then red = 0
  const r = renderPixels(Uint8Array.from([1, 0x1F, 0x38, 0x20]), 4, 1, pal, "ham");
  assertEqual(Array.from(r.data), [255, 0, 0, 255, 255, 0, 255, 255, 255, 136, 255, 255, 0, 136, 255, 255], "HAM modify");
  // a smooth gradient encodes closely
  const w = 64, img = { width: w, height: 2, data: new Uint8ClampedArray(w * 2 * 4) };
  for (let i = 0; i < w * 2; i++) { const x = i % w; img.data.set([x * 4, 255 - x * 4, 128, 255], i * 4); }
  const e = encodeHAM6(img);
  const back = renderPixels(e.indices, w, 2, e.palette, "ham").data;
  let err = 0;
  for (let i = 0; i < w * 2 * 4; i++) if ((i & 3) !== 3) err = Math.max(err, Math.abs(back[i] - img.data[i]));
  assert(err <= 40, `HAM error ${err}`);
  const c = convertImage(img, { mode: "normal", colors: 5 });
  assertEqual([c.depth, c.palette.length], [3, 8], "5 colours: 3 planes");
  assert(c.palette.every((p) => p.every((v) => v % 17 === 0)), "snapped to 12 bits");
  assertEqual(convertImage(img, { mode: "ehb" }).depth, 6, "EHB depth");
});

test("amiga: display registers", () => {
  const d = displaySetup({ width: 320, height: 256, depth: 5, layout: "interleaved" });
  assertEqual([d.bplcon0, d.mod, d.ddfstrt, d.ddfstop, d.diwstrt, d.diwstop, d.planeStep], [0x5200, 160, 0x38, 0xD0, 0x2C81, 0x2CC1, 40], "lores 5 planes interleaved");
  const p = displaySetup({ width: 320, height: 200, depth: 4, layout: "planes" });
  assertEqual([p.bplcon0, p.mod, p.planeStep, p.diwstop], [0x4200, 0, 8000, 0xF4C1], "planes");
  const hr = displaySetup({ width: 640, height: 256, depth: 4, hires: true, layout: "planes" });
  assertEqual([hr.bplcon0, hr.ddfstrt, hr.ddfstop, hr.diwstop], [0xC200, 0x3C, 0xD4, 0x2CC1], "hires");
  assertEqual(displaySetup({ width: 320, height: 256, depth: 6, mode: "ham" }).bplcon0, 0x6A00, "HAM");
  assertEqual(displaySetup({ width: 320, height: 256, depth: 6, mode: "ehb" }).bplcon0, 0x6200, "EHB");
  assert(displaySetup({ width: 640, height: 256, depth: 5, hires: true }).warnings.length > 0, "hires 5 planes warns");
  assertEqual(displaySetup({ width: 352, height: 10, depth: 1, layout: "planes" }).mod, 4, "wider than the screen");
});

test("amiga: picture source assembles with the bitplanes and palette in place", () => {
  const w = 32, h = 4;
  const idx = Uint8Array.from({ length: w * h }, (_, i) => i % 4);
  const palette = [[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]];
  const planes = toBitplanes(idx, w, h, 2, "interleaved");
  const st = { label: "pic", file: "pic.raw", width: w, height: h, depth: 2, palette, mode: "normal", hires: false, layout: "interleaved", chip: true, mask: false };
  for (const target of ["amiga", "68000"]) {
    const src = pictureSource(target, st);
    const r = check(target, src, { "pic.raw": planes });
    assert(contains(r.bytes, Array.from(planes)), `${target}: planes`);
    assert(contains(r.bytes, [0x00, 0x00, 0x0F, 0x00, 0x00, 0xF0, 0x00, 0x0F]), `${target}: palette words`);
    assert(contains(r.bytes, [0x01, 0x00, 0x22, 0x00]), `${target}: BPLCON0 move`);
    assert(contains(r.bytes, [0x01, 0x82, 0x0F, 0x00]), `${target}: COLOR01 move`);
    assert(contains(r.bytes, [0xFF, 0xFF, 0xFF, 0xFE]), `${target}: end of copper list`);
  }
  // dc.w bitplanes, a mask file, HAM
  const inl = check("amiga", pictureSource("amiga", { ...st, inline: planes, maskFile: "pic_mask.raw", mode: "ham", depth: 6, palette: Array(16).fill([0, 0, 0]) }), { "pic_mask.raw": new Uint8Array(16) });
  assert(contains(inl.bytes, Array.from(planes)), "inline planes");
  assert(contains(inl.bytes, [0x01, 0x00, 0x6A, 0x00]), "HAM BPLCON0");
  const pal = paletteSource("amiga", palette, "pal");
  assert(contains(check("amiga", pal).bytes, [0, 0, 0x0F, 0, 0, 0xF0, 0, 0x0F]), "palette table");
});

// ----------------------------------------------------------------------------------- copper

test("amiga: copper moves and waits encode as the hardware reads them", () => {
  const { moves, errors } = parseMoves("COLOR00=$0F00, BPL1MOD -40, $182=4095, BPL1PTH=pic");
  assertEqual(errors, [], "no errors");
  assertEqual(moves, [{ reg: 0x180, value: 0xF00 }, { reg: 0x108, value: 0xFFD8 }, { reg: 0x182, value: 0xFFF }, { reg: 0xE0, sym: "pic" }], "moves");
  assert(parseMoves("FOO=1").errors.length === 1, "unknown register");
  const st = { video: "pal", header: "COLOR00=$000", entries: [
    { v: 0x2C, h: 0x07, moves: "COLOR00=$00F" },
    { v: 0x100, h: 0x07, moves: "COLOR00=$0F0" },
    { v: 0x80, h: 0x40, moves: "COLOR00=$F00", vmask: 0x7F, hmask: 0x7F },
    { v: 0x12B, h: 0x07, moves: "COLOR00=$000" },
  ] };
  const w = copperWords(st);
  assertEqual(w, [0x180, 0, 0x2C07, 0xFFFE, 0x180, 0x00F, 0x8041, 0xFFFE, 0x180, 0xF00, 0xFFDF, 0xFFFE, 0x0007, 0xFFFE, 0x180, 0x0F0, 0x2B07, 0xFFFE, 0x180, 0, 0xFFFF, 0xFFFE], "words, wrap at line 256");
  const r = check("amiga", copperSource("amiga", { ...st, name: "clist" }));
  assert(contains(r.bytes, Array.from(packWords(w, 2, true))), "list assembled intact");
  check("68000", copperSource("68000", st));
  const sk = copperWords({ entries: [{ v: 0x40, h: 0, moves: "", skip: true, bfd: false, vmask: 0x0F, hmask: 0 }] });
  assertEqual(sk.slice(0, 2), [0x4001, 0x0F01], "SKIP with masks, blitter wait");
});

test("amiga: copper pointer moves get an init routine", () => {
  const st = { name: "cl", header: "BPL1PTH=pic, BPL1PTL=pic, COLOR01=$FFF", entries: [] };
  const src = copperSource("amiga", st) + "\npic\tds.b\t40\n";
  const r = check("amiga", src);
  assert(/cl_init:/.test(src) && /swap\td0/.test(src), "init routine");
  assert(contains(r.bytes, [0x00, 0xE0, 0, 0, 0x00, 0xE2, 0, 0, 0x01, 0x82, 0x0F, 0xFF]), "placeholders");
});

test("amiga: gradients and the copper preview", () => {
  assertEqual(gradient(0x000, 0xF00, 4), [0x000, 0x500, 0xA00, 0xF00], "gradient");
  let e = addGradient([], { reg: "COLOR00", from: 0x00F, to: 0xF00, start: 0x40, count: 3, step: 2, mirror: true });
  assertEqual(e.map((x) => x.v), [0x40, 0x42, 0x44, 0x46, 0x48], "mirrored lines");
  e = addGradient(e, { reg: "COLOR01", from: 0xFFF, to: 0xFFF, start: 0x40, count: 1 });
  assertEqual(parseMoves(e[0].moves).moves.length, 2, "merged into the same line");
  const img = simulateCopper({ video: "ntsc", entries: [{ v: 0x30, h: 0x07, moves: "COLOR00=$F00" }, { v: 0x31, h: 0x60, moves: "COLOR00=$0F0" }] });
  assertEqual(img.height, 262, "NTSC frame");
  const px = (x, y) => Array.from(img.data.slice((y * img.width + x) * 4, (y * img.width + x) * 4 + 3));
  assertEqual(px(0x100, 0x2F), [0, 0, 0], "before");
  assertEqual(px(0x100, 0x30), [255, 0, 0], "red line");
  assertEqual(px(0x60 * 2 - 8, 0x31), [255, 0, 0], "still red left of the wait");
  assertEqual(px(0x60 * 2 + 16, 0x31), [0, 255, 0], "green after h $60");
});

// ---------------------------------------------------------------------------------- blitter

test("amiga: blitter control words and minterms", () => {
  assertEqual(bltcon({ ash: 4, bsh: 4, use: { a: true, b: true, c: true, d: true }, minterm: 0xCA }), { con0: 0x4FCA, con1: 0x4000 }, "cookie cut");
  assertEqual(bltcon({ use: { a: true, d: true }, minterm: 0xF0, desc: true, fill: "inclusive", fci: true }), { con0: 0x09F0, con1: 0x000E }, "fill");
  assertEqual(mintermExpr(0xCA), "AB + aC", "cookie expression");
  assertEqual(mintermExpr(0xF0), "A", "copy");
  assertEqual(mintermExpr(0x5A), "Ac + aC", "xor");
  assertEqual(MINTERMS.find((m) => m[0].startsWith("Cookie"))[1], 0xCA, "cookie preset");
});

test("amiga: blitter rectangles", () => {
  // a 32-pixel BOB to x = 5 on a 320-pixel screen: 3 words, shift 5, last word masked off
  const b = blitRect({ width: 32, height: 16, srcX: 0, dstX: 5, dstY: 10, srcRowBytes: 4, dstRowBytes: 40 });
  assertEqual([b.words, b.shift, b.fwm, b.lwm, b.amod, b.dmod, b.dstOffset, b.bltsize], [3, 5, 0xFFFF, 0, -2, 34, 400, (16 << 6) | 3], "bob");
  // aligned copy
  const a = blitRect({ width: 320, height: 256, srcRowBytes: 40, dstRowBytes: 40 });
  assertEqual([a.words, a.shift, a.fwm, a.lwm, a.amod, a.bltsize], [20, 0, 0xFFFF, 0xFFFF, 0, (256 << 6) | 20], "screen copy");
  // partial words: pixels 4..11
  const p = blitRect({ width: 8, height: 1, srcX: 4, dstX: 4, srcRowBytes: 40, dstRowBytes: 40 });
  assertEqual([p.words, p.shift, p.fwm, p.lwm], [1, 0, 0x0FFF, 0xFFF0], "masks");
  // descending: pointers at the last word of the last line
  const d = blitRect({ width: 32, height: 2, srcX: 0, dstX: 0, srcRowBytes: 40, dstRowBytes: 40, desc: true });
  assertEqual([d.words, d.srcOffset, d.dstOffset], [2, 42, 42], "descending");
  // limits: 1024 lines and 64 words encode as 0
  assertEqual(blitRect({ width: 1024, height: 1024, srcRowBytes: 128, dstRowBytes: 128 }).bltsize, 0, "maximum size");
});

test("amiga: blitter lines", () => {
  const l = blitLine({ x1: 10, y1: 10, x2: 50, y2: 20, rowBytes: 40 });
  // dx 40, dy 10: x major, right, down -> SUD=1 SUL=0 AUL=0
  assertEqual([l.con0, l.octant, l.bmod, l.amod, l.aptl, l.bltsize, l.dstOffset], [0xABCA, 4, 40, -120, (40 - 80) & 0xFFFF, (41 << 6) | 2, 400], "line");
  assertEqual(l.con1, 0xA000 | 0x40 | 0x10 | 1, "BLTCON1 with SIGN");
  const up = blitLine({ x1: 0, y1: 50, x2: 3, y2: 0, rowBytes: 40, xor: true });
  assertEqual([up.octant, up.con0 & 255], [1, 0x4A], "y major, up");
});

test("amiga: blitter snippets assemble", () => {
  const base = { label: "do_blit", minterm: 0xCA, use: { a: true, b: true, c: true, d: true }, src: { a: "mask", b: "bob" }, dst: "screen", rect: { width: 32, height: 16, dstX: 5, srcRowBytes: 4, dstRowBytes: 40 } };
  const data = "\nmask\tds.b\t64\nbob\tds.b\t64\nscreen\tds.b\t10240\n";
  for (const target of ["amiga", "68000"]) {
    const r = check(target, blitterSource(target, base) + data);
    assert(contains(r.bytes, [0x5F, 0xCA]), `${target}: BLTCON0 value`);
    assert(contains(r.bytes, [0x04, 0x03]), `${target}: BLTSIZE value`);
    check(target, blitterSource(target, { mode: "line", dst: "screen", line: { x1: 1, y1: 2, x2: 100, y2: 50, rowBytes: 40 } }) + data);
    check(target, blitterSource(target, { ...base, use: { a: false, b: false, c: false, d: true }, minterm: 0, adat: 0 }) + data);
  }
});

// ------------------------------------------------------------------------------- samples

test("amiga: 8SVX parse, Fibonacci delta", () => {
  const s = Int8Array.from({ length: 100 }, (_, i) => Math.round(Math.sin(i / 8) * 60));
  const f = write8SVX({ samples: s, rate: 16726, oneShot: 60, repeat: 40, name: "sine" });
  const p = parse8SVX(f);
  assertEqual([p.rate, p.oneShot, p.repeat, p.name, p.compression], [16726, 60, 40, "sine", 0], "VHDR");
  assertEqual(p.samples, s, "BODY");
  const dec = fibDecode(fibEncode(s));
  let err = 0;
  for (let i = 0; i < s.length; i++) err = Math.max(err, Math.abs(dec[i] - s[i]));
  assert(err <= 6, `delta error ${err}`);
  assertEqual(Array.from(fibDecode(Uint8Array.from([0, 10, 0x8F, 0x9A]))), [10, 31, 32, 34], "decode: initial 10, +0 +21, +1 +2");
  const pc = parse8SVX(write8SVX({ samples: s, rate: 8000, compress: true }));
  assertEqual([pc.compression, pc.samples.length], [1, 100], "compressed 8SVX");
});

test("amiga: Paula conversion and source", () => {
  const src = Float32Array.from({ length: 1001 }, (_, i) => Math.sin(i / 10));
  const r = toPaula(src, 22050, { rate: 11025, loopStart: 200, loopEnd: 801 });
  assertEqual(r.data.length % 2, 0, "even length");
  assertEqual([r.loopStart % 2, r.loopLen % 2], [0, 0], "even loop");
  assertEqual(periodFor(8287, "pal"), 428, "C-2 at 8287 Hz");
  assertEqual(periodFor(rate(214), "pal"), 214, "C-3");
  assertEqual(PT_PERIODS.length, 36, "36 notes");
  const prev = previewSamples(r.data, r.loopStart, r.loopLen, 11025, 1);
  assert(prev.length > r.data.length, "loop repeated in the preview");
  const bytes = new Uint8Array(r.data.buffer);
  for (const target of ["amiga", "68000"]) {
    for (const ch of [0, 3]) {
      const s = sampleSource(target, { label: "snd", file: "snd.raw", length: bytes.length, period: 322, volume: 64, channel: ch, loopStart: r.loopStart, loopLen: r.loopLen, chip: true, rate: 11025 });
      const a = check(target, s, { "snd.raw": bytes });
      assert(contains(a.bytes, Array.from(bytes.subarray(0, 64))), "sample data");
      assert(contains(a.bytes, [0x01, 0x42]), "period 322");
    }
  }
  const t = check("amiga", periodTableSource("amiga"));
  assert(contains(t.bytes, Array.from(packWords(PT_PERIODS, 2, true))), "period table");
});
const rate = (p) => 3546895 / p;

// ----------------------------------------------------------------------------------- MOD

function testMod() {
  const sq = Int8Array.from({ length: 64 }, (_, i) => (i & 16 ? 100 : -100));
  const pat = Array.from({ length: 64 }, () => Array.from({ length: 4 }, () => ({ sample: 0, period: 0, effect: 0, param: 0 })));
  pat[0][0] = { sample: 1, period: 428, effect: 0, param: 0 };
  pat[0][1] = { sample: 1, period: 214, effect: 12, param: 32 };
  pat[4][0] = { sample: 0, period: 0, effect: 0, param: 0x37 };       // arpeggio
  pat[8][2] = { sample: 1, period: 856, effect: 15, param: 3 };       // speed 3
  pat[16][0] = { sample: 0, period: 0, effect: 13, param: 0 };        // break
  return buildMOD({ title: "test song", samples: [{ name: "square", data: sq, volume: 48, loopStart: 0, loopLen: 64 }], orders: [0, 0], patterns: [pat] });
}

test("amiga: MOD parse", () => {
  const m = parseMOD(testMod());
  assertEqual([m.title, m.channels, m.songLength, m.patterns.length, m.tag], ["test song", 4, 2, 1, "M.K."], "header");
  assertEqual([m.samples[0].name, m.samples[0].length, m.samples[0].volume, m.samples[0].loopLen], ["square", 64, 48, 64], "sample");
  assertEqual(m.patterns[0][0][1], { sample: 1, period: 214, effect: 12, param: 32 }, "note");
  assert(patternText(m, 0).startsWith("00 | C-2 01 ..."), "pattern text");
});

test("amiga: MOD render", () => {
  const m = parseMOD(testMod());
  const r = renderMOD(m, { rate: 8000 });
  // 2 orders x 17 rows; rows 0-7 at speed 6, then speed 3 (it stays for the second pass); 20 ms a tick
  const ticks = 8 * 6 + 9 * 3 + 17 * 3;
  assert(Math.abs(r.seconds - ticks * 0.02) < 0.01, `length ${r.seconds}`);
  assertEqual(r.rows.length, 34, "rows played");
  let peak = 0;
  for (const s of r.samples) peak = Math.max(peak, Math.abs(s));
  assert(peak > 0.1 && peak <= 1, `audible ${peak}`);
});

test("amiga: MOD include assembles", () => {
  const bytes = testMod();
  const m = parseMOD(bytes);
  const r = check("amiga", modSource("amiga", { label: "song", file: "song.mod", mod: m, size: bytes.length }), { "song.mod": bytes });
  assert(contains(r.bytes, Array.from(bytes.subarray(1080, 1200))), "module data");
  check("68000", modSource("68000", { label: "song", file: "song.mod", mod: m }), { "song.mod": bytes });
});

// ---------------------------------------------------------------------------------- hunks

test("amiga: hunk viewer parses the assembler's executables", () => {
  const src = "\tsection a,code\nstart\tlea tab,a0\n\tmove.l #buf,d0\n\trts\n\tsection b,data_c\ntab\tdc.w 1,2\n\tdc.l start\n\tsection c,bss_f\nbuf\tds.l 4\n";
  const r = assemble(src, "amiga", {});
  assert(r.ok, "assembles");
  const p = parseHunks(r.bytes);
  assertEqual(p.hunks.map((h) => [h.type, h.mem, h.size]), [["code", "any", 16], ["data", "chip", 8], ["bss", "fast", 16]], "hunks");
  assertEqual(p.hunks[0].relocs.map((x) => [x.target, x.offsets]), [[1, [2]], [2, [8]]], "code relocations");
  assertEqual(p.hunks[1].relocs.map((x) => [x.target, x.offsets]), [[0, [4]]], "data relocation");
  assertEqual(longAt(p.hunks[1], 4), 0, "points at start");
  assertEqual(p.warnings, [], "no warnings");
  const one = parseHunks(assemble("start\tmoveq #1,d0\n\trts\n", "amiga", {}).bytes);
  assertEqual([one.hunks.length, one.hunks[0].mem], [1, "chip"], "the default hunk is chip");
  // symbols
  const sym = Uint8Array.from([0, 0, 3, 0xF3, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
    0, 0, 3, 0xE9, 0, 0, 0, 1, 0x4E, 0x75, 0, 0,
    0, 0, 3, 0xF0, 0, 0, 0, 1, 0x6D, 0x61, 0x69, 0x6E, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 3, 0xF2]);
  const ps = parseHunks(sym);
  assertEqual(ps.hunks[0].symbols, [{ name: "main", value: 0 }], "HUNK_SYMBOL");
});

test("amiga: register names", () => {
  assertEqual([regOffset("COLOR31"), regOffset("bpl6ptl"), regOffset("$09A"), regOffset("AUD3VOL"), regOffset("SPR7DATB")], [0x1BE, 0xF6, 0x9A, 0xD8, 0x17E], "offsets");
  assertEqual([regRef("amiga", 0x180), regRef("amiga", 0xE2), regRef("amiga", 0x184 + 8), regRef("68000", 0x180)], ["COLOR00", "BPL1PTH+2", "$18C", "$180"], "refs");
});
