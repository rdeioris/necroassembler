// The Master System and the Game Gear as the debugger describes them (SMS, below; web/debugger.js
// keeps what every machine shares): the Z80's instruction with its line tinted in the editor, its
// registers and the system (the mapper, ports $3E and $3F, the pads), the decoding of the VDP's
// memories (CRAM's colours, the frame buffer with its borders, mode 4's tiles, name table and
// sprites, the TMS9918 modes' tables), and the PSG's and the YM2413's state. The VDP's window,
// which draws them, is web/panels/sms-vdp.js; the Z80's is web/panels/z80.js (SMS.z80View); the
// Sound window is web/panels/sms-sound.js. The machine's options (model, video, region, FM) come
// from the Debug menu (web/app.js), each one not given taken from the ROM's header by the machine.

import { heldNames, smsPadKind } from "./pad.js";

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
export const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");

/** The search's event kinds: [kind, label]. "lost" is a VDP access the slots lost (`VDP` and
 *  `slots`); "key" a YM2413 key on or off. */
export const KINDS = [
  ["", "any event"], ["instr", "instruction"], ["int", "interrupt (raised or taken)"], ["nmi", "NMI (Pause)"],
  ["fetch", "opcode fetch"], ["read", "read (memory or pad)"], ["write", "memory write"], ["in", "port read"], ["out", "port write"],
  ["frame", "frame interrupt"], ["line", "line interrupt"], ["reg", "VDP register"], ["ctrl", "VDP control byte"],
  ["data", "VDP data"], ["status", "VDP status read"], ["lost", "VDP access lost"], ["cpu", "CPU slot"],
  ["refresh", "refresh slot"], ["sprites", "sprite slots"], ["background", "background slots"], ["active", "active line"],
  ["border", "border"], ["blank", "blanking"], ["sync", "sync"], ["mapper", "mapper register"], ["psg", "PSG write"],
  ["fm", "YM2413 write"], ["key", "YM2413 key on or off"], ["rhythm", "rhythm hit"], ["soon", "YM2413 write too soon"],
  ["buttons", "pad buttons"], ["ioctl", "port $3F"],
];

// ---- the frame buffer ----

/** The frame buffer's size: 342 pixels a line, 313 lines (a PAL frame's), 2 bytes a pixel. */
export const FB_WIDTH = 342, FB_LINES = 313;
/** The first active pixel's column; the left border is the 13 before it, the right border 15 after. */
export const FB_ACTIVE_X = 13;
export const LEFT_BORDER = 13, RIGHT_BORDER = 15;
/** The vertical layout (crates/necro-vm/src/sms/timing.rs, from msvdp.txt) for 192, 224 and 240
 *  lines: the active display, the bottom border, the bottom blanking, the sync, the top blanking,
 *  the top border, in lines. */
const LAYOUT = {
  ntsc: { 192: [192, 24, 3, 3, 13, 27], 224: [224, 8, 3, 3, 13, 11], 240: [240, 0, 3, 3, 13, 3] },
  pal: { 192: [192, 48, 3, 3, 13, 54], 224: [224, 32, 3, 3, 13, 38], 240: [240, 24, 3, 3, 13, 30] },
};
/** The Game Gear's LCD: the active display's pixels 48-207 of lines 24-167. */
export const GG_WINDOW = { x: 48, y: 24, w: 160, h: 144 };

/** The picture's geometry for a video standard and active height: `borders` the active display
 *  with its borders (the top border's lines above it, though the frame buffer keeps them at its
 *  end), or not: { width, height, x0 (the frame buffer column of the picture's left), rowOf(y)
 *  (the frame buffer row of the picture's row y), yOf(line) (the picture row of a line, or -1),
 *  ax, ay (where the active display starts in the picture) }. */
export function geometry(video, height, borders) {
  const [act, bottom, , , , top] = (LAYOUT[video] ?? LAYOUT.ntsc)[height] ?? LAYOUT.ntsc[192];
  const lines = video === "pal" ? 313 : 262;
  if (!borders) {
    return { width: 256, height: act, x0: FB_ACTIVE_X, ax: 0, ay: 0, rowOf: (y) => y, yOf: (l) => (l >= 0 && l < act ? l : -1) };
  }
  const h = top + act + bottom;
  return {
    width: LEFT_BORDER + 256 + RIGHT_BORDER, height: h, x0: 0, ax: LEFT_BORDER, ay: top,
    rowOf: (y) => (y < top ? lines - top + y : y - top),
    yOf: (l) => (l >= lines - top ? l - (lines - top) : l < act + bottom ? l + top : -1),
  };
}

/** A frame buffer word (little-endian at byte `a`). */
export const fbWord = (fb, a) => fb[a] | (fb[a + 1] << 8);

/** The frame buffer's words (bits 11-0 BBBBGGGGRRRR) as RGBA for the picture `geo` describes. */
export function frameRgba(fb, geo, out = new Uint8ClampedArray(geo.width * geo.height * 4)) {
  for (let y = 0; y < geo.height; y++) {
    const row = geo.rowOf(y) * FB_WIDTH + geo.x0;
    for (let x = 0; x < geo.width; x++) {
      const w = fbWord(fb, (row + x) * 2), o = (y * geo.width + x) * 4;
      out[o] = (w & 15) * 17; out[o + 1] = ((w >> 4) & 15) * 17; out[o + 2] = ((w >> 8) & 15) * 17; out[o + 3] = 255;
    }
  }
  return out;
}

const KIND = ["blank", "border", "active", "?"], FROM = ["backdrop", "background", "sprite", "?"];
/** What a frame buffer word says of its pixel: its colour, what the beam was in and where an
 *  active pixel's colour came from. */
export const fbText = (w) => `RGB ${hex(w & 0xFFF, 3)} · ${KIND[(w >> 12) & 3]}${(w >> 12 & 3) === 2 ? ` · ${FROM[(w >> 14) & 3]}` : ""}`;

// ---- CRAM ----

/** CRAM's 32 colours as [r, g, b] each, flat: a byte `00BBGGRR` each on the Master System, a
 *  little-endian word `----BBBBGGGGRRRR` each on the Game Gear. */
export function cramTable(cram, gg) {
  const t = new Uint8Array(32 * 3);
  for (let i = 0; i < 32; i++) {
    const [r, g, b] = gg ? [cram[i * 2] & 15, cram[i * 2] >> 4, cram[i * 2 + 1] & 15].map((v) => v * 17)
      : [cram[i] & 3, (cram[i] >> 2) & 3, (cram[i] >> 4) & 3].map((v) => v * 85);
    t.set([r, g, b], i * 3);
  }
  return t;
}

/** CRAM entry `i`'s value as the machine holds it, as text. */
export const cramText = (cram, gg, i) => (gg
  ? `${hex(cram[i * 2] | (cram[i * 2 + 1] << 8), 4)} · R${cram[i * 2] & 15} G${cram[i * 2] >> 4} B${cram[i * 2 + 1] & 15}`
  : `${hex(cram[i], 2)} · R${cram[i] & 3} G${(cram[i] >> 2) & 3} B${(cram[i] >> 4) & 3}`);

/** The TMS9918 modes' fixed palette on the Master Systems (sms/vdp/legacy.rs, SMS Power's Palette
 *  page), as Master System colours `00BBGGRR`. */
export const TMS_PALETTE = [0x00, 0x00, 0x08, 0x0C, 0x10, 0x30, 0x01, 0x3C, 0x02, 0x03, 0x05, 0x0F, 0x04, 0x33, 0x15, 0x3F];

/** The TMS9918 modes' 16 colours as [r, g, b] flat: the fixed palette, or the Game Gear's CRAM
 *  colours 16-31. */
export function tmsTable(cram, gg) {
  if (gg) return cramTable(cram, true).slice(16 * 3);
  const t = new Uint8Array(16 * 3);
  TMS_PALETTE.forEach((c, i) => t.set([(c & 3) * 85, ((c >> 2) & 3) * 85, ((c >> 4) & 3) * 85], i * 3));
  return t;
}

// ---- mode 4 ----

/** Pixel (px, py) of mode 4 pattern `n` (32 bytes: four bitplanes a row): its colour 0-15. */
export function tilePixel(vram, n, px, py) {
  const a = ((n & 0x1FF) * 32 + py * 4) & 0x3FFF, s = 7 - px;
  return ((vram[a] >> s) & 1) | (((vram[a + 1] >> s) & 1) << 1) | (((vram[a + 2] >> s) & 1) << 2) | (((vram[a + 3] >> s) & 1) << 3);
}

/** 8x8 pixels of pattern `n`, as colours 0-15 (row by row). */
export function tilePixels(vram, n) {
  const out = new Uint8Array(64);
  for (let i = 0; i < 64; i++) out[i] = tilePixel(vram, n, i & 7, i >> 3);
  return out;
}

/** A name table word `---pcvhnnnnnnnnn` decoded. */
export const nameEntry = (w) => ({ tile: w & 0x1FF, hflip: !!(w & 0x200), vflip: !!(w & 0x400), pal: (w >> 11) & 1, pri: !!(w & 0x1000) });

/** Where mode 4's registers (numbers) put things, for `height` active lines: the name table (and
 *  its rows: 28 in 192 lines, 32 in 224 and 240), the sprite table and patterns, the scroll, the
 *  backdrop's CRAM entry, the sprites' size. The 315-5124's mask of the name table's row bit 4 by
 *  register 2 bit 0 is not drawn here (the Display tab shows the machine's picture). */
export function layout(r, height = 192) {
  const tall = height !== 192;
  return {
    names: tall ? ((r[2] & 0x0C) << 10) | 0x700 : (r[2] & 0x0E) << 10, rows: tall ? 32 : 28,
    sprites: (r[5] & 0x7E) << 7, spritePatterns: r[6] & 4 ? 256 : 0,
    hscroll: r[8], vscroll: r[9], backdrop: 16 | (r[7] & 15),
    tall16: !!(r[1] & 2), zoom: !!(r[1] & 1), shift8: !!(r[0] & 8), lockTop: !!(r[0] & 0x40), lockRight: !!(r[0] & 0x80),
    leftBlank: !!(r[0] & 0x20), display: !!(r[1] & 0x40),
  };
}

/** A name table's word for cell (cx, cy). */
export const cellWord = (vram, base, cx, cy) => {
  const a = (base + (cy * 32 + cx) * 2) & 0x3FFF;
  return vram[a] | (vram[(a + 1) & 0x3FFF] << 8);
};

/** The name table as CRAM indexes (palette * 16 + colour), 256 pixels wide, `rows` cells high,
 *  without scrolling: what the Name table tab shows. */
export function namePixels(vram, base, rows, out) {
  const width = 256, height = rows * 8;
  const pixels = out?.length === width * height ? out : new Uint8Array(width * height);
  for (let cy = 0; cy < rows; cy++) {
    for (let cx = 0; cx < 32; cx++) {
      const e = nameEntry(cellWord(vram, base, cx, cy));
      for (let py = 0; py < 8; py++) {
        for (let px = 0; px < 8; px++) {
          const c = tilePixel(vram, e.tile, e.hflip ? 7 - px : px, e.vflip ? 7 - py : py);
          pixels[(cy * 8 + py) * width + cx * 8 + px] = e.pal * 16 + c;
        }
      }
    }
  }
  return { width, height, pixels };
}

/** The scroll window over the name table: the visible 256 x `height` lines start at
 *  (x, y) of the table, wrapping at its edges (`h` its height in pixels: 224 in 192 lines, 256
 *  otherwise): [[x, y, w, h]] rectangles, one to four. */
export function scrollWindow(L, height) {
  const H = height === 192 ? 224 : 256;
  const x = (256 - L.hscroll) & 255, y = L.vscroll % H;
  const xs = x ? [[x, 256 - x], [0, x]] : [[0, 256]];
  const ys = y + height > H ? [[y, H - y], [0, y + height - H]] : [[y, height]];
  return xs.flatMap(([ax, aw]) => ys.map(([ay, ah]) => [ax, ay, aw, ah]));
}

/** Mode 4's sprite table in table order, up to a Y of $D0 in 192 lines: [{ n, x, y, w, h, tile }]
 *  with x and y on the screen (Y + 1; X less 8 with register 0 bit 3), w and h in pixels (zoom
 *  doubling both). */
export function spriteList(vram, L, height = 192) {
  const list = [];
  const h = (L.tall16 ? 16 : 8) * (L.zoom ? 2 : 1), w = 8 * (L.zoom ? 2 : 1);
  for (let n = 0; n < 64; n++) {
    const y = vram[(L.sprites + n) & 0x3FFF];
    if (height === 192 && y === 0xD0) break;
    const x = vram[(L.sprites + 0x80 + n * 2) & 0x3FFF];
    let tile = vram[(L.sprites + 0x81 + n * 2) & 0x3FFF] + L.spritePatterns;
    if (L.tall16) tile &= ~1;
    list.push({ n, x: x - (L.shift8 ? 8 : 0), y: (y + 1) & 0xFF, w, h, tile });
  }
  return list;
}

/** Whether sprite `sp` is on line `line` (the Y wraps: a sprite from Y $F0 shows at the top). */
export const onLine = (sp, line) => ((line - sp.y) & 0xFF) < sp.h;

/** The sprites on line `line`: the first eight in table order (what the VDP draws there). */
export const lineSprites = (sprites, line) => sprites.filter((sp) => onLine(sp, line)).slice(0, 8);

/** What mode 4 draws at active pixel (x, y), from the registers as they are now (a line's scroll
 *  latched earlier may differ): { layer, tile, pal, pri, colour } with `layer` "sprite N",
 *  "background" or "backdrop". */
export function pixelSource(vram, L, sprites, x, y, height = 192) {
  const backdrop = { layer: "backdrop", tile: null, pal: 1, pri: false, colour: L.backdrop & 15 };
  if (!L.display) return { ...backdrop, layer: "backdrop (display off)" };
  if (L.leftBlank && x < 8) return { ...backdrop, layer: "backdrop (left column blanked)" };
  const H = height === 192 ? 224 : 256;
  const hs = L.lockTop && y < 16 ? 0 : L.hscroll, vs = L.lockRight && x >= 192 ? 0 : L.vscroll;
  let bg = backdrop;
  if (x >= (hs & 7)) {
    const tx = (x - hs) & 255, ty = (y + vs) % H;
    const e = nameEntry(cellWord(vram, L.names, tx >> 3, ty >> 3));
    const c = tilePixel(vram, e.tile, e.hflip ? 7 - (tx & 7) : tx & 7, e.vflip ? 7 - (ty & 7) : ty & 7);
    bg = { layer: "background", tile: e.tile, pal: e.pal, pri: e.pri, colour: c };
  }
  for (const sp of lineSprites(sprites, y)) {
    const sx = x - sp.x;
    if (sx < 0 || sx >= sp.w) continue;
    const zx = L.zoom ? sx >> 1 : sx, zy = (L.zoom ? ((y - sp.y) & 0xFF) >> 1 : (y - sp.y) & 0xFF);
    const c = tilePixel(vram, sp.tile + (zy >> 3), zx, zy & 7);
    if (!c) continue;
    if (bg.pri && bg.colour) break;
    return { layer: `sprite ${sp.n}`, tile: sp.tile + (zy >> 3), pal: 1, pri: false, colour: c };
  }
  return bg;
}

// ---- the TMS9918 modes ----

/** The TMS9918 modes' tables (sms/vdp/legacy.rs): the name, pattern and colour tables, the sprite
 *  table and patterns, from the registers (numbers). */
export function legacyLayout(r) {
  return {
    names: (r[2] & 0x0F) << 10, patterns: (r[4] & 7) << 11, colours: r[3] << 6,
    sprites: (r[5] & 0x7F) << 7, spritePatterns: (r[6] & 7) << 11, fg: r[7] >> 4, bg: r[7] & 15,
  };
}

/** The screen a TMS9918 mode draws from its tables, sprites aside, as colours 0-15 (0 the
 *  backdrop's): `mode` the state's vdp.mode. 256 x 192 (Text: 40 columns of 6 pixels from x 8). */
export function legacyPixels(vram, r, mode) {
  const T = legacyLayout(r), out = new Uint8Array(256 * 192), at = (a) => vram[a & 0x3FFF];
  const thirds = /Graphic II|2\+3|1\+2/.test(mode);
  for (let y = 0; y < 192; y++) {
    const row = y >> 3, py = y & 7, third = thirds ? (y >> 6) << 8 : 0;
    if (/^Text|invalid text/.test(mode)) {
      for (let k = 0; k < 40; k++) {
        const name = at(T.names + row * 40 + k), bits = at(T.patterns + ((third + name) & (thirds ? ((r[4] & 3) << 8) | 0xFF : 0xFF)) * 8 + py);
        for (let i = 0; i < 6; i++) out[y * 256 + 8 + k * 6 + i] = (bits >> (7 - i)) & 1 ? T.fg : T.bg;
      }
      continue;
    }
    for (let cx = 0; cx < 32; cx++) {
      const name = at(T.names + row * 32 + cx);
      if (/Multicolor/.test(mode)) {
        const b = at(T.patterns + name * 8 + ((row & 3) * 2 + (py >> 2)));
        for (let i = 0; i < 8; i++) out[y * 256 + cx * 8 + i] = i < 4 ? b >> 4 : b & 15;
        continue;
      }
      let bits, col;
      if (thirds) {
        const index = (third + name) & (((r[4] & 3) << 8) | 0xFF);
        bits = at((T.patterns & 0x2000) + index * 8 + py);
        col = at((T.colours & 0x2000) + ((third + name) & ((r[3] & 0x7F) << 3 | 7)) * 8 + py);
      } else {
        bits = at(T.patterns + name * 8 + py);
        col = at(T.colours + (name >> 3));
      }
      for (let i = 0; i < 8; i++) out[y * 256 + cx * 8 + i] = (bits >> (7 - i)) & 1 ? col >> 4 : col & 15;
    }
  }
  return out;
}

/** Colour indexes as RGBA through `pal` ([r, g, b] flat); colour 0 of a palette shows `zero` (an
 *  index: the TMS9918 modes' transparent colour, the backdrop) when it is not null. */
export function indexRgba(pixels, pal, out, zero = null) {
  for (let i = 0; i < pixels.length; i++) {
    const c = (zero !== null && !(pixels[i] & 15) ? zero : pixels[i]) * 3, o = i * 4;
    out[o] = pal[c]; out[o + 1] = pal[c + 1]; out[o + 2] = pal[c + 2]; out[o + 3] = 255;
  }
}

// ---- the VDP's text ----

const on = (v) => (v ? "on" : "off");

/** The VDP window's text lines from the state's `vdp`: the mode and the picture's settings, the
 *  latch, the counters, the line counter, the slot in progress and a waiting access, then the
 *  machine's decoding of each register. */
export function vdpLines(vdp) {
  const r = vdp.regs.map((h) => parseInt(h, 16));
  const lines = [
    `${vdp.mode} · ${vdp.height} lines · display ${on(r[1] & 0x40)} · frame int ${on(r[1] & 0x20)} · line int ${on(r[0] & 0x10)} every ${r[10] + 1} lines`,
    `latch: ${vdp.latch ? "first byte written, waiting for the second" : "clear"} · address ${vdp.addr} · code ${vdp.code} `
      + `(${["VRAM read", "VRAM write", "register write", "CRAM write"][vdp.code & 3]}) · read buffer ${vdp.buffer}`
      + (vdp.cramlatch !== undefined ? ` · CRAM latch ${vdp.cramlatch}` : ""),
    `status ${vdp.status}${vdp.statustext ? `: ${vdp.statustext}` : ""} · pending: ${[vdp.framepending && "frame int", vdp.linepending && "line int"].filter(Boolean).join(", ") || "none"} · INT ${vdp.int ? "asserted" : "clear"}`,
    `V counter ${vdp.vcounter} · H counter ${vdp.hcounter}${vdp.hlatch ? ` (latched ${vdp.hlatch})` : ""} · line counter ${vdp.linecounter}`,
    `line ${vdp.line} (${vdp.linekind}) · pixel ${vdp.pixel} · slot ${vdp.slot?.n ?? "-"}: ${vdp.slot?.text ?? "-"}`,
    vdp.pending ? `waiting for a slot: ${typeof vdp.pending === "string" ? vdp.pending : JSON.stringify(vdp.pending)}` : "no access waiting",
  ];
  if (vdp.decoded?.length) lines.push("", ...vdp.decoded);
  return lines;
}

/** Whether the state's mode is a TMS9918 one (not mode 4). */
export const isLegacy = (mode) => mode !== "mode 4";

// ---- the Sound window (web/panels/sms-sound.js): the PSG and the YM2413 ----

const bar = (frac, max = 40) => `<span class="lvl" style="width:${Math.round(Math.max(0, Math.min(1, frac)) * max)}px"></span>`;
const PSG_OFF = 15, FM_MAX = 127;

/** The pan of a PSG channel on the Game Gear: L, R, both or neither. */
const pan = (c) => (c.left && c.right ? "L+R" : c.left ? "L" : c.right ? "R" : "off");

/** The PSG's rows: three tones (period, Hz, volume bar) and the noise; on the Game Gear each
 *  channel's pan (its stereo register). A volume of 15 is off, and a channel panned nowhere
 *  silent: dimmed. */
export function psgRows(psg, gg) {
  const vol = (v) => `${bar((PSG_OFF - v) / PSG_OFF)} ${v === PSG_OFF ? "off" : v ? `-${v * 2} dB` : "0 dB"}`;
  const silent = (c) => c.volume >= PSG_OFF || (gg && !c.left && !c.right);
  const panCell = (c) => (gg ? `<td title="the Game Gear's stereo register">${pan(c)}</td>` : "");
  const tones = psg.tones.map((t, n) => `<tr class="psg-tone${silent(t) ? " off" : ""}"><td>tone ${n}</td>`
    + `<td>period ${t.period}</td><td>${t.period <= 1 ? "— held high" : `${Number(t.hz).toFixed(2)} Hz`}</td><td>${vol(t.volume)}</td>${panCell(t)}</tr>`);
  const z = psg.noise;
  const rate = /^\d+$/.test(z.rate) ? `period ${z.rate}` : `rate of ${z.rate}`;
  return tones.join("") + `<tr class="psg-noise${silent(z) ? " off" : ""}"><td>noise</td><td>${esc(z.mode)}</td>`
    + `<td>${esc(rate)}</td><td>${vol(z.volume)}</td>${panCell(z)}</tr>`;
}

/** Whether a YM2413 operator makes no sound: attenuated all the way. */
export const opSilent = (o) => o.attenuation >= FM_MAX;
/** Whether a channel makes no sound: its carrier (the second operator) silent. */
export const fmSilent = (ch) => opSilent(ch.operators[1]) && (!ch.rhythm || opSilent(ch.operators[0]));

/** The YM2413's nine channels (or six and the rhythm section's three) as rows: the instrument,
 *  note and Hz, volume, key and sustain, and each operator's envelope phase and level. */
export function fmRows(fm) {
  const rhythmOn = fm.rhythm?.on;
  return fm.channels.map((ch, n) => {
    const ops = ch.operators.map((o, k) => {
      const title = `${k ? "carrier" : "modulator"}: ${o.phase}, envelope ${o.level}, attenuation ${o.attenuation}, phase ${o.position}`;
      return `<td class="ym-op${opSilent(o) ? " off" : ""}" title="${esc(title)}">${esc(o.phase.padEnd(7))}${bar((FM_MAX - o.attenuation) / FM_MAX, 32)}</td>`;
    });
    const name = rhythmOn && n >= 6 ? `${esc(ch.name)}` : `${ch.instrument} ${esc(ch.name)}`;
    return `<tr class="fm-ch${fmSilent(ch) ? " off" : ""}" data-ch="${n + 1}"><td>ch${n + 1}${rhythmOn && n >= 6 ? " (rhythm)" : ""}</td>`
      + `<td>${name}</td><td title="block ${ch.block}, F-number ${ch.fnum}">${esc(ch.note.name || "—")} ${Number(ch.note.hz).toFixed(2)} Hz</td>`
      + `<td title="volume (attenuation, 3 dB steps)">vol ${ch.volume}</td><td>${ch.key ? "key on" : "key off"}${ch.sustain ? " · sustain" : ""}</td>${ops.join("")}</tr>`;
  }).join("");
}

/** The user instrument (instrument 0, registers 0-7) decoded: each operator's settings. */
export function userRows(user) {
  return user.map((o, k) => `<tr><td>${k ? "carrier" : "modulator"}</td><td>MUL ${o.mul}${o.am ? " AM" : ""}${o.vib ? " VIB" : ""}`
    + `${o.sustained ? " EG sustained" : ""}${o.ksr ? " KSR" : ""}</td><td>KSL ${o.ksl}${k ? "" : ` · TL ${o.tl} · FB ${o.fb}`}</td>`
    + `<td>${o.halfsine ? "half sine" : "sine"}</td><td>AR ${o.ar} DR ${o.dr} SL ${o.sl} RR ${o.rr}</td></tr>`).join("");
}

/** The Sound window's body from the state's `sound`: the audio control register, the PSG and,
 *  with the FM unit, the YM2413. */
export function soundHtml(sound, gg) {
  const head = `$F2 = ${sound.control?.value ?? "—"}: ${sound.control?.text ?? ""}`;
  let html = `<pre class="ym-head">${esc(head)}</pre><h3>PSG</h3><table class="psg">${psgRows(sound.psg, gg)}</table>`;
  const fm = sound.fm;
  if (fm) {
    const rhythm = fm.rhythm?.on ? `rhythm on: ${fm.rhythm.keys.join(" ") || "nothing keyed"}` : "rhythm off: nine melodic channels";
    html += `<h3>YM2413</h3><pre class="ym-head">${esc(`${fm.on ? "heard" : "muted by $F2"} · address ${fm.addr} · ${rhythm}`)}</pre>`
      + `<table class="ym-chs">${fmRows(fm)}</table><h3>User instrument</h3><table class="ym-user">${userRows(fm.user)}</table>`;
  } else html += `<p class="t-dim">no FM sound unit</p>`;
  return html;
}

// ---- the description ----

const main = (x) => (x?.file === "main.s" ? x.line : undefined);
const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;
const Z80_REGS = [["af", "af"], ["bc", "bc"], ["de", "de"], ["hl", "hl"], ["af'", "af2"], ["bc'", "bc2"], ["de'", "de2"],
  ["hl'", "hl2"], ["ix", "ix"], ["iy", "iy"], ["sp", "sp"], ["pc", "pc"], ["i", "i"], ["r", "r"], ["memptr", "memptr"]];

/** Where the Z80's code comes from, as the state says it: "ROM bank 3", "RAM", "cartridge RAM". */
export const sourceText = (c) => (c?.source === "ROM" && c.bank !== null && c.bank !== undefined ? `ROM bank ${c.bank}` : c?.source ?? "—");

/** The mapper's state as one line. */
export function mapperLine(m) {
  if (!m) return "";
  const slots = m.slots.map((b, i) => `slot ${i} bank ${b}`).join(" · ");
  return `${m.present ? "Sega mapper" : "no mapper (32 KB)"} · ${m.banks} banks · ${slots}`
    + (m.slot2ram !== null ? ` · cartridge RAM ${m.slot2ram} at $8000` : "") + (m.c000ram ? " · cartridge RAM at $C000" : "");
}

/** The Master System as the debugger's session and windows see it. No DOM. */
export const SMS = {
  target: "sms",
  cpu: "Z80",
  spaces: ["cpu", "rom", "ram", "cartram", "vram", "cram", "frame"],
  labels: { cpu: "Z80 (as it sees memory now)", rom: "ROM (by offset)", ram: "RAM", cartram: "cartridge RAM", vram: "VRAM", cram: "CRAM", frame: "frame buffer" },
  spaceAddress: (space) => (space === "cpu" ? "0000C000" : "00000000"),
  kinds: KINDS,
  /** Always on: an access nothing answers, and a VDP access the slots lost. */
  alwaysBreak: ["unmapped", "vdplost"],
  /** The Z80 window's "break on" menu (as md-view.js's MD.breakMenu); its lines add `pc:XXXX` and
   *  Step Z80 a one-shot `step`. */
  breakMenu: [
    { id: "int", label: "interrupt", title: "The Z80 takes an interrupt" },
    { id: "nmi", label: "NMI", title: "The Z80 takes the NMI (Pause)" },
    { id: "mapper", label: "mapper", title: "A mapper register is written", args: [["", "any"], ["0", "slot 0"], ["1", "slot 1"], ["2", "slot 2"], ["ctl", "control"]] },
  ],
  /** The VDP window's "break on" menu. */
  vdpBreakMenu: [
    { id: "vdpint", label: "VDP interrupt", title: "The VDP raises its frame or line interrupt", args: [["frame", "frame"], ["line", "line"]] },
    { id: "vdpreg", label: "register", title: "A VDP register is written", args: Array.from({ length: 11 }, (_, n) => [hex(n, 2), "reg " + n]) },
  ],
  /** The Sound window's "break on" menu. */
  soundBreakMenu: [
    {
      id: "fmkey", label: "key on", title: "The YM2413 keys a channel or a rhythm sound on",
      args: [["", "any"], ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => [String(n), "ch" + n]), ...["BD", "SD", "TOM", "TCY", "HH"].map((k) => [k, k])],
    },
  ],
  /** The Z80 window's view (web/panels/z80.js): its kind, the state path of the Z80, the space its
   *  code is disassembled from, its breakpoints' forms and the code's source beside it. */
  z80View: {
    kind: "sms-z80", modes: ["sms"], path: "cpu", space: "cpu", pcBreak: "pc:", stepBreak: "step",
    head: (z) => [["code", `${sourceText(z)} · next ${z.next?.pc ?? "—"}`]],
  },
  /** The load options (Debugger.load's): the model, video, region and FM the Debug menu chose; one
   *  left out is the ROM header's. */
  options: (o = {}) => Object.fromEntries(["model", "video", "region", "fm"].filter((k) => o[k] !== undefined && o[k] !== "").map((k) => [k, o[k]])),
  startMessage: () => "",
  /** web/pad.js's table: the Game Gear's, the first Master System's (with Reset) or the Master
   *  System II's. */
  padKind: (s) => smsPadKind(s?.options?.model),
  /** The CPU window: the Z80's instruction, its registers, the system. */
  cpuSections(s, p) {
    const c = s.cpu, q = p?.cpu, where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
    const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
    const rows = [
      row("instruction", c.instr ? c.instr.text : "—", where(c.instr)),
      row("next", c.next ? c.next.text : "—", where(c.next)),
      row("retired", c.retired ? c.retired.text ?? c.retired.pc : "—", where(c.retired)),
      row("code", sourceText(c)),
      row("flags", c.flags),
    ];
    const regs = Z80_REGS.map(([name, k]) => changedCell(name, c[k], q?.[k]));
    const kind = smsPadKind(s.options.model);
    const buttons = s.options.model === "gg" ? `Start ${s.pad.start ? "held" : "-"}`
      : `Pause ${s.pad.pause ? "held" : "-"}${s.options.model === "sms1" ? ` · Reset ${s.pad.reset ? "held" : "-"}` : ""}`;
    const o = s.options;
    const system = [
      `${o.model} · ${o.video} · ${o.region}${o.fm ? " · FM unit" : ""} · audio ${s.audiorate} Hz`,
      `IM ${c.im} · IFF1 ${c.iff1 ? 1 : 0} · IFF2 ${c.iff2 ? 1 : 0} · INT ${c.int ? "asserted" : "clear"} · NMI ${c.nmi ? "pulled" : "-"}${c.halted ? " · halted" : ""}`,
      mapperLine(s.mapper),
      `port $3E = ${s.memctl.value}${s.memctl.ignored ? " (ignored)" : `: cartridge ${on(s.memctl.cartridge)}, RAM ${on(s.memctl.ram)}, I/O ${on(s.memctl.io)}`}`,
      `port $3F = ${s.ioctl.value}: ${s.ioctl.text}`,
      `pad 1: ${heldNames(s.pad.pads[0], kind)}${o.model === "gg" ? "" : ` · pad 2: ${heldNames(s.pad.pads[1], kind)}`} · ${buttons}`,
      `frame ${s.frame} · line ${s.scanline} · pixel ${s.pixel}`,
    ];
    return [
      { title: "Z80", html: `<table class="dbg-table">${rows.join("")}</table>` },
      { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
      { title: "System", html: `<pre class="dbg-pre">${esc(system.join("\n"))}</pre>` },
    ];
  },
  /** The instruction's line the strongest, the next one's faintly. */
  sourceLines(s) {
    const bars = [];
    if (main(s.cpu.next) !== undefined) bars.push([s.cpu.next.line, "dbg-s1"]);
    if (main(s.cpu.instr) !== undefined) bars.push([s.cpu.instr.line, "dbg-s4"]);
    return bars;
  },
  focusLine: (s) => main(s.cpu.instr) ?? main(s.cpu.next),
  position: (s) => `frame ${s.frame} · line ${s.scanline}`,
  hereSkip: ["bus"],
  /** The window a stop is about: the Z80's for its breakpoints and the source's lines (rom: or pc:), the VDP's, the Sound window's. */
  stopWindow: (stop) => (/^(pc:|rom:|step|int$|nmi$|mapper|returned)/.test(stop.text) ? "sms-z80"
    : /^(vdp|unmapped: in \$(BE|BF))/.test(stop.text) ? "sms-vdp" : /^fmkey/.test(stop.text) ? "sms-sound" : null),
};

/** The Debug menu's choices (web/app.js): the options a ROM's header asks for (`defaults`, as
 *  Debugger.sms_defaults gives them) with the user's (`chosen`) over them, and what can't be
 *  chosen with the model: the Game Gear has no PAL and no FM unit. */
export function menuOptions(defaults, chosen = {}) {
  const o = { ...defaults, ...Object.fromEntries(Object.entries(chosen).filter(([, v]) => v !== undefined && v !== "")) };
  const gg = o.model === "gg";
  if (gg) { o.video = "ntsc"; o.fm = false; }
  return { options: o, disabled: { pal: gg, fm: gg } };
}
