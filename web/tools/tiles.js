// Tile formats: 8x8 pixels of palette indices <-> the bytes each console stores.
// A tile is a Uint8Array(64) of indices, row by row.

function planar(pixels, planes, layout) {
  // layout(plane, row) -> byte offset
  const size = planes * 8;
  const out = new Uint8Array(size);
  for (let y = 0; y < 8; y++) {
    for (let p = 0; p < planes; p++) {
      let b = 0;
      for (let x = 0; x < 8; x++) b |= ((pixels[y * 8 + x] >> p) & 1) << (7 - x);
      out[layout(p, y)] = b;
    }
  }
  return out;
}

function unplanar(bytes, planes, layout) {
  const px = new Uint8Array(64);
  for (let y = 0; y < 8; y++) {
    for (let p = 0; p < planes; p++) {
      const b = bytes[layout(p, y)] || 0;
      for (let x = 0; x < 8; x++) px[y * 8 + x] |= ((b >> (7 - x)) & 1) << p;
    }
  }
  return px;
}

// SNES / Game Boy: planes in pairs, a row of each pair interleaved, pairs one after another
const snesLayout = (p, y) => (p >> 1) * 16 + y * 2 + (p & 1);

function packed(pixels, bpp, lowFirst) {
  const out = new Uint8Array(bpp * 8);
  if (bpp === 8) { out.set(pixels); return out; }
  for (let i = 0; i < 64; i += 2) {
    const a = pixels[i] & 15, b = pixels[i + 1] & 15;
    out[i >> 1] = lowFirst ? a | (b << 4) : (a << 4) | b;
  }
  return out;
}

function unpacked(bytes, bpp, lowFirst) {
  const px = new Uint8Array(64);
  if (bpp === 8) { px.set(bytes.subarray(0, 64)); return px; }
  for (let i = 0; i < 32; i++) {
    const v = bytes[i] || 0;
    px[i * 2] = lowFirst ? v & 15 : v >> 4;
    px[i * 2 + 1] = lowFirst ? v >> 4 : v & 15;
  }
  return px;
}

// the Neo Geo's fix tiles: a byte holds two pixels of a row, the left one low; the columns' pairs in the order
// 4-5, 6-7, 0-1, 2-3
const FIX_PAIRS = [16, 24, 0, 8];
function fixTile(pixels) {
  const out = new Uint8Array(32);
  for (let i = 0; i < 64; i++) out[FIX_PAIRS[(i & 7) >> 1] + (i >> 3)] |= (pixels[i] & 15) << (i & 1 ? 4 : 0);
  return out;
}
function unfixTile(bytes) {
  return Uint8Array.from({ length: 64 }, (_, i) => ((bytes[FIX_PAIRS[(i & 7) >> 1] + (i >> 3)] || 0) >> (i & 1 ? 4 : 0)) & 15);
}

/**
 * The tile formats: bpp (bits a pixel), bytes (a tile), encode(pixels) -> bytes,
 * decode(bytes) -> pixels.
 */
export const TILE_FORMATS = {
  nes2:  { name: "NES 2bpp", bpp: 2, bytes: 16, encode: (p) => planar(p, 2, (pl, y) => pl * 8 + y), decode: (b) => unplanar(b, 2, (pl, y) => pl * 8 + y) },
  gb2:   { name: "Game Boy 2bpp", bpp: 2, bytes: 16, encode: (p) => planar(p, 2, snesLayout), decode: (b) => unplanar(b, 2, snesLayout) },
  snes2: { name: "SNES 2bpp", bpp: 2, bytes: 16, encode: (p) => planar(p, 2, snesLayout), decode: (b) => unplanar(b, 2, snesLayout) },
  snes4: { name: "SNES 4bpp", bpp: 4, bytes: 32, encode: (p) => planar(p, 4, snesLayout), decode: (b) => unplanar(b, 4, snesLayout) },
  snes8: { name: "SNES 8bpp", bpp: 8, bytes: 64, encode: (p) => planar(p, 8, snesLayout), decode: (b) => unplanar(b, 8, snesLayout) },
  mode7: { name: "SNES mode 7 (8bpp, linear)", bpp: 8, bytes: 64, encode: (p) => packed(p, 8), decode: (b) => unpacked(b, 8) },
  sms4:  { name: "Master System 4bpp", bpp: 4, bytes: 32, encode: (p) => planar(p, 4, (pl, y) => y * 4 + pl), decode: (b) => unplanar(b, 4, (pl, y) => y * 4 + pl) },
  gen4:  { name: "Mega Drive 4bpp", bpp: 4, bytes: 32, encode: (p) => packed(p, 4, false), decode: (b) => unpacked(b, 4, false) },
  neofix: { name: "Neo Geo fix tile 4bpp", bpp: 4, bytes: 32, encode: fixTile, decode: unfixTile },
  gba4:  { name: "GBA 4bpp", bpp: 4, bytes: 32, encode: (p) => packed(p, 4, true), decode: (b) => unpacked(b, 4, true) },
  gba8:  { name: "GBA 8bpp", bpp: 8, bytes: 64, encode: (p) => packed(p, 8), decode: (b) => unpacked(b, 8) },
  sat4:  { name: "Saturn 4bpp cell", bpp: 4, bytes: 32, encode: (p) => packed(p, 4, false), decode: (b) => unpacked(b, 4, false) },
  sat8:  { name: "Saturn 8bpp cell", bpp: 8, bytes: 64, encode: (p) => packed(p, 8), decode: (b) => unpacked(b, 8) },
};

export const flipH = (t) => { const o = new Uint8Array(64); for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) o[y * 8 + x] = t[y * 8 + 7 - x]; return o; };
export const flipV = (t) => { const o = new Uint8Array(64); for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) o[y * 8 + x] = t[(7 - y) * 8 + x]; return o; };

const keyOf = (t) => String.fromCharCode(...t);

/** Cuts indexed pixels (w x h, multiples of 8) into 8x8 tiles, row by row. */
export function cutTiles(indices, w, h) {
  const tiles = [];
  for (let ty = 0; ty < h / 8; ty++) {
    for (let tx = 0; tx < w / 8; tx++) {
      const t = new Uint8Array(64);
      for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) t[y * 8 + x] = indices[(ty * 8 + y) * w + tx * 8 + x];
      tiles.push(t);
    }
  }
  return tiles;
}

/** Puts tiles back into w x h indexed pixels. */
export function joinTiles(tiles, w, h) {
  const out = new Uint8Array(w * h);
  const cols = w / 8;
  tiles.forEach((t, i) => {
    const tx = i % cols, ty = Math.floor(i / cols);
    if (ty * 8 >= h) return;
    for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) out[(ty * 8 + y) * w + tx * 8 + x] = t[y * 8 + x];
  });
  return out;
}

/**
 * Removes repeated tiles. Returns { tiles, map: [{ tile, h, v }] }, where map has an entry for
 * each input tile. flips: also match horizontally and/or vertically flipped tiles.
 * start: tiles already in place before these (their indices are offset).
 */
export function dedupe(tiles, { flips = false, start = 0, keepFirstBlank = false } = {}) {
  const out = [], seen = new Map(), map = [];
  if (keepFirstBlank) { const b = new Uint8Array(64); out.push(b); seen.set(keyOf(b), { tile: 0, h: false, v: false }); }
  for (const t of tiles) {
    let hit = seen.get(keyOf(t));
    if (!hit && flips) {
      const hh = flipH(t), vv = flipV(t), hv = flipV(hh);
      for (const [c, fh, fv] of [[hh, true, false], [vv, false, true], [hv, true, true]]) {
        const m = seen.get(keyOf(c));
        if (m) { hit = { tile: m.tile, h: fh !== m.h, v: fv !== m.v }; break; }
      }
    }
    if (!hit) {
      hit = { tile: out.length, h: false, v: false };
      seen.set(keyOf(t), hit);
      out.push(t);
    }
    map.push({ tile: hit.tile + start, h: hit.h, v: hit.v });
  }
  return { tiles: out, map };
}

/** Encodes tiles one after another. */
export function encodeTiles(tiles, format) {
  const f = TILE_FORMATS[format];
  const out = new Uint8Array(tiles.length * f.bytes);
  tiles.forEach((t, i) => out.set(f.encode(t), i * f.bytes));
  return out;
}

/** Decodes all the tiles in a byte array. */
export function decodeTiles(bytes, format) {
  const f = TILE_FORMATS[format];
  const tiles = [];
  for (let o = 0; o + f.bytes <= bytes.length; o += f.bytes) tiles.push(f.decode(bytes.subarray(o, o + f.bytes)));
  return tiles;
}

/** The colours a tile uses. */
export const tileColors = (t) => new Set(t);
