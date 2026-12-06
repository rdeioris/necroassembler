// The playground listing's cycle counts: every instruction is matched to the documented form it
// is (web/reference/cycles.json, written by tools/docs/build.mjs), and runs of them add up.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test, check, assertEqual } from "../harness.mjs";
import { syntax } from "../../../web/tools/core.js";
import { mnemonicOf, matchForm, formCycles, parseCycles, sumCycles } from "../../../web/tools/cycles.js";

const table = JSON.parse(readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "web", "reference", "cycles.json"), "utf8"));

/** The cycles the listing shows for each line of `lines`, assembled for `target`. */
function cyclesFor(target, lines, cpu = table.targets[target][0]) {
  const src = "label:\n" + lines.map((l) => "    " + l).join("\n") + "\n";
  const r = check(target, src);
  const text = src.split("\n");
  return r.listing.map((e) => {
    const w = mnemonicOf(text[e.line - 1], syntax(target).comment);
    const m = matchForm(table.cpus[cpu], cpu, w.words, w.rests, r.bytes.slice(e.offset, e.offset + e.length));
    return m ? formCycles(m.form, m.word) : "?";
  });
}

const CASES = {
  "6502": [["LDA #1", "2"], ["LDA $12", "3"], ["LDA $1234,X", "4+p"], ["STA ($12),Y", "6"], ["JMP ($1234)", "5"], ["BNE label", "2+b"], ["ASL A", "2"], ["ASL $12", "5"]],
  "65816": [["LDA [$12]", "6+m+d"], ["REP #$30", "3"], ["JSL $123456", "8"]],
  z80: [["LD C,D", "4"], ["LD A,(HL)", "7"], ["LD (IY+3),B", "19"], ["LDIR", "21/16"], ["DJNZ label", "13/8"], ["JP C,label", "10"], ["LD ($1234),HL", "16"], ["ADD A,5", "7"]],
  lr35902: [["LD A,(HL+)", "8"], ["LDH ($FF44),A", "12"], ["JR NZ,label", "12/8"]],
  "68000": [["move.l d0,d1", "4+ea"], ["move.l (a0)+,(a1)+", "12+ea"], ["moveq #1,d0", "4"], ["lea 4(a0),a1", "8"], ["rts", "16"]],
  arm: [["add r0,r1,r2", "1S"], ["ldr r0,[r1]", "1S+1N+1I"], ["addeq r0,r0,#1", "1S"], ["mul r0,r1,r2", "1S+mI"]],
  mips: [["lw $t0,0($a0)", "1+m"], ["addiu $t0,$t0,1", "1"]],
  ppc: [["addi r3,r3,1", "1"], ["divw r3,r4,r5", "19"]],
  sh2: [["add #1,r0", "1"], ["bra label", "2"], ["mul.l r1,r2", "2-4"]],
  "8086": [["mov ax,bx", "2"], ["add ax,1", "4"], ["mul bx", "118-133"], ["loop label", "17/5"]],
  spc700: [["MOV A,#$12", "2"], ["MOV !$1234,A", "5"]],
};

test("cycles: instructions match their documented form on every CPU", () => {
  for (const [target, cases] of Object.entries(CASES)) {
    const got = cyclesFor(target, cases.map((c) => c[0]));
    cases.forEach(([line, want], i) => assertEqual(got[i], want, `${target}: ${line}`));
  }
  // Thumb code on the GBA, and a label in the first column without a colon
  assertEqual(cyclesFor("gba", ["push {r4,lr}"], "thumb")[0], "(n-1)S+2N", "thumb push");
  assertEqual(mnemonicOf("start move.l d0,d1 ; copy", ";").words.join(" "), "start move.l");
  assertEqual(mnemonicOf("    1:  mov.l @r1+,r0 ! next", "!").words.join(" "), "mov.l");
});

test("cycles: counts add up per unit, with ranges and variable terms kept", () => {
  assertEqual(sumCycles(["2", "3", "4+p"]), "9 + p");
  assertEqual(sumCycles(["16/4", "2"]), "6-18");
  assertEqual(sumCycles(["1S", "1S+1N+1I", "2S+1N"]), "4S+2N+1I");
  assertEqual(sumCycles(["8+EA [1]", "1 (6/9/13)"]), "9 + EA");
  assertEqual(parseCycles("128-154").hi, 154);
});
