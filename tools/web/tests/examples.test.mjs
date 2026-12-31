// The example programs in examples/ must assemble in the playground (the WebAssembly build, with
// only the files they read), each with a title for the Examples menu, and every platform must have one for
// every core feature.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test, assert, necro } from "../harness.mjs";
import { examples, describe, filesRead, FEATURES } from "../examples.mjs";
import { buildGhoul } from "../../../web/ghoul.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const list = examples();

test("examples: every example assembles on its own in the playground", () => {
  const failed = [];
  for (const e of list) {
    const src = readFileSync(join(root, "examples", e.path), "utf8");
    const files = Object.fromEntries(Object.entries(e.files).map(([k, f]) => [k, readFileSync(f.from)]));
    const r = e.language === "ghoul" ? buildGhoul(necro, src, e.target, files) : necro.assemble(src, e.target, files);
    if (!r.ok) failed.push(`${e.path}: ${r.diagnostics.slice(0, 3).map((d) => `${d.line}: ${d.message}`).join("; ")}`);
  }
  assert(!failed.length, failed.join("\n"));
});

test("examples: every example has a title, and every platform every core feature", () => {
  const untitled = list.filter((e) => e.title === e.name && !/^[A-Z]/.test(e.title)).map((e) => e.path);
  assert(!untitled.length, `no title comment: ${untitled.join(", ")}`);
  const platforms = ["nes", "snes", "sms", "gameboy", "genesis", "amiga", "gba", "psx", "gamecube", "saturn", "dos"];
  const missing = [];
  for (const p of platforms) for (const f of FEATURES) if (!list.some((e) => e.platform === p && e.name === f)) missing.push(`${p}/${f}.s`);
  for (const t of necro.targets().filter((t) => t.ghoul)) {
    if (!list.some((e) => e.language === "ghoul" && e.target === t.name)) missing.push(`ghoul/*.${t.name}.ghoul`);
  }
  assert(!missing.length, `missing: ${missing.join(", ")}`);
});

test("examples: the title and description come from the first comment lines", () => {
  const d = describe("; Sprites: a ghost walking.\n; Four frames,\n; and OAM DMA.\n;\n;   necro -t nes x.s\n    LDA #1\n");
  assert(d.title === "Sprites: a ghost walking.", d.title);
  assert(d.description === "Four frames, and OAM DMA.", d.description);
  assert(describe("* Copper demo\n*\n* more\n").title === "Copper demo");
  assert(describe("# GX: a triangle\n").title === "GX: a triangle");
  // z80_sound.s is a part of z80.s: copied with it, not listed
  const z80 = list.find((e) => e.path === "genesis/z80.s");
  assert(Object.keys(z80.files).join() === "z80_sound.s", JSON.stringify(z80.files));
  assert(!list.some((e) => e.name === "z80_sound"));
  const read = filesRead('.tiles "../a.bmp"\n  incbin "b.bin" ; x\n; .incbin "no.bin"\n');
  assert(JSON.stringify(read) === '["../a.bmp","b.bin"]', JSON.stringify(read));
});
