// Amiga tools: IFF ILBM pictures, copper lists, the blitter, Paula samples, ProTracker
// modules and the AmigaOS executable's hunks. The formats and the generators are in
// ./amiga/*.js (no DOM, tested under node); this module builds the windows.

import { register, syntax, labelFrom } from "./core.js";
import {
  h, field, row, section, button, select, number, slider, checkbox, text, fileButton, dropTarget,
  pixelCanvas, swatches, tabs, split, codeOutput, download, readBytes, cssColor,
} from "./ui.js";
import { loadImage, COLOR_FORMATS } from "./image.js";
import { play, stop, parseWav, decodeFile } from "./audio.js";
import { parseILBM, writeILBM, parse8SVX, write8SVX, CAMG, rowBytesFor } from "./amiga/iff.js";
import { toBitplanes, renderPixels, convertImage, displaySetup, ehbPalette } from "./amiga/gfx.js";
import { copperSource, copperProgram, simulateCopper, addGradient, parseMoves, VIDEO } from "./amiga/copper.js";
import { MINTERMS, mintermExpr, bltcon, blitRect, blitLine, blitterSource, mintermPreview, lfBit } from "./amiga/blitter.js";
import { PAULA_CLOCK, PT_PERIODS, PT_NOTES, MIN_PERIOD, toPaula, periodFor, previewSamples, sampleSource, periodTableSource, int8ToFloat } from "./amiga/paula.js";
import { parseMOD, renderMOD, modSource, patternText } from "./amiga/mod.js";
import { parseHunks, longAt, HUNK_NAMES } from "./amiga/hunks.js";
import { regRef } from "./amiga/regs.js";

const TARGETS = ["amiga", "68000"];
const hex = (n, d = 4) => "$" + (n & (d > 4 ? 0xFFFFFFFF : 0xFFFF)).toString(16).toUpperCase().padStart(d, "0");
const toImageData = (img) => new ImageData(new Uint8ClampedArray(img.data), img.width, img.height);
const tableOf = (head, rows) => h("div", { class: "t-tracker t-scroll" }, h("table", {},
  h("thead", {}, h("tr", {}, ...head.map((x) => h("th", {}, x)))),
  h("tbody", {}, ...rows.map((r) => h("tr", {}, ...r.map((c) => h("td", {}, c)))))));

// ===================================================================== picture source

/** COLORxx values as a dc.w table. */
export function paletteSource(target, palette, label) {
  const s = syntax(target);
  return s.words(label, palette.map((c) => COLOR_FORMATS.amiga12.encode(c)), { title: `${palette.length} colours for COLOR00..COLOR${String(palette.length - 1).padStart(2, "0")} ($0RGB)` });
}

/**
 * Source for a converted picture: constants, a copper list that sets up the display and the
 * palette, a routine that writes the bitplane pointers into it, and the bitplanes (an
 * .incbin of `file`, or dc.w rows when st.inline holds the bytes).
 * st: { label, file, width, height, depth, palette, mode, hires, lace, layout, chip, maskFile,
 * ntsc, inline }.
 */
export function pictureSource(target, st) {
  const s = syntax(target);
  const L = st.label, U = L.toUpperCase();
  const d = displaySetup(st);
  const R = (off) => regRef(target, off);
  const a12 = COLOR_FORMATS.amiga12.encode;
  const lines = [];
  const modeName = st.mode === "ham" ? "HAM6" : st.mode === "ehb" ? "Extra Half-Brite" : `${1 << st.depth} colours`;
  lines.push(`* ${st.file}: ${st.width}x${st.height}, ${st.depth} bitplane${st.depth > 1 ? "s" : ""} (${modeName}), ${st.hires ? "hires" : "lores"}${st.lace ? " interlaced" : ""},`);
  lines.push(`* ${st.layout === "interleaved" ? "interleaved: each row holds one row of every plane" : "plane after plane"}; ${d.rowBytes} bytes a plane row, ${d.size} bytes in all.`);
  for (const w of d.warnings) lines.push(`* warning: ${w}`);
  lines.push(`${U}_W\tequ\t${st.width}`);
  lines.push(`${U}_H\tequ\t${st.height}`);
  lines.push(`${U}_DEPTH\tequ\t${st.depth}`);
  lines.push(`${U}_ROWBYTES\tequ\t${d.rowBytes}\t\tbytes in a row of one plane`);
  lines.push(`${U}_PLANESTEP\tequ\t${d.planeStep}\t\tbytes from one plane to the next`);
  lines.push(`${U}_BPLCON0\tequ\t${hex(d.bplcon0)}\t\t${st.hires ? "HIRES | " : ""}${st.depth} planes${st.mode === "ham" ? " | HOMOD" : ""} | COLOR${st.lace ? " | LACE" : ""}`);
  lines.push(`${U}_MOD\tequ\t${d.mod}\t\tBPL1MOD and BPL2MOD`);
  lines.push("");
  lines.push(`* Writes the bitplane pointers into ${L}_copper. Call it once, then start the copper with`);
  lines.push(`* move.l #${L}_copper,COP1LC(a6) / move.w d0,COPJMP1(a6) and DMA for copper and bitplanes.`);
  lines.push(`${L}_init:`);
  lines.push(`\tlea\t${L}_bplpt+2,a0`);
  lines.push(`\tmove.l\t#${L},d0`);
  lines.push(`\tmoveq\t#${U}_DEPTH-1,d1`);
  lines.push(`.plane\tswap\td0`);
  lines.push(`\tmove.w\td0,(a0)\t\tBPLxPTH`);
  lines.push(`\tswap\td0`);
  lines.push(`\tmove.w\td0,4(a0)\t\tBPLxPTL`);
  lines.push(`\tadd.l\t#${U}_PLANESTEP,d0`);
  lines.push(`\taddq.l\t#8,a0`);
  lines.push(`\tdbra\td1,.plane`);
  lines.push(`\trts`);
  lines.push("");
  if (st.chip && target === "amiga") lines.push(`\tsection\t${L},data_c\t\tcopper list and bitplanes: chip RAM`);
  else lines.push("* The copper list and the bitplanes must be in chip RAM (the amiga target's default hunk is).");
  lines.push("\tcnop\t0,2");
  lines.push(`${L}_copper:`);
  lines.push(`\tdc.w\t${R(0x8E)},${hex(d.diwstrt)},${R(0x90)},${hex(d.diwstop)}\tdisplay window`);
  lines.push(`\tdc.w\t${R(0x92)},${hex(d.ddfstrt)},${R(0x94)},${hex(d.ddfstop)}\tdata fetch`);
  lines.push(`\tdc.w\t${R(0x100)},${hex(d.bplcon0)},${R(0x102)},0,${R(0x104)},0`);
  lines.push(`\tdc.w\t${R(0x108)},${hex(d.mod)},${R(0x10A)},${hex(d.mod)}\tmodulos`);
  lines.push(`${L}_bplpt:`);
  for (let p = 0; p < st.depth; p++) lines.push(`\tdc.w\t${R(0xE0 + p * 4)},0,${R(0xE2 + p * 4)},0\tBPL${p + 1}PT, set by ${L}_init`);
  for (let i = 0; i < st.palette.length; i += 4) {
    const parts = [];
    for (let k = i; k < Math.min(i + 4, st.palette.length); k++) parts.push(`${R(0x180 + k * 2)},${hex(a12(st.palette[k]), 3)}`);
    lines.push(`\tdc.w\t${parts.join(",")}`);
  }
  lines.push(`\tdc.w\t$FFFF,$FFFE\t\tend of the copper list`);
  lines.push("");
  lines.push(paletteSource(target, st.palette, `${L}_palette`));
  lines.push("");
  if (st.inline) lines.push(s.words(L, Array.from({ length: st.inline.length >> 1 }, (_, i) => (st.inline[i * 2] << 8) | st.inline[i * 2 + 1]), { perLine: 8 }));
  else { lines.push(`${L}:`); lines.push(`\tincbin\t"${st.file}"`); }
  if (st.maskFile) {
    lines.push(`* the mask: one plane, a bit set where the picture is not colour 0 (for cookie-cut blits)`);
    lines.push(`${L}_mask:`);
    lines.push(`\tincbin\t"${st.maskFile}"`);
  }
  return lines.join("\n");
}

// ===================================================================== IFF ILBM tool

register({
  id: "amiga-ilbm",
  name: "IFF ILBM / picture converter",
  group: "Amiga graphics",
  description: "IFF ILBM, PNG or GIF to bitplanes (2-32 colours, EHB, HAM6), palette, copper list and ILBM write-back",
  targets: TARGETS,
  open(ctx, root) {
    const st = {
      img: null, ilbm: null, keep: true, name: "picture", label: "picture",
      mode: "normal", colors: 16, dither: "none", transparent: false, hires: false, lace: false,
      layout: "interleaved", chip: true, mask: false, inline: false, conv: null,
    };
    const canvas = pixelCanvas(320, 64, 2);
    const pal = swatches([], { size: 16, columns: 16 });
    const info = h("div", { class: "t-dim" }, "Drop an IFF ILBM, PNG or GIF here, or choose one.");
    const regs = h("div", {});
    const fileName = () => `${st.label}.raw`;
    const maskName = () => `${st.label}_mask.raw`;
    const params = () => st.conv && ({
      label: st.label, file: fileName(), width: st.conv.width, height: st.conv.height, depth: st.conv.depth,
      palette: st.conv.palette, mode: st.conv.mode, hires: st.hires, lace: st.lace, layout: st.layout,
      chip: st.chip, maskFile: st.mask ? maskName() : null, inline: st.inline ? planes() : null,
    });
    const planes = () => toBitplanes(st.conv.indices, st.conv.width, st.conv.height, st.conv.depth, st.layout);
    const maskPlane = () => {
      const c = st.conv;
      return toBitplanes(Uint8Array.from(c.indices, (v) => (v ? 1 : 0)), c.width, c.height, 1, "planes");
    };
    const out = codeOutput(ctx, () => (st.conv ? pictureSource(ctx.target, params()) : "* load a picture first"));

    const convert = () => {
      if (st.ilbm && st.keep) {
        const p = st.ilbm;
        const ncol = p.mode === "ham" ? 16 : p.mode === "ehb" ? 32 : 1 << p.depth;
        const palette = Array.from({ length: ncol }, (_, i) => COLOR_FORMATS.amiga12.snap(p.palette[i] || [0, 0, 0]));
        st.conv = { indices: p.indices, palette, depth: p.depth, mode: p.mode, width: p.width, height: p.height };
        st.hires = !!(p.camg & CAMG.HIRES);
      } else if (st.img) {
        const c = convertImage(st.img, { mode: st.mode, colors: st.colors, dither: st.dither, transparent: st.transparent });
        st.conv = { ...c, width: st.img.width, height: st.img.height };
      } else return;
      redraw();
    };
    let timer = 0;
    const later = () => { clearTimeout(timer); timer = setTimeout(convert, 60); };
    const redraw = () => {
      const c = st.conv;
      const shown = renderPixels(c.indices, c.width, c.height, c.palette, c.mode, c.depth);
      canvas.setSize(c.width, c.height, 1);
      const sx = st.hires ? 1 : 2, sy = st.lace ? 1 : 2;
      canvas.style.width = `${c.width * sx}px`; canvas.style.height = `${c.height * sy}px`;
      canvas.put(toImageData(shown));
      pal.update(c.mode === "ehb" ? ehbPalette(c.palette) : c.palette);
      const d = displaySetup({ ...params() });
      regs.replaceChildren(tableOf(["register", "value", ""], [
        ["BPLCON0", hex(d.bplcon0), `${d.bplcon0 >> 12 & 7} planes${st.hires ? ", hires" : ""}${c.mode === "ham" ? ", HAM" : ""}${c.mode === "ehb" ? " (6 planes without HAM: EHB)" : ""}`],
        ["BPL1MOD / BPL2MOD", String(d.mod), st.layout === "interleaved" ? `rowbytes x ${c.depth}${st.lace ? " x 2" : ""} - fetched bytes` : "rowbytes - fetched bytes"],
        ["DIWSTRT / DIWSTOP", `${hex(d.diwstrt)} / ${hex(d.diwstop)}`, `${d.lines} lines`],
        ["DDFSTRT / DDFSTOP", `${hex(d.ddfstrt)} / ${hex(d.ddfstop)}`, `${d.fetchWords} words a line`],
        ["plane step", String(d.planeStep), "bytes between BPLxPT values"],
        ["size", `${d.size} bytes`, `${d.rowBytes} bytes a plane row`],
      ]), ...d.warnings.map((w) => h("div", { class: "t-dim" }, "⚠ " + w)));
      info.textContent = `${st.name}: ${c.width}x${c.height}, ${c.depth} planes, ${c.mode === "ham" ? "HAM6" : c.mode === "ehb" ? "EHB (64 colours)" : c.palette.length + " colours"}${st.ilbm && st.keep ? " (the ILBM's own pixels)" : ""}`;
      out.refresh();
    };
    const load = async (f) => {
      try {
        const bytes = await readBytes(f);
        st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label;
        st.ilbm = null;
        if (String.fromCharCode(...bytes.subarray(0, 4)) === "FORM") {
          st.ilbm = parseILBM(bytes);
          const p = st.ilbm;
          st.img = renderPixels(p.indices, p.width, p.height, p.palette, p.mode, p.depth, p.masking === 2 ? p.transparent : -1);
          keepBox.hidden = false;
        } else {
          st.img = await loadImage(f);
          keepBox.hidden = true;
        }
        convert();
      } catch (e) { ctx.toast(`Cannot read ${f.name}: ${e.message}`); }
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "picture"); out.refresh(); });
    const keepCheck = checkbox(true, (v) => { st.keep = v; convert(); }, "Keep the ILBM's pixels and palette (untick to convert again)");
    const keepBox = h("div", { hidden: true }, keepCheck);
    const reconvert = () => { st.keep = false; keepCheck.querySelector("input").checked = false; later(); };
    const addFiles = () => {
      if (!st.conv) { ctx.toast("Load a picture first"); return; }
      if (!st.inline) ctx.addFile(fileName(), planes());
      if (st.mask) ctx.addFile(maskName(), maskPlane());
      ctx.insert(pictureSource(ctx.target, params()));
      ctx.toast(st.inline ? "Inserted" : `${fileName()} added to the project`);
    };
    const saveILBM = () => {
      if (!st.conv) return;
      const c = st.conv;
      const camg = (c.mode === "ham" ? CAMG.HAM : 0) | (c.mode === "ehb" ? CAMG.EHB : 0) | (st.hires ? CAMG.HIRES : 0) | (st.lace ? CAMG.LACE : 0);
      download(`${st.label}.iff`, writeILBM({ width: c.width, height: c.height, depth: c.depth, palette: c.palette, indices: c.indices, camg }));
    };
    const left = h("div", {},
      row(fileButton("Choose a picture…", ".iff,.ilbm,.lbm,.png,.gif,.bmp,image/*", load)),
      info, keepBox,
      section("Conversion",
        field("Mode", select([["normal", "Indexed (2-32 colours)"], ["ehb", "Extra Half-Brite (64)"], ["ham", "HAM6 (4096)"]], st.mode, (v) => { st.mode = v; reconvert(); })),
        field("Colours", slider(st.colors, { min: 2, max: 32, oninput: (v) => { st.colors = v; reconvert(); } })),
        field("Dither", select([["none", "none"], ["floyd", "Floyd-Steinberg"], ["ordered", "ordered"]], st.dither, (v) => { st.dither = v; later(); })),
        row(checkbox(false, (v) => { st.transparent = v; later(); }, "Transparent pixels → colour 0")),
        h("div", { class: "t-dim" }, "Colours snap to the 12-bit $0RGB palette. EHB: colours 32-63 are 0-31 at half brightness. HAM6: 16 registers, and each pixel can instead change one component of the pixel on its left."),
      ),
      section("Display",
        row(checkbox(false, (v) => { st.hires = v; redraw(); }, "Hires"), checkbox(false, (v) => { st.lace = v; redraw(); }, "Interlace")),
        field("Bitplanes", select([["interleaved", "interleaved (row by row)"], ["planes", "back to back"]], st.layout, (v) => { st.layout = v; redraw(); })),
        regs,
      ),
      section("Output",
        field("Label", labelIn),
        row(checkbox(true, (v) => { st.chip = v; out.refresh(); }, "Chip RAM section (section …,data_c)")),
        row(checkbox(false, (v) => { st.mask = v; out.refresh(); }, "Also a mask plane (colour 0 clear)")),
        row(checkbox(false, (v) => { st.inline = v; out.refresh(); }, "Bitplanes as dc.w instead of .incbin")),
        row(button("Add to project + insert", addFiles, true), button("Download IFF ILBM", saveILBM),
          button("Download raw planes", () => st.conv && download(fileName(), planes()))),
      ),
    );
    const right = h("div", {}, h("div", { class: "t-scroll" }, canvas), pal, out);
    root.append(dropTarget(split(left, right), load));
    return () => clearTimeout(timer);
  },
});

// ===================================================================== copper designer

register({
  id: "amiga-copper",
  name: "Copper list designer",
  group: "Amiga graphics",
  description: "WAITs and MOVEs on a timeline of the frame, colour gradients, live preview, dc.w output",
  targets: TARGETS,
  open(ctx, root) {
    const json = ctx.files && (typeof ctx.files.get === "function" ? ctx.files.get("copper.json") : ctx.files["copper.json"]);
    const saved = typeof json === "string" ? safeJson(json) : null;
    const st = saved || {
      name: "copperlist", video: "pal", header: "BPLCON0=$0200, COLOR00=$000",
      entries: addGradient([], { reg: "COLOR00", from: 0x004, to: 0x0AF, start: 0x2C, count: 16, step: 4, mirror: true }),
    };
    const g = { reg: "COLOR00", from: "$F00", to: "$FF0", start: 100, count: 16, step: 1, mirror: true };
    const canvas = pixelCanvas(454, 312, 1);
    canvas.style.cursor = "crosshair";
    const status = h("div", { class: "t-dim" });
    const list = h("div", {});
    const warn = h("div", {});
    const out = codeOutput(ctx, () => copperSource(ctx.target, st));
    const vid = () => VIDEO[st.video];

    const drawPreview = () => {
      const img = simulateCopper(st);
      canvas.setSize(img.width, img.height, 1);
      canvas.style.width = `${img.width * 1.5}px`; canvas.style.height = `${img.height * 1.5}px`;
      canvas.put(toImageData(img));
      const c = canvas.ctx, v = vid();
      c.fillStyle = "rgba(0,0,0,0.55)";
      c.fillRect(0, 0, img.width, v.top);
      c.fillRect(0, v.top + v.lines, img.width, img.height - v.top - v.lines);
      c.fillRect(0, v.top, 0x81, v.lines);
      c.fillRect(0x1C1, v.top, img.width - 0x1C1, v.lines);
      c.fillStyle = "rgba(255,255,0,0.5)";
      if (v.frame > 256) c.fillRect(0, 255, img.width, 1);
    };
    const changed = () => {
      const { warnings } = copperProgram(st);
      warn.replaceChildren(...warnings.map((w) => h("div", { class: "t-dim" }, "⚠ " + w)));
      drawPreview();
      out.refresh();
    };
    const lineLabel = (v) => `$${v.toString(16).toUpperCase().padStart(2, "0")}`;
    const drawList = () => {
      st.entries.sort((a, b) => a.v - b.v || a.h - b.h);
      const rows = st.entries.map((e) => {
        const lab = h("span", { class: "t-dim" }, lineLabel(e.v));
        const err = h("span", { class: "t-dim" });
        const mv = text(e.moves, (val) => { e.moves = val; const p = parseMoves(val); err.textContent = p.errors.length ? "⚠" : ""; err.title = p.errors.join("\n"); changed(); }, { size: 34 });
        return h("tr", {},
          h("td", {}, number(e.v, { min: 0, max: 312, oninput: (v) => { e.v = v | 0; lab.textContent = lineLabel(e.v); changed(); } }), " ", lab),
          h("td", {}, number(e.h, { min: 0, max: 0xE2, step: 2, oninput: (v) => { e.h = v & 0xFE; changed(); } })),
          h("td", {}, mv, err),
          h("td", {}, button("✕", () => { st.entries.splice(st.entries.indexOf(e), 1); drawList(); changed(); })));
      });
      list.replaceChildren(h("div", { class: "t-tracker t-scroll", style: { maxHeight: "34vh" } }, h("table", {},
        h("thead", {}, h("tr", {}, h("th", {}, "line (WAIT)"), h("th", {}, "h"), h("th", {}, "MOVEs: REG=value, …"), h("th", {}, ""))),
        h("tbody", {}, ...rows))));
    };
    canvas.addEventListener("mousemove", (e) => {
      const [x, y] = canvas.pixelAt(e);
      status.textContent = `line ${y} ($${y.toString(16).toUpperCase()}${y >= vid().top && y < vid().top + vid().lines ? `, display line ${y - vid().top}` : ""}), h $${(x >> 1).toString(16).toUpperCase()}`;
    });
    canvas.addEventListener("mousedown", (e) => {
      const [x, y] = canvas.pixelAt(e);
      const hp = e.shiftKey ? (x >> 1) & 0xFE : 0x07;
      if (!st.entries.some((en) => en.v === y && en.h === hp)) st.entries.push({ v: y, h: hp, moves: "COLOR00=$FFF" });
      drawList(); changed();
    });
    const addG = () => {
      const from = parseInt(String(g.from).replace(/^\$|^0x/i, ""), 16) & 0xFFF, to = parseInt(String(g.to).replace(/^\$|^0x/i, ""), 16) & 0xFFF;
      if (Number.isNaN(from) || Number.isNaN(to)) { ctx.toast("Colours are $RGB"); return; }
      st.entries = addGradient(st.entries, { reg: g.reg, from, to, start: vid().top + g.start, count: Math.max(1, g.count), step: Math.max(1, g.step), mirror: g.mirror });
      drawList(); changed();
    };
    const left = h("div", {},
      section("List",
        field("Label", text(st.name, (v) => { st.name = labelFrom(v || "copperlist"); out.refresh(); })),
        field("Video", select([["pal", "PAL: 256 lines from $2C"], ["ntsc", "NTSC: 200 lines from $2C"]], st.video, (v) => { st.video = v; changed(); })),
        field("At the start", text(st.header, (v) => { st.header = v; changed(); }, { size: 34 })),
        h("div", { class: "t-dim" }, "Click the preview to add a WAIT on that line (shift-click: at that horizontal position). Registers by name (COLOR00, BPL1MOD, BPLCON1, BPL1PTH…) or offset; a label as the value of a pointer register is written by a generated _init routine. Lines past 255 get the $FFDF wait automatically."),
        list,
        row(button("Add a line", () => { const last = st.entries.length ? st.entries[st.entries.length - 1].v + 1 : vid().top; st.entries.push({ v: last, h: 0x07, moves: "COLOR00=$000" }); drawList(); changed(); }),
          button("Clear", () => { st.entries = []; drawList(); changed(); }),
          button("Save design (copper.json)", () => { ctx.addFile("copper.json", JSON.stringify(st)); ctx.toast("Saved copper.json in the project"); })),
        warn,
      ),
      section("Gradient",
        field("Register", text(g.reg, (v) => { g.reg = v; })),
        field("From / to ($RGB)", text(g.from, (v) => { g.from = v; }, { size: 6 }), text(g.to, (v) => { g.to = v; }, { size: 6 })),
        field("Display line", number(g.start, { min: -44, max: 280, oninput: (v) => { g.start = v; } })),
        field("Colours", number(g.count, { min: 1, max: 256, oninput: (v) => { g.count = v; } })),
        field("Lines each", number(g.step, { min: 1, max: 64, oninput: (v) => { g.step = v; } })),
        row(checkbox(g.mirror, (v) => { g.mirror = v; }, "Mirror (A → B → A: a raster bar)"), button("Add gradient", addG, true)),
      ),
    );
    root.append(split(left, h("div", {}, h("div", { class: "t-scroll" }, canvas), status, out)));
    drawList(); changed();
  },
});

function safeJson(s) { try { return JSON.parse(s); } catch (e) { return null; } }

// ===================================================================== blitter calculator

register({
  id: "amiga-blitter",
  name: "Blitter calculator",
  group: "Amiga graphics",
  description: "Minterms (Venn diagram), BLTCON0/1, masks, modulos, BLTSIZE for area and line blits, as a 68000 routine",
  targets: TARGETS,
  open(ctx, root) {
    const st = {
      mode: "area", label: "blit", minterm: 0xCA, use: { a: true, b: true, c: true, d: true },
      src: { a: "bob_mask", b: "bob" }, dst: "screen", fill: "none", fci: false, ash: null, bsh: null,
      rect: { width: 32, height: 32, srcX: 0, srcY: 0, dstX: 37, dstY: 20, srcRowBytes: 4, dstRowBytes: 40, desc: false },
      line: { x1: 10, y1: 10, x2: 200, y2: 90, rowBytes: 40, xor: false, oneDot: false, texture: 0xFFFF },
    };
    const out = codeOutput(ctx, () => blitterSource(ctx.target, st));
    const results = h("div", {});
    const expr = h("div", { class: "t-val" });
    const venn = pixelCanvas(160, 140, 1);
    venn.style.cursor = "pointer";
    const prev = { a: pixelCanvas(48, 48, 2), b: pixelCanvas(48, 48, 2), c: pixelCanvas(48, 48, 2), d: pixelCanvas(48, 48, 2) };
    const lineView = pixelCanvas(320, 128, 1);
    const circles = [[60, 55, "A"], [100, 55, "B"], [80, 90, "C"]];
    const R = 38;
    const regionAt = (x, y) => circles.reduce((n, [cx, cy], k) => n | (((x - cx) ** 2 + (y - cy) ** 2 < R * R ? 1 : 0) << (2 - k)), 0);
    const drawVenn = () => {
      const img = new ImageData(160, 140);
      for (let y = 0; y < 140; y++) for (let x = 0; x < 160; x++) {
        const n = regionAt(x, y), on = (st.minterm >> n) & 1, p = (y * 160 + x) * 4;
        const c = on ? [120, 220, 90] : [30, 34, 30];
        img.data.set([...c, 255], p);
      }
      venn.put(img);
      const g = venn.ctx;
      g.strokeStyle = "#ddd"; g.fillStyle = "#fff"; g.font = "12px monospace";
      for (const [cx, cy, l] of circles) { g.beginPath(); g.arc(cx, cy, R, 0, Math.PI * 2); g.stroke(); }
      g.fillText("A", 24, 30); g.fillText("B", 130, 30); g.fillText("C", 76, 136);
    };
    venn.addEventListener("mousedown", (e) => {
      const [x, y] = venn.pixelAt(e);
      st.minterm ^= 1 << regionAt(x, y);
      lfIn.value = hex(st.minterm, 2).slice(1);
      changed();
    });
    const drawPreview = () => {
      const p = mintermPreview(st.minterm, 48);
      for (const k of ["a", "b", "c", "d"]) {
        const img = new ImageData(48, 48);
        p[k].forEach((v, i) => img.data.set(v ? [230, 230, 210, 255] : [20, 20, 30, 255], i * 4));
        prev[k].put(img);
      }
    };
    const drawLine = () => {
      const l = st.line, W = 320, H = 128;
      const img = new ImageData(W, H);
      img.data.fill(255); for (let i = 0; i < W * H; i++) img.data.set([20, 20, 30, 255], i * 4);
      // Bresenham, as the blitter steps: one pixel per step along the major axis
      let x = l.x1, y = l.y1;
      const dx = Math.abs(l.x2 - l.x1), dy = Math.abs(l.y2 - l.y1), sx = l.x2 >= l.x1 ? 1 : -1, sy = l.y2 >= l.y1 ? 1 : -1;
      let err = dx - dy, lastY = null;
      for (let i = 0; i <= Math.max(dx, dy); i++) {
        if (x >= 0 && y >= 0 && x < W && y < H && !(l.oneDot && y === lastY)) img.data.set([120, 220, 90, 255], (y * W + x) * 4);
        lastY = y;
        const e2 = 2 * err;
        if (e2 > -dy) { err -= dy; x += sx; }
        if (e2 < dx) { err += dx; y += sy; }
      }
      lineView.put(img);
    };
    const changed = () => {
      expr.textContent = `D = ${mintermExpr(st.minterm)}   (LF ${hex(st.minterm, 2)})`;
      drawVenn(); drawPreview();
      let rows, warnings;
      if (st.mode === "line") {
        const l = blitLine(st.line);
        warnings = l.warnings;
        rows = [["BLTCON0", hex(l.con0)], ["BLTCON1", hex(l.con1)], ["BLTADAT / BLTBDAT", `${hex(l.adat)} / ${hex(l.bdat)}`],
          ["BLTAMOD", String(l.amod)], ["BLTBMOD", String(l.bmod)], ["BLTAPTL", hex(l.aptl)], ["BLTCMOD / BLTDMOD", String(l.cmod)],
          ["BLTCPT / BLTDPT", `${st.dst}+${l.dstOffset}`], ["BLTSIZE", hex(l.bltsize)], ["octant (SUD SUL AUL)", l.octant.toString(2).padStart(3, "0")]];
        drawLine();
      } else {
        const r = blitRect(st.rect);
        warnings = r.warnings.slice();
        if (st.fill !== "none" && !st.rect.desc) warnings.push("fill mode needs descending mode");
        const { con0, con1 } = bltcon({ ash: st.ash ?? r.shift, bsh: st.bsh ?? r.shift, use: st.use, minterm: st.minterm, desc: st.rect.desc, fill: st.fill, fci: st.fci });
        rows = [["BLTCON0", hex(con0)], ["BLTCON1", hex(con1)], ["BLTAFWM", hex(r.fwm)], ["BLTALWM", hex(r.lwm)],
          ["shift", String(r.shift)], ["width", `${r.words} words`],
          ["BLTAMOD / BLTBMOD", String(r.amod)], ["BLTCMOD / BLTDMOD", String(r.cmod)],
          ["A/B pointer", `source+${r.srcOffset}`], ["C/D pointer", `${st.dst}+${r.dstOffset}`],
          ["BLTSIZE", `${hex(r.bltsize)}  (${r.height} << 6 | ${r.words})`]];
      }
      results.replaceChildren(tableOf(["register", "value"], rows), ...warnings.map((w) => h("div", { class: "t-dim" }, "⚠ " + w)));
      areaBox.hidden = st.mode !== "area"; lineBox.hidden = st.mode !== "line";
      out.refresh();
    };
    const lfIn = text(hex(st.minterm, 2).slice(1), (v) => { const n = parseInt(v, 16); if (!Number.isNaN(n)) { st.minterm = n & 255; changed(); } }, { size: 4 });
    const num = (obj, key, opts = {}) => number(obj[key], { ...opts, oninput: (v) => { obj[key] = v | 0; changed(); } });
    const optNum = (key) => text("", (v) => { st[key] = v === "" ? null : (parseInt(v, 10) & 15); changed(); }, { size: 3, placeholder: "auto" });
    const areaBox = h("div", {},
      section("Channels",
        row(...["a", "b", "c", "d"].map((k) => checkbox(st.use[k], (v) => { st.use[k] = v; changed(); }, k.toUpperCase()))),
        field("A source label", text(st.src.a, (v) => { st.src.a = v; out.refresh(); })),
        field("B source label", text(st.src.b, (v) => { st.src.b = v; out.refresh(); })),
        h("div", { class: "t-dim" }, "C reads the destination. A disabled channel's data register (BLTxDAT) acts as a constant."),
      ),
      section("Rectangle",
        field("Width × height (px)", num(st.rect, "width", { min: 1, max: 1024 }), num(st.rect, "height", { min: 1, max: 1024 })),
        field("Source x, y", num(st.rect, "srcX", { min: 0 }), num(st.rect, "srcY", { min: 0 })),
        field("Destination x, y", num(st.rect, "dstX", { min: 0 }), num(st.rect, "dstY", { min: 0 })),
        field("Source bytes a line", num(st.rect, "srcRowBytes", { min: 0, step: 2 })),
        field("Destination bytes a line", num(st.rect, "dstRowBytes", { min: 0, step: 2 })),
        field("ASH / BSH override", optNum("ash"), optNum("bsh")),
        row(checkbox(false, (v) => { st.rect.desc = v; changed(); }, "Descending"),
          select([["none", "no fill"], ["inclusive", "inclusive fill"], ["exclusive", "exclusive fill"]], "none", (v) => { st.fill = v; changed(); }),
          checkbox(false, (v) => { st.fci = v; changed(); }, "FCI")),
      ),
    );
    const lineBox = h("div", { hidden: true },
      section("Line",
        field("From x, y", num(st.line, "x1", { min: 0 }), num(st.line, "y1", { min: 0 })),
        field("To x, y", num(st.line, "x2", { min: 0 }), num(st.line, "y2", { min: 0 })),
        field("Bytes a line", num(st.line, "rowBytes", { min: 2, step: 2 })),
        row(checkbox(false, (v) => { st.line.xor = v; changed(); }, "XOR ($4A)"), checkbox(false, (v) => { st.line.oneDot = v; changed(); }, "One dot a line (for fills)")),
        h("div", { class: "t-dim" }, "Line mode uses A (the pixel, $8000), B (the texture), C and D (the bitmap); the minterm is $CA, or $4A to XOR."),
        lineView,
      ),
    );
    const left = h("div", {},
      field("Mode", select([["area", "Area blit"], ["line", "Line"]], st.mode, (v) => { st.mode = v; changed(); })),
      field("Label", text(st.label, (v) => { st.label = labelFrom(v || "blit"); out.refresh(); })),
      field("Destination label", text(st.dst, (v) => { st.dst = v || "screen"; changed(); })),
      section("Minterm",
        row(venn, h("div", {}, expr, field("LF (hex)", lfIn),
          select([["", "Presets…"], ...MINTERMS.map(([n, v], i) => [i, n])], "", (v) => { if (v !== "") { st.minterm = MINTERMS[+v][1]; lfIn.value = hex(st.minterm, 2).slice(1); changed(); } }))),
        h("div", { class: "t-dim" }, "Click a region of the diagram to switch it: D is 1 where the lit regions are. Lower case means NOT."),
        row(...["a", "b", "c", "d"].map((k) => h("div", {}, h("div", { class: "t-dim" }, k === "d" ? "D" : k.toUpperCase()), prev[k]))),
      ),
      areaBox, lineBox,
    );
    root.append(split(left, h("div", {}, results, out)));
    changed();
  },
});

// ===================================================================== samples

register({
  id: "amiga-sample",
  name: "Sample converter (8SVX / WAV → Paula)",
  group: "Amiga sound",
  description: "IFF 8SVX or WAV to signed 8-bit at a note's rate, loop points, AUDxLEN/PER/VOL, preview",
  targets: TARGETS,
  open(ctx, root) {
    const st = { src: null, srcRate: 0, name: "sample", label: "sample", note: 24, video: "pal", useNote: true, rate: 16574,
      normalize: true, gain: 1, loopStart: 0, loopEnd: 0, volume: 64, channel: 0, chip: true, conv: null };
    const info = h("div", { class: "t-dim" }, "Drop an 8SVX or WAV file here, or choose one.");
    const wave = pixelCanvas(400, 80, 1);
    wave.style.width = "100%";
    const regs = h("div", {});
    const fileName = () => `${st.label}.raw`;
    // a replayer writes the same period on PAL and NTSC: only the resulting rate differs
    const period = () => (st.useNote ? PT_PERIODS[st.note] : periodFor(st.rate, st.video));
    const outRate = () => PAULA_CLOCK[st.video] / period();
    const params = () => ({ label: st.label, file: fileName(), length: st.conv ? st.conv.data.length : 0, period: period(), volume: st.volume, channel: st.channel,
      loopStart: st.conv ? st.conv.loopStart : 0, loopLen: st.conv ? st.conv.loopLen : 0, chip: st.chip, rate: outRate(), video: st.video });
    const out = codeOutput(ctx, () => (st.conv ? sampleSource(ctx.target, params()) : "* load a sample first"));
    const convert = () => {
      if (!st.src) return;
      st.conv = toPaula(st.src, st.srcRate, { rate: outRate(), normalize: st.normalize, gain: st.gain, loopStart: st.loopStart, loopEnd: st.loopEnd });
      const d = st.conv.data, W = 800, H = 80;
      wave.setSize(W, H, 1); wave.style.width = "100%"; wave.style.height = `${H}px`;
      const g = wave.ctx;
      g.fillStyle = "#111"; g.fillRect(0, 0, W, H);
      g.strokeStyle = "#7c5"; g.beginPath();
      for (let x = 0; x < W; x++) {
        let lo = 127, hi = -128;
        const a = Math.floor(x * d.length / W), b = Math.max(a + 1, Math.floor((x + 1) * d.length / W));
        for (let i = a; i < b && i < d.length; i++) { lo = Math.min(lo, d[i]); hi = Math.max(hi, d[i]); }
        g.moveTo(x + 0.5, H / 2 - hi * H / 256); g.lineTo(x + 0.5, H / 2 - lo * H / 256 + 1);
      }
      g.stroke();
      if (st.conv.loopLen) {
        g.fillStyle = "rgba(255,200,0,0.25)";
        g.fillRect(st.conv.loopStart * W / d.length, 0, st.conv.loopLen * W / d.length, H);
      }
      const p = period();
      regs.replaceChildren(tableOf(["", "value"], [
        ["AUDxLEN", `${d.length >> 1} words (${d.length} bytes)`],
        ["AUDxPER", `${p} (${Math.round(outRate())} Hz)`],
        ["AUDxVOL", String(st.volume)],
        ...(st.conv.loopLen ? [["loop", `from byte ${st.conv.loopStart}, ${st.conv.loopLen >> 1} words`]] : []),
      ]), p < MIN_PERIOD ? h("div", { class: "t-dim" }, `⚠ period ${p} is below ${MIN_PERIOD}: audio DMA cannot fetch that fast`) : "",
      d.length > 131070 ? h("div", { class: "t-dim" }, "⚠ longer than 65535 words: AUDxLEN cannot hold it") : "");
      out.refresh();
    };
    const load = async (f) => {
      try {
        const bytes = await readBytes(f);
        st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label;
        const tag = String.fromCharCode(...bytes.subarray(0, 4));
        if (tag === "FORM") {
          const s = parse8SVX(bytes);
          st.src = int8ToFloat(s.samples); st.srcRate = s.rate;
          st.loopStart = s.repeat ? s.oneShot : 0; st.loopEnd = s.repeat ? s.oneShot + s.repeat : 0;
          info.textContent = `${f.name}: 8SVX "${s.name}", ${s.samples.length} samples at ${s.rate} Hz${s.compression ? ", Fibonacci-delta" : ""}${s.repeat ? `, loop ${s.oneShot}..${s.oneShot + s.repeat}` : ""}`;
        } else {
          const w = tag === "RIFF" ? parseWav(bytes) : await decodeFile(f);
          st.src = w.samples; st.srcRate = w.rate; st.loopStart = 0; st.loopEnd = 0;
          info.textContent = `${f.name}: ${w.samples.length} samples at ${w.rate} Hz`;
        }
        loopS.value = st.loopStart; loopE.value = st.loopEnd;
        convert();
      } catch (e) { ctx.toast(`Cannot read ${f.name}: ${e.message}`); }
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "sample"); out.refresh(); });
    const loopS = number(0, { min: 0, oninput: (v) => { st.loopStart = v; convert(); } });
    const loopE = number(0, { min: 0, oninput: (v) => { st.loopEnd = v; convert(); } });
    const rateIn = number(st.rate, { min: 1000, max: 28867, oninput: (v) => { st.rate = v; convert(); } });
    const left = h("div", {},
      row(fileButton("Choose a sample…", ".8svx,.iff,.wav,audio/*", load)), info,
      section("Rate",
        row(checkbox(true, (v) => { st.useNote = v; convert(); }, "Plays at its own pitch on note")),
        field("Note", select(PT_NOTES.map((n, i) => [i, `${n} (period ${PT_PERIODS[i]})`]), st.note, (v) => { st.note = +v; convert(); })),
        field("Or rate (Hz)", rateIn),
        field("Video", select([["pal", "PAL (3546895 Hz)"], ["ntsc", "NTSC (3579545 Hz)"]], st.video, (v) => { st.video = v; convert(); })),
      ),
      section("Sample",
        row(checkbox(true, (v) => { st.normalize = v; convert(); }, "Normalize")),
        field("Gain", slider(1, { min: 0.1, max: 4, step: 0.05, oninput: (v) => { st.gain = v; convert(); }, format: (v) => v.toFixed(2) })),
        field("Loop start / end", loopS, loopE),
        h("div", { class: "t-dim" }, "In samples of the original file; end 0 means no loop. Loops are kept on even bytes."),
        field("Volume", slider(64, { min: 0, max: 64, oninput: (v) => { st.volume = v; out.refresh(); convert(); } })),
        field("Channel", select([0, 1, 2, 3], 0, (v) => { st.channel = +v; out.refresh(); })),
      ),
      section("Output",
        field("Label", labelIn),
        row(checkbox(true, (v) => { st.chip = v; out.refresh(); }, "Chip RAM section (section …,data_c)")),
        row(button("▶ Play", () => { if (st.conv) play(previewSamples(st.conv.data, st.conv.loopStart, st.conv.loopLen, outRate()), Math.round(outRate())); }),
          button("■ Stop", () => stop()),
          button("Add to project + insert", () => {
            if (!st.conv) { ctx.toast("Load a sample first"); return; }
            ctx.addFile(fileName(), new Uint8Array(st.conv.data.buffer));
            ctx.insert(sampleSource(ctx.target, params()));
            ctx.toast(`${fileName()} added to the project`);
          }, true),
          button("Download 8SVX", () => st.conv && download(`${st.label}.8svx`, write8SVX({ samples: st.conv.data, rate: Math.round(outRate()),
            oneShot: st.conv.loopLen ? st.conv.loopStart : st.conv.data.length, repeat: st.conv.loopLen, name: st.label, volume: st.volume / 64 })))),
      ),
    );
    root.append(dropTarget(split(left, h("div", {}, wave, regs, out)), load));
    return () => stop();
  },
});

register({
  id: "amiga-periods",
  name: "ProTracker period table",
  group: "Amiga sound",
  description: "AUDxPER values for C-1..B-3 (finetune 0), as dc.w",
  targets: TARGETS,
  open(ctx, root) {
    let label = "periods";
    const out = codeOutput(ctx, () => periodTableSource(ctx.target, label));
    const rows = PT_PERIODS.map((p, i) => [PT_NOTES[i], String(p), `${Math.round(PAULA_CLOCK.pal / p)} Hz`, `${Math.round(PAULA_CLOCK.ntsc / p)} Hz`]);
    root.append(split(h("div", {}, field("Label", text(label, (v) => { label = labelFrom(v || "periods"); out.refresh(); })),
      tableOf(["note", "period", "PAL rate", "NTSC rate"], rows)), out));
  },
});

// ===================================================================== MOD

register({
  id: "amiga-mod",
  name: "ProTracker MOD player",
  group: "Amiga sound",
  description: "Load a MOD, see its samples and patterns, play it, include it as a project file",
  targets: TARGETS,
  open(ctx, root) {
    const st = { mod: null, bytes: null, name: "song.mod", label: "song", chip: true, filter: true, ntsc: false, pos: 0 };
    const info = h("div", { class: "t-dim" }, "Drop a .mod file here, or choose one.");
    const samples = h("div", {});
    const pattern = h("pre", { class: "t-code", style: { maxHeight: "50vh" } });
    const posSel = select([], 0, (v) => { st.pos = +v; showPattern(); });
    const fileName = () => `${st.label}.mod`;
    const out = codeOutput(ctx, () => (st.mod ? modSource(ctx.target, { label: st.label, file: fileName(), mod: st.mod, chip: st.chip, size: st.bytes.length }) : "* load a module first"));
    const showPattern = () => {
      if (!st.mod) return;
      const p = st.mod.orders[st.pos];
      pattern.textContent = `position ${st.pos}, pattern ${p}\n` + patternText(st.mod, p);
    };
    const load = async (f) => {
      try {
        const bytes = await readBytes(f);
        const m = parseMOD(bytes);
        st.mod = m; st.bytes = bytes; st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label;
        info.textContent = `"${m.title}" (${m.tag}): ${m.channels} channels, ${m.songLength} positions, ${m.patterns.length} patterns, ${bytes.length} bytes`;
        samples.replaceChildren(tableOf(["#", "name", "length", "volume", "finetune", "loop"],
          m.samples.map((s, i) => [String(i + 1), s.name, String(s.length), String(s.volume), String(s.finetune), s.loopLen ? `${s.loopStart}+${s.loopLen}` : ""]).filter((r, i) => m.samples[i].length || m.samples[i].name)));
        posSel.replaceChildren(...Array.from({ length: m.songLength }, (_, i) => h("option", { value: String(i) }, `${i}: pattern ${m.orders[i]}`)));
        st.pos = 0; showPattern(); out.refresh();
      } catch (e) { ctx.toast(`Cannot read ${f.name}: ${e.message}`); }
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "song"); out.refresh(); });
    const playIt = () => {
      if (!st.mod) { ctx.toast("Load a module first"); return; }
      ctx.toast("Rendering…");
      setTimeout(() => {
        const r = renderMOD(st.mod, { rate: 32000, video: st.ntsc ? "ntsc" : "pal", filter: st.filter });
        play(r.samples, r.rate);
        ctx.toast(`Playing: ${Math.floor(r.seconds / 60)}:${String(Math.round(r.seconds % 60)).padStart(2, "0")}`);
      }, 20);
    };
    const left = h("div", {},
      row(fileButton("Choose a module…", ".mod,audio/x-mod,*/*", load)), info,
      row(button("▶ Play", playIt, true), button("■ Stop", () => stop()),
        checkbox(true, (v) => { st.filter = v; }, "A500 filter"), checkbox(false, (v) => { st.ntsc = v; }, "NTSC clock")),
      h("div", { class: "t-dim" }, "The preview mixes the channels in JS like Paula (no interpolation) with the main effects; the result is mono."),
      section("Samples", samples),
      section("Output",
        field("Label", labelIn),
        row(checkbox(true, (v) => { st.chip = v; out.refresh(); }, "Chip RAM section (section …,data_c)")),
        row(button("Add to project + insert", () => {
          if (!st.mod) { ctx.toast("Load a module first"); return; }
          ctx.addFile(fileName(), st.bytes); ctx.insert(modSource(ctx.target, { label: st.label, file: fileName(), mod: st.mod, chip: st.chip, size: st.bytes.length }));
          ctx.toast(`${fileName()} added to the project`);
        }, true)),
      ),
    );
    root.append(dropTarget(split(left, h("div", {}, field("Position", posSel), pattern, out)), load));
    return () => stop();
  },
});

// ===================================================================== hunk viewer

register({
  id: "amiga-hunks",
  name: "Hunk viewer",
  group: "Amiga executables",
  description: "The AmigaOS executable's hunks: types, sizes, memory (chip/fast/any), relocations, symbols",
  targets: ["amiga"],
  open(ctx, root) {
    const view = h("div", {});
    const show = (bytes, what) => {
      let p;
      try { p = parseHunks(bytes); } catch (e) { view.replaceChildren(h("div", { class: "t-dim" }, `${what}: ${e.message}`)); return; }
      const parts = [h("div", { class: "t-dim" }, `${what}: ${bytes.length} bytes, hunks ${p.first}..${p.last}${p.libs.length ? `, resident libraries ${p.libs.join(", ")}` : ""}`)];
      parts.push(tableOf(["hunk", "type", "memory", "size", "allocated", "relocations", "symbols"], p.hunks.map((hk) => [
        String(hk.index), hk.type.toUpperCase() + (hk.name ? ` (${hk.name})` : ""), hk.mem, `${hk.size} bytes`, `${hk.allocSize} bytes`,
        String(hk.relocs.reduce((n, r) => n + r.offsets.length, 0)), String(hk.symbols.length)])));
      for (const hk of p.hunks) {
        const lines = [];
        for (const r of hk.relocs) {
          lines.push(`${r.kind} → hunk ${r.target}: ${r.offsets.length} address${r.offsets.length > 1 ? "es" : ""}`);
          for (const o of r.offsets.slice(0, 200)) {
            const v = longAt(hk, o);
            lines.push(`  at ${hex(o, 6)}: hunk ${r.target} + ${v === null ? "?" : hex(v, 8)}`);
          }
          if (r.offsets.length > 200) lines.push(`  … ${r.offsets.length - 200} more`);
        }
        for (const s of hk.symbols) lines.push(`symbol ${s.name} = ${hex(s.value, 8)}`);
        if (hk.debug) lines.push(`HUNK_DEBUG: ${hk.debug} bytes`);
        if (hk.data) {
          const d = hk.data.subarray(0, 128);
          for (let i = 0; i < d.length; i += 16) lines.push(`${hex(i, 4)}  ${Array.from(d.subarray(i, i + 16), (b) => b.toString(16).padStart(2, "0")).join(" ")}`);
          if (hk.data.length > 128) lines.push(`… ${hk.data.length - 128} more bytes`);
        }
        parts.push(section(`Hunk ${hk.index}: ${hk.type.toUpperCase()}, ${hk.mem} memory, ${hk.size} bytes`, h("pre", { class: "t-code" }, lines.join("\n") || "(empty)")));
      }
      for (const w of p.warnings) parts.push(h("div", { class: "t-dim" }, "⚠ " + w));
      parts.push(h("div", { class: "t-dim" }, "MEMF bits in the header: $40000000 chip, $80000000 fast, none: any memory. Each RELOC32 entry is an offset in this hunk holding a long to which the loader adds the target hunk's address."));
      view.replaceChildren(...parts);
    };
    const assembleNow = () => {
      const r = ctx.assemble();
      if (!r || !r.ok) { view.replaceChildren(h("div", { class: "t-dim" }, `The source does not assemble (${r && r.diagnostics ? r.diagnostics.length : "?"} errors).`)); return; }
      show(r.bytes, "the current source");
    };
    const load = async (f) => show(await readBytes(f), f.name);
    root.append(dropTarget(h("div", {}, row(button("Assemble the current source", assembleNow, true), fileButton("Open an executable…", "*/*", load)), view), load));
    assembleNow();
  },
});
