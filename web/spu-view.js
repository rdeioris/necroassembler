// The debugger's SPU tab: SPUCNT/SPUSTAT and the volumes, play buttons, a strip of all 512 KiB
// of sound RAM with outlines for the capture buffers, the reverb area, each playing voice's
// addresses, the transfer and IRQ addresses, and a row per voice. Playing the sound and saving it
// are every machine's (web/audio.js). It asks the Debugger for what it shows and keeps nothing.

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const h = (s) => parseInt(s, 16);
export const RAM = 512 * 1024;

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
