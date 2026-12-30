// The debugger's audio, the same for every machine: the audio log's waveform, playing a range of
// it through Web Audio (once or looping, with the position played for the timeline's playhead),
// the range ▶ plays (the timeline's Shift+drag selection, or the visible range; or from the
// cursor), and the sound as a WAV file. What differs between machines is the description's
// `audio` entry, `{ cycles, rate }`: the CPU cycles per stereo sample of the audio log and its
// sample rate (the PlayStation's SPU 768 and 44,100 Hz, the Mega Drive's YM2612 144 and
// 53,267 Hz). A machine whose rate depends on the run (the Master System's, NTSC or PAL) also
// gives it in its state as `audiorate`, which wins: `audioOf` is the audio a run plays at.
// Shared by the playground (web/debugger.js, web/panels/) and the VS Code Machine panel.

/** The audio log of a run, `{ cycles, rate }`: the description's `audio` entry, at the state's
 *  `audiorate` when the machine's state has one; null without an `audio` entry. */
export function audioOf(audio, state) {
  if (!audio) return null;
  const rate = state?.audiorate;
  return rate ? { ...audio, rate } : audio;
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

/** Plays interleaved 16-bit stereo at `rate` Hz; returns `{ stop(), position() }`, position()
 *  being the seconds played into the samples (wrapping when looping), null once it has ended.
 *  `out` is where to play: the window whose button was clicked (a browser lets a window play sound
 *  once it was clicked), or an audio context opened earlier, during the click that asked for the
 *  sound, for samples that arrive later (the autoplay policy keeps a context opened outside a user
 *  gesture silent). The context is closed at the end either way. */
export function playSamples(samples, rate, out = globalThis, { loop = false, onended = () => {} } = {}) {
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

/** Interleaved 16-bit stereo at `rate` Hz as a WAV file's bytes. */
export function wavOf(samples, rate) {
  const n = samples.length, out = new Uint8Array(44 + n * 2), dv = new DataView(out.buffer);
  const w = (o, s) => { for (let i = 0; i < 4; i++) out[o + i] = s.charCodeAt(i); };
  w(0, "RIFF"); dv.setUint32(4, 36 + n * 2, true); w(8, "WAVE"); w(12, "fmt ");
  dv.setUint32(16, 16, true); dv.setUint16(20, 1, true); dv.setUint16(22, 2, true);
  dv.setUint32(24, rate, true); dv.setUint32(28, rate * 4, true); dv.setUint16(32, 4, true); dv.setUint16(34, 16, true);
  w(36, "data"); dv.setUint32(40, n * 2, true);
  for (let i = 0; i < n; i++) dv.setInt16(44 + i * 2, samples[i], true);
  return out;
}

/** The cycles to play, `[from, to]`, or null with nothing recorded there: "view" is the
 *  selection, or the visible range without one; "cursor" from the cursor to the furthest cycle
 *  reached. Either is cut at the furthest cycle reached. */
export function rangeOf(which, { selection = null, view, cycle, frontier }) {
  const [a, b] = which === "view" ? selection ?? view : [cycle, frontier];
  const to = Math.min(b, frontier);
  return to > a ? [a, to] : null;
}

/** The selection Shift+drag makes from cycle `a` to cycle `b`, either way round; null when empty. */
export const selectionOf = (a, b) => (a === b ? null : [Math.min(a, b), Math.max(a, b)]);

/** The playhead: the cycle the sound heard `seconds` into `range` was made at, a sample every
 *  `audio.cycles` cycles at `audio.rate` Hz; null when nothing plays. */
export function playheadAt(range, seconds, audio) {
  if (seconds === null || seconds === undefined || !range) return null;
  return Math.min(range[1], range[0] + Math.round(seconds * audio.rate * audio.cycles));
}

/** Plays `samples`, the audio log over `range`, as `playSamples` does at `audio.rate` (the
 *  run's, `audioOf`); returns the playback `{ p, from, to, cycle() }` the timeline follows, `p` being
 *  playSamples' result and cycle() the playhead (null once it has ended). */
export function playRange(samples, range, audio, out, { loop = false, onended = () => {} } = {}) {
  const p = playSamples(samples, audio.rate, out, { loop, onended });
  return { p, from: range[0], to: range[1], cycle: () => playheadAt(range, p.position(), audio) };
}

/** Saves `samples` as the WAV file `name`, through the window `win`'s document. */
export function saveWav(win, samples, rate, name) {
  const doc = win.document, a = doc.createElement("a");
  a.href = win.URL.createObjectURL(new win.Blob([wavOf(samples, rate)], { type: "audio/wav" }));
  a.download = name;
  a.click();
  win.setTimeout(() => win.URL.revokeObjectURL(a.href), 1000);
}
