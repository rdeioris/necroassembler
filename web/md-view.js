// The Mega Drive as the debugger describes it (MD, below; web/debugger.js keeps what every
// machine shares): the 68000's instruction, prefetch, bus cycle and wait with their lines tinted
// in the editor, its registers and SR, the system's lines (IPL, the bus owner, the Z80's bus,
// reset and bank, the pad, TMSS), the decoding of the VDP's memories: CRAM colours, the frame
// buffer, tiles, planes, sprites, and the pixel's source, the Z80's registers, bus state and
// disassembly, and the YM2612's and the PSG's state. The VDP's window, which draws them, is
// web/panels/md-vdp.js; the Z80's is web/panels/z80.js (MD.z80View); the Sound window is web/panels/md-sound.js.

import { heldNames } from "./pad.js";

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
export const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");
const be16 = (m, a) => (m[a & 0xFFFF] << 8) | m[(a + 1) & 0xFFFF];

/** The search's event kinds: [kind, label]. Some kinds are emitted on two lanes, and the search
 *  finds both: "instr" is the 68000's instruction and the Z80's; "read" is a bus read (`bus`) and a
 *  VDP read-ahead (`FIFO`); "wait" is the 68000 waiting (`wait`) and the Z80 waiting for, or
 *  holding, the 68000's bus at its bank window or the VDP's ports (`Z80`); "fill" and "copy" are a
 *  DMA's span (`DMA`) and each byte or word it writes (`slots`). */
export const KINDS = [
  ["", "any event"], ["instr", "instruction (68000 or Z80)"], ["exception", "exception"], ["irq", "interrupt raised"],
  ["iack", "interrupt acknowledged"], ["fetch", "bus fetch"], ["read", "read (bus or VDP)"],
  ["write", "bus write"], ["tas", "TAS"], ["wait", "waiting (68000, or Z80 at the bank window or VDP port)"], ["reg", "VDP register"],
  ["command", "VDP command"], ["data", "VDP data ignored"], ["push", "FIFO entry written"],
  ["drain", "FIFO entry drained"], ["full", "FIFO full"], ["dma", "DMA bus cycle"],
  ["68000", "DMA from the 68000"], ["fill", "DMA fill"], ["copy", "DMA copy"],
  ["external", "external slot"], ["refresh", "refresh slot"], ["name", "name table slot"],
  ["pattern", "pattern slot"], ["sprite", "sprite slot"], ["H-scroll", "H-scroll slot"], ["idle", "idle slot"],
  ["active", "active line"], ["vblank", "vblank line"], ["hblank", "hblank"], ["interlace", "interlace"], ["z80", "Z80 bus, reset, bank"],
  ["busreq", "Z80 stopped by the bus request"], ["int", "Z80 interrupt taken"],
  ["ym", "YM2612 write"], ["key", "YM2612 key on or off"], ["timer", "YM2612 timer overflow"],
  ["dac", "DAC on or off"], ["busy", "YM2612 busy"], ["psg", "PSG write"], ["pad", "pad"],
];

/** A 3-bit colour component as 0-255, shaded: 0, 36, ..., 252; shadow halves it, highlight adds
 *  126 to the half. The one place a measured DAC table would replace. */
export function level(v, shade = 0) {
  return shade === 1 ? v * 18 : shade === 2 ? 126 + v * 18 : v * 36;
}

/** A CRAM word (0000BBB0GGG0RRR0) as [r, g, b] 0-255, with the shade (0 normal, 1 shadow,
 *  2 highlight) applied as the VDP does it. */
export function cramRgb(word, shade = 0) {
  return [(word >> 1) & 7, (word >> 5) & 7, (word >> 9) & 7].map((v) => level(v, shade));
}

// [r, g, b] of each frame buffer colour (BBBGGGRRR) in each shade: (shade << 9 | colour) * 3
const FRAME_LUT = (() => {
  const t = new Uint8Array(4 * 512 * 3);
  for (let i = 0; i < 4 * 512; i++) {
    const shade = (i >> 9) & 3, c = i & 0x1FF, sh = shade === 3 ? 0 : shade;
    t[i * 3] = level(c & 7, sh);
    t[i * 3 + 1] = level((c >> 3) & 7, sh);
    t[i * 3 + 2] = level((c >> 6) & 7, sh);
  }
  return t;
})();

/** The frame buffer's bytes (2 per pixel, big-endian: bits 8-0 BGR as CRAM's 3-bit components,
 *  bits 10-9 the shade) as RGBA for a w x h canvas; rows are `stride` pixels apart in `bytes`
 *  (320 in the machine's frame buffer). `out` is reused when given. */
export function frameRgba(bytes, w, h, stride = w, out = new Uint8ClampedArray(w * h * 4)) {
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const a = (y * stride + x) * 2;
      const k = (((bytes[a] << 8) | bytes[a + 1]) & 0x7FF) * 3, o = (y * w + x) * 4;
      out[o] = FRAME_LUT[k]; out[o + 1] = FRAME_LUT[k + 1]; out[o + 2] = FRAME_LUT[k + 2]; out[o + 3] = 255;
    }
  }
  return out;
}

/** Pixel (px, py) of 4-bit tile `n` (32 bytes in VRAM, the left pixel in the high nibble). */
export function nibble(vram, n, px, py) {
  const b = vram[((n & 0x7FF) * 32 + py * 4 + (px >> 1)) & 0xFFFF];
  return px & 1 ? b & 15 : b >> 4;
}

/** 8x8 pixels of 4-bit tile `n` from VRAM bytes, as palette indexes 0-15 (row by row). */
export function tilePixels(vram, n) {
  const out = new Uint8Array(64);
  for (let i = 0; i < 64; i++) out[i] = nibble(vram, n, i & 7, i >> 3);
  return out;
}

/** Pixel (px, py) of the cell a name-table word `e` names: its flips applied, as its CRAM index
 *  (palette * 16 + colour). */
function entryPixel(vram, e, px, py) {
  if (e & 0x0800) px = 7 - px;
  if (e & 0x1000) py = 7 - py;
  return ((e >> 13) & 3) * 16 + nibble(vram, e, px, py);
}

/** A name table's word for cell (cx, cy); the table wraps within 8 KB, as the VDP reads it. */
export const cellEntry = (vram, base, wCells, cx, cy) => be16(vram, base | (((cy * wCells + cx) * 2) & 0x1FFF));

/** A plane (from its name-table base, size in cells) as palette-and-index pixels, without
 *  scrolling: what the "Plane A/B/Window" tabs show. */
export function planePixels(vram, base, wCells, hCells, out) {
  const width = wCells * 8, height = hCells * 8;
  const pixels = out?.length === width * height ? out : new Uint8Array(width * height);
  for (let cy = 0; cy < hCells; cy++) {
    for (let cx = 0; cx < wCells; cx++) {
      const e = cellEntry(vram, base, wCells, cx, cy);
      for (let py = 0; py < 8; py++) {
        const row = (cy * 8 + py) * width + cx * 8;
        for (let px = 0; px < 8; px++) pixels[row + px] = entryPixel(vram, e, px, py);
      }
    }
  }
  return { width, height, pixels };
}

/** The sprite table as a list in link order: [{ n, x, y, w, h, tile, pal, pri, hflip, vflip }],
 *  with x and y on the screen (the table's minus 128) and w and h in pixels. The VDP stops at a
 *  link of 0, a link past the table or after as many entries as the table holds; the list also
 *  stops at an entry it has already shown, since the VDP would only go round again. */
export function spriteList(vram, base, h40) {
  const entries = h40 ? 80 : 64, list = [], seen = new Set();
  for (let n = 0; n < entries && !seen.has(n);) {
    seen.add(n);
    const a = base + n * 8, size = vram[(a + 2) & 0xFFFF], link = vram[(a + 3) & 0xFFFF] & 0x7F;
    const attr = be16(vram, a + 4);
    list.push({
      n, x: (be16(vram, a + 6) & 0x1FF) - 128, y: (be16(vram, a) & 0x1FF) - 128,
      w: (((size >> 2) & 3) + 1) * 8, h: ((size & 3) + 1) * 8, tile: attr & 0x7FF, pal: (attr >> 13) & 3,
      pri: (attr & 0x8000) !== 0, hflip: (attr & 0x0800) !== 0, vflip: (attr & 0x1000) !== 0, link,
    });
    if (link === 0 || link >= entries) break;
    n = link;
  }
  return list;
}

/** Register 16's size code as cells: code 2 is prohibited, taken as 32 as the machine does. */
const cells = (code) => [32, 64, 32, 128][code & 3];

/** Where the VDP's registers (numbers) put things. */
export function layout(r) {
  const h40 = (r[12] & 1) !== 0;
  return {
    h40, width: h40 ? 320 : 256, height: r[1] & 8 ? 240 : 224,
    planeA: (r[2] & 0x38) << 10, planeB: (r[4] & 7) << 13,
    window: h40 ? (r[3] & 0x3C) << 10 : (r[3] & 0x3E) << 10, windowW: h40 ? 64 : 32,
    sprites: (r[5] & (h40 ? 0x7E : 0x7F)) << 9, hscroll: (r[13] & 0x3F) << 10,
    planeW: cells(r[16]), planeH: cells(r[16] >> 4), bg: r[7] & 0x3F,
  };
}

const LAYERS = { "plane B": 0, "plane A": 1, window: 1 };

/** The layer a pixel of the screen comes from, as the line renderer picks it (the per-line sprite
 *  limits and shadow/highlight's operator colours aside): { layer, tile, pal, pri, index } with
 *  `layer` "sprite N", "window", "plane A", "plane B" or "background". `regs` are numbers,
 *  `sprites` is spriteList's. */
export function pixelSource(vram, vsram, regs, sprites, x, y) {
  const L = layout(regs);
  const bg = { layer: "background", tile: null, pal: L.bg >> 4, pri: false, index: L.bg };
  if (!(regs[1] & 0x40)) return { ...bg, layer: "background (display off)" };
  const cell = (layer, e, px, py) => ({ layer, tile: e & 0x7FF, pal: (e >> 13) & 3, pri: (e & 0x8000) !== 0, index: entryPixel(vram, e, px, py) });
  // the scroll of plane p (0 A, 1 B) for this pixel, as the renderer fetches it
  const hmode = regs[11] & 3, entry = [0, y & 7, y & ~7, y][hmode];
  const plane = (p) => {
    const hs = be16(vram, L.hscroll + entry * 4 + p * 2) & 0x3FF, fine = hs & 15;
    const start = x - ((x - hs) & 7), col = Math.floor((Math.max(start, 0) + 16 - fine) / 16) - 1;
    const c = regs[11] & 4 ? Math.max(col, 0) : 0, at = (c * 2 + p) * 2;
    const vs = at + 1 < vsram.length ? ((vsram[at] << 8) | vsram[at + 1]) & 0x3FF : 0;
    const px = (x - hs) & (L.planeW * 8 - 1), py = (y + vs) & (L.planeH * 8 - 1);
    return cell(p ? "plane B" : "plane A", cellEntry(vram, p ? L.planeB : L.planeA, L.planeW, px >> 3, py >> 3), px & 7, py & 7);
  };
  const inWindow = () => {
    const h = regs[17], v = regs[18], rowEdge = (v & 0x1F) * 8, colEdge = Math.min((h & 0x1F) * 16, L.width);
    if (v & 0x80 ? y >= rowEdge : y < rowEdge) return true;
    return h & 0x80 ? x >= colEdge : x < colEdge;
  };
  const a = inWindow() ? cell("window", be16(vram, L.window + (y >> 3) * L.windowW * 2 + (x >> 3) * 2), x & 7, y & 7) : plane(0);
  const b = plane(1);
  let s = null;
  for (const sp of sprites) {
    let sx = x - sp.x, sy = y - sp.y;
    if (sx < 0 || sy < 0 || sx >= sp.w || sy >= sp.h) continue;
    if (sp.hflip) sx = sp.w - 1 - sx;
    if (sp.vflip) sy = sp.h - 1 - sy;
    const tile = (sp.tile + (sx >> 3) * (sp.h >> 3) + (sy >> 3)) & 0x7FF, i = nibble(vram, tile, sx & 7, sy & 7);
    if (i) {
      s = { layer: `sprite ${sp.n}`, tile, pal: sp.pal, pri: sp.pri, index: sp.pal * 16 + i };
      break;
    }
  }
  const rank = (q, layer) => (!q || !(q.index & 15) ? 0 : 1 + layer + 3 * q.pri);
  const [rs, ra, rb] = [rank(s, 2), rank(a, LAYERS[a.layer]), rank(b, 0)];
  if (!(rs | ra | rb)) return bg;
  if (rs > ra && rs > rb) return s;
  return ra > rb ? a : b;
}

const CODES = { 0: "VRAM read", 1: "VRAM write", 3: "CRAM write", 4: "VSRAM read", 5: "VSRAM write", 8: "CRAM read", 12: "VRAM 8-bit read" };
const codeName = (code) => CODES[parseInt(code, 16) & 0xF] ?? "invalid access";
const STATUS = [[0x200, "FIFO empty"], [0x100, "FIFO full"], [0x80, "VINT pending"], [0x40, "sprite overflow"],
  [0x20, "sprite collision"], [0x10, "odd frame"], [0x08, "vblank"], [0x04, "hblank"], [0x02, "DMA busy"]];
const on = (v) => (v ? "on" : "off");

/** The VDP panel's text lines: registers decoded, the latch, the FIFO, the DMA. A summary of the
 *  mode and the tables first, then the machine's own decoding of each register. */
export function vdpLines(vdp) {
  const r = vdp.regs.map((h) => parseInt(h, 16)), L = layout(r);
  const status = parseInt(vdp.status, 16);
  const lines = [
    `display ${on(r[1] & 0x40)} · VINT ${on(r[1] & 0x20)} · HINT ${on(r[0] & 0x10)} every ${r[10] + 1} lines · `
      + `DMA ${on(r[1] & 0x10)} · ${L.h40 ? "H40" : "H32"} ${r[1] & 8 ? "V30" : "V28"}`
      + (r[12] & 8 ? " · shadow/highlight" : ""),
    `plane A ${hex(L.planeA, 4)} · B ${hex(L.planeB, 4)} · window ${hex(L.window, 4)} · sprites ${hex(L.sprites, 4)} · `
      + `H-scroll ${hex(L.hscroll, 4)} · ${L.planeW}x${L.planeH} cells · background ${L.bg >> 4}:${L.bg & 15}`,
    `latch: ${codeName(vdp.code)} at ${vdp.addr} · auto-increment ${r[15]}${vdp.pending ? " · second word pending" : ""}`,
    `status ${vdp.status}: ${STATUS.filter(([b]) => status & b).map(([, n]) => n).join(", ") || "-"} · HV ${vdp.hv}`,
    `FIFO ${vdp.fifo.length}/4` + (vdp.fifo.length ? "" : " (empty)"),
    ...vdp.fifo.map((f) => `  ${codeName(f.code)} ${f.addr} <- ${f.value}`),
    vdp.dma ? `DMA ${vdp.dma.kind} from ${vdp.dma.source}: ${vdp.dma.left} left` : "no DMA",
  ];
  if (vdp.decoded?.length) lines.push("", ...vdp.decoded);
  return lines;
}

/** CRAM's 64 words as [r, g, b] each, flat. */
export function cramTable(cram) {
  const t = new Uint8Array(64 * 3);
  for (let i = 0; i < 64; i++) t.set(cramRgb((cram[i * 2] << 8) | cram[i * 2 + 1]), i * 3);
  return t;
}

/** CRAM indexes as RGBA; colour 0 of a palette shows `bg` (a CRAM index) when it is not null. */
export function indexRgba(pixels, pal, bg, out) {
  for (let i = 0; i < pixels.length; i++) {
    const c = (bg !== null && !(pixels[i] & 15) ? bg : pixels[i]) * 3, o = i * 4;
    out[o] = pal[c]; out[o + 1] = pal[c + 1]; out[o + 2] = pal[c + 2]; out[o + 3] = 255;
  }
}

/** What the Z80 is doing, from the state's `z80`: held in reset, stopped by the bus request,
 *  waiting for the 68000's bus or holding it (through its bank window or at the VDP's ports),
 *  halted, or running (perhaps asked for its bus, which it gives before its next bus cycle). */
export function z80Bus(z) {
  if (z.reset) return "held in reset";
  if (z.wait === "busreq") return "stopped by the bus request: the 68000 has its bus";
  if (z.wait === "wait") return "waiting: a wait state on its bus";
  if (z.wait) {
    const [via, what] = z.wait.split(": ");
    return what === "wait states" ? `holding the 68000's bus (${via}): wait states`
      : `waiting for the 68000's bus (${via}): the 68000 ends its bus cycle`;
  }
  if (z.halted) return "halted, waiting for an interrupt";
  if (z.busreq && !z.granted) return "running, asked for its bus: stops before its next bus cycle";
  return "running";
}

const flag = (v) => (v ? 1 : 0);
const addrLink = (h) => `<a class="z80-addr" data-addr="${h}" title="Show $${h} in a memory window">${h}</a>`;
const Z80_REGS = [["af", "af"], ["bc", "bc"], ["de", "de"], ["hl", "hl"], ["af'", "af2"], ["bc'", "bc2"], ["de'", "de2"],
  ["hl'", "hl2"], ["ix", "ix"], ["iy", "iy"], ["sp", "sp"], ["pc", "pc"], ["i", "i"], ["r", "r"], ["memptr", "memptr"]];
const Z80_ADDRS = new Set(["bc", "de", "hl", "ix", "iy", "sp", "pc", "memptr"]);

/** The Z80 window's body: the instruction and the bus state, the registers (the alternate set,
 *  I, R and MEMPTR; changed ones lit, those holding addresses link to the memory window), the
 *  flags, IM, the enables and the INT line, and the disassembly `lines` ({ pc, bytes, text }, as
 *  the WASM `z80_dasm` gives them) with the instruction running marked and the addresses in
 *  `bps` (numbers) shown as breakpoints. `z` and `p` are the Z80's state now and before;
 *  `codeBank`, when given, the bank the code comes from, shown beside the disassembly. `more`,
 *  when given, the rows ([name, text]) after the bus's, in place of the Mega Drive's bank window. */
export function z80Html(z, p, lines, bps, codeBank, more) {
  const row = (name, text) => `<tr><td class="stage">${name}</td><td>${esc(text)}</td></tr>`;
  const bank = parseInt(z.bank, 16);
  const head = [
    row("instruction", z.instr?.text ?? "—"), row("next", z.next?.text ?? "—"), row("bus", z80Bus(z)),
    ...(more ?? [["bank", `$8000-$FFFF shows the 68000's ${hex(bank, 6)}-${hex(bank + 0x7FFF, 6)}`]]).map(([n, t]) => row(n, t)),
  ];
  const regs = Z80_REGS.map(([name, k]) => {
    const v = z[k], lit = p && p[k] !== v ? "chg" : "";
    return `<span class="${lit}">${name.padEnd(4)}${Z80_ADDRS.has(k) ? addrLink(v) : v}</span>`;
  });
  regs.push(`<span>flags ${esc(z.flags)}</span>`);
  const ints = `IM ${z.im} · IFF1 ${flag(z.iff1)} · IFF2 ${flag(z.iff2)} · INT ${z.int ? "asserted" : "clear"}`;
  const cur = parseInt(z.instr?.pc ?? z.pc, 16);
  const dasm = lines.map((l) => {
    const at = parseInt(l.pc, 16), cls = [at === cur ? "cur" : "", bps.has(at) ? "bp" : ""].filter(Boolean).join(" ");
    return `<tr data-pc="${l.pc}"${cls ? ` class="${cls}"` : ""}><td>${at === cur ? "▶" : bps.has(at) ? "●" : ""}</td>`
      + `<td>${addrLink(l.pc)}</td><td class="t-dim">${esc(l.bytes)}</td><td>${esc(l.text)}</td></tr>`;
  });
  return `<table class="dbg-table">${head.join("")}</table>`
    + `<h3>Registers</h3><div class="dbg-regs">${regs.join("")}</div><div>${esc(ints)}</div>`
    + `<h3>Disassembly${codeBank === undefined || codeBank === null ? "" : ` <span class="t-dim">bank ${esc(String(codeBank))}</span>`}</h3>`
    + `<table class="dbg-table z80-dasm" title="Click a line to set or clear a breakpoint there">${dasm.join("")}</table>`;
}

/** `count` Z80 instructions around `pc`, about `before` of them before it: `dasm(addr, n)` gives
 *  n instructions from addr ({ pc, bytes, text }). The Z80's instructions are 1 to 4 bytes, so the
 *  ones before the PC are found by decoding from up to 4 * `before` bytes back, the furthest start
 *  that lands on the PC winning (code falls into step within a few instructions). */
export function dasmAround(dasm, pc, before = 8, count = 24) {
  let prefix = [];
  for (let back = Math.min(4 * before, pc); back > 0; back--) {
    const lines = dasm(pc - back, back + 1);
    const at = lines.findIndex((l) => parseInt(l.pc, 16) === pc);
    if (at >= 0) {
      prefix = lines.slice(Math.max(0, at - before), at);
      break;
    }
  }
  return [...prefix, ...dasm(pc, count - prefix.length)];
}

// ---- the Sound window (web/panels/md-sound.js): the YM2612 and the PSG ----

/** Samples per step of the LFO's 7-bit counter, by rate ($22 bits 2-0), as genesis/sound/ym/lfo.rs. */
const LFO_PERIODS = [108, 77, 71, 67, 62, 44, 8, 5];
/** An operator's attenuation at its quietest (10 bits), and the PSG's volume that is off. */
const MAX_ATT = 1023, PSG_OFF = 15;

/** Each algorithm's four operators (1-4) placed on a grid ([column, row]), the modulations
 *  between them ([from, to]) and its carriers, the operators heard: from the YM2612's manual. */
export const ALGORITHMS = [
  { at: [[0, 0], [1, 0], [2, 0], [3, 0]], links: [[1, 2], [2, 3], [3, 4]], carriers: [4] },
  { at: [[0, 0], [0, 1], [1, 0], [2, 0]], links: [[1, 3], [2, 3], [3, 4]], carriers: [4] },
  { at: [[1, 0], [0, 1], [1, 1], [2, 0]], links: [[2, 3], [3, 4], [1, 4]], carriers: [4] },
  { at: [[0, 0], [1, 0], [1, 1], [2, 0]], links: [[1, 2], [2, 4], [3, 4]], carriers: [4] },
  { at: [[0, 0], [1, 0], [0, 1], [1, 1]], links: [[1, 2], [3, 4]], carriers: [2, 4] },
  { at: [[0, 1], [1, 0], [1, 1], [1, 2]], links: [[1, 2], [1, 3], [1, 4]], carriers: [2, 3, 4] },
  { at: [[0, 0], [1, 0], [1, 1], [1, 2]], links: [[1, 2]], carriers: [2, 3, 4] },
  { at: [[0, 0], [1, 0], [2, 0], [3, 0]], links: [], carriers: [1, 2, 3, 4] },
];

/** Algorithm `n` (0-7) as a small SVG: the operators as numbered boxes, carriers filled, a line
 *  for each modulation. */
export function algorithmSvg(n) {
  const a = ALGORITHMS[n & 7], CW = 13, RH = 9, BW = 9, BH = 7;
  const box = (op) => { const [c, r] = a.at[op - 1]; return { x: c * CW + 1, y: r * RH + 1 }; };
  const lines = a.links.map(([f, t]) => {
    const p = box(f), q = box(t);
    return `<line x1="${p.x + BW}" y1="${p.y + BH / 2}" x2="${q.x}" y2="${q.y + BH / 2}"/>`;
  });
  const boxes = [1, 2, 3, 4].map((op) => {
    const { x, y } = box(op), carrier = a.carriers.includes(op);
    return `<rect x="${x}" y="${y}" width="${BW}" height="${BH}" class="${carrier ? "car" : "mod"}"/>`
      + `<text x="${x + BW / 2}" y="${y + BH - 1}">${op}</text>`;
  });
  const w = Math.max(...a.at.map(([c]) => c)) * CW + BW + 2, h = Math.max(...a.at.map(([, r]) => r)) * RH + BH + 2;
  return `<svg class="ym-alg" data-alg="${n & 7}" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">`
    + `<title>algorithm ${n & 7}: carriers ${a.carriers.join(", ")}</title>${lines.join("")}${boxes.join("")}</svg>`;
}

const bar = (frac, max = 40) => `<span class="lvl" style="width:${Math.round(Math.max(0, Math.min(1, frac)) * max)}px"></span>`;
const yes = (v) => (v ? "on" : "off");

/** Whether an operator makes no sound: its envelope is off, or it is attenuated all the way. */
export const opSilent = (o) => o.phase === "off" || o.level >= MAX_ATT;

/** Whether a channel makes no sound: panned off, or all its carriers silent. Channel 6 (n 5)
 *  with the DAC on is the DAC's. */
export function channelSilent(ch, n, dacOn) {
  if (ch.pan === "off") return true;
  if (n === 5 && dacOn) return false;
  return ALGORITHMS[ch.algorithm & 7].carriers.every((op) => opSilent(ch.operators[op - 1]));
}

/** The YM2612's global state as lines: the LFO, the timers with their counters, channel 3's
 *  mode, the DAC and busy. `ym` is the state's `sound.ym`; `rate` the YM2612's sample rate (the
 *  description's `audio.rate`), which gives the LFO's frequency (left out without it). */
export function ymHeader(ym, rate) {
  const lfoHz = rate ? ` (${(rate / (128 * LFO_PERIODS[ym.lfo.rate & 7])).toFixed(2)} Hz)` : "";
  const timer = (name, t, top) => `timer ${name} period ${t.period} · count ${t.counter}/${top} · `
    + `${t.load ? "counting" : "stopped"} · flag ${t.enabled ? "enabled" : "disabled"}${t.overflowed ? " · overflowed" : ""}`;
  return [
    `LFO ${yes(ym.lfo.on)} · rate ${ym.lfo.rate}${lfoHz} · channel 3 ${ym.ch3mode} · `
      + `DAC ${yes(ym.dac.on)} · ${ym.busy ? "busy" : "ready"}`,
    timer("A", ym.timers.a, 1024),
    timer("B", ym.timers.b, 256),
  ];
}

/** The six channels as table rows: the algorithm's diagram, feedback, pan, note and Hz, AMS and
 *  FMS, and each operator's key, envelope phase and a level bar. Silent channels and operators
 *  are dimmed (class `off`). */
export function ymChannelRows(ym) {
  return ym.channels.map((ch, n) => {
    const ops = ch.operators.map((o, k) => {
      const title = `operator ${k + 1}: ${o.key ? "key on" : "key off"}, ${o.phase}, attenuation ${o.level}`
        + `, TL ${o.tl}, MUL ${o.mul}, DT ${o.dt}${o.ssg & 8 ? `, SSG-EG ${o.ssg & 7}` : ""}`;
      return `<td class="ym-op${opSilent(o) ? " off" : ""}" title="${esc(title)}">${o.key ? "●" : "○"} ${esc(o.phase.padEnd(7))}`
        + `${bar((MAX_ATT - o.level) / MAX_ATT, 32)}</td>`;
    });
    const hz = ch.note.hz;
    return `<tr class="ym-ch${channelSilent(ch, n, ym.dac.on) ? " off" : ""}" data-ch="${n + 1}"><td>ch${n + 1}</td>`
      + `<td>${algorithmSvg(ch.algorithm)}</td><td title="feedback">FB ${ch.feedback}</td><td title="pan">${esc(ch.pan)}</td>`
      + `<td title="block ${ch.block}, F-number ${ch.fnum}">${esc(ch.note.name || "—")} ${Number(hz).toFixed(2)} Hz</td>`
      + `<td title="AM sensitivity, FM sensitivity">AMS ${ch.ams} FMS ${ch.fms}</td>${ops.join("")}</tr>`;
  }).join("");
}

/** The DAC's row: on (in channel 6's place) or off, and its value. */
export function dacRow(ym) {
  const v = ym.dac.value;
  return `<tr class="ym-dac${ym.dac.on ? "" : " off"}"><td>DAC</td><td colspan="5">${ym.dac.on ? "on, in channel 6's place" : "off"}`
    + ` · value ${hex(v, 2)} (${v - 128})</td><td colspan="4">${bar(Math.abs(v - 128) / 128, 32)}</td></tr>`;
}

/** The PSG's rows: three tones (period, Hz, volume bar) and the noise (white or periodic, rate,
 *  volume bar). Tones are numbered 0-2, as the state, the PSG lane and the noise's "tone 2" name
 *  them. A volume of 15 is off: dimmed. Periods 0 and 1 make no tone: Sega's chip holds the
 *  output high (genesis/sound/psg.rs), so they show "held high", not the state's Hz.
 *  `psg` is the state's `sound.psg`. */
export function psgRows(psg) {
  const vol = (v) => `${bar((PSG_OFF - v) / PSG_OFF)} ${v === PSG_OFF ? "off" : v ? `-${v * 2} dB` : "0 dB"}`;
  const tones = psg.tones.map((t, n) => `<tr class="psg-tone${t.volume >= PSG_OFF ? " off" : ""}"><td>tone ${n}</td>`
    + `<td>period ${t.period}</td><td>${t.period <= 1 ? "— held high" : `${Number(t.hz).toFixed(2)} Hz`}</td><td>${vol(t.volume)}</td></tr>`);
  const z = psg.noise;
  const rate = /^\d+$/.test(z.rate) ? `period ${z.rate}` : `rate of ${z.rate}`;
  return tones.join("") + `<tr class="psg-noise${z.volume >= PSG_OFF ? " off" : ""}"><td>noise</td><td>${esc(z.mode)}</td>`
    + `<td>${esc(rate)}</td><td>${vol(z.volume)}</td></tr>`;
}

/** The Sound window's body from the state's `sound`: the YM2612's header, its six channels and
 *  the DAC, then the PSG. `rate` as ymHeader's. */
export function soundHtml(sound, rate) {
  const ym = sound.ym;
  return `<pre class="ym-head">${esc(ymHeader(ym, rate).join("\n"))}</pre>`
    + `<h3>YM2612</h3><table class="ym-chs">${ymChannelRows(ym)}${dacRow(ym)}</table>`
    + `<h3>PSG</h3><table class="psg">${psgRows(sound.psg)}</table>`;
}

/** A window's "break on" menu (MD.breakMenu or MD.soundBreakMenu) as checkboxes, and a select of
 *  what may follow for those that take one. */
export const breakMenuHtml = (menu) => menu.map((m) => `<label class="t-check" title="${m.title}"><input type="checkbox" data-break="${m.id}"> ${m.label}</label>`
  + (m.args ? `<select data-arg="${m.id}" aria-label="${m.label}: which">${m.args.map(([v, l]) => `<option value="${v}">${l}</option>`).join("")}</select>` : "")).join(" ");

/** The breakpoints a menu's choices make ({ id: argument }, "" for none), in the menu's order. */
export const breakList = (menu, breaks) => menu.filter((m) => m.id in breaks).map((m) => (breaks[m.id] ? `${m.id}:${breaks[m.id]}` : m.id));

/** Wires a "break on" menu drawn by breakMenuHtml inside `el`: sets it from `saved` ({ id:
 *  argument }, as breakList takes it; an argument not saved is the menu's first) and calls
 *  `onChange()` when a choice changes. Returns
 *  `{ list(), breaks() }`: the breakpoints, and the choices to keep in a layout. */
export function bindBreakMenu(el, menu, saved, onChange, signal) {
  const breaks = Object.fromEntries(Object.entries(saved ?? {}).filter(([id]) => menu.some((m) => m.id === id)));
  // a choice that needs an argument starts at its first
  const args = Object.fromEntries(menu.map((m) => [m.id, breaks[m.id] ?? m.args?.[0]?.[0] ?? ""]));
  for (const m of menu) {
    el.querySelector(`[data-break="${m.id}"]`).checked = m.id in breaks;
    if (m.args) el.querySelector(`[data-arg="${m.id}"]`).value = args[m.id];
  }
  el.addEventListener("change", (e) => {
    const { break: id, arg } = e.target.dataset;
    if (arg) {
      if (!(arg in args)) return;
      args[arg] = e.target.value;
      if (!(arg in breaks)) return;
      breaks[arg] = args[arg];
    } else if (id && id in args) {
      if (e.target.checked) breaks[id] = args[id] ?? "";
      else delete breaks[id];
    } else return;
    onChange();
  }, { signal });
  return { list: () => breakList(menu, breaks), breaks: () => ({ ...breaks }) };
}

/** What a bus owner from the state means, the Z80's two ways of taking the 68000's bus spelled out. */
const OWNERS = { "Z80 bank window": "the Z80, through its bank window", "Z80 VDP port": "the Z80, at the VDP's ports ($7F00)" };

/** The Z80's bus as the 68000 asked for it: taken, asked for and not yet given, or the Z80's. */
function z80BusLine(z) {
  if (z.granted) return "bus taken by the 68000";
  if (!z.busreq) return "has its bus";
  return z.reset ? "bus asked for: no grant while held in reset (the 68000 may use its space)"
    : "bus asked for, granted when it stops before its next bus cycle";
}

const main = (x) => (x?.file === "main.s" ? x.line : undefined);
const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;

// MD.cpuSections replaces the old view's drawCpu and drawSystem.
/** The Mega Drive as the debugger's session and windows see it. No DOM. */
export const MD = {
  target: "genesis",
  cpu: "68000",
  spaces: ["cpu", "vram", "cram", "vsram", "z80", "frame"],
  labels: { cpu: "68000 (ROM, RAM)", vram: "VRAM", cram: "CRAM", vsram: "VSRAM", z80: "Z80 (RAM, bank window)", frame: "frame buffer" },
  spaceAddress: (space) => (space === "cpu" ? "00FF0000" : "00000000"),
  kinds: KINDS,
  /** Always on. */
  alwaysBreak: ["unmapped", "tmss"],
  /** The breakpoints the Z80 window's "break on" menu offers: `id` is the breakpoint, `args` (when
   *  given) what may follow it after a colon, "" for none. The window's lines add `z80pc:XXXX`
   *  and its Step Z80 a one-shot `z80step`. */
  breakMenu: [
    { id: "z80int", label: "Z80 interrupt", title: "The Z80 takes an interrupt" },
    { id: "z80bank", label: "bank window", title: "The Z80 reads or writes the 68000's bus through its bank window" },
  ],
  /** The Z80 window's view (web/panels/z80.js): its kind, the state path of the Z80 and the space
   *  its code is disassembled from. */
  z80View: { kind: "md-z80", modes: ["md"], path: "z80", space: "z80" },
  /** The Sound window's "break on" menu, as breakMenu. */
  soundBreakMenu: [
    {
      id: "ymkey", label: "key on", title: "The YM2612 keys an operator on",
      args: [["", "any channel"], ...[1, 2, 3, 4, 5, 6].map((n) => [String(n), "ch" + n])],
    },
    { id: "ymtimer", label: "timer", title: "A YM2612 timer overflows", args: [["", "A or B"], ["A", "A"], ["B", "B"]] },
  ],
  options: () => ({}),
  startMessage: () => "",
  /** The CPU window: the 68000's instruction, prefetch, bus and wait, its registers, the system. */
  cpuSections(s, p) {
    const c = s.cpu, q = p?.cpu, where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
    const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
    const rows = [
      ...(c.exception ? [row("exception", c.exception)] : []),
      row("instruction", c.instr ? `${c.instr.pc}  ${c.instr.text}` : "—", where(c.instr)),
      row("next", c.next ? c.next.pc : "—", where(c.next)),
      row("bus", c.bus ?? "idle"),
      row("wait", c.wait ?? "none"),
      row("SR", `${c.sr}  ${c.flags}`),
    ];
    const regs = [];
    c.d.forEach((v, i) => regs.push(changedCell("d" + i, v, q?.d[i])));
    c.a.forEach((v, i) => regs.push(changedCell("a" + i, v, q?.a[i])));
    for (const k of ["usp", "ssp", "pc", "sr", "ird", "irc"]) regs.push(changedCell(k, c[k], q?.[k]));
    const z = s.z80;
    const system = [
      `IPL ${s.irq.ipl} · VINT ${s.vdp.vint ? "pending" : "-"} · HINT ${s.vdp.hint ? "pending" : "-"} · bus owner ${OWNERS[s.busowner] ?? s.busowner}`,
      `Z80 ${z80BusLine(z)} · ${z.reset ? "held in reset" : "out of reset"} · bank ${z.bank}`,
      `pad 1: ${heldNames(s.pad, "genesis")} · TMSS ${s.tmss ? "unlocked" : "locked"}`,
      `frame ${s.frame} · line ${s.scanline} · pixel ${s.pixel}`,
    ];
    return [
      { title: "68000", html: `<table class="dbg-table">${rows.join("")}</table>` },
      { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
      { title: "System", html: `<pre class="dbg-pre">${esc(system.join("\n"))}</pre>` },
    ];
  },
  /** The instruction's line the strongest, the prefetched one's faintly. */
  sourceLines(s) {
    const bars = [];
    if (main(s.cpu.next) !== undefined) bars.push([s.cpu.next.line, "dbg-s1"]);
    if (main(s.cpu.instr) !== undefined) bars.push([s.cpu.instr.line, "dbg-s4"]);
    return bars;
  },
  focusLine: (s) => main(s.cpu.instr) ?? main(s.cpu.next),
  position: (s) => `frame ${s.frame} · line ${s.scanline}`,
  hereSkip: ["68k", "bus"],
  /** The window a stop is about, brought to the front: the Z80's for its breakpoints, the Sound
   *  window for the YM2612's. */
  stopWindow: (stop) => (/^Z80 /.test(stop.text) ? "md-z80" : /^YM2612 /.test(stop.text) ? "md-sound" : null),
};
