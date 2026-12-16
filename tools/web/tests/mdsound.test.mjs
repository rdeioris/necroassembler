// The Mega Drive's Sound window (web/panels/md-sound.js) and what web/md-view.js decodes for it:
// the YM2612's header, channels, operators and DAC and the PSG from a state fixture, silent ones
// dimmed, the algorithm diagrams; its play buttons and WAV through the shared audio at 53,267 Hz
// on the real WASM running examples/genesis/fm.s; its "break on" menu; and the timeline's Audio
// lane for the Mega Drive, with the Shift+drag selection.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import { MD, ALGORITHMS, algorithmSvg, ymHeader, ymChannelRows, dacRow, psgRows, soundHtml, channelSilent } from "../../../web/md-view.js";
import { createSession } from "../../../web/debugger.js";
import soundPanel from "../../../web/panels/md-sound.js";
import z80Panel, { stepTitle } from "../../../web/panels/md-z80.js";
import timelinePanel from "../../../web/panels/timeline.js";
import { PANELS } from "../../../web/panels/index.js";
import { defaultLayout } from "../../../web/desk/docks.js";
import { drawTimeline, LABEL_W, RULER_H, LANE_H } from "../../../web/timeline-view.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");

// the shape of the Genesis state's `sound` (genesis/sound/mod.rs state_json)
const op = (more = {}) => ({ key: true, phase: "decay", level: 296, tl: 36, mul: 1, dt: 0, ssg: 0, ...more });
const off = (more = {}) => op({ key: false, phase: "off", level: 1023, ...more });
const ch = (more = {}) => ({
  algorithm: 4, feedback: 3, pan: "L+R", ams: 1, fms: 2, fnum: 644, block: 5, note: { name: "C5", hz: 523.44 }, output: -2259,
  operators: [op(), op({ level: 133 }), op({ level: 416 }), op({ level: 0 })], ...more,
});
const timer = (more = {}) => ({ period: 0, load: false, counter: 0, enabled: false, overflowed: false, ...more });
const fixture = () => JSON.parse(JSON.stringify({
  ym: {
    addr: ["2A", "B6"], busy: true,
    timers: { a: timer({ period: 512, load: true, counter: 700, enabled: true }), b: timer({ period: 200, counter: 13, overflowed: true }) },
    lfo: { on: true, rate: 3 }, ch3mode: "special", dac: { on: false, value: 0x90 },
    channels: [
      ch(),
      ch({ algorithm: 0, operators: [op(), op(), op(), off()] }), // its carrier is off: silent
      ch({ pan: "off" }),
      ch({ algorithm: 7, operators: [off(), off(), off(), op({ phase: "release", level: 900 })] }),
      ch({ note: { name: "", hz: 0 }, operators: [off(), off(), off(), off()] }),
      ch({ algorithm: 2, operators: [off(), off(), off(), off()] }),
    ],
  },
  psg: {
    tones: [{ period: 254, hz: 440.4, volume: 0 }, { period: 0, hz: 111860.78, volume: 15 }, { period: 100, hz: 1118.61, volume: 7 }],
    noise: { mode: "white", rate: "tone 2", volume: 15 }, latch: "9F",
  },
}));

const rows = (html, cls) => html.split("<tr").slice(1).filter((r) => new RegExp(`class="${cls}( off)?"`).test(r));

test("md sound: the header has the LFO, the timers with their counters, channel 3's mode, the DAC and busy", () => {
  const [top, a, b] = ymHeader(fixture().ym, 53267);
  assert(ymHeader(fixture().ym)[0].startsWith("LFO on · rate 3 · channel 3"), "no rate given: no Hz");
  assertEqual(top, "LFO on · rate 3 (6.21 Hz) · channel 3 special · DAC off · busy", "the LFO's rate: 53267 / (128 * 67)");
  assertEqual(a, "timer A period 512 · count 700/1024 · counting · flag enabled", "timer A");
  assertEqual(b, "timer B period 200 · count 13/256 · stopped · flag disabled · overflowed", "timer B");
});

test("md sound: six channel rows with the algorithm, feedback, pan, note, Hz, AMS, FMS and four operators", () => {
  const html = ymChannelRows(fixture().ym), chs = rows(html, "ym-ch");
  assertEqual(chs.length, 6, "six channels");
  const c1 = chs[0];
  for (const want of ["ch1", 'data-alg="4"', "FB 3", "L+R", "C5 523.44 Hz", "AMS 1 FMS 2", 'title="block 5, F-number 644"'])
    assert(c1.includes(want), "channel 1 shows " + want);
  assertEqual((c1.match(/class="ym-op/g) || []).length, 4, "four operators");
  assert(/●\s+decay/.test(c1), "an operator's key and phase");
  assert(c1.includes('style="width:23px"'), "operator 1's level bar: (1023 - 296) / 1023 of 32 px");
  assert(c1.includes('style="width:32px"'), "operator 4 at full level");
  assert(/attenuation 296, TL 36, MUL 1, DT 0"/.test(c1), "the operator's registers in its tooltip");
  assert(chs[4].includes("— 0.00 Hz"), "no note");
});

test("md sound: silent channels and operators are dimmed", () => {
  const ym = fixture().ym, chs = rows(ymChannelRows(ym), "ym-ch");
  const dim = chs.map((r) => /^ class="ym-ch off"/.test(r));
  assertEqual(dim, [false, true, true, false, true, true], "carrier off, panned off, a carrier still releasing, all off");
  assert(/class="ym-op off"[^>]*>○ off/.test(chs[1]), "an operator that is off is dimmed");
  assertEqual((chs[0].match(/ym-op off/g) || []).length, 0, "playing operators are not");
  ym.dac.on = true;
  assertEqual(channelSilent(ym.channels[5], 5, true), false, "channel 6 is the DAC's while the DAC is on");
  assertEqual(channelSilent(ym.channels[5], 5, false), true, "and silent without it");
});

test("md sound: the DAC row and the PSG's tones and noise", () => {
  const ym = fixture().ym;
  assert(/^<tr class="ym-dac off"><td>DAC<\/td><td colspan="5">off · value 90 \(16\)/.test(dacRow(ym)), dacRow(ym));
  ym.dac.on = true;
  assert(/^<tr class="ym-dac">.*on, in channel 6's place/.test(dacRow(ym)), "on");
  const psg = rows(psgRows(fixture().psg), "psg-tone"), noise = rows(psgRows(fixture().psg), "psg-noise");
  assertEqual(psg.length, 3, "three tones");
  assert(psg[0].includes("period 254") && psg[0].includes("440.40 Hz") && psg[0].includes('width:40px') && psg[0].includes("> 0 dB"), psg[0]);
  assert(/^ class="psg-tone off"/.test(psg[1]) && psg[1].includes("width:0px") && psg[1].includes(" off<"), "volume 15 is off: dimmed");
  assert(psg[2].includes("width:21px") && psg[2].includes("-14 dB"), "volume 7: 8/15 of the bar, 2 dB a step");
  assertEqual(noise.length, 1, "the noise");
  assert(/^ class="psg-noise off"><td>noise<\/td><td>white<\/td><td>rate of tone 2<\/td>/.test(noise[0]), noise[0]);
  assertEqual(psg.map((r) => r.match(/<td>(tone \d)<\/td>/)[1]), ["tone 0", "tone 1", "tone 2"], "numbered 0-2, as the state and the PSG lane");
  assert(psg.find((r) => r.includes("<td>tone 2</td>")).includes("period 100"), "the noise's \"tone 2\" is the row with the state's tones[2]");
  assert(psg[1].includes("<td>— held high</td>") && !psg[1].includes("111860"), "period 0 makes no tone: held high");
  const one = fixture().psg;
  one.tones[0].period = 1;
  assert(rows(psgRows(one), "psg-tone")[0].includes("— held high"), "period 1 too");
  const z = fixture().psg;
  z.noise = { mode: "periodic", rate: "64", volume: 3 };
  assert(/<tr class="psg-noise"><td>noise<\/td><td>periodic<\/td><td>period 64<\/td>/.test(psgRows(z)), "a fixed rate");
  const all = soundHtml(fixture(), 53267);
  assert(all.includes("(6.21 Hz)"), "the rate reaches the header");
  assert(all.includes("<h3>YM2612</h3>") && all.includes("<h3>PSG</h3>") && all.includes("timer A"), "the whole window");
});

test("md sound: eight algorithm diagrams, carriers filled", () => {
  const carriers = ALGORITHMS.map((a) => a.carriers.length);
  assertEqual(carriers, [1, 1, 1, 1, 2, 3, 3, 4], "the carriers of algorithms 0-7");
  const svgs = [0, 1, 2, 3, 4, 5, 6, 7].map(algorithmSvg);
  assertEqual(new Set(svgs).size, 8, "eight different glyphs");
  svgs.forEach((s, n) => {
    assertEqual((s.match(/<rect/g) || []).length, 4, `algorithm ${n}: four operators`);
    assertEqual((s.match(/class="car"/g) || []).length, carriers[n], `algorithm ${n}: carriers`);
    assertEqual((s.match(/<line/g) || []).length, ALGORITHMS[n].links.length, `algorithm ${n}: modulations`);
  });
  assertEqual((svgs[0].match(/<line/g) || []).length, 3, "algorithm 0 is a chain of four");
});

test("md sound: the menus, the stops it brings forward, the windows", () => {
  assertEqual(MD.breakMenu.map((m) => m.id), ["z80int", "z80bank"], "the Z80 window's");
  assertEqual(MD.soundBreakMenu.map((m) => m.id), ["ymkey", "ymtimer"], "the Sound window's");
  assertEqual(MD.soundBreakMenu[0].args.map(([v]) => v), ["", "1", "2", "3", "4", "5", "6"], "ymkey:N");
  assertEqual(MD.soundBreakMenu[1].args.map(([v]) => v), ["", "A", "B"], "ymtimer:A/B");
  assertEqual(MD.stopWindow({ kind: "breakpoint", text: "YM2612 ch1 key on 1 2 3 4" }), "md-sound", "ymkey");
  assertEqual(MD.stopWindow({ kind: "breakpoint", text: "YM2612 timer A overflowed" }), "md-sound", "ymtimer");
  assertEqual(MD.stopWindow({ kind: "breakpoint", text: "Z80 breakpoint at $0038" }), "md-z80", "still the Z80's");
  assertEqual(PANELS["md-sound"].modes, ["md"], "for the Mega Drive");
  assert(Object.values(defaultLayout("md").areas).some((a) => a.tabs.some((t) => t.kind === "md-sound")), "in the default layout");
});

// ---- the window, on stubs ----

function fakeRoot(win = {}) {
  const els = new Map();
  const el = () => ({
    innerHTML: "", textContent: "", value: "", checked: false, title: "", dataset: {}, listeners: {},
    classList: { add() {}, toggle() {} }, offsetParent: {},
    addEventListener(t, f) { (this.listeners[t] ||= []).push(f); },
    fire(t, e) { for (const f of this.listeners[t] || []) f(e); },
  });
  const r = el();
  r.ownerDocument = { defaultView: win };
  // every element finds the same stubs: enough for a window whose ids and data attributes are unique
  const find = (sel) => { if (!els.has(sel)) { const e = el(); e.querySelector = find; els.set(sel, e); } return els.get(sel); };
  r.querySelector = find;
  return r;
}

function mount(panel, session, state = {}, win = {}) {
  const handlers = {};
  const ctx = {
    state, signal: new AbortController().signal, session: () => session, app: { toast: (t) => toasts.push(t) },
    on: (ev, fn) => { (handlers[ev] ||= []).push(fn); }, setTitle() {}, open() {},
  };
  const toasts = [];
  const rootEl = fakeRoot(win);
  const m = panel.mount(rootEl, ctx);
  return { m, root: rootEl, toasts, emit: (ev, v) => (handlers[ev] || []).forEach((f) => f(v)) };
}

function fakeSession() {
  const sets = [];
  return {
    sets, last: () => sets[sets.length - 1],
    state: { cycle: 1, sound: fixture(), audiofull: false },
    setExtraBreakpoints: (list, owner) => sets.push([owner, list]),
  };
}

test("md sound window: draws the chips from the state, and not while hidden", () => {
  const s = fakeSession();
  const { root, emit, m } = mount(soundPanel, s);
  const body = root.querySelector("#dbgsndbody");
  assert(body.innerHTML.includes("C5 523.44 Hz") && body.innerHTML.includes("period 254"), "drawn");
  root.offsetParent = null;
  const next = fixture();
  next.ym.channels[0].note = { name: "A4", hz: 440 };
  emit("refresh", { s: { ...s.state, sound: next } });
  assert(!body.innerHTML.includes("A4 440.00 Hz"), "hidden: not drawn");
  root.offsetParent = {};
  s.state = { ...s.state, sound: next };
  m.resized();
  assert(body.innerHTML.includes("A4 440.00 Hz"), "drawn when shown again");
});

test("md sound window: break on ymkey and ymtimer as the window md-sound, kept in the layout", () => {
  const s = fakeSession();
  const { root, m } = mount(soundPanel, s, { breaks: { ymtimer: "B", z80int: "" } });
  assertEqual(s.last(), ["md-sound", ["ymtimer:B"]], "the layout's, the Z80's left out");
  const menu = root.querySelector("#dbgsndbreak");
  menu.fire("change", { target: { dataset: { arg: "ymkey" }, value: "6" } });
  menu.fire("change", { target: { dataset: { break: "ymkey" }, checked: true } });
  assertEqual(s.last(), ["md-sound", ["ymkey:6", "ymtimer:B"]], "in the menu's order");
  assertEqual(m.state(), { breaks: { ymtimer: "B", ymkey: "6" } }, "kept");
  m.unmount();
  assertEqual(s.last(), ["md-sound", []], "closing the window takes them away");
});

test("md z80 window: Step Z80 says when the Z80 can't run; not drawn while hidden", () => {
  assert(/held in reset/.test(stepTitle({ reset: true })), "reset");
  assert(/68000 holds the Z80's bus/.test(stepTitle({ granted: true })), "the bus");
  assertEqual(stepTitle({}), "Run until the Z80's next instruction retires", "running");
  const Z = { pc: "0000", instr: null, reset: true, granted: false, wait: null, bank: "000000", flags: "", im: "0" };
  let dasms = 0;
  const s = { state: { z80: Z }, dbg: { z80_dasm: (a, n) => { dasms++; return JSON.stringify(Array.from({ length: n }, (_, k) => ({ pc: (a + k).toString(16).padStart(4, "0"), bytes: "00", text: "NOP" }))); } }, setExtraBreakpoints() {} };
  const { root, emit, m } = mount(z80Panel, s);
  assert(/held in reset/.test(root.querySelector("#dbgz80step").title), "the button says so");
  assertEqual(m.state().breaks, {}, "no YM2612 breakpoints in the Z80 window");
  root.offsetParent = null;
  const before = dasms;
  emit("refresh", { s: { z80: { ...Z, reset: false } }, prev: null });
  assertEqual(dasms, before, "hidden: no disassembly");
  root.offsetParent = {};
  m.resized();
  assert(dasms > before, "drawn when shown");
  assertEqual(root.querySelector("#dbgz80step").title, "Run until the Z80's next instruction retires", "with the latest state");
});

// ---- the real machine: examples/genesis/fm.s ----

/** An audio context whose clock is set by hand. */
function fakeAudio(sampleRate) {
  const a = { currentTime: 10, state: "running", closed: 0, source: null, sampleRate, rates: [] };
  Object.assign(a, {
    resume: () => Promise.resolve(),
    close() { a.state = "closed"; a.closed++; return Promise.resolve(); },
    createBuffer: (ch, n, rate) => { a.rates.push(rate); return { n, data: [new Float32Array(n), new Float32Array(n)], getChannelData(k) { return this.data[k]; } }; },
    createBufferSource: () => (a.source = { connect() {}, start() {}, stop() { a.source.onended?.(); } }),
    destination: {},
  });
  return a;
}

/** A window with a fake AudioContext and what saving a file needs; `saved` gets each file. */
function fakeWindow() {
  const win = { contexts: [], saved: [] };
  win.AudioContext = function ({ sampleRate }) { const a = fakeAudio(sampleRate); win.contexts.push(a); return a; };
  win.Blob = function (parts) { this.bytes = parts[0]; };
  win.URL = { createObjectURL: (b) => { win.saved.push({ blob: b }); return "blob:" + win.saved.length; }, revokeObjectURL() {} };
  win.setTimeout = () => {};
  win.document = { createElement: () => ({ click() { win.saved[win.saved.length - 1].name = this.download; } }) };
  return win;
}

function fm(frames = 3) {
  const r = check("genesis", readFileSync(join(root, "examples/genesis/fm.s"), "utf8"));
  const queue = [], events = [];
  const s = createSession({ Debugger: necro.Debugger, target: "genesis", exe: r.bytes, listing: r.listing, desc: MD,
    emit: (ev, arg) => events.push([ev, arg]), frame: (f) => queue.push(f) });
  s.restart();
  s.run();
  for (let n = 0; queue.length && n < frames; n++) queue.shift()();
  s.stop();
  while (queue.length) queue.shift()();
  return { s, events };
}

test("md sound window: ▶ plays the selection through the shared audio at 53,267 Hz, looped, and ■ stops it", () => {
  const { s } = fm();
  const win = fakeWindow(), { root } = mount(soundPanel, s, {}, win);
  assert(root.querySelector("#dbgsndbody").innerHTML.includes("<h3>YM2612</h3>"), "drawn from the machine's state");
  s.selection = [144 * 100, 144 * 1100];
  root.querySelector("#dbgsndloop").checked = true;
  root.querySelector("#dbgsndplay").fire("click", {});
  const ctx = win.contexts[0];
  assert(ctx, "playing");
  assertEqual([ctx.sampleRate, ctx.rates[0], ctx.source.buffer.n, ctx.source.loop], [53267, 53267, 1000, true], "the rate, a sample every 144 cycles, looping");
  assert(s.playback, "the timeline's playhead follows it");
  ctx.currentTime = 10 + 1500 / 53267;
  assertEqual(s.playback.cycle(), 144 * 100 + 500 * 144, "looped round");
  root.querySelector("#dbgsndstop").fire("click", {});
  assertEqual([s.playback, ctx.closed], [null, 1], "■");
  root.querySelector("#dbgsndloop").checked = false;
  s.seek(144 * 50);
  root.querySelector("#dbgsndplaycur").fire("click", {});
  const c2 = win.contexts[1];
  assertEqual([c2.sampleRate, c2.source.loop], [53267, false], "▶| from the cursor, once");
  assertEqual(s.playback.from, 144 * 50, "from the cursor");
  s.close();
});

test("md sound window: WAV saves the selection at 53,267 Hz, with sound in it", () => {
  const { s } = fm();
  const win = fakeWindow(), { root } = mount(soundPanel, s, {}, win);
  s.selection = [0, s.state.frontier];
  root.querySelector("#dbgsndwav").fire("click", {});
  assertEqual(win.saved.length, 1, "one file");
  const { blob, name } = win.saved[0], dv = new DataView(blob.bytes.buffer);
  assertEqual(name, `md-0-${s.state.frontier}.wav`, "named by its cycles");
  assertEqual([dv.getUint32(24, true), dv.getUint16(22, true)], [53267, 2], "53,267 Hz stereo");
  const n = (blob.bytes.length - 44) / 4;
  assertEqual(n, Math.floor(s.state.frontier / 144), "a sample every 144 cycles");
  let loud = 0;
  for (let i = 0; i < n * 2; i++) loud = Math.max(loud, Math.abs(dv.getInt16(44 + i * 2, true)));
  assert(loud > 1000, "the tune is in it: peak " + loud);
  s.close();
});

/** A 2D context that records the fills. */
function fakeContext() {
  const g = { fills: [], fillStyle: "", font: "", textBaseline: "" };
  for (const k of ["fillText", "save", "restore", "beginPath", "rect", "clip", "setTransform", "strokeRect"]) g[k] = () => {};
  g.fillRect = (x, y, w, h) => g.fills.push({ x, y, w, h, style: g.fillStyle });
  return g;
}

test("md timeline: the Audio lane draws the YM2612's and the PSG's waveform", () => {
  const { s } = fm();
  assert(s.lanes.includes("Audio"), "the Mega Drive has an Audio lane");
  const cols = 400, peaks = s.dbg.audio_peaks(0, s.state.frontier, cols);
  assertEqual(peaks.length, cols * 4, "min and max of left and right per pixel");
  assert(peaks.some((v) => Math.abs(v) > 1000), "sound in it");
  const g = fakeContext(), H = RULER_H + s.lanes.length * LANE_H + LANE_H;
  drawTimeline(g, LABEL_W + cols, H, { view: [0, s.state.frontier], lanes: s.lanes, state: s.state, events: { too_wide: false, runs: [], points: [] }, peaks });
  const y = RULER_H + s.lanes.indexOf("Audio") * LANE_H;
  const wave = g.fills.filter((f) => (f.style === "#7dff4fcc" || f.style === "#f2c14ecc") && f.y >= y && f.y + f.h <= y + 2 * LANE_H + 1);
  assert(wave.length > cols / 2, "the waveform across the lane: " + wave.length);
  s.close();
});

test("md timeline: Shift+drag on the lanes selects what the Sound window plays", () => {
  const { s } = fm();
  const g = fakeContext();
  const listeners = {};
  const canvas = {
    clientWidth: LABEL_W + 400, clientHeight: 300, width: 0, height: 0, style: {}, title: "",
    getContext: () => g, getBoundingClientRect: () => ({ left: 0, top: 0 }), setPointerCapture() {},
    addEventListener: (t, f) => { (listeners[t] ||= []).push(f); },
  };
  const win = { devicePixelRatio: 1, requestAnimationFrame: () => 1, cancelAnimationFrame() {} };
  const rootEl = { classList: { add() {} }, innerHTML: "", ownerDocument: { defaultView: win }, querySelector: () => canvas };
  const handlers = {};
  timelinePanel.mount(rootEl, { session: () => s, on: (ev, fn) => { (handlers[ev] ||= []).push(fn); }, state: {}, signal: new AbortController().signal });
  s.view = [0, s.state.frontier];
  const fire = (t, e) => listeners[t].forEach((f) => f({ button: 0, pointerId: 1, preventDefault() {}, clientY: RULER_H + 5, ...e }));
  const at = (px) => Math.round(((px - LABEL_W) / 400) * s.state.frontier);
  assert(s.pad.key("KeyZ", true), "A held"); // then Shift+drag: the drag lets go of the pad
  fire("pointerdown", { clientX: LABEL_W + 100, shiftKey: true });
  assert(s.dragging, "dragging: keys don't reach the machine");
  assertEqual(s.pad.held(), 0, "the pad let go");
  fire("pointermove", { clientX: LABEL_W + 300, shiftKey: true });
  fire("pointerup", { clientX: LABEL_W + 300, shiftKey: true });
  assert(!s.dragging, "the drag over");
  assertEqual(s.selection, [at(LABEL_W + 100), at(LABEL_W + 300)], "selected");
  assert(g.fills.some((f) => f.style === "#6fc3ff26"), "shaded");
  assertEqual(s.audioRange("view"), s.selection, "what ▶ plays");
  s.close();
});
