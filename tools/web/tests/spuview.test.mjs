// web/spu-view.js: the SPU tab's header, voice rows and sound RAM strip, the WAV file and playback.
import { test, assert, assertEqual } from "../harness.mjs";
import { headerText, voiceRowsHtml, stripMarks, stripImage, MARKS, wavOf, playSamples, RATE } from "../../../web/spu-view.js";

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

test("spu view: a WAV of stereo 16-bit samples at 44.1 kHz", () => {
  const w = wavOf(new Int16Array([1, -1, 32767, -32768]));
  const dv = new DataView(w.buffer), str = (o) => String.fromCharCode(...w.subarray(o, o + 4));
  assertEqual([str(0), str(8), str(12), str(36)], ["RIFF", "WAVE", "fmt ", "data"]);
  assertEqual(dv.getUint32(4, true), 36 + 8, "RIFF size");
  assertEqual([dv.getUint16(20, true), dv.getUint16(22, true), dv.getUint32(24, true)], [1, 2, RATE], "PCM, stereo, rate");
  assertEqual([dv.getUint32(28, true), dv.getUint16(32, true), dv.getUint16(34, true)], [RATE * 4, 4, 16], "byte rate, block, bits");
  assertEqual(dv.getUint32(40, true), 8, "data size");
  assertEqual([0, 1, 2, 3].map((i) => dv.getInt16(44 + i * 2, true)), [1, -1, 32767, -32768]);
});

/** An audio context whose clock is set by hand. */
function fakeAudio() {
  const a = { currentTime: 10, state: "running", closed: 0, source: null };
  Object.assign(a, {
    resume: () => Promise.resolve(),
    close() { a.state = "closed"; a.closed++; return Promise.resolve(); },
    createBuffer: (ch, n, rate) => ({ n, rate, data: [new Float32Array(n), new Float32Array(n)], getChannelData(k) { return this.data[k]; } }),
    createBufferSource: () => (a.source = { connect() {}, start() {}, stop() { a.source.onended?.(); } }),
    destination: {},
  });
  return a;
}

test("spu view: playing reports its position, wraps it when looping, and ends once", () => {
  const ctx = fakeAudio(), n = RATE; // one second
  let ended = 0;
  const p = playSamples(new Int16Array(n * 2), ctx, { onended: () => ended++ });
  assertEqual(ctx.source.loop, false, "not looping");
  ctx.currentTime = 10.25;
  assertEqual(p.position(), 0.25, "a quarter of a second in");
  ctx.currentTime = 12;
  assertEqual(p.position(), 1, "held at the end");
  ctx.source.onended();
  assertEqual(p.position(), null, "ended");
  p.stop();
  assertEqual([ended, ctx.closed], [1, 1], "ended and closed once");

  const c2 = fakeAudio(), q = playSamples(new Int16Array(n * 2), c2, { loop: true });
  assertEqual(c2.source.loop, true, "looping");
  c2.currentTime = 12.5;
  assertEqual(q.position(), 0.5, "wrapped");
  q.stop();
  assertEqual(q.position(), null, "stopped");
});

test("spu view: a WAV and playing at another rate (Paula's 44,061 Hz)", () => {
  const samples = new Int16Array([1, -1, 2, -2]);
  const dv = new DataView(wavOf(samples, 44061).buffer);
  assertEqual([dv.getUint32(24, true), dv.getUint32(28, true)], [44061, 176244], "rate and byte rate");
  assertEqual(new DataView(wavOf(samples).buffer).getUint32(24, true), 44100, "the default rate");
  const ctx = fakeAudio(), p = playSamples(samples, ctx, { rate: 44061 });
  assertEqual(ctx.source.buffer.rate, 44061, "the buffer's rate");
  p.stop();
  const c2 = fakeAudio();
  playSamples(samples, c2).stop();
  assertEqual(c2.source.buffer.rate, 44100, "the default buffer rate");
});
