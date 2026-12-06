// The OCS/ECS custom chip registers (offsets from $DFF000), as hardware/custom.i names them,
// and how to write them in source for a target. No DOM.

const list = [
  ["BLTDDAT", 0x000], ["DMACONR", 0x002], ["VPOSR", 0x004], ["VHPOSR", 0x006], ["DSKDATR", 0x008],
  ["JOY0DAT", 0x00A], ["JOY1DAT", 0x00C], ["CLXDAT", 0x00E], ["ADKCONR", 0x010], ["POT0DAT", 0x012],
  ["POT1DAT", 0x014], ["POTGOR", 0x016], ["SERDATR", 0x018], ["DSKBYTR", 0x01A], ["INTENAR", 0x01C],
  ["INTREQR", 0x01E], ["DSKPTH", 0x020], ["DSKPTL", 0x022], ["DSKLEN", 0x024], ["DSKDAT", 0x026],
  ["REFPTR", 0x028], ["VPOSW", 0x02A], ["VHPOSW", 0x02C], ["COPCON", 0x02E], ["SERDAT", 0x030],
  ["SERPER", 0x032], ["POTGO", 0x034], ["JOYTEST", 0x036], ["STREQU", 0x038], ["STRVBL", 0x03A],
  ["STRHOR", 0x03C], ["STRLONG", 0x03E],
  ["BLTCON0", 0x040], ["BLTCON1", 0x042], ["BLTAFWM", 0x044], ["BLTALWM", 0x046],
  ["BLTCPTH", 0x048], ["BLTCPTL", 0x04A], ["BLTBPTH", 0x04C], ["BLTBPTL", 0x04E],
  ["BLTAPTH", 0x050], ["BLTAPTL", 0x052], ["BLTDPTH", 0x054], ["BLTDPTL", 0x056], ["BLTSIZE", 0x058],
  // BLTCON0L: the word a copper MOVE writes; custom.i (and the assembler) put it at $05B, for move.b
  ["BLTCON0L", 0x05A], ["BLTSIZV", 0x05C], ["BLTSIZH", 0x05E],
  ["BLTCMOD", 0x060], ["BLTBMOD", 0x062], ["BLTAMOD", 0x064], ["BLTDMOD", 0x066],
  ["BLTCDAT", 0x070], ["BLTBDAT", 0x072], ["BLTADAT", 0x074], ["DENISEID", 0x07C], ["DSKSYNC", 0x07E],
  ["COP1LCH", 0x080], ["COP1LCL", 0x082], ["COP2LCH", 0x084], ["COP2LCL", 0x086],
  ["COPJMP1", 0x088], ["COPJMP2", 0x08A], ["COPINS", 0x08C], ["DIWSTRT", 0x08E], ["DIWSTOP", 0x090],
  ["DDFSTRT", 0x092], ["DDFSTOP", 0x094], ["DMACON", 0x096], ["CLXCON", 0x098], ["INTENA", 0x09A],
  ["INTREQ", 0x09C], ["ADKCON", 0x09E],
];
for (let c = 0; c < 4; c++) {
  const b = 0x0A0 + c * 0x10;
  list.push([`AUD${c}LCH`, b], [`AUD${c}LCL`, b + 2], [`AUD${c}LEN`, b + 4], [`AUD${c}PER`, b + 6], [`AUD${c}VOL`, b + 8], [`AUD${c}DAT`, b + 10]);
}
for (let p = 1; p <= 6; p++) list.push([`BPL${p}PTH`, 0x0E0 + (p - 1) * 4], [`BPL${p}PTL`, 0x0E2 + (p - 1) * 4]);
list.push(["BPLCON0", 0x100], ["BPLCON1", 0x102], ["BPLCON2", 0x104], ["BPLCON3", 0x106], ["BPL1MOD", 0x108], ["BPL2MOD", 0x10A],
  ["BPLHMOD", 0x10C]);
for (let p = 1; p <= 6; p++) list.push([`BPL${p}DAT`, 0x110 + (p - 1) * 2]);
for (let s = 0; s < 8; s++) list.push([`SPR${s}PTH`, 0x120 + s * 4], [`SPR${s}PTL`, 0x122 + s * 4]);
for (let s = 0; s < 8; s++) {
  const b = 0x140 + s * 8;
  list.push([`SPR${s}POS`, b], [`SPR${s}CTL`, b + 2], [`SPR${s}DATA`, b + 4], [`SPR${s}DATB`, b + 6]);
}
for (let c = 0; c < 32; c++) list.push([`COLOR${String(c).padStart(2, "0")}`, 0x180 + c * 2]);
list.push(["HTOTAL", 0x1C0], ["HSSTOP", 0x1C2], ["HBSTRT", 0x1C4], ["HBSTOP", 0x1C6], ["VTOTAL", 0x1C8], ["VSSTOP", 0x1CA],
  ["VBSTRT", 0x1CC], ["VBSTOP", 0x1CE], ["SPRHSTRT", 0x1D0], ["SPRHSTOP", 0x1D2], ["BPLHSTRT", 0x1D4],
  ["BPLHSTOP", 0x1D6], ["HHPOSW", 0x1D8], ["HHPOSR", 0x1DA], ["BEAMCON0", 0x1DC], ["HSSTRT", 0x1DE], ["VSSTRT", 0x1E0], ["HCENTER", 0x1E2], ["DIWHIGH", 0x1E4]);

/** name -> offset. Aliases: COP1LC, AUDxLC, BPLxPT, SPRxPT (the high word). */
export const CUSTOM_REGS = Object.fromEntries(list);
const ALIASES = { COP1LC: 0x080, COP2LC: 0x084 };
for (let c = 0; c < 4; c++) ALIASES[`AUD${c}LC`] = 0x0A0 + c * 0x10;
for (let p = 1; p <= 6; p++) ALIASES[`BPL${p}PT`] = 0x0E0 + (p - 1) * 4;
for (let s = 0; s < 8; s++) ALIASES[`SPR${s}PT`] = 0x120 + s * 4;

/** offset -> canonical name. */
export const REG_NAMES = Object.fromEntries(list.map(([n, o]) => [o, n]));

/** Register names in offset order (for pickers). */
export const REG_LIST = list.slice().sort((a, b) => a[1] - b[1]).map(([n]) => n);

/** The custom chip symbols the assembler predefines on the `amiga` target (platform/amiga.rs). */
export const PREDEFINED = new Set([
  "BLTDDAT", "DMACONR", "VPOSR", "VHPOSR", "JOY0DAT", "JOY1DAT", "POTGOR", "INTENAR", "INTREQR",
  "BLTCON0", "BLTCON1", "BLTAFWM", "BLTALWM", "BLTCPTH", "BLTBPTH", "BLTAPTH", "BLTDPTH", "BLTSIZE",
  "BLTCMOD", "BLTBMOD", "BLTAMOD", "BLTDMOD", "COP1LC", "COP2LC", "COPJMP1", "COPJMP2", "DIWSTRT",
  "DIWSTOP", "DDFSTRT", "DDFSTOP", "DMACON", "INTENA", "INTREQ", "ADKCON", "AUD0LC", "AUD0LEN",
  "AUD0PER", "AUD0VOL", "BPL1PTH", "BPL2PTH", "BPL3PTH", "BPL4PTH", "BPL5PTH", "BPL6PTH", "BPLCON0",
  "BPLCON1", "BPLCON2", "BPL1MOD", "BPL2MOD", "SPR0PTH", "COLOR00", "COLOR01", "COLOR02", "COLOR03",
]);

/** A register name or number ("COLOR00", "$180", "0x180", "384") -> offset, or null. */
export function regOffset(s) {
  if (typeof s === "number") return s;
  const t = String(s).trim().toUpperCase();
  if (t in CUSTOM_REGS) return CUSTOM_REGS[t];
  if (t in ALIASES) return ALIASES[t];
  const n = parseNumber(t);
  if (n !== null && n >= 0 && n < 0x200 && !(n & 1)) return n;
  return null;
}

/** "$1F", "0x1f", "%101", "-40", "31" -> number, or null. */
export function parseNumber(s) {
  const t = String(s).trim();
  let m;
  if ((m = /^(-?)\$([0-9a-f]+)$/i.exec(t)) || (m = /^(-?)0x([0-9a-f]+)$/i.exec(t))) return (m[1] ? -1 : 1) * parseInt(m[2], 16);
  if ((m = /^(-?)%([01]+)$/.exec(t))) return (m[1] ? -1 : 1) * parseInt(m[2], 2);
  if (/^-?[0-9]+$/.test(t)) return parseInt(t, 10);
  return null;
}

const hex = (n, d) => "$" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");

/**
 * How to write a register offset for a target: the predefined symbol on `amiga` (or a
 * symbol + 2 for the low word of a predefined pointer), otherwise the number.
 */
export function regRef(target, off) {
  const name = REG_NAMES[off];
  if (target === "amiga") {
    if (name && PREDEFINED.has(name)) return name;
    const hi = REG_NAMES[off - 2];
    if (hi && PREDEFINED.has(hi) && /PTH$/.test(hi)) return `${hi}+2`;
    if (off === 0x082 || off === 0x086) return `${off === 0x082 ? "COP1LC" : "COP2LC"}+2`;
    if (off === 0x0A2) return "AUD0LC+2";
  }
  return hex(off, 3);
}

/** The custom chip base for a target: `CUSTOM` on amiga, the number elsewhere. */
export const customBase = (target) => (target === "amiga" ? "CUSTOM" : "$DFF000");

/** A 68000 operand for a register through a6: "BLTCON0(a6)" or "$040(a6)". */
export const viaA6 = (target, off) => `${regRef(target, off)}(a6)`;
