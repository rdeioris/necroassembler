// Audio for the sound tools: playing rendered samples, reading sound files, and the small
// building blocks most sound chips share. Rendering is plain JS (works under node); only
// play() and decodeFile() need a browser.

let ctx = null, current = null;

export function audioContext() {
  if (!ctx) ctx = new (globalThis.AudioContext || globalThis.webkitAudioContext)();
  if (ctx.state === "suspended") ctx.resume();
  return ctx;
}

/** Plays mono samples (-1..1) at `rate`; stops whatever was playing. loop: repeat. */
export function play(samples, rate, { loop = false, volume = 0.5 } = {}) {
  stop();
  // some browsers refuse buffers under 8000 Hz (the NES DMC goes down to 4181)
  if (rate < 8000) { samples = resample(samples, rate, 22050); rate = 22050; }
  const ac = audioContext();
  const buf = ac.createBuffer(1, Math.max(1, samples.length), rate);
  buf.getChannelData(0).set(samples);
  const src = ac.createBufferSource();
  src.buffer = buf;
  src.loop = loop;
  const g = ac.createGain();
  g.gain.value = volume;
  src.connect(g).connect(ac.destination);
  src.start();
  current = src;
  return src;
}

export function stop() {
  if (current) { try { current.stop(); } catch (e) { /* already stopped */ } current = null; }
}

/** A sound File (WAV, MP3, OGG…) -> { rate, samples } mono. Browser only. */
export async function decodeFile(file) {
  const ac = audioContext();
  const buf = await ac.decodeAudioData(await file.arrayBuffer());
  const n = buf.length, out = new Float32Array(n);
  for (let c = 0; c < buf.numberOfChannels; c++) {
    const d = buf.getChannelData(c);
    for (let i = 0; i < n; i++) out[i] += d[i] / buf.numberOfChannels;
  }
  return { rate: buf.sampleRate, samples: out };
}

/** Reads a PCM WAV file's bytes (8/16-bit, any channels) -> { rate, samples } mono. */
export function parseWav(bytes) {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = (o) => String.fromCharCode(bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]);
  if (tag(0) !== "RIFF" || tag(8) !== "WAVE") throw new Error("not a WAV file");
  let o = 12, fmt = null, data = null;
  while (o + 8 <= bytes.length) {
    const id = tag(o), len = dv.getUint32(o + 4, true);
    if (id === "fmt ") fmt = { channels: dv.getUint16(o + 10, true), rate: dv.getUint32(o + 12, true), bits: dv.getUint16(o + 22, true), format: dv.getUint16(o + 8, true) };
    if (id === "data") data = [o + 8, len];
    o += 8 + len + (len & 1);
  }
  if (!fmt || !data || fmt.format !== 1) throw new Error("only PCM WAV files are supported");
  const bps = fmt.bits / 8, frames = Math.floor(data[1] / (bps * fmt.channels));
  const out = new Float32Array(frames);
  for (let i = 0; i < frames; i++) {
    let s = 0;
    for (let c = 0; c < fmt.channels; c++) {
      const p = data[0] + (i * fmt.channels + c) * bps;
      s += fmt.bits === 8 ? (bytes[p] - 128) / 128 : dv.getInt16(p, true) / 32768;
    }
    out[i] = s / fmt.channels;
  }
  return { rate: fmt.rate, samples: out };
}

/** Mono samples -> a 16-bit PCM WAV file. */
export function makeWav(samples, rate) {
  const n = samples.length, out = new Uint8Array(44 + n * 2), dv = new DataView(out.buffer);
  const w = (o, s) => { for (let i = 0; i < 4; i++) out[o + i] = s.charCodeAt(i); };
  w(0, "RIFF"); dv.setUint32(4, 36 + n * 2, true); w(8, "WAVE"); w(12, "fmt ");
  dv.setUint32(16, 16, true); dv.setUint16(20, 1, true); dv.setUint16(22, 1, true);
  dv.setUint32(24, rate, true); dv.setUint32(28, rate * 2, true); dv.setUint16(32, 2, true); dv.setUint16(34, 16, true);
  w(36, "data"); dv.setUint32(40, n * 2, true);
  for (let i = 0; i < n; i++) dv.setInt16(44 + i * 2, Math.max(-32768, Math.min(32767, Math.round(samples[i] * 32767))), true);
  return out;
}

/** Linear-interpolation resampling. */
export function resample(samples, from, to) {
  if (from === to) return Float32Array.from(samples);
  const n = Math.max(1, Math.round(samples.length * to / from)), out = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const p = i * from / to, k = Math.floor(p), f = p - k;
    out[i] = (samples[k] || 0) * (1 - f) + (samples[k + 1] ?? samples[k] ?? 0) * f;
  }
  return out;
}

/** Scales so the loudest sample is at `peak`. */
export function normalize(samples, peak = 0.95) {
  let m = 0;
  for (const s of samples) m = Math.max(m, Math.abs(s));
  if (!m) return Float32Array.from(samples);
  return Float32Array.from(samples, (s) => s * peak / m);
}

/** MIDI note -> Hz. 69 is A4. */
export const noteFreq = (n, a4 = 440) => a4 * Math.pow(2, (n - 69) / 12);

const NAMES = ["C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-"];
/** MIDI note -> "C-4" style name. */
export const noteName = (n) => NAMES[n % 12] + (Math.floor(n / 12) - 1);
/** Label-safe note name: 57 -> "A3", 58 -> "AS3". */
export const noteLabel = (n) => NAMES[n % 12].replace("-", "").replace("#", "S") + (Math.floor(n / 12) - 1);

// ---------------------------------------------------------------- chip building blocks

/** A linear-feedback shift register, as noise channels use. taps: the bits XORed into the top. */
export class Lfsr {
  constructor(bits = 15, taps = [0, 1], seed = 1) { this.bits = bits; this.taps = taps; this.state = seed; }
  step() {
    let fb = 0;
    for (const t of this.taps) fb ^= (this.state >> t) & 1;
    this.state = (this.state >> 1) | (fb << (this.bits - 1));
    return this.state & 1;
  }
}

/**
 * Renders a function of time into samples: fn(t, i) -> -1..1, for `seconds` at `rate`.
 */
export function render(seconds, rate, fn) {
  const n = Math.max(1, Math.round(seconds * rate)), out = new Float32Array(n);
  for (let i = 0; i < n; i++) out[i] = fn(i / rate, i);
  return out;
}

/** A pulse wave: phase 0..1 -> ±1 with duty 0..1. */
export const pulse = (phase, duty) => ((phase % 1) < duty ? 1 : -1);
/** A 4-bit stepped triangle like the NES's: phase 0..1 -> -1..1. */
export const steppedTriangle = (phase) => {
  const s = Math.floor((phase % 1) * 32);
  const v = s < 16 ? 15 - s : s - 16;
  return v / 7.5 - 1;
};

/** Mixes several sample arrays (padding the shorter ones). */
export function mix(...tracks) {
  const n = Math.max(0, ...tracks.map((t) => t.length)), out = new Float32Array(n);
  for (const t of tracks) for (let i = 0; i < t.length; i++) out[i] += t[i];
  return out;
}

/** An ADSR envelope value at time t (seconds) for a note held for `hold` seconds. */
export function adsr(t, hold, { a = 0.01, d = 0.1, s = 0.7, r = 0.1 } = {}) {
  if (t < 0) return 0;
  let v;
  if (t < a) v = t / a;
  else if (t < a + d) v = 1 - (1 - s) * (t - a) / d;
  else v = s;
  if (t > hold) v *= Math.max(0, 1 - (t - hold) / r);
  return v;
}
