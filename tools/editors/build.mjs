// Generates the editor support in editors/vscode from the playground's syntax rules
// (web/tools/highlight.js) and the assembler's own mnemonic and hardware register lists:
//
//   node tools/editors/build.mjs           writes the TextMate grammars, the language
//                                          configurations and package.json's contributions, and
//                                          copies the hardware reference for the hover help
//   node tools/editors/build.mjs --check   fails if the committed files are out of date
//
// Needs the WASM build (sh tools/build-web.sh) and, for the hover help, web/reference/index.json
// (node tools/docs/build.mjs).
//
// One language per CPU, named necro-<cpu>: the grammar knows the CPU's mnemonics, registers and
// directives, and the hardware register names of every console that uses it.

import { readFileSync, writeFileSync, mkdirSync, existsSync, copyFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { CPUS, GHOUL, SCOPES, bareDirectives } from "../../web/tools/highlight.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const ext = join(root, "editors", "vscode");
const pkg = join(root, "web", "pkg");
const wasm = await import("file://" + join(pkg, "necro_wasm.js").replace(/\\/g, "/"));
await wasm.default({ module_or_path: readFileSync(join(pkg, "necro_wasm_bg.wasm")) });
const check = process.argv.includes("--check");

const CONDITIONS = "EQ|NE|CS|HS|CC|LO|MI|PL|VS|VC|HI|LS|GE|LT|GT|LE|AL";
/** Motorola statements without operands (anything after them is a comment), as in highlight.js. */
const NO_OPERANDS_MN = ["NOP", "RTS", "RTE", "RTR", "RESET", "TRAPV", "ILLEGAL"];
const NO_OPERANDS_DIR = ["EVEN", "ENDM", "ENDC", "ENDR", "ENDIF", "ELSE", "RSRESET", "END", "ENDMACRO", "ENDREPEAT", "LIST", "NOLIST", "PAGE", "CODE", "DATA", "BSS"];

const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&");
/** An alternation of words, longest first so that a longer name wins. */
const alt = (words) => [...new Set(words)].sort((a, b) => b.length - a.length || (a < b ? -1 : 1)).map(escapeRe).join("|");

/** A capture group of `role` (a key of SCOPES) around `re`, which must not capture itself. */
const g = (role, re) => ({ role, re });
/** A TextMate match rule from strings and capture groups, numbering the groups. */
function rule(...parts) {
  let match = "", n = 0;
  const captures = {};
  for (const p of parts) {
    if (typeof p === "string") { match += p; continue; }
    n++;
    captures[n] = { name: SCOPES[p.role] };
    match += `(${p.re})`;
  }
  return { match, captures };
}

/** The TextMate grammar of a CPU. */
function grammar(cpu) {
  const s = CPUS[cpu];
  const mnemonics = s.targets.flatMap((t) => wasm.mnemonics(t)).map((m) => m.replace(/\.$/, ""));
  const symbols = s.targets.flatMap((t) => wasm.symbols(t).map((x) => x[0]));

  const word = `(?:[A-Za-z_?${s.atWord ? "@" : ""}]|\\.(?=[A-Za-z_]))[\\w.@?$]*`;
  const end = "(?![\\w.@?$'/])";
  // a mnemonic, with what candidates() in refsearch.js strips: an ARM condition and S, a size
  const suffix = cpu === "arm" ? `(?:(?:${CONDITIONS})?S?|S?(?:${CONDITIONS})?)(?:\\.[A-Za-z]+)?` : cpu === "ppc" ? "(?:\\.[A-Za-z]*)?[+-]?" : "(?:\\.[A-Za-z0-9]+)?";
  const mn = `(?i:(?:${alt(mnemonics)})${suffix})`;
  const dir = `(?:\\.[A-Za-z_][\\w.]*|(?i:${alt(bareDirectives(cpu))})${s.nasm ? "|%[A-Za-z_]\\w*" : ""})`;
  // directives first: a CPU may also list DB or ORG among its mnemonics
  const heads = () => ["(?:", g("directive", dir), end, "|", g("mnemonic", mn), end, "|", g("macro", word), ")"];

  const patterns = [];
  // comments
  patterns.push({ name: "comment.block.necro", begin: "/\\*", end: "\\*/" });
  patterns.push({ name: SCOPES.comment, match: "//.*$" });
  if (s.motorola) patterns.push({ name: SCOPES.comment, match: "^\\s*\\*.*$" });
  if (s.hashLineComment) patterns.push({ name: SCOPES.comment, match: "^\\s*#.*$" });
  patterns.push({ name: SCOPES.comment, match: s.gnuSeparator ? "^\\s*;.*$" : ";.*$" });
  if (s.comment !== ";") patterns.push({ name: SCOPES.comment, match: `${escapeRe(s.comment)}.*$` });

  // `name equ 3`, `name = 3`
  patterns.push(rule("^\\s*", g("label", word), "(?![\\w.@?$])\\s*(?:", g("op", "="), "|", g("directive", "(?i:\\.?equ|\\.?set|equr|reg|macro|rs\\.[bwl])"), end, ")"));
  if (s.motorola) {
    // a label in column 1, with or without a colon, then the statement; after a statement
    // without operands, and after the operands, the rest of the line is a comment
    const label = () => ["(?:", g("label", word), g("op", ":*"), ")?"];
    patterns.push(rule("^", ...label(), "\\s+", g("mnemonic", `(?i:${alt(NO_OPERANDS_MN)})`), end, "(?:\\s+", g("comment", "\\S.*"), ")?$"));
    patterns.push(rule("^", ...label(), "\\s+", g("directive", `(?i:\\.?(?:${alt(NO_OPERANDS_DIR)}))`), end, "(?:\\s+", g("comment", "\\S.*"), ")?$"));
    patterns.push(rule("^", g("label", word), g("op", ":*"), "(?:\\s+", ...heads(), ")?\\s*"));
    patterns.push(rule("^\\s+", ...heads(), "\\s*"));
    patterns.push(rule("(?<=[\\w)'\"])\\s+(?=[A-Za-z0-9_.'\"$@\\\\%?!*]|[^,;\\s]\\S)", g("comment", ".*$")));
  } else {
    if (s.nasm) patterns.push(rule("^(?!(?:", mn, "|", dir, ")", end, ")", g("label", word), "(?=\\s|$)(?:\\s+", ...heads(), ")?\\s*"));
    patterns.push(rule("^\\s*", g("label", `${word}|\\d+`), g("op", ":+"), "\\s*(?:", ...heads(), ")?\\s*"));
    patterns.push(rule("^\\s*", ...heads(), "\\s*"));
    if (s.gnuSeparator) patterns.push(rule(g("op", ";"), "\\s*", ...heads(), "\\s*"));
  }

  // operands
  const before = s.atWord ? "(?<![\\w.$@?])" : "(?<![\\w.$?])", after = "(?![\\w.$@?'])";
  patterns.push(rule(before, g("register", `(?i:${s.registers})`), after));
  if (s.keywords) patterns.push(rule(before, g("keyword", `(?i:${s.keywords})`), after));
  if (symbols.length) patterns.push(rule(before, g("hardware", `(?i:${alt(symbols)})`), after));
  if (s.numericLabels) patterns.push(rule("\\b", g("label", "\\d+[bf]"), "\\b"));
  if (s.motorola) patterns.push(rule(g("macro", "\\\\[0-9@]")));
  patterns.push({ name: "string.quoted.double.necro", match: '"(?:[^"\\\\]|\\\\.)*"?' });
  patterns.push({ name: "string.quoted.single.necro", match: "'(?:[^'\\\\]|\\\\.)*'?" });
  const numbers = ["0[xX][0-9a-fA-F]+\\b", "0[bB][01]+\\b"];
  if (s.dollarHex) numbers.push("\\$[0-9a-fA-F]+\\b");
  if (s.percentBin) numbers.push("%[01]+\\b");
  if (s.atOctal) numbers.push("@[0-7]+\\b");
  if (s.suffixes) numbers.push("[0-9][0-9a-fA-F]*[hH]\\b", "[01]+[bB]\\b", "[0-7]+[oOqQ]\\b", "[0-9]+[dD]\\b");
  numbers.push("[0-9]+\\b");
  patterns.push(rule("(?<![\\w$])", g("number", numbers.join("|"))));
  patterns.push(rule(before, g("ident", word)));
  patterns.push({ name: SCOPES.op, match: "[-+*/%&|^~<>=!#,:()\\[\\]{}@]" });

  return {
    $schema: "https://raw.githubusercontent.com/martinring/tmlanguage/master/tmlanguage.json",
    name: `necroassembler ${s.title}`,
    scopeName: `source.necro.${cpu}`,
    comment: "Generated by tools/editors/build.mjs from web/tools/highlight.js and the assembler's mnemonic and register lists: do not edit.",
    patterns,
  };
}

/**
 * Ghoul's grammar, as tokenizeGhoul of highlight.js. A grammar can't know a file's target, so it knows
 * the registers of every machine Ghoul compiles for, and its `asm` blocks take the mnemonics, directives
 * and registers of both CPUs. In them labels have their colon, and the block ends at its closing brace.
 */
function ghoulGrammar() {
  const targets = wasm.targets().filter((t) => t.ghoul).map((t) => t.name);
  const cpus = Object.keys(CPUS).filter((c) => CPUS[c].targets.some((t) => targets.includes(t)));
  const symbols = targets.flatMap((t) => wasm.symbols(t).map((x) => x[0]));
  const mnemonics = targets.flatMap((t) => wasm.mnemonics(t)).map((m) => m.replace(/\.$/, ""));
  const word = "(?:[A-Za-z_?]|\\.(?=[A-Za-z_]))[\\w.@?$]*", end = "(?![\\w.@?$'/])", start = "(?:^|(?<=\\{))\\s*";
  const mn = `(?i:(?:${alt(mnemonics)})(?:\\.[A-Za-z0-9]+)?)`;
  const dir = `(?:\\.[A-Za-z_][\\w.]*|(?i:${alt(cpus.flatMap((c) => bareDirectives(c)))}))`;
  const label = ["(?:", g("label", word), g("op", ":+"), "\\s*)?"];
  const bare = (role, words) => rule(start, ...label, g(role, `(?i:${words})`), end, "(?:\\s+", g("comment", "(?![}])\\S.*"), ")?$");
  const before = "(?<![\\w.$@?])", after = "(?![\\w.$@?'])";
  const comments = [{ name: "comment.block.necro", begin: "/\\*", end: "\\*/" }, { name: SCOPES.comment, match: "//.*$" }];
  const strings = [{ name: "string.quoted.double.necro", match: '"(?:[^"\\\\]|\\\\.)*"?' }, { name: "string.quoted.single.necro", match: "'(?:[^'\\\\]|\\\\.)*'?" }];
  const asm = [
    ...comments,
    { name: SCOPES.comment, match: ";.*$" },
    { begin: "\\{", end: "\\}", beginCaptures: { 0: { name: SCOPES.op } }, endCaptures: { 0: { name: SCOPES.op } }, patterns: [{ include: "#asm" }] },
    rule(start, g("label", word), "(?![\\w.@?$])\\s*(?:", g("op", "="), "|", g("directive", "(?i:\\.?equ|\\.?set|equr|reg|macro|rs\\.[bwl])"), end, ")"),
    // the R3000's registers that have only a number are like a 6502 address: they are known by what moves them
    rule(start, g("mnemonic", "(?i:m[tf]c[02]|c[tf]c2)"), "\\s+", g("register", "\\$\\w+"), "\\s*", g("op", ","), "\\s*", g("register", "\\$\\w+")),
    bare("mnemonic", alt(NO_OPERANDS_MN)),
    bare("directive", `\\.?(?:${alt(NO_OPERANDS_DIR)})`),
    rule(start, g("label", word), g("op", ":+"), "\\s*(?:(?:", g("directive", dir), end, "|", g("mnemonic", mn), end, "|", g("macro", word), "))?\\s*"),
    rule(start, "(?:", g("directive", dir), end, "|", g("mnemonic", mn), end, "|", g("macro", word), ")\\s*"),
    rule("(?<=[\\w)'\"])\\s+(?!\\})(?=[A-Za-z0-9_.'\"$@\\\\%?!*]|[^,;\\s]\\S)", g("comment", ".*$")),
    rule(before, g("register", `(?i:${cpus.map((c) => CPUS[c].registers.replace("|f[0-9]{1,2}|[0-9]{1,2})", ")")).join("|")})`), after),
    rule(before, g("hardware", `(?i:${alt(symbols)})`), after),
    ...strings,
    rule("(?<![\\w$])", g("number", "0[xX][0-9a-fA-F]+\\b|0[bB][01]+\\b|\\$[0-9a-fA-F]+\\b|%[01]+\\b|[0-9]+\\b")),
    rule(before, g("ident", word)),
    { name: SCOPES.op, match: "[-+*/%&|^~<>=!#,:()\\[\\]@]" },
  ];
  return {
    $schema: "https://raw.githubusercontent.com/martinring/tmlanguage/master/tmlanguage.json",
    name: "Ghoul",
    scopeName: "source.necro.ghoul",
    comment: "Generated by tools/editors/build.mjs from web/tools/highlight.js and the assembler's mnemonic and register lists: do not edit.",
    patterns: [
      ...comments,
      ...strings,
      { begin: "\\b(asm)\\b\\s*(\\{)", end: "\\}", beginCaptures: { 1: { name: SCOPES.directive }, 2: { name: SCOPES.op } }, endCaptures: { 0: { name: SCOPES.op } }, patterns: [{ include: "#asm" }] },
      rule("\\b", g("directive", GHOUL.keywords.join("|")), "\\b(?:(?<=\\b(?:fn|interrupt|struct))\\s+", g("label", "[A-Za-z_]\\w*"), "|(?<=\\bin)\\s+", g("directive", "far"), "\\b(?!\\s*[.{\\[]))?"),
      rule(g("op", "\\*"), g("directive", "far"), "(?=\\s+(?!as\\b)[\\w*\\[])"),
      rule("\\b", g("keyword", GHOUL.types.join("|")), "\\b"),
      rule(g("hardware", `\\$\\w+|\\b(?:${alt(symbols)})\\b`)),
      rule("\\b", g("macro", "[A-Za-z_]\\w*"), "(?=\\s*\\()"),
      rule("\\b", g("ident", "[A-Za-z_]\\w*")),
      rule("\\b", g("number", "\\d\\w*")),
      { name: SCOPES.op, match: "[-+*/%&|^~<>=!,:;.()\\[\\]{}@]" },
    ],
    repository: { asm: { patterns: asm } },
  };
}

/** The language configuration of a CPU: comments, brackets, what a word is. */
function configuration(cpu) {
  const s = CPUS[cpu];
  const pairs = [["(", ")"], ["[", "]"], ["{", "}"]];
  return {
    comments: { lineComment: s.comment, blockComment: ["/*", "*/"] },
    brackets: pairs,
    autoClosingPairs: [...pairs, ["\"", "\""], ["'", "'"]].map(([open, close]) => ({ open, close, notIn: ["string", "comment"] })),
    surroundingPairs: [...pairs, ["\"", "\""], ["'", "'"]],
    wordPattern: s.nasm ? "%?[A-Za-z_.?$][\\w.@?$]*|-?\\d[\\w]*" : "[A-Za-z_.@?$][\\w.@?$/]*|-?[%$]?\\w+",
  };
}

const json = (v) => JSON.stringify(v, null, 2) + "\n";
const stale = [];
function write(path, text) {
  const full = join(ext, path);
  if (check) {
    if (!existsSync(full) || readFileSync(full, "utf8").replace(/\r\n/g, "\n") !== text) stale.push(path);
    return;
  }
  mkdirSync(dirname(full), { recursive: true });
  writeFileSync(full, text);
}

const languages = [], grammars = [];
for (const cpu of Object.keys(CPUS)) {
  const s = CPUS[cpu];
  const id = `necro-${cpu}`;
  write(`syntaxes/${cpu}.tmLanguage.json`, json(grammar(cpu)));
  write(`language-configuration/${cpu}.json`, json(configuration(cpu)));
  languages.push({
    id,
    aliases: [`${s.title} (necroassembler)`, id],
    filenamePatterns: s.targets.flatMap((t) => [`*.${t}.s`, `*.${t}.asm`, `*.${t}.inc`]),
    configuration: `./language-configuration/${cpu}.json`,
  });
  grammars.push({ language: id, scopeName: `source.necro.${cpu}`, path: `./syntaxes/${cpu}.tmLanguage.json` });
}
// Ghoul: not named after a target, as assembly is, but by its extension
write("syntaxes/ghoul.tmLanguage.json", json(ghoulGrammar()));
{
  const pairs = [["(", ")"], ["[", "]"], ["{", "}"]];
  write("language-configuration/ghoul.json", json({
    comments: { lineComment: "//", blockComment: ["/*", "*/"] },
    brackets: pairs,
    autoClosingPairs: [...pairs, ["\"", "\""], ["'", "'"]].map(([open, close]) => ({ open, close, notIn: ["string", "comment"] })),
    surroundingPairs: [...pairs, ["\"", "\""], ["'", "'"]],
    wordPattern: "\\$?\\w+",
  }));
}
languages.push({ id: "necro-ghoul", aliases: ["Ghoul", "necro-ghoul"], extensions: [".ghoul"], configuration: "./language-configuration/ghoul.json" });
grammars.push({ language: "necro-ghoul", scopeName: "source.necro.ghoul", path: "./syntaxes/ghoul.tmLanguage.json" });
const manifest = JSON.parse(readFileSync(join(ext, "package.json"), "utf8"));
manifest.contributes.languages = languages;
manifest.contributes.grammars = grammars;
manifest.activationEvents = [...languages.map((l) => `onLanguage:${l.id}`), "onDebugResolve:necro", "onDebugDynamicConfigurations:necro"];
// gutter breakpoints in every necro language (launching says which targets the debugger knows)
manifest.contributes.breakpoints = languages.map((l) => ({ language: l.id }));
// the debugger is chosen for F5 in those same languages
manifest.contributes.debuggers[0].languages = languages.map((l) => l.id);
write("package.json", json(manifest));

if (check) {
  if (stale.length) {
    console.error(`editors/vscode is out of date (run node tools/editors/build.mjs): ${stale.join(", ")}`);
    process.exit(1);
  }
  console.log("editors/vscode is up to date");
} else {
  // lib/: what the extension shares with the playground, ES modules as they are (its own
  // package.json says so): the WASM assembler, the reference lookup and the cycle counts, the
  // hardware reference and the languages' targets
  const lib = join(ext, "lib");
  mkdirSync(join(lib, "reference"), { recursive: true });
  writeFileSync(join(lib, "package.json"), json({ type: "module" }));
  for (const f of ["necro_wasm.js", "necro_wasm_bg.wasm"]) copyFileSync(join(pkg, f), join(lib, f));
  for (const f of ["refsearch.js", "cycles.js", "highlight.js"]) copyFileSync(join(root, "web", "tools", f), join(lib, f));
  copyFileSync(join(root, "web", "origins.js"), join(lib, "origins.js"));
  // lib/views/: the Machine panel's webview scripts, the playground's views and the panel's own
  // (machine.html stays in panel/: debug.js fills it in, with lib/views/ as its <base href>)
  mkdirSync(join(lib, "views"), { recursive: true });
  const views = ["gpu-view.js", "spu-view.js", "md-view.js", "sms-view.js", "audio.js", "pad.js", "timeline-view.js",
    "nes-view.js", "a26-view.js", "apple2-view.js", "c64-view.js", "font8x8.js", "sound-controls.js",
    "neogeo-view.js", "m68k-view.js"];
  for (const f of views) copyFileSync(join(root, "web", f), join(lib, "views", f));
  mkdirSync(join(lib, "views", "panels"), { recursive: true });
  const panels = ["psx-gpu.js", "psx-spu.js", "md-vdp.js", "z80.js", "md-sound.js", "sms-vdp.js", "sms-sound.js",
    "nes-ppu.js", "nes-apu.js", "a26-tia.js", "a26-audio.js", "apple2-video.js", "apple2-speaker.js", "keyboard.js",
    "c64-vic.js", "c64-sid.js", "c64-cia.js", "neogeo-lspc.js", "neogeo-sound.js", "neogeo-system.js"];
  for (const f of panels) copyFileSync(join(root, "web", "panels", f), join(lib, "views", "panels", f));
  // protocol.mjs (.mjs for the Node tests) is served as protocol.js: a webview's loader may not
  // give .mjs a JavaScript MIME type, which module scripts require
  copyFileSync(join(ext, "panel", "machine.js"), join(lib, "views", "machine.js"));
  copyFileSync(join(ext, "panel", "protocol.mjs"), join(lib, "views", "protocol.js"));
  for (const f of readdirSync(join(root, "docs", "reference")).filter((f) => f.endsWith(".md"))) copyFileSync(join(root, "docs", "reference", f), join(lib, "reference", f));
  writeFileSync(join(lib, "languages.json"), json(Object.fromEntries(Object.keys(CPUS).map((cpu) => [`necro-${cpu}`, { targets: CPUS[cpu].targets, comment: CPUS[cpu].comment }]))));
  for (const f of ["index.json", "cycles.json"]) {
    const from = join(root, "web", "reference", f);
    if (!existsSync(from)) throw new Error(`web/reference/${f} is missing: run node tools/docs/build.mjs first`);
    copyFileSync(from, join(lib, f));
  }
  // OpenBIOS for the debugger's "bios": "openbios" (tools/build-web.sh copies it into web/bios)
  const bios = join(root, "web", "bios");
  if (existsSync(join(bios, "openbios.bin"))) {
    mkdirSync(join(lib, "bios"), { recursive: true });
    for (const f of ["openbios.bin", "openbios.sym", "LICENSE"]) if (existsSync(join(bios, f))) copyFileSync(join(bios, f), join(lib, "bios", f));
  }
  console.log(`wrote editors/vscode: ${languages.length} languages`);
}
