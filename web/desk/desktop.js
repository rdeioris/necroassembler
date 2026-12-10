// The playground's desktop: four docked areas of tabs (left, center, right, bottom; web/desk/
// docks.js says where they go), with splitters between them. Every open panel (web/panels/) is a
// tab: open(kind, state) mounts the panel into a body of its own (.tab-body) in an area, where only
// the selected tab's body shows. A tab is dragged to another strip, or to a folded area's strip,
// and an area with no tabs folds away. Each body gets a ResizeObserver from the document it is in,
// which tells the panel (at most once a frame) that its body changed size. A tab can be detached
// into a browser window of its own (detach.js): its body moves there, the tab stays, and the body
// comes back when that window closes. On a small screen every tab sits in one strip, and one panel
// fills the desktop.

import {
  AREAS, areaRects, clampSizes, sizeFromDrag, dropStrips, insertionIndex, defaultLayout, loadLayout,
  saveLayout, matchTabs, compactOrder, openArea, homeOf, insertAt, removeAt, move, selectAfterRemove,
  LAYOUT_VERSION,
} from "./docks.js";
import { createArea } from "./area.js";
import { detachBody } from "./detach.js";

let nextId = 1;

/** `root`: the desktop element; `panels`: kind → panel module;
 * `context({ id, kind, state, signal, setTitle, close })` → the ctx a panel is mounted with;
 * `storage`: localStorage or a stand-in; `toast(text)`: a short message to the user; `keys`:
 * { down(e), up(e), blur() }, the page's shortcuts, for the keys pressed in a detached window. */
export function createDesktop({ root, panels, context, storage, toast = () => {}, keys = { down() {}, up() {} } }) {
  const doc = root.ownerDocument, view = doc.defaultView;
  // id -> { id, kind, title, area, body, mounted, ac, state, detached, popup, observer, poke }
  const tabs = new Map();
  // each area's tab ids, in the strip's order, and its selected index
  const docked = Object.fromEntries(AREAS.map((a) => [a, { ids: [], selected: 0 }]));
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
  const pending = new Set(); // tabs that were detached before a reload: a click detaches them again

  const areaCallbacks = (name) => ({
    activate: () => activate(name),
    select: (id) => clickTab(id),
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
  const isShown = (t) => (compact() ? t.id === compactSel : selectedId(t.area) === t.id);
  let lastRects = null;

  // ---- drawing ----

  /** Places the areas and the splitters for the desktop's size (no tab is redrawn). */
  function layout() {
    root.classList.toggle("compact", compact());
    const d = deskSize(), r = areaRects(sizes, occupied(), d);
    lastRects = r;
    for (const a of AREAS) {
      // while compact, the area holding the shown tab fills the desktop under the strip (CSS)
      if (compact()) areas[a].el.hidden = !(compactSel !== null && tabs.get(compactSel)?.area === a);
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
      const shownHere = compact() ? (compactSel !== null && tabs.get(compactSel)?.area === a ? tabs.get(compactSel) : null) : st;
      areas[a].setNote(shownHere?.detached ? "⧉ In its own browser window: click its tab to bring it forward" : null);
    }
    if (compact()) strip.render(compactIds().map((id) => info(tabs.get(id), id === compactSel)), { draggable: false });
    for (const t of tabs.values()) {
      const show = isShown(t);
      if (!t.detached) {
        const was = !t.body.hidden;
        t.body.hidden = !show;
        if (show && !was) t.poke(); // shown again: its size may have changed while hidden
      }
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

  /** Mounts a panel as a new tab in `area` at `index` (the end by default); not selected. */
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

  /** Selects a tab in its area and makes the area active. While compact it is only shown: the
   * areas' selections are kept for widening, unless `always`. */
  function select(id, always = false) {
    const t = tabs.get(id);
    if (!t) return;
    if (compact()) compactSel = id;
    if (compact() && !always) return;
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

  /** Takes a tab out of its area's list; the area's selection moves to a neighbour. */
  function unlist(t) {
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

  /** Selects the tab and activates its area; a detached one's browser window comes forward. */
  function focus(id) {
    const t = tabs.get(id);
    if (!t) return;
    const before = compact() ? compactSel : selectedId(t.area);
    select(id);
    render();
    reveal(id);
    if (t.detached) t.popup?.focus();
    if (before !== id) changed();
  }

  // a tab selected from outside (a stop, the Windows menu) scrolls into view in its strip
  function reveal(id) {
    const t = tabs.get(id);
    if (!t) return;
    const el = compact() ? strip.tabEl(id) : areas[t.area].tabEl(id);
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

  /** Moves a tab to `area` at `index` (in the list without it), selected there. */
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
      if (!t.detached) areas[area].host.append(t.body);
    }
    select(id);
    render();
    changed();
  }

  // the tabs as the compact strip lists them: left's, center's, right's, bottom's
  const compactIds = () => AREAS.flatMap((a) => docked[a].ids);
  // the mode's main tab, shown first on a small screen: the editor when editing, the CPU when debugging
  const mainTab = () => find(mode === "edit" ? "editor" : "registers")[0] ?? compactIds()[0] ?? null;

  // ---- detaching ----

  /** Moves the tab's body into its own browser window; it comes back when that window is closed. */
  function detach(id) {
    const t = tabs.get(id);
    if (!t || t.detached || compact()) return;
    const r = lastRects?.[t.area] ?? { w: 640, h: 480 };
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

  /** Takes a detached tab's body back into its area. */
  function dock(id) {
    const t = tabs.get(id);
    if (!t || !t.detached) return;
    t.detached = false;
    t.popup = null;
    areas[t.area].host.append(doc.adoptNode(t.body));
    t.body.hidden = true; // render shows it if it is selected, and tells the panel
    observe(t);
    render();
    changed();
  }

  // ---- dragging a tab ----

  let drag = null; // { id, ghost, targets: Map(element -> area), over }

  function dragStart(id, e, tabEl) {
    if (drag) endDrag();
    if (compact() || !tabs.has(id)) return;
    const ghost = doc.createElement("div");
    ghost.className = "tab-ghost " + tabEl.className.split(" ").filter((c) => c.startsWith("cat-")).join(" ");
    ghost.textContent = tabs.get(id).title;
    const targets = new Map();
    const occ = occupied();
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

  function dragMove(e) {
    if (!drag) return;
    const box = root.getBoundingClientRect();
    Object.assign(drag.ghost.style, { left: e.clientX - box.left + 8 + "px", top: e.clientY - box.top + 8 + "px" });
    const over = targetAt(e);
    if (over === drag.over) return;
    drag.over?.classList.remove("over");
    over?.classList.add("over");
    drag.over = over;
  }

  function dragEnd(e) {
    if (!drag) return;
    const { id } = drag, el = targetAt(e), area = el ? drag.targets.get(el) : null;
    endDrag();
    // a drop anywhere but a strip cancels (it will float the tab)
    if (area) moveTab(id, area, insertionIndex(areas[area].midpoints(id), e.clientX));
  }

  function dragCancel() {
    if (drag) endDrag();
  }

  function endDrag() {
    doc.removeEventListener("keydown", onDragKey, true);
    for (const el of drag.targets.keys()) {
      el.classList.remove("drop", "over");
      if (el.classList.contains("drop-strip")) el.remove();
    }
    drag.ghost.remove();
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
        sizes = sizeFromDrag(id, { x: ev.clientX - box.left + dx, y: ev.clientY - box.top + dy }, deskSize(), occupied(), sizes);
        layout();
      };
      const up = () => {
        el.removeEventListener("pointermove", mv);
        el.removeEventListener("pointerup", up);
        el.removeEventListener("pointercancel", up);
        el.classList.remove("dragging");
        changed();
      };
      el.addEventListener("pointermove", mv);
      el.addEventListener("pointerup", up);
      el.addEventListener("pointercancel", up);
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
  // contents change: the sizes are fractions, so the areas are placed again
  new view.ResizeObserver(() => { if (root.clientWidth && root.clientHeight) layout(); }).observe(root);
  // narrowing or widening: one strip and one panel, or the areas as they were
  narrow.addEventListener("change", () => {
    if (drag) endDrag();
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

  /** The open tabs as a version 2 layout. */
  function snapshot() {
    const item = (id) => {
      const t = tabs.get(id);
      return { kind: t.kind, state: stateOf(t), detached: t.detached || pending.has(id) };
    };
    return {
      version: LAYOUT_VERSION, sizes: { ...sizes },
      areas: Object.fromEntries(AREAS.map((a) => [a, { tabs: docked[a].ids.map(item), selected: docked[a].selected }])),
      floating: [],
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

  /** Arranges the tabs as a layout says. Open tabs are reused, each at most once (matchTabs): the
   * one of the same kind (for kinds opened more than once, the one with the same state), then for
   * an item with an empty state any tab of its kind still unclaimed; only what is left is mounted.
   * Open tabs the layout doesn't list stay, at the end of their areas. Floating items dock into
   * their home areas. */
  function applyLayout(l) {
    const items = [
      ...AREAS.flatMap((a) => l.areas[a].tabs.map((t, i) => ({ ...t, area: a, index: i }))),
      ...l.floating.map((t) => ({ ...t, area: homeOf(t.kind), index: -1 })),
    ].filter((item) => panels[item.kind]);
    const open = [...tabs.values()];
    const found = matchTabs(open, items, (k) => panels[k]?.multi, stateOf);
    const claimed = new Set(found.filter(Boolean));
    const next = Object.fromEntries(AREAS.map((a) => [a, { ids: [], selected: 0 }]));
    items.forEach((item, i) => {
      let t = found[i];
      if (t) {
        if (t.area !== item.area && !t.detached) areas[item.area].host.append(t.body);
        t.area = item.area;
        if (item.detached && !t.detached) pending.add(t.id);
        else if (!item.detached) pending.delete(t.id);
      } else {
        t = mount(item.kind, item.state ?? {}, item.area);
        docked[item.area].ids = docked[item.area].ids.filter((x) => x !== t.id); // listed below
        if (item.detached) pending.add(t.id);
      }
      const n = next[item.area];
      if (item.index === l.areas[item.area]?.selected) n.selected = n.ids.length;
      n.ids.push(t.id);
    });
    // the tabs the layout doesn't list stay where they are, after its tabs
    for (const a of AREAS) for (const id of docked[a].ids) if (!claimed.has(tabs.get(id))) next[a].ids.push(id);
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

  /** Saves this mode's layout, closes the tabs that don't belong to the next, and arranges the
   * next's: the tabs both have (the editor, the output, tools) stay open and move. */
  function setMode(next) {
    if (next === mode) return;
    saveNow();
    quiet = true;
    try {
      mode = next;
      for (const t of [...tabs.values()]) if (!panels[t.kind].modes.includes(next)) close(t.id);
      applyLayout(loadLayout(storage, next));
    } finally {
      quiet = false;
    }
    tellPending();
  }

  /** The mode's default layout: its tabs go back to their areas, missing ones open, and the others
   * (tools, a second Memory...) stay where they are. */
  function reset() {
    quiet = true;
    try { applyLayout(defaultLayout(mode)); } finally { quiet = false; }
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
     * and the tab shown while compact. */
    dump: () => ({
      areas: Object.fromEntries(AREAS.map((a) => [a, { kinds: docked[a].ids.map((id) => tabs.get(id).kind), selected: docked[a].selected }])),
      sizes: { ...sizes }, active, compact: compactSel !== null ? tabs.get(compactSel)?.kind ?? null : null,
    }),
    /** A tab's body element (whether it is shown: its hidden attribute). */
    body: (id) => tabs.get(id)?.body ?? null,
    /** The area element of an area, or the compact strip's ("compact"). */
    area: (name) => (name === "compact" ? strip : areas[name]),
    /** A splitter's element. */
    splitter: (id) => splitters[id],
  };
}
