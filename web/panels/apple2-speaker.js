// The Apple II's speaker (web/apple2-view.js decodes it): the cone's level and the filtered
// output, the toggles in this frame and the last, and the last toggle's cycle. As the other
// machines' sound windows do, it plays the timeline's selection (or the visible range) or from
// the cursor, once or looping, and saves it as a WAV file (web/sound-controls.js, at the rate the
// machine's description gives: 44,370 Hz). "break on" offers the speaker's toggle
// (APPLE2.soundBreakMenu), this window's, kept in its layout. It is drawn only while it can be seen.

import { APPLE2, speakerLines } from "../apple2-view.js";
import { bindBreakMenu } from "../md-view.js";
import { controlsHtml, bindControls } from "../sound-controls.js";

const OWNER = "apple2-speaker";

export default {
  kind: "apple2-speaker",
  title: "Speaker",
  multi: false,
  modes: ["apple2"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="snd-win">${controlsHtml(APPLE2.soundBreakMenu)}<pre class="snd-body"></pre></div>`;
    const S = () => ctx.session();
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu(root.querySelector(".snd-break"), APPLE2.soundBreakMenu, ctx.state.breaks, apply, ctx.signal);
    const stop = bindControls(root, ctx, S, "apple2");
    const body = root.querySelector(".snd-body");
    let last = null;
    function draw(s) {
      if (!s?.speaker) return;
      last = s;
      if (root.offsetParent === null) return;
      body.textContent = speakerLines(s.speaker).join("\n") + (s.audiofull ? "\naudio log full: later sound isn't kept" : "");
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
