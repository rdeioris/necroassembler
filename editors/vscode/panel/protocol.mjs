// The Machine panel's pure logic, shared by its webview script (machine.js) and its tests
// (tools/editors/test-panel.mjs): what the panel asks the extension for on every refresh, the
// timeline's zoom and cursor following, and a snapshot's memories as the playground's views read
// them through `dbg.memory(addr, len, space)`.
//
// Messages, extension -> panel: { type: "init", description, lanes }, { type: "snapshot",
// snapshot, running }, { type: "audio", samples }, { type: "ended" }.
// Messages, panel -> extension: { type: "ready" } once its script listens (and "init" can come),
// { type: "want", views, timeline: { from, to, width, lanes } },
// { type: "seek", cycle }, { type: "buttons", buttons }, { type: "play", from, to }.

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

/** Something with `memory(addr, len, space)` that reads the snapshot's memories, for the views'
 *  `draw(state, dbg)`: `description.memories` maps a view to its [space, size], and the snapshot
 *  carries the memory of each view asked for. A memory the snapshot lacks reads as zeros. */
export function memoryProxy(snapshot, description) {
  const memories = snapshot?.memories ?? {};
  const byView = description?.memories ?? {};
  const viewOf = (space) => Object.keys(byView).find((v) => byView[v][0] === space) ?? space;
  return {
    memory(addr, len, space) {
      const m = memories[viewOf(space)];
      if (!m) return new Uint8Array(len);
      const out = m.subarray(addr, addr + len);
      if (out.length === len) return out;
      const padded = new Uint8Array(len);
      padded.set(out);
      return padded;
    },
  };
}
