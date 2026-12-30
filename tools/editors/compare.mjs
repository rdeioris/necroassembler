// Checks that the generated TextMate grammars (editors/vscode/syntaxes) colour source the way the
// playground does (web/tools/highlight.js): every line of the playground's examples and of the
// highlight tests is tokenized by both, with VS Code's own TextMate engine, and must agree.
//
//   npm ci --prefix editors/vscode && node tools/editors/compare.mjs
//
// Needs the WASM build (sh tools/build-web.sh).

import { readFileSync, } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { SCOPES, language, ghoulLanguage, tokenize, cpuFor } from "../../web/tools/highlight.js";
import { STARTERS } from "../../web/ghoul.js";
import { examples as exampleFiles } from "../web/examples.mjs";
import { necro } from "../web/harness.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const require = createRequire(join(root, "editors", "vscode", "package.json"));
const vsctm = require("vscode-textmate");
const oniguruma = require("vscode-oniguruma");
await oniguruma.loadWASM(readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm")).buffer);
const registry = new vsctm.Registry({
  onigLib: Promise.resolve({ createOnigScanner: (p) => new oniguruma.OnigScanner(p), createOnigString: (s) => new oniguruma.OnigString(s) }),
  loadGrammar: async (scope) => {
    const file = join(root, "editors", "vscode", "syntaxes", scope.replace("source.necro.", "") + ".tmLanguage.json");
    return vsctm.parseRawGrammar(readFileSync(file, "utf8"), file);
  },
});

/** The token type (a key of SCOPES) of a TextMate scope list. */
function typeOf(scopes) {
  for (const s of [...scopes].reverse()) {
    if (s.startsWith("comment")) return "comment";
    if (s.startsWith("string")) return "string";
    for (const [t, sc] of Object.entries(SCOPES)) if (sc && s === sc) return t;
  }
  return "text";
}

// the playground's examples and the lines of the highlight tests
const app = readFileSync(join(root, "web", "app.js"), "utf8");
const examples = new Function(`return ${/const EXAMPLES = (\{[\s\S]*?\n\});/.exec(app.replace(/\r\n/g, "\n"))[1]}`)();
const sources = Object.entries(examples);
const tests = readFileSync(join(root, "tools", "web", "tests", "highlight.test.mjs"), "utf8");
for (const m of tests.matchAll(/\["(\w+)", "(\w+)", "((?:[^"\\]|\\.)*)", "/g)) sources.push([m[1], JSON.parse(`"${m[3]}"`)]);

// Ghoul's: the starter programs and examples
const ghoul = Object.entries(STARTERS);
for (const e of exampleFiles().filter((x) => x.language === "ghoul")) ghoul.push([e.target, readFileSync(join(root, "examples", e.path), "utf8").replace(/\r\n/g, "\n")]);
for (const s of sources) s.push(false);
for (const [target, src] of ghoul) sources.push([target, src, true]);

let bad = 0, total = 0;
for (const [target, src, isGhoul] of sources) {
  const cpu = cpuFor(target);
  const asm = language(cpu, { mnemonics: necro.mnemonics(target), symbols: necro.symbols(target) });
  const lang = isGhoul ? ghoulLanguage(asm) : asm;
  const grammar = await registry.loadGrammar(`source.necro.${isGhoul ? "ghoul" : cpu}`);
  let stack = vsctm.INITIAL, state = {};
  for (const line of src.split("\n")) {
    total++;
    const js = [];
    const r = tokenize(line, lang, state);
    state = r.state;
    for (const t of r.tokens) for (const _ of t.text) js.push(t.type);
    const tm = new Array(line.length).fill("text");
    const res = grammar.tokenizeLine(line, stack);
    stack = res.ruleStack;
    for (const t of res.tokens) for (let i = t.startIndex; i < Math.min(t.endIndex, line.length); i++) tm[i] = typeOf(t.scopes);
    // blanks are never coloured, and punctuation may or may not be
    const norm = (a) => a.map((t, i) => (/\s/.test(line[i]) ? "_" : t === "text" ? "op" : t));
    const a = norm(js), b = norm(tm);
    const i = a.findIndex((x, k) => x !== b[k]);
    if (i >= 0) {
      bad++;
      console.error(`${target}: ${JSON.stringify(line)}\n  at column ${i + 1} (${JSON.stringify(line.slice(i, i + 12))}): playground ${a[i]}, grammar ${b[i]}`);
    }
  }
}
console.log(`${total - bad}/${total} lines coloured alike by the playground and the grammars`);
process.exit(bad ? 1 : 0);
