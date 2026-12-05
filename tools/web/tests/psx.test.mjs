import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { allTools } from "../../../web/tools/core.js";
import { blankImage } from "../../../web/tools/image.js";
import * as P from "../../../web/tools/psx.js";

const le16 = (v) => [v & 255, (v >> 8) & 255];
const le32 = (v) => [v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255];

function image(w, h, f) {
  const img = blankImage(w, h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const c = f(x, y); img.data.set(c.length === 4 ? c : [...c, 255], (y * w + x) * 4); }
  return img;
}

test("psx: tools register", () => {
  const ids = allTools().map((t) => t.id);
  for (const id of ["psx-tim", "psx-vram", "psx-gte", "psx-adpcm", "psx-gpu"]) assert(ids.includes(id), `${id} registered`);
});

test("psx: colours, tpage and clut", () => {
  assertEqual(P.psxColor(255, 0, 0), 0x001F, "red");
  assertEqual(P.psxColor(0, 0, 0), 0x8000, "opaque black");
  assertEqual(P.psxColor(0, 0, 0, 255, { blackTransparent: true }), 0, "black transparent");
  assertEqual(P.psxColor(10, 200, 30, 0), 0, "alpha");
  assertEqual(P.psxColor(0, 0, 255, 255, { stp: true }), 0xFC00, "stp");
  assertEqual(P.tpageAttr(640, 256, 8, 1), 10 | 16 | 32 | 128, "tpage");
  assertEqual(P.tpageAttr(64, 0, 16), 1 | 256, "15-bit tpage");
  assertEqual(P.clutAttr(32, 480), 2 | (480 << 6), "clut");
  assertEqual(P.texUV(640 + 16, 300, 4), { u: 64, v: 44 }, "u, v in the page");
});

test("psx: TIM 4bpp with CLUT, header layout and round trip", () => {
  const img = image(6, 3, (x, y) => (x < 3 ? [255, 0, 0] : y === 0 ? [0, 0, 0, 0] : [0, 255, 0]));
  const r = P.convertTim(img, { bpp: 4, x: 512, y: 256, clutX: 16, clutY: 500 });
  const b = r.bytes;
  assertEqual(Array.from(b.subarray(0, 8)), [0x10, 0, 0, 0, 8, 0, 0, 0], "id and flags (4bpp + CLUT)");
  assertEqual(Array.from(b.subarray(8, 20)), [...le32(12 + 32), ...le16(16), ...le16(500), ...le16(16), ...le16(1)], "CLUT header");
  // 6 pixels -> 2 units; 2 x 3 = 6 halfwords: whole words already
  assertEqual(r.wUnits, 2, "units");
  const io = 8 + 44;
  assertEqual(Array.from(b.subarray(io, io + 12)), [...le32(12 + 12), ...le16(512), ...le16(256), ...le16(2), ...le16(3)], "image header");
  assertEqual(b.length, io + 24, "file size");
  const t = P.parseTim(b);
  assertEqual([t.bpp, t.width, t.height, t.image.x, t.clut.y], [4, 8, 3, 512, 500], "parsed");
  const px = (x, y) => Array.from(t.rgba.data.subarray((y * 8 + x) * 4, (y * 8 + x) * 4 + 4));
  assertEqual(px(0, 1), [255, 0, 0, 255], "red pixel");
  assertEqual(px(4, 1), [0, 255, 0, 255], "green pixel");
  assertEqual(px(4, 0)[3], 0, "transparent pixel");
  assertEqual(t.clut.colors[0], 0, "transparent CLUT entry is 0x0000");
});

test("psx: TIM 8bpp and 15-bit, odd sizes padded to words", () => {
  const img = image(5, 3, (x, y) => [x * 50, y * 80, 0]);
  const r8 = P.convertTim(img, { bpp: 8 });
  assertEqual(r8.wUnits * 3 % 2, 0, "8bpp whole words");
  const t8 = P.parseTim(r8.bytes);
  assertEqual(t8.clut.w, 256, "256-colour CLUT");
  assertEqual(Array.from(t8.rgba.data.subarray(4 * 4, 4 * 4 + 3)), [200, 0, 0].map((v) => Math.round(v * 31 / 255) * 8 + (Math.round(v * 31 / 255) >> 2)), "colour kept");
  const r16 = P.convertTim(img, { bpp: 16, blackTransparent: false });
  const t16 = P.parseTim(r16.bytes);
  assertEqual(t16.bpp, 16, "16");
  assertEqual(t16.clut, null, "no CLUT");
  assertEqual(r16.wUnits, 6, "5 pixels padded to 6 for 3 rows");
  assertEqual(P.parseTim(r16.bytes).image.data[0] | (P.parseTim(r16.bytes).image.data[1] << 8), 0x8000, "black pixel is 0x8000");
  let threw = false;
  try { P.parseTim(new Uint8Array(20)); } catch (e) { threw = true; }
  assert(threw, "bad id rejected");
});

test("psx: TIM source assembles with its loader", () => {
  const img = image(16, 16, (x, y) => [x * 16, y * 16, 128]);
  const r = P.convertTim(img, { bpp: 4, x: 640, y: 0, clutX: 0, clutY: 480 });
  const t = P.parseTim(r.bytes);
  const a = check("psx", P.timSource("psx", { label: "tex", file: "tex.tim", tim: t }), { "tex.tim": r.bytes });
  assertEqual(a.symbols.tex_tpage, P.tpageAttr(640, 0, 4), "tpage");
  assertEqual(a.symbols.tex_clut, P.clutAttr(0, 480), "clut");
  assertEqual([a.symbols.tex_u, a.symbols.tex_v], [0, 0], "uv");
  assert(contains(a.bytes, Array.from(r.bytes)), "TIM bytes");
  // li of y<<16|x for the image: y is 0, so GNU's li is addiu $t1, $zero, 640
  assert(contains(a.bytes, le32(0x24090000 | 640)), "addiu $t1, $zero, 640");
  assert(contains(a.bytes, le32(0x3C090000 | 16)), "lui $t1, 16 (16 rows)");
  const t16 = P.parseTim(P.convertTim(img, { bpp: 16, x: 0, y: 256 }).bytes);
  check("psx", P.timSource("psx", { label: "big", file: "b.tim", tim: t16 }), { "b.tim": P.convertTim(img, { bpp: 16, x: 0, y: 256 }).bytes });
});

test("psx: VRAM layout checks and constants", () => {
  const items = [
    { kind: "fb", name: "fb0", x: 0, y: 0, width: 320, height: 240 },
    { kind: "fb", name: "fb1", x: 0, y: 240, width: 320, height: 240 },
    { kind: "tex", name: "tex", x: 640, y: 0, width: 256, height: 256, bpp: 8, semi: 0 },
    { kind: "clut", name: "pal", x: 0, y: 480, colors: 256 },
  ];
  assertEqual(P.vramIssues(items), [], "a good layout");
  assertEqual(P.itemRect(items[2]).w, 128, "8bpp width in units");
  const bad = [...items, { kind: "tex", name: "t2", x: 100, y: 200, width: 64, height: 64, bpp: 16 }, { kind: "clut", name: "c2", x: 8, y: 500, colors: 16 }];
  const iss = P.vramIssues(bad).map((i) => i.text);
  assert(iss.some((t) => t.includes("t2 crosses the texture page edge at y 256")), "y page edge");
  assert(iss.some((t) => t.includes("fb0 overlaps t2")), "overlap");
  assert(iss.some((t) => t.includes("multiple of 16")), "clut alignment");
  assert(P.vramIssues([{ kind: "tex", name: "w", x: 32, y: 0, width: 256, height: 8, bpp: 4 }]).some((i) => i.text.includes("crosses a texture page edge")), "x page edge");
  const a = check("psx", P.vramSource("psx", items));
  assertEqual(a.symbols.TEX_TPAGE, 10 | 128, "TEX_TPAGE");
  assertEqual(a.symbols.PAL_CLUT, 480 << 6, "PAL_CLUT");
  assertEqual(a.symbols.FB1_DISPLAY, 0x05000000 | (240 << 10), "display start");
  assertEqual(a.symbols.FB1_AREA_BR, (0xE4000000 | (479 << 10) | 319) >>> 0, "drawing area");
  assertEqual(a.symbols.FB0_OFFSET, (0xE5000000 | (120 << 11) | 160) >>> 0, "offset");
});

test("psx: GTE matrix words and loader", () => {
  const id = P.rotationMatrix(0, 0, 0);
  assertEqual(P.gteMatrixWords(id), [0x1000, 0, 0x1000, 0, 0x1000], "identity");
  const m = P.rotationMatrix(0, 90, 0);
  const q = m.map((r) => r.map(P.fx12));
  assertEqual(q, [[0, 0, 4096], [0, 4096, 0], [-4096, 0, 0]], "90 degrees about y: R13 = sy, R31 = -sy");
  // same as the cube demo's Ry*Rx
  const c = P.rotationMatrix(30, 40, 0).map((r) => r.map(P.fx12));
  const sx = Math.sin(Math.PI / 6), cx = Math.cos(Math.PI / 6), sy = Math.sin(40 * Math.PI / 180), cy = Math.cos(40 * Math.PI / 180);
  assertEqual(c, [[cy, sy * sx, sy * cx], [0, cx, -sx], [-sy, cy * sx, cy * cx]].map((r) => r.map(P.fx12)), "cube layout");
  const w = P.gteMatrixWords(m);
  assertEqual(w[0], 0, "R11|R12");
  assertEqual(w[1], 0x1000, "R13|R21");
  assertEqual(w[3], 0xF000, "R31 = -4096");
  const a = check("psx", P.gteSource("psx", { label: "mat", m, t: [10, -20, 300] }));
  assert(contains(a.bytes, [...le32(w[0]), ...le32(w[1]), ...le32(w[2]), ...le32(w[3]), ...le32(w[4]), ...le32(10), ...le32(-20), ...le32(300)]), "matrix data");
  assert(contains(a.bytes, le32(0x48C90000)), "ctc2 $t1, $0");
  assert(contains(a.bytes, le32(0x48CA3800)), "ctc2 $t2, $7");
  assertEqual(P.fx12(9), 32767, "clamped");
});

test("psx: OBJ import, winding and tables", () => {
  const obj = P.parseObj("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0 \nvn 0 0 1\nf 1//1 2//1 3//1 4//1\n");
  assertEqual(obj.faces.length, 2, "quad fanned");
  assertEqual(obj.faces[1].v, [0, 2, 3], "second triangle");
  const m = P.prepareModel(obj, { size: 100 });
  assertEqual(m.vertices[0], [-100, 100, 0], "centred, scaled, y flipped");
  // the face points at the viewer (+z in OBJ): after conversion it must be clockwise on screen
  const pr = P.project(m.vertices, P.rotationMatrix(0, 0, 0), [0, 0, 400]);
  for (const f of m.faces) assert(P.nclip(pr[f[0]], pr[f[1]], pr[f[2]]) > 0, "facing the camera: NCLIP > 0");
  assertEqual(m.normals[0], [0, 0, -4096], "normal towards the camera (-z)");
  // a cube built from faces: half the triangles face the camera
  const cube = P.parseObj("v -1 -1 -1\nv 1 -1 -1\nv 1 1 -1\nv -1 1 -1\nv -1 -1 1\nv 1 -1 1\nv 1 1 1\nv -1 1 1\nf 1 4 3 2\nf 5 6 7 8\nf 1 5 8 4\nf 2 3 7 6\nf 4 8 7 3\nf 1 2 6 5\n");
  const cm = P.prepareModel(cube, { size: 70 });
  const cp = P.project(cm.vertices, P.rotationMatrix(20, 30, 0), [0, 0, 440]);
  const front = cm.faces.filter((f) => P.nclip(cp[f[0]], cp[f[1]], cp[f[2]]) > 0).length;
  assert(front >= 4 && front <= 6, `front-facing triangles: ${front}`);
  for (const n of cm.normals) assert(Math.abs(Math.hypot(...n) - 4096) < 8, "unit normals");
  const src = P.modelSource("psx", { ...m, colors: [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]] }, { label: "quad" });
  const a = check("psx", src);
  assert(contains(a.bytes, [...le16(-100), ...le16(100), 0, 0, 0, 0]), "vertex 0");
  assert(contains(a.bytes, [...m.faces[0], 0, ...m.faces[1], 0]), "triangles");
  assert(contains(a.bytes, le32(0x0000FF)), "colour word");
  assertEqual(a.symbols.quad_triangle_count, 2, "count");
  const many = { vertices: Array.from({ length: 300 }, (_, i) => [i, 0, 0]), faces: [[0, 150, 299]], normals: Array.from({ length: 300 }, () => [0, 0, 4096]), colors: null };
  const b = check("psx", P.modelSource("psx", many, { label: "big" }));
  assert(contains(b.bytes, [...le16(0), ...le16(150), ...le16(299), 0, 0]), "16-bit indices");
});

test("psx: ADPCM encode/decode", () => {
  const n = 28 * 20;
  const s = Float32Array.from({ length: n }, (_, i) => Math.sin(i * 2 * Math.PI / 50) * 0.8);
  const b = P.encodeAdpcm(s);
  assertEqual(b.length, 64 * Math.ceil(20 * 16 / 64), "padded to 64 bytes");
  assertEqual(b[19 * 16 + 1], 1, "last block: end (one-shot)");
  for (let k = 0; k < 20; k++) assert((b[k * 16] & 15) <= 12 && (b[k * 16] >> 4) <= 4, "valid shift and filter");
  const d = P.decodeAdpcm(b);
  assertEqual(d.samples.length, n, "decoded length stops at the end flag");
  let err = 0, sig = 0;
  for (let i = 0; i < n; i++) { const x = s[i] * 32767; err += (x - d.samples[i]) ** 2; sig += x * x; }
  const snr = 10 * Math.log10(sig / err);
  assert(snr > 25, `SNR ${snr.toFixed(1)} dB`);
  const l = P.encodeAdpcm(s, { loopStart: 28 * 5 + 3 });
  assertEqual(l[5 * 16 + 1], 4, "loop start block");
  assertEqual(l[19 * 16 + 1], 3, "loop end + repeat");
  const dl = P.decodeAdpcm(l);
  assertEqual([dl.loopStart, dl.repeat], [140, true], "loop decoded");
  // the cube demo's square wave decodes to +-7 * 1024
  const sq = Uint8Array.from([0x02, 0x07, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99]);
  const ds = P.decodeAdpcm(sq);
  assertEqual([ds.samples[0], ds.samples[13], ds.samples[14], ds.samples[27]], [7168, 7168, -7168, -7168], "square");
  assertEqual(P.spuPitch(44100), 0x1000, "pitch 44100");
  assertEqual(P.spuPitch(22050), 0x800, "pitch 22050");
});

test("psx: ADSR registers and envelope", () => {
  assertEqual(P.adsrRegs({ ...P.DEFAULT_ADSR, attackShift: 0, attackStep: 0, decayShift: 0, sustainLevel: 15, sustainExp: true, sustainDown: true, sustainShift: 13, sustainStep: 0, releaseExp: false, releaseShift: 0 }),
    [0x000F, 0xCD00], "the cube's ADSR (0x000f, 0xcd00)");
  const a = { attackExp: true, attackShift: 31, attackStep: 3, decayShift: 15, sustainLevel: 0, sustainExp: true, sustainDown: false, sustainShift: 31, sustainStep: 3, releaseExp: true, releaseShift: 31 };
  assertEqual(P.adsrRegs(a), [0x8000 | (31 << 10) | (3 << 8) | (15 << 4), 0x8000 | (31 << 8) | (3 << 6) | 0x20 | 31], "all bits");
  const env = P.adsrEnvelope({ ...P.DEFAULT_ADSR, attackShift: 10, decayShift: 6, sustainLevel: 7, sustainShift: 31, releaseShift: 12 }, 22050, 44100);
  const peak = Math.max(...env);
  assert(peak > 0.99, "attack reaches full level");
  assert(Math.abs(env[22049] - 0.5) < 0.05, `sustain near level 7 (0x4000): ${env[22049]}`);
  assert(env[44099] < env[22049], "release falls");
});

test("psx: ADPCM source assembles", () => {
  const b = P.encodeAdpcm(Float32Array.from({ length: 1000 }, (_, i) => Math.sin(i / 7)), { loopStart: 0 });
  for (const voice of [3, 17]) {
    const a = check("psx", P.adpcmSource("psx", { label: "snd", file: "snd.vag", size: b.length, rate: 22050, spuAddr: 0x1010, loopOffset: 0, voice }), { "snd.vag": b });
    assertEqual(a.symbols.snd_pitch, 0x800, "pitch");
    assertEqual(a.symbols.snd_addr, 0x1010, "address");
    assert(contains(a.bytes, Array.from(b.subarray(0, 64))), "data");
    assert(contains(a.bytes, [...le32(0x3C090000 | (b.length / 64)), ...le32(0x35290010)]), "li $t1, BCR (blocks << 16 | 16)");
  }
});

test("psx: GPU primitives", () => {
  const v = [{ x: 10, y: 20, r: 255, g: 0, b: 0, u: 1, v: 2 }, { x: -5, y: 30, r: 0, g: 255, b: 0, u: 3, v: 4 }, { x: 40, y: 50, r: 0, g: 0, b: 255, u: 5, v: 6 }, { x: 60, y: 70, r: 1, g: 2, b: 3, u: 7, v: 8 }];
  const w = (p) => P.primWords(p).map((x) => x.word);
  assertEqual(w({ type: "poly", gouraud: true, verts: v }), [0x300000FF, 0x0014000A, 0x0000FF00, 0x001EFFFB, 0x00FF0000, 0x00320028], "gouraud triangle (as cube.s)");
  assertEqual(w({ type: "poly", quad: true, verts: v }).length, 5, "flat quad: 5 words");
  assertEqual(w({ type: "poly", quad: true, textured: true, raw: true, semi: true, clut: 0x7800, tpage: 0x8A, verts: v }),
    [0x2F0000FF, 0x0014000A, 0x78000201, 0x001EFFFB, 0x008A0403, 0x00320028, 0x00000605, 0x0046003C, 0x00000807], "textured quad");
  assertEqual(w({ type: "poly", gouraud: true, textured: true, clut: 1, tpage: 2, verts: v }).length, 9, "shaded textured triangle");
  assertEqual(w({ type: "rect", size: 0, w: 32, h: 16, verts: v }), [0x600000FF, 0x0014000A, 0x00100020], "variable rectangle");
  assertEqual(w({ type: "rect", size: 3, textured: true, clut: 0x10, verts: v }), [0x7C0000FF, 0x0014000A, 0x00100201], "16x16 sprite");
  assertEqual(w({ type: "rect", size: 1, verts: v })[0] >>> 24, 0x68, "dot");
  assertEqual(w({ type: "rect", size: 2, semi: true, verts: v })[0] >>> 24, 0x72, "8x8 semi");
  assertEqual(w({ type: "line", verts: v }), [0x400000FF, 0x0014000A, 0x001EFFFB], "line");
  assertEqual(w({ type: "line", gouraud: true, polyline: true, verts: v.slice(0, 3) }), [0x580000FF, 0x0014000A, 0x0000FF00, 0x001EFFFB, 0x00FF0000, 0x00320028, 0x55555555], "polyline");
  assertEqual(w({ type: "fill", w: 320, h: 240, verts: [{ x: 0, y: 240, r: 1, g: 2, b: 3 }] }), [0x02030201, 0x00F00000, 0x00F00140], "fill");
  const src = P.primSource("psx", { type: "poly", quad: true, textured: true, clut: 0x7800, tpage: 0x8A, verts: v }, { label: "q" });
  const a = check("psx", src);
  assertEqual(a.symbols.q_size, 9, "size");
  assert(contains(a.bytes, [...le32(0x2C0000FF), ...le32(0x0014000A), ...le32(0x78000201)]), "words");
  const img = P.renderPrim({ type: "poly", gouraud: true, verts: v });
  const c = Array.from(img.data.subarray((30 * 320 + 20) * 4, (30 * 320 + 20) * 4 + 3));
  assert(c[0] > 100, "red corner drawn");
});
