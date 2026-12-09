// The playground's desktop (web/desk/): window geometry, the event bus and the default layouts.
import { test, assert, assertEqual } from "../harness.mjs";
import {
  SNAP, MIN_W, MIN_H, TITLE_H, KEEP_W, clampRect, snapMove, snapResize, toFractions, fromFractions,
  tile, raise, serializeLayout, parseLayout,
} from "../../../web/desk/geometry.js";
import { createBus } from "../../../web/desk/bus.js";
import { DEFAULTS, MODE_OF, defaultLayout, layoutKey, loadLayout, saveLayout, matchWindows } from "../../../web/desk/layouts.js";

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
  assertEqual(snapMove({ x: 3, y: 300, w: 100, h: 100 }, [{ x: 107, y: 0, w: 10, h: 10 }], desk).x, 0, "the nearest line wins");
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
        if (/(^|[^.\w$/])(document|window)\s*[.[(]/.test(line)) bad.push(`${dir}/${f}:${i + 1}: ${line.trim()}`);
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
  for (const kind of ["tool", "reference"]) {
    assert(PANELS[kind], kind + " is registered");
    assertEqual(PANELS[kind].multi, true, kind + " can be opened more than once");
    assertEqual(PANELS[kind].modes, ["edit", "psx", "md"], kind + " in every mode");
  }
  for (const w of defaultLayout("edit")) assert(PANELS[w.kind], "edit layout: " + w.kind);
});

test("desk: a layout reuses the open windows of its kinds, each once, and leaves the rest to open", () => {
  const ws = [
    { id: 1, kind: "editor", s: {} }, { id: 2, kind: "memory", s: { address: 16 } },
    { id: 3, kind: "memory", s: { address: 32 } }, { id: 4, kind: "tool", s: { name: "a" } },
  ];
  const multi = (k) => k === "memory" || k === "tool", stateOf = (w) => w.s;
  const items = [
    { kind: "editor", state: {} }, { kind: "memory", state: { address: 32 } },
    { kind: "memory", state: { address: 16 } }, { kind: "memory", state: { address: 48 } },
    { kind: "tool", state: { name: "a" } }, { kind: "tool", state: { name: "a" } },
  ];
  assertEqual(matchWindows(ws, items, multi, stateOf).map((w) => w?.id ?? null), [1, 3, 2, null, 4, null], "matches");
  const mem = [{ kind: "memory", state: {} }];
  assertEqual(matchWindows([ws[1]], [mem[0], mem[0]], multi, () => ({})).map((w) => w?.id ?? null), [2, null], "the same window is not claimed twice");
});
