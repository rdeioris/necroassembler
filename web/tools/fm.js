// FM synthesis for the sound tools: register-level emulations of the Yamaha YM2612 (OPN2, the
// Mega Drive's FM chip) and YM3812 (OPL2, the AdLib / Sound Blaster FM chip), plus the patch
// formats and register layouts both tool modules share. No DOM: everything renders under node.
//
// The chips are driven the way a program drives them, by register writes, so a patch editor's
// preview and a tracker's playback go through exactly the bytes the emitted code writes.
//
//   const ym = new Ym2612();
//   ym.write(0, 0x28, 0xF0);            // part (0 = $A04000/1, 1 = $A04002/3), register, value
//   const samples = ym.render(n);       // mono, -1..1, at OPN_RATE
//
// What is modelled, for both chips: phase generators with the real F-number / block / multiple
// arithmetic (and the OPN detune table), the envelope generators with their rate tables (key
// scaling, the attack curve, the exponential attenuation scale: 0.09375 dB steps on the OPN,
// 0.1875 dB on the OPL), total level, key scale level (OPL), sustain level, phase modulation
// between operators with the chips' modulation depth (a full-scale modulator shifts the phase by
// +-4 cycles; feedback by (prev1 + prev2) * 2^(FB-7) cycles), the eight OPN algorithms, the OPL
// waveforms, the LFOs (AM and vibrato / PM), SSG-EG and the YM2612 DAC. Sines are computed in
// floating point rather than through the chips' log-sin / exp ROMs, so the low bits differ.

export const OPN_CLOCK = 7670453;              // NTSC Mega Drive: 53.693175 MHz / 7
export const OPN_RATE = OPN_CLOCK / 144;       // one sample per 144 clocks: ~53267 Hz
export const OPL_CLOCK = 3579545;              // AdLib: 14.31818 MHz / 4
export const OPL_RATE = OPL_CLOCK / 72;        // ~49716 Hz

import { h, row, button, number } from "./ui.js";

const TAU = Math.PI * 2;
// lookup tables: a 4096-step sine and the attenuation curves (2^(-att/64) for the OPN's
// 0.09375 dB steps, 2^(-att/32) for the OPL's 0.1875 dB steps)
const SINE = Float32Array.from({ length: 4096 }, (_, i) => Math.sin(TAU * i / 4096));
const sin1 = (cycles) => SINE[Math.floor(cycles * 4096) & 4095];
const OPN_EXP = Float32Array.from({ length: 1024 }, (_, i) => (i >= 1023 ? 0 : Math.pow(2, -i / 64)));
const OPL_EXP = Float32Array.from({ length: 512 }, (_, i) => (i >= 511 ? 0 : Math.pow(2, -i / 32)));

// ---------------------------------------------------------------- envelope rate tables
// Both chips advance their envelopes by a pattern of increments chosen by the rate (0-63):
// below rate 48 the pattern is applied every 2^shift envelope clocks; from 48 up every clock
// with larger steps.
const LOW_PATTERNS = [[0, 1, 0, 1, 0, 1, 0, 1], [0, 1, 0, 1, 1, 1, 0, 1], [0, 1, 1, 1, 0, 1, 1, 1], [0, 1, 1, 1, 1, 1, 1, 1]];
const HIGH_PATTERNS = [[1, 1, 1, 1, 1, 1, 1, 1], [1, 1, 1, 2, 1, 1, 1, 2], [1, 2, 1, 2, 1, 2, 1, 2], [1, 2, 2, 2, 1, 2, 2, 2]];

function egTables(shiftTop, zeroBelow) {
  const inc = [], shift = [];
  for (let r = 0; r < 64; r++) {
    if (r < zeroBelow) { inc.push([0, 0, 0, 0, 0, 0, 0, 0]); shift.push(0); continue; }
    if (r < 48) { inc.push(LOW_PATTERNS[r & 3]); shift.push(Math.max(0, shiftTop - (r >> 2))); continue; }
    if (r >= 60) { inc.push([8, 8, 8, 8, 8, 8, 8, 8]); shift.push(0); continue; }
    const m = 1 << ((r >> 2) - 12);
    inc.push(HIGH_PATTERNS[r & 3].map((v) => v * m)); shift.push(0);
  }
  return { inc, shift };
}
// OPN: the envelope clock is a third of the sample rate; rates 0 and 1 never move.
const OPN_EG = egTables(11, 2);
// OPL: the envelope advances every sample; rates 0-3 never move.
const OPL_EG = egTables(12, 4);

const ATTACK = 0, DECAY = 1, SUSTAIN = 2, RELEASE = 3, OFF = 4;

// ======================================================================== YM2612 (OPN2)

// Detune: phase increment offsets by key code (YM2151 / YM2612 data), for DT 1-3; DT 5-7 negate.
const DT_TAB = [
  new Array(32).fill(0),
  [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7],
  [1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 16, 16, 16],
  [2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 20, 22, 22, 22, 22],
];
// key code = block << 2 | this table indexed by the F-number's top 4 bits
const FK_TABLE = [0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 3, 3, 3, 3, 3, 3];
export const OPN_LFO_HZ = [3.98, 5.56, 6.02, 6.37, 6.88, 9.63, 48.1, 72.2];
const OPN_FMS_CENTS = [0, 3.4, 6.7, 10, 14, 20, 40, 80];
const OPN_AMS_SHIFT = [8, 3, 1, 0];               // LFO AM (0..126) >> shift: 0, 1.4, 5.9, 11.8 dB

/** Register offsets of slots S1..S4 within a channel's block: $30 S1, $34 S3, $38 S2, $3C S4. */
export const OPN_SLOT_OFFSET = [0, 8, 4, 12];
/** Key-on ($28) bit of each slot: bit 4 S1, 5 S2, 6 S3, 7 S4. */
export const OPN_SLOT_KEY = [0x10, 0x20, 0x40, 0x80];

/**
 * The eight algorithms in slot terms (S1..S4 as 1..4): which slots modulate which, and the
 * carriers (the slots heard). S1 always has the feedback loop. pos: a layout for diagrams.
 */
export const OPN_ALGORITHMS = [
  { edges: [[1, 2], [2, 3], [3, 4]], carriers: [4], pos: { 1: [0, 0], 2: [1, 0], 3: [2, 0], 4: [3, 0] } },
  { edges: [[1, 3], [2, 3], [3, 4]], carriers: [4], pos: { 1: [0, 0], 2: [0, 1], 3: [1, 0.5], 4: [2, 0.5] } },
  { edges: [[1, 4], [2, 3], [3, 4]], carriers: [4], pos: { 1: [1, 0], 2: [0, 1], 3: [1, 1], 4: [2, 0.5] } },
  { edges: [[1, 2], [2, 4], [3, 4]], carriers: [4], pos: { 1: [0, 0], 2: [1, 0], 3: [1, 1], 4: [2, 0.5] } },
  { edges: [[1, 2], [3, 4]], carriers: [2, 4], pos: { 1: [0, 0], 2: [1, 0], 3: [0, 1], 4: [1, 1] } },
  { edges: [[1, 2], [1, 3], [1, 4]], carriers: [2, 3, 4], pos: { 1: [0, 1], 2: [1, 0], 3: [1, 1], 4: [1, 2] } },
  { edges: [[1, 2]], carriers: [2, 3, 4], pos: { 1: [0, 0], 2: [1, 0], 3: [1, 1], 4: [1, 2] } },
  { edges: [], carriers: [1, 2, 3, 4], pos: { 1: [0, 0], 2: [0, 1], 3: [0, 2], 4: [0, 3] } },
];

class OpnSlot {
  constructor() {
    this.dt = 0; this.mul = 0; this.tl = 127; this.ks = 0; this.ar = 0; this.am = 0;
    this.d1r = 0; this.d2r = 0; this.sl = 0; this.rr = 0; this.ssg = 0;
    this.phase = 0; this.inc = 0; this.att = 1023; this.state = OFF; this.key = false; this.ssgn = 0;
    this.out = 0;
  }
}

class OpnChannel {
  constructor() {
    this.slots = [new OpnSlot(), new OpnSlot(), new OpnSlot(), new OpnSlot()];
    this.fnum = 0; this.block = 0; this.latch = 0; this.kc = 0;
    this.alg = 0; this.fb = 0; this.ams = 0; this.fms = 0; this.l = 1; this.r = 1;
    this.fb1 = 0; this.fb2 = 0;
  }
}

export class Ym2612 {
  constructor({ gain = 0.3 } = {}) {
    this.ch = Array.from({ length: 6 }, () => new OpnChannel());
    this.lfoOn = false; this.lfoFreq = 0; this.lfoPhase = 0;
    this.dac = 0x80; this.dacOn = false;
    this.egDiv = 0; this.egCnt = 1;
    this.gain = gain;
    this.rate = OPN_RATE;
  }

  /** part 0: registers through $A04000/$A04001 (channels 1-3 and the globals); 1: $A04002/3. */
  write(part, reg, val) {
    reg &= 0xFF; val &= 0xFF;
    if (part === 0 && reg < 0x30) {
      if (reg === 0x22) { this.lfoOn = !!(val & 8); this.lfoFreq = val & 7; if (!this.lfoOn) this.lfoPhase = 0; }
      else if (reg === 0x28) {
        const c = val & 7;
        if ((c & 3) === 3) return;
        const ch = this.ch[(c & 3) + (c & 4 ? 3 : 0)];
        ch.slots.forEach((s, i) => this.key(ch, s, !!(val & OPN_SLOT_KEY[i])));
      } else if (reg === 0x2A) this.dac = val;
      else if (reg === 0x2B) this.dacOn = !!(val & 0x80);
      return;
    }
    const c = reg & 3;
    if (c === 3) return;
    const ch = this.ch[c + part * 3];
    if (reg >= 0x30 && reg < 0xA0) {
      const s = ch.slots[[0, 2, 1, 3][(reg >> 2) & 3]];
      switch (reg & 0xF0) {
        case 0x30: s.dt = (val >> 4) & 7; s.mul = val & 15; break;
        case 0x40: s.tl = val & 0x7F; break;
        case 0x50: s.ks = val >> 6; s.ar = val & 31; break;
        case 0x60: s.am = val >> 7; s.d1r = val & 31; break;
        case 0x70: s.d2r = val & 31; break;
        case 0x80: s.sl = val >> 4; s.rr = val & 15; break;
        case 0x90: s.ssg = val & 15; break;
      }
      this.updateInc(ch);
    } else if (reg >= 0xA0 && reg <= 0xA2) {
      ch.fnum = ((ch.latch & 7) << 8) | val; ch.block = (ch.latch >> 3) & 7;
      ch.kc = (ch.block << 2) | FK_TABLE[ch.fnum >> 7];
      this.updateInc(ch);
    } else if (reg >= 0xA4 && reg <= 0xA6) ch.latch = val;
    else if (reg >= 0xB0 && reg <= 0xB2) { ch.alg = val & 7; ch.fb = (val >> 3) & 7; }
    else if (reg >= 0xB4 && reg <= 0xB6) { ch.l = (val >> 7) & 1; ch.r = (val >> 6) & 1; ch.ams = (val >> 4) & 3; ch.fms = val & 7; }
  }

  /** Several writes: [[part, reg, val]]. */
  writes(list) { for (const [p, r, v] of list) this.write(p, r, v); }

  updateInc(ch) {
    for (const s of ch.slots) {
      let dt = DT_TAB[s.dt & 3][ch.kc];
      if (s.dt & 4) dt = -dt;
      const base = Math.max(0, ((ch.fnum << ch.block) >> 1) + dt) & 0x1FFFF;
      s.inc = (s.mul ? base * s.mul : base / 2) / 1048576;    // 20-bit phase, in cycles a sample
    }
  }

  key(ch, s, on) {
    if (on && !s.key) {
      s.phase = 0; s.ssgn = 0;
      const ks = ch.kc >> (3 - s.ks);
      if (s.ar && 2 * s.ar + ks >= 62) { s.att = 0; s.state = DECAY; } else s.state = ATTACK;
    } else if (!on && s.key) {
      if ((s.ssg & 8) && s.state !== RELEASE && (s.ssgn ^ (s.ssg & 4))) s.att = (0x200 - s.att) & 0x3FF;
      s.state = RELEASE;
    }
    s.key = on;
  }

  rateOf(ch, s, r, rr = false) {
    const ks = ch.kc >> (3 - s.ks);
    if (rr) return Math.min(63, 4 * r + 2 + ks);          // RR is 4 bits: 2 * (2 * RR + 1)
    return r ? Math.min(63, 2 * r + ks) : 0;
  }

  envelope(ch, s) {
    // SSG-EG: the envelope loops (or holds, alternates, inverts) once it passes $200
    if ((s.ssg & 8) && s.att >= 0x200 && s.state !== RELEASE && s.state !== OFF) {
      if (s.ssg & 1) {
        if (s.ssg & 2) s.ssgn = 4;
        if (s.state !== ATTACK && !(s.ssgn ^ (s.ssg & 4))) s.att = 0x3FF;
      } else {
        if (s.ssg & 2) s.ssgn ^= 4; else s.phase = 0;
        if (s.state !== ATTACK) {
          if (this.rateOf(ch, s, s.ar) < 62) s.state = ATTACK; else { s.att = 0; s.state = DECAY; }
        }
      }
    }
    let rate;
    switch (s.state) {
      case ATTACK: rate = this.rateOf(ch, s, s.ar); break;
      case DECAY: rate = this.rateOf(ch, s, s.d1r); break;
      case SUSTAIN: rate = this.rateOf(ch, s, s.d2r); break;
      case RELEASE: rate = this.rateOf(ch, s, s.rr, true); break;
      default: return;
    }
    const sh = OPN_EG.shift[rate];
    if (this.egCnt & ((1 << sh) - 1)) return;
    const inc = OPN_EG.inc[rate][(this.egCnt >> sh) & 7];
    const ssg = s.ssg & 8;
    const sl = s.sl === 15 ? 0x3E0 : s.sl << 5;
    switch (s.state) {
      case ATTACK:
        if (rate >= 62) s.att = 0;
        else s.att += (~s.att * inc) >> 4;
        if (s.att <= 0) { s.att = 0; s.state = DECAY; }
        break;
      case DECAY:
        if (ssg) { if (s.att < 0x200) s.att += 4 * inc; } else s.att += inc;
        if (s.att >= sl) s.state = SUSTAIN;
        break;
      case SUSTAIN:
        if (ssg) { if (s.att < 0x200) s.att += 4 * inc; } else s.att += inc;
        break;
      case RELEASE:
        if (ssg) { if (s.att < 0x200) s.att += 4 * inc; if (s.att >= 0x200) { s.att = 0x3FF; s.state = OFF; } }
        else s.att += inc;
        break;
    }
    if (s.att >= 0x3FF) { s.att = 0x3FF; if (s.state === RELEASE) s.state = OFF; }
  }

  /** One sample (mono, -1..1). */
  sample() {
    // LFO: a triangle for AM (0..126, inverted) and one for PM (-1..1)
    let lfoAm = 0, lfoPm = 0;
    if (this.lfoOn) {
      this.lfoPhase = (this.lfoPhase + OPN_LFO_HZ[this.lfoFreq] / this.rate) % 1;
      const p = this.lfoPhase;
      lfoAm = Math.round(p < 0.5 ? 126 - p * 2 * 126 : (p - 0.5) * 2 * 126);
      lfoPm = p < 0.25 ? p * 4 : p < 0.75 ? 2 - p * 4 : p * 4 - 4;
    }
    if (++this.egDiv === 3) {
      this.egDiv = 0;
      this.egCnt = (this.egCnt + 1) & 0xFFF;
      for (const ch of this.ch) for (const s of ch.slots) this.envelope(ch, s);
    }
    let mix = 0;
    for (let c = 0; c < 6; c++) {
      const ch = this.ch[c];
      if (c === 5 && this.dacOn) { mix += ((this.dac - 128) / 128) * (ch.l + ch.r) / 2; continue; }
      if (ch.slots[0].state === OFF && ch.slots[1].state === OFF && ch.slots[2].state === OFF && ch.slots[3].state === OFF) { ch.fb1 = ch.fb2 = 0; continue; }
      const pm = this.lfoOn && ch.fms ? Math.pow(2, OPN_FMS_CENTS[ch.fms] * lfoPm / 1200) : 1;
      const am = this.lfoOn ? lfoAm >> OPN_AMS_SHIFT[ch.ams] : 0;
      const [s1, s2, s3, s4] = ch.slots;
      const op = (s, mod) => {
        s.phase = (s.phase + s.inc * pm) % 1;
        let att = s.att;
        if ((s.ssg & 8) && (s.ssgn ^ (s.ssg & 4)) && s.state !== RELEASE && s.state !== OFF) att = (0x200 - att) & 0x3FF;
        const tot = att + (s.tl << 3) + (s.am ? am : 0);
        s.out = tot >= 1023 ? 0 : sin1(s.phase + mod) * OPN_EXP[tot];
        return s.out;
      };
      const fbm = ch.fb ? (ch.fb1 + ch.fb2) * Math.pow(2, ch.fb - 7) : 0;
      const o1 = op(s1, fbm);
      ch.fb2 = ch.fb1; ch.fb1 = o1;
      let out;
      switch (ch.alg) {
        case 0: out = op(s4, 4 * op(s3, 4 * op(s2, 4 * o1))); break;
        case 1: { const o2 = op(s2, 0); out = op(s4, 4 * op(s3, 4 * (o1 + o2))); break; }
        case 2: { const o3 = op(s3, 4 * op(s2, 0)); out = op(s4, 4 * (o1 + o3)); break; }
        case 3: { const o2 = op(s2, 4 * o1); const o3 = op(s3, 0); out = op(s4, 4 * (o2 + o3)); break; }
        case 4: { const o2 = op(s2, 4 * o1); const o3 = op(s3, 0); out = o2 + op(s4, 4 * o3); break; }
        case 5: out = op(s2, 4 * o1) + op(s3, 4 * o1) + op(s4, 4 * o1); break;
        case 6: out = op(s2, 4 * o1) + op(s3, 0) + op(s4, 0); break;
        default: out = o1 + op(s2, 0) + op(s3, 0) + op(s4, 0); break;
      }
      out = Math.max(-1, Math.min(1, out));            // the channel accumulator clips
      mix += out * (ch.l + ch.r) / 2;
    }
    return mix * this.gain;
  }

  /** n samples at OPN_RATE. */
  render(n) {
    const out = new Float32Array(Math.max(0, Math.round(n)));
    for (let i = 0; i < out.length; i++) out[i] = this.sample();
    return out;
  }
}

/** F-number and block for a frequency on the YM2612 (11-bit F-number, as high as fits). */
export function opnFnum(freq, rate = OPN_RATE) {
  // freq = fnum * 2^(block-1) * rate / 2^20
  for (let block = 0; block < 8; block++) {
    const f = Math.round(freq * Math.pow(2, 21 - block) / rate);
    if (f <= 2047) return { fnum: f, block };
  }
  return { fnum: 2047, block: 7 };
}
/** The frequency a YM2612 F-number and block play. */
export const opnFreq = (fnum, block, rate = OPN_RATE) => fnum * Math.pow(2, block - 1) * rate / 1048576;

// ------------------------------------------------------------------- OPN patches

/**
 * A YM2612 patch. ops are slots S1..S4 (the register order is S1, S3, S2, S4). lfo: 0 off,
 * 1-8 the LFO frequency + 1 (register $22 is global; it is written with the patch).
 */
export function defaultOpnPatch(name = "patch") {
  const op = (tl, mul) => ({ dt: 0, mul, tl, rs: 0, ar: 31, am: 0, d1r: 8, d2r: 2, d1l: 3, rr: 7, ssg: 0 });
  return { name, alg: 4, fb: 5, ams: 0, fms: 0, lfo: 0, pan: 3, ops: [op(30, 1), op(0, 1), op(30, 2), op(0, 1)] };
}

const clampTo = (v, max) => Math.max(0, Math.min(max, v | 0));

/** Normalises a patch (any missing or out-of-range field) in place, and returns it. */
export function fixOpnPatch(p) {
  const d = defaultOpnPatch();
  for (const k of ["alg", "fb", "ams", "fms", "lfo", "pan"]) p[k] = clampTo(p[k] ?? d[k], { alg: 7, fb: 7, ams: 3, fms: 7, lfo: 8, pan: 3 }[k]);
  p.name = String(p.name ?? "patch");
  p.ops = [0, 1, 2, 3].map((i) => {
    const o = (p.ops || [])[i] || d.ops[i];
    const lim = { dt: 7, mul: 15, tl: 127, rs: 3, ar: 31, am: 1, d1r: 31, d2r: 31, d1l: 15, rr: 15, ssg: 15 };
    return Object.fromEntries(Object.entries(lim).map(([k, m]) => [k, clampTo(o[k] ?? d.ops[i][k], m)]));
  });
  return p;
}

/**
 * The register writes that set a patch on channel ch (0-5): [[part, reg, value]] for $30-$9E
 * (28 slot registers, in register order) then $B0 and $B4. tlAdd raises the carriers' TL.
 */
export function opnPatchRegs(p, ch = 0, { tlAdd = 0 } = {}) {
  const part = ch >= 3 ? 1 : 0, c = ch % 3, out = [];
  const carriers = OPN_ALGORITHMS[p.alg].carriers;
  for (let base = 0x30; base <= 0x90; base += 0x10) {
    for (const off of [0, 4, 8, 12]) {
      const si = OPN_SLOT_OFFSET.indexOf(off), o = p.ops[si];
      const tl = carriers.includes(si + 1) ? Math.min(127, o.tl + tlAdd) : o.tl;
      const v = {
        0x30: ((o.dt & 7) << 4) | (o.mul & 15),
        0x40: tl & 0x7F,
        0x50: ((o.rs & 3) << 6) | (o.ar & 31),
        0x60: ((o.am & 1) << 7) | (o.d1r & 31),
        0x70: o.d2r & 31,
        0x80: ((o.d1l & 15) << 4) | (o.rr & 15),
        0x90: o.ssg & 8 ? o.ssg & 15 : 0,
      }[base];
      out.push([part, base + off + c, v]);
    }
  }
  out.push([part, 0xB0 + c, ((p.fb & 7) << 3) | (p.alg & 7)]);
  out.push([part, 0xB4 + c, ((p.pan ?? 3) << 6) | ((p.ams & 3) << 4) | (p.fms & 7)]);
  return out;
}

/** Register $22 for a patch's LFO setting. */
export const opnLfoReg = (p) => (p.lfo ? 0x08 | ((p.lfo - 1) & 7) : 0);

/** The $28 channel code: 0-2 for channels 1-3, 4-6 for 4-6. */
export const opnKeyChannel = (ch) => (ch < 3 ? ch : ch + 1);

/** Writes that play a MIDI note on channel ch (F-number then key on). */
export function opnNoteRegs(ch, midi, a4 = 440) {
  const { fnum, block } = opnFnum(a4 * Math.pow(2, (midi - 69) / 12));
  const part = ch >= 3 ? 1 : 0, c = ch % 3;
  return [[part, 0xA4 + c, (block << 3) | (fnum >> 8)], [part, 0xA0 + c, fnum & 0xFF], [0, 0x28, 0xF0 | opnKeyChannel(ch)]];
}

// TFI (TFM Music Maker): alg, fb, then for S1, S3, S2, S4: mul, dt (3 = none, 0-6 = -3..+3),
// tl, rs, ar, dr, sr, rr, sl, ssg-eg. 42 bytes.
const TFI_ORDER = [0, 2, 1, 3];
const dtFromCentred = (v) => [7, 6, 5, 0, 1, 2, 3, 4][v & 7];   // -3..+3 (3 = 0) -> register DT
const dtToCentred = (v) => [3, 4, 5, 6, 3, 2, 1, 0][v & 7];

export function parseTfi(bytes, name = "tfi") {
  if (bytes.length < 42) throw new Error("a TFI file is 42 bytes");
  const p = defaultOpnPatch(name);
  p.alg = bytes[0] & 7; p.fb = bytes[1] & 7;
  TFI_ORDER.forEach((si, k) => {
    const b = bytes.subarray(2 + k * 10, 12 + k * 10);
    p.ops[si] = { mul: b[0] & 15, dt: dtFromCentred(b[1]), tl: b[2] & 127, rs: b[3] & 3, ar: b[4] & 31, d1r: b[5] & 31, d2r: b[6] & 31, rr: b[7] & 15, d1l: b[8] & 15, ssg: b[9] & 8 ? b[9] & 15 : 0, am: 0 };
  });
  return fixOpnPatch(p);
}

export function makeTfi(p) {
  const out = new Uint8Array(42);
  out[0] = p.alg; out[1] = p.fb;
  TFI_ORDER.forEach((si, k) => {
    const o = p.ops[si];
    out.set([o.mul, dtToCentred(o.dt), o.tl, o.rs, o.ar, o.d1r, o.d2r, o.rr, o.d1l, o.ssg & 8 ? o.ssg & 15 : 0], 2 + k * 10);
  });
  return out;
}

// DMP (DefleMask): version, [system (version >= 10?: 2 = Genesis)], mode (1 = FM),
// [operator count for old versions], FMS, FB, ALG, AMS, then for S1, S3, S2, S4: mul, tl, ar, dr,
// sl, rr, am, rs, dt (3 = none, as TFI; YM2151 files put DT2 in the high bits), d2r, ssg-eg.
export function parseDmp(bytes, name = "dmp") {
  const ver = bytes[0];
  let o = ver >= 10 ? 2 : 1;                 // skip the system byte
  if (bytes[o] !== 1) throw new Error("this DMP is not an FM instrument");
  o++;
  const left = bytes.length - o;
  if (left === 49) o++;                      // older files: an operator count byte
  else if (left < 48) throw new Error("DMP file too short");
  const p = defaultOpnPatch(name);
  p.fms = bytes[o] & 7; p.fb = bytes[o + 1] & 7; p.alg = bytes[o + 2] & 7; p.ams = bytes[o + 3] & 3;
  o += 4;
  TFI_ORDER.forEach((si, k) => {
    const b = bytes.subarray(o + k * 11, o + k * 11 + 11);
    p.ops[si] = { mul: b[0] & 15, tl: b[1] & 127, ar: b[2] & 31, d1r: b[3] & 31, d1l: b[4] & 15, rr: b[5] & 15, am: b[6] & 1, rs: b[7] & 3, dt: dtFromCentred(b[8] & 7), d2r: b[9] & 31, ssg: b[10] & 8 ? b[10] & 15 : 0 };
  });
  return fixOpnPatch(p);
}

/** A patch played on a YM2612: { samples, rate }. notes: MIDI notes (a chord uses channels 0..). */
export function renderOpnPatch(p, notes = [60], { hold = 0.6, release = 0.5, a4 = 440 } = {}) {
  const ym = new Ym2612({ gain: 0.5 / Math.max(1, Math.sqrt(notes.length)) });
  ym.write(0, 0x22, opnLfoReg(p)); ym.write(0, 0x27, 0); ym.write(0, 0x2B, 0);
  notes.slice(0, 6).forEach((n, ch) => { ym.writes(opnPatchRegs(p, ch)); ym.writes(opnNoteRegs(ch, n, a4)); });
  const a = ym.render(hold * OPN_RATE);
  notes.slice(0, 6).forEach((n, ch) => ym.write(0, 0x28, opnKeyChannel(ch)));
  const b = ym.render(release * OPN_RATE);
  const samples = new Float32Array(a.length + b.length);
  samples.set(a); samples.set(b, a.length);
  return { samples, rate: OPN_RATE };
}

// ======================================================================== YM3812 (OPL2)

const OPL_MUL2 = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];   // MULT x 2
const KSL_ROM = [0, 32, 40, 45, 48, 51, 53, 55, 56, 58, 59, 60, 61, 62, 63, 64];
const KSL_SHIFT = [8, 1, 2, 0];              // KSL 0: none, 1: 3 dB/oct, 2: 1.5 dB/oct, 3: 6 dB/oct
/** Register offsets of each channel's modulator; its carrier is 3 above. */
export const OPL_SLOT = [0, 1, 2, 8, 9, 10, 16, 17, 18];

class OplOp {
  constructor() {
    this.am = 0; this.vib = 0; this.egt = 0; this.ksr = 0; this.mul = 0; this.ksl = 0; this.tl = 63;
    this.ar = 0; this.dr = 0; this.sl = 0; this.rr = 0; this.ws = 0;
    this.phase = 0; this.inc = 0; this.att = 511; this.state = OFF; this.out = 0; this.kslAtt = 0;
  }
}

export class Opl2 {
  constructor({ gain = 0.3 } = {}) {
    this.ch = Array.from({ length: 9 }, () => ({ ops: [new OplOp(), new OplOp()], fnum: 0, block: 0, key: false, fb: 0, cnt: 0, fb1: 0, fb2: 0 }));
    this.wse = false; this.nts = 0; this.dam = 0; this.dvb = 0;
    this.egCnt = 0; this.lfoAm = 0; this.lfoVib = 0; this.t = 0;
    this.gain = gain;
    this.rate = OPL_RATE;
  }

  opAt(off) {
    const c = OPL_SLOT.findIndex((s) => s === off || s + 3 === off);
    if (c < 0) return null;
    return [this.ch[c], this.ch[c].ops[off === OPL_SLOT[c] ? 0 : 1]];
  }

  write(reg, val) {
    reg &= 0xFF; val &= 0xFF;
    if (reg === 0x01) { this.wse = !!(val & 0x20); return; }
    if (reg === 0x08) { this.nts = (val >> 6) & 1; return; }
    if (reg === 0xBD) { this.dam = val >> 7; this.dvb = (val >> 6) & 1; return; }
    if (reg >= 0xA0 && reg <= 0xA8) { const ch = this.ch[reg - 0xA0]; ch.fnum = (ch.fnum & 0x300) | val; this.updateCh(ch); return; }
    if (reg >= 0xB0 && reg <= 0xB8) {
      const ch = this.ch[reg - 0xB0];
      ch.fnum = (ch.fnum & 0xFF) | ((val & 3) << 8); ch.block = (val >> 2) & 7;
      const key = !!(val & 0x20);
      if (key && !ch.key) for (const o of ch.ops) { o.phase = 0; o.state = ATTACK; if (o.ar === 15) { o.att = 0; o.state = DECAY; } }
      if (!key && ch.key) for (const o of ch.ops) if (o.state !== OFF) o.state = RELEASE;
      ch.key = key;
      this.updateCh(ch);
      return;
    }
    if (reg >= 0xC0 && reg <= 0xC8) { const ch = this.ch[reg - 0xC0]; ch.fb = (val >> 1) & 7; ch.cnt = val & 1; return; }
    const at = this.opAt(reg & 0x1F);
    if (!at || reg < 0x20) return;
    const [ch, o] = at;
    switch (reg & 0xE0) {
      case 0x20: o.am = val >> 7; o.vib = (val >> 6) & 1; o.egt = (val >> 5) & 1; o.ksr = (val >> 4) & 1; o.mul = val & 15; break;
      case 0x40: o.ksl = val >> 6; o.tl = val & 63; break;
      case 0x60: o.ar = val >> 4; o.dr = val & 15; break;
      case 0x80: o.sl = val >> 4; o.rr = val & 15; break;
      case 0xE0: o.ws = val & 3; break;
      default: return;
    }
    this.updateCh(ch);
  }

  writes(list) { for (const [r, v] of list) this.write(r, v); }

  updateCh(ch) {
    let ksl = (KSL_ROM[ch.fnum >> 6] << 2) - ((8 - ch.block) << 5);
    if (ksl < 0) ksl = 0;
    for (const o of ch.ops) {
      o.inc = ((ch.fnum << ch.block) * OPL_MUL2[o.mul] / 2) / 1048576;   // cycles a sample
      o.kslAtt = o.ksl ? ksl >> KSL_SHIFT[o.ksl] : 0;
    }
  }

  ksn(ch) { return (ch.block << 1) | ((ch.fnum >> (this.nts ? 8 : 9)) & 1); }

  envelope(ch, o) {
    const rof = o.ksr ? this.ksn(ch) : this.ksn(ch) >> 2;
    const rateOf = (r) => (r ? Math.min(63, 4 * r + rof) : 0);
    let rate;
    switch (o.state) {
      case ATTACK: rate = rateOf(o.ar); break;
      case DECAY: rate = rateOf(o.dr); break;
      case SUSTAIN: if (o.egt) return; rate = rateOf(o.rr); break;   // percussive: keep releasing
      case RELEASE: rate = rateOf(o.rr); break;
      default: return;
    }
    const sh = OPL_EG.shift[rate];
    if (this.egCnt & ((1 << sh) - 1)) return;
    const inc = OPL_EG.inc[rate][(this.egCnt >> sh) & 7];
    const sl = o.sl === 15 ? 0x1F0 : o.sl << 4;
    if (o.state === ATTACK) {
      if (rate >= 60) o.att = 0; else o.att += (~o.att * inc) >> 3;
      if (o.att <= 0) { o.att = 0; o.state = DECAY; }
    } else {
      o.att += inc;
      if (o.state === DECAY && o.att >= sl) o.state = SUSTAIN;
      if (o.att >= 511) { o.att = 511; if (o.state === RELEASE || o.state === SUSTAIN) o.state = OFF; }
    }
  }

  wave(o, ph) {
    const p = ph - Math.floor(ph), s = sin1(p);
    switch (this.wse ? o.ws : 0) {
      case 1: return p < 0.5 ? s : 0;                          // half sine
      case 2: return Math.abs(s);                              // absolute sine
      case 3: return (p % 0.5) < 0.25 ? Math.abs(s) : 0;       // pulse (quarter) sine
      default: return s;
    }
  }

  sample() {
    this.t++;
    // tremolo: 3.7 Hz triangle, 0..105 >> (4.8 dB: 2, 1 dB: 4); vibrato 6.1 Hz, 7 or 14 cents
    const tp = (this.t * 3.7 / this.rate) % 1;
    const trem = Math.round(105 * (tp < 0.5 ? tp * 2 : 2 - tp * 2)) >> (this.dam ? 2 : 4);
    const vp = (this.t * 6.1 / this.rate) % 1;
    const vib = Math.pow(2, (this.dvb ? 14 : 7) * Math.sin(TAU * vp) / 1200);
    this.egCnt = (this.egCnt + 1) & 0x1FFF;
    let mix = 0;
    for (const ch of this.ch) {
      for (const o of ch.ops) this.envelope(ch, o);
      if (ch.ops[0].state === OFF && ch.ops[1].state === OFF) { ch.fb1 = ch.fb2 = 0; continue; }
      const op = (o, mod) => {
        o.phase = (o.phase + o.inc * (o.vib ? vib : 1)) % 1;
        const tot = o.att + (o.tl << 2) + o.kslAtt + (o.am ? trem : 0);
        o.out = tot >= 511 ? 0 : this.wave(o, o.phase + mod) * OPL_EXP[tot];
        return o.out;
      };
      const [m, c] = ch.ops;
      const fbm = ch.fb ? (ch.fb1 + ch.fb2) * Math.pow(2, ch.fb - 7) : 0;
      const o1 = op(m, fbm);
      ch.fb2 = ch.fb1; ch.fb1 = o1;
      mix += ch.cnt ? o1 + op(c, 0) : op(c, 4 * o1);
    }
    return Math.max(-1, Math.min(1, mix * this.gain));
  }

  render(n) {
    const out = new Float32Array(Math.max(0, Math.round(n)));
    for (let i = 0; i < out.length; i++) out[i] = this.sample();
    return out;
  }
}

/** F-number (10 bits) and block for a frequency on the OPL2: freq = fnum * rate * 2^(block-20). */
export function oplFnum(freq, rate = OPL_RATE) {
  for (let block = 0; block < 8; block++) {
    const f = Math.round(freq * Math.pow(2, 20 - block) / rate);
    if (f <= 1023) return { fnum: f, block };
  }
  return { fnum: 1023, block: 7 };
}
export const oplFreq = (fnum, block, rate = OPL_RATE) => fnum * rate * Math.pow(2, block - 20);

// ------------------------------------------------------------------- OPL patches

/** An OPL2 patch: ops [modulator, carrier]; cnt 0 = FM (mod -> car), 1 = additive. */
export function defaultOplPatch(name = "patch") {
  return {
    name, fb: 4, cnt: 0,
    ops: [
      { am: 0, vib: 0, egt: 1, ksr: 0, mul: 1, ksl: 1, tl: 24, ar: 15, dr: 4, sl: 4, rr: 6, ws: 0 },
      { am: 0, vib: 0, egt: 1, ksr: 0, mul: 1, ksl: 0, tl: 0, ar: 15, dr: 3, sl: 3, rr: 6, ws: 0 },
    ],
  };
}

export function fixOplPatch(p) {
  const d = defaultOplPatch();
  p.name = String(p.name ?? "patch");
  p.fb = clampTo(p.fb ?? d.fb, 7); p.cnt = clampTo(p.cnt ?? d.cnt, 1);
  const lim = { am: 1, vib: 1, egt: 1, ksr: 1, mul: 15, ksl: 3, tl: 63, ar: 15, dr: 15, sl: 15, rr: 15, ws: 3 };
  p.ops = [0, 1].map((i) => { const o = (p.ops || [])[i] || d.ops[i]; return Object.fromEntries(Object.entries(lim).map(([k, m]) => [k, clampTo(o[k] ?? d.ops[i][k], m)])); });
  return p;
}

/** A patch's 11 register values in SBI / AdLib order: $20 mod, $20 car, $40 m, c, $60 m, c, $80 m, c, $E0 m, c, $C0. */
export function oplPatchBytes(p, { tlAdd = 0 } = {}) {
  const [m, c] = p.ops;
  const r20 = (o) => (o.am << 7) | (o.vib << 6) | (o.egt << 5) | (o.ksr << 4) | o.mul;
  const r40 = (o, add) => (o.ksl << 6) | Math.min(63, o.tl + add);
  const r60 = (o) => (o.ar << 4) | o.dr;
  const r80 = (o) => (o.sl << 4) | o.rr;
  return [r20(m), r20(c), r40(m, p.cnt ? tlAdd : 0), r40(c, tlAdd), r60(m), r60(c), r80(m), r80(c), m.ws, c.ws, (p.fb << 1) | p.cnt];
}

/** The register writes that set a patch on channel ch (0-8): [[reg, value]]. */
export function oplPatchRegs(p, ch = 0, opts = {}) {
  const b = oplPatchBytes(p, opts), s = OPL_SLOT[ch];
  return [[0x20 + s, b[0]], [0x23 + s, b[1]], [0x40 + s, b[2]], [0x43 + s, b[3]], [0x60 + s, b[4]], [0x63 + s, b[5]],
    [0x80 + s, b[6]], [0x83 + s, b[7]], [0xE0 + s, b[8]], [0xE3 + s, b[9]], [0xC0 + ch, b[10]]];
}

export function patchFromOplBytes(b, name = "patch") {
  const op = (r20, r40, r60, r80, ws) => ({ am: r20 >> 7, vib: (r20 >> 6) & 1, egt: (r20 >> 5) & 1, ksr: (r20 >> 4) & 1, mul: r20 & 15, ksl: r40 >> 6, tl: r40 & 63, ar: r60 >> 4, dr: r60 & 15, sl: r80 >> 4, rr: r80 & 15, ws: ws & 3 });
  return fixOplPatch({ name, fb: (b[10] >> 1) & 7, cnt: b[10] & 1, ops: [op(b[0], b[2], b[4], b[6], b[8]), op(b[1], b[3], b[5], b[7], b[9])] });
}

/** Writes that play a MIDI note on an OPL2 channel: [[reg, value]] ($A0 then $B0 with key on). */
export function oplNoteRegs(ch, midi, a4 = 440) {
  const { fnum, block } = oplFnum(a4 * Math.pow(2, (midi - 69) / 12));
  return [[0xA0 + ch, fnum & 0xFF], [0xB0 + ch, 0x20 | (block << 2) | (fnum >> 8)]];
}

// SBI: "SBI" 1Ah, a 32-byte name, then the 11 register bytes (padded to 16).
export function parseSbi(bytes) {
  if (bytes.length < 47 || String.fromCharCode(bytes[0], bytes[1], bytes[2]) !== "SBI") throw new Error("not an SBI file");
  let name = "";
  for (let i = 4; i < 36 && bytes[i]; i++) name += String.fromCharCode(bytes[i]);
  return patchFromOplBytes(bytes.subarray(36, 47), name.trim() || "sbi");
}

export function makeSbi(p) {
  const out = new Uint8Array(52);
  out.set([0x53, 0x42, 0x49, 0x1A]);
  for (let i = 0; i < Math.min(31, p.name.length); i++) out[4 + i] = p.name.charCodeAt(i) & 0x7F;
  out.set(oplPatchBytes(p), 36);
  return out;
}

/** A patch played on an OPL2: { samples, rate }. */
export function renderOplPatch(p, notes = [60], { hold = 0.6, release = 0.5, a4 = 440, dam = 0, dvb = 0 } = {}) {
  const opl = new Opl2({ gain: 0.5 / Math.max(1, Math.sqrt(notes.length)) });
  opl.write(0x01, 0x20); opl.write(0xBD, (dam << 7) | (dvb << 6));
  notes.slice(0, 9).forEach((n, ch) => { opl.writes(oplPatchRegs(p, ch)); opl.writes(oplNoteRegs(ch, n, a4)); });
  const a = opl.render(hold * OPL_RATE);
  notes.slice(0, 9).forEach((n, ch) => { const { fnum, block } = oplFnum(a4 * Math.pow(2, (n - 69) / 12)); opl.write(0xB0 + ch, (block << 2) | (fnum >> 8)); });
  const b = opl.render(release * OPL_RATE);
  const samples = new Float32Array(a.length + b.length);
  samples.set(a); samples.set(b, a.length);
  return { samples, rate: OPL_RATE };
}

// ------------------------------------------------------------------- shared UI drawing
// (Canvas drawing only: called from the tools' UIs, never at import time.)

/** Draws samples as a min/max envelope on a canvas 2D context. */
export function drawScope(canvas, samples, color = "#7dff4f") {
  const g = canvas.getContext("2d"), w = canvas.width, hh = canvas.height;
  g.clearRect(0, 0, w, hh);
  g.strokeStyle = "#2a3127"; g.beginPath(); g.moveTo(0, hh / 2); g.lineTo(w, hh / 2); g.stroke();
  if (!samples || !samples.length) return;
  g.fillStyle = color;
  const per = samples.length / w;
  for (let x = 0; x < w; x++) {
    let lo = 1, hi = -1;
    const a = Math.floor(x * per), b = Math.max(a + 1, Math.floor((x + 1) * per));
    for (let i = a; i < b && i < samples.length; i++) { if (samples[i] < lo) lo = samples[i]; if (samples[i] > hi) hi = samples[i]; }
    if (hi < lo) continue;
    const y1 = (1 - Math.min(1, hi * 1.5)) * hh / 2, y2 = (1 - Math.max(-1, lo * 1.5)) * hh / 2;
    g.fillRect(x, y1, 1, Math.max(1, y2 - y1));
  }
}

/** Draws an operator diagram: alg = { edges, carriers, pos }, fb on slot 1. */
export function drawAlgorithm(canvas, alg, { labels = null, feedback = true } = {}) {
  const g = canvas.getContext("2d"), w = canvas.width, hh = canvas.height;
  g.clearRect(0, 0, w, hh);
  const cols = Math.max(...Object.values(alg.pos).map((p) => p[0])) + 1;
  const rows = Math.max(...Object.values(alg.pos).map((p) => p[1])) + 1;
  const bw = 34, bh = 24, gx = Math.min(70, (w - 60) / Math.max(1, cols)), gy = Math.min(36, (hh - 20) / Math.max(1, rows));
  const ox = 22, oy = (hh - rows * gy) / 2 + (gy - bh) / 2;
  const at = (n) => { const [c, r] = alg.pos[n]; return [ox + c * gx, oy + r * gy]; };
  g.lineWidth = 1.5; g.font = "12px ui-monospace, monospace"; g.textAlign = "center"; g.textBaseline = "middle";
  const arrow = (x1, y1, x2, y2) => {
    g.beginPath(); g.moveTo(x1, y1); g.lineTo(x2, y2); g.stroke();
    const a = Math.atan2(y2 - y1, x2 - x1);
    g.beginPath(); g.moveTo(x2, y2); g.lineTo(x2 - 6 * Math.cos(a - 0.4), y2 - 6 * Math.sin(a - 0.4)); g.lineTo(x2 - 6 * Math.cos(a + 0.4), y2 - 6 * Math.sin(a + 0.4)); g.fill();
  };
  g.strokeStyle = "#8a8f86"; g.fillStyle = "#8a8f86";
  for (const [a, b] of alg.edges) { const [x1, y1] = at(a), [x2, y2] = at(b); arrow(x1 + bw, y1 + bh / 2, x2, y2 + bh / 2); }
  const outX = w - 14, outY = hh / 2;
  for (const c of alg.carriers) { const [x, y] = at(c); arrow(x + bw, y + bh / 2, outX, outY); }
  if (feedback) {
    const [x, y] = at(1);
    g.beginPath(); g.moveTo(x + bw, y + bh / 2 - 4); g.lineTo(x + bw + 6, y + bh / 2 - 4); g.lineTo(x + bw + 6, y - 5); g.lineTo(x - 6, y - 5); g.lineTo(x - 6, y + bh / 2); g.stroke();
    arrow(x - 6, y + bh / 2, x, y + bh / 2);
  }
  for (const n of Object.keys(alg.pos)) {
    const [x, y] = at(n);
    const car = alg.carriers.includes(Number(n));
    g.fillStyle = car ? "#7dff4f" : "#181d16"; g.strokeStyle = car ? "#7dff4f" : "#e9e4cf";
    g.fillRect(x, y, bw, bh); g.strokeRect(x, y, bw, bh);
    g.fillStyle = car ? "#10140f" : "#e9e4cf";
    g.fillText(labels ? labels[n] : String(n), x + bw / 2, y + bh / 2 + 1);
  }
  g.fillStyle = "#e9e4cf"; g.fillText("out", outX - 2, outY - 10);
}

// ------------------------------------------------------------------- shared UI pieces
// Used by genesis.js and dos.js. They only touch the DOM when called.

/**
 * Like ui.codeOutput, but "Insert" first adds the project files the source .incbins.
 * getFiles() -> { name: Uint8Array | string }.
 */
export function filesOutput(ctx, getText, getFiles = () => ({}), { extra = [] } = {}) {
  const pre = h("pre", { class: "t-code" });
  const note = h("span", { class: "t-dim" });
  const refresh = () => {
    const t = getText();
    pre.textContent = t.length > 20000 ? t.slice(0, 20000) + "\n… (" + (t.length - 20000) + " more characters)" : t;
    const names = Object.keys(getFiles());
    note.textContent = names.length ? `Insert also adds ${names.join(", ")} to the project` : "";
  };
  const bar = row(
    button("Insert at cursor", () => {
      const files = getFiles();
      for (const [n, d] of Object.entries(files)) ctx.addFile(n, d);
      ctx.insert(getText());
      ctx.toast(Object.keys(files).length ? `Inserted, with ${Object.keys(files).join(", ")}` : "Inserted into the source");
    }, true),
    button("Copy", () => { navigator.clipboard.writeText(getText()); ctx.toast("Copied"); }),
    ...extra, note,
  );
  const wrap = h("div", { class: "t-output" }, bar, pre);
  wrap.refresh = refresh;
  refresh();
  return wrap;
}

/** Piano keys for a patch preview: onnote(midi). Returns an element with .octave. */
export function pianoKeys(onnote, { octave = 4 } = {}) {
  const names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B", "C"];
  const wrap = h("span", {});
  wrap.octave = octave;
  const oct = number(octave, { min: 0, max: 7, oninput: (v) => { wrap.octave = v; } });
  const keys = names.map((n, i) => h("button", {
    type: "button", title: `${n}${octave}`,
    style: n.includes("#") ? { background: "#10140f" } : {},
    onmousedown: (e) => { e.preventDefault(); onnote((wrap.octave + 1) * 12 + i); },
  }, n));
  wrap.append(h("span", { class: "t-dim" }, "octave "), oct, " ", ...keys);
  return wrap;
}

/** A canvas for drawScope. */
export const scopeCanvas = (w = 360, hh = 60) => h("canvas", { width: w, height: hh, class: "t-pixels", style: { width: `${w}px`, height: `${hh}px` } });

/**
 * A patch bank kept in the browser's storage: { patches, save() }. fix normalises a patch;
 * defaults() gives the starting bank.
 */
export function patchBank(key, defaults, fix) {
  let patches = null;
  try {
    const raw = globalThis.localStorage && globalThis.localStorage.getItem(key);
    if (raw) patches = JSON.parse(raw).map(fix);
  } catch (e) { patches = null; }
  if (!patches || !patches.length) patches = defaults().map(fix);
  const bank = {
    patches,
    save() { try { globalThis.localStorage && globalThis.localStorage.setItem(key, JSON.stringify(bank.patches)); } catch (e) { /* storage full or off */ } },
  };
  return bank;
}
