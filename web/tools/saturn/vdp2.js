// VDP2 scroll screen assets: bitmaps and cells, colour RAM, and the registers that show them.
// No DOM: tested under node.
//
// VRAM is 512 KB (4 Mbit): banks A0, A1, B0, B1 of 128 KB at 0x00000, 0x20000, 0x40000,
// 0x60000 (VDP2_VRAM = 0x25E00000 for the SH-2).
//
// Registers used here (VDP2 manual):
//   RAMCTL  bits 13-12 CRMD: colour RAM mode 0 (1024 colours, RGB 5:5:5), 1 (2048, RGB 5:5:5),
//           2 (1024, RGB 8:8:8, a longword each); bits 9/8: VRAM-B / VRAM-A split
//   BGON    bits 0-3 NBG0-3 on; bits 8-11 their transparency off (colour 0 / MSB 0 is shown)
//   CHCTLA  NBG1: colours (13-12: 16, 256, 2048, 32768), bitmap size (11-10), bitmap (9),
//           character size (8: 1x1 or 2x2 cells); NBG0: colours (6-4, also 4: 16.7M),
//           bitmap size (3-2), bitmap (1), character size (0)
//   CHCTLB  NBG3: colours (5: 16/256), character size (4); NBG2: colours (1), size (0)
//   BMPNA   bitmap palette number: NBG1 bits 10-8, NBG0 bits 2-0 (bits 6-4 of the palette
//           number, i.e. units of 256 colours)
//   PNCNn   pattern name control: 15 PNB (1: one-word pattern names), 14 CNSM (1: 12-bit
//           character numbers without flips), 7-5 supplementary palette bits 6-4, 4-0
//           supplementary character number bits
//   PLSZ    plane size of NBGn at bits 2n+1..2n: 0 1x1 page, 1 2x1, 3 2x2
//   MPOFN   map offset of NBGn at bits 4n+2..4n: the top 3 bits of plane addresses (and the
//           bitmap address in units of 0x20000)
//   MPABNn  planes A (5-0) and B (13-8); MPCDNn planes C and D: the low 6 bits of each plane's
//           address in units of a page
//   CRAOFA  colour RAM offset of NBGn at bits 4n+2..4n (units of 256 colours)
//   ZMXINn/ZMYINn (NBG0/1) zoom: 1 is 1.0 (0 would not draw)
//
// Pattern name data. Two words: VF (15), HF (14), special priority (13), special colour
// calculation (12), palette number (6-0); then the character number (14-0). One word, 16
// colours: palette bits 3-0 (15-12), then VF (11), HF (10) and character number bits 9-0
// (with CNSM = 1: character number bits 11-0, no flips); 256 colours: palette bits 6-4
// (14-12). Character numbers count 32-byte units from the start of VRAM; the bits a one-word
// name lacks come from PNCN's supplementary character number: 1x1 cells, CNSM 0: number bits
// 14-10; CNSM 1: bits 14-12 (from supplement bits 4-2); 2x2 characters keep the number's two
// low bits in supplement bits 1-0 and take bits 11-2 (CNSM 0) or 13-2 (CNSM 1) from the name.
// A page is 64x64 cells (32x32 2x2 characters): 0x2000 bytes of one-word names for 1x1
// cells, 0x800 for 2x2, twice that with two-word names. Plane addresses count pages.

import { COLOR_FORMATS } from "../image.js";

export const BITMAP_SIZES = { "512x256": [512, 256, 0], "512x512": [512, 512, 1], "1024x256": [1024, 256, 2], "1024x512": [1024, 512, 3] };
export const VRAM_SIZE = 0x80000;
export const CHCN = { 16: 0, 256: 1, 2048: 2, 32768: 3, 16777216: 4 };

/** Colour RAM bytes for a palette ([[r,g,b]]) in a colour RAM mode (0/1: RGB 5:5:5 words, 2: 0x00BBGGRR longs). */
export function cramBytes(palette, mode) {
  if (mode === 2) {
    const out = new Uint8Array(palette.length * 4);
    palette.forEach(([r, g, b], i) => { out[i * 4 + 1] = b; out[i * 4 + 2] = g; out[i * 4 + 3] = r; });
    return out;
  }
  const out = new Uint8Array(palette.length * 2);
  palette.forEach((c, i) => { const v = COLOR_FORMATS.bgr555.encode(c); out[i * 2] = v >> 8; out[i * 2 + 1] = v & 255; });
  return out;
}

/** Colours a colour RAM mode holds. */
export const cramColors = (mode) => (mode === 1 ? 2048 : 1024);

/**
 * A bitmap: indices (w x h image of palette indices) or rgb (the RGBA image) laid into a
 * bitmap of the chosen size. colors: 16, 256 (indices) or 32768 (RGB 5:5:5 with bit 15 set on
 * opaque dots: a dot with bit 15 clear is transparent). Returns the VRAM bytes.
 */
export function bitmapBytes({ width, height, indices, rgba, colors, size }) {
  const [bw, bh] = BITMAP_SIZES[size];
  if (width > bw || height > bh) throw new Error(`the image (${width}x${height}) is bigger than the ${size} bitmap`);
  const bpp = colors === 16 ? 4 : colors === 256 ? 8 : 16;
  const out = new Uint8Array(bw * bh * bpp / 8);
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
    const i = y * width + x, d = y * bw + x;
    if (bpp === 4) out[d >> 1] |= (indices[i] & 15) << (x & 1 ? 0 : 4);
    else if (bpp === 8) out[d] = indices[i];
    else {
      const a = rgba[i * 4 + 3];
      const v = a < 128 ? 0 : 0x8000 | COLOR_FORMATS.bgr555.encode([rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2]]);
      out[d * 2] = v >> 8; out[d * 2 + 1] = v & 255;
    }
  }
  return out;
}

/** Register values for a bitmap on NBG0 or NBG1. */
export function bitmapRegisters({ layer, colors, size, address, palette = 0, craMode = 0, transparent = true }) {
  if (layer > 1) throw new Error("only NBG0 and NBG1 can be bitmaps");
  if (address % 0x20000) throw new Error("a bitmap starts on a 0x20000 boundary");
  const [, , sz] = BITMAP_SIZES[size];
  const chcn = CHCN[colors];
  if (layer === 1 && colors > 32768) throw new Error("NBG1 has at most 32768 colours");
  const regs = [];
  regs.push(["RAMCTL", craMode << 12, `colour RAM mode ${craMode}`]);
  regs.push(["BGON", (1 << layer) | (transparent ? 0 : 0x100 << layer), `NBG${layer} on` + (transparent ? "" : ", transparency off")]);
  const ch = layer === 0 ? (chcn << 4) | (sz << 2) | 2 : (chcn << 12) | (sz << 10) | 0x200;
  regs.push(["CHCTLA", ch, `NBG${layer}: ${colors >= 32768 ? "RGB" : colors + "-colour"} ${size} bitmap`]);
  regs.push(["BMPNA", layer === 0 ? palette & 7 : (palette & 7) << 8, `bitmap palette ${palette} (colour RAM from colour ${palette * 256})`]);
  regs.push(["MPOFN", (address / 0x20000) << (4 * layer), `bitmap at VRAM ${hex(address)}`]);
  regs.push(...zoomRegs(layer));
  return regs;
}

function zoomRegs(layer) {
  if (layer > 1) return [];
  return [[`ZMXIN${layer}`, 1, "zoom 1.0"], [`ZMXDN${layer}`, 0, ""], [`ZMYIN${layer}`, 1, ""], [`ZMYDN${layer}`, 0, ""]];
}

const hex = (n, d = 5) => "0x" + n.toString(16).toUpperCase().padStart(d, "0");

/** Bytes of a page of pattern names. */
export const pageBytes = (pnWords, charSize) => (charSize === 2 ? 32 * 32 : 64 * 64) * 2 * pnWords;
export const PLANE_PAGES = { "1x1": [1, 1, 0], "2x1": [2, 1, 1], "2x2": [2, 2, 3] };

// a character (cs x cs pixels) flipped
function flipChar(px, cs, h, v) {
  const o = new Uint8Array(px.length);
  for (let y = 0; y < cs; y++) for (let x = 0; x < cs; x++) o[y * cs + x] = px[(v ? cs - 1 - y : y) * cs + (h ? cs - 1 - x : x)];
  return o;
}

/**
 * Cells: cuts palette indices (w x h) into characters (8x8, or 16x16 for 2x2 characters),
 * removes repeats (with flips when the names can hold them) and builds the plane's pattern
 * names. Returns { chars (VRAM bytes), map (VRAM bytes, the whole plane), charCount,
 * supplement (PNCN bits 4-0), pncn, errors }.
 * opts: { width, height, indices, colors (16|256), charSize (1|2), pnWords (1|2), cnsm (0|1),
 * charAddr, palette (16 colours: 0-127 in units of 16 colours; 256: 0-7 in units of 256),
 * plane ("1x1"|"2x1"|"2x2"), flips }
 */
export function cellData(o) {
  const cs = o.charSize === 2 ? 16 : 8;
  const bpp = o.colors === 16 ? 4 : 8;
  const charBytes = cs * cs * bpp / 8;
  const [px, py] = PLANE_PAGES[o.plane];
  const perPage = o.charSize === 2 ? 32 : 64;
  const cols = px * perPage, rows = py * perPage;
  if (o.width > cols * cs || o.height > rows * cs) throw new Error(`the image (${o.width}x${o.height}) is bigger than a ${o.plane} plane (${cols * cs}x${rows * cs})`);
  if (o.charAddr % 32) throw new Error("characters start on a 32-byte boundary");
  const canFlip = o.flips && (o.pnWords === 2 || !o.cnsm);
  // characters, row by row, blank where the image ends
  const chars = [], seen = new Map(), names = [];
  const key = (c) => String.fromCharCode(...c);
  const add = (c) => {
    let hit = seen.get(key(c));
    if (!hit && canFlip) {
      for (const [fh, fv] of [[true, false], [false, true], [true, true]]) {
        const m = seen.get(key(flipChar(c, cs, fh, fv)));
        if (m) { hit = { n: m.n, h: fh !== m.h, v: fv !== m.v }; break; }
      }
    }
    if (!hit) { hit = { n: chars.length, h: false, v: false }; seen.set(key(c), hit); chars.push(c); }
    return hit;
  };
  add(new Uint8Array(cs * cs)); // character 0: blank, for the rest of the plane
  const cw = Math.ceil(o.width / cs), ch = Math.ceil(o.height / cs);
  const grid = [];
  for (let ty = 0; ty < rows; ty++) for (let tx = 0; tx < cols; tx++) {
    if (tx >= cw || ty >= ch) { grid.push({ n: 0, h: false, v: false }); continue; }
    const c = new Uint8Array(cs * cs);
    for (let y = 0; y < cs; y++) for (let x = 0; x < cs; x++) {
      const X = tx * cs + x, Y = ty * cs + y;
      c[y * cs + x] = X < o.width && Y < o.height ? o.indices[Y * o.width + X] & (o.colors === 16 ? 15 : 255) : 0;
    }
    grid.push(add(c));
  }
  // character bytes: a 2x2 character is its four 8x8 cells, top left, top right, bottom left,
  // bottom right; a cell's dots are packed, 4bpp high nibble first
  const charData = new Uint8Array(chars.length * charBytes);
  chars.forEach((c, k) => {
    let at = k * charBytes;
    for (const [cx, cy] of cs === 16 ? [[0, 0], [8, 0], [0, 8], [8, 8]] : [[0, 0]]) {
      for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x += bpp === 4 ? 2 : 1) {
        const a = c[(cy + y) * cs + cx + x];
        charData[at++] = bpp === 4 ? (a << 4) | c[(cy + y) * cs + cx + x + 1] : a;
      }
    }
  });
  if (o.charAddr + charData.length > VRAM_SIZE) throw new Error("the characters run past the end of VRAM");
  // pattern names
  const errors = [];
  const unit = (n) => (o.charAddr + n * charBytes) / 32;
  let supplement = 0;
  const pal = o.colors === 16 ? o.palette & 127 : (o.palette & 7) << 4;
  const word = (g) => {
    const num = unit(g.n);
    if (o.pnWords === 2) return [(g.v ? 0x8000 : 0) | (g.h ? 0x4000 : 0) | pal, num & 0x7FFF];
    let low, sup;
    if (o.charSize === 1) {
      if (!o.cnsm) { low = num & 0x3FF; sup = (num >> 10) & 31; }
      else { low = num & 0xFFF; sup = ((num >> 12) & 7) << 2; }
    } else if (!o.cnsm) { low = (num >> 2) & 0x3FF; sup = (((num >> 12) & 7) << 2) | (num & 3); }
    else { low = (num >> 2) & 0xFFF; sup = (((num >> 14) & 1) << 4) | (num & 3); }
    const flip = o.cnsm ? 0 : (g.v ? 0x800 : 0) | (g.h ? 0x400 : 0);
    const p = o.colors === 16 ? (pal & 15) << 12 : (pal >> 4) << 12;
    return [p | flip | low, sup];
  };
  const pages = [];
  for (let pgy = 0; pgy < py; pgy++) for (let pgx = 0; pgx < px; pgx++) {
    const page = [];
    for (let y = 0; y < perPage; y++) for (let x = 0; x < perPage; x++) page.push(grid[(pgy * perPage + y) * cols + pgx * perPage + x]);
    pages.push(page);
  }
  const map = new Uint8Array(pages.length * pageBytes(o.pnWords, o.charSize));
  let at = 0, first = true;
  for (const page of pages) for (const g of page) {
    const [w0, w1] = word(g);
    if (o.pnWords === 2) { map[at++] = w0 >> 8; map[at++] = w0 & 255; map[at++] = w1 >> 8; map[at++] = w1 & 255; }
    else {
      map[at++] = w0 >> 8; map[at++] = w0 & 255;
      if (first) { supplement = w1; first = false; }
      else if (w1 !== supplement && errors.length === 0) errors.push("the characters do not share the bits one-word pattern names take from PNCN's supplement: use two-word names, CNSM 1, or move the characters");
    }
  }
  const pncn = (o.pnWords === 1 ? 0x8000 : 0) | (o.cnsm ? 0x4000 : 0) | (o.colors === 16 ? ((pal >> 4) & 7) << 5 : 0) | (o.pnWords === 1 ? supplement & 31 : 0);
  return { chars: charData, map, charCount: chars.length, supplement, pncn, errors, cols, rows, charBytes };
}

/** Register values for cells on NBGn (planes A-D all at the one plane at mapAddr). */
export function cellRegisters({ layer, colors, charSize, pnWords, cnsm, plane, mapAddr, pncn, craMode = 0, transparent = true }) {
  const pb = pageBytes(pnWords, charSize);
  if (mapAddr % pb) throw new Error(`the map starts on a page boundary (${hex(pb, 4)} bytes)`);
  const [px, py, plsz] = PLANE_PAGES[plane];
  const page = mapAddr / pb;
  if (page % (px * py)) throw new Error(`a ${plane} plane starts on a ${px * py}-page boundary`);
  const mp = page & 63, off = page >> 6;
  if (off > 7) throw new Error("the map address is out of range");
  const regs = [];
  regs.push(["RAMCTL", craMode << 12, `colour RAM mode ${craMode}`]);
  regs.push(["BGON", (1 << layer) | (transparent ? 0 : 0x100 << layer), `NBG${layer} on`]);
  if (layer < 2) {
    const ch = layer === 0 ? (CHCN[colors] << 4) | (charSize === 2 ? 1 : 0) : (CHCN[colors] << 12) | (charSize === 2 ? 0x100 : 0);
    regs.push(["CHCTLA", ch, `NBG${layer}: ${colors}-colour cells, ${charSize === 2 ? "2x2" : "1x1"} characters`]);
  } else {
    if (colors > 256) throw new Error(`NBG${layer} has at most 256 colours`);
    const sh = layer === 2 ? 0 : 4;
    regs.push(["CHCTLB", ((colors === 256 ? 2 : 0) | (charSize === 2 ? 1 : 0)) << sh, `NBG${layer}: ${colors}-colour cells, ${charSize === 2 ? "2x2" : "1x1"} characters`]);
  }
  regs.push([`PNCN${layer}`, pncn, `${pnWords === 1 ? "one-word" : "two-word"} pattern names` + (pnWords === 1 ? `, CNSM ${cnsm ? 1 : 0}, supplement ${hex(pncn & 0x3FF, 3)}` : "")]);
  regs.push(["PLSZ", plsz << (2 * layer), `${plane}-page planes`]);
  regs.push(["MPOFN", off << (4 * layer), "map offset (plane address bits 8-6)"]);
  regs.push([`MPABN${layer}`, mp | (mp << 8), `planes A and B at page ${page} (VRAM ${hex(mapAddr)})`]);
  regs.push([`MPCDN${layer}`, mp | (mp << 8), "planes C and D: the same plane"]);
  regs.push(...zoomRegs(layer));
  return regs;
}

/** VDP2 VRAM bank of a byte address. */
export const bankAt = (addr) => ["A0", "A1", "B0", "B1"][Math.min(3, Math.floor(addr / 0x20000))];

/** The banks [from, from + size) touches. */
export function banksSpanned(from, size) {
  const out = [];
  for (let b = Math.floor(from / 0x20000); b <= Math.floor((from + Math.max(1, size) - 1) / 0x20000) && b < 4; b++) out.push(["A0", "A1", "B0", "B1"][b]);
  return out;
}

/** Decodes cell data back to RGBA (for the preview). */
export function renderCells({ chars, map, cols, rows, charSize, colors, pnWords, cnsm, charAddr, supplement }, palette) {
  const cs = charSize === 2 ? 16 : 8, bpp = colors === 16 ? 4 : 8, charBytes = cs * cs * bpp / 8;
  const w = cols * cs, h = rows * cs;
  const img = { width: w, height: h, data: new Uint8ClampedArray(w * h * 4) };
  const perPage = charSize === 2 ? 32 : 64, pagesX = cols / perPage;
  const pb = perPage * perPage * pnWords * 2;
  for (let ty = 0; ty < rows; ty++) for (let tx = 0; tx < cols; tx++) {
    const page = Math.floor(ty / perPage) * pagesX + Math.floor(tx / perPage);
    const at = page * pb + ((ty % perPage) * perPage + (tx % perPage)) * pnWords * 2;
    const w0 = (map[at] << 8) | map[at + 1];
    let num, hf, vf, pal;
    if (pnWords === 2) { num = ((map[at + 2] << 8) | map[at + 3]) & 0x7FFF; hf = w0 & 0x4000; vf = w0 & 0x8000; pal = w0 & 127; }
    else {
      vf = !cnsm && w0 & 0x800; hf = !cnsm && w0 & 0x400;
      pal = colors === 16 ? ((w0 >> 12) & 15) : ((w0 >> 12) & 7) << 4;
      if (charSize === 1) num = cnsm ? (w0 & 0xFFF) | (((supplement >> 2) & 7) << 12) : (w0 & 0x3FF) | ((supplement & 31) << 10);
      else num = cnsm ? ((w0 & 0xFFF) << 2) | (((supplement >> 4) & 1) << 14) | (supplement & 3) : ((w0 & 0x3FF) << 2) | (((supplement >> 2) & 7) << 12) | (supplement & 3);
    }
    const k = (num * 32 - charAddr) / charBytes;
    for (let y = 0; y < cs; y++) for (let x = 0; x < cs; x++) {
      const sx = hf ? cs - 1 - x : x, sy = vf ? cs - 1 - y : y;
      const cell = cs === 16 ? (sy >> 3) * 2 + (sx >> 3) : 0, cx = sx & 7, cy = sy & 7;
      const o = k * charBytes + cell * 8 * 8 * bpp / 8 + (cy * 8 + cx) * bpp / 8;
      const v = bpp === 4 ? (chars[Math.floor(o)] >> (cx & 1 ? 0 : 4)) & 15 : chars[o];
      const c = palette[v] || [0, 0, 0];
      const d = ((ty * cs + y) * w + tx * cs + x) * 4;
      img.data[d] = c[0]; img.data[d + 1] = c[1]; img.data[d + 2] = c[2]; img.data[d + 3] = v ? 255 : 0;
    }
  }
  return img;
}
