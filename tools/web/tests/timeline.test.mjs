// web/timeline-view.js: the timeline's lanes, events, cursor and frontier on a 2D context.
import { test, assert, assertEqual } from "../harness.mjs";
import { drawTimeline, cycleAt, LANE_H, LABEL_W, RULER_H, laneH } from "../../../web/timeline-view.js";

/** A 2D context that records its calls; style properties are plain fields. */
function fakeContext() {
  const calls = [];
  const g = { calls, fillStyle: "", font: "", textBaseline: "" };
  for (const m of ["fillRect", "fillText", "save", "restore", "beginPath", "rect", "clip", "setTransform"]) {
    g[m] = (...args) => calls.push({ m, args, fillStyle: g.fillStyle });
  }
  return g;
}

const lanes = ["IF", "Bus", "Audio"];
const events = (over = {}) => ({
  too_wide: false,
  runs: [
    { lane: "Bus", from: 120, to: 130, kind: "many", text: "reads" },
    { lane: "IF", from: 150, to: 150, kind: "instr", text: "addiu" },
    { lane: "Bus", from: 900, to: 950, kind: "stall", text: "outside" },
  ],
  points: [{ lane: "Bus", cycle: 160, text: "irq" }],
  ...over,
});
const draw = (ev, state = { cycle: 140, frontier: 1000 }, view = [100, 200]) => {
  const g = fakeContext();
  const hits = drawTimeline(g, 600, 100, { view, lanes: ["IF", "Bus"], state, events: ev, peaks: null });
  return { g, hits };
};

test("timeline: a hit for each run and point, at its lane's y, with the lane in its text", () => {
  const ev = events();
  ev.runs.pop(); // the run outside the view is not in the events the debugger returns
  const { hits } = draw(ev);
  assertEqual(hits.length, 3);
});

test("timeline: lane y is the ruler plus the heights of the lanes before it", () => {
  const ev = events();
  ev.runs.pop();
  const { hits } = draw(ev);
  const bus = hits.filter((h) => h.text.startsWith("Bus"));
  const iff = hits.filter((h) => h.text.startsWith("IF"));
  assertEqual(iff[0].y, RULER_H);
  assertEqual(bus[0].y, RULER_H + LANE_H);
  assertEqual(bus[0].text, "Bus 120–130: reads");
  assertEqual(iff[0].text, "IF 150: addiu");
  assertEqual(bus[1].text, "Bus 160: irq");
});

test("timeline: the Audio lane is twice as tall", () => {
  assertEqual(laneH("Audio"), 2 * LANE_H);
});

test("timeline: the cursor is at the cycle and the future past the frontier is shaded", () => {
  const x = (c) => LABEL_W + ((c - 100) / 100) * (600 - LABEL_W);
  const { g } = draw(events({ runs: [], points: [] }), { cycle: 140, frontier: 150 });
  const cursor = g.calls.find((c) => c.m === "fillRect" && c.fillStyle === "#7dff4f");
  assertEqual(cursor.args[0], x(140) - 1);
  assertEqual(cursor.args[1], RULER_H);
  const shade = g.calls.find((c) => c.m === "fillRect" && c.fillStyle === "#00000099");
  assert(shade, "frontier shaded");
  assertEqual(shade.args[0], x(150));
});

test("timeline: no shading when the frontier is past the view", () => {
  const { g } = draw(events({ runs: [], points: [] }), { cycle: 140, frontier: 1000 });
  assert(!g.calls.some((c) => c.fillStyle === "#00000099"), "no shade");
});

test("timeline: too_wide asks to zoom in", () => {
  const { g } = draw(events({ too_wide: true, runs: [], points: [] }));
  assert(g.calls.some((c) => c.m === "fillText" && /zoom in to see events/.test(c.args[0])), "message");
});

test("timeline: cycleAt maps pixels to cycles", () => {
  assertEqual(cycleAt(LABEL_W, [100, 200], 600), 100);
  assertEqual(cycleAt(600, [100, 200], 600), 200);
});

test("timeline: the selection is shaded between its edges and the playhead is a line at its cycle", () => {
  const x = (c) => LABEL_W + ((c - 100) / 100) * (600 - LABEL_W);
  const g = fakeContext();
  drawTimeline(g, 600, 100, { view: [100, 200], lanes: ["IF"], state: { cycle: 140, frontier: 1000 },
    events: events({ runs: [], points: [] }), peaks: null, selection: [120, 160], playhead: 130 });
  const shade = g.calls.find((c) => c.m === "fillRect" && c.fillStyle === "#6fc3ff26");
  assertEqual(shade.args, [x(120), 0, x(160) - x(120), 100], "selection");
  const head = g.calls.find((c) => c.m === "fillRect" && c.fillStyle === "#ffffff");
  assertEqual(head.args, [x(130), 0, 1, 100], "playhead");
});

test("timeline: no selection or playhead unless given, and none outside the view", () => {
  const plain = draw(events({ runs: [], points: [] })).g;
  assert(!plain.calls.some((c) => c.fillStyle === "#6fc3ff26" || c.fillStyle === "#ffffff"), "nothing extra");
  const g = fakeContext();
  drawTimeline(g, 600, 100, { view: [100, 200], lanes: ["IF"], state: { cycle: 140, frontier: 1000 },
    events: events({ runs: [], points: [] }), peaks: null, selection: [300, 400], playhead: 500 });
  assert(!g.calls.some((c) => c.fillStyle === "#6fc3ff26" || c.fillStyle === "#ffffff"), "off screen");
});
