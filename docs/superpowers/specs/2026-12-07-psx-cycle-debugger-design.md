# PlayStation cycle debugger — design

Date: 2026-12-07.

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
- The CD drive and controller ports, which answer "nothing present", well enough for a BIOS to
  boot past them.
- Two ways to start a program: loading a PS-X EXE straight into RAM with no BIOS (the default), or
  booting PCSX-Redux's OpenBIOS and side-loading the EXE when it reaches the shell (see "OpenBIOS").
- Snapshots, replay and stepping backwards.
- WASM bindings and the Debug view in the playground.

Out, for later milestones: GTE instructions (reported as "not emulated yet" and stopping the run), GPU
rendering (done: `2026-12-07-psx-gpu-design.md`), SPU audio, MDEC decoding, CD and controller emulation, PAL timing, and the other
platforms.

## Legal ground rules

- Behaviour is implemented from public documentation, mainly psx-spx, and checked against MAME as a
  black box.
- No Sony BIOS images, keys or third-party test ROMs are used or shipped. The test programs are
  written for this project.
- The only BIOS is PCSX-Redux's OpenBIOS, a free reimplementation under the MIT licence. It is built
  from source at a pinned commit, and its licence text is shipped next to the binary.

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
    cdrom.rs        stub: "no disc", with the command and response protocol a BIOS needs
    pad.rs          stub: SIO0 answering "no controller" and "no memory card"
    exe.rs          PS-X EXE header, direct load and side-load
    symbols.rs      address-to-name map for code without source lines (OpenBIOS)
```

`necro-vm` doesn't depend on the assembler. The playground passes in the assembler's listing (file,
line, address and length of each statement), and that is the debug information.

### Framework

- `Component` has `save(&self, &mut Writer)` and `restore(&mut self, &mut Reader)`. Save and
  restore must be exact: after a restore, the next ticks are byte-for-byte what they would have
  been. Each component also has a `tick` method, whose arguments are the neighbours it needs (the
  timers need the video timing, DMA needs the bus and memory), called by the machine in a fixed
  order every cycle.
- Every component ticks once per CPU cycle (33.8688 MHz). Components whose clocks are slower
  (timers with the dot clock or hblank as source, video) keep fractional counters, so a clock never
  drifts.
- `Trace` collects typed events: `Run { lane, from, to, kind, detail }` for spans (a pipeline stage
  busy, a stall and its cause, a DMA burst, a bus owner) and `Point { lane, cycle, kind, text }` for
  single events (an interrupt raised, a GP0 command, a register write). When tracing is off, it
  costs one branch per event.
- Lanes: IF, RD, ALU, MEM, WB, stall, bus, one per DMA channel, IRQ, one per timer, GPU, SPU, MDEC,
  CD, pad, BIOS (kernel calls and the side-load).

## CPU

- **Pipeline.** The 5 stages, IF, RD, ALU, MEM and WB, are modelled as stages, each holding an
  instruction (or a bubble). For every cycle where the pipeline doesn't advance, the stall records
  its cause:
  - an instruction cache miss: fetching a 16-byte line from RAM or BIOS space, with the bus's wait
    states
  - a load waiting for memory: the pipeline waits in MEM for the bus access, and for the write
    buffer to empty first; the scratchpad answers in one cycle without the bus. The load delay
    slot itself never stalls: the next instruction sees the old value, as on the hardware.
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
  - **Bus sharing:** a DMA transfer owns the bus from its start until it ends, and while it does
    the CPU's memory accesses (and fetches that miss the instruction cache) stall. **Known gap:**
    the CPU and DMA don't alternate between request slices or linked-list nodes as psx-spx
    describes; the bus lane under-shows that interleaving until it is built, which will change
    DMA timings and the CPU's DMA stalls.
- **GPU stub.** Replaced by the GPU of `2026-12-07-psx-gpu-design.md`.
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
- **Loading without a BIOS (default).** A PS-X EXE header gives the initial PC, GP, SP and load
  address. The machine copies the text section to RAM and starts there. BIOS space is empty:
  `syscall`, `break` and calls into BIOS space stop the run with a clear message.

## OpenBIOS

- **Building it.** `tools/bios/build-openbios.sh` runs in the `necro-tools` Docker image, which gains
  the `g++-mipsel-linux-gnu` cross compiler. It checks out `https://github.com/pcsx-redux/nugget` at the pinned commit and runs
  `make -C openbios PREFIX=mipsel-linux-gnu FORMAT=elf32-tradlittlemips` (the format is named that
  way because Debian's cross binutils call it so). It writes `build/bios/openbios.bin` (512 KB), `openbios.sym` (the
  ELF's function symbols as `address name` lines, from `mipsel-linux-gnu-nm`) and the licence text.
  `tools/build-web.sh` copies the three files into `web/bios/`, which is not committed, like
  `web/pkg`.
- **Booting with it.** The machine maps the binary at `$BFC00000` and starts at the reset vector, so
  the kernel initialises itself through the real hardware paths: exception vectors, the GPU, SPU,
  CD and pad stubs, and the timers. When the PC first reaches the shell entry at `$80030000`, the
  machine side-loads the EXE the same way as without a BIOS (copy the text, set PC, GP, SP and FP)
  and goes on. MAME's and PCSX-Redux's fast boot work the same way. The side-load shows on the
  timeline as one event.
- **Kernel calls.** With OpenBIOS, `syscall` and the A0/B0/C0 tables work. Events record each call
  with its name, e.g. "B0:3D putchar", from the call tables.
- **No source lines.** Code without a source line, such as BIOS code, shows its disassembly in the
  pipeline panel, labelled with the nearest name from `openbios.sym`, e.g. `ResetEntryInt+0x1C`. The
  editor keeps showing the program's own source.
- **Hangs.** If the BIOS waits on hardware the stubs don't answer, a watchdog stops the run when the
  PC stays in a loop of under 16 instructions for 5 million cycles without reaching the shell. It
  reports the loop's address and its name, so a missing stub reply is easy to find.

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
- **Trace events.** Runs record nothing. `events()` replays the range it is asked for from the
  nearest snapshot (at most 100,000 cycles of extra work) and caches the last window, at most
  500,000 cycles wide (the pipeline starts a run almost every cycle, so a wider window would not
  fit in the browser's memory). A search replays one snapshot range at a time; a run matches
  only where it starts, so one still going at the start of a range is not a new match. One
  search replays at most 20 snapshot ranges (2,000,000 cycles), seeks back to the cursor once,
  and says where it stopped, so searching again goes on from there. Forwards it goes up to 50
  ranges past the furthest cycle the cursor has been.
- **Input log.** Changes are stored with the cycle they happened on. It is empty in this milestone,
  since the controller stub answers "nothing present", but the structure exists from the start.
- **Self-check.** `state_hash()` hashes the whole machine. `tests/psx_snapshots.rs` checks seeks against forward runs, and stepping back over a whole frame
  against stepping forwards.

## WASM API

The bindings are in `crates/necro-wasm`. A `Debugger` object is exported:

| Call | Does |
|---|---|
| `Debugger.load(target, exe, listing, options)` | creates a session; only `psx` is accepted for now. `options.bios` is either absent (no BIOS) or `{ rom, symbols }`, the OpenBIOS files. |
| `run(max_cycles)` | runs; returns `{ cycle, stop }`, where `stop` is null or `{ kind: "breakpoint" | "error", text }` |
| `step_cycle(n)`, `step_instr(n)` | steps forwards (positive `n`) or backwards (negative `n`); returns the new cycle |
| `seek(cycle)` | jumps to any cycle |
| `set_breakpoints(list)` | a source line or address, a memory read or write of a range, an IRQ raised, a DMA channel starting, a GP0 or GP1 command |
| `state()` | JSON at the cursor: registers, COP0, the 5 stages (instruction, source line, stall cause), bus owner, timers, DMA, `I_STAT`/`I_MASK`, `GPUSTAT` |
| `memory(addr, len, space)` | raw bytes at the cursor; `space` is "cpu", "vram" or "spu" |
| `events(from, to, lanes, width)` | runs and points per lane. When the range has more cycles than `width` pixels, runs are merged in Rust before they are sent. It also returns `too_wide`, true past 500,000 cycles. |
| `find(kind, query, from, forward)` | the cycle of the next (`forward` true) or previous match, or undefined. One call searches at most 20 snapshot ranges. |
| `resume()` | after a `find` that returned undefined: the `from` that goes on with the search where it stopped, or undefined when there is nothing more to search |
| `Debugger.lanes()` (static), `cycle()`, `frontier()` | the lane names, the cursor's cycle, and the furthest cycle run so far |

A search result and a breakpoint leave the cursor just after the event (`cycle + 1`), so the panels
show its effect. Breakpoints are strings (`pc:80010010`, `write:801F0000-801F0003`, `irq:0`,
`dma:2`, `gp0:28`, `gp1:08`, `unmapped`, `sideload`); the playground maps source lines to addresses
itself.

The JS side keeps no copy of the machine; it asks for what it shows.

## Playground

The Debug button sits next to Assemble and is enabled for the `psx` target. It assembles (the `psx`
target already outputs a PS-X EXE) and opens the debugger with layout B:

- **Toolbar:** step back and forward by an instruction or a cycle, run and stop, run to the cursor,
  search, and the current cycle, frame and scanline. A "Boot with OpenBIOS" checkbox, off by default
  and remembered, restarts the session through the BIOS. It is disabled with a tooltip when
  `web/bios/openbios.bin` isn't there.
- **Left:** the existing source editor. It highlights the line of the instruction in each pipeline
  stage, with WB the strongest. F9 on the caret's line sets or clears a breakpoint (the editor has no gutter); breakpoints are
  tinted in the editor and listed in the right column.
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
  - Final registers aren't compared directly: the test programs store their results in RAM, which is.
  - Under OpenBIOS, MAME's quickload does not load the EXE, so a Lua script side-loads it once the
    kernel reaches the shell (80030000h), and the comparison then checks only the program's own
    memory.
- **Examples:** every PSX example runs for 2 frames with no error, apart from "GTE not emulated yet",
  both without a BIOS and through OpenBIOS (when `build/bios/openbios.bin` exists; skipped with a
  message otherwise).
- **OpenBIOS boot:** OpenBIOS reaches the shell entry in the machine within 100 million cycles,
  without the watchdog firing.
- **Emulator tests with OpenBIOS:** `tools/emulator/run_tests.py` also runs every PSX test in MAME
  booting OpenBIOS as the `psu` BIOS (`ps-20a.bin`), with the program side-loaded by a Lua
  script once the shell is reached. A test header line `; BIOS openbios` (or `both`) chooses it; `cpu_test.s` runs with
  both. `tools/vm/compare.py` can compare through OpenBIOS too, starting both traces at the
  side-load.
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
