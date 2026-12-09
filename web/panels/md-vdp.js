// The Mega Drive's VDP: the display, the planes, the window, the sprites, the tiles and CRAM over
// one canvas, decoded here from the VDP's memories (web/md-view.js), with its registers, latch,
// FIFO and DMA under it. The memories are read only on a full refresh and only those the open
// tab draws: while the program runs (light refreshes) the picture keeps the last one read, with
// the beam moving. Hovering the picture says what is under the pointer.

import {
  layout, frameRgba, spriteList, planePixels, pixelSource, vdpLines, cellEntry, nibble, cramTable, indexRgba, hex,
} from "../md-view.js";

const TILES_ROW = 64; // tiles per row in the Tiles tab: 2048 tiles are 512x256 pixels
const SWATCH = 16;
const TABS = ["display", "a", "b", "window", "sprites", "tiles", "cram"];

export default {
  kind: "md-vdp",
  title: "VDP",
  multi: false,
  modes: ["md"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<h3 class="tabs" id="dbgmdtabs"><button data-tab="display" class="on">Display</button><button data-tab="a">Plane A</button>`
      + `<button data-tab="b">Plane B</button><button data-tab="window">Window</button><button data-tab="sprites">Sprites</button>`
      + `<button data-tab="tiles">Tiles</button><button data-tab="cram">CRAM</button>`
      + `<select id="dbgmdpal" aria-label="The tiles' palette" hidden><option value="0">palette 0</option><option value="1">palette 1</option>`
      + `<option value="2">palette 2</option><option value="3">palette 3</option></select></h3>`
      + `<div id="dbgmdview"><canvas id="dbgmdcanvas" width="320" height="224"></canvas><div id="dbgmdinfo" class="t-dim"></div>`
      + `<ul id="dbgmdsprites" hidden></ul><pre id="dbgmdvdplines"></pre></div>`;
    const $ = (id) => root.querySelector("#" + id);
    const canvas = $("dbgmdcanvas"), g = canvas.getContext("2d"), info = $("dbgmdinfo");
    const palSelect = $("dbgmdpal"), spriteUl = $("dbgmdsprites");
    const ImageDataOf = root.ownerDocument.defaultView.ImageData;
    let tab = TABS.includes(ctx.state.tab) ? ctx.state.tab : "display";
    if (ctx.state.pal !== undefined) palSelect.value = String(ctx.state.pal);
    // the last full draw: its picture, what draws over it, and what hovering asks
    let pic = null;
    const images = new Map(); // ImageData by size, reused
    const imageOf = (w, h) => {
      const k = w + "x" + h;
      if (!images.has(k)) images.set(k, new ImageDataOf(w, h));
      return images.get(k);
    };
    let planeBuf = null;

    // the tab's buttons and the controls only it has; the page keeps them across sessions, so a
    // new session starts by showing its own tab
    function applyTab(name) {
      tab = name;
      for (const b of root.querySelectorAll("#dbgmdtabs [data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
      palSelect.hidden = name !== "tiles";
      spriteUl.hidden = name !== "sprites";
      info.textContent = "";
    }
    function setTab(name) {
      applyTab(name);
      redraw();
    }
    for (const b of root.querySelectorAll("#dbgmdtabs [data-tab]")) b.addEventListener("click", () => setTab(b.dataset.tab), { signal: ctx.signal });
    palSelect.addEventListener("change", () => redraw(), { signal: ctx.signal });

    // canvas pixel under the pointer: the canvas keeps its aspect (object-fit: contain)
    canvas.addEventListener("mousemove", (e) => {
      if (!pic?.hover) return;
      const r = canvas.getBoundingClientRect();
      const k = Math.min(r.width / canvas.width, r.height / canvas.height);
      const x = Math.floor((e.clientX - r.left - (r.width - canvas.width * k) / 2) / k);
      const y = Math.floor((e.clientY - r.top - (r.height - canvas.height * k) / 2) / k);
      info.textContent = x >= 0 && y >= 0 && x < canvas.width && y < canvas.height ? pic.hover(x, y) : "";
    }, { signal: ctx.signal });
    canvas.addEventListener("mouseleave", () => { info.textContent = ""; }, { signal: ctx.signal });

    function show(img, overlay, hover) {
      if (canvas.width !== img.width) canvas.width = img.width;
      if (canvas.height !== img.height) canvas.height = img.height;
      pic = { img, overlay, hover };
    }
    function paint(s) {
      if (!pic) return;
      g.putImageData(pic.img, 0, 0);
      pic.overlay?.(s);
    }

    const regsOf = (s) => s.vdp.regs.map((h) => parseInt(h, 16));
    const pri = (p) => (p ? "high" : "low");
    const sourceText = (q) => (q.tile === null ? `${q.layer}: palette ${q.pal} colour ${q.index & 15}`
      : `${q.layer}: tile ${hex(q.tile, 3)} palette ${q.pal} colour ${q.index & 15} ${pri(q.pri)}`);

    // the frame buffer, with what the Display and Sprites tabs need for hovering
    function drawFrame(s, dbg, outline) {
      const r = regsOf(s), L = layout(r);
      const frame = dbg.memory(0, 320 * 240 * 2, "frame"), vram = dbg.memory(0, 0x10000, "vram");
      const vsram = dbg.memory(0, 80, "vsram");
      const img = imageOf(L.width, L.height);
      frameRgba(frame, L.width, L.height, 320, img.data);
      const sprites = spriteList(vram, L.sprites, L.h40);
      const overlay = (now) => {
        if (outline) {
          g.strokeStyle = "#ff4fd8";
          for (const sp of sprites) g.strokeRect(sp.x + 0.5, sp.y + 0.5, sp.w - 1, sp.h - 1);
        }
        // the beam: its line and, on it, its pixel
        const line = now.vdp.line, px = now.vdp.pixel;
        if (line < L.height) {
          g.fillStyle = "#7dff4f80";
          g.fillRect(0, line, L.width, 1);
          if (px < L.width) { g.fillStyle = "#ffffff"; g.fillRect(px - 1, line - 1, 3, 3); }
        }
      };
      show(img, overlay, (x, y) => {
        const w = (frame[(y * 320 + x) * 2] << 8) | frame[(y * 320 + x) * 2 + 1];
        const shade = ["", " shadow", " highlight", ""][(w >> 9) & 3];
        return `(${x},${y}) BGR ${hex(w & 0x1FF, 3)}${shade} · ${sourceText(pixelSource(vram, vsram, r, sprites, x, y))}`;
      });
      if (outline) {
        spriteUl.innerHTML = sprites.map((sp) => `<li>#${String(sp.n).padEnd(3)} (${sp.x},${sp.y}) ${sp.w}x${sp.h} tile ${hex(sp.tile, 3)} `
          + `palette ${sp.pal} ${pri(sp.pri)}${sp.hflip ? " H" : ""}${sp.vflip ? " V" : ""} → ${sp.link}</li>`).join("")
          || `<li class="t-dim">no sprites</li>`;
      }
    }

    function drawPlane(s, dbg) {
      const r = regsOf(s), L = layout(r);
      const vram = dbg.memory(0, 0x10000, "vram"), pal = cramTable(dbg.memory(0, 128, "cram"));
      const [base, w, h, name] = tab === "window" ? [L.window, L.windowW, 32, "window"]
        : tab === "a" ? [L.planeA, L.planeW, L.planeH, "plane A"] : [L.planeB, L.planeW, L.planeH, "plane B"];
      const p = planePixels(vram, base, w, h, planeBuf);
      planeBuf = p.pixels;
      const img = imageOf(p.width, p.height);
      indexRgba(p.pixels, pal, L.bg, img.data);
      show(img, null, (x, y) => {
        const cx = x >> 3, cy = y >> 3, e = cellEntry(vram, base, w, cx, cy);
        return `${name} (${x},${y}) cell ${cx},${cy} at ${hex(base | (((cy * w + cx) * 2) & 0x1FFF), 4)}: tile ${hex(e & 0x7FF, 3)} `
          + `palette ${(e >> 13) & 3} colour ${p.pixels[y * p.width + x] & 15} ${pri(e & 0x8000)}`
          + `${e & 0x800 ? " H" : ""}${e & 0x1000 ? " V" : ""}`;
      });
    }

    function drawTiles(dbg) {
      const vram = dbg.memory(0, 0x10000, "vram"), pal = cramTable(dbg.memory(0, 128, "cram"));
      const p = +palSelect.value, W = TILES_ROW * 8;
      const img = imageOf(W, (2048 / TILES_ROW) * 8), d = img.data;
      for (let n = 0; n < 2048; n++) {
        const ox = (n % TILES_ROW) * 8, oy = Math.floor(n / TILES_ROW) * 8;
        for (let i = 0; i < 64; i++) {
          const c = (p * 16 + nibble(vram, n, i & 7, i >> 3)) * 3, o = ((oy + (i >> 3)) * W + ox + (i & 7)) * 4;
          d[o] = pal[c]; d[o + 1] = pal[c + 1]; d[o + 2] = pal[c + 2]; d[o + 3] = 255;
        }
      }
      show(img, null, (x, y) => {
        const n = (y >> 3) * TILES_ROW + (x >> 3);
        return `tile ${hex(n, 3)} at ${hex(n * 32, 4)} · (${x & 7},${y & 7}) colour ${nibble(vram, n, x & 7, y & 7)}`;
      });
    }

    function drawCram(dbg) {
      const cram = dbg.memory(0, 128, "cram"), pal = cramTable(cram), img = imageOf(16 * SWATCH, 4 * SWATCH), d = img.data;
      for (let y = 0; y < img.height; y++) {
        for (let x = 0; x < img.width; x++) {
          const c = ((y / SWATCH | 0) * 16 + (x / SWATCH | 0)) * 3, o = (y * img.width + x) * 4;
          d[o] = pal[c]; d[o + 1] = pal[c + 1]; d[o + 2] = pal[c + 2]; d[o + 3] = 255;
        }
      }
      show(img, null, (x, y) => {
        const i = (y / SWATCH | 0) * 16 + (x / SWATCH | 0), w = (cram[i * 2] << 8) | cram[i * 2 + 1];
        return `palette ${i >> 4} colour ${i & 15} (CRAM ${hex(i * 2, 2)}): ${hex(w, 4)} · R${(w >> 1) & 7} G${(w >> 5) & 7} B${(w >> 9) & 7}`;
      });
    }

    function drawVdp(s, dbg, light) {
      if (!light) {
        if (tab === "display" || tab === "sprites") drawFrame(s, dbg, tab === "sprites");
        else if (tab === "tiles") drawTiles(dbg);
        else if (tab === "cram") drawCram(dbg);
        else drawPlane(s, dbg);
      }
      paint(s);
      $("dbgmdvdplines").textContent = vdpLines(s.vdp).join("\n");
    }
    const S = () => ctx.session();
    const redraw = ({ light = false } = {}) => {
      const sess = S();
      if (sess?.dbg && sess.state) drawVdp(sess.state, sess.dbg, light);
    };
    ctx.on("refresh", ({ s, light }) => { const dbg = S()?.dbg; if (dbg) drawVdp(s, dbg, light); });
    applyTab(tab);
    redraw();
    return { resized: () => { const s = S()?.state; if (pic && s) paint(s); }, state: () => ({ tab, pal: +palSelect.value }) };
  },
};
