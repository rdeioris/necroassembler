// The assembler's output: the status line, Hex or Listing, the project files, the diagnostics and
// the hex dump or listing. The page (web/app.js) fills it in; there is one, and it can't be closed.

export default {
  kind: "output",
  title: "Output",
  multi: false,
  closable: false,
  modes: ["edit", "psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root) {
    root.innerHTML = `<div id="right"><div id="status">loading…</div>`
      + `<div id="outbar"><button id="viewhex" class="on">Hex</button>`
      + `<button id="viewlist" title="Address, bytes and cycles of every line; select lines in the editor to add their cycles up">Listing</button>`
      + `<span id="selcycles"></span></div><div id="files"></div><ul id="diags"></ul><pre id="out"></pre></div>`;
    return { $: (id) => root.querySelector("#" + id), state: () => ({}) };
  },
};
