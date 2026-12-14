// The Commodore 64 as the debugger describes it (C64, below; web/debugger.js keeps what every
// machine shares): the 6510's instruction and bus cycle with its line tinted in the editor, its
// registers and flags, the system (the raster, BA, the banking, the CIAs' interrupts, the
// joysticks and keys), and the decoding of the VIC-II's memories: the 16 colours (Pepto's, as
// c64/vic/mod.rs has them), the frame cropped to the visible area, the screen as the current mode
// draws it from screen, character and colour memory, the character set and the sprites; the SID's
// voices and filter; the CIAs. The VIC-II's window is web/panels/c64-vic.js, the SID's
// web/panels/c64-sid.js, the CIAs' web/panels/c64-cia.js; typed keys reach the keyboard matrix
// through the Keyboard window (web/panels/keyboard.js) and keyOf below.

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
export const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");

/** The search's event kinds: [kind, label]. "read" and "write" are bus cycles and the chips'
 *  register accesses; "irq" the 6510 taking one and a CIA raising its interrupt. */
export const KINDS = [
  ["", "any event"], ["instr", "instruction"], ["interrupt", "interrupt sequence"], ["jam", "JAM"],
  ["fetch", "opcode fetch"], ["read", "read (bus or register)"], ["write", "write (bus or register)"],
  ["dummy", "dummy access"], ["stall", "BA stall"], ["irq", "IRQ (taken, or a CIA's)"], ["nmi", "NMI taken"],
  ["brk", "BRK"], ["reset", "RESET"], ["raster", "raster interrupt"], ["collision", "sprite collision"],
  ["badline", "badline DMA"], ["sprite", "sprite DMA"], ["visible", "visible line"], ["vblank", "vertical blank line"],
  ["gate", "SID gate on or off"], ["underflow", "CIA timer underflow"], ["bank", "banking change"],
];

// ---- the colours and the frame ----

/** The 16 colours as [r, g, b] (vic::PALETTE, Pepto's PAL measurements). */
export const PALETTE = [
  [0x00, 0x00, 0x00], [0xFF, 0xFF, 0xFF], [0x68, 0x37, 0x2B], [0x70, 0xA4, 0xB2], [0x6F, 0x3D, 0x86], [0x58, 0x8D, 0x43],
  [0x35, 0x28, 0x79], [0xB8, 0xC7, 0x6F], [0x6F, 0x4F, 0x25], [0x43, 0x39, 0x00], [0x9A, 0x67, 0x59], [0x44, 0x44, 0x44],
  [0x6C, 0x6C, 0x6C], [0x9A, 0xD2, 0x84], [0x6C, 0x5E, 0xB5], [0x95, 0x95, 0x95],
];
export const COLOUR_NAMES = ["black", "white", "red", "cyan", "purple", "green", "blue", "yellow", "orange", "brown",
  "light red", "dark grey", "grey", "light green", "light blue", "light grey"];

/** The frame (c64::timing): 504 x 312 colour codes, column 0 being X $194; the visible area is
 *  403 x 284 from column 76 (X $1E0), line 16. */
export const FRAME_WIDTH = 504, FRAME_HEIGHT = 312, VISIBLE_X = 76, VISIBLE_Y = 16, VISIBLE_WIDTH = 403, VISIBLE_HEIGHT = 284;
export const FIRST_X = 0x194;
/** The visible lines in the frame space: [address, length] for `Debugger.memory`. */
export const VISIBLE_LINES = [VISIBLE_Y * FRAME_WIDTH, VISIBLE_HEIGHT * FRAME_WIDTH];

/** The frame column (0-503) of the VIC's X coordinate `x` (0-$1F7). */
export const columnOfX = (x) => (((x - FIRST_X) % FRAME_WIDTH) + FRAME_WIDTH) % FRAME_WIDTH;
/** The frame column cycle `c` (1-63) starts drawing at. */
export const columnOfCycle = (c) => (c - 1) * 8;

/** Colour codes (`codes`, w x h, the low nibble used) as RGBA. */
export function codesRgba(codes, out = new Uint8ClampedArray(codes.length * 4)) {
  for (let i = 0; i < codes.length; i++) {
    const [r, g, b] = PALETTE[codes[i] & 15], o = i * 4;
    out[o] = r; out[o + 1] = g; out[o + 2] = b; out[o + 3] = 255;
  }
  return out;
}

/** The frame's visible area as RGBA (403 x 284). `top` is the frame line `frame` starts at: 0
 *  for the whole frame, VISIBLE_Y for the visible lines alone (VISIBLE_LINES, what the VIC-II
 *  window reads). */
export function visibleRgba(frame, out = new Uint8ClampedArray(VISIBLE_WIDTH * VISIBLE_HEIGHT * 4), top = 0) {
  for (let y = 0; y < VISIBLE_HEIGHT; y++) {
    const at = (VISIBLE_Y - top + y) * FRAME_WIDTH + VISIBLE_X;
    codesRgba(frame.subarray(at, at + VISIBLE_WIDTH), out.subarray(y * VISIBLE_WIDTH * 4, (y + 1) * VISIBLE_WIDTH * 4));
  }
  return out;
}

// ---- the screen, the characters and the sprites, from the VIC's memory ----

/** ECM, BMM and MCM from $D011 and $D016 as a mode number, 0-7 (vic::graphics::mode). */
export const modeOf = (d011, d016) => ((d011 >> 4) & 4) | ((d011 >> 4) & 2) | ((d016 >> 4) & 1);

/** The display window's 320 x 200 colour codes as the mode draws them from the VIC's memory
 *  (`vic`, its 16 KB), colour RAM (`color`, 1,000 nibbles used) and the registers (`regs`, $D000
 *  on, numbers): the screen at `screen` and the characters or bitmap at `graphics` (offsets in
 *  the VIC's 16 KB, as the state gives them), without the scroll, the border or the sprites
 *  (vic/graphics.rs's table; the invalid modes are black). */
export function screenCodes(vic, color, regs, screen, graphics, out = new Uint8Array(320 * 200)) {
  const mode = modeOf(regs[0x11], regs[0x16]), bg = [0x21, 0x22, 0x23, 0x24].map((r) => regs[r] & 15);
  for (let cy = 0; cy < 25; cy++) {
    for (let cx = 0; cx < 40; cx++) {
      const i = cy * 40 + cx, code = vic[(screen + i) & 0x3FFF], colour = color[i] & 15;
      for (let row = 0; row < 8; row++) {
        const o = (cy * 8 + row) * 320 + cx * 8;
        let byte;
        if (mode & 2) byte = vic[(graphics & 0x2000) + i * 8 + row];
        else byte = vic[(graphics + (mode & 4 ? code & 0x3F : code) * 8 + row) & 0x3FFF];
        for (let px = 0; px < 8; px++) {
          const bit = (byte >> (7 - px)) & 1, pair = (byte >> (6 - (px & 6))) & 3;
          let c;
          switch (mode) {
            case 0: c = bit ? colour : bg[0]; break;
            case 1: c = colour & 8 ? [bg[0], bg[1], bg[2], colour & 7][pair] : bit ? colour : bg[0]; break;
            case 2: c = bit ? code >> 4 : code & 15; break;
            case 3: c = [bg[0], code >> 4, code & 15, colour][pair]; break;
            case 4: c = bit ? colour : bg[code >> 6]; break;
            default: c = 0;
          }
          out[o + px] = c;
        }
      }
    }
  }
  return out;
}

/** The 256 characters at `base` in the VIC's memory as a 16 x 16 grid, 128 x 128 codes, set
 *  pixels `fg` and clear ones `bg`. */
export function charsetCodes(vic, base, fg = 1, bg = 0, out = new Uint8Array(128 * 128)) {
  for (let n = 0; n < 256; n++) {
    for (let row = 0; row < 8; row++) {
      const byte = vic[(base + n * 8 + row) & 0x3FFF], o = ((n >> 4) * 8 + row) * 128 + (n & 15) * 8;
      for (let px = 0; px < 8; px++) out[o + px] = (byte >> (7 - px)) & 1 ? fg : bg;
    }
  }
  return out;
}

/** A sprite's 24 x 21 pixels from its 63 bytes at `data` in the VIC's memory: 0 transparent,
 *  else colour code + 1 (hi-res: its colour; multicolour pairs: 01 `mc0`, 10 its colour, 11
 *  `mc1`), so a transparent pixel can be told from black. */
export function spritePixels(vic, data, colour, multicolour, mc0, mc1, out = new Uint8Array(24 * 21)) {
  for (let y = 0; y < 21; y++) {
    for (let b = 0; b < 3; b++) {
      const byte = vic[(data + y * 3 + b) & 0x3FFF];
      for (let px = 0; px < 8; px++) {
        const x = b * 8 + px;
        let c;
        if (multicolour) c = [-1, mc0, colour, mc1][(byte >> (6 - (px & 6))) & 3];
        else c = (byte >> (7 - px)) & 1 ? colour : -1;
        out[y * 24 + x] = c + 1;
      }
    }
  }
  return out;
}

/** Where sprite `sp` (the state's) is in the frame: its left column and first line (it shows from
 *  the line after its Y), and its size (doubled by the expansions). */
export function spriteBox(sp) {
  return { x: columnOfX(+sp.x), y: (+sp.y + 1) % FRAME_HEIGHT, w: sp.xexp ? 48 : 24, h: sp.yexp ? 42 : 21 };
}

/** The VIC-II window's text lines: the mode and the registers decoded, the memory, the sequencer
 *  (badline, display, the counters), BA, the border flip-flops, the interrupts and the beam. */
export function vicLines(s) {
  const v = s.vic, c = v.colours;
  return [
    `${v.mode} · ${v.rows} rows, ${v.columns} columns · YSCROLL ${v.yscroll} XSCROLL ${v.xscroll} · display ${v.den ? "enabled" : "blanked (DEN off)"}`,
    `bank ${v.bank} ($${hex(v.bank * 0x4000, 4)}) · screen +${v.screen} · ${v.mode.includes("bitmap") ? "bitmap" : "characters"} +${v.graphics}`
      + `${v.graphics_rom ? " (the character ROM)" : ""}`,
    `border ${c.border.name} · background ${c.background.map((b) => b.name).join(", ")} · sprite multicolours ${c.sprite_multicolour.map((b) => b.name).join(", ")}`,
    `raster ${v.raster} (line ${v.line}, cycle ${v.cycle}) · compare ${v.compare} · ${v.badline ? "BADLINE" : "no badline"}`
      + ` · ${v.display ? "display" : "idle"} state${v.den_seen ? "" : " · DEN not seen on line $30"}`,
    `VC ${v.vc} · VCBASE ${v.vcbase} · RC ${v.rc} · VMLI ${v.vmli}`,
    `BA ${v.ba ? "high" : `low ${v.ba_low} cycles`}${v.stall ? ` (${v.stall})` : ""} · accesses: ${v.access.join(", ")}`,
    `border: main ${v.border.main ? "on" : "off"} · vertical ${v.border.vertical ? "on" : "off"}`,
    `interrupts: latched ${v.irqs} (${v.irq_latch}) · enabled ${v.irq_mask} · IRQ line ${v.irq ? "low" : "high"}`
      + ` · collisions sprite-sprite ${v.collisions.sprite_sprite}, sprite-background ${v.collisions.sprite_background}`,
  ];
}

/** A sprite's line in the window's list. */
export const spriteText = (sp, n) => `#${n} ${sp.on ? "on " : "off"} (${sp.x},${sp.y}) ${sp.colour.name}${sp.multicolour ? " multicolour" : ""}`
  + `${sp.xexp ? " X×2" : ""}${sp.yexp ? " Y×2" : ""}${sp.behind ? " behind" : ""} · pointer ${sp.pointer} (data +${sp.data})`
  + ` · MC ${sp.mc}/${sp.mcbase}${sp.dma ? " DMA" : ""}${sp.display ? " shown" : ""}`;

// ---- the SID ----

const NOTES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
/** The note nearest `hz` ("A4"), "" out of hearing. */
export function noteName(hz) {
  if (!(hz >= 20 && hz <= 20000)) return "";
  const n = Math.round(12 * Math.log2(hz / 440)) + 57;
  return NOTES[((n % 12) + 12) % 12] + Math.floor(n / 12);
}

const bar = (frac, max = 40) => `<span class="lvl" style="width:${Math.round(Math.max(0, Math.min(1, frac)) * max)}px"></span>`;

/** The SID window's body: each voice (frequency and note, pulse width, waveform, gate and the
 *  rest of the control register, the envelope's phase and level, ADSR), silent ones dimmed; then
 *  the filter and the volume. */
export function sidHtml(sid) {
  const rows = sid.voices.map((v, n) => `<tr class="snd-ch${v.level ? "" : " off"}" data-voice="${n + 1}"><td>voice ${n + 1}</td>`
    + `<td>${esc(v.waveform)}</td><td>freq ${v.freq} · ${Number(v.hz).toFixed(2)} Hz ${noteName(+v.hz) || "—"}</td>`
    + `<td>pulse ${v.pw}</td><td>gate ${v.gate ? "on" : "off"}${v.sync ? " · sync" : ""}${v.ring ? " · ring" : ""}${v.test ? " · TEST" : ""}</td>`
    + `<td>${v.phase} ${v.level} ${bar(v.level / 255)}</td><td>ADSR ${hex(v.attack, 1)}${hex(v.decay, 1)}${hex(v.sustain, 1)}${hex(v.release, 1)}</td></tr>`);
  const f = sid.filter, routed = f.routing.map((on, i) => (on ? ["1", "2", "3", "ext"][i] : null)).filter(Boolean);
  const filter = `filter ${f.mode} · cutoff ${f.fc} (${f.hz} Hz) · resonance ${f.resonance} · voices ${routed.join(", ") || "none"} filtered`
    + `${f.voice3_off ? " · voice 3 off" : ""} · volume ${f.volume} ${bar(f.volume / 15)}`;
  return `<table class="c64-voices">${rows.join("")}</table><pre>${filter}\nOSC3 ${sid.osc3} · ENV3 ${sid.env3} · bus ${sid.bus} · output ${sid.output}</pre>`
    + `<pre class="t-dim">${sid.regs.reduce((lines, r, i) => {
      const x = `${hex(0xD400 + i, 4)} ${r}`;
      if (i % 7 === 0) lines.push(x); else lines[lines.length - 1] += "  " + x;
      return lines;
    }, []).join("\n")}</pre>`;
}

// ---- the CIAs ----

const timerText = (t) => `${t.counter} (latch ${t.latch}) ${t.started ? (t.oneshot ? "one-shot" : "continuous") : "stopped"}, counts ${t.counts}`;

/** A CIA's lines (`n` 1 or 2): the ports, the timers, the TOD and the interrupts. */
export function ciaLines(c, n) {
  return [
    `port A: PRA ${c.pra} DDRA ${c.ddra} pins ${c.pa} · port B: PRB ${c.prb} DDRB ${c.ddrb} pins ${c.pb}`
      + `${n === 2 ? ` · VIC bank ${c.vic_bank}` : ""}`,
    `timer A ${timerText(c.ta)}`,
    `timer B ${timerText(c.tb)}`,
    `TOD ${c.tod}${c.tod_running ? "" : " (stopped)"} · alarm ${c.alarm} · SDR ${c.sdr}`,
    `ICR ${c.icr}: ${c.flags} · enabled ${c.enabled} · ${n === 1 ? "IRQ" : "NMI"} line ${c.irq ? "low" : "high"}`,
  ];
}

// ---- the keyboard and the joystick ----

/** The matrix codes (column × 8 + row) by key name, from c64/keyboard.rs's KEY_NAMES. */
export const KEY_NAMES = [
  "INST/DEL", "RETURN", "CRSR RIGHT", "F7", "F1", "F3", "F5", "CRSR DOWN",
  "3", "W", "A", "4", "Z", "S", "E", "LEFT SHIFT",
  "5", "R", "D", "6", "C", "F", "T", "X",
  "7", "Y", "G", "8", "B", "H", "U", "V",
  "9", "I", "J", "0", "M", "K", "O", "N",
  "+", "P", "L", "-", ".", ":", "@", ",",
  "POUND", "*", ";", "CLR/HOME", "RIGHT SHIFT", "=", "UP ARROW", "/",
  "1", "LEFT ARROW", "CTRL", "2", "SPACE", "C=", "Q", "RUN/STOP",
];
const code = (name) => KEY_NAMES.indexOf(name);
export const KEY_DOWN = 0x100;

/** The keys by position (KeyboardEvent.code): the C64's key at the PC key's place, so Shift+2
 *  types the C64's `"`. Ctrl is the joystick's fire button, so the C64's CTRL is on Tab and C=
 *  on the left Alt. The arrows, in the Keyboard window, are the cursor keys (up and left with a
 *  shift, as on the machine); elsewhere they are the joystick. */
export const KEYMAP = {
  ...Object.fromEntries([..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"].map((c) => ["Key" + c, [c]])),
  ...Object.fromEntries([..."0123456789"].map((c) => ["Digit" + c, [c]])),
  Space: ["SPACE"], Enter: ["RETURN"], NumpadEnter: ["RETURN"], Backspace: ["INST/DEL"], Escape: ["RUN/STOP"],
  ShiftLeft: ["LEFT SHIFT"], ShiftRight: ["RIGHT SHIFT"], Tab: ["CTRL"], AltLeft: ["C="], Home: ["CLR/HOME"],
  Minus: ["+"], Equal: ["-"], BracketLeft: ["@"], BracketRight: ["*"], Semicolon: [":"], Quote: [";"], Backslash: ["="],
  Comma: [","], Period: ["."], Slash: ["/"], Backquote: ["LEFT ARROW"], End: ["POUND"], PageUp: ["UP ARROW"],
  F1: ["F1"], F3: ["F3"], F5: ["F5"], F7: ["F7"], F2: ["RIGHT SHIFT", "F1"], F4: ["RIGHT SHIFT", "F3"],
  F6: ["RIGHT SHIFT", "F5"], F8: ["RIGHT SHIFT", "F7"],
  ArrowDown: ["CRSR DOWN"], ArrowRight: ["CRSR RIGHT"], ArrowUp: ["RIGHT SHIFT", "CRSR DOWN"], ArrowLeft: ["RIGHT SHIFT", "CRSR RIGHT"],
};

/** The inputs a key event sends to the matrix (port 1: the code, with KEY_DOWN while down): the
 *  keys KEYMAP gives, pressed in order and let go in reverse. A repeat sends nothing (the matrix
 *  holds the key); null for a key the C64 hasn't. */
export function keyOf(e, down) {
  const keys = KEYMAP[e.code];
  if (!keys) return null;
  if (e.repeat) return [];
  const codes = keys.map(code);
  return down ? codes.map((c) => [1, c | KEY_DOWN]) : codes.reverse().map((c) => [1, c]);
}

const STICK = ["up", "down", "left", "right", "fire"];
/** Joystick 2's bits (port 0, as `Debugger.input(0, ...)` sets them) from the state's text. */
export const padOf = (s) => s.input.joystick2.split(/,\s*/).reduce((m, n) => (STICK.includes(n) ? m | (1 << STICK.indexOf(n)) : m), 0);

// ---- the CPU window ----

const main = (x) => (x?.file === "main.s" ? x.line : undefined);
const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;
const VIC_REGS = ["SP0X", "SP0Y", "SP1X", "SP1Y", "SP2X", "SP2Y", "SP3X", "SP3Y", "SP4X", "SP4Y", "SP5X", "SP5Y", "SP6X", "SP6Y",
  "SP7X", "SP7Y", "MSIGX", "SCROLY", "RASTER", "LPENX", "LPENY", "SPENA", "SCROLX", "YXPAND", "VMCSB", "VICIRQ",
  "IRQMSK", "SPBGPR", "SPMC", "XXPAND", "SPSPCL", "SPBGCL", "EXTCOL", "BGCOL0", "BGCOL1", "BGCOL2", "BGCOL3",
  "SPMC0", "SPMC1", "SP0COL", "SP1COL", "SP2COL", "SP3COL", "SP4COL", "SP5COL", "SP6COL", "SP7COL"];
const SID_REGS = ["FRELO1", "FREHI1", "PWLO1", "PWHI1", "VCREG1", "ATDCY1", "SUREL1", "FRELO2", "FREHI2", "PWLO2", "PWHI2", "VCREG2",
  "ATDCY2", "SUREL2", "FRELO3", "FREHI3", "PWLO3", "PWHI3", "VCREG3", "ATDCY3", "SUREL3", "CUTLO", "CUTHI", "RESON",
  "SIGVOL", "POTX", "POTY", "RANDOM", "ENV3"];
const CIA_REGS = [
  ["CIAPRA", "CIAPRB", "CIDDRA", "CIDDRB", "TIMALO", "TIMAHI", "TIMBLO", "TIMBHI", "TODTEN", "TODSEC", "TODMIN", "TODHRS", "CIASDR", "CIAICR", "CIACRA", "CIACRB"],
  ["CI2PRA", "CI2PRB", "C2DDRA", "C2DDRB", "TI2ALO", "TI2AHI", "TI2BLO", "TI2BHI", "TO2TEN", "TO2SEC", "TO2MIN", "TO2HRS", "CI2SDR", "CI2ICR", "CI2CRA", "CI2CRB"],
];

/** The C64 as the debugger's session and windows see it. No DOM. */
export const C64 = {
  target: "c64",
  cpu: "6510",
  spaces: ["cpu", "ram", "vic", "color", "frame"],
  labels: {
    cpu: "6510 (as banked now)", ram: "RAM (64 KB, under the ROMs and I/O)", vic: "VIC-II's 16 KB (its bank)",
    color: "colour RAM", frame: "frame buffer (504 x 312 colour codes)",
  },
  spaceAddress: (space) => (space === "cpu" || space === "ram" ? "0801" : space === "vic" ? "0400" : "0000"),
  addressDigits: 4,
  eventsMax: 150_000,
  /** A PAL frame (312 lines of 63 cycles) a frame while running, so the beam's seam stays put and
   *  a change made once a frame doesn't flicker. */
  runChunk: 19_656,
  kinds: KINDS,
  alwaysBreak: [],
  /** The VIC-II window's "break on" menu. */
  breakMenu: [
    { id: "badline", label: "badline", title: "A badline starts" },
    { id: "raster", label: "raster line", title: "The raster reaches a line", args: Array.from({ length: 312 }, (_, l) => [hex(l, 3), hex(l, 3)]) },
    { id: "vicreg", label: "register", title: "The CPU reads or writes a VIC-II register", args: VIC_REGS.map((n, i) => [hex(i, 2), n]) },
  ],
  /** The SID window's. */
  soundBreakMenu: [
    { id: "gate", label: "gate on", title: "A voice's gate goes on", args: [["1", "voice 1"], ["2", "voice 2"], ["3", "voice 3"]] },
    { id: "sidreg", label: "register", title: "The CPU writes a SID register", args: SID_REGS.slice(0, 25).map((n, i) => [hex(i, 2), n]) },
  ],
  /** The CIAs' window's. */
  ciaBreakMenu: [
    { id: "irq", label: "IRQ", title: "An IRQ is taken (CIA 1's or the VIC-II's)" },
    { id: "nmi", label: "NMI", title: "An NMI is taken (CIA 2's)" },
    { id: "bank", label: "banking", title: "$01's LORAM/HIRAM/CHAREN or the VIC bank (CIA 2) changes" },
    { id: "underflow", label: "underflow", title: "A timer underflows", args: ["1A", "1B", "2A", "2B"].map((t) => [t, `CIA ${t[0]} timer ${t[1]}`]) },
    { id: "cia1", label: "CIA 1", title: "The CPU reads or writes a CIA 1 register", args: CIA_REGS[0].map((n, i) => [hex(i, 1), n]) },
    { id: "cia2", label: "CIA 2", title: "The CPU reads or writes a CIA 2 register", args: CIA_REGS[1].map((n, i) => [hex(i, 1), n]) },
  ],
  /** Commodore's ROMs, which the playground looks for in web/roms (they can't be published), as
   *  `Debugger.load`'s options. Without them the stub KERNAL and BASIC and the font8x8 characters. */
  romFiles: { kernal: "roms/kernal.rom", basic: "roms/basic.rom", chargen: "roms/chargen.rom" },
  /** `{ roms, useRoms }`: the ROMs found (romFiles') and whether to boot with them. */
  options: ({ roms = null, useRoms = false } = {}) => (useRoms && roms ? roms : {}),
  startMessage: () => "",
  padOf,
  keyOf,
  /** The Keyboard window's lines: the keys the matrix holds, the joysticks. */
  keyboardLines: (s) => [`keys down: ${s.input.keys.join(", ") || "none"}`,
    `joystick 2: ${s.input.joystick2} · joystick 1: ${s.input.joystick1}`,
    "keys by position: Tab is CTRL, left Alt C=, Esc RUN/STOP, Home CLR/HOME; here the arrows are the cursor keys"],
  cpuSections(s, p) {
    const c = s.cpu, q = p?.cpu, where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
    const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
    const instr = c.instr ? `${c.instr.pc}  ${c.instr.text}` : c.sequence ? c.sequence.toUpperCase() + " sequence" : "—";
    const rows = [
      row(c.done ? "retired" : "running", `${instr}${c.done ? "" : ` (cycle ${c.cycles})`}`, where(c.instr)),
      row("next", c.next ? `${c.next.pc}${c.next.sequence ? " " + c.next.sequence.toUpperCase() : ""}` : "—", where(c.next)),
      row("bus", `${c.bus.kind} ${c.bus.addr} = ${c.bus.value}${c.stalled ? ` · stalled by BA (${s.vic.stall ?? "VIC"})` : ""}`),
      ...(c.jammed ? [row("jammed", `on opcode ${c.jammed}`)] : []),
      row("P", `${c.p}  ${c.flags}`),
    ];
    const regs = ["a", "x", "y", "s", "p", "pc"].map((k) => changedCell(k.toUpperCase(), c[k], q?.[k]));
    const pt = s.port;
    const system = [
      `frame ${s.frame} · line ${s.line} cycle ${s.h} · ${s.vic.badline ? "badline · " : ""}BA ${s.vic.ba ? "high" : "low"} · bus ${s.float}`,
      `$01 ${pt.read} (DDR ${pt.ddr}): ${pt.a000}, ${pt.d000}, ${pt.e000} · VIC bank ${s.vic.bank}`,
      `IRQ: VIC ${s.vic.irq ? "low" : "high"}, CIA 1 ${s.cia1.irq ? "low" : "high"} · NMI: CIA 2 ${s.cia2.irq ? "low" : "high"}`,
      `joystick 2: ${s.input.joystick2} · keys: ${s.input.keys.join(", ") || "none"}`,
      `program at ${s.program.load}, starts at ${s.program.start}, ${s.program.length} bytes · ROM: ${s.rom}`,
    ];
    return [
      { title: "6510", html: `<table class="dbg-table">${rows.join("")}</table>` },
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
  position: (s) => `frame ${s.frame} · line ${s.line}·${s.h}`,
  hereSkip: ["6502", "bus"],
  /** The SID's window for its breakpoints, the CIAs' for theirs and the banking, the VIC-II's
   *  for its registers, the raster and badlines. */
  stopWindow: (stop) => {
    const name = stop.text.split(" ")[0];
    if (SID_REGS.includes(name) || /^voice \d gate/.test(stop.text)) return "c64-sid";
    if (CIA_REGS.flat().includes(name) || /^(CIA \d|banking|IRQ taken|NMI taken)/.test(stop.text)) return "c64-cia";
    if (VIC_REGS.includes(name) || /^(raster line|badline)/.test(stop.text)) return "c64-vic";
    return null;
  },
};
