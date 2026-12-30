// The debugger's timeline: lanes of events, the audio's peaks, the selection, the playhead of the
// sound playing, the cursor and the frontier,
// drawn on a 2D context; shared by the playground and the VS Code extension's Machine panel.

import { drawPeaks } from "./audio.js";

/** The widest view the timeline draws (necro_vm::session::EVENTS_MAX). */
export const EVENTS_MAX = 500_000;
export const LANE_H = 12, LABEL_W = 64, RULER_H = 18;
export const laneH = (l) => (l === "Audio" ? 2 * LANE_H : LANE_H);
const PALETTE = ["#6fc3ff", "#f2c14e", "#b9a3ff", "#ffb86c", "#c3e88d", "#ff9fd8"];

/** A run's colour on the timeline, by its kind. */
export function colourOf(kind) {
  if (kind === "stall") return "#ff6b5b";
  if (kind === "many") return "#8a8f86";
  if (kind === "instr") return "#7dff4f";
  let h = 0;
  for (const ch of kind) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return PALETTE[h % PALETTE.length];
}

/** The cycle under pixel `px` of a timeline canvas `width` CSS pixels wide showing `view`. */
export const cycleAt = (px, view, width) => view[0] + ((px - LABEL_W) / (width - LABEL_W)) * (view[1] - view[0]);

/**
 * Draws the timeline on `g` (already scaled for the device pixel ratio), `W`x`H` CSS pixels.
 * `events` is the parsed Debugger.events result, `peaks` the audio_peaks array or null,
 * `selection` [from, to] or null, `playhead` the cycle of the sound being heard or null.
 * Returns the hover targets: `{ x0, x1, y, text }` for each run and point drawn.
 */
export function drawTimeline(g, W, H, { view, lanes, state, events: ev, peaks, selection = null, playhead = null, eventsMax = EVENTS_MAX }) {
  g.fillStyle = "#10140f";
  g.fillRect(0, 0, W, H);
  g.font = "11px ui-monospace, Consolas, monospace";
  g.textBaseline = "middle";
  const [a, b] = view;
  const x = (c) => LABEL_W + ((c - a) / (b - a)) * (W - LABEL_W);
  g.fillStyle = "#8a8f86";
  for (let k = 0; k <= 4; k++) {
    const c = Math.round(a + ((b - a) * k) / 4);
    g.fillText(c.toLocaleString(), Math.min(x(c), W - 80), RULER_H / 2);
  }
  const row = new Map();
  let ly = RULER_H;
  lanes.forEach((l, i) => {
    const y = ly, lh = laneH(l);
    ly += lh;
    row.set(l, y);
    g.fillStyle = i % 2 ? "#181d16" : "#141913";
    g.fillRect(0, y, W, lh);
    g.fillStyle = "#8a8f86";
    g.fillText(l, 4, y + LANE_H / 2);
  });
  const ay = row.get("Audio");
  if (ay !== undefined && peaks) {
    const w = Math.max(1, Math.round(W - LABEL_W));
    drawPeaks(g, peaks, LABEL_W, ay, w, 2 * LANE_H);
  }
  const hits = [];
  if (ev.too_wide) {
    g.fillStyle = "#f2c14e";
    g.fillText(`zoom in to see events (${eventsMax.toLocaleString("en-US")} cycles at most)`, LABEL_W + 8, RULER_H + LANE_H / 2);
  }
  for (const r of ev.runs) {
    const y = row.get(r.lane);
    if (y === undefined) continue;
    const x0 = Math.max(LABEL_W, x(r.from)), x1 = Math.min(W, x(r.to + 1));
    g.fillStyle = colourOf(r.kind);
    g.fillRect(x0, y + 2, Math.max(1, x1 - x0 - 1), LANE_H - 4);
    if (x1 - x0 > 30) {
      g.save();
      g.beginPath();
      g.rect(x0, y, x1 - x0 - 2, LANE_H);
      g.clip();
      g.fillStyle = "#10140f";
      g.fillText(r.text, x0 + 3, y + LANE_H / 2);
      g.restore();
    }
    hits.push({ x0, x1, y, text: `${r.lane} ${r.from === r.to ? r.from : `${r.from}–${r.to}`}: ${r.text}` });
  }
  for (const p of ev.points) {
    const y = row.get(p.lane);
    if (y === undefined) continue;
    const px = x(p.cycle);
    g.fillStyle = "#ff9fd8";
    g.fillRect(px, y + 1, 2, LANE_H - 2);
    hits.push({ x0: px - 2, x1: px + 4, y, text: `${p.lane} ${p.cycle}: ${p.text}` });
  }
  if (state.frontier < b) {
    g.fillStyle = "#00000099";
    g.fillRect(x(state.frontier), RULER_H, W - x(state.frontier), H);
  }
  if (selection) {
    const x0 = Math.max(LABEL_W, x(selection[0])), x1 = Math.min(W, x(selection[1]));
    if (x1 > x0) {
      g.fillStyle = "#6fc3ff26";
      g.fillRect(x0, 0, x1 - x0, H);
      g.fillStyle = "#6fc3ff";
      g.fillRect(x0, 0, 1, H);
      g.fillRect(x1 - 1, 0, 1, H);
    }
  }
  g.fillStyle = "#7dff4f";
  g.fillRect(x(state.cycle) - 1, RULER_H, 2, H);
  if (playhead !== null && playhead >= a && playhead <= b) {
    g.fillStyle = "#ffffff";
    g.fillRect(x(playhead), 0, 1, H);
  }
  return hits;
}
