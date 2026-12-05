// The blitter: register values for area and line blits, and a 68000 snippet. No DOM.
//
// BLTCON0: bits 15-12 ASH (A shift), 11 USEA, 10 USEB, 9 USEC, 8 USED, 7-0 LF (minterm).
// BLTCON1 (area): bits 15-12 BSH, 4 EFE (exclusive fill), 3 IFE (inclusive fill), 2 FCI (fill
//   carry in), 1 DESC (descending), 0 LINE = 0.
// BLTCON1 (line): 15-12 BSH (texture start), 6 SIGN, 4 SUD, 3 SUL, 2 AUL, 1 SING (one dot a
//   line), 0 LINE = 1.
// LF: bit n is the output for the inputs A B C = the bits of n (bit 7: ABC, bit 0: abc).
// BLTSIZE: (height << 6) | width in words; height 1..1024 and width 1..64 (0 means the
//   maximum). Writing it starts the blit. BLTAFWM/BLTALWM mask channel A's first and last
//   word of each line before the shift (both on a one-word blit).
// Modulos: bytes added to a channel's pointer at the end of each line (subtracted when
//   descending). Fill modes need descending mode.

import { regRef, customBase, CUSTOM_REGS } from "./regs.js";

/** Common minterms. */
export const MINTERMS = [
  ["D = A (copy A)", 0xF0],
  ["D = B (copy B)", 0xCC],
  ["D = C", 0xAA],
  ["D = 0 (clear)", 0x00],
  ["D = 1 (fill with ones)", 0xFF],
  ["D = ~A (invert A)", 0x0F],
  ["D = ~C (invert destination)", 0x55],
  ["D = A xor C", 0x5A],
  ["D = A or C", 0xFA],
  ["D = A and C", 0xA0],
  ["D = ~A and C (cut A out of C)", 0x0A],
  ["Cookie cut: D = AB + ~AC (A mask, B bob, C background)", 0xCA],
  ["Line: D = AB + ~AC", 0xCA],
  ["Line, XOR: D = A~C + ~AC (B texture)", 0x4A],
];

/** The minterm's value for one combination of A, B, C bits. */
export const lfBit = (lf, a, b, c) => (lf >> ((a << 2) | (b << 1) | c)) & 1;

/** A minimal sum-of-products expression for a minterm, e.g. 0xCA -> "AB + aC" (lower case: NOT). */
export function mintermExpr(lf) {
  lf &= 255;
  if (lf === 0) return "0";
  if (lf === 255) return "1";
  // every cube over A B C: each variable 0, 1 or don't care
  const cubes = [];
  for (let a = 0; a < 3; a++) for (let b = 0; b < 3; b++) for (let c = 0; c < 3; c++) {
    const cells = [];
    for (let n = 0; n < 8; n++) {
      const bits = [(n >> 2) & 1, (n >> 1) & 1, n & 1];
      if ([a, b, c].every((v, k) => v === 2 || v === bits[k])) cells.push(n);
    }
    if (cells.every((n) => (lf >> n) & 1)) cubes.push({ vars: [a, b, c], cells });
  }
  // keep the largest cubes, then a greedy cover
  const prime = cubes.filter((q) => !cubes.some((r) => r !== q && r.cells.length > q.cells.length && q.cells.every((n) => r.cells.includes(n))));
  const left = new Set([...Array(8).keys()].filter((n) => (lf >> n) & 1));
  const chosen = [];
  while (left.size) {
    prime.sort((p, q) => q.cells.filter((n) => left.has(n)).length - p.cells.filter((n) => left.has(n)).length);
    const p = prime.shift();
    chosen.push(p);
    p.cells.forEach((n) => left.delete(n));
  }
  const key = (q) => q.vars.map((v) => (v === 1 ? 0 : v === 0 ? 1 : 2)).join("");
  chosen.sort((p, q) => (key(p) < key(q) ? -1 : 1));
  return chosen.map((q) => q.vars.map((v, k) => (v === 2 ? "" : v ? "ABC"[k] : "abc"[k])).join("")).join(" + ");
}

/** BLTCON0/BLTCON1 for an area blit. */
export function bltcon({ ash = 0, bsh = 0, use = { a: true, b: false, c: false, d: true }, minterm = 0xF0, desc = false, fill = "none", fci = false }) {
  const con0 = ((ash & 15) << 12) | (use.a ? 0x800 : 0) | (use.b ? 0x400 : 0) | (use.c ? 0x200 : 0) | (use.d ? 0x100 : 0) | (minterm & 255);
  const con1 = ((bsh & 15) << 12) | (fill === "exclusive" ? 0x10 : 0) | (fill === "inclusive" ? 0x08 : 0) | (fci ? 0x04 : 0) | (desc ? 0x02 : 0);
  return { con0, con1 };
}

/** The bits of a 16-pixel word covering pixels from..to (0 = leftmost, bit 15). */
const span = (from, to) => {
  let m = 0;
  for (let p = Math.max(0, from); p <= Math.min(15, to); p++) m |= 0x8000 >> p;
  return m;
};

/**
 * An area blit: copies a width x height rectangle from (srcX, srcY) in a source bitmap of
 * srcRowBytes bytes a line to (dstX, dstY) in a destination of dstRowBytes.
 * Ascending, the data can only shift right: when the destination's bit offset is smaller
 * than the source's, the blit starts one destination word earlier. Descending (pointers at
 * the last word), it shifts left, and the masks apply from the right.
 * Returns { words, height, shift, fwm, lwm, srcOffset, dstOffset, amod, bmod, cmod, dmod,
 * bltsize, warnings }; offsets are where the pointers start, from the bitmaps' starts.
 */
export function blitRect({ width, height, srcX = 0, srcY = 0, dstX = 0, dstY = 0, srcRowBytes, dstRowBytes, desc = false }) {
  const warnings = [];
  width = Math.max(1, width | 0); height = Math.max(1, height | 0);
  let words, shift, fwm, lwm, srcWord, dstWord;
  const srcFirst = srcX >> 4, srcLast = (srcX + width - 1) >> 4;
  const r = srcX & 15, rEnd = (srcX + width - 1) & 15;
  if (!desc) {
    const d = dstX & 15;
    dstWord = dstX >> 4;
    let dstLast = (dstX + width - 1) >> 4;
    if (d >= r) shift = d - r;
    else { shift = d - r + 16; dstWord -= 1; }
    words = dstLast - dstWord + 1;
    srcWord = srcFirst;
    const lastRead = srcWord + words - 1;
    fwm = span(r, 15);
    lwm = lastRead === srcLast ? span(0, rEnd) : lastRead > srcLast ? 0 : 0xFFFF;
    if (shift && d < r) warnings.push("the destination's first word is also written (the source starts further into its word): keep it with C in the minterm, or use descending mode");
  } else {
    const dEnd = (dstX + width - 1) & 15;
    const dstFirst = dstX >> 4;
    let dstLast = (dstX + width - 1) >> 4;
    if (rEnd >= dEnd) shift = rEnd - dEnd;
    else { shift = rEnd - dEnd + 16; dstLast += 1; }
    words = dstLast - dstFirst + 1;
    // read from the right: the first word read is the source's last
    const firstRead = srcLast, lastRead = srcLast - words + 1;
    fwm = span(0, rEnd);
    lwm = lastRead === srcFirst ? span(r, 15) : lastRead < srcFirst ? 0 : 0xFFFF;
    srcWord = firstRead;
    dstWord = dstLast;
    if (shift && rEnd < dEnd) warnings.push("the destination's last word is also written: keep it with C in the minterm");
  }
  if (words === 1) warnings.push("one-word blit: both masks apply to the word");
  const amod = srcRowBytes - words * 2, cmod = dstRowBytes - words * 2;
  let srcOffset = srcY * srcRowBytes + srcWord * 2, dstOffset = dstY * dstRowBytes + dstWord * 2;
  if (desc) { srcOffset += (height - 1) * srcRowBytes; dstOffset += (height - 1) * dstRowBytes; }
  if (dstOffset < 0) warnings.push("the destination starts before the bitmap: start the rectangle further right");
  if (words > 64) warnings.push(`${words} words: the OCS blitter blits at most 64 words (1024 pixels) a line`);
  if (height > 1024) warnings.push(`${height} lines: the OCS blitter blits at most 1024 lines`);
  if (amod < 0 && srcRowBytes) warnings.push("negative source modulo: the source is narrower than the blit (fine for an extra masked word)");
  const bltsize = ((height & 1023) << 6) | (words & 63);
  return { words, height, shift, fwm, lwm, srcOffset, dstOffset, amod, bmod: amod, cmod, dmod: cmod, bltsize, warnings };
}

/**
 * A line from (x1, y1) to (x2, y2) in a bitmap of rowBytes bytes a line (HRM line mode).
 * Octant bits: SUD = x is the major axis; SUL/AUL: the sometimes/always step goes up or left.
 * BLTBMOD = 4*dmin, BLTAMOD = 4*(dmin - dmax), BLTAPTL = 4*dmin - 2*dmax (SIGN if < 0),
 * BLTADAT = $8000, BLTBDAT = the texture, C and D point to the word of the first pixel.
 */
export function blitLine({ x1, y1, x2, y2, rowBytes, xor = false, oneDot = false, texture = 0xFFFF }) {
  const dx = Math.abs(x2 - x1), dy = Math.abs(y2 - y1);
  const dmax = Math.max(dx, dy), dmin = Math.min(dx, dy);
  const xMajor = dx >= dy;
  const sud = xMajor ? 1 : 0;
  const sul = xMajor ? (y2 < y1 ? 1 : 0) : (x2 < x1 ? 1 : 0);
  const aul = xMajor ? (x2 < x1 ? 1 : 0) : (y2 < y1 ? 1 : 0);
  const aptl = 4 * dmin - 2 * dmax;
  const sign = aptl < 0 ? 1 : 0;
  const con0 = ((x1 & 15) << 12) | 0xB00 | (xor ? 0x4A : 0xCA);
  const con1 = ((x1 & 15) << 12) | (sign << 6) | (sud << 4) | (sul << 3) | (aul << 2) | (oneDot ? 2 : 0) | 1;
  const warnings = [];
  if (dmax + 1 > 1024) warnings.push("longer than 1024 pixels: the OCS blitter draws at most 1024");
  return {
    con0, con1, amod: 4 * (dmin - dmax), bmod: 4 * dmin, cmod: rowBytes, dmod: rowBytes,
    aptl: aptl & 0xFFFF, adat: 0x8000, bdat: texture & 0xFFFF, fwm: 0xFFFF, lwm: 0xFFFF,
    dstOffset: y1 * rowBytes + ((x1 >> 3) & ~1), bltsize: (((dmax + 1) & 1023) << 6) | 2,
    octant: (sud << 2) | (sul << 1) | aul, warnings,
  };
}

const hex4 = (n) => "$" + (n & 0xFFFF).toString(16).toUpperCase().padStart(4, "0");
const off = (n) => (n ? (n > 0 ? `+${n}` : `${n}`) : "");

/**
 * A 68000 routine that waits for the blitter and starts the blit.
 * st: { label, mode: "area" | "line", use, minterm, desc, fill, fci, src: { a, b, c } labels,
 * dst label, rect (blitRect input), line (blitLine input), ash, bsh (override), adat/bdat }.
 */
export function blitterSource(target, st) {
  const R = (name) => `${regRef(target, CUSTOM_REGS[name])}(a6)`;
  const lines = [];
  const label = st.label || "blit";
  const L = (s) => lines.push("\t" + s);
  lines.push(`* Blitter: ${st.mode === "line" ? "line" : "area"} blit. a6 = custom chip base; trashes nothing else.`);
  lines.push(`${label}:`);
  L(`lea\t${customBase(target)},a6`);
  L(`btst\t#6,${R("DMACONR")}\tDMACONR bit 14 (BBUSY): test once more for the A1000 Agnus`);
  lines.push(`.wait\tbtst\t#6,${R("DMACONR")}`);
  L("bne.s\t.wait");
  if (st.mode === "line") {
    const l = blitLine(st.line);
    const dst = st.dst || "screen";
    L(`move.w\t#${hex4(l.con0)},${R("BLTCON0")}\tASH = x1 & 15, use A C D, minterm ${hex4(l.con0 & 255).slice(3)}`);
    L(`move.w\t#${hex4(l.con1)},${R("BLTCON1")}\tline mode, octant bits ${l.octant.toString(2).padStart(3, "0")}`);
    L(`move.w\t#${hex4(l.adat)},${R("BLTADAT")}`);
    L(`move.w\t#${hex4(l.bdat)},${R("BLTBDAT")}\ttexture`);
    L(`move.w\t#$FFFF,${R("BLTAFWM")}`);
    L(`move.w\t#$FFFF,${R("BLTALWM")}`);
    L(`move.w\t#${l.bmod},${R("BLTBMOD")}\t4 * dmin`);
    L(`move.w\t#${l.amod},${R("BLTAMOD")}\t4 * (dmin - dmax)`);
    L(`move.w\t#${hex4(l.aptl)},${R("BLTAPTL")}\t4 * dmin - 2 * dmax`);
    L(`move.w\t#${l.cmod},${R("BLTCMOD")}`);
    L(`move.w\t#${l.dmod},${R("BLTDMOD")}`);
    L(`move.l\t#${dst}${off(l.dstOffset)},${R("BLTCPTH")}`);
    L(`move.l\t#${dst}${off(l.dstOffset)},${R("BLTDPTH")}`);
    L(`move.w\t#${hex4(l.bltsize)},${R("BLTSIZE")}\t(dmax + 1) << 6 | 2: starts the blit`);
    L("rts");
    return lines.join("\n");
  }
  const rc = blitRect(st.rect);
  const use = st.use || { a: true, b: false, c: false, d: true };
  const ash = st.ash ?? rc.shift, bsh = st.bsh ?? rc.shift;
  const { con0, con1 } = bltcon({ ash, bsh, use, minterm: st.minterm, desc: st.rect.desc, fill: st.fill, fci: st.fci });
  const src = st.src || {};
  L(`move.w\t#${hex4(con0)},${R("BLTCON0")}\tASH ${ash}, use ${["A", "B", "C", "D"].filter((c) => use[c.toLowerCase()]).join("")}, D = ${mintermExpr(st.minterm)}`);
  L(`move.w\t#${hex4(con1)},${R("BLTCON1")}\tBSH ${bsh}${st.rect.desc ? ", descending" : ""}${st.fill && st.fill !== "none" ? `, ${st.fill} fill` : ""}`);
  if (use.a) {
    L(`move.w\t#${hex4(rc.fwm)},${R("BLTAFWM")}\tfirst word mask`);
    L(`move.w\t#${hex4(rc.lwm)},${R("BLTALWM")}\tlast word mask`);
  } else if (st.adat !== undefined) L(`move.w\t#${hex4(st.adat)},${R("BLTADAT")}\tA is off: a constant`);
  if (!use.b && st.bdat !== undefined) L(`move.w\t#${hex4(st.bdat)},${R("BLTBDAT")}\tB is off: a constant`);
  const srcName = { a: src.a || "src", b: src.b || "src", c: st.dst || "dst" };
  if (use.a) { L(`move.l\t#${srcName.a}${off(rc.srcOffset)},${R("BLTAPTH")}`); L(`move.w\t#${rc.amod},${R("BLTAMOD")}`); }
  if (use.b) { L(`move.l\t#${srcName.b}${off(rc.srcOffset)},${R("BLTBPTH")}`); L(`move.w\t#${rc.bmod},${R("BLTBMOD")}`); }
  if (use.c) { L(`move.l\t#${srcName.c}${off(rc.dstOffset)},${R("BLTCPTH")}`); L(`move.w\t#${rc.cmod},${R("BLTCMOD")}`); }
  if (use.d) { L(`move.l\t#${st.dst || "dst"}${off(rc.dstOffset)},${R("BLTDPTH")}`); L(`move.w\t#${rc.dmod},${R("BLTDMOD")}`); }
  L(`move.w\t#${hex4(rc.bltsize)},${R("BLTSIZE")}\t${rc.height} lines << 6 | ${rc.words} words: starts the blit`);
  L("rts");
  return lines.join("\n");
}

/**
 * Runs the minterm on three test patterns for a preview: returns { a, b, c, d } arrays of
 * 0/1 for a size x size square (A: a disc, B: stripes, C: a checkerboard).
 */
export function mintermPreview(lf, size = 48) {
  const n = size * size, a = new Uint8Array(n), b = new Uint8Array(n), c = new Uint8Array(n), d = new Uint8Array(n);
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
    const i = y * size + x;
    const r = size * 0.36;
    a[i] = (x - size / 2) ** 2 + (y - size / 2) ** 2 < r * r ? 1 : 0;
    b[i] = ((x + y) >> 2) & 1;
    c[i] = ((x >> 3) ^ (y >> 3)) & 1;
    d[i] = lfBit(lf, a[i], b[i], c[i]);
  }
  return { a, b, c, d };
}
