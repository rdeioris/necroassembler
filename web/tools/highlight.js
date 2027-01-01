// Syntax colouring for every CPU necroassembler supports, in one place: the playground colours its
// editor and listing with tokenize()/highlight(), and tools/editors/build.mjs turns the same rules
// into TextMate grammars for VS Code and other editors. Nothing here touches the DOM, so it can be
// tested under node.
//
// The mnemonics and hardware register names come from the assembler itself (the WASM module's
// mnemonics(target) and symbols(target)); the rest (comments, numbers, CPU registers, directives
// written without a dot) is the dialect table below, which follows crates/necroassembler's lexer.

import { candidates } from "./refsearch.js";

/** How each CPU's source is written. `targets` are the necro targets that use it. */
export const CPUS = {
  "6502": { title: "6502", targets: ["6502", "nes", "atari2600", "apple2", "c64"], comment: ";", dollarHex: true, percentBin: true, atOctal: true, atWord: true, registers: "a|x|y" },
  "65816": { title: "65816", targets: ["65816", "snes"], comment: ";", dollarHex: true, percentBin: true, atOctal: true, atWord: true, registers: "a|x|y|s" },
  spc700: { title: "SPC700", targets: ["spc700"], comment: ";", dollarHex: true, percentBin: true, atOctal: true, atWord: true, registers: "a|x|y|ya|sp|psw|c" },
  z80: { title: "Z80", targets: ["z80", "sms"], comment: ";", dollarHex: true, percentBin: true, suffixes: true, quoteSuffix: true, registers: "af'|af|bc|de|hl|sp|ixh|ixl|iyh|iyl|ix|iy|a|b|c|d|e|h|l|i|r" },
  lr35902: { title: "Game Boy (LR35902)", targets: ["lr35902", "gameboy"], comment: ";", dollarHex: true, percentBin: true, suffixes: true, registers: "af|bc|de|hl|sp|a|b|c|d|e|h|l" },
  "68000": { title: "68000", targets: ["68000", "genesis", "neogeo", "amiga"], comment: ";", dollarHex: true, percentBin: true, motorola: true, registers: "(?:d[0-7]|a[0-7]|sp)(?:\\.[wl])?|pc|sr|ccr|usp" },
  arm: { title: "ARM / Thumb", targets: ["arm", "thumb", "gba"], comment: "@", dollarHex: true, percentBin: true, numericLabels: true, registers: "r1[0-5]|r[0-9]|sp|lr|pc|ip|fp|sb|sl|cpsr(?:_[a-z]+)?|spsr(?:_[a-z]+)?" },
  mips: { title: "MIPS", targets: ["mips", "psx"], comment: "#", dollarHex: true, percentBin: true, gnuSeparator: true, numericLabels: true, registers: "\\$(?:zero|at|v[01]|a[0-3]|t[0-9]|s[0-8]|k[01]|gp|sp|fp|ra|f[0-9]{1,2}|[0-9]{1,2})" },
  ppc: { title: "PowerPC", targets: ["ppc", "gamecube"], comment: "#", dollarHex: true, percentBin: true, gnuSeparator: true, numericLabels: true, registers: "r3[01]|r[12]?[0-9]|f3[01]|f[12]?[0-9]|cr[0-7]|gqr[0-7]|lr|ctr|xer|msr|rtoc" },
  sh2: { title: "SuperH SH-2", targets: ["sh2", "saturn"], comment: "!", hashLineComment: true, dollarHex: true, percentBin: true, gnuSeparator: true, numericLabels: true, registers: "r1[0-5]|r[0-9]|sp|pc|pr|sr|gbr|vbr|mach|macl" },
  "8086": { title: "8086", targets: ["8086", "dos"], comment: ";", suffixes: true, nasm: true, registers: "[abcd]x|[abcd][hl]|si|di|bp|sp|[cdes]s|ip", keywords: "byte|word|dword|qword|ptr|short|near|far" },
};

/** The CPU (a key of CPUS) a target is written for. */
export function cpuFor(target) {
  return Object.keys(CPUS).find((c) => CPUS[c].targets.includes(target)) || null;
}

/** Directives that may be written without a dot, in the place of a mnemonic. */
const BARE = "equ set org include incbin incdir macro endm endmacro rept endr repeat endrepeat if ifdef ifndef else elif elseif endif end align even db dw dd dq ds defb defw defs defm";
const BARE_MOTOROLA = "cnop section xdef xref public opt idnt ttl list nolist page spc rsreset rsset ifeq ifne ifgt ifge iflt ifle ifd ifnd endc fail machine mc68000 output assert inccsv incjson fillvalue code data bss dc.b dc.w dc.l ds.b ds.w ds.l dcb.b dcb.w dcb.l rs.b rs.w rs.l equr reg";
const BARE_NASM = "dt resb resw resd resq times bits section segment cpu";
/** Motorola statements without operands: anything after them is a comment. */
const NO_OPERANDS = new Set(["NOP", "RTS", "RTE", "RTR", "RESET", "TRAPV", "ILLEGAL", "EVEN", "ENDM", "ENDC", "ENDR", "ENDIF", "ELSE", "RSRESET", "END", "ENDMACRO", "ENDREPEAT", "LIST", "NOLIST", "PAGE", "CODE", "DATA", "BSS"]);
/** The second word that makes the first one a name being defined: `name equ 3`. */
const DEFINES = /^\s*(?:=|(?:\.?equ|\.?set|equr|reg|macro|rs\.[bwl])(?![\w.]))/i;

/** The directives a CPU's sources may write without a dot. */
export function bareDirectives(cpu) {
  const s = CPUS[cpu];
  const words = [BARE, s.motorola ? BARE_MOTOROLA : "", s.nasm ? BARE_NASM : ""].join(" ").split(/\s+/).filter(Boolean);
  // SET is an instruction on the Z80 and the Game Boy (`name set 3` still defines a name)
  return cpu === "z80" || cpu === "lr35902" ? words.filter((w) => w !== "set") : words;
}

/** Ghoul's own words (crates/ghoul/src/lexer.rs), and its built-in types. */
export const GHOUL = {
  keywords: "as asm break cartridge const continue else false fn for if in interrupt let offsetof return sizeof struct true use while".split(" "),
  types: "u8 i8 u16 i16 u32 i32 bool addr".split(" "),
};

/** The token types, with the TextMate scope each one becomes in the editor grammars. */
export const SCOPES = {
  comment: "comment.line.necro",
  label: "entity.name.function.label.necro",
  mnemonic: "keyword.other.mnemonic.necro",
  directive: "keyword.control.directive.necro",
  macro: "entity.name.function.macro.necro",
  register: "variable.language.register.necro",
  hardware: "support.constant.hardware.necro",
  keyword: "storage.type.necro",
  number: "constant.numeric.necro",
  string: "string.quoted.necro",
  op: "keyword.operator.necro",
  ident: "variable.other.necro",
  text: "",
};

/**
 * What the tokenizer needs to know about one CPU: its dialect, and the assembler's mnemonics and
 * hardware register names (for a console, symbols(target); for a bare CPU, none).
 */
export function language(cpu, { mnemonics = [], symbols = [] } = {}) {
  const spec = CPUS[cpu];
  if (!spec) throw new Error(`no syntax for CPU '${cpu}'`);
  return {
    cpu,
    spec,
    mnemonics: new Set(mnemonics.map((m) => m.toUpperCase().replace(/\.$/, ""))),
    symbols: new Set(symbols.map((s) => (Array.isArray(s) ? s[0] : s))),
    bare: new Set(bareDirectives(cpu)),
    registers: new RegExp(`^(?:${spec.registers})$`, "i"),
    keywords: spec.keywords ? new RegExp(`^(?:${spec.keywords})$`, "i") : null,
  };
}

/** What the tokenizer needs to know about Ghoul for a target: the language of its CPU (`language`'s),
 * which colours the `asm` blocks and gives the hardware's names. */
export function ghoulLanguage(asm) {
  return { ghoul: true, asm, keywords: new Set(GHOUL.keywords), types: new Set(GHOUL.types) };
}

const isMnemonic = (lang, w) => candidates(w.replace(/[.+-]$/, "")).some((c) => lang.mnemonics.has(c));

/** A number at the start of `s` in this dialect, or "". */
function numberAt(s, spec) {
  const res = [/^0x[0-9a-f]+\b/i, /^0b[01]+\b/i];
  if (spec.dollarHex) res.push(/^\$[0-9a-f]+\b/i);
  if (spec.percentBin) res.push(/^%[01]+\b/);
  if (spec.atOctal) res.push(/^@[0-7]+\b/);
  if (spec.suffixes) res.push(/^[0-9][0-9a-f]*h\b/i, /^[01]+b\b/i, /^[0-7]+[oq]\b/i, /^[0-9]+d\b/i);
  res.push(/^[0-9]+\b/);
  for (const re of res) {
    const m = re.exec(s);
    if (m) return m[0];
  }
  return "";
}

/** Does the operand field end here, the rest of the line being a comment (Motorola syntax)? */
function motorolaCommentAt(line, i) {
  const c = line[i], next = line[i + 1] || "";
  const startsValue = /[A-Za-z0-9_.'"$@\\%?!*]/.test(c);
  const glued = !/[,;\s]/.test(c) && next !== "" && !/\s/.test(next);
  return startsValue || glued;
}

/**
 * Splits one line of source into tokens: [{type, text}] that together are the line. `state` carries
 * a block comment from line to line: pass the previous call's `state` back in.
 */
export function tokenize(line, lang, state = {}) {
  if (lang.ghoul) return tokenizeGhoul(line, lang, state);
  const s = lang.spec;
  const out = [];
  const push = (type, text) => {
    if (!text) return;
    const last = out[out.length - 1];
    if (last && last.type === type && (type === "text" || type === "comment")) last.text += text;
    else out.push({ type, text });
  };
  let i = 0;
  let block = !!state.block;
  let field = 0; // 0: label and mnemonic place, 1: operands
  let head = ""; // the statement's mnemonic or directive
  let operands = false; // has the operand field started
  let lastValue = false; // does the last token end a value (Motorola comments)
  const n = line.length;
  while (i < n) {
    if (block) {
      const e = line.indexOf("*/", i);
      if (e < 0) { push("comment", line.slice(i)); i = n; break; }
      push("comment", line.slice(i, e + 2));
      i = e + 2;
      block = false;
      continue;
    }
    const c = line[i];
    const rest = line.slice(i);
    const atStart = !line.slice(0, i).trim();
    if (/\s/.test(c)) {
      const ws = /^\s+/.exec(rest)[0];
      push("text", ws);
      i += ws.length;
      if (s.motorola && i < n && field === 1) {
        const base = head.replace(/^\./, "").split(".")[0].toUpperCase();
        if ((!operands && NO_OPERANDS.has(base)) || (operands && lastValue && motorolaCommentAt(line, i))) {
          push("comment", line.slice(i));
          i = n;
        }
      }
      continue;
    }
    // comments
    if (c === "/" && line[i + 1] === "*") { push("comment", "/*"); i += 2; block = true; continue; }
    if ((c === "/" && line[i + 1] === "/") || (c === ";" && (!s.gnuSeparator || atStart)) || c === s.comment
      || (c === "#" && s.hashLineComment && atStart) || (c === "*" && s.motorola && atStart)) {
      push("comment", rest);
      break;
    }
    if (c === ";") { push("op", c); i++; field = 0; head = ""; operands = false; lastValue = false; continue; }
    // strings
    if (c === '"' || c === "'") {
      let j = i + 1;
      while (j < n && line[j] !== c) j += line[j] === "\\" ? 2 : 1;
      push("string", line.slice(i, Math.min(j + 1, n)));
      i = Math.min(j + 1, n);
      if (field === 1) operands = true;
      lastValue = true;
      continue;
    }
    // numeric labels (GNU `1:`) and references to them (`1b`, `1f`)
    let m;
    if (field === 0 && (m = /^\d+:/.exec(rest))) { push("label", m[0].slice(0, -1)); push("op", ":"); i += m[0].length; continue; }
    if (s.numericLabels && (m = /^\d+[bf]\b/.exec(rest))) { push("label", m[0]); i += m[0].length; operands = true; lastValue = true; continue; }
    // MIPS registers: `$a0` is a register, not a hex number
    if (field === 1 && /\$/.test(s.registers) && (m = /^\$\w+/.exec(rest))) {
      push(lang.registers.test(m[0]) ? "register" : "ident", m[0]);
      i += m[0].length; operands = true; lastValue = true;
      continue;
    }
    const num = numberAt(rest, s);
    if (num) { push("number", num); i += num.length; if (field === 1) operands = true; lastValue = true; continue; }
    // words
    let word = wordAt(rest, s);
    // SuperH's CMP/EQ and BT/S
    if (word && field === 0 && (m = /^\/\w+/.exec(rest.slice(word.length))) && isMnemonic(lang, word + m[0])) word += m[0];
    // PowerPC's branch hints: bdnz+, beq-
    if (word && field === 0 && lang.cpu === "ppc" && /^[+-](?![^\s])/.test(rest.slice(word.length)) && isMnemonic(lang, word)) word += rest[word.length];
    if (word) {
      i += word.length;
      lastValue = true;
      if (field === 0) {
        const after = line.slice(i);
        if (after.startsWith(":")) {
          push("label", word);
          const colons = /^:+/.exec(after)[0];
          push("op", colons);
          i += colons.length;
          continue;
        }
        const col0 = atStart && line.indexOf(word) === 0;
        const directive = (word.startsWith(".") && word.length > 1 && !(s.motorola && col0)) || (s.nasm && word.startsWith("%")) || lang.bare.has(word.toLowerCase());
        const mnemonic = !directive && isMnemonic(lang, word);
        if ((col0 && s.motorola) || DEFINES.test(after) || (col0 && s.nasm && !directive && !mnemonic)) {
          push("label", word);
          continue;
        }
        push(directive ? "directive" : mnemonic ? "mnemonic" : "macro", word);
        field = 1;
        head = word;
        continue;
      }
      operands = true;
      if (lang.registers.test(word)) push("register", word);
      else if (lang.keywords && lang.keywords.test(word)) push("keyword", word);
      else if (lang.symbols.has(word) || lang.symbols.has(word.toUpperCase())) push("hardware", word);
      else push("ident", word);
      continue;
    }
    // anything else is punctuation or an operator
    push("op", c);
    i++;
    if (field === 1) operands = true;
    lastValue = c === ")" || (c === "+" && line[i - 2] === ")");
  }
  return { tokens: out, state: { block } };
}

/** Where the `asm` block that `line` is in at `i`, `depth` braces deep, ends on this line: the index of
 * its closing brace (or the line's end) and the depth there. As crates/ghoul/src/lexer.rs finds it. */
function asmEnd(line, i, depth, block) {
  for (; i < line.length; i++) {
    if (block) {
      const e = line.indexOf("*/", i);
      if (e < 0) return [line.length, depth];
      i = e + 1;
      block = false;
      continue;
    }
    const c = line[i];
    if (c === ";" || (c === "/" && line[i + 1] === "/")) break;
    if (c === "/" && line[i + 1] === "*") { block = true; i++; continue; }
    if (c === '"' || c === "'") {
      const m = (c === '"' ? /^"(?:\\.|[^"\\])*"/ : /^'(?:\\.|[^'\\])*'/).exec(line.slice(i));
      if (m) i += m[0].length - 1;
    } else if (c === "{") depth++;
    else if (c === "}" && --depth === 0) return [i, 0];
  }
  return [line.length, depth];
}

/** tokenize() for Ghoul. `state` also says whether an `asm` is waiting for its brace (`asm: 0`), or how
 * many braces deep its block is, with the assembler's own state in `inner`. An address ($C000) is
 * coloured as the hardware's names are, so that it doesn't look like data. */
function tokenizeGhoul(line, lang, state) {
  const out = [];
  const push = (type, text) => {
    const last = out[out.length - 1];
    if (last && last.type === type && (type === "text" || type === "comment")) last.text += text;
    else if (text) out.push({ type, text });
  };
  let i = 0, { block = false, asm = null, inner = {} } = state;
  while (i < line.length) {
    if (asm) {
      const [end, depth] = asmEnd(line, i, asm, !!inner.block);
      // not at the start of the line: a space first, so that Motorola syntax sees no label there
      const pad = i > 0 ? " " : "";
      const r = tokenize(pad + line.slice(i, end), lang.asm, inner);
      if (pad && r.tokens.length) r.tokens[0] = { ...r.tokens[0], text: r.tokens[0].text.slice(1) };
      for (const t of r.tokens) push(t.type, t.text);
      [i, asm, inner] = [end, depth, r.state];
      if (depth === 0) { push("op", "}"); i++; asm = null; inner = {}; }
      continue;
    }
    if (block) {
      const e = line.indexOf("*/", i);
      push("comment", line.slice(i, e < 0 ? line.length : e + 2));
      if (e < 0) break;
      i = e + 2;
      block = false;
      continue;
    }
    const rest = line.slice(i);
    let m;
    if ((m = /^\s+/.exec(rest))) push("text", m[0]);
    else if ((m = /^\/\/.*/.exec(rest))) push("comment", m[0]);
    else if ((m = /^\/\*/.exec(rest))) { push("comment", m[0]); block = true; }
    else if ((m = /^(?:"(?:\\.|[^"\\])*"?|'(?:\\.|[^'\\])*'?)/.exec(rest))) push("string", m[0]);
    else if ((m = /^\$\w+/.exec(rest))) push("hardware", m[0]);
    else if ((m = /^\d\w*/.exec(rest))) push("number", m[0]);
    else if ((m = /^[A-Za-z_]\w*/.exec(rest))) {
      const word = m[0], before = /(\w+)\s+$/.exec(line.slice(0, i))?.[1];
      if (word === "asm") asm = 0;
      // `far` is a word of the language only in a type or a place, and a name elsewhere
      const far = word === "far" && (before === "in" ? /^far\b(?!\s*[.{[])/ : line[i - 1] === "*" ? /^far\s+(?!as\b)[\w*[]/ : /^$/).test(rest);
      if (lang.keywords.has(word) || far) push("directive", word);
      else if (lang.types.has(word)) push("keyword", word);
      else if (["fn", "interrupt", "struct"].includes(before)) push("label", word);
      else if (lang.asm?.symbols.has(word)) push("hardware", word);
      else push(/^\s*\(/.test(rest.slice(word.length)) ? "macro" : "ident", word);
    } else {
      m = [rest[0]];
      push("op", m[0]);
      if (asm === 0) { asm = m[0] === "{" ? 1 : null; }
    }
    i += m[0].length;
  }
  return { tokens: out, state: { block, asm, inner } };
}

/** The identifier, register or macro parameter at the start of `s`, or "". */
function wordAt(s, spec) {
  let m;
  if (spec.motorola && (m = /^\\[0-9@]/.exec(s))) return m[0];
  if ((m = /^\$[A-Za-z_]\w*/.exec(s)) && /\$/.test(spec.registers)) return m[0];
  // a word starts with a letter, `_`, `?`, or a dot before a letter (`.loop`, but `$20.3` is a number)
  const start = `(?:[A-Za-z_?${spec.atWord ? "@" : ""}${spec.nasm ? "%" : ""}]|\\.(?=[A-Za-z_]))`;
  m = new RegExp(`^${start}[\\w.@?$]*`).exec(s);
  if (!m) return "";
  let w = m[0];
  // AF' on the Z80, unless the quote starts a character literal
  if (spec.quoteSuffix && s[w.length] === "'" && !/^'(?:[^'\\]|\\.)'/.test(s.slice(w.length))) w += "'";
  return w;
}

const escapeHtml = (t) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** Source text as HTML, every token in a `<span class="hl-type">` (plain text left bare). */
export function highlight(text, lang) {
  let state = {};
  return text.split("\n").map((line) => {
    const r = tokenize(line, lang, state);
    state = r.state;
    return r.tokens.map((t) => (t.type === "text" ? escapeHtml(t.text) : `<span class="hl-${t.type}">${escapeHtml(t.text)}</span>`)).join("");
  }).join("\n");
}
