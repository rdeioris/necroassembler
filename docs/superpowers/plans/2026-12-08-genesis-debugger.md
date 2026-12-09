# Mega Drive cycle debugger: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development
> (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** the playground's Debug button works for the `genesis` target: a bus-cycle-exact 68000, the
system around it, and a slot-exact VDP that draws the picture, on the same timeline, session, WASM
bindings and debugger page as the PlayStation, which are generalised for it.

**Architecture:** `necro-vm` gains `session.rs` (`Session<M: Debuggable>`, moved out of `psx/`) and
a `genesis/` module: `Genesis` owns a `M68k` core and a `System` (bus, VDP, I/O, Z80 and sound
stubs) and ticks once per 68000 clock. The 68000 is a sequencer of steps (bus cycles of 4+ clocks
and idle clocks) generated per instruction; the bus answers each access with a wait or a value.
The VDP counts master clocks, runs its slot table, FIFO and DMA on them, and draws each line into a
frame buffer when the line's active display starts. The WASM `Debugger` holds either machine behind
an object-safe trait; `web/debugger.js` keeps the shared UI and loads `psx-view.js` or
`md-view.js`.

**Tech stack:** Rust 2021 with no new dependencies in `necro-vm`; plain JS (ES modules) in the
playground; Python 3 (standard library only) for the tools; MAME and BlastEm 1.0 in the
`necro-tools` Docker image on the build box.

**Spec:** `docs/superpowers/specs/2026-12-08-genesis-debugger-design.md`. Read it before starting any
task. Also read `docs/superpowers/specs/2026-12-07-psx-cycle-debugger-design.md`: the framework
this plan generalises is described there.

## Global constraints

- One tick is one 68000 clock = 7 master clocks; the master clock is 53,693,175 Hz (NTSC). A line is
  3420 master clocks (488.57 68000 clocks); a frame is 262 lines. Every timing constant lives in
  `crates/necro-vm/src/genesis/timing.rs`; one that no public document decides is marked
  `ESTIMATE` in a comment that names the reference it follows (normally BlastEm).
- Results (registers, memory, bus sequences, VRAM, the frame buffer) must be exact.
- Save and restore must be exact: every field of every component is saved; restoring a snapshot and
  running on gives byte-identical state. Nothing depends on the wall clock or randomness.
- No code is taken from other emulators (MAME, BlastEm, Genesis Plus GX, Musashi, Moira, fx68k are
  not to be copied). Behaviour comes from the spec's sources.
- SingleStepTests' 68000 files are **never committed** (no licence). They live in
  `target/68000-tests/`, fetched by `tools/vm/fetch-68000-tests.py` at commit
  `e0d5ece9670205cc84a0101081837deb446f86a3`.
- `necro-vm` gets no new dependencies, not even dev-dependencies: the fetch script (Task 7)
  converts the gzipped JSON vectors into a plain text format the Rust test reads.
- Never touch `crates/necro-vm/src/psx/spu*` (another session's work).
- Commit messages are high level and readable by a human, with **no co-author trailer**. Never
  commit `media/`. Push only when the user asks.
- Assembly sources use necroassembler's own syntax (68000: `move.w #$2700,sr`, `dc.l`, `dcb.l`,
  `.cartridge`, local labels `.loop`); no GNU-as directives.
- Code style follows the repo: `//!` module docs that explain the hardware, `///` on public items,
  tests in `#[cfg(test)] mod tests` at the bottom of each file, lines up to about 120 columns,
  `Component`-style `save`/`restore` on every stateful struct.
- Local commands (Windows): `cargo test -p necro-vm`; `cargo test -p necro-vm --release` for the
  long tests; `node tools/web/run_tests.mjs` after `tools/build-web.sh` (builds `web/pkg`).
- Build box: `ssh roberto@192.168.173.111`. Use the directory `~/necro-build-md` (not
  `~/necro-build`, which other sessions use). Sync with:
  `tar cf - --exclude=target --exclude=.git --exclude=node_modules --exclude=media --exclude=web/pkg . | ssh roberto@192.168.173.111 "mkdir -p ~/necro-build-md && cd ~/necro-build-md && tar xf - && find . -name '*.sh' -exec sed -i 's/\r$//' {} +"`
  Docker there:
  `docker run --rm --shm-size=1g -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools ...`

## Decisions made while planning

1. **Lanes stay one enum** (spec updated): `trace::Lane` gains the Mega Drive's variants, each
   machine lists its lanes, `Lane::parse(name, &lanes)` looks names up in that list. No PSX call
   site changes, so `psx/spu*` stays untouched.
2. **Order around the SPU branch.** Tasks 1-5 change shared files the `claude/psx-spu` branch also
   changes (`trace.rs`, `lib.rs`, `psx/session.rs`, `psx/state.rs`, `crates/necro-wasm/src/debugger.rs`,
   `web/debugger.js`, `web/index.html`). Before Task 1, run `git merge master`; if the SPU branch has
   not merged into master yet, **do Tasks 6-23 first** (they only add files under `genesis/`, tests
   and tools, plus a `pub mod genesis;` line in `lib.rs`) and come back to Tasks 1-5 after it has.
   Tasks 24-27 need Tasks 1-5. At every task that edits a shared file, `git merge master` first and
   keep both sides of any conflict.
3. **Instruction families and the vectors.** The 68000 tasks (8-13) give the sequencer, the
   effective-address engine and the complete code pattern for one instruction of each family, and
   list every opcode of the family with the files of SingleStepTests that must pass. The acceptance
   test of each such task is that the files listed pass in `m68k_vectors.rs` (Task 7) with zero
   failures, plus the unit tests shown. Writing out every one of the 68000's opcodes as plan code
   would duplicate the vectors, which are the precise specification of each one's bus sequence.
4. **The ROM is not a `PagedMem`.** It is a `Vec<u8>` (`Genesis::rom`), never in `memories()`, and is
   not saved: it never changes.
5. **Endianness.** All Mega Drive memories are stored as bytes in address order. `PagedMem::read16`
   is little-endian, so Mega Drive code never uses it for 68000 words: `genesis::be16(mem, a)` and
   `genesis::set_be16(mem, a, v)` read and write big-endian words.

## File map

Shared (Tasks 1-5):

| File | Change |
|---|---|
| `crates/necro-vm/src/trace.rs` | Mega Drive lane variants; `Lane::parse(name, lanes)`; `Lane::all` removed |
| `crates/necro-vm/src/lib.rs` | `pub mod session; pub mod genesis;`, `Debuggable` trait |
| `crates/necro-vm/src/session.rs` | new: `Session<M: Debuggable>` and `Line`, from `psx/session.rs` |
| `crates/necro-vm/src/psx/session.rs` | deleted |
| `crates/necro-vm/src/psx/debuggable.rs` | new: `impl Debuggable for Psx` (memory, lanes, state) |
| `crates/necro-wasm/src/debugger.rs` | `DebugSession` trait object; `load("psx" | "genesis")`; `lanes(target)` |
| `crates/necro-vm/tests/common/snapshots.rs` | new: generic snapshot checks |
| `crates/necro-vm/tests/psx_snapshots.rs` | uses the generic checks |
| `web/debugger.js` | shared UI only; loads a view |
| `web/psx-view.js` | new: the PSX panels moved out of `debugger.js` |
| `web/pad.js` | button tables per machine |
| `web/index.html` | a panel container per view; Debug for `psx` and `genesis` |

Mega Drive (Tasks 6-27):

| File | Responsibility |
|---|---|
| `crates/necro-vm/src/genesis/mod.rs` | `Genesis`: owns `M68k` and `System`, ticks, loads the ROM, `Machine` |
| `crates/necro-vm/src/genesis/timing.rs` | every clock and timing constant |
| `crates/necro-vm/src/genesis/lanes.rs` | `lanes()`: the Mega Drive's lanes in display order |
| `crates/necro-vm/src/genesis/m68k/mod.rs` | registers, SR, prefetch, the step queue, `tick` |
| `crates/necro-vm/src/genesis/m68k/bus.rs` | `Access`, `Reply`, the `CpuBus` trait the core talks to |
| `crates/necro-vm/src/genesis/m68k/ea.rs` | effective-address decoding and its bus steps |
| `crates/necro-vm/src/genesis/m68k/exec/*.rs` | instruction families: `moves`, `arith`, `logic`, `shift`, `muldiv`, `bcd`, `flow` |
| `crates/necro-vm/src/genesis/m68k/exceptions.rs` | groups 0-2, frames, interrupts, IACK |
| `crates/necro-vm/src/genesis/m68k/disasm.rs` | the disassembler |
| `crates/necro-vm/src/genesis/bus.rs` | `System`: address map, arbitration, refresh, `CpuBus` impl |
| `crates/necro-vm/src/genesis/io.rs` | version, ports, the 3-button pad, TMSS |
| `crates/necro-vm/src/genesis/z80.rs` | stub: RAM, BUSREQ, RESET, bank |
| `crates/necro-vm/src/genesis/sound.rs` | stubs: YM2612 and PSG decoding |
| `crates/necro-vm/src/genesis/vdp/mod.rs` | `Vdp`: registers, status, HV, interrupts, `tick` |
| `crates/necro-vm/src/genesis/vdp/ports.rs` | control and data ports, the command latch |
| `crates/necro-vm/src/genesis/vdp/slots.rs` | slot tables H32/H40 |
| `crates/necro-vm/src/genesis/vdp/fifo.rs` | the FIFO and read-ahead |
| `crates/necro-vm/src/genesis/vdp/dma.rs` | 68000-to-VDP, fill, copy |
| `crates/necro-vm/src/genesis/vdp/render.rs` | the line renderer |
| `crates/necro-vm/src/genesis/breakpoint.rs` | breakpoint strings |
| `crates/necro-vm/src/genesis/state.rs` | state JSON |
| `crates/necro-vm/src/genesis/debuggable.rs` | `impl Debuggable for Genesis` |
| `crates/necro-vm/tests/m68k_vectors.rs` | SingleStepTests runner |
| `crates/necro-vm/tests/m68k_doc_timing.rs` | `68000.json` cycle counts against the core |
| `crates/necro-vm/tests/genesis_programs.rs` | `tests/vm/genesis/*.s` pass words |
| `crates/necro-vm/tests/genesis_examples.rs` | every example runs, frame hashes |
| `crates/necro-vm/tests/genesis_snapshots.rs` | seek and step-back checks |
| `tests/vm/genesis/*.s` | test programs |
| `tools/vm/fetch-68000-tests.py` | downloads the vectors |
| `tools/vm/compare.py` | `--target genesis` mode with MAME and BlastEm |
| `tools/vm/genesis_mame.lua` | MAME dump script |
| `tools/docker/Dockerfile` | BlastEm 1.0 |
| `web/md-view.js` | the Mega Drive panels and VDP view |
| `tools/web/tests/mdview.test.mjs` | md-view helpers |

---

## Phase A: the shared framework

### Task 1: Lanes per machine

**Files:**
- Modify: `crates/necro-vm/src/trace.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs` (add `pub fn lanes()`)
- Modify: `crates/necro-vm/src/psx/session.rs:121-150` (use `Lane::parse(l, &lanes())`)
- Modify: `crates/necro-wasm/src/debugger.rs` (`lanes()` uses `necro_vm::psx::lanes()`)

**Interfaces:**
- Produces: `Lane::{M68k, Wait, Exception, Vdp, Slots, Fifo, VdpDma, Line, Z80, Ym, Psg}`;
  `Lane::parse(s: &str, lanes: &[Lane]) -> Option<Lane>`; `necro_vm::psx::lanes() -> Vec<Lane>`.

- [ ] **Step 1: `git merge master`** (see "Decisions" 2). Run `cargo test -p necro-vm` to know the
  starting state; it must pass.

- [ ] **Step 2: Write the failing tests** at the bottom of `trace.rs`'s `mod tests`:

```rust
    #[test]
    fn lanes_are_parsed_within_a_machine() {
        let psx = crate::psx::lanes();
        assert_eq!(Lane::parse("GPU", &psx), Some(Lane::Gpu));
        assert_eq!(Lane::parse("VDP", &psx), None, "not a PlayStation lane");
        let md = [Lane::M68k, Lane::Bus, Lane::Vdp, Lane::VdpDma];
        assert_eq!(Lane::parse("VDP", &md), Some(Lane::Vdp));
        assert_eq!(Lane::parse("DMA", &md), Some(Lane::VdpDma));
        assert_eq!(Lane::parse("bus", &md), Some(Lane::Bus), "shared lanes keep their name");
    }

    #[test]
    fn mega_drive_lane_names() {
        let names: Vec<String> = [Lane::M68k, Lane::Wait, Lane::Exception, Lane::Vdp, Lane::Slots, Lane::Fifo,
            Lane::VdpDma, Lane::Line, Lane::Z80, Lane::Ym, Lane::Psg].iter().map(|l| l.name()).collect();
        assert_eq!(names, ["68k", "wait", "exception", "VDP", "slots", "FIFO", "DMA", "line", "Z80", "YM", "PSG"]);
    }
```

- [ ] **Step 3: Run** `cargo test -p necro-vm lanes`. Expected: compile errors (no such variants,
  `parse` takes one argument, no `psx::lanes`).

- [ ] **Step 4: Implement.** In `trace.rs` add the variants after `Bios`:

```rust
    /// Mega Drive: one run per 68000 instruction.
    M68k,
    /// Mega Drive: why the 68000 waits.
    Wait,
    Exception,
    Vdp,
    Slots,
    Fifo,
    VdpDma,
    Line,
    Z80,
    Ym,
    Psg,
```

with names `"68k" "wait" "exception" "VDP" "slots" "FIFO" "DMA" "line" "Z80" "YM" "PSG"` in
`name()`. Replace `parse` and remove `all`:

```rust
    /// The lane of `lanes` called `s`.
    pub fn parse(s: &str, lanes: &[Lane]) -> Option<Lane> {
        lanes.iter().copied().find(|l| l.name() == s)
    }
```

Move the old body of `Lane::all` into `psx/mod.rs`:

```rust
/// The PlayStation's lanes, in display order.
pub fn lanes() -> Vec<Lane> {
    let mut v = vec![Lane::If, Lane::Rd, Lane::Alu, Lane::Mem, Lane::Wb, Lane::Gte, Lane::Stall, Lane::Bus];
    v.extend((0..7).map(Lane::Dma));
    v.push(Lane::Irq);
    v.extend((0..3).map(Lane::Timer));
    v.extend([Lane::Gpu, Lane::GpuFifo, Lane::Spu, Lane::Mdec, Lane::Cd, Lane::Pad, Lane::Bios]);
    v
}
```

If master has gained a lane in `Lane::all` (the SPU branch adds `Audio`), keep it in this list.
In `psx/session.rs` `events`, use `let all = super::lanes(); ... Lane::parse(l, &all)`. In the
WASM `lanes()`, use `necro_vm::psx::lanes()`.

- [ ] **Step 5: Run** `cargo test -p necro-vm` and `cargo build -p necro-wasm --target wasm32-unknown-unknown`.
  Expected: all pass, builds.

- [ ] **Step 6: Commit**: `git commit -am "Let each machine list its own timeline lanes, and add the Mega Drive's"`

### Task 2: A session for any machine

**Files:**
- Modify: `crates/necro-vm/src/lib.rs` (the `Debuggable` trait, `pub mod session`)
- Create: `crates/necro-vm/src/session.rs` (from `psx/session.rs`, made generic)
- Create: `crates/necro-vm/src/psx/debuggable.rs`
- Delete: `crates/necro-vm/src/psx/session.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs` (`mod debuggable;`, remove `pub mod session;`)
- Modify: `crates/necro-wasm/src/debugger.rs`, `crates/necro-vm/src/bin/necro-vm.rs` and any test
  that names `psx::session` (grep for it) to use `necro_vm::session::{Session, Line}`.

**Interfaces:**
- Consumes: `Lane::parse(name, lanes)`, `psx::lanes()` (Task 1).
- Produces:

```rust
/// What a session needs from a machine, beyond running it.
pub trait Debuggable: Machine + Sized {
    /// The playground target name: "psx", "genesis".
    const TARGET: &'static str;
    /// Bytes per step when the listing's lines are spread over addresses (an instruction word).
    const CODE_STEP: u32;
    /// Cycles between snapshots.
    const SNAPSHOT_EVERY: u64 = 100_000;
    /// The widest range `events` replays.
    const EVENTS_MAX: u64 = 500_000;
    /// The largest `memory` read.
    const MEMORY_MAX: u32;
    fn lanes() -> Vec<Lane>;
    /// The address the line table is keyed by (physical on the PSX, 24-bit on the 68000).
    fn line_key(addr: u32) -> u32;
    /// The memory spaces `memory` knows, the first being the CPU's.
    fn spaces() -> &'static [&'static str];
    /// Bytes of `space` without side effects; addresses with nothing read 0.
    fn peek(&self, space: &str, addr: u32) -> u8;
    /// The machine's state as a JSON object (the session appends `frontier`).
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String;
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String>;
}
```

  and `crate::session::{Session<M>, Line, POINTS_MAX}` with the same methods as the PSX session
  had (`new(m: M, listing: &[Line])`, `line_of`, `run`, `step_cycle`, `step_instr`, `seek`,
  `set_breakpoints`, `state`, `memory`, `events`, `find`, `set_input`).

- [ ] **Step 1: Write the failing test.** Create `session.rs` holding only its test module first,
  copied from `psx/session.rs`'s tests with `Session::new(Psx::new(exe, None).unwrap(), &listing)`
  in place of `Session::new(exe, None, &listing)`, plus:

```rust
    #[test]
    fn the_memory_view_lists_the_machines_spaces() {
        assert_eq!(<Psx as Debuggable>::spaces(), ["cpu", "vram", "spu"]);
        assert_eq!(<Psx as Debuggable>::TARGET, "psx");
    }
```

- [ ] **Step 2: Run** `cargo test -p necro-vm session`. Expected: compile errors.

- [ ] **Step 3: Implement.** Move the body of `psx/session.rs` into `session.rs` as
  `impl<M: Debuggable> Session<M>`:
  - `pub t: Timeline<M>`, `lines: HashMap<u32, (String, u32)>`.
  - `new(m: M, listing: &[Line]) -> Session<M>` sets `t.every = M::SNAPSHOT_EVERY` and fills the
    line table with `M::line_key(l.address.wrapping_add(k))` for `k` in
    `(0..l.length).step_by(M::CODE_STEP as usize)`.
  - `line_of(pc)` looks up `M::line_key(pc)`.
  - `set_breakpoints` calls `self.t.m.set_breakpoints(list)`.
  - `memory(addr, len, space)` is `(0..len.min(M::MEMORY_MAX)).map(|k| self.t.m.peek(space, addr.wrapping_add(k))).collect()`;
    an unknown `space` reads as the first of `M::spaces()`.
  - `events` uses `M::EVENTS_MAX` and `let all = M::lanes();`.
  - `set_input(port, value)` calls `self.t.set_input(port, value)` (it was in the WASM layer).
  - Keep `pub const EVENTS_MAX: u64 = 500_000;` as a re-export for callers that used it
    (`pub const EVENTS_MAX: u64 = 500_000;` with a doc saying it is the default).

  Add the trait to `lib.rs` exactly as in **Interfaces**. Create `psx/debuggable.rs`:

```rust
//! The PlayStation as the debugger's session sees it.

use super::bus::physical;
use super::breakpoint::Breakpoint;
use super::Psx;
use crate::{Debuggable, Lane};

impl Debuggable for Psx {
    const TARGET: &'static str = "psx";
    const CODE_STEP: u32 = 4;
    const MEMORY_MAX: u32 = 1024 * 1024;
    fn lanes() -> Vec<Lane> {
        super::lanes()
    }
    fn line_key(addr: u32) -> u32 {
        physical(addr)
    }
    fn spaces() -> &'static [&'static str] {
        &["cpu", "vram", "spu"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        match space {
            "vram" => self.sys.gpu.vram.bytes().get(a as usize).copied().unwrap_or(0),
            "spu" => self.sys.spu.ram.bytes().get(a as usize).copied().unwrap_or(0),
            _ => match physical(a) {
                ph @ 0..=0x7F_FFFF => self.sys.ram.read8((ph & 0x1F_FFFF) as usize),
                ph @ 0x1F80_0000..=0x1F80_03FF => self.cpu.scratch.read8((ph & 0x3FF) as usize),
                ph @ 0x1FC0_0000..=0x1FC7_FFFF => self.sys.bios.get((ph & 0x7_FFFF) as usize).copied().unwrap_or(0),
                _ => 0,
            },
        }
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        Psx::state_json(self, line_of)
    }
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }
}
```

  If master's `psx/session.rs` has grown methods meanwhile (the SPU branch adds audio ones such as
  `samples`), move them into `session.rs` behind `Machine`'s default methods, so they work for
  any machine; they stay PlayStation-only in practice.

  `state_json` must start with `"machine":"psx"` from now on: in `psx/state.rs` add
  `("machine", str("psx"))` as the first field. The JS view picks its panels by it.

- [ ] **Step 4: Run** `cargo test -p necro-vm` and `cargo build -p necro-wasm --target wasm32-unknown-unknown`.
  Expected: all pass (the old session tests now run in `session.rs`).

- [ ] **Step 5: Commit**: `git commit -am "Move the debugging session out of the PlayStation code so any machine can have one"`

### Task 3: One WASM Debugger for both machines

**Files:**
- Modify: `crates/necro-wasm/src/debugger.rs`
- Modify: `tools/web/tests/debugger.test.mjs` (the "only the PlayStation" test)

**Interfaces:**
- Consumes: `Session<M>` and `Debuggable` (Task 2).
- Produces (JS): `Debugger.load(target, bytes, listing, options)` for `"psx"` (Task 3) and
  `"genesis"` (accepted from Task 24; until then it errors "not yet"), `Debugger.lanes(target)`,
  `Debugger.spaces(target)`, instance methods unchanged, plus `input(port, value)` for any machine
  (the PSX's `pad(buttons)` stays as a wrapper on port 0).

- [ ] **Step 1: Write the failing web test.** In `debugger.test.mjs` replace the test named
  "debugger: only the PlayStation, and bad breakpoints are refused" with:

```js
test("debugger: known targets only, lanes and spaces per target, bad breakpoints refused", () => {
  let err = "";
  try { necro.Debugger.load("nes", new Uint8Array(4), [], {}); } catch (e) { err = String(e); }
  assert(err.includes("nes"), "an unknown target is refused: " + err);
  assertEqual(necro.Debugger.lanes("psx")[0], "IF", "PlayStation lanes");
  assertEqual(necro.Debugger.spaces("psx").join(), "cpu,vram,spu", "PlayStation spaces");
  const { d } = session();
  let bad = "";
  try { d.set_breakpoints(["nonsense"]); } catch (e) { bad = String(e); }
  assert(bad.length > 0, "refused");
  d.free();
});
```

- [ ] **Step 2: Run** `tools/build-web.sh && node tools/web/run_tests.mjs`. Expected: that test
  fails (`lanes` takes no argument, no `spaces`).

- [ ] **Step 3: Implement.** In `debugger.rs`:

```rust
/// What the bindings need from a session, whatever the machine.
trait DebugSession {
    fn run(&mut self, max: u64) -> String;
    fn step_cycle(&mut self, n: i64) -> u64;
    fn step_instr(&mut self, n: i64) -> u64;
    fn seek(&mut self, c: u64);
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String>;
    fn state(&self) -> String;
    fn memory(&self, addr: u32, len: u32, space: &str) -> Vec<u8>;
    fn events(&mut self, from: u64, to: u64, lanes: &[String], width: u32) -> String;
    fn find(&mut self, kind: &str, query: &str, from: u64, forward: bool) -> Found;
    fn set_input(&mut self, port: u32, value: u32);
    fn cycle(&self) -> u64;
    fn frontier(&self) -> u64;
}

impl<M: Debuggable> DebugSession for Session<M> {
    fn run(&mut self, max: u64) -> String { Session::run(self, max) }
    fn step_cycle(&mut self, n: i64) -> u64 { Session::step_cycle(self, n) }
    fn step_instr(&mut self, n: i64) -> u64 { Session::step_instr(self, n) }
    fn seek(&mut self, c: u64) { Session::seek(self, c) }
    fn set_breakpoints(&mut self, l: &[String]) -> Result<(), String> { Session::set_breakpoints(self, l) }
    fn state(&self) -> String { Session::state(self) }
    fn memory(&self, a: u32, n: u32, s: &str) -> Vec<u8> { Session::memory(self, a, n, s) }
    fn events(&mut self, f: u64, t: u64, l: &[String], w: u32) -> String { Session::events(self, f, t, l, w) }
    fn find(&mut self, k: &str, q: &str, f: u64, fw: bool) -> Found { Session::find(self, k, q, f, fw) }
    fn set_input(&mut self, p: u32, v: u32) { Session::set_input(self, p, v) }
    fn cycle(&self) -> u64 { self.t.cycle() }
    fn frontier(&self) -> u64 { self.t.frontier() }
}
```

  `Debugger { s: Box<dyn DebugSession>, resume: Option<u64> }`. `load` matches the target:
  `"psx"` builds `Session::new(Psx::new(exe, bios)?, &lines)`; anything else returns
  `Err("the debugger knows psx (and genesis, soon), not '<target>'")`. Static
  `lanes(target: &str) -> Vec<String>` and `spaces(target: &str) -> Vec<String>` match the target
  the same way (`Psx::lanes()` / `<Psx as Debuggable>::spaces()`); an unknown target gives an
  empty list. Add `pub fn input(&mut self, port: u32, value: u32)` and make `pad(buttons)` call
  `self.s.set_input(0, buttons & 0xFFFF)`. Update the module doc's example to
  `Debugger.lanes("psx")`.

  In `web/debugger.js` change `Debugger.lanes()` to `Debugger.lanes(target)` where `target` is
  `"psx"` for now (Task 5 passes it in).

- [ ] **Step 4: Run** `tools/build-web.sh && node tools/web/run_tests.mjs`. Expected: all pass.

- [ ] **Step 5: Commit**: `git commit -am "Give the WASM debugger one interface for every machine"`

### Task 4: Snapshot checks for any machine

**Files:**
- Create: `crates/necro-vm/tests/common/snapshots.rs`
- Modify: `crates/necro-vm/tests/common/mod.rs` (`pub mod snapshots;`; if `common` is a single file
  `common/mod.rs`, add the module there)
- Modify: `crates/necro-vm/tests/psx_snapshots.rs`

**Interfaces:**
- Produces:

```rust
/// A cycle reached through the timeline (snapshots and replay) is the same machine as reached by
/// running from the start: same state_hash at each of `cycles`.
pub fn seeking_matches_running<M: Machine>(make: impl Fn() -> M, run_to: u64, cycles: &[u64]);
/// Stepping back one instruction at a time over `cycles` visits the same (cycle, retired) pairs as
/// stepping forwards. `every` is the snapshot interval used (small, to cross many boundaries).
pub fn stepping_back_matches_forwards<M: Machine>(make: impl Fn() -> M, cycles: u64, every: u64);
```

- [ ] **Step 1: Write it.** Move the bodies of `seeking_matches_running` and
  `stepping_back_over_a_frame_matches_forwards` from `psx_snapshots.rs` into the two generic
  functions (replace `Psx::new(&exe, None).unwrap()` by `make()`, `571_212` by `cycles`,
  `2_000` by `every`, the cycle list by `cycles`). In `psx_snapshots.rs` the two tests become:

```rust
#[test]
fn seeking_matches_running() {
    let exe = program();
    snapshots::seeking_matches_running(|| Psx::new(&exe, None).unwrap(), 1_500_000,
        &[0, 99_999, 100_000, 100_001, 777_777, 1_234_567]);
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let exe = program();
    snapshots::stepping_back_matches_forwards(|| Psx::new(&exe, None).unwrap(), 571_212, 2_000);
}
```

- [ ] **Step 2: Run** `cargo test -p necro-vm --test psx_snapshots` and
  `cargo test -p necro-vm --release --test psx_snapshots`. Expected: pass, as before.

- [ ] **Step 3: Commit**: `git commit -am "Make the snapshot checks work on any machine"`

### Task 5: The debugger page with a view per machine, and a pad per machine

**Files:**
- Create: `web/psx-view.js`
- Modify: `web/debugger.js`, `web/pad.js`, `web/index.html`
- Modify: `tools/web/tests/debugger.test.mjs` (imports), `tools/web/tests/pad.test.mjs`

**Interfaces:**
- Produces: a view module exports `mountView({ $, signal, dbg })` returning

```js
{
  target: "psx",                 // or "genesis"
  spaces: ["cpu", "vram", "spu"], // the memory view's choices; the first is the default
  breakpoints: ["unmapped", "gpufull"], // always-on breakpoint strings
  options(): object,             // extra Debugger.load options (OpenBIOS for the PSX)
  startMessage(): string,        // shown after (re)loading
  draw(s, prev, dbg),            // fills the view's panels from state s
  sourceLines(s): [[line, cls]], // editor tints: [line, "dbg-s0".."dbg-s4"], strongest last
  focusLine(s): number|undefined,// the line to keep in view
  position(s): string,           // the toolbar's "frame N · line M" part
  hereSkip: ["IF", ...],         // lanes whose runs the "at the cursor" list leaves out
}
```

  and `pad.js` exports `PADS = { psx: {...}, genesis: {...} }` and
  `padInput(kind = "psx")`, `padHtml(kind = "psx")`, `bit(name, kind = "psx")`,
  `heldNames(mask, kind = "psx")`, `gamepadButtons(gp, kind = "psx")`.

- [ ] **Step 1: Write the failing tests.** In `pad.test.mjs` add:

```js
test("pad: the Mega Drive's 3-button pad has its own buttons and keys", () => {
  assertEqual(bit("Up", "genesis"), 1, "Up is bit 0");
  assertEqual(bit("Start", "genesis"), 0x80, "Start is bit 7");
  const p = padInput("genesis");
  assertEqual(p.key("KeyZ", true), true, "Z is A");
  assertEqual(p.held(), bit("A", "genesis"), "A held");
  assertEqual((padHtml("genesis").match(/data-button=/g) || []).length, 8, "8 buttons");
  assertEqual(gamepadButtons(gp([0, 9]), "genesis"), bit("A", "genesis") | bit("Start", "genesis"), "gamepad A and Start");
});
```

  The Mega Drive's bit order is the machine's input word (Task 17 reads it): bit 0 Up, 1 Down,
  2 Left, 3 Right, 4 B, 5 C, 6 A, 7 Start. Keys: arrows; `KeyZ` A, `KeyX` B, `KeyC` C, `Enter`
  Start. Gamepad (standard mapping): 0 → A, 1 → B, 2 → C, 9 → Start, 12-15 the d-pad, the left
  stick as the d-pad.

- [ ] **Step 2: Run** `node tools/web/run_tests.mjs`. Expected: the new test fails.

- [ ] **Step 3: Implement `pad.js`.** Turn the module's constants into one table per machine:

```js
export const PADS = {
  psx: {
    buttons: ["Select", "L3", "R3", "Start", "Up", "Right", "Down", "Left",
      "L2", "R2", "L1", "R1", "Triangle", "Circle", "Cross", "Square"],
    keys: { /* the existing KEYS */ },
    gamepad: [/* the existing GAMEPAD */],
    never: ["L3", "R3"],     // a digital pad has neither
    layout: [/* the existing LAYOUT */],
  },
  genesis: {
    buttons: ["Up", "Down", "Left", "Right", "B", "C", "A", "Start"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
      KeyZ: "A", KeyX: "B", KeyC: "C", Enter: "Start" },
    gamepad: ["A", "B", "C", null, null, null, null, null, null, "Start", null, null,
      "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"],
      ["A", "A", "Z"], ["B", "B", "X"], ["C", "C", "C"], ["Start", "Start", "Enter"]],
  },
};
```

  Every exported function takes `kind = "psx"` last and reads `PADS[kind]`; the PSX's results are
  unchanged (its existing tests must keep passing untouched). The old `BUTTONS` and `KEYS` exports
  stay as `PADS.psx.buttons` / `PADS.psx.keys` aliases for existing imports.

- [ ] **Step 4: Move the PSX panels into `psx-view.js`.** Move out of `debugger.js`:
  `STAGES`, `gteLines`, `drawPipeline`, `drawRegs`, `drawSystem`, the GPU view mount
  (`mountGpuView`) and its `dbggpumode` handler, `loadBios` and the OpenBIOS checkbox logic, and
  the stage tint logic of `drawLines` (`sourceLines`/`focusLine`). `psx-view.js` exports
  `mountView` with the interface above, `STAGES` and `gteLines` (re-exported from `debugger.js` so
  `debugger.test.mjs`'s imports keep working). `openDebugger({ Debugger, $, exe, listing, target })`
  imports `./psx-view.js` or `./md-view.js` by `target` with a dynamic `import()`, calls
  `Debugger.lanes(target)`, fills `#dbgspace`'s options from `view.spaces`, builds breakpoints as
  `[...view.breakpoints, ...pcs]`, loads with `Debugger.load(target, exe, listing, view.options())`
  and calls `view.draw(s, prev, dbg)` in `refresh`. The pad uses `padInput(target)` and
  `padHtml(target)`, and sends `dbg.input(0, held)`.

  In `index.html`, wrap the PSX-only panels (pipeline, GTE, GPU, OpenBIOS checkbox) in
  `<div id="dbgpsx">` and add an empty `<div id="dbgmd" hidden>` next to it in each column;
  the view shows its own container and hides the other. The Debug button handler passes
  `target: $("target").value` to `openDebugger`; `debugReady()` enables it for `psx` (and, from
  Task 25, `genesis`).

- [ ] **Step 5: Run** `node tools/web/run_tests.mjs`. Expected: all pass. Then open the playground
  (`preview_start` on the dev server in `.claude/launch.json`, or `tools/build-web.sh` and serve
  `web/`), load `examples/psx/steer.s`, press Debug, step, run, press a pad key: it must work as
  before. Take a screenshot for the record.

- [ ] **Step 6: Commit**: `git commit -am "Split the debugger page into what every machine shares and the PlayStation's own panels"`

## Phase B: the 68000

The core is microcode-like: each instruction (and each exception) is a **program**, a list of
`Op`s that depends only on the opcode (or the exception), built once and cached. Ops are bus cycles
(4 clocks plus waits), idle clocks, and zero-time actions (`Do`, `Jump`) that compute with the
registers and a few temporaries. Counts that depend on data (MOVEM's register list, a shift count,
DIVU's time) are loops of ops over the temporaries, never baked into the list, so a snapshot only
saves the program's id, the op index, the clock within the op and the temporaries, and `restore`
rebuilds the list from the id.

### Task 6: The 68000's sequencer, bus cycles and prefetch

**Files:**
- Create: `crates/necro-vm/src/genesis/mod.rs` (for now only `pub mod m68k; pub mod timing;`)
- Create: `crates/necro-vm/src/genesis/timing.rs`
- Create: `crates/necro-vm/src/genesis/m68k/mod.rs`, `m68k/bus.rs`, `m68k/testbus.rs`
- Modify: `crates/necro-vm/src/lib.rs` (`pub mod genesis;`)

**Interfaces:**
- Produces:

```rust
// m68k/bus.rs
/// What a bus cycle does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Fetch, Read, Write, Iack }

/// One bus cycle as the 68000 drives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub kind: Kind,
    /// 24-bit address; for a byte access A0 says which half (0 = upper, D15-D8).
    pub addr: u32,
    pub byte: bool,
    /// Function code FC2-FC0: 1 user data, 2 user program, 5 supervisor data, 6 supervisor
    /// program, 7 interrupt acknowledge.
    pub fc: u8,
    /// The value written (a byte in the low 8 bits for a byte write).
    pub value: u16,
    /// The read and the write of TAS's read-modify-write cycle.
    pub rmw: bool,
}

/// The bus's answer on a clock where the 68000 samples DTACK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The cycle ends on the next clock; for a read, the value (a byte in the low 8 bits).
    Ready(u16),
    /// Not yet: one more wait clock, with its cause for the `wait` lane.
    Wait(&'static str),
}

/// What the 68000 sees of the system.
pub trait CpuBus {
    /// Asked on the third clock of a bus cycle, and on every wait clock after it.
    fn access(&mut self, a: &Access, trace: &mut Trace, cycle: u64) -> Reply;
    /// The level on IPL2-IPL0, 0 when none.
    fn ipl(&self) -> u8;
    /// Another master wants the bus (BR). The 68000 gives it up before its next bus cycle and
    /// waits until this is false again.
    fn bus_requested(&self) -> bool;
}
```

```rust
// m68k/mod.rs (public surface)
pub struct M68k {
    pub d: [u32; 8],
    /// a[7] is the active stack pointer; the inactive one is in `usp` or `ssp`.
    pub a: [u32; 8],
    pub usp: u32,
    pub ssp: u32,
    pub sr: u16,
    /// The address the next prefetch reads (two words past the start of IRD's instruction).
    pub pc: u32,
    pub ird: u16,
    pub irc: u16,
    /// The address of the instruction in IRD (for the trace, the panels and `retired`).
    pub ird_pc: u32,
    /// What finished on the last tick: an instruction's address.
    pub retired: Option<u32>,
    /// The bus cycle in progress, for the panels: (access, clocks into it).
    pub current: Option<(Access, u8)>,
    /// The last wait's cause, while waiting.
    pub waiting: Option<&'static str>,
    pub halted: Option<String>,
    pub t: Temps,
    /* private: program, op index, clock in op, ready flag */
}
impl M68k {
    pub fn new() -> M68k;
    /// Starts the reset program: SSP from $000000, PC from $000004, then two prefetches.
    pub fn reset(&mut self);
    /// For the vector tests: start executing `ird` with `irc` queued; `pc` is the address IRD's
    /// instruction starts at.
    pub fn begin_at(&mut self, pc: u32, ird: u16, irc: u16);
    /// One clock.
    pub fn tick(&mut self, bus: &mut impl CpuBus, trace: &mut Trace, cycle: u64);
    pub fn supervisor(&self) -> bool;
    /// Writes SR, swapping A7 with USP/SSP when S changes.
    pub fn set_sr(&mut self, v: u16);
}
impl Component for M68k { /* save, restore */ }
```

- [ ] **Step 1: `timing.rs`.**

```rust
//! The Mega Drive's clocks (NTSC). One timeline cycle is one 68000 clock: 7 master clocks.

/// Master clocks a second.
pub const MASTER_HZ: u64 = 53_693_175;
/// Master clocks per 68000 clock.
pub const MCLK_PER_CPU: u32 = 7;
/// Master clocks per line.
pub const MCLK_PER_LINE: u32 = 3420;
/// Lines per frame (NTSC).
pub const LINES: u32 = 262;
/// Clocks of a bus cycle with no wait.
pub const BUS_CYCLE: u8 = 4;
/// The clock of a bus cycle on which DTACK is sampled (0-based).
pub const DTACK_CLOCK: u8 = 2;
/// Idle clocks before reset reads its vectors. ESTIMATE: settled against BlastEm in Task 26.
pub const RESET_IDLE: u8 = 0;
```

- [ ] **Step 2: The test bus** `m68k/testbus.rs` (`#[cfg(test)] pub mod testbus;` in `m68k/mod.rs`),
  reused by every 68000 task:

```rust
//! A bus for the 68000's tests: 16 MB of zeroes (sparse), optional wait clocks per access, and
//! a log of every bus cycle.
use super::bus::{Access, CpuBus, Kind, Reply};
use crate::Trace;
use std::collections::HashMap;

#[derive(Default)]
pub struct TestBus {
    pub mem: HashMap<u32, u8>,
    /// Wait clocks to add to every access.
    pub waits: u8,
    waited: u8,
    pub ipl: u8,
    pub br: bool,
    pub rmw_seen: bool,
    /// (kind, addr, byte, fc, value) per bus cycle, in order.
    pub log: Vec<(Kind, u32, bool, u8, u16)>,
}

impl TestBus {
    pub fn word(&self, a: u32) -> u16 {
        let b = |a: u32| *self.mem.get(&(a & 0xFF_FFFF)).unwrap_or(&0) as u16;
        b(a) << 8 | b(a + 1)
    }
    pub fn set_word(&mut self, a: u32, v: u16) {
        self.mem.insert(a & 0xFF_FFFF, (v >> 8) as u8);
        self.mem.insert((a + 1) & 0xFF_FFFF, v as u8);
    }
    pub fn set_long(&mut self, a: u32, v: u32) {
        self.set_word(a, (v >> 16) as u16);
        self.set_word(a + 2, v as u16);
    }
}

impl CpuBus for TestBus {
    fn access(&mut self, a: &Access, _t: &mut Trace, _c: u64) -> Reply {
        if self.waited < self.waits {
            self.waited += 1;
            return Reply::Wait("test");
        }
        self.waited = 0;
        self.rmw_seen |= a.rmw;
        let addr = a.addr & 0xFF_FFFF;
        let v = match (a.kind, a.byte) {
            (Kind::Write, true) => {
                self.mem.insert(addr, a.value as u8);
                a.value & 0xFF
            }
            (Kind::Write, false) => {
                self.set_word(addr, a.value);
                a.value
            }
            (Kind::Iack, _) => 0xFFFF,
            (_, true) => *self.mem.get(&addr).unwrap_or(&0) as u16,
            (_, false) => self.word(addr),
        };
        self.log.push((a.kind, addr, a.byte, a.fc, v));
        Reply::Ready(v)
    }
    fn ipl(&self) -> u8 {
        self.ipl
    }
    fn bus_requested(&self) -> bool {
        self.br
    }
}
```

- [ ] **Step 3: Write the failing tests** in `m68k/mod.rs`'s `mod tests`:

```rust
    use super::testbus::TestBus;
    use super::*;

    pub fn run(cpu: &mut M68k, bus: &mut TestBus, clocks: u64) {
        let mut t = Trace::default();
        for c in 0..clocks {
            cpu.tick(bus, &mut t, c);
        }
    }

    /// The clocks until the next instruction retires.
    pub fn clocks_to_retire(cpu: &mut M68k, bus: &mut TestBus) -> u64 {
        let mut t = Trace::default();
        for c in 1..10_000 {
            cpu.tick(bus, &mut t, c);
            if cpu.retired.is_some() {
                return c;
            }
        }
        panic!("never retired");
    }

    #[test]
    fn reset_loads_the_stack_pointer_and_pc_then_fills_the_prefetch_queue() {
        let mut bus = TestBus::default();
        bus.set_long(0, 0x00FF_FE00);
        bus.set_long(4, 0x0000_0200);
        bus.set_word(0x200, 0x4E71); // nop
        bus.set_word(0x202, 0x4E71);
        let mut cpu = M68k::new();
        cpu.reset();
        run(&mut cpu, &mut bus, 200);
        assert_eq!(cpu.a[7], 0x00FF_FE00);
        assert!(cpu.supervisor());
        assert_eq!(cpu.sr & 0x0700, 0x0700, "interrupts masked");
        let reads: Vec<u32> = bus.log.iter().take(6).map(|l| l.1).collect();
        assert_eq!(reads, [0, 2, 4, 6, 0x200, 0x202], "vectors, then the two prefetches");
    }

    #[test]
    fn a_nop_takes_four_clocks_and_one_prefetch() {
        let mut bus = TestBus::default();
        bus.set_word(0x1004, 0x4E71);
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 4);
        assert_eq!(cpu.retired, Some(0x1000));
        assert_eq!(bus.log, [(Kind::Fetch, 0x1004, false, 6, 0x4E71)]);
        assert_eq!((cpu.ird, cpu.ird_pc, cpu.pc), (0x4E71, 0x1002, 0x1006));
    }

    #[test]
    fn a_wait_stretches_the_bus_cycle() {
        let mut bus = TestBus { waits: 3, ..Default::default() };
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 7);
    }

    #[test]
    fn a_bus_request_holds_the_next_bus_cycle() {
        let mut bus = TestBus { br: true, ..Default::default() };
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        run(&mut cpu, &mut bus, 50);
        assert!(bus.log.is_empty(), "no bus cycle while the bus is granted away");
        assert_eq!(cpu.waiting, Some("bus granted to DMA"));
        bus.br = false;
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 4);
    }

    #[test]
    fn save_and_restore_mid_instruction() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        run(&mut cpu, &mut bus, 2);
        let mut w = Writer::new();
        cpu.save(&mut w);
        let mut copy = M68k::new();
        copy.restore(&mut Reader::new(&w.buf));
        let mut bus2 = TestBus::default();
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), clocks_to_retire(&mut copy, &mut bus2));
        assert_eq!(bus.log, bus2.log);
    }
```

  (The NOP's log assumes `pc` = 1004h at the start because IRD and IRC came from 1000h and 1002h.
  Task 7 checks this convention against the vectors and adjusts `begin_at` if they differ.)

- [ ] **Step 4: Run** `cargo test -p necro-vm m68k`. Expected: compile errors.

- [ ] **Step 5: Implement the sequencer** in `m68k/mod.rs`:

```rust
/// The size of one bus cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sz { Byte, Word }

/// Where a bus op's address comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// The temporary address `t.ea` plus a byte offset (2 for a long's low word).
    Ea(u8),
    /// `t.vec` plus a byte offset: an exception's vector (Task 14) or reset's.
    Vector(u8),
}

/// A step of a program. Bus ops take BUS_CYCLE clocks plus waits; Idle takes its clocks;
/// Do and Jump take none (the sequencer runs them at once and goes on to the next op).
#[derive(Clone, Copy)]
pub enum Op {
    /// The prefetch: IRC <- word at PC, PC += 2.
    Np,
    /// IRD <- IRC and `ird_pc = pc - 2`: the next instruction's opcode is latched. Every
    /// instruction program has exactly one, right before its last Np (a branch: after the Np that
    /// fetched the target's first word).
    Ir,
    /// A read into `t.data`'s low word (or byte), or with `hi` its high word.
    Read { at: At, sz: Sz, hi: bool },
    /// A write of `t.data`'s low word (or byte), or with `hi` its high word.
    Write { at: At, sz: Sz, hi: bool },
    /// The read and the write of TAS's read-modify-write cycle (Task 10).
    RmwRead { at: At },
    RmwWrite { at: At },
    /// Interrupt acknowledge: reads the vector number into `t.data` (Task 14).
    Iack,
    Idle(u8),
    /// A computation with the registers and temporaries.
    Do(fn(&mut M68k)),
    /// Goes to op `to` when the condition holds.
    Jump(fn(&M68k) -> bool, u8),
}

/// What a program is, so its ops can be rebuilt after a restore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Reset,
    Instr(u16),
    /// An exception's processing, by vector number (Task 14).
    Exception(u8),
}

/// The temporaries a program works with.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Temps {
    pub ea: u32,
    pub data: u32,
    pub src: u32,
    pub count: u32,
    pub vec: u32,
}
```

  `tick` does:
  1. While the current op is `Do` or `Jump`, execute it and advance (`Jump` sets the index).
  2. `Idle(n)`: count a clock; after `n` clocks advance.
  3. A bus op: on its clock 0, if `bus.bus_requested()`, set `waiting = Some("bus granted to DMA")`,
     trace a `wait` span (`Lane::Wait`, kind "wait") and stay on clock 0. Otherwise build the
     `Access` (fc 6 or 2 for `Np` in supervisor or user mode, 5 or 1 for data, 7 for `Iack`) and
     set `current`. On clock `DTACK_CLOCK`, and on every clock after it until the answer is
     Ready, call `bus.access`: `Wait(cause)` sets `waiting` and traces a `wait` span; `Ready(v)`
     delivers the value and the op ends on the next clock, so a cycle without wait is 4 clocks.
     Every bus cycle is a span on `Lane::Bus` (kind "fetch", "read", "write", "iack"; text like
     `"read.w FF0010 = 1234"`).
  4. `Ir` remembers the finishing instruction's address, then latches IRD and `ird_pc`. When the
     last op of a program ends: for an instruction, `retired = Some(<the address remembered>)`;
     the next program is `Program::Instr(ird)` (Task 14 adds the check for trace, pending
     interrupts and STOP here). Each instruction is one span on `Lane::M68k`
     from its first clock to its last, kind "instr", text `format!("{:04X}", ird)` until Task 15
     gives it the disassembly.

  `retired` is cleared at the start of every tick. Programs come from
  `fn program(p: Program) -> &'static [Op]`: instruction programs are cached in a
  `OnceLock<Vec<OnceLock<Box<[Op]>>>>` of 65536 entries filled on first use; `Reset` and the
  exceptions in their own `OnceLock`s. For this task `exec::decode(op: u16) -> Vec<Op>` knows only
  NOP (`4E71`: `[Ir, Np]`); anything else is
  `[Do(|c| c.halted = Some(format!("{:04X} at {:06X} is not emulated yet", c.ird, c.ird_pc)))]`.
  Reset's program is `[Idle(RESET_IDLE), Do(supervisor, I=7, T=0, t.vec = 0), Read{Vector(0), hi},
  Read{Vector(2)}, Do(a[7] = t.data), Read{Vector(4), hi}, Read{Vector(6)}, Do(pc = t.data), Np,
  Ir, Np]` (drop the `Idle` when `RESET_IDLE` is 0).
  `begin_at(pc, ird, irc)` sets `ird`, `irc`, `ird_pc = pc`, `self.pc = pc + 4` and starts
  `Program::Instr(ird)`.

  `save` writes every public field, the program (a tag byte and its u16 or u8), the op index, the
  clock in the op, the ready flag, `t`, `waiting` as an index into a `const CAUSES: &[&str]` table
  (every cause string the core or the bus uses; `restore` maps back), and `current`. `restore`
  reads them in the same order.

- [ ] **Step 6: Run** `cargo test -p necro-vm m68k`. Expected: all pass.

- [ ] **Step 7: Commit**: `git commit -m "Start the Mega Drive's 68000: a sequencer of bus cycles with prefetch, waits and bus requests"`

### Task 7: The SingleStepTests runner

**Files:**
- Create: `tools/vm/fetch-68000-tests.py`
- Create: `crates/necro-vm/tests/m68k_vectors.rs`
- Modify: `README.md` (one sentence where the test commands are listed: how to fetch and run the
  vectors)

**Interfaces:**
- Consumes: `M68k::begin_at`, the `CpuBus` trait. Integration tests can't see `#[cfg(test)]`
  modules, so the runner has its own copy of `TestBus` that also records idle clocks.
- Produces: `MUST_PASS: &[&str]` (files that must pass with no failure), `NEEDS_EXCEPTIONS`
  (tests skipped until Task 14) and `PLANNED` (every file mapped to its task), which Tasks 8-14
  edit.

- [ ] **Step 1: The fetch script** `tools/vm/fetch-68000-tests.py`:

```python
#!/usr/bin/env python3
"""Downloads SingleStepTests' 68000 vectors (https://github.com/SingleStepTests/680x0) at a pinned
commit into target/68000-tests/, as one plain-text file per instruction for
crates/necro-vm/tests/m68k_vectors.rs. The vectors have no licence: they are never committed.

    python3 tools/vm/fetch-68000-tests.py [--only ADD.w,NOP]

The text format, one test after another:
    T <name>
    I d0 .. d7 a0 .. a6 usp ssp sr pc p0 p1     (hex)
    F <the same, final>
    RI <addr> <byte> <addr> <byte> ...          (initial RAM, hex)
    RF <addr> <byte> ...                         (final RAM)
    X n <clocks>                                 (idle clocks)
    X <r|w|t> <clocks> <fc> <addr> <b|w> <value> (a bus cycle)
    L <length>
"""
import argparse
import gzip
import json
import os
import sys
import urllib.request

COMMIT = "e0d5ece9670205cc84a0101081837deb446f86a3"
API = f"https://api.github.com/repos/SingleStepTests/680x0/contents/68000/v1?ref={COMMIT}"
RAW = f"https://raw.githubusercontent.com/SingleStepTests/680x0/{COMMIT}/68000/v1/"
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "target", "68000-tests")
REGS = ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "a0", "a1", "a2", "a3", "a4", "a5", "a6",
        "usp", "ssp", "sr", "pc"]


def state(s):
    return " ".join(f"{s[r]:X}" for r in REGS) + " " + " ".join(f"{w:X}" for w in s["prefetch"])


def convert(tests):
    out = []
    for t in tests:
        out.append("T " + t["name"])
        out.append("I " + state(t["initial"]))
        out.append("F " + state(t["final"]))
        out.append("RI " + " ".join(f"{a:X} {b:X}" for a, b in t["initial"]["ram"]))
        out.append("RF " + " ".join(f"{a:X} {b:X}" for a, b in t["final"]["ram"]))
        for x in t["transactions"]:
            if x[0] == "n":
                out.append(f"X n {x[1]}")
            else:
                out.append(f"X {x[0]} {x[1]} {x[2]} {x[3]:X} {x[4][1]} {x[5]:X}")
        out.append(f"L {t['length']}")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="", help="comma-separated file names without .json.gz")
    args = ap.parse_args()
    only = set(filter(None, args.only.split(",")))
    os.makedirs(OUT, exist_ok=True)
    listing = json.load(urllib.request.urlopen(API))
    files = [e["name"] for e in listing if e["name"].endswith(".json.gz")]
    for name in sorted(files):
        op = name[: -len(".json.gz")]
        if only and op not in only:
            continue
        dest = os.path.join(OUT, op + ".txt")
        if os.path.exists(dest):
            continue
        print("fetching", name, file=sys.stderr)
        data = gzip.decompress(urllib.request.urlopen(RAW + name).read())
        with open(dest + ".tmp", "w") as f:
            f.write(convert(json.loads(data)))
        os.replace(dest + ".tmp", dest)
    with open(os.path.join(OUT, "COMMIT"), "w") as f:
        f.write(COMMIT + "\n")


if __name__ == "__main__":
    main()
```

  Run it once: `python3 tools/vm/fetch-68000-tests.py` (about 200 MB to download). Check that
  `target/68000-tests` has 124 `.txt` files and `COMMIT`.

- [ ] **Step 2: Check the conventions against the data.** Read the first test of
  `target/68000-tests/NOP.txt`. Confirm that the `I` line's `pc` is the address of the opcode in
  `p0` (IRD), `p1` is IRC, and the single `X r 4 6 <addr> w ...` reads `pc + 4`. If the data says
  otherwise (for example `pc` already past IRC), change `begin_at` and the NOP test of Task 6 to
  match, and write the convention in `begin_at`'s doc. Check the final state the same way: the `F`
  line's `pc` and prefetch must be `cpu.ird_pc` and `(cpu.ird, cpu.irc)` once the instruction has
  retired.

- [ ] **Step 3: Write the runner** `crates/necro-vm/tests/m68k_vectors.rs`:

```rust
//! SingleStepTests' 68000 vectors (fetched into target/68000-tests by
//! tools/vm/fetch-68000-tests.py; never committed): every instruction's registers, RAM, bus
//! cycles and length. Files in MUST_PASS must pass completely; the others are reported.

use necro_vm::genesis::m68k::bus::{Access, CpuBus, Kind, Reply};
use necro_vm::genesis::m68k::M68k;
use necro_vm::Trace;
use std::collections::HashMap;
use std::path::PathBuf;

/// Files that must pass with no failure. Each 68000 task adds its own.
const MUST_PASS: &[&str] = &["NOP"];

/// Tests skipped because they need exceptions (Task 14 empties this): (file, test name).
const NEEDS_EXCEPTIONS: &[(&str, &str)] = &[];

/// Tests whose data is wrong (github.com/SingleStepTests/680x0/issues/4): (file, test name).
/// Fill in the two ASL.b tests (numbers 1583 and 1761 of the file) with their names.
const BAD_DATA: &[(&str, &str)] = &[];

/// Every file, with the task of the plan that makes it pass.
const PLANNED: &[(&str, u8)] = &[("NOP", 6)];

#[derive(Debug, PartialEq, Clone)]
enum Tx {
    Idle(u32),
    /// (r/w/t, clocks, fc, addr, byte, value)
    Bus(char, u32, u8, u32, bool, u16),
}

#[derive(Default)]
struct Test {
    name: String,
    init: Vec<u32>,
    fin: Vec<u32>,
    ram_i: Vec<(u32, u8)>,
    ram_f: Vec<(u32, u8)>,
    tx: Vec<Tx>,
    length: u32,
}

fn hexes(s: &str) -> Vec<u32> {
    s.split_whitespace().map(|w| u32::from_str_radix(w, 16).unwrap()).collect()
}

fn pairs(s: &str) -> Vec<(u32, u8)> {
    hexes(s).chunks(2).map(|p| (p[0], p[1] as u8)).collect()
}

fn parse(text: &str) -> Vec<Test> {
    let mut v: Vec<Test> = vec![];
    for line in text.lines() {
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        match tag {
            "T" => v.push(Test { name: rest.to_string(), ..Default::default() }),
            "I" => v.last_mut().unwrap().init = hexes(rest),
            "F" => v.last_mut().unwrap().fin = hexes(rest),
            "RI" => v.last_mut().unwrap().ram_i = pairs(rest),
            "RF" => v.last_mut().unwrap().ram_f = pairs(rest),
            "L" => v.last_mut().unwrap().length = rest.parse().unwrap(),
            "X" => {
                let f: Vec<&str> = rest.split_whitespace().collect();
                let tx = if f[0] == "n" {
                    Tx::Idle(f[1].parse().unwrap())
                } else {
                    Tx::Bus(f[0].chars().next().unwrap(), f[1].parse().unwrap(), f[2].parse().unwrap(),
                        u32::from_str_radix(f[3], 16).unwrap(), f[4] == "b", u16::from_str_radix(f[5], 16).unwrap())
                };
                v.last_mut().unwrap().tx.push(tx);
            }
            _ => panic!("unknown line {line}"),
        }
    }
    v
}

/// The test bus: memory, and the transactions in SingleStepTests' form (idle clocks between bus
/// cycles merged into one Idle, a bus cycle's clocks counted from its first clock to its last).
#[derive(Default)]
struct Bus {
    mem: HashMap<u32, u8>,
    tx: Vec<Tx>,
    /// The cycle the previous bus cycle ended on.
    last_end: u64,
}

impl Bus {
    fn byte(&self, a: u32) -> u8 {
        *self.mem.get(&(a & 0xFF_FFFF)).unwrap_or(&0)
    }
}

impl CpuBus for Bus {
    fn access(&mut self, a: &Access, _t: &mut Trace, cycle: u64) -> Reply {
        // the access is answered on the cycle's third clock: it started 2 clocks before
        let start = cycle - 2;
        if start > self.last_end {
            self.tx.push(Tx::Idle((start - self.last_end) as u32));
        }
        self.last_end = start + 4;
        let addr = a.addr & 0xFF_FFFF;
        let v = match (a.kind, a.byte) {
            (Kind::Write, true) => {
                self.mem.insert(addr, a.value as u8);
                a.value & 0xFF
            }
            (Kind::Write, false) => {
                self.mem.insert(addr, (a.value >> 8) as u8);
                self.mem.insert((addr + 1) & 0xFF_FFFF, a.value as u8);
                a.value
            }
            (_, true) => self.byte(addr) as u16,
            (_, false) => (self.byte(addr) as u16) << 8 | self.byte(addr + 1) as u16,
        };
        let kind = if a.rmw { 't' } else if a.kind == Kind::Write { 'w' } else { 'r' };
        // TAS's cycle is one 't' entry with the value written: the runner merges the pair below
        self.tx.push(Tx::Bus(kind, 4, a.fc, addr, a.byte, v));
        Reply::Ready(v)
    }
    fn ipl(&self) -> u8 {
        0
    }
    fn bus_requested(&self) -> bool {
        false
    }
}

/// Runs one test; `Err` names the first difference.
fn run(t: &Test) -> Result<(), String> {
    let mut bus = Bus::default();
    for &(a, b) in &t.ram_i {
        bus.mem.insert(a, b);
    }
    let r = &t.init;
    let mut cpu = M68k::new();
    cpu.d.copy_from_slice(&r[0..8]);
    cpu.a[..7].copy_from_slice(&r[8..15]);
    cpu.usp = r[15];
    cpu.ssp = r[16];
    cpu.sr = r[17] as u16;
    cpu.a[7] = if cpu.sr & 0x2000 != 0 { cpu.ssp } else { cpu.usp };
    cpu.begin_at(r[18], r[19] as u16, r[20] as u16);
    let mut trace = Trace::default();
    let mut clocks = 0u64;
    loop {
        cpu.tick(&mut bus, &mut trace, clocks);
        clocks += 1;
        if cpu.retired.is_some() || cpu.halted.is_some() {
            break;
        }
        if clocks > 200_000 {
            return Err("never finished".into());
        }
    }
    if let Some(h) = &cpu.halted {
        return Err(format!("halted: {h}"));
    }
    if (clocks as u32) > bus.last_end as u32 {
        bus.tx.push(Tx::Idle(clocks as u32 - bus.last_end as u32));
    }
    // TAS: a 't' read followed by a 't' write is one transaction with the written value
    let mut tx: Vec<Tx> = vec![];
    for x in bus.tx {
        match (&x, tx.last_mut()) {
            (Tx::Bus('t', _, _, a, b, v), Some(Tx::Bus('t', c, _, a2, _, v2))) if a == a2 && *c == 4 => {
                *c = 8;
                *v2 = *v;
                let _ = b;
            }
            _ => tx.push(x),
        }
    }
    let f = &t.fin;
    let (usp, ssp) = if cpu.sr & 0x2000 != 0 { (cpu.usp, cpu.a[7]) } else { (cpu.a[7], cpu.ssp) };
    let got: Vec<u32> = cpu.d.iter().chain(cpu.a[..7].iter()).copied()
        .chain([usp, ssp, cpu.sr as u32, cpu.ird_pc, cpu.ird as u32, cpu.irc as u32]).collect();
    const NAMES: [&str; 21] = ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "a0", "a1", "a2", "a3", "a4", "a5",
        "a6", "usp", "ssp", "sr", "pc", "ird", "irc"];
    for k in 0..21 {
        if got[k] != f[k] {
            return Err(format!("{} is {:X}, expected {:X}", NAMES[k], got[k], f[k]));
        }
    }
    for &(a, b) in &t.ram_f {
        if bus.byte(a) != b {
            return Err(format!("RAM {a:06X} is {:02X}, expected {b:02X}", bus.byte(a)));
        }
    }
    if tx != t.tx {
        return Err(format!("bus: {tx:?}\nexpected {:?}", t.tx));
    }
    if clocks as u32 != t.length {
        return Err(format!("{clocks} clocks, expected {}", t.length));
    }
    Ok(())
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/68000-tests")
}

fn files() -> Option<Vec<PathBuf>> {
    let d = dir();
    if !d.join("COMMIT").exists() {
        eprintln!("skipped: no vectors in {} (run tools/vm/fetch-68000-tests.py)", d.display());
        return None;
    }
    let mut v: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
    v.sort();
    Some(v)
}

fn stem(p: &std::path::Path) -> String {
    p.file_stem().unwrap().to_string_lossy().to_string()
}

#[test]
fn every_file_is_planned() {
    let Some(files) = files() else { return };
    let missing: Vec<String> = files.iter().map(|f| stem(f)).filter(|n| !PLANNED.iter().any(|p| p.0 == n)).collect();
    assert!(missing.is_empty(), "files no task covers: {missing:?}");
}

#[test]
fn vectors() {
    let Some(files) = files() else { return };
    let mut failed = vec![];
    for f in files {
        let name = stem(&f);
        let tests = parse(&std::fs::read_to_string(&f).unwrap());
        let (mut fails, mut first) = (0, None);
        for t in &tests {
            let key = (name.as_str(), t.name.as_str());
            if BAD_DATA.contains(&key) || NEEDS_EXCEPTIONS.contains(&key) {
                continue;
            }
            if let Err(e) = run(t) {
                fails += 1;
                first.get_or_insert(format!("{}: {e}", t.name));
            }
        }
        eprintln!("{name}: {}/{} pass{}", tests.len() - fails, tests.len(),
            first.as_ref().map(|f| format!(" (first failure {f})")).unwrap_or_default());
        if fails > 0 && MUST_PASS.contains(&name.as_str()) {
            failed.push(format!("{name}: {}", first.unwrap()));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
```

  The transaction accounting must match the vectors' rules: check against the first tests of
  `NOP.txt` and, once Task 8 is in, `MOVE.w.txt`, and correct `Bus::access`'s idle and clock
  bookkeeping if the vectors count differently (for example if a wait-free bus cycle is listed
  with 4 clocks and idle clocks before it, as assumed here). Fill `PLANNED` now from
  `ls target/68000-tests`, mapping each file to the task below that implements it (8 moves, 9
  arithmetic, 10 logic/bits/Scc/TAS, 11 shifts, 12 multiply/divide/BCD, 13 flow, 14
  exception-only ones such as TRAP and TRAPV if the directory names them).

  Debug builds are slow on a million tests: run the vectors in release.

- [ ] **Step 4: Run** `cargo test -p necro-vm --release --test m68k_vectors -- --nocapture`.
  Expected: `every_file_is_planned` passes; NOP passes completely; other files are reported as
  failing (not emulated yet); `vectors` passes. With no files: both tests print "skipped".

- [ ] **Step 5: Commit**: `git commit -m "Check the 68000 against SingleStepTests' vectors, fetched rather than committed"`

### Task 8: Effective addresses and the moves

**Files:**
- Create: `crates/necro-vm/src/genesis/m68k/ea.rs`
- Create: `crates/necro-vm/src/genesis/m68k/exec/mod.rs` (`decode`), `exec/moves.rs`
- Modify: `crates/necro-vm/src/genesis/m68k/mod.rs`, `crates/necro-vm/tests/m68k_vectors.rs`

**Interfaces:**
- Produces, in `ea.rs`:

```rust
/// The 12 addressing modes, decoded from an instruction's mode and register fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode { D(u8), A(u8), Ind(u8), PostInc(u8), PreDec(u8), Disp(u8), Index(u8), AbsW, AbsL, PcDisp, PcIndex, Imm }
impl Mode {
    pub fn decode(mode: u16, reg: u16) -> Option<Mode>;
    pub fn is_memory(self) -> bool;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size { B, W, L }
/// Pushes the ops that compute `mode`'s address into `t.ea`: extension words through Np, the
/// idle clocks of -(An) and the indexed modes, An's update for (An)+ and -(An) (by 2 for a byte
/// on A7).
pub fn address(ops: &mut Vec<Op>, mode: Mode, size: Size);
/// Pushes the ops that read the operand into `t.data` (or `t.src` with `into_src`): nothing for a
/// register, Np for an immediate (two for a long), Read (high word then low word for a long) for
/// memory.
pub fn read(ops: &mut Vec<Op>, mode: Mode, size: Size, into_src: bool);
/// Pushes the ops that write `t.data` to `mode`: Write ops, or a Do for a register.
pub fn write(ops: &mut Vec<Op>, mode: Mode, size: Size);
```

  `Do` takes a plain `fn`, which can't capture the register number or the size. Generate one
  function per register and size from a macro and pick from tables:
  `const LOAD_D: [[fn(&mut M68k); 3]; 8]`, `const STORE_D: [[fn(&mut M68k); 3]; 8]`, the same for
  A, with `fn load_d<const N: usize, const S: u8>(c: &mut M68k)`.

- [ ] **Step 1: Write the failing unit tests** in `ea.rs` from the known bus sequences (word size):

```rust
    use super::super::testbus::TestBus;
    use super::super::tests::clocks_to_retire;
    use super::super::{bus::Kind, M68k};

    /// The bus log (kind, address) and clocks of MOVE.W <src>,D0.
    fn move_w_to_d0(src: u16, irc: u16, setup: impl Fn(&mut M68k, &mut TestBus)) -> (Vec<(Kind, u32)>, u64) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        setup(&mut cpu, &mut bus);
        cpu.begin_at(0x1000, 0x3000 | src, irc);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        (bus.log.iter().map(|l| (l.0, l.1)).collect(), n)
    }

    #[test]
    fn source_modes_read_in_order() {
        // (An): the operand, then the closing prefetch: 8 clocks
        let (log, n) = move_w_to_d0(0o20, 0x4E71, |c, _| c.a[0] = 0x2000);
        assert_eq!((log, n), (vec![(Kind::Read, 0x2000), (Kind::Fetch, 0x1004)], 8));
        // -(An): two idle clocks first: 10 clocks
        let (log, n) = move_w_to_d0(0o40, 0x4E71, |c, _| c.a[0] = 0x2002);
        assert_eq!((log, n), (vec![(Kind::Read, 0x2000), (Kind::Fetch, 0x1004)], 10));
        // d16(An): the displacement is in IRC, refilled before the read: 12 clocks
        let (log, n) = move_w_to_d0(0o50, 0x0010, |c, _| c.a[0] = 0x2000);
        assert_eq!((log, n), (vec![(Kind::Fetch, 0x1004), (Kind::Read, 0x2010), (Kind::Fetch, 0x1006)], 12));
        // abs.L: two fetches, the read, the prefetch: 16 clocks
        assert_eq!(move_w_to_d0(0o71, 0x0000, |_, b| b.set_word(0x1004, 0x2000)).1, 16);
        // #imm: one fetch, then the prefetch: 8 clocks
        assert_eq!(move_w_to_d0(0o74, 0x1234, |_, _| {}).1, 8);
    }
```

  (`tests::clocks_to_retire` is `pub` in Task 6's test module; make the module `pub(crate)`.)

- [ ] **Step 2: Run** `cargo test -p necro-vm ea`: they fail (only NOP decodes).

- [ ] **Step 3: Implement `ea.rs` and `exec/moves.rs`.** The family, with every size and mode the
  68000 allows:

| Instruction | Encoding | Notes |
|---|---|---|
| MOVE.B/W/L | `00ss DDD ddd sss SSS` (ss: 01 B, 11 W, 10 L) | source, then destination; N Z, V C cleared |
| MOVEA.W/L | MOVE with destination mode 001 | a word is sign-extended; no flags |
| MOVEQ | `0111 rrr0 dddddddd` | |
| LEA | `0100 rrr1 11 ea` | control modes |
| PEA | `0100 1000 01 ea` | |
| CLR | `0100 0010 ss ea` | reads the destination before writing (the reference docs say so) |
| TST | `0100 1010 ss ea` | |
| EXT.W/L, SWAP | `0100 1000 1s 000 rrr`, `0100 1000 0100 0rrr` | |
| EXG | `1100 xxx1 mmmmm yyy` | |
| MOVE to and from SR, to CCR, USP | | privileged ones raise vector 8 in Task 14; until then they `halt` |
| MOVEM | `0100 1d00 1s ea`, mask in IRC | a loop over the mask in `t.count`; memory-to-register reads one extra word |
| MOVEP | `0000 rrr1 1s 001 aaa` | byte cycles at d16(An), +2, ... |
| LINK, UNLK | `0100 1110 0101 0rrr`, `0100 1110 0101 1rrr` | |

  The MOVE program, which every other program follows in style:

```rust
/// MOVE.<size> <src>,<dst>: the source operand, then the destination's address and the write,
/// then the closing prefetch. With a register destination the prefetch comes before the register
/// is written.
pub fn move_(ops: &mut Vec<Op>, size: Size, src: Mode, dst: Mode) {
    ea::address(ops, src, size);
    ea::read(ops, src, size, false);
    ops.push(Op::Do(FLAGS_LOGIC[size as usize]));
    match dst {
        Mode::D(n) => {
            ops.push(Op::Ir);
            ops.push(Op::Np);
            ops.push(Op::Do(STORE_D[n as usize][size as usize]));
        }
        Mode::A(n) => {
            ops.push(Op::Ir);
            ops.push(Op::Np);
            ops.push(Op::Do(STORE_A[n as usize][size as usize])); // MOVEA: sign-extends a word
        }
        _ => {
            ea::address(ops, dst, size);
            ea::write(ops, dst, size);
            ops.push(Op::Ir);
            ops.push(Op::Np);
        }
    }
}
```

  (MOVEA sets no flags: its decode skips the `FLAGS_LOGIC` op.) The 68000 departs from this simple
  order in places: MOVE.L to `-(An)` writes the low word first; MOVE to `abs.L` fetches the second
  address word after the write's first half in some cases; a write to `-(An)` takes no idle clocks
  where a read from it does. The vectors decide every such case: match them, with a one-line
  comment at each.

  Add every file of the family to `MUST_PASS` (MOVE, MOVEA, MOVE.q, LEA, PEA, CLR, TST, EXT, SWAP,
  EXG, the MOVE to and from SR, CCR and USP files, MOVEM, MOVEP, LINK, UNLINK — with the names and
  size suffixes the directory uses). Tests that raise an exception (privilege violation, address
  error) go into `NEEDS_EXCEPTIONS`; list them by running the vectors and collecting the failing
  test names whose failure is an exception's.

- [ ] **Step 4: Run** `cargo test -p necro-vm m68k` and
  `cargo test -p necro-vm --release --test m68k_vectors -- --nocapture`. Expected: unit tests pass;
  every MUST_PASS file passes.

- [ ] **Step 5: Commit**: `git commit -m "Add the 68000's addressing modes and its move instructions, bus cycle by bus cycle"`

### Task 9: Arithmetic

**Files:** Create `crates/necro-vm/src/genesis/m68k/exec/arith.rs`; modify `exec/mod.rs`,
`crates/necro-vm/tests/m68k_vectors.rs`.

**Interfaces:** Consumes `ea::{address, read, write, Mode, Size}`, `Op`, the register tables
(Task 8). Produces, used by `bcd.rs` (Task 12):

```rust
pub const X: u16 = 0x10; pub const N: u16 = 0x08; pub const Z: u16 = 0x04; pub const V: u16 = 0x02; pub const C: u16 = 0x01;
/// a + b (+ x): the result masked to `size` and the flags X N Z V C.
pub fn add_flags(size: Size, a: u32, b: u32, x: bool) -> (u32, u16);
/// a - b (- x).
pub fn sub_flags(size: Size, a: u32, b: u32, x: bool) -> (u32, u16);
```

- [ ] **Step 1: Unit tests for the flags:**

```rust
    #[test]
    fn add_and_sub_flags() {
        assert_eq!(add_flags(Size::W, 0x7FFF, 1, false), (0x8000, N | V), "signed overflow");
        assert_eq!(add_flags(Size::W, 0xFFFF, 1, false), (0, Z | C | X), "carry out");
        assert_eq!(add_flags(Size::B, 0x0F, 0xF0, true), (0, Z | C | X), "with X in");
        assert_eq!(sub_flags(Size::B, 0, 1, false), (0xFF, N | C | X), "borrow");
        assert_eq!(sub_flags(Size::L, 0x8000_0000, 1, false), (0x7FFF_FFFF, V), "signed overflow");
    }
```

- [ ] **Step 2: Run, fail. Step 3: Implement** `add_flags`, `sub_flags` (X = C), then the family:
  ADD, ADDA, ADDI, ADDQ, ADDX, SUB, SUBA, SUBI, SUBQ, SUBX, CMP, CMPA, CMPI, CMPM, NEG, NEGX. CMP
  leaves X alone; ADDX, SUBX and NEGX clear Z only when the result isn't 0; ADDA, SUBA, CMPA and
  ADDQ/SUBQ to An set no flags and work on 32 bits. Extra idle clocks (register-destination `.L`
  forms, ADDA.W) follow the vectors. Add the family's files to `MUST_PASS`.

- [ ] **Step 4: Run** the unit tests and the vectors in release: every MUST_PASS file passes.

- [ ] **Step 5: Commit**: `git commit -m "Add the 68000's arithmetic instructions"`

### Task 10: Logic, bits, Scc and TAS

**Files:** Create `exec/logic.rs`; modify `exec/mod.rs`, `m68k_vectors.rs`.

- [ ] **Step 1: Unit test for TAS's cycle**, which the system must see as one cycle:

```rust
    #[test]
    fn tas_is_one_read_modify_write_cycle() {
        let mut bus = TestBus::default();
        bus.mem.insert(0x2000, 0x01);
        let mut cpu = M68k::new();
        cpu.a[0] = 0x2000;
        cpu.begin_at(0x1000, 0x4AD0, 0x4E71); // tas (a0)
        let n = clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!(bus.mem[&0x2000], 0x81);
        let kinds: Vec<_> = bus.log.iter().map(|l| (l.0, l.1)).collect();
        assert_eq!(kinds, [(Kind::Read, 0x2000), (Kind::Write, 0x2000), (Kind::Fetch, 0x1004)]);
        assert!(bus.rmw_seen, "the read and the write are flagged rmw");
        assert_eq!(n, 14);
    }
```

  Check `14` against the `TAS` vectors before relying on it. `RmwRead`/`RmwWrite` build accesses
  with `rmw: true`; the `bus` lane shows them as one span ("tas FF0000").

- [ ] **Step 2: Run, fail. Step 3: Implement** AND, ANDI, OR, ORI, EOR, EORI, NOT, ANDI/ORI/EORI to
  CCR and to SR (privileged), BTST, BCHG, BCLR, BSET (bit number from a register mod 32 for Dn, mod
  8 for memory; or immediate), Scc, TAS. Add the files to `MUST_PASS`.

- [ ] **Step 4: Run** the unit tests and the vectors. **Step 5: Commit**:
  `git commit -m "Add the 68000's logic and bit instructions, Scc and TAS's read-modify-write cycle"`

### Task 11: Shifts and rotates

**Files:** Create `exec/shift.rs`; modify `exec/mod.rs`, `m68k_vectors.rs`.

- [ ] **Step 1: Unit test for the count loop**: the time depends on the count, so it is a loop over
  `t.count`, never unrolled.

```rust
    #[test]
    fn a_register_shift_takes_two_clocks_per_bit() {
        for (count, clocks) in [(0u32, 8u64), (1, 10), (8, 24), (63, 134)] {
            let mut bus = TestBus::default();
            let mut cpu = M68k::new();
            cpu.d[1] = count;
            cpu.d[0] = 0x1234_5678;
            cpu.begin_at(0x1000, 0xE3A8, 0x4E71); // lsl.l d1,d0
            assert_eq!(clocks_to_retire(&mut cpu, &mut bus), clocks, "count {count}");
        }
    }
```

  (8 + 2n for `.L`, 6 + 2n for `.B/.W`, n = the count mod 64.) Confirm these four numbers against
  `LSL.l`'s vectors before implementing; if they differ, fix the test, not the vectors.

- [ ] **Step 2: Run, fail. Step 3: Implement** ASL, ASR, LSL, LSR, ROL, ROR, ROXL, ROXR, each with an
  immediate count, a register count, and on memory by one. ASL sets V when the sign changes at any
  step; a count of 0 clears C (except ROXL/ROXR, where C = X). Add the files to `MUST_PASS`.

- [ ] **Step 4: Run. Step 5: Commit**: `git commit -m "Add the 68000's shifts and rotates, with their timing per bit"`

### Task 12: Multiply, divide and BCD

**Files:** Create `exec/muldiv.rs`, `exec/bcd.rs`; modify `exec/mod.rs`, `m68k_vectors.rs`.

- [ ] **Step 1: Unit tests for the data-dependent times**, from the 68000 user's manual:

```rust
    #[test]
    fn mulu_time_counts_the_ones_and_muls_the_transitions() {
        // MULU <ea>,Dn: 38 + 2 per 1 in the source; MULS: 38 + 2 per 01 or 10 pair in the source
        // with a 0 appended below it.
        assert_eq!(mulu_clocks(0x0000), 38);
        assert_eq!(mulu_clocks(0xFFFF), 70);
        assert_eq!(muls_clocks(0x0000), 38);
        assert_eq!(muls_clocks(0x5555), 70);
    }
```

  DIVU's and DIVS's times depend on every quotient bit. Implement them as the chip's documented
  bit-by-bit algorithm, adding each step's clocks into `t.count`, then `Idle` that many (as a
  loop op). DIVU and DIVS must pass their vectors completely, including overflow (N and V set, the
  destination unchanged) and divide by zero (vector 5, Task 14; `NEEDS_EXCEPTIONS` until then).

- [ ] **Step 2: Run, fail. Step 3: Implement** MULU, MULS, DIVU, DIVS, ABCD, SBCD, NBCD (N and V
  for invalid BCD inputs as the vectors show). Add the files to `MUST_PASS`.

- [ ] **Step 4: Run. Step 5: Commit**: `git commit -m "Add the 68000's multiply, divide and BCD instructions, with data-dependent timing"`

### Task 13: Program flow

**Files:** Create `exec/flow.rs`; modify `exec/mod.rs`, `m68k_vectors.rs`.

- [ ] **Step 1: Unit test for a taken and a not-taken branch:**

```rust
    #[test]
    fn branches_refill_the_prefetch_queue_from_the_target() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x6004, 0x4E71); // bra.s to 1006h
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 10);
        let fetches: Vec<u32> = bus.log.iter().map(|l| l.1).collect();
        assert_eq!(fetches, [0x1006, 0x1008]);
        assert_eq!(cpu.ird_pc, 0x1006);

        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.sr = 0x2704; // Z set
        cpu.begin_at(0x1000, 0x6604, 0x4E71); // bne.s, not taken
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 8);
    }
```

- [ ] **Step 2: Run, fail. Step 3: Implement** Bcc, BRA, BSR (8- and 16-bit displacements), DBcc,
  JMP, JSR, RTS, RTR, RTE (privileged), TRAP, TRAPV, CHK (their exceptions in Task 14), STOP
  (privileged: loads SR, then waits for an interrupt above the new mask; the wait is Task 14's),
  RESET (privileged: 124 idle clocks; the Mega Drive ignores the RESET line). Add the files to
  `MUST_PASS`.

- [ ] **Step 4: Run. Step 5: Commit**: `git commit -m "Add the 68000's branches, jumps, returns and the rest of its control flow"`

### Task 14: Exceptions and interrupts

**Files:** Create `crates/necro-vm/src/genesis/m68k/exceptions.rs`; modify `m68k/mod.rs`, `exec/*`
(raise instead of halting), `timing.rs`, `m68k_vectors.rs` (empty `NEEDS_EXCEPTIONS`).

**Interfaces:**
- Produces: `M68k::raise(&mut self, vector: u8)` (from a `Do` op: the rest of the program is
  dropped and `Program::Exception(vector)` starts), `M68k::last_exception: Option<(u8, u32)>`
  (vector, the address it was taken at; cleared every tick) for breakpoints, points on
  `Lane::Exception`. When an instruction ends, `tick` checks in this order: trace (T was set when
  the instruction began), then an interrupt (`bus.ipl() > mask`, or level 7 on its rising edge),
  then STOP's wait.

- [ ] **Step 1: Unit tests** for what the vectors don't cover:

```rust
    #[test]
    fn an_interrupt_acknowledges_takes_the_autovector_and_masks() {
        let mut bus = TestBus { ipl: 6, ..Default::default() };
        bus.set_long(0x78, 0x0000_3000); // level 6 autovector
        bus.set_word(0x3000, 0x4E71);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x00FF_FE00;
        cpu.sr = 0x2300;
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        clocks_to_retire(&mut cpu, &mut bus); // the nop
        let mut t = Trace::on();
        let mut c = 100;
        while cpu.ird_pc != 0x3000 {
            cpu.tick(&mut bus, &mut t, c);
            c += 1;
            assert!(c < 300, "never reached the handler");
        }
        assert_eq!(cpu.sr & 0x0700, 0x0600, "mask raised to the level");
        assert_eq!(cpu.a[7], 0x00FF_FDFA, "SR and PC pushed");
        assert!(bus.log.iter().any(|l| l.0 == Kind::Iack && l.3 == 7), "an IACK cycle with FC 7");
        assert_eq!(c - 100, INTERRUPT_CLOCKS as u64);
    }

    #[test]
    fn an_odd_word_access_is_an_address_error_with_its_long_frame() {
        let mut bus = TestBus::default();
        bus.set_long(0x0C, 0x0000_4000);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x00FF_FE00;
        cpu.a[0] = 0x2001;
        cpu.sr = 0x2700;
        cpu.begin_at(0x1000, 0x3010, 0x4E71); // move.w (a0),d0
        super::tests::run(&mut cpu, &mut bus, 200);
        assert_eq!(cpu.ird_pc, 0x4000);
        assert_eq!(cpu.a[7], 0x00FF_FE00 - 14);
        let frame = 0x00FF_FE00 - 14;
        assert_eq!((bus.word(frame + 2) as u32) << 16 | bus.word(frame + 4) as u32, 0x2001, "the access address");
        assert_eq!(bus.word(frame + 6), 0x3010, "the instruction register");
    }

    #[test]
    fn stop_waits_for_an_interrupt_above_the_mask() {
        let mut bus = TestBus::default();
        bus.set_long(0x70, 0x0000_3000); // level 4
        let mut cpu = M68k::new();
        cpu.a[7] = 0x00FF_FE00;
        cpu.sr = 0x2700;
        cpu.begin_at(0x1000, 0x4E72, 0x2300); // stop #$2300
        super::tests::run(&mut cpu, &mut bus, 1000);
        assert_eq!(cpu.waiting, Some("stopped"));
        bus.ipl = 4;
        super::tests::run(&mut cpu, &mut bus, 200);
        assert_eq!(cpu.ird_pc, 0x3000);
    }
```

  `INTERRUPT_CLOCKS` goes in `timing.rs`: 44, the autovectored interrupt's time in the 68000
  user's manual. On the Mega Drive the VDP answers IACK with VPA, a synchronous 6800-style cycle
  whose length depends on the E clock's phase: mark the IACK cycle's extra clocks `ESTIMATE` until
  Task 26 measures them against BlastEm.

- [ ] **Step 2: Run, fail. Step 3: Implement** the exception programs:
  - group 0, address error: a 14-byte frame (a status word with R/W, I/N and FC; the access
    address; IR; SR; PC), as the vectors show it;
  - groups 1 and 2: a 6-byte frame, SR then PC. PC is the next instruction for TRAP, TRAPV, CHK and
    divide by zero, and the faulting instruction for illegal, line A, line F and privilege
    violation;
  - trace after an instruction that began with T set;
  - interrupts: an `Iack` op; the `CpuBus` answering `Ready(0xFFFF)` means "autovector", vector
    24 + level; the mask is raised to the level;
  - STOP's wait (`waiting = Some("stopped")`, a `wait` span) until an interrupt or trace;
  - a fault while building a group 0 frame halts: `halted = Some("double bus fault ...")`.

  Every exception is a point on `Lane::Exception`: "level 6 interrupt → 000200", "address error
  reading 002001", "TRAP #0 → 000400".

- [ ] **Step 4: Run** the unit tests and **all** vectors in release: every file passes, the
  `BAD_DATA` tests excepted. Replace `MUST_PASS` by a check that every file in `PLANNED` passes.

- [ ] **Step 5: Commit**: `git commit -m "Add the 68000's exceptions and interrupts: every SingleStepTests vector passes"`

### Task 15: Disassembly, and the documented timing

**Files:**
- Create: `crates/necro-vm/src/genesis/m68k/disasm.rs`
- Create: `crates/necro-vm/tests/m68k_doc_timing.rs`
- Modify: `crates/necro-vm/src/genesis/m68k/mod.rs` (the `68k` lane's text)

**Interfaces:**
- Produces: `pub fn disasm(pc: u32, word: &dyn Fn(u32) -> u16) -> (String, u32)`: the instruction
  at `pc` in necroassembler's syntax, and its length in bytes.

- [ ] **Step 1: Write the failing round-trip test** in `m68k_doc_timing.rs`:

```rust
//! The 68000's disassembler against the assembler, and its timing against the reference docs
//! (tools/docs/data/cpu/68000.json).

use necro_vm::genesis::m68k::disasm::disasm;
use necroassembler::assembler_for;
use necroassembler::source::StdFs;

fn doc() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/docs/data/cpu/68000.json")).unwrap()
}

/// Every `"example": "..."` of the doc, with its placeholders made concrete.
fn examples(doc: &str) -> Vec<String> {
    doc.split("\"example\": \"").skip(1).map(|s| s.split('"').next().unwrap().to_string())
        .map(|e| e.replace("abs.W", "$1234").replace("abs.L", "$123456").replace("label", "*+8")
            .replace("#imm", "#3").replace("#disp", "#-8").replace("d16", "16").replace("d8", "8"))
        .collect()
}

/// The bytes of one instruction, or None if the assembler refuses it.
fn assemble(line: &str) -> Option<Vec<u8>> {
    let fs = StdFs { include_paths: vec![] };
    let asm = assembler_for("genesis", &fs).ok()?;
    asm.assemble_source("t.s", &format!("\t{line}\n")).ok().map(|o| o.bytes)
}

#[test]
fn disassembly_assembles_back_to_the_same_bytes() {
    let mut refused = vec![];
    for ex in examples(&doc()) {
        let Some(bytes) = assemble(&ex) else { refused.push(ex); continue };
        let word = |a: u32| u16::from_be_bytes([bytes[a as usize], bytes[a as usize + 1]]);
        let (text, len) = disasm(0, &word);
        assert_eq!(len as usize, bytes.len(), "{ex} -> {text}");
        assert_eq!(assemble(&text), Some(bytes), "{ex} -> {text}");
    }
    assert!(refused.len() < 5, "examples the assembler refuses after substitution: {refused:?}");
}
```

  If the `genesis` target's output is a whole ROM rather than the bare bytes (it fills the header
  when `.cartridge` is used; check `crates/necroassembler/src/platform/genesis.rs`), assemble for
  the plain `68000` CPU target instead (`assembler_for` with the name `necro --list-targets`
  prints for it) so the output is just the instruction.

- [ ] **Step 2: Write the failing timing test** in the same file:

```rust
/// The cycle counts of `68000.json`'s forms that have a plain figure ("4", or "8 / 12" = byte and
/// word / long) against the machine, run with no wait. Forms with "+ea", "n", "+p" or a range are
/// skipped. Every difference is listed, then the test fails if there was one.
#[test]
fn documented_cycle_counts_match_the_machine() {
    // 1. split the doc into forms: each { "syntax", "example", "cycles" } triple, in order
    // 2. keep cycles matching ^\d+( / \d+)?$; pick the second figure when the example is .l
    // 3. assemble the example; begin_at(0x1000, word0, word1) on a bus holding the bytes at 1000h
    //    and zeroes elsewhere (registers zero, A7 = FF0000h, SR = 2700h)
    // 4. count clocks to retire; collect "example: doc N, machine M" when they differ
}
```

  Write the body in full (the steps in the comment are the whole algorithm; parse the JSON with
  string searches as `examples` does, since `necro-vm` has no JSON parser). Branch examples that
  depend on flags (`Bcc`, `DBcc`, `Scc`) use the doc's "taken / not taken" figures: set SR so the
  condition is the one the figure names, or skip them and print them.

- [ ] **Step 3: Run both**: they fail (no `disasm`).

- [ ] **Step 4: Implement `disasm`** for every instruction of Tasks 8-14: lower-case mnemonics and
  registers, `$` hex, `8(a0,d1.w)`, register lists `d0-d3/a0`, branch targets as absolute `$`
  addresses. Use it as the `68k` lane's text (reading the words through the bus without side
  effects — `Genesis` provides that in Task 16; until then the lane keeps the opcode).

- [ ] **Step 5: Run** `cargo test -p necro-vm --test m68k_doc_timing`. Where a documented figure
  differs from the machine and the vectors agree with the machine, the doc is wrong: fix
  `tools/docs/data/cpu/68000.json`, run `node tools/docs/build.mjs`, and say so in the commit
  message. Expected at the end: both tests pass.

- [ ] **Step 6: Commit**: `git commit -m "Disassemble the 68000 in necroassembler's syntax, and check the documented cycle counts against the machine"`

## Phase C: the machine around the 68000

### Task 16: The Genesis machine, its bus and its memory map

**Files:**
- Modify: `crates/necro-vm/src/genesis/mod.rs` (`Genesis`, `Machine`)
- Create: `crates/necro-vm/src/genesis/bus.rs` (`System`, `impl CpuBus for System`)
- Create: `crates/necro-vm/src/genesis/lanes.rs`, `crates/necro-vm/src/genesis/breakpoint.rs`
- Create: `crates/necro-vm/src/genesis/io.rs` (only the version register and TMSS for now)
- Modify: `crates/necro-vm/tests/common/mod.rs` (`assemble_for(target, path)`)
- Create: `crates/necro-vm/tests/genesis_programs.rs`, `tests/vm/genesis/cpu.s`

**Interfaces:**
- Consumes: `M68k`, `CpuBus`, `Access`, `Reply`, `disasm` (Tasks 6-15).
- Produces:

```rust
// genesis/mod.rs
/// Big-endian word access to a memory kept in address order.
pub fn be16(m: &PagedMem, a: usize) -> u16;
pub fn set_be16(m: &mut PagedMem, a: usize, v: u16);

pub struct Genesis {
    pub cpu: M68k,
    pub sys: System,
    pub breakpoints: Vec<Breakpoint>,
    /* cycle, stop, halted */
}
impl Genesis {
    /// A machine with `rom` in the cartridge slot, reset.
    pub fn new(rom: &[u8]) -> Result<Genesis, String>;
    /// The 68000's view of memory without side effects (VDP ports and I/O read as 0).
    pub fn peek(&self, addr: u32) -> u8;
}
impl Machine for Genesis { /* cycle, tick, retired, take_stop, halted, save, restore, memories, input */ }

// genesis/bus.rs
pub struct System {
    pub rom: Vec<u8>,
    /// 64 KB work RAM, at $FF0000 and mirrored from $E00000.
    pub ram: PagedMem,
    pub io: Io,
    pub z80: Z80,        // Task 17; a placeholder struct with `ram: PagedMem` (8 KB) until then
    pub vdp: Vdp,        // Task 18; a placeholder until then
    pub sound: Sound,    // Task 17
    /// What the last cycle did that breakpoints look at.
    pub happened: Happened,
}
#[derive(Default, Clone)]
pub struct Happened {
    pub read: Option<(u32, u32)>,   // first and last byte address
    pub write: Option<(u32, u32)>,
    pub unmapped: Option<String>,
    pub tmss: Option<String>,
    pub vdp_reg: Option<u8>,
    pub dma: bool,
}

// genesis/breakpoint.rs
pub enum Breakpoint { Pc(u32), Read(u32, u32), Write(u32, u32), Irq(u8), VdpReg(u8), Dma, Unmapped, Tmss }
impl Breakpoint { pub fn parse(s: &str) -> Result<Breakpoint, String>; }

// genesis/lanes.rs
pub fn lanes() -> Vec<Lane>; // M68k, Bus, Wait, Exception, Irq, Vdp, Slots, Fifo, VdpDma, Line, Z80, Ym, Psg, Pad
```

- [ ] **Step 1: Generalise the test helper.** In `tests/common/mod.rs` add
  `pub fn assemble_for(target: &str, path: &str) -> Vec<u8>` (the body of `assemble` with the
  target as a parameter) and make `assemble(path)` call `assemble_for("psx", path)`.

- [ ] **Step 2: Write the failing tests.** In `bus.rs`:

```rust
    use super::*;
    use crate::genesis::m68k::bus::{Access, Kind};

    fn read(sys: &mut System, addr: u32, byte: bool) -> u16 {
        let a = Access { kind: Kind::Read, addr, byte, fc: 5, value: 0, rmw: false };
        loop {
            if let Reply::Ready(v) = sys.access(&a, &mut Trace::default(), 0) {
                return v;
            }
        }
    }

    #[test]
    fn the_memory_map() {
        let mut rom = vec![0u8; 0x400];
        rom[0x100] = 0x12;
        rom[0x101] = 0x34;
        let mut sys = System::new(&rom);
        assert_eq!(read(&mut sys, 0x100, false), 0x1234, "ROM, big-endian");
        assert_eq!(read(&mut sys, 0x101, true), 0x34, "a byte at an odd address is the low half");
        sys.ram.write8(0x10, 0xAB);
        assert_eq!(read(&mut sys, 0xFF_0010, true), 0xAB, "work RAM");
        assert_eq!(read(&mut sys, 0xE0_0010, true), 0xAB, "mirrored from E00000h");
        assert_eq!(read(&mut sys, 0xA1_0001, true), 0xA1, "version: overseas NTSC, no expansion, TMSS");
        read(&mut sys, 0x50_0000, false);
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("500000"), "nothing answers there");
    }

    #[test]
    fn the_vdp_is_locked_until_sega_is_written_to_tmss() {
        let mut sys = System::new(&[0; 0x200]);
        read(&mut sys, 0xC0_0004, false);
        assert!(sys.happened.tmss.is_some(), "the VDP before the unlock");
        let w = |sys: &mut System, addr: u32, value: u16| {
            let a = Access { kind: Kind::Write, addr, byte: false, fc: 5, value, rmw: false };
            while sys.access(&a, &mut Trace::default(), 0) != Reply::Ready(value) {}
        };
        w(&mut sys, 0xA1_4000, 0x5345); // 'SE'
        w(&mut sys, 0xA1_4002, 0x4741); // 'GA'
        sys.happened = Happened::default();
        read(&mut sys, 0xC0_0004, false);
        assert!(sys.happened.tmss.is_none(), "unlocked");
    }
```

  In `mod.rs`:

```rust
    #[test]
    fn a_rom_boots_from_its_vectors() {
        // vectors: SSP FFFE00h, PC 200h; at 200h: moveq #5,d0; bra.s *
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        rom[0x200..0x204].copy_from_slice(&[0x70, 0x05, 0x60, 0xFE]);
        let mut g = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..200 {
            g.tick(&mut t);
        }
        assert_eq!(g.cpu.d[0], 5);
        assert_eq!(g.cpu.a[7], 0x00FF_FE00);
    }

    #[test]
    fn a_rom_too_small_for_its_vectors_is_refused() {
        assert!(Genesis::new(&[0; 4]).is_err());
    }
```

- [ ] **Step 3: Run** `cargo test -p necro-vm genesis`: compile errors.

- [ ] **Step 4: Implement.**
  - `System::new(rom)` copies the ROM (no mapper: addresses past its end read as open bus, which
    is the last word the bus carried — keep it in `System::open_bus: u16`, updated on every read),
    makes RAM a 64 KB `PagedMem`, the Z80's RAM 8 KB.
  - `impl CpuBus for System`: decode the 24-bit address:
    - `000000-3FFFFF`: ROM.
    - `A00000-A0FFFF`: the Z80's space; Task 17 fills it. Until then: `unmapped` "Z80 space".
    - `A10000-A1001F`: I/O (`Io::read`/`Io::write`): `A10001` version (returns `0xA1`), the rest
      in Task 17.
    - `A11100`, `A11200`: Task 17.
    - `A14000-A14003`: TMSS: a long write of `'SEGA'` (two word writes, or four byte writes)
      unlocks; `Io::tmss_unlocked`.
    - `C00000-C0001F`: the VDP (Task 18); before the unlock, `happened.tmss =
      Some("VDP accessed before 'SEGA' was written to A14000h (TMSS)")`.
    - `E00000-FFFFFF`: RAM, `addr & 0xFFFF`.
    - anything else: `happened.unmapped = Some(format!("{kind} at {addr:06X}: nothing answers there (a real console hangs)"))`
      and `Ready(open_bus)`.
  - Every access sets `happened.read` or `happened.write` with its byte range, for breakpoints.
  - ROM and RAM answer `Ready` at once; DRAM refresh (`REFRESH_EVERY`, `REFRESH_CLOCKS` in
    `timing.rs`, both `ESTIMATE` and both 0 for now, which means no refresh) is applied here in
    Task 26 once it is measured.
  - `Genesis::new` checks `rom.len() >= 8`, builds `System`, calls `cpu.reset()`.
  - `Machine for Genesis`: `tick` clears `happened`, ticks the VDP (Task 18) then the 68000,
    increments the cycle, then checks breakpoints into `stop`: `Pc` when `cpu.retired` equals it;
    `Read`/`Write` overlapping `happened`; `Unmapped` and `Tmss` when set (both always in the
    list the session gets; see Task 24); `Irq(level)` when `cpu.last_exception` is an interrupt of
    that level; `VdpReg`, `Dma` from `happened`. A `cpu.halted` becomes `halted()`. `memories()`
    returns RAM, VRAM, CRAM, VSRAM, the Z80's RAM and the frame buffer, in that order (the ones
    that don't exist yet are added by their tasks, always at the end of the list, so earlier
    snapshots stay valid within a session).
  - `peek(addr)` reads ROM, RAM and the Z80's RAM without side effects; anything else reads 0.
  - `lanes()` returns the 14 lanes in the order of the **Interfaces** block.
  - `Breakpoint::parse`: `pc:XXXXXX`, `read:A-B`, `write:A-B`, `irq:N`, `vdpreg:NN`, `dma`,
    `unmapped`, `tmss`; other strings are an error naming them. Addresses are masked to 24 bits.

- [ ] **Step 5: The first test program.** `tests/vm/genesis/cpu.s`, written for this project in
  necroassembler's syntax, does what `tests/emulator/genesis/cpu_test.s` does (CRC-16, MULU, DIVU,
  MOVEM through the stack, ...) and then stores `$600D` at `$FF0000` when every check passed, or
  the number of the first check that failed:

```
; 68000 checks for the debugger's machine (crates/necro-vm/tests/genesis_programs.rs): each check
; compares a result with its expected value; at the end $FF0000 holds $600D, or the number of the
; first check that failed.

RESULT          equ     $FF0000

                dc.l    $00FFFE00, start
                dcb.l   62, fault
                .cartridge
                .cartridge_title "NECRO VM CPU CHECKS"

start:          move.w  #$2700,sr
                moveq   #1,d7                   ; check 1: CRC-16/CCITT of "123456789"
                lea     text(pc),a0
                moveq   #9-1,d6
                move.w  #$FFFF,d0
.byte:          move.b  (a0)+,d1
                lsl.w   #8,d1
                eor.w   d1,d0
                moveq   #7,d2
.bit:           add.w   d0,d0
                bcc.s   .nox
                eor.w   #$1021,d0
.nox:           dbra    d2,.bit
                dbra    d6,.byte
                cmp.w   #$29B1,d0
                bne.s   fail
                ; ... checks 2-12 in the same style: mulu/divu (1234*56, /100), muls/divs with
                ; negatives, movem.l d0-d7/a0-a6 round trip through -(sp)/(sp)+, abcd/sbcd,
                ; asl/lsr/rol/roxr with flags, bset/bclr/btst on memory, scc, link/unlk, a
                ; jsr/rts and a jmp table, addx/subx over 64 bits, tas on RAM
                move.w  #$600D,RESULT
.done:          bra.s   .done
fail:           move.w  d7,RESULT
.done:          bra.s   .done
fault:          move.w  #$FA17,RESULT
.done:          bra.s   .done
text:           dc.b    "123456789"
```

  Write checks 2-12 out fully (each loads `d7` with its number first); the comment lists what
  each covers. Expected values come from running the same code in MAME (Task 26 does it again
  automatically).

  `crates/necro-vm/tests/genesis_programs.rs`:

```rust
//! The Mega Drive test programs in tests/vm/genesis: each ends with $600D at $FF0000.

mod common;

use common::{assemble_for, PASS};
use necro_vm::genesis::{be16, Genesis};
use necro_vm::{Machine, Trace};

/// Runs `path` for `frames` frames (or until a stop) and returns the result word.
fn result_of(path: &str, frames: u64) -> u16 {
    let mut g = Genesis::new(&assemble_for("genesis", path)).unwrap();
    let mut t = Trace::default();
    let cycles = frames * necro_vm::genesis::timing::CPU_PER_FRAME;
    while g.cycle() < cycles && g.halted().is_none() {
        g.tick(&mut t);
        if let Some(s) = g.take_stop() {
            panic!("{path} stopped: {s:?}");
        }
    }
    be16(&g.sys.ram, 0)
}

#[test]
fn cpu() {
    assert_eq!(result_of("tests/vm/genesis/cpu.s", 2) as u32, PASS);
}
```

  (Add to `timing.rs`: `/// 68000 clocks in a frame, rounded down (262 × 3420 / 7 = 128,005.7);
  only for sizing test runs: the VDP counts the real frames. pub const CPU_PER_FRAME: u64 = 128_005;`)

- [ ] **Step 6: Run** `cargo test -p necro-vm genesis` and
  `cargo test -p necro-vm --test genesis_programs`. Expected: pass. (The program doesn't touch the
  VDP, so the placeholder is enough.)

- [ ] **Step 7: Commit**: `git commit -m "Put the 68000 in a Mega Drive: ROM, work RAM, the memory map, TMSS and breakpoints"`

### Task 17: The pad, the Z80's bus and the sound chips' registers

**Files:**
- Modify: `crates/necro-vm/src/genesis/io.rs`, `crates/necro-vm/src/genesis/bus.rs`
- Create: `crates/necro-vm/src/genesis/z80.rs`, `crates/necro-vm/src/genesis/sound.rs`
- Create: `tests/vm/genesis/pad.s`, `tests/vm/genesis/z80_bus.s`; add both to
  `genesis_programs.rs`

**Interfaces:**
- Produces:

```rust
// io.rs
pub struct Io {
    pub tmss_unlocked: bool,
    /// Port 1's buttons, 1 = pressed: bit 0 Up, 1 Down, 2 Left, 3 Right, 4 B, 5 C, 6 A, 7 Start.
    pub pad: u8,
    /// Data and control registers of ports 1-3.
    pub data: [u8; 3],
    pub ctrl: [u8; 3],
}
impl Io {
    pub fn read(&mut self, addr: u32, trace: &mut Trace, cycle: u64) -> u8;
    pub fn write(&mut self, addr: u32, v: u8, trace: &mut Trace, cycle: u64);
}

// z80.rs
pub struct Z80 {
    pub ram: PagedMem,      // 8 KB
    /// The 68000 asked for the Z80's bus ($A11100 bit 8 written 1).
    pub busreq: bool,
    /// The Z80 is held in reset ($A11200 bit 8 written 0). True at power on.
    pub reset: bool,
    /// The 9-bit bank register ($A06000), shifted in one bit per write.
    pub bank: u16,
}
impl Z80 {
    /// The 68000 may use the Z80's space: it holds the bus (or the Z80 is in reset).
    pub fn bus_held_by_68k(&self) -> bool;
}

// sound.rs
pub struct Sound { pub ym_addr: [u8; 2], pub ym: [[u8; 256]; 2], pub psg_latch: u8, pub psg: [u16; 8] }
impl Sound {
    pub fn ym_write(&mut self, port: u8, v: u8, trace: &mut Trace, cycle: u64);
    pub fn ym_status(&self) -> u8; // always 0: not busy, timers stopped
    pub fn psg_write(&mut self, v: u8, trace: &mut Trace, cycle: u64);
}
```

  `Genesis::input(port, value)`: port 0 sets `io.pad = value as u8` (Task 5's bit order).

- [ ] **Step 1: Write the failing unit tests**:

```rust
    // io.rs
    #[test]
    fn the_three_button_pad_answers_through_th() {
        let mut io = Io::default();
        let mut t = Trace::default();
        io.pad = 0b1001_0001; // Start, B, Up
        io.write(0xA1_0009, 0x40, &mut t, 0); // port 1: TH is an output
        io.write(0xA1_0003, 0x40, &mut t, 0); // TH high
        assert_eq!(io.read(0xA1_0003, &mut t, 0) & 0x3F, 0b10_1110, "C B Right Left Down Up, active low");
        io.write(0xA1_0003, 0x00, &mut t, 0); // TH low
        assert_eq!(io.read(0xA1_0003, &mut t, 0) & 0x3F, 0b01_0010, "Start A, 0 0, Down Up");
        assert_eq!(io.read(0xA1_0005, &mut t, 0) & 0x7F, 0x7F, "nothing in port 2");
    }

    // z80.rs
    #[test]
    fn the_68000_gets_the_z80s_bus_when_it_asks() {
        let mut z = Z80::default();
        assert!(z.reset && !z.busreq);
        z.write_busreq(0x0100);
        assert_eq!(z.read_busreq() & 0x0100, 0, "granted: bit 8 reads 0");
        z.write_busreq(0x0000);
        assert_eq!(z.read_busreq() & 0x0100, 0x0100, "released");
    }

    // sound.rs
    #[test]
    fn ym_and_psg_writes_are_decoded() {
        let mut s = Sound::default();
        let mut t = Trace::on();
        s.ym_write(0, 0x28, &mut t, 0);
        s.ym_write(1, 0xF2, &mut t, 1); // key on ch3, operators 1234
        s.ym_write(0, 0x44, &mut t, 2);
        s.ym_write(1, 0x20, &mut t, 3); // TL of ch1 op3 (register 44h: operator slot 2 = op3)
        s.psg_write(0x8C, &mut t, 4);
        s.psg_write(0x1A, &mut t, 5); // tone 0 period 1ACh
        let texts: Vec<&str> = t.points.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["key on ch3 ops 1234", "ch1 op3 TL=20h", "tone 0 period 1ACh"]);
    }
```

- [ ] **Step 2: Run, fail. Step 3: Implement.**
  - **I/O** (`A10001`-`A1001F`, odd bytes; a word access uses its low byte): `A10003/5/7` data
    ports 1-3, `A10009/B/D` control (a 1 bit is an output). A data read returns, for each bit,
    the written value where the bit is an output, otherwise the input: port 1 with TH (bit 6)
    high answers `C B Right Left Down Up` in bits 5-0, active low; with TH low `Start A 0 0 Down
    Up`; bit 6 reads TH, bit 7 the written bit 7. Ports 2 and 3 answer `7Fh` on inputs. Serial
    registers (`A1000F`-`A1001F`) read 0 and ignore writes. Every TH change and every read of
    port 1 is a point on `Lane::Pad` ("read 2Eh: Up B Start"), and every change of `pad` too.
  - **Z80 stub**: `A11100` (word or byte at the even address): writing bit 8 = 1 requests the
    bus; reading bit 8 gives 0 when the 68000 holds it. `A11200`: writing bit 8 = 0 holds the Z80
    in reset, 1 releases it; releasing it while the Z80 isn't emulated is a point on `Lane::Z80`:
    "Z80 released from reset: the Z80 isn't emulated yet, it stays stopped". `A00000-A01FFF`
    (and its mirror `A02000-A03FFF`): the Z80's RAM, byte accesses (a word access reads the byte
    twice, as the hardware does: both halves the same byte). `A04000-A04003`: the YM2612
    (`ym_status` on reads, `ym_write` on writes of odd and even addresses: even = address, odd =
    data, port by bit 1). `A06000`: the bank register (bit 0 of each write shifted in from the
    top, nine bits; a point "bank 1F8000h"). `A07F11`: the PSG. Any access to `A00000-A0FFFF`
    while `!bus_held_by_68k()` sets `happened.unmapped = Some("Z80 space while the Z80 has its own bus ...")`.
  - **YM2612 decoding** (into text, kind "ym"): `22h` LFO, `24-27h` timers and channel 3 mode,
    `28h` key on/off ("key on ch3 ops 1234" / "key off ch1"), `2Ah` DAC data, `2Bh` DAC enable,
    `30-9Fh` operator registers (DT/MUL, TL, RS/AR, AM/D1R, D2R, D1L/RR, SSG-EG) with the channel
    from bits 1-0 (+3 on port 1) and the operator from bits 3-2 in the chip's order 1, 3, 2, 4,
    `A0-A6h` frequency and block, `A8-AEh` channel 3's special frequencies, `B0-B6h` feedback and
    algorithm, panning and LFO sensitivity. The values are stored in `ym`.
  - **PSG decoding** (kind "psg"): a latch byte (`1cc t dddd`) and data bytes (`0x dddddd`):
    "tone N period XXXh", "volume N 15" (15 = off), "noise white/periodic, rate N".
  - `C00011` and `C00013` (and the Z80-side `7F11h`) reach `psg_write`.
  - Save and restore all of it.

- [ ] **Step 4: Two test programs.** `tests/vm/genesis/pad.s` reads port 1 with TH high and low
  and stores the two bytes at `$FF0002`; the Rust test feeds `input(0, 0b1001_0001)` before
  running and checks `$FF0002 = 2E 12` (and `$600D` at `$FF0000`). `tests/vm/genesis/z80_bus.s`
  requests the bus, waits for the grant, writes a pattern into the Z80's RAM and reads it back,
  writes the YM's registers through `$A04000`, releases reset, and checks the BUSREQ read-back at
  each step. Add both to `genesis_programs.rs` (the pad test sets the input through
  `Genesis::input` at cycle 0).

- [ ] **Step 5: Run** `cargo test -p necro-vm genesis` and the programs test. Expected: pass.

- [ ] **Step 6: Commit**: `git commit -m "Add the Mega Drive's 3-button pad, the Z80's bus and RAM, and decode the YM2612's and PSG's registers"`

## Phase D: the VDP

The VDP counts master clocks. `Vdp::tick(mclk: u32, ...)` is called once per 68000 clock with 7;
it advances its pixel position (8 master clocks a pixel in H40 and 10 in H32, except H40's 30
slow pixels during horizontal sync), and at each pixel boundary does what the slot table says for
that pixel pair. All its timing constants live in `genesis/timing.rs`.

### Task 18: The VDP's ports, registers, counters and interrupts

**Files:**
- Create: `crates/necro-vm/src/genesis/vdp/mod.rs`, `vdp/ports.rs`
- Modify: `crates/necro-vm/src/genesis/bus.rs` (the VDP's addresses, IPL, IACK), `genesis/mod.rs`
  (tick the VDP; `memories()` gains VRAM, CRAM, VSRAM), `timing.rs`
- Create: `tests/vm/genesis/vdp_ports.s`; add it to `genesis_programs.rs`

**Interfaces:**
- Produces:

```rust
pub struct Vdp {
    pub vram: PagedMem,   // 64 KB, bytes in address order
    pub cram: PagedMem,   // 128 bytes: 64 colours, big-endian words 0000BBB0GGG0RRR0
    pub vsram: PagedMem,  // 80 bytes: 40 words
    pub regs: [u8; 24],
    /// The command latch: a first control word is waiting for its second.
    pub pending: bool,
    /// The access code CD5-CD0 and the 16-bit address.
    pub code: u8,
    pub addr: u16,
    pub status: u16,       // bits 9-0 as the hardware reports them (see `read_status`)
    /// The beam: line 0-261, pixel within the line (0-341 in H32, 0-419 in H40).
    pub line: u16,
    pub pixel: u16,
    /// Master clocks into the current pixel.
    pub mclk: u8,
    pub frame: u64,
    pub vint_pending: bool,
    pub hint_pending: bool,
    pub hint_counter: u8,
    pub hv_latched: Option<u16>,
    /// The DMA in progress (Task 20).
    pub dma: Option<Dma>,
    /// The picture, drawn line by line (Task 21).
    pub frame_buffer: PagedMem,
}
impl Vdp {
    pub fn new() -> Vdp;
    /// Advances `mclk` master clocks.
    pub fn tick(&mut self, mclk: u32, trace: &mut Trace, cycle: u64);
    pub fn write_control(&mut self, v: u16, trace: &mut Trace, cycle: u64);
    pub fn read_status(&mut self) -> u16;
    pub fn write_data(&mut self, v: u16, trace: &mut Trace, cycle: u64);
    pub fn read_data(&mut self) -> u16;
    pub fn hv(&self) -> u16;
    /// The interrupt level the VDP drives (6, 4 or 0).
    pub fn ipl(&self) -> u8;
    /// The 68000 acknowledged `level`: clears its pending flag.
    pub fn acknowledge(&mut self, level: u8);
    pub fn h40(&self) -> bool;
}
```

  In this task data-port writes go to memory at once (no FIFO yet: Task 19); DMA is Task 20.

- [ ] **Step 1: Write the failing unit tests** in `vdp/mod.rs` and `vdp/ports.rs`:

```rust
    // ports.rs
    #[test]
    fn a_register_write_and_a_two_word_command() {
        let mut v = Vdp::new();
        let mut t = Trace::on();
        v.write_control(0x8174, &mut t, 0); // reg 1 = 74h
        assert_eq!(v.regs[1], 0x74);
        assert!(t.points.iter().any(|p| p.text.contains("reg 1 = 74h: display on, VINT on, DMA on, V28")));
        v.write_control(0x8F02, &mut t, 0); // auto-increment 2
        v.write_control(0x4000, &mut t, 0); // VRAM write at 0000h, first word
        assert!(v.pending);
        v.write_control(0x0000, &mut t, 0);
        assert!(!v.pending);
        v.write_data(0x1234, &mut t, 0);
        v.write_data(0x5678, &mut t, 0);
        assert_eq!(v.vram.bytes()[0..4], [0x12, 0x34, 0x56, 0x78]);
        v.write_control(0xC000, &mut t, 0); // CRAM write at 0
        v.write_control(0x0000, &mut t, 0);
        v.write_data(0x0EEE, &mut t, 0);
        assert_eq!(v.cram.bytes()[0..2], [0x0E, 0xEE]);
        v.write_control(0x0000, &mut t, 0); // VRAM read at 0
        v.write_control(0x0000, &mut t, 0);
        assert_eq!(v.read_data(), 0x1234);
    }

    #[test]
    fn reading_the_status_clears_a_pending_command() {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.write_control(0x4000, &mut t, 0);
        v.read_status();
        assert!(!v.pending);
    }

    // mod.rs
    fn run_lines(v: &mut Vdp, lines: u32) {
        let mut t = Trace::default();
        for _ in 0..lines * MCLK_PER_LINE / 7 {
            v.tick(7, &mut t, 0);
        }
    }

    #[test]
    fn a_frame_is_262_lines_and_vint_comes_at_line_224() {
        let mut v = Vdp::new();
        v.regs[1] = 0x64; // display on, VINT on, V28
        v.regs[12] = 0x81; // H40
        run_lines(&mut v, 224);
        assert!(!v.vint_pending);
        run_lines(&mut v, 1);
        assert!(v.vint_pending);
        assert_eq!(v.ipl(), 6);
        v.acknowledge(6);
        assert_eq!(v.ipl(), 0);
        run_lines(&mut v, 262 - 225);
        assert_eq!((v.frame, v.line), (1, 0));
    }

    #[test]
    fn the_hv_counter_jumps_where_it_should() {
        let mut v = Vdp::new();
        v.regs[12] = 0x81; // H40
        let mut vs = vec![];
        let mut t = Trace::default();
        for _ in 0..262 * MCLK_PER_LINE / 7 {
            v.tick(7, &mut t, 0);
            let vc = (v.hv() >> 8) as u8;
            if vs.last() != Some(&vc) { vs.push(vc); }
        }
        // NTSC V28: 00-EA, then E5-FF
        let expected: Vec<u8> = (0x00..=0xEA).chain(0xE5..=0xFF).collect();
        assert_eq!(vs, expected);
    }

    #[test]
    fn hint_counts_lines_down_from_register_10() {
        let mut v = Vdp::new();
        v.regs[0] = 0x14; // HINT on
        v.regs[10] = 3;   // every 4th line
        run_lines(&mut v, 3);
        assert!(!v.hint_pending);
        run_lines(&mut v, 1);
        assert!(v.hint_pending);
        assert_eq!(v.ipl(), 4);
    }
```

  The H counter's jumps (H40: 00-B6h then E4-FFh; H32: 00-93h then E9-FFh, counting pixel pairs)
  get a test like the V one. The line counts and jumps come from genvdp and Plutiedev; the H
  position (pixel) where VINT and HINT are raised and where the line counter increments are
  `ESTIMATE`s in `timing.rs` (`VINT_PIXEL`, `HINT_PIXEL`, `LINE_START_PIXEL`) until Task 26.

- [ ] **Step 2: Run, fail. Step 3: Implement.**
  - **Control port** (`write_control`): when not pending and `v & 0xC000 == 0x8000`, a register
    write: `regs[(v >> 8) & 0x1F] = v as u8` for registers 0-23 (others ignored), and the code is
    cleared to 0 as on the hardware. Otherwise, when not pending: the first word, `code` bits 1-0 =
    `v >> 14`, `addr` bits 13-0 = `v & 0x3FFF`, `pending = true`. When pending: the second word,
    `addr` bits 15-14 = `v & 3`, `code` bits 5-2 = `(v >> 4) & 0x3C`, `pending = false`; if
    code bit 5 is set and DMA is enabled (reg 1 bit 4), a DMA starts (Task 20; until then a point
    "DMA requested (not yet emulated)"). Every register write is a point on `Lane::Vdp` with its
    meaning decoded: registers 0 (HINT enable, HV latch), 1 (display, VINT, DMA, V28/V30), 2-6
    (table addresses), 7 (background colour), 10 (HINT counter), 11 (scroll modes, external
    interrupt), 12 (H32/H40, shadow/highlight, interlace), 13 (H-scroll table), 15
    (auto-increment), 16 (plane size), 17-18 (window), 19-23 (DMA length, source, kind).
    `happened.vdp_reg = Some(n)` goes through a field `Vdp::last_reg` the bus copies.
  - **Data port**: a write at `addr` by `code & 0xF`: `1` VRAM (a word at `addr & 0xFFFE`, its
    bytes swapped when `addr` is odd, as genvdp describes), `3` CRAM (`addr & 0x7E`), `5` VSRAM
    (`addr & 0x7E`, up to 80 bytes); then `addr += regs[15]`. A write with a read code is ignored
    (a point "data write with a read command"). Reads: `0` VRAM, `8` CRAM (unused bits from the
    next FIFO entry: 0 here), `4` VSRAM, `0xC` 8-bit VRAM read (undocumented; the byte in the low
    half). Writing the data port also clears `pending`.
  - **Status** (`read_status`): bit 9 FIFO empty (always 1 until Task 19), 8 FIFO full, 7
    `vint_pending`, 6 sprite overflow, 5 collision (Task 22 sets them; reading clears 6 and 5), 4
    odd frame (interlace), 3 vblank (lines 224-261, or display disabled), 2 hblank, 1 DMA busy, 0
    PAL (0). Bits 15-10 are the open bus (`System::open_bus`'s high bits: the bus passes them).
  - **HV counter** (`hv()`): V in the high byte with the jump, H (pixel / 2) in the low byte with
    the H32/H40 jump. While reg 0 bit 1 is set, `hv()` returns `hv_latched`, the value it had
    when the bit was set: with no light gun on the HL line nothing else latches it (genvdp).
  - **Interrupts**: VINT sets `vint_pending` at line 224 (V28), `VINT_PIXEL`; `ipl()` is 6 if
    `vint_pending && regs[1] & 0x20`, else 4 if `hint_pending && regs[0] & 0x10`, else 0. The HINT
    counter is decremented at `HINT_PIXEL` of each line 0-224; when it would go below 0 it
    reloads from `regs[10]` and sets `hint_pending`; on lines 225-261 it reloads every line. The
    bus's IACK (`Kind::Iack` with the level in the address bits 3-1) calls `acknowledge` and
    answers `Ready(0xFFFF)` (autovector). Points on `Lane::Irq` for each raise and acknowledge.
  - **The `line` lane**: a span per line, kind "active" or "vblank", text "line 37"; a separate
    "hblank" span from the end of the active pixels to the line's end.
  - In `bus.rs`: `C00000/2` data, `C00004/6` control (a long write is two word writes, the high
    word first), `C00008-C0000F` HV counter, `C00011/13` PSG; byte accesses to the data and control
    ports work as on the hardware (a byte write writes the byte to both halves). `CpuBus::ipl()`
    returns `vdp.ipl()`.
  - `Genesis::tick`: `vdp.tick(MCLK_PER_CPU, ...)` then the 68000.
  - `memories()` appends VRAM, CRAM and VSRAM.

- [ ] **Step 4: Test program** `tests/vm/genesis/vdp_ports.s`: sets registers, writes and reads back
  VRAM, CRAM and VSRAM through the data port with auto-increments 1, 2 and 4, checks the pending
  flag behaviour, waits for vblank in the status register, takes one VINT and one HINT (handlers
  count into RAM), reads the HV counter twice in a row and checks it moved forward, and ends
  with `$600D` at `$FF0000`. Add it to `genesis_programs.rs`.

- [ ] **Step 5: Run** the unit tests and `genesis_programs`. Expected: pass.

- [ ] **Step 6: Commit**: `git commit -m "Add the VDP's ports, registers, beam counters and interrupts"`

### Task 19: Access slots and the FIFO

**Files:**
- Create: `crates/necro-vm/src/genesis/vdp/slots.rs`, `vdp/fifo.rs`
- Modify: `vdp/mod.rs`, `vdp/ports.rs`, `crates/necro-vm/src/genesis/bus.rs`
- Create: `tests/vm/genesis/vdp_fifo.s`; add it to `genesis_programs.rs`

**Interfaces:**
- Produces:

```rust
// slots.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot { External, Refresh, Name, Pattern, Sprite, HScroll, Idle }
/// What the VDP does in each slot (a slot is 2 pixels) of a line: H32 has 171, H40 has 210.
pub fn table(h40: bool, active: bool) -> &'static [Slot];

// fifo.rs
pub struct Fifo { /* 4 entries: (code, addr, value), and for VRAM writes which byte is next */ }
impl Fifo {
    pub fn push(&mut self, code: u8, addr: u16, value: u16) -> bool; // false when full
    pub fn is_full(&self) -> bool;
    pub fn is_empty(&self) -> bool;
    /// One external slot: writes a VRAM byte, or a CRAM or VSRAM word, of the oldest entry.
    pub fn drain(&mut self, vdp_mem: &mut Mems, trace: &mut Trace, cycle: u64);
    pub fn entries(&self) -> Vec<(u8, u16, u16)>;
}

// vdp/mod.rs
impl Vdp {
    /// A data-port write now would be taken (the FIFO has room); the bus answers
    /// `Wait("VDP FIFO full")` while this is false.
    pub fn data_port_ready(&self) -> bool;
}
```

- [ ] **Step 1: Write the failing tests**:

```rust
    // slots.rs
    #[test]
    fn external_slots_per_line_match_the_documented_dma_bandwidth() {
        // Sega Retro's DMA table: bytes a line of 68000-to-VRAM DMA: H32 16 active / 167 blank,
        // H40 18 active / 205 blank. Each external slot moves one VRAM byte.
        let ext = |h40, active| table(h40, active).iter().filter(|s| **s == Slot::External).count();
        assert_eq!(ext(false, true), 16);
        assert_eq!(ext(false, false), 167);
        assert_eq!(ext(true, true), 18);
        assert_eq!(ext(true, false), 205);
        assert_eq!(table(false, true).len(), 171);
        assert_eq!(table(true, true).len(), 210);
    }

    // fifo.rs / vdp
    #[test]
    fn a_full_fifo_makes_the_68000_wait_until_a_slot_drains_it() {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.regs[1] = 0x44; v.regs[12] = 0x81; v.regs[15] = 2; // display on, H40
        // the beam in the active area: run to line 10
        for _ in 0..10 * MCLK_PER_LINE / 7 { v.tick(7, &mut t, 0); }
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0000, &mut t, 0);
        for k in 0..4 { assert!(v.data_port_ready(), "entry {k}"); v.write_data(k, &mut t, 0); }
        assert!(!v.data_port_ready(), "the fifth write must wait");
        let mut waited = 0;
        while !v.data_port_ready() { v.tick(7, &mut t, 0); waited += 1; }
        assert!(waited > 0 && waited < 500, "an external slot comes within a line: {waited}");
    }
```

- [ ] **Step 2: Run, fail. Step 3: Implement.**
  - **The tables**: a slot is 2 pixels. In blanking (or with the display off), every slot is
    External except the Refresh ones (H32: 4, H40: 5). In the active area, the slots are the
    pattern fetches of planes A and B, the sprite fetches, the H-scroll fetch, refresh and the
    external slots, in the order and at the positions given by the public analyses of the VDP's
    timing (Nemesis' and others', summarised in genvdp-era documentation and Plutiedev). Encode
    each table as a `const` array literal with a comment per group. The counts are fixed by the
    test above; the **positions** of the external slots in the active line are an `ESTIMATE` until
    Task 26 compares FIFO timing with BlastEm (`vdp_fifo.s` measures it).
  - **The FIFO**: data-port writes go into it; a VRAM entry takes two external slots (one byte
    each), a CRAM or VSRAM entry one. The status register's bits 9 and 8 follow it. The bus
    answers a data-port write with `Reply::Wait("VDP FIFO full")` while it is full, so the
    68000's bus cycle stretches (the 68000 core already traces the wait). The `FIFO` lane gets a
    point per push and per drain ("VRAM 0000h = 12h", "CRAM 02h = 0EEEh") and a span while it is
    full.
  - **Reads**: a data-port read waits for the FIFO to empty, then for an external slot to read
    the word (the read-ahead: the VDP reads the next word right after the address is set or a
    read completes, in an external slot); while it isn't there the bus answers
    `Wait("VDP read")`.
  - The `slots` lane gets a span per slot kind (the trace merges runs of the same kind, so a
    line is about 30 runs).

- [ ] **Step 4: Test program** `tests/vm/genesis/vdp_fifo.s`: in the active area and in vblank,
  writes 8 words to VRAM in a row, and measures with the HV counter how long the writes took;
  stores the measurements at `$FF0010-$FF001F` and checks only that they are in plausible
  ranges (active slower than blank; the exact values are compared against BlastEm in Task 26).

- [ ] **Step 5: Run** the unit tests and the programs. Expected: pass.

- [ ] **Step 6: Commit**: `git commit -m "Give the VDP its access slots and its FIFO, which the 68000 waits on"`

### Task 20: DMA

**Files:**
- Create: `crates/necro-vm/src/genesis/vdp/dma.rs`
- Modify: `vdp/mod.rs`, `vdp/ports.rs`, `crates/necro-vm/src/genesis/bus.rs`, `genesis/mod.rs`
- Create: `tests/vm/genesis/vdp_dma.s`; add it to `genesis_programs.rs`

**Interfaces:**
- Produces:

```rust
pub enum DmaKind { FromBus, Fill, Copy }
pub struct Dma {
    pub kind: DmaKind,
    /// Words (or bytes for fill and copy) left.
    pub left: u32,
    pub source: u32,
    /// For a fill: the value, waiting for the data-port write that starts it.
    pub fill: Option<u16>,
}
impl Vdp {
    /// True while a 68000-to-VDP DMA holds the 68000's bus (BR is asserted).
    pub fn wants_bus(&self) -> bool;
    /// One word of a 68000-to-VDP DMA, read by the system from the 68000's address space.
    pub fn dma_source(&self) -> Option<u32>;
    pub fn dma_word(&mut self, v: u16, trace: &mut Trace, cycle: u64);
}
```

  `CpuBus::bus_requested()` returns `vdp.wants_bus()`. `Genesis::tick` calls the VDP first; when
  the VDP has a DMA source address and the 68000 has given up the bus (it is waiting with cause
  "bus granted to DMA"), the system reads the word from ROM or RAM (without side effects on I/O)
  and hands it to `dma_word`, at the rate the external slots take them.

- [ ] **Step 1: Write the failing tests** in `dma.rs`, driving the VDP directly with a source
  memory (the system's part is tested by `vdp_dma.s`):

```rust
    use super::super::*;
    use crate::genesis::timing::MCLK_PER_LINE;

    /// A VDP in H40 with the display on and DMA allowed, its beam at the start of vblank.
    fn vdp_in_vblank() -> (Vdp, Trace) {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.regs[1] = 0x54; // display on, DMA on, V28
        v.regs[12] = 0x81; // H40
        v.regs[15] = 2;
        while v.line != 225 { v.tick(7, &mut t, 0); }
        (v, t)
    }

    /// Sets the DMA's length and 68000 source address (regs 19-23).
    fn dma_regs(v: &mut Vdp, t: &mut Trace, words: u16, source: u32) {
        let s = source >> 1;
        for (r, b) in [(19, words as u8), (20, (words >> 8) as u8), (21, s as u8), (22, (s >> 8) as u8), (23, (s >> 16) as u8 & 0x7F)] {
            v.write_control(0x8000 | (r << 8) | b as u16, t, 0);
        }
    }

    /// Runs the VDP, handing it words from `src` (word address -> value) when it asks; returns
    /// the 68000 clocks it took.
    fn run_dma(v: &mut Vdp, t: &mut Trace, src: impl Fn(u32) -> u16) -> u32 {
        let mut clocks = 0;
        while v.dma.is_some() {
            v.tick(7, t, 0);
            if let Some(a) = v.dma_source() { v.dma_word(src(a), t, 0); }
            clocks += 1;
            assert!(clocks < 2_000_000, "never ended");
        }
        clocks
    }

    #[test]
    fn a_dma_from_the_68000s_bus_fills_vram_and_wants_the_bus_while_it_runs() {
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 16, 0xFF_0000);
        v.write_control(0x5000, &mut t, 0); // VRAM write at 1000h ...
        v.write_control(0x0080, &mut t, 0); // ... with CD5: DMA
        assert!(v.wants_bus());
        run_dma(&mut v, &mut t, |a| (a & 0xFFFF) as u16);
        assert!(!v.wants_bus());
        for k in 0..16usize {
            let w = u16::from_be_bytes([v.vram.bytes()[0x1000 + 2 * k], v.vram.bytes()[0x1001 + 2 * k]]);
            assert_eq!(w, (2 * k) as u16, "word {k}");
        }
    }

    #[test]
    fn dma_bandwidth_in_vblank_matches_the_table() {
        // Sega Retro: 205 bytes a line in H40 blanking. 1000 words = 2000 bytes: 10 lines (9.76).
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 1000, 0xFF_0000);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        let first = v.line;
        run_dma(&mut v, &mut t, |_| 0);
        let lines = v.line - first;
        assert!(lines == 9 || lines == 10, "{lines} lines");
    }

    #[test]
    fn a_vram_fill_writes_the_high_byte_from_the_next_address_on() {
        let (mut v, mut t) = vdp_in_vblank();
        v.write_control(0x8F01, &mut t, 0); // auto-increment 1
        for (r, b) in [(19u16, 8u16), (20, 0), (23, 0x80)] { v.write_control(0x8000 | r << 8 | b, &mut t, 0); }
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0); // fill at 0000h
        v.write_data(0xAB55, &mut t, 0);
        run_dma(&mut v, &mut t, |_| 0);
        // the data write itself, then the high byte at addr ^ 1 for each following address
        assert_eq!(&v.vram.bytes()[0..10], &[0xAB, 0x55, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB][..10]);
    }

    #[test]
    fn a_vram_copy_moves_bytes() {
        let (mut v, mut t) = vdp_in_vblank();
        for k in 0..4 { v.vram.write8(0x2000 + k, 0x10 + k as u8); }
        v.write_control(0x8F01, &mut t, 0);
        for (r, b) in [(19u16, 4u16), (20, 0), (21, 0x00), (22, 0x20), (23, 0xC0)] { v.write_control(0x8000 | r << 8 | b, &mut t, 0); }
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x00C0, &mut t, 0); // copy to 0000h (code 110000)
        run_dma(&mut v, &mut t, |_| 0);
        assert_eq!(&v.vram.bytes()[0..4], &[0x10, 0x11, 0x12, 0x13]);
    }

    #[test]
    fn the_source_wraps_inside_its_128_kb_block() {
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 2, 0x01_FFFE);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        let mut seen = vec![];
        while v.dma.is_some() {
            v.tick(7, &mut t, 0);
            if let Some(a) = v.dma_source() { seen.push(a); v.dma_word(0, &mut t, 0); }
        }
        assert_eq!(seen, [0x01_FFFE, 0x00_0000]);
    }
```

  The fill test's expected bytes follow genvdp's description of the fill; check it against
  BlastEm in Task 26 (`vdp_dma.s` repeats it on the console's path) before treating it as final,
  and fix the test there if BlastEm and MAME both disagree with it.

- [ ] **Step 2: Run, fail. Step 3: Implement.**
  - The DMA starts on the second control word when code bit 5 is set and reg 1 bit 4 allows it.
    Reg 23 bits 7-6 pick the kind: `0x` 68000-to-VDP (source = regs 21-23 × 2), `10` fill, `11`
    copy. Length: regs 19-20 (0 means 65536).
  - **68000 to VDP**: `wants_bus()` is true from the start until the last word is in the FIFO;
    words enter the FIFO as external slots free it. The source increments by 2 and wraps within
    its 128 KB block. The status's DMA bit is set while it runs. When it ends, regs 19-22 hold
    what the hardware leaves (length 0, source advanced). A span on `Lane::VdpDma` for the whole
    transfer ("68000→VRAM FF0000h→1000h, 16 words"), points per word only in `slots`.
  - **Fill**: starts with the next data-port write (which itself is written normally, through the
    FIFO); then every external slot writes the data's high byte at `addr ^ 1`, advancing by
    reg 15, for the length in bytes. The 68000 keeps running (it is not a bus DMA); the status's
    DMA bit is set until the end.
  - **Copy**: VRAM to VRAM, one byte per external slot pair (read then write), source from regs
    21-22, advancing by 1, destination by reg 15.
  - `happened.dma = true` on the cycle a DMA starts (for the `dma` breakpoint).
  - Snapshots: every field of `Dma` is saved.

- [ ] **Step 4: Test program** `tests/vm/genesis/vdp_dma.s`: a DMA from RAM to VRAM, CRAM and
  VSRAM, a fill and a copy, each checked by reading back through the data port; ends with `$600D`.

- [ ] **Step 5: Run.** **Step 6: Commit**: `git commit -m "Add the VDP's DMA: from the 68000's bus, fills and copies"`

### Task 21: Drawing the planes

**Files:**
- Create: `crates/necro-vm/src/genesis/vdp/render.rs`
- Modify: `vdp/mod.rs` (call `render::line` at the start of each active line; the frame buffer),
  `genesis/mod.rs` (`memories()` appends the frame buffer)

**Interfaces:**
- Produces:

```rust
/// The frame buffer: 320x240 pixels, 2 bytes each, big-endian: bits 8-0 the colour as CRAM has it
/// (BGR, 3 bits each), bits 10-9 the shade (0 normal, 1 shadow, 2 highlight). Lines past the
/// active height and pixels past the active width are 0.
pub const FB_W: usize = 320;
pub const FB_H: usize = 240;
/// Draws line `y` (0-based within the active area) from the VDP's state now.
pub fn line(v: &Vdp, y: u16, out: &mut PagedMem);
```

- [ ] **Step 1: Write the failing tests** with VRAM filled by hand. Helpers in the test module:
  - `test_vdp() -> Vdp`: H40, display on, plane A at C000h, B at E000h, window at B000h, sprites at
    F000h, H-scroll at F400h, 64x32-cell planes, auto-increment 2, background reg 7 = 0;
  - `tile(v, n, rows: [u32; 8])`: tile `n`'s 8 rows of 8 nibbles, high nibble first;
  - `name(v, base, x, y, word)`: the name-table entry of cell (x, y) of a plane at `base`;
  - `colour(v, pal, idx, bgr)`: CRAM entry `pal * 16 + idx`;
  - `sprite(v, n, y, size, link, attr, x)`: entry `n` of the attribute table (Task 22);
  - `bg(v) -> u16`: the background colour's CRAM word;
  - `render_line(v, y) -> Vec<u16>`: draws line `y` into a fresh frame buffer and returns its 320
    pixels as `colour | shade << 9`.

```rust
    #[test]
    fn plane_a_shows_its_tile_with_its_palette() {
        let mut v = test_vdp(); // H40, display on, plane A at C000h, B at E000h, 64x32 planes
        tile(&mut v, 1, [0x1111_1111; 8]);
        colour(&mut v, 2, 1, 0x00E);           // palette 2, colour 1 = red
        name(&mut v, 0xC000, 0, 0, 0x4001);    // palette 2, tile 1
        let fb = render_line(&v, 0);
        assert_eq!(&fb[0..8], &[0x00E; 8]);
        assert_eq!(fb[8], bg(&v));
    }

    #[test]
    fn priority_and_the_background() {
        let mut v = test_vdp();
        tile(&mut v, 1, [0x1111_1111; 8]);
        tile(&mut v, 2, [0x2222_2222; 8]);
        colour(&mut v, 0, 1, 0x00E);
        colour(&mut v, 0, 2, 0x0E0);
        colour(&mut v, 0, 0, 0xE00);          // background: reg 7 = palette 0 colour 0
        name(&mut v, 0xC000, 0, 0, 0x0001);    // A, low: red
        name(&mut v, 0xE000, 0, 0, 0x8002);    // B, high: green
        name(&mut v, 0xC000, 1, 0, 0x8001);    // A high over B high
        name(&mut v, 0xE000, 1, 0, 0x8002);
        let fb = render_line(&v, 0);
        assert_eq!(fb[0], 0x0E0, "B high over A low");
        assert_eq!(fb[8], 0x00E, "A high over B high");
        assert_eq!(fb[16], 0xE00, "nothing there: the background");
    }

    #[test]
    fn horizontal_scroll_modes() { /* full, per cell (8 lines), per line, from reg 13's table */ }

    #[test]
    fn vertical_scroll_full_and_two_cell() { /* VSRAM 0/1 and per 16-pixel column */ }

    #[test]
    fn the_window_replaces_plane_a_where_it_covers() { /* regs 17-18, left/right/up/down */ }

    #[test]
    fn h32_is_256_pixels_wide() { /* pixels 256-319 are 0 */ }

    #[test]
    fn display_off_shows_the_background_colour() {}

    #[test]
    fn tile_flips() { /* H and V flip bits 11 and 12 */ }
```

  Write each one fully in the style of the first.

- [ ] **Step 2: Run, fail. Step 3: Implement** `render::line`: per pixel, plane B then plane A (or
  the window) then sprites (Task 22), each giving (colour index 0-63, priority); colour index 0 of
  a palette is transparent; the highest-priority non-transparent layer wins in the order
  sprite-high, A-high, B-high, sprite-low, A-low, B-low, background (reg 7). Plane sizes from reg
  16 (32/64/128 cells, combinations the hardware allows), scroll from the H-scroll table (reg 13,
  mode reg 11 bits 1-0) and VSRAM (reg 11 bit 2). The line is drawn at `LINE_START_PIXEL` of each
  active line into the frame buffer `PagedMem` (`FB_W * FB_H * 2` bytes), using the state at that
  moment; changes later in the line show from the next line on, as the spec says.

- [ ] **Step 4: Run.** **Step 5: Commit**: `git commit -m "Draw the Mega Drive's planes and window into a frame buffer, line by line"`

### Task 22: Sprites, shadow and highlight, interlace

**Files:** Modify `crates/necro-vm/src/genesis/vdp/render.rs`, `vdp/mod.rs`; create
`tests/vm/genesis/vdp_render.s`; add it to `genesis_programs.rs`.

- [ ] **Step 1: Write the failing tests** (same helpers as Task 21, plus `sprite(v, n, y, size,
  link, attr, x)` writing an 8-byte entry of the attribute table at reg 5's address):

```rust
    #[test]
    fn sprites_draw_in_link_order_and_the_first_wins() {}
    #[test]
    fn the_per_line_limits_set_overflow() {
        let mut v = test_vdp(); // H40
        tile(&mut v, 1, [0x1111_1111; 8]);
        colour(&mut v, 0, 1, 0x00E);
        for n in 0..21u16 {
            // 1x1-cell sprites on line 0 (y = 128), at x = 128 + 8n, linked in order
            sprite(&mut v, n, 128, 0, if n < 20 { n as u8 + 1 } else { 0 }, 0x0001, 128 + 8 * n);
        }
        let fb = render_line(&v, 0);
        assert_eq!(fb[8 * 19], 0x00E, "the 20th is drawn");
        assert_ne!(fb[8 * 20], 0x00E, "the 21st is not");
        assert_ne!(v.status & 0x40, 0, "overflow");
    }
    #[test]
    fn a_sprite_at_x_0_masks_the_lower_ones_on_its_lines() {}
    #[test]
    fn two_opaque_sprite_pixels_set_collision() {}
    #[test]
    fn shadow_and_highlight() {
        // reg 12 bit 3: low-priority planes shadow; sprite palette 3 colour 14 highlights,
        // colour 15 shadows; the frame buffer's shade bits say which
    }
    #[test]
    fn sprite_positions_are_offset_by_128() {}
    #[test]
    fn interlace_mode_1_draws_like_progressive_and_toggles_the_odd_frame_bit() {}
```

  Write each fully. The sprite rules (link list from entry 0, at most 80 entries in H40 and 64 in
  H32, sizes 1-4 cells each way, the per-line limits, masking by a sprite with x = 0 when a
  sprite with x ≠ 0 was found earlier on the line, the collision and overflow flags) come from
  genvdp and Plutiedev.

- [ ] **Step 2: Run, fail. Step 3: Implement** them in `render::line` and the status bits.
  Interlace mode 2 (reg 12 bits 2-1 = 11) draws as mode 1 and the `VDP` lane says once per frame
  "interlace mode 2 isn't emulated: drawn as mode 1".

- [ ] **Step 4: Test program** `tests/vm/genesis/vdp_render.s`: draws a known scene (two planes,
  the window, 10 sprites with overlaps and a masking sprite) and stops; the Rust test hashes the
  frame buffer after 2 frames and compares with a constant, which is set the first time from a
  run whose picture has been checked by eye **and** against MAME's snapshot (Task 26 automates
  that comparison). Record in the test's comment how the constant was checked.

- [ ] **Step 5: Run.** **Step 6: Commit**: `git commit -m "Draw sprites with their limits, masking and collisions, and shadow and highlight"`

### Task 23: Every example, snapshots and the rest of the test programs

**Files:**
- Create: `crates/necro-vm/tests/genesis_examples.rs`, `crates/necro-vm/tests/genesis_snapshots.rs`
- Create: `tests/vm/genesis/exceptions.s`, `tests/vm/genesis/tas.s`; add them to
  `genesis_programs.rs`

- [ ] **Step 1: The examples test:**

```rust
//! Every Mega Drive example runs 3 frames with no stop, and draws what it drew when it was
//! checked (the hashes below; see each comment for how).

mod common;

use common::assemble_for;
use necro_vm::genesis::Genesis;
use necro_vm::{fnv64, Machine, Trace, FNV_START};

/// (example, hash of the frame buffer after 3 frames).
const EXPECTED: &[(&str, u64)] = &[
    // filled in Step 2
];

#[test]
fn every_example_runs_and_draws_its_picture() {
    let dir = common::repo("examples/genesis");
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten()
        .map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".s")).collect();
    names.sort();
    assert_eq!(names.len(), EXPECTED.len(), "an example without an expected picture");
    for name in names {
        let mut g = Genesis::new(&assemble_for("genesis", &format!("examples/genesis/{name}"))).unwrap();
        let mut t = Trace::default();
        while g.sys.vdp.frame < 3 {
            g.tick(&mut t);
            if let Some(s) = g.take_stop() { panic!("{name}: {s:?}"); }
            assert!(g.halted().is_none(), "{name}: {:?}", g.halted());
        }
        let hash = fnv64(FNV_START, g.sys.vdp.frame_buffer.bytes());
        let want = EXPECTED.iter().find(|e| e.0 == name).unwrap().1;
        assert_eq!(hash, want, "{name}'s picture changed");
    }
}
```

- [ ] **Step 2: Fill in `EXPECTED`.** Run with `EXPECTED` empty and a temporary `eprintln!` of
  each hash and a dump of each frame buffer as a PPM into `target/genesis-frames/<name>.ppm`
  (the dump stays, behind `if std::env::var("NECRO_DUMP_FRAMES").is_ok()`). Look at each picture
  (the example's top comment says what it shows); compare it with MAME's snapshot from
  `tools/emulator/snap.py` on the build box (Task 26 makes this automatic). Only then write the
  hashes into `EXPECTED`, each with a comment `// checked against MAME's snapshot, <date>`.

- [ ] **Step 3: The snapshot test**, with the generic checks of Task 4:

```rust
mod common;
use common::{assemble_for, snapshots};
use necro_vm::genesis::Genesis;

fn rom() -> Vec<u8> { assemble_for("genesis", "examples/genesis/sprites.s") }

#[test]
fn seeking_matches_running() {
    let rom = rom();
    snapshots::seeking_matches_running(|| Genesis::new(&rom).unwrap(), 400_000,
        &[0, 99_999, 100_000, 100_001, 256_011, 399_999]);
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let rom = rom();
    snapshots::stepping_back_matches_forwards(|| Genesis::new(&rom).unwrap(), 128_005, 2_000);
}
```

  If Task 4 isn't done yet (see "Decisions" 2), copy the two generic functions into this file
  for now and replace them by the shared ones when Task 4 lands.

- [ ] **Step 4: Two more programs.** `exceptions.s`: TRAP, CHK, divide by zero, illegal, line A,
  privilege violation, an address error (its frame checked word by word), trace over three
  instructions, and an interrupt's IACK timing measured with the HV counter (stored, not
  checked: Task 26 compares it with BlastEm). `tas.s`: TAS on work RAM leaves the byte
  **unchanged** on the Mega Drive (the write is lost) while the flags are set from the read;
  the machine does the same (`System::access` drops the write half of an `rmw` access to RAM,
  with a point on `Lane::Bus`: "TAS write lost, as on the Mega Drive"). Add both to
  `genesis_programs.rs`.

- [ ] **Step 5: Run** `cargo test -p necro-vm` and in release
  `cargo test -p necro-vm --release --test genesis_snapshots`. Expected: pass.

- [ ] **Step 6: Commit**: `git commit -m "Run every Mega Drive example on the machine, and check snapshots and rewinding on it"`


## Phase E: the debugger for the Mega Drive

### Task 24: The Mega Drive in a session and in WASM

**Files:**
- Create: `crates/necro-vm/src/genesis/state.rs`, `crates/necro-vm/src/genesis/debuggable.rs`
- Modify: `crates/necro-vm/src/genesis/mod.rs`, `crates/necro-wasm/src/debugger.rs`
- Modify: `tools/web/tests/debugger.test.mjs`

**Interfaces:**
- Consumes: `Debuggable`, `Session<M>` (Task 2), the WASM `DebugSession` (Task 3), `disasm`
  (Task 15), everything of `Genesis`.
- Produces: `impl Debuggable for Genesis` with `TARGET = "genesis"`, `CODE_STEP = 2`,
  `MEMORY_MAX = 153_600` (the frame buffer, `FB_W * FB_H * 2`, the largest space); `spaces() = ["cpu", "vram", "cram", "vsram", "z80", "frame"]`;
  `line_key(a) = a & 0xFF_FFFF`; and the state JSON:

```
{
  "machine": "genesis", "cycle": N, "frame": N, "scanline": N, "pixel": N,
  "cpu": {
    "d": ["00000000", x8], "a": ["00000000", x8], "usp": "...", "ssp": "...", "pc": "...",
    "sr": "2700", "flags": "S I=7 X N Z V C" (set ones only, e.g. "S I=7 Z"),
    "ird": "4E71", "irc": "4E71",
    "instr": { "pc": "000200", "text": "move.w d0,(a1)+", "file": "main.s", "line": 12 },
    "next": { "pc": "000202", "file": "main.s", "line": 13 },
    "bus": "read.w FF0010 (clock 2 of 4)" | null,
    "wait": "VDP FIFO full" | null,
    "exception": "level 6 interrupt" | null
  },
  "vdp": {
    "regs": ["04", ... 24], "decoded": ["reg 0: HINT off, HV latch off", ...],
    "pending": false, "code": "01", "addr": "C000",
    "fifo": [{"code": "01", "addr": "C000", "value": "1234"}],
    "dma": null | { "kind": "68000→VRAM", "source": "FF0000", "left": 12 },
    "status": "3488", "hv": "E104", "h40": true, "line": 225, "pixel": 8,
    "vint": true, "hint": false
  },
  "irq": { "ipl": 6 },
  "z80": { "busreq": true, "reset": true, "bank": "000000" },
  "pad": 145, "tmss": true
}
```

- [ ] **Step 1: Write the failing tests.** In `genesis/state.rs`'s tests: assemble nothing — build a
  ROM by hand as in Task 16 — run 300 clocks, parse nothing (the crate has no JSON parser), and
  check substrings: `"machine":"genesis"`, `"ird":"7005"`, `"h40":`. In `debugger.test.mjs`:

```js
function mdSession(example = "sprites") {
  const r = check("genesis", readFileSync(join(root, `examples/genesis/${example}.s`), "utf8"));
  return { r, d: necro.Debugger.load("genesis", r.bytes, r.listing, {}) };
}

test("debugger (Mega Drive): runs to the vblank handler, steps back, reads memory and events", () => {
  const { r, d } = mdSession();
  assertEqual(necro.Debugger.lanes("genesis")[0], "68k", "lanes");
  assertEqual(necro.Debugger.spaces("genesis").join(), "cpu,vram,cram,vsram,z80,frame", "spaces");
  d.set_breakpoints(["unmapped", "tmss", "pc:" + r.symbols.vblank.toString(16).toUpperCase().padStart(6, "0")]);
  const res = JSON.parse(d.run(2_000_000));
  assertEqual(res.stop?.kind, "breakpoint", "stopped at the handler");
  const s = JSON.parse(d.state());
  assertEqual(s.machine, "genesis", "machine");
  assertEqual(s.cpu.instr.file, "main.s", "source file");
  assert(s.scanline >= 224, "in vblank: line " + s.scanline);
  const back = d.step_instr(-1);
  assert(back < res.cycle, "stepped back");
  assertEqual(d.memory(0, 4, "cram").length, 4, "CRAM");
  const ev = JSON.parse(d.events(back - 200, back, ["68k", "bus", "VDP"], 200));
  assert(ev.runs.some((x) => x.lane === "bus"), "bus cycles on the timeline");
  d.free();
});

test("debugger (Mega Drive): the pad is recorded and replayed", () => {
  const { d } = mdSession("input");
  d.run(200_000);
  d.input(0, 0x40); // A
  d.run(300_000);
  const s1 = JSON.parse(d.state());
  d.seek(250_000);
  d.seek(500_000);
  assertEqual(JSON.parse(d.state()).cpu.d, s1.cpu.d, "the same registers after replaying the press");
  assertEqual(s1.pad, 0x40, "the pad's state");
  d.free();
});
```

  (Check the label `vblank` exists in `examples/genesis/sprites.s`; it does at the time of
  writing — `dc.l vblank` at $78.)

- [ ] **Step 2: Run** `cargo test -p necro-vm genesis` and, after `tools/build-web.sh`,
  `node tools/web/run_tests.mjs`. Expected: fail.

- [ ] **Step 3: Implement** `state.rs` (with `crate::json`'s `obj`, `arr`, `str`, `hex`; 24-bit
  addresses as 6 hex digits), `debuggable.rs` (`peek`: `cpu` through `Genesis::peek`, the others
  from their memories, `frame` from the frame buffer), `set_breakpoints` (the session always adds
  `unmapped` and `tmss`, so `Genesis::set_breakpoints` only parses). In `debugger.rs`, `load`
  gains `"genesis" => Session::new(Genesis::new(bytes)?, &lines)` and `lanes`/`spaces` know the
  target.

- [ ] **Step 4: Run** both test suites. Expected: pass.

- [ ] **Step 5: Commit**: `git commit -m "Open Mega Drive programs in the debugger session and in the playground's WASM"`

### Task 25: The Mega Drive's panels and VDP view in the playground

**Files:**
- Create: `web/md-view.js`, `tools/web/tests/mdview.test.mjs`
- Modify: `web/index.html` (the `#dbgmd` containers' content, CSS, Debug enabled for `genesis`),
  `web/debugger.js` (nothing machine-specific should be needed: if something is, it goes in the
  view interface of Task 5)
- Modify: `README.md` (the Debugger section)

**Interfaces:**
- Consumes: the view interface (Task 5), `state()` (Task 24), `memory()` spaces.
- Produces (`md-view.js`, exported for the tests):

```js
/** A CRAM word (0000BBB0GGG0RRR0) as [r, g, b] 0-255, with the shade (0 normal, 1 shadow,
 *  2 highlight) applied as the VDP does it. */
export function cramRgb(word, shade = 0);
/** The frame buffer's bytes (2 per pixel, big-endian) as RGBA for a w x h canvas. */
export function frameRgba(bytes, w, h);
/** 8x8 pixels of 4-bit tile `n` from VRAM bytes, as palette indexes 0-15 (row by row). */
export function tilePixels(vram, n);
/** A plane (from its name-table base, size in cells) as palette-and-index pixels, without
 *  scrolling: what the "Plane A/B/Window" tabs show. */
export function planePixels(vram, base, wCells, hCells);
/** The sprite table as a list in link order: [{ n, x, y, w, h, tile, pal, pri, hflip, vflip }]. */
export function spriteList(vram, base, h40);
/** The VDP panel's text lines: registers decoded, the latch, the FIFO, the DMA. */
export function vdpLines(vdp);
export function mountView({ $, signal, dbg }); // the interface of Task 5
```

- [ ] **Step 1: Write the failing tests** `tools/web/tests/mdview.test.mjs`:

```js
import { test, assertEqual } from "../harness.mjs";
import { cramRgb, frameRgba, tilePixels, planePixels, spriteList, vdpLines } from "../../../web/md-view.js";

test("md view: CRAM colours, shadow and highlight", () => {
  assertEqual(cramRgb(0x000E).join(), "252,0,0", "red at full: 7 steps of 36");
  assertEqual(cramRgb(0x0EEE).join(), "252,252,252", "white");
  assertEqual(cramRgb(0x000E, 1).join(), "126,0,0", "shadow halves");
  assertEqual(cramRgb(0x0000, 2).join(), "126,126,126", "highlight adds half");
});

test("md view: tiles and planes decode from VRAM", () => {
  const vram = new Uint8Array(0x10000);
  vram.fill(0x12, 32, 64); // tile 1: every row 1 2 1 2 1 2 1 2
  assertEqual(tilePixels(vram, 1).slice(0, 4).join(), "1,2,1,2", "nibbles, high first");
  vram[0xC000] = 0x20; vram[0xC001] = 0x01; // plane A cell (0,0): palette 1, tile 1
  const p = planePixels(vram, 0xC000, 64, 32);
  assertEqual(p.width, 512, "64 cells wide");
  assertEqual(p.pixels[0], 16 + 1, "palette 1 colour 1 = CRAM index 17");
});

test("md view: the sprite list follows the links", () => {
  const vram = new Uint8Array(0x10000);
  const put = (n, y, size, link, attr, x) => {
    const a = 0xF000 + n * 8;
    vram.set([y >> 8, y & 255, size, link, attr >> 8, attr & 255, x >> 8, x & 255], a);
  };
  put(0, 128, 0x05, 2, 0x0010, 128); // 2x2 cells, links to 2
  put(2, 140, 0x00, 0, 0x8020, 150); // 1x1, priority, end
  const l = spriteList(vram, 0xF000, true);
  assertEqual(l.map((s) => s.n).join(), "0,2", "link order");
  assertEqual(l[0].x + "," + l[0].y + "," + l[0].w + "," + l[0].h, "0,0,16,16", "screen position and size");
  assertEqual(l[1].pri, true, "priority");
});

test("md view: the VDP panel decodes the registers", () => {
  const lines = vdpLines({ regs: Array(24).fill("00").map((v, i) => (i === 1 ? "74" : i === 12 ? "81" : v)),
    decoded: [], pending: false, code: "01", addr: "C000", fifo: [], dma: null, status: "3400", hv: "0000" });
  assertEqual(lines.some((l) => l.includes("display on") && l.includes("VINT on")), true, "reg 1");
  assertEqual(lines.some((l) => l.includes("H40")), true, "reg 12");
});
```

  (The colour levels: the VDP's 3-bit components map to 0, 36, 72, ..., 252 in this view; shadow
  is half, highlight is half plus 126. Keep the mapping in one function so a measured DAC table
  can replace it later.)

- [ ] **Step 2: Run, fail. Step 3: Implement `md-view.js`.**
  - **CPU column** (`#dbgmd` in the left panel column): a table "instruction / next / bus / wait"
    from `s.cpu`, the registers in 4 columns with changed ones highlighted (`prev`), SR with its
    flags, the system lines (`IPL`, Z80 bus and reset, bank, pad buttons by name, TMSS), and the
    events at the cursor (the shared part already draws those).
  - **VDP column** (`#dbgmd` in the always-visible column): tabs Display, Plane A, Plane B,
    Window, Sprites, Tiles, CRAM over one canvas. Display draws `memory(0, 153600, "frame")` with
    the beam position marked (a 1-pixel line at `s.vdp.line`, a dot at `s.vdp.pixel`); Plane A/B
    and Window draw `planePixels` with CRAM colours; Sprites draws the display with each sprite
    outlined and a list under it in link order; Tiles draws all 2048 tiles with the palette chosen
    in a select; CRAM draws 64 swatches. Hovering shows the pixel, its tile, palette and priority
    (from the plane or sprite under it). A button enlarges the view, as the GPU view's does. Under
    the canvas: `vdpLines(s.vdp)`.
  - Memory reads only when the tab needs them (Tiles and planes: VRAM 64 KB; Display: the frame
    buffer), and only on a full refresh (not on `light` refreshes while running).
  - `sourceLines(s)`: the instruction's line as `dbg-s4` (strongest), the next one's as `dbg-s1`.
  - `breakpoints`: `["unmapped", "tmss"]`. `options()`: `{}`. `position(s)`:
    `frame ${s.frame} · line ${s.scanline}`. `hereSkip`: `["68k", "bus"]`.
  - `index.html`: the containers' markup, CSS beside the GPU view's (reuse its classes where they
    fit), and `debugReady()` enables Debug for `genesis`.

- [ ] **Step 4: Run** `node tools/web/run_tests.mjs`. Expected: pass. Then in the playground
  (`preview_start` with the dev server, or `tools/build-web.sh` and serving `web/`): pick
  `genesis`, load `sprites.s`, press Debug; check the source tint follows the instruction; step
  forwards and back; run (F5) and stop; open each VDP tab; hover a sprite; press the on-screen pad's
  A in `input.s` and see the ball change palette; rewind and run again: the same. Screenshot the
  debugger with the Display and Sprites tabs for the record.

- [ ] **Step 5: README.** In the Debugger section, after the PlayStation paragraphs, a paragraph in
  the same style: the Mega Drive's Debug runs the program on a bus-cycle-exact 68000 and a VDP
  with slot-exact timing; what the panels and the VDP tabs show; the lanes; the pad; that the Z80
  and the sound chips record what they are given but don't run or play yet; how it is checked
  (SingleStepTests' vectors, fetched by `tools/vm/fetch-68000-tests.py`, never committed; the
  test programs; MAME and BlastEm through `tools/vm/compare.py --target genesis`); and that TAS's
  write is lost as on the console.

- [ ] **Step 6: Commit**: `git commit -m "Show the Mega Drive in the debugger: the 68000's panels, a VDP view with its planes, sprites and tiles, and the pad"`

## Phase F: the references

### Task 26: BlastEm in the tools image, and comparing with MAME and BlastEm

**Files:**
- Modify: `tools/docker/Dockerfile` (BlastEm 1.0 from source)
- Modify: `tools/vm/compare.py` (`--target genesis`), `tools/vm/test_compare.py`
- Create: `tools/vm/genesis_mame.lua`, `tools/vm/genesis_blastem.txt` (the BlastEm debugger script
  template)
- Modify: `crates/necro-vm/src/genesis/timing.rs` (the measured `ESTIMATE`s)
- Modify: `crates/necro-vm/src/bin/necro-vm.rs` (a `--target genesis` run mode that prints the
  instruction trace and dumps memories, like the PSX mode `compare.py` already uses)

- [ ] **Step 1: BlastEm in the image.** In `tools/docker/Dockerfile`, a build stage that checks out
  BlastEm's source at its `v1.0.0` tag (its upstream is a Mercurial repository at
  `https://www.retrodev.com/repos/blastem`; use `hg clone -r v1.0.0`, adding `mercurial` to that
  stage's packages, or the release tarball from the same site if one is published for 1.0.0),
  installs its build dependencies (SDL2, GLEW, zlib development packages), builds it with its
  Makefile (`make blastem` with the options its README gives for a headless-capable build), and
  copies the `blastem` binary and its data files to `/opt/blastem` in the final image; add
  `/opt/blastem` to `PATH`. Keep BlastEm's licence (GPLv3) file next to the binary. Build the
  image on the build box (`docker build -t necro-tools tools/docker`) and check
  `docker run --rm necro-tools blastem -v` prints 1.0.

- [ ] **Step 2: Find out how to drive it.** In the image, run BlastEm 1.0 on
  `examples/genesis/sprites.s`'s ROM with `-b 3 -d` and a piped debugger script, and find the
  commands that (a) run 3 frames, (b) print the 68000's registers, (c) `save` work RAM, VRAM,
  CRAM and VSRAM to files, (d) trace instructions (or, if there is no trace, step and print the
  PC in a loop). Write what works into `tools/vm/genesis_blastem.txt` as a template with
  `{frames}` and `{out}` placeholders, and a comment block at its top saying which BlastEm
  commands each line relies on. If a capability is missing in 1.0, note it there and in the
  task's commit message, and compare only what is available.

- [ ] **Step 3: `compare.py --target genesis`.** Following the PSX mode's structure:
  - assemble with `necro -t genesis`;
  - run `necro-vm --target genesis ROM --frames N --trace pcs.txt --dump DIR` (Step 4 adds the
    mode);
  - run MAME's `genesis` driver with `-debug` disabled and `tools/vm/genesis_mame.lua`, which
    traces the PC per instruction for N frames and dumps work RAM (`maincpu` program space
    `FF0000-FFFFFF`), VRAM, CRAM and VSRAM (through the VDP device's memory regions; find their
    names with `manager.machine.devices` in a first run and write them into the script);
  - run BlastEm with the script of Step 2;
  - compare the instruction traces (loops folded as for the PSX), work RAM, VRAM, CRAM, VSRAM;
    report cycle drift; fail on a difference not excused in `KNOWN_MAME_DIFFERENCES` or
    `KNOWN_BLASTEM_DIFFERENCES` (same structure as the PSX's: file, ranges, count, why);
  - `--picture`: also take MAME's snapshot with `tools/emulator/snap.py`'s method and compare it
    with necro-vm's frame buffer converted with the same colour levels as `md-view.js`; report the
    number of differing pixels and write both PNGs and a difference image to the output
    directory.

  `tools/vm/test_compare.py` gains tests for the pure functions added (loop folding is shared;
  the genesis trace parsers and the dump readers get one test each on small inputs).

- [ ] **Step 4: necro-vm's genesis mode.** In `src/bin/necro-vm.rs`, `--target genesis` runs a
  ROM for `--frames N`, writes each retired instruction's address to `--trace FILE` (one hex
  address a line) and the memories to `--dump DIR` (`ram.bin`, `vram.bin`, `cram.bin`,
  `vsram.bin`, `frame.bin`). Add a test in `crates/necro-vm/tests/cli.rs` like the PSX one.

- [ ] **Step 5: Run the comparison** on the build box (sync the tree to `~/necro-build-md` as in
  "Global constraints") for every `tests/vm/genesis/*.s` and every `examples/genesis/*.s`:

  `python3 tools/vm/compare.py --target genesis --necro target/release/necro --vm target/release/necro-vm --picture tests/vm/genesis/cpu.s`

  Fix the machine where it is wrong. Where MAME is wrong (BlastEm and our machine agree, and
  the behaviour is documented), add a `KNOWN_MAME_DIFFERENCES` entry with the reference. Where
  BlastEm and MAME disagree on VDP timing, follow BlastEm (the spec's rule) and record it.

- [ ] **Step 6: Settle the estimates.** With `vdp_fifo.s`, `vdp_dma.s`, `exceptions.s` and a new
  `tests/vm/genesis/refresh.s` (a timed loop of ROM and RAM reads measured with the HV counter
  over many lines), compare the measured values stored in RAM between our machine and BlastEm,
  and set `RESET_IDLE`, `REFRESH_EVERY`, `REFRESH_CLOCKS`, the IACK cycle's extra clocks,
  `VINT_PIXEL`, `HINT_PIXEL`, `LINE_START_PIXEL` and the external slots' positions so they agree.
  Keep the `ESTIMATE` comments, now saying "measured against BlastEm 1.0 with <program>". Add the
  measured values as exact checks to the test programs, so a later change that moves them fails.

- [ ] **Step 7: Run** everything: `cargo test -p necro-vm`, the release tests,
  `node tools/web/run_tests.mjs`, and on the build box the vectors and the comparison of every
  program and example. Expected: all pass.

- [ ] **Step 8: Commit**: `git commit -m "Compare the Mega Drive machine with MAME and BlastEm, and settle its estimated timings against BlastEm"`

### Task 27: Final checks

- [ ] **Step 1:** `git merge master`; resolve conflicts keeping both sides; run
  `cargo test --workspace`, `cargo test -p necro-vm --release`, `cargo clippy -p necro-vm -- -D warnings`
  (fix what the new code raises), `node tools/web/run_tests.mjs`, `node tools/docs/build.mjs`
  (nothing should change unless Task 15 fixed the docs).
- [ ] **Step 2:** Check every requirement of the spec against what was built (its sections:
  Scope, Framework, Clock, The 68000, System, The VDP, Lanes, Breakpoints, Snapshots, WASM API,
  Playground, Testing). List anything missing; build it or ask the user.
- [ ] **Step 3:** Check the PlayStation debugger still works in the playground (`steer.s`: Debug,
  run, pad, rewind), since Tasks 1-5 changed its shared parts.
- [ ] **Step 4: Commit** anything left, and report to the user: what was built, what is estimated
  and how it was settled, and the known gaps (the Z80 and sound, PAL, interlace mode 2, mid-line
  changes). Push only if the user asks.
