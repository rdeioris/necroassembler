// The Mega Drive's Z80: the instruction running and the bus state, the registers with the
// alternate set, I, R, IM, the enables, MEMPTR and the INT line, and a disassembly around the PC
// read from the Z80's space (the WASM `z80_dasm`, the machine's own disassembler) with the line
// running marked. A click on a line sets or clears a `z80pc` breakpoint there, Step Z80 runs until
// the next Z80 instruction retires (a one-shot `z80step`), and an address opens the memory
// window's `z80` space. "break on" offers the Z80's breakpoints (MD.breakMenu; the YM2612's are
// the Sound window's). The breakpoints are this window's: kept in its layout, gone when it closes.
// While the Z80 is held in reset or the 68000 holds its bus, Step Z80 says that the run goes on
// until the Z80 runs again. It is drawn only while it can be seen. The decoding is
// web/md-view.js's; nothing here is the playground's own, so the VS Code panel can mount it.

import { MD, z80Html, dasmAround, hex, breakMenuHtml, bindBreakMenu } from "../md-view.js";

const OWNER = "md-z80";
const BEFORE = 8, LINES = 24;
const STEP = "Run until the Z80's next instruction retires";

/** Step Z80's tooltip: while the Z80 can't run, the run goes on until the 68000 lets it. */
export function stepTitle(z) {
  if (z?.reset) return "The Z80 is held in reset: Step Z80 runs until the 68000 releases it and its next instruction retires";
  if (z?.granted) return "The 68000 holds the Z80's bus: Step Z80 runs until the 68000 gives it back and the Z80's next instruction retires";
  return STEP;
}

export default {
  kind: "md-z80",
  title: "Z80",
  multi: false,
  modes: ["md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div id="dbgz80"><div class="dbg-row"><button id="dbgz80step" title="${STEP}">Step Z80</button>`
      + ` <span id="dbgz80break"><span class="t-dim">break on</span> ${breakMenuHtml(MD.breakMenu)}</span></div><div id="dbgz80body"></div></div>`;
    const $ = (id) => root.querySelector("#" + id);
    const body = $("dbgz80body");
    const S = () => ctx.session();
    // z80pc breakpoints (4 hex digits), the menu's, Step Z80's one-shot
    const bps = new Set(Array.isArray(ctx.state.bps) ? ctx.state.bps : []);
    let stepping = false, last = null;
    const menu = bindBreakMenu($("dbgz80break"), MD.breakMenu, ctx.state.breaks, () => apply(), ctx.signal);

    const list = () => [
      ...menu.list(),
      ...[...bps].map((a) => "z80pc:" + a),
      ...(stepping ? ["z80step"] : []),
    ];
    const apply = () => S()?.setExtraBreakpoints(list(), OWNER);

    function draw(s, prev) {
      const dbg = S()?.dbg;
      if (!s?.z80 || !dbg) return;
      last = { s, prev };
      if (root.offsetParent === null) return;
      const z = s.z80, pc = parseInt(z.instr?.pc ?? z.pc, 16);
      $("dbgz80step").title = stepTitle(z);
      const lines = dasmAround((a, n) => (n > 0 ? JSON.parse(dbg.z80_dasm(a, n)) : []), pc, BEFORE, LINES);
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
      resized: redraw,
      state: () => ({ bps: [...bps], breaks: menu.breaks() }),
    };
  },
};
