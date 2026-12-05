import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { allTools, packWords } from "../../../web/tools/core.js";
import { COLOR_FORMATS } from "../../../web/tools/image.js";
import { TILE_FORMATS, encodeTiles, flipH } from "../../../web/tools/tiles.js";
import { emptySong } from "../../../web/tools/tracker.js";
import * as fm from "../../../web/tools/fm.js";
import * as G from "../../../web/tools/genesis.js";
import { openAll } from "./fm_domstub.mjs";

const be16 = (v) => packWords(v, 2, true);
const be32 = (v) => packWords(v, 4, true);
const ascii = (s) => Array.from(s, (c) => c.charCodeAt(0));

function image(w, hh, fn) {
  const img = { width: w, height: hh, data: new Uint8ClampedArray(w * hh * 4) };
  for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) { const c = fn(x, y); img.data.set(c.length === 4 ? c : [...c, 255], (y * w + x) * 4); }
  return img;
}

test("genesis: tools register", () => {
  const ids = allTools().map((t) => t.id);
  for (const id of ["gen-vdp", "gen-sprites", "gen-scroll", "gen-fm", "gen-dac", "gen-tracker", "gen-header"]) assert(ids.includes(id), `${id} registered`);
  for (const t of allTools().filter((t) => t.id.startsWith("gen-"))) assert(t.targets.includes("genesis"), `${t.id} targets genesis`);
});

test("genesis: VDP commands and registers", () => {
  assertEqual(G.vdpCommand("vram", 0), 0x40000000, "VRAM 0");
  assertEqual(G.vdpCommand("vram", 0xC000), 0x40000003, "VRAM $C000");
  assertEqual(G.vdpCommand("vram", 0x1234), 0x52340000, "VRAM $1234");
  assertEqual(G.vdpCommand("cram", 0x20), 0xC0200000, "CRAM $20");
  assertEqual(G.vdpCommand("vsram", 0), 0x40000010, "VSRAM 0");
  const L = G.defaultLayout();
  const r = G.vdpRegisters(L);
  assertEqual(r.length, 19, "19 registers");
  assertEqual([r[2], r[3], r[4], r[5], r[13], r[16]], [0x8230, 0x832C, 0x8407, 0x8554, 0x8D2B, 0x9001], "plane, window, sprite, scroll, size registers");
  assertEqual(G.vdpRegisters(L, { display: true })[1], 0x8144, "display on");
  assertEqual(G.windowRegs({ mode: "top", n: 4 }), [0, 4], "window: top 4 rows");
  assertEqual(G.windowRegs({ mode: "right", n: 30 }), [0x8F, 0], "window: from column 30");
  assertEqual(G.layoutWarnings(L, 100), [], "default layout is clean");
  assert(G.layoutWarnings({ ...L, planeW: 64, planeH: 64, addrA: 0xA000 }, 100).some((w) => w.includes("overlaps")), "a 64x64 plane A at $A000 runs into the sprites");
  assert(G.layoutWarnings({ ...L, addrA: 0xC400 }, 1).some((w) => w.includes("multiple")), "misaligned plane A");
  assertEqual(G.nameEntry({ tile: 5, pal: 2, h: true, v: false, pri: true }, 16), 0x8000 | 0x4000 | 0x0800 | 21, "name table entry");
});

test("genesis: image import dedupes with flips and splits palettes", () => {
  // tile 0: a gradient in reds, tile 1: its mirror, tile 2: blues, tile 3: transparent
  const img = image(32, 8, (x, y) => {
    const t = x >> 3, lx = x & 7;
    if (t === 3) return [0, 0, 0, 0];
    if (t === 2) return [0, 0, 64 + lx * 24];
    const k = t === 1 ? 7 - lx : lx;
    return [64 + k * 24, y * 8, 0];
  });
  const r = G.vdpImport(img, { palettes: 2, flips: true });
  assertEqual([r.cols, r.rows], [4, 1], "size in cells");
  assertEqual(r.tiles.length, 3, "blank + red + blue");
  assertEqual(r.cells.map((c) => [c.tile, c.h]), [[1, false], [1, true], [2, false], [0, false]], "map with a flip");
  assert(r.cells[0].pal !== r.cells[2].pal, "reds and blues in separate palettes");
  for (const c of r.palette) assertEqual(COLOR_FORMATS.gen9.snap(c), c, "palette colours are on the 9-bit grid");
  const one = G.vdpImport(img, { palettes: 1 });
  assert(one.cells.every((c) => c.pal === 0), "one palette");
});

test("genesis: VDP source assembles and lands the data", () => {
  const img = image(48, 16, (x, y) => [(x * 5) & 255, (y * 16) & 255, ((x ^ y) * 8) & 255]);
  const r = G.vdpImport(img, { palettes: 2 });
  const L = G.defaultLayout();
  const map = G.resizeMap({ w: r.cols, h: r.rows, cells: r.cells }, L.planeW, L.planeH);
  const st = { label: "art", layout: L, tiles: r.tiles, palette: r.palette, maps: { a: map, b: map, w: null }, emit: { palette: true, tiles: true, a: true, b: true, w: false, loader: true }, tilesAsFile: false };
  const out = G.vdpSource("genesis", st);
  const res = check("genesis", out.source);
  assert(contains(res.bytes, be16(r.palette.map((c) => COLOR_FORMATS.gen9.encode(c)))), "palette");
  assert(contains(res.bytes, encodeTiles(r.tiles, "gen4")), "tiles");
  assert(contains(res.bytes, be16(map.cells.slice(0, 64).map((c) => G.nameEntry(c)))), "plane A row");
  assert(contains(res.bytes, be16(G.vdpRegisters(L))), "register table");
  assert(contains(res.bytes, be32([G.vdpCommand("vram", 0xC000)])), "plane A address command");
  // tiles as a project file, with the window
  const st2 = { ...st, tilesAsFile: true, layout: { ...L, window: { mode: "top", n: 2 } }, maps: { ...st.maps, w: G.resizeMap(map, 64, 32) }, emit: { ...st.emit, w: true } };
  const out2 = G.vdpSource("genesis", st2);
  assert(out2.files["art_tiles.bin"], "tile file");
  const res2 = check("genesis", out2.source, out2.files);
  assert(contains(res2.bytes, encodeTiles(r.tiles, "gen4")), "tiles via .incbin");
  assert(out2.source.includes("art_window"), "window table");
});

test("genesis: sprites", () => {
  const sp = { name: "a", w: 2, h: 3, x: 10, y: 20, pal: 1, pri: true, hf: false, vf: true, pixels: new Uint8Array(16 * 24) };
  for (let y = 0; y < 24; y++) for (let x = 0; x < 16; x++) sp.pixels[y * 16 + x] = (x >> 3) * 3 + (y >> 3) + 1;   // cell number + 1
  const tiles = G.spriteTiles(sp);
  assertEqual(tiles.map((t) => t[0]), [1, 2, 3, 4, 5, 6], "cells go down each column first");
  const sp2 = { ...sp, name: "b", w: 1, h: 1, x: -8, y: 0, pal: 0, pri: false, vf: false, hf: true, pixels: new Uint8Array(64).fill(7) };
  const copy = { ...sp, name: "c", x: 100 };
  const { tiles: all, bases } = G.spriteData([sp, sp2, copy], 256);
  assertEqual(all.length, 7, "identical sprites share tiles");
  assertEqual(bases, [256, 262, 256], "first tiles");
  const w = G.satWords([sp, sp2, copy], bases);
  assertEqual(w.slice(0, 8), [148, (((1 << 2) | 2) << 8) | 1, 0x8000 | 0x2000 | 0x1000 | 256, 138, 128, 2, 0x0800 | 262, 120], "attribute words");
  assertEqual(w[9] & 0x7F, 0, "the last sprite ends the link chain");
  const palette = Array.from({ length: 64 }, (_, i) => [i * 4, 0, 0]);
  const out = G.spriteSource("genesis", { label: "spr", sprites: [sp, sp2, copy], tileBase: 256, addrSat: 0xA800, palette, emitPalette: true, tilesAsFile: false, loader: true });
  const res = check("genesis", out.source);
  assert(contains(res.bytes, be16(w)), "attribute table");
  assert(contains(res.bytes, encodeTiles(all, "gen4")), "tiles");
  assert(contains(res.bytes, be32([G.vdpCommand("vram", 256 * 32)])), "tile address");
  assertEqual(G.spriteLineWarnings([sp]), [], "no overflow");
  const many = Array.from({ length: 21 }, () => ({ ...sp2, x: 0, y: 50 }));
  assert(G.spriteLineWarnings(many).length === 1, "21 sprites on a line");
});

test("genesis: scroll tables", () => {
  assertEqual(G.evalCurve([{ start: 0, type: "const", value: 5 }, { start: 3, type: "ramp", value: 0, to: 30 }], 7), [5, 5, 5, 0, 10, 20, 30], "const then ramp");
  const sine = G.evalCurve([{ start: 0, type: "sine", value: 0, amp: 10, period: 4, phase: 0 }], 4);
  assertEqual(sine, [0, 10, 0, -10], "sine");
  const st = { label: "wave", h40: true, lines: 224, hmode: "line", vmode: "column", ha: [{ start: 0, type: "sine", value: 0, amp: 8, period: 32, phase: 0 }], hb: [{ start: 0, type: "const", value: -3 }], va: [{ start: 0, type: "ramp", value: 0, to: 19 }], vb: [{ start: 0, type: "const", value: 0 }], addrHs: 0xAC00, loader: true, frames: 1, phaseStep: 0 };
  const t = G.scrollTables(st);
  assertEqual(t.hs.length, 448, "two words a line");
  assertEqual(t.hs[1], 0x3FD, "-3 in 10 bits");
  assertEqual(t.vs.length, 40, "20 columns");
  assertEqual(t.vs.filter((v, i) => i % 2 === 0), Array.from({ length: 20 }, (_, i) => i), "column ramp");
  assertEqual(t.reg0B, 7, "per-line H, per-column V");
  for (const [hmode, vmode] of [["line", "column"], ["cell", "full"], ["full", "full"]]) {
    const s2 = { ...st, hmode, vmode, frames: 2, phaseStep: 90 };
    const res = check("genesis", G.scrollSource("genesis", s2));
    const tt = G.scrollTables(s2);
    assert(contains(res.bytes, be16(tt.hs)), `${hmode} H table`);
    assert(contains(res.bytes, be16(tt.vs)), `${vmode} V table`);
    assertEqual(tt.hsEntries, { line: 224, cell: 28, full: 1 }[hmode], `${hmode} entries`);
  }
  const off = G.scrollPreviewOffsets({ ...st, hmode: "cell" });
  assertEqual(off.hA[9], off.hA[15], "cell mode: one value per 8 lines");
});

test("genesis: YM2612 patches, routines and note table", () => {
  const p = fm.defaultOpnPatch("lead");
  p.ops[0].ssg = 0x0D; p.ops[1].dt = 5; p.lfo = 3; p.ams = 2;
  const regs = fm.opnPatchRegs(p, 4);
  assertEqual(regs.length, 30, "30 writes");
  assert(regs.every(([part]) => part === 1), "channel 5 is on part II");
  assertEqual(regs[0], [1, 0x31, 0x01], "$30 + channel: DT/MUL of S1");
  assertEqual(regs.find(([, r]) => r === 0x91)[2], 0x0D, "SSG-EG of S1");
  assertEqual(regs.find(([, r]) => r === 0x39)[2], 0x51, "S2 is at $38: DT 5, MUL 1");
  assertEqual(regs[29], [1, 0xB5, 0xE0], "$B4: L+R, AMS 2");
  assertEqual(fm.opnLfoReg(p), 0x0A, "LFO register");
  for (const target of ["genesis", "68000"]) {
    const src = G.fmPatchSource(target, [p, fm.defaultOpnPatch("bass")], { lo: 48, hi: 59 });
    const res = check(target, src);
    assert(contains(res.bytes, fm.opnPatchRegs(p, 0).flatMap(([, r, v]) => [r, v])), `${target}: patch bytes`);
    assert(contains(res.bytes, be16(G.opnNoteTable(48, 59))), `${target}: note table`);
  }
  const a4 = fm.opnFnum(440);
  assertEqual(a4, { fnum: 1083, block: 4 }, "A4");
  assert(Math.abs(fm.opnFreq(a4.fnum, a4.block) - 440) < 0.5, "A4 frequency");
  assertEqual(G.opnNoteTable(60, 61).map((w) => w >> 11), [3, 3], "middle C in block 3 (the largest F-number that fits)");
  assert(G.opnNoteTable(24, 107).every((w) => (w & 0x7FF) > 1023 || w >> 11 === 0), "F-numbers use 11 bits");
});

test("genesis: TFI and DMP patch files", () => {
  const p = fm.defaultOpnPatch("x");
  p.alg = 2; p.fb = 6;
  p.ops = p.ops.map((o, i) => ({ ...o, mul: i + 1, dt: [0, 1, 5, 7][i], tl: 10 + i, ar: 20 + i, d1r: 5 + i, d2r: i, rr: 3 + i, d1l: 2 + i, rs: i & 3, ssg: i === 3 ? 0x0A : 0 }));
  const tfi = fm.makeTfi(p);
  assertEqual(tfi.length, 42, "42 bytes");
  assertEqual([tfi[0], tfi[1], tfi[2], tfi[3], tfi[12], tfi[13]], [2, 6, 1, 3, 3, 2], "alg, fb, S1 mul/dt, then S3 (dt -1 stored as 2)");
  const back = fm.parseTfi(tfi, "x");
  assertEqual(back.ops.map((o) => [o.mul, o.dt, o.tl, o.ssg]), p.ops.map((o) => [o.mul, o.dt, o.tl, o.ssg]), "TFI round trip");
  // a DefleMask v11 Genesis FM instrument
  const dmp = [11, 2, 1, 3, 5, 4, 1];
  for (const si of [0, 2, 1, 3]) dmp.push(si + 1, 20 + si, 31, 10, 4, 7, 1, 2, 3 + (si & 1), 3, 0);
  const d = fm.parseDmp(Uint8Array.from(dmp), "d");
  assertEqual([d.fms, d.fb, d.alg, d.ams], [3, 5, 4, 1], "DMP globals");
  assertEqual(d.ops.map((o) => [o.mul, o.tl, o.dt, o.am]), [[1, 20, 0, 1], [2, 21, 1, 1], [3, 22, 0, 1], [4, 23, 1, 1]], "DMP operators in slot order");
});

test("genesis: the YM2612 emulation plays what the registers say", () => {
  const p = fm.defaultOpnPatch();
  p.alg = 7; p.fb = 0;
  p.ops.forEach((o, i) => { o.tl = i === 3 ? 0 : 127; o.d1r = 0; o.d2r = 0; o.d1l = 0; o.mul = 1; o.dt = 0; o.rr = 12; });
  const r = fm.renderOpnPatch(p, [69], { hold: 0.5, release: 0.2 });
  let zc = 0;
  for (let i = 1; i < Math.round(r.rate * 0.5); i++) if (r.samples[i - 1] < 0 && r.samples[i] >= 0) zc++;
  assert(Math.abs(zc * 2 - 440) <= 3, `A4 plays at 440 Hz (got ${zc * 2})`);
  let peak = 0;
  for (const v of r.samples.subarray(-500)) peak = Math.max(peak, Math.abs(v));
  assert(peak < 0.05, "the release fades out");
  // the DAC
  const ym = new fm.Ym2612({ gain: 1 });
  ym.write(0, 0x2B, 0x80); ym.write(0, 0x2A, 0xFF);
  ym.writes(fm.opnPatchRegs(fm.defaultOpnPatch(), 5));
  assert(ym.sample() > 0.9, "DAC output on channel 6");
});

test("genesis: DAC samples", () => {
  const src = Float32Array.from({ length: 4410 }, (_, i) => Math.sin(i / 7) * 0.25);
  const pcm = G.toPcm8(src, 44100, 11025);
  assertEqual(pcm.length, 1103, "resampled length");
  assert(Math.max(...pcm) >= 250 && Math.min(...pcm) <= 5, "normalised to the full 8 bits");
  assert(Math.abs(G.dacRate(G.dacDelay(11025)) - 11025) < 60, "the delay loop is close to the rate");
  const out = G.dacSource("genesis", { label: "boom", file: "boom.pcm", rate: 11025, length: pcm.length });
  const res = check("genesis", out, { "boom.pcm": pcm });
  assert(contains(res.bytes, pcm.subarray(0, 64)), "samples included");
  check("68000", G.dacSource("68000", { label: "boom", file: "boom.pcm", rate: 8000, length: pcm.length }), { "boom.pcm": pcm });
});

test("genesis: tracker stream, player and playback", () => {
  const song = emptySong(10, 16, 3);
  song.channels[0][0] = { note: 60, inst: 0, vol: null };
  song.channels[0][8] = { note: -1, inst: 0, vol: null };
  song.channels[4][4] = { note: 64, inst: 1, vol: 10 };
  song.channels[6][0] = { note: 72, inst: 0, vol: 12 };
  song.channels[9][2] = { note: 84, inst: 0, vol: 15 };
  const patches = [fm.defaultOpnPatch("a"), fm.defaultOpnPatch("b")];
  const st = G.genesisStream(song, patches);
  assertEqual(st.frames, 48, "frames");
  // walk the stream as the player does
  let p = st.loop, frames = 0, psg = [], ym = [];
  for (;;) {
    const c = st.bytes[p++];
    if (c === 0) break;
    if (c & 0x80) { frames += c & 0x7F; continue; }
    if (c === 3) psg.push(st.bytes[p++]);
    else { ym.push([c - 1, st.bytes[p], st.bytes[p + 1]]); p += 2; }
  }
  assertEqual(frames, 48, "waits add up to the song");
  assertEqual(p, st.bytes.length, "ends with $00");
  const n = G.psgPeriod(523.2511306011972);
  assertEqual(psg.slice(0, 3), [0x80 | (n & 15), n >> 4, 0x93], "PSG 1: C5 at volume 12");
  assert(psg.includes(G.noiseByte(84, 0)) && G.noiseByte(84, 0) === 0xE4, "white noise at the highest rate");
  assert(ym.some(([pt, r, v]) => pt === 1 && r === 0xA4 + 1), "FM 5 is on part II");
  assert(ym.some(([pt, r, v]) => pt === 0 && r === 0x28 && v === 0xF5), "FM 5 key on ($28 = $F5)");
  const carrierTl = ym.find(([pt, r]) => pt === 1 && r === 0x4D);
  assertEqual(carrierTl[2], 20, "volume 10 lowers the carrier by 5 * 4 TL steps");
  const r = G.renderGenesisStream(st.bytes, st.loop, st.frames);
  let peak = 0;
  for (const v of r.samples) peak = Math.max(peak, Math.abs(v));
  assert(peak > 0.05, "it makes sound");
  for (const target of ["genesis", "68000"]) {
    const res = check(target, G.trackerSource(target, st, { label: "tune" }));
    assert(contains(res.bytes, st.bytes.slice(st.loop, st.loop + 40)), `${target}: stream bytes`);
    assert(contains(res.bytes, be16([st.loop + 2])), `${target}: the loop offset`);
  }
});

test("genesis: PSG emulation", () => {
  const psg = new G.Sn76489(48000, { gain: 1 });
  const n = G.psgPeriod(440);
  psg.write(0x80 | (n & 15)); psg.write(n >> 4); psg.write(0x90);
  let zc = 0, prev = psg.sample();
  for (let i = 0; i < 48000; i++) { const v = psg.sample(); if (prev < 0 && v >= 0) zc++; prev = v; }
  assert(Math.abs(zc - 440) <= 2, `440 Hz square (got ${zc})`);
});

test("genesis: ROM header", () => {
  const f = { system: "SEGA GENESIS", copyright: "(C)NECR 2026.DEC", domestic_name: "NECRO DEMO", overseas_name: "NECRO DEMO", serial: "GM 00001234-00", io: "J6", region: "U", notes: "made with necroassembler" };
  const res = check("genesis", G.headerSource(f));
  const b = res.bytes;
  assertEqual(Array.from(b.slice(0x100, 0x110)), ascii("SEGA GENESIS    "), "system");
  assertEqual(Array.from(b.slice(0x120, 0x12A)), ascii("NECRO DEMO"), "domestic name");
  assertEqual(Array.from(b.slice(0x180, 0x18E)), ascii("GM 00001234-00"), "serial");
  assertEqual(Array.from(b.slice(0x1F0, 0x1F2)), ascii("U "), "region");
  assertEqual(Array.from(b.slice(4, 8)), [0, 0, 2, 0], "entry point after the header");
  const lean = G.headerSource({ domestic_name: "X" }, { vectors: false, stub: false });
  check("genesis", "        dcb.l   64, 0\n" + lean);
});

test("genesis: every tool opens under a stub DOM", async () => {
  await openAll("genesis", allTools().filter((t) => t.id.startsWith("gen-")));
});
