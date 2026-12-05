// GX display lists and vertex formats, and DOL headers. No DOM: tested under node.
//
// Command processor (CP) registers that describe vertices (loaded with the FIFO command
// 0x08, register, 32-bit value):
//   0x30 MATINDEX_A: position matrix index (0-5), tex0..3 matrix indexes (6-11, 12-17...)
//   0x50 VCD_LO: PNMTXIDX (0), TEXnMTXIDX (1-8), POS (9-10), NRM (11-12), CLR0 (13-14),
//        CLR1 (15-16); each 0 none, 1 direct, 2 8-bit index, 3 16-bit index
//   0x60 VCD_HI: TEX0..TEX7 coordinates, 2 bits each (same codes)
//   0x70+f VAT_A of vertex format f: POSCNT (0: xy/xyz), POSFMT (1-3), POSSHFT (4-8),
//        NRMCNT (9), NRMFMT (10-12), COL0CNT (13: rgb/rgba), COL0FMT (14-16), COL1 (17-20),
//        TEX0CNT (21: s/st), TEX0FMT (22-24), TEX0SHFT (25-29), BYTEDEQUANT (30), NRMIDX3 (31)
//   0x80+f VAT_B: TEX1..TEX3 and part of TEX4, VCACHE_ENHANCE (31, must be set)
//   0x90+f VAT_C: the rest of TEX4..TEX7
//   0xA0+n ARRAY_BASE (physical address) and 0xB0+n ARRAY_STRIDE of the indexed arrays:
//        n = 0 position, 1 normal, 2 colour 0, 3 colour 1, 4..11 tex0..tex7
// Component formats: 0 u8, 1 s8, 2 u16, 3 s16, 4 f32 (integers are fixed point with POSSHFT /
// TEXnSHFT fraction bits; normals have 6 (s8) or 14 (s16) fraction bits).
// Colour formats: 0 RGB565, 1 RGB888, 2 RGB888x, 3 RGBA4444, 4 RGBA6666, 5 RGBA8888.
// Primitives: opcode | vertex format, then a 16-bit vertex count, then the vertices with
// their attributes in the order position, normal, colour 0, colour 1, tex0..tex7.

export const PRIMITIVES = {
  quads: 0x80, triangles: 0x90, strip: 0x98, fan: 0xA0, lines: 0xA8, linestrip: 0xB0, points: 0xB8,
};
export const COMP_FORMATS = { u8: [0, 1], s8: [1, 1], u16: [2, 2], s16: [3, 2], f32: [4, 4] };
export const COLOR_FORMATS = {
  rgb565: [0, 2, false], rgb888: [1, 3, false], rgb888x: [2, 4, false],
  rgba4444: [3, 2, true], rgba6666: [4, 3, true], rgba8888: [5, 4, true],
};
const MODES = { none: 0, direct: 1, idx8: 2, idx16: 3 };

/** A default vertex format: xyz s16 position and an RGBA8888 colour, direct (as the cube demo). */
export function defaultFormat() {
  return {
    vat: 0, prim: "quads",
    pos: { mode: "direct", fmt: "s16", frac: 0, elems: 3 },
    nrm: { mode: "none", fmt: "s16" },
    clr: { mode: "direct", fmt: "rgba8888" },
    tex: { mode: "none", fmt: "s16", frac: 8 },
  };
}

const f32bytes = (v) => { const b = new Uint8Array(4); new DataView(b.buffer).setFloat32(0, v); return Array.from(b); };

function compBytes(v, fmt, frac) {
  if (fmt === "f32") return f32bytes(v);
  const [, size] = COMP_FORMATS[fmt];
  const signed = fmt[0] === "s";
  let n = Math.round(v * (1 << frac));
  const lim = size === 1 ? (signed ? [-128, 127] : [0, 255]) : (signed ? [-32768, 32767] : [0, 65535]);
  n = Math.max(lim[0], Math.min(lim[1], n));
  return size === 1 ? [n & 255] : [(n >> 8) & 255, n & 255];
}

/** Bytes of a colour ([r,g,b,a] 0..255) in a GX colour format. */
export function colorBytes([r, g, b, a = 255], fmt) {
  const q = (v, bits) => Math.round(v * ((1 << bits) - 1) / 255);
  switch (fmt) {
    case "rgb565": { const v = (q(r, 5) << 11) | (q(g, 6) << 5) | q(b, 5); return [v >> 8, v & 255]; }
    case "rgb888": return [r, g, b];
    case "rgb888x": return [r, g, b, 0xFF];
    case "rgba4444": return [(q(r, 4) << 4) | q(g, 4), (q(b, 4) << 4) | q(a, 4)];
    case "rgba6666": { const v = (q(r, 6) << 18) | (q(g, 6) << 12) | (q(b, 6) << 6) | q(a, 6); return [(v >> 16) & 255, (v >> 8) & 255, v & 255]; }
    default: return [r, g, b, a];
  }
}

const NRM_FRAC = { s8: 6, s16: 14, f32: 0 };

// the bytes of each attribute of a vertex, in the order GX reads them
function attrBytes(fmt, v) {
  const out = {};
  if (fmt.pos.mode !== "none") out.pos = v.p.slice(0, fmt.pos.elems).flatMap((c) => compBytes(c, fmt.pos.fmt, fmt.pos.frac));
  if (fmt.nrm.mode !== "none") out.nrm = (v.n || [0, 0, 1]).flatMap((c) => compBytes(c, fmt.nrm.fmt, NRM_FRAC[fmt.nrm.fmt]));
  if (fmt.clr.mode !== "none") out.clr = colorBytes(v.c || [255, 255, 255, 255], fmt.clr.fmt);
  if (fmt.tex.mode !== "none") out.tex = (v.t || [0, 0]).flatMap((c) => compBytes(c, fmt.tex.fmt, fmt.tex.frac));
  return out;
}

export const ATTRS = [["pos", 0], ["nrm", 1], ["clr", 2], ["tex", 4]];

/**
 * Builds the display list for vertices [{ p: [x,y,z], n, c: [r,g,b,a], t: [s,t] }].
 * Indexed attributes get their own arrays (unique values). Returns
 * { list: Uint8Array (padded to 32 bytes with NOPs), size (unpadded), arrays: { pos: { bytes,
 * stride, count } ... }, vertexSize, rows: [[bytes of each vertex]] }.
 */
export function buildDisplayList(fmt, vertices) {
  const arrays = {};
  const rows = [];
  for (const [a] of ATTRS) if (fmt[a].mode.startsWith("idx")) arrays[a] = { map: new Map(), values: [] };
  for (const v of vertices) {
    const ab = attrBytes(fmt, v);
    const row = [];
    for (const [a] of ATTRS) {
      if (!ab[a]) continue;
      if (fmt[a].mode === "direct") { row.push(...ab[a]); continue; }
      const arr = arrays[a], key = ab[a].join(",");
      if (!arr.map.has(key)) { arr.map.set(key, arr.values.length); arr.values.push(ab[a]); }
      const i = arr.map.get(key);
      if (fmt[a].mode === "idx8") {
        if (i > 255) throw new Error(`more than 256 different ${a} values: use 16-bit indexes`);
        row.push(i);
      } else row.push(i >> 8, i & 255);
    }
    rows.push(row);
  }
  if (vertices.length > 0xFFFF) throw new Error("at most 65535 vertices in one primitive");
  const head = [PRIMITIVES[fmt.prim] | fmt.vat, vertices.length >> 8, vertices.length & 255];
  const body = rows.flat();
  const size = head.length + body.length;
  const list = new Uint8Array(Math.ceil(size / 32) * 32); // the rest: NOP (0x00)
  list.set(head); list.set(body, 3);
  const outArrays = {};
  for (const [a, arr] of Object.entries(arrays)) {
    const stride = arr.values[0] ? arr.values[0].length : 0;
    const bytes = new Uint8Array(Math.ceil(arr.values.length * stride / 32) * 32);
    arr.values.forEach((v, i) => bytes.set(v, i * stride));
    outArrays[a] = { bytes, stride, count: arr.values.length, values: arr.values };
  }
  return { list, size, arrays: outArrays, vertexSize: rows[0] ? rows[0].length : 0, rows };
}

/** The vertex primitive count rule: does the vertex count suit the primitive? */
export function primitiveCheck(prim, n) {
  const need = { quads: [4, 4], triangles: [3, 3], strip: [3, 1], fan: [3, 1], lines: [2, 2], linestrip: [2, 1], points: [1, 1] }[prim];
  if (n < need[0]) return `a ${prim} primitive needs at least ${need[0]} vertices`;
  if (need[1] > 1 && n % need[1]) return `${prim} take a multiple of ${need[1]} vertices (${n} given)`;
  return null;
}

/** The CP register values for a vertex format: { VCD_LO, VCD_HI, VAT_A, VAT_B, VAT_C }. */
export function vertexRegisters(fmt) {
  const m = (a) => MODES[fmt[a].mode];
  const VCD_LO = (m("pos") << 9) | (m("nrm") << 11) | (m("clr") << 13);
  const VCD_HI = m("tex");
  let VAT_A = 0x40000000; // BYTEDEQUANT, as GX sets it
  VAT_A |= (fmt.pos.elems === 3 ? 1 : 0) | (COMP_FORMATS[fmt.pos.fmt][0] << 1) | ((fmt.pos.fmt === "f32" ? 0 : fmt.pos.frac) << 4);
  if (fmt.nrm.mode !== "none") VAT_A |= COMP_FORMATS[fmt.nrm.fmt][0] << 10;
  if (fmt.clr.mode !== "none") VAT_A |= ((COLOR_FORMATS[fmt.clr.fmt][2] ? 1 : 0) << 13) | (COLOR_FORMATS[fmt.clr.fmt][0] << 14);
  if (fmt.tex.mode !== "none") VAT_A |= (1 << 21) | (COMP_FORMATS[fmt.tex.fmt][0] << 22) | ((fmt.tex.fmt === "f32" ? 0 : fmt.tex.frac) << 25);
  return { VCD_LO, VCD_HI, VAT_A: VAT_A >>> 0, VAT_B: 0x80000000, VAT_C: 0 };
}

/**
 * The transform unit (XF) setup for the format:
 *   0x1008 INVTXSPEC: colours (0-1), normals (2-3), texture coordinates (4-7) in a vertex
 *   0x1009 number of colour channels; 0x100C material colour 0; 0x100E / 0x1010 colour and
 *   alpha 0 control (bit 0: from the vertex, not the material register; bit 1: lighting)
 *   0x1018 MATINDEX_A (as CP 0x30); 0x103F number of texture coordinate generators
 *   0x1040 TEXGEN 0: projection (1), input form (2), type (4-6), source row (7-11, 5 = tex0)
 * The texture matrix index 60 points at an identity 2x4 matrix loaded at XF 240.
 */
export function xfRegisters(fmt) {
  const tex = fmt.tex.mode !== "none", clr = fmt.clr.mode !== "none", nrm = fmt.nrm.mode !== "none";
  const r = [
    [0x1008, [(clr ? 1 : 0) | ((nrm ? 1 : 0) << 2) | ((tex ? 1 : 0) << 4)], "vertex attributes for the transform unit"],
    [0x1009, [1], "one colour channel"],
  ];
  if (!clr) r.push([0x100C, [0xFFFFFFFF], "material colour 0: white"]);
  r.push([0x100E, [clr ? 1 : 0], clr ? "colour 0 from the vertex, no lighting" : "colour 0 from the material register"]);
  r.push([0x1010, [clr ? 1 : 0], "alpha 0 likewise"]);
  r.push([0x1018, [tex ? 60 << 6 : 0, 0], tex ? "matrix indexes: position 0, tex0 60" : "matrix indexes: position 0"]);
  r.push([0x103F, [tex ? 1 : 0], tex ? "one texture coordinate generator" : "no texture coordinates"]);
  if (tex) {
    r.push([0x1040, [5 << 7], "texgen 0: tex0 coordinates (row 5), AB11, regular, ST"]);
    r.push([240, [0x3F800000, 0, 0, 0, 0, 0x3F800000, 0, 0], "texture matrix 60: identity (floats)"]);
  }
  return r;
}

// ------------------------------------------------------------------------------- OBJ

/**
 * Parses a Wavefront OBJ: faces become vertex lists. Returns { vertices (as buildDisplayList
 * takes them, three a triangle or four a quad), quads (true when every face is a quad) }.
 * Faces with more than four corners are cut into triangles (fans).
 */
export function parseObj(text) {
  const v = [], vt = [], vn = [], faces = [];
  for (const line of String(text).split(/\r?\n/)) {
    const p = line.trim().split(/\s+/);
    if (p[0] === "v") v.push(p.slice(1, 4).map(Number));
    else if (p[0] === "vt") vt.push(p.slice(1, 3).map(Number));
    else if (p[0] === "vn") vn.push(p.slice(1, 4).map(Number));
    else if (p[0] === "f") {
      const corners = p.slice(1).map((c) => {
        const [a, b, n] = c.split("/").map((x) => (x ? Number(x) : 0));
        const at = (arr, i) => (i > 0 ? arr[i - 1] : i < 0 ? arr[arr.length + i] : undefined);
        const vx = { p: at(v, a) || [0, 0, 0] };
        if (b) vx.t = at(vt, b);
        if (n) vx.n = at(vn, n);
        if (v[a - 1] && v[a - 1].length > 3) vx.c = v[a - 1].slice(3, 6).map((c) => Math.round(c * 255)).concat(255);
        return vx;
      });
      if (corners.length >= 3) faces.push(corners);
    }
  }
  const quads = faces.length > 0 && faces.every((f) => f.length === 4);
  const vertices = [];
  for (const f of faces) {
    if (quads) { vertices.push(...f); continue; }
    for (let i = 1; i + 1 < f.length; i++) vertices.push(f[0], f[i], f[i + 1]);
  }
  return { vertices, quads };
}

// ------------------------------------------------------------------------------- DOL

/**
 * Parses a DOL header: 7 text and 11 data sections (file offset, load address, size), the BSS
 * address and size and the entry point. Offsets: 0x00 text offsets, 0x1C data offsets, 0x48
 * text addresses, 0x64 data addresses, 0x90 text sizes, 0xAC data sizes, 0xD8 BSS address,
 * 0xDC BSS size, 0xE0 entry point; all 32-bit big-endian.
 */
export function parseDol(bytes) {
  if (!bytes || bytes.length < 0x100) throw new Error("too short for a DOL");
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const L = (o) => dv.getUint32(o);
  const sections = [];
  for (let i = 0; i < 18; i++) {
    const text = i < 7, k = text ? i : i - 7;
    const offset = L((text ? 0x00 : 0x1C) + k * 4), address = L((text ? 0x48 : 0x64) + k * 4), size = L((text ? 0x90 : 0xAC) + k * 4);
    if (size) sections.push({ name: text ? `text${k}` : `data${k}`, kind: text ? "text" : "data", offset, address, size });
  }
  const bss = { address: L(0xD8), size: L(0xDC) };
  const entry = L(0xE0);
  const warnings = [];
  for (const s of sections) {
    if (s.offset + s.size > bytes.length) warnings.push(`${s.name} runs past the end of the file`);
    if (s.offset & 31 || s.address & 31) warnings.push(`${s.name} is not 32-byte aligned`);
    if (s.address < 0x80000000 || s.address + s.size > 0x81800000) warnings.push(`${s.name} is outside MEM1 (0x80000000-0x817FFFFF, 24 MB)`);
  }
  const all = [...sections, ...(bss.size ? [{ name: "bss", address: bss.address, size: bss.size }] : [])].sort((a, b) => a.address - b.address);
  for (let i = 1; i < all.length; i++) {
    const a = all[i - 1], b = all[i];
    if (b.address < a.address + a.size && !(b.name === "bss" || a.name === "bss")) warnings.push(`${a.name} and ${b.name} overlap`);
  }
  if (!sections.some((s) => s.kind === "text" && entry >= s.address && entry < s.address + s.size)) warnings.push("the entry point is not in a text section");
  return { sections, bss, entry, warnings };
}
