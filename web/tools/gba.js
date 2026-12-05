// Game Boy Advance tools: bitmap modes, tiled and affine backgrounds, affine matrices, OAM,
// Direct Sound and the GB-compatible PSG channels.
//
// Formats relied on (GBATEK):
//   colours      0BBBBBGGGGGRRRRR (bgr555), 256 BG + 256 OBJ palette entries at 0x05000000
//   DISPCNT      bits 0-2 mode, 4 page select (modes 4/5), 6 OBJ 1D mapping, 8-12 BG0-3/OBJ on
//   BGxCNT       0-1 priority, 2-3 char base (16 KB), 6 mosaic, 7 256 colours, 8-12 screen
//                base (2 KB), 13 affine wrap-around, 14-15 size
//   map entries  regular: tile 0-9, hflip 10, vflip 11, palette 12-15, 32x32 per screen block;
//                affine: one byte, the tile number, row by row
//   OAM          attr0: y 0-7, affine 8, double/disable 9, mode 10-11, mosaic 12, 8bpp 13, shape
//                14-15; attr1: x 0-8, affine index 9-13 or hflip 12 / vflip 13, size 14-15;
//                attr2: tile 0-9, priority 10-11, palette 12-15. Affine group n: PA at OAM+n*32+6,
//                PB +14, PC +22, PD +30 (8.8 fixed point)
//   BG affine    BG2PA..PD 0x04000020 (8.8), BG2X/BG2Y 0x04000028/2C (20.8); BG3 at +0x10
//   timers       16.78 MHz clock: a sample rate needs reload 65536 - 16777216 / rate
//   Direct Sound SOUNDCNT_H 0-1 PSG volume, 2/3 DMA A/B volume, 8/9 A right/left, 10 A timer, 11 A
//                reset, 12-15 the same for B; DMA1 -> FIFO_A (0x040000A0), DMA2 -> FIFO_B (A4)
import { register, syntax, labelFrom, packWords } from "./core.js";
import {
  h, field, row, section, button, select, number, slider, checkbox, text, fileButton, dropTarget,
  pixelCanvas, codeOutput, split, tabs, readBytes,
} from "./ui.js";
import { loadImage, scaleImage, blankImage, quantize, medianCut, remap, nearest, colorDistance, COLOR_FORMATS } from "./image.js";
import { TILE_FORMATS, cutTiles, dedupe, encodeTiles } from "./tiles.js";
import { play, stop, decodeFile, parseWav, resample, normalize } from "./audio.js";
import { TileEditor, emptyMap } from "./editor.js";

const BGR = COLOR_FORMATS.bgr555;
const hex = (n, d = 4) => "0x" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

// ------------------------------------------------------------------------------ shared bits

/** Places an image in w x h: "scale" stretches, "fit" keeps the aspect, "crop" keeps the pixels. */
export function placeImage(img, w, h, how = "fit", background = [0, 0, 0, 255]) {
  if (how === "scale") return scaleImage(img, w, h);
  const out = blankImage(w, h);
  for (let i = 0; i < w * h; i++) out.data.set(background, i * 4);
  let src = img, ox = 0, oy = 0;
  if (how === "fit") {
    const k = Math.min(w / img.width, h / img.height);
    const sw = Math.max(1, Math.round(img.width * k)), sh = Math.max(1, Math.round(img.height * k));
    src = scaleImage(img, sw, sh);
    ox = (w - sw) >> 1; oy = (h - sh) >> 1;
  }
  for (let y = 0; y < Math.min(h, src.height); y++) {
    for (let x = 0; x < Math.min(w, src.width); x++) {
      const s = (y * src.width + x) * 4, d = ((y + oy) * w + x + ox) * 4;
      if (src.data[s + 3] < 128 && background[3] === 255) continue;
      out.data.set(src.data.subarray(s, s + 4), d);
    }
  }
  return out;
}

function toImageData(img) {
  const d = new ImageData(img.width, img.height);
  d.data.set(img.data);
  return d;
}

/** Plain RGBA image from indices and an [[r,g,b]] palette; index `transparent` gets alpha 0. */
function indexedImage(indices, w, hgt, palette, transparent = -1) {
  const out = blankImage(w, hgt);
  for (let i = 0; i < w * hgt; i++) {
    const c = palette[indices[i]] || [255, 0, 255];
    out.data[i * 4] = c[0]; out.data[i * 4 + 1] = c[1]; out.data[i * 4 + 2] = c[2];
    out.data[i * 4 + 3] = indices[i] === transparent ? 0 : 255;
  }
  return out;
}

/** A ctx whose insert() first adds the project files the source needs. */
function withFiles(ctx, files) {
  const c = Object.create(ctx);
  c.insert = (t) => {
    for (const [name, data] of Object.entries(files())) ctx.addFile(name, data);
    ctx.insert(t);
  };
  return c;
}

/** "Choose an image" button + drop target; onimage(img, file). */
function imagePicker(root, onimage, label = "Choose an image…") {
  const load = async (f) => { try { onimage(await loadImage(f), f); } catch (e) { /* not an image */ } };
  dropTarget(root, load);
  return fileButton(label, "image/*", load);
}

const note = (t) => h("div", { class: "t-dim" }, t);

/** ARM: copy `words` 32-bit words from src to dst with DMA 3 (r0-r3; r0 = REG_DMA3SAD after). */
function dma3(src, dst, words, comment) {
  return [
    `        ldr     r1, =${src}`,
    `        ldr     r2, =${dst}`,
    `        ldr     r3, =0x84000000 | ${words}  @ ${comment}: ${words} words, 32-bit, start now`,
    `        stmia   r0, {r1-r3}`,
  ];
}

// ============================================================================ bitmap modes

export const BITMAP_MODES = {
  3: { w: 240, h: 160, bpp: 16, pages: 1, name: "mode 3: 240x160, 15-bit direct colour" },
  4: { w: 240, h: 160, bpp: 8, pages: 2, name: "mode 4: 240x160, 256 colours, 2 pages" },
  5: { w: 160, h: 128, bpp: 16, pages: 2, name: "mode 5: 160x128, 15-bit, 2 pages" },
};

/** VRAM address of a bitmap page (pages 1 of modes 4 and 5 start at 0x0600A000). */
export const bitmapPage = (page) => 0x06000000 + (page ? 0xA000 : 0);

/** DISPCNT for a bitmap mode: mode, page select, BG2 on. */
export const bitmapDispcnt = (mode, page = 0) => mode | (page ? 0x10 : 0) | 0x400;

/**
 * Converts an image (already the mode's size) to the mode's VRAM bytes.
 * Returns { data, palette: Uint8Array(512) | null, preview }.
 */
export function convertBitmap(img, mode, { dither = "none" } = {}) {
  const m = BITMAP_MODES[mode];
  if (img.width !== m.w || img.height !== m.h) img = placeImage(img, m.w, m.h, "fit");
  const n = m.w * m.h;
  if (m.bpp === 16) {
    const words = new Array(n);
    const prev = blankImage(m.w, m.h);
    for (let i = 0; i < n; i++) {
      let c = [img.data[i * 4], img.data[i * 4 + 1], img.data[i * 4 + 2]];
      if (dither === "ordered") {
        const b = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5][((i / m.w | 0) & 3) * 4 + (i % m.w & 3)];
        c = c.map((v) => clamp(v + (b / 16 - 0.5) * 8, 0, 255));
      }
      words[i] = BGR.encode(c);
      prev.data.set([...BGR.decode(words[i]), 255], i * 4);
    }
    return { data: packWords(words, 2, false), palette: null, preview: prev };
  }
  const q = quantize(img, 256, { snap: BGR.snap, dither });
  const pal = Array.from({ length: 256 }, (_, i) => q.palette[i] || [0, 0, 0]);
  return {
    data: Uint8Array.from(q.indices),
    palette: packWords(pal.map(BGR.encode), 2, false),
    preview: indexedImage(q.indices, m.w, m.h, pal),
    colors: q.palette.length,
  };
}

/** Source for a converted bitmap: constants, .incbin of the files and a loader routine. */
export function bitmapSource(target, { label = "picture", file, palFile = null, mode = 3, page = 0, size, loader = true }) {
  const s = syntax(target);
  const m = BITMAP_MODES[mode];
  const L = [];
  L.push(s.comment(`${label}: ${m.name}, page ${page}${palFile ? ", 256-colour palette in " + palFile : ""}`));
  L.push(`${label}_dispcnt = ${hex(bitmapDispcnt(mode, page))}       @ mode ${mode}, BG2 on${page ? ", page 1 shown" : ""}`);
  L.push(`${label}_size = ${size}`);
  L.push(`        .align  2`);
  L.push(s.incbin(label, file));
  if (palFile) { L.push(`        .align  2`); L.push(s.incbin(`${label}_pal`, palFile)); }
  if (loader) {
    L.push("");
    L.push(s.comment(`Shows ${label}: copies it to VRAM with DMA 3 and sets DISPCNT. ARM code, uses r0-r3.`));
    L.push(`        .arm`, `        .align  2`, `${label}_show:`);
    L.push(`        ldr     r0, =REG_DMA3SAD`);
    if (palFile) L.push(...dma3(`${label}_pal`, "PALRAM", 128, "the palette"));
    L.push(...dma3(label, hex(bitmapPage(page), 8), size / 4, "the picture"));
    L.push(`        ldr     r0, =REG_DISPCNT`);
    L.push(`        ldr     r1, =${label}_dispcnt`);
    L.push(`        strh    r1, [r0]`);
    L.push(`        bx      lr`);
    L.push(`        .ltorg`);
  }
  return L.join("\n") + "\n";
}

register({
  id: "gba-bitmap",
  name: "Bitmap modes 3, 4, 5",
  group: "GBA graphics",
  description: "A picture as a mode 3/4/5 framebuffer (bgr555 or 256 colours) with its DISPCNT and a DMA loader",
  targets: ["gba"],
  open(ctx, root) {
    const st = { img: null, name: "picture.png", label: "picture", mode: 3, page: 0, fit: "fit", dither: "none", loader: true, res: null };
    const canvas = pixelCanvas(240, 160, 2);
    const info = note("Drop a picture here or choose one.");
    const fileName = () => `${st.label}.m${st.mode}`;
    const palName = () => `${st.label}.pal`;
    const files = () => {
      if (!st.res) return {};
      const f = { [fileName()]: st.res.data };
      if (st.res.palette) f[palName()] = st.res.palette;
      return f;
    };
    const src = () => st.res ? bitmapSource(ctx.target, { label: st.label, file: fileName(), palFile: st.res.palette ? palName() : null, mode: st.mode, page: st.page, size: st.res.data.length, loader: st.loader }) : s0;
    const s0 = syntax(ctx.target).comment("Choose a picture first.");
    const out = codeOutput(withFiles(ctx, files), src);
    const update = () => {
      if (!st.img) return;
      const m = BITMAP_MODES[st.mode];
      st.res = convertBitmap(placeImage(st.img, m.w, m.h, st.fit), st.mode, { dither: st.dither });
      canvas.put(toImageData(st.res.preview));
      info.textContent = `${st.name}: ${st.img.width}x${st.img.height} -> ${m.w}x${m.h}, ${st.res.data.length} bytes` +
        (st.res.palette ? `, ${st.res.colors} colours` : "") + ` at ${hex(bitmapPage(st.page), 8)}`;
      out.refresh();
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const left = h("div", {},
      row(imagePicker(root, (img, f) => { st.img = img; st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label; update(); })),
      info,
      field("Mode", select(Object.entries(BITMAP_MODES).map(([k, m]) => [k, m.name]), 3, (v) => { st.mode = Number(v); if (BITMAP_MODES[st.mode].pages < 2) st.page = 0; update(); })),
      field("Page", select([[0, "0 (0x06000000)"], [1, "1 (0x0600A000), modes 4 and 5"]], 0, (v) => { st.page = BITMAP_MODES[st.mode].pages > 1 ? Number(v) : 0; update(); })),
      field("Resize", select([["fit", "fit, keep aspect"], ["scale", "stretch"], ["crop", "crop (top left)"]], "fit", (v) => { st.fit = v; update(); })),
      field("Dither", select([["none", "none"], ["floyd", "Floyd-Steinberg"], ["ordered", "ordered"]], "none", (v) => { st.dither = v; update(); })),
      field("Label", labelIn),
      field("Loader", checkbox(true, (v) => { st.loader = v; out.refresh(); }, "DMA loader routine")),
      note("Insert adds the picture (and palette) as project files. Mode 5 is 160x128: scale it up with BG2PA/PD (see the affine tool)."),
    );
    root.append(split(left, h("div", {}, canvas, out)));
  },
});

// ============================================================================ tiled backgrounds

/** Regular background sizes in tiles, by BGxCNT size field. */
export const REGULAR_SIZES = [[32, 32], [64, 32], [32, 64], [64, 64]];
/** Affine background sizes in tiles (square), by size field. */
export const AFFINE_SIZES = [16, 32, 64, 128];

/** BGxCNT from its fields. */
export function bgcnt({ priority = 0, charBase = 0, mosaic = false, bpp8 = false, screenBase = 31, wrap = false, size = 0 } = {}) {
  return (priority & 3) | ((charBase & 3) << 2) | (mosaic ? 0x40 : 0) | (bpp8 ? 0x80 : 0) |
    ((screenBase & 31) << 8) | (wrap ? 0x2000 : 0) | ((size & 3) << 14);
}

/** A regular map entry. */
export const mapEntry = ({ tile, h: fh, v: fv, pal }) => (tile & 0x3FF) | (fh ? 0x400 : 0) | (fv ? 0x800 : 0) | ((pal & 15) << 12);

/** Regular map cells (w x h, row by row) -> entries in screen-block order (32x32 per block). */
export function regularMap(cells, w, hgt) {
  const out = [];
  for (let by = 0; by < hgt / 32; by++) {
    for (let bx = 0; bx < w / 32; bx++) {
      for (let y = 0; y < 32; y++) {
        for (let x = 0; x < 32; x++) out.push(mapEntry(cells[(by * 32 + y) * w + bx * 32 + x]));
      }
    }
  }
  return out;
}

/** Affine map cells -> bytes (tile numbers, row by row). */
export const affineMap = (cells) => Uint8Array.from(cells, (c) => c.tile & 255);

/**
 * Builds sub-palettes of up to `per` colours (entry 0 stays transparent) for tiles, each tile
 * given as a set of colour keys. Returns { palettes: [[key]], assign: [palette index per tile] }.
 */
export function packPalettes(tileSets, max, per = 15) {
  const order = tileSets.map((s, i) => i).sort((a, b) => tileSets[b].size - tileSets[a].size);
  const pals = [];
  const assign = new Array(tileSets.length).fill(0);
  for (const i of order) {
    const set = tileSets[i];
    if (!set.size) continue;
    let best = -1, bestAdd = Infinity;
    pals.forEach((p, j) => {
      let add = 0;
      for (const k of set) if (!p.has(k)) add++;
      if (p.size + add <= per && add < bestAdd) { best = j; bestAdd = add; }
    });
    if (best < 0 && pals.length < max) { pals.push(new Set()); best = pals.length - 1; }
    if (best < 0) {
      // full: the palette sharing most colours takes what still fits
      let most = -1;
      pals.forEach((p, j) => { let c = 0; for (const k of set) if (p.has(k)) c++; if (c > most) { most = c; best = j; } });
    }
    const p = pals[best];
    for (const k of set) if (p.size < per) p.add(k);
    assign[i] = best;
  }
  return { palettes: pals.map((p) => [...p]), assign };
}

const keyRgb = (k) => [(k >> 16) & 255, (k >> 8) & 255, k & 255];

/**
 * Converts an image to GBA tiles and a map.
 * opts: bpp (4 | 8), affine, size (BGxCNT size field), palettes (4bpp: how many may be used),
 * firstPalette, dither, flips, backdrop [r,g,b], tileBase.
 * Returns { tiles (indices within the sub-palette), palette (256 [r,g,b]), cells, w, h, used, warnings }.
 */
export function convertTiles(img, opts = {}) {
  const { bpp = 4, affine = false, size = 0, palettes = 16, firstPalette = 0, dither = "none", flips = true, backdrop = [0, 0, 0], tileBase = 0 } = opts;
  const [w, hgt] = affine ? [AFFINE_SIZES[size], AFFINE_SIZES[size]] : REGULAR_SIZES[size];
  const pw = w * 8, ph = hgt * 8;
  const src = placeImage(img, pw, ph, "crop", [0, 0, 0, 0]);
  const warnings = [];
  const palette = Array.from({ length: 256 }, () => [0, 0, 0]);
  palette[0] = BGR.snap(backdrop);
  let indexed, cellPal;
  const eightBit = affine || bpp === 8;
  if (eightBit) {
    const q = quantize(src, 256, { snap: BGR.snap, dither, transparentIndex: 0 });
    q.palette.forEach((c, i) => { if (i) palette[i] = c; });
    indexed = q.indices;
    cellPal = () => 0;
  } else {
    const maxPal = clamp(palettes, 1, 16 - firstPalette);
    // reduce the whole picture to what the palettes can hold, in bgr555
    const pool = medianCut(src, maxPal * 15).map(BGR.snap);
    const global = remap(src, pool, { dither, transparentIndex: -1 });
    const opaque = (i) => src.data[i * 4 + 3] >= 128;
    // each tile as the numbers of its 64 pixels in the picture
    const rawTiles = [];
    for (let ty = 0; ty < hgt; ty++) {
      for (let tx = 0; tx < w; tx++) {
        const t = new Uint32Array(64);
        for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) t[y * 8 + x] = (ty * 8 + y) * pw + tx * 8 + x;
        rawTiles.push(t);
      }
    }
    const sets = rawTiles.map((t) => {
      const keys = new Set();
      for (const p of t) if (opaque(p)) { const c = pool[global[p]]; keys.add((c[0] << 16) | (c[1] << 8) | c[2]); }
      if (keys.size <= 15) return keys;
      return new Set(medianCut([...keys].map(keyRgb), 15).map(BGR.snap).map((c) => (c[0] << 16) | (c[1] << 8) | c[2]));
    });
    const packed = packPalettes(sets, maxPal);
    if (packed.palettes.length === maxPal && sets.some((s, i) => [...s].some((k) => !packed.palettes[packed.assign[i]].includes(k)))) {
      warnings.push(`the tiles need more colours than ${maxPal} palettes of 15 hold: some are approximated`);
    }
    const subs = packed.palettes.map((keys) => [[0, 0, 0], ...keys.map(keyRgb)]);
    subs.forEach((sp, p) => sp.forEach((c, i) => { if (i) palette[(firstPalette + p) * 16 + i] = c; }));
    indexed = new Uint8Array(pw * ph);
    const tilePal = [];
    rawTiles.forEach((t, ti) => {
      // the palette that draws this tile best
      let best = packed.assign[ti], bestErr = Infinity;
      const cand = sets[ti].size ? subs.map((_, p) => p) : [0];
      for (const p of cand) {
        let err = 0;
        for (const px of t) if (opaque(px)) { const c = pool[global[px]]; err += colorDistance(c, subs[p][nearest(subs[p], c, 1)]); if (err >= bestErr) break; }
        if (err < bestErr || (err === bestErr && p === packed.assign[ti])) { bestErr = err; best = p; }
      }
      tilePal.push(subs.length ? best : 0);
      for (const px of t) indexed[px] = opaque(px) && subs.length ? nearest(subs[best], pool[global[px]], 1) : 0;
    });
    cellPal = (i) => firstPalette + tilePal[i];
  }
  const cut = cutTiles(indexed, pw, ph);
  const d = dedupe(cut, { flips: flips && !affine, keepFirstBlank: true });
  const cells = d.map.map((m, i) => ({ tile: m.tile + tileBase, h: m.h, v: m.v, pal: cellPal(i) }));
  const limit = affine ? 256 : 1024;
  if (d.tiles.length + tileBase > limit) warnings.push(`${d.tiles.length + tileBase} tiles: a ${affine ? "affine" : "regular"} map can reach only ${limit}`);
  return { tiles: d.tiles, palette, cells, w, h: hgt, warnings, bpp: eightBit ? 8 : 4 };
}

/** The bytes of a tile set + map + palette. */
export function tileData({ tiles, cells, palette, w, h: hgt, bpp, affine, palettes = 16, firstPalette = 0 }) {
  const t = encodeTiles(tiles.map((x) => (bpp === 4 ? x.map((v) => v & 15) : x)), bpp === 8 ? "gba8" : "gba4");
  const map = affine ? affineMap(cells) : packWords(regularMap(cells, w, hgt), 2, false);
  const pal = bpp === 8 ? palette : palette.slice(firstPalette * 16, (firstPalette + palettes) * 16);
  return { tiles: t, map, palette: packWords(pal.map(BGR.encode), 2, false) };
}

/** Problems with where tiles and map go in the 64 KB of background VRAM. */
export function vramWarnings({ tileBytes, mapBytes, charBase, screenBase }) {
  const out = [];
  const t0 = charBase * 0x4000, t1 = t0 + tileBytes, m0 = screenBase * 0x800, m1 = m0 + mapBytes;
  if (t1 > 0x10000) out.push(`the tiles end at ${hex(t1, 5)}, past background VRAM (0x10000)`);
  if (m1 > 0x10000) out.push(`the map ends at ${hex(m1, 5)}, past background VRAM`);
  if (t0 < m1 && m0 < t1) out.push(`the tiles (${hex(t0, 5)}-${hex(t1 - 1, 5)}) and the map (${hex(m0, 5)}-${hex(m1 - 1, 5)}) overlap`);
  return out;
}

/**
 * Source for a background: BGxCNT/DISPCNT constants, the data (as .incbin of project files or
 * inline tables) and a loader routine.
 */
export function backgroundSource(target, o) {
  const { label = "bg", bg = 0, affine = false, bpp = 4, size = 0, charBase = 0, screenBase = 31, priority = 0, wrap = false, mosaic = false,
    data, files = null, palOffset = 0, loader = true } = o;
  const s = syntax(target);
  const cnt = bgcnt({ priority, charBase, mosaic, bpp8: bpp === 8 || affine, screenBase, wrap, size });
  const mode = affine ? (bg === 2 ? 1 : 2) : 0;
  const dispcnt = mode | (0x100 << bg);
  const dims = affine ? `${AFFINE_SIZES[size] * 8}x${AFFINE_SIZES[size] * 8} affine` : `${REGULAR_SIZES[size][0] * 8}x${REGULAR_SIZES[size][1] * 8}`;
  const L = [];
  L.push(s.comment(`${label}: ${data.tiles.length / (bpp === 8 || affine ? 64 : 32)} tiles (${affine ? 8 : bpp}bpp) at char block ${charBase}, ` +
    `${dims} map at screen block ${screenBase}, ${data.palette.length / 2} colours`));
  L.push(`${label}_cnt = ${hex(cnt)}            @ BG${bg}CNT`);
  L.push(`${label}_dispcnt = ${hex(dispcnt)}        @ mode ${mode}, BG${bg} on`);
  const part = (name, bytes, size2, what) => {
    L.push(`        .align  2`);
    if (files) L.push(s.incbin(name, files[what]));
    else L.push(s.table(name, size2 === 2 ? Array.from({ length: bytes.length / 2 }, (_, i) => bytes[i * 2] | (bytes[i * 2 + 1] << 8)) : Array.from(bytes), { size: size2 }));
  };
  part(`${label}_tiles`, data.tiles, 1, "tiles");
  part(`${label}_map`, data.map, affine ? 1 : 2, "map");
  part(`${label}_pal`, data.palette, 2, "palette");
  if (loader) {
    const words = (n) => Math.ceil(n / 4);
    L.push("", s.comment(`Shows ${label} on BG${bg}: DMA 3 copies the palette, tiles and map, then the registers. ARM, uses r0-r3.`));
    L.push(`        .arm`, `        .align  2`, `${label}_show:`, `        ldr     r0, =REG_DMA3SAD`);
    L.push(...dma3(`${label}_pal`, `PALRAM + ${hex(palOffset * 2)}`, words(data.palette.length), "the palette"));
    L.push(...dma3(`${label}_tiles`, `VRAM + ${hex(charBase * 0x4000, 5)}`, words(data.tiles.length), "the tiles"));
    L.push(...dma3(`${label}_map`, `VRAM + ${hex(screenBase * 0x800, 5)}`, words(data.map.length), "the map"));
    if (affine) {
      L.push(`        ldr     r0, =${hex(bg === 2 ? 0x04000020 : 0x04000030, 8)}  @ BG${bg}PA: no rotation, scale 1, origin 0,0`);
      L.push(`        ldr     r1, =0x00000100         @ PA = 1.0, PB = 0`);
      L.push(`        ldr     r2, =0x01000000         @ PC = 0, PD = 1.0`);
      L.push(`        mov     r3, #0                  @ BG${bg}X`);
      L.push(`        mov     r12, #0                 @ BG${bg}Y`);
      L.push(`        stmia   r0, {r1-r3, r12}`);
    }
    L.push(`        ldr     r0, =REG_BG${bg}CNT`, `        ldr     r1, =${label}_cnt`, `        strh    r1, [r0]`);
    L.push(`        ldr     r0, =REG_DISPCNT`, `        ldr     r1, =${label}_dispcnt`, `        strh    r1, [r0]`);
    L.push(`        bx      lr`, `        .ltorg`);
  }
  return L.join("\n") + "\n";
}

function defaultPalette() {
  // 16 ramps of 16: sub-palette p is a hue, entry 0 transparent
  return Array.from({ length: 256 }, (_, i) => {
    const p = i >> 4, k = i & 15;
    if (!k) return [0, 0, 0];
    const a = (p / 16) * Math.PI * 2, l = k / 15;
    return BGR.snap([0, 2, 4].map((o) => Math.round(255 * l * (0.6 + 0.4 * Math.cos(a + o)))));
  });
}

register({
  id: "gba-tiles",
  name: "Tiled & affine backgrounds",
  group: "GBA graphics",
  description: "4bpp/8bpp tiles, regular and affine maps, per-tile palettes and BGxCNT, from a picture or drawn by hand",
  targets: ["gba"],
  open(ctx, root) {
    const st = {
      label: "bg", bpp: 4, affine: false, size: 0, bg: 0, charBase: 0, screenBase: 31, priority: 0, wrap: false, mosaic: false,
      palettes: 16, firstPalette: 0, dither: "none", flips: true, inline: false, loader: true, img: null, name: "",
      tiles: [new Uint8Array(64)], palette: defaultPalette(), map: emptyMap(32, 32), warnings: [],
    };
    const info = note("Drop a picture here, or draw tiles and place them on the map.");
    const warn = h("div", { class: "t-dim" });
    const edHolder = h("div", {});
    let ed = null;
    const usedPalettes = () => (st.bpp === 8 || st.affine ? 1 : Math.max(1, ...st.map.cells.map((c) => c.pal + 1)) - st.firstPalette);
    const data = () => tileData({
      tiles: st.tiles, cells: st.map.cells, palette: st.palette, w: st.map.w, h: st.map.h, bpp: st.affine ? 8 : st.bpp, affine: st.affine,
      palettes: clamp(usedPalettes(), 1, 16 - st.firstPalette), firstPalette: st.firstPalette,
    });
    const fileNames = () => ({ tiles: `${st.label}.tiles`, map: `${st.label}.map`, palette: `${st.label}.pal` });
    const files = () => {
      if (st.inline) return {};
      const d = data(), n = fileNames();
      return { [n.tiles]: d.tiles, [n.map]: d.map, [n.palette]: d.palette };
    };
    const src = () => {
      const d = data();
      const vw = vramWarnings({ tileBytes: d.tiles.length, mapBytes: d.map.length, charBase: st.charBase, screenBase: st.screenBase });
      warn.textContent = [...st.warnings, ...vw].map((w) => "⚠ " + w).join("\n");
      return backgroundSource(ctx.target, {
        ...st, bpp: st.affine ? 8 : st.bpp, data: d, files: st.inline ? null : fileNames(),
        palOffset: st.bpp === 8 || st.affine ? 0 : st.firstPalette * 16,
      });
    };
    const out = codeOutput(withFiles(ctx, files), src);
    const colorIn = h("input", { type: "color", style: { display: "none" } });
    let editing = -1;
    colorIn.addEventListener("input", () => {
      const v = colorIn.value;
      st.palette[editing] = BGR.snap([1, 3, 5].map((k) => parseInt(v.slice(k, k + 2), 16)));
      ed.redraw(); out.refresh();
    });
    const buildEditor = () => {
      edHolder.replaceChildren();
      const eight = st.bpp === 8 || st.affine;
      ed = new TileEditor(edHolder, {
        tiles: st.tiles, colors: eight ? 256 : 16, palette: st.palette, palettes: eight ? 1 : 16, map: st.map,
        flips: !st.affine, maxTiles: st.affine ? 256 : 1024,
        onchange: () => { st.tiles = ed.tiles; out.refresh(); },
        oncolor: (i) => { editing = i; const c = st.palette[i]; colorIn.value = "#" + c.map((v) => v.toString(16).padStart(2, "0")).join(""); colorIn.click(); },
      });
      st.tiles = ed.tiles;
      out.refresh();
    };
    const mapDims = () => (st.affine ? [AFFINE_SIZES[st.size], AFFINE_SIZES[st.size]] : REGULAR_SIZES[st.size]);
    const resize = () => {
      const [w, hh] = mapDims();
      if (st.map.w === w && st.map.h === hh) return;
      const m = emptyMap(w, hh);
      for (let y = 0; y < Math.min(hh, st.map.h); y++) for (let x = 0; x < Math.min(w, st.map.w); x++) m.cells[y * w + x] = st.map.cells[y * st.map.w + x];
      st.map = m;
    };
    const convert = () => {
      if (!st.img) { resize(); buildEditor(); return; }
      const r = convertTiles(st.img, { bpp: st.bpp, affine: st.affine, size: st.size, palettes: st.palettes, firstPalette: st.firstPalette, dither: st.dither, flips: st.flips });
      st.tiles = r.tiles; st.palette = r.palette; st.map = { w: r.w, h: r.h, cells: r.cells }; st.warnings = r.warnings;
      info.textContent = `${st.name}: ${st.img.width}x${st.img.height} -> ${r.tiles.length} unique tiles`;
      buildEditor();
    };
    const sizeSel = h("span", {});
    const sizeOptions = () => {
      const opts = st.affine ? AFFINE_SIZES.map((n, i) => [i, `${n * 8}x${n * 8} (${n * n} bytes)`]) : REGULAR_SIZES.map(([w, hh], i) => [i, `${w * 8}x${hh * 8} (${w * hh / 512} screen block${w * hh > 1024 ? "s" : ""})`]);
      sizeSel.replaceChildren(select(opts, st.size, (v) => { st.size = Number(v); convert(); }));
    };
    sizeOptions();
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const bgSel = select([0, 1, 2, 3].map((n) => [n, `BG${n}`]), 0, (v) => { st.bg = Number(v); if (st.affine && st.bg < 2) { st.bg = 2; bgSel.value = "2"; } out.refresh(); });
    const left = h("div", {},
      row(imagePicker(root, (img, f) => { st.img = img; st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label; convert(); }),
        button("Clear picture", () => { st.img = null; st.warnings = []; st.tiles = [new Uint8Array(64)]; st.map = emptyMap(...mapDims()); info.textContent = "Drawing by hand."; buildEditor(); })),
      info,
      section("Background",
        field("Kind", select([["regular", "regular (text) BG"], ["affine", "affine (rotation/scaling) BG"]], "regular", (v) => {
          st.affine = v === "affine"; st.size = 0;
          if (st.affine && st.bg < 2) st.bg = 2;
          bgSel.value = String(st.bg); sizeOptions(); convert();
        })),
        field("Colours", select([[4, "4bpp: 16 palettes of 16"], [8, "8bpp: 256 colours"]], 4, (v) => { st.bpp = Number(v); convert(); })),
        field("Size", sizeSel),
        field("BG", bgSel),
        field("Char base block", select([0, 1, 2, 3].map((n) => [n, `${n} (${hex(0x06000000 + n * 0x4000, 8)})`]), 0, (v) => { st.charBase = Number(v); out.refresh(); })),
        field("Screen base block", number(31, { min: 0, max: 31, oninput: (v) => { st.screenBase = clamp(v | 0, 0, 31); out.refresh(); } })),
        field("Priority", number(0, { min: 0, max: 3, oninput: (v) => { st.priority = clamp(v | 0, 0, 3); out.refresh(); } })),
        row(checkbox(false, (v) => { st.mosaic = v; out.refresh(); }, "mosaic"), checkbox(false, (v) => { st.wrap = v; out.refresh(); }, "affine wrap-around")),
      ),
      section("Picture import",
        field("Palettes (4bpp)", number(16, { min: 1, max: 16, oninput: (v) => { st.palettes = clamp(v | 0, 1, 16); convert(); } })),
        field("First palette", number(0, { min: 0, max: 15, oninput: (v) => { st.firstPalette = clamp(v | 0, 0, 15); convert(); } })),
        field("Dither", select([["none", "none"], ["floyd", "Floyd-Steinberg"], ["ordered", "ordered"]], "none", (v) => { st.dither = v; convert(); })),
        checkbox(true, (v) => { st.flips = v; convert(); }, "reuse flipped tiles (regular maps)"),
      ),
      section("Output",
        field("Label", labelIn),
        row(checkbox(false, (v) => { st.inline = v; out.refresh(); }, "inline tables (no project files)"), checkbox(true, (v) => { st.loader = v; out.refresh(); }, "loader routine")),
      ),
      warn, colorIn,
    );
    root.append(split(left, h("div", {}, edHolder, out)));
    buildEditor();
  },
});

// ============================================================================ affine matrices

/** 8.8 fixed point, as a signed 16-bit value. */
export const fx8 = (v) => clamp(Math.round(v * 256), -32768, 32767);

/**
 * The affine parameters (8.8) that show a sprite or background rotated by `angle` degrees
 * (counter-clockwise on screen) and zoomed by zx, zy (2 = twice as large). The hardware maps
 * screen to texture, so this is the inverse: PA = cos/zx, PB = -sin/zx, PC = sin/zy, PD = cos/zy.
 */
export function affineParams(angle, zx = 1, zy = 1) {
  const a = angle * Math.PI / 180, c = Math.cos(a), sn = Math.sin(a);
  return { pa: fx8(c / zx), pb: fx8(-sn / zx), pc: fx8(sn / zy), pd: fx8(c / zy) };
}

/**
 * BGxX/BGxY (20.8) so that texture point (tx, ty) shows at screen point (sx, sy):
 * ref = t - P * s.
 */
export function bgReference({ pa, pb, pc, pd }, tx, ty, sx, sy) {
  return { x: Math.round(tx * 256) - (pa * sx + pb * sy), y: Math.round(ty * 256) - (pc * sx + pd * sy) };
}

/** A sine table: n entries for a full turn, `frac` fraction bits (12: 4.12, 8: 8.8). */
export const sinLut = (n, frac) => Array.from({ length: n }, (_, i) => clamp(Math.round(Math.sin(i * 2 * Math.PI / n) * (1 << frac)), -32768, 32767));

/** Source for affine parameters. kind "sprite" (OAM group `index`) or "bg" (BG2/BG3 with the reference point). */
export function affineSource(target, { label = "affine", kind = "sprite", index = 0, bg = 2, p, ref = { x: 0, y: 0 }, lut = null, code = true }) {
  const s = syntax(target);
  const L = [];
  const f = (v) => (v / 256).toFixed(4);
  L.push(s.comment(`PA ${f(p.pa)}  PB ${f(p.pb)}  PC ${f(p.pc)}  PD ${f(p.pd)} (8.8 fixed point)` + (kind === "bg" ? `, reference ${(ref.x / 256).toFixed(2)}, ${(ref.y / 256).toFixed(2)} (20.8)` : "")));
  for (const k of ["pa", "pb", "pc", "pd"]) L.push(`${label}_${k} = ${p[k]}`);
  if (kind === "bg") { L.push(`${label}_x = ${ref.x}`); L.push(`${label}_y = ${ref.y}`); }
  if (code) {
    L.push("", `        .arm`, `        .align  2`);
    if (kind === "sprite") {
      L.push(s.comment(`Sets OAM affine group ${index} (PA..PD sit in the 4th halfword of OAM entries ${index * 4}..${index * 4 + 3}). Uses r0, r1.`));
      L.push(`${label}_set:`, `        ldr     r0, =OAM + ${index * 32 + 6}`);
      ["pa", "pb", "pc", "pd"].forEach((k, i) => { L.push(`        ldr     r1, =${label}_${k} & 0xFFFF`, `        strh    r1, [r0${i ? ", #" + i * 8 : ""}]`); });
    } else {
      L.push(s.comment(`Sets BG${bg}PA..PD, BG${bg}X and BG${bg}Y. Uses r0-r3, r12.`));
      L.push(`${label}_set:`, `        ldr     r0, =${hex(bg === 2 ? 0x04000020 : 0x04000030, 8)}  @ BG${bg}PA`);
      L.push(`        ldr     r1, =(${label}_pa & 0xFFFF) | (${label}_pb << 16)`);
      L.push(`        ldr     r2, =(${label}_pc & 0xFFFF) | (${label}_pd << 16)`);
      L.push(`        ldr     r3, =${label}_x`, `        ldr     r12, =${label}_y`, `        stmia   r0, {r1-r3, r12}`);
    }
    L.push(`        bx      lr`, `        .ltorg`);
  }
  if (lut) {
    L.push("", `        .align  2`);
    L.push(s.words(`${label}_sin`, lut.values, { hex: false, title: `sin(i * 2 pi / ${lut.values.length}) in ${16 - lut.frac}.${lut.frac} fixed point; cos(i) = sin(i + ${lut.values.length / 4})` }));
  }
  return L.join("\n") + "\n";
}

function testPattern(n = 64) {
  const img = blankImage(n, n);
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      const chk = ((x >> 3) + (y >> 3)) & 1;
      let c = chk ? [70, 90, 160] : [200, 210, 240];
      if (x < 2 || y < 2 || x >= n - 2 || y >= n - 2) c = [240, 80, 60];
      // an "F" to show orientation
      const fx = x - n / 4, fy = y - n / 4;
      if ((fx >= 0 && fx < 6 && fy >= 0 && fy < n / 2) || (fy >= 0 && fy < 6 && fx >= 0 && fx < n / 2.5) || (fy >= n / 5 && fy < n / 5 + 6 && fx >= 0 && fx < n / 3.5)) c = [255, 220, 40];
      img.data.set([...c, 255], (y * n + x) * 4);
    }
  }
  return img;
}

/** Renders what the hardware shows: a sprite (w x h, double size or not) or a background. */
export function renderAffine(tex, { kind, p, ref, sx = 120, sy = 80, w = 64, hgt = 64, double = false, wrap = false }) {
  const out = blankImage(240, 160);
  for (let i = 0; i < 240 * 160; i++) out.data.set([24, 24, 32, 255], i * 4);
  const put = (x, y, tx, ty) => {
    if (wrap) { tx = ((tx % tex.width) + tex.width) % tex.width; ty = ((ty % tex.height) + tex.height) % tex.height; }
    if (tx < 0 || ty < 0 || tx >= tex.width || ty >= tex.height) return;
    const s = (ty * tex.width + tx) * 4;
    if (tex.data[s + 3] < 128) return;
    out.data.set(tex.data.subarray(s, s + 3), (y * 240 + x) * 4);
  };
  if (kind === "bg") {
    for (let y = 0; y < 160; y++) for (let x = 0; x < 240; x++) put(x, y, (ref.x + p.pa * x + p.pb * y) >> 8, (ref.y + p.pc * x + p.pd * y) >> 8);
  } else {
    const bw = double ? w * 2 : w, bh = double ? hgt * 2 : hgt;
    const x0 = sx - bw / 2, y0 = sy - bh / 2;
    for (let y = 0; y < bh; y++) {
      for (let x = 0; x < bw; x++) {
        const X = x0 + x, Y = y0 + y;
        if (X < 0 || Y < 0 || X >= 240 || Y >= 160) continue;
        const dx = x - bw / 2, dy = y - bh / 2;
        const tx = ((p.pa * dx + p.pb * dy) >> 8) + w / 2, ty = ((p.pc * dx + p.pd * dy) >> 8) + hgt / 2;
        if (tx >= 0 && ty >= 0 && tx < w && ty < hgt) put(X, Y, Math.floor(tx * tex.width / w), Math.floor(ty * tex.height / hgt));
      }
    }
    // the bounding box
    for (let k = 0; k < bw; k++) for (const Y of [y0, y0 + bh - 1]) { const X = x0 + k; if (X >= 0 && X < 240 && Y >= 0 && Y < 160) out.data.set([90, 255, 90], (Y * 240 + X) * 4); }
    for (let k = 0; k < bh; k++) for (const X of [x0, x0 + bw - 1]) { const Y = y0 + k; if (X >= 0 && X < 240 && Y >= 0 && Y < 160) out.data.set([90, 255, 90], (Y * 240 + X) * 4); }
  }
  return out;
}

register({
  id: "gba-affine",
  name: "Affine matrix calculator",
  group: "GBA graphics",
  description: "Rotation and scaling: OAM PA-PD for sprites, BGxPA-PD and the 20.8 reference point for backgrounds, sine tables",
  targets: ["gba"],
  open(ctx, root) {
    const st = { kind: "sprite", angle: 30, zx: 1, zy: 1, index: 0, bg: 2, w: 64, hgt: 64, double: true, wrap: true,
      tcx: 32, tcy: 32, scx: 120, scy: 80, label: "affine", lut: false, lutN: 256, lutFrac: 12, tex: testPattern(64) };
    const canvas = pixelCanvas(240, 160, 2);
    const values = h("pre", { class: "t-code" });
    const params = () => affineParams(st.angle, st.zx, st.zy);
    const ref = (p) => bgReference(p, st.tcx, st.tcy, st.scx, st.scy);
    const src = () => {
      const p = params();
      return affineSource(ctx.target, { label: st.label, kind: st.kind, index: st.index, bg: st.bg, p, ref: ref(p), lut: st.lut ? { values: sinLut(st.lutN, st.lutFrac), frac: st.lutFrac } : null });
    };
    const out = codeOutput(ctx, src);
    const update = () => {
      const p = params(), r = ref(p);
      const over = [p.pa, p.pb, p.pc, p.pd].some((v) => v === 32767 || v === -32768);
      values.textContent = `PA ${hex(p.pa & 0xFFFF)} (${p.pa})   PB ${hex(p.pb & 0xFFFF)} (${p.pb})\nPC ${hex(p.pc & 0xFFFF)} (${p.pc})   PD ${hex(p.pd & 0xFFFF)} (${p.pd})` +
        (st.kind === "bg" ? `\nBG${st.bg}X ${hex(r.x >>> 0, 8)} (${r.x})   BG${st.bg}Y ${hex(r.y >>> 0, 8)} (${r.y})` : "") +
        (over ? "\n⚠ a value is out of the 8.8 range (-128..127.996): zoom less" : "") +
        (st.kind === "sprite" && !st.double && (st.zx > 1 || st.zy > 1 || st.angle % 90) ? "\nThe sprite is clipped to its box: set double size." : "");
      canvas.put(toImageData(renderAffine(st.tex, { kind: st.kind, p, ref: r, sx: st.scx, sy: st.scy, w: st.w, hgt: st.hgt, double: st.double, wrap: st.wrap })));
      out.refresh();
    };
    const sizes = [];
    OBJ_SIZES.forEach((row2, shape) => row2.forEach(([w, hh], size) => sizes.push([`${shape},${size}`, `${w}x${hh}`])));
    const spriteOpts = section("Sprite",
      field("Affine group", number(0, { min: 0, max: 31, oninput: (v) => { st.index = clamp(v | 0, 0, 31); update(); } })),
      field("Size", select(sizes, "0,3", (v) => { const [a, b] = v.split(",").map(Number); [st.w, st.hgt] = OBJ_SIZES[a][b]; update(); })),
      checkbox(true, (v) => { st.double = v; update(); }, "double size (attr0 bit 9): room to rotate"),
    );
    const bgOpts = section("Background",
      field("BG", select([[2, "BG2"], [3, "BG3"]], 2, (v) => { st.bg = Number(v); update(); })),
      field("Texture centre x", number(st.tcx, { oninput: (v) => { st.tcx = v; update(); } })),
      field("Texture centre y", number(st.tcy, { oninput: (v) => { st.tcy = v; update(); } })),
      checkbox(true, (v) => { st.wrap = v; update(); }, "wrap-around (preview)"),
    );
    bgOpts.style.display = "none";
    const left = h("div", {},
      row(imagePicker(root, (img) => { st.tex = img; st.tcx = img.width / 2; st.tcy = img.height / 2; update(); }, "Preview image…")),
      field("For", select([["sprite", "a sprite (OAM)"], ["bg", "a background (BG2/BG3)"]], "sprite", (v) => {
        st.kind = v; spriteOpts.style.display = v === "sprite" ? "" : "none"; bgOpts.style.display = v === "bg" ? "" : "none"; update();
      })),
      field("Angle (°)", slider(st.angle, { min: -180, max: 180, oninput: (v) => { st.angle = v; update(); } })),
      field("Zoom x", slider(1, { min: 0.25, max: 4, step: 0.05, format: (v) => v.toFixed(2), oninput: (v) => { st.zx = v; update(); } })),
      field("Zoom y", slider(1, { min: 0.25, max: 4, step: 0.05, format: (v) => v.toFixed(2), oninput: (v) => { st.zy = v; update(); } })),
      field("Screen centre x", number(st.scx, { oninput: (v) => { st.scx = v; update(); } })),
      field("Screen centre y", number(st.scy, { oninput: (v) => { st.scy = v; update(); } })),
      spriteOpts, bgOpts,
      section("Output",
        field("Label", text(st.label, (v) => { st.label = labelFrom(v); update(); })),
        checkbox(false, (v) => { st.lut = v; update(); }, "sine table"),
        field("Table entries", select([64, 128, 256, 512, 1024], 256, (v) => { st.lutN = Number(v); update(); })),
        field("Fixed point", select([[12, "4.12"], [14, "2.14"], [8, "8.8"]], 12, (v) => { st.lutFrac = Number(v); update(); })),
      ),
    );
    root.append(split(left, h("div", {}, canvas, values, out)));
    update();
  },
});

// ============================================================================ OAM

/** OBJ sizes in pixels: [shape][size] (shape 0 square, 1 wide, 2 tall). */
export const OBJ_SIZES = [
  [[8, 8], [16, 16], [32, 32], [64, 64]],
  [[16, 8], [32, 8], [32, 16], [64, 32]],
  [[8, 16], [8, 32], [16, 32], [32, 64]],
];

export const newSprite = (o = {}) => ({ x: 0, y: 0, shape: 0, size: 1, affine: false, double: false, hidden: false, mode: 0, mosaic: false, bpp8: false,
  hflip: false, vflip: false, affIndex: 0, tile: 0, priority: 0, palette: 0, ...o });

/** A sprite's three OAM attributes. */
export function oamAttributes(s) {
  const a0 = (s.y & 0xFF) | (s.affine ? 0x100 : 0) | ((s.affine ? s.double : s.hidden) ? 0x200 : 0) | ((s.mode & 3) << 10) |
    (s.mosaic ? 0x1000 : 0) | (s.bpp8 ? 0x2000 : 0) | ((s.shape & 3) << 14);
  const a1 = (s.x & 0x1FF) | (s.affine ? (s.affIndex & 31) << 9 : (s.hflip ? 0x1000 : 0) | (s.vflip ? 0x2000 : 0)) | ((s.size & 3) << 14);
  const a2 = (s.tile & 0x3FF) | ((s.priority & 3) << 10) | ((s.palette & 15) << 12);
  return [a0, a1, a2];
}

/** OAM attributes -> a sprite (x and y as signed screen positions). */
export function decodeOam(a0, a1, a2) {
  const affine = !!(a0 & 0x100);
  let x = a1 & 0x1FF, y = a0 & 0xFF;
  if (x >= 240) x -= 512;
  if (y >= 160) y -= 256;
  return newSprite({ x, y, shape: a0 >> 14, size: a1 >> 14, affine, double: affine && !!(a0 & 0x200), hidden: !affine && !!(a0 & 0x200),
    mode: (a0 >> 10) & 3, mosaic: !!(a0 & 0x1000), bpp8: !!(a0 & 0x2000), hflip: !affine && !!(a1 & 0x1000), vflip: !affine && !!(a1 & 0x2000),
    affIndex: affine ? (a1 >> 9) & 31 : 0, tile: a2 & 0x3FF, priority: (a2 >> 10) & 3, palette: a2 >> 12 });
}

/** Tiles a sprite uses (4bpp tiles; 8bpp sprites take two each). */
export function spriteTiles(s) { const [w, hh] = OBJ_SIZES[s.shape][s.size]; return (w / 8) * (hh / 8) * (s.bpp8 ? 2 : 1); }

/** OAM entries as .hword rows (attr0, attr1, attr2, 0) plus a DMA routine copying them to OAM. */
export function oamSource(target, sprites, { label = "sprites", code = true, hideRest = true } = {}) {
  const s = syntax(target);
  const L = [s.comment(`${sprites.length} OAM entries: attr0, attr1, attr2 and the affine slot (0)`), `        .align  2`, `${label}:`];
  sprites.forEach((sp, i) => {
    const [w, hh] = OBJ_SIZES[sp.shape][sp.size];
    const a = oamAttributes(sp);
    L.push(`        .hword  ${hex(a[0])}, ${hex(a[1])}, ${hex(a[2])}, 0x0000  @ ${i}: ${w}x${hh} at ${sp.x},${sp.y}, tile ${sp.tile}` +
      (sp.affine ? `, affine ${sp.affIndex}${sp.double ? " double" : ""}` : "") + (sp.hidden ? ", hidden" : ""));
  });
  L.push(`${label}_count = ${sprites.length}`);
  if (code) {
    L.push("", s.comment(`Copies the entries to OAM with DMA 3${hideRest ? " and hides the other sprites" : ""}. ARM, uses r0-r3.`));
    L.push(`        .arm`, `        .align  2`, `${label}_load:`, `        ldr     r0, =REG_DMA3SAD`);
    L.push(...dma3(label, "OAM", sprites.length * 2, "the entries"));
    if (hideRest && sprites.length < 128) {
      L.push(`        ldr     r1, =OAM + ${sprites.length * 8}`, `        mov     r2, #0x200            @ attr0 bit 9 without bit 8: not drawn`,
        `        mov     r3, #${128 - sprites.length}`, `1:      strh    r2, [r1], #8`, `        subs    r3, r3, #1`, `        bne     1b`);
    }
    L.push(`        bx      lr`, `        .ltorg`);
  }
  return L.join("\n") + "\n";
}

register({
  id: "gba-oam",
  name: "OAM sprite editor",
  group: "GBA graphics",
  description: "Lay out sprites: the 12 shapes and sizes, every attribute bit, and the OAM entries to load",
  targets: ["gba"],
  open(ctx, root) {
    const st = { sprites: [newSprite({ x: 40, y: 40, size: 2 })], sel: 0, label: "sprites", hideRest: true };
    const canvas = pixelCanvas(240, 160, 2);
    canvas.style.cursor = "move";
    const listSel = h("select", { size: 8, style: { width: "100%" } });
    const attrs = h("pre", { class: "t-code" });
    const out = codeOutput(ctx, () => oamSource(ctx.target, st.sprites, { label: st.label, hideRest: st.hideRest }));
    const fieldsBox = h("div", {});
    const cur = () => st.sprites[st.sel];
    const COLORS = [[230, 90, 80], [90, 200, 110], [90, 140, 240], [230, 200, 70], [200, 100, 220], [80, 210, 210]];
    const draw = () => {
      const g = canvas.ctx;
      g.fillStyle = "#181820"; g.fillRect(0, 0, 240, 160);
      // lower priority numbers are drawn on top; draw the others first
      const order = st.sprites.map((s, i) => i).sort((a, b) => st.sprites[b].priority - st.sprites[a].priority || b - a);
      for (const i of order) {
        const s = st.sprites[i];
        if (!s.affine && s.hidden) continue;
        let [w, hh] = OBJ_SIZES[s.shape][s.size];
        const box = s.affine && s.double ? [w * 2, hh * 2] : [w, hh];
        const c = COLORS[i % COLORS.length];
        for (const ox of [0, -512, 512]) {
          for (const oy of [0, -256]) {
            let x = (s.x & 0x1FF) + ox, y = (s.y & 0xFF) + oy;
            g.fillStyle = `rgba(${c},${s.mode === 1 ? 0.35 : 0.7})`;
            g.fillRect(x, y, box[0], box[1]);
            if (s.affine && s.double) { g.strokeStyle = `rgb(${c})`; g.strokeRect(x + w / 2 + 0.5, y + hh / 2 + 0.5, w - 1, hh - 1); }
            g.strokeStyle = i === st.sel ? "#fff" : `rgb(${c})`;
            g.strokeRect(x + 0.5, y + 0.5, box[0] - 1, box[1] - 1);
            g.fillStyle = "#fff"; g.font = "8px monospace";
            g.fillText(String(i) + (s.hflip ? "⇆" : "") + (s.vflip ? "⇅" : ""), x + 2, y + 8);
          }
        }
      }
    };
    const refreshList = () => {
      listSel.replaceChildren(...st.sprites.map((s, i) => {
        const [w, hh] = OBJ_SIZES[s.shape][s.size];
        return h("option", { value: String(i) }, `${i}: ${w}x${hh} at ${s.x},${s.y} tile ${s.tile}`);
      }));
      listSel.value = String(st.sel);
    };
    const update = () => {
      const s = cur();
      const a = oamAttributes(s);
      let tiles = 0;
      st.sprites.forEach((sp) => { tiles += spriteTiles(sp); });
      attrs.textContent = `attr0 ${hex(a[0])}  attr1 ${hex(a[1])}  attr2 ${hex(a[2])}\n` +
        `this sprite uses ${spriteTiles(s)} tiles (1D mapping: tiles ${s.tile}..${s.tile + spriteTiles(s) - 1}); all: ${tiles}` +
        (s.bpp8 && s.tile & 1 ? "\n⚠ 8bpp sprites should start on an even tile" : "");
      refreshList(); draw(); out.refresh();
    };
    const buildFields = () => {
      const s = cur();
      const num = (k, min, max) => number(s[k], { min, max, oninput: (v) => { s[k] = clamp(v | 0, min, max); update(); } });
      const chk = (k, t) => checkbox(s[k], (v) => { s[k] = v; buildFields(); update(); }, t);
      // the 12 shapes and sizes
      const grid = h("div", { style: { display: "grid", gridTemplateColumns: "repeat(4, auto)", gap: "4px", justifyContent: "start" } });
      OBJ_SIZES.forEach((sizes, shape) => sizes.forEach(([w, hh], size) => {
        const on = s.shape === shape && s.size === size;
        const box = h("div", { style: { width: `${w / 2}px`, height: `${hh / 2}px`, background: on ? "#7dff4f" : "#567", margin: "auto" } });
        grid.append(h("button", { type: "button", class: on ? "primary" : "", title: `shape ${shape}, size ${size}`, style: { width: "52px", height: "56px", padding: "2px", display: "flex", flexDirection: "column", justifyContent: "space-between" },
          onclick: () => { s.shape = shape; s.size = size; buildFields(); update(); } }, box, h("small", {}, `${w}x${hh}`)));
      }));
      fieldsBox.replaceChildren(
        grid,
        section("Attribute 0",
          field("Y (0-255)", num("y", -128, 255)),
          row(chk("affine", "affine"), s.affine ? chk("double", "double size") : chk("hidden", "hidden")),
          field("Mode", select([[0, "normal"], [1, "semi-transparent"], [2, "OBJ window"]], s.mode, (v) => { s.mode = Number(v); update(); })),
          row(chk("mosaic", "mosaic"), chk("bpp8", "256 colours")),
        ),
        section("Attribute 1",
          field("X (0-511)", num("x", -256, 511)),
          s.affine ? field("Affine group", num("affIndex", 0, 31)) : row(chk("hflip", "flip ⇆"), chk("vflip", "flip ⇅")),
        ),
        section("Attribute 2",
          field("Tile", num("tile", 0, 1023)),
          field("Priority", num("priority", 0, 3)),
          s.bpp8 ? null : field("Palette", num("palette", 0, 15)),
        ),
      );
    };
    listSel.addEventListener("change", () => { st.sel = Number(listSel.value); buildFields(); update(); });
    let drag = null;
    canvas.addEventListener("mousedown", (e) => {
      const [px, py] = canvas.pixelAt(e);
      for (let i = st.sprites.length - 1; i >= 0; i--) {
        const s = st.sprites[i];
        const [w, hh] = OBJ_SIZES[s.shape][s.size];
        const k = s.affine && s.double ? 2 : 1;
        const x = s.x >= 240 ? s.x - 512 : s.x, y = s.y >= 160 ? s.y - 256 : s.y;
        if (px >= x && py >= y && px < x + w * k && py < y + hh * k) { st.sel = i; drag = [px - x, py - y]; buildFields(); update(); return; }
      }
    });
    canvas.addEventListener("mousemove", (e) => {
      if (!drag || !e.buttons) { drag = null; return; }
      const [px, py] = canvas.pixelAt(e);
      const s = cur();
      s.x = px - drag[0]; s.y = py - drag[1];
      buildFields(); update();
    });
    const left = h("div", {},
      row(button("Add", () => { if (st.sprites.length < 128) { st.sprites.push(newSprite({ ...cur(), x: (cur().x + 16) % 240, tile: cur().tile + spriteTiles(cur()) })); st.sel = st.sprites.length - 1; buildFields(); update(); } }),
        button("Delete", () => { if (st.sprites.length > 1) { st.sprites.splice(st.sel, 1); st.sel = Math.min(st.sel, st.sprites.length - 1); buildFields(); update(); } }),
        button("Up", () => { if (st.sel > 0) { const s = st.sprites.splice(st.sel, 1)[0]; st.sprites.splice(--st.sel, 0, s); update(); } })),
      listSel, fieldsBox,
      section("Output",
        field("Label", text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); })),
        checkbox(true, (v) => { st.hideRest = v; out.refresh(); }, "hide the other OAM entries"),
      ),
    );
    root.append(split(left, h("div", {}, canvas, note("Drag sprites to move them. Lower entries are drawn over higher ones at the same priority."), attrs, out)));
    buildFields(); update();
  },
});

// ============================================================================ Direct Sound

export const GBA_CLOCK = 16777216;
/** Cycles a frame (228 lines of 1232 cycles). */
export const FRAME_CYCLES = 280896;
/** Timer reload for a sample rate. */
export const timerReload = (rate) => clamp(65536 - Math.round(GBA_CLOCK / rate), 0, 65535);
/** The rate a reload value actually gives. */
export const reloadRate = (reload) => GBA_CLOCK / (65536 - reload);

/** Mono samples -> signed 8-bit PCM at `rate`, padded with silence to a multiple of 16 bytes. */
export function toPcm8(samples, fromRate, rate, { gain = 1, norm = true } = {}) {
  let s = resample(samples, fromRate, rate);
  if (norm) s = normalize(s, 0.99);
  const n = Math.ceil(s.length / 16) * 16, out = new Int8Array(n);
  for (let i = 0; i < s.length; i++) out[i] = clamp(Math.round(s[i] * gain * 127), -128, 127);
  return out;
}

/** Direct Sound source: constants, the .incbin and play/stop routines (timer, DMA, SOUNDCNT). */
export function directSoundSource(target, { label = "sound", file, rate, length, timer = 0, fifo = "A", code = true }) {
  const s = syntax(target);
  const reload = timerReload(rate);
  const real = reloadRate(reload);
  const frames = Math.ceil(length / (real * FRAME_CYCLES / GBA_CLOCK));
  const B = fifo === "B";
  // SOUNDCNT_H: PSG at 100%, DMA A/B at 100%, both speakers, the timer, FIFO reset
  const cnt = 2 | (B ? 0x08 | 0x3000 | (timer ? 0x4000 : 0) | 0x8000 : 0x04 | 0x300 | (timer ? 0x400 : 0) | 0x800);
  const dma = B ? { sad: 0x040000C8, n: 2 } : { sad: 0x040000BC, n: 1 };
  const L = [];
  L.push(s.comment(`${label}: ${length} signed 8-bit samples at ${real.toFixed(1)} Hz (timer ${timer} reload ${reload}), FIFO ${fifo}, ${frames} frames`));
  L.push(`${label}_reload = ${reload}`, `${label}_length = ${length}`, `${label}_frames = ${frames}       @ vblanks it lasts: stop it then`);
  L.push(`        .align  2`, s.incbin(label, file));
  if (code) {
    L.push("", s.comment(`Plays ${label}: timer ${timer} paces the samples, DMA ${dma.n} refills FIFO ${fifo}. ARM, uses r0-r3.`));
    L.push(`        .arm`, `        .align  2`, `${label}_play:`);
    L.push(`        ldr     r0, =REG_SOUNDCNT_X`, `        mov     r1, #0x80               @ sound on`, `        strh    r1, [r0]`);
    L.push(`        ldr     r0, =REG_SOUNDCNT_H`, `        ldr     r1, =${hex(cnt)}             @ DMA ${fifo} 100%, left+right, timer ${timer}, FIFO reset`, `        strh    r1, [r0]`);
    L.push(`        ldr     r0, =${hex(dma.sad, 8)}         @ DMA${dma.n}SAD`);
    L.push(`        mov     r1, #0`, `        str     r1, [r0, #8]            @ stop the channel so it restarts from the new address`);
    L.push(`        ldr     r1, =${label}`, `        ldr     r2, =${hex(B ? 0x040000A4 : 0x040000A0, 8)}         @ FIFO_${fifo}`);
    L.push(`        ldr     r3, =0xB6400000         @ enable, sound FIFO timing, 32-bit, repeat, fixed destination`);
    L.push(`        stmia   r0, {r1-r3}`);
    L.push(`        ldr     r0, =REG_TM${timer}CNT_L`, `        ldr     r1, =0x00800000 | ${label}_reload  @ reload; TM${timer}CNT_H: on, 1-cycle prescaler`, `        str     r1, [r0]`);
    L.push(`        bx      lr`);
    L.push("", `${label}_stop:`, `        ldr     r0, =REG_TM${timer}CNT_L`, `        mov     r1, #0`, `        str     r1, [r0]`);
    L.push(`        ldr     r0, =${hex(dma.sad + 8, 8)}         @ DMA${dma.n}CNT`, `        str     r1, [r0]`, `        bx      lr`, `        .ltorg`);
  }
  return L.join("\n") + "\n";
}

/** What the hardware plays: 8-bit samples held for a sample period (upsampled by holding). */
function holdUpsample(pcm, rate) {
  const k = Math.max(1, Math.ceil(32000 / rate));
  const out = new Float32Array(pcm.length * k);
  for (let i = 0; i < out.length; i++) out[i] = pcm[(i / k) | 0] / 128;
  return { samples: out, rate: rate * k };
}

const DS_RATES = [5734, 8000, 10512, 11025, 13379, 16384, 18157, 21024, 22050, 26758, 31536, 32768];

async function loadSound(f) {
  const b = await readBytes(f);
  try { return parseWav(b); } catch (e) { return decodeFile(f); }
}

function waveCanvas(width = 480, height = 100) {
  const c = pixelCanvas(width, height, 1);
  c.draw = (samples, color = "#7dff4f", marks = []) => {
    const g = c.ctx;
    g.fillStyle = "#181820"; g.fillRect(0, 0, width, height);
    g.strokeStyle = "#333"; g.beginPath(); g.moveTo(0, height / 2); g.lineTo(width, height / 2); g.stroke();
    g.fillStyle = color;
    const n = samples.length;
    for (let x = 0; x < width && n; x++) {
      let lo = 1, hi = -1;
      for (let i = Math.floor(x * n / width); i < Math.max(Math.floor(x * n / width) + 1, Math.floor((x + 1) * n / width)); i++) { const v = samples[i] || 0; lo = Math.min(lo, v); hi = Math.max(hi, v); }
      g.fillRect(x, (1 - hi) * height / 2, 1, Math.max(1, (hi - lo) * height / 2));
    }
    g.fillStyle = "#ff5"; for (const m of marks) g.fillRect(Math.round(m * width), 0, 1, height);
  };
  return c;
}

register({
  id: "gba-directsound",
  name: "Direct Sound converter",
  group: "GBA sound",
  description: "A sound file as signed 8-bit PCM with its timer reload and the timer/DMA/SOUNDCNT setup to play it",
  targets: ["gba"],
  open(ctx, root) {
    const st = { src: null, name: "", label: "sound", rate: 13379, timer: 0, fifo: "A", gain: 1, norm: true, pcm: null };
    const wave = waveCanvas();
    const info = note("Drop a WAV (or any sound the browser can read) here.");
    const fileName = () => `${st.label}.pcm8`;
    const files = () => (st.pcm ? { [fileName()]: new Uint8Array(st.pcm.buffer) } : {});
    const src = () => st.pcm ? directSoundSource(ctx.target, { label: st.label, file: fileName(), rate: st.rate, length: st.pcm.length, timer: st.timer, fifo: st.fifo })
      : syntax(ctx.target).comment("Choose a sound first.");
    const out = codeOutput(withFiles(ctx, files), src);
    const rateInfo = h("div", { class: "t-dim" });
    const update = () => {
      const reload = timerReload(st.rate);
      rateInfo.textContent = `reload ${reload} (${hex(reload)}): ${reloadRate(reload).toFixed(2)} Hz, ${(reloadRate(reload) * FRAME_CYCLES / GBA_CLOCK).toFixed(2)} samples a frame`;
      if (st.src) {
        st.pcm = toPcm8(st.src.samples, st.src.rate, reloadRate(reload), { gain: st.gain, norm: st.norm });
        wave.draw(Float32Array.from(st.pcm, (v) => v / 128));
        info.textContent = `${st.name}: ${(st.src.samples.length / st.src.rate).toFixed(2)} s at ${st.src.rate} Hz -> ${st.pcm.length} bytes`;
      }
      out.refresh();
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const load = async (f) => { st.src = await loadSound(f); st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label; update(); };
    const rateIn = number(st.rate, { min: 1000, max: 65536, oninput: (v) => { st.rate = clamp(v, 257, 1 << 20); update(); } });
    const left = h("div", {},
      row(fileButton("Choose a sound…", "audio/*,.wav", load),
        button("▶ Play", () => { if (st.pcm) { const u = holdUpsample(st.pcm, reloadRate(timerReload(st.rate))); play(u.samples, u.rate); } }),
        button("■ Stop", () => stop())),
      info,
      field("Rate presets", select(DS_RATES.map((r) => [r, `${r} Hz${FRAME_CYCLES * r / GBA_CLOCK % 1 < 0.01 ? " (whole samples a frame)" : ""}`]), 13379, (v) => { st.rate = Number(v); rateIn.value = v; update(); })),
      field("Rate (Hz)", rateIn), rateInfo,
      field("Timer", select([[0, "timer 0"], [1, "timer 1"]], 0, (v) => { st.timer = Number(v); update(); })),
      field("FIFO", select([["A", "A (DMA 1)"], ["B", "B (DMA 2)"]], "A", (v) => { st.fifo = v; update(); })),
      field("Gain", slider(1, { min: 0.1, max: 2, step: 0.05, format: (v) => v.toFixed(2), oninput: (v) => { st.gain = v; update(); } })),
      checkbox(true, (v) => { st.norm = v; update(); }, "normalise"),
      field("Label", labelIn),
    );
    root.append(dropTarget(split(left, h("div", {}, wave, out)), load));
    update();
  },
});

// ============================================================================ PSG

/** PSG settings -> register values. Channels 1, 2 (square) and 4 (noise). */
export function psgRegisters(p) {
  const env = ((p.volume & 15) << 12) | (p.envUp ? 0x800 : 0) | ((p.envStep & 7) << 8);
  const len = p.useLength ? 0x4000 : 0;
  if (p.channel === 4) {
    return [
      ["SOUND4CNT_L", 0x04000078, env | (p.length & 63)],
      ["SOUND4CNT_H", 0x0400007C, (p.ratio & 7) | (p.width7 ? 8 : 0) | ((p.shift & 15) << 4) | len | 0x8000],
    ];
  }
  const duty = env | ((p.duty & 3) << 6) | (p.length & 63);
  const freq = (p.freq & 0x7FF) | len | 0x8000;
  if (p.channel === 2) return [["SOUND2CNT_L", 0x04000068, duty], ["SOUND2CNT_H", 0x0400006C, freq]];
  const sweep = (p.sweepShift & 7) | (p.sweepDown ? 8 : 0) | ((p.sweepTime & 7) << 4);
  return [["SOUND1CNT_L", 0x04000060, sweep], ["SOUND1CNT_H", 0x04000062, duty], ["SOUND1CNT_X", 0x04000064, freq]];
}

export const psgFreqHz = (x) => 131072 / (2048 - x);
export const noiseHz = (ratio, shift) => 524288 / (ratio || 0.5) / Math.pow(2, shift + 1);

/** Renders a PSG sound like the hardware: sweep at 128 Hz, envelope at 64 Hz, length at 256 Hz. */
export function renderPsg(p, seconds = 1, rate = 44100) {
  const n = Math.round(seconds * rate), out = new Float32Array(n);
  let vol = p.volume, freq = p.freq, phase = 0, on = true, lfsr = 0x7FFF, noiseAcc = 0;
  let lenLeft = p.useLength ? (64 - p.length) / 256 : Infinity;
  let envT = 0, swT = 0;
  const dutyF = [0.125, 0.25, 0.5, 0.75][p.duty & 3];
  for (let i = 0; i < n && on; i++) {
    const t = 1 / rate;
    if (p.envStep) { envT += t; if (envT >= p.envStep / 64) { envT -= p.envStep / 64; vol = clamp(vol + (p.envUp ? 1 : -1), 0, 15); } }
    if (p.channel === 1 && p.sweepTime) {
      swT += t;
      if (swT >= p.sweepTime / 128) {
        swT -= p.sweepTime / 128;
        const d = freq >> p.sweepShift;
        const nf = p.sweepDown ? freq - d : freq + d;
        if (nf > 2047) on = false; else if (p.sweepShift) freq = Math.max(0, nf);
      }
    }
    lenLeft -= t;
    if (lenLeft <= 0) on = false;
    let v;
    if (p.channel === 4) {
      noiseAcc += noiseHz(p.ratio, p.shift) / rate;
      while (noiseAcc >= 1) {
        noiseAcc -= 1;
        const b = (lfsr ^ (lfsr >> 1)) & 1;
        lfsr = (lfsr >> 1) | (b << 14);
        if (p.width7) lfsr = (lfsr & ~0x40) | (b << 6);
      }
      v = lfsr & 1 ? -1 : 1;
    } else {
      phase = (phase + psgFreqHz(freq) / rate) % 1;
      v = phase < dutyF ? 1 : -1;
    }
    out[i] = on ? v * vol / 15 * 0.5 : 0;
  }
  return out;
}

/** Source for a PSG sound effect: the values and a routine that enables the channel and starts it. */
export function psgSource(target, p, { label = "sfx" } = {}) {
  const s = syntax(target);
  const regs = psgRegisters(p);
  const L = [s.comment(`${label}: PSG channel ${p.channel}` + (p.channel === 4 ? `, noise ${noiseHz(p.ratio, p.shift).toFixed(0)} Hz ${p.width7 ? "7" : "15"}-bit` : `, ${psgFreqHz(p.freq).toFixed(1)} Hz`))];
  for (const [n, , v] of regs) L.push(`${label}_${n.toLowerCase()} = ${hex(v)}`);
  const en = (1 << (p.channel - 1));
  L.push("", s.comment(`Starts ${label}: sound on, PSG at full volume, channel ${p.channel} on both speakers. ARM, uses r0, r1.`));
  L.push(`        .arm`, `        .align  2`, `${label}_play:`);
  L.push(`        ldr     r0, =REG_SOUNDCNT_X`, `        mov     r1, #0x80               @ sound on (first: it powers the registers)`, `        strh    r1, [r0]`);
  L.push(`        ldr     r0, =REG_SOUNDCNT_L`, `        ldrh    r1, [r0]`, `        orr     r1, r1, #0x77           @ left and right volume 7`,
    `        orr     r1, r1, #${hex(en << 8 | en << 12)}         @ channel ${p.channel} left and right`, `        strh    r1, [r0]`);
  L.push(`        ldr     r0, =REG_SOUNDCNT_H`, `        ldrh    r1, [r0]`, `        bic     r1, r1, #3`, `        orr     r1, r1, #2              @ PSG 100%`, `        strh    r1, [r0]`);
  for (const [n, addr] of regs) L.push(`        ldr     r0, =${hex(addr, 8)}         @ ${n}`, `        ldr     r1, =${label}_${n.toLowerCase()}`, `        strh    r1, [r0]`);
  L.push(`        bx      lr`, `        .ltorg`);
  return L.join("\n") + "\n";
}

register({
  id: "gba-psg",
  name: "PSG sound effects",
  group: "GBA sound",
  description: "Sound effects on the GB-compatible square and noise channels (SOUND1CNT, SOUND2CNT, SOUND4CNT) with a preview",
  targets: ["gba"],
  open(ctx, root) {
    const p = { channel: 1, freq: 1750, duty: 2, volume: 15, envUp: false, envStep: 3, length: 0, useLength: false,
      sweepTime: 2, sweepDown: false, sweepShift: 3, ratio: 3, shift: 4, width7: false, label: "sfx" };
    const wave = waveCanvas(480, 80);
    const regs = h("pre", { class: "t-code" });
    const out = codeOutput(ctx, () => psgSource(ctx.target, p, { label: p.label }));
    const opts = h("div", {});
    const update = () => {
      wave.draw(renderPsg(p, 1, 8000).map((v) => v * 2));
      regs.textContent = psgRegisters(p).map(([n, a, v]) => `${n.padEnd(12)} ${hex(a, 8)} = ${hex(v)}`).join("\n") +
        (p.channel === 4 ? `\nnoise clock ${noiseHz(p.ratio, p.shift).toFixed(1)} Hz` : `\n${psgFreqHz(p.freq).toFixed(1)} Hz`);
      out.refresh();
    };
    const sl = (k, min, max, fmt) => slider(p[k], { min, max, format: fmt, oninput: (v) => { p[k] = v; update(); } });
    const build = () => {
      const common = [
        field("Volume", sl("volume", 0, 15)),
        field("Envelope step", sl("envStep", 0, 7, (v) => (v ? `${v}/64 s` : "off"))),
        checkbox(p.envUp, (v) => { p.envUp = v; update(); }, "envelope rises"),
        checkbox(p.useLength, (v) => { p.useLength = v; update(); }, "stop after the length"),
        field("Length", sl("length", 0, 63, (v) => `${((64 - v) / 256 * 1000).toFixed(0)} ms`)),
      ];
      if (p.channel === 4) {
        opts.replaceChildren(
          field("Ratio r", sl("ratio", 0, 7)), field("Shift s", sl("shift", 0, 13)),
          checkbox(p.width7, (v) => { p.width7 = v; update(); }, "7-bit counter (metallic)"), ...common);
      } else {
        opts.replaceChildren(
          field("Frequency", sl("freq", 0, 2047, (v) => `${v} (${psgFreqHz(v).toFixed(0)} Hz)`)),
          field("Duty", select([[0, "12.5%"], [1, "25%"], [2, "50%"], [3, "75%"]], p.duty, (v) => { p.duty = Number(v); update(); })),
          ...common,
          p.channel === 1 ? section("Sweep",
            field("Time", sl("sweepTime", 0, 7, (v) => (v ? `${(v / 128 * 1000).toFixed(1)} ms` : "off"))),
            field("Shift", sl("sweepShift", 0, 7)),
            checkbox(p.sweepDown, (v) => { p.sweepDown = v; update(); }, "frequency falls")) : null);
      }
    };
    const left = h("div", {},
      row(button("▶ Play", () => play(renderPsg(p, 2), 44100)), button("■ Stop", () => stop())),
      field("Channel", select([[1, "1: square with sweep"], [2, "2: square"], [4, "4: noise"]], 1, (v) => { p.channel = Number(v); build(); update(); })),
      opts,
      field("Label", text(p.label, (v) => { p.label = labelFrom(v); out.refresh(); })),
    );
    root.append(split(left, h("div", {}, wave, regs, out)));
    build(); update();
  },
});
