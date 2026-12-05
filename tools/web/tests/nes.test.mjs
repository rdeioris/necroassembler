// Tests for the NES tools (web/tools/nes.js and web/tools/nes/*.js).
// Generators are assembled with the real assembler; the 6502 routines they emit are run on the
// small 6502 emulator below, with the PPU and APU registers recorded, and compared with what
// the tools' JS models expect.
import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { allTools } from "../../../web/tools/core.js";
import "../../../web/tools/nes.js";
import {
  Apu, renderWrites, timerFor, NTSC_CPU, PAL_CPU, LENGTHS, dpcmEncode, dpcmDecode, DMC_PERIODS,
} from "../../../web/tools/nes/apu.js";
import {
  sfxEncode, sfxWrites, sfxSource, sfxFrameRegs, defaultFrame, SFX_PRESETS, SFX_INIT_WRITES,
  noteTable, noteTableSource, musicData, musicWrites, musicSource, encodeChannel, defaultInstruments,
  MUSIC_INIT_WRITES, dpcmSource, MUSIC_BASE,
} from "../../../web/tools/nes/sound.js";
import {
  chrBytes, chrFromBytes, blankChr, palettesBytes, DEFAULT_PALETTES, buildAttributes, attributesFromAreas,
  attrPalette, nametableBytes, cellsFromNametable, blankCells, renderNametable, convertImage, ppuSource,
  chrRomSource, metaspriteBytes, metaspriteSource, scanlineOverflow, oamAttr,
} from "../../../web/tools/nes/ppu.js";
import { MAPPERS, inesSource, headerBytes } from "../../../web/tools/nes/cart.js";
import { NES_PALETTE } from "../../../web/tools/image.js";
import { emptySong } from "../../../web/tools/tracker.js";
import { makeWav } from "../../../web/tools/audio.js";

// ------------------------------------------------------------------ a 6502 for the tests

class Cpu6502 {
  constructor(read, write) { this.read = read; this.write = write; this.a = 0; this.x = 0; this.y = 0; this.s = 0xFD; this.p = 0x24; this.pc = 0; this.cycles = 0; }
  r16(a) { return this.read(a) | (this.read((a + 1) & 0xFFFF) << 8); }
  r16zp(a) { return this.read(a & 0xFF) | (this.read((a + 1) & 0xFF) << 8); }
  push(v) { this.write(0x100 | this.s, v & 0xFF); this.s = (this.s - 1) & 0xFF; }
  pop() { this.s = (this.s + 1) & 0xFF; return this.read(0x100 | this.s); }
  nz(v) { v &= 0xFF; this.p = (this.p & ~0x82) | (v & 0x80) | (v ? 0 : 2); return v; }
  flag(m, on) { this.p = on ? this.p | m : this.p & ~m; }
  get c() { return this.p & 1; }
  adc(v) {
    const r = this.a + v + this.c;
    this.flag(0x40, (~(this.a ^ v) & (this.a ^ r) & 0x80) !== 0);
    this.flag(1, r > 0xFF);
    this.a = this.nz(r);
  }
  cmp(reg, v) { this.flag(1, reg >= v); this.nz(reg - v); }
  /** Calls the routine at addr and returns when it does (or after `limit` instructions). */
  call(addr, limit = 200000) {
    this.push(0xFF); this.push(0xFE);   // returns to $FFFF
    this.pc = addr;
    for (let n = 0; n < limit; n++) { if (this.pc === 0xFFFF) return; this.step(); }
    throw new Error(`routine at $${addr.toString(16)} did not return`);
  }
  step() {
    const op = this.read(this.pc);
    const pc = this.pc;
    const b1 = () => this.read((pc + 1) & 0xFFFF), w = () => this.r16((pc + 1) & 0xFFFF);
    // addressing: returns an address
    const modes = {
      imm: () => { this.pc += 2; return (pc + 1) & 0xFFFF; },
      zp: () => { this.pc += 2; return b1(); },
      zpx: () => { this.pc += 2; return (b1() + this.x) & 0xFF; },
      zpy: () => { this.pc += 2; return (b1() + this.y) & 0xFF; },
      abs: () => { this.pc += 3; return w(); },
      abx: () => { this.pc += 3; return (w() + this.x) & 0xFFFF; },
      aby: () => { this.pc += 3; return (w() + this.y) & 0xFFFF; },
      izx: () => { this.pc += 2; return this.r16zp((b1() + this.x) & 0xFF); },
      izy: () => { this.pc += 2; return (this.r16zp(b1()) + this.y) & 0xFFFF; },
    };
    const T = OPS[op];
    if (!T) throw new Error(`opcode $${op.toString(16)} at $${pc.toString(16)}`);
    const [name, mode] = T;
    this.cycles += 3;
    const addr = () => modes[mode]();
    const rmw = (f) => { if (mode === "acc") { this.pc += 1; this.a = this.nz(f(this.a)); } else { const a = addr(); this.write(a, this.nz(f(this.read(a)))); } };
    const branch = (cond) => { const off = b1(); this.pc += 2; if (cond) this.pc = (this.pc + ((off ^ 0x80) - 0x80)) & 0xFFFF; };
    switch (name) {
      case "LDA": this.a = this.nz(this.read(addr())); break;
      case "LDX": this.x = this.nz(this.read(addr())); break;
      case "LDY": this.y = this.nz(this.read(addr())); break;
      case "STA": this.write(addr(), this.a); break;
      case "STX": this.write(addr(), this.x); break;
      case "STY": this.write(addr(), this.y); break;
      case "ADC": this.adc(this.read(addr())); break;
      case "SBC": this.adc(this.read(addr()) ^ 0xFF); break;
      case "AND": this.a = this.nz(this.a & this.read(addr())); break;
      case "ORA": this.a = this.nz(this.a | this.read(addr())); break;
      case "EOR": this.a = this.nz(this.a ^ this.read(addr())); break;
      case "CMP": this.cmp(this.a, this.read(addr())); break;
      case "CPX": this.cmp(this.x, this.read(addr())); break;
      case "CPY": this.cmp(this.y, this.read(addr())); break;
      case "BIT": { const v = this.read(addr()); this.flag(2, !(v & this.a)); this.p = (this.p & 0x3F) | (v & 0xC0); break; }
      case "INC": rmw((v) => v + 1); break;
      case "DEC": rmw((v) => v - 1); break;
      case "ASL": rmw((v) => { this.flag(1, v & 0x80); return v << 1; }); break;
      case "LSR": rmw((v) => { this.flag(1, v & 1); return v >> 1; }); break;
      case "ROL": rmw((v) => { const c = this.c; this.flag(1, v & 0x80); return (v << 1) | c; }); break;
      case "ROR": rmw((v) => { const c = this.c; this.flag(1, v & 1); return (v >> 1) | (c << 7); }); break;
      case "INX": this.pc++; this.x = this.nz(this.x + 1); break;
      case "INY": this.pc++; this.y = this.nz(this.y + 1); break;
      case "DEX": this.pc++; this.x = this.nz(this.x - 1); break;
      case "DEY": this.pc++; this.y = this.nz(this.y - 1); break;
      case "TAX": this.pc++; this.x = this.nz(this.a); break;
      case "TAY": this.pc++; this.y = this.nz(this.a); break;
      case "TXA": this.pc++; this.a = this.nz(this.x); break;
      case "TYA": this.pc++; this.a = this.nz(this.y); break;
      case "TSX": this.pc++; this.x = this.nz(this.s); break;
      case "TXS": this.pc++; this.s = this.x; break;
      case "PHA": this.pc++; this.push(this.a); break;
      case "PLA": this.pc++; this.a = this.nz(this.pop()); break;
      case "PHP": this.pc++; this.push(this.p | 0x30); break;
      case "PLP": this.pc++; this.p = (this.pop() & 0xEF) | 0x20; break;
      case "CLC": this.pc++; this.flag(1, false); break;
      case "SEC": this.pc++; this.flag(1, true); break;
      case "CLI": this.pc++; this.flag(4, false); break;
      case "SEI": this.pc++; this.flag(4, true); break;
      case "CLD": this.pc++; this.flag(8, false); break;
      case "SED": this.pc++; this.flag(8, true); break;
      case "CLV": this.pc++; this.flag(0x40, false); break;
      case "NOP": this.pc++; break;
      case "BPL": branch(!(this.p & 0x80)); break;
      case "BMI": branch(this.p & 0x80); break;
      case "BVC": branch(!(this.p & 0x40)); break;
      case "BVS": branch(this.p & 0x40); break;
      case "BCC": branch(!(this.p & 1)); break;
      case "BCS": branch(this.p & 1); break;
      case "BNE": branch(!(this.p & 2)); break;
      case "BEQ": branch(this.p & 2); break;
      case "JMP": { const t = w(); this.pc = mode === "abs" ? t : this.read(t) | (this.read((t & 0xFF00) | ((t + 1) & 0xFF)) << 8); break; }
      case "JSR": { const t = w(); const ret = (pc + 2) & 0xFFFF; this.push(ret >> 8); this.push(ret); this.pc = t; break; }
      case "RTS": this.pc = ((this.pop() | (this.pop() << 8)) + 1) & 0xFFFF; break;
      case "RTI": this.p = (this.pop() & 0xEF) | 0x20; this.pc = this.pop() | (this.pop() << 8); break;
      default: throw new Error(`unhandled ${name}`);
    }
    this.pc &= 0xFFFF;
  }
}
const OPS = {};
const defOps = (name, list) => { for (const [op, mode] of list) OPS[op] = [name, mode]; };
const ALU = { ORA: 0x00, AND: 0x20, EOR: 0x40, ADC: 0x60, STA: 0x80, LDA: 0xA0, CMP: 0xC0, SBC: 0xE0 };
for (const [n, b] of Object.entries(ALU)) {
  defOps(n, [[b + 0x01, "izx"], [b + 0x05, "zp"], [b + 0x09, "imm"], [b + 0x0D, "abs"], [b + 0x11, "izy"], [b + 0x15, "zpx"], [b + 0x19, "aby"], [b + 0x1D, "abx"]].filter(([o]) => !(n === "STA" && o === 0x89)));
}
const RMW = { ASL: 0x00, ROL: 0x20, LSR: 0x40, ROR: 0x60 };
for (const [n, b] of Object.entries(RMW)) defOps(n, [[b + 0x06, "zp"], [b + 0x0A, "acc"], [b + 0x0E, "abs"], [b + 0x16, "zpx"], [b + 0x1E, "abx"]]);
defOps("INC", [[0xE6, "zp"], [0xEE, "abs"], [0xF6, "zpx"], [0xFE, "abx"]]);
defOps("DEC", [[0xC6, "zp"], [0xCE, "abs"], [0xD6, "zpx"], [0xDE, "abx"]]);
defOps("LDX", [[0xA2, "imm"], [0xA6, "zp"], [0xAE, "abs"], [0xB6, "zpy"], [0xBE, "aby"]]);
defOps("LDY", [[0xA0, "imm"], [0xA4, "zp"], [0xAC, "abs"], [0xB4, "zpx"], [0xBC, "abx"]]);
defOps("STX", [[0x86, "zp"], [0x8E, "abs"], [0x96, "zpy"]]);
defOps("STY", [[0x84, "zp"], [0x8C, "abs"], [0x94, "zpx"]]);
defOps("CPX", [[0xE0, "imm"], [0xE4, "zp"], [0xEC, "abs"]]);
defOps("CPY", [[0xC0, "imm"], [0xC4, "zp"], [0xCC, "abs"]]);
defOps("BIT", [[0x24, "zp"], [0x2C, "abs"]]);
const IMPL = { BRK: 0x00, PHP: 0x08, CLC: 0x18, PLP: 0x28, SEC: 0x38, RTI: 0x40, PHA: 0x48, CLI: 0x58, RTS: 0x60, PLA: 0x68, SEI: 0x78, DEY: 0x88, TXA: 0x8A, TYA: 0x98, TXS: 0x9A, TAY: 0xA8, TAX: 0xAA, CLV: 0xB8, TSX: 0xBA, INY: 0xC8, DEX: 0xCA, CLD: 0xD8, INX: 0xE8, NOP: 0xEA, SED: 0xF8 };
for (const [n, o] of Object.entries(IMPL)) if (n !== "BRK") OPS[o] = [n, "impl"];
const BR = { BPL: 0x10, BMI: 0x30, BVC: 0x50, BVS: 0x70, BCC: 0x90, BCS: 0xB0, BNE: 0xD0, BEQ: 0xF0 };
for (const [n, o] of Object.entries(BR)) OPS[o] = [n, "rel"];
OPS[0x4C] = ["JMP", "abs"]; OPS[0x6C] = ["JMP", "ind"]; OPS[0x20] = ["JSR", "abs"];

/**
 * A machine for an assembled program: 2 KiB RAM, the program's bytes mapped by the listing
 * (so code assembled anywhere runs), a PPU that records VRAM writes, and recorded APU writes.
 */
function machine(result, { prgOffset = null } = {}) {
  const mem = new Uint8Array(0x10000);
  if (prgOffset !== null) {
    // an NROM image: PRG after the 16-byte header, mapped to the top of the address space
    const prg = result.bytes.subarray(16, 16 + prgOffset);
    for (let a = 0x8000; a < 0x10000; a++) mem[a] = prg[(a - 0x8000) % prg.length];
  } else {
    for (const l of result.listing) for (let i = 0; i < l.length; i++) mem[(l.address + i) & 0xFFFF] = result.bytes[l.offset + i];
  }
  const vram = new Uint8Array(0x4000);
  const ppu = { ctrl: 0, mask: 0, addr: 0, latch: false };
  let apuWrites = [];
  const read = (a) => {
    if (a < 0x2000) return mem[a & 0x7FF];
    if (a < 0x4000) { if ((a & 7) === 2) { ppu.latch = false; return 0x80; } return 0; }
    return mem[a];
  };
  const write = (a, v) => {
    v &= 0xFF;
    if (a < 0x2000) { mem[a & 0x7FF] = v; return; }
    if (a < 0x4000) {
      const r = a & 7;
      if (r === 0) ppu.ctrl = v;
      else if (r === 1) ppu.mask = v;
      else if (r === 6) { ppu.addr = ppu.latch ? (ppu.addr & 0xFF00) | v : ((v & 0x3F) << 8) | (ppu.addr & 0xFF); ppu.latch = !ppu.latch; }
      else if (r === 7) {
        let p = ppu.addr & 0x3FFF;
        if (p >= 0x3F00) { p = 0x3F00 | (p & 0x1F); if ((p & 0x13) === 0x10) p &= ~0x10; }   // palette mirrors
        vram[p] = v;
        ppu.addr = (ppu.addr + (ppu.ctrl & 4 ? 32 : 1)) & 0x3FFF;
      }
      return;
    }
    if (a >= 0x4000 && a <= 0x4017) { apuWrites.push([a, v]); return; }
    if (a >= 0x8000) return;   // ROM (mapper registers)
    mem[a] = v;
  };
  const cpu = new Cpu6502(read, write);
  return { cpu, mem, vram, ppu, takeApu: () => { const w = apuWrites; apuWrites = []; return w; } };
}

const sym = (r, name) => { const v = r.symbols[name]; if (v === undefined) throw new Error(`no symbol ${name}`); return v; };

// --------------------------------------------------------------------------- registration

test("nes: the module registers its tools", () => {
  const ids = allTools().filter((t) => Array.isArray(t.targets) && t.targets.includes("nes")).map((t) => t.id);
  for (const id of ["nes-ppu", "nes-png", "nes-metasprite", "nes-sfx", "nes-notes", "nes-tracker", "nes-dpcm", "nes-ines"]) assert(ids.includes(id), `missing ${id}`);
  for (const t of allTools().filter((t) => t.id.startsWith("nes-"))) assert(t.name && t.group && t.description && typeof t.open === "function", `${t.id} incomplete`);
});

// ------------------------------------------------------------------------------------ PPU

test("nes: CHR round trip and plane layout", () => {
  const chr = blankChr();
  chr[0][1][0] = 3; chr[0][1][9] = 1; chr[1][255][63] = 2;
  const b = chrBytes(chr);
  assertEqual(b.length, 8192, "size");
  assertEqual(b[16], 0x80, "tile 1 row 0 low plane");
  assertEqual(b[24], 0x80, "tile 1 row 0 high plane");
  assertEqual(b[17], 0x40, "tile 1 row 1 low plane (pixel 1)");
  assertEqual(b[8191], 0x01, "last tile, last row, high plane");
  const back = chrFromBytes(b);
  assertEqual(back[0][1], chr[0][1], "decoded tile");
  assertEqual(back[1][255], chr[1][255], "decoded tile in the second table");
});

test("nes: palettes repeat the backdrop in every colour-0 slot", () => {
  const p = Uint8Array.from(DEFAULT_PALETTES); p[0] = 0x21; p[16] = 0x05; p[4] = 0x12;
  const b = palettesBytes(p);
  for (let i = 0; i < 32; i += 4) assertEqual(b[i], 0x21, `slot ${i}`);
  assertEqual(b[5], DEFAULT_PALETTES[5], "other entries kept");
});

test("nes: attribute table bits and conflicts", () => {
  const cells = blankCells();
  const set = (x, y, pal) => { cells[y * 32 + x].pal = pal; };
  // block (0,0): TL area 0 -> 1, TR area -> 2, BL -> 3, BR -> 0
  for (const [x, y] of [[0, 0], [1, 0], [0, 1], [1, 1]]) set(x, y, 1);
  for (const [x, y] of [[2, 0], [3, 0], [2, 1], [3, 1]]) set(x, y, 2);
  for (const [x, y] of [[0, 2], [1, 2], [0, 3], [1, 3]]) set(x, y, 3);
  // the last row of blocks (only its top half is on screen): cells y = 28, 29
  for (const [x, y] of [[30, 28], [31, 28], [30, 29], [31, 29]]) set(x, y, 2);
  // a conflict in area (5, 5): three cells palette 1, one palette 3
  set(10, 10, 1); set(11, 10, 1); set(10, 11, 1); set(11, 11, 3);
  const a = buildAttributes(cells);
  assertEqual(a.attr[0], 1 | (2 << 2) | (3 << 4), "block 0");
  assertEqual(a.attr[63], 2 << 2, "last block: top-right area");
  assertEqual(a.conflicts.length, 1, "one conflict");
  assertEqual([a.conflicts[0].x, a.conflicts[0].y, a.conflicts[0].pals], [5, 5, [1, 3]], "conflict place");
  assertEqual(a.areas[5 * 16 + 5], 1, "majority wins");
  assertEqual(attrPalette(a.attr, 2, 0), 2, "attrPalette");
  assertEqual(attrPalette(a.attr, 1, 3), 3, "attrPalette bottom left");
  const nt = nametableBytes(cells);
  assertEqual(nt.length, 1024, "nametable + attributes");
  const back = cellsFromNametable(nt);
  assertEqual(back[2].pal, 2, "palettes from the attribute table");
  assertEqual(attributesFromAreas(a.areas), a.attr, "areas -> attributes");
});

test("nes: PPU data and loader assemble and write the PPU", () => {
  const chr = blankChr();
  chr[0][1].fill(1); chr[0][2].fill(3);
  const cells = blankCells();
  cells.forEach((c, i) => { c.tile = i & 3 ? 1 : 2; c.pal = (i >> 6) & 3; });
  const nam = nametableBytes(cells);
  const pal = Uint8Array.from(DEFAULT_PALETTES);
  for (const data of ["incbin", "db"]) {
    for (const chrMode of ["rom", "ram"]) {
      const st = { prefix: "ppu", palettes: pal, nametable: nam, chr: chrBytes(chr), chrMode, data, ntAddr: 0x2400, bgTable: 1, sprTable: 0, zp: 0x10 };
      const files = { "ppu.chr": chrBytes(chr), "ppu.nam": nam };
      const src = [".cartridge", ".cartridge_prg_roms 2", `.cartridge_chr_roms ${chrMode === "rom" ? 1 : 0}`, ".org $8000 $FFFF",
        "reset:", "  JSR ppu_load", "loop: JMP loop", "nmi: RTI", ppuSource("nes", st), ".goto $FFFA", ".dw nmi, reset, nmi",
        chrMode === "rom" ? chrRomSource("nes", st) : ""].join("\n");
      const r = check("nes", src, files);
      assertEqual(r.bytes.length, 16 + 32768 + (chrMode === "rom" ? 8192 : 0), `${data}/${chrMode}: ROM size`);
      if (chrMode === "rom") assert(contains(r.bytes.subarray(16 + 32768), chrBytes(chr).subarray(0, 64)), "CHR ROM content");
      const m = machine(r, { prgOffset: 32768 });
      m.cpu.call(sym(r, "ppu_load"));
      assertEqual(Array.from(m.vram.subarray(0x2400, 0x2800)), Array.from(nam), `${data}/${chrMode}: nametable in VRAM`);
      assertEqual(Array.from(m.vram.subarray(0x3F00, 0x3F20)).slice(0, 16), Array.from(palettesBytes(pal)).slice(0, 16), "palettes in VRAM");
      if (chrMode === "ram") assertEqual(Array.from(m.vram.subarray(0, 8192)), Array.from(chrBytes(chr)), "CHR RAM");
      assertEqual(m.ppu.ctrl, 0x80 | 0x10 | 1, "PPUCTRL: NMI, background at $1000, nametable 1");
      assertEqual(m.ppu.mask, 0x1E, "PPUMASK");
    }
  }
});

test("nes: image conversion fits palettes per 16x16 area", () => {
  // four quadrants split on 16-pixel boundaries, each with a two-colour checker from a different hue, on black
  const img = { width: 256, height: 240, data: new Uint8ClampedArray(256 * 240 * 4) };
  const hues = [[0x16, 0x27], [0x12, 0x21], [0x1A, 0x2A], [0x14, 0x24]];
  for (let y = 0; y < 240; y++) for (let x = 0; x < 256; x++) {
    const q = (y < 128 ? 0 : 2) + (x < 128 ? 0 : 1);
    const c = (x >> 3) % 4 === 0 ? [0, 0, 0] : NES_PALETTE[hues[q][((x >> 2) ^ (y >> 2)) & 1]];
    const o = (y * 256 + x) * 4;
    img.data.set([...c, 255], o);
  }
  const r = convertImage(img);
  assertEqual(r.warnings, [], "no warnings");
  assertEqual(r.backdrop, 0x0F, "black backdrop");
  // every original colour must be in some palette, and areas of a quadrant share a palette
  const used = new Set(Array.from(r.palettes.subarray(0, 16)));
  for (const h of hues) for (const c of h) assert(used.has(c), `colour $${c.toString(16)} missing`);
  const q0 = r.areas[0], q1 = r.areas[15], q2 = r.areas[14 * 16], q3 = r.areas[14 * 16 + 15];
  assertEqual(new Set([q0, q1, q2, q3]).size, 4, "four palettes for four quadrants");
  // the preview equals the source exactly
  const pv = renderNametable(r.tiles.concat([]), Array.from(r.nametable, (t, i) => ({ tile: t, pal: 0 })), r.palettes, r.areas);
  let diff = 0;
  for (let i = 0; i < 256 * 240 * 4; i++) if ((i & 3) !== 3 && pv.data[i] !== img.data[i]) diff++;
  assertEqual(diff, 0, "the NES rendering matches the image");
  assert(r.tiles.length <= 256, "tile count");
});

test("nes: image conversion warns about too many tiles", () => {
  const img = { width: 256, height: 240, data: new Uint8ClampedArray(256 * 240 * 4) };
  let seed = 7;
  for (let i = 0; i < 256 * 240; i++) { seed = (seed * 1103515245 + 12345) & 0x7FFFFFFF; const v = (seed >> 16) & 1 ? 255 : 0; img.data.set([v, v, v, 255], i * 4); }
  const r = convertImage(img);
  assert(r.warnings.some((w) => /unique tiles/.test(w)), "warns");
});

// ----------------------------------------------------------------------------- metasprites

test("nes: metasprite bytes, overflow and draw routine", () => {
  const sprites = Array.from({ length: 9 }, (_, i) => ({ x: i * 8 - 32, y: -8, tile: i, table: 1, pal: i & 3, h: i === 1, v: i === 2, behind: i === 3 }));
  const ms = { name: "row", sprites };
  assertEqual(metaspriteBytes(ms, false).slice(0, 9), [9, 0xF8, 0, 0, 0xE0, 0xF8, 1, 0x41, 0xE8], "bytes");
  assertEqual(oamAttr(sprites[2]), 0x82, "v flip + palette 2");
  assertEqual(oamAttr(sprites[3]), 0x23, "behind + palette 3");
  assertEqual(metaspriteBytes(ms, true)[2], 0x01, "8x16: tile 0 from the $1000 table");
  assertEqual(scanlineOverflow(sprites, false).length, 8, "8 overflowing lines");
  assertEqual(scanlineOverflow(sprites.slice(0, 8), true).length, 0, "8 sprites are fine");
  const src = ".org $C000\n" + metaspriteSource("nes", [ms, { name: "small", sprites: sprites.slice(0, 2) }], { zp: 0x20 });
  const r = check("nes", src);
  const m = machine(r);
  const table = sym(r, "ms_table");
  const first = m.mem[table] | (m.mem[table + 1] << 8);
  m.mem[0x20] = first & 0xFF; m.mem[0x21] = first >> 8; m.mem[0x22] = 100; m.mem[0x23] = 50;
  m.cpu.x = 8;
  m.cpu.call(sym(r, "ms_draw"));
  assertEqual(m.cpu.x, 8 + 36, "X advanced");
  assertEqual(Array.from(m.mem.subarray(0x208, 0x210)), [42, 0, 0, 68, 42, 1, 0x41, 76], "OAM bytes");
});

// ---------------------------------------------------------------------------------- APU

test("nes: APU pulse pitch and duty", () => {
  const t = timerFor(440);
  assertEqual(t, 253, "A4 timer");
  const w = [[[0x4015, 1], [0x4000, 0xBF], [0x4001, 0x08], [0x4002, t & 255], [0x4003, t >> 8]]];
  const { samples, rate } = renderWrites(w, { tail: 30 });
  // count rising zero crossings over half a second
  let n = 0;
  for (let i = rate * 0.1; i < rate * 0.35; i++) if (samples[i - 1] < 0 && samples[i] >= 0) n++;
  const f = n / 0.25;
  assert(Math.abs(f - 440) < 8, `pitch ${f}`);
  // 12.5% duty: high a little over 1/8 of the time
  const w2 = [[[0x4015, 1], [0x4000, 0x3F], [0x4001, 0x08], [0x4002, t & 255], [0x4003, t >> 8]]];
  const s2 = renderWrites(w2, { tail: 30 }).samples;
  let hi = 0, tot = 0;
  for (let i = rate * 0.1; i < rate * 0.3; i++) { tot++; if (s2[i] > 0) hi++; }
  assert(hi / tot < 0.25, `duty ${hi / tot}`);
});

test("nes: APU sweep, length counter, triangle and noise", () => {
  // the sweep unit raises the pitch (negate) until the period gets below 8, then mutes
  const apu = new Apu();
  apu.write(0x4015, 0x0F);
  apu.write(0x4000, 0xBF); apu.write(0x4001, 0x89 | 0x00); apu.write(0x4002, 0x00); apu.write(0x4003, 0x02);
  apu.run(29830 * 10);
  assert(apu.p1.timer < 0x200, `sweep moved the period: ${apu.p1.timer}`);
  // sweep target over $7FF mutes even with the sweep off
  const a2 = new Apu();
  a2.write(0x4015, 1); a2.write(0x4000, 0xBF); a2.write(0x4001, 0x00); a2.write(0x4002, 0x00); a2.write(0x4003, 0x04);
  assert(a2.p1.muted(), "period $400 with shift 0, no negate: muted");
  a2.write(0x4001, 0x08);
  assert(!a2.p1.muted(), "negate on: not muted");
  // length counter: index 3 = 2 half frames
  const a3 = new Apu();
  a3.write(0x4015, 1); a3.write(0x4000, 0x9F); a3.write(0x4002, 0x80); a3.write(0x4003, 3 << 3);
  assertEqual(a3.p1.length, LENGTHS[3], "loaded");
  a3.run(29830);
  assertEqual(a3.p1.length, 0, "counted down");
  // triangle: the linear counter stops it
  const a4 = new Apu();
  a4.write(0x4015, 4); a4.write(0x4008, 0x04); a4.write(0x400A, 0x40); a4.write(0x400B, 0x08);
  a4.run(29830 * 2);
  assertEqual(a4.tri.linear, 0, "linear counter ran out");
  // noise: mode 1 repeats every 93 steps (from most seeds), mode 0 every 32767
  const a5 = new Apu();
  a5.noise.mode = true;
  const seen = [];
  for (let i = 0; i < 200; i++) { seen.push(a5.noise.lfsr); a5.noise.count = 0; a5.noise.tick(); }
  const k = seen.indexOf(seen[150], 151 - 100);
  assertEqual(150 - k, 93, "short mode period");
  a5.noise.mode = false; a5.noise.lfsr = 1;
  let steps = 0;
  do { a5.noise.count = 0; a5.noise.tick(); steps++; } while (a5.noise.lfsr !== 1 && steps < 40000);
  assertEqual(steps, 32767, "long mode period");
});

// --------------------------------------------------------------------------------- notes

test("nes: note tables", () => {
  const t = noteTable({ lo: 21, hi: 120 });
  const a4 = t.find((e) => e.note === 69);
  assertEqual(a4.period, 253, "A4 NTSC pulse");
  assertEqual(noteTable({ clock: PAL_CPU, lo: 69, hi: 69 })[0].period, 235, "A4 PAL pulse");
  assertEqual(noteTable({ channel: "triangle", lo: 57, hi: 57 })[0].period, 253, "A3 triangle = A4 pulse period");
  assert(!t.find((e) => e.note === 21).ok, "A0 out of range on the pulse");
  assert(t.find((e) => e.note === 33).ok, "A1 in range");
  assert(!noteTable({ a4: 480, lo: 127, hi: 127 })[0].ok, "G9 at A4 = 480: period below 8");
  assert(t.find((e) => e.note === 120).ok, "C9 still plays");
  assertEqual(noteTable({ a4: 432, lo: 69, hi: 69 })[0].period, Math.round(NTSC_CPU / (16 * 432)) - 1, "tuning");
  const src = noteTableSource("nes", { lo: 45, hi: 50, constants: true, label: "nt" });
  const r = check("nes", src);
  const want = noteTable({ lo: 45, hi: 50 });
  assert(contains(r.bytes, want.map((e) => e.period & 255)), "low bytes");
  assert(contains(r.bytes, want.map((e) => e.period >> 8)), "high bytes");
  check("6502", noteTableSource("6502", { lo: 21, hi: 120 }));
});

// ---------------------------------------------------------------------------- sound effects

test("nes: sound effect encoding", () => {
  const f0 = { ...defaultFrame(0), duty: 1, vol: 9, swEn: true, swP: 3, swNeg: true, swShift: 2, timer: 0x2AB, len: 1 };
  assertEqual(sfxFrameRegs(0, f0), [0x79, 0xBA, 0xAB, 0x0A], "pulse registers");
  assertEqual(sfxFrameRegs(2, { ...defaultFrame(2), timer: 0x123, linear: 0x40, control: true, len: 0 }), [0xC0, 0, 0x23, 0x01], "triangle registers");
  assertEqual(sfxFrameRegs(3, { ...defaultFrame(3), vol: 5, mode: true, period: 9, len: 2 }), [0x35, 0, 0x89, 0x10], "noise registers");
  const e = { channel: 1, frames: [f0, { ...f0, timer: 0x2A0 }, { ...f0, timer: 0x1A0, swEn: false }] };
  const b = sfxEncode(e);
  assertEqual(b.slice(0, 2), [2, 4], "header");
  assertEqual([b[2], b[7], b[12]], [3, 0, 3], "flags: first frame all, then only changes");
  const w = sfxWrites(e);
  assertEqual(w.length, 4, "frames + silence");
  assertEqual(w[3], [[0x4004, 0x30]], "silenced");
});

test("nes: the sound effect player matches its model", () => {
  const effects = Object.entries(SFX_PRESETS).map(([name, p]) => ({ name, channel: p.channel, frames: p.frames() }));
  const src = ".org $C000\n" + sfxSource("nes", effects, { zp: 0xE0 });
  const r = check("nes", src);
  check("6502", sfxSource("6502", effects));
  effects.forEach((e, i) => {
    const m = machine(r);
    m.cpu.call(sym(r, "sfx_init"));
    assertEqual(m.takeApu(), SFX_INIT_WRITES, "init writes");
    m.cpu.a = i;
    m.cpu.call(sym(r, "sfx_play"));
    const want = sfxWrites(e);
    for (let f = 0; f < want.length + 3; f++) {
      m.cpu.call(sym(r, "sfx_update"));
      assertEqual(m.takeApu(), want[f] || [], `${e.name} frame ${f}`);
    }
  });
  // two effects on different channels at once
  const m = machine(r);
  m.cpu.call(sym(r, "sfx_init")); m.takeApu();
  m.cpu.a = 0; m.cpu.call(sym(r, "sfx_play"));
  m.cpu.a = 5; m.cpu.call(sym(r, "sfx_play"));
  m.cpu.call(sym(r, "sfx_update"));
  const got = m.takeApu();
  assertEqual(got, [...sfxWrites(effects[5])[0], ...sfxWrites(effects[0])[0]], "noise then pulse 1");
  // rendering through the APU makes sound
  const s = renderWrites([SFX_INIT_WRITES, ...sfxWrites(effects[0])]).samples;
  assert(s.some((v) => Math.abs(v) > 0.05), "audible");
});

// --------------------------------------------------------------------------------- music

function demoSong() {
  const song = emptySong(4, 32, 4);
  const put = (ch, r, note, inst = 0, vol = null) => { song.channels[ch][r] = { note, inst, vol }; };
  [60, 64, 67, 72, 67, 64].forEach((n, i) => put(0, i * 4, n, 0));
  put(0, 26, -1);
  put(1, 0, 48, 2, 8); put(1, 16, 50, 1); put(1, 20, null, 0, 3);
  [36, 36, 43, 41].forEach((n, i) => put(2, i * 8, n, 3));
  put(2, 30, -1);
  for (let r = 0; r < 32; r += 2) put(3, r, 60 + (r & 7), r % 8 ? 4 : 3);
  return song;
}

test("nes: music stream encoding", () => {
  const song = emptySong(4, 70, 6);
  song.channels[0][0] = { note: 45, inst: 1, vol: 7 };
  song.channels[0][2] = { note: -1, inst: 0, vol: null };
  song.channels[0][69] = { note: null, inst: 0, vol: 3 };
  const st = encodeChannel(song, 0, defaultInstruments());
  assertEqual(st, [0x77, 0x61, 45 - MUSIC_BASE, 0x80, 0xC0, 0xBF, 0x81, 0x73, 0x80, 0xFF], "stream");
  const tri = encodeChannel({ rows: 1, channels: [[], [], [{ note: 45, inst: 0, vol: null }]] }, 2, defaultInstruments());
  assertEqual(tri[0], 45 - MUSIC_BASE + 12, "triangle an octave down in the table");
  const noise = encodeChannel({ rows: 1, channels: [[], [], [], [{ note: 61, inst: 4, vol: null }]] }, 3, defaultInstruments());
  assertEqual(noise, [0x64, 0x10 | (15 - 13), 0xFF], "noise: mode from the instrument, period from the note");
});

test("nes: the music player matches its model", () => {
  const song = demoSong(), insts = defaultInstruments();
  for (const target of ["nes", "6502"]) {
    const src = ".org $C000\n" + musicSource(target, song, insts, { zp: 0xD0, ram: 0x0300 });
    const r = check(target, src);
    const data = musicData(song, insts);
    assert(contains(r.bytes, data.streams[3]), "noise stream in the output");
    const want = musicWrites(data, 300);
    const m = machine(r);
    m.cpu.call(sym(r, "mus_init"));
    assertEqual(m.takeApu(), MUSIC_INIT_WRITES, "init");
    for (let f = 0; f < 300; f++) {
      m.cpu.call(sym(r, "mus_update"));
      assertEqual(m.takeApu(), want[f], `${target} frame ${f}`);
    }
  }
  const frames = musicWrites(musicData(song, insts), song.rows * song.speed);
  const s = renderWrites([MUSIC_INIT_WRITES, ...frames]).samples;
  assert(s.some((v) => Math.abs(v) > 0.05), "audible");
});

// ---------------------------------------------------------------------------------- DPCM

test("nes: DPCM encoding, lengths and source", () => {
  const rate = 44100;
  const sine = Float32Array.from({ length: 4410 }, (_, i) => 0.8 * Math.sin(2 * Math.PI * 110 * i / rate));
  const e = dpcmEncode(sine, rate, { rateIndex: 15 });
  assertEqual(e.bytes.length, e.L * 16 + 1, "length is L*16+1");
  assertEqual(e.L, Math.ceil((Math.ceil(4410 * (NTSC_CPU / 54) / rate / 8) - 1) / 16), "L");
  const dec = dpcmDecode(e.bytes, e.level);
  // the decoded wave follows the input
  let err = 0;
  const step = NTSC_CPU / 54 / rate;
  for (let i = 100; i < 4000; i++) err += Math.abs(dec[Math.round(i * step)] - sine[i] * 127 / 128);
  assert(err / 3900 < 0.1, `tracking error ${err / 3900}`);
  // long samples are cut at 4081 bytes
  const long = dpcmEncode(new Float32Array(44100 * 2), rate, { rateIndex: 15 });
  assert(long.truncated && long.bytes.length === 4081 && long.L === 255, "truncated");
  // source: aligned at $C000+
  const src = ".org $C000\n.db 1, 2, 3\n" + dpcmSource("nes", { label: "boom", file: "boom.dmc", rateIndex: 14, L: e.L, level: 64 });
  const r = check("nes", src, { "boom.dmc": e.bytes });
  const addr = sym(r, "boom");
  assertEqual(addr, 0xC040, "64-byte aligned");
  assertEqual(sym(r, "BOOM_ADDR"), 1, "$4012 value");
  assertEqual(sym(r, "BOOM_FREQ"), 14, "$4010 value");
  assertEqual(sym(r, "BOOM_LEN"), e.L, "$4013 value");
  const m = machine(r);
  m.cpu.call(sym(r, "play_boom"));
  assertEqual(m.takeApu(), [[0x4015, 0x0F], [0x4010, 14], [0x4011, 64], [0x4012, 1], [0x4013, e.L], [0x4015, 0x1F]], "register writes");
  // below $C000 the assert fires
  const low = assembleFails(".org $8000\n" + dpcmSource("nes", { label: "boom", file: "boom.dmc", L: e.L }), { "boom.dmc": e.bytes });
  assert(low, "rejected below $C000");
  // the APU's DMC plays it from memory
  const mem = new Uint8Array(0x10000); mem.set(e.bytes, 0xC000);
  const out = renderWrites([[[0x4010, 15], [0x4011, 64], [0x4012, 0], [0x4013, e.L], [0x4015, 0x10]]], { tail: 10, memory: (a) => mem[a] }).samples;
  assert(out.some((v) => Math.abs(v) > 0.05), "DMC audible");
});

import { assemble } from "../harness.mjs";
function assembleFails(src, files) { return !assemble(src, "nes", files).ok; }

// ------------------------------------------------------------------------------- iNES

test("nes: iNES header and skeleton for every mapper", () => {
  for (const m of MAPPERS) {
    for (const prg of m.prg) {
      for (const chr of m.chr) {
        if (m.id === 7 && prg < 2) continue;
        const st = { mapper: m.id, prg, chr, mirroring: m.id === 0 ? 1 : 0, battery: m.id === 1, skeleton: true, chrFile: chr ? "g.chr" : "" };
        const files = { "g.chr": new Uint8Array(8192).fill(0x5A) };
        const r = check("nes", inesSource("nes", st), files);
        assertEqual(Array.from(r.bytes.subarray(0, 16)), Array.from(headerBytes(st)), `${m.name} ${prg}/${chr} header`);
        assertEqual(r.bytes.length, 16 + prg * 16384 + chr * 8192, `${m.name} ${prg}/${chr} size`);
        // the reset vector of the last bank points into it
        const last = r.bytes.subarray(16 + prg * 16384 - 6, 16 + prg * 16384);
        const reset = last[2] | (last[3] << 8);
        assert(reset >= 0x8000, `${m.name}: reset vector ${reset.toString(16)}`);
        if (chr) assertEqual(r.bytes[16 + prg * 16384], 0x5A, "CHR file in bank 0");
      }
    }
    const h = check("nes", inesSource("nes", { mapper: m.id, prg: m.prg[0], chr: m.chr[0], mirroring: 2, battery: true, skeleton: false }));
    assertEqual(Array.from(h.bytes.subarray(0, 8)), Array.from(headerBytes({ mapper: m.id, prg: m.prg[0], chr: m.chr[0], mirroring: m.mirroring === "single" ? 0 : 2, battery: true })).slice(0, 8), `${m.name} header only`);
  }
  assertEqual(Array.from(headerBytes({ mapper: 4, prg: 8, chr: 16, mirroring: 1, battery: true })).slice(4, 8), [8, 16, 0x43, 0x00], "MMC3 bytes");
});

test("nes: NROM skeleton boots", () => {
  const r = check("nes", inesSource("nes", { mapper: 0, prg: 2, chr: 1, mirroring: 1, skeleton: true }));
  const m = machine(r, { prgOffset: 32768 });
  const reset = m.mem[0xFFFC] | (m.mem[0xFFFD] << 8);
  m.cpu.pc = reset;
  for (let i = 0; i < 20000 && m.cpu.pc !== sym(r, "main"); i++) m.cpu.step();
  assertEqual(m.cpu.pc, sym(r, "main"), "reaches main");
  assertEqual(m.mem[0x200], 0xFF, "OAM buffer hidden");
  assertEqual(m.cpu.s, 0xFF, "stack");
});

// ------------------------------------------------------------------- the UI, on a fake DOM
// Not a browser, but enough of one to open every tool and press its buttons, so a typo in the
// UI code shows up here.

function fakeDom() {
  class El {
    constructor(tag) {
      this.tagName = tag.toUpperCase(); this.children = []; this.style = {}; this.attrs = {}; this.listeners = {};
      this.className = ""; this.textContent = ""; this.value = ""; this.checked = false; this.disabled = false; this.dataset = {};
      this.classList = { add() {}, remove() {}, toggle() {}, contains: () => false };
    }
    append(...c) { for (const x of c) { this.children.push(x); if (x && typeof x === "object") x.parentNode = this; } }
    replaceChildren(...c) { this.children = []; this.append(...c); }
    setAttribute(k, v) { this.attrs[k] = v; if (k === "value") this.value = v; if (k === "type") this.type = v; }
    getAttribute(k) { return this.attrs[k]; }
    addEventListener(t, f) { (this.listeners[t] ||= []).push(f); }
    removeEventListener() {}
    fire(t, ev = {}) { for (const f of this.listeners[t] || []) f({ preventDefault() {}, target: this, button: 0, buttons: 1, clientX: 1, clientY: 1, shiftKey: false, key: "", ...ev }); }
    click() { this.fire("click"); }
    getContext() { return { putImageData() {}, drawImage() {}, getImageData() {} }; }
    getBoundingClientRect() { return { left: 0, top: 0, width: this.width || 1, height: this.height || 1 }; }
    querySelector() { return null; }
    closest() { return null; }
    focus() {}
    scrollIntoView() {}
  }
  const saved = {};
  const set = (k, v) => { saved[k] = Object.getOwnPropertyDescriptor(globalThis, k); Object.defineProperty(globalThis, k, { value: v, configurable: true, writable: true }); };
  const RealImageData = globalThis.ImageData;
  set("Node", El);
  set("document", { createElement: (t) => new El(t), createTextNode: (s) => Object.assign(new El("#text"), { textContent: s }), activeElement: null });
  set("window", { addEventListener() {}, removeEventListener() {} });
  set("prompt", () => "renamed");
  set("ImageData", class { constructor(a, b, c) { if (typeof a === "number") { this.width = a; this.height = b; this.data = new Uint8ClampedArray(a * b * 4); } else { this.data = a; this.width = b; this.height = c; } } });
  set("AudioContext", class {
    constructor() { this.state = "running"; this.destination = {}; }
    createBuffer(c, n) { return { getChannelData: () => new Float32Array(n) }; }
    createBufferSource() { return { connect: (g) => g, start() {}, stop() {} }; }
    createGain() { return { gain: {}, connect: (d) => d }; }
    resume() {}
  });
  set("createImageBitmap", async () => ({ width: 200, height: 100 }));
  set("OffscreenCanvas", class {
    constructor(w, h) { this.w = w; this.h = h; }
    getContext() {
      const { w, h } = this;
      return { drawImage() {}, getImageData: () => { const d = new Uint8ClampedArray(w * h * 4); for (let i = 0; i < w * h; i++) d.set([(i * 3) & 255, (i >> 4) & 255, (i % 200) & 255, 255], i * 4); return { width: w, height: h, data: d }; } };
    }
  });
  const urlCreate = URL.createObjectURL;
  URL.createObjectURL = () => "blob:x"; URL.revokeObjectURL = () => {};
  return {
    El,
    restore() {
      for (const [k, d] of Object.entries(saved)) { if (d) Object.defineProperty(globalThis, k, d); else delete globalThis[k]; }
      globalThis.ImageData = RealImageData;
      URL.createObjectURL = urlCreate;
    },
  };
}

function fakeFile(name, bytes) {
  return { name, size: bytes.length, arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length), text: async () => new TextDecoder().decode(bytes) };
}

function walk(el, out = []) {
  if (!el || typeof el !== "object") return out;
  out.push(el);
  for (const c of el.children || []) walk(c, out);
  return out;
}

test("nes: every tool opens and its controls work on a fake DOM", async () => {
  const dom = fakeDom();
  const errors = [];
  try {
    for (const tool of allTools().filter((t) => t.id.startsWith("nes-"))) {
      const files = { "art.chr": new Uint8Array(8192) };
      const inserted = [];
      const ctx = { target: "nes", cpu: "6502", console: "nes", files, insert: (t) => inserted.push(t), addFile: (n, d) => { files[n] = d; }, toast: (m) => { if (/^Cannot/.test(m)) errors.push(`${tool.id} toast: ${m}`); }, removeFile() {}, source: () => "", selection: () => "" };
      const root = new dom.El("div");
      let cleanup;
      try { cleanup = tool.open(ctx, root); } catch (e) { errors.push(`${tool.id} open: ${e.stack}`); continue; }
      const act = (what, f) => { try { f(); } catch (e) { errors.push(`${tool.id} ${what}: ${String(e.stack).split("\n").slice(0, 3).join(" | ")}`); } };
      // load a file through each file button
      for (const el of walk(root).filter((e) => e.tagName === "INPUT" && e.attrs.type === "file")) {
        const acc = String(el.attrs.accept || "");
        const file = acc.includes("image") ? fakeFile("pic.png", new Uint8Array(4))
          : acc.includes("audio") ? fakeFile("boom.wav", makeWav(Float32Array.from({ length: 8000 }, (_, i) => Math.sin(i / 9) * 0.7), 22050))
            : acc.includes(".nam") ? fakeFile("screen.nam", Uint8Array.from({ length: 1024 }, (_, i) => i * 7))
              : acc.includes(".chr") ? fakeFile("art.chr", Uint8Array.from({ length: 8192 }, (_, i) => i * 13))
                : acc.includes(".json") ? fakeFile("song.json", new TextEncoder().encode(JSON.stringify({ instruments: defaultInstruments(), song: demoSong() })))
                  : fakeFile("data.bin", new Uint8Array(10));
        el.files = [file];
        act(`file ${file.name}`, () => el.fire("change"));
        for (let k = 0; k < 5; k++) await new Promise((r) => setTimeout(r, 5));
      }
      for (let pass = 0; pass < 2; pass++) {
        for (const el of walk(root)) {
          const label = el.children.map((c) => c.textContent).join("");
          if (el.tagName === "BUTTON" && label !== "Copy") act(`button "${label}"`, () => el.click());
          if (el.tagName === "SELECT") act("select", () => { const opts = el.children.filter((c) => c.tagName === "OPTION"); if (opts.length) { el.value = opts[opts.length - 1].attrs.value; el.fire("change"); } });
          if (el.tagName === "INPUT" && (el.type === "number" || el.attrs.type === "range")) act("number", () => { el.value = String(Number(el.attrs.max ?? 3) || 3); el.fire("input"); });
          if (el.tagName === "INPUT" && el.attrs.type === "checkbox") act("checkbox", () => { el.checked = !el.checked; el.fire("change"); });
          if (el.tagName === "INPUT" && el.attrs.type === "text") act("text", () => { el.value = "8 4 2"; el.fire("input"); });
          if (el.tagName === "CANVAS") act("canvas", () => { el.fire("mousedown", { clientX: 3, clientY: 3 }); el.fire("mousemove", { clientX: 5, clientY: 9 }); el.fire("mousedown", { button: 2, buttons: 2 }); });
        }
      }
      // Insert at cursor: whatever the controls were left at, the output assembles
      const ins = walk(root).find((el) => el.tagName === "BUTTON" && el.children.map((c) => c.textContent).join("") === "Insert at cursor");
      if (ins) act("insert", () => {
        ins.click();
        const src = inserted[inserted.length - 1];
        const pre = tool.id === "nes-ines" ? "" : ".org $C000\n";
        const r = assemble(pre + src, "nes", files);
        if (process.env.NES_UI_DEBUG) console.log(tool.id, src.length, Object.keys(files), src.split("\n").slice(0, 3));
        if (!r.ok) throw new Error("inserted source does not assemble: " + r.diagnostics.map((d) => d.text).join("; ") + "\n" + src.slice(0, 400));
      });
      if (typeof cleanup === "function") cleanup();
    }
  } finally { dom.restore(); }
  assert(!errors.length, errors.join("\n"));
});
