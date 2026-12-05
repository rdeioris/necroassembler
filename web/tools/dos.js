// MS-DOS tools: VGA mode 13h and mode X pictures, PCX files, the PC speaker and the AdLib (OPL2).
//
// Hardware facts the generators rely on:
// * Mode 13h (int 10h, AX = 13h): 320x200, one byte a pixel at A000:0000, rows of 320 bytes.
// * The DAC: write the first colour index to port 3C8h, then red, green, blue to 3C9h, 6 bits
//   each (0-63), for as many colours as needed (image.js vga18).
// * Mode X: mode 13h with chain-4 off (sequencer register 4 = 06h), the CRTC in byte mode
//   (register 14h = 00h, 17h = E3h); 320x240 also needs the 25 MHz clock / 60 Hz timing (misc
//   output E3h) and Abrash's vertical CRTC values. Pixel (x, y) is in plane x & 3 at offset
//   y * 80 + x / 4; the sequencer's map mask (register 2 at 3C4h) picks the planes written.
// * PIT channel 2 drives the speaker: control word B6h to port 43h (channel 2, low then high
//   byte, mode 3 square wave), the divisor 1193182 / f to port 42h, bits 0-1 of port 61h on.
//   Time: the BIOS tick counter at 0040:006Ch (18.2 Hz) or the VGA's vertical retrace (bit 3
//   of port 3DAh, 70 Hz in mode 13h).
// * AdLib: OPL2 register index to port 388h, then data to 389h; wait 3.3 us after an index
//   write (6 reads of 388h) and 23 us after a data write (35 reads). Operator registers sit at
//   20h/40h/60h/80h/E0h + slot offset, the channel's modulator at 0,1,2,8,9,10,16,17,18 and its
//   carrier 3 above; A0h/B0h/C0h + channel hold F-number, key-on/block and feedback/connection.
// * A .COM program is at most 65,024 bytes (the 64 KB segment less the PSP and a stack).

import { register, syntax, labelFrom } from "./core.js";
import {
  h, field, row, section, button, select, number, slider, checkbox, text, fileButton, dropTarget,
  pixelCanvas, swatches, tabs, split, download, readBytes,
} from "./ui.js";
import { loadImage, COLOR_FORMATS, quantize, remap, scaleImage, fitImage } from "./image.js";
import { Tracker, emptySong, walkSong } from "./tracker.js";
import { play, stop, noteFreq, noteName } from "./audio.js";
import * as fm from "./fm.js";

const VGA = COLOR_FORMATS.vga18;
const COM_LIMIT = 65024;
export const PIT_CLOCK = 1193182;
export const RETRACE_HZ = 70.086;            // mode 13h / text mode vertical refresh
export const BIOS_HZ = 18.2065;              // the BIOS timer tick
const h4 = (n) => (n >>> 0).toString(16).toLowerCase().padStart(4, "0") + "h";
const dosName = (label, ext) => (label.replace(/[^a-z0-9_]/gi, "").slice(0, 8) || "picture").toUpperCase() + "." + ext;

// ========================================================================= VGA mode 13h

/** 256 colours of 6-bit DAC values: the VGA's default-ish start (a grey ramp, then hues). */
export function defaultVgaPalette() {
  const out = [];
  for (let i = 0; i < 256; i++) {
    if (i < 16) { const v = Math.round(i * 255 / 15); out.push(VGA.snap([v, v, v])); continue; }
    const hue = ((i - 16) % 24) / 24, lv = 1 - Math.floor((i - 16) / 24) / 10;
    const f = (n) => { const k = (n + hue * 6) % 6; return Math.round(255 * lv * (1 - Math.max(0, Math.min(1, Math.min(k, 4 - k))))); };
    out.push(VGA.snap([f(5), f(3), f(1)]));
  }
  return out;
}

/**
 * An image as mode 13h pixels: quantized to `colors` colours placed from palette entry `first`
 * (the rest of `palette` is kept), or remapped to the palette as it is (keep = true).
 * Returns { indices, palette, width, height }.
 */
export function vgaConvert(img, { colors = 256, first = 0, dither = "none", palette = null, keep = false } = {}) {
  const pal = (palette || defaultVgaPalette()).map((c) => c.slice());
  const n = Math.max(1, Math.min(256 - first, colors));
  let indices;
  if (keep) indices = remap(img, pal, { dither, from: first, to: first + n });
  else {
    const q = quantize(img, n, { snap: VGA.snap, dither });
    q.palette.forEach((c, i) => { pal[first + i] = c; });
    indices = Uint8Array.from(q.indices, (v) => v + first);
  }
  return { indices, palette: pal, width: img.width, height: img.height };
}

/** The DAC bytes (r, g, b at 0-63) for palette entries first..first+count-1. */
export function vgaPaletteBytes(palette, first = 0, count = 256 - first) {
  const out = new Uint8Array(count * 3);
  for (let i = 0; i < count; i++) {
    const v = VGA.encode(palette[first + i] || [0, 0, 0]);
    out[i * 3] = (v >> 16) & 63; out[i * 3 + 1] = (v >> 8) & 63; out[i * 3 + 2] = v & 63;
  }
  return out;
}

// --------------------------------------------------------------------------------- PCX

/** Reads a PCX file: 8-bit (256 colours), 24-bit, 4-plane 16-colour or 1-bit. */
export function decodePcx(bytes) {
  if (bytes.length < 128 || bytes[0] !== 0x0A) throw new Error("not a PCX file");
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const bpp = bytes[3], planes = bytes[65], bpl = dv.getUint16(66, true);
  const w = dv.getUint16(8, true) - dv.getUint16(4, true) + 1, hh = dv.getUint16(10, true) - dv.getUint16(6, true) + 1;
  const total = bpl * planes * hh, raw = new Uint8Array(total);
  let p = 128, o = 0;
  const rle = bytes[2] === 1;
  while (o < total && p < bytes.length) {
    const c = bytes[p++];
    if (rle && (c & 0xC0) === 0xC0) { const v = bytes[p++]; for (let k = c & 0x3F; k > 0 && o < total; k--) raw[o++] = v; }
    else raw[o++] = c;
  }
  const img = { width: w, height: hh, data: new Uint8ClampedArray(w * hh * 4) };
  let indices = null, palette = null;
  if (bpp === 8 && planes === 1) {
    palette = [];
    const at = bytes.length - 769;
    const has = at >= 128 && bytes[at] === 0x0C;
    for (let i = 0; i < 256; i++) palette.push(has ? [bytes[at + 1 + i * 3], bytes[at + 2 + i * 3], bytes[at + 3 + i * 3]] : [i, i, i]);
    indices = new Uint8Array(w * hh);
    for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) indices[y * w + x] = raw[y * bpl + x];
  } else if (bpp === 8 && planes >= 3) {
    for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) for (let c = 0; c < 3; c++) img.data[(y * w + x) * 4 + c] = raw[(y * planes + c) * bpl + x];
    for (let i = 0; i < w * hh; i++) img.data[i * 4 + 3] = 255;
    return { width: w, height: hh, indices: null, palette: null, image: img };
  } else if (bpp === 1) {
    palette = [];
    for (let i = 0; i < 16; i++) palette.push([bytes[16 + i * 3], bytes[17 + i * 3], bytes[18 + i * 3]]);
    if (planes === 1) palette = [[0, 0, 0], [255, 255, 255]];
    indices = new Uint8Array(w * hh);
    for (let y = 0; y < hh; y++) {
      for (let x = 0; x < w; x++) {
        let v = 0;
        for (let pl = 0; pl < planes; pl++) v |= ((raw[(y * planes + pl) * bpl + (x >> 3)] >> (7 - (x & 7))) & 1) << pl;
        indices[y * w + x] = v;
      }
    }
  } else throw new Error(`unsupported PCX: ${bpp} bits x ${planes} planes`);
  for (let i = 0; i < w * hh; i++) { const c = palette[indices[i]] || [0, 0, 0]; img.data.set([c[0], c[1], c[2], 255], i * 4); }
  return { width: w, height: hh, indices, palette, image: img };
}

/** Writes an 8-bit, RLE-compressed PCX with its 256-colour palette. */
export function encodePcx(indices, w, hh, palette) {
  const bpl = w + (w & 1);
  const head = new Uint8Array(128), dv = new DataView(head.buffer);
  head[0] = 0x0A; head[1] = 5; head[2] = 1; head[3] = 8;
  dv.setUint16(8, w - 1, true); dv.setUint16(10, hh - 1, true);
  dv.setUint16(12, 72, true); dv.setUint16(14, 72, true);
  head[65] = 1; dv.setUint16(66, bpl, true); dv.setUint16(68, 1, true);
  const body = [];
  for (let y = 0; y < hh; y++) {
    let x = 0;
    while (x < bpl) {
      const v = x < w ? indices[y * w + x] : 0;
      let n = 1;
      while (x + n < bpl && n < 63 && (x + n < w ? indices[y * w + x + n] : 0) === v) n++;
      if (n > 1 || (v & 0xC0) === 0xC0) body.push(0xC0 | n, v); else body.push(v);
      x += n;
    }
  }
  const out = new Uint8Array(128 + body.length + 769);
  out.set(head); out.set(body, 128);
  out[128 + body.length] = 0x0C;
  for (let i = 0; i < 256; i++) out.set((palette[i] || [0, 0, 0]).slice(0, 3), 129 + body.length + i * 3);
  return out;
}

// --------------------------------------------------------------------------- VGA source

/** The NASM header of a complete .COM program that calls `routine`, waits for a key and exits. */
function comProgram(routine, setup = "") {
  return `        bits 16
        cpu 8086
        org 100h

start:
${setup}        call ${routine}
        mov ah, 0               ; wait for a key
        int 16h
        mov ax, 3               ; back to text mode
        int 10h
        mov ax, 4c00h
        int 21h
`;
}

/**
 * The mode 13h tool's source. st = { label, width, height, indices, palette, first, count,
 * x, y, paletteAs: db|file, program }. Returns { source, files, size }.
 */
export function vgaSource(target, st) {
  const s = syntax(target), lab = st.label, W = st.width, H = st.height;
  const files = {};
  const pix = `${lab}.raw`, palFile = `${lab}.pal`;
  files[pix] = Uint8Array.from(st.indices);
  const palBytes = vgaPaletteBytes(st.palette, st.first, st.count);
  const out = [];
  if (st.program) out.push(comProgram(`${lab}_show`));
  out.push(s.comment(`${lab}: ${W}x${H} pixels in mode 13h at (${st.x}, ${st.y}), colours ${st.first}-${st.first + st.count - 1}`));
  const copy = W === 320 && st.x === 0
    ? [`        mov cx, ${(W * H) >> 1}`, "        rep movsw", ...((W * H) & 1 ? ["        movsb"] : [])]
    : [`        mov bx, ${H}`, ".row:", `        mov cx, ${W}`, "        rep movsb", `        add di, ${320 - W}`, "        dec bx", "        jnz .row"];
  out.push([
    `${lab}_show:                         ; sets mode 13h, loads the palette, draws the picture`,
    "        mov ax, 13h",
    "        int 10h",
    "        mov dx, 3c8h            ; DAC: the first colour index...",
    `        mov al, ${st.first}`,
    "        out dx, al",
    "        inc dx                  ; ...then red, green, blue (0-63) at 3c9h",
    `        mov si, ${lab}_palette`,
    `        mov cx, ${st.count * 3}`,
    ".pal:   lodsb",
    "        out dx, al",
    "        loop .pal",
    "        push es",
    "        mov ax, 0a000h",
    "        mov es, ax",
    `        mov si, ${lab}_pixels`,
    `        mov di, ${st.y * 320 + st.x}`,
    "        cld",
    ...copy,
    "        pop es",
    "        ret",
  ].join("\n"));
  if (st.paletteAs === "file") { files[palFile] = palBytes; out.push(`${lab}_palette:\n        incbin "${palFile}"`); }
  else out.push(s.bytes(`${lab}_palette`, Array.from(palBytes), { title: "the DAC: red, green, blue for each colour (6 bits)", perLine: 12 }));
  out.push(`${lab}_pixels:\n        incbin "${pix}"`);
  const source = out.join("\n") + "\n";
  const size = (st.program ? 20 : 0) + 60 + palBytes.length + W * H;
  return { source, files, size };
}

// ================================================================================= mode X

/** Splits a picture (width a multiple of 4) into the four planes of unchained VGA memory. */
export function modexPlanes(indices, w, hh) {
  const q = w >> 2, planes = [0, 1, 2, 3].map(() => new Uint8Array(q * hh));
  for (let y = 0; y < hh; y++) for (let x = 0; x < q * 4; x++) planes[x & 3][y * q + (x >> 2)] = indices[y * w + x];
  return planes;
}

// Abrash's 320x240 CRTC values: vertical total, overflow, max scan line, vertical sync start /
// end (and the write-protect bit off), vertical display end, underline (dword mode off),
// vertical blank start / end, mode control (byte mode)
export const MODEX_CRTC = [0x0D06, 0x3E07, 0x4109, 0xEA10, 0xAC11, 0xDF12, 0x0014, 0xE715, 0x0616, 0xE317];

/** Mode X: setting it up, the planes (embedded or read from files at run time) and the palette. */
export function modexSource(target, st) {
  const s = syntax(target), lab = st.label, tall = st.lines === 240;
  let W = st.width, H = st.height, indices = st.indices, x0 = st.x;
  if (!st.embed && W !== 320) {
    // files are read whole into video memory: pad the picture to full 320-pixel rows
    const pad = new Uint8Array(320 * H);
    for (let y = 0; y < H; y++) for (let x = 0; x < W && x0 + x < 320; x++) pad[y * 320 + x0 + x] = indices[y * W + x];
    indices = pad; W = 320; x0 = 0;
  }
  const q = W >> 2;
  const planes = modexPlanes(indices, W, H);
  const files = {};
  const palBytes = vgaPaletteBytes(st.palette, st.first, st.count);
  const out = [];
  if (st.program) out.push(comProgram(`${lab}_show`));
  out.push(s.comment(`${lab}: ${W}x${H} in mode X (320x${st.lines}, unchained), 4 planes of ${q}x${H} bytes${st.embed ? "" : ", read from files at run time"}`));
  const setMode = [
    `${lab}_modex:                        ; mode 13h, unchained: 320x${st.lines}`,
    "        mov ax, 13h",
    "        int 10h",
    "        mov dx, 3c4h            ; sequencer",
    "        mov ax, 0604h           ; memory mode: chain 4 off",
    "        out dx, ax",
    ...(tall ? [
      "        mov ax, 0100h           ; synchronous reset while the clock changes",
      "        out dx, ax",
      "        mov dx, 3c2h",
      "        mov al, 0e3h            ; misc output: 25 MHz clock, 60 Hz, 480 lines",
      "        out dx, al",
      "        mov dx, 3c4h",
      "        mov ax, 0300h           ; restart the sequencer",
      "        out dx, ax",
      "        mov dx, 3d4h            ; CRTC: unprotect registers 0-7",
      "        mov al, 11h",
      "        out dx, al",
      "        inc dx",
      "        in al, dx",
      "        and al, 7fh",
      "        out dx, al",
      "        dec dx",
      `        mov si, ${lab}_crtc`,
      `        mov cx, ${MODEX_CRTC.length}`,
      ".crtc:  lodsw",
      "        out dx, ax",
      "        loop .crtc",
    ] : [
      "        mov dx, 3d4h            ; CRTC",
      "        mov ax, 0014h           ; underline location: dword mode off",
      "        out dx, ax",
      "        mov ax, 0e317h          ; mode control: byte mode",
      "        out dx, ax",
    ]),
    "        mov dx, 3c4h",
    "        mov ax, 0f02h           ; map mask: all four planes",
    "        out dx, ax",
    "        push es",
    "        mov ax, 0a000h",
    "        mov es, ax",
    "        xor di, di",
    "        xor ax, ax",
    "        mov cx, 8000h           ; clear the 256 KB",
    "        cld",
    "        rep stosw",
    "        pop es",
    "        ret",
  ];
  out.push(setMode.join("\n"));
  const offset = st.y * 80 + (x0 >> 2);
  const show = [
    `${lab}_show:                         ; mode X, the palette, then each plane`,
    `        call ${lab}_modex`,
    "        mov dx, 3c8h",
    `        mov al, ${st.first}`,
    "        out dx, al",
    "        inc dx",
    `        mov si, ${lab}_palette`,
    `        mov cx, ${st.count * 3}`,
    ".pal:   lodsb",
    "        out dx, al",
    "        loop .pal",
  ];
  for (let p = 0; p < 4; p++) {
    show.push(`        mov dx, 3c4h`, `        mov ax, ${h4((1 << p) << 8 | 2)}           ; map mask: plane ${p}`, "        out dx, ax");
    if (st.embed) {
      show.push("        push es", "        mov ax, 0a000h", "        mov es, ax", `        mov si, ${lab}_p${p}`, `        mov di, ${offset}`, "        cld");
      if (q === 80) show.push(`        mov cx, ${q * H}`, "        rep movsb");
      else show.push(`        mov bx, ${H}`, `.row${p}:`, `        mov cx, ${q}`, "        rep movsb", `        add di, ${80 - q}`, "        dec bx", `        jnz .row${p}`);
      show.push("        pop es");
    } else {
      // read the plane's file straight into video memory (q must be 80: the file is whole rows)
      show.push(
        `        mov dx, ${lab}_f${p}`,
        "        mov ax, 3d00h           ; open for reading",
        "        int 21h",
        `        jnc .open${p}`,
        "        jmp .fail               ; conditional jumps are short on the 8086",
        `.open${p}:`,
        "        mov bx, ax",
        "        push ds",
        "        mov ax, 0a000h",
        "        mov ds, ax",
        `        mov dx, ${offset}`,
        `        mov cx, ${q * H}`,
        "        mov ah, 3fh             ; read into A000:offset",
        "        int 21h",
        "        pop ds",
        "        mov ah, 3eh             ; close",
        "        int 21h");
    }
  }
  show.push("        clc", "        ret");
  if (!st.embed) show.push(".fail:  ret                     ; carry set: a file is missing");
  out.push(show.join("\n"));
  if (tall) out.push(s.words(`${lab}_crtc`, MODEX_CRTC, { perLine: 5 }));
  out.push(s.bytes(`${lab}_palette`, Array.from(palBytes), { title: "the DAC: red, green, blue (6 bits)", perLine: 12 }));
  planes.forEach((pl, p) => {
    if (st.embed) { files[`${lab}.p${p}`] = pl; out.push(`${lab}_p${p}:\n        incbin "${lab}.p${p}"`); }
    else { files[dosName(lab, `P${p}`)] = pl; out.push(`${lab}_f${p}:\n        db '${dosName(lab, `P${p}`)}', 0`); }
  });
  const size = (st.program ? 20 : 0) + 200 + palBytes.length + (st.embed ? W * H : 0);
  return { source: out.join("\n") + "\n", files, size };
}

// ============================================================================ PC speaker

/** The PIT divisor for a frequency (1193182 / f, 16 bits). */
export const pitDivisor = (f) => Math.max(1, Math.min(65535, Math.round(PIT_CLOCK / f)));

/**
 * A one-channel song as speaker events: [{ div (0 = rest), frames }]. gap: one frame of
 * silence before a note that follows another, so repeated notes are heard as separate.
 */
export function speakerEvents(song, { gap = true, a4 = 440, channel = 0 } = {}) {
  const ev = [];
  for (let r = 0; r < song.rows; r++) {
    const c = song.channels[channel][r];
    if (c.note === null && ev.length) { ev[ev.length - 1].frames += song.speed; continue; }
    const div = c.note === null || c.note < 0 ? 0 : pitDivisor(noteFreq(c.note, a4));
    ev.push({ div, frames: song.speed });
  }
  const out = [];
  ev.forEach((e, i) => {
    const next = ev[i + 1];
    if (gap && e.div && next && next.div && e.frames > 1) { out.push({ div: e.div, frames: e.frames - 1 }, { div: 0, frames: 1 }); }
    else out.push({ ...e });
  });
  // merge neighbouring rests
  const merged = [];
  for (const e of out) {
    const last = merged[merged.length - 1];
    if (last && !last.div && !e.div) last.frames += e.frames; else merged.push(e);
  }
  return merged;
}

/** Renders speaker events: a square wave through a gentle low-pass (the speaker cone). */
export function renderSpeaker(events, fps = RETRACE_HZ, rate = 44100) {
  const total = events.reduce((a, e) => a + e.frames, 0);
  const out = new Float32Array(Math.round(total * rate / fps));
  let o = 0, phase = 0, y = 0, t = 0;
  for (const e of events) {
    t += e.frames;
    const end = Math.round(t * rate / fps), f = e.div ? PIT_CLOCK / e.div : 0;
    for (; o < end; o++) {
      let v = 0;
      if (f && f < rate / 2) { phase = (phase + f / rate) % 1; v = phase < 0.5 ? 0.25 : -0.25; }
      y += (v - y) * 0.35;
      out[o] = y;
    }
  }
  return { samples: out, rate };
}

/** The speaker tune as NASM: the divisor/duration table and play_tune. */
export function speakerSource(target, events, { label = "tune", timing = "retrace", routine = true, program = false } = {}) {
  const s = syntax(target), out = [];
  const unit = timing === "retrace" ? "vertical retraces (70 a second in mode 13h and text mode)" : "BIOS ticks (18.2 a second)";
  if (program) out.push(comProgram("play_tune", `        mov si, ${label}\n`));
  out.push(s.comment(`${label}: ${events.length} events, PIT divisor (1193182 / Hz, 0 = rest) and duration in ${unit}; 0 0 ends`));
  out.push(s.label(label));
  for (const e of events) out.push(s.data([e.div, e.frames], { size: 2, hex: false, comment: e.div ? `${(PIT_CLOCK / e.div).toFixed(1)} Hz` : "rest" }));
  out.push(s.data([0, 0], { size: 2, hex: false }));
  if (routine) {
    out.push(`
; play_tune: SI = a tune (divisor, duration word pairs; a zero duration ends it). Any key stops it.
play_tune:
        mov al, 0b6h            ; PIT channel 2: low then high byte, mode 3 (square wave)
        out 43h, al
.next:  lodsw                   ; the divisor (0: a rest)
        mov bx, ax
        lodsw                   ; the duration
        mov cx, ax
        jcxz .done
        or bx, bx
        jz .rest
        mov al, bl
        out 42h, al
        mov al, bh
        out 42h, al
        in al, 61h              ; speaker on: gate (bit 0) and data (bit 1)
        or al, 3
        out 61h, al
        jmp short .wait
.rest:  in al, 61h
        and al, 0fch
        out 61h, al
.wait:  call ${timing === "retrace" ? "wait_retrace" : "wait_tick"}
        loop .wait
        mov ah, 1               ; a key stops the tune
        int 16h
        jz .next
.done:  in al, 61h              ; speaker off
        and al, 0fch
        out 61h, al
        ret
${timing === "retrace" ? `
wait_retrace:                   ; waits for the start of the next vertical retrace
        mov dx, 3dah
.in:    in al, dx
        test al, 8
        jnz .in
.out:   in al, dx
        test al, 8
        jz .out
        ret` : `
wait_tick:                      ; waits for the BIOS timer tick counter (0040:006Ch) to change
        push ds
        mov ax, 40h
        mov ds, ax
        mov ax, [6ch]
.same:  cmp ax, [6ch]
        je .same
        pop ds
        ret`}`);
  }
  return out.join("\n") + "\n";
}

// ================================================================================ AdLib

/** The OPL2 F-number / block note table: words block << 10 | F-number. */
export function oplNoteTable(lo, hi, a4 = 440) {
  const out = [];
  for (let n = lo; n <= hi; n++) { const { fnum, block } = fm.oplFnum(noteFreq(n, a4)); out.push((block << 10) | fnum); }
  return out;
}

/** opl_init, opl_write, opl_patch, opl_note, opl_off: NASM routines for the AdLib. */
export function oplRoutines() {
  return `; opl_write: AL = register, AH = value. Waits as the AdLib needs: 6 status reads (3.3 us)
; after the index, 35 (23 us) after the data.
opl_write:
        push ax
        push cx
        push dx
        mov dx, 388h
        out dx, al
        mov cx, 6
.d1:    in al, dx
        loop .d1
        inc dx
        mov al, ah
        out dx, al
        dec dx
        mov cx, 35
.d2:    in al, dx
        loop .d2
        pop dx
        pop cx
        pop ax
        ret

; opl_init: waveform select on, every other register and every key off.
opl_init:
        push ax
        mov ax, 2001h           ; register 01h = 20h: waveforms 1-3 allowed
        call opl_write
        mov ax, 0008h           ; register 08h: no CSM, note select 0
        call opl_write
        mov ax, 00bdh           ; register BDh: no rhythm, shallow AM and vibrato
        call opl_write
        mov al, 0b0h
.off:   mov ah, 0
        call opl_write
        inc al
        cmp al, 0b9h
        jb .off
        pop ax
        ret

; opl_patch: SI = an 11-byte patch (AdLib / SBI order), BL = channel 0-8.
opl_patch:
        push ax
        push bx
        push cx
        push dx
        push si
        push di
        xor bh, bh
        mov dl, [opl_slots+bx]  ; the channel's modulator; its carrier is 3 above
        mov dh, bl
        mov di, opl_bases
        mov cx, 10
.op:    mov al, [di]
        add al, dl
        mov ah, [si]
        call opl_write
        inc si
        inc di
        loop .op
        mov al, 0c0h            ; feedback and connection
        add al, dh
        mov ah, [si]
        call opl_write
        pop di
        pop si
        pop dx
        pop cx
        pop bx
        pop ax
        ret

; opl_note: BL = channel 0-8, AX = block << 10 | F-number (from a note table): plays the note.
opl_note:
        push ax
        push cx
        mov cx, ax
        mov al, 0b0h            ; key off first, so the note starts again
        add al, bl
        mov ah, ch
        call opl_write
        mov al, 0a0h            ; F-number bits 7-0
        add al, bl
        mov ah, cl
        call opl_write
        mov al, 0b0h            ; key on, block, F-number bits 9-8
        add al, bl
        mov ah, ch
        or ah, 20h
        call opl_write
        pop cx
        pop ax
        ret

; opl_off: BL = channel 0-8, AH = the B0h value without key on (block, F-number high bits).
opl_off:
        push ax
        mov al, 0b0h
        add al, bl
        and ah, 1fh
        call opl_write
        pop ax
        ret

opl_slots:      db 0, 1, 2, 8, 9, 10, 16, 17, 18
opl_bases:      db 20h, 23h, 40h, 43h, 60h, 63h, 80h, 83h, 0e0h, 0e3h`;
}

/** The AdLib patch tool's source. */
export function oplPatchSource(target, patches, { routines = true, notes = true, lo = 24, hi = 96, a4 = 440 } = {}) {
  const s = syntax(target), out = [];
  for (const p of patches) {
    out.push(s.comment(`OPL2 patch "${p.name}": ${p.cnt ? "additive" : "FM"}, feedback ${p.fb}: 20h/40h/60h/80h/E0h for the modulator then the carrier, then C0h`));
    out.push(s.bytes("opl_" + labelFrom(p.name || "patch"), fm.oplPatchBytes(p)));
  }
  if (notes) {
    out.push(s.comment(`note table: block << 10 | F-number for ${noteName(lo)} to ${noteName(hi)} (OPL2 at ${(fm.OPL_CLOCK / 1e6).toFixed(6)} MHz)`));
    out.push(s.words("opl_notes", oplNoteTable(lo, hi, a4), { perLine: 12 }));
    out.push(`OPL_NOTE_FIRST equ ${lo}`);
  }
  if (routines) out.push(oplRoutines());
  return out.join("\n") + "\n";
}

// ------------------------------------------------------------------------- OPL tracker
// Stream: register, value byte pairs; FEh n waits n frames; FFh goes back to the loop point.

export function oplStream(song, patches, { a4 = 440, dam = 0, dvb = 0 } = {}) {
  const bytes = [];
  const w = (r, v) => bytes.push(r & 0xFF, v & 0xFF);
  w(0x01, 0x20); w(0x08, 0); w(0xBD, (dam << 7) | (dvb << 6));
  for (let c = 0; c < 9; c++) w(0xB0 + c, 0);
  const loop = bytes.length;
  const cur = Array.from({ length: 9 }, () => ({ inst: -1, vol: -1, b0: 0 }));
  let wait = 0;
  const flush = () => { while (wait > 0) { const n = Math.min(255, wait); bytes.push(0xFE, n); wait -= n; } };
  const frames = walkSong(song, (frame, events) => {
    const start = bytes.length;
    events.forEach((cell, ch) => {
      if (!cell || ch > 8) return;
      if (cell.note === -1) { w(0xB0 + ch, cur[ch].b0 & 0x1F); return; }
      const vol = cell.vol ?? 15;
      const p = patches[cell.note === null ? cur[ch].inst : cell.inst] || patches[0];
      if (cell.note === null) {
        if (cell.vol === null || cur[ch].inst < 0 || !p) return;
        const b = fm.oplPatchBytes(p, { tlAdd: (15 - vol) * 4 }), s = fm.OPL_SLOT[ch];
        w(0x43 + s, b[3]); if (p.cnt) w(0x40 + s, b[2]);
        cur[ch].vol = vol;
        return;
      }
      if (!p) return;
      w(0xB0 + ch, cur[ch].b0 & 0x1F);                       // key off
      if (cur[ch].inst !== cell.inst || cur[ch].vol !== vol) {
        for (const [r, v] of fm.oplPatchRegs(p, ch, { tlAdd: (15 - vol) * 4 })) w(r, v);
        cur[ch].inst = cell.inst; cur[ch].vol = vol;
      }
      const { fnum, block } = fm.oplFnum(noteFreq(cell.note, a4));
      cur[ch].b0 = (block << 2) | (fnum >> 8);
      w(0xA0 + ch, fnum & 0xFF);
      w(0xB0 + ch, 0x20 | cur[ch].b0);
    });
    if (bytes.length > start && wait) { const moved = bytes.splice(start); flush(); bytes.push(...moved); }
    wait++;
  });
  flush();
  bytes.push(0xFF);
  return { bytes, loop, frames };
}

/** Plays an OPL stream as opl_frame does, through the emulated OPL2. */
export function renderOplStream(bytes, loop, frames, fps = RETRACE_HZ) {
  const opl = new fm.Opl2({ gain: 0.25 });
  const per = fm.OPL_RATE / fps, out = new Float32Array(Math.round(per * frames));
  let p = 0, wait = 1, o = 0, guard = 0;
  for (let f = 0; f < frames; f++) {
    if (--wait === 0) {
      for (;;) {
        if (++guard > 1e7) throw new Error("stream does not wait");
        const c = bytes[p++];
        if (c === undefined) { wait = 1 << 30; break; }
        if (c === 0xFE) { wait = bytes[p++] || 256; break; }
        if (c === 0xFF) { p = loop; continue; }
        opl.write(c, bytes[p++]);
      }
    }
    const end = Math.round(per * (f + 1));
    for (; o < end; o++) out[o] = opl.sample();
  }
  return { samples: out, rate: fm.OPL_RATE };
}

/** The OPL song as NASM: the stream and the opl_start / opl_frame player. */
export function oplTrackerSource(target, stream, { label = "song", player = true, routines = true, fps = RETRACE_HZ } = {}) {
  const s = syntax(target), out = [];
  out.push(s.comment(`${label}: ${stream.bytes.length} bytes, ${stream.frames} frames a loop (${(stream.frames / fps).toFixed(2)} s at ${fps.toFixed(1)} frames a second)`));
  out.push(`${label}:\n        dw ${label}_loop - ${label}`);
  if (stream.loop) out.push(s.data(stream.bytes.slice(0, stream.loop), { size: 1 }));
  out.push(`${label}_loop:`);
  out.push(s.data(stream.bytes.slice(stream.loop), { size: 1 }));
  if (player) {
    out.push(`
; The OPL stream player. opl_start: SI = a song; then call opl_frame once a frame. Commands:
; register, value pairs; FEh n waits n frames; FFh goes back to the loop point.
opl_start:
        push ax
        mov ax, [si]
        add ax, si
        mov [opl_loop], ax
        add si, 2
        mov [opl_ptr], si
        mov byte [opl_wait], 1
        pop ax
        ret

opl_frame:
        dec byte [opl_wait]
        jnz .done
        push ax
        push si
        mov si, [opl_ptr]
.next:  lodsb
        cmp al, 0feh
        jb .reg
        je .wait
        mov si, [opl_loop]
        jmp short .next
.reg:   mov ah, [si]
        inc si
        call opl_write
        jmp short .next
.wait:  lodsb
        mov [opl_wait], al
        mov [opl_ptr], si
        pop si
        pop ax
.done:  ret

opl_ptr         dw 0
opl_loop        dw 0
opl_wait        db 1`);
  }
  if (routines) out.push(oplRoutines());
  return out.join("\n") + "\n";
}

// =================================================================================== UI

const DITHERS = [["none", "no dithering"], ["ordered", "ordered dithering"], ["floyd", "Floyd-Steinberg"]];
function onTab(wrap, fn) { wrap.firstChild.addEventListener("click", () => setTimeout(fn, 0)); }
const warnLine = (x) => h("div", { style: { color: "var(--warn)" } }, "⚠ " + x);

/** 256 colours with R/G/B sliders on the DAC's 64 levels. */
function vgaPaletteEditor(palette, { onchange } = {}) {
  let sel = 0;
  const info = h("span", { class: "t-dim" });
  const describe = () => { const v = VGA.encode(palette[sel]); return `colour ${sel}: ${(v >> 16) & 63}, ${(v >> 8) & 63}, ${v & 63}`; };
  const sw = swatches(palette, { selected: sel, columns: 16, size: 14, onpick: (i) => { sel = i; sync(); } });
  const sl = ["R", "G", "B"].map((n, k) => slider(0, {
    min: 0, max: 63, oninput: (v) => {
      const c = palette[sel].slice();
      c[k] = (v << 2) | (v >> 4);
      palette[sel] = VGA.snap(c);
      sw.update(palette, sel); info.textContent = describe();
      onchange && onchange(sel);
    },
  }));
  const sync = () => { const v = VGA.encode(palette[sel]); sl[0].set((v >> 16) & 63); sl[1].set((v >> 8) & 63); sl[2].set(v & 63); sw.update(palette, sel); info.textContent = describe(); };
  const el = h("div", {}, sw, row(field("R", sl[0]), field("G", sl[1]), field("B", sl[2])), info);
  el.refresh = sync;
  sync();
  return el;
}

/** Loads a picture File: PCX by its contents, anything else through the browser. */
async function loadPicture(f) {
  const b = await readBytes(f);
  if (b[0] === 0x0A && /\.pcx$/i.test(f.name)) return decodePcx(b);
  const img = await loadImage(f);
  return { width: img.width, height: img.height, indices: null, palette: null, image: img };
}

/** Fits an image to at most w x hh: crop, or scale keeping the aspect. */
function sizeImage(img, mode, w, hh) {
  if (mode === "scale") {
    const k = Math.min(w / img.width, hh / img.height);
    return scaleImage(img, Math.max(1, Math.floor(img.width * k)), Math.max(1, Math.floor(img.height * k)));
  }
  if (mode === "stretch") return scaleImage(img, w, hh);
  return fitImage(img, Math.min(w, img.width), Math.min(hh, img.height));
}

function indexedImage(indices, w, hh, palette) {
  const img = new ImageData(w, hh);
  for (let i = 0; i < w * hh; i++) { const c = palette[indices[i]] || [0, 0, 0]; img.data[i * 4] = c[0]; img.data[i * 4 + 1] = c[1]; img.data[i * 4 + 2] = c[2]; img.data[i * 4 + 3] = 255; }
  return img;
}

/** The shared picture state and controls of the two VGA tools. */
function pictureTool(ctx, root, { title, maxW, maxH, widthStep, makeSource, extraOptions, previewExtra }) {
  const st = { label: "picture", image: null, src: null, width: 0, height: 0, indices: new Uint8Array(0), palette: defaultVgaPalette(), colors: 256, first: 0, dither: "none", size: "scale", x: 0, y: 0, program: false };
  const preview = pixelCanvas(320, 200, 2);
  const info = h("div", { class: "t-dim" }, `Drop an image or a PCX file here, or choose one. ${title}`);
  const warn = h("div");
  let out = null;
  const convert = (keep = false) => {
    if (!st.src) return;
    let img = sizeImage(st.src, st.size, maxW(), maxH());
    if (widthStep > 1 && img.width % widthStep) img = fitImage(img, img.width - (img.width % widthStep) || widthStep, img.height);
    if (st.pcx && !keep && st.size === "crop" && st.pcx.indices && img.width === st.pcx.width && img.height === st.pcx.height) {
      // an indexed PCX at its own size: keep its pixels and palette as they are
      st.indices = Uint8Array.from(st.pcx.indices); st.palette = st.pcx.palette.map((c) => VGA.snap(c));
    } else {
      const r = vgaConvert(img, { colors: st.colors, first: st.first, dither: st.dither, palette: st.palette, keep });
      st.indices = r.indices; st.palette.splice(0, 256, ...r.palette);
    }
    st.width = img.width; st.height = img.height;
    st.x = Math.min(st.x, 320 - st.width); st.y = Math.min(st.y, maxH() - st.height);
    palEd.refresh();
    redraw();
  };
  const redraw = () => {
    if (!st.width) return;
    preview.setSize(st.width, st.height, st.width <= 320 ? 2 : 1);
    preview.put(indexedImage(st.indices, st.width, st.height, st.palette));
    const used = new Set(st.indices).size;
    info.textContent = `${st.label}: ${st.width}x${st.height}, ${used} colours used`;
    refreshOut();
  };
  const refreshOut = () => {
    if (!out) return;
    out.refresh();
    if (!st.width) return;
    const r = makeSource(st);
    warn.replaceChildren(...(r.size > COM_LIMIT ? [warnLine(`about ${r.size} bytes: more than a .COM program can hold (${COM_LIMIT}). Use a smaller picture${title.includes("mode X") ? " or read the planes from files" : ""}.`)] : []));
  };
  const load = async (f) => {
    try {
      const pic = await loadPicture(f);
      st.src = pic.image; st.pcx = pic.indices ? pic : null; st.label = labelFrom(f.name); labelIn.value = st.label;
      convert();
    } catch (e) { ctx.toast(`Could not load ${f.name}: ${e.message}`); }
  };
  const palEd = vgaPaletteEditor(st.palette, { onchange: () => redraw() });
  const labelIn = text(st.label, (v) => { st.label = labelFrom(v || "picture"); refreshOut(); });
  const getOut = () => (st.width ? makeSource(st) : { source: "; load a picture first\n", files: {} });
  out = fm.filesOutput(ctx, () => getOut().source, () => getOut().files);
  const left = h("div", {},
    row(fileButton("Choose an image or PCX…", "image/*,.pcx", load),
      button("Export PCX", () => st.width && download(`${st.label}.pcx`, encodePcx(st.indices, st.width, st.height, st.palette))),
      button("Export palette", () => download(`${st.label}.pal`, vgaPaletteBytes(st.palette)))),
    info,
    field("Size", select([["scale", "scale to fit the screen"], ["stretch", "stretch to the screen"], ["crop", "as is (cropped)"]], st.size, (v) => { st.size = v; convert(); })),
    field("Colours", number(st.colors, { min: 2, max: 256, oninput: (v) => { st.colors = Math.max(2, Math.min(256, v | 0)); convert(); } }),
      h("span", { class: "t-dim" }, "from entry"), number(0, { min: 0, max: 255, oninput: (v) => { st.first = Math.max(0, Math.min(255, v | 0)); convert(); } })),
    field("Dithering", select(DITHERS, "none", (v) => { st.dither = v; convert(); })),
    row(button("Remap to this palette", () => convert(true)), h("span", { class: "t-dim" }, "after editing colours: maps the picture to the entries in use")),
    section("Palette", palEd),
    row(field("X", number(0, { min: 0, max: 319, step: widthStep, oninput: (v) => { st.x = Math.max(0, Math.min(320 - st.width, (v | 0) - ((v | 0) % widthStep))); refreshOut(); } })),
      field("Y", number(0, { min: 0, max: 239, oninput: (v) => { st.y = Math.max(0, Math.min(maxH() - st.height, v | 0)); refreshOut(); } }))),
    ...(extraOptions ? extraOptions(st, refreshOut, convert) : []),
  );
  const right = h("div", {}, h("div", { class: "t-scroll" }, preview), previewExtra ? previewExtra(st) : null, warn,
    row(field("Label", labelIn), checkbox(false, (v) => { st.program = v; refreshOut(); }, "a complete .COM program")),
    out);
  root.append(dropTarget(split(left, right), load));
  return { st, redraw };
}

register({
  id: "dos-vga",
  name: "VGA mode 13h picture",
  group: "MS-DOS graphics",
  description: "An image or PCX to 256 colours (6-bit DAC values), a palette editor, PCX export, and a mode 13h loader",
  targets: ["dos"],
  open(ctx, root) {
    pictureTool(ctx, root, {
      title: "320x200, 256 colours.", maxW: () => 320, maxH: () => 200, widthStep: 1,
      makeSource: (st) => vgaSource(ctx.target, { ...st, count: Math.max(1, Math.min(256 - st.first, st.colors)) }),
      extraOptions: (st, refresh) => [field("Palette as", select([["db", "db data"], ["file", "a project file"]], "db", (v) => { st.paletteAs = v; refresh(); }))],
    });
  },
});

register({
  id: "dos-modex",
  name: "Mode X planar splitter",
  group: "MS-DOS graphics",
  description: "An image to the four planes of unchained VGA (320x240 or 320x200), with the mode set-up and map-mask writes",
  targets: ["dos"],
  open(ctx, root) {
    const planesView = [0, 1, 2, 3].map(() => pixelCanvas(80, 60, 1));
    let tool = null;
    tool = pictureTool(ctx, root, {
      title: "Mode X: 320x240 (or 200), plane = x & 3.", maxW: () => 320, maxH: () => (tool ? tool.st.lines : 240), widthStep: 4,
      makeSource: (st) => {
        const pl = modexPlanes(st.indices, st.width, st.height), q = st.width >> 2;
        pl.forEach((p, i) => { planesView[i].setSize(q, st.height, 1); planesView[i].put(indexedImage(p, q, st.height, st.palette)); });
        return modexSource(ctx.target, { ...st, count: Math.max(1, Math.min(256 - st.first, st.colors)) });
      },
      extraOptions: (st, refresh, convert) => {
        st.lines = 240; st.embed = true;
        return [
          field("Mode", select([[240, "320x240 (square pixels, 60 Hz)"], [200, "320x200 (70 Hz)"]], 240, (v) => { st.lines = Number(v); convert(); })),
          field("Planes", select([["embed", "in the program (.incbin)"], ["files", "read from files at run time"]], "embed", (v) => { st.embed = v === "embed"; refresh(); })),
          h("div", { class: "t-dim" }, "Read from files: the plane files (PICTURE.P0-P3, full 320-pixel rows) go next to the .COM on the DOS disk; Insert adds them to the project too, and Download saves them."),
          button("Download plane files", () => {
            if (!st.width) return;
            const r = modexSource(ctx.target, { ...st, count: 1 });
            for (const [n, d] of Object.entries(r.files)) download(n, d);
          }),
        ];
      },
      previewExtra: () => h("div", {}, h("div", { class: "t-dim" }, "The four planes (each a quarter of the width):"), row(...planesView)),
    });
  },
});

// ------------------------------------------------------------------------ speaker UI

register({
  id: "dos-speaker",
  name: "PC speaker tune editor",
  group: "MS-DOS sound",
  description: "A one-voice melody to PIT channel 2 divisors and durations, with square-wave preview and a NASM player",
  targets: ["dos", "8086"],
  open(ctx, root) {
    const opt = { label: "tune", timing: "retrace", gap: true, program: false };
    let song = null;
    try { const raw = globalThis.localStorage && globalThis.localStorage.getItem("necro.dos.speaker"); if (raw) song = JSON.parse(raw).song; } catch (e) { song = null; }
    if (!song || !song.channels || song.channels.length !== 1) {
      song = emptySong(1, 32, 8);
      [60, 64, 67, 72, 67, 64, 60, null, 62, 65, 69, 74, 69, 65, 62, -1].forEach((n, i) => { if (n !== null) song.channels[0][i * 2] = { note: n, inst: 0, vol: null }; });
    }
    const fps = () => (opt.timing === "retrace" ? RETRACE_HZ : BIOS_HZ);
    const info = h("div", { class: "t-dim" });
    let out = null;
    const events = () => speakerEvents(song, { gap: opt.gap });
    const refresh = () => {
      const ev = events(), frames = ev.reduce((a, e) => a + e.frames, 0);
      info.textContent = `${ev.length} events, ${frames} frames (${(frames / fps()).toFixed(2)} s at ${fps().toFixed(1)} a second).`;
      if (out) out.refresh();
      try { globalThis.localStorage && globalThis.localStorage.setItem("necro.dos.speaker", JSON.stringify({ song })); } catch (e) { /* full */ }
    };
    const trRoot = h("div");
    new Tracker(trRoot, {
      channels: ["Speaker"], instruments: ["square"], song, noteRange: [24, 108],
      render: (sg) => renderSpeaker(speakerEvents(sg, { gap: opt.gap }), fps()),
      onchange: refresh,
    });
    out = fm.filesOutput(ctx, () => speakerSource(ctx.target, events(), opt));
    root.append(h("div", {},
      h("div", { class: "t-dim" }, "One voice: the PIT makes one square wave. \"Frames a row\" counts the timing unit below."),
      trRoot, info,
      row(field("Timing", select([["retrace", "vertical retrace (70 Hz)"], ["bios", "BIOS tick (18.2 Hz)"]], "retrace", (v) => { opt.timing = v; refresh(); })),
        checkbox(true, (v) => { opt.gap = v; refresh(); }, "a frame of silence between notes"),
        field("Label", text(opt.label, (v) => { opt.label = labelFrom(v || "tune"); refresh(); })),
        checkbox(false, (v) => { opt.program = v; refresh(); }, "a complete .COM program")),
      out));
    refresh();
    return () => stop();
  },
});

// --------------------------------------------------------------------------- OPL UI

function oplPreset(name, fb, cnt, m, c) {
  const p = fm.defaultOplPatch(name);
  p.fb = fb; p.cnt = cnt;
  p.ops = [{ ...p.ops[0], ...m }, { ...p.ops[1], ...c }];
  return fm.fixOplPatch(p);
}

/** The starting AdLib bank. */
export function defaultOplBank() {
  return [
    oplPreset("piano", 3, 0, { mul: 1, tl: 28, ar: 15, dr: 3, sl: 6, rr: 4, egt: 0, ksl: 1 }, { mul: 1, tl: 0, ar: 15, dr: 2, sl: 7, rr: 4, egt: 0 }),
    oplPreset("bass", 6, 0, { mul: 0, tl: 22, ar: 15, dr: 5, sl: 4, rr: 6, egt: 1 }, { mul: 1, tl: 0, ar: 15, dr: 3, sl: 3, rr: 7, egt: 1 }),
    oplPreset("organ", 0, 1, { mul: 2, tl: 8, ar: 15, dr: 0, sl: 0, rr: 7, egt: 1 }, { mul: 1, tl: 2, ar: 15, dr: 0, sl: 0, rr: 7, egt: 1 }),
    oplPreset("brass", 5, 0, { mul: 1, tl: 18, ar: 7, dr: 2, sl: 1, rr: 6, egt: 1, vib: 1 }, { mul: 1, tl: 0, ar: 8, dr: 2, sl: 1, rr: 6, egt: 1, vib: 1 }),
    oplPreset("lead", 7, 0, { mul: 1, tl: 30, ar: 15, dr: 1, sl: 2, rr: 5, egt: 1, ws: 1 }, { mul: 1, tl: 0, ar: 15, dr: 1, sl: 2, rr: 5, egt: 1, ws: 2 }),
    oplPreset("bell", 2, 0, { mul: 7, tl: 20, ar: 15, dr: 4, sl: 9, rr: 3, egt: 0 }, { mul: 2, tl: 0, ar: 15, dr: 3, sl: 9, rr: 3, egt: 0 }),
  ];
}

let OPL_BANK = null;
/** The AdLib bank shared by the patch editor and the tracker (kept in the browser's storage). */
export function oplBank() {
  if (!OPL_BANK) OPL_BANK = fm.patchBank("necro.dos.opl", defaultOplBank, fm.fixOplPatch);
  return OPL_BANK;
}

const OPL_CONNECTIONS = [
  { edges: [[1, 2]], carriers: [2], pos: { 1: [0, 0.5], 2: [1, 0.5] } },
  { edges: [], carriers: [1, 2], pos: { 1: [0, 0], 2: [0, 1] } },
];

register({
  id: "dos-opl",
  name: "AdLib / OPL2 patch editor",
  group: "MS-DOS sound",
  description: "2-operator OPL2 patches with live preview, SBI import/export, register writes with the AdLib delays and a note table",
  targets: ["dos", "8086"],
  open(ctx, root) {
    const bank = oplBank();
    let cur = 0, hold = 0.6, chord = false;
    const opt = { all: false, routines: true, notes: true, lo: 24, hi: 96, dam: 0, dvb: 0 };
    const scope = fm.scopeCanvas(360, 60);
    const diagram = h("canvas", { width: 200, height: 80, class: "t-pixels", style: { width: "200px", height: "80px" } });
    const p = () => bank.patches[cur];
    let out = null, saveTimer = 0;
    const touched = () => {
      clearTimeout(saveTimer); saveTimer = setTimeout(() => bank.save(), 300);
      fm.drawAlgorithm(diagram, OPL_CONNECTIONS[p().cnt], { labels: { 1: "M", 2: "C" } });
      if (out) out.refresh();
    };
    const playNote = (n) => {
      const r = fm.renderOplPatch(p(), chord ? [n, n + 4, n + 7] : [n], { hold, release: 0.8, dam: opt.dam, dvb: opt.dvb });
      fm.drawScope(scope, r.samples);
      play(r.samples, r.rate);
    };
    const bankSel = select([], 0, (v) => { cur = Number(v); build(); });
    const syncBank = () => { bankSel.replaceChildren(...bank.patches.map((q, i) => h("option", { value: String(i) }, `${i}: ${q.name}`))); bankSel.value = String(cur); };
    const editor = h("div");
    const sl = (o, k, max, label) => field(label, slider(o[k], { min: 0, max, oninput: (v) => { o[k] = v; touched(); } }));
    const flag = (o, k, label) => checkbox(!!o[k], (v) => { o[k] = v ? 1 : 0; touched(); }, label);
    const build = () => {
      const q = p();
      syncBank();
      const ops = q.ops.map((o, i) => section(i ? "Carrier" : "Modulator",
        row(flag(o, "am", "AM"), flag(o, "vib", "VIB"), flag(o, "egt", "sustain (EG-TYP)"), flag(o, "ksr", "KSR")),
        sl(o, "mul", 15, "MULT"),
        field("KSL", select([[0, "0"], [2, "1.5 dB/oct"], [1, "3 dB/oct"], [3, "6 dB/oct"]], o.ksl, (v) => { o.ksl = Number(v); touched(); })),
        sl(o, "tl", 63, "TL"),
        sl(o, "ar", 15, "AR"), sl(o, "dr", 15, "DR"), sl(o, "sl", 15, "SL"), sl(o, "rr", 15, "RR"),
        field("Wave", select([[0, "0: sine"], [1, "1: half sine"], [2, "2: absolute sine"], [3, "3: quarter sine"]], o.ws, (v) => { o.ws = Number(v); touched(); }))));
      editor.replaceChildren(
        row(field("Name", text(q.name, (v) => { q.name = v || "patch"; syncBank(); touched(); })),
          field("Connection", select([[0, "FM: modulator -> carrier"], [1, "additive: both heard"]], q.cnt, (v) => { q.cnt = Number(v); touched(); })),
          field("Feedback", select([0, 1, 2, 3, 4, 5, 6, 7], q.fb, (v) => { q.fb = Number(v); touched(); }))),
        h("div", { style: { display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: "6px" } }, ...ops));
      touched();
    };
    const importPatch = async (f) => {
      try { bank.patches.push(fm.parseSbi(await readBytes(f))); cur = bank.patches.length - 1; build(); ctx.toast(`Imported ${f.name}`); } catch (e) { ctx.toast(`Could not import ${f.name}: ${e.message}`); }
    };
    out = fm.filesOutput(ctx, () => oplPatchSource(ctx.target, opt.all ? bank.patches : [p()], opt));
    const top = h("div", {},
      row(bankSel,
        button("New", () => { bank.patches.push(fm.defaultOplPatch(`patch${bank.patches.length}`)); cur = bank.patches.length - 1; build(); }),
        button("Duplicate", () => { bank.patches.push(fm.fixOplPatch(JSON.parse(JSON.stringify({ ...p(), name: p().name + "_copy" })))); cur = bank.patches.length - 1; build(); }),
        button("Delete", () => { if (bank.patches.length > 1) { bank.patches.splice(cur, 1); cur = Math.min(cur, bank.patches.length - 1); build(); } }),
        fileButton("Import SBI…", ".sbi", importPatch),
        button("Export SBI", () => download(`${labelFrom(p().name)}.sbi`, fm.makeSbi(p()))),
        button("Reset bank", () => { bank.patches.splice(0, bank.patches.length, ...defaultOplBank()); cur = 0; build(); })),
      row(diagram, h("div", {},
        fm.pianoKeys(playNote),
        row(checkbox(false, (v) => { chord = v; }, "major chord"), h("span", { class: "t-dim" }, "hold (s)"), number(hold, { min: 0.05, max: 5, step: 0.05, oninput: (v) => { hold = Math.max(0.05, v || 0.05); } }), button("■", () => stop())),
        row(checkbox(false, (v) => { opt.dam = v ? 1 : 0; }, "deep AM (4.8 dB)"), checkbox(false, (v) => { opt.dvb = v ? 1 : 0; }, "deep vibrato (14 cents)")),
        scope)),
      editor);
    const outPane = h("div", {},
      row(checkbox(false, (v) => { opt.all = v; out.refresh(); }, "every patch in the bank"),
        checkbox(true, (v) => { opt.routines = v; out.refresh(); }, "routines (opl_write, opl_init, opl_patch, opl_note, opl_off)"),
        checkbox(true, (v) => { opt.notes = v; out.refresh(); }, "note table")),
      row(field("Notes from", number(opt.lo, { min: 0, max: 127, oninput: (v) => { opt.lo = Math.max(0, Math.min(127, v | 0)); out.refresh(); } })),
        field("to", number(opt.hi, { min: 0, max: 127, oninput: (v) => { opt.hi = Math.max(opt.lo, Math.min(127, v | 0)); out.refresh(); } }))),
      h("div", { class: "t-dim" }, "The deep AM / vibrato switches are register BDh, shared by every channel (opl_init clears it)."),
      out);
    const t = tabs([["Patch", top], ["Output", outPane]]);
    onTab(t, () => out.refresh());
    root.append(t);
    build();
    return () => { stop(); clearTimeout(saveTimer); bank.save(); };
  },
});

/** A short song for the AdLib tracker to start with. */
export function oplDemoSong() {
  const s = emptySong(9, 32, 8);
  [36, 36, 43, 41].forEach((n, i) => { s.channels[0][i * 8] = { note: n, inst: 1, vol: null }; s.channels[0][i * 8 + 6] = { note: -1, inst: 1, vol: null }; });
  [[0, [60, 64, 67]], [16, [57, 60, 65]]].forEach(([r, ns]) => ns.forEach((n, k) => { s.channels[1 + k][r] = { note: n, inst: 0, vol: 11 }; }));
  [72, 74, 76, 79, 76, 74, 72, 67].forEach((n, i) => { s.channels[4][i * 4] = { note: n, inst: 4, vol: 12 }; });
  return s;
}

register({
  id: "dos-opl-tracker",
  name: "AdLib tracker",
  group: "MS-DOS sound",
  description: "9 OPL2 channels with your patches: a register stream and a NASM player",
  targets: ["dos", "8086"],
  open(ctx, root) {
    const bank = oplBank();
    let song = null;
    try { const raw = globalThis.localStorage && globalThis.localStorage.getItem("necro.dos.oplsong"); if (raw) song = JSON.parse(raw).song; } catch (e) { song = null; }
    if (!song || !song.channels || song.channels.length !== 9) song = oplDemoSong();
    const opt = { label: "song", player: true, routines: true, timing: "retrace" };
    const fps = () => (opt.timing === "retrace" ? RETRACE_HZ : BIOS_HZ);
    const info = h("div", { class: "t-dim" });
    let out = null;
    const stream = () => oplStream(song, bank.patches);
    const refresh = () => {
      const s = stream();
      info.textContent = `${s.bytes.length} bytes of stream, ${s.frames} frames a loop (${(s.frames / fps()).toFixed(2)} s).`;
      if (out) out.refresh();
      try { globalThis.localStorage && globalThis.localStorage.setItem("necro.dos.oplsong", JSON.stringify({ song })); } catch (e) { /* full */ }
    };
    const trRoot = h("div");
    const tr = new Tracker(trRoot, {
      channels: Array.from({ length: 9 }, (_, i) => `OPL ${i + 1}`), instruments: bank.patches.map((p) => p.name), song, noteRange: [12, 107],
      render: (sg) => { const s = oplStream(sg, bank.patches); return renderOplStream(s.bytes, s.loop, s.frames, fps()); },
      onchange: refresh,
    });
    out = fm.filesOutput(ctx, () => oplTrackerSource(ctx.target, stream(), { ...opt, fps: fps() }));
    root.append(h("div", {},
      row(button("Reload patches", () => tr.setInstruments(bank.patches.map((p) => p.name))),
        button("Clear song", () => { song.channels = emptySong(9, song.rows, song.speed).channels; tr.changed(); }),
        button("Demo song", () => { const d = oplDemoSong(); song.channels = d.channels; song.speed = d.speed; tr.resize(d.rows); })),
      h("div", { class: "t-dim" }, "Each channel plays the bank's patches (edit them in the AdLib patch editor, then Reload patches); the volume column lowers the carrier 3 dB a step. \"Frames a row\" counts the timing unit below."),
      trRoot, info,
      row(field("Timing", select([["retrace", "vertical retrace (70 Hz)"], ["bios", "BIOS tick (18.2 Hz)"]], "retrace", (v) => { opt.timing = v; refresh(); })),
        field("Label", text(opt.label, (v) => { opt.label = labelFrom(v || "song"); refresh(); })),
        checkbox(true, (v) => { opt.player = v; refresh(); }, "player (opl_start, opl_frame)"),
        checkbox(true, (v) => { opt.routines = v; refresh(); }, "opl_write and friends")),
      out));
    refresh();
    return () => stop();
  },
});
