// Super Nintendo sound: BRR samples, the S-DSP's envelopes and a small emulation of it, and the
// SPC700 music driver template. Pure functions, no DOM (tested under node).
//
// Formats relied on here (fullsnes, blargg's SPC_DSP):
//  - BRR: blocks of 9 bytes, 16 samples. Header SSSSFFLE: shift (range) 0-12, filter 0-3, loop,
//    end. Then 8 bytes of 4-bit signed samples, high nibble first. Decoding (16-bit buffer of
//    doubled 15-bit samples, p1 the last sample, p2 the one before, halved):
//      s = (nibble << shift) >> 1            (shift 13-15: -2048 or 0)
//      filter 1: s += p1/2 + (-p1)/32         ~ 15/16 p1
//      filter 2: s += p1 - p2 + p2/16 + (-3 p1)/64       ~ 61/32 p1 - 15/16 p2
//      filter 3: s += p1 - p2 + (-13 p1)/128 + (3 p2)/16 ~ 115/64 p1 - 13/16 p2
//      clamp to 16 bits, then s = (int16)(s * 2)
//    The END flag ends the sample; with LOOP the voice goes on at the sample's loop address
//    (from the directory), otherwise it is released.
//  - The sample directory (DIR * $100): 4 bytes a source number, start and loop address.
//  - Voice registers ($x0-$x9 for voice x): VOLL, VOLR (signed), PITCHL, PITCHH (14 bits,
//    $1000 = one sample per output sample at 32 kHz), SRCN, ADSR1, ADSR2, GAIN, ENVX, OUTX.
//    ADSR1 = 1 DDD AAAA (enable, decay, attack), ADSR2 = LLL RRRRR (sustain level, sustain rate).
//    GAIN: 0VVVVVVV direct, or 1MM RRRRR (MM: linear down, exponential down, linear up, bent up).
//  - Globals: MVOL $0C/$1C, EVOL $2C/$3C, KON $4C, KOF $5C, FLG $6C (reset, mute, echo writes
//    off, noise clock), ENDX $7C, EFB $0D, PMON $2D, NON $3D, EON $4D, DIR $5D, ESA $6D,
//    EDL $7D (delay 16 ms * EDL, buffer 2 KiB * EDL at ESA * $100), FIR $0F-$7F.

import { noteFreq } from "../audio.js";

const clamp16 = (v) => (v > 32767 ? 32767 : v < -32768 ? -32768 : v);
const int16 = (v) => ((v & 0xFFFF) ^ 0x8000) - 0x8000;

/** One BRR sample from a nibble (-8..7) with the filter applied, as the DSP computes it. */
export function brrSample(nib, shift, filter, p1, p2raw) {
  let s = shift <= 12 ? (nib << shift) >> 1 : (nib < 0 ? -2048 : 0);
  const p2 = p2raw >> 1;
  if (filter >= 2) {
    s += p1 - p2;
    if (filter === 2) { s += p2 >> 4; s += (p1 * -3) >> 6; } else { s += (p1 * -13) >> 7; s += (p2 * 3) >> 4; }
  } else if (filter === 1) {
    s += p1 >> 1; s += (-p1) >> 5;
  }
  return int16(clamp16(s) * 2);
}

/**
 * Decodes BRR. Returns { samples: Int16Array, loopAt: sample index or -1 }. With `loop` set it
 * keeps playing the loop until `length` samples.
 */
export function brrDecode(bytes, { loopOffset = -1, length = 0 } = {}) {
  const out = [];
  let p1 = 0, p2 = 0, o = 0, loopAt = -1;
  const limit = length || Infinity;
  while (o + 9 <= bytes.length && out.length < limit) {
    if (o === loopOffset && loopAt < 0) loopAt = out.length;
    const hd = bytes[o], shift = hd >> 4, filter = (hd >> 2) & 3;
    for (let i = 0; i < 16; i++) {
      const b = bytes[o + 1 + (i >> 1)];
      const nib = ((i & 1 ? b & 15 : b >> 4) ^ 8) - 8;
      const s = brrSample(nib, shift, filter, p1, p2);
      p2 = p1; p1 = s;
      out.push(s);
    }
    if (hd & 1) {
      if (!(hd & 2) || loopOffset < 0 || !length) break;
      o = loopOffset;
    } else o += 9;
  }
  return { samples: Int16Array.from(out.slice(0, length || out.length)), loopAt };
}

/**
 * Encodes 16-bit-range samples (-1..1 floats) into BRR. The length is padded to a multiple of
 * 16 with silence. loopStart: a sample index (rounded down to a multiple of 16) or -1. Each
 * block gets the filter and shift with the least squared error, the nibbles chosen against the
 * decoder's own state; the first block and the loop block use filter 0, so they do not depend on
 * what was played before them (the loop sounds the same each time round).
 * Returns { bytes, loopOffset (bytes, or -1), blocks }.
 */
export function brrEncode(input, { loopStart = -1, filters = [0, 1, 2, 3] } = {}) {
  const n = Math.max(16, Math.ceil(input.length / 16) * 16);
  const target = new Int32Array(n);
  for (let i = 0; i < input.length; i++) target[i] = Math.max(-32766, Math.min(32766, Math.round(input[i] * 32767)));
  const blocks = n / 16;
  const loopBlock = loopStart >= 0 ? Math.min(blocks - 1, Math.floor(loopStart / 16)) : -1;
  const out = new Uint8Array(blocks * 9);
  let p1 = 0, p2 = 0;
  const nibs = new Int8Array(16), bestNibs = new Int8Array(16);
  for (let b = 0; b < blocks; b++) {
    let best = Infinity, bestShift = 0, bestFilter = 0, bp1 = 0, bp2 = 0;
    const fl = b === 0 || b === loopBlock ? [0] : filters;
    for (const filter of fl) {
      for (let shift = 0; shift <= 12; shift++) {
        let q1 = p1, q2 = p2, err = 0;
        const step = shift === 0 ? 0.5 : (1 << shift) / 2;
        for (let i = 0; i < 16 && err < best; i++) {
          const t = target[b * 16 + i];
          const base = brrSample(0, shift, filter, q1, q2);   // the filter's part (nibble 0)
          const guess = Math.round((t - base) / 2 / step);
          let bn = 0, be = Infinity, bs = 0;
          for (let k = guess - 1; k <= guess + 1; k++) {
            const nib = Math.max(-8, Math.min(7, k));
            const s = brrSample(nib, shift, filter, q1, q2);
            const e = (s - t) * (s - t);
            if (e < be) { be = e; bn = nib; bs = s; }
          }
          nibs[i] = bn; err += be; q2 = q1; q1 = bs;
        }
        if (err < best) { best = err; bestShift = shift; bestFilter = filter; bestNibs.set(nibs); bp1 = q1; bp2 = q2; }
      }
    }
    p1 = bp1; p2 = bp2;
    const end = b === blocks - 1;
    out[b * 9] = (bestShift << 4) | (bestFilter << 2) | (end && loopBlock >= 0 ? 2 : 0) | (end ? 1 : 0);
    for (let i = 0; i < 8; i++) out[b * 9 + 1 + i] = ((bestNibs[i * 2] & 15) << 4) | (bestNibs[i * 2 + 1] & 15);
  }
  return { bytes: out, loopOffset: loopBlock >= 0 ? loopBlock * 9 : -1, blocks };
}

/** Error of a decoded BRR against the source: { snr (dB), maxError (0..1) }. */
export function brrError(input, decoded) {
  let sig = 0, noise = 0, mx = 0;
  for (let i = 0; i < input.length; i++) {
    const a = input[i] * 32767, d = (decoded[i] || 0) - a;
    sig += a * a; noise += d * d; mx = Math.max(mx, Math.abs(d));
  }
  return { snr: noise ? 10 * Math.log10(sig / noise) : Infinity, maxError: mx / 32768 };
}

/**
 * Plays decoded BRR as the DSP would at pitch P (4096 = the sample's own rate counted as
 * 32 kHz), with linear interpolation (the DSP uses a 4-point gaussian). Returns Float32 at 32 kHz.
 */
export function brrPlay(bytes, loopOffset, pitch, seconds) {
  const total = Math.round(seconds * 32000);
  const need = Math.ceil(total * pitch / 4096) + 2;
  const { samples } = brrDecode(bytes, { loopOffset, length: loopOffset >= 0 ? need : 0 });
  const out = new Float32Array(total);
  let pos = 0;
  for (let i = 0; i < total; i++) {
    const k = pos >> 12, f = (pos & 4095) / 4096;
    if (k + 1 >= samples.length && k >= samples.length) break;
    const a = samples[k] || 0, b = samples[k + 1] ?? 0;
    out[i] = (a + (b - a) * f) / 32768;
    pos += pitch;
  }
  return out;
}

/** DSP pitch for a frequency, given the frequency the sample plays at P = $1000. */
export const pitchFor = (freq, freqAt1000) => Math.max(0, Math.min(0x3FFF, Math.round(4096 * freq / freqAt1000)));

/** The frequency a sample plays at with P = $1000: its own note's frequency * 32000 / its rate. */
export const freqAt1000 = (note, rate) => noteFreq(note) * 32000 / rate;

// --------------------------------------------------------------------------- envelopes

// samples (at 32 kHz) between envelope steps for each rate 0-31 (0: never), and the counters'
// offsets, as in the DSP
export const RATES = [Infinity, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1];
const OFFSETS = [1, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 0, 0];
const COUNTER_RANGE = 2048 * 5 * 3;

/** The global counter the DSP's envelopes and noise poll. */
export class DspCounter {
  constructor() { this.counter = 0; }
  tick() { if (--this.counter < 0) this.counter = COUNTER_RANGE - 1; }
  poll(rate) { return rate !== 0 && (this.counter + OFFSETS[rate]) % RATES[rate] === 0; }
}

export const adsr1 = ({ attack, decay }) => 0x80 | ((decay & 7) << 4) | (attack & 15);
export const adsr2 = ({ sustainLevel, sustainRate }) => ((sustainLevel & 7) << 5) | (sustainRate & 31);
export const gainValue = ({ gainMode, gainRate, gainLevel }) =>
  gainMode === "direct" ? gainLevel & 0x7F : 0x80 | ({ linDown: 0, expDown: 1, linUp: 2, bentUp: 3 }[gainMode] << 5) | (gainRate & 31);

/** A voice's envelope generator: step() once a sample. ADSR when adsr1 bit 7 is set, else GAIN. */
export class Envelope {
  constructor(regs) { this.regs = regs; this.env = 0; this.hidden = 0; this.mode = "release"; }
  keyOn() { this.env = 0; this.hidden = 0; this.mode = "attack"; }
  keyOff() { this.mode = "release"; }
  step(counter) {
    const { adsr1: a1, adsr2: a2, gain } = this.regs;
    let env = this.env;
    if (this.mode === "release") { env -= 8; if (env < 0) env = 0; this.env = env; return env; }
    let rate, data = a2;
    if (a1 & 0x80) {
      if (this.mode === "decay" || this.mode === "sustain") {
        env--; env -= env >> 8;
        rate = a2 & 0x1F;
        if (this.mode === "decay") rate = ((a1 >> 3) & 0x0E) + 0x10;
      } else {
        rate = ((a1 & 0x0F) << 1) + 1;
        env += rate < 31 ? 0x20 : 0x400;
      }
    } else {
      data = gain;
      const mode = gain >> 5;
      if (mode < 4) { env = gain << 4; rate = 31; } else {
        rate = gain & 0x1F;
        if (mode === 4) env -= 0x20;
        else if (mode < 6) { env--; env -= env >> 8; } else {
          env += 0x20;
          if (mode > 6 && (this.hidden >>> 0) >= 0x600) env += 0x8 - 0x20;
        }
      }
    }
    if ((env >> 8) === (data >> 5) && this.mode === "decay") this.mode = "sustain";
    this.hidden = env;
    if (env < 0 || env > 0x7FF) { env = env < 0 ? 0 : 0x7FF; if (this.mode === "attack") this.mode = "decay"; }
    if (counter.poll(rate)) this.env = env;
    return this.env;
  }
}

/** The envelope (0..0x7FF) for `hold` seconds of key on, then `release` seconds of key off, every `every` samples. */
export function envelopeCurve(regs, hold, release, every = 32) {
  const env = new Envelope(regs), counter = new DspCounter(), out = [];
  env.keyOn();
  const n1 = Math.round(hold * 32000), n2 = Math.round((hold + release) * 32000);
  for (let i = 0; i < n2; i++) {
    if (i === n1) env.keyOff();
    counter.tick();
    const v = env.step(counter);
    if (i % every === 0) out.push(v);
  }
  return out;
}

// --------------------------------------------------------------------- DSP emulation

/** Streams a BRR sample's decoded samples, following its loop. */
class BrrStream {
  constructor(bytes, loopOffset) { this.bytes = bytes; this.loop = loopOffset; this.o = 0; this.i = 16; this.buf = new Int16Array(16); this.p1 = 0; this.p2 = 0; this.ended = false; this.endFlag = false; }
  next() {
    if (this.i >= 16) {
      if (this.stopAfter) { this.ended = true; this.endFlag = true; return 0; }
      if (this.ended || this.o + 9 > this.bytes.length) { this.ended = true; return 0; }
      const hd = this.bytes[this.o], shift = hd >> 4, filter = (hd >> 2) & 3;
      for (let i = 0; i < 16; i++) {
        const b = this.bytes[this.o + 1 + (i >> 1)];
        const nib = ((i & 1 ? b & 15 : b >> 4) ^ 8) - 8;
        const s = brrSample(nib, shift, filter, this.p1, this.p2);
        this.p2 = this.p1; this.p1 = s; this.buf[i] = s;
      }
      this.i = 0;
      if (hd & 1) {
        if ((hd & 2) && this.loop >= 0) this.o = this.loop; else this.stopAfter = true;
      } else this.o += 9;
    }
    return this.buf[this.i++];
  }
}

const s8 = (v) => ((v & 255) ^ 128) - 128;

/**
 * A small S-DSP: 8 voices with BRR, pitch, ADSR/GAIN, noise, volumes and the echo with its FIR
 * filter. Linear interpolation instead of the gaussian one, no pitch modulation.
 * samples: [{ bytes, loopOffset }] by source number. regs: a 128-byte Uint8Array of DSP registers.
 */
export class Dsp {
  constructor(samples) {
    this.samples = samples;
    this.regs = new Uint8Array(128);
    this.regs[0x6C] = 0xE0;
    this.counter = new DspCounter();
    this.voices = Array.from({ length: 8 }, (_, v) => ({ env: new Envelope({ adsr1: 0, adsr2: 0, gain: 0 }), stream: null, pos: 0, cur: 0, nxt: 0, on: false, v }));
    this.noise = 0x4000;
    this.echo = new Int16Array(15 * 512 * 2 + 2);
    this.echoPos = 0;
    this.fir = Array.from({ length: 8 }, () => [0, 0]);
    this.firPos = 0;
  }
  write(reg, value) {
    this.regs[reg & 127] = value & 255;
    if (reg === 0x4C) for (let v = 0; v < 8; v++) if (value & (1 << v)) this.keyOn(v);
    if (reg === 0x5C) for (let v = 0; v < 8; v++) if (value & (1 << v)) this.voices[v].env.keyOff();
  }
  keyOn(v) {
    const vc = this.voices[v], src = this.samples[this.regs[v * 16 + 4]];
    vc.stream = src ? new BrrStream(src.bytes, src.loopOffset) : null;
    vc.pos = 0; vc.cur = vc.stream ? vc.stream.next() : 0; vc.nxt = vc.stream ? vc.stream.next() : 0;
    vc.env.keyOn(); vc.on = true;
  }
  /** Renders n stereo samples at 32 kHz: returns [left Float32Array, right Float32Array]. */
  render(n) {
    const L = new Float32Array(n), R = new Float32Array(n), r = this.regs;
    for (let i = 0; i < n; i++) {
      this.counter.tick();
      const kof = r[0x5C];
      if (this.counter.poll(r[0x6C] & 31)) {
        const fb = (this.noise << 13) ^ (this.noise << 14);
        this.noise = (fb & 0x4000) ^ (this.noise >> 1);
      }
      let ml = 0, mr = 0, el = 0, er = 0;
      for (const vc of this.voices) {
        const b = vc.v * 16;
        if (kof & (1 << vc.v)) vc.env.keyOff();
        const ev = vc.env.regs;
        ev.adsr1 = r[b + 5]; ev.adsr2 = r[b + 6]; ev.gain = r[b + 7];
        const env = vc.env.step(this.counter);
        if (!vc.on || !vc.stream) continue;
        let s;
        if (r[0x3D] & (1 << vc.v)) s = int16(this.noise * 2);
        else s = vc.cur + (((vc.nxt - vc.cur) * (vc.pos & 4095)) >> 12);
        const out = (s * env) >> 11;
        const pitch = (r[b + 2] | (r[b + 3] << 8)) & 0x3FFF;
        vc.pos += pitch;
        while (vc.pos >= 4096) { vc.pos -= 4096; vc.cur = vc.nxt; vc.nxt = vc.stream.next(); }
        if (vc.stream.ended && vc.stream.endFlag && vc.env.mode !== "release") { vc.env.keyOff(); vc.env.env = 0; }
        const l = (out * s8(r[b])) >> 7, rr = (out * s8(r[b + 1])) >> 7;
        ml += l; mr += rr;
        if (r[0x4D] & (1 << vc.v)) { el += l; er += rr; }
      }
      // echo: read the buffer, FIR it, feed back, mix
      const edl = r[0x7D] & 15, len = edl ? edl * 512 : 1;
      if (this.echoPos >= len) this.echoPos = 0;
      const rl = this.echo[this.echoPos * 2], rrr = this.echo[this.echoPos * 2 + 1];
      this.fir[this.firPos] = [rl, rrr];
      let fl = 0, fr = 0;
      for (let k = 0; k < 8; k++) {
        const h = this.fir[(this.firPos + 1 + k) & 7], c = s8(r[k * 16 + 0x0F]);
        fl += (h[0] * c) >> 6; fr += (h[1] * c) >> 6;
      }
      this.firPos = (this.firPos + 1) & 7;
      fl = clamp16(fl); fr = clamp16(fr);
      if (!(r[0x6C] & 0x20)) {
        this.echo[this.echoPos * 2] = clamp16(el + ((fl * s8(r[0x0D])) >> 7)) & ~1;
        this.echo[this.echoPos * 2 + 1] = clamp16(er + ((fr * s8(r[0x0D])) >> 7)) & ~1;
      }
      this.echoPos++;
      let ol = clamp16(((ml * s8(r[0x0C])) >> 7) + ((fl * s8(r[0x2C])) >> 7));
      let or = clamp16(((mr * s8(r[0x1C])) >> 7) + ((fr * s8(r[0x3C])) >> 7));
      if (r[0x6C] & 0x40) { ol = 0; or = 0; }
      L[i] = ol / 32768; R[i] = or / 32768;
    }
    return [L, R];
  }
}

// ----------------------------------------------------------------------- built-in waves

// One looping block of 16 samples each, from the logo demo (range 12, no filter).
export const BUILTIN_WAVES = [
  { name: "saw", bytes: [0xC3, 0x89, 0xAB, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67] },
  { name: "square", bytes: [0xC3, 0x55, 0x55, 0x55, 0x55, 0xBB, 0xBB, 0xBB, 0xBB] },
  { name: "triangle", bytes: [0xC3, 0x02, 0x46, 0x64, 0x20, 0x0E, 0xCA, 0xAC, 0xE0] },
  { name: "sine", bytes: [0xC3, 0x03, 0x56, 0x76, 0x53, 0x0D, 0xBA, 0x9A, 0xBD] },
].map((w) => ({ ...w, bytes: Uint8Array.from(w.bytes), loopOffset: 0, freq1000: 2000, builtin: true }));

// ------------------------------------------------------------------------- DSP tables

export const FIR_PRESETS = {
  "off (pass-through)": [127, 0, 0, 0, 0, 0, 0, 0],
  "low-pass": [-1, 8, 23, 36, 36, 23, 8, -1],
  "soft low-pass": [64, 32, 16, 8, 4, 2, 1, 0],
  "band-pass": [52, 51, 0, -39, -27, 1, -4, -21],
  "high-pass": [127, -64, 0, 0, 0, 0, 0, 0],
};

/** Default voice settings. */
export const defaultVoice = (i = 0) => ({ volL: 64, volR: 64, pitch: 0x1000, srcn: 0, useAdsr: true, attack: 15, decay: 7, sustainLevel: 7, sustainRate: 0, gainMode: "direct", gainRate: 0, gainLevel: 127, noise: false, echo: false, pmon: false });

export const defaultGlobals = () => ({ mvolL: 64, mvolR: 64, evolL: 32, evolR: 32, efb: 64, edl: 3, esa: 0xD0, fir: [...FIR_PRESETS["off (pass-through)"]], echoOn: false, noiseClock: 0x1C, dir: 0x02 });

/** The (register, value) pairs that set the DSP up, as the demo's dsp_init table. */
export function dspInitPairs(voices, g) {
  const P = [];
  const bits = (f) => voices.reduce((m, v, i) => m | (f(v) ? 1 << i : 0), 0);
  P.push([0x6C, (g.echoOn ? 0 : 0x20) | (g.noiseClock & 31), `FLG: echo writes ${g.echoOn ? "on" : "off"}, noise clock ${g.noiseClock & 31}`]);
  P.push([0x0C, g.mvolL & 255, "main volume left"], [0x1C, g.mvolR & 255, "main volume right"]);
  P.push([0x2C, g.echoOn ? g.evolL & 255 : 0, "echo volume left"], [0x3C, g.echoOn ? g.evolR & 255 : 0, "echo volume right"]);
  P.push([0x0D, g.efb & 255, "echo feedback"]);
  P.push([0x2D, bits((v) => v.pmon) & 0xFE, "pitch modulation"], [0x3D, bits((v) => v.noise), "noise"], [0x4D, g.echoOn ? bits((v) => v.echo) : 0, "echo on"]);
  P.push([0x5D, g.dir & 255, `the sample directory at $${(g.dir << 8).toString(16).toUpperCase().padStart(4, "0")}`]);
  P.push([0x6D, g.esa & 255, `the echo buffer at $${(g.esa << 8).toString(16).toUpperCase().padStart(4, "0")}`]);
  P.push([0x7D, g.edl & 15, `echo delay ${(g.edl & 15) * 16} ms, ${(g.edl & 15) * 2} KiB`]);
  g.fir.forEach((c, k) => P.push([k * 16 + 0x0F, c & 255, k ? "" : "echo filter"]));
  P.push([0x5C, 0, "no key off"]);
  voices.forEach((v, i) => {
    const b = i * 16;
    P.push([b, v.volL & 255, `voice ${i}: volume left`], [b + 1, v.volR & 255, "right"], [b + 2, v.pitch & 255, `pitch $${(v.pitch & 0x3FFF).toString(16).toUpperCase()}`], [b + 3, (v.pitch >> 8) & 0x3F, ""],
      [b + 4, v.srcn & 255, "source"], [b + 5, v.useAdsr ? adsr1(v) : 0, "ADSR1"], [b + 6, adsr2(v), "ADSR2"], [b + 7, gainValue(v), "GAIN"]);
  });
  return P;
}

const hx = (n, d = 2) => "$" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");

/** The dsp_init table and the SPC700 loop that writes it ($F2 address, $F3 data). */
export function dspInitSource(pairs, label = "dsp_init", withLoop = true) {
  const L = [`; DSP registers: (register, value)${withLoop ? "; SPC700 code: for the snes target, inside the .spc700 / .logical block" : ""}`, `${label}:`];
  for (let i = 0; i < pairs.length;) {
    // pairs with a comment start a line; uncommented ones join it
    const row = [pairs[i]];
    i++;
    while (i < pairs.length && !pairs[i][2] && row.length < 8) row.push(pairs[i++]);
    L.push(`        .db ${row.map(([r, v]) => `${hx(r)}, ${hx(v)}`).join(", ")}${row[0][2] ? `   ; ${row[0][2]}` : ""}`);
  }
  L.push(`${label}_end:`);
  if (withLoop) {
    L.push("", `; write the table: SPC700 code`, `${label}_write:`,
      `        mov x, #0`, `.dsp:   mov a, !${label}+x`, `        mov $F2, a`, `        inc x`, `        mov a, !${label}+x`, `        mov $F3, a`, `        inc x`,
      `        cmp x, #${label}_end - ${label}`, `        bne .dsp`, `        ret`);
  }
  return L.join("\n");
}

// --------------------------------------------------------------------- driver template

/**
 * Renders a tracker song through the DSP emulation, as the generated driver plays it: a row
 * every `speed` ticks of timer 0 (8000 Hz / 133), notes keyed on with their instrument's sample,
 * envelope, volume and pitch. Returns { samples (mono Float32), rate: 32000 }.
 */
export function renderSong(song, instruments, samples, { echo = null, loops = 1 } = {}) {
  const dsp = new Dsp(samples.map((s) => ({ bytes: s.bytes, loopOffset: s.loopOffset })));
  const g = { ...defaultGlobals(), ...(echo || {}), echoOn: !!(echo && echo.on) };
  const voices = Array.from({ length: 8 }, (_, i) => ({ ...defaultVoice(), volL: 0, volR: 0, echo: g.echoOn && !!((echo.voices ?? 0xFF) & (1 << i)) }));
  for (const [r, v] of dspInitPairs(voices, g)) dsp.write(r, v);
  const tick = Math.round(32000 * 133 / 8000);
  const curInst = new Array(8).fill(0);
  const parts = [];
  for (let lp = 0; lp < loops; lp++) {
    for (let row = 0; row < song.rows; row++) {
      let kon = 0, kof = 0;
      song.channels.slice(0, 8).forEach((ch, c) => {
        const cell = ch[row];
        if (!cell) return;
        const b = c * 16;
        let volSet = false;
        if (cell.note === -1) kof |= 1 << c;
        else if (cell.note !== null && cell.note !== undefined && cell.note >= 2) {
          const ins = instruments[cell.inst] || instruments[0];
          curInst[c] = cell.inst;
          if (ins) {
            const smp = samples[ins.sample] || samples[0];
            dsp.write(b + 4, ins.sample);
            dsp.write(b + 5, ins.useAdsr === false ? 0 : adsr1(ins));
            dsp.write(b + 6, adsr2(ins));
            dsp.write(b + 7, gainValue({ gainMode: "direct", gainLevel: 127, ...ins }));
            const p = pitchFor(noteFreq(cell.note), smp ? smp.freq1000 : 2000);
            dsp.write(b + 2, p & 255); dsp.write(b + 3, p >> 8);
          }
          kon |= 1 << c; volSet = true;
        }
        if (cell.vol !== null && cell.vol !== undefined) volSet = true;
        if (volSet) {
          const ins = instruments[curInst[c]] || instruments[0] || { volL: 64, volR: 64 };
          const k = cell.vol === null || cell.vol === undefined ? 16 : cell.vol + 1;
          dsp.write(b, (ins.volL * k) >> 4); dsp.write(b + 1, (ins.volR * k) >> 4);
        }
      });
      dsp.write(0x5C, kof);
      dsp.write(0x4C, kon);
      const [l, r] = dsp.render(tick * song.speed);
      const m = new Float32Array(l.length);
      for (let i = 0; i < l.length; i++) m[i] = (l[i] + r[i]) / 2;
      parts.push(m);
    }
  }
  const total = parts.reduce((n, p) => n + p.length, 0), out = new Float32Array(total);
  let o = 0;
  for (const p of parts) { out.set(p, o); o += p.length; }
  return { samples: out, rate: 32000 };
}

/** The notes each instrument plays in a song: [min, max] or null. */
export function noteRanges(song, count) {
  const r = Array.from({ length: count }, () => null);
  for (const ch of song.channels) {
    for (const c of ch) {
      if (c.note === null || c.note === undefined || c.note < 2 || c.inst >= count) continue;
      const x = r[c.inst];
      r[c.inst] = x ? [Math.min(x[0], c.note), Math.max(x[1], c.note)] : [c.note, c.note];
    }
  }
  return r;
}

/**
 * The SPC700 music driver and its 65C816 upload stub, for the snes target.
 * samples: [{ name, label, bytes, loopOffset, freq1000, file? }] (file: an .incbin of a project
 * file instead of .db rows). instruments: [{ name, sample, attack, decay, sustainLevel,
 * sustainRate, useAdsr, gainLevel, volL, volR }]. song: a Tracker song with 8 channels.
 * echo: { on, edl, efb, evolL, evolR, voices (bit mask), fir }.
 * full: also a cartridge header and a reset routine that uploads the driver and waits.
 * Returns { source, size (bytes of sound RAM used from $0200), warnings }.
 */
export function driverSource({ samples, instruments, song, echo = null, full = false, title = "SPC DRIVER" }) {
  const warnings = [];
  const ins = instruments.length ? instruments : [{ name: "default", sample: 0, attack: 15, decay: 7, sustainLevel: 7, sustainRate: 0, volL: 64, volR: 64 }];
  const ranges = noteRanges(song, ins.length);
  const rows = Math.max(1, Math.min(256, song.rows));
  const speed = Math.max(1, Math.min(255, song.speed));
  const echoOn = !!(echo && echo.on);
  const edl = echoOn ? (echo.edl ?? 3) & 15 : 0;
  const esa = echoOn ? ((0x10000 - Math.max(edl * 2048, 256)) >> 8) & 255 : 0xFF;
  const L = [];
  if (full) {
    L.push(`; a Super Nintendo program that uploads the music driver to the sound CPU and waits`,
      `        .cartridge`, `        .cartridge_title "${title.slice(0, 21).toUpperCase().replace(/[^A-Z0-9 ]/g, " ")}"`, `        .cartridge_reset reset`, ``,
      `reset:  sei`, `        clc`, `        xce                     ; native mode`, `        rep #$38`, `        .a16`, `        .i16`,
      `        ldx #$1FFF`, `        txs`, `        sep #$20`, `        .a8`, `        lda #$80`, `        sta INIDISP             ; screen off`,
      `        stz NMITIMEN`, `        jsr upload_spc`, `forever:`, `        bra forever`, ``);
  }
  L.push(`; the sound CPU's program, through its boot ROM (IPL): wait for $BBAA in APUIO0-1, send the`,
    `; destination in APUIO2-3 with $CC, then each byte in APUIO1 with its index in APUIO0, waiting`,
    `; for the index to come back; at the end the entry point, 0 in APUIO1 and the index + 2.`,
    `upload_spc:`, `        php`, `        rep #$30`, `        .a16`, `        .i16`,
    `.ready: lda APUIO0`, `        cmp #$BBAA`, `        bne .ready`,
    `        lda #spc_start`, `        sta APUIO2`, `        sep #$20`, `        .a8`,
    `        lda #1`, `        sta APUIO1`, `        lda #$CC`, `        sta APUIO0`,
    `.kick:  cmp APUIO0`, `        bne .kick`, `        ldx #$0000`,
    `.byte:  lda f:spc_code,x`, `        sta APUIO1`, `        txa`, `        sta APUIO0`,
    `.ack:   cmp APUIO0`, `        bne .ack`, `        inx`, `        cpx #spc_size`, `        bne .byte`,
    `        rep #$20`, `        .a16`, `        lda #spc_main`, `        sta APUIO2`, `        sep #$20`, `        .a8`,
    `        stz APUIO1              ; 0: run from APUIO2-3`, `        txa`, `        inc a`, `        bne .go`, `        inc a                   ; never 0`,
    `.go:    sta APUIO0`, `.run:   cmp APUIO0`, `        bne .run`, `        plp`, `        rts`, ``);
  // ---- SPC700 side
  L.push(`; ------------------------------------------------------------------- SPC700`, ``,
    `; the player's variables, on the sound CPU's direct page`,
    `ptr     = $00                   ; the current row (word)`, `ticks   = $02                   ; ticks left in the row`, `rows_left = $03`,
    `kon     = $04`, `kof     = $05`, `vreg    = $06                   ; the voice's DSP registers: voice * 16`,
    `note    = $07`, `inst    = $08`, `vol     = $09`, `tmp     = $0A                   ; word`, `t2      = $0C`, `t3      = $0D`, `ins_at  = $0E`,
    `SONG_ROWS = ${rows}`, `SONG_SPEED = ${speed}                ; ticks a row, 60 ticks a second`, ``,
    `; assembled for $0200 of the sound RAM, where the boot ROM copies it`,
    `spc_code:`, `        .spc700`, `        .logical $0200`, `spc_start:`,
    `; the sample directory (DIR = 2): start and loop of each source`);
  samples.forEach((s, i) => L.push(`        .dw ${s.label}, ${s.label}${s.loopOffset >= 0 ? ` + ${s.loopOffset}` : ""}   ; ${i}: ${s.name}${s.loopOffset < 0 ? " (no loop)" : ""}`));
  L.push(``, `; the instruments: source, ADSR1, ADSR2, GAIN, volume left and right, pitch table - 2 * first note`, `instruments:`);
  ins.forEach((n, i) => {
    const r = ranges[i] || [60, 60];
    L.push(`        .db ${n.sample & 255}, ${hx(n.useAdsr === false ? 0 : adsr1(n))}, ${hx(adsr2(n))}, ${hx(gainValue({ gainMode: "direct", gainLevel: 127, ...n }))}, ${Math.max(0, Math.min(127, n.volL ?? 64))}, ${Math.max(0, Math.min(127, n.volR ?? 64))}   ; ${i}: ${n.name}`,
      `        .dw (pitch_${i} - ${2 * r[0]}) & $FFFF`);
  });
  L.push(``, `voice_bits:     .db 1, 2, 4, 8, 16, 32, 64, 128`, ``);
  // DSP init
  const voices = Array.from({ length: 8 }, (_, i) => ({ ...defaultVoice(), volL: 0, volR: 0, echo: echoOn && !!((echo.voices ?? 0xFF) & (1 << i)) }));
  const g = { ...defaultGlobals(), echoOn, edl, esa, efb: echoOn ? echo.efb ?? 64 : 0, evolL: echo?.evolL ?? 32, evolR: echo?.evolR ?? 32, fir: echo?.fir || [127, 0, 0, 0, 0, 0, 0, 0] };
  const pairs = dspInitPairs(voices, g).filter(([r]) => r < 0x80 && ((r & 15) >= 0x0C || r === 0x5C));
  // echo volume starts at 0 and is raised once the echo buffer has been written over
  for (const p of pairs) if (p[0] === 0x2C || p[0] === 0x3C) p[1] = 0;
  L.push(dspInitSource(pairs, "dsp_init", false), ``);
  L.push(`spc_main:`, `        mov x, #0`, `.dsp:   mov a, !dsp_init+x`, `        mov $F2, a`, `        inc x`, `        mov a, !dsp_init+x`, `        mov $F3, a`, `        inc x`,
    `        cmp x, #dsp_init_end - dsp_init`, `        bne .dsp`,
    `        mov $FA, #133           ; timer 0: 8000 Hz / 133 = 60 ticks a second`, `        mov $F1, #$01           ; timer 0 on (and the boot ROM off: RAM up to $FFFF)`);
  if (echoOn) {
    L.push(`        mov y, #16              ; wait for the echo buffer to be written over, then the echo volume`,
      `.wait:  mov a, $FD`, `        beq .wait`, `        dec y`, `        bne .wait`,
      `        mov $F2, #$2C`, `        mov $F3, #${hx(echo.evolL ?? 32)}`, `        mov $F2, #$3C`, `        mov $F3, #${hx(echo.evolR ?? 32)}`);
  }
  L.push(`restart:`, `        mov ptr, #<song`, `        mov ptr+1, #>song`, `        mov rows_left, #SONG_ROWS & $FF`, `        mov ticks, #1`,
    `.loop:  mov a, $FD              ; timer 0's counter (reading clears it)`, `        beq .loop`,
    `        dec ticks`, `        bne .loop`, `        mov ticks, #SONG_SPEED`, `        call play_row`,
    `        mov a, ptr              ; the next row: 24 bytes on`, `        clrc`, `        adc a, #24`, `        mov ptr, a`, `        adc ptr+1, #0`,
    `        dec rows_left`, `        bne .loop`, `        mov ptr, #<song         ; the end: from the top`, `        mov ptr+1, #>song`, `        mov rows_left, #SONG_ROWS & $FF`, `        bra .loop`, ``,
    `; one row: 8 channels of (note, instrument, volume). Note 0: nothing, 1: key off, else a MIDI`,
    `; note; volume $FF: none, else 0-15 (scales the instrument's volume).`,
    `play_row:`, `        mov kon, #0`, `        mov kof, #0`, `        mov y, #0`, `        mov x, #0`,
    `.ch:    mov a, [ptr]+y`, `        mov note, a`, `        inc y`, `        mov a, [ptr]+y`, `        mov inst, a`, `        inc y`, `        mov a, [ptr]+y`, `        mov vol, a`, `        inc y`,
    `        push y`, `        call channel`, `        pop y`, `        inc x`, `        cmp x, #8`, `        bne .ch`,
    `        mov $F2, #$5C           ; key off: only this row's (a voice keyed on must have KOF clear)`, `        mov $F3, kof`,
    `        mov $F2, #$4C           ; key on`, `        mov $F3, kon`, `        ret`, ``,
    `; X = channel`, `channel:`, `        mov a, x`, `        xcn a`, `        mov vreg, a`,
    `        mov a, note`, `        beq .vol`, `        cmp a, #1`, `        bne .on`,
    `        mov a, !voice_bits+x    ; key off`, `        or a, kof`, `        mov kof, a`, `        bra .vol`,
    `.on:    mov a, inst`, `        mov !cur_inst+x, a`, `        call ins_offset`,
    `        mov a, vreg             ; source, ADSR1, ADSR2, GAIN: registers 4-7`, `        or a, #4`, `        mov $F2, a`,
    `        mov a, !instruments+y`, `        mov $F3, a`, `        inc $F2`, `        mov a, !instruments+1+y`, `        mov $F3, a`,
    `        inc $F2`, `        mov a, !instruments+2+y`, `        mov $F3, a`, `        inc $F2`, `        mov a, !instruments+3+y`, `        mov $F3, a`,
    `        mov a, !instruments+6+y ; the pitch: the instrument's table + note * 2`, `        mov tmp, a`, `        mov a, !instruments+7+y`, `        mov tmp+1, a`,
    `        mov a, note`, `        asl a`, `        mov y, a`, `        mov a, vreg`, `        or a, #2`, `        mov $F2, a`,
    `        mov a, [tmp]+y`, `        mov $F3, a`, `        inc $F2`, `        inc y`, `        mov a, [tmp]+y`, `        mov $F3, a`,
    `        mov a, !voice_bits+x`, `        or a, kon`, `        mov kon, a`,
    `.vol:   mov a, vol              ; the volume: with a note or a volume`, `        cmp a, #$FF`, `        bne .setv`,
    `        mov a, note`, `        cmp a, #2`, `        bcc .done`, `        mov a, #15`,
    `.setv:  inc a`, `        mov vol, a              ; 1-16`, `        mov a, !cur_inst+x`, `        call ins_offset`, `        mov ins_at, y`,
    `        mov a, !instruments+4+y`, `        mov y, vol`, `        mul ya`, `        call shr4`, `        mov y, vreg`, `        mov $F2, y`, `        mov $F3, a`,
    `        mov y, ins_at`, `        mov a, !instruments+5+y`, `        mov y, vol`, `        mul ya`, `        call shr4`, `        mov y, vreg`, `        inc y`, `        mov $F2, y`, `        mov $F3, a`,
    `.done:  ret`, ``,
    `; Y = A * 8: an instrument's offset`, `ins_offset:`, `        asl a`, `        asl a`, `        asl a`, `        mov y, a`, `        ret`, ``,
    `; A = YA >> 4`, `shr4:   mov t2, a`, `        mov a, y`, `        xcn a`, `        and a, #$F0`, `        mov t3, a`, `        mov a, t2`, `        xcn a`, `        and a, #$0F`, `        or a, t3`, `        ret`, ``,
    `cur_inst:       .db 0, 0, 0, 0, 0, 0, 0, 0`, ``);
  // pitch tables
  ins.forEach((n, i) => {
    const smp = samples[n.sample] || samples[0];
    const r = ranges[i] || [60, 60];
    const vals = [];
    for (let k = r[0]; k <= r[1]; k++) {
      const p = Math.round(4096 * noteFreq(k) / (smp ? smp.freq1000 : 2000));
      if (p > 0x3FFF) warnings.push(`instrument ${i} (${n.name}): note ${k} needs pitch $${p.toString(16)}, above $3FFF (4 times the sample's rate): clamped`);
      vals.push(Math.max(0, Math.min(0x3FFF, p)));
    }
    L.push(`; ${n.name}: DSP pitch by note, from note ${r[0]}`, `pitch_${i}:`);
    for (let k = 0; k < vals.length; k += 12) L.push(`        .dw ${vals.slice(k, k + 12).map((v) => hx(v, 4)).join(", ")}`);
  });
  // song
  L.push(``, `; the song: ${rows} rows of 8 channels x (note, instrument, volume)`, `song:`);
  let songBytes = 0;
  for (let r = 0; r < rows; r++) {
    const b = [];
    for (let c = 0; c < 8; c++) {
      const cell = (song.channels[c] || [])[r] || { note: null, inst: 0, vol: null };
      const note = cell.note === null || cell.note === undefined ? 0 : cell.note === -1 ? 1 : Math.max(2, Math.min(127, cell.note));
      b.push(note, Math.min(255, cell.inst || 0), cell.vol === null || cell.vol === undefined ? 0xFF : cell.vol & 15);
    }
    songBytes += 24;
    L.push(`        .db ${b.map((v) => hx(v)).join(", ")}`);
  }
  // samples
  L.push(``, `; the samples, BRR`);
  let sampleBytes = 0;
  samples.forEach((s) => {
    sampleBytes += s.bytes.length;
    if (s.file) L.push(`${s.label}:`, `        .incbin "${s.file}"`);
    else {
      L.push(`${s.label}:`);
      for (let k = 0; k < s.bytes.length; k += 18) L.push(`        .db ${Array.from(s.bytes.slice(k, k + 18), (v) => hx(v)).join(", ")}`);
    }
  });
  L.push(`spc_last:`, `        .endlogical`, `        .p816`, `spc_end:`, `spc_size = spc_end - spc_code`);
  const top = echoOn ? esa << 8 : 0xFFC0;
  L.splice(L.indexOf(`spc_last:`) + 1, 0, `        .assert spc_last <= ${hx(top, 4)}, "the driver runs into the ${echoOn ? "echo buffer" : "top of the sound RAM"}"`);
  const size = 4 * samples.length + 10 * ins.length + songBytes + sampleBytes + 520;
  if (0x200 + size > top) warnings.push(`about ${size} bytes from $0200: more than fits below $${top.toString(16).toUpperCase()}`);
  return { source: L.join("\n") + "\n", size, warnings };
}
