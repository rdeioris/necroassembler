// Master System / Game Gear tools: 4bpp tiles, CRAM palettes (SMS 6-bit, Game Gear 12-bit),
// the 32x28 name table, the SN76489 PSG (sound effects, a tracker, note tables).
// Generators are exported pure functions (tests: tools/web/tests/sms.test.mjs). Code they
// write is Z80 in the playground's syntax (OUT ($7F),A, OTIR, LD (IX+2),A…).

import { register, syntax, labelFrom } from "./core.js";
import { h, field, row, section, button, select, number, checkbox, text, fileButton, dropTarget, codeOutput, split, tabs, swatches, readText, download } from "./ui.js";
import { COLOR_FORMATS, loadImage } from "./image.js";
import { encodeTiles, dedupe } from "./tiles.js";
import { play, stop, noteFreq, noteName, noteLabel } from "./audio.js";
import { TileEditor, emptyMap } from "./editor.js";
import { Tracker, emptySong, songToJson } from "./tracker.js";
import { Psg, renderPsgFrames, psgPeriod, psgHz, PSG_NTSC, PSG_PAL, SMS_FPS, PSG_VOLUME } from "./gbsms/psg.js";
import { tilePalettes, attributeBrush, barEditor, num, hexInput } from "./gbsms/shared.js";

export { Psg, renderPsgFrames, psgPeriod, psgHz, PSG_NTSC, PSG_PAL, SMS_FPS, PSG_VOLUME };

const RATE = 48000;
const ind = (t) => "        " + t;
function code(lines) {
  return lines.map((l) => (l === "" || /^[A-Za-z_.][\w.]*:/.test(l) ? l : ind(l))).join("\n");
}
const safeLabel = (s, fallback) => labelFrom(s || fallback) || fallback;
const hex2 = (v) => "$" + (v & 0xFF).toString(16).toUpperCase().padStart(2, "0");
const clockOf = (c) => (c === "pal" ? PSG_PAL : PSG_NTSC);

// ================================================================================ graphics

/**
 * A name table entry (16 bits, little endian in VRAM): bits 0-8 tile, 9 hflip, 10 vflip,
 * 11 palette (1 = the sprite palette), 12 priority (in front of sprites), 13-15 free.
 */
export const nameEntry = (c) => (c.tile & 511) | ((c.h ? 1 : 0) << 9) | ((c.v ? 1 : 0) << 10) | (((c.pal || 0) & 1) << 11) | ((c.prio ? 1 : 0) << 12);

/** CRAM: Master System 32 bytes of 00BBGGRR, Game Gear 32 words of 0000BBBBGGGGRRRR. */
export const cramValues = (colors, mode) => Array.from({ length: 32 }, (_, i) => COLOR_FORMATS[mode === "gg" ? "gg12" : "sms6"].encode(colors[i] || [0, 0, 0]));

export const SMS_MAX_TILES = 448;   // $0000-$37FF, below the name table at $3800

export function smsWarnings(st) {
  const w = [], n = st.tiles.length;
  if (n > 512) w.push(`${n} tiles: a name table entry reaches 512`);
  else if (n > SMS_MAX_TILES) w.push(`${n} tiles: VRAM holds ${SMS_MAX_TILES} below the name table at $3800 (more overwrite it)`);
  if (st.map.cells.some((c) => c.tile >= n)) w.push("the name table uses tiles that do not exist");
  return w;
}

/**
 * Tiles, palette and name table as source. st: { label, mode ("sms" | "gg"), tiles,
 * map (32 x 28 cells: tile, h, v, pal, prio), palette (32 colours: 0-15 background,
 * 16-31 sprites), rows (28 or 24), loader }.
 */
export function smsSource(target, st) {
  const s = syntax(target), L = safeLabel(st.label, "bg");
  const gg = st.mode === "gg";
  const tiles = st.tiles.slice(0, 512);
  const rows = st.rows || 28;
  const out = [];
  out.push(s.comment(`${gg ? "Game Gear" : "Master System"}: ${tiles.length} tiles (4bpp planar, 32 bytes each) at VRAM $0000,\nname table 32x${rows} at $3800 (entries: tile 0-8, hflip 9, vflip 10, palette 11, priority 12),\nCRAM: ${gg ? "32 words 0000BBBBGGGGRRRR" : "32 bytes 00BBGGRR"}, entries 0-15 background, 16-31 sprites.${gg ? "\nThe Game Gear shows columns 6-25 and rows 3-20 of the name table (with no scroll)." : ""}`));
  for (const w of smsWarnings(st)) out.push(s.comment("warning: " + w));
  const cram = cramValues(st.palette, st.mode);
  out.push(gg ? s.words(`${L}_palette`, cram, { perLine: 8 }) : s.bytes(`${L}_palette`, cram, { perLine: 16 }));
  out.push(s.label(`${L}_palette_end`));
  out.push(s.bytes(`${L}_tiles`, Array.from(encodeTiles(tiles, "sms4")), { perLine: 16 }));
  out.push(s.label(`${L}_tiles_end`));
  out.push(s.words(`${L}_names`, st.map.cells.slice(0, rows * 32).map(nameEntry), { perLine: 8 }));
  out.push(s.label(`${L}_names_end`));
  if (st.loader) {
    out.push(s.comment(`${L}_load: writes the tiles, the name table and CRAM through the VDP (ports $BF / $BE).\nAn address is set with two writes to $BF: the low byte, then the high byte | $40 (VRAM)\nor | $C0 (CRAM). Call it with the display off (or in VBlank).`));
    out.push(code([
      `${L}_load:`,
      "LD HL,$4000", `CALL ${L}_addr`, `LD HL,${L}_tiles`, `LD BC,${L}_tiles_end-${L}_tiles`, `CALL ${L}_copy`,
      "LD HL,$7800", `CALL ${L}_addr`, `LD HL,${L}_names`, `LD BC,${L}_names_end-${L}_names`, `CALL ${L}_copy`,
      "LD HL,$C000", `CALL ${L}_addr`, `LD HL,${L}_palette`, `LD BC,${L}_palette_end-${L}_palette`, `CALL ${L}_copy`,
      "RET",
      `${L}_addr:`, "LD A,L", "OUT ($BF),A", "LD A,H", "OUT ($BF),A", "RET",
      `${L}_copy:`, "LD A,(HL)", "OUT ($BE),A", "INC HL", "DEC BC", "LD A,B", "OR C", `JR NZ,${L}_copy`, "RET",
    ]));
  }
  return out.join("\n") + "\n";
}

/** An image -> 4bpp tiles (deduplicated with flips), a 32x28 name table, and palettes. */
export function smsImport(img, { mode = "sms", palettes = 1 } = {}) {
  const snap = COLOR_FORMATS[mode === "gg" ? "gg12" : "sms6"].snap;
  const r = tilePalettes(img, { palettes, colors: 16, snap, maxW: 256, maxH: 224 });
  const d = dedupe(r.tiles, { flips: true });
  const map = emptyMap(32, 28);
  d.map.forEach((m, i) => Object.assign(map.cells[Math.floor(i / r.cols) * 32 + (i % r.cols)], { tile: m.tile, h: m.h, v: m.v, pal: r.tilePal[i] }));
  return { tiles: d.tiles, map, palettes: r.palettes, cols: r.cols, rows: r.rows };
}

/** All 64 Master System colours. */
export const SMS_COLORS = Array.from({ length: 64 }, (_, v) => COLOR_FORMATS.sms6.decode(v));

const defaultPalette = () => {
  const p = [0, 0x3F, 0x2A, 0x15, 0x03, 0x0C, 0x30, 0x0F, 0x33, 0x3C, 0x02, 0x08, 0x20, 0x0B, 0x2E, 0x1F];
  return [...p, ...p].map((v) => COLOR_FORMATS.sms6.decode(v));
};

register({
  id: "sms-tiles",
  name: "Tiles, palettes and name table",
  group: "Master System graphics",
  description: "4bpp tiles, CRAM (Master System 64 colours / Game Gear 4096), the 32x28 name table with flips, palette and priority, image import",
  targets: ["sms"],
  open(ctx, root) {
    const st = { label: "bg", mode: "sms", tiles: [new Uint8Array(64)], map: emptyMap(32, 28), palette: defaultPalette(), rows: 28, loader: true, importPals: 1 };
    const edWrap = h("div", {});
    const warn = h("div", { class: "t-dim" });
    const out = codeOutput(ctx, () => smsSource(ctx.target, st));
    const changed = () => { st.tiles = ed.tiles; const w = smsWarnings(st); warn.textContent = w.length ? "⚠ " + w.join("; ") : `${st.tiles.length} tiles`; out.refresh(); };
    const ed = new TileEditor(edWrap, { tiles: st.tiles, colors: 16, palette: st.palette, palettes: 2, map: st.map, flips: true, maxTiles: 512, onchange: changed, oncolor: (i) => palEd.select(i) });
    const prio = attributeBrush(ed, "prio", "priority brush (in front of sprites)");
    // the Game Gear's visible window, drawn over the map
    const baseRedraw = ed.redraw.bind(ed);
    ed.redraw = () => {
      baseRedraw();
      if (st.mode === "gg" && ed.mapCanvas) { const g = ed.mapCanvas.ctx; g.strokeStyle = "rgba(255,255,0,0.8)"; g.strokeRect(48.5, 24.5, 159, 143); }
    };
    const palEd = smsPaletteEditor(st, () => { ed.redraw(); out.refresh(); });
    const modeSel = select([["sms", "Master System (6-bit colour)"], ["gg", "Game Gear (12-bit colour)"]], "sms", (v) => {
      st.mode = v;
      const f = COLOR_FORMATS[v === "gg" ? "gg12" : "sms6"];
      st.palette.forEach((c, i) => { st.palette[i] = f.snap(c); });
      palEd.rebuild(); ed.redraw(); out.refresh();
    });
    const tilesTab = h("div", {}, row(prio, h("span", { class: "t-dim" }, "palette 0 = background (CRAM 0-15), palette 1 = sprites (16-31).")), warn, edWrap);
    const imp = h("div", { class: "t-dim" }, "Drop an image (up to 256x224): colours snap to the console's, tiles are merged with their flips.");
    const load = async (f) => {
      const r = smsImport(await loadImage(f), { mode: st.mode, palettes: st.importPals });
      ed.tiles = r.tiles; st.map.cells = r.map.cells; ed.map = st.map; ed.tile = 0;
      r.palettes.forEach((p, k) => p.forEach((c, i) => { st.palette[k * 16 + i] = c; }));
      st.label = labelFrom(f.name); labelIn.value = st.label;
      imp.textContent = `${f.name}: ${r.cols}x${r.rows} cells, ${r.tiles.length} unique tiles${r.tiles.length > SMS_MAX_TILES ? " ⚠ more than fit in VRAM" : ""}`;
      palEd.rebuild(); ed.redraw(); changed();
    };
    const importTab = dropTarget(h("div", {}, row(fileButton("Choose an image…", "image/*", load)), imp,
      field("Palettes", select([[1, "background only (16 colours)"], [2, "background + sprite palette (2 x 16)"]], 1, (v) => { st.importPals = Number(v); }))), load);
    const labelIn = text(st.label, (v) => { st.label = v; out.refresh(); });
    const outTab = split(h("div", {},
      field("Label", labelIn),
      field("Name table rows", select([[28, "28 (whole table)"], [24, "24 (192 visible lines)"]], 28, (v) => { st.rows = Number(v); out.refresh(); })),
      field("Loader", checkbox(true, (v) => { st.loader = v; out.refresh(); }, "include a routine")),
      row(button("Download tiles", () => download(`${safeLabel(st.label, "bg")}.4bpp`, encodeTiles(st.tiles, "sms4"))))), out);
    root.append(row(field("Console", modeSel)), tabs([["Tiles & name table", tilesTab], ["Palettes", palEd], ["Import", importTab], ["Output", outTab]]));
    changed();
  },
});

/** CRAM editor: 2 x 16 swatches; Master System picks from the 64 colours, Game Gear has RGB 0-15. */
function smsPaletteEditor(st, onchange) {
  let sel = 0;
  const el = h("div", {});
  const cram = swatches(st.palette, { columns: 16, size: 20, selected: sel, onpick: (i) => { sel = i; draw(); } });
  const pick = swatches(SMS_COLORS, { columns: 16, size: 16, onpick: (i) => { st.palette[sel] = SMS_COLORS[i]; draw(); onchange(); } });
  const vals = h("span", { class: "t-dim" });
  const rgb = [0, 1, 2].map((k) => number(0, { min: 0, max: 15, oninput: (v) => {
    const c = COLOR_FORMATS.gg12.encode(st.palette[sel]);
    const parts = [c & 15, (c >> 4) & 15, (c >> 8) & 15];
    parts[k] = Math.max(0, Math.min(15, v | 0));
    st.palette[sel] = COLOR_FORMATS.gg12.decode(parts[0] | (parts[1] << 4) | (parts[2] << 8));
    draw(false); onchange();
  } }));
  const editor = h("div", {});
  const draw = (inputs = true) => {
    const gg = st.mode === "gg";
    const v = COLOR_FORMATS[gg ? "gg12" : "sms6"].encode(st.palette[sel]);
    cram.update(st.palette, sel);
    vals.textContent = `CRAM ${sel} (${sel < 16 ? "background" : "sprites"}): ${gg ? "$" + v.toString(16).toUpperCase().padStart(4, "0") : hex2(v)}`;
    if (gg && inputs) [v & 15, (v >> 4) & 15, (v >> 8) & 15].forEach((x, k) => { rgb[k].value = String(x); });
    if (!gg) pick.update(SMS_COLORS, SMS_COLORS.findIndex((c) => c.join() === st.palette[sel].join()));
  };
  el.rebuild = () => {
    editor.replaceChildren(st.mode === "gg" ? row(h("span", {}, "R"), rgb[0], h("span", {}, "G"), rgb[1], h("span", {}, "B"), rgb[2]) : h("div", {}, h("div", { class: "t-dim" }, "the 64 colours"), pick));
    draw();
  };
  el.select = (i) => { sel = i; draw(); };
  el.append(section("CRAM", h("div", { class: "t-dim" }, "top row: background (0-15), bottom row: sprites (16-31; colour 16 is transparent for sprites)"), cram, vals, editor));
  el.rebuild();
  return el;
}

// =================================================================================== PSG

/** A PSG latch + data pair for a tone period: 1 cc 0 llll, 0 0 hhhhhh. */
export const toneBytes = (ch, n) => [0x80 | (ch << 5) | (n & 15), (n >> 4) & 0x3F];
/** A latch byte setting a channel's attenuation: 1 cc 1 aaaa. */
export const attByte = (ch, a) => 0x90 | (ch << 5) | (a & 15);
/** The noise control latch: 1 11 0 0 f rr. */
export const noiseByte = (white, rate) => 0xE0 | ((white ? 1 : 0) << 2) | (rate & 3);

export function psgDefaults(o = {}) {
  const frames = 24;
  return { label: "sfx_beep", channel: 0, note: 72, frames, vol: Array.from({ length: frames }, (_, i) => Math.max(0, 15 - (i >> 1))), pitch: Array(frames).fill(24),
    white: 1, rate: 0, clock: "ntsc", a4: 440, silence: true, player: true, prefix: "psg", ram: 0xC100, ...o };
}

const envOf = (frames, f) => Array.from({ length: frames }, (_, i) => f(i, frames));
export const PSG_PRESETS = {
  beep: () => psgDefaults(),
  coin: () => psgDefaults({ label: "sfx_coin", note: 83, frames: 20, vol: envOf(20, (i) => Math.max(0, 15 - (i >> 1))), pitch: envOf(20, (i) => (i < 4 ? 24 : 29)) }),
  laser: () => psgDefaults({ label: "sfx_laser", note: 96, frames: 16, vol: envOf(16, (i) => 15 - i), pitch: envOf(16, (i) => Math.max(0, 24 - i * 2)) }),
  jump: () => psgDefaults({ label: "sfx_jump", note: 60, frames: 14, vol: envOf(14, (i) => 14 - i), pitch: envOf(14, (i) => 24 + i) }),
  explosion: () => psgDefaults({ label: "sfx_explosion", channel: 3, frames: 40, vol: envOf(40, (i) => Math.max(0, 15 - (i * 15 / 40) | 0)), white: 1, rate: 2 }),
  hit: () => psgDefaults({ label: "sfx_hit", channel: 3, frames: 10, vol: envOf(10, (i) => 15 - i), white: 1, rate: 0 }),
  "engine (periodic)": () => psgDefaults({ label: "sfx_engine", channel: 3, frames: 30, note: 48, vol: Array(30).fill(12), pitch: envOf(30, (i) => 24 + Math.round(3 * Math.sin(i / 3))), white: 0, rate: 3 }),
};

/**
 * A PSG sound -> port bytes for each frame. Tone channels write the period (only the latch
 * byte when the high 6 bits did not change) and the attenuation when they change; noise
 * writes its control on the first frame (with rate 3 it follows tone 3's period, which the
 * sound then sets, with tone 3 silenced).
 */
export function psgSfxFrames(st) {
  const ch = st.channel, clock = clockOf(st.clock), frames = [];
  let per = -1, att = -1;
  const linked = ch === 3 && (st.rate & 3) === 3;
  for (let f = 0; f < st.frames; f++) {
    const b = [];
    if (ch === 3 && f === 0) { b.push(noiseByte(st.white, st.rate)); if (linked) b.push(attByte(2, 15)); }
    if (ch < 3 || linked) {
      const pc = ch < 3 ? ch : 2;
      const n = psgPeriod(noteFreq(st.note + ((st.pitch[f] ?? 24) - 24), st.a4), clock);
      if (n !== per) {
        const [lo, hi] = toneBytes(pc, n);
        b.push(lo);
        if (per < 0 || (per >> 4) !== (n >> 4)) b.push(hi);
        per = n;
      }
    }
    const a = 15 - Math.max(0, Math.min(15, st.vol[f] ?? 0));
    if (a !== att) { b.push(attByte(ch, a)); att = a; }
    frames.push(b);
  }
  if (st.silence && att !== 15) frames.push([attByte(ch, 15)]);
  return frames;
}

/** Frames of port bytes -> the player's records: n then n bytes; $80+w waits w frames; $FF ends. */
export function encodePsgSfx(frames) {
  const out = [];
  let idle = 0;
  const flush = () => { while (idle > 0) { const w = Math.min(126, idle); out.push(0x80 | w); idle -= w; } };
  for (const b of frames) {
    if (!b.length) { idle++; continue; }
    flush();
    out.push(b.length, ...b);
  }
  flush();
  out.push(0xFF);
  return out;
}

export function decodePsgSfx(bytes) {
  const frames = [];
  for (let i = 0; i < bytes.length && bytes[i] !== 0xFF;) {
    const n = bytes[i++];
    if (n & 0x80) { for (let k = 0; k < (n & 0x7F); k++) frames.push([]); continue; }
    frames.push(Array.from(bytes.slice(i, i + n)));
    i += n;
  }
  return frames;
}

/** The sound effect player in Z80: P_init, P_play (HL = a sound), P_update once a frame. */
export function psgSfxPlayer(target, P = "psg", ram = 0xC100) {
  const s = syntax(target);
  return [
    s.comment(`PSG sound effect player. RAM: ${P}_ptr (2 bytes, 0 when idle), ${P}_wait.\n${P}_init once; ${P}_play with HL = a sound; ${P}_update once a frame. Each frame's bytes go to\nport $7F with OTIR.`),
    s.constant(`${P}_ptr`, ram, true), s.constant(`${P}_wait`, ram + 2, true),
    code([
      `${P}_init:`, "LD A,$9F", "OUT ($7F),A", "LD A,$BF", "OUT ($7F),A", "LD A,$DF", "OUT ($7F),A", "LD A,$FF", "OUT ($7F),A",
      "LD HL,0", `LD (${P}_ptr),HL`, "XOR A", `LD (${P}_wait),A`, "RET",
      `${P}_play:`, `LD (${P}_ptr),HL`, "XOR A", `LD (${P}_wait),A`, "RET",
      `${P}_update:`, `LD A,(${P}_wait)`, "OR A", "JR Z,.go", "DEC A", `LD (${P}_wait),A`, "RET",
      ".go:", `LD HL,(${P}_ptr)`, "LD A,H", "OR L", "RET Z",
      "LD A,(HL)", "INC HL", "CP $FF", "JR Z,.end", "BIT 7,A", "JR Z,.out",
      "AND $7F", "DEC A", `LD (${P}_wait),A`, "JR .save",
      ".out:", "OR A", "JR Z,.save", "LD B,A", "LD C,$7F", "OTIR",
      ".save:", `LD (${P}_ptr),HL`, "RET",
      ".end:", "LD HL,0", `LD (${P}_ptr),HL`, "RET",
    ]),
  ].join("\n");
}

export function psgSfxSource(target, st) {
  const s = syntax(target), L = safeLabel(st.label, "sfx");
  const frames = psgSfxFrames(st), data = encodePsgSfx(frames);
  const out = [s.comment(`PSG sound on ${st.channel < 3 ? "tone " + (st.channel + 1) : "noise"}: ${frames.length} frames, ${data.length} bytes (${st.clock === "pal" ? "PAL" : "NTSC"} clock).`),
    s.bytes(L, data, { perLine: 16 })];
  if (st.player) out.push(psgSfxPlayer(target, safeLabel(st.prefix, "psg"), st.ram));
  return out.join("\n") + "\n";
}

// =============================================================================== tracker

export const PSG_NOTE_LO = 45, PSG_NOTE_HI = 108;   // A2 (period 1017 on NTSC) .. C8
export const PSG_CHANNELS = ["Tone 1", "Tone 2", "Tone 3", "Noise"];

/** env: volumes 0-15 a frame (the last one is held). noise: white, rate 0-3 (3 = tone 3's period). */
export function psgInstrument(o = {}) {
  return { name: "lead", env: [15, 14, 13, 12, 12, 11, 11, 10], white: 1, rate: 0, ...o };
}
export const DEFAULT_PSG_INSTRUMENTS = () => [
  psgInstrument({ name: "lead", env: [15, 14, 13, 12, 12, 11, 11, 10, 10, 9] }),
  psgInstrument({ name: "pluck", env: [15, 12, 10, 8, 6, 5, 4, 3, 2, 1, 0] }),
  psgInstrument({ name: "pad", env: [6, 8, 10, 12, 13, 14, 14, 13] }),
  psgInstrument({ name: "kick", env: [15, 13, 10, 6, 3, 0], white: 0, rate: 2 }),
  psgInstrument({ name: "hat", env: [12, 8, 4, 0], white: 1, rate: 0 }),
  psgInstrument({ name: "snare", env: [15, 12, 9, 7, 5, 3, 1, 0], white: 1, rate: 1 }),
];

/** An instrument's envelope as player bytes: attenuations, the last one | $80 (held). */
export const envBytes = (ins) => {
  const e = (ins.env && ins.env.length ? ins.env : [15]).map((v) => 15 - Math.max(0, Math.min(15, v | 0)));
  e[e.length - 1] |= 0x80;
  return e;
};

/** The pre-split period table: [N & 15, N >> 4] for each note from A2. */
export function periodTable(clock = PSG_NTSC, a4 = 440, lo = PSG_NOTE_LO, hi = PSG_NOTE_HI) {
  const t = [];
  for (let n = lo; n <= hi; n++) { const p = psgPeriod(noteFreq(n, a4), clock); t.push(p & 15, (p >> 4) & 0x3F); }
  return t;
}

/**
 * A song -> the player's tables. Cells: 2 bytes a channel a row (note: 0 none, $FF off,
 * 1 + note - A2; instrument << 4 | volume). Instruments: envelope address and noise control.
 */
export function compilePsgSong(song, instruments, { clock = "ntsc", a4 = 440 } = {}) {
  const cells = [];
  for (let r = 0; r < song.rows; r++) {
    for (let c = 0; c < 4; c++) {
      const cell = song.channels[c][r] || { note: null };
      if (cell.note === null || cell.note === undefined) { cells.push(0, 0); continue; }
      if (cell.note < 0) { cells.push(0xFF, 0); continue; }
      const inst = Math.max(0, Math.min(15, cell.inst | 0));
      const vol = cell.vol === null || cell.vol === undefined ? 15 : cell.vol;
      cells.push(Math.max(PSG_NOTE_LO, Math.min(PSG_NOTE_HI, cell.note)) - PSG_NOTE_LO + 1, (inst << 4) | (vol & 15));
    }
  }
  const ins = instruments.slice(0, 16);
  if (!ins.length) ins.push(psgInstrument());
  return { speed: song.speed, rows: song.rows, cells, envs: ins.map(envBytes), noise: ins.map((i) => ((i.white ? 1 : 0) << 2) | (i.rate & 3)), periods: periodTable(clockOf(clock), a4) };
}

/** What the Z80 player writes to port $7F, frame by frame (a JS mirror of it). */
export function psgSongFrames(cs, nFrames) {
  const frames = [];
  let tick = 1, row = 0, ptr = 0;
  const chans = [0, 1, 2, 3].map(() => ({ env: null, pos: 0, att: 0, on: false }));
  for (let f = 0; f < nFrames; f++) {
    const b = [];
    if (--tick === 0) {
      tick = cs.speed;
      for (let c = 0; c < 4; c++) {
        const e = cs.cells[ptr], d = cs.cells[ptr + 1], ch = chans[c];
        ptr += 2;
        if (!e) continue;
        if (e === 0xFF) { ch.on = false; b.push(0x9F | (c << 5)); continue; }
        ch.att = (d & 15) ^ 15; ch.on = true;
        const inst = d >> 4;
        ch.env = cs.envs[inst] || cs.envs[0]; ch.pos = 0;
        let latch = 0x80 | (c << 5);
        if (c === 3) {
          const ctrl = cs.noise[inst] ?? 0;
          b.push(0xE0 | (ctrl & 7));
          if ((ctrl & 3) !== 3) continue;
          latch = 0xC0;
        }
        b.push(cs.periods[(e - 1) * 2] | latch, cs.periods[(e - 1) * 2 + 1]);
      }
      if (++row === cs.rows) { row = 0; ptr = 0; }
    }
    chans.forEach((ch, c) => {
      if (!ch.on) return;
      const a = ch.env[ch.pos];
      if (!(a & 0x80)) ch.pos++;
      b.push(0x90 | (c << 5) | Math.min(15, (a & 15) + ch.att));
    });
    frames.push(b);
  }
  return frames;
}

/** The music player in Z80: P_init, P_update once a frame. Uses IX for the channels' state. */
export function psgSongPlayer(target, P, ram, cs) {
  const s = syntax(target);
  return [
    s.comment(`PSG music player: ${P}_init once, then ${P}_update once a frame. RAM: ${P}_tick, ${P}_row,\n${P}_ptr (2), ${P}_chan (4 x 4: envelope address, 15 - volume, playing).`),
    s.constant(`${P}_tick`, ram, true), s.constant(`${P}_row`, ram + 1, true), s.constant(`${P}_ptr`, ram + 2, true), s.constant(`${P}_chan`, ram + 4, true),
    code([
      `${P}_init:`, "LD A,$9F", "OUT ($7F),A", "LD A,$BF", "OUT ($7F),A", "LD A,$DF", "OUT ($7F),A", "LD A,$FF", "OUT ($7F),A",
      `LD HL,${P}_chan`, "LD B,16", "XOR A",
      ".clear:", "LD (HL),A", "INC HL", "DJNZ .clear",
      `LD (${P}_row),A`, "INC A", `LD (${P}_tick),A`, `LD HL,${P}_song`, `LD (${P}_ptr),HL`, "RET",
      "",
      `${P}_update:`, `LD HL,${P}_tick`, "DEC (HL)", "JR NZ,.env", `LD (HL),${cs.speed}`,
      `LD HL,(${P}_ptr)`, `LD IX,${P}_chan`, "LD C,$80", "LD B,4",
      ".row:", "LD E,(HL)", "INC HL", "LD D,(HL)", "INC HL", "PUSH HL", "PUSH BC", `CALL ${P}_cell`, "POP BC", "POP HL",
      "LD DE,4", "ADD IX,DE", "LD A,C", "ADD A,$20", "LD C,A", "DJNZ .row",
      `LD A,(${P}_row)`, "INC A", `CP ${cs.rows & 255}`, "JR NZ,.store", "XOR A", `LD HL,${P}_song`,
      ".store:", `LD (${P}_row),A`, `LD (${P}_ptr),HL`,
      ".env:", `LD IX,${P}_chan`, "LD C,$90", "LD B,4",
      ".chan:", "LD A,(IX+3)", "OR A", "JR Z,.next",
      "LD L,(IX+0)", "LD H,(IX+1)", "LD A,(HL)", "BIT 7,A", "JR NZ,.hold", "INC HL", "LD (IX+0),L", "LD (IX+1),H",
      ".hold:", "AND $0F", "ADD A,(IX+2)", "CP 16", "JR C,.loud", "LD A,15",
      ".loud:", "OR C", "OUT ($7F),A",
      ".next:", "LD DE,4", "ADD IX,DE", "LD A,C", "ADD A,$20", "LD C,A", "DJNZ .chan", "RET",
      "",
      `${P}_cell:`, "LD A,E", "OR A", "RET Z", "INC A", "JR NZ,.on",
      "LD (IX+3),A", "LD A,C", "OR $1F", "OUT ($7F),A", "RET",
      ".on:", "LD A,D", "AND $0F", "XOR $0F", "LD (IX+2),A", "LD (IX+3),1",
      "LD A,D", "AND $F0", "RRCA", "RRCA", "LD L,A", "LD H,0", "PUSH DE", `LD DE,${P}_inst`, "ADD HL,DE", "POP DE",
      "LD A,(HL)", "LD (IX+0),A", "INC HL", "LD A,(HL)", "LD (IX+1),A", "INC HL", "LD B,(HL)",
      "LD A,C", "CP $E0", "JR NZ,.tone",
      "LD A,B", "AND $07", "OR $E0", "OUT ($7F),A", "LD A,B", "AND $03", "CP $03", "RET NZ", "LD C,$C0",
      ".tone:", "LD A,E", "DEC A", "ADD A,A", "LD L,A", "LD H,0", `LD DE,${P}_periods`, "ADD HL,DE",
      "LD A,(HL)", "OR C", "OUT ($7F),A", "INC HL", "LD A,(HL)", "OUT ($7F),A", "RET",
    ]),
  ].join("\n");
}

export function psgSongSource(target, st) {
  const s = syntax(target), P = safeLabel(st.label, "music");
  const cs = compilePsgSong(st.song, st.instruments, st);
  const out = [
    s.comment(`PSG music: ${cs.rows} rows, ${cs.speed} frames a row, ${st.clock === "pal" ? "PAL" : "NTSC"} periods.\nCells: note (0 none, $FF off, 1 + note - A2), instrument << 4 | volume.`),
    s.bytes(`${P}_song`, cs.cells, { perLine: 8 }),
    s.comment("instruments: envelope address, noise control (white << 2 | rate; rate 3 = tone 3's period), 0"),
    s.label(`${P}_inst`),
    ...cs.envs.map((_, i) => `${ind(".dw")} ${P}_env${i}\n${ind(".db")} ${hex2(cs.noise[i])}, $00`),
    s.comment("envelopes: attenuation a frame, the last one | $80 is held"),
    ...cs.envs.map((e, i) => s.bytes(`${P}_env${i}`, e)),
    s.bytes(`${P}_periods`, cs.periods, { perLine: 16, title: "tone periods from A2: low 4 bits, high 6 bits (the latch and data bytes' payloads)" }),
    psgSongPlayer(target, P, st.ram ?? 0xC110, cs),
  ];
  return out.join("\n") + "\n";
}

// ============================================================================ note table

/** Note table rows: { note, name, period, hz, cents }. */
export function noteTable({ clock = "ntsc", a4 = 440, from = PSG_NOTE_LO, to = PSG_NOTE_HI } = {}) {
  const c = clockOf(clock), out = [];
  for (let n = from; n <= to; n++) {
    const want = noteFreq(n, a4), p = psgPeriod(want, c), hz = psgHz(p, c);
    out.push({ note: n, name: noteName(n), period: p, hz, cents: 1200 * Math.log2(hz / want) });
  }
  return out;
}

/** format: "words" (.dw periods), "bytes" (latch + data bytes for a channel) or "split" (low 4, high 6). */
export function noteTableSource(target, st) {
  const s = syntax(target), L = safeLabel(st.label, "psg_notes");
  const rows = noteTable(st);
  const head = s.comment(`SN76489 tone periods (N = ${st.clock === "pal" ? "3546893" : "3579545"} / (32 f)), ${rows[0].name} to ${rows[rows.length - 1].name}, A4 = ${st.a4} Hz.`);
  const out = [head];
  if (st.constants) for (const r of rows) out.push(s.constant(`${L}_${noteLabel(r.note)}`, r.period));
  if (st.format === "bytes") {
    out.push(s.comment(`latch + data byte pairs for channel ${st.channel} (write both to port $7F)`));
    out.push(s.label(L));
    for (const r of rows) out.push(s.data(toneBytes(st.channel, r.period), { comment: `${r.name} ${r.hz.toFixed(1)} Hz` }));
  } else if (st.format === "split") {
    out.push(s.comment("low 4 bits, high 6 bits: OR the first with $80 | channel << 5"));
    out.push(s.label(L));
    for (const r of rows) out.push(s.data([r.period & 15, r.period >> 4], { comment: `${r.name} ${r.hz.toFixed(1)} Hz` }));
  } else {
    out.push(s.label(L));
    for (let i = 0; i < rows.length; i += 12) out.push(s.data(rows.slice(i, i + 12).map((r) => r.period), { size: 2, comment: rows[i].name }));
  }
  return out.join("\n") + "\n";
}

// ================================================================================== UI

const noteOptions = (lo, hi) => Array.from({ length: hi - lo + 1 }, (_, i) => [lo + i, noteName(lo + i)]);
const fpsOf = (c) => SMS_FPS[c === "pal" ? "pal" : "ntsc"];
const playPsg = (frames, clock, tail = 0.3) => play(renderPsgFrames(frames, { clock: clockOf(clock), fps: fpsOf(clock), rate: RATE, tail }), RATE);

register({
  id: "sms-psg",
  name: "PSG sound designer",
  group: "Master System sound",
  description: "SN76489 tone and noise effects with per-frame volume and pitch envelopes, emulated preview, a small OTIR player",
  targets: ["sms", "z80"],
  open(ctx, root) {
    const st = psgDefaults();
    const out = codeOutput(ctx, () => psgSfxSource(ctx.target, st));
    const stat = h("div", { class: "t-dim" });
    const changed = () => {
      const fr = psgSfxFrames(st);
      const n = psgPeriod(noteFreq(st.note, st.a4), clockOf(st.clock));
      stat.textContent = `${fr.length} frames, ${encodePsgSfx(fr).length} bytes; ${noteName(st.note)}: period ${n} = ${psgHz(n, clockOf(st.clock)).toFixed(1)} Hz`;
      out.refresh();
    };
    const volEd = barEditor(st.vol, { max: 15, onchange: (v) => { st.vol = v; changed(); }, label: (v) => `volume ${v} (attenuation ${15 - v}, -${2 * (15 - v)} dB)` });
    const pitchEd = barEditor(st.pitch, { max: 48, height: 72, onchange: (v) => { st.pitch = v; changed(); }, label: (v) => `${v - 24 >= 0 ? "+" : ""}${v - 24} semitones`, colorOf: (v) => (v === 24 ? "#555" : "#4fa8ff") });
    const resize = (n) => {
      n = Math.max(1, Math.min(255, n | 0));
      while (st.vol.length < n) st.vol.push(st.vol[st.vol.length - 1] ?? 0);
      while (st.pitch.length < n) st.pitch.push(st.pitch[st.pitch.length - 1] ?? 24);
      st.vol.length = n; st.pitch.length = n; st.frames = n;
      volEd.set(st.vol); pitchEd.set(st.pitch); changed();
    };
    const chSel = select([[0, "Tone 1"], [1, "Tone 2"], [2, "Tone 3"], [3, "Noise"]], st.channel, (v) => { st.channel = Number(v); changed(); });
    const noteSel = select(noteOptions(PSG_NOTE_LO, PSG_NOTE_HI), st.note, (v) => { st.note = Number(v); changed(); });
    const whiteSel = select([[1, "white"], [0, "periodic"]], st.white, (v) => { st.white = Number(v); changed(); });
    const rateSel = select([[0, "N=$10 (clock/512)"], [1, "N=$20 (clock/1024)"], [2, "N=$40 (clock/2048)"], [3, "tone 3's period (uses the note)"]], st.rate, (v) => { st.rate = Number(v); changed(); });
    const framesIn = number(st.frames, { min: 1, max: 255, oninput: resize });
    const labelIn = text(st.label, (v) => { st.label = v; out.refresh(); });
    const load = (p) => {
      Object.assign(st, p, { player: st.player, prefix: st.prefix, ram: st.ram, clock: st.clock });
      chSel.value = String(st.channel); noteSel.value = String(st.note); whiteSel.value = String(st.white); rateSel.value = String(st.rate);
      framesIn.value = String(st.frames); labelIn.value = st.label; volEd.set(st.vol); pitchEd.set(st.pitch); changed();
    };
    const left = h("div", {},
      row(select(["(preset)", ...Object.keys(PSG_PRESETS)], "(preset)", (v) => { if (PSG_PRESETS[v]) load(PSG_PRESETS[v]()); }),
        button("▶ Play", () => playPsg(psgSfxFrames(st), st.clock), true), button("■ Stop", () => stop())),
      stat,
      field("Channel", chSel), field("Note", noteSel), field("Frames", framesIn),
      field("Noise", whiteSel, rateSel),
      section("Volume a frame (15 loudest)", volEd),
      section("Pitch a frame (semitones, middle = 0)", pitchEd,
        row(button("Flat", () => { st.pitch = Array(st.frames).fill(24); pitchEd.set(st.pitch); changed(); }),
          button("Slide down", () => { st.pitch = st.pitch.map((_, i) => Math.max(0, 24 - Math.round(i * 24 / st.frames))); pitchEd.set(st.pitch); changed(); }),
          button("Slide up", () => { st.pitch = st.pitch.map((_, i) => Math.min(48, 24 + Math.round(i * 24 / st.frames))); pitchEd.set(st.pitch); changed(); }),
          button("Arpeggio", () => { st.pitch = st.pitch.map((_, i) => 24 + [0, 4, 7][i % 3]); pitchEd.set(st.pitch); changed(); }),
          button("Vibrato", () => { st.pitch = st.pitch.map((_, i) => 24 + Math.round(Math.sin(i / 2))); pitchEd.set(st.pitch); changed(); }))),
      row(button("Fade out", () => { st.vol = st.vol.map((_, i) => Math.round(15 * (1 - i / st.frames))); volEd.set(st.vol); changed(); }),
        button("Full", () => { st.vol = Array(st.frames).fill(15); volEd.set(st.vol); changed(); })),
      field("Clock", select([["ntsc", "NTSC 3579545 Hz, 59.92 fps"], ["pal", "PAL 3546893 Hz, 49.70 fps"]], st.clock, (v) => { st.clock = v; changed(); })),
      field("Label", labelIn),
      field("Silence at the end", checkbox(true, (v) => { st.silence = v; changed(); })),
      field("Player", checkbox(true, (v) => { st.player = v; out.refresh(); }, "include (once a program)")),
      field("Player prefix", text(st.prefix, (v) => { st.prefix = v; out.refresh(); })),
      field("Player RAM", hexInput(st.ram, 4, (v) => { st.ram = v; out.refresh(); }), h("span", { class: "t-dim" }, "3 bytes")));
    root.append(split(left, out));
    changed();
  },
});

register({
  id: "sms-tracker",
  name: "PSG tracker",
  group: "Master System sound",
  description: "3 tone channels and noise with volume-envelope instruments, emulated preview and a Z80 player",
  targets: ["sms", "z80"],
  open(ctx, root) {
    const st = { label: "music", ram: 0xC110, clock: "ntsc", a4: 440, instruments: DEFAULT_PSG_INSTRUMENTS(), song: demoPsgSong() };
    const out = codeOutput(ctx, () => psgSongSource(ctx.target, st));
    const trWrap = h("div", {});
    const render = (song) => {
      const cs = compilePsgSong(song, st.instruments, st);
      return { samples: renderPsgFrames(psgSongFrames(cs, song.rows * song.speed), { clock: clockOf(st.clock), fps: fpsOf(st.clock), rate: RATE, tail: 0 }), rate: RATE };
    };
    const tr = new Tracker(trWrap, { channels: PSG_CHANNELS, instruments: st.instruments.map((i) => i.name), song: st.song, render, onchange: () => out.refresh(), noteRange: [PSG_NOTE_LO, PSG_NOTE_HI] });
    let cur = 0;
    const names = () => tr.setInstruments(st.instruments.map((i) => i.name));
    const instBox = h("div", {});
    const preview = (ch) => {
      const song = emptySong(4, 1, 50);
      song.channels[ch][0] = { note: 69, inst: cur, vol: null };
      playPsg(psgSongFrames(compilePsgSong(song, st.instruments, st), 50), st.clock);
    };
    const drawInst = () => {
      const s = st.instruments[cur];
      const env = barEditor(s.env, { max: 15, onchange: (v) => { s.env = v; out.refresh(); }, label: (v) => `volume ${v}` });
      instBox.replaceChildren(
        row(select(st.instruments.map((x, i) => [i, `${i}: ${x.name}`]), cur, (v) => { cur = Number(v); drawInst(); }),
          button("+", () => { if (st.instruments.length < 16) { st.instruments.push(psgInstrument({ name: "new" })); cur = st.instruments.length - 1; names(); drawInst(); } }),
          button("✕", () => { if (st.instruments.length > 1) { st.instruments.splice(cur, 1); cur = 0; names(); drawInst(); out.refresh(); } }),
          button("♪ tone", () => preview(0)), button("♪ noise", () => preview(3))),
        field("Name", text(s.name, (v) => { s.name = v; names(); })),
        field("Envelope frames", number(s.env.length, { min: 1, max: 64, oninput: (n) => {
          n = Math.max(1, Math.min(64, n | 0));
          while (s.env.length < n) s.env.push(s.env[s.env.length - 1]);
          s.env.length = n; env.set(s.env); out.refresh();
        } })),
        env,
        h("div", { class: "t-dim" }, "volume a frame; the last frame is held until the next note or OFF"),
        field("On the noise channel", select([[1, "white"], [0, "periodic"]], s.white, (v) => { s.white = Number(v); out.refresh(); }),
          select([[0, "rate $10"], [1, "rate $20"], [2, "rate $40"], [3, "tone 3's period (the note)"]], s.rate, (v) => { s.rate = Number(v); out.refresh(); })));
    };
    drawInst();
    const loadJson = async (f) => {
      try {
        const d = JSON.parse(await readText(f));
        st.song = d.song; st.instruments = d.instruments || st.instruments;
        tr.song = st.song; cur = 0; names(); drawInst(); tr.redraw(); out.refresh();
      } catch (e) { ctx.toast("Not a song file: " + e.message); }
    };
    const side = h("div", {},
      section("Instrument", instBox),
      section("Output",
        field("Label", text(st.label, (v) => { st.label = v; out.refresh(); })),
        field("Clock", select([["ntsc", "NTSC"], ["pal", "PAL"]], "ntsc", (v) => { st.clock = v; out.refresh(); })),
        field("RAM", hexInput(st.ram, 4, (v) => { st.ram = v; out.refresh(); }), h("span", { class: "t-dim" }, "20 bytes")),
        row(button("Save song", () => download(`${safeLabel(st.label, "music")}.json`, songToJson(st.song, { instruments: st.instruments }))), fileButton("Load song…", ".json", loadJson))),
      h("div", { class: "t-dim" }, "Volume column: 0-F (F loudest, the default) scales the envelope. On the noise channel the instrument picks white/periodic and the rate; with tone 3's rate the note sets tone 3's period, so leave Tone 3 empty there."));
    root.append(split(trWrap, side), out);
  },
});

/** A demo pattern for the PSG tracker. */
export function demoPsgSong() {
  const s = emptySong(4, 32, 7);
  [72, null, 74, null, 76, null, 79, null, 76, null, 74, null, 72, null, null, null, 69, null, 72, null, 74, null, 76, null, 74, null, 72, null, 71, null, -1, null]
    .forEach((n, r) => { if (n !== null) Object.assign(s.channels[0][r], { note: n, inst: 0 }); });
  [48, 48, 45, 45, 53, 53, 55, 55].forEach((n, k) => Object.assign(s.channels[1][k * 4], { note: n, inst: 1, vol: 13 }));
  for (let r = 0; r < 32; r += 8) Object.assign(s.channels[2][r + 2], { note: 64, inst: 2, vol: 8 });
  for (let r = 0; r < 32; r += 2) Object.assign(s.channels[3][r], { note: 60, inst: r % 8 === 0 ? 3 : r % 8 === 4 ? 5 : 4 });
  return s;
}

register({
  id: "sms-notes",
  name: "PSG note table",
  group: "Master System sound",
  description: "SN76489 tone periods for each note (NTSC or PAL clock), as words or ready port bytes",
  targets: ["sms", "z80"],
  open(ctx, root) {
    const st = { label: "psg_notes", clock: "ntsc", a4: 440, from: PSG_NOTE_LO, to: PSG_NOTE_HI, format: "words", channel: 0, constants: false };
    const out = codeOutput(ctx, () => noteTableSource(ctx.target, st));
    const table = h("div", { class: "t-scroll", style: { maxHeight: "40vh" } });
    const changed = () => {
      st.from = Math.max(0, Math.min(st.from, st.to));
      const rows = noteTable(st);
      table.replaceChildren(h("table", {}, h("thead", {}, h("tr", {}, ...["note", "period", "Hz", "cents"].map((t) => h("th", {}, t)))),
        h("tbody", {}, ...rows.map((r) => h("tr", {}, h("td", {}, r.name), h("td", {}, String(r.period)), h("td", {}, r.hz.toFixed(2)),
          h("td", { class: Math.abs(r.cents) > 10 ? "" : "t-dim" }, (r.cents >= 0 ? "+" : "") + r.cents.toFixed(1)))))));
      out.refresh();
    };
    const left = h("div", {},
      field("Clock", select([["ntsc", "NTSC (3579545 Hz)"], ["pal", "PAL (3546893 Hz)"]], "ntsc", (v) => { st.clock = v; changed(); })),
      field("A4 (Hz)", number(440, { min: 400, max: 480, step: 0.1, oninput: (v) => { st.a4 = v || 440; changed(); } })),
      field("From", select(noteOptions(33, 120), st.from, (v) => { st.from = Number(v); changed(); })),
      field("To", select(noteOptions(33, 120), st.to, (v) => { st.to = Number(v); changed(); })),
      field("Format", select([["words", "periods (.dw)"], ["split", "low 4 + high 6 bits (.db pairs)"], ["bytes", "latch + data bytes for a channel"]], "words", (v) => { st.format = v; changed(); }),
        select([[0, "tone 1"], [1, "tone 2"], [2, "tone 3"]], 0, (v) => { st.channel = Number(v); changed(); })),
      field("Constants", checkbox(false, (v) => { st.constants = v; changed(); }, "one per note")),
      field("Label", text(st.label, (v) => { st.label = v; out.refresh(); })),
      h("div", { class: "t-dim" }, "Periods above 1023 do not fit (below A2 on NTSC); high notes get coarse: cents show the error."),
      table);
    root.append(split(left, out));
    changed();
  },
});
