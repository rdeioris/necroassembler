// Super Nintendo tools: backgrounds by BG mode, mode 7, the CGRAM, HDMA, the mode 7 floor,
// BRR samples, the DSP and an SPC700 music driver. The logic is in snes/gfx.js and
// snes/sound.js (pure, tested under node); this module builds the windows.
import { register, syntax, labelFrom } from "./core.js";
import {
  h, field, row, section, button, select, number, slider, checkbox, text, fileButton, dropTarget, pixelCanvas,
  codeOutput, split, swatches, cssColor, download, readBytes,
} from "./ui.js";
import { loadImage, scaleImage, medianCut } from "./image.js";
import { TILE_FORMATS } from "./tiles.js";
import { TileEditor } from "./editor.js";
import { Tracker, emptySong } from "./tracker.js";
import { play, stop, decodeFile, parseWav, resample, normalize, noteName, noteFreq } from "./audio.js";
import {
  BGR, snap, MODE_DEPTHS, layerInfo, placeCells, convertImage, paletteWords, tileBytes, mapBytes, bgLoadSnippet,
  vramOverlap, convertMode7, mode7Vram, mode7Pixels, mode7LoadSnippet, hdmaChannels, hdmaSetupSnippet,
  interpolateStops, HDMA_REGISTERS, mode7Perspective, renderMode7, mode7PerspectiveSource, cgramDmaSnippet,
} from "./snes/gfx.js";
import {
  brrEncode, brrDecode, brrError, brrPlay, pitchFor, freqAt1000, envelopeCurve, RATES, adsr1, adsr2, gainValue, Dsp,
  BUILTIN_WAVES, FIR_PRESETS, defaultVoice, defaultGlobals, dspInitPairs, dspInitSource, renderSong, driverSource,
} from "./snes/sound.js";

const TARGETS = ["snes", "65816"];
const hex = (n, d = 4) => "$" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");
const dim = (t) => h("div", { class: "t-dim" }, t);

// ------------------------------------------------------------------- source generators

/**
 * A background's source: tiles, map and colours (as .incbin of project files, or inline), and
 * the DMA routine that loads them. Returns { text, files: { name: bytes } }.
 * palette: all the colours the layer's map can pick (8 sub-palettes, or 256 for 8bpp).
 */
export function bgSource(target, { label, format, tiles, cells, mapW, mapH, palette, mode, layer, tileVram, mapVram, inline = false }) {
  const s = syntax(target);
  const info = layerInfo(mode, layer);
  const colors = info.colors;
  let lo = 0, hi = 0;
  if (info.bpp !== 8) {
    lo = Math.min(...cells.map((c) => c.pal || 0)); hi = Math.max(...cells.map((c) => c.pal || 0));
  }
  const pal = info.bpp === 8 ? palette.slice(0, 256) : palette.slice(lo * colors, (hi + 1) * colors);
  const cgram = info.bpp === 8 ? 0 : info.cgramBase + lo * colors;
  const tb = tileBytes(tiles, format), mb = mapBytes(cells, mapW, mapH);
  const files = inline ? {} : { [`${label}.chr`]: tb, [`${label}.map`]: mb };
  const L = [s.comment(`${label}: ${tiles.length} tiles of ${TILE_FORMATS[format].name} (${tb.length} bytes), a ${mapW}x${mapH} map, colours at CGRAM ${cgram}-${cgram + pal.length - 1}`)];
  L.push(s.comment("each block must sit inside one ROM bank (LoROM: $8000-$FFFF of a bank): DMA does not cross banks"));
  L.push(inline ? s.bytes(`${label}_tiles`, Array.from(tb)) : s.incbin(`${label}_tiles`, `${label}.chr`), `${label}_tiles_end:`);
  L.push(inline ? s.bytes(`${label}_map`, Array.from(mb)) : s.incbin(`${label}_map`, `${label}.map`), `${label}_map_end:`);
  L.push(s.words(`${label}_pal`, paletteWords(pal), { title: "BGR555: 0BBBBBGGGGGRRRRR" }), `${label}_pal_end:`);
  L.push("", bgLoadSnippet({ label, mode, layer, tileVram, mapVram, mapSize: `${mapW}x${mapH}`, cgram, colors: pal.length }));
  return { text: L.join("\n") + "\n", files };
}

/** Mode 7 source: colours, map and tiles (interleaved or apart, as project files), and the loader. */
export function mode7Source(target, { label, map, tiles, palette, interleaved }) {
  const s = syntax(target);
  const files = interleaved ? { [`${label}.vram`]: mode7Vram(map, tiles) } : { [`${label}.map`]: map, [`${label}.pix`]: mode7Pixels(tiles) };
  const L = [s.comment(`${label}: mode 7, ${tiles.length} tiles, a 128x128 map${interleaved ? ", interleaved as the VRAM has them (32 KiB: a whole LoROM bank)" : ""}`),
    s.words(`${label}_pal`, paletteWords(palette), { title: "BGR555" }), `${label}_pal_end:`,
    s.comment("each block must sit inside one ROM bank (LoROM: $8000-$FFFF of a bank, e.g. after .org $018000): DMA does not cross banks")];
  if (interleaved) L.push(s.incbin(`${label}_vram`, `${label}.vram`), `${label}_vram_end:`);
  else L.push(s.incbin(`${label}_map`, `${label}.map`), `${label}_map_end:`, s.incbin(`${label}_tiles`, `${label}.pix`), `${label}_tiles_end:`);
  L.push("", mode7LoadSnippet({ label, interleaved }));
  return { text: L.join("\n") + "\n", files };
}

/** CGRAM entries as a .dw table and the routine that copies them. */
export function cgramSource(target, words, from, count, label = "palette", withDma = true) {
  const s = syntax(target);
  const L = [s.words(label, words.slice(from, from + count), { title: `CGRAM ${from}-${from + count - 1}, BGR555 (0BBBBBGGGGGRRRRR)`, perLine: 8 })];
  if (withDma) L.push("", cgramDmaSnippet(label, from, count));
  return L.join("\n") + "\n";
}

/** An HDMA effect: the tables for a register's per-line values, and the channels' setup. */
export function hdmaSource(target, { reg, values, channel = 1, label = "hdma", cgIndex = 0 }) {
  const s = syntax(target);
  const r = HDMA_REGISTERS.find((x) => x.id === reg);
  const chans = hdmaChannels(reg, values, { cgIndex });
  const L = [];
  const setup = chans.map((c, i) => {
    const name = chans.length > 1 ? `${label}_${i}` : label;
    L.push(s.bytes(name, c.bytes, { title: `HDMA table for ${r.reg}, mode ${c.mode} (${c.lines[0].length} bytes a line): count, data… 0` }));
    return { channel: (channel + i) & 7, mode: c.mode, reg: c.reg, table: name };
  });
  L.push("", hdmaSetupSnippet(setup, label));
  return L.join("\n") + "\n";
}

/** A BRR sample as .db rows (the SPC700 reads the same .db), with its directory entry. */
export function brrSource(target, { label, bytes, loopOffset, rate, note }) {
  const s = syntax(target);
  return [
    s.comment(`${label}: BRR, ${bytes.length / 9} blocks (${bytes.length / 9 * 16} samples at ${rate} Hz), ${loopOffset >= 0 ? `loops from byte ${loopOffset}` : "no loop"}`),
    s.comment(`its note ${noteName(note)} plays at pitch ${hex(pitchFor(noteFreq(note), freqAt1000(note, rate)))}; DSP pitch = 4096 * f / ${Math.round(freqAt1000(note, rate))} Hz`),
    s.comment(`directory entry (in the DIR * $100 table, inside the .spc700 .logical block):`),
    s.comment(`        .dw ${label}, ${label}${loopOffset >= 0 ? ` + ${loopOffset}` : ""}`),
    s.bytes(label, Array.from(bytes), { perLine: 18 }),
  ].join("\n") + "\n";
}

// --------------------------------------------------------------------------- helpers

function imageData(rgba, w, h_) {
  const img = new ImageData(w, h_);
  img.data.set(rgba);
  return img;
}

/** Opens the browser's colour picker; cb gets the colour snapped to 15 bits. */
function pickColor(rgb, cb) {
  const el = h("input", { type: "color", value: cssColor(rgb), style: { position: "fixed", left: "-100px" } });
  el.addEventListener("input", () => { const v = el.value; cb(snap([1, 3, 5].map((i) => parseInt(v.slice(i, i + 2), 16)))); });
  el.addEventListener("change", () => el.remove());
  document.body.append(el);
  el.click();
}

function setOptions(sel, options, value) {
  sel.replaceChildren(...options.map((o) => { const [v, l] = Array.isArray(o) ? o : [o, o]; return h("option", { value: String(v) }, l); }));
  sel.value = String(value);
}

/** Samples saved by the BRR tool (brr_samples.json in the project), after the built-in waves. */
const SAMPLES_JSON = "brr_samples.json";
function projectSamples(ctx) {
  const out = BUILTIN_WAVES.map((w) => ({ ...w, label: `wave_${w.name}` }));
  let list = [];
  try { list = JSON.parse(ctx.files.get(SAMPLES_JSON) || "[]"); } catch (e) { list = []; }
  for (const m of list) {
    const bytes = ctx.files.get(m.file);
    if (!(bytes instanceof Uint8Array)) continue;
    out.push({ name: m.name, label: labelFrom(m.name), bytes, loopOffset: m.loop, freq1000: freqAt1000(m.note, m.rate), file: m.file, rate: m.rate, note: m.note });
  }
  return out;
}

const warnBox = () => h("div", { class: "t-dim", style: { color: "var(--warn)" } });

// ======================================================================= backgrounds

const bgState = {
  mode: 1, layer: 0, palettes: 8, firstPalette: 0, dither: "none", flips: true, blank: true, prio: false, tileBase: 0,
  mapSize: "auto", tileVram: 0x0000, mapVram: 0x7C00, label: "bg", inline: false, img: null, conv: null,
  tiles: null, cells: null, palette: null, mapW: 32, mapH: 32,
};

register({
  id: "snes-bg",
  name: "Background tiles and map",
  group: "SNES graphics",
  description: "Image to 2/4/8bpp tiles by BG mode, with sub-palettes per tile, flips, a 32x32-64x64 map and the DMA code; edit tiles and map",
  targets: TARGETS,
  open(ctx, root) {
    const st = bgState;
    const info = () => layerInfo(st.mode, st.layer);
    const edHost = h("div");
    const warn = warnBox();
    const infoLine = dim("");
    let ed = null;

    const blankPalette = () => {
      const n = info().colors, p = [];
      for (let i = 0; i < (info().bpp === 8 ? 256 : 8 * n); i++) p.push(i % n === 0 ? [0, 0, 0] : snap([(i * 53) & 255, (i * 97) & 255, (i * 31) & 255]));
      return p;
    };
    const mapDims = () => {
      if (st.mapSize !== "auto") return st.mapSize.split("x").map(Number);
      const wT = st.conv ? st.conv.wT : 32, hT = st.conv ? st.conv.hT : 32;
      return [wT > 32 ? 64 : 32, hT > 32 ? 64 : 32];
    };
    const convert = () => {
      const i = info();
      if (st.img) {
        st.conv = convertImage(st.img, { bpp: i.bpp, palettes: st.palettes, firstPalette: st.firstPalette, dither: st.dither, flips: st.flips, blank: st.blank, tileBase: 0, prio: st.prio });
        st.tiles = st.conv.tiles;
        const pal = blankPalette();
        const off = i.bpp === 8 ? 0 : st.firstPalette * i.colors;
        st.conv.palette.forEach((c, k) => { pal[off + k] = c; });
        st.palette = pal;
      } else {
        st.conv = null;
        if (!st.tiles || !st.palette || st.palette.length !== (i.bpp === 8 ? 256 : 8 * i.colors)) { st.tiles = [new Uint8Array(64)]; st.palette = blankPalette(); }
      }
      placeMap();
    };
    const placeMap = () => {
      const [w, hh] = mapDims();
      st.mapW = w; st.mapH = hh;
      if (st.conv) st.cells = placeCells(st.conv.cells, st.conv.wT, st.conv.hT, w, hh, { tile: 0, h: false, v: false, pal: st.firstPalette, prio: st.prio });
      else {
        const old = st.cells || [], ow = st.oldW || 0;
        st.cells = [];
        for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) st.cells.push(x < ow && old[y * ow + x] ? old[y * ow + x] : { tile: 0, h: false, v: false, pal: 0, prio: st.prio });
      }
      st.oldW = w;
      makeEditor();
    };
    const makeEditor = () => {
      const i = info();
      edHost.replaceChildren();
      ed = new TileEditor(edHost, {
        tiles: st.tiles, colors: i.colors, palette: st.palette, palettes: i.palettes,
        map: { w: st.mapW, h: st.mapH, cells: st.cells }, flips: true, maxTiles: 1024,
        onchange: () => update(),
        oncolor: (k) => pickColor(st.palette[k], (c) => { st.palette[k] = c; ed.redraw(); update(); }),
      });
      st.tiles = ed.tiles;
      update();
    };
    const result = () => bgSource(ctx.target, { label: st.label, format: info().format, tiles: st.tiles, cells: st.cells, mapW: st.mapW, mapH: st.mapH, palette: st.palette, mode: st.mode, layer: st.layer, tileVram: st.tileVram, mapVram: st.mapVram, inline: st.inline });
    const out = codeOutput(ctx, () => (st.cells && st.tiles ? result().text : ""));
    const update = () => {
      const i = info();
      const tb = st.tiles.length * TILE_FORMATS[i.format].bytes;
      infoLine.textContent = `BG${st.layer + 1} of mode ${st.mode}: ${i.bpp}bpp, ${i.palettes > 1 ? `8 palettes of ${i.colors} (CGRAM ${i.cgramBase}-${i.cgramBase + 8 * i.colors - 1})` : "256 colours"}; ${st.tiles.length} tiles = ${tb} bytes (${tb / 2} words), map ${st.mapW}x${st.mapH} = ${st.mapW * st.mapH * 2} bytes`;
      const w = [...(st.conv ? st.conv.warnings : [])];
      if (st.conv && (st.conv.wT > st.mapW || st.conv.hT > st.mapH)) w.push(`the picture (${st.conv.wT}x${st.conv.hT} tiles) is cropped to the map`);
      if (st.tileVram & 0xFFF) w.push("the tiles' VRAM address must be a multiple of $1000 words (BGnmNBA)");
      if (st.mapVram & 0x3FF) w.push("the map's VRAM address must be a multiple of $400 words (BGnSC)");
      if (vramOverlap(st.tileVram, tb / 2, st.mapVram, st.mapW * st.mapH)) w.push("tiles and map overlap in the VRAM");
      if (st.tileVram + tb / 2 > 0x8000 || st.mapVram + st.mapW * st.mapH > 0x8000) w.push("past the end of the VRAM (32K words)");
      if (tb > 32768) w.push(`the tiles take ${tb} bytes, more than a 32 KiB LoROM bank: a DMA cannot cross banks, so split them in two`);
      warn.textContent = w.join(". ");
      out.refresh();
    };

    const layerSel = select([], 0, (v) => { st.layer = Number(v); convert(); });
    const syncLayers = () => { setOptions(layerSel, MODE_DEPTHS[st.mode].map((b, i) => [i, `BG${i + 1} (${b}bpp)`]), Math.min(st.layer, MODE_DEPTHS[st.mode].length - 1)); st.layer = Number(layerSel.value); };
    syncLayers();
    const load = async (f) => {
      try { st.img = await loadImage(f); } catch (e) { ctx.toast(`Cannot read ${f.name}`); return; }
      st.label = labelFrom(f.name); labelIn.value = st.label;
      convert();
      ctx.toast(`${f.name}: ${st.img.width}x${st.img.height}`);
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "bg"); out.refresh(); });
    const reconv = (k) => (v) => { st[k] = v; convert(); };
    const left = h("div", {},
      row(fileButton("Choose an image…", "image/*", load), button("Blank", () => { st.img = null; st.conv = null; st.tiles = null; convert(); })),
      dim("Drop an image here. Colour 0 of each palette is transparent; colours are snapped to 15 bits."),
      section("Layer",
        field("BG mode", select([0, 1, 2, 3, 4, 5, 6].map((m) => [m, `mode ${m}: ${MODE_DEPTHS[m].map((b) => b + "bpp").join(", ")}`]), st.mode, (v) => { st.mode = Number(v); syncLayers(); convert(); })),
        field("Layer", layerSel), infoLine),
      section("Conversion",
        field("Palettes to use", number(st.palettes, { min: 1, max: 8, oninput: reconv("palettes") })),
        field("First palette", number(st.firstPalette, { min: 0, max: 7, oninput: reconv("firstPalette") })),
        field("Dither", select(["none", "ordered", "floyd"], st.dither, reconv("dither"))),
        row(checkbox(st.flips, reconv("flips"), "dedupe flipped tiles"), checkbox(st.blank, reconv("blank"), "tile 0 blank"), checkbox(st.prio, reconv("prio"), "priority bit"))),
      section("VRAM and output",
        field("Map size", select(["auto", "32x32", "64x32", "32x64", "64x64"], st.mapSize, (v) => { st.mapSize = v; placeMap(); })),
        field("Tiles at (word)", text(hex(st.tileVram), (v) => { st.tileVram = parseInt(v.replace("$", ""), 16) || 0; update(); })),
        field("Map at (word)", text(hex(st.mapVram), (v) => { st.mapVram = parseInt(v.replace("$", ""), 16) || 0; update(); })),
        field("Label", labelIn),
        row(checkbox(st.inline, (v) => { st.inline = v; out.refresh(); }, "data inline (.db) instead of project files")),
        row(button("Insert (and add the files)", () => {
          const r = result();
          for (const [n, b] of Object.entries(r.files)) ctx.addFile(n, b);
          ctx.insert(r.text); ctx.toast(`Inserted${Object.keys(r.files).length ? `; ${Object.keys(r.files).join(", ")} added` : ""}`);
        }, true), button("Download tiles", () => download(`${st.label}.chr`, tileBytes(st.tiles, info().format))), button("Download map", () => download(`${st.label}.map`, mapBytes(st.cells, st.mapW, st.mapH))))),
      warn,
    );
    root.append(dropTarget(split(left, h("div", {}, edHost, out)), load));
    convert();
  },
});

// =========================================================================== mode 7

const m7State = { img: null, conv: null, dither: "none", reduce: true, interleaved: false, label: "m7" };

register({
  id: "snes-mode7",
  name: "Mode 7 image",
  group: "SNES graphics",
  description: "Image (up to 1024x1024) to the 128x128 mode 7 map and 256 8bpp tiles, with the interleaved VRAM layout",
  targets: TARGETS,
  open(ctx, root) {
    const st = m7State;
    const view = pixelCanvas(1024, 1024, 0.5);
    const set = pixelCanvas(128, 128, 2);
    const infoLine = dim("Drop an image. Mode 7 has 256 tiles of 8x8, 8 bits a pixel (one 256-colour palette), and no flips.");
    const warn = warnBox();
    const result = () => mode7Source(ctx.target, { label: st.label, map: st.conv.map, tiles: st.conv.tiles, palette: st.conv.palette, interleaved: st.interleaved });
    const out = codeOutput(ctx, () => (st.conv ? result().text : syntax(ctx.target).comment("load an image first")));
    const draw = () => {
      if (!st.conv) return;
      const { map, tiles, palette } = st.conv;
      const big = new Uint8ClampedArray(1024 * 1024 * 4);
      for (let ty = 0; ty < 128; ty++) for (let tx = 0; tx < 128; tx++) {
        const t = tiles[map[ty * 128 + tx]] || tiles[0];
        for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) {
          const c = palette[t[y * 8 + x]], o = ((ty * 8 + y) * 1024 + tx * 8 + x) * 4;
          big[o] = c[0]; big[o + 1] = c[1]; big[o + 2] = c[2]; big[o + 3] = 255;
        }
      }
      view.put(imageData(big, 1024, 1024));
      const ts = new Uint8ClampedArray(128 * 128 * 4);
      tiles.forEach((t, i) => {
        for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) {
          const c = palette[t[y * 8 + x]], o = (((i >> 4) * 8 + y) * 128 + (i & 15) * 8 + x) * 4;
          ts[o] = c[0]; ts[o + 1] = c[1]; ts[o + 2] = c[2]; ts[o + 3] = 255;
        }
      });
      set.put(imageData(ts, 128, 128));
    };
    const convert = () => {
      if (!st.img) return;
      st.conv = convertMode7(st.img, { dither: st.dither, reduce: st.reduce });
      infoLine.textContent = `${st.img.width}x${st.img.height}: ${st.conv.tiles.length} tiles (${st.conv.tiles.length * 64} bytes of pixels), map 16384 bytes`;
      warn.textContent = [...st.conv.warnings, st.img.width > 1024 || st.img.height > 1024 ? "cropped to 1024x1024" : ""].filter(Boolean).join(". ");
      draw(); out.refresh();
    };
    const load = async (f) => {
      try { st.img = await loadImage(f); } catch (e) { ctx.toast(`Cannot read ${f.name}`); return; }
      st.label = labelFrom(f.name); labelIn.value = st.label;
      convert();
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "m7"); out.refresh(); });
    const left = h("div", {},
      row(fileButton("Choose an image…", "image/*", load)), infoLine,
      field("Dither", select(["none", "ordered", "floyd"], st.dither, (v) => { st.dither = v; convert(); })),
      row(checkbox(st.reduce, (v) => { st.reduce = v; convert(); }, "over 256 tiles: replace the least used (lossy)")),
      field("VRAM data", select([["0", "map and tiles apart (two DMAs)"], ["1", "interleaved 32 KiB (one DMA)"]], st.interleaved ? "1" : "0", (v) => { st.interleaved = v === "1"; out.refresh(); })),
      dim("VRAM word w = map byte w (low) | pixel byte w (high): the map is 128x128 tile numbers, tile t's pixels are bytes t*64 .. t*64+63."),
      field("Label", labelIn),
      row(button("Insert (and add the files)", () => {
        if (!st.conv) return;
        const r = result();
        for (const [n, b] of Object.entries(r.files)) ctx.addFile(n, b);
        ctx.insert(r.text); ctx.toast(`Inserted; ${Object.keys(r.files).join(", ")} added`);
      }, true)),
      warn, dim("Tiles"), set);
    root.append(dropTarget(split(left, h("div", {}, h("div", { class: "t-scroll" }, view), out)), load));
    if (st.conv) { draw(); out.refresh(); }
  },
});

// ============================================================================ CGRAM

const cgState = { words: Array.from({ length: 256 }, (_, i) => BGR.encode([(i & 15) * 17, ((i >> 4) & 15) * 17, 128])), sel: 0, group: 16, from: 0, count: 16, label: "palette", gradTo: 15 };

register({
  id: "snes-cgram",
  name: "CGRAM palette",
  group: "SNES graphics",
  description: "The 256 BGR555 colours: edit, sub-palettes, gradients, import from an image or a CGRAM dump, export",
  targets: TARGETS,
  open(ctx, root) {
    const st = cgState;
    const rgb = (i) => BGR.decode(st.words[i]);
    const sw = swatches(st.words.map((w) => BGR.decode(w)), { selected: st.sel, size: 20, columns: 16, onpick: (i, e) => {
      if (e.shiftKey) { st.gradTo = i; gradIn.value = String(i); } else st.sel = i;
      refresh();
    } });
    const sl = ["R", "G", "B"].map((c, k) => slider(0, { min: 0, max: 31, oninput: (v) => { const w = st.words[st.sel]; st.words[st.sel] = (w & ~(31 << (5 * k))) | (v << (5 * k)); refresh(false); } }));
    const wordIn = text("", (v) => { const n = parseInt(v.replace("$", ""), 16); if (!isNaN(n)) { st.words[st.sel] = n & 0x7FFF; refresh(false); } });
    const selInfo = dim("");
    const out = codeOutput(ctx, () => cgramSource(ctx.target, st.words, st.from, Math.min(st.count, 256 - st.from), st.label));
    const refresh = (sliders = true) => {
      const cols = st.words.map((w) => BGR.decode(w));
      sw.update(cols, st.sel);
      [...sw.children].forEach((el, i) => { el.style.outline = i >= st.from && i < st.from + st.count && i !== st.sel ? "1px dashed var(--line)" : ""; });
      const w = st.words[st.sel];
      if (sliders) { sl.forEach((s, k) => s.set((w >> (5 * k)) & 31)); wordIn.value = hex(w); }
      const g = st.group;
      selInfo.textContent = `colour ${st.sel} = ${hex(w)}: palette ${Math.floor(st.sel / g)} entry ${st.sel % g} in ${g}-colour palettes${g === 4 ? ` (mode 0: BG${Math.floor(st.sel / 32) + 1} palette ${Math.floor(st.sel / 4) % 8})` : ""}${st.sel >= 128 && g === 16 ? ` (sprite palette ${Math.floor(st.sel / 16) - 8})` : ""}`;
      out.refresh();
    };
    const gradIn = number(st.gradTo, { min: 0, max: 255, oninput: (v) => { st.gradTo = v; } });
    const importImage = async (f) => {
      let img;
      try { img = await loadImage(f); } catch (e) { ctx.toast(`Cannot read ${f.name}`); return; }
      const pal = medianCut(img, st.count).map(snap);
      pal.forEach((c, i) => { if (st.from + i < 256) st.words[st.from + i] = BGR.encode(c); });
      ctx.toast(`${pal.length} colours from ${f.name} into ${st.from}-${st.from + pal.length - 1}`);
      refresh();
    };
    const importBin = async (f) => {
      const b = await readBytes(f);
      const n = Math.min(256 - st.from, b.length >> 1);
      for (let i = 0; i < n; i++) st.words[st.from + i] = (b[i * 2] | (b[i * 2 + 1] << 8)) & 0x7FFF;
      ctx.toast(`${n} colours from ${f.name}`);
      refresh();
    };
    let countIn;
    const left = h("div", {},
      section("Colour", selInfo,
        field("Red (0-31)", sl[0]), field("Green", sl[1]), field("Blue", sl[2]),
        field("Word", wordIn, button("Pick…", () => pickColor(rgb(st.sel), (c) => { st.words[st.sel] = BGR.encode(c); refresh(); }))),
        row(button("Gradient to", () => {
          const a = st.sel, b = st.gradTo, ca = rgb(a), cb = rgb(b), n = Math.abs(b - a);
          for (let i = 0; i <= n; i++) { const t = n ? i / n : 0; st.words[Math.min(a, b) + i] = BGR.encode((a < b ? ca : cb).map((v, k) => Math.round(v + ((a < b ? cb : ca)[k] - v) * t))); }
          refresh();
        }), gradIn, button("Copy to range start", () => { st.words[st.from] = st.words[st.sel]; refresh(); })),
        dim("Click picks a colour, shift-click picks the gradient's other end.")),
      section("Range (import / export)",
        field("Sub-palettes of", select([[4, "4 colours (2bpp)"], [16, "16 colours (4bpp)"], [256, "256 colours (8bpp)"]], st.group, (v) => { st.group = Number(v); st.count = Math.min(st.group, 256 - st.from); countIn.value = String(st.count); refresh(); })),
        field("From entry", number(st.from, { min: 0, max: 255, oninput: (v) => { st.from = Math.max(0, Math.min(255, v)); refresh(); } })),
        field("Count", h("span", {}, (countIn = number(st.count, { min: 1, max: 256, oninput: (v) => { st.count = Math.max(1, Math.min(256 - st.from, v)); refresh(); } })))),
        field("Label", text(st.label, (v) => { st.label = labelFrom(v || "palette"); out.refresh(); })),
        row(fileButton("Import image…", "image/*", importImage), fileButton("Import CGRAM dump…", ".bin,.pal,.cgr,*/*", importBin),
          button("Download range", () => { const b = new Uint8Array(st.count * 2); for (let i = 0; i < st.count; i++) { const w = st.words[st.from + i]; b[i * 2] = w & 255; b[i * 2 + 1] = w >> 8; } download(`${st.label}.cgr`, b); }))),
    );
    root.append(split(left, h("div", {}, sw, out)));
    refresh();
  },
});

// ============================================================================= HDMA

const hdState = {
  reg: "backdrop", channel: 1, label: "gradient", cgIndex: 0, shape: "stops",
  colorStops: [{ line: 0, value: [0, 16, 64] }, { line: 120, value: [96, 48, 160] }, { line: 223, value: [255, 160, 64] }],
  numStops: [{ line: 0, value: 0 }, { line: 223, value: 15 }],
  sine: { amp: 8, period: 32, phase: 0, offset: 0 }, drawn: new Array(224).fill(0), viewMin: -64, viewMax: 64,
};

/** The per-line values the HDMA designer's settings make. */
export function hdmaValues(st) {
  const r = HDMA_REGISTERS.find((x) => x.id === st.reg);
  if (r.kind === "color" || r.kind === "coldata") return interpolateStops(st.colorStops).map((c) => snap(c));
  if (st.shape === "sine") return Array.from({ length: 224 }, (_, y) => Math.round(st.sine.offset + st.sine.amp * Math.sin(2 * Math.PI * (y + st.sine.phase) / st.sine.period)));
  if (st.shape === "draw") return st.drawn.slice();
  return interpolateStops(st.numStops).map(Math.round);
}

register({
  id: "snes-hdma",
  name: "HDMA gradient / per-line register",
  group: "SNES graphics",
  description: "A colour gradient, wavy scroll or any PPU register over the 224 lines, as an HDMA table with the channel setup",
  targets: TARGETS,
  open(ctx, root) {
    const st = hdState;
    const reg = () => HDMA_REGISTERS.find((x) => x.id === st.reg);
    const isColor = () => ["color", "coldata"].includes(reg().kind);
    const prev = pixelCanvas(256, 224, 2);
    const info = dim("");
    const out = codeOutput(ctx, () => hdmaSource(ctx.target, { reg: st.reg, values: hdmaValues(st), channel: st.channel, label: st.label, cgIndex: st.cgIndex }));
    const stopsBox = h("div");
    const shapeBox = h("div");
    const draw = () => {
      const vals = hdmaValues(st), img = new Uint8ClampedArray(256 * 224 * 4);
      const r = reg();
      for (let y = 0; y < 224; y++) for (let x = 0; x < 256; x++) {
        const o = (y * 256 + x) * 4;
        let c;
        if (isColor()) c = vals[y];
        else if (r.id.includes("HOFS")) c = (((x + vals[y]) >> 4) + (y >> 4)) & 1 ? [200, 200, 200] : [60, 60, 90];
        else if (r.id.includes("VOFS")) c = ((x >> 4) + ((y + vals[y]) >> 4)) & 1 ? [200, 200, 200] : [60, 60, 90];
        else if (r.id === "INIDISP") { const v = Math.max(0, Math.min(15, vals[y])) * 17; c = (((x >> 4) + (y >> 4)) & 1) ? [v, v, v] : [v >> 1, v >> 1, v >> 1]; } else c = [20, 20, 28];
        img[o] = c[0]; img[o + 1] = c[1]; img[o + 2] = c[2]; img[o + 3] = 255;
      }
      if (!isColor()) {
        // the curve over the view range
        for (let y = 0; y < 224; y++) {
          const x = Math.round((vals[y] - st.viewMin) / (st.viewMax - st.viewMin) * 255);
          if (x >= 0 && x < 256) { const o = (y * 256 + x) * 4; img[o] = 125; img[o + 1] = 255; img[o + 2] = 79; }
        }
      }
      prev.put(imageData(img, 256, 224));
      const chans = hdmaChannels(st.reg, vals, { cgIndex: st.cgIndex });
      info.textContent = `${chans.length} channel${chans.length > 1 ? "s" : ""} (${chans.map((c) => `${c.bytes.length} bytes, mode ${c.mode}`).join("; ")}): channel ${st.channel}${chans.length > 1 ? `-${st.channel + chans.length - 1}` : ""}`;
      out.refresh();
    };
    let painting = false, lastY = -1;
    const paint = (e) => {
      if (isColor() || st.shape !== "draw") return;
      const [x, y] = prev.pixelAt(e);
      if (y < 0 || y > 223) return;
      const v = Math.round(st.viewMin + (x / 255) * (st.viewMax - st.viewMin));
      const from = lastY < 0 ? y : lastY;
      for (let k = Math.min(from, y); k <= Math.max(from, y); k++) st.drawn[k] = v;
      lastY = y;
      draw();
    };
    prev.addEventListener("mousedown", (e) => { painting = true; lastY = -1; paint(e); });
    prev.addEventListener("mousemove", (e) => { if (painting && e.buttons) paint(e); });
    prev.addEventListener("mouseup", () => { painting = false; });
    const buildStops = () => {
      if (isColor()) {
        stopsBox.replaceChildren(...st.colorStops.map((s, i) => row(
          h("span", { class: "t-dim" }, "line"), number(s.line, { min: 0, max: 223, oninput: (v) => { s.line = v; draw(); } }),
          h("span", { class: "t-swatch", style: { display: "inline-block", width: "28px", height: "18px", background: cssColor(snap(s.value)) }, onclick: () => pickColor(s.value, (c) => { s.value = c; buildStops(); draw(); }) }),
          button("✕", () => { if (st.colorStops.length > 1) { st.colorStops.splice(i, 1); buildStops(); draw(); } }))),
        button("Add a colour", () => { st.colorStops.push({ line: 223, value: [255, 255, 255] }); buildStops(); draw(); }));
        shapeBox.replaceChildren(reg().kind === "color" ? field("CGRAM entry", number(st.cgIndex, { min: 0, max: 255, oninput: (v) => { st.cgIndex = v & 255; draw(); } })) : dim("COLDATA shows through colour maths (CGWSEL/CGADDSUB): red and green go in one channel (mode 2), blue in the next."));
        return;
      }
      const r = reg();
      const shapeSel = select([["stops", "straight lines between points"], ["sine", "sine wave"], ["draw", "drawn with the mouse"]], st.shape, (v) => { st.shape = v; buildStops(); draw(); });
      const parts = [field("Shape", shapeSel), field("View range", number(st.viewMin, { oninput: (v) => { st.viewMin = v; draw(); } }), number(st.viewMax, { oninput: (v) => { st.viewMax = v; draw(); } })), dim(`${r.reg} takes ${r.min}..${r.max}`)];
      if (st.shape === "stops") {
        parts.push(...st.numStops.map((s, i) => row(h("span", { class: "t-dim" }, "line"), number(s.line, { min: 0, max: 223, oninput: (v) => { s.line = v; draw(); } }),
          h("span", { class: "t-dim" }, "value"), number(s.value, { min: r.min, max: r.max, oninput: (v) => { s.value = v; draw(); } }),
          button("✕", () => { if (st.numStops.length > 1) { st.numStops.splice(i, 1); buildStops(); draw(); } }))),
        button("Add a point", () => { st.numStops.push({ line: 223, value: 0 }); buildStops(); draw(); }));
      } else if (st.shape === "sine") {
        const sn = st.sine;
        parts.push(field("Amplitude", number(sn.amp, { oninput: (v) => { sn.amp = v; draw(); } })), field("Period (lines)", number(sn.period, { min: 2, oninput: (v) => { sn.period = Math.max(2, v); draw(); } })),
          field("Phase (lines)", number(sn.phase, { oninput: (v) => { sn.phase = v; draw(); } })), field("Offset", number(sn.offset, { oninput: (v) => { sn.offset = v; draw(); } })),
          dim("Change the phase every frame (rewrite the table, or point A1Tx further into a longer one) to make it move."));
      } else parts.push(dim("Draw on the preview: x is the value within the view range."), button("Clear", () => { st.drawn.fill(0); draw(); }));
      stopsBox.replaceChildren(...parts);
      shapeBox.replaceChildren();
    };
    const left = h("div", {},
      field("Register", select(HDMA_REGISTERS.map((r) => [r.id, r.name]), st.reg, (v) => { st.reg = v; buildStops(); draw(); })),
      field("Channel", number(st.channel, { min: 0, max: 7, oninput: (v) => { st.channel = v & 7; draw(); } })),
      field("Label", text(st.label, (v) => { st.label = labelFrom(v || "hdma"); out.refresh(); })),
      shapeBox, section("Values by line", stopsBox), info,
      dim("Table entries: a count 1-127 writes once and waits that many lines; $80+n writes on each of n lines; 0 ends. Line 0 of the table is written before the first visible line. Leave channel 0 free for general DMA."));
    root.append(split(left, h("div", {}, prev, out)));
    buildStops(); draw();
  },
});

// ============================================================ mode 7 perspective floor

const mpState = { horizon: 48, height: 48, fov: 90, angle: 0, camX: 512, camY: 512, bias: 256, wrap: "wrap", first: 1, label: "floor", tex: null, sky: [64, 96, 200] };

function checkerTexture(x, y) {
  const c = ((x >> 6) + (y >> 6)) & 1;
  const fine = ((x >> 3) + (y >> 3)) & 1;
  return c ? (fine ? [40, 150, 40] : [30, 120, 30]) : (fine ? [200, 200, 180] : [170, 170, 150]);
}

register({
  id: "snes-m7persp",
  name: "Mode 7 perspective floor",
  group: "SNES graphics",
  description: "Per-line M7A-M7D for a perspective floor (horizon, field of view, height, angle), previewed, as HDMA tables",
  targets: TARGETS,
  open(ctx, root) {
    const st = mpState;
    const prev = pixelCanvas(256, 224, 2);
    const warn = warnBox();
    const info = dim("");
    const params = () => mode7Perspective(st);
    const out = codeOutput(ctx, () => mode7PerspectiveSource(syntax(ctx.target), params(), { label: st.label, first: st.first, wrap: st.wrap }));
    const tex = (x, y) => {
      if (!st.tex) return checkerTexture(x, y);
      const o = (y * 1024 + x) * 4;
      return [st.tex.data[o], st.tex.data[o + 1], st.tex.data[o + 2]];
    };
    let pending = false;
    const draw = () => {
      if (pending) return;
      pending = true;
      requestAnimationFrame(() => {
        pending = false;
        const p = params();
        prev.put(imageData(renderMode7(p, tex, { sky: snap(st.sky), outside: st.wrap, visible: (r) => r > p.horizon }), 256, 224));
        warn.textContent = p.warnings.join(". ");
        info.textContent = `M7X ${p.m7x}, M7Y ${p.m7y}, M7HOFS ${p.hofs}, M7VOFS ${p.vofs}; bottom line: A ${hex(p.A[223] & 0xFFFF)}, D ${hex(p.D[223] & 0xFFFF)}`;
        out.refresh();
      });
    };
    const sl = (k, min, max, label, step = 1) => field(label, slider(st[k], { min, max, step, oninput: (v) => { st[k] = v; draw(); } }));
    const loadTex = async (f) => {
      try { st.tex = scaleImage(await loadImage(f), 1024, 1024); } catch (e) { ctx.toast(`Cannot read ${f.name}`); return; }
      draw();
    };
    const keys = (e) => {
      const r = st.angle * Math.PI / 180, sp = 8;
      if (e.key === "ArrowLeft") st.angle = (st.angle + 357) % 360;
      else if (e.key === "ArrowRight") st.angle = (st.angle + 3) % 360;
      else if (e.key === "ArrowUp") { st.camX = (st.camX + Math.round(sp * Math.sin(r)) + 1024) % 1024; st.camY = (st.camY - Math.round(sp * Math.cos(r)) + 1024) % 1024; } else if (e.key === "ArrowDown") { st.camX = (st.camX - Math.round(sp * Math.sin(r)) + 1024) % 1024; st.camY = (st.camY + Math.round(sp * Math.cos(r)) + 1024) % 1024; } else return;
      e.preventDefault(); draw();
    };
    prev.tabIndex = 0;
    prev.addEventListener("keydown", keys);
    const left = h("div", {},
      sl("horizon", 0, 200, "Horizon (row)"), sl("height", 1, 255, "Camera height"), sl("fov", 20, 150, "Field of view (°)"),
      sl("angle", 0, 359, "Angle (°)"), sl("camX", 0, 1023, "Camera x"), sl("camY", 0, 1023, "Camera y"),
      sl("bias", 32, 1000, "Bias (B/D range)"),
      field("Outside the plane", select([["wrap", "wrap around"], ["transparent", "transparent"], ["tile0", "tile 0"]], st.wrap, (v) => { st.wrap = v; draw(); })),
      field("First HDMA channel", number(st.first, { min: 0, max: 3, oninput: (v) => { st.first = Math.max(0, Math.min(3, v)); out.refresh(); } })),
      field("Label", text(st.label, (v) => { st.label = labelFrom(v || "floor"); out.refresh(); })),
      row(fileButton("Floor image…", "image/*", loadTex), button("Checkerboard", () => { st.tex = null; draw(); }),
        h("span", { class: "t-swatch", style: { display: "inline-block", width: "28px", height: "18px", background: cssColor(st.sky) }, title: "sky (backdrop)", onclick: (e) => pickColor(st.sky, (c) => { st.sky = c; e.target.style.background = cssColor(c); draw(); }) })),
      dim("Click the preview, then arrows: turn and move. Each line: A = λ cos, C = λ sin (λ = height / lines below the horizon); B and D carry the line's distance through the (y + VOFS - M7Y) term. Five channels: M7A-M7D in mode 2, TM in mode 0."),
      info, warn);
    root.append(split(left, h("div", {}, prev, out)));
    draw();
  },
});

// ============================================================================== BRR

const brrState = { src: null, srcRate: 0, name: "sample", rate: 16000, norm: true, loop: false, loopStart: 0, fitLoop: false, note: 60, playNote: 60, enc: null, pcm: null, label: "sample" };

/** The BRR tool's pipeline: source -> resampled (and loop-fitted) PCM -> BRR. */
export function brrPrepare(src, srcRate, { rate, norm, loop, loopStart, fitLoop }) {
  let pcm = resample(src, srcRate, rate);
  let ls = loop ? Math.round(loopStart * rate / srcRate) : -1;
  if (loop && fitLoop) {
    // resample so that the loop's length is a multiple of 16 samples (the loop must start on a block)
    const len = pcm.length - ls, want = Math.max(16, Math.round(len / 16) * 16);
    if (len > 0 && want !== len) { const k = want / len; pcm = resample(pcm, 1, k); ls = Math.round(ls * k); }
  }
  if (norm) pcm = normalize(pcm, 0.95);
  if (loop) {
    // the loop starts on a 16-sample block: pad the start so the loop point lands on one
    const pad = (16 - (ls % 16)) % 16;
    if (pad) { const p = new Float32Array(pcm.length + pad); p.set(pcm, pad); pcm = p; ls += pad; }
    // and the loop's end at the end of a block (padding with the loop's start keeps it seamless)
    const tail = (16 - (pcm.length % 16)) % 16;
    if (tail) { const p = new Float32Array(pcm.length + tail); p.set(pcm); for (let i = 0; i < tail; i++) p[pcm.length + i] = pcm[ls + i] ?? 0; pcm = p; }
  }
  const enc = brrEncode(pcm, { loopStart: loop ? ls : -1 });
  return { pcm, enc, loopSample: ls };
}

register({
  id: "snes-brr",
  name: "BRR sample encoder",
  group: "SNES sound",
  description: "WAV to BRR (best filter and range per block, loop point), played back as the DSP decodes it, with the error",
  targets: [...TARGETS, "spc700"],
  open(ctx, root) {
    const st = brrState;
    const wave = pixelCanvas(512, 120, 1);
    const info = dim("Load a sound file (WAV, or anything the browser decodes).");
    const out = codeOutput(ctx, () => (st.enc ? brrSource(ctx.target, { label: st.label, bytes: st.enc.enc.bytes, loopOffset: st.enc.enc.loopOffset, rate: st.rate, note: st.note }) : syntax(ctx.target).comment("load a sample first")));
    const encode = () => {
      if (!st.src) return;
      st.enc = brrPrepare(st.src, st.srcRate, st);
      const dec = brrDecode(st.enc.enc.bytes).samples;
      const err = brrError(st.enc.pcm, dec);
      const e = st.enc.enc;
      info.textContent = `${st.src.length} samples at ${st.srcRate} Hz -> ${st.enc.pcm.length} at ${st.rate} Hz: ${e.blocks} blocks, ${e.bytes.length} bytes; SNR ${err.snr.toFixed(1)} dB, max error ${(err.maxError * 100).toFixed(2)}%${e.loopOffset >= 0 ? `; loop from sample ${st.enc.loopSample} (byte ${e.loopOffset})` : ""}`;
      // waveform: source (dim) and decoded BRR (green), and the loop
      const g = wave.ctx, W = 512, H = 120, n = st.enc.pcm.length;
      g.fillStyle = "#111"; g.fillRect(0, 0, W, H);
      const plot = (arr, scale, color) => {
        g.strokeStyle = color; g.beginPath();
        for (let x = 0; x < W; x++) {
          const a = Math.floor(x * n / W), b = Math.max(a + 1, Math.floor((x + 1) * n / W));
          let lo = 1, hi = -1;
          for (let i = a; i < b; i++) { const v = arr[i] * scale; if (v < lo) lo = v; if (v > hi) hi = v; }
          g.moveTo(x + 0.5, H / 2 - hi * H / 2); g.lineTo(x + 0.5, H / 2 - lo * H / 2 + 1);
        }
        g.stroke();
      };
      plot(st.enc.pcm, 1, "#555");
      plot(dec, 1 / 32768, "#7dff4f");
      if (e.loopOffset >= 0) { g.fillStyle = "#ffb000"; g.fillRect(Math.floor(st.enc.loopSample * W / n), 0, 1, H); }
      out.refresh();
    };
    const load = async (f) => {
      try {
        let d;
        try { d = await decodeFile(f); } catch (e) { d = parseWav(await readBytes(f)); }
        st.src = d.samples; st.srcRate = d.rate; st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label;
        st.loopStart = 0; loopIn.value = "0";
      } catch (e) { ctx.toast(`Cannot read ${f.name}: ${e.message}`); return; }
      encode();
    };
    wave.addEventListener("mousedown", (e) => {
      if (!st.src || !st.loop) return;
      const [x] = wave.pixelAt(e);
      st.loopStart = Math.round(x / 512 * st.src.length); loopIn.value = String(st.loopStart);
      encode();
    });
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "sample"); out.refresh(); });
    const loopIn = number(st.loopStart, { min: 0, oninput: (v) => { st.loopStart = Math.max(0, v); encode(); } });
    const pitchInfo = dim("");
    const showPitch = () => {
      const p = pitchFor(noteFreq(st.playNote), freqAt1000(st.note, st.rate));
      pitchInfo.textContent = `${noteName(st.playNote)}: P = 4096 * ${noteFreq(st.playNote).toFixed(1)} Hz / ${freqAt1000(st.note, st.rate).toFixed(1)} Hz = ${hex(p)}${p >= 0x3FFF ? " (the most: 4x the sample's rate)" : ""}`;
    };
    const addToProject = () => {
      if (!st.enc) return;
      const file = `${st.label}.brr`;
      ctx.addFile(file, st.enc.enc.bytes);
      let list = [];
      try { list = JSON.parse(ctx.files.get(SAMPLES_JSON) || "[]"); } catch (e) { list = []; }
      list = list.filter((m) => m.file !== file);
      list.push({ name: st.label, file, loop: st.enc.enc.loopOffset, rate: st.rate, note: st.note });
      ctx.addFile(SAMPLES_JSON, JSON.stringify(list, null, 1));
      ctx.toast(`${file} added; the DSP and driver tools can use it`);
    };
    const left = h("div", {},
      row(fileButton("Choose a sound…", "audio/*,.wav", load)), info,
      field("BRR rate (Hz)", select([32000, 22050, 16000, 11025, 8000].map((r) => [r, String(r)]), st.rate, (v) => { st.rate = Number(v); encode(); showPitch(); })),
      row(checkbox(st.norm, (v) => { st.norm = v; encode(); }, "normalize")),
      row(checkbox(st.loop, (v) => { st.loop = v; encode(); }, "loop"), h("span", { class: "t-dim" }, "from sample (source rate)"), loopIn, checkbox(st.fitLoop, (v) => { st.fitLoop = v; encode(); }, "stretch the loop to 16-sample blocks")),
      dim("The loop starts on a 16-sample block (the start is padded to put it there). Click the waveform to set it. The loop block uses filter 0, so it does not depend on what played before."),
      field("The sample's note", select(Array.from({ length: 73 }, (_, i) => [i + 24, noteName(i + 24)]), st.note, (v) => { st.note = Number(v); showPitch(); out.refresh(); })),
      field("Play at", select(Array.from({ length: 73 }, (_, i) => [i + 24, noteName(i + 24)]), st.playNote, (v) => { st.playNote = Number(v); showPitch(); })), pitchInfo,
      row(button("▶ Source", () => st.src && play(st.src, st.srcRate)),
        button("▶ BRR", () => { if (!st.enc) return; const p = pitchFor(noteFreq(st.playNote), freqAt1000(st.note, st.rate)); play(brrPlay(st.enc.enc.bytes, st.enc.enc.loopOffset, p, st.loop ? 3 : st.enc.pcm.length / st.rate * 4096 / p + 0.05), 32000); }, true),
        button("■", () => stop())),
      field("Label", labelIn),
      row(button("Add to project (.brr)", addToProject), button("Download .brr", () => st.enc && download(`${st.label}.brr`, st.enc.enc.bytes))));
    root.append(dropTarget(split(left, h("div", {}, wave, out)), load));
    showPitch();
    if (st.src) encode();
  },
});

// ============================================================================== DSP

const dspState = { voices: Array.from({ length: 8 }, (_, i) => ({ ...defaultVoice(i), srcn: i % 4 })), g: defaultGlobals(), cur: 0, hold: 0.6, label: "dsp_init", firPreset: "off (pass-through)" };

const msOf = (samples) => (samples === Infinity ? "never" : samples / 32 >= 1000 ? `${(samples / 32000).toFixed(2)} s` : `${(samples / 32).toFixed(1)} ms`);

register({
  id: "snes-dsp",
  name: "DSP voices, ADSR and echo",
  group: "SNES sound",
  description: "The S-DSP's voice registers (volume, pitch, source, ADSR/GAIN with the real rate table), echo and noise, as a dsp_init table",
  targets: [...TARGETS, "spc700"],
  open(ctx, root) {
    const st = dspState;
    const samples = projectSamples(ctx);
    const curve = pixelCanvas(400, 110, 1);
    const voiceBox = h("div");
    const out = codeOutput(ctx, () => dspInitSource(dspInitPairs(st.voices, st.g), st.label));
    const echoInfo = dim("");
    const drawCurve = () => {
      const v = st.voices[st.cur];
      const regs = { adsr1: v.useAdsr ? adsr1(v) : 0, adsr2: adsr2(v), gain: gainValue(v) };
      const rel = 0.3, pts = envelopeCurve(regs, st.hold, rel, 64);
      const g = curve.ctx, W = 400, H = 110;
      g.fillStyle = "#111"; g.fillRect(0, 0, W, H);
      g.fillStyle = "#333"; g.fillRect(Math.round(st.hold / (st.hold + rel) * W), 0, 1, H);
      if (v.useAdsr) { g.fillStyle = "#553"; g.fillRect(0, H - 4 - ((v.sustainLevel + 1) / 8) * (H - 8), W, 1); }
      g.strokeStyle = "#7dff4f"; g.beginPath();
      pts.forEach((e, i) => { const x = i * W / pts.length, y = H - 4 - e / 0x7FF * (H - 8); i ? g.lineTo(x, y) : g.moveTo(x, y); });
      g.stroke();
    };
    const echoText = () => {
      const g = st.g, kb = (g.edl & 15) * 2, end = (g.esa << 8) + Math.max(4, kb * 1024);
      echoInfo.textContent = `delay ${(g.edl & 15) * 16} ms; the buffer takes ${hex(g.esa << 8)}-${hex(Math.min(0xFFFF, end - 1))} (${kb ? `${kb} KiB` : "4 bytes"})${end > 0x10000 ? ": past $FFFF, it wraps to $0000!" : ""}. FIR sum ${g.fir.reduce((a, b) => a + b, 0)} (keep it near 128 or below, or the feedback grows).`;
    };
    const changed = () => { drawCurve(); echoText(); out.refresh(); };
    const buildVoice = () => {
      const v = st.voices[st.cur];
      const set = (k, redraw = false) => (x) => { v[k] = x; if (redraw) buildVoice(); changed(); };
      const smp = samples[v.srcn] || samples[0];
      const pitchNote = h("span", { class: "t-dim" });
      const showNote = () => {
        const f = v.pitch / 4096 * (smp ? smp.freq1000 : 2000);
        const n = 69 + 12 * Math.log2(f / 440);
        pitchNote.textContent = `${f.toFixed(1)} Hz${isFinite(n) && n > 0 ? ` ≈ ${noteName(Math.round(n))}` : ""}`;
      };
      const pitchIn = text(hex(v.pitch), (x) => { const p = parseInt(x.replace("$", ""), 16); if (!isNaN(p)) { v.pitch = p & 0x3FFF; showNote(); out.refresh(); } });
      showNote();
      const ar = RATES[((v.attack & 15) << 1) + 1], dr = RATES[((v.decay & 7) << 1) + 16], sr = RATES[v.sustainRate & 31];
      voiceBox.replaceChildren(
        field("Volume left", slider(v.volL, { min: -128, max: 127, oninput: set("volL") })),
        field("Volume right", slider(v.volR, { min: -128, max: 127, oninput: set("volR") })),
        dim("Source numbers follow this list (the 4 built-in waves, then the BRR tool's samples), as the driver tool lays out its directory."),
        field("Source (SRCN)", select(samples.map((s, i) => [i, `${i}: ${s.name}`]), v.srcn, (x) => { v.srcn = Number(x); buildVoice(); changed(); })),
        field("Pitch (14 bits)", pitchIn, pitchNote),
        field("Note", select(Array.from({ length: 85 }, (_, i) => [i + 12, noteName(i + 12)]), 60, (x) => { v.pitch = pitchFor(noteFreq(Number(x)), smp ? smp.freq1000 : 2000); pitchIn.value = hex(v.pitch); showNote(); out.refresh(); })),
        dim(`P = 4096 * f / f₀, where f₀ is the frequency the sample plays at with P = $1000 (one sample per output sample at 32 kHz): f₀ = the sample's own note * 32000 / its rate (${smp ? smp.freq1000.toFixed(1) : "?"} Hz for this one). $3FFF is the top: 4x.`),
        row(checkbox(v.useAdsr, set("useAdsr", true), "ADSR (else GAIN)"), checkbox(v.noise, set("noise"), "noise"), checkbox(v.echo, set("echo"), "echo"), st.cur ? checkbox(v.pmon, set("pmon"), "pitch modulation by the voice before") : null),
        v.useAdsr ? h("div", {},
          field("Attack", slider(v.attack, { min: 0, max: 15, oninput: set("attack", true), format: (x) => `${x}: ${msOf(RATES[(x << 1) + 1] * (x === 15 ? 2 : 64))}` })),
          field("Decay", slider(v.decay, { min: 0, max: 7, oninput: set("decay", true), format: (x) => `${x}: ${msOf(RATES[(x << 1) + 16])}/step` })),
          field("Sustain level", slider(v.sustainLevel, { min: 0, max: 7, oninput: set("sustainLevel"), format: (x) => `${x}: ${(x + 1)}/8` })),
          field("Sustain rate", slider(v.sustainRate, { min: 0, max: 31, oninput: set("sustainRate", true), format: (x) => `${x}: ${msOf(RATES[x])}/step` })),
          dim(`ADSR1 ${hex(adsr1(v), 2)}, ADSR2 ${hex(adsr2(v), 2)}. Attack adds 32 (1024 at 15) every ${msOf(ar)}; decay and sustain take 1/256 off every ${msOf(dr)} / ${msOf(sr)} (exponential); release takes 8 off every sample (about 8 ms).`))
          : h("div", {},
            field("GAIN mode", select([["direct", "direct level"], ["linDown", "linear decrease"], ["expDown", "exponential decrease"], ["linUp", "linear increase"], ["bentUp", "bent-line increase"]], v.gainMode, (x) => { v.gainMode = x; buildVoice(); changed(); })),
            v.gainMode === "direct" ? field("Level", slider(v.gainLevel, { min: 0, max: 127, oninput: set("gainLevel") })) : field("Rate", slider(v.gainRate, { min: 0, max: 31, oninput: set("gainRate"), format: (x) => `${x}: ${msOf(RATES[x])}/step` })),
            dim(`GAIN ${hex(gainValue(v), 2)}`)),
        field("Hold for", slider(st.hold, { min: 0.05, max: 4, step: 0.05, oninput: (x) => { st.hold = x; drawCurve(); }, format: (x) => `${x} s` })),
        row(button("▶ Play this voice", () => playVoice(), true), button("■", () => stop())),
      );
      drawCurve();
    };
    const playVoice = () => {
      const dsp = new Dsp(samples);
      const v = st.voices[st.cur];
      const solo = st.voices.map((x, i) => (i === st.cur ? x : { ...x, volL: 0, volR: 0 }));
      for (const [r, x] of dspInitPairs(solo, st.g)) dsp.write(r, x);
      if (st.g.echoOn) { dsp.write(0x2C, st.g.evolL); dsp.write(0x3C, st.g.evolR); }
      dsp.write(0x4C, 1 << st.cur);
      const [l1, r1] = dsp.render(Math.round(st.hold * 32000));
      dsp.write(0x5C, 1 << st.cur);
      const [l2, r2] = dsp.render(32000 * (st.g.echoOn ? 1.5 : 0.4));
      const m = new Float32Array(l1.length + l2.length);
      for (let i = 0; i < l1.length; i++) m[i] = (l1[i] + r1[i]) / 2;
      for (let i = 0; i < l2.length; i++) m[l1.length + i] = (l2[i] + r2[i]) / 2;
      play(m, 32000, { volume: 0.8 });
      void v;
    };
    const voiceTabs = h("div", { class: "t-tabs" });
    const showTabs = () => voiceTabs.replaceChildren(...st.voices.map((_, i) => h("button", { type: "button", class: i === st.cur ? "on" : "", onclick: () => { st.cur = i; showTabs(); buildVoice(); } }, `voice ${i}`)));
    showTabs();
    const g = st.g;
    const gset = (k) => (x) => { g[k] = x; changed(); };
    const firInputs = g.fir.map((c, k) => number(c, { min: -128, max: 127, oninput: (x) => { g.fir[k] = Math.max(-128, Math.min(127, x)); changed(); } }));
    const globals = section("Main, echo and noise",
      field("Main volume L/R", slider(g.mvolL, { min: -128, max: 127, oninput: gset("mvolL") }), slider(g.mvolR, { min: -128, max: 127, oninput: gset("mvolR") })),
      row(checkbox(g.echoOn, gset("echoOn"), "echo (FLG bit 5 clear: the DSP writes the echo buffer)")),
      field("Echo volume L/R", slider(g.evolL, { min: -128, max: 127, oninput: gset("evolL") }), slider(g.evolR, { min: -128, max: 127, oninput: gset("evolR") })),
      field("Feedback (EFB)", slider(g.efb, { min: -128, max: 127, oninput: gset("efb") })),
      field("Delay (EDL)", slider(g.edl, { min: 0, max: 15, oninput: gset("edl"), format: (x) => `${x}: ${x * 16} ms` })),
      field("Buffer page (ESA)", text(hex(g.esa, 2), (x) => { const v = parseInt(x.replace("$", ""), 16); if (!isNaN(v)) { g.esa = v & 255; changed(); } })),
      field("FIR preset", select(Object.keys(FIR_PRESETS), st.firPreset, (x) => { st.firPreset = x; g.fir = [...FIR_PRESETS[x]]; firInputs.forEach((el, k) => { el.value = String(g.fir[k]); }); changed(); })),
      row(...firInputs), echoInfo,
      field("Noise clock", slider(g.noiseClock, { min: 0, max: 31, oninput: gset("noiseClock"), format: (x) => (x ? `${x}: ${Math.round(32000 / RATES[x])} Hz` : "0: stopped") })),
      field("Directory page (DIR)", text(hex(g.dir, 2), (x) => { const v = parseInt(x.replace("$", ""), 16); if (!isNaN(v)) { g.dir = v & 255; out.refresh(); } })),
      field("Label", text(st.label, (x) => { st.label = labelFrom(x || "dsp_init"); out.refresh(); })),
      dim("The echo writes 2 KiB * EDL from ESA * $100 all the time: keep code and samples out of it. Raise the echo volume only after the buffer has been written over once (EDL * 16 ms), or the old RAM contents play."));
    root.append(split(h("div", {}, voiceTabs, voiceBox), h("div", {}, curve, globals, out)));
    buildVoice(); echoText();
  },
});

// =========================================================================== driver

const drvState = {
  instruments: [
    { name: "square", sample: 1, attack: 15, decay: 7, sustainLevel: 5, sustainRate: 12, useAdsr: true, volL: 80, volR: 80 },
    { name: "saw bass", sample: 0, attack: 15, decay: 4, sustainLevel: 6, sustainRate: 8, useAdsr: true, volL: 100, volR: 100 },
    { name: "triangle", sample: 2, attack: 13, decay: 5, sustainLevel: 6, sustainRate: 6, useAdsr: true, volL: 90, volR: 90 },
  ],
  song: null, echo: { on: false, edl: 3, efb: 60, evolL: 32, evolR: 32, voices: 0xFF, fir: [...FIR_PRESETS["low-pass"]] }, full: false, inline: false,
};

function defaultDriverSong() {
  const s = emptySong(8, 32, 6);
  [57, 60, 64, 67, 69, 67, 64, 60].forEach((n, i) => { s.channels[0][i * 4] = { note: n + 12, inst: 0, vol: null }; });
  [45, 45, 41, 43].forEach((n, i) => { s.channels[1][i * 8] = { note: n, inst: 1, vol: null }; s.channels[1][i * 8 + 6] = { note: -1, inst: 1, vol: null }; });
  return s;
}

register({
  id: "snes-driver",
  name: "SPC700 music driver",
  group: "SNES sound",
  description: "A small music driver for the sound CPU with its upload code: your BRR samples, instruments and an 8-channel song",
  targets: TARGETS,
  open(ctx, root) {
    const st = drvState;
    if (!st.song) st.song = defaultDriverSong();
    const samples = () => projectSamples(ctx).map((s) => (st.inline ? { ...s, file: undefined } : s));
    const warn = warnBox();
    const gen = () => driverSource({ samples: samples(), instruments: st.instruments, song: st.song, echo: st.echo, full: st.full });
    const out = codeOutput(ctx, () => { const d = gen(); warn.textContent = d.warnings.join(". "); return d.source; });
    const insBox = h("div");
    const trHost = h("div");
    let tr = null;
    const smpList = samples();
    const buildIns = () => {
      insBox.replaceChildren(...st.instruments.map((n, i) => h("div", { style: { borderBottom: "1px solid var(--line)", padding: "4px 0" } },
        row(h("b", {}, `${i}`), text(n.name, (v) => { n.name = v; tr && tr.setInstruments(st.instruments.map((x) => x.name)); out.refresh(); }, { style: { width: "90px" } }),
          select(smpList.map((s, k) => [k, s.name]), n.sample, (v) => { n.sample = Number(v); out.refresh(); }),
          button("✕", () => { if (st.instruments.length > 1) { st.instruments.splice(i, 1); buildIns(); tr.setInstruments(st.instruments.map((x) => x.name)); out.refresh(); } })),
        row(...[["attack", 15, "A"], ["decay", 7, "D"], ["sustainLevel", 7, "SL"], ["sustainRate", 31, "SR"], ["volL", 127, "L"], ["volR", 127, "R"]].map(([k, mx, l]) =>
          h("span", { class: "t-dim" }, l, " ", number(n[k], { min: 0, max: mx, oninput: (v) => { n[k] = Math.max(0, Math.min(mx, v)); out.refresh(); } })))))),
      button("Add an instrument", () => { st.instruments.push({ name: `inst ${st.instruments.length}`, sample: 0, attack: 15, decay: 7, sustainLevel: 7, sustainRate: 0, useAdsr: true, volL: 80, volR: 80 }); buildIns(); tr.setInstruments(st.instruments.map((x) => x.name)); }));
    };
    const e = st.echo;
    const left = h("div", {},
      section("Instruments", dim(`Samples: the 4 built-in waves${smpList.length > 4 ? ` and ${smpList.length - 4} from the BRR tool (${SAMPLES_JSON})` : "; add your own with the BRR encoder's \"Add to project\""}.`), insBox),
      section("Echo",
        row(checkbox(e.on, (v) => { e.on = v; out.refresh(); }, "echo"), h("span", { class: "t-dim" }, "EDL"), number(e.edl, { min: 0, max: 15, oninput: (v) => { e.edl = v & 15; out.refresh(); } }),
          h("span", { class: "t-dim" }, "EFB"), number(e.efb, { min: -128, max: 127, oninput: (v) => { e.efb = v; out.refresh(); } }),
          h("span", { class: "t-dim" }, "EVOL"), number(e.evolL, { min: -128, max: 127, oninput: (v) => { e.evolL = v; e.evolR = v; out.refresh(); } })),
        field("FIR", select(Object.keys(FIR_PRESETS), "low-pass", (v) => { e.fir = [...FIR_PRESETS[v]]; out.refresh(); })),
        dim("The echo buffer goes at the top of the sound RAM (2 KiB * EDL)."),
      ),
      section("Output",
        row(checkbox(st.full, (v) => { st.full = v; out.refresh(); }, "a whole program (cartridge header, reset)"), checkbox(st.inline, (v) => { st.inline = v; out.refresh(); }, "samples as .db, not .incbin")),
        row(button("Save song", () => { ctx.addFile("snes_song.json", JSON.stringify({ instruments: st.instruments, song: st.song, echo: st.echo }, null, 1)); ctx.toast("snes_song.json saved in the project"); }),
          button("Load song", () => {
            try { const j = JSON.parse(ctx.files.get("snes_song.json")); Object.assign(st, { instruments: j.instruments, song: j.song, echo: j.echo || st.echo }); ctx.close(); ctx.toast("Loaded: open the tool again"); } catch (err) { ctx.toast("No snes_song.json in the project"); }
          })),
        dim("The 65C816 copies the driver through the boot ROM ($2140-$2143) with upload_spc; the SPC700 runs a row every SONG_SPEED ticks of timer 0 (60 a second). Song rows are 8 x (note, instrument, volume)."),
        warn));
    root.append(split(left, h("div", {}, trHost, out)));
    buildIns();
    tr = new Tracker(trHost, {
      channels: Array.from({ length: 8 }, (_, i) => `voice ${i}`), instruments: st.instruments.map((x) => x.name), song: st.song, noteRange: [12, 107],
      render: (song) => renderSong(song, st.instruments, samples(), { echo: st.echo.on ? st.echo : null }),
      onchange: () => out.refresh(),
    });
    out.refresh();
  },
});

// the windows' state (kept while the page is open), for the tests
export const _state = { bgState, m7State, cgState, hdState, mpState, brrState, dspState, drvState };
