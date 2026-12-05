// GX textures: the GameCube / Wii texture formats, their block tiling, a CMPR (S3TC) block
// encoder, TLUTs, TPL files and the BP texture register values. No DOM: tested under node.
//
// Every GX texture is stored as 32-byte blocks in raster order of blocks; inside a block the
// texels are in raster order. Block sizes (texels): 8x8 for 4-bit formats (I4, C4, CMPR),
// 8x4 for 8-bit (I8, IA4, C8), 4x4 for 16-bit (IA8, RGB565, RGB5A3, C14X2) and RGBA8, whose
// 4x4 block takes 64 bytes: 32 bytes of A,R pairs then 32 bytes of G,B pairs. A texture's
// width and height are padded up to whole blocks. 16-bit values are big-endian.

/** Format codes as TX_SETIMAGE0 holds them (bits 20-23). */
export const TEX_FORMATS = {
  I4:     { code: 0x0, bw: 8, bh: 8, bpp: 4,  name: "I4 (4-bit intensity)" },
  I8:     { code: 0x1, bw: 8, bh: 4, bpp: 8,  name: "I8 (8-bit intensity)" },
  IA4:    { code: 0x2, bw: 8, bh: 4, bpp: 8,  name: "IA4 (4-bit intensity + 4-bit alpha)" },
  IA8:    { code: 0x3, bw: 4, bh: 4, bpp: 16, name: "IA8 (8-bit intensity + 8-bit alpha)" },
  RGB565: { code: 0x4, bw: 4, bh: 4, bpp: 16, name: "RGB565" },
  RGB5A3: { code: 0x5, bw: 4, bh: 4, bpp: 16, name: "RGB5A3 (RGB555 or ARGB3444)" },
  RGBA8:  { code: 0x6, bw: 4, bh: 4, bpp: 32, name: "RGBA8 (two-pass AR/GB blocks)" },
  C4:     { code: 0x8, bw: 8, bh: 8, bpp: 4,  name: "C4 (16-colour TLUT)", palette: 16 },
  C8:     { code: 0x9, bw: 8, bh: 4, bpp: 8,  name: "C8 (256-colour TLUT)", palette: 256 },
  CMPR:   { code: 0xE, bw: 8, bh: 8, bpp: 4,  name: "CMPR (S3TC / DXT1 blocks)" },
};

/** TLUT formats as TX_SETTLUT holds them (bits 10-11). */
export const TLUT_FORMATS = { IA8: 0, RGB565: 1, RGB5A3: 2 };

const ex5 = (v) => (v << 3) | (v >> 2), ex6 = (v) => (v << 2) | (v >> 4), ex4 = (v) => v * 17, ex3 = (v) => (v << 5) | (v << 2) | (v >> 1);
const q = (v, bits) => Math.round(v * ((1 << bits) - 1) / 255);
const lum = (r, g, b) => Math.round(0.299 * r + 0.587 * g + 0.114 * b);

// ------------------------------------------------------------------- 16-bit texel colours

export function enc565(r, g, b) { return (q(r, 5) << 11) | (q(g, 6) << 5) | q(b, 5); }
export function dec565(v) { return [ex5(v >> 11), ex6((v >> 5) & 63), ex5(v & 31), 255]; }
/** RGB5A3: bit 15 set: 1RRRRRGGGGGBBBBB (opaque); clear: 0AAARRRRGGGGBBBB. */
export function enc5A3(r, g, b, a) {
  if (a >= 0xE0) return 0x8000 | (q(r, 5) << 10) | (q(g, 5) << 5) | q(b, 5);
  return (q(a, 3) << 12) | (q(r, 4) << 8) | (q(g, 4) << 4) | q(b, 4);
}
export function dec5A3(v) {
  if (v & 0x8000) return [ex5((v >> 10) & 31), ex5((v >> 5) & 31), ex5(v & 31), 255];
  return [ex4((v >> 8) & 15), ex4((v >> 4) & 15), ex4(v & 15), ex3((v >> 12) & 7)];
}
/** IA8: alpha in the high byte, intensity in the low byte. */
export function encIA8(r, g, b, a) { return (a << 8) | lum(r, g, b); }
export function decIA8(v) { const i = v & 255; return [i, i, i, v >> 8]; }

const TLUT_CODEC = {
  IA8: [encIA8, decIA8], RGB565: [(r, g, b) => enc565(r, g, b), dec565], RGB5A3: [enc5A3, dec5A3],
};

// ------------------------------------------------------------------------------ tiling

/** Width and height padded to whole blocks. */
export function paddedSize(fmt, w, h) {
  const f = TEX_FORMATS[fmt];
  return [Math.ceil(w / f.bw) * f.bw, Math.ceil(h / f.bh) * f.bh];
}

/** Bytes of a w x h texture (after padding). */
export function textureSize(fmt, w, h) {
  const [pw, ph] = paddedSize(fmt, w, h);
  return pw * ph * TEX_FORMATS[fmt].bpp / 8;
}

// Calls fn(x, y) for every texel in storage order (blocks in raster order, texels in raster
// order inside each block).
function eachTexel(fmt, w, h, fn) {
  const f = TEX_FORMATS[fmt];
  const [pw, ph] = paddedSize(fmt, w, h);
  for (let by = 0; by < ph; by += f.bh)
    for (let bx = 0; bx < pw; bx += f.bw)
      for (let y = 0; y < f.bh; y++)
        for (let x = 0; x < f.bw; x++) fn(bx + x, by + y);
}

// RGBA of a texel, transparent black outside the image (the padding)
function texel(img, x, y) {
  if (x >= img.width || y >= img.height) return [0, 0, 0, 0];
  const i = (y * img.width + x) * 4;
  return [img.data[i], img.data[i + 1], img.data[i + 2], img.data[i + 3]];
}

// ------------------------------------------------------------------------------ encode

/**
 * Encodes an RGBA image ({ width, height, data }) as a GX texture.
 * fmt: a TEX_FORMATS key. For C4/C8, opts.indices (palette indices of every pixel, w*h) and
 * opts.palette ([[r,g,b,a]]) and opts.tlutFormat ("IA8" | "RGB565" | "RGB5A3") are used; the
 * result then has .tlut (big-endian 16-bit entries, padded to 16 entries a 32-byte block).
 * Returns { data: Uint8Array, width, height, paddedWidth, paddedHeight, tlut? }.
 */
export function encodeTexture(img, fmt, opts = {}) {
  const f = TEX_FORMATS[fmt];
  if (!f) throw new Error(`unknown texture format ${fmt}`);
  const w = img.width, h = img.height;
  if (w < 1 || h < 1 || w > 1024 || h > 1024) throw new Error("GX textures are 1 to 1024 texels a side");
  const [pw, ph] = paddedSize(fmt, w, h);
  const out = new Uint8Array(textureSize(fmt, w, h));
  const res = { data: out, width: w, height: h, paddedWidth: pw, paddedHeight: ph };
  let o = 0;
  if (fmt === "CMPR") {
    // 8x8 blocks of four 4x4 sub-blocks (top left, top right, bottom left, bottom right)
    for (let by = 0; by < ph; by += 8)
      for (let bx = 0; bx < pw; bx += 8)
        for (const [sx, sy] of [[0, 0], [4, 0], [0, 4], [4, 4]]) {
          const px = [];
          for (let y = 0; y < 4; y++) for (let x = 0; x < 4; x++) px.push(texel(img, bx + sx + x, by + sy + y));
          out.set(encodeCmprBlock(px), o); o += 8;
        }
    return res;
  }
  if (fmt === "RGBA8") {
    for (let by = 0; by < ph; by += 4)
      for (let bx = 0; bx < pw; bx += 4) {
        for (let i = 0; i < 16; i++) {
          const [r, g, b, a] = texel(img, bx + (i & 3), by + (i >> 2));
          out[o + i * 2] = a; out[o + i * 2 + 1] = r;            // first pass: A R
          out[o + 32 + i * 2] = g; out[o + 32 + i * 2 + 1] = b;  // second pass: G B
        }
        o += 64;
      }
    return res;
  }
  let nib = 0, half = false;
  const idx = (x, y) => (x < w && y < h ? opts.indices[y * w + x] : 0);
  eachTexel(fmt, w, h, (x, y) => {
    const [r, g, b, a] = texel(img, x, y);
    switch (fmt) {
      case "I4": case "C4": {
        const v = fmt === "I4" ? q(lum(r, g, b), 4) : idx(x, y) & 15;
        if (!half) nib = v << 4; else out[o++] = nib | v;
        half = !half;
        break;
      }
      case "I8": out[o++] = lum(r, g, b); break;
      case "C8": out[o++] = idx(x, y) & 255; break;
      case "IA4": out[o++] = (q(a, 4) << 4) | q(lum(r, g, b), 4); break;
      default: {
        const v = fmt === "IA8" ? encIA8(r, g, b, a) : fmt === "RGB565" ? enc565(r, g, b) : enc5A3(r, g, b, a);
        out[o++] = v >> 8; out[o++] = v & 255;
      }
    }
  });
  if (f.palette) {
    const tf = opts.tlutFormat || "RGB5A3";
    const enc = TLUT_CODEC[tf][0];
    const n = Math.max(16, Math.ceil((opts.palette || []).length / 16) * 16);
    const t = new Uint8Array(n * 2);
    (opts.palette || []).forEach((c, i) => { const v = enc(c[0], c[1], c[2], c[3] ?? 255); t[i * 2] = v >> 8; t[i * 2 + 1] = v & 255; });
    res.tlut = t;
    res.tlutFormat = tf;
  }
  return res;
}

// ------------------------------------------------------------------------------ decode

/**
 * Decodes a GX texture to RGBA ({ width, height, data }), cropped to w x h.
 * tlut: the palette bytes (big-endian) for C4/C8, tlutFormat its format.
 */
export function decodeTexture(bytes, fmt, w, h, tlut = null, tlutFormat = "RGB5A3") {
  const f = TEX_FORMATS[fmt];
  const [pw, ph] = paddedSize(fmt, w, h);
  const img = { width: w, height: h, data: new Uint8ClampedArray(w * h * 4) };
  const put = (x, y, c) => {
    if (x >= w || y >= h) return;
    const i = (y * w + x) * 4;
    img.data[i] = c[0]; img.data[i + 1] = c[1]; img.data[i + 2] = c[2]; img.data[i + 3] = c[3];
  };
  const pal = (i) => {
    if (!tlut || i * 2 + 1 >= tlut.length) return [255, 0, 255, 255];
    return TLUT_CODEC[tlutFormat][1]((tlut[i * 2] << 8) | tlut[i * 2 + 1]);
  };
  let o = 0;
  if (fmt === "CMPR") {
    for (let by = 0; by < ph; by += 8)
      for (let bx = 0; bx < pw; bx += 8)
        for (const [sx, sy] of [[0, 0], [4, 0], [0, 4], [4, 4]]) {
          const px = decodeCmprBlock(bytes.subarray(o, o + 8)); o += 8;
          for (let i = 0; i < 16; i++) put(bx + sx + (i & 3), by + sy + (i >> 2), px[i]);
        }
    return img;
  }
  if (fmt === "RGBA8") {
    for (let by = 0; by < ph; by += 4)
      for (let bx = 0; bx < pw; bx += 4) {
        for (let i = 0; i < 16; i++) put(bx + (i & 3), by + (i >> 2), [bytes[o + i * 2 + 1], bytes[o + 32 + i * 2], bytes[o + 32 + i * 2 + 1], bytes[o + i * 2]]);
        o += 64;
      }
    return img;
  }
  let half = false;
  eachTexel(fmt, w, h, (x, y) => {
    let c;
    switch (fmt) {
      case "I4": case "C4": {
        const v = half ? bytes[o++] & 15 : bytes[o] >> 4;
        half = !half;
        c = fmt === "I4" ? [v * 17, v * 17, v * 17, v * 17] : pal(v);
        break;
      }
      case "I8": { const v = bytes[o++]; c = [v, v, v, v]; break; }
      case "C8": c = pal(bytes[o++]); break;
      case "IA4": { const v = bytes[o++]; const i = (v & 15) * 17; c = [i, i, i, (v >> 4) * 17]; break; }
      default: {
        const v = (bytes[o] << 8) | bytes[o + 1]; o += 2;
        c = fmt === "IA8" ? decIA8(v) : fmt === "RGB565" ? dec565(v) : dec5A3(v);
      }
    }
    put(x, y, c);
  });
  return img;
}

// ------------------------------------------------------------------------------ CMPR

// The GameCube blends CMPR's in-between colours as 5/8 + 3/8 (Dolphin does the same to match
// the hardware), not the 2/3 + 1/3 of PC DXT1.
const blend = (a, b) => (a * 5 + b * 3) >> 3;

/** The four colours of a CMPR sub-block from its two RGB565 end points. */
export function cmprPalette(c0, c1) {
  const a = dec565(c0), b = dec565(c1);
  if (c0 > c1) return [a, b, [blend(a[0], b[0]), blend(a[1], b[1]), blend(a[2], b[2]), 255], [blend(b[0], a[0]), blend(b[1], a[1]), blend(b[2], a[2]), 255]];
  return [a, b, [(a[0] + b[0]) >> 1, (a[1] + b[1]) >> 1, (a[2] + b[2]) >> 1, 255], [0, 0, 0, 0]];
}

/** 8 bytes of a CMPR sub-block -> 16 RGBA texels. */
export function decodeCmprBlock(b) {
  const c0 = (b[0] << 8) | b[1], c1 = (b[2] << 8) | b[3];
  const p = cmprPalette(c0, c1);
  const out = [];
  for (let y = 0; y < 4; y++) for (let x = 0; x < 4; x++) out.push(p[(b[4 + y] >> (6 - 2 * x)) & 3]);
  return out;
}

const dist2 = (a, b) => { const dr = a[0] - b[0], dg = a[1] - b[1], db = a[2] - b[2]; return 2 * dr * dr + 4 * dg * dg + db * db; };

/**
 * Encodes 16 RGBA texels (row by row) as a CMPR sub-block: colour 0 and 1 (RGB565,
 * big-endian), then a byte a row of 2-bit indices, the leftmost texel in the top bits.
 * Opaque blocks use the four-colour mode (colour 0 > colour 1); a block with any texel of
 * alpha < 128 uses the three-colour mode (colour 0 <= colour 1), index 3 being transparent.
 * The end points come from the principal axis of the colours, refined by least squares.
 */
export function encodeCmprBlock(px) {
  const transparent = px.some((p) => p[3] < 128);
  const solid = px.filter((p) => p[3] >= 128);
  const out = new Uint8Array(8);
  if (!solid.length) { out[0] = 0; out[1] = 0; out[2] = 0xFF; out[3] = 0xFF; out.fill(0xFF, 4); return out; }
  // principal axis by power iteration on the covariance
  const mean = [0, 1, 2].map((k) => solid.reduce((s, p) => s + p[k], 0) / solid.length);
  const cov = [[0, 0, 0], [0, 0, 0], [0, 0, 0]];
  for (const p of solid) for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) cov[i][j] += (p[i] - mean[i]) * (p[j] - mean[j]);
  let axis = [1, 1, 1];
  for (let it = 0; it < 8; it++) {
    const n = [0, 1, 2].map((i) => cov[i][0] * axis[0] + cov[i][1] * axis[1] + cov[i][2] * axis[2]);
    const l = Math.hypot(...n);
    if (l < 1e-9) break;
    axis = n.map((v) => v / l);
  }
  let lo = Infinity, hi = -Infinity;
  for (const p of solid) {
    const t = (p[0] - mean[0]) * axis[0] + (p[1] - mean[1]) * axis[1] + (p[2] - mean[2]) * axis[2];
    lo = Math.min(lo, t); hi = Math.max(hi, t);
  }
  const at = (t) => [0, 1, 2].map((k) => Math.max(0, Math.min(255, mean[k] + axis[k] * t)));
  let ends = [at(hi), at(lo)];
  let best = null;
  const tryEnds = (e0, e1) => {
    let c0 = enc565(...e0), c1 = enc565(...e1);
    if (transparent) { if (c0 > c1) [c0, c1] = [c1, c0]; }
    else if (c0 < c1) [c0, c1] = [c1, c0];
    else if (c0 === c1) {
      // four colours need c0 > c1: nudge one end point, or fall back to three colours
      if (c0 < 0xFFFF) c0++; else c1--;
    }
    const pal = cmprPalette(c0, c1);
    const usable = c0 > c1 ? 4 : 3;
    const idx = [];
    let err = 0;
    for (const p of px) {
      if (p[3] < 128) { idx.push(3); continue; }
      let bi = 0, bd = Infinity;
      for (let i = 0; i < usable; i++) { const d = dist2(p, pal[i]); if (d < bd) { bd = d; bi = i; } }
      idx.push(bi); err += bd;
    }
    if (!best || err < best.err) best = { c0, c1, idx, err, pal };
  };
  tryEnds(...ends);
  // least-squares refinement of the end points for the chosen indices
  for (let it = 0; it < 3; it++) {
    const four = best.c0 > best.c1;
    const wgt = four ? [1, 0, 5 / 8, 3 / 8] : [1, 0, 0.5, 0];
    let aa = 0, ab = 0, bb = 0;
    const ax = [0, 0, 0], bx = [0, 0, 0];
    px.forEach((p, i) => {
      const k = best.idx[i];
      if (p[3] < 128 || (!four && k === 3)) return;
      const a = wgt[k], b = 1 - a;
      aa += a * a; ab += a * b; bb += b * b;
      for (let c = 0; c < 3; c++) { ax[c] += a * p[c]; bx[c] += b * p[c]; }
    });
    const det = aa * bb - ab * ab;
    if (Math.abs(det) < 1e-9) break;
    const e0 = [0, 1, 2].map((c) => Math.max(0, Math.min(255, (ax[c] * bb - bx[c] * ab) / det)));
    const e1 = [0, 1, 2].map((c) => Math.max(0, Math.min(255, (bx[c] * aa - ax[c] * ab) / det)));
    const before = best.err;
    tryEnds(e0, e1);
    if (best.err >= before) break;
  }
  // a single colour: try the exact colour against its neighbours too
  if (solid.length && best.err > 0) tryEnds([mean[0], mean[1], mean[2]], [mean[0], mean[1], mean[2]]);
  out[0] = best.c0 >> 8; out[1] = best.c0 & 255; out[2] = best.c1 >> 8; out[3] = best.c1 & 255;
  for (let y = 0; y < 4; y++) {
    let v = 0;
    for (let x = 0; x < 4; x++) v |= best.idx[y * 4 + x] << (6 - 2 * x);
    out[4 + y] = v;
  }
  return out;
}

// ------------------------------------------------------------------------- registers

export const WRAP = { clamp: 0, repeat: 1, mirror: 2 };
export const FILTER = { near: 0, linear: 1 };

/**
 * BP register values for texture map n (0-3) of a texture.
 *   TX_SETMODE0 (0x80+n): wrap S (0-1), wrap T (2-3), mag filter (4), min filter (5-7)
 *   TX_SETMODE1 (0x84+n): min LOD (0-7), max LOD (8-15), u4.4
 *   TX_SETIMAGE0 (0x88+n): width-1 (0-9), height-1 (10-19), format (20-23)
 *   TX_SETIMAGE1 (0x8C+n): even-LOD TMEM address >> 5 (0-14), cache width (15-17), height (18-20)
 *   TX_SETIMAGE2 (0x90+n): odd-LOD TMEM likewise
 *   TX_SETIMAGE3 (0x94+n): physical address of the texture >> 5 (0-23)
 *   TX_SETTLUT (0x98+n): TLUT TMEM address (from 0x80000) >> 9 (0-9), TLUT format (10-11)
 *   BP_LOADTLUT0 (0x64): physical address of the TLUT >> 5
 *   BP_LOADTLUT1 (0x65): TLUT TMEM address (from 0x80000) >> 9 (0-9), entries / 16 (10-20)
 * The caches follow GX's defaults for map n: 32 KB at n*0x8000 (even) and 0x80000+n*0x8000
 * (odd), and the TLUT at 0xC0000 + n*0x2000.
 */
export function textureRegisters({ fmt, width, height, wrapS = "clamp", wrapT = "clamp", mag = "linear", min = "linear", map = 0, tlutFormat = "RGB5A3", tlutEntries = 0 }) {
  const f = TEX_FORMATS[fmt];
  const tlutTmem = 0xC0000 + map * 0x2000;
  const r = {
    SETMODE0: WRAP[wrapS] | (WRAP[wrapT] << 2) | (FILTER[mag] << 4) | ((min === "linear" ? 4 : 0) << 5),
    SETMODE1: 0,
    SETIMAGE0: (width - 1) | ((height - 1) << 10) | (f.code << 20),
    SETIMAGE1: ((map * 0x8000) >> 5) | (3 << 15) | (3 << 18),
    SETIMAGE2: ((0x80000 + map * 0x8000) >> 5) | (3 << 15) | (3 << 18),
    SETTLUT: f.palette ? ((tlutTmem - 0x80000) >> 9) | (TLUT_FORMATS[tlutFormat] << 10) : 0,
    LOADTLUT1: f.palette ? ((tlutTmem - 0x80000) >> 9) | (Math.ceil(tlutEntries / 16) << 10) : 0,
  };
  return r;
}

// ------------------------------------------------------------------------------ TPL

const TPL_MAGIC = 0x0020AF30;
const TPL_CODES = { 0: "I4", 1: "I8", 2: "IA4", 3: "IA8", 4: "RGB565", 5: "RGB5A3", 6: "RGBA8", 8: "C4", 9: "C8", 14: "CMPR" };

/**
 * Parses a TPL file: [{ fmt, width, height, data, tlut, tlutFormat, wrapS, wrapT }].
 * Header: magic 0x0020AF30, image count, offset of the image table; the table has (image
 * header, palette header) offsets; an image header: height, width (16-bit), format, data
 * offset, wrap S, wrap T, min, mag filter...; a palette header: entries (16-bit), unpacked,
 * pad, format, data offset.
 */
export function parseTpl(bytes) {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (bytes.length < 12 || dv.getUint32(0) !== TPL_MAGIC) throw new Error("not a TPL file");
  const n = dv.getUint32(4), table = dv.getUint32(8);
  const out = [];
  for (let i = 0; i < n; i++) {
    const ih = dv.getUint32(table + i * 8), ph = dv.getUint32(table + i * 8 + 4);
    const height = dv.getUint16(ih), width = dv.getUint16(ih + 2), code = dv.getUint32(ih + 4), at = dv.getUint32(ih + 8);
    const fmt = TPL_CODES[code];
    if (!fmt) throw new Error(`TPL image ${i}: format ${code} is not supported`);
    const img = { fmt, width, height, data: bytes.slice(at, at + textureSize(fmt, width, height)), wrapS: dv.getUint32(ih + 12), wrapT: dv.getUint32(ih + 16) };
    if (ph && TEX_FORMATS[fmt].palette) {
      const count = dv.getUint16(ph), pf = dv.getUint32(ph + 4), pa = dv.getUint32(ph + 8);
      img.tlutFormat = ["IA8", "RGB565", "RGB5A3"][pf] || "RGB5A3";
      img.tlut = bytes.slice(pa, pa + count * 2);
    }
    out.push(img);
  }
  return out;
}

/** Writes a one-image TPL file (as the SDK's tools do: 32-byte aligned data). */
export function makeTpl(tex, fmt, { wrapS = 0, wrapT = 0, min = 1, mag = 1 } = {}) {
  const hasPal = !!tex.tlut;
  const imgHdr = 0x20, palHdr = hasPal ? 0x48 : 0;
  const palData = hasPal ? 0x60 : 0;
  const dataAt = hasPal ? Math.ceil((palData + tex.tlut.length) / 32) * 32 : 0x60;
  const out = new Uint8Array(dataAt + tex.data.length);
  const dv = new DataView(out.buffer);
  dv.setUint32(0, TPL_MAGIC); dv.setUint32(4, 1); dv.setUint32(8, 0x0C);
  dv.setUint32(0x0C, imgHdr); dv.setUint32(0x10, palHdr);
  dv.setUint16(imgHdr, tex.height); dv.setUint16(imgHdr + 2, tex.width);
  dv.setUint32(imgHdr + 4, TEX_FORMATS[fmt].code); dv.setUint32(imgHdr + 8, dataAt);
  dv.setUint32(imgHdr + 12, wrapS); dv.setUint32(imgHdr + 16, wrapT);
  dv.setUint32(imgHdr + 20, min); dv.setUint32(imgHdr + 24, mag);
  if (hasPal) {
    dv.setUint16(palHdr, tex.tlut.length / 2);
    dv.setUint32(palHdr + 4, TLUT_FORMATS[tex.tlutFormat || "RGB5A3"]);
    dv.setUint32(palHdr + 8, palData);
    out.set(tex.tlut, palData);
  }
  out.set(tex.data, dataAt);
  return out;
}
