// The Mega Drive's Z80: the instruction running and the bus state, the registers with the
// alternate set, I, R, IM, the enables, MEMPTR and the INT line, and a disassembly around the PC
// read from the Z80's space (the WASM `z80_dasm`, the machine's own disassembler) with the line
// running marked. A click on a line sets or clears a `z80pc` breakpoint there, Step Z80 runs until
// the next Z80 instruction retires (a one-shot `z80step`), and an address opens the memory
// window's `z80` space. "break on" offers the Mega Drive's menu of breakpoints (MD.breakMenu).
// The breakpoints are this window's: kept in its layout, gone when it closes. The decoding is
// web/md-view.js's; nothing here is the playground's own, so the VS Code panel can mount it.

import { MD, z80Html, dasmAround, hex } from "../md-view.js";

const OWNER = "md-z80";
const BEFORE = 8, LINES = 24;

const menuHtml = () => MD.breakMenu.map((m) => `<label class="t-check" title="${m.title}"><input type="checkbox" data-break="${m.id}"> ${m.label}</label>`
  + (m.args ? `<select data-arg="${m.id}" aria-label="${m.label}: which">${m.args.map(([v, l]) => `<option value="${v}">${l}</option>`).join("")}</select>` : "")).join(" ");

export default {
  kind: "md-z80",
  title: "Z80",
  multi: false,
  modes: ["md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div id="dbgz80"><div class="dbg-row"><button id="dbgz80step" title="Run until the Z80's next instruction retires">Step Z80</button>`
      + ` <span id="dbgz80break"><span class="t-dim">break on</span> ${menuHtml()}</span></div><div id="dbgz80body"></div></div>`;
    const $ = (id) => root.querySelector("#" + id);
    const body = $("dbgz80body"), menu = $("dbgz80break");
    const S = () => ctx.session();
    // z80pc breakpoints (4 hex digits), the menu's ({ id: argument }, "" for none), Step Z80's one-shot
    const bps = new Set(Array.isArray(ctx.state.bps) ? ctx.state.bps : []);
    const breaks = { ...(ctx.state.breaks ?? {}) };
    const args = Object.fromEntries(MD.breakMenu.map((m) => [m.id, breaks[m.id] ?? ""]));
    let stepping = false, last = null;

    for (const m of MD.breakMenu) {
      root.querySelector(`[data-break="${m.id}"]`).checked = m.id in breaks;
      if (m.args) root.querySelector(`[data-arg="${m.id}"]`).value = args[m.id];
    }

    const list = () => [
      ...MD.breakMenu.filter((m) => m.id in breaks).map((m) => (breaks[m.id] ? `${m.id}:${breaks[m.id]}` : m.id)),
      ...[...bps].map((a) => "z80pc:" + a),
      ...(stepping ? ["z80step"] : []),
    ];
    const apply = () => S()?.setExtraBreakpoints(list(), OWNER);

    function draw(s, prev) {
      const dbg = S()?.dbg;
      if (!s?.z80 || !dbg) return;
      const z = s.z80, pc = parseInt(z.instr?.pc ?? z.pc, 16);
      const lines = dasmAround((a, n) => (n > 0 ? JSON.parse(dbg.z80_dasm(a, n)) : []), pc, BEFORE, LINES);
      last = { s, prev };
      body.innerHTML = z80Html(z, prev?.z80, lines, new Set([...bps].map((a) => parseInt(a, 16))));
    }
    const redraw = () => { if (last) draw(last.s, last.prev); };

    body.addEventListener("click", (e) => {
      const a = e.target.closest("[data-addr]");
      if (a) return void ctx.open("memory", { space: "z80", addr: parseInt(a.dataset.addr, 16) }, { reuse: true });
      const line = e.target.closest("[data-pc]");
      if (!line) return;
      const at = hex(parseInt(line.dataset.pc, 16), 4);
      if (bps.has(at)) bps.delete(at);
      else bps.add(at);
      apply();
      redraw();
    }, { signal: ctx.signal });

    menu.addEventListener("change", (e) => {
      const { break: id, arg } = e.target.dataset;
      if (arg) {
        args[arg] = e.target.value;
        if (!(arg in breaks)) return;
        breaks[arg] = args[arg];
      } else if (id) {
        if (e.target.checked) breaks[id] = args[id] ?? "";
        else delete breaks[id];
      } else return;
      apply();
    }, { signal: ctx.signal });

    $("dbgz80step").addEventListener("click", () => {
      const sess = S();
      if (!sess?.dbg || sess.running) return;
      stepping = true;
      apply();
      sess.run();
    }, { signal: ctx.signal });
    // z80step is one-shot: whatever stopped the run, it goes
    ctx.on("running", (on) => {
      if (on || !stepping) return;
      stepping = false;
      apply();
    });
    ctx.on("refresh", ({ s, prev }) => draw(s, prev));

    apply();
    draw(S()?.state, null);
    return {
      unmount() {
        stepping = false;
        S()?.setExtraBreakpoints([], OWNER);
      },
      state: () => ({ bps: [...bps], breaks: { ...breaks } }),
    };
  },
};
