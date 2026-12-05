// Saturn tools: VDP2 scroll screen assets, the VRAM cycle pattern calculator, VDP1 command
// tables, SCSP slots and the IP.BIN header. The hardware work lives in saturn/*.js (no DOM);
// this module builds the windows and writes the SH-2 source.
import { register, syntax, labelFrom } from "./core.js";
import { h, field, row, section, button, select, number, checkbox, text, fileButton, dropTarget, pixelCanvas, codeOutput, split, readBytes, cssColor } from "./ui.js";
import { loadImage, quantize, COLOR_FORMATS } from "./image.js";
import { play, stop, decodeFile, parseWav, resample, noteName, noteFreq } from "./audio.js";
import { BITMAP_SIZES, cramBytes, cramColors, bitmapBytes, bitmapRegisters, cellData, cellRegisters, renderCells, banksSpanned, PLANE_PAGES } from "./saturn/vdp2.js";
import { CODES, BANKS, COLORS, solve, validate, slotsFromRegisters, banksOf, cgWindow, ramctlSplit } from "./saturn/cycles.js";
import { VDP1_COMMANDS, COLOR_MODES, COLOR_CALC, SPRITE_KINDS, newCommand, commandTable, commandCorners, rgb15 } from "./saturn/vdp1.js";
import { SLOT_FIELDS, newSlot, slotWords, slotRate, pitchFor, envelopeAt, renderSlot, soundRamBytes, octave } from "./saturn/scsp.js";

export * from "./saturn/vdp2.js";
export * from "./saturn/cycles.js";
export * from "./saturn/vdp1.js";
export * from "./saturn/scsp.js";

const TARGETS = ["saturn"];             // the sources use the saturn platform's register symbols
const hx = (n, d = 4) => "0x" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");
const toImageData = (img) => new ImageData(new Uint8ClampedArray(img.data), img.width, img.height);
const pad = (s, n) => (s.length >= n ? s + " " : s + " ".repeat(n - s.length));

// (register, value) pairs ending in 0, as the logo demo's vdp2_setup, and the loop that writes them
function regTable(label, regs) {
  const out = [`        .align  2`, `${label}:`];
  for (const [r, v, c] of regs) out.push(pad(`        .long   ${r}, ${hx(v)}`, 40) + (c ? `! ${c}` : ""));
  out.push("        .long   0");
  return out.join("\n");
}
const regLoop = (label) => [
  `        mov.l   #${label},r1`,
  `1:      mov.l   @r1+,r2         ! a register, 0 at the end`,
  `        tst     r2,r2`,
  `        bt      2f`,
  `        mov.l   @r1+,r0`,
  `        bra     1b`,
  `        mov.w   r0,@r2`,
  `2:`,
].join("\n");
// copies count units of size (2 or 4 bytes) from src to dst
const copyLoop = (src, dst, bytes, size, what) => [
  `        mov.l   #${src},r1      ! ${what}`,
  `        mov.l   #${dst},r2`,
  `        mov.l   #${Math.ceil(bytes / size)},r3`,
  `3:      mov.${size === 4 ? "l" : "w"}   @r1+,r0`,
  `        mov.${size === 4 ? "l" : "w"}   r0,@r2`,
  `        dt      r3`,
  `        bf/s    3b`,
  `        add     #${size},r2`,
].join("\n");

// ========================================================================= VDP2 assets

/**
 * Converts an image for the VDP2. st: { mode: "bitmap"|"cells", layer, colors, size (bitmap),
 * address (bitmap), charSize, pnWords, cnsm, plane, charAddr, mapAddr, palette, craMode,
 * dither, flips, transparent }. Returns { data files {name: bytes}, cram, regs, preview, info }.
 */
export function convertVdp2(img, st) {
  const out = { files: {}, regs: [], cram: null, palette: null, errors: [] };
  const rgb = st.mode === "bitmap" && st.colors === 32768;
  let q = null;
  if (!rgb) {
    let alpha = false;
    for (let i = 3; i < img.data.length; i += 4) if (img.data[i] < 128) { alpha = true; break; }
    // colours snap to RGB 5:5:5 in colour RAM modes 0 and 1; mode 2 keeps 8 bits a channel
    q = quantize(img, st.colors, { dither: st.dither || "none", transparentIndex: alpha || st.transparent ? 0 : -1, snap: st.craMode === 2 ? (c) => c : (c) => COLOR_FORMATS.bgr555.snap(c) });
    while (q.palette.length < st.colors) q.palette.push([0, 0, 0]);
    out.palette = q.palette;
    out.cram = cramBytes(q.palette, st.craMode);
    const first = st.colors === 16 && st.mode === "cells" ? st.palette * 16 : st.palette * 256;
    if (first + st.colors > cramColors(st.craMode)) out.errors.push(`the palette (colours ${first}-${first + st.colors - 1}) does not fit colour RAM mode ${st.craMode} (${cramColors(st.craMode)} colours)`);
    out.cramAt = first * (st.craMode === 2 ? 4 : 2);
  }
  if (st.mode === "bitmap") {
    out.data = bitmapBytes({ width: img.width, height: img.height, indices: q && q.indices, rgba: img.data, colors: st.colors, size: st.size });
    if (st.address + out.data.length > 0x80000) out.errors.push("the bitmap runs past the end of VRAM (512 KB)");
    out.regs = bitmapRegisters({ layer: st.layer, colors: st.colors, size: st.size, address: st.address, palette: st.palette, craMode: st.craMode, transparent: st.transparent });
    out.banks = banksSpanned(st.address, out.data.length);
    const [bw, bh] = BITMAP_SIZES[st.size];
    const prev = { width: bw, height: bh, data: new Uint8ClampedArray(bw * bh * 4) };
    for (let y = 0; y < img.height; y++) for (let x = 0; x < img.width; x++) {
      const i = y * img.width + x, d = (y * bw + x) * 4;
      const c = rgb ? COLOR_FORMATS.bgr555.snap([img.data[i * 4], img.data[i * 4 + 1], img.data[i * 4 + 2]]) : q.palette[q.indices[i]];
      prev.data.set([c[0], c[1], c[2], (rgb ? img.data[i * 4 + 3] >= 128 : q.indices[i] !== 0 || !st.transparent) ? 255 : 0], d);
    }
    out.preview = prev;
    out.info = `${bw}x${bh} bitmap, ${out.data.length} bytes at VRAM ${hx(st.address, 5)} (${out.banks.join(", ")})`;
  } else {
    const c = cellData({ width: img.width, height: img.height, indices: q.indices, colors: st.colors, charSize: st.charSize, pnWords: st.pnWords, cnsm: st.cnsm, charAddr: st.charAddr, palette: st.palette, plane: st.plane, flips: st.flips });
    out.errors.push(...c.errors);
    out.chars = c.chars; out.map = c.map;
    if (st.mapAddr < st.charAddr + c.chars.length && st.charAddr < st.mapAddr + c.map.length) out.errors.push("the characters and the map overlap in VRAM");
    if (st.mapAddr + c.map.length > 0x80000) out.errors.push("the map runs past the end of VRAM");
    out.regs = cellRegisters({ layer: st.layer, colors: st.colors, charSize: st.charSize, pnWords: st.pnWords, cnsm: st.cnsm, plane: st.plane, mapAddr: st.mapAddr, pncn: c.pncn, craMode: st.craMode, transparent: st.transparent });
    out.banks = banksSpanned(st.charAddr, c.chars.length);
    out.pnBanks = banksSpanned(st.mapAddr, c.map.length);
    out.preview = renderCells({ ...c, charSize: st.charSize, colors: st.colors, pnWords: st.pnWords, cnsm: st.cnsm, charAddr: st.charAddr }, q.palette);
    out.info = `${c.charCount} characters (${c.chars.length} bytes at ${hx(st.charAddr, 5)}, ${out.banks.join(", ")}), a ${c.cols}x${c.rows} map (${c.map.length} bytes at ${hx(st.mapAddr, 5)}, ${out.pnBanks.join(", ")})`;
    out.cell = c;
  }
  out.regs.push(["CRAOFA", 0, "colour RAM offsets 0"]);
  return out;
}

/** The SH-2 source for converted VDP2 data: register table, setup routine, data. */
export function vdp2Source(target, st, conv, label) {
  const s = syntax(target);
  const out = [];
  const L = label;
  const files = vdp2Files(st, conv, label);
  out.push(s.comment(`${L}: NBG${st.layer} ${st.mode === "bitmap" ? "bitmap" : "cells"}: ${conv.info}.`));
  out.push(s.comment(`VRAM reads it needs (set them with the VRAM cycle pattern calculator): ${cycleHint(st, conv)}`));
  out.push(s.comment(`Call ${L}_setup with the display off (TVMD = 0): it sets the registers, copies the data\nto the VRAM and the colours to the colour RAM.`));
  out.push(`${L}_setup:`);
  out.push(regLoop(`${L}_regs`));
  if (st.mode === "bitmap") out.push(copyLoop(`${L}_bitmap`, `VDP2_VRAM + ${hx(st.address, 5)}`, conv.data.length, 4, "the bitmap"));
  else {
    out.push(copyLoop(`${L}_chars`, `VDP2_VRAM + ${hx(st.charAddr, 5)}`, conv.chars.length, 4, "the characters"));
    out.push(copyLoop(`${L}_map`, `VDP2_VRAM + ${hx(st.mapAddr, 5)}`, conv.map.length, 4, "the pattern names"));
  }
  if (conv.cram) out.push(copyLoop(`${L}_colors`, `VDP2_CRAM + ${hx(conv.cramAt, 4)}`, conv.cram.length, 2, "the colours"));
  out.push("        rts\n        nop\n        .pool");
  out.push("");
  out.push(regTable(`${L}_regs`, conv.regs));
  if (conv.cram) {
    out.push(s.comment(`colour RAM mode ${st.craMode}: ${st.craMode === 2 ? "0x00BBGGRR longwords" : "0BBBBBGGGGGRRRRR words"}`));
    out.push(st.craMode === 2 ? s.longs(`${L}_colors`, Array.from({ length: conv.cram.length / 4 }, (_, i) => (conv.cram[i * 4 + 1] << 16) | (conv.cram[i * 4 + 2] << 8) | conv.cram[i * 4 + 3]))
      : s.words(`${L}_colors`, Array.from({ length: conv.cram.length / 2 }, (_, i) => (conv.cram[i * 2] << 8) | conv.cram[i * 2 + 1])));
  }
  out.push("        .align  2");
  for (const [lab, name] of Object.entries(files.labels)) out.push(s.incbin(lab, name));
  return out.join("\n") + "\n";
}

/** The project files of a conversion: { files: { name: bytes }, labels: { label: name } }. */
export function vdp2Files(st, conv, label) {
  if (st.mode === "bitmap") return { files: { [`${label}.bmp.bin`]: conv.data }, labels: { [`${label}_bitmap`]: `${label}.bmp.bin` } };
  return { files: { [`${label}.chr`]: conv.chars, [`${label}.map`]: conv.map }, labels: { [`${label}_chars`]: `${label}.chr`, [`${label}_map`]: `${label}.map` } };
}

function cycleHint(st, conv) {
  const red = 1;
  const cg = { 16: 1, 256: 2, 2048: 4, 32768: 4, 16777216: 8 }[st.colors] * red;
  const parts = [`${cg} N${st.layer}CG in ${conv.banks.join(" and ")}`];
  if (st.mode === "cells") parts.push(`1 N${st.layer}PN in ${conv.pnBanks.join(" and ")}`);
  return parts.join(", ");
}

register({
  id: "sat-vdp2",
  name: "VDP2 bitmaps and cells",
  group: "Saturn graphics",
  description: "Images to VDP2 bitmaps (4/8bpp, RGB) or cells with pattern names, colour RAM and the register setup",
  targets: TARGETS,
  open(ctx, root) {
    const st = {
      mode: "bitmap", layer: 0, colors: 256, size: "512x256", address: 0, charSize: 1, pnWords: 1, cnsm: 0, plane: "1x1",
      charAddr: 0, mapAddr: 0x40000, palette: 0, craMode: 0, dither: "none", flips: true, transparent: true, label: "picture",
    };
    let img = null, conv = null;
    const info = h("div", { class: "t-dim" }, "Drop an image here or choose one.");
    const prev = pixelCanvas(8, 8, 1);
    const out = codeOutput(ctx, () => (conv ? vdp2Source(ctx.target, st, conv, st.label) : "! load an image first"));
    const update = () => {
      if (!img) return;
      try {
        conv = convertVdp2(img, st);
        prev.setSize(conv.preview.width, conv.preview.height, conv.preview.width > 600 ? 0.5 : 1);
        prev.put(toImageData(conv.preview));
        info.textContent = conv.info + (conv.errors.length ? "  Problems: " + conv.errors.join("; ") : "");
      } catch (e) { conv = null; info.textContent = e.message; }
      out.refresh();
    };
    const load = async (f) => {
      try {
        const im = await loadImage(f);
        img = { width: im.width, height: im.height, data: im.data };
        st.label = labelFrom(f.name); label.value = st.label;
        update();
      } catch (e) { info.textContent = e.message; }
    };
    const set = (k, conv2 = (v) => v) => (v) => { st[k] = conv2(v); update(); };
    const label = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const addr = (k) => text(hx(st[k], 5), (v) => { const n = parseInt(v, 16); if (!isNaN(n)) { st[k] = n; update(); } }, { size: 8 });
    const bitmapBox = section("Bitmap (NBG0 / NBG1)",
      field("Size", select(Object.keys(BITMAP_SIZES), st.size, set("size"))),
      field("VRAM address (hex)", select([[0, "0x00000 (A0)"], [0x20000, "0x20000 (A1)"], [0x40000, "0x40000 (B0)"], [0x60000, "0x60000 (B1)"]], 0, set("address", Number))),
      h("div", { class: "t-dim" }, "A bitmap starts on a 0x20000 boundary (MPOFN). 512x256 at 8bpp fills one 128 KB bank; RGB dots are 16-bit with bit 15 set where opaque."),
    );
    const cellBox = section("Cells",
      field("Character size", select([[1, "1x1 cell (8x8)"], [2, "2x2 cells (16x16)"]], 1, set("charSize", Number))),
      field("Pattern names", select([[1, "one word"], [2, "two words"]], 1, set("pnWords", Number))),
      field("Character numbers", select([[0, "CNSM 0: 10 bits + flips"], [1, "CNSM 1: 12 bits, no flips"]], 0, set("cnsm", Number))),
      field("Plane", select(Object.keys(PLANE_PAGES).map((k) => [k, `${k} page${k === "1x1" ? "" : "s"}`]), st.plane, set("plane"))),
      field("Characters at (hex)", addr("charAddr")),
      field("Map at (hex)", addr("mapAddr")),
      checkbox(st.flips, set("flips"), "Reuse flipped characters"),
      h("div", { class: "t-dim" }, "A page is 64x64 cells (32x32 2x2 characters); its names take 0x2000 bytes with one word and 1x1 cells. The map must start on a page (and plane) boundary. Character numbers count 32-byte units; one-word names take their top bits from PNCN's supplement."),
    );
    const left = h("div", {},
      row(fileButton("Choose an image…", "image/*", load)),
      info,
      section("Screen",
        field("Layer", select([[0, "NBG0"], [1, "NBG1"], [2, "NBG2"], [3, "NBG3"]], 0, set("layer", Number))),
        field("Format", select([["bitmap", "bitmap"], ["cells", "cells"]], st.mode, (v) => { st.mode = v; bitmapBox.hidden = v !== "bitmap"; cellBox.hidden = v === "bitmap"; update(); })),
        field("Colours", select([[16, "16 (4bpp)"], [256, "256 (8bpp)"], [32768, "32768 (RGB 5:5:5, bitmap)"]], st.colors, set("colors", Number))),
        field("Colour RAM", select([[0, "mode 0: 1024 x RGB 5:5:5"], [1, "mode 1: 2048 x RGB 5:5:5"], [2, "mode 2: 1024 x RGB 8:8:8"]], 0, set("craMode", Number))),
        field("Palette", number(0, { min: 0, max: 127, oninput: set("palette") })),
        h("div", { class: "t-dim" }, "Palette: bitmaps and 256-colour cells count in 256 colours (0-7), 16-colour cells in 16 colours (0-127)."),
        field("Dither", select([["none", "none"], ["floyd", "Floyd-Steinberg"], ["ordered", "ordered"]], st.dither, set("dither"))),
        checkbox(st.transparent, set("transparent"), "Colour 0 transparent"),
      ),
      bitmapBox, cellBox,
      section("Output",
        field("Label", label),
        row(button("Add to the project + insert", () => {
          if (!conv) { ctx.toast("Load an image first"); return; }
          const f = vdp2Files(st, conv, st.label);
          for (const [n, b] of Object.entries(f.files)) ctx.addFile(n, b);
          ctx.insert(vdp2Source(ctx.target, st, conv, st.label));
          ctx.toast(`${Object.keys(f.files).join(", ")} added to the project`);
        }, true)),
      ),
    );
    cellBox.hidden = true;
    root.append(dropTarget(split(left, h("div", {}, h("div", { class: "t-scroll" }, prev), out)), load));
  },
});

// =================================================================== VRAM cycle patterns

/** The demo's configuration: two 256-colour bitmaps, NBG0 in VRAM-A and NBG1 in VRAM-B. */
export function demoCycleConfig() {
  return {
    hires: false, splitA: false, splitB: false, cpuA: false, cpuB: false,
    layers: [
      { on: true, bitmap: true, colors: 256, reduction: 1, charSize: 1, cgBanks: ["A0"], pnBank: "A0" },
      { on: true, bitmap: true, colors: 256, reduction: 1, charSize: 1, cgBanks: ["B0"], pnBank: "B0" },
      { on: false, bitmap: false, colors: 16, reduction: 1, charSize: 1, cgBanks: ["A0"], pnBank: "A0" },
      { on: false, bitmap: false, colors: 16, reduction: 1, charSize: 1, cgBanks: ["B0"], pnBank: "B0" },
    ],
  };
}

/** A grid of the slots and an explanation of each access. */
export function explainCycles(cfg, res) {
  const n = cfg.hires ? 4 : 8;
  const lines = [];
  const banks = banksOf(cfg);
  lines.push("bank   " + [...Array(n).keys()].map((t) => pad("T" + t, 5)).join(""));
  for (const b of banks) {
    const nm = b[1] === "0" && !(b[0] === "A" ? cfg.splitA : cfg.splitB) ? b[0] + " " : b;
    lines.push(pad(nm, 7) + res.slots[b].slice(0, n).map((c) => pad(CODES[c] || "?", 5)).join(""));
  }
  lines.push("");
  lines.push("Why:");
  for (const note of res.notes) lines.push("  " + note);
  cfg.layers.forEach((l, k) => {
    if (!l.on || l.bitmap) return;
    const pr = [].concat(l.pnBank)[0];
    const b = pr.length === 1 ? pr + "0" : pr;
    const pn = res.slots[b] ? res.slots[b].map((c, t) => (c === k && t < n ? t : -1)).filter((t) => t >= 0) : [];
    for (const p of pn) lines.push(`  NBG${k}: pattern names read at T${p}, so its character reads may be at ${cgWindow(p, cfg.hires, l.charSize).map((t) => "T" + t).join(" ")}`);
  });
  lines.push("");
  lines.push("Rules (VDP2 manual 3.3):");
  lines.push("  - character (bitmap) reads a cycle: 16 colours 1, 256 colours 2, 2048 and 32768 colours 4, 16.7M 8;");
  lines.push("    reduction to 1/2 doubles them (16 and 256 colours only), to 1/4 quadruples them (16 colours only).");
  lines.push("    Every bank that holds part of a layer's characters or bitmap needs all of its reads.");
  lines.push("  - pattern name reads: 1 a cycle (2 at 1/2, 4 at 1/4). Bitmaps have none.");
  lines.push("  - a character read must be in the window after its layer's pattern name read (table 3.4):");
  lines.push("    PN at T0: T0-T2,T4-T7  T1: T0-T3,T5-T7  T2: T0-T3,T6,T7  T3: T0-T3,T7  T4: T0-T3  T5: T1-T3  T6: T2,T3  T7: T3");
  lines.push("    (high resolution has only T0-T3; with 1x1 cells T0: T0-T2  T1: T1-T3  T2: T0,T2,T3  T3: T0,T1,T3).");
  lines.push("  - vertical cell scroll reads: NBG0 at T0 or T1, NBG1 at T0-T2, both in one bank, NBG0's first.");
  lines.push("  - unused slots must be \"no access\" (F). With VRAM split, CPU access needs the same slots in both");
  lines.push("    banks and a \"no access\" in both just before them; unsplit, CPU and no access behave the same.");
  lines.push("  - unsplit banks use only their 0 registers (CYCA0, CYCB0); CYCA1/CYCB1 are ignored.");
  if (res.errors.length) { lines.push(""); lines.push("Problems:"); for (const e of res.errors) lines.push("  " + e); }
  return lines.join("\n");
}

/** The cycle pattern as (register, value) pairs in the demo's table format, and RAMCTL's split bits. */
export function cycleSource(target, cfg, res) {
  const s = syntax(target);
  const r = res.regs;
  const used = (b) => banksOf(cfg).includes(b);
  const desc = (b) => res.slots[b].slice(0, cfg.hires ? 4 : 8).map((c) => CODES[c]).join(" ");
  const lines = [s.comment(`VDP2 VRAM cycle patterns (RAMCTL bits 9-8 = ${hx(ramctlSplit(cfg) >> 8, 1)}: VRAM-A ${cfg.splitA ? "split" : "whole"}, VRAM-B ${cfg.splitB ? "split" : "whole"})`)];
  for (const b of BANKS) {
    for (const half of ["L", "U"]) {
      const reg = `CYC${b}${half}`;
      lines.push(pad(`        .long   ${reg}, ${hx(r[reg])}`, 40) + (half === "L" ? `! ${used(b) ? desc(b) : "not used"}` : ""));
    }
  }
  return lines.join("\n") + "\n";
}

register({
  id: "sat-cycles",
  name: "VRAM cycle pattern calculator",
  group: "Saturn graphics",
  description: "Works out CYCA0L..CYCB1U for the layers shown, and explains the VDP2's timing rules",
  targets: TARGETS,
  open(ctx, root) {
    let cfg = demoCycleConfig();
    let res = solve(cfg);
    const pre = h("pre", { class: "t-code" });
    const out = codeOutput(ctx, () => cycleSource(ctx.target, cfg, res));
    const checkIn = text("", () => {}, { placeholder: "44FF FFFF FFFF FFFF 55FF FFFF FFFF FFFF", size: 44 });
    const checkOut = h("pre", { class: "t-code" }, "");
    const update = () => {
      res = solve(cfg);
      pre.textContent = (res.ok ? "A valid pattern:\n" : "No valid pattern:\n") + explainCycles(cfg, res);
      out.refresh();
    };
    const layersBox = h("div", {});
    const bankChoices = () => banksOf(cfg).map((b) => [b, b[1] === "0" && !(b[0] === "A" ? cfg.splitA : cfg.splitB) ? `VRAM-${b[0]}` : b]);
    const buildLayers = () => {
      layersBox.replaceChildren(...cfg.layers.map((l, k) => {
        const fix = (b) => (banksOf(cfg).includes(b) ? b : b[0] + "0");
        l.pnBank = fix([].concat(l.pnBank)[0]); l.cgBanks = [...new Set(l.cgBanks.map(fix))]; l.vcsBank = fix(l.vcsBank || "A0");
        const cg = h("span", {}, ...bankChoices().map(([b, nm]) => checkbox(l.cgBanks.includes(b), (v) => { l.cgBanks = v ? [...l.cgBanks, b] : l.cgBanks.filter((x) => x !== b); update(); }, nm)));
        return section(`NBG${k}`,
          row(checkbox(l.on, (v) => { l.on = v; update(); }, "shown"), k < 2 ? checkbox(l.bitmap, (v) => { l.bitmap = v; update(); }, "bitmap") : null,
            k < 2 ? checkbox(!!l.vcs, (v) => { l.vcs = v; update(); }, "vertical cell scroll") : null),
          field("Colours", select(COLORS.filter((c) => (k >= 2 ? c <= 256 : k === 1 ? c <= 32768 : true)).map((c) => [c, c === 16777216 ? "16.7M (RGB 24)" : c === 32768 ? "32768 (RGB 15)" : String(c)]), l.colors, (v) => { l.colors = Number(v); update(); }),
            k < 2 ? select([[1, "x1"], [2, "x1/2"], [4, "x1/4"]], l.reduction, (v) => { l.reduction = Number(v); update(); }) : null,
            select([[1, "1x1 cells"], [2, "2x2 cells"]], l.charSize, (v) => { l.charSize = Number(v); update(); })),
          field("Characters / bitmap in", cg),
          field("Pattern names in", select(bankChoices(), l.pnBank, (v) => { l.pnBank = v; update(); })),
          k < 2 ? field("Cell scroll table in", select(bankChoices(), l.vcsBank, (v) => { l.vcsBank = v; update(); })) : null,
        );
      }));
    };
    const left = h("div", {},
      section("VRAM",
        field("TV mode", select([[0, "normal (320/352 wide): T0-T7"], [1, "high resolution (640/704): T0-T3"]], 0, (v) => { cfg.hires = v === "1"; update(); })),
        row(checkbox(cfg.splitA, (v) => { cfg.splitA = v; buildLayers(); update(); }, "split VRAM-A (A0/A1)"), checkbox(cfg.splitB, (v) => { cfg.splitB = v; buildLayers(); update(); }, "split VRAM-B (B0/B1)")),
        row(checkbox(cfg.cpuA, (v) => { cfg.cpuA = v; update(); }, "CPU access to VRAM-A while displaying"), checkbox(cfg.cpuB, (v) => { cfg.cpuB = v; update(); }, "to VRAM-B")),
        row(button("The logo demo's setup", () => { cfg = demoCycleConfig(); buildLayers(); update(); })),
      ),
      layersBox,
      section("Check existing values",
        h("div", { class: "t-dim" }, "Eight hex words: CYCA0L CYCA0U CYCA1L CYCA1U CYCB0L CYCB0U CYCB1L CYCB1U, checked against the layers above."),
        checkIn,
        button("Check", () => {
          const v = checkIn.value.trim().split(/[\s,]+/).map((x) => parseInt(x.replace(/^0x/i, ""), 16));
          if (v.length !== 8 || v.some(isNaN)) { checkOut.textContent = "eight hex values, please"; return; }
          const regs = {};
          ["CYCA0L", "CYCA0U", "CYCA1L", "CYCA1U", "CYCB0L", "CYCB0U", "CYCB1L", "CYCB1U"].forEach((r, i) => { regs[r] = v[i]; });
          const slots = slotsFromRegisters(regs);
          const p = validate(cfg, slots);
          checkOut.textContent = explainCycles(cfg, { slots, notes: [], errors: p }).split("\nWhy:")[0] + "\n" + (p.length ? p.join("\n") : "These values are valid for the layers above.");
        }),
        checkOut,
      ),
    );
    buildLayers();
    root.append(split(left, h("div", {}, pre, out)));
    update();
  },
});

// ===================================================================== VDP1 commands

/** The SH-2 source of a VDP1 command table: .word data, and the copy and start routine. */
export function vdp1Source(target, cmds, { label = "vdp1_list" } = {}) {
  const s = syntax(target);
  const t = commandTable(cmds);
  const out = [];
  out.push(s.comment(`${label}: ${t.commands} VDP1 commands of 32 bytes` + (t.words.length > t.commands * 16 ? `, then ${(t.words.length - t.commands * 16) / 4} gouraud table(s)` : "") + ", for VDP1 VRAM address 0."));
  out.push(s.comment(`${label}_setup copies the table to VDP1_VRAM and starts plotting a frame at every frame change\n(PTMR = 2), clearing a 320x224 frame buffer. The VDP2 shows the sprites with a priority above 0\nin PRISA (e.g. 0x0707) and, for RGB sprites, SPCTL bit 5 (SPCLMD) set.`));
  out.push(`${label}_setup:`);
  out.push(copyLoop(label, "VDP1_VRAM", t.words.length * 2, 2, "the command table"));
  out.push(regLoop(`${label}_regs`));
  out.push("        rts\n        nop\n        .pool\n");
  out.push(regTable(`${label}_regs`, [["TVMR", 0, "16-bit frame buffer, no rotation"], ["FBCR", 0, "frame buffers change every field"], ["EWDR", 0, "erase to 0"], ["EWLR", 0, "erase from 0,0"], ["EWRR", 0x50DF, "to 319,223"], ["PTMR", 2, "plot at every frame change"]]));
  out.push("        .align  2");
  out.push(`${label}:`);
  t.list.forEach((c, i) => {
    const w = t.words.slice(i * 16, i * 16 + 16);
    const k = VDP1_COMMANDS[c.kind];
    let desc = k.name;
    if (c.kind !== "end") desc += " " + k.points.map((p) => `${p}=${c.pts[p].join(",")}`).join(" ");
    out.push(s.data(w, { size: 2, perLine: 8, comment: desc }));
  });
  if (t.words.length > t.commands * 16) {
    out.push(s.comment("gouraud tables: a colour a vertex, 16 per channel = unchanged"));
    out.push(s.data(t.words.slice(t.commands * 16), { size: 2, perLine: 4 }));
  }
  out.push(`${label}_end:`);
  return out.join("\n") + "\n";
}

register({
  id: "sat-vdp1",
  name: "VDP1 command table builder",
  group: "Saturn graphics",
  description: "Sprites, polygons, lines and clipping as 32-byte VDP1 commands, with gouraud tables and a preview",
  targets: TARGETS,
  open(ctx, root) {
    const st = { cmds: [newCommand("sysclip"), newCommand("local"), { ...newCommand("polygon"), color: [255, 64, 32], ccalc: 4, gouraud: [[31, 16, 16], [16, 31, 16], [16, 16, 31], [8, 8, 8]] }, { ...newCommand("line"), color: [64, 255, 64] }], sel: 2, label: "vdp1_list" };
    const cv = pixelCanvas(320, 224, 2);
    const out = codeOutput(ctx, () => vdp1Source(ctx.target, st.cmds, { label: st.label }));
    const listBox = h("div", {}), editBox = h("div", {});
    const draw = () => {
      const g = cv.ctx;
      g.fillStyle = "#000"; g.fillRect(0, 0, 320, 224);
      let origin = [0, 0], clip = [0, 0, 319, 223];
      st.cmds.forEach((c, i) => {
        if (c.kind === "local") { origin = c.pts.A.slice(); return; }
        if (c.kind === "sysclip") { clip = [0, 0, c.pts.C[0], c.pts.C[1]]; return; }
        if (c.kind === "userclip") { g.strokeStyle = "#555"; g.setLineDash([3, 3]); g.strokeRect(c.pts.A[0] + 0.5, c.pts.A[1] + 0.5, c.pts.C[0] - c.pts.A[0], c.pts.C[1] - c.pts.A[1]); g.setLineDash([]); return; }
        const pts = commandCorners(c, origin);
        if (!pts.length) return;
        g.save();
        g.beginPath(); g.rect(clip[0], clip[1], clip[2] + 1, clip[3] + 1); g.clip();
        const col = SPRITE_KINDS.includes(c.kind) ? [200, 200, 200] : c.color;
        g.globalAlpha = (c.ccalc & 3) === 3 ? 0.5 : 1;
        const fill = (c.ccalc & 3) === 2 ? col.map((v) => v >> 1) : col;
        if (c.kind === "line" || c.kind === "polyline") {
          g.strokeStyle = cssColor(fill); g.beginPath();
          pts.forEach(([x, y], j) => (j ? g.lineTo(x + 0.5, y + 0.5) : g.moveTo(x + 0.5, y + 0.5)));
          if (c.kind === "polyline") g.closePath();
          g.stroke();
        } else {
          if ((c.ccalc & 4) && c.kind !== "line") {
            // gouraud: colour each corner (offsets around 16), blended with a gradient approximation
            const cc = c.gouraud.map((gg) => fill.map((v, k) => Math.max(0, Math.min(255, v + (gg[k] - 16) * 8))));
            const grad = g.createLinearGradient(pts[0][0], pts[0][1], pts[2][0], pts[2][1]);
            grad.addColorStop(0, cssColor(cc[0])); grad.addColorStop(1, cssColor(cc[2]));
            g.fillStyle = grad;
          } else g.fillStyle = SPRITE_KINDS.includes(c.kind) ? "#888" : cssColor(fill);
          g.beginPath(); pts.forEach(([x, y], j) => (j ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); g.fill();
          if (SPRITE_KINDS.includes(c.kind)) { g.strokeStyle = "#fff"; g.stroke(); g.fillStyle = "#fff"; g.font = "9px monospace"; g.fillText(`spr ${hx(c.srcAddr, 5)}`, pts[0][0] + 2, pts[0][1] + 10); }
        }
        if (i === st.sel) { g.strokeStyle = "#ff0"; g.setLineDash([2, 2]); g.beginPath(); pts.forEach(([x, y], j) => (j ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); g.stroke(); }
        g.restore();
      });
    };
    const refresh = () => { draw(); out.refresh(); };
    const buildList = () => {
      listBox.replaceChildren(
        select(st.cmds.map((c, i) => [i, `${i}: ${VDP1_COMMANDS[c.kind].name}`]), st.sel, (v) => { st.sel = Number(v); buildEdit(); refresh(); }),
        row(
          select(Object.entries(VDP1_COMMANDS).filter(([k]) => k !== "end").map(([k, v]) => [k, v.name]), "polygon", (v) => { st.cmds.splice(st.sel + 1, 0, newCommand(v)); st.sel++; buildList(); buildEdit(); refresh(); }),
          button("Remove", () => { if (st.cmds.length) { st.cmds.splice(st.sel, 1); st.sel = Math.max(0, st.sel - 1); buildList(); buildEdit(); refresh(); } }),
          button("Up", () => { if (st.sel > 0) { [st.cmds[st.sel - 1], st.cmds[st.sel]] = [st.cmds[st.sel], st.cmds[st.sel - 1]]; st.sel--; buildList(); refresh(); } }),
          button("Down", () => { if (st.sel + 1 < st.cmds.length) { [st.cmds[st.sel + 1], st.cmds[st.sel]] = [st.cmds[st.sel], st.cmds[st.sel + 1]]; st.sel++; buildList(); refresh(); } }),
        ),
        h("div", { class: "t-dim" }, "The pick list adds a command after the selected one. An END command is added at the end of the table."),
      );
    };
    const buildEdit = () => {
      const c = st.cmds[st.sel];
      if (!c) { editBox.replaceChildren(); return; }
      const k = VDP1_COMMANDS[c.kind];
      const sprite = SPRITE_KINDS.includes(c.kind);
      const drawing = !["userclip", "sysclip", "local"].includes(c.kind);
      const num = (get, setv, opts = {}) => number(get(), { ...opts, oninput: (v) => { setv(v); refresh(); } });
      const pts = (c.kind === "scaled" && c.zp ? ["A", "B"] : k.points).map((p) => field(c.kind === "scaled" && c.zp && p === "B" ? "Size (w, h)" : `${p} (x, y)`,
        num(() => c.pts[p][0], (v) => { c.pts[p][0] = v; }), num(() => c.pts[p][1], (v) => { c.pts[p][1] = v; })));
      editBox.replaceChildren(section(k.name,
        ...pts,
        sprite ? field("Character", text(hx(c.srcAddr, 5), (v) => { const n = parseInt(v, 16); if (!isNaN(n)) { c.srcAddr = n & ~7; refresh(); } }, { size: 8 }),
          num(() => c.width, (v) => { c.width = Math.max(8, v & ~7); }, { min: 8, max: 504, step: 8 }), num(() => c.height, (v) => { c.height = v & 255; }, { min: 1, max: 255 })) : null,
        sprite ? field("Colour mode", select(COLOR_MODES.map((m, i) => [i, m]), c.colorMode, (v) => { c.colorMode = Number(v); refresh(); })) : null,
        sprite ? field("Bank / LUT address", num(() => c.bank, (v) => { c.bank = v; })) : null,
        sprite ? row(checkbox(c.flipH, (v) => { c.flipH = v; refresh(); }, "flip H"), checkbox(c.flipV, (v) => { c.flipV = v; refresh(); }, "flip V"),
          checkbox(!c.ecd, (v) => { c.ecd = !v; refresh(); }, "end codes off"), checkbox(c.spd, (v) => { c.spd = v; refresh(); }, "show transparent dots")) : null,
        c.kind === "scaled" ? field("Zoom point", select([[0, "none: A and C corners"], [5, "top left"], [6, "top centre"], [7, "top right"], [9, "centre left"], [10, "centre"], [11, "centre right"], [13, "bottom left"], [14, "bottom centre"], [15, "bottom right"]], c.zp, (v) => { c.zp = Number(v); buildEdit(); refresh(); })) : null,
        drawing && !sprite ? field("Colour", h("input", { type: "color", value: cssColor(c.color), oninput: (e) => { const n = parseInt(e.target.value.slice(1), 16); c.color = [n >> 16, (n >> 8) & 255, n & 255]; refresh(); } }), h("span", { class: "t-dim" }, hx(rgb15(c.color)))) : null,
        drawing ? field("Colour calculation", select(COLOR_CALC.map((m, i) => [i, m]), c.ccalc, (v) => { c.ccalc = Number(v); buildEdit(); refresh(); })) : null,
        drawing && (c.ccalc & 4) ? section("Gouraud (0-31 per channel, 16 = unchanged)", ...c.gouraud.map((g, i) => field(`Vertex ${"ABCD"[i]}`,
          ...[0, 1, 2].map((ch) => num(() => g[ch], (v) => { g[ch] = Math.max(0, Math.min(31, v)); }, { min: 0, max: 31 }))))) : null,
        drawing ? row(checkbox(c.mesh, (v) => { c.mesh = v; refresh(); }, "mesh"), checkbox(c.msb, (v) => { c.msb = v; refresh(); }, "MSB on"),
          checkbox(c.userClip, (v) => { c.userClip = v; refresh(); }, "user clipping"), checkbox(c.clipOutside, (v) => { c.clipOutside = v; refresh(); }, "draw outside the clip"),
          checkbox(c.preclipOff, (v) => { c.preclipOff = v; refresh(); }, "pre-clipping off"), checkbox(c.hss, (v) => { c.hss = v; refresh(); }, "HSS")) : null,
      ));
    };
    const left = h("div", {}, section("Commands", listBox), editBox, field("Label", text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); })));
    root.append(split(left, h("div", {}, cv, h("div", { class: "t-dim" }, "Preview: shapes in the 320x224 frame after local coordinates and system clipping; sprites show as grey boxes. Yellow: the selected command."), out)));
    buildList(); buildEdit(); refresh();
  },
});

// ======================================================================= SCSP slots

/**
 * The SH-2 source for a slot: its register words, a routine that keys it off and loads the
 * registers, one that keys it on (call it later: a frame after, as the demo does), and the
 * sample copied to the sound RAM.
 */
export function slotSource(target, slot, { label = "voice", n = 0, sample = null, sampleFile = null } = {}) {
  const s = syntax(target);
  const w = slotWords(slot);
  const names = ["loop, source, SA high", "SA low", "LSA", "LEA", "D2R D1R EGHOLD AR", "LPSLNK KRS DL RR", "SDIR TL", "MDL MDXSL MDYSL", "OCT FNS", "LFO", "ISEL IMXL", "DISDL DIPAN EFSDL EFPAN"];
  const out = [];
  const base = `SCSP + ${hx(n * 0x20, 3)}`;
  out.push(s.comment(`${label}: SCSP slot ${n}, ${slotRate(slot).toFixed(0)} samples/s from sound RAM ${hx(slot.sa, 5)}${slot.pcm8b ? " (8-bit)" : " (16-bit)"}.`));
  out.push(s.comment(`${label}_off keys the slot off and loads its registers; ${label}_on keys it on. Key on a while\nafter keying off (a frame later, as the logo demo does): the SCSP does not restart a slot\nkeyed off and on in the same instant.`));
  if (sample) {
    out.push(`${label}_load:                         ! the sample into the sound RAM (the 68000 stays off)`);
    out.push(copyLoop(`${label}_pcm`, `SOUND_RAM + ${hx(slot.sa, 5)}`, sample.length, 2, "the sample"));
    out.push("        mov.l   #SCSP_CONTROL,r1        ! master volume");
    out.push("        mov     #15,r0");
    out.push("        rts");
    out.push("        mov.w   r0,@r1");
    out.push("        .pool");
  }
  out.push(`${label}_off:`);
  out.push(`        mov.l   #${label},r1`);
  out.push(`        mov.l   #${base},r2`);
  out.push("        mov.w   @r1,r0");
  out.push("        mov.w   #0x1000,r3              ! KYONEX with KYONB clear: key off");
  out.push("        or      r3,r0");
  out.push("        mov.w   r0,@r2");
  out.push("        mov     #12,r3                  ! the registers $00-$16");
  out.push("4:      mov.w   @r1+,r0");
  out.push("        mov.w   r0,@r2");
  out.push("        dt      r3");
  out.push("        bf/s    4b");
  out.push("        add     #2,r2");
  out.push("        rts");
  out.push("        nop");
  out.push(`${label}_on:`);
  out.push(`        mov.l   #${label},r1`);
  out.push(`        mov.l   #${base},r2`);
  out.push("        mov.w   @r1,r0");
  out.push("        mov.w   #0x1800,r3              ! KYONEX and KYONB: key on");
  out.push("        or      r3,r0");
  out.push("        rts");
  out.push("        mov.w   r0,@r2");
  out.push("        .pool");
  out.push("        .align  1");
  out.push(`${label}:`);
  w.forEach((v, i) => out.push(pad(`        .word   ${hx(v)}`, 40) + `! $${(i * 2).toString(16).toUpperCase().padStart(2, "0")} ${names[i]}`));
  if (sample) {
    out.push("        .align  2");
    out.push(sampleFile ? s.incbin(`${label}_pcm`, sampleFile) : s.bytes(`${label}_pcm`, Array.from(sample)));
  }
  return out.join("\n") + "\n";
}

register({
  id: "sat-scsp",
  name: "SCSP slot editor",
  group: "Saturn sound",
  description: "A slot's registers (sample, loop, envelope, pitch, LFO, levels) with an envelope plot, a sample preview and the SH-2 key on/off code",
  targets: TARGETS,
  open(ctx, root) {
    const slot = newSlot();
    const st = { label: "voice", n: 0, src: null, srcRate: 22050, rate: 22050, bits: 16, root: 60, note: 60, pcm: null, bytes: null, hold: 1 };
    // the default sound: a 64-sample sawtooth as in the logo demo
    const saw = () => Float32Array.from({ length: 64 }, (_, i) => -0.5 + i / 64);
    st.pcm = saw(); st.rate = Math.round(64 * noteFreq(60));
    const info = h("div", { class: "t-dim" }, "No sample loaded: a 64-sample sawtooth (the logo demo's bass).");
    const env = pixelCanvas(400, 120, 1);
    const fieldsBox = h("div", {});
    const out = codeOutput(ctx, () => slotSource(ctx.target, slot, { label: st.label, n: st.n, sample: st.bytes, sampleFile: st.bytes ? `${st.label}.pcm` : null }));
    const setPitch = () => {
      const p = pitchFor(st.rate, st.note, st.root);
      slot.oct = p.oct; slot.fns = p.fns;
    };
    const makeBytes = () => {
      if (!st.src) { st.bytes = null; return; }
      st.pcm = resample(st.src, st.srcRate, st.rate);
      if (st.pcm.length > 0xFFFF) st.pcm = st.pcm.subarray(0, 0xFFFF);
      st.bytes = soundRamBytes(st.pcm, st.bits);
      slot.pcm8b = st.bits === 8 ? 1 : 0;
      slot.lea = st.pcm.length;
      if (slot.lsa >= slot.lea) slot.lsa = 0;
      info.textContent = `${st.pcm.length} samples at ${st.rate} Hz, ${st.bytes.length} bytes of ${st.bits}-bit PCM (LEA at most 65535 samples).`;
    };
    const drawEnv = () => {
      const g = env.ctx;
      g.fillStyle = "#111"; g.fillRect(0, 0, 400, 120);
      const secs = Math.max(2, st.hold + 1);
      g.strokeStyle = "#333"; g.beginPath(); g.moveTo(st.hold / secs * 400 + 0.5, 0); g.lineTo(st.hold / secs * 400 + 0.5, 120); g.stroke();
      g.strokeStyle = "#8c8"; g.beginPath();
      for (let x = 0; x < 400; x++) {
        const a = envelopeAt(slot, x / 400 * secs, st.hold);
        const y = 4 + a / 1023 * 112;
        x ? g.lineTo(x, y) : g.moveTo(x, y);
      }
      g.stroke();
      g.fillStyle = "#aaa"; g.font = "10px monospace"; g.fillText(`0 dB`, 2, 12); g.fillText(`-96 dB`, 2, 116); g.fillText(`${secs.toFixed(1)} s, key off at ${st.hold} s`, 230, 12);
    };
    const refresh = () => { drawEnv(); out.refresh(); buildFields(); };
    const groups = [
      ["Sample", ["ssctl", "lpctl", "lsa", "lea", "sbctl"]],
      ["Envelope", ["ar", "d1r", "dl", "d2r", "rr", "krs", "eghold", "lpslnk"]],
      ["Level", ["tl", "sdir", "disdl", "dipan", "efsdl", "efpan", "isel", "imxl", "stwinh"]],
      ["Pitch", ["oct", "fns"]],
      ["LFO", ["lfof", "plfows", "plfos", "alfows", "alfos", "lfore"]],
      ["Modulation", ["mdl", "mdxsl", "mdysl"]],
    ];
    const buildFields = () => {
      fieldsBox.replaceChildren(...groups.map(([title, keys]) => section(title, ...keys.map((k) => {
        const f = SLOT_FIELDS.find((x) => x[0] === k);
        return field(f[4].split(":")[0], number(slot[k], { min: 0, max: (1 << f[3]) - 1, oninput: (v) => { slot[k] = Math.max(0, Math.min((1 << f[3]) - 1, v | 0)); drawEnv(); out.refresh(); } }), h("span", { class: "t-dim" }, f[4].split(": ").slice(1).join(": ")));
      }), title === "Pitch" ? h("div", { class: "t-dim" }, `OCT ${octave(slot.oct)}: ${slotRate(slot).toFixed(1)} samples/s`) : null)));
    };
    const load = async (f) => {
      try {
        const bytes = await readBytes(f);
        let w;
        try { w = parseWav(bytes); } catch (e) { w = await decodeFile(f); }
        st.src = w.samples; st.srcRate = w.rate; st.rate = Math.min(44100, w.rate); rateIn.value = String(st.rate);
        st.label = labelFrom(f.name); labelIn.value = st.label;
        slot.lsa = 0; slot.lpctl = 0;
        makeBytes(); setPitch(); refresh();
      } catch (e) { info.textContent = e.message; }
    };
    const rateIn = number(st.rate, { min: 1000, max: 44100, oninput: (v) => { if (v >= 1000 && v <= 44100) { st.rate = v; makeBytes(); setPitch(); refresh(); } } });
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const noteSel = select(Array.from({ length: 96 }, (_, i) => [i + 12, noteName(i + 12)]), st.note, (v) => { st.note = Number(v); setPitch(); refresh(); });
    const left = h("div", {},
      row(fileButton("Load a sample…", "audio/*,.wav", load)),
      info,
      section("Sample in sound RAM",
        field("Rate (Hz)", rateIn),
        field("Format", select([[16, "16-bit"], [8, "8-bit (PCM8B)"]], 16, (v) => { st.bits = Number(v); makeBytes(); refresh(); })),
        field("Sound RAM address", text(hx(slot.sa, 5), (v) => { const n = parseInt(v, 16); if (!isNaN(n)) { slot.sa = n & 0x7FFFE; out.refresh(); } }, { size: 8 })),
        field("Root note", select(Array.from({ length: 96 }, (_, i) => [i + 12, noteName(i + 12)]), st.root, (v) => { st.root = Number(v); setPitch(); refresh(); })),
        h("div", { class: "t-dim" }, "The root note is the pitch the sample has when played at its own rate (for a single-cycle waveform of n samples, pick the note whose frequency x n is the rate)."),
      ),
      section("Slot",
        field("Slot number", number(0, { min: 0, max: 31, oninput: (v) => { st.n = Math.max(0, Math.min(31, v)); out.refresh(); } })),
        field("Play at", noteSel),
        field("Key off after (s)", number(st.hold, { min: 0.1, max: 10, step: 0.1, oninput: (v) => { st.hold = v; drawEnv(); } })),
        row(button("Play", () => play(renderSlot(slot, st.pcm, st.hold + 1.5, st.hold), 44100), true), button("Stop", () => stop())),
      ),
      fieldsBox,
      section("Output",
        field("Label", labelIn),
        row(button("Add to the project + insert", () => {
          if (st.bytes) ctx.addFile(`${st.label}.pcm`, st.bytes);
          ctx.insert(slotSource(ctx.target, slot, { label: st.label, n: st.n, sample: st.bytes, sampleFile: st.bytes ? `${st.label}.pcm` : null }));
          ctx.toast(st.bytes ? `${st.label}.pcm added to the project` : "Inserted");
        }, true)),
      ),
    );
    setPitch();
    root.append(dropTarget(split(left, h("div", {}, env, h("div", { class: "t-dim" }, "The envelope: attenuation over time (attack, decay to DL, second decay, release after key off)."), out)), load));
    refresh();
    return () => stop();
  },
});

// ======================================================================= IP.BIN header

/** Checks the header fields; returns a list of problems. */
export function ipProblems(f) {
  const p = [];
  const ascii = (s) => /^[\x20-\x7E]*$/.test(s);
  for (const [k, n] of [["title", 112], ["product", 10], ["version", 6], ["date", 8], ["area", 10]]) {
    if ((f[k] || "").length > n) p.push(`${k}: at most ${n} characters`);
    if (!ascii(f[k] || "")) p.push(`${k}: plain ASCII only`);
  }
  if (f.version && !/^V\d\.\d{3}$/.test(f.version)) p.push('version: Sega writes it as "V1.000"');
  if (f.date && !/^\d{8}$/.test(f.date)) p.push("date: YYYYMMDD");
  if (f.area && !/^[JTUBKAEL]*$/.test(f.area)) p.push("area: letters J (Japan), T (Asia), U (Americas), B (Brazil), K (Korea), A (Asia PAL), E (Europe), L (Latin America)");
  for (const k of ["stack", "slaveStack"]) if (f[k] && (isNaN(parseInt(f[k], 16)) || parseInt(f[k], 16) & 3)) p.push(`${k}: a hex address, a multiple of 4`);
  return p;
}

/** The saturn platform's header directives. */
export function ipSource(target, f) {
  const q = (s) => `"${String(s).replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
  const out = [syntax(target).comment("the cartridge header, laid out like a disc's IP.BIN")];
  if (f.title) out.push(`        .saturn_title ${q(f.title)}`);
  if (f.product) out.push(`        .saturn_product ${q(f.product)}`);
  if (f.version) out.push(`        .saturn_version ${q(f.version)}`);
  if (f.date) out.push(`        .saturn_date ${q(f.date)}`);
  if (f.area) out.push(`        .saturn_area ${q(f.area)}`);
  if (f.stack) out.push(`        .saturn_stack 0x${f.stack.replace(/^0x/i, "")}`);
  if (f.slaveStack) out.push(`        .saturn_slave_stack 0x${f.slaveStack.replace(/^0x/i, "")}`);
  return out.join("\n") + "\n";
}

register({
  id: "sat-ipbin",
  name: "IP.BIN header",
  group: "Saturn program",
  description: "The header directives: title, product number, version, date, areas and stacks",
  targets: ["saturn"],
  open(ctx, root) {
    const today = new Date();
    const f = { title: "MY SATURN PROGRAM", product: "NECRO-0001", version: "V1.000", date: `${today.getFullYear()}${String(today.getMonth() + 1).padStart(2, "0")}${String(today.getDate()).padStart(2, "0")}`, area: "JTUE", stack: "", slaveStack: "" };
    const msg = h("div", { class: "t-dim" });
    const out = codeOutput(ctx, () => ipSource(ctx.target, f));
    const upd = () => { const p = ipProblems(f); msg.textContent = p.length ? "Problems: " + p.join("; ") : "Fields are valid. The header also holds the system name, maker, device info and load address, which the platform fills in."; out.refresh(); };
    const t = (k, label, attrs = {}) => field(label, text(f[k], (v) => { f[k] = v; upd(); }, attrs));
    root.append(split(h("div", {},
      t("title", "Title (112)", { size: 40 }),
      t("product", "Product number (10)"),
      t("version", "Version (V1.000)"),
      t("date", "Date (YYYYMMDD)"),
      t("area", "Areas (JTUBKAEL)"),
      t("stack", "Master stack (hex)", { placeholder: "default: the load address 06004000" }),
      t("slaveStack", "Slave stack (hex)", { placeholder: "default: 06002000" }),
      h("div", { class: "t-dim" }, "Peripheral codes (the 'device info' field) are not settable through the platform's directives."),
      msg,
    ), out));
    upd();
  },
});
