// Copper lists: building, encoding and simulating. No DOM.
//
// Copper instructions are two words:
//   MOVE  $00rr, value      rr: the register offset (even); the copper cannot write below
//                           $40 and needs COPCON's CDANG bit for $40..$7E (OCS).
//   WAIT  $vvhh|1, $Fmmm    word 1: vertical position (bits 15-8), horizontal (bits 7-1,
//                           in colour clocks, so a resolution of 4 lores pixels), bit 0 = 1.
//                           word 2: bit 15 BFD (1: do not wait for the blitter), bits 14-8
//                           the vertical compare mask, bits 7-1 the horizontal mask, bit 0 =
//                           0 for WAIT, 1 for SKIP. $FFFE compares every bit.
// The vertical position is only 8 bits: lines 256 and later (PAL) are reached by waiting for
// the end of line 255 first ($FFDF,$FFFE), after which the counter's low 8 bits match again.
// The list ends with a WAIT that never comes true: $FFFF,$FFFE.
//
// The beam: 227.5 colour clocks a line (one colour clock = 2 lores pixels), 312 lines PAL,
// 262 NTSC. The standard display window starts at line $2C, horizontal $81 (lores pixels).

import { regOffset, regRef, parseNumber, REG_NAMES } from "./regs.js";
import { COLOR_FORMATS } from "../image.js";

export const VIDEO = {
  pal: { lines: 256, frame: 312, top: 0x2C },
  ntsc: { lines: 200, frame: 262, top: 0x2C },
};
export const LINE_CLOCKS = 227;

/** "COLOR00=$0F00, BPL1PTH=pic, BPL1MOD -40" -> { moves: [{ reg, value } | { reg, sym }], errors }. */
export function parseMoves(text) {
  const moves = [], errors = [];
  for (const part of String(text || "").split(/[,;\n]+/)) {
    const p = part.trim();
    if (!p) continue;
    const m = /^([A-Za-z0-9_$x]+)\s*(?:=|\s)\s*(\S+)$/.exec(p);
    if (!m) { errors.push(`"${p}": expected REGISTER=value`); continue; }
    const reg = regOffset(m[1]);
    if (reg === null) { errors.push(`"${m[1]}" is not a custom chip register`); continue; }
    const n = parseNumber(m[2]);
    if (n !== null) moves.push({ reg, value: n & 0xFFFF });
    else if (/^[A-Za-z_.][A-Za-z0-9_.]*$/.test(m[2])) moves.push({ reg, sym: m[2] });
    else errors.push(`"${m[2]}" is not a number or a label`);
  }
  return { moves, errors };
}

/** Moves back to text. */
export function formatMoves(moves) {
  return moves.map((m) => `${REG_NAMES[m.reg] || "$" + m.reg.toString(16)}=${m.sym ?? "$" + m.value.toString(16).toUpperCase().padStart(m.reg >= 0x180 && m.reg < 0x1C0 ? 3 : 4, "0")}`).join(", ");
}

/** Sets (or adds) a register's value in a moves text. */
export function setMove(text, reg, value) {
  const { moves } = parseMoves(text);
  const off = regOffset(reg);
  const i = moves.findIndex((m) => m.reg === off);
  const mv = typeof value === "number" ? { reg: off, value: value & 0xFFFF } : { reg: off, sym: value };
  if (i >= 0) moves[i] = mv; else moves.push(mv);
  return formatMoves(moves);
}

/**
 * The list as instructions: [{ w1, w2, kind: "move"|"wait"|"skip"|"end", reg, sym, comment }].
 * st: { video, header (moves text, before any WAIT), entries: [{ v, h, moves, vmask, hmask,
 * skip, bfd }] } with v the absolute line. Entries are sorted by position.
 */
export function copperProgram(st) {
  const vid = VIDEO[st.video] || VIDEO.pal;
  const out = [], warnings = [];
  const addMoves = (text, where) => {
    const { moves, errors } = parseMoves(text);
    for (const e of errors) warnings.push(`${where}: ${e}`);
    for (const m of moves) {
      if (m.reg < 0x40) warnings.push(`${where}: the copper can never write ${REG_NAMES[m.reg] || m.reg} (below $40)`);
      else if (m.reg < 0x80) warnings.push(`${where}: writing ${REG_NAMES[m.reg]} needs the CDANG bit in COPCON`);
      out.push({ kind: "move", w1: m.reg, w2: m.sym ? 0 : m.value, reg: m.reg, sym: m.sym || null, comment: REG_NAMES[m.reg] || "" });
    }
  };
  addMoves(st.header, "start");
  const entries = (st.entries || []).slice().sort((a, b) => a.v - b.v || a.h - b.h);
  let wrapped = false;
  for (const e of entries) {
    const where = `line $${e.v.toString(16).toUpperCase()}`;
    if (e.v >= vid.frame) { warnings.push(`${where} is past the end of the ${st.video === "ntsc" ? "NTSC" : "PAL"} frame (${vid.frame} lines)`); continue; }
    if (e.h > 0xE2) warnings.push(`${where}: horizontal position $${e.h.toString(16)} is past the end of the line ($E2)`);
    if (e.v > 255 && !wrapped) {
      out.push({ kind: "wait", w1: 0xFFDF, w2: 0xFFFE, comment: "wait for the end of line 255: the 8-bit position wraps" });
      wrapped = true;
    }
    const vmask = e.vmask ?? 0x7F, hmask = e.hmask ?? 0x7F, bfd = e.bfd ?? true;
    const w1 = ((e.v & 0xFF) << 8) | ((e.h ?? 0) & 0xFE) | 1;
    const w2 = (bfd ? 0x8000 : 0) | ((vmask & 0x7F) << 8) | ((hmask & 0x7F) << 1) | (e.skip ? 1 : 0);
    out.push({ kind: e.skip ? "skip" : "wait", w1, w2, comment: `${e.skip ? "skip if past" : "wait for"} line $${e.v.toString(16).toUpperCase()} (${e.v - vid.top >= 0 ? "display line " + (e.v - vid.top) : "above the display"}), h $${(e.h ?? 0).toString(16).toUpperCase()}` });
    addMoves(e.moves, where);
  }
  out.push({ kind: "end", w1: 0xFFFF, w2: 0xFFFE, comment: "end of the list" });
  return { items: out, warnings };
}

/** The words of the list (pointer moves as 0: the code fills them in). */
export const copperWords = (st) => copperProgram(st).items.flatMap((i) => [i.w1, i.w2]);

/**
 * Source for the list: dc.w pairs, with a label on each MOVE whose value is a label's address
 * (a dc.w cannot hold a relocated address), and a routine that writes those words.
 */
export function copperSource(target, st) {
  const name = st.name || "copperlist";
  const { items, warnings } = copperProgram(st);
  const hex = (n) => "$" + (n & 0xFFFF).toString(16).toUpperCase().padStart(4, "0");
  const lines = [];
  lines.push(`* Copper list (${st.video === "ntsc" ? "NTSC" : "PAL"}): MOVE = register, value; WAIT = $vvhh|1, $fffe.`);
  lines.push("* It must be in chip RAM. Start it with: move.l #" + name + ",COP1LC(a6) / move.w d0,COPJMP1(a6)");
  for (const w of warnings) lines.push(`* warning: ${w}`);
  lines.push(`${name}:`);
  const fix = [];
  items.forEach((it) => {
    if (it.kind === "move") {
      const label = it.sym ? `${name}_p${fix.length}` : null;
      // BPLxPTH/…LCH get the high word, the …PTL/…LCL register after them the low word
      const low = /(PTL|LCL)$/.test(REG_NAMES[it.reg] || "");
      if (label) {
        fix.push({ label, sym: it.sym, low });
        lines.push(`${label}:`);
      }
      lines.push(`\tdc.w\t${regRef(target, it.reg)},${it.sym ? "0" : hex(it.w2)}${it.sym ? `\t\t${it.sym} (${low ? "low" : "high"} word, set by ${name}_init)` : ""}`);
    } else {
      lines.push(`\tdc.w\t${hex(it.w1)},${hex(it.w2)}\t\t${it.comment}`);
    }
  });
  if (fix.length) {
    lines.push("");
    lines.push(`* Writes the addresses into ${name}: call it once before starting the copper.`);
    lines.push(`${name}_init:`);
    for (const f of fix) {
      lines.push(`\tmove.l\t#${f.sym},d0`);
      if (!f.low) lines.push("\tswap\td0");
      lines.push(`\tmove.w\td0,${f.label}+2`);
    }
    lines.push("\trts");
  }
  return lines.join("\n");
}

/** Linear gradient of 12-bit colours from a to b over n steps (inclusive ends). */
export function gradient(a, b, n) {
  const ca = [(a >> 8) & 15, (a >> 4) & 15, a & 15], cb = [(b >> 8) & 15, (b >> 4) & 15, b & 15];
  const out = [];
  for (let i = 0; i < n; i++) {
    const t = n === 1 ? 0 : i / (n - 1);
    const c = ca.map((v, k) => Math.round(v + (cb[k] - v) * t));
    out.push((c[0] << 8) | (c[1] << 4) | c[2]);
  }
  return out;
}

/**
 * Adds a gradient to the entries (merging with entries on the same line at h):
 * { reg, from, to, start (absolute line), count (colours), step (lines each), mirror, h }.
 */
export function addGradient(entries, { reg = "COLOR00", from, to, start, count, step = 1, mirror = false, h = 0x07 }) {
  let cols = gradient(from, to, count);
  if (mirror) cols = [...cols, ...cols.slice(0, -1).reverse()];
  const out = entries.map((e) => ({ ...e }));
  cols.forEach((c, i) => {
    const v = start + i * step;
    let e = out.find((x) => x.v === v && x.h === h);
    if (!e) { e = { v, h, moves: "" }; out.push(e); }
    e.moves = setMove(e.moves, reg, c);
  });
  return out.sort((a, b) => a.v - b.v || a.h - b.h);
}

/**
 * Simulates the list's effect on a register (COLOR00 by default) across the frame: returns
 * { width, height, data } RGBA, 2 pixels per colour clock (lores pixels), one row a line.
 * WAIT resumes at its position; each MOVE takes 4 colour clocks (2 copper fetches).
 * Display window: x from $81 to $1C1, lines top..top+lines (the caller can dim the rest).
 */
export function simulateCopper(st, { reg = 0x180 } = {}) {
  const vid = VIDEO[st.video] || VIDEO.pal;
  const { items } = copperProgram(st);
  const events = [];
  let t = 0, wrapped = false, value = 0;
  for (const it of items) {
    if (it.kind === "end") break;
    if (it.kind === "wait" || it.kind === "skip") {
      if (it.kind === "skip") continue;
      let v = it.w1 >> 8;
      if (it.w1 === 0xFFDF) { wrapped = true; t = Math.max(t, 255 * LINE_CLOCKS + 0xDE); continue; }
      if (wrapped) v += 256;
      const target = v * LINE_CLOCKS + (it.w1 & 0xFE);
      t = Math.max(t, target);
      continue;
    }
    if (it.reg === reg && !it.sym) events.push([t + 2, it.w2]);
    t += 4;
  }
  const W = LINE_CLOCKS * 2, H = vid.frame;
  const data = new Uint8ClampedArray(W * H * 4);
  const dec = COLOR_FORMATS.amiga12.decode;
  let ev = 0, col = dec(value);
  for (let c = 0; c < LINE_CLOCKS * H; c++) {
    while (ev < events.length && events[ev][0] <= c) col = dec(events[ev++][1]);
    const y = Math.floor(c / LINE_CLOCKS), x = (c % LINE_CLOCKS) * 2;
    for (let k = 0; k < 2; k++) {
      const p = (y * W + x + k) * 4;
      data[p] = col[0]; data[p + 1] = col[1]; data[p + 2] = col[2]; data[p + 3] = 255;
    }
  }
  return { width: W, height: H, data };
}
