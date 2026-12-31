import { test, check, assertEqual, assert, contains, inOrder } from "../harness.mjs";
import { syntax, TARGETS, packWords } from "../../../web/tools/core.js";
import { TILE_FORMATS, cutTiles, joinTiles, dedupe, flipH } from "../../../web/tools/tiles.js";
import { COLOR_FORMATS, medianCut, remap, quantize } from "../../../web/tools/image.js";
import { parseWav, makeWav, resample } from "../../../web/tools/audio.js";

test("data tables assemble on every target, in the right byte order", () => {
  for (const t of Object.keys(TARGETS)) {
    const s = syntax(t);
    const src = [s.comment("a table"), s.bytes("b", [1, 2, 0xFF, 4]), s.words("w", [0x1234]), s.longs("l", [0x12345678], { comment: "trailing" }), s.constant("SIZE", 7)].join("\n") + "\n";
    const r = check(t, src);
    // an even number of bytes: the 68000 puts word data at an even address
    const want = [1, 2, 0xFF, 4, ...packWords([0x1234], 2, s.bigEndian), ...packWords([0x12345678], 4, s.bigEndian)];
    assert(contains(inOrder(t, r.bytes), want), `${t}: table bytes not found`);
  }
});

test("tile formats round-trip", () => {
  const px = Uint8Array.from({ length: 64 }, (_, i) => (i * 7 + (i >> 3)) & 255);
  for (const [k, f] of Object.entries(TILE_FORMATS)) {
    const mask = (1 << f.bpp) - 1;
    const p = px.map((v) => v & mask);
    const b = f.encode(p);
    assertEqual(b.length, f.bytes, `${k} size`);
    assertEqual(f.decode(b), p, `${k} round trip`);
  }
});

test("NES and Game Boy 2bpp layouts", () => {
  const p = new Uint8Array(64);
  p[0] = 1; p[1] = 2; p[2] = 3;            // first row: colours 1, 2, 3
  assertEqual(Array.from(TILE_FORMATS.nes2.encode(p).slice(0, 9)), [0xA0, 0, 0, 0, 0, 0, 0, 0, 0x60], "nes2");
  assertEqual(Array.from(TILE_FORMATS.gb2.encode(p).slice(0, 2)), [0xA0, 0x60], "gb2");
  assertEqual(Array.from(TILE_FORMATS.gen4.encode(p).slice(0, 2)), [0x12, 0x30], "gen4");
  assertEqual(Array.from(TILE_FORMATS.gba4.encode(p).slice(0, 2)), [0x21, 0x03], "gba4");
});

test("dedupe with flips", () => {
  const a = Uint8Array.from({ length: 64 }, (_, i) => i % 3);
  const tiles = [a, flipH(a), Uint8Array.from(a)];
  const d = dedupe(tiles, { flips: true });
  assertEqual(d.tiles.length, 1, "unique tiles");
  assertEqual(d.map.map((m) => [m.tile, m.h, m.v]), [[0, false, false], [0, true, false], [0, false, false]], "map");
  const w = 16, h = 8, idx = Uint8Array.from({ length: w * h }, (_, i) => i & 3);
  assertEqual(joinTiles(cutTiles(idx, w, h), w, h), idx, "cut/join");
});

test("colour formats", () => {
  assertEqual(COLOR_FORMATS.bgr555.encode([255, 0, 0]), 0x001F, "bgr555 red");
  assertEqual(COLOR_FORMATS.gen9.encode([0, 0, 255]), 0x0E00, "gen9 blue");
  assertEqual(COLOR_FORMATS.amiga12.encode([255, 255, 255]), 0x0FFF, "amiga white");
  assertEqual(COLOR_FORMATS.sms6.encode([0, 255, 0]), 0x0C, "sms green");
});

test("quantize", () => {
  const img = { width: 4, height: 1, data: Uint8ClampedArray.from([255, 0, 0, 255, 250, 0, 0, 255, 0, 0, 255, 255, 0, 5, 250, 255]) };
  const q = quantize(img, 2);
  assertEqual(q.palette.length, 2, "palette size");
  assertEqual(q.indices[0], q.indices[1], "reds together");
  assert(q.indices[0] !== q.indices[2], "blue apart");
});

test("wav round trip", () => {
  const s = Float32Array.from({ length: 100 }, (_, i) => Math.sin(i / 5) * 0.5);
  const w = parseWav(makeWav(s, 22050));
  assertEqual(w.rate, 22050, "rate");
  assert(Math.abs(w.samples[10] - s[10]) < 0.001, "sample");
  assertEqual(resample(s, 2, 1).length, 50, "resample");
});
