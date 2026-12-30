# Neo Geo target and debugger — Implementation Plan

> **For agentic workers:** implement task by task. Each task ends with its tests passing and a
> commit. A reviewer checks each task against this plan and the spec before the next starts.

**Goal:** the target `neogeo`: one source builds a whole cartridge (a `.neo` file, or split ROMs),
and the CLI, the playground's debugger and VS Code run it on an AES or a one-slot MVS, cycle by
cycle, with the 68000, the video chips, the Z80, the whole YM2610 and our own system ROM.

**Architecture:** `crates/necro-vm/src/neogeo/` implements `Machine` and `Debuggable` around the
shared `crate::m68k` (through a `CpuBus`) and `crate::z80` (through a `Z80Bus`). The FM core moves
from `genesis/sound/ym` to `chips/opn`, next to the new SSG and ADPCM chips. One tick is one 68000
clock (2 mclk). The assembler gains `platform/neogeo.rs`, on the sections the Amiga already uses.

**Tech stack:** Rust (necroassembler, necro-vm, necro-wasm, necro-cli), plain ES modules (web/,
editors/vscode/), Python (tools/vm), MAME 0.276 in the build box's `necro-tools` Docker image.

**Spec:** `docs/superpowers/specs/2026-12-30-neogeo-debugger-design.md` (binding; approved
2026-12-30). Background: `2026-12-08-genesis-debugger-design.md`,
`2026-12-10-genesis-z80-sound-design.md`, `2026-12-10-genesis-z80-source-design.md`,
`2026-12-11-sms-debugger-design.md`, `2026-12-08-psx-spu-design.md`.

**Branch:** `claude/neogeo-debugger-ea4cad`, on master 0a48d73.

## Global Constraints

- Commits: high-level, human-readable messages; never a `Co-Authored-By` trailer. Push or merge
  only when the user asks.
- Never commit `media/`, `.superpowers/`, `target/`, `web/pkg/` or `web/roms/`; never `git add -f`;
  no bare `git stash`.
- Never run a bare `cargo fmt`; format only touched Rust files with
  `rustfmt --edition 2021 --config max_width=120,use_small_heuristics=Max <files>`, never on
  `lib.rs` or a parent `mod.rs` it would recurse from.
- No code from other emulators (MAME, ymfm, Geolith, FinalBurn Neo, ngdevkit's system ROM). They run
  only as black boxes. Tables come from documents or formulas, the source in a comment.
- No commercial ROM or firmware, SNK's security code included, is committed or fetched. Downloading
  anything (Geolith, jgrf) needs the user's OK first, naming the file, source and size.
- A timing or level no document gives is an `ESTIMATE` in `neogeo/timing.rs`, with its reason.
- `crate::m68k` changes only by new causes after the last one; `crate::z80` doesn't change. If a
  task finds either needs more, that is its own commit with its own tests, and `m68k_vectors`,
  `z80_vectors` and `z80_zex` (release, on the build box) still pass.
- Every other machine's pictures, audio logs, state JSON and snapshot bytes stay as they are.
- Every component gets save/restore that replays bit-exactly, tested mid-operation.
- Examples and test programs use necroassembler's own syntax.
- Generated docs come from `tools/docs/data` via `node tools/docs/build.mjs`.
- **The suites** each stage ends with: `cargo test --workspace`; `node tools/web/run_tests.mjs`;
  `node tools/editors/test.mjs`, `test-debug.mjs`, `test-panel.mjs`;
  `python -I tools/vm/test_compare.py`; on the build box, `cargo test --release -p necro-vm`.
- Build box: `ssh roberto@192.168.173.111`, in `~/necro-build-neogeo`; MAME in `necro-tools`.
- Runs longer than two minutes go in the background.

---

## Stage 1 — the FM core and the assembler

### Task 1: A baseline, and the Mega Drive pinned

**Files:** create `crates/necro-vm/tests/genesis_pins.rs`.

- Run every suite as it stands and record the results in the notes; anything failing already is
  reported, not fixed.
- Pin, from today's code: for `fm.s`, `audio.s`, `z80.s` and `tests/vm/genesis/ym_timers.s`, the
  FNV-1a hashes of the audio log, the state JSON and a whole snapshot, at three cycles, one of them
  mid-sample. (`genesis_examples` pins pictures only.)
- **Done:** the pins pass on the unchanged code.

### Task 2: The FM core becomes a shared chip

**Files:** `git mv crates/necro-vm/src/genesis/sound/ym/{mod,slot,lfo,tables}.rs
crates/necro-vm/src/chips/opn/`; `ym/dac.rs` goes to `genesis/sound/dac.rs`; modify `chips/mod.rs`,
`genesis/sound/mod.rs`, `genesis/{timing,state,debuggable}.rs` as their paths need.

```rust
/// What differs between the chips the core is in. Not saved: the owner gives it.
pub struct Config {
    pub ticks_per_slot: u8,     // 6 on the Mega Drive, 9 on the Neo Geo
    pub busy_after_address: u16, // ticks; 0 on the YM2612
    pub busy_after_data: u16,
    pub pan_power_on: u8,
    pub channels: u8,           // the channels fitted, a bit each: 0b111111, or 0b110110
}
pub struct Opn { /* today's Ym2612, its fields unchanged */ }
```

- `PRESCALER`, `SAMPLE_TICKS` and `BUSY_TICKS` move to the owner's `Config`. A channel not fitted
  gives no output; its slot still takes its time.
- **Done:** Task 1's pins, `genesis_examples`, `genesis_programs` and `genesis_snapshots` pass with
  no expected value changed.

### Task 3: A second CPU in one source: `.z80 "file"`

**Files:** `crates/necroassembler/src/{asm.rs,parse.rs,platform/mod.rs,platform/genesis.rs}`,
`crates/necro-cli/src/main.rs`, `crates/necro-wasm/src/lib.rs`, `crates/necro-py/src/lib.rs`;
`examples/genesis/{z80.s,z80_sound.s}`; `tools/web/examples.mjs`.

- As the Z80 source design's "The directive" and "The listing": the include path with the Z80's
  dialect and mnemonics; two internal statements switch the `Ctx`'s CPU (and byte order) and open and
  close the logical block; one symbol table; errors at the file's own lines.
- `Platform` gains `fn z80_code(&self) -> Option<Z80Code>` (`None` by default): the default address,
  the size limit and its message. The Mega Drive's: $0000, 8192. The optional second argument, an
  address, is the Neo Geo's (Task 5); the Mega Drive refuses it.
- `ListingEntry` gains `cpu: Option<&'static str>`; the WASM entry gains `cpu`, the CLI's listing
  marks the address `z80:`. The Python tuples don't change.
- The debuggers' line tables skip entries with a `cpu`: `Session::new`'s caller in
  `necro-wasm/src/debugger.rs`, `lineBreakpoints` in `web/debugger.js`, `dap/session.mjs`. The
  playground's cycle column must not count a `.z80` line as 68000 code.
- `examples.mjs` copies a file another example reads with `.z80` along with it, and doesn't list it as
  an example of its own; the tests that run every example skip it too.
- Tests: the source design's list 1 (bytes, labels both ways, listing, each error); `z80.s` in two
  files gives the bytes it gives today (their hash pinned first).
- **Done:** the Mega Drive's pins still pass; the playground opens the example with its second file.

### Task 4: The target and its sections

**Files:** create `crates/necroassembler/src/platform/neogeo.rs`; modify `platform/mod.rs`,
`asm.rs`; `crates/necroassembler/src/cpu/m68k.rs` only if refusing an instruction needs it.

- Names `neogeo`, `aes`, `mvs`, `ng`. The predefined symbols: the wiki's register names, the system
  ROM's documented calls and variables, each group's source in a comment.
- `.prom [n]`, `.srom`, `.mrom`, `.vrom`, `.crom` through `enter_section`, which gains the new
  section's start address (0, or $200000 for `.prom n` with n ≥ 1). Going back to a section continues
  it. Errors: `.prom` past 1 MB in a bank, a bank skipped, `n` too large, an instruction outside P
  (naming the section), `.org` going back.
- **Non-relocatable sections.** `assemble_source` calls `package` for any platform that made
  sections, relocatable or not. Today only a relocatable one gets there, and the bytes would be lost.
- **What the listing's offsets index.** The `.neo` file swaps P's bytes and mixes C's, so a line's
  bytes aren't in one piece there. `Output` gains `image: Option<Vec<u8>>`: the ROMs in program order,
  P first (each bank at n MB), then S, M, V, C. For this target the listing's offsets are into it, so a
  P line's offset is its P ROM offset, which `rom:OFFSET` wants. `None` means `bytes`, as on every
  other target. The CLI's and playground's listings read `image` when it is there.
- Tests: mixed sections, labels across them, banks at $200000, `.logical` for code run from RAM,
  every error; the Amiga's tests unchanged.

### Task 5: The header, the `.neo` file and the split files

**Files:** `platform/{mod.rs,neogeo.rs}`, `crates/necro-cli/src/main.rs`.

- `.cartridge` and every `.cartridge_*` directive of the spec; missing entries jump to the header's
  `rts`. `.cartridge_security "file"` checks the file's length and puts it at an even address, with
  its pointer at $182.
- The file: the 4 KB header, then the areas as the spec orders them. Padding to a power of two, at
  least 512 KB for P, 128 KB for S and M, 512 KB for V, 1 MB for C; P with banks is whole
  megabytes. An empty V stays empty. A program without `.srom` gets the fix font.
- **The fix font:** made from `chips/font.rs`'s glyphs. The two crates don't depend on each other, so
  the tiles are committed in the assembler (`platform/neogeo_font.bin`) and a necro-vm test checks they
  are what `font.rs` gives.
- `.z80 "file"[, address]` in `.mrom`, by the spec's address rule.
- `Platform::split(&self, bytes: &[u8]) -> Vec<(String, Vec<u8>)>`, empty by default; `necro --split
  DIR`, an error on a target that gives none.
- Tests: the header byte by byte; a `.neo` parsed back; P's swap and C's interleave on known bytes;
  the split files joined again giving the `.neo`'s areas; each `.cartridge_*` error.

### Task 6: Tiles

**Files:** `crates/necroassembler/src/image.rs`, `platform/neogeo.rs`.

- 16 x 16 sprite tiles (four 8 x 8 blocks in the chip's order, its planes split between C1 and C2)
  and 8 x 8 fix tiles (its column order), from the wiki's Sprite graphics format and Fix graphics
  format pages.
- An image whose size isn't a multiple of the tile's, with more than 16 colours, or used in the wrong
  section, is an error.
- Tests: a tile of each format with every pixel different from its neighbours, its bytes worked out
  by hand from the pages.

### Task 7: ADPCM

**Files:** create `crates/necroassembler/src/adpcm.rs`; modify `lib.rs`, `platform/neogeo.rs`.

- A WAV reader (PCM, 16 bits, mono; anything else is an error saying what it found); the two encoders
  with their decoders, from the spec's tables; padding, the 256-byte start and the 1 MB rule.
- The rate warning for ADPCM-A at the model's 18.5 kHz (within 1%).
- Tests: each step table entry against its formula; encode then decode a sine, a square and silence
  within the codec's error; the 1 MB move; the errors.
- **Stage 1 done:** the suites pass; a source with all five ROMs builds, and its P and M start in
  MAME's `aes` far enough to run (by hand, with the probe's method, until Task 26).

## Stage 2 — the 68000's side

### Task 8: The machine, its cartridge and options

**Files:** create `crates/necro-vm/src/neogeo/{mod.rs,cart.rs,timing.rs,lanes.rs,options.rs}`;
modify `lib.rs`, `trace.rs`.

```rust
pub enum Model { Aes, Mvs }
pub enum Region { Japan, Us, Europe }
pub struct Roms { pub system: Option<Vec<u8>>, pub sm1: Option<Vec<u8>>, pub sfix: Option<Vec<u8>>, pub lo: Option<Vec<u8>> }
pub struct Options { pub model: Model, pub region: Region, pub dips: Option<u8> }
impl NeoGeo { pub fn new(neo: &[u8], opts: Options, roms: Roms) -> Result<NeoGeo, String>; }
```

- `cart.rs`: the `.neo` file's header and areas, P put back in program order, V2 or V1 shared, each
  size checked against the file's; ROMs in `Arc`s that snapshots don't copy. Errors name what is
  wrong (not a `.neo`, truncated, no Neo Geo header, no `USER`).
- `timing.rs`: the spec's clock table with its sources. `Machine::tick` in the spec's order: the
  video, the YM2610, the Z80, the 68000 (the first three empty for now).
- New `Lane`s for what the spec's table names and `trace.rs` lacks (`video`, `sprites`, `Z80 bus`,
  `sound cmd`, `ADPCM`, `system`); the rest are shared.
- `dips` with `aes`, and a real ROM of a wrong size, are errors.
- Tests: the loader on built and on damaged files; the options.

### Task 9: The bus, the system latch and interrupts

**Files:** create `neogeo/{bus.rs,latch.rs}`; modify `m68k/causes.rs`; `tests/vm/neogeo/{map,waits,irq}.s`;
`crates/necro-vm/tests/neogeo_programs.rs`.

- The memory map with its mirrors, the byte lanes, the open bus, `unmapped`; P2's bank register; waits
  with the three new causes, after the last in `CAUSES`.
- The latch: sixteen addresses, each one switch; the vectors, palette bank, backup RAM lock, card
  switches and board ROMs read from it.
- The three interrupts, raised by a simple line counter until Task 13; `REG_IRQACK`; autovectors.
- `neogeo_programs.rs`: assembles with `assemble_for("neogeo", path)`, runs N frames, reads the pass
  bytes from work RAM, per model. Until Task 11 it starts at `USER` directly.
- Tests: units for each row of the map and each latch bit; the three programs.

### Task 10: The pads and the registers around them

**Files:** create `neogeo/io.rs`; `tests/vm/neogeo/pads.s` (added to the spec's list).

- $300000, $340000, $380000 and the outputs, active low, per model. `input(port, value)`: port 0 pad 1,
  port 1 pad 2 (bits 0-7 up, down, left, right, A, B, C, D; 8 start, 9 select), port 2 the cabinet
  (coins 1-4, service, test; MVS only).
- The `pad` lane: changes and reads. The MVS's own registers read their idle values until stage 5.

### Task 11: Our system ROM

**Files:** create `tests/emulator/support/{neogeo_system.s,neogeo_sound.s}`,
`neogeo/system/{mod.rs,system.bin,sound.bin}`, `neogeo/{breakpoint.rs,state.rs,debuggable.rs}`;
modify `crates/necro-vm/src/bin/necro-vm.rs`; `tests/vm/neogeo/bios_calls.s`.

- `neogeo_system.s` from the wiki's pages on each call: the start for both models, and the spec's
  calls at their documented addresses, the left-out ones returning at once. Only what `REG_STATUS_B`
  says separates the models: one file serves both.
- A test builds both sources and compares them with the committed files; a comment says how to
  rebuild them.
- `bios_calls.s` calls each and checks the variables it leaves, from the wiki.
- `bios:NAME`'s table of names and addresses is made here, for the breakpoint and the trace.
- `necro-vm --target neogeo [--model] [--region] [--frames N]` runs a `.neo` and prints its state, over
  a first `Debuggable` (spaces `cpu`, `rom`, `ram`; `unmapped`, `pc`, `step`) that Task 25 completes.
- **Stage 2 done:** the suites pass; a program starts through our system ROM on both models, runs, and
  reads the pads.

## Stage 3 — the video chips

### Task 12: VRAM, its registers and palettes

**Files:** create `neogeo/lspc/mod.rs`; modify `bus.rs`; `tests/vm/neogeo/{vram,palette}.s`.

- The address, data and modulo registers with their buffer and mirrors; each write decoded on the
  `video` lane ("VRAM $8201 = ..., sprite 1 Y"); palette writes in both banks, those in active display
  marked.
- Accesses are served at once here; Task 14 gives them their slots.

### Task 13: The beam, the raster counter and the timer

**Files:** modify `lspc/mod.rs`; `tests/vm/neogeo/{raster,timer,autoanim}.s`.

- A pixel every 2 ticks, 384 a line, 264 lines; $3C0006's two directions; the vertical blank at
  raster $1F0 (ESTIMATE); the 32-bit timer with its three reloads; the auto-animation counter; the
  `line` and `IRQ` lanes.
- Tests: the raster counter of every line of a frame; the timer's period and each reload; the
  programs measure both from the 68000.

### Task 14: The line's slots

**Files:** create `lspc/slots.rs`; modify `lspc/mod.rs`; extend `vram.s`.

- The Rendering logic page's slot tables, fast and slow VRAM, each unsettled slot an ESTIMATE naming
  what the page leaves open. A 68000 access waits for its slot; one that comes too soon as the spec
  says, recorded as the event Task 25's `vramfast` stops at.
- The `slots` lane.
- Tests: the slots of a line add up to 1,536 mclk in each VRAM; the documented 16 and 12 clocks are
  enough, and less isn't; the page's own worked figures.

### Task 15: Sprites

**Files:** create `lspc/{sprites.rs,render.rs}`, `neogeo/system/shrink.rs`;
`tests/vm/neogeo/{sprites,chain,shrink,limit}.s`.

- Line N-2's parse into the active lists (written to VRAM), line N-1's fetches into the two line
  buffers, the 96 limit and the `sprites` lane.
- Position and wrap, heights 0-33, chains, flips, both shrinkings, auto-animation.
- `shrink.rs` makes the 64 KB table by the spec's rule; its test has the wiki's $1B example. The 16
  horizontal patterns come from the wiki's Sprite shrinking page; the comment gives the page and says
  it credits MAME.
- Tests: hand-built scenes for each rule, checked pixel by pixel; the 96th and 97th sprite; a write
  in line N showing on the line the pipeline allows.

### Task 16: The fix layer and the picture

**Files:** modify `lspc/render.rs`; `tests/vm/neogeo/fix.s`.

- The fix map read as the beam goes, from the cartridge's or the board's tiles; priorities, the
  backdrop, the colour's shared dark bit, shadow; the 384 x 264 x 4 `PagedMem`.
- Tests: units per rule; each program's picture hashed, after being looked at.

### Task 17: Speed, measured early

**Files:** none planned; `neogeo/` where the profile points.

- Time a frame of a full scene (381 sprites, 96 on each line) in release and in WASM, next to the
  Mega Drive's `sprites.s`. The target is a one-second seek within twice the Mega Drive's; the
  numbers go in the notes. If it misses, skip work whose result can't be seen before anything else,
  with the state unchanged. The YM2610 is measured again in Task 22.
- **Stage 3 done:** the suites pass, and every video program draws on both models.

## Stage 4 — the Z80 and the YM2610

### Task 18: The Z80, its windows and the commands

**Files:** create `neogeo/z80bus.rs`; `tests/vm/neogeo/{z80_banks,sound_cmd}.s` and their Z80 files.

- The map, the four windows, the ports by low byte, NMI with its enable, the command and reply
  latches; reset with the machine; a T-state every 3 ticks. The `Z80`, `Z80 bus` and `sound cmd`
  lanes.
- Tests: each window's bank and mask; the port decode; a command arriving with NMI off, then on; a
  round trip timed from the 68000's write to the reply.

### Task 19: The SSG

**Files:** create `chips/ssg.rs`; `tests/vm/neogeo/ssg.s`.

- Three tones, the 17-bit noise, all sixteen envelope shapes, 3 dB steps, the mixer; no audio-file
  output from the I/O ports. Period 0 counts as 1.
- Tests: each period in input clocks, each shape as a table, the noise's length, save mid-period.

### Task 20: ADPCM-A and ADPCM-B

**Files:** create `chips/{adpcm_a.rs,adpcm_b.rs}`; `tests/vm/neogeo/{adpcm_a,adpcm_b}.s`.

- As the spec, with each V ROM read given back to the machine for the `ADPCM` lane. The ADPCM-A
  accumulator wraps until Task 27's comparison says otherwise.
- Tests: decoding what Task 7 encodes gives its own decoder's samples exactly; start, stop, repeat;
  end flags and their mask; Delta-N's rate; volumes and pans; save mid-nibble.

### Task 21: The YM2610

**Files:** create `neogeo/ym2610.rs`; modify `neogeo/{mod.rs,z80bus.rs}`; `tests/vm/neogeo/{fm,ym_timers}.s`.

- `chips/opn` with 9 ticks a slot and channels 1, 2, 4 and 5 (from 0) fitted; the register map of both
  ports; the status; the timers' interrupt; the busy times (17 and 83 of its clocks) and writes that come
  too soon.
- The mix into the audio log, one stereo sample every 216 ticks; levels ESTIMATE until Task 27.
- The `YM2610` and `Audio` lanes.
- Tests: registers to their parts; key codes 0, 3, 4 and 7 play nothing; the timers at the wiki's rate;
  a sample every 216 ticks from cycle 0.

### Task 22: Sound replayed, and speed again

**Files:** create `crates/necro-vm/tests/neogeo_snapshots.rs`; whatever Task 17's measure points to.

- On both models, a seek gives the same machine as a forward run, and stepping back over a frame
  visits the same instructions as forwards (the shared harness, `tests/common/snapshots.rs`).
- A program playing every kind of channel: a replay from a snapshot in mid-sample gives the same
  audio log and state.
- Task 17's measure again, with sound.
- **Stage 4 done:** the suites pass, and the sound programs pass on both models.

## Stage 5 — the MVS and the card

### Task 23: Coins, DIPs, backup RAM, the clock and the watchdog

**Files:** modify `neogeo/io.rs`, `bus.rs`, `neogeo_system.s`; `tests/vm/neogeo/{mvs_io,watchdog}.s`.

- The coins and service button through our system ROM to `COIN_SOUND` and the credit calls; the DIPs; the
  backup RAM and its lock; the uPD4990A's serial commands behind `READ_CALENDAR` and `SETUP_CALENDAR`. Its
  time starts at a fixed date and counts the machine's ticks, so a replay is exact.
- The watchdog, on both models: the event is recorded here, its breakpoint is Task 25's.
- Tests: units for the clock chip's commands and dates (month and leap year ends); the programs.

### Task 24: The memory card

**Files:** create `neogeo/card.rs`; modify `neogeo_system.s`; `tests/vm/neogeo/card.s`.

- A 2 KB card on the low byte, 2 waits, the locks, bank and "inserted" lines; `CARD` and `CARD_ERROR`.
  Inserting, removing and loading a card are inputs on the timeline, so a replay has them.
- Our card layout is our own and the reference says so.
- **Stage 5 done:** the suites pass, every program of the spec's list passing on the models it is for.

## Stage 6 — the debugger around it

### Task 25: Breakpoints, state, spaces, WASM and the CLI

**Files:** complete `neogeo/{breakpoint.rs,state.rs,debuggable.rs}`; modify
`crates/necro-wasm/src/debugger.rs`, `crates/necro-vm/src/bin/necro-vm.rs`, `web/debugger.js`,
`editors/vscode/dap/session.mjs`.

- Every breakpoint form of the spec; `unmapped`, `vramfast` and `watchdog` start on.
- The spec's state JSON and spaces; the `DESCRIPTION`; `listing_key` as the Master System's: the P
  offset, or the address with the RAM bit.
- **Lines that run from RAM.** The Master System's `lineBreakRomBelow` can't say this map, whose RAM
  ($100000) is below its bank window ($200000). The description may give `"lineBreakRam":
  [1048576, 2097152]` instead: a line assembled in that range is `pc:`, any other `rom:`.
- `Debugger.load("neogeo", neo, listing, { model, region, dips, roms })`; `necro-vm --target neogeo
  [--model] [--region] [--dips] [--roms DIR] [--frames N] [--input ...] [--wav F] [--trace]`.
- Tests: each breakpoint parsed, refused when malformed, and hit; every space; every offered
  breakpoint parses; line breakpoints in P1, in two banks at one address, and in RAM, in both front ends.

### Task 26: compare.py --target neogeo

**Files:** `tools/vm/compare.py`, `tools/vm/neogeo_mame.lua`, `tools/vm/test_compare.py`.

- The split files as a software-list entry written for the run, in a hash path of its own, as the
  Master System's; our system ROM byte-swapped, sound ROM, fix font and shrink table under MAME's
  names. `--model`, `--region`, `--frames`, `--picture`, `--wav`, `--keep`.
- Both CPUs' traces with loops folded, work RAM, VRAM, palettes, Z80 RAM, the picture cropped to 320 x
  224, the audio.
- `NEOGEO_KNOWN_DIFFERENCES`, each entry with what decides it.
- It comes here, before the windows, so that the next task can correct the machine first.

### Task 27: The estimates against MAME

**Files:** `neogeo/timing.rs`, whatever a difference shows wrong; `tests/vm/neogeo/levels.s`.

- Run every test program on the box, on both models. Settle: the vertical blank's line, $3C0006 bit 3,
  the YM2610's timer rate, ADPCM-A's wrap, the decode mirrors, P ROM waits, the mix levels (`levels.s`, one
  source at a time).
- Where a document and MAME disagree, the document holds and the difference is listed. Where only
  MAME says, `timing.rs` says it is MAME's.
- MAME doesn't time VRAM slots, so it can't settle `vramfast`; that stays an ESTIMATE.

### Task 28: The playground's Video window

**Files:** create `web/neogeo-view.js`, `web/panels/neogeo-lspc.js`; modify `web/app.js`,
`web/panels/index.js`, `web/index.html`, `web/desk/docks.js`; `web/tools/` (the image tool, the
memory map, highlighting); `tools/web/tests/neogeo.test.mjs`.

- Debug enabled for `neogeo`, with the options and `romFiles` (`roms/neogeo/`); the output offered as
  `.neo`.
- The spec's Video window: picture and beam, the sprite table with outlines and chains, the fix map,
  both kinds of tile, both palette banks, hovering.
- Tests: an example run to a breakpoint and back; sprites and tiles decoded; the options reload.

### Task 29: The playground's Sound and System windows

**Files:** create `web/panels/{neogeo-sound.js,neogeo-system.js}`; modify `web/pad.js`,
`web/panels/{index,pad,registers,memory,find}.js`; `tools/web/tests/neogeosound.test.mjs`.

- Sound: the spec's list of channels; play, loop, stop, the selection and WAV through `audio.js` at
  the state's `audiorate`; a V ROM sample alone.
- System: pads and cabinet buttons, DIPs, the latch, the system's variables, the clock, the card
  (load and save), the watchdog. The Z80 window with this machine's paths.
- Tests: each channel's note and rate; the WAV's length and rate; a coin and a card change replayed.

### Task 30: VS Code

**Files:** `editors/vscode/{package.json,README.md}`, `editors/vscode/dap/*`,
`editors/vscode/panel/*`, `editors/vscode/src/core.mjs`, `tools/editors/test-*.mjs`.

- `target: "neogeo"` with the options in the launch configuration; scopes, breakpoints and stepping
  from the description; the same windows in the Machine panel.
- **Stage 6 done:** the suites pass; the playground and the VS Code panel looked at in a browser, on
  both models.

## Stage 7 — examples, references, documentation

### Task 31: The examples

**Files:** `examples/neogeo/{hello,sprite,scroll,shrink,raster,input,fm,adpcm,music,mvs}.s`, the Z80
files, images and WAVs they use; the examples manifest; `crates/necro-vm/tests/neogeo_examples.rs`.

- The spec's ten, with assets made for this project (generated by a script in `tools/`, committed with
  it). Each runs 60 frames on both models with its picture and audio hashes pinned, after comparing it
  with MAME (`--picture --wav`).

### Task 32: Is Geolith a second reference?

**Files:** `tools/vm/compare.py` and the tools image, only if it is.

- **Ask the user first**, naming what would be downloaded (Geolith's and jgrf's release sources), from
  where and how large. Without a yes, the task ends here and the reference page says MAME is the only one.
- With it: build both on the box, in their own folder; find out whether they run without a display,
  take our system ROM, and can write a picture and a WAV. If they
  can't without changing their source, the answer is no.
- If they do, `--geolith` joins the comparison and Task 27's open points get a second opinion.

### Task 33: Documentation

**Files:** `tools/docs/data/platform/{neogeo,genesis}.json`, `docs/reference/*` (generated),
`README.md`, `web/index.html`'s text, `tests/emulator` notes where the stand-ins are listed.

- The spec's Documentation section. What a program must do for sound commands $01-$03; the security
  code; the estimates left; the known differences.

### Task 34: The end

- Every suite, on this machine and in release on the box; `compare.py --target neogeo` over every test
  program and example, both models.
- A review of the whole branch against the spec, its findings fixed.
- "As built" added here, and the spec corrected where the build parted from it.
- Merging and pushing wait for the user's word.

---

## What this plan adds to the spec

Found while reading the code the build touches; none changes what the user gets:

- `Output::image` (Task 4): the `.neo` file doesn't hold a line's bytes in one piece.
- `package` for non-relocatable targets with sections (Task 4).
- `lineBreakRam` in the description (Task 25): `lineBreakRomBelow` can't describe this memory map.
- `pads.s` and `levels.s` join the test programs (Tasks 10 and 27).
- The comparison with MAME comes before the windows (Tasks 26 and 27), a stage earlier than in the
  spec, so that the windows are built on corrected timing.

---

## As built (2026-12-30)

All seven stages are on the branch.

- **Geolith is the second reference** (Task 32), for the memories, the picture and the sound: `compare.py --ref
  geolith`. Its core needs neither jgrf nor a display: `tools/docker/geolith_run.c` drives it, and the tools image
  builds the two from the release's archive. It takes our system ROM. Its video is its own work; its FM is
  the same author's as MAME's. What it does otherwise is listed in `compare_neogeo.py`; nothing in it
  showed a fault of ours.

- **Options.** One `system` ROM, for the model chosen, in place of `aes` and `mvs`.
- **Windows.** The buttons and coins are in the Pads window and the switches in the Debug bar, not in the
  System window. The VS Code panel fetches the big ROMs a part at a time, and can't save a memory card.
- **Examples.** Ten, with `tools/neogeo_assets.py` for their images and samples; their sound programs share
  `sound.inc` and `fm.inc`. Their pictures equal MAME's on both models, pixel by pixel. The hashes of 60 frames
  of picture and sound are pinned in `crates/necro-vm/tests/neogeo_examples.rs`.
- **Found by the examples.** Two places where the sound leaves MAME's, on one model or the other as the clocks
  before them change. In `music.s` the driver writes an SSG period's two bytes 16 us apart, and between them the
  period is a short one, which the count is past: the tone flips once more. A probe with the gap widened to a
  sample (18 us) or more agrees with MAME in every frame on both models; with the driver's gap MAME misses the
  short period in some rounds, on both: it takes the SSG's writes once a sample, and so does Geolith (with ours
  held back to the next sample the tones agree with Geolith's at 0.998, and `mix.s` with MAME's at 0.94 in place of 0.64; not kept, as no
  document says so). In `fm.s` one of MAME's timer B waits is 16 samples too long (all of ours
  are the 3328 the registers ask for); each voice alone agrees at 0.99 or more.
- **Found by the reviews**, and fixed: a `.org` region open across a `.z80` file; tiles and samples in the
  debugger's line table; the `timer` breakpoint at power-on; the game's settings (`BIOS_GAME_DIP`), which our
  system ROM left at 0; an `.org` with a mistyped address, which took all the memory.
- **Speed.** A frame takes 11 ms native and 31 to 34 ms in the browser, about half the console's speed (the
  Mega Drive's takes 18). A seek anywhere in ten seconds of recording takes 6 ms, 11 at worst.
  No part stands out in the profile, so nothing was bent for speed.
