// The Atari 2600 as the debugger describes it (A26, below; web/debugger.js keeps what every
// machine shares): the 6507's instruction and bus cycle with its line tinted in the editor, its
// registers and flags, the system (the beam, WSYNC, the RIOT, the joysticks and switches), and
// the decoding of the TIA: its NTSC colours, the frame buffer, the playfield's 40 bits and where
// each object draws on a line; and its two sound channels. The TIA's window, which draws them, is
// web/panels/a26-tia.js; the sound's is web/panels/a26-audio.js.

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
export const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");

/** The search's event kinds: [kind, label]. "read" and "write" are bus cycles and the TIA's,
 *  the RIOT's and the pads' register accesses; "vblank" and "vsync" the lines of the frame's
 *  blank and sync. */
export const KINDS = [
  ["", "any event"], ["instr", "instruction"], ["interrupt", "RESET sequence"], ["jam", "JAM"],
  ["fetch", "opcode fetch"], ["read", "read (bus or register)"], ["write", "write (bus or register)"],
  ["dummy", "dummy access"], ["stall", "RDY stall (WSYNC)"], ["brk", "BRK"], ["reset", "RESET"],
  ["vsync", "VSYNC line"], ["vblank", "VBLANK line"], ["visible", "visible line"],
  ["collision", "collision"], ["underflow", "RIOT timer underflow"],
];

// ---- the TIA's colours, as crates/necro-vm/src/atari2600/palette.rs makes them ----

const HUE_STEP = 24, HUE_1 = 180, CHROMA = 0.18;

/** The RGB of a TIA colour byte (bit 0 ignored): the same YUV formula as the Rust side
 *  (atari2600/palette.rs), so the two agree to the byte. */
export function tiaRgb(colour) {
  if ((colour & 0xFE) === 0) return [0, 0, 0];
  const hue = (colour >> 4) & 15, lum = (colour >> 1) & 7;
  const y = 0.08 + (0.84 * lum) / 7;
  let u = 0, v = 0;
  if (hue) {
    const a = (HUE_1 - HUE_STEP * (hue - 1)) * (Math.PI / 180);
    u = CHROMA * Math.cos(a);
    v = CHROMA * Math.sin(a);
  }
  return [y + 1.140 * v, y - 0.395 * u - 0.581 * v, y + 2.032 * u]
    .map((c) => Math.round(Math.min(1, Math.max(0, c)) * 255));
}

/** The 256 colour bytes' [r, g, b], flat. */
export const PALETTE = (() => {
  const t = new Uint8Array(256 * 3);
  for (let c = 0; c < 256; c++) t.set(tiaRgb(c), c * 3);
  return t;
})();

export const WIDTH = 160, LINES_MAX = 312, LINES_NTSC = 262;

/** The rows of the frame buffer worth showing: an NTSC frame's 262, or all 312 when something
 *  was drawn past them (a PAL frame). */
export function frameRows(bytes) {
  for (let i = LINES_NTSC * WIDTH; i < LINES_MAX * WIDTH; i++) if (bytes[i]) return LINES_MAX;
  return LINES_NTSC;
}

/** The frame buffer's first `rows` rows (160 colour bytes each) as RGBA, each pixel twice as
 *  wide as it is tall (320 x rows), as a TV shows the TIA's. `out` is reused when given. */
export function frameRgba(bytes, rows = LINES_MAX, out = new Uint8ClampedArray(2 * WIDTH * rows * 4)) {
  for (let i = 0; i < WIDTH * rows; i++) {
    const k = bytes[i] * 3, o = i * 8;
    out[o] = out[o + 4] = PALETTE[k]; out[o + 1] = out[o + 5] = PALETTE[k + 1]; out[o + 2] = out[o + 6] = PALETTE[k + 2];
    out[o + 3] = out[o + 7] = 255;
  }
  return out;
}

// ---- a line's objects ----

/** Playfield bit `n` (0-39, left to right) from PF0, PF1 and PF2, the right half repeating or
 *  (`reflect`) mirroring the left: as atari2600/tia/video.rs's playfield_bit. */
export function playfieldBit(pf, reflect, n) {
  let j = n % 20;
  if (n >= 20 && reflect) j = 19 - j;
  if (j < 4) return ((pf[0] >> (4 + j)) & 1) !== 0;
  if (j < 12) return ((pf[1] >> (11 - j)) & 1) !== 0;
  return ((pf[2] >> (j - 12)) & 1) !== 0;
}

/** The 40 playfield bits as text: '#' set, '.' clear. */
export const playfieldText = (pf, reflect) => Array.from({ length: 40 }, (_, n) => (playfieldBit(pf, reflect, n) ? "#" : ".")).join("");

/** NUSIZ's copies (the offsets of the copies after the first) and the player's scale. */
export function playerMode(nusiz) {
  return [[[], 1], [[16], 1], [[32], 1], [[16, 32], 1], [[64], 1], [[], 2], [[32, 64], 1], [[], 4]][nusiz & 7];
}

/** What each object draws on a line with the TIA's registers as they are now: for P0, P1, M0, M1
 *  and BL, `{ name, colour, x, pixels }`, `pixels` the 160 pixels it covers (a Uint8Array, 1
 *  where it draws). `regs` is the state's 64 latched registers (numbers), `tia` the state's
 *  `tia` (the positions, the graphics new and old, the ball's enable). */
export function lineObjects(regs, tia) {
  const pos = Object.fromEntries(tia.objects.map((o) => [o.name, +o.position]));
  const vdel = tia.registers.vdel;
  const grp = (p) => parseInt((vdel["p" + p] ? tia.registers.grp_old : tia.registers.grp_new)[p], 16);
  const out = [];
  const span = (x, w, px) => { for (let i = 0; i < w; i++) px[(x + i) % WIDTH] = 1; };
  for (const p of [0, 1]) {
    const nusiz = regs[0x04 + p], [copies, scale] = playerMode(nusiz), g = grp(p), reflect = (regs[0x0B + p] & 8) !== 0;
    const px = new Uint8Array(WIDTH), x = pos["P" + p];
    for (const off of [0, ...copies]) {
      for (let b = 0; b < 8; b++) {
        const bit = reflect ? b : 7 - b;
        if ((g >> bit) & 1) span(x + off + b * scale, scale, px);
      }
    }
    out.push({ name: "P" + p, colour: regs[0x06 + p], x, pixels: px });
  }
  for (const m of [0, 1]) {
    const nusiz = regs[0x04 + m], [copies] = playerMode(nusiz), w = 1 << ((nusiz >> 4) & 3);
    const px = new Uint8Array(WIDTH), x = pos["M" + m];
    if (regs[0x1D + m] & 2 && !(regs[0x28 + m] & 2)) for (const off of [0, ...copies]) span(x + off, w, px);
    out.push({ name: "M" + m, colour: regs[0x06 + m], x, pixels: px });
  }
  const bl = new Uint8Array(WIDTH), enabled = vdel.bl ? tia.registers.enabl.old : tia.registers.enabl.new;
  if (enabled) span(pos.BL, 1 << ((regs[0x0A] >> 4) & 3), bl);
  out.push({ name: "BL", colour: regs[0x08], x: pos.BL, pixels: bl });
  return out;
}

/** The TIA window's text lines: the registers decoded, the objects, the collisions, HMOVE, the
 *  beam and the RIOT. `s` is the state. */
export function tiaLines(s) {
  const t = s.tia, r = t.registers, b = t.beam, ri = s.riot;
  const objs = t.objects.map((o) => `${o.name} at ${o.position}${o.moving ? " (moving)" : ""}`).join(" · ");
  const hm = Object.entries(r.hm).map(([n, v]) => `${n} ${v > 0 ? v + " left" : v < 0 ? -v + " right" : "0"}`).join(", ");
  return [
    `VSYNC ${r.vsync ? "on" : "off"} · VBLANK ${r.vblank ? "on" : "off"} · line ${b.line} (${b.line_kind}) · clock ${b.clock}`
      + `${b.pixel === null ? " (HBLANK)" : ` = pixel ${b.pixel}`} · HBLANK ends at ${b.hblank_end}${b.wsync ? " · WSYNC holds RDY" : ""}`,
    `colours: P0 ${r.colours.p0} · P1 ${r.colours.p1} · PF ${r.colours.pf} · BK ${r.colours.bk} (${r.colours.bk_text})`,
    `CTRLPF: ${r.ctrlpf} · PF ${r.pf.join(" ")}`,
    `NUSIZ0: ${r.nusiz[0]}${r.refp[0] ? ", reflected" : ""} · NUSIZ1: ${r.nusiz[1]}${r.refp[1] ? ", reflected" : ""}`,
    `GRP0 ${r.grp_new[0]} (old ${r.grp_old[0]}) · GRP1 ${r.grp_new[1]} (old ${r.grp_old[1]}) · ENAM ${r.enam.map((e) => (e ? "on" : "off")).join("/")}`
      + ` · ENABL ${r.enabl.new ? "on" : "off"} (old ${r.enabl.old ? "on" : "off"}) · VDEL ${["p0", "p1", "bl"].filter((k) => r.vdel[k]).join(" ") || "none"}`
      + `${r.resmp.some(Boolean) ? ` · RESMP ${r.resmp.map((e) => (e ? "on" : "off")).join("/")}` : ""}`,
    `${objs}`,
    `HMxx: ${hm} · HMOVE ${t.hmove.latch ? "latched" : "off"}${t.hmove.clock === null ? "" : ` (comparing, clock ${t.hmove.clock})`}`
      + `${t.pending ? ` · write to ${t.pending.reg} = ${t.pending.value} pending` : ""}`,
    `collisions: ${t.collisions.set.join(", ") || "none"} (${t.collisions.latches.join(" ")})`,
    `RIOT timer ${ri.timer} every ${ri.interval} (next in ${ri.prescale})${ri.expired ? " · expired, counting every cycle" : ""}`
      + `${ri.flag ? " · TIMINT set" : ""} · SWCHA ${ri.swcha} · SWCHB ${ri.swchb}`,
  ];
}

// ---- the sound ----

/** A channel's clock: the TIA's 31,399 Hz divided by AUDF + 1, before the mode's own divider. */
export const channelClock = (audf) => 31399 / (audf + 1);

const bar = (frac, max = 40) => `<span class="lvl" style="width:${Math.round(Math.max(0, Math.min(1, frac)) * max)}px"></span>`;

/** The two channels as table rows (silent ones, AUDV 0, dimmed), then the mixed level. */
export function audioHtml(audio) {
  const rows = audio.channels.map((c, n) => `<tr class="a26-ch${c.audv ? "" : " off"}"><td>channel ${n}</td>`
    + `<td>AUDC ${c.audc}: ${esc(c.mode)}</td><td>AUDF ${c.audf} (${channelClock(c.audf).toFixed(1)} Hz clock)</td>`
    + `<td>AUDV ${c.audv} ${bar(c.audv / 15)}</td><td>output ${c.bit ? 1 : 0} · level ${c.level}</td>`
    + `<td class="t-dim">divider ${c.divider} · prescale ${c.prescale} · poly4 ${c.poly4} · poly5 ${c.poly5} · poly9 ${c.poly9} · ÷31 ${c.div31}</td></tr>`);
  return `<table class="a26-chs">${rows.join("")}</table><pre class="t-dim">mixed level ${audio.level}</pre>`;
}

// ---- the CPU window ----

const main = (x) => (x?.file === "main.s" ? x.line : undefined);
const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;

/** The TIA's write registers by number, for the "break on" menus. */
export const TIA_WRITE = ["VSYNC", "VBLANK", "WSYNC", "RSYNC", "NUSIZ0", "NUSIZ1", "COLUP0", "COLUP1", "COLUPF", "COLUBK",
  "CTRLPF", "REFP0", "REFP1", "PF0", "PF1", "PF2", "RESP0", "RESP1", "RESM0", "RESM1", "RESBL", "AUDC0", "AUDC1", "AUDF0",
  "AUDF1", "AUDV0", "AUDV1", "GRP0", "GRP1", "ENAM0", "ENAM1", "ENABL", "HMP0", "HMP1", "HMM0", "HMM1", "HMBL", "VDELP0",
  "VDELP1", "VDELBL", "RESMP0", "RESMP1", "HMOVE", "HMCLR", "CXCLR"];
const AUDIO_REGS = [0x15, 0x16, 0x17, 0x18, 0x19, 0x1A];

/** Joystick 0's buttons from the state (port 0's low byte, as `Debugger.input(0, ...)` sets it). */
export const padOf = (s) => parseInt(s.input.joysticks, 16) & 0xFF;
/** The console's switches (port 1). */
export const switchesOf = (s) => parseInt(s.input.switches, 16);

/** The Atari 2600 as the debugger's session and windows see it. No DOM. */
export const A26 = {
  target: "atari2600",
  cpu: "6507",
  spaces: ["cpu", "tia", "frame"],
  labels: { cpu: "6507 (RAM, TIA, RIOT, cartridge)", tia: "TIA registers (as last written)", frame: "frame buffer" },
  spaceAddress: (space) => (space === "cpu" ? "F000" : "0000"),
  /** Addresses are 16 bits. */
  addressDigits: 4,
  /** The widest view the timeline draws (the Rust side's `EVENTS_MAX` for the 6502 machines). */
  eventsMax: 150_000,
  /** Cycles a frame while running: an NTSC frame (262 lines of 76 cycles), so the picture read
   *  after each is a whole frame, its seam staying put. */
  runChunk: 19_912,
  kinds: KINDS,
  alwaysBreak: [],
  /** The TIA window's "break on" menu (as NES.breakMenu). */
  breakMenu: [
    { id: "wsync", label: "WSYNC", title: "The CPU writes WSYNC" },
    { id: "vsync", label: "frame end", title: "VSYNC goes off: a frame ends" },
    { id: "collision", label: "collision", title: "A collision latch sets" },
    { id: "timer", label: "timer", title: "The RIOT's timer goes past 0" },
    {
      id: "tiareg", label: "register", title: "The CPU writes a TIA register",
      args: TIA_WRITE.map((n, i) => [hex(i, 2), n]).filter(([v]) => !AUDIO_REGS.includes(parseInt(v, 16))),
    },
  ],
  /** The sound window's: its six registers. */
  soundBreakMenu: [
    { id: "tiareg", label: "register", title: "The CPU writes a sound register", args: AUDIO_REGS.map((r) => [hex(r, 2), TIA_WRITE[r]]) },
  ],
  options: () => ({}),
  startMessage: () => "",
  padOf,
  switchesOf,
  /** The CPU window: the 6507's instruction and bus cycle, its registers and flags, the system. */
  cpuSections(s, p) {
    const c = s.cpu, q = p?.cpu, where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
    const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
    const instr = c.instr ? `${c.instr.pc}  ${c.instr.text}` : c.sequence ? c.sequence.toUpperCase() + " sequence" : "—";
    const rows = [
      row(c.done ? "retired" : "running", `${instr}${c.done ? "" : ` (cycle ${c.cycles})`}`, where(c.instr)),
      row("next", c.next ? `${c.next.pc}${c.next.sequence ? " " + c.next.sequence.toUpperCase() : ""}` : "—", where(c.next)),
      row("bus", `${c.bus.kind} ${c.bus.addr} = ${c.bus.value}${c.stalled ? " · held by WSYNC" : ""}`),
      ...(c.jammed ? [row("jammed", `on opcode ${c.jammed}`)] : []),
      row("P", `${c.p}  ${c.flags}`),
    ];
    const regs = ["a", "x", "y", "s", "p", "pc"].map((k) => changedCell(k.toUpperCase(), c[k], q?.[k]));
    const b = s.tia.beam, ri = s.riot;
    const system = [
      `frame ${s.frame} · line ${s.line} (${b.line_kind}) · clock ${s.clock} · open bus ${s.open}`,
      `RIOT timer ${ri.timer} every ${ri.interval}${ri.expired ? " (expired)" : ""} · ${b.wsync ? "WSYNC holds RDY" : "RDY high"}`,
      `joystick 0: ${s.input.joystick0} · joystick 1: ${s.input.joystick1} · switches: ${s.input.switches_text}`,
    ];
    return [
      { title: "6507", html: `<table class="dbg-table">${rows.join("")}</table>` },
      { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
      { title: "System", html: `<pre class="dbg-pre">${esc(system.join("\n"))}</pre>` },
    ];
  },
  sourceLines(s) {
    const bars = [];
    if (main(s.cpu.next) !== undefined && s.cpu.next.line !== main(s.cpu.instr)) bars.push([s.cpu.next.line, "dbg-s1"]);
    if (main(s.cpu.instr) !== undefined) bars.push([s.cpu.instr.line, "dbg-s4"]);
    return bars;
  },
  focusLine: (s) => main(s.cpu.instr) ?? main(s.cpu.next),
  position: (s) => `frame ${s.frame} · line ${s.line}·${s.clock}`,
  hereSkip: ["6502", "bus"],
  /** The sound window for its registers' writes; the TIA's for the rest of the chips'. */
  stopWindow: (stop) => (/^AU(DC|DF|DV)\d written/.test(stop.text) ? "a26-audio"
    : /^([A-Z]+\d? written|WSYNC|frame \d+ ends|collision|timer underflow)/.test(stop.text) ? "a26-tia" : null),
};
