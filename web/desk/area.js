// One docked area of the playground's desktop (web/desk/desktop.js): a strip of tabs over a body
// that holds its panels' bodies. It knows nothing of the other areas: it draws the tabs it is
// given, and reports clicks, double-clicks, the tab buttons and the start of a tab drag through
// callbacks.

import { categoryOf } from "./docks.js";

/** How far, in pixels, a tab is dragged before it is picked up. */
export const DRAG_START = 6;
/** Two clicks on the same tab within this many milliseconds are a double-click. */
export const DOUBLE_CLICK = 400;

/**
 * An area in `doc`, named `name` ("left", "center", "right", "bottom", or "compact" for the small
 * screen's single strip). `cb`: { activate(), select(id), float(id), close(id), detach(id),
 * dragStart(id, e, tabEl), dragMove(e), dragEnd(e), dragCancel() }.
 */
export function createArea(doc, name, cb) {
  const el = doc.createElement("section");
  el.className = "area";
  el.dataset.area = name;
  const strip = doc.createElement("div");
  strip.className = "tabs";
  const host = doc.createElement("div");
  host.className = "area-body";
  const note = doc.createElement("div");
  note.className = "area-note";
  note.hidden = true;
  host.append(note);
  el.append(strip, host);
  // any pointer in the area makes it the active one
  el.addEventListener("pointerdown", () => cb.activate(), true);

  let tabEls = []; // [{ id, el }], in the strip's order
  let draggable = true;
  // the last click on a tab: a second one on the same tab soon after floats it. Every redraw
  // replaces the tab elements (the first click redraws the strip), so this is kept by tab id
  let lastClick = null; // { id, at, x, y, pending }

  const timeOf = (e) => (typeof e.timeStamp === "number" ? e.timeStamp : Date.now());
  /** Whether a click is the second of a double-click on the tab: the browser counts it as one (at
   *  the system's double-click speed), or it comes soon enough. */
  const second = (e, id) => lastClick?.id === id && (e.detail >= 2 || timeOf(e) - lastClick.at < DOUBLE_CLICK);

  function tabElement(t) {
    const tab = doc.createElement("div");
    tab.className = `tab cat-${categoryOf(t.kind)}`;
    tab.classList.toggle("on", !!t.selected);
    tab.classList.toggle("detached", !!t.detached);
    tab.classList.toggle("pending", !!t.pending);
    tab.dataset.kind = t.kind;
    tab.dataset.id = String(t.id);
    tab.title = t.detached ? `${t.title}: in a browser window of its own, click to bring it forward`
      : t.pending ? `${t.title}: it was in its own browser window, click to put it back there` : t.title;
    const title = doc.createElement("span");
    title.className = "tab-title";
    title.textContent = (t.detached || t.pending ? "⧉ " : "") + t.title;
    tab.append(title);
    if (t.selected) {
      if (draggable) tab.append(button(t.id, "tab-float", "⇱", "Float it over the desktop (or double-click the tab)", () => cb.float(t.id)));
      if (!t.detached) {
        const detach = button(t.id, "tab-detach", "⧉", "Detach into its own browser window", () => cb.detach(t.id));
        tab.append(detach);
      }
      if (t.closable) tab.append(button(t.id, "tab-close", "×", "Close", () => cb.close(t.id)));
    }
    tab.addEventListener("click", (e) => {
      if (suppressClick) { suppressClick = false; return; }
      if (e.button !== 0 && e.button !== undefined) return;
      // a click on a dashed tab detaches it: it isn't the first half of a double-click
      if (second(e, t.id) && !lastClick.pending) {
        lastClick = null;
        cb.float(t.id);
        return;
      }
      lastClick = { id: t.id, at: timeOf(e), x: e.clientX, y: e.clientY, pending: !!t.pending };
      cb.select(t.id);
    });
    // a middle-click closes a tab that can be closed (and doesn't start the browser's autoscroll)
    tab.addEventListener("auxclick", (e) => { if (e.button === 1 && t.closable) { e.preventDefault(); cb.close(t.id); } });
    tab.addEventListener("mousedown", (e) => { if (e.button === 1) e.preventDefault(); });
    tab.addEventListener("pointerdown", (e) => {
      if (e.button === 1) { e.preventDefault(); return; }
      if (e.button === 0 && draggable) track(e, t.id, tab);
    });
    return tab;
  }

  function button(id, cls, text, title, fn) {
    const b = doc.createElement("button");
    b.className = "tab-btn " + cls;
    b.textContent = text;
    b.title = title;
    b.addEventListener("pointerdown", (e) => e.stopPropagation());
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      // selecting a tab shows its buttons and takes the old one's away, which can put a button under
      // a pointer that hasn't moved: that click is the tab's double-click. Any other click on a
      // button is its own, and doesn't make a double-click with one on the tab
      const first = second(e, id) && Math.hypot(e.clientX - lastClick.x, e.clientY - lastClick.y) <= DRAG_START ? lastClick : null;
      lastClick = null;
      if (!first) fn();
      else if (!first.pending) cb.float(id);
    });
    return b;
  }

  // a pointer down on a tab: past DRAG_START pixels it picks the tab up, and the desktop takes the
  // drag from there. The pointer is captured, so the drag goes on outside the strip, and the drag
  // is followed on the document: a redraw that replaces the tab mid-drag doesn't lose its end.
  let suppressClick = false;
  function track(e, id, tab) {
    if (e.target?.closest?.("button")) return;
    suppressClick = false;
    const x0 = e.clientX, y0 = e.clientY, pointer = e.pointerId;
    let dragging = false;
    try { tab.setPointerCapture(pointer); } catch { /* a stand-in pointer */ }
    const mine = (ev) => ev.pointerId === undefined || pointer === undefined || ev.pointerId === pointer;
    const move = (ev) => {
      if (!mine(ev)) return;
      // no button held: the release was lost (focus lost, a context menu, an alert): it ends here
      if (ev.buttons === 0 && ev.pointerType !== "touch") { end(null); return; }
      if (!dragging) {
        if (Math.hypot(ev.clientX - x0, ev.clientY - y0) <= DRAG_START) return;
        dragging = true;
        suppressClick = true;
        cb.dragStart(id, ev, tab);
      }
      cb.dragMove(ev);
    };
    const end = (ev) => {
      doc.removeEventListener("pointermove", move);
      doc.removeEventListener("pointerup", up);
      doc.removeEventListener("pointercancel", cancel);
      if (!dragging) return;
      if (ev) cb.dragEnd(ev);
      else cb.dragCancel();
    };
    const up = (ev) => { if (mine(ev)) end(ev); };
    const cancel = (ev) => { if (mine(ev)) end(null); };
    doc.addEventListener("pointermove", move);
    doc.addEventListener("pointerup", up);
    doc.addEventListener("pointercancel", cancel);
  }

  return {
    el, strip, host, name,
    /** Draws the tabs: [{ id, kind, title, closable, selected, detached, pending }]. */
    render(tabs, opts = {}) {
      draggable = opts.draggable !== false;
      tabEls = tabs.map((t) => ({ id: t.id, el: tabElement(t) }));
      strip.replaceChildren(...tabEls.map((t) => t.el));
    },
    /** The tab element of a tab, or null. */
    tabEl: (id) => tabEls.find((t) => t.id === id)?.el ?? null,
    /** The centres of the tabs other than `except`, left to right, in client pixels. */
    midpoints(except) {
      return tabEls.filter((t) => t.id !== except).map((t) => {
        const r = t.el.getBoundingClientRect();
        return r.left + r.width / 2;
      });
    },
    /** Places the area (a rect in the desktop's pixels), or folds it away (null). */
    place(r) {
      el.hidden = !r;
      if (r) Object.assign(el.style, { left: r.x + "px", top: r.y + "px", width: r.w + "px", height: r.h + "px" });
    },
    setActive(on) { el.classList.toggle("active", on); },
    /** A line shown in the body instead of a panel (the selected tab is detached), or none. */
    setNote(text) {
      note.hidden = !text;
      note.textContent = text ?? "";
    },
  };
}
