// The timeline: every lane of the machine over the session's view of cycles, the cursor and the
// furthest cycle reached. The wheel zooms around the pointer; dragging the lanes scrolls; dragging
// the ruler scrubs (one seek a frame at most); a click seeks. Shift+drag on the lanes selects a range
// (what a sound window's ▶ plays and saves, web/audio.js), Shift+click drops it. While sound plays, a playhead
// shows where it was made. The pointer is captured on the canvas, so a drag goes on outside the
// window. While a drag lasts the session is `dragging`, so its keys don't press the machine's pad
// or keyboard, and while the pointer is over the lanes it is `timelineHover`, so the Shift of a
// Shift+drag doesn't press the pad (it is the NES's Select) before the button goes down.

import { LANE_H, LABEL_W, RULER_H, drawTimeline as paint, cycleAt as cycleAtView } from "../timeline-view.js";
import { zoom } from "../debugger.js";
import { selectionOf } from "../audio.js";

export default {
  kind: "timeline",
  title: "Timeline",
  multi: false,
  modes: ["psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root, ctx) {
    root.classList.add("timeline-win");
    root.innerHTML = `<canvas></canvas>`;
    const canvas = root.querySelector("canvas");
    const S = () => ctx.session();
    let hits = [], drag = null, scrubTo = null, headFrame = 0;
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
      const playhead = sess.playback?.cycle() ?? null;
      hits = paint(g, W, H, { view, lanes: sess.lanes, state: s, events, peaks, selection: sess.selection, playhead, eventsMax: sess.eventsMax });
    }

    // the playhead moves on the window's frames while the sound plays (paused: running redraws anyway)
    function follow() {
      const win = root.ownerDocument.defaultView;
      win.cancelAnimationFrame(headFrame);
      const tick = () => {
        const sess = S();
        if (!sess?.playback) return draw();
        if (!sess.running) draw();
        headFrame = root.ownerDocument.defaultView.requestAnimationFrame(tick);
      };
      headFrame = win.requestAnimationFrame(tick);
    }

    /** The cycle under clientX, within what was recorded. */
    const recorded = (clientX) => {
      const sess = S(), r = canvas.getBoundingClientRect();
      return Math.max(0, Math.min(Math.round(cycleAt(clientX - r.left)), sess.dbg.frontier()));
    };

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
    canvas.addEventListener("pointerenter", () => { const sess = S(); if (sess) sess.timelineHover = true; });
    canvas.addEventListener("pointerleave", () => { const sess = S(); if (sess) sess.timelineHover = false; });
    canvas.addEventListener("pointerdown", (e) => {
      const sess = S();
      if (!sess?.dbg || e.button !== 0) return;
      canvas.setPointerCapture(e.pointerId);
      const ruler = onRuler(e) && !sess.running;
      const select = e.shiftKey && !ruler ? recorded(e.clientX) : null;
      drag = { x: e.clientX, view: [...sess.view], moved: false, ruler, select };
      sess.dragging = true;
      if (select !== null) sess.pad.release();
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
      } else if (drag && drag.select !== null) {
        if (Math.abs(e.clientX - drag.x) > 3) drag.moved = true;
        if (!drag.moved) return;
        const c = recorded(e.clientX);
        sess.selection = selectionOf(drag.select, c);
        if (!sess.running) draw();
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
        canvas.title = h ? h.text : onRuler(e) ? "Drag to scrub through time"
          : "Shift+drag to select the sound to play (the Shift doesn't press the machine's keys)";
        canvas.style.cursor = onRuler(e) ? "ew-resize" : "";
      }
    });
    canvas.addEventListener("pointerup", (e) => {
      const sess = S();
      if (sess?.dbg && drag && drag.select !== null && !drag.moved) {
        sess.selection = null;
        if (!sess.running) draw();
      } else if (sess?.dbg && drag && !drag.ruler && !drag.moved && !sess.running) {
        const r = canvas.getBoundingClientRect(), c = Math.round(cycleAt(e.clientX - r.left));
        if (c >= 0 && c <= sess.dbg.frontier()) sess.seek(c);
      }
      drag = null;
      if (sess) sess.dragging = false;
    });
    canvas.addEventListener("pointercancel", () => {
      drag = null;
      const sess = S();
      if (sess) sess.dragging = false;
    });
    ctx.on("refresh", ({ light }) => { if (!light) draw(); });
    ctx.on("selection", () => { if (!S()?.running) draw(); });
    ctx.on("playback", (p) => (p ? follow() : draw()));
    if (S()?.playback) follow();
    draw();
    return {
      unmount: () => {
        if (headFrame) root.ownerDocument.defaultView.cancelAnimationFrame(headFrame);
        const sess = S();
        if (sess) { sess.timelineHover = false; sess.dragging = false; }
      },
      resized: draw,
      state: () => ({}),
    };
  },
};
