// The C64's VIC-II: the frame cropped to the visible area (the 16 colours, web/c64-view.js) with
// the beam; the sprites outlined over it and listed; the screen as the current mode draws it from
// screen, character (or bitmap) and colour memory; the character set; each sprite's data. Under
// it, the mode and the registers decoded, the sequencer (badline, display or idle, VC, VCBASE,
// RC), BA and the VIC's accesses, the border flip-flops and the interrupts, and a "break on" menu
// of the VIC-II's breakpoints (C64.breakMenu), this window's, kept in its layout. The frame is
// read on every refresh, so the picture follows the program as it runs; the memories only on a
// full one. The picture takes typed keys too (the class `dbg-keys`, as the Keyboard window).

import {
  C64, visibleRgba, codesRgba, screenCodes, charsetCodes, spritePixels, spriteBox, vicLines, spriteText, PALETTE, COLOUR_NAMES,
  FRAME_WIDTH, VISIBLE_LINES, VISIBLE_X, VISIBLE_Y, VISIBLE_WIDTH, VISIBLE_HEIGHT, columnOfCycle, hex,
} from "../c64-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";

const OWNER = "c64-vic";
const TABS = [["display", "Display"], ["sprites", "Sprites"], ["screen", "Screen"], ["charset", "Characters"], ["data", "Sprite data"]];

export default {
  kind: "c64-vic",
  title: "VIC-II",
  multi: false,
  modes: ["c64"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<h3 class="tabs c64-tabs">${TABS.map(([t, l]) => `<button data-tab="${t}">${l}</button>`).join("")}</h3>`
      + `<div class="c64-view"><canvas class="dbg-keys" tabindex="0" width="${VISIBLE_WIDTH}" height="${VISIBLE_HEIGHT}" title="Click, then type while the program runs"></canvas>`
      + `<div class="c64-info t-dim"></div><ul class="c64-sprites"></ul><pre class="c64-lines"></pre>`
      + `<div class="dbg-row c64-break"><span class="t-dim">break on</span> ${breakMenuHtml(C64.breakMenu)}</div></div>`;
    const $ = (sel) => root.querySelector(sel);
    const canvas = $("canvas"), g = canvas.getContext("2d"), info = $(".c64-info"), list = $(".c64-sprites");
    const ImageDataOf = root.ownerDocument.defaultView.ImageData;
    const S = () => ctx.session();
    let tab = TABS.some(([t]) => t === ctx.state.tab) ? ctx.state.tab : "display";
    const menu = bindBreakMenu($(".c64-break"), C64.breakMenu, ctx.state.breaks, () => apply(), ctx.signal);
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    let pic = null;
    const images = new Map();
    const imageOf = (w, h) => {
      const k = w + "x" + h;
      if (!images.has(k)) images.set(k, new ImageDataOf(w, h));
      return images.get(k);
    };

    function applyTab(name) {
      tab = name;
      for (const b of root.querySelectorAll(".c64-tabs [data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
      list.hidden = name !== "sprites" && name !== "data";
      info.textContent = "";
    }
    for (const b of root.querySelectorAll(".c64-tabs [data-tab]")) {
      b.addEventListener("click", () => { applyTab(b.dataset.tab); redraw(); }, { signal: ctx.signal });
    }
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
    const regsOf = (s) => s.vic.regs.map((v) => parseInt(v, 16));
    const name = (c) => `${c & 15} (${COLOUR_NAMES[c & 15]})`;

    // the visible area, with the beam; on the Sprites tab the sprites outlined
    function drawFrame(s, dbg, outline) {
      // the visible lines only (the API hands out a new array each read: the fewer bytes, the better)
      const frame = dbg.memory(...VISIBLE_LINES, "frame"), img = imageOf(VISIBLE_WIDTH, VISIBLE_HEIGHT);
      visibleRgba(frame, img.data, VISIBLE_Y);
      const boxes = outline ? s.vic.sprites.map((sp, n) => ({ n, on: sp.on, ...spriteBox(sp) })).filter((b) => b.on) : [];
      show(img, (now) => {
        g.strokeStyle = "#ff4fd8";
        for (const b of boxes) g.strokeRect(b.x - VISIBLE_X + 0.5, b.y - VISIBLE_Y + 0.5, b.w - 1, b.h - 1);
        const y = now.scanline - VISIBLE_Y, x = columnOfCycle(now.h) - VISIBLE_X;
        if (y >= 0 && y < VISIBLE_HEIGHT) {
          g.fillStyle = "#7dff4f80";
          g.fillRect(0, y, VISIBLE_WIDTH, 1);
          g.fillStyle = "#ffffff";
          g.fillRect(x, y - 1, 8, 3);
        }
      }, (x, y) => {
        const fx = x + VISIBLE_X, fy = y + VISIBLE_Y, X = (fx + 0x194) % 0x1F8;
        const under = boxes.filter((b) => fx >= b.x && fx < b.x + b.w && fy >= b.y && fy < b.y + b.h).map((b) => "#" + b.n);
        return `line ${hex(fy, 3)} X ${hex(X, 3)} (cycle ${Math.floor(fx / 8) + 1}): colour ${name(frame[y * FRAME_WIDTH + fx])}`
          + `${under.length ? " · sprites " + under.join(" ") : ""}`;
      });
      if (outline) listSprites(s);
    }

    // the display window from memory, in the current mode
    function drawScreen(s, dbg) {
      const vic = dbg.memory(0, 0x4000, "vic"), color = dbg.memory(0, 1024, "color"), regs = regsOf(s);
      const screen = parseInt(s.vic.screen, 16), graphics = parseInt(s.vic.graphics, 16);
      const codes = screenCodes(vic, color, regs, screen, graphics), img = imageOf(320, 200);
      codesRgba(codes, img.data);
      show(img, null, (x, y) => {
        const i = (y >> 3) * 40 + (x >> 3);
        return `row ${y >> 3} column ${x >> 3}: screen +${hex(screen + i, 4)} = ${hex(vic[screen + i], 2)} · colour RAM ${name(color[i])}`
          + ` · pixel ${name(codes[y * 320 + x])}`;
      });
    }

    // the 256 characters at the characters' address (in a text mode) in white on the background
    function drawCharset(s, dbg) {
      const vic = dbg.memory(0, 0x4000, "vic"), base = parseInt(s.vic.graphics, 16) & 0x3800;
      const img = imageOf(128, 128);
      codesRgba(charsetCodes(vic, base, 1, s.vic.colours.background[0].n), img.data);
      show(img, null, (x, y) => {
        const n = (y >> 3) * 16 + (x >> 3);
        return `character ${hex(n, 2)} at +${hex(base + n * 8, 4)} · row ${y & 7} = ${hex(vic[base + n * 8 + (y & 7)], 2)}`;
      });
    }

    // the 8 sprites' data side by side, each in its colours, on dark grey where transparent
    function drawData(s, dbg) {
      const vic = dbg.memory(0, 0x4000, "vic"), mc = s.vic.colours.sprite_multicolour.map((c) => c.n);
      const img = imageOf(8 * 26, 21), d = img.data;
      d.fill(0);
      s.vic.sprites.forEach((sp, n) => {
        const px = spritePixels(vic, parseInt(sp.data, 16), sp.colour.n, sp.multicolour, mc[0], mc[1]);
        for (let y = 0; y < 21; y++) {
          for (let x = 0; x < 24; x++) {
            const v = px[y * 24 + x], [r, gg, b] = v ? PALETTE[v - 1] : [0x22, 0x22, 0x22], o = (y * 8 * 26 + n * 26 + x) * 4;
            d[o] = r; d[o + 1] = gg; d[o + 2] = b; d[o + 3] = 255;
          }
        }
      });
      show(img, null, (x, y) => {
        const n = Math.floor(x / 26), sp = s.vic.sprites[n];
        return sp && x % 26 < 24 ? `sprite ${n}: data +${sp.data}, byte +${hex(parseInt(sp.data, 16) + y * 3 + ((x % 26) >> 3), 4)}` : "";
      });
      listSprites(s);
    }

    // the sprites' list, rebuilt only when it changed
    let listed = "";
    function listSprites(s) {
      const html = s.vic.sprites.map((sp, n) => `<li class="${sp.on ? "" : "t-dim"}">${spriteText(sp, n)}</li>`).join("");
      if (html !== listed) list.innerHTML = listed = html;
    }

    function draw(s, dbg, light) {
      if (tab === "display" || tab === "sprites") drawFrame(s, dbg, tab === "sprites");
      else if (!light) {
        if (tab === "screen") drawScreen(s, dbg);
        else if (tab === "charset") drawCharset(s, dbg);
        else drawData(s, dbg);
      }
      paint(s);
      $(".c64-lines").textContent = vicLines(s).join("\n");
    }
    const redraw = () => {
      const sess = S();
      if (sess?.dbg && sess.state) draw(sess.state, sess.dbg, false);
    };
    ctx.on("refresh", ({ s, light }) => { const dbg = S()?.dbg; if (dbg) draw(s, dbg, light); });
    applyTab(tab);
    apply();
    redraw();
    return {
      unmount() { S()?.setExtraBreakpoints([], OWNER); },
      resized: () => { const s = S()?.state; if (pic && s) paint(s); },
      state: () => ({ tab, breaks: menu.breaks() }),
    };
  },
};
