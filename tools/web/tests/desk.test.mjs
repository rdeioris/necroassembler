// The playground's desktop (web/desk/): window geometry, the event bus and the default layouts.
import { test, assert, assertEqual } from "../harness.mjs";
import {
  SNAP, MIN_W, MIN_H, TITLE_H, KEEP_W, clampRect, snapMove, snapResize, toFractions, fromFractions,
  tile, raise, serializeLayout, parseLayout,
} from "../../../web/desk/geometry.js";
import { createBus } from "../../../web/desk/bus.js";
import { DEFAULTS, MODE_OF, defaultLayout, layoutKey, loadLayout, saveLayout, matchWindows } from "../../../web/desk/layouts.js";

import * as docks from "../../../web/desk/docks.js";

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
  for (const mode of ["edit", "psx"]) for (const w of defaultLayout(mode)) assert(PANELS[w.kind], `${mode} layout: ${w.kind}`);
  for (const w of defaultLayout("md")) assert(PANELS[w.kind], "md layout: " + w.kind);
  assertEqual(PANELS["md-vdp"].modes, ["md"], "the VDP for the Mega Drive");
  assertEqual(PANELS.memory.multi, true, "memory can be opened more than once");
  for (const kind of ["registers", "stop", "find", "timeline", "pad"]) assertEqual(PANELS[kind].modes, ["psx", "md"], kind + " when debugging");
  for (const kind of ["psx-gpu", "psx-gte", "psx-spu"]) assertEqual(PANELS[kind].modes, ["psx"], kind + " for the PlayStation");
  assert(!PANELS["legacy-debugger"], "the old debugger window is gone");
});

// A stand-in for a window's body, permissive enough for a panel to build into: every element a
// panel looks for is a stub of its own, the same one each time it asks with the same selector.
function fakeElement(doc) {
  const found = new Map();
  return {
    ownerDocument: doc, innerHTML: "", textContent: "", value: "", title: "", className: "", hidden: false,
    dataset: {}, style: {}, offsetParent: null, clientWidth: 0, clientHeight: 0, scrollTop: 0, width: 0, height: 0,
    classList: { add() {}, remove() {}, toggle() {}, contains: () => false },
    addEventListener() {}, removeEventListener() {}, append() {}, replaceChildren() {}, setAttribute() {},
    setPointerCapture() {}, focus() {}, closest: () => null,
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 0, height: 0 }),
    getContext: () => new Proxy({}, { get: () => () => {} }),
    querySelector(sel) {
      if (!found.has(sel)) found.set(sel, fakeElement(doc));
      return found.get(sel);
    },
    querySelectorAll: () => [],
  };
}
function fakeRoot() {
  const view = {
    ResizeObserver: class { observe() {} disconnect() {} },
    requestAnimationFrame: () => 0, devicePixelRatio: 1,
    getComputedStyle: () => ({ lineHeight: "20px", paddingTop: "0px" }),
  };
  const doc = { defaultView: view };
  doc.createElement = () => fakeElement(doc);
  return fakeElement(doc);
}

test("panels: every panel mounts, unmounts and gives its state", async () => {
  for (const [kind, panel] of Object.entries(PANELS)) {
    const ac = new AbortController();
    const ctx = {
      id: 1, kind, state: {}, signal: ac.signal, session: () => null,
      on() {}, setTitle() {}, close() {}, open() {},
      app: {
        toolContext: () => ({}), target: () => "psx",
        referenceIndex: () => Promise.resolve(null),
      },
    };
    const mounted = panel.mount(fakeRoot(), ctx) ?? {};
    if (mounted.state) assert(typeof mounted.state() === "object" && mounted.state() !== null, kind + ": state is an object");
    ac.abort();
    mounted.unmount?.();
  }
  await new Promise((r) => setTimeout(r, 0)); // what the panels queued (a missing tool closes itself)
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
  const open = { id: 9, kind: "memory", s: { space: "cpu", addr: 64 } };
  assertEqual(matchWindows([open], [{ kind: "memory", state: {} }], multi, stateOf).map((w) => w?.id ?? null), [9], "an empty-state item reuses a Memory window with an address");
  assertEqual(matchWindows([open], [{ kind: "memory" }, { kind: "memory", state: {} }], multi, stateOf).map((w) => w?.id ?? null), [9, null], "two empty-state items claim one window once");
  assertEqual(matchWindows([{ id: 8, kind: "tool", s: { id: 1 } }], [{ kind: "tool", state: { id: 2 } }], multi, stateOf).map((w) => w?.id ?? null), [null], "a tool with another id doesn't match");
});

// A desktop in a stand-in page: enough of the DOM for window.js, desktop.js and detach.js, with a
// page that can open popups (or refuse to) and fire pagehide.
import { createDesktop } from "../../../web/desk/desktop.js";

function fakeEvents(o) {
  const ls = {};
  o.addEventListener = (type, fn) => { (ls[type] ??= []).push(fn); };
  o.removeEventListener = () => {};
  o.fire = (type, e = {}) => { for (const fn of ls[type] ?? []) fn(e); };
  return o;
}
function fakeDom(view) {
  const doc = fakeEvents({ defaultView: view, title: "", baseURI: "http://127.0.0.1/" });
  const el = (tag) => {
    const classes = new Set(), found = new Map();
    const e = fakeEvents({
      tagName: tag.toUpperCase(), ownerDocument: doc, children: [], style: {}, dataset: {}, textContent: "", title: "",
      hidden: false, className: "", clientWidth: 1000, clientHeight: 600, onclick: null,
      classList: {
        add: (c) => classes.add(c), remove: (c) => classes.delete(c), contains: (c) => classes.has(c),
        toggle: (c, on = !classes.has(c)) => (on ? classes.add(c) : classes.delete(c), on),
      },
      set innerHTML(v) { found.clear(); }, get innerHTML() { return ""; },
      querySelector(sel) { if (!found.has(sel)) found.set(sel, el("div")); return found.get(sel); },
      querySelectorAll: () => [],
      append(...c) { e.children.push(...c); }, insertBefore(c) { e.children.push(c); },
      replaceChildren(...c) { e.children = c; }, remove() {}, closest: () => null, setPointerCapture() {},
    });
    return e;
  };
  doc.createElement = el;
  doc.adoptNode = (n) => { n.ownerDocument = doc; return n; };
  doc.importNode = (n) => n;
  doc.head = el("head");
  doc.body = el("body");
  return doc;
}
function fakeView() {
  const view = fakeEvents({
    ResizeObserver: class { observe() {} disconnect() {} },
    requestAnimationFrame: () => 0, setTimeout: () => 0, clearTimeout() {}, focus() {},
  });
  const media = fakeEvents({ matches: false });
  view.matchMedia = () => media;
  view.narrow = (on) => { media.matches = on; media.fire("change"); };
  view.document = fakeDom(view);
  return view;
}
function fakePage({ allowPopups = true } = {}) {
  const page = fakeView(), popups = [];
  page.open = () => {
    if (!allowPopups) return null;
    const p = fakeView();
    p.closed = false;
    p.close = () => { if (!p.closed) { p.closed = true; p.fire("pagehide"); } };
    popups.push(p);
    return p;
  };
  const store = new Map(), toasts = [];
  const storage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
  const panels = {
    a: { kind: "a", title: "A", modes: ["edit"], mount: () => ({ state: () => ({}) }) },
    b: { kind: "b", title: "B", modes: ["edit"], mount: () => ({ state: () => ({}) }) },
  };
  const taskbar = page.document.createElement("nav");
  const make = () => createDesktop({
    root: page.document.createElement("main"), taskbar, panels,
    context: (c) => c, storage, toast: (t) => toasts.push(t), keys: { down() {}, up() {} },
  });
  return { page, popups, storage, toasts, taskbar, make };
}
const layoutOf = (storage) => JSON.parse(storage.getItem("necro.layout.edit")).windows;
const rect = { x: 0, y: 0, w: 0.5, h: 0.5 };

test("desk: a detached window moves into a popup, is saved as detached, and docks when the popup closes", () => {
  const { page, popups, storage, make } = fakePage();
  storage.setItem("necro.layout.edit", serializeLayout([{ kind: "a", state: {}, rect }]));
  const desktop = make();
  desktop.start("edit");
  const [id] = desktop.find("a");
  desktop.detach(id);
  assertEqual(popups.length, 1, "a popup opened");
  const popup = popups[0];
  assertEqual(popup.document.body.className, "detached", "the popup's body is marked");
  assertEqual(popup.document.body.children.length, 1, "the window's body moved into it");
  assertEqual(popup.document.title, "A", "the popup has the window's title");
  desktop.saveNow();
  assertEqual(layoutOf(storage)[0].detached, true, "saved as detached");
  desktop.detach(id);
  assertEqual(popups.length, 1, "detaching again opens nothing");
  popup.close();
  desktop.saveNow();
  assertEqual(layoutOf(storage)[0].detached, false, "docked once its popup closed");
  desktop.detach(id);
  page.fire("pagehide");
  assertEqual(popups[1].closed, true, "leaving the page closes its popups");
  assertEqual(layoutOf(storage)[0].detached, true, "and the layout saved on leaving still says detached");
});

test("desk: a blocked popup leaves the window docked, with a toast", () => {
  const { toasts, storage, make } = fakePage({ allowPopups: false });
  storage.setItem("necro.layout.edit", serializeLayout([{ kind: "a", state: {}, rect }]));
  const desktop = make();
  desktop.start("edit");
  desktop.detach(desktop.find("a")[0]);
  assert(toasts.some((t) => /blocked/.test(t)), "the toast says the browser blocked it");
  desktop.saveNow();
  assertEqual(layoutOf(storage)[0].detached, false, "still docked");
});

test("desk: after a reload each window that was detached gets a taskbar entry that detaches it again", () => {
  const { popups, storage, toasts, taskbar: bar, make } = fakePage();
  storage.setItem("necro.layout.edit", serializeLayout([
    { kind: "a", state: {}, rect, detached: true }, { kind: "b", state: {}, rect, detached: true },
  ]));
  const desktop = make();
  const taskbar = () => bar.children;
  desktop.start("edit");
  assertEqual(popups.length, 0, "nothing opens by itself");
  assert(toasts.some((t) => /2 windows were/.test(t)), "a toast says so: " + toasts.join(" | "));
  const entries = taskbar();
  assertEqual(entries.map((b) => b.textContent), ["⧉ A", "⧉ B"], "both entries are marked");
  assert(entries.every((b) => b.classList.contains("pending")), "and dashed");
  desktop.saveNow();
  assertEqual(layoutOf(storage).map((w) => w.detached), [true, true], "they stay detached in the layout until then");
  entries[1].onclick();
  assertEqual(popups.length, 1, "a click detaches that one");
  assertEqual(popups[0].document.title, "B", "the one clicked");
  const after = taskbar();
  assertEqual(after.map((b) => b.classList.contains("pending")), [true, false], "only the other is still waiting");
  desktop.close(desktop.find("a")[0]);
  desktop.saveNow();
  assertEqual(layoutOf(storage).map((w) => [w.kind, w.detached]), [["b", true]], "a closed window is forgotten");
});

test("desk: on a small screen one window shows at a time, nothing is saved, and widening restores the rects", () => {
  const { page, popups, storage, taskbar, make } = fakePage();
  storage.setItem("necro.layout.edit", serializeLayout([
    { kind: "a", state: {}, rect }, { kind: "b", state: {}, rect: { x: 0.5, y: 0.5, w: 0.5, h: 0.5 } },
  ]));
  const root = page.document.createElement("main");
  const desktop = createDesktop({
    root, taskbar, panels: { a: { kind: "a", title: "A", modes: ["edit"], mount: () => ({}) }, b: { kind: "b", title: "B", modes: ["edit"], mount: () => ({}) } },
    context: (c) => c, storage, toast() {}, keys: { down() {}, up() {} },
  });
  desktop.start("edit");
  const [a] = desktop.find("a"), [b] = desktop.find("b");
  const before = storage.getItem("necro.layout.edit");
  page.narrow(true);
  assert(root.classList.contains("compact"), "the desktop is marked compact");
  taskbar.children[0].onclick();
  desktop.detach(a);
  desktop.tile();
  desktop.saveNow();
  page.fire("pagehide");
  assertEqual(popups.length, 0, "nothing detaches while compact");
  assertEqual(storage.getItem("necro.layout.edit"), before, "nothing is saved while compact");
  root.clientWidth = 500; // the desktop is narrow while compact, and widens again
  root.clientWidth = 1000;
  page.narrow(false);
  assert(!root.classList.contains("compact"), "leaving compact clears the mark");
  desktop.saveNow();
  const saved = Object.fromEntries(layoutOf(storage).map((w) => [w.kind, w.rect]));
  assertEqual(saved.a, rect, "a is where it was");
  assertEqual(saved.b, { x: 0.5, y: 0.5, w: 0.5, h: 0.5 }, "b is where it was");
});

// a desktop whose size and media query the test drives, with its resize observer's callback kept
function narrowPage(panelKinds = ["a", "b"], modesOf = () => ["edit", "psx"]) {
  const f = fakePage();
  let observed = null;
  f.page.ResizeObserver = class { constructor(cb) { observed = cb; } observe() {} disconnect() {} };
  const root = f.page.document.createElement("main");
  const panels = Object.fromEntries(panelKinds.map((k) => [k, { kind: k, title: k.toUpperCase(), modes: modesOf(k), mount: () => ({}) }]));
  const desktop = createDesktop({ root, taskbar: f.taskbar, panels, context: (c) => c, storage: f.storage, toast: (t) => f.toasts.push(t), keys: { down() {}, up() {} } });
  const size = (w) => { root.clientWidth = w; observed?.(); };
  return { ...f, root, desktop, size };
}
const rectOf = (desktop, kind) => desktop.rects()[kind];

test("desk: a desktop started on a small screen keeps its layout when it widens", () => {
  const t = narrowPage();
  t.root.clientWidth = 375;
  t.page.narrow(true);
  const stored = serializeLayout([{ kind: "a", state: {}, rect }, { kind: "b", state: {}, rect: { x: 0.5, y: 0.5, w: 0.5, h: 0.5 } }]);
  t.storage.setItem("necro.layout.edit", stored);
  t.desktop.start("edit");
  t.size(375);
  t.size(1200);
  t.page.narrow(false);
  assertEqual(rectOf(t.desktop, "a"), { x: 0, y: 0, w: 600, h: 300 }, "a is half the wide desktop");
  assertEqual(rectOf(t.desktop, "b"), { x: 600, y: 300, w: 600, h: 300 }, "b is the other half");
  t.desktop.saveNow();
  assertEqual(layoutOf(t.storage).find((w) => w.kind === "a").rect, rect, "and what is saved is the layout's fractions");
});

test("desk: changing mode on a small screen places the new windows at the wide size", () => {
  const t = narrowPage();
  const other = serializeLayout([{ kind: "a", state: {}, rect: { x: 0.25, y: 0.25, w: 0.5, h: 0.5 } }]);
  t.storage.setItem("necro.layout.psx", other);
  t.desktop.start("edit");
  t.page.narrow(true);
  t.root.clientWidth = 375;
  t.desktop.setMode("psx");
  t.root.clientWidth = 1000;
  t.size(1000);
  t.page.narrow(false);
  assertEqual(rectOf(t.desktop, "a"), { x: 250, y: 150, w: 500, h: 300 }, "a is where the psx layout puts it");
});

test("desk: on a small screen only the top window shows", () => {
  const t = narrowPage();
  t.storage.setItem("necro.layout.edit", serializeLayout([{ kind: "a", state: {}, rect }, { kind: "b", state: {}, rect }]));
  t.desktop.start("edit");
  t.page.narrow(true);
  const hid = () => t.desktop.find("a").concat(t.desktop.find("b")).map((id) => t.desktop.hidden(id));
  assertEqual(hid().filter((h) => !h).length, 1, "one window shows");
  t.taskbar.children[0].onclick();
  assertEqual(hid().filter((h) => !h).length, 1, "still one after the taskbar switches");
  t.page.narrow(false);
  assertEqual(hid().filter((h) => !h).length, 2, "both show again when wide");
});

test("desk: a pending detach entry says it is unavailable on a small screen", () => {
  const t = narrowPage();
  t.storage.setItem("necro.layout.edit", serializeLayout([{ kind: "a", state: {}, rect, detached: true }]));
  t.desktop.start("edit");
  t.page.narrow(true);
  t.taskbar.children[0].onclick();
  assert(t.toasts.some((x) => /small screens/.test(x)), "toast: " + t.toasts.join("|"));
  assertEqual(t.popups.length, 0, "nothing detached");
});

test("desk: leaving the page before the desktop starts keeps the stored layout", () => {
  const { page, storage, make } = fakePage();
  const stored = serializeLayout([{ kind: "a", state: {}, rect }, { kind: "b", state: {}, rect: { x: 0.5, y: 0.5, w: 0.5, h: 0.5 } }]);
  storage.setItem("necro.layout.edit", stored);
  const desktop = make();
  desktop.saveNow();
  page.fire("pagehide");
  assertEqual(storage.getItem("necro.layout.edit"), stored, "nothing was saved over it");
  page.fire("pageshow");
  desktop.start("edit");
  assertEqual(desktop.find("a").length + desktop.find("b").length, 2, "and it opens on the next start");
});

test("desk: a stored layout with no windows is the default", () => {
  const store = new Map([["necro.layout.edit", serializeLayout([])]]);
  const storage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
  assertEqual(loadLayout(storage, "edit"), defaultLayout("edit"), "the default");
});

test("desk: changing to a mode whose windows were detached says how to detach them again", () => {
  const t = narrowPage();
  t.storage.setItem("necro.layout.psx", serializeLayout([{ kind: "a", state: {}, rect, detached: true }]));
  t.desktop.start("edit");
  t.desktop.setMode("psx");
  assert(t.toasts.some((x) => /1 window was/.test(x)), "toast: " + t.toasts.join("|"));
});

test("desk: on a small screen a layout shows its mode's main window, and the taskbar can switch away", () => {
  const t = narrowPage(["editor", "output", "registers"]);
  t.storage.setItem("necro.layout.edit", serializeLayout([{ kind: "editor", state: {}, rect }, { kind: "output", state: {}, rect }]));
  t.storage.setItem("necro.layout.psx", serializeLayout([{ kind: "registers", state: {}, rect }, { kind: "output", state: {}, rect }]));
  t.page.narrow(true);
  t.desktop.start("edit");
  const showing = () => ["editor", "output", "registers"].flatMap((k) => t.desktop.find(k).map((id) => [k, id])).filter(([, id]) => !t.desktop.hidden(id)).map(([k]) => k);
  assertEqual(showing(), ["editor"], "the editor when editing");
  t.desktop.restore(t.desktop.find("output")[0]);
  assertEqual(showing(), ["output"], "the output once picked");
  t.desktop.setMode("psx");
  assertEqual(showing(), ["registers"], "the registers when debugging");
});

test("desk: a detached window's popup that reloads docks the window and is closed", () => {
  const { page, popups, storage, make } = fakePage();
  const later = [];
  page.setTimeout = (fn) => later.push(fn);
  storage.setItem("necro.layout.edit", serializeLayout([{ kind: "a", state: {}, rect }]));
  const desktop = make();
  desktop.start("edit");
  desktop.detach(desktop.find("a")[0]);
  popups[0].fire("pagehide"); // F5 in the popup: it unloads but stays open
  for (const fn of later.splice(0)) fn();
  assertEqual(popups[0].closed, true, "the empty popup is closed");
  desktop.saveNow();
  assertEqual(layoutOf(storage)[0].detached, false, "the window is docked");
});

// ---- docked areas: the pure model (web/desk/docks.js) ----

const sz = { left: 0.3, right: 0.26, bottom: 0.28 };
const all = { left: true, center: true, right: true, bottom: true };
const rects = (occ) => docks.areaRects(sz, { ...all, ...occ }, desk);
const split = (id, x, y, w, h, vertical) => ({ id, x, y, w, h, vertical });
const sLeft = split("left", 300, 0, 6, 600, true);

test("docks: all four areas shown, with their splitters between them", () => {
  assertEqual(rects({}), {
    left: { x: 0, y: 0, w: 300, h: 600 },
    center: { x: 306, y: 0, w: 428, h: 426 },
    right: { x: 740, y: 0, w: 260, h: 426 },
    bottom: { x: 306, y: 432, w: 694, h: 168 },
    splitters: [sLeft, split("right", 734, 0, 6, 426, true), split("bottom", 306, 426, 694, 6, false)],
  }, "four");
});

test("docks: an empty area folds away and the others take its space", () => {
  assertEqual(rects({ center: false }), {
    left: { x: 0, y: 0, w: 300, h: 600 }, center: null,
    right: { x: 306, y: 0, w: 694, h: 426 }, bottom: { x: 306, y: 432, w: 694, h: 168 },
    splitters: [sLeft, split("bottom", 306, 426, 694, 6, false)],
  }, "center empty: right takes the top");
  assertEqual(rects({ right: false }), {
    left: { x: 0, y: 0, w: 300, h: 600 }, center: { x: 306, y: 0, w: 694, h: 426 },
    right: null, bottom: { x: 306, y: 432, w: 694, h: 168 },
    splitters: [sLeft, split("bottom", 306, 426, 694, 6, false)],
  }, "right empty: center takes the top");
  assertEqual(rects({ center: false, right: false }), {
    left: { x: 0, y: 0, w: 300, h: 600 }, center: null, right: null,
    bottom: { x: 306, y: 0, w: 694, h: 600 }, splitters: [sLeft],
  }, "both empty: bottom takes the whole right-hand part");
  assertEqual(rects({ bottom: false }), {
    left: { x: 0, y: 0, w: 300, h: 600 }, center: { x: 306, y: 0, w: 428, h: 600 },
    right: { x: 740, y: 0, w: 260, h: 600 }, bottom: null,
    splitters: [sLeft, split("right", 734, 0, 6, 600, true)],
  }, "bottom empty: the top runs the full height");
  assertEqual(rects({ left: false }), {
    left: null, center: { x: 0, y: 0, w: 734, h: 426 },
    right: { x: 740, y: 0, w: 260, h: 426 }, bottom: { x: 0, y: 432, w: 1000, h: 168 },
    splitters: [split("right", 734, 0, 6, 426, true), split("bottom", 0, 426, 1000, 6, false)],
  }, "left empty: the rest starts at the edge");
});

test("docks: only the left area, or none, leaves no splitter", () => {
  assertEqual(rects({ center: false, right: false, bottom: false }), {
    left: { x: 0, y: 0, w: 1000, h: 600 }, center: null, right: null, bottom: null, splitters: [],
  }, "only left: the full desktop");
  assertEqual(rects({ left: false, center: false, right: false }), {
    left: null, center: null, right: null, bottom: { x: 0, y: 0, w: 1000, h: 600 }, splitters: [],
  }, "only bottom");
  const none = rects({ left: false, center: false, right: false, bottom: false });
  assertEqual([none.left, none.center, none.right, none.bottom, none.splitters], [null, null, null, null, []], "nothing");
});

test("docks: splitters exist only between shown areas", () => {
  const ids = (occ) => rects(occ).splitters.map((s) => s.id);
  assertEqual(ids({}), ["left", "right", "bottom"], "all");
  assertEqual(ids({ left: false }), ["right", "bottom"], "no left");
  assertEqual(ids({ bottom: false, right: false }), ["left"], "left and center");
  assertEqual(ids({ left: false, bottom: false }), ["right"], "center and right");
  assertEqual(ids({ left: false, right: false }), ["bottom"], "center and bottom");
});

test("docks: clampSizes keeps every shown area at its minimum", () => {
  const small = { left: 0.01, right: 0.01, bottom: 0.01 }, big = { left: 0.9, right: 0.9, bottom: 0.9 };
  assertEqual(docks.clampSizes(small, all, desk), { left: 0.16, right: 0.16, bottom: 0.2 }, "minimums");
  assertEqual(docks.clampSizes(big, all, desk), { left: 0.668, right: 0.16, bottom: 474 / 600 }, "maximums");
  assertEqual(docks.clampSizes(sz, all, desk), sz, "in range: unchanged");
  assertEqual(docks.clampSizes(big, { ...all, center: false }, desk), { left: 0.834, right: 0.9, bottom: 474 / 600 },
    "right alone in the top row has no size to clamp; left leaves it a minimum");
  assertEqual(docks.clampSizes(big, { left: true, center: false, right: false, bottom: false }, desk), big, "alone: unchanged");
  assertEqual(docks.clampSizes(big, { ...all, bottom: false }, desk).bottom, 0.9, "no bottom: its size is kept");
});

test("docks: clampSizes on a desktop too small for the minimums shares it fairly, never negative", () => {
  const out = docks.clampSizes(sz, all, { w: 300, h: 200 });
  assertEqual(out, { left: 97 / 300, right: 96 / 300, bottom: 97 / 200 }, "shared");
  for (const w of [0, 1, 50, 300]) for (const h of [0, 1, 50, 200]) {
    const o = docks.clampSizes({ left: 5, right: -3, bottom: 9 }, all, { w, h });
    assert(o.left >= 0 && o.right >= 0 && o.bottom >= 0, `non-negative on ${w}x${h}`);
    assert(Object.values(o).every(Number.isFinite), `finite on ${w}x${h}`);
  }
});

test("docks: the defaults are version 2 layouts, and a copy is handed out", () => {
  assertEqual(docks.AREAS, ["left", "center", "right", "bottom"], "areas");
  const kinds = (l, a) => l.areas[a].tabs.map((t) => t.kind);
  const psx = docks.defaultLayout("psx");
  assertEqual(psx.version, 2, "version");
  assertEqual(psx.sizes, { left: 0.3, right: 0.26, bottom: 0.28 }, "psx sizes");
  assertEqual(kinds(psx, "left"), ["editor", "output"], "psx left");
  assertEqual(kinds(psx, "center"), ["psx-gpu"], "psx center");
  assertEqual(kinds(psx, "right"), ["registers", "psx-gte", "psx-spu", "pad"], "psx right");
  assertEqual(kinds(psx, "bottom"), ["timeline", "stop", "memory", "find"], "psx bottom");
  const md = docks.defaultLayout("md");
  assertEqual(kinds(md, "center"), ["md-vdp"], "md center");
  assertEqual(kinds(md, "right"), ["registers", "pad"], "md right");
  const edit = docks.defaultLayout("edit");
  assertEqual(edit.sizes, { left: 0.5, right: 0.3, bottom: 0.3 }, "edit sizes");
  assertEqual([kinds(edit, "left"), kinds(edit, "center"), kinds(edit, "right"), kinds(edit, "bottom")],
    [["editor"], ["output"], [], []], "edit areas");
  assertEqual(docks.defaultLayout("nonsense"), edit, "an unknown mode gets editing's");
  assertEqual(psx.floating, [], "nothing floats");
  psx.areas.left.tabs.pop();
  assertEqual(kinds(docks.defaultLayout("psx"), "left"), ["editor", "output"], "a copy: the default is untouched");
  assertEqual(docks.MODE_OF, { psx: "psx", genesis: "md" }, "MODE_OF");
});

test("docks: every kind has a home area and a category", () => {
  assertEqual(docks.HOME.editor, "left", "editor");
  assertEqual(docks.HOME["psx-gpu"], "center", "gpu");
  assertEqual(docks.HOME.reference, "right", "reference");
  assertEqual(docks.HOME.find, "bottom", "find");
  assertEqual(docks.HOME["something-new"] ?? "right", "right", "unknown defaults at the call site");
  assertEqual(docks.homeOf("something-new"), "right", "homeOf: unknown kinds go right");
  assertEqual(docks.CATEGORY.editor, "code", "code");
  assertEqual(docks.CATEGORY["psx-spu"], "machine", "machine");
  assertEqual(docks.CATEGORY.memory, "inspect", "inspect");
  assertEqual(docks.categoryOf("something-new"), "inspect", "unknown kinds are inspect");
});

test("docks: layouts round-trip, and v1, bad text and bad shapes don't parse", () => {
  const layout = docks.defaultLayout("psx");
  layout.areas.right.selected = 2;
  layout.areas.left.tabs[0].detached = true;
  layout.areas.bottom.tabs[1].state = { address: 4096 };
  layout.floating = [{ kind: "tool", state: {}, detached: false, rect: { x: 0.1, y: 0.2, w: 0.3, h: 0.4 } }];
  assertEqual(docks.parseLayout(docks.serializeLayout(layout)), layout, "round trip");
  assertEqual(docks.parseLayout("{"), null, "not JSON");
  assertEqual(docks.parseLayout("null"), null, "null");
  assertEqual(docks.parseLayout(JSON.stringify({ version: 1, windows: [] })), null, "version 1");
  const ok = JSON.parse(docks.serializeLayout(layout));
  const bad = (mut) => { const v = structuredClone(ok); mut(v); return docks.parseLayout(JSON.stringify(v)); };
  assertEqual(bad((v) => { delete v.sizes; }), null, "no sizes");
  assertEqual(bad((v) => { v.sizes.left = "a"; }), null, "a bad size");
  assertEqual(bad((v) => { v.areas = []; }), null, "areas not an object");
  assertEqual(bad((v) => { v.areas.left.tabs = "x"; }), null, "tabs not a list");
  assertEqual(bad((v) => { v.floating = {}; }), null, "floating not a list");
});

test("docks: parsing drops bad items, fills in missing areas and clamps selected", () => {
  const text = JSON.stringify({
    version: 2, sizes: { left: 0.3, right: 0.2, bottom: 0.2 },
    areas: {
      left: { tabs: [{ kind: "editor" }, { kind: 7 }, null, { kind: "output", state: { a: 1 }, detached: 1 }], selected: 9 },
      right: { tabs: [{ kind: "pad" }], selected: -4 },
      bottom: { tabs: [], selected: 3 },
    },
    floating: [{ kind: "tool", rect: { x: 0, y: 0, w: 0.5, h: 0.5 } }, { kind: "tool", rect: { x: 0, y: 0, w: "a", h: 1 } }, { kind: "find" }],
  });
  const l = docks.parseLayout(text);
  assertEqual(l.areas.left, {
    tabs: [{ kind: "editor", state: {}, detached: false }, { kind: "output", state: { a: 1 }, detached: true }], selected: 1,
  }, "bad items dropped, selected clamped down");
  assertEqual(l.areas.right.selected, 0, "selected clamped up");
  assertEqual(l.areas.bottom, { tabs: [], selected: 0 }, "empty area");
  assertEqual(l.areas.center, { tabs: [], selected: 0 }, "a missing area is empty");
  assertEqual(l.floating, [{ kind: "tool", state: {}, detached: false, rect: { x: 0, y: 0, w: 0.5, h: 0.5 } }],
    "floating windows without a rectangle of numbers are dropped");
});

function fakeStorage(init = {}) {
  const data = { ...init };
  return { data, getItem: (k) => data[k] ?? null, setItem: (k, v) => { data[k] = v; } };
}

test("docks: loadLayout falls back to the default, and saveLayout survives a refusing storage", () => {
  assertEqual(docks.layoutKey("psx"), "necro.layout.psx", "key");
  const dflt = docks.defaultLayout("psx");
  assertEqual(docks.loadLayout(fakeStorage(), "psx"), dflt, "nothing stored");
  assertEqual(docks.loadLayout({ getItem() { throw new Error("no"); } }, "psx"), dflt, "storage throws");
  assertEqual(docks.loadLayout(fakeStorage({ "necro.layout.psx": "oops" }), "psx"), dflt, "bad text");
  assertEqual(docks.loadLayout(fakeStorage({ "necro.layout.psx": JSON.stringify({ version: 1, windows: [] }) }), "psx"), dflt, "version 1");
  const empty = { ...dflt, areas: Object.fromEntries(docks.AREAS.map((a) => [a, { tabs: [], selected: 0 }])), floating: [] };
  assertEqual(docks.loadLayout(fakeStorage({ "necro.layout.psx": JSON.stringify(empty) }), "psx"), dflt, "no tabs at all");
  const storage = fakeStorage();
  const mine = docks.defaultLayout("psx");
  mine.sizes.left = 0.4;
  docks.saveLayout(storage, "psx", mine);
  assertEqual(docks.loadLayout(storage, "psx"), mine, "saved and loaded");
  docks.saveLayout({ setItem() { throw new Error("full"); } }, "psx", mine);
  const onlyFloating = { ...empty, floating: [{ kind: "tool", state: {}, detached: false, rect: { x: 0, y: 0, w: 0.5, h: 0.5 } }] };
  assertEqual(docks.loadLayout(fakeStorage({ "necro.layout.md": docks.serializeLayout(onlyFloating) }), "md"), onlyFloating,
    "a floating tab counts as a tab");
});

test("docks: tab-list helpers don't change their input", () => {
  const list = ["a", "b", "c"];
  assertEqual(docks.insertAt(list, 1, "x"), ["a", "x", "b", "c"], "insert in the middle");
  assertEqual(docks.insertAt(list, 99, "x"), ["a", "b", "c", "x"], "insert past the end");
  assertEqual(docks.insertAt(list, -5, "x"), ["x", "a", "b", "c"], "insert before the start");
  assertEqual(docks.removeAt(list, 1), ["a", "c"], "remove");
  assertEqual(docks.removeAt(list, 7), list, "remove out of range");
  assertEqual(docks.move(list, 0, 2), ["b", "c", "a"], "move forward");
  assertEqual(docks.move(list, 2, 0), ["c", "a", "b"], "move back");
  assertEqual(docks.move(list, 1, 1), list, "move onto itself");
  assertEqual(list, ["a", "b", "c"], "input untouched");
});

test("docks: after a removal the neighbour to the right is selected, else the one to the left", () => {
  // `length` is the list's length after the removal
  assertEqual(docks.selectAfterRemove(1, 1, 3), 1, "middle: the right neighbour takes its place");
  assertEqual(docks.selectAfterRemove(0, 0, 3), 0, "first: the right neighbour");
  assertEqual(docks.selectAfterRemove(3, 3, 3), 2, "last: the left neighbour");
  assertEqual(docks.selectAfterRemove(0, 0, 0), 0, "the last one: nothing");
  assertEqual(docks.selectAfterRemove(2, 0, 3), 1, "an earlier tab removed: the selection follows");
  assertEqual(docks.selectAfterRemove(0, 2, 3), 0, "a later tab removed: unchanged");
});

test("docks: matchTabs reuses open tabs by kind, then by state, then any of the kind", () => {
  const multi = (k) => k === "memory";
  const stateOf = (t) => t.state;
  const open = [
    { id: 1, kind: "editor", state: {} },
    { id: 2, kind: "memory", state: { a: 1 } },
    { id: 3, kind: "memory", state: { a: 2 } },
    { id: 4, kind: "pad", state: {} },
  ];
  const items = [
    { kind: "memory", state: { a: 2 } }, { kind: "memory", state: {} }, { kind: "memory", state: { a: 9 } },
    { kind: "editor", state: { ignored: true } }, { kind: "editor", state: {} }, { kind: "stop", state: {} },
  ];
  const got = docks.matchTabs(open, items, multi, stateOf).map((t) => t?.id ?? null);
  assertEqual(got, [3, 2, null, 1, null, null],
    "exact state first; an empty-state item takes what's left; a non-multi kind is used once; no kind, no tab");
  assertEqual(docks.matchTabs(open, [{ kind: "pad", state: {} }, { kind: "pad", state: {} }], multi, stateOf).map((t) => t?.id ?? null),
    [4, null], "each open tab at most once");
});

test("docks: compactOrder lists left, center, right and bottom tabs, then the floating ones", () => {
  const l = docks.defaultLayout("psx");
  l.floating = [{ kind: "tool", state: {}, detached: false, rect: { x: 0, y: 0, w: 0.5, h: 0.5 } }];
  assertEqual(docks.compactOrder(l).map((t) => t.kind),
    ["editor", "output", "psx-gpu", "registers", "psx-gte", "psx-spu", "pad", "timeline", "stop", "memory", "find", "tool"], "order");
  assertEqual(docks.compactOrder(docks.defaultLayout("edit")).map((t) => t.kind), ["editor", "output"], "edit");
});

test("docks: areaRects clamps the sizes first, and nothing is negative", () => {
  assertEqual(docks.areaRects({ left: 0.01, right: 0.95, bottom: 2 }, all, desk),
    docks.areaRects(docks.clampSizes({ left: 0.01, right: 0.95, bottom: 2 }, all, desk), all, desk), "the same as clamped");
  assertEqual(docks.areaRects({ left: 0.01, right: 0.01, bottom: 0.01 }, all, desk).left.w, 160, "left at its minimum");
  for (const d of [{ w: 0, h: 0 }, { w: 3, h: 2 }, { w: 10, h: 700 }]) {
    const r = docks.areaRects({ left: 0.9, right: 0.9, bottom: 0.9 }, all, d);
    for (const x of [r.left, r.center, r.right, r.bottom, ...r.splitters]) assert(x.w >= 0 && x.h >= 0, `non-negative on ${d.w}x${d.h}`);
  }
});

test("docks: a tab's state is kept only when it is an object", () => {
  const text = JSON.stringify({
    version: 2, sizes: sz,
    areas: { left: { tabs: [{ kind: "a", state: 5 }, { kind: "b", state: [1] }, { kind: "c", state: null }, { kind: "d", state: { x: 1 } }] } },
  });
  assertEqual(docks.parseLayout(text).areas.left.tabs.map((t) => t.state), [{}, {}, {}, { x: 1 }], "states");
});

test("docks: inserting or moving a tab keeps the same tab selected", () => {
  // a list a b c d with c (2) selected
  assertEqual(docks.selectAfterInsert(2, 0), 3, "inserted before: shifts");
  assertEqual(docks.selectAfterInsert(2, 2), 3, "inserted at it: shifts");
  assertEqual(docks.selectAfterInsert(2, 3), 2, "inserted after: unchanged");
  const check = (sel, from, to) => {
    const list = ["a", "b", "c", "d"], moved = docks.move(list, from, to);
    assertEqual(moved[docks.selectAfterMove(sel, from, to)], list[sel], `select ${sel}, move ${from} to ${to}`);
  };
  for (let sel = 0; sel < 4; sel++) for (let from = 0; from < 4; from++) for (let to = 0; to < 4; to++) check(sel, from, to);
  assertEqual(docks.selectAfterMove(1, 1, 3), 3, "the selected tab moved: it follows");
});

test("docks: a drop goes after the tabs whose centres are left of the pointer", () => {
  assertEqual(docks.insertionIndex([50, 150, 250], 10), 0, "before all");
  assertEqual(docks.insertionIndex([50, 150, 250], 100), 1, "between the first two");
  assertEqual(docks.insertionIndex([50, 150, 250], 900), 3, "after all");
  assertEqual(docks.insertionIndex([], 900), 0, "an empty strip");
});

test("docks: a splitter dragged to the pointer puts its centre line there, clamped", () => {
  const S = docks.SPLITTER;
  // the splitters' centres as areaRects places them, for sizes in range
  const r = docks.areaRects(sz, all, desk);
  const centre = (id) => { const s = r.splitters.find((x) => x.id === id); return { x: s.x + s.w / 2, y: s.y + s.h / 2 }; };
  for (const id of ["left", "right", "bottom"]) {
    assertEqual(docks.sizeFromDrag(id, centre(id), desk, all, sz), sz, id + ": its own centre changes nothing");
  }
  assertEqual(docks.sizeFromDrag("left", { x: 400 + S / 2, y: 0 }, desk, all, sz).left, 0.4, "left = (x - S/2)/W");
  assertEqual(docks.sizeFromDrag("right", { x: 700 - S / 2, y: 0 }, desk, all, sz).right, 0.3, "right = (W - x - S/2)/W");
  assertEqual(docks.sizeFromDrag("bottom", { x: 0, y: 420 - S / 2 }, desk, all, sz).bottom, 0.3, "bottom = (H - y - S/2)/H");
  assertEqual(docks.sizeFromDrag("left", { x: -50, y: 0 }, desk, all, sz).left, 0.16, "clamped to the minimum");
  assertEqual(docks.sizeFromDrag("bottom", { x: 0, y: 2 }, desk, all, sz).bottom, 474 / 600, "clamped to what the others need");
  const moved = docks.sizeFromDrag("left", { x: 403, y: 0 }, desk, all, sz);
  assertEqual([moved.right, moved.bottom], [sz.right, sz.bottom], "the other sizes stay");
  assertEqual(docks.sizeFromDrag("left", { x: 3, y: 0 }, { w: 0, h: 0 }, all, sz).left, 0, "an empty desktop");
});

test("docks: folded areas show drop strips where they would be, without overlapping", () => {
  const D = docks.DROP;
  assertEqual(docks.dropStrips(sz, all, desk), {}, "nothing folded");
  const edit = docks.defaultLayout("edit");
  const occ = { left: true, center: true, right: false, bottom: false };
  assertEqual(docks.dropStrips(edit.sizes, occ, desk), {
    bottom: { x: 506, y: 600 - D, w: 494, h: D },
    right: { x: 1000 - D, y: 0, w: D, h: 600 - D },
  }, "edit: right and bottom");
  const onlyLeft = docks.dropStrips(sz, { left: true, center: false, right: false, bottom: false }, desk);
  assertEqual(onlyLeft.center, { x: 306, y: 0, w: 1000 - 306 - D, h: D }, "center: the top of the right-hand part");
  const none = docks.dropStrips(sz, { left: false, center: false, right: false, bottom: true }, desk);
  assertEqual(none.left, { x: 0, y: 0, w: D, h: 600 }, "left at the left edge");
  assertEqual(none.center.x, D, "center starts after left's strip");
  assertEqual(none.right.h, 600 - 168 - 6, "right runs down to the bottom area");
  const overlap = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
  const occs = [occ, { left: false, center: false, right: false, bottom: false }, { left: true, center: false, right: true, bottom: false }];
  for (const o of occs) {
    const list = Object.values(docks.dropStrips(sz, o, desk));
    for (let i = 0; i < list.length; i++) for (let j = i + 1; j < list.length; j++) assert(!overlap(list[i], list[j]), "overlap in " + JSON.stringify(o));
  }
});

test("docks: a kind opens where the mode's default has it, else in its home area", () => {
  assertEqual(docks.openArea("edit", "output"), "center", "the output beside the editor when editing");
  assertEqual(docks.openArea("psx", "output"), "left", "under the editor's strip when debugging");
  assertEqual(docks.openArea("edit", "reference"), "right", "not in the default: home");
  assertEqual(docks.openArea("psx", "memory"), "bottom", "memory");
  assertEqual(docks.openArea("nonsense", "editor"), "left", "an unknown mode is editing's");
});
