// The NES sound tools' models and generators: sound effects, note tables, the music player
// and DPCM samples. Pure functions (no DOM), tested under node.
//
// Every 6502 routine here has a JS twin (sfxWrites, musicWrites) that does exactly what the
// routine does, frame by frame; the previews render the twin's register writes through the
// APU emulation in apu.js, and the tests run the assembled routine on a 6502 emulator and
// compare its writes with the twin's.

import { syntax } from "../core.js";
import { NTSC_CPU, PAL_CPU, LENGTHS, DMC_PERIODS, timerFor, freqOf } from "./apu.js";
import { noteFreq, noteLabel, noteName } from "../audio.js";

const hex2 = (n) => "$" + (n & 0xFF).toString(16).toUpperCase().padStart(2, "0");
const hex4 = (n) => "$" + (n & 0xFFFF).toString(16).toUpperCase().padStart(4, "0");
const I = "        ";
/** Assembly lines: strings, "label:" at column 0, instructions indented. */
const asm = (lines) => lines.map((l) => (l === "" || /^[A-Za-z_.@][\w.@]*:/.test(l) || /^[;]/.test(l) || /^\w+\s*=/.test(l) ? l : I + l)).join("\n");

export const CHANNELS = ["Pulse 1", "Pulse 2", "Triangle", "Noise"];

// ------------------------------------------------------------------------------ sound effects
//
// A sound effect drives one channel. Each frame (one NMI) sets that channel's four registers:
//   pulse    $4000 DDLC VVVV  duty, length halt / envelope loop, constant volume, volume or
//                             envelope period
//            $4001 EPPP NSSS  sweep enable, period, negate, shift
//            $4002 TTTT TTTT  timer low
//            $4003 LLLL LTTT  length index, timer high (writing it restarts the duty
//                             sequencer and the envelope: a click, so only when it changes)
//   triangle $4008 CRRR RRRR  control (length halt / linear hold), linear counter reload
//            $400A, $400B     timer, length (writing $400B reloads the linear counter)
//   noise    $400C --LC VVVV  as the pulse's
//            $400E M--- PPPP  mode (1: short 93-step sequence), period index
//            $400F LLLL L---  length index (restarts the envelope)
//
// Data: per effect  .db slot*2, frames+1  then per frame  .db flags, r0, r1, r2, r3
//   flags bit 0: write r1 ($4001/$4005, a sweep change), bit 1: write r3 (the high byte).
//   r0 and r2 are written every frame. The frame after the last silences the channel.

export function defaultFrame(ch) {
  return { duty: 2, vol: 15, constVol: true, loop: true, swEn: false, swP: 0, swNeg: false, swShift: 0,
    timer: ch === 2 ? 200 : ch === 3 ? 0 : 400, len: 1, retrigger: false, linear: 127, control: true, mode: false, period: 8 };
}

/** One frame's four register values for channel ch (0-3). */
export function sfxFrameRegs(ch, f) {
  const t = Math.max(0, Math.min(0x7FF, f.timer | 0));
  if (ch < 2) {
    return [((f.duty & 3) << 6) | (f.loop ? 0x20 : 0) | (f.constVol ? 0x10 : 0) | (f.vol & 15),
      (f.swEn ? 0x80 : 0) | ((f.swP & 7) << 4) | (f.swNeg ? 8 : 0) | (f.swShift & 7),
      t & 0xFF, ((f.len & 31) << 3) | (t >> 8)];
  }
  if (ch === 2) return [(f.control ? 0x80 : 0) | (f.linear & 0x7F), 0, t & 0xFF, ((f.len & 31) << 3) | (t >> 8)];
  return [(f.loop ? 0x20 : 0) | (f.constVol ? 0x10 : 0) | (f.vol & 15), 0, (f.mode ? 0x80 : 0) | (f.period & 15), (f.len & 31) << 3];
}

/** The bytes of an effect: header and frames (at most 254 frames). */
export function sfxEncode(effect) {
  const frames = effect.frames.slice(0, 254);
  const out = [effect.channel * 2, frames.length + 1];
  let prev = null;
  for (const f of frames) {
    const r = sfxFrameRegs(effect.channel, f);
    let flags = 0;
    if (!prev || r[1] !== prev[1]) flags |= 1;
    if (!prev || r[3] !== prev[3] || f.retrigger) flags |= 2;
    out.push(flags, ...r);
    prev = r;
  }
  return out;
}

/**
 * What sfx_update writes, frame by frame, for one effect played alone:
 * [[[addr, value], ...] per frame], the silencing frame included.
 */
export function sfxWrites(effect) {
  const b = sfxEncode(effect);
  const reg = 0x4000 + b[0] * 2;
  const frames = [];
  let p = 2;
  for (let left = b[1]; left > 0;) {
    left--;
    const w = [];
    if (left === 0) {
      if (reg === 0x4008) w.push([0x4008, 0x80], [0x400B, 0x80]);
      else w.push([reg, 0x30]);
    } else {
      const flags = b[p], r = b.slice(p + 1, p + 5);
      p += 5;
      w.push([reg, r[0]]);
      if (flags & 1) w.push([reg + 1, r[1]]);
      w.push([reg + 2, r[2]]);
      if (flags & 2) w.push([reg + 3, r[3]]);
    }
    frames.push(w);
  }
  return frames;
}

/** Writes before an effect plays: what sfx_init does. */
export const SFX_INIT_WRITES = [[0x4015, 0x0F], [0x4017, 0x40]];

/** A slide from one frame to another over n frames (for the quick builder). */
export function sfxSlide(ch, n, a, b) {
  const lerp = (x, y, k) => Math.round(x + (y - x) * k);
  return Array.from({ length: Math.max(1, n) }, (_, i) => {
    const k = n > 1 ? i / (n - 1) : 0;
    return { ...defaultFrame(ch), ...a, timer: lerp(a.timer, b.timer, k), vol: lerp(a.vol, b.vol, k), period: lerp(a.period, b.period, k), linear: a.linear };
  });
}

export const SFX_PRESETS = {
  jump: { channel: 0, frames: () => sfxSlide(0, 12, { duty: 2, timer: 500, vol: 15 }, { timer: 180, vol: 4 }) },
  coin: { channel: 1, frames: () => [...sfxSlide(1, 4, { duty: 1, timer: 0x0FD, vol: 15 }, { timer: 0x0FD, vol: 14 }), ...sfxSlide(1, 14, { duty: 1, timer: 0x0BD, vol: 14 }, { timer: 0x0BD, vol: 1 })] },
  laser: { channel: 0, frames: () => sfxSlide(0, 10, { duty: 0, timer: 60, vol: 15 }, { timer: 400, vol: 3 }) },
  sweep: { channel: 0, frames: () => [{ ...defaultFrame(0), duty: 2, timer: 700, swEn: true, swP: 1, swNeg: true, swShift: 2 }, ...Array.from({ length: 20 }, (_, i) => ({ ...defaultFrame(0), duty: 2, timer: 700, vol: 15 - (i >> 1), swEn: true, swP: 1, swNeg: true, swShift: 2 }))] },
  kick: { channel: 2, frames: () => sfxSlide(2, 6, { timer: 300, linear: 127 }, { timer: 1400 }) },
  explosion: { channel: 3, frames: () => sfxSlide(3, 30, { period: 12, vol: 15, mode: false }, { period: 15, vol: 0 }) },
  hit: { channel: 3, frames: () => sfxSlide(3, 8, { period: 6, vol: 15, mode: true }, { period: 9, vol: 2 }) },
};

/** Zero-page layout of the sfx player (19 bytes from base). */
export const sfxVars = (base) => ({ ptr: base, left: base + 8, tmp: base + 16, flags: base + 18 });

/** Effects as data plus the player (ca65 syntax). */
export function sfxSource(target, effects, { zp = 0xE0, player = true, prefix = "sfx" } = {}) {
  const s = syntax(target);
  const v = sfxVars(zp), P = prefix;
  const out = [s.comment([
    `Sound effects: ${effects.length}. Call ${P}_init once, ${P}_update once a frame (from the NMI),`,
    `and ${P}_play with the effect number in A (it takes over the effect's channel).`,
    `Effect data: .db channel*2, frames+1, then per frame .db flags, r0, r1, r2, r3`,
    `(flags bit 0: write the sweep register, bit 1: write the high byte).`,
  ].join("\n"))];
  if (player) {
    out.push(
      s.constant(`${P}_ptr`, v.ptr, true) + `            ; 4 pointers, one a channel (zero page)`,
      s.constant(`${P}_left`, v.left, true) + `           ; frames left + 1, a byte every other`,
      s.constant(`${P}_tmp`, v.tmp, true),
      s.constant(`${P}_flags`, v.flags, true),
      "",
      asm([
        `${P}_init:`,
        "LDA #$0F",
        "STA $4015               ; pulse 1, pulse 2, triangle and noise on",
        "LDA #$40",
        "STA $4017               ; 4-step frame counter, no frame IRQ",
        "LDA #0",
        "LDX #7",
        `.clear:`,
        `STA ${P}_left,X`,
        "DEX",
        "BPL .clear",
        "RTS",
        "",
        `; A = effect number`,
        `${P}_play:`,
        "ASL A",
        "TAY",
        `LDA ${P}_table,Y`,
        `STA ${P}_tmp`,
        `LDA ${P}_table+1,Y`,
        `STA ${P}_tmp+1`,
        "LDY #0",
        `LDA (${P}_tmp),Y         ; channel * 2`,
        "TAX",
        "LDA #0",
        `STA ${P}_left,X          ; stop what the channel plays first`,
        "CLC",
        `LDA ${P}_tmp`,
        "ADC #2",
        `STA ${P}_ptr,X`,
        `LDA ${P}_tmp+1`,
        "ADC #0",
        `STA ${P}_ptr+1,X`,
        "INY",
        `LDA (${P}_tmp),Y         ; frames + 1`,
        `STA ${P}_left,X`,
        "RTS",
        "",
        `; once a frame`,
        `${P}_update:`,
        "LDX #6                  ; channel * 2: noise, triangle, pulse 2, pulse 1",
        `.slot:`,
        `LDA ${P}_left,X`,
        "BEQ .next",
        "TXA",
        "ASL A",
        "TAY                     ; Y = channel * 4: its registers",
        `DEC ${P}_left,X`,
        "BEQ .quiet",
        `JSR ${P}_fetch`,
        `STA ${P}_flags`,
        `JSR ${P}_fetch`,
        "STA $4000,Y",
        `JSR ${P}_fetch`,
        `LSR ${P}_flags`,
        "BCC .no1",
        "STA $4001,Y",
        `.no1:`,
        `JSR ${P}_fetch`,
        "STA $4002,Y",
        `JSR ${P}_fetch`,
        `LSR ${P}_flags`,
        "BCC .next",
        "STA $4003,Y",
        "JMP .next",
        `.quiet:`,
        "CPY #8",
        "BEQ .tri",
        "LDA #$30                ; constant volume 0",
        "STA $4000,Y",
        "JMP .next",
        `.tri:`,
        "LDA #$80                ; linear counter 0, reloaded by the $400B write",
        "STA $4008",
        "STA $400B",
        `.next:`,
        "DEX",
        "DEX",
        "BPL .slot",
        "RTS",
        "",
        `${P}_fetch:`,
        `LDA (${P}_ptr,X)`,
        `INC ${P}_ptr,X`,
        "BNE .done",
        `INC ${P}_ptr+1,X`,
        `.done:`,
        "RTS",
      ]),
      "",
    );
  }
  out.push(s.label(`${P}_table`));
  if (effects.length) out.push(s.line(".dw " + effects.map((e, i) => `${P}_${effectLabel(e, i)}`).join(", ")));
  effects.forEach((e, i) => {
    const b = sfxEncode(e);
    out.push(s.comment(`${i}: ${e.name || "effect"} on ${CHANNELS[e.channel]}, ${e.frames.length} frames`));
    out.push(s.label(`${P}_${effectLabel(e, i)}`));
    out.push(s.data(b.slice(0, 2)));
    for (let k = 2; k < b.length; k += 5) out.push(s.data(b.slice(k, k + 5)));
  });
  return out.join("\n") + "\n";
}

export const effectLabel = (e, i) => (String(e.name || "fx").toLowerCase().replace(/[^a-z0-9_]+/g, "_").replace(/^_+|_+$/g, "") || "fx") + "_" + i;

// ---------------------------------------------------------------------------------- notes

/**
 * Timer periods for notes lo..hi (MIDI). channel: "pulse" (f = clock / (16 (t + 1))) or
 * "triangle" (f = clock / (32 (t + 1)): an octave lower for the same period).
 * Each entry: { note, name, freq, period (clamped to 0..$7FF), actual, cents, ok, why }.
 */
export function noteTable({ clock = NTSC_CPU, a4 = 440, lo = 33, hi = 108, channel = "pulse" } = {}) {
  const tri = channel === "triangle";
  const out = [];
  for (let n = lo; n <= hi; n++) {
    const f = noteFreq(n, a4);
    const raw = timerFor(f, clock, tri);
    const period = Math.max(0, Math.min(0x7FF, raw));
    const actual = freqOf(period, clock, tri);
    let ok = true, why = "";
    if (raw > 0x7FF) { ok = false; why = "too low: the timer has 11 bits"; }
    else if (!tri && raw < 8) { ok = false; why = "too high: the pulse channels mute timers below 8"; }
    else if (tri && raw < 2) { ok = false; why = "too high: ultrasonic"; }
    out.push({ note: n, name: noteName(n), freq: f, period, actual, cents: 1200 * Math.log2(actual / f), ok, why });
  }
  return out;
}

export function noteTableSource(target, opts = {}) {
  const s = syntax(target);
  const t = noteTable(opts);
  const name = opts.label || "notes";
  const clock = opts.clock || NTSC_CPU;
  const bad = t.filter((e) => !e.ok);
  const lines = [s.comment([
    `${opts.channel === "triangle" ? "Triangle" : "Pulse"} timer periods, ${clock === PAL_CPU ? "PAL" : clock === NTSC_CPU ? "NTSC" : clock + " Hz"}, A4 = ${opts.a4 || 440} Hz:`,
    `${t[0].name} to ${t[t.length - 1].name}, ${t.length} notes; index = MIDI note - ${t[0].note}.`,
    `Low byte -> $4002/$4006/$400A, high byte (3 bits) -> $4003/$4007/$400B.`,
    ...(bad.length ? [`Out of range (clamped): ${bad.map((e) => e.name.replace("-", "")).join(" ")}`] : []),
  ].join("\n"))];
  if (opts.constants) for (const e of t) lines.push(s.constant(`NOTE_${noteLabel(e.note)}`, e.note - t[0].note));
  lines.push(s.bytes(`${name}_lo`, t.map((e) => e.period & 0xFF)));
  lines.push(s.bytes(`${name}_hi`, t.map((e) => e.period >> 8)));
  return lines.join("\n") + "\n";
}

// ---------------------------------------------------------------------------------- music
//
// Song data, one stream a channel (each covers the song's rows, then loops):
//   $00-$5F  a note (index into the period table, which starts at MIDI note `base`); ends the row
//            noise: bits 0-3 the period index, bit 4 the mode
//   $60-$6F  instrument n
//   $70-$7F  channel volume n
//   $80-$BF  wait (n & $3F) + 1 rows; ends the row
//   $C0      note off; ends the row
//   $FF      back to the start of the stream
// Instruments: a $4000 byte (duty << 6 | $30, constant volume, length halted) and a volume
// envelope: one value 0-15 a frame, $FF after the last (held).
// The output volume is voltab[channel volume * 16 + envelope], about vol * env / 15.

export const MUSIC_BASE = 33;            // A1, the lowest note the pulse channels reach
export const MUSIC_NOTES = 96;

export function defaultInstruments() {
  return [
    { name: "lead", duty: 2, env: [15, 14, 13, 12, 11, 10, 10, 9, 9, 8], noise: false },
    { name: "pluck", duty: 1, env: [15, 12, 9, 7, 5, 4, 3, 2, 1, 0], noise: false },
    { name: "pad", duty: 0, env: [6, 9, 12, 13, 12, 11], noise: false },
    { name: "drum", duty: 2, env: [15, 11, 8, 5, 3, 1, 0], noise: false },
    { name: "hat", duty: 2, env: [10, 4, 1, 0], noise: true },
  ];
}

/** The note byte for a cell. */
export function noteIndex(ch, note, inst, base = MUSIC_BASE) {
  if (ch === 3) return ((inst && inst.noise) ? 0x10 : 0) | (15 - (note % 16));
  const i = note - base + (ch === 2 ? 12 : 0);    // the triangle sounds an octave lower
  return Math.max(0, Math.min(MUSIC_NOTES - 1, i));
}

/** A channel's stream bytes. */
export function encodeChannel(song, ch, instruments, base = MUSIC_BASE) {
  const out = [];
  let inst = 0, vol = 15, wait = 0;
  const flush = () => { while (wait > 0) { const n = Math.min(64, wait); out.push(0x80 | (n - 1)); wait -= n; } };
  for (let r = 0; r < song.rows; r++) {
    const c = song.channels[ch][r];
    if (c.note === null && c.vol === null) { wait++; continue; }
    flush();
    if (c.vol !== null && c.vol !== vol) { vol = c.vol & 15; out.push(0x70 | vol); }
    if (c.note === -1) out.push(0xC0);
    else if (c.note !== null) {
      const ci = Math.min(15, Math.min(instruments.length - 1, c.inst | 0));
      if (ci !== inst) { inst = ci; out.push(0x60 | inst); }
      out.push(noteIndex(ch, c.note, instruments[ci], base));
    } else out.push(0x80);
  }
  flush();
  out.push(0xFF);
  return out;
}

export function volTable() {
  return Array.from({ length: 256 }, (_, i) => {
    const v = i >> 4, e = i & 15;
    return v && e ? Math.max(1, Math.round(v * e / 15)) : 0;
  });
}

/** Everything the player reads, as plain arrays. */
export function musicData(song, instruments, { clock = NTSC_CPU, a4 = 440, base = MUSIC_BASE } = {}) {
  const insts = instruments.slice(0, 16);
  const notes = noteTable({ clock, a4, lo: base, hi: base + MUSIC_NOTES - 1 });
  return {
    speed: Math.max(1, Math.min(255, song.speed | 0)),
    streams: [0, 1, 2, 3].map((ch) => encodeChannel(song, ch, insts, base)),
    duty: insts.map((i) => ((i.duty & 3) << 6) | 0x30),
    env: insts.map((i) => [...(i.env.length ? i.env : [0]).slice(0, 64).map((v) => Math.max(0, Math.min(15, v | 0))), 0xFF]),
    lo: notes.map((e) => e.period & 0xFF),
    hi: notes.map((e) => e.period >> 8),
    voltab: volTable(),
  };
}

/** The JS twin of mus_init + mus_update: n frames of register writes. */
export function musicWrites(data, frames) {
  const ch = [0, 1, 2, 3].map(() => ({ pos: 0, wait: 0, inst: 0, on: 0, envpos: 0, note: 0, vol: 15, lasthi: 0xFF }));
  let tick = 0;
  const out = [];
  const row = (c, k) => {
    if (c.wait) { c.wait--; return; }
    const st = data.streams[k];
    for (let guard = 0; guard < 1000; guard++) {
      const b = st[c.pos++];
      if (b === 0xFF) { c.pos = 0; continue; }
      if (b < 0x60) { c.note = b; c.on = 1; c.envpos = 0; return; }
      if (b < 0x70) { c.inst = b & 15; continue; }
      if (b < 0x80) { c.vol = b & 15; continue; }
      if (b < 0xC0) { c.wait = b & 0x3F; return; }
      c.on = 0; return;
    }
  };
  for (let f = 0; f < frames; f++) {
    const w = [];
    if (tick === 0) { for (let k = 3; k >= 0; k--) row(ch[k], k); tick = data.speed; }
    tick--;
    for (let k = 3; k >= 0; k--) {
      const c = ch[k], reg = 0x4000 + k * 4;
      let level = 0;
      if (c.on) {
        const env = data.env[c.inst] || [0, 0xFF];
        level = env[c.envpos];
        if (env[c.envpos + 1] !== 0xFF) c.envpos++;
        level = data.voltab[(c.vol << 4) | level];
      }
      let hi = null;
      if (k === 3) {
        w.push([0x400C, level | 0x30]);
        if (c.on) { w.push([0x400E, ((c.note & 0x10) << 3) | (c.note & 15)]); hi = 0; }
      } else {
        if (k === 2) w.push([0x4008, level ? 0xFF : 0x80]);
        else w.push([reg, (data.duty[c.inst] ?? 0xB0) | level], [reg + 1, 0x08]);
        if (c.on) { w.push([reg + 2, data.lo[c.note]]); hi = data.hi[c.note]; }
      }
      if (hi !== null && hi !== c.lasthi) { c.lasthi = hi; w.push([reg + 3, hi]); }
    }
    out.push(w);
  }
  return out;
}

export const MUSIC_INIT_WRITES = [[0x4015, 0x0F], [0x4017, 0x40]];
export const musicVars = (zp, ram) => ({ ptr: zp, tmp: zp + 8, out: zp + 10, reg: zp + 11, ram, tick: ram + 56 });

/** Song data plus the player (ca65 syntax). */
export function musicSource(target, song, instruments, { zp = 0xD0, ram = 0x0300, clock = NTSC_CPU, a4 = 440, player = true } = {}) {
  const s = syntax(target);
  const d = musicData(song, instruments, { clock, a4 });
  const v = musicVars(zp, ram);
  const arrays = ["wait", "inst", "on", "envpos", "note", "vol", "lasthi"];
  const out = [s.comment([
    `Music: ${song.rows} rows, ${d.speed} frames a row, ${clock === PAL_CPU ? "PAL" : "NTSC"}.`,
    `Call mus_init once, then mus_update once a frame (from the NMI).`,
    `Zero page ${hex2(zp)}-${hex2(zp + 11)}, RAM ${hex4(ram)}-${hex4(ram + 56)}.`,
  ].join("\n"))];
  if (player) {
    out.push(
      s.constant("mus_ptr", v.ptr, true) + "            ; 4 stream pointers (zero page)",
      s.constant("mus_tmp", v.tmp, true),
      s.constant("mus_out", v.out, true),
      s.constant("mus_reg", v.reg, true),
      ...arrays.map((a, i) => s.constant(`mus_${a}`, ram + i * 8, true) + "        ; a byte every other, channel * 2"),
      s.constant("mus_tick", v.tick, true),
      "",
      asm([
        "mus_init:",
        "LDX #6",
        ".ch:",
        "LDA mus_starts,X",
        "STA mus_ptr,X",
        "LDA mus_starts+1,X",
        "STA mus_ptr+1,X",
        "LDA #0",
        "STA mus_wait,X",
        "STA mus_inst,X",
        "STA mus_on,X",
        "STA mus_envpos,X",
        "STA mus_note,X",
        "LDA #15",
        "STA mus_vol,X",
        "LDA #$FF",
        "STA mus_lasthi,X",
        "DEX",
        "DEX",
        "BPL .ch",
        "LDA #0",
        "STA mus_tick",
        "LDA #$0F",
        "STA $4015               ; pulse 1, pulse 2, triangle and noise on",
        "LDA #$40",
        "STA $4017               ; 4-step frame counter, no frame IRQ",
        "RTS",
        "",
        "mus_update:",
        "LDA mus_tick",
        "BNE .frame",
        "LDX #6",
        ".rows:",
        "JSR mus_row",
        "DEX",
        "DEX",
        "BPL .rows",
        "LDA mus_speed",
        "STA mus_tick",
        ".frame:",
        "DEC mus_tick",
        "LDX #6",
        ".out:",
        "JSR mus_output",
        "DEX",
        "DEX",
        "BPL .out",
        "RTS",
        "",
        "; reads channel X/2's commands up to the end of the row",
        "mus_row:",
        "LDA mus_wait,X",
        "BEQ .read",
        "DEC mus_wait,X",
        "RTS",
        ".read:",
        "LDA (mus_ptr,X)",
        "INC mus_ptr,X",
        "BNE .got",
        "INC mus_ptr+1,X",
        ".got:",
        "CMP #$FF",
        "BNE .cmd",
        "LDA mus_starts,X        ; end of the stream: loop",
        "STA mus_ptr,X",
        "LDA mus_starts+1,X",
        "STA mus_ptr+1,X",
        "JMP .read",
        ".cmd:",
        "CMP #$60",
        "BCC .note",
        "CMP #$70",
        "BCC .inst",
        "CMP #$80",
        "BCC .vol",
        "CMP #$C0",
        "BCC .wait",
        "LDA #0                  ; note off",
        "STA mus_on,X",
        "RTS",
        ".inst:",
        "AND #$0F",
        "STA mus_inst,X",
        "JMP .read",
        ".vol:",
        "AND #$0F",
        "STA mus_vol,X",
        "JMP .read",
        ".wait:",
        "AND #$3F",
        "STA mus_wait,X",
        "RTS",
        ".note:",
        "STA mus_note,X",
        "LDA #1",
        "STA mus_on,X",
        "LDA #0",
        "STA mus_envpos,X",
        "RTS",
        "",
        "; writes channel X/2's registers for this frame",
        "mus_output:",
        "LDA #0",
        "STA mus_out",
        "LDA mus_on,X",
        "BEQ .level",
        "LDY mus_inst,X",
        "LDA mus_env_lo,Y",
        "STA mus_tmp",
        "LDA mus_env_hi,Y",
        "STA mus_tmp+1",
        "LDY mus_envpos,X",
        "LDA (mus_tmp),Y         ; envelope value",
        "STA mus_out",
        "INY",
        "LDA (mus_tmp),Y",
        "CMP #$FF",
        "BEQ .hold",
        "INC mus_envpos,X",
        ".hold:",
        "LDA mus_vol,X",
        "ASL A",
        "ASL A",
        "ASL A",
        "ASL A",
        "ORA mus_out",
        "TAY",
        "LDA mus_voltab,Y",
        "STA mus_out",
        ".level:",
        "TXA",
        "ASL A",
        "TAY                     ; Y = channel * 4",
        "CPX #6",
        "BEQ .noise",
        "CPX #4",
        "BEQ .tri",
        "STY mus_reg",
        "LDY mus_inst,X",
        "LDA mus_duty,Y",
        "LDY mus_reg",
        "ORA mus_out",
        "STA $4000,Y",
        "LDA #$08                ; sweep off, negate: no muting by the sweep target",
        "STA $4001,Y",
        "JMP .period",
        ".tri:",
        "LDA mus_out",
        "BEQ .trioff",
        "LDA #$FF                ; control set: the linear counter holds at 127",
        "BNE .trion",
        ".trioff:",
        "LDA #$80                ; linear counter 0: the triangle stops",
        ".trion:",
        "STA $4008",
        "JMP .period",
        ".noise:",
        "LDA mus_out",
        "ORA #$30",
        "STA $400C",
        "LDA mus_on,X",
        "BEQ .done",
        "LDA mus_note,X",
        "AND #$10",
        "ASL A",
        "ASL A",
        "ASL A",
        "STA mus_reg",
        "LDA mus_note,X",
        "AND #$0F",
        "ORA mus_reg",
        "STA $400E",
        "LDA #0",
        "JMP .hi",
        ".period:",
        "LDA mus_on,X",
        "BEQ .done",
        "STY mus_reg",
        "LDY mus_note,X",
        "LDA mus_per_hi,Y",
        "PHA",
        "LDA mus_per_lo,Y",
        "LDY mus_reg",
        "STA $4002,Y",
        "PLA",
        ".hi:",
        "CMP mus_lasthi,X        ; the high byte restarts the sequencer: only when it changes",
        "BEQ .done",
        "STA mus_lasthi,X",
        "STA $4003,Y",
        ".done:",
        "RTS",
      ]),
      "",
    );
  }
  out.push(s.label("mus_starts"), s.line(".dw mus_ch0, mus_ch1, mus_ch2, mus_ch3"));
  out.push(s.bytes("mus_speed", [d.speed]));
  d.streams.forEach((st, i) => out.push(s.bytes(`mus_ch${i}`, st, { title: `${CHANNELS[i]}: ${st.length} bytes` })));
  out.push(s.bytes("mus_duty", d.duty, { title: "instruments: $4000 values (duty, constant volume, length halted)" }));
  out.push(s.label("mus_env_lo"), s.line(".db " + d.env.map((_, i) => `<mus_env${i}`).join(", ")));
  out.push(s.label("mus_env_hi"), s.line(".db " + d.env.map((_, i) => `>mus_env${i}`).join(", ")));
  d.env.forEach((e, i) => out.push(s.bytes(`mus_env${i}`, e, { comment: instruments[i] ? instruments[i].name : "" })));
  out.push(s.bytes("mus_per_lo", d.lo, { title: `timer periods from ${noteName(MUSIC_BASE)}, A4 = ${a4} Hz` }));
  out.push(s.bytes("mus_per_hi", d.hi));
  out.push(s.bytes("mus_voltab", d.voltab, { title: "channel volume * 16 + envelope -> volume" }));
  return out.join("\n") + "\n";
}

// ---------------------------------------------------------------------------------- DPCM

/** The register values and source for a DPCM sample stored as a project file. */
export function dpcmSource(target, { label = "sample", file = "sample.dmc", rateIndex = 15, loop = false, level = 64, L = 0, standard = "ntsc", player = true } = {}) {
  const s = syntax(target);
  const U = label.toUpperCase();
  const clock = standard === "pal" ? PAL_CPU : NTSC_CPU;
  const hz = Math.round(clock / DMC_PERIODS[standard][rateIndex]);
  const out = [
    s.comment([
      `DPCM sample: ${L * 16 + 1} bytes, rate ${rateIndex} (${hz} Hz), ${((L * 16 + 1) * 8 / hz).toFixed(3)} s.`,
      `The DMC reads samples from $C000-$FFFF, 64-byte aligned: $4012 = (address - $C000) / 64,`,
      `$4013 = (length - 1) / 16.`,
    ].join("\n")),
    s.line(".align 64"),
    s.incbin(label, file),
    s.line(`.assert ${label} >= $C000, "DPCM samples must be at $C000-$FFFF"`),
    s.constant(`${U}_FREQ`, (loop ? 0x40 : 0) | rateIndex, true) + `   ; $4010: ${loop ? "loop, " : ""}rate ${rateIndex}, no IRQ`,
    s.constant(`${U}_LEVEL`, level & 0x7F, true) + `   ; $4011: starting output level`,
    `${U}_ADDR = <((${label} - $C000) >> 6)   ; $4012`,
    s.constant(`${U}_LEN`, L, true) + `   ; $4013: ${L * 16 + 1} bytes`,
  ];
  if (player) {
    out.push("", asm([
      `play_${label}:`,
      "LDA #$0F",
      "STA $4015               ; stop the DMC (bit 4) so the sample restarts",
      `LDA #${U}_FREQ`,
      "STA $4010",
      `LDA #${U}_LEVEL`,
      "STA $4011",
      `LDA #${U}_ADDR`,
      "STA $4012",
      `LDA #${U}_LEN`,
      "STA $4013",
      "LDA #$1F",
      "STA $4015               ; start it",
      "RTS",
    ]));
  }
  return out.join("\n") + "\n";
}

export { LENGTHS };
