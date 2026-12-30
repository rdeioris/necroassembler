// The Master System's and the Game Gear's sound (web/sms-view.js decodes it): the audio control
// register $F2, the PSG's three tones and noise (period, Hz, volume, and the Game Gear's pan) and,
// with the FM unit, the YM2413's nine channels (or six and the rhythm section): instrument, note
// and Hz, volume, key and sustain, each operator's envelope phase and level, and the user
// instrument decoded. Silent channels are dimmed. As the Mega Drive's Sound window does, it plays
// the timeline's selection (or the visible range) or from the cursor, once or looping, and saves it
// as a WAV file, through the shared audio (web/audio.js) at the run's rate (the state's
// `audiorate`: 49,716 Hz NTSC, 49,262 Hz PAL). "break on" offers the YM2413's key on
// (SMS.soundBreakMenu), this window's, kept in its layout. It is drawn only while it can be seen.
// Nothing here is the playground's own, so the VS Code panel can mount it.

import { SMS, soundHtml } from "../sms-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";
import { saveWav } from "../audio.js";

const OWNER = "sms-sound";

export const controlsHtml = `<div class="dbg-row"><button id="dbgsndplay" title="Play the timeline's selection (Shift+drag on the timeline), or its visible range">▶</button>`
  + `<button id="dbgsndplaycur" title="Play from the cursor to the furthest cycle reached">▶|</button>`
  + `<button id="dbgsndstop" title="Stop playing">■</button>`
  + ` <label class="t-check" title="Play it again and again until stopped"><input type="checkbox" id="dbgsndloop"> loop</label>`
  + ` <button id="dbgsndwav" class="md-wav" title="Save the selection (or the visible range) as a WAV file">WAV</button>`
  + ` <span id="dbgsndbreak" class="md-break"><span class="t-dim">break on</span> ${breakMenuHtml(SMS.soundBreakMenu)}</span></div>`;

export default {
  kind: "sms-sound",
  title: "Sound",
  multi: false,
  modes: ["sms"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div id="dbgsound">${controlsHtml}<div id="dbgsndbody"></div></div>`;
    const $ = (id) => root.querySelector("#" + id);
    const S = () => ctx.session();
    const on = (id, fn) => $(id).addEventListener("click", fn, { signal: ctx.signal });
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu($("dbgsndbreak"), SMS.soundBreakMenu, ctx.state.breaks, apply, ctx.signal);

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
      saveWav(root.ownerDocument.defaultView, samples, sess.sampling.rate, `sms-${range[0]}-${range[1]}.wav`);
    });

    const body = $("dbgsndbody");
    let last = null;
    function draw(s) {
      if (!s?.sound) return;
      last = s;
      if (root.offsetParent === null) return;
      body.innerHTML = soundHtml(s.sound, s.options?.model === "gg")
        + `<div class="t-dim">audio ${s.audiorate ?? S()?.sampling?.rate} Hz, a sample every 72 T-states</div>`
        + (s.audiofull ? `<div class="t-dim">audio log full: later sound isn't kept</div>` : "");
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
