// The table generator: every table is a formula of the index n, evaluated by expr.js (no eval),
// rounded and clamped to the chosen size, and emitted with syntax(target).
import { syntax } from "../core.js";
import { compile } from "./expr.js";

const A4_MIDI = 69;
export const noteFreqOf = (note, a4 = 440) => a4 * Math.pow(2, (note - A4_MIDI) / 12);
const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
export const noteNameOf = (n) => NAMES[((n % 12) + 12) % 12] + (Math.floor(n / 12) - 1);

/** The range of a size (1, 2 or 4 bytes), signed or not. */
export function rangeOf(size, signed) {
  const bits = 8 * size;
  return signed ? [-Math.pow(2, bits - 1), Math.pow(2, bits - 1) - 1] : [0, Math.pow(2, bits) - 1];
}

const ROUND = { round: Math.round, floor: Math.floor, ceil: Math.ceil, trunc: Math.trunc };

/**
 * Evaluates a table.
 *   expr: formula of n (0..length-1), N (length) and the preset's variables
 *   note: { first, a4 } adds note, f (Hz), oct (octave, A4 is in 4), semi (0..11) for each entry
 * Returns { values (integers in range), raw (unrounded), clipped (how many were clamped), bad (NaN) }.
 */
export function tableValues({ expr, length = 256, vars = {}, size = 1, signed = false, round = "round", note = null }) {
  const names = ["n", "N", "i", ...Object.keys(vars), ...(note ? ["note", "f", "oct", "semi", "a4"] : [])];
  const fn = compile(expr, names);
  const [lo, hi] = rangeOf(size, signed);
  const r = ROUND[round] || Math.round;
  const values = [], raw = [];
  let clipped = 0, bad = 0;
  for (let n = 0; n < length; n++) {
    const v = { ...vars, n, i: n, N: length };
    if (note) {
      const m = note.first + n;
      Object.assign(v, { note: m, f: noteFreqOf(m, note.a4 || 440), oct: Math.floor(m / 12) - 1, semi: ((m % 12) + 12) % 12, a4: note.a4 || 440 });
    }
    let x = fn(v);
    raw.push(x);
    if (!Number.isFinite(x)) { bad++; x = x > 0 ? hi : x < 0 ? lo : 0; }
    let k = r(x);
    if (k < lo) { k = lo; clipped++; } else if (k > hi) { k = hi; clipped++; }
    values.push(k);
  }
  return { values, raw, clipped, bad };
}

/**
 * Presets: name, expression, variables (with defaults) and table settings. Every one is just a
 * starting formula; the user can edit the expression freely.
 */
export const TABLE_PRESETS = {
  sine: { name: "Sine", expr: "offset + amp * sin(2*pi * periods * n / N + phase * pi / 180)", vars: { amp: 127, offset: 0, periods: 1, phase: 0 }, length: 256, size: 1, signed: true },
  cosine: { name: "Cosine", expr: "offset + amp * cos(2*pi * periods * n / N + phase * pi / 180)", vars: { amp: 127, offset: 0, periods: 1, phase: 0 }, length: 256, size: 1, signed: true },
  reciprocal: { name: "Reciprocal (scale / x)", expr: "scale / (n + start)", vars: { scale: 65535, start: 1 }, length: 256, size: 2, signed: false },
  square: { name: "Squares (quarter-squares for multiplying)", expr: "(n + start)^2 / div", vars: { start: 0, div: 4 }, length: 512, size: 2, signed: false, round: "floor" },
  exp: { name: "Exponential curve", expr: "from * (to / from) ^ (n / (N - 1))", vars: { from: 1, to: 255 }, length: 64, size: 1, signed: false },
  log: { name: "Logarithm", expr: "scale * log2(n + start)", vars: { scale: 32, start: 1 }, length: 256, size: 1, signed: false },
  ramp: { name: "Linear ramp", expr: "from + (to - from) * n / (N - 1)", vars: { from: 0, to: 255 }, length: 64, size: 1, signed: false },
  notes: { name: "Note periods / frequencies", expr: "clock / (16 * f) - 1", vars: { clock: 1789773 }, length: 72, size: 2, signed: false, note: true },
  custom: { name: "Custom formula", expr: "a * n + b", vars: { a: 1, b: 0, c: 0 }, length: 256, size: 1, signed: false },
};

/**
 * Note-table formulas for the sound chips, all in terms of f (the note's frequency in Hz).
 * The register each one feeds is in its comment.
 */
export const NOTE_FORMULAS = {
  nes_pulse: { name: "NES APU pulse timer (11 bits)", expr: "clock / (16 * f) - 1", vars: { clock: 1789773 }, first: 33, max: 0x7FF },   // f = CPU / (16 (t + 1))
  nes_tri: { name: "NES APU triangle timer (11 bits)", expr: "clock / (32 * f) - 1", vars: { clock: 1789773 }, first: 21, max: 0x7FF },  // f = CPU / (32 (t + 1))
  gb_pulse: { name: "Game Boy pulse NRx3/NRx4 (11 bits)", expr: "2048 - 131072 / f", vars: {}, first: 36, max: 0x7FF },               // f = 131072 / (2048 - x)
  gb_wave: { name: "Game Boy wave channel (11 bits)", expr: "2048 - 65536 / f", vars: {}, first: 24, max: 0x7FF },                      // f = 65536 / (2048 - x), 32 samples
  sn76489: { name: "SN76489 PSG tone (10 bits, SMS / Game Gear / Mega Drive)", expr: "clock / (32 * f)", vars: { clock: 3579545 }, first: 45, max: 0x3FF }, // f = clock / (32 n)
  ym2612: { name: "YM2612 block + F-number (A4/A0, Mega Drive)", expr: "round(144 * f * 2^20 / clock / 2^(clamp(oct, 0, 7) - 1)) + clamp(oct, 0, 7) * 2048", vars: { clock: 7670453 }, first: 24, max: 0x3FFF }, // fnum = 144 f 2^20 / clock / 2^(block-1), block in bits 11-13
  snes_dsp: { name: "SNES DSP / PSX SPU pitch (base: the note at pitch $1000)", expr: "4096 * f / base", vars: { base: 523.251 }, first: 36, max: 0x3FFF },
  amiga: { name: "Amiga Paula period (PAL, len samples a cycle)", expr: "clock / (f * len)", vars: { clock: 3546895, len: 32 }, first: 36, max: 0xFFFF },  // f = clock / (period * len)
  pit: { name: "PC speaker / 8253 PIT divisor", expr: "clock / f", vars: { clock: 1193182 }, first: 36, max: 0xFFFF },
  ay: { name: "AY-3-8910 / YM2149 tone (12 bits)", expr: "clock / (16 * f)", vars: { clock: 1789773 }, first: 33, max: 0xFFF },
  hz: { name: "Frequency in Hz", expr: "f", vars: {}, first: 48, max: 0xFFFF },
};

/** The source for a table: optional constants, a label and the data. */
export function tableSource(target, { label = "table", values, size = 1, hex = true, perLine = 0, title = "", lengthConst = true }) {
  const s = syntax(target);
  const lines = [];
  if (title) lines.push(s.comment(title));
  if (lengthConst && label) lines.push(s.constant(`${label.toUpperCase()}_LEN`, values.length));
  // decimals are written as they are (negative ones too); hex as the two's complement of the size
  lines.push(s.table(label, values, { size, hex, perLine }));
  return lines.join("\n");
}
