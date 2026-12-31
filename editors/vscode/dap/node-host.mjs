// The engine's Node side: the WASM module, assembling a launch's program from disk, and the
// BIOS. Kept apart from session.mjs so that the engine itself could run in a browser worker.

import { readFileSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import * as core from "../src/core.mjs";

const lib = join(dirname(fileURLToPath(import.meta.url)), "..", "lib");
export const necro = core.necro;

/** The real ROMs a launch configuration can give, by option (the Apple II's and the C64's):
 *  file paths, read into `Debugger.load`'s options of the same names. */
export const ROM_OPTIONS = ["rom", "charrom", "kernal", "basic", "chargen"];

/** The Neo Geo's real ROMs, read into `Debugger.load`'s `roms`: the system ROM, the board's sound
 *  program, its fix tiles and the shrink table. */
export const NEOGEO_ROMS = ["system", "sm1", "sfix", "lo"];

/** { program, target?, languageId?, bios?, rom?..., includePaths?, defines? } -> what
 *  Session.launch loads. */
export function prepare(args) {
  if (!args.program) throw new Error("launch: no program (the source file to assemble)");
  const program = resolve(args.program);
  const target = core.targetFor(program, args.languageId || "necro-mips", args.target || "");
  if (!target) throw new Error(`launch: no target for ${program} (name it game.${core.isGhoul(program) ? "nes.ghoul" : "psx.s"} or set "target")`);
  const read = core.reader({ includePaths: (args.includePaths || []).map((p) => resolve(dirname(program), p)) });
  const r = core.assemble(readFileSync(program, "utf8"), target, program, { read, defines: args.defines || {} });
  if (!r.ok) {
    const first = r.problems.find((p) => p.severity === "error") || r.problems[0];
    throw new Error(`launch: ${program} does not ${core.isGhoul(program) ? "compile" : "assemble"}: ${first.file || program}:${first.line}: ${first.message}`);
  }
  let bios;
  if (args.bios) {
    const rom = args.bios === "openbios" ? join(lib, "bios", "openbios.bin") : resolve(args.bios);
    if (!existsSync(rom)) throw new Error(`launch: no BIOS at ${rom}`);
    const sym = rom.replace(/\.[^.\\/]*$/, "") + ".sym";
    bios = { rom: new Uint8Array(readFileSync(rom)), symbols: existsSync(sym) ? readFileSync(sym, "utf8") : "" };
  }
  let roms;
  for (const key of [...ROM_OPTIONS, ...(target === "neogeo" ? NEOGEO_ROMS : [])].filter((k) => args[k])) {
    const file = resolve(args[key]);
    if (!existsSync(file)) throw new Error(`launch: no ${key} ROM at ${file}`);
    (roms ??= {})[key] = new Uint8Array(readFileSync(file));
  }
  if (roms && target === "neogeo") roms = { roms };
  // a Ghoul program's lines are the listing's origins, `asm` being the listing's `name`
  const generated = r.asm === undefined ? null : { name: r.asmName, asm: r.asm };
  return { target, exe: r.bytes, listing: r.listing, symbols: r.symbols, bios, roms, generated };
}
