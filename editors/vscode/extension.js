// Hover help for necroassembler sources: the row of the hardware reference (docs/reference) that
// describes the instruction or hardware register under the mouse, found the way the playground's
// Ctrl+click does it (web/tools/refsearch.js). tools/editors/build.mjs copies both into reference/.

const vscode = require("vscode");
const fs = require("fs");
const path = require("path");
const { pathToFileURL } = require("url");

const REF = path.join(__dirname, "reference");
let refsearch = null, index = null, languages = null;
const docs = new Map();

const headingId = (text) => text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
const cellsOf = (line) => line.split(/(?<!\\)\|/).slice(1, -1).map((c) => c.trim());
const isSeparator = (line) => /^\|\s*:?-/.test(line);

/** A reference document as table rows: {cells (as findRow wants them), line, table} and its tables. */
function loadDoc(name) {
  if (docs.has(name)) return docs.get(name);
  const lines = fs.readFileSync(path.join(REF, name + ".md"), "utf8").split(/\r?\n/);
  const rows = [], tables = [], headings = [];
  let heading = "", table = -1;
  lines.forEach((line, i) => {
    const h = /^#+\s+(.*)$/.exec(line);
    if (h) { heading = h[1].trim(); headings.push({ id: headingId(heading), row: rows.length }); return; }
    if (!line.startsWith("|")) { table = -1; return; }
    if (isSeparator(line)) return;
    if (table < 0) { tables.push({ header: line, separator: lines[i + 1] || "", heading }); table = tables.length - 1; return; }
    rows.push({ cells: cellsOf(line).slice(0, 2).map((c) => c.replace(/[`*]/g, "")), line, table });
  });
  const doc = { rows, tables, headings };
  docs.set(name, doc);
  return doc;
}

/** The target whose reference a document looks up: the setting, the file name, or the language. */
function targetOf(document) {
  const setting = vscode.workspace.getConfiguration("necro", document.uri).get("target");
  if (setting) return setting;
  const known = languages[document.languageId] || [];
  const parts = path.basename(document.fileName).toLowerCase().split(".");
  const named = parts.slice(1, -1).find((p) => Object.values(languages).some((ts) => ts.includes(p)));
  if (named) return named;
  return known.find((t) => index.targets[t]) || null;
}

async function provideHover(document, position) {
  const range = document.getWordRangeAtPosition(position, /[\w.]+/);
  if (!range) return null;
  const word = document.getText(range).replace(/^\.+|\.+$/g, "");
  if (!word || /^\d/.test(word)) return null;
  const target = targetOf(document);
  const where = target && index.targets[target];
  if (!where) return null;
  const doc = loadDoc(where.doc);
  const from = where.section ? (doc.headings.find((h) => h.id === where.section) || { row: 0 }).row : 0;
  const i = refsearch.findRow(word, doc.rows.map((r) => r.cells), from);
  if (i < 0) return null;
  // the whole entry: its first row and the rows under it without a name
  const t = doc.rows[i].table;
  let j = i;
  while (j > 0 && doc.rows[j - 1].table === t && !doc.rows[j].cells[0]) j--;
  let k = j + 1;
  while (k < doc.rows.length && doc.rows[k].table === t && !doc.rows[k].cells[0] && k - j < 16) k++;
  const table = doc.tables[t];
  const md = new vscode.MarkdownString([`**${table.heading}**`, "", table.header, table.separator, ...doc.rows.slice(j, k).map((r) => r.line)].join("\n"));
  md.supportHtml = true;
  return new vscode.Hover(md, range);
}

async function activate(context) {
  if (!fs.existsSync(path.join(REF, "index.json"))) return;
  index = JSON.parse(fs.readFileSync(path.join(REF, "index.json"), "utf8"));
  languages = JSON.parse(fs.readFileSync(path.join(REF, "languages.json"), "utf8"));
  refsearch = await import(pathToFileURL(path.join(REF, "refsearch.mjs")).href);
  const selector = Object.keys(languages).map((language) => ({ language }));
  context.subscriptions.push(vscode.languages.registerHoverProvider(selector, { provideHover }));
}

module.exports = { activate, deactivate() {} };
