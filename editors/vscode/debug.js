// Debugging in VS Code with the necro-vm: the "necro" debug type, F5 without a launch.json, the
// adapter of dap/adapter.mjs run in process, its engine in a worker thread (a long run never
// freezes the editor), the cycle count in the status bar and the Machine panel beside the editor
// (panel/: its page, its script and the relay to the engine). Everything but this file is
// VS Code-free: see docs/superpowers/specs/2026-12-08-vscode-debugger-design.md.

const vscode = require("vscode");
const path = require("path");
const fs = require("fs");
const crypto = require("crypto");
const { Worker } = require("worker_threads");
const { pathToFileURL } = require("url");

const fmt = (n) => Number(n).toLocaleString("en-US");

function activate(context, ext) {
  const status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 50);
  context.subscriptions.push(status);
  const dap = (f) => import(pathToFileURL(path.join(__dirname, "dap", f)).href);

  // F5 with no launch.json debugs the file being edited, and "${file}" means that file's build
  // (necro.mainFile); the build itself is in the second step, for any program
  const provider = {
    resolveDebugConfiguration(folder, config) {
      const document = ext.documentToBuild();
      if (!config.type && !config.request) {
        if (!document) return vscode.window.showWarningMessage("necroassembler: open a source file to debug").then(() => undefined);
        config = { type: "necro", request: "launch", name: "Debug with necro-vm", program: "${file}", stopOnEntry: true };
      }
      if (document && (!config.program || config.program === "${file}")) config.program = ext.buildPlan(document).main;
      return config;
    },

    // the program, whoever named it, is built first: its problems show in Problems, a failed build
    // doesn't launch, and the target and the folder's settings (includes, defines) apply
    async resolveDebugConfigurationWithSubstitutedVariables(folder, config) {
      if (!config.program) return config; // the adapter's launch says so
      let document;
      try {
        document = await vscode.workspace.openTextDocument(config.program);
      } catch {
        vscode.window.showErrorMessage(`necroassembler: cannot open ${config.program}`);
        return undefined;
      }
      const plan = ext.buildPlan(document);
      if (!plan.target && !config.target) {
        vscode.window.showErrorMessage(`necroassembler: no target for ${config.program} (${ext.targetHint(config.program)})`);
        return undefined;
      }
      config.target = config.target || plan.target;
      config.languageId = config.languageId || plan.languageId;
      if (!config.includePaths) config.includePaths = ext.includePathsOf(plan);
      if (!config.defines) config.defines = plan.cfg.get("defines") || {};
      if (!ext.build(document)) {
        vscode.window.showErrorMessage("necroassembler: the build failed (see Problems)");
        return undefined;
      }
      return config;
    },
  };
  context.subscriptions.push(vscode.debug.registerDebugConfigurationProvider("necro", provider));

  // The Machine panel (panel/): one per session, beside the editor. `sessions` maps a live necro
  // session's id to its relay (panel/relay.mjs), which watches the adapter's traffic, and its
  // panel. A panel is { webview panel, entry }: `entry` is the session it shows, and changes when
  // a new session takes over a panel whose session ended (kept, dimmed, in `ended`).
  const sessions = new Map();
  const ended = new Set();
  const views = vscode.Uri.joinPath(context.extensionUri, "lib", "views");

  /** Shows `entry`'s session in `p`; `ready`: the panel's script already listens. */
  function bind(p, entry, ready) {
    p.entry = entry;
    entry.panel = p;
    entry.relay.attach((m) => p.panel.webview.postMessage(m), { ready });
  }

  function showMachine(session = vscode.debug.activeDebugSession, preserveFocus = false) {
    const entry = session && sessions.get(session.id);
    if (!entry) return vscode.window.showWarningMessage("necroassembler: start a necro debug session to see its machine");
    if (entry.panel) return entry.panel.panel.reveal(undefined, preserveFocus);
    const panel = vscode.window.createWebviewPanel("necroMachine", "Machine", { viewColumn: vscode.ViewColumn.Beside, preserveFocus },
      { enableScripts: true, retainContextWhenHidden: true, localResourceRoots: [views] });
    const { webview } = panel;
    const p = { panel, entry: null };
    bind(p, entry, false);
    webview.onDidReceiveMessage((m) => p.entry.relay.message(m));
    panel.onDidDispose(() => {
      ended.delete(p);
      if (p.entry.panel === p) p.entry.panel = null;
      p.entry.relay.detach();
    });
    try {
      const template = fs.readFileSync(path.join(context.extensionPath, "panel", "machine.html"), "utf8");
      webview.html = entry.fillTemplate(template, {
        cspSource: webview.cspSource,
        nonce: crypto.randomBytes(16).toString("hex"),
        baseHref: webview.asWebviewUri(views).toString().replace(/\/?$/, "/"),
        machineJs: webview.asWebviewUri(vscode.Uri.joinPath(views, "machine.js")).toString(),
      });
    } catch (e) {
      vscode.window.showErrorMessage(`necroassembler: cannot show the machine: ${e.message}`);
    }
  }
  context.subscriptions.push(vscode.commands.registerCommand("necro.showMachine", () => showMachine()));
  // a Ghoul program steps by its lines: this is one instruction of what a line became
  context.subscriptions.push(vscode.commands.registerCommand("necro.stepInstruction", () => {
    const session = vscode.debug.activeDebugSession;
    if (session?.type === "necro") return session.customRequest("stepIn", { threadId: 1, granularity: "instruction" });
  }));

  context.subscriptions.push(vscode.debug.registerDebugAdapterDescriptorFactory("necro", {
    async createDebugAdapterDescriptor(session) {
      const [{ Adapter }, { connectWorker }, { MachineRelay, fillTemplate }] = await Promise.all([dap("adapter.mjs"), dap("client.mjs"),
        import(pathToFileURL(path.join(__dirname, "panel", "relay.mjs")).href)]);
      const worker = new Worker(path.join(__dirname, "dap", "worker.mjs"));
      const client = connectWorker(worker);
      const emitter = new vscode.EventEmitter();
      // the machine's description (the exception filters of the Breakpoints view) is known
      // before launch; for a target the debugger does not describe, launch answers with why
      let description = null, error = null;
      try {
        const [{ necro }, { describeTarget }] = await Promise.all([import(pathToFileURL(path.join(__dirname, "src", "core.mjs")).href), dap("session.mjs")]);
        description = describeTarget(necro, session.configuration.target);
      } catch (e) {
        error = e && e.message ? e.message : String(e);
      }
      // the relay sees every message after VS Code does: a stop is in the Call Stack as the panel follows
      let adapter = null;
      const relay = new MachineRelay({
        client,
        description: () => adapter.description,
        target: () => adapter.target,
        onError: (e) => vscode.window.showErrorMessage(`necroassembler: ${e && e.message ? e.message : e}`),
      });
      adapter = new Adapter({ client, send: (m) => { emitter.fire(m); relay.sent(m); }, description, error });
      if (sessions.has(session.id)) endSession(session.id); // a new adapter for a known session: the old one is over
      const entry = { relay, panel: null, fillTemplate };
      sessions.set(session.id, entry);
      // the panel of an ended session (a restart's, or the last run's) shows this one, undimmed
      const reuse = [...ended].pop();
      if (reuse) {
        ended.delete(reuse);
        reuse.entry.relay.detach();
        bind(reuse, entry, true);
        reuse.panel.reveal(undefined, true);
      } else if (vscode.workspace.getConfiguration("necro.debug", session.workspaceFolder).get("showMachine", true)) {
        setImmediate(() => sessions.has(session.id) && showMachine(session, true));
      }
      return new vscode.DebugAdapterInlineImplementation({
        onDidSendMessage: emitter.event,
        handleMessage: (m) => {
          relay.request(m);
          return adapter.handle(m);
        },
        dispose: () => client.close(),
      });
    },
  }));

  context.subscriptions.push(vscode.debug.onDidReceiveDebugSessionCustomEvent((e) => {
    if (e.session.type !== "necro" || e.event !== "necro/status") return;
    const s = e.body;
    status.text = `$(debug) cycle ${fmt(s.cycle)} · frame ${s.frame} · line ${s.line} · ${s.delta < 0 ? "-" : "+"}${fmt(Math.abs(s.delta))}`;
    status.tooltip = "necro-vm: the cycle, video frame and scanline at the cursor, and the cycles since the last stop";
    status.show();
    if (ext.isGhoul(e.session.configuration.program || "")) ext.assemblyAt(e.session.configuration.program, s.asmLine);
  }));
  context.subscriptions.push(vscode.debug.onDidTerminateDebugSession((s) => {
    if (s.type !== "necro") return;
    status.hide();
    if (ext.isGhoul(s.configuration.program || "")) ext.assemblyAt(null);
    endSession(s.id);
  }));

  /** The session is over: its panel stays, dimmed, until it is closed or the next session takes it. */
  function endSession(id) {
    const entry = sessions.get(id);
    if (!entry) return;
    entry.relay.end();
    if (entry.panel) ended.add(entry.panel);
    sessions.delete(id);
  }
}

module.exports = { activate };
