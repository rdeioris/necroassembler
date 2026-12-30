// The source editor: a transparent textarea over its coloured copy (the page colours it with
// web/tools/highlight.js), and the debugger's tints behind the lines it is at. There is one, and
// it can't be closed: the page needs its source.

export default {
  kind: "editor",
  title: "Source",
  multi: false,
  closable: false,
  modes: ["edit", "psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root) {
    root.innerHTML = `<div id="editor"><div id="dbglines"></div><pre id="srchl" aria-hidden="true"></pre>`
      + `<textarea id="src" spellcheck="false" wrap="off" aria-label="Source"></textarea></div>`;
    const ta = root.querySelector("#src"), hl = root.querySelector("#srchl"), lines = root.querySelector("#dbglines");
    let bars = [];
    const metrics = () => {
      const cs = root.ownerDocument.defaultView.getComputedStyle(ta);
      return { lh: parseFloat(cs.lineHeight) || 20, top: parseFloat(cs.paddingTop) || 0 };
    };
    function drawBars() {
      const { lh, top } = metrics();
      lines.innerHTML = bars
        .map(([line, cls]) => `<div class="${cls}" style="top:${top + (line - 1) * lh - ta.scrollTop}px;height:${lh}px"></div>`)
        .join("");
    }
    ta.addEventListener("scroll", () => {
      hl.scrollTop = ta.scrollTop;
      hl.scrollLeft = ta.scrollLeft;
      if (bars.length) drawBars();
    });
    return {
      ta, hl,
      /** The tints behind the text: [[line, class]]. */
      setBars(list) { bars = list; drawBars(); },
      /** Scrolls `line` into view, a third of the way down, if it isn't. */
      reveal(line) {
        const { lh, top } = metrics(), y = top + (line - 1) * lh;
        if (y >= ta.scrollTop && y + lh <= ta.scrollTop + ta.clientHeight) return;
        ta.scrollTop = Math.max(0, y - ta.clientHeight / 3);
        hl.scrollTop = ta.scrollTop;
        drawBars();
      },
      caretLine: () => ta.value.slice(0, ta.selectionStart).split("\n").length,
      setReadOnly(on) { ta.readOnly = on; },
      resized: () => { if (bars.length) drawBars(); },
      state: () => ({}),
    };
  },
};
