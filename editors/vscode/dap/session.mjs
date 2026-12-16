// The debugging engine: the WASM Debugger behind source lines, breakpoints, stepping, frames,
// variables and memory. It knows nothing of VS Code or of the Debug Adapter Protocol, and nothing
// of any machine beyond the description the VM gives (Debugger.describe): see
// docs/superpowers/specs/2026-12-08-vscode-debugger-design.md.

const norm = (p) => String(p).replace(/\\/g, "/").toLowerCase();
const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");
/** The most instructions one Step Over runs before giving up and stopping. */
const STEP_LIMIT = 100_000;
const tick = () => new Promise((r) => setImmediate(r));

export class Session {
  constructor({ necro, prepare, emit }) {
    this.necro = necro;
    this.prepare = prepare;
    this.emit = emit;
    this.d = null;
    this.desc = null;
    this.symbols = {};
    /** normalised file -> Map(line -> first address) */
    this.code = new Map();
    this.sourceBps = new Map(); // normalised file -> ["pc:..."]
    this.filterBps = [];
    /** Breakpoints of the run in flight (Step Over's return address, the sideload), kept across _apply. */
    this.temp = [];
    /** While set, only `temp` is armed: the launch's run to the sideload hears nothing else. */
    this.isolate = false;
    this.paused = false;
    /** The promise of the run loop in flight, if any; and whether a seek is pausing it. */
    this.running = null;
    this.seeking = false;
    this.lastStop = 0;
    this.refs = [];
  }

  call(method, params) {
    if (typeof this[method] !== "function" || method === "call" || method.startsWith("_")) throw new Error(`no method ${method}`);
    return this[method](params);
  }

  async launch(args) {
    const p = this.prepare(args);
    this.desc = JSON.parse(this.necro.Debugger.describe(p.target));
    // the addresses the CPU sees (an Amiga hunk's are relative to the hunk until it is loaded)
    const listing = this.necro.Debugger.listing(p.target, p.exe, p.listing);
    this.d = this.necro.Debugger.load(p.target, p.exe, listing, p.bios ? { bios: p.bios } : {});
    this.symbols = p.symbols || {};
    for (const e of listing) {
      if (!e.length) continue;
      const f = norm(e.file);
      if (!this.code.has(f)) this.code.set(f, new Map());
      const lines = this.code.get(f);
      if (!lines.has(e.line)) lines.set(e.line, e.address >>> 0);
    }
    this.filterBps = this.desc.breakpoints.filter((b) => b.default).map((b) => b.id);
    this._apply();
    // quietEntry: the adapter reports the entry stop itself, once configurationDone has come
    const entry = () => {
      if (!args.quietEntry) return this._stopped("entry");
      this.lastStop = this.status().cycle;
      this.emit("status", this.status());
    };
    if (p.bios && args.stopOnEntry !== false && !this.desc.entry) {
      entry(); // no breakpoint marks the entry: the load itself is the entry
    } else if (p.bios && args.stopOnEntry !== false) {
      this.temp = [this.desc.entry];
      this.isolate = true;
      this._apply();
      let stop;
      try { stop = await this._run(); } finally { this.temp = []; this.isolate = false; this._apply(); }
      if (stop.kind === "breakpoint") entry();
      else this._reportStop(stop);
    } else if (args.stopOnEntry !== false) {
      entry();
    } else {
      this.continue().catch((e) => {
        const text = String((e && e.message) || e);
        this.emit("output", { text: text + "\n" });
        this._stopped("exception", text);
      });
    }
    return { description: this.desc };
  }

  // ---------------------------------------------------------------- breakpoints

  setBreakpoints({ file, lines }) {
    const code = this.code.get(norm(file)) || new Map();
    const last = Math.max(0, ...code.keys());
    const out = [], list = [];
    for (const line of lines) {
      let l = line;
      while (l <= last && !code.has(l)) l++;
      if (!code.has(l)) { out.push({ line, verified: false, message: "no code on or after this line" }); continue; }
      out.push({ line: l, verified: true });
      list.push("pc:" + hex8(code.get(l)));
    }
    this.sourceBps.set(norm(file), list);
    this._apply();
    return out;
  }

  setFilters({ filters, conditions = {} }) {
    const ok = [], out = [];
    for (const id of filters) {
      const def = this.desc.breakpoints.find((b) => b.id === id);
      const spec = def && def.condition ? (conditions[id] ? `${id}:${String(conditions[id]).trim()}` : null) : id;
      if (!def || !spec) { out.push({ verified: false, message: def ? `needs a condition: ${def.condition}` : `unknown filter ${id}` }); continue; }
      try { this.d.set_breakpoints([spec]); ok.push(spec); out.push({ verified: true }); }
      catch (e) { out.push({ verified: false, message: String(e) }); }
    }
    this.filterBps = ok;
    this._apply();
    return out;
  }

  /** The VM's breakpoints: the gutter's, the filters', and the temporary ones of the run in flight. */
  _apply() {
    if (!this.d) return;
    this.d.set_breakpoints(this.isolate ? [...this.temp] : [...[...this.sourceBps.values()].flat(), ...this.filterBps, ...this.temp]);
  }

  // ---------------------------------------------------------------- running and stepping

  async continue() {
    await this._runUntilStop();
  }

  pause() {
    this.paused = true;
  }

  /** Goes to a cycle (from a timeline click): a stop the debugger's views follow. A run or Step Over
   *  in flight is paused first and ends silently (`seeking`); the seek's "goto" is then the only stop.
   *  That relies on the run's own continuation (continue's, _runTo's) on the `running` promise
   *  running before this one's, as it registered first: it sees `seeking` still set. */
  async seek({ cycle }) {
    if (this.running) {
      this.seeking = true;
      this.paused = true;
      try { await this.running; } finally { this.seeking = false; }
    }
    this.d.seek(Math.max(0, Math.floor(cycle)));
    this._stopped("goto");
  }

  setButtons({ buttons }) {
    this.d.set_buttons(buttons >>> 0);
  }

  audio({ from, to }) {
    return this.d.audio(from, to);
  }

  lanes() {
    return this.necro.Debugger.lanes(this.desc.machine);
  }

  /** What a panel draws: the state, the memories of the views asked for, and a timeline window. */
  snapshot({ views = [], timeline = null } = {}) {
    const state = JSON.parse(this.d.state());
    const memories = {};
    for (const v of views) {
      const m = this.desc.memories && this.desc.memories[v];
      if (m) memories[v] = this.d.memory(0, m[1], m[0]);
    }
    let tl = null;
    if (timeline) {
      const { from, to, width, lanes } = timeline;
      tl = {
        from, to,
        events: JSON.parse(this.d.events(from, Math.min(to, state.frontier), lanes, Math.max(1, width))),
        peaks: this.d.audio_peaks(from, to, Math.max(1, width)),
      };
    }
    return { state, memories, timeline: tl };
  }

  stepIn() {
    this.d.step_instr(1);
    this._stopped("step");
  }

  stepBack() {
    this.d.step_instr(-1);
    this._stopped("step");
  }

  reverseContinue() {
    const r = JSON.parse(this.d.run_back());
    if (r.stop) this._stopped(r.stop.kind === "error" ? "exception" : "breakpoint", r.stop.text);
    else this._stopped("step", "the start of the timeline");
  }

  /** Until an instruction of another line retires. The highlighted instruction has already
   *  retired, so when it is a call, its delay slot and the callee are run through at once (to
   *  its return address); a call met on the way is a new line, and stops there. */
  async next() {
    const start = this.frames()[0];
    const call = new RegExp(this.desc.step.call);
    let top = start;
    for (let n = 0; n < STEP_LIMIT; n++) {
      if (top && top.text && call.test(top.text)) {
        if (await this._runTo(top.pc + this.desc.step.returnAfter)) return;
      } else {
        this.d.step_instr(1);
      }
      top = this.frames()[0];
      if (!top || !start || top.file !== start.file || top.line !== start.line) break;
    }
    this._stopped("step");
  }

  async stepOut() {
    const state = JSON.parse(this.d.state());
    const ra = parseInt(this.desc.step.returnRegister.split(".").reduce((o, k) => o && o[k], state), 16);
    if (!(await this._runTo(ra))) this._stopped("step");
  }

  /** Runs until the instruction at `addr` retires. True if something else stopped it first
   *  (a breakpoint, an error or Pause), which is then reported. */
  async _runTo(addr) {
    const target = "pc:" + hex8(addr);
    this.temp = [target];
    this._apply();
    try {
      const stop = await this._run();
      if (this.seeking) return true; // a seek ended this step: it reports the one stop
      if (stop && stop.kind === "breakpoint" && this.frames()[0]?.pc === (addr >>> 0) && !this._userBreakAt(addr)) return false;
      if (stop) this._reportStop(stop);
      return !!stop;
    } finally {
      this.temp = [];
      this._apply();
    }
  }

  _userBreakAt(addr) {
    return [...this.sourceBps.values()].flat().includes("pc:" + hex8(addr));
  }

  /** Runs a chunk at a time until a breakpoint, an error or Pause: { kind, text? }. */
  _run() {
    this.running = this._runLoop().finally(() => (this.running = null));
    return this.running;
  }

  async _runLoop() {
    this.paused = false;
    for (;;) {
      const r = JSON.parse(this.d.run(this.desc.chunk));
      if (r.stop) return r.stop;
      this.emit("status", this.status());
      await tick();
      if (this.paused) return { kind: "pause" };
    }
  }

  async _runUntilStop() {
    this._reportStop(await this._run());
  }

  _reportStop(stop) {
    // a pause that a seek asked for is not a stop: the seek reports its own (see seek)
    if (stop.kind === "pause") { if (!this.seeking) this._stopped("pause"); }
    else if (stop.kind === "error") this._stopped("exception", stop.text);
    else this._stopped("breakpoint", stop.text);
  }

  _stopped(reason, text) {
    this.refs = [];
    const st = this.status();
    this.lastStop = st.cycle;
    this.emit("status", st);
    this.emit("stopped", text ? { reason, text } : { reason });
  }

  // ---------------------------------------------------------------- what is shown

  status() {
    const s = JSON.parse(this.d.state());
    const k = this.desc.status;
    const cycle = Number(s[k.cycle]);
    return { cycle, frame: Number(s[k.frame]), line: Number(s[k.line]), delta: cycle - this.lastStop, back: 0 };
  }

  frames() {
    const s = JSON.parse(this.d.state());
    return [...s[this.desc.frames]].reverse().map((st, id) => ({
      id,
      name: st.pc ? `${st.stage} ${st.text}` : `${st.stage} (empty)`,
      pc: st.pc ? parseInt(st.pc, 16) >>> 0 : undefined,
      text: st.text,
      file: st.file,
      line: st.line ? Number(st.line) : undefined,
      label: st.label,
    })).filter((f) => f.pc !== undefined);
  }

  scopes() {
    const s = JSON.parse(this.d.state());
    this.refs = [];
    return this.desc.scopes.map((sc) => ({ name: sc.name, ref: this._ref(sc.keys.flatMap((k) => this._members(k, s[k]))) }));
  }

  variables({ ref }) {
    return (this.refs[ref - 1] || []).map(([name, value]) => {
      if (value !== null && typeof value === "object") return { name, value: Array.isArray(value) ? `[${value.length}]` : "{…}", ref: this._ref(this._members(null, value)) };
      const v = { name, value: String(value), ref: 0 };
      if (/^[0-9A-F]{8}$/.test(v.value)) v.memoryReference = v.value;
      return v;
    });
  }

  /** An object or array spreads into its members; anything else is one member named `key`. */
  _members(key, value) {
    if (value !== null && typeof value === "object") return Array.isArray(value) ? value.map((v, i) => [String(i), v]) : Object.entries(value);
    return [[key, value]];
  }

  _ref(members) {
    this.refs.push(members);
    return this.refs.length;
  }

  readMemory({ address, count }) {
    return this.d.memory(address >>> 0, count, this.desc.memory);
  }

  evaluate({ expression }) {
    if (!Object.hasOwn(this.symbols, expression)) return null;
    const addr = this.symbols[expression] >>> 0;
    let b;
    try { b = this.readMemory({ address: addr, count: 4 }); } catch { return null; }
    const word = (b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)) >>> 0;
    return { result: `${expression} = ${hex8(addr)}: ${hex8(word)}`, memoryReference: hex8(addr) };
  }
}
