// A 2A03 APU emulation for the NES sound tools: register writes in, samples out.
// No DOM; it runs under node too, so the tests can render through it.
//
// What it emulates (from the nesdev wiki's APU pages):
//   * clocked per CPU cycle: NTSC 1789773 Hz, PAL 1662607 Hz. Pulse timers tick every
//     other CPU cycle (APU cycle), the triangle's every CPU cycle, the noise's periods are
//     given in CPU cycles.
//   * pulse ($4000-$4007): DDLC VVVV / EPPP NSSS / TTTT TTTT / LLLL LTTT.
//     Duty sequences 12.5%, 25%, 50%, 75% (25% negated); 8-step sequencer reset by a $4003
//     write; envelope (decay or constant volume); sweep unit with pulse 1's ones'-complement
//     negate; the channel is muted when the timer is < 8 or the sweep target > $7FF (even when
//     the sweep is disabled: write $08 to $4001 to avoid it with high periods).
//   * triangle ($4008-$400B): CRRR RRRR / - / TTTT TTTT / LLLL LTTT. 32-step sequence
//     15..0, 0..15; the linear counter (reload flag set by $400B) and the length counter both
//     gate the sequencer, which then holds its level (no pop).
//   * noise ($400C-$400F): --LC VVVV / - / M--- PPPP / LLLL L---. 15-bit LFSR, feedback
//     bit 0 XOR bit 1 (mode 0) or bit 6 (mode 1, the 93-step "metallic" mode); muted when
//     bit 0 is set.
//   * length counters (32-entry table), $4015 enables, the frame counter in 4-step or 5-step
//     mode ($4017) giving quarter-frame (envelope, linear) and half-frame (length, sweep)
//     clocks.
//   * DMC ($4010-$4013) playing 1-bit delta samples from a memory image, if one is given.
//   * the non-linear mixer: pulse = 95.88 / (8128 / (p1 + p2) + 100),
//     tnd = 159.79 / (1 / (t / 8227 + n / 12241 + d / 22638) + 100), then a DC-removing
//     high pass like the console's output stage.

export const NTSC_CPU = 1789773;
export const PAL_CPU = 1662607;
/** CPU cycles in a video frame (the NMI rate a player is called at). */
export const FRAME_CYCLES = { ntsc: 29780.5, pal: 33247.5 };

export const LENGTHS = [10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14,
  12, 16, 24, 18, 48, 20, 96, 22, 192, 24, 72, 26, 16, 28, 32, 30];
export const DUTIES = [[0, 1, 0, 0, 0, 0, 0, 0], [0, 1, 1, 0, 0, 0, 0, 0], [0, 1, 1, 1, 1, 0, 0, 0], [1, 0, 0, 1, 1, 1, 1, 1]];
export const DUTY_NAMES = ["12.5%", "25%", "50%", "75%"];
const TRI_SEQ = [15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
/** Noise periods in CPU cycles for the 16 values of $400E's low nibble. */
export const NOISE_PERIODS = {
  ntsc: [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068],
  pal: [4, 8, 14, 30, 60, 88, 118, 148, 188, 236, 354, 472, 708, 944, 1890, 3778],
};
/** DMC periods in CPU cycles for the 16 rates of $4010's low nibble. */
export const DMC_PERIODS = {
  ntsc: [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54],
  pal: [398, 354, 316, 298, 276, 236, 210, 198, 176, 148, 132, 118, 98, 78, 66, 50],
};
// frame counter steps in CPU cycles (4-step and 5-step sequences)
const FRAME_STEPS = {
  ntsc: { s4: [7457, 14913, 22371, 29829], p4: 29830, s5: [7457, 14913, 22371, 29829, 37281], p5: 37282 },
  pal: { s4: [8313, 16627, 24939, 33253], p4: 33254, s5: [8313, 16627, 24939, 33253, 41565], p5: 41566 },
};

const PULSE_MIX = Float32Array.from({ length: 31 }, (_, n) => (n ? 95.52 / (8128 / n + 100) : 0));
const TND_MIX = Float32Array.from({ length: 203 }, (_, n) => (n ? 163.67 / (24329 / n + 100) : 0));

class Envelope {
  constructor() { this.start = false; this.divider = 0; this.decay = 0; this.loop = false; this.constant = false; this.v = 0; }
  set(v) { this.loop = !!(v & 0x20); this.constant = !!(v & 0x10); this.v = v & 15; }
  clock() {
    if (this.start) { this.start = false; this.decay = 15; this.divider = this.v; return; }
    if (this.divider) { this.divider--; return; }
    this.divider = this.v;
    if (this.decay) this.decay--; else if (this.loop) this.decay = 15;
  }
  get volume() { return this.constant ? this.v : this.decay; }
}

class Pulse {
  constructor(ones) {
    this.ones = ones;   // pulse 1 negates with ones' complement
    this.env = new Envelope();
    this.duty = 0; this.timer = 0; this.count = 0; this.seq = 0; this.length = 0; this.enabled = false;
    this.swEn = false; this.swP = 0; this.swNeg = false; this.swShift = 0; this.swDiv = 0; this.swReload = false;
  }
  write(r, v) {
    if (r === 0) { this.duty = v >> 6; this.env.set(v); }
    else if (r === 1) { this.swEn = !!(v & 0x80); this.swP = (v >> 4) & 7; this.swNeg = !!(v & 8); this.swShift = v & 7; this.swReload = true; }
    else if (r === 2) this.timer = (this.timer & 0x700) | v;
    else { this.timer = (this.timer & 0xFF) | ((v & 7) << 8); if (this.enabled) this.length = LENGTHS[v >> 3]; this.seq = 0; this.env.start = true; }
  }
  target() {
    const c = this.timer >> this.swShift;
    return this.swNeg ? this.timer - c - (this.ones ? 1 : 0) : this.timer + c;
  }
  muted() { return this.timer < 8 || this.target() > 0x7FF; }
  tick() {   // an APU cycle
    if (this.count) this.count--; else { this.count = this.timer; this.seq = (this.seq - 1) & 7; }
  }
  half() {
    if (this.length && !this.env.loop) this.length--;
    if (this.swDiv === 0 && this.swEn && this.swShift && !this.muted()) { const t = this.target(); if (t >= 0) this.timer = t; }
    if (this.swDiv === 0 || this.swReload) { this.swDiv = this.swP; this.swReload = false; } else this.swDiv--;
  }
  output() { return this.length && DUTIES[this.duty][this.seq] && !this.muted() ? this.env.volume : 0; }
}

class Triangle {
  constructor() { this.control = false; this.reloadValue = 0; this.linear = 0; this.reload = false; this.timer = 0; this.count = 0; this.seq = 0; this.length = 0; this.enabled = false; }
  write(r, v) {
    if (r === 0) { this.control = !!(v & 0x80); this.reloadValue = v & 0x7F; }
    else if (r === 2) this.timer = (this.timer & 0x700) | v;
    else if (r === 3) { this.timer = (this.timer & 0xFF) | ((v & 7) << 8); if (this.enabled) this.length = LENGTHS[v >> 3]; this.reload = true; }
  }
  tick() {   // a CPU cycle
    if (this.count) this.count--;
    else { this.count = this.timer; if (this.linear && this.length) this.seq = (this.seq + 1) & 31; }
  }
  quarter() {
    if (this.reload) this.linear = this.reloadValue; else if (this.linear) this.linear--;
    if (!this.control) this.reload = false;
  }
  half() { if (this.length && !this.control) this.length--; }
  output() {
    // periods 0 and 1 are ultrasonic: average them out rather than alias
    if (this.timer < 2 && this.linear && this.length) return 7.5;
    return TRI_SEQ[this.seq];
  }
}

class Noise {
  constructor(periods) { this.periods = periods; this.env = new Envelope(); this.mode = false; this.period = periods[0]; this.count = 0; this.lfsr = 1; this.length = 0; this.enabled = false; }
  write(r, v) {
    if (r === 0) this.env.set(v);
    else if (r === 2) { this.mode = !!(v & 0x80); this.period = this.periods[v & 15]; }
    else if (r === 3) { if (this.enabled) this.length = LENGTHS[v >> 3]; this.env.start = true; }
  }
  tick() {   // a CPU cycle (the periods are in CPU cycles)
    if (this.count > 1) { this.count--; return; }
    this.count = this.period;
    const fb = (this.lfsr ^ (this.lfsr >> (this.mode ? 6 : 1))) & 1;
    this.lfsr = (this.lfsr >> 1) | (fb << 14);
  }
  half() { if (this.length && !this.env.loop) this.length--; }
  output() { return this.length && !(this.lfsr & 1) ? this.env.volume : 0; }
}

class Dmc {
  constructor(periods) { this.periods = periods; this.memory = null; this.rate = periods[0]; this.loop = false; this.level = 0; this.addr = 0xC000; this.len = 1; this.cur = 0; this.left = 0; this.count = 0; this.bits = 0; this.shift = 0; this.silent = true; this.buffer = -1; }
  write(r, v) {
    if (r === 0) { this.loop = !!(v & 0x40); this.rate = this.periods[v & 15]; }
    else if (r === 1) this.level = v & 0x7F;
    else if (r === 2) this.addr = 0xC000 + v * 64;
    else this.len = v * 16 + 1;
  }
  restart() { this.cur = this.addr; this.left = this.len; }
  fetch() {
    if (this.buffer >= 0 || !this.left) return;
    this.buffer = this.memory ? this.memory(this.cur) : 0;
    this.cur = this.cur === 0xFFFF ? 0x8000 : this.cur + 1;
    if (--this.left === 0 && this.loop) this.restart();
  }
  tick() {
    if (this.count > 1) { this.count--; return; }
    this.count = this.rate;
    if (!this.silent) {
      if (this.shift & 1) { if (this.level <= 125) this.level += 2; } else if (this.level >= 2) this.level -= 2;
      this.shift >>= 1;
    }
    if (--this.bits <= 0) {
      this.bits = 8;
      this.fetch();
      if (this.buffer < 0) this.silent = true; else { this.silent = false; this.shift = this.buffer; this.buffer = -1; }
    }
  }
}

export class Apu {
  /** standard: "ntsc" or "pal"; rate: output sample rate; memory(addr) -> byte, for the DMC. */
  constructor({ standard = "ntsc", rate = 44100, memory = null } = {}) {
    this.standard = standard;
    this.clock = standard === "pal" ? PAL_CPU : NTSC_CPU;
    this.rate = rate;
    this.p1 = new Pulse(true); this.p2 = new Pulse(false);
    this.tri = new Triangle(); this.noise = new Noise(NOISE_PERIODS[standard]);
    this.dmc = new Dmc(DMC_PERIODS[standard]); this.dmc.memory = memory;
    this.five = false; this.fc = 0; this.si = 0; this.odd = false;
    this.fs = FRAME_STEPS[standard];
    this.acc = 0; this.accN = 0; this.frac = 0;
    this.hpIn = 0; this.hpOut = 0;
    this.hpK = Math.exp(-2 * Math.PI * 37 / rate);
    this.out = [];
  }

  write(addr, v) {
    v &= 0xFF;
    if (addr >= 0x4000 && addr <= 0x4003) this.p1.write(addr & 3, v);
    else if (addr <= 0x4007 && addr >= 0x4004) this.p2.write(addr & 3, v);
    else if (addr >= 0x4008 && addr <= 0x400B) this.tri.write(addr & 3, v);
    else if (addr >= 0x400C && addr <= 0x400F) this.noise.write(addr & 3, v);
    else if (addr >= 0x4010 && addr <= 0x4013) this.dmc.write(addr & 3, v);
    else if (addr === 0x4015) {
      const chans = [this.p1, this.p2, this.tri, this.noise];
      chans.forEach((c, i) => { c.enabled = !!(v & (1 << i)); if (!c.enabled) c.length = 0; });
      if (v & 0x10) { if (!this.dmc.left) this.dmc.restart(); } else this.dmc.left = 0;
    } else if (addr === 0x4017) {
      this.five = !!(v & 0x80); this.fc = 0; this.si = 0;
      if (this.five) { this.quarter(); this.half(); }
    }
  }

  quarter() { this.p1.env.clock(); this.p2.env.clock(); this.tri.quarter(); this.noise.env.clock(); }
  half() { this.p1.half(); this.p2.half(); this.tri.half(); this.noise.half(); }

  /** Runs `cycles` CPU cycles, appending output samples to this.out. */
  run(cycles) {
    const per = this.clock / this.rate;
    const steps = this.five ? this.fs.s5 : this.fs.s4, period = this.five ? this.fs.p5 : this.fs.p4;
    const n = Math.round(cycles);
    for (let c = 0; c < n; c++) {
      // frame counter
      this.fc++;
      if (this.fc === steps[this.si]) {
        const st = this.si++, last = st === steps.length - 1;
        if (!(this.five && st === 3)) {
          this.quarter();
          if (st === 1 || last) this.half();
        }
      }
      if (this.fc >= period) { this.fc = 0; this.si = 0; }
      // timers
      this.odd = !this.odd;
      if (this.odd) { this.p1.tick(); this.p2.tick(); }
      this.tri.tick(); this.noise.tick(); this.dmc.tick();
      // mix and box-filter down to the output rate
      const p = this.p1.output() + this.p2.output();
      const tnd = Math.round(3 * this.tri.output() + 2 * this.noise.output() + this.dmc.level);
      this.acc += PULSE_MIX[p] + TND_MIX[Math.min(202, tnd)];
      this.accN++;
      this.frac += 1;
      if (this.frac >= per) {
        this.frac -= per;
        const x = this.acc / this.accN;
        this.acc = 0; this.accN = 0;
        // DC-removing high pass
        this.hpOut = this.hpK * (this.hpOut + x - this.hpIn);
        this.hpIn = x;
        this.out.push(this.hpOut * 1.6);
      }
    }
  }

  take() { const o = Float32Array.from(this.out); this.out = []; return o; }
}

/**
 * Renders frames of register writes: frames = [[[addr, value], ...], ...], one list per video
 * frame (the writes happen at the frame's start, as an NMI player's do).
 * Returns { samples, rate }.
 */
export function renderWrites(frames, { standard = "ntsc", rate = 44100, tail = 0, memory = null } = {}) {
  const apu = new Apu({ standard, rate, memory });
  const fc = FRAME_CYCLES[standard];
  let t = 0, done = 0;
  for (const f of [...frames, ...Array.from({ length: tail }, () => [])]) {
    for (const [a, v] of f) apu.write(a, v);
    t += fc;
    const n = Math.round(t) - done;
    apu.run(n);
    done += n;
  }
  return { samples: apu.take(), rate };
}

// ------------------------------------------------------------------------------- timers

/** The 11-bit timer value for a frequency: pulse f = clock / (16 (t + 1)), triangle / (32 (t + 1)). */
export function timerFor(freq, clock = NTSC_CPU, triangle = false) {
  return Math.round(clock / ((triangle ? 32 : 16) * freq)) - 1;
}
export function freqOf(timer, clock = NTSC_CPU, triangle = false) {
  return clock / ((triangle ? 32 : 16) * (timer + 1));
}

// ------------------------------------------------------------------------------------ DPCM

/**
 * Samples -> DMC delta bytes at DMC rate `rateIndex`. Each bit moves the 7-bit output level by
 * +2 (1) or -2 (0), bits played LSB first; the level stays in 0..127. The length is rounded up
 * to what $4013 can say (L * 16 + 1 bytes, at most 4081) and padded with $55, which leaves
 * the level where it is. Returns { bytes, L, level (the $4011 start value), truncated, rate }.
 */
export function dpcmEncode(samples, sampleRate, { rateIndex = 15, standard = "ntsc", level = 64, gain = 1 } = {}) {
  const clock = standard === "pal" ? PAL_CPU : NTSC_CPU;
  const rate = clock / DMC_PERIODS[standard][rateIndex];
  const src = resampleLinear(samples, sampleRate, rate);
  const maxBits = 4081 * 8;
  const truncated = src.length > maxBits;
  const n = Math.min(src.length, maxBits);
  const nbytes = Math.max(1, Math.ceil(n / 8));
  const L = Math.min(255, Math.ceil((nbytes - 1) / 16));
  const bytes = new Uint8Array(L * 16 + 1).fill(0x55);
  let lv = level & 0x7F;
  for (let i = 0; i < nbytes * 8; i++) {
    let bit;
    if (i < n) {
      const want = Math.max(0, Math.min(127, (src[i] * gain + 1) * 63.5));
      bit = want > lv ? 1 : 0;
    } else bit = (i & 1) ? 0 : 1;   // a 1, 0 pattern holds the level
    if (bit) { if (lv <= 125) lv += 2; } else if (lv >= 2) lv -= 2;
    if ((i & 7) === 0) bytes[i >> 3] = 0;
    bytes[i >> 3] |= bit << (i & 7);
  }
  return { bytes, L, level: level & 0x7F, truncated, rate };
}

/** DMC bytes -> the output level as samples (-1..1) at the DMC rate. */
export function dpcmDecode(bytes, level = 64) {
  const out = new Float32Array(bytes.length * 8);
  let lv = level & 0x7F;
  for (let i = 0; i < out.length; i++) {
    if ((bytes[i >> 3] >> (i & 7)) & 1) { if (lv <= 125) lv += 2; } else if (lv >= 2) lv -= 2;
    out[i] = (lv - 64) / 64;
  }
  return out;
}

function resampleLinear(s, from, to) {
  const n = Math.max(1, Math.round(s.length * to / from)), out = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const p = i * from / to, k = Math.floor(p), f = p - k;
    out[i] = (s[k] || 0) * (1 - f) + (s[Math.min(s.length - 1, k + 1)] || 0) * f;
  }
  return out;
}
