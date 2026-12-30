// The Neo Geo as the debugger describes it (NEOGEO, below; web/debugger.js keeps what every machine
// shares): the 68000's sections (web/m68k-view.js), the system's lines, and what the windows draw,
// decoded from the machine's memories as crates/necro-vm/src/neogeo/lspc does: colours, the frame
// buffer, sprites with their chains, sprite and fix tiles, the fix map (web/panels/neogeo-lspc.js);
// the YM2610's channels and its samples (web/panels/neogeo-sound.js); the latch, the system's
// variables, the clock and the memory card (web/panels/neogeo-system.js). No DOM.

import { heldNames } from "./pad.js";
import { esc, m68kSections, sourceLines, focusLine } from "./m68k-view.js";
import { hex, ymChannelRows } from "./md-view.js";

// ---- the picture ----

/** The frame buffer: every pixel of every line. The picture is WIDTH x HEIGHT of it, from (LEFT, TOP). */
export const PIXELS = 384, LINES = 264, WIDTH = 320, HEIGHT = 224, LEFT = 56, TOP = 24;
/** VRAM's words: the fix map, the sprites' tables; and what the machine has of each. */
const FIXMAP = 0x7000, SCB2 = 0x8000, SCB3 = 0x8200, SCB4 = 0x8400;
export const SPRITES = 381, PALETTES = 256, BACKDROP = 0xFFF;
/** Bytes of a sprite tile and of a fix tile, and of a palette bank. */
export const SPRITE_TILE = 128, FIX_TILE = 32, PALETTE_BANK = 0x2000;

/** A colour's red, green and blue: 5 bits each and the dark bit they share; `shadow` halves them. */
export function rgb(c, shadow = false) {
  const part = (high, low) => {
    const v = Math.floor(((((c >> high) & 15) << 2) | (((c >> low) & 1) << 1) | (~(c >> 15) & 1)) * 255 / 63);
    return shadow ? v >> 1 : v;
  };
  return [part(8, 14), part(4, 13), part(0, 12)];
}

const word = (m, a) => (m[a * 2] << 8) | m[a * 2 + 1];
const LAYERS = ["blank", "backdrop", "sprite", "fix"];

/** Pixel (x, y) of the frame buffer: its colour word, its layer, whether the picture was darkened, and the
 *  sprite's number (or the fix column) it came from. */
export function framePixel(frame, x, y) {
  const o = (y * PIXELS + x) * 4, from = frame[o + 2] | (frame[o + 3] << 8);
  return { colour: frame[o] | (frame[o + 1] << 8), layer: LAYERS[(from >> 12) & 3], shadow: !!(from & 0x800), n: from & 0x1FF };
}

/** The frame buffer's part of `w` x `h` pixels from (left, top) as RGBA; blanked pixels are a dark grey. */
export function frameRgba(frame, left, top, w, h, out) {
  const seen = new Map();
  for (let y = 0, o = 0; y < h; y++) {
    for (let x = 0; x < w; x++, o += 4) {
      const p = ((top + y) * PIXELS + left + x) * 4;
      const key = frame[p] | (frame[p + 1] << 8) | ((frame[p + 3] & 0x38) << 13);
      let c = seen.get(key);
      if (!c) seen.set(key, c = frame[p + 3] & 0x30 ? rgb(key & 0xFFFF, !!(frame[p + 3] & 8)) : [24, 24, 28]);
      out[o] = c[0]; out[o + 1] = c[1]; out[o + 2] = c[2]; out[o + 3] = 255;
    }
  }
}

/** The colours of palette `n` of the bank at `base` (bytes), as [r, g, b]. */
export const paletteOf = (palette, base, n) => Array.from({ length: 16 }, (_, i) => rgb(word(palette, base / 2 + n * 16 + i)));

// ---- sprites ----

const place = (v) => (v >= 0x1E0 ? v - 0x200 : v); // past 480, the wrap shows it at the other edge

/** Sprite `n` as VRAM has it now, given the one before it (`prev`, for a chained one): where it is on the
 *  picture, its width in pixels, its height in tiles, its vertical shrinking (0-255, 255 whole), and the first
 *  sprite of its chain. */
export function spriteOf(vram, n, prev) {
  const s2 = word(vram, SCB2 + n), s3 = word(vram, SCB3 + n), s4 = word(vram, SCB4 + n);
  const w = ((s2 >> 8) & 15) + 1;
  if ((s3 & 0x40) && prev) {
    return { n, chained: true, head: prev.head, rawX: (prev.rawX + prev.w) & 0x1FF, x: place((prev.rawX + prev.w) & 0x1FF), y: prev.y, w, tiles: prev.tiles, shrink: prev.shrink };
  }
  const y = (496 - (s3 >> 7)) & 0x1FF;
  return { n, chained: false, head: n, rawX: s4 >> 7, x: place(s4 >> 7), y: y >= 0x100 ? y - 0x200 : y, w, tiles: s3 & 0x3F, shrink: s2 & 0xFF };
}

/** The lines a sprite covers: 16 a tile; past 32 tiles, all 512. */
export const spriteHeight = (sp) => Math.min(sp.tiles, 32) * 16;

/** The sprites with a height, in order; `all` keeps those that are off the picture. */
export function spriteList(vram, all = true) {
  const out = [];
  let prev = null;
  for (let n = 1; n <= SPRITES; n++) {
    prev = spriteOf(vram, n, prev);
    if (prev.tiles && (all || onPicture(prev))) out.push(prev);
  }
  return out;
}

/** Whether any of a sprite is on the picture. */
export const onPicture = (sp) => sp.x < WIDTH && sp.x + sp.w > 0
  && (sp.y < HEIGHT && sp.y + spriteHeight(sp) > 0 || sp.y + 512 < HEIGHT || sp.y + spriteHeight(sp) > 512);

/** The chains in a list of sprites: { head, count, x, y, w, h } each, a sprite alone being one of 1. */
export function chainsOf(list) {
  const out = [];
  for (const sp of list) {
    const c = out.at(-1);
    if (sp.chained && c?.head === sp.head) {
      c.count++;
      c.w += sp.w;
    } else out.push({ head: sp.head, count: 1, x: sp.x, y: sp.y, w: sp.w, h: spriteHeight(sp) });
  }
  return out;
}

/** Tile `k` (0-31) of sprite `n`: its number (as VRAM has it, before the animation), palette, flips and
 *  automatic animation (0, 4 or 8 tiles). */
export function tileOf(vram, n, k) {
  const at = n * 64 + k * 2, attr = word(vram, at + 1);
  return {
    tile: word(vram, at) | ((attr & 0xF0) << 12), palette: attr >> 8, vflip: !!(attr & 2), hflip: !!(attr & 1),
    animation: attr & 8 ? 8 : attr & 4 ? 4 : 0,
  };
}

/** The tile and the row in it that line `line` of a sprite shows, from the shrink table (as the machine's
 *  tile_row). */
export function tileRow(lo, sp, line) {
  const kept = sp.shrink + 1;
  let [index, lower] = line < 256 ? [line, false] : [511 - line, true];
  if (sp.tiles > 32) {
    index %= kept * 2;
    if (index >= kept) [index, lower] = [kept * 2 - 1 - index, !lower];
  }
  const b = lo[(sp.shrink << 8) | index];
  return lower ? [(b >> 4) ^ 31, (b & 15) ^ 15] : [b >> 4, b & 15];
}

/** What sprite `sp` shows at picture line `y`: tileOf's, with the tile's place `k` and `row`, or null past its
 *  height. */
export function spriteAt(vram, lo, sp, y) {
  const line = (y - sp.y) & 0x1FF;
  if (line >= spriteHeight(sp)) return null;
  const [k, row] = tileRow(lo, sp, line), t = tileOf(vram, sp.n, k);
  return { ...t, k, row: t.vflip ? 15 - row : row };
}

const flips = (t) => (t.hflip ? " H" : "") + (t.vflip ? " V" : "") + (t.animation ? ` animated ${t.animation}` : "");

/** A sprite's row of the table. */
export const spriteLine = (sp, t) => `#${String(sp.n).padEnd(3)} ${sp.chained ? `chained to ${sp.head}`.padEnd(15) : "".padEnd(15)} `
  + `(${sp.x},${sp.y}) ${sp.w} wide, ${sp.tiles > 32 ? "all lines" : `${sp.tiles} tiles`}`
  + `${sp.shrink === 255 ? "" : `, ${sp.shrink + 1}/256 high`} · tile $${hex(t.tile, 5)} palette $${hex(t.palette, 2)}${flips(t)}`;

// ---- tiles ----

/** Colour (0-15) of pixel (x, y) of the 16x16 sprite tile at `at` in `c`. */
export function spriteNibble(c, at, x, y) {
  const o = at + (x < 8 ? 64 : 0) + y * 4, b = x & 7;
  // planes 0, 2, 1, 3 follow each other
  return ((c[o] >> b) & 1) | (((c[o + 2] >> b) & 1) << 1) | (((c[o + 1] >> b) & 1) << 2) | (((c[o + 3] >> b) & 1) << 3);
}

const FIX_COLUMNS = [16, 24, 0, 8];
/** Colour of pixel (x, y) of the 8x8 fix tile at `at` in `s`. */
export const fixNibble = (s, at, x, y) => ((s[at + FIX_COLUMNS[x >> 1] + y] ?? 0) >> (x & 1 ? 4 : 0)) & 15;

/** `count` tiles of `size` x `size` in rows of `row`, in the colours `pal`, as RGBA; `nibble(n, x, y)` gives a
 *  pixel's colour. */
export function tilesRgba(nibble, count, size, row, pal, out) {
  const W = size * row;
  for (let n = 0; n < count; n++) {
    const ox = (n % row) * size, oy = Math.floor(n / row) * size;
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) {
        const c = pal[nibble(n, x, y)], o = ((oy + y) * W + ox + x) * 4;
        out[o] = c[0]; out[o + 1] = c[1]; out[o + 2] = c[2]; out[o + 3] = 255;
      }
    }
  }
}

/** The fix map's word at column `x` (0-39), row `y` (0-31): { at, tile, palette }. */
export function fixCell(vram, x, y) {
  const at = FIXMAP + x * 32 + y, v = word(vram, at);
  return { at, tile: v & 0xFFF, palette: v >> 12 };
}

/** The whole fix map, 320x256, as RGBA; transparent pixels show the backdrop. */
export function fixMapRgba(vram, s, palette, base, out) {
  const pals = Array.from({ length: 16 }, (_, n) => paletteOf(palette, base, n)), back = rgb(word(palette, base / 2 + BACKDROP));
  for (let cx = 0; cx < 40; cx++) {
    for (let cy = 0; cy < 32; cy++) {
      const e = fixCell(vram, cx, cy);
      for (let i = 0; i < 64; i++) {
        const v = fixNibble(s, e.tile * FIX_TILE, i & 7, i >> 3), c = v ? pals[e.palette][v] : back;
        const o = ((cy * 8 + (i >> 3)) * WIDTH + cx * 8 + (i & 7)) * 4;
        out[o] = c[0]; out[o + 1] = c[1]; out[o + 2] = c[2]; out[o + 3] = 255;
      }
    }
  }
}

/** The palette bank shown, in bytes from the palettes' start. */
export const bankBase = (s) => (parseInt(s.latch.bits, 16) & 0x80 ? PALETTE_BANK : 0);

/** The Video window's lines. */
export function lspcLines(s) {
  const v = s.lspc, hits = v.crossing + (v.dropped ? ` (${v.dropped} past the 96 a line has: not drawn)` : "");
  return [
    `raster $${v.raster} (line ${s.scanline}) · pixel ${s.pixel} · palette bank ${bankBase(s) ? 1 : 0}`,
    `VRAM address $${v.addr} (${v.at}) · modulo ${v.modulo} · read buffer $${v.buffer}`
      + (v.waiting ? ` · writing $${v.waiting.value} at $${v.waiting.addr} in its next slot` : ""),
    `mode $${v.mode}: ${v.modetext}`,
    `animation counter ${v.animation}, next in ${v.animationtimer + 1} frames`,
    `timer ${v.timer} pixels left, reload ${v.reload}${v.timerstop ? ", stopped in the vertical borders" : ""}`,
    `sprites crossing the line being listed: ${hits}`,
    `drawn next: ${v.list.length ? v.list.join(" ") : "none"}`,
  ];
}

// ---- the YM2610 ----

const bar = (frac, max = 40) => `<span class="lvl" style="width:${Math.round(Math.max(0, Math.min(1, frac)) * max)}px"></span>`;
const SHAPES = { 8: "\\\\\\\\", 9: "\\___", 10: "\\/\\/", 11: "\\‾‾‾", 12: "////", 13: "/‾‾‾", 14: "/\\/\\", 15: "/___" };
/** The envelope a shape register draws: 0-3 fall once, 4-7 rise once. */
export const shapeText = (n) => SHAPES[n] ?? (n < 4 ? "\\___" : "/___");

const LFO_PERIODS = [108, 77, 71, 67, 62, 44, 8, 5];

/** The LFO, the timers, FM 2's mode and the chip's lines. `rate` is the machine's sample rate. */
export function ymLines(ym, rate) {
  const timer = (name, t, top) => `timer ${name} period ${t.period} · count ${t.counter}/${top} · ${t.load ? "counting" : "stopped"}`
    + ` · flag ${t.enabled ? "enabled" : "disabled"}${t.overflowed ? " · overflowed" : ""}`;
  const hz = rate ? ` (${(rate / (128 * LFO_PERIODS[ym.lfo.rate & 7])).toFixed(2)} Hz)` : "";
  return [
    `LFO ${ym.lfo.on ? "on" : "off"} · rate ${ym.lfo.rate}${hz} · FM 2 ${ym.fm2mode} · ${ym.busy ? "busy" : "ready"} · interrupt ${ym.irq ? "on" : "off"}`,
    timer("A", ym.timers.a, 1024), timer("B", ym.timers.b, 256),
  ];
}

export function ssgRows(ssg) {
  const rows = ssg.tones.map((t, n) => {
    const silent = (!t.envelope && !t.volume) || (!t.tone && !t.noise);
    const sound = [t.tone ? "tone" : "", t.noise ? "noise" : ""].filter(Boolean).join(" and ") || "neither tone nor noise";
    return `<tr class="ssg-tone${silent ? " off" : ""}"><td>SSG ${"ABC"[n]}</td><td>${esc(sound)}</td><td title="period ${t.period}">${esc(t.note || "—")} ${Number(t.hz).toFixed(2)} Hz</td>`
      + `<td>${t.envelope ? "envelope" : `volume ${t.volume}`} ${bar(t.envelope ? ssg.envelopelevel / 31 : t.volume / 15)}</td></tr>`;
  });
  return rows.join("") + `<tr><td>noise</td><td colspan="3">period ${ssg.noise}</td></tr>`
    + `<tr><td>envelope</td><td>${esc(shapeText(ssg.shape))}</td><td>${Number(ssg.envelopehz).toFixed(2)} Hz</td><td>level ${ssg.envelopelevel}</td></tr>`;
}

const samplePlay = (kind, c) => `<button class="neo-sample" data-kind="${kind}" data-start="${c.start}" data-stop="${c.stop}" data-hz="${c.hz ?? ""}"`
  + ` title="Play the V ROM's sample from $${c.start} to $${c.stop} on its own">▶</button>`;
const samplePlace = (c) => {
  const from = parseInt(c.start, 16), to = parseInt(c.stop, 16) + 1, at = parseInt(c.addr, 16);
  return to > from ? (at - from) / (to - from) : 0;
};
const sampleRow = (name, kind, c, volume, more) => `<tr class="adpcm${c.playing ? "" : " off"}"><td>${name}</td><td>${samplePlay(kind, c)}</td>`
  + `<td title="start - stop">$${c.start}-$${c.stop}</td><td title="where it is">$${c.addr} ${bar(samplePlace(c))}</td>`
  + `<td>${c.playing ? "playing" : c.ended ? "ended" : "stopped"}</td><td>volume ${volume}</td><td>${esc(c.pan)}</td><td>${esc(more)}</td></tr>`;

export function adpcmRows(ym) {
  const a = ym.adpcma, b = ym.adpcmb;
  return a.channels.map((c, n) => sampleRow(`A ${n + 1}`, "a", { ...c, hz: a.hz }, `${c.volume}/31`, "")).join("")
    + sampleRow("B", "b", b, `${b.volume}/255`, `${Number(b.hz).toFixed(0)} Hz${b.repeat ? " · repeats" : ""}`);
}

/** The Sound window's body, from the state's `ym`. */
export function soundHtml(ym, rate) {
  return `<pre class="ym-head">${esc(ymLines(ym, rate).join("\n"))}</pre>`
    + `<h3>FM</h3><table class="ym-chs">${ymChannelRows({ channels: ym.fm, dac: { on: false } })}</table>`
    + `<h3>SSG</h3><table>${ssgRows(ym.ssg)}</table>`
    + `<h3>ADPCM <span class="t-dim">A plays at ${Number(ym.adpcma.hz).toFixed(0)} Hz, master volume ${ym.adpcma.master}/63</span></h3><table>${adpcmRows(ym)}</table>`;
}

const STEPS_A = [16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190,
  209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552];
const MOVES_A = [-1, -1, -1, -1, 2, 5, 7, 9], SCALES_B = [57, 57, 57, 57, 77, 102, 128, 153];

/** A sample's bytes as interleaved 16-bit stereo, decoded as the chip does (`kind` "a" or "b"). */
export function decodeSample(kind, bytes) {
  const out = new Int16Array(bytes.length * 4);
  let level = 0, step = kind === "a" ? 0 : 127, o = 0;
  for (const byte of bytes) {
    for (const code of [byte >> 4, byte & 15]) {
      const change = Math.trunc((2 * (code & 7) + 1) * (kind === "a" ? STEPS_A[step] : step) / 8), next = code & 8 ? level - change : level + change;
      if (kind === "a") {
        level = (next << 20) >> 20; // 12 bits, which wrap
        step = Math.max(0, Math.min(48, step + MOVES_A[code & 7]));
      } else {
        level = Math.max(-32768, Math.min(32767, next));
        step = Math.max(127, Math.min(24576, Math.trunc(step * SCALES_B[code & 7] / 64)));
      }
      out[o] = out[o + 1] = kind === "a" ? level * 16 : level;
      o += 2;
    }
  }
  return out;
}

// ---- the system ----

/** The DIP switches of an MVS board, switch 1 first. */
export const DIPS = ["settings mode", "one coin chute", "mahjong panel", "card ID 1", "card ID 2", "linked cabinets", "free play", "freeze"];

/** The system ROM's variables in work RAM: [name, address, bytes, how to show it]. */
const requests = ["start-up", "boot animation", "demo and game", "title (a coin came in)"];
const modes = ["starting or stopping", "title or demo", "in game"];
const pads = (v) => heldNames(v, "neogeo");
const hex2 = (v) => "$" + hex(v, 2);
export const VARIABLES = [
  ["BIOS_SYSTEM_MODE", 0x10FD80, 1, (v) => (v & 0x80 ? "the cartridge runs" : "the system ROM runs")],
  ["BIOS_MVS_FLAG", 0x10FD82, 1, (v) => (v ? "MVS" : "AES")],
  ["BIOS_COUNTRY_CODE", 0x10FD83, 1, (v) => ["Japan", "US", "Europe"][v] ?? ""],
  ["BIOS_USER_REQUEST", 0x10FDAE, 1, (v) => requests[v] ?? ""],
  ["BIOS_USER_MODE", 0x10FDAF, 1, (v) => modes[v] ?? ""],
  ["BIOS_P1CURRENT", 0x10FD96, 1, pads], ["BIOS_P1CHANGE", 0x10FD97, 1, pads], ["BIOS_P1REPEAT", 0x10FD98, 1, pads],
  ["BIOS_P2CURRENT", 0x10FD9C, 1, pads], ["BIOS_P2CHANGE", 0x10FD9D, 1, pads], ["BIOS_P2REPEAT", 0x10FD9E, 1, pads],
  ["BIOS_STATCURNT", 0x10FDAC, 1, (v) => stat(v)], ["BIOS_STATCHANGE", 0x10FDAD, 1, (v) => stat(v)],
  ["BIOS_CREDIT_DEC", 0x10FDB0, 4, () => ""], ["BIOS_START_FLAG", 0x10FDB4, 1, () => ""],
  ["BIOS_MESS_POINT", 0x10FDBE, 4, () => ""], ["BIOS_MESS_BUSY", 0x10FDC2, 1, () => ""],
  ["BIOS_CARD_COMMAND", 0x10FDC4, 1, () => ""], ["BIOS_CARD_MODE", 0x10FDC5, 1, () => ""],
  ["BIOS_CARD_ANSWER", 0x10FDC6, 1, () => ""], ["BIOS_CARD_START", 0x10FDC8, 4, () => ""],
  ["BIOS_CARD_SIZE", 0x10FDCC, 2, () => ""], ["BIOS_CARD_FCB", 0x10FDCE, 2, () => ""], ["BIOS_CARD_SUB", 0x10FDD0, 1, () => ""],
  ["BIOS_YEAR", 0x10FDD2, 7, () => "year, month, day, weekday, hour, minute, second"],
  ["BIOS_COMPULSION_TIMER", 0x10FDDA, 1, () => ""], ["BIOS_DEVMODE", 0x10FE80, 4, () => ""],
  ["BIOS_FRAME_COUNTER", 0x10FE88, 4, () => ""], ["BIOS_TITLE_MODE", 0x10FEC5, 1, () => ""],
];
const stat = (v) => ["Start 1", "Select 1", "Start 2", "Select 2"].filter((_, b) => (v >> b) & 1).join(" ") || "none";

/** The variables' rows, from work RAM (`before`, when given, lights those that changed). */
export function variableRows(ram, before = null) {
  return VARIABLES.map(([name, addr, size, text]) => {
    const at = addr & 0xFFFF, bytes = Array.from(ram.subarray(at, at + size));
    const chg = before && bytes.some((b, i) => b !== before[at + i]);
    return `<tr><td>${name}</td><td class="t-dim">$${hex(addr, 6)}</td><td${chg ? ` class="chg"` : ""}>$${bytes.map((b) => hex(b, 2)).join("")}</td>`
      + `<td>${esc(size === 1 ? text(bytes[0]) : text())}</td></tr>`;
  }).join("");
}

/** The cycles from the last write to REG_DIPSW to the watchdog's reset (timing.rs's WATCHDOG_TICKS). */
const WATCHDOG = 1_622_015;

/** The System window's lines: the latch, the cartridge, the MVS's switches, outputs and clock, the watchdog. */
export function systemLines(s) {
  const o = s.options, io = s.io, c = s.cart;
  const lines = [
    `${o.model.toUpperCase()} · ${o.region} · ${o.system === "ours" ? "necroassembler's system ROM" : "a real system ROM"}`,
    `cartridge ${c.name || "without a name"}: P ${c.p >> 10} KB${c.bank !== null ? ` (bank ${c.bank} of ${c.banks} at $200000)` : ""} · C ${c.c >> 10} KB · S ${c.s >> 10} KB · M ${c.m >> 10} KB · V ${c.v >> 10} KB`,
    `latch ${hex2(parseInt(s.latch.bits, 16))}: ${s.latch.on.join(" ")}`,
    `watchdog resets the machine in ${Math.max(0, WATCHDOG - s.watchdog).toLocaleString()} cycles`,
    `sound command $${s.z80.command}${s.z80.pending ? ", not taken yet" : ""} · reply $${s.z80.reply}`,
  ];
  if (o.model === "mvs") {
    const dips = o.dips ?? 0;
    lines.push(`DIP switches on: ${DIPS.map((d, i) => (dips >> i & 1 ? `${i + 1} ${d}` : "")).filter(Boolean).join(", ") || "none"}`);
    const outs = ["counter 1", "counter 2", "coin 1 refused", "coin 2 refused"].filter((_, b) => (io.coinoutputs >> b) & 1);
    lines.push(`slot ${io.slot + 1} · credit displays ${io.leds[0]} ${io.leds[1]} · marquee ${io.leds[2]} · coins: ${outs.join(", ") || "taken"}`);
  }
  if (s.rtc) lines.push(`clock ${s.rtc.date} ${s.rtc.weekday} ${s.rtc.time} · ${s.rtc.mode} · TP ${s.rtc.pulse}${s.rtc.tp ? " (high)" : ""} · shift register $${s.rtc.shift}`);
  return lines;
}

/** The memory card's line. */
export const cardLine = (c) => (c.inserted ? `in the slot${c.protected ? ", write-protected" : ""} · ${c.unlocked ? "unlocked: writes reach it" : "locked by the latch"}` : "no card in the slot");

/** The input ports of the memory card (crates/necro-vm/src/neogeo/card.rs): in and protected, and its first
 *  byte's. */
export const CARD_PORT = 3, CARD_BYTES = 0x1000, CARD_SIZE = 2048;

/** The inputs that put a card holding `bytes` in the slot: [[port, value]]. */
export const cardInputs = (bytes) => [...Array.from({ length: CARD_SIZE }, (_, i) => [CARD_BYTES + i, bytes[i] ?? 0]), [CARD_PORT, 1]];

const channels = (n, name) => [["", "any"], ...Array.from({ length: n }, (_, i) => [String(i + 1), `${name} ${i + 1}`])];

/** The search's event kinds: [kind, label]. */
export const KINDS = [
  ["", "any event"], ["instr", "instruction (68000 or Z80)"], ["exception", "exception"], ["irq", "interrupt raised"],
  ["iack", "interrupt taken"], ["ack", "interrupt acknowledged"], ["timer", "timer (LSPC or YM2610)"],
  ["fetch", "bus fetch"], ["read", "read (bus, pads, V ROM)"], ["write", "bus write"], ["in", "Z80 port read"], ["out", "Z80 port write"], ["int", "Z80 interrupt"], ["wait", "waiting"],
  ["reg", "video register"], ["vram", "VRAM"], ["toosoon", "VRAM access too soon"], ["palette", "palette write"],
  ["snow", "palette write during the picture"], ["list", "sprites listed"], ["dropped", "sprites dropped"],
  ["command", "sound command"], ["nmi", "Z80 NMI"], ["taken", "command read by the Z80"], ["reply", "Z80 reply"],
  ["ym", "YM2610 write"], ["key", "FM key"], ["start", "sample started"], ["stop", "sample stopped"], ["end", "sample ended"],
  ["bank", "P ROM bank"], ["latch", "system latch"], ["locked", "write to something locked"], ["output", "output"],
  ["clock", "clock chip"], ["card", "memory card"], ["watchdog", "watchdog"], ["buttons", "buttons"],
];

/** The Debug menu's options: what `chosen` says over the AES's defaults, with what the model can't have left
 *  out. */
export function menuOptions(chosen = {}) {
  const o = { model: "aes", region: "us", ...chosen };
  if (o.model !== "mvs") delete o.dips;
  return o;
}

/** The Neo Geo as the debugger's session and windows see it. */
export const NEOGEO = {
  target: "neogeo",
  cpu: "68000",
  spaces: ["cpu", "rom", "ram", "vram", "palette", "z80", "mrom", "srom", "crom", "vrom", "lo", "backup", "card", "frame"],
  labels: {
    cpu: "68000 (as it sees memory)", rom: "P ROM (by offset)", ram: "work RAM", vram: "VRAM (two bytes a word)", palette: "palettes (both banks)",
    z80: "Z80 (as it sees memory)", mrom: "M ROM (sound program)", srom: "S ROM (fix tiles)", crom: "C ROM (sprite tiles)", vrom: "V ROM (samples)",
    lo: "shrink table", backup: "backup RAM (MVS)", card: "memory card", frame: "frame buffer",
  },
  spaceAddress: (space) => (space === "cpu" ? "00100000" : "00000000"),
  kinds: KINDS,
  /** Always on: an access nothing answers, a VRAM access sooner than the chip allows, a watchdog reset. */
  alwaysBreak: ["unmapped", "vramfast", "watchdog"],
  /** A frame a chunk while running. */
  runChunk: 202_752,
  /** The Z80 window's "break on" menu. */
  breakMenu: [
    { id: "nmi", label: "NMI", title: "The Z80 takes the NMI of a sound command" },
    { id: "soundcmd", label: "command", title: "The 68000 writes a sound command" },
    { id: "reply", label: "reply", title: "The Z80 writes its reply" },
    { id: "z80bank", label: "bank", title: "The Z80 chooses a bank of the M ROM" },
  ],
  z80View: {
    kind: "neogeo-z80", modes: ["neogeo"], path: "z80", space: "z80",
    head: (z) => [
      ["banks", z.banks.map((b) => `$${b.start}: $${hex(b.offset, 5)} (${b.bank})`).join(" · ") + ` of the ${z.rom}'s M ROM`],
      ["68000", `command $${z.command}${z.pending ? ", not taken yet" : ""} · reply $${z.reply} · NMI ${z.nmi ? "enabled" : "disabled"}`],
    ],
  },
  /** The Video window's "break on" menu. */
  videoBreakMenu: [
    { id: "spriteoverflow", label: "sprites dropped", title: "More than 96 sprites cross a line" },
    { id: "timer", label: "timer", title: "The timer reaches zero" },
    { id: "irq", label: "interrupt", title: "The 68000 takes an interrupt", args: [["1", "vertical blank"], ["2", "timer"]] },
    {
      id: "lspcreg", label: "register", title: "A video register is written",
      args: [["00", "address"], ["02", "data"], ["04", "modulo"], ["06", "mode"], ["08", "timer high"], ["0A", "timer low"], ["0C", "IRQ acknowledge"], ["0E", "timer stop"]],
    },
  ],
  /** The Sound window's. */
  soundBreakMenu: [
    { id: "fmkey", label: "FM key on", title: "An FM channel is keyed on", args: channels(4, "FM") },
    { id: "adpcma", label: "ADPCM-A", title: "An ADPCM-A channel starts", args: channels(6, "A") },
    { id: "adpcmb", label: "ADPCM-B", title: "ADPCM-B starts" },
    { id: "sampleend", label: "sample end", title: "A sample reaches its end", args: [...channels(6, "A"), ["7", "B"]] },
  ],
  /** The System window's. */
  systemBreakMenu: [
    { id: "bank", label: "P ROM bank", title: "The cartridge's bank at $200000 is chosen" },
    { id: "bios", label: "system call", title: "The program calls the system ROM", args: ["SYSTEM_IO", "SYSTEM_INT1", "SYSTEM_RETURN", "CARD", "CARD_ERROR", "READ_CALENDAR", "MESS_OUT", "FIX_CLEAR", "LSP_1ST"].map((n) => [n, n]) },
  ],
  /** Real ROMs, used instead of necroassembler's own when "real ROMs" is on. The system ROM is the model's. */
  romFiles: {
    system_aes: "roms/neogeo/aes.rom", system_mvs: "roms/neogeo/mvs.rom",
    sm1: "roms/neogeo/sound.rom", sfix: "roms/neogeo/fix.rom", lo: "roms/neogeo/shrink.rom",
  },
  /** `{ model, region, dips, roms, useRoms }` as Debugger.load takes them. */
  options({ roms, useRoms, ...chosen } = {}) {
    const o = Object.fromEntries(["model", "region", "dips"].filter((k) => chosen[k] !== undefined).map((k) => [k, chosen[k]]));
    if (!roms || !useRoms) return menuOptions(o);
    const { system_aes, system_mvs, ...rest } = roms;
    const system = o.model === "mvs" ? system_mvs : system_aes;
    return { ...menuOptions(o), roms: system ? { ...rest, system } : rest };
  },
  startMessage: () => "",
  /** web/pad.js's table: the MVS's has the cabinet's coins and buttons. */
  padKind: (s) => (s?.options?.model === "mvs" ? "neogeomvs" : "neogeo"),
  switchesOf: (s) => s.io.cabinet,
  cpuSections(s, p) {
    const i = s.irq, waiting = ["reset", "timer", "vertical blank"].filter((_, b) => (i.pending >> b) & 1);
    const system = [
      `IPL ${i.ipl} · waiting to be acknowledged: ${waiting.join(", ") || "none"}`,
      `pad 1: ${pads(s.pad.pads[0])} · pad 2: ${pads(s.pad.pads[1])}`,
      `${s.options.model.toUpperCase()} · ${s.options.region} · audio ${s.audiorate} Hz`,
      `frame ${s.frame} · line ${s.scanline} (raster $${s.lspc.raster}) · pixel ${s.pixel}`,
    ];
    return [...m68kSections(s.cpu, p?.cpu), { title: "System", html: `<pre class="dbg-pre">${esc(system.join("\n"))}</pre>` }];
  },
  sourceLines,
  focusLine,
  position: (s) => `frame ${s.frame} · line ${s.scanline}`,
  hereSkip: ["68k", "bus"],
  stopWindow: (stop) => (/^(the )?Z80 |to the Z80$/.test(stop.text) ? "neogeo-z80" : /^(FM \d|ADPCM-|YM2610 )/.test(stop.text) ? "neogeo-sound"
    : /^(VRAM|video register|\d+ sprites|the timer)/.test(stop.text) ? "neogeo-lspc" : /^(REG_|P ROM bank|system call|the watchdog)/.test(stop.text) ? "neogeo-system" : null),
};
