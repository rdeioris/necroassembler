// Helpers shared by the Game Boy and Master System tools (candidates for the core):
// per-tile palette assignment for image import, an attribute brush for TileEditor maps, a
// small step list editor and a bar-graph envelope editor. Nothing here touches the DOM at
// import time.

import { medianCut, nearest, colorDistance, luma } from "../image.js";
import { h, row, button, checkbox, number, pixelCanvas } from "../ui.js";

// ------------------------------------------------------------------ per-tile palettes

/**
 * Converts an image to 8x8 tiles where each tile uses one of `palettes` sub-palettes of
 * `colors` colours (Game Boy Color: 8 x 4, Master System: 2 x 16). Colours are snapped with
 * `snap` (the console's colour format) first.
 * Returns { cols, rows, tiles: [Uint8Array(64)], tilePal: [p], palettes: [[[r,g,b] x colors]] }.
 */
export function tilePalettes(img, { palettes = 1, colors = 4, snap = (c) => c, maxW = 256, maxH = 256 } = {}) {
  const cols = Math.max(1, Math.min(maxW, img.width) >> 3), rows = Math.max(1, Math.min(maxH, img.height) >> 3);
  const px = (x, y) => {
    if (x >= img.width || y >= img.height) return [0, 0, 0];
    const i = (y * img.width + x) * 4;
    return img.data[i + 3] < 128 ? [0, 0, 0] : snap([img.data[i], img.data[i + 1], img.data[i + 2]]);
  };
  const key = (c) => (c[0] << 16) | (c[1] << 8) | c[2];
  // each tile's pixels and its (at most `colors`) colours
  const tilePx = [], sets = [];
  for (let ty = 0; ty < rows; ty++) {
    for (let tx = 0; tx < cols; tx++) {
      const p = [];
      for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) p.push(px(tx * 8 + x, ty * 8 + y));
      tilePx.push(p);
      let set = [...new Map(p.map((c) => [key(c), c])).values()];
      if (set.length > colors) set = medianCut(p, colors).map(snap);
      sets.push(set);
    }
  }
  // greedy grouping: big sets first, into the palette they share most colours with
  const order = sets.map((s, i) => i).sort((a, b) => sets[b].length - sets[a].length);
  const groups = [];   // { keys: Set, list: [[r,g,b]], weight: [[r,g,b]...] }
  for (const i of order) {
    const s = sets[i];
    let best = -1, bestScore = -Infinity;
    groups.forEach((g, gi) => {
      const extra = s.filter((c) => !g.keys.has(key(c))).length;
      if (g.keys.size + extra <= colors) {
        const score = s.length - extra;
        if (score > bestScore) { bestScore = score; best = gi; }
      }
    });
    if (best < 0 && groups.length < palettes) { groups.push({ keys: new Set(), all: [] }); best = groups.length - 1; }
    if (best < 0) {
      // no room: the palette whose colours are closest
      let bd = Infinity;
      groups.forEach((g, gi) => {
        const list = g.all;
        const d = s.reduce((a, c) => a + colorDistance(c, list[nearest(list, c)]), 0);
        if (d < bd) { bd = d; best = gi; }
      });
    }
    const g = groups[best];
    for (const c of s) { g.keys.add(key(c)); g.all.push(c); }
  }
  if (!groups.length) groups.push({ keys: new Set(), all: [[0, 0, 0]] });
  const pals = groups.map((g) => {
    let list = [...new Map(g.all.map((c) => [key(c), c])).values()];
    if (list.length > colors) list = medianCut(g.all, colors).map(snap);
    list.sort((a, b) => luma(a) - luma(b));
    while (list.length < colors) list.push(list[list.length - 1] || [0, 0, 0]);
    return list;
  });
  while (pals.length < palettes) pals.push(pals[pals.length - 1].map((c) => c.slice()));
  // each tile: the palette that fits it best, then its indices
  const tiles = [], tilePal = [];
  tilePx.forEach((p) => {
    let bp = 0, bd = Infinity;
    pals.forEach((pal, pi) => {
      let d = 0;
      for (const c of p) { d += colorDistance(c, pal[nearest(pal, c)]); if (d >= bd) break; }
      if (d < bd) { bd = d; bp = pi; }
    });
    tiles.push(Uint8Array.from(p, (c) => nearest(pals[bp], c)));
    tilePal.push(bp);
  });
  return { cols, rows, tiles, tilePal, palettes: pals };
}

// ------------------------------------------------------------------ attribute brush

/**
 * Adds a brush that sets a boolean attribute (cell[prop]) on TileEditor map cells, drawn as
 * a tinted overlay. Returns a checkbox to turn the brush on: while it is on, left click sets
 * the attribute and right click clears it, instead of placing tiles.
 */
export function attributeBrush(ed, prop, label, tint = "rgba(255, 80, 80, 0.35)") {
  let on = false, painting = false, value = true;
  const canvas = ed.mapCanvas;
  const holder = canvas.parentElement;
  const paint = (e) => {
    const [x, y] = canvas.pixelAt(e);
    const cx = Math.floor(x / 8), cy = Math.floor(y / 8);
    if (cx < 0 || cy < 0 || cx >= ed.map.w || cy >= ed.map.h) return;
    const c = ed.map.cells[cy * ed.map.w + cx];
    if (!!c[prop] !== value) { c[prop] = value; ed.changed(); }
  };
  holder.addEventListener("mousedown", (e) => {
    if (!on || e.target !== canvas) return;
    e.stopPropagation(); e.preventDefault();
    painting = true; value = e.button !== 2; paint(e);
  }, true);
  holder.addEventListener("mousemove", (e) => {
    if (!on || e.target !== canvas) return;
    e.stopPropagation();
    if (painting && e.buttons) paint(e);
  }, true);
  window.addEventListener("mouseup", () => { painting = false; });
  const orig = ed.redraw.bind(ed);
  ed.redraw = () => {
    orig();
    if (!ed.map || !ed.mapCanvas) return;
    const g = ed.mapCanvas.ctx;
    g.fillStyle = tint;
    ed.map.cells.forEach((c, i) => { if (c[prop]) g.fillRect((i % ed.map.w) * 8, Math.floor(i / ed.map.w) * 8, 8, 8); });
  };
  ed.redraw();
  return checkbox(false, (v) => { on = v; }, label);
}

// ------------------------------------------------------------------ envelope editor

/**
 * A bar graph of `values` (0..max) the user draws with the mouse. onchange(values).
 * Returns the element with .set(values).
 */
export function barEditor(values, { max = 15, height = 64, barWidth = 8, onchange, colorOf = () => "#7dff4f", label = (v) => v } = {}) {
  let vals = values.slice();
  const c = h("canvas", { class: "t-pixels", style: { cursor: "crosshair" } });
  const g = c.getContext("2d");
  const info = h("span", { class: "t-dim" });
  const draw = () => {
    c.width = Math.max(1, vals.length) * barWidth; c.height = height;
    c.style.width = `${c.width}px`; c.style.height = `${height}px`;
    g.fillStyle = "#111"; g.fillRect(0, 0, c.width, c.height);
    vals.forEach((v, i) => {
      const bh = Math.round(v / max * (height - 2));
      g.fillStyle = colorOf(v, i);
      g.fillRect(i * barWidth, height - bh, barWidth - 1, bh);
    });
  };
  let down = false;
  const at = (e) => {
    const r = c.getBoundingClientRect();
    const i = Math.floor((e.clientX - r.left) / barWidth);
    const v = Math.round((1 - (e.clientY - r.top) / r.height) * max);
    if (i < 0 || i >= vals.length) return;
    vals[i] = Math.max(0, Math.min(max, v));
    info.textContent = `frame ${i}: ${label(vals[i])}`;
    draw(); onchange && onchange(vals.slice());
  };
  c.addEventListener("mousedown", (e) => { down = true; at(e); });
  c.addEventListener("mousemove", (e) => { if (down && e.buttons) at(e); });
  window.addEventListener("mouseup", () => { down = false; });
  const el = h("div", {}, h("div", { class: "t-scroll" }, c), info);
  el.set = (v) => { vals = v.slice(); draw(); };
  draw();
  return el;
}

// ------------------------------------------------------------------ misc

/** Hex digits "0 1 2 F" or "012F" -> [0, 1, 2, 15]. */
export function parseHexList(text, max = 15) {
  return String(text).replace(/[^0-9a-fA-F]/g, "").split("").map((d) => Math.min(max, parseInt(d, 16)));
}

/** A small "list of steps" editor: items rendered by renderItem(item, i, refresh). */
export function stepList(items, { renderItem, make, onchange, max = 64 }) {
  const el = h("div", {});
  const refresh = () => {
    el.replaceChildren(...items.map((it, i) => h("div", { class: "t-row" },
      h("span", { class: "t-dim" }, String(i).padStart(2, "0")),
      ...[renderItem(it, i, refresh)].flat(),
      button("↑", () => { if (i > 0) { [items[i - 1], items[i]] = [items[i], items[i - 1]]; refresh(); onchange(); } }),
      button("⧉", () => { if (items.length < max) { items.splice(i + 1, 0, JSON.parse(JSON.stringify(it))); refresh(); onchange(); } }),
      button("✕", () => { if (items.length > 1) { items.splice(i, 1); refresh(); onchange(); } }),
    )), row(button("+ step", () => { if (items.length < max) { items.push(make(items[items.length - 1])); refresh(); onchange(); } })));
  };
  el.refresh = refresh;
  el.setItems = (list) => { items = list; refresh(); };
  refresh();
  return el;
}

/** A hex text input ("$C100"); onchange(number) when it parses. */
export function hexInput(value, digits, onchange) {
  const el = h("input", { type: "text", value: "$" + value.toString(16).toUpperCase().padStart(digits, "0"), size: digits + 2, class: "t-num" });
  el.addEventListener("input", () => {
    const v = parseInt(el.value.trim().replace(/^(\$|0x)/i, ""), 16);
    if (!Number.isNaN(v)) onchange(v);
  });
  return el;
}

/** A compact labelled number input. */
export function num(label, value, min, max, oninput) {
  return h("label", { class: "t-check", title: label }, h("span", { class: "t-dim" }, label + " "), number(value, { min, max, oninput: (v) => oninput(Math.max(min, Math.min(max, v | 0))) }));
}

export { pixelCanvas };
