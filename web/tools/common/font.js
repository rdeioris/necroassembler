// The font builder's data and encoders. No DOM.
// A glyph is a Uint8Array(w * h) of 0 (paper) / 1 (ink), row by row; w is 8, h is 8 or 16.
import { syntax } from "../core.js";
import { TILE_FORMATS } from "../tiles.js";

// The classic 5x7 font for ASCII 32-126: five column bytes a character, bit 0 the top row.
const FONT5X7 = (
  "0000000000 00005F0000 0007000700 147F147F14 242A7F2A12 2313086462 3649552250 0005030000" +
  " 001C224100 0041221C00 082A1C2A08 08083E0808 0050300000 0808080808 0060600000 2010080402" +
  " 3E5149453E 00427F4000 4261514946 2141454B31 1814127F10 2745454539 3C4A494930 0171090503" +
  " 3649494936 064949291E 0036360000 0056360000 0814224100 1414141414 0041221408 0201510906" +
  " 324979413E 7E1111117E 7F49494936 3E41414122 7F4141221C 7F49494941 7F09090101 3E41415132" +
  " 7F0808087F 00417F4100 2040413F01 7F08142241 7F40404040 7F0204027F 7F0408107F 3E4141413E" +
  " 7F09090906 3E4151215E 7F09192946 4649494931 01017F0101 3F4040403F 1F2040201F 7F2018207F" +
  " 6314081463 0304780403 6151494543 007F414100 0204081020 0041417F00 0402010204 4040404040" +
  " 0001020400 2054545478 7F48444438 3844444420 384444487F 3854545418 087E090102 0814545434" +
  " 7F08040478 00447D4000 2040443D00 007F102844 00417F4000 7C04180478 7C08040478 3844444438" +
  " 7C14141408 081414187C 7C08040408 4854545420 043F444020 3C4040207C 1C2040201C 3C4030403C" +
  " 4428102844 0C5050503C 4464544C44 0008364100 00007F0000 0041360800 0201020402"
).split(" ").map((g) => Array.from({ length: 5 }, (_, i) => parseInt(g.slice(i * 2, i * 2 + 2), 16)));

export const FONT_FIRST = 32, FONT_LAST = 126;

/** An empty glyph. */
export const blankGlyph = (h = 8) => new Uint8Array(8 * h);

/** The built-in 5x7 glyph for a character code, placed at (dx, dy) in an 8 x h cell. */
export function defaultGlyph(code, h = 8, dx = 1, dy = 0) {
  const g = blankGlyph(h);
  const cols = FONT5X7[code - FONT_FIRST];
  if (!cols) return g;
  for (let x = 0; x < 5; x++) {
    for (let y = 0; y < 7; y++) {
      const X = x + dx, Y = y + dy;
      if (X >= 0 && X < 8 && Y >= 0 && Y < h && (cols[x] >> y) & 1) g[Y * 8 + X] = 1;
    }
  }
  return g;
}

/** The built-in font for codes first..last. */
export function defaultFont(first = 32, last = 95, h = 8, dx = 1, dy = h === 16 ? 4 : 0) {
  const glyphs = [];
  for (let c = first; c <= last; c++) glyphs.push(defaultGlyph(c, h, dx, dy));
  return glyphs;
}

/** A glyph as h bytes, one a row, the leftmost pixel in bit 7. */
export function glyphRows(g) {
  const out = new Uint8Array(g.length / 8);
  for (let y = 0; y < out.length; y++) {
    let b = 0;
    for (let x = 0; x < 8; x++) if (g[y * 8 + x]) b |= 0x80 >> x;
    out[y] = b;
  }
  return out;
}

/** Bytes -> glyph (the inverse of glyphRows). */
export function rowsToGlyph(bytes) {
  const g = new Uint8Array(bytes.length * 8);
  bytes.forEach((b, y) => { for (let x = 0; x < 8; x++) g[y * 8 + x] = (b >> (7 - x)) & 1; });
  return g;
}

/**
 * The 8x8 tiles of a glyph with ink and paper colour indices: one tile for 8x8, two (top, bottom)
 * for 8x16.
 */
export function glyphTiles(g, ink = 1, paper = 0) {
  const tiles = [];
  for (let t = 0; t < g.length / 64; t++) {
    const tile = new Uint8Array(64);
    for (let i = 0; i < 64; i++) tile[i] = g[t * 64 + i] ? ink : paper;
    tiles.push(tile);
  }
  return tiles;
}

/**
 * All the font's bytes in a tile format. layout for 8x16 glyphs: "pairs" (top, bottom, top,
 * bottom: NES / Mega Drive 8x16 sprites, a column of two tiles) or "rows" (all the tops, then all
 * the bottoms: the bottom half of character c is tile c + count).
 */
export function fontTiles(glyphs, format, { ink = 1, paper = 0, layout = "pairs" } = {}) {
  const f = TILE_FORMATS[format];
  const per = glyphs.length ? glyphs[0].length / 64 : 1;
  const order = [];
  if (per === 2 && layout === "rows") { for (let half = 0; half < 2; half++) glyphs.forEach((g) => order.push(glyphTiles(g, ink, paper)[half])); }
  else glyphs.forEach((g) => order.push(...glyphTiles(g, ink, paper)));
  const out = new Uint8Array(order.length * f.bytes);
  order.forEach((t, i) => out.set(f.encode(t), i * f.bytes));
  return out;
}

const charLabel = (code) => {
  const ch = String.fromCharCode(code);
  return code === 32 ? "space" : /[\\/*]/.test(ch) ? `'${ch}' ` : `'${ch}'`;
};

/**
 * The font as source.
 *   mode "rows": 1bpp, a glyph a line; mode "tiles": in TILE_FORMATS[format].
 */
export function fontSource(target, glyphs, { label = "font", first = 32, mode = "rows", format = "nes2", ink = 1, paper = 0, layout = "pairs" } = {}) {
  const s = syntax(target);
  const h = glyphs.length ? glyphs[0].length / 8 : 8;
  const lines = [];
  const up = label.toUpperCase();
  lines.push(s.comment(`${glyphs.length} characters from ${first} ('${String.fromCharCode(first)}'), 8x${h}` + (mode === "tiles" ? `, ${TILE_FORMATS[format].name}, ink colour ${ink}` : ", 1 bit a pixel, a byte a row, leftmost pixel in bit 7")));
  lines.push(s.constant(`${up}_FIRST`, first), s.constant(`${up}_COUNT`, glyphs.length));
  lines.push(s.label(label));
  if (mode === "rows") {
    glyphs.forEach((g, i) => lines.push(s.data(Array.from(glyphRows(g)), { size: 1, perLine: 16, comment: charLabel(first + i) })));
  } else {
    const f = TILE_FORMATS[format];
    const bytes = fontTiles(glyphs, format, { ink, paper, layout });
    const perGlyph = (h / 8) * f.bytes;
    if (h === 16 && layout === "rows") {
      for (let off = 0, i = 0; off < bytes.length; off += f.bytes, i++) {
        lines.push(s.data(Array.from(bytes.subarray(off, off + f.bytes)), { size: 1, perLine: 16, comment: `${i < glyphs.length ? "top" : "bottom"} ${charLabel(first + (i % glyphs.length))}` }));
      }
    } else {
      glyphs.forEach((_, i) => lines.push(s.data(Array.from(bytes.subarray(i * perGlyph, (i + 1) * perGlyph)), { size: 1, perLine: 16, comment: charLabel(first + i) })));
    }
  }
  return lines.join("\n");
}

/**
 * Glyphs cut from an RGBA image: a grid of cells cw x ch (cells are scaled into 8 x h if they
 * differ), ink where the pixel is on the side of the threshold away from the background colour
 * (the most common colour). Returns count glyphs, row by row.
 */
export function glyphsFromImage(img, { cw = 8, ch = 8, h = 8, count = 64, threshold = 128, ox = 0, oy = 0, gap = 0 } = {}) {
  const lum = (x, y) => {
    if (x < 0 || y < 0 || x >= img.width || y >= img.height) return null;
    const i = (y * img.width + x) * 4;
    if (img.data[i + 3] < 128) return -1;                    // transparent: paper
    return 0.299 * img.data[i] + 0.587 * img.data[i + 1] + 0.114 * img.data[i + 2];
  };
  // the background is whichever side of the threshold most pixels are on
  let dark = 0, light = 0;
  for (let y = 0; y < img.height; y++) for (let x = 0; x < img.width; x++) { const l = lum(x, y); if (l >= 0) (l < threshold ? dark++ : light++); }
  const inkIsLight = dark >= light;
  const cols = Math.max(1, Math.floor((img.width - ox + gap) / (cw + gap)));
  const glyphs = [];
  for (let k = 0; k < count; k++) {
    const gx = ox + (k % cols) * (cw + gap), gy = oy + Math.floor(k / cols) * (ch + gap);
    const g = blankGlyph(h);
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < 8; x++) {
        const l = lum(gx + Math.floor(x * cw / 8), gy + Math.floor(y * ch / h));
        if (l === null || l < 0) continue;
        g[y * 8 + x] = (inkIsLight ? l >= threshold : l < threshold) ? 1 : 0;
      }
    }
    glyphs.push(g);
  }
  return glyphs;
}

// glyph edits
export function shiftGlyph(g, dx, dy) {
  const h = g.length / 8, o = new Uint8Array(g.length);
  for (let y = 0; y < h; y++) for (let x = 0; x < 8; x++) {
    const X = x - dx, Y = y - dy;
    if (X >= 0 && X < 8 && Y >= 0 && Y < h) o[y * 8 + x] = g[Y * 8 + X];
  }
  return o;
}
export function flipGlyph(g, horizontal) {
  const h = g.length / 8, o = new Uint8Array(g.length);
  for (let y = 0; y < h; y++) for (let x = 0; x < 8; x++) o[y * 8 + x] = horizontal ? g[y * 8 + 7 - x] : g[(h - 1 - y) * 8 + x];
  return o;
}
export const invertGlyph = (g) => g.map((v) => (v ? 0 : 1));
export function boldGlyph(g) {
  const o = Uint8Array.from(g);
  for (let i = 0; i < g.length; i++) if (g[i] && (i & 7) < 7) o[i + 1] = 1;
  return o;
}
/** 8x8 <-> 8x16: pads (centred) or crops. */
export function resizeGlyph(g, h) {
  const oh = g.length / 8;
  if (oh === h) return Uint8Array.from(g);
  const o = blankGlyph(h), d = Math.floor((h - oh) / 2);
  for (let y = 0; y < h; y++) { const Y = y - d; if (Y >= 0 && Y < oh) o.set(g.subarray(Y * 8, Y * 8 + 8), y * 8); }
  return o;
}
