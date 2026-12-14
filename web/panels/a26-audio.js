// The Atari 2600's sound (web/a26-view.js decodes it): the TIA's two channels, each with its AUDC
// mode by name, AUDF and the clock it divides to, AUDV as a bar, its output and its counters (the
// divider, the prescaler and the polynomial counters); silent channels are dimmed. As the other
// machines' sound windows do, it plays the timeline's selection (or the visible range) or from
// the cursor, once or looping, and saves it as a WAV file, through the shared audio
// (web/audio.js, at the rate the machine's description gives: 31,399 Hz). "break on" offers the
// sound registers' writes (A26.soundBreakMenu), this window's, kept in its layout. It is drawn
// only while it can be seen.

import { A26, audioHtml } from "../a26-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";
import { saveWav } from "../audio.js";

const OWNER = "a26-audio";

/** The play controls every 6502 machine's sound window has: ▶, ▶|, ■, loop, WAV (`.snd-wav`)
 *  and the "break on" menu `menu` (in `.snd-break`). */
export const controlsHtml = (menu) => `<div class="dbg-row"><button class="snd-play" title="Play the timeline's selection (Shift+drag on the timeline), or its visible range">▶</button>`
  + `<button class="snd-playcur" title="Play from the cursor to the furthest cycle reached">▶|</button>`
  + `<button class="snd-stop" title="Stop playing">■</button>`
  + ` <label class="t-check" title="Play it again and again until stopped"><input type="checkbox" class="snd-loop"> loop</label>`
  + ` <button class="snd-wav" title="Save the selection (or the visible range) as a WAV file">WAV</button>`
  + (menu ? ` <span class="snd-break"><span class="t-dim">break on</span> ${breakMenuHtml(menu)}</span>` : "") + `</div>`;

/** Wires the controls of controlsHtml inside `root` for the session `S()`; `name` starts the WAV
 *  file's name. Returns `stop()`, which stops what this window plays. */
export function bindControls(root, ctx, S, name) {
  const $ = (sel) => root.querySelector(sel);
  const on = (sel, fn) => $(sel).addEventListener("click", fn, { signal: ctx.signal });
  let playing = null;
  const stop = () => {
    const sess = S();
    if (playing && sess?.playback === playing) sess.playback = null;
    else playing?.p?.stop();
    playing = null;
  };
  function play(which) {
    const sess = S();
    if (!sess?.audioRange(which)) return;
    stop();
    playing = sess.play(which, root.ownerDocument.defaultView, { loop: $(".snd-loop").checked });
  }
  on(".snd-play", () => play("view"));
  on(".snd-playcur", () => play("cursor"));
  on(".snd-stop", stop);
  on(".snd-wav", () => {
    const sess = S(), range = sess?.audioRange("view");
    if (!range || !sess.sampling) return;
    const samples = sess.dbg.audio(range[0], range[1]);
    if (!samples.length) return ctx.app?.toast("No sound recorded there yet");
    saveWav(root.ownerDocument.defaultView, samples, sess.sampling.rate, `${name}-${range[0]}-${range[1]}.wav`);
  });
  return stop;
}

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
