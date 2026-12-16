// Tests the VS Code debugger without VS Code: the engine (editors/vscode/dap/session.mjs), the
// protocol adapter in process, and the stdio adapter for other IDEs.
//
//   bash tools/build-web.sh && node tools/editors/build.mjs && node tools/editors/test-debug.mjs

import { readFileSync, existsSync } from "node:fs";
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
async function adapter() {
  const { Adapter } = await import(dap("adapter.mjs"));
  const { newLocalSession } = await import(dap("client.mjs"));
  const out = [];
  const waiters = [];
  const send = (m) => { out.push(m); waiters.splice(0).forEach((w) => w()); };
  const a = new Adapter({ client: await newLocalSession(), send, description: JSON.parse(host.necro.Debugger.describe("psx")) });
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
  assertEqual(snap.memories.gpu.length, 1024 * 1024);
  assertEqual(snap.memories.spu.length, 512 * 1024);
  assert(!("pad" in snap.memories), "a view without a memory gets none");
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
  assertEqual(s.code.get(String(program).replace(/\\/g, "/").toLowerCase()).get(first.line), first.address, "the line map");
});

const failed = await runTests();
process.exit(failed ? 1 : 0);
