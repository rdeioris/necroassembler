// The timeline: every lane of the machine over the session's view of cycles, the cursor and the
// furthest cycle reached. The wheel zooms around the pointer; dragging the lanes scrolls; dragging
// the ruler scrubs (one seek a frame at most); a click seeks. The pointer is captured on the
// canvas, so a drag goes on outside the window.

import { LANE_H, LABEL_W, RULER_H, drawTimeline as paint, cycleAt as cycleAtView } from "../timeline-view.js";
import { zoom } from "../debugger.js";

export default {
  kind: "timeline",
  title: "Timeline",
  multi: false,
  modes: ["psx", "md"],
  mount(root, ctx) {
    root.classList.add("timeline-win");
    root.innerHTML = `<canvas></canvas>`;
    const canvas = root.querySelector("canvas");
    const S = () => ctx.session();
    let hits = [], drag = null, scrubTo = null;
    const cycleAt = (px) => cycleAtView(px, S().view, canvas.clientWidth);
    const onRuler = (e) => e.clientY - canvas.getBoundingClientRect().top < RULER_H;

    function draw() {
      const sess = S();
      if (!sess?.dbg || !sess.state) return;
      const W = canvas.clientWidth, H = canvas.clientHeight;
      if (!W || !H) return;
      const dpr = root.ownerDocument.defaultView.devicePixelRatio || 1;
      canvas.width = W * dpr;
      canvas.height = H * dpr;
      const g = canvas.getContext("2d");
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      const s = sess.state, view = sess.view, [a, b] = view, cols = Math.max(1, Math.round(W - LABEL_W));
      const events = JSON.parse(sess.dbg.events(a, Math.min(b, s.frontier), sess.lanes, cols));
      const peaks = sess.lanes.includes("Audio") ? sess.dbg.audio_peaks(a, b, cols) : null;
      hits = paint(g, W, H, { view, lanes: sess.lanes, state: s, events, peaks });
    }

    function scrub(clientX) {
      const sess = S();
      if (!sess?.dbg) return;
      const r = canvas.getBoundingClientRect();
      const c = Math.round(cycleAt(clientX - r.left));
      const first = scrubTo === null;
      scrubTo = Math.max(0, Math.max(sess.view[0], Math.min(c, sess.view[1], sess.dbg.frontier())));
      if (first) root.ownerDocument.defaultView.requestAnimationFrame(() => {
        const to = scrubTo;
        scrubTo = null;
        if (to !== null) S()?.seek(to);
      });
    }

    canvas.addEventListener("wheel", (e) => {
      e.preventDefault();
      const sess = S();
      if (!sess?.dbg) return;
      const r = canvas.getBoundingClientRect();
      sess.view = zoom(sess.view, cycleAt(e.clientX - r.left), e.deltaY > 0 ? 1.25 : 0.8, Math.max(sess.dbg.frontier(), sess.view[1]));
      if (!sess.running) draw();
    }, { passive: false });
    canvas.addEventListener("pointerdown", (e) => {
      const sess = S();
      if (!sess?.dbg || e.button !== 0) return;
      canvas.setPointerCapture(e.pointerId);
      const ruler = onRuler(e) && !sess.running;
      drag = { x: e.clientX, view: [...sess.view], moved: false, ruler };
      if (ruler) {
        e.preventDefault();
        scrub(e.clientX);
      }
    });
    canvas.addEventListener("pointermove", (e) => {
      const sess = S();
      if (!sess?.dbg) return;
      if (drag?.ruler) {
        drag.moved = true;
        scrub(e.clientX);
      } else if (drag) {
        const dx = e.clientX - drag.x;
        if (Math.abs(dx) > 3) drag.moved = true;
        if (!drag.moved) return;
        const per = (drag.view[1] - drag.view[0]) / (canvas.clientWidth - LABEL_W);
        const a = Math.max(0, Math.round(drag.view[0] - dx * per));
        sess.view = [a, a + drag.view[1] - drag.view[0]];
        if (!sess.running) draw();
      } else {
        const r = canvas.getBoundingClientRect(), px = e.clientX - r.left, py = e.clientY - r.top;
        const h = hits.find((t) => px >= t.x0 && px <= t.x1 && py >= t.y && py < t.y + LANE_H);
        canvas.title = h ? h.text : onRuler(e) ? "Drag to scrub through time" : "";
        canvas.style.cursor = onRuler(e) ? "ew-resize" : "";
      }
    });
    canvas.addEventListener("pointerup", (e) => {
      const sess = S();
      if (sess?.dbg && drag && !drag.ruler && !drag.moved && !sess.running) {
        const r = canvas.getBoundingClientRect(), c = Math.round(cycleAt(e.clientX - r.left));
        if (c >= 0 && c <= sess.dbg.frontier()) sess.seek(c);
      }
      drag = null;
    });
    canvas.addEventListener("pointercancel", () => { drag = null; });
    ctx.on("refresh", ({ light }) => { if (!light) draw(); });
    draw();
    return { resized: draw, state: () => ({}) };
  },
};
