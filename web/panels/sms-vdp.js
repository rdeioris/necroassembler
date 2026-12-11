// The Master System's and the Game Gear's VDP: the display, the name table, the sprites, the tiles
// and CRAM over one canvas (in a TMS9918 mode, that mode's tables instead of the name table),
// decoded here from the VDP's memories (web/sms-view.js), with its registers, latch, counters,
// line counter and slot under it. The Display tab shows the frame buffer with its borders, or
// cropped to the active display; the Game Gear's LCD window is outlined, and the beam marked. The
// memories are read only on a full refresh and only those the open tab draws: while the program
// runs (light refreshes) the picture keeps the last one read, with the beam moving. Hovering the
// picture says what is under the pointer. "break on" offers the VDP's breakpoints, this window's,
// kept in its layout. Nothing here is the playground's own, so the VS Code panel can mount it.

import {
  SMS, geometry, frameRgba, fbWord, fbText, FB_WIDTH, FB_LINES, GG_WINDOW, cramTable, cramText, tmsTable, layout, legacyLayout,
  namePixels, nameEntry, cellWord, scrollWindow, spriteList, lineSprites, pixelSource, tilePixel, legacyPixels, indexRgba,
  vdpLines, isLegacy, hex,
} from "../sms-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";

const OWNER = "sms-vdp";
const TILES_ROW = 32; // tiles per row in the Tiles tab: 512 tiles are 256x128 pixels
const SWATCH = 16;
const TABS = ["display", "names", "sprites", "tiles", "cram"];

export default {
  kind: "sms-vdp",
  title: "VDP",
  multi: false,
  modes: ["sms"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<h3 class="tabs" id="dbgsmstabs"><button data-tab="display" class="on">Display</button>`
      + `<button data-tab="names">Name table</button><button data-tab="sprites">Sprites</button>`
      + `<button data-tab="tiles">Tiles</button><button data-tab="cram">CRAM</button>`
      + ` <label class="t-check" id="dbgsmscroplabel" title="Only the active display, without the borders"><input type="checkbox" id="dbgsmscrop"> cropped</label>`
      + `<select id="dbgsmspal" aria-label="The tiles' palette" hidden><option value="0">background palette</option><option value="1">sprite palette</option></select></h3>`
      + `<div class="dbg-row"><span id="dbgsmsbreak"><span class="t-dim">break on</span> ${breakMenuHtml(SMS.vdpBreakMenu)}</span></div>`
      + `<div id="dbgsmsview"><canvas id="dbgsmscanvas" width="284" height="243"></canvas><div id="dbgsmsinfo" class="t-dim"></div>`
      + `<ul id="dbgsmssprites" hidden></ul><pre id="dbgsmsvdplines"></pre></div>`;
    const $ = (id) => root.querySelector("#" + id);
    const canvas = $("dbgsmscanvas"), g = canvas.getContext("2d"), info = $("dbgsmsinfo");
    const palSelect = $("dbgsmspal"), spriteUl = $("dbgsmssprites"), crop = $("dbgsmscrop"), namesTab = root.querySelector('[data-tab="names"]');
    const ImageDataOf = root.ownerDocument.defaultView.ImageData;
    const S = () => ctx.session();
    let tab = TABS.includes(ctx.state.tab) ? ctx.state.tab : "display";
    if (ctx.state.pal !== undefined) palSelect.value = String(ctx.state.pal);
    crop.checked = !!ctx.state.crop;
    const menu = bindBreakMenu($("dbgsmsbreak"), SMS.vdpBreakMenu, ctx.state.breaks, () => S()?.setExtraBreakpoints(menu.list(), OWNER), ctx.signal);
    let pic = null;
    const images = new Map();
    const imageOf = (w, h) => {
      const k = w + "x" + h;
      if (!images.has(k)) images.set(k, new ImageDataOf(w, h));
      return images.get(k);
    };
    let nameBuf = null;

    function applyTab(name) {
      tab = name;
      for (const b of root.querySelectorAll("#dbgsmstabs [data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
      palSelect.hidden = name !== "tiles";
      spriteUl.hidden = name !== "sprites";
      info.textContent = "";
    }
    const setTab = (name) => { applyTab(name); redraw(); };
    for (const b of root.querySelectorAll("#dbgsmstabs [data-tab]")) b.addEventListener("click", () => setTab(b.dataset.tab), { signal: ctx.signal });
    palSelect.addEventListener("change", () => redraw(), { signal: ctx.signal });
    crop.addEventListener("change", () => redraw(), { signal: ctx.signal });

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
    const gg = (s) => s.options?.model === "gg";
    const srcText = (q) => (q.tile === null ? `${q.layer}: colour ${q.colour} of the sprite palette`
      : `${q.layer}: tile ${hex(q.tile, 3)} ${q.pal ? "sprite" : "background"} palette colour ${q.colour}${q.pri ? " · priority" : ""}`);

    // the frame buffer, with the sprites outlined on the Sprites tab
    function drawFrame(s, dbg, sprites) {
      const r = regsOf(s), height = s.vdp.height, L = layout(r, height);
      const geo = geometry(s.options.video, height, !crop.checked);
      const fb = dbg.memory(0, FB_WIDTH * FB_LINES * 2, "frame"), vram = dbg.memory(0, 0x4000, "vram");
      const img = imageOf(geo.width, geo.height);
      frameRgba(fb, geo, img.data);
      const list = isLegacy(s.vdp.mode) ? [] : spriteList(vram, L, height);
      const overlay = (now) => {
        if (gg(now)) {
          g.strokeStyle = "#ffd84f";
          g.strokeRect(geo.ax + GG_WINDOW.x - 0.5, geo.ay + GG_WINDOW.y - 0.5, GG_WINDOW.w + 1, GG_WINDOW.h + 1);
        }
        if (sprites) {
          const marked = new Set(lineSprites(list, now.vdp.line).map((sp) => sp.n));
          for (const sp of list) {
            g.strokeStyle = marked.has(sp.n) ? "#7dff4f" : "#ff4fd8";
            g.strokeRect(geo.ax + sp.x + 0.5, geo.ay + sp.y + 0.5, sp.w - 1, sp.h - 1);
          }
        }
        // the beam: its line and, on it, its pixel
        const y = geo.yOf(now.vdp.line), x = ((now.vdp.pixel + 13) % FB_WIDTH) - geo.x0;
        if (y >= 0 && y < geo.height) {
          g.fillStyle = "#7dff4f80";
          g.fillRect(0, y, geo.width, 1);
          if (x >= 0 && x < geo.width) { g.fillStyle = "#ffffff"; g.fillRect(x - 1, y - 1, 3, 3); }
        }
      };
      show(img, overlay, (x, y) => {
        const row = geo.rowOf(y), w = fbWord(fb, (row * FB_WIDTH + geo.x0 + x) * 2);
        const ax = x - geo.ax, ay = y - geo.ay;
        const active = ax >= 0 && ax < 256 && ay >= 0 && ay < height;
        const at = active ? `(${ax},${ay})` : `line ${row}`;
        const src = active && !isLegacy(s.vdp.mode) ? ` · ${srcText(pixelSource(vram, L, list, ax, ay, height))}` : "";
        return `${at} ${fbText(w)}${src}`;
      });
      if (sprites) {
        const marked = new Set(lineSprites(list, s.vdp.line).map((sp) => sp.n));
        spriteUl.innerHTML = list.map((sp) => `<li${marked.has(sp.n) ? ` class="on" title="on line ${s.vdp.line}"` : ""}>#${String(sp.n).padEnd(3)} `
          + `(${sp.x},${sp.y}) ${sp.w}x${sp.h} tile ${hex(sp.tile, 3)}${marked.has(sp.n) ? " ◀ this line" : ""}</li>`).join("")
          || `<li class="t-dim">${isLegacy(s.vdp.mode) ? "the TMS9918 modes' sprites aren't listed" : "no sprites"}</li>`;
      }
    }

    function drawNames(s, dbg) {
      const r = regsOf(s), height = s.vdp.height, L = layout(r, height);
      const vram = dbg.memory(0, 0x4000, "vram"), cram = dbg.memory(0, 64, "cram"), pal = cramTable(cram, gg(s));
      const p = namePixels(vram, L.names, L.rows, nameBuf);
      nameBuf = p.pixels;
      const img = imageOf(p.width, p.height);
      indexRgba(p.pixels, pal, img.data);
      const win = scrollWindow(L, height);
      show(img, () => {
        g.strokeStyle = "#ffd84f";
        for (const [x, y, w, h] of win) g.strokeRect(x + 0.5, y + 0.5, w - 1, h - 1);
      }, (x, y) => {
        const cx = x >> 3, cy = y >> 3, w = cellWord(vram, L.names, cx, cy), e = nameEntry(w);
        return `name table (${x},${y}) cell ${cx},${cy} at ${hex((L.names + (cy * 32 + cx) * 2) & 0x3FFF, 4)} = ${hex(w, 4)}: tile ${hex(e.tile, 3)} `
          + `${e.pal ? "sprite" : "background"} palette colour ${p.pixels[y * p.width + x] & 15}${e.pri ? " · priority" : ""}`
          + `${e.hflip ? " H" : ""}${e.vflip ? " V" : ""} · scroll ${L.hscroll},${L.vscroll}`;
      });
    }

    // a TMS9918 mode's screen from its tables, colour 0 the backdrop's
    function drawTables(s, dbg) {
      const r = regsOf(s), T = legacyLayout(r);
      const vram = dbg.memory(0, 0x4000, "vram"), pal = tmsTable(dbg.memory(0, 64, "cram"), gg(s));
      const px = legacyPixels(vram, r, s.vdp.mode), img = imageOf(256, 192);
      indexRgba(px, pal, img.data, T.bg);
      show(img, null, (x, y) => `${s.vdp.mode} (${x},${y}) colour ${px[y * 256 + x]} · name table ${hex(T.names, 4)} · patterns ${hex(T.patterns, 4)}`
        + ` · colours ${hex(T.colours, 4)} · sprites ${hex(T.sprites, 4)} (patterns ${hex(T.spritePatterns, 4)})`);
    }

    function drawTiles(s, dbg) {
      const vram = dbg.memory(0, 0x4000, "vram"), pal = cramTable(dbg.memory(0, 64, "cram"), gg(s));
      const p = +palSelect.value, W = TILES_ROW * 8, legacy = isLegacy(s.vdp.mode);
      const img = imageOf(W, (512 / TILES_ROW) * 8), d = img.data;
      // in a TMS9918 mode, VRAM as 2048 one-bit patterns of 8 bytes (only the first 512 fit): white on black
      for (let n = 0; n < 512; n++) {
        const ox = (n % TILES_ROW) * 8, oy = Math.floor(n / TILES_ROW) * 8;
        for (let i = 0; i < 64; i++) {
          const o = ((oy + (i >> 3)) * W + ox + (i & 7)) * 4;
          if (legacy) {
            const v = (vram[(n * 8 + (i >> 3)) & 0x3FFF] >> (7 - (i & 7))) & 1 ? 255 : 0;
            d[o] = v; d[o + 1] = v; d[o + 2] = v; d[o + 3] = 255;
          } else {
            const c = (p * 16 + tilePixel(vram, n, i & 7, i >> 3)) * 3;
            d[o] = pal[c]; d[o + 1] = pal[c + 1]; d[o + 2] = pal[c + 2]; d[o + 3] = 255;
          }
        }
      }
      show(img, null, (x, y) => {
        const n = (y >> 3) * TILES_ROW + (x >> 3);
        return legacy ? `pattern ${hex(n, 3)} at ${hex(n * 8, 4)} · (${x & 7},${y & 7})`
          : `tile ${hex(n, 3)} at ${hex(n * 32, 4)} · (${x & 7},${y & 7}) colour ${tilePixel(vram, n, x & 7, y & 7)}`;
      });
    }

    function drawCram(s, dbg) {
      const cram = dbg.memory(0, 64, "cram"), pal = cramTable(cram, gg(s)), img = imageOf(16 * SWATCH, 2 * SWATCH), d = img.data;
      for (let y = 0; y < img.height; y++) {
        for (let x = 0; x < img.width; x++) {
          const c = ((y / SWATCH | 0) * 16 + (x / SWATCH | 0)) * 3, o = (y * img.width + x) * 4;
          d[o] = pal[c]; d[o + 1] = pal[c + 1]; d[o + 2] = pal[c + 2]; d[o + 3] = 255;
        }
      }
      show(img, null, (x, y) => {
        const i = (y / SWATCH | 0) * 16 + (x / SWATCH | 0);
        return `${i < 16 ? "background" : "sprite"} palette colour ${i & 15} (CRAM ${hex(gg(s) ? i * 2 : i, 2)}): ${cramText(cram, gg(s), i)}`;
      });
    }

    function drawVdp(s, dbg, light) {
      const legacy = isLegacy(s.vdp.mode);
      namesTab.textContent = legacy ? "Tables" : "Name table";
      if (!light) {
        if (tab === "display" || tab === "sprites") drawFrame(s, dbg, tab === "sprites");
        else if (tab === "names") (legacy ? drawTables : drawNames)(s, dbg);
        else if (tab === "tiles") drawTiles(s, dbg);
        else drawCram(s, dbg);
      }
      paint(s);
      $("dbgsmsvdplines").textContent = vdpLines(s.vdp).join("\n");
    }
    const redraw = ({ light = false } = {}) => {
      const sess = S();
      if (sess?.dbg && sess.state) drawVdp(sess.state, sess.dbg, light);
    };
    ctx.on("refresh", ({ s, light }) => { const dbg = S()?.dbg; if (dbg && root.offsetParent !== null) drawVdp(s, dbg, light); });
    applyTab(tab);
    S()?.setExtraBreakpoints(menu.list(), OWNER);
    redraw();
    return {
      unmount() { S()?.setExtraBreakpoints([], OWNER); },
      resized: () => redraw(),
      state: () => ({ tab, pal: +palSelect.value, crop: crop.checked, breaks: menu.breaks() }),
    };
  },
};
