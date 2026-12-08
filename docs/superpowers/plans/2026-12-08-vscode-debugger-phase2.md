# VS Code debugger, phase 2 (the Machine panel) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A "necro: Machine" webview panel beside a necro debug session that shows the GPU (VRAM or display), the SPU (voices, sound RAM strip, playback), the timeline (lanes, audio, click to seek) and the pad (on-screen, keyboard and gamepad input), all from the same engine the debug adapter drives.

**Architecture:** The panel is a VS Code webview running the playground's own view modules (`web/gpu-view.js`, `spu-view.js`, `pad.js`, and a new `web/timeline-view.js` extracted from `web/debugger.js`), copied into the extension by its build. It talks only to `editors/vscode/debug.js`, which relays its requests to the session's engine client (the worker) and pushes a refresh after every stop and a few times a second while running. The engine gains machine-neutral requests (`snapshot`, `seek`, `setButtons`, `audio`); everything machine-specific (which tabs, which memories) comes from the description.

**Tech Stack:** Node ES modules, the VS Code webview API, the existing WASM `Debugger`, the playground's canvas views.

**Spec:** `docs/superpowers/specs/2026-12-08-vscode-debugger-design.md` (section "Phase 2: the Machine panel"; phase 1 is built on this branch)

## Global Constraints

- `dap/*.mjs` never import `vscode`; `dap/adapter.mjs` never imports the WASM; the engine and the panel's script contain no PlayStation names beyond what the description supplies (tab names come from `description.views`; a view module is chosen by that name).
- `web/` stays the source of the view modules: the playground and the panel run the same files; the extension's build copies them into `editors/vscode/lib/views/` (gitignored, like the rest of `lib/`).
- No npm dependencies; no bundler.
- The playground must keep working unchanged for its users (`node tools/web/run_tests.mjs` green, and its debugger draws the same timeline).
- Input from the panel is recorded on the timeline through `set_buttons` at the current cycle, as in the playground.
- While running, the panel refreshes at most 4 times a second; paused, after every stop.
- Commit messages are high-level and human-readable with **no Co-Authored-By or other trailer**. Never commit `media/` or `.superpowers/` or `editors/vscode/lib/`.
- On Windows `node tools/editors/build.mjs` rewrites generated grammar and language-configuration files: revert that churn and commit only intended changes; `node tools/editors/build.mjs --check` must report up to date.
- Tests: `node tools/editors/test-debug.mjs`, `node tools/editors/test.mjs`, `node tools/web/run_tests.mjs`, `cargo test -p necro-vm` when Rust changes.

## Rulings made while planning

- The SPU tab's own breakpoint checkboxes (SPU IRQ, key on, loop end) are hidden in the panel: in VS Code those are the Breakpoints view's exception filters already.
- Layout: the tabs from `description.views` except `timeline` and `pad` sit on top (GPU, SPU); the pad sits under them; the timeline is a strip along the bottom, always visible.
- Seeking from the panel's timeline is a stop: the engine reports `stopped` with reason `goto`, so VS Code's Call Stack, Variables and editor highlight follow.

## File structure

| File | Responsibility |
|---|---|
| `crates/necro-vm/src/psx/session.rs` | `DESCRIPTION` gains `views` and `memories` |
| `editors/vscode/dap/session.mjs` | engine requests `snapshot`, `seek`, `setButtons`, `audio`, `lanes` |
| `web/timeline-view.js` | the timeline drawing and hit-testing, pure, shared |
| `web/debugger.js` | uses `timeline-view.js` instead of its inline drawing |
| `tools/editors/build.mjs` | copies the four view modules into `lib/views/` |
| `editors/vscode/panel/machine.html` | the panel's markup (ids the view modules expect) and CSS |
| `editors/vscode/panel/machine.js` | the webview script: mounts the views, draws snapshots, sends seek/buttons/audio requests |
| `editors/vscode/panel/protocol.mjs` | pure helpers shared by the script and its tests (message shapes, throttle, view range) |
| `editors/vscode/debug.js` | the `necro.showMachine` command, the panel's lifetime, relaying messages to the session's client |
| `editors/vscode/package.json` | the command and its debug toolbar button |
| `tools/editors/test-debug.mjs`, `tools/editors/test-panel.mjs`, `tools/web/tests/timeline.test.mjs` | tests |

---

### Task 1: The engine serves the panel

**Files:**
- Modify: `crates/necro-vm/src/psx/session.rs` (`DESCRIPTION`)
- Modify: `editors/vscode/dap/session.mjs`
- Test: `tools/editors/test-debug.mjs`, `tools/web/tests/debugger.test.mjs` (the description's new keys)

**Interfaces:**
- Produces in `DESCRIPTION`: `"views":["gpu","spu","pad","timeline"]` and `"memories":{"gpu":["vram",1048576],"spu":["spu",524288]}` (view name → `[memory space for Debugger.memory, byte length]`).
- Produces on `Session` (all reachable through `call(method, params)`):
  - `lanes()` → `string[]` (from `necro.Debugger.lanes()`).
  - `snapshot({ views = [], timeline = null })` → `{ state, memories: { [view]: Uint8Array }, timeline: null | { from, to, events, peaks } }` where `state` is `JSON.parse(d.state())`, `memories` holds `d.memory(0, len, space)` for each requested view that has an entry in `description.memories`, and `timeline` (when `{ from, to, width, lanes }` is given) holds `events` = `JSON.parse(d.events(from, Math.min(to, state.frontier), lanes, width))` and `peaks` = `d.audio_peaks(from, to, width)` (an `Int16Array`).
  - `seek({ cycle })` → seeks the VM (`d.seek(cycle)`) and reports a stop: emits `"stopped"` `{ reason: "goto" }` (through `_stopped`), so status and refs refresh.
  - `setButtons({ buttons })` → `d.set_buttons(buttons >>> 0)`; returns nothing; no stop.
  - `audio({ from, to })` → `d.audio(from, to)` (an `Int16Array`, interleaved L,R at 44.1 kHz).
- Rule: `setButtons` while a run is in flight is allowed (the worker handles it between chunks); `seek` while running first pauses (sets `paused`, waits for the run loop to stop, then seeks).

- [ ] **Step 1: Description keys.** Add to `DESCRIPTION` in `crates/necro-vm/src/psx/session.rs`, inside the JSON object (keep it one line): `"views":["gpu","spu","pad","timeline"],"memories":{"gpu":["vram",1048576],"spu":["spu",524288]}`. Extend its doc comment: "`views`: the panels a front end may show; `memories`: for a view, the `memory()` space and size it draws from". Add to the description assertions in `tools/web/tests/debugger.test.mjs`'s describe test: `assertEqual(desc.views, ["gpu", "spu", "pad", "timeline"]); assertEqual(desc.memories.gpu, ["vram", 1048576]);`.

- [ ] **Step 2: Failing engine tests.** Append to `tools/editors/test-debug.mjs` before `const failed = await runTests();`:

```js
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
  const hit = s.status().cycle;
  await s.seek({ cycle: 10 });
  assertEqual(stops().at(-1).reason, "goto");
  assertEqual(s.status().cycle, 10);
  s.setButtons({ buttons: 0x4000 });
  s.stepIn();
  assertEqual(s.snapshot({}).state.pad, "16384", "the pad holds what was set");
  await s.seek({ cycle: hit });
  const a = s.audio({ from: 0, to: hit });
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
});
```

(`state.pad` is a decimal string in `state()`; check `crates/necro-vm/src/psx/state.rs` and adjust the expected text if it differs.)

- [ ] **Step 3: Run them to see them fail.** `bash tools/build-web.sh && node tools/editors/build.mjs && node tools/editors/test-debug.mjs` — the new tests fail (no `lanes`/`snapshot`).

- [ ] **Step 4: Implement** in `editors/vscode/dap/session.mjs` (methods of `Session`; keep the file's style):

```js
  lanes() {
    return this.necro.Debugger.lanes();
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

  /** Goes to a cycle (from a timeline click): a stop the debugger's views follow. */
  async seek({ cycle }) {
    if (this.running) {
      this.paused = true;
      await this.running;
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
```

and make `_run` record the promise of the loop in flight so `seek` can wait for it: at the top of `_run`, wrap the loop so `this.running` is the promise while it runs and `null` after (e.g. rename the current body to `_runLoop()` and have `_run() { this.running = this._runLoop().finally(() => (this.running = null)); return this.running; }`). The stop that ends a paused run must not also be reported when a seek caused the pause: when `seek` set `paused`, mark `this.seeking = true` before awaiting, and have `_reportStop` skip a `pause` stop while `this.seeking` is set (clear it after the seek's `_stopped`).

- [ ] **Step 5: Run the tests** (`cargo test -p necro-vm` for the description, `bash tools/build-web.sh`, `node tools/editors/build.mjs`, `node tools/editors/test-debug.mjs`, `node tools/web/run_tests.mjs`) — all pass.

- [ ] **Step 6: Commit** — `git commit -m "Let the debugger engine serve a machine panel: snapshots of the views' memories and the timeline, seeking from it, the pad and the audio"` (only `session.rs`, `session.mjs`, the two test files).

---

### Task 2: The timeline drawing as a shared module

**Files:**
- Create: `web/timeline-view.js`
- Modify: `web/debugger.js` (`drawTimeline` and `cycleAt` use the module)
- Test: `tools/web/tests/timeline.test.mjs`

**Interfaces:**
- Produces `web/timeline-view.js` exports:
  - `LANE_H`, `LABEL_W`, `RULER_H`, `laneH(lane)` (moved from `debugger.js`, same values).
  - `colourOf(kind)` (moved from `debugger.js`; `debugger.js` re-exports it so existing imports and tests keep working).
  - `drawTimeline(g, W, H, { view: [a, b], lanes, state: { cycle, frontier }, events, peaks })` → `hits` array (`{ x0, x1, y, text }`), drawing exactly what `debugger.js`'s inline `drawTimeline` drew after its canvas setup (the `g` passed in is already scaled for the device pixel ratio). `events` is the parsed `Debugger.events` result, `peaks` the `audio_peaks` array or null.
  - `cycleAt(px, view, width)` → the cycle under pixel `px` of a canvas `width` CSS pixels wide.
  - It imports `drawPeaks` from `./spu-view.js` and `EVENTS_MAX` is passed in or re-declared (keep one definition: move `EVENTS_MAX` to `timeline-view.js` and re-export it from `debugger.js`).
- `web/debugger.js`'s `drawTimeline(s)` becomes: size the canvas for the pixel ratio, fetch `events` and `peaks` from `dbg` as now, then `hits = drawTimeline(g, W, H, { view, lanes, state: s, events, peaks })`.

- [ ] **Step 1: Failing test.** Create `tools/web/tests/timeline.test.mjs` with a recording fake 2D context (an object whose `fillRect`, `fillText`, `save`, `restore`, `beginPath`, `rect`, `clip`, `setTransform` push their calls and whose `fillStyle`/`font`/`textBaseline` are plain properties) and tests:
  - `drawTimeline` returns a hit for each run and point inside the view, with the lane's y (`RULER_H` + the heights of the lanes before it) and the run's text prefixed by its lane;
  - the cursor is drawn at `x(state.cycle)`, and the area past `state.frontier` is shaded when the frontier is inside the view;
  - `events.too_wide` draws the "zoom in" message;
  - `cycleAt(LABEL_W, [100, 200], 600)` is 100 and `cycleAt(600, [100, 200], 600)` is 200.
  Import from `../../../web/timeline-view.js` the way the other files in `tools/web/tests/` import web modules (check one of them).
- [ ] **Step 2:** Run `node tools/web/run_tests.mjs` — the new tests fail (no module).
- [ ] **Step 3: Move the code.** Create `web/timeline-view.js` with a header comment ("The debugger's timeline: lanes of events, the audio's peaks, the cursor and the frontier, drawn on a 2D context; shared by the playground and the VS Code extension's Machine panel"), the constants, `laneH`, `colourOf`, `EVENTS_MAX`, `drawTimeline`, `cycleAt` — the body of `drawTimeline` is `debugger.js`'s current one from `g.fillStyle = "#10140f"` to the cursor, with `dbg.audio_peaks(...)` replaced by the `peaks` argument and `dbg.events(...)` by `events`. Update `web/debugger.js` to import them, delete the moved code, re-export `colourOf` and `EVENTS_MAX`.
- [ ] **Step 4:** `node tools/web/run_tests.mjs` — all pass (including the existing debugger tests that import `colourOf` from `debugger.js`). Then check the playground by hand: `bash tools/build-web.sh`, serve `web/` (e.g. `python -m http.server 8765 -d web`), open it, load `psx/synth.s`, Debug, Run a second, Stop: the timeline draws lanes, events, the audio lane and the cursor as before; clicking it seeks.
- [ ] **Step 5: Commit** — `git commit -m "Move the debugger's timeline drawing into a module the VS Code panel can share"` (`web/timeline-view.js`, `web/debugger.js`, the new test).

---

### Task 3: The panel page and its script

**Files:**
- Modify: `tools/editors/build.mjs` (copy `web/gpu-view.js`, `web/spu-view.js`, `web/pad.js`, `web/timeline-view.js` into `editors/vscode/lib/views/`)
- Create: `editors/vscode/panel/protocol.mjs`
- Create: `editors/vscode/panel/machine.html`
- Create: `editors/vscode/panel/machine.js`
- Test: `tools/editors/test-panel.mjs`

**Interfaces:**
- Messages, extension → panel:
  - `{ type: "init", description, lanes }` once per session;
  - `{ type: "snapshot", snapshot, running }` (the engine's `snapshot` result; typed arrays arrive as typed arrays);
  - `{ type: "audio", samples }` (reply to a play request);
  - `{ type: "ended" }` when the session ends (the panel greys out and keeps the last picture).
- Messages, panel → extension:
  - `{ type: "want", views, timeline: { from, to, width, lanes } }` — what to fetch on every refresh (sent on load and whenever the timeline's range or width or the active tab changes);
  - `{ type: "seek", cycle }`;
  - `{ type: "buttons", buttons }`;
  - `{ type: "play", from, to }`.
- `panel/protocol.mjs` exports (pure, tested under Node):
  - `wantFor({ description, lanes, tab, view, width })` → the `want` message: `views` = `[tab]` plus `"timeline"` stays out of `views` (it isn't a memory), `timeline` = `{ from: view[0], to: view[1], width, lanes }`.
  - `zoomView(view, atCycle, factor, max)` (same behaviour as `debugger.js`'s `zoom`; import it from there if it's exported, else copy it with a test).
  - `followCursor(view, cycle)` → a view of the same width that contains `cycle` (unchanged when it already does; otherwise centred on it, never below 0).
  - `memoryProxy(snapshot)` → an object with `memory(addr, len, space)` returning the matching slice of the snapshot's memories, so `mountGpuView(...).draw(state, dbg)` and `mountSpuView(...).draw(state, dbg)` work unchanged (map space `"vram"` → `memories.gpu`, `"spu"` → `memories.spu` using `description.memories`).

- [ ] **Step 1: Build copies the views.** In `tools/editors/build.mjs`, in the branch that writes `lib/`, add: create `lib/views/` and copy the four files from `web/`. Run it; revert generated churn; `--check` up to date.
- [ ] **Step 2: Failing tests.** Create `tools/editors/test-panel.mjs` (same harness as `test-debug.mjs`: `import { test, assert, assertEqual, runTests } from "../web/harness.mjs"`) testing `wantFor`, `zoomView`, `followCursor` and `memoryProxy` (a fake snapshot with small Uint8Arrays; `memory(2, 3, "vram")` returns bytes 2..4 of `memories.gpu`). Run it: fails (no module).
- [ ] **Step 3: `protocol.mjs`.** Implement the four functions with a header comment. Run the tests: pass.
- [ ] **Step 4: `machine.html`.** A full HTML page with a strict Content-Security-Policy (`default-src 'none'; img-src ${cspSource} data:; style-src ${cspSource} 'unsafe-inline'; script-src 'nonce-${nonce}'; media-src ${cspSource} blob:`), where `${cspSource}`, `${nonce}`, `${machineJs}` are placeholders `debug.js` fills in. Body:
  - a tab bar (`#tabs`), filled by the script from `description.views` minus `pad` and `timeline`;
  - the GPU section with exactly the playground's ids and structure from `web/index.html` lines 233-235 (`dbggpumode`, `dbggpubig`, `dbggpu`, `dbggpucanvas`, `dbggpulegend`, `dbggpuinfo`, `dbgfifo`);
  - the SPU section with the ids from `web/index.html` lines 240-249 (`dbgspu`, `dbgspuhead`, `dbgspuplay`, `dbgspuplaycur`, `dbgspustrip`, `dbgspulegend`, `dbgspuvoices`), and the three breakpoint checkboxes present but inside a `hidden` element (the view module expects them; the ruling hides them);
  - the pad: `<h3>Pad 1 <span id="dbgpadhint">…</span></h3><div id="dbgpad"></div>`;
  - the timeline strip: `<canvas id="timeline"></canvas>` with a hover tip `<div id="tip">`;
  - a status line `#status`;
  - `<script nonce="${nonce}" type="module" src="${machineJs}"></script>`.
  Style it with VS Code's theme variables (`var(--vscode-editor-background)`, `--vscode-foreground`, `--vscode-panel-border`, `--vscode-focusBorder`), monospace from `--vscode-editor-font-family`; copy the playground's GPU/SPU/pad rules that matter from `web/index.html` (canvas `image-rendering: pixelated`, the pad buttons' `.on` state, the voice table). The timeline strip is fixed at the bottom, 160 px tall.
- [ ] **Step 5: `machine.js`** (webview script, an ES module; imports `./views/gpu-view.js` etc. and `./protocol.mjs` through URIs `debug.js` makes valid — the page's `<base href>` is set by `debug.js` to the extension's `lib/` folder's webview URI, and `protocol.mjs` is copied there too by the build: add it to the build's copy list in Step 1's change). It:
  - gets `const vscode = acquireVsCodeApi()`, `const $ = (id) => document.getElementById(id)`;
  - on `init`: builds tabs, mounts `mountGpuView($, signal)` and `mountSpuView($, signal, { onBreakpoints() {}, onPlay: (which) => play(which), onMemory() {} })`, fills `#dbgpad` with `padHtml()`, sizes the timeline canvas, sends `want`;
  - on `snapshot`: keeps it, draws the active tab with `memoryProxy`, draws the pad with `drawPad($("dbgpad"), Number(state.pad))`, draws the timeline with `drawTimeline` (from `timeline-view.js`) on its canvas (scaled for `devicePixelRatio`) using `snapshot.timeline.events`/`.peaks`, keeps the hits for hovering; when paused, `followCursor` the view and re-send `want` if it moved;
  - timeline: wheel zooms around the pointer (`zoomView`), drag pans, click sends `seek` at `cycleAt(...)`; hovering shows the hit's text in `#tip`;
  - pad: while the snapshot says `running`, keys (via `padInput()` and its `KEYS`) and gamepads (polled each animation frame) send `buttons` when what is held changes; paused, a click on an on-screen button sends `buttons` with that button toggled from the snapshot's `state.pad`;
  - play: `onPlay("view")` sends `play` with the timeline's view, `onPlay("cursor")` from the cursor to `state.frontier`; on `audio` it calls `playSamples(samples)` from `spu-view.js`;
  - on `ended`: adds a class that dims the page and stops sending.
- [ ] **Step 6:** `node tools/editors/test-panel.mjs` and `node --check editors/vscode/panel/machine.js` pass; `node tools/editors/build.mjs --check` up to date.
- [ ] **Step 7: Commit** — `git commit -m "Add the Machine panel's page: the playground's GPU, SPU, pad and timeline views in a VS Code webview"`.

---

### Task 4: The panel in VS Code

**Files:**
- Modify: `editors/vscode/debug.js`
- Modify: `editors/vscode/package.json` (command, debug toolbar button)
- Modify: `tools/editors/build.mjs` only if the manifest's `contributes.commands` is generated there (check)

**Interfaces:**
- Consumes: the client of each necro session (`debug.js` creates it in `createDebugAdapterDescriptor`; keep a `Map` from `session.id` to `{ client, description, lanes }`), the engine requests of Task 1, the messages of Task 3.
- Produces: command `necro.showMachine` ("necroassembler: Show the Machine"), a button in the debug toolbar for necro sessions (`menus.debug/toolbar`, `"when": "debugType == necro"`, icon `$(circuit-board)`), and the panel opening by itself when a necro session starts if the setting `necro.debug.showMachine` (boolean, default `true`) is on.

- [ ] **Step 1: Manifest.** Add the command, the `debug/toolbar` menu entry, the `commandPalette` `when` (`inDebugMode && debugType == necro`) and the setting `necro.debug.showMachine` with a `markdownDescription`. Run the build, revert churn, `--check`.
- [ ] **Step 2: Relay.** In `debug.js`:
  - keep the session map up to date (add in `createDebugAdapterDescriptor`, with the description from Task 5 of phase 1 and `lanes` fetched via `client.call("lanes")` lazily; remove on `onDidTerminateDebugSession`);
  - `showMachine(session = vscode.debug.activeDebugSession)`: one panel per session (`vscode.window.createWebviewPanel("necroMachine", "Machine", vscode.ViewColumn.Beside, { enableScripts: true, retainContextWhenHidden: true, localResourceRoots: [lib, panel folder] })`), its HTML from `panel/machine.html` with the placeholders filled (a fresh nonce, `webview.cspSource`, the script URI, `<base href>` = the `lib/views/` folder's webview URI) — `machine.js` is copied into `lib/views/` by the build too, or served from `panel/`; pick one and keep `localResourceRoots` to exactly what is served;
  - on the panel's `want`: store it; then refresh;
  - `refresh(session)`: `client.call("snapshot", want)` and post `{ type: "snapshot", snapshot, running }`; called on every `stopped` (listen to the client's events: `client.onEvent` in `createDebugAdapterDescriptor` can notify the panel module) and, while running, on `status` events throttled to 250 ms (at most 4 a second; drop a refresh if one is in flight);
  - on `seek` → `client.call("seek", { cycle })`; on `buttons` → `client.call("setButtons", { buttons })`, then refresh when paused; on `play` → `client.call("audio", { from, to })` and post `{ type: "audio", samples }`;
  - when the session ends: post `{ type: "ended" }`; when the panel is closed: forget it (the session goes on).
  Errors from the client (a closed session) are swallowed after the session ended, otherwise shown with `vscode.window.showErrorMessage`.
- [ ] **Step 3: Check.** `node --check editors/vscode/debug.js`; `node tools/editors/test.mjs`, `node tools/editors/test-debug.mjs`, `node tools/editors/test-panel.mjs`, `node tools/web/run_tests.mjs` pass. Add `node tools/editors/test-panel.mjs` to `.github/workflows/test.yml` and `vscode.yml` next to `test-debug.mjs`.
- [ ] **Step 4: Docs.** `editors/vscode/README.md`'s Debugging section: the Machine panel (opens beside the editor when a session starts, or from the debug toolbar's button; GPU VRAM or display, SPU voices, sound RAM and playback, the timeline — wheel zooms, drag pans, click goes to that cycle, which the Call Stack and Variables follow — and the pad: keys and gamepads while running, clicks while paused, recorded on the timeline); the setting. `CHANGELOG.md`: add the panel to the Unreleased entry.
- [ ] **Step 5: Commit** — `git commit -m "Show the Machine panel beside a necro debug session, refreshed on every stop and while running, with seeking, the pad and playback"`.
- [ ] **Step 6: Manual check list** (for the user, in the report): F5 on `examples/psx/synth.s` opens the panel; Continue: the GPU display and the timeline move a few times a second; Pause: everything matches the stop; the SPU tab shows voices and plays the view; clicking the timeline moves the cursor and VS Code's highlighted line and Variables follow; while running, Z on the keyboard (Cross) plays a note in synth.s; paused, clicking Cross on the pad records it at the cursor; closing the panel keeps the session; ending the session dims the panel.
