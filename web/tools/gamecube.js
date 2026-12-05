// GameCube / Wii tools: GX textures, GX display lists, DSP ADPCM and the DOL section map.
// The format work lives in gamecube/*.js (no DOM); this module builds the windows and writes
// the PowerPC source.
import { register, syntax, labelFrom } from "./core.js";
import { h, field, row, section, button, select, number, checkbox, text, fileButton, dropTarget, pixelCanvas, codeOutput, split, readBytes, download } from "./ui.js";
import { loadImage, quantize } from "./image.js";
import { play, stop, decodeFile, parseWav, resample } from "./audio.js";
import { TEX_FORMATS, encodeTexture, decodeTexture, textureRegisters, parseTpl, makeTpl, paddedSize, textureSize } from "./gamecube/texture.js";
import { encodeAdpcm, decodeAdpcm, dspHeader, sampleToNibble, parseDsp } from "./gamecube/dspadpcm.js";
import { PRIMITIVES, COMP_FORMATS, COLOR_FORMATS, defaultFormat, buildDisplayList, vertexRegisters, xfRegisters, parseObj, parseDol, primitiveCheck } from "./gamecube/gx.js";

export * from "./gamecube/texture.js";
export * from "./gamecube/dspadpcm.js";
export * from "./gamecube/gx.js";

const TARGETS = ["gamecube", "ppc"];
const hex = (n, d = 8) => "0x" + (n >>> 0).toString(16).padStart(d, "0");
const toImageData = (img) => new ImageData(new Uint8ClampedArray(img.data), img.width, img.height);

// A BP command as the cube demo's `bp` macro writes it: 0x61, register, 24-bit value.
const bpLine = (reg, value, comment) =>
  `        .byte   0x61, ${hex(reg, 2)}, ((${value}) >> 16) & 0xff, ((${value}) >> 8) & 0xff, (${value}) & 0xff` + (comment ? `   # ${comment}` : "");
// A CP register load: 0x08, register, 32-bit value.
const cpLines = (reg, value, comment) => `        .byte   0x08, ${hex(reg, 2)}\n        .long   ${typeof value === "number" ? hex(value) : value}` + (comment ? `   # ${comment}` : "");
// XF registers from addr on: 0x10, (count - 1) << 16 | addr, then the values.
const xfLines = (addr, values, comment) =>
  `        .byte   0x10\n        .long   ${hex(((values.length - 1) << 16) | addr)}` + (comment ? `   # ${comment}` : "") +
  `\n        .long   ${values.map((v) => hex(v)).join(", ")}`;

// ======================================================================= texture converter

/**
 * The PowerPC source for a converted texture.
 * st: { label, file, fmt, width, height, wrapS, wrapT, mag, min, map, tlutFormat, tlutFile,
 * tlutEntries, inline, data, tlut }.
 * With inline the data is written as .byte rows, otherwise as .incbin of st.file (and
 * st.tlutFile). Texture data and TLUTs must be 32-byte aligned (.align 5).
 */
export function textureSource(target, st) {
  const s = syntax(target), L = st.label, U = L.toUpperCase();
  const f = TEX_FORMATS[st.fmt];
  const [pw, ph] = paddedSize(st.fmt, st.width, st.height);
  const r = textureRegisters(st);
  const n = st.map || 0;
  const out = [];
  out.push(s.comment(`${L}: ${st.width}x${st.height} ${st.fmt} texture (${f.bw}x${f.bh}-texel blocks of 32 bytes, stored ${pw}x${ph}, ${textureSize(st.fmt, st.width, st.height)} bytes)`));
  out.push(s.constant(`${U}_WIDTH`, st.width), s.constant(`${U}_HEIGHT`, st.height), s.constant(`${U}_FORMAT`, f.code, true));
  out.push(`${U}_SETMODE0 = ${hex(r.SETMODE0, 6)}   # wrap s ${st.wrapS}, wrap t ${st.wrapT}, mag ${st.mag}, min ${st.min}`);
  out.push(`${U}_SETIMAGE0 = ${hex(r.SETIMAGE0, 6)}  # width-1 | (height-1) << 10 | format << 20`);
  out.push(`${U}_SETIMAGE1 = ${hex(r.SETIMAGE1, 6)}  # even LOD: TMEM ${hex(n * 0x8000, 5)}, 32 KB cache`);
  out.push(`${U}_SETIMAGE2 = ${hex(r.SETIMAGE2, 6)}  # odd LOD: TMEM ${hex(0x80000 + n * 0x8000, 5)}`);
  if (f.palette) {
    out.push(`${U}_SETTLUT = ${hex(r.SETTLUT, 6)}    # TLUT at TMEM ${hex(0xC0000 + n * 0x2000, 5)}, ${st.tlutFormat}`);
    out.push(`${U}_LOADTLUT1 = ${hex(r.LOADTLUT1, 6)}  # TMEM address >> 9, ${st.tlutEntries} entries / 16`);
  }
  out.push("");
  out.push(s.comment(`Loads texture map ${n}: send these BP commands to the GPU (copy them to the write-gather pipe,\nas the cube demo's gp_copy does).`));
  out.push(`${L}_bp:`);
  if (f.palette) {
    out.push(bpLine(0x64, `(${L}_tlut & 0x3fffffff) >> 5`, "LOADTLUT0: TLUT address"));
    out.push(bpLine(0x65, `${U}_LOADTLUT1`, "LOADTLUT1: load it into TMEM"));
  }
  out.push(bpLine(0x80 + n, `${U}_SETMODE0`, "TX_SETMODE0: wrap and filters"));
  out.push(bpLine(0x84 + n, "0", "TX_SETMODE1: LOD 0..0"));
  out.push(bpLine(0x88 + n, `${U}_SETIMAGE0`, "TX_SETIMAGE0: size and format"));
  out.push(bpLine(0x8C + n, `${U}_SETIMAGE1`, "TX_SETIMAGE1: TMEM (even)"));
  out.push(bpLine(0x90 + n, `${U}_SETIMAGE2`, "TX_SETIMAGE2: TMEM (odd)"));
  out.push(bpLine(0x94 + n, `(${L} & 0x3fffffff) >> 5`, "TX_SETIMAGE3: physical address >> 5"));
  if (f.palette) out.push(bpLine(0x98 + n, `${U}_SETTLUT`, "TX_SETTLUT"));
  out.push(bpLine(0x66, "0x001000", "invalidate the texture cache"));
  out.push(bpLine(0x66, "0x001100", ""));
  out.push(`${L}_bp_end:`);
  out.push("");
  out.push("        .align  5                       # GX reads textures from 32-byte boundaries");
  if (st.inline) out.push(s.bytes(L, Array.from(st.data)));
  else out.push(s.incbin(L, st.file));
  if (f.palette) {
    out.push("        .align  5");
    if (st.inline) out.push(s.bytes(`${L}_tlut`, Array.from(st.tlut)));
    else out.push(s.incbin(`${L}_tlut`, st.tlutFile));
  }
  return out.join("\n") + "\n";
}

/** Converts an RGBA image for a format: quantizes for C4/C8. Returns encodeTexture's result. */
export function convertImage(img, fmt, { tlutFormat = "RGB5A3", dither = "none" } = {}) {
  const f = TEX_FORMATS[fmt];
  if (!f.palette) return encodeTexture(img, fmt);
  const hasAlpha = (() => { for (let i = 3; i < img.data.length; i += 4) if (img.data[i] < 128) return true; return false; })();
  const q = quantize(img, f.palette, { dither, transparentIndex: hasAlpha ? 0 : -1 });
  const palette = q.palette.map((c, i) => [c[0], c[1], c[2], hasAlpha && i === 0 ? 0 : 255]);
  return encodeTexture(img, fmt, { indices: q.indices, palette, tlutFormat });
}

register({
  id: "gc-texture",
  name: "GX texture converter",
  group: "GameCube / Wii graphics",
  description: "Images and TPLs to I4/I8/IA4/IA8/RGB565/RGB5A3/RGBA8/C4/C8/CMPR, with the texture registers",
  targets: TARGETS,
  open(ctx, root) {
    const st = { img: null, name: "texture", label: "texture", fmt: "RGB5A3", tlutFormat: "RGB5A3", dither: "none", wrapS: "clamp", wrapT: "clamp", mag: "linear", min: "linear", map: 0, inline: false, tex: null };
    const orig = pixelCanvas(8, 8, 2), prev = pixelCanvas(8, 8, 2);
    const info = h("div", { class: "t-dim" }, "Drop an image (PNG, GIF, BMP, JPEG) or a TPL here, or choose one.");
    const file = () => `${st.label}.${st.fmt.toLowerCase()}`;
    const params = () => ({
      label: st.label, file: file(), tlutFile: `${st.label}.tlut`, fmt: st.fmt, width: st.img.width, height: st.img.height,
      wrapS: st.wrapS, wrapT: st.wrapT, mag: st.mag, min: st.min, map: st.map, tlutFormat: st.tlutFormat,
      tlutEntries: st.tex && st.tex.tlut ? st.tex.tlut.length / 2 : 0, inline: st.inline, data: st.tex ? st.tex.data : [], tlut: st.tex ? st.tex.tlut : [],
    });
    const out = codeOutput(ctx, () => (st.tex ? textureSource(ctx.target, params()) : "# load an image first"));
    const update = () => {
      if (!st.img) return;
      try {
        st.tex = convertImage(st.img, st.fmt, { tlutFormat: st.tlutFormat, dither: st.dither });
        const dec = decodeTexture(st.tex.data, st.fmt, st.img.width, st.img.height, st.tex.tlut, st.tlutFormat);
        const scale = st.img.width <= 128 ? 3 : st.img.width <= 256 ? 2 : 1;
        orig.setSize(st.img.width, st.img.height, scale); orig.put(toImageData(st.img));
        prev.setSize(st.img.width, st.img.height, scale); prev.put(toImageData(dec));
        const p = paddedSize(st.fmt, st.img.width, st.img.height);
        info.textContent = `${st.name}: ${st.img.width}x${st.img.height}, stored as ${p[0]}x${p[1]}: ${st.tex.data.length} bytes` + (st.tex.tlut ? ` + a ${st.tex.tlut.length}-byte TLUT` : "");
      } catch (e) { info.textContent = e.message; st.tex = null; }
      out.refresh();
    };
    const label = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const load = async (f) => {
      try {
        if (/\.tpl$/i.test(f.name)) {
          const [t] = parseTpl(await readBytes(f));
          st.img = decodeTexture(t.data, t.fmt, t.width, t.height, t.tlut, t.tlutFormat);
          st.fmt = t.fmt; fmtSel.value = t.fmt;
          if (t.tlutFormat) { st.tlutFormat = t.tlutFormat; tlutSel.value = t.tlutFormat; }
        } else {
          const img = await loadImage(f);
          if (img.width > 1024 || img.height > 1024) throw new Error("GX textures are at most 1024x1024");
          st.img = { width: img.width, height: img.height, data: img.data };
        }
        st.name = f.name; st.label = labelFrom(f.name); label.value = st.label;
        update();
      } catch (e) { info.textContent = e.message; }
    };
    const fmtSel = select(Object.entries(TEX_FORMATS).map(([k, f]) => [k, f.name]), st.fmt, (v) => { st.fmt = v; update(); });
    const tlutSel = select([["RGB5A3", "RGB5A3"], ["RGB565", "RGB565"], ["IA8", "IA8"]], st.tlutFormat, (v) => { st.tlutFormat = v; update(); });
    const wraps = [["clamp", "clamp"], ["repeat", "repeat"], ["mirror", "mirror"]], filters = [["near", "nearest"], ["linear", "linear"]];
    const addFiles = () => {
      if (!st.tex) { ctx.toast("Load an image first"); return; }
      const p = params();
      if (!st.inline) {
        ctx.addFile(p.file, st.tex.data);
        if (st.tex.tlut) ctx.addFile(p.tlutFile, st.tex.tlut);
      }
      ctx.insert(textureSource(ctx.target, p));
      ctx.toast(st.inline ? "Inserted" : `${p.file} added to the project`);
    };
    const left = h("div", {},
      row(fileButton("Choose an image or TPL…", "image/*,.tpl", load)),
      info,
      section("Format",
        field("Texture format", fmtSel),
        field("TLUT (C4/C8)", tlutSel),
        field("Dither (C4/C8)", select([["none", "none"], ["floyd", "Floyd-Steinberg"], ["ordered", "ordered"]], st.dither, (v) => { st.dither = v; update(); })),
        h("div", { class: "t-dim" }, "Blocks: 8x8 texels for I4/C4/CMPR, 8x4 for I8/IA4/C8, 4x4 for the 16-bit formats and RGBA8 (64 bytes: AR then GB). CMPR is 8x8 blocks of four DXT1 4x4 sub-blocks, blended 5/8 + 3/8 as the GameCube does."),
      ),
      section("Sampling",
        field("Wrap S", select(wraps, st.wrapS, (v) => { st.wrapS = v; out.refresh(); })),
        field("Wrap T", select(wraps, st.wrapT, (v) => { st.wrapT = v; out.refresh(); })),
        field("Magnification", select(filters, st.mag, (v) => { st.mag = v; out.refresh(); })),
        field("Minification", select(filters, st.min, (v) => { st.min = v; out.refresh(); })),
        field("Texture map", select([0, 1, 2, 3], 0, (v) => { st.map = Number(v); out.refresh(); })),
        h("div", { class: "t-dim" }, "Repeat and mirror need power-of-two sizes."),
      ),
      section("Output",
        field("Label", label),
        checkbox(st.inline, (v) => { st.inline = v; out.refresh(); }, "Write the data as .byte rows instead of a project file"),
        row(button("Add to the project + insert", addFiles, true),
          button("Download .tpl", () => { if (st.tex) download(`${st.label}.tpl`, makeTpl(st.tex, st.fmt, { wrapS: { clamp: 0, repeat: 1, mirror: 2 }[st.wrapS], wrapT: { clamp: 0, repeat: 1, mirror: 2 }[st.wrapT] })); }),
          button("Download raw", () => { if (st.tex) download(file(), st.tex.data); })),
      ),
    );
    const right = h("div", {},
      row(h("div", {}, h("div", { class: "t-dim" }, "Original"), h("div", { class: "t-scroll" }, orig)),
        h("div", {}, h("div", { class: "t-dim" }, "Decoded from the texture"), h("div", { class: "t-scroll" }, prev))),
      out);
    root.append(dropTarget(split(left, right), load));
  },
});

// ===================================================================== display list builder

/** The cube demo's cube: six quads, colours along the axes. */
export function cubeVertices(size = 70) {
  const corner = (n) => ({
    p: [(n & 1) * 2 * size - size, ((n >> 1) & 1) * 2 * size - size, ((n >> 2) & 1) * 2 * size - size],
    c: [0x20 + (n & 1) * 0xdf, 0x20 + ((n >> 1) & 1) * 0xdf, 0x20 + ((n >> 2) & 1) * 0xdf, 0xff],
    t: [n & 1, (n >> 1) & 1],
    n: [0, 0, 1],
  });
  const faces = [[0, 2, 6, 4], [5, 7, 3, 1], [4, 5, 1, 0], [2, 3, 7, 6], [0, 1, 3, 2], [6, 7, 5, 4]];
  const normals = [[-1, 0, 0], [1, 0, 0], [0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1]];
  const quadUV = [[0, 0], [1, 0], [1, 1], [0, 1]];
  return faces.flatMap((f, i) => f.map((n, k) => ({ ...corner(n), n: normals[i], t: quadUV[k] })));
}

/** Vertices as text, one a line: `x y z c=#RRGGBBAA t=s,t n=x,y,z`. */
export function verticesToText(vs) {
  return vs.map((v) => {
    let l = v.p.join(" ");
    if (v.c) l += " c=#" + v.c.map((x) => x.toString(16).padStart(2, "0")).join("").toUpperCase();
    if (v.t) l += ` t=${v.t.join(",")}`;
    if (v.n) l += ` n=${v.n.join(",")}`;
    return l;
  }).join("\n");
}

export function textToVertices(txt) {
  const out = [];
  String(txt).split(/\r?\n/).forEach((line, i) => {
    line = line.replace(/#(?![0-9a-fA-F]{6,8}\b).*$/, "").trim();
    if (!line) return;
    const v = { p: [] };
    for (const tok of line.split(/\s+/)) {
      if (/^c=/.test(tok)) {
        const x = tok.slice(2).replace("#", "");
        const n = parseInt(x, 16);
        v.c = x.length > 6 ? [(n >>> 24) & 255, (n >> 16) & 255, (n >> 8) & 255, n & 255] : [(n >> 16) & 255, (n >> 8) & 255, n & 255, 255];
      } else if (/^t=/.test(tok)) v.t = tok.slice(2).split(",").map(Number);
      else if (/^n=/.test(tok)) v.n = tok.slice(2).split(",").map(Number);
      else if (!isNaN(Number(tok))) v.p.push(Number(tok));
      else throw new Error(`line ${i + 1}: cannot read "${tok}"`);
    }
    while (v.p.length < 3) v.p.push(0);
    out.push(v);
  });
  return out;
}

function vertexLine(fmt, v, row) {
  // the vertex's bytes, written with the directive of each attribute
  const parts = [];
  let o = 0;
  const take = (n) => { const b = row.slice(o, o + n); o += n; return b; };
  for (const a of ["pos", "nrm", "clr", "tex"]) {
    const m = fmt[a].mode;
    if (m === "none") continue;
    if (m === "idx8") { parts.push(`.byte   ${take(1)[0]}`); continue; }
    if (m === "idx16") { const b = take(2); parts.push(`.short  ${(b[0] << 8) | b[1]}`); continue; }
    if (a === "clr") {
      const n = COLOR_FORMATS[fmt.clr.fmt][1], b = take(n);
      if (n === 4) parts.push(`.long   ${hex((b[0] << 24 | b[1] << 16 | b[2] << 8 | b[3]) >>> 0)}`);
      else if (n === 2) parts.push(`.short  ${hex((b[0] << 8) | b[1], 4)}`);
      else parts.push(`.byte   ${b.map((x) => hex(x, 2)).join(", ")}`);
      continue;
    }
    const cf = a === "nrm" ? fmt.nrm.fmt : fmt[a].fmt;
    const count = a === "pos" ? fmt.pos.elems : a === "nrm" ? 3 : 2;
    const size = COMP_FORMATS[cf][1];
    const b = take(count * size);
    const vals = [];
    for (let i = 0; i < count; i++) {
      const c = b.slice(i * size, i * size + size);
      if (cf === "f32") { const dv = new DataView(new Uint8Array(c).buffer); vals.push(String(Number(dv.getFloat32(0).toPrecision(9)))); }
      else if (size === 2) { let x = (c[0] << 8) | c[1]; if (cf === "s16" && x >= 0x8000) x -= 0x10000; vals.push(String(x)); }
      else vals.push(String(c[0]));
    }
    parts.push(`${cf === "f32" ? ".float " : size === 2 ? ".short " : ".byte  "} ${vals.join(", ")}`);
  }
  return parts.map((p) => "        " + p).join("\n");
}

/**
 * The PowerPC source for a display list: the vertex format's CP and XF commands (to send
 * once), the indexed arrays, the display list itself (32-byte aligned, padded with NOPs)
 * and the command that calls it (CALL_DL 0x40: physical address, size).
 */
export function displayListSource(target, fmt, vertices, { label = "mesh", textureTev = true } = {}) {
  const s = syntax(target);
  const dl = buildDisplayList(fmt, vertices);
  const vr = vertexRegisters(fmt);
  const L = label;
  const out = [];
  const ARRAY = { pos: 0, nrm: 1, clr: 2, tex: 4 };
  out.push(s.comment(`${L}: ${vertices.length} vertices as ${fmt.prim} (opcode ${hex(PRIMITIVES[fmt.prim] | fmt.vat, 2)}), vertex format ${fmt.vat}, ${dl.vertexSize} bytes a vertex`));
  out.push(s.comment("The vertex format: send these commands to the GPU once (copy them to the write-gather pipe,\nas the cube demo's gx_setup)."));
  out.push(`${L}_setup:`);
  out.push(cpLines(0x50, vr.VCD_LO, `VCD_LO: position ${fmt.pos.mode}, normal ${fmt.nrm.mode}, colour ${fmt.clr.mode}`));
  out.push(cpLines(0x60, vr.VCD_HI, `VCD_HI: tex0 ${fmt.tex.mode}`));
  out.push(cpLines(0x70 + fmt.vat, vr.VAT_A, `VAT_A: ${fmt.pos.elems === 3 ? "xyz" : "xy"} ${fmt.pos.fmt}` + (fmt.pos.fmt !== "f32" && fmt.pos.frac ? ` (${fmt.pos.frac} fraction bits)` : "") + (fmt.clr.mode !== "none" ? `, colour ${fmt.clr.fmt}` : "") + (fmt.tex.mode !== "none" ? `, st ${fmt.tex.fmt}` : "")));
  out.push(cpLines(0x80 + fmt.vat, vr.VAT_B, "VAT_B: vertex cache enhance"));
  out.push(cpLines(0x90 + fmt.vat, vr.VAT_C, "VAT_C"));
  out.push(cpLines(0x30, fmt.tex.mode !== "none" ? 60 << 6 : 0, "MATINDEX_A: position matrix 0" + (fmt.tex.mode !== "none" ? ", tex0 matrix 60" : "")));
  out.push(cpLines(0x40, 0, "MATINDEX_B"));
  for (const [a, arr] of Object.entries(dl.arrays)) {
    out.push(cpLines(0xA0 + ARRAY[a], `${L}_${a} & 0x3fffffff`, `ARRAY_BASE ${a}: physical address`));
    out.push(cpLines(0xB0 + ARRAY[a], arr.stride, `ARRAY_STRIDE ${a}: ${arr.stride} bytes`));
  }
  for (const [addr, vals, c] of xfRegisters(fmt)) out.push(xfLines(addr, vals, c));
  if (fmt.tex.mode !== "none" && textureTev) {
    out.push(bpLine(0x00, "0x000011", "GEN_MODE: one texgen, one colour channel, one TEV stage"));
    out.push(bpLine(0x28, "0x3bf040", "TEV order 0: texmap 0 with texcoord 0, colour channel 0"));
    out.push(bpLine(0xc0, "0x08f8af", "TEV colour: texture x rasterized colour"));
    out.push(bpLine(0xc1, "0x08f2f0", "TEV alpha: likewise"));
  }
  out.push(`${L}_setup_end:`);
  out.push("");
  out.push(s.comment(`Draws ${L}: CALL_DL (0x40) with the list's physical address and size. The GPU reads the list\nfrom memory, so a list written at run time must be flushed from the data cache (dcbf) first.`));
  out.push(`${L}_call:`);
  out.push(`        .byte   0x40\n        .long   ${L} & 0x3fffffff, ${L}_end - ${L}`);
  out.push(`${L}_call_end:`);
  out.push("");
  for (const [a, arr] of Object.entries(dl.arrays)) {
    out.push("        .align  5");
    out.push(`${L}_${a}:                   # ${arr.count} values of ${arr.stride} bytes`);
    out.push(s.data(Array.from(arr.bytes.subarray(0, arr.count * arr.stride))));
  }
  out.push("        .align  5                       # display lists start on 32-byte boundaries");
  out.push(`${L}:`);
  out.push(`        .byte   ${hex(PRIMITIVES[fmt.prim] | fmt.vat, 2)}                 # ${fmt.prim}, vertex format ${fmt.vat}`);
  out.push(`        .short  ${vertices.length}`);
  dl.rows.forEach((r) => out.push(vertexLine(fmt, null, r)));
  const pad = dl.list.length - dl.size;
  if (pad) out.push(`        .byte   ${new Array(pad).fill("0").join(", ")}   # NOPs up to 32 bytes`);
  out.push(`${L}_end:`);
  return out.join("\n") + "\n";
}

register({
  id: "gc-displaylist",
  name: "GX display list builder",
  group: "GameCube / Wii graphics",
  description: "Vertex formats (VCD/VAT), primitives and vertices (or an OBJ) to a display list and its setup commands",
  targets: TARGETS,
  open(ctx, root) {
    const fmt = defaultFormat();
    const st = { label: "mesh", vertices: cubeVertices(), yaw: 30, pitch: 20 };
    const msg = h("div", { class: "t-dim" });
    const area = h("textarea", { class: "t-code", rows: 14, spellcheck: false, style: { width: "100%", minHeight: "180px" } });
    area.value = verticesToText(st.vertices);
    const cv = pixelCanvas(320, 240, 1);
    const source = () => displayListSource(ctx.target, fmt, st.vertices, { label: st.label });
    const out = codeOutput(ctx, () => { try { return source(); } catch (e) { return "# " + e.message; } });
    const draw = () => {
      const g = cv.ctx;
      g.fillStyle = "#111"; g.fillRect(0, 0, 320, 240);
      const vs = st.vertices;
      if (!vs.length) return;
      let m = 0;
      for (const v of vs) for (const c of v.p) m = Math.max(m, Math.abs(c));
      const k = 90 / (m || 1), cy = Math.cos(st.yaw * Math.PI / 180), sy = Math.sin(st.yaw * Math.PI / 180), cx = Math.cos(st.pitch * Math.PI / 180), sx = Math.sin(st.pitch * Math.PI / 180);
      const P = (v) => {
        const [x, y, z] = v.p;
        const x1 = x * cy + z * sy, z1 = -x * sy + z * cy;
        const y1 = y * cx - z1 * sx;
        return [160 + x1 * k, 120 - y1 * k];
      };
      const col = (v) => (v.c ? `rgba(${v.c[0]},${v.c[1]},${v.c[2]},1)` : "#7f7");
      const poly = (list, close) => {
        g.strokeStyle = col(list[0]); g.beginPath();
        list.forEach((v, i) => { const [x, y] = P(v); i ? g.lineTo(x, y) : g.moveTo(x, y); });
        if (close) g.closePath();
        g.stroke();
      };
      const p = fmt.prim;
      if (p === "quads") for (let i = 0; i + 3 < vs.length; i += 4) poly(vs.slice(i, i + 4), true);
      else if (p === "triangles") for (let i = 0; i + 2 < vs.length; i += 3) poly(vs.slice(i, i + 3), true);
      else if (p === "strip") for (let i = 0; i + 2 < vs.length; i++) poly(vs.slice(i, i + 3), true);
      else if (p === "fan") for (let i = 1; i + 1 < vs.length; i++) poly([vs[0], vs[i], vs[i + 1]], true);
      else if (p === "lines") for (let i = 0; i + 1 < vs.length; i += 2) poly(vs.slice(i, i + 2), false);
      else if (p === "linestrip") poly(vs, false);
      else for (const v of vs) { const [x, y] = P(v); g.fillStyle = col(v); g.fillRect(x - 1, y - 1, 3, 3); }
    };
    const update = () => {
      try {
        st.vertices = textToVertices(area.value);
        const warn = primitiveCheck(fmt.prim, st.vertices.length);
        const dl = buildDisplayList(fmt, st.vertices);
        msg.textContent = `${st.vertices.length} vertices, ${dl.vertexSize} bytes each: a ${dl.size}-byte list, ${dl.list.length} with the padding.` + (warn ? " Warning: " + warn + "." : "");
      } catch (e) { msg.textContent = e.message; }
      draw(); out.refresh();
    };
    area.addEventListener("input", update);
    const modeSel = (a, opts) => select(opts, fmt[a].mode, (v) => { fmt[a].mode = v; update(); });
    const all = [["none", "none"], ["direct", "direct"], ["idx8", "8-bit index"], ["idx16", "16-bit index"]];
    const comp = Object.keys(COMP_FORMATS).map((k) => [k, k]);
    const loadObj = async (f) => {
      try {
        const o = parseObj(await f.text());
        st.vertices = o.vertices;
        fmt.prim = o.quads ? "quads" : "triangles"; primSel.value = fmt.prim;
        if (st.vertices.some((v) => v.t) && fmt.tex.mode === "none") { fmt.tex.mode = "direct"; texSel.value = "direct"; }
        if (st.vertices.some((v) => v.n) && fmt.nrm.mode === "none") { fmt.nrm.mode = "direct"; nrmSel.value = "direct"; }
        if (!st.vertices.some((v) => v.c) && fmt.clr.mode !== "none") { fmt.clr.mode = "none"; clrSel.value = "none"; }
        st.label = labelFrom(f.name); labelIn.value = st.label;
        area.value = verticesToText(st.vertices);
        update();
      } catch (e) { msg.textContent = e.message; }
    };
    const primSel = select(Object.keys(PRIMITIVES).map((k) => [k, `${k} (${hex(PRIMITIVES[k], 2)})`]), fmt.prim, (v) => { fmt.prim = v; update(); });
    const texSel = modeSel("tex", all), nrmSel = modeSel("nrm", all), clrSel = modeSel("clr", all);
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const left = h("div", {},
      section("Primitive",
        field("Primitive", primSel),
        field("Vertex format", select([0, 1, 2, 3, 4, 5, 6, 7], 0, (v) => { fmt.vat = Number(v); update(); })),
      ),
      section("Vertex attributes",
        field("Position", modeSel("pos", all.slice(1)), select(comp, fmt.pos.fmt, (v) => { fmt.pos.fmt = v; update(); }),
          select([[3, "xyz"], [2, "xy"]], 3, (v) => { fmt.pos.elems = Number(v); update(); })),
        field("Position fraction", number(fmt.pos.frac, { min: 0, max: 31, oninput: (v) => { fmt.pos.frac = v; update(); } })),
        field("Normal", nrmSel, select([["s8", "s8 (6 fraction bits)"], ["s16", "s16 (14 fraction bits)"], ["f32", "f32"]], fmt.nrm.fmt, (v) => { fmt.nrm.fmt = v; update(); })),
        field("Colour 0", clrSel, select(Object.keys(COLOR_FORMATS).map((k) => [k, k.toUpperCase()]), fmt.clr.fmt, (v) => { fmt.clr.fmt = v; update(); })),
        field("Tex0 (s, t)", texSel, select(comp, fmt.tex.fmt, (v) => { fmt.tex.fmt = v; update(); })),
        field("Tex0 fraction", number(fmt.tex.frac, { min: 0, max: 31, oninput: (v) => { fmt.tex.frac = v; update(); } })),
        h("div", { class: "t-dim" }, "Integer components are fixed point: the value is multiplied by 2^fraction. Indexed attributes get an array each (unique values) with its ARRAY_BASE and ARRAY_STRIDE."),
      ),
      section("Vertices",
        row(fileButton("Import an OBJ…", ".obj", loadObj), button("The demo's cube", () => { st.vertices = cubeVertices(); area.value = verticesToText(st.vertices); fmt.prim = "quads"; primSel.value = "quads"; update(); })),
        h("div", { class: "t-dim" }, "One vertex a line: x y z, then optionally c=#RRGGBBAA t=s,t n=x,y,z"),
        area, msg,
      ),
      field("Label", labelIn),
    );
    const right = h("div", {},
      cv,
      row(field("Turn", number(st.yaw, { step: 15, oninput: (v) => { st.yaw = v; draw(); } })), field("Tilt", number(st.pitch, { step: 15, oninput: (v) => { st.pitch = v; draw(); } }))),
      row(button("Download the list (.bin)", () => { try { download(`${st.label}.dl`, buildDisplayList(fmt, st.vertices).list); } catch (e) { ctx.toast(e.message); } })),
      out);
    root.append(dropTarget(split(left, right), loadObj));
    update();
  },
});

// ===================================================================== DSP ADPCM encoder

/** Int16 PCM from -1..1 samples. */
export const toPcm16 = (samples) => Int16Array.from(samples, (s) => Math.max(-32768, Math.min(32767, Math.round(s * 32767))));

/**
 * Encodes PCM to a .dsp file. opts: { rate, loop, loopStart, loopEnd }.
 * Returns { file (header + data), enc, header }.
 */
export function makeDsp(pcm, { rate, loop = false, loopStart = 0, loopEnd = pcm.length - 1 }) {
  const enc = encodeAdpcm(pcm, { loopStart: loop ? loopStart : 0 });
  const header = dspHeader({ samples: pcm.length, rate, loop, loopStart, loopEnd, enc });
  const file = new Uint8Array(96 + enc.data.length);
  file.set(header); file.set(enc.data, 96);
  return { file, enc, header };
}

/** The source for a .dsp sound: constants, the coefficients as a table and the .incbin. */
export function dspSource(target, { label, file, samples, rate, loop, loopStart, loopEnd, coefs }) {
  const s = syntax(target), U = label.toUpperCase();
  return [
    s.comment(`${label}: ${samples} samples of DSP ADPCM at ${rate} Hz (${file}: the 96-byte .dsp header, then 8-byte frames of 14 samples)`),
    s.constant(`${U}_SAMPLES`, samples),
    s.constant(`${U}_RATE`, rate),
    s.constant(`${U}_NIBBLES`, sampleToNibble(samples - 1) + 1),
    s.constant(`${U}_LOOP_START`, loop ? sampleToNibble(loopStart) : 2),
    s.constant(`${U}_LOOP_END`, loop ? sampleToNibble(loopEnd) : sampleToNibble(samples - 1)),
    s.comment("the predictor coefficient pairs (s4.11), also at offset 0x1C of the header"),
    s.label(`${label}_coefs`),
    s.data(coefs.flat().map((c) => c & 0xFFFF), { size: 2 }),
    "        .align  5                       # DMA to the DSP (ARAM or main memory) works in 32-byte units",
    s.incbin(`${label}_dsp`, file),
    `${label} = ${label}_dsp + 96             # the first frame`,
    "",
  ].join("\n");
}

register({
  id: "gc-dspadpcm",
  name: "DSP ADPCM encoder",
  group: "GameCube / Wii sound",
  description: "WAV to Nintendo DSP ADPCM with its 8 predictors and the .dsp header, with a decoded preview",
  targets: TARGETS,
  open(ctx, root) {
    const st = { src: null, srcRate: 32000, rate: 32000, name: "sound", label: "sound", loop: false, loopStart: 0, result: null, pcm: null };
    const info = h("div", { class: "t-dim" }, "Drop a sound file (WAV, or anything the browser decodes) or a .dsp here.");
    const wave = pixelCanvas(400, 100, 1);
    const params = () => ({ label: st.label, file: `${st.label}.dsp`, samples: st.pcm.length, rate: st.rate, loop: st.loop, loopStart: st.loopStart, loopEnd: st.pcm.length - 1, coefs: st.result.enc.coefs });
    const out = codeOutput(ctx, () => (st.result ? dspSource(ctx.target, params()) : "# load a sound first"));
    const drawWave = () => {
      const g = wave.ctx;
      g.fillStyle = "#111"; g.fillRect(0, 0, 400, 100);
      if (!st.pcm) return;
      const plot = (data, color, y0) => {
        g.strokeStyle = color; g.beginPath();
        for (let x = 0; x < 400; x++) {
          const a = Math.floor(x * data.length / 400), b = Math.max(a + 1, Math.floor((x + 1) * data.length / 400));
          let lo = 0, hi = 0;
          for (let i = a; i < b; i++) { lo = Math.min(lo, data[i]); hi = Math.max(hi, data[i]); }
          g.moveTo(x + 0.5, y0 - hi / 32768 * 24); g.lineTo(x + 0.5, y0 - lo / 32768 * 24 + 1);
        }
        g.stroke();
      };
      plot(st.pcm, "#8a8", 26);
      if (st.result) plot(st.result.enc.decoded, "#cc4", 76);
      if (st.loop) { g.fillStyle = "#f44"; g.fillRect(Math.floor(st.loopStart * 400 / st.pcm.length), 0, 1, 100); }
    };
    const encode = () => {
      if (!st.src) return;
      st.pcm = toPcm16(resample(st.src, st.srcRate, st.rate));
      st.loopStart = Math.min(st.loopStart, st.pcm.length - 1);
      st.result = makeDsp(st.pcm, { rate: st.rate, loop: st.loop, loopStart: st.loopStart });
      let err = 0;
      for (let i = 0; i < st.pcm.length; i++) err += (st.pcm[i] - st.result.enc.decoded[i]) ** 2;
      const snr = 10 * Math.log10(st.pcm.reduce((a, v) => a + v * v, 0) / (err || 1));
      info.textContent = `${st.name}: ${st.pcm.length} samples at ${st.rate} Hz -> ${st.result.enc.frames} frames, ${st.result.file.length} bytes with the header. SNR ${snr.toFixed(1)} dB.`;
      drawWave(); out.refresh();
    };
    const load = async (f) => {
      try {
        const bytes = await readBytes(f);
        st.name = f.name; st.label = labelFrom(f.name); label.value = st.label;
        if (/\.dsp$/i.test(f.name)) {
          const d = parseDsp(bytes);
          const pcm = decodeAdpcm(d.data, d.coefs, d.samples);
          st.src = Float32Array.from(pcm, (v) => v / 32768); st.srcRate = d.rate; st.rate = d.rate; rate.value = String(d.rate);
        } else {
          let w;
          try { w = parseWav(bytes); } catch (e) { w = await decodeFile(f); }
          st.src = w.samples; st.srcRate = w.rate;
        }
        encode();
      } catch (e) { info.textContent = e.message; }
    };
    const label = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const rate = number(st.rate, { min: 4000, max: 48000, step: 1, oninput: (v) => { if (v >= 4000 && v <= 48000) { st.rate = v; encode(); } } });
    const left = h("div", {},
      row(fileButton("Choose a sound…", "audio/*,.wav,.dsp", load)),
      info,
      section("Encoding",
        field("Sample rate (Hz)", rate),
        checkbox(st.loop, (v) => { st.loop = v; encode(); }, "Loop"),
        field("Loop start (sample)", number(0, { min: 0, oninput: (v) => { st.loopStart = Math.max(0, v); encode(); } })),
        h("div", { class: "t-dim" }, "Frames are 8 bytes: predictor and scale, then 14 4-bit samples. The 8 coefficient pairs are fitted to this sound as Nintendo's encoder does. Loop points are nibble addresses: frame*16 + 2 + sample in the frame; a loop starting on a frame boundary (a multiple of 14 samples) is cleanest."),
      ),
      section("Output",
        field("Label", label),
        row(button("Add to the project + insert", () => {
          if (!st.result) { ctx.toast("Load a sound first"); return; }
          ctx.addFile(`${st.label}.dsp`, st.result.file);
          ctx.insert(dspSource(ctx.target, params()));
          ctx.toast(`${st.label}.dsp added to the project`);
        }, true), button("Download .dsp", () => { if (st.result) download(`${st.label}.dsp`, st.result.file); })),
      ),
    );
    const right = h("div", {},
      wave, h("div", { class: "t-dim" }, "Top: the source, bottom: decoded from the ADPCM."),
      row(button("Play the source", () => { if (st.pcm) play(Float32Array.from(st.pcm, (v) => v / 32768), st.rate); }),
        button("Play the ADPCM", () => { if (st.result) play(Float32Array.from(st.result.enc.decoded, (v) => v / 32768), st.rate); }),
        button("Stop", () => stop())),
      out);
    root.append(dropTarget(split(left, right), load));
    drawWave();
    return () => stop();
  },
});

// ===================================================================== DOL section map

/** A text report of a DOL: the sections in address order, gaps, the BSS and the entry point. */
export function dolReport(dol) {
  const lines = [];
  const all = [...dol.sections.map((s) => ({ ...s })), ...(dol.bss.size ? [{ name: "bss", kind: "bss", address: dol.bss.address, size: dol.bss.size, offset: null }] : [])]
    .sort((a, b) => a.address - b.address);
  lines.push("section   file offset   address      end          size");
  let total = 0;
  for (const s of all) {
    lines.push(`${s.name.padEnd(9)} ${s.offset === null ? "    -     " : hex(s.offset)}    ${hex(s.address)}   ${hex(s.address + s.size)}   ${String(s.size).padStart(8)} (${hex(s.size, 1)})`);
    if (s.kind !== "bss") total += s.size;
  }
  lines.push("");
  lines.push(`entry point ${hex(dol.entry)}; ${total} bytes loaded; MEM1 is 0x80000000-0x817FFFFF (24 MB)` );
  const end = Math.max(...all.map((s) => s.address + s.size), 0x80000000);
  lines.push(`highest address used: ${hex(end)} (${((0x81800000 - end) / 1024).toFixed(0)} KB of MEM1 above it)`);
  for (const w of dol.warnings) lines.push("warning: " + w);
  return lines.join("\n");
}

register({
  id: "gc-dolmap",
  name: "DOL section map",
  group: "GameCube / Wii program",
  description: "Assembles the source and shows the DOL's text, data and BSS sections in memory",
  targets: ["gamecube"],
  open(ctx, root) {
    const pre = h("pre", { class: "t-code" }, "");
    const cv = pixelCanvas(640, 60, 1);
    const scaleSel = select([["mem1", "MEM1 (24 MB)"], ["used", "the used range"]], "used", () => run());
    const run = () => {
      const r = ctx.assemble();
      if (!r || !r.ok) { pre.textContent = "The source does not assemble:\n" + ((r && r.diagnostics) || []).map((d) => `line ${d.line}: ${d.text}`).join("\n"); return; }
      try {
        const dol = parseDol(r.bytes);
        pre.textContent = dolReport(dol);
        const g = cv.ctx;
        g.fillStyle = "#111"; g.fillRect(0, 0, 640, 60);
        const parts = [...dol.sections, ...(dol.bss.size ? [{ name: "bss", kind: "bss", address: dol.bss.address, size: dol.bss.size }] : [])];
        let lo = 0x80000000, hi = 0x81800000;
        if (scaleSel.value === "used" && parts.length) {
          lo = Math.min(...parts.map((p) => p.address)); hi = Math.max(...parts.map((p) => p.address + p.size));
          const pad = (hi - lo) * 0.05 || 0x100; lo = Math.max(0x80000000, lo - pad); hi = hi + pad;
        }
        const X = (a) => Math.round((a - lo) * 640 / (hi - lo));
        g.fillStyle = "#333"; g.fillRect(X(0x80000000), 20, Math.max(1, X(0x80003100) - X(0x80000000)), 20); // the low-memory globals
        for (const p of parts) {
          g.fillStyle = p.kind === "text" ? "#6c6" : p.kind === "data" ? "#69e" : "#c84";
          g.fillRect(X(p.address), 20, Math.max(1, X(p.address + p.size) - X(p.address)), 20);
          g.fillStyle = "#ddd"; g.font = "10px monospace"; g.fillText(p.name, X(p.address) + 2, 15);
        }
        g.fillStyle = "#f44"; g.fillRect(X(dol.entry), 16, 1, 28);
        g.fillStyle = "#aaa"; g.fillText(hex(lo), 2, 55); g.fillText(hex(hi), 570, 55);
      } catch (e) { pre.textContent = e.message; }
    };
    root.append(
      row(button("Assemble and map", run, true), field("Scale", scaleSel)),
      h("div", { class: "t-dim" }, "Green: text, blue: data, orange: BSS, red line: the entry point, grey: the low-memory area below 0x80003100 (exception vectors and OS globals)."),
      cv, pre,
    );
    run();
  },
});
