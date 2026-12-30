// Copies the example programs (examples/<platform>/*.s and examples/ghoul/<target>*.ghoul) into the playground, web/examples (not
// committed, like web/pkg), with an index the playground's Examples menu reads:
//
//   node tools/web/examples.mjs        writes web/examples/<platform>/*.s and web/examples/index.json
//
// An example's title and description are its first comment lines: the first is the title, the
// ones after it, up to an empty comment line or the first code, the description. Files it reads
// (`.incbin "x"`, `.tiles "x"`...) are copied along, and the playground loads them with it.

import { readdirSync, readFileSync, writeFileSync, mkdirSync, rmSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join, basename } from "node:path";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const src = join(root, "examples");
const out = join(root, "web", "examples");

/** The target an examples folder is assembled for (the Wii is the gamecube target). */
export const TARGET_OF = { wii: "gamecube" };

/** The order of the features in the menu; other examples follow, by name. */
export const FEATURES = ["video", "sprites", "scroll", "input", "audio", "interrupts", "dma"];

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

/** The target of an example: its folder's, or for a Ghoul one (examples/ghoul/nes.ghoul,
 *  examples/ghoul/nes_scroll.ghoul) what its name starts with. */
export function targetOf(platform, file) {
  if (/\.ghoul$/i.test(file)) return file.replace(/\.ghoul$/i, "").split(/[_-]/)[0];
  return TARGET_OF[platform] || platform;
}

/** The files a source reads, as written: `.incbin "x"`, `.tiles "x"`, `incbin "x"`, `use "x"`... */
export function filesRead(text) {
  const out = [];
  for (const m of text.matchAll(/^(?!\s*\/\/)[^;*#\n]*?\.?\b(?:incbin|include|tiles|binary|use)\s+"([^"]+)"/gim)) out.push(m[1]);
  return [...new Set(out)];
}

/** Every example: [{ platform, target, name, title, description, path, files }], in menu
 *  order; `files` maps each file the source reads, as written, to its copy under web/examples. */
export function examples() {
  const list = [];
  for (const platform of readdirSync(src).sort()) {
    const dir = join(src, platform);
    let files;
    try { files = readdirSync(dir).filter((f) => /\.(s|asm|ghoul)$/i.test(f)); } catch { continue; }
    for (const file of files) {
      const name = file.replace(/\.[^.]*$/, "");
      const text = readFileSync(join(dir, file), "utf8");
      const { title, description } = describe(text);
      const files = {};
      for (const f of filesRead(text)) {
        if (existsSync(join(dir, f))) files[f] = { from: join(dir, f), path: `${platform}/files/${basename(f)}` };
      }
      const language = /\.ghoul$/i.test(file) ? "ghoul" : "asm";
      list.push({ platform, target: targetOf(platform, file), language, name, title: title || name, description, path: `${platform}/${file}`, files });
    }
  }
  const rank = (e) => { const i = FEATURES.indexOf(e.name); return i < 0 ? FEATURES.length : i; };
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
