// The NES picture tools' models and generators: pattern tables, palettes, nametables with
// their attribute tables, the image converter and metasprites. Pure functions (no DOM).
//
// Formats (2C02 PPU, from the nesdev wiki):
//   * pattern tables: $0000 and $1000, 256 tiles of 16 bytes each. A tile is two bit planes of
//     8 bytes: bytes 0-7 the low bit of rows 0-7, bytes 8-15 the high bit; bit 7 is the left
//     pixel ("nes2" in tiles.js). A .chr file is the tables one after another (8 KiB).
//   * palettes: 32 bytes at $3F00. $3F00 is the backdrop, shown wherever a pixel is colour 0;
//     $3F01-$3F03, $3F05-07, $3F09-0B, $3F0D-0F are background palettes 0-3, $3F11-$3F1F the
//     sprite palettes. $3F10/$3F14/$3F18/$3F1C mirror $3F00/$3F04/$3F08/$3F0C, so writing 32
//     bytes in order puts byte 16 over the backdrop: palettesBytes() repeats the backdrop in
//     all eight colour-0 slots. Values are indices into the 64-colour NES palette.
//   * nametable: 32 x 30 tile numbers (960 bytes) at $2000 (or $2400, $2800, $2C00), then the
//     attribute table, 64 bytes: one per 32x32-pixel block, row by row (8 x 8, the last row
//     only half used). Each byte holds the palette (0-3) of the block's four 16x16 areas:
//     bits 0-1 top left, 2-3 top right, 4-5 bottom left, 6-7 bottom right.
//   * OAM: 64 sprites of 4 bytes: Y (the sprite shows from line Y+1), tile, attributes
//     (VHP000PP: flip vertically, flip horizontally, behind the background, palette 4-7),
//     X. At most 8 sprites show on a line. In 8x16 mode (PPUCTRL bit 5) the tile byte's bit 0
//     picks the pattern table and bits 7-1 the top tile; the bottom one follows it.

import { syntax } from "../core.js";
import { NES_PALETTE, colorDistance } from "../image.js";
import { TILE_FORMATS, cutTiles, dedupe, encodeTiles, decodeTiles } from "../tiles.js";

const I = "        ";
const asm = (lines) => lines.map((l) => (l === "" || /^[A-Za-z_.@][\w.@]*:/.test(l) || /^;/.test(l) || /^\w+\s*=/.test(l) ? l : I + l)).join("\n");
const hex2 = (n) => "$" + (n & 0xFF).toString(16).toUpperCase().padStart(2, "0");

// ------------------------------------------------------------------------------- CHR

export const blankTable = () => Array.from({ length: 256 }, () => new Uint8Array(64));
export const blankChr = () => [blankTable(), blankTable()];

/** Two pattern tables (256 tiles each) -> 8192 bytes. */
export function chrBytes(tables) {
  const out = new Uint8Array(8192);
  tables.forEach((t, k) => out.set(encodeTiles(padTable(t), "nes2"), k * 4096));
  return out;
}
const padTable = (t) => Array.from({ length: 256 }, (_, i) => t[i] || new Uint8Array(64));

/** A .chr file (any length; the first 8 KiB) -> two pattern tables. */
export function chrFromBytes(bytes) {
  const b = new Uint8Array(8192);
  b.set(bytes.subarray(0, 8192));
  return [decodeTiles(b.subarray(0, 4096), "nes2"), decodeTiles(b.subarray(4096), "nes2")];
}

// ---------------------------------------------------------------------------- palettes

/** Colour indices that are the same as another (the blacks after $0D, $20 = $30) or unsafe ($0D). */
export const NES_DUPLICATES = new Set([0x0D, 0x0E, 0x1D, 0x1E, 0x1F, 0x2E, 0x2F, 0x3E, 0x3F, 0x20]);
export const NES_USABLE = Array.from({ length: 64 }, (_, i) => i).filter((i) => !NES_DUPLICATES.has(i));

export const DEFAULT_PALETTES = [
  0x0F, 0x00, 0x10, 0x30, 0x0F, 0x06, 0x16, 0x27, 0x0F, 0x09, 0x19, 0x29, 0x0F, 0x01, 0x11, 0x21,
  0x0F, 0x16, 0x27, 0x30, 0x0F, 0x02, 0x12, 0x31, 0x0F, 0x08, 0x18, 0x38, 0x0F, 0x0A, 0x1A, 0x3A,
];

/** 32 palette bytes with the backdrop (byte 0) in every colour-0 slot, as written to $3F00. */
export function palettesBytes(pal) {
  const out = Uint8Array.from({ length: 32 }, (_, i) => (pal[i] ?? 0x0F) & 0x3F);
  for (let i = 0; i < 32; i += 4) out[i] = out[0];
  return out;
}

/** The 32 entries as RGB, colour 0s showing the backdrop. */
export const paletteRgb = (pal) => Array.from(palettesBytes(pal), (c) => NES_PALETTE[c]);

// --------------------------------------------------------------------------- nametables

export const blankCells = () => Array.from({ length: 960 }, () => ({ tile: 0, pal: 0 }));

/**
 * Picks each 16x16 area's palette from its four cells (the most common; ties go to the top-left
 * cell's) and builds the attribute table. Returns { attr: Uint8Array(64), areas: [240]
 * palettes (16 x 15), conflicts: [{ x, y, pals }] in areas }.
 */
export function buildAttributes(cells) {
  const areas = new Array(240).fill(0), conflicts = [];
  for (let ay = 0; ay < 15; ay++) {
    for (let ax = 0; ax < 16; ax++) {
      const ps = [[0, 0], [1, 0], [0, 1], [1, 1]].map(([dx, dy]) => (cells[(ay * 2 + dy) * 32 + ax * 2 + dx]?.pal ?? 0) & 3);
      const count = [0, 0, 0, 0];
      ps.forEach((p) => count[p]++);
      let best = ps[0];
      for (let p = 0; p < 4; p++) if (count[p] > count[best]) best = p;
      areas[ay * 16 + ax] = best;
      const distinct = [...new Set(ps)];
      if (distinct.length > 1) conflicts.push({ x: ax, y: ay, pals: distinct.sort() });
    }
  }
  return { attr: attributesFromAreas(areas), areas, conflicts };
}

/** 240 area palettes (16 x 15) -> the 64-byte attribute table. */
export function attributesFromAreas(areas) {
  const attr = new Uint8Array(64);
  for (let by = 0; by < 8; by++) {
    for (let bx = 0; bx < 8; bx++) {
      const a = (x, y) => (y < 15 ? areas[y * 16 + x] & 3 : 0);
      attr[by * 8 + bx] = a(bx * 2, by * 2) | (a(bx * 2 + 1, by * 2) << 2) | (a(bx * 2, by * 2 + 1) << 4) | (a(bx * 2 + 1, by * 2 + 1) << 6);
    }
  }
  return attr;
}

/** The palette of the area holding cell (x, y), from an attribute table. */
export const attrPalette = (attr, x, y) => (attr[(y >> 2) * 8 + (x >> 2)] >> ((((y >> 1) & 1) << 2) | (((x >> 1) & 1) << 1))) & 3;

/** Cells -> 1024 bytes: 960 tile numbers and the 64-byte attribute table. */
export function nametableBytes(cells) {
  const out = new Uint8Array(1024);
  cells.forEach((c, i) => { out[i] = c.tile & 0xFF; });
  out.set(buildAttributes(cells).attr, 960);
  return out;
}

/** 960 or 1024 bytes -> cells (palettes from the attribute table when it is there). */
export function cellsFromNametable(bytes) {
  const attr = bytes.length >= 1024 ? bytes.subarray(960, 1024) : null;
  return Array.from({ length: 960 }, (_, i) => ({ tile: bytes[i] || 0, pal: attr ? attrPalette(attr, i % 32, i >> 5) : 0 }));
}

/** RGBA 256x240 as the NES shows a nametable: the tiles of `table` with the area palettes. */
export function renderNametable(table, cells, pal, areas = buildAttributes(cells).areas) {
  const rgb = paletteRgb(pal);
  const img = { width: 256, height: 240, data: new Uint8ClampedArray(256 * 240 * 4) };
  for (let i = 0; i < 960; i++) {
    const cx = i % 32, cy = i >> 5, t = table[cells[i].tile & 0xFF] || table[0];
    const p = areas[(cy >> 1) * 16 + (cx >> 1)];
    for (let y = 0; y < 8; y++) {
      for (let x = 0; x < 8; x++) {
        const v = t[y * 8 + x], c = rgb[v ? p * 4 + v : 0];
        const d = ((cy * 8 + y) * 256 + cx * 8 + x) * 4;
        img.data[d] = c[0]; img.data[d + 1] = c[1]; img.data[d + 2] = c[2]; img.data[d + 3] = 255;
      }
    }
  }
  return img;
}

// --------------------------------------------------------------------------- converter

const rgbAt = (img, x, y) => {
  if (x >= img.width || y >= img.height) return null;
  const o = (y * img.width + x) * 4;
  return img.data[o + 3] < 128 ? null : [img.data[o], img.data[o + 1], img.data[o + 2]];
};

/** The nearest usable NES colour index. */
export function nearestNes(c, from = NES_USABLE) {
  let best = from[0], bd = Infinity;
  for (const i of from) { const d = colorDistance(NES_PALETTE[i], c); if (d < bd) { bd = d; best = i; } }
  return best;
}

/**
 * An image (up to 256x240; larger is cropped) -> NES background data:
 * { palettes: Uint8Array(32) (background half filled, sprite half default), tiles (unique, 8x8
 * indices 0-3), nametable: Uint8Array(960), attr: Uint8Array(64), areas, indices (256x240,
 * 0-3), warnings }.
 * The image is snapped to the NES colours; the backdrop is the most common colour (or
 * `backdrop`); four 3-colour palettes are fitted to the 16x16 areas with k-means (each area
 * goes to the palette that represents its colours best, each palette is re-chosen as the best
 * three colours for its areas, until nothing moves); tiles are deduplicated without flips (the
 * background cannot flip on the NES).
 */
export function convertImage(img, { backdrop = -1, palettes = 4, dither = "none", keepBlank = true, iterations = 12 } = {}) {
  const W = 256, H = 240;
  // 1. snap to the NES colours, with a cache
  const cache = new Map();
  const snap = (c) => { const k = (c[0] << 16) | (c[1] << 8) | c[2]; let v = cache.get(k); if (v === undefined) { v = nearestNes(c); cache.set(k, v); } return v; };
  const nes = new Int16Array(W * H).fill(-1);
  const total = new Map();
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const c = rgbAt(img, x, y);
    if (!c) continue;
    const v = snap(c);
    nes[y * W + x] = v;
    total.set(v, (total.get(v) || 0) + 1);
  }
  let bd = backdrop;
  if (bd < 0) { bd = 0x0F; let n = -1; for (const [c, k] of total) if (k > n) { n = k; bd = c; } }
  for (let i = 0; i < nes.length; i++) if (nes[i] < 0) nes[i] = bd;

  // 2. a colour histogram for each 16x16 area
  const hist = [];
  for (let ay = 0; ay < 15; ay++) for (let ax = 0; ax < 16; ax++) {
    const m = new Map();
    for (let y = 0; y < 16; y++) for (let x = 0; x < 16; x++) { const v = nes[(ay * 16 + y) * W + ax * 16 + x]; m.set(v, (m.get(v) || 0) + 1); }
    hist.push(m);
  }
  const dist = Array.from({ length: 64 }, (_, a) => Array.from({ length: 64 }, (_, b) => colorDistance(NES_PALETTE[a], NES_PALETTE[b])));
  const cost = (h, pal) => {
    let e = 0;
    for (const [c, k] of h) { let m = dist[c][bd]; for (const p of pal) if (dist[c][p] < m) m = dist[c][p]; e += m * k; }
    return e;
  };
  // the best three colours for a histogram: an exhaustive search over its most common colours
  const bestFor = (h) => {
    const cands = [...h.entries()].filter(([c]) => c !== bd).sort((a, b) => b[1] - a[1]).slice(0, 10).map(([c]) => c);
    if (cands.length <= 3) return [...cands, ...Array(3 - cands.length).fill(cands[0] ?? bd)];
    let best = null, be = Infinity;
    for (let i = 0; i < cands.length; i++) for (let j = i + 1; j < cands.length; j++) for (let k = j + 1; k < cands.length; k++) {
      const p = [cands[i], cands[j], cands[k]], e = cost(h, p);
      if (e < be) { be = e; best = p; }
    }
    return best;
  };
  const merge = (list) => { const m = new Map(); for (const h of list) for (const [c, k] of h) m.set(c, (m.get(c) || 0) + k); return m; };

  // 3. k-means over the areas: start from the busiest area, then the worst-served ones
  const np = Math.max(1, Math.min(4, palettes));
  const weight = hist.map((h) => [...h.entries()].filter(([c]) => c !== bd).reduce((s, [, k]) => s + k, 0));
  let pals = [bestFor(hist[weight.indexOf(Math.max(...weight))])];
  while (pals.length < np) {
    let worst = -1, we = -1;
    hist.forEach((h, i) => { const e = Math.min(...pals.map((p) => cost(h, p))); if (e > we) { we = e; worst = i; } });
    if (we <= 0) break;
    pals.push(bestFor(hist[worst]));
  }
  let assign = new Array(240).fill(0);
  for (let it = 0; it < iterations; it++) {
    const next = hist.map((h) => { let b = 0, be = Infinity; pals.forEach((p, i) => { const e = cost(h, p); if (e < be) { be = e; b = i; } }); return b; });
    const moved = next.some((v, i) => v !== assign[i]);
    assign = next;
    pals = pals.map((p, i) => { const mine = hist.filter((_, a) => assign[a] === i); return mine.length ? bestFor(merge(mine)) : p; });
    if (!moved && it > 0) break;
  }
  // final assignment for the final palettes
  assign = hist.map((h) => { let b = 0, be = Infinity; pals.forEach((p, i) => { const e = cost(h, p); if (e < be) { be = e; b = i; } }); return b; });
  while (pals.length < 4) pals.push([0x00, 0x10, 0x30]);
  // order each palette dark to light, as people expect
  const lum = (c) => { const [r, g, b] = NES_PALETTE[c]; return 0.299 * r + 0.587 * g + 0.114 * b; };
  pals = pals.map((p) => p.slice().sort((a, b) => lum(a) - lum(b)));

  // 4. pixels -> 0..3 within their area's palette, from the original colours
  const bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
  const indices = new Uint8Array(W * H);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const a = assign[(y >> 4) * 16 + (x >> 4)], opts = [bd, ...pals[a]];
    let c = rgbAt(img, x, y);
    if (!c) { indices[y * W + x] = 0; continue; }
    if (dither === "ordered") { const t = (bayer[(y & 3) * 4 + (x & 3)] / 16 - 0.5) * 40; c = c.map((v) => Math.max(0, Math.min(255, v + t))); }
    let bi = 0, be = Infinity;
    opts.forEach((o, i) => { const e = colorDistance(NES_PALETTE[o], c); if (e < be) { be = e; bi = i; } });
    indices[y * W + x] = bi;
  }

  // 5. tiles
  const d = dedupe(cutTiles(indices, W, H), { flips: false, keepFirstBlank: keepBlank });
  const warnings = [];
  if (d.tiles.length > 256) warnings.push(`${d.tiles.length} unique tiles: a pattern table holds 256. Tiles past 255 wrap around; simplify the image or reduce its colours.`);
  if (img.width > W || img.height > H) warnings.push(`The image is ${img.width}x${img.height}: cropped to 256x240.`);
  const nametable = Uint8Array.from(d.map, (m) => m.tile & 0xFF);
  const pal = Uint8Array.from(DEFAULT_PALETTES);
  pal[0] = bd;
  pals.forEach((p, i) => { pal[i * 4 + 1] = p[0]; pal[i * 4 + 2] = p[1]; pal[i * 4 + 3] = p[2]; });
  return { palettes: palettesBytes(pal), tiles: d.tiles, nametable, attr: attributesFromAreas(assign), areas: assign, indices, warnings, backdrop: bd };
}

// ------------------------------------------------------------------------------ source

/**
 * Palettes, nametable and pattern tables as source, with a loader.
 * st: { prefix, palettes (32), nametable (1024 bytes), chr (8192 bytes or null),
 *   chrMode: "rom" | "ram" | "none", data: "incbin" | "db", ntAddr ($2000...), bgTable,
 *   sprTable, zp, files: { chr, nam } }.
 */
export function ppuSource(target, st) {
  const s = syntax(target);
  const P = st.prefix || "ppu";
  const files = st.files || { chr: `${P}.chr`, nam: `${P}.nam` };
  const out = [];
  out.push(s.bytes(`${P}_palettes`, Array.from(palettesBytes(st.palettes)), { perLine: 16, title: "palettes for $3F00: background 0-3, then sprites 4-7 (colour 0 is the backdrop)" }));
  if (st.nametable) {
    if (st.data === "db") {
      out.push(s.bytes(`${P}_nametable`, Array.from(st.nametable.subarray(0, 960)), { perLine: 32, title: "nametable: 32 x 30 tile numbers" }));
      out.push(s.bytes(`${P}_attributes`, Array.from(st.nametable.subarray(960, 1024)), { perLine: 8, title: "attribute table: a byte for each 32x32 block (palettes of its 16x16 areas: TL, TR, BL, BR from bit 0)" }));
    } else {
      out.push(s.comment("nametable: 960 tile numbers, then the 64-byte attribute table"), s.incbin(`${P}_nametable`, files.nam));
    }
  }
  if (st.chr && st.chrMode === "ram") {
    if (st.data === "db") out.push(s.bytes(`${P}_chr`, Array.from(st.chr), { title: "pattern tables for CHR RAM ($0000-$1FFF)" }));
    else out.push(s.comment("pattern tables, copied to CHR RAM ($0000-$1FFF)"), s.incbin(`${P}_chr`, files.chr));
  }
  if (st.loader !== false) out.push("", ppuLoader(st));
  return out.join("\n") + "\n";
}

/** The CHR-ROM part: goes after the last PRG bank, at the end of the source. */
export function chrRomSource(target, st) {
  const s = syntax(target);
  const P = st.prefix || "ppu";
  const file = (st.files || {}).chr || `${P}.chr`;
  return [s.comment("CHR ROM: 8 KiB of pattern tables, after the PRG banks (at the end of the source)"),
    s.line(".org $0000 $1FFF"), st.data === "db" && st.chr ? s.bytes(`${P}_chr`, Array.from(st.chr)) : s.incbin(`${P}_chr`, file)].join("\n") + "\n";
}

export function ppuLoader(st) {
  const P = st.prefix || "ppu";
  const zp = st.zp ?? 0x00;
  const ntHi = ((st.ntAddr ?? 0x2000) >> 8) & 0xFF;
  const ctrl = 0x80 | ((st.bgTable ? 1 : 0) << 4) | ((st.sprTable ? 1 : 0) << 3) | (((st.ntAddr ?? 0x2000) - 0x2000) >> 10);
  const lines = [
    `; ${P}_load: waits for the vertical blank, turns rendering off, writes the palettes${st.nametable ? ", the" : ""}`,
    st.nametable ? `; nametable with its attributes${st.chr && st.chrMode === "ram" ? " and the pattern tables" : ""}, then turns the picture on at the next vblank.` : "; then turns the picture on at the next vblank.",
    "; 1 KiB takes far longer than a vblank, so the screen is blank meanwhile: call it between scenes.",
    `${P}_ptr = ${hex2(zp)}            ; 2 bytes of zero page`,
    `${P}_load:`,
    "LDA #0",
    "STA $2000               ; NMI off, VRAM address +1 a write",
    "BIT $2002",
    ".vblank:",
    "BIT $2002               ; bit 7: in the vertical blank",
    "BPL .vblank",
    "LDA #0",
    "STA $2001               ; rendering off",
    "LDA $2002               ; reset the $2006 high/low latch",
    "LDA #$3F",
    "STA $2006",
    "LDA #$00",
    "STA $2006",
    "LDX #0",
    ".pal:",
    `LDA ${P}_palettes,X`,
    "STA $2007",
    "INX",
    "CPX #32",
    "BNE .pal",
  ];
  const copy = (label, hi, pages, what) => lines.push(
    `; ${what}`,
    `LDA #${hex2(hi)}`,
    "STA $2006",
    "LDA #$00",
    "STA $2006",
    `LDA #<${label}`,
    `STA ${P}_ptr`,
    `LDA #>${label}`,
    `STA ${P}_ptr+1`,
    `LDX #${pages}`,
    "LDY #0",
    `.${label.replace(/^.*_/, "")}:`,
    `LDA (${P}_ptr),Y`,
    "STA $2007",
    "INY",
    `BNE .${label.replace(/^.*_/, "")}`,
    `INC ${P}_ptr+1`,
    "DEX",
    `BNE .${label.replace(/^.*_/, "")}`,
  );
  if (st.nametable) copy(`${P}_nametable`, ntHi, 4, `nametable and attributes at $${ntHi.toString(16).toUpperCase()}00: 4 pages`);
  if (st.chr && st.chrMode === "ram") copy(`${P}_chr`, 0x00, 32, "pattern tables to CHR RAM at $0000: 32 pages");
  lines.push(
    ".wait:",
    "BIT $2002",
    "BPL .wait",
    `LDA #${hex2(ctrl)}               ; NMI on, background tiles at $${st.bgTable ? "1" : "0"}000, sprites at $${st.sprTable ? "1" : "0"}000`,
    "STA $2000",
    "LDA #0",
    "STA $2005               ; scroll 0, 0",
    "STA $2005",
    "LDA #%00011110          ; background and sprites on, also in the left 8 pixels",
    "STA $2001",
    "RTS",
  );
  return asm(lines);
}

// ------------------------------------------------------------------------- metasprites

/** A sprite's OAM attribute byte. */
export const oamAttr = (sp) => (sp.v ? 0x80 : 0) | (sp.h ? 0x40 : 0) | (sp.behind ? 0x20 : 0) | (sp.pal & 3);
/** A sprite's OAM tile byte: in 8x16 mode bit 0 is the pattern table. */
export const oamTile = (sp, tall) => (tall ? (sp.tile & 0xFE) | (sp.table & 1) : sp.tile & 0xFF);

/** Metasprite bytes: count, then dy, tile, attr, dx for each sprite (offsets as signed bytes). */
export function metaspriteBytes(ms, tall) {
  const out = [ms.sprites.length];
  for (const sp of ms.sprites) out.push(sp.y & 0xFF, oamTile(sp, tall), oamAttr(sp), sp.x & 0xFF);
  return out;
}

/** The relative lines (sprite y + 1 .. y + height) where more than 8 sprites meet. */
export function scanlineOverflow(sprites, tall) {
  const h = tall ? 16 : 8, count = new Map();
  for (const sp of sprites) for (let y = sp.y + 1; y <= sp.y + h; y++) count.set(y, (count.get(y) || 0) + 1);
  return [...count.entries()].filter(([, n]) => n > 8).map(([y, n]) => ({ y, n })).sort((a, b) => a.y - b.y);
}

/** Metasprites as data plus a routine copying one into the OAM buffer. */
export function metaspriteSource(target, list, { tall = false, zp = 0x10, oam = 0x0200, routine = true, prefix = "ms" } = {}) {
  const s = syntax(target);
  const P = prefix;
  const out = [s.comment([
    `Metasprites (${tall ? "8x16" : "8x8"} sprites): .db count, then for each sprite .db dy, tile, attributes, dx,`,
    "offsets from the metasprite's position as signed bytes. Attributes: VHP000PP (flip vertically,",
    "flip horizontally, behind the background, palette)." + (tall ? " Tile bit 0: the pattern table." : ""),
  ].join("\n"))];
  if (routine) {
    out.push(
      `${P}_ptr = ${hex2(zp)}            ; 2 bytes: the metasprite`,
      `${P}_x = ${hex2(zp + 2)}`,
      `${P}_y = ${hex2(zp + 3)}              ; the PPU shows a sprite from line Y+1`,
      `${P}_count = ${hex2(zp + 4)}`,
      `${P}_oam = $${oam.toString(16).toUpperCase().padStart(4, "0")}          ; the OAM buffer (copy it with $4014 in the NMI)`,
      "",
      asm([
        `; copies the metasprite at ${P}_ptr to the OAM buffer from offset X, at ${P}_x, ${P}_y;`,
        "; returns X past it. Sprites off the screen edges wrap around (no clipping).",
        `${P}_draw:`,
        "LDY #0",
        `LDA (${P}_ptr),Y`,
        "BEQ .done",
        `STA ${P}_count`,
        "INY",
        ".sprite:",
        `LDA (${P}_ptr),Y`,
        "CLC",
        `ADC ${P}_y`,
        `STA ${P}_oam,X`,
        "INY",
        `LDA (${P}_ptr),Y`,
        `STA ${P}_oam+1,X`,
        "INY",
        `LDA (${P}_ptr),Y`,
        `STA ${P}_oam+2,X`,
        "INY",
        `LDA (${P}_ptr),Y`,
        "CLC",
        `ADC ${P}_x`,
        `STA ${P}_oam+3,X`,
        "INY",
        "INX",
        "INX",
        "INX",
        "INX",
        `DEC ${P}_count`,
        "BNE .sprite",
        ".done:",
        "RTS",
      ]),
      "",
    );
  }
  const labels = list.map((m, i) => `${P}_${(m.name || "frame").toLowerCase().replace(/[^a-z0-9_]+/g, "_")}_${i}`);
  out.push(s.label(`${P}_table`));
  if (list.length) out.push(s.line(".dw " + labels.join(", ")));
  list.forEach((m, i) => {
    out.push(s.label(labels[i]), s.data([m.sprites.length]));
    for (const sp of m.sprites) out.push(s.data([sp.y & 0xFF, oamTile(sp, tall), oamAttr(sp), sp.x & 0xFF], { comment: `x ${sp.x}, y ${sp.y}` }));
  });
  return out.join("\n") + "\n";
}

export { TILE_FORMATS };
