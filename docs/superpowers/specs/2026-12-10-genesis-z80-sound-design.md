# Mega Drive — the Z80, the sound chips and the rest of the debugger

Date: 2026-12-10. Builds on the Mega Drive debugger (`2026-12-08-genesis-debugger-design.md`),
whose "Out" list this takes the Z80 core and the YM2612 and PSG sound from. The audio follows the
PlayStation SPU's design (`2026-12-08-psx-spu-design.md`) and its selection playback: every
machine's debugger audio works the same way.

## Goal

The Mega Drive debugger runs only the 68000 and the VDP. The Z80 is a stub (its RAM, bus request,
reset and bank register), and the YM2612 and the PSG only store their registers. Almost every Mega
Drive program's sound runs on the Z80, so nothing a real program plays is heard. This milestone
makes the debugger complete: a cycle-accurate Z80, a chip-exact YM2612, the PSG, the audio heard
and drawn as on the PlayStation, a Z80 window, a Sound window, and the Mega Drive in the VS Code
debugger and its Machine panel.

In:

- The Z80 at the master clock / 15: every documented and undocumented instruction, the flags'
  undocumented bits 3 and 5, MEMPTR (WZ), R, the interrupt modes, HALT, NMI never (the Mega Drive
  has no NMI source), and the T-state timing of every machine cycle.
- The Z80's side of the console: its RAM and mirror, the YM2612, the bank register, the VDP ports
  and the PSG, the 68000 bus window with its arbitration (the 68000 stalls), the bus request and
  reset lines taking effect, and the VDP's vertical blank interrupt.
- The YM2612, chip-exact: the operator pipeline stepping one slot at a time, phase generation with
  detune and multiple, the envelope generator with SSG-EG, the LFO (AM and PM), channel 3's special
  mode and CSM, timers A and B, the status register and its busy flag, the DAC, the 9-bit output
  and its "ladder" distortion, the stereo pan.
- The PSG (SN76489, Sega's variant): three tone channels and the noise channel with Sega's 16-bit
  shift register.
- The audio log: a stereo sample every 144 68000 clocks (one YM2612 sample, 53,267 Hz NTSC), the
  PSG mixed in; playback, selection, loop and WAV through code shared by every machine.
- A Z80 window, a Sound window, an Audio lane, new lanes' events, new breakpoints.
- The Mega Drive in the VS Code debugger and its Machine panel.

Out, for later milestones with their own specs:

- Z80 code written in a Mega Drive source: its own spec,
  `2026-12-10-genesis-z80-source-design.md` (a `.z80` file directive, a Source window per file,
  Z80 line tints and `z80pc` breakpoints from the gutter, the Z80 as a second VS Code thread). Its
  debugger part builds on this spec's `z80pc` and `z80step` breakpoints, which keep those names.
- PAL, the 6-button pad, SRAM and mappers, the VDP's 128 KB mode, interlace mode 2 and mid-line
  drawing, as before.
- Per-channel audio for muting or soloing channels on playback (as for the SPU).

## Legal ground rules

As for the 68000 and the VDP:

- Behaviour comes from public documentation: Zilog's Z80 user manual, Sean Young's *The
  Undocumented Z80 Documented*, the MEMPTR notes ("memptr_eng.txt"), Yamaha's YM2612/YM2608 (OPN2,
  OPNA) application manuals, Sega's *Genesis Software Manual* sound chapter, the SMS Power SN76489
  notes, Plutiedev, Sega Retro, and the public hardware findings posted on SpritesMind (Nemesis's
  YM2612 tests, the ladder effect). It is checked against MAME and BlastEm as black boxes.
- No code is taken from other emulators, including MAME's ymfm, BlastEm's ym2612.c and
  Nuked-OPN2. Tables (the sine and exponent tables, the detune table, the envelope rate
  increments) are generated from the documented formulas or written from the documentation.
- zexdoc and zexall (Frank Cringle's exercisers) are downloaded for the tests like the vectors and
  never committed or redistributed.
- SingleStepTests' Z80 vectors are used like its 68000 vectors: if the repository has no licence,
  a script downloads them for the tests and they are never committed. If it has one that allows
  redistribution, the same script still fetches them, so the tests work the same way either way.
- No Sega ROMs or third-party test ROMs are used or shipped.

## Clock

One tick stays one 68000 clock (master / 7). The Z80 keeps a master-clock remainder and steps one
T-state every 15 master clocks, so it runs 7 T-states in every 15 ticks with no drift; the PSG
steps with the Z80's clock (its own divider by 16). The YM2612 takes the 68000's clock: its
prescaler divides it by 6, each of the 24 operator slots takes one prescaled cycle, so a sample
takes 144 ticks. The order within a tick: the VDP, the Z80, the YM2612 and PSG, then the 68000.

## The Z80

The Z80 core is standalone and machine-agnostic, in `crates/necro-vm/src/z80/`, so a later Master
System or Game Gear machine reuses it unchanged. It reaches the outside only through a small bus
trait: memory `read` and `write` and I/O `io_read` and `io_write`, each answering `Ready` (with the
value) or `Wait` (the cycle is repeated next T-state); the `int`, `nmi` and `busreq` lines; `int_ack`, the byte the data bus gives an interrupt
acknowledge (by default $FF, as on the Mega Drive); and a
side-effect-free `peek` for the disassembler and the debugger. The core is split as `m68k/` is:

- **`mod.rs`** — `Z80`: the registers (AF, BC, DE, HL, the alternate set, IX, IY, SP, PC, I, R,
  IFF1, IFF2, IM, MEMPTR, Q (the flags the last instruction set, which SCF and CCF read), the halted
  state and whether the last instruction was EI), `set_pc` for callers that move the PC, the T-state machine, the
  interrupt check at the end of each instruction, `Component` save and restore mid-instruction,
  `state_json()`.
- **`decode.rs`** — the opcode tables: unprefixed, CB, ED, DD, FD, DDCB and FDCB, as programs
  (sequences of machine cycles: opcode fetch M1 with refresh, memory read and write, I/O, internal
  cycles), so an instruction can stop and resume at any T-state as the 68000's programs do.
- **`exec.rs`** — the operations, with every flag, the undocumented bits 3 and 5 (from the result,
  from the operand for BIT and the block instructions, from MEMPTR for BIT n,(HL)), and MEMPTR.
- **`dasm.rs`** — the disassembler the Z80 window and the Z80 lane use.
- **`bus.rs`** — the bus trait.

The Mega Drive's side stays in `genesis/`: `genesis/z80bus.rs` implements the trait with the memory
map, the bank window and its arbitration below, and `genesis/z80.rs` keeps the bus request, reset
and bank state it holds now, driving the core.

The Z80 starts held in reset at power on, as now. Releasing reset starts it at 0 with IFF1, IFF2
and IM cleared and SP and AF at $FFFF. Asserting reset stops it at once and resets it on release.
While the 68000 holds the bus request, the Z80 finishes the machine cycle it is in and stops before
its next memory or I/O access; the grant (bit 8 of $A11100 read back as 0) follows from that, not
from a fixed delay.

### Its memory map

- **$0000-$1FFF** RAM, mirrored at **$2000-$3FFF**.
- **$4000-$5FFF** the YM2612: four registers repeating ($4000 address 0, $4001 data 0, $4002
  address 1, $4003 data 1); reads give the status.
- **$6000-$60FF** the bank register (a write shifts its bit 0 in, as now); reads $FF.
- **$7F00-$7F1F** the VDP ports as the 68000 sees them at $C00000-$C0001F, the PSG at $7F11.
  Reading the data port from the Z80 is as unusual as it sounds; it does what it does on the
  68000's side.
- **$8000-$FFFF** the bank window: the 68000's bus at bank × $8000 + (address − $8000). An access
  waits for the 68000 to finish its bus cycle, takes the bus, and stalls the 68000 until it is
  done. The cost on each side (the Z80's added wait states, the 68000's lost clocks) follows MAME's
  and BlastEm's measured behaviour where they agree and is an estimate otherwise, with the reason
  in `timing.rs`, as for the 68000's own waits. A window access to work RAM, the VDP or the Z80's
  own space does what the hardware is documented to do, and anything undocumented is an
  `unmapped` stop.
- Anything else reads $FF and is an `unmapped` access.

### Interrupts

The VDP asserts the Z80's INT at the start of vertical blank and holds it for 2,610 master clocks
(174 T-states, about three quarters of a line): BlastEm's measured re-entries fix it, MAME takes one
interrupt per INT whatever the handler, so it stays an estimate. A Z80 with interrupts disabled for the whole
line misses it. Mode 1 jumps to $38; modes 0 and 2 do what the Z80 does with the data bus the Mega
Drive leaves at $FF.

## The YM2612

`genesis/sound.rs` becomes `genesis/sound/`:

- **`mod.rs`** — `Sound`: the PSG and the YM2612, the mixing into the audio sample, `state_json()`,
  save and restore. The register decoding the lanes use now stays.
- **`ym/mod.rs`** — the chip: the registers, the write path (an address write and a data write
  per port, the data landing in the slot the hardware applies it at), the busy flag (set by a data
  write for the documented 32 internal cycles), the timers (A: 10 bits counted every sample; B:
  8 bits every 16 samples; load, enable, overflow flags, reset), the status read, CSM key-on at
  timer A overflow.
- **`ym/slot.rs`** — the operator pipeline: one slot per prescaled cycle in the chip's order;
  phase generator (F-number, block, detune from the documented table, multiple, PM from the LFO);
  envelope generator (attack, decay, sustain, release, the envelope clock once every third sample, the
  documented rate and increment tables, key scaling, SSG-EG's repeat, alternate, hold and invert);
  operator output from the log-sine and exponent tables with feedback and the eight algorithms;
  channel 3's per-operator frequencies.
- **`ym/lfo.rs`** — the LFO: its eight rates, AM depth by channel AMS, PM by FMS.
- **`ym/dac.rs`** — the DAC (register $2A, enabled by $2B bit 7, replacing channel 6), the 9-bit
  output, the ladder distortion of the multiplexed output, the per-channel L/R pan.
- **`psg.rs`** — the PSG: tone counters, volumes from the 2 dB attenuation table, the noise with
  Sega's 16-bit register (taps on bits 0 and 3, white or periodic, the rate from channel 2 or
  fixed), the latch and data byte protocol.

Output: at each 144-tick sample the YM2612's left and right and the PSG's average over the sample
(the PSG steps about 4.2 times per sample) are mixed into a 16-bit stereo sample, with the relative
levels MAME and BlastEm use where they agree (an estimate otherwise), and passed to the timeline as
`Machine::take_sample` does for the PlayStation. `SAMPLE_CYCLES` becomes 144.

## Lanes

- **Z80** — runs for each instruction (the disassembly, as the 68000's lane), with the bus request,
  grant, reset and bank writes it shows now, points for interrupts taken and runs for its waits on
  the 68000's bus.
- **YM** — register writes as now, plus points for key on and key off ("ch2 key on 1 2 3 4"),
  timer overflows, the DAC switching on and off, and runs while the busy flag is set.
- **PSG** — writes as now.
- **Audio** — the waveform from the audio log, the PlayStation's lane (`Lane::Audio`), after PSG.
- The 68000's **Wait** lane gains runs for the clocks the Z80's bank window takes from it.

## Breakpoints

Added to the Mega Drive's set, in the same string forms:

- `z80pc:0038` — a Z80 instruction at that address retires.
- `z80int` — the Z80 takes an interrupt.
- `z80bank` — the Z80 accesses the 68000's bus through its bank window (`z80bank:A00000-A0FFFF`
  for a range of 68000 addresses).
- `ymkey` — a YM2612 key on of any channel; `ymkey:N` channel N (1-6).
- `ymtimer` — timer A or B overflows; `ymtimer:A`, `ymtimer:B`.
- `z80step` — one-shot: the next Z80 instruction retires (the Z80 window's Step Z80 sets it).

The ones a menu offers (`z80int`, `z80bank`, `ymkey`, `ymtimer`) join the breakpoint menu.

## State JSON

- `z80` grows from the stub's fields to: `af`, `bc`, `de`, `hl`, `af2`, `bc2`, `de2`, `hl2`,
  `ix`, `iy`, `sp`, `pc`, `i`, `r`, `im`, `iff1`, `iff2`, `memptr`, `flags` (named), `halted`,
  `instr` (the instruction in progress, disassembled), `next`, `int` (the line), `wait` (what it
  waits for, if anything), and the stub's `busreq`, `reset`, `bank`, `granted`.
- `sound` (new): `ym` with `regs` (both ports), `addr`, `busy`, `timers` (A and B: load, counter,
  enabled, overflowed), `lfo` (on, rate), `ch3mode`, `dac` (on, value), and `channels`: six objects
  with `algorithm`, `feedback`, `pan`, `ams`, `fms`, `fnum`, `block`, `note` (name and Hz), and
  four `operators` with `key`, `phase` (attack, decay, sustain, release, off), `level` (attenuation),
  `tl`, `mul`, `dt`, `ssg`; `psg` with three tones (`period`, `hz`, `volume`) and `noise` (`mode`,
  `rate`, `volume`), `latch`.

## Debugger windows

The playground's desktop (master's window system) gets two windows for the Mega Drive, listed in
the Windows menu and saved in its layouts, as the PlayStation's GPU, GTE and SPU windows are:

- **Z80** (`web/panels/md-z80.js`): the registers and the flags, the alternate set, I, R, IM and
  the interrupt enables; the interrupt line and the bus state (running, waiting for the bus,
  stopped by the bus request, held in reset); a disassembly around the PC, read from the Z80's
  space, with the current instruction marked; a click on a line sets or clears a `z80pc`
  breakpoint; a **Step Z80** button. The memory window's `z80` space opens on a click on an
  address.
- **Sound** (`web/panels/md-sound.js`): a header with the YM2612's global state (LFO, timers with
  their counters, channel 3's mode, the DAC, busy) and the ▶ (visible range) and ▶| (cursor to
  frontier) buttons; six channel rows (algorithm as a small diagram, feedback, pan, note and Hz,
  AMS and FMS, and each operator's key, phase and a level bar); a DAC row; the PSG's three tones
  and noise (period, Hz, volume bar). Channels and operators that are silent are dimmed.

The VDP window stays as it is. The 68000's registers, memory, status, find, timeline and pad
windows are the shared ones.

## Audio, shared by every machine

`web/spu-view.js` hard-wires the PlayStation's 44,100 Hz and 768 cycles per sample, and the
selection playback lives in its panels. This moves to one shared module used by the PlayStation's
SPU window, the Mega Drive's Sound window, the timeline's selection and the VS Code Machine panel:

- each machine's description gives `"audio":{"cycles":N,"rate":R}` (the PlayStation 768 and
  44,100; the Mega Drive 144 and 53,267);
- playing a range, playing from the cursor, Shift+drag selection, ▶ once or looped with a
  playhead, ■, and WAV saving work for any machine with that entry;
- stepping makes no sound, as now.

The PlayStation's behaviour does not change.

## VS Code

- `Genesis` gets a `DESCRIPTION` like the PlayStation's: its status keys, scopes (68000, Status,
  VDP, Z80, YM2612, PSG, Pad), the breakpoint list, the views (`vdp`, `z80`, `sound`, `pad`,
  `timeline`), its memories and its audio entry. `Debugger.describe("genesis")` returns it.
- Step over: the description's `step` gains a form for machines that return through the stack:
  `{"call":"^(jsr|bsr)","returnAt":"cpu.retired.after","return":"^(rts|rtr|rte)","returnStack":"cpu.a.7"}` (Step Out runs to a `return:SP` breakpoint) runs to the address of the instruction after the
  call. The PlayStation's form stays.
- The adapter keeps the launch's `target` for `lanes` and the rest, instead of the description's
  `machine`, and `necro-dap --target genesis` reports a DAP error instead of crashing when a target
  has no description.
- The Machine panel shows the Mega Drive's VDP, Z80 and Sound views, the pad and the timeline, with
  the shared audio.

## Snapshots

The Z80 (mid-instruction, its master-clock remainder), the YM2612 (every slot's phase and envelope
state, the pipeline position, the LFO, the timers, the busy counter, the DAC, the output latch) and
the PSG (counters, outputs, the noise register) are saved and restored, so a run replayed from a
snapshot produces the same state and the same audio log.

## WASM API

Nothing new beyond `describe` accepting `"genesis"`: the memory spaces keep `z80`, the audio
calls already exist, and `input`, `lanes` and `spaces` take the target.

## Testing

1. **By hand.** Unit tests worked out from the documentation, so a failure points at one formula:
   - Z80: each instruction group's flags including bits 3 and 5, MEMPTR after the instructions that
     set it, the block instructions' repeat timing, interrupts in each mode, EI's delay, HALT, the
     bus request stopping it between machine cycles, save and restore mid-instruction.
   - YM2612: the phase increment for an F-number, block, detune and multiple; each envelope phase
     and rate, key scaling, SSG-EG's eight modes; the LFO's steps; the eight algorithms on known
     operator outputs; timers, overflow flags, the busy flag's length, CSM; the DAC and the ladder.
   - PSG: tone periods, the volume table, the noise sequences.
2. **Vectors and exercisers.** SingleStepTests' Z80 vectors, fetched by a script into `target/`,
   run as the 68000's are, every file required to pass, with any exception narrow, named and
   backed by the documentation and both references. The same script fetches zexdoc and zexall
   into `target/` (never committed); a test runs each under a tiny CP/M stub on the bare core
   (BDOS calls 2 and 9 at $0005 print, a jump to $0000 ends the run) and requires every check to
   report OK. They run in release builds, as the vectors do.
3. **MAME and BlastEm.** New `tests/vm/genesis` programs, compared with `compare.py --target
   genesis` on the build box: `z80_cpu.s` (the Z80 runs a test of its own and leaves its results
   in its RAM, which the 68000 copies to work RAM), `z80_bank.s` (the bank window and the 68000's
   stall), `z80_int.s` (the vertical blank interrupt's timing), `ym_timers.s` (timers, status,
   busy, read by the Z80 and the 68000). Known differences are pinned by RAM range, with the side
   the documentation backs.
4. **Audio.** `compare.py --wav` records MAME's output (and BlastEm's where it can) and correlates
   it with the audio log, as a report.
5. **Snapshots.** `genesis_snapshots` gains a case on a sound example: run, go back, replay, and
   require the same state and the same audio log.
6. **Web and VS Code.** The Z80 and Sound windows render, the Audio lane draws, the shared audio
   plays at each machine's rate, `describe("genesis")` drives the VS Code adapter's tests.
7. **Examples.** `examples/genesis/fm.s` (a short FM tune with the DAC, played by the 68000 writing
   the YM2612) joins the examples' frame hashes and the comparison, with `z80.s`, whose Z80 now
   runs and plays the PSG.

Done means `cargo test --workspace`, the release vectors (68000 and Z80) on the build box,
`node tools/web/run_tests.mjs`, the VS Code adapter's tests and the MAME and BlastEm comparison of
the new programs pass.

## Documentation

- `docs/reference/genesis.md` and the README's Mega Drive paragraph: the Z80 and the sound chips, what is emulated, the estimates, the windows.
- `tools/docs/data`: the YM2612 and PSG registers and the Z80's memory map, if not there already.
- The playground's and README's text saying the Mega Drive's Z80 and sound do not run goes.
