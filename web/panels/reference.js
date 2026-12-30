// The hardware reference (docs/reference, copied to web/reference by tools/docs/build.mjs) in a
// window: a document picker, a filter over its tables, and the row of a word looked up from the
// editor lit up with the rows that continue its instruction.

import { render as renderMarkdown } from "../tools/markdown.js";
import { findRow } from "../tools/refsearch.js";

export default {
  kind: "reference",
  title: "Reference",
  multi: true,
  modes: ["edit", "psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root, ctx) {
    root.classList.add("padded");
    const doc = root.ownerDocument, win = doc.defaultView;
    const optionOf = (value, text) => { const o = doc.createElement("option"); o.value = value; o.textContent = text; return o; };
    const bar = doc.createElement("div");
    bar.className = "ref-bar";
    const pick = doc.createElement("select");
    pick.setAttribute("aria-label", "Document");
    const find = doc.createElement("input");
    find.type = "text";
    find.placeholder = "Find an instruction or register…";
    const count = doc.createElement("span");
    count.className = "t-dim";
    bar.append(pick, find, count);
    const page = doc.createElement("article");
    page.className = "ref";
    root.replaceChildren(bar, page);
    let current = ctx.state.doc ?? null, where = {}, index = null;

    const jump = (id) => {
      const el = id && page.querySelector("#" + win.CSS.escape(id));
      if (el) el.scrollIntoView(); else root.scrollTop = 0;
    };
    async function show(name, section) {
      current = name;
      pick.value = name;
      ctx.setTitle(`Reference · ${name}`);
      const text = await fetch(`reference/${name}.md`).then((r) => (r.ok ? r.text() : null)).catch(() => null);
      page.innerHTML = text ? renderMarkdown(text) : `<p>reference/${name}.md is missing.</p>`;
      filter();
      jump(section);
    }
    // Rows without an instruction name continue the instruction above, so they show and hide with it.
    function filter() {
      const q = find.value.trim().toLowerCase();
      let hits = 0;
      for (const table of page.querySelectorAll("table")) {
        let group = [], any = false, visible = 0;
        const close = () => {
          for (const r of group) r.classList.toggle("hidden", !!q && !any);
          if (any || !q) visible += group.length;
          group = [];
          any = false;
        };
        for (const row of table.tBodies[0].rows) {
          if (row.cells[0].textContent.trim()) close();
          const hit = !!q && row.textContent.toLowerCase().includes(q);
          row.classList.toggle("hit", hit);
          if (hit) { any = true; hits++; }
          group.push(row);
        }
        close();
        table.classList.toggle("hidden", !visible);
      }
      count.textContent = q ? `${hits} matching row${hits === 1 ? "" : "s"}` : "";
      if (q) page.querySelector("tr.hit")?.scrollIntoView({ block: "center" });
    }
    pick.onchange = () => show(pick.value);
    find.oninput = filter;
    page.onclick = (e) => {
      const a = e.target.closest("a");
      const href = a?.getAttribute("href") || "";
      if (href.startsWith("#")) { e.preventDefault(); jump(href.slice(1)); }
      else if (/^[\w-]+\.md(#.*)?$/.test(href)) { e.preventDefault(); const [f, s] = href.split("#"); show(f.slice(0, -3), s); }
    };
    // The row for a word of the source: its whole instruction (the rows below without a name) lights up.
    function locate(w) {
      for (const r of page.querySelectorAll("tr.hit")) r.classList.remove("hit");
      const rows = [...page.querySelectorAll("table")].flatMap((t) => [...t.tBodies[0].rows]);
      const head = where.section && page.querySelector("#" + win.CSS.escape(where.section));
      const from = head ? rows.findIndex((r) => head.compareDocumentPosition(r) & win.Node.DOCUMENT_POSITION_FOLLOWING) : 0;
      const i = findRow(w, rows.map((r) => [r.cells[0]?.textContent || "", r.cells[1]?.textContent || ""]), Math.max(0, from));
      if (i < 0) { find.value = w; filter(); return; }
      let j = i;
      while (j > 0 && !rows[j].cells[0].textContent.trim()) j--;
      rows[j].classList.add("hit");
      for (let k = j + 1; k < rows.length && rows[k].parentNode === rows[j].parentNode && !rows[k].cells[0].textContent.trim(); k++) rows[k].classList.add("hit");
      rows[i].scrollIntoView({ block: "center" });
      count.textContent = w;
    }

    const ready = (async () => {
      index = await ctx.app.referenceIndex();
      if (!index) { page.textContent = "The reference has not been built: run node tools/docs/build.mjs."; return false; }
      for (const [name, title] of Object.entries(index.titles)) pick.append(optionOf(name, `${name} — ${title}`));
      where = index.targets[ctx.app.target()] || { doc: Object.keys(index.titles)[0] };
      await show(current ?? where.doc, current ? undefined : where.section);
      if (ctx.state.word) locate(ctx.state.word);
      find.focus({ preventScroll: true });
      return true;
    })();

    return {
      /** Looks `word` up in the current target's document. */
      show(state) {
        ready.then(async (ok) => {
          if (!ok || !state.word) return;
          // the target may have changed since this window opened
          const now = index.targets[ctx.app.target()] || { doc: Object.keys(index.titles)[0] };
          if (now.doc !== where.doc || now.section !== where.section) { where = now; await show(where.doc, where.section); }
          else if (current !== where.doc) await show(where.doc, where.section);
          locate(state.word);
        });
      },
      state: () => ({ doc: current }),
    };
  },
};
