// The Neo Geo's system (web/neogeo-view.js decodes it): the model and the cartridge, the system latch, the
// watchdog, the MVS's switches, outputs and clock; the memory card, which goes in and out, and is loaded from
// a file and saved to one; and the system ROM's variables by name. A card changes on the timeline, from the
// cursor on, as the pads do (the pads and the cabinet's coins are in the Pads window). "break on" offers the
// bank and the system calls, this window's, kept in its layout. It is drawn only while it can be seen.

import { NEOGEO, systemLines, cardLine, cardInputs, variableRows, CARD_PORT, CARD_SIZE } from "../neogeo-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";

const OWNER = "neogeo-system";

export default {
  kind: "neogeo-system",
  title: "System",
  multi: false,
  modes: ["neogeo"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="neo-system"><pre class="neo-state"></pre>`
      + `<h3>Memory card</h3><div class="dbg-row"><button class="card-in">Insert</button> <label class="t-check" title="The card's write-protect switch"><input type="checkbox" class="card-protect"> protected</label>`
      + ` <button class="card-load" title="Put a card in from a file: its 2 KB as they are">Load…</button><button class="card-save" title="Save the card's 2 KB to a file">Save</button>`
      + `<input type="file" class="card-file" hidden> <span class="card-state t-dim"></span></div>`
      + `<h3>System variables</h3><table class="neo-vars"></table>`
      + `<div class="dbg-row neo-break"><span class="t-dim">break on</span> ${breakMenuHtml(NEOGEO.systemBreakMenu)}</div></div>`;
    const $ = (sel) => root.querySelector(sel);
    const S = () => ctx.session(), signal = ctx.signal;
    const on = (sel, event, fn) => $(sel).addEventListener(event, fn, { signal });
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu($(".neo-break"), NEOGEO.systemBreakMenu, ctx.state.breaks, apply, signal);
    // the card as it was just set at the cursor, or as the state has it
    const shown = (s) => {
      const v = S().inputShown(CARD_PORT, s, (s.card.inserted ? 1 : 0) | (s.card.protected ? 2 : 0));
      return { ...s.card, inserted: !!(v & 1), protected: (v & 3) === 3 };
    };
    on(".card-in", "click", () => {
      const s = S()?.state;
      if (!s) return;
      const c = shown(s), guard = $(".card-protect").checked;
      S().setInput(CARD_PORT, c.inserted ? 0 : guard ? 3 : 1, c.inserted ? "the memory card is out" : `a ${guard ? "write-protected " : ""}memory card is in`);
    });
    on(".card-protect", "change", () => {
      const s = S()?.state, guard = $(".card-protect").checked;
      if (s && shown(s).inserted) S().setInput(CARD_PORT, guard ? 3 : 1, `the memory card is ${guard ? "write-protected" : "writable"}`);
    });
    on(".card-load", "click", () => $(".card-file").click());
    on(".card-file", "change", async (e) => {
      const file = e.target.files?.[0];
      e.target.value = "";
      if (!file) return;
      const bytes = new Uint8Array(await file.arrayBuffer());
      if (bytes.length !== CARD_SIZE) return ctx.app?.toast(`${file.name} has ${bytes.length} bytes: a memory card has ${CARD_SIZE}`);
      S()?.setInputs(cardInputs(bytes), `the memory card ${file.name} is in`);
      $(".card-protect").checked = false;
    });
    on(".card-save", "click", () => {
      const dbg = S()?.dbg;
      if (!dbg) return;
      const win = root.ownerDocument.defaultView, a = win.document.createElement("a");
      a.href = win.URL.createObjectURL(new win.Blob([dbg.memory(0, CARD_SIZE, "card")]));
      a.download = "card.mcd";
      a.click();
      win.setTimeout(() => win.URL.revokeObjectURL(a.href), 1000);
    });

    let last = null, ram = null, before = null;
    function draw(s, light = false) {
      const dbg = S()?.dbg;
      if (!s?.cart || !dbg) return;
      last = s;
      if (root.offsetParent === null) return;
      $(".neo-state").textContent = systemLines(s).join("\n");
      const c = shown(s);
      $(".card-in").textContent = c.inserted ? "Remove" : "Insert";
      $(".card-state").textContent = cardLine(c);
      if (light) return;
      before = ram;
      ram = dbg.memory(0, 0x10000, "ram").slice();
      $(".neo-vars").innerHTML = variableRows(ram, before);
    }
    ctx.on("refresh", ({ s, light }) => draw(s, light));
    apply();
    draw(S()?.state);
    return {
      unmount() { S()?.setExtraBreakpoints([], OWNER); },
      resized: () => draw(S()?.state ?? last),
      state: () => ({ breaks: menu.breaks() }),
    };
  },
};
