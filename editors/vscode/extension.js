// necroassembler in VS Code: building with the assembler compiled to WebAssembly (the same one as
// the online playground, bundled in lib/), errors as you type, each line's address, bytes and
// cycles, running the output in an emulator, and hover help from the hardware reference.
// src/core.mjs does the assembling and lib/refsearch.js the reference lookup; both are ES modules,
// loaded when the extension starts.

const vscode = require("vscode");
const fs = require("fs");
const path = require("path");
const { spawn } = require("child_process");
const { pathToFileURL } = require("url");

const LIB = path.join(__dirname, "lib");
let core = null, refsearch = null, index = null;
const docs = new Map();
let diagnostics, output, status, lineDecoration, assemblyDecoration;
/** fileName (normalised) -> { info: lineInfo map, version } for the files the last checks covered */
const lineInfos = new Map();
const timers = new Map();
/** main file (normalised) -> the files its last check reported problems in */
const reported = new Map();

/** The scheme of the read-only view of the assembly a Ghoul program is compiled to. */
const ASSEMBLY = "necro-asm";
const isNecro = (document) => document && document.languageId.startsWith("necro-") && document.uri.scheme !== ASSEMBLY;
const norm = (p) => (process.platform === "win32" ? path.resolve(p).toLowerCase() : path.resolve(p));
/** The defaults of the settings, from the manifest: a window opened before an update still knows
 *  only the settings of the version it started with, and gives undefined for the new ones. */
const DEFAULTS = Object.fromEntries(
  Object.entries(require("./package.json").contributes.configuration.properties).map(([k, v]) => [k.replace(/^necro\./, ""), v.default]),
);
const config = (uri) => {
  const cfg = vscode.workspace.getConfiguration("necro", uri);
  return { get: (key) => cfg.get(key) ?? DEFAULTS[key], update: (...args) => cfg.update(...args) };
};

// ------------------------------------------------------------------------------ assembling

/** The workspace folder of a file, or the file's own folder. */
function folderOf(uri) {
  const ws = vscode.workspace.getWorkspaceFolder(uri);
  return ws ? ws.uri.fsPath : path.dirname(uri.fsPath);
}

/** Expands ${workspaceFolder}, ${fileDirname}, ${fileBasenameNoExtension}, ${target} and ${output}. */
function expand(text, vars) {
  return text.replace(/\$\{(\w+)\}/g, (m, k) => (k in vars ? vars[k] : m));
}

/** What a build of `document` assembles: the main file of the setting, or the document itself. */
function buildPlan(document) {
  const cfg = config(document.uri);
  const folder = folderOf(document.uri);
  const main = cfg.get("mainFile") ? path.resolve(folder, expand(cfg.get("mainFile"), { workspaceFolder: folder })) : document.fileName;
  const mainDoc = vscode.workspace.textDocuments.find((d) => norm(d.fileName) === norm(main));
  const target = core.targetFor(main, (mainDoc || document).languageId, cfg.get("target"));
  return { cfg, folder, main, target, languageId: (mainDoc || document).languageId };
}

/** The include paths of a build, with ${workspaceFolder} expanded, relative to the folder. */
function includePathsOf(plan) {
  return (plan.cfg.get("includePaths") || []).map((p) => path.resolve(plan.folder, expand(p, { workspaceFolder: plan.folder })));
}

/** The text of a file, from its editor when it is open (unsaved changes included). */
function textOf(fileName) {
  const d = vscode.workspace.textDocuments.find((x) => norm(x.fileName) === norm(fileName));
  if (d) return d.getText();
  try { return fs.readFileSync(fileName, "utf8"); } catch { return null; }
}

/** Assembles what `document` belongs to. Returns { plan, result } or null without a target. */
function assembleFor(document) {
  const plan = buildPlan(document);
  if (!plan.target) return null;
  const source = textOf(plan.main);
  if (source == null) return null;
  const read = core.reader({
    includePaths: includePathsOf(plan),
    open: (p) => {
      const d = vscode.workspace.textDocuments.find((x) => norm(x.fileName) === norm(p));
      return d ? d.getText() : null;
    },
  });
  const result = core.assemble(source, plan.target, plan.main, { read, defines: plan.cfg.get("defines") });
  return { plan, result };
}

/** What a file has to be named, or set, to have a target. */
const targetHint = (fileName) => (core.isGhoul(fileName) ? "name it game.<target>.ghoul, such as game.nes.ghoul, or set necro.target" : "name it game.<target>.s or set necro.target");

/** Shows a result's problems, and remembers each file's line information. */
function report(plan, result) {
  const byFile = new Map();
  for (const p of result.problems) {
    const file = p.file || plan.main;
    if (!byFile.has(file)) byFile.set(file, []);
    const line = Math.max(0, p.line - 1), col = Math.max(0, p.column - 1);
    const range = new vscode.Range(line, col, line, col + Math.max(1, p.length));
    const d = new vscode.Diagnostic(range, p.message, p.severity === "error" ? vscode.DiagnosticSeverity.Error : vscode.DiagnosticSeverity.Warning);
    d.source = "necro";
    byFile.get(file).push(d);
  }
  // replace what the previous check of this build reported
  for (const file of reported.get(norm(plan.main)) || []) diagnostics.delete(vscode.Uri.file(file));
  diagnostics.delete(vscode.Uri.file(plan.main));
  for (const [file, list] of byFile) diagnostics.set(vscode.Uri.file(file), list);
  reported.set(norm(plan.main), [...byFile.keys()]);
  if (core.isGhoul(plan.main)) assembly.update(plan, result);
  // line information for every file of the build
  const files = new Set([plan.main, ...(result.ok ? result.listing.map((e) => e.originFile ?? e.file) : [])]);
  for (const f of files) {
    const info = result.ok ? core.lineInfo(result, plan.target, f, textOf) : null;
    if (info) lineInfos.set(norm(f), { info, main: norm(plan.main) });
    else if (!result.ok && lineInfos.has(norm(f))) lineInfos.get(norm(f)).stale = true;
  }
  refreshEditors();
}

/** Checks a document a moment after its last change. */
function checkSoon(document) {
  if (!isNecro(document) || !config(document.uri).get("liveCheck")) return;
  clearTimeout(timers.get(document.uri.toString()));
  timers.set(document.uri.toString(), setTimeout(() => {
    try {
      const a = assembleFor(document);
      if (a) report(a.plan, a.result);
      else if (core.isGhoul(document.fileName)) {
        const d = new vscode.Diagnostic(new vscode.Range(0, 0, 0, 1), `this program has no target: ${targetHint(document.fileName)}`, vscode.DiagnosticSeverity.Warning);
        d.source = "necro";
        diagnostics.set(document.uri, [d]);
      }
    } catch (e) {
      output.appendLine(`check failed: ${e.message}`);
    }
  }, config(document.uri).get("liveCheckDelay")));
}

/** Builds and writes the output file. Returns the output's path, or null if it failed. */
function build(document, log = (s) => output.appendLine(s)) {
  const a = assembleFor(document);
  if (!a) {
    log(`necro: no target for ${document.fileName} (${targetHint(document.fileName)})`);
    return null;
  }
  const { plan, result } = a;
  report(plan, result);
  const rel = (p) => path.relative(plan.folder, p) || p;
  for (const p of result.problems) log(`${rel(p.file || plan.main)}:${p.line}:${p.column}: ${p.severity}: ${p.message}`);
  if (!result.ok) {
    log(`necro: ${rel(plan.main)} has ${result.problems.length} error${result.problems.length === 1 ? "" : "s"}`);
    return null;
  }
  const vars = { workspaceFolder: plan.folder, fileDirname: path.dirname(plan.main), fileBasenameNoExtension: path.basename(plan.main).replace(/\.[^.]*$/, ""), target: plan.target };
  const out = plan.cfg.get("outputFile") ? path.resolve(plan.folder, expand(plan.cfg.get("outputFile"), vars)) : core.outputFor(plan.main, plan.target);
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, result.bytes);
  if (plan.cfg.get("symbolsFile")) {
    const text = Object.entries(result.symbols).map(([k, v]) => `${(v >>> 0).toString(16).toUpperCase().padStart(8, "0")} ${k}\n`).join("");
    fs.writeFileSync(path.resolve(plan.folder, expand(plan.cfg.get("symbolsFile"), { ...vars, output: out })), text);
  }
  log(`necro: ${rel(plan.main)} -> ${rel(out)} (${result.bytes.length} bytes, ${plan.target})`);
  return { out, plan };
}

/** The document to build: the active necro editor, or the last one. */
function documentToBuild() {
  const e = vscode.window.activeTextEditor;
  if (e && isNecro(e.document)) return e.document;
  return vscode.workspace.textDocuments.find(isNecro) || null;
}

function buildCommand() {
  const document = documentToBuild();
  if (!document) return vscode.window.showWarningMessage("necroassembler: open a source file to build");
  const r = build(document);
  if (r) vscode.window.setStatusBarMessage(`$(check) necro: built ${path.basename(r.out)}`, 4000);
  else { output.show(true); vscode.window.showErrorMessage("necroassembler: the build failed (see Problems)"); }
  return r;
}

function runCommand() {
  const r = buildCommand();
  if (!r) return;
  const commands = r.plan.cfg.get("run") || {};
  const command = commands[r.plan.target] || commands["*"];
  if (!command) {
    vscode.window.showInformationMessage(`necroassembler: set necro.run to the emulator for ${r.plan.target}`, "Open settings")
      .then((c) => c && vscode.commands.executeCommand("workbench.action.openSettings", "necro.run"));
    return;
  }
  const line = expand(command, { output: r.out, workspaceFolder: r.plan.folder, target: r.plan.target, fileDirname: path.dirname(r.plan.main) });
  output.appendLine(`necro: ${line}`);
  const child = spawn(line, { shell: true, detached: true, stdio: "ignore", cwd: path.dirname(r.out) });
  child.on("error", (e) => vscode.window.showErrorMessage(`necroassembler: cannot run ${line}: ${e.message}`));
  child.unref();
}

// ------------------------------------------------------------------------------ tasks

/** A `necro` task: { type: "necro", file?, target? }; Ctrl+Shift+B offers one for the open file. */
class TaskProvider {
  provideTasks() {
    const document = documentToBuild();
    return document ? [this.task({ type: "necro" }, vscode.TaskScope.Workspace)] : [];
  }
  resolveTask(task) {
    return this.task(task.definition, task.scope || vscode.TaskScope.Workspace);
  }
  task(definition, scope) {
    const exec = new vscode.CustomExecution(async () => {
      const write = new vscode.EventEmitter(), close = new vscode.EventEmitter();
      return {
        onDidWrite: write.event,
        onDidClose: close.event,
        open: async () => {
          let document = documentToBuild();
          if (definition.file) {
            const folder = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath || "";
            document = await vscode.workspace.openTextDocument(path.resolve(folder, definition.file));
          }
          if (!document) { write.fire("necro: no source file to build\r\n"); close.fire(1); return; }
          const r = build(document, (s) => write.fire(s.replace(/\n/g, "\r\n") + "\r\n"));
          close.fire(r ? 0 : 1);
        },
        close: () => {},
      };
    });
    const task = new vscode.Task(definition, scope, definition.file ? `build ${definition.file}` : "build", "necro", exec);
    task.group = vscode.TaskGroup.Build;
    task.presentationOptions = { reveal: vscode.TaskRevealKind.Silent, clear: true };
    return task;
  }
}

// ------------------------------------------------------------------------------ line information

function hex(n, digits) { return (n >>> 0).toString(16).toUpperCase().padStart(digits, "0"); }

function refreshEditors() {
  for (const e of vscode.window.visibleTextEditors) decorate(e);
  updateStatus();
}

/** Each line's address, bytes and cycles after its text. */
function decorate(editor) {
  if (!isNecro(editor.document)) return;
  const mode = config(editor.document.uri).get("lineInfo");
  const entry = lineInfos.get(norm(editor.document.fileName));
  if (mode === "off" || !entry) { editor.setDecorations(lineDecoration, []); return; }
  const width = Math.max(4, ...[...entry.info.values()].map((i) => hex(i.address, 1).length));
  // all in one column, right of the longest line that has information (or of the setting's column)
  const tab = Number(editor.options.tabSize) || 4;
  const widthOf = (text) => [...text].reduce((w, c) => (c === "\t" ? w + tab - (w % tab) : w + 1), 0);
  const lines = [...entry.info.keys()].filter((line) => line - 1 < editor.document.lineCount);
  const column = Math.max(config(editor.document.uri).get("lineInfoColumn"), ...lines.map((line) => widthOf(editor.document.lineAt(line - 1).text) + 4));
  const decorations = [];
  for (const line of lines) {
    const i = entry.info.get(line);
    let text;
    if (mode === "cycles") {
      if (!i.cycles) continue;
      text = i.cycles;
    } else {
      const bytes = Array.from(i.bytes.subarray(0, 6), (b) => hex(b, 2)).join(" ") + (i.bytes.length > 6 ? " …" : "");
      text = `${hex(i.address, width)}  ${bytes}${i.cycles ? `  ⏱ ${i.cycles}` : ""}`;
    }
    const { range, text: source } = editor.document.lineAt(line - 1);
    const margin = `0 0 0 ${column - widthOf(source)}ch`;
    decorations.push({ range: new vscode.Range(range.end, range.end), renderOptions: { after: { contentText: text, margin } } });
  }
  editor.setDecorations(lineDecoration, decorations);
}

/** The cycles of the selected lines (or the cursor's line) in the status bar. */
function updateStatus() {
  const e = vscode.window.activeTextEditor;
  const entry = e && isNecro(e.document) && lineInfos.get(norm(e.document.fileName));
  if (!entry) { status.hide(); return; }
  const s = e.selection;
  const a = s.start.line + 1;
  const b = s.end.line + 1 - (s.end.character === 0 && s.end.line > s.start.line ? 1 : 0);
  const text = core.cyclesOf(entry.info, a, b);
  if (!text) { status.hide(); return; }
  status.text = `$(watch) ${a === b ? "" : `lines ${a}-${b}: `}${text}`;
  status.tooltip = "Cycles of the selected lines (variable terms such as a page crossing are kept)";
  status.show();
}

// ------------------------------------------------------------------------------ Ghoul's assembly

/** The read-only view of the assembly a Ghoul program is compiled to: its text follows the source as it
 *  is checked, and the lines of the source line at the cursor, or the one the debugger is at, are tinted. */
const assembly = {
  /** the view's URI (as text) -> { text, target, lines: Map(normalised file, line -> [asm lines]) } */
  shown: new Map(),
  changed: new vscode.EventEmitter(),

  uri: (main) => vscode.Uri.file(core.assemblyName(main)).with({ scheme: ASSEMBLY }),

  /** A check or a build of a Ghoul program: a program with errors keeps the assembly it last gave. */
  update(plan, result) {
    if (result.asm === undefined) return;
    const uri = this.uri(plan.main), lines = new Map();
    for (const e of result.ok ? result.listing : []) {
      if (!e.length || !e.originFile) continue;
      const key = `${norm(e.originFile)}:${e.originLine}`;
      lines.set(key, [...(lines.get(key) ?? []), e.line]);
    }
    const before = this.shown.get(uri.toString());
    this.shown.set(uri.toString(), { text: result.asm, target: plan.target, main: norm(plan.main), lines });
    if (before?.text !== result.asm) this.changed.fire(uri);
  },

  provideTextDocumentContent(uri) {
    return assembly.shown.get(uri.toString())?.text ?? "; nothing to show yet: the program has errors\n";
  },

  async show() {
    const document = documentToBuild();
    const plan = document && buildPlan(document);
    if (!plan || !core.isGhoul(plan.main)) return vscode.window.showWarningMessage("necroassembler: open a Ghoul program to see its assembly");
    const uri = this.uri(plan.main);
    if (!this.shown.has(uri.toString())) {
      const a = assembleFor(document);
      if (a) report(a.plan, a.result);
    }
    const doc = await vscode.workspace.openTextDocument(uri);
    const language = plan.target && core.assemblyLanguage(plan.target);
    if (language) await vscode.languages.setTextDocumentLanguage(doc, language);
    await vscode.window.showTextDocument(doc, { viewColumn: vscode.ViewColumn.Beside, preserveFocus: true, preview: false });
    this.follow(vscode.window.activeTextEditor);
  },

  /** Tints `lines` (from 1) in the views of `uri`, and brings the first into sight. */
  tint(uri, lines) {
    for (const e of vscode.window.visibleTextEditors) {
      if (e.document.uri.toString() !== uri) continue;
      const ranges = lines.filter((l) => l <= e.document.lineCount).map((l) => e.document.lineAt(l - 1).range);
      e.setDecorations(assemblyDecoration, ranges);
      if (ranges.length) e.revealRange(ranges[0], vscode.TextEditorRevealType.InCenterIfOutsideViewport);
    }
  },

  /** The cursor moved in a Ghoul source: the assembly of its line, unless the debugger shows its own. */
  follow(editor) {
    if (this.debugging || !editor || !isNecro(editor.document) || !core.isGhoul(editor.document.fileName)) return;
    const key = `${norm(editor.document.fileName)}:${editor.selection.active.line + 1}`;
    for (const [uri, { lines }] of this.shown) if (lines.has(key)) this.tint(uri, lines.get(key));
  },

  /** The debugger is at line `line` of the assembly of `main`; with no `main`, it is over. */
  at(main, line) {
    this.debugging = !!main;
    if (main) this.tint(this.uri(main).toString(), line ? [line] : []);
    else this.follow(vscode.window.activeTextEditor);
  },
};

// ------------------------------------------------------------------------------ hover help

const headingId = (text) => text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
const cellsOf = (line) => line.split(/(?<!\\)\|/).slice(1, -1).map((c) => c.trim());
const isSeparator = (line) => /^\|\s*:?-/.test(line);

/** A reference document as table rows: {cells (as findRow wants them), line, table} and its tables. */
function loadDoc(name) {
  if (docs.has(name)) return docs.get(name);
  const lines = fs.readFileSync(path.join(LIB, "reference", name + ".md"), "utf8").split(/\r?\n/);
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

function provideHover(document, position) {
  const range = document.getWordRangeAtPosition(position, /[\w.]+/);
  if (!range) return null;
  const word = document.getText(range).replace(/^\.+|\.+$/g, "");
  if (!word || /^\d/.test(word)) return null;
  const target = core.targetFor(document.fileName, document.languageId, config(document.uri).get("target"));
  const where = target && index.targets[target];
  if (!where) return null;
  // in Ghoul, only the machine's registers and what an `asm` block has: its own words aren't there
  if (core.isGhoul(document.fileName) && !["hardware", "mnemonic"].includes(core.ghoulTokenAt(document.getText(), target, position.line, position.character))) return null;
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

// ------------------------------------------------------------------------------ activation

async function activate(context) {
  core = await import(pathToFileURL(path.join(__dirname, "src", "core.mjs")).href);
  refsearch = await import(pathToFileURL(path.join(LIB, "refsearch.js")).href);
  index = JSON.parse(fs.readFileSync(path.join(LIB, "index.json"), "utf8"));

  diagnostics = vscode.languages.createDiagnosticCollection("necro");
  output = vscode.window.createOutputChannel("necroassembler");
  status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 100);
  lineDecoration = vscode.window.createTextEditorDecorationType({
    after: { color: new vscode.ThemeColor("editorCodeLens.foreground"), fontStyle: "normal" },
    rangeBehavior: vscode.DecorationRangeBehavior.ClosedClosed,
  });
  assemblyDecoration = vscode.window.createTextEditorDecorationType({ isWholeLine: true, backgroundColor: new vscode.ThemeColor("editor.rangeHighlightBackground") });
  output.appendLine(`necroassembler ${core.version} (WebAssembly)`);

  const selector = [...Object.keys(core.languages), core.GHOUL].flatMap((language) => [{ language, scheme: "file" }, { language, scheme: "untitled" }]);
  const sub = (...d) => context.subscriptions.push(...d);
  sub(diagnostics, output, status, lineDecoration, assemblyDecoration, assembly.changed);
  sub(vscode.workspace.registerTextDocumentContentProvider(ASSEMBLY, { onDidChange: assembly.changed.event, provideTextDocumentContent: assembly.provideTextDocumentContent }));
  sub(vscode.commands.registerCommand("necro.showAssembly", () => assembly.show()));
  sub(vscode.languages.registerHoverProvider(selector, { provideHover }));
  sub(vscode.tasks.registerTaskProvider("necro", new TaskProvider()));
  sub(vscode.commands.registerCommand("necro.build", buildCommand));
  sub(vscode.commands.registerCommand("necro.run", runCommand));
  sub(vscode.commands.registerCommand("necro.toggleLineInfo", () => {
    const cfg = config();
    const next = { full: "cycles", cycles: "off", off: "full" }[cfg.get("lineInfo")] || "full";
    cfg.update("lineInfo", next, vscode.ConfigurationTarget.Global);
    vscode.window.setStatusBarMessage(`necro: line information ${next}`, 2000);
  }));
  sub(vscode.workspace.onDidOpenTextDocument(checkSoon));
  sub(vscode.workspace.onDidChangeTextDocument((e) => checkSoon(e.document)));
  sub(vscode.workspace.onDidCloseTextDocument((d) => { if (!config(d.uri).get("mainFile")) diagnostics.delete(d.uri); }));
  sub(vscode.window.onDidChangeVisibleTextEditors(refreshEditors));
  sub(vscode.window.onDidChangeTextEditorSelection((e) => { updateStatus(); assembly.follow(e.textEditor); }));
  sub(vscode.window.onDidChangeActiveTextEditor(updateStatus));
  sub(vscode.workspace.onDidChangeConfiguration((e) => {
    if (!e.affectsConfiguration("necro")) return;
    vscode.workspace.textDocuments.forEach(checkSoon);
    refreshEditors();
  }));
  vscode.workspace.textDocuments.forEach(checkSoon);
  require("./debug").activate(context, { build, buildPlan, documentToBuild, includePathsOf, targetHint, isGhoul: core.isGhoul, assemblyAt: (main, line) => assembly.at(main, line) });
}

module.exports = { activate, deactivate() {} };
