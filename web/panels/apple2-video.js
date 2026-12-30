// The Apple II's video: the picture the scanner made (the frame's raw bytes and each line's mode,
// coloured by web/apple2-view.js exactly as the Rust side does) with the beam; or, read from
// memory whatever the switches say, the text page as characters, the lo-res page and the hi-res
// page, page 1 or 2. Under it, the switches, the scanner and the line under the pointer's mode,
// and a "break on" menu of the soft switches (APPLE2.breakMenu), this window's, kept in its
// layout. The frame (7,872 bytes) is read on every refresh, so the picture follows the program
// as it runs; the pages only on a full one (while it runs they keep the last read). The picture takes typed keys too (the
// class `dbg-keys`, as the Keyboard window): click it while the program runs and type.

import {
  APPLE2, frameRgba, pageFrame, textPage, modeText, lineDots, lineColours, COLOUR_NAMES, DOTS, ROWS, COLUMNS, FRAME_SIZE,
  MODE_OFFSET, hex,
} from "../apple2-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";

const OWNER = "apple2-video";
const TABS = [["display", "Display"], ["text", "Text page"], ["lores", "Lo-res page"], ["hires", "Hi-res page"]];

export default {
  kind: "apple2-video",
  title: "Video",
  multi: false,
  modes: ["apple2"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<h3 class="tabs a2-tabs">${TABS.map(([t, l]) => `<button data-tab="${t}">${l}</button>`).join("")}`
      + `<select class="a2-page" aria-label="Which page"><option value="0">the page shown</option><option value="1">page 1</option><option value="2">page 2</option></select></h3>`
      + `<div class="a2-view"><canvas class="dbg-keys" tabindex="0" width="${DOTS}" height="${ROWS}" title="Click, then type while the program runs"></canvas>`
      + `<pre class="a2-text" hidden></pre><div class="a2-info t-dim"></div><pre class="a2-lines"></pre>`
      + `<div class="dbg-row a2-break"><span class="t-dim">break on</span> ${breakMenuHtml(APPLE2.breakMenu)}</div></div>`;
    const $ = (sel) => root.querySelector(sel);
    const canvas = $("canvas"), g = canvas.getContext("2d"), info = $(".a2-info"), textPre = $(".a2-text"), pageSel = $(".a2-page");
    const ImageDataOf = root.ownerDocument.defaultView.ImageData;
    let img = null;
    const S = () => ctx.session();
    let tab = TABS.some(([t]) => t === ctx.state.tab) ? ctx.state.tab : "display";
    if (ctx.state.page !== undefined) pageSel.value = String(ctx.state.page);
    const menu = bindBreakMenu($(".a2-break"), APPLE2.breakMenu, ctx.state.breaks, () => apply(), ctx.signal);
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    let frame = null; // what is drawn: the frame, or a page made into one

    function applyTab(name) {
      tab = name;
      for (const b of root.querySelectorAll(".a2-tabs [data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
      pageSel.hidden = name === "display";
      canvas.hidden = name === "text";
      textPre.hidden = name !== "text";
      info.textContent = "";
    }
    for (const b of root.querySelectorAll(".a2-tabs [data-tab]")) {
      b.addEventListener("click", () => { applyTab(b.dataset.tab); redraw(); }, { signal: ctx.signal });
    }
    pageSel.addEventListener("change", () => redraw(), { signal: ctx.signal });

    canvas.addEventListener("mousemove", (e) => {
      if (!frame) return;
      const r = canvas.getBoundingClientRect();
      const x = Math.floor(((e.clientX - r.left) / r.width) * DOTS), y = Math.floor(((e.clientY - r.top) / r.height) * ROWS);
      if (x < 0 || y < 0 || x >= DOTS || y >= ROWS) return void (info.textContent = "");
      const col = Math.floor(x / 14), byte = frame[y * COLUMNS + col], { dots, colour } = lineDots(frame, y);
      const c = lineColours(dots, colour)[x];
      info.textContent = `line ${y} column ${col}: ${hex(byte, 2)} · ${modeText(frame[MODE_OFFSET + y])} · dot ${x}: ${COLOUR_NAMES[c]}`;
    }, { signal: ctx.signal });
    canvas.addEventListener("mouseleave", () => { info.textContent = ""; }, { signal: ctx.signal });

    function paint(s) {
      if (!frame || canvas.hidden) return;
      g.putImageData(img, 0, 0);
      const sc = s.video.scanner, col = parseInt(sc.h, 16) - 0x58;
      if (tab === "display" && s.scanline < ROWS) {
        g.fillStyle = "#7dff4f80";
        g.fillRect(0, s.scanline, DOTS, 1);
        if (col >= 0 && col < COLUMNS) { g.fillStyle = "#ffffff"; g.fillRect(col * 14, s.scanline - 1, 14, 3); }
      }
    }
    const pageOf = (s) => +pageSel.value || +s.video.page;

    function draw(s, dbg, light) {
      if (!light || tab === "display") {
        if (tab === "display") frame = dbg.memory(0, FRAME_SIZE, "frame");
        else {
          const mem = dbg.memory(0, 0x6000, "cpu");
          if (tab === "text") textPre.textContent = textPage(mem, pageOf(s)).join("\n");
          frame = pageFrame(mem, tab === "lores" ? "lo-res" : tab === "hires" ? "hi-res" : "text", pageOf(s));
        }
        img ??= new ImageDataOf(DOTS, ROWS);
        frameRgba(frame, undefined, img.data);
      }
      paint(s);
      const v = s.video, sc = v.scanner;
      $(".a2-lines").textContent = [
        `switches: ${v.text ? "TEXT" : "GRAPHICS"} · ${v.mixed ? "MIXED" : "FULL"} · PAGE ${v.page} · ${v.hires ? "HIRES" : "LORES"}`
          + ` → ${v.mode}${v.flash ? " · flash inverse" : ""}`,
        `scanner H ${sc.h} V ${sc.v} · line ${sc.line} cycle ${sc.cycle} · reads ${sc.address} = ${sc.byte}`
          + `${sc.visible ? "" : sc.vbl ? " · VBL" : " · HBL"}`,
        `annunciators ${v.annunciators.map((a, i) => `${i}:${a ? "on" : "off"}`).join(" ")}`,
      ].join("\n");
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
      resized: () => { const s = S()?.state; if (frame && s) paint(s); },
      state: () => ({ tab, page: +pageSel.value, breaks: menu.breaks() }),
    };
  },
};
