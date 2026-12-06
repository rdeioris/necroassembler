// The hardware reference in docs/reference must assemble and be up to date with its data,
// and the playground must be able to render it.
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test, assertEqual, contains } from "../harness.mjs";
import { render, headingId } from "../../../web/tools/markdown.js";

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
