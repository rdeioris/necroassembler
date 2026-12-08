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
After the Mega Drive branch merges, the core moves to `crates/necro-vm/src/m68k/`, the Amiga gets its
own lanes and joins the generic `Session`, the WASM `Debugger` and the debugger page through
`web/amiga-view.js`.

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
- **Until `claude/megadrive-debugger-05705d` has merged into master** (Phase A), do not edit:
  `crates/necro-vm/src/genesis/**`, the lanes in `crates/necro-vm/src/trace.rs`,
  `crates/necro-vm/src/session.rs`, `crates/necro-vm/src/psx/session.rs`,
  `crates/necro-wasm/src/debugger.rs`, `web/debugger.js`, `web/pad.js`, `web/index.html`,
  `web/md-view.js`, `crates/necro-vm/tests/common/mod.rs`. Phase A only adds files, plus the line
  `pub mod amiga;` in `crates/necro-vm/src/lib.rs` and the boot ROM's changes (Task 1).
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
   on a branch cut from `claude/megadrive-debugger-05705d`. Phase B (Tasks 17-22) begins with
   `git merge master` after that branch has merged, and fails fast if it has not: Task 17's first
   step checks `git merge-base --is-ancestor claude/megadrive-debugger-05705d master`. Phase C
   (Tasks 23-25) needs Phase B.
2. **Wait causes.** The core saves `M68k::waiting` as an index into the private
   `const CAUSES: &[&str] = &[BUS_GRANTED, "test", STOPPED]` in `genesis/m68k/mod.rs`, and saving a
   cause missing there panics. Phase A cannot edit that file, so **every Amiga wait answers
   `Reply::Wait(amiga::bus::HELD)`** where `pub const HELD: &str = "bus granted to DMA"` (the same
   text as the core's `BUS_GRANTED`, so it is found in `CAUSES`). The bus records the real cause in
   `System::wait_cause` (`"bitplane DMA"`, `"copper"`, `"blitter"`, `"sprite DMA"`, `"audio DMA"`,
   `"refresh"`, `"disk DMA"`, `"E clock"`, `"even cycle"`) and reports it on the `slots` lane.
   Task 17 replaces `CAUSES` with a shared table that includes the Amiga's causes, and the Amiga
   switches to passing the real cause.
3. **The 68000 gets even colour clocks only.** The HRM: the 68000 uses the even-numbered memory
   cycles; odd ones go to refresh, disk, audio, sprites and bitplanes 1-4. A chip-bus access is
   answered `Ready` only on the first tick of an even CCK that Agnus gave to the 68000; on any other
   tick it waits (cause `"even cycle"` or the owner). The phase is `ESTIMATE`, settled in Task 24.
4. **Lanes before the merge.** Phase A reports only on lanes that exist: `M68k`, `Bus`, `Wait`,
   `Exception` (from the core), `Irq`, `Slots`, `Line`, `Audio`, `Pad`. Copper, blitter, custom and
   CIA events are added with their lanes in Task 18.
5. **Test helpers without touching `tests/common/mod.rs`.** Amiga integration tests include
   `crates/necro-vm/tests/common/amiga.rs` with `#[path = "common/amiga.rs"] mod amiga_common;`.
6. **The ROM is not a `PagedMem`.** It is `System::rom: Vec<u8>`, never in `memories()`, not saved.
7. **Endianness.** Chip RAM is bytes in address order. Amiga code never uses `PagedMem::read16`
   (little-endian) for 68000 words: `amiga::be16(mem, a)` and `amiga::set_be16(mem, a, v)` do.
   Task 17 moves them, with the Mega Drive's identical pair, to `crate::mem`.
8. **Listing addresses.** necroassembler lists hunk `n`'s addresses as `n * 0x0100_0000 + offset`
   (`SECTION_STRIDE`). `amiga::hunks::Hunks` computes each hunk's load address exactly as the ROM
   does, and `Hunks::runtime(listing_addr)` gives the address the 68000 sees. Task 3 pins this with a
   test.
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

Phase B (after the merge):

| File | Change |
|---|---|
| `crates/necro-vm/src/m68k/**` | moved from `genesis/m68k/`; `causes.rs` with the shared cause table |
| `crates/necro-vm/src/genesis/**` | uses `crate::m68k`; 68000 constants moved out of `genesis/timing.rs` |
| `crates/necro-vm/src/mem.rs` | `be16`, `set_be16` |
| `crates/necro-vm/src/trace.rs` | `Copper`, `Blitter`, `Custom`, `CiaA`, `CiaB` lanes |
| `crates/necro-vm/src/amiga/lanes.rs` | the Amiga's lanes in display order |
| `crates/necro-vm/src/amiga/debuggable.rs` | `impl Debuggable for Amiga` |
| `crates/necro-vm/tests/amiga_snapshots.rs` | the generic snapshot checks |
| `crates/necro-wasm/src/debugger.rs` | `load("amiga")` assembling the ROM; `{ rom }` |
| `web/m68k-panel.js` | the 68000 panel, out of `md-view.js` |
| `web/md-view.js` | uses `m68k-panel.js` |
| `web/amiga-view.js` | the Amiga panels and the chipset column |
| `web/pad.js`, `web/index.html` | the Amiga's buttons; Debug for `amiga` |
| `tools/web/tests/amigaview.test.mjs` | amiga-view helpers |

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

## Phase B: the debugger, after the Mega Drive merge

### Task 17: The 68000 moves out of genesis/, with shared wait causes

**Files:**
- Move: `crates/necro-vm/src/genesis/m68k/` → `crates/necro-vm/src/m68k/`
- Create: `crates/necro-vm/src/m68k/causes.rs`
- Modify: `crates/necro-vm/src/lib.rs`, `crates/necro-vm/src/genesis/**` (imports), `genesis/timing.rs`,
  `crates/necro-vm/src/mem.rs`, `crates/necro-vm/src/amiga/**`, `crates/necro-vm/tests/m68k_*.rs`

**Interfaces:**
- Produces:

```rust
// m68k/causes.rs
/// Every wait cause any machine's bus gives the 68000, so `M68k::waiting` can be saved as an index.
pub const CAUSES: &[&str] = &[
    BUS_GRANTED, "test", STOPPED,
    /* the Mega Drive's, as genesis/m68k/mod.rs's CAUSES lists them at the merge */
    "bitplane DMA", "sprite DMA", "audio DMA", "disk DMA", "refresh", "copper", "blitter",
    "E clock", "even cycle",
];
// mem.rs
pub fn be16(m: &PagedMem, a: usize) -> u16;
pub fn set_be16(m: &mut PagedMem, a: usize, v: u16);
// m68k/timing.rs: BUS_CYCLE, DTACK_CLOCK, RESET_IDLE, RESET_LINE, INTERRUPT_CLOCKS
```

- [ ] **Step 1: Check the merge.** Run `git fetch` (if a remote exists) and
  `git merge-base --is-ancestor claude/megadrive-debugger-05705d master`. If it fails, stop: Phase B
  must wait. Otherwise `git merge master` and resolve conflicts keeping both sides.

- [ ] **Step 2: Move.** `git mv crates/necro-vm/src/genesis/m68k crates/necro-vm/src/m68k`; add
  `pub mod m68k;` to `lib.rs`; move the 68000's constants out of `genesis/timing.rs` into
  `m68k/timing.rs` (the Mega Drive's bus constants such as `IACK_VPA_WAIT` stay); in `genesis/mod.rs`
  `pub use crate::m68k;` so `crate::genesis::m68k::...` paths keep compiling, then change every path
  in `genesis/`, `amiga/` and the tests to `crate::m68k` / `necro_vm::m68k` and remove that re-export.
  Update the lane docs of `Lane::M68k`, `Wait`, `Exception` to say "the 68000" rather than "the Mega
  Drive's 68000".

- [ ] **Step 3: Shared causes.** Move `CAUSES` into `m68k/causes.rs` as above, with every cause the
  Mega Drive's bus passes (grep `Reply::Wait(` in `genesis/`). Add a test that every string any
  machine's bus passes to `Reply::Wait` is in `CAUSES` (a test in `causes.rs` listing the bus modules'
  cause constants: make each machine's causes `pub const` in its `bus.rs` so the test can name them).
  In `amiga/bus.rs`, remove `HELD` and pass `wait_cause`'s value itself to `Reply::Wait`.

- [ ] **Step 4: Shared big-endian helpers.** Move `be16`/`set_be16` to `mem.rs`; delete the copies in
  `genesis/mod.rs` and `amiga/mod.rs`, importing `crate::mem::{be16, set_be16}`.

- [ ] **Step 5: Run everything.** `cargo test -p necro-vm`; with the vectors fetched
  (`python tools/vm/fetch-68000-tests.py`), `cargo test -p necro-vm --release --test m68k_vectors`.
  Expected: PASS, every vector. **Step 6: Format the files you touched and commit:**
  `git commit -m "Move the 68000 out of the Mega Drive into its own module shared with the Amiga, with one table of wait causes"`

### Task 18: The Amiga's lanes

**Files:**
- Modify: `crates/necro-vm/src/trace.rs` (variants `Copper`, `Blitter`, `Custom`, `CiaA`, `CiaB`;
  names `copper`, `blitter`, `custom`, `CIA-A`, `CIA-B`)
- Create: `crates/necro-vm/src/amiga/lanes.rs`
- Modify: `agnus/copper.rs`, `agnus/blitter.rs`, `bus.rs`, `cia.rs`

**Interfaces:**
- Produces: `pub fn lanes() -> Vec<Lane>`: `M68k, Bus, Wait, Exception, Irq, Slots, Copper, Blitter,
  Custom, Line, Audio, CiaA, CiaB, Pad`.

- [ ] **Step 1: Failing tests** (one per lane, each running a short hand-made ROM or a test program
  with `Trace::on()`): the copper lane has a point per instruction with the text
  `"MOVE COLOR00=0F00"`, `"WAIT v=2C h=06"` (h as the compare uses it), `"SKIP v=.. h=.."`; the
  blitter lane has one run per blit from BLTSIZE to the final D with `"ABCD lf=CA 2x3 asc"` (or
  `"line octant 3"`, `"fill incl"`); the custom lane a point per write with the register name and a
  decoding for DMACON, INTENA, INTREQ, BPLCON0 (`"DMACON set DMAEN BPLEN COPEN"`); the CIA lanes
  points for underflows (`"timer A underflow"`), ICR reads, port writes (`"PRA = 02 (OVL off)"`) and
  TOD alarms; `Lane::parse("copper", &lanes())` finds the lane.

- [ ] **Step 2: Run, expect failures. Step 3: Implement** with `trace.point`/`trace.span` in each
  component (pass `trace` and `cycle` where the components don't have them yet: `System::chipset`
  already gets `trace`). **Step 4: Run.** Expected: PASS. **Step 5: Format and commit:**
  `git commit -m "Give the Amiga its own lanes: the copper's instructions, each blit, custom register writes and both CIAs"`

### Task 19: The Amiga in a session and in WASM

**Files:**
- Create: `crates/necro-vm/src/amiga/debuggable.rs`, `crates/necro-vm/tests/amiga_snapshots.rs`
- Modify: `crates/necro-wasm/src/debugger.rs`, `crates/necro-wasm/Cargo.toml` only if needed (it
  already depends on `necroassembler`)

**Interfaces:**
- Consumes: `Debuggable` and `Session<M>` (Mega Drive plan Tasks 1-3); `tests/common/snapshots.rs`
  (its Task 4).
- Produces: `impl Debuggable for Amiga` with `lanes()`, `state_json`, `spaces()` =
  `["cpu", "chip", "rom", "custom", "frame", "slots"]`, `memory(space, addr, len)` without side
  effects (`cpu` through `System::peek8`), `set_breakpoints`, `line_key(addr) = addr & 0xFF_FFFF`,
  `SNAPSHOT_EVERY = 100_000`, the PlayStation's events window and search budget, and the sample rate
  (`CPU_HZ / SAMPLE_TICKS` = 44,061); if `Debuggable` has no sample-rate item yet, add
  `fn sample_rate(&self) -> u32` with the PlayStation's 44,100 as its default and have the session
  report it in the JSON its audio call returns.

- [ ] **Step 1: Failing tests:** `amiga_snapshots.rs` runs the generic checks on `copper.s` and
  `blitter.s` (a seek equals a forward run; stepping back over a frame matches the forward run).
  A Rust test of necro-wasm's helper (a plain function `amiga_rom(exe: &[u8]) -> Result<Vec<u8>,
  String>` in `debugger.rs`, tested in `crates/necro-wasm/tests/` or a `#[cfg(test)]` module) gives
  the same bytes as `tests/common/amiga.rs`'s `boot_rom`.

- [ ] **Step 2: Run, expect failures. Step 3: Implement.** `amiga_rom` assembles
  `include_str!("../../../tests/emulator/support/amiga_boot.s")` for `68000` with a `MemoryFs`
  holding `program.exe`. `Debugger.load("amiga", exe, listing, options)`: with `options.rom` use it
  (and ignore `exe`), else `amiga_rom(exe)`; build the line table from `listing` through
  `Hunks::parse(exe)?.runtime(entry.address)`; `Debugger.lanes("amiga")`.

- [ ] **Step 4: Run** `cargo test -p necro-vm --release --test amiga_snapshots` and
  `cargo test -p necro-wasm`. Expected: PASS. **Step 5: Format and commit:**
  `git commit -m "Debug Amiga programs through the shared session and the WASM debugger, booting them with the stand-in Kickstart built in the browser"`

### Task 20: A shared 68000 panel, the Amiga's view and its input

**Files:**
- Create: `web/m68k-panel.js`, `web/amiga-view.js`
- Modify: `web/md-view.js` (uses `m68k-panel.js`), `web/pad.js` (the Amiga's table), `web/index.html`
  (Debug for `amiga`), `web/debugger.js` only where the Mega Drive work left a per-target switch
- Create: `tools/web/tests/amigaview.test.mjs`

- [ ] **Step 1: Failing web tests** (`tools/web/tests/amigaview.test.mjs`, in the style of the Mega
  Drive's `mdview.test.mjs`): `m68k-panel.js` renders the same HTML for a given 68000 state as
  `md-view.js` did before the move (snapshot a string from the current `md-view.js` first); the Amiga
  pad table maps arrows and Z to joystick bits 0-4; a pointer-lock mouse move of (+5, -3) with the
  left button becomes `input(0, 0x0001_FD05)`.

- [ ] **Step 2: Run** `node tools/web/run_tests.mjs`, expect failures. **Step 3: Implement.** Move
  the 68000 panel out of `md-view.js` unchanged; `amiga-view.js` builds the CPU column (the panel,
  the system box: Paula's INTENA/INTREQ by name, the CIAs' timers and ICR, the overlay, the input)
  and registers the memory spaces. The mouse: clicking the Display canvas calls
  `requestPointerLock()`; `mousemove`'s `movementX/Y` (clamped to ±127) and the buttons go to
  `input(0, ...)`; Escape releases.

- [ ] **Step 4: Run** the web tests and the PlayStation's and Mega Drive's. Expected: PASS.
  **Step 5: Commit:**
  `git commit -m "Share the 68000 panel between the Mega Drive and the Amiga, and add the Amiga's CPU column with its joystick and mouse"`

### Task 21: The chipset column

**Files:**
- Modify: `web/amiga-view.js`, `tools/web/tests/amigaview.test.mjs`

- [ ] **Step 1: Failing tests** for the decoders (pure functions exported by `amiga-view.js`):
  `slotColour(code)` gives each owner its colour and `slotName(code)` its name (codes from Task 6);
  `copperList(words, pc)` disassembles `[0x0180, 0x0F00, 0x2C07, 0xFFFE, 0xFFFF, 0xFFFE]` as
  `MOVE COLOR00,$0F00`, `WAIT $2C,$06`, `WAIT $FF,$FE (end)` with the line at `pc` marked;
  `minterm(0xCA)` gives `"AB + ¬AC"`; `decodePlanes(chip, pointers, modulo, planes, w, h)` gives the
  colour indices of a known 2-plane 16x2 image; `frameToRgba(frame)` turns 12-bit colours into RGBA.

- [ ] **Step 2: Run, expect failures. Step 3: Implement** the tabs of the spec's table: Display (the
  frame buffer, the beam marked from `state().beam`), DMA (the `slots` memory as a 227 × 313 image,
  hover: line, h, owner, and the address the owner used when the state has it), Copper, Blitter,
  Bitplanes, Sprites, Colours, Audio (four channels: state, period, volume, and a scope of the last
  samples through the SPU tab's audio path). Hover shows the pixel's position and colour index on
  Display and Bitplanes.

- [ ] **Step 4: Run** `node tools/web/run_tests.mjs`. Expected: PASS. Then build the web
  (`tools/build-web.sh`), open the playground with the `amiga` target and `examples/amiga/copper.s`,
  press Debug, run to `line:100`, step back, and look at each tab. **Step 5: Commit:**
  `git commit -m "Add the Amiga's chipset column: the picture, the DMA slot map, the copper list, the blitter, bitplanes, sprites, colours and audio"`

### Task 22: Web tests through the whole debugger

**Files:**
- Modify: `tools/web/tests/` (the debugger's end-to-end tests, as the Mega Drive's Task 25 added)

- [ ] **Step 1: Write the tests:** load `examples/amiga/copperlist.s` through the WASM build, run to a
  `custom:180` breakpoint, step back one instruction, check `state()` (`machine`, `copper.state`) and
  `events()` (a `copper` lane point), decode a bitplane and the copper list through `amiga-view.js`,
  replay a recorded joystick press and a mouse move in `examples/amiga/input.s` and check the sprite
  moved (`state().denise.sprites[2].pos` changes).

- [ ] **Step 2: Run** `node tools/web/run_tests.mjs`. Expected: PASS, with the PlayStation's and Mega
  Drive's tests. **Step 3: Commit:**
  `git commit -m "Test the Amiga debugger end to end in the browser build: breakpoints, stepping back, the copper and input replay"`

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
