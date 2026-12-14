// The Atari 2600's TIA: the frame (its colour bytes through the NTSC palette, web/a26-view.js)
// with the beam, and under it the line as the registers make it now: the playfield's 40 bits and
// the pixels each object (P0, P1, M0, M1, BL) covers from its position, in its colour; then the
// registers decoded, the objects' positions and motions, the collisions, HMOVE and the RIOT's
// timer, and a "break on" menu of the TIA's and the RIOT's breakpoints (A26.breakMenu), this
// window's, kept in its layout. The frame is read only on a full refresh: while the program runs
// (light refreshes) the picture keeps the last one read, with the beam moving. Hovering the
// picture says what is under the pointer.

import { A26, frameRgba, frameRows, lineObjects, playfieldBit, playfieldText, tiaLines, PALETTE, WIDTH, LINES_MAX, hex } from "../a26-view.js";
import { breakMenuHtml, bindBreakMenu } from "../md-view.js";

const OWNER = "a26-tia";
/** The line diagram: the playfield's row, then one per object. */
const ROW = 6, ROWS = ["PF", "P0", "P1", "M0", "M1", "BL"];

export default {
  kind: "a26-tia",
  title: "TIA",
  multi: false,
  modes: ["a26"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="a26-view"><canvas class="a26-frame" width="320" height="262"></canvas><div class="a26-info t-dim"></div>`
      + `<h3>This line's objects</h3><canvas class="a26-line" width="${WIDTH}" height="${ROW * ROWS.length}"></canvas>`
      + `<pre class="a26-pf"></pre><pre class="a26-lines"></pre>`
      + `<div class="dbg-row a26-break"><span class="t-dim">break on</span> ${breakMenuHtml(A26.breakMenu)}</div></div>`;
    const $ = (sel) => root.querySelector(sel);
    const canvas = $(".a26-frame"), g = canvas.getContext("2d"), info = $(".a26-info");
    const strip = $(".a26-line"), sg = strip.getContext("2d");
    const ImageDataOf = root.ownerDocument.defaultView.ImageData;
    const S = () => ctx.session();
    const menu = bindBreakMenu($(".a26-break"), A26.breakMenu, ctx.state.breaks, () => apply(), ctx.signal);
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);

    let img = null, frame = null;
    canvas.addEventListener("mousemove", (e) => {
      if (!frame) return;
      const r = canvas.getBoundingClientRect();
      const k = Math.min(r.width / canvas.width, r.height / canvas.height);
      const x = Math.floor((e.clientX - r.left - (r.width - canvas.width * k) / 2) / k) >> 1;
      const y = Math.floor((e.clientY - r.top - (r.height - canvas.height * k) / 2) / k);
      info.textContent = x >= 0 && y >= 0 && x < WIDTH && y < canvas.height ? `(${x},${y}) colour ${hex(frame[y * WIDTH + x], 2)}` : "";
    }, { signal: ctx.signal });
    canvas.addEventListener("mouseleave", () => { info.textContent = ""; }, { signal: ctx.signal });

    function paint(s) {
      if (!img) return;
      g.putImageData(img, 0, 0);
      const b = s.tia.beam;
      if (b.line < canvas.height) {
        g.fillStyle = "#7dff4f80";
        g.fillRect(0, b.line, canvas.width, 1);
        if (b.pixel !== null) { g.fillStyle = "#ffffff"; g.fillRect(b.pixel * 2 - 2, b.line - 1, 4, 3); }
      }
    }

    // the line as the registers make it: the playfield (in its colour, or the players' in score
    // mode), then each object's pixels in its colour, its position marked
    function drawLine(s) {
      const regs = s.tia.regs.map((v) => parseInt(v, 16)), t = s.tia;
      const pf = t.registers.pf.map((v) => parseInt(v, 16)), reflect = (regs[0x0A] & 1) !== 0, score = (regs[0x0A] & 2) !== 0;
      const rgb = (c) => `rgb(${PALETTE[c * 3]},${PALETTE[c * 3 + 1]},${PALETTE[c * 3 + 2]})`;
      sg.fillStyle = rgb(regs[0x09]);
      sg.fillRect(0, 0, WIDTH, strip.height);
      for (let n = 0; n < 40; n++) {
        if (!playfieldBit(pf, reflect, n)) continue;
        sg.fillStyle = rgb(score ? regs[n < 20 ? 0x06 : 0x07] : regs[0x08]);
        sg.fillRect(n * 4, 0, 4, ROW - 1);
      }
      lineObjects(regs, t).forEach((o, i) => {
        const y = (i + 1) * ROW;
        sg.fillStyle = "#00000060";
        sg.fillRect(0, y, WIDTH, ROW - 1);
        sg.fillStyle = rgb(o.colour | 0x0E ? o.colour : 0x0E);
        for (let x = 0; x < WIDTH; x++) if (o.pixels[x]) sg.fillRect(x, y, 1, ROW - 1);
        sg.fillStyle = "#ff4fd8";
        sg.fillRect(o.x, y + ROW - 2, 1, 1);
      });
      $(".a26-pf").textContent = `PF ${playfieldText(pf, reflect)}${reflect ? " (reflected)" : ""}${score ? " (score colours)" : ""}`;
    }

    function draw(s, dbg, light) {
      if (!light) {
        frame = dbg.memory(0, WIDTH * LINES_MAX, "frame");
        const rows = frameRows(frame);
        if (canvas.height !== rows) canvas.height = rows;
        if (!img || img.height !== rows) img = new ImageDataOf(2 * WIDTH, rows);
        frameRgba(frame, rows, img.data);
      }
      paint(s);
      drawLine(s);
      $(".a26-lines").textContent = tiaLines(s).join("\n");
    }
    const redraw = () => {
      const sess = S();
      if (sess?.dbg && sess.state) draw(sess.state, sess.dbg, false);
    };
    ctx.on("refresh", ({ s, light }) => { const dbg = S()?.dbg; if (dbg) draw(s, dbg, light); });
    apply();
    redraw();
    return {
      unmount() { S()?.setExtraBreakpoints([], OWNER); },
      resized: () => { const s = S()?.state; if (img && s) paint(s); },
      state: () => ({ breaks: menu.breaks() }),
    };
  },
};
