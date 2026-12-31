// Images: loading, colour reduction to a palette, and every console's colour formats.
// Images are { width, height, data } with RGBA bytes, like ImageData (and usable under node).

/** Loads an image File (PNG, GIF, BMP, JPEG…) into RGBA. Browser only. */
export async function loadImage(file) {
  const bmp = await createImageBitmap(file);
  const c = new OffscreenCanvas(bmp.width, bmp.height);
  const g = c.getContext("2d");
  g.drawImage(bmp, 0, 0);
  return g.getImageData(0, 0, bmp.width, bmp.height);
}

export function blankImage(width, height) {
  return { width, height, data: new Uint8ClampedArray(width * height * 4) };
}

/** Crops or pads to w x h (padding with transparent black). */
export function fitImage(img, w, h) {
  const out = blankImage(w, h);
  for (let y = 0; y < Math.min(h, img.height); y++) {
    for (let x = 0; x < Math.min(w, img.width); x++) {
      const s = (y * img.width + x) * 4, d = (y * w + x) * 4;
      for (let k = 0; k < 4; k++) out.data[d + k] = img.data[s + k];
    }
  }
  return out;
}

/** Nearest-neighbour resize. */
export function scaleImage(img, w, h) {
  const out = blankImage(w, h);
  for (let y = 0; y < h; y++) {
    const sy = Math.min(img.height - 1, Math.floor(y * img.height / h));
    for (let x = 0; x < w; x++) {
      const sx = Math.min(img.width - 1, Math.floor(x * img.width / w));
      const s = (sy * img.width + sx) * 4, d = (y * w + x) * 4;
      for (let k = 0; k < 4; k++) out.data[d + k] = img.data[s + k];
    }
  }
  return out;
}

// weighted squared distance: close to how different two colours look, and cheap
export function colorDistance(a, b) {
  const rm = (a[0] + b[0]) / 2;
  const dr = a[0] - b[0], dg = a[1] - b[1], db = a[2] - b[2];
  return (2 + rm / 256) * dr * dr + 4 * dg * dg + (2 + (255 - rm) / 256) * db * db;
}

export function nearest(palette, c, from = 0, to = palette.length) {
  let best = from, bd = Infinity;
  for (let i = from; i < to; i++) {
    const d = colorDistance(palette[i], c);
    if (d < bd) { bd = d; best = i; }
  }
  return best;
}

/** The distinct colours of an image (ignoring transparent pixels), up to `limit`. */
export function uniqueColors(img, limit = 1 << 24) {
  const seen = new Map();
  for (let i = 0; i < img.width * img.height; i++) {
    if (img.data[i * 4 + 3] < 128) continue;
    const k = (img.data[i * 4] << 16) | (img.data[i * 4 + 1] << 8) | img.data[i * 4 + 2];
    if (!seen.has(k)) { seen.set(k, [img.data[i * 4], img.data[i * 4 + 1], img.data[i * 4 + 2]]); if (seen.size > limit) break; }
  }
  return [...seen.values()];
}

/** Median cut: an n-colour palette for a list of colours (or an image). */
export function medianCut(colorsOrImage, n) {
  let px = Array.isArray(colorsOrImage) ? colorsOrImage : [];
  if (!Array.isArray(colorsOrImage)) {
    const img = colorsOrImage;
    const step = Math.max(1, Math.floor(img.width * img.height / 65536));
    for (let i = 0; i < img.width * img.height; i += step) {
      if (img.data[i * 4 + 3] >= 128) px.push([img.data[i * 4], img.data[i * 4 + 1], img.data[i * 4 + 2]]);
    }
  }
  if (!px.length) return [[0, 0, 0]];
  const uniq = new Map(px.map((c) => [(c[0] << 16) | (c[1] << 8) | c[2], c]));
  if (uniq.size <= n) return [...uniq.values()];
  let boxes = [px];
  while (boxes.length < n) {
    let bi = -1, br = -1, bc = 0;
    boxes.forEach((b, i) => {
      if (b.length < 2) return;
      for (let c = 0; c < 3; c++) {
        let lo = 255, hi = 0;
        for (const p of b) { if (p[c] < lo) lo = p[c]; if (p[c] > hi) hi = p[c]; }
        const r = (hi - lo) * (c === 1 ? 1.2 : 1) * Math.sqrt(b.length);
        if (r > br) { br = r; bi = i; bc = c; }
      }
    });
    if (bi < 0 || br <= 0) break;
    const b = boxes[bi].slice().sort((p, q) => p[bc] - q[bc]);
    const mid = b.length >> 1;
    boxes.splice(bi, 1, b.slice(0, mid), b.slice(mid));
  }
  return boxes.map((b) => {
    const s = [0, 0, 0];
    for (const p of b) { s[0] += p[0]; s[1] += p[1]; s[2] += p[2]; }
    return s.map((v) => Math.round(v / b.length));
  });
}

/**
 * Maps an image to palette indices.
 * opts: dither ("none" | "floyd" | "ordered"), transparentIndex (for alpha < 128, or -1),
 * range [from, to) of usable palette entries.
 */
export function remap(img, palette, { dither = "none", transparentIndex = -1, from = 0, to = palette.length } = {}) {
  const w = img.width, h = img.height;
  const out = new Uint8Array(w * h);
  const err = dither === "floyd" ? new Float32Array(w * h * 3) : null;
  const bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = y * w + x;
      if (img.data[i * 4 + 3] < 128 && transparentIndex >= 0) { out[i] = transparentIndex; continue; }
      let c = [img.data[i * 4], img.data[i * 4 + 1], img.data[i * 4 + 2]];
      if (err) c = c.map((v, k) => Math.max(0, Math.min(255, v + err[i * 3 + k])));
      if (dither === "ordered") { const t = (bayer[(y & 3) * 4 + (x & 3)] / 16 - 0.5) * 48; c = c.map((v) => Math.max(0, Math.min(255, v + t))); }
      const p = nearest(palette, c, from, to);
      out[i] = p;
      if (err) {
        const e = c.map((v, k) => v - palette[p][k]);
        const spread = (dx, dy, f) => {
          const xx = x + dx, yy = y + dy;
          if (xx < 0 || xx >= w || yy >= h) return;
          const j = (yy * w + xx) * 3;
          for (let k = 0; k < 3; k++) err[j + k] += e[k] * f;
        };
        spread(1, 0, 7 / 16); spread(-1, 1, 3 / 16); spread(0, 1, 5 / 16); spread(1, 1, 1 / 16);
      }
    }
  }
  return out;
}

/** Image -> { indices, palette } with at most n colours, snapping colours with `snap` first. */
export function quantize(img, n, { snap = (c) => c, dither = "none", transparentIndex = -1 } = {}) {
  const reserve = transparentIndex >= 0 ? 1 : 0;
  const pal = medianCut(img, n - reserve).map(snap);
  const palette = reserve ? [[0, 0, 0], ...pal] : pal;
  const from = reserve ? 1 : 0;
  return { indices: remap(img, palette, { dither, transparentIndex, from }), palette };
}

// ------------------------------------------------------------------------ colour formats
// Each: encode([r,g,b]) -> the console's value, decode(value) -> [r,g,b], snap(c) = decode(encode(c)).

const x5 = (v) => Math.round(v * 31 / 255), e5 = (v) => (v << 3) | (v >> 2);
const x4 = (v) => Math.round(v * 15 / 255), e4 = (v) => v * 17;
const x3 = (v) => Math.round(v * 7 / 255), e3 = (v) => Math.round(v * 255 / 7);
const x2 = (v) => Math.round(v * 3 / 255), e2 = (v) => v * 85;
const x6 = (v) => Math.round(v * 63 / 255), e6 = (v) => (v << 2) | (v >> 4);

export const COLOR_FORMATS = {
  // SNES CGRAM, GBA, PlayStation, Saturn, Game Boy Color: 0BBBBBGGGGGRRRRR
  bgr555: { bits: 16, encode: ([r, g, b]) => (x5(b) << 10) | (x5(g) << 5) | x5(r), decode: (v) => [e5(v & 31), e5((v >> 5) & 31), e5((v >> 10) & 31)] },
  // Mega Drive CRAM: 0000BBB0GGG0RRR0
  gen9: { bits: 16, encode: ([r, g, b]) => (x3(b) << 9) | (x3(g) << 5) | (x3(r) << 1), decode: (v) => [e3((v >> 1) & 7), e3((v >> 5) & 7), e3((v >> 9) & 7)] },
  // Amiga OCS colour registers: 0000RRRRGGGGBBBB
  amiga12: { bits: 16, encode: ([r, g, b]) => (x4(r) << 8) | (x4(g) << 4) | x4(b), decode: (v) => [e4((v >> 8) & 15), e4((v >> 4) & 15), e4(v & 15)] },
  // Master System: 00BBGGRR
  sms6: { bits: 8, encode: ([r, g, b]) => (x2(b) << 4) | (x2(g) << 2) | x2(r), decode: (v) => [e2(v & 3), e2((v >> 2) & 3), e2((v >> 4) & 3)] },
  // Game Gear: 0000BBBBGGGGRRRR
  gg12: { bits: 16, encode: ([r, g, b]) => (x4(b) << 8) | (x4(g) << 4) | x4(r), decode: (v) => [e4(v & 15), e4((v >> 4) & 15), e4((v >> 8) & 15)] },
  // VGA DAC: three 6-bit values, packed here as 0x00RRGGBB with 0..63 each
  vga18: { bits: 24, encode: ([r, g, b]) => (x6(r) << 16) | (x6(g) << 8) | x6(b), decode: (v) => [e6((v >> 16) & 63), e6((v >> 8) & 63), e6(v & 63)] },
  // GameCube textures and palettes
  rgb565: { bits: 16, encode: ([r, g, b]) => (x5(r) << 11) | (Math.round(g * 63 / 255) << 5) | x5(b), decode: (v) => [e5(v >> 11), e6((v >> 5) & 63), e5(v & 31)] },
  rgb5a3: { bits: 16, encode: ([r, g, b]) => 0x8000 | (x5(r) << 10) | (x5(g) << 5) | x5(b), decode: (v) => [e5((v >> 10) & 31), e5((v >> 5) & 31), e5(v & 31)] },
  // Neo Geo: a dark bit all three share, then each one's lowest bit (red, green, blue), then 4 bits each. The
  // dark bit is worth half a step of the 5 bits; 0 is the brighter
  neogeo16: {
    bits: 16,
    encode(c) {
      const near = (dark) => { // the nearest value with this dark bit
        const p = c.map((v) => Math.max(0, Math.min(31, Math.round((v * 63 / 255 - (1 - dark)) / 2))));
        return { p, err: p.reduce((e, v, i) => e + ((v * 2 + 1 - dark) * 255 / 63 - c[i]) ** 2, 0) };
      };
      const a = near(0), b = near(1), dark = b.err < a.err ? 1 : 0, [r, g, bl] = (dark ? b : a).p;
      return ((dark << 15) | ((r & 1) << 14) | ((g & 1) << 13) | ((bl & 1) << 12) | ((r >> 1) << 8) | ((g >> 1) << 4) | (bl >> 1)) >>> 0;
    },
    decode(v) {
      const part = (high, low) => Math.floor(((((v >> high) & 15) << 2) | (((v >> low) & 1) << 1) | (~(v >> 15) & 1)) * 255 / 63);
      return [part(8, 14), part(4, 13), part(0, 12)];
    },
  },
  // 24-bit
  rgb888: { bits: 24, encode: ([r, g, b]) => (r << 16) | (g << 8) | b, decode: (v) => [(v >> 16) & 255, (v >> 8) & 255, v & 255] },
};
for (const f of Object.values(COLOR_FORMATS)) f.snap = (c) => f.decode(f.encode(c));

/** The 64 colours of the NES PPU (an RGB rendering of the 2C02's output). */
export const NES_PALETTE = [
  [84, 84, 84], [0, 30, 116], [8, 16, 144], [48, 0, 136], [68, 0, 100], [92, 0, 48], [84, 4, 0], [60, 24, 0],
  [32, 42, 0], [8, 58, 0], [0, 64, 0], [0, 60, 0], [0, 50, 60], [0, 0, 0], [0, 0, 0], [0, 0, 0],
  [152, 150, 152], [8, 76, 196], [48, 50, 236], [92, 30, 228], [136, 20, 176], [160, 20, 100], [152, 34, 32], [120, 60, 0],
  [84, 90, 0], [40, 114, 0], [8, 124, 0], [0, 118, 40], [0, 102, 120], [0, 0, 0], [0, 0, 0], [0, 0, 0],
  [236, 238, 236], [76, 154, 236], [120, 124, 236], [176, 98, 236], [228, 84, 236], [236, 88, 180], [236, 106, 100], [212, 136, 32],
  [160, 170, 0], [116, 196, 0], [76, 208, 32], [56, 204, 108], [56, 180, 204], [60, 60, 60], [0, 0, 0], [0, 0, 0],
  [236, 238, 236], [168, 204, 236], [188, 188, 236], [212, 178, 236], [236, 174, 236], [236, 174, 212], [236, 180, 176], [228, 196, 144],
  [204, 210, 120], [180, 222, 120], [168, 226, 144], [152, 226, 180], [160, 214, 228], [160, 162, 160], [0, 0, 0], [0, 0, 0],
];

/** The four shades of the original Game Boy, lightest first. */
export const GB_SHADES = [[224, 248, 208], [136, 192, 112], [52, 104, 86], [8, 24, 32]];

/** Brightness 0..255 of a colour. */
export const luma = ([r, g, b]) => 0.299 * r + 0.587 * g + 0.114 * b;
