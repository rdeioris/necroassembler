// The Machine panel's webview script: the playground's views, one tab each (the PlayStation's GPU
// and SPU, the Mega Drive's and the Master System's VDP, Z80 and Sound windows, the NES's PPU and
// APU, the 2600's TIA and audio, the Apple II's video, speaker and keyboard, the C64's VIC-II, SID,
// CIAs and keyboard), the pads (with the 2600's console switches) and the timeline, drawn from the
// snapshots the extension sends. It keeps no machine of its own: it says what it wants on every
// refresh ("want"), and asks the extension to seek, press the pads' buttons, flip a switch, type
// keys, set a view's breakpoints and play the audio. See protocol.mjs for the messages.
//
// The sound plays at the rate of the description's `audio` entry, or the state's `audiorate` when
// the machine gives one (audioOf), through web/audio.js.
//
// The build copies this file, protocol.mjs (as protocol.js), the views from web/ (md-view.js,
// nes-view.js and the others) and the playground's windows from web/panels/ (into
// lib/views/panels/) into the extension's lib/views/, the page's <base href>.

import { mountGpuView } from "./gpu-view.js";
import { mountSpuView } from "./spu-view.js";
import { playSamples, playheadAt, audioOf } from "./audio.js";
import { html as gpuHtml } from "./panels/psx-gpu.js";
import { html as spuHtml } from "./panels/psx-spu.js";
import mdVdp from "./panels/md-vdp.js";
import mdZ80, { z80Window } from "./panels/z80.js";
import mdSound from "./panels/md-sound.js";
import nesPpu from "./panels/nes-ppu.js";
import nesApu from "./panels/nes-apu.js";
import a26Tia from "./panels/a26-tia.js";
import a26Audio from "./panels/a26-audio.js";
import apple2Video from "./panels/apple2-video.js";
import apple2Speaker from "./panels/apple2-speaker.js";
import keyboard from "./panels/keyboard.js";
import c64Vic from "./panels/c64-vic.js";
import c64Sid from "./panels/c64-sid.js";
import c64Cia from "./panels/c64-cia.js";
import { NES } from "./nes-view.js";
import { A26 } from "./a26-view.js";
import { APPLE2 } from "./apple2-view.js";
import { C64 } from "./c64-view.js";
import smsVdp from "./panels/sms-vdp.js";
import smsSound from "./panels/sms-sound.js";
import { SMS } from "./sms-view.js";
import neogeoLspc from "./panels/neogeo-lspc.js";
import neogeoSound from "./panels/neogeo-sound.js";
import neogeoSystem from "./panels/neogeo-system.js";
import { NEOGEO } from "./neogeo-view.js";
import { PADS, padHtml, drawPad, padInput, heldNames, bit, portsOf, heldOf } from "./pad.js";
import { LANE_H, LABEL_W, RULER_H, laneH, drawTimeline, cycleAt } from "./timeline-view.js";
import { wantFor, zoomView, followCursor, memoryProxy, fetched, viewSession, mountWebPanel, padMessage, FixedRanges, ALWAYS_SHOWN } from "./protocol.js";

/** The playground's windows a view shows (each in the page's section of the same id); their tabs
 *  are named as the playground's windows are (their `title`), the others' by the view's own name,
 *  upper-cased. */
const WEB_PANELS = {
  vdp: mdVdp, z80: mdZ80, sound: mdSound,
  ppu: nesPpu, apu: nesApu,
  tia: a26Tia, audio: a26Audio,
  video: apple2Video, speaker: apple2Speaker, keyboard,
  vic: c64Vic, sid: c64Sid, cia: c64Cia,
};
/** The playground's own descriptions of the machines (web/debugger.js's `desc`), for what the VM's
 *  leaves to the views: where port 1's pad is in a state (padOf), the console switches
 *  (switchesOf), the inputs a typed key makes (keyOf) and the Keyboard window's lines. */
const MACHINES = { nes: NES, atari2600: A26, apple2: APPLE2, c64: C64, neogeo: NEOGEO };
/** A target's own windows where they differ from the others' of the same view: the Master
 *  System's VDP, Z80 and Sound, the Neo Geo's Video, Z80, Sound and System. */
const TARGET_PANELS = {
  sms: { vdp: smsVdp, z80: z80Window({ ...SMS.z80View, breakMenu: SMS.breakMenu }), sound: smsSound },
  neogeo: {
    lspc: neogeoLspc, z80: z80Window({ ...NEOGEO.z80View, breakMenu: NEOGEO.breakMenu }), sound: neogeoSound, system: neogeoSystem,
  },
};
/** The playground's windows `t`'s views show. */
const panelsOf = (t) => ({ ...WEB_PANELS, ...(TARGET_PANELS[t] ?? {}) });
/** web/pad.js's table for the machine in a state, where the target's own won't do (the Game
 *  Gear's pad, on the target sms; the MVS's, with the cabinet's coins). */
const PAD_KIND = { sms: SMS.padKind, neogeo: NEOGEO.padKind };

const vscode = acquireVsCodeApi();
const $ = (id) => document.getElementById(id);
// the GPU and SPU tabs' markup is the playground's windows' (web/panels/)
$("gpu").innerHTML = gpuHtml;
$("dbgspu").innerHTML = spuHtml;
const canvas = $("timeline"), tip = $("tip");

let description = null, lanes = [], tab = null, target = "psx", machine = null, padKind = "psx";
let snap = null, prevState = null, running = false, ended = false;
let view = [0, 20_000], hits = [], drag = null, playing = null, audioCtx = null, note = "";
// the timeline's selection [from, to] (what ▶ plays), and the range asked to play (its playhead)
let selection = null, asked = null, headFrame = 0;
let gpuView = null, spuView = null, mounted = null;
// the audio log of the sound asked for (`{ cycles, rate }`): the rate it plays at, its playhead
let played = null;
// the playground's windows mounted (by view), and the session they see: the panel's snapshots
let webPanels = {}, playLoop = false;
// the parts of the ROMs the windows read: one not here yet is asked for with the next "want"
let fixed = new FixedRanges();
const webSession = viewSession({
  snapshot: () => snap,
  description: () => description,
  audio: () => runAudio(),
  running: () => running,
  post: (m) => post(m),
  play: (which, loop) => play(which, loop),
  stop: () => stopPlaying(),
  playing: () => !!(playing || audioCtx),
  desc: () => machine,
  fixed: () => fixed,
  note: (text) => {
    note = text;
    draw();
  },
});
/** Port 1's buttons in a state: its `pad`, or where the machine's description says they are. */
/** Pad 1's (or pad 2's) buttons in a state: where the description says they are, or its `pad`. */
const padOf = (s, which = 1) => (which === 1 && machine?.padOf ? machine.padOf(s) : heldOf(s.pad, padKind, which));

const post = (m) => { if (!ended) vscode.postMessage(m); };
/** The run's audio log, `{ cycles, rate }`, or null: the description's, at the state's rate. */
const runAudio = () => audioOf(description?.audio, snap?.state);
const has = (v) => !!description?.views?.includes(v);
const eventsWidth = () => Math.max(1, Math.round(canvas.clientWidth - LABEL_W));

// what to fetch, at most once a frame's time however fast the wheel or a drag moves the view
let wantTimer = null;
function want() {
  if (!description || wantTimer) return;
  wantTimer = setTimeout(() => {
    wantTimer = null;
    post(wantFor({ description, lanes, tab, view, width: eventsWidth(), ranges: fixed.take() }));
  }, 16);
}

function init(msg) {
  gpuView?.clear();
  for (const p of Object.values(webPanels)) p.unmount();
  webPanels = {};
  webSession.reset();
  mounted?.abort();
  mounted = new AbortController();
  const signal = mounted.signal;
  description = msg.description;
  target = msg.target || description?.machine || "psx";
  fixed = new FixedRanges(description?.fixed, want);
  machine = MACHINES[target] ?? null;
  padKind = target;
  pad = padInput(padKind);
  lanes = msg.lanes || [];
  snap = null;
  prevState = null;
  running = false;
  ended = false;
  note = "";
  padAt = null;
  switchesAt = null;
  selection = null;
  stopPlaying();
  scrubTo = scrubSent = null;
  clearTimeout(scrubTimer);
  document.body.classList.remove("ended");
  // a tab for each view with a section of the same id in the page; a view without one gets none
  const tabs = (description.views || []).filter((v) => !ALWAYS_SHOWN.includes(v) && $(v));
  const windows = panelsOf(target);
  $("tabs").replaceChildren(...tabs.map((v) => {
    const b = document.createElement("button");
    b.textContent = windows[v]?.title ?? v.toUpperCase();
    b.dataset.tab = v;
    b.addEventListener("click", () => select(v), { signal });
    return b;
  }));
  if (!tabs.includes(tab)) tab = tabs[0] ?? null;
  gpuView = has("gpu") ? mountGpuView($, signal) : null;
  spuView = has("spu") ? mountSpuView($, signal, { onBreakpoints() {}, onPlay: (which) => play(which), onStop: stopPlaying, onMemory() {} }) : null;
  $("dbggpumode").addEventListener("change", draw, { signal });
  for (const v of tabs) if (windows[v]) webPanels[v] = mountWebPanel(windows[v], $(v), { session: webSession, signal, toast });
  buildPad();
  $("timelinebox").hidden = !has("timeline");
  showTab();
  status();
  want();
}

/** The pads for `padKind`: pad 1 and, for a machine with one, pad 2. */
function buildPad() {
  const on = has("pad"), two = on && !!PADS[padKind]?.pad2;
  $("dbgpad").innerHTML = on ? padHtml(padKind) : "";
  $("dbgpad").previousElementSibling.hidden = !on;
  $("dbgpad2").innerHTML = two ? padHtml(padKind, 2) : "";
  $("dbgpad2").previousElementSibling.hidden = !two;
  // the console switches (the 2600's), under the pads
  const sw = PADS[padKind]?.switches;
  switches = on && sw && machine?.switchesOf ? sw : null;
  $("dbgswitches").innerHTML = switches ? switches.list.map(([l, b, momentary]) => `<button type="button" data-switch="${b}" data-momentary="${momentary ? 1 : ""}"`
    + ` title="${l}: ${momentary ? "pressed while held (running) or flipped (paused)" : "flipped by a click"}">${l}</button>`).join("") : "";
  $("dbgswitches").hidden = $("dbgswitches").previousElementSibling.hidden = !switches;
}

/** A window's message, on the status line. */
function toast(text) {
  note = text;
  status();
}

function select(v) {
  tab = v;
  showTab();
  draw();
  want();
}

function showTab() {
  for (const b of $("tabs").children) b.classList.toggle("on", b.dataset.tab === tab);
  for (const b of $("tabs").children) $(b.dataset.tab).hidden = b.dataset.tab !== tab;
}

function status() {
  const lines = [];
  if (snap) {
    const s = snap.state, keys = description.status || { cycle: "cycle" };
    lines.push(Object.entries(keys).map(([name, key]) => `${name} ${Number(s[key]).toLocaleString()}`).join(" · ") +
      (ended ? " · session ended" : running ? " · running" : ""));
  } else if (ended) lines.push("session ended");
  if (note) lines.push(note);
  $("status").textContent = lines.join("\n");
}

function onSnapshot(msg) {
  const was = running, before = snap?.state.cycle;
  // the state before the cursor last moved: the windows light what changed since
  if (msg.snapshot.state.cycle !== before) prevState = snap?.state ?? null;
  snap = msg.snapshot;
  fixed.add(snap.ranges);
  running = !!msg.running;
  // the machine loaded may want another pad than its target's (the Game Gear's)
  const kind = PAD_KIND[target]?.(snap.state) ?? target;
  if (kind !== padKind) {
    padKind = kind;
    pad = padInput(padKind);
    buildPad();
  }
  if (running !== was) for (const p of Object.values(webPanels)) p.emit("running", running);
  if (running && !was) [lastHeld, lastHeld2] = [pad.held(gamepads()), pad.held2(gamepads())];
  if (!running && was) releaseKeys();
  let v = view;
  if (running) {
    // running, the view keeps its width and moves so the cursor stays inside (at most once a
    // snapshot), unless the user is dragging it
    const [a, b] = view, c = snap.state.cycle, w = b - a;
    if (!drag?.moved && (c < a || c > b)) {
      const na = Math.max(0, Math.round(c > b ? c - w * 0.9 : c));
      v = [na, na + w];
    }
  } else if (was || snap.state.cycle !== before) {
    // paused, the view follows the cursor only when it moved (a step, a seek) or a run just stopped:
    // the reply to a pan or a zoom keeps the view it asked for
    v = followCursor(view, snap.state.cycle);
  }
  if (v !== view) {
    view = v;
    want();
  }
  // the snapshot after a seek: the next of a scrub may go
  if (scrubSent !== null && snap.state.cycle !== scrubSent.from) {
    scrubSent = null;
    clearTimeout(scrubTimer);
  }
  pumpScrub();
  draw();
}

function draw() {
  if (!snap) return;
  const s = snap.state, dbg = memoryProxy(snap, fixed);
  // a view draws once the snapshot carries the memories the description gives it
  const ready = (v) => !!description.memories?.[v] && fetched(snap, description, v);
  status();
  if (tab === "gpu" && gpuView && s.gpu && ready("gpu")) gpuView.draw(s, dbg);
  if (tab === "spu" && spuView && s.spu && ready("spu")) spuView.draw(s, dbg);
  if (webPanels[tab] && fetched(snap, description, tab)) webPanels[tab].emit("refresh", { s, prev: prevState, light: false });
  if (has("pad")) {
    const at = padAt?.cycle === s.cycle ? padAt : null;
    drawPad($("dbgpad"), at ? at.held : padOf(s, 1), padKind);
    if (PADS[padKind]?.pad2) drawPad($("dbgpad2"), at ? at.held2 : padOf(s, 2), padKind);
  }
  if (switches) for (const b of $("dbgswitches").querySelectorAll("button")) b.classList.toggle("held", (switchesShown(s) & +b.dataset.switch) !== 0);
  drawTl();
}

// The timeline at `view`. The snapshot's events may cover an older view while the next is on its
// way: they are drawn where their cycles fall, and the audio's peaks (one per pixel of the view
// they were made for) only when the view is theirs.
function drawTl() {
  if (!snap?.timeline || !has("timeline")) return;
  const dpr = window.devicePixelRatio || 1;
  // every lane, however tall: the strip (160 px) scrolls through them
  const W = canvas.clientWidth, H = RULER_H + lanes.reduce((h, l) => h + laneH(l), 0);
  canvas.style.height = H + "px";
  canvas.width = W * dpr;
  canvas.height = H * dpr;
  const g = canvas.getContext("2d");
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  const tl = snap.timeline;
  const peaks = tl.from === view[0] && tl.to === view[1] ? tl.peaks : null;
  const playhead = playing && played ? playheadAt(asked, playing.position(), played) : null;
  // the widest range of events the machine replays, where its description says (the 6502 machines')
  const eventsMax = description?.eventsMax ? { eventsMax: description.eventsMax } : {};
  hits = drawTimeline(g, W, H, { view, lanes, state: snap.state, events: tl.events, peaks, selection, playhead, ...eventsMax });
}

function stopPlaying() {
  playing?.stop();
  playing = null;
  audioCtx?.close().catch(() => {});
  audioCtx = null;
  cancelAnimationFrame(headFrame);
}

// the playhead moves on every frame while the sound plays
function followPlayhead() {
  cancelAnimationFrame(headFrame);
  const tick = () => {
    drawTl();
    if (playing?.position() != null) headFrame = requestAnimationFrame(tick);
  };
  headFrame = requestAnimationFrame(tick);
}

/** Asks for the sound of `which` ("view": the selection or the visible range; "cursor": from the
 *  cursor on), to play once or `loop`ing; false when there is nothing recorded there. */
function play(which, loop = spuView?.loop() ?? false) {
  stopPlaying();
  if (!snap || !runAudio()) return false;
  const s = snap.state;
  const [a, b] = which === "view" ? selection ?? view : [s.cycle, s.frontier];
  if (Math.min(b, s.frontier) <= a) return false;
  asked = [a, Math.min(b, s.frontier)];
  playLoop = loop;
  // the samples come back later, outside this click: open the output now, while it is a user
  // gesture, or the webview's autoplay policy keeps it silent
  played = runAudio();
  audioCtx = new AudioContext({ sampleRate: played.rate });
  post({ type: "play", from: a, to: Math.min(b, s.frontier) });
  return true;
}

function end() {
  ended = true;
  running = false;
  pad.release();
  drag = null;
  tip.hidden = true;
  document.body.classList.add("ended");
  status();
}

window.addEventListener("message", (e) => {
  const msg = e.data;
  if (msg.type === "init") init(msg);
  else if (ended) return;
  else if (msg.type === "snapshot") onSnapshot(msg);
  else if (msg.type === "audio") {
    playing?.stop();
    const ctx = audioCtx;
    audioCtx = null;
    if (ctx && msg.samples.length) {
      playing = playSamples(msg.samples, played.rate, ctx, { loop: playLoop, onended: () => drawTl() });
      followPlayhead();
    }
  } else if (msg.type === "ended") end();
});
// the listener is in place: the extension can send "init"
vscode.postMessage({ type: "ready" });

// The pads. While running, their buttons follow the keys, the on-screen pads and any gamepad: a
// change in what they hold is sent (padMessage: every input port the machine reads them on). Paused,
// a click on an on-screen pad toggles that button from the cursor on, and what was recorded after
// the cursor is gone. A machine with a second pad (the Master System) has it on its own keys and
// the second gamepad.
let pad = padInput();
// the webview's permissions policy may deny the Gamepad API
const gamepads = () => {
  try {
    return navigator.getGamepads ? [...navigator.getGamepads()].filter(Boolean) : [];
  } catch {
    return [];
  }
};
let lastHeld = 0, lastHeld2 = 0;
const buttons = (held, held2) => padMessage({ PADS, portsOf }, padKind, held, held2);
function sendPad() {
  if (!running || ended || !has("pad")) return;
  const gps = gamepads(), held = pad.held(gps), held2 = pad.held2(gps);
  if (held === lastHeld && held2 === lastHeld2) return;
  lastHeld = held;
  lastHeld2 = held2;
  post(buttons(held, held2));
}
const poll = () => {
  sendPad();
  requestAnimationFrame(poll);
};
requestAnimationFrame(poll);

// The buttons set at the cursor (both pads'): the machine only takes them on its next cycle.
let padAt = null;
function togglePad(name, which = 1) {
  const s = snap.state, c = s.cycle;
  const now = padAt?.cycle === c ? { ...padAt } : { cycle: c, held: padOf(s, 1), held2: padOf(s, 2) };
  if (which === 2) now.held2 ^= bit(name, padKind);
  else now.held ^= bit(name, padKind);
  post(buttons(now.held, now.held2));
  padAt = now;
  note = `Pad ${which} from cycle ${c.toLocaleString()} on: ${heldNames(which === 2 ? now.held2 : now.held, padKind)} held. What was recorded after it is gone.`;
  draw();
}

for (const [id, which] of [["dbgpad", 1], ["dbgpad2", 2]]) {
  $(id).addEventListener("pointerdown", (e) => {
    const b = e.target.closest("button[data-button]");
    if (!b || !snap || ended) return;
    e.preventDefault();
    if (!running) return togglePad(b.dataset.button, which);
    b.setPointerCapture(e.pointerId);
    pad.mouse(b.dataset.button, true, which);
    sendPad();
  });
  const padUp = (e) => {
    const b = e.target.closest?.("button[data-button]");
    if (b) pad.mouse(b.dataset.button, false, which);
    sendPad();
  };
  $(id).addEventListener("pointerup", padUp);
  $(id).addEventListener("pointercancel", padUp);
}
// While it runs, the keys press port 1's pad; on a machine with a keyboard (its description's
// keyOf), those typed into an element of the class `dbg-keys` (the Keyboard window's box, the
// picture) go to it instead, one input a frame (the engine's typeKeys). Not while the timeline is
// dragged, and Shift not while the pointer is over it: Shift+drag selects there (Shift is the
// NES's Select). A key let go goes where its press went (the keyboard or the pad), wherever the
// focus is now; the typed keys still down are let go when the run stops or the panel loses the
// focus, their releases queued for the next run, so none stays held (web/app.js and
// web/debugger.js do the same).
const keyWent = new Map(); // KeyboardEvent.code -> "pad", or the inputs that let a typed key go
let overTimeline = false;
const typingTo = (e) => !!e.target.closest?.(".dbg-keys");
const live = () => running && !ended;
/** Whether the running machine uses Ctrl with this key, so Ctrl+key isn't VS Code's: the pad maps
 *  a Control key (the C64's fire) and this key is the pad's too, or the key is typed to a keyboard
 *  that takes it (the Apple II's Ctrl+A-Z). On the other machines Ctrl+C, Ctrl+Z... stay VS
 *  Code's (web/debugger.js's takesCtrl). */
const usesCtrl = () => has("pad") && (pad.has("ControlLeft") || pad.has("ControlRight"));
const takesCtrl = (e) => live()
  && ((usesCtrl() && (keyWent.has(e.code) || pad.has(e.code))) || (typingTo(e) && !!machine?.keyOf?.(e, true)));
document.addEventListener("keydown", (e) => {
  // VS Code's own shortcuts; a modifier pressed on its own may be a machine's key
  const modifier = /^(Control|Alt|Meta)/.test(e.code);
  if ((e.altKey || e.metaKey) && !modifier) return;
  if (e.ctrlKey && !modifier && !takesCtrl(e)) return;
  if (e.target.closest?.("input, select, textarea, [contenteditable]")) return;
  if (drag || !live()) return;
  const went = keyWent.get(e.code);
  if (went === "pad") return void e.preventDefault();
  if (went) { // the key repeating
    e.preventDefault();
    const list = machine.keyOf(e, true) ?? [];
    if (list.length) post({ type: "keys", list });
    return;
  }
  if (overTimeline && /^Shift/.test(e.code)) return;
  const list = typingTo(e) ? machine?.keyOf?.(e, true) : null;
  if (list) {
    e.preventDefault();
    keyWent.set(e.code, machine.keyOf(e, false) ?? []);
    if (list.length) post({ type: "keys", list });
  } else if (has("pad") && pad.key(e.code, true)) {
    keyWent.set(e.code, "pad");
    e.preventDefault();
    sendPad();
  }
});
document.addEventListener("keyup", (e) => {
  const went = keyWent.get(e.code);
  if (!went) return;
  keyWent.delete(e.code);
  e.preventDefault();
  if (went !== "pad") {
    if (went.length) post({ type: "keys", list: went });
  } else if (pad.key(e.code, false)) sendPad();
});
/** Lets go of every key down: the pad's at once, the typed ones' releases queued for the next
 *  frame of a run. */
function releaseKeys() {
  pad.release();
  sendPad();
  const list = [...keyWent.values()].filter((w) => w !== "pad").flat();
  keyWent.clear();
  if (list.length && !ended) post({ type: "keys", list });
}
window.addEventListener("blur", releaseKeys);

// The console switches: a click flips one from the cursor on; RESET and SELECT, held while
// running, are pressed only as long as the click. Paused, what was set shows until the cursor moves.
let switches = null, switchesAt = null;
const switchesShown = (s) => (switchesAt?.cycle === s.cycle ? switchesAt.value : machine.switchesOf(s));
const switchNames = (v) => switches.list.filter(([, b]) => v & b).map(([l]) => l).join(", ") || "none";
function setSwitches(value) {
  post({ type: "input", port: switches.port, value });
  if (running) return;
  const c = snap.state.cycle;
  switchesAt = { cycle: c, value };
  note = `From cycle ${c.toLocaleString()} on: switches ${switchNames(value)} on. What was recorded after it is gone.`;
  draw();
}
$("dbgswitches").addEventListener("pointerdown", (e) => {
  const b = e.target.closest("button[data-switch]");
  if (!b || !snap || ended || !switches) return;
  e.preventDefault();
  const sw = +b.dataset.switch, value = switchesShown(snap.state) ^ sw;
  setSwitches(value);
  if (running && b.dataset.momentary) {
    b.setPointerCapture(e.pointerId);
    b.addEventListener("pointerup", () => setSwitches(value & ~sw), { once: true });
  }
});

// The timeline: the wheel zooms around the pointer, dragging the lanes scrolls the view, dragging
// the ruler scrubs (paused: one seek a frame at most), a click seeks; Shift+drag on the lanes selects
// the sound ▶ plays and Shift+click drops it; hovering a run or a point tells what it is.
const at = (clientX) => cycleAt(clientX - canvas.getBoundingClientRect().left, view, canvas.clientWidth);
const onRuler = (e) => e.clientY - canvas.getBoundingClientRect().top < RULER_H;
/** The cycle under clientX, within what was recorded. */
const recorded = (clientX) => Math.max(0, Math.min(Math.round(at(clientX)), snap.state.frontier));
const viewMoved = () => {
  drawTl();
  want();
};

canvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  if (!snap || ended) return;
  view = zoomView(view, at(e.clientX), e.deltaY > 0 ? 1.25 : 0.8, Math.max(snap.state.frontier, view[1]));
  viewMoved();
}, { passive: false });

// Each seek is a stop VS Code answers with a stack, scopes and variables requests, so a scrub sends
// the next one only after the snapshot that followed the previous (or a second, should none come);
// the latest position is always sent, also once the drag has ended.
let scrubTo = null, scrubSent = null, scrubTimer = null;
function pumpScrub() {
  if (scrubTo === null || scrubSent !== null || !snap || ended) return;
  const cycle = scrubTo;
  scrubTo = null;
  if (cycle === snap.state.cycle) return;
  scrubSent = { from: snap.state.cycle };
  scrubTimer = setTimeout(() => {
    scrubSent = null;
    pumpScrub();
  }, 1000);
  post({ type: "seek", cycle });
}
let scrubFrame = false;
function scrub(clientX) {
  const c = Math.round(at(clientX));
  scrubTo = Math.max(0, Math.max(view[0], Math.min(c, view[1], snap.state.frontier)));
  if (scrubFrame) return;
  scrubFrame = true;
  requestAnimationFrame(() => {
    scrubFrame = false;
    pumpScrub();
  });
}

canvas.addEventListener("mousedown", (e) => {
  if (!snap || ended) return;
  const ruler = onRuler(e) && !running;
  const select = e.shiftKey && !ruler ? recorded(e.clientX) : null;
  drag = { x: e.clientX, view: [...view], moved: false, ruler, select };
  tip.hidden = true;
  if (ruler) {
    e.preventDefault();
    scrub(e.clientX);
  }
});
window.addEventListener("mousemove", (e) => {
  if (drag?.ruler) {
    drag.moved = true;
    scrub(e.clientX);
  } else if (drag && drag.select !== null) {
    if (Math.abs(e.clientX - drag.x) > 3) drag.moved = true;
    if (!drag.moved) return;
    const c = recorded(e.clientX);
    selection = [Math.min(drag.select, c), Math.max(drag.select, c)];
    drawTl();
  } else if (drag) {
    const dx = e.clientX - drag.x;
    if (Math.abs(dx) > 3) drag.moved = true;
    if (!drag.moved) return;
    const per = (drag.view[1] - drag.view[0]) / (canvas.clientWidth - LABEL_W);
    const a = Math.max(0, Math.round(drag.view[0] - dx * per));
    view = [a, a + drag.view[1] - drag.view[0]];
    viewMoved();
  } else if (e.target === canvas && !ended) {
    const r = canvas.getBoundingClientRect();
    const px = e.clientX - r.left, py = e.clientY - r.top;
    const h = hits.find((t) => px >= t.x0 && px <= t.x1 && py >= t.y && py < t.y + LANE_H);
    const text = h ? h.text : onRuler(e) && !running ? "Drag to scrub through time" : "";
    canvas.title = text ? "" : "Shift+drag to select the sound to play";
    canvas.style.cursor = onRuler(e) && !running ? "ew-resize" : "";
    tip.hidden = !text;
    if (text) {
      tip.textContent = text;
      tip.style.left = Math.min(e.clientX + 12, window.innerWidth - tip.offsetWidth - 4) + "px";
      tip.style.top = Math.max(0, e.clientY - tip.offsetHeight - 8) + "px";
    }
  }
});
canvas.addEventListener("mouseenter", () => { overTimeline = true; });
canvas.addEventListener("mouseleave", () => {
  tip.hidden = true;
  overTimeline = false;
});
window.addEventListener("mouseup", (e) => {
  if (snap && !ended && drag && drag.select !== null) {
    if (!drag.moved) {
      selection = null;
      drawTl();
    } else if (selection && selection[1] <= selection[0]) selection = null;
  } else if (snap && !ended && drag && !drag.ruler && !drag.moved && e.target === canvas) {
    const c = Math.round(at(e.clientX));
    if (c >= 0 && c <= snap.state.frontier) post({ type: "seek", cycle: c });
  }
  drag = null;
});
window.addEventListener("resize", () => {
  if (!description) return;
  webPanels[tab]?.resized();
  drawTl();
  want();
});
