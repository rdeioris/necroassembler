// The cycle-level debugger of the playground: a debugging session of one program (createSession),
// with no DOM, and the helpers its windows (web/panels/) share. It asks the WASM Debugger
// (crates/necro-wasm/src/debugger.rs) for everything and keeps no copy of the machine. The page
// (web/app.js) starts and stops it, puts its controls in the menu bar and passes it the keys; each
// window follows it through the page's bus. What a machine adds is its description (PSX in
// web/psx-view.js, MD in web/md-view.js).
//
// While it runs, port 1's pad (the Amiga's joystick, in port 2) follows the keys (web/pad.js), the
// on-screen pad and any gamepad (and a second pad its own keys and the second gamepad, on a machine
// with one), and the Amiga's mouse follows the pointer's moves, summed into one input a run chunk;
// each change is recorded at the cycle it reaches the machine, so going back and running again
// replays it.

import { padInput, heldNames, bit, portsOf, heldOf } from "./pad.js";
import { rangeOf, playRange, audioOf } from "./audio.js";
import { EVENTS_MAX } from "./timeline-view.js";

export { EVENTS_MAX, colourOf } from "./timeline-view.js";

/** Machine cycles per animation frame while running: about 15 ms of PlayStation time (33.87 MHz),
 * 65 ms of Mega Drive time (the 68000's 7.67 MHz). A description's `runChunk` replaces it. */
export const RUN_CHUNK = 500_000;

export const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");
export const hex6 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(6, "0");
/** Text made safe to put in HTML, attributes in double quotes included. */
export const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/** line -> first address of code on it, for one source file of assemble()'s listing. */
export function lineAddresses(listing, file = "main.s") {
  const m = new Map();
  for (const e of listing || []) if (e.file === file && e.length > 0 && !m.has(e.line)) m.set(e.line, e.address >>> 0);
  return m;
}

/** line -> the VM breakpoint on the first code on it, for one source file of assemble()'s listing:
 * `pc:` and its address, or, when the machine's description says `"lineBreak": "rom"` (banked
 * code: one address, different code per bank), `rom:` and its offset in the output, in at least
 * 6 hex digits (a 16 MiB cartridge's) — but for code assembled to run at or above the
 * description's `lineBreakRomBelow` (the Master System's RAM, $C000), which is `pc:` again.
 * `desc` is the description, or just its `lineBreak`. */
export function lineBreakpoints(listing, desc, file = "main.s") {
  const m = new Map();
  for (const e of listing || []) {
    if (e.file !== file || !(e.length > 0) || m.has(e.line)) continue;
    m.set(e.line, lineBreakOf(e, desc));
  }
  return m;
}

/** A listing entry's (`{ address, offset }`) line breakpoint, as `lineBreakpoints` says. */
export function lineBreakOf({ address, offset }, desc) {
  const d = desc && typeof desc === "object" ? desc : { lineBreak: desc };
  const rom = d.lineBreak === "rom" && !(d.lineBreakRomBelow !== undefined && address >>> 0 >= d.lineBreakRomBelow);
  return rom ? "rom:" + hex6(offset) : "pc:" + hex8(address);
}

/** Whether a line of assembly is data, or something for the assembler, and not an instruction. */
const isData = (text) => /^\s*(?:[\w.$@]+:+\s*)?(?:\.\w|(?:d[cs]|dcb)\.|incbin\b)/i.test(text);

/** For a program generated from another source (`.srcline`): line of `file` -> where each separate run
 * of its code starts, as the listing's entries. `asm` is the generated source, the listing's main.s;
 * a line that gave only data has no code. */
export function originRuns(listing, file, asm) {
  const text = asm.split("\n"), m = new Map();
  let last = null; // the entry before, when it is code of `file`
  for (const e of listing || []) {
    if (!(e.length > 0)) continue;
    const code = e.originFile === file && !isData(text[e.line - 1] ?? "");
    const goesOn = code && last?.originLine === e.originLine && last.section === e.section && last.address + last.length === e.address;
    if (code && !goesOn) m.set(e.originLine, [...(m.get(e.originLine) ?? []), e]);
    last = code ? e : null;
  }
  return m;
}

/** The origin `{ file, line }` of line `line` of the generated main.s in a state, or null. */
export function originAt(s, line) {
  const o = s?.origins?.find((x) => x.file === "main.s" && x.line === line);
  return o ? { file: o.originFile, line: o.originLine } : null;
}

/** The tints of main.s ([[line, class]], `desc.sourceLines`) moved to the lines of `file` they come
 * from; of several on one line the strongest (the last by name, dbg-s4) stays. */
export function originLines(s, bars, file) {
  const m = new Map();
  for (const [line, cls] of bars) {
    const o = originAt(s, line);
    if (o?.file === file && !(m.get(o.line) >= cls)) m.set(o.line, cls);
  }
  return [...m];
}

/** The cycle range [a, b] zoomed by `factor` around cycle `at`, within [0, max]. */
export function zoom([a, b], at, factor, max) {
  const w = Math.max(16, Math.round((b - a) * factor));
  let na = Math.round(at - (at - a) * (w / (b - a)));
  na = Math.max(0, Math.min(na, Math.max(0, max - w)));
  return [na, na + w];
}

/** `v` in hex with `digits` digits at least (8: 32-bit addresses; the 6502 machines' 4), more
 *  when it needs them. */
export const hexAddress = (v, digits = 8) => hex8(v).slice(-Math.max(digits, (v >>> 0).toString(16).length));

/** Hex dump lines: address (`digits` hex digits, as hexAddress), bytes, ASCII. */
export function dumpLines(base, bytes, digits = 8) {
  const out = [];
  for (let i = 0; i < bytes.length; i += 16) {
    const row = Array.from(bytes.subarray(i, i + 16));
    const hex = row.map((b) => b.toString(16).padStart(2, "0")).join(" ");
    const text = row.map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : ".")).join("");
    out.push(`${hexAddress(base + i, digits)}  ${hex}  ${text}`);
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

/** The VM's description of `target` (`Debugger.describe`), or {} for a target without one. */
export function described(Debugger, target) {
  try {
    return JSON.parse(Debugger.describe(target)) ?? {};
  } catch {
    return {};
  }
}

/** The widest view the timeline draws for `target`: its description's `eventsMax` (the Rust
 *  side's EVENTS_MAX), EVENTS_MAX without one. */
export function describedEventsMax(Debugger, target) {
  return described(Debugger, target).eventsMax ?? EVENTS_MAX;
}

/** The `audio` entry of the VM's description of `target` (`{ cycles, rate }`), or null. */
export function describedAudio(Debugger, target) {
  return described(Debugger, target).audio ?? null;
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
 * The audio is played as the VM's description of the machine says (`Debugger.describe`'s
 * `audio`: cycles per sample and rate), at the state's `audiorate` when it has one, through
 * web/audio.js.
 * `desc` is the machine's description (PSX in psx-view.js, MD in md-view.js, SMS in sms-view.js,
 * NES in nes-view.js; `desc.padOf(s)`, when it has one, reads port 1's buttons from a state whose
 * `pad` isn't them; `desc.padKind(state)`, when it has one, names web/pad.js's table for the
 * machine loaded, the Game Gear's or the Master System's; `desc.runChunk`, when it has one, is the
 * cycles a frame while running, RUN_CHUNK otherwise; `desc.keyOf(e, down)`, on a machine with a
 * keyboard, the inputs a key event types, which typeKeys sends);
 * `source`, for a program generated from another source (Ghoul), is `{ file, asm }`: the file the
 * user sees, whose lines the breakpoints, "to caret" and the step by line go by, and the generated
 * assembly, which is the listing's main.s;
 * `frame(fn)` calls fn on the next animation frame; `gamepads()` lists the connected gamepads.
 */
export function createSession({ Debugger, target, exe, listing, desc, emit, frame, gamepads = () => [], options = {}, source = null }) {
  // the listing at the addresses the CPU sees (an Amiga program's hunks are where the ROM put them)
  const runtime = Debugger.listing(target, exe, listing);
  const runs = source && originRuns(runtime, source.file, source.asm);
  const lineAddr = runs ? new Map([...runs].map(([l, r]) => [l, r[0].address >>> 0])) : lineAddresses(runtime);
  // a line's breakpoints: `pc:` its address, or `rom:` its offset for banked code (`lineBreak`); one
  // for each run of the code a line of a generated program's source gave
  const machine = described(Debugger, target);
  const lineBreak = runs
    ? new Map([...runs].map(([l, r]) => [l, r.map((e) => lineBreakOf(e, machine))]))
    : new Map([...lineBreakpoints(runtime, machine)].map(([l, b]) => [l, [b]]));
  const breakpoints = new Map(); // line -> address
  const lanes = Debugger.lanes(target);
  /** `{ cycles, rate }`: the description's audio log, cycles per stereo sample and rate; null
   *  without one (or the view's own `desc.audio`, for a machine the VM doesn't describe yet: the
   *  Amiga). The run's (`sampling`) takes the state's `audiorate` over this rate. */
  const descAudio = describedAudio(Debugger, target) ?? desc.audio ?? null;
  const sampling = () => audioOf(descAudio, prev);
  const eventsMax = describedEventsMax(Debugger, target);
  let pad = padInput(target);
  // pad 1's (or pad 2's) buttons in a state: where the description says they are, or its `pad`
  const padOf = (s, which = 1) => (which === 1 && desc.padOf ? desc.padOf(s) : heldOf(s.pad, pad.kind, which));
  const runChunk = desc.runChunk ?? RUN_CHUNK;
  // what setInput sent paused, by port: { cycle, value }, shown until the cursor moves
  const inputAt = new Map();
  // the typed keys' inputs ([port, value]) waiting for their frame: one a frame, so each reaches
  // the machine on a cycle of its own (an input replaces those after it on its port and cycle).
  // Stopping keeps them: a key let go then reaches the machine when it runs again.
  const typed = [];
  // the keys down while running, by KeyboardEvent.code: "pad", or (a key typed to the machine's
  // keyboard) the inputs that let it go. A key goes back up where it went down.
  const keysDown = new Map();
  const queued = [];
  let dbg = null, running = false, prev = null, tempLine = null, lastSearch = null, padAt = null;
  // what was last sent to each input port while running
  let lastSent = new Map();
  // the breakpoints windows add (the SPU's boxes, the Z80's lines...), by window
  const extra = new Map();
  let view = [0, 20_000], opts = options, framePending = false;
  // the timeline's selection [from, to] (cycles) or null, and the sound playing ({ from, to,
  // cycle() } from play(), cycle() the playhead or null once it ended) or null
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
    const list = [...desc.alwaysBreak, ...[...extra.values()].flat(), ...[...breakpoints.keys()].flatMap((l) => lineBreak.get(l))];
    if (tempLine !== null && lineBreak.has(tempLine)) list.push(...lineBreak.get(tempLine));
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
    inputAt.clear();
    typed.length = 0;
    keysDown.clear();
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
    const kind = desc.padKind?.(prev) ?? target;
    if (kind !== pad.kind) pad = padInput(kind);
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

  // What the pads hold, as the machine's input ports take it: [[port, value]].
  const padPorts = () => {
    const gps = gamepads();
    return portsOf(pad.held(gps), pad.held2(gps), pad.kind);
  };

  // While running, port 1's buttons follow the keys, the on-screen pad and any gamepad: a change
  // in what they hold is sent, so a run from an earlier cycle replays what was recorded until
  // something is pressed or let go.
  function sendPad() {
    for (const [port, v] of padPorts()) {
      if (lastSent.get(port) === v) continue;
      lastSent.set(port, v);
      dbg.input(port, v);
    }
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

  /** The line of the generated assembly the machine is at: where an instruction has just finished, as
   *  after a step or a breakpoint, that one's (the 68000 is already in the next by then). */
  const asmLine = (s) => (s.cpu?.retired?.file === "main.s" ? s.cpu.retired.line : desc.focusLine(s));
  /** The tints of the generated assembly: that line's the strongest. */
  const asmLines = (s) => {
    const at = asmLine(s);
    const others = desc.sourceLines(s).filter(([l]) => l !== at).map(([l, cls]) => [l, cls === "dbg-s4" ? "dbg-s1" : cls]);
    return at === undefined ? others : [...others, [at, "dbg-s4"]];
  };
  /** The source position the machine is at, `{ file, line }`, for a generated program: null in code
   *  that comes from no line. */
  const originNow = (s = prev) => (source && s ? originAt(s, asmLine(s)) : null);

  /** A step by line of a generated program's source: runs until an instruction of another line
   * finishes. A line that waits runs until it is over, or until the user stops it. */
  function stepLine() {
    if (!source) return;
    const from = originNow() ?? { file: "", line: 0 };
    run((cycles) => dbg.step_line(from.file, from.line, cycles));
  }

  /** Runs in chunks, `advance(cycles)` running one (`Debugger.run`), until it stops or is `done`. */
  function run(advance = (cycles) => dbg.run(cycles)) {
    if (running || !dbg) return;
    lastSent = new Map(padPorts());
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
        sendPad();
        if (desc.mousePort !== undefined) sendMouse();
        if (typed.length) dbg.input(...typed.shift());
        const r = JSON.parse(advance(runChunk));
        if (r.stop) {
          stop();
          message((r.stop.kind === "error" ? "Stopped: " : "Breakpoint: ") + r.stop.text, r.stop.kind === "error" ? "error" : "");
          emit("stop", r.stop);
          refresh();
          return;
        }
        if (r.done) {
          stop();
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
    releaseKeys();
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

  /** The breakpoints a window adds (`owner` names it), replacing those it added before and
   * leaving other windows' alone: an empty list takes its own away. */
  function setExtraBreakpoints(list, owner = "") {
    if (list.length) extra.set(owner, list);
    else extra.delete(owner);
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
  // cursor moves, what is shown is what was set here. `which` is 2 for a second pad's button.
  function togglePad(name, which = 1) {
    if (!dbg) return;
    const c = dbg.cycle(), kind = pad.kind;
    const was = padAt?.cycle === c ? padAt : (() => {
      const s = JSON.parse(dbg.state());
      return { held: padOf(s, 1), held2: padOf(s, 2) };
    })();
    const now = { cycle: c, held: was.held, held2: was.held2 };
    if (which === 2) now.held2 ^= bit(name, kind);
    else now.held ^= bit(name, kind);
    for (const [port, v] of portsOf(now.held, now.held2, kind)) dbg.input(port, v);
    padAt = now;
    const held = which === 2 ? now.held2 : now.held;
    const title = which === 1 && desc.padTitle ? desc.padTitle : `Pad ${which}`;
    message(`${title} from cycle ${c.toLocaleString()} on: ${heldNames(held, kind)} held. What was recorded after it is gone.`);
    refresh();
  }

  /** Types keys while the machine runs: `list` is the inputs ([port, value]) a key event makes
   * (`desc.keyOf`), sent one a frame from the next. False (and nothing sent) when not running. */
  function typeKeys(list) {
    if (!running || !dbg) return false;
    typed.push(...list);
    return true;
  }

  /** A key pressed (`e` a KeyboardEvent; `typing`, the focus is where the machine's keyboard takes
   * keys: web/app.js): while running, a typed key's inputs (`desc.keyOf`) when typing and the
   * machine has one, else the pad's button. True when the machine took it. Shift doesn't press the
   * pad while the pointer is over the timeline (Shift+drag selects there). */
  function keyDown(e, typing) {
    if (!running || !dbg) return false;
    const was = keysDown.get(e.code);
    if (was === "pad") return true;
    if (was) { // the key repeating
      typed.push(...(desc.keyOf(e, true) ?? []));
      return true;
    }
    if (api.timelineHover && /^Shift/.test(e.code)) return false;
    const inputs = typing ? desc.keyOf?.(e, true) : null;
    if (inputs) {
      keysDown.set(e.code, desc.keyOf(e, false) ?? []);
      typed.push(...inputs);
      return true;
    }
    if (!pad.key(e.code, true)) return false;
    keysDown.set(e.code, "pad");
    return true;
  }

  /** Whether the running machine uses Ctrl with this key, so Ctrl+key isn't the browser's
   * shortcut: the pad maps a Control key (the C64's fire) and this key is the pad's too, or the
   * key is typed (`typing`) to a keyboard that takes it (the Apple II's Ctrl+A-Z). On the other
   * machines Ctrl+C, Ctrl+Z... stay the browser's. */
  const usesCtrl = () => pad.has("ControlLeft") || pad.has("ControlRight");
  const takesCtrl = (e, typing) => running && !!dbg
    && ((usesCtrl() && (keysDown.has(e.code) || pad.has(e.code))) || (typing && !!desc.keyOf?.(e, true)));

  /** A key let go: where it went down. Paused, a typed key's release waits for the next run. True
   * when it was the machine's. */
  function keyUp(e) {
    const was = keysDown.get(e.code);
    if (!was) return false;
    keysDown.delete(e.code);
    if (was === "pad") pad.key(e.code, false);
    else typed.push(...was);
    return true;
  }

  /** Lets go of every key down (the window lost the focus, the run stopped): the pad's at once,
   * the typed ones' releases queued for the next frame of a run. */
  function releaseKeys() {
    pad.release();
    for (const was of keysDown.values()) if (was !== "pad") typed.push(...was);
    keysDown.clear();
  }

  /** Sets input port `port` to `value` from the cursor on (a console switch, say), `text` saying
   * what it is now: running, from where the machine is; paused, at the cursor, what was recorded
   * after it being gone. */
  function setInput(port, value, text) {
    if (!dbg) return;
    const c = dbg.cycle();
    dbg.input(port, value);
    if (running) return;
    inputAt.set(port, { cycle: c, value });
    message(`From cycle ${c.toLocaleString()} on: ${text}. What was recorded after it is gone.`);
    refresh();
  }

  /** The cycles to play: "view" is the selection, or the visible range without one; "cursor"
   * from the cursor to the furthest cycle reached. Null with nothing recorded there. */
  function audioRange(which) {
    if (!dbg || !prev) return null;
    return rangeOf(which, { selection, view, cycle: prev.cycle, frontier: prev.frontier });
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
    const was = playback;
    playback = v;
    was?.p?.stop();
    emit("playback", playback);
  }

  /** Plays `which` (as audioRange) on `out` (the window whose button was clicked, or an audio
   * context opened during that click), looping if asked; the playback, or null with no sound
   * there. It is the session's `playback` until it ends or another starts; ■ sets that to null. */
  function play(which, out, { loop = false } = {}) {
    const r = audioRange(which);
    const run = sampling();
    if (!r || !run) return null;
    const samples = dbg.audio(r[0], r[1]);
    if (!samples.length) return null;
    const pb = playRange(samples, r, run, out, { loop, onended: () => { if (playback === pb) setPlayback(null); } });
    setPlayback(pb);
    return pb;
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

  const api = {
    target, desc, lanes, eventsMax,
    /** The pads' keys and on-screen buttons (web/pad.js's padInput, for the machine loaded). */
    get pad() { return pad; },
    /** web/pad.js's table for the machine loaded: the target, or the Game Gear's ("gg"). */
    get padKind() { return pad.kind; },
    /** `{ cycles, rate }`: the audio log of this run (web/audio.js's audioOf), null without one. */
    get sampling() { return sampling(); },
    /** True while the timeline is being dragged: the keys pressed then (Shift, to select) don't
     *  reach the pad or the keyboard (web/app.js). */
    dragging: false,
    /** True while the pointer is over the timeline: Shift doesn't press the pad (keyDown). */
    timelineHover: false,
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
    /** `{ file, asm }` for a program generated from another source, else null. */
    source, originNow,
    /** The machine's tints in the source the user sees, and the line to keep in view. */
    sourceLines: (s) => (source ? originLines(s, asmLines(s), source.file) : desc.sourceLines(s)),
    focusLine(s) {
      const o = originNow(s);
      return source ? (o?.file === source.file ? o.line : undefined) : desc.focusLine(s);
    },
    /** The same for the generated assembly. */
    asmLines, asmLine,
    /** The lines of the generated assembly the breakpoints are at. */
    get asmBreakpoints() { return runs ? [...breakpoints.keys()].flatMap((l) => runs.get(l).map((e) => e.line)) : []; },
    get options() { return opts; },
    /** The mouse's sum not sent yet, for tests: { dx, dy, buttons }. */
    get mousePending() { return { ...mouseSum }; },
    restart, run: () => run(), stepLine, stop, toggleRun, runToLine, toggleBreakpoint, setExtraBreakpoints,
    /** The mouse's sum not sent yet, for tests: { dx, dy, buttons }. */
    get mousePending() { return { ...mouseSum }; },
    find: guarded(find), seek: guarded(seek), togglePad: guarded(togglePad), mouse: guarded(mouse), audio, audioRange, play, refresh, close,
    /** What pad 1 (or pad 2) holds at state `s`: what a click set there, or the machine's. */
    padShown: (s, which = 1) => (padAt?.cycle === s.cycle ? (which === 2 ? padAt.held2 : padAt.held) : padOf(s, which)),
    setInput: guarded(setInput),
    typeKeys, keyDown, keyUp, takesCtrl, releaseKeys,
    /** Port `port`'s value for the state `s`, as the state gives it (`value`) or as setInput
     *  just set it at the cursor. */
    inputShown: (port, s, value) => (inputAt.get(port)?.cycle === s.cycle ? inputAt.get(port).value : value),
    stepInstr: (n) => step((d) => d.step_instr(n)),
    stepCycle: (n) => step((d) => d.step_cycle(n)),
  };
  return api;
}
