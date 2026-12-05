// An SN76489 emulation as in the Master System / Game Gear (Sega's variant), for the
// tools' previews. Bytes written to port $7F go in with write(byte), samples come out of
// render(n). renderPsgFrames([[bytes] per frame]) plays a frame-by-frame stream.
//
//   Latch byte  1 cc t dddd: channel cc (3 = noise), t = 1 volume / 0 tone or noise,
//               dddd: the attenuation, the period's low 4 bits or the noise control.
//   Data byte   0 x dddddd: the high 6 bits of the latched tone's period (or the latched
//               volume / noise control again).
//   Tone: 10-bit period N, f = clock / (32 N); Sega's chip outputs a constant level for
//         N = 0 or 1 (used for sample playback).
//   Noise: control 0 0 0 0 0 f rr: f = 1 white, 0 periodic; rr: N = $10, $20, $40 or tone 3's
//          period. A 16-bit LFSR (white: taps at bits 0 and 3) shifted once per output
//          period; any write to the noise control resets it to $8000.
//   Attenuation: 4 bits of 2 dB, 15 = off.

export const PSG_NTSC = 3579545, PSG_PAL = 3546893;
export const SMS_FPS = { ntsc: 3579545 / (262 * 228), pal: 3546893 / (313 * 228) };   // 59.92 / 49.70 Hz
export const PSG_VOLUME = Array.from({ length: 16 }, (_, a) => (a === 15 ? 0 : Math.pow(10, -a / 10)));

export class Psg {
  constructor(clock = PSG_NTSC, rate = 48000) {
    this.clock = clock; this.rate = rate; this.over = 4;
    this.tone = [0, 0, 0]; this.att = [15, 15, 15, 15]; this.noise = 0;
    this.latch = 0; this.type = 0;
    this.phase = [0, 0, 0, 0]; this.out = [1, 1, 1, 1];
    this.lfsr = 0x8000;
    this.cap = 0;
  }

  write(b) {
    b &= 0xFF;
    if (b & 0x80) {
      this.latch = (b >> 5) & 3; this.type = (b >> 4) & 1;
      const d = b & 15;
      if (this.type) this.att[this.latch] = d;
      else if (this.latch < 3) this.tone[this.latch] = (this.tone[this.latch] & 0x3F0) | d;
      else { this.noise = d & 7; this.lfsr = 0x8000; }
    } else {
      if (this.type) this.att[this.latch] = b & 15;
      else if (this.latch < 3) this.tone[this.latch] = (this.tone[this.latch] & 15) | ((b & 0x3F) << 4);
      else { this.noise = b & 7; this.lfsr = 0x8000; }
    }
  }

  render(n) {
    const out = new Float32Array(n);
    const sub = this.rate * this.over, base = this.clock / 16 / sub;   // counter ticks a sub-sample
    for (let i = 0; i < n; i++) {
      let acc = 0;
      for (let k = 0; k < this.over; k++) {
        for (let c = 0; c < 4; c++) {
          let N;
          if (c < 3) N = this.tone[c];
          else N = (this.noise & 3) === 3 ? this.tone[2] : 0x10 << (this.noise & 3);
          if (c < 3 && N <= 1) { this.out[c] = 1; continue; }
          this.phase[c] += base / Math.max(1, N);
          while (this.phase[c] >= 1) {
            this.phase[c] -= 1;
            this.out[c] ^= 1;
            if (c === 3 && this.out[c]) {
              const fb = (this.noise & 4) ? ((this.lfsr ^ (this.lfsr >> 3)) & 1) : (this.lfsr & 1);
              this.lfsr = (this.lfsr >> 1) | (fb << 15);
            }
          }
        }
        let s = 0;
        for (let c = 0; c < 3; c++) s += (this.out[c] ? 1 : -1) * PSG_VOLUME[this.att[c]];
        s += ((this.lfsr & 1) ? 1 : -1) * PSG_VOLUME[this.att[3]];
        acc += s;
      }
      const v = acc / this.over / 4;
      const o = v - this.cap;
      this.cap = v - o * 0.995;
      out[i] = o;
    }
    return out;
  }
}

/** Plays frames of port bytes -> Float32Array. */
export function renderPsgFrames(frames, { clock = PSG_NTSC, fps = SMS_FPS.ntsc, rate = 48000, tail = 0.3 } = {}) {
  const psg = new Psg(clock, rate);
  for (const b of [0x9F, 0xBF, 0xDF, 0xFF]) psg.write(b);
  const per = rate / fps, total = Math.round((frames.length / fps + tail) * rate);
  const out = new Float32Array(total);
  let pos = 0, acc = 0;
  for (let f = 0; pos < total; f++) {
    for (const b of frames[f] || []) psg.write(b);
    acc += per;
    const n = Math.min(total - pos, Math.floor(acc));
    acc -= n;
    out.set(psg.render(n), pos);
    pos += n;
  }
  return out;
}

/** The tone period for a frequency: N = clock / (32 f), 1..1023. */
export const psgPeriod = (hz, clock = PSG_NTSC) => Math.max(1, Math.min(1023, Math.round(clock / (32 * hz))));
export const psgHz = (n, clock = PSG_NTSC) => clock / (32 * Math.max(1, n));
