// web/md-view.js: CRAM colours, the frame buffer, tiles, planes, sprites and the VDP panel.
import { test, assertEqual } from "../harness.mjs";
import { cramRgb, frameRgba, tilePixels, planePixels, spriteList, vdpLines, pixelSource, layout, KINDS, MD } from "../../../web/md-view.js";

test("md view: CRAM colours, shadow and highlight", () => {
  assertEqual(cramRgb(0x000E).join(), "252,0,0", "red at full: 7 steps of 36");
  assertEqual(cramRgb(0x0EEE).join(), "252,252,252", "white");
  assertEqual(cramRgb(0x000E, 1).join(), "126,0,0", "shadow halves");
  assertEqual(cramRgb(0x0000, 2).join(), "126,126,126", "highlight adds half");
  assertEqual(cramRgb(0x000E, 2).join(), "252,126,126", "highlight: half plus 126");
});

test("md view: the frame buffer's words become RGBA", () => {
  // pixel 0: BGR 9 bits with red 7; pixel 1: blue 7, shadowed; pixel 2 (next row): green 7, highlighted
  const bytes = new Uint8Array(3 * 2 * 2);
  bytes.set([0x00, 0x07, 0x03, 0xC0], 0);
  bytes.set([0x04, 0x38], 6);
  const d = frameRgba(bytes, 2, 2, 3);
  assertEqual([...d.slice(0, 8)].join(), "252,0,0,255,0,0,126,255", "row 0");
  assertEqual([...d.slice(8, 12)].join(), "126,252,126,255", "row 1 starts at the stride");
});

test("md view: tiles and planes decode from VRAM", () => {
  const vram = new Uint8Array(0x10000);
  vram.fill(0x12, 32, 64); // tile 1: every row 1 2 1 2 1 2 1 2
  assertEqual(tilePixels(vram, 1).slice(0, 4).join(), "1,2,1,2", "nibbles, high first");
  vram[0xC000] = 0x20; vram[0xC001] = 0x01; // plane A cell (0,0): palette 1, tile 1
  const p = planePixels(vram, 0xC000, 64, 32);
  assertEqual(p.width, 512, "64 cells wide");
  assertEqual(p.pixels[0], 16 + 1, "palette 1 colour 1 = CRAM index 17");
  vram[0xC002] = 0x08; vram[0xC003] = 0x01; // cell (1,0): H flip, tile 1
  assertEqual(planePixels(vram, 0xC000, 64, 32).pixels[8], 2, "flipped: the row's last pixel first");
  vram.fill(0x33, 32, 36); // tile 1's row 0 is now 3s
  vram[0xC004] = 0x10; vram[0xC005] = 0x01; // cell (2,0): V flip, tile 1
  const v = planePixels(vram, 0xC000, 64, 32);
  assertEqual(v.pixels[16] + "," + v.pixels[7 * 512 + 16], "1,3", "V flip: row 7 on top, row 0 at the bottom");
});

test("md view: the sprite list follows the links", () => {
  const vram = new Uint8Array(0x10000);
  const put = (n, y, size, link, attr, x) => {
    const a = 0xF000 + n * 8;
    vram.set([y >> 8, y & 255, size, link, attr >> 8, attr & 255, x >> 8, x & 255], a);
  };
  put(0, 128, 0x04, 2, 0x0010, 128); // 2 cells wide, 1 high, links to 2
  put(2, 140, 0x00, 0, 0x8020, 150); // 1x1, priority, end
  const l = spriteList(vram, 0xF000, true);
  assertEqual(l.map((s) => s.n).join(), "0,2", "link order");
  assertEqual(l[0].x + "," + l[0].y + "," + l[0].w + "," + l[0].h, "0,0,16,8", "screen position and size");
  assertEqual(l[1].pri, true, "priority");
  put(2, 140, 0x00, 2, 0x8020, 150); // a link to itself
  assertEqual(spriteList(vram, 0xF000, true).length, 2, "a loop ends");
  put(2, 140, 0x00, 70, 0x8020, 150); // a link past H32's 64 entries, within H40's 80
  assertEqual(spriteList(vram, 0xF000, false).length, 2, "H32: a link past the table ends the list");
  assertEqual(spriteList(vram, 0xF000, true).map((s) => s.n).join(), "0,2,70", "H40: entry 70 is in the table");
});

test("md view: the sprite table's base ignores bit 0 of register 5 in H40", () => {
  const regs = Array(24).fill(0);
  regs[5] = 0x79;
  assertEqual(layout(regs).sprites, 0xF200, "H32: every bit");
  regs[12] = 0x81;
  assertEqual(layout(regs).sprites, 0xF000, "H40: bit 0 ignored");
});

test("md view: the VDP panel decodes the registers", () => {
  const lines = vdpLines({ regs: Array(24).fill("00").map((v, i) => (i === 1 ? "74" : i === 12 ? "81" : v)),
    decoded: [], pending: false, code: "01", addr: "C000", fifo: [], dma: null, status: "3400", hv: "0000" });
  assertEqual(lines.some((l) => l.includes("display on") && l.includes("VINT on")), true, "reg 1");
  assertEqual(lines.some((l) => l.includes("H40")), true, "reg 12");
  assertEqual(lines.some((l) => l.includes("VRAM write") && l.includes("C000")), true, "the latch");
});

test("md view: the VDP panel shows the FIFO, the DMA and the decoded registers", () => {
  const lines = vdpLines({ regs: Array(24).fill("00"), decoded: ["reg 0 = 00h: HINT off"], pending: true,
    code: "03", addr: "0002", fifo: [{ code: "03", addr: "0002", value: "0EEE" }],
    dma: { kind: "68000→VRAM", source: "FF0000", left: 12 }, status: "3602", hv: "1234" });
  assertEqual(lines.some((l) => l.includes("CRAM write") && l.includes("0EEE")), true, "a FIFO entry");
  assertEqual(lines.some((l) => l.includes("68000→VRAM") && l.includes("FF0000") && l.includes("12")), true, "DMA");
  assertEqual(lines.some((l) => l.includes("second word pending")), true, "pending");
  assertEqual(lines.includes("reg 0 = 00h: HINT off"), true, "the machine's own decoding");
});

test("md view: the pixel's source is the winning layer", () => {
  const vram = new Uint8Array(0x10000);
  vram.fill(0x11, 32, 64); // tile 1: colour 1 everywhere
  const regs = Array(24).fill(0);
  regs[1] = 0x44; regs[2] = 0xC000 >> 10; regs[4] = 0xE000 >> 13; regs[12] = 0x81; regs[16] = 0x01;
  vram[0xE000] = 0x20; vram[0xE001] = 0x01; // plane B cell (0,0): palette 1, tile 1
  const vsram = new Uint8Array(80);
  assertEqual(pixelSource(vram, vsram, regs, [], 3, 3).layer, "plane B", "only B is opaque");
  vram[0xC000] = 0x80; vram[0xC001] = 0x01; // plane A cell (0,0): high, tile 1
  const a = pixelSource(vram, vsram, regs, [], 3, 3);
  assertEqual(a.layer + " " + a.tile + " " + a.pal + " " + a.pri, "plane A 1 0 true", "A high wins");
  const sprites = [{ n: 4, x: 0, y: 0, w: 8, h: 8, tile: 1, pal: 2, pri: false, hflip: false, vflip: false }];
  assertEqual(pixelSource(vram, vsram, regs, sprites, 3, 3).layer, "plane A", "a low sprite under A high");
  sprites[0].pri = true;
  assertEqual(pixelSource(vram, vsram, regs, sprites, 3, 3).layer, "sprite 4", "a high sprite on top");
  assertEqual(pixelSource(vram, vsram, regs, [], 20, 20).layer, "background", "nothing there");
});

test("md view: the search's event kinds", () => {
  assertEqual(KINDS[0][0], "", "any event first");
  assertEqual(KINDS.some(([k]) => k === "reg") && KINDS.some(([k]) => k === "exception"), true, "VDP registers, exceptions");
});

// One fixed Mega Drive state; tools/web/tests/amigaview.test.mjs checks the shared 68000 view
// against the same output.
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

test("md view: the CPU tab is pinned", () => {
  const out = MD.cpuSections(PINNED, PINNED_PREV).map((x) => x.title + "\n" + x.html).join("\n");
  const expected = PINNED_68000 + "\n" + PINNED_REGISTERS + "\nSystem\n<pre class=\"dbg-pre\">"
    + "IPL 0 · VINT pending · HINT - · bus owner 68000\n"
    + "Z80 bus taken by the 68000 · out of reset · bank 000000\n"
    + "pad 1: Up B · TMSS unlocked\n"
    + "frame 3 · line 100 · pixel 42</pre>";
  assertEqual(out, expected, "the CPU tab");
  assertEqual(JSON.stringify(MD.sourceLines(PINNED)), JSON.stringify([[8, "dbg-s1"], [7, "dbg-s4"]]), "tinted lines");
  assertEqual(MD.focusLine(PINNED), 7, "the instruction's line");
});
