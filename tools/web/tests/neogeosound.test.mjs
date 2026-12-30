// The Neo Geo's Sound and System windows (web/panels/neogeo-sound.js, neogeo-system.js) on stubs, and what
// web/neogeo-view.js decodes for them, checked against the sound test programs run on the real WASM Debugger.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import { NEOGEO, soundHtml, ssgRows, adpcmRows, decodeSample } from "../../../web/neogeo-view.js";
import { createSession } from "../../../web/debugger.js";
import { wavOf } from "../../../web/audio.js";
import { parseWav } from "../../../web/tools/audio.js";
import { neoRoms } from "../../../web/tools/common/memmap.js";
import soundPanel from "../../../web/panels/neogeo-sound.js";
import systemPanel from "../../../web/panels/neogeo-system.js";

const dir = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "tests", "vm", "neogeo");
const text = (n) => readFileSync(join(dir, n), "utf8"), bytes = (n) => new Uint8Array(readFileSync(join(dir, n)));
/** A sound test program run to its first stop on one of `breaks`: the state and its session. */
function runTo(name, breaks, options = {}) {
  const r = check("neogeo", text(name + ".s"), { "test.inc": text("test.inc"), "sound.inc": text("sound.inc"), "driver.inc": text("driver.inc"),
    [name + "_sound.s"]: text(name + "_sound.s"), "tone_a.wav": bytes("tone_a.wav"), "tone_b.wav": bytes("tone_b.wav") });
  const s = createSession({ Debugger: necro.Debugger, target: "neogeo", exe: r.bytes, listing: r.listing, desc: NEOGEO, emit() {}, frame() {}, options });
  s.restart(options);
  s.dbg.set_breakpoints(breaks);
  const out = JSON.parse(s.dbg.run(12_000_000));
  assert(out.stop, name + ": stopped on " + breaks);
  s.dbg.step_cycle(1000);
  return { s, state: JSON.parse(s.dbg.state()), stop: out.stop };
}

test("neogeo sound: an FM key on, its note and rate", () => {
  const { state, stop } = runTo("fm", ["fmkey:1"]);
  assert(/^FM 1 key on/.test(stop.text), stop.text);
  const html = soundHtml(state.ym, state.audiorate);
  assert(/A4 443\.04 Hz/.test(html), "FM 1 plays F-number 1038 of block 4 at the AES's clock: " + html.slice(0, 900));
  assertEqual((html.match(/<tr class="ym-ch[ "]/g) || []).length, 4, "four channels");
  assert(html.includes("LFO off") && html.includes("timer B"), "the chip's lines");
});

test("neogeo sound: the samples' addresses, rates and ends", () => {
  const a = runTo("adpcm_a", ["adpcma"]).state.ym;
  const playing = a.adpcma.channels.find((c) => c.playing);
  assert(playing, "one plays");
  const rows = adpcmRows(a);
  assert(rows.includes(`$${playing.start}-$${playing.stop}`) && rows.includes("playing"), "its addresses");
  assert(rows.includes(`data-kind="a"`) && rows.includes(`data-hz="${a.adpcma.hz}"`), "played alone at the chip's rate");
  const b = runTo("adpcm_b", ["adpcmb"]).state.ym;
  assertEqual(Math.round(b.adpcmb.hz / 100), Math.round(0x6666 / 65536 * 55944 / 100), "ADPCM-B's rate");
  assert(/<td>B<\/td>.*playing.*repeats/.test(adpcmRows(b)), "B plays, over and over");
});

test("neogeo sound: the SSG's rows", () => {
  const tone = { period: 284, hz: 440.12, note: "A4", tone: true, noise: false, volume: 10, envelope: false, level: 21 };
  const html = ssgRows({ tones: [tone, { ...tone, volume: 0 }, { ...tone, envelope: true, noise: true }], noise: 5, envelopeperiod: 9, envelopehz: 12.5, shape: 10, envelopelevel: 31 });
  assert(html.includes("SSG A") && html.includes("A4 440.12 Hz") && html.includes("volume 10"), "a tone");
  assert(/<tr class="ssg-tone off"><td>SSG B/.test(html), "silent at volume 0");
  assert(html.includes("tone and noise") && html.includes("\\/\\/") && html.includes("12.50 Hz"), "the envelope");
});

test("neogeo sound: a sample decoded alone is the WAV it was made from", () => {
  for (const [kind, name] of [["a", "tone_a.wav"], ["b", "tone_b.wav"]]) {
    const r = check("neogeo", `    nop\n    .vrom\nhit: .adpcm_${kind} "${name}"\n`, { [name]: bytes(name) });
    const vrom = neoRoms(r.bytes).find((x) => x.name === "V ROM");
    const wav = parseWav(bytes(name)), pcm = wav.samples ?? wav.channels?.[0] ?? wav.data;
    const n = pcm.length, got = decodeSample(kind, r.bytes.subarray(vrom.from, vrom.from + Math.ceil(n / 2))), top = Math.max(...pcm.map(Math.abs)) <= 1 ? 32768 : 1;
    let err = 0, power = 0;
    for (let i = 0; i < n; i++) { err += (got[i * 2] - pcm[i] * top) ** 2; power += (pcm[i] * top) ** 2; }
    assert(power > 0 && err < power / 50, `${name}: error ${Math.sqrt(err / power).toFixed(3)} of the signal`);
  }
});

test("neogeo sound: the log's length and rate, on both models", () => {
  for (const [model, rate] of [["aes", 55944], ["mvs", 55556]]) {
    const { s, state } = runTo("ssg", ["soundcmd"], { model });
    assertEqual(state.audiorate, rate, model);
    s.dbg.seek(0);
    s.dbg.set_breakpoints([]);
    s.dbg.run(216 * 5000);
    const samples = s.dbg.audio(0, 216 * 5000);
    assertEqual(samples.length, 10_000, "a stereo sample every 216 cycles");
    const wav = wavOf(samples, rate), dv = new DataView(wav.buffer);
    assertEqual([wav.length, dv.getUint32(24, true)], [44 + 20_000, rate], "the WAV's length and rate");
  }
});

// ---- the windows, on stubs ----

function fakeRoot(win = {}) {
  const els = new Map();
  const el = () => ({
    innerHTML: "", textContent: "", value: "", checked: false, title: "", dataset: {}, listeners: {}, classList: { add() {}, toggle() {} }, offsetParent: {},
    addEventListener(t, f) { (this.listeners[t] ||= []).push(f); }, fire(t, e) { return Promise.all((this.listeners[t] || []).map((f) => f(e))); }, click() { this.clicked = true; },
  });
  const r = el();
  r.ownerDocument = { defaultView: win };
  const find = (sel) => { if (!els.has(sel)) { const e = el(); e.querySelector = find; els.set(sel, e); } return els.get(sel); };
  r.querySelector = find;
  return r;
}
function mount(panel, session, win) {
  const handlers = {}, toasts = [], rootEl = fakeRoot(win);
  const m = panel.mount(rootEl, { state: {}, signal: new AbortController().signal, session: () => session, app: { toast: (t) => toasts.push(t) },
    on: (ev, fn) => { (handlers[ev] ||= []).push(fn); }, setTitle() {}, open() {} });
  return { m, root: rootEl, toasts, emit: (ev, v) => (handlers[ev] || []).forEach((f) => f(v)) };
}

test("neogeo sound window: draws, and plays a sample of the V ROM on its own", () => {
  const { state } = runTo("adpcm_b", ["adpcmb"]), sets = [], reads = [], played = [];
  class AudioContext {
    constructor(o) { played.push(o.sampleRate); this.currentTime = 0; this.state = "running"; }
    createBuffer(n, len) { played.push(len); return { getChannelData: () => new Float32Array(len) }; }
    createBufferSource() { return { connect() {}, start() {}, stop() {} }; }
    resume() { return Promise.resolve(); }
    close() { this.state = "closed"; return Promise.resolve(); }
  }
  const session = { state, dbg: { memory: (a, n, sp) => { reads.push([a, n, sp]); return new Uint8Array(n); } }, setExtraBreakpoints: (l, o) => sets.push([o, l]) };
  const { root, m } = mount(soundPanel, session, { AudioContext });
  assert(root.querySelector(".snd-body").innerHTML.includes("ADPCM"), "drawn");
  const b = { dataset: { kind: "b", start: "000100", stop: "0001FF", hz: "22222.4" } };
  root.querySelector(".snd-body").fire("pointerdown", { target: { closest: () => b } });
  assertEqual(reads, [[0x100, 0x100, "vrom"]], "its bytes, the last one too");
  assertEqual(played, [22222, 512], "at its rate, two samples a byte");
  m.unmount();
  assertEqual(sets.at(-1), ["neogeo-sound", []], "its breakpoints go with it");
});

test("neogeo system window: a card goes in and out, and a file of the wrong size is refused", async () => {
  const { state } = runTo("ssg", ["soundcmd"], { model: "mvs" }), inputs = [], lists = [];
  const session = { state, dbg: { memory: (a, n) => new Uint8Array(n) }, setExtraBreakpoints() {}, inputShown: (p, s, v) => v,
    setInput: (...a) => inputs.push(a), setInputs: (...a) => lists.push(a) };
  const { root, toasts, emit } = mount(systemPanel, session);
  assert(root.querySelector(".neo-state").textContent.includes("MVS") && root.querySelector(".neo-vars").innerHTML.includes("BIOS_USER_MODE"), "drawn");
  assertEqual([root.querySelector(".card-in").textContent, root.querySelector(".card-state").textContent], ["Insert", "no card in the slot"], "no card");
  root.querySelector(".card-in").fire("click");
  assertEqual(inputs.at(-1).slice(0, 2), [3, 1], "in");
  session.state = { ...state, card: { ...state.card, inserted: true } };
  emit("refresh", { s: session.state });
  assertEqual(root.querySelector(".card-in").textContent, "Remove", "the button turns");
  root.querySelector(".card-in").fire("click");
  assertEqual(inputs.at(-1).slice(0, 2), [3, 0], "out");
  const file = (n) => ({ target: { files: [{ name: "x.mcd", arrayBuffer: async () => new Uint8Array(n).fill(9).buffer }], value: "" } });
  await root.querySelector(".card-file").fire("change", file(100));
  assert(toasts.length === 1 && !lists.length, "refused: " + toasts);
  await root.querySelector(".card-file").fire("change", file(2048));
  assertEqual([lists[0][0].length, lists[0][0][0], lists[0][0].at(-1)], [2049, [0x1000, 9], [3, 1]], "its bytes, then in");
});
