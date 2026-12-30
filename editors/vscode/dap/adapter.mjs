// The Debug Adapter Protocol in front of a debugging engine (see client.mjs). It imports neither
// VS Code nor the WASM: VS Code runs it in the extension (debug.js), other IDEs over stdio
// (necro-dap.mjs). Launch is held back until configurationDone, so the breakpoints set in between
// are in place before the program runs.

const THREAD = 1;
/** The sourceReference of the assembly a Ghoul program was compiled to, which is in no file. */
const ASSEMBLY = 1;
const COMMANDS = new Set(["initialize", "launch", "configurationDone", "setBreakpoints", "setExceptionBreakpoints", "threads", "stackTrace", "scopes", "variables", "continue", "pause", "next", "stepIn", "stepOut", "stepBack", "reverseContinue", "readMemory", "evaluate", "source", "disconnect", "terminate"]);

export class Adapter {
  /** `description`: the machine's, known before launch (the Breakpoints view's filters); `error`:
   *  why there is none (a target the debugger does not describe), which launch answers with. */
  constructor({ client, send, description = null, error = null }) {
    this.client = client;
    this.sendRaw = send;
    this.description = description;
    this.error = error;
    /** The launch's target, as the engine resolved it (the lanes and the pad are its). */
    this.target = null;
    this.seq = 1;
    // resolves once launch has loaded the program (or failed): breakpoints wait for it, since
    // VS Code may send them before the launch request
    this.loaded = new Promise((r) => (this.markLoaded = r));
    this.configured = new Promise((r) => (this.configure = r)); // configurationDone
    this.stopOnEntry = true;
    /** After disconnect, terminate or the engine's own end: nothing more is sent. */
    this.closed = false;
    client.onEvent((event, body) => this._engineEvent(event, body));
  }

  _send(m) { this.sendRaw({ seq: this.seq++, ...m }); }
  _event(event, body) { this._send({ type: "event", event, body }); }

  _engineEvent(event, body) {
    if (this.closed) return;
    if (event === "stopped") this._event("stopped", { reason: body.reason, description: body.text, text: body.text, threadId: THREAD, allThreadsStopped: true });
    else if (event === "status") this._event("necro/status", body);
    else if (event === "output") this._event("output", { category: "console", output: body.text });
    else if (event === "terminated") { this._event("terminated", {}); this.closed = true; }
  }

  // runs an engine call that may stop the program; a failure is reported as an exception stop
  _go(method, params) {
    Promise.resolve().then(() => this.client.call(method, params)).catch((e) => {
      if (this.closed) return;
      const text = String(e && e.message ? e.message : e);
      this._event("output", { category: "stderr", output: text + "\n" });
      this._event("stopped", { reason: "exception", description: text, text, threadId: THREAD, allThreadsStopped: true });
    });
  }

  _filters(d) {
    // a description without breakpoints has no filters; launch says what it lacks
    return (d && Array.isArray(d.breakpoints) ? d.breakpoints : []).map((b) => ({ filter: b.id, label: b.label, default: !!b.default, ...(b.condition ? { supportsCondition: true, conditionDescription: b.condition } : {}) }));
  }

  async handle(req) {
    const respond = (body, error) => this._send({ type: "response", request_seq: req.seq, command: req.command, success: !error, ...(error ? { message: error } : {}), body });
    try {
      if (!COMMANDS.has(req.command)) return respond(undefined, `unsupported request ${req.command}`);
      const ctx = {}; // ctx.after runs once the response is out: clients expect it before any stop
      respond(await this["_" + req.command](req.arguments || {}, ctx));
      if (ctx.after) ctx.after();
    } catch (e) {
      respond(undefined, String(e && e.message ? e.message : e));
    }
  }

  async _initialize() {
    setImmediate(() => this._event("initialized"));
    return {
      supportsConfigurationDoneRequest: true,
      supportsStepBack: true,
      supportsSteppingGranularity: true,
      supportsReadMemoryRequest: true,
      supportsEvaluateForHovers: true,
      supportsExceptionFilterOptions: true,
      exceptionBreakpointFilters: this.description ? this._filters(this.description) : [],
    };
  }

  async _launch(args, ctx) {
    this.stopOnEntry = args.stopOnEntry !== false;
    // load stopped at the entry; the run starts after configurationDone
    let description;
    try {
      if (this.error) throw new Error(this.error);
      let target;
      ({ description, target } = await this.client.call("launch", { ...args, stopOnEntry: true, quietEntry: true }));
      this.target = target ?? null;
    } finally {
      this.markLoaded();
    }
    if (!this.description) {
      this.description = description;
      this._event("capabilities", { capabilities: { exceptionBreakpointFilters: this._filters(description) } });
    }
    await this.configured;
    await new Promise((r) => setImmediate(r)); // let the configurationDone response go first
    ctx.after = () => {
      if (this.stopOnEntry) this._event("stopped", { reason: "entry", threadId: THREAD, allThreadsStopped: true });
      else this._go("continue");
    };
  }

  async _configurationDone() {
    this.configure();
  }

  async _setBreakpoints({ source, breakpoints = [] }) {
    await this.loaded;
    const r = await this.client.call("setBreakpoints", { file: source.path, lines: breakpoints.map((b) => b.line) });
    return { breakpoints: r.map((b) => ({ verified: b.verified, line: b.line, message: b.message, source })) };
  }

  async _setExceptionBreakpoints({ filters = [], filterOptions = [] }) {
    await this.loaded;
    const ids = [...new Set([...filters, ...filterOptions.map((o) => o.filterId)])];
    const conditions = Object.fromEntries(filterOptions.filter((o) => o.condition).map((o) => [o.filterId, o.condition]));
    const r = await this.client.call("setFilters", { filters: ids, conditions });
    return { breakpoints: r };
  }

  async _threads() { return { threads: [{ id: THREAD, name: "CPU" }] }; }

  async _stackTrace() {
    const frames = await this.client.call("frames");
    return {
      stackFrames: frames.map((f) => ({
        id: f.id,
        name: f.name,
        line: f.line || 0,
        column: f.line ? 1 : 0,
        ...(f.file ? { source: { path: f.file, name: f.file.split(/[\\/]/).pop(), ...(f.generated ? { sourceReference: ASSEMBLY } : {}) } } : { presentationHint: "subtle" }),
        instructionPointerReference: (f.pc >>> 0).toString(16).toUpperCase().padStart(8, "0"),
      })),
      totalFrames: frames.length,
    };
  }

  async _source({ sourceReference }) {
    const asm = sourceReference === ASSEMBLY ? await this.client.call("assembly") : null;
    if (!asm) throw new Error("no such source");
    return { content: asm.text, mimeType: "text/x-asm" };
  }

  async _scopes() {
    const scopes = await this.client.call("scopes");
    return { scopes: scopes.map((s) => ({ name: s.name, variablesReference: s.ref, expensive: false })) };
  }

  async _variables({ variablesReference }) {
    const vars = await this.client.call("variables", { ref: variablesReference });
    return { variables: vars.map((v) => ({ name: v.name, value: v.value, variablesReference: v.ref, ...(v.memoryReference ? { memoryReference: v.memoryReference } : {}) })) };
  }

  async _continue(_a, ctx) { ctx.after = () => this._go("continue"); return { allThreadsContinued: true }; }
  async _pause() { await this.client.call("pause"); }
  // the granularity matters in a Ghoul program: "instruction", or by line
  async _next({ granularity }, ctx) { ctx.after = () => this._go("next", { granularity }); }
  async _stepIn({ granularity }, ctx) { ctx.after = () => this._go("stepIn", { granularity }); }
  async _stepOut(_a, ctx) { ctx.after = () => this._go("stepOut"); }
  async _stepBack(_a, ctx) { ctx.after = () => this._go("stepBack"); }
  async _reverseContinue(_a, ctx) { ctx.after = () => this._go("reverseContinue"); }

  async _readMemory({ memoryReference, offset = 0, count }) {
    const address = (parseInt(memoryReference, 16) + offset) >>> 0;
    const bytes = await this.client.call("readMemory", { address, count });
    return { address: address.toString(16).toUpperCase().padStart(8, "0"), data: Buffer.from(bytes).toString("base64") };
  }

  async _evaluate({ expression }) {
    const r = await this.client.call("evaluate", { expression });
    if (!r) throw new Error(`not a symbol: ${expression}`);
    return { result: r.result, variablesReference: 0, memoryReference: r.memoryReference };
  }

  async _disconnect() { this.closed = true; this.client.close(); }
  async _terminate() { this.client.close(); this._event("terminated", {}); this.closed = true; }
}
