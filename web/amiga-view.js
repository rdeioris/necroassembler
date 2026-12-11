// The Amiga as the debugger describes it (AMIGA, below; web/debugger.js keeps what every machine
// shares, web/m68k-view.js the 68000 it shares with the Mega Drive): its spaces, the search's
// event kinds, the CPU tab's System section (Paula's interrupts, both CIAs, the overlay and the
// LED, the joystick and the mouse, the beam), the windows a stop is about, and the decoding of
// the chipset's memories and registers: the DMA slot map, the copper list, the blitter's minterm,
// bitplanes, the frame buffer and Paula's channels. The chipset and Paula panels draw with it.
// No DOM.

import { heldNames } from "./pad.js";
import { esc, m68kSections, sourceLines, focusLine } from "./m68k-view.js";
import { REG_NAMES } from "./tools/amiga/regs.js";
import { mintermExpr } from "./tools/amiga/blitter.js";
import { rateFor } from "./tools/amiga/paula.js";

const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");
const num = (v) => (typeof v === "string" ? parseInt(v, 16) : v);

/** The search's event kinds: [kind, label]. The 68000's (as the Mega Drive's), then the chipset's
 *  lanes: copper, blitter, custom registers, Paula, the CIAs, the slot map, the beam, the pad. */
export const KINDS = [
  ["", "any event"], ["instr", "instruction"], ["exception", "exception"], ["int", "interrupt requested"],
  ["iack", "interrupt acknowledged"], ["ipl", "68000 IPL level"], ["fetch", "bus fetch"], ["read", "bus read"],
  ["write", "bus write"], ["tas", "TAS"], ["wait", "68000 waiting"],
  ["MOVE", "copper MOVE"], ["WAIT", "copper WAIT"], ["SKIP", "copper SKIP"], ["waiting", "copper waiting"],
  ["blit", "blit"], ["custom", "custom register write"],
  ["block", "audio block started"], ["on", "audio DMA on"], ["off", "audio DMA off"], ["dat", "audio direct word"],
  ["underflow", "CIA timer underflow"], ["alarm", "CIA TOD alarm"], ["icr", "CIA ICR read"],
  ["port", "CIA port write"], ["reg", "CIA register write"],
  ["dma", "DMA slot"], ["cpu", "CPU and free slots"],
  ["line", "line"], ["vblank", "vblank line"], ["window", "display window line"], ["input", "joystick or mouse"],
];

/** Paula's output rate and the machine's ticks per sample (amiga/timing.rs's SAMPLE_TICKS). */
export const SAMPLE_RATE = 44061, SAMPLE_CYCLES = 161;

/** A DMA slot's owner by its code in the slot map (Owner::code in amiga/agnus/mod.rs). */
export function slotName(code) {
  if (code === 1) return "refresh";
  if (code === 2) return "disk";
  if (code >= 3 && code <= 6) return `audio ${code - 3}`;
  if (code >= 7 && code <= 14) return `sprite ${code - 7}`;
  if (code >= 15 && code <= 20) return `bitplane ${code - 14}`;
  if (code === 21) return "copper";
  if (code === 22) return "blitter";
  if (code === 23) return "CPU";
  return "free";
}

// one colour per owner code: free and refresh greys, disk brown, audio greens, sprites purples,
// bitplanes blues, the copper orange, the blitter red, the CPU yellow
const SLOT_COLOURS = [
  "#202020", "#606060", "#8a5a2b",
  "#2e7d32", "#43a047", "#66bb6a", "#a5d6a7",
  "#4a148c", "#6a1b9a", "#7b1fa2", "#8e24aa", "#ab47bc", "#ba68c8", "#ce93d8", "#e1bee7",
  "#0d47a1", "#1565c0", "#1e88e5", "#42a5f5", "#64b5f6", "#90caf9",
  "#ef6c00", "#d32f2f", "#fdd835",
];

/** The colour the slot map draws an owner code in. */
export const slotColour = (code) => SLOT_COLOURS[code] ?? SLOT_COLOURS[0];

const regName = (off) => REG_NAMES[off & 0x1FE] ?? `$${hex(off & 0x1FE, 3)}`;

/** One copper instruction (IR1, IR2) as the copper panel lists it. */
function copperText(ir1, ir2) {
  if (!(ir1 & 1)) return `MOVE ${regName(ir1)},$${hex(ir2, 4)}`;
  const op = ir2 & 1 ? "SKIP" : "WAIT";
  let text = `${op} $${hex(ir1 >> 8, 2)},$${hex(ir1 & 0xFE, 2)}`;
  // the compare masks (IR2 bits 14-8 vertical, 7-1 horizontal; the vertical position's bit 7 is
  // always compared, so its mask has bit 7 set), only when some bit isn't compared
  const vm = 0x80 | ((ir2 >> 8) & 0x7F), hm = ir2 & 0xFE;
  if (vm !== 0xFF || hm !== 0xFE) text += ` mask $${hex(vm, 2)},$${hex(hm, 2)}`;
  if (!(ir2 & 0x8000)) text += " blitter"; // BFD clear: it also waits for the blitter
  if (ir1 === 0xFFFF && ir2 === 0xFFFE) text += " (end)";
  return text;
}

/** The copper list in `words` (big-endian bytes from chip RAM at `base`) as [{ addr, text, here }],
 *  `here` on the instruction at the copper's `pc`. */
export function copperList(words, base, pc) {
  const list = [];
  for (let i = 0; i + 3 < words.length; i += 4) {
    const ir1 = (words[i] << 8) | words[i + 1], ir2 = (words[i + 2] << 8) | words[i + 3], addr = base + i;
    list.push({ addr, text: copperText(ir1, ir2), here: addr === pc });
  }
  return list;
}

/** The blitter's minterm (BLTCON0's LF) as an expression: "AB + aC" for $CA, lower case NOT. */
export const minterm = (lf) => mintermExpr(lf);

/** `planes` bitplanes from chip RAM as colour indices, a Uint8Array of w x h: plane p (0-based) at
 *  `pointers[p]` (numbers or the state's hex strings), each row w / 8 bytes, then the modulo
 *  (`modulos[0]` for the odd planes 1, 3, 5, `modulos[1]` for the even ones) added. */
export function decodePlanes(chip, pointers, modulos, planes, w, h) {
  const out = new Uint8Array(w * h), n = chip.length, rowBytes = w >> 3;
  for (let p = 0; p < planes; p++) {
    const mod = modulos[p & 1] ?? 0, bit = 1 << p;
    let at = num(pointers[p]);
    for (let y = 0, row = 0; y < h; y++, row += w) {
      const start = ((at % n) + n) % n; // the row's first byte, wrapped into chip RAM
      for (let x = 0; x < w; x++) {
        const b = chip[(start + (x >> 3)) % n];
        if ((b >> (7 - (x & 7))) & 1) out[row + x] |= bit;
      }
      at += rowBytes + mod;
    }
  }
  return out;
}

/** The frame buffer's pixels (little-endian 0RGB words, 4 bits a component) as RGBA, each
 *  component times 17. `out` is reused when given. */
export function frameToRgba(bytes, w, h, out = new Uint8ClampedArray(w * h * 4)) {
  for (let i = 0; i < w * h; i++) {
    const v = bytes[i * 2] | (bytes[i * 2 + 1] << 8), o = i * 4;
    out[o] = ((v >> 8) & 15) * 17; out[o + 1] = ((v >> 4) & 15) * 17; out[o + 2] = (v & 15) * 17; out[o + 3] = 255;
  }
  return out;
}

/** The frame buffer (amiga/timing.rs): 800 x 572 pixels, two high-res columns a low-res pixel and
 *  two rows a line, from low-res pixel FRAME_X0 (DIW units) and line FRAME_Y0. */
export const FRAME_W = 800, FRAME_H = 572, FRAME_X0 = 0x3C, FRAME_Y0 = 0x1A;
/** The slot map: one byte a CCK, 227 a line, 313 lines. */
export const SLOTS_W = 227, SLOTS_H = 313;

/** The line and low-res pixel (DIW units) a pixel of the frame buffer shows. */
export const displayHover = (x, y) => ({ line: FRAME_Y0 + (y >> 1), x: FRAME_X0 + (x >> 1) });

/** The frame buffer's pixel the beam (`state.beam`: line v, CCK h) is at: CCK h is low-res pixel 2h. */
export const beamPixel = (beam) => ({ x: (2 * beam.h - FRAME_X0) * 2, y: (beam.v - FRAME_Y0) * 2 });

/** The line and CCK of byte `i` of the slot map. */
export const slotsHover = (i) => ({ line: Math.floor(i / SLOTS_W), h: i % SLOTS_W });

/** The playfield's width in pixels from the fetch window (DDFSTRT, DDFSTOP): a low-res unit of 8
 *  CCKs fetches 16 pixels a plane, a high-res one of 4 CCKs 16 high-res pixels; the fetch runs
 *  one low-res unit (two high-res units) past DDFSTOP. */
export function planeWidth(denise) {
  const strt = num(denise.ddf.strt), stop = num(denise.ddf.stop);
  if (stop < strt) return 0;
  return denise.bplcon0.hires ? (((stop - strt) >> 2) + 2) * 16 : (((stop - strt) >> 3) + 1) * 16;
}

/** Where sprite `sp`'s data words (DATA, DATB a row) are in chip RAM with the beam on line `v`,
 *  from its pointer and DMA state, and how many rows it has (VSTOP - VSTART): before its control
 *  words are read the pointer is at them; waiting, at the first row; fetching, rows already read
 *  past it; after VSTOP, at the next control words; done, past the closing pair. */
export function spriteData(sp, v) {
  const pt = num(sp.pt), rows = sp.vstop > sp.vstart ? Math.min(sp.vstop - sp.vstart, SLOTS_H) : 0;
  let addr;
  if (sp.dma === "waiting") addr = pt;
  else if (sp.dma === "data") addr = pt - 4 * Math.max(0, v - sp.vstart);
  else if (sp.dma === "done") addr = pt - 4 - 4 * rows;
  else addr = v >= sp.vstop && rows ? pt - 4 * rows : pt + 4;
  return { addr: addr & 0x7FFFE, rows };
}

/** A sprite's `rows` rows from `addr` in chip RAM as colour indices 0-3 (DATA the low bit, DATB
 *  the high), 16 a row. `out` is reused when big enough. */
export function spritePixels(chip, addr, rows, out) {
  const px = out && out.length >= rows * 16 ? out : new Uint8Array(rows * 16), n = chip.length;
  for (let r = 0; r < rows; r++) {
    const at = addr + r * 4;
    const a = (chip[at % n] << 8) | chip[(at + 1) % n], b = (chip[(at + 2) % n] << 8) | chip[(at + 3) % n];
    for (let x = 0; x < 16; x++) px[r * 16 + x] = ((a >> (15 - x)) & 1) | (((b >> (15 - x)) & 1) << 1);
  }
  return px;
}

/** The Blitter tab's text: the control words, the mode, the masks, the channels, the size and how
 *  far the blit has gone. */
export function blitterLines(b) {
  const lf = num(b.minterm);
  const mode = b.mode === "line"
    ? `line mode, octant ${b.octant}${b.sing === true ? ", one dot a line" : ""}${b.sign === true ? ", sign set" : ""}`
    : `area mode, ${b.desc ? "descending" : "ascending"}, fill ${b.fill}${b.fci ? ", FCI 1" : ""}`;
  const lines = [
    `BLTCON0 $${b.bltcon0} · BLTCON1 $${b.bltcon1} · ASH ${b.ash} · BSH ${b.bsh} · uses ${b.use || "-"} · minterm $${hex(lf, 2)} = ${minterm(lf)}`,
    `${mode} · AFWM $${b.afwm} · ALWM $${b.alwm}`,
    ...["A", "B", "C", "D"].map((c, i) => `${c}: pointer ${b.pt[i]} · modulo ${b.mod[i]}${b.dat[i] === undefined ? "" : ` · data $${b.dat[i]}`}${b.use.includes(c) ? "" : " (off)"}`),
    `size ${b.width} words x ${b.height} rows`,
  ];
  if (b.busy) {
    lines.push(`busy${b.starting ? ", starting" : ""} · word ${b.x} of ${b.width}, row ${b.y} of ${b.height}`
      + `${b.channel ? ` · channel ${b.channel}` : ""}`);
  } else lines.push("idle");
  lines.push(`zero flag ${b.zero ? "set" : "clear"}`);
  return lines;
}

/** The Copper tab's status line: the state, what a WAIT waits for, the PC, both lists, IR1 and IR2. */
export function copperStatus(c) {
  let t = c.state;
  const w = c.waiting_for;
  if (w) {
    t += ` for line $${hex(w.v, 2)} h $${hex(w.h, 2)}`;
    if (w.vmask !== "FF" || w.hmask !== "FE") t += ` (masks $${w.vmask},$${w.hmask})`;
    if (w.blitter) t += " and the blitter";
  }
  t += ` · PC ${c.pc} · COP1LC ${c.lc1} · COP2LC ${c.lc2} · IR $${c.ir1},$${c.ir2}`;
  if (c.skip === true) t += " · skipping";
  if (c.danger === true) t += " · CDANG";
  return t;
}

/** Extra half-brite: a colour at half brightness, each component shifted right. */
export const ehb = (c) => (num(c) >> 1) & 0x777;

/** The bitplanes' 64 colours as RGB: the 32 registers, then (six planes, extra half-brite) each at
 *  half brightness. */
export function planePalette(colors) {
  const out = new Uint8Array(64 * 3);
  colourTable(colors, out);
  colourTable(colors.map(ehb), out.subarray(96));
  return out;
}

/** The colour registers (12-bit hex strings) as RGB, each component times 17. */
export function colourTable(colors, out = new Uint8Array(colors.length * 3)) {
  colors.forEach((h, i) => {
    const v = num(h);
    out[i * 3] = ((v >> 8) & 15) * 17; out[i * 3 + 1] = ((v >> 4) & 15) * 17; out[i * 3 + 2] = (v & 15) * 17;
  });
  return out;
}

const intena = (p) => [...(p.intena.inten ? ["INTEN"] : []), ...p.intena.bits].join(" ") || "-";
const intreq = (p) => p.intreq.bits.join(" ") || "-";

/** Paula's panel header: INTENA and INTREQ by name, the level it interrupts at, ADKCON. */
export const paulaHeader = (paula) => `INTENA ${intena(paula)} · INTREQ ${intreq(paula)} · level ${paula.level} · ADKCON ${paula.adkcon}`;

/** Paula's 4 channels as rows: { n, dma, state, lc, len, per, hz, vol, output, pt, left }, `hz` the
 *  rate the period plays at on a PAL machine (0 with no period). */
export function channelRows(paula) {
  return paula.channels.map((c, n) => ({
    n, dma: c.dma, state: c.state, lc: c.lc, len: c.len, per: c.per, hz: c.per ? Math.round(rateFor(c.per)) : 0,
    vol: c.vol, output: c.output, pt: c.pt, left: c.left,
  }));
}

/** The Paula panel's "break on" checkboxes ({ AUD0: true, ... }) as breakpoints: `int:AUDn`. */
export const paulaBreakpoints = (checked) => ["AUD0", "AUD1", "AUD2", "AUD3"].filter((n) => checked[n]).map((n) => "int:" + n);

/** The playhead's cycle (web/spu-view.js's, shared with the SPU): playheadCycle(from, to, position, AMIGA.audio). */
export { playheadCycle } from "./spu-view.js";

/** A channel's block (bytes, Paula's signed samples) as `width` columns: [min, max, min, max, ...]
 *  of the signed bytes each column covers (a byte spans columns when there are fewer bytes). */
export function blockStrip(bytes, width) {
  const out = new Int8Array(width * 2), n = bytes.length;
  if (!n) return out;
  for (let c = 0; c < width; c++) {
    const a = Math.floor((c * n) / width), b = Math.max(a + 1, Math.floor(((c + 1) * n) / width));
    let lo = 127, hi = -128;
    for (let k = a; k < b; k++) {
      const v = (bytes[k] << 24) >> 24;
      if (v < lo) lo = v;
      if (v > hi) hi = v;
    }
    out[c * 2] = lo;
    out[c * 2 + 1] = hi;
  }
  return out;
}

const timer = (name, t) => (t.running ? `${name} $${t.count}/$${t.latch} running${t.oneshot ? " one-shot" : ""}` : `${name} stopped`);
const ciaLine = (name, c) =>
  `${name} ${timer("TA", c.ta)} · ${timer("TB", c.tb)} · ICR ${c.icr.join(" ") || "-"} · mask ${c.mask.join(" ") || "-"} · TOD ${c.tod}`;

/** The CPU tab's System section: Paula's interrupts and the 68000's IPL, both CIAs, the overlay
 *  and the power LED (CIA-A PRA bit 1, 0 = on), the joystick and the mouse, the beam, a halt. */
export function systemLines(s) {
  const i = s.input;
  const lines = [
    `INTENA ${intena(s.paula)} · INTREQ ${intreq(s.paula)} · IPL ${s.paula.level}`,
    ciaLine("CIA-A", s.cia_a),
    ciaLine("CIA-B", s.cia_b),
    `overlay ${s.overlay ? "on" : "off"} · LED ${parseInt(s.cia_a.pra, 16) & 2 ? "off" : "on"}`,
    `joystick: ${heldNames(s.pad, "amiga")} · mouse ${i.mouse_x},${i.mouse_y}${i.left ? " · left" : ""}${i.right ? " · right" : ""}`,
    `frame ${s.frame} · line ${s.scanline} · h ${s.beam.h}`,
  ];
  if (s.halted) lines.push(`halted: ${s.halted}`);
  return lines;
}

/** The Amiga as the debugger's session and windows see it. */
export const AMIGA = {
  target: "amiga",
  cpu: "68000",
  spaces: ["cpu", "chip", "rom", "custom", "frame", "slots"],
  labels: {
    cpu: "68000 (chip RAM, ROM, custom)", chip: "chip RAM", rom: "ROM", custom: "custom registers (last written)",
    frame: "frame buffer", slots: "DMA slot map",
  },
  // the ROM loads the program's hunks at $20000
  spaceAddress: (space) => (space === "cpu" || space === "chip" ? "00020000" : "00000000"),
  kinds: KINDS,
  alwaysBreak: [],
  options: () => ({}),
  startMessage: () => "",
  /** The CPU window: the 68000's instruction, prefetch, bus and wait, its registers, the system. */
  cpuSections: (s, p) => [
    ...m68kSections(s.cpu, p?.cpu),
    { title: "System", html: `<pre class="dbg-pre">${esc(systemLines(s).join("\n"))}</pre>` },
  ],
  sourceLines,
  focusLine,
  position: (s) => `frame ${s.frame} · line ${s.scanline}`,
  hereSkip: ["68k", "bus"],
  stopWindow: (stop) => (/^AUD\d requested/.test(stop.text) ? "amiga-paula"
    : /^(blit started|copper instruction|line \d)/.test(stop.text) ? "amiga-chipset" : null),
  padPort: 1, // the joystick, in port 2, is Machine::input's port 1
  padTitle: "Joystick (port 2)",
  mousePort: 0, // the mouse, in port 1
  audio: { sampleRate: SAMPLE_RATE, sampleCycles: SAMPLE_CYCLES },
};
