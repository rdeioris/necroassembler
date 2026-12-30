// A tool (web/tools/) in a window: it builds into the window's body as it did into the old overlay,
// with the page's context, and its cleanup runs when the window closes. Several tools, and the
// same tool twice, can be open at once. A tool a layout reopens that is gone, or is for another target, closes again.

import { allTools } from "../tools/core.js";

export default {
  kind: "tool",
  title: "Tool",
  multi: true,
  modes: ["edit", "psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root, ctx) {
    root.classList.add("padded");
    const tool = allTools().find((t) => t.id === ctx.state.id);
    if (!tool) {
      // a removed tool: the window goes away, and the layout is saved without it
      queueMicrotask(ctx.close);
      return { state: () => ctx.state };
    }
    ctx.setTitle(tool.name);
    const target = ctx.app.target();
    if (tool.targets !== "*" && !tool.targets.includes(target)) {
      // saved under another target: skipped, like a removed tool, and kept out of the layout
      queueMicrotask(ctx.close);
      return { state: () => ({ id: tool.id }) };
    }
    const doc = root.ownerDocument;
    if (tool.description) {
      const p = doc.createElement("p");
      p.className = "t-dim tool-desc";
      p.textContent = tool.description;
      root.append(p);
    }
    const body = doc.createElement("div");
    root.append(body);
    let cleanup = null;
    try {
      cleanup = tool.open({ ...ctx.app.toolContext(), close: ctx.close }, body) || null;
    } catch (e) {
      body.textContent = `This tool failed to open: ${e.message}`;
      console.error(e);
    }
    return {
      unmount() { try { cleanup?.(); } catch (e) { console.error(e); } },
      state: () => ({ id: tool.id }),
    };
  },
};
