# Amiga cycle debugger: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development
> (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** the playground's Debug button works for the `amiga` target: an A500 (OCS, PAL, 512 KB chip
RAM) around the Mega Drive's bus-cycle-exact 68000, with a slot-exact Agnus, the copper, a
cycle-by-cycle blitter, Denise drawing per pixel, Paula's interrupts and sound, and both CIAs, booted
by the project's own ROM, on the same timeline, session, WASM bindings and debugger page as the
PlayStation and the Mega Drive.

**Architecture:** `necro-vm` gains `amiga/`. `Amiga` owns the shared `M68k` core and a `System` (chip
RAM, the ROM, Agnus, Denise, Paula, two CIAs, input) that implements the core's `CpuBus`. One tick is
one 68000 clock: each tick the chipset runs first (Agnus decides the colour clock's slot owner on even
ticks, Denise outputs a pixel, the CIAs count E clocks), then the 68000 ticks; a 68000 access to the
chip bus answers `Wait` until Agnus gives the 68000 an even colour clock. The ROM is
`tests/emulator/support/amiga_boot.s`, assembled with the program inside it; it runs as 68000 code.
In Phase B, on the merged Mega Drive debugger, the core moves to `crates/necro-vm/src/m68k/`, the
Amiga gets its own lanes and joins the generic `Session`, the WASM `Debugger` and the docked
playground through `web/amiga-view.js`, the shared `web/m68k-view.js` and two panels,
`amiga-chipset` and `amiga-paula`.

**Tech stack:** Rust 2021 with no new dependencies in `necro-vm`; plain JS (ES modules) in the
playground; Python 3 (standard library only) for the tools; MAME, vAmiga and FS-UAE in the
`necro-tools` Docker image on the build box.

**Spec:** `docs/superpowers/specs/2026-12-08-amiga-debugger-design.md`. Read it before starting any
task. Also read `docs/superpowers/specs/2026-12-08-genesis-debugger-design.md` ("Framework") and
`docs/superpowers/plans/2026-12-08-genesis-debugger.md` (Tasks 1-5): Phase B of this plan builds on
the framework they create.

## Global constraints

- The machine is an A500, OCS, PAL, 512 KB chip RAM, nothing else. One tick is one 68000 clock =
  4 master clocks; the master clock is 28,375,160 Hz (PAL). A colour clock (CCK, one DMA slot) is
  2 ticks; a line is 227 CCKs = 454 ticks; a long frame is 313 lines = 142,102 ticks (an interlaced
  short frame 312). The E clock is one tick in 10. Every timing constant lives in
  `crates/necro-vm/src/amiga/timing.rs`; one that no public document decides is marked `ESTIMATE` in
  a comment that names the reference it follows (vAmiga).
- Results (registers, chip RAM, the frame buffer, samples) must be exact.
- Save and restore must be exact: every field of every component is saved; restoring a snapshot and
  running on gives byte-identical state. Nothing depends on the wall clock or randomness.
- No code is taken from any emulator (UAE, WinUAE, FS-UAE, vAmiga, MAME). Behaviour comes from the
  *Amiga Hardware Reference Manual* (HRM, 3rd edition), the 8520 data sheet, the MC68000 user's
  manual, and `docs/reference/amiga.md` (generated from `tools/docs/data/platform/amiga.json`).
- No Kickstart, ever: not committed, not fetched, not used by any test or tool. Unlicensed test data
  is fetched at test time and never committed.
- `necro-vm` gets no new dependencies (its `necroassembler` dev-dependency already exists).
- Phase A only added files, plus the line `pub mod amiga;` in `crates/necro-vm/src/lib.rs` and the
  boot ROM's changes (Task 1). The Mega Drive branch has merged (master merged in at `1be218b`), so
  **Phase B may edit** `crates/necro-vm/src/genesis/**`, the lanes in `crates/necro-vm/src/trace.rs`,
  the shared session (`crates/necro-vm/src/session.rs`, `psx/session.rs`), the WASM bindings
  (`crates/necro-wasm/**`), the web debugger and playground (`web/debugger.js`, `web/pad.js`,
  `web/index.html`, `web/md-view.js`, `web/spu-view.js`, `web/app.js`, `web/desk/**`,
  `web/panels/**`) and `crates/necro-vm/tests/common/mod.rs`. It must keep every Mega Drive and
  PlayStation test passing, Rust and web; the Mega Drive's state JSON and its CPU tab
  (`MD.cpuSections`' output) are pinned unchanged by tests (Tasks 17 and 20a).
- Commit messages are high level and readable by a human, with **no co-author trailer**. Never
  commit `media/`. Push only when the user asks.
- Assembly sources use necroassembler's own syntax. Amiga programs use the Motorola (Devpac) style
  of `examples/amiga/*.s` (`move.w #$7fff,INTENA(a6)`, `dc.w`, `rsreset`, local labels `.loop`); the
  ROM uses the style of `tests/emulator/support/amiga_boot.s`. No GNU-as directives.
- Code style follows the repo: `//!` module docs that explain the hardware, `///` on public items,
  tests in `#[cfg(test)] mod tests` at the bottom of each file, lines up to about 120 columns,
  `Component`-style `save`/`restore` on every stateful struct. Never run a bare `cargo fmt`: format
  only your own files with `rustfmt --edition 2021 --config max_width=120,use_small_heuristics=Max <files>`.
- Local commands (Windows): `cargo test -p necro-vm`; `cargo test -p necro-vm --release` for the long
  tests; `node tools/web/run_tests.mjs` after `tools/build-web.sh` (builds `web/pkg`); generated docs
  with `node tools/docs/build.mjs`.
- Build box: `ssh roberto@192.168.173.111`, directory `~/necro-build-amiga` (other sessions use other
  directories). Sync with:
  `tar cf - --exclude=target --exclude=.git --exclude=node_modules --exclude=media --exclude=web/pkg . | ssh roberto@192.168.173.111 "mkdir -p ~/necro-build-amiga && cd ~/necro-build-amiga && tar xf - && find . -name '*.sh' -exec sed -i 's/\r$//' {} +"`
  Docker there:
  `docker run --rm --shm-size=1g -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools ...`

## Decisions made while planning

1. **Two phases around the Mega Drive merge.** Phase A (Tasks 1-16) only adds files; it can run now,
   on a branch cut from `claude/megadrive-debugger-05705d`. Phase B (Tasks 17, 18a, 18b, 19, 20a,
   20b, 21a, 21b, 22) runs on master as merged into this branch at `1be218b` (the Mega Drive
   debugger and the docked playground): there is no merge step left. Phase C (Tasks 23-25) needs
   Phase B.
2. **Wait causes (Phase A only; superseded in Phase B by Task 17 and 18a: one shared table,
   `crate::m68k::causes`, and the Amiga gives the 68000 its real cause; `HELD`, `WAIT_CAUSES` and
   `System::wait_cause` are gone).** The core saves `M68k::waiting` as an index into the private
   `const CAUSES: &[&str] = &[BUS_GRANTED, "test", STOPPED]` in `genesis/m68k/mod.rs`, and saving a
   cause missing there panics. Phase A cannot edit that file, so **every Amiga wait answers
   `Reply::Wait(amiga::bus::HELD)`** where `pub const HELD: &str = "bus granted to DMA"` (the same
   text as the core's `BUS_GRANTED`, so it is found in `CAUSES`). The bus records the real cause in
   `System::wait_cause` (`"bitplane DMA"`, `"copper"`, `"blitter"`, `"sprite DMA"`, `"audio DMA"`,
   `"refresh"`, `"disk DMA"`, `"E clock"`, `"even cycle"`) and reports it on the `slots` lane.
   Task 17 replaces `CAUSES` with a shared table that includes the Amiga's causes, and Task 18a
   switches the Amiga to passing the real cause.
3. **The 68000 gets even colour clocks only.** The HRM: the 68000 uses the even-numbered memory
   cycles; odd ones go to refresh, disk, audio, sprites and bitplanes 1-4. A chip-bus access is
   answered `Ready` only on the first tick of an even CCK that Agnus gave to the 68000; on any other
   tick it waits (cause `"even cycle"` or the owner). The phase is `ESTIMATE`, settled in Task 24.
4. **Lanes before the merge (Phase A only; superseded in Phase B by Task 18b: the Amiga's own
   lanes in `amiga/lanes.rs`, Paula's events on `Lane::Paula`, `Lane::Audio` the waveform row).**
   Phase A reports only on lanes that exist: `M68k`, `Bus`, `Wait`,
   `Exception` (from the core), `Irq`, `Slots`, `Line`, `Audio`, `Pad`. Copper, blitter, custom and
   CIA events are added with their lanes in Task 18b.
5. **Test helpers without touching `tests/common/mod.rs`.** Amiga integration tests include
   `crates/necro-vm/tests/common/amiga.rs` with `#[path = "common/amiga.rs"] mod amiga_common;`.
6. **The ROM is not a `PagedMem`.** It is `System::rom: Vec<u8>`, never in `memories()`, not saved.
7. **Endianness.** Chip RAM is bytes in address order. Amiga code never uses `PagedMem::read16`
   (little-endian) for 68000 words: `amiga::be16(mem, a)` and `amiga::set_be16(mem, a, v)` do.
   Task 17 moves them, with the Mega Drive's identical pair, to `crate::mem`.
8. **Listing addresses.** necroassembler lists hunk `n`'s addresses as `n * 0x0100_0000 + offset`
   (`SECTION_STRIDE`). `amiga::hunks::Hunks` computes each hunk's load address exactly as the ROM
   does, and `Hunks::runtime(listing_addr)` gives the address the 68000 sees. Task 3 pins this with a
   test. (As built: each listing entry carries its `section` and its address inside the hunk, and
   `Hunks::runtime(section, address)` takes both, as `tests/amiga_programs.rs` uses it; Phase B's
   `Debugger.listing` relies on that.)
9. **Behaviour families.** Where the HRM gives a table (DMA slots, bitplane fetch order, blitter cycle
   sequences, the audio state machine), the plan gives the table as code and marks positions that
   reference checks may move as `ESTIMATE`. Task 24 settles every `ESTIMATE` against vAmiga with the
   test programs' result RAM.

## File map

Phase A (new files only):

| File | Responsibility |
|---|---|
| `tests/emulator/support/amiga_boot.s` | (modify) stacks at the top of chip RAM; enters the program in user mode |
| `crates/necro-vm/src/lib.rs` | (modify) `pub mod amiga;` |
| `crates/necro-vm/src/amiga/mod.rs` | `Amiga`: owns `M68k` and `System`, ticks, `Machine`; `be16`/`set_be16` |
| `crates/necro-vm/src/amiga/timing.rs` | every clock and timing constant |
| `crates/necro-vm/src/amiga/hunks.rs` | hunk header parsing, load addresses, listing addresses |
| `crates/necro-vm/src/amiga/bus.rs` | `System`: address map, overlay, open bus, contention, `CpuBus` |
| `crates/necro-vm/src/amiga/custom.rs` | the custom register table: names, direction, dispatch |
| `crates/necro-vm/src/amiga/cia.rs` | `Cia`: the 8520 |
| `crates/necro-vm/src/amiga/paula.rs` | `Paula`: interrupts and audio |
| `crates/necro-vm/src/amiga/agnus/mod.rs` | `Agnus`: beam, DMACON, slot sequencer, slot map |
| `crates/necro-vm/src/amiga/agnus/bitplanes.rs` | fetch window and order |
| `crates/necro-vm/src/amiga/agnus/sprites.rs` | sprite DMA |
| `crates/necro-vm/src/amiga/agnus/copper.rs` | `Copper` |
| `crates/necro-vm/src/amiga/agnus/blitter.rs` | `Blitter`: area, fill, line |
| `crates/necro-vm/src/amiga/denise.rs` | `Denise`: shifters, playfields, sprites, collisions, frame buffer |
| `crates/necro-vm/src/amiga/input.rs` | `Input`: joystick, mouse |
| `crates/necro-vm/src/amiga/breakpoint.rs` | `Breakpoint` strings |
| `crates/necro-vm/src/amiga/state.rs` | the state JSON |
| `crates/necro-vm/tests/common/amiga.rs` | assembling Amiga sources and the ROM, running, results |
| `crates/necro-vm/tests/amiga_programs.rs` | `tests/vm/amiga/*.s` result blocks |
| `crates/necro-vm/tests/amiga_examples.rs` | every example runs; frame and sample hashes |
| `tests/vm/amiga/*.s` | test programs |

Phase B (on the merged Mega Drive debugger and docked playground):

| File | Change |
|---|---|
| `crates/necro-vm/src/m68k/**` | moved from `genesis/m68k/`; `causes.rs` (every machine's wait causes), `timing.rs` (the 68000's own constants), `state.rs` (the 68000's state JSON) |
| `crates/necro-vm/src/genesis/**` | uses `crate::m68k`; its 68000 JSON from `m68k/state.rs`, pinned unchanged |
| `crates/necro-vm/src/mem.rs` | `be16`, `set_be16` |
| `crates/necro-vm/src/trace.rs` | `Copper`, `Blitter`, `Custom`, `Paula`, `CiaA`, `CiaB` lanes |
| `crates/necro-vm/src/amiga/{bus,mod,breakpoint,state}.rs` | real wait causes, retire-time `pc:`, halts stop the run, the shared 68000 JSON |
| `crates/necro-vm/src/amiga/lanes.rs` | the Amiga's lanes in display order |
| `crates/necro-vm/src/amiga/debuggable.rs` | `impl Debuggable for Amiga` |
| `crates/necro-vm/tests/amiga_snapshots.rs` | the generic snapshot checks |
| `crates/necro-wasm/src/amiga.rs` | `amiga_rom`, `runtime_addresses` (plain Rust) |
| `crates/necro-wasm/src/{debugger,lib}.rs` | `amiga` in `load`/`lanes`/`spaces`/`describe`; `Debugger.listing`; `section` in listings |
| `crates/necro-wasm/tests/amiga.rs` | the ROM and the listing addresses |
| `web/m68k-view.js` | the 68000's CPU-tab sections, out of `md-view.js` |
| `web/md-view.js` | uses `m68k-view.js` |
| `web/amiga-view.js` | `AMIGA` (the description) and the decoders the panels use |
| `web/panels/amiga-chipset.js` | the chipset panel |
| `web/panels/amiga-paula.js` | the Paula panel |
| `web/spu-view.js` | `playSamples`/`wavOf` take the rate |
| `web/debugger.js`, `web/app.js`, `web/pad.js`, `web/desk/docks.js`, `web/panels/*.js`, `web/index.html` | the `amiga` mode, the joystick's port, listings at runtime addresses, the mouse |
| `tools/web/tests/{amigaview,mdview,pad,desk,session,debugger,spuview}.test.mjs` | the web tests |

Phase C:

| File | Change |
|---|---|
| `tools/docker/Dockerfile` | vAmiga and FS-UAE, pinned |
| `tools/vm/compare.py` | `--target amiga` with MAME, vAmiga, FS-UAE |
| `tools/vm/amiga_mame.lua` | MAME dump script |
| `README.md`, `tools/docs/data/platform/amiga.json` | the Amiga in the Debugger section; the ROM's user-mode entry |

---

## Phase A: the machine, before the Mega Drive merge

### Task 1: The boot ROM enters the program in user mode, and Rust can build it

**Files:**
- Modify: `tests/emulator/support/amiga_boot.s`
- Create: `crates/necro-vm/tests/common/amiga.rs`
- Create: `crates/necro-vm/tests/amiga_boot_rom.rs`

**Interfaces:**
- Produces (in `tests/common/amiga.rs`):

```rust
/// Assembles a repo source for the `amiga` target: an AmigaOS hunk executable.
pub fn assemble_amiga(path: &str) -> Vec<u8>;
/// The stand-in Kickstart (tests/emulator/support/amiga_boot.s) with `exe` inside: 256 KB.
pub fn boot_rom(exe: &[u8]) -> Vec<u8>;
pub fn repo(path: &str) -> std::path::PathBuf;
```

- [ ] **Step 1: Write the failing test.** `crates/necro-vm/tests/amiga_boot_rom.rs`:

```rust
#[path = "common/amiga.rs"]
mod amiga_common;
use amiga_common::*;

#[test]
fn the_boot_rom_is_256_kb_with_its_reset_vectors_and_the_program_inside() {
    let exe = assemble_amiga("tests/emulator/amiga/cpu_test.s");
    let rom = boot_rom(&exe);
    assert_eq!(rom.len(), 256 * 1024);
    let long = |a: usize| u32::from_be_bytes(rom[a..a + 4].try_into().unwrap());
    assert_eq!(long(0), 0x0008_0000, "SSP: the top of chip RAM");
    assert_eq!(long(4) & 0xFF_0000, 0xFC_0000, "PC in the ROM");
    assert!(rom.windows(exe.len()).any(|w| w == exe), "the executable is included");
}
```

- [ ] **Step 2: Run it, expect a compile failure** (`assemble_amiga` and `boot_rom` don't exist).
  Run: `cargo test -p necro-vm --test amiga_boot_rom`

- [ ] **Step 3: Write `tests/common/amiga.rs`.**

```rust
//! Shared by the Amiga integration tests: assembling Amiga sources and the stand-in Kickstart.
#![allow(dead_code)]

use necroassembler::assembler_for;
use necroassembler::source::{FileProvider, MemoryFs, StdFs};
use std::path::{Path, PathBuf};

pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

fn assemble_with(target: &str, name: &str, src: &str, fs: &dyn FileProvider) -> Vec<u8> {
    let asm = assembler_for(target, fs).unwrap();
    match asm.assemble_source(name, src) {
        Ok(o) => o.bytes,
        Err(f) => panic!("{name} does not assemble:\n{}", f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n")),
    }
}

pub fn assemble_amiga(path: &str) -> Vec<u8> {
    let full = repo(path);
    let src = std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{path}: {e}"));
    let fs = StdFs { include_paths: vec![full.parent().unwrap().to_path_buf()] };
    assemble_with("amiga", &full.to_string_lossy(), &src, &fs)
}

pub fn boot_rom(exe: &[u8]) -> Vec<u8> {
    let src = std::fs::read_to_string(repo("tests/emulator/support/amiga_boot.s")).unwrap();
    let mut fs = MemoryFs::new();
    fs.insert("program.exe".to_string(), exe.to_vec());
    assemble_with("68000", "amiga_boot.s", &src, &fs)
}
```

  (Check `MemoryFs::insert`'s signature in `crates/necroassembler/src/source.rs` and match it.)

- [ ] **Step 4: Change the ROM.** In `tests/emulator/support/amiga_boot.s`:
  - Replace `STACK = $40000` with two constants and update the header comment:

```
SSTACK  = $80000                        ; supervisor stack: the top of chip RAM
USTACK  = $7F000                        ; the program's (user) stack, 4 KiB below
```

  - The vector line becomes `dc.l SSTACK, reset`.
  - Replace `run: jsr (a1)` with an entry in user mode, as AmigaOS starts a program:

```
run:    lea     USTACK,a0
        move.l  a0,usp
        move.w  #$0000,sr               ; user mode, as AmigaOS starts a program
        jsr     (a1)
halt:   bra.s   halt
```

  - Add to the header comment: the program runs in user mode; to reach supervisor mode it takes an
    exception (the examples use `trap #0`), as under AmigaOS.

- [ ] **Step 5: Run the test.** `cargo test -p necro-vm --test amiga_boot_rom`. Expected: PASS.

- [ ] **Step 6: Check the MAME tests still pass with the new ROM** (build box, see Global
  constraints): sync, then
  `docker run ... necro-tools python3 tools/emulator/run_tests.py --necro target/release/necro --platform amiga`
  (build `necro` first with `cargo build --release -p necroassembler` inside the container if
  `target/release/necro` is missing). Expected: `cpu_test.s` and `sections_test.s` pass. If either
  needed supervisor mode, fix the test program (enter supervisor through `trap #0`), not the ROM.

- [ ] **Step 7: Commit.**
  `git add tests/emulator/support/amiga_boot.s crates/necro-vm/tests/common/amiga.rs crates/necro-vm/tests/amiga_boot_rom.rs`
  `git commit -m "Start Amiga programs in user mode from the stand-in Kickstart, with the stacks at the top of chip RAM, and build it from Rust tests"`

### Task 2: The A500's bus and the machine around the 68000

**Files:**
- Modify: `crates/necro-vm/src/lib.rs` (add `pub mod amiga;` after `pub mod genesis;`)
- Create: `crates/necro-vm/src/amiga/mod.rs`, `timing.rs`, `bus.rs`, `custom.rs`, `breakpoint.rs`
- Create: `crates/necro-vm/src/amiga/cia.rs` (only PRA/PRB/DDRA/DDRB in this task; Task 4 completes it)
- Create: `crates/necro-vm/tests/amiga_programs.rs`

**Interfaces:**
- Consumes: `crate::genesis::m68k::{M68k, bus::{Access, CpuBus, Kind, Reply}}` (read-only use).
- Produces:

```rust
// amiga/mod.rs
pub fn be16(m: &PagedMem, a: usize) -> u16;          // big-endian word at a (a even)
pub fn set_be16(m: &mut PagedMem, a: usize, v: u16);
pub struct Amiga {
    pub cpu: M68k,
    pub sys: System,
    pub breakpoints: Vec<Breakpoint>,
    cycle: u64,
    stop: Option<Stop>,
}
impl Amiga {
    /// A machine with `rom` (256 or 512 KB) at $F80000, powered on: overlay on, 68000 in reset.
    pub fn new(rom: &[u8]) -> Result<Amiga, String>;
}
impl Machine for Amiga { /* cycle, tick, retired, take_stop, halted, save, restore, memories, input */ }

// amiga/bus.rs
pub const HELD: &str = "bus granted to DMA"; // see Decision 2
pub struct System {
    pub rom: Vec<u8>,
    pub chip: PagedMem,           // 512 KB
    pub cia_a: Cia,
    pub cia_b: Cia,
    pub custom: [u16; 256],       // last value written to each register ($DFF000 + 2*i)
    pub cycle: u64,
    pub open_bus: u16,            // the last word on the bus
    pub wait_cause: Option<&'static str>,
    pub happened: Happened,
}
#[derive(Default, Clone)]
pub struct Happened {
    pub read: Option<(u32, u32)>,
    pub write: Option<(u32, u32)>,
    pub unmapped: Option<String>,
    pub custom_write: Option<u16>,   // register offset
}
impl System {
    pub fn new(rom: &[u8]) -> System;
    /// The ROM is mapped at $000000 (CIA-A PA0 is an input, or an output driven high).
    pub fn overlay(&self) -> bool;
    /// A byte as the 68000 would read it, without side effects.
    pub fn peek8(&self, addr: u32) -> u8;
}

// amiga/custom.rs
pub enum Dir { R, W, S /* strobe */ }
pub struct Reg { pub offset: u16, pub name: &'static str, pub dir: Dir }
pub const REGS: &[Reg];                       // every OCS register $000-$1FE
pub fn reg(offset: u16) -> Option<&'static Reg>;

// amiga/breakpoint.rs
pub enum Breakpoint { Pc(u32), Read(u32, u32), Write(u32, u32), Irq(u8), Int(u16), Custom(u16),
                      Copper(u32), Blit, Line(u16), Unmapped }
impl Breakpoint { pub fn parse(s: &str) -> Result<Breakpoint, String>; }
```

- [ ] **Step 1: `timing.rs`.**

```rust
//! The A500's clocks (PAL). One timeline cycle (a tick) is one 68000 clock: 4 master clocks.

/// Master clocks a second (PAL).
pub const MASTER_HZ: u64 = 28_375_160;
/// 68000 clocks (ticks) a second.
pub const CPU_HZ: u64 = MASTER_HZ / 4;
/// Ticks per colour clock (one DMA slot).
pub const TICKS_PER_CCK: u64 = 2;
/// Colour clocks per line: horizontal positions $00-$E2.
pub const CCKS_PER_LINE: u16 = 227;
/// Lines in a long frame and in an interlaced short frame.
pub const LINES_LONG: u16 = 313;
pub const LINES_SHORT: u16 = 312;
pub const TICKS_PER_LINE: u64 = 454;
pub const TICKS_PER_FRAME: u64 = 142_102;
/// Ticks per E clock (the CIAs' clock, 709,379 Hz).
pub const E_DIV: u64 = 10;
/// Chip RAM.
pub const CHIP_RAM: usize = 512 * 1024;
```

- [ ] **Step 2: `custom.rs`.** The table `REGS` lists every OCS register from `BLTDDAT` ($000) to
  `COLOR31` ($1BE), in offset order, with the names `crates/necroassembler/src/platform/amiga.rs`'s
  `SYMBOLS` uses (one name per offset: the `xxxPTH`/`xxxLCH` name for a pointer's high word, `xxxPTL`
  for the low word) and the direction from `docs/reference/amiga.md`'s tables: `R` for the read
  registers (`DMACONR`, `VPOSR`, `VHPOSR`, `JOY0DAT`, `JOY1DAT`, `CLXDAT`, `ADKCONR`, `POT0DAT`,
  `POT1DAT`, `POTGOR`, `SERDATR`, `DSKBYTR`, `INTENAR`, `INTREQR`, `DENISEID`), `S` for strobes
  (`COPJMP1`, `COPJMP2`, `STREQU`, `STRVBL`, `STRHOR`, `STRLONG`, `BLTSIZE` is `W`), `W` for the rest.
  `reg(offset)` finds an entry by its even offset. Tests:

```rust
    #[test]
    fn the_table_has_every_ocs_register_once_in_order() {
        assert!(REGS.windows(2).all(|w| w[0].offset < w[1].offset));
        assert_eq!(reg(0x096).unwrap().name, "DMACON");
        assert_eq!(reg(0x002).unwrap().name, "DMACONR");
        assert!(matches!(reg(0x002).unwrap().dir, Dir::R));
        assert!(matches!(reg(0x088).unwrap().dir, Dir::S));
        assert_eq!(reg(0x180).unwrap().name, "COLOR00");
        assert_eq!(reg(0x1BE).unwrap().name, "COLOR31");
    }
```

- [ ] **Step 3: Write the failing bus tests** in `bus.rs`:

```rust
    use super::*;
    use crate::genesis::m68k::bus::{Access, Kind};
    use crate::Trace;

    fn access(sys: &mut System, kind: Kind, addr: u32, byte: bool, value: u16) -> u16 {
        let a = Access { kind, addr, byte, fc: 5, value, rmw: false };
        for _ in 0..64 {
            if let Reply::Ready(v) = sys.access(&a, &mut Trace::default(), sys.cycle) {
                return v;
            }
            sys.cycle += 1;
        }
        panic!("no answer at {addr:06X}");
    }

    fn rom() -> Vec<u8> {
        let mut r = vec![0u8; 256 * 1024];
        r[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        r[0x10] = 0x4E;
        r[0x11] = 0x71; // nop
        r
    }

    #[test]
    fn the_overlay_shows_the_rom_at_zero_until_ova_is_cleared() {
        let mut sys = System::new(&rom());
        assert!(sys.overlay());
        assert_eq!(access(&mut sys, Kind::Read, 0x0000_0004, false), 0x00FC);
        assert_eq!(access(&mut sys, Kind::Read, 0x00FC_0004, false), 0x00FC);
        assert_eq!(access(&mut sys, Kind::Read, 0x00F8_0004, false), 0x00FC, "256 KB mirrored");
        access(&mut sys, Kind::Write, 0x00BF_E201, true, 0x03); // DDRA: OVL, LED out
        access(&mut sys, Kind::Write, 0x00BF_E001, true, 0x02); // OVL = 0
        assert!(!sys.overlay());
        access(&mut sys, Kind::Write, 0x0000_0004, false, 0x1234);
        assert_eq!(access(&mut sys, Kind::Read, 0x0000_0004, false), 0x1234, "chip RAM now");
        assert_eq!(access(&mut sys, Kind::Read, 0x0008_0004, false), 0x1234, "512 KB mirrored");
    }

    #[test]
    fn writes_under_the_overlay_reach_chip_ram() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Write, 0x0000_0100, false, 0xBEEF);
        assert_eq!(be16(&sys.chip, 0x100), 0xBEEF);
    }

    #[test]
    fn cia_a_is_on_odd_bytes_and_cia_b_on_even_bytes() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Write, 0x00BF_E301, true, 0xFF); // CIA-A DDRB
        assert_eq!(sys.cia_a.ddrb, 0xFF);
        access(&mut sys, Kind::Write, 0x00BF_D300, true, 0x0F); // CIA-B DDRB
        assert_eq!(sys.cia_b.ddrb, 0x0F);
        assert_eq!(sys.cia_a.ddrb, 0xFF);
    }

    #[test]
    fn nothing_there_reads_the_last_word_on_the_bus_and_is_flagged() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Read, 0x00FC_0004, false);
        assert_eq!(access(&mut sys, Kind::Read, 0x0040_0000, false), 0x00FC);
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("400000"));
    }

    #[test]
    fn reading_a_write_only_custom_register_is_flagged() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Read, 0x00DF_F096, false); // DMACON
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("DMACON"));
    }

    #[test]
    fn writing_a_read_only_custom_register_is_flagged() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Write, 0x00DF_F006, false, 0); // VHPOSR
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("read-only VHPOSR"));
    }
```

- [ ] **Step 4: Run them, expect compile failures.** `cargo test -p necro-vm amiga::bus`

- [ ] **Step 5: Implement.**
  - `be16(m, a)` is `(m.read8(a) as u16) << 8 | m.read8(a + 1) as u16`; `set_be16` writes the two
    bytes high first.
  - `System::access` decodes `a.addr & 0xFF_FFFF`:

| Range | Target |
|---|---|
| `$000000-$1FFFFF` | overlay on and a read: `rom[addr % rom.len()]`; otherwise chip RAM at `addr % CHIP_RAM` |
| `$A00000-$BFFFFF` | CIAs: A12 = 0 selects CIA-A on D7-D0, A13 = 0 CIA-B on D15-D8; register = A11-A8. A byte at an odd address is CIA-A's side, even CIA-B's. A word reads `(cia_b << 8) | cia_a`, 0xFF for a side not selected |
| `$DFF000-$DFF1FF` | custom registers (offset = `addr & 0x1FE`), through `custom.rs`'s dispatch: a read of a `W`/`S` register gives `open_bus` and is flagged (`unmapped = "read of write-only DMACON at DFF096"`), a write to an `R` register too
  (`"write to read-only VHPOSR at DFF006"`); any other write stores `custom[offset / 2]` and sets `happened.custom_write` |
| `$F80000-$FFFFFF` | `rom[addr % rom.len()]` |
| anything else | `open_bus`, flagged `"nothing at 400000"` |

  - A byte access uses A0 for the half (0 = D15-D8) as the core's `Access` documents.
  - `open_bus` takes every value read or written.
  - In this task every access answers `Ready` at once: contention comes in Task 7, the E clock in
    Task 4.
  - `System::overlay()` is `!(cia_a.ddra & 1 != 0 && cia_a.pra & 1 == 0)`.
  - `ipl()` returns 0 for now (Task 5), `bus_requested()` false, `peek(addr)` the word through
    `peek8`.
  - `Cia` (Task 2's part): `pub pra, prb, ddra, ddrb: u8`; `read(reg) -> u8` returns
    `(pra & ddra) | (pins & !ddra)` with pins high (0xFF) for now; `write(reg, v)`. `Component` for it.

- [ ] **Step 6: Run the bus tests.** Expected: PASS.

- [ ] **Step 7: Write the failing machine test** in `mod.rs`:

```rust
    #[test]
    fn the_rom_boots_through_the_overlay() {
        // SSP 80000h, PC FC0010h: moveq #5,d0 ; bra.s *
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        rom[0x10..0x14].copy_from_slice(&[0x70, 0x05, 0x60, 0xFE]);
        let mut m = Amiga::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..200 {
            m.tick(&mut t);
        }
        assert_eq!(m.cpu.d[0], 5);
        assert_eq!(m.cpu.a[7], 0x0008_0000);
    }

    #[test]
    fn a_rom_of_another_size_is_refused() {
        assert!(Amiga::new(&[0; 1000]).is_err());
    }
```

- [ ] **Step 8: Implement `Amiga`.** `new` checks the ROM is 256 or 512 KB, builds `System`, calls
  `cpu.reset()`. `tick`:

```rust
    fn tick(&mut self, trace: &mut Trace) {
        if self.cpu.halted.is_some() {
            return;
        }
        let c = self.cycle;
        self.sys.cycle = c;
        self.sys.happened = Happened::default();
        self.sys.chipset(trace);           // Agnus, Denise, Paula, CIAs: grows task by task
        self.cpu.tick(&mut self.sys, trace, c);
        self.check_breakpoints();
        self.cycle += 1;
    }
```

  `System::chipset` does nothing yet. `retired()` is `self.cpu.retired`; `halted()` is
  `self.cpu.halted.clone()`. `save` writes `cycle`, the CPU, then `System`'s fields (not `rom`, not
  the memories); `restore` reads them in the same order. `memories()` is `vec![&self.sys.chip]`
  (Tasks 6 and 10 add `slots` and `frame`). `check_breakpoints` handles `Pc` (it stops on the tick where
  an instruction's program starts with `cpu.ird_pc == a`: detect it as `cpu.opcode()` becoming
  `Some` or `cpu.ird_pc` changing while it is `Some`; if `genesis/mod.rs` on the branch already has
  this check, do it the same way), `Read`, `Write`,
  `Unmapped` and `Custom` now; the others are matched in the tasks that produce their events.
  `Breakpoint::parse` accepts `pc:XXXXXX`, `read:A-B`, `write:A-B`, `irq:N` (1-7), `int:NAME` (the
  Paula source names of the spec's table, giving the bit), `custom:XXX`, `copper:XXXXXX`, `blit`,
  `line:N` (decimal), `unmapped`, and gives an error naming the string otherwise; test each form and
  one error.

- [ ] **Step 9: Write `tests/amiga_programs.rs`** with the hunk test that MAME already checks:

```rust
#[path = "common/amiga.rs"]
mod amiga_common;
use amiga_common::*;

#[test]
fn cpu_test_relocates_and_writes_what_mame_sees() {
    let m = run_frames("tests/emulator/amiga/cpu_test.s", 30);
    let got: Vec<u8> = (0..16).map(|i| m.sys.chip.read8(0x10000 + i)).collect();
    assert_eq!(got, [0x9A, 0xBC, 0x41, 0x4D, 0x49, 0x47, 0x41, 0x00, 0x12, 0x34, 0x42, 0x01, 0x00, 0x2D, 0x00, 0x06]);
}
```

  and add to `tests/common/amiga.rs`:

```rust
use necro_vm::amiga::Amiga;
use necro_vm::{Machine, Trace};

/// Assembles `path`, boots it through the ROM and runs `frames` frames (stops on a halt).
pub fn run_frames(path: &str, frames: u64) -> Amiga {
    let mut m = Amiga::new(&boot_rom(&assemble_amiga(path))).unwrap();
    let mut t = Trace::default();
    for _ in 0..frames * necro_vm::amiga::timing::TICKS_PER_FRAME {
        m.tick(&mut t);
        if let Some(h) = m.halted() {
            panic!("{path} halted: {h}");
        }
    }
    m
}
```

  (The expected bytes are the `EXPECT` line of `tests/emulator/amiga/cpu_test.s`.)

- [ ] **Step 10: Run.** `cargo test -p necro-vm amiga` and
  `cargo test -p necro-vm --release --test amiga_programs`. Expected: PASS.

- [ ] **Step 11: Format and commit.**
  `rustfmt --edition 2021 --config max_width=120,use_small_heuristics=Max crates/necro-vm/src/amiga/*.rs crates/necro-vm/tests/amiga_*.rs crates/necro-vm/tests/common/amiga.rs`
  `git commit -m "Add the Amiga 500 around the shared 68000: the bus with the reset overlay, chip RAM, the ROM, the CIAs' ports and the custom register file, booting hunk executables through the stand-in Kickstart"`

### Task 3: Hunk load addresses and source lines

**Files:**
- Create: `crates/necro-vm/src/amiga/hunks.rs`
- Test: in `hunks.rs`, and `crates/necro-vm/tests/amiga_programs.rs`

**Interfaces:**
- Produces:

```rust
/// Where the stand-in ROM puts each hunk: one after the other from LOAD.
pub const LOAD: u32 = 0x20000;
pub struct Hunks { pub bases: Vec<u32>, pub sizes: Vec<u32> }
impl Hunks {
    /// Parses a HUNK_HEADER as the ROM does. Errors on anything the ROM refuses (not a header,
    /// resident library names, a size with the extended memory-attribute flag).
    pub fn parse(exe: &[u8]) -> Result<Hunks, String>;
    /// The 68000's address for an address of the assembler's listing (hunk n listed at n << 24).
    pub fn runtime(&self, listing: u32) -> Option<u32>;
}
```

- [ ] **Step 1: Failing tests.** In `hunks.rs`, parse a hand-made header
  (`[0x3F3, 0, 2, 0, 1, 3, 2 | 1 << 30, ...]`) and check `bases == [0x20000, 0x2000C]`,
  `runtime(0x0100_0004) == Some(0x2_0010)`, `runtime(0x0200_0000) == None`. In
  `tests/amiga_programs.rs`, assemble `tests/emulator/amiga/sections_test.s`, take its listing
  (`assembler_for("amiga", ..).assemble_source(..)`'s `listing`), boot it, run 30 frames and check that
  for every listing entry of the code hunks the bytes at `runtime(entry.address)` in chip RAM equal
  the listing's bytes (`o.bytes` doesn't include them by address: compare with the hunk body from
  the executable at the entry's offset, skipping words that RELOC32 patches).

- [ ] **Step 2: Run, expect failures.** `cargo test -p necro-vm amiga::hunks`

- [ ] **Step 3: Implement** `parse` following `amiga_boot.s`'s loop (header, no names, count, first,
  last, sizes masked with `0x3FFF_FFFF`, longs × 4; `size >> 30 == 3` is an error) and `runtime`
  (`hunk = listing >> 24`, `offset = listing & 0xFF_FFFF`, `offset < sizes[hunk]`).

- [ ] **Step 4: Run.** Expected: PASS. **Step 5: Format and commit:**
  `git commit -m "Map the Amiga assembler's listing to where the stand-in Kickstart loads each hunk"`

### Task 4: The 8520 CIAs, with E-clock accesses

**Files:**
- Modify: `crates/necro-vm/src/amiga/cia.rs`, `crates/necro-vm/src/amiga/bus.rs`, `timing.rs`
- Test: in `cia.rs` and `bus.rs`

**Interfaces:**
- Produces:

```rust
pub struct Cia {
    pub pra: u8, pub prb: u8, pub ddra: u8, pub ddrb: u8,
    pub ta: u16, pub ta_latch: u16, pub tb: u16, pub tb_latch: u16,
    pub cra: u8, pub crb: u8,
    pub tod: u32, pub tod_latch: Option<u32>, pub tod_stopped: bool, pub alarm: u32,
    pub sdr: u8,
    pub icr: u8,       // requests (bits 0-4)
    pub mask: u8,      // enabled sources
    pub pins_a: u8,    // what drives port A's input pins
    pub pins_b: u8,
}
impl Cia {
    /// One E clock: the timers count (CNT is never pulsed on the A500 here).
    pub fn e_tick(&mut self);
    /// A TOD input pulse (CIA-A: once a frame; CIA-B: once a line).
    pub fn tod_tick(&mut self);
    pub fn read(&mut self, reg: u8) -> u8;     // side effects: ICR clear, TOD latch
    pub fn peek(&self, reg: u8) -> u8;         // without them
    pub fn write(&mut self, reg: u8, v: u8);
    /// The /IRQ line: a request that is also enabled.
    pub fn irq(&self) -> bool;
}
// timing.rs
/// The tick of the E clock's period (0-9) on which a CIA access completes. ESTIMATE: vAmiga.
pub const E_SYNC: u64 = 9;
/// Fewest ticks a CIA access waits past DTACK's sample. ESTIMATE: vAmiga.
pub const E_MIN_WAIT: u64 = 4;
```

- [ ] **Step 1: Failing tests** in `cia.rs`, one per behaviour, from the 8520 data sheet:

```rust
    #[test]
    fn timer_a_counts_e_clocks_and_reloads_from_its_latch_in_continuous_mode() {
        let mut c = Cia::default();
        c.write(4, 3); // TALO
        c.write(5, 0); // TAHI: stopped, so the counter loads
        c.write(0xE, 0x01); // CRA: START, continuous
        let mut underflows = 0;
        for _ in 0..8 {
            c.e_tick();
            underflows += c.icr & 1;
            c.icr = 0;
        }
        assert_eq!(underflows, 2, "3, 2, 1, 0 -> underflow, reload 3, ...");
    }

    #[test]
    fn writing_the_high_byte_starts_a_one_shot_timer() {
        let mut c = Cia::default();
        c.write(0xE, 0x08); // RUNMODE one-shot, stopped
        c.write(4, 2);
        c.write(5, 0);
        assert_eq!(c.cra & 1, 1, "the 8520 starts a one-shot timer on the high-byte write");
    }

    #[test]
    fn reading_icr_returns_and_clears_the_requests_with_bit_7_for_an_enabled_one() {
        let mut c = Cia::default();
        c.write(0xD, 0x81); // enable TA
        c.icr = 0x01;
        assert!(c.irq());
        assert_eq!(c.read(0xD), 0x81);
        assert_eq!(c.read(0xD), 0x00);
        assert!(!c.irq());
    }

    #[test]
    fn tod_latches_on_its_high_byte_and_stops_while_written() {
        let mut c = Cia::default();
        c.tod = 0x01_02_03;
        assert_eq!(c.read(0xA), 0x01);
        c.tod_tick();
        assert_eq!(c.read(9), 0x02);
        assert_eq!(c.read(8), 0x03, "latched until the low byte is read");
        assert_eq!(c.read(8), 0x04);
        c.write(0xA, 0);
        c.tod_tick();
        assert_eq!(c.tod, 0x00_02_04, "stopped by the high-byte write");
        c.write(8, 0);
        c.tod_tick();
        assert_eq!(c.tod, 0x00_02_01);
    }

    #[test]
    fn the_alarm_is_written_with_crb_bit_7_and_requests_bit_2() {
        let mut c = Cia::default();
        c.write(0xF, 0x80);
        c.write(0xA, 0);
        c.write(9, 0);
        c.write(8, 2);
        c.write(0xF, 0x00);
        c.write(8, 1);
        c.tod_tick();
        assert_eq!(c.icr & 4, 4);
    }
```

  Also: timer B counting timer A's underflows (CRB bits 6-5 = 10), force LOAD (bit 4, a strobe that
  reads back 0), and `peek` having no side effects.

- [ ] **Step 2: Run, expect failures.** **Step 3: Implement** the 8520 as its data sheet gives it.
  Writing a timer's low byte sets the latch; writing its high byte sets the latch and, when the
  timer is stopped, loads the counter (and in one-shot mode starts it). An underflow requests the
  timer's ICR bit, reloads from the latch and in one-shot mode clears START. The timers' start delay
  after START is taken as 0 E clocks here, marked `ESTIMATE` (Task 24). `Component` saves every field.

- [ ] **Step 4: E-clock accesses.** In `bus.rs`, a CIA access answers `Wait(HELD)` (with
  `wait_cause = Some("E clock")`) until `cycle % E_DIV == E_SYNC` and at least `E_MIN_WAIT` ticks
  have passed since its first `access` call (keep `cia_since: Option<u64>` in `System`, cleared on
  `Ready`). Test: an access starting at each of the ten phases completes on a tick with
  `cycle % 10 == 9`, never earlier than 4 ticks after it began. An interrupt acknowledge (`Kind::Iack`)
  is autovectored through VPA: the same wait, then `Ready(0xFFFF)`.

- [ ] **Step 5: Clock them.** `System::chipset` calls `e_tick()` on both CIAs when
  `cycle % E_DIV == 0`. CIA-A's TOD ticks at the start of each frame and CIA-B's at the start of each
  line: until Agnus exists (Task 6), compute both from `cycle` (`cycle % TICKS_PER_FRAME == 0`,
  `cycle % TICKS_PER_LINE == 0`); Task 6 replaces this with Agnus's beam.

- [ ] **Step 6: Wire the ports.** CIA-A `pins_a`: bit 0 OVL and bit 1 LED read back high when
  inputs; bits 2-5 (/CHNG, /WPRO, /TK0, /RDY) high (inactive); bits 6 and 7 the fire buttons, high
  (Task 14 drives them). CIA-B `pins_b` high.

- [ ] **Step 7: Run.** `cargo test -p necro-vm amiga`. Expected: PASS. **Step 8: Format and commit:**
  `git commit -m "Add the Amiga's 8520 CIAs: timers, TOD, alarm and ICR, clocked by the E clock, with accesses synchronised to it"`

### Task 5: Paula's interrupts and the 68000's levels

**Files:**
- Create: `crates/necro-vm/src/amiga/paula.rs`
- Modify: `bus.rs` (INTENA/INTREQ/INTENAR/INTREQR dispatch, `ipl()`), `mod.rs` (`Irq` breakpoint),
  `timing.rs`

**Interfaces:**
- Produces:

```rust
pub mod int {
    pub const TBE: u16 = 1 << 0; pub const DSKBLK: u16 = 1 << 1; pub const SOFT: u16 = 1 << 2;
    pub const PORTS: u16 = 1 << 3; pub const COPER: u16 = 1 << 4; pub const VERTB: u16 = 1 << 5;
    pub const BLIT: u16 = 1 << 6; pub const AUD0: u16 = 1 << 7; pub const RBF: u16 = 1 << 11;
    pub const DSKSYN: u16 = 1 << 12; pub const EXTER: u16 = 1 << 13; pub const INTEN: u16 = 1 << 14;
    pub const NAMES: [&str; 14] = ["TBE", "DSKBLK", "SOFT", "PORTS", "COPER", "VERTB", "BLIT",
        "AUD0", "AUD1", "AUD2", "AUD3", "RBF", "DSKSYN", "EXTER"];
}
pub struct Paula { pub intena: u16, pub intreq: u16, /* audio: Task 13 */ ipl_seen: u8, ipl_delay: u8 }
impl Paula {
    /// INTENA/INTREQ write: bit 15 set -> set the other bits given, clear -> clear them.
    pub fn write_intena(&mut self, v: u16);
    pub fn write_intreq(&mut self, v: u16);
    /// Raises a source (from the chipset).
    pub fn request(&mut self, bits: u16);
    /// The level the requested and enabled sources give now (0 if INTEN is off).
    pub fn level(&self) -> u8;
    /// Once per tick: the level on IPL follows `level()` after IPL_DELAY ticks.
    pub fn tick(&mut self, ports: bool, exter: bool);
    pub fn ipl(&self) -> u8;
}
// timing.rs
/// Ticks between Paula's level changing and the 68000 seeing it on IPL. ESTIMATE: vAmiga.
pub const IPL_DELAY: u8 = 2;
```

- [ ] **Step 1: Failing tests** in `paula.rs`: the level table (each source alone gives the spec's
  level; TBE+EXTER gives 6); nothing without INTEN; `write_intreq(0x8020)` sets VERTB,
  `write_intreq(0x0020)` clears it; `ipl()` follows `level()` exactly `IPL_DELAY` ticks later; the
  CIA lines are level-triggered (`tick(ports: true, ..)` keeps PORTS set while CIA-A's /IRQ is low:
  clearing PORTS in INTREQ with the line still low sets it again on the next tick).

- [ ] **Step 2: Run, expect failures. Step 3: Implement.** `bus.rs` dispatches `INTENA` ($09A),
  `INTREQ` ($09C) writes and `INTENAR` ($01C), `INTREQR` ($01E) reads (`INTENAR` has INTEN in bit 14).
  `System::chipset` calls `paula.tick(cia_a.irq(), cia_b.irq())` every tick; `ipl()` returns
  `paula.ipl()`. A point on `Lane::Irq` when a source is requested (`"VERTB"`) and when cleared.

- [ ] **Step 4: Test through the 68000.** A unit test in `mod.rs` with a hand-made ROM: vector $68
  (level 2) points at a handler that sets d1 and does `rte`; the ROM clears OVL, enables CIA-A timer
  A with a small count and `INTENA = $C008`, lowers the mask to 0 and loops. After 2,000 ticks d1 is
  set and the bus log (enable a `Trace::on()`, look for the `exception` point) shows a level-2
  interrupt taken. Machine `Irq(n)` breakpoint: stops when `cpu.last_exception` has vector `24 + n`.

- [ ] **Step 5: Run.** Expected: PASS. **Step 6: Format and commit:**
  `git commit -m "Add Paula's interrupt controller: INTENA, INTREQ and the six levels the 68000 sees, with the CIAs on levels 2 and 6"`

### Task 6: Agnus's beam, DMACON and the slot sequencer

**Files:**
- Create: `crates/necro-vm/src/amiga/agnus/mod.rs`
- Modify: `bus.rs` (VPOSR, VHPOSR, VPOSW, DMACON, DMACONR), `mod.rs` (`memories`), `timing.rs`

**Interfaces:**
- Produces:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner { Free, Refresh, Disk, Audio(u8), Sprite(u8), Bitplane(u8), Copper, Blitter, Cpu }
impl Owner {
    /// The byte the `slots` memory stores: Free 0, Refresh 1, Disk 2, Audio(0-3) 3-6,
    /// Sprite(0-7) 7-14, Bitplane(1-6) 15-20, Copper 21, Blitter 22, Cpu 23.
    pub fn code(self) -> u8;
    pub fn from_code(c: u8) -> Owner;
    pub fn name(self) -> String;   // "refresh", "audio 2", "sprite 5", "bitplane 3", "copper", "CPU"
}
pub struct Agnus {
    pub v: u16, pub h: u16, pub lof: bool, pub lace: bool,
    pub dmacon: u16,
    pub owner: Owner,            // this CCK's owner
    pub slots: PagedMem,         // 227 * 313 bytes: one frame of owners
    /* bitplanes, sprites, copper, blitter: later tasks */
}
impl Agnus {
    pub fn new() -> Agnus;
    /// Called on the first tick of each CCK: advances the beam, decides the owner, runs the DMA.
    pub fn cck(&mut self, cpu_wants: bool, chip: &mut PagedMem, events: &mut Events);
    pub fn dma(&self, bit: u16) -> bool;       // DMAEN and the bit
    pub fn vposr(&self) -> u16;                // LOF | Agnus ID 0 | V8
    pub fn vhposr(&self) -> u16;               // V7-0 | H8-1
}
/// What a CCK raised, for Paula and the bus (VERTB, COPER, BLIT; a new line; a new frame).
#[derive(Default)]
pub struct Events { pub request: u16, pub new_line: bool, pub new_frame: bool }
// timing.rs: the fixed slots (HRM Figure 6-9, "DMA time slot allocation"). ESTIMATE until Task 24.
pub const REFRESH_SLOTS: [u16; 4] = [0xE2, 0x01, 0x03, 0x05];
pub const DISK_SLOTS: [u16; 3] = [0x07, 0x09, 0x0B];
pub const AUDIO_SLOTS: [u16; 4] = [0x0D, 0x0F, 0x11, 0x13];
/// Sprite n fetches its two words at SPRITE_SLOT + 4n and SPRITE_SLOT + 4n + 2.
pub const SPRITE_SLOT: u16 = 0x15;
```

- [ ] **Step 1: Failing tests** in `agnus/mod.rs`:
  - the beam: after `227 * 313` calls of `cck`, `v` and `h` are back to 0 and `new_frame` was raised
    once; `new_line` 313 times; VERTB requested at `v == 0, h == 0`.
  - `vhposr()` at `v = 0x2C, h = 0x40` is `0x2C40`; `vposr()` at `v = 0x105` is `0x8001` with LOF.
  - with BPLCON0's LACE (Task 10 writes it; here set `lace = true`), frames alternate 313 and 312
    lines and LOF toggles.
  - the owner of `h = 0x01` is `Refresh`, of `0x07` `Disk` only with DSKEN (disk DMA never runs in
    this milestone: `Disk` is never the owner, and its slots are `Free`), of `0x0D` `Free` while
    audio is idle.
  - `slots` holds each CCK's owner code at `v * 227 + h`.
  - DMACON: `$8200 | $0100` sets DMAEN and BPLEN; `$0100` clears BPLEN; DMACONR reads them back with
    BBUSY (bit 14) and BZERO (bit 13) from the blitter (0 until Task 9).

- [ ] **Step 2: Run, expect failures. Step 3: Implement.** The beam advances first in `cck`, then
  the owner is decided in priority order: refresh slot → `Refresh`; audio slot of a channel whose
  DMA wants a word (Task 13) → `Audio(n)`; sprite slot (Task 12) → `Sprite(n)`; bitplane fetch
  (Task 7) → `Bitplane(n)`; even `h` and the copper wants it (Task 8) → `Copper`; the blitter wants it
  (Task 9) → `Blitter`; even `h` and `cpu_wants` → `Cpu`; else `Free`. Record the owner in `slots`
  and as a run on `Lane::Slots` (key = owner code, text = the owner's name: `"refresh"`,
  `"bitplane 3"`, `"CPU"`). A run on `Lane::Line` per line: `"line 44"`, kind `"vblank"` for lines
  0-25 and `"line"` after.

- [ ] **Step 4: Wire it.** `System` gains `pub agnus: Agnus`; `System::chipset` calls
  `agnus.cck(...)` when `cycle % 2 == 0`, passes `events.request` to `paula.request`, and ticks the
  CIAs' TOD from `new_frame` and `new_line` instead of `cycle`. `memories()` becomes
  `vec![&self.sys.chip, &self.sys.agnus.slots]` (and `_mut`). The VPOSR/VHPOSR/VPOSW/DMACON/DMACONR
  dispatch goes in `bus.rs`. The `Line(n)` breakpoint stops when `new_line` and `v == n`.

- [ ] **Step 5: Run.** `cargo test -p necro-vm amiga`. Expected: PASS. **Step 6: Format and commit:**
  `git commit -m "Add Agnus's beam, DMACON and the slot sequencer, recording each colour clock's owner in a frame-sized slot map"`

### Task 7: Bitplane fetches and the 68000's contention

**Files:**
- Create: `crates/necro-vm/src/amiga/agnus/bitplanes.rs`
- Modify: `agnus/mod.rs`, `bus.rs` (contention; BPLxPT, BPLxMOD, DDFSTRT, DDFSTOP, DIWSTRT, DIWSTOP,
  BPLCON0's BPU and HIRES as Agnus sees them)
- Create: `tests/vm/amiga/cpu_contention.s`; modify `crates/necro-vm/tests/amiga_programs.rs`

**Interfaces:**
- Produces:

```rust
pub struct Bitplanes {
    pub pt: [u32; 6], pub mod1: i16, pub mod2: i16,
    pub ddfstrt: u16, pub ddfstop: u16, pub diwstrt: u16, pub diwstop: u16,
    pub bpu: u8, pub hires: bool,
    /* fetching: whether this line fetches, the unit counter */
}
impl Bitplanes {
    /// The plane (1-6) fetched at CCK h on line v, if any.
    pub fn fetch_at(&self, v: u16, h: u16) -> Option<u8>;
}
/// Low-res fetch unit: the plane at each of its 8 CCKs (0 = none). HRM, "Bitplane DMA".
pub const LORES_ORDER: [u8; 8] = [0, 4, 6, 2, 0, 3, 5, 1];
/// High-res fetch unit of 4 CCKs.
pub const HIRES_ORDER: [u8; 4] = [4, 2, 3, 1];
// agnus/mod.rs: a fetched word goes to Denise
pub struct Fetched { pub plane: u8, pub word: u16 }   // in Events: `pub bpl: Option<Fetched>`
```

- [ ] **Step 1: Failing tests** in `bitplanes.rs`:
  - standard low-res screen (DDFSTRT $38, DDFSTOP $D0, 4 planes, DIW $2C81-$2CC1): on line $2C
    the fetches are at `$38 + 8k + {1, 3, 5, 7}` for k in 0..20 (20 words per plane = 320 pixels:
    `(DDFSTOP - DDFSTRT) / 8 + 1`), planes in the order 4, 2, 3, 1; nothing on line $2B or $12C
    (DIWSTOP's vertical $2C with V8 = NOT V7 is $12C).
  - 6 planes: planes 6 and 5 at `$38 + 8k + 2` and `+ 6` (even CCKs).
  - high-res, 4 planes, DDFSTRT $3C, DDFSTOP $D4: units of 4 CCKs, order 4, 2, 3, 1.
  - after a line's last fetch, odd planes' pointers advance by BPL1MOD and even planes' by BPL2MOD
    (signed).

- [ ] **Step 2: Run, expect failures. Step 3: Implement** `fetch_at` and the pointer update; in
  `Agnus::cck` a `Bitplane(n)` owner reads `be16(chip, pt[n-1])`, adds 2, and returns it in
  `Events::bpl` (Task 10 consumes it).

- [ ] **Step 4: Contention.** `System` keeps `cpu_wants: bool` (set when a chip-bus access answers
  `Wait`, cleared on `Ready`) and passes it to `agnus.cck`. `access` for chip RAM and the custom
  registers answers `Ready` only when `cycle % 2 == 0` and `agnus.owner == Owner::Cpu`; otherwise
  `Wait(HELD)` with `wait_cause` set to the owner's cause (`"bitplane DMA"` etc.) or `"even cycle"`.
  Unit tests in `bus.rs`: a chip read starting on an odd CCK waits for the next even CCK; with 6
  low-res planes a read landing on a plane-5 slot waits two more ticks; ROM and open-bus reads never
  wait.

- [ ] **Step 5: A test program.** `tests/vm/amiga/cpu_contention.s` (Motorola style, as the
  examples; results at `RESULT equ $10000`, `rsreset` fields, `$600D` in the first word when every
  check passes, otherwise the number of the first failing check): enter supervisor with `trap #0`,
  switch off DMA and interrupts, then for each of 0, 4, 5 and 6 low-res planes (bitplane DMA on, the
  standard window, planes pointing at a cleared buffer) wait for line $40, run a loop of 64
  `move.w (a0),d0` from chip RAM, read VHPOSR before and after, and store the elapsed CCKs (lines ×
  227 + h) in the result block. Checks inside the program: 4 planes cost the same as 0; 5 and 6
  planes cost more than 4. The Rust test (`amiga_programs.rs`) runs it 10 frames, asserts `$600D`,
  and prints the four measurements (Task 24 compares them with vAmiga).

- [ ] **Step 6: Run.** `cargo test -p necro-vm amiga` and
  `cargo test -p necro-vm --release --test amiga_programs`. Expected: PASS.
  **Step 7: Format and commit:**
  `git commit -m "Fetch the Amiga's bitplanes in their documented slots, and make the 68000 wait for the even colour clocks DMA leaves it"`

### Task 8: The copper

**Files:**
- Create: `crates/necro-vm/src/amiga/agnus/copper.rs`
- Modify: `agnus/mod.rs`, `bus.rs` (COP1LC, COP2LC, COPJMP1, COPJMP2, COPCON), `mod.rs`
  (`Copper` breakpoint), `timing.rs`
- Create: `tests/vm/amiga/copper.s`

**Interfaces:**
- Produces:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopState { Fetch1, Fetch2, Waiting, Wake(u8), Stopped }
pub struct Copper {
    pub lc1: u32, pub lc2: u32, pub pc: u32, pub danger: bool,
    pub ir1: u16, pub ir2: u16, pub state: CopState,
    pub skip: bool,                 // a SKIP matched: the next MOVE is skipped
}
impl Copper {
    pub fn wants(&self, v: u16, h: u16, blitter_busy: bool) -> bool;
    /// Runs the copper's half of a CCK it owns: a fetch, and a MOVE's write as `Some((reg, value))`.
    pub fn cycle(&mut self, chip: &PagedMem) -> Option<(u16, u16)>;
    /// The beam position matches a WAIT's (or SKIP's) masked position.
    pub fn matches(v: u16, h: u16, ir1: u16, ir2: u16, blitter_busy: bool) -> bool;
    pub fn jump(&mut self, which: u8);         // COPJMP1/2, and COP1LC at every vertical blank
}
// timing.rs
/// CCKs between a WAIT matching and the copper's next fetch. ESTIMATE: vAmiga.
pub const COPPER_WAKE: u8 = 2;
```

- [ ] **Step 1: Failing tests** in `copper.rs`:

```rust
    #[test]
    fn a_wait_compares_the_masked_beam_position_vertical_first() {
        // WAIT v=$2C h=$40 (first word $2C41), full masks (second word $FFFE)
        assert!(!Copper::matches(0x2B, 0xE0, 0x2C41, 0xFFFE, false));
        assert!(!Copper::matches(0x2C, 0x3E, 0x2C41, 0xFFFE, false));
        assert!(Copper::matches(0x2C, 0x40, 0x2C41, 0xFFFE, false));
        assert!(Copper::matches(0x2D, 0x00, 0x2C41, 0xFFFE, false));
        // the horizontal mask off: any h on line $2C
        assert!(Copper::matches(0x2C, 0x00, 0x2C41, 0xFF00, false));
        // BFD clear: the blitter must be finished too
        assert!(!Copper::matches(0x2D, 0x00, 0x2C41, 0x7FFE, true));
        assert!(Copper::matches(0x2D, 0x00, 0x2C41, 0xFFFE, true));
    }

    #[test]
    fn lines_past_255_compare_their_low_eight_bits() {
        assert!(!Copper::matches(0x100, 0x10, 0xFFDF, 0xFFFE, false), "line 256 reads as 0");
        assert!(Copper::matches(0xFF, 0xDE, 0xFFDF, 0xFFFE, false));
    }
```

  And a list run on a chip RAM buffer through `Agnus::cck` (bitplanes off, copper on):
  `MOVE COLOR00,$0F00; WAIT $2C07,$FFFE; MOVE COLOR00,$00F0; WAIT $FFFF,$FFFE` produces the two
  writes, the second no earlier than line $2C, h $06 + the wake-up; a MOVE to $03E (below $40) stops
  the copper; a MOVE to $040 (BLTCON0) stops it without COPCON's danger bit and is done with it; a
  SKIP that matches skips the following MOVE; COPJMP2 restarts at COP2LC; at line 0 the copper
  restarts at COP1LC.

- [ ] **Step 2: Run, expect failures. Step 3: Implement.** First word bit 0 = 0 is a MOVE (register
  `ir1 & 0x1FE`, data `ir2`); bit 0 = 1 is a WAIT (`ir2` bit 0 = 0) or SKIP (`ir2` bit 0 = 1). The
  compare: `vm = 0x80 | (ir2 >> 8 & 0x7F)`, `hm = ir2 & 0xFE`,
  `beam = (v & 0xFF & vm) << 8 | (h & hm)`, `pos = ((ir1 >> 8) & vm) << 8 | (ir1 & hm)`, match when
  `beam >= pos` and (BFD set or the blitter is not busy). The copper fetches only on even CCKs.
  `Agnus::cck` gives it the slot (its priority from Task 6), and a MOVE's write goes through the same
  custom register dispatch as a 68000 write (`System::write_custom(reg, value, by_copper: true)`):
  move the dispatch from `access` into that function in this task. COPER is requested by a MOVE to
  INTREQ like any write. The `Copper(addr)` breakpoint stops when the copper fetches its first word
  at `addr`.

- [ ] **Step 4: A test program.** `tests/vm/amiga/copper.s`: a list that writes COLOR00 at four
  positions and moves to INTREQ (`$8010`, COPER) at line $80; a level-3 handler (entered through the
  vector at $6C, set from supervisor mode) stores VHPOSR. The program checks the handler ran once per
  frame for 3 frames, and stores the VHPOSR values for Task 24. The Rust test also checks the four
  COLOR00 writes by reading `sys.custom[0x180 / 2]` after each with a `custom:180` breakpoint and
  the beam position.

- [ ] **Step 5: Run.** Expected: PASS. **Step 6: Format and commit:**
  `git commit -m "Add the copper: MOVE, WAIT and SKIP on even colour clocks, the danger bit, both jump registers and the restart at every vertical blank"`

### Task 9: The blitter in area mode

**Files:**
- Create: `crates/necro-vm/src/amiga/agnus/blitter.rs`
- Modify: `agnus/mod.rs`, `bus.rs` (every BLTxxx register, BLTSIZE starting the blit; DMACONR's
  BBUSY and BZERO), `mod.rs` (`Blit` breakpoint), `timing.rs`
- Create: `tests/vm/amiga/blitter.s`

**Interfaces:**
- Produces:

```rust
pub struct Blitter {
    pub con0: u16, pub con1: u16, pub afwm: u16, pub alwm: u16,
    pub pt: [u32; 4],              // A, B, C, D
    pub modulo: [i16; 4],
    pub dat: [u16; 3],             // A, B, C (BLTxDAT)
    pub width: u16, pub height: u16,  // from BLTSIZE: width in words (1-64), height (1-1024)
    pub busy: bool, pub zero: bool,
    /* progress: word x, row y, the pattern position, the A and B previous words, the pending D */
}
impl Blitter {
    pub fn start(&mut self, bltsize: u16);
    /// The blitter wants this CCK (it is busy and the pattern's slot is a channel cycle or an idle
    /// one it still occupies).
    pub fn wants(&self) -> bool;
    /// Runs one blitter cycle; a D write goes to chip RAM here. Returns true when the blit ends.
    pub fn cycle(&mut self, chip: &mut PagedMem) -> bool;
    /// The word D gets: the minterm of A (shifted, masked), B (shifted) and C.
    pub fn minterm(lf: u8, a: u16, b: u16, c: u16) -> u16;
}
/// Each channel combination's cycles per word (BLTCON0 bits 11-8 = USEA..USED), as the HRM's
/// "Typical blitter cycle sequence" table gives them; '-' is a cycle with no channel. D's cycle
/// writes the previous word's result, so the first pass's D is idle and one more D follows the
/// last word. ESTIMATE where vAmiga differs (Task 24).
pub const PATTERN: [&str; 16] = [
    "--", "D-", "C-", "C-D", "B-", "B-D", "BC-", "BC-D",
    "A-", "AD", "AC", "ACD", "AB-", "ABD", "ABC", "ABCD",
];
```

- [ ] **Step 1: Failing tests** in `blitter.rs`:
  - `minterm`: for every `lf` 0-255 and a/b/c in {0x0000, 0xFFFF, 0xF0F0, 0xCCCC, 0xAAAA}, the result
    equals the reference `(0..16).fold(0, |r, bit| ...)` that, for each bit, takes
    `lf >> (a_bit << 2 | b_bit << 1 | c_bit) & 1`. (A test-local reference function.)
  - a copy A → D of a 2-word × 3-row block (USEA|USED, LF = $F0) with modulos copies exactly, sets
    BZERO false, and takes `2 * 3 * 2 + 1` cycles by `PATTERN[9]`.
  - the shift: ASH = 4 shifts the source right by 4 across words, with the previous A word's low
    bits shifted in; BSH the same for B.
  - the masks: AFWM on the first word of each row, ALWM on the last, both on a one-word-wide blit.
  - descending mode (BLTCON1 bit 1): pointers decrease, the shift goes left, the masks still apply
    to the first and last word processed.
  - BZERO is true after a blit that produced only zero words.
  - BBUSY reads set from the CCK after the BLTSIZE write (`BBUSY_DELAY` CCKs in `timing.rs`, 1,
    `ESTIMATE`): the HRM advises testing it twice for this reason.

- [ ] **Step 2: Run, expect failures. Step 3: Implement** word by word: for each word read the
  enabled channels at their pattern cycles (`be16` at the pointer, the pointer += 2, or -= 2
  descending), compute `A' = ((prev_a << 16 | a & mask) >> ash) & 0xFFFF` (left shift in descending),
  `B'` the same with `bsh`, `D = minterm(con0 as u8, A', B', C)`, write the previous D at the D cycle,
  add each channel's modulo at the end of a row. `busy` is set by `start` and cleared after the final
  D; BLIT is requested then (`Events::request |= int::BLIT`). DMACONR's BBUSY reads `busy`.

- [ ] **Step 4: Priority with the 68000.** In `Agnus::cck`, the blitter takes a free CCK it wants;
  with DMACON's BLTPRI clear, if `cpu_wants` has been true for the last 3 CCKs the blitter didn't
  get them (keep a counter in `Agnus`), the CCK goes to the CPU instead. A unit test drives
  `Agnus::cck` with `cpu_wants = true` throughout a long blit: with BLTPRI clear the CPU gets every
  fourth CCK the blitter wanted; with BLTPRI set it gets none until the blit ends.

- [ ] **Step 5: A test program.** `tests/vm/amiga/blitter.s`: copies, a cookie-cut with A as a mask
  over B and C (LF = $CA), a shifted copy, a descending copy, each followed by a check of chip RAM in
  the program; a blit while the 68000 polls DMACONR, storing the number of polls until BBUSY clears
  (Task 24 compares it). Result `$600D`.

- [ ] **Step 6: Run.** Expected: PASS. **Step 7: Format and commit:**
  `git commit -m "Add the blitter's area mode cycle by cycle: shifts, masks, minterms, descending blits, BZERO, BBUSY and its priority against the 68000"`

### Task 10: The blitter's fill and line modes

**Files:**
- Modify: `crates/necro-vm/src/amiga/agnus/blitter.rs`
- Create: `tests/vm/amiga/blitter_fill.s`, `tests/vm/amiga/blitter_line.s`

- [ ] **Step 1: Failing tests** in `blitter.rs`:
  - inclusive fill (BLTCON1 bit 3, descending as the HRM requires): a row with bits set at columns 3
    and 9 fills columns 3-9; exclusive fill (bit 4) fills 4-9 (the HRM's figure: the right edge
    stays, the left one is cleared); FCI (bit 2) starts each row filled. The fill carries across the
    words of a row from the rightmost word leftwards and restarts with FCI on each row.
  - line mode: for each of the 8 octants, a line from (10, 10) to an end point in that octant drawn
    with the register setup of the HRM's line-drawing example (BLTCON0 = `$0B4A | shift << 12`,
    BLTCON1 = `octant code | SIGN | 1`, BLTAPTL = `4*dy - 2*dx`, BLTAMOD = `4*(dy - dx)`,
    BLTBMOD = `4*dy`, BLTSIZE = `(dx + 1) << 6 | 2`, BLTADAT = $8000, BLTBDAT = $FFFF, AFWM = ALWM =
    $FFFF, with dx the major and dy the minor delta) sets exactly the pixels a test-local Bresenham
    sets, XORed into a cleared 40-byte-wide plane. SING (bit 1) sets one pixel per row. BLTBDAT's
    texture, rotated by BSH, leaves gaps where its bits are 0.

- [ ] **Step 2: Run, expect failures. Step 3: Implement** fill (a carry bit per row, applied to D
  before the write) and line mode as the HRM describes it: the A pointer register as the decision
  accumulator, the C and D pointers stepping by the modulo of the plane, the octant bits SUD, SUL
  and AUL choosing the steps, 4 cycles per pixel (`"C-D-"`, `ESTIMATE`).

- [ ] **Step 4: Test programs.** `blitter_fill.s` fills two outlines and checks the rows;
  `blitter_line.s` draws a star of 16 lines (two per octant) and checks a checksum of the plane
  against the value a 68000 Bresenham loop in the same program computes in another buffer. Both
  `$600D`.

- [ ] **Step 5: Run.** Expected: PASS. **Step 6: Format and commit:**
  `git commit -m "Add the blitter's area fill, inclusive and exclusive, and its line mode in every octant"`

### Task 11: Denise: bitplanes, colours and the frame buffer

**Files:**
- Create: `crates/necro-vm/src/amiga/denise.rs`
- Modify: `bus.rs` (BPLCON0-2, BPL1DAT-BPL6DAT, COLOR00-31, DIWSTRT/DIWSTOP as Denise sees them),
  `mod.rs` (`memories`), `timing.rs`
- Create: `tests/vm/amiga/denise.s`

**Interfaces:**
- Produces:

```rust
pub struct Denise {
    pub bplcon0: u16, pub bplcon1: u16, pub bplcon2: u16,
    pub bpldat: [u16; 6],
    pub color: [u16; 32],
    pub diwstrt: u16, pub diwstop: u16,
    pub frame: PagedMem,              // FRAME_W * FRAME_H * 2 bytes, 12-bit colours, little-endian
    /* shifters, scroll delay lines, the HAM hold colour, the lores pixel counter */
}
impl Denise {
    /// A BPLxDAT write (by DMA or the 68000); BPL1DAT loads every plane into the shifters.
    pub fn write_bpldat(&mut self, plane: u8, v: u16);
    /// One tick: outputs one low-res pixel (two high-res) at beam (v, h, half).
    pub fn tick(&mut self, v: u16, h: u16, half: bool, lof: bool);
    pub fn pixel(&self, x: usize, y: usize) -> u16;
}
// timing.rs
/// Low-res pixels from the CCK a fetch unit starts on to the first pixel it shows:
/// HRM, "DDFSTRT = HSTART / 2 - 8.5" for low-res, so pixel = 2 * DDFSTRT + 17.
pub const DDF_TO_PIXEL: u16 = 17;
/// The frame buffer: low-res pixel positions FRAME_X0.. (in DIW units) and lines FRAME_Y0..,
/// two high-res columns per low-res pixel and two rows per line.
pub const FRAME_X0: u16 = 0x3C;
pub const FRAME_LORES: usize = 400;
pub const FRAME_Y0: u16 = 0x1A;
pub const FRAME_LINES: usize = 286;
pub const FRAME_W: usize = FRAME_LORES * 2;
pub const FRAME_H: usize = FRAME_LINES * 2;
```

- [ ] **Step 1: Failing tests** in `denise.rs`, driving `write_bpldat` and `tick` directly:
  - one plane, the standard window: a fetch unit loaded at DDFSTRT $38 shows its first pixel at
    DIW position $81 (`2 * $38 + DDF_TO_PIXEL`), MSB first; COLOR01 where the bit is 1, COLOR00
    elsewhere and outside the window.
  - BPLCON1's PF1 delay of 3 moves the odd planes' pixels 3 low-res pixels right; PF2 the even ones.
  - 6 planes in EHB: colour 32-63 is colour n-32 halved (`(c >> 1) & 0x777`).
  - HAM6: control bits 00 take COLOR(n), 01 modify blue, 10 red, 11 green, from the previous pixel.
  - dual playfield: planes 1, 3, 5 make PF1 (colours 0-7), planes 2, 4, 6 PF2 (colours 8-15); PF2PRI
    puts PF2 in front; transparent (0) pixels show the other playfield.
  - high-res: two pixels per tick.
  - a COLOR00 write in the middle of a line changes the pixels from the one where it lands.
  - interlace: on a long frame the line fills its odd row, on a short frame its even row; without
    interlace both rows.

- [ ] **Step 2: Run, expect failures. Step 3: Implement.** Keep, per plane, a 16-bit shifter and a
  delay line of 16 low-res pixels (the scroll); `write_bpldat(1, ..)` copies every `bpldat` into the
  shifters after the playfield's delay. The low-res pixel counter is `2 * h + half` (in DIW units
  with the offset implied by `DDF_TO_PIXEL`). The window: horizontally
  `(diwstrt & 0xFF) <= x < ((diwstop & 0xFF) | 0x100)`; vertically `vstart <= v < vstop` with
  `vstart = diwstrt >> 8` and `vstop = (diwstop >> 8) | ((!diwstop >> 15) & 1) << 8` (DIWSTOP's
  V8 is the inverse of its V7).
  Pixels go into `frame` at `((y - FRAME_Y0) * 2 + row) * FRAME_W + (x - FRAME_X0) * 2` as two bytes,
  skipped outside the buffer. `System::chipset` calls `denise.tick` every tick after Agnus, and
  `Events::bpl` goes to `write_bpldat`. `memories()` adds `&self.sys.denise.frame`.

- [ ] **Step 4: A test program.** `tests/vm/amiga/denise.s` draws known scenes (a 4-plane colour bar
  chart, an EHB gradient, a HAM ramp, a dual playfield overlap, a copper split of COLOR00 at h $80),
  one per frame. The Rust test checks the frame buffer's hash after each frame, and samples a few
  pixels with exact expected colours (the bar chart's bars, the HAM ramp's ends, the two halves of the
  split line) so a wrong hash shows where it went wrong.

- [ ] **Step 5: Run.** Expected: PASS. **Step 6: Format and commit:**
  `git commit -m "Add Denise: bitplanes shifted out pixel by pixel with scroll, EHB, HAM, dual playfield, interlace and mid-line register writes, into a frame buffer"`

### Task 12: Sprites and collisions

**Files:**
- Create: `crates/necro-vm/src/amiga/agnus/sprites.rs`
- Modify: `agnus/mod.rs`, `denise.rs`, `bus.rs` (SPRxPT, SPRxPOS, SPRxCTL, SPRxDATA, SPRxDATB, CLXCON,
  CLXDAT)
- Create: `tests/vm/amiga/sprites.s`

**Interfaces:**
- Produces:

```rust
// agnus/sprites.rs
pub struct SpriteDma { pub pt: [u32; 8], pub vstart: [u16; 8], pub vstop: [u16; 8], pub state: [SprState; 8] }
pub enum SprState { Control, Waiting, Data, Done }
// a fetch goes to Denise as Events::spr: Option<(u8 /*sprite*/, u16 /*register: 0 POS 1 CTL 2 DATA 3 DATB*/, u16)>
// denise.rs
pub struct Sprite { pub pos: u16, pub ctl: u16, pub data: u16, pub datb: u16, pub armed: bool }
impl Denise {
    pub fn write_sprite(&mut self, n: u8, reg: u8, v: u16);
    pub fn clxdat(&mut self) -> u16;    // read clears
}
```

- [ ] **Step 1: Failing tests:**
  - Agnus: sprite 0 with a list at a chip address: on the first line DMA is allowed for sprites
    (line $19, ESTIMATE) the control words are fetched at `SPRITE_SLOT` and `+2`; from VSTART the data
    words each line; at VSTOP the next control words; a control pair of 0 ends the list.
  - Denise: writing DATA arms, CTL disarms; an armed sprite shows its 16 pixels from HSTART (POS bits
    7-0 and CTL bit 0, low-res units), colours 16-31 in pairs (sprite n uses 17 + 4*(n/2) .. +2);
    pixel value 0 is transparent; an attached pair (CTL bit 7 on the odd sprite) gives 15 colours from
    16-31; lower-numbered sprites are in front; BPLCON2's PF1P/PF2P put playfields in front of sprite
    pairs.
  - collisions: CLXCON's enables; an overlap of sprite 0 and plane 1 sets CLXDAT bit 1; reading
    CLXDAT clears it.

- [ ] **Step 2: Run, expect failures. Step 3: Implement** as the HRM's "Sprites" chapter gives it.

- [ ] **Step 4: A test program.** `tests/vm/amiga/sprites.s`: 8 sprites in a row, an attached pair,
  a sprite reused further down the screen, a collision with a playfield. Checks: frame hash and CLXDAT
  values stored by the program.

- [ ] **Step 5: Run.** Expected: PASS. **Step 6: Format and commit:**
  `git commit -m "Add the Amiga's sprites: DMA in their slots, eight sprites with attached pairs and priorities, and collision detection"`

### Task 13: Paula's audio, and the sound it makes

**Files:**
- Modify: `crates/necro-vm/src/amiga/paula.rs`, `agnus/mod.rs` (audio slots), `bus.rs`
  (AUDxLC, AUDxLEN, AUDxPER, AUDxVOL, AUDxDAT, ADKCON, ADKCONR), `mod.rs` (`take_sample`,
  `samples_before`), `timing.rs`
- Create: `tests/vm/amiga/audio.s`

**Interfaces:**
- Produces:

```rust
pub struct Channel {
    pub lc: u32, pub len: u16, pub per: u16, pub vol: u8, pub dat: u16,
    pub pt: u32, pub left: u16, pub count: u16,
    pub state: u8,              // the HRM's audio state machine: 0, 1, 5, 2, 3
    pub output: i8,             // the byte on the DAC now
    pub wants_dma: bool,
}
impl Paula {
    pub fn audio_cck(&mut self, dmacon: u16, events: &mut u16 /* AUDx requests */);
    pub fn audio_word(&mut self, ch: usize, word: u16);   // a DMA fetch delivered
    /// Once per tick: accumulates the box filter; Some(sample) every SAMPLE_TICKS ticks.
    pub fn sample_tick(&mut self) -> Option<(i16, i16)>;
}
// timing.rs
/// Ticks per output sample: 7,093,790 / 161 = 44,061 Hz.
pub const SAMPLE_TICKS: u64 = 161;
```

- [ ] **Step 1: Failing tests** in `paula.rs`:
  - DMA start: setting AUD0EN with LEN = 2, PER = 200 requests a word at the next audio slot, raises
    AUD0 at the start of the block (the HRM: the interrupt comes when the location and length have
    been copied, so the program can set the next block's), outputs the high byte for PER CCKs then the
    low byte, and reloads LC and LEN after LEN words, raising AUD0 again.
  - direct mode (AUD0EN off): a write to AUD0DAT plays its two bytes and raises AUD0 after each word.
  - volume: output × volume (0-64); ADKCON's USE0V1 makes channel 0's words set channel 1's volume
    instead of playing.
  - the mix: channel 0 alone at +127, volume 64 gives a left sample of `2 * 127 * 64` and right 0;
    channels 0 and 3 add on the left.
  - the box filter: a channel switching from +100 to -100 halfway through a sample's 161 ticks gives
    the average.

- [ ] **Step 2: Run, expect failures. Step 3: Implement** the HRM's audio state machine per channel.
  `Agnus::cck` gives an audio slot to channel n when `paula.ch[n].wants_dma` and AUDnEN; the word
  goes to `audio_word`. `Amiga::take_sample` returns the last `sample_tick` result;
  `samples_before(cycle)` is `(cycle / SAMPLE_TICKS) as usize`. Runs on `Lane::Audio`: each channel's
  block (`"ch0 block 0102A0, 512 words, period 428"`).

- [ ] **Step 4: A test program.** `tests/vm/amiga/audio.s`: plays a known 32-byte waveform on each
  channel at different periods and volumes for 5 frames, with an AUD0 handler counting blocks. The
  Rust test checks the block count stored by the program and a hash of the samples
  (`take_sample` collected every tick).

- [ ] **Step 5: Run.** Expected: PASS. **Step 6: Format and commit:**
  `git commit -m "Add Paula's four audio channels with DMA, direct mode, modulation and their interrupts, mixed into 44 kHz stereo samples"`

### Task 14: The joystick and the mouse

**Files:**
- Create: `crates/necro-vm/src/amiga/input.rs`
- Modify: `bus.rs` (JOY0DAT, JOY1DAT, JOYTEST, POTGO, POTGOR, POT0DAT, POT1DAT; CIA-A pins 6-7),
  `mod.rs` (`input`)
- Create: `tests/vm/amiga/input.s`

**Interfaces:**
- Produces:

```rust
pub struct Input { pub joy: u8, pub mouse_x: u8, pub mouse_y: u8, pub lmb: bool, pub rmb: bool, pub potgo: u16 }
/// Machine::input(port, value):
///   port 0, the mouse: bits 7-0 dx (i8), bits 15-8 dy (i8), bit 16 left button, bit 17 right.
///   port 1, the joystick: bit 0 up, 1 down, 2 left, 3 right, 4 fire.
impl Input {
    pub fn apply(&mut self, port: u32, value: u32);
    pub fn joy0dat(&self) -> u16;   // mouse counters
    pub fn joy1dat(&self) -> u16;   // joystick: right = bit 1, left = bit 9, bit 8 = up ^ left, bit 0 = down ^ right
    pub fn potgor(&self) -> u16;    // bit 10: right button (0 pressed) unless POTGO drives it
    pub fn fire_bits(&self) -> u8;  // CIA-A PA7 (port 2 fire), PA6 (port 1 fire = LMB), active low
}
```

- [ ] **Step 1: Failing tests:** every joystick direction alone and the diagonals give the HRM's
  JOY1DAT bits; mouse deltas move the counters and wrap at 8 bits; JOYTEST writes both counters;
  the buttons read low in CIA-A PRA bits 6-7 and POTGOR bit 10; POTGO with OUTLY set and DATLY
  written reads that bit back instead.

- [ ] **Step 2: Run, expect failures. Step 3: Implement.** `Machine::input` calls `apply` and records
  a point on `Lane::Pad` (`"joystick up fire"`, `"mouse +3,-1 left"`); CIA-A's `pins_a` takes
  `fire_bits()` every tick.

- [ ] **Step 4: A test program.** `tests/vm/amiga/input.s` reads JOY1DAT, JOY0DAT, CIA-A PRA and
  POTGOR once a frame into a ring of results. The Rust test feeds `input` at known frames (through
  the machine, between frames) and checks the ring.

- [ ] **Step 5: Run.** Expected: PASS. **Step 6: Format and commit:**
  `git commit -m "Add a joystick in port 2 and a mouse in port 1, through the Amiga's counters, CIA-A and POTGOR"`

### Task 15: The state JSON and the rest of the breakpoints

**Files:**
- Create: `crates/necro-vm/src/amiga/state.rs`
- Modify: `mod.rs` (breakpoints `Int`, `Copper`, `Blit`, `Line`, `Irq` all checked)

**Interfaces:**
- Produces: `pub fn state_json(m: &Amiga, line_of: &dyn Fn(u32) -> Option<u32>) -> String` with the
  spec's "WASM API" fields, built with `crate::json::{obj, arr, str, hex}`: `machine: "amiga"`;
  `cpu` (the shape the Mega Drive's `genesis/state.rs` gives for its 68000 when that file exists on
  master; until then `d`, `a`, `usp`, `ssp`, `sr`, `flags`, `pc`, `ird`, `irc`, `instr`, `line`,
  `bus`, `wait`); `beam` (`v`, `h`, `lof`); `dmacon` (each bit by name); `owner`; `copper` (`pc`,
  `state`, `waiting_for`); `blitter` (registers, `busy`, `zero`, `x`, `y`, `channel`); `denise`
  (`bplcon0-2` decoded, `diw`, `ddf`, `colors`, `sprites`); `paula` (`intena`, `intreq` by name,
  `channels`); `cia_a`, `cia_b` (ports, timers, TOD, ICR, mask); `overlay`; `input`.

- [ ] **Step 1: Failing test:** after booting `examples/amiga/copperlist.s` for 2 frames, the JSON
  parses (use a minimal test-local check: balanced braces and the keys above present as `"key":`),
  `"machine":"amiga"`, `"overlay":false`, and `dmacon` lists `COPEN`. Each breakpoint form stops a
  run where expected (`int:VERTB` within one frame; `copper:<COP1LC>` at the list's start; `blit` in
  `examples/amiga/blitter.s`; `line:100` on line 100).

- [ ] **Step 2: Run, expect failures. Step 3: Implement. Step 4: Run.** Expected: PASS.
  **Step 5: Format and commit:**
  `git commit -m "Describe the whole Amiga as JSON for the debugger's panels, and stop on Paula sources, copper fetches, blits and lines"`

### Task 16: Every example, the test programs together, and determinism

**Files:**
- Create: `crates/necro-vm/tests/amiga_examples.rs`
- Modify: `crates/necro-vm/tests/amiga_programs.rs`

- [ ] **Step 1: The examples.** For every `examples/amiga/*.s`: assemble, boot, run 5 frames, assert
  no halt and no `unmapped` flag, and record the frame buffer's FNV-1a hash
  (`necro_vm::fnv64(necro_vm::FNV_START, frame.bytes())`) and, for `audio.s` and `copper.s`, the hash
  of the samples. Write the test to print the hashes and compare with a table in the test file; fill
  the table from the first run **only after** looking at each frame: dump each frame buffer as a PPM
  (`target/amiga-frames/<name>.ppm`, written by the test when `NECRO_DUMP_FRAMES=1`) and check by eye
  that each shows what the example's header comment describes. A wrong picture is a bug to fix, not
  a hash to record.

- [ ] **Step 2: Determinism.** A test in `amiga_examples.rs` for `copper.s` and `blitter.s`: run to
  cycle N, `save` and copy the memories, run M more cycles and hash; restore the copy into a fresh
  machine (same ROM), run M cycles, and compare `state_hash()`. N and M are chosen so that the save
  falls in the middle of a blit and of a CIA access wait (find such cycles in the test by stepping
  until `sys.agnus.blitter.busy` and `sys.wait_cause == Some("E clock")`).

- [ ] **Step 3: Run.** `cargo test -p necro-vm --release --test amiga_examples --test amiga_programs`.
  Expected: PASS. **Step 4: Format and commit:**
  `git commit -m "Run every Amiga example in the machine with checked pictures and sound, and check that a snapshot restores exactly"`

**End of Phase A.** Report to the user: what runs, the measurements of the timing programs, the
`ESTIMATE`s still open. Phase B starts only after `claude/megadrive-debugger-05705d` has merged.

---

## Phase B: the debugger, on the merged Mega Drive debugger and the docked playground

Master, with the Mega Drive debugger (`Debuggable`, `Session<M>`, `genesis/debuggable.rs`,
`genesis/lanes.rs`, the WASM `Debugger` for `psx` and `genesis`) and the playground's docked panels
(`web/panels/*.js`, `web/desk/docks.js`), was merged into this branch at `1be218b`: there is no merge
step left. Phase B keeps the plan's task numbers for Phase C (Tasks 23-25, which Phase A cites), so
the split tasks are lettered: 17, 18a, 18b, 19, 20a, 20b, 21a, 21b, 22, in that order, each its own
commit.

What Phase B decides, besides the Global constraints:

- **`pc:` breakpoints stop when the instruction there retires** (`cpu.retired`), as on the Mega
  Drive (`genesis/breakpoint.rs`) and the PlayStation. Phase A's start-of-instruction stop, its
  `Amiga::instr_pc` and its `was_instr` go (Task 18a).
- **The 68000 lives at `crates/necro-vm/src/m68k/`**, with one table of wait causes
  (`m68k/causes.rs`) naming the core's, the Mega Drive's and the Amiga's causes as `pub const`s. The
  Amiga gives the 68000 its real cause; `HELD`, `WAIT_CAUSES` and `System::wait_cause` go. The
  68000's part of the state JSON is built once, in `m68k/state.rs`, for both machines.
- **Lanes:** `Lane::Audio` stays the waveform row the timeline draws from `audio_peaks` (as on the
  PlayStation); Paula's channel events go on a new `Lane::Paula`.
- **Panels:** the `registers` panel shows the 68000 through the shared, DOM-free
  `web/m68k-view.js`; the Amiga adds `amiga-chipset` (the picture, DMA, copper, blitter, bitplanes,
  sprites, colours: no Audio tab) and `amiga-paula` (Paula's sound, in the PlayStation SPU panel's
  style, following the debugger audio approach: the audio log, the Audio lane, the sound chip's
  panel, ▶ / ▶| / ■ / loop / WAV on the timeline's selection, sound breakpoints).
- **Input:** the joystick is the playground's pad, on port `desc.padPort` (1 on the Amiga, 0
  elsewhere); the mouse is port 0, its moves summed in JS and sent once per run chunk.
- **Listings:** `Debugger.listing(target, exe, listing)` gives the listing with the addresses the CPU
  sees (an Amiga hunk's load address added; unchanged for `psx` and `genesis`); the session uses it
  for line breakpoints and for `Debugger.load`.
- **necro-wasm's tests are integration tests** in `crates/necro-wasm/tests/` (its lib has
  `test = false`), on plain Rust functions the bindings call.
- Out of scope: the VS Code debugger (`Debugger.describe("amiga")` throws "the VS Code debugger does
  not describe 'amiga' yet"), `necro-vm --target amiga` (Phase C adds it if Task 24 needs it), new
  `tools/docs/data` (Task 25).

House rules for every Phase B task: format only the Rust files you touched, with
`rustfmt --edition 2021 --config max_width=120,use_small_heuristics=Max <files>` (never a bare
`cargo fmt`); web tests are `node tools/web/run_tests.mjs` after `sh tools/build-web.sh` (which
rebuilds `web/pkg`); generated docs come from `tools/docs/data` through `node tools/docs/build.mjs`;
`.s` files use necroassembler's own syntax (the Devpac style of `examples/amiga/*.s`); commit
messages are high level, with no trailer. Every Mega Drive and PlayStation test keeps passing in
every task: `cargo test -p necro-vm`, and the web tests from Task 20a on.

### Task 17: The 68000 moves to crate::m68k, with one table of wait causes and one state builder

**Files:**
- Move: `crates/necro-vm/src/genesis/m68k/` → `crates/necro-vm/src/m68k/` (`mod.rs`, `bus.rs`,
  `disasm.rs`, `ea.rs`, `exceptions.rs`, `exec/`, `testbus.rs`)
- Create: `crates/necro-vm/src/m68k/causes.rs`, `crates/necro-vm/src/m68k/timing.rs`,
  `crates/necro-vm/src/m68k/state.rs`
- Modify: `crates/necro-vm/src/lib.rs`, `crates/necro-vm/src/mem.rs`, `crates/necro-vm/src/trace.rs`
  (the docs of `Lane::M68k`, `Wait`, `Exception`)
- Modify: `crates/necro-vm/src/genesis/{mod,bus,state,timing,debuggable}.rs`,
  `crates/necro-vm/src/genesis/vdp/{mod,ports,fifo,render}.rs`
- Modify: `crates/necro-vm/src/amiga/{mod,bus,state}.rs`,
  `crates/necro-vm/src/amiga/agnus/{bitplanes,blitter,copper,sprites}.rs` (paths only)
- Modify: `crates/necro-vm/tests/m68k_vectors.rs`, `crates/necro-vm/tests/m68k_doc_timing.rs` (paths),
  `crates/necro-vm/tests/{genesis_programs,amiga_programs}.rs` (`be16`'s path)

**Interfaces:**
- Consumes: `genesis/m68k/mod.rs`'s `CAUSES` and its cause constants (`BUS_GRANTED`, `STOPPED`,
  `VPA`, `VDP_FIFO_FULL`, `VDP_READ`, `REFRESH`); `genesis/state.rs`'s 68000 part of
  `Genesis::state_json`; `genesis::{be16, set_be16}`, `amiga::{be16, set_be16}`.
- Produces:

```rust
// m68k/causes.rs
//! Every cause a bus can give the 68000 for a wait (`Reply::Wait`), so `M68k::waiting` can be saved
//! as an index into CAUSES. The core's own first, then the Mega Drive's, then the Amiga's. A cause
//! missing here can't be saved: add it, after the others (the order is the snapshot format).
pub const BUS_GRANTED: &str = "bus granted to DMA";
pub const STOPPED: &str = "stopped";
/// The Mega Drive's (the texts as they were in genesis/m68k/mod.rs).
pub const VPA: &str = "IACK answered with VPA: waiting for the E clock";
pub const VDP_FIFO_FULL: &str = "VDP FIFO full";
pub const VDP_READ: &str = "VDP read";
pub const REFRESH: &str = "DRAM refresh (estimate)";
/// The Amiga's: the DMA channel holding the colour clock the 68000 wanted, the CIAs' E clock, and
/// an odd colour clock.
pub const BITPLANE_DMA: &str = "bitplane DMA";
pub const COPPER: &str = "copper";
pub const BLITTER: &str = "blitter";
pub const SPRITE_DMA: &str = "sprite DMA";
pub const AUDIO_DMA: &str = "audio DMA";
pub const CHIP_REFRESH: &str = "refresh";
pub const DISK_DMA: &str = "disk DMA";
pub const E_CLOCK: &str = "E clock";
pub const EVEN_CYCLE: &str = "even cycle";
pub const CAUSES: &[&str] = &[
    BUS_GRANTED, "test", STOPPED, VPA, VDP_FIFO_FULL, VDP_READ, REFRESH,
    BITPLANE_DMA, COPPER, BLITTER, SPRITE_DMA, AUDIO_DMA, CHIP_REFRESH, DISK_DMA, E_CLOCK, EVEN_CYCLE,
];

// m68k/timing.rs: moved from genesis/timing.rs with their comments and values
pub const BUS_CYCLE: u8 = 4;
pub const DTACK_CLOCK: u8 = 2;
pub const RESET_IDLE: u8 = 0;
pub const RESET_LINE: u8 = 124;
pub const INTERRUPT_CLOCKS: u8 = 44;

// m68k/state.rs
/// SR's set flags by name, and the interrupt mask always: `S I=7 Z`.
pub fn flags(sr: u16) -> String;
/// The 68000 as the debugger's state JSON gives it (the Mega Drive's shape, unchanged): d, a, usp,
/// ssp, pc, sr, flags, ird, irc, instr {pc, text, file, line}, next {pc, file, line}, bus, wait,
/// exception. Addresses are 24 bits; `line_of` takes a 24-bit address.
pub fn cpu_json(cpu: &M68k, bus: &impl CpuBus, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String;

// mem.rs
/// The big-endian word at `a` (even): the 68000's view of memory.
pub fn be16(m: &PagedMem, a: usize) -> u16;
/// Writes a big-endian word at `a` (even), the high byte first.
pub fn set_be16(m: &mut PagedMem, a: usize, v: u16);
```

  `IACK_VPA_WAIT`, `REFRESH_EVERY`, `REFRESH_FIRST`, `REFRESH_CLOCKS` and the rest of
  `genesis/timing.rs` stay there: they are the Mega Drive's bus.

- [ ] **Step 1: Pin the Mega Drive's state before anything moves.** In `genesis/state.rs`'s tests,
  add a test that records the whole JSON:

```rust
#[test]
fn the_state_json_is_pinned() {
    // the 68000 part moves to m68k/state.rs in this task: not a byte of the Mega Drive's may change
    let mut g = Genesis::new(&moveq_rom()).unwrap();
    let mut t = Trace::default();
    for _ in 0..5000 {
        g.tick(&mut t);
    }
    let s = g.state_json(&|pc| (pc == 0x200).then(|| ("main.s".to_string(), 3)));
    assert_eq!(crate::fnv64(crate::FNV_START, s.as_bytes()), PINNED, "{s}");
}
```

  Run it once with `PINNED = 0` (`cargo test -p necro-vm --lib genesis::state`), put the hash it
  prints in `const PINNED: u64` in the test module, run it again: PASS. This test is committed with
  the task and is not changed by it.

- [ ] **Step 2: The failing tests for the shared tables.** In `m68k/causes.rs` (create it with only
  the tests, so they fail to compile):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cause_is_listed_once() {
        let mut c = CAUSES.to_vec();
        c.sort();
        c.dedup();
        assert_eq!(c.len(), CAUSES.len());
        assert!(CAUSES.len() < 255, "saved as a byte, 0xFF for none");
    }

    #[test]
    fn the_mega_drive_s_causes_keep_their_places() {
        assert_eq!(&CAUSES[..7], &[BUS_GRANTED, "test", STOPPED, VPA, VDP_FIFO_FULL, VDP_READ, REFRESH]);
    }
}
```

  In `genesis/bus.rs`'s tests: `every_wait_the_mega_drive_gives_is_in_causes` asserts that `VPA`,
  `VDP_FIFO_FULL`, `VDP_READ`, `REFRESH` and `BUS_GRANTED` are in `crate::m68k::causes::CAUSES`. In
  `m68k/state.rs`'s tests (on `testbus::TestBus` with `moveq #5,d0` at $200): `flags(0x2704) ==
  "S I=7 Z"`, `flags(0x8011) == "T I=0 X C"`, and `cpu_json` of a fresh core contains
  `"instr":null`, `"exception":"reset"` and `"wait":null`. In `mem.rs`'s tests:
  `set_be16(&mut m, 4, 0x1234)` leaves `m.read8(4) == 0x12`, `m.read8(5) == 0x34`, and
  `be16(&m, 4) == 0x1234`.

- [ ] **Step 3: Run, expect compile failures.** `cargo test -p necro-vm --lib`

- [ ] **Step 4: Move.** `git mv crates/necro-vm/src/genesis/m68k crates/necro-vm/src/m68k`; add
  `pub mod m68k;` to `lib.rs` (after `pub mod json;`); remove `pub mod m68k;` from `genesis/mod.rs`.
  Change every path: `crate::genesis::m68k` → `crate::m68k` (the core's own `exec/*.rs` included),
  `super::m68k` in `genesis/` → `crate::m68k`, `necro_vm::genesis::m68k` → `necro_vm::m68k` in the
  two test files. Move `BUS_CYCLE`, `DTACK_CLOCK`, `RESET_IDLE`, `RESET_LINE`, `INTERRUPT_CLOCKS` into
  `m68k/timing.rs` (`pub mod timing;` in `m68k/mod.rs`), and import them from there in the core,
  `genesis/bus.rs` and the tests. The module doc of `m68k/mod.rs` says the core is shared by the
  Mega Drive and the Amiga.

- [ ] **Step 5: Shared causes.** Fill `m68k/causes.rs` as above (`pub mod causes;`, and
  `pub use causes::{BUS_GRANTED, STOPPED};` in `m68k/mod.rs` so the core's own uses stay short);
  delete `CAUSES` and the cause constants from `m68k/mod.rs`; the core's save, restore and wait key
  use `causes::CAUSES`. `genesis/bus.rs` imports `crate::m68k::causes::{REFRESH, VDP_FIFO_FULL,
  VDP_READ, VPA}`. The Amiga still answers `amiga::bus::HELD` in this task (its text is
  `BUS_GRANTED`'s, so it is found); Task 18a switches it.

- [ ] **Step 6: The shared state builder.** Create `m68k/state.rs` from the 68000 part of
  `Genesis::state_json` (`flags`, `h4`, `h6`, the `source` closure, `instr`, `next`, `bus`, the
  `usp`/`ssp` choice, `wait`, `exception`), as `cpu_json`; `Genesis::state_json` calls
  `crate::m68k::state::cpu_json(&self.cpu, sys, line_of)` and keeps its own `h2`/`h4`/`h6` for the
  VDP. Move the `flags` test cases from `genesis/state.rs` if it has any. The Amiga's `state.rs` is
  not changed here.

- [ ] **Step 7: Shared big-endian helpers.** `be16`/`set_be16` into `mem.rs`; delete the copies in
  `genesis/mod.rs` and `amiga/mod.rs`; every user imports `crate::mem::{be16, set_be16}`
  (`genesis/{bus,debuggable,mod}.rs`, `genesis/vdp/{fifo,mod,ports,render}.rs`, `amiga/{bus,mod,
  breakpoint}.rs`, `amiga/agnus/{mod,bitplanes,blitter,copper,sprites}.rs`) or
  `necro_vm::mem::{be16, set_be16}` (`tests/genesis_programs.rs`, `tests/amiga_programs.rs`).

- [ ] **Step 8: Lane docs.** In `trace.rs`: `Lane::M68k` "The 68000 (Mega Drive, Amiga): one run per
  instruction.", `Lane::Wait` "Clocks the 68000 spends waiting, with the bus's cause.",
  `Lane::Exception` "The 68000's exception processing."

- [ ] **Step 9: Run everything.** `cargo test -p necro-vm` (Step 1's pinned hash unchanged), then with
  the vectors fetched (`python tools/vm/fetch-68000-tests.py`)
  `cargo test -p necro-vm --release --test m68k_vectors --test m68k_doc_timing`. Expected: PASS,
  every vector. `cargo build -p necro-wasm --target wasm32-unknown-unknown` builds.

- [ ] **Step 10: Format the files you touched and commit.**
  `git commit -m "Move the 68000 out of the Mega Drive into its own module shared with the Amiga, with one table of wait causes and one builder for its state"`

### Task 18a: The Amiga on the shared core: real wait causes, retire-time pc breakpoints, halts

**Files:**
- Modify: `crates/necro-vm/src/amiga/bus.rs` (no `HELD`, `WAIT_CAUSES`, `System::wait_cause`; the
  causes from `m68k::causes`; `Happened::custom_write` carries the value and the writer)
- Modify: `crates/necro-vm/src/amiga/mod.rs` (no `instr_pc`, `was_instr`, `instr_started`; a halt
  stops the run with `Stop::Error`)
- Modify: `crates/necro-vm/src/amiga/breakpoint.rs` (`Pc` on retire; `hit(&self, m: &Amiga)`)
- Modify: `crates/necro-vm/src/amiga/state.rs` (`Amiga::state_json` with the shared 68000 JSON and
  the top-level fields the session and the views read)
- Modify: `crates/necro-vm/src/amiga/agnus/mod.rs` (a saved frame counter)
- Modify: `crates/necro-vm/tests/amiga_examples.rs`, `crates/necro-vm/tests/amiga_programs.rs`

**Interfaces:**
- Consumes: `crate::m68k::causes::*`, `crate::m68k::state::cpu_json`, `M68k::instr_pc()`,
  `M68k::retired`.
- Produces:

```rust
// amiga/bus.rs
pub struct CustomWrite { pub offset: u16, pub value: u16, pub by_copper: bool }
// Happened::custom_write: Option<CustomWrite>   (was Option<u16>)
// amiga/agnus/mod.rs
pub struct Agnus { /* ... */ pub frames: u64 /* frames begun since power-on, saved */ }
// amiga/state.rs
impl Amiga {
    /// The state as a JSON object; `line_of` gives the source file and line of a 24-bit address.
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String;
}
```

  The JSON's top level becomes: `machine`, `cycle`, `frame` (`agnus.frames`), `scanline`
  (`agnus.v`), `pixel` (`agnus.h * 2`, the low-res pixel), `cpu` (`cpu_json`), `halted` (the halt's
  text or null), `beam`, `dmacon`, `owner`, `copper`, `blitter`, `denise`, `paula`, `cia_a`,
  `cia_b`, `overlay`, `input`, `pad` (the joystick's mask, `input.joy`, as a number: what the
  session's pad reads).

- [ ] **Step 1: Failing tests.**
  - `amiga/breakpoint.rs`: replace `stops_where_an_instruction_starts_and_on_writes` with
    `stops_where_an_instruction_retires_and_on_writes` (same code: `moveq #5,d0 ; move.w d0,$100.w ;
    move.w d0,$DFF180 ; bra.s *` at $FC0010):

```rust
t.m.breakpoints = vec![Breakpoint::Pc(0xFC_0012)];
let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
assert_eq!(why, "breakpoint at FC0012");
assert_eq!(t.m.cpu.retired.map(|pc| pc & 0xFF_FFFF), Some(0xFC_0012));
assert_eq!(be16(&t.m.sys.chip, 0x100), 5, "the move.w has written");
```

    and keep its write and custom checks (`Breakpoint::Custom(0x180)` stops with "COLOR00 (180)
    written"). `a_pc_breakpoint_stops_each_time_a_loop_comes_round` keeps its shape: two stops on
    `bra.s *` are one `bra.s` apart (10 clocks with no DMA), and both have `retired == Some(FC0010)`.
  - `amiga/bus.rs`: the tests that matched `Reply::Wait(HELD)` and read `sys.wait_cause` (the E-clock
    wait, the contention table, the bitplane wait, the IACK wait) match the cause itself:
    `Reply::Wait(E_CLOCK)`, `Reply::Wait(BITPLANE_DMA)`, and the collected causes of the contention
    test are the `causes::*` values. A new test `every_wait_the_amiga_gives_is_in_causes`: for every
    `Owner` (`Free`, `Cpu`, `Refresh`, `Disk`, `Audio(0)`, `Sprite(0)`, `Bitplane(1)`, `Copper`,
    `Blitter`) on an even and an odd CCK, `chip_bus_busy()`'s answer, when Some, is in `CAUSES`; and
    `E_CLOCK` is.
  - `amiga/mod.rs`: `a_wait_shows_its_cause_on_the_wait_lane`: the ROM of
    `a_restored_snapshot_runs_on_identically` traced for 300 ticks (its first instruction writes
    CIA-A, which waits for the E clock): some `Lane::Wait` run's text is `"E clock"` and none is
    `"bus granted to DMA"`. `a_double_bus_fault_stops_the_run_with_an_error`: SSP $00080001 (odd),
    PC $FC0010, code `move.w d0,-(sp) ; bra.s *` (`3F 00 60 FE`): within 1000 ticks `take_stop()` is
    `Some(Stop::Error(why))` with `why` containing "double bus fault", `halted()` is Some, and one
    more tick leaves `cycle()` unchanged.
  - `amiga/state.rs`: `a_powered_on_machine_...` asserts the start
    `{"machine":"amiga","cycle":0,"frame":0,"scanline":` and contains `"cpu":{"d":[` and
    `"instr":null`, `"exception":"reset"`, `"halted":null`, `"pad":0`; a new test ticks the
    `moveq #5,d0 ; bra.s *` ROM (at $FC0010) until `cpu.opcode().is_some() && cpu.instr_pc() &
    0xFF_FFFF == 0xFC_0010` and finds
    `"instr":{"pc":"FC0010","text":"moveq #5,d0","file":"rom.s","line":4}` (with `line_of` giving
    `("rom.s", 4)` for $FC0010 only); and after `m.input(1, 0x11)` (up, fire) and one tick,
    `"pad":17`.
  - `amiga/agnus/mod.rs`: `frames` counts frames: `2 * TICKS_PER_FRAME` ticks of a non-interlaced
    machine raise it by exactly 2, and it survives a save and restore.
  - `tests/amiga_programs.rs`: `the_state_json_describes_the_whole_machine` calls
    `m.state_json(&|_| Some(("main.s".to_string(), 7)))`, and its key list gains `"frame"`,
    `"scanline"`, `"pixel"`, `"next"`, `"exception"`, `"file"`, `"halted"`, `"pad"`;
    `"line":7` and `"text":"bra.s $"` stay. The blit test's `state_json` call changes the same way.

- [ ] **Step 2: Run, expect failures.** `cargo test -p necro-vm amiga`

- [ ] **Step 3: Implement.**
  - `bus.rs`: delete `HELD`, `WAIT_CAUSES`, `System::wait_cause` (and its save/restore byte: the
    snapshot format changes, which is fine on this branch); `chip_bus_busy` returns the
    `causes::*` constants; `access` answers `Reply::Wait(E_CLOCK)` and `Reply::Wait(cause)`.
    `write_custom` fills `happened.custom_write = Some(CustomWrite { offset, value, by_copper })`.
  - `breakpoint.rs`: `Pc(a)` hits when `m.cpu.retired.map(|pc| pc & 0xFF_FFFF) == Some(a &
    0xFF_FFFF)`, saying `"breakpoint at {a:06X}"`; `hit` loses `started`; the module doc says an
    instruction address breaks when the instruction there retires, as on the Mega Drive and the
    PlayStation. `Custom(off)` matches `custom_write.offset`.
  - `mod.rs`: delete `instr_pc`, `was_instr`, `instr_started` and their save/restore; in `tick`,
    after `self.cpu.tick(...)`, if the core halted on this tick set
    `self.stop = Some(Stop::Error(why.clone()))` (only on the tick it halts: `tick` returns early
    once halted, as now).
  - `agnus/mod.rs`: `frames += 1` where `Events::new_frame` is set; saved and restored after `lof`.
  - `state.rs`: delete its `flags` and `cpu_json`; `impl Amiga { pub fn state_json }` builds the top
    level above with `crate::m68k::state::cpu_json(&self.cpu, &self.sys, line_of)`; the module doc
    names the new fields. Drop the free `state_json` function.
  - `tests/amiga_examples.rs`: `e_clock` is `|m: &Amiga| m.cpu.waiting == Some(E_CLOCK)`;
    `m.instr_pc()` in both test files becomes `m.cpu.instr_pc() & 0xFF_FFFF`.

- [ ] **Step 4: Run.** `cargo test -p necro-vm` and
  `cargo test -p necro-vm --release --test amiga_examples --test amiga_programs`. Expected: PASS,
  with the Mega Drive's and the PlayStation's tests; the example hashes unchanged (no behaviour of
  the machine changed, only what it reports).

- [ ] **Step 5: Format and commit.**
  `git commit -m "Run the Amiga on the shared 68000 with its real wait causes, stop pc breakpoints when the instruction retires, and stop the run when the 68000 halts"`

### Task 18b: The Amiga's lanes

**Files:**
- Modify: `crates/necro-vm/src/trace.rs` (variants `Copper`, `Blitter`, `Custom`, `Paula`, `CiaA`,
  `CiaB`; names `copper`, `blitter`, `custom`, `Paula`, `CIA-A`, `CIA-B`)
- Create: `crates/necro-vm/src/amiga/lanes.rs`
- Modify: `crates/necro-vm/src/amiga/mod.rs` (`pub mod lanes; pub use lanes::lanes;`; the custom
  lane's points), `amiga/agnus/mod.rs` (`Events::copper_done`, `Events::blit_started`),
  `amiga/agnus/copper.rs` (`copper_text`), `amiga/agnus/blitter.rs` (`blit_text`),
  `amiga/bus.rs` (the copper, blitter, Paula and CIA points; the slots lane coalesced),
  `amiga/cia.rs` (`Cia::events`), `amiga/paula.rs` (DMA on/off notes)

**Interfaces:**
- Produces:

```rust
// amiga/lanes.rs
/// The Amiga's lanes, in display order: the 68000 and its bus, Paula's interrupts, Agnus (slots,
/// copper, blitter), the custom registers, the beam, Paula's sound (its events, then the waveform),
/// the CIAs and the input.
pub fn lanes() -> Vec<Lane> {
    vec![Lane::M68k, Lane::Bus, Lane::Wait, Lane::Exception, Lane::Irq, Lane::Slots, Lane::Copper,
         Lane::Blitter, Lane::Custom, Lane::Line, Lane::Paula, Lane::Audio, Lane::CiaA, Lane::CiaB, Lane::Pad]
}
// amiga/agnus/copper.rs
/// An instruction as the copper lane names it: "MOVE COLOR00=0F00", "WAIT v=2C h=06",
/// "WAIT v=2C h=06 blitter" (BFD clear), "SKIP v=40 h=00".
pub fn copper_text(ir1: u16, ir2: u16) -> String;
// amiga/agnus/blitter.rs
/// A blit as the blitter lane names it, from BLTCON0, BLTCON1 and BLTSIZE:
/// "ABCD lf=CA 2x3 asc", "AD lf=F0 20x768 desc fill incl", "line octant 3 x16".
pub fn blit_text(con0: u16, con1: u16, size: u16) -> String;
// amiga/agnus/mod.rs, Events
pub copper_done: Option<(u32, u16, u16)>,  // the instruction's address, IR1, IR2, on its last CCK
pub blit_started: Option<u16>,             // BLTSIZE, on the CCK a blit starts
// amiga/cia.rs
pub struct Cia { /* ... */ pub events: u8 /* ICR bits raised on the last E tick; taken by the bus */ }
```

  Kinds (the search's): copper `MOVE`, `WAIT`, `SKIP` (points) and `waiting` (a span while a WAIT
  holds, keyed by its address); blitter `blit` (a span from BLTSIZE to the last D write, keyed by
  the start cycle); custom `custom` (one point per write: `"DMACON set DMAEN BPLEN COPEN"`,
  `"COLOR00 = 0F00 (copper)"`, BPLCON0, INTENA and INTREQ decoded as DMACON is, any other register
  `"NAME = VALUE"`); Paula `block` (moved from `Audio`: `"ch0 block 0102A0, 512 words, period
  428"`), `on`/`off` (a channel's DMA started or stopped: `"ch2 on"`), `dat` (a direct-mode word:
  `"ch1 AUD1DAT 7F80"`); CIA `underflow` (`"timer A underflow"`), `alarm` (`"TOD alarm"`), `icr`
  (`"ICR read: TA"`), `port` (`"PRA = 02 (OVL off, LED off)"` on CIA-A, `"PRB = .."`), `reg` (any
  other register written: `"CRA = 11"`); slots `dma` (a DMA owner's CCK, `"bitplane 1"`) and `cpu`
  (a stretch of CCKs the 68000 took or left free, one run, text `"CPU and free"`). The core's kinds
  (`instr`, `exception`, `fetch`, `read`, `write`, `tas`, `iack`, `wait`), the IRQ lane's `int`, the
  line lane's `line`/`vblank` and the pad's `input` are unchanged.

- [ ] **Step 1: Failing tests** (each on a short ROM built by `assemble_rom` in `amiga/mod.rs`'s
  tests, or `run_frames` in `tests/amiga_programs.rs`, with `Trace::on()`):
  - `lanes.rs`: `fifteen_lanes_with_distinct_names`: 15 names, all distinct, the first `"68k"`,
    and `Lane::parse("copper", &lanes()) == Some(Lane::Copper)`, `Lane::parse("Paula", &lanes())
    == Some(Lane::Paula)`, `Lane::parse("Audio", &lanes()) == Some(Lane::Audio)`.
  - `copper.rs`: `copper_text(0x0180, 0x0F00) == "MOVE COLOR00=0F00"`, `copper_text(0x2C07,
    0xFFFE) == "WAIT v=2C h=06"`, `copper_text(0x2C07, 0x7FFE) == "WAIT v=2C h=06 blitter"`,
    `copper_text(0x4001, 0xFF01) == "SKIP v=40 h=00"`.
  - `blitter.rs`: `blit_text(0x0FCA, 0x0000, 3 << 6 | 2) == "ABCD lf=CA 2x3 asc"`,
    `blit_text(0x09F0, 0x000A, 768 << 6 | 20) == "AD lf=F0 20x768 desc fill incl"`,
    `blit_text(0x0BCA, 0x0001 | 6 << 2, 16 << 6 | 2) == "line octant 6 x16"` (line mode: the octant
    from BLTCON1 bits 4-2, the length from BLTSIZE's height).
  - `tests/amiga_programs.rs`, `the_lanes_show_the_copper_the_custom_registers_and_paula`: run
    `examples/amiga/copperlist.s` 2 frames, then one more frame traced: the copper lane has `MOVE`
    points whose text starts `"MOVE COLOR00="` and a `waiting` run; the custom lane has a point
    `"COLOR00 = ... (copper)"`. Run `examples/amiga/audio.s` 3 frames traced: the Paula lane has a
    `block` point starting `"ch0 block "` and the Audio lane has no points or runs at all.
  - `blitter.s` traced through its first blit: one `blit` run on the blitter lane, text
    `"D lf=00 20x768 asc"` (the clear: BLTCON0 $0100, D only, minterm 0), from the BLTSIZE write's
    tick to the last D write's.
  - `amiga/mod.rs`: the ROM's `move.b #2,$BFE001` gives a CIA-A point `"PRA = 02 (OVL off, LED
    off)"`; a ROM that starts timer A one-shot with a latch of 5 gives a `"timer A underflow"`
    point within 100 ticks and, when it reads ICR, `"ICR read: TA"`.
  - `amiga/mod.rs`, `each_cck_is_one_run_on_the_slots_lane...` becomes
    `the_slots_lane_has_one_run_per_dma_cck_and_one_per_stretch_the_68000_shares`: in the
    chip-reading loop, every run starts on an even tick, a `"CPU and free"` run is longer than one
    CCK, and over 2000 ticks there are fewer Slots runs than 1000 / 4 (the TODO in `trace_slot`
    is resolved and removed).

- [ ] **Step 2: Run, expect failures.** `cargo test -p necro-vm amiga`

- [ ] **Step 3: Implement.**
  - `trace.rs`: the six variants with `///` docs, and their names.
  - The copper: when an instruction's second word has been fetched and executed (MOVE written,
    SKIP decided, WAIT armed) Agnus sets `Events::copper_done = Some((pc_of_first_word, ir1, ir2))`;
    `System::chipset` records a point (kind `MOVE`/`WAIT`/`SKIP` by IR1 bit 0 and IR2 bit 0,
    text `copper_text`); while `copper.state == CopState::Waiting` it records a `waiting` span keyed
    by the WAIT's address, text `copper_text(ir1, ir2)`.
  - The blitter: `Blitter::start` sets `Events::blit_started`; `System::chipset` opens a `blit`
    span (key = the start cycle, text `blit_text(con0, con1, size)`) and extends it every tick while
    `blitter.busy`.
  - Custom writes: in `Amiga::tick`, after the 68000's clock, `happened.custom_write` gives one
    `custom` point (at most one write a tick, as `Happened` says).
  - Paula: `System::audio` records the `block` points on `Lane::Paula`; Paula notes AUDxEN going on
    or off (from `write_dmacon`'s change) and direct-mode words, which `System::audio` records as
    `on`/`off`/`dat`.
  - The CIAs: `Cia::e_tick` and `tod_tick` OR the ICR bits they raise into `events`;
    `System::chipset` takes `events` and records `underflow`/`alarm` points on `CiaA`/`CiaB`. The
    CIA branch of `CpuBus::access` (which has `trace` and `cycle`) records `icr` on an ICR read,
    `port` on a PRA/PRB write, `reg` on other writes.
  - The slots lane: `trace_slot` gives `Owner::Free` and `Owner::Cpu` one key and kind `cpu`
    (text `"CPU and free"`), every DMA owner kind `dma` with its name; a run still starts with its
    CCK's first tick.
  - `lanes.rs` as above; `amiga/mod.rs` re-exports `lanes`.

- [ ] **Step 4: Run.** `cargo test -p necro-vm` and
  `cargo test -p necro-vm --release --test amiga_programs --test amiga_examples`. Expected: PASS.

- [ ] **Step 5: Format and commit.**
  `git commit -m "Give the Amiga its own lanes: the copper's instructions, each blit, custom register writes, Paula's channels and both CIAs, with the 68000's colour clocks in stretches"`

### Task 19: The Amiga in a session and in WASM

**Files:**
- Create: `crates/necro-vm/src/amiga/debuggable.rs`, `crates/necro-vm/tests/amiga_snapshots.rs`
- Modify: `crates/necro-vm/src/amiga/mod.rs` (`mod debuggable;`)
- Modify: `crates/necro-wasm/src/debugger.rs`, `crates/necro-wasm/src/lib.rs`
- Create: `crates/necro-wasm/src/amiga.rs` (plain Rust, no `wasm_bindgen`),
  `crates/necro-wasm/tests/amiga.rs`

**Interfaces:**
- Consumes: `Debuggable` (`crates/necro-vm/src/lib.rs`), `Session<M>`
  (`crates/necro-vm/src/session.rs`: `audio`/`audio_peaks` step by `M::SAMPLE_CYCLES`, `state()`
  appends `frontier` and `audiofull`), `tests/common/snapshots.rs`
  (`seeking_matches_running(make, run_to, cycles)`, `stepping_back_matches_forwards(make, cycles,
  every)`), `amiga::hunks::Hunks::{parse, runtime(section, address)}`, `Amiga::state_json`.
- Produces:

```rust
// amiga/debuggable.rs
impl Debuggable for Amiga {
    const TARGET: &'static str = "amiga";
    const CODE_STEP: u32 = 2;
    /// About 14 ms of Amiga time; the events window and the search budget are the PlayStation's.
    const SNAPSHOT_EVERY: u64 = 100_000;
    const EVENTS_MAX: u64 = 500_000;
    const FIND_BUDGET: u64 = crate::timeline::FIND_BUDGET;
    /// 7,093,790 / 161 = 44,061 samples a second.
    const SAMPLE_CYCLES: u64 = super::timing::SAMPLE_TICKS;
    /// The frame buffer, the largest space: 800 x 572 x 2 bytes.
    const MEMORY_MAX: u32 = (FRAME_W * FRAME_H * 2) as u32;   // 915,200
    // DESCRIPTION: None (the VS Code debugger is out of scope)
    fn lanes() -> Vec<Lane> { super::lanes() }
    /// Only A23-A1 go out.
    fn line_key(addr: u32) -> u32 { addr & 0xFF_FFFF }
    /// "cpu" is the 68000's 24-bit space as `System::peek8` sees it (overlay included, no side
    /// effects); "chip" chip RAM; "rom" the ROM; "custom" the last value written to each register,
    /// big-endian from `custom[]` (512 bytes); "frame" Denise's frame buffer; "slots" Agnus's slot map.
    fn spaces() -> &'static [&'static str] { &["cpu", "chip", "rom", "custom", "frame", "slots"] }
    fn peek(&self, space: &str, a: u32) -> u8;
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String { Amiga::state_json(self, line_of) }
    /// The list replaces the breakpoints; nothing is always on (`unmapped` only when asked).
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String>;
}
// crates/necro-wasm/src/amiga.rs (re-exported from lib.rs as necro_wasm::{amiga_rom, runtime_addresses})
/// The stand-in Kickstart, tests/emulator/support/amiga_boot.s (include_str!), assembled for the
/// 68000 with `exe` as its program.exe: 256 KB.
pub fn amiga_rom(exe: &[u8]) -> Result<Vec<u8>, String>;
/// The address the CPU sees for each listing entry (its section and its address in it): for
/// "amiga", the hunk's load address added (None outside the hunks, e.g. BSS past the file);
/// for "psx" and "genesis", the address unchanged.
pub fn runtime_addresses(target: &str, exe: &[u8], entries: &[(usize, u32)]) -> Result<Vec<Option<u32>>, String>;
```

  WASM (`Debugger`, in `debugger.rs`):
  - `Debugger.load("amiga", exe, listing, options)`: `options.rom` (a Uint8Array, 256 or 512 KB)
    boots that ROM and ignores `exe`; otherwise `amiga_rom(exe)`. The listing it is given is used as
    it is: it must already hold runtime addresses (`Debugger.listing`'s).
  - `Debugger.listing(target, exe, listing) -> Array`: a copy of `listing` with each `address` the
    runtime one (`runtime_addresses`), entries with no runtime address dropped; for `psx` and
    `genesis` the same entries. An unknown target throws.
  - `Debugger.lanes("amiga")`, `Debugger.spaces("amiga")`; `Debugger.describe("amiga")` throws "the
    VS Code debugger does not describe 'amiga' yet".
  - Each of `load`, `lanes`, `spaces`, `describe`, `listing` goes through one `match target` with a
    branch per machine; the unknown-target errors say "the debugger knows psx, genesis and amiga".
  - `assemble()`'s listing entries gain `section` (`ListingEntry::section`, 0 for single-section
    targets).

- [ ] **Step 1: Failing tests.**
  - `amiga/debuggable.rs`'s tests: `every_space_reads_its_memory` (as the Mega Drive's: chip RAM
    byte at $10 through "cpu" and "chip" once the overlay is off; the ROM's first long through
    "cpu" with the overlay on and through "rom"; `custom` big-endian: after `sys.custom[0x180 / 2] =
    0x0F00`, `peek("custom", 0x180) == 0x0F` and `0x181 == 0x00`; "frame" and "slots" bytes; past
    the end reads 0); `Amiga::MEMORY_MAX == 915_200`; `Amiga::line_key(0xFF_FC_0010) == 0xFC_0010`;
    `breakpoints_are_replaced_by_the_list` (`["pc:FC0010", "blit"]` gives
    `[Breakpoint::Pc(0xFC_0010), Breakpoint::Blit]`; `["nonsense"]` is an error and changes
    nothing).
  - `crates/necro-vm/tests/amiga_snapshots.rs` (with `mod common;` for `common::snapshots` and
    `#[path = "common/amiga.rs"] mod amiga_common;` for `boot_rom`/`assemble_amiga`, as Decision 5):

```rust
fn rom(name: &str) -> Vec<u8> {
    boot_rom(&assemble_amiga(&format!("examples/amiga/{name}.s")))
}

#[test]
fn seeking_matches_running() {
    for name in ["copper", "blitter"] {
        let rom = rom(name);
        snapshots::seeking_matches_running(
            || Amiga::new(&rom).unwrap(),
            400_000,
            &[0, 99_999, 100_000, 100_001, 284_204, 399_999],
        );
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let rom = rom("blitter");
    snapshots::stepping_back_matches_forwards(|| Amiga::new(&rom).unwrap(), 142_102, 2_000);
}
```

  - `crates/necro-wasm/tests/amiga.rs`: `the_rom_is_the_one_the_tests_build`: `amiga_rom(&exe)` for
    `examples/amiga/copper.s` (assembled in the test with `necroassembler::assembler_for("amiga",
    &StdFs { .. })`) is 256 KB, holds `exe`, and equals the ROM assembled in the test from
    `tests/emulator/support/amiga_boot.s` read from disk with a `MemoryFs` holding `program.exe`
    (the same steps as `crates/necro-vm/tests/common/amiga.rs`'s `boot_rom`).
    `listing_addresses_are_the_hunks_load_addresses`: for `tests/emulator/amiga/sections_test.s`,
    `runtime_addresses("amiga", &exe, &[(e.section, e.address as u32), ...])` gives, for every entry
    with bytes, `Hunks::parse(&exe).unwrap().runtime(e.section, e.address as u32)`; for an entry of
    section 1 at 0, the second hunk's base (not 0, not 0x0100_0000). `runtime_addresses("genesis",
    &[], &[(0, 0x200)]) == Ok(vec![Some(0x200)])`; `runtime_addresses("nes", ...)` is an error.

- [ ] **Step 2: Run, expect failures.** `cargo test -p necro-vm --lib amiga::debuggable`,
  `cargo test -p necro-vm --test amiga_snapshots`, `cargo test -p necro-wasm --test amiga`

- [ ] **Step 3: Implement.** `debuggable.rs` as above (`peek` on "cpu" is `self.sys.peek8(a)`, on
  "custom" `(self.sys.custom[(a as usize / 2) & 0xFF] >> if a & 1 == 0 { 8 } else { 0 }) as u8` for
  `a < 0x200`, on "rom" `self.sys.rom.get(a)`, on the memories `bytes().get(a)`; 0 otherwise).
  `crates/necro-wasm/src/amiga.rs` with the two functions (`MemoryFs::insert("program.exe", ..)` and
  `necroassembler::assembler_for("68000", &fs)?.assemble_source("amiga_boot.s", SRC)`, its
  diagnostics rendered into the error); `lib.rs` adds `mod amiga; pub use amiga::{amiga_rom,
  runtime_addresses};` and `section` on each listing entry. In `debugger.rs`: the `amiga` branches,
  `Debugger::listing` (reads `section` and `address` from each entry, copies the entry with
  `Reflect::set` of the new `address`), the error texts, and the module doc's example gains:

```js
//! const r = assemble(source, "amiga", {});
//! const listing = Debugger.listing("amiga", r.bytes, r.listing); // runtime addresses
//! const a = Debugger.load("amiga", r.bytes, listing, {});        // or { rom: Uint8Array }
//! a.audio(0, 161 * 100);          // 44,061 Hz stereo on the Amiga: a sample every 161 cycles
```

  `Debugger.audio`'s and `audio_peaks`' docs say the rate is the machine's (44,100 Hz on the
  PlayStation, 7,093,790 / 161 on the Amiga). If `cargo test -p necro-wasm` fails to link the
  `wasm_bindgen` items natively, the test reaches `amiga.rs` through `#[path =
  "../src/amiga.rs"] mod amiga;` instead of the crate (it has no `wasm_bindgen` items, so it
  compiles alone); record which in the test's header comment.

- [ ] **Step 4: Run.** `cargo test -p necro-vm --lib`, `cargo test -p necro-vm --release --test
  amiga_snapshots`, `cargo test -p necro-wasm`, and `sh tools/build-web.sh` then
  `node tools/web/run_tests.mjs debugger` (the PlayStation's and the Mega Drive's raw-WASM tests,
  unchanged: the unknown-target test still finds "nes" in the error). Expected: PASS.

- [ ] **Step 5: Format and commit.**
  `git commit -m "Debug Amiga programs through the shared session and the WASM debugger, booting them with the stand-in Kickstart built in the browser, with listings at the addresses the 68000 sees"`

### Task 20a: The shared 68000 view and the Amiga's description

**Files:**
- Create: `web/m68k-view.js`, `web/amiga-view.js`, `tools/web/tests/amigaview.test.mjs`
- Modify: `web/md-view.js` (its 68000 rows from `m68k-view.js`), `tools/web/tests/mdview.test.mjs`
  (the pin), `web/pad.js` (`PADS.amiga`), `tools/web/tests/pad.test.mjs`

**Interfaces:**
- Consumes: the state JSON of Task 18a; `web/tools/amiga/regs.js` `REG_NAMES`,
  `web/tools/amiga/blitter.js` `mintermExpr`, `web/tools/amiga/paula.js` `PAULA_CLOCK`, `rateFor`.
- Produces:

```js
// web/m68k-view.js — the 68000 as the debugger shows it, for every machine built on it. No DOM.
export const esc = (s) => ...;                       // as md-view.js's
export const main = (x) => (x?.file === "main.s" ? x.line : undefined);
export const changedCell = (name, v, old) => ...;    // as md-view.js's
/** The 68000's sections of the CPU tab: "68000" (exception, instruction, next, bus, wait, SR) and
 *  "Registers" (d0-d7, a0-a7, usp, ssp, pc, sr, ird, irc, changed ones lit). `c` is state.cpu. */
export function m68kSections(c, q);
/** The instruction's line the strongest, the prefetched one's faintly. */
export function sourceLines(s);
export const focusLine = (s) => main(s.cpu.instr) ?? main(s.cpu.next);

// web/amiga-view.js — the Amiga as the debugger describes it. No DOM.
export const KINDS;                       // [kind, label] for every kind of Task 18b and the core's
export const SAMPLE_RATE = 44061, SAMPLE_CYCLES = 161;
export function slotName(code);           // Owner::code: 0 free, 1 refresh, 2 disk, 3-6 audio 0-3,
export function slotColour(code);         //   7-14 sprite 0-7, 15-20 bitplane 1-6, 21 copper,
                                          //   22 blitter, 23 CPU (as agnus/mod.rs gives them)
export function copperList(words, base, pc);  // [{ addr, text, here }] for big-endian words
export function minterm(lf);              // mintermExpr(lf): "AB + aC" for $CA
export function decodePlanes(chip, pointers, modulos, planes, w, h); // colour indices, Uint8Array w*h
export function frameToRgba(bytes, w, h, out); // little-endian 0RGB words -> RGBA (x17 per nibble)
export function paulaHeader(paula);       // "INTENA INTEN VERTB AUD0 · INTREQ VERTB · level 4 · ADKCON 0000"
export function channelRows(paula);       // per channel: { n, dma, state, lc, len, per, hz, vol, output, pt, left }
export function systemLines(s);           // the System section's text lines
export const AMIGA = {
  target: "amiga", cpu: "68000",
  spaces: ["cpu", "chip", "rom", "custom", "frame", "slots"],
  labels: { cpu: "68000 (chip RAM, ROM, custom)", chip: "chip RAM", rom: "ROM", custom: "custom registers (last written)",
            frame: "frame buffer", slots: "DMA slot map" },
  spaceAddress: (space) => (space === "cpu" || space === "chip" ? "00020000" : "00000000"), // the ROM loads hunks at $20000
  kinds: KINDS,
  alwaysBreak: [],
  options: () => ({}),
  startMessage: () => "",
  cpuSections: (s, p) => [...m68kSections(s.cpu, p?.cpu), { title: "System", html: /* systemLines(s) */ }],
  sourceLines, focusLine,
  position: (s) => `frame ${s.frame} · line ${s.scanline}`,
  hereSkip: ["68k", "bus"],
  stopWindow: (stop) => /^AUD\d requested/.test(stop.text) ? "amiga-paula"
    : /^(blit started|copper instruction|line \d)/.test(stop.text) ? "amiga-chipset" : null,
  padPort: 1,                 // the joystick, in port 2, is Machine::input's port 1
  padTitle: "Joystick (port 2)",
  mousePort: 0,               // the mouse, in port 1
  audio: { sampleRate: SAMPLE_RATE, sampleCycles: SAMPLE_CYCLES },
};
// web/pad.js
PADS.amiga = {
  buttons: ["Up", "Down", "Left", "Right", "Fire"],   // input.rs: UP 1, DOWN 2, LEFT 4, RIGHT 8, FIRE 16
  keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", KeyZ: "Fire" },
  gamepad: ["Fire", null, null, null, null, null, null, null, null, null, null, null, "Up", "Down", "Left", "Right"],
  never: [],
  layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"], ["Fire", "FIRE", "Z"]],
};
```

  `systemLines(s)`: `INTENA ... · INTREQ ... · IPL n` (Paula's bits by name), one line per CIA
  (`CIA-A TA 1234/FFFF running · TB stopped · ICR TA · mask TA FLG · TOD 000123`), `overlay
  on|off · LED on|off`, `joystick: Up Fire · mouse 12,250 · left · right` (`heldNames(s.pad,
  "amiga")` for the joystick, the buttons only when pressed), `frame N · line V · h H`, and `halted: ...` when the 68000 is.

- [ ] **Step 1: Pin the Mega Drive's CPU tab.** In `tools/web/tests/mdview.test.mjs`, a test
  `md view: the CPU tab is pinned` builds one fixed state (a literal object with the Mega Drive's
  shape: `cpu` with `d`, `a` of 8 hex strings each, `usp`, `ssp`, `pc`, `sr`, `flags`, `ird`, `irc`,
  `instr: { pc: "000204", text: "moveq #5,d0", file: "main.s", line: 7 }`, `next: { pc: "000206",
  file: "main.s", line: 8 }`, `bus: "fetch.w 000208 (clock 2 of 4)"`, `wait: null`, `exception:
  null`; `irq`, `vdp.vint`, `vdp.hint`, `busowner`, `z80`, `pad`, `tmss`, `frame`, `scanline`,
  `pixel`), a `prev` with `d[0]` different, and asserts
  `MD.cpuSections(s, prev).map((x) => x.title + "\n" + x.html).join("\n")` equals a string literal,
  `MD.sourceLines(s)` equals `[[8, "dbg-s1"], [7, "dbg-s4"]]` and `MD.focusLine(s) === 7`. Fill the
  literal by running the test against the current `md-view.js` (print the actual value once), then
  run it: PASS before any change.

- [ ] **Step 2: Failing tests.** `tools/web/tests/amigaview.test.mjs`:
  - `m68kSections(s.cpu, prev.cpu)` for the pinned state gives the first two sections of the
    pinned `MD.cpuSections` output, character for character.
  - `slotName(0) === "free"`, `slotName(4) === "audio 1"`, `slotName(15) === "bitplane 1"`,
    `slotName(23) === "CPU"`; `slotColour` gives 24 distinct colours.
  - `copperList(new Uint8Array([0x01,0x80,0x0F,0x00, 0x2C,0x07,0xFF,0xFE, 0xFF,0xFF,0xFF,0xFE]),
    0x1000, 0x1004)` gives texts `["MOVE COLOR00,$0F00", "WAIT $2C,$06", "WAIT $FF,$FE (end)"]`,
    addresses `[0x1000, 0x1004, 0x1008]` and `here` only on the second; a SKIP
    (`0x40,0x01,0xFF,0x01`) reads `"SKIP $40,$00"`.
  - `minterm(0xCA) === "AB + aC"`, `minterm(0xF0) === "A"`, `minterm(0x00) === "0"`.
  - `decodePlanes`: 2 planes, 16x2, plane 1 rows `$8000, $0001`, plane 2 rows `$C000, $0000`,
    modulo 0: pixel (0,0) is 3, (1,0) is 2, (2,0) is 0, (15,1) is 1.
  - `frameToRgba(new Uint8Array([0x00, 0x0F, 0xF0, 0x00]), 2, 1)` gives `[255,0,0,255, 0,255,0,255]`.
  - `paulaHeader` and `channelRows` on a literal `paula` object (Task 18a's shape):
    `channelRows(p)[0].hz` is `PAULA_CLOCK.pal / 428` rounded, `dma` true when the channel's `dma`
    is.
  - `AMIGA.cpuSections(s, null).map((x) => x.title)` is `["68000", "Registers", "System"]` for a
    literal Amiga state; the System text contains `"overlay off"` and `"joystick: Up Fire"` for
    `pad: 17`; `AMIGA.stopWindow({ text: "AUD2 requested" }) === "amiga-paula"`,
    `AMIGA.stopWindow({ text: "blit started: BLTSIZE ..." }) === "amiga-chipset"`,
    `AMIGA.stopWindow({ text: "write at 000100" }) === null`.
  - every kind Task 18b lists, and the core's, is in `KINDS`; no kind twice.
  - `pad.test.mjs`: `bit("Fire", "amiga") === 16`, `bit("Up", "amiga") === 1`; `heldNames(5,
    "amiga") === "Up Left"`; `padInput("amiga")` after `key("ArrowRight", true)` and
    `key("KeyZ", true)` holds `8 | 16`; a gamepad's button 0 is Fire.

- [ ] **Step 3: Run, expect failures.** `sh tools/build-web.sh && node tools/web/run_tests.mjs`

- [ ] **Step 4: Implement.** `m68k-view.js` takes `esc`, `main`, `changedCell` and the 68000 and
  Registers rows out of `MD.cpuSections` unchanged; `MD.cpuSections` becomes
  `[...m68kSections(s.cpu, p?.cpu), { title: "System", html: ... }]` and `MD.sourceLines`/`focusLine`
  are `m68k-view.js`'s. `amiga-view.js` as above, its module comment saying the chipset and Paula
  panels draw with it. `PADS.amiga` in `pad.js`, whose header comment names the Amiga's joystick.

- [ ] **Step 5: Run** `node tools/web/run_tests.mjs`. Expected: PASS, the pinned MD test unchanged.
  **Step 6: Commit.**
  `git commit -m "Share the 68000's view between the Mega Drive and the Amiga, and describe the Amiga to the debugger: its spaces, events, system and joystick"`

### Task 20b: The playground debugs the Amiga: its mode, the joystick's port, listings and the mouse

**Files:**
- Modify: `web/debugger.js` (`desc.padPort`, `Debugger.listing`, the mouse), `web/app.js`
  (`MACHINES.amiga`), `web/desk/docks.js` (`MODE_OF`, `DEFAULTS`, `HOME`, `CATEGORY`),
  `web/panels/{editor,output,registers,memory,stop,find,timeline,pad,tool,reference}.js` (`"amiga"`
  in `modes`), `web/panels/pad.js` (the title from `desc.padTitle`), `web/index.html` (the Debug
  button's title)
- Modify: `tools/web/tests/desk.test.mjs`, `tools/web/tests/session.test.mjs`

**Interfaces:**
- Consumes: `AMIGA` (Task 20a), `Debugger.listing` (Task 19).
- Produces, in `createSession`'s returned object:

```js
/** The mouse (desc.mousePort): a pointer-lock move and the buttons (bit 0 left, bit 1 right).
 *  Running, moves are summed and sent once per run chunk, before it runs, as one input of
 *  dx | dy << 8 | buttons << 16 (each delta clamped to -127..127, the rest carried to the next
 *  chunk), because the timeline keeps one input per cycle and port. Paused, the sum goes in at the
 *  cursor, as togglePad's press does, and replaces what was set at that cycle. */
mouse(dx, dy, buttons),
/** The mouse's sum not sent yet, for tests: { dx, dy, buttons }. */
get mousePending(),
```

  and in `web/desk/docks.js`: `MODE_OF.amiga = "amiga"`; `HOME["amiga-chipset"] = "center"`,
  `HOME["amiga-paula"] = "right"`; `CATEGORY` of both `"machine"`;

```js
amiga: layout({ left: 0.3, right: 0.26, bottom: 0.28 }, area("editor", "output"), area("amiga-chipset"),
  area("registers", "amiga-paula", "pad"), area("timeline", "stop", "memory", "find")),
```

  (`amiga-chipset` and `amiga-paula` are registered in Tasks 21a and 21b; until then the layout test
  for `amiga` skips kinds not in `PANELS`: see Step 1.)

- [ ] **Step 1: Failing tests.**
  - `desk.test.mjs`: the known modes are `["edit", "psx", "md", "amiga"]` (lines 72-93: `editor`,
    `output`, `tool`, `reference` have `["edit", "psx", "md", "amiga"]`; `registers`, `stop`,
    `find`, `timeline`, `pad`, `memory` have `["psx", "md", "amiga"]`); `docks.MODE_OF` is
    `{ psx: "psx", genesis: "md", amiga: "amiga" }`; `defaultLayout("amiga")` has `amiga-chipset`
    alone in the center and `registers`, `amiga-paula`, `pad` on the right. The loop over modes'
    default layouts checks `amiga` too, with `PANELS[t.kind]` required from Task 21b on (this
    task's version skips the two kinds not yet registered, and Task 21b removes the skip).
  - `session.test.mjs`, with `harness("amiga", "examples/amiga/input.s", AMIGA)`:
    - `session: the Amiga's line breakpoints are at runtime addresses`: `h.s.restart()`, toggle a
      breakpoint on the line of the program's first instruction (the first `main.s` entry with
      bytes): the `breakpoints` event gives an address of `$20000` or above (the hunk's load
      address), and `run()` with flushed frames emits a `stop` with `kind === "breakpoint"` and
      `text === "breakpoint at " + that address as 6 hex digits` (it stops when the instruction
      retires).
    - `session: the joystick is port 1 on the Amiga`: paused, `togglePad("Fire")` makes
      `JSON.parse(dbg.state()).pad` 16 after a one-cycle step, and `padShown(state)` is 16 at the
      cursor.
    - `session: mouse moves are summed into one input per run chunk`: with a `Debugger` whose
      `load` returns the real session with its `input` wrapped to record `(port, value)` (`lanes`
      and `listing` passed through): `mouse(5, -3, 1)`,
      `mouse(10, 0, 1)` before a run's first chunk give exactly one `input(0, 15 | 0xFD << 8 | 1 <<
      16)`; `mouse(200, 0, 0)` gives `input(0, 127 | 0 << 8)` in one chunk and `input(0, 73)` in the
      next; nothing is sent in a chunk with no move and no button change.
    - `session: the Mega Drive and the PlayStation keep their pad on port 0` (their descriptions
      have no `padPort`).
  - `session: Debugger.listing leaves the PlayStation's and the Mega Drive's listings alone`: for
    `examples/psx/interrupts.s`, `Debugger.listing("psx", r.bytes, r.listing)` has the same
    addresses.

- [ ] **Step 2: Run, expect failures.** `sh tools/build-web.sh && node tools/web/run_tests.mjs`

- [ ] **Step 3: Implement.**
  - `createSession`: `const runtime = Debugger.listing(target, exe, listing)` once; `lineAddresses`
    and `Debugger.load(target, exe, runtime, ...)` use it. `const padPort = desc.padPort ?? 0`;
    `sendPad` and `togglePad` call `dbg.input(padPort, held)`. The mouse: `let mouseSum = { dx: 0,
    dy: 0, buttons: 0 }, mouseSent = 0, mouseAt = null`; `sendMouse()` before `dbg.run(RUN_CHUNK)`
    in `tick` (only when `desc.mousePort !== undefined`), clamping and carrying as documented;
    paused, `mouse()` sums into `mouseAt` (`{ cycle, dx, dy, buttons }`, reset when the cursor
    moves), calls `dbg.input(desc.mousePort, ...)` and refreshes. `close()` and `start()` clear
    the sums. The header comment names the mouse.
  - `app.js`: `import { AMIGA } from "./amiga-view.js"`; `MACHINES = { psx: PSX, genesis: MD,
    amiga: AMIGA }`.
  - `docks.js` as above; the panels' `modes`; `panels/pad.js` sets `ctx.setTitle(first.desc.padTitle
    ?? "Pad 1")` and its comment names the Amiga's joystick.
  - `index.html`: the Debug button's title says "(PlayStation, Mega Drive and Amiga)".

- [ ] **Step 4: Run** `node tools/web/run_tests.mjs`. Expected: PASS, every PlayStation and Mega Drive
  web test unchanged. **Step 5: Commit.**
  `git commit -m "Debug Amiga programs in the playground: their own layout, the joystick on its port, line breakpoints at the loaded addresses, and the mouse sent once per run chunk"`

### Task 21a: The chipset panel

**Files:**
- Create: `web/panels/amiga-chipset.js`
- Modify: `web/panels/index.js` (register it), `tools/web/tests/amigaview.test.mjs`,
  `tools/web/tests/desk.test.mjs` (`PANELS["amiga-chipset"].modes` is `["amiga"]`)

**Interfaces:**
- Consumes: `amiga-view.js`'s decoders; the session's `mouse()` (Task 20b); `Debugger.memory` on
  `frame`, `slots`, `chip`; `state()`'s `beam`, `copper`, `blitter`, `denise`.
- Produces: the panel `{ kind: "amiga-chipset", title: "Chipset", multi: false, modes: ["amiga"],
  mount }`, in the style of `web/panels/md-vdp.js`: one row of tab buttons, one canvas, a hover line,
  and the text under it.

  | Tab | Draws (memories read on a full refresh only, and only the open tab's) |
  |---|---|
  | Display | `frame` (800 × 572) through `frameToRgba`, the beam marked from `state.beam`; a click takes the pointer (pointer lock) and its moves and buttons go to `session.mouse`; Escape releases it |
  | DMA | `slots` as a 227 × 313 image coloured by `slotColour`; hover: line, h, `slotName` |
  | Copper | `copperList` of 256 words of `chip` from `copper.lc1`, the copper's PC marked, `copper.state` and `waiting_for` |
  | Blitter | `blitter`'s registers, `minterm(lf)`, the mode, `x`/`y` of `width`/`height`, the channel |
  | Bitplanes | `decodePlanes` of `chip` at `denise.bplpt` with `bpl1mod`/`bpl2mod`, the planes and width from `bplcon0` and `ddf`, through `denise.colors` |
  | Sprites | the 8 sprites' positions, attach and DMA state, each drawn from `chip` at its `pt` |
  | Colours | the 32 registers as swatches with their 12-bit values |

  Hover on Display and Bitplanes says the pixel's position and its colour index (Bitplanes) or
  colour (Display).

- [ ] **Step 1: Failing tests** (`amigaview.test.mjs`, on the pure parts the panel uses, added to
  `amiga-view.js`): `displayHover(x, y)` maps a canvas pixel to `{ line, x }` (`x` a low-res pixel
  in DIW units) from the frame's origin (`amiga/timing.rs`'s `FRAME_Y0` = $1A, `FRAME_X0` = $3C):
  `displayHover(0, 0)` is `{ line: 0x1A, x: 0x3C }`, `displayHover(8, 2)` is `{ line: 0x1B, x:
  0x40 }` (two rows a line, two high-res columns a low-res pixel); `slotsHover(227 * 44 + 20)` is
  `{ line: 44, h: 20 }`; `planeWidth(denise)` is 320 for a low-res DDF of $38-$D0 and 640 for
  high-res $3C-$D4; `PANELS["amiga-chipset"]` exists with
  `modes` `["amiga"]` and `docks.HOME["amiga-chipset"] === "center"`.

- [ ] **Step 2: Run, expect failures. Step 3: Implement** the panel and register it in
  `web/panels/index.js` (after `md-vdp`). The pointer lock: `canvas.requestPointerLock()` on a click
  in the Display tab; `mousemove` while locked calls `S().mouse(e.movementX, e.movementY,
  buttons)`, `mousedown`/`mouseup` update `buttons` (button 0 → bit 0, button 2 → bit 1) and call it
  with no move; `pointerlockchange` to unlocked sends buttons 0. The panel's `unmount` releases the
  lock.

- [ ] **Step 4: Run** `sh tools/build-web.sh && node tools/web/run_tests.mjs`. Expected: PASS. Then
  in the playground (`web/`, served as for the other machines): target `amiga`,
  `examples/amiga/copper.s`, Debug, run a few frames, stop, step back a few instructions, and look
  at each tab; `examples/amiga/input.s`, click the Display, move the mouse: its sprite moves.
  **Step 5: Commit.**
  `git commit -m "Add the Amiga's chipset panel: the picture with the beam and the mouse, the DMA slot map, the copper list, the blitter, bitplanes, sprites and colours"`

### Task 21b: The Paula panel

**Files:**
- Create: `web/panels/amiga-paula.js`
- Modify: `web/spu-view.js` (`playSamples` and `wavOf` take the rate), `web/panels/psx-spu.js`
  (unchanged behaviour: it keeps the default rate, 44,100), `web/panels/index.js`,
  `tools/web/tests/{spuview,amigaview,desk}.test.mjs` (`HOME` and `CATEGORY` for `amiga-paula` came
  with Task 20b)

**Interfaces:**
- Consumes: `amiga-view.js`'s `paulaHeader`, `channelRows`, `AMIGA.audio`; the session's
  `audioRange`, `playback`, `setExtraBreakpoints`; `Debugger.audio`, `Debugger.memory(lc, len * 2,
  "chip")`.
- Produces:

```js
// web/spu-view.js
export function playSamples(samples, out = globalThis, { loop = false, onended = () => {}, rate = RATE } = {});
export function wavOf(samples, rate = RATE);
```

  and the panel `{ kind: "amiga-paula", title: "Paula", multi: false, modes: ["amiga"], mount }`,
  as `psx-spu.js` is for the SPU:
  - the header: `paulaHeader(state.paula)` (INTENA and INTREQ by name, the level, ADKCON), and
    "audio log full" when `state.audiofull`;
  - ▶ (the selection, or the visible range), ▶| (the cursor to the frontier), ■, loop, WAV: as the
    SPU panel's, through `sess.audioRange`, `sess.dbg.audio`, `playSamples(..., { rate:
    AMIGA.audio.sampleRate })` and `wavOf(samples, AMIGA.audio.sampleRate)` (file
    `paula-<from>-<to>.wav`); the playhead is `sess.playback = { p, from, to, cycle }` with
    `cycle = from + round(position * sampleRate * sampleCycles)`, capped at `to`;
  - break on: `AUD0`, `AUD1`, `AUD2`, `AUD3` checkboxes giving `int:AUD0` ... `int:AUD3` through
    `sess.setExtraBreakpoints` (cleared on unmount);
  - the four channels, one row each from `channelRows`: DMA on/off, the state machine's state, LC,
    LEN, PER and its frequency, a volume bar (0-64), the output byte, PT and the words left; under
    each, a strip of the channel's block (`dbg.memory(lc, len * 2, "chip")` as signed bytes, drawn
    as a waveform, the playing word marked from PT); a click on the strip opens a memory panel on
    `chip` at LC (`ctx.open("memory", { space: "chip", addr }, { reuse: true })`);
  - drawn only while it can be seen, as the SPU panel.

- [ ] **Step 1: Failing tests.**
  - `spuview.test.mjs`: `wavOf(samples, 44061)` writes 44,061 at byte 24 and 176,244 at byte 28;
    `wavOf(samples)` still writes 44,100; `playSamples(samples, fake, { rate: 44061 })` on the test's fake context (its
    `createBuffer` now records its third argument) creates its buffer at 44,061.
  - `amigaview.test.mjs`: `paulaBreakpoints({ AUD0: true, AUD3: true })` (exported from
    `amiga-view.js`, the checkbox state to breakpoint strings) is `["int:AUD0", "int:AUD3"]`;
    `playheadCycle(1000, 3000, 0.01, AMIGA.audio)` is `1000 + Math.round(0.01 * 44061 * 161)`
    capped at 3000; `blockStrip(bytes, width)` gives per column the min and max signed byte.
  - `desk.test.mjs`: `PANELS["amiga-paula"].modes` is `["amiga"]`, `docks.HOME["amiga-paula"] ===
    "right"`, and the `amiga` default layout's kinds are all registered (the skip of Task 20b goes).

- [ ] **Step 2: Run, expect failures. Step 3: Implement** the rate parameter, the panel (registered
  after `amiga-chipset`), and the three helpers in `amiga-view.js`.

- [ ] **Step 4: Run** `sh tools/build-web.sh && node tools/web/run_tests.mjs`. Expected: PASS, the
  SPU's tests unchanged. Then in the playground: `examples/amiga/audio.s`, Debug, run 2 seconds,
  Shift+drag a stretch on the timeline (the Audio lane shows its waveform), ▶ plays it at the
  Amiga's rate with the playhead moving, WAV saves it; check AUD0 and run: it stops on "AUD0
  requested" and brings the Paula panel to the front. **Step 5: Commit.**
  `git commit -m "Add the Amiga's Paula panel: its interrupts, the four channels with their blocks, playing and saving the timeline's selection at Paula's rate, and breaking on the audio interrupts"`

### Task 22: Web tests through the whole debugger

**Files:**
- Modify: `tools/web/tests/debugger.test.mjs` (raw WASM), `tools/web/tests/session.test.mjs`
  (through `createSession` and `AMIGA`)

- [ ] **Step 1: Write the tests.**
  - `debugger.test.mjs`, with `amigaSession(example)` (as `mdSession`: `check("amiga", ...)`, then
    `necro.Debugger.listing("amiga", r.bytes, r.listing)` and `necro.Debugger.load("amiga", r.bytes,
    listing, {})`):
    - `debugger (Amiga): loads, runs to a custom register write, steps back`:
      `Debugger.lanes("amiga")[0] === "68k"` and it includes `"Paula"` and `"Audio"`;
      `Debugger.spaces("amiga").join() === "cpu,chip,rom,custom,frame,slots"`; on
      `examples/amiga/copperlist.s` `set_breakpoints(["custom:180"])`, `run(3_000_000)` stops with
      kind `breakpoint` and text `COLOR00 (180) written`; `state()` has `machine: "amiga"` and
      `copper.state` a string;
      `step_instr(-1)` goes back; `events(back - 2000, back, ["copper", "custom", "slots"], 200)`
      has a `copper` point; `memory(0, 4, "rom")` is the ROM's first long (`00 08 00 00`).
    - `debugger (Amiga): every event kind is one the description knows`: `events` over one frame of
      `copper.s` with every lane: each run's and point's kind is in `AMIGA.kinds` (imported from
      `web/amiga-view.js`).
    - `debugger (Amiga): the audio log has a stereo sample every 161 cycles`: after
      `run(161 * 1000)` on `examples/amiga/audio.s`, `audio(0, 161 * 1000).length === 2000`.
    - `debugger (Amiga): the joystick and the mouse are recorded and replayed`: on
      `examples/amiga/input.s`, run to frame 10 (find in the test the first frame at which its main
      loop reads JOY1DAT, by a `read:DFF00C-DFF00D` breakpoint, and start the inputs after it),
      `input(1, 8)` (right) and `input(0, 20)` (mouse +20, 0), run 5 frames: the `denise.sprites`
      positions differ from those of a run with no input at the same cycle; then seek back before
      the inputs and forward to the same cycle: the same `state()` (`cpu`, `denise.sprites`,
      `input`) as the live run.
    - `debugger (Amiga): no VS Code description, listings at the hunks' addresses`:
      `Debugger.describe("amiga")` throws; every address `Debugger.listing("amiga", ...)` gives for
      `main.s` is at least `0x20000`; the known-targets test's error names `amiga`.
  - `session.test.mjs`: `session: the Amiga's session and description` (as the Mega Drive's: run a
    step, `machine === "amiga"`, `AMIGA.cpuSections(st, null)` titles, `AMIGA.position(st)` starts
    with `"frame "`); `session: a pc breakpoint on the Amiga stops after the line's instruction`
    (a line breakpoint in `input.s`'s main loop: the stop's `state.cpu` shows the next
    instruction running or latched, as on the Mega Drive).

- [ ] **Step 2: Run** `sh tools/build-web.sh && node tools/web/run_tests.mjs`. Expected: PASS, with
  the PlayStation's and the Mega Drive's tests. **Step 3: Commit.**
  `git commit -m "Test the Amiga debugger end to end in the browser build: breakpoints, stepping back, the lanes, the audio log and input replay"`

**End of Phase B.** Report to the user: what the debugger shows for the Amiga, how the panels look
on `copper.s`, `blitter.s`, `audio.s` and `input.s`, and anything the web tests could not reach.

---

## Phase C: the references

### Task 23: vAmiga and FS-UAE in the tools image (a check first)

**Files:**
- Modify: `tools/docker/Dockerfile`

- [ ] **Step 1: Check before building anything around them** (on the build box, in a scratch
  container): find vAmiga's latest release tag; check that its core builds on Linux without the macOS
  GUI and can run headless with a script that loads a ROM file as Kickstart, runs N frames and saves
  chip RAM and a screenshot (its RetroShell commands, if a headless runner exists at that tag). Check
  that FS-UAE builds with Lua (`--enable-lua`) and that its Lua shell can read chip RAM after N frames
  with a 256 KB ROM given as `kickstart_file`. Record what works in
  `C:\Users\rober\AppData\Local\Claude-Data\claude_pzs8sxrjxfjjc\side-session-notes\local_1456cec1-452a-4d90-96a6-23875b7a543e\amiga-references.md`
  (or the repo's `tools/vm/README` if that folder is gone).

- [ ] **Step 2: If either can't be scripted headless at a pinned version, stop and report to the
  user** with what was tried; do not build the comparison around it. If both work:

- [ ] **Step 3: Add them to the Dockerfile**, each built from its pinned tag (a comment names the tag
  and the date), and rebuild the image on the build box. **Step 4: Commit:**
  `git commit -m "Build vAmiga and FS-UAE from pinned releases in the tools image, to check the Amiga against"`

### Task 24: Comparing with vAmiga, MAME and FS-UAE, and settling the estimates

**Files:**
- Modify: `tools/vm/compare.py` (`--target amiga`)
- Create: `tools/vm/amiga_mame.lua`, the vAmiga and FS-UAE scripts next to it
- Modify: `crates/necro-vm/src/amiga/timing.rs` and the components whose `ESTIMATE`s move
- Modify: `crates/necro-vm/tests/amiga_programs.rs` (expected result blocks)

- [ ] **Step 1: The comparison.** `compare.py --target amiga <program.s> --frames N`: assembles the
  program, builds the ROM with `necro -t 68000` from `tests/emulator/support/amiga_boot.s`, runs it in
  the VM (`necro-vm`'s CLI, extended with an `--amiga` mode if needed), in MAME (`a500 -bios kick13`
  with the ROM as `315093-02.u2`, as `tools/emulator/run_tests.py` does), in vAmiga and in FS-UAE,
  and compares chip RAM (the result block first), the picture, and for MAME the instruction trace
  (loops folded, as for the PlayStation). Cycle differences against MAME are reported, not failed.
  Known differences go in `KNOWN_MAME_DIFFERENCES`, `KNOWN_FSUAE_DIFFERENCES`, each with the
  reference that decides it.

- [ ] **Step 2: Settle every `ESTIMATE`.** For each test program in `tests/vm/amiga/`, compare its
  result block with vAmiga's. Where they differ, change the estimate (slot positions, the 68000's
  phase, `E_SYNC`/`E_MIN_WAIT`, `IPL_DELAY`, `COPPER_WAKE`, the blitter patterns, sprite DMA's first
  line, the CIA timer start delay) until they match, keeping the comment's `ESTIMATE` and adding
  "matches vAmiga <tag>". Where vAmiga and MAME disagree and the HRM doesn't decide, FS-UAE is the
  third opinion; record the disagreement in the comment. Then put vAmiga's result blocks in
  `amiga_programs.rs` as the expected values.

- [ ] **Step 3: Every example** against all three: pictures after N frames (the frame buffer cropped
  to the window vs each emulator's screenshot), recorded as the comparison's output in the notes file.

- [ ] **Step 4: Run** `cargo test -p necro-vm --release`. Expected: PASS. **Step 5: Commit:**
  `git commit -m "Check the Amiga against vAmiga, MAME and FS-UAE, and settle its timing estimates on vAmiga"`

### Task 25: Final checks and docs

**Files:**
- Modify: `README.md` (the Debugger section), `tools/docs/data/platform/amiga.json` (the stand-in ROM
  starts programs in user mode; the debugger), regenerated `docs/reference/amiga.md`

- [ ] **Step 1: Docs.** Add the Amiga to the README's Debugger section (what it shows, the input,
  that it boots the project's own ROM and never Kickstart). Note the user-mode entry in
  `amiga.json`'s programming notes, then `node tools/docs/build.mjs` and check the diff of
  `docs/reference/amiga.md`.

- [ ] **Step 2: Everything.** `cargo test --workspace`, `cargo test -p necro-vm --release`,
  `node tools/web/run_tests.mjs`, the MAME emulator tests on the build box
  (`tools/emulator/run_tests.py`), the 68000 vectors. Expected: all pass.

- [ ] **Step 3: Commit:**
  `git commit -m "Document the Amiga debugger"`

- [ ] **Step 4: Report** to the user: what's done, the `ESTIMATE`s settled and any left, the known
  differences with each emulator, and that milestone 2 (the floppy, vAmigaTS and Amiga Test Kit)
  is next.
