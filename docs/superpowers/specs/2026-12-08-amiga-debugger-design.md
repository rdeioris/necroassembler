# Amiga cycle debugger — design

Date: 2026-12-08.

## Goal

The playground's Debug button for the Commodore Amiga (target `amiga`), the third machine on the
debugger framework the Mega Drive generalises (`2026-12-08-genesis-debugger-design.md`, "Framework").
It shows what the A500 does on every 68000 clock: which bus cycle the 68000 is in and why it waits,
who owns every DMA slot, what the copper and the blitter do, when Paula and the CIAs raise
interrupts, and it draws the picture pixel by pixel and plays the sound. It steps forwards and
backwards by a clock or an instruction and jumps to any cycle.

The 68000 is the Mega Drive's bus-cycle-exact core, reused, not copied: it moves from
`crates/necro-vm/src/genesis/m68k/` to `crates/necro-vm/src/m68k/`, shared by both machines.

## Scope of the first milestone

The machine is an **A500 with OCS, PAL, 512 KB of chip RAM** and nothing else: no slow RAM, no fast
RAM. It matches the examples (PAL timing, 256 display lines, CIA timers on the 709,379 Hz E clock) and
MAME's `a500`.

In:

- The 68000, shared with the Mega Drive.
- The A500's bus: chip RAM, the ROM with the reset overlay, the custom registers, the CIAs, open bus.
- Agnus, slot-exact: the beam, every DMA slot (refresh, disk, audio, sprites, bitplanes, copper,
  blitter) and the 68000's contention for chip memory.
- The copper, and the blitter cycle by cycle, line mode and fill included.
- Denise per pixel: bitplanes, dual playfield, EHB, HAM, sprites, collisions, interlace, and writes
  that land mid-line.
- Paula's interrupts and its four audio channels, with sound output.
- Both 8520 CIAs.
- A joystick in port 2 and a mouse in port 1.

Out, each for a later milestone with its own spec:

- **Milestone 2:** the floppy drive (disk DMA, MFM, the drive's CIA lines), a boot ROM that starts a
  bootblock, and the public test suites (vAmigaTS, Amiga Test Kit), fetched at test time.
- **Milestone 3:** AROS's free ROM as an option. Its m68k build needs about 2 MB of chip RAM plus
  fast RAM and a 1 MB ROM split over two areas, so it needs a bigger machine configuration and a way
  to start the program under AROS.
- **No milestone yet:** the keyboard, the serial port, NTSC, ECS, slow and fast RAM, the A500's
  low-pass and LED audio filters.

## Legal ground rules

- Behaviour comes from public documentation: the *Amiga Hardware Reference Manual* (HRM), the 8520
  CIA data sheet, the MC68000 user's manual, and public write-ups of the chipset's timing. It is
  checked against vAmiga, MAME and FS-UAE as black boxes.
- No code is taken from any emulator (UAE/WinUAE/FS-UAE, vAmiga, MAME). They run only as outside
  programs in the tools image, never linked.
- No Kickstart ROM is used, shipped or fetched. The machine boots the project's own ROM (see "Boot").
- Third-party test data without a licence is fetched at test time and never committed (as
  SingleStepTests' 68000 vectors are). vAmigaTS states no licence; it comes in milestone 2 under this
  rule.

## Boot

- **One source.** `tests/emulator/support/amiga_boot.s`, the project's stand-in Kickstart that MAME
  already runs, is the debugger's ROM too. It maps at $FC0000 (256 KB, mirrored at $F80000), and at
  reset the overlay shows it at $000000.
- **What it does.** The 68000 reads SSP and PC through the overlay. The ROM clears OVL in CIA-A,
  switches off interrupts and DMA, loads the hunks of the `program.exe` it includes into chip RAM,
  applies the RELOC32 entries and calls the first hunk. All of it is 68000 code the debugger steps
  through.
- **User mode.** The ROM enters the program in user mode with its own user stack, as AmigaOS starts a
  program. A program that changes SR without going through an exception fails here as it would under
  AmigaOS. The ROM's entry changes for the MAME tests too; `tests/emulator/amiga/*.s` are checked
  against it.
- **Who assembles it.**
  - `Debugger.load("amiga", exe, listing, {})`: necro-wasm assembles the ROM's source (embedded with
    `include_str!`) for the `68000` target, giving it `program.exe` from memory.
  - Rust tests do the same through necro-vm's `necroassembler` dev-dependency.
  - The tools (MAME, vAmiga, FS-UAE) assemble it with the `necro` binary.

  All three get byte-identical ROMs, so every reference boots exactly as the debugger does.
- **Another ROM.** `Debugger.load("amiga", exe, listing, { rom })` takes a ROM image instead and
  ignores `exe`. It's the hook the AROS milestone uses. A ROM is 256 or 512 KB.

## Clock

One tick is one 68000 clock: the PAL master clock (28.37516 MHz) divided by 4, so 7.09379 MHz.
Timeline cycles are 68000 clocks, as on the Mega Drive.

| Unit | Ticks |
|---|---|
| colour clock (one DMA slot) | 2 |
| line (227 colour clocks) | 454 |
| frame (313 lines, non-interlaced) | 142,102 |
| low-res pixel / high-res pixel | 1 / ½ |
| CIA E clock | 10 |

Every constant lives in `crates/necro-vm/src/amiga/timing.rs`. A value no public document decides is
marked `ESTIMATE` in a comment that names the reference it follows (vAmiga).

## Structure

```
crates/necro-vm/src/amiga/
  mod.rs          Amiga: owns M68k and the chipset, ticks them, loads the ROM; Machine impl
  timing.rs       every clock and timing constant
  bus.rs          address decoding, overlay, open bus, contention; the CpuBus impl
  agnus/
    mod.rs        beam counters, the slot sequencer, DMACON
    bitplanes.rs  the fetch window and the fetch order
    sprites.rs    sprite DMA
    copper.rs     the copper
    blitter.rs    the blitter: area, fill, line
  denise.rs       shifters, playfields, sprites, collisions, colours, the frame buffer
  paula.rs        interrupts and the four audio channels
  cia.rs          the 8520 (used twice)
  input.rs        joystick and mouse
  hunks.rs        the hunks' load addresses, as the ROM computes them, for the source lines
  breakpoint.rs   breakpoint strings
  state.rs        the state JSON (the 68000's part from crate::m68k::state)
  lanes.rs        the Amiga's lanes, in display order
  debuggable.rs   impl Debuggable for Amiga
```

The 68000 is `crates/necro-vm/src/m68k/`, shared with the Mega Drive:

```
crates/necro-vm/src/m68k/
  mod.rs, bus.rs, disasm.rs, ea.rs, exceptions.rs, exec/, testbus.rs   the core, moved from genesis/m68k/
  causes.rs       every wait cause any bus gives the 68000 (the core's, the Mega Drive's, the
                  Amiga's), as named constants, so a wait can be saved as an index
  timing.rs       the 68000's own constants (BUS_CYCLE, DTACK_CLOCK, RESET_IDLE, RESET_LINE,
                  INTERRUPT_CLOCKS), out of genesis/timing.rs
  state.rs        the 68000's part of the state JSON, the same for both machines
```

`be16` and `set_be16`, the 68000's big-endian view of a `PagedMem`, are in `crate::mem` for both.

`PagedMem` stays little-endian inside. Amiga memories are bytes in address order, and the bus builds
68000 words big-endian from them, as the Mega Drive does.

## The 68000 on the A500's bus

`Amiga` implements the core's `CpuBus`:

| Area | Behaviour |
|---|---|
| $000000-$07FFFF chip RAM, mirrored to $1FFFFF | contended; the overlay maps the ROM at $000000 until OVL is cleared |
| $A00000-$BFFFFF CIAs | CIA-A on odd addresses (A12 low), CIA-B on even addresses (A13 low), registers $100 apart, decoded as on the A500 |
| $DFF000-$DFF1FF custom registers | contended, as chip RAM |
| $F80000-$FFFFFF ROM | 256 KB mirrored, or 512 KB; no waits |
| anything else | open bus |

- **Contention.** A 68000 access to chip RAM or a custom register needs a free colour clock for its
  data. While a DMA channel owns it, `access` answers `Wait` with the owner as the cause (`bitplane
  DMA`, `sprite DMA`, `copper`, `blitter`, `audio DMA`, `refresh`), each a constant of
  `crate::m68k::causes`, so the `wait` lane and the state name it. How a 68000 cycle lines up with
  even and odd colour clocks is an `ESTIMATE` settled against vAmiga.
- **No bus request.** The Amiga's DMA never takes the 68000's bus: `bus_requested()` is always false.
- **CIAs.** A CIA access is a synchronous (6800-style) cycle: it waits for the E clock's phase as the
  MC68000 manual's timing gives, shown as `E clock`.
- **Interrupt acknowledge.** Autovectored through VPA, with the same E-clock wait.
- **Open bus.** On the A500 nothing hangs: a read gives an undefined value (here, the last word on the
  bus) and the access is flagged on the `bus` lane. The optional `unmapped` breakpoint stops there.
- **Strobes.** Reading a write-only custom register, which can trigger it, and writing a read-only one
  are flagged on the `bus` lane.
- **`peek`.** Reads chip RAM, the ROM (through the overlay) and the custom registers' last written
  values with no side effects.

## Agnus

Agnus runs once per colour clock (every 2 ticks).

- **Beam.** Horizontal positions $00-$E2 and lines 0-312, with LOF and interlace's alternate
  312-line short frame. VPOSR (with the OCS PAL Agnus ID $00), VHPOSR and VPOSW as the HRM gives
  them. VERTB is raised at the start of line 0.
- **Slot owners.** Each colour clock has one owner, decided in the HRM's priority order:
  1. refresh, disk (idle in this milestone) and audio, at their fixed slots
  2. sprites, at their fixed slots
  3. bitplanes, in their fetch window
  4. the copper, on even colour clocks
  5. the blitter, on any free colour clock
  6. the 68000, on what is left.

  The fixed slots' positions follow the HRM's DMA time-slot chart and are checked against vAmiga.
- **Bitplane fetches.** DDFSTRT and DDFSTOP open and close the fetch window in fetch units: 8 colour
  clocks in low-res (up to 6 planes), 4 in high-res (up to 4 planes), each plane at its position in
  the unit as the HRM gives it. BPLxMOD is added after a line's last fetch. DIWSTRT's and DIWSTOP's
  vertical positions gate the fetches. Each word goes to Denise's BPLxDAT at the slot it was fetched
  in.
- **Sprite fetches.** On a sprite's first line its control words are fetched into SPRxPOS and
  SPRxCTL; then two data words a line until the vertical stop, which Agnus compares.
- **Audio fetches.** One word per channel per line, when Paula requests it.
- **The copper.**
  - Fetches its two instruction words on even colour clocks and runs MOVE, WAIT (beam against the
    masked position, with the blitter-finished bit) and SKIP.
  - The register it may MOVE to follows COPCON's danger bit with the OCS rules: never below $40;
    $40-$7F only with the danger bit set.
  - COPJMP1 and COPJMP2 restart it at COP1LC and COP2LC; it restarts from COP1LC at every vertical
    blank.
  - The delay between a WAIT being satisfied and the next fetch is an `ESTIMATE` against vAmiga.
- **The blitter.**
  - Word by word, each channel's cycle in the slot the HRM's cycle-sequence table gives for the
    enabled channels, idle cycles included (they are slots the 68000 can use).
  - Barrel shifts of A and B, first- and last-word masks, ascending and descending, inclusive and
    exclusive fill with FCI, line mode (octants, SING, texture through B).
  - BBUSY (with the documented delay before it reads set), BZERO, and the BLIT interrupt at the end.
  - BLTPRI: when clear, the blitter gives the 68000 a slot after the 68000 has waited for three
    colour clocks in a row; when set, it doesn't.
  - Chip RAM changes on the cycle where D writes.
- **The slot map.** Each colour clock's owner, as a small code, is written to the `slots` memory
  (227 × 313 bytes: one frame, overwritten frame after frame). The debugger draws it as a DMA map,
  and snapshots keep it.

## Denise

- **Pixels.** One low-res pixel per tick, two high-res pixels per tick.
- **Bitplanes.** BPLxDAT words arrive from Agnus. A write to BPL1DAT loads every plane into the
  shifters, delayed per playfield by BPLCON1's scroll. BPLCON0 gives high-res, the number of planes,
  HAM, dual playfield and interlace.
- **Colours.** 32 registers of 12 bits. Extra-half-brite with 6 planes and neither HAM nor dual
  playfield. HAM6. Dual playfield with BPLCON2's priorities and PF2PRI.
- **Window.** DIWSTRT and DIWSTOP gate the picture horizontally and vertically. Outside the window,
  and where no plane is fetched, the pixel is COLOR00.
- **Sprites.** Eight. Writing SPRxDATA arms a sprite and writing SPRxCTL disarms it. The horizontal
  start compares in low-res pixels. Attached pairs (odd sprite's attach bit) give 15 colours. Priority
  against the playfields comes from BPLCON2.
- **Collisions.** CLXCON chooses what collides; CLXDAT records it and is cleared when read.
- **Mid-line writes.** A write to a colour register, BPLCON0-2 or a sprite register, by the copper or
  the 68000, takes effect at the pixel where it lands.
- **Frame buffer.** One 12-bit colour per high-res pixel, in a `PagedMem`, served as the memory space
  `frame`. It covers every colour clock and line outside the horizontal and vertical blanking, four
  high-res pixels per colour clock and two rows per line: a non-interlaced line fills both rows, an
  interlaced field its own. Its origin and size are constants in `timing.rs` taken from the HRM's
  blanking positions.

## Paula

- **Interrupts.** INTENA and INTREQ with the set/clear bit (15) and the master enable (INTEN, bit 14);
  INTENAR and INTREQR read them. Levels:

  | Level | Sources |
  |---|---|
  | 1 | TBE, DSKBLK, SOFT |
  | 2 | PORTS (CIA-A) |
  | 3 | COPER, VERTB, BLIT |
  | 4 | AUD0-AUD3 |
  | 5 | RBF, DSKSYN |
  | 6 | EXTER (CIA-B) |

  `ipl()` gives the highest level requested and enabled. How long the 68000 takes to see a change is
  an `ESTIMATE` against vAmiga.
- **Audio.** Each channel runs the HRM's audio state machine. Its period counter counts colour clocks;
  it requests a DMA word from Agnus, or with DMA off takes words written to AUDxDAT (an interrupt per
  word). LEN and LC are reloaded and AUDx is raised at each block's start. Volume 0-64. ADKCON's
  attach bits let a channel modulate the next one's volume or period.
- **Output.** Channels 0 and 3 left, 1 and 2 right, each sample times its volume. `take_sample` gives
  a stereo sample every 161 ticks (44,061 Hz): the average level of each side over those ticks.
  `Debuggable::SAMPLE_CYCLES` is 161, so the session's audio log and the Audio lane's peaks follow
  it, and the Paula panel plays and saves the sound at 44,061 Hz through the audio path the
  PlayStation SPU added (`web/spu-view.js`'s `playSamples` and `wavOf`, given the rate). No low-pass
  or LED filter yet; the LED bit is shown in the state.

## The CIAs

One `Cia` type, used for CIA-A and CIA-B, clocked by the E clock.

- **Ports.** PRA and PRB with DDRA and DDRB.
- **Timers.** A and B: 16-bit counters with latches, one-shot or continuous, START, LOAD (force load),
  input from the E clock or CNT, and timer B counting A's underflows. The PB6 and PB7 toggle/pulse
  outputs are kept in the state, wired to nothing.
- **TOD.** The 8520's 24-bit binary counter with alarm: reading the high byte latches it until the low
  byte is read; writing the high byte stops it until the low byte is written. CIA-A's TOD counts the
  50 Hz tick (once a frame); CIA-B's counts horizontal sync.
- **ICR.** Reading returns and clears the requests; writing sets or clears mask bits. CIA-A drives
  level 2 (PORTS), CIA-B level 6 (EXTER).
- **SDR.** A register only: nothing shifts in, as there is no keyboard.
- **Wiring.**
  - CIA-A PRA: bit 0 OVL and bit 1 LED (outputs); bits 2-5 the disk lines, inactive; bit 6 port 1's
    fire (the left mouse button) and bit 7 port 2's fire.
  - CIA-B PRB: the drive's select, motor, side and step lines, recorded for milestone 2.

## Input

Through `Machine::input`, recorded on the timeline, so rewinding and running again replays it.

- **Port 2, a joystick** (input port 1): up, down, left, right and fire. The directions are encoded
  in JOY1DAT as the HRM gives; fire is CIA-A PRA bit 7.
- **Port 1, a mouse** (input port 0): movement deltas and the two buttons. Deltas step JOY0DAT's two
  8-bit counters, which wrap. The left button is CIA-A PRA bit 6. The right button is POTGOR bit 10,
  honouring POTGO's output-enable bits. The pot counters read 0.
- JOYTEST writes both ports' counters.

## Lanes

The Amiga's lanes (`amiga/lanes.rs`), in display order. Phase A used only the lanes that existed
before the Mega Drive merge (`68k`, `bus`, `wait`, `exception`, `IRQ`, `slots`, `line`, `Audio`,
`pad`); the others come with the debugger.

| Lane | Shows |
|---|---|
| `68k` | one run per instruction |
| `bus` | each bus cycle with address, value, open bus and strobe flags |
| `wait` | why the 68000 waits: the DMA owner, `E clock`, `colour clock` (the real cause, from `m68k::causes`) |
| `exception` | exceptions taken |
| `IRQ` | Paula's sources requested and cleared, the level on IPL |
| `slots` | each DMA colour clock's owner; the colour clocks the 68000 took or left free as one run per stretch ("CPU and free") |
| `copper` | each instruction: "MOVE COLOR00=0F00", "WAIT v=2C h=06", "SKIP v=40 h=00"; a run while a WAIT holds |
| `blitter` | each blit as a span from BLTSIZE to its last write: "ABCD lf=CA 2x3 asc", "line octant 6 x16" |
| `custom` | custom register writes by the 68000 or the copper, decoded ("DMACON set DMAEN BPLEN COPEN", "COLOR00 = 0F00 (copper)") |
| `line` | vertical blank, the display window's lines, the line number |
| `Paula` | the four channels' events: each block that starts, DMA on and off, direct-mode words |
| `Audio` | the sound itself: the min/max waveform the timeline draws from the audio log (as on the PlayStation); no events |
| `CIA-A`, `CIA-B` | timer underflows, TOD alarms, ICR reads, port and register writes |
| `pad` | joystick and mouse changes |

## Breakpoints

| String | Stops when |
|---|---|
| `pc:FC0010` | the instruction there retires (as on the Mega Drive and the PlayStation) |
| `read:00DFF006-00DFF007`, `write:...` | the 68000 reads or writes there |
| `irq:3` | the 68000 takes a level 3 interrupt |
| `int:VERTB` | Paula's source is requested (any name from the Paula table) |
| `custom:096` | a custom register is written, by the 68000 or the copper |
| `copper:012340` | the copper fetches an instruction there |
| `blit` | a blit starts |
| `line:44` | the beam reaches line 44 |
| `unmapped` | an access hits open bus (off by default) |

Nothing is always on. The Paula panel's checkboxes add `int:AUD0` to `int:AUD3`. A halt of the
68000 (a double bus fault) stops the run with an error, as on the Mega Drive.

## Snapshots

- The memories are chip RAM (512 KB), `frame` and `slots`. The ROM never changes, is not in
  `memories()` and is not saved.
- A snapshot every 100,000 ticks (about 14 ms); the events window and the search budget are the
  PlayStation's. They are the Amiga's own constants on `Debuggable`, tuned if replaying a frame is
  too slow in the browser.

## WASM API

As for the other machines (`crates/necro-wasm/src/debugger.rs`), with:

- `Debugger.load("amiga", exe, listing, {})`: necro-wasm assembles the ROM around `exe`
  (`necro_wasm::amiga_rom`); `{ rom }` boots that ROM instead and ignores `exe`. The listing must
  hold runtime addresses: `Debugger.listing`'s.
- `Debugger.listing(target, exe, listing)`: the listing with each address the one the CPU sees. For
  `amiga`, each entry's hunk (`section`, which `assemble()`'s listing entries now carry) and its
  address in it become the hunk's load address plus that address, as the ROM loads it
  (`Hunks::runtime`); entries outside the hunks are dropped. For `psx` and `genesis`, the listing
  as it is. The playground's session uses it for line breakpoints and for `load`.
- `memory(addr, len, space)`, `space` one of `Debugger.spaces("amiga")`:
  - `cpu`: the 68000's 24-bit space, as it sees it, overlay included, with no side effects
  - `chip`, `rom`
  - `custom`: the last value written to every register (512 bytes, big-endian), with no side effects
  - `frame` (800 × 572 little-endian 12-bit colours: the largest space, 915,200 bytes), `slots`
- `state()`: JSON with `machine: "amiga"`:
  - `cycle`, `frame` (frames begun), `scanline`, `pixel` (the beam in low-res pixels), and the
    session's `frontier` and `audiofull`
  - `cpu`: the 68000 exactly as on the Mega Drive (`crate::m68k::state`): registers, SR and its
    flags, IRD, IRC, `instr` (pc, text, file, line), `next`, `bus`, `wait`, `exception`; and
    `halted`
  - the beam: line, position, LOF
  - DMACON decoded, and the current slot's owner
  - the copper: PC, state, what it waits for
  - the blitter: registers decoded, progress, the channel it is on
  - Denise: BPLCON0-2, DIW, DDF, the colours, the sprites
  - Paula: INTENA and INTREQ decoded, the four channels
  - both CIAs: ports, timers, TOD, ICR
  - the overlay, the input, and `pad` (the joystick's buttons as a mask, what the playground's pad
    reads)
- `audio(from, to)` and `audio_peaks`: 44,061 Hz stereo, a sample every 161 cycles.
- `input(port, value)`: port 0 the mouse (bits 7-0 dx, 15-8 dy, 16 left, 17 right), port 1 the
  joystick (bit 0 up, 1 down, 2 left, 3 right, 4 fire).
- `Debugger.lanes("amiga")`, `Debugger.spaces("amiga")`. `Debugger.describe("amiga")` throws: the
  VS Code debugger is out of scope.

## Playground

- The Debug button is enabled for `amiga` (`web/app.js`'s `MACHINES.amiga`, the description
  `AMIGA` in `web/amiga-view.js`), and debugging opens the `amiga` mode of the docked playground
  (`web/desk/docks.js`): the editor and output on the left, the chipset panel in the centre, the
  CPU, Paula and pad panels on the right, the timeline, stop, memory and find panels at the bottom.
- **CPU panel** (`registers`). The 68000's sections (instruction, next, bus, wait, SR, the
  registers) come from `web/m68k-view.js`, which the Mega Drive's description uses too (its output
  unchanged); the Amiga adds a System section: Paula's INTENA and INTREQ by name and the IPL level,
  the CIAs' timers, ICR and mask, the overlay and LED, the joystick and the mouse, the beam.
- **Memory panel** with the spaces above.
- **Chipset panel** (`amiga-chipset`, in the centre, as the GPU and VDP panels are). Tabs:

  | Tab | Shows |
  |---|---|
  | Display | the frame buffer, with the beam's position marked; a click takes the mouse |
  | DMA | the slot map coloured by owner; hovering gives line, position and owner |
  | Copper | the list disassembled from COP1LC, the copper's PC marked |
  | Blitter | the registers decoded, the minterm as an expression, the blit's progress |
  | Bitplanes | the planes decoded in JS from chip RAM, with the current pointers and modulos |
  | Sprites | the eight sprites, decoded from their data |
  | Colours | the 32 registers |

- **Paula panel** (`amiga-paula`), following the debugger audio approach of the PlayStation's SPU
  panel: INTENA and INTREQ by name, the level and ADKCON; the four channels (DMA, state, LC, LEN,
  PER and its frequency, a volume bar, the output, PT and the words left), each with a strip of its
  block in chip RAM that opens a memory panel there; ▶ plays the timeline's selection (Shift+drag)
  or the visible range, ▶| from the cursor to the frontier, ■ stops, loop repeats, WAV saves, all
  at 44,061 Hz, with the playhead on the timeline; break on AUD0-AUD3 checkboxes. The timeline's
  Audio lane draws the waveform. Stepping makes no sound.
- **Input.**
  - The joystick: arrows and Z (fire), a gamepad or the on-screen pad, through the table-driven
    `web/pad.js` (`PADS.amiga`), sent to the description's `padPort` (1 on the Amiga; the other
    machines keep port 0).
  - The mouse: clicking the Display takes the pointer (pointer lock); Escape releases it. Running,
    its moves are summed and sent once per run chunk to port 0 (the timeline keeps one input per
    cycle and port), each delta at most ±127 with the rest carried to the next chunk; paused, the
    sum goes in at the cursor, as a pad press does.
- **Line breakpoints** use the listing's runtime addresses (`Debugger.listing`), so a line in any
  hunk breaks where the ROM loaded it.

## Testing

- **Rust unit tests**, written test-first per component: contention and the wait causes, the overlay,
  CIA E-clock waits, the beam counters, each slot's owner, bitplane and sprite fetches, the copper's
  instructions and danger rules, the blitter's cycle sequences, fill and lines, Denise's playfield
  modes, sprites and collisions, Paula's levels and audio state machine, the CIAs' timers, TOD and
  ICR, the joystick and mouse encodings.
- **The 68000** keeps passing SingleStepTests (`tests/m68k_vectors.rs`), unchanged.
- **Test programs** in `tests/vm/amiga/*.s`, written for this project, assembled with `-t amiga` and
  booted through the ROM. Each writes its results to a fixed block of chip RAM that a Rust test reads.
  The timing tests measure themselves with VHPOSR and the CIA timers, so the RAM they leave *is* the
  timing, and comparing RAM with a reference compares timing:
  - `cpu_contention.s` (68000 loops under 4, 5 and 6 bitplanes, copper and blitter)
  - `copper.s` (MOVE, WAIT, SKIP, danger, wake-up timing)
  - `blitter.s`, `blitter_fill.s`, `blitter_line.s` (results and BBUSY durations)
  - `denise.s`, `sprites.s` (known scenes, frame hashes, collisions)
  - `paula_irq.s`, `audio.s` (levels, the audio interrupt's timing, sample hashes)
  - `cia.s` (timers, TOD, ICR), `input.s`
- **Examples.** Every `examples/amiga/*.s` runs for a few frames with no error, and its frame
  buffer's hash is checked; `audio.s` also its samples' hash.
- **Snapshots.** `tests/amiga_snapshots.rs` with the generic harness: a seek gives the same
  `state_hash()` as a forward run, and stepping back over a frame matches the forward run at every
  step.
- **References.** `tools/vm/compare.py --target amiga`, on the build box, with the ROM built from the
  same executable for every emulator:
  - **vAmiga**, headless, built from a pinned tag in `tools/docker/Dockerfile`. It is the authority
    on chipset timing: the test programs' result RAM must match it.
  - **MAME** `a500`: the instruction trace (loops folded), chip RAM and the picture after N frames.
    Cycle differences are reported, not failed.
  - **FS-UAE**, built with its Lua shell: chip RAM and the picture, as the third opinion where vAmiga
    and MAME disagree.
  - Known differences go in a list per emulator, each with the reference that decides it.
  - The first reference task checks that vAmiga and FS-UAE can be run and scripted headless at their
    pinned versions. If one cannot, the task stops and reports back before the comparison is built
    around it.
- **Web.** `tools/web/run_tests.mjs` gets tests that load an Amiga example, run to a breakpoint, step
  back, check `state()` and `events()` (every event kind one the description knows), the audio
  log's rate, decode a bitplane, the copper list and the slot map in `amiga-view.js`, sum mouse
  moves per run chunk, and replay a recorded joystick press and mouse move. The PlayStation's and
  the Mega Drive's web tests keep passing, with the Mega Drive's CPU panel pinned unchanged.
- **Docs.** The README's Debugger section gains the Amiga, and the user-mode entry is noted in the
  Amiga reference data (`tools/docs/data`, rebuilt with `node tools/docs/build.mjs`).

## Order of work

1. **Before the merge (Phase A, done).** Only new files under `crates/necro-vm/src/amiga/`,
   `tests/vm/amiga/`, `crates/necro-vm/tests/amiga_*.rs` and the tools, plus `pub mod amiga;` in
   `lib.rs` and the boot ROM's user-mode entry. The Amiga used the core as `crate::genesis::m68k` and
   the lanes that already existed. The machine runs, is tested and boots every example from Rust
   tests.
2. **After the merge (Phase B).** Master, with the Mega Drive debugger and the docked playground, is
   merged in; Phase B may edit `genesis/**`, `trace.rs`'s lanes, the session, the WASM bindings and
   the web, keeping every Mega Drive and PlayStation test passing:
   1. Move `genesis/m68k/` to `crates/necro-vm/src/m68k/`, with the shared wait causes, the 68000's
      own constants, and its state JSON (the Mega Drive's pinned unchanged); the big-endian helpers
      are shared.
   2. The Amiga on the shared core: its real wait causes, `pc:` breakpoints on retire, a halt stops
      the run; then its lanes and their events.
   3. `impl Debuggable for Amiga`; `amiga` in the WASM `Debugger`, with `Debugger.listing`.
   4. `web/m68k-view.js` out of `md-view.js` and `web/amiga-view.js`; the `amiga` mode, the
      joystick's port and the mouse; the chipset and Paula panels; end-to-end web tests.
3. **The references and the final checks (Phase C).**
