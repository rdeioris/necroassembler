// One fixed Mega Drive state and what the 68000's view makes of it, shared by mdview.test.mjs and
// amigaview.test.mjs (which checks the shared 68000 view against the same output). No tests here:
// run_tests.mjs loads only *.test.mjs.
const h8 = (n) => n.toString(16).toUpperCase().padStart(8, "0");
export const PINNED = {
  cpu: {
    d: [5, 0x12345678, 0, 0, 0, 0, 0, 0xFFFF].map(h8), a: [0xFF0000, 0, 0, 0, 0, 0, 0, 0xFFFE00].map(h8),
    usp: "00000000", ssp: "00FFFE00", pc: "00000206", sr: "2704", flags: "S --Z--", ird: "7A05", irc: "4E71",
    instr: { pc: "000204", text: "moveq #5,d0", file: "main.s", line: 7 }, next: { pc: "000206", file: "main.s", line: 8 },
    bus: "fetch.w 000208 (clock 2 of 4)", wait: null, exception: null,
  },
  irq: { ipl: 0 }, vdp: { vint: true, hint: false }, busowner: "68000",
  z80: { granted: true, busreq: true, reset: false, bank: "000000" }, pad: 0x11, tmss: true, frame: 3, scanline: 100, pixel: 42,
};
export const PINNED_PREV = { cpu: { ...PINNED.cpu, d: ["00000000", ...PINNED.cpu.d.slice(1)] } };
const td = (stage, text, at = "") => `<tr><td class="stage">${stage}</td><td>${text}</td><td class="t-dim">${at}</td></tr>`;
const cell = (text, chg = false) => `<span class="${chg ? "chg" : ""}">${text}</span>`;
export const PINNED_68000 = "68000\n<table class=\"dbg-table\">" + td("instruction", "000204  moveq #5,d0", "main.s:7")
  + td("next", "000206", "main.s:8") + td("bus", "fetch.w 000208 (clock 2 of 4)") + td("wait", "none")
  + td("SR", "2704  S --Z--") + "</table>";
export const PINNED_REGISTERS = "Registers\n<div class=\"dbg-regs\">" + cell("d0  00000005", true)
  + ["d1  12345678", "d2  00000000", "d3  00000000", "d4  00000000", "d5  00000000", "d6  00000000",
    "d7  0000FFFF", "a0  00FF0000", "a1  00000000", "a2  00000000", "a3  00000000", "a4  00000000",
    "a5  00000000", "a6  00000000", "a7  00FFFE00", "usp 00000000", "ssp 00FFFE00", "pc  00000206",
    "sr  2704", "ird 7A05", "irc 4E71"].map((x) => cell(x)).join("") + "</div>";
