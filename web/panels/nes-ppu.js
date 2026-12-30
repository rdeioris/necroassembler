// The NES's PPU: the frame, the sprites, the pattern tables, the nametables with the scroll and
// palette RAM over one canvas, decoded here from the PPU's memories (web/nes-view.js), with its
// registers, loopy's registers, the beam and the dot's fetch under it, and a "break on" menu of
// the PPU's breakpoints (NES.breakMenu), this window's, kept in its layout. Only the memories the
// open tab draws are read: the frame on every refresh, so the picture follows the program as it
// runs a frame at a time; the others only on a full one. Hovering the picture says what is under
// the pointer.

import {
  NES, frameRgba, tilePixel, attribute, nametablePixels, scrollOf, paletteTable, oamList, ppuLines, hex,
} from "../nes-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";

const OWNER = "nes-ppu";
const SWATCH = 16;
const TABS = [["display", "Display"], ["sprites", "Sprites"], ["patterns", "Patterns"], ["nametables", "Nametables"], ["palette", "Palette"]];

export default {
  kind: "nes-ppu",
  title: "PPU",
  multi: false,
  modes: ["nes"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<h3 class="tabs nes-tabs">${TABS.map(([t, l]) => `<button data-tab="${t}">${l}</button>`).join("")}`
      + `<select class="nes-pal" aria-label="The pattern tables' palette">`
      + [0, 1, 2, 3, 4, 5, 6, 7].map((p) => `<option value="${p}">${p < 4 ? "background" : "sprite"} palette ${p & 3}</option>`).join("")
      + `</select></h3>`
      + `<div class="nes-view"><canvas width="256" height="240"></canvas><div class="nes-info t-dim"></div>`
      + `<ul class="nes-oam"></ul><pre class="nes-lines"></pre>`
      + `<div class="dbg-row nes-break"><span class="t-dim">break on</span> ${breakMenuHtml(NES.breakMenu)}</div></div>`;
    const $ = (sel) => root.querySelector(sel);
    const canvas = $("canvas"), g = canvas.getContext("2d"), info = $(".nes-info");
    const palSelect = $(".nes-pal"), oamUl = $(".nes-oam");
    const ImageDataOf = root.ownerDocument.defaultView.ImageData;
    const S = () => ctx.session();
    let tab = TABS.some(([t]) => t === ctx.state.tab) ? ctx.state.tab : "display";
    if (ctx.state.pal !== undefined) palSelect.value = String(ctx.state.pal);
    const menu = bindBreakMenu($(".nes-break"), NES.breakMenu, ctx.state.breaks, () => apply(), ctx.signal);
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);

    // the last full draw: its picture, what draws over it, and what hovering asks
    let pic = null;
    const images = new Map();
    const imageOf = (w, h) => {
      const k = w + "x" + h;
      if (!images.has(k)) images.set(k, new ImageDataOf(w, h));
      return images.get(k);
    };
    let ntBuf;

    function applyTab(name) {
      tab = name;
      for (const b of root.querySelectorAll(".nes-tabs [data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
      palSelect.hidden = name !== "patterns";
      oamUl.hidden = name !== "sprites";
      info.textContent = "";
    }
    for (const b of root.querySelectorAll(".nes-tabs [data-tab]")) {
      b.addEventListener("click", () => { applyTab(b.dataset.tab); redraw(); }, { signal: ctx.signal });
    }
    palSelect.addEventListener("change", () => redraw(), { signal: ctx.signal });

    // the canvas pixel under the pointer: the canvas keeps its aspect (object-fit: contain)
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

    const ctrlOf = (s) => parseInt(s.ppu.ctrl, 16);
    const flips = (sp) => `${sp.hflip ? " H" : ""}${sp.vflip ? " V" : ""}`;

    // the frame, with the beam; on the Sprites tab the sprites outlined and listed
    function drawFrame(s, dbg, outline) {
      const frame = dbg.memory(0, 256 * 240 * 2, "frame"), img = imageOf(256, 240);
      frameRgba(frame, img.data);
      const ctrl = ctrlOf(s), sprites = outline ? oamList(dbg.memory(0, 256, "oam"), (ctrl & 0x20) !== 0, ctrl & 0x08) : [];
      const overlay = (now) => {
        g.strokeStyle = "#ff4fd8";
        for (const sp of sprites) if (sp.y <= 239) g.strokeRect(sp.x + 0.5, sp.y + 0.5, 7, sp.h - 1);
        const line = now.ppu.line, dot = now.ppu.dot;
        if (line < 240) {
          g.fillStyle = "#7dff4f80";
          g.fillRect(0, line, 256, 1);
          if (dot >= 1 && dot <= 256) { g.fillStyle = "#ffffff"; g.fillRect(dot - 2, line - 1, 3, 3); }
        }
      };
      show(img, overlay, (x, y) => {
        const p = frame[(y * 256 + x) * 2] | (frame[(y * 256 + x) * 2 + 1] << 8);
        const under = sprites.filter((sp) => sp.y <= 239 && x >= sp.x && x < sp.x + 8 && y >= sp.y && y < sp.y + sp.h).map((sp) => "#" + sp.n);
        return `(${x},${y}) colour ${hex(p & 0x3F, 2)}${p >> 6 ? ` emphasis ${p >> 6}` : ""}${under.length ? " · sprites " + under.join(" ") : ""}`;
      });
      if (outline) {
        oamUl.innerHTML = sprites.map((sp) => `<li class="${sp.y > 239 ? "t-dim" : ""}">#${String(sp.n).padEnd(3)} (${sp.x},${sp.y}) tile ${hex(sp.tile, 3)}`
          + ` palette ${sp.pal} ${sp.behind ? "behind" : "front"}${flips(sp)}${sp.y > 239 ? " · off screen" : ""}</li>`).join("");
      }
    }

    // both pattern tables side by side, 16 x 16 tiles each, in the chosen palette
    function drawPatterns(dbg) {
      const chr = dbg.memory(0, 0x2000, "ppu"), pal = paletteTable(dbg.memory(0x3F00, 32, "ppu"));
      const p = +palSelect.value, img = imageOf(256, 128), d = img.data;
      for (let y = 0; y < 128; y++) {
        for (let x = 0; x < 256; x++) {
          const n = (x >> 7) * 256 + (y >> 3) * 16 + ((x & 127) >> 3), c = tilePixel(chr, n, x & 7, y & 7);
          const k = (c ? p * 4 + c : 0) * 3, o = (y * 256 + x) * 4;
          d[o] = pal[k]; d[o + 1] = pal[k + 1]; d[o + 2] = pal[k + 2]; d[o + 3] = 255;
        }
      }
      show(img, null, (x, y) => {
        const n = (x >> 7) * 256 + (y >> 3) * 16 + ((x & 127) >> 3);
        return `table ${hex((n >> 8) * 0x1000, 4)} tile ${hex(n & 255, 2)} at ${hex(n * 16, 4)} · (${x & 7},${y & 7}) colour ${tilePixel(chr, n, x & 7, y & 7)}`;
      });
    }

    // the four nametables as the mirroring shows them, the scroll's 256 x 240 window outlined
    function drawNametables(s, dbg) {
      const chr = dbg.memory(0, 0x2000, "ppu"), vram = dbg.memory(0x2000, 0x1000, "ppu");
      const pal = paletteTable(dbg.memory(0x3F00, 32, "ppu")), bgTable = ctrlOf(s) & 0x10;
      ntBuf = nametablePixels(vram, chr, bgTable, ntBuf);
      const img = imageOf(512, 480), d = img.data;
      for (let i = 0; i < 512 * 480; i++) {
        const k = ntBuf[i] * 3, o = i * 4;
        d[o] = pal[k]; d[o + 1] = pal[k + 1]; d[o + 2] = pal[k + 2]; d[o + 3] = 255;
      }
      const overlay = (now) => {
        const sc = scrollOf(parseInt(now.ppu.t, 16), +now.ppu.x);
        g.strokeStyle = "#ff4fd8";
        // the window wraps round the four tables: up to four pieces
        for (const dx of [0, -512]) for (const dy of [0, -480]) g.strokeRect(sc.x + dx + 0.5, sc.y + dy + 0.5, 255, 239);
        g.strokeStyle = "#ffffff40";
        g.beginPath(); g.moveTo(256, 0); g.lineTo(256, 480); g.moveTo(0, 240); g.lineTo(512, 240); g.stroke();
      };
      show(img, overlay, (x, y) => {
        const q = (y >= 240 ? 2 : 0) + (x >= 256 ? 1 : 0), cx = (x & 255) >> 3, cy = Math.floor((y % 240) / 8), nt = q * 0x400;
        const a = 0x2000 + nt + cy * 32 + cx;
        return `nametable ${q} (${hex(0x2000 + nt, 4)}) tile ${cx},${cy} at ${hex(a, 4)} = ${hex(vram[a - 0x2000], 2)}`
          + ` · palette ${attribute(vram, nt, cx, cy)} (attribute ${hex(0x23C0 + nt + (cy >> 2) * 8 + (cx >> 2), 4)})`;
      });
    }

    function drawPalette(s, dbg) {
      const raw = dbg.memory(0x3F00, 32, "ppu"), pal = paletteTable(raw), img = imageOf(16 * SWATCH, 2 * SWATCH), d = img.data;
      for (let y = 0; y < img.height; y++) {
        for (let x = 0; x < img.width; x++) {
          const k = ((y / SWATCH | 0) * 16 + (x / SWATCH | 0)) * 3, o = (y * img.width + x) * 4;
          d[o] = pal[k]; d[o + 1] = pal[k + 1]; d[o + 2] = pal[k + 2]; d[o + 3] = 255;
        }
      }
      show(img, null, (x, y) => {
        const i = (y / SWATCH | 0) * 16 + (x / SWATCH | 0);
        return `${i < 16 ? "background" : "sprite"} palette ${(i >> 2) & 3} colour ${i & 3} ($${hex(0x3F00 + i, 4)}): ${hex(raw[i] & 0x3F, 2)}`
          + `${i & 3 ? "" : i >= 16 ? ` (mirror of $${hex(i - 16 + 0x3F00, 4)})` : i ? " (not drawn: colour 0 is $3F00's)" : " (the backdrop)"}`;
      });
    }

    function draw(s, dbg, light) {
      if (tab === "display" || tab === "sprites") drawFrame(s, dbg, tab === "sprites");
      else if (!light) {
        if (tab === "patterns") drawPatterns(dbg);
        else if (tab === "nametables") drawNametables(s, dbg);
        else drawPalette(s, dbg);
      }
      paint(s);
      $(".nes-lines").textContent = ppuLines(s.ppu).join("\n");
    }
    const redraw = ({ light = false } = {}) => {
      const sess = S();
      if (sess?.dbg && sess.state) draw(sess.state, sess.dbg, light);
    };
    ctx.on("refresh", ({ s, light }) => { const dbg = S()?.dbg; if (dbg) draw(s, dbg, light); });
    applyTab(tab);
    apply();
    redraw();
    return {
      unmount() { S()?.setExtraBreakpoints([], OWNER); },
      resized: () => { const s = S()?.state; if (pic && s) paint(s); },
      state: () => ({ tab, pal: +palSelect.value, breaks: menu.breaks() }),
    };
  },
};
