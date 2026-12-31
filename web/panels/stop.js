// The Status window: why the machine stopped (or what the debugger has to say), what else
// happened on this cycle, and the breakpoints set on lines, each with a button to remove it.

import { esc, hex8 } from "../debugger.js";

export default {
  kind: "stop",
  title: "Status",
  multi: false,
  modes: ["psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="dbg-stop"></div><h3>This cycle</h3><ul class="dbg-list dbg-events"></ul>`
      + `<h3>Breakpoints</h3><ul class="dbg-list dbg-bps"></ul>`;
    const note = root.querySelector(".dbg-stop"), here = root.querySelector(".dbg-events"), bps = root.querySelector(".dbg-bps");
    const doc = root.ownerDocument;

    function showNote({ text, cls }) {
      note.textContent = text;
      note.className = "dbg-stop " + cls;
    }
    function drawHere(s) {
      const S = ctx.session();
      if (!S?.dbg || !s) return;
      const items = [];
      if (s.cycle > 0) {
        const ev = JSON.parse(S.dbg.events(s.cycle - 1, s.cycle, S.lanes, 1));
        for (const p of ev.points) items.push(`<li><span class="t-dim">${esc(p.lane)}</span> ${esc(p.text)}</li>`);
        for (const r of ev.runs) if (!S.desc.hereSkip.includes(r.lane)) items.push(`<li><span class="t-dim">${esc(r.lane)}</span> ${esc(r.text)}</li>`);
      }
      here.innerHTML = items.join("") || `<li class="t-dim">nothing else this cycle</li>`;
    }
    function drawBreakpoints(list) {
      bps.replaceChildren();
      if (!list.length) {
        bps.innerHTML = `<li class="t-dim">F9 on a line sets one</li>`;
        return;
      }
      for (const [line, addr] of list) {
        const li = doc.createElement("li");
        li.textContent = `line ${line} (${hex8(addr).slice(-(ctx.session()?.desc.addressDigits ?? 8))}) `;
        const rm = doc.createElement("button");
        rm.textContent = "×";
        rm.title = "Remove";
        rm.onclick = () => ctx.session()?.toggleBreakpoint(line);
        li.append(rm);
        bps.append(li);
      }
    }
    ctx.on("message", showNote);
    ctx.on("refresh", ({ s, light }) => { if (!light) drawHere(s); });
    ctx.on("breakpoints", drawBreakpoints);
    const S = ctx.session();
    showNote(S?.note ?? { text: S ? "" : "Not debugging.", cls: "" });
    drawHere(S?.state);
    drawBreakpoints(S?.breakpoints ?? []);
    return { state: () => ({}) };
  },
};
