// The NES's APU (web/nes-view.js decodes it): the frame counter and $4015, then each channel (the
// two pulses, the triangle, the noise and the DMC) with what sets its tone, its note and Hz, the
// length counter, the envelope, linear counter or output level as a bar, the sweep and the DMC's
// sample; silent channels are dimmed; the registers as last written under them. As the Mega
// Drive's Sound window does, it plays the timeline's selection (or the visible range) or from the
// cursor, once or looping, and saves it as a WAV file, through the shared audio (web/audio.js, at
// the rate the machine's description gives: 44,744 Hz); while it plays, the session's `playback`
// gives the timeline its playhead. "break on" offers the APU's breakpoints (NES.soundBreakMenu),
// this window's, kept in its layout. It is drawn only while it can be seen.

import { NES, apuHtml } from "../nes-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";
import { saveWav } from "../audio.js";

const OWNER = "nes-apu";

/** The controls: ▶, ▶|, ■, loop, WAV (`.nes-wav`) and "break on" (`.nes-break`). */
export const controlsHtml = `<div class="dbg-row"><button class="apu-play" title="Play the timeline's selection (Shift+drag on the timeline), or its visible range">▶</button>`
  + `<button class="apu-playcur" title="Play from the cursor to the furthest cycle reached">▶|</button>`
  + `<button class="apu-stop" title="Stop playing">■</button>`
  + ` <label class="t-check" title="Play it again and again until stopped"><input type="checkbox" class="apu-loop"> loop</label>`
  + ` <button class="apu-wav nes-wav" title="Save the selection (or the visible range) as a WAV file">WAV</button>`
  + ` <span class="nes-break"><span class="t-dim">break on</span> ${breakMenuHtml(NES.soundBreakMenu)}</span></div>`;

export default {
  kind: "nes-apu",
  title: "APU",
  multi: false,
  modes: ["nes"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="nes-apu">${controlsHtml}<div class="apu-body"></div></div>`;
    const $ = (sel) => root.querySelector(sel);
    const S = () => ctx.session();
    const on = (sel, fn) => $(sel).addEventListener("click", fn, { signal: ctx.signal });
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu($(".nes-break"), NES.soundBreakMenu, ctx.state.breaks, apply, ctx.signal);

    // the sound this window plays (the session's playback while it lasts)
    let playing = null;
    const stop = () => {
      const sess = S();
      if (playing && sess?.playback === playing) sess.playback = null;
      else playing?.p.stop();
      playing = null;
    };
    function play(which) {
      const sess = S();
      if (!sess?.audioRange(which)) return;
      stop();
      playing = sess.play(which, root.ownerDocument.defaultView, { loop: $(".apu-loop").checked });
    }
    on(".apu-play", () => play("view"));
    on(".apu-playcur", () => play("cursor"));
    on(".apu-stop", stop);
    on(".apu-wav", () => {
      const sess = S(), range = sess?.audioRange("view");
      if (!range || !sess.sampling) return;
      const samples = sess.dbg.audio(range[0], range[1]);
      if (!samples.length) return ctx.app?.toast("No sound recorded there yet");
      saveWav(root.ownerDocument.defaultView, samples, sess.sampling.rate, `nes-${range[0]}-${range[1]}.wav`);
    });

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
