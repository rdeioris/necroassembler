// Debugging in VS Code with the necro-vm: the "necro" debug type, F5 without a launch.json, the
// adapter of dap/adapter.mjs run in process, its engine in a worker thread (a long run never
// freezes the editor), and the cycle count in the status bar. Everything but this file is
// VS Code-free: see docs/superpowers/specs/2026-12-08-vscode-debugger-design.md.

const vscode = require("vscode");
const path = require("path");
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
        vscode.window.showErrorMessage(`necroassembler: no target for ${config.program} (name it game.<target>.s or set necro.target)`);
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

  context.subscriptions.push(vscode.debug.registerDebugAdapterDescriptorFactory("necro", {
    async createDebugAdapterDescriptor(session) {
      const [{ Adapter }, { connectWorker }] = await Promise.all([dap("adapter.mjs"), dap("client.mjs")]);
      const worker = new Worker(path.join(__dirname, "dap", "worker.mjs"));
      const client = connectWorker(worker);
      const emitter = new vscode.EventEmitter();
      // the machine's description (the exception filters of the Breakpoints view) is known
      // before launch; an unknown target is left to launch to report
      let description = null;
      try {
        const { necro } = await import(pathToFileURL(path.join(__dirname, "src", "core.mjs")).href);
        description = JSON.parse(necro.Debugger.describe(session.configuration.target));
      } catch { /* launch reports it */ }
      const adapter = new Adapter({ client, send: (m) => emitter.fire(m), description });
      return new vscode.DebugAdapterInlineImplementation({
        onDidSendMessage: emitter.event,
        handleMessage: (m) => adapter.handle(m),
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
  }));
  context.subscriptions.push(vscode.debug.onDidTerminateDebugSession((s) => s.type === "necro" && status.hide()));
}

module.exports = { activate };
