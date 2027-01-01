// The debugging engine: the WASM Debugger behind source lines, breakpoints, stepping, frames,
// variables and memory. It knows nothing of VS Code or of the Debug Adapter Protocol, and nothing
// of any machine beyond the description the VM gives (Debugger.describe): see
// docs/superpowers/specs/2026-12-08-vscode-debugger-design.md. A program generated from another
// source (Ghoul) is debugged by that source's lines, the listing's origins.

import { originRuns, originAt } from "../lib/origins.js";

const norm = (p) => String(p).replace(/\\/g, "/").toLowerCase();
const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");
const hexN = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");
const hex6 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(6, "0");
/** The most instructions one Step Over runs on its line (one of several instructions: a macro, a
 *  pseudo-instruction) before it stops. */
const LINE_LIMIT = 256;
const tick = () => new Promise((r) => setImmediate(r));
/** The value at a dotted path of the state ("cpu.retired.after"), or undefined. */
const at = (o, path) => String(path).split(".").reduce((v, k) => (v === null || v === undefined ? undefined : v[k]), o);
/** A view's memories in the description: one [space, size], or a list of them. */
export const spacesOf = (m) => (!m ? [] : Array.isArray(m[0]) ? m : [m]);
/** The most cycles the entry stop is moved forward to reach the program's first instruction. */
const ENTRY_LIMIT = 10_000;
const FIRST_LINE_TURNS = 200;
/** The launch's machine options, passed to Debugger.load as they are, with the type each takes:
 *  the Master System's model, video, region and FM unit (one left out is the ROM header's), the
 *  Neo Geo's model, region and DIP switches. A machine without options ignores them; a value the
 *  machine can't have is the load's error. */
const LOAD_OPTIONS = { model: "string", video: "string", region: "string", fm: "boolean", dips: "number" };
const TYPE_NAMES = { boolean: "true or false", string: "a string", number: "a number" };
/** The most bytes one range of a ROM brings (the VM's own limit for a read). */
const RANGE_MAX = 1 << 20;

/** Debugger.load's options for a launch: the BIOS, and the machine options the launch gives. */
export function loadOptions(args, bios) {
  const o = bios ? { bios } : {};
  for (const [k, type] of Object.entries(LOAD_OPTIONS)) {
    if (args[k] === undefined || args[k] === null || args[k] === "") continue;
    if (typeof args[k] !== type) throw new Error(`launch: "${k}" must be ${TYPE_NAMES[type]}, not ${JSON.stringify(args[k])}`);
    o[k] = args[k];
  }
  return o;
}

/** The description of `target` (Debugger.describe), with what the adapter needs: the machine's
 *  name and its breakpoints. Any other target fails with a message the launch can report. */
export function describeTarget(necro, target) {
  const none = `the VS Code debugger does not describe '${target}' yet`;
  let d;
  try { d = JSON.parse(necro.Debugger.describe(target)); } catch { throw new Error(none); }
  if (!d || typeof d.machine !== "string" || !Array.isArray(d.breakpoints)) throw new Error(none);
  return d;
}

export class Session {
  constructor({ necro, prepare, emit }) {
    this.necro = necro;
    this.prepare = prepare;
    this.emit = emit;
    this.d = null;
    this.desc = null;
    /** The launch's target ("psx", "genesis", "sms"): the lanes and the pad are the target's. */
    this.target = null;
    this.symbols = {};
    /** The assembly a Ghoul program was compiled to, { name, asm, functions, starts }, or null. */
    this.generated = null;
    /** normalised file -> Map(line -> [{ address, offset }] of its first code, or of each separate run
     *  of the code a Ghoul line gave) */
    this.code = new Map();
    this.sourceBps = new Map(); // normalised file -> ["pc:..."] (or ["rom:..."], see _lineBp)
    this.filterBps = [];
    /** The Machine panel's breakpoints (its Z80 lines, its "break on" menus), by the view that set them. */
    this.panelBps = new Map();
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
    /** The typed keys' inputs ([port, value]) waiting for their chunk: one a chunk, so each
     *  reaches the machine on a cycle of its own (web/debugger.js's typeKeys). */
    this.typed = [];
  }

  /** The hex digits of an address on this machine: the description's `addressDigits` (the 6502
   *  machines' 4), 8 by default. */
  get _digits() {
    return this.desc?.addressDigits ?? 8;
  }

  call(method, params) {
    if (typeof this[method] !== "function" || method === "call" || method.startsWith("_")) throw new Error(`no method ${method}`);
    return this[method](params);
  }

  async launch(args) {
    const p = this.prepare(args);
    this.desc = describeTarget(this.necro, p.target);
    this.target = p.target;
    // the addresses the CPU sees (an Amiga hunk's are relative to the hunk until it is loaded)
    const listing = this.necro.Debugger.listing(p.target, p.exe, p.listing);
    // the BIOS (the PlayStation's), the real ROMs (the Apple II's, the C64's): stubs without them;
    // the Master System's model, video, region and fm
    try {
      this.d = this.necro.Debugger.load(p.target, p.exe, listing, { ...(p.roms || {}), ...loadOptions(args, p.bios) });
    } catch (e) {
      // the machine's own reason (the Game Gear has no PAL model...), as the launch's error
      throw new Error(String(e && e.message ? e.message : e).replace(/^(launch: )?/, "launch: "));
    }
    this.symbols = p.symbols || {};
    for (const e of listing) {
      if (!e.length || e.cpu) continue; // the lines of a `.z80` file have the Z80's addresses
      const f = norm(e.file);
      if (!this.code.has(f)) this.code.set(f, new Map());
      const lines = this.code.get(f);
      if (!lines.has(e.line)) lines.set(e.line, [{ address: e.address >>> 0, offset: e.offset >>> 0 }]);
    }
    if (p.generated) this._generated(p.generated, listing);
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
      if (this.generated) this._toFirstLine();
      else if (Array.isArray(this.desc.frames)) this._toFirstFrame();
      entry();
    } else {
      this.continue().catch((e) => {
        const text = String((e && e.message) || e);
        this.emit("output", { text: text + "\n" });
        this._stopped("exception", text);
      });
    }
    return { description: this.desc, target: this.target };
  }

  /** A Ghoul program: its lines' code, and for each line of the assembly the function it is in (the
   *  last label that isn't local) and whether a function's code starts there. */
  _generated({ name, asm }, listing) {
    const functions = [""], starts = new Set();
    let label = "", fresh = false;
    asm.split("\n").forEach((text, i) => {
      const m = /^([A-Za-z_]\w*):/.exec(text);
      if (m) [label, fresh] = [m[1], true];
      functions[i + 1] = label;
      if (fresh && /^\s+[A-Za-z]/.test(text)) { starts.add(i + 1); fresh = false; }
    });
    this.generated = { name, asm, functions, starts };
    for (const file of new Set(listing.filter((e) => e.originFile).map((e) => e.originFile))) {
      this.code.set(norm(file), originRuns(listing, file, asm));
    }
  }

  /** The generated assembly, for the lines that come from none of the program's. */
  assembly() {
    return this.generated && { name: this.generated.name, text: this.generated.asm };
  }

  /** To the first line of a Ghoul program. What comes before it takes more than one turn on the Neo Geo, whose system
   *  ROM runs for some frames before it starts a cartridge. */
  _toFirstLine() {
    for (let n = 0; n < FIRST_LINE_TURNS && !JSON.parse(this.d.step_line("", 0, this.desc.chunk)).done; n++);
  }

  /** A machine whose frames are state paths (the Mega Drive, the 6502 machines) has no
   *  instruction to show while still in its reset (the 68000 reading its vectors, the 6502's
   *  RESET sequence, a frame that is a `sequence`): the entry stop moves on to the first one.
   *  The PlayStation's (a pipeline) stays at cycle 0. */
  _toFirstFrame() {
    for (let n = 0; n < ENTRY_LIMIT && !this.frames().some((f) => !f.sequence); n++) this.d.step_cycle(1);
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
      list.push(...code.get(l).map((e) => this._lineBp(e)));
    }
    this.sourceBps.set(norm(file), list);
    this._apply();
    return out;
  }

  /** The VM breakpoint on some code of a line (`{ address, offset }`): `pc:` and its address, or,
   *  when the description says `"lineBreak": "rom"` (banked code: one address, different code per
   *  bank), `rom:` and its offset in the output, in at least 6 hex digits (a 16 MiB cartridge's),
   *  unless the code runs at or above `lineBreakRomBelow` (the Master System's RAM) or in the range
   *  `lineBreakRam` ([first, end], the Neo Geo's): `pc:` there. */
  _lineBp({ address, offset }) {
    const { lineBreak, lineBreakRomBelow: below, lineBreakRam: ram } = this.desc;
    const at = address >>> 0;
    const rom = lineBreak === "rom" && !(below !== undefined && at >= below) && !(ram && at >= ram[0] && at < ram[1]);
    return rom ? "rom:" + hex6(offset) : "pc:" + hex8(address);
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

  /** The Machine panel's breakpoints for `owner` (a view) replace those it set before; an empty
   *  list takes them away, and no owner takes every view's (the panel closed). */
  setPanelBreakpoints({ owner = null, list = [] } = {}) {
    if (owner === null || owner === undefined) this.panelBps.clear();
    else if (list.length) {
      try {
        this.d.set_breakpoints(list); // a bad one fails here, before it is kept
      } finally {
        this._apply();
      }
      this.panelBps.set(owner, [...list]);
    } else this.panelBps.delete(owner);
    this._apply();
  }

  /** The VM's breakpoints: the gutter's, the filters', the panel's, and the temporary ones of the run in flight. */
  _apply() {
    if (!this.d) return;
    this.d.set_breakpoints(this.isolate ? [...this.temp]
      : [...[...this.sourceBps.values()].flat(), ...this.filterBps, ...[...this.panelBps.values()].flat(), ...this.temp]);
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

  /** The pad's buttons from the cursor on: `buttons`, port 0's mask, or `ports`, [[port, value]]
   *  for a machine whose pads and buttons reach it on several input ports (web/pad.js's portsOf:
   *  the Master System's pad 1, pad 2 and console buttons). */
  setButtons({ buttons, ports }) {
    if (Array.isArray(ports)) for (const [port, value] of ports) this.d.input(port >>> 0, value >>> 0);
    else this.d.set_buttons(buttons >>> 0);
  }

  /** Input port `port` set to `value` from the cursor on (the 2600's console switches): running,
   *  from where the machine is; paused, at the cursor, what was recorded after it being gone. */
  setInput({ port, value }) {
    this.d.input(port >>> 0, value >>> 0);
  }

  /** Several inputs at once, `list` of [port, value], as setInput: a memory card's bytes. */
  setInputs({ list = [] }) {
    for (const [port, value] of list) this.d.input(port >>> 0, value >>> 0);
  }

  /** Keys typed (the Apple II's, the C64's): `list` is the inputs ([port, value]) a key event
   *  makes, sent one a chunk from the next. Paused (a key let go after a breakpoint), they wait
   *  for the next run, so no key stays held. */
  typeKeys({ list = [] } = {}) {
    this.typed.push(...list);
    return true;
  }

  audio({ from, to }) {
    return this.d.audio(from, to);
  }

  lanes() {
    return this.necro.Debugger.lanes(this.target);
  }

  /** What a panel draws: the state, the memories of the views asked for (by space), the
   *  disassembly a view asks for (the description's `disassembly`: the state path of the PC to
   *  disassemble around, with the Debugger's z80_dasm, which reads the machine's Z80 space: the
   *  Mega Drive's z80, the Master System's cpu), and a timeline window. `ranges`, [{ space, addr,
   *  len }], adds the bytes of parts of the description's `fixed` memories (ROMs too large for
   *  every snapshot); a part out of its memory comes empty. */
  snapshot({ views = [], timeline = null, ranges = [] } = {}) {
    const state = JSON.parse(this.d.state());
    const memories = {}, disassembly = {};
    for (const v of views) {
      for (const [space, size] of spacesOf(this.desc.memories && this.desc.memories[v])) memories[space] = this.d.memory(0, size, space);
      const pc = this.desc.disassembly && at(state, this.desc.disassembly[v]);
      if (typeof pc === "string") disassembly[v] = this._around(parseInt(pc, 16));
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
    const parts = ranges.filter((r) => this.desc.fixed?.includes(r.space)).map(({ space, addr, len }) => {
      let bytes = new Uint8Array(0);
      if (len > 0 && len <= RANGE_MAX) try { bytes = this.d.memory(addr, len, space); } catch { /* out of it */ }
      return { space, addr, len, bytes };
    });
    return { state, memories, disassembly, timeline: tl, ...(parts.length ? { ranges: parts } : {}) };
  }

  /** `count` instructions around `pc`, about `before` of them before it, as web/md-view.js's
   *  dasmAround finds them (the furthest start up to 4 bytes an instruction back that lands on
   *  the PC): the one block the panel's own dasmAround then reads, in the same order. */
  _around(pc, before = 8, count = 24) {
    const dasm = (a, n) => (n > 0 ? JSON.parse(this.d.z80_dasm(a, n)) : []);
    let prefix = [];
    for (let back = Math.min(4 * before, pc); back > 0; back--) {
      const lines = dasm(pc - back, back + 1);
      const i = lines.findIndex((l) => parseInt(l.pc, 16) === pc);
      if (i >= 0) {
        prefix = lines.slice(Math.max(0, i - before), i);
        break;
      }
    }
    return [...prefix, ...dasm(pc, count - prefix.length)];
  }

  /** One instruction; in a Ghoul program one line, into the functions it calls. */
  async stepIn({ granularity } = {}) {
    if (this.generated && granularity !== "instruction") {
      const stop = await this._runToLine(this._place());
      return stop ? this._reportStop(stop) : this._stopped("step");
    }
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
   *  retired, so when it is a call, the callee (and a delay slot) is run through at once, to its
   *  return address; a call met on the way is a new line, and stops there. An instruction that
   *  branches to itself (`bra.s *`) is one step. In a Ghoul program it goes by the Ghoul lines, or is one
   *  instruction if so asked. */
  async next({ granularity } = {}) {
    if (this.generated && granularity !== "instruction") return this._nextLine();
    const start = this.frames()[0];
    let top = start;
    for (let n = 0; n < LINE_LIMIT; n++) {
      const ret = this._returnOf(top);
      if (ret !== undefined) {
        if (await this._runTo(ret)) return;
      } else {
        this.d.step_instr(1);
      }
      const was = top;
      top = this.frames()[0];
      if (this.generated || !top || !start || top.file !== start.file || top.line !== start.line) break;
      if (was && top.pc === was.pc) break;
    }
    this._stopped("step");
  }

  /** Where a Ghoul program is: the Ghoul line of the instruction that has just finished (none in code
   *  that comes from no line), the function it is in, whether that starts there, and the stack. */
  _place() {
    const s = JSON.parse(this.d.state());
    const { asmLine, ...top } = this._frames(s)[0] ?? {};
    const { functions, starts } = this.generated;
    return {
      file: top.generated ? "" : top.file ?? "", line: top.generated ? 0 : top.line ?? 0, text: top.text ?? "",
      fn: functions[asmLine], starts: starts.has(asmLine), sp: parseInt(at(s, this.desc.step.returnStack), 16) >>> 0,
    };
  }

  /** Runs until an instruction of another Ghoul line than `from`'s finishes. What stopped it first (a
   *  breakpoint, an error, Pause), if anything did. */
  async _runToLine({ file, line }) {
    const stop = await this._run((cycles) => this.d.step_line(file, line, cycles));
    return stop.kind === "line" ? null : stop;
  }

  /** Step Over in a Ghoul program: until another line of the function, or of the one it returns to. The
   *  functions the line calls and the interrupt handlers that come run through, unless a breakpoint stops
   *  them. A line that waits runs until it is over, or until Pause. */
  async _nextLine() {
    const start = this._place();
    const isReturn = new RegExp(this.desc.step.return);
    let now = start, inside = !!start.line && this._returnOf(this.frames()[0]) !== undefined; // at a call
    for (;;) {
      if (inside && !isReturn.test(now.text)) {
        // what it entered returns above here: `sp` is at or below what it was entered with
        const sp = "return:" + hex8(now.sp);
        if (await this._runWith(sp, (stop) => /^returned at /.test(stop.text))) return;
      }
      const stop = await this._runToLine(start);
      if (stop) return this._reportStop(stop);
      now = this._place();
      // another function without the stack having gone up: called, jumped to at the end, or an interrupt's.
      // The same one again, from its start and with more on the stack, called itself.
      inside = !!start.line && (now.fn !== start.fn ? now.sp <= start.sp : now.starts && now.sp < start.sp);
      if (!inside) return this._stopped("step");
    }
  }

  /** Where the call `top` (a frame whose instruction has retired) returns to, or undefined when it
   *  is no call. The description's `step` says how: `returnAfter`, bytes after the call (the
   *  PlayStation's, past the delay slot), or `returnAt`, a state path holding the address. */
  _returnOf(top) {
    const step = this.desc.step;
    if (!top || !top.text || !new RegExp(step.call).test(top.text)) return undefined;
    if (step.returnAt === undefined) return (top.pc + step.returnAfter) >>> 0;
    const v = at(JSON.parse(this.d.state()), step.returnAt);
    return typeof v === "string" ? parseInt(v, 16) >>> 0 : undefined;
  }

  /** Until the function returns, and the instruction at its return address retires: a run to the
   *  description's `returnRegister` (the PlayStation's $ra) or, for a machine that returns through
   *  the stack, a run to the VM's `return:SP` breakpoint, SP from `returnStack` (a return that
   *  leaves the stack above where it is now: deeper calls and recursion don't stop it), then one
   *  step. Stopped on a return (`step.return`) itself, it is that one step. The runs are Continue's:
   *  chunked, paused by Pause, ended by a seek. */
  async stepOut() {
    const step = this.desc.step;
    const state = JSON.parse(this.d.state());
    if (step.returnRegister) {
      if (!(await this._runTo(parseInt(at(state, step.returnRegister), 16)))) this._stopped("step");
      return;
    }
    const top = this.frames()[0];
    if (!(top && top.text && step.return && new RegExp(step.return).test(top.text))) {
      const sp = parseInt(at(state, step.returnStack), 16) >>> 0;
      if (await this._runWith("return:" + hex8(sp), (stop) => /^returned at /.test(stop.text))) return;
    }
    this.d.step_instr(1);
    this._stopped("step");
  }

  /** Runs until the instruction at `addr` retires. True if something else stopped it first
   *  (a breakpoint, an error or Pause), which is then reported. */
  async _runTo(addr) {
    return this._runWith("pc:" + hex8(addr), () => this.frames()[0]?.pc === (addr >>> 0) && !this._userBreakAt(addr));
  }

  /** Runs with the temporary breakpoint `bp` until it stops: false when `reached(stop)` says the
   *  stop is `bp`'s own (not reported), true when something else stopped it (reported). */
  async _runWith(bp, reached) {
    this.temp = [bp];
    this._apply();
    try {
      const stop = await this._run();
      if (this.seeking) return true; // a seek ended this step: it reports the one stop
      if (stop && stop.kind === "breakpoint" && reached(stop)) return false;
      if (stop) this._reportStop(stop);
      return !!stop;
    } finally {
      this.temp = [];
      this._apply();
    }
  }

  /** Whether a gutter breakpoint is on the instruction at `addr`, where the machine has stopped.
   *  With `rom:` breakpoints the address alone can't say (another bank's code may share it): it is
   *  the line the machine is at, when `addr` is that line's first code and the line has one. */
  _userBreakAt(addr) {
    const bps = [...this.sourceBps.values()].flat();
    if (this.desc.lineBreak !== "rom") return bps.includes("pc:" + hex8(addr));
    const top = this.frames()[0];
    const runs = (top && top.file !== undefined && this.code.get(norm(top.file))?.get(top.line)) || [];
    return runs.some((e) => e.address === addr >>> 0 && bps.includes(this._lineBp(e)));
  }

  /** Runs a chunk at a time until a breakpoint, an error or Pause: { kind, text? }. `advance` runs one
   *  chunk, as Debugger.run; Debugger.step_line can also be `done`, a stop of the kind "line". */
  _run(advance = (cycles) => this.d.run(cycles)) {
    this.running = this._runLoop(advance).finally(() => (this.running = null));
    return this.running;
  }

  /** The keys still to type when it stops wait for the next run: a release among them must reach
   *  the machine. */
  async _runLoop(advance) {
    this.paused = false;
    for (;;) {
      if (this.typed.length) this.d.input(...this.typed.shift());
      const r = JSON.parse(advance(this.desc.chunk));
      if (r.stop) return r.stop;
      if (r.done) return { kind: "line" };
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
    // the line of a Ghoul program's assembly, for the view of it
    const asmLine = this.generated ? { asmLine: this._frames(s)[0]?.asmLine } : {};
    return { cycle, frame: Number(s[k.frame]), line: Number(s[k.line]), delta: cycle - this.lastStop, back: 0, ...asmLine };
  }

  /** The Call Stack: the description's `frames` is the key of the state's pipeline stages (shown
   *  last stage first), or a list of `{ name, key }`, a state path each, top first. A Ghoul
   *  program's are at its own lines; `generated` ones, in code that comes from none, at the assembly's. */
  frames() {
    return this._frames(JSON.parse(this.d.state())).map(({ asmLine, ...f }) => f);
  }

  _frames(s) {
    const f = this.desc.frames;
    const stages = Array.isArray(f) ? f.map(({ name, key }) => ({ ...(at(s, key) || {}), stage: name })) : [...s[f]].reverse();
    // a 6502's frame may be an interrupt sequence (RESET, NMI, IRQ) rather than an instruction
    return stages.map((st, id) => ({
      id,
      name: st.pc ? `${st.stage} ${st.text ?? (st.sequence ? `${String(st.sequence).toUpperCase()} ${st.pc}` : st.pc)}` : `${st.stage} (empty)`,
      pc: st.pc ? parseInt(st.pc, 16) >>> 0 : undefined,
      text: st.text,
      sequence: st.sequence,
      file: st.file,
      line: st.line ? Number(st.line) : undefined,
      label: st.label,
      ...this._origin(s, st),
    })).filter((f) => f.pc !== undefined);
  }

  _origin(s, { file, line }) {
    if (!this.generated || file !== this.generated.name) return {};
    const o = originAt(s, Number(line), file);
    return o ? { ...o, asmLine: Number(line) } : { generated: true, asmLine: Number(line) };
  }

  scopes() {
    const s = JSON.parse(this.d.state());
    this.refs = [];
    // a key may be a path ("sound.ym"): a value that isn't spread is named by its last part
    return this.desc.scopes.map((sc) => ({ name: sc.name, ref: this._ref(sc.keys.flatMap((k) => this._members(k.split(".").pop(), at(s, k)))) }));
  }

  variables({ ref }) {
    return (this.refs[ref - 1] || []).map(([name, value]) => {
      if (value !== null && typeof value === "object") return { name, value: Array.isArray(value) ? `[${value.length}]` : "{…}", ref: this._ref(this._members(null, value)) };
      const v = { name, value: String(value), ref: 0 };
      // a value as wide as an address is one (8 hex digits; the 6502 machines' 4)
      if (new RegExp(`^[0-9A-F]{${this._digits}}$`).test(v.value)) v.memoryReference = v.value;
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

  /** A symbol's address and what is there: a 32-bit word on a machine of 8-digit addresses; on
   *  one of 4 (the 6502's) the byte there and the 16-bit word it starts. */
  evaluate({ expression }) {
    if (!Object.hasOwn(this.symbols, expression)) return null;
    const digits = this._digits, addr = this.symbols[expression] >>> 0;
    const n = digits > 4 ? 4 : 2;
    let b;
    try { b = this.readMemory({ address: addr, count: n }); } catch { return null; }
    // the description's `endian`: "big" for the 68000, little by default
    const word = [...b].reduce((w, x, i) => (this.desc.endian === "big" ? (w << 8) | x : w | (x << (8 * i))), 0) >>> 0;
    const at = hexN(addr, digits);
    const result = n === 4 ? `${expression} = ${at}: ${hex8(word)}` : `${expression} = ${at}: ${hexN(b[0], 2)} (word ${hexN(word, 4)})`;
    return { result, memoryReference: at };
  }
}
