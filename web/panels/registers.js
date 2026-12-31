// The CPU window: what the machine's description (web/psx-view.js PSX, web/md-view.js MD,
// web/neogeo-view.js NEOGEO, web/nes-view.js NES) shows of its CPU, its registers (changed ones lit) and the system, on
// every refresh.

export default {
  kind: "registers",
  title: "CPU",
  multi: false,
  modes: ["psx", "md", "amiga", "sms", "neogeo", "nes", "a26", "apple2", "c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    const S = ctx.session();
    if (!S) {
      root.innerHTML = `<p class="t-dim">Not debugging.</p>`;
      return { state: () => ({}) };
    }
    ctx.setTitle(S.desc.cpu);
    const draw = (s, prev) => {
      const sess = ctx.session();
      if (sess && s) root.innerHTML = sess.desc.cpuSections(s, prev).map((x) => `<h3>${x.title}</h3>${x.html}`).join("");
    };
    ctx.on("refresh", ({ s, prev }) => draw(s, prev));
    draw(S.state, null);
    return { state: () => ({}) };
  },
};
