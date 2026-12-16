// The play controls of the 6502 machines' sound windows (web/panels/nes-apu.js, a26-audio.js,
// apple2-speaker.js, c64-sid.js): play the timeline's selection (or the visible range) or from the
// cursor, once or looping, stop, and save it as a WAV file, through the session and the shared
// audio (web/audio.js), with the window's "break on" menu beside them.

import { breakMenuHtml } from "./md-view.js";
import { saveWav } from "./audio.js";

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
