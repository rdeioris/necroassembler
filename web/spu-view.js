// The debugger's SPU tab: SPUCNT/SPUSTAT and the volumes, play buttons, a strip of all 512 KiB
// of sound RAM with outlines for the capture buffers, the reverb area, each playing voice's
// addresses, the transfer and IRQ addresses, and a row per voice. Also the Audio lane's waveform,
// playback through Web Audio (looping if asked, with the position played for the timeline's
// playhead) and the sound as a WAV file. It asks the Debugger for what it shows and keeps nothing.

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const h = (s) => parseInt(s, 16);
export const RAM = 512 * 1024;
export const RATE = 44100;
/** CPU cycles per sample: the SPU makes one stereo sample every 768 cycles. */
export const SAMPLE_CYCLES = 768;

/** The strip's outlines: colour and legend name. */
export const MARKS = {
  capture: ["#8a8f86", "capture buffers"],
  reverb: ["#b9a3ff", "reverb area"],
  start: ["#7dff4f", "voice start"],
  repeat: ["#ffd24f", "loop address"],
  addr: ["#ffffff", "voice now"],
  transfer: ["#4fc3ff", "transfer"],
  irq: ["#ff4fd8", "IRQ address"],
};

export function headerText(s) {
  const lines = [
    `SPUCNT ${s.cnt.slice(4)} ${s.cntbits.join(" ")}`.trim(),
    `SPUSTAT ${s.stat.slice(4)} ${s.statbits.join(" ")}`.trim(),
    `main ${s.main.now.join("/")}  reverb ${s.reverbvol.map((v) => v.slice(4)).join("/")}  ` +
      `ENDX ${s.endx.slice(2)}  noise ${s.noise.slice(2)}  FM ${s.fm.slice(2)}  reverb on ${s.reverbon.slice(2)}`,
  ];
  return lines.join("\n");
}

export function voiceRowsHtml(s) {
  return s.voices.map((v, n) => {
    const bar = Math.round((Math.max(0, v.level) / 32767) * 40);
    return `<tr class="${v.on ? "" : "off"}"><td>${n}</td><td>${esc(v.phase)}</td><td>${v.pitch.slice(4)}</td>` +
      `<td><span class="lvl" style="width:${bar}px"></span>${v.level}</td><td>${v.vol.join("/")}</td>` +
      `<td>${v.addr.slice(3)}</td></tr>`;
  }).join("");
}

export function stripMarks(s) {
  const m = [{ kind: "capture", from: 0, to: 0x1000 }, { kind: "reverb", from: h(s.reverbbase), to: RAM }];
  for (const v of s.voices.filter((v) => v.on)) {
    for (const k of ["start", "repeat", "addr"]) m.push({ kind: k, from: h(v[k]), to: h(v[k]) + 16 });
  }
  m.push({ kind: "transfer", from: h(s.transfer.addr), to: h(s.transfer.addr) + 8 });
  m.push({ kind: "irq", from: h(s.irqaddr), to: h(s.irqaddr) + 8 });
  return m;
}

/** Sound RAM as a width x height strip: each pixel the mean of its bytes' distance from 0. */
export function stripImage(bytes, width, height) {
  const out = new Uint8ClampedArray(width * height * 4);
  const per = Math.floor(RAM / (width * height));
  for (let p = 0; p < width * height; p++) {
    let sum = 0;
    for (let k = p * per; k < (p + 1) * per; k++) sum += bytes[k];
    const v = Math.round((sum / per) * 0.8);
    out.set([v * 0.6, v, v * 0.7, 255], p * 4);
  }
  return out;
}

/** The waveform: min..max per pixel, left in green above right in amber. */
export function drawPeaks(g, peaks, x0, y, w, hgt) {
  const mid = y + hgt / 2, k = hgt / 2 / 32768;
  for (const [off, col] of [[0, "#7dff4fcc"], [2, "#f2c14ecc"]]) {
    g.fillStyle = col;
    for (let px = 0; px < w; px++) {
      const lo = peaks[px * 4 + off], hi = peaks[px * 4 + off + 1];
      if (lo === 0 && hi === 0) continue;
      g.fillRect(x0 + px, mid - hi * k, 1, Math.max(1, (hi - lo) * k));
    }
  }
}

/** Plays interleaved 16-bit stereo; returns `{ stop(), position() }`, position() being the seconds
 *  played into the samples (wrapping when looping), null once it has ended. `out` is where to play:
 *  the window whose button was clicked (a browser lets a window play sound once it was clicked),
 *  or an audio context opened earlier, during the click that asked for the sound, for samples that
 *  arrive later (the autoplay policy keeps a context opened outside a user gesture silent). The
 *  context is closed at the end either way. `rate` is the samples' rate (the SPU's by default). */
export function playSamples(samples, out = globalThis, { loop = false, onended = () => {}, rate = RATE } = {}) {
  const ctx = out.createBuffer ? out : new out.AudioContext({ sampleRate: rate });
  ctx.resume?.().catch(() => {});
  const n = samples.length / 2;
  const buf = ctx.createBuffer(2, Math.max(1, n), rate);
  const l = buf.getChannelData(0), r = buf.getChannelData(1);
  for (let i = 0; i < n; i++) {
    l[i] = samples[i * 2] / 32768;
    r[i] = samples[i * 2 + 1] / 32768;
  }
  const src = ctx.createBufferSource();
  src.buffer = buf;
  src.loop = loop;
  src.connect(ctx.destination);
  const t0 = ctx.currentTime;
  src.start();
  const duration = n / rate;
  // stopping fires onended too: close the context once, whichever comes first
  let done = false;
  const close = () => {
    if (done) return;
    done = true;
    if (ctx.state !== "closed") ctx.close().catch(() => {});
    onended();
  };
  src.onended = close;
  return {
    stop: () => { try { src.stop(); } catch {} close(); },
    position: () => {
      if (done) return null;
      const t = Math.max(0, ctx.currentTime - t0);
      return loop ? t % duration : Math.min(t, duration);
    },
  };
}

/** Interleaved 16-bit stereo at `rate` (the SPU's by default) as a WAV file's bytes. */
export function wavOf(samples, rate = RATE) {
  const n = samples.length, out = new Uint8Array(44 + n * 2), dv = new DataView(out.buffer);
  const w = (o, s) => { for (let i = 0; i < 4; i++) out[o + i] = s.charCodeAt(i); };
  w(0, "RIFF"); dv.setUint32(4, 36 + n * 2, true); w(8, "WAVE"); w(12, "fmt ");
  dv.setUint32(16, 16, true); dv.setUint16(20, 1, true); dv.setUint16(22, 2, true);
  dv.setUint32(24, rate, true); dv.setUint32(28, rate * 4, true); dv.setUint16(32, 4, true); dv.setUint16(34, 16, true);
  w(36, "data"); dv.setUint32(40, n * 2, true);
  for (let i = 0; i < n; i++) dv.setInt16(44 + i * 2, samples[i], true);
  return out;
}

/** The playhead: the cycle the sound heard `position` seconds into [from, to] was made at (null
 *  once it has ended), for a machine's `audio` ({ sampleRate, sampleCycles }). */
export const playheadCycle = (from, to, position, audio) =>
  (position === null ? null : Math.min(to, from + Math.round(position * audio.sampleRate * audio.sampleCycles)));

/** A debugger window's ▶, ▶|, ■ and WAV over the playground session `ctx.session()` (its
 *  audioRange, dbg.audio and playback): `audio` is the machine's { sampleRate, sampleCycles },
 *  `name` the WAV file's name before `-<from>-<to>.wav`. */
export function sessionSound(root, ctx, { audio = { sampleRate: RATE, sampleCycles: SAMPLE_CYCLES }, name = "spu" } = {}) {
  const S = () => ctx.session();
  const rate = audio.sampleRate;
  let playing = null;
  const stop = () => {
    playing?.stop();
    playing = null;
  };
  return {
    stop,
    /** Plays "view" (the selection, or the visible range) or "cursor" (to the frontier). */
    play(which, loop) {
      const sess = S(), range = sess?.audioRange(which);
      if (!range) return;
      stop();
      const samples = sess.dbg.audio(range[0], range[1]);
      if (!samples.length) return;
      const p = playSamples(samples, root.ownerDocument.defaultView, {
        loop, rate,
        onended: () => { if (sess.playback?.p === p) sess.playback = null; },
      });
      playing = p;
      // the playhead: the cycle the sound being heard was made at
      sess.playback = { p, from: range[0], to: range[1], cycle: () => playheadCycle(range[0], range[1], p.position(), audio) };
    },
    /** Saves what ▶ would play as a WAV file. */
    save() {
      const sess = S(), range = sess?.audioRange("view");
      if (!range) return;
      const samples = sess.dbg.audio(range[0], range[1]);
      if (!samples.length) return ctx.app.toast("No sound recorded there yet");
      const doc = root.ownerDocument, win = doc.defaultView, a = doc.createElement("a");
      a.href = win.URL.createObjectURL(new win.Blob([wavOf(samples, rate)], { type: "audio/wav" }));
      a.download = `${name}-${range[0]}-${range[1]}.wav`;
      a.click();
      win.setTimeout(() => win.URL.revokeObjectURL(a.href), 1000);
    },
  };
}

/** `onPlay(which)`: "view" (the selection, or the visible range) or "cursor"; `onStop()`; `onSave()`
 *  saves what ▶ would play as a WAV file (the VS Code panel has none: its button is hidden). */
export function mountSpuView($, signal, { onBreakpoints, onPlay, onStop = () => {}, onSave = () => {}, onMemory }) {
  const on = (el, ev, fn) => el.addEventListener(ev, fn, { signal });
  $("dbgspulegend").innerHTML = Object.values(MARKS)
    .map(([c, n]) => `<span><i style="border-color:${c}"></i>${esc(n)}</span>`).join("");
  for (const id of ["dbgbpspuirq", "dbgbpkeyon", "dbgbpvoiceend"]) on($(id), "change", onBreakpoints);
  on($("dbgspuplay"), "click", () => onPlay("view"));
  on($("dbgspuplaycur"), "click", () => onPlay("cursor"));
  on($("dbgspustop"), "click", () => onStop());
  on($("dbgspuwav"), "click", () => onSave());
  const canvas = $("dbgspustrip");
  on(canvas, "click", (e) => {
    const rect = canvas.getBoundingClientRect();
    const col = Math.floor(((e.clientX - rect.left) / rect.width) * canvas.width);
    const row = Math.floor(((e.clientY - rect.top) / rect.height) * canvas.height);
    onMemory(Math.floor(((row * canvas.width + col) * RAM) / (canvas.width * canvas.height)) & ~15);
  });
  return {
    /** Whether ▶ loops what it plays. */
    loop: () => $("dbgspuloop").checked,
    breakpoints() {
      return [["dbgbpspuirq", "spuirq"], ["dbgbpkeyon", "keyon"], ["dbgbpvoiceend", "voiceend"]]
        .filter(([id]) => $(id).checked).map(([, b]) => b);
    },
    draw(state, dbg) {
      const s = state.spu;
      $("dbgspuhead").textContent = headerText(s) + (state.audiofull ? "\naudio log full (10 minutes): later sound isn't kept" : "");
      $("dbgspuvoices").innerHTML = voiceRowsHtml(s);
      const W = canvas.width, H = canvas.height;
      const g = canvas.getContext("2d");
      g.putImageData(new canvas.ownerDocument.defaultView.ImageData(stripImage(dbg.memory(0, RAM, "spu"), W, H), W, H), 0, 0);
      const per = RAM / (W * H);
      for (const m of stripMarks(s)) {
        g.strokeStyle = MARKS[m.kind][0];
        const a = Math.floor(m.from / per), b = Math.max(a + 1, Math.ceil(m.to / per));
        for (let p = a; p < b; p += W - (p % W)) {
          const x = p % W, y = Math.floor(p / W), e = Math.min(b - p, W - x);
          g.strokeRect(x + 0.5, y + 0.5, Math.max(1, e - 1), 1);
        }
      }
    },
  };
}
