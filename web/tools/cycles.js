// Cycle counts for the playground's listing: which documented form each assembled instruction is,
// and the sum of a run of instructions. The forms come from web/reference/cycles.json, written by
// tools/docs/build.mjs with the bytes each form's example assembles to. Nothing here touches the
// DOM, so it can be tested under node.

import { candidates, rowNames, family } from "./refsearch.js";

/** The possible mnemonics of a source line, without its label and comment, and the text after
 *  each: {words, rests}, or null. `comment` is the dialect's comment character. */
export function mnemonicOf(line, comment = ";") {
  let t = line;
  const c = t.indexOf(comment);
  if (c >= 0) t = t.slice(0, c);
  if (comment !== ";" && t.includes(";")) t = t.slice(0, t.indexOf(";"));
  const label = /^\s*(?:[A-Za-z_.@$][\w.@$]*|\d+):\s*/.exec(t);
  if (label) t = t.slice(label[0].length);
  const m = /^(\s*)(\S+)\s*(.*)$/.exec(t);
  if (!m) return null;
  const words = [m[2]], rests = [m[3]];
  // a label in the first column without a colon (68000 style): the mnemonic may be the next word
  if (!label && !m[1] && m[3]) { const n = /^(\S+)\s*(.*)$/.exec(m[3]); words.push(n[1]); rests.push(n[2]); }
  return { words, rests };
}

const bitsEqual = (a, b) => { let n = 0; for (let x = ~(a ^ b) & 0xFF; x; x >>= 1) n += x & 1; return n; };

// How each CPU's registers group for matching an instruction to a documented form: the examples
// use one register of a kind (LD A,B; move.w d0,d1; add r0, r1, r2) and stand for all of them.
// Register classes are lower case, so they survive the step that turns every other name into N.
const Z80_CC = new Set(["NZ", "Z", "NC", "PO", "PE", "P", "M"]);
const CLASSES = {
  z80: (op, i, mn) => {
    if (/^(IX|IY)$/.test(op)) return "ix";
    if (/^(IXH|IXL|IYH|IYL)$/.test(op)) return "ixr";
    if (Z80_CC.has(op) || (op === "C" && i === 0 && /^(JP|JR|CALL|RET)$/.test(mn))) return "cc";
    if (/^[ABCDEHL]$/.test(op)) return "r";
    if (/^(BC|DE|HL|SP)$/.test(op)) return "rr";
    return op.replace(/\b(IX|IY)\b/g, "ix");
  },
  "68000": (op) => {
    const t = op.replace(/\b(A[0-7]|SP)\b/g, "an").replace(/\bD[0-7]\b/g, "dn");
    return /^(dn|an)([-/](dn|an))+$/.test(t) ? "list" : t;
  },
  arm: (op) => op.replace(/\b(R1[0-5]|R[0-9]|SP|LR|IP|FP|SB|SL)\b/g, "rn"),
  mips: (op) => op.replace(/\$F\d+/g, "fn").replace(/\$\w+/g, "rn"),
  ppc: (op) => op.replace(/\bR\d+\b/g, "rn").replace(/\bF\d+\b/g, "fn").replace(/\bCR\d\b/g, "crn"),
  sh2: (op) => op.replace(/\bR1[0-5]\b|\bR[0-9]\b/g, "rn"),
  "8086": (op) => {
    const t = op.replace(/\b(BYTE|WORD|PTR|SHORT|NEAR|FAR)\b/g, "");
    if (/^\[.*\]$/.test(t) || /^[A-Z]{2}:\[/.test(t)) return "[m]";
    return t.replace(/\b(AX|BX|CX|DX|SI|DI|BP|SP)\b/g, "r16").replace(/\b(AL|AH|BL|BH|CL|CH|DL|DH)\b/g, "r8").replace(/\b(ES|CS|SS|DS)\b/g, "seg");
  },
};
CLASSES.lr35902 = CLASSES.z80;
CLASSES.thumb = CLASSES.arm;

/** Splits an operand list at its top-level commas. */
function operands(text) {
  const out = [];
  let depth = 0, cur = "";
  for (const ch of text) {
    if ("([{".includes(ch)) depth++;
    if (")]}".includes(ch)) depth--;
    if (ch === "," && depth === 0) { out.push(cur); cur = ""; } else cur += ch;
  }
  if (cur.trim()) out.push(cur);
  return out.map((o) => o.trim());
}

/** An operand list's shape: register classes, kept keywords and N for every value. */
export function shape(cpu, mnemonic, text, placeholders = []) {
  const cls = CLASSES[cpu];
  const ph = new Set(placeholders.map((p) => p.toUpperCase()));
  return operands(text.replace(/'[^']*'|"[^"]*"/g, "0")).map((op, i) => {
    let t = op.toUpperCase().replace(/\s+/g, "").replace(/\{[^}]*\}/g, "{list}");
    if (cls) t = cls(t, i, mnemonic.toUpperCase());
    t = t.replace(/\$[0-9A-F]+\b|\b0X[0-9A-F]+\b|%[01]+\b|\b\d+\b/g, "N");
    t = t.replace(/[A-Z_][A-Z0-9_]*/g, (w) => (ph.has(w) || w.length > 4 ? "N" : w));
    for (let k = 0; k < 4; k++) t = t.replace(/N(?:[-+*/|&^@]|<<|>>)N/g, "N").replace(/(^|[(,#[])[-+<>~]N/g, "$1N");
    return t;
  }).join(",");
}

/**
 * The documented form an instruction is: of the forms named like its mnemonic, the one whose
 * example has the same operand shape and size, with the example's bytes breaking ties. `words` are the possible mnemonics of the
 * line (with a first-column label, the second word too) and `rest` the text after each.
 * Returns {form: [names, syntax, encoding, cycles, example], word: the mnemonic it matched} or null.
 */
export function matchForm(table, cpu, words, rests, bytes) {
  for (let w = 0; w < words.length; w++) {
    // every form named by any spelling (move.l is both MOVE.L and MOVE), the exact one preferred
    const spellings = candidates(words[w]);
    const named = new Map();
    spellings.forEach((c, rank) => {
      for (const f of table.forms) {
        if (named.has(f)) continue;
        if (rowNames(f[0]).includes(c) || family(f[0], c) || (f[4].trim().split(/\s+/)[0] || "").toUpperCase() === c) named.set(f, spellings.length - rank);
      }
    });
    if (!named.size) continue;
    const want = shape(cpu, words[w], rests[w] || "", table.placeholders).split(",");
    let best = null, score = -1;
    for (const [f, spelling] of named) {
      const ex = f[4].trim();
      const sp = ex.search(/\s/);
      const got = shape(cpu, ex.slice(0, sp < 0 ? ex.length : sp), sp < 0 ? "" : ex.slice(sp), table.placeholders).split(",");
      // the same operand shape first, then the same size, operands in common, the spelling and
      // the bits the example's bytes share with the instruction's
      let s = got.join(",") === want.join(",") ? 10000 : 0;
      if (f[2].length === bytes.length * 2) s += 1000;
      for (let i = 0; i < Math.min(got.length, want.length); i++) if (got[i] === want[i]) s += 100;
      s += spelling * 10;
      for (let i = 0; i < bytes.length && i * 2 < f[2].length; i++) s += bitsEqual(bytes[i], parseInt(f[2].slice(i * 2, i * 2 + 2), 16)) / 8;
      if (s > score) { score = s; best = f; }
    }
    return { form: best, word: words[w] };
  }
  return null;
}

/** The cycles of a matched form for the size the source asked for: a form like
 *  `MOVE.B/.W/.L <ea>,Dn` with `8+ea / 12+ea` has one count for bytes and words, one for longs. */
export function formCycles(form, word) {
  const parts = form[3].split(/\s+\/\s+/);
  const sizes = /\/\./.test(form[1]) ? (form[1].split(/\s/)[0].match(/\.[BWLS]/gi) || []).map((s) => s[1].toUpperCase()) : [];
  if (parts.length < 2 || sizes.length < 2) return form[3];
  const size = (/\.([BWLS])$/i.exec(word) || [])[1]?.toUpperCase() || "W";
  if (parts.length === sizes.length) return parts[Math.max(0, sizes.indexOf(size))];
  return size === "L" ? parts[parts.length - 1] : parts[0];
}

/** A cycle count as numbers: {lo, hi, units: {S: [lo, hi]…}, sym: [terms]} for strings like `4`,
 *  `4+p`, `16/4`, `128-154`, `2S+1N+mI` or `9+EA [1]`. */
export function parseCycles(text) {
  const out = { lo: 0, hi: 0, units: {}, sym: [] };
  const alts = text.replace(/\s*\[\d+\]/g, "").replace(/\s+\([^)]*\)/g, "").split(/\s*\/\s*/).filter(Boolean);
  let first = true;
  for (const alt of alts) {
    const v = { lo: 0, hi: 0, units: {}, sym: [] };
    for (const term of alt.split("+").map((t) => t.trim()).filter(Boolean)) {
      let m;
      if ((m = /^(\d+)$/.exec(term))) { v.lo += +m[1]; v.hi += +m[1]; }
      else if ((m = /^(\d+)\s*-\s*(\d+)$/.exec(term))) { v.lo += +m[1]; v.hi += +m[2]; }
      else if ((m = /^(\d+)([SNI])$/.exec(term))) { const u = (v.units[m[2]] ||= [0, 0]); u[0] += +m[1]; u[1] += +m[1]; }
      else v.sym.push(term);
    }
    if (first) Object.assign(out, v);
    else {
      out.lo = Math.min(out.lo, v.lo); out.hi = Math.max(out.hi, v.hi);
      for (const [k, [lo, hi]] of Object.entries(v.units)) {
        const u = (out.units[k] ||= [lo, hi]);
        u[0] = Math.min(u[0], lo); u[1] = Math.max(u[1], hi);
      }
      for (const s of v.sym) if (!out.sym.includes(s)) out.sym.push(s);
    }
    first = false;
  }
  return out;
}

/** The sum of several cycle counts, as text: `12`, `10-14 + p`, `3S+2N+1I`. */
export function sumCycles(texts) {
  const t = { lo: 0, hi: 0, units: {}, sym: [] };
  for (const x of texts) {
    const v = parseCycles(x);
    t.lo += v.lo; t.hi += v.hi;
    for (const [k, [lo, hi]] of Object.entries(v.units)) { const u = (t.units[k] ||= [0, 0]); u[0] += lo; u[1] += hi; }
    for (const s of v.sym) if (!t.sym.includes(s)) t.sym.push(s);
  }
  const range = (lo, hi) => (lo === hi ? String(lo) : `${lo}-${hi}`);
  const parts = [];
  if (t.lo || t.hi || !Object.keys(t.units).length) parts.push(range(t.lo, t.hi));
  const units = ["S", "N", "I"].filter((k) => t.units[k]).map((k) => range(...t.units[k]) + k).join("+");
  if (units) parts.push(units);
  return [...parts, ...t.sym].join(" + ");
}
