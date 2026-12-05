// ProTracker modules: parsing and a Paula-style renderer for previews. No DOM.
//
// MOD layout (31-sample "M.K."): title (20 bytes); 31 sample headers of 30 bytes: name (22),
// length in words, finetune (low nibble, signed -8..7), volume (0..64), repeat start and
// repeat length in words (a repeat length of 1 word means no loop); song length (1 byte),
// restart (1 byte, often 127), 128 pattern numbers, the tag at 1080 ("M.K.", "M!K!",
// "FLT4", "4CHN"; "6CHN"/"8CHN" for more channels), then the patterns: 64 rows x channels x
// 4 bytes, then the sample data (signed 8-bit). Without a tag it is an old 15-sample module.
// A note: byte 0 = sample high nibble | period bits 11-8, byte 1 = period bits 7-0,
// byte 2 = sample low nibble | effect, byte 3 = effect parameter.

import { PAULA_CLOCK, PT_PERIODS, finetunePeriods } from "./paula.js";

const str = (b, o, n) => String.fromCharCode(...b.subarray(o, o + n)).replace(/\0.*$/s, "").replace(/[^\x20-\x7e]/g, " ").trimEnd();

/** Parses a MOD: { title, channels, samples: [{ name, length, finetune, volume, loopStart, loopLen, data }], songLength, restart, orders, patterns: [[row][ch] = { sample, period, effect, param }], tag }. */
export function parseMOD(bytes) {
  if (bytes.length < 600) throw new Error("too short for a MOD file");
  const tag = String.fromCharCode(...bytes.subarray(1080, 1084));
  let channels = 0, nsamples = 31;
  if (["M.K.", "M!K!", "FLT4", "4CHN"].includes(tag)) channels = 4;
  else if (/^[2-9]CHN$/.test(tag)) channels = +tag[0];
  else if (/^[1-3][0-9]CH$/.test(tag)) channels = +tag.slice(0, 2);
  else if (tag === "OCTA" || tag === "CD81" || tag === "FLT8") channels = 8;
  else { channels = 4; nsamples = 15; }
  const samples = [];
  for (let i = 0; i < nsamples; i++) {
    const o = 20 + i * 30;
    const u16 = (k) => (bytes[o + k] << 8) | bytes[o + k + 1];
    let ft = bytes[o + 24] & 15;
    if (ft > 7) ft -= 16;
    samples.push({ name: str(bytes, o, 22), length: u16(22) * 2, finetune: ft, volume: Math.min(64, bytes[o + 25]), loopStart: u16(26) * 2, loopLen: u16(28) * 2, data: null });
  }
  const so = 20 + nsamples * 30;
  const songLength = Math.max(1, Math.min(128, bytes[so]));
  const restart = bytes[so + 1];
  const orders = Array.from(bytes.subarray(so + 2, so + 130));
  const npat = Math.max(...orders.slice(0, nsamples === 15 ? songLength : 128)) + 1;
  const po = so + 130 + (nsamples === 31 ? 4 : 0);
  const psize = 64 * channels * 4;
  const patterns = [];
  for (let p = 0; p < npat; p++) {
    const rows = [];
    for (let r = 0; r < 64; r++) {
      const row = [];
      for (let c = 0; c < channels; c++) {
        const o = po + p * psize + (r * channels + c) * 4;
        const b0 = bytes[o] || 0, b1 = bytes[o + 1] || 0, b2 = bytes[o + 2] || 0, b3 = bytes[o + 3] || 0;
        row.push({ sample: (b0 & 0xF0) | (b2 >> 4), period: ((b0 & 15) << 8) | b1, effect: b2 & 15, param: b3 });
      }
      rows.push(row);
    }
    patterns.push(rows);
  }
  let o = po + npat * psize;
  for (const s of samples) {
    const n = Math.max(0, Math.min(s.length, bytes.length - o));
    s.data = new Int8Array(bytes.buffer.slice(bytes.byteOffset + o, bytes.byteOffset + o + n));
    s.length = n;
    o += n;
    // the repeat in bytes; old trackers wrote the start in bytes, newer ones in words
    if (s.loopStart + s.loopLen > s.length && s.loopStart / 2 + s.loopLen <= s.length) s.loopStart >>= 1;
    if (s.loopLen <= 2 || s.loopStart >= s.length) s.loopLen = 0;
    else s.loopLen = Math.min(s.loopLen, s.length - s.loopStart);
  }
  if (o > bytes.length + 2) throw new Error("the file ends inside the sample data");
  return { title: str(bytes, 0, 20), tag: nsamples === 15 ? "(15 samples)" : tag, channels, samples, songLength, restart, orders, patterns };
}

const NOTE = ["C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-"];
/** A period as a note name ("C-2"), or "???" off the table. */
export function periodName(p) {
  if (!p) return "---";
  let best = 0;
  for (let i = 1; i < PT_PERIODS.length; i++) if (Math.abs(PT_PERIODS[i] - p) < Math.abs(PT_PERIODS[best] - p)) best = i;
  return Math.abs(PT_PERIODS[best] - p) <= 3 ? NOTE[best % 12] + (1 + Math.floor(best / 12)) : "???";
}

/** A pattern as text, ProTracker style. */
export function patternText(mod, p) {
  const rows = mod.patterns[p] || [];
  return rows.map((row, r) => r.toString().padStart(2, "0") + " | " + row.map((n) =>
    `${periodName(n.period)} ${n.sample ? n.sample.toString(16).toUpperCase().padStart(2, "0") : "--"} ${n.effect || n.param ? n.effect.toString(16).toUpperCase() + n.param.toString(16).toUpperCase().padStart(2, "0") : "..."}`).join(" | ")).join("\n");
}

// ProTracker's vibrato/tremolo sine table (half a period).
const SINE = [0, 24, 49, 74, 97, 120, 141, 161, 180, 197, 212, 224, 235, 244, 250, 253, 255, 253, 250, 244, 235, 224, 212, 197, 180, 161, 141, 120, 97, 74, 49, 24];
const FT = Array.from({ length: 16 }, (_, i) => finetunePeriods(i > 7 ? i - 16 : i));

function waveValue(type, pos) {
  pos &= 63;
  switch (type & 3) {
    case 1: return pos < 32 ? 255 - pos * 8 : -(255 - (pos - 32) * 8);   // ramp down
    case 2: return pos < 32 ? 255 : -255;                                // square
    default: return pos < 32 ? SINE[pos] : -SINE[pos - 32];
  }
}

/**
 * Renders the song: { samples (mono floats), rate, seconds, rows: [{ time, order, pattern, row }] }.
 * opts: rate, video ("pal" | "ntsc"), maxSeconds, filter (the A500's ~4.4 kHz low-pass),
 * stereo: returns { left, right } too (Paula: channels 0 and 3 left, 1 and 2 right).
 * Implemented: notes, finetune, volume, loops, 0 arpeggio, 1/2 slides, 3 tone portamento,
 * 4 vibrato, 5, 6, 7 tremolo, 9 sample offset, A volume slide, B position jump, C volume,
 * D pattern break, E1/E2 fine slides, E4/E7 waveforms, E5 finetune, E6 pattern loop, E9
 * retrigger, EA/EB fine volume slides, EC cut, ED delay, EE pattern delay, F speed/tempo.
 */
export function renderMOD(mod, { rate = 32000, video = "pal", maxSeconds = 600, filter = true, stereo = false } = {}) {
  const clock = PAULA_CLOCK[video];
  const nch = mod.channels;
  const ch = Array.from({ length: nch }, () => ({
    smp: null, pos: 0, period: 0, vol: 0, ft: 0, target: 0, portaSpeed: 0, vibPos: 0, vibSpeed: 0, vibDepth: 0, vibWave: 0,
    tremPos: 0, tremSpeed: 0, tremDepth: 0, tremWave: 0, offset: 0, arp: 0, outPeriod: 0, outVol: 0, loopRow: 0, loopCount: 0,
    note: null, delayed: null, playing: false,
  }));
  let speed = 6, bpm = 125, order = 0, row = 0;
  const maxLen = Math.round(maxSeconds * rate);
  let L = new Float32Array(1 << 18), R = new Float32Array(1 << 18);
  const rows = [];
  const visited = new Set();
  let total = 0, lp = [0, 0], done = false;
  // the A500's fixed RC low-pass (about 4.4 kHz): one pole per side
  const alpha = filter ? 1 - Math.exp(-2 * Math.PI * 4421 / rate) : 1;
  const periodOf = (c, p) => {
    if (!c.ft || !p) return p;
    let best = 0;
    for (let i = 1; i < 36; i++) if (Math.abs(PT_PERIODS[i] - p) < Math.abs(PT_PERIODS[best] - p)) best = i;
    return FT[c.ft & 15][best];
  };
  const trigger = (c, n) => {
    if (n.period) {
      c.period = periodOf(c, n.period);
      c.pos = c.offset && n.effect === 9 ? c.offset : 0;
      c.playing = !!c.smp;
      if (!(c.vibWave & 4)) c.vibPos = 0;
      if (!(c.tremWave & 4)) c.tremPos = 0;
    }
  };
  const mixTick = (frames) => {
    for (let f = 0; f < frames && total < maxLen; f++) {
      let l = 0, r = 0;
      for (let k = 0; k < nch; k++) {
        const c = ch[k];
        if (!c.playing || !c.smp || c.outPeriod < 1) continue;
        const s = c.smp;
        const i = c.pos | 0;
        if (i >= s.data.length) { c.playing = false; continue; }
        const v = (s.data[i] / 128) * (c.outVol / 64);
        if ((k & 3) === 0 || (k & 3) === 3) l += v; else r += v;
        c.pos += clock / c.outPeriod / rate;
        const end = s.loopLen ? s.loopStart + s.loopLen : s.data.length;
        if (c.pos >= end) {
          if (s.loopLen) c.pos = s.loopStart + ((c.pos - s.loopStart) % s.loopLen);
          else c.playing = false;
        }
      }
      lp[0] += (l - lp[0]) * alpha; lp[1] += (r - lp[1]) * alpha;
      if (total >= L.length) {
        const nl = new Float32Array(L.length * 2), nr = new Float32Array(L.length * 2);
        nl.set(L); nr.set(R); L = nl; R = nr;
      }
      L[total] = lp[0]; R[total] = lp[1];
      total++;
    }
  };
  let tickFrac = 0;
  let patDelay = 0;
  while (!done && total < maxLen) {
    if (order >= mod.songLength) { order = mod.restart < mod.songLength ? mod.restart : 0; }
    const key = order * 64 + row;
    if (visited.has(key) && !ch.some((c) => c.loopCount)) break;   // the song has looped
    visited.add(key);
    const pat = mod.patterns[mod.orders[order]];
    if (!pat) break;
    rows.push({ time: total / rate, order, pattern: mod.orders[order], row });
    const cells = pat[row];
    let jump = -1, brk = -1;
    for (let k = 0; k < nch; k++) {
      const c = ch[k], n = cells[k];
      c.note = n;
      c.arp = 0;
      const e = n.effect, x = n.param >> 4, y = n.param & 15;
      if (e === 14 && x === 13 && y) { c.delayed = n; continue; }
      if (n.sample && mod.samples[n.sample - 1]) {
        const s = mod.samples[n.sample - 1];
        c.smp = s; c.vol = s.volume; c.ft = s.finetune;
      }
      if (e === 14 && x === 5) c.ft = y > 7 ? y - 16 : y;
      if (e === 3 || e === 5) {
        if (n.period) c.target = periodOf(c, n.period);
        if (e === 3 && n.param) c.portaSpeed = n.param;
      } else {
        if (e === 9) { if (n.param) c.offset = n.param * 256; }
        trigger(c, n);
      }
      switch (e) {
        case 4: if (x) c.vibSpeed = x; if (y) c.vibDepth = y; break;
        case 7: if (x) c.tremSpeed = x; if (y) c.tremDepth = y; break;
        case 11: jump = n.param; break;
        case 12: c.vol = Math.min(64, n.param); break;
        case 13: brk = x * 10 + y; if (brk > 63) brk = 0; if (jump < 0) jump = order + 1; break;
        case 15: if (n.param === 0) done = true; else if (n.param < 32) speed = n.param; else bpm = n.param; break;
        case 14:
          if (x === 1) c.period = Math.max(113, c.period - y);
          else if (x === 2) c.period = Math.min(856, c.period + y);
          else if (x === 4) c.vibWave = y;
          else if (x === 7) c.tremWave = y;
          else if (x === 6) {
            // pattern loop: E60 marks the row, E6y jumps back to it y times
            if (y === 0) c.loopRow = row;
            else {
              if (c.loopCount === 0) c.loopCount = y; else c.loopCount--;
              if (c.loopCount) { jump = order; brk = c.loopRow; }
            }
          }
          else if (x === 10) c.vol = Math.min(64, c.vol + y);
          else if (x === 11) c.vol = Math.max(0, c.vol - y);
          else if (x === 14) patDelay = y;
          break;
      }
    }
    if (done) break;
    for (let rep = 0; rep <= patDelay; rep++) {
      for (let t = 0; t < speed; t++) {
        for (let k = 0; k < nch; k++) {
          const c = ch[k], n = c.note, e = n.effect, x = n.param >> 4, y = n.param & 15;
          let per = c.period, vol = c.vol;
          if (t > 0 || rep > 0) {
            switch (e) {
              case 0: if (n.param) {
                const semis = [0, x, y][t % 3];
                if (semis) {
                  const tab = FT[c.ft & 15];
                  let i = 0;
                  for (let j = 1; j < 36; j++) if (Math.abs(tab[j] - c.period) < Math.abs(tab[i] - c.period)) i = j;
                  per = tab[Math.min(35, i + semis)];
                }
              } break;
              case 1: c.period = Math.max(113, c.period - n.param); per = c.period; break;
              case 2: c.period = Math.min(856, c.period + n.param); per = c.period; break;
              case 3: case 5:
                if (c.target) {
                  if (c.period < c.target) c.period = Math.min(c.target, c.period + c.portaSpeed);
                  else if (c.period > c.target) c.period = Math.max(c.target, c.period - c.portaSpeed);
                }
                per = c.period;
                break;
            }
            if (e === 4 || e === 6) c.vibPos += c.vibSpeed;
            if (e === 7) c.tremPos += c.tremSpeed;
            if (e === 5 || e === 6 || e === 10) {
              if (x) c.vol = Math.min(64, c.vol + x); else c.vol = Math.max(0, c.vol - y);
              vol = c.vol;
            }
            if (e === 14) {
              if (x === 9 && y && t % y === 0) { c.pos = 0; c.playing = !!c.smp; }
              if (x === 12 && t === y) { c.vol = 0; vol = 0; }
              if (x === 13 && t === y && c.delayed) {
                const d = c.delayed;
                if (d.sample && mod.samples[d.sample - 1]) { const s = mod.samples[d.sample - 1]; c.smp = s; c.vol = s.volume; c.ft = s.finetune; vol = c.vol; }
                trigger(c, d); per = c.period; c.delayed = null;
              }
            }
          }
          if (e === 4 || e === 6) per += (waveValue(c.vibWave, c.vibPos) * c.vibDepth) >> 7;
          if (e === 7) vol = Math.max(0, Math.min(64, vol + ((waveValue(c.tremWave, c.tremPos) * c.tremDepth) >> 6)));
          c.outPeriod = Math.max(113, per);
          c.outVol = vol;
        }
        // one tick: 2.5 / bpm seconds (CIA timing; vblank timing at 125 BPM is the same)
        const exact = rate * 2.5 / bpm + tickFrac;
        const n = Math.floor(exact);
        tickFrac = exact - n;
        mixTick(n);
      }
    }
    patDelay = 0;
    if (jump >= 0) {
      order = jump; row = brk >= 0 ? brk : 0;
    } else if (brk >= 0) { order++; row = brk; }
    else if (++row >= 64) { row = 0; order++; }
  }
  L = L.subarray(0, total); R = R.subarray(0, total);
  const out = new Float32Array(total);
  const g = 1.6 / Math.max(2, nch / 2);
  for (let i = 0; i < out.length; i++) out[i] = Math.max(-1, Math.min(1, (L[i] + R[i]) * g * 0.5));
  const res = { samples: out, rate, seconds: out.length / rate, rows };
  if (stereo) { res.left = Float32Array.from(L, (v) => Math.max(-1, Math.min(1, v * g))); res.right = Float32Array.from(R, (v) => Math.max(-1, Math.min(1, v * g))); }
  return res;
}

/** Builds a minimal M.K. module (for tests and as a starting point). */
export function buildMOD({ title = "", samples = [], orders = [0], patterns = [] }) {
  const npat = Math.max(1, patterns.length);
  const sdata = samples.reduce((n, s) => n + s.data.length, 0);
  const out = new Uint8Array(1084 + npat * 1024 + sdata);
  for (let i = 0; i < Math.min(20, title.length); i++) out[i] = title.charCodeAt(i);
  samples.forEach((s, i) => {
    const o = 20 + i * 30;
    for (let k = 0; k < Math.min(22, (s.name || "").length); k++) out[o + k] = s.name.charCodeAt(k);
    const w = (k, v) => { out[o + k] = (v >> 8) & 255; out[o + k + 1] = v & 255; };
    w(22, s.data.length >> 1); out[o + 24] = (s.finetune || 0) & 15; out[o + 25] = s.volume ?? 64;
    w(26, (s.loopStart || 0) >> 1); w(28, s.loopLen ? s.loopLen >> 1 : 1);
  });
  out[950] = orders.length; out[951] = 127;
  orders.forEach((p, i) => { out[952 + i] = p; });
  out.set([77, 46, 75, 46], 1080);
  patterns.forEach((rows, p) => rows.forEach((row, r) => row.forEach((n, c) => {
    const o = 1084 + p * 1024 + (r * 4 + c) * 4;
    out[o] = (n.sample & 0xF0) | ((n.period >> 8) & 15); out[o + 1] = n.period & 255;
    out[o + 2] = ((n.sample & 15) << 4) | (n.effect || 0); out[o + 3] = n.param || 0;
  })));
  let o = 1084 + npat * 1024;
  for (const s of samples) { out.set(new Uint8Array(s.data.buffer, s.data.byteOffset, s.data.length), o); o += s.data.length; }
  return out;
}

/** Source for including a MOD: project file + incbin, chip RAM, and what a replayer needs. */
export function modSource(target, { label, file, mod, chip = true, size = 0 }) {
  const lines = [];
  lines.push(`* ${file}: "${mod.title}", ${mod.channels} channels, ${mod.songLength} positions, ${mod.patterns.length} patterns, ${size} bytes.`);
  lines.push("* Playing it needs a replay routine (for example the ProTracker 2.3 replayer or The Player");
  lines.push("* 6.1): call its init with the module's address, then its music routine once a frame");
  lines.push("* (or from a CIA timer at 125 BPM). The module, samples included, must be in chip RAM.");
  if (chip && target === "amiga") lines.push(`\tsection\t${label},data_c`);
  lines.push("\tcnop\t0,2");
  lines.push(`${label}:`);
  lines.push(`\tincbin\t"${file}"`);
  lines.push(`${label}_end:`);
  return lines.join("\n");
}
