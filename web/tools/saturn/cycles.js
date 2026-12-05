// VDP2 VRAM cycle patterns: which VRAM access each bank makes in each of the 8 timing slots
// (T0-T7) of a display cycle. No DOM: tested under node.
//
// Registers (VDP2 manual, chapter 3.3): CYCA0L/CYCA0U for VRAM-A0 (or all of VRAM-A when it
// is not split), CYCA1L/U for VRAM-A1, CYCB0L/U for VRAM-B0 (or VRAM-B), CYCB1L/U for VRAM-B1.
// The L register holds T0 (bits 15-12), T1, T2, T3 (bits 3-0); the U register T4-T7. Access
// codes: 0-3 NBG0-3 pattern name read, 4-7 NBG0-3 character pattern (or bitmap) read,
// C/D NBG0/NBG1 vertical cell scroll table read, E CPU read/write, F no access.
// RAMCTL bit 8 (VRAMD) splits VRAM-A into A0/A1 and bit 9 (VRBMD) VRAM-B into B0/B1; when a
// bank is not split only its "0" registers are used. High resolution (and exclusive monitor)
// modes use T0-T3 only.

export const CODES = {
  0x0: "N0PN", 0x1: "N1PN", 0x2: "N2PN", 0x3: "N3PN", 0x4: "N0CG", 0x5: "N1CG", 0x6: "N2CG", 0x7: "N3CG",
  0xC: "N0CE", 0xD: "N1CE", 0xE: "CPU", 0xF: "--",
};
export const CODE_HELP = {
  PN: "pattern name read", CG: "character pattern / bitmap read", CE: "vertical cell scroll table read", CPU: "CPU read/write", "--": "no access",
};
export const BANKS = ["A0", "A1", "B0", "B1"];
export const COLORS = [16, 256, 2048, 32768, 16777216];

/**
 * Table 3.3: character pattern (bitmap) reads a cycle, by colours and reduction (1, 2 for
 * x1/2, 4 for x1/4). null: not allowed.
 */
export function cgReads(colors, reduction = 1) {
  const t = { 16: [1, 2, 4], 256: [2, 4, null], 2048: [4, null, null], 32768: [4, null, null], 16777216: [8, null, null] }[colors];
  return t ? t[[1, 2, 4].indexOf(reduction)] ?? null : null;
}

/** Table 3.2: pattern name reads a cycle: 1, 2 or 4 with the reduction. */
export const pnReads = (reduction = 1) => reduction;

/**
 * Table 3.4: the slots where character pattern reads may go, for a pattern name read at slot
 * pn. Normal mode (either character size): PN T0: T0-T2, T4-T7; T1: T0-T3, T5-T7; T2: T0-T3,
 * T6-T7; T3: T0-T3, T7; T4: T0-T3; T5: T1-T3; T6: T2-T3; T7: T3. High resolution, 1x1 cells:
 * T0: T0-T2; T1: T1-T3; T2: T0, T2, T3; T3: T0, T1, T3. High resolution, 2x2 cells: T0: T0-T2;
 * T1: T1-T3; T2: T2-T3; T3: T3.
 */
export function cgWindow(pn, hires = false, charSize = 1) {
  if (!hires) return [[0, 1, 2, 4, 5, 6, 7], [0, 1, 2, 3, 5, 6, 7], [0, 1, 2, 3, 6, 7], [0, 1, 2, 3, 7], [0, 1, 2, 3], [1, 2, 3], [2, 3], [3]][pn];
  if (charSize === 1) return [[0, 1, 2], [1, 2, 3], [0, 2, 3], [0, 1, 3]][pn] || [];
  return [[0, 1, 2], [1, 2, 3], [2, 3], [3]][pn] || [];
}

const bankName = (b, cfg) => (b[1] === "0" && !(b[0] === "A" ? cfg.splitA : cfg.splitB) ? b[0] : b);

/** The banks that exist for a configuration. */
export const banksOf = (cfg) => BANKS.filter((b) => b[1] === "0" || (b[0] === "A" ? cfg.splitA : cfg.splitB));

// normalizes a bank name ("A" -> "A0") and checks it exists
function bankOf(name, cfg) {
  const b = name.length === 1 ? name + "0" : name;
  if (!banksOf(cfg).includes(b)) return null;
  return b;
}

/**
 * What each enabled layer needs: [{ layer, kind: "PN"|"CG"|"CE", bank, count, code }], plus
 * errors for settings the VDP2 cannot display.
 * cfg: { hires, splitA, splitB, cpuA, cpuB, layers: [{ on, bitmap, colors, reduction,
 * charSize, vcs, pnBank, cgBanks: [], vcsBank }] x4 }
 */
export function requirements(cfg) {
  const req = [], errors = [], notes = [];
  cfg.layers.forEach((l, n) => {
    if (!l || !l.on) return;
    const name = `NBG${n}`;
    const colors = l.colors;
    const red = n < 2 ? (l.reduction || 1) : 1;
    if (n >= 2 && colors > 256) errors.push(`${name} has at most 256 colours`);
    if (n === 1 && colors > 32768) errors.push("NBG1 has at most 32768 colours (16.7 million is NBG0 only)");
    if (n >= 2 && l.bitmap) errors.push(`${name} cannot be a bitmap (only NBG0 and NBG1 can)`);
    if (n >= 2 && l.vcs) errors.push(`${name} has no vertical cell scroll (only NBG0 and NBG1)`);
    if (l.bitmap && l.vcs) errors.push(`${name}: vertical cell scroll needs cells, not a bitmap`);
    const cg = cgReads(colors, red);
    if (cg === null) { errors.push(`${name}: ${colors} colours cannot be reduced to 1/${red}`); return; }
    const cgBanks = (l.cgBanks || []).map((b) => bankOf(b, cfg));
    if (!cgBanks.length || cgBanks.some((b) => !b)) { errors.push(`${name}: choose the bank(s) holding its ${l.bitmap ? "bitmap" : "character patterns"}`); return; }
    for (const b of cgBanks) req.push({ layer: n, kind: "CG", bank: b, count: cg, code: 4 + n });
    notes.push(`${name}: ${l.bitmap ? "bitmap" : "cells"}, ${colors >= 32768 ? (colors === 32768 ? "RGB 15-bit" : "RGB 24-bit") : colors + " colours"}${red > 1 ? `, reduced to 1/${red}` : ""}: ${cg} ${l.bitmap ? "bitmap" : "character pattern"} read${cg > 1 ? "s" : ""} a cycle in ${cgBanks.map((b) => bankName(b, cfg)).join(" and ")}` +
      (cgBanks.length > 1 ? " (every bank holding part of the data needs all of them)" : ""));
    if (!l.bitmap) {
      // usually one bank; a map spread over two banks reads its pattern names in both
      const pbs = [].concat(l.pnBank || []).map((b) => bankOf(b, cfg));
      if (!pbs.length || pbs.some((b) => !b)) { errors.push(`${name}: choose the bank holding its pattern names`); return; }
      for (const pb of pbs) req.push({ layer: n, kind: "PN", bank: pb, count: pnReads(red), code: n });
      notes.push(`${name}: ${pnReads(red)} pattern name read${red > 1 ? "s" : ""} in ${pbs.map((b) => bankName(b, cfg)).join(" and ")}; its character reads must fall in the window that follows ${red > 1 ? "the" : "its"} pattern name read${red > 1 ? "s" : ""} (table 3.4)`);
      if (l.vcs) {
        const vb = bankOf(l.vcsBank || "", cfg);
        if (!vb) { errors.push(`${name}: choose the bank holding its vertical cell scroll table`); return; }
        req.push({ layer: n, kind: "CE", bank: vb, count: 1, code: 0xC + n });
        notes.push(`${name}: a vertical cell scroll read in ${bankName(vb, cfg)}, at ${n === 0 ? "T0 or T1" : "T0-T2"}`);
      }
    } else notes.push(`${name}: a bitmap needs no pattern name reads, and its reads may go in any slot`);
  });
  const l = cfg.layers;
  if (l[0] && l[0].on && l[0].colors === 16777216 && [1, 2, 3].some((i) => l[i] && l[i].on)) errors.push("with NBG0 in 16.7 million colours, NBG1-3 cannot be shown");
  if (l[0] && l[0].on && (l[0].colors === 2048 || l[0].colors === 32768) && l[2] && l[2].on) errors.push("with NBG0 in 2048 or 32768 colours, NBG2 cannot be shown");
  if (l[1] && l[1].on && (l[1].colors === 2048 || l[1].colors === 32768) && l[3] && l[3].on) errors.push("with NBG1 in 2048 or 32768 colours, NBG3 cannot be shown");
  return { req, errors, notes };
}

// can the CG slots of a layer in one bank be served by its PN slots? each PN slot covers
// `base` CG reads (all of them without reduction)
function cgMatches(cgSlots, pnSlots, base, reduced, hires, charSize) {
  if (!reduced) return cgSlots.every((t) => pnSlots.every((p) => cgWindow(p, hires, charSize).includes(t)));
  const cap = new Map(pnSlots.map((p) => [p, base]));
  const go = (i) => {
    if (i === cgSlots.length) return true;
    for (const p of pnSlots) {
      if (cap.get(p) > 0 && cgWindow(p, hires, charSize).includes(cgSlots[i])) {
        cap.set(p, cap.get(p) - 1);
        if (go(i + 1)) return true;
        cap.set(p, cap.get(p) + 1);
      }
    }
    return false;
  };
  return go(0);
}

/**
 * Checks a cycle pattern ({ A0: [8 codes], A1, B0, B1 }) against a configuration. Returns a list
 * of problems (empty when the pattern is valid).
 */
export function validate(cfg, slots) {
  const problems = [];
  const n = cfg.hires ? 4 : 8;
  const { req, errors } = requirements(cfg);
  problems.push(...errors);
  const banks = banksOf(cfg);
  const at = (b, code) => slots[b].slice(0, n).map((c, t) => (c === code ? t : -1)).filter((t) => t >= 0);
  for (const r of req) {
    const got = at(r.bank, r.code).length;
    if (got < r.count) problems.push(`${CODES[r.code]}: ${r.count} needed in ${bankName(r.bank, cfg)}, ${got} set`);
  }
  for (const b of banks) for (let t = 0; t < n; t++) {
    const c = slots[b][t];
    if (c === 0xF || c === 0xE) continue;
    if (!req.some((r) => r.bank === b && r.code === c)) problems.push(`${bankName(b, cfg)} T${t}: ${CODES[c] || c} is not needed there (set "no access")`);
  }
  cfg.layers.forEach((l, k) => {
    if (!l || !l.on || l.bitmap) return;
    const pr = req.find((r) => r.layer === k && r.kind === "PN");
    if (!pr) return;
    const pn = at(pr.bank, k);
    const red = k < 2 ? (l.reduction || 1) : 1;
    for (const cr of req.filter((r) => r.layer === k && r.kind === "CG")) {
      const cg = at(cr.bank, 4 + k);
      if (pn.length && cg.length && !cgMatches(cg, pn, cgReads(l.colors, 1), red > 1, cfg.hires, l.charSize || 1))
        problems.push(`NBG${k}: character reads in ${bankName(cr.bank, cfg)} at ${cg.map((t) => "T" + t).join(",")} are outside the window of its pattern name read${pn.length > 1 ? "s" : ""} at ${pn.map((t) => "T" + t).join(",")}`);
    }
    if (l.vcs) {
      const vr = req.find((r) => r.layer === k && r.kind === "CE");
      const ce = vr ? at(vr.bank, 0xC + k) : [];
      if (ce.some((t) => t > (k === 0 ? 1 : 2))) problems.push(`NBG${k}'s vertical cell scroll read must be at ${k === 0 ? "T0 or T1" : "T0-T2"}`);
    }
  });
  const v0 = req.find((r) => r.code === 0xC), v1 = req.find((r) => r.code === 0xD);
  if (v0 && v1) {
    if (v0.bank !== v1.bank) problems.push("the vertical cell scroll reads of NBG0 and NBG1 must be in the same bank");
    else if (Math.min(...at(v0.bank, 0xC)) > Math.min(...at(v1.bank, 0xD))) problems.push("NBG0's vertical cell scroll read must come before NBG1's");
  }
  // CPU accesses on a split VRAM: the same slots in both banks, after a "no access" in both
  for (const [x, split] of [["A", cfg.splitA], ["B", cfg.splitB]]) {
    if (!split) continue;
    const s0 = slots[x + "0"], s1 = slots[x + "1"];
    for (let t = 0; t < n; t++) {
      if ((s0[t] === 0xE) !== (s1[t] === 0xE)) problems.push(`${x}0/${x}1 T${t}: with VRAM-${x} split, a CPU access must be set in both banks`);
      else if (s0[t] === 0xE) {
        const p = (t + n - 1) % n;
        if (!(s0[p] === 0xE && s1[p] === 0xE) && !(s0[p] === 0xF && s1[p] === 0xF)) problems.push(`${x}0/${x}1 T${t}: the slot before a run of CPU accesses must be "no access" in both banks`);
      }
    }
  }
  return problems;
}

/**
 * Finds a valid cycle pattern. Returns { ok, slots: { A0: [8], ... }, regs: { CYCA0L: ... },
 * errors, notes }. The search places vertical cell scroll reads, then pattern name reads,
 * then character reads in the earliest slots that keep every rule, backtracking when a
 * layer's character reads do not fit its pattern name window; then CPU accesses fill free
 * slots if asked for.
 */
export function solve(cfg) {
  const n = cfg.hires ? 4 : 8;
  const { req, errors, notes } = requirements(cfg);
  const slots = Object.fromEntries(BANKS.map((b) => [b, new Array(8).fill(0xF)]));
  const result = (ok, extra = []) => ({ ok, slots, regs: registers(slots), errors: [...errors, ...extra], notes });
  if (errors.length) return result(false);
  // one item per access to place
  const items = [];
  const order = { CE: 0, PN: 1, CG: 2 };
  for (const r of [...req].sort((a, b) => order[a.kind] - order[b.kind] || a.layer - b.layer)) for (let i = 0; i < r.count; i++) items.push({ ...r, i });
  for (const b of BANKS) {
    const need = items.filter((it) => it.bank === b).length;
    if (need > n) return result(false, [`${bankName(b, cfg)} needs ${need} accesses a cycle but has only ${n} slots: move some data to another bank${cfg.hires ? "" : " (or split the VRAM)"}`]);
  }
  let nodes = 0;
  const LIMIT = 2000000;
  // Depth-first placement of a list of accesses; done() is called when all are placed.
  const place = (list, k, done) => {
    if (++nodes > LIMIT) return false;
    if (k === list.length) return done();
    const it = list[k];
    const s = slots[it.bank];
    const same = k > 0 && list[k - 1].bank === it.bank && list[k - 1].code === it.code;
    const after = same ? Math.max(...s.map((c, j) => (c === it.code ? j : -1))) : -1;
    for (let t = 0; t < n; t++) {
      if (s[t] !== 0xF) continue;
      // identical accesses go in increasing slots (they are interchangeable)
      if (t < after) continue;
      if (it.kind === "CE" && t > (it.layer === 0 ? 1 : 2)) continue;
      if (it.kind === "CE" && it.layer === 1) { const t0 = slots[it.bank].indexOf(0xC); if (t0 >= 0 && t0 > t) continue; }
      if (it.kind === "PN") {
        // pattern names in a second bank are read at the same timings as in the first
        const first = req.find((r) => r.layer === it.layer && r.kind === "PN");
        if (first.bank !== it.bank) {
          const ts = slots[first.bank].map((c, j) => (c === it.code ? j : -1)).filter((j) => j >= 0);
          if (ts[it.i] !== t) continue;
        }
      }
      const l = cfg.layers[it.layer];
      if (it.kind === "CG" && !l.bitmap) {
        const pn = pnSlots(it.layer);
        if (!pn.some((p) => cgWindow(p, cfg.hires, l.charSize || 1).includes(t))) continue;
        s[t] = it.code;
        const last = k + 1 === list.length || list[k + 1].code !== it.code || list[k + 1].bank !== it.bank;
        if (last) {
          const cg = s.map((c, j) => (c === it.code ? j : -1)).filter((j) => j >= 0);
          const red = it.layer < 2 ? (l.reduction || 1) : 1;
          if (!cgMatches(cg, pn, cgReads(l.colors, 1), red > 1, cfg.hires, l.charSize || 1)) { s[t] = 0xF; continue; }
        }
        if (place(list, k + 1, done)) return true;
        s[t] = 0xF;
        continue;
      }
      s[t] = it.code;
      if (place(list, k + 1, done)) return true;
      s[t] = 0xF;
    }
    return false;
  };
  const pnSlots = (layer) => {
    const pr = req.find((r) => r.layer === layer && r.kind === "PN");
    return slots[pr.bank].map((c, j) => (c === layer ? j : -1)).filter((j) => j >= 0 && j < n);
  };
  // first the cell scroll and pattern name reads; then, for those timings, every bank's
  // character reads on their own (the banks do not depend on each other), the layers with the
  // narrowest windows first
  const fixed = items.filter((it) => it.kind !== "CG");
  const cgBank = (b) => {
    const list = items.filter((it) => it.kind === "CG" && it.bank === b);
    const width = (it) => {
      const l = cfg.layers[it.layer];
      if (l.bitmap) return 99;
      return new Set(pnSlots(it.layer).flatMap((p) => cgWindow(p, cfg.hires, l.charSize || 1))).size;
    };
    list.sort((a, b2) => width(a) - width(b2) || a.layer - b2.layer || a.i - b2.i);
    return list;
  };
  const characters = () => {
    const saved = JSON.stringify(slots);
    for (const b of BANKS) {
      if (!place(cgBank(b), 0, () => true)) {
        const back = JSON.parse(saved);
        for (const k of BANKS) slots[k] = back[k];
        return false;
      }
    }
    return true;
  };
  const found = place(fixed, 0, characters);
  if (!found) return result(false, [nodes > LIMIT ? "no pattern found within the search limit" : "no cycle pattern satisfies every rule: try other banks for the pattern names or characters, splitting the VRAM, or fewer colours"]);
  // CPU accesses in the free slots
  for (const [x, want, split] of [["A", cfg.cpuA, cfg.splitA], ["B", cfg.cpuB, cfg.splitB]]) {
    if (!want) continue;
    const s0 = slots[x + "0"], s1 = slots[x + "1"];
    if (!split) { for (let t = 0; t < n; t++) if (s0[t] === 0xF) s0[t] = 0xE; }
    else {
      for (const t of [...Array(n).keys()].slice(1).concat([0])) {
        const p = (t + n - 1) % n;
        const prevOk = (s0[p] === 0xF || s0[p] === 0xE) && (s1[p] === 0xF || s1[p] === 0xE) && s0[p] === s1[p];
        if (s0[t] === 0xF && s1[t] === 0xF && prevOk) { s0[t] = 0xE; s1[t] = 0xE; }
      }
      // a run all the way round has no "no access" before it
      if (s0.slice(0, n).every((c) => c === 0xE)) { s0[n - 1] = 0xF; s1[n - 1] = 0xF; }
      // a run that covers every free slot has no "no access" before it: give one back
      for (let t = 0; t < n; t++) {
        const p = (t + n - 1) % n;
        if (s0[t] === 0xE && !(s0[p] === 0xE && s1[p] === 0xE) && !(s0[p] === 0xF && s1[p] === 0xF)) { s0[t] = 0xF; s1[t] = 0xF; }
      }
    }
    if (![...s0.slice(0, n), ...(split ? s1.slice(0, n) : [])].includes(0xE)) notes.push(`VRAM-${x}: no slot left for the CPU: write it during the vertical blank (or with the display off)`);
  }
  const problems = validate(cfg, slots);
  return result(problems.length === 0, problems);
}

/** The eight register values for slots { A0: [8 codes] ... }. */
export function registers(slots) {
  const pack = (s, from) => s.slice(from, from + 4).reduce((v, c) => (v << 4) | (c & 15), 0);
  const r = {};
  for (const b of BANKS) {
    r[`CYC${b}L`] = pack(slots[b], 0);
    r[`CYC${b}U`] = pack(slots[b], 4);
  }
  return r;
}

/** Slots from register values (the inverse of registers()). */
export function slotsFromRegisters(regs) {
  const slots = {};
  for (const b of BANKS) {
    const l = regs[`CYC${b}L`] ?? 0xFFFF, u = regs[`CYC${b}U`] ?? 0xFFFF;
    slots[b] = [12, 8, 4, 0].map((s) => (l >> s) & 15).concat([12, 8, 4, 0].map((s) => (u >> s) & 15));
  }
  return slots;
}

/** RAMCTL's bank split bits for a configuration (bit 8: VRAM-A split, bit 9: VRAM-B split). */
export const ramctlSplit = (cfg) => (cfg.splitA ? 0x100 : 0) | (cfg.splitB ? 0x200 : 0);
