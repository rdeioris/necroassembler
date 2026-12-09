// The PlayStation's SPU (web/spu-view.js draws it): its registers, sound RAM as a strip, the 24
// voices, playing the timeline's range or from the cursor, and breaking on SPU events. A click on
// the strip opens a memory window at that place in sound RAM. It is drawn only while it can be
// seen (drawing copies all of sound RAM). The VS Code Machine panel builds its SPU tab from
// `html`, without the breakpoints (`.spu-break`).

import { mountSpuView, playSamples } from "../spu-view.js";

export const html = `<pre id="dbgspuhead"></pre>`
  + `<div class="dbg-row"><button id="dbgspuplay" title="Play the timeline's visible range">▶</button>`
  + `<button id="dbgspuplaycur" title="Play from the cursor to the furthest cycle reached">▶|</button>`
  + `<span class="spu-break"><span class="t-dim">break on</span>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpspuirq"> SPU IRQ</label>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpkeyon"> key on</label>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpvoiceend"> loop end</label></span></div>`
  + `<canvas id="dbgspustrip" width="512" height="16"></canvas><div id="dbgspulegend"></div>`
  + `<table id="dbgspuvoices"></table>`;

export default {
  kind: "psx-spu",
  title: "SPU",
  multi: false,
  modes: ["psx"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div id="dbgspu">${html}</div>`;
    const $ = (id) => root.querySelector("#" + id);
    const S = () => ctx.session();
    let playing = null;
    const view = mountSpuView($, ctx.signal, {
      onBreakpoints: () => S()?.setExtraBreakpoints(view.breakpoints()),
      onPlay: (which) => {
        const samples = S()?.audio(which);
        if (!samples) return;
        playing?.stop();
        playing = playSamples(samples, root.ownerDocument.defaultView);
      },
      onMemory: (addr) => ctx.open("memory", { space: "spu", addr }, { reuse: true }),
    });
    const draw = (s) => {
      const dbg = S()?.dbg;
      if (s?.spu && dbg && root.offsetParent !== null) view.draw(s, dbg);
    };
    ctx.on("refresh", ({ s }) => draw(s));
    draw(S()?.state);
    return {
      unmount() {
        playing?.stop();
        S()?.setExtraBreakpoints([]);
      },
      resized: () => draw(S()?.state),
      state: () => ({}),
    };
  },
};
