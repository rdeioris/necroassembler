// A floating tab of the playground's desktop (web/desk/desktop.js): a window above the docked areas,
// with a title bar in its category's colour (⇲ dock, ⧉ detach, × close), a body the tab's body is
// moved into, and edges and corners to resize it by. It knows nothing of the areas or of the other
// floating windows: desktop.js clamps, stacks and docks it through the callbacks.

import { categoryOf } from "./docks.js";

const EDGES = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];
/** How far, in pixels, the title bar is dragged before the window moves (a click doesn't). */
const MOVE_START = 2;

/**
 * A floating window in `doc` for a tab of `kind`. `cb`: { closable, focus(), dock(), detach(),
 * close(), reveal() (the placeholder of a detached tab was clicked), moveStart(e), move(rect, e) →
 * the rect to use, moveEnd(e or null), resize(rect, edges) → the rect to use, resizeEnd() }.
 */
export function createFloat(doc, kind, cb) {
  const make = (tag, cls) => {
    const e = doc.createElement(tag);
    e.className = cls;
    return e;
  };
  const el = make("section", `float cat-${categoryOf(kind)}`);
  el.dataset.kind = kind;
  const bar = make("header", "float-title");
  const name = make("span", "float-name");
  const button = (cls, text, title, fn) => {
    const b = make("button", "float-btn " + cls);
    b.textContent = text;
    b.title = title;
    b.addEventListener("pointerdown", (e) => e.stopPropagation());
    b.addEventListener("click", (e) => { e.stopPropagation(); fn(); });
    return b;
  };
  const dockB = button("float-dock", "⇲", "Dock it back into the area it came from", () => cb.dock());
  const detachB = button("float-detach", "⧉", "Detach into its own browser window", () => cb.detach());
  bar.append(name, dockB, detachB);
  if (cb.closable !== false) bar.append(button("float-close", "×", "Close", () => cb.close()));
  const body = make("div", "float-body");
  const note = make("div", "area-note float-note");
  note.hidden = true;
  note.addEventListener("click", () => cb.reveal());
  body.append(note);
  el.append(bar, body);
  const edges = EDGES.map((e) => {
    const h = make("div", `float-edge float-${e}`);
    h.dataset.edge = e;
    el.append(h);
    return h;
  });
  let rect = { x: 0, y: 0, w: 480, h: 360 };

  function place(r) {
    rect = { ...r };
    Object.assign(el.style, { left: r.x + "px", top: r.y + "px", width: r.w + "px", height: r.h + "px" });
  }

  // any pointer in the window raises it
  el.addEventListener("pointerdown", () => cb.focus(), true);

  // the title bar moves the window, an edge or a corner resizes it. The pointer is captured, and the
  // drag is followed on the document (filtered by the pointer), as a tab's drag is
  function drag(e, how) {
    if (e.button !== 0 || el.hidden) return;
    e.preventDefault?.();
    const handle = e.currentTarget, x0 = e.clientX, y0 = e.clientY, r0 = { ...rect }, pointer = e.pointerId;
    try { handle.setPointerCapture(pointer); } catch { /* a stand-in pointer */ }
    const mine = (ev) => ev.pointerId === undefined || pointer === undefined || ev.pointerId === pointer;
    let moved = false;
    const move = (ev) => {
      if (!mine(ev)) return;
      // no button held: the release was lost (focus lost, a context menu, an alert): it ends here
      if (ev.buttons === 0 && ev.pointerType !== "touch") { end(null); return; }
      const dx = ev.clientX - x0, dy = ev.clientY - y0;
      if (!moved) {
        if (Math.hypot(dx, dy) <= MOVE_START) return;
        moved = true;
        if (!how) {
          el.classList.add("moving"); // lets the pointer through to the strips under it
          cb.moveStart(ev);
        }
      }
      const r = { ...r0 };
      if (!how) { r.x += dx; r.y += dy; }
      if (how.includes("e")) r.w += dx;
      if (how.includes("s")) r.h += dy;
      if (how.includes("w")) { r.x += dx; r.w -= dx; }
      if (how.includes("n")) { r.y += dy; r.h -= dy; }
      place(how ? cb.resize(r, how) : cb.move(r, ev));
    };
    const end = (ev) => {
      doc.removeEventListener("pointermove", move);
      doc.removeEventListener("pointerup", up);
      doc.removeEventListener("pointercancel", cancel);
      handle.removeEventListener("lostpointercapture", lost);
      // the window is still click-through while the desktop looks for the strip under the pointer
      if (moved) {
        if (how) cb.resizeEnd();
        else cb.moveEnd(ev);
      }
      el.classList.remove("moving");
    };
    const up = (ev) => { if (mine(ev)) end(ev); };
    const cancel = (ev) => { if (mine(ev)) end(null); };
    const lost = (ev) => { if (mine(ev)) end(null); };
    doc.addEventListener("pointermove", move);
    doc.addEventListener("pointerup", up);
    doc.addEventListener("pointercancel", cancel);
    handle.addEventListener("lostpointercapture", lost);
  }
  bar.addEventListener("pointerdown", (e) => drag(e, ""));
  for (const h of edges) h.addEventListener("pointerdown", (e) => drag(e, h.dataset.edge));

  return {
    el, bar, body,
    get rect() { return { ...rect }; },
    place,
    /** Draws the title and the state of ⧉: { title, detached, pending }. */
    update({ title, detached, pending }) {
      name.textContent = (detached || pending ? "⧉ " : "") + title;
      el.classList.toggle("detached", !!detached);
      detachB.hidden = !!detached;
      detachB.classList.toggle("pending", !!pending);
      detachB.title = pending ? "It was in its own browser window: click to put it back there"
        : "Detach into its own browser window";
    },
    /** A line shown in the body instead of the panel (it is detached), or none. */
    setNote(text) {
      note.hidden = !text;
      note.textContent = text ?? "";
    },
    setZ(z) { el.style.zIndex = String(z); },
    setHidden(on) { el.hidden = on; },
  };
}
