// Ghoul in the playground: compiling, errors at their Ghoul position, colouring, and debugging by the
// lines of the Ghoul source (web/ghoul.js, web/debugger.js, web/tools/highlight.js).
import { necro, test, assert, assertEqual } from "../harness.mjs";
import { STARTERS, GHOUL_MAIN, buildGhoul } from "../../../web/ghoul.js";
import { createSession, originRuns, originLines } from "../../../web/debugger.js";
import { GHOUL, ghoulLanguage, language, cpuFor, tokenize, highlight } from "../../../web/tools/highlight.js";
import { PANELS } from "../../../web/panels/index.js";
import { MODE_OF } from "../../../web/desk/docks.js";
import { describe, examples, filesRead, targetOf } from "../examples.mjs";
import { MD } from "../../../web/md-view.js";
import { AMIGA } from "../../../web/amiga-view.js";
import { NES } from "../../../web/nes-view.js";
import { A26 } from "../../../web/a26-view.js";
import { APPLE2 } from "../../../web/apple2-view.js";
import { C64 } from "../../../web/c64-view.js";
import { PSX } from "../../../web/psx-view.js";
import { NEOGEO } from "../../../web/neogeo-view.js";

const VIEWS = { genesis: MD, amiga: AMIGA, nes: NES, atari2600: A26, apple2: APPLE2, c64: C64, psx: PSX, neogeo: NEOGEO };

const build = (target, source, files = {}) => {
  const r = buildGhoul(necro, source, target, files);
  if (!r.ok) throw new Error(r.diagnostics.map((d) => d.text).join("\n"));
  return r;
};

/** A session on a Ghoul program, as the page makes it, its frames run by flush(). */
function debug(target, source, files) {
  const r = build(target, source, files);
  const events = [], frames = [];
  const s = createSession({
    Debugger: necro.Debugger, target, exe: r.bytes, listing: r.listing, desc: VIEWS[target],
    emit: (ev, arg) => events.push([ev, arg]), frame: (f) => frames.push(f),
    source: { file: GHOUL_MAIN, asm: r.asm },
  });
  s.restart();
  const flush = (max = 200) => { let n = 0; while (frames.length && n++ < max) frames.shift()(); return n; };
  const asm = r.asm.split("\n");
  return { r, s, asm, flush, frames, last: (ev) => events.filter((e) => e[0] === ev).pop()?.[1], line: () => s.originNow()?.line };
}

/** The number of the first line of `source` that has `text`. */
const lineOf = (source, text) => source.split("\n").findIndex((l) => l.includes(text)) + 1;

test("ghoul: the targets that have it are the ones with a starter, and every starter builds without a warning", () => {
  const targets = necro.targets().filter((t) => t.ghoul).map((t) => t.name).sort();
  assertEqual(targets, ["amiga", "apple2", "atari2600", "c64", "gameboy", "genesis", "neogeo", "nes", "psx", "snes"], "targets");
  assertEqual(Object.keys(STARTERS).sort(), targets, "starters");
  for (const t of targets) {
    assertEqual(build(t, STARTERS[t]).warnings.map((w) => w.text), [], t);
    // the Super Nintendo's and the Game Boy's programs are built, not run
    if (t !== "snes" && t !== "gameboy") assert(PANELS.assembly.modes.includes(MODE_OF[t]), `${t}: the Assembly panel opens while debugging`);
  }
});

test("ghoul: errors are at their Ghoul line, the compiler's, the assembler's and another file's", () => {
  const errors = (source, files = {}) => buildGhoul(necro, source, "nes", files).diagnostics.map((d) => [d.severity, d.file, d.line, d.column, d.message]);
  assertEqual(errors("fn main() {\n    let x: u8 = 300\n    while true {}\n}\n"), [["error", GHOUL_MAIN, 2, 17, "300 does not fit in u8, which holds 0 to 255"]], "the compiler's");
  const inAsm = errors("fn main() {\n    asm {\n        LDA #1\n        LDA missing\n    }\n    while true {}\n}\n");
  assertEqual(inAsm.map((e) => e.slice(0, 3)), [["error", GHOUL_MAIN, 4]], "in an asm block");
  const other = errors('use "lib.ghoul"\nfn main() { while true {} }\n', { "lib.ghoul": "const A: u8 = 1\nconst B: u8 = 999\n" });
  assertEqual(other.map((e) => e.slice(1, 3)), [["lib.ghoul", 2]], "in a file of the project");
  assertEqual(errors('use "none.ghoul"\nfn main() { while true {} }\n').map((e) => e.slice(1, 3)), [[GHOUL_MAIN, 1]], "a file that isn't there");
  const sms = buildGhoul(necro, "fn main() { while true {} }", "sms", {});
  assert(!sms.ok && sms.diagnostics[0].message.startsWith("Ghoul does not compile for 'sms'"), "another target");
});

const LOOP = `let total: u8
let table: [u8; 3] = [1, 2, 3]

fn add(n: u8) {
    total += n
}

fn main() {
    while true {
        for i in 0..3 {
            add(i)
        }

        total = 0
    }
}
`;

test("ghoul: a breakpoint is at each separate run of a line's code", () => {
  const r = build("nes", LOOP), asm = r.asm.split("\n");
  const runs = originRuns(r.listing, GHOUL_MAIN, r.asm);
  const loop = lineOf(LOOP, "for i"), call = lineOf(LOOP, "add(i)");
  assertEqual(runs.get(loop).length, 2, "the loop's start and its end: " + runs.get(loop).map((e) => asm[e.line - 1]).join(" /"));
  assertEqual(runs.get(call).length, 1, "the call");
  const entries = r.listing.filter((e) => e.length > 0 && e.originFile === GHOUL_MAIN && e.originLine === loop);
  assert(entries.length > 2, "not at every instruction");
  assertEqual(runs.get(loop)[0].address, entries[0].address, "the first run's start");
  // the table's start-up copy is code of its line, its bytes are not
  assertEqual(runs.get(2).every((e) => !/^\s*\.db/.test(asm[e.line - 1])), true, "no breakpoint on data");
  assert(!runs.has(lineOf(LOOP, "}\n\nfn main")), "a line with no code");
  // the entries as they come: another section, a gap or another line's code between starts another run
  const e = (originLine, address, more = {}) => ({ file: "main.s", line: address, originFile: "g", originLine, address, length: 1, section: 0, ...more });
  const at = (list) => Object.fromEntries([...originRuns(list, "g", "NOP\n".repeat(20))].map(([l, x]) => [l, x.map((y) => y.address)]));
  assertEqual(at([e(1, 1), e(1, 2), e(2, 3), e(1, 4), e(1, 5)]), { 1: [1, 4], 2: [3] }, "two runs");
  assertEqual(at([e(1, 1), e(1, 9), e(1, 10, { section: 1 })]), { 1: [1, 9, 10] }, "a gap, a section");
  assertEqual(at([e(1, 1), { ...e(1, 2), originFile: undefined }, e(1, 3), e(1, 4, { length: 0 }), e(1, 4)]), { 1: [1, 3] }, "code of no line; a label");
});

for (const target of Object.keys(VIEWS)) {
  test(`ghoul (${target}): stops at a line's breakpoint, and both sources show where`, () => {
    const d = debug(target, LOOP);
    const call = lineOf(LOOP, "add(i)");
    d.s.toggleBreakpoint(call);
    assertEqual(d.s.breakpoints.map((b) => b[0]), [call], "set");
    d.s.run();
    d.flush();
    assertEqual(d.last("stop")?.kind, "breakpoint", "stopped");
    assertEqual(d.line(), call, "the Ghoul line");
    assertEqual(d.s.focusLine(d.s.state), call, "kept in view");
    assertEqual(d.s.sourceLines(d.s.state).find(([, cls]) => cls === "dbg-s4"), [call, "dbg-s4"], "its tint");
    // the generated assembly keeps its own
    const asmLine = d.s.asmLine(d.s.state);
    assertEqual(d.s.asmBreakpoints, [asmLine], "the assembly's breakpoint is where it stopped");
    assertEqual(d.s.asmLines(d.s.state).at(-1), [asmLine, "dbg-s4"], "tinted there");
    assert(/\S/.test(d.asm[asmLine - 1]) && asmLine !== call, "another line, in the assembly");
    // a line without code moves to the next one with some
    d.s.toggleBreakpoint(lineOf(LOOP, "total = 0") - 1);
    assertEqual(d.s.breakpoints.map((b) => b[0]), [call, lineOf(LOOP, "total = 0")], "from the empty line");
    d.s.close();
  });

  test(`ghoul (${target}): steps go from line to line, into calls and round the loop`, () => {
    const d = debug(target, LOOP);
    const [add, loop, call, clear] = ["total += n", "for i", "add(i)", "total = 0"].map((t) => lineOf(LOOP, t));
    d.s.toggleBreakpoint(call);
    d.s.run();
    d.flush();
    d.s.toggleBreakpoint(call);
    const seen = [];
    let steps = 0;
    while (!seen.includes(clear) && steps++ < 40) {
      const before = d.line();
      d.s.stepLine();
      d.flush();
      assertEqual(d.s.running, false, "stopped by itself");
      assert(d.line() !== undefined && d.line() !== before, "on another line of the source");
      seen.push(d.line());
    }
    assertEqual(seen.filter((l) => l === add).length, 3, `the call three times: ${seen}`);
    assert(seen.includes(loop) && seen.at(-1) === clear, `the loop, then what follows it: ${seen}`);
    d.s.close();
  });
}

test("ghoul: a step on a line that waits goes on until the user stops it, or a breakpoint does", () => {
  const source = "fn main() {\n    *PPUMASK = 0\n    while true {}\n}\n";
  const d = debug("nes", source);
  d.s.stepLine();
  d.flush();
  assertEqual(d.line(), 2, "the first line, past the start-up code");
  d.s.stepLine();
  d.flush();
  assertEqual(d.line(), 3, "the endless loop");
  d.s.stepLine();
  d.flush(3);
  assertEqual(d.s.running, true, "still running");
  d.s.toggleRun();
  assertEqual([d.s.running, d.line()], [false, 3], "stopped");
  d.s.toggleBreakpoint(3);
  d.s.stepLine();
  d.flush();
  assertEqual(d.last("stop")?.kind, "breakpoint", "its breakpoint");
  d.s.close();
});

test("ghoul: running to the caret's line", () => {
  const d = debug("nes", LOOP);
  d.s.runToLine(lineOf(LOOP, "total = 0"));
  d.flush();
  assertEqual(d.line(), lineOf(LOOP, "total = 0"));
  assertEqual(d.s.breakpoints, [], "no breakpoint left");
  d.s.close();
});

test("ghoul: a line of another file has no tint in the editor, and the position names the file", () => {
  const d = debug("nes", 'use "lib.ghoul"\nfn main() {\n    while true { step() }\n}\n', { "lib.ghoul": "let n: u8\nfn step() {\n    n += 1\n    n += 2\n}\n" });
  for (let i = 0; i < 10 && d.s.originNow()?.file !== "lib.ghoul"; i++) { d.s.stepLine(); d.flush(); }
  assertEqual(d.s.originNow()?.file, "lib.ghoul", "there");
  assertEqual(d.s.focusLine(d.s.state), undefined, "nothing to scroll to");
  assertEqual(d.s.sourceLines(d.s.state).some(([, cls]) => cls === "dbg-s4"), false, "no tint of the running line");
  d.s.close();
});

test("ghoul: of several tints on one line the strongest stays", () => {
  const o = (line, originLine, originFile = "g") => ({ file: "main.s", line, originFile, originLine });
  const s = { origins: [o(1, 10), o(2, 10), o(3, 11), o(4, 12, "h")] };
  assertEqual(originLines(s, [[1, "dbg-s1"], [2, "dbg-s4"], [3, "dbg-s1"], [4, "dbg-s2"], [5, "dbg-s3"]], "g"), [[10, "dbg-s4"], [11, "dbg-s1"]]);
  assertEqual(originLines(s, [[2, "dbg-s4"], [1, "dbg-s1"]], "g"), [[10, "dbg-s4"]], "in either order");
});

test("ghoul: a program in assembly has no origins and no step by line", () => {
  const r = necro.assemble("loop:\n    INC $10\n    JMP loop\n    .goto $BFFA\n", "6502", {}, {});
  assert(r.ok && r.listing.every((e) => e.originFile === undefined), "the listing");
  const rom = necro.assemble(".cartridge\n.cartridge_prg_roms 1\n.org $C000\nreset:\n    INC $10\n    JMP reset\n.goto $FFFA\n.dw reset,reset,reset\n", "nes", {}, {});
  assert(rom.ok, rom.diagnostics?.map((d) => d.text).join());
  const frames = [];
  const s = createSession({ Debugger: necro.Debugger, target: "nes", exe: rom.bytes, listing: rom.listing, desc: NES, emit: () => {}, frame: (f) => frames.push(f) });
  s.restart();
  assertEqual([s.source, s.originNow(), "origins" in s.state, s.asmBreakpoints], [null, null, false, []]);
  s.stepLine();
  assertEqual([s.running, frames.length], [false, 0], "nothing to step by");
  s.close();
});

const lang = (target = "nes") => ghoulLanguage(language(cpuFor(target), { mnemonics: necro.mnemonics(target), symbols: necro.symbols(target) }));
const tokens = (l, line, state) => tokenize(line, l, state).tokens.filter((t) => t.type !== "text").map((t) => `${t.type}:${t.text}`).join(" ");

test("ghoul: the editor's colours tell addresses from data, and names of the hardware from others", () => {
  const l = lang();
  const cases = [
    ["const P: *u8 = $C000   // where", "directive:const ident:P op:: op:* keyword:u8 op:= hardware:$C000 comment:// where"],
    ["*PPUMASK = 0x1E", "op:* hardware:PPUMASK op:= number:0x1E"],
    ["fn draw(n: u8) -> bool {", "directive:fn label:draw op:( ident:n op:: keyword:u8 op:) op:- op:> keyword:bool op:{"],
    ["interrupt nmi @ $FFFA { draw(3) }", "directive:interrupt label:nmi op:@ hardware:$FFFA op:{ macro:draw op:( number:3 op:) op:}"],
    ["let c = 'A' + 0b11 /* x */ * 1_000", "directive:let ident:c op:= string:'A' op:+ number:0b11 comment:/* x */ op:* number:1_000"],
    ['cartridge { title: "A \\"B\\"" }', 'directive:cartridge op:{ ident:title op:: string:"A \\"B\\"" op:}'],
    ["let m: [u8; 4] in far", "directive:let ident:m op:: op:[ keyword:u8 op:; number:4 op:] directive:in directive:far"],
    ["fn f(p: *far u8) { far = a *far }", "directive:fn label:f op:( ident:p op:: op:* directive:far keyword:u8 op:) op:{ ident:far op:= ident:a op:* ident:far op:}"],
    ["for e in far {", "directive:for ident:e directive:in ident:far op:{"],
    ["asm { LDA #$10 } x", "directive:asm op:{ mnemonic:LDA op:# number:$10 op:} ident:x"],
  ];
  for (const [line, want] of cases) assertEqual(tokens(l, line), want, line);
  for (const k of GHOUL.keywords) assertEqual(tokens(l, k), "directive:" + k, k);
});

test("ghoul: an asm block is the assembler's, as far as its own closing brace", () => {
  const l = lang(), lines = ["asm", "{", "    LDA #'}'  ; not here }", "loop: /* nor", "here } */ BNE loop", "} let"];
  let state = {};
  const got = lines.map((x) => { const r = tokenize(x, l, state); state = r.state; return r.tokens.filter((t) => t.type !== "text").map((t) => `${t.type}:${t.text}`).join(" "); });
  assertEqual(got, ["directive:asm", "op:{", "mnemonic:LDA op:# string:'}' comment:; not here }", "label:loop op:: comment:/* nor", "comment:here } */ mnemonic:BNE ident:loop", "op:} directive:let"]);
  assertEqual(tokens(lang("genesis"), "asm {move.w d0,d1}"), "directive:asm op:{ mnemonic:move.w register:d0 op:, register:d1 op:}", "no label at the brace");
  for (const [t, source] of Object.entries(STARTERS)) {
    const html = highlight(source, lang(t));
    assertEqual(html.replace(/<[^>]+>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&") === source, true, `${t}: the colours change nothing`);
  }
});

test("ghoul: an example's target is in its name, and its title in its comment", () => {
  assertEqual(["bricks.nes.ghoul", "bars.c64.ghoul", "a.plot.apple2.ghoul"].map((f) => targetOf("ghoul", f)), ["nes", "c64", "apple2"]);
  assertEqual([targetOf("wii", "a.s"), targetOf("nes", "a.s")], ["gamecube", "nes"], "the others' is their folder's");
  assertEqual(describe("// Four balls.\n// They bounce.\ncartridge {}\n"), { title: "Four balls.", description: "They bounce." });
  assertEqual(filesRead('use "lib.ghoul"\nasm { .incbin "a.bin" }\n// use "no.ghoul"\n'), ["lib.ghoul", "a.bin"]);
  const data = 'const a: [u8; 4] in crom = asm { .tiles "a.png" } // .tiles "no.png"\n';
  assertEqual(filesRead(data, true), ["a.png"], "after a semicolon");
});

test("ghoul: an example's files come along, those of its used files by their path from the program", () => {
  const files = Object.keys(examples().find((e) => e.name === "bomberpunk.neogeo").files);
  for (const f of ["art.ghoul", "bots.ghoul", "sound.s", "samples.inc", "p1.png", "boom.wav"]) assert(files.includes("bomberpunk/" + f), f);
  const snes = Object.keys(examples().find((e) => e.name === "bomberpunk.snes").files);
  for (const f of ["bots.ghoul", "snes/art.ghoul", "snes/sound.s", "snes/samples.inc", "snes/samples.brr", "snes/p1.bin"]) assert(snes.includes("bomberpunk/" + f), f);
  const psx = Object.keys(examples().find((e) => e.name === "bomberpunk.psx").files);
  for (const f of ["bots.ghoul", "psx/art.ghoul", "psx/sound.ghoul", "psx/samples.bin", "psx/players1.bin"]) assert(psx.includes("bomberpunk/" + f), f);
  const gameboy = Object.keys(examples().find((e) => e.name === "bomberpunk.gameboy").files);
  for (const f of ["bots.ghoul", "gameboy/art.ghoul", "gameboy/sound.ghoul", "gameboy/p1_tiles.bin"]) assert(gameboy.includes("bomberpunk/" + f), f);
});
