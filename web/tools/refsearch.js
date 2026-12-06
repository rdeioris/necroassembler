// Finds the reference row for a word of source (an instruction or a register name), for the
// editor's Ctrl+click / F1. Nothing here touches the DOM, so it can be tested under node.

const CONDITIONS = ["EQ", "NE", "CS", "HS", "CC", "LO", "MI", "PL", "VS", "VC", "HI", "LS", "GE", "LT", "GT", "LE", "AL"];

/** The word of `text` around position `pos`: letters, digits, `_` and `.` (as in `move.l`). */
export function wordAt(text, pos) {
  const isWord = (c) => /[\w.]/.test(c || "");
  let s = pos, e = pos;
  while (s > 0 && isWord(text[s - 1])) s--;
  while (e < text.length && isWord(text[e])) e++;
  return text.slice(s, e).replace(/^\.+|\.+$/g, "");
}

/** The spellings to look for, most specific first: the word itself, then without a size suffix
 *  (`move.l` -> `MOVE`), without an ARM condition or S suffix (`addeqs` -> `ADD`). */
export function candidates(word) {
  const w = word.toUpperCase();
  const out = [w];
  const add = (x) => { if (x && !out.includes(x)) out.push(x); };
  const base = w.includes(".") ? w.slice(0, w.indexOf(".")) : w;
  add(base);
  for (const b of [base, base.endsWith("S") ? base.slice(0, -1) : null]) {
    if (!b) continue;
    add(b);
    const c = b.slice(-2);
    if (b.length > 2 && CONDITIONS.includes(c)) add(b.slice(0, -2));
  }
  return out;
}

/** The mnemonics a name cell stands for: `LDA`, `MOVE, MOVEA`, and optional parts expanded:
 *  `lwz[u][x]` is LWZ, LWZU, LWZX and LWZUX (a trailing `.`, PowerPC's record form, is dropped). */
export function rowNames(cell) {
  const out = [];
  for (const n of cell.toUpperCase().split(/[\s,/]+/).filter(Boolean)) {
    let forms = [""];
    for (const part of n.split(/(\[[^\]]*\])/).filter(Boolean)) {
      const opt = part.startsWith("[") ? part.slice(1, -1) : null;
      forms = forms.flatMap((f) => (opt === null ? [f + part] : [f, f + opt]));
    }
    for (const f of forms) { const g = f.replace(/\.$/, ""); if (g && !out.includes(g)) out.push(g); }
  }
  return out;
}
const firstToken = (cell) => (cell.trim().split(/\s+/)[0] || "").toUpperCase();
// A family written with a lower-case cc (DBcc, Bcc, Scc, Jcc) stands for its conditions: DBRA, BNE…
export const family = (cell, w) => cell.split(/[\s,/]+/).some((n) => {
  const m = /^([A-Z]+)cc$/.exec(n);
  return m && w.startsWith(m[1]) && /^[A-Z]{1,3}$/.test(w.slice(m[1].length));
});

/**
 * Which row describes `word`. `rows` are [first cell, second cell] texts in document order:
 * an instruction row's name and syntax, or a register row's name and value. Rows from `from` on
 * (the target's own section) are tried first, then the whole document. Returns the index, or -1.
 */
export function findRow(word, rows, from = 0) {
  // a row named like any spelling first: `move.l` is MOVE, not the `MOVE.L USP,An` line of MOVE USP
  const spellings = candidates(word);
  for (const [lo, hi] of [[from, rows.length], [0, from]]) {
    for (const c of spellings) for (let i = lo; i < hi; i++) if (rowNames(rows[i][0]).includes(c)) return i;
  }
  for (const c of spellings) {
    for (const [lo, hi] of [[from, rows.length], [0, from]]) {
      for (let i = lo; i < hi; i++) if (firstToken(rows[i][1]) === c) return i;
      for (let i = lo; i < hi; i++) if (family(rows[i][0], c)) return i;
    }
  }
  return -1;
}
