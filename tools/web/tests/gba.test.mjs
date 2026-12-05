import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { allTools, packWords } from "../../../web/tools/core.js";
import { blankImage } from "../../../web/tools/image.js";
import * as G from "../../../web/tools/gba.js";

const le16 = (v) => [v & 255, (v >> 8) & 255];
const le32 = (v) => [v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255];

function solid(w, h, f) {
  const img = blankImage(w, h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) img.data.set([...f(x, y), 255].slice(0, 4), (y * w + x) * 4);
  return img;
}

test("gba: tools register", () => {
  const ids = allTools().map((t) => t.id);
  for (const id of ["gba-bitmap", "gba-tiles", "gba-affine", "gba-oam", "gba-directsound", "gba-psg"]) assert(ids.includes(id), `${id} registered`);
  for (const t of allTools().filter((t) => t.id.startsWith("gba-"))) assert(t.targets.includes("gba") && typeof t.open === "function", t.id);
});

test("gba: mode 3 bitmap and loader", () => {
  const img = solid(240, 160, (x, y) => (x < 120 ? [255, 0, 0] : [0, 0, 255]));
  const r = G.convertBitmap(img, 3);
  assertEqual(r.data.length, 76800, "size");
  assertEqual([r.data[0], r.data[1]], le16(0x001F), "red");
  assertEqual([r.data[240], r.data[241]], le16(0x7C00), "blue");
  assertEqual(r.palette, null, "no palette");
  const src = G.bitmapSource("gba", { label: "pic", file: "pic.m3", mode: 3, page: 0, size: r.data.length });
  const a = check("gba", src, { "pic.m3": r.data });
  assertEqual(a.symbols.pic_dispcnt, 0x403, "DISPCNT");
  assert(contains(a.bytes, Array.from(r.data.subarray(0, 64))), "picture bytes");
  assert(contains(a.bytes, le32(0x84000000 | 19200)), "DMA count word");
  assert(contains(a.bytes, [0x06, 0x24, 0xA0, 0xE3]), "mov r2, #VRAM");
});

test("gba: mode 4 with palette on page 1, mode 5", () => {
  const img = solid(240, 160, (x, y) => [x, y, (x + y) & 255]);
  const r = G.convertBitmap(img, 4);
  assertEqual(r.data.length, 38400, "mode 4 size");
  assertEqual(r.palette.length, 512, "palette size");
  const src = G.bitmapSource("gba", { label: "pic", file: "pic.m4", palFile: "pic.pal", mode: 4, page: 1, size: r.data.length });
  const a = check("gba", src, { "pic.m4": r.data, "pic.pal": r.palette });
  assertEqual(a.symbols.pic_dispcnt, 0x414, "DISPCNT page 1");
  assert(contains(a.bytes, le32(0x0600A000)), "page 1 address");
  assert(contains(a.bytes, Array.from(r.palette.subarray(0, 32))), "palette bytes");
  const m5 = G.convertBitmap(G.placeImage(img, 160, 128, "scale"), 5);
  assertEqual(m5.data.length, 160 * 128 * 2, "mode 5 size");
  assertEqual(G.bitmapDispcnt(5, 1), 0x415, "mode 5 DISPCNT");
});

test("gba: BGxCNT, map entries and screen-block order", () => {
  assertEqual(G.bgcnt({ priority: 1, charBase: 2, bpp8: true, screenBase: 30, size: 3 }), 1 | 8 | 0x80 | (30 << 8) | 0xC000, "bgcnt");
  assertEqual(G.bgcnt({ wrap: true, mosaic: true, screenBase: 0 }), 0x2040, "wrap, mosaic");
  assertEqual(G.mapEntry({ tile: 0x3FF, h: true, v: false, pal: 15 }), 0xF7FF, "entry");
  const w = 64, hh = 32;
  const cells = Array.from({ length: w * hh }, (_, i) => ({ tile: i % w, h: false, v: false, pal: 0 }));
  const m = G.regularMap(cells, w, hh);
  assertEqual(m.length, 2048, "two screen blocks");
  assertEqual([m[0], m[31], m[32], m[1024], m[1024 + 31]], [0, 31, 0, 32, 63], "right half goes in the second block");
  const big = Array.from({ length: 64 * 64 }, (_, i) => ({ tile: (Math.floor(i / 64) >= 32 ? 2 : 0) + (i % 64 >= 32 ? 1 : 0), h: false, v: false, pal: 0 }));
  const mb = G.regularMap(big, 64, 64);
  assertEqual([mb[0], mb[1024], mb[2048], mb[3072]], [0, 1, 2, 3], "64x64 block order");
});

test("gba: tile conversion with per-tile palettes and flips", () => {
  // left 8x8: red/green stripes, the next tile its mirror, then a blue/yellow tile, rest transparent
  const img = blankImage(32, 8);
  for (let y = 0; y < 8; y++) {
    for (let x = 0; x < 8; x++) {
      img.data.set([...(x < 3 ? [255, 0, 0] : [0, 255, 0]), 255], (y * 32 + x) * 4);
      img.data.set([...(7 - x < 3 ? [255, 0, 0] : [0, 255, 0]), 255], (y * 32 + 8 + x) * 4);
      img.data.set([...(y < 4 ? [0, 0, 255] : [255, 255, 0]), 255], (y * 32 + 16 + x) * 4);
    }
  }
  const r = G.convertTiles(img, { bpp: 4, palettes: 2, size: 0 });
  assertEqual([r.w, r.h], [32, 32], "map size");
  assertEqual(r.tiles.length, 3, "blank + 2 unique tiles");
  assertEqual(r.cells[0].tile, r.cells[1].tile, "mirror reused");
  assert(r.cells[1].h && !r.cells[0].h, "mirror flipped");
  assertEqual(r.cells[3].tile, 0, "blank cell uses tile 0");
  const p0 = r.cells[0].pal, p2 = r.cells[2].pal;
  const colors = (t, p) => [...new Set(r.tiles[t])].map((i) => r.palette[p * 16 + i]);
  assert(colors(r.cells[0].tile, p0).some((c) => c[0] === 255 && c[1] === 0), "red in its palette");
  assert(colors(r.cells[2].tile, p2).some((c) => c[2] === 255 && c[0] === 0), "blue in its palette");
  const d = G.tileData({ ...r, affine: false, palettes: 2 });
  assertEqual(d.tiles.length, 3 * 32, "tile bytes");
  assertEqual(d.map.length, 2048, "map bytes");
  assertEqual(d.palette.length, 64, "two palettes");
  assertEqual([d.map[2], d.map[3]], le16(G.mapEntry(r.cells[1])), "second entry");
  for (const inline of [false, true]) {
    const src = G.backgroundSource("gba", { label: "bg", bg: 1, size: 0, charBase: 0, screenBase: 31, data: d, files: inline ? null : { tiles: "bg.tiles", map: "bg.map", palette: "bg.pal" } });
    const a = check("gba", src, { "bg.tiles": d.tiles, "bg.map": d.map, "bg.pal": d.palette });
    assertEqual(a.symbols.bg_cnt, 31 << 8, "BG1CNT");
    assertEqual(a.symbols.bg_dispcnt, 0x200, "mode 0, BG1");
    assert(contains(a.bytes, Array.from(d.tiles)), "tiles in the ROM");
    assert(contains(a.bytes, Array.from(d.map.subarray(0, 64))), "map in the ROM");
    assert(contains(a.bytes, le32(0x0600F800)), "screen block 31 address");
  }
});

test("gba: 8bpp affine background", () => {
  const img = solid(128, 128, (x, y) => [(x >> 4) * 32, (y >> 4) * 32, 128]);
  const r = G.convertTiles(img, { affine: true, size: 0 });
  assertEqual([r.w, r.h, r.bpp], [16, 16, 8], "128x128, 8bpp");
  assert(r.cells.every((c) => !c.h && !c.v && c.pal === 0), "no flips or palettes");
  const d = G.tileData({ ...r, affine: true });
  assertEqual(d.map.length, 256, "one byte per cell");
  assertEqual(d.palette.length, 512, "256 colours");
  const src = G.backgroundSource("gba", { label: "rot", bg: 2, affine: true, size: 0, charBase: 1, screenBase: 8, wrap: true, data: d, files: { tiles: "r.t", map: "r.m", palette: "r.p" } });
  const a = check("gba", src, { "r.t": d.tiles, "r.m": d.map, "r.p": d.palette });
  assertEqual(a.symbols.rot_cnt, 4 | 0x80 | (8 << 8) | 0x2000, "BG2CNT");
  assertEqual(a.symbols.rot_dispcnt, 0x401, "mode 1, BG2");
  assert(contains(a.bytes, Array.from(d.map)), "map bytes");
  assertEqual(G.vramWarnings({ tileBytes: 0x8000, mapBytes: 0x800, charBase: 0, screenBase: 8 }).length, 1, "overlap found");
  assertEqual(G.vramWarnings({ tileBytes: 0x4000, mapBytes: 0x800, charBase: 0, screenBase: 31 }).length, 0, "no overlap");
});

test("gba: affine parameters, reference point and tables", () => {
  assertEqual(G.affineParams(0, 2, 2), { pa: 128, pb: 0, pc: 0, pd: 128 }, "zoom 2");
  assertEqual(G.affineParams(90), { pa: 0, pb: -256, pc: 256, pd: 0 }, "90 degrees");
  const p = G.affineParams(0, 1, 1);
  assertEqual(G.bgReference(p, 64, 64, 120, 80), { x: (64 - 120) * 256, y: (64 - 80) * 256 }, "reference point");
  const lut = G.sinLut(256, 12);
  assertEqual([lut[0], lut[64], lut[128], lut[192]], [0, 4096, 0, -4096], "sine table");
  const pr = G.affineParams(30, 1.5, 1);
  const s1 = G.affineSource("gba", { label: "spr", kind: "sprite", index: 3, p: pr, lut: { values: lut, frac: 12 } });
  const a = check("gba", s1);
  assertEqual(a.symbols.spr_pa, pr.pa, "PA constant");
  assert(contains(a.bytes, le32(0x07000000 + 3 * 32 + 6)), "OAM affine address");
  assert(contains(a.bytes, [...le16(0), ...le16(101), ...le16(201)]), "sine values");
  const ref = G.bgReference(pr, 32, 32, 120, 80);
  const a2 = check("gba", G.affineSource("gba", { label: "bgm", kind: "bg", bg: 3, p: pr, ref }));
  assert(contains(a2.bytes, le32(0x04000030)), "BG3PA address");
  assert(contains(a2.bytes, le32((pr.pa & 0xFFFF) | (pr.pb << 16))), "PA|PB word");
  assert(contains(a2.bytes, le32(ref.x)), "BG3X");
});

test("gba: affine preview matches the hardware mapping", () => {
  const tex = solid(8, 8, (x, y) => (x < 4 ? [255, 0, 0] : [0, 0, 255]));
  const p = G.affineParams(0);
  const out = G.renderAffine(tex, { kind: "sprite", p, sx: 120, sy: 80, w: 8, hgt: 8, double: false });
  const at = (x, y) => Array.from(out.data.subarray((y * 240 + x) * 4, (y * 240 + x) * 4 + 3));
  assertEqual(at(117, 80), [255, 0, 0], "left half red");
  assertEqual(at(122, 80), [0, 0, 255], "right half blue");
  const flip = G.renderAffine(tex, { kind: "sprite", p: G.affineParams(180), sx: 120, sy: 80, w: 8, hgt: 8 });
  assertEqual(Array.from(flip.data.subarray((80 * 240 + 117) * 4, (80 * 240 + 117) * 4 + 3)), [0, 0, 255], "180 degrees swaps");
  const bg = G.renderAffine(tex, { kind: "bg", p, ref: { x: 0, y: 0 }, wrap: true });
  assertEqual(Array.from(bg.data.subarray((1 * 240 + 9) * 4, (1 * 240 + 9) * 4 + 3)), [255, 0, 0], "wrapped background");
});

test("gba: OAM attributes", () => {
  const s = G.newSprite({ x: -8, y: 200, shape: 1, size: 3, mode: 1, mosaic: true, hflip: true, tile: 513, priority: 2, palette: 7 });
  const a = G.oamAttributes(s);
  assertEqual(a, [200 | 0x400 | 0x1000 | 0x4000, 0x1F8 | 0x1000 | 0xC000, 513 | 0x800 | 0x7000], "attributes");
  const d = G.decodeOam(...a);
  assertEqual([d.x, d.y, d.shape, d.size, d.hflip, d.tile, d.palette, d.priority], [-8, -56, 1, 3, true, 513, 7, 2], "decode");
  const af = G.oamAttributes(G.newSprite({ affine: true, double: true, affIndex: 5, bpp8: true, shape: 2 }));
  assertEqual(af[0], 0x100 | 0x200 | 0x2000 | 0x8000, "affine attr0");
  assertEqual(af[1] & 0x3FFF, 5 << 9, "affine index");
  assertEqual(G.spriteTiles(G.newSprite({ shape: 2, size: 3, bpp8: true })), 64, "32x64 8bpp tiles");
  assertEqual(G.OBJ_SIZES.flat().length, 12, "12 sizes");
  const sprites = [s, G.newSprite({ x: 10, y: 20 })];
  const r = check("gba", G.oamSource("gba", sprites, { label: "objs" }));
  assert(contains(r.bytes, [...le16(a[0]), ...le16(a[1]), ...le16(a[2]), 0, 0]), "entry bytes");
  assertEqual(r.symbols.objs_count, 2, "count");
  assert(contains(r.bytes, le32(0x84000004)), "DMA of 4 words");
});

test("gba: Direct Sound", () => {
  assertEqual(G.timerReload(16384), 64512, "16384 Hz");
  assertEqual(G.timerReload(32768), 65024, "32768 Hz");
  assert(Math.abs(G.reloadRate(G.timerReload(22050)) - 22050) < 20, "22050 Hz close");
  const s = Float32Array.from({ length: 1000 }, (_, i) => Math.sin(i / 10));
  const pcm = G.toPcm8(s, 22050, 11025);
  assertEqual(pcm.length % 16, 0, "multiple of 16");
  assert(Math.abs(pcm.length - 500) < 16, "resampled length");
  assert(Math.max(...pcm) > 120, "normalised");
  for (const [timer, fifo] of [[0, "A"], [1, "B"]]) {
    const src = G.directSoundSource("gba", { label: "snd", file: "snd.raw", rate: 16384, length: pcm.length, timer, fifo });
    const r = check("gba", src, { "snd.raw": new Uint8Array(pcm.buffer) });
    assertEqual(r.symbols.snd_reload, 64512, "reload");
    assert(contains(r.bytes, Array.from(new Uint8Array(pcm.buffer).subarray(0, 32))), "samples");
    assert(contains(r.bytes, le32(0xB6400000)), "DMA control");
    assert(contains(r.bytes, le32(fifo === "A" ? 0x040000A0 : 0x040000A4)), "FIFO address");
    assert(contains(r.bytes, le32(0x00800000 | 64512)), "timer word");
    const cnt = fifo === "A" ? 0x0B06 : 0xF00A;
    assert(contains(r.bytes, le32(cnt)), `SOUNDCNT_H ${cnt.toString(16)}`);
  }
});

test("gba: PSG", () => {
  const p = { channel: 1, freq: 1750, duty: 2, volume: 15, envUp: false, envStep: 3, length: 10, useLength: true, sweepTime: 2, sweepDown: true, sweepShift: 3, ratio: 3, shift: 4, width7: false };
  const regs = G.psgRegisters(p);
  assertEqual(regs.map((r) => r[2]), [0x2B, 0xF000 | 0x300 | 0x80 | 10, 1750 | 0xC000], "channel 1 registers");
  const n = G.psgRegisters({ ...p, channel: 4, width7: true });
  assertEqual(n[1][2], 3 | 8 | 0x40 | 0xC000, "noise register");
  assert(Math.abs(G.psgFreqHz(1750) - 439.8) < 0.1, "frequency");
  const w = G.renderPsg({ ...p, useLength: false, sweepTime: 0 }, 0.1);
  assert(w.some((v) => v > 0.1) && w.some((v) => v < -0.1), "square wave");
  assert(G.renderPsg({ ...p, channel: 4 }, 0.05).some((v) => v !== 0), "noise");
  for (const ch of [1, 2, 4]) {
    const r = check("gba", G.psgSource("gba", { ...p, channel: ch }, { label: "beep" }));
    for (const [name, addr, v] of G.psgRegisters({ ...p, channel: ch })) {
      assert(contains(r.bytes, le32(addr)), `register ${addr.toString(16)}`);
      assertEqual(r.symbols[`beep_${name.toLowerCase()}`], v, name);
    }
  }
});
