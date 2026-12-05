// PlayStation tools: TIM images, the VRAM layout, GTE fixed point and models, SPU ADPCM and
// GPU primitives.
//
// Formats relied on (nocash PSX specs):
//   colours    15-bit 0BBBBBGGGGGRRRRR plus bit 15 STP. In textures 0x0000 is transparent;
//              any other value is drawn, and with STP set it is semi-transparent when the
//              primitive is (so opaque black is 0x8000)
//   TIM        u32 0x10; u32 flags (0-2: 0 4bpp, 1 8bpp, 2 16bpp, 3 24bpp; bit 3: CLUT follows);
//              then the CLUT block if any and the image block, each: u32 length (12 + data),
//              u16 x, u16 y, u16 width, u16 height (VRAM, in 16-bit units), the data
//   VRAM       1024x512 16-bit units. A texture page is 256x256 texels from x = 64*n, y = 0 or
//              256: 64 units wide at 4bpp, 128 at 8bpp, 256 at 15bpp
//   tpage      x/64 | (y/256)<<4 | semi<<5 | depth<<7 (0 4bpp, 1 8bpp, 2 15bpp); bits 0-8 also
//              go in GP0(E1h). clut = x/16 | y<<6
//   GTE        rotation matrix 1.3.12 (4096 = 1.0) in RT0-RT4: R11|R12<<16, R13|R21<<16,
//              R22|R23<<16, R31|R32<<16, R33; translation TRX/TRY/TRZ 32-bit; vectors 16-bit
//   SPU ADPCM  16-byte blocks: shift | filter<<4, flags (bit 0 loop end, 1 repeat, 2 loop start),
//              14 bytes = 28 4-bit samples, low nibble first. s = (n<<12)>>shift +
//              (s1*f0 + s2*f1 + 32)>>6. Pitch 4096 = 44100 Hz
//   ADSR       ADSR1: 15 attack exp, 14-10 attack shift, 9-8 attack step, 7-4 decay shift, 3-0
//              sustain level; ADSR2: 15 sustain exp, 14 sustain decrease, 12-8 sustain shift,
//              7-6 sustain step, 5 release exp, 4-0 release shift
import { register, syntax, labelFrom, packWords } from "./core.js";
import {
  h, field, row, section, button, select, number, slider, checkbox, text, fileButton, dropTarget,
  pixelCanvas, codeOutput, split, readBytes, readText,
} from "./ui.js";
import { loadImage, blankImage, quantize, scaleImage, COLOR_FORMATS } from "./image.js";
import { play, stop, decodeFile, parseWav, resample, normalize } from "./audio.js";

const BGR = COLOR_FORMATS.bgr555;
const hex = (n, d = 8) => "0x" + (n >>> 0).toString(16).toUpperCase().padStart(d, "0");
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const note = (t) => h("div", { class: "t-dim" }, t);

function toImageData(img) {
  const d = new ImageData(img.width, img.height);
  d.data.set(img.data);
  return d;
}

/** A ctx whose insert() first adds the project files the source needs. */
function withFiles(ctx, files) {
  const c = Object.create(ctx);
  c.insert = (t) => {
    for (const [name, data] of Object.entries(files())) ctx.addFile(name, data);
    ctx.insert(t);
  };
  return c;
}

function u16(b, o) { return b[o] | (b[o + 1] << 8); }
function u32(b, o) { return (b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24)) >>> 0; }

/** MIPS: copies a block to VRAM with GP0(A0h) fed by DMA 2 (block mode). $t0 = IO. Uses $t1, $t2. */
function vramCopy(src, x, y, w, hgt, what) {
  const words = Math.ceil((w * hgt) / 2);   // an odd halfword count: the GPU drops the last one
  let bs = 16;
  while (words % bs) bs >>= 1;
  return [
    `1:      lw      $t1, GPUSTAT-IO($t0)    # ${what}: wait until the GPU takes a command`,
    `        lui     $t2, 0x0400`,
    `        and     $t1, $t1, $t2`,
    `        beqz    $t1, 1b`,
    `        nop`,
    `        lui     $t1, 0xa000             # GP0(A0h): copy to VRAM`,
    `        sw      $t1, GP0-IO($t0)`,
    `        li      $t1, ${hex((y << 16) | x)}         # x ${x}, y ${y}`,
    `        sw      $t1, GP0-IO($t0)`,
    `        li      $t1, ${hex((hgt << 16) | w)}         # height, width: ${w}x${hgt} units`,
    `        sw      $t1, GP0-IO($t0)`,
    `        la      $t1, ${src}`,
    `        sw      $t1, D2_MADR-IO($t0)`,
    `        li      $t1, ${hex(((words / bs) << 16) | bs)}         # ${words / bs} blocks of ${bs} words`,
    `        sw      $t1, D2_BCR-IO($t0)`,
    `        li      $t1, 0x01000201         # from RAM, block mode, start`,
    `        sw      $t1, D2_CHCR-IO($t0)`,
    `2:      lw      $t1, D2_CHCR-IO($t0)`,
    `        lui     $t2, 0x0100`,
    `        and     $t1, $t1, $t2`,
    `        bnez    $t1, 2b                 # until the DMA is done`,
    `        nop`,
  ];
}

function vramCopyStart(label, what) {
  return [
    `# Copies ${what} to VRAM: GP0(A0h) commands fed by DMA channel 2. Uses $t0-$t2.`,
    `${label}:`,
    `        la      $t0, IO`,
    `        lw      $t1, DPCR-IO($t0)`,
    `        nop`,
    `        ori     $t1, $t1, 0x0800        # DMA 2 (GPU) on`,
    `        sw      $t1, DPCR-IO($t0)`,
    `        li      $t1, 0x04000002         # GP1(04h): DMA direction CPU -> GP0`,
    `        sw      $t1, GP1-IO($t0)`,
  ];
}

// ================================================================================== TIM

export const TIM_MODES = { 4: 0, 8: 1, 16: 2, 24: 3 };

/** An RGBA pixel -> a 15-bit texture colour with the STP / transparency rules. */
export function psxColor(r, g, b, a = 255, { blackTransparent = false, stp = false } = {}) {
  if (a < 128) return 0;
  let v = BGR.encode([r, g, b]);
  if (v === 0 && !blackTransparent) return 0x8000;      // opaque black
  if (v !== 0 && stp) v |= 0x8000;
  return v;
}

/** Texture page attribute. depth: 0 4bpp, 1 8bpp, 2 15bpp. */
export const tpageAttr = (x, y, bpp, semi = 0) => ((x >> 6) & 15) | (((y >> 8) & 1) << 4) | ((semi & 3) << 5) | ((bpp === 4 ? 0 : bpp === 8 ? 1 : 2) << 7);
/** CLUT attribute. */
export const clutAttr = (x, y) => ((x >> 4) & 63) | ((y & 511) << 6);
/** Width in VRAM units of `pixels` pixels at bpp. */
export const unitsOf = (pixels, bpp) => Math.ceil(pixels * bpp / 16);
/** Texture u, v of VRAM x, y in its page. */
export const texUV = (x, y, bpp) => ({ u: ((x & 63) * 16 / bpp) & 255, v: y & 255 });

/**
 * Builds a TIM file. image: Uint16Array of VRAM units (wUnits x h) ; clut: Uint16Array (colours
 * x rows) or null.
 */
export function makeTim({ bpp, x = 640, y = 0, wUnits, h: hgt, data, clut = null, clutX = 0, clutY = 480, clutW = 0 }) {
  const parts = [];
  const w32 = (v) => parts.push(...[v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255]);
  const w16 = (v) => parts.push(v & 255, (v >> 8) & 255);
  w32(0x10);
  w32(TIM_MODES[bpp] | (clut ? 8 : 0));
  if (clut) {
    const cw = clutW || clut.length, ch = clut.length / cw;
    w32(12 + clut.length * 2); w16(clutX); w16(clutY); w16(cw); w16(ch);
    for (const c of clut) w16(c);
  }
  w32(12 + data.length * 2); w16(x); w16(y); w16(wUnits); w16(hgt);
  for (const v of data) w16(v);
  return Uint8Array.from(parts);
}

/** Reads a TIM file. Returns { bpp, clut, image, width, height, rgba } (rgba with the first CLUT). */
export function parseTim(bytes) {
  if (bytes.length < 20 || u32(bytes, 0) !== 0x10) throw new Error("not a TIM file (id 0x10)");
  const flags = u32(bytes, 4), mode = flags & 7;
  const bpp = [4, 8, 16, 24][mode];
  if (!bpp) throw new Error(`unknown TIM pixel mode ${mode}`);
  let o = 8, clut = null;
  const block = () => {
    const len = u32(bytes, o);
    const b = { offset: o, length: len, x: u16(bytes, o + 4), y: u16(bytes, o + 6), w: u16(bytes, o + 8), h: u16(bytes, o + 10), data: bytes.subarray(o + 12, o + len) };
    o += len;
    return b;
  };
  if (flags & 8) {
    clut = block();
    clut.colors = Array.from({ length: clut.w * clut.h }, (_, i) => u16(clut.data, i * 2));
  }
  const image = block();
  const width = Math.floor(image.w * 16 / bpp), height = image.h;
  const rgba = blankImage(width, height);
  const put = (i, v) => {
    const c = BGR.decode(v & 0x7FFF);
    rgba.data.set([...c, v === 0 ? 0 : 255], i * 4);
  };
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = y * width + x;
      if (bpp === 4) put(i, clut ? clut.colors[(image.data[y * image.w * 2 + (x >> 1)] >> ((x & 1) * 4)) & 15] || 0 : 0);
      else if (bpp === 8) put(i, clut ? clut.colors[image.data[y * image.w * 2 + x]] || 0 : 0);
      else if (bpp === 16) put(i, u16(image.data, (y * image.w + x) * 2));
      else { const p = y * image.w * 2 + x * 3; rgba.data.set([image.data[p], image.data[p + 1], image.data[p + 2], 255], i * 4); }
    }
  }
  return { bpp, clut, image, width, height, rgba };
}

/**
 * Converts an image to a TIM. opts: bpp (4, 8, 16), x, y (VRAM units), clutX, clutY, dither,
 * blackTransparent, stp. The width is padded to whole VRAM units (and the data to whole words).
 */
export function convertTim(img, { bpp = 8, x = 640, y = 0, clutX = 0, clutY = 480, dither = "none", blackTransparent = false, stp = false } = {}) {
  const per = 16 / bpp;
  let wUnits = unitsOf(img.width, bpp);
  if ((wUnits * img.height) & 1) wUnits++;            // whole 32-bit words for the DMA
  const width = wUnits * per, hgt = img.height;
  const data = new Uint16Array(wUnits * hgt);
  const px = (xx, yy) => (xx < img.width ? img.data.subarray((yy * img.width + xx) * 4, (yy * img.width + xx) * 4 + 4) : [0, 0, 0, 0]);
  let clut = null, colors = 0;
  if (bpp === 16) {
    for (let yy = 0; yy < hgt; yy++) for (let xx = 0; xx < width; xx++) { const p = px(xx, yy); data[yy * wUnits + xx] = psxColor(p[0], p[1], p[2], p[3], { blackTransparent, stp }); }
  } else {
    const n = bpp === 4 ? 16 : 256;
    let hasAlpha = false;
    for (let i = 3; i < img.data.length; i += 4) if (img.data[i] < 128) { hasAlpha = true; break; }
    const q = quantize(img, n, { snap: BGR.snap, dither, transparentIndex: hasAlpha ? 0 : -1 });
    clut = new Uint16Array(n);
    q.palette.forEach((c, i) => { clut[i] = hasAlpha && i === 0 ? 0 : psxColor(c[0], c[1], c[2], 255, { blackTransparent, stp }); });
    colors = q.palette.length;
    for (let yy = 0; yy < hgt; yy++) {
      for (let xx = 0; xx < width; xx++) {
        const idx = xx < img.width ? q.indices[yy * img.width + xx] : (hasAlpha ? 0 : 0);
        const unit = yy * wUnits + Math.floor(xx / per), sh = (xx % per) * bpp;
        data[unit] |= idx << sh;
      }
    }
  }
  const bytes = makeTim({ bpp, x, y, wUnits, h: hgt, data, clut, clutX, clutY });
  return { bytes, width, wUnits, height: hgt, colors };
}

/** Source for a TIM: constants (tpage, clut, u, v, sizes), the .incbin and a VRAM loader. */
export function timSource(target, { label = "tex", file, tim, semi = 0, loader = true }) {
  const s = syntax(target);
  const im = tim.image;
  const L = [s.comment(`${label}: ${tim.width}x${tim.height} ${tim.bpp}bpp TIM at VRAM ${im.x},${im.y} (${im.w}x${im.h} units)` + (tim.clut ? `, CLUT at ${tim.clut.x},${tim.clut.y}` : ""))];
  const page = tpageAttr(im.x, im.y, tim.bpp, semi), uv = texUV(im.x, im.y, tim.bpp);
  L.push(`${label}_tpage = ${hex(page, 4)}        # texture page ${im.x >> 6}, ${im.y >> 8}, ${tim.bpp}bpp`);
  if (tim.clut) L.push(`${label}_clut = ${hex(clutAttr(tim.clut.x, tim.clut.y), 4)}`);
  L.push(`${label}_u = ${uv.u}`, `${label}_v = ${uv.v}`, `${label}_w = ${tim.width}`, `${label}_h = ${tim.height}`);
  if ((im.x & 63) * 16 / tim.bpp + tim.width > 256 || (im.y & 255) + tim.height > 256) L.push(s.comment("warning: the image crosses a texture page boundary"));
  L.push(`        .align  2`, s.incbin(label, file));
  if (loader) {
    L.push("", ...vramCopyStart(`${label}_load`, label));
    if (tim.clut) L.push(...vramCopy(`${label} + ${tim.clut.offset + 12}`, tim.clut.x, tim.clut.y, tim.clut.w, tim.clut.h, "the CLUT"));
    L.push(...vramCopy(`${label} + ${im.offset + 12}`, im.x, im.y, im.w, im.h, "the image"));
    L.push(`        lui     $t1, 0x0100             # GP0(01h): clear the texture cache`, `        sw      $t1, GP0-IO($t0)`);
    L.push(`        jr      $ra`, `        nop`);
  }
  return L.join("\n") + "\n";
}

register({
  id: "psx-tim",
  name: "TIM converter",
  group: "PlayStation graphics",
  description: "Pictures to TIM textures (4/8bpp with CLUT, 15-bit), STP and transparency, VRAM loader; opens existing TIMs",
  targets: ["psx"],
  open(ctx, root) {
    const st = { img: null, name: "", label: "tex", bpp: 8, x: 640, y: 0, clutX: 0, clutY: 480, dither: "none", blackTransparent: false, stp: false, semi: 0,
      loader: true, scale: 1, bytes: null, tim: null, imported: false };
    const canvas = pixelCanvas(64, 64, 2);
    const info = note("Drop a picture or a .tim file here.");
    const fileName = () => `${st.label}.tim`;
    const files = () => (st.bytes ? { [fileName()]: st.bytes } : {});
    const src = () => (st.tim ? timSource(ctx.target, { label: st.label, file: fileName(), tim: st.tim, semi: st.semi, loader: st.loader }) : syntax(ctx.target).comment("Choose a picture first."));
    const out = codeOutput(withFiles(ctx, files), src);
    const show = () => {
      st.tim = parseTim(st.bytes);
      const t = st.tim;
      const k = Math.max(1, Math.min(4, Math.floor(512 / Math.max(t.width, t.height))));
      canvas.setSize(t.width, t.height, k);
      canvas.put(toImageData(t.rgba));
      const uv = texUV(t.image.x, t.image.y, t.bpp);
      info.textContent = `${st.name}: ${t.width}x${t.height} ${t.bpp}bpp, ${st.bytes.length} bytes; VRAM ${t.image.x},${t.image.y} ` +
        `(${t.image.w}x${t.image.h} units), tpage ${hex(tpageAttr(t.image.x, t.image.y, t.bpp, st.semi), 4)}, u ${uv.u} v ${uv.v}` +
        (t.clut ? `, CLUT ${t.clut.x},${t.clut.y} = ${hex(clutAttr(t.clut.x, t.clut.y), 4)}` : "");
      out.refresh();
    };
    const update = () => {
      if (!st.img || st.imported) { if (st.bytes) show(); return; }
      const img = st.scale === 1 ? st.img : scaleImage(st.img, Math.max(1, Math.round(st.img.width * st.scale)), Math.max(1, Math.round(st.img.height * st.scale)));
      st.bytes = convertTim(img, st).bytes;
      show();
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const load = async (f) => {
      st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label;
      if (/\.tim$/i.test(f.name)) {
        try { st.bytes = await readBytes(f); st.imported = true; show(); } catch (e) { info.textContent = String(e.message); }
        return;
      }
      st.img = await loadImage(f); st.imported = false; update();
    };
    const num = (k, min, max) => number(st[k], { min, max, oninput: (v) => { st[k] = clamp(v | 0, min, max); update(); } });
    const left = h("div", {},
      row(fileButton("Choose a picture or TIM…", "image/*,.tim", load)),
      info,
      field("Colours", select([[4, "4bpp, 16-colour CLUT"], [8, "8bpp, 256-colour CLUT"], [16, "15-bit direct"]], 8, (v) => { st.bpp = Number(v); update(); })),
      field("Scale", select([[0.25, "25%"], [0.5, "50%"], [1, "100%"], [2, "200%"]], 1, (v) => { st.scale = Number(v); update(); })),
      field("Dither", select([["none", "none"], ["floyd", "Floyd-Steinberg"], ["ordered", "ordered"]], "none", (v) => { st.dither = v; update(); })),
      section("VRAM",
        field("Image x (units)", num("x", 0, 1023)), field("Image y", num("y", 0, 511)),
        field("CLUT x (16s)", number(st.clutX, { min: 0, max: 1008, step: 16, oninput: (v) => { st.clutX = clamp(v & ~15, 0, 1008); update(); } })),
        field("CLUT y", num("clutY", 0, 511)),
      ),
      section("Transparency",
        checkbox(false, (v) => { st.blackTransparent = v; update(); }, "black is transparent (0x0000), else opaque black is 0x8000"),
        checkbox(false, (v) => { st.stp = v; update(); }, "set STP on every colour (semi-transparent where the primitive is)"),
        field("Semi-transparency", select([[0, "B/2 + F/2"], [1, "B + F"], [2, "B - F"], [3, "B + F/4"]], 0, (v) => { st.semi = Number(v); out.refresh(); })),
        note("Transparent pixels (alpha < 50%) become 0x0000, which the GPU never draws."),
      ),
      field("Label", labelIn),
      checkbox(true, (v) => { st.loader = v; out.refresh(); }, "VRAM loader routine (GP0 A0h + DMA 2)"),
    );
    root.append(dropTarget(split(left, h("div", {}, h("div", { class: "t-scroll" }, canvas), out)), load));
  },
});

// ============================================================================ VRAM planner

/** An item's rectangle in VRAM units. */
export function itemRect(it) {
  if (it.kind === "tex") return { x: it.x, y: it.y, w: unitsOf(it.width, it.bpp), h: it.height };
  if (it.kind === "clut") return { x: it.x, y: it.y, w: it.colors, h: it.rows || 1 };
  return { x: it.x, y: it.y, w: it.width, h: it.height };
}

const overlap = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

/** Problems with a layout: [{ index, text }]. */
export function vramIssues(items) {
  const out = [];
  items.forEach((it, i) => {
    const r = itemRect(it);
    if (r.x < 0 || r.y < 0 || r.x + r.w > 1024 || r.y + r.h > 512) out.push({ index: i, text: `${it.name} goes outside VRAM` });
    if (it.kind === "tex") {
      const pageW = 256 * it.bpp / 16;
      if ((r.x & 63) + r.w > pageW) out.push({ index: i, text: `${it.name} crosses a texture page edge (x ${r.x & ~63}..${(r.x & ~63) + pageW - 1} at ${it.bpp}bpp)` });
      if ((r.y & 255) + r.h > 256) out.push({ index: i, text: `${it.name} crosses the texture page edge at y 256` });
    }
    if (it.kind === "clut" && r.x % 16) out.push({ index: i, text: `${it.name}: a CLUT's x must be a multiple of 16` });
    items.forEach((o, j) => { if (j > i && overlap(r, itemRect(o))) out.push({ index: i, text: `${it.name} overlaps ${o.name}` }); });
  });
  return out;
}

/** Constants for a layout. */
export function vramSource(target, items, { semi = 0 } = {}) {
  const s = syntax(target);
  const L = [s.comment("VRAM layout (16-bit units)")];
  for (const it of items) {
    const r = itemRect(it), n = labelFrom(it.name).toUpperCase();
    L.push(s.comment(`${it.name}: ${it.kind === "tex" ? `${it.width}x${it.height} ${it.bpp}bpp texture` : it.kind === "clut" ? `${it.colors}-colour CLUT` : `${it.width}x${it.height} frame buffer`} at ${r.x},${r.y}`));
    L.push(`${n}_X = ${r.x}`, `${n}_Y = ${r.y}`);
    if (it.kind === "tex") {
      const uv = texUV(r.x, r.y, it.bpp), tp = tpageAttr(r.x, r.y, it.bpp, it.semi ?? semi);
      L.push(`${n}_TPAGE = ${hex(tp, 4)}`, `${n}_DRAWMODE = ${hex(0xE1000200 | (tp & 0x1FF))}     # GP0(E1h) with dithering`, `${n}_U = ${uv.u}`, `${n}_V = ${uv.v}`, `${n}_W = ${it.width}`, `${n}_H = ${it.height}`);
    } else if (it.kind === "clut") {
      L.push(`${n}_CLUT = ${hex(clutAttr(r.x, r.y), 4)}`);
    } else {
      L.push(`${n}_DISPLAY = ${hex(0x05000000 | (r.y << 10) | r.x)}      # GP1(05h): show it`,
        `${n}_AREA_TL = ${hex(0xE3000000 | (r.y << 10) | r.x)}      # GP0(E3h)`,
        `${n}_AREA_BR = ${hex(0xE4000000 | ((r.y + r.h - 1) << 10) | (r.x + r.w - 1))}      # GP0(E4h)`,
        `${n}_OFFSET = ${hex(0xE5000000 | ((r.y + (r.h >> 1)) << 11) | (r.x + (r.w >> 1)))}      # GP0(E5h): 0,0 in the middle`);
    }
  }
  return L.join("\n") + "\n";
}

register({
  id: "psx-vram",
  name: "VRAM layout planner",
  group: "PlayStation graphics",
  description: "Place frame buffers, textures and CLUTs in the 1024x512 VRAM; checks overlaps and texture pages, gives tpage/clut values",
  targets: ["psx"],
  open(ctx, root) {
    const st = {
      items: [
        { kind: "fb", name: "buffer0", x: 0, y: 0, width: 320, height: 240 },
        { kind: "fb", name: "buffer1", x: 0, y: 240, width: 320, height: 240 },
        { kind: "tex", name: "texture", x: 640, y: 0, width: 256, height: 256, bpp: 8, semi: 0 },
        { kind: "clut", name: "palette", x: 0, y: 480, colors: 256 },
      ], sel: 2, snap: 16,
    };
    const S = 0.75;
    const canvas = pixelCanvas(1024, 512, S);
    const issuesBox = h("pre", { class: "t-code" });
    const listSel = h("select", { size: 6, style: { width: "100%" } });
    const fieldsBox = h("div", {});
    const out = codeOutput(ctx, () => vramSource(ctx.target, st.items));
    const COL = { fb: "80,140,240", tex: "100,210,110", clut: "240,190,60" };
    const draw = () => {
      const g = canvas.ctx;
      g.fillStyle = "#15151c"; g.fillRect(0, 0, 1024, 512);
      g.strokeStyle = "#333"; g.lineWidth = 1;
      for (let x = 64; x < 1024; x += 64) { g.beginPath(); g.moveTo(x + 0.5, 0); g.lineTo(x + 0.5, 512); g.stroke(); }
      g.beginPath(); g.moveTo(0, 256.5); g.lineTo(1024, 256.5); g.stroke();
      const bad = new Set(vramIssues(st.items).map((i) => i.index));
      st.items.forEach((it, i) => {
        const r = itemRect(it);
        g.fillStyle = `rgba(${COL[it.kind]},0.35)`; g.fillRect(r.x, r.y, r.w, r.h);
        g.strokeStyle = bad.has(i) ? "#ff4040" : i === st.sel ? "#ffffff" : `rgb(${COL[it.kind]})`;
        g.lineWidth = i === st.sel ? 2 : 1;
        g.strokeRect(r.x + 0.5, r.y + 0.5, r.w - 1, Math.max(1, r.h - 1));
        if (it.kind === "tex") {
          const pw = 256 * it.bpp / 16;
          g.setLineDash([4, 4]); g.strokeStyle = `rgba(${COL.tex},0.6)`;
          g.strokeRect((r.x & ~63) + 0.5, (r.y & 256) + 0.5, pw - 1, 255); g.setLineDash([]);
        }
        g.fillStyle = "#fff"; g.font = "12px monospace";
        g.fillText(it.name, r.x + 3, r.y + Math.min(14, Math.max(10, r.h)));
      });
    };
    const refresh = () => {
      listSel.replaceChildren(...st.items.map((it, i) => { const r = itemRect(it); return h("option", { value: String(i) }, `${it.name} (${it.kind}) ${r.x},${r.y} ${r.w}x${r.h}`); }));
      listSel.value = String(st.sel);
      const iss = vramIssues(st.items);
      const it = st.items[st.sel];
      let extra = "";
      if (it && it.kind === "tex") { const r = itemRect(it), uv = texUV(r.x, r.y, it.bpp); extra = `${it.name}: tpage ${hex(tpageAttr(r.x, r.y, it.bpp, it.semi), 4)}, u ${uv.u}, v ${uv.v}, ${r.w} units wide`; }
      if (it && it.kind === "clut") extra = `${it.name}: clut ${hex(clutAttr(it.x, it.y), 4)}`;
      issuesBox.textContent = [extra, ...iss.map((i) => "⚠ " + i.text)].filter(Boolean).join("\n") || "No problems.";
      draw(); out.refresh();
    };
    const buildFields = () => {
      const it = st.items[st.sel];
      if (!it) { fieldsBox.replaceChildren(); return; }
      const num = (k, min, max, step = 1) => number(it[k], { min, max, step, oninput: (v) => { it[k] = clamp(v | 0, min, max); refresh(); } });
      fieldsBox.replaceChildren(
        field("Name", text(it.name, (v) => { it.name = v || "item"; refresh(); })),
        field("X (units)", num("x", 0, 1023)), field("Y", num("y", 0, 511)),
        it.kind === "clut" ? field("Colours", select([[16, "16 (4bpp)"], [256, "256 (8bpp)"]], it.colors, (v) => { it.colors = Number(v); refresh(); }))
          : h("div", {}, field("Width (pixels)", num("width", 1, 1024)), field("Height", num("height", 1, 512))),
        it.kind === "tex" ? h("div", {},
          field("Depth", select([[4, "4bpp"], [8, "8bpp"], [16, "15-bit"]], it.bpp, (v) => { it.bpp = Number(v); refresh(); })),
          field("Semi-transparency", select([[0, "B/2+F/2"], [1, "B+F"], [2, "B-F"], [3, "B+F/4"]], it.semi || 0, (v) => { it.semi = Number(v); refresh(); }))) : null,
      );
    };
    listSel.addEventListener("change", () => { st.sel = Number(listSel.value); buildFields(); refresh(); });
    let drag = null;
    canvas.addEventListener("mousedown", (e) => {
      const [px, py] = canvas.pixelAt(e);
      for (let i = st.items.length - 1; i >= 0; i--) {
        const r = itemRect(st.items[i]);
        if (px >= r.x && py >= r.y && px < r.x + r.w && py < r.y + Math.max(r.h, 4)) { st.sel = i; drag = [px - r.x, py - r.y]; buildFields(); refresh(); return; }
      }
    });
    canvas.addEventListener("mousemove", (e) => {
      if (!drag || !e.buttons) { drag = null; return; }
      const [px, py] = canvas.pixelAt(e);
      const it = st.items[st.sel], r = itemRect(it);
      const sn = it.kind === "clut" ? Math.max(16, st.snap) : st.snap;
      it.x = clamp(Math.round((px - drag[0]) / sn) * sn, 0, 1024 - r.w);
      it.y = clamp(Math.round((py - drag[1]) / (it.kind === "clut" ? 1 : st.snap)) * (it.kind === "clut" ? 1 : st.snap), 0, 512 - r.h);
      buildFields(); refresh();
    });
    const add = (it) => { st.items.push(it); st.sel = st.items.length - 1; buildFields(); refresh(); };
    const addTim = async (f) => {
      try {
        const t = parseTim(await readBytes(f));
        const n = labelFrom(f.name);
        add({ kind: "tex", name: n, x: t.image.x, y: t.image.y, width: t.width, height: t.height, bpp: t.bpp === 24 ? 16 : t.bpp, semi: 0 });
        if (t.clut) add({ kind: "clut", name: n + "_clut", x: t.clut.x, y: t.clut.y, colors: t.clut.w, rows: t.clut.h });
      } catch (e) { ctx.toast(String(e.message)); }
    };
    const left = h("div", {},
      row(button("+ Frame buffer", () => add({ kind: "fb", name: `buffer${st.items.length}`, x: 0, y: 0, width: 320, height: 240 })),
        button("+ Texture", () => add({ kind: "tex", name: `tex${st.items.length}`, x: 512, y: 256, width: 64, height: 64, bpp: 4, semi: 0 })),
        button("+ CLUT", () => add({ kind: "clut", name: `clut${st.items.length}`, x: 0, y: 496, colors: 16 }))),
      row(fileButton("+ From a TIM…", ".tim", addTim), button("Delete", () => { if (st.items.length) { st.items.splice(st.sel, 1); st.sel = Math.max(0, st.sel - 1); buildFields(); refresh(); } })),
      listSel, fieldsBox,
      field("Snap (units)", select([1, 4, 8, 16, 32, 64], 16, (v) => { st.snap = Number(v); })),
      note("Dashed: the texture page a texture is drawn from. Red: a problem."),
    );
    root.append(split(left, h("div", {}, h("div", { class: "t-scroll" }, canvas), issuesBox, out)));
    buildFields(); refresh();
  },
});

// ============================================================================ GTE

/** 1.3.12 fixed point, as a signed 16-bit value. */
export const fx12 = (v) => clamp(Math.round(v * 4096), -32768, 32767);

const matMul = (a, b) => a.map((r) => [0, 1, 2].map((j) => r[0] * b[0][j] + r[1] * b[1][j] + r[2] * b[2][j]));

/** M = Rz * Ry * Rx * S for angles in degrees (applied x first) and scales. */
export function rotationMatrix(ax = 0, ay = 0, az = 0, sx = 1, sy = 1, sz = 1) {
  const r = (d) => d * Math.PI / 180;
  const [cx, sxn, cy, syn, cz, szn] = [Math.cos(r(ax)), Math.sin(r(ax)), Math.cos(r(ay)), Math.sin(r(ay)), Math.cos(r(az)), Math.sin(r(az))];
  const Rx = [[1, 0, 0], [0, cx, -sxn], [0, sxn, cx]];
  const Ry = [[cy, 0, syn], [0, 1, 0], [-syn, 0, cy]];
  const Rz = [[cz, -szn, 0], [szn, cz, 0], [0, 0, 1]];
  return matMul(matMul(matMul(Rz, Ry), Rx), [[sx, 0, 0], [0, sy, 0], [0, 0, sz]]);
}

/** The five RT words of a 1.3.12 matrix. */
export function gteMatrixWords(m) {
  const q = m.map((r) => r.map(fx12));
  const p = (lo, hi) => ((lo & 0xFFFF) | ((hi & 0xFFFF) << 16)) >>> 0;
  return [p(q[0][0], q[0][1]), p(q[0][2], q[1][0]), p(q[1][1], q[1][2]), p(q[2][0], q[2][1]), q[2][2] & 0xFFFF];
}

/** A matrix and translation as data and a routine loading them into the GTE (RT, TR). */
export function gteSource(target, { label = "matrix", m, t = [0, 0, 0], code = true }) {
  const s = syntax(target);
  const q = m.map((r) => r.map(fx12));
  const words = gteMatrixWords(m);
  const L = [s.comment(`${label}: rotation matrix in 1.3.12 (4096 = 1.0), then TRX, TRY, TRZ`)];
  q.forEach((r) => L.push(s.comment(`  ${r.map((v) => String(v).padStart(6)).join(" ")}   (${r.map((v) => (v / 4096).toFixed(4)).join(", ")})`)));
  L.push(`        .align  2`, `${label}:`);
  L.push(`        .word   ${words.map((w) => hex(w)).join(", ")}  # R11|R12, R13|R21, R22|R23, R31|R32, R33`);
  L.push(`        .word   ${t.map((v) => Math.round(v)).join(", ")}  # TRX, TRY, TRZ`);
  if (code) {
    L.push("", s.comment(`Loads ${label} into the GTE: RT0-RT4 and TRX-TRZ (control registers 0-7). Uses $t0-$t2.`), `${label}_load:`, `        la      $t0, ${label}`);
    // two registers in turn so each load's delay slot is filled
    L.push(`        lw      $t1, 0($t0)`, `        lw      $t2, 4($t0)`);
    for (let i = 0; i < 8; i++) {
      const r = i & 1 ? "$t2" : "$t1";
      L.push(`        ctc2    ${r}, $${i}`);
      if (i + 2 < 8) L.push(`        lw      ${r}, ${(i + 2) * 4}($t0)`);
    }
    L.push(`        jr      $ra`, `        nop`);
  }
  return L.join("\n") + "\n";
}

/** Reads an OBJ model: vertices (with optional colours), normals and faces (polygons fanned into triangles). */
export function parseObj(src) {
  const v = [], vc = [], vn = [], faces = [];
  for (const raw of src.split(/\r?\n/)) {
    const line = raw.replace(/#.*/, "").trim();
    if (!line) continue;
    const [k, ...a] = line.split(/\s+/);
    if (k === "v") { v.push(a.slice(0, 3).map(Number)); if (a.length >= 6) vc.push(a.slice(3, 6).map(Number)); }
    else if (k === "vn") vn.push(a.slice(0, 3).map(Number));
    else if (k === "f") {
      const idx = a.map((p) => {
        const [vi, , ni] = p.split("/");
        const fix = (n, len) => (n ? (Number(n) < 0 ? len + Number(n) : Number(n) - 1) : -1);
        return [fix(vi, v.length), fix(ni, vn.length)];
      });
      for (let i = 1; i + 1 < idx.length; i++) faces.push({ v: [idx[0][0], idx[i][0], idx[i + 1][0]], n: [idx[0][1], idx[i][1], idx[i + 1][1]] });
    }
  }
  return { vertices: v, colors: vc.length === v.length ? vc : null, normals: vn, faces };
}

/**
 * OBJ (y up, z towards the viewer, counter-clockwise faces) -> the GTE's axes (y down, z away)
 * scaled so the largest coordinate is `size`, faces clockwise on screen as NCLIP wants them.
 * Returns { vertices: [[x,y,z]] ints, faces: [[a,b,c]], normals: [[x,y,z]] 1.3.12 per vertex, colors }.
 */
export function prepareModel(obj, { size = 100, flip = true, reverse = true, center = true } = {}) {
  const V = obj.vertices;
  let c = [0, 0, 0];
  if (center && V.length) {
    const lo = [0, 1, 2].map((k) => Math.min(...V.map((p) => p[k]))), hi = [0, 1, 2].map((k) => Math.max(...V.map((p) => p[k])));
    c = lo.map((l, k) => (l + hi[k]) / 2);
  }
  const max = Math.max(1e-9, ...V.map((p) => Math.max(...p.map((x, k) => Math.abs(x - c[k])))));
  const k = size / max;
  const axis = (p) => (flip ? [p[0], -p[1], -p[2]] : p);
  const vertices = V.map((p) => axis(p.map((x, i) => (x - c[i]) * k)).map((x) => clamp(Math.round(x), -32768, 32767)));
  const faces = obj.faces.map((f) => (reverse ? [f.v[0], f.v[2], f.v[1]] : f.v.slice()));
  // vertex normals: the file's, averaged per vertex, or from the faces
  const acc = V.map(() => [0, 0, 0]);
  const fromFile = obj.normals.length && obj.faces.every((f) => f.n.every((n) => n >= 0));
  obj.faces.forEach((f, fi) => {
    if (fromFile) f.n.forEach((n, j) => { const nn = axis(obj.normals[n]); acc[f.v[j]] = acc[f.v[j]].map((x, i) => x + nn[i]); });
    else {
      const [a, b, cc] = faces[fi].map((i) => vertices[i]);
      const u = [0, 1, 2].map((i) => b[i] - a[i]), w = [0, 1, 2].map((i) => cc[i] - a[i]);
      // clockwise on screen (y down) seen from outside: (b-a) x (c-a) points away from the viewer, i.e. outwards
      const n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
      f.v.forEach((vi) => { acc[vi] = acc[vi].map((x, i) => x + n[i]); });
    }
  });
  const normals = acc.map((n) => { const l = Math.hypot(...n) || 1; return n.map((x) => fx12(x / l)); });
  const colors = obj.colors ? obj.colors.map((cl) => cl.map((x) => clamp(Math.round(x <= 1 ? x * 255 : x), 0, 255))) : null;
  return { vertices, faces, normals, colors };
}

/** A model as tables in the cube demo's layout: .half x, y, z, 0 per vertex, .byte a, b, c, 0 per triangle. */
export function modelSource(target, model, { label = "model", normals = true, colors = true } = {}) {
  const s = syntax(target);
  const big = model.vertices.length > 256;
  const L = [s.comment(`${label}: ${model.vertices.length} vertices, ${model.faces.length} triangles (corners clockwise on screen when facing the camera)`)];
  L.push(`${label}_vertex_count = ${model.vertices.length}`, `${label}_triangle_count = ${model.faces.length}`);
  L.push(`        .align  2`, s.comment("x, y, z, 0 (VXY and VZ for the GTE)"), `${label}_vertices:`);
  for (const p of model.vertices) L.push(`        .half   ${p.join(", ")}, 0`);
  L.push(s.comment(`the corners of each triangle, ${big ? "16" : "8"}-bit vertex numbers`), `${label}_triangles:`);
  for (const f of model.faces) L.push(`        ${big ? ".half" : ".byte"}   ${f.join(", ")}, 0`);
  if (normals) {
    L.push(`        .align  2`, s.comment("vertex normals in 1.3.12 (for NCS / NCDS lighting)"), `${label}_normals:`);
    for (const n of model.normals) L.push(`        .half   ${n.join(", ")}, 0`);
  }
  if (colors && model.colors) {
    L.push(`        .align  2`, s.comment("vertex colours, 0x00BBGGRR"), `${label}_colours:`);
    for (const [r, g, b] of model.colors) L.push(`        .word   ${hex((b << 16) | (g << 8) | r)}`);
  }
  return L.join("\n") + "\n";
}

/** Projects like RTPS (H/z) after the matrix and translation. Returns [[sx, sy, z]]. */
export function project(vertices, m, t, H = 200) {
  return vertices.map((p) => {
    const x = m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + t[0];
    const y = m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + t[1];
    const z = m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + t[2];
    const zz = Math.max(1, z);
    return [x * H / zz, y * H / zz, z];
  });
}

/** NCLIP: > 0 when the corners go clockwise on screen. */
export const nclip = (a, b, c) => (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);

const CUBE_OBJ = `# a cube
v -1 -1 -1
v 1 -1 -1
v 1 1 -1
v -1 1 -1
v -1 -1 1
v 1 -1 1
v 1 1 1
v -1 1 1
f 1 4 3 2
f 5 6 7 8
f 1 5 8 4
f 2 3 7 6
f 4 8 7 3
f 1 2 6 5
`;

register({
  id: "psx-gte",
  name: "GTE fixed point & models",
  group: "PlayStation 3D",
  description: "Rotation/scale matrices and translations in GTE formats (1.3.12), and OBJ models as vertex/triangle tables with a wireframe preview",
  targets: ["psx"],
  open(ctx, root) {
    const st = { ax: 20, ay: 30, az: 0, sx: 1, sy: 1, sz: 1, tx: 0, ty: 0, tz: 600, label: "matrix",
      obj: parseObj(CUBE_OBJ), name: "cube", mlabel: "model", size: 100, flip: true, reverse: true, normals: true, cull: true, H: 200 };
    let model = prepareModel(st.obj, st);
    const canvas = pixelCanvas(320, 240, 2);
    const info = note("");
    const matText = h("pre", { class: "t-code" });
    const outM = codeOutput(ctx, () => gteSource(ctx.target, { label: st.label, m: rotationMatrix(st.ax, st.ay, st.az, st.sx, st.sy, st.sz), t: [st.tx, st.ty, st.tz] }));
    const outO = codeOutput(ctx, () => modelSource(ctx.target, model, { label: st.mlabel, normals: st.normals }));
    const draw = () => {
      const m = rotationMatrix(st.ax, st.ay, st.az, st.sx, st.sy, st.sz).map((r) => r.map((v) => fx12(v) / 4096));
      const P = project(model.vertices, m, [st.tx, st.ty, st.tz], st.H);
      const g = canvas.ctx;
      g.fillStyle = "#15151c"; g.fillRect(0, 0, 320, 240);
      g.save(); g.translate(160, 120);
      let shown = 0;
      for (const f of model.faces) {
        const [a, b, c] = f.map((i) => P[i]);
        if (!a || !b || !c || a[2] <= 0 || b[2] <= 0 || c[2] <= 0) continue;
        const front = nclip(a, b, c) > 0;
        if (!front && st.cull) continue;
        shown += front;
        g.strokeStyle = front ? "#7dff4f" : "#444";
        g.beginPath(); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); g.lineTo(c[0], c[1]); g.closePath(); g.stroke();
      }
      g.restore();
      info.textContent = `${st.name}: ${model.vertices.length} vertices, ${model.faces.length} triangles, ${shown} facing the camera. Drag to rotate.`;
      const q = m.map((r) => r.map((v) => Math.round(v * 4096)));
      matText.textContent = q.map((r) => r.map((v) => String(v).padStart(6)).join(" ")).join("\n") +
        `\nRT words: ${gteMatrixWords(rotationMatrix(st.ax, st.ay, st.az, st.sx, st.sy, st.sz)).map((w) => hex(w)).join(" ")}`;
    };
    const update = () => { draw(); outM.refresh(); };
    const remodel = () => { model = prepareModel(st.obj, st); draw(); outO.refresh(); };
    let drag = null;
    const sliders = {};
    canvas.addEventListener("mousedown", (e) => { drag = [e.clientX, e.clientY, st.ax, st.ay]; });
    canvas.addEventListener("mousemove", (e) => {
      if (!drag || !e.buttons) { drag = null; return; }
      st.ay = ((drag[3] - (e.clientX - drag[0]) + 540) % 360) - 180;
      st.ax = clamp(drag[2] + (e.clientY - drag[1]), -180, 180);
      sliders.ax.set(Math.round(st.ax)); sliders.ay.set(Math.round(st.ay));
      update();
    });
    const sl = (k, min, max, step = 1, fmt) => (sliders[k] = slider(st[k], { min, max, step, format: fmt, oninput: (v) => { st[k] = v; update(); } }));
    const num = (k) => number(st[k], { oninput: (v) => { st[k] = v; update(); } });
    const loadObj = async (f) => { st.obj = parseObj(await readText(f)); st.name = f.name; st.mlabel = labelFrom(f.name); mlabelIn.value = st.mlabel; remodel(); };
    const mlabelIn = text(st.mlabel, (v) => { st.mlabel = labelFrom(v); outO.refresh(); });
    const left = h("div", {},
      section("Matrix",
        field("Angle x (°)", sl("ax", -180, 180)), field("Angle y (°)", sl("ay", -180, 180)), field("Angle z (°)", sl("az", -180, 180)),
        field("Scale x", sl("sx", 0.1, 4, 0.05, (v) => v.toFixed(2))), field("Scale y", sl("sy", 0.1, 4, 0.05, (v) => v.toFixed(2))), field("Scale z", sl("sz", 0.1, 4, 0.05, (v) => v.toFixed(2))),
        field("Translation x", num("tx")), field("Translation y", num("ty")), field("Translation z", num("tz")),
        field("H (projection)", number(st.H, { min: 1, oninput: (v) => { st.H = v; update(); } })),
        field("Label", text(st.label, (v) => { st.label = labelFrom(v); outM.refresh(); })),
        note("M = Rz·Ry·Rx·S. Elements above 7.999 do not fit in 1.3.12 and are clamped."),
      ),
      section("Model",
        row(fileButton("Load an OBJ…", ".obj", loadObj), button("Cube", () => { st.obj = parseObj(CUBE_OBJ); st.name = "cube"; remodel(); })),
        field("Size (largest coordinate)", number(st.size, { min: 1, max: 32767, oninput: (v) => { st.size = clamp(v, 1, 32767); remodel(); } })),
        checkbox(true, (v) => { st.flip = v; remodel(); }, "convert axes (OBJ y up, z out -> y down, z away)"),
        checkbox(true, (v) => { st.reverse = v; remodel(); }, "reverse winding (OBJ is counter-clockwise)"),
        checkbox(true, (v) => { st.normals = v; outO.refresh(); }, "vertex normals"),
        checkbox(true, (v) => { st.cull = v; draw(); }, "hide back faces (NCLIP <= 0)"),
        field("Label", mlabelIn),
      ),
    );
    root.append(dropTarget(split(left, h("div", {}, canvas, info, matText, outM, outO)), loadObj));
    update(); outO.refresh();
  },
});

// ============================================================================ SPU ADPCM

export const ADPCM_FILTERS = [[0, 0], [60, 0], [115, -52], [98, -55], [122, -60]];

/** Decodes one block's samples given the history [s1, s2] (updated in place). */
function decodeBlock(b, o, hist, out, at) {
  let shift = b[o] & 15;
  if (shift > 12) shift = 9;
  const f = ADPCM_FILTERS[Math.min(4, (b[o] >> 4) & 7)];
  for (let i = 0; i < 28; i++) {
    let n = (b[o + 2 + (i >> 1)] >> ((i & 1) * 4)) & 15;
    if (n >= 8) n -= 16;
    let s = ((n << 12) >> shift) + ((hist[0] * f[0] + hist[1] * f[1] + 32) >> 6);
    s = clamp(s, -32768, 32767);
    hist[1] = hist[0]; hist[0] = s;
    out[at + i] = s;
  }
}

/** ADPCM bytes -> { samples: Int16Array, loopStart (sample, or -1), end: samples until the end flag }. */
export function decodeAdpcm(bytes) {
  const blocks = Math.floor(bytes.length / 16);
  const out = new Int16Array(blocks * 28);
  const hist = [0, 0];
  let loopStart = -1, end = blocks * 28, repeat = false;
  for (let k = 0; k < blocks; k++) {
    const fl = bytes[k * 16 + 1];
    if (fl & 4 && loopStart < 0) loopStart = k * 28;
    decodeBlock(bytes, k * 16, hist, out, k * 28);
    if (fl & 1) { end = (k + 1) * 28; repeat = !!(fl & 2); break; }
  }
  return { samples: out.subarray(0, end), loopStart, repeat };
}

/**
 * Encodes 16-bit samples (Int16Array or -1..1 floats) as SPU ADPCM. For each 28-sample block every
 * filter and the two best shifts are tried against the real decoder, keeping the least error.
 * loopStart: sample where the loop starts (rounded down to a block), or -1 for a one-shot sound
 * (its last block ends and mutes the voice). The result is padded with silent blocks to a
 * multiple of 64 bytes (for DMA in 16-word blocks).
 */
export function encodeAdpcm(input, { loopStart = -1 } = {}) {
  const pcm = input instanceof Int16Array ? input : Int16Array.from(input, (v) => clamp(Math.round(v * 32767), -32768, 32767));
  const blocks = Math.max(1, Math.ceil(pcm.length / 28));
  const total = Math.ceil(blocks / 4) * 4;
  const out = new Uint8Array(total * 16);
  let s1 = 0, s2 = 0;
  const nib = new Int8Array(28);
  for (let k = 0; k < blocks; k++) {
    const x = new Int32Array(28);
    for (let i = 0; i < 28; i++) x[i] = pcm[k * 28 + i] || 0;
    let best = null;
    for (let fi = 0; fi < 5; fi++) {
      const [f0, f1] = ADPCM_FILTERS[fi];
      // the residual range with an ideal history decides the shift
      let p1 = s1, p2 = s2, maxR = 0;
      for (let i = 0; i < 28; i++) { const r = x[i] - ((p1 * f0 + p2 * f1 + 32) >> 6); maxR = Math.max(maxR, r < 0 ? -r - 1 : r); p2 = p1; p1 = x[i]; }
      let e = 0;
      while (e < 12 && (maxR >> e) > 7) e++;
      for (const ex of [e, Math.min(12, e + 1)]) {
        const shift = 12 - ex;
        let h1 = s1, h2 = s2, err = 0;
        const n = new Int8Array(28);
        for (let i = 0; i < 28; i++) {
          const pred = (h1 * f0 + h2 * f1 + 32) >> 6;
          let q = Math.round((x[i] - pred) / (1 << ex));
          q = clamp(q, -8, 7);
          const d = clamp(((q << 12) >> shift) + pred, -32768, 32767);
          err += (x[i] - d) * (x[i] - d);
          n[i] = q; h2 = h1; h1 = d;
        }
        if (!best || err < best.err) best = { err, fi, shift, n, h1, h2 };
      }
    }
    const o = k * 16;
    out[o] = (best.fi << 4) | best.shift;
    let fl = 0;
    if (loopStart >= 0 && k === Math.floor(loopStart / 28)) fl |= 4;
    if (k === blocks - 1) fl |= loopStart >= 0 ? 3 : 1;
    out[o + 1] = fl;
    nib.set(best.n);
    for (let i = 0; i < 14; i++) out[o + 2 + i] = (nib[i * 2] & 15) | ((nib[i * 2 + 1] & 15) << 4);
    s1 = best.h1; s2 = best.h2;
  }
  return out;
}

/** SPU pitch for a sample rate (4096 = 44100 Hz, at most 0x3FFF). */
export const spuPitch = (rate) => clamp(Math.round(rate * 4096 / 44100), 0, 0x3FFF);

export const DEFAULT_ADSR = { attackExp: false, attackShift: 0, attackStep: 0, decayShift: 0, sustainLevel: 15, sustainExp: false, sustainDown: true, sustainShift: 31, sustainStep: 3, releaseExp: false, releaseShift: 10 };

/** ADSR1 and ADSR2 from their fields. */
export function adsrRegs(a) {
  const a1 = (a.attackExp ? 0x8000 : 0) | ((a.attackShift & 31) << 10) | ((a.attackStep & 3) << 8) | ((a.decayShift & 15) << 4) | (a.sustainLevel & 15);
  const a2 = (a.sustainExp ? 0x8000 : 0) | (a.sustainDown ? 0x4000 : 0) | ((a.sustainShift & 31) << 8) | ((a.sustainStep & 3) << 6) | (a.releaseExp ? 0x20 : 0) | (a.releaseShift & 31);
  return [a1, a2];
}

/**
 * The envelope level (0..0x7FFF) at each 44.1 kHz tick: key on, key off after `hold` ticks.
 * Each phase: cycles = 1 << max(0, shift - 11), step = value << max(0, 11 - shift); exponential
 * increase above 0x6000 waits 4 times longer, exponential decrease scales the step by level/0x8000.
 */
export function adsrEnvelope(a, hold, total) {
  const out = new Float32Array(total);
  let level = 0, phase = 0, wait = 0;
  const sus = Math.min(0x7FFF, ((a.sustainLevel & 15) + 1) * 0x800);
  for (let t = 0; t < total; t++) {
    if (t === hold) { phase = 3; wait = 0; }
    let exp, inc, shift, step;
    if (phase === 0) { exp = a.attackExp; inc = true; shift = a.attackShift; step = 7 - a.attackStep; }
    else if (phase === 1) { exp = true; inc = false; shift = a.decayShift; step = -8; }
    else if (phase === 2) { exp = a.sustainExp; inc = !a.sustainDown; shift = a.sustainShift; step = inc ? 7 - a.sustainStep : -8 + a.sustainStep; }
    else { exp = a.releaseExp; inc = false; shift = a.releaseShift; step = -8; }
    if (wait > 0) wait--;
    else {
      let cycles = 1 << Math.max(0, shift - 11);
      let st = step << Math.max(0, 11 - shift);
      if (exp && inc && level > 0x6000) cycles *= 4;
      if (exp && !inc) st = Math.trunc(st * level / 0x8000);
      level = clamp(level + st, 0, 0x7FFF);
      wait = cycles - 1;
      if (phase === 0 && level >= 0x7FFF) phase = 1;
      if (phase === 1 && level <= sus) phase = 2;
    }
    out[t] = level / 0x7FFF;
  }
  return out;
}

/** Source for an ADPCM sample: constants, the .incbin, a DMA 4 upload and a voice start routine. */
export function adpcmSource(target, { label = "sample", file, size, rate, adsr = DEFAULT_ADSR, spuAddr = 0x1010, loopOffset = -1, voice = 0, code = true }) {
  const s = syntax(target);
  const [a1, a2] = adsrRegs(adsr);
  const pitch = spuPitch(rate);
  const L = [s.comment(`${label}: ${size} bytes of SPU ADPCM (${size / 16} blocks), ${rate} Hz, at SPU RAM ${hex(spuAddr, 5)}` + (loopOffset >= 0 ? `, loops from byte ${loopOffset}` : ", one-shot"))];
  L.push(`${label}_addr = ${hex(spuAddr, 5)}`, `${label}_size = ${size}`, `${label}_pitch = ${hex(pitch, 4)}       # ${rate} Hz`, `${label}_adsr1 = ${hex(a1, 4)}`, `${label}_adsr2 = ${hex(a2, 4)}`);
  if (loopOffset >= 0) L.push(`${label}_loop = ${loopOffset}`);
  L.push(`        .align  4`, s.incbin(label, file));
  if (code) {
    L.push("", s.comment(`Copies ${label} to SPU RAM with DMA 4 (turns the SPU on). Uses $t0-$t2.`), `${label}_upload:`,
      `        la      $t0, IO`,
      `        lw      $t1, DPCR-IO($t0)`,
      `        lui     $t2, 0x0008             # DMA 4 (SPU) on`,
      `        or      $t1, $t1, $t2`,
      `        sw      $t1, DPCR-IO($t0)`,
      `        li      $t1, 4                  # normal transfers (1F801DACh)`,
      `        sh      $t1, 0xdac($t0)`,
      `        li      $t1, ${label}_addr / 8   # transfer address in 8-byte units (1F801DA6h)`,
      `        sh      $t1, 0xda6($t0)`,
      `        lhu     $t1, SPU_CNT-IO($t0)`,
      `        nop`,
      `        andi    $t1, $t1, 0x3fcf`,
      `        ori     $t1, $t1, 0xc020        # SPU on, unmuted, transfer mode: DMA write`,
      `        sh      $t1, SPU_CNT-IO($t0)`,
      `1:      lhu     $t2, SPU_STAT-IO($t0)   # until SPUSTAT shows the mode`,
      `        nop`,
      `        andi    $t2, $t2, 0x30`,
      `        xori    $t2, $t2, 0x20`,
      `        bnez    $t2, 1b`,
      `        nop`,
      `        la      $t1, ${label}`,
      `        sw      $t1, D4_MADR-IO($t0)`,
      `        li      $t1, ${hex(((size / 64) << 16) | 16)}         # ${size / 64} blocks of 16 words`,
      `        sw      $t1, D4_BCR-IO($t0)`,
      `        li      $t1, 0x01000201         # from RAM, block mode, start`,
      `        sw      $t1, D4_CHCR-IO($t0)`,
      `2:      lw      $t1, D4_CHCR-IO($t0)`,
      `        lui     $t2, 0x0100`,
      `        and     $t1, $t1, $t2`,
      `        bnez    $t1, 2b`,
      `        nop`,
      `        lhu     $t1, SPU_CNT-IO($t0)`,
      `        nop`,
      `        andi    $t1, $t1, 0xffcf        # transfers off`,
      `        jr      $ra`,
      `        sh      $t1, SPU_CNT-IO($t0)`);
    L.push("", s.comment(`Plays ${label} on voice ${voice}: volume, pitch, address, envelope, key on. Uses $t0, $t1.`), `${label}_play:`,
      `        la      $t0, SPU + ${voice * 16}`,
      `        li      $t1, 0x3fff`,
      `        sh      $t1, 0($t0)             # volume left`,
      `        sh      $t1, 2($t0)             # volume right`,
      `        li      $t1, ${label}_pitch`,
      `        sh      $t1, 4($t0)`,
      `        li      $t1, ${label}_addr / 8`,
      `        sh      $t1, 6($t0)             # start address`,
      `        li      $t1, ${label}_adsr1`,
      `        sh      $t1, 8($t0)`,
      `        li      $t1, ${label}_adsr2`,
      `        sh      $t1, 10($t0)`,
      `        la      $t0, SPU_KEY_ON${voice >= 16 ? " + 2" : ""}`,
      `        li      $t1, ${1 << (voice & 15)}`,
      `        jr      $ra`,
      `        sh      $t1, 0($t0)             # key on voice ${voice}`);
  }
  return L.join("\n") + "\n";
}

/** What the voice plays: decoded samples stepped at pitch/4096 per 44.1 kHz tick, times the envelope. */
function spuRender(dec, pitch, adsr, seconds) {
  const n = Math.round(seconds * 44100), out = new Float32Array(n);
  const hold = Math.round(n * 0.75);
  const env = adsrEnvelope(adsr, hold, n);
  let pos = 0;
  const len = dec.samples.length;
  for (let i = 0; i < n; i++) {
    let p = Math.floor(pos);
    if (p >= len) { if (dec.repeat && dec.loopStart >= 0) { pos = dec.loopStart + (pos - len); p = Math.floor(pos); } else break; }
    const a = dec.samples[p], b = dec.samples[Math.min(len - 1, p + 1)], f = pos - p;
    out[i] = (a + (b - a) * f) / 32768 * env[i];
    pos += pitch / 4096;
  }
  return out;
}

async function loadSound(f) {
  const b = await readBytes(f);
  try { return parseWav(b); } catch (e) { return decodeFile(f); }
}

register({
  id: "psx-adpcm",
  name: "SPU ADPCM encoder",
  group: "PlayStation sound",
  description: "Sound files to SPU ADPCM with loop points, decoder preview, pitch value and an ADSR envelope designer",
  targets: ["psx"],
  open(ctx, root) {
    const st = { src: null, name: "", label: "sample", rate: 22050, loop: false, loopAt: 0, adsr: { ...DEFAULT_ADSR }, spuAddr: 0x1010, voice: 0, bytes: null, dec: null };
    const wave = pixelCanvas(480, 100, 1);
    const envC = pixelCanvas(480, 100, 1);
    const info = note("Drop a WAV (or any sound the browser can read) here.");
    const regs = h("pre", { class: "t-code" });
    const fileName = () => `${st.label}.vag`;
    const files = () => (st.bytes ? { [fileName()]: st.bytes } : {});
    const loopOffset = () => (st.loop ? Math.floor(st.loopAt * st.rate / 28) * 16 : -1);
    const src = () => (st.bytes ? adpcmSource(ctx.target, { label: st.label, file: fileName(), size: st.bytes.length, rate: st.rate, adsr: st.adsr, spuAddr: st.spuAddr, loopOffset: loopOffset(), voice: st.voice })
      : syntax(ctx.target).comment("Choose a sound first."));
    const out = codeOutput(withFiles(ctx, files), src);
    const plot = (c, data, marks = [], color = "#7dff4f", centred = true) => {
      const g = c.ctx, W = c.width, H = c.height;
      g.fillStyle = "#181820"; g.fillRect(0, 0, W, H);
      g.fillStyle = color;
      const n = data.length;
      for (let x = 0; x < W && n; x++) {
        let lo = Infinity, hi = -Infinity;
        const a = Math.floor(x * n / W), b = Math.max(a + 1, Math.floor((x + 1) * n / W));
        for (let i = a; i < b && i < n; i++) { lo = Math.min(lo, data[i]); hi = Math.max(hi, data[i]); }
        if (centred) g.fillRect(x, (1 - hi) * H / 2, 1, Math.max(1, (hi - lo) * H / 2));
        else g.fillRect(x, (1 - hi) * (H - 1), 1, Math.max(1, (hi - lo) * (H - 1)));
      }
      g.fillStyle = "#ff5"; for (const m of marks) g.fillRect(Math.round(m * W), 0, 1, H);
    };
    const drawEnv = () => {
      const n = 44100 * 3;
      plot(envC, adsrEnvelope(st.adsr, Math.round(n * 0.6), n), [0.6], "#5af", false);
      const [a1, a2] = adsrRegs(st.adsr);
      regs.textContent = `ADSR1 ${hex(a1, 4)}  ADSR2 ${hex(a2, 4)}  pitch ${hex(spuPitch(st.rate), 4)} (${st.rate} Hz)` +
        (st.rate > 176400 ? "  ⚠ above the SPU's 4x limit" : "") + "\nEnvelope: 3 s, key off at the yellow line.";
    };
    const update = () => {
      drawEnv();
      if (st.src) {
        const s = normalize(resample(st.src.samples, st.src.rate, st.rate), 0.95);
        st.bytes = encodeAdpcm(s, { loopStart: st.loop ? Math.floor(st.loopAt * st.rate) : -1 });
        st.dec = decodeAdpcm(st.bytes);
        const d = Float32Array.from(st.dec.samples, (v) => v / 32768);
        let err = 0;
        for (let i = 0; i < s.length; i++) err += (s[i] - (d[i] || 0)) ** 2;
        plot(wave, d, st.loop && st.dec.loopStart >= 0 ? [st.dec.loopStart / d.length] : []);
        info.textContent = `${st.name}: ${(s.length / st.rate).toFixed(2)} s -> ${st.bytes.length} bytes (${(st.bytes.length / (s.length * 2) * 100).toFixed(0)}% of 16-bit), ` +
          `SNR ${(10 * Math.log10(s.reduce((a, v) => a + v * v, 0) / Math.max(1e-12, err))).toFixed(1)} dB`;
      }
      out.refresh();
    };
    const labelIn = text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); });
    const load = async (f) => { st.src = await loadSound(f); st.name = f.name; st.label = labelFrom(f.name); labelIn.value = st.label; update(); };
    const a = st.adsr;
    const asl = (k, max, fmt) => slider(a[k], { min: 0, max, format: fmt, oninput: (v) => { a[k] = v; drawEnv(); out.refresh(); } });
    const ach = (k, t) => checkbox(a[k], (v) => { a[k] = v; drawEnv(); out.refresh(); }, t);
    const left = h("div", {},
      row(fileButton("Choose a sound…", "audio/*,.wav", load),
        button("▶ Decoded", () => { if (st.dec) play(Float32Array.from(st.dec.samples, (v) => v / 32768), st.rate); }),
        button("▶ Voice", () => { if (st.dec) play(spuRender(st.dec, spuPitch(st.rate), st.adsr, Math.min(8, st.dec.samples.length / st.rate * (st.loop ? 3 : 1.4) + 0.5)), 44100); }),
        button("■", () => stop())),
      info,
      field("Rate (Hz)", select([8000, 11025, 16000, 18900, 22050, 32000, 37800, 44100], 22050, (v) => { st.rate = Number(v); update(); })),
      checkbox(false, (v) => { st.loop = v; update(); }, "loop"),
      field("Loop start (s)", number(0, { min: 0, step: 0.01, oninput: (v) => { st.loopAt = Math.max(0, v); update(); } })),
      field("SPU RAM address", number(st.spuAddr, { min: 0x1000, max: 0x7FFF0, step: 16, oninput: (v) => { st.spuAddr = clamp(v & ~7, 0, 0x7FFF8); out.refresh(); } })),
      field("Voice", number(0, { min: 0, max: 23, oninput: (v) => { st.voice = clamp(v | 0, 0, 23); out.refresh(); } })),
      section("ADSR",
        ach("attackExp", "exponential attack"), field("Attack shift", asl("attackShift", 31)), field("Attack step", asl("attackStep", 3, (v) => `+${7 - v}`)),
        field("Decay shift", asl("decayShift", 15)), field("Sustain level", asl("sustainLevel", 15, (v) => hex((v + 1) * 0x800, 4))),
        ach("sustainExp", "exponential sustain"), ach("sustainDown", "sustain decreases"),
        field("Sustain shift", asl("sustainShift", 31)), field("Sustain step", asl("sustainStep", 3)),
        ach("releaseExp", "exponential release"), field("Release shift", asl("releaseShift", 31)),
      ),
      field("Label", labelIn),
    );
    root.append(dropTarget(split(left, h("div", {}, wave, envC, regs, out)), load));
    update();
  },
});

// ============================================================================ GPU primitives

/**
 * A GP0 primitive -> command words.
 * p: { type: "poly" | "rect" | "line" | "fill", quad, gouraud, textured, semi, raw, polyline, size
 *      (rect: 0 variable, 1 1x1, 2 8x8, 3 16x16), verts: [{ x, y, r, g, b, u, v }], clut, tpage, w, h }
 * Returns [{ word, what }].
 */
export function primWords(p) {
  const col = (c) => ((c.b & 255) << 16) | ((c.g & 255) << 8) | (c.r & 255);
  const xy = (v) => (((v.y & 0xFFFF) << 16) | (v.x & 0xFFFF)) >>> 0;
  const out = [];
  const push = (word, what) => out.push({ word: word >>> 0, what });
  const V = p.verts;
  if (p.type === "fill") {
    push((0x02 << 24) | col(V[0]), "GP0(02h) fill, colour");
    push(xy(V[0]), `y ${V[0].y}, x ${V[0].x} (x rounded down to 16)`);
    push(((p.h & 0xFFFF) << 16) | (p.w & 0xFFFF), `height ${p.h}, width ${p.w} (rounded up to 16)`);
    return out;
  }
  if (p.type === "poly") {
    const cmd = 0x20 | (p.gouraud ? 0x10 : 0) | (p.quad ? 0x08 : 0) | (p.textured ? 0x04 : 0) | (p.semi ? 0x02 : 0) | (p.textured && p.raw ? 0x01 : 0);
    const n = p.quad ? 4 : 3;
    for (let i = 0; i < n; i++) {
      const v = V[i];
      if (i === 0) push((cmd << 24) | col(v), `GP0(${cmd.toString(16)}h) ${p.gouraud ? "gouraud" : "flat"}${p.textured ? " textured" : ""} ${p.quad ? "quad" : "triangle"}, colour`);
      else if (p.gouraud) push(col(v), `colour ${i}`);
      push(xy(v), `vertex ${i}: ${v.x}, ${v.y}`);
      if (p.textured) push(((i === 0 ? p.clut : i === 1 ? p.tpage : 0) << 16) | ((v.v & 255) << 8) | (v.u & 255), `u ${v.u}, v ${v.v}` + (i === 0 ? `, clut ${hex(p.clut, 4)}` : i === 1 ? `, tpage ${hex(p.tpage, 4)}` : ""));
    }
    return out;
  }
  if (p.type === "rect") {
    const cmd = 0x60 | ((p.size & 3) << 3) | (p.textured ? 0x04 : 0) | (p.semi ? 0x02 : 0) | (p.textured && p.raw ? 0x01 : 0);
    push((cmd << 24) | col(V[0]), `GP0(${cmd.toString(16)}h) ${["variable", "1x1", "8x8", "16x16"][p.size & 3]} rectangle${p.textured ? ", textured" : ""}, colour`);
    push(xy(V[0]), `top left: ${V[0].x}, ${V[0].y}`);
    if (p.textured) push((p.clut << 16) | ((V[0].v & 255) << 8) | (V[0].u & 255), `u ${V[0].u}, v ${V[0].v}, clut ${hex(p.clut, 4)} (texture page from GP0(E1h))`);
    if (!(p.size & 3)) push(((p.h & 0xFFFF) << 16) | (p.w & 0xFFFF), `height ${p.h}, width ${p.w}`);
    return out;
  }
  // lines
  const cmd = 0x40 | (p.gouraud ? 0x10 : 0) | (p.polyline ? 0x08 : 0) | (p.semi ? 0x02 : 0);
  const n = p.polyline ? V.length : 2;
  for (let i = 0; i < n; i++) {
    if (i === 0) push((cmd << 24) | col(V[0]), `GP0(${cmd.toString(16)}h) ${p.gouraud ? "gouraud" : "flat"} ${p.polyline ? "polyline" : "line"}, colour`);
    else if (p.gouraud) push(col(V[i]), `colour ${i}`);
    push(xy(V[i]), `point ${i}: ${V[i].x}, ${V[i].y}`);
  }
  if (p.polyline) push(0x55555555, "end of the polyline");
  return out;
}

/** The words as a labelled .word list with comments, and its length. */
export function primSource(target, p, { label = "prim" } = {}) {
  const s = syntax(target);
  const w = primWords(p);
  return [s.comment(`${label}: ${w.length} words for GP0 (e.g. la $a0, ${label}; jal gp0_send; li $a1, ${label}_size)`), `        .align  2`, `${label}:`,
    ...w.map((x) => `        .word   ${hex(x.word)}  # ${x.what}`), `${label}_size = ${w.length}`].join("\n") + "\n";
}

/** A software render of the primitive (320x240, with a drawing offset), roughly as the GPU draws it. */
export function renderPrim(p, { ox = 0, oy = 0 } = {}) {
  const W = 320, H = 240, img = blankImage(W, H);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) { const c = ((x >> 4) + (y >> 4)) & 1 ? 40 : 56; img.data.set([c, c, c + 8, 255], (y * W + x) * 4); }
  const semiMode = (p.tpage >> 5) & 3;
  const texel = (u, v) => {
    // a stand-in texture: 16x16 checks in two colours, a light frame on the page's edges
    const k = (((u >> 4) + (v >> 4)) & 1);
    if ((u & 63) === 0 || (v & 63) === 0) return [248, 248, 248];
    return k ? [240, 120, 40] : [40, 120, 240];
  };
  const plot = (x, y, c) => {
    x += ox; y += oy;
    if (x < 0 || y < 0 || x >= W || y >= H) return;
    const d = (y * W + x) * 4;
    let [r, g, b] = c;
    if (p.semi) {
      const B = [img.data[d], img.data[d + 1], img.data[d + 2]];
      const f = (bb, ff) => clamp([(bb + ff) / 2, bb + ff, bb - ff, bb + ff / 4][semiMode], 0, 255);
      r = f(B[0], r); g = f(B[1], g); b = f(B[2], b);
    }
    img.data[d] = r; img.data[d + 1] = g; img.data[d + 2] = b;
  };
  const shade = (c, t) => (t ? (p.raw ? t : t.map((v, i) => clamp(v * c[i] / 128, 0, 255))) : c);
  const tri = (a, b, c) => {
    const area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
    if (!area) return;
    const x0 = Math.min(a.x, b.x, c.x), x1 = Math.max(a.x, b.x, c.x), y0 = Math.min(a.y, b.y, c.y), y1 = Math.max(a.y, b.y, c.y);
    for (let y = y0; y < y1; y++) {
      for (let x = x0; x < x1; x++) {
        const px = x + 0.5, py = y + 0.5;
        const w0 = ((b.x - px) * (c.y - py) - (c.x - px) * (b.y - py)) / area;
        const w1 = ((c.x - px) * (a.y - py) - (a.x - px) * (c.y - py)) / area;
        const w2 = 1 - w0 - w1;
        if (w0 < 0 || w1 < 0 || w2 < 0) continue;
        const ip = (k) => a[k] * w0 + b[k] * w1 + c[k] * w2;
        const cc = p.gouraud ? [ip("r"), ip("g"), ip("b")] : [a.r, a.g, a.b];
        plot(x, y, shade(cc, p.textured ? texel(Math.floor(ip("u")) & 255, Math.floor(ip("v")) & 255) : null));
      }
    }
  };
  const V = p.verts;
  if (p.type === "fill") {
    const x0 = V[0].x & 0x3F0, w = ((p.w & 0x3FF) + 15) & ~15;
    for (let y = V[0].y; y < V[0].y + p.h; y++) for (let x = x0; x < x0 + w; x++) { const X = x, Y = y; if (X < W && Y < H && X >= 0 && Y >= 0) img.data.set([V[0].r, V[0].g, V[0].b], (Y * W + X) * 4); }
  } else if (p.type === "poly") {
    tri(V[0], V[1], V[2]);
    if (p.quad) tri(V[1], V[2], V[3]);
  } else if (p.type === "rect") {
    const [w, hh] = [[p.w, p.h], [1, 1], [8, 8], [16, 16]][p.size & 3];
    for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) plot(V[0].x + x, V[0].y + y, shade([V[0].r, V[0].g, V[0].b], p.textured ? texel((V[0].u + x) & 255, (V[0].v + y) & 255) : null));
  } else {
    const n = p.polyline ? V.length : 2;
    for (let i = 0; i + 1 < n; i++) {
      const a = V[i], b = V[i + 1];
      const steps = Math.max(Math.abs(b.x - a.x), Math.abs(b.y - a.y), 1);
      for (let k = 0; k <= steps; k++) {
        const t = k / steps;
        const c = p.gouraud ? ["r", "g", "b"].map((q) => a[q] + (b[q] - a[q]) * t) : [a.r, a.g, a.b];
        plot(Math.round(a.x + (b.x - a.x) * t), Math.round(a.y + (b.y - a.y) * t), c);
      }
    }
  }
  return img;
}

register({
  id: "psx-gpu",
  name: "GPU primitive builder",
  group: "PlayStation graphics",
  description: "GP0 polygons, rectangles, lines and fills: fill the fields, see it drawn, get the command words",
  targets: ["psx"],
  open(ctx, root) {
    const st = {
      kind: "poly", quad: false, gouraud: true, textured: false, semi: false, raw: false, polyline: false, size: 0, w: 64, h: 48,
      clut: clutAttr(0, 480), tpage: tpageAttr(640, 0, 8), label: "prim", ox: 0, oy: 0, count: 4,
      verts: [
        { x: 60, y: 40, r: 255, g: 64, b: 64, u: 0, v: 0 }, { x: 260, y: 60, r: 64, g: 255, b: 64, u: 255, v: 0 },
        { x: 80, y: 200, r: 64, g: 64, b: 255, u: 0, v: 255 }, { x: 240, y: 210, r: 255, g: 255, b: 64, u: 255, v: 255 },
        { x: 160, y: 120, r: 255, g: 255, b: 255, u: 128, v: 128 }, { x: 300, y: 150, r: 255, g: 128, b: 0, u: 0, v: 0 },
      ],
    };
    const prim = () => ({ type: st.kind, quad: st.quad, gouraud: st.gouraud, textured: st.textured, semi: st.semi, raw: st.raw, polyline: st.polyline,
      size: st.size, w: st.w, h: st.h, clut: st.clut, tpage: st.tpage, verts: st.kind === "line" && st.polyline ? st.verts.slice(0, st.count) : st.verts });
    const canvas = pixelCanvas(320, 240, 2);
    const out = codeOutput(ctx, () => primSource(ctx.target, prim(), { label: st.label }));
    const opts = h("div", {});
    const vertsBox = h("div", {});
    const update = () => { canvas.put(toImageData(renderPrim(prim(), { ox: st.ox, oy: st.oy }))); out.refresh(); };
    const nVerts = () => (st.kind === "poly" ? (st.quad ? 4 : 3) : st.kind === "line" ? (st.polyline ? st.count : 2) : 1);
    const buildVerts = () => {
      const n = nVerts();
      const rows = [];
      for (let i = 0; i < n; i++) {
        const v = st.verts[i];
        const nf = (k, min, max) => h("input", { type: "number", class: "t-num", value: String(v[k]), min, max, style: { width: "4.2em" }, oninput: (e) => { v[k] = clamp(Number(e.target.value) | 0, min, max); update(); } });
        const colorIn = h("input", { type: "color", value: "#" + [v.r, v.g, v.b].map((c) => c.toString(16).padStart(2, "0")).join(""),
          oninput: (e) => { const s2 = e.target.value; v.r = parseInt(s2.slice(1, 3), 16); v.g = parseInt(s2.slice(3, 5), 16); v.b = parseInt(s2.slice(5, 7), 16); update(); } });
        const showColor = i === 0 || st.gouraud;
        rows.push(row(h("span", { class: "t-dim" }, `${i}`), "x", nf("x", -1024, 1023), "y", nf("y", -1024, 1023),
          showColor ? colorIn : null,
          st.textured && (st.kind === "poly" || i === 0) ? h("span", {}, "u ", nf("u", 0, 255), " v ", nf("v", 0, 255)) : null));
      }
      vertsBox.replaceChildren(...rows);
    };
    const build = () => {
      const k = st.kind;
      const chk = (key, t) => checkbox(st[key], (v) => { st[key] = v; build(); update(); }, t);
      opts.replaceChildren(
        k === "poly" ? row(chk("quad", "four corners"), chk("gouraud", "gouraud")) : null,
        k === "line" ? row(chk("gouraud", "gouraud"), chk("polyline", "polyline")) : null,
        k === "line" && st.polyline ? field("Points", number(st.count, { min: 2, max: st.verts.length, oninput: (v) => { st.count = clamp(v | 0, 2, st.verts.length); buildVerts(); update(); } })) : null,
        k === "rect" ? field("Size", select([[0, "variable"], [1, "1x1"], [2, "8x8"], [3, "16x16"]], st.size, (v) => { st.size = Number(v); build(); update(); })) : null,
        (k === "rect" && !st.size) || k === "fill" ? row("w", number(st.w, { min: 0, max: 1023, oninput: (v) => { st.w = clamp(v | 0, 0, 1023); update(); } }), "h", number(st.h, { min: 0, max: 511, oninput: (v) => { st.h = clamp(v | 0, 0, 511); update(); } })) : null,
        k === "poly" || k === "rect" ? row(chk("textured", "textured"), st.textured ? chk("raw", "raw texture (no shading)") : null) : null,
        k !== "fill" ? chk("semi", "semi-transparent (mode from tpage bits 5-6)") : null,
        (k === "poly" || k === "rect") && st.textured ? section("Texture",
          field("clut", number(st.clut, { min: 0, max: 0xFFFF, oninput: (v) => { st.clut = v & 0xFFFF; update(); } })),
          k === "poly" ? field("tpage", number(st.tpage, { min: 0, max: 0xFFFF, oninput: (v) => { st.tpage = v & 0xFFFF; update(); } })) : note("Rectangles take the texture page from GP0(E1h)."),
          note("Use the VRAM planner or TIM converter for these values. The preview shows a stand-in texture.")) : null,
        k === "poly" && st.semi && !st.textured ? field("Semi mode (tpage bits 5-6)", select([[0, "B/2+F/2"], [1, "B+F"], [2, "B-F"], [3, "B+F/4"]], (st.tpage >> 5) & 3, (v) => { st.tpage = (st.tpage & ~0x60) | (Number(v) << 5); update(); })) : null,
      );
      buildVerts();
    };
    const left = h("div", {},
      field("Primitive", select([["poly", "polygon (triangle / quad)"], ["rect", "rectangle (sprite)"], ["line", "line / polyline"], ["fill", "fill rectangle in VRAM"]], "poly", (v) => { st.kind = v; build(); update(); })),
      opts, section("Vertices", vertsBox),
      row("Drawing offset", number(0, { oninput: (v) => { st.ox = v | 0; update(); } }), number(0, { oninput: (v) => { st.oy = v | 0; update(); } })),
      field("Label", text(st.label, (v) => { st.label = labelFrom(v); out.refresh(); })),
    );
    root.append(split(left, h("div", {}, canvas, note("Preview: 320x240 from the drawing offset; fills ignore the offset."), out)));
    build(); update();
  },
});
