// IFF (EA IFF 85) reading and writing, ILBM pictures and 8SVX samples. No DOM.
//
// An IFF file is a FORM chunk: "FORM", a big-endian 32-bit length, a 4-character form type
// ("ILBM", "8SVX"…) and then chunks, each an ID, a 32-bit length and the data, padded to an
// even length (the pad byte is not counted in the length).

const tag = (b, o) => String.fromCharCode(b[o], b[o + 1], b[o + 2], b[o + 3]);
const u16 = (b, o) => (b[o] << 8) | b[o + 1];
const s16 = (b, o) => (u16(b, o) << 16) >> 16;
const u32 = (b, o) => ((b[o] << 24) | (b[o + 1] << 16) | (b[o + 2] << 8) | b[o + 3]) >>> 0;

/** Parses a FORM: { type, chunks: [{ id, data }] }. Throws if it is not IFF. */
export function parseIFF(bytes) {
  if (bytes.length < 12 || tag(bytes, 0) !== "FORM") throw new Error("not an IFF file (no FORM header)");
  const len = u32(bytes, 4);
  const end = Math.min(bytes.length, 8 + len);
  const type = tag(bytes, 8);
  const chunks = [];
  let o = 12;
  while (o + 8 <= end) {
    const id = tag(bytes, o), n = u32(bytes, o + 4);
    chunks.push({ id, data: bytes.subarray(o + 8, Math.min(end, o + 8 + n)) });
    o += 8 + n + (n & 1);
  }
  return { type, chunks };
}

/** Builds a FORM from [[id, Uint8Array]]. */
export function writeIFF(type, chunks) {
  let size = 12;
  for (const [, d] of chunks) size += 8 + d.length + (d.length & 1);
  const out = new Uint8Array(size);
  const putTag = (o, s) => { for (let i = 0; i < 4; i++) out[o + i] = s.charCodeAt(i); };
  const put32 = (o, v) => { out[o] = v >>> 24; out[o + 1] = (v >>> 16) & 255; out[o + 2] = (v >>> 8) & 255; out[o + 3] = v & 255; };
  putTag(0, "FORM"); put32(4, size - 8); putTag(8, type);
  let o = 12;
  for (const [id, d] of chunks) {
    putTag(o, id); put32(o + 4, d.length); out.set(d, o + 8);
    o += 8 + d.length + (d.length & 1);
  }
  return out;
}

// ------------------------------------------------------------------------------ ByteRun1
// ILBM compression 1 (the same as Apple's PackBits): a signed control byte n,
//   0..127   copy the next n+1 bytes,
//   -1..-127 repeat the next byte -n+1 times,
//   -128     no operation.
// Each row of each plane is packed on its own, but decoders read it as one stream.

/** Unpacks `size` bytes of ByteRun1 data starting at src[pos]. Returns { out, pos }. */
export function unpackByteRun1(src, size, pos = 0) {
  const out = new Uint8Array(size);
  let o = 0;
  while (o < size && pos < src.length) {
    const n = (src[pos++] << 24) >> 24;
    if (n >= 0) {
      for (let i = 0; i <= n && o < size; i++) out[o++] = src[pos++];
    } else if (n !== -128) {
      const v = src[pos++];
      for (let i = 0; i < 1 - n && o < size; i++) out[o++] = v;
    }
  }
  return { out, pos };
}

/** Packs one row with ByteRun1. Runs of 3 or more equal bytes are replicated. */
export function packByteRun1(row) {
  const out = [];
  let i = 0;
  const n = row.length;
  while (i < n) {
    // length of the run of equal bytes starting at i
    let run = 1;
    while (i + run < n && run < 128 && row[i + run] === row[i]) run++;
    if (run >= 3) {
      out.push((257 - run) & 255, row[i]);   // -(run-1)
      i += run;
      continue;
    }
    // literals until a run of 3 starts (or 128 bytes)
    let j = i;
    while (j < n && j - i < 128) {
      if (j + 2 < n && row[j] === row[j + 1] && row[j] === row[j + 2]) break;
      j++;
    }
    out.push(j - i - 1);
    for (let k = i; k < j; k++) out.push(row[k]);
    i = j;
  }
  return Uint8Array.from(out);
}

// ----------------------------------------------------------------------------------- ILBM
// BMHD (20 bytes): w, h (UWORD), x, y (WORD), nPlanes, masking, compression, pad1 (UBYTE),
//   transparentColor (UWORD), xAspect, yAspect (UBYTE), pageWidth, pageHeight (WORD).
//   masking: 0 none, 1 a mask plane follows each row's planes, 2 transparentColor, 3 lasso.
// CMAP: 3 bytes (R, G, B) per colour. CAMG: the Amiga display mode (a 32-bit ViewModes):
//   $0800 HAM, $0080 EXTRA_HALFBRITE, $8000 HIRES, $0004 LACE.
// BODY: for each row, for each plane, one row of (w+15)/16 words; then the mask row.

export const CAMG = { HAM: 0x800, EHB: 0x80, HIRES: 0x8000, LACE: 0x4 };

/** Bytes in one row of one bitplane: rows are padded to whole 16-bit words. */
export const rowBytesFor = (w) => ((w + 15) >> 4) * 2;

/**
 * Parses an ILBM file. Returns { width, height, depth, masking, compression, transparent,
 * xAspect, yAspect, pageWidth, pageHeight, palette: [[r,g,b]], camg, mode ("normal" | "ehb" |
 * "ham"), indices: Uint8Array (each pixel's plane bits), mask: Uint8Array | null }.
 */
export function parseILBM(bytes) {
  const { type, chunks } = parseIFF(bytes);
  if (type !== "ILBM" && type !== "PBM ") throw new Error(`an IFF ${type.trim()} file, not an ILBM picture`);
  const get = (id) => chunks.find((c) => c.id === id);
  const bmhd = get("BMHD");
  if (!bmhd || bmhd.data.length < 20) throw new Error("ILBM without a BMHD chunk");
  const b = bmhd.data;
  const pic = {
    width: u16(b, 0), height: u16(b, 2), x: s16(b, 4), y: s16(b, 6),
    depth: b[8], masking: b[9], compression: b[10], transparent: u16(b, 12),
    xAspect: b[14], yAspect: b[15], pageWidth: s16(b, 16), pageHeight: s16(b, 18),
    palette: [], camg: 0, mode: "normal", indices: null, mask: null, chunky: type === "PBM ",
  };
  if (pic.depth < 1 || pic.depth > 8) throw new Error(`${pic.depth} bitplanes: only 1 to 8 planes are supported`);
  if (pic.compression > 1) throw new Error(`compression ${pic.compression} is not supported (only none and ByteRun1)`);
  const cmap = get("CMAP");
  if (cmap) {
    for (let i = 0; i + 2 < cmap.data.length; i += 3) pic.palette.push([cmap.data[i], cmap.data[i + 1], cmap.data[i + 2]]);
    // some old programs wrote 4-bit values in the high nibble only ($F0): stretch them
    if (pic.palette.length && pic.palette.every((c) => c.every((v) => (v & 15) === 0))) {
      pic.palette = pic.palette.map((c) => c.map((v) => v | (v >> 4)));
    }
  }
  const camg = get("CAMG");
  if (camg && camg.data.length >= 4) pic.camg = u32(camg.data, 0);
  if (pic.camg & CAMG.HAM) pic.mode = "ham";
  else if (pic.camg & CAMG.EHB) pic.mode = "ehb";
  else if (!camg && pic.depth === 6 && pic.palette.length <= 32) pic.mode = "ehb";   // no CAMG: 6 planes is EHB
  const body = get("BODY");
  if (!body) throw new Error("ILBM without a BODY chunk");
  const w = pic.width, h = pic.height, rb = rowBytesFor(w);
  const n = w * h;
  pic.indices = new Uint8Array(n);
  if (pic.chunky) {
    // PBM (Deluxe Paint PC): one byte per pixel, rows padded to even
    const rowLen = w + (w & 1);
    const data = pic.compression ? unpackByteRun1(body.data, rowLen * h).out : body.data;
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) pic.indices[y * w + x] = data[y * rowLen + x] || 0;
    return pic;
  }
  const planesPerRow = pic.depth + (pic.masking === 1 ? 1 : 0);
  const total = rb * planesPerRow * h;
  const data = pic.compression ? unpackByteRun1(body.data, total).out : body.data;
  if (pic.masking === 1) pic.mask = new Uint8Array(n);
  for (let y = 0; y < h; y++) {
    for (let p = 0; p < planesPerRow; p++) {
      const base = (y * planesPerRow + p) * rb;
      for (let x = 0; x < w; x++) {
        const bit = ((data[base + (x >> 3)] || 0) >> (7 - (x & 7))) & 1;
        if (p < pic.depth) pic.indices[y * w + x] |= bit << p;
        else pic.mask[y * w + x] = bit;
      }
    }
  }
  return pic;
}

/**
 * Writes an ILBM: { width, height, depth, palette, indices, camg = 0, compress = true,
 * transparent = -1 (masking 2 when >= 0), mask = null (a Uint8Array: masking 1), xAspect,
 * yAspect }.
 */
export function writeILBM(pic) {
  const { width: w, height: h, depth } = pic;
  const compress = pic.compress !== false;
  const masking = pic.mask ? 1 : pic.transparent >= 0 ? 2 : 0;
  const hires = (pic.camg || 0) & CAMG.HIRES;
  const bmhd = new Uint8Array(20);
  const p16 = (a, o, v) => { a[o] = (v >> 8) & 255; a[o + 1] = v & 255; };
  p16(bmhd, 0, w); p16(bmhd, 2, h);
  bmhd[8] = depth; bmhd[9] = masking; bmhd[10] = compress ? 1 : 0;
  p16(bmhd, 12, Math.max(0, pic.transparent ?? 0));
  bmhd[14] = pic.xAspect || (hires ? 5 : 10); bmhd[15] = pic.yAspect || 11;
  p16(bmhd, 16, Math.max(w, hires ? 640 : 320)); p16(bmhd, 18, Math.max(h, 256));
  const ncol = Math.min(1 << depth, (pic.camg & CAMG.HAM) ? 1 << (depth - 2) : (pic.camg & CAMG.EHB) ? 32 : 256);
  const cmap = new Uint8Array(ncol * 3);
  for (let i = 0; i < ncol; i++) {
    const c = pic.palette[i] || [0, 0, 0];
    cmap[i * 3] = c[0]; cmap[i * 3 + 1] = c[1]; cmap[i * 3 + 2] = c[2];
  }
  const camg = new Uint8Array(4);
  const cv = (pic.camg || 0) >>> 0;
  camg[0] = cv >>> 24; camg[1] = (cv >>> 16) & 255; camg[2] = (cv >>> 8) & 255; camg[3] = cv & 255;
  const rb = rowBytesFor(w);
  const rows = [];
  const planeRow = (y, get) => {
    const r = new Uint8Array(rb);
    for (let x = 0; x < w; x++) if (get(y * w + x)) r[x >> 3] |= 0x80 >> (x & 7);
    return r;
  };
  for (let y = 0; y < h; y++) {
    for (let p = 0; p < depth; p++) rows.push(planeRow(y, (i) => (pic.indices[i] >> p) & 1));
    if (masking === 1) rows.push(planeRow(y, (i) => pic.mask[i]));
  }
  const parts = rows.map((r) => (compress ? packByteRun1(r) : r));
  const body = new Uint8Array(parts.reduce((s, r) => s + r.length, 0));
  let o = 0;
  for (const r of parts) { body.set(r, o); o += r.length; }
  return writeIFF("ILBM", [["BMHD", bmhd], ["CMAP", cmap], ["CAMG", camg], ["BODY", body]]);
}

// ----------------------------------------------------------------------------------- 8SVX
// VHDR (20 bytes): oneShotHiSamples, repeatHiSamples, samplesPerHiCycle (ULONG),
//   samplesPerSec (UWORD), ctOctave, sCompression (UBYTE: 0 none, 1 Fibonacci delta),
//   volume (Fixed 16.16, $10000 is full volume).
// BODY: signed 8-bit samples, the one-shot part then the repeat part (of the highest octave
//   first when ctOctave > 1). NAME: the sample's name.

const FIB = [-34, -21, -13, -8, -5, -3, -2, -1, 0, 1, 2, 3, 5, 8, 13, 21];

/** Fibonacci-delta decoding: byte 0 is padding, byte 1 the first value, then 2 deltas a byte. */
export function fibDecode(body) {
  if (body.length < 2) return new Int8Array(0);
  const out = new Int8Array((body.length - 2) * 2);
  let x = (body[1] << 24) >> 24;
  for (let i = 0; i < out.length; i++) {
    const d = body[2 + (i >> 1)];
    x = (x + FIB[i & 1 ? d & 15 : d >> 4]) << 24 >> 24;
    out[i] = x;
  }
  return out;
}

/** Fibonacci-delta encoding (lossy), the inverse of fibDecode. */
export function fibEncode(samples) {
  const n = samples.length + (samples.length & 1);
  const out = new Uint8Array(2 + n / 2);
  let x = samples.length ? samples[0] : 0;
  out[1] = x & 255;
  for (let i = 0; i < n; i++) {
    const want = i < samples.length ? samples[i] : x;
    let best = 8, bd = Infinity;
    for (let k = 0; k < 16; k++) {
      const v = x + FIB[k];
      if (v < -128 || v > 127) continue;
      const d = Math.abs(v - want);
      if (d < bd) { bd = d; best = k; }
    }
    x += FIB[best];
    out[2 + (i >> 1)] |= i & 1 ? best : best << 4;
  }
  return out;
}

/** Parses an 8SVX: { name, rate, oneShot, repeat, octaves, compression, volume (0..1), samples: Int8Array }. */
export function parse8SVX(bytes) {
  const { type, chunks } = parseIFF(bytes);
  if (type !== "8SVX") throw new Error(`an IFF ${type.trim()} file, not an 8SVX sample`);
  const get = (id) => chunks.find((c) => c.id === id);
  const vhdr = get("VHDR"), body = get("BODY");
  if (!vhdr || vhdr.data.length < 20) throw new Error("8SVX without a VHDR chunk");
  if (!body) throw new Error("8SVX without a BODY chunk");
  const v = vhdr.data;
  const s = {
    oneShot: u32(v, 0), repeat: u32(v, 4), rate: u16(v, 12) || 8363, octaves: v[14], compression: v[15],
    volume: u32(v, 16) / 0x10000, name: "",
  };
  const name = get("NAME");
  if (name) s.name = String.fromCharCode(...name.data).replace(/\0.*$/s, "");
  if (s.compression === 0) s.samples = new Int8Array(body.data.buffer.slice(body.data.byteOffset, body.data.byteOffset + body.data.length));
  else if (s.compression === 1) s.samples = fibDecode(body.data);
  else throw new Error(`8SVX compression ${s.compression} is not supported`);
  // with several octaves only the first (highest) is kept
  const first = s.oneShot + s.repeat;
  if (s.octaves > 1 && first > 0 && first < s.samples.length) s.samples = s.samples.slice(0, first);
  if (s.oneShot + s.repeat > s.samples.length) { s.oneShot = s.samples.length; s.repeat = 0; }
  return s;
}

/** Writes an 8SVX with one octave: { samples: Int8Array, rate, oneShot, repeat, name, volume, compress }. */
export function write8SVX({ samples, rate, oneShot = samples.length, repeat = 0, name = "", volume = 1, compress = false }) {
  const v = new Uint8Array(20);
  const p32 = (o, x) => { v[o] = x >>> 24; v[o + 1] = (x >>> 16) & 255; v[o + 2] = (x >>> 8) & 255; v[o + 3] = x & 255; };
  p32(0, oneShot); p32(4, repeat); p32(8, repeat ? 32 : 0);
  v[12] = (rate >> 8) & 255; v[13] = rate & 255; v[14] = 1; v[15] = compress ? 1 : 0;
  p32(16, Math.round(volume * 0x10000));
  const body = compress ? fibEncode(samples) : new Uint8Array(samples.buffer, samples.byteOffset, samples.length);
  const chunks = [["VHDR", v]];
  if (name) chunks.push(["NAME", Uint8Array.from(name, (c) => c.charCodeAt(0) & 255)]);
  chunks.push(["BODY", body]);
  return writeIFF("8SVX", chunks);
}
