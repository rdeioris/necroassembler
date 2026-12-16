// The Mega Drive's sound chips (web/md-view.js decodes them): the YM2612's LFO, timers with their
// counters, channel 3's mode, the DAC and busy; its six channels (the algorithm as a diagram,
// feedback, pan, note and Hz, AMS and FMS, each operator's key, envelope phase and level) and the
// DAC; the PSG's three tones and noise. Silent channels and operators are dimmed. As the
// PlayStation's SPU window does, it plays the timeline's selection (or the visible range) or from
// the cursor, once or looping, and saves it as a WAV file, through the shared audio (web/audio.js,
// at the rate the machine's description gives: 53,267 Hz); while it plays, the session's
// `playback` gives the timeline its playhead. "break on" offers the YM2612's breakpoints
// (MD.soundBreakMenu), this window's, kept in its layout. It is drawn only while it can be seen.
// Nothing here is the playground's own, so the VS Code panel can mount it.

import { MD, soundHtml, breakMenuHtml, bindBreakMenu } from "../md-view.js";
import { saveWav } from "../audio.js";

const OWNER = "md-sound";

/** The controls: ▶, ▶|, ■, loop, WAV (`.md-wav`, hidden where files can't be saved) and "break
 *  on" (`.md-break`). */
export const controlsHtml = `<div class="dbg-row"><button id="dbgsndplay" title="Play the timeline's selection (Shift+drag on the timeline), or its visible range">▶</button>`
  + `<button id="dbgsndplaycur" title="Play from the cursor to the furthest cycle reached">▶|</button>`
  + `<button id="dbgsndstop" title="Stop playing">■</button>`
  + ` <label class="t-check" title="Play it again and again until stopped"><input type="checkbox" id="dbgsndloop"> loop</label>`
  + ` <button id="dbgsndwav" class="md-wav" title="Save the selection (or the visible range) as a WAV file">WAV</button>`
  + ` <span id="dbgsndbreak" class="md-break"><span class="t-dim">break on</span> ${breakMenuHtml(MD.soundBreakMenu)}</span></div>`;

export default {
  kind: "md-sound",
  title: "Sound",
  multi: false,
  modes: ["md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div id="dbgsound">${controlsHtml}<div id="dbgsndbody"></div></div>`;
    const $ = (id) => root.querySelector("#" + id);
    const S = () => ctx.session();
    const on = (id, fn) => $(id).addEventListener("click", fn, { signal: ctx.signal });
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu($("dbgsndbreak"), MD.soundBreakMenu, ctx.state.breaks, apply, ctx.signal);

    // the sound this window plays (the session's playback while it lasts)
    let playing = null;
    const stop = () => {
      const sess = S();
      if (playing && sess?.playback === playing) sess.playback = null;
      else playing?.p.stop();
      playing = null;
    };
    on("dbgsndplay", () => play("view"));
    on("dbgsndplaycur", () => play("cursor"));
    on("dbgsndstop", stop);
    function play(which) {
      const sess = S();
      if (!sess?.audioRange(which)) return;
      stop();
      playing = sess.play(which, root.ownerDocument.defaultView, { loop: $("dbgsndloop").checked });
    }
    on("dbgsndwav", () => {
      const sess = S(), range = sess?.audioRange("view");
      if (!range || !sess.sampling) return;
      const samples = sess.dbg.audio(range[0], range[1]);
      if (!samples.length) return ctx.app?.toast("No sound recorded there yet");
      saveWav(root.ownerDocument.defaultView, samples, sess.sampling.rate, `md-${range[0]}-${range[1]}.wav`);
    });

    const body = $("dbgsndbody");
    let last = null;
    function draw(s) {
      if (!s?.sound) return;
      last = s;
      if (root.offsetParent === null) return;
      body.innerHTML = soundHtml(s.sound, S()?.sampling?.rate)
        + (s.audiofull ? `<div class="t-dim">audio log full (about 8 minutes): later sound isn't kept</div>` : "");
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
