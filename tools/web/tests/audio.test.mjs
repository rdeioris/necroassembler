// web/audio.js: the debugger's audio for every machine — playback at the description's rate, the
// playhead at its cycles per sample, the WAV file, the range ▶ plays — and the session playing it.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import { wavOf, playSamples, playRange, playheadAt, rangeOf, selectionOf, audioOf } from "../../../web/audio.js";
import { createSession } from "../../../web/debugger.js";
import { PSX } from "../../../web/psx-view.js";
import { MD } from "../../../web/md-view.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const PSX_AUDIO = { cycles: 768, rate: 44100 };
const MD_AUDIO = { cycles: 144, rate: 53267 };

function header(w) {
  const dv = new DataView(w.buffer), str = (o) => String.fromCharCode(...w.subarray(o, o + 4));
  return { dv, str };
}

test("audio: a WAV of stereo 16-bit samples at 44.1 kHz", () => {
  const w = wavOf(new Int16Array([1, -1, 32767, -32768]), 44100);
  const { dv, str } = header(w);
  assertEqual([str(0), str(8), str(12), str(36)], ["RIFF", "WAVE", "fmt ", "data"]);
  assertEqual(dv.getUint32(4, true), 36 + 8, "RIFF size");
  assertEqual([dv.getUint16(20, true), dv.getUint16(22, true), dv.getUint32(24, true)], [1, 2, 44100], "PCM, stereo, rate");
  assertEqual([dv.getUint32(28, true), dv.getUint16(32, true), dv.getUint16(34, true)], [44100 * 4, 4, 16], "byte rate, block, bits");
  assertEqual(dv.getUint32(40, true), 8, "data size");
  assertEqual([0, 1, 2, 3].map((i) => dv.getInt16(44 + i * 2, true)), [1, -1, 32767, -32768]);
});

test("audio: the WAV header has the rate it is given", () => {
  const { dv } = header(wavOf(new Int16Array([0, 0]), 53267));
  assertEqual([dv.getUint32(24, true), dv.getUint32(28, true)], [53267, 53267 * 4], "rate, byte rate");
});

/** An audio context whose clock is set by hand; `rates` gets each buffer's sample rate. */
function fakeAudio(sampleRate = null) {
  const a = { currentTime: 10, state: "running", closed: 0, source: null, sampleRate, rates: [] };
  Object.assign(a, {
    resume: () => Promise.resolve(),
    close() { a.state = "closed"; a.closed++; return Promise.resolve(); },
    createBuffer: (ch, n, rate) => {
      a.rates.push(rate);
      return { n, sampleRate: rate, data: [new Float32Array(n), new Float32Array(n)], getChannelData(k) { return this.data[k]; } };
    },
    createBufferSource: () => (a.source = { connect() {}, start() {}, stop() { a.source.onended?.(); } }),
    destination: {},
  });
  return a;
}

/** A window whose AudioContext is a fake one; `contexts` gets each one opened. */
function fakeWindow() {
  const win = { contexts: [] };
  win.AudioContext = function ({ sampleRate }) {
    const a = fakeAudio(sampleRate);
    win.contexts.push(a);
    return a;
  };
  return win;
}

test("audio: playing reports its position, wraps it when looping, and ends once", () => {
  const ctx = fakeAudio(), n = 44100; // one second
  let ended = 0;
  const p = playSamples(new Int16Array(n * 2), 44100, ctx, { onended: () => ended++ });
  assertEqual(ctx.source.loop, false, "not looping");
  assertEqual(ctx.rates, [44100], "the buffer's rate");
  ctx.currentTime = 10.25;
  assertEqual(p.position(), 0.25, "a quarter of a second in");
  ctx.currentTime = 12;
  assertEqual(p.position(), 1, "held at the end");
  ctx.source.onended();
  assertEqual(p.position(), null, "ended");
  p.stop();
  assertEqual([ended, ctx.closed], [1, 1], "ended and closed once");

  const c2 = fakeAudio(), q = playSamples(new Int16Array(n * 2), 44100, c2, { loop: true });
  assertEqual(c2.source.loop, true, "looping");
  c2.currentTime = 12.5;
  assertEqual(q.position(), 0.5, "wrapped");
  q.stop();
  assertEqual(q.position(), null, "stopped");
});

test("audio: a window's own context is opened at the rate", () => {
  const win = fakeWindow();
  playSamples(new Int16Array(4), 53267, win).stop();
  assertEqual([win.contexts[0].sampleRate, win.contexts[0].rates[0]], [53267, 53267], "context and buffer");
});

test("audio: the playhead is the cycle the sound heard was made at", () => {
  assertEqual(playheadAt([1000, 1_000_000], 1, PSX_AUDIO), 1_000_000, "cut at the range's end");
  assertEqual(playheadAt([1000, 1e12], 1, PSX_AUDIO), 1000 + 44100 * 768, "a second of PlayStation sound");
  assertEqual(playheadAt([0, 1e12], 100 / 53267, MD_AUDIO), 100 * 144, "100 Mega Drive samples");
  assertEqual(playheadAt([0, 10], null, MD_AUDIO), null, "nothing playing");
  const ctx = fakeAudio(), pb = playRange(new Int16Array(2000), [500, 500 + 1000 * 144], MD_AUDIO, ctx, { loop: true });
  assertEqual([pb.from, pb.to], [500, 500 + 1000 * 144], "the range");
  ctx.currentTime = 10 + 10 / 53267;
  assertEqual(pb.cycle(), 500 + 10 * 144, "ten samples in");
  pb.p.stop();
  assertEqual(pb.cycle(), null, "ended");
});

test("audio: the range to play and the selection", () => {
  const at = { view: [100, 900], cycle: 300, frontier: 700 };
  assertEqual(rangeOf("view", at), [100, 700], "the visible range, cut at the frontier");
  assertEqual(rangeOf("view", { ...at, selection: [200, 400] }), [200, 400], "the selection");
  assertEqual(rangeOf("cursor", at), [300, 700], "from the cursor");
  assertEqual(rangeOf("cursor", { ...at, cycle: 700 }), null, "nothing past the frontier");
  assertEqual([selectionOf(400, 200), selectionOf(5, 5)], [[200, 400], null], "either way round; empty is none");
});

test("audio: a run's rate is the state's audiorate when it has one, else the description's", () => {
  assertEqual(audioOf(MD_AUDIO, { cycle: 0 }), MD_AUDIO, "no audiorate: the description's");
  assertEqual(audioOf(MD_AUDIO, null), MD_AUDIO, "no state yet");
  assertEqual(audioOf(MD_AUDIO, { audiorate: 49262 }), { cycles: 144, rate: 49262 }, "the state's rate, the description's cycles");
  assertEqual(audioOf(null, { audiorate: 49262 }), null, "no audio log");
  const ctx = fakeAudio(), pb = playRange(new Int16Array(2000), [0, 1e9], audioOf(MD_AUDIO, { audiorate: 49262 }), ctx);
  assertEqual(ctx.rates, [49262], "played at the state's rate");
  ctx.currentTime = 10 + 100 / 49262;
  assertEqual(pb.cycle(), 100 * 144, "the playhead at it");
  pb.p.stop();
});

/** necro.Debugger, its machines' states given `audiorate` (as a machine whose rate depends on the
 *  run gives it). */
function withAudiorate(rate) {
  const D = Object.create(necro.Debugger);
  D.load = (...args) => {
    const d = necro.Debugger.load(...args);
    return new Proxy(d, {
      get(t, k) {
        if (k === "state") return () => JSON.stringify({ ...JSON.parse(t.state()), audiorate: rate });
        const v = t[k];
        return typeof v === "function" ? v.bind(t) : v;
      },
    });
  };
  return D;
}

function session(target, path, desc, Debugger = necro.Debugger) {
  const r = check(target, readFileSync(join(root, path), "utf8"));
  const frames = [], events = [];
  const s = createSession({ Debugger, target, exe: r.bytes, listing: r.listing, desc,
    emit: (ev, arg) => events.push([ev, arg]), frame: (f) => frames.push(f) });
  s.restart();
  s.run();
  for (let n = 0; frames.length && n < 2; n++) frames.shift()();
  s.stop();
  while (frames.length) frames.shift()();
  return { s, events };
}

test("audio: the session plays a Mega Drive selection at 53,267 Hz, 144 cycles a sample", () => {
  const { s, events } = session("genesis", "examples/genesis/fm.s", MD);
  assertEqual(s.sampling, MD_AUDIO, "the description's audio");
  const from = 144 * 10;
  s.selection = [from, from + 144 * 1000];
  const win = fakeWindow(), pb = s.play("view", win, { loop: true });
  assert(pb, "playing");
  const ctx = win.contexts[0];
  assertEqual([ctx.sampleRate, ctx.rates[0]], [53267, 53267], "the context's and the buffer's sample rate");
  assertEqual(ctx.source.buffer.n, 1000, "a sample every 144 cycles");
  assertEqual(s.playback, pb, "the timeline follows it");
  assertEqual(events.filter((e) => e[0] === "playback").pop()[1], pb, "announced");
  ctx.currentTime = 10 + 250 / 53267;
  assertEqual(pb.cycle(), from + 250 * 144, "the playhead, 250 samples in");
  ctx.currentTime = 10 + 1250 / 53267;
  assertEqual(pb.cycle(), from + 250 * 144, "looping: wrapped");
  s.playback = null;
  assertEqual([ctx.closed, pb.cycle(), s.playback], [1, null, null], "■ stops it");
  s.close();
});

test("audio: the session plays the PlayStation's at 44,100 Hz, 768 cycles a sample, and ends", () => {
  const { s } = session("psx", "examples/psx/interrupts.s", PSX);
  assertEqual(s.sampling, PSX_AUDIO, "the description's audio");
  s.selection = [768 * 10, 768 * 110];
  const win = fakeWindow(), pb = s.play("view", win);
  const ctx = win.contexts[0];
  assertEqual([ctx.sampleRate, ctx.rates[0], ctx.source.buffer.n], [44100, 44100, 100], "rate and samples");
  ctx.currentTime = 10 + 50 / 44100;
  assertEqual(pb.cycle(), 768 * 60, "50 samples in");
  ctx.source.onended();
  assertEqual(s.playback, null, "over at its end");
  const again = s.play("view", fakeWindow());
  assert(again && s.playback === again, "plays again");
  s.restart();
  assertEqual(s.playback, null, "a restart stops it");
  s.close();
});

test("audio: the session plays, saves and draws the playhead at the state's audiorate when it has one", () => {
  const { s } = session("genesis", "examples/genesis/fm.s", MD, withAudiorate(49716));
  assertEqual(s.sampling, { cycles: 144, rate: 49716 }, "the run's audio: the state's rate");
  s.selection = [144 * 10, 144 * 1010];
  const win = fakeWindow(), pb = s.play("view", win);
  const ctx = win.contexts[0];
  assertEqual([ctx.sampleRate, ctx.rates[0], ctx.source.buffer.n], [49716, 49716, 1000], "rate and samples");
  ctx.currentTime = 10 + 250 / 49716;
  assertEqual(pb.cycle(), 144 * 260, "the playhead, 250 samples in at 49,716 Hz");
  s.playback = null;
  s.close();
});
