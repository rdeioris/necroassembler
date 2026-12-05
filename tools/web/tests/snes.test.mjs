import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { syntax, allTools, packWords } from "../../../web/tools/core.js";
import { TILE_FORMATS, flipH } from "../../../web/tools/tiles.js";
import {
  layerInfo, mapEntry, parseEntry, mapToVram, placeCells, bgsc, convertImage, paletteWords, tileBytes, mapBytes,
  bgLoadSnippet, convertMode7, mode7Vram, mode7Pixels, mode7LoadSnippet, hdmaTable, decodeHdma, hdmaChannels,
  hdmaSetupSnippet, interpolateStops, mode7Perspective, renderMode7, mode7PerspectiveSource, cgramDmaSnippet, BGR,
} from "../../../web/tools/snes/gfx.js";
import {
  brrSample, brrEncode, brrDecode, brrError, brrPlay, pitchFor, freqAt1000, Envelope, DspCounter, envelopeCurve,
  adsr1, adsr2, gainValue, Dsp, BUILTIN_WAVES, dspInitPairs, dspInitSource, defaultVoice, defaultGlobals,
  renderSong, driverSource, noteRanges,
} from "../../../web/tools/snes/sound.js";
import * as snesTools from "../../../web/tools/snes.js";

const s = syntax("snes");

// a cartridge around some code, so the snes target assembles it as a ROM
const rom = (body) => `        .cartridge\n        .cartridge_reset reset\n        .smart\nreset:  sei\n        clc\n        xce\n        stp\n${body}\n`;

function image(w, h, fn) {
  const data = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const [r, g, b, a = 255] = fn(x, y);
    const o = (y * w + x) * 4;
    data[o] = r; data[o + 1] = g; data[o + 2] = b; data[o + 3] = a;
  }
  return { width: w, height: h, data };
}

// ------------------------------------------------------------------------- registration

test("snes: tools register", () => {
  const ids = allTools().filter((t) => t.targets !== "*" && t.targets.includes("snes")).map((t) => t.id);
  for (const id of ["snes-bg", "snes-mode7", "snes-cgram", "snes-hdma", "snes-m7persp", "snes-brr", "snes-dsp", "snes-driver"]) assert(ids.includes(id), `${id} missing`);
  assert(snesTools, "module loads");
});

// ---------------------------------------------------------------------------- tilemaps

test("snes: layer depths by mode", () => {
  assertEqual([0, 1, 2, 3].map((l) => layerInfo(0, l).bpp), [2, 2, 2, 2], "mode 0");
  assertEqual(layerInfo(0, 2).cgramBase, 64, "mode 0 BG3 colours");
  assertEqual([layerInfo(1, 0).bpp, layerInfo(1, 2).bpp, layerInfo(1, 2).cgramBase], [4, 2, 0], "mode 1");
  assertEqual([layerInfo(3, 0).bpp, layerInfo(3, 1).bpp], [8, 4], "mode 3");
  assertEqual(layerInfo(3, 0).palettes, 1, "8bpp has one palette");
  assert(layerInfo(2, 2) === null, "mode 2 has no BG3");
});

test("snes: map entries and screen order", () => {
  assertEqual(mapEntry({ tile: 0x3FF, pal: 7, prio: true, h: true, v: true }), 0xFFFF, "all bits");
  assertEqual(mapEntry({ tile: 5, pal: 2, prio: false, h: true, v: false }), 0x4805, "vhopppcc");
  assertEqual(parseEntry(0x4805), { tile: 5, pal: 2, prio: false, h: true, v: false }, "parse");
  // 64x32: the right half is the second screen
  const cells = Array.from({ length: 64 * 32 }, (_, i) => ({ tile: (i % 64) + 64 * Math.floor(i / 64) & 0x3FF }));
  const v = mapToVram(cells, 64, 32);
  assertEqual(v.length, 2048, "two screens");
  assertEqual([v[0], v[31], v[32], v[1024], v[1025]], [0, 31, 64, 32, 33], "64x32 order");
  // 64x64: TL, TR, BL, BR
  const c2 = Array.from({ length: 64 * 64 }, (_, i) => ({ tile: (Math.floor(i / 64) >= 32 ? 2 : 0) + ((i % 64) >= 32 ? 1 : 0) }));
  const v2 = mapToVram(c2, 64, 64);
  assertEqual([v2[0], v2[1024], v2[2048], v2[3072]], [0, 1, 2, 3], "64x64 screens");
  // 32x64: top then bottom
  const c3 = Array.from({ length: 32 * 64 }, (_, i) => ({ tile: i >= 1024 ? 9 : 0 }));
  assertEqual(mapToVram(c3, 32, 64)[1024], 9, "32x64");
  assertEqual(bgsc(0x6800, "64x32"), 0x69, "BGnSC like the demo's");
  assertEqual(placeCells([{ tile: 7 }], 1, 1, 32, 32).length, 1024, "place");
});

test("snes: 4bpp conversion picks palettes per tile", () => {
  // four 8x8 areas with 15 colours each, of different hues: needs 4 palettes
  const hue = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
  const img = image(32, 8, (x, y) => { const q = hue[x >> 3], k = ((x & 7) + (y & 7) * 8) % 15 + 1; return q.map((c) => Math.round(c * k / 15)); });
  const r = convertImage(img, { bpp: 4, palettes: 8, flips: true, blank: true });
  assertEqual(r.wT, 4, "width in tiles");
  const pals = new Set(r.cells.map((c) => c.pal));
  assert(pals.size >= 4, `4 palettes expected, got ${pals.size}`);
  // every pixel within its tile's palette is exact (15-bit)
  for (let t = 0; t < 4; t++) {
    const c = r.cells[t], tile = r.tiles[c.tile];
    for (let i = 0; i < 64; i++) {
      const col = r.palette[c.pal * 16 + tile[i]];
      const x = t * 8 + (i & 7), y = i >> 3, o = (y * 32 + x) * 4;
      const want = BGR.snap([img.data[o], img.data[o + 1], img.data[o + 2]]);
      assertEqual(col, want, `tile ${t} pixel ${i}`);
    }
  }
  assert(r.tiles[0].every((v) => v === 0), "tile 0 blank");
});

test("snes: dedupe with flips and 2bpp", () => {
  const half = (x, y) => (x < 4 ? [255, 255, 255] : y < 4 ? [255, 0, 0] : [0, 0, 0]);
  const img = image(16, 8, (x, y) => (x < 8 ? half(x, y) : half(15 - x, y)));
  const r = convertImage(img, { bpp: 2, palettes: 1, flips: true, blank: false });
  assertEqual(r.tiles.length, 1, "one tile");
  assertEqual([r.cells[0].h, r.cells[1].h], [false, true], "second is flipped");
});

test("snes: background source assembles, bytes land", () => {
  const img = image(32, 16, (x, y) => [(x * 8) & 255, (y * 16) & 255, 128]);
  const r = convertImage(img, { bpp: 4, palettes: 2 });
  const cells = placeCells(r.cells, r.wT, r.hT, 32, 32);
  const tb = tileBytes(r.tiles, "snes4"), mb = mapBytes(cells, 32, 32), pw = paletteWords(r.palette);
  const src = rom([
    s.incbin("bg_tiles", "bg.chr"), "bg_tiles_end:",
    s.incbin("bg_map", "bg.map"), "bg_map_end:",
    s.words("bg_pal", pw), "bg_pal_end:",
    bgLoadSnippet({ label: "bg", mode: 1, layer: 1, tileVram: 0x0000, mapVram: 0x7C00, mapSize: "32x32", cgram: 0, colors: pw.length }),
  ].join("\n"));
  const out = check("snes", src, { "bg.chr": tb, "bg.map": mb });
  assert(contains(out.bytes, Array.from(tb)), "tiles");
  assert(contains(out.bytes, Array.from(mb.slice(0, 64))), "map");
  assert(contains(out.bytes, Array.from(packWords(pw, 2, false))), "palette");
  // TILE_FORMATS snes4 round trip on a converted tile
  assertEqual(TILE_FORMATS.snes4.decode(tb.slice(32, 64)), r.tiles[1], "tile 1");
});

test("snes: 8bpp conversion", () => {
  const img = image(16, 16, (x, y) => [x * 16, y * 16, (x ^ y) * 16]);
  const r = convertImage(img, { bpp: 8 });
  assertEqual(r.palette.length, 256, "256 colours");
  assert(r.cells.every((c) => c.pal === 0), "palette 0");
});

// ------------------------------------------------------------------------------ mode 7

test("snes: mode 7 conversion and the interleaved VRAM", () => {
  const img = image(64, 32, (x, y) => (((x >> 3) + (y >> 3)) & 1 ? [255, 0, 0] : [0, 0, 255]));
  const r = convertMode7(img);
  assert(r.tiles.length <= 3, `few tiles (${r.tiles.length})`);
  assertEqual(r.map.length, 16384, "128x128 map");
  const vram = mode7Vram(r.map, r.tiles);
  assertEqual(vram.length, 32768, "32 KiB");
  for (let w = 0; w < 300; w++) {
    assertEqual(vram[w * 2], r.map[w], `map byte ${w}`);
    assertEqual(vram[w * 2 + 1], (mode7Pixels(r.tiles)[w] || 0), `pixel byte ${w}`);
  }
  // map cell (1, 0) and (0, 0) differ; (2, 0) is the same as (0, 0)
  assert(r.map[0] !== r.map[1] && r.map[0] === r.map[2], "map");
  // outside the picture: the blank tile
  assert(r.tiles[r.map[127]].every((v) => v === 0), "blank outside");
  for (const interleaved of [true, false]) {
    const src = rom([
      s.words("m7_pal", paletteWords(r.palette)), "m7_pal_end:",
      interleaved ? s.incbin("m7_vram", "m7.vram") + "\nm7_vram_end:" : s.incbin("m7_map", "m7.map") + "\nm7_map_end:\n" + s.incbin("m7_tiles", "m7.pix") + "\nm7_tiles_end:",
      mode7LoadSnippet({ label: "m7", interleaved }),
    ].join("\n"));
    const out = check("snes", src, { "m7.vram": vram, "m7.map": r.map, "m7.pix": mode7Pixels(r.tiles) });
    assert(contains(out.bytes, interleaved ? Array.from(vram.slice(0, 256)) : Array.from(mode7Pixels(r.tiles))), "data");
  }
});

test("snes: mode 7 reduces to 256 tiles", () => {
  // 32x32 tiles each different: 1024 tiles
  const img = image(256, 256, (x, y) => { const t = (y >> 3) * 32 + (x >> 3), i = (y & 7) * 8 + (x & 7); return (t >> (i % 10)) & 1 ? [255, 255, 255] : [0, 0, 0]; });
  const r = convertMode7(img, { reduce: true });
  assert(r.tiles.length <= 256, `${r.tiles.length} tiles`);
  assert(r.warnings.length > 0, "warned");
});

// ---------------------------------------------------------------------------------- HDMA

test("snes: HDMA table encoding", () => {
  const lines = [...Array(10).fill([5]), ...Array.from({ length: 20 }, (_, i) => [i]), ...Array(200).fill([9])];
  const t = hdmaTable(lines);
  assertEqual(t[0], 10, "a run of 10: one write");
  assertEqual(t[2], 0x80 | 20, "20 different lines: repeat mode");
  assertEqual(t[t.length - 1], 0, "terminator");
  assertEqual(decodeHdma(t, 1), lines, "round trip");
  for (const b of t.slice(0, -1)) assert(b !== 0x80, "no 128-line counts");
  // long runs split at 127
  const t2 = hdmaTable(Array(224).fill([1, 2]));
  assertEqual([t2[0], t2[3]], [127, 97], "split");
  const t3 = hdmaTable(Array.from({ length: 224 }, (_, i) => [i & 255]));
  assertEqual([t3[0], t3[128]], [0xFF, 0x80 | 97], "repeat split");
  assertEqual(decodeHdma(t3, 1).length, 224, "224 lines");
});

test("snes: HDMA gradient and scroll channels assemble", () => {
  const grad = interpolateStops([{ line: 0, value: [0, 0, 64] }, { line: 223, value: [255, 128, 0] }]);
  assertEqual(grad[0], [0, 0, 64], "first");
  assertEqual(grad[223], [255, 128, 0], "last");
  const ch = hdmaChannels("backdrop", grad, { cgIndex: 0 });
  assertEqual(ch[0].mode, 3, "CGADD twice, CGDATA twice");
  assertEqual(decodeHdma(ch[0].bytes, 4)[223], [0, 0, ...packWords([BGR.encode([255, 128, 0])], 2, false)], "last line");
  const cd = hdmaChannels("coldata", grad);
  assertEqual(cd.length, 2, "COLDATA: two channels");
  assertEqual(decodeHdma(cd[1].bytes, 1)[0], [0x80 | 8], "blue");
  const wave = Array.from({ length: 224 }, (_, i) => Math.round(8 * Math.sin(i / 8)));
  const sc = hdmaChannels("BG1HOFS", wave);
  assertEqual(decodeHdma(sc[0].bytes, 2)[12], [wave[12] & 255, (wave[12] >> 8) & 255], "scroll word");
  const src = rom([
    s.bytes("grad", ch[0].bytes), s.bytes("wave", sc[0].bytes), s.bytes("cd1", cd[0].bytes), s.bytes("cd2", cd[1].bytes),
    hdmaSetupSnippet([{ channel: 1, mode: 3, reg: "CGADD", table: "grad" }, { channel: 2, mode: 2, reg: "BG1HOFS", table: "wave" },
      { channel: 3, mode: 2, reg: "COLDATA", table: "cd1" }, { channel: 4, mode: 0, reg: "COLDATA", table: "cd2" }]),
  ].join("\n"));
  const out = check("snes", src);
  assert(contains(out.bytes, ch[0].bytes), "table");
  // the setup writes DMAP1 = 3 (lda #$03 / sta $4310)
  assert(contains(out.bytes, [0xA9, 0x03, 0x8D, 0x10, 0x43]), "DMAP1");
  assert(contains(out.bytes, [0xA9, 0x1E, 0x8D, 0x0C, 0x42]), "HDMAEN = channels 1-4");
});

// ---------------------------------------------------------------- mode 7 perspective

test("snes: mode 7 perspective", () => {
  const p = mode7Perspective({ horizon: 40, height: 40, fov: 90, angle: 0, camX: 512, camY: 512, bias: 256 });
  assertEqual(p.A.length, 224, "224 lines");
  assertEqual([p.A[40], p.D[40]], [0, 0], "nothing above the horizon");
  assertEqual(p.B[100], 0, "no rotation: B = 0");
  assert(p.A[41] > p.A[223] && p.A[223] > 0, "scale shrinks towards the bottom");
  assertEqual(p.warnings, [], "in range");
  // the centre column of a floor line lands straight ahead of the camera: x = camX
  const tex = (x, y) => [x & 255, y & 255, (x >> 8) | ((y >> 8) << 2)];
  const px = renderMode7(p, tex, { visible: (r) => r > 40 });
  const at = (x, y) => { const o = (y * 256 + x) * 4; return [px[o], px[o + 1], px[o + 2]]; };
  const mid = at(128, 150);
  const mx = mid[0] | ((mid[2] & 3) << 8), my = mid[1] | ((mid[2] >> 2) << 8);
  assert(Math.abs(mx - 512) <= 1, `x straight ahead (${mx})`);
  const z = 40 * (128 / Math.tan(Math.PI / 4)) / (150 - 40);
  assert(Math.abs(my - (512 - z)) <= 2, `distance (${my} vs ${512 - z})`);
  // rotated by 90 degrees: straight ahead is +x
  const q = mode7Perspective({ horizon: 40, height: 40, angle: 90 });
  const m2 = renderMode7(q, tex);
  const o = (150 * 256 + 128) * 4, x2 = m2[o] | ((m2[o + 2] & 3) << 8);
  assert(Math.abs(x2 - (512 + z)) <= 2, `rotated (${x2})`);
  const src = rom(mode7PerspectiveSource(s, p, { label: "floor", first: 1 }));
  const out = check("snes", src);
  assert(contains(out.bytes, hdmaTable(p.A.map((v) => [v & 255, (v >> 8) & 255]))), "M7A table");
});

test("snes: CGRAM DMA snippet", () => {
  const src = rom([s.words("pal", [0x7FFF, 0x001F]), cgramDmaSnippet("pal", 16, 2)].join("\n"));
  const out = check("snes", src);
  assert(contains(out.bytes, [0xA9, 16, 0x8D, 0x21, 0x21]), "CGADD = 16");
});

// ------------------------------------------------------------------------------- BRR

test("snes: BRR filters as the DSP decodes them", () => {
  assertEqual(brrSample(7, 12, 0, 0, 0), int16(((7 << 12) >> 1) * 2), "filter 0");
  assertEqual(brrSample(-8, 13, 0, 0, 0), -4096, "range 13+ glitch");
  // filter 1 ~ 15/16 of the last sample
  const f1 = brrSample(0, 0, 1, 16000, 0);
  assert(Math.abs(f1 - 15000) < 40, `filter 1 ${f1}`);
  // the demo's saw decodes to a rising ramp
  const { samples } = brrDecode(BUILTIN_WAVES[0].bytes);
  assertEqual(samples.length, 16, "16 samples");
  for (let i = 1; i < 16; i++) assert(samples[i] > samples[i - 1], "saw rises");
});
function int16(v) { return ((v & 0xFFFF) ^ 0x8000) - 0x8000; }

test("snes: BRR encoder round trip", () => {
  const n = 4000, rate = 16000;
  const x = Float32Array.from({ length: n }, (_, i) => 0.6 * Math.sin(2 * Math.PI * 440 * i / rate) + 0.2 * Math.sin(2 * Math.PI * 1234 * i / rate));
  const e = brrEncode(x, { loopStart: 1600 });
  assertEqual(e.bytes.length, Math.ceil(n / 16) * 9, "9 bytes a block");
  assertEqual(e.loopOffset, 100 * 9, "loop block");
  const last = e.bytes[e.bytes.length - 9];
  assertEqual(last & 3, 3, "end + loop on the last block");
  assertEqual(e.bytes[e.loopOffset] & 0x0C, 0, "filter 0 at the loop");
  for (let b = 0; b < e.blocks - 1; b++) assertEqual(e.bytes[b * 9] & 1, 0, "end only at the end");
  const d = brrDecode(e.bytes);
  const err = brrError(x, d.samples);
  assert(err.snr > 30, `SNR ${err.snr.toFixed(1)} dB`);
  // filters help: filter 0 only is worse
  const e0 = brrEncode(x, { filters: [0] });
  assert(brrError(x, brrDecode(e0.bytes).samples).snr < err.snr, "filters improve the error");
  // looping playback keeps going
  const pl = brrPlay(e.bytes, e.loopOffset, 0x1000, 1);
  assertEqual(pl.length, 32000, "1 s");
  assert(Math.abs(pl[31000]) > 0 || Math.abs(pl[31001]) > 0, "still playing in the loop");
  const one = brrEncode(x.slice(0, 100));
  assertEqual(one.bytes[one.bytes.length - 9] & 3, 1, "no loop: end only");
  const src = rom([`        .spc700`, `        .logical $0200`, `dir:    .dw smp, smp + ${e.loopOffset}`, s.bytes("smp", e.bytes), `        .endlogical`, `        .p816`].join("\n"));
  assert(contains(check("snes", src).bytes, Array.from(e.bytes)), "BRR lands");
});

test("snes: pitch", () => {
  assertEqual(pitchFor(32000, 32000), 0x1000, "own rate");
  assertEqual(pitchFor(440, freqAt1000(69, 16000)), 0x0800, "16 kHz sample at its note");
  assertEqual(pitchFor(440 * 2 ** (-36 / 12), 2000), 0x0071, "the demo's A1");
  assertEqual(pitchFor(1e6, 1), 0x3FFF, "14 bits");
});

// --------------------------------------------------------------------------- envelopes

test("snes: ADSR registers and envelope timing", () => {
  assertEqual(adsr1({ attack: 15, decay: 0 }), 0x8F, "the demo's ADSR1");
  assertEqual(adsr2({ sustainLevel: 7, sustainRate: 8 }), 0xE8, "the demo's ADSR2");
  assertEqual(gainValue({ gainMode: "direct", gainLevel: 0x7F }), 0x7F, "direct");
  assertEqual(gainValue({ gainMode: "bentUp", gainRate: 10 }), 0xEA, "bent");
  // attack 15 reaches the top at once; attack 0 takes about 4.1 s
  const c15 = envelopeCurve({ adsr1: adsr1({ attack: 15, decay: 7 }), adsr2: adsr2({ sustainLevel: 7, sustainRate: 0 }), gain: 0 }, 0.01, 0, 1);
  assert(c15.slice(0, 10).some((v) => v >= 0x7E0), "fast attack");
  const regs = { adsr1: adsr1({ attack: 0, decay: 7 }), adsr2: adsr2({ sustainLevel: 7, sustainRate: 0 }), gain: 0 };
  const c0 = envelopeCurve(regs, 5, 0, 32);
  const top = c0.findIndex((v) => v >= 0x7E0) * 32 / 32000;
  assert(top > 3.9 && top < 4.3, `attack 0: ${top.toFixed(2)} s`);
  // sustain level: decays to (SL + 1) / 8
  const cs = envelopeCurve({ adsr1: adsr1({ attack: 15, decay: 7 }), adsr2: adsr2({ sustainLevel: 3, sustainRate: 0 }), gain: 0 }, 0.5, 0, 32);
  const lvl = cs[cs.length - 1];
  assert(lvl >= 0x400 - 0x40 && lvl <= 0x400 + 0x20, `sustain level ${lvl.toString(16)}`);
  // release: -8 a sample, about 8 ms from the top
  const cr = envelopeCurve({ adsr1: 0x8F, adsr2: 0xE0, gain: 0 }, 0.05, 0.02, 1);
  const off = Math.round(0.05 * 32000), zero = cr.indexOf(0, off);
  assert(zero - off >= 250 && zero - off <= 260, `release ${zero - off} samples`);
});

test("snes: DSP emulation plays a voice with echo", () => {
  const dsp = new Dsp(BUILTIN_WAVES);
  const v = { ...defaultVoice(), pitch: 0x0400, echo: true };
  const g = { ...defaultGlobals(), echoOn: true, edl: 1 };
  for (const [r, x] of dspInitPairs([v], g)) dsp.write(r, x);
  dsp.write(0x4C, 1);
  const [l] = dsp.render(32000 / 10);
  let m = 0;
  for (const x of l) m = Math.max(m, Math.abs(x));
  assert(m > 0.05, `sound (${m})`);
  dsp.write(0x5C, 1);
  const [l2] = dsp.render(32000 / 10);
  assertEqual(dsp.voices[0].env.env, 0, "released");
  let tail = 0;
  for (const x of l2.slice(-800)) tail = Math.max(tail, Math.abs(x));
  assert(tail > 0, "the echo goes on after the release");
});

test("snes: dsp_init table assembles", () => {
  const voices = Array.from({ length: 8 }, (_, i) => ({ ...defaultVoice(), srcn: i & 3 }));
  const pairs = dspInitPairs(voices, defaultGlobals());
  const src = rom([`        .spc700`, `        .logical $0200`, dspInitSource(pairs), `        .endlogical`, `        .p816`].join("\n"));
  const out = check("snes", src);
  assert(contains(out.bytes, pairs.flatMap(([r, x]) => [r, x]).slice(0, 40)), "pairs");
  assert(contains(out.bytes, [0x6C, 0x3C]), "FLG: echo writes off, noise clock $1C");
});

// --------------------------------------------------------------------------- driver

function demoSong() {
  const rows = 16;
  const channels = Array.from({ length: 8 }, () => Array.from({ length: rows }, () => ({ note: null, inst: 0, vol: null })));
  [57, 60, 64, 69].forEach((n, i) => { channels[0][i * 4] = { note: n, inst: 0, vol: null }; });
  channels[0][15] = { note: -1, inst: 0, vol: null };
  channels[1][0] = { note: 45, inst: 1, vol: 10 };
  channels[2][2] = { note: null, inst: 0, vol: 4 };
  return { rows, speed: 6, channels };
}

test("snes: driver assembles and plays", () => {
  const song = demoSong();
  const enc = brrEncode(Float32Array.from({ length: 512 }, (_, i) => Math.sin(i / 4)), { loopStart: 256 });
  const samples = [
    ...BUILTIN_WAVES.map((w) => ({ ...w, label: `wave_${w.name}` })),
    { name: "sine", label: "smp_sine", bytes: enc.bytes, loopOffset: enc.loopOffset, freq1000: freqAt1000(69, 16000), file: "sine.brr" },
  ];
  const instruments = [
    { name: "lead", sample: 1, attack: 15, decay: 7, sustainLevel: 6, sustainRate: 10, volL: 100, volR: 60 },
    { name: "bass", sample: 4, attack: 12, decay: 4, sustainLevel: 4, sustainRate: 0, volL: 127, volR: 127 },
  ];
  assertEqual(noteRanges(song, 2), [[57, 69], [45, 45]], "note ranges");
  for (const full of [false, true]) {
    for (const echo of [null, { on: true, edl: 2, efb: 40, evolL: 30, evolR: 30, voices: 1 }]) {
      const d = driverSource({ samples, instruments, song, echo, full });
      const src = full ? d.source : rom(d.source);
      const out = check("snes", src, { "sine.brr": enc.bytes });
      assert(contains(out.bytes, Array.from(enc.bytes)), "sample bytes");
      assert(contains(out.bytes, BUILTIN_WAVES[1].bytes), "square");
      // the upload's handshake: cmp #$BBAA
      assert(contains(out.bytes, [0xC9, 0xAA, 0xBB]), "IPL handshake");
      // the first song row: note 57, instrument 0, no volume ($FF), then channel 1: 45, 1, 10
      assert(contains(out.bytes, [57, 0, 0xFF, 45, 1, 10]), "song row");
      // the directory: first entry -> wave_saw at $0200 + 4 * 5 samples + ...
      const sym = out.symbols;
      assert(d.warnings.length === 0, d.warnings.join("; "));
    }
  }
  const r = renderSong(song, instruments, samples);
  assertEqual(r.samples.length, Math.round(32000 * 133 / 8000) * 6 * 16, "length");
  let m = 0;
  for (const x of r.samples) m = Math.max(m, Math.abs(x));
  assert(m > 0.02, `audible (${m})`);
});

// ------------------------------------------------------------------ the windows, under node
// A small stand-in for the DOM: enough for ui.js, editor.js and tracker.js, so every window can
// be opened and every control poked without a browser.

function scaleTex(img) {
  const out = { width: 1024, height: 1024, data: new Uint8ClampedArray(1024 * 1024 * 4) };
  for (let i = 0; i < 1024 * 1024; i++) { const x = (i & 1023) % img.width, y = (i >> 10) % img.height; for (let k = 0; k < 4; k++) out.data[i * 4 + k] = img.data[(y * img.width + x) * 4 + k]; }
  return out;
}

function domShim() {
  class Node {}
  class El extends Node {
    constructor(tag) {
      super();
      this.tagName = tag.toUpperCase(); this.children = []; this.style = {}; this.dataset = {}; this.attrs = {}; this.listeners = {};
      this.value = ""; this.checked = false; this.type = ""; this.min = ""; this.max = ""; this.step = ""; this.title = ""; this.tabIndex = 0;
      this.width = 300; this.height = 150; this.textContent = ""; this.files = []; this.className = ""; this.parent = null;
      const cls = new Set();
      this.classList = { add: (c) => cls.add(c), remove: (c) => cls.delete(c), toggle: (c, on) => (on ?? !cls.has(c)) ? cls.add(c) : cls.delete(c), contains: (c) => cls.has(c) };
    }
    addEventListener(t, f) { (this.listeners[t] ||= []).push(f); }
    fire(t, ev = {}) { for (const f of this.listeners[t] || []) f({ target: this, preventDefault() {}, buttons: 1, button: 0, clientX: 10, clientY: 10, key: "ArrowRight", shiftKey: false, ...ev }); }
    append(...n) { for (const c of n) { const e = c instanceof Node ? c : new Text(String(c)); e.parent = this; this.children.push(e); } }
    replaceChildren(...n) { this.children = []; this.append(...n); }
    remove() { if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this); }
    setAttribute(k, v) { this.attrs[k] = v; }
    getAttribute(k) { return this.attrs[k]; }
    querySelector() { return null; }
    closest() { return null; }
    focus() {}
    click() { this.fire("click"); }
    scrollIntoView() {}
    getBoundingClientRect() { return { left: 0, top: 0, width: this.width, height: this.height }; }
    getContext() {
      return new Proxy({}, { get: (o, k) => (k in o ? o[k] : () => {}), set: (o, k, v) => { o[k] = v; return true; } });
    }
    get all() { return [this, ...this.children.flatMap((c) => (c instanceof El ? c.all : []))]; }
  }
  class Text extends Node { constructor(t) { super(); this.textContent = t; } }
  const audio = { state: "running", resume() {}, destination: {}, createBuffer: (c, n) => ({ getChannelData: () => new Float32Array(n) }),
    createBufferSource: () => ({ connect: (g) => g, start() {}, stop() {} }), createGain: () => ({ gain: {}, connect: (d) => d }) };
  const g = {
    Node, document: { createElement: (t) => new El(t), createTextNode: (t) => new Text(t), body: new El("body"), activeElement: null },
    window: { addEventListener() {} }, requestAnimationFrame: (f) => f(), AudioContext: function () { return audio; },
    URL: { createObjectURL: () => "blob:", revokeObjectURL() {} }, Blob: class {}, navigator: { clipboard: { writeText() {} } },
  };
  const saved = {};
  for (const k of Object.keys(g)) { saved[k] = Object.getOwnPropertyDescriptor(globalThis, k); Object.defineProperty(globalThis, k, { value: g[k], configurable: true, writable: true }); }
  return { El, restore() { for (const [k, d] of Object.entries(saved)) { if (d) Object.defineProperty(globalThis, k, d); else delete globalThis[k]; } } };
}

test("snes: every window opens and its controls work (DOM stand-in)", async () => {
  const shim = domShim();
  try {
    const files = new Map();
    const inserted = [];
    const ctx = {
      target: "snes", cpu: "65816", console: "snes", syntax: syntax("snes"), files,
      insert: (t) => inserted.push(t), addFile: (n, d) => files.set(n, d), removeFile: (n) => files.delete(n), toast() {}, close() {},
      selection: () => "", replaceSelection() {}, source: () => "", assemble() {}, lastResult: () => null,
    };
    // a sample in the project, as the BRR tool saves it
    const enc = brrEncode(Float32Array.from({ length: 320 }, (_, i) => Math.sin(i / 3)), { loopStart: 160 });
    files.set("ping.brr", enc.bytes);
    files.set("brr_samples.json", JSON.stringify([{ name: "ping", file: "ping.brr", loop: enc.loopOffset, rate: 16000, note: 69 }]));
    // as if an image and a sound had been loaded
    const st = snesTools._state;
    const pic = image(80, 40, (x, y) => [x * 3, y * 6, ((x >> 3) + (y >> 3)) & 1 ? 255 : 0]);
    st.bgState.img = pic; st.m7State.img = pic; st.mpState.tex = scaleTex(pic);
    st.brrState.src = Float32Array.from({ length: 3000 }, (_, i) => Math.sin(i / 5)); st.brrState.srcRate = 22050; st.brrState.loop = true; st.brrState.loopStart = 1000;
    for (const tool of allTools().filter((t) => t.id.startsWith("snes-"))) {
      const root = new shim.El("div");
      tool.open(ctx, root);
      if (tool.id === "snes-bg") assert(st.bgState.conv && st.bgState.conv.wT === 10, "the background was converted");
      // poke every control: selects and inputs fire with their values, then every button
      for (const el of root.all) {
        if (el.tagName === "SELECT" || el.tagName === "INPUT") { el.fire("input"); el.fire("change"); }
      }
      for (const el of root.all) {
        if (el.tagName === "BUTTON" && !/Load song/.test(el.children.map((c) => c.textContent).join(""))) el.fire("click");
        if (el.tagName === "CANVAS") { el.fire("mousedown"); el.fire("mousemove"); el.fire("keydown"); }
      }
      // whatever was inserted assembles (with the files the tool added)
      assert(inserted.length >= 1, `${tool.id}: nothing inserted`);
      if (tool.id === "snes-mode7") assert(files.has("m7.map") || files.has("pic.map") || [...files.keys()].some((k) => k.endsWith(".pix")), "mode 7 files added");
      for (const t of inserted.splice(0)) {
        const body = tool.id === "snes-dsp" ? `        .spc700
        .logical $0200
${t}
        .endlogical
        .p816` : t;
        check("snes", rom(body), Object.fromEntries(files));
        if (tool.id === "snes-dsp") check("spc700", t);
      }
    }
  } finally { shim.restore(); }
});
