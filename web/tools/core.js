// The shared base of the playground's tools: how each target writes data, and the tool registry.
// Nothing here touches the DOM, so tools' generators can be tested under node.

// How each target's source dialect writes data and comments. Everything a tool emits must
// assemble on its target: `syntax(target).bytes(...)` and friends take care of it.
const DIALECTS = {
  ca65:  { hex: "$", comment: ";", trailing: ";", b: ".db", w: ".dw", l: ".dd", big: false },
  z80:   { hex: "$", comment: ";", trailing: ";", b: ".db", w: ".dw", l: ".dd", big: false },
  m68k:  { hex: "$", comment: ";", trailing: ";", b: "dc.b", w: "dc.w", l: "dc.l", big: true, indent: true },
  arm:   { hex: "0x", comment: "@", trailing: "@", b: ".byte", w: ".hword", l: ".word", big: false },
  mips:  { hex: "0x", comment: "#", trailing: "#", b: ".byte", w: ".half", l: ".word", big: false },
  ppc:   { hex: "0x", comment: "#", trailing: "#", b: ".byte", w: ".short", l: ".long", big: true },
  sh2:   { hex: "0x", comment: "!", trailing: "!", b: ".byte", w: ".word", l: ".long", big: true },
  nasm:  { hex: "0x", comment: ";", trailing: ";", b: "db", w: "dw", l: "dd", big: false },
};

// target name -> [dialect, CPU, console or null]
export const TARGETS = {
  "6502": ["ca65", "6502", null], nes: ["ca65", "6502", "nes"],
  atari2600: ["ca65", "6502", "atari2600"], apple2: ["ca65", "6502", "apple2"], c64: ["ca65", "6502", "c64"],
  "65816": ["ca65", "65816", null], snes: ["ca65", "65816", "snes"],
  spc700: ["ca65", "spc700", null],
  z80: ["z80", "z80", null], sms: ["z80", "z80", "sms"],
  lr35902: ["z80", "lr35902", null], gameboy: ["z80", "lr35902", "gameboy"],
  "68000": ["m68k", "68000", null], genesis: ["m68k", "68000", "genesis"], neogeo: ["m68k", "68000", "neogeo"], amiga: ["m68k", "68000", "amiga"],
  arm: ["arm", "arm", null], thumb: ["arm", "thumb", null], gba: ["arm", "arm", "gba"],
  mips: ["mips", "mips", null], psx: ["mips", "mips", "psx"],
  ppc: ["ppc", "ppc", null], gamecube: ["ppc", "ppc", "gamecube"],
  sh2: ["sh2", "sh2", null], saturn: ["sh2", "sh2", "saturn"],
  "8086": ["nasm", "8086", null], dos: ["nasm", "8086", "dos"],
};

export function cpuOf(target) { return (TARGETS[target] || [])[1] || null; }
export function consoleOf(target) { return (TARGETS[target] || [])[2] || null; }

function hexOf(d, n, digits) {
  const v = (n >>> 0).toString(16).toUpperCase().padStart(digits, "0");
  return d.hex + v;
}

/** The data-writing helpers for a target. */
export function syntax(target) {
  const d = DIALECTS[(TARGETS[target] || ["ca65"])[0]];
  const ind = "        ";
  const s = {
    bigEndian: d.big,
    hex: (n, digits = 2) => hexOf(d, n, digits),
    /** A whole-line comment (one or more lines). */
    comment: (text) => String(text).split("\n").map((l) => (l ? `${d.comment} ${l}` : d.comment)).join("\n"),
    /** `name:` on its own line. */
    label: (name) => `${name}:`,
    /** `name = value`. */
    constant: (name, value, hex = false) => `${name} = ${hex ? hexOf(d, value, value > 0xFFFF ? 8 : value > 0xFF ? 4 : 2) : value}`,
    /** Rows of `.db`-style data. size: 1, 2 or 4 bytes per value. */
    data(values, { size = 1, perLine = 0, hex = true, comment = null } = {}) {
      const dir = size === 1 ? d.b : size === 2 ? d.w : d.l;
      const per = perLine || (size === 1 ? 16 : size === 2 ? 8 : 4);
      const out = [];
      for (let i = 0; i < values.length; i += per) {
        const row = Array.from(values.slice(i, i + per), (v) => (hex ? hexOf(d, v & (size === 4 ? 0xFFFFFFFF : (1 << (8 * size)) - 1), size * 2) : String(v)));
        out.push(`${ind}${dir} ${row.join(", ")}`);
      }
      if (comment && out.length) out[0] += ` ${d.trailing} ${comment}`;
      return out.join("\n");
    },
    /** A labelled table: optional comment, `label:`, then the data. */
    table(label, values, opts = {}) {
      const lines = [];
      if (opts.title) lines.push(s.comment(opts.title));
      if (label) lines.push(s.label(label));
      lines.push(s.data(values, opts));
      return lines.join("\n");
    },
    bytes: (label, values, opts = {}) => s.table(label, values, { ...opts, size: 1 }),
    words: (label, values, opts = {}) => s.table(label, values, { ...opts, size: 2 }),
    longs: (label, values, opts = {}) => s.table(label, values, { ...opts, size: 4 }),
    /** `.incbin "name"` with a label. */
    incbin: (label, file) => `${label ? s.label(label) + "\n" : ""}${ind}.incbin "${file}"`,
    /** An instruction line, indented. */
    line: (text) => ind + text,
  };
  return s;
}

/** Bytes of a 16- or 32-bit value list in the target's byte order. */
export function packWords(values, size, bigEndian) {
  const out = new Uint8Array(values.length * size);
  values.forEach((v, i) => {
    for (let b = 0; b < size; b++) {
      const shift = 8 * (bigEndian ? size - 1 - b : b);
      out[i * size + b] = (v >>> shift) & 0xFF;
    }
  });
  return out;
}

/** A label-safe name from a file name: "My Image.png" -> "my_image". */
export function labelFrom(name) {
  let s = String(name).replace(/\.[^.]*$/, "").toLowerCase().replace(/[^a-z0-9_]+/g, "_").replace(/^_+|_+$/g, "");
  if (!s || /^[0-9]/.test(s)) s = "t_" + s;
  return s;
}

// ---------------------------------------------------------------------------------- registry

const registry = [];

/**
 * Registers tools. Each tool: { id, name, group, description, targets: [...] | "*",
 * open(ctx, root) }. open builds its UI into root and may return a cleanup function.
 */
export function register(...tools) {
  for (const t of tools) {
    if (registry.some((r) => r.id === t.id)) throw new Error(`tool ${t.id} registered twice`);
    registry.push(t);
  }
}

/** The tools for a target, console tools first. */
export function toolsFor(target) {
  const own = registry.filter((t) => t.targets !== "*" && t.targets.includes(target));
  const common = registry.filter((t) => t.targets === "*");
  return [...own, ...common];
}

export function allTools() { return registry.slice(); }
