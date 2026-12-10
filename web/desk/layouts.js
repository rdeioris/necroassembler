// The default arrangement of each mode's windows (what Reset layout restores), in fractions of the
// desktop, and the layouts the user made, kept per mode in localStorage. Editing looks like the
// page before windows: the editor beside the output. Debugging puts the editor, the CPU's windows
// and the machine's side by side, with the search and the timeline across the bottom.

import { serializeLayout, parseLayout } from "./geometry.js";

const win = (kind, x, y, w, h, more = {}) => ({
  kind, state: {}, rect: { x, y, w, h }, rolled: false, minimized: false, detached: false, ...more,
});

export const DEFAULTS = {
  edit: [win("editor", 0, 0, 0.5, 1), win("output", 0.5, 0, 0.5, 1)],
  psx: [
    win("output", 0.5, 0, 0.5, 1, { minimized: true }),
    win("editor", 0, 0, 0.3, 0.72),
    win("registers", 0.3, 0, 0.22, 0.42),
    win("memory", 0.3, 0.42, 0.22, 0.3),
    win("psx-gpu", 0.52, 0, 0.48, 0.45),
    win("psx-gte", 0.52, 0.45, 0.16, 0.27),
    win("psx-spu", 0.68, 0.45, 0.16, 0.27),
    win("pad", 0.84, 0.45, 0.16, 0.12),
    win("stop", 0.84, 0.57, 0.16, 0.15),
    win("find", 0, 0.72, 1, 0.08),
    win("timeline", 0, 0.8, 1, 0.2),
  ],
  md: [
    win("output", 0.5, 0, 0.5, 1, { minimized: true }),
    win("editor", 0, 0, 0.3, 0.72),
    win("registers", 0.3, 0, 0.22, 0.42),
    win("memory", 0.3, 0.42, 0.22, 0.3),
    win("md-vdp", 0.52, 0, 0.28, 0.5),
    win("md-z80", 0.8, 0, 0.2, 0.5),
    win("md-sound", 0.52, 0.5, 0.28, 0.22),
    win("pad", 0.8, 0.5, 0.2, 0.1),
    win("stop", 0.8, 0.6, 0.2, 0.12),
    win("find", 0, 0.72, 1, 0.08),
    win("timeline", 0, 0.8, 1, 0.2),
  ],
};

/** The mode the debugger of each target uses. */
export const MODE_OF = { psx: "psx", genesis: "md" };

/** A copy of a mode's default layout (editing's for a mode it doesn't know). */
export const defaultLayout = (mode) => structuredClone(DEFAULTS[mode] ?? DEFAULTS.edit);

export const layoutKey = (mode) => "necro.layout." + mode;

/** The mode's stored layout, or its default when there is none, it has no windows, it doesn't
 * parse or storage refuses. */
export function loadLayout(storage, mode) {
  let text = null;
  try { text = storage.getItem(layoutKey(mode)); } catch { /* storage refused */ }
  const list = text && parseLayout(text);
  return list?.length ? list : defaultLayout(mode);
}

/** Stores the mode's layout; a full or refusing storage keeps it for this visit only. */
export function saveLayout(storage, mode, windows) {
  try { storage.setItem(layoutKey(mode), serializeLayout(windows)); } catch { /* storage full or refused */ }
}

/** For each item of a layout, the open window it should reuse, or null: a window of the same kind
 * (for kinds opened more than once, one whose state is the item's), each window at most once. A
 * second pass gives an item with an empty state any window of its kind still unclaimed.
 * `windows`: [{ kind }]; `multi(kind)`; `stateOf(window)`. */
export function matchWindows(windows, items, multi, stateOf) {
  const taken = new Set(), result = items.map(() => null);
  const claim = (i, ok) => {
    const w = windows.find((x) => x.kind === items[i].kind && !taken.has(x) && ok(x));
    if (w) { taken.add(w); result[i] = w; }
  };
  const key = (v) => JSON.stringify(v ?? {});
  items.forEach((item, i) => claim(i, multi(item.kind) ? (x) => key(stateOf(x)) === key(item.state) : () => true));
  // an item with no state of its own (the default layout's Memory) takes any window of its kind still open
  items.forEach((item, i) => {
    if (!result[i] && multi(item.kind) && key(item.state) === "{}") claim(i, () => true);
  });
  return result;
}
