// The C64's two CIAs (web/c64-view.js decodes them): each one's ports with their direction
// registers and pins (CIA 1's are the keyboard matrix and the joysticks, CIA 2's PA0-1 the VIC
// bank), its timers A and B (counter, latch, mode and what they count), the TOD clock and its
// alarm, and the interrupt flags, the mask and the line (CIA 1's IRQ, CIA 2's NMI); then the
// 6510's port $01 and what the CPU sees at $A000, $D000 and $E000, and the keys and joysticks.
// "break on" offers the IRQ, the NMI, the banking, timer underflows and register accesses
// (C64.ciaBreakMenu), this window's, kept in its layout. It is drawn only while it can be seen.

import { C64, ciaLines } from "../c64-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";

const OWNER = "c64-cia";

export default {
  kind: "c64-cia",
  title: "CIAs",
  multi: false,
  modes: ["c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="c64-cia"><div class="dbg-row c64-break"><span class="t-dim">break on</span> ${breakMenuHtml(C64.ciaBreakMenu)}</div>`
      + `<h3>CIA 1 ($DC00): keyboard, joysticks, IRQ</h3><pre class="cia1"></pre>`
      + `<h3>CIA 2 ($DD00): VIC bank, serial bus, NMI</h3><pre class="cia2"></pre>`
      + `<h3>Banking and input</h3><pre class="port"></pre></div>`;
    const $ = (sel) => root.querySelector(sel);
    const S = () => ctx.session();
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu($(".c64-break"), C64.ciaBreakMenu, ctx.state.breaks, apply, ctx.signal);
    let last = null;
    function draw(s) {
      if (!s?.cia1) return;
      last = s;
      if (root.offsetParent === null) return;
      $(".cia1").textContent = ciaLines(s.cia1, 1).join("\n");
      $(".cia2").textContent = ciaLines(s.cia2, 2).join("\n");
      const p = s.port;
      $(".port").textContent = [
        `$00 DDR ${p.ddr} · $01 ${p.data}, reads ${p.read}: LORAM ${+p.loram} HIRAM ${+p.hiram} CHAREN ${+p.charen}`,
        `$A000 ${p.a000} · $D000 ${p.d000} · $E000 ${p.e000} · VIC bank ${s.cia2.vic_bank}`,
        `joystick 2: ${s.input.joystick2} · joystick 1: ${s.input.joystick1} · keys: ${s.input.keys.join(", ") || "none"}`,
      ].join("\n");
    }
    ctx.on("refresh", ({ s }) => draw(s));
    apply();
    draw(S()?.state);
    return {
      unmount() { S()?.setExtraBreakpoints([], OWNER); },
      resized: () => draw(S()?.state ?? last),
      state: () => ({ breaks: menu.breaks() }),
    };
  },
};
