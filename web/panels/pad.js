// Port 1's pad (web/pad.js knows the PlayStation's, the Mega Drive's, the Amiga's joystick in port
// 2, the Master System's with the console's Pause and Reset, the Game Gear's with Start, the Neo Geo's
// with the arcade cabinet's coins and buttons, the NES's
// and the 2600's joystick): while running, the keys, a gamepad or a click held on a button press
// it; paused, a click holds or lets go of a button from the cursor on. A machine with a second pad
// (the Master System) shows it under the first, on its own keys and the second gamepad. The tab is
// titled after the machine's desc.padTitle when it has one (the Amiga's "Joystick (port 2)"). A
// machine with console switches (PADS[kind].switches, read from a state by the description's
// switchesOf) has them under it: a click flips one; RESET and SELECT, held while running, are
// pressed only as long as the click.

import { PADS, padHtml, drawPad } from "../pad.js";

export default {
  kind: "pad",
  title: "Pad 1",
  multi: false,
  modes: ["psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    const first = ctx.session();
    if (!first) {
      root.innerHTML = `<p class="t-dim">Not debugging.</p>`;
      return { state: () => ({}) };
    }
    const swOf = first.desc.switchesOf;
    // drawn for the machine loaded: a restart on another model (the Game Gear's pad) draws it again
    let kind = null, els = [], sw = null, swEl = null;
    const switches = (S, s) => S.inputShown(sw.port, s, swOf(s));
    const names = (v) => sw.list.filter(([, bit]) => v & bit).map(([l]) => l).join(", ") || "none";
    function build(k) {
      kind = k;
      const two = !!PADS[kind]?.pad2;
      root.innerHTML = `<p class="t-dim">keys and gamepads while running · paused, a click holds or lets go from the cursor on</p>`
        + `<div class="dbg-pad" data-pad="1">${padHtml(kind)}</div>`
        + (two ? `<p class="t-dim">pad 2</p><div class="dbg-pad" data-pad="2">${padHtml(kind, 2)}</div>` : "");
      ctx.setTitle?.(two ? "Pads" : ctx.session()?.desc?.padTitle ?? "Pad 1");
      els = [...root.querySelectorAll(".dbg-pad")];
      for (const el of els) {
        const which = +(el.dataset?.pad ?? 1);
        el.addEventListener("pointerdown", (e) => {
          const S = ctx.session(), b = e.target.closest("button[data-button]");
          if (!b || !S?.dbg) return;
          e.preventDefault();
          if (!S.running) return S.togglePad(b.dataset.button, which);
          b.setPointerCapture(e.pointerId);
          S.pad.mouse(b.dataset.button, true, which);
        });
        const up = (e) => {
          const b = e.target.closest?.("button[data-button]");
          if (b) ctx.session()?.pad.mouse(b.dataset.button, false, which);
        };
        el.addEventListener("pointerup", up);
        el.addEventListener("pointercancel", up);
      }
      sw = PADS[kind]?.switches ?? null;
      swEl = null;
      if (!sw || !swOf) return;
      root.insertAdjacentHTML("beforeend", `<h3>Console switches</h3><div class="dbg-pad dbg-switches">`
        + sw.list.map(([l, bit, momentary]) => `<button type="button" data-switch="${bit}" data-momentary="${momentary ? 1 : ""}"`
          + ` title="${l}: ${momentary ? "pressed while held (running) or flipped (paused)" : "flipped by a click"}">${l}</button>`).join("") + `</div>`);
      swEl = root.querySelector(".dbg-switches");
      swEl.addEventListener("pointerdown", (e) => {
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
    }
    const kindOf = (S) => S.padKind ?? S.target;
    const draw = (s) => {
      const S = ctx.session();
      if (!S || !s) return;
      if (kindOf(S) !== kind) build(kindOf(S));
      for (const el of els) if (el !== swEl) drawPad(el, S.padShown(s, +(el.dataset?.pad ?? 1)), kind);
      if (swEl) for (const b of swEl.querySelectorAll("button")) b.classList.toggle("held", (switches(S, s) & +b.dataset.switch) !== 0);
    };
    build(kindOf(first));
    ctx.on("refresh", ({ s }) => draw(s));
    draw(first.state);
    return { state: () => ({}) };
  },
};
