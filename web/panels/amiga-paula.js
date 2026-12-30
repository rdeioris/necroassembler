// The Amiga's Paula, as the PlayStation's SPU panel is for its SPU: INTENA and INTREQ, the level
// and ADKCON; playing the timeline's selection (or visible range) or from the cursor at Paula's
// rate, looping it, saving it as a WAV file (through the session and web/audio.js, as every machine's);
// breaking on the four audio interrupts; and the four channels, each a row of its registers and
// state with a strip of its block in chip RAM drawn as a waveform, the word playing marked. A click
// on a strip opens a memory window on chip RAM at the channel's LC. It is drawn only while it can
// be seen (drawing reads each channel's block).

import { paulaHeader, channelRows, paulaBreakpoints, blockStrip } from "../amiga-view.js";
import { esc } from "../m68k-view.js";
import { saveWav } from "../audio.js";

const STRIP_W = 512, STRIP_H = 28;
const OWNER = "amiga-paula";
const CHIP = 0x80000;
const AUD = ["AUD0", "AUD1", "AUD2", "AUD3"];
const num = (v) => (typeof v === "string" ? parseInt(v, 16) : v);

const html = `<pre id="dbgpaulahead"></pre>`
  + `<div class="dbg-row"><button id="dbgpaulaplay" title="Play the timeline's selection (Shift+drag on the timeline), or its visible range">▶</button>`
  + `<button id="dbgpaulaplaycur" title="Play from the cursor to the furthest cycle reached">▶|</button>`
  + `<button id="dbgpaulastop" title="Stop playing">■</button>`
  + ` <label class="t-check" title="Play it again and again until stopped"><input type="checkbox" id="dbgpaulaloop"> loop</label>`
  + ` <button id="dbgpaulawav" title="Save the selection (or the visible range) as a WAV file">WAV</button>`
  + `<span><span class="t-dim">break on</span>`
  + AUD.map((n) => ` <label class="t-check" title="Stop when Paula requests the ${n} interrupt (channel ${n[3]}'s block started or its word played)"><input type="checkbox" data-bp="${n}"> ${n}</label>`).join("")
  + `</span></div>`
  + `<div id="dbgpaulach">${[0, 1, 2, 3].map((n) => `<div class="ch" data-ch="${n}"><div class="row"></div>`
    + `<canvas width="${STRIP_W}" height="${STRIP_H}" title="Channel ${n}'s block in chip RAM: click to open it in a memory window"></canvas></div>`).join("")}</div>`;

/** A channel's row: DMA, the state, LC, LEN, PER and its rate, the volume as a bar, the output
 *  byte, PT and the words left. */
function rowHtml(r) {
  return `<span class="n">${r.n}</span> <span class="${r.dma ? "on" : "t-dim"}">DMA ${r.dma ? "on " : "off"}</span> `
    + `${esc(r.state.padEnd(9))} LC ${r.lc} LEN ${String(r.len).padStart(5)} `
    + `PER ${String(r.per).padStart(5)}${r.hz ? ` (${r.hz.toLocaleString("en")} Hz)` : ""} `
    + `<span class="vol" title="volume ${r.vol}/64"><span style="width:${Math.round((Math.min(64, r.vol) / 64) * 40)}px"></span></span>${String(r.vol).padStart(2)} `
    + `out ${String(r.output).padStart(4)} PT ${r.pt} left ${r.left}`;
}

export default {
  kind: "amiga-paula",
  title: "Paula",
  multi: false,
  modes: ["amiga"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div id="dbgpaula">${html}</div>`;
    const $ = (id) => root.querySelector("#" + id);
    const S = () => ctx.session();
    const on = (el, ev, fn) => el.addEventListener(ev, fn, { signal: ctx.signal });
    // the sound this window plays (the session's playback while it lasts), at the run's rate
    // (the session's `sampling`: AMIGA.audio)
    let playing = null;
    const stop = () => {
      const sess = S();
      if (playing && sess?.playback === playing) sess.playback = null;
      else playing?.p.stop();
      playing = null;
    };
    const play = (which) => {
      const sess = S();
      if (!sess?.audioRange(which)) return;
      stop();
      playing = sess.play(which, root.ownerDocument.defaultView, { loop: $("dbgpaulaloop").checked });
    };
    on($("dbgpaulaplay"), "click", () => play("view"));
    on($("dbgpaulaplaycur"), "click", () => play("cursor"));
    on($("dbgpaulastop"), "click", stop);
    on($("dbgpaulawav"), "click", () => {
      const sess = S(), range = sess?.audioRange("view");
      if (!range || !sess.sampling) return;
      const samples = sess.dbg.audio(range[0], range[1]);
      if (!samples.length) return ctx.app?.toast("No sound recorded there yet");
      saveWav(root.ownerDocument.defaultView, samples, sess.sampling.rate, `paula-${range[0]}-${range[1]}.wav`);
    });
    const boxes = [...root.querySelectorAll("[data-bp]")];
    const breakpoints = () => paulaBreakpoints(Object.fromEntries(boxes.map((b) => [b.dataset.bp, b.checked])));
    for (const b of boxes) on(b, "change", () => S()?.setExtraBreakpoints(breakpoints(), OWNER));
    const chans = [...root.querySelectorAll("#dbgpaulach .ch")].map((el) => ({ row: el.querySelector(".row"), canvas: el.querySelector("canvas") }));
    let lcs = [0, 0, 0, 0];
    chans.forEach((c, n) => on(c.canvas, "click", () => ctx.open("memory", { space: "chip", addr: lcs[n] }, { reuse: true })));

    /** The channel's block, `len` words from `lc` (wrapping at chip RAM's end, as Agnus does). */
    function block(dbg, lc, len) {
      const n = Math.min(len * 2, CHIP), a = lc & (CHIP - 1), k = Math.min(n, CHIP - a);
      if (k === n) return dbg.memory(a, n, "chip");
      const out = new Uint8Array(n);
      out.set(dbg.memory(a, k, "chip"));
      out.set(dbg.memory(0, n - k, "chip"), k);
      return out;
    }

    function drawStrip(canvas, bytes, r) {
      const g = canvas.getContext("2d"), W = canvas.width, H = canvas.height, mid = H / 2, k = (H / 2 - 1) / 128;
      g.fillStyle = "#000";
      g.fillRect(0, 0, W, H);
      g.fillStyle = "#334";
      g.fillRect(0, Math.floor(mid), W, 1);
      if (!bytes.length) return;
      const peaks = blockStrip(bytes, W);
      g.fillStyle = r.dma ? "#7dff4fcc" : "#8a8f86aa";
      for (let x = 0; x < W; x++) {
        const lo = peaks[x * 2], hi = peaks[x * 2 + 1];
        g.fillRect(x, mid - hi * k, 1, Math.max(1, (hi - lo) * k));
      }
      // the word playing: the one before PT (Paula has fetched PT's word's predecessor)
      const off = num(r.pt) - num(r.lc) - 2;
      if (r.dma && off >= 0 && off < bytes.length) {
        const x0 = Math.floor((off * W) / bytes.length), x1 = Math.max(x0 + 1, Math.ceil(((off + 2) * W) / bytes.length));
        g.fillStyle = "#ffd24f";
        g.fillRect(x0, 0, x1 - x0, 2);
        g.fillRect(x0, H - 2, x1 - x0, 2);
        g.fillStyle = "#ffd24f55";
        g.fillRect(x0, 2, x1 - x0, H - 4);
      }
    }

    const draw = (s) => {
      const dbg = S()?.dbg;
      if (!s?.paula || !dbg || root.offsetParent === null) return;
      $("dbgpaulahead").textContent = paulaHeader(s.paula)
        + (s.audiofull ? "\naudio log full (10 minutes): later sound isn't kept" : "");
      const rows = channelRows(s.paula);
      lcs = rows.map((r) => num(r.lc));
      rows.forEach((r, n) => {
        chans[n].row.innerHTML = rowHtml(r);
        chans[n].row.parentElement.classList.toggle("off", !r.dma);
        drawStrip(chans[n].canvas, block(dbg, num(r.lc), r.len || 0x10000), r); // LEN 0 is 65,536 words
      });
    };
    ctx.on("refresh", ({ s }) => draw(s));
    draw(S()?.state);
    return {
      unmount() {
        stop();
        S()?.setExtraBreakpoints([], OWNER);
      },
      resized: () => draw(S()?.state),
      state: () => ({}),
    };
  },
};
