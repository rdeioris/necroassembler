// The C64's SID (web/c64-view.js decodes it): each voice's frequency and note, pulse width,
// waveform, gate, sync, ring and test, its envelope's phase and level as a bar and its ADSR;
// silent voices are dimmed; then the filter (mode, cutoff, resonance, which voices go through it)
// and the volume, OSC3 and ENV3, and the registers as written. As the other machines' sound
// windows do, it plays the timeline's selection (or the visible range) or from the cursor, once
// or looping, and saves it as a WAV file (web/sound-controls.js, at the rate the machine's
// description gives: 44,784 Hz). "break on" offers the SID's breakpoints (C64.soundBreakMenu),
// this window's, kept in its layout. It is drawn only while it can be seen.

import { C64, sidHtml } from "../c64-view.js";
import { bindBreakMenu } from "../md-view.js";
import { controlsHtml, bindControls } from "../sound-controls.js";

const OWNER = "c64-sid";

export default {
  kind: "c64-sid",
  title: "SID",
  multi: false,
  modes: ["c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="snd-win">${controlsHtml(C64.soundBreakMenu)}<div class="snd-body"></div></div>`;
    const S = () => ctx.session();
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu(root.querySelector(".snd-break"), C64.soundBreakMenu, ctx.state.breaks, apply, ctx.signal);
    const stop = bindControls(root, ctx, S, "c64");
    const body = root.querySelector(".snd-body");
    let last = null;
    function draw(s) {
      if (!s?.sid) return;
      last = s;
      if (root.offsetParent === null) return;
      body.innerHTML = sidHtml(s.sid) + (s.audiofull ? `<div class="t-dim">audio log full: later sound isn't kept</div>` : "");
    }
    ctx.on("refresh", ({ s }) => draw(s));
    apply();
    draw(S()?.state);
    return {
      unmount() { stop(); S()?.setExtraBreakpoints([], OWNER); },
      resized: () => draw(S()?.state ?? last),
      state: () => ({ breaks: menu.breaks() }),
    };
  },
};
