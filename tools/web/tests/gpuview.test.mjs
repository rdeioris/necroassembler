// web/gpu-view.js: VRAM and display decoding, and the FIFO list.
import { test, assertEqual } from "../harness.mjs";
import { vramImage, displayImage, fifoRows, textureBoxes, legendHtml, OUTLINES } from "../../../web/gpu-view.js";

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

test("gpu view: the FIFO list shows drawing, upload, a full FIFO and a one-word wait", () => {
  const rows = fifoRows({
    depth: 16,
    drawing: { text: "Flat quad", cycles_left: 40 },
    upload: { text: "CPU to VRAM (0,0) 2x2", done: 1, total: 4 },
    download: null,
    fifo: [{ name: "Flat tri", missing: 1, words: [{ hex: "20000000", role: "20 Flat tri" }] }],
  });
  assertEqual(rows[0].cls, "full", "full class");
  assertEqual(rows.map((r) => r.text).join("|"), "FIFO 16/16|Drawing: Flat quad — 40 cycles left|Upload: CPU to VRAM (0,0) 2x2: 1 of 4 halfwords|Flat tri — needs 1 more word|20000000  20 Flat tri");
});

test("gpu view: the display wraps at the VRAM edges", () => {
  const bytes = new Uint8Array(1024 * 512 * 2);
  bytes[(511 * 1024 + 1023) * 2] = 0x1f; // last pixel
  bytes[0] = 0x1f << 0; bytes[1] = 0x00; // first pixel, red 31
  bytes[(0 * 1024 + 0) * 2 + 1] = 0x7c; // first pixel red 31 + blue 31
  bytes[(511 * 1024) * 2] = 0x1f; bytes[(511 * 1024) * 2 + 1] = 0x7c; // (0,511)
  let d = displayImage(bytes, { start: [1023, 511], width: 2, height: 2, depth24: false });
  assertEqual([...d.data.slice(0, 4)].join(","), "248,0,0,255", "last pixel");
  assertEqual([...d.data.slice(4, 8)].join(","), "248,0,248,255", "wraps in x");
  assertEqual([...d.data.slice(12, 16)].join(","), "248,0,248,255", "wraps in x and y");
  bytes.set([7, 8, 9], 2046 - 0);
  d = displayImage(bytes, { start: [1023, 0], width: 1, height: 1, depth24: true });
  assertEqual([...d.data.slice(0, 4)].join(","), "0,0,0,255".replace("0,0,0", [bytes[2046], bytes[2047], bytes[0]].join(",")), "24-bit wraps at 2048 bytes");
});

test("gpu view: the texture page and CLUT outlines follow the depth", () => {
  const b4 = textureBoxes([640, 0], [640, 480], "4-bit");
  assertEqual(b4.page.join(","), "640,0,704,256", "4-bit page is 64 wide");
  assertEqual(b4.clut.join(","), "640,480,656,481", "16 CLUT entries");
  const b8 = textureBoxes([704, 0], [640, 481], "8-bit");
  assertEqual(b8.page.join(","), "704,0,832,256", "8-bit page is 128 wide");
  assertEqual(b8.clut.join(","), "640,481,896,482", "256 CLUT entries");
  const b15 = textureBoxes([768, 0], [0, 0], "15-bit");
  assertEqual(b15.page.join(","), "768,0,1024,256", "15-bit page is 256 wide");
  assertEqual(String(b15.clut), "null", "no CLUT");
  assertEqual(String(textureBoxes([0, 0], null, "4-bit").clut), "null", "no CLUT without a textured drawing");
});

test("gpu view: the legend names every outline in its colour", () => {
  const html = legendHtml();
  for (const [colour, name] of Object.values(OUTLINES)) {
    assertEqual(html.includes(`border-color:${colour}"></i>${name}</span>`), true, name);
  }
  assertEqual(OUTLINES.display[0], "#7dff4f", "the display area is green");
  assertEqual(OUTLINES.page[0], "#4fc3ff", "the texture page is blue");
});
