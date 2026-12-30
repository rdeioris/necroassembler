// The Z80 window, for every machine with a Z80: the instruction running and the bus state, the
// registers with the alternate set, I, R, IM, the enables, MEMPTR and the INT line, and a
// disassembly around the PC read from the Z80's space (the WASM `z80_dasm`, the machine's own
// disassembler) with the line running marked. A click on a line sets or clears a `z80pc`
// breakpoint there (the view's form), Step Z80 runs until the next Z80 instruction retires (a
// one-shot `z80step`),
// and an address opens the memory window on the Z80's space. "break on" offers the machine's Z80
// breakpoints. The breakpoints are this window's: kept in its layout, gone when it closes. While
// the Z80 is held in reset or another CPU holds its bus, Step Z80 says that the run goes on until
// the Z80 runs again. It is drawn only while it can be seen. The decoding is web/md-view.js's;
// nothing here is the playground's own, so the VS Code panel can mount it.
//
// What differs between machines is the window's view, given to z80Window: `path`, the state path
// of the Z80's object (the Mega Drive's `z80`); `space`, the memory space to disassemble from and
// open (`z80`); `bank`, when given, the state path of the bank the code comes from, shown
// beside the disassembly; `pcBreak` and `stepBreak`, the machine's forms of a line's breakpoint
// and of Step Z80's (the Mega Drive's `z80pc:` and `z80step`, the Master System's `pc:` and
// `step`); and `head(z)`, when given, the rows under the bus's ([name, text]: the Master System's
// code source) in place of the Mega Drive's bank window. The default export is the Mega Drive's
// window (MD.z80View), whose kind "md-z80" layouts and breakpoint owners keep; web/sms-view.js's
// SMS.z80View is the Master System's.

import { MD, z80Html, dasmAround, hex, breakMenuHtml, bindBreakMenu } from "../md-view.js";

const BEFORE = 8, LINES = 24;
const STEP = "Run until the Z80's next instruction retires";

/** Step Z80's tooltip: while the Z80 can't run, the run goes on until the 68000 lets it. */
export function stepTitle(z) {
  if (z?.reset) return "The Z80 is held in reset: Step Z80 runs until the 68000 releases it and its next instruction retires";
  if (z?.granted) return "The 68000 holds the Z80's bus: Step Z80 runs until the 68000 gives it back and the Z80's next instruction retires";
  return STEP;
}

/** The value at the dotted state path `path` of `o` ("cpu.bank"), undefined where there is none. */
const at = (o, path) => String(path).split(".").reduce((v, k) => (v === null || v === undefined ? undefined : v[k]), o);

/** The Z80 window of a machine: `kind` (also the owner of its breakpoints), the desk `modes` it
 *  opens in, the view (`path`, `space`, optional `bank`, `pcBreak`, `stepBreak` and `head`, as
 *  above) and the "break on" menu. */
export function z80Window({ kind, modes, path, space, bank = null, pcBreak = "z80pc:", stepBreak = "z80step", head = null, breakMenu }) {
  return {
    kind,
    title: "Z80",
    multi: false,
    modes,
    mount(root, ctx) {
      root.classList.add("dbg-panel");
      root.innerHTML = `<div id="dbgz80"><div class="dbg-row"><button id="dbgz80step" title="${STEP}">Step Z80</button>`
        + ` <span id="dbgz80break"><span class="t-dim">break on</span> ${breakMenuHtml(breakMenu)}</span></div><div id="dbgz80body"></div></div>`;
      const $ = (id) => root.querySelector("#" + id);
      const body = $("dbgz80body");
      const S = () => ctx.session();
      // line breakpoints (4 hex digits), the menu's, Step Z80's one-shot
      const bps = new Set(Array.isArray(ctx.state.bps) ? ctx.state.bps : []);
      let stepping = false, last = null;
      const menu = bindBreakMenu($("dbgz80break"), breakMenu, ctx.state.breaks, () => apply(), ctx.signal);

      const list = () => [
        ...menu.list(),
        ...[...bps].map((a) => pcBreak + a),
        ...(stepping ? [stepBreak] : []),
      ];
      const apply = () => S()?.setExtraBreakpoints(list(), kind);

      function draw(s, prev) {
        const dbg = S()?.dbg, z = at(s, path);
        if (!z || !dbg) return;
        last = { s, prev };
        if (root.offsetParent === null) return;
        const pc = parseInt(z.instr?.pc ?? z.pc, 16);
        $("dbgz80step").title = stepTitle(z);
        const lines = dasmAround((a, n) => (n > 0 ? JSON.parse(dbg.z80_dasm(a, n, space)) : []), pc, BEFORE, LINES);
        const codeBank = bank === null ? undefined : at(s, bank);
        body.innerHTML = z80Html(z, at(prev, path), lines, new Set([...bps].map((a) => parseInt(a, 16))), codeBank, head?.(z));
      }
      const redraw = () => { if (last) draw(last.s, last.prev); };

      body.addEventListener("click", (e) => {
        const a = e.target.closest("[data-addr]");
        if (a) return void ctx.open("memory", { space, addr: parseInt(a.dataset.addr, 16) }, { reuse: true });
        const line = e.target.closest("[data-pc]");
        if (!line) return;
        const pc = hex(parseInt(line.dataset.pc, 16), 4);
        if (bps.has(pc)) bps.delete(pc);
        else bps.add(pc);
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
          S()?.setExtraBreakpoints([], kind);
        },
        resized: redraw,
        state: () => ({ bps: [...bps], breaks: menu.breaks() }),
      };
    },
  };
}

/** The Mega Drive's Z80 window. */
export default z80Window({ ...MD.z80View, breakMenu: MD.breakMenu });
