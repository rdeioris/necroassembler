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
