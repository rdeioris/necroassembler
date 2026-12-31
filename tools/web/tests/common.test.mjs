import { test, check, assemble, assertEqual, assert, contains, inOrder } from "../harness.mjs";
import { TARGETS, syntax, packWords, allTools } from "../../../web/tools/core.js";
import { compile, evaluate } from "../../../web/tools/common/expr.js";
import { tableValues, tableSource, TABLE_PRESETS, NOTE_FORMULAS, rangeOf } from "../../../web/tools/common/tables.js";
import { memoryMap, classifyLine, atOffset } from "../../../web/tools/common/memmap.js";
import { countCycles, frameBudget, evalOperand, CYCLE_CPUS } from "../../../web/tools/common/cycles.js";
import { defaultFont, defaultGlyph, glyphRows, fontSource, fontTiles, glyphsFromImage, rowsToGlyph, shiftGlyph, resizeGlyph } from "../../../web/tools/common/font.js";
import { TILE_FORMATS } from "../../../web/tools/tiles.js";

// importing the module registers its tools without touching the DOM
await import("../../../web/tools/common.js");

const sum = (r) => [r.min, r.max];
const rowsOf = (r) => r.rows.filter((x) => x.kind !== "blank" && x.kind !== "skip").map((x) => [x.min, x.max]);

test("common: tools register under node", () => {
  const ids = allTools().filter((t) => t.targets === "*").map((t) => t.id);
  for (const id of ["bin2data", "memmap", "cycles", "tablegen", "fontbuilder"]) assert(ids.includes(id), `${id} registered`);
});

// ------------------------------------------------------------------------- expressions

test("common: expression evaluator", () => {
  assertEqual(evaluate("1 + 2 * 3"), 7, "precedence");
  assertEqual(evaluate("2 ^ 3 ^ 2"), 512, "right-assoc power");
  assertEqual(evaluate("-2 ^ 2"), -4, "unary minus binds looser than ^");
  assertEqual(evaluate("$10 + 0x10 + 0b11"), 35, "radixes");
  assertEqual(evaluate("n % 10", { n: 23 }), 3, "remainder");
  assertEqual(evaluate("n > 3 ? 1 : 2", { n: 5 }), 1, "ternary");
  assertEqual(evaluate("max(1, 7, 3) + clamp(20, 0, 10)"), 17, "functions");
  assert(Math.abs(evaluate("sin(pi / 2)") - 1) < 1e-12, "sin(pi/2)");
  for (const bad of ["1 +", "foo(1)", "alert(1)", "constructor", "x.y", "1; 2", "this"]) {
    let threw = false;
    try { compile(bad, ["n"]); } catch { threw = true; }
    assert(threw, `rejects ${bad}`);
  }
});

// ------------------------------------------------------------------------------ tables

test("common: sine table values and range", () => {
  const p = TABLE_PRESETS.sine;
  const t = tableValues({ expr: p.expr, vars: p.vars, length: 256, size: 1, signed: true });
  assertEqual(t.values.length, 256, "length");
  assertEqual([t.values[0], t.values[64], t.values[128], t.values[192]], [0, 127, 0, -127], "quadrants");
  const u = tableValues({ expr: p.expr, vars: { ...p.vars, amp: 200, offset: 128 }, length: 64, size: 1, signed: false });
  assert(u.clipped > 0, "clipping counted");
  assert(Math.max(...u.values) === 255 && Math.min(...u.values) === 0, "clamped to a byte");
  assertEqual(rangeOf(2, true), [-32768, 32767], "16-bit signed range");
});

test("common: tables assemble on every target with the right bytes", () => {
  const p = TABLE_PRESETS.sine;
  for (const target of Object.keys(TARGETS)) {
    for (const size of [1, 2, 4]) {
      const { values } = tableValues({ expr: p.expr, vars: { ...p.vars, amp: 100 }, length: 32, size, signed: true });
      const src = tableSource(target, { label: "sine_tab", values, size, title: "sine" }) + "\n";
      const r = check(target, src);
      const want = size === 1 ? values.map((v) => v & 255) : Array.from(packWords(values.map((v) => v >>> 0), size, syntax(target).bigEndian));
      assert(contains(inOrder(target, r.bytes), want), `${target} size ${size}: table bytes`);
      assertEqual(r.symbols.SINE_TAB_LEN, 32, `${target}: length constant`);
    }
  }
});

test("common: decimal tables (negative values) assemble", () => {
  for (const target of Object.keys(TARGETS)) {
    const values = [-5, 3, -128, 127];
    const r = check(target, tableSource(target, { label: "d", values, size: 1, hex: false }) + "\n");
    assert(contains(inOrder(target, r.bytes), values.map((v) => v & 255)), `${target}: decimal bytes`);
  }
});

test("common: note tables", () => {
  const f = NOTE_FORMULAS.nes_pulse;
  const t = tableValues({ expr: f.expr, vars: f.vars, length: 1, size: 2, note: { first: 69, a4: 440 } });
  assertEqual(t.values[0], Math.round(1789773 / (16 * 440) - 1), "NES A4 period");     // 253
  const gb = tableValues({ expr: NOTE_FORMULAS.gb_pulse.expr, vars: {}, length: 1, size: 2, note: { first: 69 } });
  assertEqual(gb.values[0], Math.round(2048 - 131072 / 440), "Game Boy A4");            // 1750
  const ym = tableValues({ expr: NOTE_FORMULAS.ym2612.expr, vars: NOTE_FORMULAS.ym2612.vars, length: 1, size: 2, note: { first: 69 } });
  assertEqual(ym.values[0] >> 11, 4, "YM2612 block of A4");
  assert(Math.abs((ym.values[0] & 0x7FF) - 1084) <= 2, "YM2612 F-number of A4 is about 1084");
  // every note formula evaluates with its own variables
  for (const [k, n] of Object.entries(NOTE_FORMULAS)) {
    const r = tableValues({ expr: n.expr, vars: n.vars, length: 12, size: 2, note: { first: n.first } });
    assertEqual(r.bad, 0, `${k}: finite`);
  }
});

// -------------------------------------------------------------------------- memory map

test("common: memory map of a 6502 program", () => {
  const src = [
    "        .org $0000",
    "vars:   .ram 16",
    "COUNT = 3",
    "        .org $8000 $80FF",
    "start:  lda #1",
    "        sta $2000",
    "loop:   jmp loop",
    "table:  .db 1, 2, 3, 4",
    "        .align 16",
    "tail:   .db 9",
  ].join("\n");
  const r = check("6502", src);
  const m = memoryMap(r, { "main.s": src });
  const byName = Object.fromEntries(m.labels.map((l) => [l.name, l]));
  assert(!byName.COUNT, "constants are not labels");
  assertEqual([byName.start.address, byName.start.size, byName.start.kind], [0x8000, 5, "code"], "start");
  assertEqual([byName.loop.size, byName.table.size, byName.table.kind], [3, 4 + 4, "data"], "loop, table (to the next label, alignment included)");
  assertEqual([byName.vars.kind, byName.vars.size], ["ram", 16], "reserved RAM");
  assertEqual(m.totals.code, 8, "code bytes");
  assertEqual(m.totals.data, 5, "data bytes");
  assertEqual(m.totals.fill, 4, "alignment fill");
  assertEqual(m.size, 256, "padded output");
  assertEqual(m.totals.padding, 256 - 17, "padding up to the end of the .org region");
  assertEqual(m.padding[0].fill, 0, "padding value");
  assert(m.gaps.length === 1 && m.gaps[0].from === 16 && m.gaps[0].to === 0x8000, "free address space between RAM and ROM");
  const hit = atOffset(m, 6);
  assertEqual(hit.label.name, "loop", "label at an offset");
  assertEqual(classifyLine("label: dc.w 1"), "data", "classify data");
  assertEqual(classifyLine("  ld a, b"), "code", "classify code");
});

test("common: memory map works on every target", () => {
  const progs = {
    sms: "start: ld a, 1\n jp start\nmsg: .db 1,2\n",
    gameboy: ".org $0000 $7fff\n.goto $150\nstart: ld a, 1\n jp start\nmsg: .db 1,2\n",
    genesis: "start: move.w #1,d0\n bra start\nmsg: dc.b 1,2\n",
    gba: "start: mov r0, #1\n b start\nmsg: .byte 1,2\n",
    dos: "org 100h\nstart: mov ax, 1\n jmp start\nmsg db 1,2\n",
    psx: "start: li $t0, 1\n j start\n nop\nmsg: .byte 1,2\n",
    gamecube: "start: li r3, 1\n b start\nmsg: .byte 1,2\n",
    saturn: "start: mov #1, r0\n bra start\n nop\nmsg: .byte 1,2\n",
    snes: "start: lda #1\n jmp start\nmsg: .db 1,2\n",
  };
  for (const [t, src] of Object.entries(progs)) {
    const r = assemble(src, t, {});
    if (!r.ok) continue;                                  // (a target that needs more setup is fine: the tool reports it)
    const m = memoryMap(r, { "main.s": src });
    const names = m.labels.map((l) => l.name);
    assert(names.includes("start") && names.includes("msg"), `${t}: labels found (${names})`);
    assert(m.totals.data >= 2 && m.totals.code > 0, `${t}: code and data counted`);
    const msg = m.labels.find((l) => l.name === "msg");
    assertEqual(r.bytes[msg.offset], 1, `${t}: msg offset points at its bytes`);
  }
});

// ------------------------------------------------------------------------ cycle counts

test("common: 6502 cycles", () => {
  const src = "loop: lda #1\n sta $2000\n lda $10,x\n lda ($20),y\n sta $0300,y\n inc $10\n asl a\n bne loop\n rts\n .db 1\n";
  const r = countCycles(src, "6502");
  assertEqual(rowsOf(r), [[2, 2], [4, 4], [4, 4], [5, 6], [5, 5], [5, 5], [2, 2], [2, 4], [6, 6]], "per line");
  assertEqual(sum(r), [35, 38], "total");
  assertEqual(r.rows[9].kind, "skip", "data is skipped");
  // with the listing lengths, a symbol settles zero page vs absolute
  const r2 = countCycles(" lda var\n lda var\n", "6502", { lengths: [2, 3] });
  assertEqual(rowsOf(r2), [[3, 3], [4, 4]], "zero page / absolute from the lengths");
  const r3 = countCycles(" lda var\n", "6502", { symbols: { var: 0x80 } });
  assertEqual(rowsOf(r3), [[3, 3]], "zero page from the symbol");
  const u = countCycles(" frobnicate\n", "6502");
  assertEqual([u.unknown, u.rows[0].kind], [1, "unknown"], "unknown instruction marked");
});

test("common: 65C816 cycles follow m/x and rep/sep", () => {
  const src = " lda #1\n rep #$30\n lda #1\n ldx $10\n sep #$20\n lda $10\n inc $1234\n";
  const r = countCycles(src, "65816", { m16: false, x16: false });
  assertEqual(rowsOf(r), [[2, 2], [3, 3], [3, 3], [4, 4], [3, 3], [3, 3], [6, 6]], "8 then 16 bits");
  const r2 = countCycles(" lda $10\n inc $10\n lda $1234,x\n", "65816", { m16: true, x16: true, dpAligned: false });
  assertEqual(rowsOf(r2), [[5, 5], [8, 8], [6, 6]], "16-bit, unaligned direct page, 16-bit index");
  const r3 = countCycles(" .a16\n lda #1\n lda f:$7E0000\n jsl $018000\n bra *\n", "65816");
  assertEqual(rowsOf(r3), [[3, 3], [6, 6], [8, 8], [3, 3]], ".a16, long addressing, jsl, bra");
  const r4 = countCycles(" lda #1\n", "65816", { lengths: [3] });
  assertEqual(rowsOf(r4), [[3, 3]], "immediate width from the assembled length");
});

test("common: Z80 cycles", () => {
  const src = " ld a,(hl)\n ld (ix+3),a\n ld hl,(1234h)\n ld bc,(1234h)\n add a,b\n add hl,de\n push af\n ex af,af'\n jr nz,$\n djnz $\n ldir\n out ($be),a\n bit 7,(iy+1)\n ret c\n inc ix\n";
  const r = countCycles(src, "z80");
  assertEqual(rowsOf(r), [[7, 7], [19, 19], [16, 16], [20, 20], [4, 4], [11, 11], [11, 11], [4, 4], [7, 12], [8, 13], [16, 21], [11, 11], [20, 20], [5, 11], [10, 10]], "T-states");
  assertEqual(r.unknown, 0, "all known");
});

test("common: Game Boy cycles in M-cycles", () => {
  const src = "  ld a,(hl+)\n  ldh ($44),a\n  ld a,($ff00+c)\n  ld [hl],5\n  swap a\n  bit 3,(hl)\n  call nz,1234\n  ld hl,sp+2\n  add sp,-2\n  jp hl\n";
  const r = countCycles(src, "lr35902");
  assertEqual(rowsOf(r), [[2, 2], [3, 3], [2, 2], [3, 3], [2, 2], [3, 3], [3, 6], [3, 3], [4, 4], [1, 1]], "M-cycles");
  assertEqual(r.scale, 4, "4 clocks an M-cycle");
});

test("common: SPC700 cycles", () => {
  const src = " mov a,#$10\n mov $f2,a\n mov a,!$1234+x\n mov [$10]+y,a\n cbne $12,lbl\n bbs $20.3,lbl\n mul ya\n div ya,x\n mov $12,#3\n set1 $10.2\n bne lbl\n call !$0800\n";
  const r = countCycles(src, "spc700");
  assertEqual(rowsOf(r), [[2, 2], [4, 4], [5, 5], [7, 7], [5, 7], [5, 7], [9, 9], [12, 12], [5, 5], [4, 4], [2, 4], [8, 8]], "cycles");
});

test("common: 68000 cycles", () => {
  const src = [
    "loop    move.w  #$0F00,$180(a6)   comment text",
    "        move.l  (a0)+,(a1)+",
    "        add.w   d0,d1",
    "        add.l   (a0),d1",
    "        addq.w  #1,d0",
    "        add.w   #3,d0",
    "        lsl.w   #2,d0",
    "        movem.l d0-d7/a0-a6,-(sp)",
    "        jsr     (a0)",
    "        lea     8(a0),a1",
    "        dbra    d0,loop",
    "        rts",
    "        dc.w    1",
    "        mulu    d1,d0",
    "label   equ     5",
  ].join("\n");
  const r = countCycles(src, "68000");
  assertEqual(rowsOf(r), [[16, 16], [20, 20], [4, 4], [14, 14], [4, 4], [4, 4], [10, 10], [128, 128], [16, 16], [8, 8], [10, 14], [16, 16], [38, 70]], "cycles");
  // the assembled length tells abs.w from abs.l
  const a = countCycles(" move.w lbl,d0\n move.w lbl,d0\n", "68000", { lengths: [4, 6] });
  assertEqual(rowsOf(a), [[12, 12], [16, 16]], "abs.w / abs.l from the lengths");
  // unindented pasted code
  assertEqual(rowsOf(countCycles("move.w d0,d1\nrts\n", "68000")), [[4, 4], [16, 16]], "unindented");
});

test("common: 8086 cycles", () => {
  const src = "start: mov ax, 1\n mov ax, [bx+si]\n mov [bp+di+4], ax\n add word [1234h], 5\n inc cx\n rep movsb\n jnz start\n int 21h\n push ax\n mov al, es:[di]\nmsg db 1\n";
  const r = countCycles(src, "8086");
  assertEqual(rowsOf(r), [[4, 4], [15, 15], [20, 20], [23, 23], [2, 2], [9, 9], [4, 16], [51, 51], [11, 11], [15, 15]], "8086 clocks");
  assert(r.extra[0].includes("17"), "rep per-iteration cost reported");
  const r88 = countCycles(" mov ax, [bx]\n push ax\n mov al, [bx]\n", "8086", { cpu8088: true });
  assertEqual(rowsOf(r88), [[17, 17], [15, 15], [13, 13]], "8088 word transfers");
});

test("common: cycle counter copes with any text", () => {
  for (const cpu of Object.keys(CYCLE_CPUS)) {
    const r = countCycles("garbage ((( ,,, \n\n label:\n  .db 1\n ; comment\n /* x */ \n 'q'\n", cpu);
    assert(r.rows.length === 8, `${cpu}: rows`);
  }
  assertEqual(evalOperand("<$1234"), 0x34, "low byte");
  assertEqual(evalOperand(">$1234"), 0x12, "high byte");
  assertEqual(evalOperand("$10+2*3"), 22, "operand expressions");
  assertEqual(evalOperand("20h"), 32, "h suffix");
  assertEqual(evalOperand("label", {}), null, "unknown symbols");
});

test("common: frame budgets", () => {
  const nes = frameBudget("nes");
  assert(Math.abs(nes.rows[0].cycles - 29780.67) < 1, "NES frame cycles");
  assertEqual(frameBudget("gameboy").rows[0].cycles, 17556, "Game Boy frame in M-cycles");
  assertEqual(frameBudget("sms").rows[0].cycles, 59736, "SMS frame");
  assert(Math.abs(frameBudget("genesis").rows[0].cycles - 128005.7) < 1, "Mega Drive frame");
  for (const k of ["snes", "amiga", "dos", "spc700"]) assert(frameBudget(k).rows.length > 0, k);
});

// -------------------------------------------------------------------------------- fonts

test("common: default font glyphs", () => {
  const A = defaultGlyph(65);
  assertEqual(Array.from(glyphRows(A)), [0x38, 0x44, 0x44, 0x44, 0x7C, 0x44, 0x44, 0x00], "'A' rows (5x7 at x+1)");
  assertEqual(defaultFont(32, 95).length, 64, "ASCII 32-95");
  const tall = defaultGlyph(65, 16, 1, 4);
  assertEqual(tall.length, 128, "8x16");
  assertEqual(Array.from(glyphRows(tall)).slice(4, 8), [0x38, 0x44, 0x44, 0x44], "8x16 placed lower");
  assertEqual(rowsToGlyph(glyphRows(A)), A, "rows round trip");
  assertEqual(Array.from(glyphRows(shiftGlyph(A, -1, 0))).slice(0, 1), [0x70], "shift left");
  assertEqual(resizeGlyph(A, 16).length, 128, "resize");
});

test("common: font source assembles on every target, bytes intact", () => {
  const glyphs = defaultFont(32, 126);
  for (const target of Object.keys(TARGETS)) {
    const src = fontSource(target, glyphs, { label: "font", first: 32, mode: "rows" }) + "\n";
    const r = check(target, src);
    const A = glyphRows(glyphs[65 - 32]);
    assert(contains(inOrder(target, r.bytes), Array.from(A)), `${target}: 'A' rows`);
    assertEqual(r.bytes.length >= 95 * 8, true, `${target}: size`);
    assertEqual(r.symbols.FONT_COUNT, 95, `${target}: count constant`);
  }
});

test("common: font in every tile format", () => {
  const glyphs = defaultFont(48, 57);
  for (const [fmt, f] of Object.entries(TILE_FORMATS)) {
    const ink = (1 << f.bpp) - 1;
    const bytes = fontTiles(glyphs, fmt, { ink });
    assertEqual(bytes.length, 10 * f.bytes, `${fmt} size`);
    const back = f.decode(bytes.subarray(f.bytes, 2 * f.bytes));         // '1'
    assertEqual(Array.from(back).map((v) => (v ? 1 : 0)), Array.from(glyphs[1]), `${fmt} decodes to the glyph`);
    const src = fontSource("snes", glyphs, { mode: "tiles", format: fmt, ink, first: 48 }) + "\n";
    const r = check("snes", src);
    assert(contains(r.bytes, Array.from(bytes)), `${fmt}: bytes in the output`);
  }
  // NES 2bpp 'A' with ink 1: plane 0 is the glyph, plane 1 empty
  const nes = fontTiles([defaultGlyph(65)], "nes2", { ink: 1 });
  assertEqual(Array.from(nes.subarray(0, 8)), Array.from(glyphRows(defaultGlyph(65))), "NES plane 0");
  assertEqual(Array.from(nes.subarray(8, 16)), [0, 0, 0, 0, 0, 0, 0, 0], "NES plane 1");
  // 8x16 layouts
  const t16 = defaultFont(65, 66, 16);
  const pairs = fontTiles(t16, "gb2", { layout: "pairs" }), rows = fontTiles(t16, "gb2", { layout: "rows" });
  assertEqual(Array.from(pairs.subarray(16, 32)), Array.from(rows.subarray(32, 48)), "bottom of 'A': second tile in pairs, third in rows");
  for (const target of ["gameboy", "genesis", "gba", "dos"]) check(target, fontSource(target, t16, { mode: "tiles", format: "gb2", layout: "rows", first: 65 }) + "\n");
});

test("common: glyphs from an image grid", () => {
  // two 8x8 cells side by side: white background, black ink; draw 'A' and '1' from the default font
  const w = 16, h = 8, data = new Uint8ClampedArray(w * h * 4).fill(255);
  const src = [defaultGlyph(65), defaultGlyph(49)];
  src.forEach((g, k) => { for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) if (g[y * 8 + x]) { const i = (y * w + k * 8 + x) * 4; data[i] = data[i + 1] = data[i + 2] = 0; } });
  const got = glyphsFromImage({ width: w, height: h, data }, { count: 2 });
  assertEqual(got[0], src[0], "'A' from the image");
  assertEqual(got[1], src[1], "'1' from the image");
  // inverted image (light ink on dark) gives the same glyphs
  const inv = data.map((v, i) => (i % 4 === 3 ? 255 : 255 - v));
  assertEqual(glyphsFromImage({ width: w, height: h, data: inv }, { count: 2 })[0], src[0], "light ink");
});

test("common: memory map of Amiga hunks", () => {
  const src = " section a,code\nstart: move.w #1,d0\n bra start\n section b,data\nmsg: dc.b 1,2\n section c,bss\nbuf: ds.b 10\n section a,code\nmore: nop\n";
  const r = check("amiga", src);
  const m = memoryMap(r, { "main.s": src }, "amiga");
  assertEqual(m.spaces.map((s) => s.type), ["code", "data", "bss"], "hunks");
  const by = Object.fromEntries(m.labels.map((l) => [l.name, l]));
  assertEqual([by.start.space, by.msg.space, by.buf.space, by.more.space], [0, 1, 2, 0], "labels in their hunks");
  assertEqual(Array.from(r.bytes.subarray(by.start.offset, by.start.offset + 4)), [0x30, 0x3C, 0x00, 0x01], "code offset in the file");
  assertEqual(Array.from(r.bytes.subarray(by.msg.offset, by.msg.offset + 2)), [1, 2], "data offset in the file");
  assertEqual([by.buf.kind, by.buf.size], ["ram", 10], "bss");
  assertEqual(m.totals.code, 8, "code bytes");
  const one = " move.w #1,d0\nmsg: dc.b 1,2\n";
  const m1 = memoryMap(check("amiga", one), { "main.s": one }, "amiga");
  assertEqual(m1.labels[0].offset, 32 + 4, "single hunk: offsets past the hunk header");
  // the hunks come from the listing, not from the source: without its text (an include, a macro)
  // the bss line is still reserved space in hunk 2, not bytes at the end of the file
  const blind = memoryMap(r, {}, "amiga");
  const bss = blind.segments.filter((s) => s.space === 2);
  assertEqual(bss.map((s) => [s.reserved, s.size]), [[true, 10]], "bss hunk without the source");
  assertEqual(blind.segments.filter((s) => s.space === 0 && !s.reserved).reduce((n, s) => n + s.size, 0), 8, "code hunk");
});

// The windows themselves, opened under a tiny stand-in for the DOM: every tool opens on several
// targets (and on a source that does not assemble), and every control's handler runs without
// throwing. The globals are removed afterwards.
test("common: tool windows open and their controls run (fake DOM)", async () => {
  const core = await import("../../../web/tools/core.js");
  class FakeNode {}
  class El extends FakeNode {
    constructor(tag) { super(); Object.assign(this, { tagName: tag.toUpperCase(), children: [], style: {}, on: {}, value: "", textContent: "", className: "", width: 300, height: 150, checked: false, files: [] }); this.classList = { add() {}, remove() {}, toggle() {} }; }
    append(...c) { this.children.push(...c); }
    replaceChildren(...c) { this.children = c; }
    get lastChild() { return this.children[this.children.length - 1]; }
    setAttribute() {}
    addEventListener(t, f) { (this.on[t] ||= []).push(f); }
    removeEventListener() {}
    getBoundingClientRect() { return { left: 0, top: 0, width: 100, height: 20 }; }
    click() {}
    getContext() { return new Proxy({}, { get: (t, k) => (k in t ? t[k] : () => {}), set: (t, k, v) => { t[k] = v; return true; } }); }
  }
  const saved = { Node: globalThis.Node, document: globalThis.document, window: globalThis.window };
  Object.assign(globalThis, { Node: FakeNode, document: { createElement: (t) => new El(t), createTextNode: (s) => Object.assign(new El("#text"), { textContent: s }) }, window: { addEventListener() {}, removeEventListener() {} } });
  const hadClipboard = "clipboard" in navigator;
  if (!hadClipboard) Object.defineProperty(navigator, "clipboard", { value: { writeText() {} }, configurable: true });
  const errors = [];
  try {
    const progs = {
      nes: "start: lda #1\n sta $2000\nloop: jmp loop\nmsg: .db 1,2\n",
      snes: "start: rep #$30\n lda #1\nloop: bra loop\n",
      genesis: "start: move.w #1,d0\n bra start\nmsg: dc.b 1,2\n",
      amiga: " section a,code\nstart: move.w #1,d0\n section b,data\nmsg: dc.b 1,2\n",
      dos: "org 100h\nstart: mov ax, 1\n jmp start\nmsg db 1,2\n",
      gameboy: "start: ld a,(hl+)\n jr start\n",
      gba: "start: mov r0, #1\n b start\n",
      sms: "start: ld a,1\n not an instruction\n",          // does not assemble
    };
    const walk = (el, fn) => { fn(el); for (const c of el.children || []) if (c instanceof El) walk(c, fn); };
    for (const [target, src] of Object.entries(progs)) {
      for (const tool of core.allTools().filter((t) => t.targets === "*")) {
        let last = null;
        const files = new Map();
        const ctx = {
          target, cpu: core.cpuOf(target), console: core.consoleOf(target), syntax: core.syntax(target),
          insert() {}, selection: () => src, replaceSelection() {}, source: () => src, files,
          addFile: (n, d) => files.set(n, d), removeFile() {}, toast() {}, close() {},
          assemble: () => (last = assemble(src, target, Object.fromEntries(files))), lastResult: () => last,
        };
        const root = new El("div");
        try {
          const cleanup = tool.open(ctx, root);
          const els = [];
          walk(root, (el) => els.push(el));
          for (const el of els) for (const [ev, fs] of Object.entries(el.on)) for (const f of fs) {
            try { f({ preventDefault() {}, button: 0, buttons: 1, clientX: 5, clientY: 5, dataTransfer: { files: [] } }); } catch (e) { errors.push(`${tool.id} on ${target}: ${el.tagName} ${ev}: ${e.message}`); }
          }
          if (cleanup) cleanup();
        } catch (e) { errors.push(`${tool.id} on ${target}: open: ${e.message}`); }
      }
    }
  } finally {
    Object.assign(globalThis, saved);
    if (!hadClipboard) delete navigator.clipboard;
    for (const k of Object.keys(saved)) if (saved[k] === undefined) delete globalThis[k];
  }
  assertEqual(errors, [], "handler errors");
});
