// The Neo Geo's sound (web/neogeo-view.js decodes it): the YM2610's LFO and timers, its four FM channels
// (web/md-view.js's rows, as the YM2612's), the SSG's three tones, noise and envelope, the six ADPCM-A
// channels and ADPCM-B with their samples' addresses, how far each is, volume and pan. The play controls are
// every machine's (web/sound-controls.js), at the state's `audiorate`; the ▶ beside a sample plays it from the
// V ROM on its own. "break on" offers the chip's breakpoints, this window's, kept in its layout. It is drawn
// only while it can be seen.

import { NEOGEO, soundHtml, decodeSample } from "../neogeo-view.js";
import { bindBreakMenu } from "../md-view.js";
import { controlsHtml, bindControls } from "../sound-controls.js";
import { playSamples } from "../audio.js";

const OWNER = "neogeo-sound";
/** The longest sample played alone. */
const MAX_SAMPLE = 0x10_0000;

export default {
  kind: "neogeo-sound",
  title: "Sound",
  multi: false,
  modes: ["neogeo"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="snd-win neo-sound" id="dbgsound">${controlsHtml(NEOGEO.soundBreakMenu)}<div class="snd-body"></div></div>`;
    const S = () => ctx.session(), win = root.ownerDocument.defaultView;
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu(root.querySelector(".snd-break"), NEOGEO.soundBreakMenu, ctx.state.breaks, apply, ctx.signal);
    const stopRun = bindControls(root, ctx, S, "neogeo");
    let alone = null; // the V ROM's sample playing
    const stopAlone = () => { alone?.stop(); alone = null; };
    root.querySelector(".snd-stop").addEventListener("click", stopAlone, { signal: ctx.signal });
    const body = root.querySelector(".snd-body");
    body.addEventListener("pointerdown", (e) => {
      const b = e.target.closest(".neo-sample"), dbg = S()?.dbg;
      if (!b || !dbg) return;
      stopAlone();
      const from = parseInt(b.dataset.start, 16), to = parseInt(b.dataset.stop, 16) + 1, hz = Math.round(Number(b.dataset.hz));
      if (to <= from) return ctx.app?.toast("The sample's end is before its start");
      const len = Math.min(to - from, MAX_SAMPLE);
      // a rate nothing was set to plays at ADPCM-A's
      const rate = hz >= 3000 ? hz : 18500, sound = (bytes, out) => playSamples(decodeSample(b.dataset.kind, bytes), rate, out);
      if (!dbg.fetch) return void (alone = sound(dbg.memory(from, len, "vrom"), win));
      // VS Code's panel: the bytes come later, but the output opens now, in the click
      const out = new win.AudioContext({ sampleRate: rate }), mine = (alone = { stop: () => out.close().catch(() => {}) });
      dbg.fetch(from, len, "vrom").then((bytes) => { if (alone === mine) alone = sound(bytes, out); });
    }, { signal: ctx.signal });
    let last = null;
    function draw(s) {
      if (!s?.ym) return;
      last = s;
      if (root.offsetParent === null) return;
      body.innerHTML = soundHtml(s.ym, s.audiorate) + (s.audiofull ? `<div class="t-dim">audio log full: later sound isn't kept</div>` : "");
    }
    ctx.on("refresh", ({ s }) => draw(s));
    apply();
    draw(S()?.state);
    return {
      unmount() { stopRun(); stopAlone(); S()?.setExtraBreakpoints([], OWNER); },
      resized: () => draw(S()?.state ?? last),
      state: () => ({ breaks: menu.breaks() }),
    };
  },
};
