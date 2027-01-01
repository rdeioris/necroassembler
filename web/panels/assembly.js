// The assembly a Ghoul program was compiled to, read-only: while debugging, the lines the machine is
// at and the breakpoints are tinted as they are in the source. A click on a line goes to the Ghoul
// line it comes from. The page (web/app.js) opens it with a Ghoul program and closes it with others.

export default {
  kind: "assembly",
  title: "Assembly",
  multi: false,
  // only with a Ghoul program, and beside the output while editing but under the machine while debugging
  ghoul: true,
  perMode: true,
  modes: ["edit", "psx", "md", "neogeo", "amiga", "nes", "a26", "apple2", "c64"],
  mount(root, ctx) {
    root.innerHTML = `<div class="asm-note" hidden></div><div class="asm-view"></div>`;
    const note = root.querySelector(".asm-note"), view = root.querySelector(".asm-view");
    let tinted = [], shown = null;

    function draw() {
      const { html, error } = ctx.app.assembly();
      note.hidden = !error;
      note.textContent = error;
      view.classList.toggle("stale", !!error);
      if (html === shown) return;
      shown = html;
      tinted = [];
      // a line is an element of its own, so a tint is its class
      view.innerHTML = html.split("\n").map((l) => `<div${/^\s*<span class="hl-directive">\.srcline/.test(l) ? ' class="srcline"' : ""}>${l || " "}</div>`).join("");
      tint();
    }

    function tint(reveal = false) {
      for (const [el, cls] of tinted) el.classList.remove(cls);
      const S = ctx.session();
      const bars = S?.source && S.state ? [...S.asmBreakpoints.map((l) => [l, "dbg-bp"]), ...S.asmLines(S.state)] : [];
      tinted = bars.map(([line, cls]) => [view.children[line - 1], cls]).filter(([el]) => el);
      for (const [el, cls] of tinted) el.classList.add(cls);
      const at = reveal && view.children[S.asmLine(S.state) - 1];
      if (!at) return;
      const y = at.offsetTop, h = root.clientHeight;
      if (y < root.scrollTop || y + at.offsetHeight > root.scrollTop + h) root.scrollTop = Math.max(0, y - h / 3);
    }

    view.addEventListener("click", (e) => {
      const line = [...view.children].indexOf(e.target.closest(".asm-view > div")) + 1;
      if (line) ctx.app.showOrigin(line);
    });
    ctx.on("assembled", draw);
    ctx.on("breakpoints", () => tint());
    ctx.on("refresh", ({ light }) => tint(!light));
    ctx.on("closed", () => tint());
    draw();
    if (ctx.session()?.state) tint(true);
    return { state: () => ({}) };
  },
};
