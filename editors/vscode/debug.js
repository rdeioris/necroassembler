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

  // F5 with no launch.json: debug the file being edited (or necro.mainFile), built first so its
  // problems show in Problems and a failed build doesn't launch
  context.subscriptions.push(vscode.debug.registerDebugConfigurationProvider("necro", {
    resolveDebugConfiguration(folder, config) {
      const document = ext.documentToBuild();
      if (!config.type && !config.request) {
        if (!document) return vscode.window.showWarningMessage("necroassembler: open a source file to debug").then(() => undefined);
        config = { type: "necro", request: "launch", name: "Debug with necro-vm", program: "${file}", stopOnEntry: true };
      }
      // the program is the file being edited: take its build's main file, target and settings
      if (document && (!config.program || config.program === "${file}")) {
        const plan = ext.buildPlan(document);
        config.program = plan.main;
        config.target = config.target || plan.target;
        config.languageId = plan.languageId;
        config.includePaths = (plan.cfg.get("includePaths") || []).map((p) => path.resolve(plan.folder, p));
        config.defines = plan.cfg.get("defines") || {};
        if (!ext.build(document)) {
          vscode.window.showErrorMessage("necroassembler: the build failed (see Problems)");
          return undefined;
        }
      }
      return config;
    },
  }));

  context.subscriptions.push(vscode.debug.registerDebugAdapterDescriptorFactory("necro", {
    async createDebugAdapterDescriptor(session) {
      const [{ Adapter }, { connectWorker }] = await Promise.all([dap("adapter.mjs"), dap("client.mjs")]);
      const worker = new Worker(path.join(__dirname, "dap", "worker.mjs"));
      const client = connectWorker(worker);
      const emitter = new vscode.EventEmitter();
      const adapter = new Adapter({ client, send: (m) => emitter.fire(m) });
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
    status.text = `$(debug) cycle ${fmt(s.cycle)} · frame ${s.frame} · line ${s.line} · +${fmt(s.delta)}`;
    status.tooltip = "necro-vm: the cycle, video frame and scanline at the cursor, and the cycles since the last stop";
    status.show();
  }));
  context.subscriptions.push(vscode.debug.onDidTerminateDebugSession((s) => s.type === "necro" && status.hide()));
}

module.exports = { activate };
