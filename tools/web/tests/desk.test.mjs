// The playground's desktop (web/desk/): rects, the event bus, the docked areas' model and the
// desktop itself through a stand-in DOM.
import { test, assert, assertEqual } from "../harness.mjs";
import { MIN_W, MIN_H, clampRect, toFractions, fromFractions } from "../../../web/desk/geometry.js";
import { createBus } from "../../../web/desk/bus.js";

import * as docks from "../../../web/desk/docks.js";

const desk = { w: 1000, h: 600 };

test("desk: a window keeps its minimum size and its title bar on the desktop", () => {
  assertEqual(clampRect({ x: 10, y: 10, w: 50, h: 20 }, desk), { x: 10, y: 10, w: MIN_W, h: MIN_H }, "minimum");
  // 80 px of its width and its 26 px title bar stay on the desktop
  assertEqual(clampRect({ x: -900, y: -50, w: 300, h: 200 }, desk), { x: 80 - 300, y: 0, w: 300, h: 200 }, "left and top");
  assertEqual(clampRect({ x: 2000, y: 900, w: 300, h: 200 }, desk), { x: desk.w - 80, y: desk.h - 26, w: 300, h: 200 }, "right and bottom");
});

test("desk: fractions of the desktop and back", () => {
  const r = { x: 250, y: 150, w: 500, h: 300 };
  assertEqual(toFractions(r, desk), { x: 0.25, y: 0.25, w: 0.5, h: 0.5 }, "fractions");
  assertEqual(fromFractions(toFractions(r, desk), desk), r, "round trip");
  assertEqual(fromFractions({ x: 0.5, y: 0.5, w: 0.5, h: 0.5 }, { w: 2000, h: 1000 }), { x: 1000, y: 500, w: 1000, h: 500 }, "a bigger desktop");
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

test("desk: every panel is registered under its kind and has what a tab needs", () => {
  for (const [kind, p] of Object.entries(PANELS)) {
    assertEqual(p.kind, kind, "kind");
    assert(typeof p.title === "string" && p.title, kind + ": a title");
    assert(typeof p.mount === "function", kind + ": mount");
    assert(Array.isArray(p.modes) && p.modes.length, kind + ": modes");
    assert(p.modes.every((m) => ["edit", "psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"].includes(m)), kind + ": known modes");
    assert(docks.HOME[kind], kind + ": a home area");
    assert(docks.CATEGORY[kind], kind + ": a category");
  }
  for (const kind of ["editor", "output"]) {
    assertEqual(PANELS[kind].closable, false, kind + " can't be closed");
    assertEqual(PANELS[kind].modes, ["edit", "psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"], kind + " in every mode");
  }
  for (const kind of ["tool", "reference"]) {
    assert(PANELS[kind], kind + " is registered");
    assertEqual(PANELS[kind].multi, true, kind + " can be opened more than once");
    assertEqual(PANELS[kind].modes, ["edit", "psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"], kind + " in every mode");
  }
  for (const mode of ["edit", "psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"]) {
    for (const t of docks.compactOrder(docks.defaultLayout(mode))) {
      assert(PANELS[t.kind], `${mode} layout: ${t.kind}`);
      assert(PANELS[t.kind].modes.includes(mode), `${mode} layout: ${t.kind} belongs to the mode`);
    }
  }
  assertEqual(PANELS["md-vdp"].modes, ["md"], "the VDP for the Mega Drive");
  assertEqual(PANELS["amiga-chipset"].modes, ["amiga"], "the chipset for the Amiga");
  assertEqual(PANELS["amiga-paula"].modes, ["amiga"], "Paula for the Amiga");
  for (const kind of ["sms-vdp", "sms-z80", "sms-sound"]) assertEqual(PANELS[kind].modes, ["sms"], kind + " for the Master System");
  for (const kind of ["neogeo-lspc", "neogeo-z80", "neogeo-sound", "neogeo-system"]) assertEqual(PANELS[kind].modes, ["neogeo"], kind + " for the Neo Geo");
  for (const kind of ["nes-ppu", "nes-apu"]) assertEqual(PANELS[kind].modes, ["nes"], kind + " for the NES");
  for (const kind of ["a26-tia", "a26-audio"]) assertEqual(PANELS[kind].modes, ["a26"], kind + " for the 2600");
  for (const kind of ["apple2-video", "apple2-speaker"]) assertEqual(PANELS[kind].modes, ["apple2"], kind + " for the Apple II");
  for (const kind of ["c64-vic", "c64-sid", "c64-cia"]) assertEqual(PANELS[kind].modes, ["c64"], kind + " for the C64");
  assertEqual(PANELS.keyboard.modes, ["apple2", "c64"], "the keyboard on the machines that have one");
  assertEqual(PANELS.memory.multi, true, "memory can be opened more than once");
  for (const kind of ["registers", "stop", "find", "timeline"]) assertEqual(PANELS[kind].modes, ["psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"], kind + " when debugging");
  assertEqual(PANELS.pad.modes, ["psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "c64"], "the pad on the machines that have one");
  for (const kind of ["psx-gpu", "psx-gte", "psx-spu"]) assertEqual(PANELS[kind].modes, ["psx"], kind + " for the PlayStation");
  assert(!PANELS["legacy-debugger"], "the old debugger window is gone");
});

// A stand-in for a panel's body, permissive enough for a panel to build into: every element a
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
  const doc = { defaultView: view, pointerLockElement: null, addEventListener() {}, removeEventListener() {}, exitPointerLock() {} };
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
        toolContext: () => ({}), target: () => "psx", assembly: () => ({ html: "", error: "" }),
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

// ---- the desktop (web/desk/desktop.js, area.js) in a stand-in page ----
// Enough of the DOM for area.js, desktop.js and detach.js: a tree of elements (append moves a
// node, events bubble up it), a page that can open popups (or refuse to) and fire pagehide, a media
// query the test narrows, and elementFromPoint answered by the test.
import { createDesktop } from "../../../web/desk/desktop.js";

function fakeEvents(o) {
  const ls = {};
  o.addEventListener = (type, fn) => { (ls[type] ??= []).push(fn); };
  o.removeEventListener = (type, fn) => { ls[type] = (ls[type] ?? []).filter((f) => f !== fn); };
  o.listeners = (type) => [...(ls[type] ?? [])];
  o.fire = (type, init = {}) => {
    let stopped = false;
    const ev = {
      type, target: o, button: 0, clientX: 0, clientY: 0, pointerId: 1, key: "",
      preventDefault() {}, stopPropagation() { stopped = true; }, stopImmediatePropagation() { stopped = true; }, ...init,
    };
    for (let n = o; n && !stopped; n = n.parentElement) for (const fn of n.listeners(type)) { ev.currentTarget = n; fn(ev); }
    return ev;
  };
  return o;
}
function fakeDom(view) {
  const doc = fakeEvents({ defaultView: view, title: "", baseURI: "http://127.0.0.1/" });
  let hit = () => null;
  // what the test says is under the pointer, except that a floating window placed over the point
  // is on top of it; and as CSS has it, an element is not hit when it or an ancestor is
  // pointer-events:none: .moving, a .float while the desktop is .dragging, or an inline style
  const up = (e) => { const out = []; for (let n = e; n && n !== doc; n = n.parentElement) out.push(n); return out; };
  const cls = (n, c) => n.classList?.contains(c);
  const hittable = (e) => !up(e).some((n) => n.style?.pointerEvents === "none" || cls(n, "moving")
    || (cls(n, "float") && up(n).some((a) => cls(a, "dragging"))));
  const all = (n) => [n, ...(n.children ?? []).flatMap(all)];
  const over = (e, x, y) => {
    const r = e.getBoundingClientRect();
    return x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height;
  };
  doc.elementFromPoint = (x, y) => {
    const floats = all(doc.body).filter((e) => cls(e, "float") && !e.hidden && hittable(e) && over(e, x, y));
    if (floats.length) return floats.sort((a, b) => Number(b.style.zIndex) - Number(a.style.zIndex))[0];
    const h = hit(x, y);
    return h && hittable(h) ? h : null;
  };
  doc.pointAt = (fn) => { hit = fn; };
  const el = (tag) => {
    const classes = new Set();
    const e = fakeEvents({
      tagName: tag.toUpperCase(), ownerDocument: doc, children: [], parentElement: null, style: {}, dataset: {},
      textContent: "", title: "", hidden: false, clientWidth: 1000, clientHeight: 600, box: null,
      get className() { return [...classes].join(" "); },
      set className(v) { classes.clear(); for (const c of String(v).split(/\s+/)) if (c) classes.add(c); },
      classList: {
        add: (...c) => c.forEach((x) => classes.add(x)), remove: (...c) => c.forEach((x) => classes.delete(x)),
        contains: (c) => classes.has(c), toggle: (c, on = !classes.has(c)) => (on ? classes.add(c) : classes.delete(c), on),
      },
      append(...c) {
        for (const n of c) {
          if (typeof n !== "object") continue;
          n.remove();
          n.parentElement = e;
          e.children.push(n);
        }
      },
      remove() {
        const p = e.parentElement;
        if (p) p.children = p.children.filter((x) => x !== e);
        e.parentElement = null;
      },
      replaceChildren(...c) {
        for (const n of e.children) n.parentElement = null;
        e.children = [];
        e.append(...c);
      },
      // a test gives an element a box; else its inline style is its place
      getBoundingClientRect() {
        const n = (v) => parseFloat(v) || 0;
        return e.box ?? { left: n(e.style.left), top: n(e.style.top), width: n(e.style.width), height: n(e.style.height) };
      },
      querySelectorAll: () => [], querySelector: () => null, closest: () => null, setPointerCapture() {},
      scrollIntoView(o) { e.scrolled = o; },
    });
    return e;
  };
  doc.createElement = el;
  doc.adoptNode = (n) => { n.ownerDocument = doc; return n; };
  doc.importNode = (n) => n;
  doc.head = el("head");
  doc.body = el("body");
  doc.body.parentElement = doc; // events bubble up to the document
  return doc;
}
function fakeView() {
  const view = fakeEvents({
    ResizeObserver: class { observe() {} disconnect() {} },
    requestAnimationFrame: () => 0, setTimeout: () => 0, clearTimeout() {}, focus() { view.focused = (view.focused ?? 0) + 1; },
  });
  const media = fakeEvents({ matches: false });
  view.matchMedia = () => media;
  view.narrow = (on) => { media.matches = on; media.fire("change"); };
  view.document = fakeDom(view);
  return view;
}

// panels that record what is done to them
function fakePanels(log) {
  const p = (kind, more = {}) => ({
    kind, title: kind[0].toUpperCase() + kind.slice(1), modes: ["edit", "psx"],
    mount(root, ctx) {
      log.push(["mount", kind, ctx.id]);
      return {
        state: () => ({ ...ctx.state }), unmount: () => log.push(["unmount", kind, ctx.id]),
        resized: () => log.push(["resized", kind, ctx.id]), show: (s) => log.push(["show", kind, s]),
      };
    },
    ...more,
  });
  return {
    editor: p("editor", { closable: false }), output: p("output", { closable: false }),
    registers: p("registers", { modes: ["psx"] }), timeline: p("timeline", { modes: ["psx"] }),
    memory: p("memory", { multi: true }), reference: p("reference", { multi: true }),
  };
}

function fakePage({ allowPopups = true, narrow = false } = {}) {
  const page = fakeView(), popups = [], log = [], toasts = [];
  page.open = () => {
    if (!allowPopups) return null;
    const p = fakeView();
    p.closed = false;
    p.close = () => { if (!p.closed) { p.closed = true; p.fire("pagehide"); } };
    popups.push(p);
    return p;
  };
  let resizeRoot = null;
  page.ResizeObserver = class {
    constructor(cb) { this.cb = cb; }
    observe(target) { if (target === root) resizeRoot = this.cb; }
    disconnect() {}
  };
  const store = new Map();
  const storage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
  const root = page.document.createElement("main");
  page.document.body.append(root);
  if (narrow) page.narrow(true);
  const panels = fakePanels(log);
  const make = () => createDesktop({
    root, panels, context: (c) => c, storage, toast: (t) => toasts.push(t), keys: { down() {}, up() {} },
  });
  const resize = (w, h) => { root.clientWidth = w; root.clientHeight = h; resizeRoot?.(); };
  return { page, popups, storage, store, toasts, log, root, panels, make, resize };
}

const saved = (storage, mode = "edit") => JSON.parse(storage.getItem("necro.layout." + mode));
const kindsIn = (d) => Object.fromEntries(Object.entries(d.dump().areas).map(([a, x]) => [a, x.kinds]));
const tabEls = (d, area) => d.area(area).strip.children;
const tabEl = (d, area, kind, n = 0) => tabEls(d, area).filter((t) => t.dataset.kind === kind)[n];
const button = (tab, cls) => tab.children.find((c) => c.classList.contains(cls)) ?? null;
const store = (t, mode, l) => t.storage.setItem("necro.layout." + mode, docks.serializeLayout(l));
// a layout from { area: [kinds] }, selected first unless { selected }
function layoutOf(areas, { sizes = { left: 0.3, right: 0.26, bottom: 0.28 }, selected = {}, detached = [] } = {}) {
  const l = docks.defaultLayout("edit");
  l.sizes = sizes;
  for (const a of docks.AREAS) {
    l.areas[a] = {
      tabs: (areas[a] ?? []).map((k) => ({ kind: k, state: {}, detached: detached.includes(k) })), selected: selected[a] ?? 0,
    };
  }
  return l;
}
// a started desktop: the editor and the output opened first, as app.js does
function started(t, mode = "edit") {
  const d = t.make();
  d.open("editor");
  d.open("output");
  d.start(mode);
  return d;
}

test("desk: the editor and output opened before start are reused by the default layout", () => {
  const t = fakePage(), d = t.make();
  const ed = d.open("editor"), out = d.open("output");
  d.start("edit");
  assertEqual(kindsIn(d), { left: ["editor"], center: ["output"], right: [], bottom: [] }, "the edit default");
  assertEqual([d.find("editor"), d.find("output")], [[ed], [out]], "the same tabs");
  assertEqual(t.log.filter((x) => x[0] === "mount").length, 2, "nothing mounted twice");
  assertEqual(d.mode, "edit", "mode");
  assert(d.area("right").el.hidden && d.area("bottom").el.hidden, "the empty areas fold away");
  assert(!d.area("left").el.hidden && !d.area("center").el.hidden, "the others show");
  assert(d.area("left").el.classList.contains("area"), "an area element");
  assertEqual(d.area("left").el.dataset.area, "left", "named");
  assertEqual(d.area("center").el.style.left, "506px", "center beside left at half the width (and a splitter)");
  assert(!d.splitter("left").hidden && d.splitter("right").hidden && d.splitter("bottom").hidden, "only the left splitter");
  assert(d.splitter("left").classList.contains("vertical") && d.splitter("bottom").classList.contains("horizontal"), "splitter classes");
});

test("desk: opening a panel adds a selected tab where the mode puts it; a single kind is reused; closing takes it away", () => {
  const t = fakePage(), d = started(t);
  const r1 = d.open("reference");
  assertEqual(kindsIn(d).right, ["reference"], "the reference opens on the right, which unfolds");
  assert(!d.area("right").el.hidden, "unfolded");
  assertEqual(d.dump().active, "right", "its area is active");
  assert(d.area("right").el.classList.contains("active"), "and has the active border");
  assert(!d.area("left").el.classList.contains("active"), "the others don't");
  const r2 = d.open("reference");
  assert(r2 !== r1, "a multi kind opens again");
  assertEqual(d.dump().areas.right, { kinds: ["reference", "reference"], selected: 1 }, "at the end, selected");
  assertEqual(d.open("reference", { word: "lw" }, { reuse: true }), r2, "reuse: the last one");
  assert(t.log.some((x) => x[0] === "show" && x[2].word === "lw"), "and it is shown the state");
  assertEqual(d.open("editor"), d.find("editor")[0], "a single kind is reused");
  assertEqual(d.dump().active, "left", "and its area becomes active");
  assertEqual(d.open("nothing"), null, "an unknown kind opens nothing");
  d.close(r1);
  assertEqual(d.find("reference"), [r2], "closed");
  assert(t.log.some((x) => x[0] === "unmount" && x[2] === r1), "unmounted");
  d.close(r2);
  assert(d.area("right").el.hidden, "the right area folds again");
});

test("desk: tabs show their kind, category and buttons; a middle-click closes a closable tab", () => {
  const t = fakePage(), d = started(t);
  d.open("memory");
  d.open("memory");
  const [m0, m1] = tabEls(d, "bottom");
  assertEqual(m0.dataset.kind, "memory", "data-kind");
  assert(m0.classList.contains("cat-inspect") && tabEl(d, "left", "editor").classList.contains("cat-code"), "category classes");
  assert(m1.classList.contains("on") && !m0.classList.contains("on"), "the selected one is on");
  assert(button(m1, "tab-detach") && button(m1, "tab-close"), "the selected tab has ⧉ and ×");
  assert(!button(m0, "tab-detach") && !button(m0, "tab-close"), "the others have none");
  const ed = tabEl(d, "left", "editor");
  assert(button(ed, "tab-detach") && !button(ed, "tab-close"), "the editor can't be closed");
  ed.fire("auxclick", { button: 1 });
  assertEqual(d.find("editor").length, 1, "a middle-click leaves the editor");
  m0.fire("auxclick", { button: 1 });
  assertEqual(d.dump().areas.bottom, { kinds: ["memory"], selected: 0 }, "and closes a memory tab");
  button(tabEls(d, "bottom")[0], "tab-close").fire("click");
  assert(d.area("bottom").el.hidden, "× closes it, and the bottom folds");
});

test("desk: clicking a tab selects it and shows its body alone; a shown panel is told its size", () => {
  const t = fakePage();
  t.page.requestAnimationFrame = (fn) => { fn(); return 0; };
  store(t, "edit", layoutOf({ left: ["editor", "output"] }));
  const d = started(t);
  const [ed] = d.find("editor"), [out] = d.find("output");
  assertEqual([d.body(ed).hidden, d.body(out).hidden], [false, true], "the selected body shows, the other is hidden");
  assert(d.body(ed).classList.contains("tab-body"), "a .tab-body");
  assert(d.body(ed).parentElement === d.area("left").host, "in its area's body");
  t.log.length = 0;
  tabEl(d, "left", "output").fire("click");
  assertEqual(d.dump().areas.left.selected, 1, "selected");
  assertEqual([d.body(ed).hidden, d.body(out).hidden], [true, false], "its body shows instead");
  assert(t.log.some((x) => x[0] === "resized" && x[2] === out), "the output is told its size");
  d.open("memory");
  assertEqual(d.dump().active, "bottom", "the memory's area is active");
  d.area("left").el.fire("pointerdown");
  assertEqual(d.dump().active, "left", "a pointer anywhere in an area makes it active");
});

test("desk: closing the selected tab selects its right neighbour, else its left one", () => {
  const t = fakePage(), d = started(t);
  const ids = [d.open("memory", { a: 1 }), d.open("memory", { a: 2 }), d.open("memory", { a: 3 })];
  tabEls(d, "bottom")[1].fire("click");
  d.close(ids[1]);
  assertEqual(d.dump().areas.bottom.selected, 1, "the right neighbour (the third) takes its place");
  assertEqual(d.body(ids[2]).hidden, false, "and shows");
  d.close(ids[2]);
  assertEqual(d.dump().areas.bottom.selected, 0, "the last one closed: the left neighbour");
  assertEqual(d.body(ids[0]).hidden, false, "shows");
  d.open("memory", { a: 4 });
  tabEls(d, "bottom")[0].fire("click");
  d.close(d.find("memory")[1]);
  assertEqual(d.dump().areas.bottom.selected, 0, "closing another tab keeps the selection");
});

// drags a tab to (x, y), with `over` the element the pointer is over when it lets go
function dragTab(t, tab, x, over, { y = 10, end = "pointerup" } = {}) {
  t.page.document.pointAt(() => over);
  tab.fire("pointerdown", { clientX: 5, clientY: 10 });
  tab.fire("pointermove", { clientX: 5 + 7, clientY: 10 });
  tab.fire("pointermove", { clientX: x, clientY: y });
  if (end) tab.fire(end, { clientX: x, clientY: y });
}
// gives a strip's tabs boxes 100 px wide from x0
const boxes = (d, area, x0 = 0) => tabEls(d, area).forEach((el, i) => { el.box = { left: x0 + i * 100, top: 0, width: 100, height: 28 }; });

test("desk: a tab dragged to another strip goes in at the pointer, selected, and its body moves with it", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor", "output"], center: ["memory"], right: ["reference"] }));
  const d = started(t);
  boxes(d, "center", 400);
  const out = tabEl(d, "left", "output");
  dragTab(t, out, 420, d.area("center").strip, { end: null });
  const ghost = t.root.children.find((c) => c.classList.contains("tab-ghost"));
  assert(ghost, "a ghost follows the pointer");
  assert(ghost.classList.contains("cat-code"), "in the tab's colour");
  assert(["left", "center", "right"].every((a) => d.area(a).strip.classList.contains("drop")), "the strips light up");
  assert(d.area("center").strip.classList.contains("over"), "the one under the pointer more");
  const drops = t.root.children.filter((c) => c.classList.contains("drop-strip"));
  assertEqual(drops.map((x) => x.dataset.area), ["bottom"], "the folded bottom shows a drop strip");
  out.fire("pointerup", { clientX: 420, clientY: 10 });
  assertEqual(kindsIn(d), { left: ["editor"], center: ["output", "memory"], right: ["reference"], bottom: [] }, "before memory");
  assertEqual(d.dump().areas.center.selected, 0, "selected there");
  assertEqual(d.dump().active, "center", "its area is active");
  assert(d.body(d.find("output")[0]).parentElement === d.area("center").host, "its body moved");
  assert(!t.root.children.some((c) => c.classList.contains("tab-ghost") || c.classList.contains("drop-strip")), "ghost and drop strips gone");
  assert(!d.area("center").strip.classList.contains("drop"), "the strips no longer lit");
  boxes(d, "center", 400);
  dragTab(t, tabEl(d, "center", "memory"), 900, d.area("right").strip);
  assertEqual(kindsIn(d).right, ["reference", "memory"], "after the reference");
  d.saveNow();
  assertEqual(saved(t.storage).areas.right.tabs.map((x) => x.kind), ["reference", "memory"], "saved");
});

test("desk: a tab dragged along its own strip is reordered", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], bottom: ["memory", "reference", "output"] }));
  const d = started(t);
  boxes(d, "bottom");
  dragTab(t, tabEl(d, "bottom", "memory"), 260, d.area("bottom").strip);
  assertEqual(kindsIn(d).bottom, ["reference", "output", "memory"], "the first moved to the end");
  boxes(d, "bottom");
  dragTab(t, tabEl(d, "bottom", "memory"), 120, d.area("bottom").strip);
  assertEqual(kindsIn(d).bottom, ["reference", "memory", "output"], "and back between");
  assertEqual(d.dump().areas.bottom.selected, 1, "selected where it went");
});

test("desk: a tab dropped on a folded area's strip unfolds it at its default size", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }, { sizes: { left: 0.4, right: 0.1, bottom: 0.5 } }));
  const d = started(t);
  dragTab(t, tabEl(d, "center", "memory"), 500, null, { end: null });
  const strip = t.root.children.find((c) => c.classList.contains("drop-strip") && c.dataset.area === "bottom");
  assert(strip && t.root.children.some((c) => c.dataset.area === "right" && c.classList.contains("drop-strip")), "right and bottom strips");
  assertEqual(strip.style.height, docks.DROP + "px", "32 px");
  t.page.document.pointAt(() => strip);
  tabEl(d, "center", "memory").fire("pointerup", { clientX: 500, clientY: 590 });
  assertEqual(kindsIn(d).bottom, ["memory"], "docked in the bottom");
  assert(!d.area("bottom").el.hidden && !d.splitter("bottom").hidden, "which unfolds, with its splitter");
  assertEqual(d.dump().sizes.bottom, docks.defaultLayout("edit").sizes.bottom, "at its default size");
});

test("desk: a tab drag is cancelled by Escape, by a drop off the strips, and is no drag under 6 px", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  const mem = tabEl(d, "center", "memory");
  dragTab(t, mem, 100, d.area("left").strip, { end: null });
  t.page.document.fire("keydown", { key: "Escape" });
  assert(!t.root.children.some((c) => c.classList.contains("tab-ghost")), "Escape drops the ghost");
  mem.fire("pointerup", { clientX: 100, clientY: 10 });
  assertEqual(kindsIn(d).center, ["output", "memory"], "and nothing moved");
  dragTab(t, tabEl(d, "center", "memory"), 1100, null);
  assertEqual(kindsIn(d).center, ["output", "memory"], "a drop outside the desktop moves nothing");
  assertEqual(d.dump().floating, [], "and floats nothing");
  assert(!t.root.classList.contains("dragging"), "the drag is over");
  const out = tabEl(d, "center", "output");
  t.page.document.pointAt(() => d.area("left").strip);
  out.fire("pointerdown", { clientX: 5, clientY: 10 });
  out.fire("pointermove", { clientX: 9, clientY: 12 });
  out.fire("pointerup", { clientX: 9, clientY: 12 });
  out.fire("click");
  assertEqual(kindsIn(d).center, ["output", "memory"], "a small move is a click");
  assertEqual(d.dump().areas.center.selected, 0, "which selects");
});

test("desk: moving the last tab out folds its area, and the others take its space", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"], right: ["memory"] }));
  const d = started(t);
  assert(!d.splitter("right").hidden, "a splitter between center and right");
  dragTab(t, tabEl(d, "right", "memory"), 100, d.area("left").strip);
  assert(d.area("right").el.hidden, "right folds");
  assert(d.splitter("right").hidden, "and its splitter");
  assertEqual(d.area("center").el.style.width, 1000 - 306 + "px", "center takes the top");
});

test("desk: dragging a splitter resizes the areas, clamped; a double-click gives the default back", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"] }, { sizes: { left: 0.3, right: 0.26, bottom: 0.28 } }));
  const d = started(t);
  const s = d.splitter("left");
  s.fire("pointerdown", { clientX: 303, clientY: 50 });
  s.fire("pointermove", { clientX: 403, clientY: 50 });
  assertEqual(d.dump().sizes.left, 0.4, "follows the pointer");
  assertEqual(d.area("center").el.style.left, "406px", "the areas move");
  s.fire("pointermove", { clientX: 990, clientY: 50 });
  assertEqual(d.dump().sizes.left, (1000 - 6 - 160) / 1000, "clamped: center keeps its minimum");
  s.fire("pointerup", { clientX: 990, clientY: 50 });
  d.saveNow();
  assertEqual(saved(t.storage).sizes.left, 0.834, "saved");
  s.fire("dblclick");
  assertEqual(d.dump().sizes.left, docks.defaultLayout("edit").sizes.left, "the mode's default");
});

test("desk: the areas follow the desktop's size", () => {
  const t = fakePage(), d = started(t);
  t.resize(2000, 600);
  assertEqual(d.area("center").el.style.left, "1006px", "half of the wider desktop");
});

test("desk: a layout is saved as version 2 and restored as it was", () => {
  const t = fakePage();
  const d = started(t);
  d.open("memory", { address: 16 });
  d.open("reference", { word: "lw" });
  d.open("reference", { word: "sw" });
  tabEls(d, "right")[0].fire("click");
  d.saveNow();
  const l = saved(t.storage);
  assertEqual(l.version, 2, "version 2");
  assertEqual(l.areas.right, { tabs: [{ kind: "reference", state: { word: "lw" }, detached: false }, { kind: "reference", state: { word: "sw" }, detached: false }], selected: 0 }, "the right area, with states");
  assertEqual(l.floating, [], "nothing floats");
  const t2 = fakePage();
  t2.storage.setItem("necro.layout.edit", t.storage.getItem("necro.layout.edit"));
  const d2 = started(t2);
  assertEqual(kindsIn(d2), kindsIn(d), "the same areas");
  assertEqual(d2.dump().areas.right.selected, 0, "the same selection");
  assertEqual(t2.log.filter((x) => x[0] === "mount").length, 5, "each tab mounted once");
});

test("desk: a version 1 layout loads the mode's default, and is overwritten on the next save", () => {
  const t = fakePage();
  t.storage.setItem("necro.layout.edit", JSON.stringify({ version: 1, windows: [{ kind: "memory", state: {}, rect: { x: 0, y: 0, w: 1, h: 1 } }] }));
  const d = started(t);
  assertEqual(kindsIn(d), { left: ["editor"], center: ["output"], right: [], bottom: [] }, "the default");
  d.saveNow();
  assertEqual(saved(t.storage).version, 2, "overwritten");
});

test("desk: nothing is saved before start; changes are saved a moment later and on leaving", () => {
  const t = fakePage();
  const timers = [];
  t.page.setTimeout = (fn) => { timers.push(fn); return timers.length; };
  const stored = docks.serializeLayout(layoutOf({ left: ["editor"], bottom: ["memory"] }));
  t.storage.setItem("necro.layout.edit", stored);
  const d = t.make();
  d.open("editor");
  d.open("output");
  d.saveNow();
  t.page.fire("pagehide");
  assertEqual(t.storage.getItem("necro.layout.edit"), stored, "nothing saved over it before start");
  t.page.fire("pageshow");
  d.start("edit");
  assertEqual(timers.length, 0, "starting isn't a change");
  assertEqual(t.storage.getItem("necro.layout.edit"), stored, "nor saved");
  assertEqual(kindsIn(d).center, ["output"], "a tab the layout doesn't list stays open, in its area");
  d.open("reference");
  assert(timers.length > 0, "a change is saved a moment later");
  timers.pop()();
  assertEqual(saved(t.storage).areas.right.tabs.map((x) => x.kind), ["reference"], "saved");
  d.close(d.find("reference")[0]);
  t.page.fire("pagehide");
  assertEqual(saved(t.storage).areas.right.tabs, [], "saved on leaving");
});

test("desk: a mode switch keeps the shared tabs, closes the others and arranges the next mode's", () => {
  const t = fakePage(), d = started(t);
  const [ed] = d.find("editor"), [out] = d.find("output");
  const ref = d.open("reference");
  d.setMode("psx");
  assertEqual(d.find("editor"), [ed], "the editor is kept");
  assertEqual(d.find("output"), [out], "the output is kept");
  assertEqual(d.find("reference"), [ref], "a tab the layout doesn't list stays");
  assertEqual(kindsIn(d), {
    left: ["editor", "output"], center: [], right: ["registers", "reference"], bottom: ["timeline", "memory"],
  }, "psx's default (with what this test has), the reference after it");
  d.setMode("edit");
  assertEqual(d.find("registers"), [], "the debugger's tabs close");
  assertEqual(kindsIn(d).center, ["output"], "the output beside the editor again");
  dragTab(t, tabEl(d, "center", "output"), 100, d.area("left").strip);
  d.reset();
  assertEqual(kindsIn(d), { left: ["editor"], center: ["output"], right: ["reference"], bottom: ["memory"] },
    "reset: back to the default; the reference and the memory (open in both modes) stay");
});

test("desk: a detached tab stays, marked, its body in the popup, and docks when the popup closes", () => {
  const t = fakePage();
  t.page.requestAnimationFrame = (fn) => { fn(); return 0; };
  const d = started(t);
  const [out] = d.find("output");
  button(tabEl(d, "center", "output"), "tab-detach").fire("click");
  assertEqual(t.popups.length, 1, "a popup opened");
  const popup = t.popups[0];
  assertEqual(popup.document.body.className, "detached", "the popup's body is marked");
  assert(popup.document.body.children.length === 1 && popup.document.body.children[0] === d.body(out), "the tab's body moved into it");
  assertEqual(popup.document.title, "Output", "the popup has the tab's title");
  const tab = tabEl(d, "center", "output");
  assert(tab.classList.contains("detached"), "the tab stays, marked");
  assert(!button(tab, "tab-detach"), "with no ⧉ button");
  assert(!d.area("center").host.children.find((c) => c.classList.contains("area-note")).hidden, "a note in its area's body");
  d.saveNow();
  assertEqual(saved(t.storage).areas.center.tabs[0].detached, true, "saved as detached");
  tab.fire("click");
  assertEqual(popup.focused, 1, "a click brings its window forward");
  d.detach(out);
  assertEqual(t.popups.length, 1, "detaching again opens nothing");
  t.log.length = 0;
  popup.close();
  assert(d.body(out).parentElement === d.area("center").host, "closing it docks the body back");
  assertEqual(d.body(out).hidden, false, "shown");
  assert(t.log.some((x) => x[0] === "resized"), "and told its size");
  assert(!tabEl(d, "center", "output").classList.contains("detached"), "no longer marked");
  d.saveNow();
  assertEqual(saved(t.storage).areas.center.tabs[0].detached, false, "saved docked");
  d.detach(out);
  t.page.fire("pagehide");
  assertEqual(t.popups[1].closed, true, "leaving the page closes its popups");
  assertEqual(saved(t.storage).areas.center.tabs[0].detached, true, "and the layout saved on leaving still says detached");
});

test("desk: a blocked popup leaves the tab docked, with a toast", () => {
  const t = fakePage({ allowPopups: false }), d = started(t);
  d.detach(d.find("output")[0]);
  assert(t.toasts.some((x) => /blocked/.test(x)), "the toast says the browser blocked it");
  d.saveNow();
  assertEqual(saved(t.storage).areas.center.tabs[0].detached, false, "still docked");
});

test("desk: a detached tab's popup that reloads docks the body and is closed", () => {
  const t = fakePage();
  const later = [];
  t.page.setTimeout = (fn) => later.push(fn);
  const d = started(t);
  d.detach(d.find("output")[0]);
  t.popups[0].fire("pagehide"); // F5 in the popup: it unloads but stays open
  for (const fn of later.splice(0)) fn();
  assertEqual(t.popups[0].closed, true, "the empty popup is closed");
  d.saveNow();
  assertEqual(saved(t.storage).areas.center.tabs[0].detached, false, "the tab is docked");
});

test("desk: after a reload a detached tab waits, dashed, and a click detaches it again", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }, { detached: ["output", "memory"] }));
  const d = started(t);
  assertEqual(t.popups.length, 0, "nothing opens by itself");
  assert(t.toasts.some((x) => /2 panels were/.test(x)), "a toast says so: " + t.toasts.join(" | "));
  const tabs = tabEls(d, "center");
  assert(tabs.every((x) => x.classList.contains("pending")), "both are dashed");
  assert(tabs.every((x) => x.children[0].textContent.startsWith("⧉ ")), "and marked ⧉");
  d.saveNow();
  assertEqual(saved(t.storage).areas.center.tabs.map((x) => x.detached), [true, true], "they stay detached in the layout until then");
  tabs[1].fire("click");
  assertEqual(t.popups.length, 1, "a click detaches that one");
  assertEqual(t.popups[0].document.title, "Memory", "the one clicked");
  assertEqual(tabEls(d, "center").map((x) => x.classList.contains("pending")), [true, false], "only the other is still waiting");
  d.close(d.find("memory")[0]);
  d.saveNow();
  assertEqual(saved(t.storage).areas.center.tabs.map((x) => [x.kind, x.detached]), [["output", true]], "a closed tab is forgotten");
});

test("desk: a mode whose tabs were detached says how to detach them again", () => {
  const t = fakePage();
  store(t, "psx", layoutOf({ left: ["editor", "output"], right: ["registers"] }, { detached: ["registers"] }));
  const d = started(t);
  d.setMode("psx");
  assert(t.toasts.some((x) => /1 panel was/.test(x)), "toast: " + t.toasts.join("|"));
});

test("desk: on a small screen every tab is in one strip and one panel fills the desktop", () => {
  const t = fakePage();
  store(t, "psx", layoutOf({ left: ["editor", "output"], right: ["registers"], bottom: ["timeline", "memory"] }));
  const d = started(t);
  d.setMode("psx");
  const before = t.storage.getItem("necro.layout.psx");
  t.page.narrow(true);
  assert(t.root.classList.contains("compact"), "the desktop is marked compact");
  const strip = d.area("compact");
  assert(!strip.el.hidden, "the single strip shows");
  assertEqual(strip.strip.children.map((x) => x.dataset.kind), ["editor", "output", "registers", "timeline", "memory"], "in compactOrder");
  const shown = () => ["editor", "output", "registers", "timeline", "memory"].filter((k) => !d.body(d.find(k)[0]).hidden);
  assertEqual(shown().length, 1, "one body shows");
  assert(["left", "center", "right", "bottom"].filter((a) => !d.area(a).el.hidden).length === 1, "in one area");
  assert(d.splitter("left").hidden && d.splitter("bottom").hidden, "no splitters");
  strip.strip.children[3].fire("click");
  assertEqual(shown(), ["timeline"], "a tab picked shows");
  assertEqual(d.dump().compact, "timeline", "it is the compact one");
  dragTab(t, strip.strip.children[3], 300, d.area("left").strip);
  assertEqual(kindsIn(d).bottom, ["timeline", "memory"], "no dragging");
  button(strip.strip.children[3], "tab-detach").fire("click", { clientX: 340 });
  assertEqual(t.popups.length, 0, "nothing detaches");
  assert(t.toasts.some((x) => /small screens/.test(x)), "a toast says so");
  d.open("reference");
  d.saveNow();
  t.page.fire("pagehide");
  assertEqual(t.storage.getItem("necro.layout.psx"), before, "nothing is saved while compact");
  d.close(d.find("reference")[0]);
  t.page.narrow(false);
  assert(!t.root.classList.contains("compact"), "widening clears the mark");
  assertEqual(d.dump().areas.bottom.selected, 0, "the areas' selections are as they were");
  assertEqual(shown().sort(), ["editor", "registers", "timeline"], "each area shows its selected tab again");
});

test("desk: on a small screen a mode switch shows its main tab", () => {
  const t = fakePage({ narrow: true });
  store(t, "psx", layoutOf({ left: ["editor", "output"], right: ["registers"] }));
  const d = started(t);
  assertEqual(d.dump().compact, "editor", "the editor when editing");
  d.area("compact").strip.children[1].fire("click");
  assertEqual(d.dump().compact, "output", "the output once picked");
  d.setMode("psx");
  assertEqual(d.dump().compact, "registers", "the CPU when debugging");
});

test("desk: a desktop started on a small screen keeps the stored layout", () => {
  const t = fakePage({ narrow: true });
  const stored = docks.serializeLayout(layoutOf({ left: ["editor"], center: ["output"], bottom: ["memory"] }, { sizes: { left: 0.2, right: 0.3, bottom: 0.4 } }));
  t.storage.setItem("necro.layout.edit", stored);
  const d = started(t);
  d.saveNow();
  t.page.fire("pagehide");
  t.page.fire("pageshow");
  assertEqual(t.storage.getItem("necro.layout.edit"), stored, "nothing saved while narrow");
  t.page.narrow(false);
  assertEqual(d.dump().sizes, { left: 0.2, right: 0.3, bottom: 0.4 }, "the stored sizes once wide");
  d.saveNow();
  assertEqual(saved(t.storage).areas.bottom.tabs.map((x) => x.kind), ["memory"], "and saving works again");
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
  assertEqual(kinds(md, "right"), ["registers", "md-z80", "md-sound", "pad"], "md right");
  const nes = docks.defaultLayout("nes");
  assertEqual(kinds(nes, "center"), ["nes-ppu"], "nes center");
  assertEqual(kinds(nes, "right"), ["registers", "nes-apu", "pad"], "nes right");
  assertEqual(kinds(nes, "bottom"), ["timeline", "stop", "memory", "find"], "nes bottom");
  const a26 = docks.defaultLayout("a26");
  assertEqual(kinds(a26, "center"), ["a26-tia"], "a26 center");
  assertEqual(kinds(a26, "right"), ["registers", "a26-audio", "pad"], "a26 right");
  const apple2 = docks.defaultLayout("apple2");
  assertEqual(kinds(apple2, "center"), ["apple2-video"], "apple2 center");
  assertEqual(kinds(apple2, "right"), ["registers", "keyboard", "apple2-speaker"], "apple2 right");
  const c64 = docks.defaultLayout("c64");
  assertEqual(kinds(c64, "center"), ["c64-vic"], "c64 center");
  assertEqual(kinds(c64, "right"), ["registers", "c64-sid", "c64-cia", "keyboard", "pad"], "c64 right");
  const amiga = docks.defaultLayout("amiga");
  assertEqual(amiga.sizes, { left: 0.3, right: 0.26, bottom: 0.28 }, "amiga sizes");
  assertEqual(kinds(amiga, "left"), ["editor", "output"], "amiga left");
  assertEqual(kinds(amiga, "center"), ["amiga-chipset"], "amiga center");
  assertEqual(kinds(amiga, "right"), ["registers", "amiga-paula", "pad"], "amiga right");
  assertEqual(kinds(amiga, "bottom"), ["timeline", "stop", "memory", "find"], "amiga bottom");
  const edit = docks.defaultLayout("edit");
  assertEqual(edit.sizes, { left: 0.5, right: 0.3, bottom: 0.3 }, "edit sizes");
  assertEqual([kinds(edit, "left"), kinds(edit, "center"), kinds(edit, "right"), kinds(edit, "bottom")],
    [["editor"], ["output"], [], []], "edit areas");
  assertEqual(docks.defaultLayout("nonsense"), edit, "an unknown mode gets editing's");
  assertEqual(psx.floating, [], "nothing floats");
  psx.areas.left.tabs.pop();
  assertEqual(kinds(docks.defaultLayout("psx"), "left"), ["editor", "output"], "a copy: the default is untouched");
  assertEqual(docks.MODE_OF, { psx: "psx", genesis: "md", amiga: "amiga", sms: "sms", neogeo: "neogeo", nes: "nes", atari2600: "a26", apple2: "apple2", c64: "c64" }, "MODE_OF");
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
  assertEqual([docks.HOME["amiga-chipset"], docks.HOME["amiga-paula"]], ["center", "right"], "the Amiga's windows' homes");
  assertEqual([docks.CATEGORY["amiga-chipset"], docks.CATEGORY["amiga-paula"]], ["machine", "machine"], "the Amiga's windows");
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
  const from = (v) => docks.parseLayout(JSON.stringify({
    version: 2, sizes: sz, areas: {}, floating: [{ kind: "tool", rect: { x: 0, y: 0, w: 1, h: 1 }, from: v }],
  })).floating[0].from;
  assertEqual([from("left"), from("bottom"), from("nowhere"), from(3), from(undefined)], ["left", "bottom", undefined, undefined, undefined],
    "a floating window keeps the area it came from when it is one");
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
  assertEqual(docks.openArea("edit", "assembly"), "center", "a Ghoul program's assembly by the output when editing");
  assertEqual(docks.openArea("nes", "assembly"), "bottom", "in sight beside the source when debugging");
  assertEqual(docks.openArea("edit", "reference"), "right", "not in the default: home");
  assertEqual(docks.openArea("psx", "memory"), "bottom", "memory");
  assertEqual(docks.openArea("nonsense", "editor"), "left", "an unknown mode is editing's");
});

// ---- fix round 1: drags that outlive their tab, the active area, scrolling into view, splitters ----

const dragLeft = (t) => !t.root.children.some((c) => c.classList.contains("tab-ghost") || c.classList.contains("drop-strip"))
  && !t.root.classList.contains("dragging") && docks.AREAS.every((a) => !t.root.children.some((c) => c.dataset?.area === a && c.children[0]?.classList.contains("drop")));

test("desk: a redraw in the middle of a tab drag doesn't lose its drop", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  const doc = t.page.document;
  dragTab(t, tabEl(d, "center", "memory"), 100, d.area("left").strip, { end: null });
  d.open("reference"); // a stop opening a panel mid-drag redraws every strip
  doc.fire("pointermove", { clientX: 120, clientY: 10 });
  doc.fire("pointerup", { clientX: 120, clientY: 10 });
  assertEqual(kindsIn(d).left, ["editor", "memory"], "the drop lands");
  assert(dragLeft(t), "ghost, drop strips, .dragging and .drop are cleared");
  doc.fire("pointerup", { clientX: 120, clientY: 10 });
  assertEqual(kindsIn(d).left, ["editor", "memory"], "a later pointerup does nothing");
});

test("desk: a cancelled pointer or a narrowing page ends a tab drag", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  const mem = tabEl(d, "center", "memory");
  dragTab(t, mem, 100, d.area("left").strip, { end: "pointercancel" });
  assert(dragLeft(t), "pointercancel clears the drag");
  assertEqual(kindsIn(d).center, ["output", "memory"], "and moves nothing");
  const mem2 = tabEl(d, "center", "memory");
  dragTab(t, mem2, 100, d.area("left").strip, { end: null });
  t.page.narrow(true);
  assert(!t.root.children.some((c) => c.classList.contains("tab-ghost") || c.classList.contains("drop-strip")), "narrowing clears the drag");
  mem2.fire("pointerup", { clientX: 100, clientY: 10 });
  t.page.narrow(false);
  assertEqual(kindsIn(d).center, ["output", "memory"], "and the pointerup after it moves nothing");
  assert(dragLeft(t), "all clear");
});

test("desk: a tab dropped on the folded center's strip unfolds the center", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], right: ["output", "memory"] }));
  const d = started(t);
  dragTab(t, tabEl(d, "right", "memory"), 400, null, { end: null });
  const strip = t.root.children.find((c) => c.classList.contains("drop-strip") && c.dataset.area === "center");
  assert(strip, "the center's drop strip");
  t.page.document.pointAt(() => strip);
  t.page.document.fire("pointerup", { clientX: 400, clientY: 10 });
  assertEqual(kindsIn(d).center, ["memory"], "docked in the center");
  assert(!d.area("center").el.hidden && !d.splitter("right").hidden, "which unfolds, with the splitter beside right");
});

test("desk: an area emptied by a close or a drag isn't left active", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"], right: ["memory"] }));
  const d = started(t);
  tabEl(d, "right", "memory").fire("click");
  assertEqual(d.dump().active, "right", "right active");
  d.close(d.find("memory")[0]);
  assert(d.dump().active !== "right" && d.dump().areas[d.dump().active].kinds.length, "a closing empties it: an area with tabs is");
  d.open("memory"); // into the bottom, its home
  dragTab(t, tabEl(d, "bottom", "memory"), 100, d.area("left").strip);
  assertEqual(d.dump().active, "left", "a drag: the area it went to");
  d.area("center").el.fire("pointerdown");
  dragTab(t, tabEl(d, "center", "output"), 100, d.area("left").strip);
  assertEqual(d.dump().active, "left", "the center emptied by a drag isn't active");
});

test("desk: a tab selected from outside scrolls into view in its strip", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"], bottom: ["memory", "reference"] }));
  const d = started(t);
  d.focus(d.find("memory")[0]);
  assertEqual(tabEl(d, "bottom", "memory").scrolled, { block: "nearest", inline: "nearest" }, "focus");
  d.open("reference", {}, { reuse: true });
  assertEqual(tabEl(d, "bottom", "reference").scrolled, { block: "nearest", inline: "nearest" }, "open");
  t.page.narrow(true);
  d.open("memory", {}, { reuse: true });
  const c = d.area("compact").strip.children.find((x) => x.dataset.kind === "memory");
  assertEqual(c.scrolled, { block: "nearest", inline: "nearest" }, "in the compact strip");
});

test("desk: a splitter keeps where it was grabbed, and a double-click resets only its own size", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"], right: ["memory"], bottom: ["reference"] }, { sizes: { left: 0.3, right: 0.26, bottom: 0.28 } }));
  const d = started(t);
  const s = d.splitter("left");
  s.fire("pointerdown", { clientX: 301, clientY: 50 }); // 2 px left of its centre
  s.fire("pointermove", { clientX: 401, clientY: 50 });
  assertEqual(d.dump().sizes.left, 0.4, "moved by exactly the pointer's 100 px");
  s.fire("pointerup", { clientX: 401, clientY: 50 });
  d.splitter("bottom").fire("dblclick");
  assertEqual(d.dump().sizes, { left: 0.4, right: 0.26, bottom: docks.defaultLayout("edit").sizes.bottom }, "bottom back to edit's default, the others kept");
  d.splitter("right").fire("dblclick");
  assertEqual(d.dump().sizes.right, docks.defaultLayout("edit").sizes.right, "right too");
});

// ---- floating tabs (web/desk/float.js) ----

// a tab's floating window: { el, body, bar, rect }
const win = (d, kind, n = 0) => d.float(d.find(kind)[n]);
const fbtn = (w, cls) => w.bar.children.find((c) => c.classList.contains(cls)) ?? null;
const edge = (w, e) => w.el.children.find((c) => c.dataset.edge === e);
// selects the tab (a click long after any other), then clicks its ⇱
let clock = 0;
function floatTab(d, area, kind) {
  tabEl(d, area, kind).fire("click", { timeStamp: (clock += 10000) });
  button(tabEl(d, area, kind), "tab-float").fire("click", { timeStamp: (clock += 10000) });
}
const zOf = (w) => Number(w.el.style.zIndex);

test("desk: ⇱ floats a tab near the middle, cascading; its area folds if it was the last", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"], right: ["memory"], bottom: ["reference"] }));
  const d = started(t);
  const sel = tabEl(d, "right", "memory");
  assert(button(sel, "tab-float"), "the selected tab has ⇱");
  assertEqual(sel.children.slice(1).map((c) => c.textContent), ["⇱", "⧉", "×"], "beside ⧉ and ×");
  floatTab(d, "right", "memory");
  assertEqual(kindsIn(d).right, [], "it leaves its strip");
  assert(d.area("right").el.hidden, "which folds");
  assertEqual(d.dump().floating, ["memory"], "it floats");
  const w = win(d, "memory");
  assert(w.el.parentElement === t.root && w.el.classList.contains("float") && w.el.classList.contains("cat-inspect"), "a window in the desktop, in its colour");
  assertEqual(w.rect, { x: 260, y: 120, w: 480, h: 360 }, "480x360 in the middle");
  assert(d.body(d.find("memory")[0]).parentElement === w.body, "its body moved into the window");
  assertEqual(d.body(d.find("memory")[0]).hidden, false, "and shows");
  assertEqual(w.bar.children[0].textContent, "Memory", "titled");
  assertEqual(w.bar.children.slice(1).map((c) => c.textContent), ["⇲", "⧉", "×"], "with ⇲ ⧉ ×");
  floatTab(d, "bottom", "reference");
  assertEqual(win(d, "reference").rect, { x: 284, y: 144, w: 480, h: 360 }, "the next one 24 px further");
  assert(zOf(win(d, "reference")) > zOf(w), "on top");
  floatTab(d, "left", "editor");
  assert(!fbtn(win(d, "editor"), "float-close"), "the editor's window has no ×");
  d.saveNow();
  assertEqual(saved(t.storage).floating.map((x) => x.kind), ["memory", "reference", "editor"], "saved, bottom first");
});

test("desk: double-clicking a tab floats it; its buttons and slow clicks don't", () => {
  const t = fakePage({ allowPopups: false });
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory", "reference"] }));
  const d = started(t);
  tabEl(d, "center", "memory").fire("click", { timeStamp: 1000 });
  tabEl(d, "center", "memory").fire("click", { timeStamp: 1200 }); // the strip was redrawn in between
  assertEqual(d.dump().floating, ["memory"], "two clicks on the same tab float it");
  tabEl(d, "center", "output").fire("click", { timeStamp: 2000 });
  tabEl(d, "center", "output").fire("click", { timeStamp: 2600 });
  assertEqual(d.dump().floating, ["memory"], "too slow: two selections");
  tabEl(d, "center", "reference").fire("click", { timeStamp: 3000 });
  button(tabEl(d, "center", "reference"), "tab-detach").fire("click", { timeStamp: 3100, clientX: 40 });
  button(tabEl(d, "center", "reference"), "tab-detach").fire("click", { timeStamp: 3200, clientX: 40 });
  assertEqual(d.dump().floating, ["memory"], "a double-click on a button floats nothing");
  tabEl(d, "center", "reference").fire("click", { timeStamp: 3300 });
  assertEqual(d.dump().floating, ["memory"], "nor does a click on the tab after one on its button");
  tabEl(d, "center", "output").fire("click", { timeStamp: 4000 });
  tabEl(d, "center", "reference").fire("click", { timeStamp: 4100 });
  assertEqual(d.dump().floating, ["memory"], "nor clicks on two tabs");
});

test("desk: the second click of a double-click floats the tab when a button has moved under the pointer", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory", "reference"] }));
  const d = started(t), before = t.popups.length, at = { clientX: 300, clientY: 10 };
  for (const [kind, cls] of [["memory", "tab-detach"], ["reference", "tab-close"]]) {
    tabEl(d, "center", kind).fire("click", { timeStamp: (clock += 10000), ...at });
    button(tabEl(d, "center", kind), cls).fire("click", { timeStamp: (clock += 150), ...at, clientX: 301 });
  }
  assertEqual(d.dump().floating, ["memory", "reference"], "both float: neither is detached nor closed");
  tabEl(d, "center", "output").fire("click", { timeStamp: (clock += 10000), ...at, detail: 1 });
  button(tabEl(d, "center", "output"), "tab-detach").fire("click", { timeStamp: (clock += 480), ...at, detail: 2 });
  assertEqual(d.dump().floating, ["memory", "reference", "output"], "a slower one floats too, when the system counts it as a double-click");
  assertEqual(t.popups.length, before, "no browser window opens");
});

test("desk: a button reached by moving the pointer, or later, does its own job right after a click on the tab", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory", "reference"] }));
  const d = started(t);
  tabEl(d, "center", "memory").fire("click", { timeStamp: (clock += 10000), clientX: 300, clientY: 10 });
  button(tabEl(d, "center", "memory"), "tab-close").fire("click", { timeStamp: (clock += 150), clientX: 340, clientY: 10 });
  tabEl(d, "center", "reference").fire("click", { timeStamp: (clock += 10000), clientX: 300, clientY: 10 });
  button(tabEl(d, "center", "reference"), "tab-close").fire("click", { timeStamp: (clock += 600), clientX: 300, clientY: 10 });
  assertEqual(d.dump().floating, [], "nothing floats");
  assertEqual(kindsIn(d).center, ["output"], "both are closed");
});

test("desk: a tab dropped over an area's body floats with its title bar under the pointer, clamped", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory", "reference"] }));
  const d = started(t);
  dragTab(t, tabEl(d, "center", "memory"), 500, d.area("center").host, { y: 300 });
  assertEqual(d.dump().floating, ["memory"], "it floats");
  assertEqual(win(d, "memory").rect, { x: 460, y: 288, w: 480, h: 360 }, "the title bar under the pointer");
  assert(dragLeft(t), "the drag is over");
  dragTab(t, tabEl(d, "center", "reference"), 990, null, { y: 590 });
  assertEqual(win(d, "reference").rect, { x: 1000 - 80, y: 600 - 26, w: 480, h: 360 }, "clamped to the desktop");
  dragTab(t, tabEl(d, "center", "output"), 500, null, { y: 700 });
  assertEqual(kindsIn(d).center, ["output"], "a drop below the desktop cancels");
});

// moves a floating window's title bar from (x0, y0) to (x, y), over `over`
function dragBar(t, w, x0, y0, x, y, over, { end = "pointerup" } = {}) {
  t.page.document.pointAt(() => over);
  w.bar.fire("pointerdown", { clientX: x0, clientY: y0 });
  w.bar.fire("pointermove", { clientX: x, clientY: y });
  if (end) t.page.document.fire(end, { clientX: x, clientY: y });
}

test("desk: a floating window dragged onto a strip docks there, at the pointer", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor", "output"], center: ["memory", "reference"] }));
  const d = started(t);
  floatTab(d, "center", "memory");
  const w = win(d, "memory"), [mem] = d.find("memory");
  boxes(d, "left");
  dragBar(t, w, 300, 130, 120, 10, d.area("left").strip, { end: null });
  assert(w.el.classList.contains("moving"), "the window is marked moving (it lets the pointer through)");
  assert(d.area("left").strip.classList.contains("over") && d.area("center").strip.classList.contains("drop"), "the strips light up");
  assertEqual(t.root.children.filter((c) => c.classList.contains("drop-strip")).map((c) => c.dataset.area).sort(), ["bottom", "right"], "and the folded areas' strips");
  t.page.document.fire("pointerup", { clientX: 120, clientY: 10 });
  assertEqual(kindsIn(d).left, ["editor", "memory", "output"], "docked between");
  assertEqual(d.dump().areas.left.selected, 1, "selected");
  assertEqual(d.dump().floating, [], "no longer floating");
  assert(!w.el.parentElement, "its window is gone");
  assert(d.body(mem).parentElement === d.area("left").host && !d.body(mem).hidden, "its body is in the area, shown");
  assert(dragLeft(t), "nothing is lit");
  floatTab(d, "left", "memory");
  dragBar(t, win(d, "memory"), 300, 130, 980, 300, null, { end: null });
  const right = t.root.children.find((c) => c.classList.contains("drop-strip") && c.dataset.area === "right");
  t.page.document.pointAt(() => right);
  t.page.document.fire("pointerup", { clientX: 980, clientY: 300 });
  assertEqual(kindsIn(d).right, ["memory"], "a folded area's strip docks it there");
  assert(!d.area("right").el.hidden, "and unfolds it");
});

test("desk: a floating window dragged elsewhere moves, clamped, and stays floating", () => {
  const t = fakePage();
  const timers = [];
  t.page.setTimeout = (fn) => { timers.push(fn); return timers.length; };
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  floatTab(d, "center", "memory");
  const w = win(d, "memory");
  w.bar.fire("pointerdown", { clientX: 300, clientY: 130 });
  t.page.document.fire("pointerup", { clientX: 300, clientY: 130 });
  assert(!d.area("left").strip.classList.contains("drop"), "a click on the title lights nothing");
  assertEqual(t.page.document.listeners("pointermove").length, 0, "and leaves no listener");
  dragBar(t, w, 300, 130, 400, 180, d.area("center").host);
  assertEqual(w.rect, { x: 360, y: 170, w: 480, h: 360 }, "moved with the pointer");
  assertEqual(d.dump().floating, ["memory"], "still floating");
  assert(!w.el.classList.contains("moving") && dragLeft(t), "nothing lit");
  timers.pop()();
  assertEqual(saved(t.storage).floating[0].rect, { x: 0.36, y: 170 / 600, w: 0.48, h: 0.6 }, "saved as fractions");
  dragBar(t, w, 400, 180, 5000, 5000, null);
  assertEqual(w.rect, { x: 920, y: 574, w: 480, h: 360 }, "its title bar stays on the desktop");
  dragBar(t, w, 950, 580, -5000, -5000, null);
  assertEqual(w.rect, { x: 80 - 480, y: 0, w: 480, h: 360 }, "on both sides");
});

test("desk: ⇲ docks a floating window where it came from, or in its home area", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor", "memory"], center: ["output"] }));
  const d = started(t);
  floatTab(d, "left", "memory");
  fbtn(win(d, "memory"), "float-dock").fire("click");
  assertEqual(kindsIn(d).left, ["editor", "memory"], "back at the end of the strip it came from");
  assertEqual(d.dump().areas.left.selected, 1, "selected");
  const l = layoutOf({ left: ["editor"], center: ["output"] });
  l.floating = [
    { kind: "memory", state: {}, detached: false, rect: { x: 0.1, y: 0.1, w: 0.4, h: 0.5 } },
    { kind: "reference", state: {}, detached: false, rect: { x: 0.2, y: 0.2, w: 0.4, h: 0.5 }, from: "left" },
  ];
  const t2 = fakePage();
  store(t2, "edit", l);
  const d2 = started(t2);
  fbtn(win(d2, "memory"), "float-dock").fire("click");
  assertEqual(kindsIn(d2).bottom, ["memory"], "never docked: its home");
  fbtn(win(d2, "reference"), "float-dock").fire("click");
  assertEqual(kindsIn(d2).left, ["editor", "reference"], "the area the layout says it came from");
});

test("desk: a floating window is resized from its edges and corners, clamped", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  floatTab(d, "center", "memory");
  const w = win(d, "memory"), doc = t.page.document;
  const pull = (e, dx, dy) => {
    edge(w, e).fire("pointerdown", { clientX: 500, clientY: 300 });
    doc.fire("pointermove", { clientX: 500 + dx, clientY: 300 + dy });
    doc.fire("pointerup", { clientX: 500 + dx, clientY: 300 + dy });
  };
  pull("se", 100, 40);
  assertEqual(w.rect, { x: 260, y: 120, w: 580, h: 400 }, "the corner follows");
  pull("se", -2000, -2000);
  assertEqual(w.rect, { x: 260, y: 120, w: MIN_W, h: MIN_H }, "not under the minimum");
  pull("e", 300, 0);
  pull("s", 0, 300);
  pull("w", 2000, 0);
  assertEqual(w.rect, { x: 260 + 300, y: 120, w: MIN_W, h: 360 }, "west: the right edge stays put at the minimum");
  pull("n", 0, 2000);
  assertEqual(w.rect, { x: 560, y: 120 + 300, w: MIN_W, h: MIN_H }, "north: the bottom edge stays put");
  pull("nw", -100, -100);
  assertEqual(w.rect, { x: 460, y: 320, w: 300, h: 160 }, "north-west");
  pull("n", 0, -2000);
  assertEqual(w.rect.y, 0, "not above the desktop");
  d.saveNow();
  assertEqual(saved(t.storage).floating[0].rect.w, 0.3, "saved");
});

test("desk: clicking a floating window raises it; focus and open raise it too", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"], bottom: ["memory", "reference"] }));
  const d = started(t);
  floatTab(d, "bottom", "memory");
  floatTab(d, "bottom", "reference");
  const m = win(d, "memory"), r = win(d, "reference");
  assertEqual(d.dump().floating, ["memory", "reference"], "bottom first");
  m.body.fire("pointerdown");
  assertEqual(d.dump().floating, ["reference", "memory"], "a click raises it");
  assert(zOf(m) > zOf(r), "above the other");
  d.focus(d.find("reference")[0]);
  assertEqual(d.dump().floating, ["memory", "reference"], "focus raises");
  floatTab(d, "center", "output");
  d.focus(d.find("memory")[0]);
  d.open("output");
  assertEqual(d.dump().floating, ["reference", "memory", "output"], "open of a single kind raises it");
  assertEqual(d.dump().areas.left, { kinds: ["editor"], selected: 0 }, "and leaves the areas alone");
});

test("desk: floating windows are saved and restored, rects as fractions, with where they came from", () => {
  const t = fakePage();
  const d = started(t);
  d.open("memory", { address: 16 });
  floatTab(d, "bottom", "memory");
  d.open("reference", { word: "lw" });
  dragTab(t, tabEl(d, "right", "reference"), 300, d.area("left").host, { y: 200 });
  d.saveNow();
  const l = saved(t.storage);
  assertEqual(l.floating, [
    { kind: "memory", state: { address: 16 }, detached: false, rect: { x: 0.26, y: 0.2, w: 0.48, h: 0.6 }, from: "bottom" },
    { kind: "reference", state: { word: "lw" }, detached: false, rect: { x: 0.26, y: 188 / 600, w: 0.48, h: 0.6 }, from: "right" },
  ], "bottom first, with fractions and their areas");
  const t2 = fakePage();
  t2.storage.setItem("necro.layout.edit", t.storage.getItem("necro.layout.edit"));
  const d2 = started(t2);
  assertEqual(d2.dump().floating, ["memory", "reference"], "floating again");
  assertEqual(win(d2, "reference").rect, { x: 260, y: 188, w: 480, h: 360 }, "where they were");
  assertEqual(kindsIn(d2), kindsIn(d), "the areas too");
  assertEqual(t2.log.filter((x) => x[0] === "mount").length, 4, "each tab mounted once");
  fbtn(win(d2, "reference"), "float-dock").fire("click");
  assertEqual(kindsIn(d2).right, ["reference"], "from is kept");
  const t3 = fakePage();
  const v2 = layoutOf({ left: ["editor"], center: ["output"] });
  v2.floating = [{ kind: "memory", state: {}, detached: false, rect: { x: 0.1, y: 0.1, w: 0.4, h: 0.5 } }];
  store(t3, "edit", v2);
  const d3 = started(t3);
  assertEqual(win(d3, "memory").rect, { x: 100, y: 60, w: 400, h: 300 }, "a stored v2 layout's floating window");
  t3.resize(2000, 1200);
  assertEqual(win(d3, "memory").rect, { x: 200, y: 120, w: 800, h: 600 }, "scaled with the desktop");
  t3.resize(300, 200);
  t3.resize(1000, 600);
  assertEqual(win(d3, "memory").rect, { x: 100, y: 60, w: 400, h: 300 }, "re-clamped from its fractions, not from a clamped rect");
});

test("desk: a floating tab the layout places is reused, wherever it goes", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"], bottom: ["memory"] }));
  const d = started(t);
  const [mem] = d.find("memory");
  floatTab(d, "bottom", "memory");
  d.setMode("psx");
  assertEqual(d.find("memory"), [mem], "the same tab");
  assertEqual(kindsIn(d).bottom, ["timeline", "memory"], "docked where the next mode's layout puts it");
  assertEqual(d.dump().floating, [], "not floating");
  assert(!t.root.children.some((c) => c.classList.contains("float")), "no window left");
});

test("desk: Reset docks the floating tabs the default doesn't place into their home areas", () => {
  const t = fakePage(), d = started(t);
  d.open("memory");
  floatTab(d, "bottom", "memory");
  d.open("reference");
  floatTab(d, "right", "reference");
  floatTab(d, "center", "output");
  d.reset();
  assertEqual(kindsIn(d), { left: ["editor"], center: ["output"], right: ["reference"], bottom: ["memory"] }, "the default, the rest home");
  assertEqual(d.dump().floating, [], "nothing floats");
  assert(!t.root.children.some((c) => c.classList.contains("float")), "no windows");
});

test("desk: a mode switch closes the floating panels of other modes", () => {
  const t = fakePage(), d = started(t);
  d.setMode("psx");
  floatTab(d, "right", "registers");
  d.open("reference");
  floatTab(d, "right", "reference");
  d.setMode("edit");
  assertEqual(d.find("registers"), [], "the CPU's window closes");
  assertEqual(d.dump().floating, ["reference"], "a panel of both modes stays floating");
  assert(t.root.children.filter((c) => c.classList.contains("float")).length === 1, "one window");
});

test("desk: on a small screen floating tabs are at the end of the strip, and float again when wide", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  floatTab(d, "center", "memory");
  const w = win(d, "memory"), [mem] = d.find("memory");
  const before = t.storage.getItem("necro.layout.edit");
  t.page.narrow(true);
  assert(w.el.hidden, "the window is hidden");
  const strip = d.area("compact").strip.children;
  assertEqual(strip.map((x) => x.dataset.kind), ["editor", "output", "memory"], "the floating tab last");
  assert(strip.every((x) => !button(x, "tab-float")), "no ⇱");
  strip[2].fire("click");
  assertEqual(d.dump().compact, "memory", "picked");
  const host = d.body(mem).parentElement;
  assert(docks.AREAS.some((a) => d.area(a).host === host && !d.area(a).el.hidden), "its body shows in the shown area");
  assertEqual(d.body(mem).hidden, false, "shown");
  assertEqual(["editor", "output"].filter((k) => !d.body(d.find(k)[0]).hidden), [], "alone");
  w.bar.fire("pointerdown", { clientX: 300, clientY: 130 });
  w.bar.fire("pointermove", { clientX: 400, clientY: 230 });
  t.page.document.fire("pointerup", { clientX: 400, clientY: 230 });
  assertEqual(w.rect, { x: 260, y: 120, w: 480, h: 360 }, "no moving");
  d.area("compact").strip.children[1].fire("click", { timeStamp: 0 });
  d.area("compact").strip.children[1].fire("click", { timeStamp: 10 });
  assertEqual(d.dump().floating, ["memory"], "double-clicking floats nothing");
  d.saveNow();
  assertEqual(t.storage.getItem("necro.layout.edit"), before, "nothing saved");
  t.page.narrow(false);
  assert(!w.el.hidden, "the window is back");
  assert(d.body(mem).parentElement === w.body && !d.body(mem).hidden, "with its body");
  assertEqual(w.rect, { x: 260, y: 120, w: 480, h: 360 }, "where it was");
});

test("desk: a floating window detaches, stays as a placeholder, and takes its body back", () => {
  const t = fakePage();
  t.page.requestAnimationFrame = (fn) => { fn(); return 0; };
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  floatTab(d, "center", "memory");
  const w = win(d, "memory"), [mem] = d.find("memory");
  fbtn(w, "float-detach").fire("click");
  assertEqual(t.popups.length, 1, "a popup");
  assert(t.popups[0].document.body.children[0] === d.body(mem), "with its body");
  assert(w.el.parentElement === t.root && w.el.classList.contains("detached"), "the window stays, marked");
  const note = w.body.children.find((c) => c.classList.contains("area-note"));
  assert(note && !note.hidden && /own browser window/.test(note.textContent), "with the note");
  assert(fbtn(w, "float-detach").hidden, "and no ⧉");
  d.saveNow();
  assertEqual(saved(t.storage).floating[0].detached, true, "saved detached");
  note.fire("click");
  assertEqual(t.popups[0].focused, 1, "a click on it brings its window forward");
  d.focus(mem);
  assertEqual(t.popups[0].focused, 2, "so does focus");
  t.log.length = 0;
  t.popups[0].close();
  assert(d.body(mem).parentElement === w.body && !d.body(mem).hidden, "back in the floating window");
  assert(note.hidden && !w.el.classList.contains("detached"), "no note");
  assert(t.log.some((x) => x[0] === "resized"), "told its size");
});

test("desk: a floating window that was detached waits, and its dashed ⧉ detaches it again", () => {
  const t = fakePage();
  const l = layoutOf({ left: ["editor"], center: ["output"] });
  l.floating = [{ kind: "memory", state: {}, detached: true, rect: { x: 0.1, y: 0.1, w: 0.4, h: 0.5 } }];
  store(t, "edit", l);
  const d = started(t);
  assert(t.toasts.some((x) => /1 panel was/.test(x)), "the toast");
  const w = win(d, "memory");
  assert(fbtn(w, "float-detach").classList.contains("pending"), "its ⧉ is dashed");
  d.saveNow();
  assertEqual(saved(t.storage).floating[0].detached, true, "still detached in the layout");
  fbtn(w, "float-detach").fire("click");
  assertEqual(t.popups.length, 1, "a click detaches it");
  assert(!fbtn(w, "float-detach").classList.contains("pending"), "no longer waiting");
});

test("desk: closing a floating tab takes its window away", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  floatTab(d, "center", "memory");
  const w = win(d, "memory"), [mem] = d.find("memory");
  fbtn(w, "float-close").fire("click");
  assertEqual(d.find("memory"), [], "closed");
  assert(t.log.some((x) => x[0] === "unmount" && x[2] === mem), "unmounted");
  assert(!w.el.parentElement, "its window is gone");
  assertEqual(d.dump().floating, [], "nothing floats");
  d.saveNow();
  assertEqual(saved(t.storage).floating, [], "saved");
});

// ---- fix round 1: a floating window's move that ends without a release over a strip ----

const listening = (t) => ["pointermove", "pointerup", "pointercancel"].reduce((n, x) => n + t.page.document.listeners(x).length, 0);

test("desk: a floating window's move ended by a lost release, a pointercancel or narrowing is cleared and docks nothing", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor", "output"], center: ["memory", "reference"] }));
  const d = started(t);
  floatTab(d, "center", "memory");
  const w = win(d, "memory"), doc = t.page.document;
  const check = (what) => {
    assert(!w.el.classList.contains("moving"), what + ": no longer click-through");
    assert(dragLeft(t), what + ": nothing lit");
    assertEqual(listening(t), 0, what + ": no listener left");
    assertEqual(d.dump().floating, ["memory"], what + ": still floating");
  };
  dragBar(t, w, 300, 130, 120, 10, d.area("left").strip, { end: null });
  doc.fire("pointermove", { clientX: 130, clientY: 10, buttons: 0 });
  check("a move with no button held");
  doc.fire("pointerup", { clientX: 130, clientY: 10 });
  assertEqual(kindsIn(d).left, ["editor", "output"], "a later release docks nothing");
  dragBar(t, w, 120, 10, 130, 12, d.area("left").strip, { end: "pointercancel" });
  check("pointercancel");
  dragBar(t, w, 130, 12, 140, 14, d.area("left").strip, { end: null });
  w.bar.fire("lostpointercapture");
  check("lost capture");
  const before = w.rect;
  dragBar(t, w, 140, 14, 300, 200, d.area("left").strip, { end: null });
  t.page.narrow(true);
  assert(dragLeft(t), "narrowing: nothing lit");
  doc.fire("pointermove", { clientX: 400, clientY: 300 });
  doc.fire("pointerup", { clientX: 400, clientY: 300 });
  assertEqual(listening(t), 0, "narrowing: no listener left after the release");
  t.page.narrow(false);
  assertEqual(d.dump().floating, ["memory"], "narrowing: still floating");
  t.resize(2000, 1200);
  t.resize(1000, 600);
  assertEqual(w.rect, before, "its fractions weren't touched by the release while compact: where its last finished move left it");
});

test("desk: a tab drag whose release was lost is cancelled", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }));
  const d = started(t);
  dragTab(t, tabEl(d, "center", "memory"), 100, d.area("left").strip, { end: null });
  t.page.document.fire("pointermove", { clientX: 110, clientY: 10, buttons: 0 });
  assert(dragLeft(t), "the drag is over");
  assertEqual(listening(t), 0, "no listener left");
  t.page.document.fire("pointerup", { clientX: 110, clientY: 10 });
  assertEqual(kindsIn(d).center, ["output", "memory"], "nothing moved");
  assertEqual(d.dump().floating, [], "nothing floats");
});

test("desk: during a drag other floating windows don't hide the strips under them", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor", "output"], center: ["memory", "reference"] }));
  const d = started(t);
  floatTab(d, "center", "reference");
  const r = win(d, "reference");
  dragBar(t, r, 300, 130, 120 + 180, 10 + 120 + 20, null); // its title bar now over the left strip's corner
  assertEqual(r.rect, { x: 260, y: 140, w: 480, h: 360 }, "placed");
  t.page.document.pointAt(() => d.area("left").strip);
  assert(t.page.document.elementFromPoint(300, 200) === r.el, "the window covers the point");
  boxes(d, "center", 400);
  dragTab(t, tabEl(d, "center", "memory"), 300, d.area("left").strip, { y: 200 });
  assertEqual(kindsIn(d).left, ["editor", "output", "memory"], "a tab dropped there docks in the strip under the window");
  floatTab(d, "left", "memory");
  const m = win(d, "memory");
  dragBar(t, m, 300, 130, 300, 210, d.area("left").strip);
  assertEqual(kindsIn(d).left, ["editor", "output", "memory"], "so does a floating window");
});

// ---- the final review: splitter drags that lose their release, double-clicks on dashed tabs ----

test("desk: a splitter drag ends on a lost release, a lost capture or narrowing, and changes nothing more", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output"] }, { sizes: { left: 0.3, right: 0.26, bottom: 0.28 } }));
  const d = started(t);
  const s = d.splitter("left");
  const listening = () => ["pointermove", "pointerup", "pointercancel", "lostpointercapture"].reduce((n, x) => n + s.listeners(x).length, 0);
  const base = listening();
  s.fire("pointerdown", { clientX: 303, clientY: 50 });
  s.fire("pointermove", { clientX: 403, clientY: 50 });
  s.fire("pointermove", { clientX: 503, clientY: 50, buttons: 0 });
  assertEqual(d.dump().sizes.left, 0.4, "a move with no button held changes nothing");
  assert(!s.classList.contains("dragging") && listening() === base, "and ends the drag");
  s.fire("pointermove", { clientX: 603, clientY: 50 });
  assertEqual(d.dump().sizes.left, 0.4, "later moves do nothing");
  s.fire("pointerdown", { clientX: 403, clientY: 50 });
  s.fire("lostpointercapture");
  s.fire("pointermove", { clientX: 503, clientY: 50 });
  assertEqual(d.dump().sizes.left, 0.4, "a lost capture ends it");
  assertEqual(listening(), base, "no listener left");
  s.fire("pointerdown", { clientX: 403, clientY: 50 });
  t.page.narrow(true);
  assertEqual(listening(), base, "narrowing ends it");
  s.fire("pointermove", { clientX: 503, clientY: 50 });
  t.page.narrow(false);
  assertEqual(d.dump().sizes.left, 0.4, "and the sizes stay");
});

test("desk: a double-click on a dashed tab detaches it once and doesn't float it", () => {
  const t = fakePage();
  store(t, "edit", layoutOf({ left: ["editor"], center: ["output", "memory"] }, { detached: ["memory"] }));
  const d = started(t);
  tabEl(d, "center", "memory").fire("click", { timeStamp: 1000 });
  tabEl(d, "center", "memory").fire("click", { timeStamp: 1100 });
  assertEqual(t.popups.length, 1, "detached once");
  assertEqual(d.dump().floating, [], "not floating");
  assertEqual(kindsIn(d).center, ["output", "memory"], "still docked");
});
