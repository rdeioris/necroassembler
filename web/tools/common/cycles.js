// Cycle counts for the CPUs where counting them from the source is tractable. No DOM.
//
//   countCycles(text, cpu, opts) -> { rows: [{ n, text, kind, min, max, note }], min, max, extra, unknown }
//
// kind: "ins" (counted), "unknown" (an instruction we have no timing for: never guessed), "skip"
// (labels, directives, data), "blank". min/max cover what the source cannot say (branch taken or
// not, page crossings, data-dependent multiplies...). opts.lengths[i] is the assembled length of
// line i when known (from the listing): it settles direct page / absolute / long and short / long
// branch choices exactly as the assembler made them. opts.symbols resolves label values.
//
// Sources for the numbers: the 6502 (MOS) and 65C816 (WDC W65C816S data sheet, table 5-7) cycle
// tables, Zilog's Z80 user manual (T-states), the Game Boy (Pan Docs, M-cycles), the SPC700 opcode
// table (Sony / anomie), Motorola's M68000 user manual (section 8, instruction execution times) and
// Intel's 8086 family user's manual (clocks, effective-address times). The 68000 and 8086 counts
// are the manuals' figures: bus contention (Amiga chip RAM, Mega Drive VDP DMA, PC wait states)
// comes on top.

import { compile } from "./expr.js";

export const CYCLE_CPUS = {
  "6502": { name: "6502 (NES 2A03)", unit: "cycles" },
  "65816": { name: "65C816 (SNES)", unit: "cycles" },
  z80: { name: "Z80 (Master System)", unit: "T-states" },
  lr35902: { name: "LR35902 (Game Boy)", unit: "M-cycles", scale: 4, scaleUnit: "clocks" },
  spc700: { name: "SPC700 (SNES sound)", unit: "cycles" },
  "68000": { name: "68000 (Mega Drive, Amiga)", unit: "cycles" },
  "8086": { name: "8086 / 8088 (MS-DOS)", unit: "clocks" },
};

const c = (min, max = min, note = "") => ({ min, max, note });

// ------------------------------------------------------------------------------- line parsing

/** Removes comments, keeping quoted strings and character literals ('A', but af' is a register). */
export function stripComment(line, { star = false } = {}) {
  if (star && /^\s*\*/.test(line)) return "";
  let out = "";
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === '"') {
      const j = line.indexOf('"', i + 1);
      if (j < 0) return out + line.slice(i);
      out += line.slice(i, j + 1); i = j; continue;
    }
    if (ch === "'" && line[i + 2] === "'") { out += line.slice(i, i + 3); i += 2; continue; }
    if (ch === ";") break;
    if (ch === "/" && line[i + 1] === "/") break;
    if (ch === "/" && line[i + 1] === "*") {
      const j = line.indexOf("*/", i + 2);
      if (j < 0) break;
      out += " "; i = j + 1; continue;
    }
    out += ch;
  }
  return out;
}

/** Splits operands at top-level commas (not inside () [] or quotes). */
export function splitOps(s) {
  const out = [];
  let depth = 0, cur = "", q = null;
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (q) { cur += ch; if (ch === q) q = null; continue; }
    if (ch === '"' || (ch === "'" && s[i + 2] === "'")) { q = ch; cur += ch; continue; }
    if (ch === "(" || ch === "[") depth++;
    if (ch === ")" || ch === "]") depth--;
    if (ch === "," && depth === 0) { out.push(cur.trim()); cur = ""; continue; }
    cur += ch;
  }
  if (cur.trim()) out.push(cur.trim());
  return out;
}

/** Evaluates an operand expression: numbers in any of the assemblers' notations and known symbols. */
export function evalOperand(expr, symbols = {}) {
  if (expr == null) return null;
  let s = String(expr).trim();
  if (!s) return null;
  let part = null;
  if (/^[<>^]/.test(s) && !/^<</.test(s)) { part = s[0]; s = s.slice(1); }
  s = s.replace(/'(\\?.)'/g, (_, ch) => String(ch.length === 2 ? ch.charCodeAt(1) : ch.charCodeAt(0)))
    .replace(/\$([0-9a-f]+)\b/gi, (_, h) => String(parseInt(h, 16)))
    .replace(/\b0x([0-9a-f]+)\b/gi, (_, h) => String(parseInt(h, 16)))
    .replace(/\b([0-9][0-9a-f]*)h\b/gi, (_, h) => String(parseInt(h, 16)))
    .replace(/(^|[^\w)\s]|\s)%([01]+)\b/g, (_, p, b) => p + String(parseInt(b, 2)))
    .replace(/\b0b([01]+)\b/gi, (_, b) => String(parseInt(b, 2)))
    .replace(/\b([01]+)b\b/gi, (_, b) => String(parseInt(b, 2)));
  let unknown = false;
  s = s.replace(/[A-Za-z_.@][\w.@]*/g, (name) => {
    if (name in symbols) return String(symbols[name]);
    unknown = true; return "0";
  });
  if (unknown) return null;
  try {
    let v = compile(s)({});
    if (!Number.isFinite(v)) return null;
    v = Math.trunc(v);
    if (part === "<") v &= 0xFF; else if (part === ">") v = (v >> 8) & 0xFF; else if (part === "^") v = (v >> 16) & 0xFF;
    return v;
  } catch { return null; }
}

// ca65 / Z80-style lines: optional labels with colons, directives start with a dot.
function parseColonLine(raw) {
  let t = stripComment(raw).trim();
  for (let k = 0; k < 4; k++) {
    const m = /^([A-Za-z_.@][\w.@]*|@?\d+|:)\s*:(?!=)\s*/.exec(t);
    if (!m) break;
    t = t.slice(m[0].length);
  }
  if (!t) return { kind: raw.trim() ? "skip" : "blank" };
  if (/^[.#]/.test(t)) return { kind: "skip", directive: t };
  if (/^[A-Za-z_.@][\w.@]*\s*(=|:=|\bequ\b|\.set\b|\.equ\b)/i.test(t)) return { kind: "skip" };
  const m = /^([A-Za-z][\w.]*)\s*(.*)$/.exec(t);
  if (!m) return { kind: "skip" };
  return { kind: "ins", mn: m[1], ops: m[2].trim() };
}

// ------------------------------------------------------------------------- 6502 and 65C816

// Timing specs: base cycles and flags.
//  6502:   P +1 across a page, B branch: +1 taken, +1 more across a page
//  65C816: M +1 if m=0 (16-bit A), X +1 if x=0, D +1 if the direct page register's low byte is
//          not 0, P +1 across a page or if x=0, R +2 if m=0 (read-modify-write), B branch +1 taken
//          (+1 across a page in emulation mode), b +1 across a page in emulation mode, E +1 in
//          native mode
function specTable(groups) {
  const t = {};
  for (const [mns, spec] of groups) {
    const modes = {};
    for (const p of spec.split(/\s+/)) { const [m, v] = p.split(":"); modes[m] = v; }
    for (const mn of mns.split(" ")) t[mn] = { ...(t[mn] || {}), ...modes };
  }
  return t;
}

const T6502 = specTable([
  ["adc and cmp eor lda ora sbc", "imm:2 dp:3 dpx:4 abs:4 absx:4P absy:4P indx:6 indy:5P"],
  ["sta", "dp:3 dpx:4 abs:4 absx:5 absy:5 indx:6 indy:6"],
  ["ldx", "imm:2 dp:3 dpy:4 abs:4 absy:4P"], ["ldy", "imm:2 dp:3 dpx:4 abs:4 absx:4P"],
  ["stx", "dp:3 dpy:4 abs:4"], ["sty", "dp:3 dpx:4 abs:4"],
  ["cpx cpy", "imm:2 dp:3 abs:4"], ["bit", "dp:3 abs:4"],
  ["asl lsr rol ror", "acc:2 imp:2 dp:5 dpx:6 abs:6 absx:7"], ["inc dec", "dp:5 dpx:6 abs:6 absx:7"],
  ["clc cld cli clv dex dey inx iny nop sec sed sei tax tay tsx txa txs tya", "imp:2"],
  ["pha php", "imp:3"], ["pla plp", "imp:4"],
  ["jmp", "abs:3 absind:5"], ["jsr", "abs:6"], ["rts rti", "imp:6"], ["brk", "imp:7 imm:7"],
  ["bcc bcs beq bmi bne bpl bvc bvs", "rel:2B"],
]);

const T65816 = specTable([
  ["adc and cmp eor lda ora sbc", "imm:2M abs:4M long:5M dp:3MD ind:5MD indl:6MD absx:4MP longx:5M absy:4MP dpx:4MD indx:6MD indy:5MDP indly:6MD sr:4M sry:7M"],
  ["sta", "abs:4M long:5M dp:3MD ind:5MD indl:6MD absx:5M longx:5M absy:5M dpx:4MD indx:6MD indy:6MD indly:6MD sr:4M sry:7M"],
  ["bit", "imm:2M abs:4M dp:3MD absx:4MP dpx:4MD"],
  ["ldx", "imm:2X abs:4X dp:3XD absy:4XP dpy:4XD"], ["ldy", "imm:2X abs:4X dp:3XD absx:4XP dpx:4XD"],
  ["cpx cpy", "imm:2X abs:4X dp:3XD"],
  ["stx", "abs:4X dp:3XD dpy:4XD"], ["sty", "abs:4X dp:3XD dpx:4XD"],
  ["stz", "abs:4M absx:5M dp:3MD dpx:4MD"],
  ["asl lsr rol ror inc dec", "acc:2 imp:2 abs:6R absx:7R dp:5RD dpx:6RD"],
  ["ina dea", "imp:2"],
  ["trb tsb", "abs:6R dp:5RD"],
  ["clc cld cli clv dex dey inx iny nop sec sed sei tax tay tsx txa txs tya tcd tcs tdc tsc txy tyx xce", "imp:2"],
  ["wdm", "imp:2 imm:2 dp:2"], ["xba swa", "imp:3"], ["wai stp", "imp:3"],
  ["pha", "imp:3M"], ["phx phy", "imp:3X"], ["php phb phk", "imp:3"], ["phd", "imp:4"],
  ["pla", "imp:4M"], ["plx ply", "imp:4X"], ["plp plb", "imp:4"], ["pld", "imp:5"],
  ["pea", "imm:5 abs:5 dp:5"], ["pei", "ind:6D dp:6D"], ["per", "rel:6 abs:6 dp:6"],
  ["jmp", "abs:3 long:4 absind:5 absindx:6 absindl:6"], ["jml", "long:4 abs:4 absindl:6"],
  ["jsr", "abs:6 absindx:8 long:8"], ["jsl", "long:8 abs:8"],
  ["rts rtl", "imp:6"], ["rti", "imp:6E"], ["brk cop", "imp:7E imm:7E dp:7E"],
  ["bcc bcs beq bmi bne bpl bvc bvs blt bge", "rel:2B"], ["bra", "rel:3b"], ["brl", "rel:4"],
  ["rep sep", "imm:3"], ["mvn mvp", "block:7"],
]);
const BRANCH65 = /^(bcc|bcs|beq|bmi|bne|bpl|bvc|bvs|bra|brl|blt|bge|per)$/;

function mode65(mn, ops, cpu, len, symbols) {
  // the addressing mode and the operand expression whose size decides dp / abs / long
  let force = null;
  const sm = /^(\w+)\.([bwlz])$/i.exec(mn);
  if (sm) { mn = sm[1]; force = { b: "d", z: "d", w: "a", l: "l" }[sm[2].toLowerCase()]; }
  mn = mn.toLowerCase();
  const o = ops.map((x) => x.trim());
  const lo = o.map((x) => x.toLowerCase());
  let mode, expr = null;
  if (!o.length) mode = "imp";
  else if (BRANCH65.test(mn)) { mode = "rel"; }
  else if (o.length === 1 && lo[0] === "a") mode = "acc";
  else if (o[0][0] === "#") { mode = "imm"; }
  else if (mn === "mvn" || mn === "mvp") mode = "block";
  else if (o.length === 1 && /^\(.*\)$/.test(o[0])) {
    const inner = splitOps(o[0].slice(1, -1));
    if (inner.length === 2 && inner[1].toLowerCase() === "x") { mode = "indx"; expr = inner[0]; }
    else { mode = "ind"; expr = inner[0]; }
  } else if (o.length === 2 && /^\(.*\)$/.test(o[0]) && lo[1] === "y") {
    const inner = splitOps(o[0].slice(1, -1));
    if (inner.length === 2 && inner[1].toLowerCase() === "s") { mode = "sry"; } else { mode = "indy"; expr = inner[0]; }
  } else if (/^\[.*\]$/.test(o[0])) { mode = o.length === 2 && lo[1] === "y" ? "indly" : "indl"; expr = o[0].slice(1, -1); }
  else if (o.length === 2 && lo[1] === "s") mode = "sr";
  else if (o.length === 2 && lo[1] === "x") { mode = "dirx"; expr = o[0]; }
  else if (o.length === 2 && lo[1] === "y") { mode = "diry"; expr = o[0]; }
  else if (o.length === 1) { mode = "dir"; expr = o[0]; }
  else return { mn, mode: null };

  let note = "";
  const jumpy = /^(jmp|jml|jsr|jsl)$/.test(mn);
  if (jumpy && mode === "ind") return { mn, mode: "absind" };
  if (jumpy && mode === "indx") return { mn, mode: "absindx" };
  if (jumpy && mode === "indl") return { mn, mode: "absindl" };
  if (mode === "dir" || mode === "dirx" || mode === "diry") {
    let size = force;
    const pm = /^([zaf]):\s*(.*)$/i.exec(expr);
    if (pm) { size = { z: "d", a: "a", f: "l" }[pm[1].toLowerCase()]; expr = pm[2]; }
    if (!size && len) size = len === 2 ? "d" : len === 3 ? "a" : len === 4 ? "l" : null;
    if (!size && !jumpy) {
      const v = evalOperand(expr, symbols);
      if (v !== null) size = v < 0x100 ? "d" : v < 0x10000 || cpu === "6502" ? "a" : "l";
    }
    if (!size) { size = jumpy && (mn === "jml" || mn === "jsl") ? "l" : "a"; if (!jumpy) note = "size assumed absolute"; }
    if (cpu === "6502" && size === "l") size = "a";
    const base = { dir: ["dp", "abs", "long"], dirx: ["dpx", "absx", "longx"], diry: ["dpy", "absy", "absy"] }[mode];
    mode = base[{ d: 0, a: 1, l: 2 }[size]];
  }
  return { mn, mode, note };
}

const PROMOTE = { dp: "abs", abs: "long", dpx: "absx", absx: "longx", dpy: "absy", ind: "absind", rel: "abs" };

function cost65(cpu, mn, mode, st, len) {
  const table = cpu === "6502" ? T6502 : T65816;
  const t = table[mn];
  if (!t) return null;
  let m = mode, spec = t[m];
  while (!spec && PROMOTE[m]) { m = PROMOTE[m]; spec = t[m]; }
  if (!spec) return null;
  const [, base, flags] = /^(\d+)(\w*)$/.exec(spec);
  let min = +base, max = +base;
  const notes = [];
  const m16 = !st.emulation && (mode === "imm" && flags.includes("M") && len ? len === 3 : st.m16);
  const x16 = !st.emulation && (mode === "imm" && flags.includes("X") && len ? len === 3 : st.x16);
  for (const f of flags) {
    if (cpu === "6502") {
      if (f === "P") { max += 1; notes.push("+1 across a page"); }
      if (f === "B") { max += 2; notes.push("+1 taken, +1 more across a page"); }
      continue;
    }
    if (f === "M" && m16) { min++; max++; }
    if (f === "X" && x16) { min++; max++; }
    if (f === "D" && !st.dpAligned) { min++; max++; }
    if (f === "R" && m16) { min += 2; max += 2; }
    if (f === "P") { if (x16) { min++; max++; } else { max++; notes.push("+1 across a page"); } }
    if (f === "B") { max += st.emulation ? 2 : 1; notes.push(st.emulation ? "+1 taken, +1 across a page" : "+1 taken"); }
    if (f === "b" && st.emulation) { max++; notes.push("+1 across a page"); }
    if (f === "E" && !st.emulation) { min++; max++; }
  }
  if (mn === "mvn" || mn === "mvp") notes.push("per byte moved (C+1 bytes)");
  if (cpu === "65816" && /M|R/.test(flags) && mode !== "imp") notes.push(m16 ? "16-bit A" : "8-bit A");
  else if (cpu === "65816" && /X/.test(flags)) notes.push(x16 ? "16-bit X/Y" : "8-bit X/Y");
  return c(min, max, notes.join(", "));
}

function analyze65(cpu) {
  return (p, st, len, symbols) => {
    const { mn, mode, note } = mode65(p.mn, splitOps(p.ops), cpu, len, symbols);
    if (!mode) return null;
    const r = cost65(cpu, mn, mode, st, len);
    if (!r) return null;
    if (note) r.note = r.note ? `${r.note}; ${note}` : note;
    if (cpu === "65816" && (mn === "rep" || mn === "sep")) {
      const v = evalOperand(splitOps(p.ops)[0].slice(1), symbols);
      if (v !== null) {
        if (v & 0x20) st.m16 = mn === "rep";
        if (v & 0x10) st.x16 = mn === "rep";
      }
    }
    if (cpu === "65816" && mn === "xce") r.note = "mode switch: set the options to match";
    return r;
  };
}

// 65C816 width directives seen in the text
function directive65(d, st) {
  const t = d.toLowerCase();
  if (/^\.a8\b/.test(t) || /^\.accu\s+8/.test(t)) st.m16 = false;
  if (/^\.a16\b/.test(t) || /^\.accu\s+16/.test(t)) st.m16 = true;
  if (/^\.i8\b/.test(t) || /^\.index\s+8/.test(t)) st.x16 = false;
  if (/^\.i16\b/.test(t) || /^\.index\s+16/.test(t)) st.x16 = true;
}

// --------------------------------------------------------------------------- Z80 and LR35902

function classZ80(op, gb) {
  const o = op.replace(/\s+/g, "").toLowerCase().replace(/^\[(.*)\]$/, "($1)");
  if (["a", "b", "d", "e", "h", "l"].includes(o)) return [o, "r"];
  if (o === "c") return ["c", "r", "cc"];
  if (!gb && /^(ixh|ixl|iyh|iyl|hx|lx|hy|ly|xh|xl|yh|yl)$/.test(o)) return ["rx"];
  if (!gb && (o === "i" || o === "r")) return ["ir"];
  if (o === "(hl)") return ["hlm"];
  if (gb && /^\(hl[+-id]\)$|^\(hl(i|d)\)$/.test(o)) return ["hlim"];
  if (!gb && /^\(i[xy]([+-].*)?\)$/.test(o)) return ["xm"];
  if (o === "(bc)" || o === "(de)") return ["bcm"];
  if (o === "(sp)") return ["spm"];
  if (o === "(c)") return ["cm"];
  if (gb && /^\((\$ff00|0xff00|ff00h|65280)\+c\)$/.test(o)) return ["cm"];
  if (gb && /^\((\$ff00|0xff00|ff00h|65280)\+.*\)$/.test(o)) return ["hm"];
  if (o === "bc" || o === "de") return [o, "rr", "qq"];
  if (o === "hl") return ["hl", "rr", "qq"];
  if (o === "sp") return ["sp", "rr"];
  if (o === "af") return ["af", "qq"];
  if (o === "af'") return ["afx"];
  if (!gb && (o === "ix" || o === "iy")) return ["x"];
  if (/^(nz|z|nc|po|pe|p|m)$/.test(o) && (!gb || /^(nz|z|nc)$/.test(o))) return ["cc"];
  if (gb && /^sp[+-]/.test(o)) return ["spe"];
  if (/^\(.*\)$/.test(o) && balanced(o.slice(1, -1))) return ["nm"];
  return ["n"];
}
function balanced(s) { let d = 0; for (const ch of s) { if (ch === "(") d++; if (ch === ")" && --d < 0) return false; } return d === 0; }

function z80Table() {
  const t = {
    "ld r,r": 4, "ld r,n": 7, "ld r,hlm": 7, "ld r,xm": 19, "ld hlm,r": 7, "ld xm,r": 19, "ld hlm,n": 10, "ld xm,n": 19,
    "ld a,bcm": 7, "ld a,nm": 13, "ld bcm,a": 7, "ld nm,a": 13, "ld a,ir": 9, "ld ir,a": 9,
    "ld rx,rx": 8, "ld rx,r": 8, "ld r,rx": 8, "ld rx,n": 11,
    "ld rr,n": 10, "ld x,n": 14, "ld hl,nm": 16, "ld rr,nm": 20, "ld x,nm": 20, "ld nm,hl": 16, "ld nm,rr": 20, "ld nm,x": 20,
    "ld sp,hl": 6, "ld sp,x": 10,
    "push qq": 11, "push x": 15, "pop qq": 10, "pop x": 14,
    "ex de,hl": 4, "ex af,afx": 4, "exx": 4, "ex spm,hl": 19, "ex spm,x": 23,
    "ldi": 16, "ldd": 16, "cpi": 16, "cpd": 16, "ldir": [21, 16], "lddr": [21, 16], "cpir": [21, 16], "cpdr": [21, 16],
    "add hl,rr": 11, "adc hl,rr": 15, "sbc hl,rr": 15, "add x,rr": 15, "add x,x": 15,
    "inc r": 4, "inc hlm": 11, "inc xm": 23, "inc rr": 6, "inc x": 10, "inc rx": 8,
    "daa": 4, "cpl": 4, "ccf": 4, "scf": 4, "nop": 4, "halt": 4, "di": 4, "ei": 4, "neg": 8, "im n": 8,
    "rlca": 4, "rla": 4, "rrca": 4, "rra": 4, "rld": 18, "rrd": 18,
    "bit n,r": 8, "bit n,hlm": 12, "bit n,xm": 20,
    "jp n": 10, "jp cc,n": 10, "jp hlm": 4, "jp hl": 4, "jp xm": 8, "jp x": 8,
    "jr n": 12, "jr cc,n": [12, 7], "djnz n": [13, 8],
    "call n": 17, "call cc,n": [17, 10], "ret": 10, "ret cc": [11, 5], "reti": 14, "retn": 14, "rst n": 11,
    "in a,nm": 11, "in r,cm": 12, "in cm": 12, "out nm,a": 11, "out cm,r": 12, "out cm,n": 12,
    "ini": 16, "ind": 16, "outi": 16, "outd": 16, "inir": [21, 16], "indr": [21, 16], "otir": [21, 16], "otdr": [21, 16],
  };
  for (const k of Object.keys(t)) if (k.startsWith("inc ")) t["dec " + k.slice(4)] = t[k];
  for (const op of ["add", "adc", "sub", "sbc", "and", "xor", "or", "cp"]) {
    for (const [cls, v] of [["r", 4], ["n", 7], ["hlm", 7], ["xm", 19], ["rx", 8]]) { t[`${op} ${cls}`] = v; t[`${op} a,${cls}`] = v; }
  }
  for (const op of ["rlc", "rl", "rrc", "rr", "sla", "sra", "srl", "sll", "sl1"]) { t[`${op} r`] = 8; t[`${op} hlm`] = 15; t[`${op} xm`] = 23; }
  for (const op of ["set", "res"]) { t[`${op} n,r`] = 8; t[`${op} n,hlm`] = 15; t[`${op} n,xm`] = 23; }
  return t;
}

function gbTable() {
  const t = {
    "ld r,r": 1, "ld r,n": 2, "ld r,hlm": 2, "ld hlm,r": 2, "ld hlm,n": 3, "ld a,bcm": 2, "ld bcm,a": 2,
    "ld a,nm": 4, "ld nm,a": 4, "ld a,cm": 2, "ld cm,a": 2, "ld a,hlim": 2, "ld hlim,a": 2, "ld a,hm": 3, "ld hm,a": 3,
    "ldh a,nm": 3, "ldh nm,a": 3, "ldh a,hm": 3, "ldh hm,a": 3, "ldh a,cm": 2, "ldh cm,a": 2,
    "ldi a,hlm": 2, "ldd a,hlm": 2, "ldi hlm,a": 2, "ldd hlm,a": 2,
    "ld rr,n": 3, "ld nm,sp": 5, "ld sp,hl": 2, "ld hl,spe": 3, "ldhl sp,n": 3, "push qq": 4, "pop qq": 3,
    "inc r": 1, "inc hlm": 3, "inc rr": 2, "add hl,rr": 2, "add sp,n": 4,
    "daa": 1, "cpl": 1, "ccf": 1, "scf": 1, "nop": 1, "halt": 1, "stop": 1, "stop n": 1, "di": 1, "ei": 1,
    "rlca": 1, "rla": 1, "rrca": 1, "rra": 1,
    "bit n,r": 2, "bit n,hlm": 3,
    "jp n": 4, "jp cc,n": [4, 3], "jp hlm": 1, "jp hl": 1, "jr n": 3, "jr cc,n": [3, 2],
    "call n": 6, "call cc,n": [6, 3], "ret": 4, "ret cc": [5, 2], "reti": 4, "rst n": 4,
  };
  for (const k of Object.keys(t)) if (k.startsWith("inc ")) t["dec " + k.slice(4)] = t[k];
  for (const op of ["add", "adc", "sub", "sbc", "and", "xor", "or", "cp"]) {
    for (const [cls, v] of [["r", 1], ["n", 2], ["hlm", 2]]) { t[`${op} ${cls}`] = v; t[`${op} a,${cls}`] = v; }
  }
  for (const op of ["rlc", "rl", "rrc", "rr", "sla", "sra", "srl", "swap"]) { t[`${op} r`] = 2; t[`${op} hlm`] = 4; }
  for (const op of ["set", "res"]) { t[`${op} n,r`] = 2; t[`${op} n,hlm`] = 4; }
  return t;
}
const TZ80 = z80Table(), TGB = gbTable();

function product(lists) {
  return lists.reduce((acc, l) => acc.flatMap((a) => l.map((b) => [...a, b])), [[]]);
}

function analyzeZ80(gb) {
  const table = gb ? TGB : TZ80;
  return (p) => {
    const mn = p.mn.toLowerCase();
    const ops = splitOps(p.ops);
    if (!ops.length) {
      const v = table[mn];
      return v === undefined ? null : Array.isArray(v) ? c(v[1], v[0], "repeats while BC ≠ 0: first figure per repeat") : c(v);
    }
    for (const combo of product(ops.map((o) => classZ80(o, gb)))) {
      const v = table[`${mn} ${combo.join(",")}`];
      if (v === undefined) continue;
      if (Array.isArray(v)) return c(v[1], v[0], mn === "djnz" ? "taken / falls through" : "condition true / false");
      return c(v);
    }
    return null;
  };
}

// ------------------------------------------------------------------------------------ SPC700

function classSpc(op) {
  const o = op.replace(/\s+/g, "").toLowerCase();
  if (["a", "x", "y", "psw"].includes(o)) return [o, "r"];
  if (["ya", "sp", "c"].includes(o)) return [o];
  if (o[0] === "#") return ["imm"];
  if (o === "(x)") return ["xm"];
  if (o === "(x)+") return ["xpm"];
  if (o === "(y)") return ["ym"];
  if (/^\[!.*\+x\]$/.test(o)) return ["jind"];
  if (/^\[.*\+x\]$/.test(o)) return ["idx"];
  if (/^\[.*\]\+y$/.test(o)) return ["idy"];
  if (/^\/.*\.[0-7]$/.test(o)) return ["nmbit"];
  if (/^[^[(]*\.[0-7]$/.test(o)) return ["mbit"];
  if (/^!.*\+x$/.test(o)) return ["absx"];
  if (/^!.*\+y$/.test(o)) return ["absy"];
  if (o[0] === "!") return ["abs"];
  if (/\+x$/.test(o)) return ["dpx"];
  if (/\+y$/.test(o)) return ["dpy"];
  return ["dp", "rel"];
}

function spcTable() {
  const t = {
    "mov a,imm": 2, "mov a,xm": 3, "mov a,xpm": 4, "mov a,dp": 3, "mov a,dpx": 4, "mov a,abs": 4, "mov a,absx": 5, "mov a,absy": 5,
    "mov a,idx": 6, "mov a,idy": 6, "mov x,imm": 2, "mov x,dp": 3, "mov x,dpy": 4, "mov x,abs": 4,
    "mov y,imm": 2, "mov y,dp": 3, "mov y,dpx": 4, "mov y,abs": 4,
    "mov xm,a": 4, "mov xpm,a": 4, "mov dp,a": 4, "mov dpx,a": 5, "mov abs,a": 5, "mov absx,a": 6, "mov absy,a": 6,
    "mov idx,a": 7, "mov idy,a": 7, "mov dp,x": 4, "mov dpy,x": 5, "mov abs,x": 5, "mov dp,y": 4, "mov dpx,y": 5, "mov abs,y": 5,
    "mov a,x": 2, "mov a,y": 2, "mov x,a": 2, "mov y,a": 2, "mov x,sp": 2, "mov sp,x": 2, "mov dp,dp": 5, "mov dp,imm": 5,
    "cmp x,imm": 2, "cmp x,dp": 3, "cmp x,abs": 4, "cmp y,imm": 2, "cmp y,dp": 3, "cmp y,abs": 4,
    "inc x": 2, "inc y": 2, "dec x": 2, "dec y": 2,
    "addw ya,dp": 5, "subw ya,dp": 5, "cmpw ya,dp": 4, "incw dp": 6, "decw dp": 6, "movw ya,dp": 5, "movw dp,ya": 5,
    "mul ya": 9, "div ya,x": 12, "daa a": 3, "das a": 3, "daa": 3, "das": 3, "xcn a": 5, "xcn": 5,
    "bra rel": 4, "cbne dp,rel": [7, 5], "cbne dpx,rel": [8, 6], "dbnz y,rel": [6, 4], "dbnz dp,rel": [7, 5],
    "bbs mbit,rel": [7, 5], "bbc mbit,rel": [7, 5],
    "jmp abs": 3, "jmp dp": 3, "jmp jind": 6, "call abs": 8, "call dp": 8, "pcall dp": 6, "tcall dp": 8, "brk": 8, "ret": 5, "reti": 6,
    "push r": 4, "pop r": 4,
    "set1 mbit": 4, "clr1 mbit": 4, "tset1 abs": 6, "tclr1 abs": 6,
    "and1 c,mbit": 4, "and1 c,nmbit": 4, "or1 c,mbit": 5, "or1 c,nmbit": 5, "eor1 c,mbit": 5, "not1 mbit": 5,
    "mov1 c,mbit": 4, "mov1 mbit,c": 6,
    "clrc": 2, "setc": 2, "notc": 3, "clrv": 2, "clrp": 2, "setp": 2, "ei": 3, "di": 3, "nop": 2, "sleep": 3, "stop": 3,
  };
  for (const op of ["adc", "sbc", "cmp", "and", "or", "eor"]) {
    Object.assign(t, { [`${op} a,imm`]: 2, [`${op} a,xm`]: 3, [`${op} a,dp`]: 3, [`${op} a,dpx`]: 4, [`${op} a,abs`]: 4, [`${op} a,absx`]: 5,
      [`${op} a,absy`]: 5, [`${op} a,idx`]: 6, [`${op} a,idy`]: 6, [`${op} xm,ym`]: 5, [`${op} dp,dp`]: 6, [`${op} dp,imm`]: 5 });
  }
  for (const op of ["asl", "lsr", "rol", "ror", "inc", "dec"]) Object.assign(t, { [`${op} a`]: 2, [`${op} dp`]: 4, [`${op} dpx`]: 5, [`${op} abs`]: 5 });
  for (const b of ["bpl", "bmi", "bvc", "bvs", "bcc", "bcs", "bne", "beq"]) t[`${b} rel`] = [4, 2];
  return t;
}
const TSPC = spcTable();

function analyzeSpc(p, st, len) {
  let mn = p.mn.toLowerCase();
  let ops = splitOps(p.ops);
  // bbs0..bbs7 dp,rel / set0..set7 dp (the bit in the mnemonic) are the same instructions
  let bitInName = false;
  const bm = /^(bbs|bbc|set|clr)([0-7])$/.exec(mn);
  if (bm) { mn = bm[1] === "set" ? "set1" : bm[1] === "clr" ? "clr1" : bm[1]; bitInName = true; }
  if (!ops.length) { const v = TSPC[mn]; return v === undefined ? null : c(v); }
  const classes = ops.map((o, i) => {
    let cl = classSpc(o);
    if (bitInName && i === 0) cl = ["mbit"];
    // a plain operand assembled as 3 bytes was absolute
    if (cl[0] === "dp" && len === 3 && ops.length === 2 && i === 1 && !/^(cbne|dbnz|bbs|bbc)$/.test(mn) && /^(mov|adc|sbc|cmp|and|or|eor)$/.test(mn)) cl = ["abs", "dp"];
    return cl;
  });
  for (const combo of product(classes)) {
    const v = TSPC[`${mn} ${combo.join(",")}`];
    if (v === undefined) continue;
    return Array.isArray(v) ? c(v[1], v[0], "branch taken / not taken") : c(v);
  }
  void st;
  return null;
}

// ------------------------------------------------------------------------------------- 68000

// 68000 effective-address calculation times (byte/word, long), Motorola table 8-1
const EA68 = { dn: [0, 0], an: [0, 0], ind: [4, 8], postinc: [4, 8], predec: [6, 10], disp: [8, 12], idx: [10, 14],
  absw: [8, 12], absl: [12, 16], pcdisp: [8, 12], pcidx: [10, 14], imm: [4, 8] };
// MOVE destination times (no extra 2 cycles for -(An) as a destination)
const DST68 = { dn: [0, 0], an: [0, 0], ind: [4, 8], postinc: [4, 8], predec: [4, 8], disp: [8, 12], idx: [10, 14], absw: [8, 12], absl: [12, 16] };

const REG68 = "(?:d[0-7]|a[0-7]|sp|fp)";
function class68(op, symbols) {
  const o = op.replace(/\s+/g, "").toLowerCase();
  if (/^d[0-7]$/.test(o)) return "dn";
  if (/^(a[0-7]|sp|fp)$/.test(o)) return "an";
  if (o === "sr" || o === "ccr" || o === "usp") return o;
  if (o[0] === "#") return "imm";
  if (new RegExp(`^\\(${REG68}\\)$`).test(o)) return "ind";
  if (new RegExp(`^\\(${REG68}\\)\\+$`).test(o)) return "postinc";
  if (new RegExp(`^-\\(${REG68}\\)$`).test(o)) return "predec";
  if (new RegExp(`^${REG68}([-/]${REG68})+$`).test(o)) return "list";
  const m = /^(.*)\(([^()]*)\)$/.exec(o);
  if (m) {
    const parts = m[2].split(",");
    const regs = parts.filter((x) => new RegExp(`^(${REG68}|pc)(\\.[wl])?(\\*[1248])?$`).test(x));
    const pc = parts.includes("pc");
    if (pc) return regs.length >= 2 ? "pcidx" : "pcdisp";
    if (regs.length >= 2) return "idx";
    if (regs.length === 1) return "disp";
  }
  if (/\.w$/.test(o)) return "absw";
  if (/\.l$/.test(o)) return "absl";
  const v = evalOperand(op.trim(), symbols);
  if (v !== null) return (v >= -0x8000 && v <= 0x7FFF) || (v >>> 0) >= 0xFFFF8000 ? "absw" : "absl";
  return "abs?";
}
const ea68 = (cl, long) => (EA68[cl] || [0, 0])[long ? 1 : 0];
const ext68 = (cl, long) => ({ disp: 2, idx: 2, absw: 2, pcdisp: 2, pcidx: 2, absl: 4, imm: long ? 4 : 2 }[cl] || 0);

const CC68 = "(t|f|hi|ls|cc|cs|ne|eq|vc|vs|pl|mi|ge|lt|gt|le|hs|lo)";
const LEA68 = { ind: 4, disp: 8, idx: 12, absw: 8, absl: 12, pcdisp: 8, pcidx: 12 };
const PEA68 = { ind: 12, disp: 16, idx: 20, absw: 16, absl: 20, pcdisp: 16, pcidx: 20 };
const JMP68 = { ind: 8, disp: 10, idx: 14, absw: 10, absl: 12, pcdisp: 10, pcidx: 14 };
const JSR68 = { ind: 16, disp: 18, idx: 22, absw: 18, absl: 20, pcdisp: 18, pcidx: 22 };
const MOVEM_EXTRA = { ind: 0, postinc: 0, predec: 0, disp: 4, idx: 6, absw: 4, absl: 8, pcdisp: 4, pcidx: 6 };

function regCount(list) {
  let n = 0;
  for (const part of list.toLowerCase().split("/")) {
    const m = /^([ad])([0-7])-([ad])([0-7])$/.exec(part);
    if (m) { const a = (m[1] === "a" ? 8 : 0) + +m[2], b = (m[3] === "a" ? 8 : 0) + +m[4]; n += Math.abs(b - a) + 1; } else n++;
  }
  return n;
}

function cost68(mn, size, cls, ops, symbols) {
  const L = size === "l";
  const [s, d] = cls;
  const mem = (x) => !["dn", "an", "imm", "sr", "ccr", "usp"].includes(x);
  const quick = (x) => { const v = evalOperand(String(x).replace(/^#/, ""), symbols); return v; };
  // the assembler's own substitutions: ADD/SUB #1..8 -> ADDQ/SUBQ, MOVE.L #-128..127,Dn -> MOVEQ
  if ((mn === "add" || mn === "sub") && s === "imm") { const v = quick(ops[0]); if (v !== null && v >= 1 && v <= 8) mn += "q"; }
  if ((mn === "move" && L && s === "imm" && d === "dn")) { const v = quick(ops[0]); if (v !== null && v >= -128 && v <= 127) mn = "moveq"; }
  if (/^(add|sub|and|or|eor|cmp)$/.test(mn) && s === "imm" && d !== "dn" && d !== "an") mn += "i";
  if (/^(add|sub|cmp)$/.test(mn) && d === "an") mn += "a";

  switch (mn) {
    case "move": case "movea":
      if (d === "sr" || d === "ccr") return c(12 + ea68(s, false));
      if (s === "sr") return c(d === "dn" ? 6 : 8 + ea68(d, false));
      if (s === "usp" || d === "usp") return c(4);
      return c(4 + ea68(s, L) + (DST68[d] || [0, 0])[L ? 1 : 0]);
    case "moveq": return c(4);
    case "add": case "sub": case "and": case "or": case "cmp": case "eor":
      if (d === "dn" && mn !== "eor") {
        if (!L) return c(4 + ea68(s, false));
        return c((mn !== "cmp" && ["dn", "an", "imm"].includes(s) ? 8 : 6) + ea68(s, true));
      }
      if (d === "dn" && mn === "eor") return c(L ? 8 : 4);
      return c((L ? 12 : 8) + ea68(d, L));
    case "adda": case "suba": return c((L ? (["dn", "an", "imm"].includes(s) ? 8 : 6) : 8) + ea68(s, L));
    case "cmpa": return c(6 + ea68(s, L));
    case "addi": case "subi": case "andi": case "ori": case "eori":
      if (d === "sr" || d === "ccr") return c(20);
      if (d === "dn") return c(L ? (mn === "andi" ? 14 : 16) : 8);
      return c((L ? 20 : 12) + ea68(d, L));
    case "cmpi": return d === "dn" ? c(L ? 14 : 8) : c((L ? 12 : 8) + ea68(d, L));
    case "addq": case "subq":
      if (d === "dn") return c(L ? 8 : 4);
      if (d === "an") return c(8);
      return c((L ? 12 : 8) + ea68(d, L));
    case "addx": case "subx": return s === "dn" ? c(L ? 8 : 4) : c(L ? 30 : 18);
    case "abcd": case "sbcd": return s === "dn" ? c(6) : c(18);
    case "neg": case "negx": case "not": case "clr":
      return s === "dn" ? c(L ? 6 : 4) : c((L ? 12 : 8) + ea68(s, L));
    case "nbcd": return s === "dn" ? c(6) : c(8 + ea68(s, false));
    case "tst": return c(4 + ea68(s, L));
    case "tas": return s === "dn" ? c(4) : c(14 + ea68(s, false));
    case "cmpm": return c(L ? 20 : 12);
    case "exg": return c(6);
    case "ext": case "swap": case "nop": return c(4);
    case "link": return c(16);
    case "unlk": return c(12);
    case "trap": return c(34);
    case "trapv": return c(4, 4, "no trap");
    case "chk": return c(10 + ea68(s, false), 10 + ea68(s, false), "no trap");
    case "reset": return c(132);
    case "stop": return c(4);
    case "illegal": return c(34);
    case "rts": return c(16);
    case "rte": case "rtr": return c(20);
    case "movep": return c(L ? 24 : 16);
    case "lea": return LEA68[s] !== undefined ? c(LEA68[s]) : null;
    case "pea": return PEA68[s] !== undefined ? c(PEA68[s]) : null;
    case "jmp": return JMP68[s] !== undefined ? c(JMP68[s]) : null;
    case "jsr": return JSR68[s] !== undefined ? c(JSR68[s]) : null;
    case "mulu": return c(38 + ea68(s, false), 70 + ea68(s, false), "38 + 2 per 1 bit in the source");
    case "muls": return c(38 + ea68(s, false), 70 + ea68(s, false), "38 + 2 per 01/10 bit pair in the source");
    case "divu": return c(76 + ea68(s, false), 140 + ea68(s, false), "depends on the operands");
    case "divs": return c(120 + ea68(s, false), 158 + ea68(s, false), "depends on the operands");
    case "btst": case "bchg": case "bset": case "bclr": {
      const stat = s === "imm";
      if (d === "dn") {
        const t = { btst: [6, 10], bchg: [8, 12], bset: [8, 12], bclr: [10, 14] }[mn];
        return c(t[stat ? 1 : 0]);
      }
      const base = mn === "btst" ? (stat ? 8 : 4) : stat ? 12 : 8;
      return c(base + ea68(d, false));
    }
    case "movem": {
      const toMem = s === "list" || s === "dn" || s === "an";
      const list = toMem ? ops[0] : ops[1];
      const ea = toMem ? d : s;
      if (MOVEM_EXTRA[ea] === undefined) return null;
      const n = regCount(list.replace(/\s+/g, ""));
      return c((toMem ? 8 : 12) + (L ? 8 : 4) * n + MOVEM_EXTRA[ea], undefined, `${n} register${n === 1 ? "" : "s"}`);
    }
  }
  if (/^(asl|asr|lsl|lsr|rol|ror|roxl|roxr)$/.test(mn)) {
    if (cls.length === 1 && mem(s)) return c(8 + ea68(s, false));
    if (cls.length === 1) return c(L ? 10 : 8);
    if (s === "imm") { const n = quick(ops[0]) ?? 8; return c((L ? 8 : 6) + 2 * n); }
    return c(L ? 8 : 6, (L ? 8 : 6) + 2 * 63, "+2 per bit shifted (count mod 64)");
  }
  if (new RegExp(`^s${CC68}$`).test(mn)) return d === undefined && s === "dn" ? c(4, 6, "6 if the condition is true") : c(8 + ea68(s, false));
  return null;
}

function analyze68(p, st, len, symbols) {
  let mn = p.mn.toLowerCase(), size = "w", explicit = null;
  const m = /^(\w+)\.([bwls])$/.exec(mn);
  if (m) { mn = m[1]; explicit = m[2]; size = m[2] === "s" ? "b" : m[2]; }
  if (/^(moveq|lea|pea|exg)$/.test(mn)) size = "l";
  const ops = splitOps(p.ops);
  if (mn === "bra" || mn === "bsr" || new RegExp(`^b${CC68}$`).test(mn)) {
    const short = explicit === "s" || explicit === "b" || (!explicit && len === 2);
    const word = explicit === "w" || (!explicit && len === 4);
    if (mn === "bra") return c(10);
    if (mn === "bsr") return c(18);
    if (short) return c(8, 10, "taken / not taken");
    if (word) return c(10, 12, "taken: 10, not taken: 12");
    return c(8, 12, "taken: 10, not taken: 8 (short) or 12 (word)");
  }
  if (new RegExp(`^db${CC68}$`).test(mn) || mn === "dbra") return c(10, 14, "10 looping, 14 when the counter runs out, 12 if the condition is true");
  let cls = ops.map((o) => class68(o, symbols));
  // absolute addresses whose size the source does not say: let the assembled length decide
  const amb = cls.map((x, i) => (x === "abs?" ? i : -1)).filter((i) => i >= 0);
  let note = "";
  if (amb.length) {
    const L = size === "l";
    const quickImm = /^(moveq|addq|subq|asl|asr|lsl|lsr|rol|ror|roxl|roxr|trap)$/.test(mn);
    const bitStatic = /^(btst|bchg|bset|bclr)$/.test(mn);
    const lenOf = (cl) => 2 + cl.reduce((a, x) => a + (x === "imm" ? (quickImm ? 0 : bitStatic ? 2 : ext68(x, L)) : ext68(x, L)), 0) + (mn === "movem" ? 2 : 0);
    let chosen = null;
    for (const combo of product(amb.map(() => ["absw", "absl"]))) {
      const t = cls.slice(); amb.forEach((i, k) => { t[i] = combo[k]; });
      if (len && lenOf(t) === len) { chosen = t; break; }
    }
    if (!chosen) { chosen = cls.map((x) => (x === "abs?" ? "absl" : x)); note = "address size assumed long"; }
    cls = chosen;
  }
  const r = cost68(mn, size, cls, ops, symbols);
  if (r && note) r.note = r.note ? `${r.note}; ${note}` : note;
  void st;
  return r;
}

// -------------------------------------------------------------------------------------- 8086

const R8 = /^(al|cl|dl|bl|ah|ch|dh|bh)$/, R16 = /^(ax|cx|dx|bx|sp|bp|si|di)$/, SREG = /^(es|cs|ss|ds)$/;

// effective-address time (8086 manual table 2-20) and whether a segment override is there (+2)
function ea86(inner) {
  let t = inner.toLowerCase().replace(/\s+/g, "");
  let seg = 0;
  const sm = /^(es|cs|ss|ds):/.exec(t);
  if (sm) { seg = 2; t = t.slice(3); }
  const terms = t.split(/(?=[+-])/).map((x) => x.replace(/^\+/, ""));
  const regs = terms.filter((x) => /^(bx|bp|si|di)$/.test(x));
  const disp = terms.some((x) => !/^(bx|bp|si|di)$/.test(x) && x !== "");
  const base = regs.find((r) => r === "bx" || r === "bp"), index = regs.find((r) => r === "si" || r === "di");
  let ea;
  if (!regs.length) ea = 6;
  else if (base && index) {
    const fast = (base === "bp" && index === "di") || (base === "bx" && index === "si");
    ea = (fast ? 7 : 8) + (disp ? 4 : 0);
  } else if (base === "bp" && !disp) ea = 9;               // [bp] is encoded as [bp+0]
  else ea = disp ? 9 : 5;
  return { ea: ea + seg, direct: !regs.length };
}

function class86(op) {
  let o = op.trim().toLowerCase();
  let size = null, far = false, short = false;
  for (;;) {
    const m = /^(byte|word|dword|short|near|far|ptr)\b\s*/.exec(o);
    if (!m) break;
    if (m[1] === "byte") size = 8; if (m[1] === "word") size = 16; if (m[1] === "dword") size = 32;
    if (m[1] === "far") far = true; if (m[1] === "short") short = true;
    o = o.slice(m[0].length);
  }
  let seg = null;
  const sm = /^(es|cs|ss|ds):\s*(\[.*\])$/.exec(o);
  if (sm) { seg = sm[1]; o = sm[2]; }
  if (R8.test(o)) return { k: "r", size: 8, acc: o === "al", name: o };
  if (R16.test(o)) return { k: "r", size: 16, acc: o === "ax", name: o };
  if (SREG.test(o)) return { k: "sreg", size: 16, name: o };
  if (/^\[.*\]$/.test(o)) {
    const e = ea86(o.slice(1, -1));
    return { k: "m", size, ea: e.ea + (seg ? 2 : 0), direct: e.direct, far };
  }
  return { k: "i", size, far: far || /^[^[]+:[^[]+$/.test(o), short };
}

const JCC86 = /^j(a|ae|b|be|c|e|g|ge|l|le|na|nae|nb|nbe|nc|ne|ng|nge|nl|nle|no|np|ns|nz|o|p|pe|po|s|z)$/;
const STR86 = { movs: [18, 17, 2], cmps: [22, 22, 2], scas: [15, 15, 1], lods: [12, 13, 1], stos: [11, 10, 1] };

function analyze86(p, st) {
  let mn = p.mn.toLowerCase();
  const ops = splitOps(p.ops).map(class86);
  const [a, b] = ops;
  const size = (a && a.k === "r" ? a.size : b && b.k === "r" ? b.size : null) || (a && a.size) || (b && b.size) || 16;
  const w = size === 16;
  let r = null, words = 0;                                  // words: 16-bit memory transfers (+4 each on an 8088)
  const E = (o) => (o && o.k === "m" ? o.ea : 0);
  const alu = /^(add|adc|sub|sbb|and|or|xor)$/.test(mn);
  const sm = /^(movs|cmps|scas|lods|stos)([bw])?$/.exec(mn);
  if (sm) {
    const [once, per, acc] = STR86[sm[1]];
    const wide = sm[2] ? sm[2] === "w" : w;
    words = wide ? acc : 0;
    if (p.rep) r = c(9, 9, `+${per} per repetition (CX times)`), r.per = per;
    else r = c(once);
  } else if (mn === "mov") {
    if (a.k === "r" && b.k === "r") r = c(2);
    else if (a.k === "r" && b.k === "m") { r = c(a.acc && b.direct ? 10 : 8 + E(b)); words = 1; }
    else if (a.k === "m" && b.k === "r") { r = c(b.acc && a.direct ? 10 : 9 + E(a)); words = 1; }
    else if (a.k === "r" && b.k === "i") r = c(4);
    else if (a.k === "m" && b.k === "i") { r = c(10 + E(a)); words = 1; }
    else if (a.k === "sreg" && b.k === "r") r = c(2);
    else if (a.k === "sreg" && b.k === "m") { r = c(8 + E(b)); words = 1; }
    else if (a.k === "r" && b.k === "sreg") r = c(2);
    else if (a.k === "m" && b.k === "sreg") { r = c(9 + E(a)); words = 1; }
  } else if (alu || mn === "cmp") {
    const cmp = mn === "cmp";
    if (a.k === "r" && b.k === "r") r = c(3);
    else if (a.k === "r" && b.k === "m") { r = c(9 + E(b)); words = 1; }
    else if (a.k === "m" && b.k === "r") { r = c((cmp ? 9 : 16) + E(a)); words = cmp ? 1 : 2; }
    else if (a.k === "r" && b.k === "i") r = c(4);
    else if (a.k === "m" && b.k === "i") { r = c((cmp ? 10 : 17) + E(a)); words = cmp ? 1 : 2; }
  } else if (mn === "test") {
    if (a.k === "r" && b.k === "r") r = c(3);
    else if ((a.k === "r" && b.k === "m") || (a.k === "m" && b.k === "r")) { r = c(9 + E(a) + E(b)); words = 1; }
    else if (a.k === "r" && b.k === "i") r = c(a.acc ? 4 : 5);
    else if (a.k === "m" && b.k === "i") { r = c(11 + E(a)); words = 1; }
  } else if (mn === "inc" || mn === "dec") {
    r = a.k === "r" ? c(a.size === 16 ? 2 : 3) : c(15 + E(a)); words = a.k === "m" ? 2 : 0;
  } else if (mn === "neg" || mn === "not") {
    r = a.k === "r" ? c(3) : c(16 + E(a)); words = a.k === "m" ? 2 : 0;
  } else if (/^(mul|imul|div|idiv)$/.test(mn)) {
    const t = { mul: [[70, 77], [118, 133], 6], imul: [[80, 98], [128, 154], 6], div: [[80, 90], [144, 162], 6], idiv: [[101, 112], [165, 184], 6] }[mn];
    const [lo, hi] = t[w ? 1 : 0];
    r = a.k === "m" ? c(lo + t[2] + E(a), hi + t[2] + E(a), "depends on the operands") : c(lo, hi, "depends on the operands");
    words = a.k === "m" ? 1 : 0;
  } else if (/^(rol|ror|rcl|rcr|shl|sal|shr|sar)$/.test(mn)) {
    const byCl = b && b.k === "r" && b.name === "cl";
    if (a.k === "r") r = byCl ? c(8, 8 + 4 * 31, "+4 per bit (CL)") : c(2);
    else { r = byCl ? c(20 + E(a), 20 + E(a) + 4 * 31, "+4 per bit (CL)") : c(15 + E(a)); words = 2; }
    if (b && b.k === "i") { const v = evalOperand(splitOps(p.ops)[1]); if (v !== 1) r = null; }
  } else if (mn === "push") {
    r = a.k === "r" ? c(11) : a.k === "sreg" ? c(10) : a.k === "m" ? c(16 + E(a)) : null; words = a.k === "m" ? 2 : 1;
  } else if (mn === "pop") {
    r = a.k === "r" ? c(8) : a.k === "sreg" ? c(8) : a.k === "m" ? c(17 + E(a)) : null; words = a.k === "m" ? 2 : 1;
  } else if (mn === "pushf") { r = c(10); words = 1; }
  else if (mn === "popf") { r = c(8); words = 1; }
  else if (mn === "xchg") {
    if (a.k === "r" && b.k === "r") r = c(a.acc || b.acc ? 3 : 4);
    else { r = c(17 + E(a) + E(b)); words = 2; }
  } else if (mn === "lea") r = c(2 + E(b));
  else if (mn === "lds" || mn === "les") { r = c(16 + E(b)); words = 2; }
  else if (mn === "xlat" || mn === "xlatb") r = c(11);
  else if (mn === "lahf" || mn === "sahf") r = c(4);
  else if (mn === "cbw") r = c(2);
  else if (mn === "cwd") r = c(5);
  else if (mn === "jmp") {
    if (a.k === "r") r = c(11);
    else if (a.k === "m") { r = c((a.far ? 24 : 18) + E(a)); words = a.far ? 2 : 1; }
    else r = c(15);
  } else if (JCC86.test(mn)) r = c(4, 16, "taken: 16, not taken: 4");
  else if (mn === "loop") r = c(5, 17, "taken: 17, not taken: 5");
  else if (mn === "loope" || mn === "loopz") r = c(6, 18, "taken: 18, not taken: 6");
  else if (mn === "loopne" || mn === "loopnz") r = c(5, 19, "taken: 19, not taken: 5");
  else if (mn === "jcxz") r = c(6, 18, "taken: 18, not taken: 6");
  else if (mn === "call") {
    if (a.k === "r") { r = c(16); words = 1; }
    else if (a.k === "m") { r = c((a.far ? 37 : 21) + E(a)); words = a.far ? 4 : 2; }
    else { r = c(a.far ? 28 : 19); words = a.far ? 2 : 1; }
  } else if (mn === "ret" || mn === "retn") { r = c(a ? 12 : 8); words = 1; }
  else if (mn === "retf") { r = c(a ? 17 : 18); words = 2; }
  else if (mn === "int") { const v = evalOperand(splitOps(p.ops)[0]); r = c(v === 3 ? 52 : 51); words = 5; }
  else if (mn === "int3") { r = c(52); words = 5; }
  else if (mn === "into") { r = c(4, 53, "53 if it interrupts"); }
  else if (mn === "iret") { r = c(24); words = 3; }
  else if (mn === "in") r = c(b && b.k === "r" ? 8 : 10);
  else if (mn === "out") r = c(a && a.k === "r" ? 8 : 10);
  else if (/^(clc|stc|cmc|cld|std|cli|sti|hlt)$/.test(mn)) r = c(2);
  else if (mn === "nop") r = c(3);
  else if (/^(aaa|aas|daa|das)$/.test(mn)) r = c(4);
  else if (mn === "aam") r = c(83);
  else if (mn === "aad") r = c(60);
  else if (mn === "wait") r = c(3);
  if (!r) return null;
  // stack and string words are 16-bit whatever the operand size
  const always16 = /^(push|pop|pushf|popf|call|ret|retn|retf|int|int3|iret|lds|les)$/.test(mn);
  if (st.cpu8088 && words && (w || always16)) {
    const k = 4 * words;
    r.min += k; r.max += k;
    if (r.per) r.per += sm && (sm[2] === "w" || (!sm[2] && w)) ? 4 * STR86[sm[1]][2] : 0;
    r.note = (r.note ? r.note + "; " : "") + `8088: +${k} for ${words} word transfer${words > 1 ? "s" : ""}`;
  }
  if (p.lock) { r.min += 2; r.max += 2; }
  if (p.seg) { r.min += 2; r.max += 2; }
  return r;
}

const DIR86 = /^(db|dw|dd|dq|dt|resb|resw|resd|resq|times|org|bits|cpu|align|alignb|section|segment|equ|incbin|global|extern|%\w+|struc|endstruc|istruc|iend|at)$/i;

function parse86(raw) {
  let t = stripComment(raw).trim();
  const lm = /^([A-Za-z_.@?$][\w.@?$]*)\s*:\s*/.exec(t);
  if (lm) t = t.slice(lm[0].length);
  if (!t) return { kind: raw.trim() ? "skip" : "blank" };
  let words = t.split(/\s+/);
  if (DIR86.test(words[0]) || (words[1] && DIR86.test(words[1]))) return { kind: "skip" };
  const p = { kind: "ins", rep: false, lock: false, seg: null };
  for (;;) {
    const w = (words[0] || "").toLowerCase();
    if (/^(rep|repe|repz|repne|repnz)$/.test(w)) p.rep = true;
    else if (w === "lock") p.lock = true;
    else if (SREG.test(w) && words.length > 1) p.seg = w;
    else break;
    t = t.slice(t.indexOf(words[0]) + words[0].length).trim();
    words = t.split(/\s+/);
  }
  const m = /^([A-Za-z][\w]*)\s*(.*)$/.exec(t);
  if (!m) return { kind: "skip" };
  p.mn = m[1]; p.ops = m[2];
  return p;
}

// ---------------------------------------------------------------------------------- 68000 lines

const DIR68 = /^(equ|set|=|equr|reg|dc(\.[bwlsd])?|ds(\.[bwl])?|dcb(\.[bwl])?|rs(\.[bwl])?|rsreset|rsset|macro|endm|mexit|rept|endr|if\w*|else|endc|endif|include|incbin|incdir|section|org|even|odd|cnop|align|end|xdef|xref|opt|code|data|bss|code_c|data_c|bss_c|code_f|data_f|bss_f)$/i;

const KNOWN68 = new RegExp(`^(move|movea|moveq|movem|movep|add|adda|addi|addq|addx|sub|suba|subi|subq|subx|and|andi|or|ori|eor|eori|cmp|cmpa|cmpi|cmpm|neg|negx|not|clr|tst|tas|nbcd|abcd|sbcd|exg|ext|swap|nop|link|unlk|trap|trapv|chk|reset|stop|illegal|rts|rte|rtr|lea|pea|jmp|jsr|mulu|muls|divu|divs|btst|bchg|bset|bclr|asl|asr|lsl|lsr|rol|ror|roxl|roxr|bra|bsr|b${CC68}|db${CC68}|dbra|s${CC68})$`, "i");

function parse68(raw) {
  if (/^\s*[*;]/.test(raw)) return { kind: "skip" };
  let t = stripComment(raw, { star: true });
  if (!t.trim()) return { kind: raw.trim() ? "skip" : "blank" };
  if (/^\S/.test(t)) {                                     // a label in column 1
    const m = /^\S+/.exec(t);
    // (unless it is plainly an instruction: pasted code is often not indented)
    if (/:$/.test(m[0]) || !KNOWN68.test(m[0].replace(/\.[bwls]$/i, ""))) t = t.slice(m[0].length);
  } else {
    const m = /^\s*([A-Za-z_.@][\w.@]*):/.exec(t);
    if (m) t = t.slice(m[0].length);
  }
  t = t.trim();
  if (!t) return { kind: "skip" };
  const m = /^([A-Za-z.][\w.]*)\s*(.*)$/.exec(t);
  if (!m) return { kind: "skip" };
  if (m[1][0] === "." || DIR68.test(m[1])) return { kind: "skip" };
  // the operand field ends at the first space outside brackets and quotes; the rest is a comment
  let ops = "", depth = 0, q = null;
  for (const ch of m[2]) {
    if (q) { ops += ch; if (ch === q) q = null; continue; }
    if (ch === "'" || ch === '"') { q = ch; ops += ch; continue; }
    if (ch === "(") depth++;
    if (ch === ")") depth--;
    if (/\s/.test(ch) && depth <= 0) {
      // "d0, d1" with a space after a comma is still operands
      if (/,$/.test(ops)) continue;
      break;
    }
    ops += ch;
  }
  return { kind: "ins", mn: m[1], ops };
}

// ---------------------------------------------------------------------------------- the driver

const ANALYZERS = {
  "6502": { parse: parseColonLine, analyze: analyze65("6502") },
  "65816": { parse: parseColonLine, analyze: analyze65("65816"), directive: directive65 },
  z80: { parse: parseColonLine, analyze: analyzeZ80(false) },
  lr35902: { parse: parseColonLine, analyze: analyzeZ80(true) },
  spc700: { parse: parseColonLine, analyze: analyzeSpc },
  "68000": { parse: parse68, analyze: analyze68 },
  "8086": { parse: parse86, analyze: analyze86 },
};

/** The cycle-counter key for a CPU name (as core.js names them), or null. */
export const cyclesCpuFor = (cpu) => (ANALYZERS[cpu] ? cpu : null);

/**
 * Counts the cycles of each line of `text` for `cpu`.
 * opts: m16, x16, dpAligned (default true), emulation (65C816); cpu8088 (8086);
 *       lengths: [assembled length of line i or undefined]; symbols: { name: value }.
 */
export function countCycles(text, cpu, opts = {}) {
  const a = ANALYZERS[cpu];
  if (!a) throw new Error(`no cycle table for ${cpu}`);
  const st = { m16: !!opts.m16, x16: !!opts.x16, dpAligned: opts.dpAligned !== false, emulation: !!opts.emulation, cpu8088: !!opts.cpu8088 };
  const lengths = opts.lengths || [];
  const symbols = opts.symbols || {};
  const rows = [];
  let min = 0, max = 0, unknown = 0, count = 0;
  const per = [];
  String(text).split("\n").forEach((raw, i) => {
    const p = a.parse(raw);
    const row = { n: i + 1, text: raw, kind: p.kind, min: 0, max: 0, note: "" };
    if (p.kind === "skip" && p.directive && a.directive) a.directive(p.directive, st);
    if (p.kind === "ins") {
      let r = null;
      try { r = a.analyze(p, st, lengths[i], symbols); } catch { r = null; }
      if (!r) { row.kind = "unknown"; row.note = "no timing known for this instruction"; unknown++; }
      else {
        Object.assign(row, { min: r.min, max: r.max, note: r.note || "" });
        min += r.min; max += r.max; count++;
        if (r.per) per.push(r.per);
      }
    }
    rows.push(row);
  });
  const extra = per.length ? [`+ ${per.join(" + ")} per repetition of the string instructions`] : [];
  return { rows, min, max, unknown, count, extra, unit: CYCLE_CPUS[cpu].unit, scale: CYCLE_CPUS[cpu].scale || 1, scaleUnit: CYCLE_CPUS[cpu].scaleUnit };
}

// --------------------------------------------------------------------------------- frame budgets

/**
 * What a frame gives the CPU on a console, in the units countCycles uses.
 * Returns { name, unit, rows: [{ label, cycles }], notes } or null.
 */
export function frameBudget(key, opts = {}) {
  const rows = (perLine, lines, visible, extra = []) => [
    { label: `frame (${lines} lines)`, cycles: perLine * lines },
    { label: "scanline", cycles: perLine },
    { label: `vertical blank (${lines - visible} lines)`, cycles: perLine * (lines - visible) },
    { label: `visible area (${visible} lines)`, cycles: perLine * visible },
    ...extra,
  ];
  switch (key) {
    case "nes":
      // 1.789773 MHz, 341 PPU dots a line at 3 dots a cycle, 262 lines, NMI at line 241
      return { name: "NES (NTSC 2A03, 1.79 MHz)", unit: "cycles", rows: rows(341 / 3, 262, 242), notes: "Vertical blank: the 20 lines from the NMI to the pre-render line. OAM DMA ($4014) takes 513-514 of those cycles." };
    case "snes": {
      // master clock 21.477 MHz; a CPU cycle is 6 (FastROM, registers), 8 (SlowROM, WRAM) or 12
      // (joypad registers) master clocks; a line is 1364 master clocks, 40 of them DRAM refresh
      const sp = opts.speed || 8;
      return { name: `SNES (NTSC, ${(21.477272 / sp).toFixed(2)} MHz: ${sp} master clocks a cycle)`, unit: "cycles", rows: rows((1364 - 40) / sp, 262, 225), notes: "Lines 225-261 are the vertical blank (with a 224-line display). DMA stops the CPU: 8 master clocks a byte." };
    }
    case "sms":
      return { name: "Master System (NTSC, Z80 at 3.58 MHz)", unit: "T-states", rows: rows(228, 262, 192), notes: "With the 192-line mode. The VDP accepts a VRAM write every 26-29 T-states during the display, at any speed in the vertical blank." };
    case "gameboy":
      // 4.194304 MHz clocks = 1.048576 MHz M-cycles; 456 clocks a line, 154 lines, 144 shown
      return { name: "Game Boy (4.19 MHz, in M-cycles)", unit: "M-cycles", rows: rows(114, 154, 144, [{ label: "OAM search + transfer (modes 2+3, worst)", cycles: (80 + 289) / 4 }]), notes: "One M-cycle is 4 clocks. VRAM is free in the vertical blank and in mode 0 (H-blank) of each line." };
    case "genesis":
      // 68000 at 53.693175 MHz / 7; 3420 master clocks a line
      return { name: "Mega Drive (NTSC, 68000 at 7.67 MHz)", unit: "cycles", rows: rows(3420 / 7, 262, 224), notes: "With the 224-line mode. VDP DMA from 68000 memory halts the CPU." };
    case "neogeo":
      // 68000 at 24 MHz / 2; 1536 master clocks a line
      return { name: "Neo Geo (68000 at 12 MHz)", unit: "cycles", rows: rows(768, 264, 224), notes: "The machine adds a wait to some ROM accesses. A write to VRAM has to come at least 12 cycles after the one before it, a read or a new address 16." };
    case "amiga":
      // PAL: 7.09379 MHz, a line is 227 colour clocks = 454 CPU cycles, 313 lines (non-interlaced)
      return { name: "Amiga (PAL, 68000 at 7.09 MHz)", unit: "cycles", rows: rows(454, 313, 288), notes: "Best case: chip RAM accesses wait for bitplane, copper and blitter DMA (with 5-6 bitplanes the CPU gets few slots during the display)." };
    case "dos": {
      // VGA mode 13h: 31.469 kHz lines, 449 a frame (400 shown: 200 doubled), 70 Hz
      const mhz = opts.mhz || 4.77;
      return { name: `MS-DOS PC at ${mhz} MHz, VGA mode 13h (70 Hz)`, unit: "clocks", rows: rows(mhz * 1e6 / 31469, 449, 400), notes: "Counts are 8086 clocks; later CPUs need fewer clocks for most instructions. Video memory accesses wait for the VGA." };
    }
    case "spc700":
      // the S-SMP runs at 1.024 MHz; the DSP makes a sample every 32 cycles
      return { name: "SPC700 (1.024 MHz)", unit: "cycles", rows: [
        { label: "output sample (32 kHz)", cycles: 32 },
        { label: "timer 2 tick (64 kHz)", cycles: 16 },
        { label: "timer 0/1 tick (8 kHz)", cycles: 128 },
        { label: "60 Hz frame", cycles: 1024000 / 60 },
        { label: "50 Hz frame", cycles: 1024000 / 50 },
      ], notes: "" };
  }
  return null;
}

/** The budget that fits a CPU when no console is selected. */
export const defaultBudgetFor = (cpu, console_) => console_ && frameBudget(console_) ? console_ :
  ({ "6502": "nes", "65816": "snes", z80: "sms", lr35902: "gameboy", spc700: "spc700", "68000": "genesis", "8086": "dos" }[cpu] || null);
