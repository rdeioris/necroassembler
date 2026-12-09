// The cycle-level debugger in the playground (layout B): the source on the left with the lines
// the machine is at tinted, the machine's state on the right, and a timeline of every lane at the
// bottom. It asks the WASM Debugger (crates/necro-wasm/src/debugger.rs) for everything it shows and
// keeps no copy of the machine. This module is what every machine shares: the toolbar, stepping,
// breakpoints, search, the timeline (with the Audio lane's waveform and playback), the memory view
// and the pad. A view module per machine (VIEWS) mounts that machine's own panels.
//
// Keys while it is open: ←/→ step by instruction, Shift+←/→ by cycle, F5 runs or stops, F9
// sets or clears a breakpoint on the caret's line. While it runs, the pad's keys (web/pad.js)
// press port 1's pad instead, and so does a gamepad; each change is recorded at the cycle it
// reaches the machine, so going back and running again replays it.

import { playSamples } from "./spu-view.js";
import { EVENTS_MAX, LANE_H, LABEL_W, RULER_H, colourOf, drawTimeline as paintTimeline, cycleAt as cycleAtView } from "./timeline-view.js";
import { padHtml, drawPad, padInput, heldNames, bit } from "./pad.js";

export { STAGES, gteLines } from "./psx-view.js";

/** The view module of each target the debugger knows; each exports mountView (see psx-view.js). */
const VIEWS = {
  psx: () => import("./psx-view.js"),
  genesis: () => import("./md-view.js"),
};
/** Machine cycles per animation frame while running: about 15 ms of PlayStation time (33.87 MHz),
 * 65 ms of Mega Drive time (the 68000's 7.67 MHz). */
export const RUN_CHUNK = 500_000;
export { EVENTS_MAX, colourOf };

export const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");
const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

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

let current = null;
/** True while an open is waiting for its view (and the BIOS), so a double click doesn't open twice. */
let opening = false;

export function closeDebugger() {
  current?.close();
}

export async function openDebugger({ Debugger, $, exe, listing, target = "psx" }) {
  if (opening) return current;
  if (!VIEWS[target]) throw new Error(`no debugger for ${target}`);
  opening = true;
  closeDebugger();
  const ta = $("src"), canvas = $("dbgcanvas");
  const ac = new AbortController();
  const on = (el, ev, fn, opts = {}) => el.addEventListener(ev, fn, { ...opts, signal: ac.signal });
  let playing = null;
  const lineAddr = lineAddresses(listing);
  const breakpoints = new Map(); // line -> address
  const lanes = Debugger.lanes(target);
  let dbg = null, running = false, prev = null, tempLine = null, hits = [], drag = null;
  let view = [0, 20_000];
  let lastSearch = null; // a search that stopped short, to go on with
  const queued = []; // steps waiting for the next frame (held arrow keys)
  let framePending = false;

  // the machine's own panels
  let machine;
  try {
    const { mountView } = await VIEWS[target]();
    machine = await mountView({
      $, signal: ac.signal, refresh, applyBreakpoints, play, restart: () => safeStart(), showMemory,
    });
  } catch (e) {
    ac.abort();
    throw e;
  } finally {
    opening = false;
  }
  // the memory view keeps its space and address when the same machine opens again
  const space = $("dbgspace"), was = space.value, sameMachine = space.dataset.target === target;
  space.innerHTML = machine.spaces.map((sp) => `<option value="${sp}">${esc(machine.labels?.[sp] ?? sp)}</option>`).join("");
  space.dataset.target = target;
  if (sameMachine && machine.spaces.includes(was)) space.value = was;
  else $("dbgaddr").value = machine.spaceAddress(space.value);
  // the search's event kinds: [kind, label] from the view, the empty kind meaning any
  const kind = $("dbgkind"), kindWas = kind.value, kinds = machine.kinds ?? [["", "any event"]];
  kind.innerHTML = kinds.map(([k, label]) => `<option value="${esc(k)}">${esc(label)}</option>`).join("");
  if (kinds.some(([k]) => k === kindWas)) kind.value = kindWas;

  function message(text, cls = "") {
    $("dbgstop").textContent = text;
    $("dbgstop").className = cls;
  }
  function showStop(stop) {
    if (!stop) return message("");
    message((stop.kind === "error" ? "Stopped: " : "Breakpoint: ") + stop.text, stop.kind === "error" ? "error" : "");
    machine.stopped?.(stop);
  }

  function start() {
    running = false;
    $("dbgrun").textContent = "Run";
    tempLine = null;
    queued.length = 0;
    dbg?.free();
    dbg = null;
    dbg = Debugger.load(target, exe, listing, machine.options());
    prev = null;
    lastSearch = null;
    view = [0, 20_000];
    applyBreakpoints();
    message(machine.startMessage());
    refresh();
  }

  function applyBreakpoints() {
    if (!dbg) return;
    const list = [...machine.breakpoints, ...[...breakpoints.values()].map((a) => "pc:" + hex8(a))];
    if (tempLine !== null && lineAddr.has(tempLine)) list.push("pc:" + hex8(lineAddr.get(tempLine)));
    dbg.set_breakpoints(list);
  }

  function refresh({ light = false } = {}) {
    if (!dbg) return;
    const s = JSON.parse(dbg.state());
    $("dbgpos").textContent = `cycle ${s.cycle.toLocaleString()} · ${machine.position(s)}`;
    machine.draw(s, prev, dbg, { light });
    drawPad($("dbgpad"), padAt?.cycle === s.cycle ? padAt.held : s.pad, target);
    drawMemory();
    drawLines(s, !running);
    if (!light) {
      drawHere(s);
      if (s.cycle < view[0] || s.cycle > view[1]) {
        const w = view[1] - view[0];
        const a = Math.max(0, s.cycle - Math.round(w * 0.8));
        view = [a, a + w];
      }
      drawTimeline(s);
    }
    prev = s;
  }

  function play(which) {
    playing?.stop();
    if (!dbg || !prev) return;
    const [a, b] = which === "view" ? view : [prev.cycle, prev.frontier];
    playing = playSamples(dbg.audio(a, Math.min(b, prev.frontier)));
  }

  function drawMemory() {
    if (!dbg) return; // nothing loaded, or the load failed
    const addr = (parseInt($("dbgaddr").value, 16) || 0) >>> 0;
    $("dbgmem").textContent = dumpLines(addr, dbg.memory(addr, 256, $("dbgspace").value)).join("\n");
  }

  // shows `addr` of `space` in the memory view (a view's panels ask for it)
  function showMemory(space, addr) {
    $("dbgspace").value = space;
    $("dbgaddr").value = hex8(addr);
    drawMemory();
  }

  function drawHere(s) {
    const items = [];
    if (s.cycle > 0) {
      const ev = JSON.parse(dbg.events(s.cycle - 1, s.cycle, lanes, 1));
      for (const p of ev.points) items.push(`<li><span class="t-dim">${p.lane}</span> ${esc(p.text)}</li>`);
      for (const r of ev.runs) if (!machine.hereSkip.includes(r.lane)) items.push(`<li><span class="t-dim">${r.lane}</span> ${esc(r.text)}</li>`);
    }
    $("dbgevents").innerHTML = items.join("") || `<li class="t-dim">nothing else this cycle</li>`;
  }

  // the tint behind the lines the machine is at (the view says which), and the breakpoints'
  function drawLines(s, reveal) {
    const cs = getComputedStyle(ta);
    const lh = parseFloat(cs.lineHeight) || 20, top = parseFloat(cs.paddingTop) || 0;
    const bars = [...breakpoints.keys()].map((line) => [line, "dbg-bp"]);
    bars.push(...machine.sourceLines(s));
    $("dbglines").innerHTML = bars
      .map(([line, cls]) => `<div class="${cls}" style="top:${top + (line - 1) * lh - ta.scrollTop}px;height:${lh}px"></div>`)
      .join("");
    const focus = machine.focusLine(s);
    if (reveal && focus) {
      const y = top + (focus - 1) * lh;
      if (y < ta.scrollTop || y + lh > ta.scrollTop + ta.clientHeight) {
        ta.scrollTop = Math.max(0, y - ta.clientHeight / 3);
        $("srchl").scrollTop = ta.scrollTop;
        drawLines(s, false);
      }
    }
  }

  function drawTimeline(s) {
    const dpr = window.devicePixelRatio || 1;
    const W = canvas.clientWidth, H = canvas.clientHeight;
    canvas.width = W * dpr;
    canvas.height = H * dpr;
    const g = canvas.getContext("2d");
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    const [a, b] = view;
    const events = JSON.parse(dbg.events(a, Math.min(b, s.frontier), lanes, Math.max(1, Math.round(W - LABEL_W))));
    const peaks = lanes.includes("Audio") ? dbg.audio_peaks(a, b, Math.max(1, Math.round(W - LABEL_W))) : null;
    hits = paintTimeline(g, W, H, { view, lanes, state: s, events, peaks });
  }
  const redrawTimeline = () => dbg && prev && drawTimeline(prev);
  const cycleAt = (px) => cycleAtView(px, view, canvas.clientWidth);

  // Steps are applied together on the next animation frame, one refresh for all of them, so a held
  // key (many repeats a second) can't pile up more redraws of the timeline than the page can do.
  function step(f) {
    if (running || !dbg) return;
    queued.push(f);
    if (framePending) return;
    framePending = true;
    requestAnimationFrame(() => {
      framePending = false;
      if (!dbg || running) return void (queued.length = 0);
      const fs = queued.splice(0);
      try {
        for (const g of fs) g();
      } finally {
        refresh();
      }
    });
  }

  function runLoop() {
    lastHeld = pad.held(gamepads());
    running = true;
    $("dbgrun").textContent = "Stop";
    message("");
    const tick = () => {
      if (!running) return;
      sendPad();
      const r = JSON.parse(dbg.run(RUN_CHUNK));
      if (r.stop) {
        stop();
        showStop(r.stop);
        refresh();
        return;
      }
      refresh({ light: true });
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }

  // While running, port 1's buttons follow the keys, the on-screen pad and any gamepad: a change
  // in what they hold is sent, so a run from an earlier cycle replays what was recorded until
  // something is pressed or let go. Paused, a click on the on-screen pad toggles that button
  // from the cursor on, and what was recorded after the cursor is gone.
  const pad = padInput(target);
  const gamepads = () => (navigator.getGamepads ? [...navigator.getGamepads()].filter(Boolean) : []);
  let lastHeld = 0;
  function sendPad() {
    const held = pad.held(gamepads());
    if (held === lastHeld) return;
    lastHeld = held;
    dbg.input(0, held);
  }
  // The buttons set at the cursor: the machine only takes them on its next cycle.
  let padAt = null;
  function togglePad(name) {
    const c = dbg.cycle();
    const held = (padAt?.cycle === c ? padAt.held : JSON.parse(dbg.state()).pad) ^ bit(name, target);
    dbg.input(0, held);
    padAt = { cycle: c, held };
    message(`Pad 1 from cycle ${c.toLocaleString()} on: ${heldNames(held, target)} held. What was recorded after it is gone.`);
    refresh();
  }

  function stop() {
    pad.release();
    running = false;
    $("dbgrun").textContent = "Run";
    if (tempLine !== null) {
      tempLine = null;
      applyBreakpoints();
    }
  }

  const caretLine = () => ta.value.slice(0, ta.selectionStart).split("\n").length;

  function toggleBreakpoint(line) {
    let l = line;
    while (!lineAddr.has(l) && l < line + 20) l++; // the next line with code
    if (!lineAddr.has(l)) return;
    if (breakpoints.has(l)) breakpoints.delete(l);
    else breakpoints.set(l, lineAddr.get(l));
    applyBreakpoints();
    drawBreakpoints();
    if (prev) drawLines(prev, false);
  }

  function drawBreakpoints() {
    const ul = $("dbgbps");
    ul.innerHTML = "";
    if (!breakpoints.size) {
      ul.innerHTML = `<li class="t-dim">F9 on a line sets one</li>`;
      return;
    }
    for (const [l, a] of [...breakpoints].sort((p, q) => p[0] - q[0])) {
      const li = document.createElement("li");
      li.textContent = `line ${l} (${hex8(a)}) `;
      const rm = document.createElement("button");
      rm.textContent = "×";
      rm.title = "Remove";
      rm.onclick = () => toggleBreakpoint(l);
      li.append(rm);
      ul.append(li);
    }
  }

  function find(forward) {
    if (running || !dbg) return;
    const search = { kind: $("dbgkind").value, query: $("dbgquery").value, forward, cursor: dbg.cycle() };
    const c = dbg.find(search.kind, search.query, searchStart(lastSearch, search), forward);
    lastSearch = null;
    if (c === undefined || c === null) {
      const resume = dbg.resume();
      if (resume === undefined || resume === null) return message("no match", "");
      lastSearch = { ...search, resume };
      return message(stoppedText(forward, resume), "");
    }
    dbg.seek(c);
    message("");
    refresh();
  }

  function close() {
    running = false;
    queued.length = 0;
    $("dbgrun").textContent = "Run";
    tempLine = null;
    ac.abort();
    machine.close?.();
    playing?.stop();
    dbg?.free();
    dbg = null;
    $("dbg").hidden = true;
    $("dbgtl").hidden = true;
    $("dbglines").innerHTML = "";
    ta.readOnly = false;
    current = null;
  }

  function safeStart() {
    try {
      start();
    } catch (e) {
      message(String(e), "error");
    }
  }

  $("dbg").hidden = false;
  $("dbgtl").hidden = false;
  ta.readOnly = true;

  $("dbgbacki").onclick = () => step(() => dbg.step_instr(-1));
  $("dbgbackc").onclick = () => step(() => dbg.step_cycle(-1));
  $("dbgfwdc").onclick = () => step(() => dbg.step_cycle(1));
  $("dbgfwdi").onclick = () => step(() => dbg.step_instr(1));
  $("dbgrun").onclick = () => (running ? (stop(), refresh()) : runLoop());
  $("dbgcursor").onclick = () => {
    if (running) return;
    tempLine = caretLine();
    applyBreakpoints();
    runLoop();
  };
  $("dbgprev").onclick = () => find(false);
  $("dbgnext").onclick = () => find(true);
  $("dbgclose").onclick = close;
  on($("dbgquery"), "keydown", (e) => { if (e.key === "Enter") find(!e.shiftKey); });
  on($("dbgaddr"), "change", drawMemory);
  on($("dbgspace"), "change", () => {
    $("dbgaddr").value = machine.spaceAddress($("dbgspace").value);
    drawMemory();
  });
  on(ta, "scroll", () => prev && drawLines(prev, false));
  on(window, "resize", redrawTimeline);
  $("dbgpad").innerHTML = padHtml(target);
  on($("dbgpad"), "pointerdown", (e) => {
    const b = e.target.closest("button[data-button]");
    if (!b || !dbg) return;
    e.preventDefault();
    if (!running) return togglePad(b.dataset.button);
    b.setPointerCapture(e.pointerId);
    pad.mouse(b.dataset.button, true);
  });
  const padUp = (e) => {
    const b = e.target.closest?.("button[data-button]");
    if (b) pad.mouse(b.dataset.button, false);
  };
  on($("dbgpad"), "pointerup", padUp);
  on($("dbgpad"), "pointercancel", padUp);
  on(document, "keyup", (e) => { if (running) pad.key(e.code, false); });
  on(window, "blur", () => pad.release());
  on(document, "keydown", (e) => {
    if (e.ctrlKey || e.altKey || e.metaKey) return; // the browser's own shortcuts
    if (e.target !== ta && e.target.closest?.("input, select, textarea, [contenteditable]")) return;
    if (running && e.key !== "F5" && pad.key(e.code, true)) {
      e.preventDefault();
      return;
    }
    if (e.key === "F5") {
      e.preventDefault();
      running ? (stop(), refresh()) : runLoop();
    } else if (e.key === "F9") {
      e.preventDefault();
      toggleBreakpoint(caretLine());
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const n = e.key === "ArrowLeft" ? -1 : 1;
      step(() => (e.shiftKey ? dbg.step_cycle(n) : dbg.step_instr(n)));
    }
  });
  on(canvas, "wheel", (e) => {
    e.preventDefault();
    if (!dbg) return;
    const r = canvas.getBoundingClientRect();
    view = zoom(view, cycleAt(e.clientX - r.left), e.deltaY > 0 ? 1.25 : 0.8, Math.max(dbg.frontier(), view[1]));
    if (!running) redrawTimeline();
  }, { passive: false });
  // dragging the ruler scrubs: the cursor follows the mouse and every panel with it, one seek a
  // frame at most; dragging the lanes scrolls the view, and a click anywhere seeks
  const onRuler = (e) => e.clientY - canvas.getBoundingClientRect().top < RULER_H;
  let scrubTo = null;
  const scrub = (clientX) => {
    const r = canvas.getBoundingClientRect();
    const c = Math.round(cycleAt(clientX - r.left));
    const first = scrubTo === null;
    scrubTo = Math.max(0, Math.max(view[0], Math.min(c, view[1], dbg.frontier())));
    if (first) requestAnimationFrame(() => {
      if (scrubTo === null || !dbg) return;
      if (scrubTo !== dbg.cycle()) dbg.seek(scrubTo);
      scrubTo = null;
      refresh();
    });
  };
  on(canvas, "mousedown", (e) => {
    const ruler = onRuler(e) && dbg && !running;
    drag = { x: e.clientX, view: [...view], moved: false, ruler };
    if (ruler) {
      e.preventDefault();
      scrub(e.clientX);
    }
  });
  on(window, "mousemove", (e) => {
    if (drag?.ruler) {
      drag.moved = true;
      scrub(e.clientX);
    } else if (drag) {
      const dx = e.clientX - drag.x;
      if (Math.abs(dx) > 3) drag.moved = true;
      if (!drag.moved) return;
      const per = (drag.view[1] - drag.view[0]) / (canvas.clientWidth - LABEL_W);
      const a = Math.max(0, Math.round(drag.view[0] - dx * per));
      view = [a, a + drag.view[1] - drag.view[0]];
      if (!running) redrawTimeline();
    } else if (e.target === canvas) {
      const r = canvas.getBoundingClientRect();
      const px = e.clientX - r.left, py = e.clientY - r.top;
      const h = hits.find((t) => px >= t.x0 && px <= t.x1 && py >= t.y && py < t.y + LANE_H);
      canvas.title = h ? h.text : onRuler(e) ? "Drag to scrub through time" : "";
      canvas.style.cursor = onRuler(e) ? "ew-resize" : "";
    }
  });
  on(window, "mouseup", (e) => {
    if (dbg && drag && !drag.ruler && !drag.moved && e.target === canvas && !running) {
      const r = canvas.getBoundingClientRect();
      const c = Math.round(cycleAt(e.clientX - r.left));
      if (c >= 0 && c <= dbg.frontier()) {
        dbg.seek(c);
        refresh();
      }
    }
    drag = null;
  });
  on($("dbgresize"), "mousedown", (e) => {
    e.preventDefault();
    const y0 = e.clientY, h0 = $("dbgtl").offsetHeight;
    const move = (ev) => { $("dbgtl").style.height = Math.max(80, h0 - (ev.clientY - y0)) + "px"; };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      if (dbg) redrawTimeline();
    };
    window.addEventListener("mousemove", move, { signal: ac.signal });
    window.addEventListener("mouseup", up, { signal: ac.signal });
  });

  drawBreakpoints();
  safeStart();
  current = { close };
  return current;
}

/**
 * A debugging session of one program: the WASM Debugger, the user's breakpoints, running in
 * chunks of RUN_CHUNK cycles a frame, stepping (the steps asked for before a frame are applied
 * together, with one refresh, so a held key can't pile redraws up), search, the timeline's view,
 * port 1's pad and the audio. No DOM: what changes is announced with emit(event, value):
 *   "refresh"     { s, prev, light }  the machine's state after anything moved it (light while running)
 *   "message"     { text, cls }       the status line; "" clears it
 *   "stop"        stop                a run stopped on a breakpoint or an error
 *   "running"     boolean
 *   "breakpoints" [[line, address]]
 * `desc` is the machine's description (PSX in psx-view.js, MD in md-view.js); `frame(fn)` calls fn
 * on the next animation frame; `gamepads()` lists the connected gamepads.
 */
export function createSession({ Debugger, target, exe, listing, desc, emit, frame, gamepads = () => [], options = {} }) {
  const lineAddr = lineAddresses(listing);
  const breakpoints = new Map(); // line -> address
  const lanes = Debugger.lanes(target);
  const pad = padInput(target);
  const queued = [];
  let dbg = null, running = false, prev = null, tempLine = null, lastSearch = null, padAt = null;
  let extra = [], view = [0, 20_000], opts = options, lastHeld = 0, framePending = false;
  let note = { text: "", cls: "" };

  function message(text, cls = "") {
    note = { text, cls };
    emit("message", note);
  }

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
    tempLine = null;
    queued.length = 0;
    lastSearch = null;
    padAt = null;
    dbg?.free();
    dbg = null;
    emit("running", false);
    dbg = Debugger.load(target, exe, listing, desc.options(opts));
    prev = null;
    view = [0, 20_000];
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
      } finally {
        refresh();
      }
    });
  }

  // While running, port 1's buttons follow the keys, the on-screen pad and any gamepad: a change
  // in what they hold is sent, so a run from an earlier cycle replays what was recorded until
  // something is pressed or let go.
  function sendPad() {
    const held = pad.held(gamepads());
    if (held === lastHeld) return;
    lastHeld = held;
    dbg.input(0, held);
  }

  function run() {
    if (running || !dbg) return;
    lastHeld = pad.held(gamepads());
    running = true;
    emit("running", true);
    message("");
    const tick = () => {
      if (!running || !dbg) return;
      sendPad();
      const r = JSON.parse(dbg.run(RUN_CHUNK));
      if (r.stop) {
        stop();
        message((r.stop.kind === "error" ? "Stopped: " : "Breakpoint: ") + r.stop.text, r.stop.kind === "error" ? "error" : "");
        emit("stop", r.stop);
        refresh();
        return;
      }
      refresh({ light: true });
      frame(tick);
    };
    frame(tick);
  }

  function stop() {
    pad.release();
    if (!running) return;
    running = false;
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
    dbg.input(0, held);
    padAt = { cycle: c, held };
    message(`Pad 1 from cycle ${c.toLocaleString()} on: ${heldNames(held, target)} held. What was recorded after it is gone.`);
    refresh();
  }

  function audio(which) {
    if (!dbg || !prev) return null;
    const [a, b] = which === "view" ? view : [prev.cycle, prev.frontier];
    return dbg.audio(a, Math.min(b, prev.frontier));
  }

  function close() {
    running = false;
    queued.length = 0;
    tempLine = null;
    pad.release();
    dbg?.free();
    dbg = null;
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
    get breakpoints() { return sorted(); },
    get options() { return opts; },
    restart, run, stop, toggleRun, runToLine, toggleBreakpoint, setExtraBreakpoints, find, seek,
    togglePad, audio, refresh, close,
    padShown: (s) => (padAt?.cycle === s.cycle ? padAt.held : s.pad),
    stepInstr: (n) => step((d) => d.step_instr(n)),
    stepCycle: (n) => step((d) => d.step_cycle(n)),
  };
}
