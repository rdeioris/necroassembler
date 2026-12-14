// The Atari 2600's sound (web/a26-view.js decodes it): the TIA's two channels, each with its AUDC
// mode by name, AUDF and the clock it divides to, AUDV as a bar, its output and its counters (the
// divider, the prescaler and the polynomial counters); silent channels are dimmed. As the other
// machines' sound windows do, it plays the timeline's selection (or the visible range) or from
// the cursor, once or looping, and saves it as a WAV file, through the shared audio
// (web/audio.js, at the rate the machine's description gives: 31,399 Hz). "break on" offers the
// sound registers' writes (A26.soundBreakMenu), this window's, kept in its layout. It is drawn
// only while it can be seen.

import { A26, audioHtml } from "../a26-view.js";
import { bindBreakMenu } from "../md-view.js";
import { controlsHtml, bindControls } from "../sound-controls.js";

const OWNER = "a26-audio";

export default {
  kind: "a26-audio",
  title: "TIA sound",
  multi: false,
  modes: ["a26"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="snd-win">${controlsHtml(A26.soundBreakMenu)}<div class="snd-body"></div></div>`;
    const S = () => ctx.session();
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu(root.querySelector(".snd-break"), A26.soundBreakMenu, ctx.state.breaks, apply, ctx.signal);
    const stop = bindControls(root, ctx, S, "a26");
    const body = root.querySelector(".snd-body");
    let last = null;
    function draw(s) {
      if (!s?.audio) return;
      last = s;
      if (root.offsetParent === null) return;
      body.innerHTML = audioHtml(s.audio) + (s.audiofull ? `<div class="t-dim">audio log full: later sound isn't kept</div>` : "");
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
