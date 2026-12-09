// The debugger's SPU tab: SPUCNT/SPUSTAT and the volumes, play buttons, a strip of all 512 KiB
// of sound RAM with outlines for the capture buffers, the reverb area, each playing voice's
// addresses, the transfer and IRQ addresses, and a row per voice. Also the Audio lane's waveform
// and playback through Web Audio. It asks the Debugger for what it shows and keeps nothing.

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const h = (s) => parseInt(s, 16);
export const RAM = 512 * 1024;
export const RATE = 44100;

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

/** Plays interleaved 16-bit stereo; returns something to stop it with. `out` is where to play:
 *  the window whose button was clicked (a browser lets a window play sound once it was clicked),
 *  or an audio context opened earlier, during the click that asked for the sound, for samples that
 *  arrive later (the autoplay policy keeps a context opened outside a user gesture silent). The
 *  context is closed at the end either way. */
export function playSamples(samples, out = globalThis) {
  const ctx = out.createBuffer ? out : new out.AudioContext({ sampleRate: RATE });
  ctx.resume?.().catch(() => {});
  const n = samples.length / 2;
  const buf = ctx.createBuffer(2, Math.max(1, n), RATE);
  const l = buf.getChannelData(0), r = buf.getChannelData(1);
  for (let i = 0; i < n; i++) {
    l[i] = samples[i * 2] / 32768;
    r[i] = samples[i * 2 + 1] / 32768;
  }
  const src = ctx.createBufferSource();
  src.buffer = buf;
  src.connect(ctx.destination);
  src.start();
  // stopping fires onended too: close the context once, whichever comes first
  const close = () => { if (ctx.state !== "closed") ctx.close().catch(() => {}); };
  src.onended = close;
  return { stop: () => { try { src.stop(); } catch {} close(); } };
}

export function mountSpuView($, signal, { onBreakpoints, onPlay, onMemory }) {
  const on = (el, ev, fn) => el.addEventListener(ev, fn, { signal });
  $("dbgspulegend").innerHTML = Object.values(MARKS)
    .map(([c, n]) => `<span><i style="border-color:${c}"></i>${esc(n)}</span>`).join("");
  for (const id of ["dbgbpspuirq", "dbgbpkeyon", "dbgbpvoiceend"]) on($(id), "change", onBreakpoints);
  on($("dbgspuplay"), "click", () => onPlay("view"));
  on($("dbgspuplaycur"), "click", () => onPlay("cursor"));
  const canvas = $("dbgspustrip");
  on(canvas, "click", (e) => {
    const rect = canvas.getBoundingClientRect();
    const col = Math.floor(((e.clientX - rect.left) / rect.width) * canvas.width);
    const row = Math.floor(((e.clientY - rect.top) / rect.height) * canvas.height);
    onMemory(Math.floor(((row * canvas.width + col) * RAM) / (canvas.width * canvas.height)) & ~15);
  });
  return {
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
