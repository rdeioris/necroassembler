// NES tools: the PPU asset manager, an image converter, a metasprite editor, the APU sound
// lab, a note table generator, a tracker, a DPCM converter and an iNES header builder.
//
// The models and generators live in nes/ppu.js, nes/apu.js, nes/sound.js and nes/cart.js
// (pure functions, tested in tools/web/tests/nes.test.mjs); this module builds the UI. The
// tools share one in-memory state (pattern tables, palettes, nametable, metasprites, sound
// effects, song) so what one makes the others can use while the page is open.

import { register, syntax, labelFrom } from "./core.js";
import {
  h, field, row, section, button, select, number, slider, checkbox, text, fileButton, dropTarget,
  pixelCanvas, swatches, tabs, split, codeOutput, download, readBytes,
} from "./ui.js";
import { NES_PALETTE, loadImage, scaleImage } from "./image.js";
import { TileEditor } from "./editor.js";
import { Tracker } from "./tracker.js";
import { play, stop, decodeFile, parseWav, noteName, resample } from "./audio.js";
import { renderWrites, NTSC_CPU, PAL_CPU, DMC_PERIODS, NOISE_PERIODS, DUTY_NAMES, dpcmEncode, dpcmDecode, freqOf } from "./nes/apu.js";
import {
  CHANNELS, defaultFrame, sfxSource, sfxWrites, sfxFrameRegs, SFX_PRESETS, SFX_INIT_WRITES, sfxSlide,
  noteTable, noteTableSource, defaultInstruments, musicData, musicWrites, musicSource, MUSIC_INIT_WRITES,
  MUSIC_BASE, dpcmSource,
} from "./nes/sound.js";
import {
  blankChr, chrBytes, chrFromBytes, DEFAULT_PALETTES, palettesBytes, paletteRgb, blankCells, buildAttributes,
  nametableBytes, cellsFromNametable, renderNametable, convertImage, ppuSource, chrRomSource,
  metaspriteSource, scanlineOverflow, oamTile,
} from "./nes/ppu.js";
import { MAPPERS, mapperById, inesSource } from "./nes/cart.js";

export * from "./nes/apu.js";
export * from "./nes/sound.js";
export * from "./nes/ppu.js";
export * from "./nes/cart.js";

// ------------------------------------------------------------------------- shared state

const shared = {
  chr: null, palettes: Uint8Array.from(DEFAULT_PALETTES), cells: null, bgTable: 0, sprTable: 1,
  metasprites: null, tall: false, effects: null, song: null, instruments: null, listeners: new Set(),
};
// created on first use, so importing the module stays cheap
const S = () => {
  if (!shared.chr) {
    shared.chr = blankChr();
    shared.cells = blankCells();
    shared.metasprites = [{ name: "frame", sprites: [] }];
    shared.effects = [{ name: "jump", channel: 0, frames: SFX_PRESETS.jump.frames() }];
    shared.instruments = defaultInstruments();
  }
  return shared;
};
const notify = (from) => { for (const f of shared.listeners) if (f !== from) f(); };
const listen = (f) => { shared.listeners.add(f); return () => shared.listeners.delete(f); };

const toImageData = (img) => new ImageData(img.data, img.width, img.height);
const hex = (n, d = 2) => "$" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");
const filesOf = (ctx) => { const f = ctx.files || {}; return f instanceof Map ? [...f.keys()] : Object.keys(f); };
/** A ctx whose Insert also adds the project files the source needs. */
const withFiles = (ctx, files) => ({ ...ctx, insert: (t) => { for (const [n, d] of files()) ctx.addFile(n, d); ctx.insert(t); } });

/** Draws a tile into RGBA data. pal: 4 RGB colours, transparent: skip colour 0. */
function drawTile(data, w, t, ox, oy, pal, { fh = false, fv = false, transparent = false, dim = false } = {}) {
  for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) {
    const v = t[(fv ? 7 - y : y) * 8 + (fh ? 7 - x : x)];
    if (transparent && !v) continue;
    const px = ox + x, py = oy + y;
    if (px < 0 || py < 0 || px >= w || (py * w + px) * 4 >= data.length) continue;
    const c = pal[v], d = (py * w + px) * 4;
    data[d] = dim ? c[0] >> 1 : c[0]; data[d + 1] = dim ? c[1] >> 1 : c[1]; data[d + 2] = dim ? c[2] >> 1 : c[2]; data[d + 3] = 255;
  }
}

/** A canvas showing a 256-tile pattern table (16 x 16) in a palette; onpick(tile). */
function tablePicker(getTiles, getPal, onpick, getSel = () => -1, scale = 2) {
  const c = pixelCanvas(128, 128, scale);
  c.addEventListener("mousedown", (e) => { const [x, y] = c.pixelAt(e); onpick((y >> 3) * 16 + (x >> 3)); c.redraw(); });
  c.redraw = () => {
    const img = new ImageData(128, 128), tiles = getTiles(), pal = getPal();
    for (let i = 0; i < 256; i++) drawTile(img.data, 128, tiles[i], (i % 16) * 8, (i >> 4) * 8, pal);
    const sel = getSel();
    if (sel >= 0) outline(img.data, 128, (sel % 16) * 8, (sel >> 4) * 8, 8, getSel.h || 8);
    c.put(img);
  };
  c.redraw();
  return c;
}

function outline(data, w, x0, y0, ww, hh, rgb = [125, 255, 79]) {
  const put = (x, y) => { if (x < 0 || y < 0 || x >= w) return; const d = (y * w + x) * 4; if (d + 3 >= data.length) return; data[d] = rgb[0]; data[d + 1] = rgb[1]; data[d + 2] = rgb[2]; data[d + 3] = 255; };
  for (let k = 0; k < ww; k++) { put(x0 + k, y0); put(x0 + k, y0 + hh - 1); }
  for (let k = 0; k < hh; k++) { put(x0, y0 + k); put(x0 + ww - 1, y0 + k); }
}

/** The 64 NES colours as a 16 x 4 grid; onpick(index). */
function nesGrid(onpick, selected = -1) {
  const sw = swatches(NES_PALETTE, { columns: 16, size: 18, selected, onpick: (i) => { onpick(i); sw.update(NES_PALETTE, i); } });
  [...sw.children].forEach((d, i) => { d.title = `${hex(i)}: rgb(${NES_PALETTE[i].join(",")})`; });
  const upd = sw.update;
  sw.update = (cols, sel) => { upd(cols, sel); [...sw.children].forEach((d, i) => { d.title = `${hex(i)}: rgb(${NES_PALETTE[i].join(",")})`; }); };
  return sw;
}

// ================================================================== 1. PPU asset manager

register({
  id: "nes-ppu",
  name: "PPU asset manager",
  group: "NES graphics",
  description: "Pattern tables, palettes and a nametable painter with automatic attributes; .chr/.nam import and export, source and a loader",
  targets: ["nes"],
  open(ctx, root) {
    const st = S();
    const opts = { prefix: "ppu", data: "incbin", chrMode: "rom", ntAddr: 0x2000, zp: 0x00 };
    let table = 0, slot = 1;   // the pattern table being edited; the palette slot being edited

    // --- pattern tables
    const edWrap = h("div");
    const ed = new TileEditor(edWrap, {
      tiles: st.chr[0], colors: 4, palettes: 8, palette: paletteRgb(st.palettes), maxTiles: 256, flips: false,
      onchange: () => { refreshAll(ed); },
      oncolor: (i) => { slot = i; palTab.redraw(); ctx.toast(`Pick a colour below for ${slotName(i)}`); },
    });
    ed.deleteTile = (i) => { ed.tiles[i].fill(0); ed.changed(); };   // a pattern table always has 256 tiles
    const tableSel = select([[0, "$0000"], [1, "$1000"]], 0, (v) => { table = Number(v); ed.tiles = st.chr[table]; ed.tile = Math.min(ed.tile, 255); ed.redraw(); });
    const chrIn = fileButton("Import .chr…", ".chr,.bin", async (f) => {
      const b = await readBytes(f);
      st.chr = chrFromBytes(b);
      ed.tiles = st.chr[table]; ed.redraw();
      refreshAll();
      ctx.toast(`${f.name}: ${b.length} bytes (${Math.min(512, b.length >> 4)} tiles)`);
    });
    const patTab = h("div", {},
      row(h("span", { class: "t-dim" }, "Pattern table"), tableSel, chrIn, button("Export .chr", () => download(`${opts.prefix}.chr`, chrBytes(st.chr)))),
      h("div", { class: "t-dim" }, "Palettes 0-3 are the background's, 4-7 the sprites'. Double-click a colour to change it in the palette tab."),
      edWrap);

    // --- palettes
    const slotName = (i) => `${i < 16 ? "background" : "sprite"} palette ${(i >> 2) & 3}, colour ${i & 3}${i & 3 ? "" : " (the backdrop)"}`;
    const palRows = h("div");
    const palInfo = h("div", { class: "t-dim" });
    const palBytes = h("pre", { class: "t-code" });
    const grid = nesGrid((c) => {
      if ((slot & 3) === 0) st.palettes[0] = c; else st.palettes[slot] = c;
      st.palettes.set(palettesBytes(st.palettes));
      refreshAll();
    });
    const palTab = h("div", {},
      h("div", { class: "t-dim" }, "Click a slot, then a colour. Colour 0 of every palette is the shared backdrop ($3F00; $3F10, $3F14, $3F18, $3F1C mirror $3F00-$3F0C)."),
      palRows, palInfo, grid, palBytes);
    palTab.redraw = () => {
      const rgb = paletteRgb(st.palettes);
      palRows.replaceChildren(...Array.from({ length: 8 }, (_, p) => row(
        h("span", { class: "t-dim", style: { minWidth: "110px" } }, `${p < 4 ? "background" : "sprite"} ${p & 3} (${hex(0x3F00 + p * 4, 4)})`),
        swatches(rgb.slice(p * 4, p * 4 + 4), { columns: 4, size: 22, selected: (slot >> 2) === p ? slot & 3 : -1, onpick: (i) => { slot = p * 4 + i; palTab.redraw(); } }),
        h("span", { class: "t-dim" }, Array.from(st.palettes.subarray(p * 4, p * 4 + 4), (v) => hex(v)).join(" ")),
      )));
      palInfo.textContent = `Editing ${slotName(slot)}: ${hex(st.palettes[(slot & 3) ? slot : 0])}`;
      grid.update(NES_PALETTE, st.palettes[(slot & 3) ? slot : 0]);
      palBytes.textContent = Array.from(palettesBytes(st.palettes), (v) => hex(v)).join(" ");
    };

    // --- nametable
    let tool = "tile", ntTile = 0, ntPal = 0, showGrid = true;
    const nt = pixelCanvas(256, 240, 2);
    const ntInfo = h("div", { class: "t-dim" });
    const warn = h("div", { class: "t-dim", style: { color: "var(--warn)" } });
    const picker = tablePicker(() => st.chr[st.bgTable], () => paletteRgb(st.palettes).slice(ntPal * 4, ntPal * 4 + 4), (t) => { ntTile = t; ntInfo.textContent = `tile ${hex(t)}`; }, () => ntTile);
    let painting = false;
    const paintAt = (e) => {
      const [x, y] = nt.pixelAt(e);
      const cx = x >> 3, cy = y >> 3;
      if (cx < 0 || cy < 0 || cx > 31 || cy > 29) return;
      const c = st.cells[cy * 32 + cx];
      if (e.buttons === 2 || e.button === 2 || tool === "pick") {
        ntTile = c.tile; ntPal = c.pal; palSel.value = String(ntPal); picker.redraw();
        ntInfo.textContent = `tile ${hex(c.tile)}, palette ${c.pal}`;
        return;
      }
      if (tool === "tile") { if (c.tile === ntTile && c.pal === ntPal) return; c.tile = ntTile; c.pal = ntPal; }
      else if (tool === "palette") {
        const ax = cx & ~1, ay = cy & ~1;
        for (const [dx, dy] of [[0, 0], [1, 0], [0, 1], [1, 1]]) if (ay + dy < 30) st.cells[(ay + dy) * 32 + ax + dx].pal = ntPal;
      } else if (tool === "fill") { for (const k of st.cells) { k.tile = ntTile; k.pal = ntPal; } }
      refreshAll();
    };
    nt.addEventListener("mousedown", (e) => { painting = true; paintAt(e); });
    nt.addEventListener("mousemove", (e) => {
      const [x, y] = nt.pixelAt(e);
      if (x >= 0 && y >= 0 && x < 256 && y < 240) ntInfo.textContent = `cell ${x >> 3}, ${y >> 3} (${hex((opts.ntAddr) + (y >> 3) * 32 + (x >> 3), 4)}), attribute byte ${hex(opts.ntAddr + 0x3C0 + (y >> 5) * 8 + (x >> 5), 4)}`;
      if (painting && e.buttons && tool !== "fill") paintAt(e);
    });
    const up = () => { painting = false; };
    window.addEventListener("mouseup", up);
    nt.addEventListener("contextmenu", (e) => e.preventDefault());
    const palSel = select([0, 1, 2, 3].map((p) => [p, `palette ${p}`]), 0, (v) => { ntPal = Number(v); picker.redraw(); });
    const ntIn = fileButton("Import .nam…", ".nam,.bin", async (f) => {
      const b = await readBytes(f);
      st.cells = cellsFromNametable(b);
      refreshAll();
      ctx.toast(`${f.name}: ${b.length >= 1024 ? "nametable and attributes" : "nametable, no attributes"}`);
    });
    const ntTab = h("div", {},
      row(select([["tile", "place tiles"], ["palette", "paint palettes (16x16)"], ["pick", "pick"], ["fill", "fill the screen"]], tool, (v) => { tool = v; }),
        palSel, h("span", { class: "t-dim" }, "background tiles at"),
        select([[0, "$0000"], [1, "$1000"]], st.bgTable, (v) => { st.bgTable = Number(v); refreshAll(); }),
        checkbox(showGrid, (v) => { showGrid = v; drawNt(); }, "16x16 grid")),
      row(ntIn, button("Export .nam", () => download(`${opts.prefix}.nam`, nametableBytes(st.cells))),
        button("Clear", () => { st.cells = blankCells(); refreshAll(); })),
      h("div", { style: { display: "flex", gap: "12px", alignItems: "flex-start", flexWrap: "wrap" } },
        h("div", { class: "t-scroll" }, nt),
        h("div", {}, h("div", { class: "t-dim" }, "Tile (left click picks)"), picker, ntInfo)),
      h("div", { class: "t-dim" }, "Left paints, right picks. As on the hardware a palette covers a 16x16 area: the one most of its four cells use wins, and the preview shows the result."),
      warn);
    const drawNt = () => {
      const a = buildAttributes(st.cells);
      const img = renderNametable(st.chr[st.bgTable], st.cells, st.palettes, a.areas);
      if (showGrid) for (let y = 0; y < 240; y++) for (let x = 0; x < 256; x++) {
        if ((x % 16 && y % 16) || (x % 2 && y % 2)) continue;
        const d = (y * 256 + x) * 4;
        img.data[d] = (img.data[d] + 255) >> 1; img.data[d + 1] = (img.data[d + 1] + 255) >> 1; img.data[d + 2] = (img.data[d + 2] + 255) >> 1;
      }
      for (const c of a.conflicts) outline(img.data, 256, c.x * 16, c.y * 16, 16, 16, [255, 60, 60]);
      nt.put(toImageData(img));
      warn.textContent = a.conflicts.length
        ? `${a.conflicts.length} 16x16 area${a.conflicts.length > 1 ? "s" : ""} would need two palettes (outlined in red): ` + a.conflicts.slice(0, 8).map((c) => `(${c.x * 2},${c.y * 2}) palettes ${c.pals.join("+")}`).join(", ") + (a.conflicts.length > 8 ? "…" : "")
        : "";
    };

    // --- source
    const filesNow = () => {
      const f = [];
      if (opts.data === "incbin") { f.push([`${opts.prefix}.nam`, nametableBytes(st.cells)]); if (opts.chrMode !== "none") f.push([`${opts.prefix}.chr`, chrBytes(st.chr)]); }
      return f;
    };
    const srcState = () => ({ ...opts, palettes: st.palettes, nametable: nametableBytes(st.cells), chr: opts.chrMode === "none" ? null : chrBytes(st.chr), bgTable: st.bgTable, sprTable: st.sprTable });
    const out = codeOutput(withFiles(ctx, filesNow), () => ppuSource(ctx.target, srcState()));
    const romOut = codeOutput(withFiles(ctx, filesNow), () => (opts.chrMode === "rom" ? chrRomSource(ctx.target, srcState()) : syntax(ctx.target).comment("CHR RAM: the loader copies the pattern tables; no CHR ROM bank.") + "\n"));
    const prefix = text(opts.prefix, (v) => { opts.prefix = labelFrom(v || "ppu"); out.refresh(); romOut.refresh(); });
    const srcTab = h("div", {},
      split(h("div", {},
        field("Label prefix", prefix),
        field("Data as", select([["incbin", "project files + .incbin"], ["db", ".db rows"]], opts.data, (v) => { opts.data = v; out.refresh(); romOut.refresh(); })),
        field("Pattern tables", select([["rom", "CHR ROM (a bank at the end)"], ["ram", "CHR RAM (the loader copies them)"], ["none", "leave out"]], opts.chrMode, (v) => { opts.chrMode = v; out.refresh(); romOut.refresh(); })),
        field("Nametable at", select([[0x2000, "$2000"], [0x2400, "$2400"], [0x2800, "$2800"], [0x2C00, "$2C00"]], opts.ntAddr, (v) => { opts.ntAddr = Number(v); out.refresh(); })),
        field("Sprite tiles at", select([[0, "$0000"], [1, "$1000"]], st.sprTable, (v) => { st.sprTable = Number(v); out.refresh(); notify(); })),
        field("Zero page pointer", number(opts.zp, { min: 0, max: 254, oninput: (v) => { opts.zp = v & 0xFF; out.refresh(); } })),
        row(button("Add the files to the project", () => { for (const [n, d] of filesNow()) ctx.addFile(n, d); ctx.toast("Added " + filesNow().map((f) => f[0]).join(", ")); })),
        h("div", { class: "t-dim" }, "Insert also adds the .chr and .nam files to the project when they are .incbin'd."),
      ), h("div", {}, h("div", { class: "t-dim" }, "Palettes, nametable and loader"), out, h("div", { class: "t-dim" }, "CHR ROM: insert at the end of the source, after the PRG banks"), romOut)));

    const refreshAll = (from) => {
      ed.palette.splice(0, 32, ...paletteRgb(st.palettes));
      if (from !== ed) ed.redraw();
      palTab.redraw(); picker.redraw(); drawNt();
      out.refresh(); romOut.refresh();
      notify(onShared);
    };
    const onShared = () => { ed.tiles = st.chr[table]; ed.palette.splice(0, 32, ...paletteRgb(st.palettes)); ed.redraw(); palTab.redraw(); picker.redraw(); drawNt(); out.refresh(); romOut.refresh(); };
    const unlisten = listen(onShared);
    palTab.redraw(); drawNt();
    root.append(tabs([["Pattern tables", patTab], ["Palettes", palTab], ["Nametable", ntTab], ["Source", srcTab]]));
    return () => { unlisten(); window.removeEventListener("mouseup", up); };
  },
});

// ================================================================== 2. image converter

register({
  id: "nes-png",
  name: "Image to CHR + nametable",
  group: "NES graphics",
  description: "Converts a picture (up to 256x240) to NES tiles, 4 background palettes chosen per 16x16 area, a nametable and attributes",
  targets: ["nes"],
  open(ctx, root) {
    const st = { img: null, name: "picture", fit: "crop", dither: "none", backdrop: -1, keepBlank: true, table: 0, chrMode: "rom", data: "incbin", result: null };
    const preview = pixelCanvas(256, 240, 2);
    const tilesView = pixelCanvas(128, 128, 2);
    const info = h("div", { class: "t-dim" }, "Drop an image here or choose one (PNG, GIF, BMP, JPEG).");
    const warn = h("div", { class: "t-dim", style: { color: "var(--warn)" } });
    const palView = h("div");
    const files = () => {
      const r = st.result;
      if (!r || st.data !== "incbin") return [];
      const f = [[`${st.name}.nam`, Uint8Array.from([...r.nametable, ...r.attr])]];
      if (st.chrMode !== "none") f.push([`${st.name}.chr`, chrOf(r)]);
      return f;
    };
    const chrOf = (r) => {
      const t = blankChr();
      r.tiles.slice(0, 256).forEach((x, i) => { t[st.table][i] = x; });
      return chrBytes(t);
    };
    const srcState = () => {
      const r = st.result;
      return { prefix: st.name, palettes: r.palettes, nametable: Uint8Array.from([...r.nametable, ...r.attr]), chr: st.chrMode === "none" ? null : chrOf(r), chrMode: st.chrMode, data: st.data, bgTable: st.table, sprTable: st.table ^ 1, ntAddr: 0x2000, zp: 0 };
    };
    const out = codeOutput(withFiles(ctx, files), () => (st.result ? ppuSource(ctx.target, srcState()) + (st.chrMode === "rom" ? "\n" + syntax(ctx.target).comment(chrRomSource(ctx.target, srcState()).trim()) + "\n" : "") : syntax(ctx.target).comment("Choose an image first.") + "\n"));
    const convert = () => {
      if (!st.img) return;
      let img = st.img;
      if (st.fit === "scale" && (img.width > 256 || img.height > 240)) {
        const k = Math.min(256 / img.width, 240 / img.height);
        img = scaleImage(img, Math.max(1, Math.round(img.width * k)), Math.max(1, Math.round(img.height * k)));
      }
      const r = convertImage(img, { backdrop: st.backdrop, dither: st.dither, keepBlank: st.keepBlank });
      st.result = r;
      const cells = Array.from(r.nametable, (t) => ({ tile: t, pal: 0 }));
      const tiles = r.tiles.slice(0, 256);
      while (tiles.length < 256) tiles.push(new Uint8Array(64));
      preview.put(toImageData(renderNametable(tiles, cells, r.palettes, r.areas)));
      const tv = new ImageData(128, 128), rgb = paletteRgb(r.palettes);
      tiles.forEach((t, i) => drawTile(tv.data, 128, t, (i % 16) * 8, (i >> 4) * 8, [rgb[0], [100, 100, 100], [170, 170, 170], [240, 240, 240]]));
      tilesView.put(tv);
      palView.replaceChildren(...[0, 1, 2, 3].map((p) => row(h("span", { class: "t-dim" }, `palette ${p}`), swatches(rgb.slice(p * 4, p * 4 + 4), { columns: 4, size: 18 }),
        h("span", { class: "t-dim" }, Array.from(r.palettes.subarray(p * 4, p * 4 + 4), (v) => hex(v)).join(" ") + ` - ${r.areas.filter((a) => a === p).length} areas`))));
      info.textContent = `${st.img.width}x${st.img.height}: ${r.tiles.length} unique tiles${st.keepBlank ? " (tile 0 blank)" : ""}, backdrop ${hex(r.backdrop)}`;
      warn.textContent = r.warnings.join(" ");
      out.refresh();
    };
    const load = async (f) => {
      try { st.img = await loadImage(f); } catch (e) { ctx.toast(`Cannot read ${f.name}: ${e.message}`); return; }
      st.name = labelFrom(f.name);
      name.value = st.name;
      convert();
    };
    const name = text(st.name, (v) => { st.name = labelFrom(v || "picture"); out.refresh(); });
    const bdLabel = h("span", { class: "t-dim" }, "automatic (the most common colour)");
    const bdGrid = nesGrid((i) => { st.backdrop = i; bdLabel.textContent = hex(i); convert(); });
    const left = h("div", {},
      row(fileButton("Choose an image…", "image/*", load)),
      info,
      field("Label / file name", name),
      field("Larger images", select([["crop", "crop to 256x240"], ["scale", "scale down to fit"]], st.fit, (v) => { st.fit = v; convert(); })),
      field("Dithering", select([["none", "none"], ["ordered", "ordered (4x4)"]], st.dither, (v) => { st.dither = v; convert(); })),
      field("Tile 0", checkbox(st.keepBlank, (v) => { st.keepBlank = v; convert(); }, "keep blank")),
      field("Pattern table", select([[0, "$0000"], [1, "$1000"]], st.table, (v) => { st.table = Number(v); out.refresh(); })),
      field("Pattern tables", select([["rom", "CHR ROM"], ["ram", "CHR RAM (copied by the loader)"], ["none", "leave out"]], st.chrMode, (v) => { st.chrMode = v; out.refresh(); })),
      field("Data as", select([["incbin", "project files + .incbin"], ["db", ".db rows"]], st.data, (v) => { st.data = v; out.refresh(); })),
      section("Backdrop (colour 0)", row(bdLabel, button("Automatic", () => { st.backdrop = -1; bdLabel.textContent = "automatic (the most common colour)"; convert(); })), bdGrid),
      row(
        button("Send to the PPU asset manager", () => {
          const r = st.result;
          if (!r) { ctx.toast("Convert an image first"); return; }
          const s = S();
          r.tiles.slice(0, 256).forEach((t, i) => { s.chr[st.table][i] = Uint8Array.from(t); });
          s.palettes.set(r.palettes.subarray(0, 16));
          s.palettes.set(palettesBytes(s.palettes));
          s.cells = Array.from(r.nametable, (t, i) => ({ tile: t, pal: r.areas[((i >> 5) >> 1) * 16 + ((i % 32) >> 1)] }));
          s.bgTable = st.table;
          notify();
          ctx.toast("Sent: open the PPU asset manager to edit it");
        }),
        button("Download .chr", () => st.result && download(`${st.name}.chr`, chrOf(st.result))),
        button("Download .nam", () => st.result && download(`${st.name}.nam`, Uint8Array.from([...st.result.nametable, ...st.result.attr]))),
      ),
    );
    const right = h("div", {},
      h("div", { class: "t-dim" }, "As the NES shows it"), h("div", { class: "t-scroll" }, preview), warn, palView,
      h("div", { class: "t-dim" }, "Tiles (in grey)"), tilesView, out);
    root.append(dropTarget(split(left, right), load));
  },
});

// ================================================================== 3. metasprites

register({
  id: "nes-metasprite",
  name: "Metasprite editor",
  group: "NES graphics",
  description: "Arranges 8x8 or 8x16 sprites into metasprites; emits OAM tables and a drawing routine, warns about lines with more than 8 sprites",
  targets: ["nes"],
  open(ctx, root) {
    const st = S();
    const opts = { zp: 0x10, oam: 0x0200, routine: true };
    let cur = 0, sel = -1, pickTile = 0, pickPal = 0;
    const ms = () => st.metasprites[cur];
    const SC = 4, W = 96, H = 96, OX = 48, OY = 48;   // canvas: 96x96 pixels, origin in the middle
    const cv = pixelCanvas(W, H, SC);
    const warn = h("div", { class: "t-dim", style: { color: "var(--warn)" } });
    const props = h("div");
    const list = h("div");
    const frameSel = select([], 0, (v) => { cur = Number(v); sel = -1; redraw(); });
    const sprPal = (p) => paletteRgb(st.palettes).slice(16 + p * 4, 20 + p * 4);
    const tiles = (tbl) => st.chr[tbl];
    const picker = tablePicker(() => tiles(st.sprTable), () => sprPal(pickPal), (t) => {
      pickTile = t;
      const sp = ms().sprites[sel];
      if (sp) { sp.tile = st.tall ? t & 0xFE : t; redraw(); }
    }, () => pickTile);
    const out = codeOutput(ctx, () => metaspriteSource(ctx.target, st.metasprites, { tall: st.tall, ...opts }));

    const hit = (px, py) => {
      const hgt = st.tall ? 16 : 8;
      for (let i = 0; i < ms().sprites.length; i++) {   // sprite 0 is on top
        const sp = ms().sprites[i];
        const x = OX + sp.x, y = OY + sp.y + 1;
        if (px >= x && px < x + 8 && py >= y && py < y + hgt) return i;
      }
      return -1;
    };
    let drag = null;
    cv.addEventListener("mousedown", (e) => {
      const [px, py] = cv.pixelAt(e);
      const i = hit(px, py);
      sel = i;
      if (i >= 0) drag = { i, dx: px - ms().sprites[i].x, dy: py - ms().sprites[i].y };
      redraw();
    });
    cv.addEventListener("mousemove", (e) => {
      if (!drag || !e.buttons) return;
      const [px, py] = cv.pixelAt(e);
      const sp = ms().sprites[drag.i];
      const nx = Math.max(-128, Math.min(127, px - drag.dx)), ny = Math.max(-128, Math.min(127, py - drag.dy));
      if (nx !== sp.x || ny !== sp.y) { sp.x = nx; sp.y = ny; redraw(); }
    });
    const up = () => { drag = null; };
    window.addEventListener("mouseup", up);

    const addSprite = () => {
      if (ms().sprites.length >= 64) { ctx.toast("OAM holds 64 sprites"); return; }
      ms().sprites.push({ x: -4, y: -5, tile: st.tall ? pickTile & 0xFE : pickTile, table: st.tall ? st.sprTable : 0, pal: pickPal, h: false, v: false, behind: false });
      sel = ms().sprites.length - 1;
      redraw();
    };
    const redraw = () => {
      frameSel.replaceChildren(...st.metasprites.map((m, i) => h("option", { value: String(i) }, `${i}: ${m.name}`)));
      frameSel.value = String(cur);
      const rgb = paletteRgb(st.palettes);
      const img = new ImageData(W, H);
      const bd = rgb[0];
      for (let i = 0; i < W * H; i++) img.data.set([bd[0], bd[1], bd[2], 255], i * 4);
      for (let k = 0; k < W; k++) { const d1 = (OY * W + k) * 4, d2 = (k * W + OX) * 4; img.data.set([90, 90, 90], d1); img.data.set([90, 90, 90], d2); }
      const sprites = ms().sprites;
      for (let i = sprites.length - 1; i >= 0; i--) {
        const sp = sprites[i], pal = sprPal(sp.pal), x = OX + sp.x, y = OY + sp.y + 1;
        if (st.tall) {
          const tb = tiles(sp.table & 1), top = sp.tile & 0xFE;
          const [a, b] = sp.v ? [top + 1, top] : [top, top + 1];
          drawTile(img.data, W, tb[a], x, y, pal, { fh: sp.h, fv: sp.v, transparent: true, dim: sp.behind });
          drawTile(img.data, W, tb[b], x, y + 8, pal, { fh: sp.h, fv: sp.v, transparent: true, dim: sp.behind });
        } else drawTile(img.data, W, tiles(st.sprTable)[sp.tile & 0xFF], x, y, pal, { fh: sp.h, fv: sp.v, transparent: true, dim: sp.behind });
      }
      if (sprites[sel]) outline(img.data, W, OX + sprites[sel].x, OY + sprites[sel].y + 1, 8, st.tall ? 16 : 8);
      cv.put(img);
      picker.redraw();
      // sprite list and properties
      list.replaceChildren(...sprites.map((sp, i) => h("div", {
        class: "t-dim", style: { cursor: "pointer", color: i === sel ? "var(--glow)" : "" }, onclick: () => { sel = i; redraw(); },
      }, `${i}: tile ${hex(oamTile(sp, st.tall))} at ${sp.x}, ${sp.y}, palette ${sp.pal}${sp.h ? " ⇆" : ""}${sp.v ? " ⇅" : ""}${sp.behind ? " behind" : ""}`)));
      const sp = sprites[sel];
      props.replaceChildren(sp ? h("div", {},
        row(h("span", { class: "t-dim" }, "x"), number(sp.x, { min: -128, max: 127, oninput: (v) => { sp.x = v | 0; redraw(); } }),
          h("span", { class: "t-dim" }, "y"), number(sp.y, { min: -128, max: 127, oninput: (v) => { sp.y = v | 0; redraw(); } }),
          h("span", { class: "t-dim" }, "tile"), number(sp.tile, { min: 0, max: 255, step: st.tall ? 2 : 1, oninput: (v) => { sp.tile = (st.tall ? v & 0xFE : v) & 0xFF; redraw(); } })),
        row(h("span", { class: "t-dim" }, "palette"), select([0, 1, 2, 3].map((p) => [p, `sprite ${p}`]), sp.pal, (v) => { sp.pal = Number(v); redraw(); }),
          st.tall ? select([[0, "table $0000"], [1, "table $1000"]], sp.table, (v) => { sp.table = Number(v); redraw(); }) : null),
        row(checkbox(sp.h, (v) => { sp.h = v; redraw(); }, "flip ⇆"), checkbox(sp.v, (v) => { sp.v = v; redraw(); }, "flip ⇅"),
          checkbox(sp.behind, (v) => { sp.behind = v; redraw(); }, "behind the background")),
        row(button("Delete", () => { sprites.splice(sel, 1); sel = Math.min(sel, sprites.length - 1); redraw(); }),
          button("Up (more priority)", () => { if (sel > 0) { [sprites[sel - 1], sprites[sel]] = [sprites[sel], sprites[sel - 1]]; sel--; redraw(); } }),
          button("Down", () => { if (sel < sprites.length - 1) { [sprites[sel + 1], sprites[sel]] = [sprites[sel], sprites[sel + 1]]; sel++; redraw(); } }),
          button("Duplicate", () => { if (sprites.length < 64) { sprites.push({ ...sp, x: sp.x + 8 }); sel = sprites.length - 1; redraw(); } })),
      ) : h("div", { class: "t-dim" }, "Click a sprite to edit it, drag to move it."));
      const of = scanlineOverflow(sprites, st.tall);
      warn.textContent = of.length ? `More than 8 sprites on ${of.length} line${of.length > 1 ? "s" : ""} (${of[0].y}${of.length > 1 ? ` to ${of[of.length - 1].y}` : ""}, up to ${Math.max(...of.map((o) => o.n))}): the PPU drops the sprites past the 8th there.` : "";
      out.refresh();
    };
    const left = h("div", {},
      row(h("span", { class: "t-dim" }, "Metasprite"), frameSel,
        button("New", () => { st.metasprites.push({ name: `frame${st.metasprites.length}`, sprites: [] }); cur = st.metasprites.length - 1; sel = -1; redraw(); }),
        button("Copy", () => { st.metasprites.push({ name: ms().name + "_copy", sprites: ms().sprites.map((s) => ({ ...s })) }); cur = st.metasprites.length - 1; redraw(); }),
        button("Rename", () => { const n = prompt("Name", ms().name); if (n) { ms().name = labelFrom(n); redraw(); } }),
        button("Delete", () => { if (st.metasprites.length > 1) { st.metasprites.splice(cur, 1); cur = 0; sel = -1; redraw(); } })),
      row(checkbox(st.tall, (v) => { st.tall = v; redraw(); }, "8x16 sprites (PPUCTRL bit 5)"),
        h("span", { class: "t-dim" }, "tiles from"), select([[0, "$0000"], [1, "$1000"]], st.sprTable, (v) => { st.sprTable = Number(v); redraw(); notify(onShared); }),
        fileButton("Import .chr…", ".chr,.bin", async (f) => { st.chr = chrFromBytes(await readBytes(f)); notify(onShared); redraw(); })),
      row(h("span", { class: "t-dim" }, "Palette"), select([0, 1, 2, 3].map((p) => [p, `sprite ${p}`]), 0, (v) => { pickPal = Number(v); picker.redraw(); }),
        button("Add sprite", addSprite, true)),
      h("div", { class: "t-dim" }, "Tiles: click to pick (and to change the selected sprite's tile)"), picker,
      section("Sprite", props),
      section("Sprites (OAM order: the first is drawn on top)", list),
      section("Output",
        field("Zero page", number(opts.zp, { min: 0, max: 250, oninput: (v) => { opts.zp = v & 0xFF; out.refresh(); } })),
        field("OAM buffer", select([[0x0200, "$0200"], [0x0300, "$0300"], [0x0700, "$0700"]], opts.oam, (v) => { opts.oam = Number(v); out.refresh(); })),
        field("Routine", checkbox(opts.routine, (v) => { opts.routine = v; out.refresh(); }, "include ms_draw"))),
    );
    const onShared = () => redraw();
    const unlisten = listen(onShared);
    root.append(split(left, h("div", {}, h("div", { class: "t-dim" }, "The origin is where the grey lines cross; sprites behind the background are shown darker."), cv, warn, out)));
    redraw();
    return () => { unlisten(); window.removeEventListener("mouseup", up); };
  },
});

// ================================================================== 4. APU sound lab

register({
  id: "nes-sfx",
  name: "APU sound lab",
  group: "NES sound",
  description: "Sound effects for the pulse, triangle and noise channels, frame by frame, with an APU preview and a 6502 player",
  targets: ["nes", "6502"],
  open(ctx, root) {
    const st = S();
    const opts = { zp: 0xE0, player: true, standard: "ntsc" };
    let cur = 0;
    const fx = () => st.effects[cur];
    const out = codeOutput(ctx, () => sfxSource(ctx.target, st.effects, opts));
    const effSel = select([], 0, (v) => { cur = Number(v); rebuild(); });
    const chanSel = select(CHANNELS.map((n, i) => [i, n]), 0, (v) => {
      fx().channel = Number(v);
      fx().frames = fx().frames.map(() => defaultFrame(fx().channel));
      rebuild();
    });
    const graph = pixelCanvas(256, 48, 2);
    const tableWrap = h("div", { class: "t-scroll", style: { maxHeight: "38vh" } });
    const playFx = () => {
      const { samples, rate } = renderWrites([SFX_INIT_WRITES, ...sfxWrites(fx())], { standard: opts.standard, tail: 10 });
      play(samples, rate);
    };

    // quick builder
    const qb = { n: 12, t0: 400, t1: 200, v0: 15, v1: 2, duty: 2, p0: 4, p1: 12, mode: false };
    const build = () => {
      const ch = fx().channel;
      fx().frames = sfxSlide(ch, qb.n, { duty: qb.duty, timer: qb.t0, vol: qb.v0, period: qb.p0, mode: qb.mode, linear: 127 }, { timer: qb.t1, vol: qb.v1, period: qb.p1 });
      rebuild();
    };
    const qbBox = section("Quick builder: a slide from the first values to the second",
      row(h("span", { class: "t-dim" }, "frames"), number(qb.n, { min: 1, max: 254, oninput: (v) => { qb.n = v; } }),
        h("span", { class: "t-dim" }, "duty"), select(DUTY_NAMES.map((n, i) => [i, n]), qb.duty, (v) => { qb.duty = Number(v); })),
      row(h("span", { class: "t-dim" }, "timer"), number(qb.t0, { min: 0, max: 2047, oninput: (v) => { qb.t0 = v; } }), "→", number(qb.t1, { min: 0, max: 2047, oninput: (v) => { qb.t1 = v; } })),
      row(h("span", { class: "t-dim" }, "volume"), number(qb.v0, { min: 0, max: 15, oninput: (v) => { qb.v0 = v; } }), "→", number(qb.v1, { min: 0, max: 15, oninput: (v) => { qb.v1 = v; } })),
      row(h("span", { class: "t-dim" }, "noise period"), number(qb.p0, { min: 0, max: 15, oninput: (v) => { qb.p0 = v; } }), "→", number(qb.p1, { min: 0, max: 15, oninput: (v) => { qb.p1 = v; } }),
        checkbox(qb.mode, (v) => { qb.mode = v; }, "short noise")),
      row(button("Build", build)));

    const cols = (ch) => ch < 2
      ? [["duty", "duty"], ["vol", "vol"], ["constVol", "const"], ["loop", "halt"], ["timer", "timer"], ["swEn", "sweep"], ["swP", "P"], ["swNeg", "neg"], ["swShift", "S"], ["len", "len"], ["retrigger", "restart"]]
      : ch === 2 ? [["control", "control"], ["linear", "linear"], ["timer", "timer"], ["len", "len"], ["retrigger", "restart"]]
        : [["vol", "vol"], ["constVol", "const"], ["loop", "halt"], ["mode", "short"], ["period", "period"], ["len", "len"], ["retrigger", "restart"]];
    const LIMITS = { vol: 15, timer: 2047, swP: 7, swShift: 7, len: 31, linear: 127, period: 15 };
    const BOOLS = new Set(["constVol", "loop", "swEn", "swNeg", "retrigger", "control", "mode"]);
    const rebuild = () => {
      effSel.replaceChildren(...st.effects.map((e, i) => h("option", { value: String(i) }, `${i}: ${e.name} (${CHANNELS[e.channel]})`)));
      effSel.value = String(cur);
      chanSel.value = String(fx().channel);
      const ch = fx().channel, c = cols(ch);
      const head = h("tr", {}, h("th", {}, "#"), ...c.map(([, n]) => h("th", {}, n)), h("th", {}, "Hz"), h("th", {}, ""));
      const rows = fx().frames.map((f, i) => {
        const hz = h("td", { class: "t-dim" });
        const setHz = () => {
          if (ch === 3) hz.textContent = `${Math.round((opts.standard === "pal" ? PAL_CPU : NTSC_CPU) / NOISE_PERIODS[opts.standard][f.period])} Hz clock`;
          else hz.textContent = Math.round(freqOf(f.timer, opts.standard === "pal" ? PAL_CPU : NTSC_CPU, ch === 2)) + (ch < 2 && f.timer < 8 ? " (muted)" : "");
        };
        setHz();
        const cells = c.map(([k]) => {
          let el;
          if (k === "duty") el = select(DUTY_NAMES.map((n, j) => [j, n]), f.duty, (v) => { f.duty = Number(v); changed(); });
          else if (BOOLS.has(k)) el = checkbox(!!f[k], (v) => { f[k] = v; changed(); });
          else el = number(f[k], { min: 0, max: LIMITS[k], oninput: (v) => { f[k] = Math.max(0, Math.min(LIMITS[k], v | 0)); setHz(); changed(); } });
          if (el.classList && el.tagName === "INPUT" && el.type === "number") el.style.width = k === "timer" ? "64px" : "46px";
          return h("td", {}, el);
        });
        return h("tr", {}, h("td", { class: "t-dim" }, String(i)), ...cells, hz, h("td", {},
          button("+", () => { fx().frames.splice(i + 1, 0, { ...f, retrigger: false }); rebuild(); }),
          button("×", () => { if (fx().frames.length > 1) { fx().frames.splice(i, 1); rebuild(); } })));
      });
      tableWrap.replaceChildren(h("table", { class: "t-tracker" }, h("thead", {}, head), h("tbody", {}, ...rows)));
      changed();
    };
    const changed = () => {
      // a graph: volume (bars) and pitch (dots) frame by frame
      const img = new ImageData(256, 48), frames = fx().frames, ch = fx().channel;
      const w = Math.max(1, Math.floor(256 / Math.max(1, frames.length)));
      frames.forEach((f, i) => {
        const vol = ch === 2 ? (f.linear ? 12 : 0) : f.vol;
        for (let y = 0; y < vol * 3; y++) for (let x = 0; x < w - 1; x++) img.data.set([60, 140, 60, 255], ((47 - y) * 256 + i * w + x) * 4);
        const p = ch === 3 ? f.period / 15 : Math.log2(Math.max(1, f.timer)) / 11;
        const py = Math.max(0, Math.min(47, Math.round(p * 47)));
        for (let x = 0; x < w; x++) img.data.set([230, 200, 80, 255], (py * 256 + i * w + x) * 4);
      });
      graph.put(img);
      out.refresh();
    };
    const left = h("div", {},
      row(h("span", { class: "t-dim" }, "Effect"), effSel,
        button("New", () => { if (st.effects.length < 128) { st.effects.push({ name: `fx${st.effects.length}`, channel: 0, frames: [defaultFrame(0)] }); cur = st.effects.length - 1; rebuild(); } }),
        button("Copy", () => { st.effects.push({ name: fx().name + "_copy", channel: fx().channel, frames: fx().frames.map((f) => ({ ...f })) }); cur = st.effects.length - 1; rebuild(); }),
        button("Rename", () => { const n = prompt("Name", fx().name); if (n) { fx().name = labelFrom(n); rebuild(); } }),
        button("Delete", () => { if (st.effects.length > 1) { st.effects.splice(cur, 1); cur = 0; rebuild(); } })),
      row(h("span", { class: "t-dim" }, "Channel"), chanSel,
        h("span", { class: "t-dim" }, "Preset"), select([["", "…"], ...Object.keys(SFX_PRESETS).map((k) => [k, k])], "", (v) => {
          if (!v) return;
          const p = SFX_PRESETS[v];
          Object.assign(fx(), { channel: p.channel, frames: p.frames() });
          rebuild();
        })),
      row(button("▶ Play", playFx, true), button("■ Stop", () => stop()),
        select([["ntsc", "NTSC (1789773 Hz, 60 fps)"], ["pal", "PAL (1662607 Hz, 50 fps)"]], opts.standard, (v) => { opts.standard = v; rebuild(); })),
      graph,
      qbBox,
      section("Player", field("Zero page (19 bytes)", number(opts.zp, { min: 0, max: 237, oninput: (v) => { opts.zp = v & 0xFF; out.refresh(); } })),
        field("Routines", checkbox(opts.player, (v) => { opts.player = v; out.refresh(); }, "include sfx_init / sfx_play / sfx_update"))),
    );
    root.append(split(left, h("div", {},
      h("div", { class: "t-dim" }, "One row a frame (1/60 s). Registers: duty, volume, constant volume (else the envelope with volume as its period), halt (length counter halt / envelope loop), timer (11 bits), sweep enable, period, negate and shift, length index; the high byte is written only when it changes or with restart."),
      tableWrap, out)));
    rebuild();
    return () => stop();
  },
});

// ================================================================== 5. note tables

register({
  id: "nes-notes",
  name: "Note table",
  group: "NES sound",
  description: "11-bit timer periods for each note, NTSC or PAL, any tuning; flags notes the channels cannot play",
  targets: ["nes", "6502"],
  open(ctx, root) {
    const st = { clock: NTSC_CPU, a4: 440, lo: 33, hi: 108, channel: "pulse", label: "notes", constants: false };
    const view = h("div", { class: "t-scroll", style: { maxHeight: "40vh" } });
    const out = codeOutput(ctx, () => noteTableSource(ctx.target, st));
    const noteOpts = Array.from({ length: 128 }, (_, n) => [n, `${noteName(n)} (${n})`]);
    const refresh = () => {
      if (st.hi < st.lo) [st.lo, st.hi] = [st.hi, st.lo];
      const t = noteTable(st);
      view.replaceChildren(h("table", { class: "t-tracker" },
        h("thead", {}, h("tr", {}, ...["index", "note", "wanted Hz", "period", "plays Hz", "cents", ""].map((x) => h("th", {}, x)))),
        h("tbody", {}, ...t.map((e, i) => h("tr", {},
          h("td", { class: "t-dim" }, String(i)), h("td", {}, e.name), h("td", {}, e.freq.toFixed(2)), h("td", {}, hex(e.period, 3)),
          h("td", {}, e.actual.toFixed(2)), h("td", { class: "t-dim" }, (e.cents >= 0 ? "+" : "") + e.cents.toFixed(1)),
          h("td", { style: { color: e.ok ? "" : "var(--warn)" } }, e.ok ? "" : e.why))))));
      out.refresh();
    };
    const left = h("div", {},
      field("System", select([[NTSC_CPU, "NTSC (1789773 Hz)"], [PAL_CPU, "PAL (1662607 Hz)"]], st.clock, (v) => { st.clock = Number(v); refresh(); })),
      field("A4 (Hz)", number(st.a4, { min: 400, max: 480, step: 0.1, oninput: (v) => { if (v > 0) { st.a4 = v; refresh(); } } })),
      field("Channel", select([["pulse", "pulse: f = CPU / (16 (t + 1))"], ["triangle", "triangle: f = CPU / (32 (t + 1))"]], st.channel, (v) => { st.channel = v; refresh(); })),
      field("From", select(noteOpts, st.lo, (v) => { st.lo = Number(v); refresh(); })),
      field("To", select(noteOpts, st.hi, (v) => { st.hi = Number(v); refresh(); })),
      field("Label", text(st.label, (v) => { st.label = labelFrom(v || "notes"); refresh(); })),
      field("Constants", checkbox(st.constants, (v) => { st.constants = v; refresh(); }, "NOTE_C4 = index…")),
      h("div", { class: "t-dim" }, "The triangle plays an octave lower than a pulse channel with the same period. Pulse periods below 8 are muted by the hardware; 11 bits reach down to A1 on the pulses, A0 on the triangle (NTSC)."),
    );
    root.append(split(left, h("div", {}, view, out)));
    refresh();
  },
});

// ================================================================== 6. tracker

register({
  id: "nes-tracker",
  name: "Tracker",
  group: "NES sound",
  description: "A 4-channel song (pulse 1, pulse 2, triangle, noise) with duty and volume-envelope instruments; APU preview and a 6502 music player",
  targets: ["nes", "6502"],
  open(ctx, root) {
    const st = S();
    const opts = { zp: 0xD0, ram: 0x0300, standard: "ntsc", a4: 440 };
    const clock = () => (opts.standard === "pal" ? PAL_CPU : NTSC_CPU);
    let out = null, ci = 0;
    const instBox = h("div");
    const envView = pixelCanvas(64, 16, 4);
    const renderSong = (song) => {
      const frames = musicWrites(musicData(song, st.instruments, { clock: clock(), a4: opts.a4 }), song.rows * song.speed);
      return renderWrites([MUSIC_INIT_WRITES, ...frames], { standard: opts.standard });
    };
    const trWrap = h("div");
    const tr = new Tracker(trWrap, {
      channels: CHANNELS, instruments: st.instruments.map((i) => i.name), rows: 32, speed: 6,
      song: st.song || undefined, noteRange: [MUSIC_BASE, 108],
      render: renderSong, onchange: (song) => { st.song = song; out.refresh(); },
    });
    st.song = tr.song;
    out = codeOutput(ctx, () => musicSource(ctx.target, tr.song, st.instruments, { ...opts, clock: clock() }));
    const drawEnv = () => {
      const img = new ImageData(64, 16), env = st.instruments[ci].env;
      env.slice(0, 64).forEach((v, x) => { for (let y = 0; y < v; y++) img.data.set([60, 160, 60, 255], ((15 - y) * 64 + x) * 4); });
      envView.put(img);
    };
    envView.addEventListener("mousedown", (e) => {
      const [x, y] = envView.pixelAt(e);
      const env = st.instruments[ci].env;
      while (env.length <= x) env.push(env.length ? env[env.length - 1] : 0);
      env[x] = Math.max(0, Math.min(15, 15 - y + (e.button === 2 ? -15 : 0)));
      if (e.shiftKey) env.length = x + 1;
      instUI();
    });
    envView.addEventListener("contextmenu", (e) => e.preventDefault());
    const instUI = () => {
      const ins = st.instruments[ci];
      instBox.replaceChildren(
        row(select(st.instruments.map((x, i) => [i, `${i.toString(16).toUpperCase()}: ${x.name}`]), ci, (v) => { ci = Number(v); instUI(); }),
          button("New", () => { if (st.instruments.length < 16) { st.instruments.push({ name: `inst${st.instruments.length}`, duty: 2, env: [15, 12, 9, 6], noise: false }); ci = st.instruments.length - 1; names(); instUI(); } }),
          button("Rename", () => { const n = prompt("Name", ins.name); if (n) { ins.name = n.slice(0, 16); names(); instUI(); } })),
        row(h("span", { class: "t-dim" }, "duty"), select(DUTY_NAMES.map((n, i) => [i, n]), ins.duty, (v) => { ins.duty = Number(v); out.refresh(); }),
          checkbox(ins.noise, (v) => { ins.noise = v; out.refresh(); }, "short noise (mode 1)")),
        row(h("span", { class: "t-dim" }, "envelope"), text(ins.env.join(" "), (v) => {
          const e = v.split(/[\s,]+/).filter(Boolean).map((x) => Math.max(0, Math.min(15, parseInt(x, 16) >= 0 && /^[0-9a-f]$/i.test(x) ? parseInt(x, 16) : Number(x) | 0)));
          if (e.length) { ins.env = e.slice(0, 64); drawEnv(); out.refresh(); }
        }, { style: { width: "220px" } })),
        envView,
        h("div", { class: "t-dim" }, "A volume a frame (0-15), the last held. Click the graph to draw; shift-click ends it there."),
      );
      drawEnv();
      out.refresh();
    };
    const names = () => tr.setInstruments(st.instruments.map((i) => i.name));
    const left = h("div", {},
      section("Instruments", instBox),
      section("Song",
        field("System", select([["ntsc", "NTSC, 60 frames/s"], ["pal", "PAL, 50 frames/s"]], opts.standard, (v) => { opts.standard = v; out.refresh(); })),
        field("A4 (Hz)", number(opts.a4, { min: 400, max: 480, oninput: (v) => { if (v > 0) { opts.a4 = v; out.refresh(); } } })),
        field("Zero page (12 bytes)", number(opts.zp, { min: 0, max: 244, oninput: (v) => { opts.zp = v & 0xFF; out.refresh(); } })),
        field("RAM (57 bytes)", select([[0x0300, "$0300"], [0x0400, "$0400"], [0x0500, "$0500"], [0x0600, "$0600"], [0x0700, "$0700"]], opts.ram, (v) => { opts.ram = Number(v); out.refresh(); })),
        row(button("Save song…", () => download("song.json", JSON.stringify({ instruments: st.instruments, song: tr.song }, null, 1))),
          fileButton("Load song…", ".json", async (f) => {
            try {
              const j = JSON.parse(await f.text());
              if (j.instruments) st.instruments.splice(0, st.instruments.length, ...j.instruments);
              if (j.song) { tr.song = j.song; st.song = j.song; tr.redraw(); }
              names(); ci = 0; instUI();
            } catch (e) { ctx.toast(`Cannot read ${f.name}: ${e.message}`); }
          })),
        h("div", { class: "t-dim" }, "Triangle notes sound as written (the player reads its period an octave up). Noise: the note picks one of the 16 periods (higher notes, higher noise)."),
      ),
    );
    root.append(h("div", {}, trWrap, split(left, out)));
    instUI();
    return () => stop();
  },
});

// ================================================================== 7. DPCM

register({
  id: "nes-dpcm",
  name: "DPCM converter",
  group: "NES sound",
  description: "WAV to 1-bit delta samples for the DMC at any of its 16 rates, 64-byte aligned for $C000+, with a preview",
  targets: ["nes", "6502"],
  open(ctx, root) {
    const st = { src: null, rate: 44100, name: "sample", rateIndex: 15, gain: 1, level: 64, loop: false, start: 0, length: 0, standard: "ntsc", enc: null, player: true };
    const info = h("div", { class: "t-dim" }, "Drop a sound file here or choose one (WAV; other formats through the browser's decoder).");
    const warn = h("div", { class: "t-dim", style: { color: "var(--warn)" } });
    const wave = pixelCanvas(400, 64, 1);
    const file = () => `${st.name}.dmc`;
    const out = codeOutput(withFiles(ctx, () => (st.enc ? [[file(), st.enc.bytes]] : [])), () => !st.enc ? syntax(ctx.target).comment("Choose a sound first.") + "\n" : dpcmSource(ctx.target, { label: st.name, file: file(), rateIndex: st.rateIndex, loop: st.loop, level: st.level, L: st.enc ? st.enc.L : 0, standard: st.standard, player: st.player }));
    const slice = () => {
      const a = Math.floor(st.start * st.rate), n = st.length ? Math.floor(st.length * st.rate) : st.src.length;
      return st.src.subarray(Math.min(a, st.src.length), Math.min(st.src.length, a + n));
    };
    const encode = () => {
      if (!st.src) { out.refresh(); return; }
      st.enc = dpcmEncode(slice(), st.rate, { rateIndex: st.rateIndex, standard: st.standard, level: st.level, gain: st.gain });
      const e = st.enc;
      info.textContent = `${e.bytes.length} bytes ($4013 = ${e.L}), ${(e.bytes.length * 8 / e.rate).toFixed(3)} s at ${Math.round(e.rate)} Hz`;
      warn.textContent = e.truncated ? "Longer than the DMC can play in one go (4081 bytes): cut. Lower the rate or trim it." : "";
      const dec = dpcmDecode(e.bytes, e.level);
      const img = new ImageData(400, 64);
      for (let x = 0; x < 400; x++) {
        const a = Math.floor(x * dec.length / 400), b = Math.max(a + 1, Math.floor((x + 1) * dec.length / 400));
        let lo = 1, hi = -1;
        for (let i = a; i < b && i < dec.length; i++) { lo = Math.min(lo, dec[i]); hi = Math.max(hi, dec[i]); }
        for (let y = Math.floor((1 - hi) * 31.5); y <= Math.ceil((1 - lo) * 31.5); y++) if (y >= 0 && y < 64) img.data.set([125, 255, 79, 255], (y * 400 + x) * 4);
      }
      wave.put(img);
      out.refresh();
    };
    const load = async (f) => {
      try {
        const bytes = await readBytes(f);
        let r;
        try { r = parseWav(bytes); } catch (e) { r = await decodeFile(f); }
        st.src = r.samples; st.rate = r.rate; st.name = labelFrom(f.name); name.value = st.name;
        encode();
      } catch (e) { ctx.toast(`Cannot read ${f.name}: ${e.message}`); }
    };
    const name = text(st.name, (v) => { st.name = labelFrom(v || "sample"); out.refresh(); });
    const rates = () => DMC_PERIODS[st.standard].map((p, i) => [i, `${i}: ${Math.round((st.standard === "pal" ? PAL_CPU : NTSC_CPU) / p)} Hz`]);
    const rateSel = select(rates(), st.rateIndex, (v) => { st.rateIndex = Number(v); encode(); });
    const left = h("div", {},
      row(fileButton("Choose a sound…", "audio/*,.wav", load)),
      info, warn,
      field("Label / file", name),
      field("System", select([["ntsc", "NTSC"], ["pal", "PAL"]], st.standard, (v) => { st.standard = v; rateSel.replaceChildren(...rates().map(([i, l]) => h("option", { value: String(i) }, l))); rateSel.value = String(st.rateIndex); encode(); })),
      field("Rate ($4010)", rateSel),
      field("Gain", slider(st.gain, { min: 0.25, max: 4, step: 0.05, format: (v) => `${v.toFixed(2)}x`, oninput: (v) => { st.gain = v; encode(); } })),
      field("Start level ($4011)", number(st.level, { min: 0, max: 127, oninput: (v) => { st.level = Math.max(0, Math.min(127, v | 0)); encode(); } })),
      field("Start (s)", number(st.start, { min: 0, step: 0.01, oninput: (v) => { st.start = Math.max(0, v); encode(); } })),
      field("Length (s, 0: all)", number(st.length, { min: 0, step: 0.01, oninput: (v) => { st.length = Math.max(0, v); encode(); } })),
      field("Loop", checkbox(st.loop, (v) => { st.loop = v; out.refresh(); }, "$4010 bit 6")),
      field("Routine", checkbox(st.player, (v) => { st.player = v; out.refresh(); }, "include play_…")),
      row(
        button("▶ Original", () => st.src && play(slice(), st.rate)),
        button("▶ DPCM", () => st.enc && play(resample(dpcmDecode(st.enc.bytes, st.enc.level), st.enc.rate, 44100), 44100, { loop: st.loop }), true),
        button("■ Stop", () => stop()),
        button("Download .dmc", () => st.enc && download(file(), st.enc.bytes)),
      ),
    );
    root.append(dropTarget(split(left, h("div", {}, h("div", { class: "t-dim" }, "The decoded DPCM, as the DMC's 7-bit counter moves"), wave,
      h("div", { class: "t-dim" }, "Put the data in the $C000-$FFFF part of the PRG: .align 64 lines it up for $4012, and .assert stops it landing lower. Insert also adds the .dmc file to the project."), out)), load));
    return () => stop();
  },
});

// ================================================================== 8. iNES header

register({
  id: "nes-ines",
  name: "iNES header builder",
  group: "NES cartridge",
  description: "Mapper, PRG/CHR sizes, mirroring and battery as .cartridge directives, with an optional bank skeleton and startup code",
  targets: ["nes"],
  open(ctx, root) {
    const st = { mapper: 0, prg: 2, chr: 1, mirroring: 1, battery: false, skeleton: true, chrFile: "" };
    const out = codeOutput(ctx, () => inesSource(ctx.target, st));
    const layout = h("div");
    const prgSel = select([], st.prg, (v) => { st.prg = Number(v); refresh(); });
    const chrSel = select([], st.chr, (v) => { st.chr = Number(v); refresh(); });
    const mirSel = select([[0, "horizontal (vertical arrangement)"], [1, "vertical (horizontal arrangement)"], [2, "four-screen"]], st.mirroring, (v) => { st.mirroring = Number(v); refresh(); });
    const chrFileSel = select([], "", (v) => { st.chrFile = v; out.refresh(); });
    const refresh = () => {
      const m = mapperById(st.mapper);
      if (!m.prg.includes(st.prg)) st.prg = m.prg[Math.min(1, m.prg.length - 1)];
      if (!m.chr.includes(st.chr)) st.chr = m.chr[0];
      prgSel.replaceChildren(...m.prg.map((n) => h("option", { value: String(n) }, `${n * 16} KiB (${n} x 16)`)));
      prgSel.value = String(st.prg);
      chrSel.replaceChildren(...m.chr.map((n) => h("option", { value: String(n) }, n ? `${n * 8} KiB ROM (${n} x 8)` : "8 KiB RAM")));
      chrSel.value = String(st.chr);
      const chrs = filesOf(ctx).filter((f) => /\.chr$/i.test(f));
      chrFileSel.replaceChildren(...[["", "none (pad with zeros)"], ...chrs.map((f) => [f, f])].map(([v, l]) => h("option", { value: v }, l)));
      chrFileSel.value = chrs.includes(st.chrFile) ? st.chrFile : "";
      st.chrFile = chrFileSel.value;
      chrFileSel.disabled = !st.chr;
      mirSel.disabled = m.mirroring === "single";
      const size = 16 + st.prg * 16384 + st.chr * 8192;
      layout.replaceChildren(
        ...m.layout.map((l) => h("div", {}, "• " + l)),
        h("div", { class: "t-dim" }, `ROM file: ${size} bytes. Header byte 6 = ${hex(((m.id & 15) << 4) | (st.mirroring === 1 ? 1 : st.mirroring === 2 ? 8 : 0) | (st.battery ? 2 : 0))}, byte 7 = ${hex(m.id & 0xF0)}.`),
        m.mirroring !== "header" ? h("div", { class: "t-dim" }, m.mirroring === "single" ? "AxROM picks a single-screen nametable itself: the header's mirroring is ignored." : "The mapper sets the mirroring; the header's is a default for emulators (four-screen needs extra VRAM on the board).") : null,
      );
      out.refresh();
    };
    const left = h("div", {},
      field("Mapper", select(MAPPERS.map((m) => [m.id, `${m.id}: ${m.name}`]), st.mapper, (v) => { st.mapper = Number(v); refresh(); })),
      field("PRG ROM", prgSel),
      field("CHR", chrSel),
      field("Mirroring", mirSel),
      field("Battery", checkbox(st.battery, (v) => { st.battery = v; refresh(); }, "battery-backed PRG RAM at $6000-$7FFF")),
      field("Skeleton", checkbox(st.skeleton, (v) => { st.skeleton = v; out.refresh(); }, "banks, startup code and vectors")),
      field("CHR bank 0 from", chrFileSel),
      section("Bank layout", layout),
    );
    root.append(split(left, out));
    refresh();
  },
});
