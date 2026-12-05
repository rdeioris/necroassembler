// A Game Boy APU (DMG sound) emulation for the tools' previews. Register writes go in with
// write(addr, value) ($FF10-$FF3F), samples come out of render(n). Frame-based playback:
// renderFrames([[ [addr, value], ... ] per frame]).
//
// What it models (Pan Docs):
//   CPU clock 4194304 Hz; frame sequencer at 512 Hz: length at 256 Hz (steps 0 2 4 6),
//   sweep at 128 Hz (steps 2 6), envelope at 64 Hz (step 7).
//   Pulse (ch1, ch2): f = 131072 / (2048 - x) Hz, duty 12.5/25/50/75 %, length 64 - t,
//     envelope NRx2 = vvvv d ppp (volume, 1 = louder, pace in 1/64 s; NRx2 & $F8 = 0 is DAC off).
//   ch1 sweep NR10 = 0 ttt d sss: every t/128 s, x += (or -= when d) x >> s; over 2047 stops it.
//   Wave (ch3): 32 4-bit samples at $FF30 (upper nibble first), f = 65536 / (2048 - x) Hz,
//     NR30 bit 7 DAC, NR31 length 256 - t, NR32 bits 6-5: mute, 100 %, 50 %, 25 %.
//   Noise (ch4): NR43 = ssss w ddd, LFSR clocked at 524288 / r / 2^(s+1) Hz (r = 0 counts as
//     0.5), 15-bit LFSR or 7-bit when w; the output is the inverted bit 0.
//   DAC: digital 0..15 -> analog +1..-1, then the high-pass filter (as hardware's capacitor).

export const GB_CLOCK = 4194304;
export const GB_FPS = 4194304 / 70224;   // 59.7275 frames a second

const DUTY = [
  [0, 0, 0, 0, 0, 0, 0, 1],
  [1, 0, 0, 0, 0, 0, 0, 1],
  [1, 0, 0, 0, 0, 1, 1, 1],
  [0, 1, 1, 1, 1, 1, 1, 0],
];

function envelope() { return { vol: 0, dir: 0, pace: 0, timer: 0, init: 0 }; }

export class GbApu {
  constructor(rate = 48000) {
    this.rate = rate;
    this.over = 4;                       // oversampling, averaged down
    this.regs = new Uint8Array(0x30);    // $FF10-$FF3F
    this.wave = new Uint8Array(16);
    this.power = true;
    this.seqPhase = 0; this.seqStep = 0;
    this.ch = [0, 1, 2, 3].map((i) => ({ i, on: false, dac: false, x: 0, phase: 0, duty: 2, len: 0, lenOn: false, env: envelope(),
      sweep: { pace: 0, dir: 0, shift: 0, timer: 0, on: false, shadow: 0 }, lfsr: 0x7FFF, width: false, nr43: 0, wvol: 0, pos: 0 }));
    this.nr50 = 0x77; this.nr51 = 0xFF;
    this.cap = 0;
    this.capFactor = Math.pow(0.999958, GB_CLOCK / rate);
  }

  write(addr, v) {
    const r = addr - 0xFF10;
    if (r < 0 || r >= 0x30) return;
    v &= 0xFF;
    if (r >= 0x20) { this.wave[r - 0x20] = v; return; }
    if (r === 0x16) {   // NR52
      this.power = !!(v & 0x80);
      if (!this.power) for (const c of this.ch) c.on = false;
      return;
    }
    if (!this.power) return;
    this.regs[r] = v;
    const ch = (n) => this.ch[n];
    switch (r) {
      case 0x00: { const s = ch(0).sweep; s.pace = (v >> 4) & 7; s.dir = (v >> 3) & 1; s.shift = v & 7; break; }
      case 0x01: case 0x06: { const c = ch(r === 1 ? 0 : 1); c.duty = v >> 6; c.len = 64 - (v & 63); break; }
      case 0x02: case 0x07: case 0x11: { const c = ch(r === 2 ? 0 : r === 7 ? 1 : 3); this.setEnv(c, v); break; }
      case 0x03: case 0x08: case 0x0D: { const c = ch(r === 3 ? 0 : r === 8 ? 1 : 2); c.x = (c.x & 0x700) | v; break; }
      case 0x04: case 0x09: case 0x0E: case 0x13: {
        const c = ch(r === 4 ? 0 : r === 9 ? 1 : r === 0x0E ? 2 : 3);
        if (c.i !== 3) c.x = (c.x & 0xFF) | ((v & 7) << 8);
        c.lenOn = !!(v & 0x40);
        if (v & 0x80) this.trigger(c);
        break;
      }
      case 0x0A: { const c = ch(2); c.dac = !!(v & 0x80); if (!c.dac) c.on = false; break; }
      case 0x0B: ch(2).len = 256 - v; break;
      case 0x0C: ch(2).wvol = (v >> 5) & 3; break;
      case 0x10: ch(3).len = 64 - (v & 63); break;
      case 0x12: { const c = ch(3); c.nr43 = v; c.width = !!(v & 8); break; }
      case 0x14: this.nr50 = v; break;
      case 0x15: this.nr51 = v; break;
      default: break;
    }
  }

  setEnv(c, v) {
    c.env.init = v >> 4; c.env.dir = (v >> 3) & 1; c.env.pace = v & 7;
    c.dac = (v & 0xF8) !== 0;
    if (!c.dac) c.on = false;
  }

  trigger(c) {
    c.on = c.dac;
    if (c.len === 0) c.len = c.i === 2 ? 256 : 64;
    c.env.vol = c.env.init; c.env.timer = c.env.pace;
    if (c.i === 2) c.pos = 0;
    if (c.i === 3) c.lfsr = 0x7FFF;
    if (c.i === 0) {
      const s = c.sweep;
      s.shadow = c.x; s.timer = s.pace || 8; s.on = !!(s.pace || s.shift);
      if (s.shift && this.sweepCalc(c) > 2047) c.on = false;
    }
  }

  sweepCalc(c) {
    const s = c.sweep, d = s.shadow >> s.shift;
    return s.dir ? s.shadow - d : s.shadow + d;
  }

  clockSequencer() {
    const st = this.seqStep;
    if ((st & 1) === 0) {
      for (const c of this.ch) if (c.lenOn && c.len > 0 && --c.len === 0) c.on = false;
    }
    if (st === 2 || st === 6) {
      const c = this.ch[0], s = c.sweep;
      if (--s.timer <= 0) {
        s.timer = s.pace || 8;
        if (s.on && s.pace) {
          const n = this.sweepCalc(c);
          if (n > 2047) c.on = false;
          else if (s.shift) {
            s.shadow = n; c.x = n;
            if (this.sweepCalc(c) > 2047) c.on = false;
          }
        }
      }
    }
    if (st === 7) {
      for (const c of this.ch) {
        if (c.i === 2 || !c.env.pace) continue;
        if (--c.env.timer <= 0) {
          c.env.timer = c.env.pace;
          if (c.env.dir && c.env.vol < 15) c.env.vol++;
          else if (!c.env.dir && c.env.vol > 0) c.env.vol--;
        }
      }
    }
    this.seqStep = (st + 1) & 7;
  }

  /** Renders n samples. */
  render(n) {
    const out = new Float32Array(n);
    const sub = this.rate * this.over;
    const seqInc = 512 / sub;
    for (let i = 0; i < n; i++) {
      let acc = 0;
      for (let k = 0; k < this.over; k++) {
        this.seqPhase += seqInc;
        if (this.seqPhase >= 1) { this.seqPhase -= 1; this.clockSequencer(); }
        let sum = 0;
        for (const c of this.ch) {
          if (!c.dac) continue;
          let d = 0;
          if (c.i < 2) {
            c.phase += (1048576 / (2048 - c.x)) / sub;      // duty steps a second
            if (c.phase >= 8) c.phase %= 8;
            if (c.on) d = DUTY[c.duty][Math.floor(c.phase)] * c.env.vol;
          } else if (c.i === 2) {
            c.phase += (2097152 / (2048 - c.x)) / sub;      // wave samples a second
            if (c.phase >= 1) { c.pos = (c.pos + Math.floor(c.phase)) & 31; c.phase %= 1; }
            if (c.on && c.wvol) {
              const b = this.wave[c.pos >> 1];
              d = ((c.pos & 1) ? b & 15 : b >> 4) >> (c.wvol - 1);
            }
          } else {
            const s = c.nr43 >> 4, r = c.nr43 & 7;
            if (s < 14) {
              c.phase += (524288 / (r ? r : 0.5) / Math.pow(2, s + 1)) / sub;
              let steps = Math.floor(c.phase); c.phase -= steps;
              if (steps > 64) steps = 64;
              while (steps-- > 0) {
                const x = (c.lfsr ^ (c.lfsr >> 1)) & 1;
                c.lfsr = (c.lfsr >> 1) | (x << 14);
                if (c.width) c.lfsr = (c.lfsr & ~0x40) | (x << 6);
              }
            }
            if (c.on) d = ((~c.lfsr) & 1) * c.env.vol;
          }
          if (this.nr51 & (0x11 << c.i)) sum += 1 - d / 7.5;   // the DAC
        }
        acc += sum;
      }
      const master = (((this.nr50 >> 4) & 7) + (this.nr50 & 7) + 2) / 16;
      const v = acc / this.over / 4 * master;
      const o = v - this.cap;
      this.cap = v - o * this.capFactor;
      out[i] = this.power ? o : 0;
    }
    return out;
  }
}

/** Plays frames of register writes ([[addr, value]] for each frame) -> Float32Array. */
export function renderFrames(frames, rate = 48000, { tail = 0.3, apu = new GbApu(rate) } = {}) {
  const per = rate / GB_FPS;
  const total = Math.round((frames.length / GB_FPS + tail) * rate);
  const out = new Float32Array(total);
  let pos = 0, acc = 0;
  apu.write(0xFF26, 0x80); apu.write(0xFF24, 0x77); apu.write(0xFF25, 0xFF);
  const frameCount = Math.ceil(total / per);
  for (let f = 0; f < frameCount && pos < total; f++) {
    for (const [a, v] of frames[f] || []) apu.write(a, v);
    acc += per;
    const n = Math.min(total - pos, Math.floor(acc));
    acc -= n;
    out.set(apu.render(n), pos);
    pos += n;
  }
  return out;
}
