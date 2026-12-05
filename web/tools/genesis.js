// Mega Drive / Genesis tools: VDP assets (tiles, palettes, planes, sprites, scroll tables),
// YM2612 patches and DAC samples, a tracker for the YM2612 + SN76489, and the ROM header.
//
// Hardware facts the generators rely on (Sega's Genesis Software Manual, checked against
// emulators):
// * VDP control port $C00004: a word $8000 | reg << 8 | value sets a register; a long
//   CD1 CD0 A13..A0 / 0..0 CD5..CD2 0 0 A15 A14 sets the address for the data port $C00000.
//   CD = 1 VRAM write, 3 CRAM write, 5 VSRAM write. See vdpCommand().
// * CRAM: 64 words 0000BBB0GGG0RRR0 (image.js gen9), 4 palettes of 16; colour 0 of each is
//   transparent in planes and sprites (the backdrop shows through, register 7 picks it).
// * Tiles: 8x8, 4 bits a pixel, 32 bytes, the left pixel in the high nibble (tiles.js gen4).
// * Name table entry: priority (15), palette (14-13), vflip (12), hflip (11), tile (10-0).
// * Plane sizes (register $10): 32, 64 or 128 cells each way, at most 4096 cells; plane A at a
//   multiple of $2000 (register 2), B at $2000 (register 4), the window at $1000 in H40 or
//   $800 in H32 (register 3, 64x32 or 32x32 cells), sprites at $400 / $200 (register 5), the
//   H-scroll table at $400 (register $0D).
// * Sprite attribute entry, 8 bytes: Y + 128 (10 bits), size (bits 3-2 width - 1, 1-0 height - 1)
//   and link (7 bits), the name-table-style attribute word, X + 128 (9 bits). Cells of a sprite
//   are numbered down each column first. 80 sprites (H40) / 64 (H32), 20 / 16 on a line.
// * H-scroll table: a word for plane A and one for B per line (only line 0 in full-screen
//   mode, every 8th line in cell mode); VSRAM: A and B words per 16-pixel column (or one pair).
// * YM2612: $A04000/$A04001 for registers $21-$B6 of channels 1-3 and the globals,
//   $A04002/$A04003 for channels 4-6; bit 7 of $A04000 is the busy flag. The 68000 reaches it
//   only with the Z80's bus ($A11100), and only once the Z80 (and YM2612) reset at $A11200 is
//   released. DAC: register $2A (8-bit unsigned) with $2B bit 7 on (replaces channel 6).
// * SN76489 PSG at $C00011: latch bytes 1 cc t dddd, data bytes 0 0 dddddd; tone period
//   N = 3579545 / (32 f) (10 bits); attenuation 2 dB a step, 15 = off; noise 1110 0 fb nf.

import { register, syntax, labelFrom } from "./core.js";
import {
  h, field, row, section, button, select, number, slider, checkbox, text, fileButton, dropTarget,
  pixelCanvas, swatches, tabs, split, download, readBytes, cssColor,
} from "./ui.js";
import { loadImage, COLOR_FORMATS, medianCut, remap, colorDistance, fitImage, scaleImage } from "./image.js";
import { TILE_FORMATS, dedupe, encodeTiles } from "./tiles.js";
import { TileEditor, emptyMap } from "./editor.js";
import { Tracker, emptySong, walkSong } from "./tracker.js";
import { play, stop, parseWav, decodeFile, resample, makeWav, noteFreq, noteName } from "./audio.js";
import * as fm from "./fm.js";

const GEN9 = COLOR_FORMATS.gen9;
const hx = (n, d = 2) => "$" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");
export const M68K_CLOCK = 7670453;          // NTSC; PAL is 7600489
export const PSG_CLOCK = 3579545;

// ============================================================================ VDP basics

/** The control-port long that sets up a write to VRAM, CRAM or VSRAM at addr. */
export function vdpCommand(kind, addr) {
  const cd = { vram: 1, cram: 3, vsram: 5 }[kind];
  return (((cd & 3) << 30) | ((addr & 0x3FFF) << 16) | ((cd & 0x3C) << 2) | ((addr >>> 14) & 3)) >>> 0;
}

/** The plane sizes the VDP allows: [width, height] in cells. */
export const PLANE_SIZES = [[32, 32], [64, 32], [32, 64], [128, 32], [32, 128], [64, 64]];
const SIZE_CODE = { 32: 0, 64: 1, 128: 3 };

/** A name table word for a map cell { tile, pal, h, v, pri }. */
export function nameEntry(c, tileBase = 0) {
  return ((c.pri ? 1 : 0) << 15) | ((c.pal & 3) << 13) | ((c.v ? 1 : 0) << 12) | ((c.h ? 1 : 0) << 11) | ((c.tile + tileBase) & 0x7FF);
}

/** A map resized to w x h cells, keeping what fits. */
export function resizeMap(map, w, hh) {
  const out = emptyMap(w, hh);
  for (const c of out.cells) c.pri = false;
  for (let y = 0; y < Math.min(hh, map.h); y++) for (let x = 0; x < Math.min(w, map.w); x++) out.cells[y * w + x] = { ...map.cells[y * map.w + x] };
  return out;
}

/** The default VRAM layout and screen settings of the VDP asset tool. */
export function defaultLayout() {
  return { h40: true, planeW: 64, planeH: 32, addrA: 0xC000, addrB: 0xE000, addrW: 0xB000, addrSat: 0xA800, addrHs: 0xAC00, tileBase: 0, bg: 0, window: { mode: "none", n: 0 }, vint: false, scroll: 0 };
}

/** Registers $11 and $12 for a window setting. */
export function windowRegs(win) {
  const n = win.n | 0;
  switch (win.mode) {
    case "top": return [0, n & 31];
    case "bottom": return [0, 0x80 | (n & 31)];
    case "left": return [(n >> 1) & 31, 0];
    case "right": return [0x80 | ((n >> 1) & 31), 0];
    default: return [0, 0];
  }
}

/** The 19 register writes (control port words) for a layout. display: the display-on bit. */
export function vdpRegisters(L, { display = false } = {}) {
  const [w11, w12] = windowRegs(L.window || { mode: "none" });
  return [
    0x8004,                                                     // 0: H interrupt off
    0x8104 | (display ? 0x40 : 0) | (L.vint ? 0x20 : 0),        // 1: mode 5, display, V interrupt
    0x8200 | ((L.addrA >> 10) & 0x38),                          // 2: plane A / $400
    0x8300 | ((L.addrW >> 10) & (L.h40 ? 0x3C : 0x3E)),         // 3: window / $400
    0x8400 | ((L.addrB >> 13) & 7),                             // 4: plane B / $2000
    0x8500 | ((L.addrSat >> 9) & (L.h40 ? 0x7E : 0x7F)),        // 5: sprites / $200
    0x8600,
    0x8700 | (L.bg & 63),                                       // 7: backdrop colour
    0x8800, 0x8900,
    0x8AFF,                                                     // $0A: H interrupt counter
    0x8B00 | (L.scroll & 7),                                    // $0B: scroll modes
    L.h40 ? 0x8C81 : 0x8C00,                                    // $0C: 40 or 32 cells wide
    0x8D00 | ((L.addrHs >> 10) & 0x3F),                         // $0D: H-scroll table / $400
    0x8E00,
    0x8F02,                                                     // $0F: auto-increment 2
    0x9000 | (SIZE_CODE[L.planeH] << 4) | SIZE_CODE[L.planeW],  // $10: plane size
    0x9100 | w11, 0x9200 | w12,                                 // $11, $12: window
  ];
}

/** Problems with a VRAM layout: misaligned tables, overlaps, too many tiles. */
export function layoutWarnings(L, tileCount) {
  const out = [];
  if (!PLANE_SIZES.some(([w, hh]) => w === L.planeW && hh === L.planeH)) out.push(`plane size ${L.planeW}x${L.planeH} is not one the VDP allows`);
  const align = [["plane A", L.addrA, 0x2000], ["plane B", L.addrB, 0x2000], ["window", L.addrW, L.h40 ? 0x1000 : 0x800], ["sprite table", L.addrSat, L.h40 ? 0x400 : 0x200], ["H-scroll table", L.addrHs, 0x400]];
  for (const [n, a, m] of align) if (a % m) out.push(`${n} at ${hx(a, 4)} must be a multiple of ${hx(m, 4)}`);
  const useW = L.window && L.window.mode !== "none";
  const regions = [
    ["tiles", L.tileBase * 32, (L.tileBase + tileCount) * 32],
    ["plane A", L.addrA, L.addrA + L.planeW * L.planeH * 2],
    ["plane B", L.addrB, L.addrB + L.planeW * L.planeH * 2],
    useW ? ["window", L.addrW, L.addrW + (L.h40 ? 64 : 32) * 32 * 2] : null,
    ["sprite table", L.addrSat, L.addrSat + (L.h40 ? 80 : 64) * 8],
    ["H-scroll table", L.addrHs, L.addrHs + 224 * 4],
  ].filter(Boolean);
  for (const [n, a, b] of regions) if (b > 0x10000) out.push(`${n} runs past the end of VRAM (${hx(b, 5)})`);
  for (let i = 0; i < regions.length; i++) {
    for (let j = i + 1; j < regions.length; j++) {
      const [n1, a1, b1] = regions[i], [n2, a2, b2] = regions[j];
      if (a1 < b2 && a2 < b1 && b1 > a1 && b2 > a2) out.push(`${n1} (${hx(a1, 4)}-${hx(b1 - 1, 4)}) overlaps ${n2} (${hx(a2, 4)}-${hx(b2 - 1, 4)})`);
    }
  }
  if (L.tileBase + tileCount > 2048) out.push("tile indices go past 2047 (11 bits)");
  return out;
}

// ------------------------------------------------------------- image -> tiles + palettes

function tileColorCounts(img, tx, ty) {
  const m = new Map();
  for (let y = 0; y < 8; y++) {
    for (let x = 0; x < 8; x++) {
      const i = ((ty * 8 + y) * img.width + tx * 8 + x) * 4;
      if (img.data[i + 3] < 128) continue;
      const k = (img.data[i] << 16) | (img.data[i + 1] << 8) | img.data[i + 2];
      m.set(k, (m.get(k) || 0) + 1);
    }
  }
  return [...m].map(([k, n]) => [[k >> 16, (k >> 8) & 255, k & 255], n]);
}

function paletteError(counts, pal) {
  let e = 0;
  for (const [c, n] of counts) {
    let best = Infinity;
    for (const p of pal) { const d = colorDistance(p, c); if (d < best) best = d; }
    e += best * n;
  }
  return e;
}

function paletteFor(countsList, n, snap) {
  const px = [];
  for (const counts of countsList) for (const [c, k] of counts) for (let i = 0; i < Math.min(k, 8); i++) px.push(c);
  if (!px.length) return [];
  const pal = medianCut(px, n).map(snap);
  return [...new Map(pal.map((c) => [c.join(), c])).values()];
}

/**
 * Splits tiles into k groups and builds a palette of n colours for each, so every tile can use
 * one palette: k-means on the tiles' average colours to start, then rounds of building each
 * group's palette and moving tiles to the palette that draws them best.
 * Returns { palettes: [[r,g,b]...] x k, assign: palette index per tile }.
 */
export function buildPalettes(countsList, k, n = 15, snap = GEN9.snap) {
  const T = countsList.length;
  const assign = new Array(T).fill(0);
  const used = countsList.map((c, i) => (c.length ? i : -1)).filter((i) => i >= 0);
  if (k <= 1 || used.length <= 1) return { palettes: [paletteFor(countsList, n, snap)], assign };
  const avg = countsList.map((counts) => {
    const s = [0, 0, 0]; let t = 0;
    for (const [c, m] of counts) { s[0] += c[0] * m; s[1] += c[1] * m; s[2] += c[2] * m; t += m; }
    return t ? s.map((v) => v / t) : [0, 0, 0];
  });
  // k-means++-ish seeds: spread over the used tiles' average colours
  const seeds = [avg[used[0]]];
  while (seeds.length < k) {
    let far = used[0], fd = -1;
    for (const i of used) { const d = Math.min(...seeds.map((s) => colorDistance(s, avg[i]))); if (d > fd) { fd = d; far = i; } }
    seeds.push(avg[far].slice());
  }
  for (let it = 0; it < 8; it++) {
    for (const i of used) { let b = 0, bd = Infinity; seeds.forEach((s, g) => { const d = colorDistance(s, avg[i]); if (d < bd) { bd = d; b = g; } }); assign[i] = b; }
    for (let g = 0; g < k; g++) {
      const mem = used.filter((i) => assign[i] === g);
      if (mem.length) seeds[g] = [0, 1, 2].map((c) => mem.reduce((a, i) => a + avg[i][c], 0) / mem.length);
    }
  }
  let palettes = [];
  for (let round = 0; round < 6; round++) {
    palettes = Array.from({ length: k }, (_, g) => paletteFor(used.filter((i) => assign[i] === g).map((i) => countsList[i]), n, snap));
    let moved = 0;
    for (const i of used) {
      let b = assign[i], be = Infinity;
      palettes.forEach((p, g) => { if (!p.length) return; const e = paletteError(countsList[i], p); if (e < be) { be = e; b = g; } });
      if (b !== assign[i]) { assign[i] = b; moved++; }
    }
    if (!moved) break;
  }
  palettes = Array.from({ length: k }, (_, g) => paletteFor(used.filter((i) => assign[i] === g).map((i) => countsList[i]), n, snap));
  return { palettes, assign };
}

/**
 * An image as Mega Drive tiles: up to `palettes` palettes of 15 colours (colour 0 is
 * transparent: alpha < 128 maps there), deduplicated tiles (with flips), and a map.
 * Returns { tiles, palette (64 colours), cells, cols, rows }.
 */
export function vdpImport(img, { palettes = 1, firstPalette = 0, dither = "none", flips = true, keepBlank = true } = {}) {
  const cols = Math.ceil(img.width / 8), rows = Math.ceil(img.height / 8);
  const src = fitImage(img, cols * 8, rows * 8);
  for (let i = 0; i < src.data.length; i += 4) {
    if (src.data[i + 3] < 128) continue;
    const c = GEN9.snap([src.data[i], src.data[i + 1], src.data[i + 2]]);
    src.data[i] = c[0]; src.data[i + 1] = c[1]; src.data[i + 2] = c[2];
  }
  const counts = [];
  for (let ty = 0; ty < rows; ty++) for (let tx = 0; tx < cols; tx++) counts.push(tileColorCounts(src, tx, ty));
  const k = Math.max(1, Math.min(4 - firstPalette, palettes));
  const { palettes: pals, assign } = buildPalettes(counts, k, 15);
  const raw = [];
  counts.forEach((_, i) => {
    const tx = i % cols, ty = Math.floor(i / cols);
    const pal = [[0, 0, 0], ...(pals[assign[i]] || [])];
    const tile = { width: 8, height: 8, data: new Uint8ClampedArray(256) };
    for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) for (let c = 0; c < 4; c++) tile.data[(y * 8 + x) * 4 + c] = src.data[((ty * 8 + y) * src.width + tx * 8 + x) * 4 + c];
    raw.push(pal.length > 1 ? remap(tile, pal, { dither, transparentIndex: 0, from: 1 }) : new Uint8Array(64));
  });
  const d = dedupe(raw, { flips, keepFirstBlank: keepBlank });
  const palette = Array.from({ length: 64 }, () => [0, 0, 0]);
  pals.forEach((p, g) => p.forEach((c, j) => { palette[(firstPalette + g) * 16 + 1 + j] = c; }));
  const cells = d.map.map((m, i) => ({ tile: m.tile, h: m.h, v: m.v, pal: firstPalette + (assign[i] || 0), pri: false }));
  return { tiles: d.tiles, palette, cells, cols, rows };
}

// --------------------------------------------------------------------- VDP source

const ALIGN = "        even";

function tileData(s, label, tiles, asFile, file) {
  const bytes = encodeTiles(tiles, "gen4");
  if (asFile) return s.incbin(label, file);
  const longs = [];
  for (let i = 0; i < bytes.length; i += 4) longs.push(((bytes[i] << 24) | (bytes[i + 1] << 16) | (bytes[i + 2] << 8) | bytes[i + 3]) >>> 0);
  return s.longs(label, longs, { perLine: 8 });
}

/** Lines of a loop that copies `count` words or longs from a2 to the data port (a0). */
function copyLoop(local, count, size = "l") {
  if (count <= 0) return [];
  return [
    count <= 128 ? `        moveq   #${count - 1},d0` : `        move.w  #${count - 1},d0`,
    `${local}:`,
    `        move.${size}  (a2)+,(a0)`,
    `        dbra    d0,${local}`,
  ];
}

/**
 * The VDP asset tool's source. st = { label, layout, tiles, palette, maps: { a, b, w },
 * emit: { palette, tiles, a, b, w, loader }, tilesAsFile }. Returns { source, files }.
 */
export function vdpSource(target, st) {
  const s = syntax(target), L = st.layout, lab = st.label, E = st.emit;
  const file = `${lab}_tiles.bin`;
  const out = [], files = {};
  const useW = L.window.mode !== "none" && E.w;
  out.push(s.comment(`VDP assets: ${st.tiles.length} tiles (4bpp, from VRAM tile ${L.tileBase}), planes ${L.planeW}x${L.planeH} cells, ${L.h40 ? "H40 (320" : "H32 (256"} pixels wide)`));
  out.push(`${lab}_VRAM_A = ${hx(L.addrA, 4)}`, `${lab}_VRAM_B = ${hx(L.addrB, 4)}`, `${lab}_VRAM_W = ${hx(L.addrW, 4)}`, `${lab}_VRAM_SAT = ${hx(L.addrSat, 4)}`, `${lab}_VRAM_HS = ${hx(L.addrHs, 4)}`, `${lab}_TILES = ${st.tiles.length}`);
  out.push(ALIGN);
  if (E.palette) out.push(s.words(`${lab}_palette`, st.palette.map((c) => GEN9.encode(c)), { title: "CRAM: 4 palettes of 16 colours, 0000BBB0GGG0RRR0 (colour 0 of each is transparent)" }));
  if (E.tiles) {
    out.push(tileData(s, `${lab}_tiles`, st.tiles, st.tilesAsFile, file));
    if (st.tilesAsFile) files[file] = encodeTiles(st.tiles, "gen4");
  }
  const mapOut = (key, name, w, hh) => {
    const m = st.maps[key];
    const words = [];
    for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) words.push(nameEntry((m && y < m.h && x < m.w) ? m.cells[y * m.w + x] : { tile: 0, pal: 0 }, L.tileBase));
    out.push(s.words(`${lab}_${name}`, words, { title: `${name.replace("_", " ")}: ${w}x${hh} name table entries (priority, palette, vflip, hflip, tile)` }));
  };
  if (E.a) mapOut("a", "plane_a", L.planeW, L.planeH);
  if (E.b) mapOut("b", "plane_b", L.planeW, L.planeH);
  if (useW) mapOut("w", "window", L.h40 ? 64 : 32, 32);
  if (E.loader) {
    const regs = vdpRegisters(L);
    const lines = [
      s.comment(`${lab}_load: sets up the VDP and loads the assets. Run with interrupts off (move.w #$2700,sr).`),
      `${lab}_load:`,
      "        lea     VDP_DATA,a0",
      "        lea     VDP_CTRL,a1",
      "        tst.w   (a1)                    ; reset the control port's write pending flag",
      `        lea     ${lab}_regs,a2`,
      `        moveq   #${regs.length - 1},d0`,
      ".reg:",
      "        move.w  (a2)+,(a1)",
      "        dbra    d0,.reg",
      "        moveq   #0,d1",
      `        move.l  #${hx(vdpCommand("vsram", 0), 8)},(a1)    ; VSRAM: no vertical scroll`,
      "        moveq   #40-1,d0",
      ".vs:",
      "        move.w  d1,(a0)",
      "        dbra    d0,.vs",
      `        move.l  #${hx(vdpCommand("vram", L.addrHs), 8)},(a1)    ; H-scroll table: no horizontal scroll`,
      "        move.w  #224-1,d0",
      ".hs:",
      "        move.l  d1,(a0)",
      "        dbra    d0,.hs",
    ];
    if (E.palette) lines.push(`        move.l  #${hx(vdpCommand("cram", 0), 8)},(a1)    ; CRAM from colour 0`, `        lea     ${lab}_palette,a2`, ...copyLoop(".pal", 64, "w"));
    if (E.tiles && st.tiles.length) lines.push(`        move.l  #${hx(vdpCommand("vram", L.tileBase * 32), 8)},(a1)    ; tiles at VRAM ${hx(L.tileBase * 32, 4)}`, `        lea     ${lab}_tiles,a2`, ...copyLoop(".tile", st.tiles.length * 8));
    if (E.a) lines.push(`        move.l  #${hx(vdpCommand("vram", L.addrA), 8)},(a1)    ; plane A`, `        lea     ${lab}_plane_a,a2`, ...copyLoop(".pla", L.planeW * L.planeH / 2));
    if (E.b) lines.push(`        move.l  #${hx(vdpCommand("vram", L.addrB), 8)},(a1)    ; plane B`, `        lea     ${lab}_plane_b,a2`, ...copyLoop(".plb", L.planeW * L.planeH / 2));
    if (useW) lines.push(`        move.l  #${hx(vdpCommand("vram", L.addrW), 8)},(a1)    ; window`, `        lea     ${lab}_window,a2`, ...copyLoop(".win", (L.h40 ? 64 : 32) * 32 / 2));
    lines.push(`        move.w  #${hx(vdpRegisters(L, { display: true })[1], 4)},(a1)    ; display on`, "        rts");
    lines.push(s.words(`${lab}_regs`, regs, { title: "VDP registers $00-$12 (display off while loading)", perLine: 8 }));
    out.push(lines.join("\n"));
  }
  return { source: out.join("\n") + "\n", files };
}

// ============================================================================= sprites

/** A sprite's tiles, in the VDP's order: down each column of cells, then across. */
export function spriteTiles(sp) {
  const W = sp.w * 8, tiles = [];
  for (let cx = 0; cx < sp.w; cx++) {
    for (let cy = 0; cy < sp.h; cy++) {
      const t = new Uint8Array(64);
      for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) t[y * 8 + x] = sp.pixels[(cy * 8 + y) * W + cx * 8 + x] & 15;
      tiles.push(t);
    }
  }
  return tiles;
}

/** Tiles for all sprites (identical sprites share theirs) and each sprite's first tile index. */
export function spriteData(sprites, tileBase = 0) {
  const tiles = [], bases = [], seen = new Map();
  for (const sp of sprites) {
    const key = `${sp.w}x${sp.h}:` + Array.prototype.join.call(sp.pixels, "");
    if (seen.has(key)) { bases.push(seen.get(key)); continue; }
    const base = tileBase + tiles.length;
    seen.set(key, base);
    bases.push(base);
    tiles.push(...spriteTiles(sp));
  }
  return { tiles, bases };
}

/** Sprite attribute table words: 4 per sprite, linked in list order (the first is drawn on top). */
export function satWords(sprites, bases) {
  const out = [];
  sprites.forEach((sp, i) => {
    const link = i + 1 < sprites.length ? i + 1 : 0;
    out.push((sp.y + 128) & 0x3FF, ((((sp.w - 1) & 3) << 2 | ((sp.h - 1) & 3)) << 8) | (link & 0x7F),
      nameEntry({ tile: bases[i], pal: sp.pal, h: sp.hf, v: sp.vf, pri: sp.pri }), (sp.x + 128) & 0x1FF);
  });
  return out;
}

/** Lines where the VDP would drop sprites or pixels. */
export function spriteLineWarnings(sprites, h40 = true) {
  const maxS = h40 ? 20 : 16, maxP = h40 ? 320 : 256, out = [];
  if (sprites.length > (h40 ? 80 : 64)) out.push(`${sprites.length} sprites: the table holds ${h40 ? 80 : 64}`);
  let first = -1, last = -1, worst = 0;
  for (let y = 0; y < 224; y++) {
    const on = sprites.filter((s) => y >= s.y && y < s.y + s.h * 8);
    const px = on.reduce((a, s) => a + s.w * 8, 0);
    if (on.length > maxS || px > maxP) { if (first < 0) first = y; last = y; worst = Math.max(worst, on.length); }
  }
  if (first >= 0) out.push(`lines ${first}-${last}: more than ${maxS} sprites or ${maxP} sprite pixels on a line (up to ${worst} sprites): some will not be drawn`);
  return out;
}

/** The sprite tool's source: { source, files }. */
export function spriteSource(target, st) {
  const s = syntax(target), lab = st.label;
  const { tiles, bases } = spriteData(st.sprites, st.tileBase);
  const out = [], files = {};
  const file = `${lab}_tiles.bin`;
  out.push(s.comment(`${st.sprites.length} sprites, ${tiles.length} tiles from VRAM tile ${st.tileBase} (${hx(st.tileBase * 32, 4)}), table at ${hx(st.addrSat, 4)}`));
  out.push(ALIGN);
  const pals = [...new Set(st.sprites.map((sp) => sp.pal))].sort();
  if (st.emitPalette) for (const p of pals) out.push(s.words(`${lab}_palette${p}`, st.palette.slice(p * 16, p * 16 + 16).map((c) => GEN9.encode(c)), { title: `palette ${p} (CRAM ${hx(p * 32, 2)})` }));
  out.push(tileData(s, `${lab}_tiles`, tiles, st.tilesAsFile, file));
  if (st.tilesAsFile) files[file] = encodeTiles(tiles, "gen4");
  const words = satWords(st.sprites, bases);
  out.push(s.comment("sprite attribute table: Y+128, size (w-1)<<2|(h-1) and link, attributes, X+128"));
  out.push(s.label(`${lab}_sat`));
  st.sprites.forEach((sp, i) => out.push(s.data(words.slice(i * 4, i * 4 + 4), { size: 2, comment: `${i}: ${sp.name || "sprite"} ${sp.w}x${sp.h} at ${sp.x},${sp.y}` })));
  out.push(`${lab}_SPRITES = ${st.sprites.length}`);
  if (st.loader) {
    out.push([
      s.comment(`${lab}_load: loads the sprite tiles${st.emitPalette ? ", palettes" : ""} and the attribute table`),
      `${lab}_load:`,
      "        lea     VDP_DATA,a0",
      "        lea     VDP_CTRL,a1",
      "        move.w  #$8F02,(a1)             ; auto-increment 2",
      ...(st.emitPalette ? pals.flatMap((p) => [`        move.l  #${hx(vdpCommand("cram", p * 32), 8)},(a1)    ; palette ${p}`, `        lea     ${lab}_palette${p},a2`, ...copyLoop(`.pal${p}`, 16, "w")]) : []),
      ...(tiles.length ? [`        move.l  #${hx(vdpCommand("vram", st.tileBase * 32), 8)},(a1)    ; tiles`, `        lea     ${lab}_tiles,a2`, ...copyLoop(".tile", tiles.length * 8)] : []),
      `        move.l  #${hx(vdpCommand("vram", st.addrSat), 8)},(a1)    ; sprite attribute table`,
      `        lea     ${lab}_sat,a2`,
      ...copyLoop(".sat", st.sprites.length * 2),
      "        rts",
    ].join("\n"));
  }
  return { source: out.join("\n") + "\n", files };
}

// ======================================================================= scroll tables

/** A curve made of segments { start, type: const|sine|ramp, value, amp, period, phase, to }. */
export function evalCurve(segs, n, phaseAdd = 0) {
  const list = segs.slice().sort((a, b) => a.start - b.start);
  const out = new Array(n).fill(0);
  for (let i = 0; i < n; i++) {
    let k = -1;
    for (let j = 0; j < list.length; j++) if (list[j].start <= i) k = j;
    if (k < 0) continue;
    const g = list[k], end = k + 1 < list.length ? Math.min(n, list[k + 1].start) : n;
    const t = i - g.start, len = Math.max(1, end - g.start);
    let v = g.value || 0;
    if (g.type === "sine") v += (g.amp || 0) * Math.sin(2 * Math.PI * (t / Math.max(1, g.period || 1) + ((g.phase || 0) + phaseAdd) / 360));
    else if (g.type === "ramp") v += ((g.to || 0) - (g.value || 0)) * (len > 1 ? t / (len - 1) : 0);
    out[i] = Math.round(v);
  }
  return out;
}

/**
 * The tables for a scroll setting. st = { h40, lines, hmode: full|cell|line, vmode: full|column,
 * ha, hb, va, vb (segment lists), phaseAdd }.
 * Returns { hs: words (A, B per entry), hsEntries, vs: words (A, B per column), reg0B }.
 */
export function scrollTables(st, phaseAdd = 0) {
  const lines = st.lines || 224, cols = st.h40 ? 20 : 16;
  const n = st.hmode === "line" ? lines : st.hmode === "cell" ? Math.ceil(lines / 8) : 1;
  const ha = evalCurve(st.ha, n, phaseAdd), hb = evalCurve(st.hb, n, phaseAdd);
  const hs = [];
  for (let i = 0; i < n; i++) hs.push(ha[i] & 0x3FF, hb[i] & 0x3FF);
  const vn = st.vmode === "column" ? cols : 1;
  const va = evalCurve(st.va, vn, phaseAdd), vb = evalCurve(st.vb, vn, phaseAdd);
  const vs = [];
  for (let i = 0; i < vn; i++) vs.push(va[i] & 0x7FF, vb[i] & 0x7FF);
  const reg0B = (st.vmode === "column" ? 4 : 0) | { full: 0, cell: 2, line: 3 }[st.hmode];
  return { hs, hsEntries: n, vs, reg0B };
}

/** Per-line plane offsets for a preview: { hA, hB (per line), vA, vB (per screen column of 16 px) }. */
export function scrollPreviewOffsets(st, phaseAdd = 0) {
  const t = scrollTables(st, phaseAdd), lines = st.lines || 224, cols = st.h40 ? 20 : 16;
  const sx = (v) => (v & 0x200 ? v - 0x400 : v), sy = (v) => (v & 0x400 ? v - 0x800 : v);
  const hA = [], hB = [], vA = [], vB = [];
  for (let y = 0; y < lines; y++) {
    const e = st.hmode === "line" ? y : st.hmode === "cell" ? y >> 3 : 0;
    hA.push(sx(t.hs[e * 2])); hB.push(sx(t.hs[e * 2 + 1]));
  }
  for (let c = 0; c < cols; c++) { const e = st.vmode === "column" ? c : 0; vA.push(sy(t.vs[e * 2])); vB.push(sy(t.vs[e * 2 + 1])); }
  return { hA, hB, vA, vB };
}

/** The scroll tool's source. */
export function scrollSource(target, st) {
  const s = syntax(target), lab = st.label, frames = Math.max(1, st.frames | 0);
  const out = [];
  const t0 = scrollTables(st);
  out.push(s.comment(`scroll tables: H-scroll ${st.hmode === "line" ? "per line" : st.hmode === "cell" ? "per 8-line cell row" : "whole screen"}, V-scroll ${st.vmode === "column" ? "per 16-pixel column" : "whole screen"}${frames > 1 ? `, ${frames} frames (phase +${st.phaseStep} degrees each)` : ""}`));
  out.push(`${lab}_REG0B = ${hx(0x8B00 | t0.reg0B, 4)}               ; VDP register $0B for these modes`);
  out.push(`${lab}_HS_ENTRIES = ${t0.hsEntries}`, `${lab}_VS_ENTRIES = ${t0.vs.length / 2}`);
  out.push(ALIGN);
  for (let f = 0; f < frames; f++) {
    const t = f ? scrollTables(st, f * (st.phaseStep || 0)) : t0;
    const sfx = frames > 1 ? `_${f}` : "";
    out.push(s.words(`${lab}_hscroll${sfx}`, t.hs, { title: f ? null : "H-scroll: plane A, plane B (positive moves the plane right)", perLine: 8 }));
    out.push(s.words(`${lab}_vscroll${sfx}`, t.vs, { title: f ? null : "VSRAM: plane A, plane B (positive moves the plane up)", perLine: 8 }));
  }
  if (st.loader) {
    const hsA = st.addrHs;
    const lines = [
      s.comment(`${lab}_load: a2 = H-scroll table, a3 = V-scroll table (${lab}_hscroll / ${lab}_vscroll${frames > 1 ? "_<frame>" : ""}). Call in vertical blank.`),
      `${lab}_load:`,
      "        lea     VDP_DATA,a0",
      "        lea     VDP_CTRL,a1",
      `        move.w  #${lab}_REG0B,(a1)`,
      "        move.w  #$8F02,(a1)",
    ];
    if (st.hmode === "cell") {
      lines.push(
        `        move.l  #${hx(vdpCommand("vram", hsA), 8)},d1    ; the table at ${hx(hsA, 4)}: every 8th line is read`,
        "        move.l  #$00200000,d2           ; 32 bytes on in the command's address bits",
        `        moveq   #${t0.hsEntries - 1},d0`,
        ".hs:",
        "        move.l  d1,(a1)",
        "        move.l  (a2)+,(a0)              ; plane A, plane B",
        "        add.l   d2,d1",
        "        dbra    d0,.hs",
      );
    } else {
      lines.push(`        move.l  #${hx(vdpCommand("vram", hsA), 8)},(a1)    ; H-scroll table at ${hx(hsA, 4)}`, ...copyLoop(".hs", t0.hsEntries));
    }
    lines.push(`        move.l  #${hx(vdpCommand("vsram", 0), 8)},(a1)    ; VSRAM`, "        movea.l a3,a2", ...copyLoop(".vs", t0.vs.length / 2), "        rts");
    out.push(lines.join("\n"));
  }
  return out.join("\n") + "\n";
}

// =============================================================== YM2612 patches source

/** Equates the sound routines need when the target is the bare 68000 (genesis has them built in). */
function soundEquates(target) {
  if (target === "genesis") return [];
  return ["YM2612 = $A04000", "Z80_BUSREQ = $A11100", "Z80_RESET = $A11200", "PSG = $C00011"];
}

/** ym_init / ym_patch / ym_note / ym_off: 68000 routines for the YM2612. */
export function ymRoutines() {
  return `; ym_init: stops the Z80 for good (the 68000 keeps its bus, so it can reach the YM2612) and
; releases the YM2612's reset.
ym_init:
        move.w  #$100,Z80_BUSREQ
        move.w  #$100,Z80_RESET
.bus:   btst    #0,Z80_BUSREQ
        bne.s   .bus
        rts

; ym_write: d1 = register, d2 = value, a1 = YM2612 (part I) or YM2612+2 (part II).
ym_write:
.busy1: btst    #7,YM2612
        bne.s   .busy1
        move.b  d1,(a1)
.busy2: btst    #7,YM2612
        bne.s   .busy2
        move.b  d2,1(a1)
        rts

; ym_patch: a0 = a patch (30 register/value pairs for channel 1 of a part), d0 = channel 0-5.
ym_patch:
        movem.l d0-d3/a0-a1,-(sp)
        lea     YM2612,a1
        cmp.b   #3,d0
        blo.s   .part1
        subq.b  #3,d0
        addq.l  #2,a1
.part1: moveq   #30-1,d3
.next:  move.b  (a0)+,d1
        add.b   d0,d1
        move.b  (a0)+,d2
        bsr     ym_write
        dbra    d3,.next
        movem.l (sp)+,d0-d3/a0-a1
        rts

; ym_note: d0 = channel 0-5, d1 = block << 11 | F-number (from a note table): plays the note.
ym_note:
        movem.l d0-d4/a1,-(sp)
        move.w  d1,d4
        moveq   #0,d3
        move.b  d0,d3                   ; the key-on channel code: 0-2, 4-6
        lea     YM2612,a1
        cmp.b   #3,d0
        blo.s   .part1
        addq.b  #1,d3
        subq.b  #3,d0
        addq.l  #2,a1
.part1: move.b  d3,d2                   ; key off first
        moveq   #$28,d1
        move.l  a1,-(sp)
        lea     YM2612,a1
        bsr     ym_write
        movea.l (sp)+,a1
        moveq   #-$5C,d1                ; $A4 + channel: block and F-number bits 10-8
        add.b   d0,d1
        move.w  d4,d2
        lsr.w   #8,d2
        bsr     ym_write
        moveq   #-$60,d1                ; $A0 + channel: F-number bits 7-0
        add.b   d0,d1
        move.b  d4,d2
        bsr     ym_write
        lea     YM2612,a1
        moveq   #$28,d1
        move.b  d3,d2
        or.b    #$F0,d2                 ; all four slots on
        bsr     ym_write
        movem.l (sp)+,d0-d4/a1
        rts

; ym_off: d0 = channel 0-5: key off (the note fades with its release rate).
ym_off:
        movem.l d1-d2/a1,-(sp)
        move.b  d0,d2
        cmp.b   #3,d2
        blo.s   .low
        addq.b  #1,d2
.low:   moveq   #$28,d1
        lea     YM2612,a1
        bsr     ym_write
        movem.l (sp)+,d1-d2/a1
        rts`;
}

/** Words block << 11 | F-number for MIDI notes lo..hi. */
export function opnNoteTable(lo, hi, a4 = 440) {
  const out = [];
  for (let n = lo; n <= hi; n++) { const { fnum, block } = fm.opnFnum(noteFreq(n, a4)); out.push((block << 11) | fnum); }
  return out;
}

/** The FM patch tool's source: patches as register/value tables, routines, a note table. */
export function fmPatchSource(target, patches, opts = {}) {
  const s = syntax(target);
  const { routines = true, notes = true, lo = 36, hi = 95, a4 = 440, channel = null } = opts;
  const out = [...soundEquates(target)];
  for (const p of patches) {
    const lab = "fm_" + labelFrom(p.name || "patch");
    const regs = fm.opnPatchRegs(p, channel ?? 0);
    const flat = regs.flatMap(([, r, v]) => [r, v]);
    out.push(s.comment(`YM2612 patch "${p.name}": algorithm ${p.alg}, feedback ${p.fb}, AMS ${p.ams}, FMS ${p.fms}; LFO register $22 = ${hx(fm.opnLfoReg(p))}`));
    out.push(s.comment(channel === null ? "register/value pairs for channel 1 of a part ($30-$9E, $B0, $B4): add the channel (0-2), use part II for 4-6"
      : `register/value pairs for channel ${channel + 1} (write through ${channel >= 3 ? "$A04002/$A04003" : "$A04000/$A04001"})`));
    out.push(s.label(lab));
    out.push(s.data(flat, { size: 1, perLine: 16 }));
  }
  if (notes) {
    out.push(s.comment(`note table: block << 11 | F-number for ${noteName(lo)} to ${noteName(hi)} (YM2612 at ${(fm.OPN_CLOCK / 1e6).toFixed(6)} MHz)`));
    out.push(ALIGN);
    out.push(s.words("fm_notes", opnNoteTable(lo, hi, a4), { perLine: 12 }));
    out.push(`FM_NOTE_FIRST = ${lo}`);
  }
  if (routines) { out.push(ALIGN); out.push(ymRoutines()); }
  return out.join("\n") + "\n";
}

// =============================================================================== DAC

/** Samples (-1..1) -> 8-bit unsigned PCM at outRate (for YM2612 register $2A). */
export function toPcm8(samples, rate, outRate, { gain = 1, normalize: norm = true } = {}) {
  let s = resample(samples, rate, outRate);
  let peak = 0;
  for (const v of s) peak = Math.max(peak, Math.abs(v));
  const k = gain * (norm && peak ? 0.99 / peak : 1);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = Math.max(0, Math.min(255, Math.round(s[i] * k * 127.5 + 128)));
  return out;
}

/** The delay count of dac_play's loop for a rate: 52 + 10 * DELAY cycles a sample. */
export const dacDelay = (rate, clock = M68K_CLOCK) => Math.max(0, Math.round((clock / rate - 52) / 10));
export const dacRate = (delay, clock = M68K_CLOCK) => clock / (52 + 10 * delay);

export function dacSource(target, { label, file, rate, length, routine = true }) {
  const s = syntax(target), d = dacDelay(rate);
  const out = [...soundEquates(target)];
  out.push(s.comment(`${file}: ${length} bytes of 8-bit unsigned PCM at ${rate} Hz (${(length / rate).toFixed(2)} s)`));
  out.push(`${label.toUpperCase()}_LENGTH = ${length}`);
  out.push(`${label.toUpperCase()}_DELAY = ${d}                ; dac_play's delay count for ${rate} Hz (plays at ${dacRate(d).toFixed(0)} Hz)`);
  out.push(s.incbin(label, file));
  out.push(`${label}_end:`);
  out.push(ALIGN);
  if (routine) {
    out.push(`; dac_play: a0 = samples, d0.l = length, d1.w = delay count. Plays through the YM2612 DAC
; with a timed loop of 52 + 10 * delay 68000 cycles a sample (interrupts are off meanwhile).
; The 68000 must hold the Z80's bus, with the YM2612 out of reset (see ym_init).
;       lea     ${label},a0
;       move.l  #${label.toUpperCase()}_LENGTH,d0
;       move.w  #${label.toUpperCase()}_DELAY,d1
;       bsr     dac_play
dac_play:
        movem.l d0-d2/a0-a1,-(sp)
        move.w  sr,-(sp)
        move.w  #$2700,sr
        lea     YM2612,a1
.b1:    btst    #7,(a1)
        bne.s   .b1
        move.b  #$2B,(a1)
.b2:    btst    #7,(a1)
        bne.s   .b2
        move.b  #$80,1(a1)              ; DAC on: it replaces channel 6
.b3:    btst    #7,(a1)
        bne.s   .b3
        move.b  #$2A,(a1)               ; the DAC register stays selected
.next:  move.b  (a0)+,1(a1)             ; 16 cycles
        move.w  d1,d2                   ; 4
.delay: dbra    d2,.delay               ; 10 a loop, 14 out
        subq.l  #1,d0                   ; 8
        bne.s   .next                   ; 10
        move.b  #$2B,(a1)
        nop
        nop
        move.b  #$00,1(a1)              ; DAC off
        move.w  (sp)+,sr
        movem.l (sp)+,d0-d2/a0-a1
        rts`);
  }
  return out.join("\n") + "\n";
}

// ============================================================================= SN76489

/** The Mega Drive's PSG (an SN76489 inside the VDP): register-level, mono. */
export class Sn76489 {
  constructor(rate = fm.OPN_RATE, { gain = 0.12 } = {}) {
    this.rate = rate; this.gain = gain;
    this.tone = [1, 1, 1, 0]; this.vol = [15, 15, 15, 15];
    this.cnt = [0, 0, 0, 0]; this.out = [1, 1, 1, 1];
    this.noise = 0; this.lfsr = 0x8000; this.latch = 0;
    this.acc = 0;
    this.table = Array.from({ length: 16 }, (_, i) => (i === 15 ? 0 : Math.pow(10, -2 * i / 20)));
  }
  write(b) {
    b &= 0xFF;
    if (b & 0x80) {
      this.latch = (b >> 4) & 7;
      const ch = this.latch >> 1;
      if (this.latch & 1) this.vol[ch] = b & 15;
      else if (ch === 3) { this.noise = b & 7; this.lfsr = 0x8000; }
      else this.tone[ch] = (this.tone[ch] & 0x3F0) | (b & 15);
    } else {
      const ch = this.latch >> 1;
      if (this.latch & 1) this.vol[ch] = b & 15;
      else if (ch === 3) { this.noise = b & 7; this.lfsr = 0x8000; }
      else this.tone[ch] = (this.tone[ch] & 15) | ((b & 0x3F) << 4);
    }
  }
  sample() {
    // the counters run at clock / 16
    this.acc += PSG_CLOCK / 16 / this.rate;
    while (this.acc >= 1) {
      this.acc--;
      for (let c = 0; c < 3; c++) {
        if (--this.cnt[c] <= 0) { this.cnt[c] = this.tone[c] || 1; this.out[c] = this.tone[c] <= 1 ? 1 : -this.out[c]; }
      }
      if (--this.cnt[3] <= 0) {
        const nf = this.noise & 3;
        this.cnt[3] = nf === 3 ? (this.tone[2] || 1) : 0x10 << nf;
        this.out[3] = -this.out[3];
        if (this.out[3] > 0) {
          // 16-bit shift register: white noise taps bits 0 and 3; periodic noise just rotates
          const fb = this.noise & 4 ? ((this.lfsr & 1) ^ ((this.lfsr >> 3) & 1)) : this.lfsr & 1;
          this.lfsr = (this.lfsr >> 1) | (fb << 15);
        }
      }
    }
    let m = 0;
    for (let c = 0; c < 3; c++) m += this.out[c] * this.table[this.vol[c]];
    m += ((this.lfsr & 1) ? 1 : -1) * this.table[this.vol[3]];
    return m * this.gain;
  }
}

/** PSG tone period for a frequency (10 bits). */
export const psgPeriod = (f) => Math.max(1, Math.min(1023, Math.round(PSG_CLOCK / (32 * f))));

// ============================================================================= tracker

export const TRACKER_CHANNELS = ["FM 1", "FM 2", "FM 3", "FM 4", "FM 5", "FM 6", "PSG 1", "PSG 2", "PSG 3", "Noise"];

// stream commands, one per byte: $01 rr vv YM part I; $02 rr vv YM part II; $03 vv PSG;
// $80 | n wait n frames (1-127); $00 the end: go on from the loop point
const CMD_END = 0, CMD_YM1 = 1, CMD_YM2 = 2, CMD_PSG = 3;

/** Noise channel: the note's octave picks the shift rate, the instrument white or periodic. */
export function noiseByte(note, inst) {
  const oct = Math.floor(note / 12) - 1;
  const nf = oct >= 5 ? 0 : oct === 4 ? 1 : oct === 3 ? 2 : 3;
  return 0xE0 | ((inst & 1) ? 0 : 4) | nf;
}

/**
 * A tracker song as a register-write stream. song: core tracker song with 10 channels (6 FM,
 * 3 PSG tone, noise); patches: the FM bank. Returns { bytes, loop, frames }.
 */
export function genesisStream(song, patches, { a4 = 440 } = {}) {
  const bytes = [];
  const ym = (part, r, v) => bytes.push(part ? CMD_YM2 : CMD_YM1, r & 0xFF, v & 0xFF);
  const psg = (v) => bytes.push(CMD_PSG, v & 0xFF);
  // set up: LFO off, normal channel 3, DAC off, every key off, PSG silent
  ym(0, 0x22, 0); ym(0, 0x27, 0); ym(0, 0x2B, 0);
  for (let c = 0; c < 6; c++) ym(0, 0x28, fm.opnKeyChannel(c));
  for (let c = 0; c < 4; c++) psg(0x9F | (c << 5));
  const loop = bytes.length;
  const cur = Array.from({ length: 6 }, () => ({ inst: -1, vol: -1 }));
  let lfo = 0, wait = 0;
  const flushWait = () => { while (wait > 0) { const n = Math.min(127, wait); bytes.push(0x80 | n); wait -= n; } };
  const frames = walkSong(song, (frame, events) => {
    const start = bytes.length;
    events.forEach((cell, ci) => {
      if (!cell) return;
      if (ci < 6) {
        const part = ci >= 3 ? 1 : 0, c = ci % 3, key = fm.opnKeyChannel(ci);
        const p = patches[cell.inst] || patches[0];
        if (cell.note === -1) { ym(0, 0x28, key); return; }
        const vol = cell.vol ?? 15;
        if (cell.note === null) {
          if (cell.vol === null || !p || cur[ci].inst < 0) return;
          for (const [pt, r, v] of fm.opnPatchRegs(patches[cur[ci].inst] || p, ci, { tlAdd: (15 - vol) * 4 })) if (r >= 0x40 && r < 0x50) ym(pt, r, v);
          cur[ci].vol = vol;
          return;
        }
        if (!p) return;
        ym(0, 0x28, key);
        if (cur[ci].inst !== cell.inst || cur[ci].vol !== vol) {
          for (const [pt, r, v] of fm.opnPatchRegs(p, ci, { tlAdd: (15 - vol) * 4 })) ym(pt, r, v);
          cur[ci].inst = cell.inst; cur[ci].vol = vol;
        }
        const l = fm.opnLfoReg(p);
        if (l !== lfo && p.lfo) { ym(0, 0x22, l); lfo = l; }
        const { fnum, block } = fm.opnFnum(noteFreq(cell.note, a4));
        ym(part, 0xA4 + c, (block << 3) | (fnum >> 8));
        ym(part, 0xA0 + c, fnum & 0xFF);
        ym(0, 0x28, 0xF0 | key);
      } else {
        const pc = ci - 6;
        if (cell.note === -1) { psg(0x9F | (pc << 5)); return; }
        const att = 15 - (cell.vol ?? 15);
        if (cell.note === null) { if (cell.vol !== null) psg(0x90 | (pc << 5) | att); return; }
        if (pc < 3) {
          const n = psgPeriod(noteFreq(cell.note, a4));
          psg(0x80 | (pc << 5) | (n & 15)); psg((n >> 4) & 0x3F);
        } else psg(noiseByte(cell.note, cell.inst));
        psg(0x90 | (pc << 5) | att);
      }
    });
    if (bytes.length > start && wait) {
      // the writes go before this frame's wait: move them after the pending wait
      const w = bytes.splice(start);
      flushWait();
      bytes.push(...w);
    }
    wait++;
  });
  flushWait();
  bytes.push(CMD_END);
  return { bytes, loop, frames };
}

/**
 * Plays a stream as the 68000 player does (one call a frame) through the emulated chips.
 * Returns { samples, rate }. frames: how many frames to render.
 */
export function renderGenesisStream(bytes, loop, frames, { fps = 60, psgGain = 0.12 } = {}) {
  const ym = new fm.Ym2612({ gain: 0.18 }), psg = new Sn76489(fm.OPN_RATE, { gain: psgGain });
  const per = fm.OPN_RATE / fps;
  const out = new Float32Array(Math.round(per * frames));
  let p = 0, wait = 1, o = 0, guard = 0;
  for (let f = 0; f < frames; f++) {
    if (--wait === 0) {
      for (;;) {
        if (++guard > 1e7) throw new Error("stream does not wait");
        const c = bytes[p++];
        if (c === undefined) { wait = 1 << 30; break; }
        if (c & 0x80) { wait = c & 0x7F || 1; break; }
        if (c === CMD_END) { p = loop; continue; }
        if (c === CMD_PSG) psg.write(bytes[p++]);
        else { ym.write(c === CMD_YM2 ? 1 : 0, bytes[p], bytes[p + 1]); p += 2; }
      }
    }
    const end = Math.round(per * (f + 1));
    for (; o < end; o++) out[o] = Math.max(-1, Math.min(1, ym.sample() + psg.sample()));
  }
  return { samples: out, rate: fm.OPN_RATE };
}

/** The 68000 stream player. */
export function playerRoutines(ram = 0xFFFF00) {
  return `; The sound stream player. snd_init: a0 = a song; then call snd_frame once a frame (in the
; vertical blank interrupt or after waiting for it). Commands: $01 rr vv YM2612 part I, $02 rr vv
; part II, $03 vv PSG, $80+n wait n frames, $00 go back to the loop point.
SND_PTR = ${hx(ram, 6)}
SND_LOOP = ${hx(ram + 4, 6)}
SND_WAIT = ${hx(ram + 8, 6)}

snd_init:
        move.w  #$100,Z80_BUSREQ        ; the Z80 stays stopped: the 68000 keeps its bus
        move.w  #$100,Z80_RESET         ; and the YM2612 comes out of reset
.bus:   btst    #0,Z80_BUSREQ
        bne.s   .bus
        movea.l a0,a1
        adda.w  (a0)+,a1                ; the song starts with the loop point's offset
        move.l  a0,SND_PTR
        move.l  a1,SND_LOOP
        move.w  #1,SND_WAIT
        rts

snd_frame:
        subq.w  #1,SND_WAIT
        bne.s   .done
        movem.l d0-d3/a0-a1,-(sp)
        movea.l SND_PTR,a0
        lea     YM2612,a1
.next:  moveq   #0,d0
        move.b  (a0)+,d0
        bmi.s   .wait
        beq.s   .end
        cmp.b   #3,d0
        beq.s   .psg
        move.b  (a0)+,d1                ; register
        move.b  (a0)+,d2                ; value
        moveq   #0,d3
        cmp.b   #1,d0
        beq.s   .part
        moveq   #2,d3                   ; part II: $A04002/$A04003
.part:  btst    #7,(a1)
        bne.s   .part
        move.b  d1,(a1,d3.w)
.busy:  btst    #7,(a1)
        bne.s   .busy
        move.b  d2,1(a1,d3.w)
        bra.s   .next
.psg:   move.b  (a0)+,PSG
        bra.s   .next
.end:   movea.l SND_LOOP,a0
        bra.s   .next
.wait:  and.w   #$7F,d0
        move.w  d0,SND_WAIT
        move.l  a0,SND_PTR
        movem.l (sp)+,d0-d3/a0-a1
.done:  rts`;
}

/** A song stream as source: the data, and the player if asked. */
export function trackerSource(target, stream, { label = "song", player = true, ram = 0xFFFF00, rows = 0, speed = 0 } = {}) {
  const s = syntax(target);
  const out = [...soundEquates(target)];
  out.push(s.comment(`${label}: ${stream.bytes.length} bytes, ${stream.frames} frames a loop${rows ? ` (${rows} rows of ${speed} frames)` : ""}`));
  out.push(ALIGN);
  out.push(s.label(label));
  out.push(s.line(`dc.w    ${label}_loop-${label}`));
  if (stream.loop) out.push(s.data(stream.bytes.slice(0, stream.loop), { size: 1 }));
  out.push(s.label(`${label}_loop`));
  out.push(s.data(stream.bytes.slice(stream.loop), { size: 1 }));
  out.push(ALIGN);
  if (player) out.push(playerRoutines(ram));
  return out.join("\n") + "\n";
}

// ========================================================================== ROM header

/** The header fields of the genesis platform: directive suffix -> [offset, length]. */
export const HEADER_FIELDS = {
  system: [0x100, 16], copyright: [0x110, 16], domestic_name: [0x120, 48], overseas_name: [0x150, 48],
  serial: [0x180, 14], io: [0x190, 16], sram: [0x1B0, 12], modem: [0x1BC, 12], notes: [0x1C8, 40], region: [0x1F0, 16],
};

const quote = (v) => `"${String(v).replace(/[\\"]/g, "").replace(/[^\x20-\x7E]/g, "")}"`;

/** The ROM header as source: optional vector table, .cartridge and its fields, a start stub. */
export function headerSource(f, { vectors = true, stub = true } = {}) {
  const out = [];
  if (vectors) {
    out.push("        dc.l    $00FFFE00, start        ; initial stack pointer, entry point");
    out.push("        dcb.l   62, exception           ; the other 68000 vectors");
  }
  out.push("        .cartridge                      ; the 256-byte header at $100 (ROM end and checksum are filled in)");
  for (const k of Object.keys(HEADER_FIELDS)) {
    const v = (f[k] ?? "").toString();
    if (v === "") continue;
    out.push(`        .cartridge_${k} ${quote(v.slice(0, HEADER_FIELDS[k][1]))}`);
  }
  if (stub) {
    out.push(`
start:
        move.w  #$2700,sr               ; interrupts off
        move.b  IO_VERSION,d0           ; TMSS: consoles from version 1 on need 'SEGA' written
        andi.b  #$0F,d0
        beq.s   .no_tmss
        move.l  #'SEGA',TMSS
.no_tmss:
        tst.w   VDP_CTRL                ; reset the VDP's control port
.main:  bra.s   .main

exception:
        rte`);
  }
  return out.join("\n") + "\n";
}

// =============================================================================== UI
// Everything below builds DOM, and runs only when a tool is opened.

const DITHERS = [["none", "no dithering"], ["ordered", "ordered dithering"], ["floyd", "Floyd-Steinberg"]];

/** A starting 64-colour CRAM: a grey ramp, then reds, greens and blues (9-bit). */
export function defaultPalette() {
  const out = [];
  for (let p = 0; p < 4; p++) {
    for (let i = 0; i < 16; i++) {
      const v = Math.round(i * 255 / 15);
      const c = p === 0 ? [v, v, v] : p === 1 ? [v, v >> 2, v >> 3] : p === 2 ? [v >> 3, v, v >> 2] : [v >> 3, v >> 2, v];
      out.push(GEN9.snap(i === 0 ? [0, 0, 0] : c));
    }
  }
  return out;
}

/** 64 (or n) colours as swatches with R/G/B sliders on the Mega Drive's 8 levels. */
function paletteEditor(palette, { onchange, columns = 16 } = {}) {
  let sel = 1;
  const info = h("span", { class: "t-dim" });
  const describe = () => `colour ${sel} (palette ${sel >> 4}, index ${sel & 15}${(sel & 15) === 0 ? ": transparent in planes and sprites" : ""}) = ${hx(GEN9.encode(palette[sel]), 4)}`;
  const sw = swatches(palette, { selected: sel, columns, onpick: (i) => { sel = i; sync(); } });
  const sl = ["R", "G", "B"].map((n, k) => slider(0, {
    min: 0, max: 7, oninput: (v) => {
      const c = palette[sel].slice();
      c[k] = Math.round(v * 255 / 7);
      palette[sel] = GEN9.snap(c);
      sw.update(palette, sel); info.textContent = describe();
      onchange && onchange(sel);
    },
  }));
  const sync = () => { const c = palette[sel]; sl.forEach((s, k) => s.set(Math.round(c[k] * 7 / 255))); sw.update(palette, sel); info.textContent = describe(); };
  const el = h("div", {}, sw, row(field("R", sl[0]), field("G", sl[1]), field("B", sl[2])), info);
  el.select = (i) => { sel = i; sync(); };
  el.refresh = sync;
  el.selected = () => sel;
  sync();
  return el;
}

const hexIn = (value, oninput) => text(hx(value, 4), (v) => { const n = parseInt(String(v).replace(/^\$|^0x/i, ""), 16); if (!isNaN(n)) oninput(n); }, { size: 6 });

/** Planes B and A (and the window) of the VDP tool as the screen shows them, at scroll 0. */
export function composeScreen(st) {
  const L = st.layout, W = L.h40 ? 320 : 256, H = 224;
  const img = new ImageData(W, H);
  const pal = st.palette, bg = pal[L.bg] || [0, 0, 0];
  const [w11, w12] = windowRegs(L.window || { mode: "none" });
  const winCols = L.h40 ? 64 : 32;
  const hp = (w11 & 31) * 16, vp = (w12 & 31) * 8;
  const inWindow = (x, y) => (w11 & 0x80 ? x >= hp : x < hp) || (w12 & 0x80 ? y >= vp : y < vp);
  const look = (m, mw, mh, x, y) => {
    if (!m) return 0;
    const cx = (x >> 3) % mw, cy = (y >> 3) % mh;
    const c = m.cells[cy * m.w + cx];
    if (!c) return 0;
    const t = st.tiles[c.tile] || st.tiles[0];
    const fx = c.h ? 7 - (x & 7) : x & 7, fy = c.v ? 7 - (y & 7) : y & 7;
    const v = t[fy * 8 + fx] & 15;
    return v ? ((c.pal & 3) << 4 | v) | (c.pri ? 0x100 : 0) : 0;
  };
  const useW = L.window && L.window.mode !== "none" && st.maps.w;
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const b = look(st.maps.b, L.planeW, L.planeH, x, y);
      const a = useW && inWindow(x, y) ? look(st.maps.w, winCols, 32, x, y) : look(st.maps.a, L.planeW, L.planeH, x, y);
      let c = 0;
      if (a & 0x100) c = a; else if (b & 0x100) c = b; else if (a) c = a; else if (b) c = b;
      const rgb = c ? pal[c & 63] : bg;
      const d = (y * W + x) * 4;
      img.data[d] = rgb[0]; img.data[d + 1] = rgb[1]; img.data[d + 2] = rgb[2]; img.data[d + 3] = 255;
    }
  }
  return img;
}

/** Calls fn when a tab of a ui.tabs() strip is clicked (after it is shown). */
function onTab(wrap, fn) { wrap.firstChild.addEventListener("click", () => setTimeout(fn, 0)); }

const blankPlane = (w, hh) => { const m = emptyMap(w, hh); for (const c of m.cells) c.pri = false; return m; };
const warnLine = (x) => h("div", { style: { color: "var(--warn)" } }, "⚠ " + x);

register({
  id: "gen-vdp",
  name: "VDP tiles, palettes and planes",
  group: "Mega Drive graphics",
  description: "4bpp tiles, 4 palettes of 16 colours, plane A/B and window name tables, image import, and a VDP loading routine",
  targets: ["genesis"],
  open(ctx, root) {
    const L = defaultLayout();
    const st = {
      label: "art", layout: L, tiles: [new Uint8Array(64)], palette: defaultPalette(),
      maps: { a: blankPlane(L.planeW, L.planeH), b: blankPlane(L.planeW, L.planeH), w: blankPlane(64, 32) },
      emit: { palette: true, tiles: true, a: true, b: true, w: true, loader: true }, tilesAsFile: true, editing: "a",
    };
    const screen = pixelCanvas(320, 224, 2);
    const warn = h("div", { class: "t-dim" });
    let out = null;
    const changed = () => {
      screen.put(composeScreen(st));
      const w = layoutWarnings(L, st.tiles.length);
      warn.replaceChildren(...(w.length ? w.map(warnLine) : [h("div", {}, `VRAM layout fine: ${st.tiles.length} tiles at ${hx(L.tileBase * 32, 4)}-${hx((L.tileBase + st.tiles.length) * 32 - 1, 4)}`)]));
    };

    // ---- editor
    const edRoot = h("div");
    const palEd = paletteEditor(st.palette, { onchange: () => { ed.redraw(); changed(); } });
    const ed = new TileEditor(edRoot, {
      tiles: st.tiles, colors: 16, palettes: 4, palette: st.palette, map: st.maps.a, flips: true, maxTiles: 2048,
      onchange: changed, oncolor: (i) => { palEd.select(i); ctx.toast(`Colour ${i}: change it in the Palette tab`); },
    });
    const origDelete = ed.deleteTile.bind(ed);
    ed.deleteTile = (i) => {
      if (ed.tiles.length > 1) for (const k of ["a", "b", "w"]) { const m = st.maps[k]; if (m === ed.map) continue; for (const c of m.cells) { if (c.tile === i) c.tile = 0; else if (c.tile > i) c.tile--; } }
      origDelete(i);
    };
    const setMap = (k) => { st.editing = k; ed.map = st.maps[k]; ed.redraw(); };
    const priAll = (on) => { for (const c of st.maps[st.editing].cells) c.pri = on; changed(); };
    const editPane = h("div", {},
      row(field("Editing", select([["a", "plane A"], ["b", "plane B"], ["w", "window"]], "a", setMap)),
        button("All cells high priority", () => priAll(true)), button("All low", () => priAll(false)),
        button("Clear this map", () => { for (const c of st.maps[st.editing].cells) Object.assign(c, { tile: 0, h: false, v: false, pal: 0, pri: false }); ed.redraw(); changed(); })),
      h("div", { class: "t-dim" }, "Colour 0 of every palette is transparent. Cells keep their priority bit when repainted; high-priority cells of B are drawn over low ones of A."),
      edRoot);

    // ---- import
    const imp = { palettes: 2, first: 0, dither: "none", flips: true, plane: "a", mode: "replace", fit: "crop" };
    const impPreview = pixelCanvas(64, 64, 1);
    const impInfo = h("div", { class: "t-dim" }, "Drop an image here or choose one. Up to 4 palettes of 15 colours (+ transparent): tiles are grouped so each uses one palette.");
    const importImage = async (f) => {
      try {
        let img = await loadImage(f);
        if (imp.fit === "screen") img = scaleImage(img, L.h40 ? 320 : 256, 224);
        const r = vdpImport(img, { palettes: imp.palettes, firstPalette: imp.first, dither: imp.dither, flips: imp.flips });
        let cells = r.cells;
        if (imp.mode === "append" && st.tiles.length > 1) {
          const off = st.tiles.length - 1;
          cells = cells.map((c) => ({ ...c, tile: c.tile ? c.tile + off : 0 }));
          st.tiles.push(...r.tiles.slice(1));
        } else {
          st.tiles.length = 0; st.tiles.push(...r.tiles);
        }
        for (let i = imp.first * 16; i < Math.min(64, (imp.first + imp.palettes) * 16); i++) st.palette[i] = r.palette[i];
        if (r.cols > L.planeW || r.rows > L.planeH) {
          const fit = PLANE_SIZES.find(([w, hh]) => w >= r.cols && hh >= r.rows);
          if (fit) { L.planeW = fit[0]; L.planeH = fit[1]; for (const k of ["a", "b"]) st.maps[k] = resizeMap(st.maps[k], L.planeW, L.planeH); planeSel.value = `${L.planeW}x${L.planeH}`; }
        }
        const m = st.maps[imp.plane];
        for (let y = 0; y < Math.min(r.rows, m.h); y++) for (let x = 0; x < Math.min(r.cols, m.w); x++) m.cells[y * m.w + x] = cells[y * r.cols + x];
        ed.tiles = st.tiles; ed.tile = 0; ed.map = st.maps[st.editing]; ed.redraw();
        palEd.refresh();
        // the conversion on its own
        const W = Math.min(320, r.cols * 8), H = Math.min(224, r.rows * 8);
        const full = composeScreen({ ...st, maps: { a: { w: r.cols, h: r.rows, cells }, b: null, w: null }, layout: { ...L, h40: true, planeW: r.cols, planeH: r.rows, window: { mode: "none" } } });
        const pv = new ImageData(W, H);
        for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) for (let k = 0; k < 4; k++) pv.data[(y * W + x) * 4 + k] = full.data[(y * 320 + x) * 4 + k];
        impPreview.setSize(W, H, 2);
        impPreview.put(pv);
        impInfo.textContent = `${f.name}: ${img.width}x${img.height}, ${r.cols}x${r.rows} cells, ${r.tiles.length} unique tiles (tile 0 blank), now ${st.tiles.length} tiles in all`;
        st.label = labelFrom(f.name); labelIn.value = st.label;
        changed();
      } catch (e) { ctx.toast(`Could not import: ${e.message}`); }
    };
    const importPane = dropTarget(h("div", {},
      row(fileButton("Choose an image…", "image/*", importImage)),
      field("Palettes", select([1, 2, 3, 4], imp.palettes, (v) => { imp.palettes = Number(v); })),
      field("First palette", select([0, 1, 2, 3], 0, (v) => { imp.first = Number(v); })),
      field("Into", select([["a", "plane A"], ["b", "plane B"], ["w", "window"]], "a", (v) => { imp.plane = v; })),
      field("Tiles", select([["replace", "replace all tiles"], ["append", "add after the existing tiles"]], "replace", (v) => { imp.mode = v; })),
      field("Size", select([["crop", "as is (cells beyond the plane are cut)"], ["screen", "scale to the screen"]], "crop", (v) => { imp.fit = v; })),
      field("Dithering", select(DITHERS, "none", (v) => { imp.dither = v; })),
      field("Flipped tiles", checkbox(true, (v) => { imp.flips = v; }, "reuse with H/V flips")),
      impInfo, h("div", { class: "t-scroll" }, impPreview)), importImage);

    // ---- palette
    const palettePane = h("div", {},
      palEd,
      field("Backdrop colour (register 7)", number(L.bg, { min: 0, max: 63, oninput: (v) => { L.bg = Math.max(0, Math.min(63, v | 0)); changed(); } })));

    // ---- layout
    const planeSel = select(PLANE_SIZES.map(([w, hh]) => [`${w}x${hh}`, `${w} x ${hh} cells`]), `${L.planeW}x${L.planeH}`, (v) => {
      const [w, hh] = v.split("x").map(Number);
      L.planeW = w; L.planeH = hh;
      for (const k of ["a", "b"]) st.maps[k] = resizeMap(st.maps[k], w, hh);
      ed.map = st.maps[st.editing]; ed.redraw(); changed();
    });
    const layoutPane = h("div", {},
      field("Screen", select([["h40", "H40: 320 pixels (40 cells)"], ["h32", "H32: 256 pixels (32 cells)"]], "h40", (v) => {
        L.h40 = v === "h40";
        st.maps.w = resizeMap(st.maps.w, L.h40 ? 64 : 32, 32);
        screen.setSize(L.h40 ? 320 : 256, 224, 2);
        if (st.editing === "w") { ed.map = st.maps.w; ed.redraw(); }
        changed();
      })),
      field("Plane size (register $10)", planeSel),
      field("Plane A at (register 2)", hexIn(L.addrA, (n) => { L.addrA = n; changed(); })),
      field("Plane B at (register 4)", hexIn(L.addrB, (n) => { L.addrB = n; changed(); })),
      field("Window at (register 3)", hexIn(L.addrW, (n) => { L.addrW = n; changed(); })),
      field("Sprite table at (register 5)", hexIn(L.addrSat, (n) => { L.addrSat = n; changed(); })),
      field("H-scroll table at (register $0D)", hexIn(L.addrHs, (n) => { L.addrHs = n; changed(); })),
      field("First tile in VRAM", number(L.tileBase, { min: 0, max: 2047, oninput: (v) => { L.tileBase = Math.max(0, v | 0); changed(); } })),
      field("Window (registers $11, $12)", select([["none", "none"], ["top", "top rows"], ["bottom", "rows from"], ["left", "left columns"], ["right", "columns from"]], "none", (v) => { L.window.mode = v; changed(); }),
        number(0, { min: 0, max: 62, oninput: (v) => { L.window.n = Math.max(0, v | 0); changed(); } })),
      field("V-blank interrupt", checkbox(false, (v) => { L.vint = v; }, "enable (register 1 bit 5)")),
      warn);

    // ---- output
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "art"); });
    const getOut = () => vdpSource(ctx.target, st);
    out = fm.filesOutput(ctx, () => getOut().source, () => getOut().files);
    const emitBox = (k, t) => checkbox(st.emit[k], (v) => { st.emit[k] = v; out.refresh(); }, t);
    const outPane = h("div", {},
      field("Label", labelIn, button("Refresh", () => out.refresh())),
      row(emitBox("palette", "palette"), emitBox("tiles", "tiles"), emitBox("a", "plane A"), emitBox("b", "plane B"), emitBox("w", "window (if set up)"), emitBox("loader", "loading routine")),
      field("Tiles as", select([["file", "a project file + .incbin"], ["data", "dc.l data"]], "file", (v) => { st.tilesAsFile = v === "file"; out.refresh(); })),
      out);

    const screenPane = h("div", {}, screen, h("div", { class: "t-dim" }, "Plane B, plane A and the window with their priorities, at scroll 0."));
    const t = tabs([["Tiles & maps", editPane], ["Import image", importPane], ["Palette", palettePane], ["VRAM layout", layoutPane], ["Screen", screenPane], ["Output", outPane]]);
    onTab(t, () => { out.refresh(); changed(); palEd.refresh(); });
    root.append(t);
    changed();
  },
});

// ------------------------------------------------------------------------- sprites UI

const newSprite = (n = 0) => ({ name: `sprite${n}`, w: 2, h: 2, x: 16 + n * 24, y: 16, pal: 0, pri: false, hf: false, vf: false, pixels: new Uint8Array(256) });

function resizeSprite(sp, w, hh) {
  const px = new Uint8Array(w * 8 * hh * 8);
  for (let y = 0; y < Math.min(hh, sp.h) * 8; y++) for (let x = 0; x < Math.min(w, sp.w) * 8; x++) px[y * w * 8 + x] = sp.pixels[y * sp.w * 8 + x];
  sp.w = w; sp.h = hh; sp.pixels = px;
}

register({
  id: "gen-sprites",
  name: "Sprite editor",
  group: "Mega Drive graphics",
  description: "Sprites of 1-4 x 1-4 cells, linked in order: tiles, palettes and the sprite attribute table",
  targets: ["genesis"],
  open(ctx, root) {
    const st = { label: "spr", sprites: [newSprite(0)], cur: 0, palette: defaultPalette(), tileBase: 1024, addrSat: 0xA800, h40: true, tilesAsFile: false, emitPalette: true, loader: true };
    let color = 1;
    const sp = () => st.sprites[st.cur];
    const editor = pixelCanvas(16, 16, 14);
    const screen = pixelCanvas(320, 224, 2);
    const warn = h("div", { class: "t-dim" });
    const list = select([], 0, (v) => { st.cur = Number(v); sync(); });
    const sw = swatches(st.palette.slice(0, 16), { selected: color, columns: 16, size: 20, onpick: (i) => { color = i; drawEditor(); } });
    const palEd = paletteEditor(st.palette, { onchange: () => drawAll() });
    let out = null;

    const drawEditor = () => {
      const s = sp(), pal = st.palette.slice(s.pal * 16, s.pal * 16 + 16), W = s.w * 8;
      const img = new ImageData(W, s.h * 8);
      for (let i = 0; i < s.pixels.length; i++) {
        const v = s.pixels[i], x = i % W, y = Math.floor(i / W);
        const c = v ? pal[v] : (((x >> 2) + (y >> 2)) & 1 ? [40, 46, 38] : [24, 29, 22]);
        img.data[i * 4] = c[0]; img.data[i * 4 + 1] = c[1]; img.data[i * 4 + 2] = c[2]; img.data[i * 4 + 3] = 255;
      }
      editor.setSize(W, s.h * 8, 14);
      editor.put(img);
      sw.update(pal, color);
    };
    const drawScreen = () => {
      const W = st.h40 ? 320 : 256, img = new ImageData(W, 224);
      const bg = st.palette[0];
      const put = (X, Y, c) => { const d = (Y * W + X) * 4; img.data[d] = c[0]; img.data[d + 1] = c[1]; img.data[d + 2] = c[2]; img.data[d + 3] = 255; };
      for (let y = 0; y < 224; y++) for (let x = 0; x < W; x++) put(x, y, bg);
      for (let k = st.sprites.length - 1; k >= 0; k--) {
        const s = st.sprites[k], SW = s.w * 8, SH = s.h * 8;
        for (let y = 0; y < SH; y++) {
          for (let x = 0; x < SW; x++) {
            const v = s.pixels[(s.vf ? SH - 1 - y : y) * SW + (s.hf ? SW - 1 - x : x)];
            const X = s.x + x, Y = s.y + y;
            if (v && X >= 0 && Y >= 0 && X < W && Y < 224) put(X, Y, st.palette[s.pal * 16 + v]);
          }
        }
      }
      const s = sp();
      for (let x = -1; x <= s.w * 8; x++) for (const y of [s.y - 1, s.y + s.h * 8]) { const X = s.x + x; if (X >= 0 && X < W && y >= 0 && y < 224) put(X, y, [125, 255, 79]); }
      screen.setSize(W, 224, 2);
      screen.put(img);
      const { tiles } = spriteData(st.sprites, st.tileBase);
      warn.replaceChildren(h("div", {}, `${st.sprites.length} sprites, ${tiles.length} tiles (${hx(st.tileBase * 32, 4)}-${hx((st.tileBase + tiles.length) * 32 - 1, 4)}). The first sprite in the list is drawn on top.`),
        ...spriteLineWarnings(st.sprites, st.h40).map(warnLine));
    };
    const drawAll = () => { drawEditor(); drawScreen(); if (out) out.refresh(); };

    // the selected sprite's fields: rebuilt on every change of selection
    const props = h("div");
    const buildProps = () => {
      const s = sp();
      const num = (k, min, max) => number(s[k], { min, max, oninput: (v) => { s[k] = Math.max(min, Math.min(max, v | 0)); drawAll(); } });
      const size = (k) => select([1, 2, 3, 4], s[k], (v) => { resizeSprite(s, k === "w" ? Number(v) : s.w, k === "h" ? Number(v) : s.h); drawAll(); });
      props.replaceChildren(
        row(field("Name", text(s.name, (v) => { s.name = v; syncList(); })), field("Cells", size("w"), "x", size("h"))),
        row(field("X", num("x", -128, 383)), field("Y", num("y", -128, 383)), field("Palette", num("pal", 0, 3)),
          checkbox(s.pri, (v) => { s.pri = v; drawAll(); }, "priority"), checkbox(s.hf, (v) => { s.hf = v; drawAll(); }, "flip ⇆"), checkbox(s.vf, (v) => { s.vf = v; drawAll(); }, "flip ⇅")));
    };
    const syncList = () => {
      list.replaceChildren(...st.sprites.map((s, i) => h("option", { value: String(i) }, `${i}: ${s.name} (${s.w}x${s.h})`)));
      list.value = String(st.cur);
    };
    const sync = () => { syncList(); buildProps(); drawAll(); };

    let painting = false;
    const paint = (e) => {
      const s = sp(), [x, y] = editor.pixelAt(e);
      if (x < 0 || y < 0 || x >= s.w * 8 || y >= s.h * 8) return;
      if (e.buttons === 2 || e.button === 2) { color = s.pixels[y * s.w * 8 + x]; drawEditor(); return; }
      if (s.pixels[y * s.w * 8 + x] !== color) { s.pixels[y * s.w * 8 + x] = color; drawAll(); }
    };
    editor.addEventListener("mousedown", (e) => { painting = true; paint(e); });
    editor.addEventListener("mousemove", (e) => { if (painting && e.buttons) paint(e); });
    editor.addEventListener("mouseup", () => { painting = false; });
    editor.addEventListener("contextmenu", (e) => e.preventDefault());

    const move = (d) => {
      const i = st.cur, j = i + d;
      if (j < 0 || j >= st.sprites.length) return;
      [st.sprites[i], st.sprites[j]] = [st.sprites[j], st.sprites[i]];
      st.cur = j; sync();
    };
    const importSprite = async (f) => {
      try {
        const img = await loadImage(f);
        const s = sp();
        resizeSprite(s, Math.max(1, Math.min(4, Math.ceil(img.width / 8))), Math.max(1, Math.min(4, Math.ceil(img.height / 8))));
        const r = vdpImport(fitImage(img, s.w * 8, s.h * 8), { palettes: 1, firstPalette: s.pal, flips: false, keepBlank: false });
        for (let i = 1; i < 16; i++) st.palette[s.pal * 16 + i] = r.palette[s.pal * 16 + i];
        for (let i = 0; i < r.cells.length; i++) {
          const tx = i % r.cols, ty = Math.floor(i / r.cols), t = r.tiles[r.cells[i].tile];
          for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) s.pixels[(ty * 8 + y) * s.w * 8 + tx * 8 + x] = t[y * 8 + x];
        }
        s.name = labelFrom(f.name);
        palEd.refresh(); sync();
      } catch (e) { ctx.toast(`Could not import: ${e.message}`); }
    };

    const getOut = () => spriteSource(ctx.target, st);
    out = fm.filesOutput(ctx, () => getOut().source, () => getOut().files);
    const left = h("div", {},
      row(list, button("New", () => { if (st.sprites.length >= 80) return; st.sprites.push(newSprite(st.sprites.length)); st.cur = st.sprites.length - 1; sync(); }),
        button("Duplicate", () => { const s = sp(); st.sprites.splice(st.cur + 1, 0, { ...s, name: s.name + "_copy", x: s.x + 8, pixels: Uint8Array.from(s.pixels) }); st.cur++; sync(); }),
        button("Delete", () => { if (st.sprites.length > 1) { st.sprites.splice(st.cur, 1); st.cur = Math.min(st.cur, st.sprites.length - 1); sync(); } }),
        button("▲", () => move(-1)), button("▼", () => move(1))),
      props,
      row(dropTarget(h("span", {}, editor), importSprite), h("div", {}, sw, h("div", { class: "t-dim" }, "Left paints, right picks. Colour 0 is transparent."),
        row(fileButton("Import image…", "image/*", importSprite), button("Clear", () => { sp().pixels.fill(0); drawAll(); })))),
      section("Palettes", palEd),
      row(field("First tile in VRAM", number(st.tileBase, { min: 0, max: 2047, oninput: (v) => { st.tileBase = Math.max(0, Math.min(2047, v | 0)); drawAll(); } })),
        field("Table at", hexIn(st.addrSat, (n) => { st.addrSat = n; drawAll(); })),
        field("Screen", select([["h40", "H40"], ["h32", "H32"]], "h40", (v) => { st.h40 = v === "h40"; drawAll(); }))),
    );
    const right = h("div", {},
      screen, warn,
      field("Label", text(st.label, (v) => { st.label = labelFrom(v || "spr"); out.refresh(); })),
      row(checkbox(true, (v) => { st.emitPalette = v; out.refresh(); }, "palettes"), checkbox(true, (v) => { st.loader = v; out.refresh(); }, "loading routine"),
        select([["data", "tiles as dc.l"], ["file", "tiles as a project file"]], "data", (v) => { st.tilesAsFile = v === "file"; out.refresh(); })),
      out);
    root.append(split(left, right));
    sync();
  },
});

// -------------------------------------------------------------------------- scroll UI

const SEG_TYPES = [["const", "constant"], ["sine", "sine"], ["ramp", "ramp"]];

/** A generated plane picture for the scroll preview: front (with holes) or back. */
function testPattern(w, hh, front) {
  const img = { width: w, height: hh, data: new Uint8ClampedArray(w * hh * 4) };
  for (let y = 0; y < hh; y++) {
    for (let x = 0; x < w; x++) {
      let c;
      if (front) {
        const on = ((y >> 4) % 3 === 0) && ((x >> 3) % 5 !== 4);
        c = on ? ((x & 7) === 0 ? [125, 255, 79, 255] : [233, 228, 207, 255]) : [0, 0, 0, 0];
      } else {
        c = ((x >> 4) + (y >> 4)) & 1 ? [24, 64 + ((y >> 1) % 128), 40, 255] : [16, 20, 15 + ((x >> 2) % 64), 255];
      }
      img.data.set(c, (y * w + x) * 4);
    }
  }
  return img;
}

register({
  id: "gen-scroll",
  name: "Scroll table designer",
  group: "Mega Drive graphics",
  description: "Per-line / per-cell H-scroll and per-column V-scroll tables drawn as curves, with a live preview",
  targets: ["genesis"],
  open(ctx, root) {
    const seg = (o) => ({ start: 0, type: "const", value: 0, amp: 16, period: 64, phase: 0, to: 0, ...o });
    const st = {
      label: "scroll", h40: true, lines: 224, hmode: "line", vmode: "full",
      ha: [seg({ type: "sine", amp: 12, period: 48 })], hb: [seg({ type: "ramp", value: 0, to: -64 })],
      va: [seg({})], vb: [seg({})],
      addrHs: 0xAC00, loader: true, frames: 1, phaseStep: 10,
    };
    const planes = { a: testPattern(512, 256, true), b: testPattern(512, 256, false) };
    const screen = pixelCanvas(320, 224, 2);
    const plot = h("canvas", { width: 320, height: 120, class: "t-pixels", style: { width: "320px", height: "120px" } });
    let layer = "ha", anim = false, animPhase = 0, speed = 4, raf = 0;
    let out = null;

    const draw = () => {
      const W = st.h40 ? 320 : 256;
      const o = scrollPreviewOffsets(st, animPhase);
      const img = new ImageData(W, 224);
      const A = planes.a, B = planes.b;
      for (let y = 0; y < 224; y++) {
        for (let x = 0; x < W; x++) {
          const col = Math.min(o.vA.length - 1, x >> 4);
          const ax = ((x - o.hA[y]) % A.width + A.width) % A.width, ay = ((y + o.vA[col]) % A.height + A.height) % A.height;
          let i = (ay * A.width + ax) * 4, d = A.data;
          if (d[i + 3] < 128) {
            const bx = ((x - o.hB[y]) % B.width + B.width) % B.width, by = ((y + o.vB[col]) % B.height + B.height) % B.height;
            i = (by * B.width + bx) * 4; d = B.data;
          }
          const p = (y * W + x) * 4;
          img.data[p] = d[i]; img.data[p + 1] = d[i + 1]; img.data[p + 2] = d[i + 2]; img.data[p + 3] = 255;
        }
      }
      screen.setSize(W, 224, 2);
      screen.put(img);
      // the selected curve
      const g = plot.getContext("2d"), n = layer[0] === "h" ? 224 : (st.h40 ? 20 : 16);
      const vals = evalCurve(st[layer], n, animPhase);
      g.fillStyle = "#181d16"; g.fillRect(0, 0, plot.width, plot.height);
      const lo = Math.min(-16, ...vals), hi = Math.max(16, ...vals);
      const Y = (v) => plot.height - 6 - (v - lo) * (plot.height - 12) / (hi - lo || 1);
      g.strokeStyle = "#2a3127"; g.beginPath(); g.moveTo(0, Y(0)); g.lineTo(plot.width, Y(0)); g.stroke();
      g.strokeStyle = "#7dff4f"; g.beginPath();
      vals.forEach((v, i) => { const x = i * plot.width / n; if (i) g.lineTo(x, Y(v)); else g.moveTo(x, Y(v)); });
      g.stroke();
      g.fillStyle = "#8a8f86"; g.fillText(`${hi}`, 2, 10); g.fillText(`${lo}`, 2, plot.height - 2);
      g.fillStyle = "#f2c14e";
      for (const s of st[layer]) g.fillRect(s.start * plot.width / n, 0, 1, plot.height);
    };
    const changed = () => { draw(); if (out) out.refresh(); };

    const segBox = h("div");
    const buildSegs = () => {
      const max = layer[0] === "h" ? 223 : 19;
      const list = st[layer];
      segBox.replaceChildren(...list.map((s, i) => row(
        h("span", { class: "t-dim" }, layer[0] === "h" ? "from line" : "from column"), number(s.start, { min: 0, max, oninput: (v) => { s.start = Math.max(0, Math.min(max, v | 0)); changed(); } }),
        select(SEG_TYPES, s.type, (v) => { s.type = v; buildSegs(); changed(); }),
        h("span", { class: "t-dim" }, s.type === "ramp" ? "from" : "offset"), number(s.value, { oninput: (v) => { s.value = v; changed(); } }),
        s.type === "sine" ? [h("span", { class: "t-dim" }, "amplitude"), number(s.amp, { oninput: (v) => { s.amp = v; changed(); } }),
          h("span", { class: "t-dim" }, "period"), number(s.period, { min: 1, oninput: (v) => { s.period = Math.max(1, v); changed(); } }),
          h("span", { class: "t-dim" }, "phase°"), number(s.phase, { oninput: (v) => { s.phase = v; changed(); } })] : null,
        s.type === "ramp" ? [h("span", { class: "t-dim" }, "to"), number(s.to, { oninput: (v) => { s.to = v; changed(); } })] : null,
        list.length > 1 ? button("✕", () => { list.splice(i, 1); buildSegs(); changed(); }) : null,
      )), button("Add a split point", () => { const last = list[list.length - 1]; list.push(seg({ start: Math.min(max, (last ? last.start : 0) + (layer[0] === "h" ? 32 : 4)) })); buildSegs(); changed(); }));
    };
    const loadPlane = (k) => async (f) => { try { planes[k] = await loadImage(f); draw(); } catch (e) { ctx.toast(`Could not load: ${e.message}`); } };
    const tick = () => { if (!anim) return; animPhase = (animPhase + speed) % 360; draw(); raf = requestAnimationFrame(tick); };

    out = fm.filesOutput(ctx, () => scrollSource(ctx.target, st));
    const left = h("div", {},
      field("H-scroll", select([["full", "whole screen"], ["cell", "per 8-line cell row"], ["line", "per line"]], st.hmode, (v) => { st.hmode = v; changed(); })),
      field("V-scroll", select([["full", "whole screen"], ["column", "per 16-pixel column"]], st.vmode, (v) => { st.vmode = v; changed(); })),
      field("Screen", select([["h40", "H40 (20 columns)"], ["h32", "H32 (16 columns)"]], "h40", (v) => { st.h40 = v === "h40"; changed(); })),
      field("Curve", select([["ha", "H-scroll, plane A"], ["hb", "H-scroll, plane B"], ["va", "V-scroll, plane A"], ["vb", "V-scroll, plane B"]], layer, (v) => { layer = v; buildSegs(); draw(); })),
      segBox, plot,
      row(fileButton("Plane A image…", "image/*", loadPlane("a")), fileButton("Plane B image…", "image/*", loadPlane("b")), h("span", { class: "t-dim" }, "transparent pixels of A show B")),
      row(checkbox(false, (v) => { anim = v; cancelAnimationFrame(raf); if (v) tick(); else { animPhase = 0; draw(); } }, "animate the phase"),
        h("span", { class: "t-dim" }, "degrees a frame"), number(speed, { oninput: (v) => { speed = v; } })),
    );
    const right = h("div", {}, screen,
      row(field("Label", text(st.label, (v) => { st.label = labelFrom(v || "scroll"); out.refresh(); })),
        field("H-scroll table at", hexIn(st.addrHs, (n) => { st.addrHs = n; out.refresh(); }))),
      row(field("Frames", number(1, { min: 1, max: 64, oninput: (v) => { st.frames = Math.max(1, Math.min(64, v | 0)); out.refresh(); } })),
        field("Phase step°", number(st.phaseStep, { oninput: (v) => { st.phaseStep = v; out.refresh(); } })),
        checkbox(true, (v) => { st.loader = v; out.refresh(); }, "loading routine")),
      out);
    root.append(split(left, right));
    buildSegs();
    draw();
    return () => { anim = false; cancelAnimationFrame(raf); };
  },
});

// ------------------------------------------------------------------- YM2612 patch UI

function preset(name, alg, fb, ops, extra = {}) {
  const p = fm.defaultOpnPatch(name);
  p.alg = alg; p.fb = fb; Object.assign(p, extra);
  p.ops = ops.map((o, i) => ({ ...p.ops[i], ...o }));
  return fm.fixOpnPatch(p);
}

/** The starting YM2612 bank. */
export function defaultFmBank() {
  return [
    preset("bass", 3, 6, [{ mul: 1, tl: 30, d1r: 12, d1l: 2, d2r: 4, rr: 8 }, { mul: 0, tl: 40, d1r: 10, d1l: 3, d2r: 3, rr: 8 }, { mul: 1, tl: 28, d1r: 9, d1l: 3, d2r: 2, rr: 8 }, { mul: 1, tl: 0, d1r: 6, d1l: 2, d2r: 3, rr: 9 }]),
    preset("e.piano", 4, 3, [{ mul: 14, tl: 52, d1r: 14, d1l: 5, d2r: 6, rr: 6 }, { mul: 1, tl: 2, d1r: 7, d1l: 4, d2r: 4, rr: 6 }, { mul: 1, tl: 34, d1r: 8, d1l: 3, d2r: 3, rr: 6 }, { mul: 1, tl: 4, d1r: 6, d1l: 4, d2r: 3, rr: 6, dt: 1 }]),
    preset("brass", 4, 5, [{ mul: 1, tl: 24, ar: 18, d1r: 5, d1l: 1, d2r: 1, rr: 7 }, { mul: 1, tl: 4, ar: 20, d1r: 4, d1l: 1, d2r: 1, rr: 7 }, { mul: 1, tl: 26, ar: 18, d1r: 5, d1l: 1, d2r: 1, rr: 7, dt: 2 }, { mul: 1, tl: 6, ar: 20, d1r: 4, d1l: 1, d2r: 1, rr: 7, dt: 6 }]),
    preset("lead", 4, 5, [{ mul: 2, tl: 30, d1r: 3, d1l: 1, d2r: 0, rr: 7 }, { mul: 1, tl: 2, d1r: 2, d1l: 1, d2r: 0, rr: 7 }, { mul: 1, tl: 30, d1r: 3, d1l: 1, d2r: 0, rr: 7, dt: 3 }, { mul: 1, tl: 6, d1r: 2, d1l: 1, d2r: 0, rr: 7, dt: 7 }], { lfo: 4, fms: 3 }),
    preset("organ", 7, 0, [{ mul: 1, tl: 18, d1r: 0, d1l: 0, d2r: 0, rr: 9 }, { mul: 2, tl: 22, d1r: 0, d1l: 0, d2r: 0, rr: 9 }, { mul: 4, tl: 26, d1r: 0, d1l: 0, d2r: 0, rr: 9 }, { mul: 8, tl: 30, d1r: 0, d1l: 0, d2r: 0, rr: 9 }]),
    preset("bell", 5, 4, [{ mul: 7, tl: 26, d1r: 6, d1l: 6, d2r: 3, rr: 4 }, { mul: 2, tl: 8, d1r: 5, d1l: 8, d2r: 3, rr: 4 }, { mul: 5, tl: 10, d1r: 4, d1l: 8, d2r: 3, rr: 4 }, { mul: 3, tl: 10, d1r: 4, d1l: 8, d2r: 3, rr: 4 }]),
  ];
}

let BANK = null;
/** The YM2612 bank shared by the patch editor and the tracker (kept in the browser's storage). */
export function fmBank() {
  if (!BANK) BANK = fm.patchBank("necro.genesis.fm", defaultFmBank, fm.fixOpnPatch);
  return BANK;
}

const DT_NAMES = [[0, "0"], [1, "+1"], [2, "+2"], [3, "+3"], [5, "-1"], [6, "-2"], [7, "-3"]];
const SSG_NAMES = [[0, "off"], [8, "8: \\\\\\\\"], [9, "9: \\___"], [10, "10: \\/\\/"], [11, "11: \\‾‾‾"], [12, "12: ////"], [13, "13: /‾‾‾"], [14, "14: /\\/\\"], [15, "15: /___"]];

register({
  id: "gen-fm",
  name: "YM2612 FM patch editor",
  group: "Mega Drive sound",
  description: "4-operator YM2612 patches with live preview, TFI/DMP import, register tables, a write routine and a note table",
  targets: ["genesis", "68000"],
  open(ctx, root) {
    const bank = fmBank();
    let cur = 0, hold = 0.6, chord = false;
    const opt = { all: false, routines: true, notes: true, lo: 36, hi: 95, channel: null };
    const scope = fm.scopeCanvas(360, 60);
    const diagram = h("canvas", { width: 300, height: 120, class: "t-pixels", style: { width: "300px", height: "120px" } });
    const p = () => bank.patches[cur];
    let out = null, saveTimer = 0;
    const touched = () => {
      clearTimeout(saveTimer); saveTimer = setTimeout(() => bank.save(), 300);
      fm.drawAlgorithm(diagram, fm.OPN_ALGORITHMS[p().alg]);
      if (out) out.refresh();
    };
    const playNote = (n) => {
      const r = fm.renderOpnPatch(p(), chord ? [n, n + 4, n + 7] : [n], { hold, release: 0.8 });
      fm.drawScope(scope, r.samples);
      play(r.samples, r.rate);
    };
    const bankSel = select([], 0, (v) => { cur = Number(v); build(); });
    const syncBank = () => { bankSel.replaceChildren(...bank.patches.map((q, i) => h("option", { value: String(i) }, `${i}: ${q.name}`))); bankSel.value = String(cur); };
    const editor = h("div");
    const sl = (obj, k, max, label) => field(label, slider(obj[k], { min: 0, max, oninput: (v) => { obj[k] = v; touched(); } }));
    const build = () => {
      const q = p();
      syncBank();
      const carriers = fm.OPN_ALGORITHMS[q.alg].carriers;
      const ops = q.ops.map((o, i) => section(`S${i + 1}${carriers.includes(i + 1) ? " (carrier)" : ""}`,
        sl(o, "mul", 15, "MUL"),
        field("DT", select(DT_NAMES, o.dt === 4 ? 0 : o.dt, (v) => { o.dt = Number(v); touched(); })),
        sl(o, "tl", 127, "TL"),
        sl(o, "ar", 31, "AR"), sl(o, "d1r", 31, "D1R"), sl(o, "d1l", 15, "D1L"), sl(o, "d2r", 31, "D2R"), sl(o, "rr", 15, "RR"),
        sl(o, "rs", 3, "RS"),
        field("AM", checkbox(!!o.am, (v) => { o.am = v ? 1 : 0; touched(); }, "LFO tremolo")),
        field("SSG-EG", select(SSG_NAMES, o.ssg & 8 ? o.ssg : 0, (v) => { o.ssg = Number(v); touched(); }))));
      editor.replaceChildren(
        row(field("Name", text(q.name, (v) => { q.name = v || "patch"; syncBank(); touched(); })),
          field("Algorithm", select([0, 1, 2, 3, 4, 5, 6, 7], q.alg, (v) => { q.alg = Number(v); build(); })),
          field("Feedback", select([0, 1, 2, 3, 4, 5, 6, 7], q.fb, (v) => { q.fb = Number(v); touched(); }))),
        row(field("LFO ($22)", select([[0, "off"], ...fm.OPN_LFO_HZ.map((f, i) => [i + 1, `${f} Hz`])], q.lfo, (v) => { q.lfo = Number(v); touched(); })),
          field("AMS", select([[0, "0"], [1, "1.4 dB"], [2, "5.9 dB"], [3, "11.8 dB"]], q.ams, (v) => { q.ams = Number(v); touched(); })),
          field("FMS", select([[0, "0"], [1, "3.4 cents"], [2, "6.7 cents"], [3, "10 cents"], [4, "14 cents"], [5, "20 cents"], [6, "40 cents"], [7, "80 cents"]], q.fms, (v) => { q.fms = Number(v); touched(); })),
          field("Pan", select([[3, "L+R"], [2, "L"], [1, "R"]], q.pan ?? 3, (v) => { q.pan = Number(v); touched(); }))),
        h("div", { style: { display: "grid", gridTemplateColumns: "repeat(4, minmax(0, 1fr))", gap: "6px" } }, ...ops));
      touched();
    };
    const importPatch = async (f) => {
      try {
        const b = await readBytes(f), name = labelFrom(f.name);
        const q = /\.dmp$/i.test(f.name) ? fm.parseDmp(b, name) : fm.parseTfi(b, name);
        bank.patches.push(q); cur = bank.patches.length - 1; build();
        ctx.toast(`Imported ${f.name}`);
      } catch (e) { ctx.toast(`Could not import ${f.name}: ${e.message}`); }
    };
    out = fm.filesOutput(ctx, () => fmPatchSource(ctx.target, opt.all ? bank.patches : [p()], opt));
    const top = h("div", {},
      row(bankSel,
        button("New", () => { bank.patches.push(fm.defaultOpnPatch(`patch${bank.patches.length}`)); cur = bank.patches.length - 1; build(); }),
        button("Duplicate", () => { bank.patches.push(fm.fixOpnPatch(JSON.parse(JSON.stringify({ ...p(), name: p().name + "_copy" })))); cur = bank.patches.length - 1; build(); }),
        button("Delete", () => { if (bank.patches.length > 1) { bank.patches.splice(cur, 1); cur = Math.min(cur, bank.patches.length - 1); build(); } }),
        fileButton("Import TFI / DMP…", ".tfi,.dmp", importPatch),
        button("Export TFI", () => download(`${labelFrom(p().name)}.tfi`, fm.makeTfi(p()))),
        button("Reset bank", () => { bank.patches.splice(0, bank.patches.length, ...defaultFmBank()); cur = 0; build(); })),
      row(diagram, h("div", {},
        fm.pianoKeys(playNote),
        row(checkbox(false, (v) => { chord = v; }, "major chord (3 channels)"), h("span", { class: "t-dim" }, "hold (s)"), number(hold, { min: 0.05, max: 5, step: 0.05, oninput: (v) => { hold = Math.max(0.05, v || 0.05); } }), button("■", () => stop())),
        scope)),
      editor);
    const outPane = h("div", {},
      row(checkbox(false, (v) => { opt.all = v; out.refresh(); }, "every patch in the bank"),
        checkbox(true, (v) => { opt.routines = v; out.refresh(); }, "routines (ym_init, ym_patch, ym_note, ym_off)"),
        checkbox(true, (v) => { opt.notes = v; out.refresh(); }, "note table")),
      row(field("Registers for", select([["", "channel 1 of a part (add the channel)"], ...[0, 1, 2, 3, 4, 5].map((c) => [c, `channel ${c + 1}`])], "", (v) => { opt.channel = v === "" ? null : Number(v); out.refresh(); })),
        field("Notes from", number(opt.lo, { min: 0, max: 127, oninput: (v) => { opt.lo = Math.max(0, Math.min(127, v | 0)); out.refresh(); } })),
        field("to", number(opt.hi, { min: 0, max: 127, oninput: (v) => { opt.hi = Math.max(opt.lo, Math.min(127, v | 0)); out.refresh(); } }))),
      out);
    const t = tabs([["Patch", top], ["Output", outPane]]);
    onTab(t, () => out.refresh());
    root.append(t);
    build();
    return () => { stop(); clearTimeout(saveTimer); bank.save(); };
  },
});

// --------------------------------------------------------------------------- DAC UI

register({
  id: "gen-dac",
  name: "DAC sample converter",
  group: "Mega Drive sound",
  description: "WAV (or any sound file) to 8-bit unsigned PCM for the YM2612 DAC, with preview and a playback routine",
  targets: ["genesis", "68000"],
  open(ctx, root) {
    const st = { samples: null, rate: 0, name: "sample.wav", label: "sample", outRate: 11025, gain: 1, normalize: true, from: 0, to: 0 };
    const scope = fm.scopeCanvas(420, 70);
    const info = h("div", { class: "t-dim" }, "Drop a WAV file here or choose a sound file.");
    let pcm = new Uint8Array(0), out = null;
    const asFloat = () => Float32Array.from(pcm, (v) => (v - 128) / 128);
    const convert = () => {
      if (!st.samples) { pcm = new Uint8Array(0); if (out) out.refresh(); return; }
      const a = Math.max(0, Math.floor(st.from * st.rate)), b = st.to > 0 ? Math.min(st.samples.length, Math.floor(st.to * st.rate)) : st.samples.length;
      pcm = toPcm8(st.samples.subarray(Math.min(a, st.samples.length - 1), Math.max(a + 1, b)), st.rate, st.outRate, { gain: st.gain, normalize: st.normalize });
      fm.drawScope(scope, asFloat());
      const d = dacDelay(st.outRate);
      info.textContent = `${st.name}: ${st.samples.length} samples at ${st.rate} Hz -> ${pcm.length} bytes at ${st.outRate} Hz (${(pcm.length / st.outRate).toFixed(2)} s). Delay count ${d}: the loop plays at ${dacRate(d).toFixed(0)} Hz.`;
      if (out) out.refresh();
    };
    const load = async (f) => {
      try {
        const bytes = await readBytes(f);
        let r;
        try { r = parseWav(bytes); } catch (e) { r = await decodeFile(f); }
        st.samples = r.samples; st.rate = r.rate; st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label;
        convert();
      } catch (e) { ctx.toast(`Could not read ${f.name}: ${e.message}`); }
    };
    const file = () => `${st.label}.pcm`;
    out = fm.filesOutput(ctx, () => dacSource(ctx.target, { label: st.label, file: file(), rate: st.outRate, length: pcm.length }), () => (pcm.length ? { [file()]: pcm } : {}));
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "sample"); out.refresh(); });
    const rateIn = number(st.outRate, { min: 1000, max: 44100, oninput: (v) => { st.outRate = Math.max(1000, Math.min(44100, v | 0)); convert(); } });
    const rates = [4000, 6000, 8000, 10000, 11025, 13000, 16000, 17500, 20000, 22050, 26000, 32000];
    const left = h("div", {},
      row(fileButton("Choose a sound…", "audio/*,.wav", load)), info,
      field("Rate (Hz)", select(rates, st.outRate, (v) => { st.outRate = Number(v); rateIn.value = v; convert(); }), rateIn),
      field("Gain", slider(1, { min: 0.1, max: 4, step: 0.05, format: (v) => `x${Number(v).toFixed(2)}`, oninput: (v) => { st.gain = v; convert(); } })),
      field("Normalise", checkbox(true, (v) => { st.normalize = v; convert(); }, "to the full 8 bits")),
      field("From (s)", number(0, { min: 0, step: 0.01, oninput: (v) => { st.from = Math.max(0, v || 0); convert(); } })),
      field("To (s, 0: the end)", number(0, { min: 0, step: 0.01, oninput: (v) => { st.to = Math.max(0, v || 0); convert(); } })),
      row(button("▶ Original", () => st.samples && play(st.samples, st.rate)),
        button("▶ Converted", () => pcm.length && play(asFloat(), st.outRate), true),
        button("■", () => stop()),
        button("Download WAV", () => pcm.length && download(`${st.label}_${st.outRate}.wav`, makeWav(asFloat(), st.outRate)))),
      scope,
      field("Label", labelIn));
    root.append(dropTarget(split(left, out), load));
    return () => stop();
  },
});

// ------------------------------------------------------------------------ tracker UI

/** A short song for the tracker to start with. */
export function demoSong() {
  const s = emptySong(10, 32, 6);
  const bass = [36, 36, 43, 36, 41, 41, 43, 46];
  bass.forEach((n, i) => { s.channels[0][i * 4] = { note: n, inst: 0, vol: null }; s.channels[0][i * 4 + 3] = { note: -1, inst: 0, vol: null }; });
  [[0, 60], [8, 63], [16, 65], [24, 67]].forEach(([r, n]) => { s.channels[1][r] = { note: n, inst: 1, vol: 12 }; s.channels[2][r] = { note: n + 7, inst: 1, vol: 10 }; });
  for (let r = 0; r < 32; r += 2) s.channels[9][r] = { note: r % 8 === 4 ? 72 : 96, inst: 0, vol: r % 8 === 4 ? 13 : 8 };
  for (let r = 0; r < 32; r += 4) s.channels[6][r + 1] = { note: 84 + (r % 12), inst: 0, vol: 9 };
  return s;
}

register({
  id: "gen-tracker",
  name: "Tracker (YM2612 + PSG)",
  group: "Mega Drive sound",
  description: "6 FM channels with your patches, 3 PSG tones and noise: a register-write stream and a 68000 player",
  targets: ["genesis", "68000"],
  open(ctx, root) {
    const bank = fmBank();
    let song = null;
    try { const raw = globalThis.localStorage && globalThis.localStorage.getItem("necro.genesis.song"); if (raw) song = JSON.parse(raw).song; } catch (e) { song = null; }
    if (!song || !song.channels || song.channels.length !== 10) song = demoSong();
    const opt = { label: "song", player: true, ram: 0xFFFF00 };
    const info = h("div", { class: "t-dim" });
    let out = null;
    const stream = () => genesisStream(song, bank.patches);
    const save = () => { try { globalThis.localStorage && globalThis.localStorage.setItem("necro.genesis.song", JSON.stringify({ song })); } catch (e) { /* storage full */ } };
    const refresh = () => { const s = stream(); info.textContent = `${s.bytes.length} bytes of stream, ${s.frames} frames a loop (${(s.frames / 60).toFixed(2)} s at 60 Hz).`; if (out) out.refresh(); };
    const trRoot = h("div");
    const tr = new Tracker(trRoot, {
      channels: TRACKER_CHANNELS, instruments: bank.patches.map((p) => p.name), song, noteRange: [12, 107],
      render: (sg) => { const s = genesisStream(sg, bank.patches); return renderGenesisStream(s.bytes, s.loop, s.frames); },
      onchange: () => { save(); refresh(); },
    });
    out = fm.filesOutput(ctx, () => trackerSource(ctx.target, stream(), { ...opt, rows: song.rows, speed: song.speed }));
    root.append(h("div", {},
      row(button("Reload patches", () => tr.setInstruments(bank.patches.map((p) => p.name))),
        button("Clear song", () => { song.channels = emptySong(10, song.rows, song.speed).channels; tr.changed(); }),
        button("Demo song", () => { const d = demoSong(); song.channels = d.channels; song.speed = d.speed; tr.resize(d.rows); })),
      h("div", { class: "t-dim" }, "FM channels play the bank's patches (edit them in the YM2612 patch editor, then Reload patches); the volume column lowers the carriers 3 dB a step. PSG: square tones from A2 up. Noise: the octave picks the rate (5 and up high, 4, 3, 2 and down follow PSG 3's pitch); even instruments are white noise, odd ones periodic."),
      trRoot, info,
      row(field("Label", text(opt.label, (v) => { opt.label = labelFrom(v || "song"); out.refresh(); })),
        checkbox(true, (v) => { opt.player = v; out.refresh(); }, "player routines (snd_init, snd_frame)"),
        field("Player RAM", hexIn(opt.ram, (n) => { opt.ram = n; out.refresh(); }))),
      out));
    refresh();
    return () => stop();
  },
});

// ------------------------------------------------------------------------- header UI

register({
  id: "gen-header",
  name: "ROM header builder",
  group: "Mega Drive cartridge",
  description: "The vector table, the .cartridge header directives and a TMSS-safe start",
  targets: ["genesis"],
  open(ctx, root) {
    const f = { system: "SEGA MEGA DRIVE", copyright: "(C)NECR 2026.DEC", domestic_name: "NECROASSEMBLER DEMO", overseas_name: "NECROASSEMBLER DEMO", serial: "GM 00000000-00", io: "J", sram: "", modem: "", notes: "", region: "JUE" };
    const opt = { vectors: true, stub: true };
    const out = fm.filesOutput(ctx, () => headerSource(f, opt));
    const labels = { system: "System", copyright: "Copyright", domestic_name: "Domestic name", overseas_name: "Overseas name", serial: "Serial", io: "Devices", sram: "SRAM", modem: "Modem", notes: "Notes", region: "Regions" };
    const left = h("div", {},
      ...Object.keys(HEADER_FIELDS).map((k) => field(`${labels[k]} (${HEADER_FIELDS[k][1]})`, text(f[k], (v) => { f[k] = v.slice(0, HEADER_FIELDS[k][1]); out.refresh(); }, { maxlength: String(HEADER_FIELDS[k][1]) }))),
      h("div", { class: "t-dim" }, "Devices: J 3-button pad, 6 6-button pad, M mouse, K keyboard. Regions: J Japan, U Americas, E Europe. The ROM end and checksum are filled in when the program assembles."),
      row(checkbox(true, (v) => { opt.vectors = v; out.refresh(); }, "vector table"), checkbox(true, (v) => { opt.stub = v; out.refresh(); }, "start stub (TMSS)")));
    root.append(split(left, out));
  },
});
