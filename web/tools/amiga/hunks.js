// AmigaOS executables (the hunk format, as LoadSeg() reads it). No DOM.
//
// Every value is a big-endian 32-bit long. HUNK_HEADER ($3F3): resident library names (a
// long count of longs + the name, until a 0), the table size, the first and last hunk numbers,
// then one size (in longs) per hunk with the memory type in bits 31-30: 00 any, 01 chip
// ($40000000), 10 fast ($80000000), 11 an extra long with the memory attributes follows.
// Then each hunk: HUNK_CODE ($3E9) / HUNK_DATA ($3EA) + size in longs + the data, or
// HUNK_BSS ($3EB) + size; then optional blocks: HUNK_RELOC32 ($3EC: groups of count, target
// hunk, count offsets, ended by a 0 count), HUNK_RELOC32SHORT ($3FC, the same in words,
// padded to a long), HUNK_SYMBOL ($3F0: name length in longs + name + value, until 0),
// HUNK_DEBUG ($3F1: size + data), HUNK_NAME ($3E8), HUNK_EXT ($3EF); and HUNK_END ($3F2).

export const HUNK = {
  UNIT: 0x3E7, NAME: 0x3E8, CODE: 0x3E9, DATA: 0x3EA, BSS: 0x3EB, RELOC32: 0x3EC, RELOC16: 0x3ED,
  RELOC8: 0x3EE, EXT: 0x3EF, SYMBOL: 0x3F0, DEBUG: 0x3F1, END: 0x3F2, HEADER: 0x3F3, OVERLAY: 0x3F5,
  BREAK: 0x3F6, DREL32: 0x3F7, DREL16: 0x3F8, DREL8: 0x3F9, LIB: 0x3FA, INDEX: 0x3FB,
  RELOC32SHORT: 0x3FC, RELRELOC32: 0x3FD, ABSRELOC16: 0x3FE,
};
export const HUNK_NAMES = Object.fromEntries(Object.entries(HUNK).map(([k, v]) => [v, "HUNK_" + k]));

const memName = (bits) => (bits === 1 ? "chip" : bits === 2 ? "fast" : bits === 3 ? "custom" : "any");

/**
 * Parses an executable. Returns { hunks: [{ index, type ("code"|"data"|"bss"), size (bytes),
 * allocSize (bytes, from the header), mem ("any"|"chip"|"fast"), data: Uint8Array | null,
 * relocs: [{ target, offsets: [] }], symbols: [{ name, value }], name, debug (bytes) }],
 * libs, first, last, warnings }.
 */
export function parseHunks(bytes) {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let o = 0;
  const warnings = [];
  const need = (n) => { if (o + n > bytes.length) throw new Error(`the file ends early (at byte ${o}, ${n} more needed)`); };
  const long = () => { need(4); const v = dv.getUint32(o); o += 4; return v; };
  const word = () => { need(2); const v = dv.getUint16(o); o += 2; return v; };
  const name = (n) => { need(n * 4); const s = String.fromCharCode(...bytes.subarray(o, o + n * 4)).replace(/\0+$/, ""); o += n * 4; return s; };
  if (bytes.length < 4 || dv.getUint32(0) !== HUNK.HEADER) throw new Error("not an AmigaOS executable (no HUNK_HEADER)");
  o = 4;
  const libs = [];
  for (let n = long(); n; n = long()) libs.push(name(n));
  long();   // table size
  const first = long(), last = long();
  const sizes = [];
  for (let i = first; i <= last; i++) {
    const v = long();
    let mem = memName(v >>> 30);
    if (v >>> 30 === 3) mem = `attributes $${long().toString(16)}`;
    sizes.push({ longs: v & 0x3FFFFFFF, mem });
  }
  const hunks = [];
  let cur = null;
  const start = (type, size, data) => {
    const i = hunks.length;
    const h = sizes[i] || { longs: size, mem: "any" };
    cur = { index: first + i, type, size: size * 4, allocSize: h.longs * 4, mem: h.mem, data, relocs: [], symbols: [], name: "", debug: 0 };
    hunks.push(cur);
  };
  let pendingName = "";
  while (o + 4 <= bytes.length) {
    const raw = long();
    const type = raw & 0x3FFFFFFF;
    const memFlags = raw >>> 30;
    switch (type) {
      case HUNK.NAME: pendingName = name(long()); break;
      case HUNK.CODE: case HUNK.DATA: {
        const n = long();
        need(n * 4);
        start(type === HUNK.CODE ? "code" : "data", n, bytes.subarray(o, o + n * 4));
        o += n * 4;
        break;
      }
      case HUNK.BSS: start("bss", long(), null); break;
      case HUNK.RELOC32: case HUNK.RELOC16: case HUNK.RELOC8: case HUNK.DREL32: case HUNK.RELRELOC32: {
        for (let n = long(); n; n = long()) {
          const target = long();
          const offsets = [];
          for (let k = 0; k < n; k++) offsets.push(long());
          if (cur) cur.relocs.push({ target, offsets, kind: HUNK_NAMES[type] });
        }
        break;
      }
      case HUNK.RELOC32SHORT: {
        let count = 0;
        for (let n = word(); n; n = word()) {
          const target = word();
          const offsets = [];
          for (let k = 0; k < n; k++) offsets.push(word());
          count += n + 2;
          if (cur) cur.relocs.push({ target, offsets, kind: "HUNK_RELOC32SHORT" });
        }
        count++;
        if (count & 1) word();   // padded to a long
        break;
      }
      case HUNK.SYMBOL:
        for (let n = long(); n; n = long()) {
          const s = name(n & 0xFFFFFF);
          const value = long();
          if (cur) cur.symbols.push({ name: s, value });
        }
        break;
      case HUNK.DEBUG: { const n = long(); need(n * 4); if (cur) cur.debug += n * 4; o += n * 4; break; }
      case HUNK.EXT:
        for (let v = long(); v; v = long()) {
          const t = v >>> 24, s = name(v & 0xFFFFFF);
          if (t < 128) { const value = long(); if (cur) cur.symbols.push({ name: s, value, ext: true }); }
          else if (t === 130) { long(); const n = long(); o += n * 4; }   // EXT_COMMON: size, refs
          else { const n = long(); o += n * 4; }                           // references
        }
        break;
      case HUNK.END:
        if (cur && pendingName) { cur.name = pendingName; pendingName = ""; }
        cur = null;
        break;
      case HUNK.BREAK: case HUNK.OVERLAY:
        warnings.push(`${HUNK_NAMES[type]}: overlays are not shown`);
        o = bytes.length;
        break;
      default:
        warnings.push(`unknown block $${raw.toString(16)} at byte ${o - 4}: stopped there`);
        o = bytes.length;
    }
    if (memFlags && cur && (type === HUNK.CODE || type === HUNK.DATA || type === HUNK.BSS)) cur.memInType = memName(memFlags);
  }
  if (hunks.length !== sizes.length) warnings.push(`the header lists ${sizes.length} hunks, the file has ${hunks.length}`);
  return { hunks, libs, first, last, warnings };
}

/** The long at a hunk offset (the value a RELOC32 entry adds the target hunk's address to). */
export function longAt(hunk, offset) {
  const d = hunk.data;
  if (!d || offset + 4 > d.length) return null;
  return ((d[offset] << 24) | (d[offset + 1] << 16) | (d[offset + 2] << 8) | d[offset + 3]) >>> 0;
}
