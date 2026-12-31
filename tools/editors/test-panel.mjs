// Tests the pure part of the VS Code debugger's Machine panel (editors/vscode/panel/protocol.mjs):
// what it asks the extension for, zooming and following the cursor on the timeline, the memories
// of a snapshot as the views read them, the playground's Mega Drive, Master System and 6502
// machines' windows mounted on the panel's snapshots, and the pads' buttons as the machines' input
// ports take them.
//
//   node tools/editors/test-panel.mjs

import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test, assert, assertEqual, runTests } from "../web/harness.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const url = (...p) => "file://" + join(root, ...p).replace(/\\/g, "/");
const { wantFor, zoomView, followCursor, memoryProxy, fetched, blockDasm, viewSession, mountWebPanel, padMessage, FixedRanges } = await import(url("editors", "vscode", "panel", "protocol.mjs"));
const { zoom } = await import(url("web", "debugger.js"));

const DESCRIPTION = {
  machine: "psx",
  views: ["gpu", "spu", "pad", "timeline"],
  memories: { gpu: ["vram", 1048576], spu: ["spu", 524288] },
};
const LANES = ["IF", "WB", "GPU", "Audio"];

test("panel: want asks for the active tab's memory and the timeline's window", () => {
  const w = wantFor({ description: DESCRIPTION, lanes: LANES, tab: "gpu", view: [100, 2100], width: 640 });
  assertEqual(JSON.stringify(w), JSON.stringify({ type: "want", views: ["gpu"], timeline: { from: 100, to: 2100, width: 640, lanes: LANES } }));
  const s = wantFor({ description: DESCRIPTION, lanes: LANES, tab: "spu", view: [0, 20000], width: 300 });
  assertEqual(JSON.stringify(s.views), JSON.stringify(["spu"]));
});

test("panel: want never lists the timeline or the pad among the views", () => {
  for (const tab of ["timeline", "pad", null]) {
    const w = wantFor({ description: DESCRIPTION, lanes: LANES, tab, view: [0, 10], width: 10 });
    assertEqual(JSON.stringify(w.views), "[]", String(tab));
  }
});

test("panel: zoomView zooms like the playground's timeline", () => {
  const cases = [
    [[0, 20000], 5000, 0.8, 1e6],
    [[0, 20000], 5000, 1.25, 1e6],
    [[1000, 1020], 1010, 0.5, 1e6],
    [[900000, 1000000], 990000, 1.25, 1000000],
    [[0, 100], 50, 1.25, 50],
  ];
  for (const [view, at, f, max] of cases) {
    assertEqual(JSON.stringify(zoomView(view, at, f, max)), JSON.stringify(zoom(view, at, f, max)), JSON.stringify([view, at, f, max]));
  }
  assertEqual(JSON.stringify(zoomView([0, 20000], 10000, 0.5, 1e6)), JSON.stringify([5000, 15000]));
  assertEqual(zoomView([1000, 1020], 1010, 0.1, 1e6)[1] - zoomView([1000, 1020], 1010, 0.1, 1e6)[0], 16, "16 cycles at least");
});

test("panel: followCursor keeps a view that holds the cursor, else centres it", () => {
  assertEqual(JSON.stringify(followCursor([100, 200], 150)), JSON.stringify([100, 200]));
  assertEqual(JSON.stringify(followCursor([100, 200], 100)), JSON.stringify([100, 200]));
  assertEqual(JSON.stringify(followCursor([100, 200], 200)), JSON.stringify([100, 200]));
  assertEqual(JSON.stringify(followCursor([100, 200], 1000)), JSON.stringify([950, 1050]));
  assertEqual(JSON.stringify(followCursor([500, 600], 20)), JSON.stringify([0, 100]), "never below 0");
});

test("panel: memoryProxy reads the snapshot's memories by address space", () => {
  const snapshot = { state: {}, memories: { vram: new Uint8Array([10, 11, 12, 13, 14, 15]), spu: new Uint8Array([1, 2, 3, 4]) } };
  const m = memoryProxy(snapshot);
  assertEqual(JSON.stringify([...m.memory(2, 3, "vram")]), "[12,13,14]");
  assertEqual(JSON.stringify([...m.memory(0, 2, "spu")]), "[1,2]");
  const missing = m.memory(0, 4, "cpu");
  assert(missing instanceof Uint8Array && missing.length === 4 && missing.every((b) => b === 0), "an absent memory reads as zeros");
  assertEqual(JSON.stringify([...m.memory(4, 4, "vram")]), "[14,15,0,0]", "a read past the end is padded with zeros");
  const none = memoryProxy({ state: {}, memories: {} }).memory(0, 3, "vram");
  assertEqual(none.length, 3);
});

test("panel: a view is drawn once the snapshot carries all its memories", () => {
  const md = { memories: { vdp: [["vram", 4], ["cram", 2]] } };
  assertEqual(fetched({ memories: { vram: new Uint8Array(4) } }, md, "vdp"), false, "CRAM missing");
  assertEqual(fetched({ memories: { vram: new Uint8Array(4), cram: new Uint8Array(2) } }, md, "vdp"), true);
  assertEqual(fetched({ memories: { vram: new Uint8Array(4) } }, DESCRIPTION, "gpu"), true, "the PlayStation's one [space, size]");
  assertEqual(fetched({ memories: {} }, md, "z80"), true, "a view without memories");
});

test("panel: blockDasm reads the one block a snapshot carries, as dasmAround asks", async () => {
  const { dasmAround } = await import(url("web", "md-view.js"));
  const lines = ["0010", "0011", "0013", "0016", "0017"].map((pc) => ({ pc, bytes: "", text: "op" }));
  const d = blockDasm(lines);
  assertEqual(d(0x11, 2).map((l) => l.pc), ["0011", "0013"]);
  assertEqual(d(0x12, 2).length, 0, "no instruction starts there");
  assertEqual(dasmAround(d, 0x13, 8, 5).map((l) => l.pc), ["0010", "0011", "0013", "0016", "0017"], "the block, as the session found it");
});

// ---------------------------------------------------------------- the extension's side (relay.mjs)

const { fillTemplate, MachineRelay } = await import(url("editors", "vscode", "panel", "relay.mjs"));
const { readFileSync } = await import("node:fs");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("panel: the page's template is filled in, escaped, and every placeholder has a value", () => {
  const html = readFileSync(join(root, "editors", "vscode", "panel", "machine.html"), "utf8");
  const values = { cspSource: "https://*.vscode-cdn.net", nonce: "abc123", baseHref: "https://file+.vscode-resource.vscode-cdn.net/x/lib/views/", machineJs: "https://file+.vscode-resource.vscode-cdn.net/x/lib/views/machine.js" };
  const page = fillTemplate(html, values);
  assert(!/\$\{\w+\}/.test(page), "no placeholder left");
  assert(page.includes(`<base href="${values.baseHref}">`), "base href");
  assert(page.includes(`script-src https://*.vscode-cdn.net 'nonce-abc123'`), "CSP");
  assert(page.includes(`<script nonce="abc123" type="module" src="${values.machineJs}">`), "script");
  assertEqual(fillTemplate('<a href="${u}">', { u: 'x"&<y$&' }), '<a href="x&quot;&amp;&lt;y$&amp;">');
  let err = "";
  try { fillTemplate("${missing}", {}); } catch (e) { err = e.message; }
  assert(err.includes("missing"), "a placeholder without a value fails: " + err);
});

/** A relay on a fake engine; `calls` records its calls, `posted` what the panel was sent. */
function relay({ interval = 30, snapshotDelay = 0 } = {}) {
  const calls = [], posted = [];
  const client = {
    async call(method, params) {
      calls.push([method, params]);
      if (method === "lanes") return ["IF", "Audio"];
      if (method === "snapshot") { await sleep(snapshotDelay); return { state: { cycle: calls.length } }; }
      if (method === "audio") return new Int16Array([1, -1]);
      if (method === "fail") throw new Error("boom");
    },
  };
  const errors = [];
  const r = new MachineRelay({ client, description: () => ({ machine: "psx" }), onError: (e) => errors.push(e.message), interval });
  r.attach((m) => posted.push(m));
  const launch = (stopOnEntry = true) => {
    r.request({ type: "request", command: "launch", arguments: { stopOnEntry } });
    r.sent({ type: "response", command: "launch", success: true });
  };
  const WANT = { type: "want", views: ["gpu"], timeline: { from: 0, to: 100, width: 10, lanes: ["IF"] } };
  const snapshots = () => posted.filter((m) => m.type === "snapshot");
  const count = (m) => calls.filter((c) => c[0] === m).length;
  return { r, calls, posted, errors, launch, WANT, snapshots, count };
}

test("relay: init waits for both the panel's ready and the launch, and a want is answered even paused", async () => {
  const { r, posted, launch, WANT, snapshots } = relay();
  r.message({ type: "ready" });
  await sleep(5);
  assertEqual(posted.length, 0, "nothing before the program is loaded");
  launch();
  await sleep(5);
  assertEqual(posted[0].type, "init");
  assertEqual(JSON.stringify(posted[0].lanes), '["IF","Audio"]');
  assertEqual(posted[0].description.machine, "psx");
  r.message(WANT);
  await sleep(5);
  assertEqual(snapshots().length, 1);
  assertEqual(snapshots()[0].running, false);
  r.message({ ...WANT, timeline: { ...WANT.timeline, from: 50 } }); // a pan while paused
  await sleep(5);
  assertEqual(snapshots().length, 2);
});

test("relay: every stop refreshes; a run refreshes at most once an interval", async () => {
  const { r, launch, WANT, snapshots, count } = relay({ interval: 40 });
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  r.message(WANT);
  await sleep(5);
  r.request({ type: "request", command: "continue" });
  const before = count("snapshot"), t0 = Date.now();
  for (let i = 0; i < 40; i++) { r.sent({ type: "event", event: "necro/status", body: {} }); await sleep(1); }
  const during = count("snapshot") - before, ms = Date.now() - t0;
  assert(during >= 1 && during <= Math.floor(ms / 40) + 1, `at most one refresh per 40 ms while running: ${during} in ${ms} ms, for 40 status events`);
  assertEqual(snapshots().at(-1).running, true);
  r.sent({ type: "event", event: "stopped", body: { reason: "pause" } });
  await sleep(5);
  assertEqual(snapshots().at(-1).running, false, "the stop's snapshot says paused");
  const n = count("snapshot");
  await sleep(60);
  assertEqual(count("snapshot"), n, "no running refresh left after the stop");
  r.sent({ type: "event", event: "necro/status", body: {} }); // a stop's own status: not a run
  await sleep(60);
  assertEqual(count("snapshot"), n);
});

test("relay: a refresh asked during one in flight follows it; a running one is dropped", async () => {
  const { r, launch, WANT, count } = relay({ snapshotDelay: 20 });
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  r.message(WANT);
  r.sent({ type: "event", event: "stopped", body: { reason: "step" } });
  r.sent({ type: "event", event: "stopped", body: { reason: "step" } });
  await sleep(80);
  assertEqual(count("snapshot"), 2, "the first, then one more for both stops");
  r.request({ type: "request", command: "continue" });
  r.refresh();
  r.refresh({ throttled: true });
  await sleep(50);
  assertEqual(count("snapshot"), 3, "a running refresh during one in flight is dropped");
});

test("relay: seek, buttons and play reach the engine", async () => {
  const { r, calls, posted, launch, WANT, count } = relay();
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  r.message(WANT);
  await sleep(5);
  r.message({ type: "seek", cycle: 1234 });
  await sleep(5);
  assertEqual(JSON.stringify(calls.find((c) => c[0] === "seek")[1]), '{"cycle":1234}');
  const n = count("snapshot");
  r.message({ type: "buttons", buttons: 0x4000 });
  await sleep(5);
  assertEqual(JSON.stringify(calls.find((c) => c[0] === "setButtons")[1]), '{"buttons":16384}');
  assertEqual(count("snapshot"), n + 1, "paused, the pad's change is shown at once");
  r.message({ type: "play", from: 10, to: 20 });
  await sleep(5);
  assertEqual(JSON.stringify(calls.find((c) => c[0] === "audio")[1]), '{"from":10,"to":20}');
  const audio = posted.find((m) => m.type === "audio");
  assert(audio.samples instanceof Int16Array && audio.samples.length === 2, "samples");
});

test("relay: errors are reported while the session lives, then swallowed; the end dims the panel", async () => {
  const { r, posted, errors, launch } = relay();
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  await r._call("fail").catch(() => {});
  assertEqual(JSON.stringify(errors), '["boom"]');
  r.sent({ type: "event", event: "terminated", body: {} });
  assertEqual(posted.at(-1).type, "ended");
  await r._call("fail").catch(() => {});
  assertEqual(errors.length, 1, "after the end, errors are swallowed");
  r.end();
  assertEqual(posted.filter((m) => m.type === "ended").length, 1, "ended once");
});

test("relay: a closed panel is sent nothing; a new one starts with init", async () => {
  const { r, posted, launch, WANT, count } = relay();
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  r.detach();
  r.message(WANT);
  r.sent({ type: "event", event: "stopped", body: { reason: "step" } });
  await sleep(5);
  assertEqual(count("snapshot"), 0);
  const again = [];
  r.attach((m) => again.push(m));
  r.message({ type: "ready" });
  await sleep(5);
  assertEqual(again[0].type, "init");
  assertEqual(posted.length, 1, "the old panel got only its own init");
});

test("relay: Stop ends the relay before the engine closes, so the failed call is no error", async () => {
  for (const command of ["disconnect", "terminate"]) {
    const errors = [], posted = [];
    let reject;
    const client = { call: (method) => (method === "lanes" ? Promise.resolve([]) : new Promise((_, no) => (reject = no))) };
    const r = new MachineRelay({ client, description: () => ({}), onError: (e) => errors.push(e.message) });
    r.attach((m) => posted.push(m), { ready: true });
    r.request({ type: "request", command: "launch", arguments: {} });
    r.sent({ type: "response", command: "launch", success: true });
    r.message({ type: "want", views: [], timeline: null }); // a snapshot in flight
    r.request({ type: "request", command });
    reject(new Error("the debugger is closed"));
    await sleep(5);
    assertEqual(errors.length, 0, `${command}: ${errors}`);
    assertEqual(posted.at(-1).type, "ended", command);
  }
});

test("relay: wants while running are held to one snapshot an interval", async () => {
  const { r, launch, WANT, count } = relay({ interval: 50 });
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  r.request({ type: "request", command: "continue" });
  const t0 = Date.now();
  for (let i = 0; i < 60; i++) { r.message({ ...WANT, timeline: { ...WANT.timeline, from: i } }); await sleep(2); }
  await sleep(60);
  const ms = Date.now() - t0, n = count("snapshot");
  assert(n >= 1 && n <= Math.ceil(ms / 50), `${n} snapshots in ${ms} ms for 60 wants, no status event`);
  assertEqual(JSON.stringify(r.want.timeline.from), "59", "the latest want is the one fetched");
  r.sent({ type: "event", event: "stopped", body: { reason: "pause" } });
  await sleep(5);
  const m = count("snapshot");
  r.message(WANT);
  await sleep(5);
  assertEqual(count("snapshot"), m + 1, "paused, a want is answered at once");
});

test("relay: a panel taken over from an ended session is sent init without a ready", async () => {
  const { r, posted, launch } = relay();
  launch();
  const again = [];
  r.attach((m) => again.push(m), { ready: true });
  await sleep(5);
  assertEqual(again[0]?.type, "init");
  assertEqual(posted.length, 0);
});

test("relay: lanes failing after the end still dims the panel", async () => {
  const posted = [];
  let reject;
  const client = { call: () => new Promise((_, no) => (reject = no)) };
  const r = new MachineRelay({ client, description: () => ({}) });
  r.attach((m) => posted.push(m), { ready: true });
  r.request({ type: "request", command: "launch", arguments: {} });
  r.sent({ type: "response", command: "launch", success: true }); // asks for the lanes
  r.end();
  posted.length = 0;
  reject(new Error("the debugger is closed"));
  await sleep(5);
  assertEqual(JSON.stringify(posted), '[{"type":"ended"}]');
});

test("relay: launched without stopping on entry, it is running", async () => {
  const { r, launch } = relay();
  launch(false);
  assertEqual(r.running, true);
});

test("relay: on a real adapter, the panel follows a launch, a breakpoint's stop and a seek", async () => {
  const dap = (f) => url("editors", "vscode", "dap", f);
  const { Adapter } = await import(dap("adapter.mjs"));
  const { newLocalSession } = await import(dap("client.mjs"));
  const { necro } = await import(dap("node-host.mjs"));
  const fixture = join(root, "tools", "editors", "fixtures", "calls.psx.s");
  const afterLine = readFileSync(fixture, "utf8").split(/\r?\n/).findIndex((l) => l.endsWith("@after") || l.includes("@after ")) + 1;
  assert(afterLine > 0, "the fixture's @after marker");

  const client = await newLocalSession();
  const toCode = [], posted = []; // what VS Code is sent; what the panel is
  let a = null;
  // debug.js's wiring: the relay sees every request first and every message sent after VS Code
  const relay = new MachineRelay({ client, description: () => a.description, onError: (e) => assert(false, "relay error: " + e.message) });
  a = new Adapter({ client, send: (m) => { toCode.push(m); relay.sent(m); }, description: JSON.parse(necro.Debugger.describe("psx")) });
  let seq = 1;
  const req = async (command, args = {}) => {
    const m = { seq: seq++, type: "request", command, arguments: args };
    relay.request(m);
    await a.handle(m);
    return toCode.find((x) => x.type === "response" && x.request_seq === m.seq);
  };
  const until = async (what, ok) => {
    for (let i = 0; i < 400 && !ok(); i++) await sleep(25);
    assert(ok(), "timed out waiting for " + what);
  };
  const stops = () => toCode.filter((m) => m.type === "event" && m.event === "stopped");
  const snaps = () => posted.filter((m) => m.type === "snapshot");

  relay.attach((m) => posted.push(m));
  relay.message({ type: "ready" });
  await req("initialize", { adapterID: "necro", linesStartAt1: true });
  const launching = req("launch", { program: fixture, stopOnEntry: true });
  await req("setBreakpoints", { source: { path: fixture }, breakpoints: [{ line: afterLine }] });
  await req("configurationDone");
  await launching;
  await until("init", () => posted.some((m) => m.type === "init"));
  assertEqual(posted[0].type, "init", "init follows ready and the launch");
  assertEqual(posted[0].description.machine, "psx");
  assert(posted[0].lanes.length > 0, "lanes");

  relay.message({ type: "want", views: [], timeline: { from: 0, to: 20000, width: 100, lanes: posted[0].lanes } });
  await until("the first snapshot", () => snaps().length >= 1);
  assertEqual(snaps()[0].running, false, "stopped on entry");

  const n = snaps().length, stopped = stops().length;
  await req("continue", { threadId: 1 });
  await until("the breakpoint's stop", () => stops().length > stopped);
  assertEqual(stops().at(-1).body.reason, "breakpoint");
  await until("a snapshot after the stop", () => snaps().length > n && snaps().at(-1).running === false);
  const atStop = snaps().at(-1).snapshot.state.cycle;

  const m = snaps().length, goto = stops().length;
  relay.message({ type: "seek", cycle: 5 });
  await until("the goto stop", () => stops().length > goto);
  assertEqual(stops().at(-1).body.reason, "goto", "VS Code is told of the seek");
  await until("a fresh snapshot", () => snaps().length > m && snaps().at(-1).running === false);
  const at5 = snaps().at(-1).snapshot.state.cycle;
  assert(at5 <= 5 + 8 && at5 < atStop, `the panel's snapshot is at the seek: cycle ${at5}, was ${atStop}`);

  await req("disconnect");
  assertEqual(posted.at(-1).type, "ended");
});

test("relay: a Ghoul program's panel follows its lines", async () => {
  const dap = (f) => url("editors", "vscode", "dap", f);
  const { Adapter } = await import(dap("adapter.mjs"));
  const { newLocalSession } = await import(dap("client.mjs"));
  const { necro } = await import(dap("node-host.mjs"));
  const fixture = join(root, "tools", "editors", "fixtures", "calls.nes.ghoul");
  const lineOf = (mark) => readFileSync(fixture, "utf8").split(/\r?\n/).findIndex((l) => l.endsWith("@" + mark)) + 1;

  const client = await newLocalSession();
  const toCode = [], posted = [];
  let a = null, seq = 1;
  const relay = new MachineRelay({ client, description: () => a.description, onError: (e) => assert(false, "relay error: " + e.message) });
  a = new Adapter({ client, send: (m) => { toCode.push(m); relay.sent(m); }, description: JSON.parse(necro.Debugger.describe("nes")) });
  const req = async (command, args = {}) => {
    const m = { seq: seq++, type: "request", command, arguments: args };
    relay.request(m);
    await a.handle(m);
    return toCode.find((x) => x.type === "response" && x.request_seq === m.seq);
  };
  const until = async (what, ok) => {
    for (let i = 0; i < 400 && !ok(); i++) await sleep(25);
    assert(ok(), "timed out waiting for " + what);
  };
  const stops = () => toCode.filter((m) => m.type === "event" && m.event === "stopped");
  const snaps = () => posted.filter((m) => m.type === "snapshot");

  relay.attach((m) => posted.push(m));
  relay.message({ type: "ready" });
  await req("initialize", { adapterID: "necro", linesStartAt1: true });
  const launching = req("launch", { program: fixture, stopOnEntry: true });
  await req("setBreakpoints", { source: { path: fixture }, breakpoints: [{ line: lineOf("after") }] });
  await req("configurationDone");
  assert((await launching).success, "launched");
  await until("init", () => posted.some((m) => m.type === "init"));
  assertEqual(posted[0].description.machine, "nes");
  relay.message({ type: "want", views: ["ppu"], timeline: { from: 0, to: 20000, width: 100, lanes: posted[0].lanes } });
  await until("the first snapshot", () => snaps().length >= 1);
  const top = async () => (await req("stackTrace", { threadId: 1 })).body.stackFrames[0];
  assertEqual((await top()).line, lineOf("first"), "stopped at main's first line");
  const first = snaps().at(-1).snapshot.state.cycle, n = snaps().length, stopped = stops().length;

  await req("continue", { threadId: 1 });
  await until("the breakpoint's stop", () => stops().length > stopped);
  assertEqual(stops().at(-1).body.reason, "breakpoint");
  assertEqual((await top()).line, lineOf("after"));
  await until("a snapshot after the stop", () => snaps().length > n && snaps().at(-1).running === false);
  assert(snaps().at(-1).snapshot.state.cycle > first, "the snapshot is the stop's");

  // a seek from the panel lands on a line of the program too, or in code that has none
  const goto = stops().length;
  relay.message({ type: "seek", cycle: first });
  await until("the goto stop", () => stops().length > goto);
  assertEqual((await top()).line, lineOf("first"), "back at the first line");
  await req("disconnect");
  assertEqual(posted.at(-1).type, "ended");
});

// ---------------------------------------------------------------- the Mega Drive's windows

/** Stubs for a playground window: every selector finds one element of its own (ids are unique). */
function fakeRoot() {
  const els = new Map();
  const puts = [];
  const el = () => ({
    innerHTML: "", textContent: "", value: "0", checked: false, title: "", hidden: false, dataset: {}, listeners: {},
    width: 320, height: 224, classList: { add() {}, toggle() {} }, offsetParent: {},
    addEventListener(t, f) { (this.listeners[t] ||= []).push(f); },
    fire(t, e) { for (const f of this.listeners[t] || []) f(e); },
    getContext: () => ({ putImageData: (img) => puts.push(img), strokeRect() {}, fillRect() {} }),
    querySelectorAll: () => [],
  });
  const r = el();
  r.ownerDocument = { defaultView: { ImageData: class { constructor(w, h) { this.width = w; this.height = h; this.data = new Uint8ClampedArray(w * h * 4); } } } };
  const find = (sel) => { if (!els.has(sel)) { const e = el(); e.querySelector = find; els.set(sel, e); } return els.get(sel); };
  r.querySelector = find;
  r.puts = puts;
  return r;
}

test("panel: the Mega Drive's VDP, Z80 and Sound windows render from an engine's snapshot", async () => {
  const dap = (f) => url("editors", "vscode", "dap", f);
  const { Session } = await import(dap("session.mjs"));
  const host = await import(dap("node-host.mjs"));
  const s = new Session({ necro: host.necro, prepare: host.prepare, emit() {} });
  const { description, target } = await s.launch({ program: join(root, "tools", "editors", "fixtures", "calls.genesis.s"), stopOnEntry: true });
  assertEqual(target, "genesis");
  assertEqual(description.views, ["vdp", "z80", "sound", "pad", "timeline"]);
  const vdp = (await import(url("web", "panels", "md-vdp.js"))).default;
  const z80 = (await import(url("web", "panels", "z80.js"))).default;
  const sound = (await import(url("web", "panels", "md-sound.js"))).default;

  let snap = null;
  const posted = [];
  const session = viewSession({
    snapshot: () => snap, description: () => description, audio: () => description.audio, running: () => false,
    post: (m) => posted.push(m), play: () => true, stop() {}, playing: () => false,
  });
  const signal = new AbortController().signal;
  const roots = { vdp: fakeRoot(), z80: fakeRoot(), sound: fakeRoot() };
  const views = {
    vdp: mountWebPanel(vdp, roots.vdp, { session, signal }),
    z80: mountWebPanel(z80, roots.z80, { session, signal }),
    sound: mountWebPanel(sound, roots.sound, { session, signal }),
  };
  for (const v of ["vdp", "z80", "sound"]) {
    snap = s.snapshot({ views: [v] }); // what the panel asks for with the view's tab open
    assert(fetched(snap, description, v), `${v}: the snapshot has what the view draws from`);
    views[v].emit("refresh", { s: snap.state, prev: null, light: false });
  }
  assertEqual(roots.vdp.puts.length > 0, true, "the VDP drew its picture");
  assert(/reg 0 = /.test(roots.vdp.querySelector("#dbgmdvdplines").textContent), "and its registers");
  const z80Body = roots.z80.querySelector("#dbgz80body").innerHTML;
  assert(z80Body.includes("<h3>Disassembly</h3>") && (z80Body.match(/<tr data-pc=/g) || []).length === 24, "the Z80's disassembly, 24 lines");
  assert(/class="cur"/.test(z80Body), "the Z80's instruction marked");
  const soundBody = roots.sound.querySelector("#dbgsndbody").innerHTML;
  assert(soundBody.includes("<h3>YM2612</h3>") && soundBody.includes("<h3>PSG</h3>"), "the sound chips");

  // a click on a Z80 line sets a breakpoint there, as a "breakpoints" message the relay passes on
  posted.length = 0;
  const pc = /data-pc="([0-9A-F]{4})"/.exec(z80Body)[1];
  roots.z80.querySelector("#dbgz80body").fire("click", { target: { closest: (sel) => (sel === "[data-pc]" ? { dataset: { pc } } : null) } });
  assertEqual(JSON.stringify(posted.at(-1)), JSON.stringify({ type: "breakpoints", owner: "md-z80", list: ["z80pc:" + pc] }));
  views.z80.unmount();
  assertEqual(JSON.stringify(posted.at(-1)), JSON.stringify({ type: "breakpoints", owner: "md-z80", list: [] }), "closing takes them away");
});

// ---------------------------------------------------------------- the 6502 machines' windows

/** A canvas context that takes any drawing call: the 6502 windows draw more than the VDP's. */
const anyContext = (puts) => new Proxy({ putImageData: (img) => puts.push(img), measureText: () => ({ width: 6 }) }, {
  get: (t, k) => (k in t ? t[k] : () => {}),
  set: () => true,
});

/** fakeRoot, with any canvas context, the window shown (offsetParent) and getBoundingClientRect. */
function anyRoot() {
  const r = fakeRoot();
  const find = r.querySelector;
  const wrap = (sel) => {
    const el = find(sel);
    if (!el.wrapped) {
      el.wrapped = true;
      el.getContext = () => anyContext(r.puts);
      el.getBoundingClientRect = () => ({ left: 0, top: 0, width: 320, height: 240 });
      el.querySelector = wrap;
      el.setAttribute = () => {};
    }
    return el;
  };
  r.querySelector = wrap;
  return r;
}

/** Each machine's windows, by the view the description names (editors/vscode/panel/machine.js's
 *  WEB_PANELS), and the playground's description of it (padOf, keyOf, keyboardLines). */
const MOS_PANELS = {
  nes: { ppu: "nes-ppu", apu: "nes-apu" },
  atari2600: { tia: "a26-tia", audio: "a26-audio" },
  apple2: { video: "apple2-video", speaker: "apple2-speaker", keyboard: "keyboard" },
  c64: { vic: "c64-vic", sid: "c64-sid", cia: "c64-cia", keyboard: "keyboard" },
};
/** What each window draws into: a picture (put on a canvas), or the text of an element. */
const DRAWN = {
  "nes-apu": (r) => r.querySelector(".apu-body").innerHTML,
  "a26-audio": (r) => r.querySelector(".snd-body").innerHTML,
  "apple2-speaker": (r) => r.querySelector(".snd-body").textContent,
  "c64-sid": (r) => r.querySelector(".snd-body").innerHTML,
  "c64-cia": (r) => r.querySelector(".cia1").textContent,
  keyboard: (r) => r.querySelector(".dbg-keystate").textContent,
};
const MOS_DESCS = { nes: ["nes-view.js", "NES"], atari2600: ["a26-view.js", "A26"], apple2: ["apple2-view.js", "APPLE2"], c64: ["c64-view.js", "C64"] };

for (const [target, panels] of Object.entries(MOS_PANELS)) {
  test(`panel: the ${target}'s windows mount and render from an engine's snapshot`, async () => {
    const dap = (f) => url("editors", "vscode", "dap", f);
    const { Session } = await import(dap("session.mjs"));
    const host = await import(dap("node-host.mjs"));
    const s = new Session({ necro: host.necro, prepare: host.prepare, emit() {} });
    const fixture = join(root, "tools", "editors", "fixtures", `calls.${target}.s`);
    const { description } = await s.launch({ program: fixture, stopOnEntry: true });
    const views = description.views.filter((v) => !["pad", "timeline"].includes(v));
    assertEqual(views, Object.keys(panels), "every view the description names has its window");
    const [file, name] = MOS_DESCS[target];
    const desc = (await import(url("web", file)))[name];
    // the machine.html sections: one per view
    const page = readFileSync(join(root, "editors", "vscode", "panel", "machine.html"), "utf8");
    for (const v of views) assert(page.includes(`<section id="${v}" hidden></section>`), `a section for ${v}`);
    // run a while (the picture and the sound have something), then stop on the program's line
    s.setBreakpoints({ file: fixture, lines: [readFileSync(fixture, "utf8").split(/\r?\n/).findIndex((l) => l.includes("@after")) + 1] });
    await s.continue();

    let snap = null;
    const posted = [];
    const session = viewSession({
      snapshot: () => snap, description: () => description, running: () => false,
      post: (m) => posted.push(m), play: () => true, stop() {}, playing: () => false, desc: () => desc,
    });
    assertEqual(session.desc, desc, "the windows see the playground's description");
    if (desc.keyboardLines) assert(desc.keyboardLines(s.snapshot({}).state).length > 0, "the Keyboard window's lines");
    const signal = new AbortController().signal;
    for (const [view, module] of Object.entries(panels)) {
      const panel = (await import(url("web", "panels", `${module}.js`))).default;
      const r = anyRoot();
      const m = mountWebPanel(panel, r, { session, signal });
      snap = s.snapshot({ views: [view] }); // what the panel asks for with the view's tab open
      assert(fetched(snap, description, view), `${view}: the snapshot has what the window draws from`);
      m.emit("refresh", { s: snap.state, prev: null, light: false });
      assert(r.innerHTML.length > 0, `${view} (${module}) mounted`);
      if (DRAWN[module]) assert(/\S/.test(DRAWN[module](r)), `${view} (${module}) drew its text`);
      else assert(r.puts.length > 0, `${view} (${module}) drew its picture`);
      m.unmount();
    }
    // the windows' "break on" menus are breakpoints the relay passes on, by window
    assert(posted.every((p) => p.type === "breakpoints"), JSON.stringify(posted));
  });
}

test("relay: a view's breakpoints reach the engine; a closed panel's are taken away", async () => {
  const { r, calls, launch } = relay();
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  r.message({ type: "breakpoints", owner: "md-z80", list: ["z80pc:0038"] });
  await sleep(5);
  assertEqual(JSON.stringify(calls.filter((c) => c[0] === "setPanelBreakpoints").at(-1)[1]), JSON.stringify({ owner: "md-z80", list: ["z80pc:0038"] }));
  r.detach();
  await sleep(5);
  assertEqual(JSON.stringify(calls.filter((c) => c[0] === "setPanelBreakpoints").at(-1)[1]), JSON.stringify({ owner: null }));
});

test("relay: init carries the launch's target, for the pad", async () => {
  const posted = [];
  const client = { call: async (m) => (m === "lanes" ? ["68k"] : undefined) };
  const r = new MachineRelay({ client, description: () => ({ machine: "genesis" }), target: () => "genesis" });
  r.attach((m) => posted.push(m), { ready: true });
  r.request({ type: "request", command: "launch", arguments: {} });
  r.sent({ type: "response", command: "launch", success: true });
  await sleep(5);
  assertEqual(posted[0].target, "genesis");
});

// ---------------------------------------------------------------- the Master System's windows

const SMS_FIXTURE = join(root, "tools", "editors", "fixtures", "calls.sms.s");

/** An engine launched on the Master System's fixture, and a viewSession over its snapshots. */
async function smsSession(options = {}) {
  const { Session } = await import(url("editors", "vscode", "dap", "session.mjs"));
  const host = await import(url("editors", "vscode", "dap", "node-host.mjs"));
  const { audioOf } = await import(url("web", "audio.js"));
  const s = new Session({ necro: host.necro, prepare: host.prepare, emit() {} });
  const { description, target } = await s.launch({ program: SMS_FIXTURE, stopOnEntry: true, ...options });
  const h = { snap: null, posted: [] };
  // as machine.js: the audio is the description's at the state's rate
  h.session = viewSession({
    snapshot: () => h.snap, description: () => description, audio: () => audioOf(description.audio, h.snap?.state), running: () => false,
    post: (m) => h.posted.push(m), play: () => true, stop() {}, playing: () => false,
  });
  return { s, description, target, h };
}

test("panel: the Master System's VDP, Z80 and Sound windows render from an engine's snapshot", async () => {
  const { s, description, target, h } = await smsSession();
  assertEqual(target, "sms");
  assertEqual(description.views, ["vdp", "z80", "sound", "pad", "timeline"]);
  const vdp = (await import(url("web", "panels", "sms-vdp.js"))).default;
  const sound = (await import(url("web", "panels", "sms-sound.js"))).default;
  const { z80Window } = await import(url("web", "panels", "z80.js"));
  const { SMS } = await import(url("web", "sms-view.js"));
  // machine.js's Master System windows
  const z80 = z80Window({ ...SMS.z80View, breakMenu: SMS.breakMenu });
  const signal = new AbortController().signal;
  const roots = { vdp: fakeRoot(), z80: fakeRoot(), sound: fakeRoot() };
  const views = {
    vdp: mountWebPanel(vdp, roots.vdp, { session: h.session, signal }),
    z80: mountWebPanel(z80, roots.z80, { session: h.session, signal }),
    sound: mountWebPanel(sound, roots.sound, { session: h.session, signal }),
  };
  for (const v of ["vdp", "z80", "sound"]) {
    h.snap = s.snapshot({ views: [v] });
    assert(fetched(h.snap, description, v), `${v}: the snapshot has what the view draws from`);
    views[v].emit("refresh", { s: h.snap.state, prev: null, light: false });
  }
  assert(roots.vdp.puts.length > 0, "the VDP drew its picture");
  assert(/reg 0 = /.test(roots.vdp.querySelector("#dbgsmsvdplines").textContent), "and its registers");
  const z80Body = roots.z80.querySelector("#dbgz80body").innerHTML;
  assert(z80Body.includes("<h3>Disassembly</h3>") && (z80Body.match(/<tr data-pc=/g) || []).length === 24, "the Z80's disassembly, 24 lines");
  assert(/class="cur"/.test(z80Body), "the Z80's instruction marked");
  assert(z80Body.includes("ROM bank 0"), "where its code comes from");
  const soundBody = roots.sound.querySelector("#dbgsndbody").innerHTML;
  assert(soundBody.includes("<h3>PSG</h3>") && soundBody.includes("no FM sound unit"), "the PSG, no FM unit on an export Master System II");

  // a click on a Z80 line sets a pc: breakpoint there, the window's
  h.posted.length = 0;
  const pc = /data-pc="([0-9A-F]{4})"/.exec(z80Body)[1];
  roots.z80.querySelector("#dbgz80body").fire("click", { target: { closest: (sel) => (sel === "[data-pc]" ? { dataset: { pc } } : null) } });
  assertEqual(JSON.stringify(h.posted.at(-1)), JSON.stringify({ type: "breakpoints", owner: "sms-z80", list: ["pc:" + pc] }));
  s.setPanelBreakpoints(h.posted.at(-1)); // the relay's: the engine takes the machine's own form
  views.z80.unmount();
  assertEqual(JSON.stringify(h.posted.at(-1)), JSON.stringify({ type: "breakpoints", owner: "sms-z80", list: [] }), "closing takes them away");

  // with the FM unit, the Sound window shows the YM2413
  const fm = await smsSession({ model: "sms1", region: "japan", fm: true });
  const root2 = fakeRoot();
  const w = mountWebPanel(sound, root2, { session: fm.h.session, signal });
  fm.h.snap = fm.s.snapshot({ views: ["sound"] });
  w.emit("refresh", { s: fm.h.snap.state, prev: null, light: false });
  assert(root2.querySelector("#dbgsndbody").innerHTML.includes("<h3>YM2413</h3>"), "the YM2413's channels");
});

test("panel: the Master System's sound plays at the state's audio rate, NTSC's or PAL's", async () => {
  for (const [video, rate] of [["ntsc", 49716], ["pal", 49262]]) {
    const { s, description, h } = await smsSession({ video });
    h.snap = s.snapshot({});
    assertEqual(description.audio.cycles, 72, "a sample every 72 cycles");
    assertEqual(h.session.sampling.rate, rate, video);
    assertEqual(h.snap.state.audiorate, rate);
  }
  // a machine without audiorate plays at its description's
  assertEqual(viewSession({ snapshot: () => ({ state: {} }), audio: () => ({ cycles: 144, rate: 53267 }) }).sampling.rate, 53267);
});

test("panel: the pads' buttons reach every input port the machine reads them on", async () => {
  const pad = await import(url("web", "pad.js"));
  const { bit } = pad;
  const sms = (n) => bit(n, "sms");
  // pad 1's Up and 1 on port 0, Pause on port 2's bit 0, pad 2's Right on port 1
  assertEqual(padMessage(pad, "sms", sms("Up") | sms("1") | sms("Pause"), bit("Right", "sms")),
    { type: "buttons", buttons: sms("Up") | sms("1") | sms("Pause"), ports: [[0, 0x11], [2, 0x01], [1, 0x08]] });
  assertEqual(padMessage(pad, "sms", sms("Reset")).ports, [[0, 0], [2, 0x02], [1, 0]], "Reset on port 2's bit 1");
  // the Game Gear: Start on port 2's bit 0, no second pad
  assertEqual(padMessage(pad, "gg", bit("Start", "gg") | bit("2", "gg"), 0xFF).ports, [[0, 0x20], [2, 0x01]]);
  // the PlayStation and the Mega Drive send their mask alone, as before
  assertEqual(padMessage(pad, "psx", 0x4000), { type: "buttons", buttons: 0x4000 });
  assertEqual(padMessage(pad, "genesis", 0x81), { type: "buttons", buttons: 0x81 });

  // the relay passes the ports on; the engine sets them; the state reads back as the panel shows it
  const { r, calls, launch } = relay();
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  const msg = padMessage(pad, "sms", sms("2") | sms("Pause"), bit("Down", "sms"));
  r.message(msg);
  await sleep(5);
  assertEqual(calls.find((c) => c[0] === "setButtons")[1], { buttons: msg.buttons, ports: msg.ports });
  const { s } = await smsSession();
  s.setButtons(calls.find((c) => c[0] === "setButtons")[1]);
  s.stepIn();
  const state = s.snapshot({}).state;
  assertEqual(pad.heldOf(state.pad, "sms", 1), sms("2") | sms("Pause"), "pad 1 and Pause, as drawn");
  assertEqual(pad.heldOf(state.pad, "sms", 2), bit("Down", "sms"), "pad 2, as drawn");
});

// ---------------------------------------------------------------- the Neo Geo's windows

test("panel: the Neo Geo's Video, Z80, Sound and System windows render from an engine's snapshot", async () => {
  const { Session } = await import(url("editors", "vscode", "dap", "session.mjs"));
  const host = await import(url("editors", "vscode", "dap", "node-host.mjs"));
  const { z80Window } = await import(url("web", "panels", "z80.js"));
  const view = await import(url("web", "neogeo-view.js"));
  const { NEOGEO } = view;
  const s = new Session({ necro: host.necro, prepare: host.prepare, emit() {} });
  const program = join(root, "tools", "editors", "fixtures", "calls.neogeo.s");
  const { description } = await s.launch({ program, stopOnEntry: true, model: "mvs" });
  assertEqual(description.views, ["lspc", "z80", "sound", "system", "pad", "timeline"]);
  const page = readFileSync(join(root, "editors", "vscode", "panel", "machine.html"), "utf8");
  for (const v of description.views.slice(0, 4)) assert(page.includes(`<section id="${v}" hidden></section>`), `a section for ${v}`);
  s.setBreakpoints({ file: program, lines: [readFileSync(program, "utf8").split(/\r?\n/).findIndex((l) => l.includes("@frames")) + 1] });
  await s.continue();

  let snap = null, wants = 0, note = "";
  const posted = [], fixed = new FixedRanges(description.fixed, () => { wants++; });
  const session = viewSession({
    snapshot: () => snap, description: () => description, running: () => false, post: (m) => posted.push(m), audio: () => null,
    play: () => true, stop() {}, playing: () => false, desc: () => NEOGEO, fixed: () => fixed, note: (t) => { note = t; },
  });
  const signal = new AbortController().signal, web = async (f) => (await import(url("web", "panels", f))).default;
  /** Mounted, and drawn until every range it reads is here, as machine.js does. */
  const shown = (panel, v, state = {}) => {
    const r = anyRoot(), m = mountWebPanel(panel, r, { session, signal, state });
    for (let k = 0; k < 4; k++) {
      const want = wantFor({ description, lanes: [], tab: v, view: [0, 1], width: 1, ranges: fixed.take() });
      snap = s.snapshot({ views: want.views, ranges: want.ranges });
      fixed.add(snap.ranges);
      assert(fetched(snap, description, v), v + ": its memories");
      m.emit("refresh", { s: snap.state, prev: null, light: false });
      if (!fixed.missing.size) return { r, m };
    }
    throw new Error(v + ": still asks for ranges");
  };
  const lspc = await web("neogeo-lspc.js");
  for (const tab of ["picture", "sprites", "fixmap", "tiles", "fix", "palettes"]) assert(shown(lspc, "lspc", { tab }).r.puts.length > 0, tab + " drawn");
  assert(wants > 0, "the sprite tiles came by ranges");
  assert([...fixed.kept.values()].some((b) => b.includes(0x55)), "with their bytes");
  const z80 = shown(z80Window({ ...NEOGEO.z80View, breakMenu: NEOGEO.breakMenu }), "z80").r;
  assert(/data-pc=/.test(z80.querySelector("#dbgz80body").innerHTML), "the Z80's disassembly");
  const sound = await web("neogeo-sound.js");
  assert(shown(sound, "sound").r.querySelector(".snd-body").innerHTML.includes("ADPCM"), "the YM2610");
  const system = shown(await web("neogeo-system.js"), "system").r;
  assert(system.querySelector(".neo-state").textContent.includes("MVS"), "the board");

  // a card put in, paused: its input goes out, and shows until the cursor moves
  system.querySelector(".card-in").fire("click");
  const input = posted.filter((p) => p.type === "input").at(-1);
  assertEqual(input, { type: "input", port: 3, value: 1 });
  assert(/the memory card|a memory card is in/.test(note), note);
  assertEqual(session.inputShown(3, snap.state, 0), 1, "shown at the cursor");
  assertEqual(session.inputShown(3, { cycle: snap.state.cycle + 1 }, 0), 0, "until it moves");
  session.reset();
  assertEqual(session.inputShown(3, snap.state, 0), 0, "or another session starts");
  s.setInput(input);
  s.stepIn();
  assert(s.snapshot({}).state.card.inserted, "and the machine has it");
  session.setInputs(view.cardInputs(new Uint8Array(2048)), "the card is in");
  assertEqual([posted.at(-1).type, posted.at(-1).list.length], ["inputs", 2049]);
});

test("panel: a sample's bytes come after the click that plays it", async () => {
  let wants = 0;
  const fixed = new FixedRanges(["vrom"], () => { wants++; });
  const session = viewSession({ snapshot: () => ({ state: {}, memories: {} }), fixed: () => fixed, post() {}, running: () => false });
  let got = null;
  session.dbg.fetch(16, 4, "vrom").then((b) => { got = [...b]; });
  await sleep(1);
  assertEqual([got, wants], [null, 1], "asked for");
  assertEqual(fixed.take(), [{ space: "vrom", addr: 16, len: 4 }]);
  assertEqual(fixed.take(), [], "once");
  fixed.add([{ space: "vrom", addr: 16, len: 4, bytes: Uint8Array.of(1, 2) }]);
  await sleep(1);
  assertEqual(got, [1, 2, 0, 0], "here, padded to the length");
  assertEqual([...session.dbg.memory(16, 4, "vrom")], [1, 2, 0, 0], "and kept");
  assertEqual(fixed.read(0, 4, "ram"), null, "no fixed memory");
  for (let i = 0; i < 80; i++) fixed.add([{ space: "vrom", addr: i, len: 1, bytes: Uint8Array.of(i) }]);
  assertEqual(fixed.kept.size, 64, "the last ones read are kept");
});

test("relay: the ROMs' ranges are asked for once, and a card's inputs go in one call", async () => {
  const { r, calls, launch } = relay();
  launch();
  r.message({ type: "ready" });
  await sleep(5);
  r.message({ type: "want", views: ["lspc"], timeline: null, ranges: [{ space: "crom", addr: 0, len: 4 }] });
  await sleep(5);
  r.refresh();
  await sleep(5);
  const snaps = calls.filter((c) => c[0] === "snapshot").map((c) => c[1]);
  assertEqual(snaps.at(-2).ranges, [{ space: "crom", addr: 0, len: 4 }]);
  assertEqual([snaps.at(-1).views, snaps.at(-1).ranges], [["lspc"], undefined]);
  // while it runs, a want that replaces another before the refresh keeps its ranges
  r.running = true;
  r.message({ type: "want", views: ["sound"], timeline: null, ranges: [{ space: "vrom", addr: 8, len: 4 }] });
  r.message({ type: "want", views: ["lspc"], timeline: null });
  r.stopped();
  await sleep(5);
  const last = calls.filter((c) => c[0] === "snapshot").at(-1)[1];
  assertEqual([last.views, last.ranges], [["lspc"], [{ space: "vrom", addr: 8, len: 4 }]]);
  r.message({ type: "inputs", list: [[3, 1]] });
  await sleep(5);
  assertEqual(calls.find((c) => c[0] === "setInputs")[1], { list: [[3, 1]] });
});

const failed = await runTests();
process.exit(failed ? 1 : 0);
