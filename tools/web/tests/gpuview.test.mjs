// web/gpu-view.js: VRAM and display decoding, and the FIFO list.
import { test, assertEqual } from "../harness.mjs";
import { vramImage, displayImage, fifoRows } from "../../../web/gpu-view.js";

test("gpu view: VRAM pixels become RGBA", () => {
  const bytes = new Uint8Array(1024 * 512 * 2);
  bytes[0] = 0x1f; // red 31
  bytes[2] = 0x00; bytes[3] = 0x7c; // blue 31
  const img = vramImage(bytes);
  assertEqual([...img.slice(0, 8)].join(","), "248,0,0,255,0,0,248,255", "two pixels");
});

test("gpu view: the display crops from its start, and decodes 24-bit", () => {
  const bytes = new Uint8Array(1024 * 512 * 2);
  const at = (x, y) => (y * 1024 + x) * 2;
  bytes[at(10, 5)] = 0x1f;
  let d = displayImage(bytes, { start: [10, 5], width: 2, height: 1, depth24: false });
  assertEqual([...d.data.slice(0, 4)].join(","), "248,0,0,255", "15-bit");
  bytes.set([1, 2, 3, 4, 5, 6], at(0, 0));
  d = displayImage(bytes, { start: [0, 0], width: 2, height: 1, depth24: true });
  assertEqual([...d.data.slice(0, 8)].join(","), "1,2,3,255,4,5,6,255", "24-bit");
});

test("gpu view: the FIFO list shows each command's words and what it waits for", () => {
  const rows = fifoRows({
    depth: 3, drawing: null, upload: null, download: null,
    fifo: [{ name: "Flat quad", missing: 2, words: [{ hex: "280000FF", role: "28 Flat quad" }, { hex: "00000000", role: "vertex 0 (0,0)" }, { hex: "00000010", role: "vertex 1 (16,0)" }] }],
  });
  assertEqual(rows.map((r) => r.text).join("|"), "FIFO 3/16|Flat quad — needs 2 more words|280000FF  28 Flat quad|00000000  vertex 0 (0,0)|00000010  vertex 1 (16,0)");
});
