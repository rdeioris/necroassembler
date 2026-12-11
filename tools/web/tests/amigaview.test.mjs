// web/m68k-view.js and web/amiga-view.js: the 68000 shared with the Mega Drive, and the Amiga's
// description: DMA slots, the copper list, minterms, bitplanes, the frame buffer, Paula, the
// System section and the windows a stop is about.
import { test, assertEqual } from "../harness.mjs";
import { m68kSections } from "../../../web/m68k-view.js";
import {
  AMIGA, KINDS, SAMPLE_RATE, SAMPLE_CYCLES, slotName, slotColour, copperList, minterm, decodePlanes, frameToRgba,
  paulaHeader, channelRows, systemLines,
} from "../../../web/amiga-view.js";
import { PAULA_CLOCK } from "../../../web/tools/amiga/paula.js";
import { PINNED, PINNED_PREV, PINNED_68000, PINNED_REGISTERS } from "./fixtures-md.mjs";

test("amiga view: the 68000's sections are the Mega Drive's, character for character", () => {
  const out = m68kSections(PINNED.cpu, PINNED_PREV.cpu).map((x) => x.title + "\n" + x.html).join("\n");
  assertEqual(out, PINNED_68000 + "\n" + PINNED_REGISTERS, "68000 and Registers");
});

test("amiga view: DMA slots by owner code", () => {
  assertEqual(slotName(0), "free", "0");
  assertEqual(slotName(1), "refresh", "1");
  assertEqual(slotName(4), "audio 1", "4");
  assertEqual(slotName(14), "sprite 7", "14");
  assertEqual(slotName(15), "bitplane 1", "15");
  assertEqual(slotName(21), "copper", "21");
  assertEqual(slotName(23), "CPU", "23");
  const colours = Array.from({ length: 24 }, (_, i) => slotColour(i));
  assertEqual(new Set(colours).size, 24, "24 distinct colours");
});

test("amiga view: the copper list reads MOVE, WAIT and SKIP", () => {
  const l = copperList(new Uint8Array([0x01, 0x80, 0x0F, 0x00, 0x2C, 0x07, 0xFF, 0xFE, 0xFF, 0xFF, 0xFF, 0xFE]), 0x1000, 0x1004);
  assertEqual(l.map((x) => x.text).join("|"), "MOVE COLOR00,$0F00|WAIT $2C,$06|WAIT $FF,$FE (end)", "texts");
  assertEqual(l.map((x) => x.addr).join(), [0x1000, 0x1004, 0x1008].join(), "addresses");
  assertEqual(l.map((x) => x.here).join(), "false,true,false", "here");
  assertEqual(copperList(new Uint8Array([0x40, 0x01, 0xFF, 0x01]), 0, 0)[0].text, "SKIP $40,$00 mask $7F,$00", "skip, horizontal position not compared");
  assertEqual(copperList(new Uint8Array([0x40, 0x01, 0xFF, 0xFF]), 0, 0)[0].text, "SKIP $40,$00", "skip, every bit compared");
  assertEqual(copperList(new Uint8Array([0x40, 0x01, 0x80, 0x00]), 0, 0)[0].text, "WAIT $40,$00 mask $00,$00", "no bit compared");
});

test("amiga view: minterms as expressions", () => {
  assertEqual(minterm(0xCA), "AB + aC", "$CA");
  assertEqual(minterm(0xF0), "A", "$F0");
  assertEqual(minterm(0x00), "0", "$00");
});

test("amiga view: bitplanes decode to colour indices", () => {
  const chip = new Uint8Array(0x100);
  chip.set([0x80, 0x00, 0x00, 0x01], 0x10); // plane 1: $8000, $0001
  chip.set([0xC0, 0x00, 0x00, 0x00], 0x40); // plane 2: $C000, $0000
  const px = decodePlanes(chip, [0x10, 0x40], [0, 0], 2, 16, 2);
  assertEqual(px.length, 32, "w x h");
  assertEqual([px[0], px[1], px[2], px[16 + 15]].join(), "3,2,0,1", "pixels");
});

test("amiga view: the frame buffer's 0RGB words become RGBA", () => {
  assertEqual([...frameToRgba(new Uint8Array([0x00, 0x0F, 0xF0, 0x00]), 2, 1)].join(), "255,0,0,255,0,255,0,255", "red, green");
});

const channel = (over = {}) => ({
  dma: false, state: "idle", lc: "000000", len: 0, per: 0, vol: 0, dat: "0000", pt: "000000", left: 0, count: 0, output: 0, ...over,
});
const PAULA = {
  intena: { value: "4021", inten: true, bits: ["TBE", "VERTB"] },
  intreq: { value: "0020", bits: ["VERTB"] },
  level: 3,
  adkcon: "0000",
  channels: [channel({ dma: true, state: "high byte", lc: "0257C4", len: 16, per: 428, vol: 64, pt: "0257CA", left: 13, output: 90 }),
    channel(), channel(), channel()],
};

test("amiga view: Paula's header and channels", () => {
  assertEqual(paulaHeader(PAULA), "INTENA INTEN TBE VERTB · INTREQ VERTB · level 3 · ADKCON 0000", "header");
  const r = channelRows(PAULA);
  assertEqual(r.length, 4, "four channels");
  assertEqual(r[0].hz, Math.round(PAULA_CLOCK.pal / 428), "the period's rate");
  assertEqual(r[0].dma + "," + r[1].dma, "true,false", "DMA");
  assertEqual(r[0].n + " " + r[0].state + " " + r[0].lc + " " + r[0].len + " " + r[0].vol + " " + r[0].left, "0 high byte 0257C4 16 64 13", "fields");
  assertEqual(r[1].hz, 0, "no period, no rate");
  assertEqual(paulaHeader({ ...PAULA, intena: { value: "0000", inten: false, bits: [] }, intreq: { value: "0000", bits: [] } }),
    "INTENA - · INTREQ - · level 3 · ADKCON 0000", "nothing enabled");
});

const timer = (count, latch, running) => ({ count, latch, cr: running ? "01" : "00", running, oneshot: false });
const cia = (over = {}) => ({
  pra: "FF", prb: "FF", ddra: "00", ddrb: "00", ta: timer("0000", "0000", false), tb: timer("0000", "0000", false),
  tod: "000000", tod_latched: null, tod_stopped: false, alarm: "000000", sdr: "00", icr: [], mask: [], irq: false, ...over,
});
const AMIGA_STATE = {
  machine: "amiga", cycle: 3000000, frame: 21, scanline: 34, pixel: 422,
  cpu: PINNED.cpu, halted: null, beam: { v: 34, h: 211, lof: true },
  paula: PAULA,
  cia_a: cia({ pra: "7C", ta: timer("1234", "FFFF", true), icr: ["TA"], mask: ["TA", "FLG"], tod: "000123" }),
  cia_b: cia(),
  overlay: false,
  input: { joystick: ["up", "fire"], mouse_x: 12, mouse_y: 250, left: true, right: false },
  pad: 17,
};

test("amiga view: the CPU tab's System section", () => {
  assertEqual(AMIGA.cpuSections(AMIGA_STATE, null).map((x) => x.title).join(), "68000,Registers,System", "sections");
  const lines = systemLines(AMIGA_STATE);
  assertEqual(lines[0], "INTENA INTEN TBE VERTB · INTREQ VERTB · IPL 3", "interrupts");
  assertEqual(lines[1], "CIA-A TA 1234/FFFF running · TB stopped · ICR TA · mask TA FLG · TOD 000123", "CIA-A");
  assertEqual(lines[2], "CIA-B TA stopped · TB stopped · ICR - · mask - · TOD 000000", "CIA-B");
  assertEqual(lines[3], "overlay off · LED on", "overlay and LED");
  assertEqual(lines[4], "joystick: Up Fire · mouse 12,250 · left", "controllers");
  assertEqual(lines[5], "frame 21 · line 34 · h 211", "beam");
  assertEqual(lines.length, 6, "not halted");
  const text = AMIGA.cpuSections(AMIGA_STATE, null)[2].html;
  assertEqual(text.includes("overlay off") && text.includes("joystick: Up Fire"), true, "the System text");
  const halted = systemLines({ ...AMIGA_STATE, halted: "double bus fault", pad: 0, input: { ...AMIGA_STATE.input, left: false } });
  assertEqual(halted[4], "joystick: none · mouse 12,250", "nothing held");
  assertEqual(halted.at(-1), "halted: double bus fault", "halted");
});

test("amiga view: the description", () => {
  assertEqual(AMIGA.target + " " + AMIGA.cpu, "amiga 68000", "target");
  assertEqual(AMIGA.spaces.join(), "cpu,chip,rom,custom,frame,slots", "spaces");
  assertEqual(AMIGA.spaces.every((s) => AMIGA.labels[s]), true, "every space labelled");
  assertEqual(AMIGA.spaceAddress("cpu") + " " + AMIGA.spaceAddress("chip") + " " + AMIGA.spaceAddress("rom"), "00020000 00020000 00000000", "addresses");
  assertEqual(AMIGA.stopWindow({ text: "AUD2 requested" }), "amiga-paula", "Paula");
  assertEqual(AMIGA.stopWindow({ text: "blit started: BLTSIZE ..." }), "amiga-chipset", "a blit");
  assertEqual(AMIGA.stopWindow({ text: "copper instruction at 022A2C" }), "amiga-chipset", "the copper");
  assertEqual(AMIGA.stopWindow({ text: "write at 000100" }), null, "a watchpoint");
  assertEqual(AMIGA.position(AMIGA_STATE), "frame 21 · line 34", "position");
  assertEqual(AMIGA.focusLine(AMIGA_STATE), 7, "focus");
  assertEqual(AMIGA.padPort + " " + AMIGA.mousePort, "1 0", "ports");
  assertEqual(SAMPLE_RATE + " " + SAMPLE_CYCLES, "44061 161", "audio");
  assertEqual(AMIGA.audio.sampleRate + " " + AMIGA.audio.sampleCycles, "44061 161", "audio in the description");
});

test("amiga view: the search's event kinds", () => {
  const kinds = KINDS.map(([k]) => k);
  assertEqual(kinds[0], "", "any event first");
  const want = [
    // the core's
    "instr", "exception", "fetch", "read", "write", "tas", "iack", "wait", "int", "line", "vblank", "input",
    // Task 18b's
    "MOVE", "WAIT", "SKIP", "waiting", "blit", "custom", "block", "on", "off", "dat", "underflow", "alarm", "icr",
    "port", "reg", "dma", "cpu",
  ];
  assertEqual(want.filter((k) => !kinds.includes(k)).join(), "", "every kind");
  assertEqual(new Set(kinds).size, kinds.length, "no kind twice");
});
