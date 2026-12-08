# Mega Drive cycle debugger — design

Date: 2026-12-08.

## Goal

The playground's Debug button for the Sega Mega Drive / Genesis (target `genesis`), modelled on the
PlayStation debugger (`2026-12-07-psx-cycle-debugger-design.md`): it shows what the machine does on
every 68000 clock, which bus cycle the 68000 is in and why it waits, what the VDP does in each access
slot, when its FIFO fills and drains, when DMA holds the bus and when interrupts fire, and it draws
the picture. It steps forwards and backwards by a clock or an instruction and jumps to any cycle.

The machine-independent parts of the PlayStation debugger (timeline, trace, session, WASM bindings,
the debugger's page) are shared, not copied: this milestone generalises them where they are
PlayStation-specific.

## Scope of the first milestone

In:

- The generic framework split out of the PlayStation code (see "Framework").
- A bus-cycle-exact 68000.
- The system around it: bus and arbitration, 64 KB work RAM, cartridge ROM (no mapper, no SRAM),
  the I/O chip with a 3-button pad in port 1, TMSS.
- The VDP, slot-exact in its timing, with a line renderer.
- The Z80's RAM, bus request and reset, with the Z80 itself not running.
- The YM2612 and the PSG as stubs that decode every register write.
- NTSC only.

Out, for later milestones with their own specs: the Z80 core, YM2612 and PSG sound (reusing the
audio path the PlayStation SPU adds), PAL, the 6-button pad, SRAM and mappers, the VDP's 128 KB
mode, interlace mode 2, and drawing that follows mid-line changes (CRAM dots, raster tricks).

## Legal ground rules

- Behaviour comes from public documentation: Sega's *Genesis Software Manual*, Charles MacDonald's
  genvdp.txt and hardware notes, Plutiedev, Sega Retro, the 68000 user's manual and Yacht (the
  68000's bus-cycle tables). It is checked against MAME and BlastEm as black boxes.
- No Sega ROMs or third-party test ROMs are used or shipped. The test programs are written for this
  project. The machine boots the cartridge's own vectors; there is no BIOS.
- SingleStepTests' 68000 vectors have no licence (no LICENSE file; github.com/SingleStepTests/680x0
  issue #1 is unanswered), so they are never committed or redistributed: a script downloads them
  for the tests (see "Testing").
- BlastEm (GPLv3) is used only as an outside program in the tools image, never linked.

## Framework

The PlayStation debugger's machine-independent parts are generalised first, in their own commits:

- **Lanes.** `trace::Lane` stays one enum, and gains the Mega Drive's lanes; lanes both machines
  have (`Bus`, `Irq`, `Pad`) are shared. Each machine lists the lanes it uses, in display order
  (`Debuggable::lanes()`), and `Lane::parse` looks a name up in that list. `Lane::all()` goes. The
  PlayStation's call sites don't change, so `psx/spu*` (another branch's) is untouched. (Planning
  chose this over a numeric lane id, which would have rewritten every call site.)
- **Session.** `psx/session.rs` moves to `crates/necro-vm/src/session.rs` as
  `Session<M: Debuggable>`. `Debuggable: Machine` adds what a session needs from a machine:
  - `lanes()`: its lane names, in display order
  - `state_json(line_of)`: its state at the cursor
  - `spaces()` and `memory(space, addr, len)`: its memory spaces, read without side effects
  - `set_breakpoints(list)`: parses its breakpoint strings
  - `line_key(addr)`: the form of an address the line table uses (physical on the PlayStation,
    24 bits on the 68000)
  - `SNAPSHOT_EVERY`, `EVENTS_MAX` and the search budget, which were PlayStation constants

  The session's tests move with it and keep passing unchanged.
- **WASM.** `Debugger` holds a `Box<dyn DebugSession>`, an object-safe wrapper around
  `Session<M>`. `Debugger.load("psx" | "genesis", bytes, listing, options)`;
  `Debugger.lanes(target)` takes the target. The rest of the API is unchanged.
- **Web.** `web/debugger.js` keeps what every machine shares: the toolbar, stepping, F5 and F9,
  breakpoints, search, the timeline, the memory view (its list of spaces comes from the view) and
  the pad. A view module per machine supplies the panels:
  - `web/psx-view.js`: the pipeline, registers, GTE and GPU panels and the OpenBIOS checkbox, moved
    out of `debugger.js` unchanged.
  - `web/md-view.js`: the 68000, system and VDP panels (see "Playground").

  `web/pad.js` becomes table-driven: each machine gives its buttons and its keyboard and gamepad
  mappings, and the on-screen pad, keys and gamepad code serve both.
- **Snapshot tests.** The harness of `tests/psx_snapshots.rs` (a seek equals a forward run;
  stepping back over a frame matches the forward run) becomes generic over `Debuggable`, so the Mega
  Drive's test reuses it.

**Order around the PlayStation SPU work.** Another branch (`claude/psx-spu`) is changing `lib.rs`,
`psx/mod.rs`, `state.rs`, the WASM bindings and `web/debugger.js`. The refactor is rebased onto
master once that branch has merged, and lands first. Until then the Mega Drive's own modules, which
only add files, can go ahead; `psx/spu*` is never touched.

## Structure

```
crates/necro-vm/src/
  session.rs          Session<M: Debuggable>, moved from psx/
  genesis/
    mod.rs            Genesis machine: owns and ticks every component, loads the ROM
    lanes.rs          the Mega Drive's lanes, in display order
    m68k/
      mod.rs          registers, prefetch queue, the step sequencer, waits
      decode.rs       opcode decoding and the disassembler (necroassembler's syntax)
      exec.rs         every instruction as its sequence of bus cycles and idle clocks
      exceptions.rs   groups 0-2, frames, interrupts and IACK
    bus.rs            address decoding, open bus, arbitration, refresh, the owner per cycle
    io.rs             version register, ports 1 and 2, the 3-button pad, TMSS
    z80.rs            stub: RAM, BUSREQ, RESET, bank register
    sound.rs          stubs: YM2612 and PSG register decoding
    vdp/
      mod.rs          registers, status, interrupts, HV counter
      ports.rs        data and control ports, the command latch
      fifo.rs         the 4-entry FIFO and the read-ahead
      slots.rs        the access-slot tables for H32 and H40, display on and off
      dma.rs          68000-to-VDP, fill and copy
      render.rs       the line renderer
    breakpoint.rs     breakpoint strings
    state.rs          the state JSON
```

## Clock

One tick is one 68000 clock: the master clock (53.693175 MHz) divided by 7. Timeline cycles are
68000 clocks, as they are R3000A clocks on the PlayStation. The VDP counts master clocks exactly,
7 per tick, and steps a pixel every 8 master clocks in H40 and every 10 in H32. The Z80 (master
clock / 15) will count them the same way when it runs. No clock drifts.

## The 68000

- **Bus cycles.** Each instruction runs as its real sequence of steps, in the order Yacht and
  SingleStepTests give: bus cycles (instruction fetch, read, write, the read-modify-write of `TAS`,
  interrupt acknowledge), each 4 clocks plus waits, with its function code, size and UDS/LDS; and
  idle internal clocks. Registers and memory change at the step where the chip changes them.
- **Prefetch.** The 2-word queue (IRD, IRC) is modelled, so prefetch reads land where they do on
  the chip, including the refills after branches and exceptions.
- **Waits.** A bus cycle stretches, or the 68000 loses the bus, and each wait records its cause:
  - a write to the VDP's data port while its FIFO is full
  - VDP DMA holding the bus (bus request and grant)
  - DRAM refresh, which on the console steals cycles from ROM and RAM accesses. The amount isn't
    in Sega's documents; it follows BlastEm's model and the wait text marks it as an estimate.
  - an access to the Z80's bank window from the Z80 side: the hook exists, but the stubbed Z80
    never makes one.
- **Exceptions.** Reset (SSP and PC from the vectors), address error with its exact 14-byte frame,
  illegal instruction, line A and line F, privilege violation, trace, `TRAP`, `TRAPV`, `CHK`,
  divide by zero, interrupts at levels 2, 4 and 6 with the IACK cycle and autovectors, `STOP` and
  `RESET`. Bus error has no source on the Mega Drive (see "Unmapped accesses").
- **`TAS`.** On the Mega Drive the write of `TAS`'s read-modify-write cycle doesn't complete. The
  machine does the same; a test program checks it against BlastEm, and the README records it.
- **Disassembler.** `decode.rs` disassembles in necroassembler's own syntax, for the trace text and
  the panels. A test assembles its output again and checks the bytes come back.
- **Accuracy.** Registers, memory, the bus sequence and the cycle counts must match SingleStepTests
  exactly. Where the documentation doesn't decide a timing (refresh, the first DMA words), the code
  says it is an estimate and which reference it follows.

## System

- **Address map.**
  - $000000-$3FFFFF: the cartridge ROM; reads past its end are open bus.
  - $A00000-$A0FFFF: the Z80's space: its 8 KB RAM (byte accesses), the YM2612 at $A04000, the bank
    register at $A06000, the PSG at $A07F11. The 68000 may use it only while it holds the Z80's bus;
    otherwise the access is flagged.
  - $A10000-$A1001F: the version register, ports 1 and 2, their control registers.
  - $A11100: Z80 BUSREQ. $A11200: Z80 RESET. $A14000: TMSS.
  - $C00000-$C0001F: the VDP's data and control ports, the HV counter, the PSG at $C00011.
  - $E00000-$FFFFFF: work RAM, 64 KB, mirrored.
- **Unmapped accesses.** On the console they hang the 68000 (nothing answers DTACK). Here they stop
  the run with a clear message: the `unmapped` breakpoint, always on, as on the PlayStation.
- **Version and TMSS.** The version register reports a US NTSC Model 1 with TMSS. The VDP stays
  locked until `'SEGA'` is written to $A14000; touching it before then stops the run and says why
  (the `tmss` breakpoint, always on). The examples already unlock it.
- **The pad.** A 3-button pad in port 1, read through TH: with TH high it answers C B Right Left Down
  Up, with TH low Start A (and Left and Right read 0). Port 2 has nothing plugged in. Changes come
  through `Machine::input` and are recorded on the timeline, so rewinding and running again replays
  them.
- **The Z80 stub.** BUSREQ and RESET read back as on the hardware; while the Z80 is stopped the bus
  is granted at once. Its RAM is a `PagedMem`, shown in the memory view. Bank register writes are
  decoded on the Z80 lane. Releasing reset is an event saying the Z80 isn't emulated yet, and the run
  goes on (`z80.s` runs; its step display stays at 0).
- **Sound stubs.** YM2612 writes are decoded into text on the `YM` lane ("ch1 op2 TL=20h", "key on
  ch3 ops 1234"); its status always reads not busy and its timers don't run. PSG writes are decoded
  on the `PSG` lane ("tone 2 period 1ACh", "noise volume 15").

## The VDP

- **Memories.** 64 KB VRAM, CRAM (64 colours of 9 bits) and VSRAM (40 entries of 10 bits).
- **Ports.**
  - The control port: the two-word command with its pending flag, register writes, the address and
    the access code.
  - The data port.
  - The status register: FIFO empty and full, VINT pending, sprite overflow, sprite collision, odd
    frame, vblank, hblank, DMA busy.
  - The HV counter: the H32 and H40 counters with their documented jumps, the V counter's jump,
    and the latch (register 0 bit 1).
- **Access slots.** A table per line for H32 and H40, with display on and off, of what each slot
  does: refresh, external access, name, pattern and sprite fetches. It comes from Sega's manual,
  genvdp and the public timing analyses, and is checked against BlastEm.
- **FIFO.** 4 entries, drained only at external slots; a VRAM word takes two byte slots, a CRAM or
  VSRAM word one. Reads go through the read-ahead. A 68000 write into a full FIFO waits.
- **DMA.**
  - 68000 to VDP: the VDP requests the 68000's bus and holds it while the transfer runs. Words go
    through the external slots at the documented bandwidth, with the documented behaviour of the
    first words.
  - VRAM fill and VRAM copy.
  - The Sega Retro bandwidth table (bytes per line, H32 and H40, active and blanking) is a test.
- **Interrupts.** VINT (level 6) and HINT (level 4, with the counter of register 10, reloaded
  outside the active lines) are raised at their documented pixels; the 68000's acknowledge clears
  them. The external interrupt (level 2) is out.
- **Drawing.** Each line is drawn when its active display starts, from the VDP's state at that
  moment:
  - planes A and B, with full, per-cell and per-line H-scroll and full or 2-cell V-scroll
  - the window
  - sprites in link order, with the per-line limits (20 sprites or 320 pixels in H40, 16 or 256 in
    H32), masking by a sprite at x=0, and the overflow and collision flags
  - priority, shadow and highlight, the background colour, display off, H32 and H40, interlace
    mode 1
  - mid-line changes to registers or CRAM don't show until the next line.
- **Frame buffer.** 320x240 pixels, 2 bytes each (9-bit RGB and the shadow/highlight shade), kept in
  a `PagedMem` so snapshots keep it, and served as the memory space `frame`.

## Lanes

| Lane | Shows |
|---|---|
| `68k` | one run per instruction, from its first step to its last |
| `bus` | each bus cycle: fetch, read, write, RMW or IACK, with its address and value; the owner (68000 or VDP DMA) |
| `wait` | why the 68000 waits: FIFO full, DMA, refresh |
| `exception` | exceptions taken, with their vector |
| `IRQ` | interrupt lines 2, 4 and 6 raised and acknowledged |
| `VDP` | register writes and commands, decoded ("reg 1 = 74h: display on, VINT on, DMA on, V28") |
| `slots` | each access slot and what it did |
| `FIFO` | entries written and drained |
| `DMA` | each transfer: kind, source, destination, length |
| `line` | active display, hblank and vblank, with the line number |
| `Z80` | BUSREQ, RESET, bank register writes |
| `YM`, `PSG` | register writes, decoded |
| `pad` | the pad's buttons changing, TH changes and reads |

## Breakpoints

Strings, in the same form as the PlayStation's: `pc:000200`, `read:FF0000-FF0003`,
`write:FF0000-FF0003`, `irq:4`, `irq:6`, `vdpreg:01` (a write to a VDP register), `dma` (a VDP DMA
starting), and `unmapped` and `tmss`, always on. The playground maps source lines to addresses
itself.

## Snapshots

- The memories that change are work RAM, VRAM, CRAM, VSRAM, the Z80's RAM and the frame buffer.
  The ROM is read-only and is not in `memories()`, so a 4 MB cartridge never bloats a keyframe.
- A snapshot every 100,000 68000 cycles (about 13 ms); the events window (500,000 cycles) and the
  search budget are the PlayStation's. They are the Mega Drive's own constants on `Debuggable`, and
  are tuned if replaying a frame is too slow in the browser.
- `PagedMem` stays little-endian inside; the 68000's bus builds its big-endian words from bytes in
  address order, so memory dumps read as the 68000 sees them.

## WASM API

As for the PlayStation, with:

- `Debugger.load("genesis", rom, listing, {})`: the ROM is the assembler's output.
- `state()`: JSON with `machine: "genesis"`: the 68000 (registers, SR and its flags by name, IRD and
  IRC, the instruction running with its source line and the bus cycle in progress), the bus owner
  and the wait cause, the VDP (its registers decoded, the command latch, the FIFO's entries, the DMA
  in progress, the HV counter, the beam's line and pixel, status), the interrupt lines, the Z80's
  BUSREQ, RESET and bank, the pad, TMSS, the frame and line.
- `memory(addr, len, space)`: `space` is `cpu` (the 68000's 24-bit space), `vram`, `cram`, `vsram`,
  `z80` or `frame`.
- `Debugger.lanes(target)`.

## Playground

- The Debug button is enabled for `psx` and `genesis`; the target picks the view module.
- **Toolbar.** As on the PlayStation, with the frame and scanline from the state.
- **Editor.** The line of the instruction running is tinted strongly, the line of the prefetched
  word faintly.
- **CPU column** (`md-view.js`). D0-D7 and A0-A7 (changed ones highlighted), USP, SSP, SR with its
  flags, PC, IRD and IRC, the instruction and its bus cycle in progress, the wait cause, the system
  state (interrupt lines, Z80 bus and reset, the pad, TMSS), and the memory view with the spaces
  above.
- **VDP column**, always in view like the PlayStation's GPU column. Tabs: Display (with the beam's
  position marked), Plane A, Plane B, Window, Sprites (outlined, with the link order), Tiles (VRAM
  with a chosen palette), CRAM. Hovering shows the pixel, tile, palette and priority. Planes and
  tiles are decoded in JS from `memory("vram" | "cram" | "vsram")`, as the GPU view decodes VRAM.
  Under the picture: the 24 registers decoded, the command latch, the FIFO's entries and the DMA in
  progress.
- **The pad.** Up, Down, Left, Right, A, B, C, Start, from the keyboard (arrows, Z, X, C, Enter), a
  gamepad or the on-screen buttons.

## Testing

- **Rust unit tests**, written test-first, per component: bus cycles and waits, prefetch, each
  exception's frame, the slot tables, FIFO and DMA timing, the HV counter, interrupts at their
  pixels, each renderer feature, the pad protocol, TMSS, Z80 BUSREQ and RESET.
- **68000 vectors.** `tools/vm/fetch-68000-tests.py` downloads SingleStepTests' 68000 files at the
  pinned commit `e0d5ece9670205cc84a0101081837deb446f86a3` into `target/68000-tests/`, which is never
  committed. `crates/necro-vm/tests/m68k_vectors.rs` runs every vector when the files are there and
  says it skipped when they aren't. It checks the registers, SR, PC, the prefetch queue, RAM, every
  bus transaction (kind, clocks, function code, address, size, value) and the length. The known
  data errors (issue #4: `ASL.b` tests 1583 and 1761) are excluded, with the reason. The vectors
  assume no wait states and don't cover interrupts; the test programs cover those. The build box
  runs the full set.
- **Documented timing.** A test reads `tools/docs/data/cpu/68000.json` and checks the core's cycle
  count for every documented form, so the reference docs and the machine can't drift apart.
- **Test programs** in `tests/vm/genesis/*.s`, written for this project, each writing pass and fail
  words to RAM that a Rust test reads:
  - `cpu.s`, `exceptions.s` (frames, trace, interrupts, IACK timing measured with the HV counter)
  - `vdp_ports.s`, `vdp_fifo.s`, `vdp_dma.s` (timings measured with the HV counter)
  - `vdp_render.s` (known scenes)
  - `pad.s`, `z80_bus.s`, `tas.s`
- **Comparison with MAME and BlastEm.** `tools/vm/compare.py` gains a `genesis` mode, run on the
  build box:
  - MAME's `genesis` driver, with its trace and a Lua script that dumps work RAM, VRAM, CRAM and
    VSRAM after N frames.
  - BlastEm 1.0, built from its pinned tag in `tools/docker/Dockerfile`: a debugger script runs N
    frames, prints the registers and saves RAM, VRAM and CRAM.
  - Compared: the instruction trace (loops folded, as for the PlayStation), work RAM, VRAM, CRAM
    and VSRAM. Cycle differences are reported, not failed. A `KNOWN_MAME_DIFFERENCES` list (and one
    for BlastEm) excuses known emulator errors, with the reference that decides each.
  - Where MAME and BlastEm disagree on VDP timing, BlastEm is trusted and the disagreement is
    recorded.
  - The picture: the frame buffer against MAME's snapshot (`tools/emulator/snap.py`) for every
    example.
- **Examples.** Every `examples/genesis/*.s` runs 3 frames with no error, and its frame buffer's
  hash is checked.
- **Snapshots.** `tests/genesis_snapshots.rs`, with the generic harness: a seek gives the same
  `state_hash()` as a forward run, and stepping back over a frame matches the forward run at every
  step.
- **Web.** `tools/web/run_tests.mjs` gets tests that load a Mega Drive example, run to a
  breakpoint, step back, check `state()` and `events()`, decode a plane and the tiles in
  `md-view.js`, and replay a recorded pad press. The PlayStation's web tests keep passing.
- **Docs.** The README's Debugger section gains the Mega Drive.
