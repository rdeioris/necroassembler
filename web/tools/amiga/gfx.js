// Amiga bitplane graphics: chunky <-> planar, EHB and HAM6 colour, display register values.
// No DOM.
//
// The OCS/ECS display fetches each bitplane as rows of 16-bit words, leftmost pixel in bit 15.
// A pixel's colour register number has bit n taken from plane n+1 (BPL1 is bit 0).
//   EHB (6 planes, lores, not HAM): values 32..63 show colour (value-32) at half brightness,
//     every 4-bit component shifted right once.
//   HAM6 (6 planes, lores, BPLCON0 HOMOD): planes 5 and 6 are a control code:
//     00 colour register (planes 1-4), 01 previous colour with blue = planes 1-4,
//     10 ... with red, 11 ... with green. Each line starts from COLOR00 in the border.

import { COLOR_FORMATS, colorDistance, medianCut, remap, quantize } from "../image.js";
import { rowBytesFor } from "./iff.js";

const A12 = COLOR_FORMATS.amiga12;
export const snap12 = A12.snap;
export const to12 = A12.encode;
export const from12 = A12.decode;

/** The half-bright version of a colour: each 4-bit component shifted right once. */
export function halfBright(c) {
  const v = to12(c);
  return from12((v >> 1) & 0x777);
}

/** The 64 colours EHB can show from 32 registers. */
export function ehbPalette(base) {
  const b = Array.from({ length: 32 }, (_, i) => base[i] || [0, 0, 0]);
  return [...b, ...b.map(halfBright)];
}

/**
 * Pixel values (plane bits) -> RGBA bytes as the display shows them.
 * mode: "normal" (palette lookup), "ehb", "ham" (HAM6; HAM8 for depth 8).
 */
export function renderPixels(indices, w, h, palette, mode = "normal", depth = 6, transparent = -1) {
  const out = new Uint8ClampedArray(w * h * 4);
  const pal = mode === "ehb" ? ehbPalette(palette) : palette;
  const ham8 = mode === "ham" && depth === 8;
  const cbits = ham8 ? 6 : 4, cshift = ham8 ? 6 : 4, cmask = (1 << cbits) - 1;
  for (let y = 0; y < h; y++) {
    let prev = palette[0] || [0, 0, 0];
    for (let x = 0; x < w; x++) {
      const i = y * w + x, v = indices[i];
      let c;
      if (mode === "ham") {
        const ctl = v >> cshift, d = v & cmask;
        const comp = ham8 ? (d << 2) | (d >> 4) : d * 17;
        if (ctl === 0) c = palette[d] || [0, 0, 0];
        else if (ctl === 1) c = [prev[0], prev[1], comp];
        else if (ctl === 2) c = [comp, prev[1], prev[2]];
        else c = [prev[0], comp, prev[2]];
        prev = c;
      } else c = pal[v] || [0, 0, 0];
      out[i * 4] = c[0]; out[i * 4 + 1] = c[1]; out[i * 4 + 2] = c[2];
      out[i * 4 + 3] = v === transparent && mode === "normal" ? 0 : 255;
    }
  }
  return { width: w, height: h, data: out };
}

/**
 * Pixel values -> bitplane bytes. layout "interleaved": for each row, one row of every plane
 * (BPLxMOD skips the other planes); "planes": all of plane 1, then all of plane 2…
 * Rows are padded to whole words. extraPlanes: more planes appended (e.g. a mask).
 */
export function toBitplanes(indices, w, h, depth, layout = "interleaved", extra = []) {
  const rb = rowBytesFor(w), n = depth + extra.length;
  const out = new Uint8Array(rb * h * n);
  for (let p = 0; p < n; p++) {
    const get = p < depth ? (i) => (indices[i] >> p) & 1 : (i) => extra[p - depth][i];
    for (let y = 0; y < h; y++) {
      const base = layout === "interleaved" ? (y * n + p) * rb : (p * h + y) * rb;
      for (let x = 0; x < w; x++) if (get(y * w + x)) out[base + (x >> 3)] |= 0x80 >> (x & 7);
    }
  }
  return out;
}

/** Bitplane bytes -> pixel values (the inverse of toBitplanes). */
export function fromBitplanes(bytes, w, h, depth, layout = "interleaved") {
  const rb = rowBytesFor(w), out = new Uint8Array(w * h);
  for (let p = 0; p < depth; p++) {
    for (let y = 0; y < h; y++) {
      const base = layout === "interleaved" ? (y * depth + p) * rb : (p * h + y) * rb;
      for (let x = 0; x < w; x++) out[y * w + x] |= ((bytes[base + (x >> 3)] >> (7 - (x & 7))) & 1) << p;
    }
  }
  return out;
}

/**
 * HAM6 encoder: 16 base colours (median cut, snapped to 12 bits) and, for each pixel, the
 * cheapest of a base colour or changing one component of the previous pixel. With
 * lookahead it also tries each choice followed by the best choice for the next pixel.
 */
export function encodeHAM6(img, { base = null, lookahead = true } = {}) {
  const w = img.width, h = img.height;
  const pal = (base || medianCut(img, 16).map(snap12)).slice(0, 16);
  while (pal.length < 16) pal.push([0, 0, 0]);
  const pal4 = pal.map((c) => c.map((v) => Math.round(v / 17)));
  const out = new Uint8Array(w * h);
  const px = (i) => [img.data[i * 4], img.data[i * 4 + 1], img.data[i * 4 + 2]];
  const options = (prev, t) => {
    const t4 = t.map((v) => Math.round(v / 17));
    const list = [];
    for (let k = 0; k < 16; k++) list.push([k, pal4[k]]);
    list.push([0x10 | t4[2], [prev[0], prev[1], t4[2]]]);
    list.push([0x20 | t4[0], [t4[0], prev[1], prev[2]]]);
    list.push([0x30 | t4[1], [prev[0], t4[1], prev[2]]]);
    return list;
  };
  const err = (c4, t) => colorDistance([c4[0] * 17, c4[1] * 17, c4[2] * 17], t);
  const best = (prev, t) => {
    let bv = 0, bc = null, be = Infinity;
    for (const [v, c] of options(prev, t)) { const e = err(c, t); if (e < be) { be = e; bv = v; bc = c; } }
    return [bv, bc, be];
  };
  for (let y = 0; y < h; y++) {
    let prev = pal4[0];   // the border shows COLOR00
    for (let x = 0; x < w; x++) {
      const i = y * w + x, t = px(i);
      let choice;
      if (lookahead && x + 1 < w) {
        const t2 = px(i + 1);
        let be = Infinity;
        for (const [v, c] of options(prev, t)) {
          const e = err(c, t);
          if (e >= be) continue;
          const e2 = e + best(c, t2)[2] * 0.75;
          if (e2 < be) { be = e2; choice = [v, c]; }
        }
      } else choice = best(prev, t);
      out[i] = choice[0];
      prev = choice[1];
    }
  }
  return { indices: out, palette: pal };
}

/**
 * Converts an RGBA image for the Amiga.
 *   mode "normal": `colors` (2..32) colours, depth = bits needed; "ehb": 32 + 32 half-bright
 *   (6 planes); "ham": HAM6 (6 planes).
 * opts: dither, transparent (pixels with alpha < 128 become colour 0, normal mode only).
 * Returns { indices, palette (the registers: 2^depth, 32 for EHB, 16 for HAM), depth, mode }.
 */
export function convertImage(img, { mode = "normal", colors = 16, dither = "none", transparent = false } = {}) {
  if (mode === "ham") {
    const r = encodeHAM6(img);
    return { ...r, depth: 6, mode };
  }
  if (mode === "ehb") {
    // base colours from a 32-colour median cut; the image is then mapped to all 64
    const base = medianCut(img, 32).map(snap12);
    while (base.length < 32) base.push([0, 0, 0]);
    const indices = remap(img, ehbPalette(base), { dither });
    return { indices, palette: base, depth: 6, mode };
  }
  colors = Math.max(2, Math.min(32, colors | 0));
  const depth = Math.max(1, Math.ceil(Math.log2(colors)));
  const q = quantize(img, colors, { snap: snap12, dither, transparentIndex: transparent ? 0 : -1 });
  const palette = q.palette.slice();
  while (palette.length < 1 << depth) palette.push([0, 0, 0]);
  return { indices: q.indices, palette, depth, mode };
}

/**
 * Display register values for a picture shown from its top-left corner at the standard
 * window ($2C81, 320 lores / 640 hires pixels wide).
 *   BPLCON0: bit 15 HIRES, 14-12 BPU (planes), 11 HOMOD (HAM), 9 COLOR (always set on
 *   OCS for colour composite output), 2 LACE. EHB is 6 planes without HOMOD.
 *   BPLxMOD: bytes added to each plane's pointer at the end of a displayed line.
 *   DDFSTRT/DDFSTOP: lores $38 + 8*(words-1); hires $3C + 4*(words-2).
 */
export function displaySetup({ width, height, depth, mode = "normal", hires = false, lace = false, layout = "interleaved", ntsc = false }) {
  const rb = rowBytesFor(width);
  const screenWords = hires ? 40 : 20;
  const fetchWords = Math.max(hires ? 2 : 1, Math.min(rb / 2, screenWords));
  const fetchBytes = fetchWords * 2;
  const stride = layout === "interleaved" ? rb * depth : rb;   // bytes from one row of a plane to the next
  let mod = stride - fetchBytes;
  if (lace) mod += stride;   // each field shows every other row
  const bplcon0 = (hires ? 0x8000 : 0) | ((depth & 7) << 12) | (mode === "ham" ? 0x800 : 0) | 0x200 | (lace ? 4 : 0);
  const ddfstrt = hires ? 0x3C : 0x38;
  const ddfstop = hires ? ddfstrt + 4 * (fetchWords - 2) : ddfstrt + 8 * (fetchWords - 1);
  const lines = Math.min(lace ? Math.ceil(height / 2) : height, ntsc ? 200 : 256);
  const loresW = (fetchWords * 16) / (hires ? 2 : 1);
  const diwstrt = 0x2C81;
  const diwstop = (((0x2C + lines) & 0xFF) << 8) | ((0x81 + loresW) & 0xFF);
  const planeStep = layout === "interleaved" ? rb : rb * height;
  const warnings = [];
  if (depth > 6) warnings.push(`${depth} planes needs AGA: OCS/ECS show at most 6`);
  if (hires && depth > 4) warnings.push("OCS/ECS hires shows at most 4 planes (16 colours)");
  if ((mode === "ham" || mode === "ehb") && hires) warnings.push(`${mode.toUpperCase()} is lores only on OCS/ECS`);
  if ((mode === "ham" || mode === "ehb") && depth !== 6) warnings.push(`${mode.toUpperCase()} needs 6 planes`);
  if (mod < -32768 || mod > 32767) warnings.push("the modulo does not fit in 16 bits");
  if (rb / 2 > screenWords) warnings.push(`the picture is wider than the screen: ${fetchWords * 16} pixels of each row are shown`);
  return { rowBytes: rb, fetchWords, mod, bplcon0, ddfstrt, ddfstop, diwstrt, diwstop, planeStep, lines, warnings, size: rb * height * depth };
}

/** Planes needed for n colours. */
export const planeCount = (n) => Math.max(1, Math.ceil(Math.log2(Math.max(2, n))));
