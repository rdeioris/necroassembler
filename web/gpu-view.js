// The debugger's GPU panel: VRAM or the display on a canvas, with outlines for the display area,
// the drawing area, the texture page, the CLUT and the command being drawn; hovering shows a
// pixel; and the FIFO's words grouped by command. It asks the Debugger for what it draws and keeps
// nothing between refreshes.

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

/** The outlines over VRAM: their colours, and what the legend under the canvas calls them. */
export const OUTLINES = {
  display: ["#7dff4f", "display area"],
  area: ["#ffd24f", "drawing area"],
  page: ["#4fc3ff", "texture page"],
  clut: ["#ff4fd8", "CLUT"],
  drawing: ["#ffffff", "being drawn"],
};

/** The legend's HTML: a swatch and a name for each outline. */
export function legendHtml() {
  return Object.values(OUTLINES)
    .map(([colour, name]) => `<span><i style="border-color:${colour}"></i>${esc(name)}</span>`)
    .join("");
}

export function vramImage(bytes) {
  const out = new Uint8ClampedArray(1024 * 512 * 4);
  for (let i = 0; i < 1024 * 512; i++) {
    const p = bytes[i * 2] | (bytes[i * 2 + 1] << 8);
    out[i * 4] = (p & 31) << 3;
    out[i * 4 + 1] = ((p >> 5) & 31) << 3;
    out[i * 4 + 2] = ((p >> 10) & 31) << 3;
    out[i * 4 + 3] = 255;
  }
  return out;
}

export function displayImage(bytes, { start: [sx, sy], width, height, depth24 }) {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++) {
    const row = (((sy + y) & 511) * 1024) * 2;
    for (let x = 0; x < width; x++) {
      const o = (y * width + x) * 4;
      if (depth24) {
        // pixel x of the line takes bytes sx * 2 + x * 3 .. + 2 of the line, wrapping at 2048
        for (let k = 0; k < 3; k++) data[o + k] = bytes[row + ((sx * 2 + x * 3 + k) & 2047)];
      } else {
        const a = row + (((sx + x) & 1023) * 2);
        const p = bytes[a] | (bytes[a + 1] << 8);
        data[o] = (p & 31) << 3; data[o + 1] = ((p >> 5) & 31) << 3; data[o + 2] = ((p >> 10) & 31) << 3;
      }
      data[o + 3] = 255;
    }
  }
  return { width, height, data };
}

export function fifoRows(gpu) {
  const rows = [{ cls: gpu.depth >= 16 ? "full" : "head", text: `FIFO ${gpu.depth}/16` }];
  if (gpu.drawing) rows.push({ cls: "now", text: `Drawing: ${gpu.drawing.text} — ${gpu.drawing.cycles_left} cycles left` });
  for (const [label, x] of [["Upload", gpu.upload], ["Download", gpu.download]]) {
    if (x) rows.push({ cls: "now", text: `${label}: ${x.text}: ${x.done.toLocaleString()} of ${x.total.toLocaleString()} halfwords` });
  }
  for (const g of gpu.fifo) {
    rows.push({ cls: "cmd", text: g.missing ? `${g.name} — needs ${g.missing} more word${g.missing > 1 ? "s" : ""}` : g.name });
    for (const w of g.words) rows.push({ cls: "word", text: `${w.hex}  ${w.role}` });
  }
  return rows;
}

/** The VRAM boxes of the texture page and the CLUT, [x1, y1, x2, y2]: the page is 64, 128 or 256 halfwords wide
 *  for 4-, 8- and 15-bit textures, the CLUT 16 or 256 entries (none for 15-bit). */
export function textureBoxes([px, py], clut, depth) {
  const width = { "4-bit": 64, "8-bit": 128 }[depth] ?? 256;
  const entries = { "4-bit": 16, "8-bit": 256 }[depth];
  return {
    page: [px, py, px + width, py + 256],
    clut: clut && entries ? [clut[0], clut[1], clut[0] + entries, clut[1] + 1] : null,
  };
}

export function mountGpuView($, signal) {
  const canvas = $("dbggpucanvas"), mode = $("dbggpumode"), info = $("dbggpuinfo"), list = $("dbgfifo");
  const ctx = canvas.getContext("2d");
  const legend = $("dbggpulegend");
  legend.innerHTML = legendHtml();
  const size = (w, h) => { if (canvas.width !== w) canvas.width = w; if (canvas.height !== h) canvas.height = h; };
  let last = null; // { s, bytes } of the last draw, for hovering
  // pictures are made in the window the canvas is in (a detached window is a browser window of its own)
  const picture = (data, w, h) => new canvas.ownerDocument.defaultView.ImageData(data, w, h);

  function outline(g, pts, colour, sx = 1, sy = 1) {
    if (!pts?.length) return;
    g.strokeStyle = colour;
    g.beginPath();
    pts.forEach(([x, y], k) => (k ? g.lineTo(x * sx + 0.5, y * sy + 0.5) : g.moveTo(x * sx + 0.5, y * sy + 0.5)));
    g.closePath();
    g.stroke();
  }
  const rect = ([x1, y1, x2, y2]) => [[x1, y1], [x2, y1], [x2, y2], [x1, y2]];

  function draw(s, dbg) {
    const gpu = s.gpu;
    const bytes = dbg.memory(0, 1024 * 512 * 2, "vram");
    last = { s, bytes };
    legend.hidden = mode.value === "display";
    if (mode.value === "display") {
      const d = displayImage(bytes, gpu.display);
      size(d.width, d.height);
      ctx.putImageData(picture(d.data, d.width, d.height), 0, 0);
    } else {
      size(1024, 512);
      ctx.putImageData(picture(vramImage(bytes), 1024, 512), 0, 0);
      const [dx, dy] = gpu.display.start;
      outline(ctx, rect([dx, dy, dx + (gpu.display.depth24 ? (gpu.display.width * 3) >> 1 : gpu.display.width), dy + gpu.display.height]), OUTLINES.display[0]);
      outline(ctx, rect(gpu.env.area.map((v, k) => v + (k > 1 ? 1 : 0))), OUTLINES.area[0]);
      const t = textureBoxes(gpu.drawing?.page ?? gpu.env.page, gpu.drawing?.clut, gpu.env.depth);
      outline(ctx, rect(t.page), OUTLINES.page[0]);
      if (t.clut) outline(ctx, rect(t.clut), OUTLINES.clut[0]);
      if (gpu.drawing) outline(ctx, gpu.drawing.outline, OUTLINES.drawing[0]);
    }
    list.innerHTML = fifoRows(gpu).map((r) => `<li class="${r.cls}">${esc(r.text)}</li>`).join("");
  }

  canvas.addEventListener("mousemove", (e) => {
    if (!last) return;
    const r = canvas.getBoundingClientRect();
    let x = Math.floor(((e.clientX - r.left) / r.width) * canvas.width);
    let y = Math.floor(((e.clientY - r.top) / r.height) * canvas.height);
    const gpu = last.s.gpu;
    if (mode.value === "display" && gpu.display.depth24) {
      const [sx, sy] = gpu.display.start;
      const row = (((sy + y) & 511) * 1024) * 2;
      const [r, gr, b] = [0, 1, 2].map((k) => last.bytes[row + ((sx * 2 + x * 3 + k) & 2047)]);
      info.textContent = `(${x},${y}) at VRAM x ${(sx + ((x * 3) >> 1)) & 1023} · 24-bit R${r} G${gr} B${b}`;
      return;
    }
    if (mode.value === "display") {
      x += gpu.display.start[0];
      y += gpu.display.start[1];
    }
    const a = ((y & 511) * 1024 + (x & 1023)) * 2;
    const p = last.bytes[a] | (last.bytes[a + 1] << 8);
    info.textContent = `(${x},${y}) ${p.toString(16).toUpperCase().padStart(4, "0")} · R${p & 31} G${(p >> 5) & 31} B${(p >> 10) & 31}${p & 0x8000 ? " · mask" : ""}`;
  }, { signal });
  $("dbggpubig").addEventListener("click", () => $("dbggpu").classList.toggle("big"), { signal });
  return { draw, clear: () => { last = null; list.innerHTML = ""; $("dbggpu").classList.remove("big"); } };
}
