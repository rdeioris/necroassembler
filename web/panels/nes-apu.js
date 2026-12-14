// The NES's APU (web/nes-view.js decodes it): the frame counter and $4015, then each channel (the
// two pulses, the triangle, the noise and the DMC) with what sets its tone, its note and Hz, the
// length counter, the envelope, linear counter or output level as a bar, the sweep and the DMC's
// sample; silent channels are dimmed; the registers as last written under them. As the Mega
// Drive's Sound window does, it plays the timeline's selection (or the visible range) or from the
// cursor, once or looping, and saves it as a WAV file, through the shared controls
// (web/sound-controls.js) and audio (web/audio.js, at the rate the machine's description gives:
// 44,744 Hz); while it plays, the session's `playback`
// gives the timeline its playhead. "break on" offers the APU's breakpoints (NES.soundBreakMenu),
// this window's, kept in its layout. It is drawn only while it can be seen.

import { NES, apuHtml } from "../nes-view.js";
import { bindBreakMenu } from "../md-view.js";
import { controlsHtml, bindControls } from "../sound-controls.js";

const OWNER = "nes-apu";

export default {
  kind: "nes-apu",
  title: "APU",
  multi: false,
  modes: ["nes"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="nes-apu">${controlsHtml(NES.soundBreakMenu)}<div class="apu-body"></div></div>`;
    const $ = (sel) => root.querySelector(sel);
    const S = () => ctx.session();
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu($(".snd-break"), NES.soundBreakMenu, ctx.state.breaks, apply, ctx.signal);
    // ▶, ▶|, ■, loop and WAV, as every 6502 machine's sound window has them (web/sound-controls.js)
    const stop = bindControls(root, ctx, S, "nes");

    const body = $(".apu-body");
    let last = null;
    function draw(s) {
      if (!s?.apu) return;
      last = s;
      if (root.offsetParent === null) return;
      body.innerHTML = apuHtml(s.apu) + (s.audiofull ? `<div class="t-dim">audio log full: later sound isn't kept</div>` : "");
    }
    ctx.on("refresh", ({ s }) => draw(s));
    apply();
    draw(S()?.state);
    return {
      unmount() {
        stop();
        S()?.setExtraBreakpoints([], OWNER);
      },
      resized: () => draw(S()?.state ?? last),
      state: () => ({ breaks: menu.breaks() }),
    };
  },
};
