# A desktop for the web playground — implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every panel and tool of the playground (`web/`) lives in a window that can be moved, resized, rolled up, minimized and detached into its own browser window, with layouts saved per mode.

**Architecture:** A small window manager of our own in `web/desk/` (pure geometry in `geometry.js`, the frame in `window.js`, the desktop in `desktop.js`, popups in `detach.js`) and one module per panel in `web/panels/`. The page script leaves `index.html` for `web/app.js`. `web/debugger.js` becomes a debugging session with no DOM, which panels follow through an event bus.

**Tech Stack:** Plain ES modules served as they are (no npm, no bundler), the WASM `necro_wasm` module, node for tests (`node tools/web/run_tests.mjs`, harness in `tools/web/harness.mjs`).

**Spec:** `docs/superpowers/specs/2026-12-09-web-desktop-design.md`

## Global Constraints

- `web/` keeps no dependencies and no build step: plain ES modules served as they are.
- No file under `web/desk/` or `web/panels/` uses the global `document` or `window`: they use `root.ownerDocument` and `root.ownerDocument.defaultView` (a test checks it). A panel finds its elements inside its own root, never with `document.getElementById`.
- Snap distance: 8 px. Small screens: below 800 px of width.
- Layouts are saved in `localStorage` under `necro.layout.<mode>`, modes `edit`, `psx` and `md`, in a format with `version: 1`; a layout that doesn't parse or has another version is dropped for the default.
- Kinds that can be opened more than once: `tool`, `reference`, `memory`. Every other kind is one window at most; opening it again brings it to the front.
- Comments and docs in the repository's plain style (see existing files); examples use necroassembler's own syntax.
- Commits: one high-level, human-readable message per task, with **no** trailer of any kind (no Co-Authored-By). Never commit `media/`.
- Tests: `node tools/web/run_tests.mjs` needs `web/pkg` (`sh tools/build-web.sh`, already built in a checkout that ran it; in a fresh worktree copy `web/pkg`, `web/bios`, `web/reference` and `web/examples` from the main checkout if the build tools are missing). VS Code: `node tools/editors/test-panel.mjs`, `node tools/editors/test-debug.mjs`, `node tools/editors/build.mjs --check`.
- Checking by hand: serve `web/` (`python -m http.server 8781 -d web --bind 127.0.0.1`) and open `http://127.0.0.1:8781/` in the browser pane.

## Rulings (decisions this plan makes beyond the spec)

- **The editor and output windows can't be closed** (no close button): the page needs a source and a place for the result. They can be rolled up, minimized and detached.
- **GTE and SPU are two windows** (`psx-gte`, `psx-spu`) instead of one `psx-cop` with tabs; a stop about one of them brings its window to the front instead of switching tabs.
- **One `pad` panel serves both machines** (`web/pad.js` already knows both pads), instead of `psx-pad` and `md-pad`.
- **The debugger's controls live in the menu bar** while debugging (step, run, to caret, OpenBIOS, position, close), not in a window. The stop message, this cycle's events and the breakpoint list are the **Status** window (kind `stop`).
- **Browsers allow one popup per click**, so after a reload each window that was detached gets its own reopen button in the taskbar (its taskbar entry, marked ⧉), instead of one "Reopen detached" button that opens them all.
- **Tool windows close when the target changes**: a tool is made for one target.
- **The VS Code panel shares the panels' markup and views, not their wiring**: `machine.js` builds its GPU and SPU tabs from the `html` the `psx-gpu` and `psx-spu` panels export and keeps driving them from the relay's snapshots. Mounting the panels themselves would need a session in the webview, whose audio and memory come asynchronously through the relay.
- **Between Task 2 and Task 6 the old debugger runs in a temporary "Debugger" window**, so the playground works after every task.

## File structure

| File | Responsibility |
|---|---|
| `web/index.html` | Markup of the menu bar, desktop and taskbar; all styles. Loads `app.js`. |
| `web/app.js` (new) | The page: WASM, target, examples, assembling, project files, tools' context, menus, the debugger's start and stop, keys. Moved out of `index.html`. |
| `web/desk/geometry.js` (new) | Snapping, clamping, fractions, tiling, stacking, the saved format. No DOM. |
| `web/desk/bus.js` (new) | A tiny event bus whose listeners go away with an AbortSignal. |
| `web/desk/layouts.js` (new) | Default layouts per mode; loading and saving them. No DOM. |
| `web/desk/window.js` (new) | One window's frame: title bar, buttons, drag and resize. |
| `web/desk/desktop.js` (new) | The windows, stacking, taskbar, modes, layouts, Tile, Reset, small screens, detaching. |
| `web/desk/detach.js` (new) | Moving a window's body into a popup and noticing when it closes. |
| `web/panels/index.js` (new) | `PANELS`: kind → panel module. |
| `web/panels/*.js` (new) | `editor`, `output`, `tool`, `reference`, `registers`, `memory`, `stop`, `find`, `timeline`, `pad`, `psx-gpu`, `psx-gte`, `psx-spu`, `md-vdp` (and `legacy-debugger` from Task 2 to Task 6). |
| `web/debugger.js` | `createSession`: the debugging session with no DOM, plus its existing helpers. `openDebugger` goes in Task 6. |
| `web/psx-view.js` | `PSX`: the PlayStation's description (no DOM), `KINDS`, `STAGES`, `gteLines`, `loadBios`. `mountView` goes in Task 6. |
| `web/md-view.js` | `MD`: the Mega Drive's description, and the VDP's pure decoding. `mountView` goes in Task 7. |
| `tools/web/tests/desk.test.mjs` (new) | Geometry, bus, layouts, the no-global-DOM rule, the panel registry. |
| `tools/web/tests/session.test.mjs` (new) | The session against the real WASM Debugger. |

## The panel contract (used by every task from Task 2 on)

```js
export default {
  kind: "memory",            // unique; the key in PANELS and in saved layouts
  title: "Memory",           // the window's title until the panel sets another
  multi: true,               // may be opened more than once
  closable: true,            // false: the window has no close button (editor, output)
  modes: ["psx", "md"],      // the modes the window belongs to: switching to another closes it
  mount(root, ctx) {         // build into root (the window's body); may return nothing
    return {
      unmount() {},          // the window closes
      resized() {},          // the window's body changed size (at most once a frame)
      state() { return {}; },// what to reopen it with (saved in layouts)
      show(state) {},        // desktop.open(kind, state, { reuse: true }) on an open window
    };
  },
};
```

`ctx` (built by `app.js`'s `panelContext`):

| | |
|---|---|
| `ctx.id`, `ctx.kind`, `ctx.state` | the window's id, kind and the state it was opened with (`{}` if none) |
| `ctx.signal` | aborted when the window closes |
| `ctx.on(event, fn)` | listens on the page's bus until the window closes |
| `ctx.setTitle(text)`, `ctx.close()` | |
| `ctx.open(kind, state, opts)` | opens another window (`desktop.open`) |
| `ctx.session()` | the debugging session (`createSession`'s result) or `null` |
| `ctx.app` | the page: `toolContext()`, `target()`, `toast(msg)`, `jumpTo(line, column)`, `referenceIndex()` |

Bus events: `"refresh"` `{ s, prev, light }`, `"message"` `{ text, cls }`, `"stop"` (the stop), `"running"` (boolean), `"breakpoints"` (`[[line, address]]`).

---

### Task 1: Geometry, the bus and the default layouts

**Files:**
- Create: `web/desk/geometry.js`, `web/desk/bus.js`, `web/desk/layouts.js`
- Test: `tools/web/tests/desk.test.mjs`

**Interfaces:**
- Produces (geometry.js): `SNAP = 8`, `MIN_W = 200`, `MIN_H = 60`, `TITLE_H = 26`, `KEEP_W = 80`, `clampRect(r, desk)`, `snapMove(r, others, desk, d = SNAP)`, `snapResize(r, edges, others, desk, d = SNAP)`, `toFractions(r, desk)`, `fromFractions(f, desk)`, `tile(n, desk)`, `raise(order, id)`, `LAYOUT_VERSION = 1`, `serializeLayout(windows)`, `parseLayout(text)`. A rect is `{ x, y, w, h }` in CSS pixels, a desk `{ w, h }`. A layout window is `{ kind, state, rect, rolled, minimized, detached }` with `rect` in fractions.
- Produces (bus.js): `createBus()` → `{ on(event, fn, signal), emit(event, ...args) }`.
- Produces (layouts.js): `DEFAULTS`, `MODE_OF = { psx: "psx", genesis: "md" }`, `defaultLayout(mode)`, `layoutKey(mode)`, `loadLayout(storage, mode)`, `saveLayout(storage, mode, windows)`.

- [ ] **Step 1: Write the failing tests**

Create `tools/web/tests/desk.test.mjs`:

```js
// The playground's desktop (web/desk/): window geometry, the event bus and the default layouts.
import { test, assert, assertEqual } from "../harness.mjs";
import {
  SNAP, MIN_W, MIN_H, TITLE_H, KEEP_W, clampRect, snapMove, snapResize, toFractions, fromFractions,
  tile, raise, serializeLayout, parseLayout,
} from "../../../web/desk/geometry.js";
import { createBus } from "../../../web/desk/bus.js";
import { DEFAULTS, MODE_OF, defaultLayout, layoutKey, loadLayout, saveLayout } from "../../../web/desk/layouts.js";

const desk = { w: 1000, h: 600 };

test("desk: a window keeps its minimum size and its title bar on the desktop", () => {
  assertEqual(clampRect({ x: 10, y: 10, w: 50, h: 20 }, desk), { x: 10, y: 10, w: MIN_W, h: MIN_H }, "minimum");
  assertEqual(clampRect({ x: -900, y: -50, w: 300, h: 200 }, desk), { x: KEEP_W - 300, y: 0, w: 300, h: 200 }, "left and top");
  assertEqual(clampRect({ x: 2000, y: 900, w: 300, h: 200 }, desk), { x: desk.w - KEEP_W, y: desk.h - TITLE_H, w: 300, h: 200 }, "right and bottom");
});

test("desk: a moved window snaps to the desktop's edges and to other windows'", () => {
  assertEqual(snapMove({ x: 5, y: 7, w: 200, h: 100 }, [], desk), { x: 0, y: 0, w: 200, h: 100 }, "top left corner");
  assertEqual(snapMove({ x: 795, y: 300, w: 200, h: 100 }, [], desk).x, 800, "right edge");
  const other = { x: 400, y: 100, w: 200, h: 200 };
  assertEqual(snapMove({ x: 603, y: 300, w: 100, h: 100 }, [other], desk).x, 600, "beside another");
  assertEqual(snapMove({ x: 290, y: 300, w: 104, h: 100 }, [other], desk).x, 296, "its right edge on another's left");
  assertEqual(snapMove({ x: 300, y: 300, w: 100, h: 100 }, [other], desk, SNAP), { x: 300, y: 300, w: 100, h: 100 }, "too far: unchanged");
  assertEqual(snapMove({ x: 3, y: 300, w: 100, h: 100 }, [{ x: 105, y: 0, w: 10, h: 10 }], desk).x, 0, "the nearest line wins");
});

test("desk: a resized window snaps only the edges being dragged", () => {
  const r = { x: 100, y: 100, w: 300, h: 200 };
  assertEqual(snapResize({ ...r, w: 896 }, "e", [], desk), { x: 100, y: 100, w: 900, h: 200 }, "east to the desktop's edge");
  assertEqual(snapResize({ x: 4, y: 100, w: 396, h: 200 }, "w", [], desk), { x: 0, y: 100, w: 400, h: 200 }, "west: the right edge stays");
  assertEqual(snapResize({ x: 100, y: 5, w: 300, h: 295 }, "nw", [], desk), { x: 100, y: 0, w: 300, h: 300 }, "north");
  assertEqual(snapResize({ ...r, w: 896 }, "s", [], desk), { ...r, w: 896 }, "east not dragged: no snap");
});

test("desk: fractions of the desktop and back", () => {
  const r = { x: 250, y: 150, w: 500, h: 300 };
  assertEqual(toFractions(r, desk), { x: 0.25, y: 0.25, w: 0.5, h: 0.5 }, "fractions");
  assertEqual(fromFractions(toFractions(r, desk), desk), r, "round trip");
  assertEqual(fromFractions({ x: 0.5, y: 0.5, w: 0.5, h: 0.5 }, { w: 2000, h: 1000 }), { x: 1000, y: 500, w: 1000, h: 500 }, "a bigger desktop");
});

test("desk: tiling fills the desktop row by row", () => {
  assertEqual(tile(0, desk), [], "none");
  assertEqual(tile(1, desk), [{ x: 0, y: 0, w: 1000, h: 600 }], "one");
  assertEqual(tile(3, { w: 900, h: 600 }), [
    { x: 0, y: 0, w: 450, h: 300 }, { x: 450, y: 0, w: 450, h: 300 }, { x: 0, y: 300, w: 900, h: 300 },
  ], "three: two columns, the last row shared");
  assertEqual(tile(4, desk).length, 4, "four");
});

test("desk: raising a window puts it on top", () => {
  assertEqual(raise([1, 2, 3], 1), [2, 3, 1], "raised");
  assertEqual(raise([1, 2], 3), [1, 2, 3], "a new one");
});

test("desk: layouts round-trip and bad ones are dropped", () => {
  const windows = [{ kind: "editor", state: {}, rect: { x: 0, y: 0, w: 0.5, h: 1 }, rolled: false, minimized: false, detached: false }];
  assertEqual(parseLayout(serializeLayout(windows)), windows, "round trip");
  assertEqual(parseLayout("{"), null, "not JSON");
  assertEqual(parseLayout(JSON.stringify({ version: 2, windows })), null, "another version");
  assertEqual(parseLayout(JSON.stringify({ version: 1, windows: [{ rect: windows[0].rect }] })), null, "no kind");
  assertEqual(parseLayout(JSON.stringify({ version: 1, windows: [{ kind: "x", rect: { x: 0, y: 0, w: "a", h: 1 } }] })), null, "a bad rectangle");
  assertEqual(parseLayout(JSON.stringify({ version: 1, windows: [{ kind: "x", rect: { x: 0, y: 0, w: 1, h: 1 } }] }))[0],
    { kind: "x", state: {}, rect: { x: 0, y: 0, w: 1, h: 1 }, rolled: false, minimized: false, detached: false }, "defaults");
});

test("desk: the bus calls listeners until their signal aborts, and one failing doesn't stop the others", () => {
  const bus = createBus(), got = [], ac = new AbortController();
  bus.on("x", (v) => got.push("a" + v), ac.signal);
  bus.on("x", () => { throw new Error("boom"); });
  bus.on("x", (v) => got.push("b" + v));
  const error = console.error;
  console.error = () => {};
  try {
    bus.emit("x", 1);
    ac.abort();
    bus.emit("x", 2);
  } finally {
    console.error = error;
  }
  assertEqual(got, ["a1", "b1", "b2"], "calls");
  bus.on("y", () => got.push("never"), ac.signal);
  bus.emit("y");
  assertEqual(got.length, 3, "an aborted signal adds nothing");
});

const overlap = (a, b) => Math.max(0, Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x)) * Math.max(0, Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y));

test("desk: the default layouts fill the desktop without overlapping", () => {
  for (const mode of ["edit", "psx", "md"]) {
    const list = defaultLayout(mode);
    assert(list.some((w) => w.kind === "editor"), mode + ": an editor");
    assert(list.some((w) => w.kind === "output"), mode + ": an output");
    assertEqual(parseLayout(serializeLayout(list)), list, mode + ": parses");
    for (const w of list) {
      const r = w.rect;
      assert(r.x >= 0 && r.y >= 0 && r.x + r.w <= 1 + 1e-9 && r.y + r.h <= 1 + 1e-9, `${mode}: ${w.kind} inside the desktop`);
    }
    const shown = list.filter((w) => !w.minimized);
    for (let i = 0; i < shown.length; i++) for (let j = i + 1; j < shown.length; j++) {
      assert(overlap(shown[i].rect, shown[j].rect) < 1e-9, `${mode}: ${shown[i].kind} and ${shown[j].kind} overlap`);
    }
  }
  assertEqual(MODE_OF, { psx: "psx", genesis: "md" }, "modes of the targets");
  assert(defaultLayout("psx").some((w) => w.kind === "timeline"), "a timeline when debugging");
  assert(defaultLayout("nothing") !== DEFAULTS.edit && defaultLayout("nothing")[0].kind === "editor", "an unknown mode edits, on a copy");
});

test("desk: layouts are kept per mode, and a stored one that doesn't parse is the default", () => {
  const store = new Map();
  const storage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
  assertEqual(layoutKey("psx"), "necro.layout.psx", "key");
  assertEqual(loadLayout(storage, "psx"), defaultLayout("psx"), "nothing stored");
  const mine = [{ kind: "editor", state: {}, rect: { x: 0.1, y: 0.1, w: 0.3, h: 0.3 }, rolled: true, minimized: false, detached: false }];
  saveLayout(storage, "psx", mine);
  assertEqual(loadLayout(storage, "psx"), mine, "stored");
  assertEqual(loadLayout(storage, "edit"), defaultLayout("edit"), "another mode");
  store.set("necro.layout.md", "garbage");
  assertEqual(loadLayout(storage, "md"), defaultLayout("md"), "garbage");
  const full = { getItem: () => { throw new Error("denied"); }, setItem: () => { throw new Error("full"); } };
  saveLayout(full, "edit", mine);
  assertEqual(loadLayout(full, "edit"), defaultLayout("edit"), "storage refusing");
});
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `node tools/web/run_tests.mjs desk`
Expected: FAIL, the import of `web/desk/geometry.js` fails (module not found).

- [ ] **Step 3: Write `web/desk/geometry.js`**

```js
// Window geometry for the playground's desktop (web/desk/desktop.js): snapping, keeping a window
// reachable, layouts as fractions of the desktop, tiling and the order windows are stacked in.
// No DOM: a rectangle is { x, y, w, h } in CSS pixels, the desktop { w, h }.

/** How near, in pixels, an edge must come to another to snap to it. */
export const SNAP = 8;
export const MIN_W = 200, MIN_H = 60;
/** The height of a window's title bar: it stays on the desktop however far the window is dragged. */
export const TITLE_H = 26;
/** How much of a window's width stays on the desktop. */
export const KEEP_W = 80;

/** r with at least the minimum size and its title bar on the desktop. */
export function clampRect(r, desk) {
  const w = Math.max(MIN_W, Math.round(r.w)), h = Math.max(MIN_H, Math.round(r.h));
  const x = Math.min(Math.max(Math.round(r.x), KEEP_W - w), desk.w - KEEP_W);
  const y = Math.min(Math.max(Math.round(r.y), 0), Math.max(0, desk.h - TITLE_H));
  return { x, y, w, h };
}

/** The lines edges snap to along one axis: the desktop's two edges and each other window's two. */
function lines(others, desk, axis) {
  const [p, s, total] = axis === "x" ? ["x", "w", desk.w] : ["y", "h", desk.h];
  const out = [0, total];
  for (const o of others) out.push(o[p], o[p] + o[s]);
  return out;
}

/** The smallest shift, at most d, that puts one of `edges` on one of `targets`; 0 if there is none. */
function nearest(edges, targets, d) {
  let best = 0, bestAbs = Infinity;
  for (const e of edges) for (const t of targets) {
    const k = t - e;
    if (Math.abs(k) < bestAbs) { best = k; bestAbs = Math.abs(k); }
  }
  return bestAbs <= d ? best : 0;
}

/** A window being moved: shifted so an edge within d pixels of the desktop's or another window's
 * edge lies on it. */
export function snapMove(r, others, desk, d = SNAP) {
  const dx = nearest([r.x, r.x + r.w], lines(others, desk, "x"), d);
  const dy = nearest([r.y, r.y + r.h], lines(others, desk, "y"), d);
  return { ...r, x: r.x + dx, y: r.y + dy };
}

/** A window being resized: the edges being dragged (`edges`, letters of "nsew") snap as snapMove's
 * do; the others stay where they are. */
export function snapResize(r, edges, others, desk, d = SNAP) {
  const out = { ...r }, xs = lines(others, desk, "x"), ys = lines(others, desk, "y");
  if (edges.includes("e")) out.w += nearest([r.x + r.w], xs, d);
  if (edges.includes("w")) { const k = nearest([r.x], xs, d); out.x += k; out.w -= k; }
  if (edges.includes("s")) out.h += nearest([r.y + r.h], ys, d);
  if (edges.includes("n")) { const k = nearest([r.y], ys, d); out.y += k; out.h -= k; }
  return out;
}

/** A rectangle as fractions of the desktop, and back: a layout survives a new screen size. */
export const toFractions = (r, desk) => ({ x: r.x / desk.w, y: r.y / desk.h, w: r.w / desk.w, h: r.h / desk.h });
export const fromFractions = (f, desk) => ({
  x: Math.round(f.x * desk.w), y: Math.round(f.y * desk.h), w: Math.round(f.w * desk.w), h: Math.round(f.h * desk.h),
});

/** n rectangles filling the desktop: as many columns as the square root of n rounded up, row by
 * row, the last row's windows sharing its whole width. */
export function tile(n, desk) {
  if (!n) return [];
  const cols = Math.ceil(Math.sqrt(n)), rows = Math.ceil(n / cols), out = [];
  for (let i = 0; i < n; i++) {
    const row = Math.floor(i / cols), col = i - row * cols;
    const inRow = row === rows - 1 ? n - row * cols : cols;
    const x0 = Math.round((col * desk.w) / inRow), x1 = Math.round(((col + 1) * desk.w) / inRow);
    const y0 = Math.round((row * desk.h) / rows), y1 = Math.round(((row + 1) * desk.h) / rows);
    out.push({ x: x0, y: y0, w: x1 - x0, h: y1 - y0 });
  }
  return out;
}

/** The stacking order, bottom first, with `id` on top. */
export const raise = (order, id) => [...order.filter((x) => x !== id), id];

export const LAYOUT_VERSION = 1;

/** A layout as stored: { version, windows }, each window { kind, state, rect (in fractions),
 * rolled, minimized, detached }, bottom first. */
export function serializeLayout(windows) {
  return JSON.stringify({ version: LAYOUT_VERSION, windows });
}

/** The windows of a stored layout, or null when it doesn't parse, has another version, or has a
 * window without a kind or a rectangle of numbers. */
export function parseLayout(text) {
  let v;
  try { v = JSON.parse(text); } catch { return null; }
  if (!v || v.version !== LAYOUT_VERSION || !Array.isArray(v.windows)) return null;
  const isRect = (r) => !!r && ["x", "y", "w", "h"].every((k) => typeof r[k] === "number" && Number.isFinite(r[k]));
  if (!v.windows.every((w) => w && typeof w.kind === "string" && isRect(w.rect))) return null;
  return v.windows.map((w) => ({
    kind: w.kind, state: w.state ?? {}, rect: w.rect, rolled: !!w.rolled, minimized: !!w.minimized, detached: !!w.detached,
  }));
}
```

- [ ] **Step 4: Write `web/desk/bus.js`**

```js
// What the playground's windows hear about: an assembly, the debugger's refresh, a stop... on()
// takes an AbortSignal, so a window's listeners go when it closes. A listener that throws is
// reported and the others still run.

export function createBus() {
  const subs = new Map();
  return {
    on(event, fn, signal) {
      if (signal?.aborted) return;
      if (!subs.has(event)) subs.set(event, new Set());
      subs.get(event).add(fn);
      signal?.addEventListener("abort", () => subs.get(event)?.delete(fn), { once: true });
    },
    emit(event, ...args) {
      for (const fn of [...(subs.get(event) ?? [])]) {
        try { fn(...args); } catch (e) { console.error(e); }
      }
    },
  };
}
```

- [ ] **Step 5: Write `web/desk/layouts.js`**

```js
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
    win("md-vdp", 0.52, 0, 0.48, 0.5),
    win("pad", 0.52, 0.5, 0.24, 0.22),
    win("stop", 0.76, 0.5, 0.24, 0.22),
    win("find", 0, 0.72, 1, 0.08),
    win("timeline", 0, 0.8, 1, 0.2),
  ],
};

/** The mode the debugger of each target uses. */
export const MODE_OF = { psx: "psx", genesis: "md" };

/** A copy of a mode's default layout (editing's for a mode it doesn't know). */
export const defaultLayout = (mode) => structuredClone(DEFAULTS[mode] ?? DEFAULTS.edit);

export const layoutKey = (mode) => "necro.layout." + mode;

/** The mode's stored layout, or its default when there is none, it doesn't parse or storage refuses. */
export function loadLayout(storage, mode) {
  let text = null;
  try { text = storage.getItem(layoutKey(mode)); } catch { /* storage refused */ }
  return (text && parseLayout(text)) || defaultLayout(mode);
}

/** Stores the mode's layout; a full or refusing storage keeps it for this visit only. */
export function saveLayout(storage, mode, windows) {
  try { storage.setItem(layoutKey(mode), serializeLayout(windows)); } catch { /* storage full or refused */ }
}
```

- [ ] **Step 6: Run the tests to see them pass**

Run: `node tools/web/run_tests.mjs desk`
Expected: every `desk:` test passes.

Run: `node tools/web/run_tests.mjs`
Expected: every test passes (the existing ones are unchanged).

- [ ] **Step 7: Commit**

```bash
git add web/desk tools/web/tests/desk.test.mjs
git commit -m "Lay the ground for the playground's desktop: window geometry with snapping, an event bus, and default layouts per mode kept in the browser's storage"
```

---

### Task 2: Windows, the desktop, and the editor and output in windows

**Files:**
- Create: `web/desk/window.js`, `web/desk/desktop.js`, `web/app.js`, `web/panels/index.js`, `web/panels/editor.js`, `web/panels/output.js`, `web/panels/legacy-debugger.js`
- Modify: `web/index.html` (markup and styles; the inline script moves to `web/app.js`), `web/debugger.js:81-86,389-392` (nothing else)
- Test: `tools/web/tests/desk.test.mjs` (add two tests)

**Interfaces:**
- Consumes: Task 1's `geometry.js`, `bus.js`, `layouts.js`.
- Produces: `createWindow(doc, opts)` (window.js) and `createDesktop({ root, taskbar, panels, context, storage, toast })` (desktop.js) returning `{ open(kind, state = {}, opts = {}), close(id), focus(id), minimize(id), restore(id), roll(id), find(kind) → ids, api(kind) → the mounted panel's object, start(mode = "edit"), get mode }`. `open`'s `opts`: `{ rect, rolled, minimized, reuse }` (rect in pixels). `PANELS` (panels/index.js). The editor panel's object: `{ ta, hl, setBars(bars), reveal(line), caretLine(), setReadOnly(on), resized(), state() }`. The output panel's object: `{ $(id), state() }`.

- [ ] **Step 1: Write the failing tests**

Append to `tools/web/tests/desk.test.mjs`:

```js
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { PANELS } from "../../../web/panels/index.js";

const web = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "web");

test("desk: nothing in web/desk or web/panels uses the global document or window", () => {
  const bad = [];
  for (const dir of ["desk", "panels"]) {
    for (const f of readdirSync(join(web, dir)).filter((f) => f.endsWith(".js"))) {
      readFileSync(join(web, dir, f), "utf8").split("\n").forEach((line, i) => {
        const t = line.trim();
        if (t.startsWith("//") || t.startsWith("*") || t.startsWith("/*")) return;
        if (/(^|[^.\w$])(document|window)\s*[.[(]/.test(line)) bad.push(`${dir}/${f}:${i + 1}: ${line.trim()}`);
      });
    }
  }
  assertEqual(bad, [], "uses of the global document or window");
});

test("desk: every panel is registered under its kind and has what a window needs", () => {
  for (const [kind, p] of Object.entries(PANELS)) {
    assertEqual(p.kind, kind, "kind");
    assert(typeof p.title === "string" && p.title, kind + ": a title");
    assert(typeof p.mount === "function", kind + ": mount");
    assert(Array.isArray(p.modes) && p.modes.length, kind + ": modes");
    assert(p.modes.every((m) => ["edit", "psx", "md"].includes(m)), kind + ": known modes");
  }
  for (const kind of ["editor", "output"]) {
    assertEqual(PANELS[kind].closable, false, kind + " can't be closed");
    assertEqual(PANELS[kind].modes, ["edit", "psx", "md"], kind + " in every mode");
  }
  for (const w of defaultLayout("edit")) assert(PANELS[w.kind], "edit layout: " + w.kind);
});
```

- [ ] **Step 2: Run them to see them fail**

Run: `node tools/web/run_tests.mjs desk`
Expected: FAIL, `web/panels/index.js` is not found.

- [ ] **Step 3: Write `web/desk/window.js`**

```js
// A window of the playground's desktop: a title bar (roll up, minimize, detach, close), a body the
// panel builds into, and edges and corners to resize it by. It knows nothing of other windows:
// desktop.js places, snaps and stacks it through the callbacks.

const EDGES = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];

/** A window in `doc`. `opts`: { title, closable, onFocus(), onRoll(), onMinimize(), onDetach(),
 * onClose(), onDrag(rect, edges) → the rect to use, onDragEnd() }; `edges` is "" for a move. */
export function createWindow(doc, opts) {
  const el = doc.createElement("section");
  el.className = "win";
  el.innerHTML = `<header class="win-title"><span class="win-name"></span>`
    + `<button class="win-roll" title="Roll up (or double-click the title)">▴</button>`
    + `<button class="win-min" title="Minimize">▁</button>`
    + `<button class="win-detach" title="Detach into its own browser window" hidden>⧉</button>`
    + `<button class="win-close" title="Close">×</button></header><div class="win-body"></div>`
    + EDGES.map((e) => `<div class="win-edge win-${e}" data-edge="${e}"></div>`).join("");
  const q = (s) => el.querySelector(s);
  const title = q(".win-title"), name = q(".win-name"), body = q(".win-body");
  name.textContent = opts.title;
  q(".win-close").hidden = opts.closable === false;
  let rect = { x: 0, y: 0, w: 300, h: 200 };

  function place(r) {
    rect = r;
    Object.assign(el.style, { left: r.x + "px", top: r.y + "px", width: r.w + "px", height: r.h + "px" });
  }

  el.addEventListener("pointerdown", () => opts.onFocus?.(), true);
  q(".win-roll").onclick = () => opts.onRoll?.();
  q(".win-min").onclick = () => opts.onMinimize?.();
  q(".win-detach").onclick = () => opts.onDetach?.();
  q(".win-close").onclick = () => opts.onClose?.();
  title.addEventListener("dblclick", (e) => { if (!e.target.closest("button")) opts.onRoll?.(); });

  // the title bar moves the window, an edge or a corner resizes it; the pointer is captured, so
  // the drag goes on outside the window
  function drag(e, edges) {
    if (e.button !== 0) return;
    e.preventDefault();
    const handle = e.currentTarget, x0 = e.clientX, y0 = e.clientY, r0 = { ...rect };
    handle.setPointerCapture(e.pointerId);
    el.classList.add("dragging");
    const move = (ev) => {
      const dx = ev.clientX - x0, dy = ev.clientY - y0, r = { ...r0 };
      if (!edges) { r.x += dx; r.y += dy; }
      if (edges.includes("e")) r.w += dx;
      if (edges.includes("s")) r.h += dy;
      if (edges.includes("w")) { r.x += dx; r.w -= dx; }
      if (edges.includes("n")) { r.y += dy; r.h -= dy; }
      place(opts.onDrag ? opts.onDrag(r, edges) : r);
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      el.classList.remove("dragging");
      opts.onDragEnd?.();
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  }
  title.addEventListener("pointerdown", (e) => { if (!e.target.closest("button")) drag(e, ""); });
  for (const h of el.querySelectorAll(".win-edge")) h.addEventListener("pointerdown", (e) => drag(e, h.dataset.edge));

  return {
    el, body,
    get rect() { return rect; },
    get title() { return name.textContent; },
    place,
    setTitle(text) { name.textContent = text; },
    setRolled(on) { el.classList.toggle("rolled", on); q(".win-roll").textContent = on ? "▾" : "▴"; },
    setHidden(on) { el.hidden = on; },
    setZ(z) { el.style.zIndex = String(z); },
    setActive(on) { el.classList.toggle("active", on); },
    /** Shows the detach button (Task 8 turns detaching on). */
    setDetachable(on) { q(".win-detach").hidden = !on; },
  };
}
```

- [ ] **Step 4: Write `web/desk/desktop.js`**

```js
// The playground's desktop: its windows, how they stack, and the taskbar. A window shows one panel
// (web/panels/): open(kind, state) builds a window, mounts the panel into its body and lists it in
// the taskbar. Each window gets a ResizeObserver from the document its body is in, which tells the
// panel (at most once a frame) that its body changed size.

import { clampRect, snapMove, snapResize, raise, fromFractions } from "./geometry.js";
import { createWindow } from "./window.js";
import { defaultLayout } from "./layouts.js";

let nextId = 1;

/** `root`: the desktop element; `taskbar`: the taskbar's element; `panels`: kind → panel module;
 * `context({ id, kind, state, signal, setTitle, close })` → the ctx a panel is mounted with;
 * `storage`: localStorage or a stand-in; `toast(text)`: a short message to the user. */
export function createDesktop({ root, taskbar, panels, context, storage, toast = () => {} }) {
  const doc = root.ownerDocument;
  const wins = new Map(); // id -> { id, kind, frame, mounted, ac, state, rolled, minimized, detached, popup, observer }
  let order = []; // ids, bottom first
  let mode = "edit";

  const deskSize = () => ({ w: root.clientWidth || 1, h: root.clientHeight || 1 });
  const shown = (w) => !w.minimized && !w.detached;
  const others = (id) => [...wins.values()].filter((w) => w.id !== id && shown(w)).map((w) => w.frame.rect);

  // a new window without a place: down and to the right of the last, from the top left
  function cascade() {
    const d = deskSize(), k = wins.size % 8;
    return { x: 40 + 28 * k, y: 20 + 28 * k, w: Math.min(640, d.w * 0.6), h: Math.min(480, d.h * 0.7) };
  }

  function observe(w) {
    w.observer?.disconnect();
    const target = w.frame.body, view = target.ownerDocument.defaultView;
    let pending = false;
    w.observer = new view.ResizeObserver(() => {
      if (pending) return;
      pending = true;
      view.requestAnimationFrame(() => {
        pending = false;
        try { w.mounted?.resized?.(); } catch (e) { console.error(e); }
      });
    });
    w.observer.observe(target);
  }

  function open(kind, state = {}, { rect = null, rolled = false, minimized = false, reuse = false } = {}) {
    const panel = panels[kind];
    if (!panel) return null;
    if (!panel.multi || reuse) {
      const had = [...wins.values()].filter((w) => w.kind === kind).pop();
      if (had) {
        if (reuse) had.mounted?.show?.(state);
        restore(had.id);
        return had.id;
      }
    }
    const id = nextId++;
    const w = { id, kind, state, rolled, minimized, detached: false, popup: null, ac: new AbortController(), mounted: {} };
    w.frame = createWindow(doc, {
      title: panel.title,
      closable: panel.closable !== false,
      onFocus: () => focus(id),
      onRoll: () => roll(id),
      onMinimize: () => minimize(id),
      onDetach: () => detach(id),
      onClose: () => close(id),
      onDrag: (r, edges) => {
        const d = deskSize();
        return clampRect(edges ? snapResize(r, edges, others(id), d) : snapMove(r, others(id), d), d);
      },
      onDragEnd: () => changed(),
    });
    wins.set(id, w);
    root.append(w.frame.el);
    w.frame.place(clampRect(rect ?? cascade(), deskSize()));
    w.frame.setRolled(rolled);
    order = raise(order, id);
    try {
      w.mounted = panel.mount(w.frame.body, context({
        id, kind, state, signal: w.ac.signal, setTitle: (t) => w.frame.setTitle(t), close: () => close(id),
      })) ?? {};
    } catch (e) {
      w.frame.body.textContent = `This window failed to open: ${e.message}`;
      console.error(e);
    }
    observe(w);
    redraw();
    changed();
    return id;
  }

  function close(id) {
    const w = wins.get(id);
    if (!w) return;
    wins.delete(id);
    order = order.filter((x) => x !== id);
    w.observer?.disconnect();
    w.ac.abort();
    try { w.mounted?.unmount?.(); } catch (e) { console.error(e); }
    const popup = w.popup;
    w.popup = null;
    popup?.close();
    w.frame.el.remove();
    redraw();
    changed();
  }

  function focus(id) {
    const w = wins.get(id);
    if (!w) return;
    if (order[order.length - 1] !== id) {
      order = raise(order, id);
      redraw();
    }
    if (w.detached) w.popup?.focus();
  }

  function minimize(id) {
    const w = wins.get(id);
    if (!w) return;
    w.minimized = true;
    redraw();
    changed();
  }

  function restore(id) {
    const w = wins.get(id);
    if (!w) return;
    w.minimized = false;
    order = raise(order, id);
    redraw();
    if (w.detached) w.popup?.focus();
    changed();
  }

  function roll(id) {
    const w = wins.get(id);
    if (!w) return;
    w.rolled = !w.rolled;
    w.frame.setRolled(w.rolled);
    changed();
  }

  // Task 8 makes this move the window into its own browser window
  function detach() {}

  // hidden, stacked and highlighted as the order and the windows' states say; the taskbar with them
  function redraw() {
    const top = [...order].reverse().find((id) => shown(wins.get(id)));
    order.forEach((id, i) => {
      const w = wins.get(id);
      w.frame.setZ(i + 1);
      w.frame.setHidden(!shown(w));
      w.frame.setActive(id === top);
    });
    renderTaskbar(top);
  }

  function renderTaskbar(top) {
    const buttons = [...wins.values()].sort((a, b) => a.id - b.id).map((w) => {
      const b = doc.createElement("button");
      b.textContent = (w.detached ? "⧉ " : "") + w.frame.title;
      b.title = w.minimized ? "Restore" : w.detached ? "Bring its browser window forward" : w.id === top ? "Minimize" : "Bring to the front";
      b.classList.toggle("on", w.id === top);
      b.classList.toggle("min", w.minimized);
      b.onclick = () => (w.id === top && !w.minimized ? minimize(w.id) : restore(w.id));
      return b;
    });
    taskbar.replaceChildren(...buttons);
  }

  // Task 3 saves the layout here
  function changed() {}

  /** Opens the windows of a layout (rects in fractions), or moves the open window of the same kind. */
  function applyLayout(list) {
    const d = deskSize();
    for (const item of list) {
      const panel = panels[item.kind];
      if (!panel) continue;
      const rect = fromFractions(item.rect, d);
      const had = !panel.multi && [...wins.values()].find((w) => w.kind === item.kind);
      if (had) {
        had.frame.place(clampRect(rect, d));
        had.rolled = item.rolled;
        had.frame.setRolled(item.rolled);
        had.minimized = item.minimized;
        order = raise(order, had.id);
      } else {
        open(item.kind, item.state, { rect, rolled: item.rolled, minimized: item.minimized });
      }
    }
    redraw();
  }

  /** Opens the mode's layout. */
  function start(m = "edit") {
    mode = m;
    applyLayout(defaultLayout(m));
  }

  return {
    open, close, focus, minimize, restore, roll, start,
    get mode() { return mode; },
    find: (kind) => [...wins.values()].filter((w) => w.kind === kind).map((w) => w.id),
    api: (kind) => [...wins.values()].find((w) => w.kind === kind)?.mounted,
  };
}
```

(`storage` is used from Task 3 on, `toast` from Task 8 on.)

- [ ] **Step 5: Write the editor, output and temporary debugger panels, and the registry**

`web/panels/editor.js`:

```js
// The source editor: a transparent textarea over its coloured copy (the page colours it with
// web/tools/highlight.js), and the debugger's tints behind the lines it is at. There is one, and
// it can't be closed: the page needs its source.

export default {
  kind: "editor",
  title: "Source",
  multi: false,
  closable: false,
  modes: ["edit", "psx", "md"],
  mount(root) {
    root.innerHTML = `<div id="editor"><div id="dbglines"></div><pre id="srchl" aria-hidden="true"></pre>`
      + `<textarea id="src" spellcheck="false" wrap="off" aria-label="Source"></textarea></div>`;
    const ta = root.querySelector("#src"), hl = root.querySelector("#srchl"), lines = root.querySelector("#dbglines");
    let bars = [];
    const metrics = () => {
      const cs = root.ownerDocument.defaultView.getComputedStyle(ta);
      return { lh: parseFloat(cs.lineHeight) || 20, top: parseFloat(cs.paddingTop) || 0 };
    };
    function drawBars() {
      const { lh, top } = metrics();
      lines.innerHTML = bars
        .map(([line, cls]) => `<div class="${cls}" style="top:${top + (line - 1) * lh - ta.scrollTop}px;height:${lh}px"></div>`)
        .join("");
    }
    ta.addEventListener("scroll", () => {
      hl.scrollTop = ta.scrollTop;
      hl.scrollLeft = ta.scrollLeft;
      if (bars.length) drawBars();
    });
    return {
      ta, hl,
      /** The tints behind the text: [[line, class]]. */
      setBars(list) { bars = list; drawBars(); },
      /** Scrolls `line` into view, a third of the way down, if it isn't. */
      reveal(line) {
        const { lh, top } = metrics(), y = top + (line - 1) * lh;
        if (y >= ta.scrollTop && y + lh <= ta.scrollTop + ta.clientHeight) return;
        ta.scrollTop = Math.max(0, y - ta.clientHeight / 3);
        hl.scrollTop = ta.scrollTop;
        drawBars();
      },
      caretLine: () => ta.value.slice(0, ta.selectionStart).split("\n").length,
      setReadOnly(on) { ta.readOnly = on; },
      resized: () => { if (bars.length) drawBars(); },
      state: () => ({}),
    };
  },
};
```

`web/panels/output.js`:

```js
// The assembler's output: the status line, Hex or Listing, the project files, the diagnostics and
// the hex dump or listing. The page (web/app.js) fills it in; there is one, and it can't be closed.

export default {
  kind: "output",
  title: "Output",
  multi: false,
  closable: false,
  modes: ["edit", "psx", "md"],
  mount(root) {
    root.innerHTML = `<div id="right"><div id="status">loading…</div>`
      + `<div id="outbar"><button id="viewhex" class="on">Hex</button>`
      + `<button id="viewlist" title="Address, bytes and cycles of every line; select lines in the editor to add their cycles up">Listing</button>`
      + `<span id="selcycles"></span></div><div id="files"></div><ul id="diags"></ul><pre id="out"></pre></div>`;
    return { $: (id) => root.querySelector("#" + id), state: () => ({}) };
  },
};
```

`web/panels/legacy-debugger.js` (removed in Task 6): copy the markup of `web/index.html` lines 204–271 (the `<section id="dbg" hidden>` element, whole) and line 273 (the `<div id="dbgtl" hidden>` element) into the template string, in that order, inside `<div class="legacy-dbg">…</div>`:

```js
// The debugger as it was before windows (web/debugger.js's openDebugger fills it in by id), in one
// window, until its panels have windows of their own. Closing the window closes the debugger.

import { closeDebugger } from "../debugger.js";

export default {
  kind: "legacy-debugger",
  title: "Debugger",
  multi: false,
  modes: ["edit"],
  mount(root) {
    root.innerHTML = `<div class="legacy-dbg">
      <!-- web/index.html lines 204-271 (section#dbg) and 273 (div#dbgtl), copied as they are -->
    </div>`;
    return { unmount: () => closeDebugger(), state: () => ({}) };
  },
};
```

Replace the HTML comment with the copied markup. Then delete those lines from `index.html` (Step 7 rewrites its body anyway).

`web/panels/index.js`:

```js
// Every kind of window the playground can open, by kind (see web/desk/desktop.js).

import editor from "./editor.js";
import output from "./output.js";
import legacyDebugger from "./legacy-debugger.js";

export const PANELS = Object.fromEntries([editor, output, legacyDebugger].map((p) => [p.kind, p]));
```

- [ ] **Step 6: Let `openDebugger` live in a window**

In `web/debugger.js`, `openDebugger` toggles `body.debugging`, which hides `#right` (the output). Keep that out of the desktop: delete line 373 (`document.body.classList.remove("debugging");`) and line 389 (`document.body.classList.add("debugging");`). Nothing else in `debugger.js` changes in this task.

- [ ] **Step 7: Rewrite `web/index.html` as the desktop's shell**

Replace `<body>` … `</body>` (lines 181–821) with:

```html
<body>
<nav id="menubar">
  <img src="logo.svg" alt="">
  <h1>necroassembler</h1>
  <select id="target" aria-label="Target"></select>
  <select id="example" aria-label="Examples" title="Load an example program: one for each feature of every platform"><option value="">Examples…</option></select>
  <button id="run" class="primary" disabled>Assemble</button>
  <button id="debug" disabled title="Run the program in the cycle-level debugger (PlayStation and Mega Drive)">Debug</button>
  <button id="download" disabled>Download</button>
  <button id="tools" disabled>Tools ▾</button>
  <button id="reference" title="Instructions, cycle counts, memory maps and registers of the current target. In the editor, Ctrl+click a word or press F1 to look it up.">Reference</button>
  <button id="windows">Windows ▾</button>
  <span id="dbgbar" hidden></span>
  <div class="spacer"></div>
  <a id="repo" href="https://github.com/rdeioris/necroassembler" target="_blank" rel="noopener" title="Source code on GitHub"><!-- the <svg> of the old header's #repo link, as it is -->GitHub</a>
</nav>
<main id="desktop"></main>
<footer id="taskbar"></footer>
<div id="toolmenu" class="menu" hidden></div>
<div id="winmenu" class="menu" hidden></div>
<div id="toolwin" hidden><header><h1 id="tooltitle"></h1><span class="tag" id="tooldesc"></span><div class="spacer"></div><button id="toolclose">Close</button></header><div id="toolbody"></div></div>
<div id="toast"></div>
<script type="module" src="app.js"></script>
</body>
```

Copy the `<svg>…</svg>` of the old `#repo` link (line 193) where the comment is. `#toolwin` stays until Task 4.

In the `<style>` block:

- Replace the `header …` rules (lines 12, 14–17) with:

```css
  #menubar { display:flex; flex-wrap:wrap; align-items:center; gap:8px; padding:6px 12px; border-bottom:1px solid var(--line); flex:none; }
  #menubar img { width:28px; height:28px; image-rendering:pixelated; }
  #menubar h1 { font-size:15px; margin:0 8px 0 0; font-weight:600; }
  #menubar .spacer, #toolwin .spacer { flex:1; }
  #toolwin > header { display:flex; align-items:center; gap:12px; padding:8px 14px; border-bottom:1px solid var(--line); }
  #toolwin h1 { font-size:16px; margin:0; } #toolwin .tag { color:var(--dim); font-size:12px; }
```

- Replace `main { … }` (line 24) and `#editor { … }` (line 27) with:

```css
  #desktop { flex:1; position:relative; overflow:hidden; min-height:0; }
  #editor { position:absolute; inset:0; overflow:hidden; background:var(--bg); }
```

- Replace `#right { … }` (line 36) with `#right { position:absolute; inset:0; display:flex; flex-direction:column; min-height:0; }`.
- Replace the `#toolmenu` rules (lines 52–57) with the same rules for `.menu` (`#toolmenu` → `.menu`, `#toolmenu[hidden]` → `.menu[hidden]`, and so on); keep `top:44px` instead of `52px`.
- Delete lines 112, 121 (`body.debugging …`) and the last rule, line 178 (`@media (max-width: 800px) { main … }`).
- Add `.legacy-dbg { position:absolute; inset:0; display:flex; flex-direction:column; } .legacy-dbg #dbg { flex:1; border-left:0; }`.
- Add the windows' and taskbar's styles:

```css
  /* the desktop's windows (web/desk/window.js) and the taskbar */
  .win { position:absolute; display:flex; flex-direction:column; background:var(--bg); border:1px solid var(--line); border-radius:6px; box-shadow:0 6px 24px #0009; }
  .win[hidden] { display:none; }
  .win.active { border-color:var(--glow); }
  .win-title { display:flex; align-items:center; gap:2px; height:26px; padding:0 4px 0 10px; background:var(--panel); border-bottom:1px solid var(--line); border-radius:6px 6px 0 0; cursor:move; user-select:none; touch-action:none; flex:none; }
  .win-name { flex:1; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; color:var(--dim); }
  .win.active .win-name { color:var(--bone); }
  .win-title button { padding:0 6px; border:0; background:none; color:var(--dim); font-size:12px; line-height:20px; }
  .win-title button:hover { color:var(--glow); }
  .win-title button[hidden] { display:none; }
  .win-body { flex:1; min-height:0; overflow:auto; position:relative; }
  .win.rolled { height:28px !important; }
  .win.rolled .win-body, .win.rolled .win-edge { display:none; }
  .win.dragging { opacity:.92; }
  .win-edge { position:absolute; z-index:1; touch-action:none; }
  .win-n, .win-s { left:8px; right:8px; height:6px; cursor:ns-resize; } .win-n { top:-3px; } .win-s { bottom:-3px; }
  .win-e, .win-w { top:8px; bottom:8px; width:6px; cursor:ew-resize; } .win-e { right:-3px; } .win-w { left:-3px; }
  .win-ne, .win-nw, .win-se, .win-sw { width:12px; height:12px; }
  .win-ne { top:-4px; right:-4px; cursor:nesw-resize; } .win-sw { bottom:-4px; left:-4px; cursor:nesw-resize; }
  .win-nw { top:-4px; left:-4px; cursor:nwse-resize; } .win-se { bottom:-4px; right:-4px; cursor:nwse-resize; }
  #taskbar { display:flex; gap:4px; padding:3px 8px; border-top:1px solid var(--line); background:var(--panel); overflow-x:auto; flex:none; min-height:28px; }
  #taskbar button { padding:1px 10px; font-size:12px; white-space:nowrap; }
  #taskbar button.on { border-color:var(--glow); color:var(--glow); }
  #taskbar button.min { color:var(--dim); font-style:italic; }
```

- [ ] **Step 8: Move the page script into `web/app.js`**

Create `web/app.js` from the old inline script (the old `index.html` lines 278–819, the code between `<script type="module">` and `</script>`), with these changes and nothing else:

1. Imports: the same, but with `./` paths unchanged (app.js sits beside index.html), plus:

```js
import { createDesktop } from "./desk/desktop.js";
import { createBus } from "./desk/bus.js";
import { PANELS } from "./panels/index.js";
```

2. After `const files = new Map();` add the desktop, which opens the editor and output windows before anything touches them:

```js
// ------------------------------------------------------------------------------ the desktop
// Every panel is a window (web/desk/desktop.js, web/panels/). The editor and the output are always
// open: `editor` and `O(id)` reach into them wherever they are.
const bus = createBus();
const app = {
  toolContext: () => toolContext(),
  target: () => $("target").value,
  toast: (msg) => toast(msg),
  jumpTo: (line, column) => jumpTo(line, column),
};
function panelContext({ id, kind, state, signal, setTitle, close }) {
  return {
    id, kind, state, signal, setTitle, close, app,
    on: (event, fn) => bus.on(event, fn, signal),
    open: (k, s, o) => desktop.open(k, s, o),
    session: () => null,
  };
}
const desktop = createDesktop({
  root: $("desktop"), taskbar: $("taskbar"), panels: PANELS, context: panelContext, storage: localStorage,
  toast: (msg) => toast(msg),
});
desktop.start("edit");
desktop.open("editor");
desktop.open("output");
const editor = desktop.api("editor");
const O = (id) => desktop.api("output").$(id);
```

3. Every `$("src")` becomes `editor.ta`, every `$("srchl")` becomes `editor.hl`. Every `$(…)` of an element of the output window becomes `O(…)`: `status`, `outbar`, `viewhex`, `viewlist`, `selcycles`, `files`, `diags`, `out`. The menu bar's elements (`target`, `example`, `run`, `debug`, `download`, `tools`, `reference`, `toast`, `toolmenu`, `toolwin`, `tooltitle`, `tooldesc`, `toolbody`, `toolclose`) keep `$`.

4. The debugger opens in its temporary window. Replace the old `$("debug").onclick` (old lines 798–802) with:

```js
$("debug").onclick = async () => {
  run();
  if (!lastResult?.ok) return;
  desktop.open("legacy-debugger");
  try {
    await openDebugger({ Debugger, $, exe: lastResult.bytes, listing: lastResult.listing, target: $("target").value });
    $("dbgclose").onclick = stopDebugging;
  } catch (e) {
    toast(String(e));
  }
};
/** Closes the debugger and its window. */
function stopDebugging() {
  for (const id of desktop.find("legacy-debugger")) desktop.close(id);
}
```

and in `$("target").onchange` and `$("example").onchange` replace `closeDebugger();` with `stopDebugging();`. Remove `closeDebugger` from the import of `./debugger.js`.

5. The Windows menu, after `showToolMenu`:

```js
/** The Windows menu: the windows the current mode can open. */
function showWindowMenu() {
  const menu = $("winmenu");
  if (!menu.hidden) { menu.hidden = true; return; }
  menu.replaceChildren();
  for (const p of Object.values(PANELS)) {
    if (!p.modes.includes(desktop.mode) || p.kind === "legacy-debugger") continue;
    const b = document.createElement("button");
    b.textContent = p.title;
    b.onclick = () => { menu.hidden = true; desktop.open(p.kind); };
    menu.append(b);
  }
  menu.style.left = $("windows").offsetLeft + "px";
  menu.hidden = false;
}
$("windows").onclick = showWindowMenu;
```

and the mousedown handler that hides menus becomes:

```js
document.addEventListener("mousedown", (e) => {
  if (!$("toolmenu").hidden && !e.target.closest("#toolmenu, #tools")) $("toolmenu").hidden = true;
  if (!$("winmenu").hidden && !e.target.closest("#winmenu, #windows")) $("winmenu").hidden = true;
});
```

6. The `$("src").addEventListener("scroll", …)` line (old 783) goes: the editor panel keeps its copy in step itself.

In the browser the editor and output windows replace the two columns; nothing else about assembling, examples, files, tools or the reference changes.

- [ ] **Step 9: Run the tests**

Run: `node tools/web/run_tests.mjs`
Expected: every test passes, the two new `desk:` tests among them.

- [ ] **Step 10: Check it in the browser**

Serve `web/` and open it. Check, and fix anything that fails before committing:
- The Source and Output windows fill the desktop side by side; an example loads, assembles, and Hex/Listing switch.
- Dragging a title bar moves a window; it snaps to the desktop's edges and to the other window within 8 px, and can't leave the desktop beyond its title bar.
- Every edge and corner resizes; double-click on a title bar rolls it up and back; ▁ minimizes it and its taskbar button restores it; clicking a window brings it to the front.
- Neither window has a close button.
- Windows ▾ lists Source and Output and brings each to the front.
- Tools ▾ and Reference still open in the old overlay.
- Debug on `examples/psx` and on a Mega Drive example opens the Debugger window, which steps and runs as before; its Close button and the window's × both close it, and so does changing the target.

- [ ] **Step 11: Commit**

```bash
git add web/index.html web/app.js web/desk web/panels web/debugger.js tools/web/tests/desk.test.mjs
git commit -m "Put the playground on a desktop: the editor and output are windows that move, snap, resize, roll up and minimize, with a taskbar and a Windows menu, and the page script moves to app.js"
```

---

### Task 3: Layouts per mode, Tile and Reset layout

**Files:**
- Modify: `web/desk/desktop.js`, `web/app.js` (the Windows menu)

**Interfaces:**
- Consumes: `loadLayout`, `saveLayout`, `defaultLayout` (Task 1), the desktop of Task 2.
- Produces: the desktop also returns `setMode(mode)`, `reset()`, `tile()`, `saveNow()`. `start(mode)` now opens the stored layout. Every change of a window (open, close, move, resize, roll, minimize, restore) saves the mode's layout 300 ms later.

- [ ] **Step 1: Save and load layouts in `web/desk/desktop.js`**

Change the imports to:

```js
import { clampRect, snapMove, snapResize, raise, toFractions, fromFractions, tile } from "./geometry.js";
import { createWindow } from "./window.js";
import { defaultLayout, loadLayout, saveLayout } from "./layouts.js";
```

After `let mode = "edit";` add:

```js
  const view = doc.defaultView;
  let quiet = false; // while a layout is being applied: what changes is not the user's
  let saveTimer = 0;
  let lastDesk = null;
```

Replace `function changed() {}` and its comment with:

```js
  // what a window reopens with: the panel's own state if it has one
  function stateOf(w) {
    try { return w.mounted?.state?.() ?? w.state; } catch { return w.state; }
  }

  /** The open windows as a layout, bottom first. */
  function snapshot() {
    const d = deskSize();
    return order.map((id) => wins.get(id)).map((w) => ({
      kind: w.kind, state: stateOf(w), rect: toFractions(w.frame.rect, d),
      rolled: w.rolled, minimized: w.minimized, detached: w.detached,
    }));
  }

  // a window changed: the mode's layout is saved a moment later, once for a burst of changes
  function changed() {
    if (quiet) return;
    view.clearTimeout(saveTimer);
    saveTimer = view.setTimeout(saveNow, 300);
  }

  function saveNow() {
    view.clearTimeout(saveTimer);
    if (!quiet) saveLayout(storage, mode, snapshot());
  }
```

Replace `start` with:

```js
  /** Opens the mode's stored layout (or its default). */
  function start(m = "edit") {
    mode = m;
    quiet = true;
    try { applyLayout(loadLayout(storage, m)); } finally { quiet = false; }
    lastDesk = deskSize();
  }

  /** Saves this mode's layout, closes the windows that don't belong to the next, and opens the
   * next's: the windows both have (the editor, the output, tools) stay open and move. */
  function setMode(next) {
    if (next === mode) return;
    saveNow();
    quiet = true;
    try {
      mode = next;
      for (const w of [...wins.values()]) if (!panels[w.kind].modes.includes(next)) close(w.id);
      applyLayout(loadLayout(storage, next));
    } finally {
      quiet = false;
    }
  }

  /** The mode's default layout: its windows go back to their places, missing ones open, and the
   * others (tools, a second memory window…) stay where they are. */
  function reset() {
    quiet = true;
    try { applyLayout(defaultLayout(mode)); } finally { quiet = false; }
    saveNow();
  }

  /** The windows that are shown, rolled down, in a grid over the whole desktop. */
  function tileAll() {
    const d = deskSize(), ids = order.filter((id) => shown(wins.get(id))), rects = tile(ids.length, d);
    ids.forEach((id, i) => {
      const w = wins.get(id);
      w.rolled = false;
      w.frame.setRolled(false);
      w.frame.place(clampRect(rects[i], d));
    });
    changed();
  }

  // a new size of the page keeps every window where it was, in proportion
  view.addEventListener("resize", () => {
    const d = deskSize();
    if (lastDesk && (d.w !== lastDesk.w || d.h !== lastDesk.h)) {
      for (const w of wins.values()) w.frame.place(clampRect(fromFractions(toFractions(w.frame.rect, lastDesk), d), d));
      changed();
    }
    lastDesk = d;
  });
  view.addEventListener("pagehide", saveNow);
```

and the returned object becomes:

```js
  return {
    open, close, focus, minimize, restore, roll, start, setMode, reset, tile: tileAll, saveNow,
    get mode() { return mode; },
    find: (kind) => [...wins.values()].filter((w) => w.kind === kind).map((w) => w.id),
    api: (kind) => [...wins.values()].find((w) => w.kind === kind)?.mounted,
  };
```

- [ ] **Step 2: Tile and Reset layout in the Windows menu (`web/app.js`)**

In `showWindowMenu`, after the loop that adds the windows, add:

```js
  const sep = document.createElement("div");
  sep.className = "sep";
  const tileB = document.createElement("button");
  tileB.textContent = "Tile";
  tileB.title = "Arrange the windows in a grid over the desktop";
  tileB.onclick = () => { menu.hidden = true; desktop.tile(); };
  const resetB = document.createElement("button");
  resetB.textContent = "Reset layout";
  resetB.title = "Put this mode's windows back where they start";
  resetB.onclick = () => { menu.hidden = true; desktop.reset(); };
  menu.append(sep, tileB, resetB);
```

and in `index.html`'s styles add `.menu .sep { border-top:1px solid var(--line); margin:4px 0; }`.

- [ ] **Step 3: Run the tests**

Run: `node tools/web/run_tests.mjs`
Expected: every test passes.

- [ ] **Step 4: Check it in the browser**

- Move and resize Source and Output, roll one up, reload: they come back as they were. `localStorage.getItem("necro.layout.edit")` (in the console) holds a `version: 1` layout.
- Windows ▾ → Tile puts them side by side over the whole desktop; Reset layout puts them back half and half.
- Resize the browser window: the windows keep their proportions.
- Put garbage in `localStorage["necro.layout.edit"]` and reload: the default layout opens.

- [ ] **Step 5: Commit**

```bash
git add web/desk/desktop.js web/app.js web/index.html
git commit -m "Remember the playground's window layout per mode, and add Tile and Reset layout to the Windows menu"
```

---

### Task 4: Tools and the Reference open in windows

**Files:**
- Create: `web/panels/tool.js`, `web/panels/reference.js`
- Modify: `web/panels/index.js`, `web/app.js`, `web/index.html`
- Test: `tools/web/tests/desk.test.mjs` (extend the registry test)

**Interfaces:**
- Consumes: the panel contract; `ctx.app.toolContext()`, `ctx.app.target()`, `ctx.app.referenceIndex()` (added here: a promise of `web/reference/index.json`, or null, fetched once).
- Produces: kinds `tool` (state `{ id }`) and `reference` (state `{ doc, word }`; `show({ word })` looks a word up in an open one).

- [ ] **Step 1: Extend the registry test**

In `desk: every panel is registered…`, add before the loop over `defaultLayout("edit")`:

```js
  for (const kind of ["tool", "reference"]) {
    assert(PANELS[kind], kind + " is registered");
    assertEqual(PANELS[kind].multi, true, kind + " can be opened more than once");
    assertEqual(PANELS[kind].modes, ["edit", "psx", "md"], kind + " in every mode");
  }
```

Run: `node tools/web/run_tests.mjs desk`
Expected: FAIL, `tool is registered`.

- [ ] **Step 2: Write `web/panels/tool.js`**

```js
// A tool (web/tools/) in a window: it builds into the window's body as it did into the old overlay,
// with the page's context, and its cleanup runs when the window closes. Several tools, and the
// same tool twice, can be open at once. A tool reopened by a layout for another target says so.

import { allTools } from "../tools/core.js";

export default {
  kind: "tool",
  title: "Tool",
  multi: true,
  modes: ["edit", "psx", "md"],
  mount(root, ctx) {
    root.classList.add("padded");
    const tool = allTools().find((t) => t.id === ctx.state.id);
    if (!tool) {
      root.textContent = `There is no tool "${ctx.state.id}" any more.`;
      return { state: () => ctx.state };
    }
    ctx.setTitle(tool.name);
    const target = ctx.app.target();
    if (tool.targets !== "*" && !tool.targets.includes(target)) {
      root.textContent = `${tool.name} is for ${tool.targets.join(", ")}, not ${target}.`;
      return { state: () => ({ id: tool.id }) };
    }
    const doc = root.ownerDocument;
    if (tool.description) {
      const p = doc.createElement("p");
      p.className = "t-dim tool-desc";
      p.textContent = tool.description;
      root.append(p);
    }
    const body = doc.createElement("div");
    root.append(body);
    let cleanup = null;
    try {
      cleanup = tool.open({ ...ctx.app.toolContext(), close: ctx.close }, body) || null;
    } catch (e) {
      body.textContent = `This tool failed to open: ${e.message}`;
      console.error(e);
    }
    return {
      unmount() { try { cleanup?.(); } catch (e) { console.error(e); } },
      state: () => ({ id: tool.id }),
    };
  },
};
```

- [ ] **Step 3: Write `web/panels/reference.js`**

The code is `openReference` from `web/app.js` (old `index.html` lines 675–753), made a panel: the window's body is the scroller, the document picked and the word looked up are its state, and an open window can look up another word.

```js
// The hardware reference (docs/reference, copied to web/reference by tools/docs/build.mjs) in a
// window: a document picker, a filter over its tables, and the row of a word looked up from the
// editor lit up with the rows that continue its instruction.

import { render as renderMarkdown } from "../tools/markdown.js";
import { findRow } from "../tools/refsearch.js";

export default {
  kind: "reference",
  title: "Reference",
  multi: true,
  modes: ["edit", "psx", "md"],
  mount(root, ctx) {
    root.classList.add("padded");
    const doc = root.ownerDocument;
    const bar = doc.createElement("div");
    bar.className = "ref-bar";
    const pick = doc.createElement("select");
    pick.setAttribute("aria-label", "Document");
    const find = doc.createElement("input");
    find.type = "text";
    find.placeholder = "Find an instruction or register…";
    const count = doc.createElement("span");
    count.className = "t-dim";
    bar.append(pick, find, count);
    const page = doc.createElement("article");
    page.className = "ref";
    root.replaceChildren(bar, page);
    let current = ctx.state.doc ?? null, where = {};

    const jump = (id) => {
      const el = id && page.querySelector("#" + CSS.escape(id));
      if (el) el.scrollIntoView(); else root.scrollTop = 0;
    };
    async function show(name, section) {
      current = name;
      pick.value = name;
      ctx.setTitle(`Reference · ${name}`);
      const text = await fetch(`reference/${name}.md`).then((r) => (r.ok ? r.text() : null)).catch(() => null);
      page.innerHTML = text ? renderMarkdown(text) : `<p>reference/${name}.md is missing.</p>`;
      filter();
      jump(section);
    }
    // Rows without an instruction name continue the instruction above, so they show and hide with it.
    function filter() {
      const q = find.value.trim().toLowerCase();
      let hits = 0;
      for (const table of page.querySelectorAll("table")) {
        let group = [], any = false, visible = 0;
        const close = () => {
          for (const r of group) r.classList.toggle("hidden", !!q && !any);
          if (any || !q) visible += group.length;
          group = [];
          any = false;
        };
        for (const row of table.tBodies[0].rows) {
          if (row.cells[0].textContent.trim()) close();
          const hit = !!q && row.textContent.toLowerCase().includes(q);
          row.classList.toggle("hit", hit);
          if (hit) { any = true; hits++; }
          group.push(row);
        }
        close();
        table.classList.toggle("hidden", !visible);
      }
      count.textContent = q ? `${hits} matching row${hits === 1 ? "" : "s"}` : "";
      if (q) page.querySelector("tr.hit")?.scrollIntoView({ block: "center" });
    }
    pick.onchange = () => show(pick.value);
    find.oninput = filter;
    page.onclick = (e) => {
      const a = e.target.closest("a");
      const href = a?.getAttribute("href") || "";
      if (href.startsWith("#")) { e.preventDefault(); jump(href.slice(1)); }
      else if (/^[\w-]+\.md(#.*)?$/.test(href)) { e.preventDefault(); const [f, s] = href.split("#"); show(f.slice(0, -3), s); }
    };
    // The row for a word of the source: its whole instruction (the rows below without a name) lights up.
    function locate(w) {
      for (const r of page.querySelectorAll("tr.hit")) r.classList.remove("hit");
      const rows = [...page.querySelectorAll("table")].flatMap((t) => [...t.tBodies[0].rows]);
      const head = where.section && page.querySelector("#" + CSS.escape(where.section));
      const from = head ? rows.findIndex((r) => head.compareDocumentPosition(r) & Node.DOCUMENT_POSITION_FOLLOWING) : 0;
      const i = findRow(w, rows.map((r) => [r.cells[0]?.textContent || "", r.cells[1]?.textContent || ""]), Math.max(0, from));
      if (i < 0) { find.value = w; filter(); return; }
      let j = i;
      while (j > 0 && !rows[j].cells[0].textContent.trim()) j--;
      rows[j].classList.add("hit");
      for (let k = j + 1; k < rows.length && rows[k].parentNode === rows[j].parentNode && !rows[k].cells[0].textContent.trim(); k++) rows[k].classList.add("hit");
      rows[i].scrollIntoView({ block: "center" });
      count.textContent = w;
    }

    const ready = (async () => {
      const index = await ctx.app.referenceIndex();
      if (!index) { page.textContent = "The reference has not been built: run node tools/docs/build.mjs."; return false; }
      for (const [name, title] of Object.entries(index.titles)) pick.append(new Option(`${name} — ${title}`, name));
      where = index.targets[ctx.app.target()] || { doc: Object.keys(index.titles)[0] };
      await show(current ?? where.doc, current ? undefined : where.section);
      if (ctx.state.word) locate(ctx.state.word);
      find.focus({ preventScroll: true });
      return true;
    })();

    return {
      /** Looks `word` up in the current target's document. */
      show(state) {
        ready.then(async (ok) => {
          if (!ok || !state.word) return;
          if (current !== where.doc) await show(where.doc, where.section);
          locate(state.word);
        });
      },
      state: () => ({ doc: current }),
    };
  },
};
```

- [ ] **Step 4: Register them**

`web/panels/index.js`:

```js
import editor from "./editor.js";
import output from "./output.js";
import tool from "./tool.js";
import reference from "./reference.js";
import legacyDebugger from "./legacy-debugger.js";

export const PANELS = Object.fromEntries([editor, output, tool, reference, legacyDebugger].map((p) => [p.kind, p]));
```

- [ ] **Step 5: Open them from the page (`web/app.js`)**

1. Add to `app`:

```js
  referenceIndex: () => (refIndex ??= fetch("reference/index.json").then((r) => (r.ok ? r.json() : null)).catch(() => null)),
```

and change `let refIndex = null;` to hold that promise (its comment: "the reference's index.json, fetched once").

2. `openTool(tool)` becomes:

```js
function openTool(tool) {
  $("toolmenu").hidden = true;
  desktop.open("tool", { id: tool.id });
}
```

3. Delete `toolCleanup`, `closeTool`, `openReference` and the Escape `keydown` listener. In `toolContext()`, drop `close: closeTool,` (the tool panel adds its own `close`).
4. `referenceAtCursor` opens `desktop.open("reference", { word: w }, { reuse: true })`; `$("reference").onclick = () => desktop.open("reference");`; delete `$("toolclose").onclick = closeTool;`.
5. Changing the target closes the tool windows: in `$("target").onchange`, before `run()`, add `for (const id of desktop.find("tool")) desktop.close(id);`.
6. Remove the now unused imports (`renderMarkdown`, `findRow`).

- [ ] **Step 6: Remove the overlay (`web/index.html`)**

Delete the `<div id="toolwin" …>` element, and its styles: `#toolwin …`, `#toolwin[hidden]`, `#toolwin > header`, `#toolbody`, `#toolwin h1`, `#toolwin .tag`, and `#toolwin .spacer` from the `.spacer` rule. Add `.padded { padding:12px 16px; }` and `.tool-desc { margin:0 0 8px; }`. The `.ref-bar` rule's `top:-12px; margin:-12px -16px 0` stays: the reference's window body has the same padding the overlay had.

- [ ] **Step 7: Run the tests**

Run: `node tools/web/run_tests.mjs`
Expected: every test passes.

- [ ] **Step 8: Check it in the browser**

- Tools ▾ → a tool opens in a window; open a second tool, and the first again: three windows. Insert from a tool still writes into the source and reassembles. Closing a tool window runs its cleanup (the tracker's Play stops).
- Reference opens a window at the target's document; F1 and Ctrl+click on a mnemonic in the editor light its row up in the open Reference window, or open one.
- Reload: the tool and reference windows come back where they were.
- Changing the target closes the tool windows.

- [ ] **Step 9: Commit**

```bash
git add web/panels web/app.js web/index.html tools/web/tests/desk.test.mjs
git commit -m "Open the playground's tools and hardware reference in windows, several at once, instead of one at a time over the page"
```

---

### Task 5: A debugging session with no DOM, and the machines' descriptions

**Files:**
- Modify: `web/debugger.js` (add `createSession`), `web/psx-view.js` (add `PSX`, export `loadBios`), `web/md-view.js` (add `MD`)
- Test: `tools/web/tests/session.test.mjs` (new)

**Interfaces:**
- Consumes: the WASM `Debugger` (`load`, `lanes`, and on an instance `state`, `run`, `step_instr`, `step_cycle`, `seek`, `cycle`, `frontier`, `find`, `resume`, `set_breakpoints`, `input`, `audio`, `audio_peaks`, `events`, `memory`, `free`); `padInput`, `bit`, `heldNames` from `web/pad.js`.
- Produces: `createSession({ Debugger, target, exe, listing, desc, emit, frame, gamepads, options })` returning the session below; `PSX` and `MD`, each `{ target, cpu, spaces, labels, spaceAddress(space), kinds, alwaysBreak, options(opts), startMessage(opts), cpuSections(s, prev) → [{ title, html }], sourceLines(s) → [[line, class]], focusLine(s), position(s), hereSkip, stopWindow(stop) → kind | null }`; `systemLines(s)` (psx-view.js).

The session object:

| | |
|---|---|
| `target`, `desc`, `lanes`, `pad` | the target, its description, the timeline's lanes, port 1's `padInput` |
| `dbg`, `state`, `running`, `note` | the WASM Debugger (null once closed), the last state, whether it runs, the last message `{ text, cls }` |
| `view` (get and set) | the timeline's cycle range `[a, b]` |
| `breakpoints`, `options` | `[[line, address]]` sorted by line; the options it was started with |
| `restart(options?)` | loads the program again (with new options) and refreshes |
| `stepInstr(n)`, `stepCycle(n)` | queued: every step asked for before the next frame is applied, then one refresh |
| `run()`, `stop()`, `toggleRun()`, `runToLine(line)` | |
| `toggleBreakpoint(line)`, `setExtraBreakpoints(list)` | a line without code takes the next line with code, up to 20 lines on |
| `find(kind, query, forward)`, `seek(cycle)` | |
| `togglePad(name)`, `padShown(s)` | |
| `audio(which)` | `"view"` or `"cursor"`: the samples, or null |
| `refresh({ light })`, `close()` | |

- [ ] **Step 1: Write the failing tests**

Create `tools/web/tests/session.test.mjs`:

```js
// web/debugger.js's session on the real WASM Debugger: what it announces, stepping, breakpoints,
// running to a line, search, the pad, audio, and the machines' descriptions.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import { createSession } from "../../../web/debugger.js";
import { PSX } from "../../../web/psx-view.js";
import { MD } from "../../../web/md-view.js";
import { PADS, bit } from "../../../web/pad.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");

function harness(target, path, desc) {
  const r = check(target, readFileSync(join(root, path), "utf8"));
  const events = [], frames = [];
  const s = createSession({
    Debugger: necro.Debugger, target, exe: r.bytes, listing: r.listing, desc,
    emit: (ev, arg) => events.push([ev, arg]), frame: (f) => frames.push(f),
  });
  const flush = (max = 1000) => { let n = 0; while (frames.length && n++ < max) frames.shift()(); return n; };
  const all = (ev) => events.filter((e) => e[0] === ev).map((e) => e[1]);
  const last = (ev) => all(ev).pop();
  return { r, s, events, frames, flush, all, last };
}
const psx = () => harness("psx", "examples/psx/interrupts.s", PSX);
const lineOf = (r, addr) => r.listing.find((e) => e.file === "main.s" && e.address === addr && e.length > 0).line;

test("session: starts at cycle 0 and says so", () => {
  const h = psx();
  h.s.restart();
  assertEqual(h.last("refresh").s.cycle, 0, "cycle");
  assertEqual(h.last("refresh").prev, null, "no previous state");
  assertEqual(h.last("running"), false, "not running");
  assertEqual(h.last("message"), { text: "", cls: "" }, "no message without OpenBIOS");
  assertEqual(h.s.state.cycle, 0, "state");
  h.s.close();
});

test("session: runs to a breakpoint on a line and stops there", () => {
  const h = psx();
  h.s.restart();
  const line = lineOf(h.r, h.r.symbols.handler);
  h.s.toggleBreakpoint(line);
  assertEqual(h.last("breakpoints"), [[line, h.r.symbols.handler >>> 0]], "the breakpoint");
  h.s.run();
  assertEqual(h.last("running"), true, "running");
  h.flush();
  assertEqual(h.last("stop")?.kind, "breakpoint", "stopped");
  assertEqual(h.s.running, false, "not running");
  assertEqual(h.last("refresh").s.stages[4].line, line, "WB at the line");
  assert(h.last("message").text.startsWith("Breakpoint: "), "the message");
  h.s.toggleBreakpoint(line);
  assertEqual(h.s.breakpoints, [], "removed");
  h.s.close();
});

test("session: a line without code breaks on the next line with code", () => {
  const h = psx();
  h.s.restart();
  const line = lineOf(h.r, h.r.symbols.handler);
  h.s.toggleBreakpoint(line - 1);
  assert(h.s.breakpoints.length === 1 && h.s.breakpoints[0][0] >= line - 1, "a line with code");
  h.s.close();
});

test("session: steps asked for before a frame are applied together, with one refresh", () => {
  const h = psx();
  h.s.restart();
  const before = h.all("refresh").length;
  h.s.stepInstr(1);
  h.s.stepInstr(1);
  h.s.stepInstr(1);
  assertEqual(h.frames.length, 1, "one frame");
  h.flush();
  assertEqual(h.all("refresh").length, before + 1, "one refresh");
  const c = h.s.state.cycle;
  assert(c > 0, "moved");
  h.s.stepCycle(-1);
  h.flush();
  assertEqual(h.s.state.cycle, c - 1, "a cycle back");
  h.s.close();
});

test("session: running to a line forgets that line afterwards", () => {
  const h = psx();
  h.s.restart();
  const line = lineOf(h.r, h.r.symbols.handler);
  h.s.runToLine(line);
  h.flush();
  assertEqual(h.last("refresh").s.stages[4].line, line, "at the line");
  assertEqual(h.s.breakpoints, [], "no breakpoint kept");
  const stops = h.all("stop").length;
  h.s.run();
  h.flush(4); // 2,000,000 cycles: the handler runs again in that time
  assertEqual(h.all("stop").length, stops, "doesn't stop there again");
  assert(h.s.running, "still running");
  h.s.stop();
  h.s.close();
});

test("session: search seeks to a match, and says when there is none", () => {
  const h = psx();
  h.s.restart();
  h.s.run();
  h.flush(4);
  h.s.stop();
  h.s.seek(0);
  h.s.find("irq", "", true);
  assert(h.s.state.cycle > 0, "found an IRQ");
  h.s.find("gp0", "no such text anywhere", true);
  assert(/no match|search again/.test(h.last("message").text), "said so: " + h.last("message").text);
  h.s.close();
});

test("session: the pad set at the cursor shows at that cycle", () => {
  const h = psx();
  h.s.restart();
  h.s.stepInstr(1);
  h.flush();
  const name = PADS.psx.buttons[0];
  h.s.togglePad(name);
  assertEqual(h.s.padShown(h.s.state), bit(name, "psx"), "held at the cursor");
  assert(h.last("message").text.startsWith("Pad 1 from cycle"), "the message");
  h.s.close();
});

test("session: audio from the cursor to the furthest cycle reached", () => {
  const h = psx();
  h.s.restart();
  h.s.run();
  h.flush(2);
  h.s.stop();
  h.s.seek(1000);
  const a = h.s.audio("cursor");
  assert(a && a.length > 0, "samples");
  assert(h.s.audio("view"), "the view's samples");
  h.s.close();
});

test("session: once closed it does nothing", () => {
  const h = psx();
  h.s.restart();
  h.s.close();
  assertEqual(h.s.dbg, null, "freed");
  h.s.stepInstr(1);
  h.s.run();
  assertEqual(h.frames.length, 0, "no frame asked for");
  assertEqual(h.s.audio("cursor"), null, "no audio");
});

test("session: the PlayStation's description", () => {
  const h = psx();
  h.s.restart();
  const st = h.s.state;
  const sections = PSX.cpuSections(st, null);
  assertEqual(sections.map((x) => x.title), ["Pipeline", "Registers", "System"], "sections");
  assert(sections[1].html.includes("pc"), "the PC");
  assert(PSX.position(st).startsWith("frame "), "position");
  assertEqual(PSX.stopWindow({ text: "SPU IRQ at 1000" }), "psx-spu", "SPU stop");
  assertEqual(PSX.stopWindow({ text: "GTE busy" }), "psx-gte", "GTE stop");
  assertEqual(PSX.stopWindow({ text: "unmapped write" }), null, "other stop");
  assertEqual(PSX.options({ bios: { rom: 1 }, useBios: true }), { bios: { rom: 1 } }, "with OpenBIOS");
  assertEqual(PSX.options({ bios: null, useBios: true }), {}, "no OpenBIOS to use");
  h.s.close();
});

test("session: the Mega Drive's session and description", () => {
  const h = harness("genesis", "examples/genesis/sprites.s", MD);
  h.s.restart();
  h.s.stepInstr(1);
  h.flush();
  const st = h.s.state;
  assertEqual(st.machine, "genesis", "machine");
  assertEqual(MD.cpuSections(st, null).map((x) => x.title), ["68000", "Registers", "System"], "sections");
  assert(MD.position(st).startsWith("frame "), "position");
  assertEqual(MD.stopWindow({ text: "anything" }), null, "no window for stops");
  h.s.close();
});
```

- [ ] **Step 2: Run them to see them fail**

Run: `node tools/web/run_tests.mjs session`
Expected: FAIL, `createSession` is not exported by `web/debugger.js`.

- [ ] **Step 3: Write `createSession` in `web/debugger.js`**

Add `import { padInput, heldNames, bit } from "./pad.js";` if missing (it is already imported with `padHtml, drawPad`), and append:

```js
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
```

- [ ] **Step 4: Write `PSX` in `web/psx-view.js`**

Change `async function loadBios()` to `export async function loadBios()`, and add after `gteLines`:

```js
/** The system's lines: interrupts, GPUSTAT, the timers, DMA, and whether OpenBIOS booted. */
export function systemLines(s) {
  const busy = s.dma.ch.map((c, n) => (parseInt(c.chcr, 16) & 0x01000000 ? `DMA${n} busy at ${c.madr}` : null)).filter(Boolean);
  return [
    `I_STAT ${s.irq.stat}  I_MASK ${s.irq.mask}  GPUSTAT ${s.gpustat}`,
    s.timers.map((t, n) => `T${n} ${t.value.slice(4)}/${t.target.slice(4)} mode ${t.mode.slice(4)}`).join("  "),
    `DPCR ${s.dma.dpcr}  DICR ${s.dma.dicr}` + (busy.length ? "  " + busy.join(", ") : ""),
    s.bios ? (s.sideloaded ? "OpenBIOS: program side-loaded" : "OpenBIOS: booting") : "no BIOS",
  ];
}

const changed = (name, v, old, width) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(width)}${v}</span>`;

/** The PlayStation as the debugger's session and windows see it. No DOM. */
export const PSX = {
  target: "psx",
  cpu: "R3000A",
  spaces: ["cpu", "vram", "spu"],
  /** The memory window's name for each space. */
  labels: { cpu: "CPU (RAM, scratchpad, BIOS)", vram: "VRAM", spu: "sound RAM" },
  /** Where the memory window starts when its space is chosen. */
  spaceAddress: (space) => (space === "cpu" ? "80010000" : "00000000"),
  kinds: KINDS,
  /** Always on; the SPU window adds the ones its boxes check. */
  alwaysBreak: ["unmapped", "gpufull"],
  /** `{ bios, useBios }`: OpenBIOS (loadBios()'s) and whether to boot through it. */
  options: ({ bios = null, useBios = false } = {}) => (useBios && bios ? { bios } : {}),
  startMessage: ({ bios = null, useBios = false } = {}) => (useBios && bios ? "Booting OpenBIOS: run (F5) to reach the program" : ""),
  /** The CPU window: the pipeline, the registers (changed ones lit) and the system. */
  cpuSections(s, p) {
    const rows = s.stages.map((st) => {
      const where = st.file ? `${st.file}:${st.line}` : st.label || "";
      const delay = st.delay ? ` <span class="t-dim">(delay slot)</span>` : "";
      return `<tr><td class="stage">${st.stage}</td><td>${st.pc ?? ""}</td><td>${esc(st.text ?? "—")}${delay}</td><td class="t-dim">${esc(where)}</td></tr>`;
    });
    rows.push(`<tr><td class="stage">stall</td><td colspan="3">${esc(s.stall ?? "none")}</td></tr>`);
    const wb = s.wbuf.length ? ` · write buffer: ${s.wbuf.map((w) => `${w.addr}=${w.value}`).join(", ")}` : "";
    rows.push(`<tr><td class="stage">bus</td><td colspan="3">${esc(s.bus + wb)}</td></tr>`);
    const regs = Object.entries(s.named).map(([n, v]) => changed(n, v, p?.named[n], 5));
    regs.push(changed("hi", s.hi, p?.hi, 5), changed("lo", s.lo, p?.lo, 5), changed("pc", s.pc, p?.pc, 5));
    regs.push(changed("sr", s.cop0.sr, p?.cop0.sr, 5), changed("cause", s.cop0.cause, p?.cop0.cause, 5), changed("epc", s.cop0.epc, p?.cop0.epc, 5));
    return [
      { title: "Pipeline", html: `<table class="dbg-table">${rows.join("")}</table>` },
      { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
      { title: "System", html: `<pre class="dbg-pre">${esc(systemLines(s).join("\n"))}</pre>` },
    ];
  },
  /** The line of each stage in main.s, IF the faintest and WB the strongest. */
  sourceLines(s) {
    const bars = [];
    s.stages.forEach((st, k) => { if (st.file === "main.s") bars.push([st.line, "dbg-s" + k]); });
    return bars;
  },
  focusLine: (s) => (s.stages[4]?.file === "main.s" ? s.stages[4] : s.stages.find((st) => st.file === "main.s"))?.line,
  position: (s) => `frame ${s.frame} · line ${s.scanline}`,
  hereSkip: STAGES,
  /** The window a stop is about, brought to the front. */
  stopWindow(stop) {
    if (/^(SPU IRQ|key on|voice \d+ reached)/.test(stop.text)) return "psx-spu";
    if (/^GTE/.test(stop.text)) return "psx-gte";
    return null;
  },
};
```

`mountView` stays as it is until Task 6.

- [ ] **Step 5: Write `MD` in `web/md-view.js`**

Move `const main = (x) => …` (line 430) out of `mountView` to module scope, and add after `vdpLines`:

```js
const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;

/** The Mega Drive as the debugger's session and windows see it. No DOM. */
export const MD = {
  target: "genesis",
  cpu: "68000",
  spaces: ["cpu", "vram", "cram", "vsram", "z80", "frame"],
  labels: { cpu: "68000 (ROM, RAM)", vram: "VRAM", cram: "CRAM", vsram: "VSRAM", z80: "Z80 RAM", frame: "frame buffer" },
  spaceAddress: (space) => (space === "cpu" ? "00FF0000" : "00000000"),
  kinds: KINDS,
  /** Always on. */
  alwaysBreak: ["unmapped", "tmss"],
  options: () => ({}),
  startMessage: () => "",
  /** The CPU window: the 68000's instruction, prefetch, bus and wait, its registers, the system. */
  cpuSections(s, p) {
    const c = s.cpu, q = p?.cpu, where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
    const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
    const rows = [
      ...(c.exception ? [row("exception", c.exception)] : []),
      row("instruction", c.instr ? `${c.instr.pc}  ${c.instr.text}` : "—", where(c.instr)),
      row("next", c.next ? c.next.pc : "—", where(c.next)),
      row("bus", c.bus ?? "idle"),
      row("wait", c.wait ?? "none"),
      row("SR", `${c.sr}  ${c.flags}`),
    ];
    const regs = [];
    c.d.forEach((v, i) => regs.push(changedCell("d" + i, v, q?.d[i])));
    c.a.forEach((v, i) => regs.push(changedCell("a" + i, v, q?.a[i])));
    for (const k of ["usp", "ssp", "pc", "sr", "ird", "irc"]) regs.push(changedCell(k, c[k], q?.[k]));
    const z = s.z80;
    const system = [
      `IPL ${s.irq.ipl} · VINT ${s.vdp.vint ? "pending" : "-"} · HINT ${s.vdp.hint ? "pending" : "-"} · bus owner ${s.busowner}`,
      `Z80 ${z.granted ? "bus taken by the 68000" : z.busreq ? "bus asked for, not granted (held in reset)" : "has its bus"} · ${z.reset ? "held in reset" : "out of reset"} · bank ${z.bank}`,
      `pad 1: ${heldNames(s.pad, "genesis")} · TMSS ${s.tmss ? "unlocked" : "locked"}`,
      `frame ${s.frame} · line ${s.scanline} · pixel ${s.pixel}`,
    ];
    return [
      { title: "68000", html: `<table class="dbg-table">${rows.join("")}</table>` },
      { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
      { title: "System", html: `<pre class="dbg-pre">${esc(system.join("\n"))}</pre>` },
    ];
  },
  /** The instruction's line the strongest, the prefetched one's faintly. */
  sourceLines(s) {
    const bars = [];
    if (main(s.cpu.next) !== undefined) bars.push([s.cpu.next.line, "dbg-s1"]);
    if (main(s.cpu.instr) !== undefined) bars.push([s.cpu.instr.line, "dbg-s4"]);
    return bars;
  },
  focusLine: (s) => main(s.cpu.instr) ?? main(s.cpu.next),
  position: (s) => `frame ${s.frame} · line ${s.scanline}`,
  hereSkip: ["68k", "bus"],
  stopWindow: () => null,
};
```

`mountView` stays as it is until Task 7 (it still uses `main`, now from module scope).

- [ ] **Step 6: Run the tests**

Run: `node tools/web/run_tests.mjs session`
Expected: every `session:` test passes.

Run: `node tools/web/run_tests.mjs`
Expected: every test passes; the playground is unchanged (it still uses `openDebugger`).

- [ ] **Step 7: Commit**

```bash
git add web/debugger.js web/psx-view.js web/md-view.js tools/web/tests/session.test.mjs
git commit -m "Give the debugger a session with no page behind it, and describe the PlayStation and the Mega Drive to it, so its panels can live in windows"
```

---

### Task 6: The debugger in windows (the shared ones and the PlayStation's)

**Files:**
- Create: `web/panels/registers.js`, `memory.js`, `stop.js`, `find.js`, `timeline.js`, `pad.js`, `psx-gpu.js`, `psx-gte.js`, `psx-spu.js`
- Modify: `web/panels/index.js`, `web/app.js`, `web/index.html`, `web/debugger.js` (remove `openDebugger`), `web/psx-view.js` (remove `mountView`)
- Delete: `web/panels/legacy-debugger.js`
- Test: `tools/web/tests/desk.test.mjs` (the registry test covers the debug layouts)

**Interfaces:**
- Consumes: `createSession`, `PSX`, `MD`, `loadBios` (Task 5); `desktop.setMode` (Task 3); `mountGpuView($, signal)` → `{ draw(s, dbg), clear() }` and `mountSpuView($, signal, { onBreakpoints, onPlay, onMemory })` → `{ draw(s, dbg), breakpoints() }` (unchanged); `padHtml`, `drawPad` (`web/pad.js`); `drawTimeline`, `cycleAt`, `LANE_H`, `LABEL_W`, `RULER_H` (`web/timeline-view.js`); `zoom`, `dumpLines`, `hex8` (`web/debugger.js`).
- Produces: kinds `registers`, `memory` (state `{ space, addr }`, `show({ space, addr })`; `addr` a hex string or a number), `stop`, `find` (state `{ kind, query }`), `timeline`, `pad`, `psx-gpu` (state `{ mode }`), `psx-gte`, `psx-spu`. `psx-gpu.js` and `psx-spu.js` also export `html`, their markup (Task 9 uses it).

- [ ] **Step 1: Extend the registry test**

In `desk: every panel is registered…`, replace the loop over `defaultLayout("edit")` with:

```js
  for (const mode of ["edit", "psx"]) for (const w of defaultLayout(mode)) assert(PANELS[w.kind], `${mode} layout: ${w.kind}`);
  for (const w of defaultLayout("md")) if (w.kind !== "md-vdp") assert(PANELS[w.kind], "md layout: " + w.kind);
  assertEqual(PANELS.memory.multi, true, "memory can be opened more than once");
  for (const kind of ["registers", "stop", "find", "timeline", "pad"]) assertEqual(PANELS[kind].modes, ["psx", "md"], kind + " when debugging");
  for (const kind of ["psx-gpu", "psx-gte", "psx-spu"]) assertEqual(PANELS[kind].modes, ["psx"], kind + " for the PlayStation");
  assert(!PANELS["legacy-debugger"], "the old debugger window is gone");
```

Run: `node tools/web/run_tests.mjs desk`
Expected: FAIL, `psx layout: registers`.

- [ ] **Step 2: Write the shared debugger panels**

`web/panels/registers.js`:

```js
// The CPU window: what the machine's description (web/psx-view.js PSX, web/md-view.js MD) shows
// of its CPU, its registers (changed ones lit) and the system, on every refresh.

export default {
  kind: "registers",
  title: "CPU",
  multi: false,
  modes: ["psx", "md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    const S = ctx.session();
    if (S) ctx.setTitle(S.desc.cpu);
    const draw = (s, prev) => {
      const sess = ctx.session();
      if (sess && s) root.innerHTML = sess.desc.cpuSections(s, prev).map((x) => `<h3>${x.title}</h3>${x.html}`).join("");
    };
    ctx.on("refresh", ({ s, prev }) => draw(s, prev));
    draw(S?.state, null);
    return { state: () => ({}) };
  },
};
```

`web/panels/memory.js`:

```js
// A memory window: 256 bytes of one of the machine's spaces from an address, as hex and ASCII,
// read again on every refresh. More than one can be open; the SPU window's voices open one at
// their address in sound RAM.

import { dumpLines, hex8 } from "../debugger.js";

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const asHex = (a) => (typeof a === "number" ? hex8(a) : a);

export default {
  kind: "memory",
  title: "Memory",
  multi: true,
  modes: ["psx", "md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="dbg-row"><select class="mem-space" aria-label="Memory space"></select>`
      + `<input class="mem-addr" type="text" size="9" aria-label="Address"></div><pre class="dbg-pre mem-dump"></pre>`;
    const space = root.querySelector(".mem-space"), addr = root.querySelector(".mem-addr"), dump = root.querySelector(".mem-dump");
    const desc = ctx.session()?.desc;
    if (!desc) return { state: () => ctx.state };
    space.innerHTML = desc.spaces.map((sp) => `<option value="${sp}">${esc(desc.labels?.[sp] ?? sp)}</option>`).join("");
    if (desc.spaces.includes(ctx.state.space)) space.value = ctx.state.space;
    addr.value = ctx.state.addr !== undefined ? asHex(ctx.state.addr) : desc.spaceAddress(space.value);

    function draw() {
      const dbg = ctx.session()?.dbg;
      if (!dbg) return;
      const a = (parseInt(addr.value, 16) || 0) >>> 0;
      dump.textContent = dumpLines(a, dbg.memory(a, 256, space.value)).join("\n");
      ctx.setTitle(`Memory · ${space.value} ${hex8(a)}`);
    }
    addr.addEventListener("change", draw);
    space.addEventListener("change", () => {
      addr.value = desc.spaceAddress(space.value);
      draw();
    });
    ctx.on("refresh", draw);
    draw();
    return {
      show(st) {
        if (desc.spaces.includes(st.space)) space.value = st.space;
        if (st.addr !== undefined) addr.value = asHex(st.addr);
        draw();
      },
      state: () => ({ space: space.value, addr: addr.value }),
    };
  },
};
```

`web/panels/stop.js`:

```js
// The Status window: why the machine stopped (or what the debugger has to say), what else
// happened on this cycle, and the breakpoints set on lines, each with a button to remove it.

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");

export default {
  kind: "stop",
  title: "Status",
  multi: false,
  modes: ["psx", "md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="dbg-stop"></div><h3>This cycle</h3><ul class="dbg-list dbg-events"></ul>`
      + `<h3>Breakpoints</h3><ul class="dbg-list dbg-bps"></ul>`;
    const note = root.querySelector(".dbg-stop"), here = root.querySelector(".dbg-events"), bps = root.querySelector(".dbg-bps");
    const doc = root.ownerDocument;

    function showNote({ text, cls }) {
      note.textContent = text;
      note.className = "dbg-stop " + cls;
    }
    function drawHere(s) {
      const S = ctx.session();
      if (!S?.dbg || !s) return;
      const items = [];
      if (s.cycle > 0) {
        const ev = JSON.parse(S.dbg.events(s.cycle - 1, s.cycle, S.lanes, 1));
        for (const p of ev.points) items.push(`<li><span class="t-dim">${p.lane}</span> ${esc(p.text)}</li>`);
        for (const r of ev.runs) if (!S.desc.hereSkip.includes(r.lane)) items.push(`<li><span class="t-dim">${r.lane}</span> ${esc(r.text)}</li>`);
      }
      here.innerHTML = items.join("") || `<li class="t-dim">nothing else this cycle</li>`;
    }
    function drawBreakpoints(list) {
      bps.replaceChildren();
      if (!list.length) {
        bps.innerHTML = `<li class="t-dim">F9 on a line sets one</li>`;
        return;
      }
      for (const [line, addr] of list) {
        const li = doc.createElement("li");
        li.textContent = `line ${line} (${hex8(addr)}) `;
        const rm = doc.createElement("button");
        rm.textContent = "×";
        rm.title = "Remove";
        rm.onclick = () => ctx.session()?.toggleBreakpoint(line);
        li.append(rm);
        bps.append(li);
      }
    }
    ctx.on("message", showNote);
    ctx.on("refresh", ({ s, light }) => { if (!light) drawHere(s); });
    ctx.on("breakpoints", drawBreakpoints);
    const S = ctx.session();
    showNote(S?.note ?? { text: "", cls: "" });
    drawHere(S?.state);
    drawBreakpoints(S?.breakpoints ?? []);
    return { state: () => ({}) };
  },
};
```

`web/panels/find.js`:

```js
// The search: an event kind (the machine's list), text to find, previous and next. A search that
// stops after its budget says where, and searching again goes on from there.

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

export default {
  kind: "find",
  title: "Find",
  multi: false,
  modes: ["psx", "md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="dbg-row"><select class="find-kind" aria-label="Event kind"></select>`
      + `<input class="find-query" type="text" placeholder="text to find (Enter: next, Shift+Enter: previous)">`
      + `<button class="find-prev" title="Previous match">◀</button><button class="find-next" title="Next match">▶</button></div>`;
    const kind = root.querySelector(".find-kind"), query = root.querySelector(".find-query");
    const kinds = ctx.session()?.desc.kinds ?? [["", "any event"]];
    kind.innerHTML = kinds.map(([k, label]) => `<option value="${esc(k)}">${esc(label)}</option>`).join("");
    if (kinds.some(([k]) => k === ctx.state.kind)) kind.value = ctx.state.kind;
    query.value = ctx.state.query ?? "";
    const find = (forward) => ctx.session()?.find(kind.value, query.value, forward);
    root.querySelector(".find-prev").onclick = () => find(false);
    root.querySelector(".find-next").onclick = () => find(true);
    query.addEventListener("keydown", (e) => { if (e.key === "Enter") find(!e.shiftKey); });
    return { state: () => ({ kind: kind.value, query: query.value }) };
  },
};
```

`web/panels/timeline.js` (the timeline of `openDebugger`, old `debugger.js` lines 226–239 and 452–513, with the pointer captured on the canvas instead of listening on the page's window):

```js
// The timeline: every lane of the machine over the session's view of cycles, the cursor and the
// furthest cycle reached. The wheel zooms around the pointer; dragging the lanes scrolls; dragging
// the ruler scrubs (one seek a frame at most); a click seeks.

import { LANE_H, LABEL_W, RULER_H, drawTimeline as paint, cycleAt as cycleAtView } from "../timeline-view.js";
import { zoom } from "../debugger.js";

export default {
  kind: "timeline",
  title: "Timeline",
  multi: false,
  modes: ["psx", "md"],
  mount(root, ctx) {
    root.classList.add("timeline-win");
    root.innerHTML = `<canvas></canvas>`;
    const canvas = root.querySelector("canvas");
    const S = () => ctx.session();
    let hits = [], drag = null, scrubTo = null;
    const cycleAt = (px) => cycleAtView(px, S().view, canvas.clientWidth);
    const onRuler = (e) => e.clientY - canvas.getBoundingClientRect().top < RULER_H;

    function draw() {
      const sess = S();
      if (!sess?.dbg || !sess.state) return;
      const W = canvas.clientWidth, H = canvas.clientHeight;
      if (!W || !H) return;
      const dpr = root.ownerDocument.defaultView.devicePixelRatio || 1;
      canvas.width = W * dpr;
      canvas.height = H * dpr;
      const g = canvas.getContext("2d");
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      const s = sess.state, view = sess.view, [a, b] = view, cols = Math.max(1, Math.round(W - LABEL_W));
      const events = JSON.parse(sess.dbg.events(a, Math.min(b, s.frontier), sess.lanes, cols));
      const peaks = sess.lanes.includes("Audio") ? sess.dbg.audio_peaks(a, b, cols) : null;
      hits = paint(g, W, H, { view, lanes: sess.lanes, state: s, events, peaks });
    }

    function scrub(clientX) {
      const sess = S(), r = canvas.getBoundingClientRect();
      const c = Math.round(cycleAt(clientX - r.left));
      const first = scrubTo === null;
      scrubTo = Math.max(0, Math.max(sess.view[0], Math.min(c, sess.view[1], sess.dbg.frontier())));
      if (first) root.ownerDocument.defaultView.requestAnimationFrame(() => {
        const to = scrubTo;
        scrubTo = null;
        if (to !== null) S()?.seek(to);
      });
    }

    canvas.addEventListener("wheel", (e) => {
      e.preventDefault();
      const sess = S();
      if (!sess?.dbg) return;
      const r = canvas.getBoundingClientRect();
      sess.view = zoom(sess.view, cycleAt(e.clientX - r.left), e.deltaY > 0 ? 1.25 : 0.8, Math.max(sess.dbg.frontier(), sess.view[1]));
      if (!sess.running) draw();
    }, { passive: false });
    canvas.addEventListener("pointerdown", (e) => {
      const sess = S();
      if (!sess?.dbg || e.button !== 0) return;
      canvas.setPointerCapture(e.pointerId);
      const ruler = onRuler(e) && !sess.running;
      drag = { x: e.clientX, view: [...sess.view], moved: false, ruler };
      if (ruler) {
        e.preventDefault();
        scrub(e.clientX);
      }
    });
    canvas.addEventListener("pointermove", (e) => {
      const sess = S();
      if (!sess?.dbg) return;
      if (drag?.ruler) {
        drag.moved = true;
        scrub(e.clientX);
      } else if (drag) {
        const dx = e.clientX - drag.x;
        if (Math.abs(dx) > 3) drag.moved = true;
        if (!drag.moved) return;
        const per = (drag.view[1] - drag.view[0]) / (canvas.clientWidth - LABEL_W);
        const a = Math.max(0, Math.round(drag.view[0] - dx * per));
        sess.view = [a, a + drag.view[1] - drag.view[0]];
        if (!sess.running) draw();
      } else {
        const r = canvas.getBoundingClientRect(), px = e.clientX - r.left, py = e.clientY - r.top;
        const h = hits.find((t) => px >= t.x0 && px <= t.x1 && py >= t.y && py < t.y + LANE_H);
        canvas.title = h ? h.text : onRuler(e) ? "Drag to scrub through time" : "";
        canvas.style.cursor = onRuler(e) ? "ew-resize" : "";
      }
    });
    canvas.addEventListener("pointerup", (e) => {
      const sess = S();
      if (sess?.dbg && drag && !drag.ruler && !drag.moved && !sess.running) {
        const r = canvas.getBoundingClientRect(), c = Math.round(cycleAt(e.clientX - r.left));
        if (c >= 0 && c <= sess.dbg.frontier()) sess.seek(c);
      }
      drag = null;
    });
    canvas.addEventListener("pointercancel", () => { drag = null; });
    ctx.on("refresh", ({ light }) => { if (!light) draw(); });
    draw();
    return { resized: draw, state: () => ({}) };
  },
};
```

`web/panels/pad.js`:

```js
// Port 1's pad (web/pad.js knows the PlayStation's and the Mega Drive's): while running, the keys,
// a gamepad or a click held on a button press it; paused, a click holds or lets go of a button from
// the cursor on.

import { padHtml, drawPad } from "../pad.js";

export default {
  kind: "pad",
  title: "Pad 1",
  multi: false,
  modes: ["psx", "md"],
  mount(root, ctx) {
    const first = ctx.session();
    if (!first) return { state: () => ({}) };
    const kind = first.target;
    root.classList.add("dbg-panel");
    root.innerHTML = `<p class="t-dim">keys and gamepads while running · paused, a click holds or lets go from the cursor on</p>`
      + `<div class="dbg-pad">${padHtml(kind)}</div>`;
    const el = root.querySelector(".dbg-pad");
    const draw = (s) => { const S = ctx.session(); if (S && s) drawPad(el, S.padShown(s), kind); };
    el.addEventListener("pointerdown", (e) => {
      const S = ctx.session(), b = e.target.closest("button[data-button]");
      if (!b || !S?.dbg) return;
      e.preventDefault();
      if (!S.running) return S.togglePad(b.dataset.button);
      b.setPointerCapture(e.pointerId);
      S.pad.mouse(b.dataset.button, true);
    });
    const up = (e) => {
      const b = e.target.closest?.("button[data-button]");
      if (b) ctx.session()?.pad.mouse(b.dataset.button, false);
    };
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
    ctx.on("refresh", ({ s }) => draw(s));
    draw(first.state);
    return { state: () => ({}) };
  },
};
```

- [ ] **Step 3: Write the PlayStation's panels**

`web/panels/psx-gpu.js`:

```js
// The PlayStation's GPU (web/gpu-view.js draws it): VRAM or the displayed area, what was drawn
// last, and the GP0 FIFO. The VS Code Machine panel builds its GPU tab from `html`.

import { mountGpuView } from "../gpu-view.js";

export const html = `<h3>GPU <select id="dbggpumode"><option value="vram">VRAM</option><option value="display">display</option></select>`
  + ` <button id="dbggpubig" title="Enlarge">⤢</button></h3>`
  + `<div id="dbggpu"><canvas id="dbggpucanvas" width="1024" height="512"></canvas><div id="dbggpulegend"></div>`
  + `<div id="dbggpuinfo" class="t-dim"></div><ul id="dbgfifo"></ul></div>`;

export default {
  kind: "psx-gpu",
  title: "GPU",
  multi: false,
  modes: ["psx"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = html;
    const $ = (id) => root.querySelector("#" + id);
    if (ctx.state.mode) $("dbggpumode").value = ctx.state.mode;
    const view = mountGpuView($, ctx.signal);
    const draw = (s) => { const dbg = ctx.session()?.dbg; if (s?.gpu && dbg) view.draw(s, dbg); };
    $("dbggpumode").addEventListener("change", () => draw(ctx.session()?.state));
    ctx.on("refresh", ({ s }) => draw(s));
    draw(ctx.session()?.state);
    return {
      unmount: () => view.clear(),
      state: () => ({ mode: $("dbggpumode").value }),
    };
  },
};
```

`web/panels/psx-gte.js`:

```js
// The PlayStation's GTE: whether it is busy and with what, FLAG, and its 64 registers by name.

import { gteLines } from "../psx-view.js";

export default {
  kind: "psx-gte",
  title: "GTE",
  multi: false,
  modes: ["psx"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<pre class="dbg-pre dbg-gte"></pre>`;
    const pre = root.querySelector("pre");
    const draw = (s) => { if (s?.gte) pre.textContent = gteLines(s.gte).join("\n"); };
    ctx.on("refresh", ({ s }) => draw(s));
    draw(ctx.session()?.state);
    return { state: () => ({}) };
  },
};
```

`web/panels/psx-spu.js`:

```js
// The PlayStation's SPU (web/spu-view.js draws it): its registers, sound RAM as a strip, the 24
// voices, playing the timeline's range or from the cursor, and breaking on SPU events. A click on
// the strip or a voice opens a memory window at that place in sound RAM. It is drawn only while
// it can be seen (drawing copies all of sound RAM). The VS Code Machine panel builds its SPU tab
// from `html`, without the breakpoints (`.spu-break`).

import { mountSpuView, playSamples } from "../spu-view.js";

export const html = `<pre id="dbgspuhead"></pre>`
  + `<div class="dbg-row"><button id="dbgspuplay" title="Play the timeline's visible range">▶</button>`
  + `<button id="dbgspuplaycur" title="Play from the cursor to the furthest cycle reached">▶|</button>`
  + `<span class="spu-break"><span class="t-dim">break on</span>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpspuirq"> SPU IRQ</label>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpkeyon"> key on</label>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpvoiceend"> loop end</label></span></div>`
  + `<canvas id="dbgspustrip" width="512" height="16"></canvas><div id="dbgspulegend"></div>`
  + `<table id="dbgspuvoices"></table>`;

export default {
  kind: "psx-spu",
  title: "SPU",
  multi: false,
  modes: ["psx"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div id="dbgspu">${html}</div>`;
    const $ = (id) => root.querySelector("#" + id);
    const S = () => ctx.session();
    let playing = null;
    const view = mountSpuView($, ctx.signal, {
      onBreakpoints: () => S()?.setExtraBreakpoints(view.breakpoints()),
      onPlay: (which) => {
        const samples = S()?.audio(which);
        if (!samples) return;
        playing?.stop();
        playing = playSamples(samples);
      },
      onMemory: (addr) => ctx.open("memory", { space: "spu", addr }, { reuse: true }),
    });
    const draw = (s) => {
      const dbg = S()?.dbg;
      if (s?.spu && dbg && root.offsetParent !== null) view.draw(s, dbg);
    };
    ctx.on("refresh", ({ s }) => draw(s));
    draw(S()?.state);
    return {
      unmount() {
        playing?.stop();
        S()?.setExtraBreakpoints([]);
      },
      resized: () => draw(S()?.state),
      state: () => ({}),
    };
  },
};
```

Register every new panel in `web/panels/index.js` (in this order: editor, output, registers, memory, stop, find, timeline, pad, psx-gpu, psx-gte, psx-spu, tool, reference) and drop `legacy-debugger`.

- [ ] **Step 4: The debugger's controls in the menu bar (`web/index.html`)**

Fill `<span id="dbgbar" hidden></span>` in:

```html
  <span id="dbgbar" hidden>
    <button id="dbgbacki" title="Back one instruction (←)">⟸</button><button id="dbgbackc" title="Back one cycle (Shift+←)">←</button><button id="dbgfwdc" title="Forward one cycle (Shift+→)">→</button><button id="dbgfwdi" title="Forward one instruction (→)">⟹</button>
    <button id="dbgrun" class="primary" title="Run until a breakpoint (F5)">Run</button>
    <button id="dbgcursor" title="Run to the line the caret is on">To caret</button>
    <label id="dbgbioslabel" class="t-check" hidden><input type="checkbox" id="dbgbios"> OpenBIOS</label>
    <span id="dbgpos" class="t-dim"></span>
    <button id="dbgclose" title="Stop debugging">Close</button>
  </span>
```

In the styles, replace everything from the comment `/* the debugger (web/debugger.js): layout B */` to the end of the debugger's rules (old lines 111–177, minus what Task 2 already removed) with:

```css
  /* the debugger: its controls in the menu bar, its windows (web/panels/) */
  #dbgbar { display:inline-flex; flex-wrap:wrap; gap:4px; align-items:center; padding-left:8px; border-left:1px solid var(--line); }
  #dbgbar[hidden], #dbgbioslabel[hidden] { display:none; }
  #dbgbar button { padding:2px 8px; }
  .dbg-panel { padding:4px 10px 10px; font-size:12px; }
  .dbg-panel h3 { font-size:12px; color:var(--glow); margin:8px 0 4px; font-weight:600; }
  .dbg-row { display:flex; flex-wrap:wrap; gap:6px; align-items:center; margin:4px 0; }
  .dbg-row input[type=text] { flex:1; min-width:120px; }
  .dbg-table { border-collapse:collapse; } .dbg-table td { padding:0 10px 0 0; white-space:pre; }
  .dbg-table .stage { color:var(--dim); }
  .dbg-regs { display:grid; grid-template-columns:repeat(4, max-content); gap:0 16px; white-space:pre; }
  .dbg-regs .chg { color:var(--glow); }
  .dbg-pre { margin:0; white-space:pre; }
  .dbg-gte { font-size:11px; }
  .dbg-stop { color:var(--warn); white-space:pre-wrap; } .dbg-stop:empty { display:none; } .dbg-stop.error { color:var(--err); }
  .dbg-list { margin:0; padding:0; list-style:none; } .dbg-list button { padding:0 6px; margin-left:4px; }
  .timeline-win canvas { position:absolute; inset:0; width:100%; height:100%; display:block; }
  .dbg-pad { display:flex; flex-wrap:wrap; gap:3px; }
  .dbg-pad button { min-width:2.2em; padding:2px 5px; font-size:11px; border:1px solid var(--line); border-radius:4px; background:var(--panel); color:var(--dim); cursor:pointer; touch-action:none; }
  .dbg-pad button.held { background:var(--glow); border-color:var(--glow); color:var(--bg); }
  /* the GPU's and SPU's views (web/gpu-view.js, web/spu-view.js); a window is resized instead of enlarged */
  #dbggpubig, #dbgmdbig { display:none; }
  #dbggpu canvas { width:100%; image-rendering:pixelated; background:#000; display:block; }
  #dbggpulegend, #dbgspulegend { display:flex; flex-wrap:wrap; gap:2px 12px; margin:4px 0 2px; color:var(--dim); }
  #dbggpulegend[hidden] { display:none; }
  #dbggpulegend i, #dbgspulegend i { display:inline-block; width:10px; height:8px; border:2px solid; margin-right:5px; vertical-align:-1px; }
  #dbgfifo { margin:4px 0 0; padding:0; list-style:none; white-space:pre; max-height:6.5em; overflow:auto; }
  #dbgfifo .head { color:var(--dim); } #dbgfifo .full { color:var(--err); } #dbgfifo .cmd { color:var(--glow); }
  #dbgfifo .now { color:var(--warn); } #dbgfifo .word { padding-left:12px; }
  #dbgspu { font-size:11px; }
  #dbgspuhead { margin:0; white-space:pre; }
  #dbgspustrip { width:100%; height:32px; image-rendering:pixelated; display:block; cursor:pointer; }
  #dbgspuvoices { border-collapse:collapse; } #dbgspuvoices td { padding:0 10px 0 0; white-space:pre; }
  #dbgspuvoices tr.off { color:var(--dim); }
  #dbgspuvoices .lvl { display:inline-block; height:6px; background:var(--glow); margin-right:4px; }
  /* the Mega Drive's VDP (web/panels/md-vdp.js) */
  #dbgmdview canvas { width:100%; object-fit:contain; image-rendering:pixelated; background:#000; display:block; }
  #dbgmdsprites { margin:4px 0 0; padding:0; list-style:none; white-space:pre; max-height:8em; overflow:auto; }
  #dbgmdsprites[hidden], #dbgmdpal[hidden] { display:none; }
  #dbgmdvdplines { margin:4px 0 0; white-space:pre; font-size:11px; }
  h3.tabs button { font:inherit; background:none; border:0; color:var(--dim); cursor:pointer; padding:0 8px 0 0; }
  h3.tabs button.on { color:var(--bone); text-decoration:underline; }
  /* the editor's tints: the machine's lines and the breakpoints */
  #dbglines { position:absolute; inset:0; pointer-events:none; overflow:hidden; }
  #dbglines div { position:absolute; left:0; right:0; }
  .dbg-s0 { background:#7dff4f12; } .dbg-s1 { background:#7dff4f1c; } .dbg-s2 { background:#7dff4f2a; }
  .dbg-s3 { background:#7dff4f3a; } .dbg-s4 { background:#7dff4f60; }
  .dbg-bp { background:#ff6b5b30; box-shadow:inset 3px 0 var(--err); }
```

Also delete the `.legacy-dbg` rules.

- [ ] **Step 5: Start and stop the session from the page (`web/app.js`)**

1. Imports: replace `import { openDebugger } from "./debugger.js";` with

```js
import { createSession } from "./debugger.js";
import { PSX, loadBios } from "./psx-view.js";
import { MD } from "./md-view.js";
import { MODE_OF } from "./desk/layouts.js";
```

2. In `panelContext`, `session: () => null` becomes `session: () => session`. Declare, before `panelContext`:

```js
// the cycle-level debugger (web/debugger.js): one session at a time, its windows in web/panels/
const MACHINES = { psx: PSX, genesis: MD };
let session = null;
let bios; // OpenBIOS (web/bios), looked for the first time the PlayStation is debugged; null if missing
```

3. Replace the Task 2 `$("debug").onclick` and `stopDebugging` with:

```js
async function startDebugging() {
  run();
  if (!lastResult?.ok) return;
  const target = $("target").value, desc = MACHINES[target];
  if (!desc) return;
  stopDebugging();
  if (target === "psx" && bios === undefined) bios = await loadBios();
  const useBios = target === "psx" && !!bios && localStorage.getItem("necro.openbios") === "1";
  session = createSession({
    Debugger, target, exe: lastResult.bytes, listing: lastResult.listing, desc,
    emit: (event, value) => bus.emit(event, value),
    frame: (fn) => requestAnimationFrame(fn),
    gamepads: () => (navigator.getGamepads ? [...navigator.getGamepads()].filter(Boolean) : []),
    options: { bios, useBios },
  });
  $("dbgbioslabel").hidden = target !== "psx";
  $("dbgbios").disabled = !bios;
  $("dbgbios").checked = useBios;
  $("dbgbioslabel").title = bios
    ? "Restart through OpenBIOS: the kernel boots, then the program is side-loaded at its shell"
    : "web/bios/openbios.bin is missing: build it with tools/bios/build-openbios.sh, then run tools/build-web.sh";
  $("dbgbar").hidden = false;
  editor.setReadOnly(true);
  desktop.setMode(MODE_OF[target]);
  session.restart();
}

/** Closes the debugger: its windows go with the debugging layout, and the editor is editable again. */
function stopDebugging() {
  if (!session) return;
  const s = session;
  session = null;
  desktop.setMode("edit");
  s.close();
  $("dbgbar").hidden = true;
  editor.setReadOnly(false);
  editor.setBars([]);
}

// the editor follows the machine: the lines it is at and the breakpoints, tinted; paused, the
// line it is at is scrolled into view
function drawLines(s) {
  if (!session || !s) return;
  editor.setBars([...session.breakpoints.map(([line]) => [line, "dbg-bp"]), ...session.desc.sourceLines(s)]);
}
bus.on("refresh", ({ s }) => {
  if (!session) return;
  $("dbgpos").textContent = `cycle ${s.cycle.toLocaleString()} · ${session.desc.position(s)}`;
  drawLines(s);
  if (!session.running) {
    const line = session.desc.focusLine(s);
    if (line) editor.reveal(line);
  }
});
bus.on("breakpoints", () => drawLines(session?.state));
bus.on("running", (on) => { $("dbgrun").textContent = on ? "Stop" : "Run"; });
bus.on("stop", (stop) => {
  const kind = session?.desc.stopWindow(stop);
  if (kind) desktop.open(kind);
});

$("debug").onclick = () => startDebugging().catch((e) => toast(String(e)));
$("dbgbacki").onclick = () => session?.stepInstr(-1);
$("dbgbackc").onclick = () => session?.stepCycle(-1);
$("dbgfwdc").onclick = () => session?.stepCycle(1);
$("dbgfwdi").onclick = () => session?.stepInstr(1);
$("dbgrun").onclick = () => session?.toggleRun();
$("dbgcursor").onclick = () => session?.runToLine(editor.caretLine());
$("dbgclose").onclick = stopDebugging;
$("dbgbios").onchange = () => {
  localStorage.setItem("necro.openbios", $("dbgbios").checked ? "1" : "0");
  session?.restart({ bios, useBios: $("dbgbios").checked });
};

// Keys while debugging: ←/→ step by instruction, Shift+←/→ by cycle, F5 runs or stops, F9 sets
// or clears a breakpoint on the caret's line. While it runs, the pad's keys (web/pad.js) press
// port 1's pad instead. Detached windows forward their keys here (web/desk/detach.js).
function onKey(e) {
  const S = session;
  if (!S) return;
  if (e.ctrlKey || e.altKey || e.metaKey) return; // the browser's own shortcuts
  if (e.target !== editor.ta && e.target.closest?.("input, select, textarea, [contenteditable]")) return;
  if (S.running && e.key !== "F5" && S.pad.key(e.code, true)) {
    e.preventDefault();
    return;
  }
  if (e.key === "F5") {
    e.preventDefault();
    S.toggleRun();
  } else if (e.key === "F9") {
    e.preventDefault();
    S.toggleBreakpoint(editor.caretLine());
  } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
    e.preventDefault();
    const n = e.key === "ArrowLeft" ? -1 : 1;
    if (e.shiftKey) S.stepCycle(n); else S.stepInstr(n);
  }
}
function onKeyUp(e) {
  if (session?.running) session.pad.key(e.code, false);
}
document.addEventListener("keydown", onKey);
document.addEventListener("keyup", onKeyUp);
window.addEventListener("blur", () => session?.pad.release());
```

`onKey` and `onKeyUp` must be declared before `createDesktop` is called if Task 7 passes them to it; function declarations are hoisted, so their place in the file doesn't matter.

4. The Windows menu skips nothing any more: delete `|| p.kind === "legacy-debugger"`.

- [ ] **Step 6: Remove the old debugger**

- `web/debugger.js`: delete `VIEWS`, `current`, `opening`, `closeDebugger`, `openDebugger` (old lines 19–23 and 73–531), the `playSamples` import and the `padHtml, drawPad` names in the pad import, and the line `export { STAGES, gteLines } from "./psx-view.js";` if nothing imports them from here (`grep -rn "from \"../../../web/debugger.js\"" tools/web/tests` and `grep -rn "debugger.js" web` show who does; keep the re-export if a test uses it). Update the file's opening comment to say it is the session (no DOM) and the helpers its windows share.
- `web/psx-view.js`: delete `mountView` and the `mountGpuView`/`mountSpuView` imports; update its opening comment (the PlayStation's description for the session and its windows).
- Delete `web/panels/legacy-debugger.js`.

- [ ] **Step 7: Run the tests**

Run: `node tools/web/run_tests.mjs`
Expected: every test passes. If `debugger view: helpers` in `debugger.test.mjs` imported something deleted in Step 6, it was the old view's; import it from where it lives now (`psx-view.js`) rather than keeping dead code.

- [ ] **Step 8: Check it in the browser**

On `examples/psx` (pick a polygon example and an SPU one from Examples):
- Debug switches to the PlayStation layout: Source, CPU, Memory, GPU, GTE, SPU, Pad 1, Status, Find and Timeline; Output is minimized in the taskbar.
- ←/→, Shift+←/→, F5, F9 and To caret work as before; the editor tints the pipeline's lines and breakpoints; the Status window lists breakpoints, each with ×.
- The timeline zooms, scrolls, scrubs and seeks; the GPU draws; the SPU plays ▶ and ▶| (sound is heard); a voice's address opens a Memory window at it, and a second Memory window can be opened from Windows ▾.
- A stop on an SPU IRQ (check the SPU's box) brings the SPU window to the front.
- OpenBIOS restarts through the BIOS when checked.
- Rearrange the windows, Close, Debug again: the debugging layout comes back as left; Close returns to the editing layout.
- On a Mega Drive example: the CPU (68000), Memory, Pad 1, Status, Find and Timeline windows; no VDP window yet (Task 7).

- [ ] **Step 9: Commit**

```bash
git add -A web/panels web/app.js web/index.html web/debugger.js web/psx-view.js tools/web/tests
git commit -m "Give each of the debugger's panels a window: CPU, memory, status, find, timeline, pad, and the PlayStation's GPU, GTE and SPU, with the controls in the menu bar and a layout of its own"
```

---

### Task 7: The Mega Drive's VDP in a window

**Files:**
- Create: `web/panels/md-vdp.js`
- Modify: `web/md-view.js` (remove `mountView`), `web/panels/index.js`
- Test: `tools/web/tests/desk.test.mjs` (the md layout is complete)

**Interfaces:**
- Consumes: `layout`, `frameRgba`, `spriteList`, `planePixels`, `pixelSource`, `vdpLines`, `tilePixels`, and the module's private `cellEntry`, `nibble`, `cramTable`, `indexRgba` (exported here), from `web/md-view.js`.
- Produces: kind `md-vdp` (state `{ tab, pal }`).

- [ ] **Step 1: Tighten the registry test**

In `desk: every panel is registered…`, replace the `md` line with `for (const w of defaultLayout("md")) assert(PANELS[w.kind], "md layout: " + w.kind);` and add `assertEqual(PANELS["md-vdp"].modes, ["md"], "the VDP for the Mega Drive");`.

Run: `node tools/web/run_tests.mjs desk`
Expected: FAIL, `md layout: md-vdp`.

- [ ] **Step 2: Write `web/panels/md-vdp.js`**

Export from `web/md-view.js` the helpers the panel needs that are private today: add `export` to `cellEntry`, `nibble`, `cramTable`, `indexRgba` (and `hex` as `export const hex`). Then create the panel: its body is `mountView`'s VDP code (old `md-view.js` lines 237–298 and 300–395), unchanged except for the replacements listed after it.

```js
// The Mega Drive's VDP: the display, the planes, the window, the sprites, the tiles and CRAM over
// one canvas, decoded here from the VDP's memories (web/md-view.js), with its registers, latch,
// FIFO and DMA under it. The memories are read only on a full refresh and only those the open
// tab draws: while the program runs (light refreshes) the picture keeps the last one read, with
// the beam moving. Hovering the picture says what is under the pointer.

import {
  layout, frameRgba, spriteList, planePixels, pixelSource, vdpLines, cellEntry, nibble, cramTable, indexRgba, hex,
} from "../md-view.js";

const TILES_ROW = 64; // tiles per row in the Tiles tab: 2048 tiles are 512x256 pixels
const SWATCH = 16;
const TABS = ["display", "a", "b", "window", "sprites", "tiles", "cram"];

export default {
  kind: "md-vdp",
  title: "VDP",
  multi: false,
  modes: ["md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<h3 class="tabs" id="dbgmdtabs"><button data-tab="display" class="on">Display</button><button data-tab="a">Plane A</button>`
      + `<button data-tab="b">Plane B</button><button data-tab="window">Window</button><button data-tab="sprites">Sprites</button>`
      + `<button data-tab="tiles">Tiles</button><button data-tab="cram">CRAM</button>`
      + `<select id="dbgmdpal" aria-label="The tiles' palette" hidden><option value="0">palette 0</option><option value="1">palette 1</option>`
      + `<option value="2">palette 2</option><option value="3">palette 3</option></select></h3>`
      + `<div id="dbgmdview"><canvas id="dbgmdcanvas" width="320" height="224"></canvas><div id="dbgmdinfo" class="t-dim"></div>`
      + `<ul id="dbgmdsprites" hidden></ul><pre id="dbgmdvdplines"></pre></div>`;
    const $ = (id) => root.querySelector("#" + id);
    const canvas = $("dbgmdcanvas"), g = canvas.getContext("2d"), info = $("dbgmdinfo");
    const palSelect = $("dbgmdpal"), spriteUl = $("dbgmdsprites");
    const ImageDataOf = root.ownerDocument.defaultView.ImageData;
    let tab = TABS.includes(ctx.state.tab) ? ctx.state.tab : "display";
    if (ctx.state.pal !== undefined) palSelect.value = String(ctx.state.pal);

    // … the moved code: pic, images, imageOf, planeBuf, applyTab, setTab, the hover listeners,
    // show, paint, regsOf, pri, sourceText, drawFrame, drawPlane, drawTiles, drawCram, drawVdp …

    const S = () => ctx.session();
    const redraw = ({ light = false } = {}) => {
      const sess = S();
      if (sess?.dbg && sess.state) drawVdp(sess.state, sess.dbg, light);
    };
    ctx.on("refresh", ({ s, light }) => { const dbg = S()?.dbg; if (dbg) drawVdp(s, dbg, light); });
    applyTab(tab);
    redraw();
    return { state: () => ({ tab, pal: +palSelect.value }) };
  },
};
```

Replace the comment with the moved code, changing only:
- `ctx` (the 2D context in the old code) → `g`, since `ctx` is now the panel's context;
- `new ImageData(w, h)` → `new ImageDataOf(w, h)`;
- `listen(el, ev, fn)` → `el.addEventListener(ev, fn)`;
- `document.querySelectorAll("#dbgmdtabs [data-tab]")` → `root.querySelectorAll("#dbgmdtabs [data-tab]")`;
- `setTab(name)` calls `applyTab(name); redraw();` instead of `applyTab(name); refresh();`, and `palSelect`'s change listener calls `redraw()`;
- drop the `$("dbgmdbig")` listener and `view.classList.toggle("big")` (a window is resized instead);
- `drawVdp` keeps its body (`$("dbgmdvdplines")` now finds the element inside `root`).

Do not move `drawCpu`, `drawRegs`, `drawSystem`: `MD.cpuSections` (Task 5) replaced them.

- [ ] **Step 3: Remove `mountView` from `web/md-view.js`**

Delete `mountView` (and `TILES_ROW`, `SWATCH`, which moved), update the opening comment (the Mega Drive's description and the VDP's decoding; the VDP window is `web/panels/md-vdp.js`), and register `md-vdp` in `web/panels/index.js` after `psx-spu`.

- [ ] **Step 4: Run the tests**

Run: `node tools/web/run_tests.mjs`
Expected: every test passes (`mdview.test.mjs` tests the decoding, which didn't move).

- [ ] **Step 5: Check it in the browser**

On `examples/genesis/sprites.s` and `scroll.s`: Debug opens the VDP window beside the CPU's; every tab draws; Tiles shows the palette picker; hovering says what is under the pointer; the beam moves while running; resizing the window scales the picture.

- [ ] **Step 6: Commit**

```bash
git add web/panels web/md-view.js tools/web/tests/desk.test.mjs
git commit -m "Give the Mega Drive's VDP view a window of its own"
```

---

### Task 8: Detaching windows into their own browser windows

**Files:**
- Create: `web/desk/detach.js`
- Modify: `web/desk/desktop.js`, `web/app.js`, `web/index.html`

**Interfaces:**
- Consumes: the desktop (Tasks 2–3); `onKey`, `onKeyUp` (`web/app.js`, Task 6).
- Produces: `detachBody({ opener, body, title, rect, keys, onClosed })` → the popup or null. `createDesktop` takes `keys: { down(e), up(e) }`. The desktop gains `detach(id)`; a window's ⧉ button detaches it.

- [ ] **Step 1: Check that a live panel survives the move (the spec's first check)**

On the Task 7 build, debug a PlayStation example and, in the page's console:

```js
const body = document.querySelector(".win-body:has(#dbggpucanvas)");
const w = window.open("", "", "popup,width=700,height=500");
for (const el of document.head.querySelectorAll("style")) w.document.head.append(w.document.importNode(el, true));
w.document.body.append(w.document.adoptNode(body));
```

then step with → in the page. The GPU picture and FIFO in the popup must change with each step, and the VRAM/display select must still work. Close the popup. Write down the result in the task report.

- If it works: go on with Step 2 as written (the panel is moved).
- If the canvas stops drawing or listeners are lost: go on with Step 2, then apply Step 3's fallback.

- [ ] **Step 2: Write `web/desk/detach.js` and detach from the desktop**

`web/desk/detach.js`:

```js
// Detaching a window into its own browser window: a popup of the same page context, with the
// page's styles and base URL copied in and the window's body moved there. The panel in the body
// keeps running: nothing is rebuilt, and it reaches the machine as before. The popup's keys go to
// the page's shortcuts, and when the popup goes away the desktop takes the body back.

/** Moves `body` into a new browser window. `opener`: the page's window; `title`; `rect`: the size
 * to open at; `keys`: { down(e), up(e) } for the popup's keys; `onClosed()`: the popup is going
 * away (its body can still be taken back). Returns the popup, or null when the browser blocked it. */
export function detachBody({ opener, body, title, rect, keys, onClosed }) {
  const w = Math.max(200, Math.round(rect.w)), h = Math.max(100, Math.round(rect.h));
  const popup = opener.open("", "", `popup,width=${w},height=${h}`);
  if (!popup) return null;
  const src = opener.document, doc = popup.document;
  doc.title = title;
  const base = doc.createElement("base");
  base.href = src.baseURI;
  doc.head.append(base);
  for (const el of src.head.querySelectorAll("style, link[rel=stylesheet]")) doc.head.append(doc.importNode(el, true));
  doc.body.className = "detached";
  doc.body.append(doc.adoptNode(body));
  doc.addEventListener("keydown", keys.down);
  doc.addEventListener("keyup", keys.up);
  let gone = false;
  popup.addEventListener("pagehide", () => {
    if (gone) return;
    gone = true;
    onClosed();
  });
  return popup;
}
```

In `web/desk/desktop.js`:

1. `import { detachBody } from "./detach.js";`, and `createDesktop` takes `keys = { down() {}, up() {} }` among its options.
2. After `let lastDesk = null;` add `const pending = new Set(); // windows that were detached before a reload: their taskbar entry detaches them again`.
3. In `open`, after `w.frame.setRolled(rolled);` add `w.frame.setDetachable(true);`, and make `setTitle` keep the taskbar and a popup in step:

```js
        setTitle: (t) => {
          if (w.frame.title === t) return;
          w.frame.setTitle(t);
          if (w.popup) w.popup.document.title = t;
          renderTaskbar(topId());
        },
```

with `const topId = () => [...order].reverse().find((id) => shown(wins.get(id)));` defined above `redraw`, and `redraw` using `const top = topId();`.
4. Replace `function detach() {}` and its comment with:

```js
  /** Moves the window into its own browser window; it comes back when that window is closed. */
  function detach(id) {
    const w = wins.get(id);
    if (!w || w.detached) return;
    const popup = detachBody({
      opener: view, body: w.frame.body, title: w.frame.title, rect: w.frame.rect, keys, onClosed: () => dock(id),
    });
    if (!popup) {
      toast("The browser blocked the new window: allow pop-ups for this page to detach windows");
      return;
    }
    pending.delete(id);
    w.detached = true;
    w.popup = popup;
    observe(w);
    redraw();
    changed();
  }

  /** Takes a detached window's body back into its window on the desktop. */
  function dock(id) {
    const w = wins.get(id);
    if (!w || !w.detached) return;
    w.detached = false;
    w.popup = null;
    w.frame.el.insertBefore(doc.adoptNode(w.frame.body), w.frame.el.querySelector(".win-edge"));
    observe(w);
    redraw();
    changed();
  }
```

5. In `close`, after `wins.delete(id);` add `pending.delete(id);`.
6. In `snapshot`, `detached: w.detached` becomes `detached: w.detached || pending.has(w.id)`.
7. In `applyLayout`, an item with `detached: true` is opened (or moved) docked and remembered: after `open(...)` keep its id (`const id = open(...)`) and `if (item.detached && id) pending.add(id)`; for an already open window `if (item.detached) pending.add(had.id)`.
8. In `renderTaskbar`, a pending window's button says so and detaches it:

```js
      if (pending.has(w.id)) {
        b.textContent = "⧉ " + w.frame.title;
        b.title = "It was in its own browser window: click to put it back there";
        b.classList.add("pending");
        b.onclick = () => detach(w.id);
      }
```

(after the button's normal `onclick` is set, so this one wins).
9. In `start`, after the layout is applied: `if (pending.size) toast(`${pending.size} window${pending.size === 1 ? " was" : "s were"} in a browser window of ${pending.size === 1 ? "its" : "their"} own: click ⧉ in the taskbar to detach ${pending.size === 1 ? "it" : "them"} again`);`
10. Closing the page closes its popups, after the layout is saved (the `pagehide` listener that saves is already there; add this one after it):

```js
  view.addEventListener("pagehide", () => {
    for (const w of wins.values()) w.popup?.close();
  });
```

11. Return `detach` with the other functions.

In `web/app.js`, pass `keys: { down: (e) => onKey(e), up: (e) => onKeyUp(e) }` to `createDesktop`.

In `web/index.html`'s styles add:

```css
  body.detached > .win-body { flex:1; }
  #taskbar button.pending { border-style:dashed; }
```

- [ ] **Step 3 (only if Step 1 failed): Remount in the popup instead of moving the panel**

Factor the mounting in `open` into `function mountInto(w)` (it aborts `w.ac` and unmounts what was mounted if anything, makes a new `AbortController`, empties `w.frame.body`, and mounts `panels[w.kind]` with `context({ id: w.id, kind: w.kind, state: stateOf(w), signal: w.ac.signal, setTitle, close })`). In `detach`, before `detachBody`, read `const st = stateOf(w)` and after it succeeds set `w.state = st` and call `mountInto(w)`; in `dock`, after moving the body back, call `mountInto(w)` the same way. Panels already rebuild from the session's state, so nothing else changes.

- [ ] **Step 4: Run the tests**

Run: `node tools/web/run_tests.mjs`
Expected: every test passes (the no-global-DOM test covers `detach.js`).

- [ ] **Step 5: Check it in the browser**

- Debug a PlayStation example; ⧉ on the GPU window opens it in a browser window of its own; its taskbar entry says ⧉ and brings it forward.
- Step with ←/→ and run with F5 while the popup has the focus: the GPU picture follows, and so do the docked windows.
- Detach the SPU window: ▶ plays sound from the popup.
- Detach the Source window: typing, Ctrl+Enter and F1 work in it.
- Close the popup: the window is back on the desktop where it was, drawing.
- Detach two windows, reload: they are on the desktop, their taskbar entries marked ⧉ (dashed), a toast says so; clicking one detaches it again.
- Block pop-ups for the page and click ⧉: the toast says the browser blocked it, and the window stays.

- [ ] **Step 6: Commit**

```bash
git add web/desk web/app.js web/index.html
git commit -m "Detach any of the playground's windows into a browser window of its own: the panel keeps running there, keys still step the debugger, and closing it docks the window back"
```

---

### Task 9: Small screens

**Files:**
- Modify: `web/desk/desktop.js`, `web/index.html`

**Interfaces:**
- Produces: below 800 px of width the desktop shows one window at a time, filling it; the taskbar switches between them. No dragging, resizing, rolling, detaching or saving there.

- [ ] **Step 1: One window at a time in `web/desk/desktop.js`**

After `const view = doc.defaultView;` add:

```js
  // below 800 px of width: one window at a time, filling the desktop, switched from the taskbar
  const narrow = view.matchMedia("(max-width: 800px)");
  const compact = () => narrow.matches;
  narrow.addEventListener("change", () => redraw());
```

- In `redraw`, start with `root.classList.toggle("compact", compact());` and hide every window but the top one when compact: `w.frame.setHidden(!shown(w) || (compact() && id !== top));`.
- In `open`'s `onDrag`, return `w.frame.rect` unchanged when `compact()`.
- In `roll` and `detach`, return at once when `compact()`.
- In `changed` and `saveNow`, don't save when `compact()` (`if (quiet || compact()) return;` and `if (!quiet && !compact()) saveLayout(…)`).

- [ ] **Step 2: The styles (`web/index.html`)**

```css
  /* small screens (web/desk/desktop.js): one window at a time, filling the desktop */
  #desktop.compact .win { left:0 !important; top:0 !important; right:0; bottom:0; width:auto !important; height:auto !important; border-radius:0; }
  #desktop.compact .win.rolled .win-body { display:block; }
  #desktop.compact .win-edge, #desktop.compact .win-roll, #desktop.compact .win-detach { display:none; }
  #desktop.compact .win-title { cursor:default; }
```

- [ ] **Step 3: Run the tests**

Run: `node tools/web/run_tests.mjs`
Expected: every test passes.

- [ ] **Step 4: Check it in the browser**

Resize the browser pane to 375 px wide (mobile): one window fills the desktop; the taskbar switches between Source and Output; Debug works, switching between its windows from the taskbar. Back to desktop width: the layout is as it was before narrowing (nothing was saved while narrow).

- [ ] **Step 5: Commit**

```bash
git add web/desk/desktop.js web/index.html
git commit -m "On small screens the playground shows one window at a time, switched from the taskbar"
```

---

### Task 10: The VS Code panel shares the GPU and SPU windows' markup, and the docs

**Files:**
- Modify: `editors/vscode/panel/machine.html`, `editors/vscode/panel/machine.js`, `tools/editors/build.mjs`, `README.md`, `web/tools/README.md`

**Interfaces:**
- Consumes: `html` exported by `web/panels/psx-gpu.js` and `web/panels/psx-spu.js` (Task 6).

- [ ] **Step 1: Build the tabs from the panels' markup**

In `editors/vscode/panel/machine.html`, empty the GPU section and the SPU's `#dbgspu`:

```html
<section id="gpu" hidden></section>

<section id="spu" hidden>
  <h3>SPU</h3>
  <div id="dbgspu"></div>
</section>
```

and in its styles rename `.row` to `.dbg-row` and add `.spu-break { display:none; }` (the panel sets no SPU breakpoints).

In `editors/vscode/panel/machine.js`, add to the imports

```js
import { html as gpuHtml } from "./panels/psx-gpu.js";
import { html as spuHtml } from "./panels/psx-spu.js";
```

and right after `const $ = (id) => document.getElementById(id);`:

```js
// the GPU and SPU tabs' markup is the playground's windows' (web/panels/)
$("gpu").innerHTML = gpuHtml;
$("dbgspu").innerHTML = spuHtml;
```

Update the file's opening comment: the build also copies `web/panels/psx-gpu.js` and `psx-spu.js` into `lib/views/panels/`.

In `tools/editors/build.mjs`, after the line copying the views (line 188), add:

```js
  mkdirSync(join(lib, "views", "panels"), { recursive: true });
  for (const f of ["psx-gpu.js", "psx-spu.js"]) copyFileSync(join(root, "web", "panels", f), join(lib, "views", "panels", f));
```

- [ ] **Step 2: Run the editors' tests**

Run: `node tools/editors/build.mjs && node tools/editors/build.mjs --check && node tools/editors/test-panel.mjs && node tools/editors/test-debug.mjs`
Expected: the build is up to date and every panel and debug test passes. If `test-panel.mjs` checks the files under `lib/views/`, add the two panels to what it expects.

- [ ] **Step 3: Check the VS Code panel**

Run `code --extensionDevelopmentPath=X:\necroassembler\editors\vscode X:\necroassembler\examples\psx`, debug a PlayStation example, open the Machine panel: the GPU tab draws and switches VRAM/display; the SPU tab shows the voices without the "break on" boxes and ▶ plays.

- [ ] **Step 4: The docs**

In `README.md`, after the paragraph that ends with `` `node tools/web/run_tests.mjs` checks that what they emit assembles. `` (the Tools paragraph), add:

```markdown
The playground is a desktop: the editor, the output, every tool, the reference and each of the
debugger's panels is a window that moves, resizes, snaps to the desktop's edges and to the other
windows, rolls up to its title bar (double-click it) and minimizes to the taskbar. ⧉ detaches a
window into a browser window of its own, where it keeps working: keys pressed there still step the
debugger, and closing it puts the window back. **Windows** opens the mode's windows, tiles them or
resets the layout. The layout is remembered per mode: one for editing and one for debugging each
machine. Below 800 pixels of width, one window shows at a time.
```

In the **Debugger** section's first paragraph, change "a column shows the stages … the bottom strip is a timeline" so it speaks of windows: replace `a column shows the stages with the cause of any stall, the registers, the system's state and memory (RAM, scratchpad, VRAM, sound RAM), the column beside it always shows the GPU's VRAM or display and, in tabs, the GTE's registers and the SPU's voices, and the bottom strip is a timeline` with `the CPU window shows the stages with the cause of any stall, the registers and the system's state, Memory windows show RAM, scratchpad, VRAM or sound RAM, the GPU, GTE and SPU windows show the GPU's VRAM or display, the GTE's registers and the SPU's voices, the Status window why it stopped and the breakpoints, and the Timeline window is a timeline`; change `(the SPU tab plays it)` to `(the SPU window plays it)`, and `the on-screen pad under the GPU view` to `the Pad 1 window`. The step, run and close buttons are in the menu bar while debugging: add `The debugger's buttons are in the menu bar while it runs.` at the end of the paragraph that lists the keys (the one ending `set with F9 on a line.`, in the middle of the first paragraph: put the sentence right after it).

In `web/tools/README.md`, the first paragraph: "lists tools for the selected target" → "lists tools for the selected target; each opens in a window of its own, and several can be open at once". In the `ctx` table, `ctx.close()` now closes the tool's window (no change of wording needed if it just lists `ctx.close()`).

- [ ] **Step 5: Run every test**

Run: `node tools/web/run_tests.mjs && node tools/editors/test-panel.mjs && node tools/editors/test-debug.mjs`
Expected: everything passes (`docs.test.mjs` checks the README's examples still assemble).

- [ ] **Step 6: Commit**

```bash
git add editors/vscode/panel tools/editors/build.mjs README.md web/tools/README.md
git commit -m "Share the GPU and SPU windows' markup with the VS Code Machine panel, and describe the playground's desktop in the README"
```
