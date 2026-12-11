// The pad: port 1's on the PlayStation and the Mega Drive, the Amiga's joystick in port 2 (web/pad.js
// knows all three; the tab is titled after the machine's desc.padTitle). While running, the keys, a
// gamepad or a click held on a button press it; paused, a click holds or lets go of a button from the
// cursor on.

import { padHtml, drawPad } from "../pad.js";

export default {
  kind: "pad",
  title: "Pad 1",
  multi: false,
  modes: ["psx", "md", "amiga"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    const first = ctx.session();
    if (!first) {
      root.innerHTML = `<p class="t-dim">Not debugging.</p>`;
      return { state: () => ({}) };
    }
    const kind = first.target;
    ctx.setTitle(first.desc.padTitle ?? "Pad 1");
    root.innerHTML = `<p class="t-dim">keys and gamepads while running · paused, a click holds or lets go from the cursor on</p>`
      + `<div class="dbg-pad">${padHtml(kind)}</div>`;
    const el = root.querySelector(".dbg-pad");
    const draw = (s) => { const S = ctx.session(); if (S && s) drawPad(el, S.padShown(s), kind); };
    el.addEventListener("pointerdown", (e) => {
      const S = ctx.session(), b = e.target.closest("button[data-button]");
      if (!b || !S?.dbg) return;
      e.preventDefault();
      if (!S.running) return S.togglePad(b.dataset.button);
      b.setPointerCapture(e.pointerId);
      S.pad.mouse(b.dataset.button, true);
    });
    const up = (e) => {
      const b = e.target.closest?.("button[data-button]");
      if (b) ctx.session()?.pad.mouse(b.dataset.button, false);
    };
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
    ctx.on("refresh", ({ s }) => draw(s));
    draw(first.state);
    return { state: () => ({}) };
  },
};
