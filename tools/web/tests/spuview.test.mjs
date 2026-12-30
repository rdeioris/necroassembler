// web/spu-view.js: the SPU tab's header, voice rows and sound RAM strip (playback and the WAV
// file are web/audio.js's: audio.test.mjs).
import { test, assert, assertEqual } from "../harness.mjs";
import { headerText, voiceRowsHtml, stripMarks, stripImage, MARKS } from "../../../web/spu-view.js";

const voice = (over = {}) => ({ on: false, pitch: "00001000", start: "00001000", addr: "00001000", repeat: "00001000",
  phase: "off", level: 0, vol: [0, 0], out: 0, ...over });
const spu = (over = {}) => ({ cnt: "0000C000", stat: "00000000", cntbits: ["enable", "unmute"], statbits: [],
  main: { set: ["00003FFF", "00003FFF"], now: [32766, 32766] }, reverbvol: ["00000000", "00000000"],
  cdvol: ["00000000", "00000000"], transfer: { addr: "00001000", mode: 0, fifo: 0 }, irqaddr: "00000000",
  reverbbase: "0007F000", endx: "00000000", noise: "00000000", fm: "00000000", reverbon: "00000000",
  capture: 0, out: [0, 0], voices: Array.from({ length: 24 }, () => voice()), ...over });

test("spu view: the header decodes SPUCNT and the main volume", () => {
  const h = headerText(spu());
  assert(h.includes("SPUCNT C000 enable unmute"), h);
  assert(h.includes("main 32766/32766"), h);
});

test("spu view: 24 voice rows, idle ones dimmed", () => {
  const s = spu();
  s.voices[3] = voice({ on: true, phase: "attack", level: 16384, vol: [100, -100], addr: "00001010" });
  const html = voiceRowsHtml(s);
  assertEqual((html.match(/<tr/g) || []).length, 24, "rows");
  assertEqual((html.match(/class="off"/g) || []).length, 23, "dimmed");
  assert(html.includes("attack") && html.includes("01010"), html);
});

test("spu view: the strip marks capture, reverb, voices, transfer and IRQ", () => {
  const s = spu({ irqaddr: "00002000" });
  s.voices[0] = voice({ on: true, start: "00003000", addr: "00003020", repeat: "00003010" });
  const kinds = stripMarks(s).map((m) => m.kind);
  for (const k of ["capture", "reverb", "start", "repeat", "addr", "transfer", "irq"]) assert(kinds.includes(k), k);
  assert(Object.keys(MARKS).every((k) => MARKS[k].length === 2));
  const rev = stripMarks(s).find((m) => m.kind === "reverb");
  assertEqual([rev.from, rev.to].join(), [0x7f000, 0x80000].join(), "reverb area");
});

test("spu view: the strip image is shaded by byte value", () => {
  const bytes = new Uint8Array(512 * 1024);
  bytes.fill(0xff, 0, 1024);
  const img = stripImage(bytes, 512, 1);
  assertEqual(img.length, 512 * 4);
  assert(img[0] > img[4 * 511], "a full first column is brighter than an empty last one");
});
