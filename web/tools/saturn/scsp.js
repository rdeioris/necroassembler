// SCSP slots: register words, pitch, envelope and a rendering of a slot for the preview.
// No DOM: tested under node.
//
// 32 slots of 0x20 bytes from SCSP (0x25B00000); the first 12 words are the slot's registers
// (the demo writes exactly those):
//   0x00  KYONEX (12) KYONB (11) SBCTL (10-9) SSCTL (8-7: 0 sound RAM, 1 noise, 2 zero)
//         LPCTL (6-5: 0 off, 1 normal, 2 reverse, 3 alternating) PCM8B (4) SA bits 19-16 (3-0)
//   0x02  SA bits 15-0: the sample's byte address in the sound RAM (0x25A00000, 512 KB)
//   0x04  LSA: loop start (in samples)          0x06  LEA: loop end (in samples)
//   0x08  D2R (15-11) D1R (10-6) EGHOLD (5) AR (4-0)
//   0x0A  LPSLNK (14) KRS (13-10, 15: off) DL (9-5) RR (4-0)
//   0x0C  STWINH (9) SDIR (8) TL (7-0, attenuation in 0.375 dB steps)
//   0x0E  MDL (15-12) MDXSL (11-6) MDYSL (5-0): modulation from the sound stack
//   0x10  OCT (14-11, signed) FNS (9-0): rate = 44100 * 2^OCT * (1024 + FNS) / 1024 samples/s
//   0x12  LFORE (15) LFOF (14-10) PLFOWS (9-8) PLFOS (7-5) ALFOWS (4-3) ALFOS (2-0)
//         (LFO waveforms: 0 saw, 1 square, 2 triangle, 3 noise)
//   0x14  ISEL (6-3) IMXL (2-0): input to the DSP mixer
//   0x16  DISDL (15-13: direct send level, 0 off, 7 full) DIPAN (12-8) EFSDL (7-5) EFPAN (4-0)
// Writing KYONEX (bit 12 of register 0 of any slot) makes every slot take its KYONB: 1 keys
// it on (from the attack), 0 keys it off (to the release). A slot keyed off and on again in
// the same instant does not restart: key off, then key on later (the demo keys on a frame
// after keying off).
// SCSP_CONTROL (0x25B00400) bits 3-0: master volume.

export const SLOT_FIELDS = [
  // name, word, shift, bits, description
  ["sbctl", 0, 9, 2, "SBCTL: sign inversion of the source"],
  ["ssctl", 0, 7, 2, "SSCTL: source (0 sound RAM, 1 noise, 2 zero)"],
  ["lpctl", 0, 5, 2, "LPCTL: loop (0 off, 1 normal, 2 reverse, 3 alternating)"],
  ["pcm8b", 0, 4, 1, "PCM8B: 8-bit samples"],
  ["lsa", 2, 0, 16, "LSA: loop start"],
  ["lea", 3, 0, 16, "LEA: loop end"],
  ["d2r", 4, 11, 5, "D2R: second decay rate"],
  ["d1r", 4, 6, 5, "D1R: first decay rate"],
  ["eghold", 4, 5, 1, "EGHOLD: hold the level at the top during the attack"],
  ["ar", 4, 0, 5, "AR: attack rate"],
  ["lpslnk", 5, 14, 1, "LPSLNK: decay starts at the loop start"],
  ["krs", 5, 10, 4, "KRS: key rate scaling (15: off)"],
  ["dl", 5, 5, 5, "DL: decay level (where the first decay ends)"],
  ["rr", 5, 0, 5, "RR: release rate"],
  ["stwinh", 6, 9, 1, "STWINH: no writes to the sound stack"],
  ["sdir", 6, 8, 1, "SDIR: sound direct (no envelope or TL)"],
  ["tl", 6, 0, 8, "TL: total level (attenuation)"],
  ["mdl", 7, 12, 4, "MDL: modulation level"],
  ["mdxsl", 7, 6, 6, "MDXSL: modulation input X"],
  ["mdysl", 7, 0, 6, "MDYSL: modulation input Y"],
  ["oct", 8, 11, 4, "OCT: octave (signed)"],
  ["fns", 8, 0, 10, "FNS: frequency number"],
  ["lfore", 9, 15, 1, "LFORE: LFO reset"],
  ["lfof", 9, 10, 5, "LFOF: LFO frequency"],
  ["plfows", 9, 8, 2, "PLFOWS: pitch LFO waveform"],
  ["plfos", 9, 5, 3, "PLFOS: pitch LFO depth"],
  ["alfows", 9, 3, 2, "ALFOWS: amplitude LFO waveform"],
  ["alfos", 9, 0, 3, "ALFOS: amplitude LFO depth"],
  ["isel", 10, 3, 4, "ISEL: DSP mixer input"],
  ["imxl", 10, 0, 3, "IMXL: DSP mixer input level"],
  ["disdl", 11, 13, 3, "DISDL: direct send level"],
  ["dipan", 11, 8, 5, "DIPAN: direct pan"],
  ["efsdl", 11, 5, 3, "EFSDL: effect send level"],
  ["efpan", 11, 0, 5, "EFPAN: effect pan"],
];

/** A slot with the demo's defaults: a looped sample, instant attack, full level, direct out. */
export function newSlot() {
  const s = { sa: 0 };
  for (const [n] of SLOT_FIELDS) s[n] = 0;
  Object.assign(s, { lpctl: 1, lea: 64, ar: 31, krs: 15, rr: 22, disdl: 7, oct: 0, fns: 0 });
  return s;
}

/** The slot's 12 register words (key bits clear). */
export function slotWords(s) {
  const w = new Array(12).fill(0);
  for (const [n, i, sh, bits] of SLOT_FIELDS) w[i] |= ((s[n] ?? 0) & ((1 << bits) - 1)) << sh;
  w[0] |= (s.sa >> 16) & 15;
  w[1] = s.sa & 0xFFFF;
  return w;
}

/** Reads a slot back from its words. */
export function slotFromWords(w) {
  const s = { sa: ((w[0] & 15) << 16) | w[1] };
  for (const [n, i, sh, bits] of SLOT_FIELDS) s[n] = (w[i] >> sh) & ((1 << bits) - 1);
  return s;
}

/** Signed OCT. */
export const octave = (oct) => (oct & 8 ? (oct & 15) - 16 : oct & 15);
/** Samples a second the slot plays. */
export const slotRate = (s) => 44100 * Math.pow(2, octave(s.oct)) * (1024 + s.fns) / 1024;

/**
 * OCT/FNS to play a sample recorded at sampleRate so that its root note sounds as `note`.
 * (For a single-cycle waveform of n samples, pass sampleRate = n * the root note's frequency.)
 */
export function pitchFor(sampleRate, note, root = 60) {
  let ratio = sampleRate / 44100 * Math.pow(2, (note - root) / 12);
  let oct = Math.floor(Math.log2(ratio));
  let fns = Math.round((ratio / Math.pow(2, oct) - 1) * 1024);
  if (fns >= 1024) { fns -= 1024; oct++; }
  if (oct < -8) { oct = -8; fns = 0; }
  if (oct > 7) { oct = 7; fns = 1023; }
  return { oct: oct & 15, fns, word: ((oct & 15) << 11) | fns };
}

// Envelope times in milliseconds by effective rate (0-63), from the SCSP manual's tables (as
// emulators use them): attack from silence to the top, decay over the whole 96 dB range.
const AR_MS = [Infinity, Infinity, 8100, 6900, 6000, 4800, 4000, 3400, 3000, 2400, 2000, 1700, 1500, 1200, 1000, 860, 760, 600, 500, 430, 380, 300, 250, 220, 190, 150, 130, 110, 95,
  76, 63, 55, 47, 38, 31, 27, 24, 19, 15, 13, 12, 9.4, 7.9, 6.8, 6.0, 4.7, 3.8, 3.4, 3.0, 2.4, 2.0, 1.8, 1.6, 1.3, 1.1, 0.93, 0.85, 0.65, 0.53, 0.44, 0.40, 0.35, 0, 0];
const DR_MS = [Infinity, Infinity, 118200, 101300, 88600, 70900, 59100, 50700, 44300, 35500, 29600, 25300, 22200, 17700, 14800, 12700, 11100, 8900, 7400, 6300, 5500, 4400, 3700, 3200, 2800, 2200, 1800, 1600, 1400, 1100,
  920, 790, 690, 550, 460, 390, 340, 270, 230, 200, 170, 140, 110, 98, 85, 68, 57, 49, 43, 34, 28, 25, 22, 18, 14, 12, 11, 8.5, 7.1, 6.1, 5.4, 4.3, 3.6, 3.1];

/** The effective rate (0-63) of an envelope rate R with key rate scaling. */
export function effectiveRate(s, r) {
  if (!r) return 0;
  const base = (s.krs & 15) === 15 ? 0 : octave(s.oct) + 2 * s.krs + ((s.fns >> 9) & 1);
  return Math.max(0, Math.min(63, base + 2 * r));
}

/**
 * The envelope as attenuation (0: full, 1023: silent, 0.09375 dB a step) at time t (seconds)
 * for a note keyed on at 0 and off at `off`.
 */
export function envelopeAt(s, t, off = Infinity) {
  const ar = AR_MS[effectiveRate(s, s.ar)] / 1000, d1 = DR_MS[effectiveRate(s, s.d1r)] / 1000, d2 = DR_MS[effectiveRate(s, s.d2r)] / 1000, rr = DR_MS[effectiveRate(s, s.rr)] / 1000;
  const dl = (s.dl & 31) << 5;
  const level = (tt) => {
    if (tt < ar) return s.eghold ? 0 : 1023 * (1 - tt / ar) ** 2; // the attack is exponential-ish
    let x = tt - ar;
    const t1 = dl ? d1 * dl / 1023 : 0;
    if (x < t1) return 1023 * x / d1;
    x -= t1;
    return Math.min(1023, dl + 1023 * x / d2);
  };
  if (t < off) return level(t);
  const at = level(off);
  return Math.min(1023, at + 1023 * (t - off) / rr);
}

/** Linear gain of the slot at an attenuation (with TL and the direct send level). */
export function gain(s, att) {
  if (s.sdir) return s.disdl ? Math.pow(2, s.disdl - 7) : 0;
  const db = att * 0.09375 + s.tl * 0.375;
  return Math.pow(10, -db / 20) * (s.disdl ? Math.pow(2, s.disdl - 7) : 0);
}

const LFO_HZ = [0.17, 0.19, 0.23, 0.27, 0.34, 0.39, 0.45, 0.55, 0.68, 0.78, 0.92, 1.10, 1.39, 1.60, 1.87, 2.27, 2.87, 3.31, 3.92, 4.79, 6.06, 7.02, 8.32, 10.17, 12.86, 14.90, 17.65, 21.50, 27.44, 31.89, 38.00, 46.73];
const PLFO_CENTS = [0, 7, 13.5, 27, 55, 112, 230, 494];
const ALFO_DB = [0, 0.4, 0.8, 1.5, 3, 6, 12, 24];

function lfoWave(w, ph, rnd) {
  ph %= 1;
  if (w === 0) return ph * 2 - 1;
  if (w === 1) return ph < 0.5 ? 1 : -1;
  if (w === 2) return ph < 0.5 ? ph * 4 - 1 : 3 - ph * 4;
  return rnd;
}

/**
 * Renders the slot at 44.1 kHz: `pcm` is the sound RAM sample (Float32 -1..1), keyed on at 0
 * and off at `off` seconds, for `seconds`. Loop modes, noise, the envelope, TL, the direct
 * level and the LFOs are emulated (modulation and the DSP are not).
 */
export function renderSlot(s, pcm, seconds = 1.5, off = 1) {
  const n = Math.round(seconds * 44100), out = new Float32Array(n);
  const step = slotRate(s) / 44100;
  const lsa = Math.min(s.lsa, pcm.length), lea = Math.max(lsa + 1, Math.min(s.lea || pcm.length, pcm.length));
  let pos = 0, dir = 1, lfo = 0, rnd = 0, noise = 1;
  const lhz = LFO_HZ[s.lfof] / 44100;
  for (let i = 0; i < n; i++) {
    const t = i / 44100;
    const att = envelopeAt(s, t, off);
    if (att >= 1023 && t > off) break;
    lfo += lhz;
    if (lfo >= 1) { lfo -= 1; rnd = Math.random() * 2 - 1; }
    let v;
    if (s.ssctl === 1) { noise = (noise * 1103515245 + 12345) & 0x7FFFFFFF; v = (noise / 0x3FFFFFFF) - 1; }
    else if (s.ssctl >= 2) v = 0;
    else {
      const k = Math.floor(pos);
      v = k >= 0 && k < pcm.length ? pcm[k] : 0;
    }
    if (s.sbctl & 1) v = -v;
    let g = gain(s, att);
    if (s.alfos) g *= Math.pow(10, -(ALFO_DB[s.alfos] * (lfoWave(s.alfows, lfo, rnd) + 1) / 2) / 20);
    out[i] = v * g;
    const pm = s.plfos ? Math.pow(2, PLFO_CENTS[s.plfos] * lfoWave(s.plfows, lfo, rnd) / 1200) : 1;
    pos += step * pm * dir;
    // the sample plays from 0 to LEA, then loops between LSA and LEA as LPCTL says
    if (s.lpctl === 0) { if (pos >= lea) { pos = Infinity; } }
    else if (s.lpctl === 1) { if (pos >= lea) pos = lsa + ((pos - lsa) % (lea - lsa)); }
    else if (s.lpctl === 2) { if (dir > 0 && pos >= lsa) { dir = -1; pos = lea - (pos - lsa); } else if (dir < 0 && pos < lsa) pos = lea - (lsa - pos); }
    else if (pos >= lea) { dir = -1; pos = lea - (pos - lea); } else if (pos < lsa && dir < 0) { dir = 1; pos = lsa + (lsa - pos); }
  }
  return out;
}

/** Sound RAM bytes of a sample: 16-bit big-endian or 8-bit, signed. */
export function soundRamBytes(samples, bits = 16) {
  if (bits === 8) return Uint8Array.from(samples, (v) => Math.max(-128, Math.min(127, Math.round(v * 127))) & 255);
  const out = new Uint8Array(samples.length * 2);
  samples.forEach((v, i) => { const x = Math.max(-32768, Math.min(32767, Math.round(v * 32767))); out[i * 2] = (x >> 8) & 255; out[i * 2 + 1] = x & 255; });
  return out;
}
