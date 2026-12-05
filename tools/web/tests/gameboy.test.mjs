import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { toolsFor } from "../../../web/tools/core.js";
import * as gb from "../../../web/tools/gameboy.js";
import { encodeTiles } from "../../../web/tools/tiles.js";
import { emptyMap } from "../../../web/tools/editor.js";
import { emptySong } from "../../../web/tools/tracker.js";
import { COLOR_FORMATS } from "../../../web/tools/image.js";

// --------------------------------------------------------------------- a small SM83 core
// Enough of the Game Boy CPU to run the routines the tools emit: memory-mapped I/O writes
// ($FF00-$FF7F) are logged, LY reads 144, VRAM has two banks (VBK) and CGB palette RAM
// is written through BCPS/BCPD and OCPS/OCPD.

class Sm83 {
  constructor(rom) {
    this.mem = new Uint8Array(0x10000);
    this.mem.set(rom.subarray(0, 0x8000));
    this.vram = [new Uint8Array(0x2000), new Uint8Array(0x2000)];
    this.bgPal = new Uint8Array(64); this.objPal = new Uint8Array(64);
    this.io = [];
    this.a = 0; this.b = 0; this.c = 0; this.d = 0; this.e = 0; this.h = 0; this.l = 0;
    this.sp = 0xFFFE; this.pc = 0; this.z = 0; this.n = 0; this.hf = 0; this.cf = 0;
    this.mem[0xFF40] = 0x91;
  }
  rd(a) {
    a &= 0xFFFF;
    if (a >= 0x8000 && a < 0xA000) return this.vram[this.mem[0xFF4F] & 1][a - 0x8000];
    if (a === 0xFF44) return 144;
    return this.mem[a];
  }
  wr(a, v) {
    a &= 0xFFFF; v &= 0xFF;
    if (a < 0x8000) throw new Error(`write to ROM at ${a.toString(16)}`);
    if (a >= 0x8000 && a < 0xA000) { this.vram[this.mem[0xFF4F] & 1][a - 0x8000] = v; return; }
    if (a >= 0xFF00 && a < 0xFF80) {
      this.io.push([a, v]);
      const pal = (ps, ram) => { const i = this.mem[ps]; ram[i & 63] = v; if (i & 0x80) this.mem[ps] = 0x80 | ((i + 1) & 63); };
      if (a === 0xFF69) { pal(0xFF68, this.bgPal); return; }
      if (a === 0xFF6B) { pal(0xFF6A, this.objPal); return; }
    }
    this.mem[a] = v;
  }
  get hl() { return (this.h << 8) | this.l; } set hl(v) { this.h = (v >> 8) & 255; this.l = v & 255; }
  get bc() { return (this.b << 8) | this.c; } set bc(v) { this.b = (v >> 8) & 255; this.c = v & 255; }
  get de() { return (this.d << 8) | this.e; } set de(v) { this.d = (v >> 8) & 255; this.e = v & 255; }
  get f() { return (this.z << 7) | (this.n << 6) | (this.hf << 5) | (this.cf << 4); }
  set f(v) { this.z = (v >> 7) & 1; this.n = (v >> 6) & 1; this.hf = (v >> 5) & 1; this.cf = (v >> 4) & 1; }
  imm() { return this.rd(this.pc++); }
  imm16() { const l = this.imm(); return l | (this.imm() << 8); }
  getR(i) { return [this.b, this.c, this.d, this.e, this.h, this.l, this.rd(this.hl), this.a][i]; }
  setR(i, v) {
    v &= 255;
    if (i === 6) this.wr(this.hl, v); else this[["b", "c", "d", "e", "h", "l", null, "a"][i]] = v;
  }
  getRR(i) { return [this.bc, this.de, this.hl, this.sp][i]; }
  setRR(i, v) { v &= 0xFFFF; if (i === 0) this.bc = v; else if (i === 1) this.de = v; else if (i === 2) this.hl = v; else this.sp = v; }
  push(v) { this.sp = (this.sp - 2) & 0xFFFF; this.wr(this.sp, v & 255); this.wr(this.sp + 1, v >> 8); }
  pop() { const v = this.rd(this.sp) | (this.rd(this.sp + 1) << 8); this.sp = (this.sp + 2) & 0xFFFF; return v; }
  cond(i) { return [!this.z, this.z, !this.cf, this.cf][i]; }
  alu(op, v) {
    const a = this.a;
    if (op === 0 || op === 1) { const c = op === 1 ? this.cf : 0; const r = a + v + c; this.hf = +((a & 15) + (v & 15) + c > 15); this.cf = +(r > 255); this.a = r & 255; this.n = 0; this.z = +(this.a === 0); return; }
    if (op === 2 || op === 3 || op === 7) { const c = op === 3 ? this.cf : 0; const r = a - v - c; this.hf = +((a & 15) - (v & 15) - c < 0); this.cf = +(r < 0); this.n = 1; this.z = +((r & 255) === 0); if (op !== 7) this.a = r & 255; return; }
    if (op === 4) { this.a = a & v; this.hf = 1; } else if (op === 5) { this.a = a ^ v; this.hf = 0; } else { this.a = a | v; this.hf = 0; }
    this.cf = 0; this.n = 0; this.z = +(this.a === 0);
  }
  cb() {
    const op = this.imm(), r = op & 7, y = (op >> 3) & 7;
    let v = this.getR(r);
    if (op < 0x40) {
      let c = this.cf;
      switch (y) {
        case 0: c = v >> 7; v = (v << 1) | c; break;
        case 1: c = v & 1; v = (v >> 1) | (c << 7); break;
        case 2: { const o = v >> 7; v = (v << 1) | this.cf; c = o; break; }
        case 3: { const o = v & 1; v = (v >> 1) | (this.cf << 7); c = o; break; }
        case 4: c = v >> 7; v <<= 1; break;
        case 5: c = v & 1; v = (v >> 1) | (v & 0x80); break;
        case 6: v = ((v & 15) << 4) | (v >> 4); c = 0; break;
        case 7: c = v & 1; v >>= 1; break;
      }
      v &= 255; this.setR(r, v); this.z = +(v === 0); this.n = 0; this.hf = 0; this.cf = c;
    } else if (op < 0x80) { this.z = +!((v >> y) & 1); this.n = 0; this.hf = 1; }
    else if (op < 0xC0) this.setR(r, v & ~(1 << y));
    else this.setR(r, v | (1 << y));
  }
  step() {
    const op = this.imm();
    const x = op >> 6, y = (op >> 3) & 7, z = op & 7, p = y >> 1;
    if (x === 1) { if (op === 0x76) throw new Error("HALT"); this.setR(y, this.getR(z)); return; }
    if (x === 2) { this.alu(y, this.getR(z)); return; }
    switch (op) {
      case 0x00: case 0xF3: case 0xFB: return;
      case 0x02: this.wr(this.bc, this.a); return;
      case 0x12: this.wr(this.de, this.a); return;
      case 0x22: this.wr(this.hl, this.a); this.hl = this.hl + 1; return;
      case 0x32: this.wr(this.hl, this.a); this.hl = this.hl - 1; return;
      case 0x0A: this.a = this.rd(this.bc); return;
      case 0x1A: this.a = this.rd(this.de); return;
      case 0x2A: this.a = this.rd(this.hl); this.hl = this.hl + 1; return;
      case 0x3A: this.a = this.rd(this.hl); this.hl = this.hl - 1; return;
      case 0x07: this.cf = this.a >> 7; this.a = ((this.a << 1) | this.cf) & 255; this.z = this.n = this.hf = 0; return;
      case 0x0F: this.cf = this.a & 1; this.a = (this.a >> 1) | (this.cf << 7); this.z = this.n = this.hf = 0; return;
      case 0x2F: this.a ^= 255; this.n = 1; this.hf = 1; return;
      case 0x37: this.cf = 1; this.n = this.hf = 0; return;
      case 0x18: { const e = (this.imm() << 24) >> 24; this.pc = (this.pc + e) & 0xFFFF; return; }
      case 0x20: case 0x28: case 0x30: case 0x38: { const e = (this.imm() << 24) >> 24; if (this.cond(y - 4)) this.pc = (this.pc + e) & 0xFFFF; return; }
      case 0xC3: this.pc = this.imm16(); return;
      case 0xE9: this.pc = this.hl; return;
      case 0xCD: { const t = this.imm16(); this.push(this.pc); this.pc = t; return; }
      case 0xC9: this.pc = this.pop(); return;
      case 0xE0: this.wr(0xFF00 | this.imm(), this.a); return;
      case 0xF0: this.a = this.rd(0xFF00 | this.imm()); return;
      case 0xE2: this.wr(0xFF00 | this.c, this.a); return;
      case 0xF2: this.a = this.rd(0xFF00 | this.c); return;
      case 0xEA: this.wr(this.imm16(), this.a); return;
      case 0xFA: this.a = this.rd(this.imm16()); return;
      case 0xCB: this.cb(); return;
      default: break;
    }
    if (x === 0) {
      if (z === 1) { if (y & 1) { const r = this.hl + this.getRR(p); this.hf = +(((this.hl & 0xFFF) + (this.getRR(p) & 0xFFF)) > 0xFFF); this.cf = +(r > 0xFFFF); this.n = 0; this.hl = r; } else this.setRR(p, this.imm16()); return; }
      if (z === 3) { this.setRR(p, this.getRR(p) + ((y & 1) ? -1 : 1)); return; }
      if (z === 4) { const v = (this.getR(y) + 1) & 255; this.hf = +((v & 15) === 0); this.z = +(v === 0); this.n = 0; this.setR(y, v); return; }
      if (z === 5) { const v = (this.getR(y) - 1) & 255; this.hf = +((v & 15) === 15); this.z = +(v === 0); this.n = 1; this.setR(y, v); return; }
      if (z === 6) { this.setR(y, this.imm()); return; }
    }
    if (x === 3) {
      if (z === 0 && y < 4) { if (this.cond(y)) this.pc = this.pop(); return; }
      if (z === 1 && !(y & 1)) { const v = this.pop(); if (p === 3) { this.a = v >> 8; this.f = v & 0xF0; } else this.setRR(p, v); return; }
      if (z === 5 && !(y & 1)) { this.push(p === 3 ? (this.a << 8) | this.f : this.getRR(p)); return; }
      if (z === 2 && y < 4) { const t = this.imm16(); if (this.cond(y)) this.pc = t; return; }
      if (z === 4 && y < 4) { const t = this.imm16(); if (this.cond(y)) { this.push(this.pc); this.pc = t; } return; }
      if (z === 6) { this.alu(y, this.imm()); return; }
    }
    throw new Error(`opcode ${op.toString(16)} at ${(this.pc - 1).toString(16)} not emulated`);
  }
  /** Calls a routine until it returns; returns the I/O writes it made. */
  call(addr, regs = {}) {
    Object.assign(this, regs);
    this.io = [];
    this.push(0xFFF0);
    this.pc = addr;
    for (let i = 0; i < 2000000 && this.pc !== 0xFFF0; i++) this.step();
    if (this.pc !== 0xFFF0) throw new Error("routine did not return");
    return this.io;
  }
}

const sym = (r, name) => {
  const s = r.symbols;
  const v = s instanceof Map ? s.get(name) : Array.isArray(s) ? (s.find((x) => x.name === name) || {}).value : s[name];
  if (v === undefined) throw new Error(`no symbol ${name}`);
  return Number(v);
};
const cpu = (r) => new Sm83(Uint8Array.from(r.bytes));
const hexw = (w) => w.map(([a, v]) => `${a.toString(16)}=${v.toString(16)}`).join(" ");

// ------------------------------------------------------------------------------- tests

test("gameboy: tools register under node", () => {
  const ids = toolsFor("gameboy").map((t) => t.id);
  for (const id of ["gb-tiles", "gbc-tiles", "gb-wave", "gb-sfx", "gb-tracker", "gb-header"]) assert(ids.includes(id), `${id} missing`);
  const cpuIds = toolsFor("lr35902").map((t) => t.id);
  assert(cpuIds.includes("gb-sfx") && !cpuIds.includes("gb-tiles"), "lr35902 gets the sound tools only");
});

test("gameboy: palette registers", () => {
  assertEqual(gb.paletteRegister([0, 1, 2, 3]), 0xE4, "E4");
  assertEqual(gb.shadeOf(0xE4, 3), 3, "shade");
  assertEqual(gb.inverseRegister(0x1B), [3, 2, 1, 0], "inverse of reversed");
  assertEqual(gb.lcdcValue({}), 0x91, "default LCDC");
  assertEqual(gb.lcdcValue({ signed: true, windowOn: true, sprites: true }), 0xE3, "LCDC with window");
});

function tileState(o = {}) {
  const t1 = Uint8Array.from({ length: 64 }, (_, i) => i & 3), t2 = Uint8Array.from({ length: 64 }, (_, i) => (i >> 3) & 3);
  const bg = emptyMap(32, 32), win = emptyMap(32, 32);
  bg.cells[0].tile = 1; bg.cells[33].tile = 1; bg.cells[19 + 17 * 32].tile = 1; win.cells[1].tile = 1;
  return { label: "pic", tiles: [t2, t1], bg, win, bgp: 0xE4, obp0: 0xD0, obp1: 0x1B, signed: false, mapW: 32, mapH: 32, emitWindow: false, windowOn: false, sprites: false, loader: true, scx: 3, scy: 4, wx: 7, wy: 100, ...o };
}

test("gameboy: DMG tiles, map and loader land in VRAM", () => {
  for (const o of [{}, { mapW: 20, mapH: 18 }, { signed: true, emitWindow: true, windowOn: true }]) {
    const st = tileState(o);
    const src = gb.dmgSource("gameboy", st);
    const r = check("gameboy", src);
    const tb = encodeTiles(st.tiles, "gb2");
    assert(contains(r.bytes, Array.from(tb)), "tile bytes");
    const m = cpu(r);
    const io = m.call(sym(r, "pic_load"));
    const base = st.signed ? 0x800 : 0;
    assertEqual(Array.from(m.vram[0].subarray(base, base + tb.length)), Array.from(tb), "tiles in VRAM");
    const one = st.signed ? 129 : 1, zero = st.signed ? 128 : 0;
    assertEqual([m.vram[0][0x1800], m.vram[0][0x1801], m.vram[0][0x1800 + 33]], [one, zero, one], "map cells");
    assertEqual(m.vram[0][0x1800 + 17 * 32 + 19], one, "the last screen cell");
    if (st.emitWindow) assertEqual(m.vram[0][0x1C01], one, "window map");
    const last = io.filter(([a]) => a === 0xFF40).pop();
    assertEqual(last[1], gb.lcdcValue(st), "LCDC turned on last");
    assert(io.some(([a, v]) => a === 0xFF47 && v === 0xE4) && io.some(([a, v]) => a === 0xFF49 && v === 0x1B), "palettes written");
    assert(io.some(([a, v]) => a === 0xFF43 && v === 3), "SCX");
  }
});

test("gameboy: tiles as a project file", () => {
  const st = tileState({ tileFile: "pic.2bpp", loader: false });
  const bytes = encodeTiles(st.tiles, "gb2");
  const r = check("gameboy", gb.dmgSource("gameboy", st), { "pic.2bpp": bytes });
  assert(contains(r.bytes, Array.from(bytes)), "incbin landed");
});

test("gameboy: warnings over 256 / 384 tiles", () => {
  const many = (n) => Array.from({ length: n }, (_, i) => Uint8Array.from({ length: 64 }, (_, k) => (i >> (k & 7)) & 3));
  assert(gb.dmgWarnings(tileState({ tiles: many(300) })).length === 1, "300 tiles warn");
  assert(/384/.test(gb.dmgWarnings(tileState({ tiles: many(400) }))[0]), "400 tiles warn about VRAM");
  const r = check("gameboy", gb.dmgSource("gameboy", tileState({ tiles: many(400), loader: false })));
  assert(r.ok, "still assembles");
});

test("gameboy: image import quantizes to 4 shades and dedupes", () => {
  const w = 32, hh = 8, data = new Uint8ClampedArray(w * hh * 4);
  for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) {
    const v = [255, 170, 85, 0][x >> 3];   // four tiles, one grey level each
    data.set([v, v, v, 255], (y * w + x) * 4);
  }
  const img = { width: w, height: hh, data };
  const r = gb.importDmg(img, { bgp: 0xE4, levels: "fixed" });
  assertEqual(r.tiles.length, 4, "four unique tiles");
  assertEqual(r.tiles.map((t) => t[0]), [0, 1, 2, 3], "white..black -> colours 0..3 through E4");
  const rev = gb.importDmg(img, { bgp: 0x1B, levels: "auto" });
  assertEqual(rev.tiles.map((t) => t[0]), [3, 2, 1, 0], "through a reversed BGP");
  // repeated tiles merge
  const img2 = { width: 16, height: 8, data: new Uint8ClampedArray(16 * 8 * 4).fill(255) };
  assertEqual(gb.importDmg(img2).tiles.length, 1, "blank tiles merge");
});

test("gameboy: screen view scroll and window", () => {
  const st = tileState({ scx: 0, scy: 0, windowOn: true, wx: 7 + 8, wy: 0 });
  const px = gb.renderScreen(st);
  assertEqual(px[0], st.tiles[1][0], "BG tile 1 at the top left");
  assertEqual(px[8 + 8], st.tiles[1][0], "window tile 1 at x 16 (window cell 1)");
});

test("gameboy: CGB palettes, both VRAM banks and attributes", () => {
  const tiles = Array.from({ length: 300 }, (_, i) => Uint8Array.from({ length: 64 }, (_, k) => ((i >> (k % 9)) ^ k) & 3));
  const map = emptyMap(32, 32);
  Object.assign(map.cells[0], { tile: 5, pal: 3, h: true, v: false, prio: true });
  Object.assign(map.cells[1], { tile: 260, pal: 7, h: false, v: true });
  const bgPal = Array.from({ length: 32 }, (_, i) => [i * 8, 255 - i * 8, (i * 37) & 255]);
  const objPal = Array.from({ length: 32 }, (_, i) => [255 - i * 8, i * 8, 0]);
  const st = { label: "cg", tiles, map, bgPal, objPal, mapW: 32, mapH: 32, loader: true };
  const r = check("gameboy", gb.cgbSource("gameboy", st));
  assertEqual(gb.cgbAttribute(map.cells[0]), 0x80 | 0x20 | 3, "attr 0");
  assertEqual(gb.cgbAttribute(map.cells[1]), 0x40 | 0x08 | 7, "attr 1");
  const m = cpu(r);
  m.call(sym(r, "cg_load"));
  const words = gb.cgbPaletteWords(bgPal);
  assertEqual(Array.from(m.bgPal.subarray(0, 4)), [words[0] & 255, words[0] >> 8, words[1] & 255, words[1] >> 8], "BG palette RAM");
  assertEqual(m.objPal[62] | (m.objPal[63] << 8), gb.cgbPaletteWords(objPal)[31], "OBJ palette RAM");
  assertEqual(Array.from(m.vram[0].subarray(0, 16)), Array.from(encodeTiles([tiles[0]], "gb2")), "bank 0 tile 0");
  assertEqual(Array.from(m.vram[1].subarray(16 * 4, 16 * 5)), Array.from(encodeTiles([tiles[260]], "gb2")), "bank 1 holds tile 260");
  assertEqual([m.vram[0][0x1800], m.vram[0][0x1801]], [5, 4], "map tile numbers (260 & 255)");
  assertEqual([m.vram[1][0x1800], m.vram[1][0x1801]], [0xA3, 0x4F], "attribute map");
  assertEqual(COLOR_FORMATS.bgr555.encode([255, 0, 0]), 0x1F, "bgr555 red");
});

test("gameboy: CGB image import picks palettes per tile", () => {
  const w = 16, hh = 8, data = new Uint8ClampedArray(w * hh * 4);
  for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) {
    const c = x < 8 ? ((x + y) & 1 ? [255, 0, 0] : [0, 0, 0]) : ((x + y) & 1 ? [0, 0, 255] : [0, 255, 0]);
    data.set([...c, 255], (y * w + x) * 4);
  }
  const r = gb.cgbImport({ width: w, height: hh, data });
  const c0 = r.map.cells[0], c1 = r.map.cells[1];
  const pal = (c) => r.palettes.slice(c.pal * 4, c.pal * 4 + 4).map((x) => x.join(","));
  assert(pal(c0).includes("255,0,0") && pal(c0).includes("0,0,0"), "tile 0's palette has red and black");
  assert(pal(c1).includes("0,0,255") && pal(c1).includes("0,255,0"), "tile 1's palette has blue and green");
  const st = { label: "im", tiles: r.tiles, map: r.map, bgPal: r.palettes, objPal: r.palettes, loader: false };
  check("gameboy", gb.cgbSource("gameboy", st));
});

test("gameboy: wave RAM bytes and play routine", () => {
  const st = { label: "w", samples: gb.WAVE_PRESETS.saw(), note: 57, vol: 2, len: 100, loader: true };
  const bytes = gb.waveBytes(st.samples);
  assertEqual(bytes[0], (st.samples[0] << 4) | st.samples[1], "upper nibble first");
  for (const k of Object.keys(gb.WAVE_PRESETS)) assertEqual(gb.WAVE_PRESETS[k]().length, 32, k);
  const r = check("gameboy", gb.waveSource("gameboy", st));
  assert(contains(r.bytes, bytes), "wave bytes");
  const io = cpu(r).call(sym(r, "w_play")).filter(([a]) => a !== 0xFF26 && a !== 0xFF25);
  assertEqual(hexw(io), hexw(gb.waveWrites(st)), "routine writes what the preview plays");
  const regs = gb.waveRegs(st);
  assertEqual(regs[2], 0x40, "NR32 50%");
  assertEqual(regs[1], 156, "NR31 = 256 - length");
  assert(Math.abs(gb.waveHz(gb.waveX(57)) - 220) < 1, "A3 on the wave channel");
  check("lr35902", gb.waveSource("lr35902", st));
});

test("gameboy: frequency formulas", () => {
  assertEqual(gb.pulseX(69), 1750, "A4 = 131072/(2048-1750) = 439.8 Hz");
  assert(Math.abs(gb.pulseHz(1750) - 440) < 1, "pulse Hz");
  assertEqual(gb.noiseHz(0x00), 524288, "fastest noise clock");
  assertEqual(gb.noiseHz(0x31), 524288 / 1 / 16, "s=3 r=1");
});

test("gameboy: sound effects encode, decode and replay through the SM83 player", () => {
  for (const [name, p] of Object.entries(gb.SFX_PRESETS)) {
    const st = { ...JSON.parse(JSON.stringify(p)), label: "snd", silence: true, player: true, prefix: "sfx", ram: 0xC100 };
    const frames = gb.sfxFrames(st);
    const data = gb.encodeSfx(frames);
    assertEqual(JSON.stringify(gb.decodeSfx(data)), JSON.stringify(frames.map((w) => w.map(([a, v]) => [a, v]))), `${name} round trip`);
    const r = check("gameboy", "NOP ; data at 0 would read as idle\n" + gb.sfxSource("gameboy", st));
    assert(contains(r.bytes, data), `${name} data`);
    const m = cpu(r);
    m.call(sym(r, "sfx_init"));
    m.call(sym(r, "sfx_play"), { hl: sym(r, "snd") });
    for (let f = 0; f < frames.length + 3; f++) {
      const io = m.call(sym(r, "sfx_update"));
      assertEqual(hexw(io), hexw(frames[f] || []), `${name} frame ${f}`);
    }
  }
});

test("gameboy: sfx registers and the emulation", () => {
  const st = { channel: 1, silence: false, steps: [gb.sfxStep({ frames: 3, note: 69, slide: 10, sweepPace: 1, sweepDir: 1, sweepShift: 2, len: 16 })] };
  const f = gb.sfxFrames(st);
  assertEqual(hexw(f[0]), hexw([[0xFF10, 0x1A], [0xFF11, 0x80 | 48], [0xFF12, 0xF2], [0xFF13, 1750 & 255], [0xFF14, 0x80 | 0x40 | 6]]), "trigger writes");
  assertEqual(hexw(f[1]), hexw([[0xFF13, (1760) & 255]]), "slide writes NR13 only");
  // a long wait record splits at 126 frames
  const long = gb.encodeSfx([[[0xFF12, 0xF0]], ...Array(200).fill([])]);
  assertEqual(long.slice(3), [0x80 | 126, 0x80 | 74, 0xFF], "waits");
  // the emulation: pulse frequency from zero crossings
  const apu = new gb.GbApu(48000);
  apu.write(0xFF26, 0x80); apu.write(0xFF25, 0xFF); apu.write(0xFF24, 0x77);
  apu.write(0xFF16, 0x80); apu.write(0xFF17, 0xF0); apu.write(0xFF18, 1750 & 255); apu.write(0xFF19, 0x80 | 6);
  const s = apu.render(48000);
  let x = 0;
  for (let i = 4801; i < s.length; i++) if (s[i - 1] < 0 && s[i] >= 0) x++;
  assert(Math.abs(x / 0.9 - 440) < 8, `pulse at ~440 Hz (got ${x / 0.9})`);
  // the sweep lowers the frequency until the channel stops (direction down)
  const sw = new gb.GbApu(48000);
  sw.write(0xFF10, 0x19); sw.write(0xFF11, 0x80); sw.write(0xFF12, 0xF0); sw.write(0xFF13, 0); sw.write(0xFF14, 0x87);
  sw.render(4800);
  assert(sw.ch[0].x < 0x700, "sweep moved the frequency down");
  // length stops a channel
  const ln = new gb.GbApu(48000);
  ln.write(0xFF21, 0xF0); ln.write(0xFF20, 63); ln.write(0xFF22, 0x20); ln.write(0xFF23, 0xC0);
  ln.render(960);
  assert(!ln.ch[3].on, "noise stopped after 1/256 s");
  const noise = gb.renderFrames([[[0xFF21, 0xF0], [0xFF22, 0x22], [0xFF23, 0x80]]], 48000, { tail: 0.2 });
  assert(noise.some((v) => Math.abs(v) > 0.05), "noise is audible");
});

test("gameboy: tracker data replays through the SM83 player like the preview", () => {
  const song = gb.demoSong();
  song.channels[1][5] = { note: -1, inst: 0, vol: null };
  song.channels[2][9] = { note: -1, inst: 0, vol: null };
  song.channels[0][31] = { note: 107, inst: 0, vol: 3 };
  const st = { label: "mus", ram: 0xC110, instruments: gb.DEFAULT_INSTRUMENTS(), wave: gb.WAVE_PRESETS.sine(), song };
  const r = check("gameboy", gb.songSource("gameboy", st));
  const cs = gb.compileSong(song, st.instruments, st.wave);
  const n = song.rows * song.speed * 2 + 5;
  const want = gb.songFrames(cs, n);
  const m = cpu(r);
  const init = m.call(sym(r, "mus_init"));
  for (let f = 0; f < n; f++) {
    const io = (f === 0 ? init : []).concat(m.call(sym(r, "mus_update")));
    assertEqual(hexw(io), hexw(want[f]), `frame ${f}`);
  }
  assert(want.some((w) => w.some(([a]) => a === 0xFF22)), "noise played");
  assert(want.some((w) => w.some(([a]) => a === 0xFF1E)), "wave played");
  const samples = gb.renderFrames(want, 48000, { tail: 0 });
  assert(samples.some((v) => Math.abs(v) > 0.1), "the song is audible");
  check("lr35902", gb.songSource("lr35902", st));
});

test("gameboy: tracker with 256 rows wraps", () => {
  const song = emptySong(4, 256, 1);
  song.channels[0][0] = { note: 60, inst: 0, vol: null };
  song.channels[0][255] = { note: 62, inst: 0, vol: null };
  const st = { label: "big", ram: 0xC200, instruments: gb.DEFAULT_INSTRUMENTS(), wave: gb.WAVE_PRESETS.sine(), song };
  const r = check("gameboy", gb.songSource("gameboy", st));
  const cs = gb.compileSong(song, st.instruments, st.wave);
  const want = gb.songFrames(cs, 260, { init: false });
  const m = cpu(r);
  m.call(sym(r, "big_init"));
  for (let f = 0; f < 260; f++) assertEqual(hexw(m.call(sym(r, "big_update"))), hexw(want[f]), `frame ${f}`);
  assert(want[256].length > 0, "row 0 again after 256 rows");
});

test("gameboy: cartridge header directives", () => {
  const base = gb.headerDefaults();
  let r = check("gameboy", gb.headerSource("gameboy", base));
  assertEqual(r.bytes.length, 0x8000, "32 KiB");
  assertEqual(String.fromCharCode(...r.bytes.slice(0x134, 0x13D)), "NECROGAME", "title");
  assertEqual(Array.from(r.bytes.slice(0x100, 0x104)), [0x00, 0xC3, 0x50, 0x01], "entry jump");
  const st = { ...base, title: "a very long title here", cgb: 0xC0, sgb: true, type: 0x1B, romSize: 2, ramSize: 4, license: "01", version: 3, destination: 0, manufacturer: "" };
  r = check("gameboy", gb.headerSource("gameboy", st));
  const b = r.bytes;
  assertEqual(b.length, 0x20000, "128 KiB from the ROM size");
  assertEqual(String.fromCharCode(...b.slice(0x134, 0x143)), "A VERY LONG TIT", "title cut to 15 with CGB");
  assertEqual([b[0x143], b[0x144], b[0x145], b[0x146], b[0x147], b[0x148], b[0x149], b[0x14A], b[0x14B], b[0x14C]],
    [0xC0, 0x30, 0x31, 0x03, 0x1B, 2, 4, 0, 0x33, 3], "fields");
  let hc = 0;
  for (let i = 0x134; i < 0x14D; i++) hc = (hc - b[i] - 1) & 255;
  assertEqual(b[0x14D], hc, "header checksum");
  r = check("gameboy", gb.headerSource("gameboy", { ...base, manufacturer: "ab12", title: "TWELVECHARSX", entry: "start", main: false }) + "start: JR start\n");
  assertEqual(String.fromCharCode(...r.bytes.slice(0x13F, 0x143)), "AB12", "manufacturer");
  assertEqual(String.fromCharCode(...r.bytes.slice(0x134, 0x13F)), "TWELVECHARS", "title cut to 11");
  assert(gb.headerWarnings({ ...base, type: 0x01, ramSize: 2 }).length > 0, "RAM on an MBC without RAM warns");
  assert(gb.headerWarnings({ ...base, type: 0x05, romSize: 5 }).length > 0, "MBC2 ROM limit warns");
  assertEqual(gb.headerWarnings({ ...base, type: 0x13, ramSize: 3, romSize: 6 }).length, 0, "MBC3 2 MiB + 32 KiB is fine");
});

test("gameboy: every tool opens and survives its controls being used (fake DOM)", async () => {
  const { withFakeDom, exercise } = await import("./gbsms_fakedom.mjs");
  await withFakeDom(() => {
    for (const tool of toolsFor("gameboy").filter((t) => t.targets !== "*")) {
      const { inserted, ctx } = exercise(tool, "gameboy");
      assert(inserted.length > 0, `${tool.id}: nothing inserted`);
      for (const src of inserted) check("gameboy", (/\.org/.test(src) ? "" : "NOP\n") + src, ctx.files);
    }
  });
});
