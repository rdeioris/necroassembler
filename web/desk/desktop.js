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

  // the desktop changes size with the page and with the menu bar above it, which wraps as its
  // contents change: a window that was inside the desktop is kept inside, smaller if it no longer
  // fits, and one the user left hanging off an edge keeps at least its title bar on it
  let lastDesk = null;
  function desktopResized() {
    const d = deskSize(), was = lastDesk ?? d;
    lastDesk = d;
    for (const w of wins.values()) {
      const r = w.frame.rect;
      const inside = r.x >= 0 && r.y >= 0 && r.x + r.w <= was.w && r.y + r.h <= was.h;
      if (!inside) { w.frame.place(clampRect(r, d)); continue; }
      const nw = Math.min(r.w, d.w), nh = Math.min(r.h, d.h);
      w.frame.place(clampRect({ x: Math.min(r.x, d.w - nw), y: Math.min(r.y, d.h - nh), w: nw, h: nh }, d));
    }
  }
  const deskView = doc.defaultView;
  new deskView.ResizeObserver(() => desktopResized()).observe(root);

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
    lastDesk = d;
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
