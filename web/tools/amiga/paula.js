// Paula samples: conversion to signed 8-bit, periods, and the source to play them. No DOM.
//
// Paula plays 8-bit signed samples by DMA from chip RAM, two bytes (one word) at a time:
//   AUDxLC   the sample's address (even),       AUDxLEN  its length in words (1..65535),
//   AUDxPER  colour clocks per sample (>= 124: DMA can fetch no faster; about 28.8 kHz PAL),
//   AUDxVOL  0..64.
// Sample rate = clock / period: PAL clock 3546895 Hz, NTSC 3579545 Hz.
// When a sample ends Paula reloads LC and LEN, so a looping sample is started with the whole
// sample and then, once playback has begun, LC/LEN are set to the loop.

import { resample, normalize } from "../audio.js";

export const PAULA_CLOCK = { pal: 3546895, ntsc: 3579545 };
export const MIN_PERIOD = 124;

/** ProTracker's period table, finetune 0: C-1 to B-3 (36 notes). */
export const PT_PERIODS = [
  856, 808, 762, 720, 678, 640, 604, 570, 538, 508, 480, 453,
  428, 404, 381, 360, 340, 320, 302, 285, 269, 254, 240, 226,
  214, 202, 190, 180, 170, 160, 151, 143, 135, 127, 120, 113,
];
const NOTES = ["C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-"];
/** ProTracker's note names for PT_PERIODS ("C-1".."B-3"). */
export const PT_NOTES = PT_PERIODS.map((_, i) => NOTES[i % 12] + (1 + Math.floor(i / 12)));

/** The period for a sample rate. */
export const periodFor = (rate, video = "pal") => Math.round(PAULA_CLOCK[video] / rate);
/** The rate a period plays at. */
export const rateFor = (period, video = "pal") => PAULA_CLOCK[video] / period;

/** ProTracker's finetune tables (finetune -8..7), as its replayer computes them. */
export function finetunePeriods(ft) {
  if (!ft) return PT_PERIODS.slice();
  return PT_PERIODS.map((p) => Math.round(p * Math.pow(2, -ft / 96)));
}

/**
 * Float samples at `from` Hz -> Paula data: Int8Array of even length at `rate` Hz.
 * opts: normalize, gain, loopStart/loopEnd (in source samples; loopEnd 0: no loop).
 * Returns { data, rate, loopStart, loopLen } with the loop in bytes, both even.
 */
export function toPaula(samples, from, { rate = from, normalize: norm = false, gain = 1, loopStart = 0, loopEnd = 0 } = {}) {
  let s = resample(samples, from, rate);
  if (norm) s = normalize(s, 1);
  const n = s.length + (s.length & 1);
  const data = new Int8Array(n);
  for (let i = 0; i < s.length; i++) data[i] = Math.max(-128, Math.min(127, Math.round(s[i] * gain * 127)));
  let ls = 0, ll = 0;
  if (loopEnd > loopStart) {
    ls = Math.round(loopStart * rate / from) & ~1;
    let le = Math.round(loopEnd * rate / from);
    le = Math.min(n, le + (le & 1));
    ll = Math.max(2, le - ls);
  }
  return { data, rate, loopStart: ls, loopLen: ll };
}

/** Int8 samples -> floats for playing. */
export const int8ToFloat = (d) => Float32Array.from(d, (v) => v / 128);

/** Renders one-shot + loop repeats for a preview (`seconds` long at most). */
export function previewSamples(data, loopStart, loopLen, rate, seconds = 3) {
  const max = Math.round(rate * seconds);
  if (!loopLen) return int8ToFloat(data);
  const out = new Float32Array(Math.max(data.length, Math.min(max, data.length * 50)));
  for (let i = 0; i < out.length; i++) {
    const j = i < loopStart + loopLen ? i : loopStart + ((i - loopStart) % loopLen);
    out[i] = data[j] / 128;
  }
  return out;
}

/**
 * Source: the sample as a project file (.incbin), its register values and a routine that
 * starts it on a channel. st: { label, file, length (bytes), period, volume, channel,
 * loopStart, loopLen, chip }.
 */
export function sampleSource(target, st) {
  const L = st.label, U = L.toUpperCase();
  const ch = st.channel | 0;
  // AUD0LC/LEN/PER/VOL are predefined on amiga; channels 1-3 follow, $10 bytes apart each
  const reg = (field) => {
    const o = { LC: 0, LEN: 4, PER: 6, VOL: 8 }[field];
    return target === "amiga" ? `AUD0${field}${ch ? "+$" + (ch * 16).toString(16) : ""}` : "$" + (0xA0 + ch * 16 + o).toString(16).toUpperCase().padStart(3, "0");
  };
  const dmacon = target === "amiga" ? "DMACON" : "$096";
  const lines = [];
  lines.push(`* ${st.file}: ${st.length} bytes of signed 8-bit samples, ${Math.round(st.rate || 0)} Hz (period ${st.period}).`);
  lines.push(`${U}_LEN\tequ\t${st.length >> 1}\t\tAUDxLEN: length in words`);
  lines.push(`${U}_PER\tequ\t${st.period}\t\tAUDxPER: ${st.video === "ntsc" ? "NTSC 3579545" : "PAL 3546895"} / rate`);
  lines.push(`${U}_VOL\tequ\t${st.volume}\t\tAUDxVOL: 0..64`);
  if (st.loopLen) {
    lines.push(`${U}_LOOP\tequ\t${st.loopStart}\t\tloop start, in bytes`);
    lines.push(`${U}_LOOPLEN\tequ\t${st.loopLen >> 1}\t\tloop length, in words`);
  }
  lines.push("");
  lines.push(`* Starts ${L} on channel ${ch}. a6 = custom chip base.`);
  lines.push(`play_${L}:`);
  lines.push(`\tmove.w\t#$${(1 << ch).toString(16).padStart(4, "0")},${dmacon}(a6)\tstop the channel`);
  lines.push(`\tmove.l\t#${L},${reg("LC")}(a6)`);
  lines.push(`\tmove.w\t#${U}_LEN,${reg("LEN")}(a6)`);
  lines.push(`\tmove.w\t#${U}_PER,${reg("PER")}(a6)`);
  lines.push(`\tmove.w\t#${U}_VOL,${reg("VOL")}(a6)`);
  lines.push(`\tmove.w\t#$${(0x8200 | (1 << ch)).toString(16)},${dmacon}(a6)\tSET | DMAEN | AUD${ch}EN`);
  if (st.loopLen) {
    lines.push("* Paula has latched the start: what it reloads at the end is the loop.");
    lines.push("* (On real hardware wait until playback has begun, a scanline or two, before this.)");
    lines.push(`\tmove.l\t#${L}+${U}_LOOP,${reg("LC")}(a6)`);
    lines.push(`\tmove.w\t#${U}_LOOPLEN,${reg("LEN")}(a6)`);
  } else {
    lines.push("* Paula repeats the sample when it ends: to play it once, point the channel at a");
    lines.push("* silent word (AUDxLEN = 1) once playback has begun.");
  }
  lines.push("\trts");
  lines.push("");
  if (st.chip && target === "amiga") lines.push(`\tsection\t${L},data_c\t\tsamples must be in chip RAM`);
  else lines.push("* The sample must be in chip RAM (the amiga target's default code hunk is).");
  lines.push("\tcnop\t0,2");
  lines.push(`${L}:`);
  lines.push(`\tincbin\t"${st.file}"`);
  return lines.join("\n");
}

/** ProTracker's period table as dc.w. */
export function periodTableSource(target, label = "periods") {
  const lines = ["* ProTracker periods, finetune 0: C-1 to B-3 (PAL rate = 3546895 / period)", `${label}:`];
  for (let o = 0; o < 3; o++) {
    lines.push(`\tdc.w\t${PT_PERIODS.slice(o * 12, o * 12 + 12).join(",")}\t\t${PT_NOTES[o * 12]}..${PT_NOTES[o * 12 + 11]}`);
  }
  return lines.join("\n");
}
