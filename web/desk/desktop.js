// The playground's desktop: its windows, how they stack, and the taskbar. A window shows one panel
// (web/panels/): open(kind, state) builds a window, mounts the panel into its body and lists it in
// the taskbar. Each window gets a ResizeObserver from the document its body is in, which tells the
// panel (at most once a frame) that its body changed size. A window can be detached into a browser
// window of its own (detach.js): its body moves there, and comes back when that window closes.

import { clampRect, snapMove, snapResize, raise, toFractions, fromFractions, tile } from "./geometry.js";
import { createWindow } from "./window.js";
import { defaultLayout, loadLayout, saveLayout, matchWindows } from "./layouts.js";
import { detachBody } from "./detach.js";

let nextId = 1;

/** `root`: the desktop element; `taskbar`: the taskbar's element; `panels`: kind → panel module;
 * `context({ id, kind, state, signal, setTitle, close })` → the ctx a panel is mounted with;
 * `storage`: localStorage or a stand-in; `toast(text)`: a short message to the user; `keys`:
 * { down(e), up(e), blur() }, the page's shortcuts, for the keys pressed in a detached window. */
export function createDesktop({ root, taskbar, panels, context, storage, toast = () => {}, keys = { down() {}, up() {} } }) {
  const doc = root.ownerDocument;
  const wins = new Map(); // id -> { id, kind, frame, mounted, ac, state, rolled, minimized, detached, popup, observer }
  let order = []; // ids, bottom first
  let mode = "edit";
  const view = doc.defaultView;
  // below 800 px of width: one window at a time, filling the desktop, switched from the taskbar
  const narrow = view.matchMedia("(max-width: 799.98px)");
  const compact = () => narrow.matches;
  let lastDesk = null; // the desktop's size the windows' rects were last made for
  let quiet = false; // while a layout is being applied: what changes is not the user's
  let started = false; // until start(), nothing is saved: a reload while the page loads keeps the layout
  let front = null; // on a small screen, the mode's main window, shown over the last raised until the user picks one
  let saveTimer = 0;

  // while compact the desktop is narrow, but the windows keep living at the wide size they were
  // made for: the last one (lastDesk), or a wide guess if the page started narrow
  const deskSize = () => {
    if (compact() && !lastDesk) lastDesk = { w: Math.max(root.clientWidth, 800), h: root.clientHeight || 1 };
    return compact() ? lastDesk : { w: root.clientWidth || 1, h: root.clientHeight || 1 };
  };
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

  const pending = new Set(); // windows that were detached before a reload: their taskbar entry detaches them again

  // the desktop changes size with the page and with the menu bar above it, which wraps as its
  // contents change: a window that was inside the desktop is kept inside, smaller if it no longer
  // fits, and one the user left hanging off an edge keeps at least its title bar on it
  // (not while compact: the windows keep their places under the CSS that fills the desktop, and
  // lastDesk stays the last wide size, so widening again rescales from it and distorts nothing)
  function desktopResized() {
    if (compact()) return;
    if (!root.clientWidth || !root.clientHeight) return; // hidden: nothing to measure, keep what we had
    const d = deskSize(), was = lastDesk ?? d;
    lastDesk = d;
    if (d.w === was.w && d.h === was.h) return;
    for (const w of wins.values()) w.frame.place(clampRect(fromFractions(toFractions(w.frame.rect, was), d), d));
    changed();
  }
  new view.ResizeObserver(() => desktopResized()).observe(root);
  // narrowing or widening: one window shows or all do again, at the rects they kept
  narrow.addEventListener("change", () => {
    if (!compact()) front = null;
    redraw();
    desktopResized();
  });
  view.addEventListener("pagehide", saveNow);
  // leaving the page closes its popups, once the layout (which says they were detached) is saved;
  // their windows docking meanwhile is not the user's doing, so it isn't saved
  let leaving = false;
  view.addEventListener("pagehide", () => {
    leaving = true;
    for (const w of wins.values()) w.popup?.close();
  });
  view.addEventListener("pageshow", () => { leaving = false; });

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
    front = null;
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
        if (compact()) return w.frame.rect;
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
        id, kind, state, signal: w.ac.signal,
        setTitle: (t) => {
          if (w.frame.title === t) return;
          w.frame.setTitle(t);
          if (w.popup) w.popup.document.title = t;
          renderTaskbar(topId());
        },
        close: () => close(id),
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
    pending.delete(id);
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
    front = null;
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
    front = null;
    order = raise(order, id);
    redraw();
    if (w.detached) w.popup?.focus();
    changed();
  }

  function roll(id) {
    const w = wins.get(id);
    if (!w || compact()) return;
    w.rolled = !w.rolled;
    w.frame.setRolled(w.rolled);
    changed();
  }

  /** Moves the window into its own browser window; it comes back when that window is closed. */
  function detach(id) {
    const w = wins.get(id);
    if (!w || w.detached || compact()) return;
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

  const topId = () => {
    if (compact() && front !== null && wins.has(front) && shown(wins.get(front))) return front;
    return [...order].reverse().find((id) => shown(wins.get(id)));
  };

  // hidden, stacked and highlighted as the order and the windows' states say; the taskbar with them
  function redraw() {
    root.classList.toggle("compact", compact());
    const top = topId();
    order.forEach((id, i) => {
      const w = wins.get(id);
      w.frame.setZ(i + 1);
      w.frame.setHidden(!shown(w) || (compact() && id !== top));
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
      if (pending.has(w.id)) {
        b.textContent = "⧉ " + w.frame.title;
        b.title = "It was in its own browser window: click to put it back there";
        b.classList.add("pending");
        b.onclick = () => (compact() ? toast("Detach is unavailable on small screens") : detach(w.id));
      }
      return b;
    });
    taskbar.replaceChildren(...buttons);
  }

  // what a window reopens with: the panel's own state if it has one
  function stateOf(w) {
    try { return w.mounted?.state?.() ?? w.state; } catch { return w.state; }
  }

  /** The open windows as a layout, bottom first. */
  function snapshot() {
    const d = deskSize();
    return order.map((id) => wins.get(id)).map((w) => ({
      kind: w.kind, state: stateOf(w), rect: toFractions(w.frame.rect, d),
      rolled: w.rolled, minimized: w.minimized, detached: w.detached || pending.has(w.id),
    }));
  }

  // a window changed: the mode's layout is saved a moment later, once for a burst of changes
  function changed() {
    if (!started || quiet || leaving || compact()) return;
    view.clearTimeout(saveTimer);
    saveTimer = view.setTimeout(saveNow, 300);
  }

  function saveNow() {
    view.clearTimeout(saveTimer);
    if (started && !quiet && !compact()) saveLayout(storage, mode, snapshot());
  }

  /** Opens the windows of a layout (rects in fractions). Windows already open are reused, each at
   * most once: the one of the same kind (for kinds opened more than once, the one with the same
   * state), which moves, then for an item with an empty state any window of its kind still
   * unclaimed; only what is left is opened. On a small screen the mode's main window shows: the
   * editor when editing, the registers when debugging. */
  function applyLayout(list) {
    const d = deskSize();
    if (!compact()) lastDesk = d;
    const found = matchWindows([...wins.values()], list, (k) => panels[k]?.multi, stateOf);
    list.forEach((item, i) => {
      if (!panels[item.kind]) return;
      const rect = fromFractions(item.rect, d), had = found[i];
      if (had) {
        had.frame.place(clampRect(rect, d));
        had.rolled = item.rolled;
        had.frame.setRolled(item.rolled);
        had.minimized = item.minimized;
        // a window detached now stays so; a docked one is waiting to be detached if the layout says so
        if (item.detached && !had.detached) pending.add(had.id);
        else if (!item.detached) pending.delete(had.id);
        order = raise(order, had.id);
      } else {
        const id = open(item.kind, item.state, { rect, rolled: item.rolled, minimized: item.minimized });
        if (item.detached && id) pending.add(id);
      }
    });
    front = compact() ? find(mode === "edit" ? "editor" : "registers").pop() ?? null : null;
    redraw();
  }

  /** Opens the mode's stored layout (or its default). */
  function start(m = "edit") {
    mode = m;
    quiet = true;
    try { applyLayout(loadLayout(storage, m)); } finally { quiet = false; }
    if (!compact()) lastDesk = deskSize();
    started = true;
    tellPending();
  }

  // the windows a layout says were detached wait in the taskbar: say how to detach them again
  function tellPending() {
    const n = pending.size;
    if (n) toast(`${n} window${n === 1 ? " was" : "s were"} in a browser window of ${n === 1 ? "its" : "their"} own: click ⧉ in the taskbar to detach ${n === 1 ? "it" : "them"} again`);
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
    tellPending();
  }

  /** The mode's default layout: its windows go back to their places, missing ones open, and the
   * others (tools, a second memory window...) stay where they are. */
  function reset() {
    quiet = true;
    try { applyLayout(defaultLayout(mode)); } finally { quiet = false; }
    saveNow();
  }

  /** The windows that are shown, rolled down, in a grid over the whole desktop. */
  function tileAll() {
    if (compact()) return; // one window fills the desktop: nothing to tile
    const d = deskSize(), ids = order.filter((id) => shown(wins.get(id))), rects = tile(ids.length, d);
    ids.forEach((id, i) => {
      const w = wins.get(id);
      w.rolled = false;
      w.frame.setRolled(false);
      w.frame.place(clampRect(rects[i], d));
    });
    changed();
  }

  const find = (kind) => [...wins.values()].filter((w) => w.kind === kind).map((w) => w.id);

  return {
    open, close, focus, minimize, restore, roll, detach, start, setMode, reset, tile: tileAll, saveNow,
    /** The browser windows of the detached windows. */
    popups: () => [...wins.values()].map((w) => w.popup).filter(Boolean),
    get mode() { return mode; },
    find,
    /** Each window's rect by kind, and whether a window is hidden: what a test looks at. */
    rects: () => Object.fromEntries([...wins.values()].map((w) => [w.kind, { ...w.frame.rect }])),
    hidden: (id) => wins.get(id).frame.el.hidden,
    api: (kind) => [...wins.values()].find((w) => w.kind === kind)?.mounted,
  };
}
