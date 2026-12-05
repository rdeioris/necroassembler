// A tile, tileset and map editor shared by the consoles' asset tools.
//
//   const ed = new TileEditor(root, {
//     tiles: [Uint8Array(64)...],      // palette indices within a sub-palette (0..colors-1)
//     colors: 4,                       // colours a tile can use
//     palette: [[r,g,b]...],           // all colours, sub-palettes one after another
//     palettes: 4,                     // how many sub-palettes (map cells pick one)
//     map: { w: 32, h: 30, cells: [{ tile, h, v, pal }] },   // optional
//     flips: true,                     // whether map cells can be flipped
//     maxTiles: 256,
//     onchange: () => ...,             // after every edit
//     oncolor: (i) => ...,             // double-click on a palette colour (to edit it)
//   });
//
// ed.tiles, ed.map and ed.palette are live; call ed.redraw() after changing them.

import { h, pixelCanvas, button, row, checkbox, swatches, select } from "./ui.js";
import { flipH, flipV } from "./tiles.js";

export class TileEditor {
  constructor(root, opts) {
    this.opts = { colors: 4, palettes: 1, flips: true, maxTiles: 256, ...opts };
    this.tiles = this.opts.tiles && this.opts.tiles.length ? this.opts.tiles : [new Uint8Array(64)];
    this.palette = this.opts.palette;
    this.map = this.opts.map || null;
    this.tile = 0;
    this.color = 1;
    this.pal = 0;
    this.tool = "pencil";
    this.cellH = false;
    this.cellV = false;
    this.build(root);
    this.redraw();
  }

  subPalette(p = this.pal) {
    const n = this.opts.colors;
    return Array.from({ length: n }, (_, i) => this.palette[p * n + i] || [0, 0, 0]);
  }

  changed() { this.redraw(); this.opts.onchange && this.opts.onchange(); }

  build(root) {
    const o = this.opts;
    // the pixel editor
    this.zoom = pixelCanvas(8, 8, 24);
    this.zoom.classList.add("t-grid");
    let painting = false;
    const paint = (e) => {
      const [x, y] = this.zoom.pixelAt(e);
      if (x < 0 || y < 0 || x > 7 || y > 7) return;
      const t = this.tiles[this.tile];
      if (e.buttons === 2 || e.button === 2) { this.color = t[y * 8 + x]; this.redraw(); return; }
      if (this.tool === "fill") { this.fill(t, x, y, this.color); this.changed(); return; }
      if (t[y * 8 + x] !== this.color) { t[y * 8 + x] = this.color; this.changed(); }
    };
    this.zoom.addEventListener("mousedown", (e) => { painting = true; paint(e); });
    this.zoom.addEventListener("mousemove", (e) => { if (painting && this.tool === "pencil" && e.buttons) paint(e); });
    window.addEventListener("mouseup", () => { painting = false; });
    this.zoom.addEventListener("contextmenu", (e) => e.preventDefault());

    this.sw = swatches(this.subPalette(), {
      selected: this.color, columns: Math.min(16, o.colors), size: 22,
      onpick: (i) => { this.color = i; this.redraw(); },
    });
    this.sw.addEventListener("dblclick", () => o.oncolor && o.oncolor(this.pal * o.colors + this.color));

    this.palSel = o.palettes > 1 ? select(Array.from({ length: o.palettes }, (_, i) => [i, `palette ${i}`]), 0, (v) => { this.pal = Number(v); this.redraw(); }) : null;
    this.info = h("span", { class: "t-dim" });

    const tileOps = row(
      select([["pencil", "pencil"], ["fill", "fill"]], "pencil", (v) => { this.tool = v; }),
      button("New", () => { if (this.tiles.length < o.maxTiles) { this.tiles.push(new Uint8Array(64)); this.tile = this.tiles.length - 1; this.changed(); } }),
      button("Copy", () => { if (this.tiles.length < o.maxTiles) { this.tiles.push(Uint8Array.from(this.tiles[this.tile])); this.tile = this.tiles.length - 1; this.changed(); } }),
      button("Delete", () => this.deleteTile(this.tile)),
      button("⇆", () => { this.tiles[this.tile] = flipH(this.tiles[this.tile]); this.changed(); }),
      button("⇅", () => { this.tiles[this.tile] = flipV(this.tiles[this.tile]); this.changed(); }),
      button("Clear", () => { this.tiles[this.tile].fill(0); this.changed(); }),
    );

    // the tileset
    this.set = pixelCanvas(128, 8, 2);
    this.set.addEventListener("mousedown", (e) => {
      const [x, y] = this.set.pixelAt(e);
      const i = Math.floor(y / 8) * 16 + Math.floor(x / 8);
      if (i < this.tiles.length) { this.tile = i; this.redraw(); }
    });

    const editor = h("div", { class: "t-ed-tile" },
      h("div", { class: "t-ed-zoom" }, this.zoom),
      h("div", {}, row(this.palSel, this.info), this.sw, tileOps, h("div", { class: "t-dim" }, "Left paints, right picks a colour. Double-click a colour to change it.")),
    );
    const tileset = h("div", { class: "t-ed-set" }, h("div", { class: "t-dim" }, "Tiles"), this.set);

    let mapPart = null;
    if (this.map) {
      this.mapCanvas = pixelCanvas(this.map.w * 8, this.map.h * 8, 2);
      let mpaint = false;
      const mapPaint = (e) => {
        const [x, y] = this.mapCanvas.pixelAt(e);
        const cx = Math.floor(x / 8), cy = Math.floor(y / 8);
        if (cx < 0 || cy < 0 || cx >= this.map.w || cy >= this.map.h) return;
        const c = this.map.cells[cy * this.map.w + cx];
        if (e.buttons === 2 || e.button === 2) {
          this.tile = c.tile; this.pal = c.pal || 0; this.cellH = c.h; this.cellV = c.v;
          if (this.palSel) this.palSel.value = String(this.pal);
          this.redraw(); return;
        }
        if (c.tile === this.tile && (c.pal || 0) === this.pal && c.h === this.cellH && c.v === this.cellV) return;
        Object.assign(c, { tile: this.tile, pal: this.pal, h: this.cellH, v: this.cellV });
        this.changed();
      };
      this.mapCanvas.addEventListener("mousedown", (e) => { mpaint = true; mapPaint(e); });
      this.mapCanvas.addEventListener("mousemove", (e) => { if (mpaint && e.buttons) mapPaint(e); });
      window.addEventListener("mouseup", () => { mpaint = false; });
      this.mapCanvas.addEventListener("contextmenu", (e) => e.preventDefault());
      mapPart = h("div", { class: "t-ed-map" },
        row(h("span", { class: "t-dim" }, "Map: left places the tile, right picks a cell"),
          o.flips ? checkbox(false, (v) => { this.cellH = v; }, "flip ⇆") : null,
          o.flips ? checkbox(false, (v) => { this.cellV = v; }, "flip ⇅") : null),
        h("div", { class: "t-scroll" }, this.mapCanvas));
    }
    root.append(h("div", { class: "t-editor" }, editor, tileset, mapPart));
  }

  fill(t, x, y, c) {
    const from = t[y * 8 + x];
    if (from === c) return;
    const st = [[x, y]];
    while (st.length) {
      const [px, py] = st.pop();
      if (px < 0 || py < 0 || px > 7 || py > 7 || t[py * 8 + px] !== from) continue;
      t[py * 8 + px] = c;
      st.push([px + 1, py], [px - 1, py], [px, py + 1], [px, py - 1]);
    }
  }

  deleteTile(i) {
    if (this.tiles.length <= 1) { this.tiles[0].fill(0); this.changed(); return; }
    this.tiles.splice(i, 1);
    if (this.map) for (const c of this.map.cells) { if (c.tile === i) c.tile = 0; else if (c.tile > i) c.tile--; }
    this.tile = Math.min(this.tile, this.tiles.length - 1);
    this.changed();
  }

  drawTile(img, w, t, ox, oy, pal, fh = false, fv = false) {
    for (let y = 0; y < 8; y++) {
      for (let x = 0; x < 8; x++) {
        const sx = fh ? 7 - x : x, sy = fv ? 7 - y : y;
        const c = pal[t[sy * 8 + sx]] || [255, 0, 255];
        const d = ((oy + y) * w + ox + x) * 4;
        img.data[d] = c[0]; img.data[d + 1] = c[1]; img.data[d + 2] = c[2]; img.data[d + 3] = 255;
      }
    }
  }

  redraw() {
    const pal = this.subPalette();
    const t = this.tiles[this.tile] || this.tiles[0];
    const zi = new ImageData(8, 8);
    this.drawTile(zi, 8, t, 0, 0, pal);
    this.zoom.put(zi);
    this.sw.update(pal, this.color);
    this.info.textContent = `tile ${this.tile} of ${this.tiles.length}, colour ${this.color}`;

    const rows = Math.max(1, Math.ceil(this.tiles.length / 16));
    const si = new ImageData(128, rows * 8);
    this.tiles.forEach((tt, i) => this.drawTile(si, 128, tt, (i % 16) * 8, Math.floor(i / 16) * 8, pal));
    // the selected tile's outline
    const sx = (this.tile % 16) * 8, sy = Math.floor(this.tile / 16) * 8;
    for (let k = 0; k < 8; k++) {
      for (const [x, y] of [[sx + k, sy], [sx + k, sy + 7], [sx, sy + k], [sx + 7, sy + k]]) {
        const d = (y * 128 + x) * 4;
        si.data[d] = 125; si.data[d + 1] = 255; si.data[d + 2] = 79;
      }
    }
    this.set.put(si);

    if (this.map) {
      const w = this.map.w * 8, mi = new ImageData(w, this.map.h * 8);
      this.map.cells.forEach((c, i) => {
        const tt = this.tiles[c.tile] || this.tiles[0];
        this.drawTile(mi, w, tt, (i % this.map.w) * 8, Math.floor(i / this.map.w) * 8, this.subPalette(c.pal || 0), c.h, c.v);
      });
      this.mapCanvas.put(mi);
    }
  }
}

/** An empty map of w x h cells. */
export const emptyMap = (w, h) => ({ w, h, cells: Array.from({ length: w * h }, () => ({ tile: 0, h: false, v: false, pal: 0 })) });
