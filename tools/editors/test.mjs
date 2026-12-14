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

process.exit((await runTests()) ? 1 : 0);
