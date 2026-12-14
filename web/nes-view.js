// The NES as the debugger describes it (NES, below; web/debugger.js keeps what every machine
// shares): the 6502's instruction and bus cycle with its line tinted in the editor, its registers
// and flags, the system (the beam, the NMI line, the DMAs, the mapper, the pads), and the decoding
// of the PPU's memories: the 2C02's colours, the frame buffer, the pattern tables, the nametables
// with the scroll, palette RAM and OAM; and the APU's channels. The PPU's window, which draws them,
// is web/panels/nes-ppu.js; the APU's is web/panels/nes-apu.js.

import { heldNames } from "./pad.js";

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
export const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");

/** The search's event kinds: [kind, label]. Some kinds are on more than one lane, and the search
 *  finds them all: "read" and "write" are bus cycles and the PPU's, APU's and pads' register
 *  accesses; "fetch" an opcode fetch and a DMC sample byte; "irq" the 6502 taking an IRQ, the
 *  frame counter's and the DMC's; "start" an OAM DMA's and a DMC sample's; "vblank" the flag
 *  rising (`PPU`) and the lines of the vertical blank (`line`). */
export const KINDS = [
  ["", "any event"], ["instr", "instruction"], ["interrupt", "interrupt sequence"], ["jam", "JAM"],
  ["fetch", "opcode fetch or DMC byte"], ["read", "read (bus or register)"], ["write", "write (bus or register)"],
  ["dummy", "dummy access"], ["stall", "RDY stall (DMA)"], ["irq", "IRQ (taken, frame counter or DMC)"],
  ["nmi", "NMI taken"], ["brk", "BRK"], ["reset", "RESET, or the frame counter reset"],
  ["vblank", "vertical blank"], ["sprite0", "sprite 0 hit"], ["overflow", "sprite overflow"],
  ["visible", "visible line"], ["post-render", "post-render line"], ["pre-render", "pre-render line"],
  ["bg", "background fetches"], ["sprite", "sprite pattern fetches"], ["prefetch", "next line's first tiles"],
  ["nt", "unused NT fetches"], ["idle", "no fetches"], ["copy", "OAM DMA copy"], ["start", "OAM DMA or DMC sample start"],
  ["quarter", "frame counter: quarter frame"], ["half", "frame counter: half frame"], ["bank", "mapper bank switch"],
  ["strobe", "pad strobe"],
];

// ---- the 2C02's colours, as crates/necro-vm/src/nes/palette.rs makes them ----

// the levels of the composite signal (V): low and high, then attenuated by emphasis
const LOW = [0.228, 0.312, 0.552, 0.880], HIGH = [0.616, 0.840, 1.100, 1.100];
const LOW_ATT = [0.192, 0.256, 0.448, 0.712], HIGH_ATT = [0.500, 0.676, 0.896, 0.896];
const BLACK = 0.312, WHITE = 1.100;
const inPhase = (hue, p) => (hue + p) % 12 < 6;

/** The RGB of colour `index` (0-63) with the emphasis bits `emphasis` (0-7: red, green, blue),
 *  from the 2C02's NTSC signal, decoded as the NESdev wiki's "NTSC video" says: the same formula
 *  as the Rust side (nes/palette.rs), so the two agree to the byte. */
export function ntscRgb(index, emphasis = 0) {
  const level = (index >> 4) & 3, hue = index & 15;
  let y = 0, u = 0, v = 0;
  for (let p = 0; p < 12; p++) {
    const high = hue === 0 ? true : hue >= 0x0D ? false : inPhase(hue, p);
    const att = hue < 0x0E && [[1, 0x0C], [2, 0x04], [4, 0x08]].some(([bit, wave]) => emphasis & bit && inPhase(wave, p));
    const s = hue >= 0x0E ? LOW[1] : att ? (high ? HIGH_ATT : LOW_ATT)[level] : (high ? HIGH : LOW)[level];
    const angle = (Math.PI * (p + 2.5)) / 6;
    y += s / 12;
    u += (s / 12) * Math.sin(angle) * 2;
    v += (s / 12) * Math.cos(angle) * 2;
  }
  return [y + 1.139883 * v, y - 0.394642 * u - 0.580622 * v, y + 2.032062 * u]
    .map((c) => Math.round(Math.min(1, Math.max(0, (c - BLACK) / (WHITE - BLACK))) * 255));
}

/** Every frame buffer pixel's [r, g, b] (index | emphasis << 6, 512 of them), flat. */
export const PALETTE = (() => {
  const t = new Uint8Array(512 * 3);
  for (let p = 0; p < 512; p++) t.set(ntscRgb(p & 0x3F, p >> 6), p * 3);
  return t;
})();

/** The frame buffer (256 x 240 little-endian u16s: the colour in bits 0-5, emphasis in 6-8) as
 *  RGBA. `out` is reused when given. */
export function frameRgba(bytes, out = new Uint8ClampedArray(256 * 240 * 4)) {
  for (let i = 0; i < 256 * 240; i++) {
    const k = (((bytes[i * 2 + 1] << 8) | bytes[i * 2]) & 0x1FF) * 3, o = i * 4;
    out[o] = PALETTE[k]; out[o + 1] = PALETTE[k + 1]; out[o + 2] = PALETTE[k + 2]; out[o + 3] = 255;
  }
  return out;
}

// ---- the PPU's memories ----

/** Pixel (px, py) of tile `n` (0-511: the left table's 256, then the right's) of the pattern tables
 *  `chr` (the PPU's $0000-$1FFF): 2 bits, plane 0 at n*16 + py and plane 1 eight bytes on, the
 *  left pixel in bit 7. */
export function tilePixel(chr, n, px, py) {
  const a = (n & 0x1FF) * 16 + (py & 7), bit = 7 - (px & 7);
  return ((chr[a] >> bit) & 1) | (((chr[a + 8] >> bit) & 1) << 1);
}

/** 8x8 pixels of tile `n`, as tilePixel gives them, row by row. */
export function tilePixels(chr, n) {
  const out = new Uint8Array(64);
  for (let i = 0; i < 64; i++) out[i] = tilePixel(chr, n, i & 7, i >> 3);
  return out;
}

/** The palette (0-3) of tile (cx, cy) of the nametable whose 1 KB starts at `nt` in `vram` (the
 *  PPU's $2000-$2FFF, so `nt` is 0, $400, $800 or $C00): its attribute byte at $3C0 + (cy / 4) * 8
 *  + cx / 4 covers 4x4 tiles, two bits per 2x2 quadrant, top left in bits 0-1. */
export function attribute(vram, nt, cx, cy) {
  const at = vram[nt + 0x3C0 + (cy >> 2) * 8 + (cx >> 2)];
  return (at >> (((cy & 2) << 1) | (cx & 2))) & 3;
}

/** The four nametables (from the PPU's $2000-$2FFF, mirrored as the PPU sees them) as 512 x 480
 *  pixels of palette RAM indexes (palette * 4 + colour, 0 for a transparent pixel), the background
 *  tiles from `chr` at `bgTable` ($0000 or $1000). */
export function nametablePixels(vram, chr, bgTable, out = new Uint8Array(512 * 480)) {
  const base = bgTable ? 256 : 0;
  for (let q = 0; q < 4; q++) {
    const nt = q * 0x400, ox = (q & 1) * 256, oy = (q >> 1) * 240;
    for (let cy = 0; cy < 30; cy++) {
      for (let cx = 0; cx < 32; cx++) {
        const tile = base + vram[nt + cy * 32 + cx], pal = attribute(vram, nt, cx, cy) * 4;
        for (let py = 0; py < 8; py++) {
          for (let px = 0; px < 8; px++) {
            const c = tilePixel(chr, tile, px, py);
            out[(oy + cy * 8 + py) * 512 + ox + cx * 8 + px] = c ? pal + c : 0;
          }
        }
      }
    }
  }
  return out;
}

/** The scroll the next frame starts from, out of loopy's `t` and fine `x`: where its top left is
 *  in the four nametables' 512 x 480 pixels. */
export function scrollOf(t, x) {
  const nt = (t >> 10) & 3;
  return { x: (nt & 1) * 256 + (t & 31) * 8 + (x & 7), y: (nt >> 1) * 240 + ((t >> 5) & 31) * 8 + ((t >> 12) & 7) };
}

/** Palette RAM's 32 bytes (as the PPU reads them, $3F10/$14/$18/$1C being $3F00/$04/$08/$0C) as
 *  [r, g, b] each, flat, with the emphasis bits given. */
export function paletteTable(pal, emphasis = 0) {
  const t = new Uint8Array(32 * 3);
  for (let i = 0; i < 32; i++) {
    const k = ((pal[i] & 0x3F) | ((emphasis & 7) << 6)) * 3;
    t.set(PALETTE.subarray(k, k + 3), i * 3);
  }
  return t;
}

/** OAM's 64 sprites: [{ n, x, y, tile, pal, behind, hflip, vflip, h }], y being the first line it
 *  is drawn on (OAM's byte + 1). With 8x16 sprites (`tall`) `tile` is the top tile's number in
 *  0-511 (bit 0 of OAM's byte picks the table), else in the table `table` ($0000 or $1000) gives. */
export function oamList(oam, tall, table) {
  const list = [];
  for (let n = 0; n < 64; n++) {
    const [y, t, a, x] = oam.subarray(n * 4, n * 4 + 4);
    list.push({
      n, x, y: y + 1, tile: tall ? ((t & 1) << 8) | (t & 0xFE) : (table ? 256 : 0) + t, pal: a & 3,
      behind: (a & 0x20) !== 0, hflip: (a & 0x40) !== 0, vflip: (a & 0x80) !== 0, h: tall ? 16 : 8,
    });
  }
  return list;
}

/** The sprites that are on the screen: OAM's y below 239 (the PPU draws none from $EF on). */
export const shown = (list) => list.filter((s) => s.y <= 239);

/** The PPU window's text lines: the registers decoded, loopy's registers, the beam and the dot's
 *  fetch. `ppu` is the state's. */
export function ppuLines(ppu) {
  const v = parseInt(ppu.v, 16), t = parseInt(ppu.t, 16), sc = scrollOf(t, +ppu.x);
  return [
    `PPUCTRL ${ppu.ctrl}: ${ppu.decoded.ctrl}`,
    `PPUMASK ${ppu.mask}: ${ppu.decoded.mask}`,
    `PPUSTATUS ${ppu.status}: ${ppu.decoded.status || "-"}`,
    `v ${ppu.v} (NT ${(v >> 10) & 3}, tile ${v & 31},${(v >> 5) & 31}, fine Y ${(v >> 12) & 7}) · t ${ppu.t} · x ${ppu.x} · w ${ppu.w ? 1 : 0}`
      + ` · scroll ${sc.x},${sc.y}`,
    `OAMADDR ${ppu.oam_addr} · read buffer ${ppu.read_buffer} · I/O latch ${ppu.io}`,
    `line ${ppu.line} (${ppu.line_kind}) · dot ${ppu.dot} · ${ppu.odd ? "odd" : "even"} frame · rendering ${ppu.rendering ? "on" : "off"}`
      + `${ppu.resetting ? " · resetting" : ""} · NMI line ${ppu.nmi ? "low" : "high"}`,
    `sprites on this line ${ppu.sprites_line}${ppu.sprite0_line ? " (sprite 0 among them)" : ""} · found for the next ${ppu.sprites_next}`,
    `dot's fetch: ${ppu.fetch}`,
  ];
}

// ---- the APU ----

const CPU_HZ = 1_789_773;
const NOTES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/** The note nearest `hz` ("A4"), "" out of hearing. */
export function noteName(hz) {
  if (!(hz >= 20 && hz <= 20000)) return "";
  const n = Math.round(12 * Math.log2(hz / 440)) + 57;
  return NOTES[((n % 12) + 12) % 12] + Math.floor(n / 12);
}

/** A channel's tone: a pulse's period is in APU cycles (2 CPU cycles) for 8 steps, the triangle's
 *  in CPU cycles for 32. */
export const pulseHz = (period) => CPU_HZ / (16 * (period + 1));
export const triangleHz = (period) => CPU_HZ / (32 * (period + 1));

const bar = (frac, max = 40) => `<span class="lvl" style="width:${Math.round(Math.max(0, Math.min(1, frac)) * max)}px"></span>`;
const yes = (v) => (v ? "on" : "off");
const tone = (hz) => `${noteName(hz) || "—"} ${hz.toFixed(2)} Hz`;

/** Whether a channel makes no sound now (its output held where it is). */
export function channelSilent(name, c) {
  if (name === "triangle") return !c.enabled || c.length === 0 || c.linear === 0 || c.period < 2;
  if (name === "dmc") return !c.playing;
  if (name === "noise") return !c.enabled || c.length === 0 || c.envelope.volume === 0;
  return !c.enabled || c.length === 0 || c.muted || c.envelope.volume === 0;
}

const envText = (e) => `${e.constant ? "constant" : `envelope ${e.param}${e.loop ? " loop" : ""}`} · volume ${e.volume}`;

/** The channels as table rows: name, what sets its tone, its note and Hz, the length counter, the
 *  level (envelope or linear counter, or the DMC's output level) with a bar, and the rest. Silent
 *  channels are dimmed (class `off`). `apu` is the state's. */
export function apuRows(apu) {
  const row = (name, label, cells, silent) => `<tr class="apu-ch${silent ? " off" : ""}" data-ch="${name}"><td>${label}</td>${cells.map((c) => `<td>${c}</td>`).join("")}</tr>`;
  const pulse = (n) => {
    const p = apu["pulse" + n], s = p.sweep;
    return row("pulse" + n, "pulse " + n, [
      `duty ${esc(p.duty)}`, `period ${p.period}`, esc(tone(pulseHz(p.period))),
      `length ${p.length}${p.halt ? " (halted)" : ""}`, `${esc(envText(p.envelope))} ${bar(p.envelope.volume / 15)}`,
      `sweep ${s.enabled ? `${s.negate ? "down" : "up"} shift ${s.shift} every ${s.period + 1} → ${s.target}` : "off"}${p.muted ? " · muted" : ""}`,
    ], channelSilent("pulse", p));
  };
  const t = apu.triangle, z = apu.noise, d = apu.dmc;
  return pulse(1) + pulse(2)
    + row("triangle", "triangle", [
      `step ${t.step}`, `period ${t.period}`, esc(tone(triangleHz(t.period))),
      `length ${t.length}${t.control ? " (halted)" : ""}`, `linear ${t.linear}/${t.linear_period} ${bar(t.linear / 127)}`,
      `output ${t.output}`,
    ], channelSilent("triangle", t))
    + row("noise", "noise", [
      esc(z.mode), `period ${z.period}`, `${(CPU_HZ / z.period).toFixed(0)} Hz`,
      `length ${z.length}${z.halt ? " (halted)" : ""}`, `${esc(envText(z.envelope))} ${bar(z.envelope.volume / 15)}`,
      `shift ${z.shift}`,
    ], channelSilent("noise", z))
    + row("dmc", "DMC", [
      d.loop ? "loop" : "once", `rate ${d.rate}`, `${(CPU_HZ / d.rate).toFixed(0)} bits/s`,
      `${d.remaining} bytes left`, `level ${d.level} ${bar(d.level / 127)}`,
      `sample ${d.sample_addr}, ${d.sample_len} bytes · at ${d.addr}${d.irq_enabled ? " · IRQ on" : ""}${d.irq ? " · IRQ" : ""}`,
    ], channelSilent("dmc", d));
}

/** The APU window's body from the state's `apu`: the frame counter and $4015, then the channels. */
export function apuHtml(apu) {
  const f = apu.frame;
  const head = `frame counter ${f.mode} · IRQ ${f.inhibit ? "inhibited" : "allowed"}${f.irq ? " · IRQ flag set" : ""}`
    + ` · cycle ${f.counter} · $4015 reads ${apu.status}`;
  return `<pre class="apu-head">${esc(head)}</pre><table class="apu-chs">${apuRows(apu)}</table>`
    + `<pre class="apu-regs t-dim">${esc(apu.regs.map((r, i) => `${hex(0x4000 + i, 4)} ${r}`).reduce((lines, x, i) => {
      if (i % 6 === 0) lines.push(x); else lines[lines.length - 1] += "  " + x;
      return lines;
    }, []).join("\n"))}</pre>`;
}

// ---- the CPU window ----

const main = (x) => (x?.file === "main.s" ? x.line : undefined);
const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;
const APU_REGS = [...Array(0x14).keys(), 0x15, 0x17].map((n) => [hex(n, 2), `$${hex(0x4000 + n, 4)}`]);

/** The pad's buttons from the state (port 1's, as `Debugger.input(0, ...)` sets them). */
export const padOf = (s) => parseInt(s.pad.pads[0].buttons, 16);

/** The NES as the debugger's session and windows see it. No DOM. */
export const NES = {
  target: "nes",
  cpu: "6502",
  spaces: ["cpu", "ppu", "oam", "palette", "frame"],
  labels: { cpu: "6502 (RAM, registers, cartridge)", ppu: "PPU (pattern tables, nametables, palettes)", oam: "OAM", palette: "palette RAM", frame: "frame buffer" },
  spaceAddress: (space) => (space === "ppu" ? "00002000" : "00000000"),
  addressDigits: 4,
  eventsMax: 150_000,
  /** A frame (NTSC: 29,780.67 CPU cycles) a sixtieth of a second while running. */
  runChunk: 29_781,
  kinds: KINDS,
  /** `jam` is always on in the machine itself. */
  alwaysBreak: [],
  /** The PPU window's "break on" menu: `id` is the breakpoint, `args` (when given) what follows it
   *  after a colon, the first one by default. */
  breakMenu: [
    { id: "vblank", label: "vblank", title: "The vertical blank flag rises" },
    { id: "sprite0", label: "sprite 0", title: "The sprite 0 hit flag sets" },
    { id: "oamdma", label: "OAM DMA", title: "A $4014 write starts an OAM DMA" },
    {
      id: "ppureg", label: "register", title: "The CPU reads or writes a PPU register",
      args: ["PPUCTRL", "PPUMASK", "PPUSTATUS", "OAMADDR", "OAMDATA", "PPUSCROLL", "PPUADDR", "PPUDATA"].map((n, i) => [String(i), n]),
    },
    { id: "mapper", label: "mapper", title: "A write switches a mapper's bank or mirroring" },
  ],
  /** The APU window's "break on" menu, as breakMenu. */
  soundBreakMenu: [
    { id: "apureg", label: "register", title: "The CPU writes an APU register (or reads $4015)", args: APU_REGS },
    { id: "frameirq", label: "frame IRQ", title: "The frame counter's IRQ flag rises" },
    { id: "dmcirq", label: "DMC IRQ", title: "The DMC's IRQ flag rises" },
  ],
  options: () => ({}),
  startMessage: () => "",
  padOf,
  /** The CPU window: the 6502's instruction and bus cycle, its registers and flags, the system. */
  cpuSections(s, p) {
    const c = s.cpu, q = p?.cpu, where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
    const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
    const instr = c.instr ? `${c.instr.pc}  ${c.instr.text}` : c.sequence ? c.sequence.toUpperCase() + " sequence" : "—";
    const rows = [
      row(c.done ? "retired" : "running", `${instr}${c.done ? "" : ` (cycle ${c.cycles})`}`, where(c.instr)),
      row("next", c.next ? `${c.next.pc}${c.next.sequence ? " " + c.next.sequence.toUpperCase() : ""}` : "—", where(c.next)),
      row("bus", `${c.bus.kind} ${c.bus.addr} = ${c.bus.value}${c.stalled ? " · stalled by RDY" : ""}`),
      ...(c.jammed ? [row("jammed", `on opcode ${c.jammed}`)] : []),
      row("P", `${c.p}  ${c.flags}`),
    ];
    const regs = ["a", "x", "y", "s", "p", "pc"].map((k) => changedCell(k.toUpperCase(), c[k], q?.[k]));
    const oam = s.dma.oam, dmc = s.dma.dmc;
    const system = [
      `frame ${s.frame} · line ${s.scanline} · dot ${s.dot} · open bus ${s.open}`,
      `NMI line ${s.ppu.nmi ? "low" : "high"} · OAM DMA ${oam.active ? `from ${oam.page}00, ${oam.done}/256${oam.halted ? " (CPU halted)" : ""}` : "idle"}`
        + ` · DMC fetch ${dmc.wanted === null ? "none wanted" : `wanted at ${dmc.wanted} (${dmc.addr})`}`,
      `mapper ${s.mapper.number}${s.mapper.submapper ? "." + s.mapper.submapper : ""}: ${s.mapper.registers} · ${s.mapper.mirroring}`,
      `pad 1: ${heldNames(padOf(s), "nes")} · pad 2: ${heldNames(parseInt(s.pad.pads[1].buttons, 16), "nes")}`
        + ` · strobe ${s.pad.strobe ? "high" : "low"}`,
    ];
    return [
      { title: "6502", html: `<table class="dbg-table">${rows.join("")}</table>` },
      { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
      { title: "System", html: `<pre class="dbg-pre">${esc(system.join("\n"))}</pre>` },
    ];
  },
  /** The instruction's line the strongest; the next one's faintly once it is known. */
  sourceLines(s) {
    const bars = [];
    if (main(s.cpu.next) !== undefined && s.cpu.next.line !== main(s.cpu.instr)) bars.push([s.cpu.next.line, "dbg-s1"]);
    if (main(s.cpu.instr) !== undefined) bars.push([s.cpu.instr.line, "dbg-s4"]);
    return bars;
  },
  focusLine: (s) => main(s.cpu.instr) ?? main(s.cpu.next),
  position: (s) => `frame ${s.frame} · line ${s.scanline}·${s.dot}`,
  hereSkip: ["6502", "bus"],
  /** The window a stop is about, brought to the front: the APU's for its breakpoints, the PPU's
   *  for the PPU's, OAM DMA and the mapper. */
  stopWindow: (stop) => (/^(APU register|frame IRQ|DMC IRQ)/.test(stop.text) ? "nes-apu"
    : /^(PPU|OAM|vertical blank|sprite 0|mapper)/.test(stop.text) ? "nes-ppu" : null),
};
