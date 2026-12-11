// The cycle-level debugger of the playground: a debugging session of one program (createSession),
// with no DOM, and the helpers its windows (web/panels/) share. It asks the WASM Debugger
// (crates/necro-wasm/src/debugger.rs) for everything and keeps no copy of the machine. The page
// (web/app.js) starts and stops it, puts its controls in the menu bar and passes it the keys; each
// window follows it through the page's bus. What a machine adds is its description (PSX in
// web/psx-view.js, MD in web/md-view.js).
//
// While it runs, the pad (port 1's on the PlayStation and the Mega Drive, the Amiga's joystick in
// port 2) follows the keys (web/pad.js), the on-screen pad and any gamepad, and the Amiga's mouse
// follows the pointer's moves, summed into one input a run chunk; each change is recorded at the
// cycle it reaches the machine, so going back and running again replays it.

import { padInput, heldNames, bit } from "./pad.js";

export { EVENTS_MAX, colourOf } from "./timeline-view.js";

/** Machine cycles per animation frame while running: about 15 ms of PlayStation time (33.87 MHz),
 * 65 ms of Mega Drive time (the 68000's 7.67 MHz). */
export const RUN_CHUNK = 500_000;

export const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");
/** Text made safe to put in HTML, attributes in double quotes included. */
export const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/** line -> first address of code on it, for one source file of assemble()'s listing. */
export function lineAddresses(listing, file = "main.s") {
  const m = new Map();
  for (const e of listing || []) if (e.file === file && e.length > 0 && !m.has(e.line)) m.set(e.line, e.address >>> 0);
  return m;
}

/** The cycle range [a, b] zoomed by `factor` around cycle `at`, within [0, max]. */
export function zoom([a, b], at, factor, max) {
  const w = Math.max(16, Math.round((b - a) * factor));
  let na = Math.round(at - (at - a) * (w / (b - a)));
  na = Math.max(0, Math.min(na, Math.max(0, max - w)));
  return [na, na + w];
}

/** Hex dump lines: address, bytes, ASCII. */
export function dumpLines(base, bytes) {
  const out = [];
  for (let i = 0; i < bytes.length; i += 16) {
    const row = Array.from(bytes.subarray(i, i + 16));
    const hex = row.map((b) => b.toString(16).padStart(2, "0")).join(" ");
    const text = row.map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : ".")).join("");
    out.push(`${hex8(base + i)}  ${hex}  ${text}`);
  }
  return out;
}

/** Where a search starts: where the last one stopped short, when it is the same search from
 * the same cursor (the user asked again to go on), otherwise at the cursor. */
export function searchStart(last, search) {
  const same = last && ["kind", "query", "forward", "cursor"].every((k) => last[k] === search[k]);
  return same ? last.resume : search.cursor;
}

/** What to say when a search stopped after its budget; `resume` is Debugger.resume(). */
export function stoppedText(forward, resume) {
  return forward
    ? `not found up to cycle ${resume} — search again to continue`
    : `not found back to cycle ${resume - 1} — search again to continue`;
}

/**
 * A debugging session of one program: the WASM Debugger, the user's breakpoints, running in
 * chunks of RUN_CHUNK cycles a frame, stepping (the steps asked for before a frame are applied
 * together, with one refresh, so a held key can't pile redraws up), search, the timeline's view,
 * the pad and the mouse, the audio, the timeline's selection and the sound playing. No DOM: what changes is
 * announced with emit(event, value):
 *   "refresh"     { s, prev, light }  the machine's state after anything moved it (light while running)
 *   "message"     { text, cls }       the status line; "" clears it
 *   "stop"        stop                a run stopped on a breakpoint or an error
 *   "running"     boolean
 *   "breakpoints" [[line, address]]
 *   "selection"   [from, to] or null  the timeline's selection, what ▶ plays
 *   "playback"    { from, to, cycle() } or null  the sound playing, cycle() its playhead
 * `desc` is the machine's description (PSX in psx-view.js, MD in md-view.js); `frame(fn)` calls fn
 * on the next animation frame; `gamepads()` lists the connected gamepads.
 */
export function createSession({ Debugger, target, exe, listing, desc, emit, frame, gamepads = () => [], options = {} }) {
  // the listing at the addresses the CPU sees (an Amiga program's hunks are where the ROM put them)
  const runtime = Debugger.listing(target, exe, listing);
  const lineAddr = lineAddresses(runtime);
  const padPort = desc.padPort ?? 0;
  const breakpoints = new Map(); // line -> address
  const lanes = Debugger.lanes(target);
  const pad = padInput(target);
  const queued = [];
  let dbg = null, running = false, prev = null, tempLine = null, lastSearch = null, padAt = null;
  let extra = [], view = [0, 20_000], opts = options, lastHeld = 0, framePending = false;
  // the timeline's selection [from, to] (cycles) or null, and the sound playing ({ from, to,
  // cycle() } from the SPU window, cycle() the playhead or null once it ended) or null
  let selection = null, playback = null;
  // which run a frame's tick belongs to: run, stop, a restart and close each start a new one, so
  // a tick of a run that ended (run, stop and run again before a frame) does nothing
  let generation = 0;
  let note = { text: "", cls: "" };
  // the mouse (desc.mousePort): the moves not sent yet and the buttons, the buttons last sent, and
  // paused, what was set at the cursor ({ cycle, dx, dy, buttons }) until the cursor moves
  let mouseSum = { dx: 0, dy: 0, buttons: 0 }, mouseSent = 0, mouseAt = null;

  function message(text, cls = "") {
    note = { text, cls };
    emit("message", note);
  }

  // what the user asks of the machine: if it fails, the status line says so, as a run's tick does
  const guarded = (fn) => (...args) => {
    try { return fn(...args); } catch (e) { message(String(e), "error"); }
  };

  function applyBreakpoints() {
    if (!dbg) return;
    const list = [...desc.alwaysBreak, ...extra, ...[...breakpoints.values()].map((a) => "pc:" + hex8(a))];
    if (tempLine !== null && lineAddr.has(tempLine)) list.push("pc:" + hex8(lineAddr.get(tempLine)));
    dbg.set_breakpoints(list);
  }

  function refresh({ light = false } = {}) {
    if (!dbg) return;
    const s = JSON.parse(dbg.state());
    if (!light && (s.cycle < view[0] || s.cycle > view[1])) {
      const w = view[1] - view[0], a = Math.max(0, s.cycle - Math.round(w * 0.8));
      view = [a, a + w];
    }
    const p = prev;
    prev = s;
    emit("refresh", { s, prev: p, light });
  }

  function start() {
    running = false;
    generation++;
    tempLine = null;
    queued.length = 0;
    lastSearch = null;
    padAt = null;
    clearMouse();
    dbg?.free();
    dbg = null;
    prev = null; // a load that fails leaves nothing of the program before
    view = [0, 20_000];
    setSelection(null);
    setPlayback(null);
    emit("running", false);
    dbg = Debugger.load(target, exe, runtime, desc.options(opts));
    applyBreakpoints();
    message(desc.startMessage(opts));
    refresh();
  }

  function restart(newOptions = opts) {
    opts = newOptions;
    try { start(); } catch (e) { message(String(e), "error"); }
  }

  function step(f) {
    if (running || !dbg) return;
    queued.push(f);
    if (framePending) return;
    framePending = true;
    frame(() => {
      framePending = false;
      if (!dbg || running) return void (queued.length = 0);
      const fs = queued.splice(0);
      try {
        for (const g of fs) g(dbg);
      } catch (e) {
        message(String(e), "error");
      }
      try { refresh(); } catch (e) { message(String(e), "error"); }
    });
  }

  // While running, port 1's buttons follow the keys, the on-screen pad and any gamepad: a change
  // in what they hold is sent, so a run from an earlier cycle replays what was recorded until
  // something is pressed or let go.
  function sendPad() {
    const held = pad.held(gamepads());
    if (held === lastHeld) return;
    lastHeld = held;
    dbg.input(padPort, held);
  }

  const clamp = (v) => Math.max(-127, Math.min(127, v));
  const mouseValue = (dx, dy, buttons) => (dx & 0xFF) | (dy & 0xFF) << 8 | buttons << 16;

  function clearMouse() {
    mouseSum = { dx: 0, dy: 0, buttons: 0 };
    mouseSent = 0;
    mouseAt = null;
  }

  // While running, the mouse's moves since the last chunk go in as one input before the next (the
  // timeline keeps one input per cycle and port): each delta at most 127 either way, the rest left
  // for the chunk after. Nothing goes in when nothing moved and the buttons are as they were.
  function sendMouse() {
    const { dx, dy, buttons } = mouseSum;
    if (dx === 0 && dy === 0 && buttons === mouseSent) return;
    const sx = clamp(dx), sy = clamp(dy);
    mouseSum = { dx: dx - sx, dy: dy - sy, buttons };
    mouseSent = buttons;
    dbg.input(desc.mousePort, mouseValue(sx, sy, buttons));
  }

  /** The mouse: a move and the buttons (bit 0 left, bit 1 right). Running, summed and sent before
   * the next run chunk; paused, summed at the cursor and set there, replacing what was. */
  function mouse(dx, dy, buttons) {
    if (desc.mousePort === undefined || !dbg) return;
    if (running) {
      mouseSum = { dx: mouseSum.dx + dx, dy: mouseSum.dy + dy, buttons };
      return;
    }
    const c = dbg.cycle();
    const at = mouseAt?.cycle === c ? mouseAt : { cycle: c, dx: 0, dy: 0, buttons };
    mouseAt = { cycle: c, dx: clamp(at.dx + dx), dy: clamp(at.dy + dy), buttons };
    dbg.input(desc.mousePort, mouseValue(mouseAt.dx, mouseAt.dy, buttons));
    message(`Mouse at cycle ${c.toLocaleString()}: moved ${mouseAt.dx},${mouseAt.dy}${buttons & 1 ? " · left" : ""}${buttons & 2 ? " · right" : ""}. What was recorded after it is gone.`);
    refresh();
  }

  function run() {
    if (running || !dbg) return;
    lastHeld = pad.held(gamepads());
    // the mouse's buttons where the run starts (set at the cursor, or as the machine holds them),
    // so a run sends them only when they change
    if (mouseAt && mouseAt.cycle === prev?.cycle) mouseSent = mouseAt.buttons;
    else if (prev?.input) mouseSent = (prev.input.left ? 1 : 0) | (prev.input.right ? 2 : 0);
    mouseSum = { dx: 0, dy: 0, buttons: mouseSent };
    mouseAt = null; // a later pause sums afresh, even back at this cycle
    running = true;
    const mine = ++generation;
    emit("running", true);
    message("");
    const tick = () => {
      if (mine !== generation || !running || !dbg) return;
      try {
        sendPad();
        if (desc.mousePort !== undefined) sendMouse();
        const r = JSON.parse(dbg.run(RUN_CHUNK));
        if (r.stop) {
          stop();
          message((r.stop.kind === "error" ? "Stopped: " : "Breakpoint: ") + r.stop.text, r.stop.kind === "error" ? "error" : "");
          emit("stop", r.stop);
          refresh();
          return;
        }
        refresh({ light: true });
      } catch (e) {
        // the machine failed: the run stops instead of being left running with no frame to come
        stop();
        message(String(e), "error");
        return;
      }
      frame(tick);
    };
    frame(tick);
  }

  function stop() {
    pad.release();
    if (!running) return;
    running = false;
    generation++;
    emit("running", false);
    if (tempLine !== null) {
      tempLine = null;
      applyBreakpoints();
    }
  }

  function toggleRun() {
    if (running) {
      stop();
      refresh();
    } else run();
  }

  function runToLine(line) {
    if (running || !dbg) return;
    tempLine = line;
    applyBreakpoints();
    run();
  }

  const sorted = () => [...breakpoints].sort((p, q) => p[0] - q[0]);

  function toggleBreakpoint(line) {
    let l = line;
    while (!lineAddr.has(l) && l < line + 20) l++; // the next line with code
    if (!lineAddr.has(l)) return;
    if (breakpoints.has(l)) breakpoints.delete(l);
    else breakpoints.set(l, lineAddr.get(l));
    applyBreakpoints();
    emit("breakpoints", sorted());
  }

  function setExtraBreakpoints(list) {
    extra = list;
    applyBreakpoints();
  }

  function find(kind, query, forward) {
    if (running || !dbg) return;
    const search = { kind, query, forward, cursor: dbg.cycle() };
    const c = dbg.find(kind, query, searchStart(lastSearch, search), forward);
    lastSearch = null;
    if (c === undefined || c === null) {
      const resume = dbg.resume();
      if (resume === undefined || resume === null) return message("no match");
      lastSearch = { ...search, resume };
      return message(stoppedText(forward, resume));
    }
    dbg.seek(c);
    message("");
    refresh();
  }

  function seek(c) {
    if (!dbg || running) return;
    mouseAt = null;
    if (c !== dbg.cycle()) dbg.seek(c);
    refresh();
  }

  // Paused, a click on the on-screen pad toggles that button from the cursor on, and what was
  // recorded after the cursor is gone. The machine only takes it on its next cycle, so until the
  // cursor moves, what is shown is what was set here.
  function togglePad(name) {
    if (!dbg) return;
    const c = dbg.cycle();
    const held = (padAt?.cycle === c ? padAt.held : JSON.parse(dbg.state()).pad) ^ bit(name, target);
    dbg.input(padPort, held);
    padAt = { cycle: c, held };
    message(`${desc.padTitle ?? "Pad 1"} from cycle ${c.toLocaleString()} on: ${heldNames(held, target)} held. What was recorded after it is gone.`);
    refresh();
  }

  /** The cycles to play: "view" is the selection, or the visible range without one; "cursor"
   * from the cursor to the furthest cycle reached. Null with nothing recorded there. */
  function audioRange(which) {
    if (!dbg || !prev) return null;
    const [a, b] = which === "view" ? selection ?? view : [prev.cycle, prev.frontier];
    const to = Math.min(b, prev.frontier);
    return to > a ? [a, to] : null;
  }

  function audio(which) {
    const r = audioRange(which);
    return r ? dbg.audio(r[0], r[1]) : null;
  }

  function setSelection(v) {
    selection = v && v[1] > v[0] ? v : null;
    emit("selection", selection);
  }

  function setPlayback(v) {
    if (v === playback) return;
    playback?.p?.stop();
    playback = v;
    emit("playback", playback);
  }

  function close() {
    running = false;
    generation++;
    queued.length = 0;
    tempLine = null;
    pad.release();
    clearMouse();
    dbg?.free();
    dbg = null;
    setPlayback(null);
    emit("running", false);
  }

  return {
    target, desc, lanes, pad,
    get dbg() { return dbg; },
    get state() { return prev; },
    get running() { return running; },
    get note() { return note; },
    get view() { return view; },
    set view(v) { view = v; },
    get selection() { return selection; },
    set selection(v) { setSelection(v); },
    get playback() { return playback; },
    set playback(v) { setPlayback(v); },
    get breakpoints() { return sorted(); },
    get options() { return opts; },
    /** The mouse's sum not sent yet, for tests: { dx, dy, buttons }. */
    get mousePending() { return { ...mouseSum }; },
    restart, run, stop, toggleRun, runToLine, toggleBreakpoint, setExtraBreakpoints,
    find: guarded(find), seek: guarded(seek), togglePad: guarded(togglePad), mouse: guarded(mouse), audio, audioRange, refresh, close,
    padShown: (s) => (padAt?.cycle === s.cycle ? padAt.held : s.pad),
    stepInstr: (n) => step((d) => d.step_instr(n)),
    stepCycle: (n) => step((d) => d.step_cycle(n)),
  };
}
