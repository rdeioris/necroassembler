// Tests the pure part of the VS Code debugger's Machine panel (editors/vscode/panel/protocol.mjs):
// what it asks the extension for, zooming and following the cursor on the timeline, and the
// memories of a snapshot as the views read them.
//
//   node tools/editors/test-panel.mjs

import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test, assert, assertEqual, runTests } from "../web/harness.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const url = (...p) => "file://" + join(root, ...p).replace(/\\/g, "/");
const { wantFor, zoomView, followCursor, memoryProxy } = await import(url("editors", "vscode", "panel", "protocol.mjs"));
const { zoom } = await import(url("web", "debugger.js"));

const DESCRIPTION = {
  machine: "psx",
  views: ["gpu", "spu", "pad", "timeline"],
  memories: { gpu: ["vram", 1048576], spu: ["spu", 524288] },
};
const LANES = ["IF", "WB", "GPU", "Audio"];

test("panel: want asks for the active tab's memory and the timeline's window", () => {
  const w = wantFor({ description: DESCRIPTION, lanes: LANES, tab: "gpu", view: [100, 2100], width: 640 });
  assertEqual(JSON.stringify(w), JSON.stringify({ type: "want", views: ["gpu"], timeline: { from: 100, to: 2100, width: 640, lanes: LANES } }));
  const s = wantFor({ description: DESCRIPTION, lanes: LANES, tab: "spu", view: [0, 20000], width: 300 });
  assertEqual(JSON.stringify(s.views), JSON.stringify(["spu"]));
});

test("panel: want never lists the timeline or the pad among the views", () => {
  for (const tab of ["timeline", "pad", null]) {
    const w = wantFor({ description: DESCRIPTION, lanes: LANES, tab, view: [0, 10], width: 10 });
    assertEqual(JSON.stringify(w.views), "[]", String(tab));
  }
});

test("panel: zoomView zooms like the playground's timeline", () => {
  const cases = [
    [[0, 20000], 5000, 0.8, 1e6],
    [[0, 20000], 5000, 1.25, 1e6],
    [[1000, 1020], 1010, 0.5, 1e6],
    [[900000, 1000000], 990000, 1.25, 1000000],
    [[0, 100], 50, 1.25, 50],
  ];
  for (const [view, at, f, max] of cases) {
    assertEqual(JSON.stringify(zoomView(view, at, f, max)), JSON.stringify(zoom(view, at, f, max)), JSON.stringify([view, at, f, max]));
  }
  assertEqual(JSON.stringify(zoomView([0, 20000], 10000, 0.5, 1e6)), JSON.stringify([5000, 15000]));
  assertEqual(zoomView([1000, 1020], 1010, 0.1, 1e6)[1] - zoomView([1000, 1020], 1010, 0.1, 1e6)[0], 16, "16 cycles at least");
});

test("panel: followCursor keeps a view that holds the cursor, else centres it", () => {
  assertEqual(JSON.stringify(followCursor([100, 200], 150)), JSON.stringify([100, 200]));
  assertEqual(JSON.stringify(followCursor([100, 200], 100)), JSON.stringify([100, 200]));
  assertEqual(JSON.stringify(followCursor([100, 200], 200)), JSON.stringify([100, 200]));
  assertEqual(JSON.stringify(followCursor([100, 200], 1000)), JSON.stringify([950, 1050]));
  assertEqual(JSON.stringify(followCursor([500, 600], 20)), JSON.stringify([0, 100]), "never below 0");
});

test("panel: memoryProxy reads the snapshot's memories by address space", () => {
  const snapshot = { state: {}, memories: { gpu: new Uint8Array([10, 11, 12, 13, 14, 15]), spu: new Uint8Array([1, 2, 3, 4]) } };
  const m = memoryProxy(snapshot, DESCRIPTION);
  assertEqual(JSON.stringify([...m.memory(2, 3, "vram")]), "[12,13,14]");
  assertEqual(JSON.stringify([...m.memory(0, 2, "spu")]), "[1,2]");
  const missing = m.memory(0, 4, "cpu");
  assert(missing instanceof Uint8Array && missing.length === 4 && missing.every((b) => b === 0), "an absent memory reads as zeros");
  assertEqual(JSON.stringify([...m.memory(4, 4, "vram")]), "[14,15,0,0]", "a read past the end is padded with zeros");
  const none = memoryProxy({ state: {}, memories: {} }, DESCRIPTION).memory(0, 3, "vram");
  assertEqual(none.length, 3);
});

const failed = await runTests();
process.exit(failed ? 1 : 0);
