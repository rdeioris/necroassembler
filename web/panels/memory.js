// A memory window: 256 bytes of one of the machine's spaces from an address, as hex and ASCII,
// read again on every refresh. More than one can be open; the SPU window's sound RAM strip opens
// one at the place clicked. Addresses have the machine's digits (its description's addressDigits:
// the 6502 machines' 4, more where a space is bigger), 8 by default.

import { dumpLines, hexAddress, esc } from "../debugger.js";

export default {
  kind: "memory",
  title: "Memory",
  multi: true,
  modes: ["psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    const desc = ctx.session()?.desc;
    if (!desc) {
      root.innerHTML = `<p class="t-dim">Not debugging.</p>`;
      return { state: () => ctx.state };
    }
    const digits = desc.addressDigits ?? 8;
    const asHex = (a) => (typeof a === "number" ? hexAddress(a, digits) : a);
    root.innerHTML = `<div class="dbg-row"><select class="mem-space" aria-label="Memory space"></select>`
      + `<input class="mem-addr" type="text" size="9" aria-label="Address"></div><pre class="dbg-pre mem-dump"></pre>`;
    const space = root.querySelector(".mem-space"), addr = root.querySelector(".mem-addr"), dump = root.querySelector(".mem-dump");
    space.innerHTML = desc.spaces.map((sp) => `<option value="${esc(sp)}">${esc(desc.labels?.[sp] ?? sp)}</option>`).join("");
    if (desc.spaces.includes(ctx.state.space)) space.value = ctx.state.space;
    addr.value = ctx.state.addr !== undefined ? asHex(ctx.state.addr) : desc.spaceAddress(space.value);

    function draw() {
      const dbg = ctx.session()?.dbg;
      if (!dbg) return;
      const a = (parseInt(addr.value, 16) || 0) >>> 0;
      dump.textContent = dumpLines(a, dbg.memory(a, 256, space.value), digits).join("\n");
      ctx.setTitle(`Memory · ${space.value} ${hexAddress(a, digits)}`);
    }
    addr.addEventListener("change", draw);
    space.addEventListener("change", () => {
      addr.value = desc.spaceAddress(space.value);
      draw();
    });
    ctx.on("refresh", draw);
    draw();
    return {
      show(st) {
        if (desc.spaces.includes(st.space)) space.value = st.space;
        if (st.addr !== undefined) addr.value = asHex(st.addr);
        draw();
      },
      state: () => ({ space: space.value, addr: addr.value }),
    };
  },
};
