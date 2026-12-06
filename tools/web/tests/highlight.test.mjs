// Syntax colouring (web/tools/highlight.js): the playground's editor and the editor grammars
// generated from the same rules must tell mnemonics, directives, registers, hardware names,
// numbers, strings, labels and comments apart in every CPU's dialect.
import { test, assertEqual, necro } from "../harness.mjs";
import { CPUS, language, tokenize, highlight } from "../../../web/tools/highlight.js";

/** The language for a target, with the assembler's mnemonics and the console's hardware names. */
const langFor = (target, cpu) => language(cpu, { mnemonics: necro.mnemonics(target), symbols: necro.symbols(target) });

/** A line's tokens as "type:text" words, without the blanks. */
const tokens = (lang, line, state) => tokenize(line, lang, state).tokens.filter((t) => t.type !== "text").map((t) => `${t.type}:${t.text}`).join(" ");

test("highlight: every CPU's dialect is coloured like the assembler reads it", () => {
  const cases = [
    ["nes", "6502", "reset:  LDA #$10   ; comment", "label:reset op:: mnemonic:LDA op:# number:$10 comment:; comment"],
    ["nes", "6502", "        STA PPUCTRL,x", "mnemonic:STA hardware:PPUCTRL op:, register:x"],
    ["nes", "6502", "@loop:  .byte %1010, @17, \"hi\"", "label:@loop op:: directive:.byte number:%1010 op:, number:@17 op:, string:\"hi\""],
    ["snes", "65816", "        lda [$12],y", "mnemonic:lda op:[ number:$12 op:] op:, register:y"],
    ["sms", "z80", "        ex af,af'", "mnemonic:ex register:af op:, register:af'"],
    ["sms", "z80", "        ld a,'x'", "mnemonic:ld register:a op:, string:'x'"],
    ["sms", "z80", "        ld hl,0FFh", "mnemonic:ld register:hl op:, number:0FFh"],
    ["sms", "z80", "count   equ 3", "label:count directive:equ number:3"],
    ["gameboy", "lr35902", "        ldh [LCDC],a", "mnemonic:ldh op:[ hardware:LCDC op:] op:, register:a"],
    ["amiga", "68000", "start   move.l  d0,COLOR00(a6)  copy it", "label:start mnemonic:move.l register:d0 op:, hardware:COLOR00 op:( register:a6 op:) comment:copy it"],
    ["amiga", "68000", "        move.w  (a0)+,d1 next", "mnemonic:move.w op:( register:a0 op:) op:+ op:, register:d1 comment:next"],
    ["amiga", "68000", "        rts     done", "mnemonic:rts comment:done"],
    ["amiga", "68000", "* a comment line", "comment:* a comment line"],
    ["amiga", "68000", "        dc.w    1, 2", "directive:dc.w number:1 op:, number:2"],
    ["amiga", "68000", "        mymacro d0", "macro:mymacro register:d0"],
    ["gba", "arm", "1:      addeq r0, r1, #0x10 @ note", "label:1 op:: mnemonic:addeq register:r0 op:, register:r1 op:, op:# number:0x10 comment:@ note"],
    ["gba", "arm", "        bne 1b", "mnemonic:bne label:1b"],
    ["gba", "arm", "        str r0,[r1, #REG_DISPCNT]", "mnemonic:str register:r0 op:, op:[ register:r1 op:, op:# hardware:REG_DISPCNT op:]"],
    ["psx", "mips", "        lw $t0, 4($a0)   # load", "mnemonic:lw register:$t0 op:, number:4 op:( register:$a0 op:) comment:# load"],
    ["psx", "mips", "        nop; nop", "mnemonic:nop op:; mnemonic:nop"],
    ["gamecube", "ppc", "        addi. r3,r3,1", "mnemonic:addi. register:r3 op:, register:r3 op:, number:1"],
    ["saturn", "sh2", "        mov.l @r1+,r0 ! next", "mnemonic:mov.l op:@ register:r1 op:+ op:, register:r0 comment:! next"],
    ["saturn", "sh2", "        cmp/eq #1,r0", "mnemonic:cmp/eq op:# number:1 op:, register:r0"],
    ["saturn", "sh2", "# a comment line", "comment:# a comment line"],
    ["dos", "8086", "msg db 'hello', 0", "label:msg directive:db string:'hello' op:, number:0"],
    ["dos", "8086", "        mov word [bx], 0x10 ; store", "mnemonic:mov keyword:word op:[ register:bx op:] op:, number:0x10 comment:; store"],
    ["dos", "8086", "%define WIDTH 320", "directive:%define ident:WIDTH number:320"],
  ];
  for (const [target, cpu, line, want] of cases) assertEqual(tokens(langFor(target, cpu), line), want, `${target}: ${line}`);
});

test("highlight: block comments carry over lines, and the HTML is the source", () => {
  const lang = langFor("gba", "arm");
  const a = tokenize("  mov r0, r1 /* start", lang);
  assertEqual(a.state.block, true);
  assertEqual(tokens(lang, "  still */ bx lr", a.state), "comment:  still */ mnemonic:bx register:lr");
  const src = "x:  .byte 1 < 2 & 3 ; <b>\n";
  const html = highlight(src, langFor("nes", "6502"));
  assertEqual(html.replace(/<[^>]+>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&"), src);
});

test("highlight: every target has a dialect, and every mnemonic is coloured as one", () => {
  for (const t of necro.targets()) {
    const cpu = Object.keys(CPUS).find((c) => CPUS[c].targets.includes(t.name));
    if (!cpu) throw new Error(`target ${t.name} has no syntax colouring`);
    const lang = langFor(t.name, cpu);
    for (const m of new Set(necro.mnemonics(t.name))) {
      const got = tokens(lang, "        " + m);
      if (got !== `mnemonic:${m}` && !lang.bare.has(m.toLowerCase())) throw new Error(`${t.name}: ${m} is ${got}`);
    }
  }
});
