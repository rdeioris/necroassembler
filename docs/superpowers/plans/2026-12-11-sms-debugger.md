# Master System and Game Gear debugger — Implementation Plan

> **For agentic workers:** implement task by task. Each task ends with its tests passing and a
> commit. A reviewer checks each task against this plan and the spec before the next starts.

**Goal:** the target `sms` in the playground's debugger and VS Code: the Master System (315-5124),
the Master System II (315-5246) and the Game Gear (315-5378), NTSC and PAL, Japanese and export,
the Sega mapper, a slot-exact VDP with mode 4 and the legacy modes, the PSG shared with the Mega
Drive, the YM2413 FM unit, pads and console buttons, sound heard and drawn as on the other machines.

**Architecture:** `crates/necro-vm/src/sms/` implements `Machine` and `Debuggable` around the
unchanged Z80 core (`z80/`) through a `Z80Bus` in `sms/bus.rs`. The sound chips live in
`crates/necro-vm/src/chips/` (the PSG moved from `genesis/sound/psg.rs`, the new YM2413), and hand a
stereo sample to the `Timeline` every 72 ticks. One tick is one Z80 T-state.

**Tech stack:** Rust (necro-vm, necro-wasm), plain ES modules (web/, editors/vscode/), Python
(tools/vm), MAME 0.276 and BlastEm 1.0 in the build box's `necro-tools` Docker image.

**Spec:** `docs/superpowers/specs/2026-12-11-sms-debugger-design.md` (binding). Background:
`2026-12-08-genesis-debugger-design.md`, `2026-12-10-genesis-z80-sound-design.md`,
`2026-12-08-psx-spu-design.md`, `2026-12-08-vscode-debugger-design.md`.

**Branch:** `claude/sms-debugger`, cut from `claude/megadrive-debugger-05705d` (not yet on master).
When that branch merges, this one rebases onto master; the web panels are written against the panel
API (`kind`, `mount`) that master's docked areas keep.

## Global Constraints

- Commits: high-level, human-readable messages; never a `Co-Authored-By` trailer.
- Never commit `media/`, `.superpowers/`, `target/` or `web/pkg/`; never `git add -f`. Do not push.
- Never run a bare `cargo fmt`; format only touched Rust files with
  `rustfmt --edition 2021 --config max_width=120,use_small_heuristics=Max <files>`, never on
  `lib.rs` or a parent `mod.rs` it would recurse from.
- `crates/necro-vm/src/z80/` is used unchanged. If a task finds it needs a change, that is its own
  commit with its own tests, and `z80_vectors` and `z80_zex` (release, on the build box) still pass.
- `genesis/` changes only where Task 1 moves the PSG; every Mega Drive test and hash stays.
- `psx/` does not change.
- Examples and test programs use necroassembler's own syntax (no GNU-as directives).
- Generated docs come from `tools/docs/data` via `node tools/docs/build.mjs`.
- Web tests: `node tools/web/run_tests.mjs`. VS Code adapter tests: `node tools/editors/test-debug.mjs`
  and `node tools/editors/test-panel.mjs`. compare.py tests: `python -I tools/vm/test_compare.py`.
- Build box: `ssh roberto@192.168.173.111`, its own working directory `~/necro-build-sms`; MAME and
  BlastEm run in the `necro-tools` image.
- No code from other emulators (MAME/ymfm, BlastEm, Emulicious, Meka, Genesis Plus GX, emu2413,
  Nuked-OPLL). Tables come from documented formulas or published hardware findings, with the
  source in a comment.
- No Sega ROM, third-party test ROM or `ym2413_instruments.bin` is committed.
- Timing values MAME and BlastEm cannot settle stay `ESTIMATE` with the reason in `sms/timing.rs`.
- Every component gets save/restore that replays bit-exactly, tested mid-operation.

---

## Phase A — shared changes

### Task 1: The PSG becomes a shared chip, with the Game Gear's stereo

**Files:** create `crates/necro-vm/src/chips/{mod.rs,sn76489.rs}` (moved from
`genesis/sound/psg.rs` with `git mv`, its tests with it); modify `lib.rs` (`pub mod chips;`),
`genesis/sound/mod.rs` (use `crate::chips::sn76489::Psg`).

- Add `stereo: u8` (port $06: bit n+4 tone/noise n left, bit n right), default $FF, always saved
  after the existing fields (snapshots are made and read by the same build, so the layout may
  grow; `state_hash` values that include it change only if a test pins one, which is then updated
  with the reason).
- Add `output_lr(&self) -> (i32, i32)` and `take_average_lr()` / `take_centred_lr()` next to the
  mono ones, giving each channel to its sides.
- Tests: stereo routing of each channel; $FF equals the mono output on both sides.
- **Done:** `cargo test -p necro-vm` passes; `genesis_examples` and `genesis_snapshots` hashes
  unchanged.

### Task 2: Line tables keyed by where the code comes from

**Files:** `crates/necro-vm/src/{lib.rs,session.rs}`, `psx/debuggable.rs`,
`genesis/debuggable.rs`, `crates/necro-wasm/src/debugger.rs`, `web/debugger.js`,
`editors/vscode/dap/session.mjs` (and whatever builds the listing there).

- `session::Line` gains `offset: u32` (the listing's offset in the output; WASM reads `offset`,
  which `assemble()` already sets).
- `Debuggable` gains `fn listing_key(l: &Line, k: u32) -> u32` (default `Self::line_key(l.address +
  k)`), used by `Session::new`; `line_key` stays for the PlayStation and the Mega Drive.
- The description gains an optional `"lineBreak":"rom"`: when present, the playground and the VS
  Code adapter make a source line's breakpoint `rom:` + hex of its listing `offset` instead of
  `pc:` + address. Absent, nothing changes.
- Tests: the session test with a machine whose `listing_key` uses the offset; the web and adapter
  tests for both forms.
- **Done:** all test suites pass with the PlayStation's and the Mega Drive's behaviour unchanged.

### Task 3: An audio rate per run

**Files:** `crates/necro-vm/src/session.rs` (nothing if the machine puts it in its state),
`web/audio.js`, its callers (`web/panels/psx-spu.js`, `md-sound.js`, `timeline.js`),
`editors/vscode/panel/*`.

- A machine's state may have `audiorate`; the shared audio's play, playhead and WAV use
  `state.audiorate ?? desc.audio.rate`. Tests in `tools/web/tests` for both.

### Task 4: One Z80 window for every machine

**Files:** `git mv web/panels/md-z80.js web/panels/z80.js`; `web/panels/index.js`, `web/md-view.js`
(or wherever the Mega Drive mounts it), the VS Code panel's mount list.

- The window takes `{ path, space, bank }` from its view: the state path of the Z80 (`z80`), the
  space to disassemble (`z80`), and an optional state path of the bank each line's code comes from
  (the Master System's `cpu.bank`). The Mega Drive passes its own and looks the same.
- **Done:** web and panel tests pass, the Mega Drive's Z80 window renders as before.

## Phase B — the machine

### Task 5: The machine's frame, options, timing and start

**Files:** create `crates/necro-vm/src/sms/{mod.rs,timing.rs,lanes.rs,options.rs}`; `lib.rs`
(`pub mod sms;`); `tests/emulator/support/sms_bios.s`; `crates/necro-vm/tests/sms_programs.rs`
with a first program `tests/vm/sms/start.s`; `trace.rs` (`Lane::Mapper`, `Lane::Fm`).

```rust
pub enum Model { Sms1, Sms2, Gg }
pub enum Video { Ntsc, Pal }
pub enum Region { Export, Japan }
pub struct Options { pub model: Model, pub video: Video, pub region: Region, pub fm: bool }
impl Options {
    pub fn from_header(rom: &[u8]) -> Options;            // the spec's table
    pub fn check(&self) -> Result<(), String>;           // no PAL or FM on the Game Gear
}
pub struct Sms { pub cpu: Z80, pub sys: System, pub opts: Options, pub breakpoints: Vec<Breakpoint>, ... }
impl Sms { pub fn new(rom: &[u8], opts: Options) -> Result<Sms, String>; }
```

- `timing.rs`: master clocks per tick (15), per pixel (10), pixels per line (342), lines per frame
  (262 / 313), T-states per frame, the sample (72), each with its source.
- `System` holds the ROM (plain, no mapper yet: `$0000-$BFFF` straight), the 8 KB RAM and its
  mirror, and implements `Z80Bus` in `bus.rs` (every access `Ready`). `Machine` ticks the Z80;
  `retired`, stops, save/restore, `memories()` (RAM for now).
- `sms_bios.s`: the stand-in BIOS (written for this project): sets up the VDP's registers, clears
  RAM, enables the cartridge through $3E and jumps to $0000 of the cartridge, leaving SP $DFF0. Its
  end state is what `Sms::new` starts in (registers, VDP registers, $3E, $3F, mapper); a comment in
  `mod.rs` lists that state, and Task 26 checks it against MAME.
- `sms_programs.rs`: assemble with `assemble_for("sms", path)`, run N frames, read the pass word
  from RAM ($C000, `PASS`), per model and video where a test asks.
- **Done:** `start.s` (registers, SP, RAM cleared) passes on every model.

### Task 6: The Sega mapper, cartridge RAM and memory control

**Files:** create `sms/mapper.rs`; modify `sms/bus.rs`; `tests/vm/sms/mapper.s`.

- The spec's memory map: the fixed first 1 KB, slots 0-2, banks modulo the power-of-two size,
  $FFFC (RAM at $8000 bank 0/1, at $C000, ROM write enable), registers written through to RAM,
  no mapper at 48 KB or less, port $3E disabling the cartridge, RAM, I/O (reads $FF, an `unmapped`
  happening). The Game Gear ignores $3E.
- The bank each fetched instruction came from is recorded (for the Z80 lane, the state and the
  line key): `fn source(&self, addr: u16) -> Source { Rom(offset), Ram(addr), CartRam(offset), None }`.
- Mapper writes are points on the `mapper` lane, decoded.
- Tests: unit tests for every row of the map; `mapper.s` (512 KB ROM: each bank's marker byte
  through each slot, cartridge RAM, mirrors).

### Task 7: The I/O ports, pads and console buttons

**Files:** create `sms/io.rs`; modify `sms/bus.rs`, `sms/mod.rs` (`Machine::input`);
`tests/vm/sms/ports.s`, `tests/vm/sms/pad.s`, `tests/vm/sms/pause.s`.

- The spec's port table per model (A7/A6/A0 decoding; the Game Gear's $00-$06 below $40), port
  $3F's TH/TR outputs read back (inverted on a Japanese console), the H latch on TH's rising edge
  (the VDP gets a `latch_h()` call; its counters land in Task 9), the pads' bits on $DC/$DD, Reset
  on $DD bit 4 (SMS1 only), Start on GG $00 bit 7, the GG's region and NTSC bits, the serial
  registers $01-$05 read back.
- `input(port, value)`: port 0 pad 1, port 1 pad 2 (bits 0 Up, 1 Down, 2 Left, 3 Right, 4 button 1,
  5 button 2), port 2 the console (bit 0 Pause / Start, bit 1 Reset). Pause pulls NMI on press.
- Pad changes, port $3F writes and pad reads are on the `pad` lane.
- Tests: units per port and model; `ports.s` (per model and region: the nationalisation check and
  the GG's $00), `pad.s`, `pause.s` (NMI taken at $0066, once per press).

### Task 8: The VDP's ports and registers

**Files:** create `sms/vdp/{mod.rs}`; modify `sms/bus.rs`; `tests/vm/sms/vdp_ports.s`.

- VRAM 16 KB, CRAM (32 bytes, or 64 on the Game Gear with the even-byte latch); the control port's
  two-byte latch, codes 0-3 (0 fills the buffer), the data port with the buffer and the address
  increment and wrap, the status read clearing the flags and the latch, the eleven registers
  decoded on the `VDP` lane ("reg 1 = E2h: display on, frame int on, 8x16 sprites").
- No timing yet: accesses take effect at once (Task 11 adds the slots).
- Tests: units per rule; `vdp_ports.s` (write and read back VRAM and CRAM, the latch cleared by a
  status read, code 0's prefetch, register writes, the GG's CRAM latch on `gg`).

### Task 9: The counters

**Files:** create `sms/vdp/counters.rs`; `tests/vm/sms/vdp_counters.s`.

- The VDP steps its pixel counter 1.5 pixels a tick (10 master clocks a pixel, a 15-clock
  remainder kept), lines of 342 pixels, frames of 262/313 lines. The V counter's sequences for
  192/224/240 lines NTSC and PAL, the 315-5124 always 192 (its other heights as documented), the H
  counter's $00-$93/$E9-$FF and the latch, from msvdp.txt; the `line` lane's runs (active,
  border, blanking with the line number).
- Tests: each sequence as a table (every line's V counter for each height and video); `vdp_counters.s`
  samples both counters at known cycles and checks them (NTSC and PAL, 192 and 224).

### Task 10: Interrupts

**Files:** modify `sms/vdp/mod.rs`, `sms/bus.rs` (`int()`, `nmi()`); `tests/vm/sms/vdp_int.s`.

- The frame interrupt (status bit 7, at the line after the active display), the line counter
  (register 10, loaded outside the active display, decremented on active lines and the next,
  underflow raising the line interrupt), INT = (frame pending and enabled) or (line pending and
  enabled), cleared by a status read (frame) and register 0's bit 4 clear / the status read (line,
  as documented). The pixel each is raised at: from msvdp.txt, ESTIMATE where it doesn't say,
  checked against MAME and BlastEm in Task 26.
- `IRQ` lane: raised, cleared, taken; the `Z80` lane gets points for INT and NMI taken.
- Tests: units; `vdp_int.s` measures with the V and H counters where each interrupt is taken,
  for a few register 10 values, NTSC and PAL.

### Task 11: Access slots and lost accesses

**Files:** create `sms/vdp/slots.rs`; modify `sms/vdp/mod.rs`; `tests/vm/sms/vdp_access.s`.

- A table per mode (mode 4, legacy), display on and off, of the 171 slots of a line (one per two
  pixels): name, pattern, sprite fetches, refresh, CPU. A data-port access is queued and served at
  the next CPU slot; one arriving while another is pending is lost as the spec says (writes don't
  land, a read returns the stale buffer), a `vdplost` happening. The table's sources and
  ESTIMATEs go in `timing.rs`.
- The `slots` lane: each slot and what it did, lost accesses marked.
- Tests: the table's CPU slot counts per mode against the documented figures; a lost write; a read
  too soon; `vdp_access.s` writes VRAM at spacings of 12 to 32 T-states in active display and in
  blanking, and reads back which landed (compared with BlastEm in Task 26).

### Task 12: Mode 4's background and the frame buffer

**Files:** create `sms/vdp/render.rs`; `tests/vm/sms/vdp_render.s` (background scenes).

- Frame buffer: a `PagedMem` of 342 x 313 x 2 bytes (colour index into a 12-bit RGB, kind:
  active, border, blank); `frame` space. Each pixel drawn when the beam reaches it: border in the
  backdrop colour, blanking dark, display off backdrop.
- The background from the slots' fetches: H scroll latched at the line's start, V scroll at the
  frame's start, the top-two-rows and right-eight-columns locks, the left column blank, flips,
  palette select, priority (kept per pixel for sprites), the 315-5124's name table mask,
  224/240-line name table layout.
- Tests: hand-built VRAM scenes per feature, checked pixel by pixel; `vdp_render.s` renders a scene
  and the test hashes the active area (MAME's picture in Task 26).

### Task 13: Mode 4's sprites

**Files:** modify `sms/vdp/render.rs`; extend `vdp_render.s`.

- Evaluation at the line before (64 entries, $D0 ends the list in 192-line mode, 8 per line, the
  overflow flag), 8x8 or 8x16, zoom (the 315-5124 zooms only the first four of a line), the early
  clock shift, collision, priority against the background.
- Tests: each rule on a hand-built SAT; the SMS1 zoom difference.

### Task 14: The legacy modes

**Files:** modify `sms/vdp/render.rs`, `slots.rs`; `tests/vm/sms/vdp_legacy.s`.

- Modes 0 (Graphic I), 1 (Text), 2 (Graphic II), 3 (Multicolor) with their tables and TMS sprites
  (4 per line, fifth sprite flag and number in status, magnify, early clock), and each model's fixed
  palette (from SMS Power's VDP notes; each entry's source in a comment).
- Tests: a scene per mode; the fifth-sprite status bits.

### Task 15: The Game Gear's picture

**Files:** modify `sms/vdp/{mod.rs,render.rs}`; `tests/vm/sms/gg.s`.

- 12-bit CRAM colours, the 160 x 144 window (outside it the LCD shows nothing: the frame buffer
  marks it `blank`), the GG's legacy-mode palette.
- Tests: units; `gg.s` (ports $00-$06, the CRAM latch, the window's edge pixels).

### Task 16: The YM2413's registers, instruments and phase

**Files:** create `chips/ym2413/{mod.rs,patches.rs,slot.rs}`.

- Registers $00-$07, $0E, $0F, $10-$38 per the spec; the address and data writes; `patches.rs`:
  the 15 instruments and the rhythm patches as 8-byte records (the published die findings, cited),
  and a test that writes them out in the 16 x 9 layout MAME's `ym2413_instruments.bin` uses and
  gives its CRC (6f582d01) — the file itself is never in the repository.
- Phase: F-number, block, multiple (with the YM2413's multiple table), vibrato from its LFO; the 18
  slots stepping one per 4 ticks in the chip's order.
- Tests: phase increments for known F-numbers and blocks; the slot order; the patch CRC.

### Task 17: The YM2413's envelope, operators and channels

**Files:** modify `chips/ym2413/slot.rs`, `mod.rs`.

- The envelope: damp at key on, attack, decay, sustain (percussive and sustained instruments),
  release, the sustain flag, key scale rate and level, the envelope's clock and its rate table
  (documented), tremolo; the operator: log-sine and exponent tables generated from the formulas,
  half-wave rectification, the modulator's feedback, the carrier's volume.
- Tests: each envelope phase's length for a few rates; one instrument's first samples against
  values worked out by hand from the formulas.

### Task 18: Rhythm mode, the output and save/restore

**Files:** modify `chips/ym2413/{mod.rs,slot.rs}`.

- Rhythm: channels 7-9 as bass drum, snare, tom, top cymbal and hi-hat with the shared phase bits
  and the noise generator; the DAC's time multiplexing over a sample, rhythm counted twice; the
  test register's documented effects. `Component` save/restore of every slot mid-sample.
- Tests: rhythm keys; the output's sum over a sample; save mid-sample, restore, same samples.

### Task 19: Sound on the console

**Files:** create `sms/sound.rs`; modify `sms/{mod.rs,bus.rs}`.

- The PSG on ports $40-$7F (writes), its stereo on GG $06; with `fm`, the YM2413 on $F0/$F1 and
  the audio control $F2 (bits 1-0 select, read back; taking priority over the $C0-$FF decoding as
  the spec says); every 72 ticks the mixed sample through `take_sample`, `samples_before`.
- The mix levels: ESTIMATE in `timing.rs` until Task 26 measures MAME's and BlastEm's.
- The `PSG` lane as on the Mega Drive; the `FM` lane: writes decoded, key on/off points, rhythm
  hits, a write that came too soon; `Lane::Audio`.
- Tests: units; `tests/vm/sms/fm.s` (the detection through $F2 on `fm` and not, instruments
  keyed, rhythm).

### Task 20: Breakpoints

**Files:** create `sms/breakpoint.rs`; modify `sms/mod.rs`.

- Every form in the spec: `pc`, `rom`, `read`, `write`, `in`, `out`, `int`, `nmi`, `vdpint:frame`,
  `vdpint:line`, `vdpreg`, `vdplost`, `mapper`, `mapper:N`, `fmkey`, `fmkey:N`, `fmkey:BD|SD|TOM|TCY|HH`,
  `unmapped`, `return:SP`, `step`. `Sms::new` starts with `unmapped` and `vdplost`.
- Tests: parsing each (and errors naming the first bad one); each hit on a small program.

### Task 21: The state, the spaces and the description

**Files:** create `sms/{state.rs,debuggable.rs}`.

- The spec's state JSON (with `options`, `audiorate`, `cpu.bank`, the source line of `retired`
  through the mapper); `Debuggable` for `Sms`: `TARGET = "sms"`, `CODE_STEP = 1`, `SAMPLE_CYCLES = 72`,
  the spaces (`cpu`, `rom`, `ram`, `cartram`, `vram`, `cram`, `frame`), `MEMORY_MAX` the frame
  buffer's size, `listing_key` (the ROM offset for cartridge code, $C000+ addresses for RAM code),
  `DESCRIPTION` with `lineBreak: "rom"`, the scopes, breakpoints, `step`, views, memories, `chunk`
  59,736 and `audio` 72 / 49,716.
- Tests: as `genesis/debuggable.rs`'s: every space, the description's shape and every offered
  breakpoint parsing.

### Task 22: Snapshots, examples and the programs on every model

**Files:** create `crates/necro-vm/tests/{sms_snapshots.rs,sms_examples.rs}`; extend
`sms_programs.rs`.

- The generic snapshot harness on an example per model and PAL; a sound example replaying to the
  same audio log.
- Every `examples/sms/*.s` runs 3 frames with no stop, its frame buffer's and audio log's hashes
  pinned (fixing any example that relied on something the hardware doesn't do, as the Amiga's were).
- **Done:** `cargo test --workspace` passes.

## Phase C — the debugger around it

### Task 23: WASM and the CLI

**Files:** `crates/necro-wasm/src/debugger.rs`, `crates/necro-vm/src/bin/necro-vm.rs`.

- `Debugger.load("sms", rom, listing, { model, video, region, fm })` (missing ones from the
  header; an impossible combination is an error), `lanes`, `spaces`, `describe("sms")`; `input`
  ports as in Task 7. `necro-vm --target sms [--model ...] [--frames N] [--wav F] [--trace]` for
  compare.py, as for the Mega Drive.

### Task 24: The playground

**Files:** create `web/sms-view.js`, `web/panels/sms-vdp.js`, `web/panels/sms-sound.js`; modify
`web/app.js` (Debug enabled for `sms`, the options in the Debug menu), `web/panels/index.js`,
`web/pad.js` (the two machines' tables, pad 2, the console buttons), `tools/web/tests`.

- The windows of the spec's "Playground" section, decoding VRAM and CRAM in JS from `memory()`.
- Tests: load an example, run to a breakpoint, step back, `state()`, `events()`; decode a name
  table and tiles; the Sound window and the Audio lane at the state's rate; a pad press replayed;
  the Z80 window on both machines.

### Task 25: VS Code

**Files:** `editors/vscode/package.json` (launch options), `editors/vscode/dap/*`,
`editors/vscode/panel/*`, `tools/editors/test-*.mjs`.

- `target: "sms"` with the options; the description drives scopes, breakpoints (`rom:`), stepping
  over `CALL`/`RST`, Step Out to `return:SP`; the Machine panel mounts VDP, Z80, Sound, pad and
  timeline.

### Task 26: compare.py --target sms

**Files:** `tools/vm/compare.py`, `tools/vm/sms_mame.lua`, `tools/vm/sms_blastem.txt`,
`tools/vm/test_compare.py`.

- Per options, MAME's `sms1`/`sms`/`sms1pal`/`smspal`/`smsj`/`gamegear`/`gamegeaj` with the
  stand-in BIOS installed under the driver's BIOS name (as `tools/emulator` installs its stand-ins),
  and for `smsj` the instrument file written from `patches.rs` (`necro-vm --dump-opll-patches`);
  BlastEm `-m sms`/`-m gg` where its debugger allows. Trace (loops folded), RAM, VRAM, CRAM,
  `--picture`, `--wav`, the start state after the stand-in BIOS.
- Run every `tests/vm/sms/*.s` and example on the box; settle the ESTIMATEs the references agree
  on, record the rest, fill `KNOWN_MAME_DIFFERENCES` / BlastEm's with the deciding reference.

### Task 27: Two new examples

**Files:** `examples/sms/fm.s` (a YM2413 tune with rhythm, detecting the unit through $F2),
`examples/sms/gamegear.s` (`.cartridge_region 6`: the window, 12-bit colours, stereo PSG).

- Both join the examples' hashes and the comparison.

### Task 28: Documentation

**Files:** `tools/docs/data` (the YM2413's registers and instruments, port $F2, the Game Gear's
ports, the VDP's counters), `docs/reference/sms.md` (generated), `README.md`, the playground's
help text.

- `node tools/docs/build.mjs`; what the debugger emulates, the options, the estimates left in
  `timing.rs`, the windows and breakpoints.
- **Done:** the spec's "Done" line holds on the build box.

---

## As built

Where the build parted from the tasks above (the spec carries the same notes):

- **Line keys (Task 2, 21).** `Debuggable::line_key(key)` stays static. The Master System computes
  each instruction's key in `state_json` (the ROM offset it was fetched from, or
  `RAM_KEY | address` for code in RAM) and passes it to the line lookup; `listing_key` keys a
  listing line by its offset below $C000 and by `RAM_KEY | address` at or above. The description
  gains `"lineBreakRomBelow":49152`, so a gutter line assembled at $C000 or above is a `pc:`
  breakpoint, a cartridge line `rom:` and its offset.
- **Instrument names (Task 16).** The application manual's numbering: 1 violin, 2 guitar, 3 piano,
  4 flute, ... 15 electric guitar (the spec's example said 4 was the guitar).
- **Option defaults (Task 5, 23, 25).** Each option left out comes from the header on its own,
  except that a Game Gear takes NTSC and no FM when they are left out (`Options::with_overrides`):
  a code 3 header asked for `model: "gg"` runs without the FM unit; `fm: true` with it is refused.
  The header is looked for at $7FF0, then $3FF0 and $1FF0 (small ROMs).
- **$F2 without the unit (Task 19, 263f531).** Never `unmapped`: an export console reads %10 in
  bits 1-0, a Japanese one port A ($FF with the I/O chip disabled), so the detection finds nothing
  and doesn't stop.
- **Breakpoints (Task 20).** `mapper:ctl` (the control register) joins `mapper:N`.
- **Examples (Task 22, 27).** Each runs 60 frames, not 3, on its header's machine and as long on
  every other model and on PAL; a Game Gear cartridge runs only on `gg`, and `fm.s` only on the
  Master Systems.
- **The line interrupt (Task 10, 26).** `LINE_COUNTER_PIXEL` is the line's start, settled by MAME
  and BlastEm agreeing (459c6a1); the other estimates stay in `timing.rs` with what each reference
  has.
- **The comparison (Task 26).** `python3 tools/vm/compare.py --target sms --necro
  target/release/necro --vm target/release/necro-vm [--model sms1|sms2|gg] [--video ntsc|pal]
  [--region export|japan] [--fm|--no-fm] [--frames N] [--picture] [--wav] [--keep DIR]
  [--no-blastem] PROGRAM.s`, in the tools image. MAME's `smsj` gets necro-vm's own instrument table
  (`necro-vm --dump-opll-patches`): the table's CRC (CD808AE9) differs from MAME's file's
  (6F582D01), so the instruments stay unverified. BlastEm runs NTSC only, for the trace and RAM,
  with no inputs.
- **Docs (Task 28).** `docs/reference/sms.md`'s Programming notes hold the debugger's sections.
