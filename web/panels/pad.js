// Port 1's pad (web/pad.js knows the PlayStation's, the Mega Drive's, the NES's and the 2600's
// joystick): while running, the keys, a gamepad or a click held on a button press it; paused, a
// click holds or lets go of a button from the cursor on. A machine with console switches
// (PADS[kind].switches, read from a state by the description's switchesOf) has them under it: a
// click flips one; RESET and SELECT, held while running, are pressed only as long as the click.

import { PADS, padHtml, drawPad } from "../pad.js";

export default {
  kind: "pad",
  title: "Pad 1",
  multi: false,
  modes: ["psx", "md", "nes", "a26", "c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    const first = ctx.session();
    if (!first) {
      root.innerHTML = `<p class="t-dim">Not debugging.</p>`;
      return { state: () => ({}) };
    }
    const kind = first.target;
    root.innerHTML = `<p class="t-dim">keys and gamepads while running · paused, a click holds or lets go from the cursor on</p>`
      + `<div class="dbg-pad">${padHtml(kind)}</div>`;
    const el = root.querySelector(".dbg-pad");
    const sw = PADS[kind]?.switches, swOf = first.desc.switchesOf;
    if (sw && swOf) {
      root.insertAdjacentHTML("beforeend", `<h3>Console switches</h3><div class="dbg-pad dbg-switches">`
        + sw.list.map(([l, bit, momentary]) => `<button type="button" data-switch="${bit}" data-momentary="${momentary ? 1 : ""}"`
          + ` title="${l}: ${momentary ? "pressed while held (running) or flipped (paused)" : "flipped by a click"}">${l}</button>`).join("") + `</div>`);
    }
    const swEl = root.querySelector(".dbg-switches");
    const switches = (S, s) => S.inputShown(sw.port, s, swOf(s));
    const draw = (s) => {
      const S = ctx.session();
      if (!S || !s) return;
      drawPad(el, S.padShown(s), kind);
      if (swEl) for (const b of swEl.querySelectorAll("button")) b.classList.toggle("held", (switches(S, s) & +b.dataset.switch) !== 0);
    };
    const names = (v) => sw.list.filter(([, bit]) => v & bit).map(([l]) => l).join(", ") || "none";
    swEl?.addEventListener("pointerdown", (e) => {
      const S = ctx.session(), b = e.target.closest("button[data-switch]");
      if (!b || !S?.dbg || !S.state) return;
      e.preventDefault();
      const bit = +b.dataset.switch, v = switches(S, S.state) ^ bit;
      S.setInput(sw.port, v, `switches ${names(v)} on`);
      if (S.running && b.dataset.momentary) {
        b.setPointerCapture(e.pointerId);
        b.addEventListener("pointerup", () => S.setInput(sw.port, v & ~bit, `switches ${names(v & ~bit)} on`), { once: true });
      }
    });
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
