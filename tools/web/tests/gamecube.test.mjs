import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { allTools } from "../../../web/tools/core.js";
import {
  TEX_FORMATS, encodeTexture, decodeTexture, encodeCmprBlock, decodeCmprBlock, enc565, dec565, textureRegisters, parseTpl, makeTpl,
  textureSource, convertImage, paddedSize, textureSize,
  encodeAdpcm, decodeAdpcm, dspHeader, parseDsp, sampleToNibble, makeDsp, dspSource, toPcm16,
  defaultFormat, buildDisplayList, vertexRegisters, displayListSource, cubeVertices, textToVertices, verticesToText, parseObj, parseDol, dolReport,
} from "../../../web/tools/gamecube.js";

const img = (w, h, fn) => {
  const data = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) data.set(fn(x, y), (y * w + x) * 4);
  return { width: w, height: h, data };
};
const same = (a, b, what) => assertEqual(Array.from(a.data), Array.from(b.data), what);

test("gamecube: tools register", () => {
  const ids = allTools().map((t) => t.id);
  for (const id of ["gc-texture", "gc-displaylist", "gc-dspadpcm", "gc-dolmap"]) assert(ids.includes(id), `${id} missing`);
});

test("gamecube: texture block tiling", () => {
  // I8: 8x4 blocks; a 16x4 image is two blocks side by side
  const a = img(16, 4, (x, y) => [x + y * 16, x + y * 16, x + y * 16, 255]);
  const t = encodeTexture(a, "I8");
  assertEqual(Array.from(t.data.slice(0, 10)), [0, 1, 2, 3, 4, 5, 6, 7, 16, 17], "I8 first block rows");
  assertEqual(t.data[32], 8, "I8 second block");
  // I4: 8x8 blocks, high nibble first
  const b = img(8, 8, (x) => [x * 17, x * 17, x * 17, 255]);
  assertEqual(Array.from(encodeTexture(b, "I4").data.slice(0, 4)), [0x01, 0x23, 0x45, 0x67], "I4 nibbles");
  // padding: 10x5 RGB565 is stored 12x8
  assertEqual(paddedSize("RGB565", 10, 5), [12, 8], "padding");
  assertEqual(textureSize("CMPR", 10, 5), 16 * 8 / 2, "CMPR size");
  assertEqual(encodeTexture(img(10, 5, () => [1, 2, 3, 255]), "RGB565").data.length, 12 * 8 * 2, "padded length");
});

test("gamecube: RGBA8 two-pass blocks and 16-bit formats round trip", () => {
  const a = img(8, 4, (x, y) => [x * 30, y * 60, 200 - x * 20, 100 + x]);
  const t = encodeTexture(a, "RGBA8");
  assertEqual(Array.from(t.data.slice(0, 2)), [100, 0], "AR of texel 0");
  assertEqual(Array.from(t.data.slice(32, 34)), [0, 200], "GB of texel 0");
  same(decodeTexture(t.data, "RGBA8", 8, 4), a, "RGBA8 round trip");
  // colours exact in 565 survive
  const c = img(4, 4, (x, y) => dec565(enc565(x * 80, y * 80, 255 - x * 60)));
  same(decodeTexture(encodeTexture(c, "RGB565").data, "RGB565", 4, 4), c, "RGB565 round trip");
  const ia = img(4, 4, (x, y) => [x * 50, x * 50, x * 50, y * 70]);
  same(decodeTexture(encodeTexture(ia, "IA8").data, "IA8", 4, 4), ia, "IA8 round trip");
  const op = img(4, 4, (x) => [x * 8 * 8 + 7 * (x > 0) , 255, 0, 255].map((v, k) => (k < 3 ? (Math.round(v * 31 / 255) << 3) | (Math.round(v * 31 / 255) >> 2) : v)));
  same(decodeTexture(encodeTexture(op, "RGB5A3").data, "RGB5A3", 4, 4), op, "RGB5A3 opaque round trip");
  const tr = encodeTexture(img(4, 4, () => [255, 0, 0, 0x80]), "RGB5A3").data;
  assertEqual([tr[0], tr[1]], [0x4F, 0x00], "RGB5A3 translucent: 0AAARRRRGGGGBBBB");
});

test("gamecube: C8 / C4 with TLUT", () => {
  const pal = [[0, 0, 0, 255], [255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
  const indices = Uint8Array.from({ length: 64 }, (_, i) => i & 3);
  const im = img(8, 8, (x, y) => pal[(y * 8 + x) & 3]);
  const t = encodeTexture(im, "C8", { indices, palette: pal, tlutFormat: "RGB565" });
  assertEqual(t.tlut.length, 32, "TLUT padded to 16 entries");
  assertEqual([t.tlut[2], t.tlut[3]], [0xF8, 0x00], "red in RGB565");
  same(decodeTexture(t.data, "C8", 8, 8, t.tlut, "RGB565"), im, "C8 round trip");
  const c4 = encodeTexture(im, "C4", { indices, palette: pal, tlutFormat: "RGB5A3" });
  assertEqual(c4.data[0], 0x01, "C4 nibbles");
  same(decodeTexture(c4.data, "C4", 8, 8, c4.tlut, "RGB5A3"), im, "C4 round trip");
  const q = convertImage(img(16, 16, (x, y) => [x * 16, y * 16, 128, 255]), "C4");
  assert(q.tlut && q.data.length === 128, "quantized C4");
});

test("gamecube: CMPR blocks", () => {
  // two exact colours: the four-colour mode, colour 0 > colour 1, both end points used
  const A = dec565(0xF800), B = dec565(0x001F);
  const px = Array.from({ length: 16 }, (_, i) => (i % 3 ? A : B));
  const b = encodeCmprBlock(px);
  assert(((b[0] << 8) | b[1]) > ((b[2] << 8) | b[3]), "four-colour mode");
  assertEqual(decodeCmprBlock(b), px, "two colours exactly");
  // transparency: three-colour mode, index 3
  const t = encodeCmprBlock(px.map((p, i) => (i === 5 ? [0, 0, 0, 0] : p)));
  assert(((t[0] << 8) | t[1]) <= ((t[2] << 8) | t[3]), "three-colour mode");
  assertEqual((t[4 + 1] >> (6 - 2 * 1)) & 3, 3, "transparent texel");
  // a gradient along a line in colour space: small error
  const err = (g) => {
    const d = decodeTexture(encodeTexture(g, "CMPR").data, "CMPR", 16, 16);
    let mx = 0, se = 0;
    for (let i = 0; i < g.data.length; i++) if (i % 4 !== 3) { const e = g.data[i] - d.data[i]; mx = Math.max(mx, Math.abs(e)); se += e * e; }
    return [mx, Math.sqrt(se / (16 * 16 * 3))];
  };
  const [m1] = err(img(16, 16, (x) => [x * 16, 255 - x * 8, x * 4, 255]));
  assert(m1 <= 8, `CMPR 1D gradient error ${m1}`);
  // a 2D gradient cannot sit on one line: just keep the error reasonable
  const [, r2] = err(img(16, 16, (x, y) => [x * 16, y * 16, 255 - x * 8, 255]));
  assert(r2 < 14, `CMPR 2D gradient rms ${r2}`);
  // the sub-block order: top left, top right, bottom left, bottom right
  const q = img(8, 8, (x, y) => (x < 4 && y >= 4 ? [255, 255, 255, 255] : [0, 0, 0, 255]));
  const e = encodeTexture(q, "CMPR").data;
  assertEqual(decodeCmprBlock(e.subarray(16, 24))[0], [255, 255, 255, 255], "third sub-block is bottom left");
});

test("gamecube: texture registers", () => {
  const r = textureRegisters({ fmt: "CMPR", width: 64, height: 32, wrapS: "repeat", wrapT: "mirror", mag: "linear", min: "near" });
  assertEqual(r.SETIMAGE0, 63 | (31 << 10) | (0xE << 20), "SETIMAGE0");
  assertEqual(r.SETMODE0, 1 | (2 << 2) | (1 << 4), "SETMODE0");
  const c = textureRegisters({ fmt: "C8", width: 8, height: 8, tlutFormat: "RGB5A3", tlutEntries: 256 });
  assertEqual(c.SETTLUT, 0x200 | (2 << 10), "SETTLUT");
  assertEqual(c.LOADTLUT1, 0x200 | (16 << 10), "LOADTLUT1");
});

test("gamecube: texture source assembles, data lands aligned", () => {
  const im = img(8, 8, (x, y) => [x * 32, y * 32, 99, 255]);
  for (const fmt of Object.keys(TEX_FORMATS)) {
    const tex = convertImage(im, fmt, { tlutFormat: "RGB5A3" });
    const st = { label: "tex", file: "tex.bin", tlutFile: "tex.tlut", fmt, width: 8, height: 8, wrapS: "repeat", wrapT: "clamp", mag: "linear", min: "linear", map: 1, tlutFormat: "RGB5A3", tlutEntries: tex.tlut ? tex.tlut.length / 2 : 0, data: tex.data, tlut: tex.tlut };
    const files = { "tex.bin": tex.data };
    if (tex.tlut) files["tex.tlut"] = tex.tlut;
    const r = check("gamecube", "start: b start\n" + textureSource("gamecube", st), files);
    assert(contains(r.bytes, Array.from(tex.data)), `${fmt}: data`);
    const sym = r.symbols;
    assertEqual((sym.tex >>> 0) % 32, 0, `${fmt}: 32-byte aligned`);
    const i0 = textureRegisters(st).SETIMAGE0;
    assert(contains(r.bytes, [0x61, 0x89, i0 >> 16, (i0 >> 8) & 255, i0 & 255]), `${fmt}: TX_SETIMAGE0 of map 1`);
    const addr = (sym.tex & 0x3fffffff) >> 5;
    assert(contains(r.bytes, [0x61, 0x95, (addr >> 16) & 255, (addr >> 8) & 255, addr & 255]), `${fmt}: TX_SETIMAGE3`);
    // inline data too
    const r2 = check("gamecube", "start: b start\n" + textureSource("gamecube", { ...st, inline: true }));
    check("ppc", "start: b start\n" + textureSource("ppc", st), files);
    assert(contains(r2.bytes, Array.from(tex.data)), `${fmt}: inline data`);
  }
});

test("gamecube: TPL round trip", () => {
  const im = img(8, 4, (x, y) => [x * 30, y * 60, 50, 255]);
  const tex = encodeTexture(im, "RGB565");
  const [t] = parseTpl(makeTpl(tex, "RGB565"));
  assertEqual([t.fmt, t.width, t.height], ["RGB565", 8, 4], "header");
  assertEqual(Array.from(t.data), Array.from(tex.data), "data");
  const pal = [[10, 20, 30, 255], [200, 100, 0, 255]];
  const c = encodeTexture(im, "C4", { indices: new Uint8Array(32).fill(1), palette: pal, tlutFormat: "IA8" });
  const [t2] = parseTpl(makeTpl(c, "C4"));
  assertEqual(t2.tlutFormat, "IA8", "palette format");
  assertEqual(Array.from(t2.tlut), Array.from(c.tlut), "palette");
});

test("gamecube: DSP ADPCM encode / decode", () => {
  const n = 2000;
  const pcm = toPcm16(Float32Array.from({ length: n }, (_, i) => 0.6 * Math.sin(i * 2 * Math.PI * 440 / 32000) + 0.2 * Math.sin(i * 0.31)));
  const { file, enc } = makeDsp(pcm, { rate: 32000, loop: true, loopStart: 140 });
  assertEqual(enc.data.length, Math.ceil(n / 14) * 8, "frames");
  assertEqual(Array.from(decodeAdpcm(enc.data, enc.coefs, n)), Array.from(enc.decoded), "decoder agrees with the encoder");
  let sig = 0, err = 0;
  for (let i = 0; i < n; i++) { sig += pcm[i] ** 2; err += (pcm[i] - enc.decoded[i]) ** 2; }
  const snr = 10 * Math.log10(sig / err);
  assert(snr > 25, `SNR ${snr.toFixed(1)} dB`);
  const d = parseDsp(file);
  assertEqual([d.samples, d.rate, d.loop, d.format], [n, 32000, true, 0], "header fields");
  assertEqual(d.nibbles, sampleToNibble(n - 1) + 1, "nibble count");
  assertEqual(d.loopStart, 10 * 16 + 2, "loop start nibble");
  assertEqual(d.loopEnd, sampleToNibble(n - 1), "loop end nibble");
  assertEqual(d.coefs, enc.coefs, "coefficients");
  assertEqual(d.ps, file[96], "initial predictor/scale = first frame header");
  assertEqual(sampleToNibble(0), 2, "nibble of sample 0");
  assertEqual(sampleToNibble(14), 18, "nibble of sample 14");
  assertEqual(new DataView(file.buffer).getInt16(0x46), enc.decoded[139], "loop history");
  const src = dspSource("gamecube", { label: "snd", file: "snd.dsp", samples: n, rate: 32000, loop: true, loopStart: 140, loopEnd: n - 1, coefs: enc.coefs });
  const r = check("gamecube", "start: b start\n" + src, { "snd.dsp": file });
  assert(contains(r.bytes, Array.from(file.slice(0, 200))), "the .dsp file lands");
  // silence encodes to silence
  const z = encodeAdpcm(new Int16Array(100));
  assert(z.decoded.every((v) => v === 0), "silence");
});

test("gamecube: vertex format registers match the cube demo", () => {
  const r = vertexRegisters(defaultFormat());
  assertEqual(r.VCD_LO, 0x2200, "VCD_LO");
  assertEqual(r.VAT_A, 0x40016007, "VAT_A");
  assertEqual(r.VAT_B, 0x80000000, "VAT_B");
});

test("gamecube: display lists assemble and match", () => {
  const vs = cubeVertices();
  const fmts = [defaultFormat(), {
    vat: 2, prim: "triangles",
    pos: { mode: "direct", fmt: "f32", frac: 0, elems: 3 },
    nrm: { mode: "direct", fmt: "s8" },
    clr: { mode: "idx16", fmt: "rgb565" },
    tex: { mode: "idx8", fmt: "s16", frac: 8 },
  }, {
    vat: 1, prim: "strip",
    pos: { mode: "idx8", fmt: "s16", frac: 4, elems: 2 },
    nrm: { mode: "none", fmt: "s16" },
    clr: { mode: "direct", fmt: "rgba6666" },
    tex: { mode: "direct", fmt: "u8", frac: 7 },
  }];
  for (const fmt of fmts) {
    const list = fmt.prim === "triangles" ? vs.slice(0, 24) : vs;
    const dl = buildDisplayList(fmt, list);
    assertEqual(dl.list.length % 32, 0, "padded to 32 bytes");
    assertEqual(dl.list[0], ({ quads: 0x80, triangles: 0x90, strip: 0x98 })[fmt.prim] | fmt.vat, "opcode");
    assertEqual((dl.list[1] << 8) | dl.list[2], list.length, "count");
    const r = check("gamecube", "start: b start\n" + displayListSource("gamecube", fmt, list, { label: "m" }));
    check("ppc", "start: b start\n" + displayListSource("ppc", fmt, list, { label: "m" }));
    assert(contains(r.bytes, Array.from(dl.list)), `${fmt.prim}: list bytes`);
    for (const a of Object.values(dl.arrays)) assert(contains(r.bytes, Array.from(a.bytes.subarray(0, a.count * a.stride))), "array bytes");
    const v = vertexRegisters(fmt);
    assert(contains(r.bytes, [0x08, 0x70 + fmt.vat, v.VAT_A >>> 24, (v.VAT_A >> 16) & 255, (v.VAT_A >> 8) & 255, v.VAT_A & 255]), "VAT_A command");
  }
  // the cube's first vertex: x, y, z s16 then RGBA8888, as in the demo
  const dl = buildDisplayList(defaultFormat(), vs);
  assertEqual(Array.from(dl.list.slice(3, 13)), [0xFF, 0xBA, 0xFF, 0xBA, 0xFF, 0xBA, 0x20, 0x20, 0x20, 0xFF], "first vertex");
  assertEqual(textToVertices(verticesToText(vs)), vs.map((v) => ({ p: v.p, c: v.c, t: v.t, n: v.n })), "vertex text round trip");
});

test("gamecube: OBJ import", () => {
  const o = parseObj("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 1\nf 1/1 2/2 3/2 4/1\n");
  assert(o.quads, "quads");
  assertEqual(o.vertices.length, 4, "corners");
  assertEqual(o.vertices[2].p, [1, 1, 0], "position");
  assertEqual(o.vertices[1].t, [1, 1], "uv");
  const t = parseObj("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 2 0\nf 1 2 3 4 5\n");
  assertEqual(t.vertices.length, 9, "pentagon to three triangles");
});

test("gamecube: DOL map", () => {
  const r = check("gamecube", "nop\nmain: b main\n.dol_entry main\n.dol_bss 0x80100000, 0x2000\n.fill 100\n");
  const d = parseDol(r.bytes);
  assertEqual(d.sections.length, 1, "one text section");
  assertEqual([d.sections[0].offset, d.sections[0].address, d.sections[0].size], [0x100, 0x80003100, 128], "text0");
  assertEqual(d.entry, 0x80003104, "entry");
  assertEqual([d.bss.address, d.bss.size], [0x80100000, 0x2000], "bss");
  assertEqual(d.warnings, [], "no warnings");
  assert(dolReport(d).includes("0x80003100"), "report");
});
