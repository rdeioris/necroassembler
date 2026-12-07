# PlayStation cycle debugger — design

Date: 2026-12-07. Status: approved in brainstorming, awaiting spec review.

## Goal

A debugger for the PlayStation programs necroassembler builds that shows what the machine does on
every CPU cycle: which instruction is in each pipeline stage, why the pipeline stalls, who owns the
bus, when DMA, timers and interrupts act, and which commands reach the GPU, SPU and MDEC. It can
step forwards and backwards by a cycle or an instruction and jump to any cycle.

Speed is not a goal; seeing everything is. The PlayStation comes first because it has the most
interacting parts (pipeline, cache, DMA, interrupts), and its structure is meant to be reused for the
other CPUs and platforms later.

It runs in the web playground.

## Scope of the first milestone

In:

- The R3000A CPU with its 5-stage pipeline, instruction cache, scratchpad, write buffer, multiply and
  divide unit, and COP0 (exceptions, cache isolation).
- The system around it: bus, memory control, interrupt controller, the 3 timers, the 7 DMA
  channels, and video timing (vblank, hblank) for NTSC.
- Stubs for the GPU, SPU and MDEC. They don't draw, play sound or decode, but they record and decode
  every command they are given (see "System").
- The CD drive and controller ports, which answer "nothing present".
- Loading a PS-X EXE straight into RAM, with no BIOS.
- Snapshots, replay and stepping backwards.
- WASM bindings and the Debug view in the playground.

Out, for later milestones: GTE instructions (reported as "not emulated yet" and stopping the run), GPU
rendering, SPU audio, MDEC decoding, CD and controller emulation, PAL timing, and the other
platforms.

## Legal ground rules

- Behaviour is implemented from public documentation, mainly psx-spx, and checked against MAME as a
  black box.
- No BIOS images, keys or third-party test ROMs are used or shipped. The debugger boots a PS-X EXE
  directly, and the test programs are written for this project.

## Structure

A new crate, `crates/necro-vm`, added to the workspace:

```
crates/necro-vm/src/
  lib.rs            re-exports; the Machine trait the bindings use
  component.rs      Component trait: tick, save, restore
  trace.rs          Trace events, lanes, run-length merging
  timeline.rs       snapshots, input log, replay, seek
  psx/
    mod.rs          Psx machine: owns and ticks every component, loads a PS-X EXE
    cpu/
      mod.rs        R3000A: pipeline stages, hazards, stall causes
      decode.rs     instruction decoding, shared with the trace text
      execute.rs    ALU, loads and stores, branches, multiply and divide
      cop0.rs       exceptions, status and cause registers, cache isolation
      icache.rs     4 KB direct-mapped instruction cache, 16-byte lines
    bus.rs          address decoding, wait states, open bus, owner per cycle
    memctrl.rs      memory-control registers (delays, sizes)
    irq.rs          I_STAT / I_MASK
    timers.rs       3 timers and their clock sources
    dma.rs          7 channels, block / request / linked-list modes, DICR
    video.rs        NTSC dot clock, hblank, vblank
    gpu.rs          stub: GP0/GP1 decoding, VRAM uploads, GPUSTAT
    spu.rs          stub: registers, key on/off, sound RAM transfers
    mdec.rs         stub: command recording
    cdrom.rs        stub: "no disc"
    pad.rs          stub: "no controller"
```

`necro-vm` doesn't depend on the assembler. The playground passes in the assembler's listing (file,
line, address and length of each statement), and that is the debug information.

### Framework

- `Component` has `tick(&mut self, bus: &mut BusCycle, trace: &mut Trace)`, `save(&self, &mut
  Writer)` and `restore(&mut self, &mut Reader)`. Save and restore must be exact: after a restore, the
  next ticks are byte-for-byte what they would have been.
- Every component ticks once per CPU cycle (33.8688 MHz). Components whose clocks are slower
  (timers with the dot clock or hblank as source, video) keep fractional counters, so a clock never
  drifts.
- `Trace` collects typed events: `Run { lane, from, to, kind, detail }` for spans (a pipeline stage
  busy, a stall and its cause, a DMA burst, a bus owner) and `Point { lane, cycle, kind, text }` for
  single events (an interrupt raised, a GP0 command, a register write). When tracing is off, it
  costs one branch per event.
- Lanes: IF, RD, ALU, MEM, WB, stall, bus, one per DMA channel, IRQ, one per timer, GPU, SPU, MDEC.

## CPU

- **Pipeline.** The 5 stages, IF, RD, ALU, MEM and WB, are modelled as stages, each holding an
  instruction (or a bubble). For every cycle where the pipeline doesn't advance, the stall records
  its cause:
  - an instruction cache miss: fetching a 16-byte line from RAM or BIOS space, with the bus's wait
    states
  - a load result used too early; scratchpad loads take one cycle
  - the 4-entry write buffer is full
  - `mfhi` or `mflo` while the multiply or divide unit is busy. Multiply time depends on the
    operand's size (as psx-spx gives it); divide takes 36 cycles.
  - the bus is owned by DMA
- **Delay slots.** The branch delay slot and the load delay slot behave as on the hardware, including
  a load whose result is overwritten in its own delay slot.
- **COP0.** It handles interrupts, syscall, break, overflow, address errors, bus errors and reserved
  instructions, with EPC, BadVaddr, Cause and Status set as the hardware does, and the branch-delay
  bit. `rfe` pops the mode stack. Cache isolation (Status bit 16) redirects stores to the cache, as
  BIOS-style cache flushes do.
- **GTE.** COP2 instructions and `lwc2`/`swc2` stop the run with "GTE not emulated yet".
- **Accuracy.** Results (registers, memory, exceptions) must be exact. Timing follows psx-spx. Where
  psx-spx and MAME disagree, or the value isn't documented, the code marks it as an estimate, and the
  stall text in the debugger says so.

## System

- **Bus.** One owner per cycle: the CPU or a DMA channel. Address decoding covers KUSEG, KSEG0 and
  KSEG1 mirrors, RAM and its mirrors, the scratchpad, BIOS space (empty, reads as zero), and the I/O
  ports. The wait states come from the memory-control registers. Reads of unmapped addresses return
  open-bus values; writes to them are flagged in the trace and can stop the run.
- **Interrupts.** `I_STAT` and `I_MASK` (write 0 to acknowledge), and the line into COP0's Cause
  register.
- **Timers.** The 3 timers with every clock source and mode bit: the system clock, the dot clock,
  hblank, and the system clock divided by 8. They also cover the sync modes, reset at target, IRQ at
  target or at 0xFFFF, one-shot and repeat, and pulse and toggle.
- **Video timing.** NTSC dot clock, hblank and vblank. Vblank raises its interrupt.
- **DMA.** The 7 channels (MDEC in and out, GPU, CD, SPU, PIO, OT clear):
  - **Modes:** block, request (slices) and linked-list.
  - **Control:** priorities, `DPCR`, and `DICR` with its per-channel flags and master interrupt.
  - **Bus sharing:** the CPU and DMA alternate on the bus as psx-spx describes, and DMA owning the
    bus stalls the CPU's memory accesses.
- **GPU stub.**
  - Every GP0 and GP1 command is decoded into readable text, e.g. "Gouraud triangle (10,20) (300,40)
    (160,220)", together with its parameter words.
  - VRAM uploads (CPU to VRAM) are kept in a 1 MB VRAM buffer, so the memory view can show them.
  - `GPUSTAT` always reports ready to receive commands and DMA.
  - `GPUREAD` returns VRAM data for VRAM-to-CPU reads.
- **SPU stub.** It stores every register and records key on and key off per voice. Sound RAM
  transfers (manual writes and DMA) work, into a 512 KB buffer.
- **MDEC stub.** It records the commands and their data sizes, accepts DMA in and produces zeroed DMA
  out of the right size.
- **CD and controller ports.** They answer "no disc" and "no controller".
- **Loading.** A PS-X EXE header gives the initial PC, GP, SP and load address. The machine copies
  the text section to RAM and starts there. There is no BIOS: `syscall`, `break` and calls into BIOS
  space stop the run with a clear message.

## Snapshots and replay

- **Determinism.** The machine only changes through the cycles it runs and the input log. Nothing
  depends on the wall clock or on randomness, so replaying from any snapshot gives byte-identical
  states.
- **Snapshots.** Every component saves its exact state.
  - Memory (2 MB RAM, 1 MB VRAM, 512 KB sound RAM, the scratchpad, the cache) is kept in 4 KB pages
    with a dirty bit. A snapshot stores only the pages changed since the previous one.
  - Every 16th snapshot is a full keyframe.
  - A snapshot is taken every 100,000 cycles, about 3 ms of PlayStation time.
- **Memory budget.** The default is 256 MB. When it fills up, older history is thinned rather than
  dropped: first every second snapshot is removed, then every fourth. Deltas are merged when a
  snapshot between them is removed, so the start of the run always stays reachable, just more slowly.
- **Seeking to cycle N.** Restore the nearest snapshot at or before N, then run forward to N with
  tracing off. Stepping one instruction back means seeking to the cycle where the previous
  instruction entered its stage.
- **Trace events.** Recording during a run fills a ring buffer of recent events. Older ranges are
  replayed from a snapshot with tracing on, and the events are cached for the visible window. A
  search replays one snapshot range at a time until it finds a match.
- **Input log.** Changes are stored with the cycle they happened on. It is empty in this milestone,
  since the controller stub answers "nothing present", but the structure exists from the start.
- **Self-check.** `state_hash()` hashes the whole machine. In debug builds, the timeline can verify
  every seek against a forward run.

## WASM API

The bindings are in `crates/necro-wasm`. A `Debugger` object is exported:

| Call | Does |
|---|---|
| `Debugger.load(target, exe, listing)` | creates a session; only `psx` is accepted for now |
| `run(max_cycles)` | runs; returns `{ cycle, reason }`, where `reason` is a breakpoint, the limit, or an error (GTE, unmapped write, BIOS call) |
| `step_cycle(n)`, `step_instr(n)` | steps forwards (positive `n`) or backwards (negative `n`); returns the new cycle |
| `seek(cycle)` | jumps to any cycle |
| `set_breakpoints(list)` | a source line or address, a memory read or write of a range, an IRQ raised, a DMA channel starting, a GP0 or GP1 command |
| `state()` | JSON at the cursor: registers, COP0, the 5 stages (instruction, source line, stall cause), bus owner, timers, DMA, `I_STAT`/`I_MASK`, `GPUSTAT` |
| `memory(addr, len)` | raw bytes at the cursor; `addr` can also name VRAM or sound RAM |
| `events(from, to, lanes, width)` | runs and points per lane. When the range has more cycles than `width` pixels, runs are merged in Rust before they are sent. |
| `find(kind, query, from, dir)` | the cycle of the next or previous match |

The JS side keeps no copy of the machine; it asks for what it shows.

## Playground

The Debug button sits next to Assemble and is enabled for the `psx` target. It assembles (the `psx`
target already outputs a PS-X EXE) and opens the debugger with layout B:

- **Toolbar:** step back and forward by an instruction or a cycle, run and stop, run to the cursor,
  search, and the current cycle, frame and scanline.
- **Left:** the existing source editor. It highlights the line of the instruction in each pipeline
  stage, with WB the strongest. Clicking the gutter sets a breakpoint.
- **Right column:** the pipeline (the 5 stages and the stall cause), the registers (changed ones
  highlighted), a memory view (RAM, scratchpad, VRAM, sound RAM), and the events at the cursor.
- **Bottom:** the timeline strip, resizable, with the lanes listed under "Framework". It zooms with
  the wheel and pans by dragging. Clicking it seeks to that cycle.
- **Keyboard:** the arrows step by an instruction, Shift+arrows step by a cycle, and F5 runs.

## Testing

- **Rust unit tests**, written test-first, per component:
  - every stall cause and its cycle count
  - branch and load delay slots
  - exceptions and `rfe`, and cache isolation
  - instructions: overflow traps, `lwl`/`lwr`/`swl`/`swr`, multiply and divide timing
  - bus wait states, open bus, and flagged writes
  - DMA modes and bus sharing, interrupts, timer sources and modes, and video timing
- **Test programs** in `tests/vm/psx/*.s`, written for this project and assembled with necro. Each
  runs its checks and writes a pass or fail word to a known address, which a Rust test reads.
- **Comparison with MAME** through `tools/vm/compare.py`, run on the build box:
  - Each test program and each `examples/psx/*.s` runs in MAME with the debugger trace on, and in
    `necro-vm`.
  - The instruction trace and the final registers and RAM must match.
  - Cycle-count differences are reported rather than failing the run, since MAME's timing isn't exact
    either.
- **Examples:** every PSX example runs for 2 frames with no error, apart from "GTE not emulated yet".
- **Snapshots:**
  - reaching cycle N directly and through a snapshot gives the same `state_hash()`
  - stepping back one instruction at a time over a whole frame matches a forward run at every step
- **Web:** `tools/web/run_tests.mjs` gets tests that load an example, run to a breakpoint, step back,
  and check `state()` and `events()` through the WASM build.

## Designing for the other platforms

The framework (`Component`, `Trace`, `Timeline`, the `Machine` trait, the WASM `Debugger`, and the
layout B view) doesn't know about the PlayStation. A later platform adds its own module under
`necro-vm/src/<platform>/`, with its CPU and chips as components, and its own lanes. The CPU models
are per CPU family, so the MIPS core can be reused for the N64's R4300 only where the behaviour
really matches.
