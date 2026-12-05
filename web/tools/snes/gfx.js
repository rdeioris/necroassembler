// Super Nintendo graphics: the pure functions behind the SNES tools (no DOM, tested under node).
//
// Formats relied on here (see fullsnes / anomie's register docs):
//  - CGRAM: 256 words of 0BBBBBGGGGGRRRRR (BGR555).
//  - BG tiles: 2/4/8bpp planar, bitplanes in pairs (TILE_FORMATS snes2/snes4/snes8).
//  - BG map entry: vhopppcc cccccccc = vflip, hflip, priority, palette (3 bits), tile (10 bits).
//    A 32x32 screen is 1024 words; larger maps are 2 or 4 such screens one after another
//    (64x32: left, right; 32x64: top, bottom; 64x64: TL, TR, BL, BR). BGnSC = aaaaaass with
//    the map's VRAM word address / $400 in aaaaaa and the size in ss.
//  - BG12NBA / BG34NBA: a nibble per layer, the tiles' VRAM word address / $1000.
//  - Mode 7: VRAM words hold the 128x128 map in their low bytes and 256 tiles of 64 linear
//    8-bit pixels in their high bytes (word w: map[w] | pixel[w] << 8).
//  - HDMA tables (direct mode): a line-count byte, then data. 1-$7F: write once and wait that
//    many lines; $81-$FF: a write on each of the (count & $7F) lines, the data for each one
//    after the other. A 0 count ends the table. DMAPx: bit 7 direction (0 = to the PPU), bit 6
//    indirect, bits 0-2 the transfer mode (0: 1 register, 1: 2 registers, 2: 1 register twice,
//    3: 2 registers twice each, 4: 4 registers).

import { COLOR_FORMATS, medianCut, colorDistance, remap, fitImage, blankImage } from "../image.js";
import { TILE_FORMATS, cutTiles, dedupe, encodeTiles } from "../tiles.js";
import { packWords } from "../core.js";

export const BGR = COLOR_FORMATS.bgr555;
export const snap = BGR.snap;

/** Bits a pixel of each background layer, by BG mode (mode 7 is its own format). */
export const MODE_DEPTHS = { 0: [2, 2, 2, 2], 1: [4, 4, 2], 2: [4, 4], 3: [8, 4], 4: [8, 2], 5: [4, 2], 6: [4], 7: [8] };

/**
 * What a layer of a mode can use: bpp, tile format, colours a tile, sub-palettes, the first CGRAM
 * entry of its palettes. In mode 0 every layer has its own 32 colours (BG1 0-31, BG2 32-63…).
 */
export function layerInfo(mode, layer) {
  const bpp = (MODE_DEPTHS[mode] || [])[layer];
  if (!bpp) return null;
  const colors = 1 << bpp;
  return {
    bpp, colors,
    format: mode === 7 ? "mode7" : `snes${bpp}`,
    palettes: bpp === 8 ? 1 : 8,
    cgramBase: mode === 0 ? layer * 32 : 0,
  };
}

// ---------------------------------------------------------------------------- tilemaps

/** A map cell -> its 16-bit entry. */
export function mapEntry(c) {
  return ((c.v ? 1 : 0) << 15) | ((c.h ? 1 : 0) << 14) | ((c.prio ? 1 : 0) << 13) | (((c.pal || 0) & 7) << 10) | (c.tile & 0x3FF);
}

export function parseEntry(e) {
  return { tile: e & 0x3FF, pal: (e >> 10) & 7, prio: !!(e & 0x2000), h: !!(e & 0x4000), v: !!(e & 0x8000) };
}

/** BGnSC's size bits for a map of w x h tiles. */
export const MAP_SIZES = { "32x32": 0, "64x32": 1, "32x64": 2, "64x64": 3 };

/** Map cells (row by row, w x h) -> entries in VRAM order, a 32x32 screen after another. */
export function mapToVram(cells, w, h) {
  const out = [];
  for (let sy = 0; sy < h / 32; sy++) {
    for (let sx = 0; sx < w / 32; sx++) {
      for (let y = 0; y < 32; y++) for (let x = 0; x < 32; x++) out.push(mapEntry(cells[(sy * 32 + y) * w + sx * 32 + x]));
    }
  }
  return out;
}

/** Cells of a wT x hT picture placed at the top left of a w x h map, the rest `fill`. */
export function placeCells(cells, wT, hT, w, h, fill = { tile: 0, h: false, v: false, pal: 0, prio: false }) {
  const out = [];
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) out.push(x < wT && y < hT ? { ...cells[y * wT + x] } : { ...fill });
  }
  return out;
}

/** BGnSC for a map at a VRAM word address. */
export const bgsc = (mapVram, size) => (((mapVram >> 10) & 0x3F) << 2) | (MAP_SIZES[size] ?? size);

// -------------------------------------------------------------------- image conversion

function tileColorCounts(img, w, tx, ty) {
  const m = new Map();
  for (let y = 0; y < 8; y++) {
    for (let x = 0; x < 8; x++) {
      const i = ((ty * 8 + y) * w + tx * 8 + x) * 4;
      if (img.data[i + 3] < 128) continue;
      const k = (img.data[i] << 16) | (img.data[i + 1] << 8) | img.data[i + 2];
      m.set(k, (m.get(k) || 0) + 1);
    }
  }
  return m;
}

const rgbOf = (k) => [(k >> 16) & 255, (k >> 8) & 255, k & 255];

function tileError(counts, pal) {
  let e = 0;
  for (const [k, n] of counts) {
    const c = rgbOf(k);
    let bd = Infinity;
    for (const p of pal) { const d = colorDistance(p, c); if (d < bd) bd = d; }
    e += bd * n;
  }
  return e;
}

function paletteFor(countsList, n) {
  // weighted colour list for medianCut (capped so big groups stay quick)
  const total = new Map();
  for (const m of countsList) for (const [k, c] of m) total.set(k, (total.get(k) || 0) + c);
  if (total.size <= n) return [...total.keys()].map(rgbOf).map(snap);
  const list = [];
  let sum = 0;
  for (const c of total.values()) sum += c;
  const scale = Math.min(1, 40000 / sum);
  for (const [k, c] of total) { const r = Math.max(1, Math.round(c * scale)); for (let i = 0; i < r; i++) list.push(rgbOf(k)); }
  const pal = medianCut(list, n).map(snap);
  // medianCut can return duplicates after snapping: keep them distinct where possible
  return [...new Map(pal.map((c) => [c.join(","), c])).values()];
}

/**
 * Groups tiles into `count` palettes of `n` colours: a greedy first pass (tiles with the most
 * colours first, each into the palette it adds fewest colours to), then a few rounds of
 * recomputing each palette (median cut of its tiles) and moving every tile to the palette
 * that draws it with the least error.
 */
export function assignPalettes(counts, n, count) {
  const sets = Array.from({ length: count }, () => new Set());
  const group = new Array(counts.length).fill(0);
  const order = counts.map((m, i) => i).sort((a, b) => counts[b].size - counts[a].size);
  for (const t of order) {
    const keys = [...counts[t].keys()];
    if (!keys.length) continue;
    let best = 0, bestAdd = Infinity, bestFit = false;
    sets.forEach((s, p) => {
      const add = keys.filter((k) => !s.has(k)).length;
      const fit = s.size + add <= n;
      // prefer fitting palettes, then fewest new colours, then emptier ones
      if ((fit && !bestFit) || (fit === bestFit && (add < bestAdd || (add === bestAdd && s.size < sets[best].size)))) {
        best = p; bestAdd = add; bestFit = fit;
      }
    });
    group[t] = best;
    for (const k of keys) sets[best].add(k);
  }
  let pals = sets.map((s, p) => paletteFor(counts.filter((_, t) => group[t] === p), n));
  for (let round = 0; round < 4; round++) {
    let moved = 0;
    counts.forEach((m, t) => {
      if (!m.size) return;
      let best = group[t], be = Infinity;
      pals.forEach((pal, p) => { if (!pal.length) return; const e = tileError(m, pal); if (e < be) { be = e; best = p; } });
      if (best !== group[t]) { group[t] = best; moved++; }
    });
    pals = pals.map((old, p) => { const members = counts.filter((_, t) => group[t] === p); return members.length ? paletteFor(members, n) : old; });
    if (!moved) break;
  }
  return { group, palettes: pals };
}

/**
 * An image -> SNES background tiles, palettes and map.
 * opts: bpp (2, 4, 8), palettes (sub-palettes to use, 1-8), firstPalette (0-7: the map's palette
 * field of the first one), dither, flips (dedupe flipped tiles), blank (keep tile 0 blank),
 * tileBase (number of the first tile), prio (priority bit), backdrop ([r,g,b] for colour 0).
 * Colour 0 of every sub-palette is transparent, so a tile has colors - 1 colours of its own.
 * Returns { tiles, palette ([r,g,b], palettes * colours, from firstPalette), cells, wT, hT, warnings }.
 */
export function convertImage(img, opts = {}) {
  const { bpp = 4, palettes = 8, firstPalette = 0, dither = "none", flips = true, blank = true, tileBase = 0, prio = false, backdrop = [0, 0, 0] } = opts;
  const colors = 1 << bpp;
  const wT = Math.ceil(img.width / 8), hT = Math.ceil(img.height / 8);
  const w = wT * 8, h = hT * 8;
  const src = fitImage(img, w, h);
  // snap to 15-bit colour first: colours the SNES cannot tell apart count once
  for (let i = 0; i < w * h; i++) {
    const c = snap([src.data[i * 4], src.data[i * 4 + 1], src.data[i * 4 + 2]]);
    src.data[i * 4] = c[0]; src.data[i * 4 + 1] = c[1]; src.data[i * 4 + 2] = c[2];
  }
  const warnings = [];
  let indices, groups, palette;
  if (bpp === 8) {
    const pal = medianCut(src, 255).map(snap);
    palette = [snap(backdrop), ...pal];
    while (palette.length < 256) palette.push([0, 0, 0]);
    indices = remap(src, palette, { dither, transparentIndex: 0, from: 1, to: 1 + pal.length });
    groups = new Array(wT * hT).fill(0);
  } else {
    const used = Math.max(1, Math.min(8 - firstPalette, palettes));
    const counts = [];
    for (let ty = 0; ty < hT; ty++) for (let tx = 0; tx < wT; tx++) counts.push(tileColorCounts(src, w, tx, ty));
    const a = assignPalettes(counts, colors - 1, used);
    groups = a.group;
    palette = [];
    for (let p = 0; p < used; p++) {
      const sub = [snap(backdrop), ...a.palettes[p]];
      while (sub.length < colors) sub.push([0, 0, 0]);
      palette.push(...sub);
    }
    // each tile with its own palette
    indices = new Uint8Array(w * h);
    const tileImg = blankImage(8, 8);
    for (let ty = 0; ty < hT; ty++) {
      for (let tx = 0; tx < wT; tx++) {
        for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) {
          const s = ((ty * 8 + y) * w + tx * 8 + x) * 4, d = (y * 8 + x) * 4;
          for (let k = 0; k < 4; k++) tileImg.data[d + k] = src.data[s + k];
        }
        const g = groups[ty * wT + tx];
        const sub = palette.slice(g * colors, g * colors + colors);
        const n = 1 + a.palettes[g].length;
        const ti = remap(tileImg, sub, { dither, transparentIndex: 0, from: 1, to: Math.max(2, n) });
        for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) indices[(ty * 8 + y) * w + tx * 8 + x] = ti[y * 8 + x];
      }
    }
  }
  const d = dedupe(cutTiles(indices, w, h), { flips, keepFirstBlank: blank, start: tileBase });
  if (d.tiles.length + tileBase > 1024) warnings.push(`${d.tiles.length} tiles from tile ${tileBase}: a map entry can only reach tiles 0-1023`);
  const cells = d.map.map((m, i) => ({ tile: m.tile, h: m.h, v: m.v, pal: bpp === 8 ? 0 : firstPalette + groups[i], prio }));
  return { tiles: d.tiles, palette, cells, wT, hT, warnings };
}

// ----------------------------------------------------------------------------- source

/** BGR555 words of [r,g,b] colours. */
export const paletteWords = (colors) => colors.map((c) => BGR.encode(c));

/** The tile data bytes. */
export const tileBytes = (tiles, format) => encodeTiles(tiles, format);

/** The map's bytes in VRAM order (little-endian words). */
export const mapBytes = (cells, w, h) => packWords(mapToVram(cells, w, h), 2, false);

const hex = (n, d = 2) => "$" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");

/**
 * ca65 code that loads a background: tiles and map into the VRAM by DMA channel 0, the colours
 * into the CGRAM, and the mode registers. Call it with the screen off (INIDISP bit 7) or in the
 * vertical blank. Labels: `${label}_tiles`, `${label}_map`, `${label}_pal` (and their _end).
 */
export function bgLoadSnippet({ label, mode, layer, tileVram, mapVram, mapSize, cgram, colors, setMode = true }) {
  const L = [];
  const dma = (what, src, vram, reg, comment) => {
    L.push(`        ldx #${hex(vram, 4)}`, `        stx VMADDL              ; VRAM word address: ${comment}`,
      `        lda #$01                ; DMAP0: to the PPU, mode 1 (VMDATAL, VMDATAH)`, `        sta DMAP0`,
      `        lda #<VMDATAL`, `        sta BBAD0`,
      `        ldx #${src} & $FFFF`, `        stx A1T0L`, `        lda #^${src}`, `        sta A1B0`,
      `        ldx #${src}_end - ${src}`, `        stx DAS0L               ; bytes (0 would be 64 KiB)`,
      `        lda #$01`, `        sta MDMAEN              ; ${what}`);
  };
  L.push(`; ${label}: BG${layer + 1} of mode ${mode}, tiles at VRAM ${hex(tileVram, 4)}, map at ${hex(mapVram, 4)} (${mapSize})`,
    `; call with the screen off or in the vertical blank; leaves A 8-bit and X 16-bit`,
    `load_${label}:`, `        php`, `        sep #$20`, `        .a8`, `        rep #$10`, `        .i16`,
    `        lda #$80                ; VMAIN: +1 word after each write to VMDATAH`, `        sta VMAIN`);
  dma("the tiles", `${label}_tiles`, tileVram, 0, "the tiles");
  dma("the map", `${label}_map`, mapVram, 0, "the map");
  L.push(`        lda #${cgram}`, `        sta CGADD               ; first colour`,
    `        stz DMAP0               ; mode 0: CGDATA takes the low byte, then the high byte`,
    `        lda #<CGDATA`, `        sta BBAD0`,
    `        ldx #${label}_pal & $FFFF`, `        stx A1T0L`, `        lda #^${label}_pal`, `        sta A1B0`,
    `        ldx #${label}_pal_end - ${label}_pal`, `        stx DAS0L`, `        lda #$01`, `        sta MDMAEN              ; the colours`);
  if (setMode) {
    const nba = layer < 2 ? "BG12NBA" : "BG34NBA";
    const nib = (tileVram >> 12) & 15;
    L.push(`        lda #${mode}`, `        sta BGMODE`,
      `        lda #${hex(bgsc(mapVram, mapSize))}               ; map address / $400, size ${mapSize}`, `        sta BG${layer + 1}SC`,
      `        lda #${hex(layer & 1 ? nib << 4 : nib)}                 ; tiles address / $1000 (the other layer's nibble is 0 here)`, `        sta ${nba}`,
      `        lda #${hex(1 << layer)}`, `        sta TM                  ; BG${layer + 1} on the main screen`);
  }
  L.push(`        plp`, `        rts`);
  return L.join("\n");
}

/** VRAM regions (word addresses) that overlap, for warnings. */
export function vramOverlap(a0, aWords, b0, bWords) {
  return a0 < b0 + bWords && b0 < a0 + aWords;
}

// ------------------------------------------------------------------------------ mode 7

/**
 * An image (up to 1024x1024) -> mode 7: 128x128 map bytes and up to 256 tiles of 8bpp.
 * Mode 7 tiles cannot be flipped. With more than 256 different tiles, `reduce` keeps the most
 * used ones and maps the others to the nearest of those (lossy).
 */
export function convertMode7(img, { dither = "none", reduce = true, backdrop = [0, 0, 0] } = {}) {
  const w = Math.min(1024, Math.ceil(img.width / 8) * 8), h = Math.min(1024, Math.ceil(img.height / 8) * 8);
  const src = fitImage(img, w, h);
  const pal = medianCut(src, 255).map(snap);
  const palette = [snap(backdrop), ...pal];
  while (palette.length < 256) palette.push([0, 0, 0]);
  const idx = remap(src, palette, { dither, transparentIndex: 0, from: 1, to: 1 + pal.length });
  const wT = w / 8, hT = h / 8;
  const partial = wT < 128 || hT < 128;
  const d = dedupe(cutTiles(idx, w, h), { flips: false, keepFirstBlank: partial });
  const warnings = [];
  let tiles = d.tiles, refs = d.map.map((m) => m.tile);
  if (tiles.length > 256) {
    if (!reduce) warnings.push(`${tiles.length} different tiles: mode 7 has room for 256`);
    else {
      // keep the tiles used more than once (most used first), then pick the rest farthest
      // from those already kept (so a photo keeps varied tiles); every other tile becomes the
      // nearest kept one. Distances on 2x2-pixel averages, weighted by use.
      const N = tiles.length;
      const use = new Float32Array(N);
      refs.forEach((t) => use[t]++);
      const feat = tiles.map((t) => {
        const a = new Float32Array(48);
        for (let i = 0; i < 64; i++) {
          const c = palette[t[i]], k = (((i >> 4) << 2) | ((i & 7) >> 1)) * 3;
          a[k] += c[0] / 4; a[k + 1] += c[1] / 4; a[k + 2] += c[2] / 4;
        }
        return a;
      });
      const dist = (a, b) => { let s = 0; for (let i = 0; i < 48; i++) { const q = a[i] - b[i]; s += q * q; } return s; };
      const minD = new Float64Array(N).fill(Infinity), near = new Int32Array(N);
      const keep = [];
      const add = (t) => {
        const k = keep.length;
        keep.push(t);
        const f = feat[t];
        for (let u = 0; u < N; u++) { if (minD[u] === 0) continue; const d = dist(f, feat[u]); if (d < minD[u]) { minD[u] = d; near[u] = k; } }
        minD[t] = 0; near[t] = k;
      };
      const order = Array.from({ length: N }, (_, i) => i).sort((a, b) => use[b] - use[a] || a - b);
      for (const t of order) { if (keep.length >= 256 || use[t] < 2) break; if (minD[t] !== 0) add(t); }
      if (!keep.length) add(order[0]);
      while (keep.length < 256) {
        let best = -1, bd = 0;
        for (let u = 0; u < N; u++) { const d = minD[u] * use[u]; if (d > bd) { bd = d; best = u; } }
        if (best < 0) break;
        add(best);
      }
      refs = refs.map((t) => near[t]);
      warnings.push(`${N} different tiles reduced to 256 (lossy): each of the others is drawn with the nearest kept tile`);
      tiles = keep.map((t) => tiles[t]);
    }
  }
  const map = new Uint8Array(128 * 128);
  for (let y = 0; y < hT; y++) for (let x = 0; x < wT; x++) map[y * 128 + x] = refs[y * wT + x] & 255;
  return { tiles, map, palette, warnings, wT, hT };
}

/** Mode 7 tile pixels, 64 bytes a tile, row by row. */
export function mode7Pixels(tiles) {
  const out = new Uint8Array(tiles.length * 64);
  tiles.forEach((t, i) => out.set(t.subarray(0, 64), i * 64));
  return out;
}

/** The 32 KiB of VRAM as mode 7 has it: map bytes in the low bytes, tile pixels in the high. */
export function mode7Vram(map, tiles) {
  const px = mode7Pixels(tiles);
  const out = new Uint8Array(32768);
  for (let w = 0; w < 16384; w++) { out[w * 2] = map[w] || 0; out[w * 2 + 1] = px[w] || 0; }
  return out;
}

/** ca65 code that loads mode 7 graphics: either the interleaved 32 KiB, or map and tiles apart. */
export function mode7LoadSnippet({ label, interleaved }) {
  const L = [`; ${label}: mode 7 map and tiles to the VRAM, colours to the CGRAM (screen off or vertical blank)`,
    `load_${label}:`, `        php`, `        sep #$20`, `        .a8`, `        rep #$10`, `        .i16`];
  const dma = (mode, reg, src, what) => L.push(
    `        ldx #$0000`, `        stx VMADDL`,
    `        lda #${hex(mode)}`, `        sta DMAP0               ; ${mode ? "mode 1: VMDATAL, VMDATAH" : "mode 0: one register"}`,
    `        lda #<${reg}`, `        sta BBAD0`,
    `        ldx #${src} & $FFFF`, `        stx A1T0L`, `        lda #^${src}`, `        sta A1B0`,
    `        ldx #${src}_end - ${src}`, `        stx DAS0L               ; (0: 64 KiB)`,
    `        lda #$01`, `        sta MDMAEN              ; ${what}`);
  if (interleaved) {
    L.push(`        lda #$80                ; VMAIN: +1 after VMDATAH`, `        sta VMAIN`);
    dma(1, "VMDATAL", `${label}_vram`, "map bytes low, pixels high");
  } else {
    L.push(`        stz VMAIN               ; VMAIN: +1 after VMDATAL, for the map in the low bytes`);
    dma(0, "VMDATAL", `${label}_map`, "the 128x128 map");
    L.push(`        lda #$80                ; VMAIN: +1 after VMDATAH, for the pixels in the high bytes`, `        sta VMAIN`);
    dma(0, "VMDATAH", `${label}_tiles`, "the tiles' pixels");
  }
  L.push(`        stz CGADD`, `        stz DMAP0`, `        lda #<CGDATA`, `        sta BBAD0`,
    `        ldx #${label}_pal & $FFFF`, `        stx A1T0L`, `        lda #^${label}_pal`, `        sta A1B0`,
    `        ldx #${label}_pal_end - ${label}_pal`, `        stx DAS0L`, `        lda #$01`, `        sta MDMAEN              ; the colours`,
    `        lda #$07`, `        sta BGMODE              ; mode 7`,
    `        stz M7SEL               ; wrap around, no flips`,
    `        lda #$00                ; M7A = M7D = $0100 (1.0), M7B = M7C = 0: no rotation or scaling`,
    `        sta M7A`, `        lda #$01`, `        sta M7A`, `        stz M7B`, `        stz M7B`, `        stz M7C`, `        stz M7C`,
    `        lda #$00`, `        sta M7D`, `        lda #$01`, `        sta M7D`,
    `        lda #$80                ; centre of rotation (128, 128)`, `        sta M7X`, `        stz M7X`, `        sta M7Y`, `        stz M7Y`,
    `        stz BG1HOFS`, `        stz BG1HOFS`, `        stz BG1VOFS`, `        stz BG1VOFS`,
    `        lda #$01`, `        sta TM`, `        plp`, `        rts`);
  return L.join("\n");
}

// ---------------------------------------------------------------------------------- HDMA

/**
 * Lines of data (one array of bytes a line, the same length each) -> an HDMA table. Runs of
 * equal lines become one-write entries (count 1-127), the rest repeat entries ($80 | count,
 * then a line's data after another). Ends with the 0 terminator.
 */
export function hdmaTable(lines) {
  const out = [];
  const eq = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);
  let i = 0;
  const n = lines.length;
  while (i < n) {
    let run = 1;
    while (i + run < n && run < 127 && eq(lines[i + run], lines[i])) run++;
    if (run >= 2 || i + 1 === n) {
      out.push(run, ...lines[i]);
      i += run;
      continue;
    }
    const start = i;
    while (i < n && i - start < 127 && !(i + 1 < n && eq(lines[i], lines[i + 1]))) i++;
    if (i === start) i++;
    out.push(0x80 | (i - start));
    for (let k = start; k < i; k++) out.push(...lines[k]);
  }
  out.push(0);
  return out;
}

/** An HDMA table back into lines of `size` bytes (for tests and previews). */
export function decodeHdma(bytes, size, maxLines = 262) {
  const lines = [];
  let i = 0;
  while (i < bytes.length && bytes[i] !== 0 && lines.length < maxLines) {
    const c = bytes[i++];
    if (c & 0x80) {
      for (let k = 0; k < (c & 0x7F || 128); k++) { lines.push(Array.from(bytes.slice(i, i + size))); i += size; }
    } else {
      const d = Array.from(bytes.slice(i, i + size)); i += size;
      for (let k = 0; k < c; k++) lines.push(d);
    }
  }
  return lines;
}

// B-bus registers HDMA can write: the name, the transfer mode, the bytes a line, how a value is
// written. "Write twice" registers (scroll, mode 7) take the low byte then the high byte.
export const HDMA_REGISTERS = [
  { id: "backdrop", name: "Colour 0 (backdrop): CGADD + CGDATA", reg: "CGADD", bbad: 0x21, mode: 3, kind: "color" },
  { id: "coldata", name: "Fixed colour (COLDATA), for colour maths", reg: "COLDATA", bbad: 0x32, mode: 2, kind: "coldata" },
  ...["BG1HOFS", "BG1VOFS", "BG2HOFS", "BG2VOFS", "BG3HOFS", "BG3VOFS", "BG4HOFS", "BG4VOFS"].map((r, i) => ({ id: r, name: `${r} (scroll, 10 bits)`, reg: r, bbad: 0x0D + i, mode: 2, kind: "word", min: -512, max: 1023 })),
  ...["M7A", "M7B", "M7C", "M7D"].map((r, i) => ({ id: r, name: `${r} (mode 7 matrix, 8.8 signed)`, reg: r, bbad: 0x1B + i, mode: 2, kind: "word", min: -32768, max: 32767 })),
  { id: "INIDISP", name: "INIDISP (brightness 0-15)", reg: "INIDISP", bbad: 0x00, mode: 0, kind: "byte", min: 0, max: 15 },
  { id: "MOSAIC", name: "MOSAIC (size << 4 | layers)", reg: "MOSAIC", bbad: 0x06, mode: 0, kind: "byte", min: 0, max: 255 },
  { id: "TM", name: "TM (main screen layers)", reg: "TM", bbad: 0x2C, mode: 0, kind: "byte", min: 0, max: 31 },
  { id: "CGADSUB", name: "CGADSUB (colour maths)", reg: "CGADSUB", bbad: 0x31, mode: 0, kind: "byte", min: 0, max: 255 },
];

/**
 * Per-line values for a register -> the HDMA channels' tables: [{ mode, bbad, reg, bytes }].
 * values: numbers, or [r,g,b] for the colour kinds. cgIndex: the CGRAM entry for "backdrop".
 * COLDATA takes one byte with the component bits (r $20, g $40, b $80) and 5 bits of
 * intensity: red and green go in one mode 2 channel (two writes), blue in a second channel.
 */
export function hdmaChannels(regId, values, { cgIndex = 0 } = {}) {
  const r = HDMA_REGISTERS.find((x) => x.id === regId);
  if (!r) throw new Error(`unknown register ${regId}`);
  if (r.kind === "color") {
    const lines = values.map((c) => { const v = BGR.encode(c); return [cgIndex, cgIndex, v & 255, v >> 8]; });
    return [{ mode: 3, bbad: 0x21, reg: "CGADD", bytes: hdmaTable(lines), lines }];
  }
  if (r.kind === "coldata") {
    const c5 = values.map((c) => c.map((v) => Math.round(v * 31 / 255)));
    const rg = c5.map(([cr, cg]) => [0x20 | cr, 0x40 | cg]);
    const b = c5.map(([, , cb]) => [0x80 | cb]);
    return [{ mode: 2, bbad: 0x32, reg: "COLDATA", bytes: hdmaTable(rg), lines: rg }, { mode: 0, bbad: 0x32, reg: "COLDATA", bytes: hdmaTable(b), lines: b }];
  }
  if (r.kind === "word") {
    const lines = values.map((v) => { const x = Math.max(r.min, Math.min(r.max, Math.round(v))) & 0xFFFF; return [x & 255, x >> 8]; });
    return [{ mode: 2, bbad: r.bbad, reg: r.reg, bytes: hdmaTable(lines), lines }];
  }
  const lines = values.map((v) => [Math.max(r.min, Math.min(r.max, Math.round(v))) & 255]);
  return [{ mode: 0, bbad: r.bbad, reg: r.reg, bytes: hdmaTable(lines), lines }];
}

/**
 * ca65 code that sets up HDMA channels: [{ channel, mode, reg, table }]. HDMA restarts from the
 * table's start in every frame once HDMAEN is set; a channel used for HDMA must not also be used
 * for general DMA while it runs.
 */
export function hdmaSetupSnippet(channels, name = "hdma") {
  const L = [`; HDMA: ${channels.map((c) => `channel ${c.channel} -> ${c.reg}`).join(", ")}`,
    `; the first line of a table is written in the horizontal blank before the first visible line`,
    `setup_${name}:`, `        php`, `        sep #$20`, `        .a8`, `        rep #$10`, `        .i16`];
  let mask = 0;
  for (const c of channels) {
    const o = c.channel ? `+$${(c.channel * 16).toString(16).toUpperCase()}` : "";
    mask |= 1 << c.channel;
    L.push(`        lda #${hex(c.mode)}                ; DMAP${c.channel}: to the PPU, direct table, transfer mode ${c.mode}`, `        sta DMAP0${o}`,
      `        lda #<${c.reg}`, `        sta BBAD0${o}              ; the B-bus register`,
      `        ldx #${c.table} & $FFFF`, `        stx A1T0L${o}`, `        lda #^${c.table}`, `        sta A1B0${o}              ; the table's address`);
  }
  L.push(`        lda #${hex(mask)}`, `        sta HDMAEN              ; channels on, from the next frame`, `        plp`, `        rts`);
  return L.join("\n");
}

/** Per-line values by linear interpolation between stops [{ line, value }] (numbers or [r,g,b]). */
export function interpolateStops(stops, lines = 224) {
  const s = stops.slice().sort((a, b) => a.line - b.line);
  const out = [];
  for (let y = 0; y < lines; y++) {
    let k = 0;
    while (k + 1 < s.length && s[k + 1].line <= y) k++;
    const a = s[k], b = s[Math.min(k + 1, s.length - 1)];
    const t = b.line > a.line ? Math.max(0, Math.min(1, (y - a.line) / (b.line - a.line))) : 0;
    const mixv = (p, q) => p + (q - p) * t;
    out.push(Array.isArray(a.value) ? a.value.map((v, i) => Math.round(mixv(v, b.value[i]))) : mixv(a.value, b.value));
  }
  return out;
}

// --------------------------------------------------------------- mode 7 perspective

const clip13 = (v) => ((v & 0x1FFF) ^ 0x1000) - 0x1000;
const clip10 = (v) => (v & 0x2000 ? v | ~1023 : v & 1023);

/**
 * A perspective floor in mode 7. The camera stands at (camX, camY) of the 1024x1024 plane at
 * `height`, looks along `angle` (degrees; 0 is up the map), with a horizontal field of view
 * `fov`; the floor starts below screen row `horizon`. Each line's matrix:
 *   lambda = height / (row - horizon)           texels per screen pixel along the line
 *   z = lambda * f, f = 128 / tan(fov / 2)       distance to the line
 *   A = lambda cos, C = lambda sin               across the line
 *   B = z sin / t, D = -z cos / t                the line's offset, through the (y + VOFS - Y0) term
 * with t = row - horizon + bias (bias keeps B and D within 8.8; VOFS - Y0 must stay in -1024..1023).
 * Rows above the horizon get a 0 matrix (TM turns BG1 off there). Values are 8.8 signed.
 */
export function mode7Perspective({ horizon = 48, height = 48, fov = 90, angle = 0, camX = 512, camY = 512, bias = 256, lines = 224 } = {}) {
  const f = 128 / Math.tan((fov * Math.PI / 180) / 2);
  const th = angle * Math.PI / 180, cs = Math.cos(th), sn = Math.sin(th);
  const A = [], B = [], C = [], D = [];
  let clamped = 0;
  const fx = (v) => { const r = Math.round(v * 256); if (r > 32767 || r < -32768) { clamped++; return Math.max(-32768, Math.min(32767, r)); } return r; };
  for (let r = 0; r < lines; r++) {
    const dy = r - horizon;
    if (dy <= 0) { A.push(0); B.push(0); C.push(0); D.push(0); continue; }
    const lambda = height / dy, z = lambda * f, t = dy + bias;
    A.push(fx(lambda * cs)); C.push(fx(lambda * sn)); B.push(fx(z * sn / t)); D.push(fx(-z * cs / t));
  }
  // screen line sy = row + 1 (the first visible line is line 1); t = sy + (VOFS - Y0)
  const vofs = camY + bias - (horizon + 1);
  const warnings = [];
  if (clamped) warnings.push(`${clamped} matrix values were out of the 8.8 range and were clamped: raise the bias or the horizon distance`);
  if (bias - (horizon + 1) < -1024 || bias - (horizon + 1) > 1023) warnings.push("VOFS - M7Y is out of -1024..1023: lower the bias");
  return { A, B, C, D, m7x: camX, m7y: camY, hofs: camX - 128, vofs, horizon, warnings };
}

/**
 * Renders a mode 7 screen as the PPU computes it (bsnes's formula, with the & ~63 truncations).
 * tex(x, y) -> [r,g,b] for x, y in 0..1023 (wrapping). Per line: { A, B, C, D } arrays,
 * hofs/vofs/m7x/m7y. visible(row) says whether BG1 shows on the row; outside: "wrap",
 * "transparent" (the sky shows) or "tile0" (tex(x & 7, y & 7): the map's tile 0). Returns RGBA bytes.
 */
export function renderMode7(p, tex, { width = 256, lines = 224, sky = [0, 0, 0], visible = () => true, outside = "wrap" } = {}) {
  const out = new Uint8ClampedArray(width * lines * 4);
  const cx = clip13(p.m7x), cy = clip13(p.m7y);
  const hofs = clip10(clip13(p.hofs) - cx), vofs = clip10(clip13(p.vofs) - cy);
  for (let r = 0; r < lines; r++) {
    const y = r + 1;
    const a = p.A[r], b = p.B[r], c = p.C[r], d = p.D[r];
    const psx = ((a * hofs) & ~63) + ((b * vofs) & ~63) + ((b * y) & ~63) + (cx << 8);
    const psy = ((c * hofs) & ~63) + ((d * vofs) & ~63) + ((d * y) & ~63) + (cy << 8);
    const show = visible(r);
    for (let x = 0; x < width; x++) {
      const o = (r * width + x) * 4;
      let col = sky;
      if (show) {
        // M7SEL bits 7-6: outside the 1024x1024 plane, wrap, transparent, or tile 0 repeated
        const tx = (psx + a * x) >> 8, ty = (psy + c * x) >> 8;
        const out = (tx | ty) & ~1023;
        col = !out || outside === "wrap" ? tex(tx & 1023, ty & 1023) : outside === "tile0" ? tex(tx & 7, ty & 7) : sky;
      }
      out[o] = col[0]; out[o + 1] = col[1]; out[o + 2] = col[2]; out[o + 3] = 255;
    }
  }
  return out;
}

/** The mode 7 perspective's HDMA tables and setup code. Channels: first..first+4. */
export function mode7PerspectiveSource(s, p, { label = "floor", first = 1, wrap = "wrap" } = {}) {
  const word = (v) => [v & 255, (v >> 8) & 255];
  const tables = ["A", "B", "C", "D"].map((k) => ({ k, bytes: hdmaTable(p[k].map(word)) }));
  const tm = hdmaTable(p.A.map((_, r) => [r > p.horizon ? 1 : 0]));
  const out = [s.comment(`mode 7 floor: horizon at row ${p.horizon}, camera (${p.m7x}, ${p.m7y}); HDMA tables, mode 2 (low byte, high byte)`)];
  for (const t of tables) out.push(s.bytes(`${label}_m7${t.k.toLowerCase()}`, t.bytes, { title: `M7${t.k} by line, 8.8 signed` }));
  out.push(s.bytes(`${label}_tm`, tm, { title: "TM by line: BG1 off above the horizon (the backdrop shows)" }));
  const m7sel = { wrap: 0x00, transparent: 0x80, tile0: 0xC0 }[wrap] ?? 0;
  const w13 = (reg, v, what) => [`        lda #${hex(v & 255)}`, `        sta ${reg}`, `        lda #${hex((v >> 8) & 0x1F)}`, `        sta ${reg}              ; ${what}`];
  const code = [`; mode 7 registers for the floor (write twice: low, then high)`, `setup_${label}:`, `        php`, `        sep #$20`, `        .a8`, `        rep #$10`, `        .i16`,
    `        lda #$07`, `        sta BGMODE`, `        lda #${hex(m7sel)}`, `        sta M7SEL               ; outside the plane: ${wrap}`,
    ...w13("M7X", p.m7x, "centre: the camera"), ...w13("M7Y", p.m7y, ""),
    ...w13("BG1HOFS", p.hofs, "M7HOFS = camera x - 128"), ...w13("BG1VOFS", p.vofs, "M7VOFS = camera y + bias - horizon line"),
    `        plp`, `        rts`];
  out.push(code.join("\n"));
  const ch = ["A", "B", "C", "D"].map((k, i) => ({ channel: first + i, mode: 2, reg: `M7${k}`, table: `${label}_m7${k.toLowerCase()}` }));
  ch.push({ channel: first + 4, mode: 0, reg: "TM", table: `${label}_tm` });
  out.push(hdmaSetupSnippet(ch, `${label}_hdma`));
  return out.join("\n\n") + "\n";
}

// ------------------------------------------------------------------------------ CGRAM

/** ca65 code that copies `count` colours from a table to the CGRAM from entry `start`. */
export function cgramDmaSnippet(label, start, count, channel = 0) {
  const o = channel ? `+$${(channel * 16).toString(16).toUpperCase()}` : "";
  return [`; ${count} colours from ${label} to the CGRAM, from entry ${start} (screen off or vertical blank)`,
    `load_${label}:`, `        php`, `        sep #$20`, `        .a8`, `        rep #$10`, `        .i16`,
    `        lda #${start}`, `        sta CGADD`,
    `        stz DMAP0${o}              ; mode 0: CGDATA twice per colour (low, high)`,
    `        lda #<CGDATA`, `        sta BBAD0${o}`,
    `        ldx #${label} & $FFFF`, `        stx A1T0L${o}`, `        lda #^${label}`, `        sta A1B0${o}`,
    `        ldx #${count * 2}`, `        stx DAS0L${o}`,
    `        lda #${hex(1 << channel)}`, `        sta MDMAEN`, `        plp`, `        rts`].join("\n");
}
