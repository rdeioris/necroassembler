// Copies the example programs (examples/<platform>/*.s and examples/ghoul/*.ghoul) into the playground, web/examples (not
// committed, like web/pkg), with an index the playground's Examples menu reads:
//
//   node tools/web/examples.mjs        writes web/examples/<platform>/*.s and web/examples/index.json
//
// An example's title and description are its first comment lines: the first is the title, the
// ones after it, up to an empty comment line or the first code, the description. Files it reads
// (`.incbin "x"`, `.tiles "x"`, `.z80 "x"`...) are copied along, and the playground loads them with it.

import { readdirSync, readFileSync, writeFileSync, mkdirSync, rmSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join, posix } from "node:path";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const src = join(root, "examples");
const out = join(root, "web", "examples");

/** The target an examples folder is assembled for (the Wii is the gamecube target). */
export const TARGET_OF = { wii: "gamecube" };

/** The order of the features in the menu; other examples follow, by name. */
export const FEATURES = ["video", "sprites", "scroll", "input", "audio", "interrupts", "dma"];
const SAME_AS = { hello: "video", sprite: "sprites", raster: "interrupts" };

const COMMENT = /^\s*(?:;|\*|#|@|\/\/)\s?(.*)$/;

/** { title, description } from the first comment lines of a source. */
export function describe(text) {
  const lines = text.split(/\r?\n/);
  let i = 0;
  while (i < lines.length && !lines[i].trim()) i++;
  const head = [];
  for (; i < lines.length; i++) {
    const m = COMMENT.exec(lines[i]);
    if (!m) break;
    const t = m[1].trim();
    if (!t) {
      if (head.length) break;
      continue;
    }
    head.push(t);
  }
  return { title: head[0] || "", description: head.slice(1).join(" ") };
}

/** The target of an example: its folder's, or for a Ghoul one (examples/ghoul/bricks.nes.ghoul) the
 *  part of its name before `.ghoul`, as in VS Code. */
export function targetOf(platform, file) {
  if (/\.ghoul$/i.test(file)) return file.split(".").at(-2);
  return TARGET_OF[platform] || platform;
}

/** The files a source reads, as written: `.incbin "x"`, `.tiles "x"`, `incbin "x"`, `use "x"`... In Ghoul a `;` or a
 *  `*` begins no comment. */
export function filesRead(text, ghoul = false) {
  const out = [];
  const reads = ghoul
    ? /^(?:(?!\/\/).)*?\b(?:incbin|include|tiles|binary|use|z80|adpcm_a|adpcm_b)\s+"([^"]+)"/gim
    : /^(?!\s*\/\/)[^;*#\n]*?\.?\b(?:incbin|include|tiles|binary|use|z80|adpcm_a|adpcm_b)\s+"([^"]+)"/gim;
  for (const m of text.matchAll(reads)) out.push(m[1]);
  return [...new Set(out)];
}

/** Every example: [{ platform, target, name, title, description, path, files }], in menu
 *  order; `files` maps each file the source reads, by its path from the source, to its copy under web/examples. */
export function examples() {
  const list = [];
  for (const platform of readdirSync(src).sort()) {
    const dir = join(src, platform);
    let files;
    try { files = readdirSync(dir).filter((f) => /\.(s|asm|ghoul)$/i.test(f)); } catch { continue; }
    // a source another example brings in with .z80 is a part of it, not an example
    const parts = new Set(files.flatMap((f) => [...readFileSync(join(dir, f), "utf8").matchAll(/^[^;*#\n]*?\.z80\s+"([^"]+)"/gim)].map((m) => m[1])));
    for (const file of files.filter((f) => !parts.has(f))) {
      const name = file.replace(/\.[^.]*$/, "");
      const text = readFileSync(join(dir, file), "utf8");
      const { title, description } = describe(text);
      const files = {};
      const isGhoul = (f) => /\.ghoul$/i.test(f);
      const add = (source, name) => {
        for (const written of filesRead(source, isGhoul(name))) {
          const f = posix.join(posix.dirname(name), written); // from the folder of the file that reads it
          if (files[f] || !existsSync(join(dir, f))) continue;
          files[f] = { from: join(dir, f), path: `${platform}/files/${f.replace(/^(\.\.\/)+/, "")}` };
          if (/\.(s|asm|inc|ghoul)$/i.test(f)) add(readFileSync(join(dir, f), "utf8"), f); // what that source reads too
        }
      };
      add(text, file);
      const language = isGhoul(file) ? "ghoul" : "asm";
      list.push({ platform, target: targetOf(platform, file), language, name, title: title || name, description, path: `${platform}/${file}`, files });
    }
  }
  const rank = (e) => { const i = FEATURES.indexOf(SAME_AS[e.name] || e.name); return i < 0 ? FEATURES.length : i; };
  return list.sort((a, b) => a.platform.localeCompare(b.platform) || rank(a) - rank(b) || a.name.localeCompare(b.name));
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const list = examples();
  if (existsSync(out)) rmSync(out, { recursive: true });
  for (const e of list) {
    mkdirSync(join(out, e.platform), { recursive: true });
    writeFileSync(join(out, e.path), readFileSync(join(src, e.path)));
    for (const f of Object.values(e.files)) {
      mkdirSync(dirname(join(out, f.path)), { recursive: true });
      writeFileSync(join(out, f.path), readFileSync(f.from));
    }
  }
  mkdirSync(out, { recursive: true });
  const index = list.map((e) => ({ ...e, files: Object.fromEntries(Object.entries(e.files).map(([k, f]) => [k, f.path])) }));
  writeFileSync(join(out, "index.json"), JSON.stringify(index, null, 1));
  console.log(`wrote web/examples (${list.length} examples)`);
}
