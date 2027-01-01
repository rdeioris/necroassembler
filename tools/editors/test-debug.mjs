// Tests the VS Code debugger without VS Code: the engine (editors/vscode/dap/session.mjs), the
// protocol adapter in process, and the stdio adapter for other IDEs.
//
//   bash tools/build-web.sh && node tools/editors/build.mjs && node tools/editors/test-debug.mjs

import { readFileSync, existsSync, writeFileSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test, assert, assertEqual, runTests } from "../web/harness.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..");
const dap = (f) => "file://" + join(root, "editors", "vscode", "dap", f).replace(/\\/g, "/");
const { Session } = await import(dap("session.mjs"));
const host = await import(dap("node-host.mjs"));

const FIXTURE = join(here, "fixtures", "calls.psx.s");
const fixtureLines = readFileSync(FIXTURE, "utf8").split(/\r?\n/);
/** The 1-based line carrying `@marker`. */
const at = (marker) => fixtureLines.findIndex((l) => l.includes("@" + marker + " ") || l.endsWith("@" + marker)) + 1;

/** An engine on the fixture; `events` collects what it emits. */
function engine() {
  const events = [];
  const s = new Session({ necro: host.necro, prepare: host.prepare, emit: (event, body) => events.push({ event, body }) });
  const stops = () => events.filter((e) => e.event === "stopped").map((e) => e.body);
  return { s, events, stops, top: () => s.frames()[0] };
}

test("engine: launch stops on entry and describes the machine", async () => {
  const { s, stops } = engine();
  const { description } = await s.launch({ program: FIXTURE, stopOnEntry: true });
  assertEqual(description.machine, "psx");
  assertEqual(stops().map((x) => x.reason), ["entry"]);
});

test("engine: a gutter breakpoint stops on its line, with the pipeline as frames", async () => {
  const { s, stops, top } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  const bps = s.setBreakpoints({ file: FIXTURE, lines: [at("after")] });
  assertEqual(bps, [{ line: at("after"), verified: true }]);
  await s.continue();
  assertEqual(stops().at(-1).reason, "breakpoint");
  assertEqual(top().line, at("after"), "line");
  assertEqual(top().name.split(" ")[0], "WB", "the top frame is the retired instruction");
  const names = s.frames().map((f) => f.name.split(" ")[0]);
  assert(names.every((n) => ["WB", "MEM", "ALU", "RD", "IF"].includes(n)), `frames ${names}`);
  const cpu = s.scopes().find((x) => x.name === "CPU");
  const v0 = s.variables({ ref: cpu.ref }).find((v) => v.name === "v0");
  assertEqual(v0.value, "0000002A", "v0 = 42 after the call");
});

test("engine: a breakpoint on a line without code moves down; past the last code it is unverified", async () => {
  const { s } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  const [moved, none] = s.setBreakpoints({ file: FIXTURE, lines: [at("loop") - 1, at("nocode")] });
  assertEqual(moved, { line: at("loop"), verified: true });
  assertEqual(none.verified, false);
});

test("engine: step over a call, step out, step back, reverse continue", async () => {
  const { s, top } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  s.setBreakpoints({ file: FIXTURE, lines: [at("call")] });
  await s.continue();
  assertEqual(top().line, at("call"), "at the call");
  await s.next();
  assertEqual(top().line, at("after"), "over the call (and its delay slot)");

  const b = engine();
  await b.s.launch({ program: FIXTURE, stopOnEntry: true });
  b.s.setBreakpoints({ file: FIXTURE, lines: [at("double")] });
  await b.s.continue();
  assertEqual(b.top().line, at("double"), "in the callee");
  await b.s.stepOut();
  assertEqual(b.top().line, at("after"), "back in the caller");
  b.s.stepBack();
  assertEqual(b.top().line, at("retdelay"), "one instruction back: the return's delay slot");
  b.s.reverseContinue();
  assertEqual(b.top().line, at("double"), "reverse continue: the breakpoint in the callee");
  assertEqual(b.stops().at(-1).reason, "breakpoint");
  b.s.reverseContinue();
  assertEqual(b.stops().at(-1).reason, "step", "no earlier hit: the start");
});

test("engine: pause stops a run that would never end, and status counts cycles", async () => {
  const { s, stops, events } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  const running = s.continue();
  setTimeout(() => s.pause(), 50);
  await running;
  assertEqual(stops().at(-1).reason, "pause");
  const statuses = events.filter((e) => e.event === "status").map((e) => e.body);
  assert(statuses.length > 2, "status while running");
  const st = statuses.at(-1); // sent with the stop: cycles since the entry stop
  assert(st.cycle > 0 && st.delta === st.cycle - statuses[0].cycle, `status ${JSON.stringify(st)}`);
  assertEqual(s.status().delta, 0, "nothing since the stop");
  assert([at("loop"), at("loop") + 1].includes(s.frames()[0].line), "paused in the loop (or its delay slot)");
});

test("engine: filters become VM breakpoints; a bad condition is unverified", async () => {
  const { s } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  assertEqual(s.setFilters({ filters: ["unmapped", "irq"], conditions: { irq: "6" } }), [{ verified: true }, { verified: true }]);
  const [, bad] = s.setFilters({ filters: ["unmapped", "irq"], conditions: { irq: "99" } });
  assertEqual(bad.verified, false);
});

test("engine: memory, and hover on a symbol", async () => {
  const { s } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  const r = host.prepare({ program: FIXTURE });
  const addr = r.symbols.double >>> 0;
  const bytes = s.readMemory({ address: addr, count: 4 });
  assertEqual(bytes.length, 4);
  const word = (bytes[0] | (bytes[1] << 8) | (bytes[2] << 16) | (bytes[3] << 24)) >>> 0;
  assert(word !== 0, "code at double");
  const h = s.evaluate({ expression: "double" });
  assert(h && h.result.includes(addr.toString(16).toUpperCase().padStart(8, "0")), JSON.stringify(h));
  assertEqual(s.evaluate({ expression: "nonsense" }), null);
  assertEqual(s.evaluate({ expression: "constructor" }), null, "inherited names are not symbols");
  assertEqual(s.evaluate({ expression: "toString" }), null);
});

test("engine: a launch that does not assemble throws with the error's line", async () => {
  const { s } = engine();
  let msg = "";
  try { await s.launch({ program: join(here, "fixtures", "missing.psx.s") }); } catch (e) { msg = String(e.message || e); }
  assert(msg.includes("missing.psx.s"), msg);
});

/** An engine whose Debugger.load hands `wrap` the real debugger, to spy on or break it. */
function wrapped(wrap, describe = (d) => d) {
  const events = [];
  const necro = { Debugger: { describe: (t) => JSON.stringify(describe(JSON.parse(host.necro.Debugger.describe(t)))), load: (...a) => wrap(host.necro.Debugger.load(...a)), listing: (...a) => host.necro.Debugger.listing(...a) } };
  const s = new Session({ necro, prepare: host.prepare, emit: (event, body) => events.push({ event, body }) });
  return { s, events };
}

test("engine: changing breakpoints during a step keeps the step's own breakpoint armed", async () => {
  const calls = [];
  const { s } = wrapped((d) => new Proxy(d, { get: (t, k) => (k === "set_breakpoints" ? (l) => { calls.push([...l]); return t.set_breakpoints(l); } : typeof t[k] === "function" ? t[k].bind(t) : t[k]) }));
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  s.temp = ["pc:00000000"]; // as _runTo does while it runs
  s.setBreakpoints({ file: FIXTURE, lines: [at("after")] });
  assert(calls.at(-1).includes("pc:00000000"), `after setBreakpoints: ${calls.at(-1)}`);
  s.setFilters({ filters: ["unmapped"] });
  assert(calls.at(-1).includes("pc:00000000"), `after setFilters: ${calls.at(-1)}`);
  s.temp = [];
});

const BIOS = join(root, "editors", "vscode", "lib", "bios", "openbios.bin");
const spy = (calls) => (d) => new Proxy(d, { get: (t, k) => (k === "set_breakpoints" ? (l) => { calls.push([...l]); return t.set_breakpoints(l); } : typeof t[k] === "function" ? t[k].bind(t) : t[k]) });
const haveBios = () => existsSync(BIOS) || (console.log("      skipped: no editors/vscode/lib/bios/openbios.bin (tools/bios/build-openbios.sh)"), false);

test("engine: with a BIOS the run to the entry hears only the sideload", async () => {
  if (!haveBios()) return;
  const calls = [];
  const { s, events } = wrapped(spy(calls));
  await s.launch({ program: FIXTURE, bios: "openbios", stopOnEntry: true });
  assertEqual(calls.find((c) => c.includes("sideload")), ["sideload"], "nothing else armed during the run to the sideload");
  assertEqual(events.filter((e) => e.event === "stopped").map((e) => e.body.reason), ["entry"]);
  assert(!s.isolate && s.temp.length === 0, "isolation ends with the run");
});

test("engine: the entry breakpoint is the description's, and without one the load is the entry", async () => {
  if (!haveBios()) return;
  const calls = [];
  const named = wrapped(spy(calls), (d) => ({ ...d, entry: "pc:BFC00000" }));
  await named.s.launch({ program: FIXTURE, bios: "openbios", stopOnEntry: true });
  assertEqual(calls.find((c) => c.length === 1 && c[0] !== "unmapped"), ["pc:BFC00000"], "exactly the described entry armed");
  assert(!calls.some((c) => c.includes("sideload")), "no hard-coded sideload");
  const none = wrapped(spy((calls.length = 0, calls)), ({ entry, ...d }) => d);
  await none.s.launch({ program: FIXTURE, bios: "openbios", stopOnEntry: true });
  assertEqual(none.events.filter((e) => e.event === "stopped").map((e) => e.body.reason), ["entry"]);
  assert(!calls.some((c) => c.includes("sideload")), "nothing armed for an entry");
  assertEqual(none.s.status().cycle, 0, "stopped right after the load");
});

test("engine: with lineBreak rom a gutter breakpoint is rom: and the line's offset; a step over still hears it", async () => {
  const listing = host.prepare({ program: FIXTURE }).listing;
  const entry = (line) => listing.find((e) => e.line === line && e.length > 0);
  const hex = (v, n) => (v >>> 0).toString(16).toUpperCase().padStart(n, "0");
  for (const lineBreak of [undefined, "rom"]) {
    const calls = [];
    // the PlayStation knows no rom: breakpoints: the spy records them and passes it the others
    const pass = (d) => new Proxy(d, { get: (t, k) => (k === "set_breakpoints" ? (l) => { calls.push([...l]); return t.set_breakpoints(l.filter((b) => !b.startsWith("rom:"))); } : typeof t[k] === "function" ? t[k].bind(t) : t[k]) });
    const { s, events } = wrapped(pass, (d) => (lineBreak ? { ...d, lineBreak } : d));
    await s.launch({ program: FIXTURE, stopOnEntry: true });
    const after = entry(at("after"));
    assert(after.offset > 0, "the listing has the line's offset");
    s.setBreakpoints({ file: FIXTURE, lines: [at("call"), at("after")] });
    const want = lineBreak ? ["rom:" + hex(entry(at("call")).offset, 6), "rom:" + hex(after.offset, 6)] : ["pc:" + hex(entry(at("call")).address, 8), "pc:" + hex(after.address, 8)];
    assertEqual(calls.at(-1).filter((b) => /^(pc|rom):/.test(b)), want, `the gutter's breakpoints (${lineBreak ?? "pc"})`);
    if (lineBreak) {
      // rom: breakpoints don't reach this PlayStation: stop at the call by its address
      s.temp = ["pc:" + hex(entry(at("call")).address, 8)];
      s._apply();
    }
    await s.continue();
    s.temp = [];
    s._apply();
    assertEqual(s.frames()[0].line, at("call"), "at the call");
    await s.next();
    assertEqual(s.frames()[0].line, at("after"), "over the call");
    const stops = events.filter((e) => e.event === "stopped").map((e) => e.body.reason);
    assertEqual(stops.at(-1), "breakpoint", `the user's breakpoint at the return address is reported (${lineBreak ?? "pc"})`);
  }
});

test("engine: with lineBreakRomBelow a line assembled at or above it is pc: its address", async () => {
  const { s } = wrapped((d) => d, (d) => ({ ...d, lineBreak: "rom", lineBreakRomBelow: 0xc000 }));
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  assertEqual(s._lineBp({ address: 0xbfff, offset: 0x1bfff }), "rom:01BFFF", "ROM code by offset");
  assertEqual(s._lineBp({ address: 0xc000, offset: 0x200 }), "pc:0000C000", "RAM code by address");
});

test("engine: with lineBreakRam a line assembled in it is pc: its address", async () => {
  const { s } = wrapped((d) => d, (d) => ({ ...d, lineBreak: "rom", lineBreakRam: [0x100000, 0x200000] }));
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  const at = [[0xffffe, 0xffffe], [0x100000, 0x400], [0x1ffffe, 0x500], [0x200000, 0x300000]];
  assertEqual(at.map(([address, offset]) => s._lineBp({ address, offset })), ["rom:0FFFFE", "pc:00100000", "pc:001FFFFE", "rom:300000"]);
});

test("engine: a run that throws after launch is reported, not left unhandled", async () => {
  const { s, events } = wrapped((d) => new Proxy(d, { get: (t, k) => (k === "run" ? () => { throw new Error("boom"); } : typeof t[k] === "function" ? t[k].bind(t) : t[k]) }));
  await s.launch({ program: FIXTURE, stopOnEntry: false });
  await new Promise((r) => setTimeout(r, 20));
  assert(events.some((e) => e.event === "output" && e.body.text.includes("boom")), "output");
  const stop = events.find((e) => e.event === "stopped");
  assert(stop && stop.body.reason === "exception" && stop.body.text === "boom", JSON.stringify(stop));
});

test("worker: the same engine in a worker thread, through the client", async () => {
  const { Worker } = await import("node:worker_threads");
  const { connectWorker } = await import(dap("client.mjs"));
  const worker = new Worker(new URL(dap("worker.mjs")));
  const c = connectWorker(worker);
  const stops = [];
  c.onEvent((event, body) => event === "stopped" && stops.push(body));
  try {
    await c.call("launch", { program: FIXTURE, stopOnEntry: true });
    await c.call("setBreakpoints", { file: FIXTURE, lines: [at("after")] });
    await c.call("continue");
    const frames = await c.call("frames");
    assertEqual(frames[0].line, at("after"));
    assertEqual(stops.map((s) => s.reason), ["entry", "breakpoint"]);
    let err = "";
    try { await c.call("nonsense"); } catch (e) { err = e.message; }
    assert(err.includes("nonsense"), err);
  } finally {
    c.close();
  }
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("worker: closing the client is quiet, and calls after close reject at once", async () => {
  const { Worker } = await import("node:worker_threads");
  const { connectWorker } = await import(dap("client.mjs"));
  const c = connectWorker(new Worker(new URL(dap("worker.mjs"))));
  const events = [];
  c.onEvent((event, body) => events.push({ event, body }));
  await c.call("launch", { program: FIXTURE, stopOnEntry: true });
  const mark = events.length;
  c.close();
  await sleep(200);
  assert(!events.slice(mark).some((e) => e.event === "output" || e.event === "terminated"), JSON.stringify(events.slice(mark)));
  let err = "";
  try { await c.call("frames"); } catch (e) { err = e.message; }
  assert(err !== "", "a call after close rejects");
});

test("worker: a worker that dies rejects its pending call and is reported once", async () => {
  const { Worker } = await import("node:worker_threads");
  const { connectWorker } = await import(dap("client.mjs"));
  const worker = new Worker(new URL(dap("worker.mjs")));
  const c = connectWorker(worker);
  const terminated = [];
  c.onEvent((event) => event === "terminated" && terminated.push(event));
  await c.call("launch", { program: FIXTURE, stopOnEntry: false });
  let err = "";
  const running = c.call("continue").catch((e) => { err = e.message; });
  await sleep(100);
  worker.terminate();
  await running;
  await sleep(200);
  assert(err.includes("exited"), err);
  assertEqual(terminated.length, 1);
  let after = "";
  try { await c.call("frames"); } catch (e) { after = e.message; }
  assert(after !== "", "a call after death rejects");
});

test("worker: a fake worker that errors and then exits is reported once", async () => {
  const { EventEmitter } = await import("node:events");
  const { connectWorker } = await import(dap("client.mjs"));
  const fake = new EventEmitter();
  fake.postMessage = () => {};
  fake.terminate = () => {};
  const c = connectWorker(fake);
  const events = [];
  c.onEvent((event, body) => events.push(event));
  const running = c.call("frames").catch((e) => e.message);
  fake.emit("error", new Error("boom"));
  fake.emit("exit", 1);
  assertEqual(await running, "boom");
  assertEqual(events.filter((e) => e === "terminated").length, 1);
  assertEqual(events.filter((e) => e === "output").length, 1);
});

test("worker: an exit with code 0 that was not a deliberate close fails pending calls", async () => {
  const { EventEmitter } = await import("node:events");
  const { connectWorker } = await import(dap("client.mjs"));
  const fake = new EventEmitter();
  fake.postMessage = () => {};
  fake.terminate = () => {};
  const c = connectWorker(fake);
  const events = [];
  c.onEvent((event) => events.push(event));
  const running = c.call("frames").catch((e) => e.message);
  fake.emit("exit", 0);
  assert((await running) !== "frames", "the pending call rejects");
  assert(events.includes("terminated"), JSON.stringify(events));
});

test("worker: pause reaches a worker while its continue is running", async () => {
  const { Worker } = await import("node:worker_threads");
  const { connectWorker } = await import(dap("client.mjs"));
  const c = connectWorker(new Worker(new URL(dap("worker.mjs"))));
  const stops = [];
  c.onEvent((event, body) => event === "stopped" && stops.push(body));
  try {
    await c.call("launch", { program: FIXTURE, stopOnEntry: true });
    const running = c.call("continue");
    await sleep(100);
    await c.call("pause");
    await running;
    assertEqual(stops.at(-1).reason, "pause");
  } finally {
    c.close();
  }
});

test("worker: a WASM panic answers with the panic's text and ends the worker", async () => {
  const { serve } = await import(dap("serve.mjs"));
  const posted = [];
  let exited = null;
  const necro = { last_panic: () => "panicked at src/x.rs:1: boom" };
  const session = { call: (m) => { if (m === "bad") throw new WebAssembly.RuntimeError("unreachable"); if (m === "plain") throw new Error("ordinary"); return 7; } };
  const handle = serve({ session, necro, post: (m) => posted.push(m), exit: (c) => (exited = c) });
  await handle({ id: 1, method: "fine" });
  await handle({ id: 2, method: "plain" });
  assertEqual(exited, null, "an ordinary error keeps the worker");
  await handle({ id: 3, method: "bad" });
  assertEqual(posted.slice(0, 2), [{ id: 1, result: 7 }, { id: 2, error: "ordinary" }]);
  assert(posted[2].error.startsWith("necro-vm panicked: ") && posted[2].error.includes("boom"), JSON.stringify(posted[2]));
  assertEqual(exited, 1);
  const bare = [];
  await serve({ session, necro: { last_panic: () => undefined }, post: (m) => bare.push(m), exit() {} })({ id: 4, method: "bad" });
  assertEqual(bare[0].error, "necro-vm panicked: unreachable", "without a recorded message, the error's own");
});

test("worker: an in-process engine that panics reports it, ends the session and fails later calls", async () => {
  const { local } = await import(dap("client.mjs"));
  const listeners = [];
  const events = [];
  listeners.push((event, body) => events.push([event, body]));
  const c = local({ call: () => { throw new WebAssembly.RuntimeError("unreachable"); } }, listeners, { last_panic: () => "boom" });
  let err = "";
  try { await c.call("continue"); } catch (e) { err = e.message; }
  assert(err.includes("boom"), err);
  assertEqual(events.map((e) => e[0]), ["output", "terminated"]);
  assert(events[0][1].text.includes("necro-vm panicked: boom"), JSON.stringify(events[0]));
  err = "";
  try { await c.call("continue"); } catch (e) { err = e.message; }
  assert(err.includes("boom"), "later calls fail: " + err);
  assertEqual(events.length, 2, "reported once");
});

/** An adapter on an in-process engine; `req(command, args)` resolves with the response. */
async function adapter(target = "psx") {
  const { Adapter } = await import(dap("adapter.mjs"));
  const { newLocalSession } = await import(dap("client.mjs"));
  const out = [];
  const waiters = [];
  const send = (m) => { out.push(m); waiters.splice(0).forEach((w) => w()); };
  const a = new Adapter({ client: await newLocalSession(), send, description: JSON.parse(host.necro.Debugger.describe(target)) });
  let seq = 1;
  const req = async (command, args = {}) => {
    const s = seq++;
    await a.handle({ seq: s, type: "request", command, arguments: args });
    const r = out.find((m) => m.type === "response" && m.request_seq === s);
    if (!r.success) throw new Error(`${command}: ${r.message}`);
    return r.body || {};
  };
  const event = async (name, after = 0) => {
    for (;;) {
      const e = out.slice(after).find((m) => m.type === "event" && m.event === name);
      if (e) return e;
      await new Promise((r) => waiters.push(r));
    }
  };
  return { a, req, event, out };
}

test("adapter: initialize lists the machine's filters and the reverse capabilities", async () => {
  const { req, event } = await adapter();
  const caps = await req("initialize", { adapterID: "necro", linesStartAt1: true });
  assert(caps.supportsStepBack && caps.supportsConfigurationDoneRequest && caps.supportsReadMemoryRequest, JSON.stringify(caps));
  const unmapped = caps.exceptionBreakpointFilters.find((f) => f.filter === "unmapped");
  assertEqual(unmapped.default, true);
  assert(caps.exceptionBreakpointFilters.find((f) => f.filter === "irq").supportsCondition, "irq takes a condition");
  await event("initialized");
});

test("adapter: launch, breakpoint, continue, stack, scopes, variables, step back", async () => {
  const { req, event, out } = await adapter();
  await req("initialize", { adapterID: "necro", linesStartAt1: true });
  const launching = req("launch", { program: FIXTURE, stopOnEntry: true }); // answered after configurationDone
  const set = await req("setBreakpoints", { source: { path: FIXTURE }, breakpoints: [{ line: at("after") }] });
  assertEqual(set.breakpoints[0].verified, true);
  await req("setExceptionBreakpoints", { filters: ["unmapped"] });
  await req("configurationDone");
  await launching;
  await event("stopped");
  const n = out.length;
  await req("continue", { threadId: 1 });
  const stopped = await event("stopped", n);
  assertEqual(stopped.body.reason, "breakpoint");
  const { threads } = await req("threads");
  assertEqual(threads.length, 1);
  const { stackFrames } = await req("stackTrace", { threadId: 1 });
  assertEqual(stackFrames[0].line, at("after"));
  assertEqual(stackFrames[0].source.path, FIXTURE);
  const { scopes } = await req("scopes", { frameId: 0 });
  const cpu = scopes.find((s) => s.name === "CPU");
  const { variables } = await req("variables", { variablesReference: cpu.variablesReference });
  assertEqual(variables.find((v) => v.name === "v0").value, "0000002A");
  const m = out.length;
  await req("stepBack", { threadId: 1 });
  assertEqual((await event("stopped", m)).body.reason, "step");
  assert(out.some((x) => x.event === "necro/status"), "status events");
  const mem = await req("readMemory", { memoryReference: stackFrames[0].instructionPointerReference, count: 4 });
  assertEqual(Buffer.from(mem.data, "base64").length, 4);
});

test("necro-dap: the same adapter over stdio", async () => {
  const { spawn } = await import("node:child_process");
  const p = spawn(process.execPath, [join(root, "editors", "vscode", "dap", "necro-dap.mjs"), "--target", "psx"], { stdio: ["pipe", "pipe", "inherit"] });
  let buf = Buffer.alloc(0);
  const msgs = [];
  let wake = () => {};
  p.stdout.on("data", (d) => {
    buf = Buffer.concat([buf, d]);
    for (;;) {
      const h = buf.indexOf("\r\n\r\n");
      if (h < 0) break;
      const len = Number(/Content-Length: (\d+)/i.exec(buf.subarray(0, h).toString())[1]);
      if (buf.length < h + 4 + len) break;
      msgs.push(JSON.parse(buf.subarray(h + 4, h + 4 + len).toString()));
      buf = buf.subarray(h + 4 + len);
      wake();
    }
  });
  const send = (seq, command, args) => {
    const body = JSON.stringify({ seq, type: "request", command, arguments: args });
    p.stdin.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
  };
  const until = async (pred) => { for (;;) { const m = msgs.find(pred); if (m) return m; await new Promise((r) => (wake = r)); } };
  try {
    send(1, "initialize", { adapterID: "necro", linesStartAt1: true });
    await until((m) => m.event === "initialized");
    send(2, "launch", { program: FIXTURE, stopOnEntry: false });
    send(3, "setBreakpoints", { source: { path: FIXTURE }, breakpoints: [{ line: at("after") }] });
    send(4, "configurationDone", {});
    const stop = await until((m) => m.event === "stopped");
    assertEqual(stop.body.reason, "breakpoint");
    send(5, "stackTrace", { threadId: 1 });
    const st = await until((m) => m.request_seq === 5);
    assertEqual(st.body.stackFrames[0].line, at("after"));
  } finally {
    p.kill();
  }
});

test("adapter: a failing engine call is reported, and internal methods are not commands", async () => {
  const { Adapter } = await import(dap("adapter.mjs"));
  const out = [];
  const client = { onEvent() {}, close() {}, call: async (m) => { if (m === "stepIn") throw new Error("boom"); } };
  const a = new Adapter({ client, send: (m) => out.push(m) });
  await a.handle({ seq: 1, type: "request", command: "stepIn", arguments: {} });
  await a.handle({ seq: 2, type: "request", command: "send", arguments: {} });
  await a.handle({ seq: 3, type: "request", command: "event", arguments: {} });
  await sleep(20);
  const names = out.map((m) => (m.type === "response" ? `response:${m.command}` : m.event));
  assertEqual(names[0], "response:stepIn");
  assert(out.some((m) => m.event === "output" && m.body.category === "stderr" && /boom/.test(m.body.output)), JSON.stringify(out));
  assertEqual(out.find((m) => m.event === "stopped").body.reason, "exception");
  assert(out.filter((m) => m.type === "response" && !m.success && /unsupported/.test(m.message)).length === 2, JSON.stringify(out));
});

test("adapter: responses precede the stops they cause", async () => {
  const { req, out } = await adapter();
  await req("initialize", { adapterID: "necro", linesStartAt1: true });
  const launching = req("launch", { program: FIXTURE, stopOnEntry: true });
  await req("configurationDone");
  await launching;
  await sleep(50);
  const idx = (pred) => out.findIndex(pred);
  const stop = idx((m) => m.event === "stopped");
  assert(stop > idx((m) => m.command === "configurationDone"), "configurationDone before the entry stop");
  assert(stop > idx((m) => m.command === "launch"), "launch before the entry stop");
  const n = out.length;
  await req("stepIn", { threadId: 1 });
  await sleep(50);
  const rest = out.slice(n);
  assert(rest.findIndex((m) => m.command === "stepIn") < rest.findIndex((m) => m.event === "stopped"), JSON.stringify(rest.map((m) => m.command || m.event)));
});

test("adapter: a seek from the Machine panel, with no request of its own, reaches VS Code as a stop", async () => {
  const { a, req, event, out } = await adapter();
  await req("initialize", { adapterID: "necro", linesStartAt1: true });
  const launching = req("launch", { program: FIXTURE, stopOnEntry: true });
  await req("configurationDone");
  await launching;
  await event("stopped");
  // running: the panel calls the engine directly, as debug.js's relay does
  await req("continue", { threadId: 1 });
  await sleep(30);
  const n = out.length;
  await a.client.call("seek", { cycle: 12 });
  const stopped = await event("stopped", n);
  assertEqual(stopped.body.reason, "goto");
  assertEqual(stopped.body.threadId, 1);
  const status = out.slice(n).find((m) => m.event === "necro/status");
  assertEqual(status.body.cycle, 12);
  assertEqual(out.slice(n).filter((m) => m.event === "stopped").length, 1, "the seek is the only stop");
  const { stackFrames } = await req("stackTrace", { threadId: 1 });
  assert(stackFrames.length > 0, "the Call Stack follows");
});

test("adapter: a filter named twice is set once", async () => {
  const { Adapter } = await import(dap("adapter.mjs"));
  const calls = [];
  const client = { onEvent() {}, close() {}, call: async (m, p) => { calls.push([m, p]); return []; } };
  const a = new Adapter({ client, send() {} });
  a.markLoaded();
  await a.handle({ seq: 1, type: "request", command: "setExceptionBreakpoints", arguments: { filters: ["unmapped", "irq"], filterOptions: [{ filterId: "irq", condition: "3" }, { filterId: "unmapped" }] } });
  assertEqual(calls[0][1].filters, ["unmapped", "irq"]);
});

test("adapter: once disconnected, terminated or ended, it sends nothing more", async () => {
  const { Adapter } = await import(dap("adapter.mjs"));
  for (const how of ["disconnect", "terminate", "engine"]) {
    const out = [];
    let fire;
    const client = { onEvent: (f) => (fire = f), close() {}, call: async (m) => { if (m === "stepIn") { await sleep(10); throw new Error("late"); } } };
    const a = new Adapter({ client, send: (m) => out.push(m) });
    await a.handle({ seq: 1, type: "request", command: "stepIn", arguments: {} });
    if (how === "engine") fire("terminated", {}); else await a.handle({ seq: 2, type: "request", command: how, arguments: {} });
    const n = out.length;
    fire("stopped", { reason: "step" });
    fire("output", { text: "x" });
    await sleep(40);
    assertEqual(out.length, n, `${how}: nothing after close (${JSON.stringify(out.slice(n))})`);
  }
});

test("engine: a snapshot carries the state, the views' memories and a timeline window", async () => {
  const { s } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  s.setBreakpoints({ file: FIXTURE, lines: [at("after")] });
  await s.continue();
  const lanes = s.lanes();
  assert(lanes.includes("Audio"), `lanes ${lanes}`);
  const snap = s.snapshot({ views: ["gpu", "spu", "pad"], timeline: { from: 0, to: 2000, width: 100, lanes } });
  assertEqual(snap.memories.vram.length, 1024 * 1024, "the GPU's VRAM, by its space");
  assertEqual(snap.memories.spu.length, 512 * 1024);
  assertEqual(Object.keys(snap.memories).length, 2, "a view without a memory gets none");
  assert(Array.isArray(snap.timeline.events.runs), "events");
  assertEqual(snap.timeline.peaks.length, 100 * 4);
  assertEqual(snap.state.cycle, s.status().cycle);
});

test("engine: seeking is a stop the debugger views follow; buttons are recorded", async () => {
  const { s, stops } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  s.setBreakpoints({ file: FIXTURE, lines: [at("after")] });
  await s.continue();
  await s.seek({ cycle: 10 });
  assertEqual(stops().at(-1).reason, "goto");
  assertEqual(s.status().cycle, 10);
  s.setButtons({ buttons: 0x4000 });
  s.stepIn();
  assertEqual(s.snapshot({}).state.pad, 16384, "the pad holds what was set");
  s.setBreakpoints({ file: FIXTURE, lines: [] });
  const running = s.continue(); // the program loops: let it make some sound, then pause
  await new Promise((r) => setTimeout(r, 100));
  s.pause();
  await running;
  const a = s.audio({ from: 0, to: s.status().cycle });
  assert(a.length > 0 && a.length % 2 === 0, `audio ${a.length}`);
});

test("engine: seek while running pauses first", async () => {
  const { s, stops } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  const running = s.continue();
  await new Promise((r) => setTimeout(r, 50));
  await s.seek({ cycle: 5 });
  await running;
  assertEqual(stops().at(-1).reason, "goto");
  assertEqual(s.status().cycle, 5);
  assert(!stops().some((x) => x.reason === "pause"), "no pause stop");
});

test("engine: a seek during Step Over ends it, and is the only stop", async () => {
  const { s, stops } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  s.setBreakpoints({ file: FIXTURE, lines: [at("call")] });
  await s.continue(); // at the call: Step Over runs to its return address
  const before = stops().length;
  const over = s.next();
  await s.seek({ cycle: 7 });
  await over;
  const later = stops().slice(before);
  assertEqual(later.at(-1).reason, "goto");
  assertEqual(s.status().cycle, 7);
  assert(!later.some((x) => x.reason === "pause"), "no pause stop");
});

test("engine: an Amiga listing reaches the machine and the line map with the addresses the CPU sees", async () => {
  // the Amiga has no VS Code description yet: borrow the PlayStation's to get past describe
  const program = join(root, "examples", "amiga", "bounce.s");
  let loaded;
  const necro = { Debugger: {
    describe: () => host.necro.Debugger.describe("psx"),
    listing: (...a) => host.necro.Debugger.listing(...a),
    load: (t, exe, listing, o) => { loaded = listing; return host.necro.Debugger.load(t, exe, listing, o); },
  } };
  const s = new Session({ necro, prepare: host.prepare, emit: () => {} });
  await s.launch({ program, target: "amiga", stopOnEntry: true }).catch(() => {}); // the borrowed frames do not fit
  const raw = host.prepare({ program, target: "amiga" }).listing.find((e) => e.length);
  const first = loaded.find((e) => e.length);
  assertEqual(raw.address, 0, "the assembler lists the hunk from 0");
  assert(first.address >= 0x400, `loaded at the hunk's runtime address: ${first.address.toString(16)}`);
  assertEqual(s.code.get(String(program).replace(/\\/g, "/").toLowerCase()).get(first.line)[0].address, first.address, "the line map");
});

// ---------------------------------------------------------------- the Mega Drive

const MD_FIXTURE = join(here, "fixtures", "calls.genesis.s");
const mdLines = readFileSync(MD_FIXTURE, "utf8").split(/\r?\n/);
const mdAt = (marker) => mdLines.findIndex((l) => l.includes("@" + marker + " ") || l.endsWith("@" + marker)) + 1;

function mdEngine() {
  const e = engine();
  return { ...e, launch: (args = {}) => e.s.launch({ program: MD_FIXTURE, stopOnEntry: true, ...args }) };
}

test("engine (Mega Drive): launch describes it, keeps the target and stops on the first instruction", async () => {
  const { s, stops, top, launch } = mdEngine();
  const { description, target } = await launch();
  assertEqual(description.machine, "genesis");
  assertEqual(target, "genesis");
  assertEqual(stops().map((x) => x.reason), ["entry"]);
  assert(top() && top().line > 0 && top().file === MD_FIXTURE, `past the reset, on a line: ${JSON.stringify(top())}`);
  assertEqual(s.lanes()[0], "68k", "the target's lanes");
});

test("engine (Mega Drive): a breakpoint stops on its line, the scopes are the description's", async () => {
  const { s, stops, top, launch } = mdEngine();
  await launch();
  s.setFilters({ filters: ["unmapped", "tmss"] });
  s.setBreakpoints({ file: MD_FIXTURE, lines: [mdAt("after")] });
  await s.continue();
  assertEqual(stops().at(-1).reason, "breakpoint");
  assertEqual(top().line, mdAt("after"), "the instruction that retired is the top frame");
  assertEqual(top().name.split(" ")[0], "retired");
  const scopes = s.scopes();
  assertEqual(scopes.map((x) => x.name), ["68000", "Status", "VDP", "Z80", "YM2612", "PSG", "Pad"]);
  const cpu = s.variables({ ref: scopes[0].ref });
  const d = s.variables({ ref: cpu.find((v) => v.name === "d").ref });
  assertEqual(d[1].value, "0000002A", "d1 = 21 doubled");
  assertEqual(d[2].value, "0000002A", "copied into d2");
  const ym = s.variables({ ref: scopes.find((x) => x.name === "YM2612").ref }).map((v) => v.name);
  assert(ym.includes("channels") && ym.includes("timers"), `the YM2612's members: ${ym}`);
  const psg = s.variables({ ref: scopes.find((x) => x.name === "PSG").ref }).map((v) => v.name);
  assert(psg.includes("tones") && psg.includes("noise"), `the PSG's members: ${psg}`);
  assertEqual(s.variables({ ref: scopes.find((x) => x.name === "Pad").ref }).map((v) => v.name), ["pad"]);
});

test("engine (Mega Drive): step over a bsr lands after it; step out returns to the caller", async () => {
  const { s, top, launch } = mdEngine();
  await launch();
  s.setBreakpoints({ file: MD_FIXTURE, lines: [mdAt("call")] });
  await s.continue();
  assertEqual(top().line, mdAt("call"), "at the bsr");
  s.setBreakpoints({ file: MD_FIXTURE, lines: [] });
  await s.next();
  assertEqual(top().line, mdAt("after"), "over the call");

  const b = mdEngine();
  await b.launch();
  b.s.setBreakpoints({ file: MD_FIXTURE, lines: [mdAt("double")] });
  await b.s.continue();
  assertEqual(b.top().line, mdAt("double"), "in the callee");
  b.s.setBreakpoints({ file: MD_FIXTURE, lines: [] });
  await b.s.stepOut();
  assertEqual(b.top().line, mdAt("after"), "back in the caller, after the call");
  b.s.stepIn();
  assertEqual(b.top().line, mdAt("loop"), "step in: the next instruction");
});

test("engine (Mega Drive): Step Out stopped on the rts lands after the call", async () => {
  const { s, top, launch } = mdEngine();
  await launch();
  s.setBreakpoints({ file: MD_FIXTURE, lines: [mdAt("return")] });
  await s.continue();
  assertEqual(top().line, mdAt("return"), "the rts has run");
  s.setBreakpoints({ file: MD_FIXTURE, lines: [] });
  const t0 = Date.now();
  await s.stepOut();
  assertEqual(top().line, mdAt("after"), "the caller's next instruction, not its caller's return");
  assert(Date.now() - t0 < 1000, `promptly: ${Date.now() - t0} ms`);
});

test("engine (Mega Drive): Step Over on a branch to itself is one step", async () => {
  const { s, top, stops, launch } = mdEngine();
  await launch();
  s.setBreakpoints({ file: MD_FIXTURE, lines: [mdAt("loop")] });
  await s.continue();
  assertEqual(top().line, mdAt("loop"));
  const cycle = s.status().cycle, t0 = Date.now();
  await s.next();
  assert(Date.now() - t0 < 1000, `promptly: ${Date.now() - t0} ms`);
  assertEqual(stops().at(-1).reason, "step");
  assertEqual(top().line, mdAt("loop"), "still the loop");
  assert(s.status().cycle - cycle < 100, `one instruction: ${s.status().cycle - cycle} cycles`);
});

test("engine (Mega Drive): a Step Out that never returns runs like Continue, and Pause stops it", async () => {
  const { s, stops, events, launch } = mdEngine();
  await launch();
  s.setBreakpoints({ file: MD_FIXTURE, lines: [mdAt("loop")] });
  await s.continue();
  s.setBreakpoints({ file: MD_FIXTURE, lines: [] });
  const n = events.length;
  const out = s.stepOut(); // the main loop returns nowhere
  await sleep(100);
  s.pause();
  await out;
  assertEqual(stops().at(-1).reason, "pause");
  assert(events.slice(n).some((e) => e.event === "status"), "status while it runs");
  assertEqual(s.temp.length, 0, "the return breakpoint is gone");
});

test("engine: the PlayStation's entry stop stays at cycle 0", async () => {
  const { s, stops } = engine();
  await s.launch({ program: FIXTURE, stopOnEntry: true });
  assertEqual(stops().map((x) => x.reason), ["entry"]);
  assertEqual(s.status().cycle, 0);
});

test("engine (Mega Drive): the snapshot carries the VDP's memories and the Z80's disassembly; hovers read big-endian", async () => {
  const { s, launch } = mdEngine();
  await launch();
  const snap = s.snapshot({ views: ["vdp", "z80", "sound"], timeline: null });
  assertEqual(Object.keys(snap.memories).sort(), ["cram", "frame", "vram", "vsram"]);
  assertEqual([snap.memories.vram.length, snap.memories.cram.length, snap.memories.vsram.length, snap.memories.frame.length], [65536, 128, 80, 153600]);
  const lines = snap.disassembly.z80;
  assertEqual(lines.length, 24);
  assertEqual(lines[0].pc, snap.state.z80.instr.pc, "at reset nothing comes before the PC");
  assertEqual(Object.keys(s.snapshot({ views: ["sound"] }).disassembly).length, 0, "only the view that asks for it");
  const r = host.prepare({ program: MD_FIXTURE });
  const h = s.evaluate({ expression: "double" });
  const addr = r.symbols.double >>> 0;
  // double: move.l d0,d1 ($2200) then add.l d1,d1 ($D281)
  assert(h.result.endsWith(": 2200D281"), h.result);
  assertEqual(h.memoryReference, addr.toString(16).toUpperCase().padStart(8, "0"));
});

test("engine (Mega Drive): the panel's breakpoints are armed with the others, by view", async () => {
  const calls = [];
  const { s } = wrapped(spy(calls));
  await s.launch({ program: MD_FIXTURE, stopOnEntry: true });
  s.setPanelBreakpoints({ owner: "md-z80", list: ["z80pc:0038", "z80int"] });
  s.setPanelBreakpoints({ owner: "md-sound", list: ["ymtimer:A"] });
  assert(["z80pc:0038", "z80int", "ymtimer:A"].every((b) => calls.at(-1).includes(b)), `${calls.at(-1)}`);
  s.setPanelBreakpoints({ owner: "md-z80", list: [] });
  assert(!calls.at(-1).includes("z80int") && calls.at(-1).includes("ymtimer:A"), `${calls.at(-1)}`);
  let err = "";
  try { s.setPanelBreakpoints({ owner: "md-z80", list: ["nonsense"] }); } catch (e) { err = String(e); }
  assert(err.includes("nonsense"), err);
  s.setPanelBreakpoints({ owner: null });
  assert(!calls.at(-1).includes("ymtimer:A"), "the panel closed: none of its breakpoints");
});

test("adapter (Mega Drive): launch, the description's filters, scopes, and a step over a bsr", async () => {
  const { a, req, event, out } = await adapter("genesis");
  const caps = await req("initialize", { adapterID: "necro", linesStartAt1: true });
  const ids = caps.exceptionBreakpointFilters.map((f) => f.filter);
  for (const id of ["unmapped", "tmss", "irq", "vdpreg", "dma", "z80pc", "z80int", "z80bank", "ymkey", "ymtimer"]) assert(ids.includes(id), `${id} in ${ids}`);
  assert(caps.exceptionBreakpointFilters.find((f) => f.filter === "z80pc").supportsCondition, "z80pc takes an address");
  const launching = req("launch", { program: MD_FIXTURE, stopOnEntry: true });
  await req("setBreakpoints", { source: { path: MD_FIXTURE }, breakpoints: [{ line: mdAt("call") }] });
  await req("setExceptionBreakpoints", { filters: ["unmapped", "tmss"] });
  await req("configurationDone");
  await launching;
  assertEqual(a.target, "genesis", "the launch's target is kept");
  await event("stopped");
  let n = out.length;
  await req("continue", { threadId: 1 });
  assertEqual((await event("stopped", n)).body.reason, "breakpoint");
  let { stackFrames } = await req("stackTrace", { threadId: 1 });
  assertEqual(stackFrames[0].line, mdAt("call"));
  const { scopes } = await req("scopes", { frameId: 0 });
  assertEqual(scopes.map((x) => x.name), ["68000", "Status", "VDP", "Z80", "YM2612", "PSG", "Pad"]);
  const { variables } = await req("variables", { variablesReference: scopes[0].variablesReference });
  assert(variables.some((v) => v.name === "sr") && variables.some((v) => v.name === "retired"), JSON.stringify(variables.map((v) => v.name)));
  await req("setBreakpoints", { source: { path: MD_FIXTURE }, breakpoints: [] });
  n = out.length;
  await req("next", { threadId: 1 });
  assertEqual((await event("stopped", n)).body.reason, "step");
  ({ stackFrames } = await req("stackTrace", { threadId: 1 }));
  assertEqual(stackFrames[0].line, mdAt("after"), "after the bsr");
});

// ---------------------------------------------------------------- the Neo Geo

const NEO_FIXTURE = join(here, "fixtures", "calls.neogeo.s");
const neoLines = readFileSync(NEO_FIXTURE, "utf8").split(/\r?\n/);
const neoAt = (marker) => neoLines.findIndex((l) => l.includes("@" + marker + " ") || l.endsWith("@" + marker)) + 1;

function neoEngine() {
  const e = engine();
  return { ...e, launch: (args = {}) => e.s.launch({ program: NEO_FIXTURE, stopOnEntry: true, ...args }) };
}

test("engine (Neo Geo): the file name's target, stopped on the program's first instruction, its scopes", async () => {
  const { s, stops, top, launch } = neoEngine();
  const { description, target } = await launch();
  assertEqual([description.machine, target], ["neogeo", "neogeo"]);
  assertEqual(stops().map((x) => x.reason), ["entry"]);
  s.setBreakpoints({ file: NEO_FIXTURE, lines: [neoAt("after")] });
  await s.continue();
  assertEqual(top().line, neoAt("after"), "on the line, past the system ROM's start");
  const scopes = s.scopes();
  const cpu = s.variables({ ref: scopes[0].ref });
  assertEqual(s.variables({ ref: cpu.find((v) => v.name === "d").ref })[1].value, "0000002A", "d1 = 21 doubled");
  for (const sc of scopes) assert(s.variables({ ref: sc.ref }).length > 0, `${sc.name} has members`);
  assertEqual(s.lanes()[0], host.necro.Debugger.lanes("neogeo")[0], "the target's lanes");
});

test("engine (Neo Geo): the launch's model, region and DIP switches; a wrong one says why", async () => {
  const { s, launch } = neoEngine();
  await launch({ model: "mvs", region: "japan", dips: 0x41 });
  const { state } = s.snapshot({});
  assertEqual([state.options.model, state.options.region, state.options.dips, state.audiorate], ["mvs", "japan", 0x41, 55556]);
  for (const [opts, want] of [
    [{ model: "cd" }, /^launch: .*cd/], [{ region: "export" }, /^launch: .*export/], [{ dips: 256 }, /^launch: dips/],
    [{ dips: "1" }, /^launch: "dips" must be a number/], [{ system: join(here, "none.rom") }, /^launch: no system ROM at /],
    [{ lo: NEO_FIXTURE }, /^launch: .*bytes, not 64 KB/],
  ]) {
    let err = "";
    try { await neoEngine().launch(opts); } catch (e) { err = e.message; }
    assert(want.test(err), `${JSON.stringify(opts)}: ${err}`);
  }
});

test("engine (Neo Geo): step over a bsr, into it and out of it", async () => {
  const { s, top, launch } = neoEngine();
  await launch();
  s.setBreakpoints({ file: NEO_FIXTURE, lines: [neoAt("call")] });
  await s.continue();
  await s.next();
  assertEqual(top().line, neoAt("after"), "over it");
  const b = neoEngine();
  await b.launch();
  b.s.setBreakpoints({ file: NEO_FIXTURE, lines: [neoAt("double")] });
  await b.s.continue();
  assertEqual(b.top().line, neoAt("double"), "in it");
  await b.s.stepOut();
  assertEqual(b.top().line, neoAt("after"), "back in the caller, after the call");
});

test("engine (Neo Geo): a snapshot brings the ROMs' ranges asked for, and a card's bytes go in at once", async () => {
  const { s, launch } = neoEngine();
  await launch();
  assertEqual(s.snapshot({}).ranges, undefined, "none asked for");
  const { ranges } = s.snapshot({ ranges: [{ space: "crom", addr: 128, len: 4 }, { space: "vrom", addr: 0, len: 2 }, { space: "crom", addr: 0, len: 1 << 28 }, { space: "ram", addr: 0, len: 4 }] });
  assertEqual(ranges.map((r) => [r.space, [...r.bytes]]), [["crom", [0x55, 0x55, 0x55, 0x55]], ["vrom", [0x17, 0x17]], ["crom", []]], "the fixed memories' alone; too long, none");
  s.setInputs({ list: [[0x1000, 7], [0x1001, 9], [3, 1]] });
  s.stepIn();
  const snap = s.snapshot({ views: ["system"] });
  assert(snap.state.card.inserted, "the card is in");
  assertEqual([...snap.memories.card.subarray(0, 2)], [7, 9]);
});

test("adapter (Neo Geo): launch, the description's filters, a stop on the line", async () => {
  const { a, req, event, out } = await adapter("neogeo");
  const caps = await req("initialize", { adapterID: "necro", linesStartAt1: true });
  const ids = caps.exceptionBreakpointFilters.map((f) => f.filter);
  for (const id of ["unmapped", "vramfast", "watchdog", "irq", "lspcreg", "z80pc", "soundcmd", "fmkey", "adpcma"]) assert(ids.includes(id), `${id} in ${ids}`);
  const launching = req("launch", { program: NEO_FIXTURE, stopOnEntry: true, model: "mvs" });
  await req("setBreakpoints", { source: { path: NEO_FIXTURE }, breakpoints: [{ line: neoAt("call") }] });
  await req("configurationDone");
  await launching;
  assertEqual(a.target, "neogeo");
  await event("stopped");
  const n = out.length;
  await req("continue", { threadId: 1 });
  assertEqual((await event("stopped", n)).body.reason, "breakpoint");
  assertEqual((await req("stackTrace", { threadId: 1 })).stackFrames[0].line, neoAt("call"));
});

// ---------------------------------------------------------------- the 6502 machines

/** Each machine's fixture (tools/editors/fixtures/calls.<target>.s, the file name choosing the
 *  target) and the names of its scopes. */
const MOS = {
  nes: ["6502", "Status", "PPU", "APU", "Input"],
  atari2600: ["6502", "Status", "TIA", "Audio", "RIOT", "Input"],
  apple2: ["6502", "Status", "Video", "Speaker", "Input", "Program"],
  c64: ["6502", "Status", "VIC-II", "SID", "CIA 1", "CIA 2", "Banking", "Input", "Program"],
};

/** An engine on `target`'s fixture: `at(marker)` its lines, `launch()` stops on entry. */
function mosEngine(target) {
  const file = join(here, "fixtures", `calls.${target}.s`);
  const lines = readFileSync(file, "utf8").split(/\r?\n/);
  const e = engine();
  const at = (marker) => lines.findIndex((l) => l.includes("@" + marker + " ") || l.endsWith("@" + marker)) + 1;
  return { ...e, file, at, launch: (args = {}) => e.s.launch({ program: file, stopOnEntry: true, ...args }) };
}

test("engine (Apple II, C64): the real ROMs of the launch configuration reach the machine", async () => {
  const dir = mkdtempSync(join(tmpdir(), "necro-roms-"));
  const file = (name, size) => { const f = join(dir, name); writeFileSync(f, new Uint8Array(size)); return f; };
  let err = "";
  try { await mosEngine("apple2").launch({ charrom: file("short.rom", 100) }); } catch (e) { err = String(e); }
  assert(err.includes("512 or 2048"), "the Apple II's character ROM is the one given: " + err);
  err = "";
  try { await mosEngine("c64").launch({ kernal: join(dir, "none.rom") }); } catch (e) { err = String(e); }
  assert(err.includes("no kernal ROM at"), "a missing file: " + err);
  const c = mosEngine("c64");
  await c.launch({ chargen: file("chargen.rom", 4096) });
  assertEqual(c.s.snapshot({}).state.rom, "stub", "Commodore's character ROM alone: the stub KERNAL still");
  for (const [key, size] of [["kernal", 8192], ["basic", 8192]]) {
    err = "";
    try { await mosEngine("c64").launch({ [key]: file(key + ".rom", 10) }); } catch (e) { err = String(e); }
    assert(err.includes(String(size)), `the ${key} given is the one loaded: ${err}`);
  }
});

/** `name`'s value in a variables list. */
const valueOf = (vars, name) => vars.find((v) => v.name === name)?.value;

for (const [target, scopeNames] of Object.entries(MOS)) {
  test(`engine (${target}): launch describes it from the file name and stops past the RESET sequence`, async () => {
    const { s, stops, top, launch } = mosEngine(target);
    const { description, target: t } = await launch();
    assertEqual([description.machine, t], [target, target]);
    assertEqual(description.addressDigits, 4);
    assertEqual(stops().map((x) => x.reason), ["entry"]);
    assert(top() && !top().sequence, `an instruction, not the RESET sequence: ${JSON.stringify(top())}`);
    assertEqual(s.lanes()[0], "6502", "the target's lanes");
  });

  test(`engine (${target}): a breakpoint stops on its line, with the CPU's and the chips' scopes`, async () => {
    const { s, stops, top, at, file, launch } = mosEngine(target);
    await launch();
    assertEqual(s.setBreakpoints({ file, lines: [at("after")] }), [{ line: at("after"), verified: true }]);
    await s.continue();
    assertEqual(stops().at(-1).reason, "breakpoint");
    assertEqual(top().line, at("after"), "the instruction that retired is the top frame");
    assertEqual(top().name, "retired TAX");
    const scopes = s.scopes();
    assertEqual(scopes.map((x) => x.name), scopeNames);
    const cpu = s.variables({ ref: scopes[0].ref });
    assertEqual([valueOf(cpu, "a"), valueOf(cpu, "x")], ["2A", "2A"], "21 doubled, copied into X");
    const pc = cpu.find((v) => v.name === "pc");
    assertEqual(pc.memoryReference, pc.value, "a 4-digit address is a memory reference");
    assertEqual(cpu.find((v) => v.name === "a").memoryReference, undefined, "a byte is not");
    for (const sc of scopes.slice(2)) assert(s.variables({ ref: sc.ref }).length > 0, `${sc.name} has members`);
  });

  test(`engine (${target}): step in, over and out across a JSR`, async () => {
    const { s, top, at, file, launch } = mosEngine(target);
    await launch();
    s.setBreakpoints({ file, lines: [at("call")] });
    await s.continue();
    assertEqual(top().line, at("call"), "at the JSR");
    s.setBreakpoints({ file, lines: [] });
    s.stepIn();
    assertEqual(top().line, at("double"), "step in: the subroutine's first instruction");
    assertEqual(valueOf(s.variables({ ref: s.scopes()[0].ref }), "s"), "FD", "the return address on the stack");
    await s.stepOut();
    assertEqual(top().line, at("after"), "step out: the instruction after the JSR");
    assertEqual(valueOf(s.variables({ ref: s.scopes()[0].ref }), "s"), "FF", "the stack as before the call");

    const b = mosEngine(target);
    await b.launch();
    b.s.setBreakpoints({ file, lines: [at("call")] });
    await b.s.continue();
    b.s.setBreakpoints({ file, lines: [] });
    await b.s.next();
    assertEqual(b.top().line, at("after"), "step over: the subroutine run through");

    const c = mosEngine(target);
    await c.launch();
    c.s.setBreakpoints({ file, lines: [at("return")] });
    await c.s.continue();
    assertEqual(c.top().line, at("return"), "the RTS has run");
    c.s.setBreakpoints({ file, lines: [] });
    await c.s.stepOut();
    assertEqual(c.top().line, at("after"), "Step Out on the RTS: the caller's next instruction");
  });

  test(`engine (${target}): the audio plays, and hovers show a byte and a word`, async () => {
    const { s, launch, file } = mosEngine(target);
    await launch();
    const running = s.continue(); // the program loops, making its sound: let it, then pause
    await sleep(200);
    s.pause();
    await running;
    const a = s.audio({ from: 0, to: s.status().cycle });
    assert(a.length > 0 && a.length % 2 === 0, `audio ${a.length}`);
    assert(a.some((x) => x !== 0), "not silence");
    const addr = host.prepare({ program: file }).symbols.double >>> 0;
    const h = s.evaluate({ expression: "double" });
    const hex = addr.toString(16).toUpperCase().padStart(4, "0");
    // double: ASL A ($0A), then RTS ($60)
    assertEqual(h, { result: `double = ${hex}: 0A (word 600A)`, memoryReference: hex });
  });
}

test("engine (2600): the console switches are set from the cursor on", async () => {
  const { s, launch } = mosEngine("atari2600");
  await launch();
  s.setInput({ port: 1, value: 4 }); // B/W
  s.stepIn();
  assertEqual(parseInt(s.snapshot({}).state.input.switches, 16), 4);
});

test("engine (Apple II, C64): keys are typed while running, one a chunk; paused, they wait", async () => {
  const a = mosEngine("apple2");
  await a.launch();
  assertEqual(a.s.typeKeys({ list: [[0, 0xC1]] }), true, "paused: queued for the run");
  assertEqual(a.s.typed.length, 1, "waiting");
  let running = a.s.continue();
  await sleep(20);
  assertEqual(a.s.typeKeys({ list: [[0, 0xC1]] }), true);
  await sleep(100);
  a.s.pause();
  await running;
  assertEqual(a.s.snapshot({}).state.keyboard.latch, "C1", "A, with the strobe bit");
  assertEqual(a.s.typed.length, 0);

  const c = mosEngine("c64");
  await c.launch();
  running = c.s.continue();
  await sleep(20);
  const { keyOf } = await import("file://" + join(root, "web", "c64-view.js").replace(/\\/g, "/"));
  c.s.typeKeys({ list: keyOf({ code: "KeyA", repeat: false }, true) });
  await sleep(100);
  c.s.pause();
  await running;
  assertEqual(c.s.snapshot({}).state.input.keys.length, 1, "the key held in the matrix");
  // let go while paused (after a breakpoint, say): it reaches the machine when it runs again
  c.s.typeKeys({ list: keyOf({ code: "KeyA" }, false) });
  running = c.s.continue();
  await sleep(100);
  c.s.pause();
  await running;
  assertEqual(c.s.snapshot({}).state.input.keys, [], "A let go");
});

test("adapter (6502 machines): launch, the filters, a breakpoint's stop, scopes and a step over a JSR", async () => {
  for (const [target, scopeNames] of Object.entries(MOS)) {
    const { file, at } = mosEngine(target);
    const { a, req, event, out } = await adapter(target);
    const caps = await req("initialize", { adapterID: "necro", linesStartAt1: true });
    assert(caps.exceptionBreakpointFilters.length > 0, `${target}: its filters`);
    const launching = req("launch", { program: file, stopOnEntry: true });
    await req("setBreakpoints", { source: { path: file }, breakpoints: [{ line: at("call") }] });
    await req("configurationDone");
    await launching;
    assertEqual(a.target, target);
    await event("stopped");
    let n = out.length;
    await req("continue", { threadId: 1 });
    assertEqual((await event("stopped", n)).body.reason, "breakpoint", target);
    let { stackFrames } = await req("stackTrace", { threadId: 1 });
    assertEqual(stackFrames[0].line, at("call"), target);
    const { scopes } = await req("scopes", { frameId: 0 });
    assertEqual(scopes.map((x) => x.name), scopeNames);
    await req("setBreakpoints", { source: { path: file }, breakpoints: [] });
    n = out.length;
    await req("next", { threadId: 1 });
    assertEqual((await event("stopped", n)).body.reason, "step");
    ({ stackFrames } = await req("stackTrace", { threadId: 1 }));
    assertEqual(stackFrames[0].line, at("after"), `${target}: after the JSR`);
    const { result } = await req("evaluate", { expression: "double", context: "hover" });
    assert(/^double = [0-9A-F]{4}: 0A \(word 600A\)$/.test(result), result);
    await req("disconnect");
  }
});

test("adapter: a target the debugger does not describe answers the launch with an error", async () => {
  const { Adapter } = await import(dap("adapter.mjs"));
  const { describeTarget } = await import(dap("session.mjs"));
  let err = "";
  try { describeTarget(host.necro, "gameboy"); } catch (e) { err = e.message; }
  assertEqual(err, "the VS Code debugger does not describe 'gameboy' yet");
  // a description without what the adapter needs is no TypeError either
  const partial = { Debugger: { describe: () => JSON.stringify({ audio: { cycles: 1, rate: 1 } }) } };
  err = "";
  try { describeTarget(partial, "x"); } catch (e) { err = e.message; }
  assertEqual(err, "the VS Code debugger does not describe 'x' yet");
  for (const opts of [{ error: "the VS Code debugger does not describe 'gameboy' yet" }, { description: { audio: {} } }]) {
    const out = [];
    const client = { onEvent() {}, close() {}, call: async (m) => { if (m === "launch") throw new Error("the VS Code debugger does not describe 'gameboy' yet"); } };
    const a = new Adapter({ client, send: (m) => out.push(m), ...opts });
    await a.handle({ seq: 1, type: "request", command: "initialize", arguments: {} });
    const init = out.find((m) => m.command === "initialize");
    assert(init.success && init.body.exceptionBreakpointFilters.length === 0, JSON.stringify(init));
    await a.handle({ seq: 2, type: "request", command: "launch", arguments: { program: MD_FIXTURE } });
    const launch = out.find((m) => m.command === "launch");
    assertEqual(launch.success, false);
    assertEqual(launch.message, "the VS Code debugger does not describe 'gameboy' yet");
  }
});

test("necro-dap: --target without a description answers the launch with a DAP error", async () => {
  const { spawn } = await import("node:child_process");
  const p = spawn(process.execPath, [join(root, "editors", "vscode", "dap", "necro-dap.mjs"), "--target", "gameboy"], { stdio: ["pipe", "pipe", "inherit"] });
  let buf = Buffer.alloc(0);
  const msgs = [];
  let wake = () => {};
  p.stdout.on("data", (d) => {
    buf = Buffer.concat([buf, d]);
    for (;;) {
      const h = buf.indexOf("\r\n\r\n");
      if (h < 0) break;
      const len = Number(/Content-Length: (\d+)/i.exec(buf.subarray(0, h).toString())[1]);
      if (buf.length < h + 4 + len) break;
      msgs.push(JSON.parse(buf.subarray(h + 4, h + 4 + len).toString()));
      buf = buf.subarray(h + 4 + len);
      wake();
    }
  });
  const send = (seq, command, args) => {
    const body = JSON.stringify({ seq, type: "request", command, arguments: args });
    p.stdin.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
  };
  const until = async (pred) => { for (;;) { const m = msgs.find(pred); if (m) return m; await new Promise((r) => (wake = r)); } };
  try {
    send(1, "initialize", { adapterID: "necro", linesStartAt1: true });
    const init = await until((m) => m.request_seq === 1);
    assertEqual(init.success, true);
    send(2, "launch", { program: FIXTURE });
    const launch = await until((m) => m.request_seq === 2);
    assertEqual(launch.success, false);
    assertEqual(launch.message, "the VS Code debugger does not describe 'gameboy' yet");
  } finally {
    p.kill();
  }
});

// ---------------------------------------------------------------- the Master System

const SMS_FIXTURE = join(here, "fixtures", "calls.sms.s");
const smsLines = readFileSync(SMS_FIXTURE, "utf8").split(/\r?\n/);
const smsAt = (marker) => smsLines.findIndex((l) => l.includes("@" + marker + " ") || l.endsWith("@" + marker)) + 1;

function smsEngine() {
  const e = engine();
  return { ...e, launch: (args = {}) => e.s.launch({ program: SMS_FIXTURE, stopOnEntry: true, ...args }) };
}

test("engine (Master System): launch with the header's options, stopped on the first instruction", async () => {
  const { s, stops, top, launch } = smsEngine();
  const { description, target } = await launch();
  assertEqual(description.machine, "sms");
  assertEqual(target, "sms");
  assertEqual(stops().map((x) => x.reason), ["entry"]);
  assert(top() && top().line > 0 && top().file === SMS_FIXTURE, `on a line: ${JSON.stringify(top())}`);
  const { state } = s.snapshot({});
  const r = host.prepare({ program: SMS_FIXTURE });
  assertEqual(state.options, JSON.parse(host.necro.Debugger.sms_defaults(r.exe)), "the header's defaults");
  assertEqual(state.options, { model: "sms2", video: "ntsc", region: "export", fm: false });
  assertEqual(state.audiorate, 49716);
  assertEqual(s.lanes()[0], host.necro.Debugger.lanes("sms")[0], "the target's lanes");
});

test("engine (Master System): the launch's model, video, region and FM reach the machine", async () => {
  const { s, launch } = smsEngine();
  await launch({ model: "sms1", video: "pal", region: "japan", fm: true });
  const { state } = s.snapshot({});
  assertEqual(state.options, { model: "sms1", video: "pal", region: "japan", fm: true });
  assertEqual(state.audiorate, 49262, "PAL's audio rate");
  const gg = smsEngine();
  await gg.launch({ model: "gg" });
  assertEqual(gg.s.snapshot({}).state.options, { model: "gg", video: "ntsc", region: "export", fm: false }, "the rest from the header");
  // a Japanese Master System's header (region code 3, FM on): the Game Gear alone takes no FM
  const japan = engine();
  const program = join(here, "..", "..", "examples", "sms", "fm.s");
  await japan.s.launch({ program, target: "sms", stopOnEntry: true, model: "gg" });
  assertEqual(japan.s.snapshot({}).state.options, { model: "gg", video: "ntsc", region: "japan", fm: false }, "no FM, the header's region");
});

test("engine (Master System): an option the machine can't have is a clear launch error", async () => {
  const cases = [
    [{ model: "gg", video: "pal" }, "launch: the Game Gear has no PAL model: its timing is NTSC's everywhere (video: ntsc)"],
    [{ model: "gg", fm: true }, "launch: the Game Gear has no FM sound unit (fm: false)"],
    [{ model: "gg", fm: true, program: join(here, "..", "..", "examples", "sms", "fm.s"), target: "sms" }, "launch: the Game Gear has no FM sound unit (fm: false)"],
    [{ model: "sms3" }, "launch: unknown model 'sms3': sms1, sms2 or gg"],
    [{ fm: "yes" }, 'launch: "fm" must be true or false, not "yes"'],
    [{ video: 50 }, 'launch: "video" must be a string, not 50'],
  ];
  for (const [opts, want] of cases) {
    let err = "";
    try { await smsEngine().launch(opts); } catch (e) { err = e.message; }
    assertEqual(err, want, JSON.stringify(opts));
  }
});

test("engine (Master System): a gutter breakpoint in banked code is rom: and stops on its bank's code only", async () => {
  const calls = [];
  const { s, events } = wrapped(spy(calls));
  await s.launch({ program: SMS_FIXTURE, stopOnEntry: true });
  const listing = host.prepare({ program: SMS_FIXTURE }).listing;
  const entry = (line) => listing.find((e) => e.line === line && e.length > 0);
  assertEqual([entry(smsAt("bank2")).address, entry(smsAt("bank3")).address], [0x8000, 0x8000], "both banks' code at $8000");
  assertEqual(entry(smsAt("bank3")).offset, 0xc000);
  assertEqual(s.setBreakpoints({ file: SMS_FIXTURE, lines: [smsAt("bank3")] }), [{ line: smsAt("bank3"), verified: true }]);
  assert(calls.at(-1).includes("rom:00C000"), `the line's breakpoint: ${calls.at(-1)}`);
  await s.continue();
  const stop = events.filter((e) => e.event === "stopped").at(-1).body;
  assertEqual(stop.reason, "breakpoint", JSON.stringify(stop));
  const top = s.frames()[0];
  assertEqual(top.line, smsAt("bank3"), "bank 3's line, not bank 2's at the same address");
  assertEqual(top.file, SMS_FIXTURE);
  const z80 = s.variables({ ref: s.scopes().find((x) => x.name === "Z80").ref });
  assertEqual(z80.find((v) => v.name === "de").value.slice(2), "03", "bank 3's LD E,3 ran");
});

test("engine (Master System): the scopes are the description's", async () => {
  const { s, launch } = smsEngine();
  await launch();
  s.setBreakpoints({ file: SMS_FIXTURE, lines: [smsAt("after")] });
  await s.continue();
  const scopes = s.scopes();
  assertEqual(scopes.map((x) => x.name), ["Z80", "Mapper", "VDP", "PSG", "YM2413", "Pad", "Status"]);
  const z80 = s.variables({ ref: scopes[0].ref });
  assertEqual(z80.find((v) => v.name === "bc").value, "2A2A", "B = 21 doubled, copied into C");
  assert(z80.some((v) => v.name === "sp") && z80.some((v) => v.name === "retired"), JSON.stringify(z80.map((v) => v.name)));
  const mapper = s.variables({ ref: scopes[1].ref }).map((v) => v.name);
  assert(mapper.includes("slots"), `the mapper's members: ${mapper}`);
  const psg = s.variables({ ref: scopes.find((x) => x.name === "PSG").ref }).map((v) => v.name);
  assert(psg.includes("tones") && psg.includes("noise"), `the PSG's members: ${psg}`);
  const status = s.variables({ ref: scopes.find((x) => x.name === "Status").ref }).map((v) => v.name);
  assert(["model", "video", "region", "fm", "frame", "scanline", "audiorate"].every((k) => status.includes(k)), `the options spread, and the beam: ${status}`);
});

test("engine (Master System): step over a CALL and an RST lands after them; step out returns to the caller", async () => {
  const { s, top, launch } = smsEngine();
  await launch();
  s.setBreakpoints({ file: SMS_FIXTURE, lines: [smsAt("call")] });
  await s.continue();
  assertEqual(top().line, smsAt("call"), "at the CALL");
  s.setBreakpoints({ file: SMS_FIXTURE, lines: [] });
  await s.next();
  assertEqual(top().line, smsAt("after"), "over the call");
  await s.next();
  assertEqual(top().line, smsAt("rst"), "at the RST");
  await s.next();
  assertEqual(top().line, smsAt("afterrst"), "over the restart");

  const b = smsEngine();
  await b.launch();
  b.s.setBreakpoints({ file: SMS_FIXTURE, lines: [smsAt("double")] });
  await b.s.continue();
  assertEqual(b.top().line, smsAt("double"), "in the callee");
  b.s.setBreakpoints({ file: SMS_FIXTURE, lines: [] });
  await b.s.stepOut();
  assertEqual(b.top().line, smsAt("after"), "back in the caller, after the call");

  const c = smsEngine();
  await c.launch();
  c.s.setBreakpoints({ file: SMS_FIXTURE, lines: [smsAt("return")] });
  await c.s.continue();
  assertEqual(c.top().line, smsAt("return"), "the RET has run");
  c.s.setBreakpoints({ file: SMS_FIXTURE, lines: [] });
  await c.s.stepOut();
  assertEqual(c.top().line, smsAt("after"), "stopped on the RET: one step");
});

test("engine (Master System): the snapshot carries the VDP's memories and the Z80's disassembly; hovers read little-endian", async () => {
  const { s, launch } = smsEngine();
  await launch();
  const snap = s.snapshot({ views: ["vdp", "z80", "sound"], timeline: null });
  assertEqual(Object.keys(snap.memories).sort(), ["cram", "frame", "vram"]);
  assertEqual([snap.memories.vram.length, snap.memories.cram.length], [16384, 64]);
  const lines = snap.disassembly.z80;
  assertEqual(lines.length, 24);
  assert(lines.some((l) => l.pc === snap.state.cpu.instr.pc), "the PC's instruction among them");
  assertEqual(lines.find((l) => l.pc === "0000")?.text, "DI", "from the Z80's own space");
  const r = host.prepare({ program: SMS_FIXTURE });
  const h = s.evaluate({ expression: "double" });
  // double: LD B,A ($47), SLA B ($CB $20), RET ($C9), as a little-endian word
  assert(h && h.result.endsWith(": C920CB47"), JSON.stringify(h));
  assertEqual(h.memoryReference, (r.symbols.double >>> 0).toString(16).toUpperCase().padStart(8, "0"));
});

test("engine (Master System): the pads' and the console's ports are set from the cursor on", async () => {
  const { s, launch } = smsEngine();
  await launch();
  s.setButtons({ buttons: 0x11, ports: [[0, 0x11], [2, 0x01], [1, 0x02]] });
  s.stepIn();
  const pad = s.snapshot({}).state.pad;
  assertEqual([pad.pads[0], pad.pads[1], pad.pause, pad.reset], [0x11, 0x02, true, false], JSON.stringify(pad));
});

test("adapter (Master System): launch with options, a banked breakpoint, scopes, a step over a CALL, and a Game Gear PAL error", async () => {
  const { a, req, event, out } = await adapter("sms");
  const caps = await req("initialize", { adapterID: "necro", linesStartAt1: true });
  const ids = caps.exceptionBreakpointFilters.map((f) => f.filter);
  for (const id of ["unmapped", "vdplost", "int", "nmi", "vdpint", "mapper", "fmkey"]) assert(ids.includes(id), `${id} in ${ids}`);
  const launching = req("launch", { program: SMS_FIXTURE, stopOnEntry: true, model: "sms1", region: "japan" });
  await req("setBreakpoints", { source: { path: SMS_FIXTURE }, breakpoints: [{ line: smsAt("call") }, { line: smsAt("bank3") }] });
  await req("setExceptionBreakpoints", { filters: ["unmapped", "vdplost"] });
  await req("configurationDone");
  await launching;
  assertEqual(a.target, "sms");
  await event("stopped");
  let n = out.length;
  await req("continue", { threadId: 1 });
  assertEqual((await event("stopped", n)).body.reason, "breakpoint");
  let { stackFrames } = await req("stackTrace", { threadId: 1 });
  assertEqual(stackFrames[0].line, smsAt("call"));
  const { scopes } = await req("scopes", { frameId: 0 });
  assertEqual(scopes.map((x) => x.name), ["Z80", "Mapper", "VDP", "PSG", "YM2413", "Pad", "Status"]);
  const status = (await req("variables", { variablesReference: scopes.at(-1).variablesReference })).variables;
  const options = Object.fromEntries(status.filter((v) => ["model", "video", "region", "fm"].includes(v.name)).map((v) => [v.name, v.value]));
  assertEqual(options, { model: "sms1", video: "ntsc", region: "japan", fm: "false" }, "the launch's, the rest (FM too) the header's");
  n = out.length;
  await req("next", { threadId: 1 });
  assertEqual((await event("stopped", n)).body.reason, "step");
  ({ stackFrames } = await req("stackTrace", { threadId: 1 }));
  assertEqual(stackFrames[0].line, smsAt("after"), "after the CALL");
  n = out.length;
  await req("continue", { threadId: 1 });
  assertEqual((await event("stopped", n)).body.reason, "breakpoint");
  ({ stackFrames } = await req("stackTrace", { threadId: 1 }));
  assertEqual(stackFrames[0].line, smsAt("bank3"), "the banked line's rom: breakpoint");

  const gg = await adapter("sms");
  await gg.req("initialize", { adapterID: "necro", linesStartAt1: true });
  let err = "";
  try { await gg.req("launch", { program: SMS_FIXTURE, model: "gg", video: "pal" }); } catch (e) { err = e.message; }
  assertEqual(err, "launch: launch: the Game Gear has no PAL model: its timing is NTSC's everywhere (video: ntsc)");
});

// ---------------------------------------------------------------- Ghoul

/** An engine stopped at the entry of a Ghoul fixture, and the line each marker is on. */
async function ghoul(target) {
  const file = join(here, "fixtures", `calls.${target}.ghoul`), lib = join(here, "fixtures", "calls_lib.ghoul");
  const linesOf = (f) => readFileSync(f, "utf8").split(/\r?\n/);
  const line = (marker) => [file, lib].map((f) => linesOf(f).findIndex((l) => l.endsWith("@" + marker)) + 1).find((n) => n > 0);
  const e = engine();
  await e.s.launch({ program: file, stopOnEntry: true });
  const place = () => { const f = e.top(); return [f.file === lib ? "lib" : f.file === file ? "main" : f.file, f.line]; };
  const to = async (marker, f = file) => { e.s.setBreakpoints({ file: f, lines: [line(marker)] }); await e.s.continue(); e.s.setBreakpoints({ file: f, lines: [] }); };
  return { ...e, file, lib, line, place, to };
}
const TARGETS = ["nes", "genesis", "psx", "neogeo"];

test("ghoul: the entry stop is the program's first line, and stepping back shows the assembly before it", async () => {
  for (const target of TARGETS) {
    const { s, stops, place, line, file, top } = await ghoul(target);
    assertEqual(stops().map((x) => x.reason), ["entry"]);
    assertEqual(place(), ["main", line("first")], target);
    s.stepBack();
    const f = top();
    if (target === "nes") {
      assertEqual([f.generated, f.file], [true, file + ".s"], "the code before main is in the assembly only");
      const { name, text } = s.assembly();
      assertEqual(name, f.file);
      assert(text.split("\n")[f.line - 1].trim().toUpperCase().startsWith(f.text.slice(0, 3)), `${f.text}: ${text.split("\n")[f.line - 1]}`);
    }
  }
});

test("ghoul: breakpoints go by the source's lines, a used file's too, and move down to code", async () => {
  for (const target of TARGETS) {
    const { s, place, line, lib, file, stops } = await ghoul(target);
    assertEqual(s.setBreakpoints({ file, lines: [line("call") - 0, 3, 9999] }).map((b) => [b.line, b.verified]),
      [[line("call"), true], [line("handler"), true], [9999, false]], target);
    s.setBreakpoints({ file, lines: [] });
    s.setBreakpoints({ file: lib, lines: [line("twice")] });
    await s.continue();
    assertEqual(place(), ["lib", line("twice")], target);
    assertEqual(stops().at(-1).reason, "breakpoint");
  }
});

test("ghoul: Step Over goes to the next line, over calls; Step Into goes into them", async () => {
  for (const target of TARGETS) {
    const { s, place, line, to } = await ghoul(target);
    await to("call");
    assertEqual(place(), ["main", line("call")], target);
    await s.next();
    assertEqual(place(), ["main", line("after")], `${target}: over the call`);
    await to("wait");
    const b = await ghoul(target);
    await b.to("call");
    await b.s.stepIn();
    assert(b.place()[1] < b.line("call"), `${target}: into the call, not at ${b.place()}`);
    await b.s.stepOut();
    assertEqual(b.place(), ["main", b.line("call")], `${target}: out to the rest of the line`);
    await b.s.next();
    assertEqual(b.place(), ["main", b.line("after")], `${target}: and on`);
  }
});

test("ghoul: Step Over runs over a call at the end of a function, and a function's own return", async () => {
  const { s, place, line, to } = await ghoul("nes");
  await to("tail");
  assertEqual(place(), ["main", line("tail")]);
  await s.next();
  assertEqual(place(), ["main", line("call")], "scale is run through, back where add was called");
});

test("ghoul: Step Over runs over a function that calls itself", async () => {
  const { s, place, line, to } = await ghoul("genesis");
  await to("again");
  const sp = JSON.parse(s.d.state()).cpu.a[7];
  await s.next();
  assertEqual(place(), ["main", line("added")]);
  assertEqual(JSON.parse(s.d.state()).cpu.a[7], sp, "in the same call");
});

test("ghoul: Step Over on a line that waits runs until it is over, handlers and all", async () => {
  for (const target of TARGETS) {
    const { s, place, line, to } = await ghoul(target);
    await to("loop");
    await s.next();
    assertEqual(place(), ["main", line("wait")], target);
    await s.next();
    assertEqual(place(), ["main", line("next")], `${target}: not in the handler`);
  }
});

test("ghoul: a breakpoint in what a line calls stops Step Over, and Pause ends it", async () => {
  const { s, place, line, lib, to, stops } = await ghoul("nes");
  await to("call");
  s.setBreakpoints({ file: lib, lines: [line("twice")] });
  await s.next();
  assertEqual(place(), ["lib", line("twice")]);
  assertEqual(stops().at(-1).reason, "breakpoint");
  const b = await ghoul("nes");
  await b.to("loop");
  b.s.d.set_breakpoints([]);
  await b.s.next();
  const step = b.s.d.step_line.bind(b.s.d);
  b.s.d.step_line = (f, l) => step(f, l, 10); // so short that the wait takes many
  const over = b.s.next();
  setTimeout(() => b.s.pause(), 5);
  await over;
  assertEqual(b.stops().at(-1).reason, "pause");
  assertEqual(b.place(), ["main", b.line("wait")]);
});

test("ghoul: a step of one instruction stays on the line, and the status has the assembly's line", async () => {
  const { s, place, line, to } = await ghoul("nes");
  await to("one");
  const before = s.status().asmLine, asm = s.assembly().text.split("\n");
  assert(/LDA\s+#/.test(asm[before - 1]), asm[before - 1]);
  await s.stepIn({ granularity: "instruction" });
  assertEqual(place(), ["main", line("one")]);
  assert(/STA\s+total/.test(asm[s.status().asmLine - 1]), asm[s.status().asmLine - 1]);
});

test("ghoul: over the protocol, code of no line has its source, and next takes a granularity", async () => {
  const { local } = await import(dap("client.mjs"));
  const { Adapter } = await import(dap("adapter.mjs"));
  const listeners = [];
  const s = new Session({ necro: host.necro, prepare: host.prepare, emit: (event, body) => listeners.forEach((f) => f(event, body)) });
  const sent = [], waiting = [];
  const adapter = new Adapter({ client: local(s, listeners), send: (m) => { sent.push(m); waiting.splice(0).forEach((f) => f()); } });
  const until = async (f) => { while (!sent.some(f)) await new Promise((r) => waiting.push(r)); return sent.find(f); };
  let seq = 0;
  const ask = async (command, args = {}) => { const n = ++seq; adapter.handle({ seq: n, type: "request", command, arguments: args }); return until((m) => m.type === "response" && m.request_seq === n); };
  const stop = () => { const n = sent.filter((m) => m.event === "stopped").length; return () => until(() => sent.filter((m) => m.event === "stopped").length > n); };
  assertEqual((await ask("initialize")).body.supportsSteppingGranularity, true);
  const entry = stop();
  const launched = ask("launch", { program: join(here, "fixtures", "calls.nes.ghoul") });
  await ask("configurationDone");
  assert((await launched).success);
  await entry();
  const top = async () => (await ask("stackTrace")).body.stackFrames[0];
  const go = async (command, args) => { const next = stop(); await ask(command, { threadId: 1, ...args }); await next(); return top(); };
  const first = await top();
  assertEqual([first.source.name, first.source.sourceReference], ["calls.nes.ghoul", undefined]);
  const at1 = await go("next", { granularity: "instruction" });
  const at2 = await go("next", {});
  assert(at1.line === first.line && at2.line > first.line, `${first.line} ${at1.line} ${at2.line}`);
  await go("stepBack");
  for (let i = 0; i < 6 && !(await top()).source.sourceReference; i++) await go("stepBack");
  const before = await top();
  assertEqual([before.source.name, before.source.sourceReference], ["calls.nes.ghoul.s", 1]);
  assert((await ask("source", { sourceReference: 1 })).body.content.includes("main:"));
  assertEqual((await ask("source", { sourceReference: 2 })).success, false);
});

test("ghoul: a program that doesn't compile fails the launch at its line", async () => {
  const dir = mkdtempSync(join(tmpdir(), "necro-"));
  const file = join(dir, "bad.nes.ghoul");
  writeFileSync(file, "fn main() {\n    nothing()\n    while true {}\n}\n");
  let msg = "";
  try { await engine().s.launch({ program: file }); } catch (e) { msg = e.message; }
  assertEqual(msg, `launch: ${file} does not compile: ${file}:2: unknown name 'nothing'`);
});

const failed = await runTests();
process.exit(failed ? 1 : 0);
