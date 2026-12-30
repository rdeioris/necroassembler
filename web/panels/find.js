// The search: an event kind (the machine's list), text to find, previous and next. A search that
// stops after its budget says where (in the Status window), and searching again goes on from there.

import { esc } from "../debugger.js";

export default {
  kind: "find",
  title: "Find",
  multi: false,
  modes: ["psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="dbg-row"><select class="find-kind" aria-label="Event kind"></select>`
      + `<input class="find-query" type="text" placeholder="text to find (Enter: next, Shift+Enter: previous)">`
      + `<button class="find-prev" title="Previous match">◀</button><button class="find-next" title="Next match">▶</button></div>`;
    const kind = root.querySelector(".find-kind"), query = root.querySelector(".find-query");
    const kinds = ctx.session()?.desc.kinds ?? [["", "any event"]];
    kind.innerHTML = kinds.map(([k, label]) => `<option value="${esc(k)}">${esc(label)}</option>`).join("");
    if (kinds.some(([k]) => k === ctx.state.kind)) kind.value = ctx.state.kind;
    query.value = ctx.state.query ?? "";
    const find = (forward) => ctx.session()?.find(kind.value, query.value, forward);
    root.querySelector(".find-prev").onclick = () => find(false);
    root.querySelector(".find-next").onclick = () => find(true);
    query.addEventListener("keydown", (e) => { if (e.key === "Enter") find(!e.shiftKey); });
    return { state: () => ({ kind: kind.value, query: query.value }) };
  },
};
