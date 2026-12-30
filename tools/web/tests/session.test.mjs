// web/debugger.js's session on the real WASM Debugger: what it announces, stepping, breakpoints,
// running to a line, search, the pad, audio, and the machines' descriptions.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";
import { createSession, hex8, hex6 } from "../../../web/debugger.js";
import { PSX } from "../../../web/psx-view.js";
import { MD } from "../../../web/md-view.js";
import { AMIGA } from "../../../web/amiga-view.js";
import { PADS, bit } from "../../../web/pad.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");

function harness(target, path, desc, Debugger = necro.Debugger) {
  const r = check(target, readFileSync(join(root, path), "utf8"));
  const events = [], frames = [];
  const s = createSession({
    Debugger, target, exe: r.bytes, listing: r.listing, desc,
    emit: (ev, arg) => events.push([ev, arg]), frame: (f) => frames.push(f),
  });
  const flush = (max = 1000) => { let n = 0; while (frames.length && n++ < max) frames.shift()(); return n; };
  const all = (ev) => events.filter((e) => e[0] === ev).map((e) => e[1]);
  const last = (ev) => all(ev).pop();
  return { r, s, events, frames, flush, all, last };
}
const psx = () => harness("psx", "examples/psx/interrupts.s", PSX);
const lineOf = (r, addr) => r.listing.find((e) => e.file === "main.s" && e.address === addr && e.length > 0).line;

test("session: starts at cycle 0 and says so", () => {
  const h = psx();
  h.s.restart();
  assertEqual(h.last("refresh").s.cycle, 0, "cycle");
  assertEqual(h.last("refresh").prev, null, "no previous state");
  assertEqual(h.last("running"), false, "not running");
  assertEqual(h.last("message"), { text: "", cls: "" }, "no message without OpenBIOS");
  assertEqual(h.s.state.cycle, 0, "state");
  h.s.close();
});

test("session: runs to a breakpoint on a line and stops there", () => {
  const h = psx();
  h.s.restart();
  const line = lineOf(h.r, h.r.symbols.handler);
  h.s.toggleBreakpoint(line);
  assertEqual(h.last("breakpoints"), [[line, h.r.symbols.handler >>> 0]], "the breakpoint");
  h.s.run();
  assertEqual(h.last("running"), true, "running");
  h.flush();
  assertEqual(h.last("stop")?.kind, "breakpoint", "stopped");
  assertEqual(h.s.running, false, "not running");
  assertEqual(h.last("refresh").s.stages[4].line, line, "WB at the line");
  assert(h.last("message").text.startsWith("Breakpoint: "), "the message");
  h.s.toggleBreakpoint(line);
  assertEqual(h.s.breakpoints, [], "removed");
  h.s.close();
});

test("session: a line without code breaks on the next line with code", () => {
  const h = psx();
  h.s.restart();
  const blank = 19; // between "la $gp, state" and the comment above the exception vector
  const code = h.r.listing.filter((e) => e.file === "main.s" && e.length > 0).map((e) => e.line);
  assert(!code.includes(blank), "line 19 has no code");
  const next = Math.min(...code.filter((l) => l > blank));
  h.s.toggleBreakpoint(blank);
  assertEqual(h.s.breakpoints.map((b) => b[0]), [next], "moved forward to the next line with code");
  assert(next > blank, "strictly forward");
  h.s.close();
});

/** The real Debugger, its description changed by `describe`; `calls` gets every breakpoint list
 * the session sets, and only the `pc:` and other forms the PlayStation knows reach it. */
function spied(calls, describe) {
  const D = necro.Debugger;
  return {
    lanes: (t) => D.lanes(t),
    listing: (t, e, l) => D.listing(t, e, l),
    describe: (t) => JSON.stringify(describe(JSON.parse(D.describe(t)))),
    load: (...a) => {
      const d = D.load(...a), set = d.set_breakpoints.bind(d);
      d.set_breakpoints = (l) => { calls.push([...l]); return set(l.filter((b) => !b.startsWith("rom:"))); };
      return d;
    },
  };
}

test("session: a line's breakpoint is pc: its address, or rom: its offset when the description says lineBreak rom", () => {
  for (const [lineBreak, expect] of [[undefined, (e) => "pc:" + hex8(e.address)], ["rom", (e) => "rom:" + hex6(e.offset)]]) {
    const calls = [];
    const h = harness("psx", "examples/psx/interrupts.s", PSX, spied(calls, (d) => (lineBreak ? { ...d, lineBreak } : d)));
    h.s.restart();
    const e = h.r.listing.find((x) => x.file === "main.s" && x.address === h.r.symbols.handler && x.length > 0);
    assert(e.offset > 0, "the listing has the line's offset");
    h.s.toggleBreakpoint(e.line);
    assertEqual(calls.at(-1).at(-1), expect(e), "the gutter's breakpoint");
    assertEqual(h.last("breakpoints"), [[e.line, e.address >>> 0]], "announced with its address either way");
    h.s.toggleBreakpoint(e.line);
    h.s.runToLine(e.line);
    assertEqual(calls.at(-1).at(-1), expect(e), "the run to the line's");
    h.s.stop();
    h.s.close();
  }
});

test("session: steps asked for before a frame are applied together, with one refresh", () => {
  const h = psx();
  h.s.restart();
  const before = h.all("refresh").length;
  h.s.stepInstr(1);
  h.s.stepInstr(1);
  h.s.stepInstr(1);
  assertEqual(h.frames.length, 1, "one frame");
  h.flush();
  assertEqual(h.all("refresh").length, before + 1, "one refresh");
  const c = h.s.state.cycle;
  assert(c > 0, "moved");
  h.s.stepCycle(-1);
  h.flush();
  assertEqual(h.s.state.cycle, c - 1, "a cycle back");
  h.s.close();
});

test("session: running to a line forgets that line afterwards", () => {
  const h = psx();
  h.s.restart();
  const line = lineOf(h.r, h.r.symbols.handler);
  h.s.runToLine(line);
  h.flush();
  assertEqual(h.last("refresh").s.stages[4].line, line, "at the line");
  assertEqual(h.s.breakpoints, [], "no breakpoint kept");
  const stops = h.all("stop").length;
  h.s.run();
  h.flush(4); // 2,000,000 cycles: the handler runs again in that time
  assertEqual(h.all("stop").length, stops, "doesn't stop there again");
  assert(h.s.running, "still running");
  h.s.stop();
  h.s.close();
});

test("session: search seeks to a match, and says when there is none", () => {
  const h = psx();
  h.s.restart();
  h.s.run();
  h.flush(4);
  h.s.stop();
  h.s.seek(0);
  h.s.find("irq", "", true);
  assert(h.s.state.cycle > 0, "found an IRQ");
  h.s.find("gp0", "no such text anywhere", true);
  assert(/no match|search again/.test(h.last("message").text), "said so: " + h.last("message").text);
  h.s.close();
});

test("session: the pad set at the cursor shows at that cycle", () => {
  const h = psx();
  h.s.restart();
  h.s.stepInstr(1);
  h.flush();
  const name = PADS.psx.buttons[0];
  h.s.togglePad(name);
  assertEqual(h.s.padShown(h.s.state), bit(name, "psx"), "held at the cursor");
  assert(h.last("message").text.startsWith("Pad 1 from cycle"), "the message");
  h.s.close();
});

test("session: audio from the cursor to the furthest cycle reached", () => {
  const h = psx();
  h.s.restart();
  h.s.run();
  h.flush(2);
  h.s.stop();
  h.s.seek(1000);
  const a = h.s.audio("cursor");
  assert(a && a.length > 0, "samples");
  const v = h.s.audio("view");
  assert(v instanceof Int16Array || v instanceof Float32Array, "the view's samples are a typed array");
  assert(v.length >= 0 && v.length % 2 === 0, "stereo pairs");
  h.s.close();
});

test("session: the selection is what plays, a restart drops it, and a new playback stops the last", () => {
  const h = psx();
  h.s.restart();
  h.s.run();
  h.flush(2);
  h.s.stop();
  const front = h.s.state.frontier;
  h.s.selection = [768 * 10, 768 * 110];
  assertEqual(h.last("selection"), [7680, 84480], "announced");
  assertEqual(h.s.audioRange("view"), [7680, 84480], "the selection, not the view");
  assertEqual(h.s.audio("view").length, 200, "100 stereo samples");
  h.s.selection = [front - 768, front + 1_000_000];
  assertEqual(h.s.audioRange("view"), [front - 768, front], "cut at the furthest cycle reached");
  h.s.selection = [500, 500];
  assertEqual([h.s.selection, h.last("selection")], [null, null], "an empty selection is none");
  assertEqual(h.s.audioRange("view")[0], h.s.view[0], "the view without one");
  h.s.selection = [0, 768];
  let stopped = 0;
  h.s.playback = { p: { stop: () => stopped++ }, from: 0, to: 768, cycle: () => 0 };
  assertEqual(h.last("playback").from, 0, "playback announced");
  h.s.playback = { p: { stop() {} }, from: 0, to: 768, cycle: () => 0 };
  assertEqual(stopped, 1, "the earlier sound stopped");
  h.s.restart();
  assertEqual([h.s.selection, h.s.playback], [null, null], "a restart drops both");
  h.s.close();
});

test("session: once closed it does nothing", () => {
  const h = psx();
  h.s.restart();
  h.s.close();
  assertEqual(h.s.dbg, null, "freed");
  h.s.stepInstr(1);
  h.s.run();
  assertEqual(h.frames.length, 0, "no frame asked for");
  assertEqual(h.s.audio("cursor"), null, "no audio");
});

test("session: the PlayStation's description", () => {
  const h = psx();
  h.s.restart();
  const st = h.s.state;
  const sections = PSX.cpuSections(st, null);
  assertEqual(sections.map((x) => x.title), ["Pipeline", "Registers", "System"], "sections");
  assert(sections[1].html.includes("pc"), "the PC");
  assert(PSX.position(st).startsWith("frame "), "position");
  assertEqual(PSX.stopWindow({ text: "SPU IRQ at 1000" }), "psx-spu", "SPU stop");
  assertEqual(PSX.stopWindow({ text: "GTE busy" }), "psx-gte", "GTE stop");
  assertEqual(PSX.stopWindow({ text: "unmapped write" }), null, "other stop");
  assertEqual(PSX.options({ bios: { rom: 1 }, useBios: true }), { bios: { rom: 1 } }, "with OpenBIOS");
  assertEqual(PSX.options({ bios: null, useBios: true }), {}, "no OpenBIOS to use");
  h.s.close();
});

test("session: the Mega Drive's session and description", () => {
  const h = harness("genesis", "examples/genesis/sprites.s", MD);
  h.s.restart();
  h.s.stepInstr(1);
  h.flush();
  const st = h.s.state;
  assertEqual(st.machine, "genesis", "machine");
  assertEqual(MD.cpuSections(st, null).map((x) => x.title), ["68000", "Registers", "System"], "sections");
  assert(MD.position(st).startsWith("frame "), "position");
  assertEqual(MD.stopWindow({ text: "anything" }), null, "no window for stops");
  h.s.close();
});

test("session: run, stop and run again before a frame make one run, not two", () => {
  const h = psx();
  h.s.restart();
  h.s.run();
  h.s.stop();
  h.s.run();
  assertEqual(h.frames.length, 2, "two ticks asked for");
  h.frames.splice(0).forEach((f) => f());
  assertEqual(h.frames.length, 1, "one run goes on");
  h.s.stop();
  h.flush();
  h.s.close();
});

test("session: closed while a run or a step waits for its frame, nothing happens on it", () => {
  const h = psx();
  h.s.restart();
  h.s.run();
  h.s.close();
  const before = h.events.length;
  h.flush();
  assertEqual(h.events.length, before, "the run's tick does nothing");
  const k = psx();
  k.s.restart();
  k.s.stepInstr(1);
  k.s.close();
  const was = k.events.length;
  k.flush();
  assertEqual(k.events.length, was, "the step does nothing");
});

test("session: a run or a step that throws stops and says why", () => {
  const h = psx();
  h.s.restart();
  h.s.dbg.run = () => { throw new Error("boom"); };
  h.s.run();
  h.flush();
  assertEqual(h.s.running, false, "not running");
  assertEqual(h.last("running"), false, "announced");
  assertEqual(h.last("message").cls, "error", "an error");
  assert(h.last("message").text.includes("boom"), "the error: " + h.last("message").text);
  h.s.dbg.step_instr = () => { throw new Error("bang"); };
  h.s.stepInstr(1);
  h.flush();
  assert(h.last("message").text.includes("bang"), "the step's error: " + h.last("message").text);
  assertEqual(h.last("message").cls, "error", "an error");
  h.s.close();
});

test("session: a restart that fails to load leaves no state of the program before", () => {
  const desc = { ...PSX, options: (o) => { if (o.fail) throw new Error("no such BIOS"); return {}; } };
  const h = harness("psx", "examples/psx/interrupts.s", desc);
  h.s.restart();
  assert(h.s.state, "a state");
  h.s.restart({ fail: true });
  assertEqual(h.s.state, null, "no state");
  assertEqual(h.s.dbg, null, "no machine");
  assertEqual(h.last("message").cls, "error", "said so");
  h.s.close();
});

test("session: a machine that throws while seeking, searching, setting the pad or refreshing after steps shows the error", () => {
  const h = psx();
  h.s.restart();
  const boom = () => { throw new Error("boom"); };
  h.s.dbg.seek = boom;
  h.s.seek(100);
  assertEqual(h.last("message"), { text: "Error: boom", cls: "error" }, "seek");
  h.s.dbg.find = boom;
  h.s.find("pc", "0", true);
  assertEqual(h.last("message").cls, "error", "find");
  h.s.dbg.input = boom;
  h.s.togglePad(PADS.psx.buttons[0]);
  assertEqual(h.last("message").cls, "error", "the pad");
  h.s.dbg.state = boom;
  h.s.stepInstr(1);
  h.flush();
  assertEqual(h.last("message").cls, "error", "the refresh after a step");
  delete h.s.dbg.state;
  h.s.close();
});

const amiga = (Debugger) => harness("amiga", "examples/amiga/input.s", AMIGA, Debugger);

test("session: the Amiga's line breakpoints are at runtime addresses", () => {
  const h = amiga();
  h.s.restart();
  const first = h.r.listing.find((e) => e.file === "main.s" && e.length > 0);
  h.s.toggleBreakpoint(first.line);
  const [[line, address]] = h.last("breakpoints");
  assertEqual(line, first.line, "the line");
  assert(address >= 0x20000, "at the hunk's load address or above: " + address.toString(16));
  h.s.run();
  h.flush();
  const stop = h.last("stop");
  assertEqual(stop?.kind, "breakpoint", "stopped on it");
  assertEqual(stop.text, "breakpoint at " + hex6(address), "where");
  h.s.close();
});

test("session: the Amiga's session and description", () => {
  const h = amiga();
  h.s.restart();
  // the VM doesn't describe the Amiga yet: its audio log is the view's own
  assertEqual(h.s.sampling, { cycles: 161, rate: 44061 }, "Paula's rate, a sample every 161 cycles");
  h.s.stepInstr(1);
  h.flush();
  const st = h.s.state;
  assertEqual(st.machine, "amiga", "machine");
  assertEqual(AMIGA.cpuSections(st, null).map((x) => x.title), ["68000", "Registers", "System"], "sections");
  assert(AMIGA.position(st).startsWith("frame "), "position");
  h.s.close();
});

test("session: a pc breakpoint on the Amiga stops after the line's instruction", () => {
  const h = amiga();
  h.s.restart();
  const line = lineOf(h.r, h.r.symbols.loop); // the main loop's `bsr wait_frame`
  h.s.toggleBreakpoint(line);
  const [[, address]] = h.last("breakpoints");
  h.s.run();
  h.flush();
  const stop = h.last("stop");
  assertEqual(stop?.kind, "breakpoint", "stopped");
  assertEqual(stop.text, "breakpoint at " + hex6(address), "where");
  const cpu = h.last("refresh").s.cpu;
  // the stop is after the line's `bsr`: its instruction is done and the subroutine's first one
  // (wait_frame's, at its symbol plus the hunk's load address $20000) is the one running
  assertEqual(cpu.instr?.pc, hex6(h.r.symbols.wait_frame + 0x20000), "wait_frame's first instruction runs");
  assert(cpu.instr.line !== line, "not the line's own instruction");
  h.s.close();
});

test("session: the joystick is port 1 on the Amiga", () => {
  const h = amiga();
  h.s.restart();
  h.s.togglePad("Fire");
  assertEqual(h.s.padShown(h.s.state), 16, "shown at the cursor");
  h.s.stepCycle(1);
  h.flush();
  assertEqual(JSON.parse(h.s.dbg.state()).pad, 16, "the machine holds fire");
  assert(h.last("message").text.startsWith("Joystick (port 2) from cycle"), "the message: " + h.last("message").text);
  h.s.close();
});

test("session: mouse moves are summed into one input per run chunk", () => {
  const sent = [];
  const Debugger = {
    lanes: (t) => necro.Debugger.lanes(t),
    listing: (t, e, l) => necro.Debugger.listing(t, e, l),
    load: (...a) => {
      const d = necro.Debugger.load(...a);
      const input = d.input.bind(d);
      d.input = (port, value) => { sent.push([port, value]); input(port, value); };
      return d;
    },
  };
  const h = amiga(Debugger);
  h.s.restart();
  const chunk = () => { sent.length = 0; h.frames.shift()(); return sent.filter((x) => x[0] === 0); };
  h.s.run();
  h.s.mouse(5, -3, 1);
  h.s.mouse(10, 0, 1);
  assertEqual(h.s.mousePending, { dx: 15, dy: -3, buttons: 1 }, "summed");
  assertEqual(chunk(), [[0, 15 | 0xFD << 8 | 1 << 16]], "one input for both moves");
  assertEqual(h.s.mousePending, { dx: 0, dy: 0, buttons: 1 }, "sent");
  assertEqual(chunk(), [], "nothing moved, the buttons as they were: nothing sent");
  h.s.mouse(200, 0, 0);
  assertEqual(chunk(), [[0, 127 | 0 << 8]], "at most 127");
  assertEqual(chunk(), [[0, 73]], "the rest in the next chunk");
  assertEqual(chunk(), [], "then nothing");
  h.s.stop();
  h.flush();
  h.s.close();
});

test("session: paused, the mouse goes in at the cursor and replaces what was set there", () => {
  const h = amiga();
  h.s.restart();
  h.s.mouse(3, 4, 0);
  h.s.mouse(2, 0, 2);
  h.s.stepCycle(1);
  h.flush();
  const i = JSON.parse(h.s.dbg.state()).input;
  assertEqual([i.mouse_x, i.mouse_y, i.left, i.right], [5, 4, false, true], "one input of the sum");
  h.s.close();
});

test("session: after a seek, the mouse at the cursor starts from nothing", () => {
  const h = amiga();
  h.s.restart();
  h.s.mouse(3, 4, 0);
  h.s.seek(h.s.dbg.cycle());
  h.s.mouse(2, 0, 2);
  h.s.stepCycle(1);
  h.flush();
  const i = JSON.parse(h.s.dbg.state()).input;
  assertEqual([i.mouse_x, i.mouse_y, i.right], [2, 0, true], "the move after the seek replaces the one before");
  h.s.close();
});

test("session: the Mega Drive and the PlayStation keep their pad on port 0", () => {
  assertEqual([PSX.padPort, MD.padPort, PSX.mousePort, MD.mousePort], [undefined, undefined, undefined, undefined], "no ports");
  const h = harness("genesis", "examples/genesis/sprites.s", MD);
  h.s.restart();
  h.s.togglePad(PADS.genesis.buttons[0]);
  h.s.stepCycle(1);
  h.flush();
  assertEqual(JSON.parse(h.s.dbg.state()).pad, bit(PADS.genesis.buttons[0], "genesis"), "port 0");
  h.s.close();
  const p = psx();
  p.s.restart();
  p.s.togglePad(PADS.psx.buttons[0]);
  assertEqual(p.s.padShown(p.s.state), bit(PADS.psx.buttons[0], "psx"), "port 0");
  p.s.close();
});

test("session: Debugger.listing leaves the PlayStation's and the Mega Drive's listings alone", () => {
  for (const [target, path] of [["psx", "examples/psx/interrupts.s"], ["genesis", "examples/genesis/sprites.s"]]) {
    const r = check(target, readFileSync(join(root, path), "utf8"));
    const out = necro.Debugger.listing(target, r.bytes, r.listing);
    assertEqual(out.map((e) => e.address), r.listing.map((e) => e.address), target + ": the same addresses");
  }
});

test("session: Ctrl shortcuts stay the browser's on the PlayStation and the Mega Drive", () => {
  for (const [target, path, desc, keys] of [
    ["psx", "examples/psx/interrupts.s", PSX, ["KeyZ", "KeyA", "KeyR"]],
    ["genesis", "examples/genesis/fm.s", MD, ["KeyZ", "KeyC", "KeyX"]],
  ]) {
    const h = harness(target, path, desc);
    h.s.restart();
    h.s.run();
    for (const code of keys) {
      assert(h.s.pad.has(code), `${target} ${code} is a pad key`);
      assert(!h.s.takesCtrl({ code, ctrlKey: true }, false), `${target} Ctrl+${code} is the browser's`);
      assert(!h.s.takesCtrl({ code, ctrlKey: true }, true), `${target} Ctrl+${code} in a keyboard box too`);
    }
    h.s.stop();
    h.s.close();
  }
});
