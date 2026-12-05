// Game Boy / Game Boy Color tools: tiles and maps (DMG shades and CGB palettes and
// attributes), the wave channel, sound effects, a 4-channel tracker and the cartridge header.
// Generators are exported pure functions (tests: tools/web/tests/gameboy.test.mjs). Code they
// write is SM83 in the playground's syntax (LDH ($FF10),A, LD A,(HL+), LD ($FF00+C),A…).

import { register, syntax, labelFrom } from "./core.js";
import { h, field, row, section, button, select, number, checkbox, text, fileButton, dropTarget, codeOutput, split, tabs, pixelCanvas, swatches, readText, download } from "./ui.js";
import { GB_SHADES, COLOR_FORMATS, luma, loadImage } from "./image.js";
import { encodeTiles, cutTiles, dedupe } from "./tiles.js";
import { play, stop, noteFreq, noteName } from "./audio.js";
import { TileEditor, emptyMap } from "./editor.js";
import { Tracker, emptySong, songToJson } from "./tracker.js";
import { GbApu, renderFrames, GB_FPS } from "./gbsms/gbapu.js";
import { tilePalettes, attributeBrush, stepList, num, parseHexList, hexInput } from "./gbsms/shared.js";

export { GbApu, renderFrames, GB_FPS };

const RATE = 48000;
const hex2 = (v) => "$" + (v & 0xFF).toString(16).toUpperCase().padStart(2, "0");
const hex4 = (v) => "$" + (v & 0xFFFF).toString(16).toUpperCase().padStart(4, "0");
const ind = (t) => "        " + t;
/** SM83 lines from a template: one instruction a line, "; comment" kept, labels unindented. */
function code(lines) {
  return lines.map((l) => (l === "" || /^[A-Za-z_.][\w.]*:/.test(l) ? l : ind(l))).join("\n");
}
const safeLabel = (s, fallback) => labelFrom(s || fallback) || fallback;

// =============================================================================== shades

/** The shade (0 lightest .. 3 darkest) a palette register (BGP/OBP0/OBP1) gives colour c. */
export const shadeOf = (reg, c) => (reg >> (c * 2)) & 3;
/** A palette register from the shades of colours 0..3. */
export const paletteRegister = (shades) => shades.reduce((r, s, c) => r | ((s & 3) << (c * 2)), 0);
/** The four RGB colours a register shows. */
export const registerColors = (reg) => [0, 1, 2, 3].map((c) => GB_SHADES[shadeOf(reg, c)]);

/** For each shade, the colour number that shows it through `reg` (or the nearest shade's). */
export function inverseRegister(reg) {
  return [0, 1, 2, 3].map((s) => {
    let best = 0, bd = 9;
    for (let c = 0; c < 4; c++) { const d = Math.abs(shadeOf(reg, c) - s); if (d < bd) { bd = d; best = c; } }
    return best;
  });
}

/**
 * An image -> Game Boy tiles and a 32x32 map: brightness quantized to 4 shades (auto levels
 * by k-means, or fixed thresholds), optional ordered dithering, shades turned into the colour
 * numbers that show them through `bgp`, repeated tiles removed (the DMG cannot flip BG tiles).
 */
export function importDmg(img, { bgp = 0xE4, levels = "auto", dither = false, start = 0 } = {}) {
  const w = Math.min(256, Math.ceil(img.width / 8) * 8), hh = Math.min(256, Math.ceil(img.height / 8) * 8);
  const L = new Float32Array(w * hh);
  for (let y = 0; y < hh; y++) {
    for (let x = 0; x < w; x++) {
      if (x >= img.width || y >= img.height) { L[y * w + x] = 255; continue; }
      const i = (y * img.width + x) * 4;
      L[y * w + x] = img.data[i + 3] < 128 ? 255 : luma([img.data[i], img.data[i + 1], img.data[i + 2]]);
    }
  }
  let centers = [32, 96, 160, 224];
  if (levels === "auto") {
    const sorted = Float32Array.from(L).sort();
    centers = [0.125, 0.375, 0.625, 0.875].map((q) => sorted[Math.floor(q * (sorted.length - 1))]);
    for (let it = 0; it < 10; it++) {
      const sum = [0, 0, 0, 0], cnt = [0, 0, 0, 0];
      for (const v of L) { let b = 0; for (let k = 1; k < 4; k++) if (Math.abs(v - centers[k]) < Math.abs(v - centers[b])) b = k; sum[b] += v; cnt[b]++; }
      centers = centers.map((c, k) => (cnt[k] ? sum[k] / cnt[k] : c));
    }
    centers.sort((a, b) => a - b);
  }
  const bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
  const spread = (centers[3] - centers[0]) / 3 || 64;
  const inv = inverseRegister(bgp);
  const idx = new Uint8Array(w * hh);
  for (let y = 0; y < hh; y++) {
    for (let x = 0; x < w; x++) {
      let v = L[y * w + x];
      if (dither) v += (bayer[(y & 3) * 4 + (x & 3)] / 16 - 0.47) * spread;
      let b = 0;
      for (let k = 1; k < 4; k++) if (Math.abs(v - centers[k]) < Math.abs(v - centers[b])) b = k;
      idx[y * w + x] = inv[3 - b];     // darkest cluster -> shade 3
    }
  }
  const d = dedupe(cutTiles(idx, w, hh), { start });
  const map = emptyMap(32, 32), cols = w / 8;
  d.map.forEach((m, i) => { map.cells[Math.floor(i / cols) * 32 + (i % cols)].tile = m.tile; });
  return { tiles: d.tiles, map, cols, rows: hh / 8 };
}

/** The LCDC value the loader sets: LCD on, BG on, tile data, window at $9C00, sprites. */
export function lcdcValue({ signed = false, windowOn = false, sprites = false } = {}) {
  return 0x81 | (signed ? 0 : 0x10) | (windowOn ? 0x60 : 0) | (sprites ? 0x02 : 0);
}

/** Warnings about tile counts for the DMG tile tool. */
export function dmgWarnings(st) {
  const w = [];
  const n = st.tiles.length;
  if (n > 384) w.push(`${n} tiles: VRAM holds 384 ($8000-$97FF); only the first 384 are emitted`);
  else if (st.signed && n > 256) w.push(`${n} tiles: $8800 addressing reaches 256 tiles; only the first 256 are emitted`);
  else if (n > 256) w.push(`${n} tiles: a map can reference 256 of them (tiles 256+ are only reachable with the other addressing mode)`);
  const used = [st.bg, st.emitWindow ? st.win : null].filter(Boolean).flatMap((m) => m.cells).some((c) => c.tile > 255);
  if (used) w.push("the map uses tiles above 255, which a map byte cannot reach");
  return w;
}

/** Map bytes of the top-left w x h cells. */
function mapBytes(map, w, hgt, conv) {
  const out = [];
  for (let y = 0; y < hgt; y++) for (let x = 0; x < w; x++) out.push(conv(map.cells[y * map.w + x]));
  return out;
}

/** The copy routine both loaders use: HL source, DE destination, BC count. */
function copyRoutine(L) {
  return code([`${L}_copy:`, "LD A,(HL+)", "LD (DE),A", "INC DE", "DEC BC", "LD A,B", "OR C", `JR NZ,${L}_copy`, "RET"]);
}
/** Copies an mw x mh map (from HL) into the 32-wide VRAM map at DE, a row at a time. */
function rowCopy(mw, mh, id) {
  return [
    `LD B,${mh}`,
    `.${id}_row:`, `LD C,${mw}`,
    `.${id}_col:`, "LD A,(HL+)", "LD (DE),A", "INC DE", "DEC C", `JR NZ,.${id}_col`,
    "LD A,E", `ADD A,${32 - mw}`, "LD E,A", `JR NC,.${id}_nc`, "INC D",
    `.${id}_nc:`, "DEC B", `JR NZ,.${id}_row`,
  ];
}
function copyMap(L, mw, mh, id) { return mw === 32 ? [`LD BC,${mw * mh}`, `CALL ${L}_copy`] : rowCopy(mw, mh, id); }
const waitOff = [
  "LDH A,($FF40)", "BIT 7,A", "JR Z,.off",          // LCD already off?
  ".vbl:", "LDH A,($FF44)", "CP 144", "JR C,.vbl",   // wait for LY 144 (VBlank): the LCD may only be stopped then
  "XOR A", "LDH ($FF40),A",
  ".off:",
];

/**
 * DMG tiles, maps and palette registers as source. st: { label, tiles, bg, win, bgp, obp0,
 * obp1, signed, mapW, mapH, emitWindow, windowOn, sprites, loader, scx, scy, wx, wy,
 * tileFile (name: tiles as .incbin of a project file instead of .db) }.
 */
export function dmgSource(target, st) {
  const s = syntax(target), L = safeLabel(st.label, "bg");
  const max = st.signed ? 256 : 384;
  const tiles = st.tiles.slice(0, max);
  const conv = (c) => (st.signed ? (c.tile + 128) & 255 : c.tile & 255);
  const mw = st.mapW || 32, mh = st.mapH || 32;
  const out = [];
  out.push(s.comment(`Game Boy tiles: ${tiles.length} (2bpp, 16 bytes each), loaded at ${st.signed ? "$8800 (map bytes are signed: $80 is the first tile)" : "$8000"}.\nBG map ${mw}x${mh} at $9800${st.emitWindow ? ", window map at $9C00" : ""}. Palette registers: two bits a colour number, colour 0 lowest (shade 0 lightest).`));
  for (const w of dmgWarnings(st)) out.push(s.comment("warning: " + w));
  out.push(s.constant(`${L}_bgp`, st.bgp, true) + " " + s.comment(`BGP ($FF47): ${[0, 1, 2, 3].map((c) => shadeOf(st.bgp, c)).join(" ")}`));
  out.push(s.constant(`${L}_obp0`, st.obp0, true));
  out.push(s.constant(`${L}_obp1`, st.obp1, true));
  out.push(s.constant(`${L}_lcdc`, lcdcValue(st), true) + " " + s.comment("LCDC ($FF40)"));
  const bytes = encodeTiles(tiles, "gb2");
  if (st.tileFile) out.push(s.incbin(`${L}_tiles`, st.tileFile));
  else out.push(s.bytes(`${L}_tiles`, Array.from(bytes), { perLine: 16 }));
  out.push(s.label(`${L}_tiles_end`));
  out.push(s.bytes(`${L}_map`, mapBytes(st.bg, mw, mh, conv), { perLine: Math.min(mw, 32) }));
  if (st.emitWindow) out.push(s.bytes(`${L}_window`, mapBytes(st.win, mw, mh, conv), { perLine: Math.min(mw, 32) }));
  if (st.loader) {
    out.push(s.comment(`${L}_load: stops the LCD in VBlank, copies tiles and map(s), sets the palettes and\nscroll, and turns the LCD on with ${L}_lcdc.`));
    out.push(code([
      `${L}_load:`, ...waitOff,
      `LD HL,${L}_tiles`, `LD DE,${st.signed ? "$8800" : "$8000"}`, `LD BC,${L}_tiles_end-${L}_tiles`, `CALL ${L}_copy`,
      `LD HL,${L}_map`, "LD DE,$9800", ...copyMap(L, mw, mh, "bg"),
      ...(st.emitWindow ? [`LD HL,${L}_window`, "LD DE,$9C00", ...copyMap(L, mw, mh, "win")] : []),
      `LD A,${L}_bgp`, "LDH ($FF47),A", `LD A,${L}_obp0`, "LDH ($FF48),A", `LD A,${L}_obp1`, "LDH ($FF49),A",
      `LD A,${st.scy | 0}`, "LDH ($FF42),A", `LD A,${st.scx | 0}`, "LDH ($FF43),A",
      `LD A,${st.wy | 0}`, "LDH ($FF4A),A", `LD A,${st.wx | 0}`, "LDH ($FF4B),A",
      `LD A,${L}_lcdc`, "LDH ($FF40),A", "RET",
    ]));
    out.push(copyRoutine(L));
  }
  return out.join("\n") + "\n";
}

/** The 160x144 screen as palette indices (colour numbers), with scroll and the window. */
export function renderScreen(st) {
  const px = new Uint8Array(160 * 144);
  const tileAt = (map, x, y) => {
    const c = map.cells[(y >> 3) * 32 + (x >> 3)];
    const t = st.tiles[c.tile] || st.tiles[0];
    return t[(y & 7) * 8 + (x & 7)];
  };
  for (let y = 0; y < 144; y++) {
    for (let x = 0; x < 160; x++) {
      const inWin = st.windowOn && x >= st.wx - 7 && y >= st.wy;
      px[y * 160 + x] = inWin ? tileAt(st.win, (x - st.wx + 7) & 255, (y - st.wy) & 255) : tileAt(st.bg, (x + st.scx) & 255, (y + st.scy) & 255);
    }
  }
  return px;
}

// ================================================================================= CGB

/** A CGB BG map attribute byte: priority, vflip, hflip, VRAM bank, palette (Pan Docs). */
export const cgbAttribute = (c) => ((c.prio ? 1 : 0) << 7) | ((c.v ? 1 : 0) << 6) | ((c.h ? 1 : 0) << 5) | ((c.tile >= 256 ? 1 : 0) << 3) | ((c.pal || 0) & 7);

/** The 64 bytes of 8 palettes x 4 colours, as BGR555 words. */
export const cgbPaletteWords = (colors) => Array.from({ length: 32 }, (_, i) => COLOR_FORMATS.bgr555.encode(colors[i] || [0, 0, 0]));

/**
 * Game Boy Color tiles, palettes, map and attribute map. Tiles 0-255 go to VRAM bank 0 and
 * 256-511 to bank 1 at $8000 (the attribute's bank bit picks the bank, so a map reaches 512
 * tiles). st: { label, tiles, map (cells: tile, pal, h, v, prio), bgPal, objPal, mapW, mapH, loader }.
 */
export function cgbSource(target, st) {
  const s = syntax(target), L = safeLabel(st.label, "cgb");
  const tiles = st.tiles.slice(0, 512);
  const mw = st.mapW || 32, mh = st.mapH || 32;
  const out = [];
  out.push(s.comment(`Game Boy Color: ${tiles.length} tiles (bank 0: ${Math.min(256, tiles.length)}, bank 1: ${Math.max(0, tiles.length - 256)}),\n8 BG + 8 OBJ palettes of 4 BGR555 colours (0BBBBBGGGGGRRRRR, little endian),\nBG map ${mw}x${mh} at $9800 (VRAM bank 0) and its attributes (bank 1):\nbit 7 priority over sprites, 6 vflip, 5 hflip, 3 VRAM bank, 2-0 palette.\nSet .cartridge_cgb $80 (or $C0) in the header.`));
  if (st.tiles.length > 512) out.push(s.comment(`warning: ${st.tiles.length} tiles, only 512 fit (256 a bank reachable from a map)`));
  out.push(s.words(`${L}_bg_palettes`, cgbPaletteWords(st.bgPal), { perLine: 4 }));
  out.push(s.words(`${L}_obj_palettes`, cgbPaletteWords(st.objPal), { perLine: 4 }));
  out.push(s.bytes(`${L}_tiles0`, Array.from(encodeTiles(tiles.slice(0, 256), "gb2")), { perLine: 16 }));
  out.push(s.label(`${L}_tiles0_end`));
  if (tiles.length > 256) {
    out.push(s.bytes(`${L}_tiles1`, Array.from(encodeTiles(tiles.slice(256), "gb2")), { perLine: 16 }));
    out.push(s.label(`${L}_tiles1_end`));
  }
  out.push(s.bytes(`${L}_map`, mapBytes(st.map, mw, mh, (c) => c.tile & 255), { perLine: Math.min(mw, 32) }));
  out.push(s.bytes(`${L}_attr`, mapBytes(st.map, mw, mh, cgbAttribute), { perLine: Math.min(mw, 32) }));
  if (st.loader) {
    const pal = (reg, data, label) => [`LD A,$80`, `LDH (${reg}),A`, `LD HL,${data}`, "LD B,64", `.${label}:`, "LD A,(HL+)", `LDH (${reg === "$FF68" ? "$FF69" : "$FF6B"}),A`, "DEC B", `JR NZ,.${label}`];
    out.push(s.comment(`${L}_load: stops the LCD in VBlank, writes the palettes (BCPS/BCPD, OCPS/OCPD with\nauto-increment), the tiles in both VRAM banks (VBK), the map and attributes, then turns the LCD on.`));
    out.push(code([
      `${L}_load:`, ...waitOff,
      ...pal("$FF68", `${L}_bg_palettes`, "bgpal"), ...pal("$FF6A", `${L}_obj_palettes`, "objpal"),
      "XOR A", "LDH ($FF4F),A",
      `LD HL,${L}_tiles0`, "LD DE,$8000", `LD BC,${L}_tiles0_end-${L}_tiles0`, `CALL ${L}_copy`,
      `LD HL,${L}_map`, "LD DE,$9800", ...copyMap(L, mw, mh, "map"),
      "LD A,1", "LDH ($FF4F),A",
      ...(tiles.length > 256 ? [`LD HL,${L}_tiles1`, "LD DE,$8000", `LD BC,${L}_tiles1_end-${L}_tiles1`, `CALL ${L}_copy`] : []),
      `LD HL,${L}_attr`, "LD DE,$9800", ...copyMap(L, mw, mh, "attr"),
      "XOR A", "LDH ($FF4F),A",
      "LD A,$91", "LDH ($FF40),A", "RET",
    ]));
    out.push(copyRoutine(L));
  }
  return out.join("\n") + "\n";
}

// =========================================================================== sound basics

/** The 11-bit pulse frequency register for a MIDI note: f = 131072 / (2048 - x). */
export const pulseX = (n, a4 = 440) => Math.max(0, Math.min(2047, Math.round(2048 - 131072 / noteFreq(n, a4))));
/** The wave channel's register for a note: f = 65536 / (2048 - x). */
export const waveX = (n, a4 = 440) => Math.max(0, Math.min(2047, Math.round(2048 - 65536 / noteFreq(n, a4))));
export const pulseHz = (x) => 131072 / (2048 - x);
export const waveHz = (x) => 65536 / (2048 - x);
/** The noise LFSR clock for NR43: 524288 / r / 2^(s+1), r = 0 counting as 0.5. */
export const noiseHz = (nr43) => 524288 / ((nr43 & 7) || 0.5) / Math.pow(2, (nr43 >> 4) + 1);

/** The NR43 (without the width bit) whose LFSR clock is closest to `hz`. */
export function noiseFor(hz) {
  let best = 0, bd = Infinity;
  for (let s = 0; s < 14; s++) {
    for (let r = 0; r < 8; r++) {
      const v = (s << 4) | r, d = Math.abs(Math.log(noiseHz(v) / hz));
      if (d < bd) { bd = d; best = v; }
    }
  }
  return best;
}

// =============================================================================== wave RAM

const sin32 = (f) => Array.from({ length: 32 }, (_, i) => Math.max(0, Math.min(15, Math.round(f(i / 32)))));
export const WAVE_PRESETS = {
  sine: () => sin32((p) => 7.5 + 7.5 * Math.sin(p * 2 * Math.PI)),
  triangle: () => sin32((p) => (p < 0.5 ? p * 30 : (1 - p) * 30)),
  saw: () => sin32((p) => p * 16 - 0.5),
  square: () => sin32((p) => (p < 0.5 ? 15 : 0)),
  "pulse 25%": () => sin32((p) => (p < 0.25 ? 15 : 0)),
  "half sine": () => sin32((p) => (p < 0.5 ? 15 * Math.sin(p * 2 * Math.PI) : 0)),
  "organ": () => sin32((p) => 7.5 + 4 * Math.sin(p * 2 * Math.PI) + 2.5 * Math.sin(p * 4 * Math.PI) + 1 * Math.sin(p * 8 * Math.PI)),
};

/** 32 samples -> the 16 bytes of $FF30-$FF3F (the upper nibble plays first). */
export const waveBytes = (samples) => Array.from({ length: 16 }, (_, i) => ((samples[i * 2] & 15) << 4) | (samples[i * 2 + 1] & 15));

/** NR30-NR34 for the wave designer: { note, vol (1 100%, 2 50%, 3 25%), len (0 off, 1-256) }. */
export function waveRegs(st) {
  const x = waveX(st.note);
  return [0x80, st.len ? (256 - st.len) & 255 : 0, (st.vol & 3) << 5, x & 255, 0x80 | (st.len ? 0x40 : 0) | (x >> 8)];
}

/** Register writes that play the wave (for the preview and the tests). */
export function waveWrites(st) {
  const r = waveRegs(st);
  return [[0xFF1A, 0], ...waveBytes(st.samples).map((b, i) => [0xFF30 + i, b]), ...r.map((v, i) => [0xFF1A + i, v])];
}

export function waveSource(target, st) {
  const s = syntax(target), L = safeLabel(st.label, "wave");
  const r = waveRegs(st);
  const out = [
    s.comment(`Wave channel: 32 4-bit samples for $FF30-$FF3F (upper nibble first).\nPlays ${noteName(st.note)} (${waveHz(waveX(st.note)).toFixed(1)} Hz) at ${["mute", "100%", "50%", "25%"][st.vol & 3]}${st.len ? `, for ${st.len}/256 s` : ""}.`),
    s.bytes(`${L}`, waveBytes(st.samples), { perLine: 16 }),
    ...["nr30", "nr31", "nr32", "nr33", "nr34"].map((n, i) => s.constant(`${L}_${n}`, r[i], true)),
  ];
  if (st.loader) {
    out.push(s.comment(`${L}_play: turns sound on, writes wave RAM with the channel's DAC off (as the DMG\nrequires), then NR30-NR34 (the last write triggers the note).`));
    out.push(code([
      `${L}_play:`,
      "LD A,$80", "LDH ($FF26),A", "LDH A,($FF25)", "OR $44", "LDH ($FF25),A",
      "XOR A", "LDH ($FF1A),A",
      `LD HL,${L}`, "LD C,$30",
      ".copy:", "LD A,(HL+)", "LD ($FF00+C),A", "INC C", "LD A,C", "CP $40", "JR NZ,.copy",
      `LD A,${L}_nr30`, "LDH ($FF1A),A", `LD A,${L}_nr31`, "LDH ($FF1B),A", `LD A,${L}_nr32`, "LDH ($FF1C),A",
      `LD A,${L}_nr33`, "LDH ($FF1D),A", `LD A,${L}_nr34`, "LDH ($FF1E),A", "RET",
    ]));
  }
  return out.join("\n") + "\n";
}

// =========================================================================== sound effects

export const SFX_CHANNELS = { 1: "Pulse 1 (sweep)", 2: "Pulse 2", 4: "Noise" };
const NRBASE = { 1: 0xFF10, 2: 0xFF15, 4: 0xFF1F };   // NRx0; x1..x4 follow

export function sfxStep(o = {}) {
  return { frames: 8, trigger: true, note: 72, fine: 0, slide: 0, duty: 2, vol: 15, envDir: 0, envPace: 2, len: 0,
    sweepPace: 0, sweepDir: 0, sweepShift: 0, shift: 4, width: 0, div: 3, ...o };
}

export const SFX_PRESETS = {
  laser: { channel: 1, steps: [sfxStep({ frames: 20, note: 96, vol: 15, envPace: 2, sweepPace: 1, sweepDir: 1, sweepShift: 2, duty: 2 })] },
  jump: { channel: 1, steps: [sfxStep({ frames: 16, note: 67, vol: 12, envPace: 3, sweepPace: 2, sweepDir: 0, sweepShift: 4, duty: 1 })] },
  coin: { channel: 2, steps: [sfxStep({ frames: 4, note: 83, duty: 1, vol: 12, envPace: 0 }), sfxStep({ frames: 20, note: 88, duty: 1, vol: 12, envPace: 3 })] },
  blip: { channel: 2, steps: [sfxStep({ frames: 6, note: 84, duty: 2, vol: 10, envPace: 1 })] },
  "power up": { channel: 2, steps: [sfxStep({ frames: 24, note: 60, slide: 24, duty: 2, vol: 12, envPace: 0 })] },
  explosion: { channel: 4, steps: [sfxStep({ frames: 50, shift: 6, width: 0, div: 4, vol: 15, envPace: 5 })] },
  hit: { channel: 4, steps: [sfxStep({ frames: 12, shift: 2, width: 1, div: 1, vol: 14, envPace: 1 })] },
  "snare": { channel: 4, steps: [sfxStep({ frames: 3, shift: 1, div: 0, vol: 15, envPace: 0 }), sfxStep({ frames: 12, trigger: true, shift: 3, div: 1, vol: 10, envPace: 1 })] },
};

/**
 * A sound effect -> register writes for each frame ([[addr, value]] per frame). A step that
 * triggers writes all the channel's registers (NR10 sweep, NRx1 duty/length, NRx2 envelope,
 * NRx3/NRx4 frequency + trigger); the frames after, and steps that do not trigger, only
 * write what changes (frequency for slides, duty, noise NR43): envelope and sweep settings
 * only take effect on a trigger.
 */
export function sfxFrames(sfx) {
  const ch = sfx.channel, b = NRBASE[ch], frames = [];
  const cur = {};
  const put = (w, a, v) => { w.push([a, v & 0xFF]); cur[a] = v & 0xFF; };
  for (const st of sfx.steps) {
    const nr1 = ((st.duty & 3) << 6) | (st.len ? (64 - st.len) & 63 : 0);
    const nr2 = ((st.vol & 15) << 4) | ((st.envDir & 1) << 3) | (st.envPace & 7);
    const lenOn = st.len ? 0x40 : 0;
    const nr43 = ((st.shift & 15) << 4) | ((st.width & 1) << 3) | (st.div & 7);
    for (let f = 0; f < Math.max(1, st.frames); f++) {
      const w = [];
      const x = Math.max(0, Math.min(2047, pulseX(st.note) + (st.fine | 0) + (st.slide | 0) * f));
      if (f === 0 && st.trigger) {
        if (ch === 1) put(w, 0xFF10, ((st.sweepPace & 7) << 4) | ((st.sweepDir & 1) << 3) | (st.sweepShift & 7));
        put(w, b + 1, ch === 4 ? nr1 & 63 : nr1);
        put(w, b + 2, nr2);
        if (ch === 4) { put(w, b + 3, nr43); put(w, b + 4, 0x80 | lenOn); }
        else { put(w, b + 3, x & 255); put(w, b + 4, 0x80 | lenOn | (x >> 8)); cur.hi = x >> 8; cur.len = lenOn; }
      } else if (ch === 4) {
        if (cur[b + 3] !== nr43) put(w, b + 3, nr43);
      } else {
        if (f === 0 && cur[b + 1] !== undefined && (cur[b + 1] & 0xC0) !== (nr1 & 0xC0)) put(w, b + 1, nr1);
        if (cur[b + 3] !== (x & 255)) put(w, b + 3, x & 255);
        if (cur.hi !== (x >> 8)) { put(w, b + 4, (cur.len || 0) | (x >> 8)); cur.hi = x >> 8; }
      }
      frames.push(w);
    }
  }
  if (sfx.silence) frames.push([[b + 2, 0]]);    // NRx2 = 0 turns the DAC (and the channel) off
  return frames;
}

/**
 * Frames of writes -> the player's data. A record a frame: n (0-$7E) then n pairs of
 * (register low byte, value) written with LD ($FF00+C),A; $80+w: nothing for w frames;
 * $FF: the end.
 */
export function encodeSfx(frames) {
  const out = [];
  let idle = 0;
  const flush = () => { while (idle > 0) { const w = Math.min(126, idle); out.push(0x80 | w); idle -= w; } };
  for (const w of frames) {
    if (!w.length) { idle++; continue; }
    flush();
    out.push(w.length);
    for (const [a, v] of w) out.push(a & 0xFF, v);
  }
  flush();
  out.push(0xFF);
  return out;
}

/** The player's data back into frames (what the SM83 routine does, frame by frame). */
export function decodeSfx(bytes) {
  const frames = [];
  for (let i = 0; i < bytes.length && bytes[i] !== 0xFF;) {
    const n = bytes[i++];
    if (n & 0x80) { for (let k = 0; k < (n & 0x7F); k++) frames.push([]); continue; }
    const w = [];
    for (let k = 0; k < n; k++) { w.push([0xFF00 | bytes[i], bytes[i + 1]]); i += 2; }
    frames.push(w);
  }
  return frames;
}

/** The sound effect player: P_init, P_play (HL = a sound), P_update (call once a frame). */
export function sfxPlayer(target, P = "sfx", ram = 0xC100) {
  const s = syntax(target);
  return [
    s.comment(`Sound effect player. RAM: ${P}_ptr (2 bytes, 0 when idle), ${P}_wait.\n${P}_init once; ${P}_play with HL = a sound; ${P}_update once a frame (in VBlank).`),
    s.constant(`${P}_ptr`, ram, true),
    s.constant(`${P}_wait`, ram + 2, true),
    code([
      `${P}_init:`, "LD A,$80", "LDH ($FF26),A", "LD A,$77", "LDH ($FF24),A", "LD A,$FF", "LDH ($FF25),A",
      "XOR A", `LD (${P}_ptr),A`, `LD (${P}_ptr+1),A`, `LD (${P}_wait),A`, "RET",
      `${P}_play:`, "LD A,L", `LD (${P}_ptr),A`, "LD A,H", `LD (${P}_ptr+1),A`, "XOR A", `LD (${P}_wait),A`, "RET",
      `${P}_update:`, `LD A,(${P}_wait)`, "OR A", "JR Z,.go", "DEC A", `LD (${P}_wait),A`, "RET",
      ".go:", `LD A,(${P}_ptr)`, "LD L,A", `LD A,(${P}_ptr+1)`, "LD H,A", "OR L", "RET Z",
      "LD A,(HL+)", "CP $FF", "JR Z,.end", "BIT 7,A", "JR Z,.writes",
      "AND $7F", "DEC A", `LD (${P}_wait),A`, "JR .save",
      ".writes:", "OR A", "JR Z,.save", "LD B,A",
      ".loop:", "LD A,(HL+)", "LD C,A", "LD A,(HL+)", "LD ($FF00+C),A", "DEC B", "JR NZ,.loop",
      ".save:", "LD A,L", `LD (${P}_ptr),A`, "LD A,H", `LD (${P}_ptr+1),A`, "RET",
      ".end:", "XOR A", `LD (${P}_ptr),A`, `LD (${P}_ptr+1),A`, "RET",
    ]),
  ].join("\n");
}

export function sfxSource(target, st) {
  const s = syntax(target), L = safeLabel(st.label, "sfx_sound");
  const frames = sfxFrames(st);
  const data = encodeSfx(frames);
  const out = [s.comment(`Sound effect on ${SFX_CHANNELS[st.channel]}: ${frames.length} frames, ${data.length} bytes.\nRecords: n then n x (register $FF00+r, value); $80+w waits w frames; $FF ends.`),
    s.bytes(L, data, { perLine: 16 })];
  if (st.player) out.push(sfxPlayer(target, safeLabel(st.prefix, "sfx"), st.ram));
  return out.join("\n") + "\n";
}

// ================================================================================ tracker

export const GB_NOTE_LO = 36, GB_NOTE_HI = 107;   // C2..B7 (the pulse register covers 64 Hz up)
export const GB_CHANNELS = ["Pulse 1", "Pulse 2", "Wave", "Noise"];

export function gbInstrument(o = {}) {
  return { name: "lead", duty: 2, vol: 12, envDir: 0, envPace: 3, sweepPace: 0, sweepDir: 0, sweepShift: 0, width: 0, ...o };
}
export const DEFAULT_INSTRUMENTS = () => [
  gbInstrument({ name: "lead", duty: 2, vol: 12, envPace: 4 }),
  gbInstrument({ name: "bass", duty: 1, vol: 14, envPace: 0 }),
  gbInstrument({ name: "pluck", duty: 0, vol: 13, envPace: 1 }),
  gbInstrument({ name: "drum", vol: 15, envPace: 1, width: 0 }),
  gbInstrument({ name: "hat", vol: 9, envPace: 1, width: 1 }),
];

/** The wave channel's NR32 for a tracker volume 0-15: off, 25 %, 50 %, 100 %. */
export const WVOL = Array.from({ length: 16 }, (_, v) => (v === 0 ? 0 : v < 5 ? 0x60 : v < 10 ? 0x40 : 0x20));

/**
 * A tracker song -> the player's tables. Cells: 2 bytes a channel a row: note (0 none, $FF
 * off, else 1 + note - C2, or for noise 1 + an index in the noise table), then instrument << 4
 * | volume. Instruments: 4 bytes (NR10, NRx1 duty, envelope direction|pace, noise width bit).
 */
export function compileSong(song, instruments, wave) {
  const noise = [];
  const cells = [];
  for (let r = 0; r < song.rows; r++) {
    for (let c = 0; c < 4; c++) {
      const cell = song.channels[c][r] || { note: null };
      if (cell.note === null || cell.note === undefined) { cells.push(0, 0); continue; }
      if (cell.note < 0) { cells.push(0xFF, 0); continue; }
      const inst = Math.max(0, Math.min(15, cell.inst | 0));
      const ins = instruments[inst] || gbInstrument();
      const vol = cell.vol === null || cell.vol === undefined ? ins.vol : cell.vol;
      const n = Math.max(GB_NOTE_LO, Math.min(GB_NOTE_HI, cell.note));
      let b;
      if (c === 3) {
        const v = noiseFor(noteFreq(n) * 64);
        let k = noise.indexOf(v);
        if (k < 0) { noise.push(v); k = noise.length - 1; }
        b = k + 1;
      } else b = n - GB_NOTE_LO + 1;
      cells.push(b, (inst << 4) | (vol & 15));
    }
  }
  const inst = [];
  for (let i = 0; i < Math.max(1, Math.min(16, instruments.length)); i++) {
    const s = instruments[i];
    inst.push(((s.sweepPace & 7) << 4) | ((s.sweepDir & 1) << 3) | (s.sweepShift & 7), (s.duty & 3) << 6, ((s.envDir & 1) << 3) | (s.envPace & 7), (s.width & 1) << 3);
  }
  const freq = [];
  for (let n = GB_NOTE_LO; n <= GB_NOTE_HI + 12; n++) freq.push(pulseX(n));
  return { speed: song.speed, rows: song.rows, cells, inst, freq, noise: noise.length ? noise : [0], wave: waveBytes(wave), wvol: WVOL };
}

/** What the player writes, frame by frame (a JS mirror of the SM83 routine). init: P_init's writes first. */
export function songFrames(cs, nFrames, { init = true } = {}) {
  const frames = [];
  let tick = 1, row = 0, ptr = 0;
  for (let f = 0; f < nFrames; f++) {
    const w = [];
    if (f === 0 && init) {
      w.push([0xFF26, 0x80], [0xFF24, 0x77], [0xFF25, 0xFF], [0xFF1A, 0]);
      cs.wave.forEach((b, i) => w.push([0xFF30 + i, b]));
    }
    if (--tick === 0) {
      tick = cs.speed;
      for (let c = 0; c < 4; c++) {
        const e = cs.cells[ptr], d = cs.cells[ptr + 1];
        ptr += 2;
        if (!e) continue;
        const inst = (d >> 4) * 4, vol = d & 15;
        const ins = cs.inst.slice(inst, inst + 4);
        if (e === 0xFF) { w.push([[0xFF12, 0xFF17, 0xFF1A, 0xFF21][c], 0]); continue; }
        if (c === 0 || c === 1) {
          const x = cs.freq[e - 1], base = c === 0 ? 0xFF10 : 0xFF15;
          if (c === 0) w.push([0xFF10, ins[0]]);
          w.push([base + 1, ins[1]], [base + 2, (vol << 4) | ins[2]], [base + 3, x & 255], [base + 4, 0x80 | (x >> 8)]);
        } else if (c === 2) {
          const x = cs.freq[e + 11];
          w.push([0xFF1A, 0], [0xFF1A, 0x80], [0xFF1C, cs.wvol[vol]], [0xFF1D, x & 255], [0xFF1E, 0x80 | (x >> 8)]);
        } else {
          w.push([0xFF21, (vol << 4) | ins[2]], [0xFF22, cs.noise[e - 1] | ins[3]], [0xFF23, 0x80]);
        }
      }
      if (++row === cs.rows) { row = 0; ptr = 0; }
    }
    frames.push(w);
  }
  return frames;
}

/** The music player in SM83: P_init, P_update (once a frame). */
export function songPlayer(target, P, ram, cs) {
  const s = syntax(target);
  const pulse = (n, base, sweep) => [
    `${P}_ch${n}:`, "LD A,E", "OR A", "RET Z", "INC A", "JR NZ,.on", `LDH (${hex4(base + 2)}),A`, "RET",
    ".on:", `CALL ${P}_inst_rec`,
    ...(sweep ? ["LD A,(HL+)", `LDH (${hex4(base)}),A`] : ["INC HL"]),
    "LD A,(HL+)", `LDH (${hex4(base + 1)}),A`,
    "LD A,D", "SWAP A", "AND $F0", "OR (HL)", `LDH (${hex4(base + 2)}),A`,
    "LD A,E", "DEC A", `CALL ${P}_freq_ptr`,
    "LD A,(HL+)", `LDH (${hex4(base + 3)}),A`, "LD A,(HL)", "OR $80", `LDH (${hex4(base + 4)}),A`, "RET",
  ];
  return [
    s.comment(`Music player: ${P}_init once, then ${P}_update once a frame (in VBlank). RAM: ${P}_tick,\n${P}_row, ${P}_ptr (2 bytes). Envelopes and sweeps run in the APU, so the player only acts on rows.`),
    s.constant(`${P}_tick`, ram, true), s.constant(`${P}_row`, ram + 1, true), s.constant(`${P}_ptr`, ram + 2, true),
    code([
      `${P}_init:`, "LD A,$80", "LDH ($FF26),A", "LD A,$77", "LDH ($FF24),A", "LD A,$FF", "LDH ($FF25),A",
      "XOR A", "LDH ($FF1A),A", `LD HL,${P}_wave`, "LD C,$30",
      ".wave:", "LD A,(HL+)", "LD ($FF00+C),A", "INC C", "LD A,C", "CP $40", "JR NZ,.wave",
      "XOR A", `LD (${P}_row),A`, "INC A", `LD (${P}_tick),A`,
      `LD HL,${P}_song`, "LD A,L", `LD (${P}_ptr),A`, "LD A,H", `LD (${P}_ptr+1),A`, "RET",
      "",
      `${P}_update:`, `LD HL,${P}_tick`, "DEC (HL)", "RET NZ", `LD (HL),${cs.speed}`,
      `LD A,(${P}_ptr)`, "LD L,A", `LD A,(${P}_ptr+1)`, "LD H,A",
      ...[1, 2, 3, 4].flatMap((n) => ["LD A,(HL+)", "LD E,A", "LD A,(HL+)", "LD D,A", "PUSH HL", `CALL ${P}_ch${n}`, "POP HL"]),
      `LD A,(${P}_row)`, "INC A", `CP ${cs.rows & 255}`, "JR NZ,.store", "XOR A", `LD HL,${P}_song`,
      ".store:", `LD (${P}_row),A`, "LD A,L", `LD (${P}_ptr),A`, "LD A,H", `LD (${P}_ptr+1),A`, "RET",
      "",
      `${P}_inst_rec:`, "LD A,D", "AND $F0", "RRCA", "RRCA", "LD C,A", "LD B,0", `LD HL,${P}_inst`, "ADD HL,BC", "RET",
      `${P}_freq_ptr:`, "ADD A,A", "LD C,A", "LD B,0", `LD HL,${P}_freq`, "ADD HL,BC", "RET",
      "",
      ...pulse(1, 0xFF10, true), "", ...pulse(2, 0xFF15, false), "",
      `${P}_ch3:`, "LD A,E", "OR A", "RET Z", "INC A", "JR NZ,.on", "LDH ($FF1A),A", "RET",
      ".on:", "XOR A", "LDH ($FF1A),A", "LD A,$80", "LDH ($FF1A),A",
      "LD A,D", "AND $0F", "LD C,A", "LD B,0", `LD HL,${P}_wvol`, "ADD HL,BC", "LD A,(HL)", "LDH ($FF1C),A",
      "LD A,E", "ADD A,11", `CALL ${P}_freq_ptr`,
      "LD A,(HL+)", "LDH ($FF1D),A", "LD A,(HL)", "OR $80", "LDH ($FF1E),A", "RET",
      "",
      `${P}_ch4:`, "LD A,E", "OR A", "RET Z", "INC A", "JR NZ,.on", "LDH ($FF21),A", "RET",
      ".on:", `CALL ${P}_inst_rec`, "INC HL", "INC HL",
      "LD A,D", "SWAP A", "AND $F0", "OR (HL)", "LDH ($FF21),A", "INC HL", "LD B,(HL)",
      "LD A,E", "DEC A", "LD E,A", "LD D,0", `LD HL,${P}_noise`, "ADD HL,DE", "LD A,(HL)", "OR B", "LDH ($FF22),A",
      "LD A,$80", "LDH ($FF23),A", "RET",
    ]),
  ].join("\n");
}

export function songSource(target, st) {
  const s = syntax(target), P = safeLabel(st.label, "music");
  const cs = compileSong(st.song, st.instruments, st.wave);
  return [
    s.comment(`Game Boy music: ${cs.rows} rows, ${cs.speed} frames a row, 4 channels.\nCells: note (0 none, $FF off, 1 + note - C2; noise: 1 + index in ${P}_noise), instrument << 4 | volume.`),
    s.bytes(`${P}_song`, cs.cells, { perLine: 8 }),
    s.bytes(`${P}_inst`, cs.inst, { perLine: 4, title: "instruments: NR10 sweep, NRx1 duty, envelope direction|pace, noise width ($08)" }),
    s.words(`${P}_freq`, cs.freq, { perLine: 12, title: `pulse frequency registers, C2 up (131072 / (2048 - x) Hz); the wave channel reads 12 entries on` }),
    s.bytes(`${P}_noise`, cs.noise, { title: "NR43 values the noise notes use" }),
    s.bytes(`${P}_wave`, cs.wave, { title: "wave RAM ($FF30-$FF3F)" }),
    s.bytes(`${P}_wvol`, cs.wvol, { title: "NR32 for volumes 0-15" }),
    songPlayer(target, P, st.ram ?? 0xC110, cs),
  ].join("\n") + "\n";
}

// =========================================================================== cartridge header

export const MBC_TYPES = [
  [0x00, "ROM only", 0, 0], [0x01, "MBC1", 6, 0], [0x02, "MBC1 + RAM", 6, 3], [0x03, "MBC1 + RAM + battery", 6, 3],
  [0x05, "MBC2 (512x4 bits built in)", 3, 0], [0x06, "MBC2 + battery", 3, 0],
  [0x08, "ROM + RAM", 0, 2], [0x09, "ROM + RAM + battery", 0, 2],
  [0x0B, "MMM01", 8, 0], [0x0C, "MMM01 + RAM", 8, 3], [0x0D, "MMM01 + RAM + battery", 8, 3],
  [0x0F, "MBC3 + timer + battery", 6, 0], [0x10, "MBC3 + timer + RAM + battery", 6, 3],
  [0x11, "MBC3", 6, 0], [0x12, "MBC3 + RAM", 6, 3], [0x13, "MBC3 + RAM + battery", 6, 3],
  [0x19, "MBC5", 8, 0], [0x1A, "MBC5 + RAM", 8, 4], [0x1B, "MBC5 + RAM + battery", 8, 4],
  [0x1C, "MBC5 + rumble", 8, 0], [0x1D, "MBC5 + rumble + RAM", 8, 4], [0x1E, "MBC5 + rumble + RAM + battery", 8, 4],
  [0x20, "MBC6", 6, 3], [0x22, "MBC7 + sensor + rumble + RAM + battery", 6, 0],
  [0xFC, "Pocket Camera", 6, 4], [0xFD, "Bandai TAMA5", 6, 0], [0xFE, "HuC3", 6, 3], [0xFF, "HuC1 + RAM + battery", 6, 3],
];
// [type, name, largest ROM size code, largest RAM size code]
export const RAM_SIZES = [[0, "none"], [2, "8 KiB (1 bank)"], [3, "32 KiB (4 banks)"], [4, "128 KiB (16 banks)"], [5, "64 KiB (8 banks)"]];
const RAM_KIB = { 0: 0, 2: 8, 3: 32, 4: 128, 5: 64 };
export const LICENSEES = [["00", "none"], ["01", "Nintendo R&D1"], ["08", "Capcom"], ["13", "Electronic Arts"], ["18", "Hudson Soft"], ["20", "KSS"], ["24", "PCM Complete"], ["28", "Kemco Japan"], ["31", "Nintendo"], ["33", "Ocean/Acclaim"], ["34", "Konami"], ["41", "Ubisoft"], ["51", "Acclaim"], ["52", "Activision"], ["69", "Electronic Arts"], ["70", "Infogrames"], ["78", "THQ"], ["79", "Accolade"], ["99", "Pack-In-Soft"], ["A4", "Konami (Yu-Gi-Oh!)"]];

export function headerDefaults() {
  return { title: "NECROGAME", manufacturer: "", cgb: 0, sgb: false, type: 0, romSize: -1, ramSize: 0, destination: 1, license: "00", oldLicense: 0x33, version: 0, org: true, entry: "", main: true };
}

/** The longest title the header has room for (16; 15 with a CGB flag; 11 with a manufacturer code). */
export const titleMax = (st) => (st.manufacturer ? 11 : st.cgb ? 15 : 16);
const cleanTitle = (st) => String(st.title || "").toUpperCase().replace(/[^\x20-\x7E]/g, "").replace(/["\\]/g, "").slice(0, titleMax(st));

export function headerWarnings(st) {
  const w = [];
  const t = MBC_TYPES.find((m) => m[0] === st.type) || MBC_TYPES[0];
  if (String(st.title || "").length > titleMax(st)) w.push(`the title is cut to ${titleMax(st)} characters`);
  if (st.romSize > t[2]) w.push(`${t[1]} addresses at most ${32 << t[2]} KiB of ROM`);
  if (st.ramSize && !/RAM/.test(t[1])) w.push(`${t[1]} has no RAM: the RAM size should be none`);
  if (/RAM/.test(t[1]) && !st.ramSize && t[3]) w.push(`${t[1]} has RAM: choose a RAM size`);
  if (st.ramSize && RAM_KIB[st.ramSize] > (RAM_KIB[t[3]] ?? 0)) w.push(`${t[1]} reaches at most ${RAM_KIB[t[3]] ?? 0} KiB of RAM`);
  if (st.sgb && st.oldLicense !== 0x33) w.push("Super Game Boy functions need the old licensee code $33");
  if (st.type === 0 && st.romSize > 0) w.push("ROM only cartridges are 32 KiB");
  return w;
}

/** The .cartridge directives for the gameboy platform (README.md / platform/gameboy.rs). */
export function headerSource(target, st) {
  const s = syntax(target);
  const out = [];
  const rs = st.romSize < 0 ? 0 : st.romSize;
  const t = MBC_TYPES.find((m) => m[0] === st.type) || MBC_TYPES[0];
  out.push(s.comment(`Game Boy cartridge: ${t[1]}, ROM ${st.romSize < 0 ? "size from the program (32 KiB here)" : (32 << rs) + " KiB"}, RAM ${RAM_KIB[st.ramSize] || 0} KiB.\nThe logo, header checksum and global checksum are filled in by the assembler.`));
  for (const w of headerWarnings(st)) out.push(s.comment("warning: " + w));
  if (st.org) out.push(`.org $0 $${((0x8000 << rs) - 1).toString(16).toUpperCase()}`);
  out.push(".goto $100");
  out.push(st.entry ? `.cartridge ${st.entry}` : ".cartridge");
  out.push(`.cartridge_title "${cleanTitle(st)}"`);
  if (st.manufacturer) out.push(`.cartridge_manufacturer "${String(st.manufacturer).toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, 4)}"`);
  if (st.cgb) out.push(`.cartridge_cgb ${hex2(st.cgb)}`);
  const lic = String(st.license || "00").toUpperCase().replace(/[^0-9A-Z]/g, "").padStart(2, "0").slice(0, 2);
  if (lic !== "00") out.push(`.cartridge_license "${lic}"`);
  if (st.sgb) out.push(".cartridge_sgb $03");
  if (st.type) out.push(`.cartridge_type ${hex2(st.type)}`);
  if (st.romSize >= 0) out.push(`.cartridge_rom_size ${hex2(st.romSize)}`);
  if (st.ramSize) out.push(`.cartridge_ram_size ${hex2(st.ramSize)}`);
  if (st.destination !== 1) out.push(`.cartridge_destination ${hex2(st.destination)}`);
  if (st.oldLicense !== 0x33) out.push(`.cartridge_old_license ${hex2(st.oldLicense)}`);
  if (st.version) out.push(`.cartridge_version ${hex2(st.version)}`);
  if (st.main && !st.entry) out.push(".goto $150", "main:", ind("DI"), ind("LD SP,$FFFE"), ".forever:", ind("HALT"), ind("JR .forever"));
  return out.join("\n") + "\n";
}

// ================================================================================== UI

const SHADE_NAMES = ["0 white", "1 light grey", "2 dark grey", "3 black"];
const playFrames = (frames, tail = 0.3) => play(renderFrames(frames, RATE, { tail }), RATE);
const noteOptions = (lo, hi) => Array.from({ length: hi - lo + 1 }, (_, i) => [lo + i, noteName(lo + i)]);

function info() { return h("div", { class: "t-dim" }); }

/** A palette register editor: four shade selects; onchange(value). */
function registerEditor(name, value, onchange) {
  let v = value;
  const sw = swatches(registerColors(v), { columns: 4, size: 20 });
  const val = h("span", { class: "t-dim" });
  const upd = () => { sw.update(registerColors(v)); val.textContent = `${hex2(v)} = %${v.toString(2).padStart(8, "0")}`; };
  const sels = [0, 1, 2, 3].map((c) => select(SHADE_NAMES.map((n, i) => [i, n]), shadeOf(v, c), (x) => {
    v = (v & ~(3 << (c * 2))) | (Number(x) << (c * 2)); upd(); onchange(v);
  }));
  upd();
  return section(name, row(...sels.map((s, c) => h("label", { class: "t-check" }, `colour ${c} `, s))), row(sw, val));
}

register({
  id: "gb-tiles",
  name: "Tiles and maps",
  group: "Game Boy graphics",
  description: "2bpp tiles, BGP/OBP0/OBP1 shades, the 32x32 background and window maps, image import",
  targets: ["gameboy"],
  open(ctx, root) {
    const st = { label: "bg", tiles: [new Uint8Array(64)], bg: emptyMap(32, 32), win: emptyMap(32, 32), bgp: 0xE4, obp0: 0xE4, obp1: 0xD0,
      view: "bgp", signed: false, mapW: 32, mapH: 32, emitWindow: false, windowOn: false, sprites: false, loader: true, scx: 0, scy: 0, wx: 7, wy: 112, tileFile: null };
    const viewColors = () => registerColors(st[st.view]);
    const edWrap = h("div", {});
    const warn = info();
    const ed = new TileEditor(edWrap, { tiles: st.tiles, colors: 4, palette: viewColors(), palettes: 1, map: st.bg, flips: false, maxTiles: 384, onchange: () => changed() });
    const screen = pixelCanvas(160, 144, 2);
    const drawScreen = () => {
      const px = renderScreen(st);
      const img = new ImageData(160, 144), pal = registerColors(st.bgp);
      px.forEach((c, i) => { const col = pal[c]; img.data.set([col[0], col[1], col[2], 255], i * 4); });
      screen.put(img);
    };
    const out = codeOutput(ctx, () => dmgSource(ctx.target, st));
    let saveTimer = 0;
    const saveFile = () => { if (st.tileFile) ctx.addFile(st.tileFile, encodeTiles(st.tiles.slice(0, st.signed ? 256 : 384), "gb2")); };
    const changed = () => {
      st.tiles = ed.tiles;
      if (st.tileFile) { clearTimeout(saveTimer); saveTimer = setTimeout(saveFile, 400); }
      const w = dmgWarnings(st);
      warn.textContent = w.length ? "⚠ " + w.join("; ") : `${st.tiles.length} tiles`;
      drawScreen(); out.refresh();
    };
    const setView = (v) => { st.view = v; ed.palette = viewColors(); ed.redraw(); };
    const editMap = select([["bg", "background map"], ["win", "window map"]], "bg", (v) => { ed.map = st[v]; ed.redraw(); });

    const tilesTab = h("div", {}, row(h("span", { class: "t-dim" }, "Editing"), editMap, h("span", { class: "t-dim" }, "colours through"),
      select([["bgp", "BGP"], ["obp0", "OBP0"], ["obp1", "OBP1"]], "bgp", setView)), warn, edWrap);
    const palTab = h("div", {},
      h("div", { class: "t-dim" }, "Each register maps the colour numbers 0-3 in the tiles to shades. Sprites never show colour 0 (transparent)."),
      registerEditor("BGP ($FF47): background and window", st.bgp, (v) => { st.bgp = v; if (st.view === "bgp") setView("bgp"); changed(); }),
      registerEditor("OBP0 ($FF48): sprites", st.obp0, (v) => { st.obp0 = v; if (st.view === "obp0") setView("obp0"); changed(); }),
      registerEditor("OBP1 ($FF49): sprites", st.obp1, (v) => { st.obp1 = v; if (st.view === "obp1") setView("obp1"); changed(); }),
      section("Shades", swatches(GB_SHADES, { columns: 4, size: 24 })));
    const n = (label, key, min, max) => field(label, number(st[key], { min, max, oninput: (v) => { st[key] = v | 0; changed(); } }));
    const screenTab = split(h("div", {},
      n("SCX", "scx", 0, 255), n("SCY", "scy", 0, 255), n("WX (window x + 7)", "wx", 0, 166), n("WY", "wy", 0, 143),
      field("Window", checkbox(st.windowOn, (v) => { st.windowOn = v; changed(); }, "on (LCDC bit 5, map at $9C00)")),
      h("div", { class: "t-dim" }, "The 160x144 screen: the background scrolled by SCX/SCY (wrapping at 256), the window from (WX-7, WY) over it.")), screen);
    const imp = info();
    imp.textContent = "Drop an image here or choose one: up to 256x256, brightness becomes 4 shades, repeated tiles are merged.";
    const io = { levels: "auto", dither: false };
    const load = async (f) => {
      const img = await loadImage(f);
      const r = importDmg(img, { bgp: st.bgp, ...io });
      ed.tiles = r.tiles.length ? r.tiles : [new Uint8Array(64)]; st.bg.cells = r.map.cells; ed.map = st.bg; editMap.value = "bg"; ed.tile = 0;
      st.label = labelFrom(f.name); labelIn.value = st.label;
      imp.textContent = `${f.name}: ${r.cols}x${r.rows} cells, ${r.tiles.length} unique tiles${r.tiles.length > 256 ? " (more than 256: too many for one map)" : ""}`;
      ed.redraw(); changed();
    };
    const importTab = dropTarget(h("div", {}, row(fileButton("Choose an image…", "image/*", load)), imp,
      field("Levels", select([["auto", "auto (k-means of the image)"], ["fixed", "fixed thresholds"]], "auto", (v) => { io.levels = v; })),
      field("Dither", checkbox(false, (v) => { io.dither = v; }, "ordered"))), load);
    const labelIn = text(st.label, (v) => { st.label = v; out.refresh(); });
    const outTab = split(h("div", {},
      field("Label", labelIn),
      field("Map size", select([["32x32", "32x32 (whole map)"], ["20x18", "20x18 (one screen)"]], "32x32", (v) => { [st.mapW, st.mapH] = v.split("x").map(Number); out.refresh(); })),
      field("Tile data", select([[0, "$8000 (unsigned)"], [1, "$8800 (signed)"]], 0, (v) => { st.signed = v === "1"; changed(); })),
      field("Window map", checkbox(false, (v) => { st.emitWindow = v; changed(); }, "emit")),
      field("Sprites", checkbox(false, (v) => { st.sprites = v; out.refresh(); }, "on in LCDC")),
      field("Loader", checkbox(true, (v) => { st.loader = v; out.refresh(); }, "include a routine")),
      field("Tiles", checkbox(false, (v) => { st.tileFile = v ? `${safeLabel(st.label, "bg")}.2bpp` : null; saveFile(); out.refresh(); }, "as a project file (.incbin, kept up to date)")),
      row(button("Download .2bpp", () => download(`${safeLabel(st.label, "bg")}.2bpp`, encodeTiles(st.tiles, "gb2"))))), out);
    root.append(tabs([["Tiles & map", tilesTab], ["Palettes", palTab], ["Screen", screenTab], ["Import", importTab], ["Output", outTab]]));
    changed();
  },
});

// ------------------------------------------------------------------------------- CGB tool

const defaultCgbPalettes = () => Array.from({ length: 8 }, (_, p) => {
  const tint = [[255, 255, 255], [255, 200, 200], [200, 255, 200], [200, 200, 255], [255, 255, 160], [160, 255, 255], [255, 170, 255], [220, 220, 220]][p];
  return [1, 0.66, 0.33, 0].map((k) => COLOR_FORMATS.bgr555.snap(tint.map((c) => Math.round(c * k))));
}).flat();

/** A palette grid (8 palettes x 4) with RGB555 sliders for the selected colour. */
function cgbPaletteEditor(name, colors, onchange) {
  let sel = 0;
  const sw = swatches(colors, { columns: 4, size: 20, selected: sel, onpick: (i) => { sel = i; upd(); } });
  const vals = h("span", { class: "t-dim" });
  const sl = [0, 1, 2].map((k) => number(0, { min: 0, max: 31, oninput: (v) => {
    const c5 = COLOR_FORMATS.bgr555.encode(colors[sel]);
    const parts = [c5 & 31, (c5 >> 5) & 31, (c5 >> 10) & 31];
    parts[k] = Math.max(0, Math.min(31, v | 0));
    colors[sel] = COLOR_FORMATS.bgr555.decode(parts[0] | (parts[1] << 5) | (parts[2] << 10));
    upd(false); onchange();
  } }));
  const upd = (setInputs = true) => {
    const v = COLOR_FORMATS.bgr555.encode(colors[sel]);
    if (setInputs) [v & 31, (v >> 5) & 31, (v >> 10) & 31].forEach((x, k) => { sl[k].value = String(x); });
    sw.update(colors, sel);
    vals.textContent = `palette ${sel >> 2} colour ${sel & 3}: ${hex4(v)}`;
  };
  upd();
  const el = section(name, h("div", { class: "t-dim" }, "a row a palette"), sw, row(h("span", {}, "R"), sl[0], h("span", {}, "G"), sl[1], h("span", {}, "B"), sl[2]), vals);
  el.select = (i) => { sel = i; upd(); };
  el.update = () => upd();
  return el;
}

register({
  id: "gbc-tiles",
  name: "Color palettes and attributes",
  group: "Game Boy graphics",
  description: "Game Boy Color: 8+8 BGR555 palettes, tiles in two VRAM banks, the attribute map (palette, bank, flips, priority)",
  targets: ["gameboy"],
  open(ctx, root) {
    const st = { label: "cgb", tiles: [new Uint8Array(64)], map: emptyMap(32, 32), bgPal: defaultCgbPalettes(), objPal: defaultCgbPalettes(), mapW: 32, mapH: 32, loader: true };
    const edWrap = h("div", {});
    const warn = info();
    const out = codeOutput(ctx, () => cgbSource(ctx.target, st));
    const changed = () => {
      st.tiles = ed.tiles;
      warn.textContent = `${st.tiles.length} tiles${st.tiles.length > 256 ? " (256 and up go to VRAM bank 1: the attribute's bank bit is set for them)" : ""}${st.tiles.length > 512 ? " ⚠ only 512 fit" : ""}`;
      out.refresh();
    };
    const ed = new TileEditor(edWrap, { tiles: st.tiles, colors: 4, palette: st.bgPal, palettes: 8, map: st.map, flips: true, maxTiles: 512, onchange: changed,
      oncolor: (i) => { bgEd.select(i); } });
    const prio = attributeBrush(ed, "prio", "priority brush (BG over sprites)");
    const bgEd = cgbPaletteEditor("BG palettes (BCPS/BCPD)", st.bgPal, () => { ed.redraw(); out.refresh(); });
    const objEd = cgbPaletteEditor("OBJ palettes (OCPS/OCPD)", st.objPal, () => out.refresh());
    const tilesTab = h("div", {}, row(prio, h("span", { class: "t-dim" }, "Pick a palette in the editor before placing tiles; the map cell keeps it, and its flips.")), warn, edWrap);
    const palTab = h("div", { class: "t-row" }, bgEd, objEd);
    const imp = info();
    imp.textContent = "Drop an image: each 8x8 tile gets the best of 8 palettes of 4 colours, then repeated (and flipped) tiles are merged.";
    const load = async (f) => {
      const r = cgbImport(await loadImage(f));
      ed.tiles = r.tiles; st.map.cells = r.map.cells; ed.map = st.map; ed.tile = 0;
      r.palettes.forEach((c, i) => { st.bgPal[i] = c; });
      st.label = labelFrom(f.name); labelIn.value = st.label;
      imp.textContent = `${f.name}: ${r.cols}x${r.rows} cells, ${r.tiles.length} unique tiles`;
      bgEd.update(); ed.redraw(); changed();
    };
    const importTab = dropTarget(h("div", {}, row(fileButton("Choose an image…", "image/*", load)), imp), load);
    const labelIn = text(st.label, (v) => { st.label = v; out.refresh(); });
    const outTab = split(h("div", {},
      field("Label", labelIn),
      field("Map size", select([["32x32", "32x32"], ["20x18", "20x18"]], "32x32", (v) => { [st.mapW, st.mapH] = v.split("x").map(Number); out.refresh(); })),
      field("Loader", checkbox(true, (v) => { st.loader = v; out.refresh(); }, "include a routine"))), out);
    root.append(tabs([["Tiles & attributes", tilesTab], ["Palettes", palTab], ["Import", importTab], ["Output", outTab]]));
    changed();
  },
});

/** An image -> CGB tiles (deduplicated with flips), a 32x32 map with palettes and flips, and 32 colours. */
export function cgbImport(img) {
  const r = tilePalettes(img, { palettes: 8, colors: 4, snap: COLOR_FORMATS.bgr555.snap });
  const d = dedupe(r.tiles, { flips: true });
  const map = emptyMap(32, 32);
  d.map.forEach((m, i) => Object.assign(map.cells[Math.floor(i / r.cols) * 32 + (i % r.cols)], { tile: m.tile, h: m.h, v: m.v, pal: r.tilePal[i] }));
  return { tiles: d.tiles, map, palettes: r.palettes.flat(), cols: r.cols, rows: r.rows };
}

// ------------------------------------------------------------------------------ wave tool

register({
  id: "gb-wave",
  name: "Wave RAM designer",
  group: "Game Boy sound",
  description: "Draw channel 3's 32 4-bit samples, preview them, emit $FF30-$FF3F and NR30-NR34",
  targets: ["gameboy", "lr35902"],
  open(ctx, root) {
    const st = { label: "wave", samples: WAVE_PRESETS.sine(), note: 57, vol: 1, len: 0, loader: true };
    const cv = pixelCanvas(32, 16, 12);
    cv.classList.add("t-grid");
    const draw = () => {
      const img = new ImageData(32, 16);
      for (let x = 0; x < 32; x++) for (let y = 0; y < 16; y++) {
        const on = 15 - y <= st.samples[x], d = (y * 32 + x) * 4;
        img.data.set(on ? [125, 255, 79, 255] : [24, 24, 24, 255], d);
      }
      cv.put(img);
    };
    const out = codeOutput(ctx, () => waveSource(ctx.target, st));
    const changed = () => { draw(); out.refresh(); hz.textContent = `${waveHz(waveX(st.note)).toFixed(1)} Hz, x = ${waveX(st.note)}`; };
    let down = false;
    const paint = (e) => { const [x, y] = cv.pixelAt(e); if (x >= 0 && x < 32 && y >= 0 && y < 16) { st.samples[x] = 15 - y; changed(); } };
    cv.addEventListener("mousedown", (e) => { down = true; paint(e); });
    cv.addEventListener("mousemove", (e) => { if (down && e.buttons) paint(e); });
    window.addEventListener("mouseup", () => { down = false; });
    const hz = h("span", { class: "t-dim" });
    const hexIn = text("", (v) => { const a = parseHexList(v); if (a.length === 32) { st.samples = a; changed(); } }, { size: 34 });
    const preview = () => {
      const fr = [waveWrites(st)];
      const secs = st.len ? st.len / 256 + 0.1 : 1;
      for (let i = 1; i < secs * GB_FPS; i++) fr.push([]);
      playFrames(fr, 0.1);
    };
    const left = h("div", {},
      cv,
      row(select(["(preset)", ...Object.keys(WAVE_PRESETS)], "(preset)", (v) => { if (WAVE_PRESETS[v]) { st.samples = WAVE_PRESETS[v](); hexIn.value = st.samples.map((x) => x.toString(16)).join(""); changed(); } }),
        button("Invert", () => { st.samples = st.samples.map((v) => 15 - v); changed(); }),
        button("Shift", () => { st.samples.push(st.samples.shift()); changed(); })),
      field("Samples (32 hex digits)", hexIn),
      field("Note", select(noteOptions(24, 107), st.note, (v) => { st.note = Number(v); changed(); }), hz),
      field("Volume (NR32)", select([[1, "100%"], [2, "50%"], [3, "25%"], [0, "mute"]], 1, (v) => { st.vol = Number(v); changed(); })),
      field("Length (NR31)", number(0, { min: 0, max: 256, oninput: (v) => { st.len = Math.max(0, Math.min(256, v | 0)); changed(); } }), h("span", { class: "t-dim" }, "/256 s, 0 = until stopped")),
      field("Label", text(st.label, (v) => { st.label = v; out.refresh(); })),
      field("Routine", checkbox(true, (v) => { st.loader = v; out.refresh(); }, "include a play routine")),
      row(button("▶ Play", preview, true), button("■ Stop", () => stop())));
    hexIn.value = st.samples.map((x) => x.toString(16)).join("");
    root.append(split(left, out));
    changed();
  },
});

// ------------------------------------------------------------------------------- sfx tool

register({
  id: "gb-sfx",
  name: "Sound effects",
  group: "Game Boy sound",
  description: "Pulse (with sweep) and noise effects as per-frame register writes, with a small player",
  targets: ["gameboy", "lr35902"],
  open(ctx, root) {
    const st = { label: "sfx_laser", prefix: "sfx", ram: 0xC100, player: true, silence: true, ...JSON.parse(JSON.stringify(SFX_PRESETS.laser)) };
    const out = codeOutput(ctx, () => sfxSource(ctx.target, st));
    const stat = info();
    const changed = () => {
      const fr = sfxFrames(st);
      stat.textContent = `${fr.length} frames (${(fr.length / GB_FPS).toFixed(2)} s), ${encodeSfx(fr).length} bytes`;
      out.refresh();
    };
    const sel = (opts, v, set) => select(opts, v, (x) => { set(Number(x)); changed(); });
    const renderStep = (s, i, refresh) => {
      const set = (k) => (v) => { s[k] = v; changed(); };
      const parts = [num("frames", s.frames, 1, 255, set("frames")),
        checkbox(s.trigger, (v) => { s.trigger = v; changed(); }, "trigger")];
      if (st.channel !== 4) {
        parts.push(h("label", { class: "t-check" }, sel(noteOptions(GB_NOTE_LO, GB_NOTE_HI), s.note, set("note"))),
          num("fine", s.fine, -512, 512, set("fine")), num("slide/frame", s.slide, -256, 256, set("slide")),
          sel([[0, "12.5%"], [1, "25%"], [2, "50%"], [3, "75%"]], s.duty, set("duty")));
      } else {
        parts.push(num("shift", s.shift, 0, 15, set("shift")), sel([[0, "15-bit"], [1, "7-bit"]], s.width, set("width")), num("div", s.div, 0, 7, set("div")),
          h("span", { class: "t-dim" }, `${Math.round(noiseHz((s.shift << 4) | s.div))} Hz`));
      }
      parts.push(num("vol", s.vol, 0, 15, set("vol")), sel([[0, "env ↓"], [1, "env ↑"]], s.envDir, set("envDir")), num("pace", s.envPace, 0, 7, set("envPace")),
        num("length", s.len, 0, 64, set("len")));
      if (st.channel === 1) parts.push(num("sweep time", s.sweepPace, 0, 7, set("sweepPace")), sel([[0, "up"], [1, "down"]], s.sweepDir, set("sweepDir")), num("shift", s.sweepShift, 0, 7, set("sweepShift")));
      return parts;
    };
    const steps = stepList(st.steps, { renderItem: renderStep, make: (last) => ({ ...last, trigger: false }), onchange: changed });
    const chanSel = select(Object.entries(SFX_CHANNELS), st.channel, (v) => { st.channel = Number(v); steps.refresh(); changed(); });
    const labelIn = text(st.label, (v) => { st.label = v; out.refresh(); });
    const preset = select(["(preset)", ...Object.keys(SFX_PRESETS)], "(preset)", (v) => {
      if (!SFX_PRESETS[v]) return;
      const p = JSON.parse(JSON.stringify(SFX_PRESETS[v]));
      st.channel = p.channel; st.steps = p.steps; chanSel.value = String(p.channel);
      st.label = "sfx_" + labelFrom(v); labelIn.value = st.label;
      steps.setItems(st.steps); changed();
    });
    const left = h("div", {},
      row(field("Channel", chanSel), preset, button("▶ Play", () => playFrames(sfxFrames(st)), true), button("■ Stop", () => stop())),
      stat,
      h("div", { class: "t-dim" }, "Length: 0 = off, else n/256 s (NRx1). Envelope pace: n/64 s a step, 0 = hold. Sweep time n/128 s; envelope and sweep apply on a trigger."),
      section("Steps", steps),
      field("Label", labelIn),
      field("Silence at the end", checkbox(true, (v) => { st.silence = v; changed(); })),
      field("Player", checkbox(true, (v) => { st.player = v; out.refresh(); }, "include (once a program)")),
      field("Player prefix", text(st.prefix, (v) => { st.prefix = v; out.refresh(); })),
      field("Player RAM", hexInput(st.ram, 4, (v) => { st.ram = v; out.refresh(); }), h("span", { class: "t-dim" }, "3 bytes")));
    root.append(split(left, out));
    changed();
  },
});

// --------------------------------------------------------------------------- tracker tool

register({
  id: "gb-tracker",
  name: "Tracker",
  group: "Game Boy sound",
  description: "4-channel music (pulse, pulse, wave, noise) with instruments, an emulated preview and a VBlank player",
  targets: ["gameboy", "lr35902"],
  open(ctx, root) {
    const st = { label: "music", ram: 0xC110, instruments: DEFAULT_INSTRUMENTS(), wave: WAVE_PRESETS.triangle(), song: demoSong() };
    const out = codeOutput(ctx, () => songSource(ctx.target, st));
    const trWrap = h("div", {});
    const render = (song) => {
      const cs = compileSong(song, st.instruments, st.wave);
      return { samples: renderFrames(songFrames(cs, song.rows * song.speed), RATE, { tail: 0 }), rate: RATE };
    };
    const tr = new Tracker(trWrap, { channels: GB_CHANNELS, instruments: st.instruments.map((i) => i.name), song: st.song, render, onchange: () => out.refresh(), noteRange: [GB_NOTE_LO, GB_NOTE_HI] });
    let cur = 0;
    const previewInst = (ch) => {
      const song = emptySong(4, 1, 45);
      song.channels[ch][0] = { note: ch === 3 ? 72 : 60, inst: cur, vol: null };
      playFrames(songFrames(compileSong(song, st.instruments, st.wave), 45));
    };
    const instBox = h("div", {});
    const names = () => tr.setInstruments(st.instruments.map((i) => i.name));
    const drawInst = () => {
      const s = st.instruments[cur];
      const set = (k) => (v) => { s[k] = v; out.refresh(); };
      const sel = (opts, k) => select(opts, s[k], (v) => { s[k] = Number(v); out.refresh(); });
      instBox.replaceChildren(
        row(select(st.instruments.map((x, i) => [i, `${i}: ${x.name}`]), cur, (v) => { cur = Number(v); drawInst(); }),
          button("+", () => { if (st.instruments.length < 16) { st.instruments.push(gbInstrument({ name: "new" })); cur = st.instruments.length - 1; names(); drawInst(); } }),
          button("✕", () => { if (st.instruments.length > 1) { st.instruments.splice(cur, 1); cur = 0; names(); drawInst(); out.refresh(); } }),
          button("♪ pulse", () => previewInst(0)), button("♪ noise", () => previewInst(3))),
        field("Name", text(s.name, (v) => { s.name = v; names(); })),
        row(num("volume", s.vol, 0, 15, set("vol")), sel([[0, "env ↓"], [1, "env ↑"]], "envDir"), num("pace", s.envPace, 0, 7, set("envPace"))),
        row(h("span", { class: "t-dim" }, "pulse duty"), sel([[0, "12.5%"], [1, "25%"], [2, "50%"], [3, "75%"]], "duty")),
        row(h("span", { class: "t-dim" }, "pulse 1 sweep"), num("time", s.sweepPace, 0, 7, set("sweepPace")), sel([[0, "up"], [1, "down"]], "sweepDir"), num("shift", s.sweepShift, 0, 7, set("sweepShift"))),
        row(h("span", { class: "t-dim" }, "noise"), sel([[0, "15-bit"], [1, "7-bit (metallic)"]], "width")));
    };
    drawInst();
    const waveIn = text(st.wave.map((v) => v.toString(16)).join(""), (v) => { const a = parseHexList(v); if (a.length === 32) { st.wave = a; out.refresh(); } }, { size: 34 });
    const json = () => songToJson(st.song, { instruments: st.instruments, wave: st.wave });
    const loadJson = async (f) => {
      try {
        const d = JSON.parse(await readText(f));
        st.song = d.song; st.instruments = d.instruments || st.instruments; st.wave = d.wave || st.wave;
        tr.song = st.song; names(); cur = 0; drawInst(); waveIn.value = st.wave.map((v) => v.toString(16)).join(""); tr.redraw(); out.refresh();
      } catch (e) { ctx.toast("Not a song file: " + e.message); }
    };
    const side = h("div", {},
      section("Instrument", instBox),
      section("Wave (channel 3)", row(select(["(preset)", ...Object.keys(WAVE_PRESETS)], "(preset)", (v) => { if (WAVE_PRESETS[v]) { st.wave = WAVE_PRESETS[v](); waveIn.value = st.wave.map((x) => x.toString(16)).join(""); out.refresh(); } })), waveIn),
      section("Output", field("Label", text(st.label, (v) => { st.label = v; out.refresh(); })),
        field("RAM", hexInput(st.ram, 4, (v) => { st.ram = v; out.refresh(); }), h("span", { class: "t-dim" }, "4 bytes")),
        row(button("Save song", () => download(`${safeLabel(st.label, "music")}.json`, json())), fileButton("Load song…", ".json", loadJson))),
      h("div", { class: "t-dim" }, "Volume column: 0-F sets the note's initial volume (the instrument's otherwise). Noise notes pick the LFSR clock; the wave channel's volume goes in 4 steps."));
    root.append(split(trWrap, side), out);
  },
});

/** A short demo pattern so the tracker opens with something to play. */
export function demoSong() {
  const s = emptySong(4, 32, 7);
  const mel = [72, null, 76, null, 79, null, 76, null, 74, null, 77, null, 81, null, 77, null, 72, null, 76, null, 79, null, 84, null, 83, null, 79, null, 74, null, -1, null];
  mel.forEach((n, r) => { if (n !== null) Object.assign(s.channels[0][r], { note: n, inst: 0 }); });
  [48, 48, 55, 55, 50, 50, 53, 53].forEach((n, k) => Object.assign(s.channels[2][k * 4], { note: n, inst: 1, vol: 15 }));
  for (let r = 0; r < 32; r += 4) Object.assign(s.channels[3][r], { note: r % 8 ? 84 : 48, inst: r % 8 ? 4 : 3 });
  for (let r = 2; r < 32; r += 8) Object.assign(s.channels[1][r], { note: 64, inst: 2, vol: 8 });
  return s;
}

// ---------------------------------------------------------------------------- header tool

register({
  id: "gb-header",
  name: "Cartridge header",
  group: "Game Boy cartridge",
  description: "MBC type, ROM and RAM sizes, CGB/SGB flags, title and licensee as .cartridge directives",
  targets: ["gameboy"],
  open(ctx, root) {
    const st = headerDefaults();
    const warn = info();
    const out = codeOutput(ctx, () => headerSource(ctx.target, st));
    const changed = () => { const w = headerWarnings(st); warn.textContent = w.length ? "⚠ " + w.join("; ") : ""; out.refresh(); };
    const sel = (opts, k) => select(opts, st[k], (v) => { st[k] = Number(v); changed(); });
    const left = h("div", {},
      field("Title", text(st.title, (v) => { st.title = v; changed(); }, { maxlength: 16 }), h("span", { class: "t-dim" }, "upper case, 16 / 15 (CGB) / 11 (with a manufacturer code)")),
      field("Manufacturer code", text(st.manufacturer, (v) => { st.manufacturer = v; changed(); }, { maxlength: 4, size: 5 })),
      field("Cartridge type ($147)", sel(MBC_TYPES.map(([v, n]) => [v, `${hex2(v)} ${n}`]), "type")),
      field("ROM size ($148)", sel([[-1, "from the program"], ...Array.from({ length: 9 }, (_, i) => [i, `${hex2(i)} ${i < 5 ? (32 << i) + " KiB" : (1 << (i - 5)) + " MiB"} (${2 << i} banks)`])], "romSize")),
      field("RAM size ($149)", sel(RAM_SIZES.map(([v, n]) => [v, `${hex2(v)} ${n}`]), "ramSize")),
      field("Game Boy Color ($143)", sel([[0, "no (DMG)"], [0x80, "$80 also runs on DMG"], [0xC0, "$C0 Color only"]], "cgb")),
      field("Super Game Boy ($146)", checkbox(false, (v) => { st.sgb = v; changed(); }, "$03 SGB functions")),
      field("Licensee ($144)", select(LICENSEES.map(([c, n]) => [c, `${c} ${n}`]), st.license, (v) => { st.license = v; changed(); })),
      field("Old licensee ($14B)", hexInput(st.oldLicense, 2, (v) => { st.oldLicense = v & 255; changed(); }), h("span", { class: "t-dim" }, "$33 = use the new code")),
      field("Destination ($14A)", sel([[0, "$00 Japan"], [1, "$01 elsewhere"]], "destination")),
      field("Version ($14C)", number(0, { min: 0, max: 255, oninput: (v) => { st.version = v & 255; changed(); } })),
      field("Entry point", text("", (v) => { st.entry = v.trim(); changed(); }, { placeholder: "$150" })),
      field("Emit", checkbox(true, (v) => { st.org = v; changed(); }, ".org (ROM size)"), checkbox(true, (v) => { st.main = v; changed(); }, "main stub at $150")),
      warn);
    root.append(split(left, out));
    changed();
  },
});
