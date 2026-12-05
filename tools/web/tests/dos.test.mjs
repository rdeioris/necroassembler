import { test, check, assertEqual, assert, contains } from "../harness.mjs";
import { allTools, packWords } from "../../../web/tools/core.js";
import { emptySong } from "../../../web/tools/tracker.js";
import * as fm from "../../../web/tools/fm.js";
import * as D from "../../../web/tools/dos.js";
import { openAll } from "./fm_domstub.mjs";

const le16 = (v) => packWords(v, 2, false);

function image(w, hh, fn) {
  const img = { width: w, height: hh, data: new Uint8ClampedArray(w * hh * 4) };
  for (let y = 0; y < hh; y++) for (let x = 0; x < w; x++) img.data.set([...fn(x, y), 255], (y * w + x) * 4);
  return img;
}
const freqOf = (samples, rate, seconds) => { let zc = 0; const n = Math.round(rate * seconds); for (let i = 1; i < n; i++) if (samples[i - 1] < 0 && samples[i] >= 0) zc++; return zc / seconds; };

test("dos: tools register", () => {
  const ids = allTools().map((t) => t.id);
  for (const id of ["dos-vga", "dos-modex", "dos-speaker", "dos-opl", "dos-opl-tracker"]) assert(ids.includes(id), `${id} registered`);
  for (const t of allTools().filter((t) => t.id.startsWith("dos-"))) assert(t.targets.includes("dos"), `${t.id} targets dos`);
});

test("dos: mode 13h conversion and palette", () => {
  const img = image(8, 4, (x) => (x < 3 ? [255, 0, 0] : x < 6 ? [0, 255, 0] : [0, 0, 255]));
  const r = D.vgaConvert(img, { colors: 3, first: 16 });
  assertEqual(new Set(r.indices).size, 3, "three colours");
  assert(Array.from(r.indices).every((v) => v >= 16 && v < 19), "placed from entry 16");
  assertEqual(r.palette[0], D.defaultVgaPalette()[0], "the rest of the palette is kept");
  const red = r.palette[r.indices[0]];
  assertEqual(Array.from(D.vgaPaletteBytes(r.palette, r.indices[0], 1)), [63, 0, 0], "6-bit DAC values");
  assertEqual(red, [255, 0, 0], "snapped to the DAC's levels");
  const kept = D.vgaConvert(img, { colors: 3, first: 16, palette: r.palette, keep: true });
  assertEqual(Array.from(kept.indices), Array.from(r.indices), "remap to the same palette");
});

test("dos: mode 13h source assembles as a .COM", () => {
  const img = image(320, 10, (x, y) => [x & 255, y * 20, (x * 3) & 255]);
  const r = D.vgaConvert(img, { colors: 64 });
  for (const [x, y, w, paletteAs] of [[0, 0, 320, "db"], [16, 50, 320, "file"]]) {
    const st = { label: "pic", width: w, height: 10, indices: r.indices, palette: r.palette, first: 0, count: 64, x, y, paletteAs, program: true };
    const out = D.vgaSource("dos", st);
    const res = check("dos", out.source, out.files);
    assert(contains(res.bytes, D.vgaPaletteBytes(r.palette, 0, 64)), "palette bytes");
    assert(contains(res.bytes, r.indices.subarray(0, 400)), "pixels");
    assertEqual(res.bytes[0], 0xE8, "the program starts with a call");
    assert(out.source.includes(x ? "add di, 0" : "rep movsw"), "copies whole rows or row by row");
  }
  const small = { label: "s", width: 4, height: 2, indices: Uint8Array.of(1, 2, 3, 4, 5, 6, 7, 8), palette: r.palette, first: 0, count: 16, x: 10, y: 3, paletteAs: "db", program: false };
  const res = check("8086", "org 100h\n" + D.vgaSource("8086", small).source, D.vgaSource("8086", small).files);
  assert(contains(res.bytes, [0xBF, ...le16([3 * 320 + 10])]), "mov di, y*320+x");
});

test("dos: PCX round trip", () => {
  const w = 13, hh = 5, idx = Uint8Array.from({ length: w * hh }, (_, i) => (i < 20 ? 0xC7 : (i * 37) & 255));
  const pal = Array.from({ length: 256 }, (_, i) => [i, 255 - i, (i * 3) & 255]);
  const pcx = D.encodePcx(idx, w, hh, pal);
  assertEqual([pcx[0], pcx[2], pcx[3], pcx[65]], [0x0A, 1, 8, 1], "8-bit RLE, one plane");
  const back = D.decodePcx(pcx);
  assertEqual([back.width, back.height], [w, hh], "size");
  assertEqual(Array.from(back.indices), Array.from(idx), "pixels (with runs and bytes >= C0h)");
  assertEqual(back.palette[200], pal[200], "palette");
  assertEqual(Array.from(back.image.data.slice(0, 4)), [...pal[0xC7], 255], "RGBA");
});

test("dos: mode X planes and set-up", () => {
  const w = 8, hh = 2, idx = Uint8Array.from({ length: 16 }, (_, i) => i);
  const pl = D.modexPlanes(idx, w, hh);
  assertEqual(pl.map((p) => Array.from(p)), [[0, 4, 8, 12], [1, 5, 9, 13], [2, 6, 10, 14], [3, 7, 11, 15]], "plane = x & 3");
  const img = image(320, 16, (x, y) => [(x * 7) & 255, y * 16, 128]);
  const r = D.vgaConvert(img, { colors: 32 });
  for (const lines of [240, 200]) {
    const st = { label: "mx", width: 320, height: 16, indices: r.indices, palette: r.palette, first: 0, count: 32, x: 0, y: 4, lines, embed: true, program: true };
    const out = D.modexSource("dos", st);
    const res = check("dos", out.source, out.files);
    const planes = D.modexPlanes(r.indices, 320, 16);
    assert(contains(res.bytes, planes[2]), `${lines}: plane 2 embedded`);
    assert(contains(res.bytes, [0xB8, 0x02, 0x04]), "map mask for plane 2: mov ax, 0402h");
    assertEqual(contains(res.bytes, le16(D.MODEX_CRTC)), lines === 240, `${lines}: CRTC table`);
  }
  const files = D.modexSource("dos", { label: "mx", width: 160, height: 16, indices: D.vgaConvert(image(160, 16, (x) => [x, 0, 0]), { colors: 8 }).indices, palette: r.palette, first: 0, count: 8, x: 40, y: 0, lines: 240, embed: false, program: true });
  assertEqual(Object.keys(files.files), ["MX.P0", "MX.P1", "MX.P2", "MX.P3"], "DOS file names");
  assertEqual(files.files["MX.P0"].length, 80 * 16, "padded to whole rows");
  const res = check("dos", files.source, files.files);
  assert(contains(res.bytes, Array.from("MX.P3\0", (c) => c.charCodeAt(0))), "file names in the program");
});

test("dos: PC speaker tune", () => {
  assertEqual(D.pitDivisor(440), 2712, "A4");
  const song = emptySong(1, 8, 4);
  song.channels[0][0] = { note: 69, inst: 0, vol: null };
  song.channels[0][2] = { note: 69, inst: 0, vol: null };
  song.channels[0][4] = { note: -1, inst: 0, vol: null };
  song.channels[0][6] = { note: 81, inst: 0, vol: null };
  const ev = D.speakerEvents(song, { gap: true });
  assertEqual(ev, [{ div: 2712, frames: 7 }, { div: 0, frames: 1 }, { div: 2712, frames: 8 }, { div: 0, frames: 8 }, { div: 1356, frames: 8 }], "events with a gap between repeated notes");
  assertEqual(D.speakerEvents(song, { gap: false })[0], { div: 2712, frames: 8 }, "no gap");
  const r = D.renderSpeaker([{ div: 2712, frames: 70 }], 70, 44100);
  assert(Math.abs(freqOf(r.samples, r.rate, 0.9) - 440) < 3, "square wave at 440 Hz");
  for (const timing of ["retrace", "bios"]) {
    const src = D.speakerSource("dos", ev, { label: "tune", timing, program: true });
    const res = check("dos", src);
    assert(contains(res.bytes, le16([2712, 7, 0, 1, 2712, 8])), `${timing}: the table`);
    assert(contains(res.bytes, [0xB0, 0xB6, 0xE6, 0x43]), "mov al, 0b6h / out 43h, al");
  }
  check("8086", D.speakerSource("8086", ev, { routine: true }));
});

test("dos: OPL2 patches, routines and notes", () => {
  const p = fm.defaultOplPatch("x");
  p.fb = 5; p.cnt = 1;
  p.ops[0] = { am: 1, vib: 0, egt: 1, ksr: 0, mul: 2, ksl: 2, tl: 10, ar: 15, dr: 3, sl: 4, rr: 5, ws: 1 };
  p.ops[1] = { am: 0, vib: 1, egt: 0, ksr: 1, mul: 1, ksl: 1, tl: 0, ar: 14, dr: 2, sl: 3, rr: 6, ws: 2 };
  const b = fm.oplPatchBytes(p);
  assertEqual(b, [0xA2, 0x51, 0x8A, 0x40, 0xF3, 0xE2, 0x45, 0x36, 1, 2, 0x0B], "SBI order");
  const regs = fm.oplPatchRegs(p, 4);
  assertEqual(regs.map(([r]) => r), [0x29, 0x2C, 0x49, 0x4C, 0x69, 0x6C, 0x89, 0x8C, 0xE9, 0xEC, 0xC4], "channel 5's slots");
  assertEqual(fm.oplPatchBytes(p, { tlAdd: 8 })[2], 0x92, "additive: volume lowers the modulator too");
  const sbi = fm.makeSbi(p);
  assertEqual(JSON.stringify(fm.parseSbi(sbi)), JSON.stringify(p), "SBI round trip");
  assertEqual(fm.oplFnum(440), { fnum: 580, block: 4 }, "A4");
  assertEqual(D.oplNoteTable(69, 69), [(4 << 10) | 580], "note table word");
  for (const target of ["dos", "8086"]) {
    const res = check(target, "org 100h\n" + D.oplPatchSource(target, [p, fm.defaultOplPatch("y")], { lo: 60, hi: 71 }));
    assert(contains(res.bytes, b), `${target}: patch bytes`);
    assert(contains(res.bytes, le16(D.oplNoteTable(60, 71))), `${target}: note table`);
    assert(contains(res.bytes, [0, 1, 2, 8, 9, 10, 16, 17, 18]), `${target}: slot table`);
  }
});

test("dos: the OPL2 emulation", () => {
  const p = fm.defaultOplPatch();
  p.cnt = 1; p.ops[0].tl = 63; p.ops[1] = { ...p.ops[1], dr: 0, rr: 15, ws: 0, mul: 1 };
  const r = fm.renderOplPatch(p, [69], { hold: 0.5, release: 0.3 });
  assert(Math.abs(freqOf(r.samples, r.rate, 0.5) - 440) < 3, "A4 plays at 440 Hz");
  let tail = 0;
  for (const v of r.samples.subarray(-500)) tail = Math.max(tail, Math.abs(v));
  assert(tail < 0.02, "released");
  // waveform 1 (half sine) needs register 01h bit 5
  const opl = new fm.Opl2({ gain: 1 });
  opl.write(0x01, 0x20);
  const q = { ...p, ops: [p.ops[0], { ...p.ops[1], ws: 1 }] };
  opl.writes(fm.oplPatchRegs(q, 0)); opl.writes(fm.oplNoteRegs(0, 69));
  const s = opl.render(3000);
  assert(Math.min(...s) > -0.01 && Math.max(...s) > 0.3, "half sine has no negative half");
});

test("dos: AdLib tracker stream and player", () => {
  const song = emptySong(9, 8, 2);
  song.channels[0][0] = { note: 60, inst: 0, vol: null };
  song.channels[0][4] = { note: -1, inst: 0, vol: null };
  song.channels[8][2] = { note: 67, inst: 1, vol: 7 };
  const patches = [fm.defaultOplPatch("a"), fm.defaultOplPatch("b")];
  const st = D.oplStream(song, patches);
  assertEqual(st.frames, 16, "frames");
  let p = st.loop, frames = 0;
  const writes = [];
  for (;;) {
    const c = st.bytes[p++];
    if (c === 0xFF) break;
    if (c === 0xFE) { frames += st.bytes[p++]; continue; }
    writes.push([c, st.bytes[p++]]);
  }
  assertEqual(frames, 16, "waits add up");
  const { fnum, block } = fm.oplFnum(261.6255653005986);
  assert(writes.some(([r, v]) => r === 0xB0 && v === (0x20 | (block << 2) | (fnum >> 8))), "channel 1 key on");
  assert(writes.some(([r, v]) => r === 0xB0 && v === ((block << 2) | (fnum >> 8))), "channel 1 key off");
  assert(writes.some(([r, v]) => r === 0x55 && v === ((patches[1].ops[1].ksl << 6) | (patches[1].ops[1].tl + 32))), "channel 9's carrier TL lowered by volume 7");
  const r = D.renderOplStream(st.bytes, st.loop, st.frames, 70);
  let peak = 0;
  for (const v of r.samples) peak = Math.max(peak, Math.abs(v));
  assert(peak > 0.05, "it makes sound");
  const res = check("dos", "org 100h\n" + D.oplTrackerSource("dos", st, { label: "tune" }));
  assert(contains(res.bytes, st.bytes.slice(st.loop, st.loop + 30)), "stream bytes");
  assert(contains(res.bytes, le16([st.loop + 2])), "loop offset");
});

test("dos: every tool opens under a stub DOM", async () => {
  await openAll("dos", allTools().filter((t) => t.id.startsWith("dos-")));
});
