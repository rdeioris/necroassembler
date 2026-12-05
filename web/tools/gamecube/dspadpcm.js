// Nintendo DSP ADPCM, the GameCube / Wii DSP's sample format, and the .dsp file header.
// No DOM: tested under node.
//
// A frame is 8 bytes for 14 samples: a header byte (predictor index in bits 4-6, scale
// exponent in bits 0-3) then 14 signed 4-bit samples, high nibble first. Decoding one sample:
//   s = clamp16((((nibble << scale) << 11) + 1024 + c1 * hist1 + c2 * hist2) >> 11)
// with (c1, c2) the predictor's coefficient pair (s4.11 fixed point) and hist1/hist2 the last
// two decoded samples. The 8 coefficient pairs are worked out from the sound itself, as
// Nintendo's DSPADPCM encoder does: a second-order linear predictor for every frame, then
// vector quantization of those predictors down to 8 (this is a port of that algorithm as
// published in the open-source DSPADPCM re-implementations).
//
// Addresses in the header are nibble addresses: frame * 16 + 2 + sample-in-frame (the frame
// header takes the first two nibbles).

const FRAME = 14;

/** Nibble address of sample s. */
export const sampleToNibble = (s) => Math.floor(s / FRAME) * 16 + 2 + (s % FRAME);

// --------------------------------------------------------------------- coefficient fit

function innerProductMerge(out, buf, o) {
  for (let i = 0; i <= 2; i++) {
    out[i] = 0;
    for (let x = 0; x < 14; x++) out[i] -= buf[o + x - i] * buf[o + x];
  }
}

function outerProductMerge(mtx, buf, o) {
  for (let x = 1; x <= 2; x++)
    for (let y = 1; y <= 2; y++) {
      mtx[x][y] = 0;
      for (let z = 0; z < 14; z++) mtx[x][y] += buf[o + z - x] * buf[o + z - y];
    }
}

function analyzeRanges(mtx, idx) {
  const recips = [0, 0, 0];
  for (let x = 1; x <= 2; x++) {
    const val = Math.max(Math.abs(mtx[x][1]), Math.abs(mtx[x][2]));
    if (val < Number.EPSILON) return true;
    recips[x] = 1 / val;
  }
  let maxIndex = 0;
  for (let i = 1; i <= 2; i++) {
    for (let x = 1; x < i; x++) {
      let tmp = mtx[x][i];
      for (let y = 1; y < x; y++) tmp -= mtx[x][y] * mtx[y][i];
      mtx[x][i] = tmp;
    }
    let val = 0;
    for (let x = i; x <= 2; x++) {
      let tmp = mtx[x][i];
      for (let y = 1; y < i; y++) tmp -= mtx[x][y] * mtx[y][i];
      mtx[x][i] = tmp;
      tmp = Math.abs(tmp) * recips[x];
      if (tmp >= val) { val = tmp; maxIndex = x; }
    }
    if (maxIndex !== i) {
      for (let y = 1; y <= 2; y++) { const t = mtx[maxIndex][y]; mtx[maxIndex][y] = mtx[i][y]; mtx[i][y] = t; }
      recips[maxIndex] = recips[i];
    }
    idx[i] = maxIndex;
    if (mtx[i][i] === 0) return true;
    if (i !== 2) {
      const t = 1 / mtx[i][i];
      for (let x = i + 1; x <= 2; x++) mtx[x][i] *= t;
    }
  }
  let mn = 1e10, mx = 0;
  for (let i = 1; i <= 2; i++) { const t = Math.abs(mtx[i][i]); mn = Math.min(mn, t); mx = Math.max(mx, t); }
  return mn / mx < 1e-10;
}

function bidirectionalFilter(mtx, idx, v) {
  for (let i = 1, x = 0; i <= 2; i++) {
    const index = idx[i];
    let tmp = v[index];
    v[index] = v[i];
    if (x !== 0) for (let y = x; y <= i - 1; y++) tmp -= v[y] * mtx[i][y];
    else if (tmp !== 0) x = i;
    v[i] = tmp;
  }
  for (let i = 2; i > 0; i--) {
    let tmp = v[i];
    for (let y = i + 1; y <= 2; y++) tmp -= v[y] * mtx[i][y];
    v[i] = tmp / mtx[i][i];
  }
  v[0] = 1;
}

function quadraticMerge(v) {
  const v2 = v[2], tmp = 1 - v2 * v2;
  if (tmp === 0) return true;
  const v0 = (v[0] - v2 * v2) / tmp, v1 = (v[1] - v[1] * v2) / tmp;
  v[0] = v0; v[1] = v1;
  return Math.abs(v1) > 1;
}

function finishRecord(inp, out) {
  for (let z = 1; z <= 2; z++) {
    if (inp[z] >= 1) inp[z] = 0.9999999999;
    else if (inp[z] <= -1) inp[z] = -0.9999999999;
  }
  out[0] = 1; out[1] = inp[2] * inp[1] + inp[1]; out[2] = inp[2];
}

function matrixFilter(src, dst) {
  const mtx = [[0, 0, 0], [0, 0, 0], [0, 0, 0]];
  mtx[2][0] = 1;
  for (let i = 1; i <= 2; i++) mtx[2][i] = -src[i];
  for (let i = 2; i > 0; i--) {
    const val = 1 - mtx[i][i] * mtx[i][i];
    for (let y = 1; y <= i; y++) mtx[i - 1][y] = (mtx[i][i] * mtx[i][y] + mtx[i][y]) / val;
  }
  dst[0] = 1;
  for (let i = 1; i <= 2; i++) {
    dst[i] = 0;
    for (let y = 1; y <= i; y++) dst[i] += mtx[i][y] * dst[i - y];
  }
}

function mergeFinishRecord(src, dst) {
  const tmp = [0, 0, 0];
  let val = src[0];
  dst[0] = 1;
  for (let i = 1; i <= 2; i++) {
    let v2 = 0;
    for (let y = 1; y < i; y++) v2 += dst[y] * src[i - y];
    dst[i] = val > 0 ? -(v2 + src[i]) / val : 0;
    tmp[i] = dst[i];
    for (let y = 1; y < i; y++) dst[y] += dst[i] * dst[i - y];
    val *= 1 - dst[i] * dst[i];
  }
  finishRecord(tmp, dst);
}

function contrastVectors(s1, s2) {
  const val = (s2[2] * s2[1] - s2[1]) / (1 - s2[2] * s2[2]);
  const val1 = s1[0] * s1[0] + s1[1] * s1[1] + s1[2] * s1[2];
  const val2 = s1[0] * s1[1] + s1[1] * s1[2];
  const val3 = s1[0] * s1[2];
  return val1 + 2 * val * val2 + 2 * (-s2[1] * val - s2[2]) * val3;
}

function filterRecords(best, exp, records) {
  const buf2 = [0, 0, 0];
  for (let pass = 0; pass < 2; pass++) {
    const counts = new Array(exp).fill(0), sums = Array.from({ length: exp }, () => [0, 0, 0]);
    for (const r of records) {
      let index = 0, value = 1e30;
      for (let i = 0; i < exp; i++) { const t = contrastVectors(best[i], r); if (t < value) { value = t; index = i; } }
      counts[index]++;
      matrixFilter(r, buf2);
      for (let i = 0; i <= 2; i++) sums[index][i] += buf2[i];
    }
    for (let i = 0; i < exp; i++) if (counts[i] > 0) for (let y = 0; y <= 2; y++) sums[i][y] /= counts[i];
    for (let i = 0; i < exp; i++) mergeFinishRecord(sums[i], best[i]);
  }
}

/** The 8 predictor coefficient pairs for 16-bit samples (Int16Array): [[c1, c2] x 8]. */
export function correlateCoefs(pcm) {
  const records = [];
  const hist = new Float64Array(28); // the previous frame, then the current one
  const v1 = [0, 0, 0], mtx = [[0, 0, 0], [0, 0, 0], [0, 0, 0]], idx = [0, 0, 0];
  for (let i = 0; i < pcm.length; i += 14) {
    for (let z = 0; z < 14; z++) hist[z] = hist[14 + z];
    for (let z = 0; z < 14; z++) hist[14 + z] = pcm[i + z] || 0;
    innerProductMerge(v1, hist, 14);
    if (Math.abs(v1[0]) > 10) {
      outerProductMerge(mtx, hist, 14);
      if (!analyzeRanges(mtx, idx)) {
        bidirectionalFilter(mtx, idx, v1);
        if (!quadraticMerge(v1)) { const r = [0, 0, 0]; finishRecord(v1, r); records.push(r); }
      }
    }
  }
  const best = Array.from({ length: 8 }, () => [0, 0, 0]);
  const acc = [1, 0, 0];
  for (const r of records) { matrixFilter(r, best[0]); for (let y = 1; y <= 2; y++) acc[y] += best[0][y]; }
  for (let y = 1; y <= 2; y++) acc[y] /= records.length || 1;
  mergeFinishRecord(acc, best[0]);
  let exp = 1;
  for (let w = 0; w < 3;) {
    const v2 = [0, -1, 0];
    for (let i = 0; i < exp; i++) for (let y = 0; y <= 2; y++) best[exp + i][y] = 0.01 * v2[y] + best[i][y];
    w++;
    exp = 1 << w;
    filterRecords(best, exp, records);
  }
  const clamp = (d) => Math.max(-32768, Math.min(32767, Math.round(d)));
  return best.map((b) => [clamp(-b[1] * 2048), clamp(-b[2] * 2048)]);
}

// ------------------------------------------------------------------------- frames

const c16 = (v) => (v > 32767 ? 32767 : v < -32768 ? -32768 : v);

// Encodes one frame. hist: [hist2, hist1] (updated with the decoded samples). Returns 8 bytes.
function encodeFrame(samples, count, hist, coefs) {
  const pcm = [hist[0], hist[1], ...samples];
  while (pcm.length < 16) pcm.push(0);
  let bestIndex = 0, bestDist = Infinity, best = null;
  for (let i = 0; i < 8; i++) {
    const [k1, k2] = coefs[i];
    const ins = new Array(16).fill(0), outs = new Array(14).fill(0);
    ins[0] = pcm[0]; ins[1] = pcm[1];
    let distance = 0;
    for (let s = 0; s < count; s++) {
      const v1 = Math.trunc((pcm[s] * k2 + pcm[s + 1] * k1) / 2048);
      ins[s + 2] = v1;
      const v3 = c16(pcm[s + 2] - v1);
      if (Math.abs(v3) > Math.abs(distance)) distance = v3;
    }
    let scale = 0;
    for (; scale <= 12 && (distance > 7 || distance < -8); scale++) distance = Math.trunc(distance / 2);
    scale = scale <= 1 ? -1 : scale - 2;
    let dist, index;
    do {
      scale++;
      dist = 0; index = 0;
      for (let s = 0; s < count; s++) {
        const v1 = ins[s] * k2 + ins[s + 1] * k1;
        const v2 = pcm[s + 2] * 2048 - v1;
        let v3 = v2 > 0 ? Math.trunc(v2 / (1 << scale) / 2048 + 0.4999999) : Math.trunc(v2 / (1 << scale) / 2048 - 0.4999999);
        if (v3 < -8) { if (index < -8 - v3) index = -8 - v3; v3 = -8; }
        else if (v3 > 7) { if (index < v3 - 7) index = v3 - 7; v3 = 7; }
        outs[s] = v3;
        const d = c16(Math.floor((v1 + v3 * (1 << scale) * 2048 + 1024) / 2048));
        ins[s + 2] = d;
        dist += (pcm[s + 2] - d) ** 2;
      }
      for (let x = index + 8; x > 256; x >>= 1) if (++scale >= 12) scale = 11;
    } while (scale < 12 && index > 1);
    if (dist < bestDist) { bestDist = dist; bestIndex = i; best = { scale, outs, ins }; }
  }
  const out = new Uint8Array(8);
  out[0] = (bestIndex << 4) | (best.scale & 15);
  for (let y = 0; y < 7; y++) out[y + 1] = ((best.outs[y * 2] & 15) << 4) | (best.outs[y * 2 + 1] & 15);
  // the decoder's history must follow the decoded samples exactly: decode the frame back
  const dec = decodeFrame(out, hist[1], hist[0], coefs);
  hist[1] = dec[count - 1]; hist[0] = count > 1 ? dec[count - 2] : hist[1];
  return { bytes: out, decoded: dec.slice(0, count) };
}

/** Decodes an 8-byte frame (14 samples) from the history. */
export function decodeFrame(b, hist1, hist2, coefs) {
  const ps = b[0], [k1, k2] = coefs[(ps >> 4) & 7], scale = ps & 15;
  const out = new Int16Array(14);
  for (let i = 0; i < 14; i++) {
    let n = (b[1 + (i >> 1)] >> (i & 1 ? 0 : 4)) & 15;
    if (n >= 8) n -= 16;
    const s = c16(Math.floor((((n << scale) << 11) + 1024 + k1 * hist1 + k2 * hist2) / 2048));
    out[i] = s; hist2 = hist1; hist1 = s;
  }
  return out;
}

/**
 * Encodes 16-bit PCM (Int16Array) to DSP ADPCM.
 * Returns { coefs, data (Uint8Array, whole frames), decoded (Int16Array), frames, ps,
 * loopPs, loopHist1, loopHist2 }. loopStart (a sample) gives the loop context.
 */
export function encodeAdpcm(pcm, { loopStart = 0 } = {}) {
  const coefs = correlateCoefs(pcm);
  const frames = Math.ceil(pcm.length / FRAME);
  const data = new Uint8Array(frames * 8);
  const decoded = new Int16Array(pcm.length);
  const hist = [0, 0];
  for (let f = 0; f < frames; f++) {
    const n = Math.min(FRAME, pcm.length - f * FRAME);
    const { bytes, decoded: d } = encodeFrame(Array.from(pcm.subarray(f * FRAME, f * FRAME + n)), n, hist, coefs);
    data.set(bytes, f * 8);
    decoded.set(d, f * FRAME);
  }
  const lf = Math.floor(loopStart / FRAME);
  return {
    coefs, data, decoded, frames,
    ps: data[0] || 0,
    loopPs: data[lf * 8] || 0,
    loopHist1: loopStart > 0 ? decoded[loopStart - 1] : 0,
    loopHist2: loopStart > 1 ? decoded[loopStart - 2] : 0,
  };
}

/** Decodes a whole ADPCM stream of `samples` samples. */
export function decodeAdpcm(data, coefs, samples, hist1 = 0, hist2 = 0) {
  const out = new Int16Array(samples);
  for (let f = 0; f * FRAME < samples; f++) {
    const d = decodeFrame(data.subarray(f * 8, f * 8 + 8), hist1, hist2, coefs);
    const n = Math.min(FRAME, samples - f * FRAME);
    out.set(d.subarray(0, n), f * FRAME);
    hist1 = d[13]; hist2 = d[12];
  }
  return out;
}

/**
 * The 96-byte header of a .dsp file (all big-endian):
 *   0x00 u32 samples            0x04 u32 nibbles (header nibbles included)
 *   0x08 u32 sample rate        0x0C u16 loop flag     0x0E u16 format (0: ADPCM)
 *   0x10 u32 loop start (nibble address)   0x14 u32 loop end (nibble address, inclusive)
 *   0x18 u32 current address (2: the first sample)
 *   0x1C s16 x 16 coefficients (c1, c2 for each predictor)
 *   0x3C u16 gain (0)           0x3E u16 predictor/scale of the first frame
 *   0x40 s16 hist1, 0x42 s16 hist2 (0: the start)
 *   0x44 u16 loop predictor/scale, 0x46 s16 loop hist1, 0x48 s16 loop hist2
 *   0x4A..0x5F padding
 */
export function dspHeader({ samples, rate, loop = false, loopStart = 0, loopEnd = samples - 1, enc }) {
  const h = new Uint8Array(96), dv = new DataView(h.buffer);
  dv.setUint32(0x00, samples);
  dv.setUint32(0x04, sampleToNibble(samples - 1) + 1);
  dv.setUint32(0x08, rate);
  dv.setUint16(0x0C, loop ? 1 : 0);
  dv.setUint16(0x0E, 0);
  dv.setUint32(0x10, loop ? sampleToNibble(loopStart) : 2);
  dv.setUint32(0x14, loop ? sampleToNibble(loopEnd) : sampleToNibble(samples - 1));
  dv.setUint32(0x18, 2);
  enc.coefs.forEach(([a, b], i) => { dv.setInt16(0x1C + i * 4, a); dv.setInt16(0x1E + i * 4, b); });
  dv.setUint16(0x3C, 0);
  dv.setUint16(0x3E, enc.ps);
  dv.setUint16(0x44, loop ? enc.loopPs : 0);
  dv.setInt16(0x46, loop ? enc.loopHist1 : 0);
  dv.setInt16(0x48, loop ? enc.loopHist2 : 0);
  return h;
}

/** Reads a .dsp file's header and data. */
export function parseDsp(bytes) {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (bytes.length < 96) throw new Error("too short for a .dsp file");
  const coefs = [];
  for (let i = 0; i < 8; i++) coefs.push([dv.getInt16(0x1C + i * 4), dv.getInt16(0x1E + i * 4)]);
  return {
    samples: dv.getUint32(0), nibbles: dv.getUint32(4), rate: dv.getUint32(8), loop: dv.getUint16(0x0C) === 1,
    format: dv.getUint16(0x0E), loopStart: dv.getUint32(0x10), loopEnd: dv.getUint32(0x14), coefs,
    ps: dv.getUint16(0x3E), data: bytes.subarray(96),
  };
}
