// The PlayStation's GTE: whether it is busy and with what, FLAG, and its 64 registers by name.

import { gteLines } from "../psx-view.js";

export default {
  kind: "psx-gte",
  title: "GTE",
  multi: false,
  modes: ["psx"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<pre class="dbg-pre dbg-gte"></pre>`;
    const pre = root.querySelector("pre");
    const draw = (s) => { if (s?.gte) pre.textContent = gteLines(s.gte).join("\n"); };
    ctx.on("refresh", ({ s }) => draw(s));
    draw(ctx.session()?.state);
    return { state: () => ({}) };
  },
};
