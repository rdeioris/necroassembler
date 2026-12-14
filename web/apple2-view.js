// The Apple II+ as the debugger describes it (APPLE2, below; web/debugger.js keeps what every
// machine shares): the 6502's instruction and bus cycle with its line tinted in the editor, its
// registers and flags, the system (the video scanner, the switches, the speaker, the keyboard),
// and the picture: the frame keeps the scanner's raw bytes and each line's mode, and they are
// coloured here exactly as crates/necro-vm/src/apple2/render.rs does (text through font8x8, lo-res
// nibbles, hi-res with the palette bit's half-dot delay and NTSC artifact colour). The video's
// window is web/panels/apple2-video.js, the speaker's web/panels/apple2-speaker.js; typed keys
// reach the machine through the Keyboard window (web/panels/keyboard.js) and keyOf below.

import { glyphRow } from "./font8x8.js";

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
export const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");

/** The search's event kinds: [kind, label]. "read" and "write" are bus cycles and soft switch
 *  accesses. */
export const KINDS = [
  ["", "any event"], ["instr", "instruction"], ["interrupt", "RESET sequence"], ["jam", "JAM"],
  ["fetch", "opcode fetch"], ["read", "read (bus or switch)"], ["write", "write (bus or switch)"],
  ["dummy", "dummy access"], ["brk", "BRK"], ["reset", "RESET"],
  ["toggle", "speaker toggle"], ["visible", "visible line"], ["vblank", "vertical blank line"],
];

// ---- the frame (apple2/video.rs) and its picture (apple2/render.rs) ----

export const COLUMNS = 40, ROWS = 192, DOTS = 560;
export const MODE_OFFSET = COLUMNS * ROWS, FRAME_SIZE = MODE_OFFSET + ROWS;
export const MODE_TEXT = 1, MODE_MIXED = 2, MODE_HIRES = 4, MODE_PAGE2 = 8, MODE_FLASH = 0x10, MODE_GRAPHICS = 0x20,
  MODE_SHOWS_HIRES = 0x40;

/** The 16 lo-res colours as [r, g, b] (render.rs's PALETTE: the Apple IIgs's, 12 bits widened). */
export const PALETTE = [0x000, 0xD03, 0x009, 0xD2D, 0x072, 0x555, 0x22F, 0x6AF, 0x850, 0xF60, 0xAAA, 0xF98, 0x1D0, 0xFF0, 0x4F9, 0xFFF]
  .map((c) => [((c >> 8) & 15) * 17, ((c >> 4) & 15) * 17, (c & 15) * 17]);
export const COLOUR_NAMES = ["black", "magenta", "dark blue", "purple", "dark green", "grey", "medium blue", "light blue",
  "brown", "orange", "grey", "pink", "light green", "yellow", "aquamarine", "white"];

/** A text character's dots (bit 0 leftmost) on a row, from the character generator's row: codes
 *  $00-$3F inverse, $40-$7F flashing (inverse while `flashOn`), $80-$FF normal. */
export function textDots(code, glyph, flashOn) {
  const dots = glyph & 0x7F;
  const inverse = code < 0x40 || (code < 0x80 && flashOn);
  return inverse ? ~dots & 0x7F : dots;
}

/** The ASCII code font8x8 draws for the Apple character `code`: $00-$1F are `@`-`_`. */
export const ascii = (code) => ((code & 0x3F) < 0x20 ? (code & 0x3F) + 0x40 : code & 0x3F);

/** The stub's character generator: row `row` of the character `code`, from font8x8. */
export const stubGlyph = (code, row) => glyphRow(ascii(code), row);

/** Line `line`'s 560 dots (a Uint8Array of 0 and 1) and whether it is in colour, as render.rs's
 *  line_dots. `glyph(code, row)` is the character generator. */
export function lineDots(frame, line, glyph = stubGlyph, d = new Uint8Array(DOTS)) {
  const mode = frame[MODE_OFFSET + line], at = line * COLUMNS;
  d.fill(0);
  if (!(mode & MODE_GRAPHICS)) {
    for (let col = 0; col < COLUMNS; col++) {
      const c = frame[at + col], dots = textDots(c, glyph(c, line % 8), (mode & MODE_FLASH) !== 0);
      for (let b = 0; b < 7; b++) d[col * 14 + 2 * b] = d[col * 14 + 2 * b + 1] = (dots >> b) & 1;
    }
  } else if (!(mode & MODE_SHOWS_HIRES)) {
    for (let col = 0; col < COLUMNS; col++) {
      const c = frame[at + col], nibble = line % 8 < 4 ? c & 15 : c >> 4;
      for (let x = col * 14; x < col * 14 + 14; x++) d[x] = (nibble >> (x % 4)) & 1;
    }
  } else {
    for (let col = 0; col < COLUMNS; col++) {
      const c = frame[at + col], base = col * 14;
      if (!(c & 0x80)) {
        for (let b = 0; b < 7; b++) d[base + 2 * b] = d[base + 2 * b + 1] = (c >> b) & 1;
      } else {
        // the first clock holds the previous byte's last dot (none before column 0)
        d[base] = base > 0 ? d[base - 1] : 0;
        for (let b = 0; b < 7; b++) {
          const on = (c >> b) & 1;
          d[base + 1 + 2 * b] = on;
          // the last half-dot spills into the next byte, which overwrites it
          if (base + 2 + 2 * b < DOTS) d[base + 2 + 2 * b] = on;
        }
      }
    }
  }
  return { dots: d, colour: !(mode & MODE_TEXT) };
}

/** The colour numbers (0-15) of a line's 560 dots: on a colour line the nibble of the lit dots
 *  among x-1..x+2, each setting bit (its x % 4), as render.rs's rgb; white or black otherwise.
 *  The nibble is carried along the line: the dot coming in (x+2) takes the bit of the one going
 *  out (x-2). */
export function lineColours(dots, colour, out = new Uint8Array(DOTS)) {
  if (!colour) {
    for (let x = 0; x < DOTS; x++) out[x] = dots[x] ? 15 : 0;
    return out;
  }
  let n = (dots[0] ? 1 : 0) | (dots[1] ? 2 : 0);
  for (let x = 0; x < DOTS; x++) {
    const p = x + 2, b = 1 << (p & 3);
    n = p < DOTS && dots[p] ? n | b : n & ~b;
    out[x] = n;
  }
  return out;
}

/** The 16 colours packed as the 32-bit words of RGBA bytes (little-endian, as typed arrays are
 *  on every platform the playground runs on). */
const PACKED = Uint32Array.from(PALETTE, ([r, g, b]) => (0xFF000000 | (b << 16) | (g << 8) | r) >>> 0);
// the frame each output was last drawn from (and with which glyphs), to skip an unchanged one
const drawn = new WeakMap();

/** The picture: 560 x 192 RGBA. `out` is reused when given, and not redrawn when the frame (and
 *  the glyphs) are those it was last drawn from. */
export function frameRgba(frame, glyph = stubGlyph, out = new Uint8ClampedArray(DOTS * ROWS * 4)) {
  const last = drawn.get(out);
  if (last && last.glyph === glyph && last.frame.length === frame.length && last.frame.every((v, i) => v === frame[i])) return out;
  drawn.set(out, { glyph, frame: Uint8Array.from(frame) });
  const px = new Uint32Array(out.buffer, out.byteOffset, DOTS * ROWS);
  const d = new Uint8Array(DOTS), cs = new Uint8Array(DOTS);
  for (let line = 0; line < ROWS; line++) {
    const { colour } = lineDots(frame, line, glyph, d);
    lineColours(d, colour, cs);
    const o = line * DOTS;
    for (let x = 0; x < DOTS; x++) px[o + x] = PACKED[cs[x]];
  }
  return out;
}

/** A line's mode byte by name: "text", "lo-res", "hi-res", with "(mixed)" and the page. */
export function modeText(mode) {
  const what = !(mode & MODE_GRAPHICS) ? "text" : mode & MODE_SHOWS_HIRES ? "hi-res" : "lo-res";
  return `${what}${mode & MODE_MIXED ? " (mixed)" : ""}, page ${mode & MODE_PAGE2 ? 2 : 1}${mode & MODE_FLASH ? ", flash inverse" : ""}`;
}

// ---- the pages in memory ----

/** The address of text (and lo-res) row `row` (0-23) of page `page` (1 or 2). */
export const textRowAddress = (row, page = 1) => 0x400 * page + (row % 8) * 0x80 + Math.floor(row / 8) * 0x28;
/** The address of hi-res line `y` (0-191) of page `page`. */
export const hiresLineAddress = (y, page = 1) => 0x2000 * page + (y % 8) * 0x400 + (Math.floor(y / 8) % 8) * 0x80 + Math.floor(y / 64) * 0x28;

/** A page as a frame (40 x 192 bytes, then the modes) in one mode for every line, read from the
 *  CPU's memory `mem` (64 KB): `kind` is "text", "lo-res" or "hi-res". */
export function pageFrame(mem, kind, page = 1) {
  const f = new Uint8Array(FRAME_SIZE);
  const mode = kind === "text" ? MODE_TEXT : kind === "lo-res" ? MODE_GRAPHICS : MODE_GRAPHICS | MODE_HIRES | MODE_SHOWS_HIRES;
  for (let y = 0; y < ROWS; y++) {
    const a = kind === "hi-res" ? hiresLineAddress(y, page) : textRowAddress(y >> 3, page);
    f.set(mem.subarray(a, a + COLUMNS), y * COLUMNS);
    f[MODE_OFFSET + y] = mode;
  }
  return f;
}

/** The text page's 24 rows as text: the characters (normal ones as they are, inverse and
 *  flashing ones in lower case), from the CPU's memory. */
export function textPage(mem, page = 1) {
  const rows = [];
  for (let r = 0; r < 24; r++) {
    const a = textRowAddress(r, page);
    rows.push(Array.from(mem.subarray(a, a + COLUMNS), (c) => {
      const ch = String.fromCharCode(ascii(c));
      return c >= 0x80 ? ch : ch.toLowerCase();
    }).join(""));
  }
  return rows;
}

// ---- the keyboard ----

/** The key code (ASCII, 7 bits) a key press types on the II+ (upper case only, and only what its
 *  keyboard has: no [ \ _ ` { | } ~, no Tab): printable keys as themselves, RETURN $0D, the
 *  arrows $08 and $15, ESC $1B, DEL as the left arrow, Ctrl+A-Z $01-$1A; null for the others.
 *  `key` is KeyboardEvent.key, `ctrl` its ctrlKey. */
export function asciiOf(key, ctrl = false) {
  const named = { Enter: 0x0D, ArrowLeft: 0x08, Backspace: 0x08, ArrowRight: 0x15, Escape: 0x1B };
  if (key in named) return named[key];
  if (key.length !== 1) return null;
  const c = key.toUpperCase().charCodeAt(0);
  if (ctrl) return c >= 0x41 && c <= 0x5A ? c - 0x40 : null;
  return c >= 0x20 && c <= 0x5E && c !== 0x5B && c !== 0x5C ? c : null;
}

/** The inputs a key event sends while the machine runs: a press is `input(0, ascii)`; letting go
 *  sends nothing. [] swallows a key the machine doesn't have, null lets the page have it. */
export function keyOf(e, down) {
  if (!down) return [];
  const c = asciiOf(e.key, !!e.ctrlKey);
  return c === null ? null : [[0, c]];
}

// ---- the speaker ----

/** The speaker window's text lines from the state's `speaker`. */
export const speakerLines = (sp) => [
  `cone ${sp.level ? "out (high)" : "in (low)"} · output ${sp.output}`,
  `toggles this frame ${sp.toggles} · in the last ${sp.last_frame}`,
  `last toggle at cycle ${sp.last_toggle === null ? "—" : Number(sp.last_toggle).toLocaleString()}`,
];

// ---- the CPU window ----

const main = (x) => (x?.file === "main.s" ? x.line : undefined);
const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;
const SWITCHES = ["TXTCLR", "TXTSET", "MIXCLR", "MIXSET", "LOWSCR", "HISCR", "LORES", "HIRES"];

/** The Apple II as the debugger's session and windows see it. No DOM. */
export const APPLE2 = {
  target: "apple2",
  cpu: "6502",
  spaces: ["cpu", "frame"],
  labels: { cpu: "6502 (RAM, soft switches, ROM)", frame: "frame (scanner bytes, then the lines' modes)" },
  spaceAddress: (space) => (space === "cpu" ? "0800" : "0000"),
  addressDigits: 4,
  eventsMax: 150_000,
  /** A frame (262 lines of 65 cycles) a frame while running, so the beam's seam stays put. */
  runChunk: 17_030,
  kinds: KINDS,
  alwaysBreak: [],
  /** The video window's "break on" menu: a display switch, or the keyboard's. */
  breakMenu: [
    {
      id: "switch", label: "switch", title: "The CPU reads or writes a soft switch",
      args: [...SWITCHES.map((n, i) => [hex(0xC050 + i, 4), n]), ["C000", "KBD"], ["C010", "KBDSTRB"]],
    },
  ],
  soundBreakMenu: [{ id: "speaker", label: "toggle", title: "The speaker toggles" }],
  /** Apple's ROMs, which the playground looks for in web/roms (they can't be published): the
   *  12 KB ROM and the character ROM, as `Debugger.load`'s options. Without them the stub ROM. */
  romFiles: { rom: "roms/apple2.rom", charrom: "roms/apple2-char.rom" },
  /** `{ roms, useRoms }`: the ROMs found (romFiles') and whether to boot with them. */
  options: ({ roms = null, useRoms = false } = {}) => (useRoms && roms ? roms : {}),
  startMessage: () => "",
  keyOf,
  /** The Keyboard window's lines: the latch as KBD reads it. */
  keyboardLines: (s) => [`last key ${s.keyboard.key} · KBD reads ${s.keyboard.latch}`
    + ` · strobe ${s.keyboard.strobe ? "set: not taken yet" : "clear"}`, "keys are upper case; RETURN is $0D, ← and → $08 and $15"],
  cpuSections(s, p) {
    const c = s.cpu, q = p?.cpu, where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
    const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
    const instr = c.instr ? `${c.instr.pc}  ${c.instr.text}` : c.sequence ? c.sequence.toUpperCase() + " sequence" : "—";
    const rows = [
      row(c.done ? "retired" : "running", `${instr}${c.done ? "" : ` (cycle ${c.cycles})`}`, where(c.instr)),
      row("next", c.next ? `${c.next.pc}${c.next.sequence ? " " + c.next.sequence.toUpperCase() : ""}` : "—", where(c.next)),
      row("bus", `${c.bus.kind} ${c.bus.addr} = ${c.bus.value}`),
      ...(c.jammed ? [row("jammed", `on opcode ${c.jammed}`)] : []),
      row("P", `${c.p}  ${c.flags}`),
    ];
    const regs = ["a", "x", "y", "s", "p", "pc"].map((k) => changedCell(k.toUpperCase(), c[k], q?.[k]));
    const v = s.video, sc = v.scanner;
    const system = [
      `frame ${s.frame} · line ${s.line} · cycle ${s.h} · floating bus ${s.floating}`,
      `${v.mode}, page ${v.page}${v.flash ? " · flash inverse" : ""} · scanner reads ${sc.address} = ${sc.byte}${sc.visible ? "" : sc.vbl ? " (VBL)" : " (HBL)"}`,
      `keyboard: ${s.keyboard.key} (KBD ${s.keyboard.latch}${s.keyboard.strobe ? ", strobe set" : ""}) · speaker ${s.speaker.level ? "high" : "low"}`,
      `program at ${s.program.load}, ${s.program.length} bytes · ROM: ${s.rom}`,
    ];
    return [
      { title: "6502", html: `<table class="dbg-table">${rows.join("")}</table>` },
      { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
      { title: "System", html: `<pre class="dbg-pre">${esc(system.join("\n"))}</pre>` },
    ];
  },
  sourceLines(s) {
    const bars = [];
    if (main(s.cpu.next) !== undefined && s.cpu.next.line !== main(s.cpu.instr)) bars.push([s.cpu.next.line, "dbg-s1"]);
    if (main(s.cpu.instr) !== undefined) bars.push([s.cpu.instr.line, "dbg-s4"]);
    return bars;
  },
  focusLine: (s) => main(s.cpu.instr) ?? main(s.cpu.next),
  position: (s) => `frame ${s.frame} · line ${s.line}·${s.h}`,
  hereSkip: ["6502", "bus"],
  stopWindow: (stop) => (/^(SPKR |speaker )/.test(stop.text) ? "apple2-speaker"
    : /^(TXT|MIX|LOWSCR|HISCR|LORES|HIRES|KBD)/.test(stop.text) ? "apple2-video" : null),
};
