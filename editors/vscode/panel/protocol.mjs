// The Machine panel's pure logic, shared by its webview script (machine.js) and its tests
// (tools/editors/test-panel.mjs): what the panel asks the extension for on every refresh, the
// timeline's zoom and cursor following, a snapshot's memories as the playground's views read
// them through `dbg.memory(addr, len, space)`, and the playground's windows (web/panels/: the
// Mega Drive's VDP, Z80 and Sound, the 6502 machines' chips) mounted on the panel's snapshots
// instead of a session.
//
// Messages, extension -> panel: { type: "init", description, target, lanes }, { type: "snapshot",
// snapshot, running }, { type: "audio", samples }, { type: "ended" }.
// Messages, panel -> extension: { type: "ready" } once its script listens (and "init" can come),
// { type: "want", views, timeline: { from, to, width, lanes } },
// { type: "seek", cycle }, { type: "buttons", buttons, ports? } (pad 1's mask and, for a machine
// whose pads reach it on several input ports, [[port, value]] for each: padMessage),
// { type: "play", from, to },
// { type: "breakpoints", owner, list } (a view's breakpoints, replacing those it set before),
// { type: "input", port, value } (an input port from the cursor on: the 2600's console switches),
// { type: "keys", list } (the inputs, [port, value] each, a key typed while running makes).

/** The views that are tabs of their own: the pad and the timeline are always shown. */
export const ALWAYS_SHOWN = ["pad", "timeline"];

/** The `want` message: the memory of the active tab (the pad and the timeline have none) and the
 *  timeline's window, `width` pixels of events and audio peaks over `view`. */
export function wantFor({ description, lanes, tab, view, width }) {
  const views = tab && !ALWAYS_SHOWN.includes(tab) && (!description?.views || description.views.includes(tab)) ? [tab] : [];
  return { type: "want", views, timeline: { from: view[0], to: view[1], width, lanes } };
}

/** The cycle range [a, b] zoomed by `factor` around cycle `at`, within [0, max]: the playground's
 *  zoom (web/debugger.js), which the webview can't import. */
export function zoomView([a, b], at, factor, max) {
  const w = Math.max(16, Math.round((b - a) * factor));
  let na = Math.round(at - (at - a) * (w / (b - a)));
  na = Math.max(0, Math.min(na, Math.max(0, max - w)));
  return [na, na + w];
}

/** A view of the same width as `view` that holds `cycle`: `view` itself when it already does,
 *  otherwise one centred on it, never starting below 0. */
export function followCursor(view, cycle) {
  const [a, b] = view;
  if (cycle >= a && cycle <= b) return view;
  const w = b - a;
  const na = Math.max(0, Math.round(cycle - w / 2));
  return [na, na + w];
}

/** A view's memories in the description: one [space, size], or a list of them (the VDP's four). */
export const spacesOf = (m) => (!m ? [] : Array.isArray(m[0]) ? m : [m]);

/** Whether the snapshot carries every memory the description gives `view` (one without any has
 *  all it needs). */
export const fetched = (snapshot, description, view) =>
  spacesOf(description?.memories?.[view]).every(([space]) => !!snapshot?.memories?.[space]);

/** Something with `memory(addr, len, space)` that reads the snapshot's memories, for the views'
 *  `draw(state, dbg)`: the snapshot carries, by space, the memories of the views asked for (the
 *  description's `memories`). A memory the snapshot lacks reads as zeros. */
export function memoryProxy(snapshot) {
  const memories = snapshot?.memories ?? {};
  return {
    memory(addr, len, space) {
      const m = memories[space];
      if (!m) return new Uint8Array(len);
      const out = m.subarray(addr, addr + len);
      if (out.length === len) return out;
      const padded = new Uint8Array(len);
      padded.set(out);
      return padded;
    },
  };
}

/** `dasm(addr, n)` over the one block of instructions the snapshot carries for a view
 *  (`snapshot.disassembly[view]`, { pc, bytes, text } each): the n from the one at addr, or none
 *  when the block has no instruction there. web/md-view.js's dasmAround, given it, finds the
 *  block's own lines around the PC. */
export function blockDasm(lines) {
  return (addr, n) => {
    const i = (lines ?? []).findIndex((l) => parseInt(l.pc, 16) === addr);
    return i < 0 ? [] : lines.slice(i, i + n);
  };
}

/** What the playground's windows call their session (web/debugger.js's), over the panel's
 *  snapshots: `h` gives { snapshot(), description(), audio() (the run's audio log, web/audio.js's
 *  audioOf), running(), post(message), play(which, loop) (true when it asked), stop(), playing() }
 *  and, optionally, desc() (the playground's own description of the machine, web/nes-view.js's NES
 *  and the others: the Keyboard window's lines). The memories are the snapshot's, the Z80's
 *  disassembly its block, a view's breakpoints a "breakpoints" message, and the sound plays
 *  through the panel. There is no running from here (Step Z80): VS Code runs the program. */
export function viewSession(h) {
  let token = null;
  return {
    get desc() { return h.desc?.() ?? null; },
    get dbg() {
      const snap = h.snapshot();
      if (!snap) return null;
      const { memory } = memoryProxy(snap);
      const z80 = blockDasm(snap.disassembly?.z80);
      return { memory, z80_dasm: (addr, n) => JSON.stringify(z80(addr, n)) };
    },
    get state() { return h.snapshot()?.state ?? null; },
    get running() { return h.running(); },
    get sampling() { return h.audio(); },
    setExtraBreakpoints(list, owner = "") { h.post({ type: "breakpoints", owner, list: [...list] }); },
    run() {},
    audioRange(which) { return h.snapshot() && h.audio() ? which : null; },
    play(which, _out, { loop = false } = {}) {
      token = h.play(which, loop) ? { p: { stop: () => h.stop() } } : null;
      return token;
    },
    get playback() { return token && h.playing() ? token : null; },
    set playback(v) {
      if (v) return;
      token = null;
      h.stop();
    },
  };
}

/** Mounts a playground window (`panel`: web/panels/'s `{ mount(root, ctx) }`) in `root` on
 *  `session` (a viewSession): `emit("refresh", { s, prev, light })` and `emit("running", on)`
 *  reach it as the playground's events do; opening another window does nothing here. */
export function mountWebPanel(panel, root, { session, signal, state = {} }) {
  const handlers = new Map();
  const ctx = {
    state, signal, session: () => session, app: { toast() {} }, open() {}, setTitle() {},
    on: (event, fn) => { if (!handlers.has(event)) handlers.set(event, []); handlers.get(event).push(fn); },
  };
  const m = panel.mount(root, ctx) || {};
  return {
    emit: (event, value) => (handlers.get(event) || []).forEach((fn) => fn(value)),
    resized: () => m.resized?.(),
    unmount: () => m.unmount?.(),
  };
}

/** The "buttons" message for what pad 1 (`held`) and pad 2 (`held2`) hold, `kind` being web/pad.js's
 *  table (`pad`: that module's PADS and portsOf, which the webview and the tests import from
 *  their own places): pad 1's mask and, for a machine whose buttons reach it on several input
 *  ports or that has a second pad (the Master System, the Game Gear), each port's value. */
export function padMessage(pad, kind, held, held2 = 0) {
  const table = pad.PADS[kind];
  const ports = table && (table.ports || table.pad2) ? pad.portsOf(held, held2, kind) : null;
  return { type: "buttons", buttons: held >>> 0, ...(ports ? { ports } : {}) };
}
