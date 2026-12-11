# VS Code debugger, phase 1 (the debug adapter) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Debug PlayStation programs from VS Code with the necro-vm: F5, gutter breakpoints, stepping forwards and backwards (including Reverse Continue), registers and memory in VS Code's debug views, the cycle count in the status bar.

**Architecture:** A VS Code-free engine (`editors/vscode/dap/session.mjs`) wraps the WASM `Debugger` and runs in a worker thread; a VS Code-free protocol layer (`dap/adapter.mjs`) translates the Debug Adapter Protocol to engine calls; `editors/vscode/debug.js` is the only VS Code code (inline adapter, launch configs, status bar). The same adapter also runs over stdio (`dap/necro-dap.mjs`) for other IDEs. Everything machine-specific comes from a machine description the VM provides (`Debugger.describe(target)`).

**Tech Stack:** Rust (necro-vm, necro-wasm with wasm-bindgen), Node ES modules, `node:worker_threads`, VS Code extension API (CommonJS), the Debug Adapter Protocol (no npm dependency: the extension has none and keeps none).

**Spec:** `docs/superpowers/specs/2026-12-08-vscode-debugger-design.md` (phase 1 only; phase 2 is planned after this ships)

## Global Constraints

- `dap/session.mjs`, `dap/adapter.mjs`, `dap/client.mjs` and `dap/necro-dap.mjs` never import `vscode`; `dap/adapter.mjs` never imports the WASM.
- The adapter and the engine contain no PlayStation names: registers, frames, filters, the call-instruction pattern and the run chunk all come from the description.
- No npm dependencies are added to `editors/vscode` (it has none at runtime).
- All debugger views are read-only in phase 1 (no setVariable, no writeMemory).
- Commit messages are high-level and human-readable, with **no Co-Authored-By or other trailer**. Never commit `media/`.
- Examples, fixtures and docs use necroassembler's own syntax (no GNU-as directives such as `.set noreorder`).
- Web build first: `bash tools/build-web.sh` builds `web/pkg`; `node tools/editors/build.mjs` copies it into `editors/vscode/lib/`. Web tests: `node tools/web/run_tests.mjs`. Extension tests: `node tools/editors/test.mjs`.
- The pipeline stage names are the VM's: `IF`, `RD`, `ALU`, `MEM`, `WB` (the spec's "ID/EX" were illustrative). `state().stages` lists them in that order; frames show them reversed, WB first.

## File structure

| File | Responsibility |
|---|---|
| `crates/necro-vm/src/timeline.rs` | `Timeline::run_back`: back to the last stop before the cursor |
| `crates/necro-vm/src/psx/session.rs` | `Session::run_back` (JSON like `run`), `DESCRIPTION` (the PlayStation's machine description) |
| `crates/necro-wasm/src/debugger.rs` | `Debugger.run_back()`, static `Debugger.describe(target)` |
| `tools/editors/build.mjs` | copies `web/bios` into `lib/bios`; adds the `breakpoints` contribution and debug activation events |
| `editors/vscode/dap/session.mjs` | the engine: source mapping, breakpoints, stepping, frames, variables, memory, status |
| `editors/vscode/dap/node-host.mjs` | Node-only: loads the WASM, assembles a launch's program, reads the BIOS |
| `editors/vscode/dap/client.mjs` | the engine behind one async interface: in-process (`local`) or in a worker (`connectWorker`) |
| `editors/vscode/dap/worker.mjs` | worker-thread entry: serves an engine over `parentPort` |
| `editors/vscode/dap/adapter.mjs` | Debug Adapter Protocol ⇄ client |
| `editors/vscode/dap/necro-dap.mjs` | the adapter over stdio, for other IDEs |
| `editors/vscode/debug.js` | VS Code glue: debug type, configuration provider, inline adapter, status bar |
| `editors/vscode/package.json` | `debuggers` contribution |
| `tools/editors/fixtures/calls.psx.s` | a small program with a call, for the tests |
| `tools/editors/test-debug.mjs` | engine, adapter and stdio tests under plain Node |

---

### Task 1: Reverse Continue and the machine description in the VM

**Files:**
- Modify: `crates/necro-vm/src/timeline.rs` (add `run_back` after `step_back_instr`; extend the test `Toy`)
- Modify: `crates/necro-vm/src/psx/session.rs` (`run_back`, `DESCRIPTION`, a shared stop-to-JSON helper)
- Modify: `crates/necro-wasm/src/debugger.rs` (`run_back`, `describe`)
- Test: `crates/necro-vm/src/timeline.rs` tests module, `crates/necro-vm/src/psx/session.rs` tests module, `tools/web/tests/debugger.test.mjs`

**Interfaces:**
- Produces: `Timeline::run_back(&mut self) -> Option<Stop>`; `Session::run_back(&mut self) -> String` returning `{"cycle":N,"stop":null|{"kind","text"}}` exactly like `Session::run`; `pub const DESCRIPTION: &str` in `necro_vm::psx::session`; WASM `Debugger.prototype.run_back(): string` and static `Debugger.describe(target: string): string` (throws for an unknown target).

- [ ] **Step 1: Let the test machine raise breakpoints.** In `timeline.rs`'s tests module, add a field to `Toy` and raise a stop when the cycle reaches one:

```rust
    struct Toy {
        cycle: u64,
        x: u32,
        mem: PagedMem,
        retired: Option<u32>,
        halt_at: u64,
        stop: Option<Stop>,
        sample: Option<(i16, i16)>,
        /// Cycles at which a breakpoint stops it.
        breaks: Vec<u64>,
    }
```

In `Toy::new` add `breaks: vec![]`. In `tick`, after the existing `if self.cycle == self.halt_at { ... }`:

```rust
            if self.breaks.contains(&self.cycle) {
                self.stop = Some(Stop::Breakpoint(format!("at {}", self.cycle)));
            }
```

- [ ] **Step 2: Write the failing test** (same tests module):

```rust
    #[test]
    fn running_back_lands_on_each_earlier_stop_then_the_start() {
        let mut t = timeline();
        t.m.breaks = vec![1_500, 4_200, 9_000];
        assert_eq!(t.run(20_000), Some(Stop::Breakpoint("at 1500".into())));
        assert_eq!(t.run(20_000), Some(Stop::Breakpoint("at 4200".into())));
        assert_eq!(t.run(20_000), Some(Stop::Breakpoint("at 9000".into())));
        t.run(500);
        assert_eq!(t.run_back(), Some(Stop::Breakpoint("at 9000".into())));
        assert_eq!(t.cycle(), 9_000);
        assert_eq!(t.m.state_hash(), hash_at(9_000));
        assert_eq!(t.run_back(), Some(Stop::Breakpoint("at 4200".into())), "strictly before the cursor");
        assert_eq!(t.cycle(), 4_200);
        assert_eq!(t.run_back(), Some(Stop::Breakpoint("at 1500".into())));
        assert_eq!(t.run_back(), None);
        assert_eq!(t.cycle(), 0, "no earlier stop: the start");
    }
```

- [ ] **Step 3: Run it to see it fail.** Run: `cargo test -p necro-vm --lib running_back` — Expected: compile error, `no method named run_back`.

- [ ] **Step 4: Implement `run_back`** in `impl<M: Machine> Timeline<M>`, after `step_back_instr`:

```rust
    /// Goes back to the last cycle before this one where the machine stopped (a breakpoint or
    /// an error), replaying one snapshot interval at a time going backwards, and returns that
    /// stop. With none, goes to the first snapshot and returns None.
    pub fn run_back(&mut self) -> Option<Stop> {
        let cur = self.cycle();
        let mut end = cur;
        let mut quiet = Trace::default();
        loop {
            let k = self.snaps.partition_point(|s| s.cycle < end).max(1) - 1;
            let start = self.snaps[k].cycle;
            self.goto(start);
            let mut last = None;
            while self.cycle() < end && self.m.halted().is_none() {
                if let Some(s) = self.step_with(&mut quiet) {
                    if self.cycle() < cur {
                        last = Some((self.cycle(), s));
                    }
                }
            }
            if let Some((c, s)) = last {
                self.seek(c);
                return Some(s);
            }
            if k == 0 {
                self.seek(start);
                return None;
            }
            end = start;
        }
    }
```

- [ ] **Step 5: Run the test.** Run: `cargo test -p necro-vm --lib running_back` — Expected: PASS.

- [ ] **Step 6: Session side, failing test first.** In `crates/necro-vm/src/psx/session.rs`'s tests module (next to the test that calls `set_breakpoints(&["unmapped".into(), "pc:80010008".into()])`), add:

```rust
    #[test]
    fn run_back_returns_to_the_previous_breakpoint_as_json() {
        let mut s = session();
        s.set_breakpoints(&["pc:80010008".into()]).unwrap();
        let first = s.run(1_000_000);
        assert!(first.contains("80010008"), "{first}");
        let hit = s.step_cycle(0);
        s.set_breakpoints(&[]).unwrap();
        s.run(1_000);
        s.set_breakpoints(&["pc:80010008".into()]).unwrap();
        let back = s.run_back();
        assert!(back.contains("\"kind\":\"breakpoint\"") && back.contains("80010008"), "{back}");
        assert_eq!(s.step_cycle(0), hit);
        assert!(DESCRIPTION.contains("\"machine\":\"psx\""));
    }
```

`session()` is the module's existing test helper (a small program at `80010000` with a listing for `main.s`). The program needn't reach `80010008` twice: `run_back` from after the first hit finds that same hit.

- [ ] **Step 7: Implement.** In `session.rs`, move the stop-to-JSON code of `run` into a helper and add `run_back` and the description:

```rust
/// The PlayStation as the debugger front ends see it: Call Stack entries (`frames`: the key of
/// state()'s pipeline stages, shown last stage first), Variables scopes (the keys of state() each
/// shows; an object or array among them is spread into its members), the breakpoint checkboxes,
/// the status line's keys, how a call looks (for Step Over) and where it returns, and how many
/// cycles one chunk of Continue runs (about a frame).
pub const DESCRIPTION: &str = r#"{"machine":"psx","frames":"stages","status":{"cycle":"cycle","frame":"frame","line":"scanline"},"scopes":[{"name":"CPU","keys":["pc","named","hi","lo"]},{"name":"COP0","keys":["cop0"]},{"name":"GTE","keys":["gte"]},{"name":"Interrupts and DMA","keys":["irq","dma"]},{"name":"Timers","keys":["timers"]},{"name":"GPU","keys":["gpustat","gpu"]},{"name":"SPU","keys":["spu"]}],"breakpoints":[{"id":"unmapped","label":"Unmapped access","default":true},{"id":"spuirq","label":"SPU IRQ"},{"id":"keyon","label":"SPU key on"},{"id":"voiceend","label":"SPU voice end"},{"id":"gpufull","label":"GPU FIFO full"},{"id":"irq","label":"Interrupt","condition":"IRQ number, 0-10"}],"step":{"call":"^(jalr?|bltzal|bgezal) ","returnAfter":8,"returnRegister":"named.ra"},"memory":"cpu","chunk":564480}"#;

fn stop_json(cycle: u64, stop: Option<Stop>) -> String {
    let stop = match stop {
        None => "null".to_string(),
        Some(Stop::Breakpoint(w)) => obj(&[("kind", str("breakpoint")), ("text", str(&w))]),
        Some(Stop::Error(w)) => obj(&[("kind", str("error")), ("text", str(&w))]),
    };
    obj(&[("cycle", cycle.to_string()), ("stop", stop)])
}
```

and in `impl Session`:

```rust
    pub fn run(&mut self, max: u64) -> String {
        let stop = self.t.run(max);
        stop_json(self.t.cycle(), stop)
    }

    /// Back to the last breakpoint hit (or error) before the cursor; with none, to the start.
    pub fn run_back(&mut self) -> String {
        let stop = self.t.run_back();
        stop_json(self.t.cycle(), stop)
    }
```

- [ ] **Step 8: WASM exports.** In `crates/necro-wasm/src/debugger.rs`, inside `impl Debugger`:

```rust
    /// Back to the last breakpoint hit before the cursor (JSON like run()); with none, the start.
    pub fn run_back(&mut self) -> String {
        self.s.run_back()
    }

    /// The machine description for `target`, as JSON (see necro_vm::psx::session::DESCRIPTION).
    pub fn describe(target: &str) -> Result<String, JsValue> {
        match target {
            "psx" => Ok(necro_vm::psx::session::DESCRIPTION.to_string()),
            _ => Err(JsValue::from_str(&format!("the debugger only knows the PlayStation (psx) so far, not '{target}'"))),
        }
    }
```

- [ ] **Step 9: Web test.** Append to `tools/web/tests/debugger.test.mjs`:

```js
test("debugger: runs back to the previous breakpoint, and describes the machine", () => {
  const { r, d } = session();
  d.set_breakpoints(["pc:" + hex8(r.symbols.handler)]);
  JSON.parse(d.run(3_000_000));
  const hit = d.cycle();
  d.set_breakpoints([]);
  d.run(1_000);
  d.set_breakpoints(["pc:" + hex8(r.symbols.handler)]);
  const back = JSON.parse(d.run_back());
  assertEqual(back.stop?.kind, "breakpoint", "stop");
  assertEqual(d.cycle(), hit, "the same cycle");
  const desc = JSON.parse(necro.Debugger.describe("psx"));
  assertEqual(desc.machine, "psx");
  assert(desc.breakpoints.some((b) => b.id === "unmapped" && b.default), "unmapped on by default");
  let threw = false;
  try { necro.Debugger.describe("genesis"); } catch { threw = true; }
  assert(threw, "an unknown target throws");
  d.free();
});
```

- [ ] **Step 10: Build and run everything touched.** Run: `cargo test -p necro-vm`, `cargo clippy -p necro-vm -p necro-wasm -- -D warnings`, `bash tools/build-web.sh`, `node tools/web/run_tests.mjs` — Expected: all pass.

- [ ] **Step 11: Commit.**

```bash
git add crates/necro-vm/src/timeline.rs crates/necro-vm/src/psx/session.rs crates/necro-wasm/src/debugger.rs tools/web/tests/debugger.test.mjs
git commit -m "Let the debugger run back to the previous breakpoint, and describe the PlayStation to debugger front ends"
```

---

### Task 2: The engine (`session.mjs`), its Node host and its tests

**Files:**
- Modify: `tools/editors/build.mjs` (copy `web/bios/openbios.bin` and `openbios.sym` into `lib/bios/` when present)
- Create: `editors/vscode/dap/session.mjs`
- Create: `editors/vscode/dap/node-host.mjs`
- Create: `tools/editors/fixtures/calls.psx.s`
- Create: `tools/editors/test-debug.mjs`

**Interfaces:**
- Consumes (Task 1): `Debugger.load(target, exe, listing, options)`, `run(max)`, `run_back()`, `step_instr(n)`, `set_breakpoints(list)` (throws a string on a bad one), `state()`, `memory(addr, len, space)`, `cycle()`, static `Debugger.describe(target)`; `state().stages[k]` = `{stage, pc?, text?, file?, line?, label?}`; the description of Task 1.
- Produces (used by Tasks 3-5): `class Session` in `dap/session.mjs`:
  - `new Session({ necro, prepare, emit })` — `necro` is the WASM module, `prepare(args)` returns `{ target, exe: Uint8Array, listing, symbols, bios? }` or throws, `emit(event, body)` receives `"stopped"` `{reason, text?}`, `"status"` `{cycle, frame, line, delta, back}`, `"output"` `{text}`.
  - `async launch(args)` → `{ description }`; `args` = `{ program, target?, bios?, stopOnEntry?, quietEntry? }` plus anything `prepare` reads. Emits the entry stop (with `quietEntry`, only a `"status"`: the caller reports the entry itself), or starts running when `stopOnEntry` is false.
  - `setBreakpoints({ file, lines })` → `[{ line, verified, message? }]`
  - `setFilters({ filters, conditions })` → `[{ verified, message? }]` (one per filter)
  - `async continue()`, `pause()`, `async next()`, `stepIn()`, `async stepOut()`, `stepBack()`, `reverseContinue()` — each ends with exactly one `"stopped"` event.
  - `frames()` → `[{ id, name, pc, file?, line? }]`, top first
  - `scopes()` → `[{ name, ref }]`; `variables({ ref })` → `[{ name, value, ref, memoryReference? }]` (`ref` 0 = leaf)
  - `readMemory({ address, count })` → `Uint8Array`
  - `evaluate({ expression })` → `{ result }` or `null`
  - `status()` → `{ cycle, frame, line, delta, back }`
  - `call(method, params)` — dispatch by name (used by the clients)
- Produces: `dap/node-host.mjs` exports `necro` (initialized WASM module) and `prepare(args)`.

- [ ] **Step 1: The BIOS in the extension.** In `tools/editors/build.mjs`, in the `else` branch that writes `lib/`, after the `for (const f of ["index.json", "cycles.json"])` loop:

```js
  // OpenBIOS for the debugger's "bios": "openbios" (tools/build-web.sh copies it into web/bios)
  const bios = join(root, "web", "bios");
  if (existsSync(join(bios, "openbios.bin"))) {
    mkdirSync(join(lib, "bios"), { recursive: true });
    for (const f of ["openbios.bin", "openbios.sym", "LICENSE"]) if (existsSync(join(bios, f))) copyFileSync(join(bios, f), join(lib, "bios", f));
  }
```

- [ ] **Step 2: The fixture.** Create `tools/editors/fixtures/calls.psx.s` (the tests find lines by their trailing markers, so line numbers don't matter):

```
# A call and a return, for the debugger tests: `double` doubles $a0 into $v0.

start:  li      $s0, 0                  # @start
        jal     double                  # @call
        li      $a0, 21                 # @delay
        move    $s0, $v0                # @after

loop:   j       loop                    # @loop
        nop

double: addu    $v0, $a0, $a0           # @double
        jr      $ra                     # @return
        nop                             # @retdelay

# nothing after this line assembles                                    @nocode
```

- [ ] **Step 3: The Node host.** Create `editors/vscode/dap/node-host.mjs`:

```js
// The engine's Node side: the WASM module, assembling a launch's program from disk, and the
// BIOS. Kept apart from session.mjs so that the engine itself could run in a browser worker.

import { readFileSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import * as core from "../src/core.mjs";

const lib = join(dirname(fileURLToPath(import.meta.url)), "..", "lib");
export const necro = core.necro;

/** { program, target?, languageId?, bios?, includePaths?, defines? } -> what Session.launch loads. */
export function prepare(args) {
  if (!args.program) throw new Error("launch: no program (the source file to assemble)");
  const program = resolve(args.program);
  const target = core.targetFor(program, args.languageId || "necro-mips", args.target || "");
  if (!target) throw new Error(`launch: no target for ${program} (name it game.psx.s or set "target")`);
  const read = core.reader({ includePaths: (args.includePaths || []).map((p) => resolve(dirname(program), p)) });
  const r = core.assemble(readFileSync(program, "utf8"), target, program, { read, defines: args.defines || {} });
  if (!r.ok) {
    const first = r.problems.find((p) => p.severity === "error") || r.problems[0];
    throw new Error(`launch: ${program} does not assemble: ${first.file || program}:${first.line}: ${first.message}`);
  }
  let bios;
  if (args.bios) {
    const rom = args.bios === "openbios" ? join(lib, "bios", "openbios.bin") : resolve(args.bios);
    if (!existsSync(rom)) throw new Error(`launch: no BIOS at ${rom}`);
    const sym = rom.replace(/\.[^.\\/]*$/, "") + ".sym";
    bios = { rom: new Uint8Array(readFileSync(rom)), symbols: existsSync(sym) ? readFileSync(sym, "utf8") : "" };
  }
  return { target, exe: r.bytes, listing: r.listing, symbols: r.symbols, bios };
}
```

and export the WASM module from `editors/vscode/src/core.mjs` by adding, after the `await init(...)` line:

```js
/** The WASM module itself, for the debugger (Debugger.load, Debugger.describe). */
export { necro };
```

- [ ] **Step 4: Write the failing engine tests.** Create `tools/editors/test-debug.mjs`:

```js
// Tests the VS Code debugger without VS Code: the engine (editors/vscode/dap/session.mjs), the
// protocol adapter in process, and the stdio adapter for other IDEs.
//
//   bash tools/build-web.sh && node tools/editors/build.mjs && node tools/editors/test-debug.mjs

import { readFileSync } from "node:fs";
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
});

test("engine: a launch that does not assemble throws with the error's line", async () => {
  const { s } = engine();
  let msg = "";
  try { await s.launch({ program: join(here, "fixtures", "missing.psx.s") }); } catch (e) { msg = String(e.message || e); }
  assert(msg.includes("missing.psx.s"), msg);
});

const failed = await runTests();
process.exit(failed ? 1 : 0);
```

- [ ] **Step 5: Run them to see them fail.** Run: `bash tools/build-web.sh && node tools/editors/build.mjs && node tools/editors/test-debug.mjs` — Expected: fails to import `session.mjs`.

- [ ] **Step 6: Implement the engine.** Create `editors/vscode/dap/session.mjs`:

```js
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
    this.paused = false;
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
    this.d = this.necro.Debugger.load(p.target, p.exe, p.listing, p.bios ? { bios: p.bios } : {});
    this.symbols = p.symbols || {};
    for (const e of p.listing) {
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
    if (p.bios && args.stopOnEntry !== false) {
      this._apply(["sideload"]);
      const stop = await this._run();
      this._apply();
      if (stop.kind === "breakpoint") entry();
      else this._reportStop(stop);
    } else if (args.stopOnEntry !== false) {
      entry();
    } else {
      this.continue();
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

  /** The VM's breakpoints: the gutter's, the filters', and `extra` (Step Over's return address). */
  _apply(extra = []) {
    if (!this.d) return;
    this.d.set_breakpoints([...[...this.sourceBps.values()].flat(), ...this.filterBps, ...extra]);
  }

  // ---------------------------------------------------------------- running and stepping

  async continue() {
    await this._runUntilStop();
  }

  pause() {
    this.paused = true;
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
    this._apply([target]);
    try {
      const stop = await this._run();
      if (stop && stop.kind === "breakpoint" && this.frames()[0]?.pc === (addr >>> 0) && !this._userBreakAt(addr)) return false;
      if (stop) this._reportStop(stop);
      return !!stop;
    } finally {
      this._apply();
    }
  }

  _userBreakAt(addr) {
    return [...this.sourceBps.values()].flat().includes("pc:" + hex8(addr));
  }

  /** Runs a chunk at a time until a breakpoint, an error or Pause: { kind, text? }. */
  async _run() {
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
    if (stop.kind === "pause") this._stopped("pause");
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
    if (!(expression in this.symbols)) return null;
    const addr = this.symbols[expression] >>> 0;
    const b = this.readMemory({ address: addr, count: 4 });
    const word = (b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)) >>> 0;
    return { result: `${expression} = ${hex8(addr)}: ${hex8(word)}`, memoryReference: hex8(addr) };
  }
}
```

Notes for the implementer:
- `setFilters` checks each filter by giving the VM only that one breakpoint (`set_breakpoints([spec])` throws on a bad one), then `_apply` restores the full list.
- `next` relies on the top frame being the instruction that just retired after `step_instr(1)`; the web test "runs to a breakpoint on the interrupt handler" shows `stages[4]` (WB) holds it.
- The `back` field of `status()` is 0 in phase 1 (the timeline doesn't expose its oldest snapshot yet); keep the field so the status bar's tooltip can use it later.

- [ ] **Step 7: Run the tests.** Run: `node tools/editors/test-debug.mjs` — Expected: all engine tests PASS. If "step back" lands on a different line, print `b.s.frames()` and check which instruction retired last before the return; the delay slot after `jr $ra` retires right before the instruction at the return address.

- [ ] **Step 8: Commit.**

```bash
git add tools/editors/build.mjs editors/vscode/src/core.mjs editors/vscode/dap/session.mjs editors/vscode/dap/node-host.mjs tools/editors/fixtures/calls.psx.s tools/editors/test-debug.mjs
git commit -m "Add the debugger engine behind the VS Code extension: source breakpoints, stepping over calls, stepping back and reverse continue, frames, variables and memory"
```

---

### Task 3: The engine in a worker, and one client interface

**Files:**
- Create: `editors/vscode/dap/worker.mjs`
- Create: `editors/vscode/dap/client.mjs`
- Modify: `tools/editors/test-debug.mjs` (one worker test)

**Interfaces:**
- Consumes (Task 2): `Session`, `Session.call(method, params)`, `node-host.mjs`'s `necro` and `prepare`.
- Produces: `dap/client.mjs` exports
  - `local(session)` → a client for an engine in this thread
  - `connectWorker(worker)` → a client for an engine in a `node:worker_threads` `Worker` running `worker.mjs`
  - both clients: `call(method, params) → Promise<result>` (rejects with an `Error` carrying the engine's message), `onEvent(fn)` where `fn(event, body)`, `close()`.
  - `newLocalSession()` → `local(new Session({ necro, prepare, emit }))` wired to its own event list (for necro-dap and tests).
- Worker protocol: to the worker `{ id, method, params }`; from it `{ id, result }`, `{ id, error }` or `{ event, body }`. `Uint8Array` results travel as they are (structured clone).

- [ ] **Step 1: Failing test.** Append to `tools/editors/test-debug.mjs`, before `const failed = await runTests();`:

```js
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
```

- [ ] **Step 2: Run to see it fail.** Run: `node tools/editors/test-debug.mjs` — Expected: FAIL, cannot import `client.mjs`.

- [ ] **Step 3: Implement.** Create `editors/vscode/dap/worker.mjs`:

```js
// A worker thread serving one debugging engine: { id, method, params } in, { id, result | error }
// and { event, body } out. A long run here never blocks the editor's own thread.

import { parentPort } from "node:worker_threads";
import { Session } from "./session.mjs";
import { necro, prepare } from "./node-host.mjs";

const session = new Session({ necro, prepare, emit: (event, body) => parentPort.postMessage({ event, body }) });

parentPort.on("message", async ({ id, method, params }) => {
  try {
    parentPort.postMessage({ id, result: await session.call(method, params) });
  } catch (e) {
    parentPort.postMessage({ id, error: String(e && e.message ? e.message : e) });
  }
});
```

Create `editors/vscode/dap/client.mjs`:

```js
// One interface to a debugging engine wherever it runs: call(method, params) -> Promise, and
// onEvent(fn) for "stopped", "status" and "output". The adapter only ever sees this.

/** An engine in this thread. */
export function local(session, listeners = []) {
  return {
    async call(method, params) {
      return session.call(method, params);
    },
    onEvent(fn) { listeners.push(fn); },
    close() {},
  };
}

/** A new engine in this thread (necro-dap, tests): its events go to the client's listeners. */
export async function newLocalSession() {
  const { Session } = await import("./session.mjs");
  const { necro, prepare } = await import("./node-host.mjs");
  const listeners = [];
  const session = new Session({ necro, prepare, emit: (event, body) => listeners.forEach((f) => f(event, body)) });
  return local(session, listeners);
}

/** An engine in a worker thread running worker.mjs. */
export function connectWorker(worker) {
  let next = 1;
  const pending = new Map();
  const listeners = [];
  worker.on("message", (m) => {
    if (m.event) return listeners.forEach((f) => f(m.event, m.body));
    const p = pending.get(m.id);
    if (!p) return;
    pending.delete(m.id);
    if ("error" in m) p.reject(new Error(m.error));
    else p.resolve(m.result);
  });
  const fail = (e) => {
    for (const p of pending.values()) p.reject(e);
    pending.clear();
    listeners.forEach((f) => f("output", { text: `necro-vm stopped: ${e.message}\n` }));
    listeners.forEach((f) => f("terminated", {}));
  };
  worker.on("error", fail);
  worker.on("exit", (code) => code && fail(new Error(`the worker exited with code ${code}`)));
  return {
    call(method, params) {
      const id = next++;
      return new Promise((resolve, reject) => {
        pending.set(id, { resolve, reject });
        worker.postMessage({ id, method, params });
      });
    },
    onEvent(fn) { listeners.push(fn); },
    close() { worker.terminate(); },
  };
}
```

Note: while the worker is busy in `continue` it still receives `pause`, because `Session._run` yields with `setImmediate` between chunks; the `pause` message is handled in that gap. Calls are answered out of order (`pause` answers before `continue`), which is why every message carries an id.

- [ ] **Step 4: Run the tests.** Run: `node tools/editors/test-debug.mjs` — Expected: all PASS.

- [ ] **Step 5: Commit.**

```bash
git add editors/vscode/dap/worker.mjs editors/vscode/dap/client.mjs tools/editors/test-debug.mjs
git commit -m "Run the debugger engine in a worker thread behind a client that also works in process"
```

---

### Task 4: The protocol adapter, in process and over stdio

**Files:**
- Create: `editors/vscode/dap/adapter.mjs`
- Create: `editors/vscode/dap/necro-dap.mjs`
- Modify: `tools/editors/test-debug.mjs` (adapter tests)

**Interfaces:**
- Consumes (Task 3): a client `{ call, onEvent, close }`; `newLocalSession()`.
- Produces: `class Adapter` in `dap/adapter.mjs`:
  - `new Adapter({ client, send, description? })` — `send(message)` receives every protocol message the adapter emits (responses and events); `description` (from `Debugger.describe`) lets `initialize` list the filters; without it they are sent in a `capabilities` event after launch.
  - `handle(message)` — takes one protocol request (an object), answers through `send`. Returns a Promise that settles when the response has been sent.
  - Custom event `necro/status` with the engine's status body, after every engine `"status"` event.
- `dap/necro-dap.mjs`: run as `node necro-dap.mjs` (optionally `--target psx`); speaks the protocol on stdin/stdout with `Content-Length` framing.

- [ ] **Step 1: Failing tests.** Append to `tools/editors/test-debug.mjs`, before `const failed = await runTests();`:

```js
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
```

- [ ] **Step 2: Run to see them fail.** Run: `node tools/editors/test-debug.mjs` — Expected: FAIL, cannot import `adapter.mjs`.

- [ ] **Step 3: Implement the adapter.** Create `editors/vscode/dap/adapter.mjs`:

```js
// The Debug Adapter Protocol in front of a debugging engine (see client.mjs). It imports neither
// VS Code nor the WASM: VS Code runs it in the extension (debug.js), other IDEs over stdio
// (necro-dap.mjs). Launch is held back until configurationDone, so the breakpoints set in between
// are in place before the program runs.

const THREAD = 1;

export class Adapter {
  constructor({ client, send, description = null }) {
    this.client = client;
    this.sendRaw = send;
    this.description = description;
    this.seq = 1;
    // resolves once launch has loaded the program (or failed): breakpoints wait for it, since
    // VS Code may send them before the launch request
    this.loaded = new Promise((r) => (this.markLoaded = r));
    this.configured = new Promise((r) => (this.configure = r)); // configurationDone
    this.stopOnEntry = true;
    client.onEvent((event, body) => this._engineEvent(event, body));
  }

  _send(m) { this.sendRaw({ seq: this.seq++, ...m }); }
  _event(event, body) { this._send({ type: "event", event, body }); }

  _engineEvent(event, body) {
    if (event === "stopped") this._event("stopped", { reason: body.reason, description: body.text, text: body.text, threadId: THREAD, allThreadsStopped: true });
    else if (event === "status") this._event("necro/status", body);
    else if (event === "output") this._event("output", { category: "console", output: body.text });
    else if (event === "terminated") this._event("terminated", {});
  }

  _filters(d) {
    return d.breakpoints.map((b) => ({ filter: b.id, label: b.label, default: !!b.default, ...(b.condition ? { supportsCondition: true, conditionDescription: b.condition } : {}) }));
  }

  async handle(req) {
    const respond = (body, error) => this._send({ type: "response", request_seq: req.seq, command: req.command, success: !error, ...(error ? { message: error } : {}), body });
    try {
      const fn = this["_" + req.command];
      if (!fn) return respond(undefined, `unsupported request ${req.command}`);
      respond(await fn.call(this, req.arguments || {}));
    } catch (e) {
      respond(undefined, String(e && e.message ? e.message : e));
    }
  }

  async _initialize() {
    setImmediate(() => this._event("initialized"));
    return {
      supportsConfigurationDoneRequest: true,
      supportsStepBack: true,
      supportsReadMemoryRequest: true,
      supportsEvaluateForHovers: true,
      supportsExceptionFilterOptions: true,
      exceptionBreakpointFilters: this.description ? this._filters(this.description) : [],
    };
  }

  async _launch(args) {
    this.stopOnEntry = args.stopOnEntry !== false;
    // load stopped at the entry; the run starts after configurationDone
    let description;
    try {
      ({ description } = await this.client.call("launch", { ...args, stopOnEntry: true, quietEntry: true }));
    } finally {
      this.markLoaded();
    }
    if (!this.description) {
      this.description = description;
      this._event("capabilities", { capabilities: { exceptionBreakpointFilters: this._filters(description) } });
    }
    await this.configured;
    if (this.stopOnEntry) this._event("stopped", { reason: "entry", threadId: THREAD, allThreadsStopped: true });
    else this.client.call("continue");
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
    const ids = [...filters, ...filterOptions.map((o) => o.filterId)];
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
        ...(f.file ? { source: { path: f.file, name: f.file.split(/[\\/]/).pop() } } : { presentationHint: "subtle" }),
        instructionPointerReference: (f.pc >>> 0).toString(16).toUpperCase().padStart(8, "0"),
      })),
      totalFrames: frames.length,
    };
  }

  async _scopes() {
    const scopes = await this.client.call("scopes");
    return { scopes: scopes.map((s) => ({ name: s.name, variablesReference: s.ref, expensive: false })) };
  }

  async _variables({ variablesReference }) {
    const vars = await this.client.call("variables", { ref: variablesReference });
    return { variables: vars.map((v) => ({ name: v.name, value: v.value, variablesReference: v.ref, ...(v.memoryReference ? { memoryReference: v.memoryReference } : {}) })) };
  }

  async _continue() { this.client.call("continue"); return { allThreadsContinued: true }; }
  async _pause() { await this.client.call("pause"); }
  async _next() { this.client.call("next"); }
  async _stepIn() { this.client.call("stepIn"); }
  async _stepOut() { this.client.call("stepOut"); }
  async _stepBack() { this.client.call("stepBack"); }
  async _reverseContinue() { this.client.call("reverseContinue"); }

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

  async _disconnect() { this.client.close(); }
  async _terminate() { this.client.close(); this._event("terminated", {}); }
}
```

`quietEntry` (Task 2) keeps the engine from reporting the entry stop: the adapter reports it after configurationDone.

- [ ] **Step 4: Implement stdio.** Create `editors/vscode/dap/necro-dap.mjs`:

```js
#!/usr/bin/env node
// necroassembler's debug adapter over stdio, for any editor that speaks the Debug Adapter
// Protocol (Neovim's nvim-dap, Zed, Emacs' dape...): `node necro-dap.mjs [--target psx]`.
// The VS Code extension runs the same adapter in process instead (debug.js).

import { Adapter } from "./adapter.mjs";
import { newLocalSession } from "./client.mjs";

const t = process.argv.indexOf("--target");
const target = t > 0 ? process.argv[t + 1] : null;
const client = await newLocalSession();
let description = null;
if (target) {
  const { necro } = await import("./node-host.mjs");
  description = JSON.parse(necro.Debugger.describe(target));
}
const send = (m) => {
  const body = JSON.stringify(m);
  process.stdout.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
};
const adapter = new Adapter({ client, send, description });

let buf = Buffer.alloc(0);
process.stdin.on("data", (d) => {
  buf = Buffer.concat([buf, d]);
  for (;;) {
    const h = buf.indexOf("\r\n\r\n");
    if (h < 0) return;
    const m = /Content-Length: (\d+)/i.exec(buf.subarray(0, h).toString());
    if (!m) { buf = buf.subarray(h + 4); continue; }
    const len = Number(m[1]);
    if (buf.length < h + 4 + len) return;
    const msg = JSON.parse(buf.subarray(h + 4, h + 4 + len).toString());
    buf = buf.subarray(h + 4 + len);
    adapter.handle(msg).then(() => msg.command === "disconnect" && process.exit(0));
  }
});
```

- [ ] **Step 5: Run the tests.** Run: `node tools/editors/test-debug.mjs` — Expected: all PASS.

- [ ] **Step 6: Commit.**

```bash
git add editors/vscode/dap/adapter.mjs editors/vscode/dap/necro-dap.mjs tools/editors/test-debug.mjs
git commit -m "Speak the Debug Adapter Protocol in front of the debugger engine, in process or over stdio for other editors"
```

---

### Task 5: VS Code glue, docs and the manual check

**Files:**
- Create: `editors/vscode/debug.js`
- Modify: `editors/vscode/extension.js` (call `debug.activate` from `activate`, pass the build helpers)
- Modify: `editors/vscode/package.json` (`debuggers` contribution)
- Modify: `tools/editors/build.mjs` (the `breakpoints` contribution and debug activation events)
- Modify: `editors/vscode/README.md`, `editors/vscode/CHANGELOG.md`, `README.md` (a Debugging paragraph each)
- Modify: `tools/web/run_tests.mjs` only if it is where CI runs the editor tests (check; otherwise document the command in the README)

**Interfaces:**
- Consumes (Tasks 2-4): `dap/client.mjs` `connectWorker`, `dap/adapter.mjs` `Adapter`, `node-host.mjs` is loaded inside the worker only; from `extension.js`: `build(document)` (returns `{ out, plan }` or null and reports Problems), `buildPlan(document)` (`{ cfg, folder, main, target, languageId }`), `documentToBuild()`, `isNecro(document)`.
- Produces: debug type `necro`; launch attributes `program`, `target`, `bios`, `stopOnEntry`; the status bar item.

- [ ] **Step 1: The manifest.** In `editors/vscode/package.json`, under `contributes`, add:

```json
    "debuggers": [
      {
        "type": "necro",
        "label": "necroassembler (necro-vm)",
        "configurationAttributes": {
          "launch": {
            "properties": {
              "program": { "type": "string", "description": "The source file to assemble and debug.", "default": "${file}" },
              "target": { "type": "string", "description": "The target (only psx so far). Empty: from the file name or the language, as for a build." },
              "bios": { "type": "string", "description": "\"openbios\" to boot through the bundled OpenBIOS, or the path of a BIOS ROM. Empty: no BIOS, the program starts at once." },
              "stopOnEntry": { "type": "boolean", "description": "Stop before the first instruction (with a BIOS: when the program is side-loaded).", "default": true }
            }
          }
        },
        "initialConfigurations": [
          { "type": "necro", "request": "launch", "name": "Debug with necro-vm", "program": "${file}", "stopOnEntry": true }
        ],
        "configurationSnippets": [
          { "label": "necroassembler: Debug with necro-vm", "body": { "type": "necro", "request": "launch", "name": "Debug with necro-vm", "program": "^\"\\${file}\"", "stopOnEntry": true } },
          { "label": "necroassembler: Debug with necro-vm through OpenBIOS", "body": { "type": "necro", "request": "launch", "name": "Debug with necro-vm (OpenBIOS)", "program": "^\"\\${file}\"", "bios": "openbios" } }
        ]
      }
    ]
```

In `tools/editors/build.mjs`, replace

```js
manifest.activationEvents = languages.map((l) => `onLanguage:${l.id}`);
```

with

```js
manifest.activationEvents = [...languages.map((l) => `onLanguage:${l.id}`), "onDebugResolve:necro", "onDebugDynamicConfigurations:necro"];
// gutter breakpoints in every necro language (launching says which targets the debugger knows)
manifest.contributes.breakpoints = languages.map((l) => ({ language: l.id }));
```

Run `node tools/editors/build.mjs` and check `git diff editors/vscode/package.json` shows only these additions.

- [ ] **Step 2: The glue.** Create `editors/vscode/debug.js`:

```js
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
```

- [ ] **Step 3: Wire it in.** In `editors/vscode/extension.js`, at the end of `activate(context)` (after the existing `sub(...)` registrations), add:

```js
  require("./debug").activate(context, { build, buildPlan, documentToBuild });
```

- [ ] **Step 4: Docs.** In `editors/vscode/README.md` add a "Debugging" section: F5 on a PlayStation source debugs it in the necro-vm (no emulator needed); gutter breakpoints; Step Over treats a call and its delay slot as one step; Step Back and Reverse Continue go backwards through the timeline; the Call Stack shows the pipeline (WB first); the Variables view shows the CPU, COP0, GTE, interrupts and DMA, timers, GPU and SPU; the Breakpoints view's checkboxes break on unmapped accesses, SPU IRQs, key on, voice end, a full GPU FIFO, or an interrupt by number; "bios": "openbios" boots through OpenBIOS; the status bar shows the cycle, frame, scanline and cycles since the last stop; other editors can run `node dap/necro-dap.mjs --target psx` as a debug adapter. In `editors/vscode/CHANGELOG.md` add an "Unreleased" entry: "Debug PlayStation programs in the necro-vm: breakpoints, stepping forwards and backwards, registers, memory and the cycle count." In the root `README.md`, add one sentence where the VS Code extension is described: it also debugs PlayStation programs in the necro-vm with VS Code's own debugger, stepping backwards included.

- [ ] **Step 5: Tests still pass.** Run: `node tools/editors/build.mjs && node tools/editors/test.mjs && node tools/editors/test-debug.mjs && node tools/web/run_tests.mjs` — Expected: all PASS.

- [ ] **Step 6: Manual check in VS Code** (write the results in the commit's working notes; fix what fails before committing). Install the extension from the folder (`code --extensionDevelopmentPath=X:\necroassembler\editors\vscode X:\necroassembler\examples\psx`), open `examples/psx/synth.s`, then:
  1. F5 with no `launch.json`: the session starts and stops on entry; the status bar shows `cycle 0 · frame 0 · line 0 · +0`.
  2. Set a gutter breakpoint inside the main loop; Continue stops there with the line highlighted; the Call Stack shows WB first, then MEM, ALU, RD, IF.
  3. Step Over a `jal`: it lands on the line after the delay slot. Step Into enters the callee; Step Out returns.
  4. Step Back once and Reverse Continue: both go backwards, the status bar's cycle goes down.
  5. Variables: CPU shows `zero`…`ra`, `hi`, `lo`; SPU expands to its voices.
  6. Right-click a register → View Binary Data opens the hex editor at its value.
  7. Continue with no breakpoints, then Pause: VS Code stays responsive while it runs and the status bar's cycle advances.
  8. Breakpoints view: tick "SPU key on"; Continue stops on a key on with its text.
  9. Add a `launch.json` entry with `"bios": "openbios"`: the session stops when the program is side-loaded.
  10. A source with an error: F5 shows the error in Problems and does not start.

- [ ] **Step 7: Commit.**

```bash
git add editors/vscode/debug.js editors/vscode/extension.js editors/vscode/package.json tools/editors/build.mjs editors/vscode/README.md editors/vscode/CHANGELOG.md README.md
git commit -m "Debug PlayStation programs from VS Code with the necro-vm: F5, gutter breakpoints, stepping both ways and the cycle count in the status bar"
```
