// The hardware reference in docs/reference must assemble and be up to date with its data,
// and the playground must be able to render it.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test, assert, assertEqual, contains } from "../harness.mjs";
import { render, headingId } from "../../../web/tools/markdown.js";
import { wordAt, candidates, findRow, rowNames } from "../../../web/tools/refsearch.js";

const build = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "docs", "build.mjs");

test("docs: every example assembles and docs/reference is up to date", () => {
  try {
    execFileSync(process.execPath, [build, "--check"], { stdio: "pipe" });
  } catch (e) {
    throw new Error(String(e.stderr || e.stdout || e.message).slice(0, 2000));
  }
});

test("docs: the playground's Markdown renderer handles what the reference uses", () => {
  const html = render("## WDC 65C816 — Ricoh 5A22\n\nText with `a|b` and **bold**, *italic*, [link](#x) and <b>.\n\n| A | B |\n|---|---|\n| `x\|y` | 1<br>2 |\n| | 3 |\n\n- one\n- two\n");
  contains(html, '<h2 id="wdc-65c816-ricoh-5a22">');
  contains(html, "<code>a|b</code>");
  contains(html, "<strong>bold</strong>");
  contains(html, "<em>italic</em>");
  contains(html, '<a href="#x">link</a>');
  contains(html, "&lt;b&gt;");
  contains(html, "<td><code>x|y</code></td><td>1<br>2</td>");
  contains(html, "<tr><td></td><td>3</td></tr>");
  contains(html, "<ul><li>one</li><li>two</li></ul>");
  assertEqual(headingId("MOS 6502 — Ricoh 2A03 CPU"), "mos-6502-ricoh-2a03-cpu");
});


// [first cell, second cell] of every table row of a reference document, as the page sees them.
function docRows(name) {
  const md = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "docs", "reference", name + ".md"), "utf8");
  return md.split("\n").filter((l) => l.startsWith("|") && !/^\|\s*-/.test(l))
    .map((l) => l.split(/(?<!\\)\|/).slice(1, 3).map((c) => c.replace(/[`*]/g, "").trim()));
}

test("docs: the editor finds the reference row for a word of source", () => {
  assertEqual(wordAt("    move.l  d0,COLOR00(a6)", 7), "move.l");
  assertEqual(wordAt("    move.l  d0,COLOR00(a6)", 17), "COLOR00");
  assertEqual(wordAt("label:  LDA #1", 9), "LDA");
  assertEqual(candidates("addeqs").join(" "), "ADDEQS ADDEQ ADD");
  assertEqual(candidates("bra.s").join(" "), "BRA.S BRA");
  assertEqual(rowNames("lwz[u][x], add[o][.]").join(" "), "LWZ LWZX LWZU LWZUX ADD ADDO");
  const cases = [
    ["nes", "lda", "LDA"], ["nes", "PPUCTRL", "PPUCTRL"], ["amiga", "BEAMCON0", "BEAMCON0"], ["amiga", "move.l", "MOVE"],
    ["genesis", "move.l", "MOVE"], ["genesis", "dbra", null], ["gba", "addeq", "ADD"], ["gba", "ldrsb", "LDRSB"],
    ["gamecube", "lwz", "LWZ"], ["saturn", "mov.l", "MOV.L"], ["psx", "lui", "LUI"], ["dos", "rep", null],
  ];
  for (const [doc, word, name] of cases) {
    const rows = docRows(doc);
    const i = findRow(word, rows);
    assert(i >= 0, `${doc}: ${word} not found`);
    if (name) assert(rowNames(rows[i][0]).includes(name), `${doc}: ${word} found ${rows[i][0]}`);
  }
});
