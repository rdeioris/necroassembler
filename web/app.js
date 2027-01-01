// The playground page: the WASM assembler, the target and its examples, assembling, project files,
// the tools and the reference, the menus, and starting and stopping the debugger.

import init, { assemble, compile_ghoul, targets, mnemonics, symbols, Debugger } from "./pkg/necro_wasm.js";
import { createSession } from "./debugger.js";
import { STARTERS, GHOUL_MAIN, buildGhoul } from "./ghoul.js";
import { PSX, loadBios } from "./psx-view.js";
import { MD } from "./md-view.js";
import { AMIGA } from "./amiga-view.js";
import { SMS, menuOptions } from "./sms-view.js";
import { NEOGEO, DIPS, menuOptions as neogeoOptions } from "./neogeo-view.js";
import { NES } from "./nes-view.js";
import { A26 } from "./a26-view.js";
import { APPLE2 } from "./apple2-view.js";
import { C64 } from "./c64-view.js";
import { MODE_OF } from "./desk/docks.js";
import { toolsFor, syntax, cpuOf, consoleOf } from "./tools/core.js";
import { loadTools } from "./tools/index.js";
import { wordAt } from "./tools/refsearch.js";
import { mnemonicOf, matchForm, formCycles, sumCycles } from "./tools/cycles.js";
import { language, ghoulLanguage, cpuFor, highlight } from "./tools/highlight.js";
import { createDesktop } from "./desk/desktop.js";
import { createBus } from "./desk/bus.js";
import { PANELS } from "./panels/index.js";

const EXAMPLES = {
  "6502": "; MOS 6502\n.org $8000\nreset:\n    LDX #0\nloop:\n    LDA message,X\n    BEQ done\n    STA $0200,X\n    INX\n    BNE loop\ndone:\n    JMP done\nmessage:\n    .asciiz \"HELLO\"\n",
  "z80": "; Z80\n.org $0000\n    LD HL,message\n    LD DE,$C000\n    LD BC,5\n    LDIR\nhalt:\n    JR halt\nmessage:\n    .ascii \"NECRO\"\n",
  "lr35902": "; Game Boy CPU\n.org $0150\n    LD HL,$C000\n    LD B,16\n    XOR A\nclear:\n    LD (HL+),A\n    DEC B\n    JR NZ,clear\n    HALT\n",
  "gameboy": "; Game Boy ROM: header, logo and checksums are generated\n.org $0000\n.goto $100\n.cartridge main\n.cartridge_title \"NECRO\"\n.goto $150\nmain:\n    DI\n    LD SP,$FFFE\n.loop:\n    HALT\n    JR .loop\n.goto $7FFF\n.db 0\n",
  "nes": "; NES ROM (iNES, NROM-128)\n.cartridge\n.cartridge_prg_roms 1\n.cartridge_chr_roms 0\n.org $C000\nreset:\n    SEI\n    CLD\n    LDX #$FF\n    TXS\nforever:\n    JMP forever\nnmi:\nirq:\n    RTI\n.goto $FFFA\n.dw nmi, reset, irq\n",
  "atari2600": "; Atari 2600 cartridge (4 KiB at $F000): a frame of 262 lines, a colour per line\n.org $F000\nreset:\n    SEI\n    CLD\n    LDX #$FF\n    TXS\nframe:\n    LDA #2\n    STA VBLANK\n    STA VSYNC\n    STA WSYNC\n    STA WSYNC\n    STA WSYNC\n    LDA #0\n    STA VSYNC\n    LDX #37\nvblank:\n    STA WSYNC\n    DEX\n    BNE vblank\n    STA VBLANK\n    LDX #192\nlines:\n    STX COLUBK\n    STA WSYNC\n    DEX\n    BNE lines\n    LDA #2\n    STA VBLANK\n    LDX #30\noverscan:\n    STA WSYNC\n    DEX\n    BNE overscan\n    JMP frame\n.goto $FFFA\n.dw reset, reset, reset\n",
  "apple2": "; Apple II binary (DOS 3.3 header, loaded at $0803): HELLO on the text screen, then the keys\n; typed (Keyboard window or the picture, while running) echoed after it\n.org $0803\nstart:\n    BIT TXTSET\n    BIT LOWSCR\n    LDX #0\nshow:\n    LDA message,X\n    BEQ wait\n    STA $0400,X\n    INX\n    BNE show\nwait:\n    LDA KBD\n    BPL wait\n    BIT KBDSTRB\n    STA $0400,X\n    INX\n    CPX #40\n    BNE wait\n    LDX #6\n    JMP wait\nmessage:\n    .db \"H\"|$80, \"E\"|$80, \"L\"|$80, \"L\"|$80, \"O\"|$80, \" \"|$80, 0\n",
  "c64": "; Commodore 64 program (PRG at $0801): a BASIC line SYS 2061, then a border colour a frame,\n; held while joystick 2's fire (Ctrl) is pressed\n.org $0801\n.basic_sys\nstart:\n    LDA #0\n    STA BGCOL0\nframe:\n    LDA RASTER\n    CMP #$80\n    BNE frame\n    LDA CIAPRA\n    AND #$10\n    BEQ wait\n    INC EXTCOL\nwait:\n    LDA RASTER\n    CMP #$80\n    BEQ wait\n    JMP frame\n",
  "sms": "; Sega Master System ROM (TMR SEGA header at $7FF0)\n.cartridge\n.org $0000\n    DI\n    IM 1\n    LD SP,$DFF0\nforever:\n    JR forever\n.goto $7FFF\n.db 0\n",
  "68000": "; Motorola 68000\n.org $1000\nstart:\n    lea     message(pc),a0\n    lea     $FF0000,a1\n    moveq   #5-1,d0\n.copy:\n    move.b  (a0)+,(a1)+\n    dbra    d0,.copy\n    rts\nmessage:\n    dc.b    \"NECRO\"\n    even\n",
  "genesis": "; Mega Drive / Genesis ROM: vector table, then the header at $100\n    dc.l    $00FFFE00, start\n    dcb.l   62, start\n    .cartridge\n    .cartridge_title \"NECROASSEMBLER\"\nstart:\n    move.w  #$2700,sr\n    lea     RAM,a0\n    move.w  #$1234,(a0)\nforever:\n    bra.s   forever\n",
  "neogeo": "; Neo Geo cartridge (.neo file): HELLO on the fix layer, a backdrop that changes each frame\n    dc.l    $10F300, $C00402    ; the stack and the system ROM's start\n    dcb.l   23, fault           ; vectors 2-24\n    dc.l    vblank\n    dcb.l   38, fault\n    .cartridge start\n    .cartridge_name \"HELLO\"\nstart:\n    move.w  #$7FFF,PALETTES+2   ; palette 0, colour 1: white\n    move.w  #1,REG_VRAMMOD\n    lea     message(pc),a0\n    move.w  #FIXMAP+16*32+15,d1 ; column 16, row 15\nshow:\n    move.w  d1,REG_VRAMADDR\n    moveq   #0,d0\n    move.b  (a0)+,d0\n    beq.s   wait\n    move.w  d0,REG_VRAMRW       ; the board's font: a tile per letter\n    add.w   #32,d1              ; a column to the right\n    bra.s   show\nwait:\n    move.w  #$2000,sr           ; interrupts on\nforever:\n    move.b  d0,REG_DIPSW        ; feed the watchdog\n    bra.s   forever\nvblank:\n    move.w  #4,REG_IRQACK\n    addq.w  #1,d7\n    move.w  d7,BACKDROP\n    move.b  d0,REG_DIPSW\n    rte\nfault:\n    bra.s   fault\nmessage:\n    dc.b    \"HELLO\", 0\n    even\n",
  "amiga": "; AmigaOS executable: absolute label addresses are relocated by the loader\nstart:\n    lea     CUSTOM,a6\n    move.w  #$0F00,d0\n.flash:\n    move.w  d0,COLOR00(a6)\n    subq.w  #1,d0\n    bne.s   .flash\n    lea     message,a0\n    moveq   #0,d0\n    rts\nmessage:\n    dc.b    \"NECRO\", 0\n    even\n",
  "arm": "@ ARM7TDMI: ARM and Thumb code, GNU syntax\n    .arm\nstart:\n    ldr     r0, =0x12345678     @ literal pool\n    mov     r1, #0xff000000     @ rotated immediate\n    add     r2, r1, r0, lsr #4\n    adr     r3, thumb + 1\n    bx      r3\n    .ltorg\n\n    .thumb\nthumb:\n    mov     r0, #10\n    mov     r1, #0\n.loop:\n    add     r1, r0\n    sub     r0, #1\n    bne     .loop\n    bx      lr\n",
  "thumb": "@ Thumb (ARM7TDMI in Thumb state)\nsum:\n    push    {r4, lr}\n    mov     r4, #0\n.loop:\n    ldrb    r2, [r0]\n    add     r4, r2\n    add     r0, #1\n    sub     r1, #1\n    bne     .loop\n    mov     r0, r4\n    pop     {r4, pc}\n",
  "gba": "@ Game Boy Advance ROM: green screen\n    .cartridge\n    .cartridge_title \"NECRO\"\n    .arm\nstart:\n    ldr     r0, =REG_DISPCNT\n    mov     r1, #0x0400         @ mode 0, background 2\n    strh    r1, [r0]\n    ldr     r0, =PALRAM\n    ldr     r1, =0x03e0\n    strh    r1, [r0]\nforever:\n    b       forever\n",
  "mips": "# MIPS R3000A: delay slots are filled by hand\nstart:\n    li      $t0, 10\n    move    $t1, $zero\nloop:\n    addu    $t1, $t1, $t0\n    addiu   $t0, $t0, -1\n    bnez    $t0, loop\n    nop\n    la      $a0, result\n    jr      $ra\n    sw      $t1, 0($a0)         # in the delay slot\nresult:\n    .word   0\n",
  "ppc": "# PowerPC 750CL (GNU syntax): sum a table\nstart:\n    lis     r3, (table - 4)@ha\n    addi    r3, r3, (table - 4)@l\n    li      r4, 4\n    mtctr   r4\n    li      r5, 0\nloop:\n    lwzu    r6, 4(r3)\n    add     r5, r5, r6\n    bdnz+   loop\n    blr\ntable:\n    .long   1, 2, 3, 4\n",
  "gamecube": "# GameCube executable (DOL): fill a 640x480 YUV frame buffer in MEM1\nstart:\n    lis     r4, 0x0100          # at 0x01000000\n    lis     r5, 0x1080          # a dark YUV pair\n    ori     r5, r5, 0x1080\n    lis     r6, (640*480/2)@h\n    ori     r6, r6, (640*480/2)@l\n    mtctr   r6\n    oris    r4, r4, 0xc000      # uncached\n    subi    r4, r4, 4\nfill:\n    stwu    r5, 4(r4)\n    bdnz    fill\nforever:\n    b       forever\n",
  "8086": "; Intel 8086 (NASM syntax)\nbits 16\norg 0x7c00\nstart:\n    mov si, message\n    mov ah, 0x0e        ; BIOS teletype\n.next:\n    lodsb\n    test al, al\n    jz .done\n    int 0x10\n    jmp short .next\n.done:\n    hlt\n    jmp .done\nmessage:\n    db \"necro\", 0\n",
  "65816": "; WDC 65C816 (ca65 syntax): .smart follows rep/sep\n.smart\nstart:\n    clc\n    xce                 ; native mode\n    rep #$30            ; 16-bit A, X, Y\n    lda #$1234\n    ldx #$0000\n    sta $7E2000,x       ; a long address\n    sep #$20            ; 8-bit A\n    lda #$56\n    sta $10             ; direct page\nforever:\n    bra forever\n",
  "spc700": "; SPC700, the Super Nintendo's sound CPU\n.org $0200\nstart:\n    mov a, #$12\n    mov y, #$34\n    mul ya              ; ya = a * y\n    movw $00, ya        ; direct page\n    mov !$1234, a       ; ! for an absolute address\n    set1 $20.3          ; a bit\nforever:\n    bra forever\n",
  "snes": "; Super Nintendo ROM (LoROM): header, vectors and checksum are generated\n    .cartridge\n    .cartridge_title \"NECRO\"\n    .cartridge_reset start\n    .smart\nstart:\n    sei\n    clc\n    xce\n    rep #$30\n    ldx #$1FFF\n    txs\n    sep #$20\n    stz CGADD           ; colour 0\n    lda #$E0            ; green\n    sta CGDATA\n    lda #$03\n    sta CGDATA\n    lda #$0F\n    sta INIDISP         ; full brightness\nforever:\n    bra forever\n",
  "sh2": "! Hitachi SH-2 (GNU syntax): sum a table\nstart:\n    mova    table,r0\n    mov     r0,r1\n    mov     #4,r2\n    mov     #0,r3\n1:  mov.l   @r1+,r0\n    dt      r2\n    bf/s    1b\n    add     r0,r3           ! delay slot: runs before the branch\n    mov.l   #0x06080000,r4  ! literal pool\n    rts\n    mov.l   r3,@r4\n    .align  2\ntable:\n    .long   1, 2, 3, 4\n",
  "saturn": "! Sega Saturn program (master SH-2, loaded at $06004000): a blue back screen\n    .saturn_title \"NECRO\"\nstart:\n    mov.l   #BKTAU,r1\n    mov     #0,r0\n    mov.w   r0,@r1          ! back colour at VRAM $0\n    mov.l   #BKTAL,r1\n    mov.w   r0,@r1\n    mov.l   #VDP2_VRAM,r1\n    mov.w   #0x7C00,r0      ! blue (0BBBBBGGGGGRRRRR)\n    mov.w   r0,@r1\n    mov.l   #TVMD,r1\n    mov.w   #0x8000,r0      ! display on, 320x224\n    mov.w   r0,@r1\nforever:\n    bra     forever\n    nop\n",
  "dos": "; MS-DOS .COM program: run it in DOSBox\n    org 100h\n    mov dx, hello\n    mov ah, 9           ; print a $-terminated string\n    int 21h\n    mov ax, 4c00h       ; exit with code 0\n    int 21h\nhello:\n    db 'Hello from necroassembler!', 13, 10, '$'\n",
  "psx": "# PlayStation executable (PS-X EXE): fill VRAM with blue\nstart:\n    la      $a0, GP1\n    sw      $zero, 0($a0)       # reset the GPU\n    lui     $t0, 0x0300\n    sw      $t0, 0($a0)         # display on\n    la      $a1, GP0\n    lui     $t0, 0x02ff         # fill rectangle with blue\n    sw      $t0, 0($a1)\n    sw      $zero, 0($a1)       # at 0,0\n    li      $t0, 0x01e00140     # 320x480\n    sw      $t0, 0($a1)\nforever:\n    b       forever\n    nop\n",
};

const $ = (id) => document.getElementById(id);
let last = null, lastResult = null;
// the assembly the last Ghoul program that compiled gave, and why it isn't the source's (or "")
let generated = "", generatedNote = "";
// project files for .include / .incbin / Ghoul's use: name -> string or Uint8Array
const files = new Map();

// ------------------------------------------------------------------------------ the desktop
// Every panel is a tab in a docked area (web/desk/desktop.js, web/panels/). The editor and the output are always
// open: `editor` and `O(id)` reach into them wherever they are.
const bus = createBus();
// the reference's index.json, fetched once (a promise, or null before the first look)
let refIndex = null;
const app = {
  toolContext: () => toolContext(),
  target: () => $("target").value,
  /** What the Assembly panel shows: the generated source, coloured, and why it is out of date. */
  assembly: () => ({ html: !generated ? "" : asmLang() ? highlight(generated, asmLang()) : esc(generated), error: generatedNote }),
  /** Goes to the Ghoul line that line `line` of the generated assembly comes from. */
  showOrigin(line) {
    const e = !generatedNote && lastResult?.listing?.find((x) => x.file === "main.s" && x.line === line && x.originFile === GHOUL_MAIN);
    if (e) jumpTo(e.originLine, 1);
  },
  toast: (msg) => toast(msg),
  referenceIndex: () => (refIndex ??= fetch("reference/index.json").then((r) => (r.ok ? r.json() : null)).catch(() => null)),
};
// the cycle-level debugger (web/debugger.js): one session at a time, its panels in web/panels/
const MACHINES = { psx: PSX, genesis: MD, amiga: AMIGA, sms: SMS, neogeo: NEOGEO, nes: NES, atari2600: A26, apple2: APPLE2, c64: C64 };
let session = null;
let bios; // OpenBIOS (web/bios), looked for the first time the PlayStation is debugged; null if missing
// The real ROMs a machine can boot with (its description's romFiles, in web/roms: the Apple II's
// and the C64's, which can't be published), by target, looked for the first time it is debugged:
// { option: bytes } of those found, null if none is there.
const roms = {};
async function loadRoms(files) {
  const found = {};
  await Promise.all(Object.entries(files).map(async ([key, file]) => {
    try {
      const r = await fetch(file);
      if (r.ok) found[key] = new Uint8Array(await r.arrayBuffer());
    } catch { /* not there */ }
  }));
  return Object.keys(found).length ? found : null;
}
// The Master System's Debug menu: the options its ROM's header asks for (Debugger.sms_defaults)
// and those changed in the menu since Debug was pressed
let smsDefaults = null, smsChosen = {};
/** Sets the Master System's options in the Debug menu, the impossible ones (PAL and FM on the Game
 *  Gear) disabled; the options to load with. */
function showSmsOptions() {
  const { options, disabled } = menuOptions(smsDefaults, smsChosen);
  $("dbgmodel").value = options.model;
  $("dbgvideo").value = options.video;
  $("dbgregion").value = options.region;
  $("dbgfm").checked = options.fm;
  $("dbgvideo").querySelector('option[value="pal"]').disabled = disabled.pal;
  $("dbgfm").disabled = disabled.fm;
  return options;
}
// The Neo Geo's Debug menu: the model, the region and the MVS's DIP switches, kept between runs
let neogeoChosen = {};
try { neogeoChosen = JSON.parse(localStorage.getItem("necro.neogeo")) ?? {}; } catch { /* never saved */ }
$("dbgneodips").innerHTML = DIPS.map((d, i) => `<label class="t-check" title="DIP switch ${i + 1}: ${d}"><input type="checkbox" data-dip="${i}">${i + 1}</label>`).join(" ");
/** Sets the Neo Geo's options in the Debug menu; the options to load with. */
function showNeogeoOptions() {
  const o = neogeoOptions(neogeoChosen);
  $("dbgneomodel").value = o.model;
  $("dbgneoregion").value = o.region;
  $("dbgneodips").hidden = o.model !== "mvs";
  for (const b of $("dbgneodips").querySelectorAll("input")) b.checked = !!((o.dips ?? 0) >> b.dataset.dip & 1);
  return o;
}
function panelContext({ id, kind, state, signal, setTitle, close }) {
  return {
    id, kind, state, signal, setTitle, close, app,
    on: (event, fn) => bus.on(event, fn, signal),
    open: (k, s, o) => desktop.open(k, s, o),
    session: () => session,
  };
}
const desktop = createDesktop({
  root: $("desktop"), panels: PANELS, context: panelContext, storage: localStorage,
  toast: (msg) => toast(msg),
  // keys pressed in a detached window go to the page's shortcuts too
  keys: { down: (e) => onKey(e), up: (e) => onKeyUp(e), blur: () => session?.releaseKeys() },
});
// The layout is restored (desktop.start) once WASM, the tools and the target are ready, near the end
// of this file: a restored tool or reference tab needs them. `editor` is set just before.
let editor;
const O = (id) => desktop.api("output").$(id);

function hexdump(bytes) {
  const lines = [];
  for (let i = 0; i < bytes.length && i < 0x4000; i += 16) {
    const row = Array.from(bytes.subarray(i, i + 16), (b) => b.toString(16).padStart(2, "0")).join(" ");
    lines.push(`<span class="addr">${i.toString(16).padStart(6, "0")}</span>  ${row}`);
  }
  if (bytes.length > 0x4000) lines.push(`<span class="addr">… ${bytes.length - 0x4000} more bytes (download to see all)</span>`);
  return lines.join("\n");
}

function esc(s) { return s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]); }

function jumpTo(line, column) {
  const ta = editor.ta, lines = ta.value.split("\n");
  let pos = 0;
  for (let i = 0; i < line - 1 && i < lines.length; i++) pos += lines[i].length + 1;
  pos += Math.max(0, column - 1);
  ta.ownerDocument.defaultView.focus(); // the editor may be in a browser window of its own
  ta.focus(); ta.setSelectionRange(pos, pos);
}

// ------------------------------------------------------------------- syntax colouring
// tools/highlight.js colours the editor (a <pre> under the transparent textarea) and the listing
// with the assembler's own mnemonics and the console's hardware register names.
let langCache = { target: null, lang: null, ghoul: null };
/** The language of the source in the editor. */
const lang = () => { const asm = asmLang(); return ghoulOn() ? langCache.ghoul : asm; };
/** The target's assembly, which is also what a Ghoul program becomes. */
function asmLang() {
  const target = $("target").value;
  if (langCache.target !== target) {
    let l = null;
    try { l = language(cpuFor(target), { mnemonics: mnemonics(target), symbols: symbols(target) }); } catch (e) { console.warn(e); }
    langCache = { target, lang: l, ghoul: l && ghoulLanguage(l) };
  }
  return langCache.lang;
}
function paint() {
  const ta = editor.ta, hl = editor.hl, l = lang();
  // the extra line keeps the copy as tall as the textarea's scrolling area
  hl.innerHTML = (l ? highlight(ta.value, l) : esc(ta.value)) + "\n ";
  hl.scrollTop = ta.scrollTop; hl.scrollLeft = ta.scrollLeft;
}
// on the frames of the window the editor is in: the page's may be hidden while a detached editor isn't
function paintSoon() {
  paintSoon.view?.cancelAnimationFrame(paintSoon.frame);
  paintSoon.view = editor.ta.ownerDocument.defaultView;
  paintSoon.frame = paintSoon.view.requestAnimationFrame(paint);
}

function run() {
  clearTimeout(checkSoon.timer);
  paint();
  const source = editor.ta.value, target = $("target").value, project = Object.fromEntries(files);
  const r = ghoulOn() ? buildGhoul({ assemble, compile_ghoul }, source, target, project) : assemble(source, target, project);
  if (r.asm) generated = r.asm;
  generatedNote = !ghoulOn() || r.asm ? "" : generated ? "The program has errors: this is what it last gave." : "The program has errors: nothing to show yet.";
  lastResult = r;
  const diags = r.ok ? r.warnings : r.diagnostics;
  O("diags").innerHTML = "";
  for (const d of diags) {
    const li = document.createElement("li");
    li.className = d.severity;
    li.textContent = d.text;
    if (d.file === mainFile()) li.onclick = () => jumpTo(d.line, d.column);
    O("diags").append(li);
  }
  if (r.ok) {
    last = r.bytes;
    O("status").className = "ok";
    O("status").textContent = `${r.bytes.length} bytes, ${Object.keys(r.symbols).length} symbols`;
    lineCycles = cyclesOf(r);
    O("out").innerHTML = view === "listing" ? listing(r) : hexdump(r.bytes);
  } else {
    last = null;
    lineCycles = [];
    O("status").className = "fail";
    O("status").textContent = `${diags.length} error${diags.length === 1 ? "" : "s"}`;
    O("out").innerHTML = "";
  }
  $("download").disabled = !last;
  if (!session) editor.setBars(diagnosticBars());
  showSelectionCycles();
  bus.emit("assembled", lastResult);
}

/** The tints of the lines of a Ghoul program with errors and warnings. */
function diagnosticBars() {
  if (!ghoulOn() || !lastResult) return [];
  const diags = lastResult.ok ? lastResult.warnings : lastResult.diagnostics;
  return diags.filter((d) => d.file === GHOUL_MAIN).map((d) => [d.line, "src-" + d.severity]);
}

/** Ghoul's errors show as you type. */
function checkSoon() {
  clearTimeout(checkSoon.timer);
  if (ghoulOn()) checkSoon.timer = setTimeout(run, 300);
}

// ------------------------------------------------------------------------------ language
// A target is programmed in assembly or, where the compiler knows it, in Ghoul.
const ghoulTargets = new Set();
const ghoulOn = () => $("language").value === "ghoul" && ghoulTargets.has($("target").value);
/** The name the program in the editor has in errors and listings. */
const mainFile = () => (ghoulOn() ? GHOUL_MAIN : "main.s");
const starter = () => (ghoulOn() ? STARTERS : EXAMPLES)[$("target").value] ?? "";
// the source left in the other language: { language, target, text }
let otherSource = null;

/** The language menu, for the targets that have a choice, and the Assembly panel, for Ghoul. */
function showLanguage() {
  $("language").hidden = !ghoulTargets.has($("target").value);
  const open = desktop.find("assembly");
  if (!ghoulOn()) { for (const id of open) desktop.close(id); return; }
  if (open.length || !PANELS.assembly.modes.includes(desktop.mode)) return;
  desktop.open("assembly");
  if (desktop.mode === "edit") desktop.open("output"); // its neighbour stays the one shown
}

/** The other language was chosen: its source comes back, or the target's first program. */
function changeLanguage() {
  stopDebugging();
  const language = $("language").value, target = $("target").value, kept = otherSource;
  otherSource = { language: language === "ghoul" ? "asm" : "ghoul", target, text: editor.ta.value };
  editor.ta.value = kept?.language === language && kept.target === target ? kept.text : starter();
  editor.ta.scrollTop = 0;
  sourceReplaced();
}

/** The editor holds another program: nothing of the one before is shown. */
function sourceReplaced() {
  generated = "";
  showLanguage();
  saveState();
  run();
}

// ------------------------------------------------------------------- listing and cycles
// Cycle counts come from web/reference/cycles.json (tools/docs/build.mjs): each instruction is
// matched to its documented form by mnemonic, operand shape, size and bytes.
let view = localStorage.getItem("necro.view") === "listing" ? "listing" : "hex";
let cycleTable = null, lineCycles = [];
fetch("reference/cycles.json").then((r) => (r.ok ? r.json() : null)).then((t) => { cycleTable = t; if (lastResult) run(); }).catch(() => {});

/** The text of a source file the listing names. */
function fileText(name) {
  if (name === "main.s") return ghoulOn() ? generated : editor.ta.value;
  const f = files.get(name);
  return typeof f === "string" ? f : null;
}

/** [{file, line, address, length, cycles, unit}] for every listing entry; `source` is the line of the
 *  program in the editor it is for, if any. */
function cyclesOf(r) {
  const target = $("target").value;
  const cpus = cycleTable?.targets[target] || [];
  const comment = syntax(target).comment;
  const linesOf = new Map(), states = new Map();
  return (r.listing || []).map((e) => {
    if (!linesOf.has(e.file)) {
      const lines = (fileText(e.file) ?? "").split("\n");
      // ARM code can switch to Thumb and back
      let cpu = cpus[0];
      const st = lines.map((l) => {
        if (/^\s*\.(thumb|code\s+16)\b/i.test(l)) cpu = "thumb";
        else if (/^\s*\.(arm|code\s+32)\b/i.test(l)) cpu = "arm";
        return cpu;
      });
      linesOf.set(e.file, lines); states.set(e.file, st);
    }
    const text = linesOf.get(e.file)[e.line - 1] ?? "";
    const cpu = e.cpu || states.get(e.file)[e.line - 1]; // a `.z80` file's lines say theirs
    const table = cpu && cycleTable?.cpus[cpu];
    let cycles = "";
    const w = table && e.length ? mnemonicOf(text, comment) : null;
    if (w) {
      const m = matchForm(table, cpu, w.words, w.rests, (r.image || r.bytes).subarray(e.offset, e.offset + e.length));
      if (m) cycles = formCycles(m.form, m.word);
    }
    const source = ghoulOn() ? e.originFile === GHOUL_MAIN && e.originLine : e.file === "main.s" && e.line;
    return { source, file: e.file, line: e.line, address: e.address, offset: e.offset, length: e.length, text, cycles, unit: table?.unit || "Cycles" };
  });
}

/** A source line for the listing, coloured, without its indentation. */
function colour(text) {
  const l = asmLang();
  return l ? highlight(text, l).replace(/^\s+/, "").replace(/\s+$/, "") : esc(text.trim());
}

function listing(r) {
  const bytes = r.image || r.bytes; // the offsets are into the image, where a target has one
  const rows = lineCycles.slice(0, 5000).map((c, i) => {
    const b = Array.from(bytes.subarray(c.offset, c.offset + Math.min(c.length, 6)), (x) => x.toString(16).padStart(2, "0")).join(" ") + (c.length > 6 && c.offset + 6 < bytes.length ? " …" : "");
    return `<span class="row" data-i="${i}"><span class="addr">${c.address.toString(16).toUpperCase().padStart(6, "0")}</span>  ${b.padEnd(19)} <span class="cyc">${esc(c.cycles).padEnd(12)}</span> ${colour(c.text)}</span>`;
  });
  if (lineCycles.length > 5000) rows.push(`<span class="addr">… ${lineCycles.length - 5000} more lines</span>`);
  const unit = lineCycles.find((c) => c.cycles)?.unit || "Cycles";
  return `<span class="addr">${"Address".padEnd(8)}${"Bytes".padEnd(20)}${unit.padEnd(13)}Source</span>\n` + rows.join("\n");
}

/** The cycles of the lines selected in the editor (or of the line the cursor is on). */
function showSelectionCycles() {
  const ta = editor.ta, el = O("selcycles");
  const lineAt = (p) => ta.value.slice(0, p).split("\n").length;
  const a = lineAt(ta.selectionStart), b = lineAt(Math.max(ta.selectionStart, ta.selectionEnd - (ta.selectionEnd > ta.selectionStart && ta.value[ta.selectionEnd - 1] === "\n" ? 1 : 0)));
  const sel = lineCycles.filter((c) => c.source && c.source >= a && c.source <= b && c.cycles);
  if (!sel.length) { el.textContent = ""; return; }
  const total = sumCycles(sel.map((c) => c.cycles));
  const unit = sel[0].unit.toLowerCase();
  el.textContent = a === b ? `line ${a}: ${total} ${unit}` : `lines ${a}-${b}: ${total} ${unit} (${sel.length} instruction${sel.length === 1 ? "" : "s"})`;
}

function setView(v) {
  view = v;
  localStorage.setItem("necro.view", v);
  O("viewhex").classList.toggle("on", v === "hex");
  O("viewlist").classList.toggle("on", v === "listing");
  if (lastResult?.ok) O("out").innerHTML = v === "listing" ? listing(lastResult) : hexdump(lastResult.bytes);
}

function download() {
  const ext = { gameboy: "gb", nes: "nes", atari2600: "a26", apple2: "bin", c64: "prg", sms: "sms", neogeo: "neo", genesis: "md", amiga: "exe", gba: "gba", psx: "exe", gamecube: "dol", dos: "com", snes: "sfc", saturn: "bin" }[$("target").value] || "bin";
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([last]));
  a.download = `program.${ext}`;
  a.click();
  URL.revokeObjectURL(a.href);
}

// ------------------------------------------------------------------------------ examples
// web/examples (written by tools/web/examples.mjs from examples/) holds a program for each
// feature of every platform; the menu lists the current target's first.
let exampleList = [];

async function loadExampleIndex() {
  try {
    const r = await fetch("examples/index.json");
    exampleList = r.ok ? await r.json() : [];
  } catch {
    exampleList = [];
  }
  fillExamples();
}

function fillExamples() {
  const sel = $("example");
  const target = $("target").value;
  const first = document.createElement("option");
  first.value = "";
  first.textContent = "Examples…";
  sel.replaceChildren(first);
  const platforms = [...new Set(exampleList.map((e) => e.platform))];
  const mine = (p) => exampleList.some((e) => e.platform === p && e.target === target);
  platforms.sort((a, b) => mine(b) - mine(a) || a.localeCompare(b));
  for (const p of platforms) {
    const group = document.createElement("optgroup");
    group.label = p;
    for (const e of exampleList.filter((x) => x.platform === p)) {
      const o = document.createElement("option");
      o.value = e.path;
      o.textContent = e.title;
      o.title = e.description;
      group.append(o);
    }
    sel.append(group);
  }
  sel.disabled = !exampleList.length;
}

async function loadExample() {
  const e = exampleList.find((x) => x.path === $("example").value);
  $("example").value = "";
  if (!e) return;
  try {
    const r = await fetch(`examples/${e.path}`);
    if (!r.ok) throw new Error(`${r.status} ${r.statusText}`);
    const text = await r.text();
    // the files it reads (.incbin, .tiles...) go in the file list under the names it uses
    for (const [name, path] of Object.entries(e.files || {})) {
      const f = await fetch(`examples/${path}`);
      if (!f.ok) throw new Error(`${path}: ${f.status} ${f.statusText}`);
      // a source it brings in (.include, .z80, use) stays text
      files.set(name, /\.(s|asm|inc|ghoul)$/i.test(name) ? await f.text() : new Uint8Array(await f.arrayBuffer()));
    }
    showFiles();
    if ([...$("target").options].some((o) => o.value === e.target)) $("target").value = e.target;
    $("language").value = e.language ?? "asm";
    editor.ta.value = text;
    editor.ta.scrollTop = 0;
    fillExamples();
    sourceReplaced();
  } catch (err) {
    toast(`could not load ${e.path}: ${err.message}`);
  }
}

function saveState() {
  try {
    localStorage.setItem("necro.target", $("target").value);
    localStorage.setItem("necro.src", editor.ta.value);
    localStorage.setItem("necro.language", $("language").value);
    localStorage.setItem("necro.other", JSON.stringify(otherSource));
    const enc = {};
    for (const [k, v] of files) {
      if (typeof v === "string") { enc[k] = { t: v }; continue; }
      let bin = "";
      for (let i = 0; i < v.length; i += 0x8000) bin += String.fromCharCode(...v.subarray(i, i + 0x8000));
      enc[k] = { b: btoa(bin) };
    }
    localStorage.setItem("necro.files", JSON.stringify(enc));
  } catch (e) { /* storage full: the files stay for this session */ }
}

function loadState() {
  try { otherSource = JSON.parse(localStorage.getItem("necro.other")); } catch (e) { /* ignore */ }
  try {
    const enc = JSON.parse(localStorage.getItem("necro.files") || "{}");
    for (const [k, v] of Object.entries(enc)) files.set(k, v.t !== undefined ? v.t : Uint8Array.from(atob(v.b), (c) => c.charCodeAt(0)));
  } catch (e) { /* ignore */ }
}

function showFiles() {
  const el = O("files");
  const add = document.createElement("button");
  add.textContent = "Add file…";
  add.title = "Add a file for the program to read: assembly (.include), Ghoul (use) or data (.incbin)";
  add.onclick = addFiles;
  el.replaceChildren(add);
  if (!files.size) return;
  for (const [name, data] of files) {
    const f = document.createElement("span");
    f.className = "file";
    f.title = `${data.length} bytes: ` + (/\.ghoul$/i.test(name) ? `use "${name}"` : `use .incbin "${name}" or .include "${name}"`);
    f.textContent = name;
    const dl = document.createElement("button"); dl.textContent = "↓"; dl.title = "download";
    dl.onclick = () => { const a = document.createElement("a"); a.href = URL.createObjectURL(new Blob([data])); a.download = name; a.click(); };
    const rm = document.createElement("button"); rm.textContent = "×"; rm.title = "remove";
    rm.onclick = () => { files.delete(name); showFiles(); saveState(); run(); };
    f.append(dl, rm);
    el.append(f);
  }
}

/** Adds files of the user's to the project: sources as text, anything else as bytes. */
function addFiles() {
  const input = document.createElement("input");
  input.type = "file";
  input.multiple = true;
  input.onchange = async () => {
    for (const f of input.files) {
      const text = /\.(ghoul|s|asm|inc|i|txt|json|csv)$/i.test(f.name);
      files.set(f.name, text ? await f.text() : new Uint8Array(await f.arrayBuffer()));
    }
    showFiles();
    saveState();
    run();
  };
  input.click();
}

function toast(msg) {
  const t = $("toast");
  t.textContent = msg; t.style.opacity = 1;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { t.style.opacity = 0; }, 1800);
}

// --------------------------------------------------------------------------- tools

/** What a tool gets to work with. */
function toolContext() {
  const ta = editor.ta;
  const target = $("target").value;
  // the tools write assembly, which a Ghoul program takes only inside `asm`: it isn't put there for you
  const refused = () => ghoulOn() && (toast("This tool writes assembly. Use Copy, and paste it in an asm block."), true);
  return {
    target, cpu: cpuOf(target), console: consoleOf(target), syntax: syntax(target),
    /** Inserts text at the cursor, on lines of its own. */
    insert(text) {
      if (refused()) return;
      const s = ta.selectionStart, e = ta.selectionEnd, v = ta.value;
      const before = v.slice(0, s), after = v.slice(e);
      const pre = before && !before.endsWith("\n") ? "\n" : "";
      const post = after && !after.startsWith("\n") ? "\n" : "";
      ta.value = before + pre + text + post + after;
      const at = (before + pre + text).length;
      ta.setSelectionRange(at, at);
      saveState(); run();
    },
    selection: () => ta.value.slice(ta.selectionStart, ta.selectionEnd),
    replaceSelection(text) { if (refused()) return; ta.setRangeText(text, ta.selectionStart, ta.selectionEnd, "end"); saveState(); run(); },
    /** The assembly: the editor's, or what the Ghoul program in it became. */
    source: () => fileText("main.s"),
    files,
    addFile(name, data) { files.set(name, data); showFiles(); saveState(); run(); },
    removeFile(name) { files.delete(name); showFiles(); saveState(); run(); },
    /** Assembles the current source; returns the result (ok, bytes, symbols, listing…). */
    assemble() { run(); return lastResult; },
    lastResult: () => lastResult,
    toast,
  };
}

function openTool(tool) {
  $("toolmenu").hidden = true;
  desktop.open("tool", { id: tool.id });
}

function showToolMenu() {
  const menu = $("toolmenu");
  if (!menu.hidden) { menu.hidden = true; return; }
  menu.replaceChildren();
  const list = toolsFor($("target").value);
  let group = null;
  for (const t of list) {
    const g = t.group || (t.targets === "*" ? "Any target" : "Tools");
    if (g !== group) { group = g; const d = document.createElement("div"); d.className = "group"; d.textContent = g; menu.append(d); }
    const b = document.createElement("button");
    b.textContent = t.name;
    const small = document.createElement("small");
    small.textContent = t.description || "";
    b.append(small);
    b.onclick = () => openTool(t);
    menu.append(b);
  }
  if (!list.length) menu.textContent = "No tools for this target yet.";
  placeMenu(menu, $("tools"));
}

/** Shows a menu under its button, however the menu bar wraps, and inside the page on the right. */
function placeMenu(menu, button) {
  menu.hidden = false;
  menu.style.top = button.offsetTop + button.offsetHeight + 2 + "px";
  const right = document.documentElement.clientWidth - menu.offsetWidth - 4;
  menu.style.left = Math.max(0, Math.min(button.offsetLeft, right)) + "px";
}

/** The Windows menu: the panels the current mode can open. */
function showWindowMenu() {
  const menu = $("winmenu");
  if (!menu.hidden) { menu.hidden = true; return; }
  menu.replaceChildren();
  for (const p of Object.values(PANELS)) {
    if (!p.modes.includes(desktop.mode) || p.kind === "tool" || (p.ghoul && !ghoulOn())) continue;
    const b = document.createElement("button");
    b.textContent = p.title;
    b.onclick = () => { menu.hidden = true; desktop.open(p.kind); };
    menu.append(b);
  }
  const sep = document.createElement("div");
  sep.className = "sep";
  const resetB = document.createElement("button");
  resetB.textContent = "Reset layout";
  resetB.title = "Put this mode's tabs back in the areas they start in";
  resetB.onclick = () => { menu.hidden = true; desktop.reset(); };
  menu.append(sep, resetB);
  placeMenu(menu, $("windows"));
}
$("windows").onclick = showWindowMenu;

// ------------------------------------------------------------------ hardware reference
// The Reference tab is web/panels/reference.js.

/** Opens the reference at the instruction or register under the editor's cursor. */
function referenceAtCursor() {
  const ta = editor.ta;
  const w = wordAt(ta.value, ta.selectionStart);
  if (w) desktop.open("reference", { word: w }, { reuse: true });
}

document.addEventListener("mousedown", (e) => {
  if (!$("toolmenu").hidden && !e.target.closest("#toolmenu, #tools")) $("toolmenu").hidden = true;
  if (!$("winmenu").hidden && !e.target.closest("#winmenu, #windows")) $("winmenu").hidden = true;
});

await init();
const failedTools = await loadTools();
for (const t of targets()) {
  const o = document.createElement("option");
  o.value = t.name;
  o.textContent = `${t.name} — ${t.description}`;
  $("target").append(o);
  if (t.ghoul) ghoulTargets.add(t.name);
}
loadState();
const savedTarget = localStorage.getItem("necro.target");
$("target").value = savedTarget && [...$("target").options].some((o) => o.value === savedTarget) ? savedTarget : "nes";
$("language").value = localStorage.getItem("necro.language") === "ghoul" ? "ghoul" : "asm";
const savedSrc = localStorage.getItem("necro.src") ?? starter();
// The editor and the output open first, with the source in the editor, because a restored tool
// panel reads it; then the saved layout is restored: it moves those two tabs into the areas it
// says (it reuses open tabs) and mounts the others, which need the tools and the target.
for (const kind of ["editor", "output"]) desktop.open(kind);
editor = desktop.api("editor");
editor.ta.value = savedSrc;
desktop.start("edit");
showLanguage();
$("language").onchange = changeLanguage;
$("target").onchange = () => { stopDebugging(); for (const id of desktop.find("tool")) desktop.close(id); editor.ta.value = starter(); fillExamples(); sourceReplaced(); debugReady(); };
$("example").onchange = (e) => { stopDebugging(); loadExample(e); };
loadExampleIndex();
editor.ta.addEventListener("input", paintSoon);
editor.ta.addEventListener("input", checkSoon);
editor.ta.addEventListener("input", () => { clearTimeout(saveState.timer); saveState.timer = setTimeout(saveState, 500); });
$("tools").onclick = showToolMenu;
$("reference").onclick = () => desktop.open("reference");
// Ctrl+click (Cmd+click) or F1 on a word of the source looks it up in the reference.
editor.ta.addEventListener("click", (e) => { if (e.ctrlKey || e.metaKey) referenceAtCursor(); });
editor.ta.addEventListener("keydown", (e) => { if (e.key === "F1") { e.preventDefault(); referenceAtCursor(); } });
$("tools").disabled = false;
showFiles();
if (failedTools.length) toast(`${failedTools.length} tool module(s) failed to load: see the console`);
$("run").onclick = run;
// the cycle-level debugger (web/debugger.js), for the targets it has a description of (MACHINES)
const debugReady = () => { $("debug").disabled = !MACHINES[$("target").value]; };
let starting = false; // while OpenBIOS is looked for: a second click doesn't start a second session
async function startDebugging() {
  if (starting) return;
  starting = true;
  try {
    run();
    if (!lastResult?.ok) return;
    const target = $("target").value, desc = MACHINES[target];
    if (!desc) return;
    stopDebugging();
    if (target === "psx" && bios === undefined) bios = await loadBios();
    if (desc.romFiles && roms[target] === undefined) roms[target] = await loadRoms(desc.romFiles);
    if (!lastResult?.ok || $("target").value !== target) return; // changed while OpenBIOS was looked for
    const useBios = target === "psx" && !!bios && localStorage.getItem("necro.openbios") === "1";
    const found = roms[target] ?? null;
    const useRoms = !!found && localStorage.getItem("necro.realroms." + target) === "1";
    let options = { bios, useBios, roms: found, useRoms };
    if (target === "sms") {
      smsDefaults = JSON.parse(Debugger.sms_defaults(lastResult.bytes));
      smsChosen = {};
      options = showSmsOptions();
    }
    if (target === "neogeo") options = { ...showNeogeoOptions(), roms: found, useRoms };
    session = createSession({
      Debugger, target, exe: lastResult.bytes, listing: lastResult.listing, desc,
      emit: (event, value) => bus.emit(event, value),
      frame: nextFrame,
      gamepads: () => (navigator.getGamepads ? [...navigator.getGamepads()].filter(Boolean) : []),
      options,
      source: ghoulOn() ? { file: GHOUL_MAIN, asm: lastResult.asm } : null,
    });
    $("dbgbioslabel").hidden = target !== "psx";
    $("dbgsmsopts").hidden = target !== "sms";
    $("dbgneoopts").hidden = target !== "neogeo";
    $("dbgbios").disabled = !bios;
    $("dbgbios").checked = useBios;
    $("dbgbioslabel").title = bios
      ? "Restart through OpenBIOS: the kernel boots, then the program is side-loaded at its shell"
      : "web/bios/openbios.bin is missing: build it with tools/bios/build-openbios.sh, then run tools/build-web.sh";
    $("dbgromslabel").hidden = !desc.romFiles;
    $("dbgroms").disabled = !found;
    $("dbgroms").checked = useRoms;
    const files = Object.values(desc.romFiles ?? {}).map((f) => "web/" + f).join(", ");
    $("dbgromslabel").title = found
      ? `Restart with the real ROMs found (${Object.keys(found).join(", ")}) instead of the stubs`
      : `No ROM found: put the machine's own ROMs at ${files} to boot it as the real machine (the stubs run without them)`;
    $("dbgbar").hidden = false;
    editor.setReadOnly(true);
    $("dbgline").hidden = !ghoulOn();
    desktop.setMode(MODE_OF[target]);
    showLanguage();
    session.restart();
  } finally {
    starting = false;
  }
}

// The session's frames: those of a window that can be seen, the page or a detached window, since a
// hidden window gets none (the page minimized while its debugger is stepped from a detached
// window); with none to be seen, a timer's. A frame that was asked for just before its window was
// hidden would never come, so a timer stands behind it.
function nextFrame(fn) {
  let done = false, timer = 0;
  const once = () => { if (done) return; done = true; clearTimeout(timer); fn(); };
  const shown = [window, ...desktop.popups()].find((w) => !w.closed && !w.document.hidden);
  if (shown) shown.requestAnimationFrame(once);
  timer = setTimeout(once, shown ? 250 : 16);
}

/** Closes the debugger: its tabs go with the debugging layout, and the editor is editable again. */
function stopDebugging() {
  if (!session) return;
  const s = session;
  session = null;
  desktop.setMode("edit");
  showLanguage();
  s.close();
  $("dbgbar").hidden = true;
  editor.setReadOnly(false);
  editor.setBars(diagnosticBars());
  bus.emit("closed");
}

// the editor follows the machine: the lines it is at and the breakpoints, tinted; paused, the
// line it is at is scrolled into view
function drawLines(s) {
  if (!session || !s) return;
  editor.setBars([...session.breakpoints.map(([line]) => [line, "dbg-bp"]), ...session.sourceLines(s)]);
}
bus.on("refresh", ({ s }) => {
  if (!session) return;
  const at = session.originNow(s); // the line of a Ghoul program, which may be in another file of it
  $("dbgpos").textContent = `${at ? `${at.file}:${at.line} · ` : ""}cycle ${s.cycle.toLocaleString()} · ${session.desc.position(s)}`;
  drawLines(s);
  if (!session.running) {
    const line = session.focusLine(s);
    if (line) editor.reveal(line);
  }
});
bus.on("breakpoints", () => drawLines(session?.state));
bus.on("running", (on) => { $("dbgrun").textContent = on ? "Stop" : "Run"; });
// a stop is about a panel, whose tab is selected; an error with none is shown in the Status tab
bus.on("stop", (stop) => {
  const kind = session?.desc.stopWindow(stop) ?? (stop.kind === "error" ? "stop" : null);
  if (kind) desktop.open(kind);
});

$("debug").onclick = () => startDebugging().catch((e) => toast(String(e)));
$("dbgbacki").onclick = () => session?.stepInstr(-1);
$("dbgbackc").onclick = () => session?.stepCycle(-1);
$("dbgfwdc").onclick = () => session?.stepCycle(1);
$("dbgfwdi").onclick = () => session?.stepInstr(1);
$("dbgline").onclick = () => session?.stepLine();
$("dbgrun").onclick = () => session?.toggleRun();
$("dbgcursor").onclick = () => session?.runToLine(editor.caretLine());
$("dbgclose").onclick = stopDebugging;
for (const [id, key] of [["dbgmodel", "model"], ["dbgvideo", "video"], ["dbgregion", "region"], ["dbgfm", "fm"]]) {
  $(id).onchange = (e) => {
    if (!session || session.target !== "sms") return;
    smsChosen[key] = e.target.type === "checkbox" ? e.target.checked : e.target.value;
    session.restart(showSmsOptions());
  };
}
$("dbgneoopts").addEventListener("change", (e) => {
  if (session?.target !== "neogeo") return;
  const { dip } = e.target.dataset;
  if (dip !== undefined) neogeoChosen.dips = ((neogeoChosen.dips ?? 0) & ~(1 << dip)) | (e.target.checked ? 1 << dip : 0);
  else neogeoChosen[e.target.id === "dbgneomodel" ? "model" : "region"] = e.target.value;
  localStorage.setItem("necro.neogeo", JSON.stringify(neogeoChosen));
  const { roms: found, useRoms } = session.options;
  session.restart({ ...showNeogeoOptions(), roms: found, useRoms });
});
$("dbgbios").onchange = () => {
  localStorage.setItem("necro.openbios", $("dbgbios").checked ? "1" : "0");
  session?.restart({ ...session.options, useBios: $("dbgbios").checked });
};
$("dbgroms").onchange = () => {
  if (!session) return;
  localStorage.setItem("necro.realroms." + session.target, $("dbgroms").checked ? "1" : "0");
  session.restart({ ...session.options, useRoms: $("dbgroms").checked });
};

// Keys while debugging: ←/→ step by instruction, Shift+←/→ by cycle, F10 by line of Ghoul, F5 runs or stops, F9 sets
// or clears a breakpoint on the caret's line. While it runs, the pad's keys (web/pad.js) press
// port 1's pad instead, and on a machine with a keyboard the keys typed into its Keyboard window
// or its picture (an element of the class `dbg-keys`, never the editor) go to its keyboard
// (desc.keyOf); not while the timeline is dragged (Shift selects there). The session remembers
// where each key went down, so it goes up there, wherever the focus is by then (session.keyDown,
// keyUp).
const typingTo = (e) => !!e.target.closest?.(".dbg-keys");
function onKey(e) {
  const S = session;
  if (!S) return;
  // the browser's own shortcuts, but not Ctrl on a running machine that uses it (the C64's fire
  // button is Ctrl; the Apple II types Ctrl+A-Z); a modifier on its own may be a machine's key
  const modifier = /^(Control|Alt|Meta)/.test(e.code);
  if ((e.altKey || e.metaKey) && !modifier) return;
  if (e.ctrlKey && !modifier && !S.takesCtrl(e, typingTo(e))) return;
  // (by selector, not instanceof: the key may come from a detached window, a document of its own)
  if (e.target !== editor.ta && e.target.closest?.("input, select, textarea, [contenteditable]")) return;
  if (S.dragging) return;
  if (e.key !== "F5" && S.keyDown(e, typingTo(e))) {
    e.preventDefault();
    return;
  }
  if (e.key === "F5") {
    e.preventDefault();
    S.toggleRun();
  } else if (e.key === "F10" && S.source) {
    e.preventDefault();
    S.stepLine();
  } else if (e.key === "F9") {
    e.preventDefault();
    S.toggleBreakpoint(editor.caretLine());
  } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
    e.preventDefault();
    const n = e.key === "ArrowLeft" ? -1 : 1;
    if (e.shiftKey) S.stepCycle(n); else S.stepInstr(n);
  }
}
function onKeyUp(e) {
  if (session?.keyUp(e)) e.preventDefault();
}
document.addEventListener("keydown", onKey);
document.addEventListener("keyup", onKeyUp);
window.addEventListener("blur", () => session?.releaseKeys());
$("download").onclick = download;
editor.ta.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter") { e.preventDefault(); run(); }
  if (e.key === "Tab") { e.preventDefault(); editor.ta.ownerDocument.execCommand("insertText", false, "\t"); }
});
$("run").disabled = false;
debugReady();
O("viewhex").onclick = () => setView("hex");
O("viewlist").onclick = () => setView("listing");
setView(view);
O("out").addEventListener("click", (e) => {
  const row = e.target.closest(".row");
  const c = row && lineCycles[+row.dataset.i];
  if (c?.source) jumpTo(c.source, 1);
});
for (const ev of ["select", "keyup", "mouseup"]) editor.ta.addEventListener(ev, showSelectionCycles);
run();
