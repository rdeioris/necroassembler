import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { toolsFor } from "../../../web/tools/core.js";
import * as sms from "../../../web/tools/sms.js";
import { encodeTiles } from "../../../web/tools/tiles.js";
import { emptyMap } from "../../../web/tools/editor.js";
import { emptySong } from "../../../web/tools/tracker.js";
import { COLOR_FORMATS } from "../../../web/tools/image.js";

// --------------------------------------------------------------------- a small Z80 core
// Enough of the Z80 to run the routines the tools emit. OUT writes are logged; port $BF/$BE
// drive a minimal VDP (address latch, VRAM and CRAM writes with auto-increment).

class Z80 {
  constructor(rom, { gg = false } = {}) {
    this.mem = new Uint8Array(0x10000);
    this.mem.set(rom.subarray(0, 0xC000));
    this.a = this.b = this.c = this.d = this.e = this.h = this.l = 0;
    this.ix = 0; this.sp = 0xDFF0; this.pc = 0;
    this.zf = 0; this.cf = 0; this.sf = 0; this.nf = 0; this.hf = 0;
    this.out = [];
    this.vram = new Uint8Array(0x4000); this.cram = new Uint8Array(64); this.gg = gg;
    this.vlatch = null; this.vaddr = 0; this.vcode = 0;
  }
  rd(a) { return this.mem[a & 0xFFFF]; }
  wr(a, v) { a &= 0xFFFF; if (a < 0xC000) throw new Error(`write to ROM ${a.toString(16)}`); this.mem[a] = v & 255; }
  port(p, v) {
    p &= 0xFF; v &= 0xFF;
    this.out.push([p, v]);
    if (p === 0xBF) {
      if (this.vlatch === null) this.vlatch = v;
      else { this.vaddr = ((v & 0x3F) << 8) | this.vlatch; this.vcode = v >> 6; this.vlatch = null; }
    } else if (p === 0xBE) {
      this.vlatch = null;
      if (this.vcode === 3) this.cram[this.vaddr & (this.gg ? 63 : 31)] = v;
      else this.vram[this.vaddr & 0x3FFF] = v;
      this.vaddr = (this.vaddr + 1) & 0x3FFF;
    }
  }
  get hl() { return (this.h << 8) | this.l; } set hl(v) { this.h = (v >> 8) & 255; this.l = v & 255; }
  get bc() { return (this.b << 8) | this.c; } set bc(v) { this.b = (v >> 8) & 255; this.c = v & 255; }
  get de() { return (this.d << 8) | this.e; } set de(v) { this.d = (v >> 8) & 255; this.e = v & 255; }
  imm() { return this.rd(this.pc++); }
  imm16() { const l = this.imm(); return l | (this.imm() << 8); }
  disp() { return (this.imm() << 24) >> 24; }
  getR(i, ix = null) { return i === 6 ? this.rd(ix === null ? this.hl : ix) : [this.b, this.c, this.d, this.e, this.h, this.l, 0, this.a][i]; }
  setR(i, v, ix = null) { v &= 255; if (i === 6) this.wr(ix === null ? this.hl : ix, v); else this[["b", "c", "d", "e", "h", "l", null, "a"][i]] = v; }
  getRR(i) { return [this.bc, this.de, this.hl, this.sp][i]; }
  setRR(i, v) { v &= 0xFFFF; if (i === 0) this.bc = v; else if (i === 1) this.de = v; else if (i === 2) this.hl = v; else this.sp = v; }
  push(v) { this.sp = (this.sp - 2) & 0xFFFF; this.wr(this.sp, v & 255); this.wr(this.sp + 1, v >> 8); }
  pop() { const v = this.rd(this.sp) | (this.rd(this.sp + 1) << 8); this.sp = (this.sp + 2) & 0xFFFF; return v; }
  cond(i) { return [!this.zf, this.zf, !this.cf, this.cf, true, true, !this.sf, this.sf][i]; }
  alu(op, v) {
    const a = this.a;
    let r;
    if (op <= 1) { r = a + v + (op === 1 ? this.cf : 0); this.cf = +(r > 255); this.nf = 0; this.a = r & 255; }
    else if (op === 2 || op === 3 || op === 7) { r = a - v - (op === 3 ? this.cf : 0); this.cf = +(r < 0); this.nf = 1; if (op !== 7) this.a = r & 255; }
    else { this.a = op === 4 ? a & v : op === 5 ? a ^ v : a | v; r = this.a; this.cf = 0; this.nf = 0; }
    this.zf = +((r & 255) === 0); this.sf = (r >> 7) & 1;
  }
  step() {
    const op = this.imm();
    if (op === 0xDD) return this.stepIX();
    if (op === 0xED) {
      const o = this.imm();
      if (o === 0xB3) { do { this.port(this.c, this.rd(this.hl)); this.hl = this.hl + 1; this.b = (this.b - 1) & 255; } while (this.b); this.zf = 1; return; }
      throw new Error(`ED ${o.toString(16)} not emulated`);
    }
    if (op === 0xCB) {
      const o = this.imm(), r = o & 7, y = (o >> 3) & 7;
      if (o >= 0x40 && o < 0x80) { this.zf = +!((this.getR(r) >> y) & 1); return; }
      throw new Error(`CB ${o.toString(16)} not emulated`);
    }
    const x = op >> 6, y = (op >> 3) & 7, z = op & 7, p = y >> 1;
    if (x === 1) { if (op === 0x76) throw new Error("HALT"); this.setR(y, this.getR(z)); return; }
    if (x === 2) { this.alu(y, this.getR(z)); return; }
    switch (op) {
      case 0x00: case 0xF3: case 0xFB: return;
      case 0x0F: this.cf = this.a & 1; this.a = (this.a >> 1) | (this.cf << 7); return;
      case 0x07: this.cf = this.a >> 7; this.a = ((this.a << 1) | this.cf) & 255; return;
      case 0x10: { const e = this.disp(); this.b = (this.b - 1) & 255; if (this.b) this.pc = (this.pc + e) & 0xFFFF; return; }
      case 0x18: { const e = this.disp(); this.pc = (this.pc + e) & 0xFFFF; return; }
      case 0x20: case 0x28: case 0x30: case 0x38: { const e = this.disp(); if (this.cond(y - 4)) this.pc = (this.pc + e) & 0xFFFF; return; }
      case 0x22: { const a = this.imm16(); this.wr(a, this.l); this.wr(a + 1, this.h); return; }
      case 0x2A: { const a = this.imm16(); this.l = this.rd(a); this.h = this.rd(a + 1); return; }
      case 0x32: this.wr(this.imm16(), this.a); return;
      case 0x3A: this.a = this.rd(this.imm16()); return;
      case 0x0A: this.a = this.rd(this.bc); return;
      case 0x1A: this.a = this.rd(this.de); return;
      case 0x2F: this.a ^= 255; return;
      case 0xC3: this.pc = this.imm16(); return;
      case 0xCD: { const t = this.imm16(); this.push(this.pc); this.pc = t; return; }
      case 0xC9: this.pc = this.pop(); return;
      case 0xD3: this.port(this.imm(), this.a); return;
      case 0xEB: { const t = this.de; this.de = this.hl; this.hl = t; return; }
      default: break;
    }
    if (x === 0) {
      if (z === 1) { if (y & 1) { const r = this.hl + this.getRR(p); this.cf = +(r > 0xFFFF); this.hl = r; } else this.setRR(p, this.imm16()); return; }
      if (z === 3) { this.setRR(p, this.getRR(p) + ((y & 1) ? -1 : 1)); return; }
      if (z === 4) { const v = (this.getR(y) + 1) & 255; this.zf = +(v === 0); this.sf = v >> 7; this.setR(y, v); return; }
      if (z === 5) { const v = (this.getR(y) - 1) & 255; this.zf = +(v === 0); this.sf = v >> 7; this.setR(y, v); return; }
      if (z === 6) { this.setR(y, this.imm()); return; }
    }
    if (x === 3) {
      if (z === 0) { if (this.cond(y)) this.pc = this.pop(); return; }
      if (z === 1 && !(y & 1)) { const v = this.pop(); if (p === 3) { this.a = v >> 8; } else this.setRR(p, v); return; }
      if (z === 5 && !(y & 1)) { this.push(p === 3 ? this.a << 8 : this.getRR(p)); return; }
      if (z === 2) { const t = this.imm16(); if (this.cond(y)) this.pc = t; return; }
      if (z === 6) { this.alu(y, this.imm()); return; }
    }
    throw new Error(`opcode ${op.toString(16)} at ${(this.pc - 1).toString(16)} not emulated`);
  }
  stepIX() {
    const op = this.imm();
    if (op === 0x21) { this.ix = this.imm16(); return; }
    if (op === 0x23) { this.ix = (this.ix + 1) & 0xFFFF; return; }
    if ((op & 0xCF) === 0x09) { const p = (op >> 4) & 3; this.ix = (this.ix + (p === 2 ? this.ix : this.getRR(p))) & 0xFFFF; return; }
    if (op === 0x36) { const d = this.disp(); this.wr(this.ix + d, this.imm()); return; }
    if (op === 0xE5) { this.push(this.ix); return; }
    if (op === 0xE1) { this.ix = this.pop(); return; }
    if (op >= 0x40 && op < 0x80 && op !== 0x76) {
      const y = (op >> 3) & 7, z = op & 7;
      if (z === 6) { this.setR(y, this.rd(this.ix + this.disp())); return; }
      if (y === 6) { this.wr(this.ix + this.disp(), this.getR(z)); return; }
    }
    if (op >= 0x80 && op < 0xC0 && (op & 7) === 6) { this.alu((op >> 3) & 7, this.rd(this.ix + this.disp())); return; }
    throw new Error(`DD ${op.toString(16)} not emulated`);
  }
  call(addr, regs = {}) {
    Object.assign(this, regs);
    this.out = [];
    this.push(0xFFF0);
    this.pc = addr;
    for (let i = 0; i < 2000000 && this.pc !== 0xFFF0; i++) this.step();
    if (this.pc !== 0xFFF0) throw new Error("routine did not return");
    return this.out;
  }
}

const sym = (r, name) => { const v = r.symbols[name]; if (v === undefined) throw new Error(`no symbol ${name}`); return Number(v); };
const psgOut = (out) => out.filter(([p]) => p === 0x7F).map(([, v]) => v);
const hx = (a) => a.map((v) => v.toString(16).padStart(2, "0")).join(" ");

// ------------------------------------------------------------------------------- tests

test("sms: tools register under node", () => {
  const ids = toolsFor("sms").map((t) => t.id);
  for (const id of ["sms-tiles", "sms-psg", "sms-tracker", "sms-notes"]) assert(ids.includes(id), `${id} missing`);
  const z = toolsFor("z80").map((t) => t.id);
  assert(z.includes("sms-psg") && z.includes("sms-notes") && !z.includes("sms-tiles"), "z80 gets the sound tools only");
});

test("sms: name table entries and CRAM formats", () => {
  assertEqual(sms.nameEntry({ tile: 0x1FF, h: true, v: true, pal: 1, prio: true }), 0x1FFF, "all bits");
  assertEqual(sms.nameEntry({ tile: 300, h: false, v: true, pal: 0 }), 300 | 0x400, "vflip");
  assertEqual(sms.cramValues([[255, 0, 0], [0, 85, 255]], "sms").slice(0, 2), [0x03, 0x34], "sms6");
  assertEqual(sms.cramValues([[255, 0, 0], [0, 136, 255]], "gg").slice(0, 2), [0x00F, 0xF80], "gg12");
  assertEqual(sms.SMS_COLORS.length, 64, "64 colours");
});

function gfx(mode) {
  const tiles = Array.from({ length: 3 }, (_, i) => Uint8Array.from({ length: 64 }, (_, k) => (k * (i + 1) + i) & 15));
  const map = emptyMap(32, 28);
  Object.assign(map.cells[0], { tile: 2, h: true, pal: 1 });
  Object.assign(map.cells[32 * 27 + 31], { tile: 1, v: true, prio: true });
  const palette = Array.from({ length: 32 }, (_, i) => [(i * 40) & 255, (i * 85) & 255, 255 - i * 8]);
  return { label: "gfx", mode, tiles, map, palette, rows: 28, loader: true };
}

test("sms: tiles, name table and palette reach VRAM and CRAM", () => {
  for (const mode of ["sms", "gg"]) {
    const st = gfx(mode);
    const r = check("sms", sms.smsSource("sms", st));
    const tb = encodeTiles(st.tiles, "sms4");
    assert(contains(r.bytes, Array.from(tb)), "tile bytes");
    const m = new Z80(Uint8Array.from(r.bytes), { gg: mode === "gg" });
    m.call(sym(r, "gfx_load"));
    assertEqual(Array.from(m.vram.subarray(0, tb.length)), Array.from(tb), `${mode} tiles at $0000`);
    const e0 = sms.nameEntry(st.map.cells[0]), eLast = sms.nameEntry(st.map.cells[895]);
    assertEqual([m.vram[0x3800], m.vram[0x3801]], [e0 & 255, e0 >> 8], "first entry, little endian");
    assertEqual([m.vram[0x3800 + 1790], m.vram[0x3800 + 1791]], [eLast & 255, eLast >> 8], "last entry");
    const cram = sms.cramValues(st.palette, mode);
    if (mode === "gg") assertEqual([m.cram[2], m.cram[3]], [cram[1] & 255, cram[1] >> 8], "GG CRAM words");
    else assertEqual(Array.from(m.cram.subarray(0, 32)), cram, "SMS CRAM bytes");
  }
  const w = sms.smsWarnings({ ...gfx("sms"), tiles: Array.from({ length: 450 }, () => new Uint8Array(64)) });
  assert(w.length === 1 && /448/.test(w[0]), "warns over 448 tiles");
});

test("sms: image import with flips and two palettes", () => {
  const w = 16, hh = 8, data = new Uint8ClampedArray(w * hh * 4);
  for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) {
    const lx = x < 8 ? x : 15 - x;                  // the right tile mirrors the left one
    const c = lx < 3 ? [255, 0, 0] : lx < 6 ? [0, 255, 0] : [0, 0, 255];
    data.set([...c, 255], (y * w + x) * 4);
  }
  const r = sms.smsImport({ width: w, height: hh, data }, { mode: "sms", palettes: 2 });
  assertEqual(r.tiles.length, 1, "mirrored tile merged");
  assertEqual([r.map.cells[1].tile, r.map.cells[1].h], [0, true], "second cell flipped");
  assertEqual(r.palettes.length, 2, "two palettes");
  check("sms", sms.smsSource("sms", { label: "im", mode: "sms", tiles: r.tiles, map: r.map, palette: r.palettes.flat(), loader: false }));
});

test("sms: PSG byte formats and the emulation", () => {
  assertEqual(sms.toneBytes(1, 0x1FE), [0xAE, 0x1F], "tone latch + data");
  assertEqual(sms.attByte(3, 15), 0xFF, "noise off");
  assertEqual(sms.noiseByte(1, 2), 0xE6, "white noise, rate 2");
  assertEqual(sms.psgPeriod(440), 254, "A4 on NTSC");
  assertEqual(sms.psgPeriod(440, sms.PSG_PAL), 252, "A4 on PAL");
  const p = new sms.Psg(sms.PSG_NTSC, 48000);
  [...sms.toneBytes(0, 254), sms.attByte(0, 0)].forEach((b) => p.write(b));
  assertEqual(p.tone[0], 254, "period latched");
  const s = p.render(48000);
  let x = 0;
  for (let i = 4801; i < s.length; i++) if (s[i - 1] < 0 && s[i] >= 0) x++;
  assert(Math.abs(x / 0.9 - 440.4) < 6, `tone at ~440 Hz (got ${x / 0.9})`);
  assert(Math.abs(sms.PSG_VOLUME[1] - 0.794) < 0.01, "2 dB a step");
  const n = new sms.Psg(); n.write(0xE4); n.write(0xF0);
  assert(n.render(4800).some((v) => Math.abs(v) > 0.2), "noise audible");
  // periodic noise repeats every 16 shifts
  const q = new sms.Psg(); q.write(0xE0);
  const seen = []; for (let i = 0; i < 32; i++) { const fb = q.lfsr & 1; q.lfsr = (q.lfsr >> 1) | (fb << 15); seen.push(q.lfsr & 1); }
  assertEqual(seen.slice(0, 16), seen.slice(16), "periodic noise period 16");
});

test("sms: PSG sounds encode, decode and replay through the OTIR player", () => {
  for (const [name, mk] of Object.entries(sms.PSG_PRESETS)) {
    const st = { ...mk(), label: "snd" };
    const frames = sms.psgSfxFrames(st);
    const data = sms.encodePsgSfx(frames);
    assertEqual(JSON.stringify(sms.decodePsgSfx(data)), JSON.stringify(frames), `${name} round trip`);
    const r = check("sms", "NOP ; data at 0 would read as idle\n" + sms.psgSfxSource("sms", st));
    assert(contains(r.bytes, data), `${name} data`);
    const m = new Z80(Uint8Array.from(r.bytes));
    m.call(sym(r, "psg_init"));
    m.call(sym(r, "psg_play"), { hl: sym(r, "snd") });
    for (let f = 0; f < frames.length + 3; f++) assertEqual(hx(psgOut(m.call(sym(r, "psg_update")))), hx(frames[f] || []), `${name} frame ${f}`);
    check("z80", sms.psgSfxSource("z80", st));
  }
  const f = sms.psgSfxFrames(sms.psgDefaults({ channel: 1, note: 69, frames: 2, vol: [15, 15], pitch: [24, 25] }));
  assertEqual(hx(f[0]), hx([0xAE, 0x0F, 0xB0]), "first frame: period 254 and volume");
  assertEqual(hx(f[1]), hx([0xA0]), "a semitone up: period 240 needs the latch only");
  const linked = sms.psgSfxFrames(sms.psgDefaults({ channel: 3, rate: 3, white: 0, frames: 1, vol: [15], pitch: [24], note: 69 }));
  assertEqual(hx(linked[0]), hx([0xE3, 0xDF, 0xCE, 0x0F, 0xF0]), "noise with tone 3's period");
});

test("sms: tracker replays through the Z80 player like the preview", () => {
  const song = sms.demoPsgSong();
  song.channels[0][3] = { note: -1, inst: 0, vol: null };
  song.channels[2][20] = { note: 108, inst: 0, vol: 2 };
  song.channels[3][7] = { note: 69, inst: 6, vol: 9 };
  const instruments = [...sms.DEFAULT_PSG_INSTRUMENTS(), sms.psgInstrument({ name: "tuned noise", white: 0, rate: 3, env: [15, 10] })];
  for (const clock of ["ntsc", "pal"]) {
    const st = { label: "mus", ram: 0xC110, clock, a4: 440, instruments, song };
    const r = check("sms", sms.psgSongSource("sms", st));
    const cs = sms.compilePsgSong(song, instruments, st);
    const n = song.rows * song.speed * 2 + 3;
    const want = sms.psgSongFrames(cs, n);
    const m = new Z80(Uint8Array.from(r.bytes));
    assertEqual(hx(psgOut(m.call(sym(r, "mus_init")))), "9f bf df ff", "init silences");
    for (let f = 0; f < n; f++) assertEqual(hx(psgOut(m.call(sym(r, "mus_update")))), hx(want[f]), `${clock} frame ${f}`);
    assert(want.some((b) => b.includes(0xE3)), "linked noise played");
    const samples = sms.renderPsgFrames(want, { tail: 0 });
    assert(samples.some((v) => Math.abs(v) > 0.1), "audible");
    check("z80", sms.psgSongSource("z80", st));
  }
});

test("sms: tracker with 256 rows wraps", () => {
  const song = emptySong(4, 256, 1);
  song.channels[1][255] = { note: 60, inst: 0, vol: null };
  const st = { label: "big", ram: 0xC200, clock: "ntsc", instruments: sms.DEFAULT_PSG_INSTRUMENTS(), song };
  const r = check("sms", sms.psgSongSource("sms", st));
  const want = sms.psgSongFrames(sms.compilePsgSong(song, st.instruments, st), 300);
  const m = new Z80(Uint8Array.from(r.bytes));
  m.call(sym(r, "big_init"));
  for (let f = 0; f < 300; f++) assertEqual(hx(psgOut(m.call(sym(r, "big_update")))), hx(want[f]), `frame ${f}`);
});

test("sms: note tables", () => {
  const rows = sms.noteTable({ clock: "ntsc" });
  assertEqual(rows[0].period, 1017, "A2 on NTSC");
  assertEqual(rows.find((x) => x.note === 69).period, 254, "A4");
  for (const format of ["words", "split", "bytes"]) {
    for (const clock of ["ntsc", "pal"]) {
      const st = { label: "notes", clock, a4: 440, from: 45, to: 108, format, channel: 2, constants: true };
      const r = check("sms", sms.noteTableSource("sms", st));
      const t = sms.noteTable(st);
      const a4 = t.find((x) => x.note === 69).period;
      const want = format === "words" ? [a4 & 255, a4 >> 8] : format === "split" ? [a4 & 15, a4 >> 4] : sms.toneBytes(2, a4);
      assert(contains(r.bytes, want), `${format} ${clock}`);
      check("z80", sms.noteTableSource("z80", st));
    }
  }
  assertEqual(sms.periodTable().length, (108 - 45 + 1) * 2, "player table size");
  assertEqual(COLOR_FORMATS.gg12.encode([0, 0, 255]), 0xF00, "gg blue");
});

test("sms: every tool opens and survives its controls being used (fake DOM)", async () => {
  const { withFakeDom, exercise } = await import("./gbsms_fakedom.mjs");
  await withFakeDom(() => {
    for (const target of ["sms", "z80"]) {
      for (const tool of toolsFor(target).filter((t) => t.targets !== "*")) {
        const { inserted, ctx } = exercise(tool, target);
        assert(inserted.length > 0, `${tool.id}: nothing inserted`);
        for (const src of inserted) check(target, src, ctx.files);
      }
    }
  });
});
