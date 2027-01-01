// Tests the VS Code extension's use of the assembler (editors/vscode/src/core.mjs) under node:
// every playground example builds through it, includes are found next to the including file and
// in the include directories, and lines get their addresses, bytes and cycles.
//
//   node tools/editors/build.mjs && node tools/editors/test.mjs

import { mkdtempSync, writeFileSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test, assert, assertEqual, runTests } from "../web/harness.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const core = await import("file://" + join(root, "editors", "vscode", "src", "core.mjs").replace(/\\/g, "/"));

// the playground's starter program for each target (web/app.js)
const app = readFileSync(join(root, "web", "app.js"), "utf8");
const examples = new Function(`return ${/const EXAMPLES = (\{[\s\S]*?\n\});/.exec(app.replace(/\r\n/g, "\n"))[1]}`)();

test("vscode: every playground example builds, with the file's own name in its problems", () => {
  for (const [target, src] of Object.entries(examples)) {
    const r = core.assemble(src, target, `/work/game.${target}.s`);
    assert(r.ok, `${target}: ${JSON.stringify(r.problems)}`);
    assert(r.bytes.length > 0, `${target}: no bytes`);
  }
  const bad = core.assemble("    LDA\n", "nes", "/work/game.nes.s");
  assertEqual(bad.ok, false);
  assertEqual(bad.problems[0].file, "/work/game.nes.s");
  assertEqual(bad.problems[0].line, 1);
});

test("vscode: the target comes from the setting, the file name or the language", () => {
  assertEqual(core.targetFor("/w/game.nes.s", "necro-6502"), "nes");
  assertEqual(core.targetFor("/w/demo.amiga.s", "necro-68000"), "amiga");
  assertEqual(core.targetFor("/w/main.s", "necro-68000"), "genesis");
  assertEqual(core.targetFor("/w/main.s", "necro-spc700"), "spc700");
  assertEqual(core.targetFor("/w/game.nes.s", "necro-6502", "6502"), "6502");
  assertEqual(core.outputFor(join("w", "game.nes.s"), "nes"), join("w", "game.nes"));
  assertEqual(core.outputFor(join("w", "demo.amiga.s"), "amiga"), join("w", "demo.exe"));
  assertEqual(core.outputFor(join("w", "boot.asm"), "8086"), join("w", "boot.bin"));
});

test("vscode: includes are read next to the including file, then in the include directories", () => {
  const dir = mkdtempSync(join(tmpdir(), "necro-"));
  try {
    mkdirSync(join(dir, "src", "lib"), { recursive: true });
    mkdirSync(join(dir, "inc"));
    writeFileSync(join(dir, "src", "lib", "util.s"), '    .include "deep.s"\n    NOP\n');
    writeFileSync(join(dir, "src", "lib", "deep.s"), "    INX\n");
    writeFileSync(join(dir, "inc", "consts.s"), "VALUE = $42\n");
    writeFileSync(join(dir, "src", "data.bin"), Uint8Array.from([1, 2, 3]));
    const main = join(dir, "src", "main.s");
    const src = '    .include "lib/util.s"\n    .include "consts.s"\n    LDA #VALUE\n    .incbin "data.bin"\n';
    // unsaved changes of an open file win over the disk
    const open = (p) => (p === join(dir, "src", "lib", "deep.s") ? "    INY\n" : null);
    const r = core.assemble(src, "6502", main, { read: core.reader({ includePaths: [join(dir, "inc")], open }) });
    assert(r.ok, JSON.stringify(r.problems));
    assertEqual(Array.from(r.bytes), [0xC8, 0xEA, 0xA9, 0x42, 1, 2, 3]);
    const missing = core.assemble('    .include "nowhere.s"\n', "6502", main, { read: core.reader() });
    assertEqual(missing.ok, false);
    assert(/nowhere\.s/.test(missing.problems[0].message), missing.problems[0].message);
    const defined = core.assemble("    LDA #SPEED\n", "6502", main, { defines: { SPEED: 7 } });
    assertEqual(Array.from(defined.bytes), [0xA9, 7]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("vscode: lines get their address, bytes and cycles, and selections add up", () => {
  const src = examples["6502"];
  const r = core.assemble(src, "6502", "/w/a.6502.s");
  const info = core.lineInfo(r, "6502", "/w/a.6502.s", () => src);
  const lines = src.split("\n");
  const ldx = lines.findIndex((l) => /LDX #0/.test(l)) + 1;
  assertEqual(info.get(ldx).address, 0x8000);
  assertEqual(Array.from(info.get(ldx).bytes), [0xA2, 0x00]);
  assertEqual(info.get(ldx).cycles, "2");
  assertEqual(core.cyclesOf(info, ldx, ldx + 2), "6 + p cycles");
  // Thumb code after .thumb on the GBA
  const gba = examples.arm;
  const ri = core.lineInfo(core.assemble(gba, "arm", "/w/a.s"), "arm", "/w/a.s", () => gba);
  const bx = gba.split("\n").lastIndexOf("    bx      lr") + 1;
  assertEqual(ri.get(bx).bytes.length, 2);
});

const GHOUL = join(root, "tools", "editors", "fixtures", "calls.nes.ghoul");
const ghoulSource = readFileSync(GHOUL, "utf8").replace(/\r\n/g, "\n");
const lineOf = (marker) => ghoulSource.split("\n").findIndex((l) => l.endsWith("@" + marker)) + 1;

test("vscode: a Ghoul program builds with the files it uses, its assembly beside it", () => {
  const r = core.assemble(ghoulSource, "nes", GHOUL);
  assert(r.ok, JSON.stringify(r.problems));
  assertEqual(r.asmName, GHOUL + ".s");
  assert(r.asm.includes("LDA"), "the assembly");
  assertEqual(core.assemblyLanguage("nes"), "necro-6502");
  assertEqual(core.assemblyLanguage("amiga"), "necro-68000");
});

test("vscode: a Ghoul program's target comes from its name or the setting, never from the language", () => {
  assertEqual(core.targetFor("/w/game.nes.ghoul", core.GHOUL), "nes");
  assertEqual(core.targetFor("/w/game.ghoul", core.GHOUL), null);
  assertEqual(core.targetFor("/w/game.ghoul", core.GHOUL, "amiga"), "amiga");
  assertEqual(core.outputFor(join("w", "game.nes.ghoul"), "nes"), join("w", "game.nes"));
});

test("vscode: Ghoul's errors are at their lines, those of an asm block and of a used file included", () => {
  const problem = (src, options) => {
    const r = core.assemble(src, "nes", join("w", "game.nes.ghoul"), options);
    assertEqual(r.ok, false);
    const { severity, file, line, column, message } = r.problems[0];
    return { severity, file, line, column, message };
  };
  const main = join("w", "game.nes.ghoul");
  assertEqual(problem("fn main() {\n    let x: u8 = nothing\n    while true {}\n}\n"),
    { severity: "error", file: main, line: 2, column: 17, message: "unknown name 'nothing'" });
  const asm = problem("fn main() {\n    asm {\n        LDA #$1234\n    }\n    while true {}\n}\n");
  assertEqual([asm.file, asm.line], [main, 3]);
  const lib = join("w", "lib.ghoul");
  const used = problem('use "lib.ghoul"\nfn main() { while true {} }\n', { read: core.reader({ open: (p) => (p === lib ? "fn f() {\n    bad()\n}\n" : null) }) });
  assertEqual([used.file, used.line, used.message], [lib, 2, "unknown name 'bad'"]);
  const sms = core.assemble("fn main() { while true {} }\n", "sms", main);
  assertEqual(sms.ok, false);
  assert(sms.problems[0].message.includes("sms"), sms.problems[0].message);
  const psx = core.assemble("fn main() {\n    asm {\n        li $s0,1\n    }\n    while true {}\n}\n", "psx", main);
  assertEqual([psx.ok, psx.problems[0].line], [false, 3]);
  const snes = core.assemble("let map: [u8; 4] in far\nfn main() {\n    let p: *u8 = &map[0]\n    while true {}\n}\n", "snes", main);
  assertEqual([snes.ok, snes.problems[0].line], [false, 3]);
});

test("vscode: necro.defines are a Ghoul program's constants", () => {
  const src = "let x: u8\nfn main() {\n    x = SPEED\n    while true {}\n}\n";
  assertEqual(core.assemble(src, "nes", "/w/a.nes.ghoul").ok, false);
  assert(core.assemble(src, "nes", "/w/a.nes.ghoul", { defines: { SPEED: 7 } }).ok);
});

test("vscode: a Ghoul line has the address of its first instruction, all its bytes and its cycles", () => {
  const r = core.assemble(ghoulSource, "nes", GHOUL);
  const info = core.lineInfo(r, "nes", GHOUL, () => ghoulSource);
  const one = info.get(lineOf("one"));
  assertEqual(Array.from(one.bytes).slice(0, 2), [0xA9, 0x01], "LDA #1");
  assertEqual(one.bytes.length, 5);
  assertEqual(one.cycles, "6", "LDA #1 and STA total");
  assertEqual(info.has(1), false);
  const lib = join(dirname(GHOUL), "calls_lib.ghoul");
  assert(core.lineInfo(r, "nes", lib, () => "").size > 0, "a used file's lines too");
});

test("vscode: hover help tells a Ghoul program's registers and asm from its own words", () => {
  const src = "fn main() {\n    *PPUCTRL = 0x80\n    let and = 1 as u8\n    asm { AND #1 }\n    asm {\n        STA PPUMASK\n    }\n}\n";
  const type = (line, word) => core.ghoulTokenAt(src, "nes", line, src.split("\n")[line].indexOf(word));
  assertEqual(type(1, "PPUCTRL"), "hardware");
  assertEqual(type(2, "and"), "ident");
  assertEqual(type(3, "AND"), "mnemonic");
  assertEqual(type(5, "STA"), "mnemonic");
  assertEqual(type(5, "PPUMASK"), "hardware");
});

process.exit((await runTests()) ? 1 : 0);
