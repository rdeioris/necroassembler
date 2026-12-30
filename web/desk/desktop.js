// The playground's desktop: four docked areas of tabs (left, center, right, bottom; web/desk/
// docks.js says where they go), with splitters between them. Every open panel (web/panels/) is a
// tab: open(kind, state) mounts the panel into a body of its own (.tab-body) in an area, where only
// the selected tab's body shows. A tab is dragged to another strip, or to a folded area's strip,
// and an area with no tabs folds away. A tab can also float (float.js): ⇱, a double-click or a drop
// over an area's body takes it out of its strip into a window above the areas, which docks again
// when it is dragged onto a strip or by its ⇲. Each body gets a ResizeObserver from the document it
// is in, which tells the panel (at most once a frame) that its body changed size; a body is only
// moved, never rebuilt. A tab can be detached into a browser window of its own (detach.js): its
// body moves there, the tab (or the floating window) stays, and the body comes back when that
// window closes. On a small screen every tab sits in one strip, and one panel fills the desktop.

import {
  AREAS, areaRects, clampSizes, sizeFromDrag, dropStrips, insertionIndex, defaultLayout, loadLayout,
  saveLayout, matchTabs, compactOrder, openArea, homeOf, insertAt, removeAt, move, selectAfterRemove, LAYOUT_VERSION,
} from "./docks.js";
import { createArea } from "./area.js";
import { createFloat } from "./float.js";
import { clampRect, toFractions, fromFractions, MIN_W, MIN_H } from "./geometry.js";
import { detachBody } from "./detach.js";

/** A floating window's size when a tab floats, and how far each new one is cascaded. */
const FLOAT_W = 480, FLOAT_H = 360, CASCADE = 24;
/** Where a dropped tab's floating window goes: its title bar under the pointer. */
const GRAB_X = 40, GRAB_Y = 12;
/** The floating windows' stacking, above the areas (1) and the splitters (2). */
const FLOAT_Z = 10;
const DETACHED_NOTE = "⧉ In its own browser window: click its tab to bring it forward";
const DETACHED_FLOAT_NOTE = "⧉ In its own browser window: click here to bring it forward";

let nextId = 1;

/** `root`: the desktop element; `panels`: kind → panel module;
 * `context({ id, kind, state, signal, setTitle, close })` → the ctx a panel is mounted with;
 * `storage`: localStorage or a stand-in; `toast(text)`: a short message to the user; `keys`:
 * { down(e), up(e), blur() }, the page's shortcuts, for the keys pressed in a detached window. */
export function createDesktop({ root, panels, context, storage, toast = () => {}, keys = { down() {}, up() {} } }) {
  const doc = root.ownerDocument, view = doc.defaultView;
  // id -> { id, kind, title, area, float, body, mounted, ac, state, detached, popup, observer, poke };
  // a docked tab has an area, a floating one has none and a float: { win, frac, from } (its window,
  // its rect in fractions of the desktop, and the area it docks back into, or null for its home)
  const tabs = new Map();
  // each area's tab ids, in the strip's order, and its selected index
  const docked = Object.fromEntries(AREAS.map((a) => [a, { ids: [], selected: 0 }]));
  let floating = []; // the floating tabs' ids, bottom first
  let sizes = defaultLayout("edit").sizes;
  let active = "left"; // the area keys and focus go to: the one last clicked
  let mode = "edit";
  // below 800 px of width: one strip of every tab, and one panel filling the desktop
  const narrow = view.matchMedia("(max-width: 799.98px)");
  const compact = () => narrow.matches;
  let compactSel = null; // the tab shown while compact; the areas' own selections are kept for widening
  let quiet = false; // while a layout is being applied: what changes is not the user's
  let started = false; // until start(), nothing is saved: a reload while the page loads keeps the layout
  let saveTimer = 0;
  let endSplit = null; // ends the splitter drag going on, if any
  const pending = new Set(); // tabs that were detached before a reload: a click detaches them again

  const areaCallbacks = (name) => ({
    activate: () => activate(name),
    select: (id) => clickTab(id),
    float: (id) => floatTab(id),
    close: (id) => close(id),
    detach: (id) => detachClicked(id),
    dragStart, dragMove, dragEnd, dragCancel,
  });
  const areas = Object.fromEntries(AREAS.map((a) => [a, createArea(doc, a, areaCallbacks(a))]));
  const strip = createArea(doc, "compact", { ...areaCallbacks("compact"), activate() {} });
  strip.el.classList.add("compact-strip");
  const splitters = Object.fromEntries(["left", "right", "bottom"].map((id) => [id, splitter(id)]));
  root.append(...AREAS.map((a) => areas[a].el), ...Object.values(splitters), strip.el);

  const deskSize = () => ({ w: root.clientWidth || 0, h: root.clientHeight || 0 });
  const occupied = () => Object.fromEntries(AREAS.map((a) => [a, docked[a].ids.length > 0]));
  const selectedId = (a) => docked[a].ids[docked[a].selected] ?? null;
  const isShown = (t) => (compact() ? t.id === compactSel : t.float ? true : selectedId(t.area) === t.id);
  // the area a tab is shown in on a small screen: its own, or for a floating one where it came from
  const compactArea = (t) => t.area ?? t.float?.from ?? homeOf(t.kind);
  // where a tab's body goes (when it isn't detached)
  const hostOf = (t) => (t.float && !compact() ? t.float.win.body : areas[compactArea(t)].host);
  let lastRects = null;

  // ---- drawing ----

  /** Places the areas and the splitters for the desktop's size (no tab is redrawn). */
  function layout() {
    root.classList.toggle("compact", compact());
    const d = deskSize(), r = areaRects(sizes, occupied(), d);
    lastRects = r;
    for (const a of AREAS) {
      // while compact, the area holding the shown tab fills the desktop under the strip (CSS)
      if (compact()) areas[a].el.hidden = !(compactSel !== null && tabs.has(compactSel) && compactArea(tabs.get(compactSel)) === a);
      else areas[a].place(r[a]);
    }
    for (const [id, el] of Object.entries(splitters)) {
      const s = r.splitters.find((x) => x.id === id);
      el.hidden = compact() || !s;
      if (s) Object.assign(el.style, { left: s.x + "px", top: s.y + "px", width: s.w + "px", height: s.h + "px" });
    }
    strip.el.hidden = !compact();
  }

  const info = (t, selected) => ({
    id: t.id, kind: t.kind, title: t.title, closable: panels[t.kind].closable !== false, selected,
    detached: t.detached, pending: pending.has(t.id),
  });

  /** Redraws the strips, shows the selected bodies, and places everything. */
  function render() {
    if (compact() && (compactSel === null || !tabs.has(compactSel))) compactSel = mainTab();
    // an area emptied by a close or a drag can't stay the active one
    if (!docked[active].ids.length) active = AREAS.find((a) => docked[a].ids.length) ?? active;
    for (const a of AREAS) {
      const sel = selectedId(a);
      areas[a].render(docked[a].ids.map((id) => info(tabs.get(id), id === sel)));
      areas[a].setActive(a === active && !compact());
      const st = sel !== null ? tabs.get(sel) : null;
      const cs = compactSel !== null ? tabs.get(compactSel) : null;
      const shownHere = compact() ? (cs && compactArea(cs) === a ? cs : null) : st;
      areas[a].setNote(shownHere?.detached ? DETACHED_NOTE : null);
    }
    if (compact()) strip.render(compactIds().map((id) => info(tabs.get(id), id === compactSel)), { draggable: false });
    floating.forEach((id, i) => {
      const t = tabs.get(id), w = t.float.win;
      w.update({ title: t.title, detached: t.detached, pending: pending.has(id) });
      w.setNote(t.detached ? DETACHED_FLOAT_NOTE : null);
      w.setZ(FLOAT_Z + i);
      w.setHidden(compact()); // a small screen shows them as tabs
    });
    for (const t of tabs.values()) {
      if (t.detached) continue;
      const host = hostOf(t);
      if (t.body.parentElement !== host) host.append(t.body); // the same document: it keeps its observer
      const show = isShown(t), was = !t.body.hidden;
      t.body.hidden = !show;
      if (show && !was) t.poke(); // shown again: its size may have changed while hidden
    }
    layout();
  }

  function activate(name) {
    if (active === name || !AREAS.includes(name)) return;
    active = name;
    for (const a of AREAS) areas[a].setActive(a === active && !compact());
  }

  // ---- the tabs ----

  function observe(t) {
    t.observer?.disconnect();
    const target = t.body, v = target.ownerDocument.defaultView;
    let frame = false;
    t.poke = () => {
      if (frame) return;
      frame = true;
      v.requestAnimationFrame(() => {
        frame = false;
        try { t.mounted?.resized?.(); } catch (e) { console.error(e); }
      });
    };
    t.observer = new v.ResizeObserver(() => t.poke());
    t.observer.observe(target);
  }

  /** Mounts a panel as a new tab docked in `area` at `index` (the end by default); not selected. */
  function mount(kind, state, area, index = Infinity) {
    const panel = panels[kind];
    const id = nextId++;
    const t = {
      id, kind, state, title: panel.title, area, detached: false, popup: null, ac: new AbortController(),
      mounted: {}, observer: null, poke() {},
    };
    t.body = doc.createElement("div");
    t.body.className = "tab-body";
    t.body.dataset.kind = kind;
    t.body.hidden = true;
    tabs.set(id, t);
    areas[area].host.append(t.body);
    docked[area].ids = insertAt(docked[area].ids, index, id);
    try {
      t.mounted = panel.mount(t.body, context({
        id, kind, state, signal: t.ac.signal,
        setTitle: (text) => {
          if (t.title === text) return;
          t.title = text;
          if (t.popup) t.popup.document.title = text;
          render();
        },
        close: () => close(id),
      })) ?? {};
    } catch (e) {
      t.body.textContent = `This panel failed to open: ${e.message}`;
      console.error(e);
    }
    observe(t);
    return t;
  }

  /** Selects a tab in its area and makes the area active, or raises a floating one. While compact
   * it is only shown: the areas' selections are kept for widening, unless `always`. */
  function select(id, always = false) {
    const t = tabs.get(id);
    if (!t) return;
    if (compact()) compactSel = id;
    if (compact() && !always) return;
    if (t.float) { raise(id); return; }
    const d = docked[t.area];
    d.selected = d.ids.indexOf(id);
    active = t.area;
  }

  /** Opens a panel. A kind opened only once that is already open, or with `reuse` any kind that
   * is (its `show(state)` is called), gets its tab selected. Otherwise a new tab opens at the end of
   * the area the mode's default layout gives its kind, or its home area, and is selected. */
  function open(kind, state = {}, { reuse = false } = {}) {
    const panel = panels[kind];
    if (!panel) return null;
    if (!panel.multi || reuse) {
      const had = [...tabs.values()].filter((t) => t.kind === kind).pop();
      if (had) {
        if (reuse) had.mounted?.show?.(state);
        focus(had.id);
        return had.id;
      }
    }
    const t = mount(kind, state, openArea(mode, kind));
    select(t.id, true);
    render();
    reveal(t.id);
    changed();
    return t.id;
  }

  /** Takes a tab out of its area's list, where the selection moves to a neighbour, or a floating
   * one out of its window, which goes. */
  function unlist(t) {
    if (t.float) {
      floating = floating.filter((x) => x !== t.id);
      t.float.win.el.remove();
      t.float = null;
      return;
    }
    const d = docked[t.area], i = d.ids.indexOf(t.id);
    if (i < 0) return;
    d.ids = removeAt(d.ids, i);
    d.selected = selectAfterRemove(d.selected, i, d.ids.length);
  }

  function close(id) {
    const t = tabs.get(id);
    if (!t) return;
    if (compactSel === id) {
      const list = compactIds(), i = list.indexOf(id);
      compactSel = list[i + 1] ?? list[i - 1] ?? null;
    }
    unlist(t);
    tabs.delete(id);
    pending.delete(id);
    t.observer?.disconnect();
    t.ac.abort();
    try { t.mounted?.unmount?.(); } catch (e) { console.error(e); }
    const popup = t.popup;
    t.popup = null;
    popup?.close();
    t.body.remove();
    render();
    changed();
  }

  /** Selects the tab and activates its area, or raises a floating one; a detached one's browser
   * window comes forward. */
  function focus(id) {
    const t = tabs.get(id);
    if (!t) return;
    const before = compact() ? compactSel : t.float ? null : selectedId(t.area);
    select(id);
    render();
    reveal(id);
    if (t.detached) t.popup?.focus();
    if (before !== id && !t.float) changed();
  }

  // a tab selected from outside (a stop, the Windows menu) scrolls into view in its strip
  function reveal(id) {
    const t = tabs.get(id);
    if (!t) return;
    const el = compact() ? strip.tabEl(id) : t.float ? null : areas[t.area].tabEl(id);
    el?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }

  // a click on a tab: selects it; a detached one comes forward, and a pending one detaches again
  function clickTab(id) {
    focus(id);
    if (pending.has(id)) detachClicked(id);
  }

  function detachClicked(id) {
    if (compact()) toast("Detach is unavailable on small screens");
    else detach(id);
  }

  /** Moves a tab (docked or floating) to `area` at `index` (in the list without it), selected
   * there. */
  function moveTab(id, area, index) {
    const t = tabs.get(id);
    if (!t) return;
    if (t.area === area) {
      const d = docked[area];
      d.ids = move(d.ids, d.ids.indexOf(id), index);
    } else {
      if (!docked[area].ids.length && area !== "center") {
        // a folded area unfolds at its default size
        sizes = { ...sizes, [area]: defaultLayout(mode).sizes[area] };
      }
      unlist(t);
      t.area = area;
      docked[area].ids = insertAt(docked[area].ids, index, id);
    }
    select(id);
    render();
    changed();
  }

  // the tabs as the compact strip lists them: left's, center's, right's, bottom's, then the floating ones
  const compactIds = () => compactOrder({ areas: Object.fromEntries(AREAS.map((a) => [a, { tabs: docked[a].ids }])), floating });
  // the mode's main tab, shown first on a small screen: the editor when editing, the CPU when debugging
  const mainTab = () => find(mode === "edit" ? "editor" : "registers")[0] ?? compactIds()[0] ?? null;

  // ---- detaching ----

  /** Moves the tab's body into its own browser window; it comes back when that window is closed. */
  function detach(id) {
    const t = tabs.get(id);
    if (!t || t.detached || compact()) return;
    const r = (t.float ? t.float.win.rect : lastRects?.[t.area]) ?? { w: 640, h: 480 };
    const popup = detachBody({
      opener: view, body: t.body, title: t.title, rect: r, keys, onClosed: () => dock(id),
    });
    if (!popup) {
      toast("The browser blocked the new window: allow pop-ups for this page to detach panels");
      return;
    }
    pending.delete(id);
    t.detached = true;
    t.popup = popup;
    t.body.hidden = false;
    observe(t);
    render();
    changed();
  }

  /** Takes a detached tab's body back into its area, or its floating window. */
  function dock(id) {
    const t = tabs.get(id);
    if (!t || !t.detached) return;
    t.detached = false;
    t.popup = null;
    hostOf(t).append(doc.adoptNode(t.body));
    t.body.hidden = true; // render shows it if it is selected, and tells the panel
    observe(t);
    render();
    changed();
  }

  // ---- floating tabs ----

  const deskFrac = (r) => {
    const d = deskSize();
    return d.w && d.h ? toFractions(r, d) : null;
  };

  /** Gives a tab that is in no area's list a floating window at `rect` (pixels, clamped here),
   * remembering `from`, the area it docks back into; on top of the others. `frac`: its rect in
   * fractions when a layout gives it (else taken from the rect). */
  function toFloat(t, rect, from, frac = null) {
    const id = t.id;
    const win = createFloat(doc, t.kind, {
      closable: panels[t.kind].closable !== false,
      focus: () => raise(id),
      dock: () => dockBack(id),
      detach: () => detachClicked(id),
      close: () => close(id),
      reveal: () => t.popup?.focus(),
      moveStart: () => floatMoveStart(id),
      move: (r, e) => floatMove(id, r, e),
      moveEnd: (e) => floatMoveEnd(id, e),
      resize: (r, edges) => floatResize(id, r, edges),
      resizeEnd: () => floatPlaced(id),
    });
    t.area = null;
    t.float = { win, frac: null, from: AREAS.includes(from) ? from : null };
    const r = clampRect(rect, deskSize());
    win.place(r);
    t.float.frac = frac ?? deskFrac(r) ?? { x: 0, y: 0, w: 0.5, h: 0.5 };
    root.append(win.el);
    floating.push(id);
  }

  /** Floats a docked tab: near the middle of the desktop (cascaded over the floating windows already
   * there), or with its title bar at `at` ({ x, y } in the desktop's pixels). Its area folds if it
   * was the last tab there. */
  function floatTab(id, at = null) {
    const t = tabs.get(id);
    if (!t || t.float || compact()) return;
    const d = deskSize(), w = Math.min(FLOAT_W, d.w), h = Math.min(FLOAT_H, d.h), n = floating.length;
    const r = at ? { x: at.x - GRAB_X, y: at.y - GRAB_Y, w, h }
      : { x: Math.round((d.w - w) / 2) + CASCADE * n, y: Math.round((d.h - h) / 2) + CASCADE * n, w, h };
    const from = t.area;
    unlist(t);
    toFloat(t, r, from);
    render();
    changed();
  }

  /** Puts a floating window above the others. */
  function raise(id) {
    if (!floating.includes(id) || floating[floating.length - 1] === id) return;
    floating = [...floating.filter((x) => x !== id), id];
    floating.forEach((x, i) => tabs.get(x).float.win.setZ(FLOAT_Z + i));
    changed();
  }

  /** ⇲: docks a floating tab at the end of the area it came from, or of its home area. */
  function dockBack(id) {
    const t = tabs.get(id);
    if (!t?.float) return;
    const area = t.float.from ?? homeOf(t.kind);
    moveTab(id, area, docked[area].ids.length);
  }

  // a floating window was moved or resized by the user: its fractions follow
  function floatPlaced(id) {
    if (compact()) return; // let go after narrowing: the window didn't move, its fractions stay
    const t = tabs.get(id);
    if (!t?.float) return;
    t.float.frac = deskFrac(t.float.win.rect) ?? t.float.frac;
    changed();
  }

  function floatResize(id, r, edges) {
    const t = tabs.get(id);
    if (!t?.float || compact()) return t?.float?.win.rect ?? r;
    // at the minimum size the opposite edge stays where it is
    if (edges.includes("w") && r.w < MIN_W) { r.x -= MIN_W - r.w; r.w = MIN_W; }
    if (edges.includes("n") && r.h < MIN_H) { r.y -= MIN_H - r.h; r.h = MIN_H; }
    const c = clampRect(r, deskSize());
    // clamped on the top or the left: the opposite edge stays where it was
    if (edges.includes("n") && c.y !== r.y) c.h = Math.max(MIN_H, r.y + r.h - c.y);
    return c;
  }

  // the window's title bar dragged: the strips and the folded areas' strips light up as dock targets
  function floatMoveStart(id) {
    if (drag) endDrag();
    if (compact() || !tabs.get(id)?.float) return;
    drag = { id, ghost: null, targets: lightTargets(), over: null };
    root.classList.add("dragging");
  }

  function floatMove(id, r, e) {
    const t = tabs.get(id);
    if (!t?.float || compact()) return t?.float?.win.rect ?? r;
    if (drag?.id === id) hover(e);
    return clampRect(r, deskSize());
  }

  // let go over a strip: it docks there; anywhere else it stays where it was moved to
  function floatMoveEnd(id, e) {
    const over = drag?.id === id && e ? targetAt(e) : null, area = over ? drag.targets.get(over) : null;
    if (drag?.id === id) endDrag();
    if (area) moveTab(id, area, insertionIndex(areas[area].midpoints(id), e.clientX));
    else floatPlaced(id);
  }

  // ---- dragging a tab, or a floating window's title bar ----

  let drag = null; // { id, ghost (a tab's drag) or null (a floating window's), targets: Map(element -> area), over }

  // lights the shown areas' strips and shows the folded areas' drop strips: the places to dock
  function lightTargets() {
    const targets = new Map(), occ = occupied();
    for (const a of AREAS) {
      if (!occ[a]) continue;
      areas[a].strip.classList.add("drop");
      targets.set(areas[a].strip, a);
    }
    for (const [a, r] of Object.entries(dropStrips(sizes, occ, deskSize()))) {
      const el = doc.createElement("div");
      el.className = "drop-strip";
      el.dataset.area = a;
      Object.assign(el.style, { left: r.x + "px", top: r.y + "px", width: r.w + "px", height: r.h + "px" });
      root.append(el);
      targets.set(el, a);
    }
    return targets;
  }

  function dragStart(id, e, tabEl) {
    if (drag) endDrag();
    const t = tabs.get(id);
    if (compact() || !t || t.float) return;
    const ghost = doc.createElement("div");
    ghost.className = "tab-ghost " + tabEl.className.split(" ").filter((c) => c.startsWith("cat-")).join(" ");
    ghost.textContent = t.title;
    const targets = lightTargets();
    root.append(ghost);
    root.classList.add("dragging");
    drag = { id, ghost, targets, over: null };
    doc.addEventListener("keydown", onDragKey, true);
  }

  // the drop target under the pointer: a shown area's strip or a folded area's drop strip
  function targetAt(e) {
    for (let el = doc.elementFromPoint?.(e.clientX, e.clientY); el; el = el.parentElement) {
      if (drag.targets.has(el)) return el;
    }
    return null;
  }

  // the target under the pointer lights up more
  function hover(e) {
    const over = targetAt(e);
    if (over === drag.over) return;
    drag.over?.classList.remove("over");
    over?.classList.add("over");
    drag.over = over;
  }

  // the pointer in the desktop's pixels, or null when it is outside the desktop
  function inDesktop(e) {
    const box = root.getBoundingClientRect(), d = deskSize();
    const x = e.clientX - box.left, y = e.clientY - box.top;
    return x >= 0 && y >= 0 && x < d.w && y < d.h ? { x, y } : null;
  }

  function dragMove(e) {
    if (!drag?.ghost) return;
    const box = root.getBoundingClientRect();
    Object.assign(drag.ghost.style, { left: e.clientX - box.left + 8 + "px", top: e.clientY - box.top + 8 + "px" });
    hover(e);
  }

  // a tab let go over a strip docks there; anywhere else on the desktop it floats, its title bar
  // under the pointer; outside the desktop the drag is cancelled
  function dragEnd(e) {
    if (!drag?.ghost) return;
    const { id } = drag, el = targetAt(e), area = el ? drag.targets.get(el) : null, at = inDesktop(e);
    endDrag();
    if (area) moveTab(id, area, insertionIndex(areas[area].midpoints(id), e.clientX));
    else if (at) floatTab(id, at);
  }

  function dragCancel() {
    if (drag?.ghost) endDrag();
  }

  function endDrag() {
    doc.removeEventListener("keydown", onDragKey, true);
    for (const el of drag.targets.keys()) {
      el.classList.remove("drop", "over");
      if (el.classList.contains("drop-strip")) el.remove();
    }
    drag.ghost?.remove();
    root.classList.remove("dragging");
    drag = null;
  }

  function onDragKey(e) {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopImmediatePropagation?.();
    e.stopPropagation?.();
    dragCancel();
  }

  // ---- the splitters ----

  function splitter(id) {
    const el = doc.createElement("div");
    el.className = "splitter " + (id === "bottom" ? "horizontal" : "vertical");
    el.dataset.id = id;
    el.title = "Drag to resize; double-click for the default size";
    el.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || compact()) return;
      e.preventDefault();
      try { el.setPointerCapture(e.pointerId); } catch { /* a stand-in pointer */ }
      const box = root.getBoundingClientRect(), s = lastRects?.splitters.find((x) => x.id === id);
      // the pointer stands for the splitter's centre line: keep where it was grabbed
      const dx = s ? s.x + s.w / 2 - (e.clientX - box.left) : 0, dy = s ? s.y + s.h / 2 - (e.clientY - box.top) : 0;
      el.classList.add("dragging");
      const mv = (ev) => {
        // no button held (the release was lost), or the page narrowed: the drag ends here
        if ((ev.buttons === 0 && ev.pointerType !== "touch") || compact()) { up(); return; }
        sizes = sizeFromDrag(id, { x: ev.clientX - box.left + dx, y: ev.clientY - box.top + dy }, deskSize(), occupied(), sizes);
        layout();
      };
      const up = () => {
        el.removeEventListener("pointermove", mv);
        el.removeEventListener("pointerup", up);
        el.removeEventListener("pointercancel", up);
        el.removeEventListener("lostpointercapture", up);
        el.classList.remove("dragging");
        if (endSplit === up) endSplit = null;
        changed();
      };
      endSplit?.();
      endSplit = up;
      el.addEventListener("pointermove", mv);
      el.addEventListener("pointerup", up);
      el.addEventListener("pointercancel", up);
      el.addEventListener("lostpointercapture", up);
    });
    el.addEventListener("dblclick", () => {
      sizes = clampSizes({ ...sizes, [id]: defaultLayout(mode).sizes[id] }, occupied(), deskSize());
      layout();
      changed();
    });
    return el;
  }

  // ---- the page around it ----

  // the desktop changes size with the page and with the menu bar above it, which wraps as its
  // contents change: the sizes are fractions, so the areas are placed again, and the floating
  // windows from their fractions (not from rects a smaller desktop clamped), clamped to the new size
  new view.ResizeObserver(() => {
    const d = deskSize();
    if (!d.w || !d.h) return;
    for (const id of floating) {
      const f = tabs.get(id).float;
      f.win.place(clampRect(fromFractions(f.frac, d), d));
    }
    layout();
  }).observe(root);
  // narrowing or widening: one strip and one panel, or the areas as they were
  narrow.addEventListener("change", () => {
    if (drag) endDrag();
    endSplit?.();
    if (compact()) compactSel = mainTabOrSelected();
    render();
  });
  // narrowing shows the tab the active area has selected, else the mode's main one
  const mainTabOrSelected = () => selectedId(active) ?? mainTab();

  view.addEventListener("pagehide", saveNow);
  // leaving the page closes its popups, once the layout (which says they were detached) is saved;
  // their bodies docking meanwhile is not the user's doing, so it isn't saved
  let leaving = false;
  view.addEventListener("pagehide", () => {
    leaving = true;
    for (const t of tabs.values()) t.popup?.close();
  });
  view.addEventListener("pageshow", () => { leaving = false; });

  // ---- layouts ----

  // what a tab reopens with: the panel's own state if it has one
  function stateOf(t) {
    try { return t.mounted?.state?.() ?? t.state; } catch { return t.state; }
  }

  /** The open tabs as a version 2 layout; the floating ones bottom first, their rects in fractions
   * of the desktop, with the area each docks back into. */
  function snapshot() {
    const item = (id) => {
      const t = tabs.get(id);
      return { kind: t.kind, state: stateOf(t), detached: t.detached || pending.has(id) };
    };
    const floater = (id) => {
      const f = tabs.get(id).float;
      return { ...item(id), rect: { ...f.frac }, ...(f.from ? { from: f.from } : {}) };
    };
    return {
      version: LAYOUT_VERSION, sizes: { ...sizes },
      areas: Object.fromEntries(AREAS.map((a) => [a, { tabs: docked[a].ids.map(item), selected: docked[a].selected }])),
      floating: floating.map(floater),
    };
  }

  // something changed: the mode's layout is saved a moment later, once for a burst of changes
  function changed() {
    if (!started || quiet || leaving || compact()) return;
    view.clearTimeout(saveTimer);
    saveTimer = view.setTimeout(saveNow, 300);
  }

  function saveNow() {
    view.clearTimeout(saveTimer);
    if (started && !quiet && !compact()) saveLayout(storage, mode, snapshot());
  }

  /** Arranges the tabs as a layout says. Open tabs are reused, each at most once (matchTabs), docked
   * or floating: the one of the same kind (for kinds opened more than once, the one with the same
   * state), then for an item with an empty state any tab of its kind still unclaimed; only what is
   * left is mounted. Open tabs the layout doesn't list stay, docked at the end of their areas or
   * floating; with `dockStray` the floating ones dock into their home areas instead. */
  function applyLayout(l, { dockStray = false } = {}) {
    const d = deskSize();
    const items = [
      ...AREAS.flatMap((a) => l.areas[a].tabs.map((t, i) => ({ ...t, area: a, index: i }))),
      ...l.floating.map((t) => ({ ...t, area: null, index: -1 })),
    ].filter((item) => panels[item.kind]);
    const open = [...tabs.values()];
    const found = matchTabs(open, items, (k) => panels[k]?.multi, stateOf);
    const claimed = new Set(found.filter(Boolean));
    const next = Object.fromEntries(AREAS.map((a) => [a, { ids: [], selected: 0 }]));
    const strays = floating.filter((id) => !claimed.has(tabs.get(id)));
    const nextFloating = [];
    // the floating ones are put back in the layout's order, and the strays on top
    floating = [];
    items.forEach((item, i) => {
      let t = found[i];
      if (t) {
        if (item.detached && !t.detached) pending.add(t.id);
        else if (!item.detached) pending.delete(t.id);
      } else {
        t = mount(item.kind, item.state ?? {}, item.area ?? homeOf(item.kind));
        docked[t.area].ids = docked[t.area].ids.filter((x) => x !== t.id); // listed below
        if (item.detached) pending.add(t.id);
      }
      if (t.float) { t.float.win.el.remove(); t.float = null; }
      if (item.area) {
        t.area = item.area;
        const n = next[item.area];
        if (item.index === l.areas[item.area]?.selected) n.selected = n.ids.length;
        n.ids.push(t.id);
      } else {
        toFloat(t, fromFractions(item.rect, d), item.from, { ...item.rect });
        nextFloating.push(t.id);
      }
    });
    // the docked tabs the layout doesn't list stay where they are, after its tabs
    for (const a of AREAS) for (const id of docked[a].ids) if (!claimed.has(tabs.get(id))) next[a].ids.push(id);
    for (const id of strays) {
      if (!dockStray) { nextFloating.push(id); continue; }
      const t = tabs.get(id);
      t.float.win.el.remove();
      t.float = null;
      t.area = homeOf(t.kind);
      next[t.area].ids.push(id);
    }
    floating = nextFloating;
    for (const a of AREAS) docked[a] = next[a];
    sizes = { ...l.sizes };
    if (!docked[active].ids.length) active = AREAS.find((a) => docked[a].ids.length) ?? "left";
    compactSel = mainTab();
    render();
  }

  /** Opens the mode's stored layout (or its default). */
  function start(m = "edit") {
    mode = m;
    quiet = true;
    try { applyLayout(loadLayout(storage, m)); } finally { quiet = false; }
    started = true;
    tellPending();
  }

  // the tabs a layout says were detached are dashed: say how to detach them again
  function tellPending() {
    const n = pending.size;
    if (n) toast(`${n} panel${n === 1 ? " was" : "s were"} in a browser window of ${n === 1 ? "its" : "their"} own: click ${n === 1 ? "its tab" : "their tabs"} (dashed ⧉) to detach ${n === 1 ? "it" : "them"} again`);
  }

  /** Saves this mode's layout, closes the tabs that don't belong to the next (or have a place of their
   * own in each mode: `perMode`), and arranges the
   * next's: the tabs both have (the editor, the output, tools) stay open and move. */
  function setMode(next) {
    if (next === mode) return;
    saveNow();
    quiet = true;
    try {
      mode = next;
      for (const t of [...tabs.values()]) if (!panels[t.kind].modes.includes(next) || panels[t.kind].perMode) close(t.id);
      applyLayout(loadLayout(storage, next));
    } finally {
      quiet = false;
    }
    tellPending();
  }

  /** The mode's default layout: its tabs go back to their areas, missing ones open, and the others
   * (tools, a second Memory...) stay where they are; floating ones dock into their home areas. */
  function reset() {
    quiet = true;
    try { applyLayout(defaultLayout(mode), { dockStray: true }); } finally { quiet = false; }
    saveNow();
  }

  const find = (kind) => [...tabs.values()].filter((t) => t.kind === kind).map((t) => t.id);

  render();

  return {
    open, close, focus, detach, start, setMode, reset, saveNow,
    /** The browser windows of the detached tabs. */
    popups: () => [...tabs.values()].map((t) => t.popup).filter(Boolean),
    get mode() { return mode; },
    find,
    api: (kind) => [...tabs.values()].find((t) => t.kind === kind)?.mounted,
    /** What a test looks at: each area's tab kinds and selected index, the sizes, the active area,
     * the floating tabs' kinds (bottom first) and the tab shown while compact. */
    dump: () => ({
      areas: Object.fromEntries(AREAS.map((a) => [a, { kinds: docked[a].ids.map((id) => tabs.get(id).kind), selected: docked[a].selected }])),
      sizes: { ...sizes }, active, floating: floating.map((id) => tabs.get(id).kind),
      compact: compactSel !== null ? tabs.get(compactSel)?.kind ?? null : null,
    }),
    /** A floating tab's window ({ el, bar, body, rect }), or null. */
    float: (id) => tabs.get(id)?.float?.win ?? null,
    /** A tab's body element (whether it is shown: its hidden attribute). */
    body: (id) => tabs.get(id)?.body ?? null,
    /** The area element of an area, or the compact strip's ("compact"). */
    area: (name) => (name === "compact" ? strip : areas[name]),
    /** A splitter's element. */
    splitter: (id) => splitters[id],
  };
}
