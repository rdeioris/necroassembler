// The Mega Drive's panels in the debugger (web/debugger.js keeps what every machine shares): the
// 68000's instruction, prefetch, bus cycle and wait with their lines tinted in the editor, its
// registers and SR, the system's lines (IPL, the bus owner, the Z80's bus, reset and bank, the
// pad, TMSS), and the VDP column: the display, the planes, the window, the sprites, the tiles and
// CRAM over one canvas, decoded here from the VDP's memories, with its registers, latch, FIFO and
// DMA under it.
//
// The VDP's memories are read only on a full refresh, and only those the open tab draws: while
// the program runs (light refreshes) the picture keeps the last one read, with the beam moving.

import { heldNames } from "./pad.js";

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");
const be16 = (m, a) => (m[a & 0xFFFF] << 8) | m[(a + 1) & 0xFFFF];

/** The search's event kinds: [kind, label]. Some kinds are emitted on two lanes, and the search
 *  finds both: "read" is a bus read (`bus`) and a VDP read-ahead (`FIFO`); "fill" and "copy" are a
 *  DMA's span (`DMA`) and each byte or word it writes (`slots`). */
export const KINDS = [
  ["", "any event"], ["instr", "instruction"], ["exception", "exception"], ["irq", "interrupt raised"],
  ["iack", "interrupt acknowledged"], ["fetch", "bus fetch"], ["read", "read (bus or VDP)"],
  ["write", "bus write"], ["tas", "TAS"], ["wait", "68000 waiting"], ["reg", "VDP register"],
  ["command", "VDP command"], ["data", "VDP data ignored"], ["push", "FIFO entry written"],
  ["drain", "FIFO entry drained"], ["full", "FIFO full"], ["dma", "DMA bus cycle"],
  ["68000", "DMA from the 68000"], ["fill", "DMA fill"], ["copy", "DMA copy"],
  ["external", "external slot"], ["refresh", "refresh slot"], ["name", "name table slot"],
  ["pattern", "pattern slot"], ["sprite", "sprite slot"], ["H-scroll", "H-scroll slot"], ["idle", "idle slot"],
  ["active", "active line"], ["vblank", "vblank line"], ["hblank", "hblank"], ["interlace", "interlace"], ["z80", "Z80 bus, reset, bank"],
  ["ym", "YM2612 write"], ["psg", "PSG write"], ["pad", "pad"],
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
function nibble(vram, n, px, py) {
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
const cellEntry = (vram, base, wCells, cx, cy) => be16(vram, base | (((cy * wCells + cx) * 2) & 0x1FFF));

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
function cramTable(cram) {
  const t = new Uint8Array(64 * 3);
  for (let i = 0; i < 64; i++) t.set(cramRgb((cram[i * 2] << 8) | cram[i * 2 + 1]), i * 3);
  return t;
}

/** CRAM indexes as RGBA; colour 0 of a palette shows `bg` (a CRAM index) when it is not null. */
function indexRgba(pixels, pal, bg, out) {
  for (let i = 0; i < pixels.length; i++) {
    const c = (bg !== null && !(pixels[i] & 15) ? bg : pixels[i]) * 3, o = i * 4;
    out[o] = pal[c]; out[o + 1] = pal[c + 1]; out[o + 2] = pal[c + 2]; out[o + 3] = 255;
  }
}

const TILES_ROW = 64; // tiles per row in the Tiles tab: 2048 tiles are 512x256 pixels
const SWATCH = 16;

/** Mounts the Mega Drive's panels. `ctx` gives the page's $, the session's abort signal and what
 *  the panels call back into the shared page (see psx-view.js). */
export async function mountView({ $, signal, refresh }) {
  const listen = (el, ev, fn) => el.addEventListener(ev, fn, { signal });
  for (const el of document.querySelectorAll(".dbg-psx")) el.hidden = true;
  for (const el of document.querySelectorAll(".dbg-md")) el.hidden = false;

  const canvas = $("dbgmdcanvas"), ctx = canvas.getContext("2d"), info = $("dbgmdinfo");
  const palSelect = $("dbgmdpal"), spriteUl = $("dbgmdsprites"), view = $("dbgmdview");
  let tab = "display";
  // the last full draw: its picture, what draws over it, and what hovering asks
  let pic = null;
  const images = new Map(); // ImageData by size, reused
  const imageOf = (w, h) => {
    const k = w + "x" + h;
    if (!images.has(k)) images.set(k, new ImageData(w, h));
    return images.get(k);
  };
  let planeBuf = null;

  // the tab's buttons and the controls only it has; the page keeps them across sessions, so a
  // new session starts by showing its own tab
  function applyTab(name) {
    tab = name;
    for (const b of document.querySelectorAll("#dbgmdtabs [data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
    palSelect.hidden = name !== "tiles";
    spriteUl.hidden = name !== "sprites";
    info.textContent = "";
  }
  function setTab(name) {
    applyTab(name);
    refresh();
  }
  applyTab(tab);
  for (const b of document.querySelectorAll("#dbgmdtabs [data-tab]")) listen(b, "click", () => setTab(b.dataset.tab));
  listen(palSelect, "change", () => refresh());
  listen($("dbgmdbig"), "click", () => view.classList.toggle("big"));

  // canvas pixel under the pointer: the canvas keeps its aspect (object-fit: contain)
  listen(canvas, "mousemove", (e) => {
    if (!pic?.hover) return;
    const r = canvas.getBoundingClientRect();
    const k = Math.min(r.width / canvas.width, r.height / canvas.height);
    const x = Math.floor((e.clientX - r.left - (r.width - canvas.width * k) / 2) / k);
    const y = Math.floor((e.clientY - r.top - (r.height - canvas.height * k) / 2) / k);
    info.textContent = x >= 0 && y >= 0 && x < canvas.width && y < canvas.height ? pic.hover(x, y) : "";
  });
  listen(canvas, "mouseleave", () => { info.textContent = ""; });

  function show(img, overlay, hover) {
    if (canvas.width !== img.width) canvas.width = img.width;
    if (canvas.height !== img.height) canvas.height = img.height;
    pic = { img, overlay, hover };
  }
  function paint(s) {
    if (!pic) return;
    ctx.putImageData(pic.img, 0, 0);
    pic.overlay?.(s);
  }

  const regsOf = (s) => s.vdp.regs.map((h) => parseInt(h, 16));
  const pri = (p) => (p ? "high" : "low");
  const sourceText = (q) => (q.tile === null ? `${q.layer}: palette ${q.pal} colour ${q.index & 15}`
    : `${q.layer}: tile ${hex(q.tile, 3)} palette ${q.pal} colour ${q.index & 15} ${pri(q.pri)}`);

  // the frame buffer, with what the Display and Sprites tabs need for hovering
  function drawFrame(s, dbg, outline) {
    const r = regsOf(s), L = layout(r);
    const frame = dbg.memory(0, 320 * 240 * 2, "frame"), vram = dbg.memory(0, 0x10000, "vram");
    const vsram = dbg.memory(0, 80, "vsram");
    const img = imageOf(L.width, L.height);
    frameRgba(frame, L.width, L.height, 320, img.data);
    const sprites = spriteList(vram, L.sprites, L.h40);
    const overlay = (now) => {
      if (outline) {
        ctx.strokeStyle = "#ff4fd8";
        for (const sp of sprites) ctx.strokeRect(sp.x + 0.5, sp.y + 0.5, sp.w - 1, sp.h - 1);
      }
      // the beam: its line and, on it, its pixel
      const line = now.vdp.line, px = now.vdp.pixel;
      if (line < L.height) {
        ctx.fillStyle = "#7dff4f80";
        ctx.fillRect(0, line, L.width, 1);
        if (px < L.width) { ctx.fillStyle = "#ffffff"; ctx.fillRect(px - 1, line - 1, 3, 3); }
      }
    };
    show(img, overlay, (x, y) => {
      const w = (frame[(y * 320 + x) * 2] << 8) | frame[(y * 320 + x) * 2 + 1];
      const shade = ["", " shadow", " highlight", ""][(w >> 9) & 3];
      return `(${x},${y}) BGR ${hex(w & 0x1FF, 3)}${shade} · ${sourceText(pixelSource(vram, vsram, r, sprites, x, y))}`;
    });
    if (outline) {
      spriteUl.innerHTML = sprites.map((sp) => `<li>#${String(sp.n).padEnd(3)} (${sp.x},${sp.y}) ${sp.w}x${sp.h} tile ${hex(sp.tile, 3)} `
        + `palette ${sp.pal} ${pri(sp.pri)}${sp.hflip ? " H" : ""}${sp.vflip ? " V" : ""} → ${sp.link}</li>`).join("")
        || `<li class="t-dim">no sprites</li>`;
    }
  }

  function drawPlane(s, dbg) {
    const r = regsOf(s), L = layout(r);
    const vram = dbg.memory(0, 0x10000, "vram"), pal = cramTable(dbg.memory(0, 128, "cram"));
    const [base, w, h, name] = tab === "window" ? [L.window, L.windowW, 32, "window"]
      : tab === "a" ? [L.planeA, L.planeW, L.planeH, "plane A"] : [L.planeB, L.planeW, L.planeH, "plane B"];
    const p = planePixels(vram, base, w, h, planeBuf);
    planeBuf = p.pixels;
    const img = imageOf(p.width, p.height);
    indexRgba(p.pixels, pal, L.bg, img.data);
    show(img, null, (x, y) => {
      const cx = x >> 3, cy = y >> 3, e = cellEntry(vram, base, w, cx, cy);
      return `${name} (${x},${y}) cell ${cx},${cy} at ${hex(base | (((cy * w + cx) * 2) & 0x1FFF), 4)}: tile ${hex(e & 0x7FF, 3)} `
        + `palette ${(e >> 13) & 3} colour ${p.pixels[y * p.width + x] & 15} ${pri(e & 0x8000)}`
        + `${e & 0x800 ? " H" : ""}${e & 0x1000 ? " V" : ""}`;
    });
  }

  function drawTiles(dbg) {
    const vram = dbg.memory(0, 0x10000, "vram"), pal = cramTable(dbg.memory(0, 128, "cram"));
    const p = +palSelect.value, W = TILES_ROW * 8;
    const img = imageOf(W, (2048 / TILES_ROW) * 8), d = img.data;
    for (let n = 0; n < 2048; n++) {
      const ox = (n % TILES_ROW) * 8, oy = Math.floor(n / TILES_ROW) * 8;
      for (let i = 0; i < 64; i++) {
        const c = (p * 16 + nibble(vram, n, i & 7, i >> 3)) * 3, o = ((oy + (i >> 3)) * W + ox + (i & 7)) * 4;
        d[o] = pal[c]; d[o + 1] = pal[c + 1]; d[o + 2] = pal[c + 2]; d[o + 3] = 255;
      }
    }
    show(img, null, (x, y) => {
      const n = (y >> 3) * TILES_ROW + (x >> 3);
      return `tile ${hex(n, 3)} at ${hex(n * 32, 4)} · (${x & 7},${y & 7}) colour ${nibble(vram, n, x & 7, y & 7)}`;
    });
  }

  function drawCram(dbg) {
    const cram = dbg.memory(0, 128, "cram"), pal = cramTable(cram), img = imageOf(16 * SWATCH, 4 * SWATCH), d = img.data;
    for (let y = 0; y < img.height; y++) {
      for (let x = 0; x < img.width; x++) {
        const c = ((y / SWATCH | 0) * 16 + (x / SWATCH | 0)) * 3, o = (y * img.width + x) * 4;
        d[o] = pal[c]; d[o + 1] = pal[c + 1]; d[o + 2] = pal[c + 2]; d[o + 3] = 255;
      }
    }
    show(img, null, (x, y) => {
      const i = (y / SWATCH | 0) * 16 + (x / SWATCH | 0), w = (cram[i * 2] << 8) | cram[i * 2 + 1];
      return `palette ${i >> 4} colour ${i & 15} (CRAM ${hex(i * 2, 2)}): ${hex(w, 4)} · R${(w >> 1) & 7} G${(w >> 5) & 7} B${(w >> 9) & 7}`;
    });
  }

  function drawVdp(s, dbg, light) {
    if (!light) {
      if (tab === "display" || tab === "sprites") drawFrame(s, dbg, tab === "sprites");
      else if (tab === "tiles") drawTiles(dbg);
      else if (tab === "cram") drawCram(dbg);
      else drawPlane(s, dbg);
    }
    paint(s);
    $("dbgmdvdplines").textContent = vdpLines(s.vdp).join("\n");
  }

  function drawCpu(s) {
    const c = s.cpu, where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
    const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
    $("dbgmdcpu").innerHTML = [
      ...(c.exception ? [row("exception", c.exception)] : []),
      row("instruction", c.instr ? `${c.instr.pc}  ${c.instr.text}` : "—", where(c.instr)),
      row("next", c.next ? c.next.pc : "—", where(c.next)),
      row("bus", c.bus ?? "idle"),
      row("wait", c.wait ?? "none"),
      row("SR", `${c.sr}  ${c.flags}`),
    ].join("");
  }

  function drawRegs(s, p) {
    const c = s.cpu, q = p?.cpu;
    const cell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;
    const items = [];
    c.d.forEach((v, i) => items.push(cell("d" + i, v, q?.d[i])));
    c.a.forEach((v, i) => items.push(cell("a" + i, v, q?.a[i])));
    for (const k of ["usp", "ssp", "pc", "sr", "ird", "irc"]) items.push(cell(k, c[k], q?.[k]));
    $("dbgmdregs").innerHTML = items.join("");
  }

  function drawSystem(s) {
    const z = s.z80;
    $("dbgmdsys").textContent = [
      `IPL ${s.irq.ipl} · VINT ${s.vdp.vint ? "pending" : "-"} · HINT ${s.vdp.hint ? "pending" : "-"} · bus owner ${s.busowner}`,
      `Z80 ${z.granted ? "bus taken by the 68000" : z.busreq ? "bus asked for, not granted (held in reset)" : "has its bus"} · ${z.reset ? "held in reset" : "out of reset"} · bank ${z.bank}`,
      `pad 1: ${heldNames(s.pad, "genesis")} · TMSS ${s.tmss ? "unlocked" : "locked"}`,
      `frame ${s.frame} · line ${s.scanline} · pixel ${s.pixel}`,
    ].join("\n");
  }

  return {
    target: "genesis",
    spaces: ["cpu", "vram", "cram", "vsram", "z80", "frame"],
    labels: { cpu: "68000 (ROM, RAM)", vram: "VRAM", cram: "CRAM", vsram: "VSRAM", z80: "Z80 RAM", frame: "frame buffer" },
    spaceAddress: (space) => (space === "cpu" ? "00FF0000" : "00000000"),
    /** Always on. */
    breakpoints: ["unmapped", "tmss"],
    kinds: KINDS,
    options: () => ({}),
    startMessage: () => "",
    draw(s, prev, dbg, { light = false } = {}) {
      drawCpu(s);
      drawRegs(s, prev);
      drawSystem(s);
      drawVdp(s, dbg, light);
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
    close() {
      pic = null;
      images.clear();
      planeBuf = null;
      info.textContent = "";
      spriteUl.innerHTML = "";
      view.classList.remove("big");
    },
  };
}

const main = (x) => (x?.file === "main.s" ? x.line : undefined);
const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;

// MD.cpuSections replaces the old view's drawCpu and drawSystem, which Task 7 removes with mountView.
/** The Mega Drive as the debugger's session and windows see it. No DOM. */
export const MD = {
  target: "genesis",
  cpu: "68000",
  spaces: ["cpu", "vram", "cram", "vsram", "z80", "frame"],
  labels: { cpu: "68000 (ROM, RAM)", vram: "VRAM", cram: "CRAM", vsram: "VSRAM", z80: "Z80 RAM", frame: "frame buffer" },
  spaceAddress: (space) => (space === "cpu" ? "00FF0000" : "00000000"),
  kinds: KINDS,
  /** Always on. */
  alwaysBreak: ["unmapped", "tmss"],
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
      `IPL ${s.irq.ipl} · VINT ${s.vdp.vint ? "pending" : "-"} · HINT ${s.vdp.hint ? "pending" : "-"} · bus owner ${s.busowner}`,
      `Z80 ${z.granted ? "bus taken by the 68000" : z.busreq ? "bus asked for, not granted (held in reset)" : "has its bus"} · ${z.reset ? "held in reset" : "out of reset"} · bank ${z.bank}`,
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
  stopWindow: () => null,
};
