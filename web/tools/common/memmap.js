// The memory map: where an assembled program's code and data landed, from the assembler's listing
// ({ file, line, address, offset, length } for every source line that emitted or moved something)
// and its symbols. No DOM.
//
// - The output file is covered by listing entries; bytes no entry covers are padding the assembler
//   added (.org with an end address, cartridge headers and the rounding of the ROM size).
// - The address space is cut into segments: runs of entries whose addresses follow one another.
//   Gaps between segments are free (or simply unused) address space.
// - A label's region runs from its address to the next label in the same segment (or the end of
//   the segment). Symbols defined with = / equ / .set are constants, not labels.

const DATA_DIRS = new Set([
  ".db", ".dw", ".dd", ".dq", ".byte", ".word", ".long", ".hword", ".half", ".short", ".int", ".quad",
  ".float", ".double", ".single", ".ascii", ".asciiz", ".asciz", ".string", ".text8",
  "dc.b", "dc.w", "dc.l", "dc.s", "dc.d", "dc", "dcb", "dcb.b", "dcb.w", "dcb.l",
  "db", "dw", "dd", "dq", "dt", "defb", "defw", "defm", "defs",
  ".incbin", "incbin", ".inccsv", ".inccsv_le16", ".incjson", ".tiles", ".db_to_ascii", ".dw_to_ascii",
]);
const FILL_DIRS = new Set([
  ".fill", ".ds", "ds", "ds.b", "ds.w", "ds.l", ".res", ".align", "align", ".balign", ".p2align", ".pad", ".goto",
  "even", "cnop", ".space", ".skip", ".zero", "resb", "resw", "resd", "times", ".org", "org",
]);
const CONST_RE = /^\s*([A-Za-z_.@][\w.@]*)\s*(?::?\s*=|\s+(?:equ|\.equ|\.set|set|equr|reg|rs\.[bwl]|rs|\.define)\b)/i;
const CONST_RE2 = /^\s*(?:\.set|\.equ|\.define|%define)\s+([A-Za-z_.@][\w.@]*)/i;

/** "code", "data", "fill", "header" or "other" for a source line, from its text. */
export function classifyLine(text) {
  if (text == null) return "code";
  let t = text.replace(/\/\*.*?\*\//g, " ").replace(/(^|\s)(;|\/\/).*$/, "").trim();
  t = t.replace(/^([A-Za-z_.@][\w.@]*|\d+)\s*:\s*/, "");                       // label:
  if (!t) return "other";
  const words = t.split(/[\s,]+/).slice(0, 2).map((w) => w.toLowerCase());
  for (const w of words) {
    if (DATA_DIRS.has(w)) return "data";
    if (FILL_DIRS.has(w)) return "fill";
    if (/^\.cartridge/.test(w) || /^\.(ines|nes|header|gb_|sms_|rom_)/.test(w)) return "header";
  }
  if (/^[.#]/.test(words[0])) return "other";
  return "code";
}

/** The names a source defines as constants rather than labels. */
export function constantNames(texts) {
  const out = new Set();
  for (const text of texts) {
    for (const line of String(text).split("\n")) {
      const m = CONST_RE.exec(line) || CONST_RE2.exec(line);
      if (m) out.add(m[1]);
    }
  }
  return out;
}

/**
 * The hunks of an AmigaOS executable: [{ type: "code" | "data" | "bss", data: file offset of the
 * contents (-1 for bss), size }], or null if the bytes are not one.
 */
export function parseHunks(bytes) {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let p = 0;
  const long = () => { if (p + 4 > bytes.length) throw new Error("short"); const v = dv.getUint32(p); p += 4; return v; };
  try {
    if (long() !== 0x3F3) return null;
    for (let n = long(); n; n = long()) p += 4 * n;                // resident library names
    long();                                                       // table size
    const first = long(), last = long();
    p += 4 * (last - first + 1);                                  // sizes
    const hunks = [];
    let cur = null;
    while (p < bytes.length) {
      const t = long() & 0x3FFFFFFF;
      if (t === 0x3E9 || t === 0x3EA) { const n = long(); cur = { type: t === 0x3E9 ? "code" : "data", data: p, size: 4 * n }; p += 4 * n; }
      else if (t === 0x3EB) { cur = { type: "bss", data: -1, size: 4 * long() }; }
      else if (t === 0x3EC) { for (let n = long(); n; n = long()) { long(); p += 4 * n; } }
      else if (t === 0x3F7) { for (let n = dv.getUint16(p); n; n = dv.getUint16(p)) { p += 2 * (n + 2); } p += 2; p = (p + 3) & ~3; }
      else if (t === 0x3F0) { for (let n = long(); n; n = long()) p += 4 * n + 4; }
      else if (t === 0x3F1) { p += 4 * long(); }
      else if (t === 0x3F2) { if (cur) hunks.push(cur); cur = null; }
      else return hunks.length ? hunks : null;
    }
    return hunks;
  } catch { return null; }
}

/** A .neo file's header, and its ROMs in the file's order. */
const NEO_HEADER = 4096, NEO_ROMS = ["P ROM", "S ROM", "M ROM", "V ROM", "V2 ROM", "C ROM"];

/** The ROMs of a Neo Geo .neo file: [{ name, from, to }], file offsets. */
export function neoRoms(bytes) {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let from = NEO_HEADER;
  return NEO_ROMS.map((name, i) => {
    const to = from + dv.getUint32(4 + i * 4, true), rom = { name, from, to };
    from = to;
    return rom;
  });
}

const SECTION_RE = /^\s*(?:[A-Za-z_.@][\w.@]*:?\s+)?(?:\.?section\s+([^,\s]+)|(code|data|bss)(?:_[cf])?)\b/i;

/**
 * Builds the map.
 *   result: an ok assembler result; sources: { "main.s": text, ...included text files }
 *   target: the target name (the amiga target's hunks and the neogeo target's ROMs have their own
 *   offsets and addresses)
 * Returns { size, entries, segments, gaps, padding, labels, totals, spaces }.
 */
export function memoryMap(result, sources = {}, target = "") {
  const linesOf = {};
  for (const [name, text] of Object.entries(sources)) if (typeof text === "string") linesOf[name] = text.split("\n");
  const textOf = (e) => (linesOf[e.file] || [])[e.line - 1];
  const size = result.bytes.length;

  // Amiga executables: each hunk has its own addresses, starting at 0. Each entry's hunk is the
  // listing's own `section`; the section directives in the source only name the hunks. Their
  // offsets are already in the file; the lines of a bss hunk have no bytes there (their offset is
  // the file's end) but keep their length.
  const hunks = target === "amiga" ? parseHunks(result.bytes) : null;
  const all = result.listing.map((e) => ({ ...e, space: 0, foff: e.offset }));
  let spaces = null;
  if (hunks) {
    const names = [];
    let emitted = false;
    for (const e of all) {
      const m = SECTION_RE.exec(textOf(e) || "");
      if (m) {
        const name = (m[1] || m[2]).toLowerCase();
        if (!names.length && emitted) names.push("");       // code before the first section: hunk 0
        if (!names.includes(name)) names.push(name);
      }
      if (e.length) emitted = true;
      e.space = e.section ?? 0;
      e.foff = hunks[e.space]?.data >= 0 ? e.offset : -1;
    }
    spaces = hunks.map((h, i) => ({ name: `hunk ${i} (${h.type}${names[i] ? ", " + names[i] : ""})`, type: h.type }));
  }

  // a Neo Geo cartridge: each ROM has its own addresses; the listing's offsets count from the P ROM's start
  if (target === "neogeo") {
    const roms = neoRoms(result.bytes);
    for (const e of all) {
      e.foff = e.offset + NEO_HEADER;
      e.space = Math.max(0, roms.findIndex((r) => e.foff >= r.from && e.foff < r.to));
    }
    spaces = roms.map(({ name }) => ({ name, type: "rom" }));
  }

  // entries that emitted bytes, with what kind they are
  const entries = all.filter((e) => e.length > 0 && e.foff >= 0).map((e) => {
    const text = textOf(e);
    let kind = classifyLine(text);
    if (kind === "other") kind = "data";
    return { ...e, kind, text: text ?? "" };
  });

  // segments of the address space
  const segments = [];
  let cur = null;
  for (const e of entries) {
    if (cur && e.space === cur.space && e.address === cur.end && e.foff === cur.offEnd) {
      cur.end += e.length; cur.offEnd += e.length; cur.entries.push(e);
    } else {
      cur = { space: e.space, start: e.address, end: e.address + e.length, offStart: e.foff, offEnd: e.foff + e.length, entries: [e] };
      segments.push(cur);
    }
  }
  // reserved space (.ram, resb, bss hunks): addresses with no bytes in the file
  const reserved = [];
  for (let i = 0; i < all.length; i++) {
    const e = all[i], n = all[i + 1];
    if (e.length && e.foff < 0) { reserved.push({ space: e.space, start: e.address, end: e.address + e.length, file: e.file, line: e.line, text: textOf(e) || "" }); continue; }
    if (e.length || !n || n.offset !== e.offset || n.address <= e.address || n.space !== e.space) continue;
    const t = (textOf(e) || "").toLowerCase();
    if (/(^|\s|:)(\.ram|\.res|resb|resw|resd|ds\.[bwl]|\.ds|\.space|rs\.[bwl])\b/.test(t) && !/\.org|\borg\b|\.logical|\.phase/.test(t)) {
      reserved.push({ space: e.space, start: e.address, end: n.address, file: e.file, line: e.line, text: textOf(e) || "" });
    }
  }
  for (const r of reserved) {
    const prev = segments.find((s) => s.reserved && s.space === r.space && s.end === r.start);
    if (prev) { prev.end = r.end; continue; }
    segments.push({ space: r.space, start: r.start, end: r.end, offStart: -1, offEnd: -1, entries: [], reserved: true, text: r.text, file: r.file, line: r.line });
  }
  segments.sort((a, b) => a.space - b.space || a.start - b.start || a.end - b.end);

  for (const s of segments) {
    s.code = 0; s.data = 0; s.fill = 0; s.header = 0;
    for (const e of s.entries) s[e.kind] += e.length;
    s.size = s.end - s.start;
  }

  // file bytes no entry covers: padding (and headers the assembler writes)
  const covered = new Uint8Array(size);
  for (const e of entries) covered.fill(1, Math.max(0, e.foff), Math.min(size, e.foff + e.length));
  const padding = [];
  for (let i = 0; i < size;) {
    if (covered[i]) { i++; continue; }
    let j = i;
    while (j < size && !covered[j]) j++;
    const vals = new Set(result.bytes.subarray(i, Math.min(j, i + 4096)));
    padding.push({ from: i, to: j, fill: vals.size === 1 ? [...vals][0] : null });
    i = j;
  }

  // gaps in the address space between segments
  const gaps = [];
  for (let i = 1; i < segments.length; i++) {
    const b = segments[i];
    const before = segments.slice(0, i).filter((s) => s.space === b.space);
    if (!before.length) continue;
    const end = Math.max(...before.map((s) => s.end));
    if (b.start > end) gaps.push({ space: b.space, from: end, to: b.start, before: before[before.length - 1], after: b });
  }

  // labels: symbols that are not constants and lie inside a segment
  const constants = constantNames(Object.values(sources).filter((t) => typeof t === "string"));
  const spaceOfLabel = (name) => {
    if (!spaces) return 0;
    const esc = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const re = new RegExp(`^(${esc}\\b:?|\\s+${esc}:)`);
    // the main source's first, then the files it reads: a Neo Geo's Z80 program is in one of its own
    for (const file of ["main.s", ...Object.keys(linesOf).filter((f) => f !== "main.s")]) {
      const at = (linesOf[file] || []).findIndex((l) => re.test(l));
      if (at < 0) continue;
      const e = all.find((x) => x.file === file && x.line >= at + 1) ?? all.findLast((x) => x.file === file);
      if (e) return e.space;
      if (file === "main.s") return all.length ? all[all.length - 1].space : 0;
    }
    return 0;
  };
  const labels = [];
  for (const [name, address] of Object.entries(result.symbols)) {
    if (constants.has(name)) continue;
    const space = spaceOfLabel(name);
    const inSpace = segments.filter((s) => s.space === space);
    const seg = inSpace.find((s) => address >= s.start && address < s.end) || inSpace.find((s) => address === s.end);
    if (!seg) continue;
    const local = /[.@]/.test(name.slice(1));
    labels.push({ name, address, seg, local, space });
  }
  labels.sort((a, b) => a.space - b.space || a.address - b.address || a.local - b.local || a.name.localeCompare(b.name));
  for (let i = 0; i < labels.length; i++) {
    const l = labels[i];
    const nextAny = labels.slice(i + 1).find((m) => m.seg === l.seg && m.address > l.address);
    const nextGlobal = labels.slice(i + 1).find((m) => m.seg === l.seg && m.address > l.address && !m.local);
    const endOf = (m) => (m ? m.address : l.seg.end);
    l.size = endOf(l.local ? nextAny : nextGlobal) - l.address;
    l.offset = l.seg.reserved ? -1 : l.seg.offStart + (l.address - l.seg.start);
    // what kind of bytes the region holds (the most common)
    const k = { code: 0, data: 0, fill: 0, header: 0 };
    for (const e of l.seg.entries) {
      const a = Math.max(e.address, l.address), b = Math.min(e.address + e.length, l.address + l.size);
      if (b > a) k[e.kind] += b - a;
    }
    l.kind = l.seg.reserved ? "ram" : l.size === 0 ? "empty" : Object.entries(k).sort((x, y) => y[1] - x[1])[0][0];
    l.code = k.code; l.data = k.data; l.fill = k.fill;
    const first = l.seg.entries.find((e) => e.address <= l.address && l.address < e.address + e.length) || l.seg.entries.find((e) => e.address >= l.address);
    l.file = first ? first.file : l.seg.reserved ? l.seg.file : null;
    l.line = first ? first.line : l.seg.reserved ? l.seg.line : null;
  }

  const totals = { code: 0, data: 0, fill: 0, header: 0, padding: 0, reserved: 0 };
  for (const e of entries) totals[e.kind] += e.length;
  for (const p of padding) totals.padding += p.to - p.from;
  for (const r of reserved) totals.reserved += r.end - r.start;

  return { size, entries, segments, gaps, padding, labels, totals, spaces };
}

/** The entry or padding run at a file offset. */
export function atOffset(map, offset) {
  const e = map.entries.find((x) => offset >= x.foff && offset < x.foff + x.length);
  if (e) return { entry: e, label: labelAt(map, e.address, e.space) };
  const p = map.padding.find((x) => offset >= x.from && offset < x.to);
  return p ? { padding: p } : null;
}

/** The innermost label whose region holds an address. */
export function labelAt(map, address, space = 0) {
  let best = null;
  for (const l of map.labels) if (l.space === space && address >= l.address && address < l.address + Math.max(1, l.size) && (!best || l.address >= best.address)) best = l;
  return best;
}
