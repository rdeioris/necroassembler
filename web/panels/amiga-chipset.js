// The Amiga's chipset: the picture, the DMA slot map, the copper list, the blitter, the bitplanes,
// the sprites and the colour registers over one canvas, decoded here from the machine's memories
// (web/amiga-view.js), with the text under it. The memories are read only on a full refresh and
// only those the open tab draws: while the program runs (light refreshes) the picture keeps the
// last one read, with the beam moving. Hovering the picture says what is under the pointer; a
// click on the Display takes the pointer, and its moves and buttons are the Amiga's mouse until
// Escape gives it back.

import {
  FRAME_W, FRAME_H, SLOTS_W, SLOTS_H, frameToRgba, displayHover, beamPixel, slotsHover, slotName, slotColour,
  copperList, copperStatus, blitterLines, planeWidth, decodePlanes, spriteData, spritePixels, colourTable, planePalette, ehb,
} from "../amiga-view.js";
import { esc } from "../m68k-view.js";

const TABS = ["display", "dma", "copper", "blitter", "planes", "sprites", "colours"];
const LABELS = ["Display", "DMA", "Copper", "Blitter", "Bitplanes", "Sprites", "Colours"];
const TEXT_ONLY = new Set(["copper", "blitter"]);
const COPPER_WORDS = 256;
const CHIP = 0x80000;
const SPRITE_STEP = 24; // a sprite's 16 pixels and a gap
const SWATCH = 32;
const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");
const num = (v) => (typeof v === "string" ? parseInt(v, 16) : v);

// the slot map's colours as RGB, by owner code
const SLOT_RGB = new Uint8Array(24 * 3);
for (let i = 0; i < 24; i++) {
  const c = slotColour(i);
  SLOT_RGB.set([parseInt(c.slice(1, 3), 16), parseInt(c.slice(3, 5), 16), parseInt(c.slice(5, 7), 16)], i * 3);
}

export default {
  kind: "amiga-chipset",
  title: "Chipset",
  multi: false,
  modes: ["amiga"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<h3 class="tabs" id="dbgamtabs">${TABS.map((t, i) => `<button data-tab="${t}">${LABELS[i]}</button>`).join("")}</h3>`
      + `<div id="dbgamview"><canvas id="dbgamcanvas" width="${FRAME_W}" height="${FRAME_H}"></canvas><div id="dbgaminfo" class="t-dim"></div>`
      + `<div id="dbgamlegend" hidden></div><pre id="dbgamtext"></pre></div>`;
    const $ = (id) => root.querySelector("#" + id);
    const canvas = $("dbgamcanvas"), g = canvas.getContext("2d"), info = $("dbgaminfo"), legend = $("dbgamlegend"), text = $("dbgamtext");
    const doc = root.ownerDocument, win = doc.defaultView;
    const ImageDataOf = win.ImageData;
    let tab = TABS.includes(ctx.state.tab) ? ctx.state.tab : "display";
    // the last full draw: its picture, what draws over it, what hovering asks, the text under it
    let pic = null;
    const images = new Map(); // ImageData by size, reused
    const imageOf = (w, h) => {
      const k = w + "x" + h;
      if (!images.has(k)) images.set(k, new ImageDataOf(w, h));
      return images.get(k);
    };
    let copper = null; // the copper words read: { base, words }
    const S = () => ctx.session();

    // --- the mouse: a click on the Display takes the pointer; its moves are summed and sent once a
    // frame, its buttons at once (button 0 bit 0, button 2 bit 1); losing the pointer lets go of them.
    // A page that may not lock the pointer (some embedded views) captures it instead: the moves and
    // buttons over the picture, its cursor hidden, until the pointer leaves it or Escape.
    let buttons = 0, dx = 0, dy = 0, raf = 0, held = false, captured = false;
    const locked = () => doc.pointerLockElement === canvas;
    const grabbed = () => locked() || captured;
    const CAPTURED = "The mouse is the Amiga's while the pointer is over the picture (this page may not lock it): "
      + "moving it off the picture or Escape gives it back.";
    const flush = () => {
      raf = 0;
      if (dx || dy) { const x = dx, y = dy; dx = dy = 0; S()?.mouse(x, y, buttons); }
    };
    const sendButtons = () => {
      if (raf) { win.cancelAnimationFrame(raf); raf = 0; }
      const x = dx, y = dy;
      dx = dy = 0;
      S()?.mouse(x, y, buttons);
    };
    // lets go of what is held or not sent yet
    const letGo = () => { if (buttons || dx || dy) { buttons = 0; sendButtons(); } };
    const capture = () => {
      if (captured || locked() || tab !== "display") return;
      captured = true;
      canvas.style.cursor = "none";
      info.textContent = CAPTURED;
    };
    const uncapture = () => {
      if (!captured) return;
      captured = false;
      canvas.style.cursor = tab === "display" ? "crosshair" : "";
      letGo();
      info.textContent = "";
    };
    const buttonBit = (e) => (e.button === 0 ? 1 : e.button === 2 ? 2 : 0);
    canvas.addEventListener("click", () => {
      if (tab !== "display" || grabbed() || !S()?.dbg) return;
      if (!canvas.requestPointerLock) { capture(); return; }
      try {
        Promise.resolve(canvas.requestPointerLock()).catch(capture);
      } catch { capture(); }
    }, { signal: ctx.signal });
    doc.addEventListener("pointerlockerror", capture, { signal: ctx.signal });
    doc.addEventListener("keydown", (e) => { if (captured && e.key === "Escape") uncapture(); }, { signal: ctx.signal });
    canvas.addEventListener("mousedown", (e) => {
      if (!grabbed() || !buttonBit(e)) return;
      e.preventDefault();
      buttons |= buttonBit(e);
      sendButtons();
    }, { signal: ctx.signal });
    canvas.addEventListener("mouseup", (e) => {
      if (!grabbed() || !buttonBit(e)) return;
      e.preventDefault();
      buttons &= ~buttonBit(e);
      sendButtons();
    }, { signal: ctx.signal });
    canvas.addEventListener("contextmenu", (e) => { if (grabbed()) e.preventDefault(); }, { signal: ctx.signal });
    doc.addEventListener("pointerlockchange", () => {
      if (locked()) held = true;
      else if (held) {
        held = false;
        letGo();
      }
      if (!captured) info.textContent = locked() ? "The mouse is the Amiga's: Escape gives it back." : "";
    }, { signal: ctx.signal });
    const release = () => {
      if (locked()) doc.exitPointerLock();
      uncapture();
    };

    // --- tabs
    function applyTab(name) {
      tab = name;
      for (const b of root.querySelectorAll("#dbgamtabs [data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
      canvas.hidden = TEXT_ONLY.has(name);
      canvas.style.cursor = name === "display" ? "crosshair" : "";
      legend.hidden = name !== "dma";
      if (name !== "display") release();
      info.textContent = captured ? CAPTURED : "";
    }
    function setTab(name) {
      applyTab(name);
      redraw();
    }
    for (const b of root.querySelectorAll("#dbgamtabs [data-tab]")) b.addEventListener("click", () => setTab(b.dataset.tab), { signal: ctx.signal });

    // canvas pixel under the pointer: the canvas keeps its aspect (object-fit: contain)
    canvas.addEventListener("mousemove", (e) => {
      if (grabbed()) {
        dx += e.movementX; dy += e.movementY;
        if (!raf) raf = win.requestAnimationFrame(flush);
        return;
      }
      if (!pic?.hover) return;
      const r = canvas.getBoundingClientRect();
      const k = Math.min(r.width / canvas.width, r.height / canvas.height);
      const x = Math.floor((e.clientX - r.left - (r.width - canvas.width * k) / 2) / k);
      const y = Math.floor((e.clientY - r.top - (r.height - canvas.height * k) / 2) / k);
      info.textContent = x >= 0 && y >= 0 && x < canvas.width && y < canvas.height ? pic.hover(x, y) : "";
    }, { signal: ctx.signal });
    canvas.addEventListener("mouseleave", () => {
      if (captured) uncapture();
      else if (!locked()) info.textContent = "";
    }, { signal: ctx.signal });

    function show(img, overlay, hover) {
      if (canvas.width !== img.width) canvas.width = img.width;
      if (canvas.height !== img.height) canvas.height = img.height;
      pic = { img, overlay, hover };
    }
    function paint(s) {
      if (!pic || TEXT_ONLY.has(tab)) return;
      g.putImageData(pic.img, 0, 0);
      pic.overlay?.(s);
    }
    const lines = (list) => { text.textContent = list.join("\n"); };

    // --- Display: the frame buffer, the beam over it
    function drawDisplay(dbg) {
      const frame = dbg.memory(0, FRAME_W * FRAME_H * 2, "frame"), img = imageOf(FRAME_W, FRAME_H);
      frameToRgba(frame, FRAME_W, FRAME_H, img.data);
      show(img, (now) => {
        const p = beamPixel(now.beam);
        if (p.y < 0 || p.y >= FRAME_H) return;
        g.fillStyle = "#7dff4f60";
        g.fillRect(0, p.y, FRAME_W, 2);
        if (p.x >= 0 && p.x < FRAME_W) { g.fillStyle = "#ffffff"; g.fillRect(p.x - 2, p.y - 2, 6, 6); }
      }, (x, y) => {
        const { line, x: lx } = displayHover(x, y), i = (y * FRAME_W + x) * 2;
        return `line $${hex(line, 3)} · x $${hex(lx, 3)} (${x},${y}) · colour $${hex((frame[i] | (frame[i + 1] << 8)) & 0xFFF, 3)}`;
      });
    }
    const displayText = (s) => lines([
      `beam: line $${hex(s.beam.v, 3)} (${s.beam.v}) · CCK $${hex(s.beam.h, 2)} · ${s.beam.lof ? "long" : "short"} frame · frame ${s.frame}`,
      "Click the picture to move the Amiga's mouse with yours; Escape gives the pointer back.",
    ]);

    // --- DMA: the slot map, one pixel a CCK, the beam's slot marked
    function drawDma(dbg) {
      const slots = dbg.memory(0, SLOTS_W * SLOTS_H, "slots"), img = imageOf(SLOTS_W, SLOTS_H), d = img.data;
      const count = new Array(24).fill(0);
      for (let i = 0; i < SLOTS_W * SLOTS_H; i++) {
        const c = slots[i] < 24 ? slots[i] : 0, o = i * 4;
        count[c]++;
        d[o] = SLOT_RGB[c * 3]; d[o + 1] = SLOT_RGB[c * 3 + 1]; d[o + 2] = SLOT_RGB[c * 3 + 2]; d[o + 3] = 255;
      }
      show(img, (now) => {
        const { v, h } = now.beam;
        if (v >= SLOTS_H) return;
        g.fillStyle = "#ffffff40";
        g.fillRect(0, v, SLOTS_W, 1);
        g.fillStyle = "#ffffff";
        g.fillRect(h - 1, v - 1, 3, 3);
      }, (x, y) => {
        const i = y * SLOTS_W + x, { line, h } = slotsHover(i);
        return `line $${hex(line, 3)} (${line}) · CCK $${hex(h, 2)} (${h}) · ${slotName(slots[i])}`;
      });
      legend.innerHTML = count.map((n, c) => (n ? `<span><i style="background:${slotColour(c)}"></i>${slotName(c)} ${n}</span>` : "")).join("");
    }
    const dmaText = (s) => lines([`one pixel a CCK, ${SLOTS_W} a line, ${SLOTS_H} lines: the frame so far and the last one's rest · beam at line ${s.beam.v}, CCK ${s.beam.h}`]);

    // --- Copper: the list from COP1LC, the instruction at the PC marked
    function readCopper(s, dbg) {
      const base = num(s.copper.lc1);
      copper = { base, words: dbg.memory(base, COPPER_WORDS * 2, "chip") };
    }
    function copperText(s) {
      if (!copper) return;
      const pc = num(s.copper.pc), here = pc - ((((pc - copper.base) % 4) + 4) % 4);
      const out = [esc(copperStatus(s.copper)), ""];
      for (const ins of copperList(copper.words, copper.base, here)) {
        const row = `${ins.here ? "▶" : " "} ${hex(ins.addr, 6)}  ${esc(ins.text)}`;
        out.push(ins.here ? `<span class="now">${row}</span>` : row);
        if (ins.text.endsWith("(end)")) break;
      }
      text.innerHTML = out.join("\n");
      text.querySelector(".now")?.scrollIntoView?.({ block: "nearest" });
    }

    // --- Bitplanes: the planes at BPLxPT, as wide as the fetch window, through the colours
    function drawPlanes(s, dbg) {
      const d = s.denise, planes = Number(d.bplcon0.planes), w = planeWidth(d);
      const diwLines = Number(d.diw.vstop) - Number(d.diw.vstart);
      const h = Math.min(Math.max(diwLines > 0 ? diwLines : 256, 1), FRAME_H);
      if (!planes || !w) {
        show(imageOf(1, 1), null, null);
        return;
      }
      const chip = dbg.memory(0, CHIP, "chip");
      const px = decodePlanes(chip, d.bplpt, [d.bpl1mod, d.bpl2mod], Math.min(planes, 6), w, h);
      // HAM: the colour register a pixel names (its control bits dropped); EHB: the 64 colours
      const mask = d.bplcon0.ham ? 15 : 63, pal = planePalette(d.colors), img = imageOf(w, h), out = img.data;
      for (let i = 0; i < w * h; i++) {
        const c = (px[i] & mask) * 3, o = i * 4;
        out[o] = pal[c]; out[o + 1] = pal[c + 1]; out[o + 2] = pal[c + 2]; out[o + 3] = 255;
      }
      show(img, null, (x, y) => {
        const c = px[y * w + x];
        const what = c < 32 ? ` $${d.colors[c]}` : d.bplcon0.ham ? " (HAM)" : ` half-brite COLOR${c - 32} $${hex(ehb(d.colors[c - 32]), 3)}`;
        return `(${x},${y}) colour ${c}${what}`;
      });
    }
    function planesText(s) {
      const d = s.denise, c = d.bplcon0;
      const flags = [c.hires && "high-res", c.ham && "HAM", c.dual && "dual playfield", c.lace && "interlaced"].filter(Boolean);
      lines([
        `BPLCON0 $${c.value}: ${c.planes} planes${flags.length ? ", " + flags.join(", ") : ", low-res"} · BPLCON1 $${d.bplcon1.value} · BPLCON2 $${d.bplcon2.value}`,
        `DDF $${d.ddf.strt}-$${d.ddf.stop}: ${planeWidth(d)} pixels · DIW $${d.diw.strt}-$${d.diw.stop}: lines ${d.diw.vstart}-${d.diw.vstop}`,
        `BPL1MOD ${d.bpl1mod} · BPL2MOD ${d.bpl2mod} · pointers ${d.bplpt.slice(0, Math.max(1, Number(c.planes))).join(" ")}`,
        `drawn from the pointers as they are now${c.ham ? "; HAM pixels shown as the colour register they name, not the colour they modify"
          : c.dual ? "; dual playfield shown as the planes' combined colour index, not split into its two playfields"
          : Number(c.planes) === 6 ? "; six planes: indices 32-63 are extra half-brite" : ""}`,
      ]);
    }

    // --- Sprites: the eight side by side, each from its data in chip RAM
    function drawSprites(s, dbg) {
      const v = s.beam.v, data = s.denise.sprites.map((sp) => spriteData(sp, v));
      const rows = Math.max(1, ...data.map((x) => x.rows)), W = 8 * SPRITE_STEP - 8, img = imageOf(W, rows), out = img.data;
      const pal = colourTable(s.denise.colors);
      const shown = [];
      for (let i = 0; i < W * rows; i++) {
        const o = i * 4, dark = (((i % W) >> 2) + ((i / W) >> 2)) & 1 ? 0x18 : 0x24; // a checkerboard where nothing is
        out[o] = out[o + 1] = out[o + 2] = dark; out[o + 3] = 255;
      }
      data.forEach(({ addr, rows: r }, n) => {
        // Debugger.memory gives 0 past chip RAM's end; Agnus wraps to its start (CHIP_MASK)
        const k = Math.min(r * 4, CHIP - addr), bytes = new Uint8Array(r * 4);
        bytes.set(dbg.memory(addr, k, "chip"));
        if (k < r * 4) bytes.set(dbg.memory(0, r * 4 - k, "chip"), k);
        const px = spritePixels(bytes, 0, r);
        shown.push(px);
        for (let y = 0; y < r; y++) {
          for (let x = 0; x < 16; x++) {
            const c = px[y * 16 + x];
            if (!c) continue;
            const p = (16 + (n >> 1) * 4 + c) * 3, o = (y * W + n * SPRITE_STEP + x) * 4;
            out[o] = pal[p]; out[o + 1] = pal[p + 1]; out[o + 2] = pal[p + 2];
          }
        }
      });
      show(img, null, (x, y) => {
        const n = Math.floor(x / SPRITE_STEP), sx = x % SPRITE_STEP;
        if (sx >= 16 || y >= data[n].rows) return `sprite ${n}`;
        const c = shown[n][y * 16 + sx];
        return `sprite ${n} row ${y} pixel ${sx} at ${hex(data[n].addr + y * 4, 6)} · colour ${c}${c ? ` = COLOR${16 + (n >> 1) * 4 + c}` : " (clear)"}`;
      });
    }
    function spritesText(s) {
      const v = s.beam.v;
      lines(s.denise.sprites.map((sp, n) => {
        const { addr, rows } = spriteData(sp, v);
        return `#${n} h $${hex(sp.hstart, 3)} lines $${hex(sp.vstart, 3)}-$${hex(sp.vstop, 3)} (${rows}) · DMA ${sp.dma}`
          + `${sp.attached ? " · attached" : ""}${sp.armed ? " · armed" : ""} · pointer ${sp.pt} · data at ${hex(addr, 6)}`;
      }));
    }

    // --- Colours: the 32 registers as swatches
    function drawColours(s) {
      const pal = colourTable(s.denise.colors), img = imageOf(8 * SWATCH, 4 * SWATCH), d = img.data;
      for (let y = 0; y < img.height; y++) {
        for (let x = 0; x < img.width; x++) {
          const c = (((y / SWATCH) | 0) * 8 + ((x / SWATCH) | 0)) * 3, o = (y * img.width + x) * 4;
          d[o] = pal[c]; d[o + 1] = pal[c + 1]; d[o + 2] = pal[c + 2]; d[o + 3] = 255;
        }
      }
      const colors = s.denise.colors;
      show(img, null, (x, y) => {
        const i = ((y / SWATCH) | 0) * 8 + ((x / SWATCH) | 0);
        return `COLOR${String(i).padStart(2, "0")} ($${hex(0x180 + i * 2, 3)}): $${colors[i]}`;
      });
    }
    const coloursText = (s) => lines([0, 1, 2, 3].map((r) =>
      s.denise.colors.slice(r * 8, r * 8 + 8).map((c, i) => `${String(r * 8 + i).padStart(2, "0")} $${c}`).join("  ")));

    function draw(s, dbg, light) {
      if (!light) {
        if (tab === "display") drawDisplay(dbg);
        else if (tab === "dma") drawDma(dbg);
        else if (tab === "copper") readCopper(s, dbg);
        else if (tab === "planes") drawPlanes(s, dbg);
        else if (tab === "sprites") drawSprites(s, dbg);
        else if (tab === "colours") drawColours(s);
      }
      paint(s);
      if (tab === "display") displayText(s);
      else if (tab === "dma") dmaText(s);
      else if (tab === "copper") copperText(s);
      else if (tab === "blitter") lines(blitterLines(s.blitter));
      else if (tab === "planes") planesText(s);
      else if (tab === "sprites") spritesText(s);
      else coloursText(s);
    }
    const redraw = () => {
      const sess = S();
      if (sess?.dbg && sess.state) draw(sess.state, sess.dbg, false);
      else { pic = null; text.textContent = ""; }
    };
    ctx.on("refresh", ({ s, light }) => { const dbg = S()?.dbg; if (dbg) draw(s, dbg, light); });
    // a stop on a blit or a copper instruction shows its tab; one on a line, the picture
    ctx.on("stop", (stop) => {
      const t = /^blit started/.test(stop.text) ? "blitter" : /^copper instruction/.test(stop.text) ? "copper"
        : /^line \d/.test(stop.text) ? "display" : null;
      if (t && t !== tab) applyTab(t); // the stop's refresh draws it
    });
    applyTab(tab);
    redraw();
    return {
      resized: () => { const s = S()?.state; if (pic && s) paint(s); },
      state: () => ({ tab }),
      unmount() {
        if (raf) { win.cancelAnimationFrame(raf); raf = 0; }
        dx = dy = 0;
        if ((held || captured) && buttons) { buttons = 0; sendButtons(); }
        held = captured = false;
        if (locked()) doc.exitPointerLock();
      },
    };
  },
};
