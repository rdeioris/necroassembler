// The keyboard of a machine that has one (the Apple II's, the C64's): while the program runs and
// this window's box has the focus (a click on it gives it), the keys pressed are typed into the
// machine as its description's keyOf makes them (web/app.js sends them through the session's
// typeKeys, one input a frame). Under the box, what the machine's keyboard holds now
// (desc.keyboardLines). Any element with the class `dbg-keys` takes keys the same way: the
// machines' picture does.

export default {
  kind: "keyboard",
  title: "Keyboard",
  multi: false,
  modes: ["apple2", "c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="dbg-keys dbg-keybox" tabindex="0" title="While the program runs, keys typed here go to the machine">`
      + `click here, then type while the program runs</div><pre class="dbg-pre dbg-keystate"></pre>`;
    const box = root.querySelector(".dbg-keybox"), out = root.querySelector(".dbg-keystate");
    const draw = (s) => {
      const desc = ctx.session()?.desc;
      out.textContent = s && desc?.keyboardLines ? desc.keyboardLines(s).join("\n") : "";
    };
    const label = () => {
      const S = ctx.session();
      box.textContent = !S ? "Not debugging."
        : root.ownerDocument.activeElement === box
          ? (S.running ? "typing into the machine…" : "Run (F5), then type") : "click here, then type while the program runs";
    };
    box.addEventListener("focus", label, { signal: ctx.signal });
    box.addEventListener("blur", label, { signal: ctx.signal });
    ctx.on("running", label);
    ctx.on("refresh", ({ s }) => draw(s));
    label();
    draw(ctx.session()?.state);
    return { state: () => ({}) };
  },
};
