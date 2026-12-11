// The PlayStation's GPU (web/gpu-view.js draws it): VRAM or the displayed area, what was drawn
// last, and the GP0 FIFO. The VS Code Machine panel builds its GPU tab from `html`.

import { mountGpuView } from "../gpu-view.js";

export const html = `<h3>GPU <select id="dbggpumode"><option value="vram">VRAM</option><option value="display">display</option></select>`
  + ` <button id="dbggpubig" title="Enlarge">⤢</button></h3>`
  + `<div id="dbggpu"><canvas id="dbggpucanvas" width="1024" height="512"></canvas><div id="dbggpulegend"></div>`
  + `<div id="dbggpuinfo" class="t-dim"></div><ul id="dbgfifo"></ul></div>`;

export default {
  kind: "psx-gpu",
  title: "GPU",
  multi: false,
  modes: ["psx"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = html;
    const $ = (id) => root.querySelector("#" + id);
    if (ctx.state.mode) $("dbggpumode").value = ctx.state.mode;
    const view = mountGpuView($, ctx.signal);
    const draw = (s) => { const dbg = ctx.session()?.dbg; if (s?.gpu && dbg) view.draw(s, dbg); };
    $("dbggpumode").addEventListener("change", () => draw(ctx.session()?.state));
    ctx.on("refresh", ({ s }) => draw(s));
    draw(ctx.session()?.state);
    return {
      unmount: () => view.clear(),
      state: () => ({ mode: $("dbggpumode").value }),
    };
  },
};
