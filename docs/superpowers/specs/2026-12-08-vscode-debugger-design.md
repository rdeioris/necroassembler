# VS Code debugger for necro-vm — design

**Date:** 2026-12-08
**Status:** approved in conversation, phase 1 to be planned first

## Goal

Write code for the PlayStation in VS Code and debug it there with the necro-vm: gutter
breakpoints, stepping forwards and backwards, registers and memory in VS Code's own debug views
(phase 1), then the GPU, SPU, timeline and pad in a "Machine" panel (phase 2). The engine and the
protocol layer know nothing about VS Code, so another IDE can reuse them, and nothing about the
PlayStation beyond a machine description, so the Mega Drive can plug in later.

One spec covers both phases. Phase 1 is planned, built and shipped before phase 2 is planned.

## Architecture

```
VS Code extension host
 ├─ extension.js (VS Code glue)        launch configs, F5, status bar, Machine panel (phase 2)
 │    └─ DebugAdapterInlineImplementation
 ├─ dap/adapter.mjs  (no vscode import) Debug Adapter Protocol messages ⇄ session calls
 └─ worker_thread ─ dap/session.mjs     (no vscode import) the WASM Debugger, source mapping,
                                         stepping, breakpoints, machine description
```

The VM runs in a worker thread, in the extension host's process: a long run never freezes VS Code,
and the panel can receive binary data without encoding it.

### Units

1. **`editors/vscode/dap/session.mjs`: the engine.** Wraps the WASM `Debugger` (the same
   `necro_wasm` the extension already bundles in `lib/`; its build copies it from the web build, so
   rebuilding brings in `Debugger`). It maps source lines to addresses with the assembler's
   listing, implements stepping in source terms, resolves breakpoints and exposes the machine
   description. It is driven by plain messages (`{ id, method, params }` → `{ id, result | error }`,
   plus `{ event, body }` for stops), so it runs the same in a Node worker thread or a browser Web
   Worker. It imports neither `vscode` nor the protocol.
2. **`editors/vscode/dap/adapter.mjs`: protocol translation.** Turns Debug Adapter Protocol
   requests into session messages and session events into protocol events. It imports neither
   `vscode` nor the WASM; it gets a `send(message)` callback for protocol output and a session
   handle to talk to.
   - In VS Code it runs inside the extension through `vscode.DebugAdapterInlineImplementation`.
   - `editors/vscode/dap/necro-dap.mjs` (about 30 lines) wraps the same adapter over stdio with
     the protocol's `Content-Length` framing, so Neovim, Zed or Emacs can launch it as a
     standalone debug adapter with `node necro-dap.mjs`.
3. **`editors/vscode/extension.js`: VS Code glue.** Registers the `necro` debug type with a
   configuration provider (F5 with no `launch.json`), assembles before launch with the existing
   `assembleFor`, starts the worker, shows the status bar, and in phase 2 owns the Machine panel.
4. **Machine panel (phase 2).** A webview built from the playground's views.

### Machine description

The session asks the VM for a description and builds everything from it:

```js
{
  machine: "psx",
  frames: ["WB", "MEM", "EX", "ID", "IF"],          // entries of the Call Stack view
  scopes: [{ name: "CPU", path: "named" }, ...],    // Variables view scopes into state()
  breakpoints: [{ id: "unmapped", label: "Unmapped access", default: true }, ...],
  views: ["gpu", "spu", "timeline", "pad"],         // Machine panel tabs (phase 2)
}
```

A new WASM function, `Debugger.describe()`, returns it as JSON; for the PlayStation it is a fixed
description. The adapter and the panel contain no PlayStation names. The Mega Drive needs only
its own description and its target accepted by `Debugger.load`.

## Phase 1: the debug adapter

### Launching

- F5 on a necro source works with no `launch.json`: it assembles the file (or `necro.mainFile`)
  with the extension's existing build and starts a session.
- A `launch.json` entry of type `necro` may set `program` (the source to assemble), `bios`
  (`"openbios"` to boot through the bundled OpenBIOS, or a path to a BIOS ROM) and `stopOnEntry`
  (default `true`).
- If the assembly fails the launch stops, the errors are in Problems as for a build, and the
  Debug Console says so.

### Where execution is

- The highlighted line is the **instruction that just retired** (the WB stage). The VM's
  breakpoints fire on retire, so a breakpoint on line 12 stops with line 12 highlighted.
- The **Call Stack view shows the pipeline**: one entry per name in the description's `frames`
  (WB, MEM, EX, ID, IF on the PlayStation), each with its source line, from `state().stages`. A
  machine without a pipeline description shows a single entry.

### Stepping

| Request | Behaviour |
|---|---|
| Step Into | One instruction retires (`step_instr(1)`). |
| Step Over | Instructions retire until one from a different source line does; a `jal`/`jalr` and its delay slot count as one step, which runs until the instruction after the delay slot retires. |
| Step Out | Runs until an instruction at the `$ra` captured when Step Out was pressed retires. |
| Continue | Runs in chunks of about one frame (`run(n)`) until a breakpoint or Pause; the worker checks for Pause between chunks and the status bar updates after each. |
| Pause | Stops after the current chunk. |
| Step Back | One instruction back (`step_instr(-1)`). |
| Reverse Continue | Back to the last breakpoint hit before the current cycle (`run_back`, below); with none, to cycle 0. |

Stepping that runs (Step Over, Step Out) also stops on a breakpoint, like Continue.

**New VM function, `run_back`:** in `necro_vm::psx::session` (and the timeline it uses), with a
WASM export `Debugger.run_back()`. It replays forward from earlier snapshots, segment by segment
going backwards, records the last breakpoint hit before the current cycle, and seeks there. It
returns the same `{ cycle, stop }` JSON as `run`.

### Breakpoints

- **Gutter breakpoints** become `pc:` breakpoints at the line's first address. A line with no
  code moves to the next line that has some (reported back as the breakpoint's actual line); a
  line with no code after it is reported unverified.
- **Breakpoint view checkboxes** are the protocol's exception breakpoint filters, from the
  description's `breakpoints`. On the PlayStation: unmapped access (on by default); SPU IRQ, key
  on, voice end, GPU FIFO full (off by default); and IRQ by number, as a filter taking a
  condition (the number).
- Read and write ranges, data breakpoints, conditions and logpoints are out of phase 1.

### Variables, memory and hovers

- **Scopes** from the description: CPU registers by name plus hi and lo, COP0, the GTE's registers
  and flags, interrupts and DMA, timers, the GPU's state (`gpu`), and the SPU's 24 voices (`spu`)
  as nested variables. All read-only.
- **Memory:** the protocol's `readMemory` over the CPU's address space (`memory(addr, len,
  "cpu")`), so "View Binary Data" opens VS Code's hex editor. Read-only.
- **Hover** on a symbol while paused: its address and the word at it.

### Status bar

While a session is paused: `cycle 5,500,000 · frame 9 · line 165 · +1,204`, where the last part is
the cycles since the previous stop, for timing a piece of code by stepping over it. Its tooltip
says how far back the timeline can go.

### Pad

No input in phase 1; the pad holds nothing. Input comes with the panel.

## Errors

- A WASM panic kills the worker: the session ends, the panic text goes to the Debug Console,
  VS Code is unaffected.
- A VM error stop (`Stop::Error`, such as a halted CPU) is reported as a stop with reason
  `exception` and the VM's text. The session stays alive, so stepping back works from there.
- A breakpoint the VM rejects is reported unverified with the VM's message.
- Editing a source during a session leaves the highlighted lines stale; Restart reassembles.
  No hot patching.

## Testing (phase 1)

- **Rust:** unit tests for `run_back`: it lands on the last hit before now, and with no earlier
  hit at cycle 0.
- **`tools/editors/test-debug.mjs`**, plain Node, no VS Code: drives `adapter.mjs` with protocol
  messages against a small fixture program and `examples/psx/synth.s`. It launches, sets a
  breakpoint on a line, continues, and checks the stopped line, the pipeline frames and a register;
  then steps over a `jal`, steps out, steps back and reverse-continues. It also starts
  `necro-dap.mjs` over stdio and runs one launch-breakpoint-continue exchange through it.
- **Extension glue** (F5 without `launch.json`, the status bar, the checkboxes): a written manual
  check in VS Code, as for the extension's other UI.

## Phase 2: the Machine panel (outline; planned after phase 1 ships)

- **"necro: Machine"**, a webview tab opened from the debug toolbar or a command, with one tab per
  entry of the description's `views`. On the PlayStation:
  - **GPU:** VRAM or the display.
  - **SPU:** the voices, and playback of the last N frames of audio.
  - **Timeline:** the lanes; clicking seeks, and the cursor follows the debugger.
  - **Pad:** the on-screen pad, plus keyboard and gamepad input while the panel has focus.
- **Shared code:** `web/gpu-view.js`, `spu-view.js`, `pad.js` and the timeline drawing move to a
  folder both the playground and the panel use; the extension's build copies them, as it copies
  the WASM.
- **Data flow:** panel ⇄ extension ⇄ worker, binary data (VRAM, audio peaks) as transferable
  ArrayBuffers. Paused, the panel refreshes on every stop; running, a few times a second.
- **Input** goes through `set_buttons` at the current cycle and is recorded on the timeline, as in
  the playground.

## Out of scope

- Writing registers or memory from the debugger.
- Conditional breakpoints, logpoints, data breakpoints.
- Hot reload.
- The Mega Drive itself (it arrives once its VM provides a description and `Debugger.load`
  accepts its target).
