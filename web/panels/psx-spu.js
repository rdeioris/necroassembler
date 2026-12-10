// The PlayStation's SPU (web/spu-view.js draws it): its registers, sound RAM as a strip, the 24
// voices, playing the timeline's selection (or visible range) or from the cursor, looping it, saving
// it as a WAV file, and breaking on SPU events. While it plays, the session's `playback` gives the
// timeline its playhead. A click on
// the strip opens a memory window at that place in sound RAM. It is drawn only while it can be
// seen (drawing copies all of sound RAM). The VS Code Machine panel builds its SPU tab from
// `html`, without the breakpoints (`.spu-break`) and the WAV button (`.spu-wav`).

import { mountSpuView, playSamples, wavOf, SAMPLE_CYCLES } from "../spu-view.js";

/** CPU cycles per second of sound. */
const RATE_CYCLES = 44100 * SAMPLE_CYCLES;

export const html = `<pre id="dbgspuhead"></pre>`
  + `<div class="dbg-row"><button id="dbgspuplay" title="Play the timeline's selection (Shift+drag on the timeline), or its visible range">▶</button>`
  + `<button id="dbgspuplaycur" title="Play from the cursor to the furthest cycle reached">▶|</button>`
  + `<button id="dbgspustop" title="Stop playing">■</button>`
  + ` <label class="t-check" title="Play it again and again until stopped"><input type="checkbox" id="dbgspuloop"> loop</label>`
  + ` <button id="dbgspuwav" class="spu-wav" title="Save the selection (or the visible range) as a WAV file">WAV</button>`
  + `<span class="spu-break"><span class="t-dim">break on</span>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpspuirq"> SPU IRQ</label>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpkeyon"> key on</label>`
  + ` <label class="t-check"><input type="checkbox" id="dbgbpvoiceend"> loop end</label></span></div>`
  + `<canvas id="dbgspustrip" width="512" height="16"></canvas><div id="dbgspulegend"></div>`
  + `<table id="dbgspuvoices"></table>`;

export default {
  kind: "psx-spu",
  title: "SPU",
  multi: false,
  modes: ["psx"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div id="dbgspu">${html}</div>`;
    const $ = (id) => root.querySelector("#" + id);
    const S = () => ctx.session();
    let playing = null;
    const stop = () => {
      playing?.stop();
      playing = null;
    };
    const view = mountSpuView($, ctx.signal, {
      onBreakpoints: () => S()?.setExtraBreakpoints(view.breakpoints()),
      onPlay: (which) => {
        const sess = S(), range = sess?.audioRange(which);
        if (!range) return;
        stop();
        const samples = sess.dbg.audio(range[0], range[1]);
        if (!samples.length) return;
        const p = playSamples(samples, root.ownerDocument.defaultView, {
          loop: view.loop(),
          onended: () => { if (sess.playback?.p === p) sess.playback = null; },
        });
        playing = p;
        // the playhead: the cycle the sound being heard was made at
        sess.playback = { p, from: range[0], to: range[1], cycle: () => {
          const t = p.position();
          return t === null ? null : Math.min(range[1], range[0] + Math.round(t * RATE_CYCLES));
        } };
      },
      onStop: stop,
      onSave: () => {
        const sess = S(), range = sess?.audioRange("view");
        if (!range) return;
        const samples = sess.dbg.audio(range[0], range[1]);
        if (!samples.length) return ctx.app.toast("No sound recorded there yet");
        const doc = root.ownerDocument, a = doc.createElement("a");
        a.href = doc.defaultView.URL.createObjectURL(new doc.defaultView.Blob([wavOf(samples)], { type: "audio/wav" }));
        a.download = `spu-${range[0]}-${range[1]}.wav`;
        a.click();
        doc.defaultView.setTimeout(() => doc.defaultView.URL.revokeObjectURL(a.href), 1000);
      },
      onMemory: (addr) => ctx.open("memory", { space: "spu", addr }, { reuse: true }),
    });
    const draw = (s) => {
      const dbg = S()?.dbg;
      if (s?.spu && dbg && root.offsetParent !== null) view.draw(s, dbg);
    };
    ctx.on("refresh", ({ s }) => draw(s));
    draw(S()?.state);
    return {
      unmount() {
        stop();
        S()?.setExtraBreakpoints([]);
      },
      resized: () => draw(S()?.state),
      state: () => ({}),
    };
  },
};
