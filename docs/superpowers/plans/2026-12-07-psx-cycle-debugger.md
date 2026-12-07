# PlayStation cycle debugger: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development
> (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** a debugger in the web playground that runs PlayStation programs one CPU cycle at a time,
shows every pipeline stage, stall, bus owner, DMA transfer, interrupt and GPU, SPU and MDEC command,
and can step forwards and backwards, without a BIOS or through PCSX-Redux's OpenBIOS.

**Architecture:** a new Rust crate, `crates/necro-vm`, holds a machine-independent framework (exact
save and restore, typed trace events, a timeline of snapshots that makes any cycle reachable) and the
PlayStation machine, whose components tick once per CPU cycle in a fixed order. `crates/necro-wasm`
exports a `Debugger` class over it, and `web/debugger.js` draws layout B in the playground.
OpenBIOS is built from source in the Docker image. MAME is the reference for results, and for timing
as far as it goes.

**Tech stack:** Rust 2021 with no new dependencies, wasm-bindgen 0.2.127, plain JS (ES modules) in
the playground, Python 3 for the MAME tools, and Docker (`necro-tools`) for MAME and the MIPS cross
compiler.

**Spec:** `docs/superpowers/specs/2026-12-07-psx-cycle-debugger-design.md`. Read it before starting
any task.

## Global constraints

- One CPU cycle is 1/33,868,800 s. Every component ticks once per CPU cycle, and results must be
  exact.
- Every timing constant that psx-spx doesn't pin down lives in `crates/necro-vm/src/psx/timing.rs`
  and is marked `ESTIMATE` in a comment.
- Save and restore must be exact: restoring a snapshot and running on gives byte-identical state.
- Nothing depends on the wall clock or randomness.
- No Sony BIOS, keys or third-party test ROMs. The only BIOS is OpenBIOS from
  `https://github.com/pcsx-redux/nugget` at commit `200ed60e1905d72ff0f49e95772689be0b2ba0e9`, MIT
  licensed. Its licence is shipped next to the binary.
- Snapshots are taken every 100,000 cycles, with a full keyframe every 16th; the default budget is
  256 MB, with 4 KB memory pages.
- `necro-vm` must not depend on the assembler, except as a dev-dependency for tests.
- Commit messages are high level and readable by a human, with no co-author trailer. Never commit
  `media/`. Push only when the user asks.
- Code style follows the repo: `//!` module docs that explain the hardware, `///` on public items,
  tests in `#[cfg(test)] mod tests` at the bottom of the file, and lines up to about 120 columns.
- Local commands (Windows): `cargo test -p necro-vm`; `node tools/web/run_tests.mjs`.
  - Build box: `ssh roberto@192.168.173.111`, at `~/necro-build`.
  - Sync the tree to the build box with:
    `tar cf - --exclude=target --exclude=.git --exclude=node_modules --exclude=media --exclude=web/pkg . | ssh roberto@192.168.173.111 "cd ~/necro-build && tar xf - && find . -name '*.sh' -exec sed -i 's/\r$//' {} +"`
  - Docker on the build box:
    `docker run --rm --shm-size=1g -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools ...`

## Deviations from the spec, decided while planning

1. A run records no trace events. `events()` always replays the range it is asked for from the
   nearest snapshot (at most 100,000 cycles of extra work) and caches the last window. That is the
   spec's "older ranges are replayed" applied to every range; the ring buffer would only have saved
   that replay.
2. The playground editor has no gutter, so breakpoints are toggled with F9 on the caret's line,
   tinted in the editor and listed in the right column.
3. A search result and a breakpoint leave the cursor just after the event (`cycle + 1`), so the
   panels show its effect.

Task 23 updates the spec with these three points.

## File structure

```
crates/necro-vm/
  Cargo.toml
  src/lib.rs                 Machine trait, Stop, FNV hash, module list
  src/component.rs           Writer, Reader, Component (save/restore)
  src/mem.rs                 PagedMem: memory in 4 KB pages with dirty bits
  src/trace.rs               Lane, Run, Point, Trace, merge()
  src/timeline.rs            Timeline: snapshots, thinning, seek, steps, replay, find, input log
  src/json.rs                tiny JSON writer (no serde)
  src/psx/mod.rs             Psx: wiring, tick order, side-load, kernel calls, watchdog, Machine impl
  src/psx/breakpoint.rs      Breakpoint and its matching
  src/psx/state.rs           Psx::state_json()
  src/psx/session.rs         Session: what the WASM Debugger calls, answering in JSON
  src/psx/timing.rs          every access time and stall length (ESTIMATEs marked)
  src/psx/exe.rs             PS-X EXE header
  src/psx/symbols.rs         address -> name, from `nm` output
  src/psx/bus.rs             System: address decoding, I/O dispatch, open bus, bus owner
  src/psx/memctrl.rs         memory-control registers
  src/psx/irq.rs             I_STAT / I_MASK
  src/psx/video.rs           NTSC dot clock, hblank, vblank
  src/psx/timers.rs          the 3 timers
  src/psx/dma.rs             the 7 DMA channels and the Ports they move words through
  src/psx/gpu.rs             GPU stub
  src/psx/spu.rs             SPU stub
  src/psx/mdec.rs            MDEC stub
  src/psx/cdrom.rs           CD-ROM controller answering "no disc"
  src/psx/pad.rs             SIO0 answering "no controller"
  src/psx/cpu/mod.rs         Cpu: the 5-stage pipeline, stalls, delay slots, interrupts
  src/psx/cpu/decode.rs      Instr fields, disasm()
  src/psx/cpu/execute.rs     ALU stage, branch resolution, MEM stage
  src/psx/cpu/cop0.rs        Cop0, Exc
  src/psx/cpu/icache.rs      4 KB instruction cache
  src/psx/cpu/wbuf.rs        4-entry write buffer
  src/bin/necro-vm.rs        command line: instruction traces for compare.py
  tests/common/mod.rs        assemble() and run_until_result() for the integration tests
  tests/psx_programs.rs      runs tests/vm/psx/*.s
  tests/psx_examples.rs      runs examples/psx/*.s for 2 frames
  tests/psx_snapshots.rs     seek/hash and step-back checks on a real program
  tests/openbios.rs          OpenBIOS boot (release builds only)
  tests/cli.rs               the necro-vm command
tests/vm/psx/check.inc, cpu.s, exceptions.s, irq_timers.s, dma.s
tools/vm/compare.py          necro-vm against MAME
tools/vm/test_compare.py     its parsing and loop folding
tools/bios/build-openbios.sh OpenBIOS from source into build/bios
tools/docker/Dockerfile      + mipsel cross compiler, make, git
tools/emulator/run_tests.py  + `; BIOS openbios|both`
tests/emulator/psx/cpu_test.s + `; BIOS both`
crates/necro-wasm/src/debugger.rs   Debugger class
crates/necro-wasm/src/lib.rs        + mod debugger
crates/necro-wasm/Cargo.toml        + necro-vm
web/debugger.js              the debugger view (layout B)
web/index.html               Debug button, panels, styles, import
tools/build-web.sh           copies build/bios into web/bios
tools/web/tests/debugger.test.mjs
.gitignore                   + web/bios/
README.md                    "Debugger" section
```

---

## Phase A: the framework

### Task 1: crate, exact save and restore, paged memory

**Files:**
- Create: `crates/necro-vm/Cargo.toml`, `crates/necro-vm/src/lib.rs`,
  `crates/necro-vm/src/component.rs`, `crates/necro-vm/src/mem.rs`
- Modify: `Cargo.toml` (workspace members)

**Interfaces:**
- Produces:
  - `Writer { pub buf: Vec<u8> }` with `new`, `u8`, `bool`, `u16`, `u32`, `u64`, `bytes(&[u8])`, `opt_u32(Option<u32>)`
  - `Reader::new(&[u8])` with `u8`, `bool`, `u16`, `u32`, `u64`, `bytes() -> &[u8]`, `opt_u32() -> Option<u32>`, `done() -> bool`
  - `trait Component { fn save(&self, w: &mut Writer); fn restore(&mut self, r: &mut Reader); }`
  - `PagedMem` with:
    - `new(len)`, `len`, `pages`, `bytes() -> &[u8]`
    - `read8/16/32(usize)`, `write8/16/32(usize, v)`, `write_slice(usize, &[u8])`
    - `dirty_pages() -> Vec<usize>`, `page(i) -> &[u8]`, `set_page(i, &[u8])`, `clear_dirty()`
  - `pub const PAGE: usize = 4096`

- [ ] **Step 1: Add the crate to the workspace**

`Cargo.toml`, members list:

```toml
members = [
    "crates/necroassembler",
    "crates/necro-cli",
    "crates/necro-py",
    "crates/necro-wasm",
    "crates/necro-vm",
]
```

`crates/necro-vm/Cargo.toml`:

```toml
[package]
name = "necro-vm"
description = "Cycle-level machines for debugging the programs necroassembler builds"
version.workspace = true
edition.workspace = true
license.workspace = true
repository.workspace = true
authors.workspace = true
publish = false

[dependencies]

[dev-dependencies]
necroassembler = { path = "../necroassembler" }
```

`crates/necro-vm/src/lib.rs`:

```rust
//! Cycle-level machines for debugging the programs necroassembler builds. Every component ticks
//! once per CPU cycle and reports what it does as trace events; a timeline keeps snapshots so any
//! cycle can be revisited, backwards included. The PlayStation is the first machine.

pub mod component;
pub mod mem;

pub use component::{Component, Reader, Writer};
pub use mem::PagedMem;
```

- [ ] **Step 2: Write the failing tests**

At the bottom of `crates/necro-vm/src/component.rs` (the file holds only this module for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_come_back_in_order() {
        let mut w = Writer::new();
        w.u8(7);
        w.bool(true);
        w.u16(0xBEEF);
        w.u32(0xDEAD_BEEF);
        w.u64(1 << 40);
        w.bytes(b"abc");
        w.opt_u32(None);
        w.opt_u32(Some(5));
        let mut r = Reader::new(&w.buf);
        assert_eq!(r.u8(), 7);
        assert!(r.bool());
        assert_eq!(r.u16(), 0xBEEF);
        assert_eq!(r.u32(), 0xDEAD_BEEF);
        assert_eq!(r.u64(), 1 << 40);
        assert_eq!(r.bytes(), b"abc");
        assert_eq!(r.opt_u32(), None);
        assert_eq!(r.opt_u32(), Some(5));
        assert!(r.done());
    }
}
```

At the bottom of `crates/necro-vm/src/mem.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_mark_their_page_dirty() {
        let mut m = PagedMem::new(3 * PAGE);
        m.write32(PAGE + 8, 0x1122_3344);
        assert_eq!(m.read32(PAGE + 8), 0x1122_3344);
        assert_eq!(m.read16(PAGE + 10), 0x1122);
        assert_eq!(m.read8(PAGE + 8), 0x44);
        assert_eq!(m.dirty_pages(), vec![1]);
        m.clear_dirty();
        assert!(m.dirty_pages().is_empty());
    }

    #[test]
    fn set_page_restores_without_dirtying() {
        let mut m = PagedMem::new(2 * PAGE);
        m.set_page(1, &vec![9u8; PAGE]);
        assert_eq!(m.read8(PAGE + 100), 9);
        assert!(m.dirty_pages().is_empty());
    }

    #[test]
    fn a_short_memory_has_one_short_page() {
        let mut m = PagedMem::new(1024);
        assert_eq!(m.pages(), 1);
        assert_eq!(m.page(0).len(), 1024);
        m.write_slice(1000, &[1, 2, 3]);
        assert_eq!(m.dirty_pages(), vec![0]);
    }
}
```

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p necro-vm`
Expected: compile errors, because `Writer` and `PagedMem` don't exist yet.

- [ ] **Step 4: Implement**

`crates/necro-vm/src/component.rs` (above the tests):

```rust
//! Exact save and restore of a component's state: after `restore`, the next ticks are
//! byte-for-byte what they would have been. Values are little-endian, in the order written.

/// Collects a component's state.
#[derive(Default)]
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    pub fn bool(&mut self, v: bool) {
        self.buf.push(v as u8);
    }
    pub fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    /// A length (u32) and the bytes.
    pub fn bytes(&mut self, v: &[u8]) {
        self.u32(v.len() as u32);
        self.buf.extend_from_slice(v);
    }
    pub fn opt_u32(&mut self, v: Option<u32>) {
        self.bool(v.is_some());
        self.u32(v.unwrap_or(0));
    }
}

/// Reads back what a [`Writer`] collected, in the same order.
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> &'a [u8] {
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        s
    }
    pub fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }
    pub fn bool(&mut self) -> bool {
        self.u8() != 0
    }
    pub fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take(2).try_into().unwrap())
    }
    pub fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    pub fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take(8).try_into().unwrap())
    }
    pub fn bytes(&mut self) -> &'a [u8] {
        let n = self.u32() as usize;
        self.take(n)
    }
    pub fn opt_u32(&mut self) -> Option<u32> {
        let some = self.bool();
        let v = self.u32();
        some.then_some(v)
    }
    /// True when everything was read.
    pub fn done(&self) -> bool {
        self.pos == self.buf.len()
    }
}

/// A part of a machine whose state can be saved and restored exactly. Memories are not saved
/// here: the timeline keeps them as pages (see [`crate::PagedMem`]).
pub trait Component {
    fn save(&self, w: &mut Writer);
    fn restore(&mut self, r: &mut Reader);
}
```

`crates/necro-vm/src/mem.rs` (above the tests):

```rust
//! Memory kept in 4 KB pages with a dirty bit each, so a snapshot only stores the pages written
//! since the previous one. Little-endian; callers mask addresses into range.

pub const PAGE: usize = 4096;

#[derive(Clone)]
pub struct PagedMem {
    data: Vec<u8>,
    dirty: Vec<bool>,
}

impl PagedMem {
    pub fn new(len: usize) -> Self {
        PagedMem { data: vec![0; len], dirty: vec![false; len.div_ceil(PAGE)] }
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn pages(&self) -> usize {
        self.dirty.len()
    }
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
    pub fn read8(&self, a: usize) -> u8 {
        self.data[a]
    }
    pub fn read16(&self, a: usize) -> u16 {
        u16::from_le_bytes([self.data[a], self.data[a + 1]])
    }
    pub fn read32(&self, a: usize) -> u32 {
        u32::from_le_bytes(self.data[a..a + 4].try_into().unwrap())
    }
    pub fn write8(&mut self, a: usize, v: u8) {
        self.data[a] = v;
        self.dirty[a / PAGE] = true;
    }
    pub fn write16(&mut self, a: usize, v: u16) {
        self.write_slice(a, &v.to_le_bytes());
    }
    pub fn write32(&mut self, a: usize, v: u32) {
        self.write_slice(a, &v.to_le_bytes());
    }
    pub fn write_slice(&mut self, a: usize, v: &[u8]) {
        if v.is_empty() {
            return;
        }
        self.data[a..a + v.len()].copy_from_slice(v);
        for p in a / PAGE..=(a + v.len() - 1) / PAGE {
            self.dirty[p] = true;
        }
    }
    pub fn dirty_pages(&self) -> Vec<usize> {
        (0..self.dirty.len()).filter(|&p| self.dirty[p]).collect()
    }
    pub fn page(&self, i: usize) -> &[u8] {
        &self.data[i * PAGE..((i + 1) * PAGE).min(self.data.len())]
    }
    /// Puts a page back from a snapshot; it is not marked dirty.
    pub fn set_page(&mut self, i: usize, v: &[u8]) {
        let end = ((i + 1) * PAGE).min(self.data.len());
        self.data[i * PAGE..end].copy_from_slice(&v[..end - i * PAGE]);
    }
    pub fn clear_dirty(&mut self) {
        self.dirty.iter_mut().for_each(|d| *d = false);
    }
}
```

- [ ] **Step 5: Run the tests**

Run: `cargo test -p necro-vm`
Expected: 4 passed.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml crates/necro-vm
git commit -m "Start necro-vm, the cycle-level machines behind the debugger: exact save and restore, and memory in pages"
```

### Task 2: trace events

**Files:**
- Create: `crates/necro-vm/src/trace.rs`
- Modify: `crates/necro-vm/src/lib.rs` (add `pub mod trace;` and
  `pub use trace::{merge, Lane, Point, Run, Trace};`)

**Interfaces:**
- Produces:
  - `enum Lane { If, Rd, Alu, Mem, Wb, Stall, Bus, Dma(u8), Irq, Timer(u8), Gpu, Spu, Mdec, Cd, Pad, Bios }` with `name() -> String`, `parse(&str) -> Option<Lane>` and `all() -> Vec<Lane>`
  - `Run { lane, from, to, kind: &'static str, text: String, key: u64 }`, where `to` is inclusive
  - `Point { lane, cycle, kind: &'static str, text: String }`
  - `Trace`:
    - fields `pub enabled`, `pub runs: Vec<Run>`, `pub points: Vec<Point>`
    - `Trace::default()` is off; `Trace::on()`
    - `span(lane, cycle, kind, key, || text)`, `point(lane, cycle, kind, || text)`
  - `merge(runs: &[Run], from: u64, to: u64, width: u32) -> Vec<Run>`

- [ ] **Step 1: Write the failing tests** (bottom of `trace.rs`)

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_with_the_same_key_grows() {
        let mut t = Trace::on();
        for c in 10..15 {
            t.span(Lane::Stall, c, "stall", 3, || "bus owned by DMA".into());
        }
        t.span(Lane::Stall, 15, "stall", 4, || "load".into());
        t.span(Lane::Stall, 17, "stall", 4, || "load".into()); // a gap: a new run
        assert_eq!(t.runs.len(), 3);
        assert_eq!((t.runs[0].from, t.runs[0].to), (10, 14));
        assert_eq!(t.runs[0].text, "bus owned by DMA");
        assert_eq!((t.runs[2].from, t.runs[2].to), (17, 17));
    }

    #[test]
    fn lanes_do_not_mix() {
        let mut t = Trace::on();
        t.span(Lane::If, 1, "instr", 1, || "a".into());
        t.span(Lane::Rd, 2, "instr", 1, || "b".into());
        t.span(Lane::If, 2, "instr", 1, || "a".into());
        assert_eq!(t.runs.len(), 2);
        assert_eq!(t.runs[0].to, 2);
    }

    #[test]
    fn an_off_trace_never_builds_text() {
        let mut t = Trace::default();
        t.span(Lane::Bus, 1, "dma", 0, || panic!("text built"));
        t.point(Lane::Irq, 1, "irq", || panic!("text built"));
        assert!(t.runs.is_empty() && t.points.is_empty());
    }

    #[test]
    fn lane_names_round_trip() {
        for l in Lane::all() {
            assert_eq!(Lane::parse(&l.name()), Some(l));
        }
        assert_eq!(Lane::Dma(2).name(), "DMA2");
    }

    #[test]
    fn merging_joins_runs_narrower_than_a_pixel() {
        let mut runs = vec![];
        for k in 0..100u64 {
            runs.push(Run { lane: Lane::Gpu, from: k * 10, to: k * 10 + 1, kind: "gp0", text: "x".into(), key: k });
        }
        runs.push(Run { lane: Lane::Gpu, from: 2000, to: 5000, kind: "long", text: "long".into(), key: 0 });
        // 10,000 cycles on 100 pixels: a pixel is 100 cycles
        let m = merge(&runs, 0, 9_999, 100);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].from, m[0].to, m[0].kind), (0, 991, "many"));
        assert_eq!(m[0].text, "100 events");
        assert_eq!(m[1].kind, "long");
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm trace`
Expected: compile errors, because `Trace` doesn't exist yet.

- [ ] **Step 3: Implement** (top of `trace.rs`)

```rust
//! What a machine did, cycle by cycle: runs (a span of cycles in one lane, e.g. a stall and its
//! cause) and points (one event, e.g. an interrupt raised). Runs with the same key in consecutive
//! cycles grow instead of repeating. When a trace is off, recording costs one branch and the text
//! is never built.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lane {
    If,
    Rd,
    Alu,
    Mem,
    Wb,
    Stall,
    Bus,
    Dma(u8),
    Irq,
    Timer(u8),
    Gpu,
    Spu,
    Mdec,
    Cd,
    Pad,
    Bios,
}

impl Lane {
    pub fn name(&self) -> String {
        match self {
            Lane::If => "IF".into(),
            Lane::Rd => "RD".into(),
            Lane::Alu => "ALU".into(),
            Lane::Mem => "MEM".into(),
            Lane::Wb => "WB".into(),
            Lane::Stall => "stall".into(),
            Lane::Bus => "bus".into(),
            Lane::Dma(n) => format!("DMA{n}"),
            Lane::Irq => "IRQ".into(),
            Lane::Timer(n) => format!("timer{n}"),
            Lane::Gpu => "GPU".into(),
            Lane::Spu => "SPU".into(),
            Lane::Mdec => "MDEC".into(),
            Lane::Cd => "CD".into(),
            Lane::Pad => "pad".into(),
            Lane::Bios => "BIOS".into(),
        }
    }
    pub fn parse(s: &str) -> Option<Lane> {
        Lane::all().into_iter().find(|l| l.name() == s)
    }
    /// Every lane, in display order.
    pub fn all() -> Vec<Lane> {
        let mut v = vec![Lane::If, Lane::Rd, Lane::Alu, Lane::Mem, Lane::Wb, Lane::Stall, Lane::Bus];
        v.extend((0..7).map(Lane::Dma));
        v.push(Lane::Irq);
        v.extend((0..3).map(Lane::Timer));
        v.extend([Lane::Gpu, Lane::Spu, Lane::Mdec, Lane::Cd, Lane::Pad, Lane::Bios]);
        v
    }
}

/// Cycles `from..=to` in one lane.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub lane: Lane,
    pub from: u64,
    pub to: u64,
    pub kind: &'static str,
    pub text: String,
    pub key: u64,
}

/// One event.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub lane: Lane,
    pub cycle: u64,
    pub kind: &'static str,
    pub text: String,
}

#[derive(Clone, Default)]
pub struct Trace {
    pub enabled: bool,
    pub runs: Vec<Run>,
    pub points: Vec<Point>,
    open: HashMap<Lane, usize>,
}

impl Trace {
    pub fn on() -> Self {
        Trace { enabled: true, ..Default::default() }
    }

    /// Records that `lane` is doing `kind` (identified by `key`) at `cycle`.
    #[inline]
    pub fn span(&mut self, lane: Lane, cycle: u64, kind: &'static str, key: u64, text: impl FnOnce() -> String) {
        if !self.enabled {
            return;
        }
        if let Some(&i) = self.open.get(&lane) {
            let r = &mut self.runs[i];
            if r.key == key && r.kind == kind && r.to + 1 == cycle {
                r.to = cycle;
                return;
            }
        }
        self.runs.push(Run { lane, from: cycle, to: cycle, kind, text: text(), key });
        self.open.insert(lane, self.runs.len() - 1);
    }

    #[inline]
    pub fn point(&mut self, lane: Lane, cycle: u64, kind: &'static str, text: impl FnOnce() -> String) {
        if self.enabled {
            self.points.push(Point { lane, cycle, kind, text: text() });
        }
    }
}

/// Runs to draw `from..=to` on `width` pixels: in each lane, runs narrower than a pixel that
/// follow each other closely become one run of kind "many", so a zoomed-out view stays small.
pub fn merge(runs: &[Run], from: u64, to: u64, width: u32) -> Vec<Run> {
    let pixel = ((to - from + 1) / width.max(1) as u64).max(1);
    let mut lanes: Vec<Lane> = runs.iter().map(|r| r.lane).collect();
    lanes.sort();
    lanes.dedup();
    let mut out = vec![];
    for lane in lanes {
        let mut group: Option<(Run, u32)> = None;
        for r in runs.iter().filter(|r| r.lane == lane && r.to >= from && r.from <= to) {
            let narrow = r.to - r.from + 1 < pixel;
            match (&mut group, narrow) {
                (Some((g, n)), true) if r.from <= g.to + pixel => {
                    g.to = r.to;
                    *n += 1;
                }
                _ => {
                    if let Some(g) = group.take() {
                        out.push(finish(g));
                    }
                    if narrow {
                        group = Some((r.clone(), 1));
                    } else {
                        out.push(r.clone());
                    }
                }
            }
        }
        if let Some(g) = group {
            out.push(finish(g));
        }
    }
    out
}

fn finish((mut r, n): (Run, u32)) -> Run {
    if n > 1 {
        r.kind = "many";
        r.text = format!("{n} events");
    }
    r
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm trace`
Expected: 5 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Record what a machine does as runs and events per lane, merged to fit the screen"
```

### Task 3: the Machine trait and the timeline

**Files:**
- Create: `crates/necro-vm/src/timeline.rs`
- Modify: `crates/necro-vm/src/lib.rs`

**Interfaces:**
- Consumes: `Writer`, `Reader`, `PagedMem`, `Trace`, `Lane` (Tasks 1–2).
- Produces:
  - In `lib.rs`:
    - `Stop::{Breakpoint(String), Error(String)}`
    - `trait Machine { cycle, tick, retired, take_stop, halted, save, restore, memories, memories_mut, input, state_hash }`
    - `fnv64`, `FNV_START`
  - In `timeline.rs`, `Timeline<M: Machine>`:
    - `new(m)`, `pub m`, `pub every`, `pub budget`
    - `cycle()`, `frontier()`, `snapshots()`
    - `run(max) -> Option<Stop>`, `seek(cycle)`, `step_instr() -> u64`, `step_back_instr() -> u64`
    - `events(from, to) -> &Trace` (replayed, cursor unchanged)
    - `find(from, forward, &dyn Fn(&str, &str) -> bool) -> Option<u64>`
    - `set_input(port, value)`

- [ ] **Step 1: Add the trait to `lib.rs`**

```rust
//! Cycle-level machines for debugging the programs necroassembler builds. Every component ticks
//! once per CPU cycle and reports what it does as trace events; a timeline keeps snapshots so any
//! cycle can be revisited, backwards included. The PlayStation is the first machine.

pub mod component;
pub mod mem;
pub mod timeline;
pub mod trace;

pub use component::{Component, Reader, Writer};
pub use mem::PagedMem;
pub use timeline::Timeline;
pub use trace::{merge, Lane, Point, Run, Trace};

/// Why a run stopped before its cycle limit.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    Breakpoint(String),
    /// The machine can't go on (e.g. an instruction not emulated yet); it stays halted.
    Error(String),
}

/// A machine the timeline can run, snapshot and restore. It must be deterministic: its state
/// after N cycles depends only on its start and the inputs it was given.
pub trait Machine {
    /// Cycles run so far.
    fn cycle(&self) -> u64;
    /// Runs one cycle. Does nothing once halted.
    fn tick(&mut self, trace: &mut Trace);
    /// The address of the instruction that finished in the last cycle, if one did.
    fn retired(&self) -> Option<u32>;
    /// A breakpoint or error raised by the last cycle; taking it clears it.
    fn take_stop(&mut self) -> Option<Stop>;
    /// Why the machine stopped for good, if it did.
    fn halted(&self) -> Option<String>;
    /// Everything but the memories.
    fn save(&self, w: &mut Writer);
    fn restore(&mut self, r: &mut Reader);
    /// The memories, always in the same order.
    fn memories(&self) -> Vec<&PagedMem>;
    fn memories_mut(&mut self) -> Vec<&mut PagedMem>;
    /// An input change (a controller's buttons); nothing by default.
    fn input(&mut self, _port: u32, _value: u32) {}
    fn state_hash(&self) -> u64 {
        let mut w = Writer::new();
        self.save(&mut w);
        let mut h = fnv64(FNV_START, &w.buf);
        for m in self.memories() {
            h = fnv64(h, m.bytes());
        }
        h
    }
}

pub const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a, 64 bits.
pub fn fnv64(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
```

- [ ] **Step 2: Write the failing tests** (bottom of `timeline.rs`, with a toy machine)

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Lane, PagedMem, Reader, Writer};

    /// Writes a pseudo-random word every cycle; "retires" an instruction every third cycle.
    struct Toy {
        cycle: u64,
        x: u32,
        mem: PagedMem,
        retired: Option<u32>,
        halt_at: u64,
        stop: Option<Stop>,
    }

    impl Toy {
        fn new() -> Toy {
            Toy { cycle: 0, x: 0x1234_5678, mem: PagedMem::new(64 * 1024), retired: None, halt_at: u64::MAX, stop: None }
        }
    }

    impl Machine for Toy {
        fn cycle(&self) -> u64 {
            self.cycle
        }
        fn tick(&mut self, t: &mut Trace) {
            if self.halted().is_some() {
                return;
            }
            self.x ^= self.x << 13;
            self.x ^= self.x >> 17;
            self.x ^= self.x << 5;
            let a = (self.x as usize % (self.mem.len() / 4)) * 4;
            self.mem.write32(a, self.cycle as u32);
            self.retired = (self.cycle % 3 == 0).then_some(self.cycle as u32);
            let c = self.cycle;
            t.point(Lane::Bios, c, "write", || format!("{a:x}"));
            self.cycle += 1;
            if self.cycle == self.halt_at {
                self.stop = Some(Stop::Error("halt".into()));
            }
        }
        fn retired(&self) -> Option<u32> {
            self.retired
        }
        fn take_stop(&mut self) -> Option<Stop> {
            self.stop.take()
        }
        fn halted(&self) -> Option<String> {
            (self.cycle >= self.halt_at).then(|| "halt".to_string())
        }
        fn save(&self, w: &mut Writer) {
            w.u64(self.cycle);
            w.u32(self.x);
            w.opt_u32(self.retired);
        }
        fn restore(&mut self, r: &mut Reader) {
            self.cycle = r.u64();
            self.x = r.u32();
            self.retired = r.opt_u32();
        }
        fn memories(&self) -> Vec<&PagedMem> {
            vec![&self.mem]
        }
        fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
            vec![&mut self.mem]
        }
    }

    fn hash_at(c: u64) -> u64 {
        let mut m = Toy::new();
        let mut t = Trace::default();
        while m.cycle() < c {
            m.tick(&mut t);
        }
        m.state_hash()
    }

    fn timeline() -> Timeline<Toy> {
        let mut t = Timeline::new(Toy::new());
        t.every = 1000;
        t
    }

    #[test]
    fn seeking_back_gives_the_same_state_as_running_forward() {
        let mut t = timeline();
        assert_eq!(t.run(10_500), None);
        t.seek(7_250);
        assert_eq!(t.cycle(), 7_250);
        assert_eq!(t.m.state_hash(), hash_at(7_250));
        t.seek(10_400);
        assert_eq!(t.m.state_hash(), hash_at(10_400));
    }

    #[test]
    fn thinning_keeps_every_cycle_reachable() {
        let mut t = timeline();
        t.budget = 400 * 1024; // a full snapshot of the toy is 64 KB
        t.run(50_000);
        assert!(t.snapshots() < 50, "thinned: {} snapshots", t.snapshots());
        for c in [0, 1, 12_345, 31_000, 49_999] {
            t.seek(c);
            assert_eq!(t.m.state_hash(), hash_at(c), "cycle {c}");
        }
    }

    #[test]
    fn going_past_the_frontier_after_a_seek_still_snapshots_correctly() {
        let mut t = timeline();
        t.run(5_000);
        t.seek(2_500);
        t.run(5_000); // to 7,500: snapshots after 5,000 follow a restore
        t.seek(6_100);
        assert_eq!(t.m.state_hash(), hash_at(6_100));
    }

    #[test]
    fn steps_by_instruction() {
        let mut t = timeline();
        t.run(1000);
        // instructions finish on reaching cycles 1, 4, 7, ... 997, 1000
        assert_eq!(t.step_back_instr(), 997);
        assert_eq!(t.step_back_instr(), 994);
        assert_eq!(t.step_instr(), 997);
        t.seek(1001); // snapshot boundary at 1000: the previous one is in the window before
        assert_eq!(t.step_back_instr(), 1000);
    }

    #[test]
    fn events_are_replayed_without_moving_the_cursor() {
        let mut t = timeline();
        t.run(3000);
        let e = t.events(500, 600).clone();
        assert_eq!(e.points.len(), 100);
        assert_eq!(e.points[0].cycle, 500);
        assert_eq!(t.cycle(), 3000);
    }

    #[test]
    fn find_goes_both_ways() {
        let mut t = timeline();
        t.run(3000);
        let text = t.events(250, 251).points[0].text.clone();
        let q = text.clone();
        assert_eq!(t.find(100, true, &|k, s| k == "write" && s == q), Some(251));
        assert_eq!(t.find(2000, false, &|k, s| k == "write" && s == text), Some(251));
    }

    #[test]
    fn a_halted_machine_stops_the_run() {
        let mut m = Toy::new();
        m.halt_at = 5000;
        let mut t = Timeline::new(m);
        t.every = 1000;
        assert_eq!(t.run(10_000), Some(Stop::Error("halt".into())));
        assert_eq!(t.cycle(), 5000);
        assert_eq!(t.run(10), Some(Stop::Error("halt".into())));
        t.seek(4000); // before the halt: running again works
        assert_eq!(t.run(10), None);
    }
}
```

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p necro-vm timeline`
Expected: compile errors, because `Timeline` doesn't exist yet.

- [ ] **Step 4: Implement** (top of `timeline.rs`)

```rust
//! The timeline: any cycle of a run can be revisited. A snapshot is taken every `every` cycles;
//! memories are stored as the pages written since the previous snapshot, with a full keyframe
//! every 16th. Going to a cycle restores the nearest snapshot at or before it and runs forward.
//! When the snapshots outgrow the budget, older ones are thinned (every second, then every
//! fourth...), merging their pages into the next, so the start always stays reachable.
//!
//! Runs record no events: `events` replays the range asked for (at most `every` cycles of extra
//! work) and caches it.

use crate::{Machine, Reader, Stop, Trace, Writer};

const KEYFRAME_EVERY: u32 = 16;
/// How far `find` looks past the furthest cycle reached, in snapshot intervals.
const FIND_AHEAD: u64 = 50;

pub struct Snapshot {
    pub cycle: u64,
    full: bool,
    state: Vec<u8>,
    /// (memory, page, bytes), sorted by memory and page.
    pages: Vec<(u8, u32, Box<[u8]>)>,
}

impl Snapshot {
    fn size(&self) -> usize {
        self.state.len() + self.pages.iter().map(|p| p.2.len() + 16).sum::<usize>()
    }
}

pub struct Timeline<M: Machine> {
    pub m: M,
    /// Cycles between snapshots.
    pub every: u64,
    /// Bytes the snapshots may use.
    pub budget: usize,
    snaps: Vec<Snapshot>,
    used: usize,
    frontier: u64,
    /// The next snapshot must be full: dirty bits are only relative to a restore.
    next_full: bool,
    since_full: u32,
    inputs: Vec<(u64, u32, u32)>,
    cache: Option<(u64, u64, Trace)>,
}

impl<M: Machine> Timeline<M> {
    pub fn new(m: M) -> Self {
        let mut t = Timeline {
            m,
            every: 100_000,
            budget: 256 << 20,
            snaps: vec![],
            used: 0,
            frontier: 0,
            next_full: true,
            since_full: 0,
            inputs: vec![],
            cache: None,
        };
        t.frontier = t.m.cycle();
        t.snapshot();
        t
    }

    pub fn cycle(&self) -> u64 {
        self.m.cycle()
    }
    /// The furthest cycle reached.
    pub fn frontier(&self) -> u64 {
        self.frontier
    }
    pub fn snapshots(&self) -> usize {
        self.snaps.len()
    }

    fn snapshot(&mut self) {
        let full = self.next_full || self.since_full + 1 >= KEYFRAME_EVERY;
        let mut w = Writer::new();
        self.m.save(&mut w);
        let mut pages = vec![];
        for (i, mem) in self.m.memories().iter().enumerate() {
            let list: Vec<usize> = if full { (0..mem.pages()).collect() } else { mem.dirty_pages() };
            for p in list {
                pages.push((i as u8, p as u32, mem.page(p).to_vec().into_boxed_slice()));
            }
        }
        for mem in self.m.memories_mut() {
            mem.clear_dirty();
        }
        let s = Snapshot { cycle: self.m.cycle(), full, state: w.buf, pages };
        self.used += s.size();
        self.snaps.push(s);
        self.since_full = if full { 0 } else { self.since_full + 1 };
        self.next_full = false;
        if self.used > self.budget {
            self.thin();
        }
    }

    /// Removes every second snapshot, oldest first (keeping the first and the newest), and
    /// starts over when it reaches the end, until the snapshots fit the budget.
    fn thin(&mut self) {
        let mut i = 1;
        while self.used > self.budget && self.snaps.len() > 2 {
            if i >= self.snaps.len() - 1 {
                i = 1;
            }
            self.remove(i);
            i += 1;
        }
    }

    /// Removes snapshot `j`, giving the pages the next one lacks to it.
    fn remove(&mut self, j: usize) {
        let gone = self.snaps.remove(j);
        self.used -= gone.size();
        let next = &mut self.snaps[j];
        self.used -= next.size();
        for page in gone.pages {
            if next.pages.binary_search_by_key(&(page.0, page.1), |p| (p.0, p.1)).is_err() {
                next.pages.push(page);
            }
        }
        next.pages.sort_by_key(|p| (p.0, p.1));
        next.full |= gone.full;
        self.used += next.size();
    }

    fn restore(&mut self, k: usize) {
        self.m.restore(&mut Reader::new(&self.snaps[k].state));
        let mut mems = self.m.memories_mut();
        let mut done: Vec<Vec<bool>> = mems.iter().map(|m| vec![false; m.pages()]).collect();
        let mut j = k;
        loop {
            for (mi, p, data) in &self.snaps[j].pages {
                let (mi, p) = (*mi as usize, *p as usize);
                if !done[mi][p] {
                    mems[mi].set_page(p, data);
                    done[mi][p] = true;
                }
            }
            if self.snaps[j].full || j == 0 {
                break;
            }
            j -= 1;
        }
        for m in mems.iter_mut() {
            m.clear_dirty();
        }
        self.next_full = true;
    }

    /// One cycle, applying the inputs logged for it and taking a snapshot when one is due.
    fn step_with(&mut self, trace: &mut Trace) -> Option<Stop> {
        let c = self.m.cycle();
        for k in 0..self.inputs.len() {
            let (ic, port, v) = self.inputs[k];
            if ic == c {
                self.m.input(port, v);
            }
        }
        self.m.tick(trace);
        let c = self.m.cycle();
        if c > self.frontier {
            self.frontier = c;
            if c % self.every == 0 {
                self.snapshot();
            }
        }
        self.m.take_stop()
    }

    /// Runs up to `max` cycles; stops early at a breakpoint or error.
    pub fn run(&mut self, max: u64) -> Option<Stop> {
        let mut quiet = Trace::default();
        for _ in 0..max {
            if let Some(why) = self.m.halted() {
                return Some(Stop::Error(why));
            }
            if let Some(s) = self.step_with(&mut quiet) {
                return Some(s);
            }
        }
        None
    }

    /// Goes to `target` (breakpoints are ignored on the way). Stops early if the machine halts.
    pub fn seek(&mut self, target: u64) {
        let c = self.m.cycle();
        if target < c || target - c > self.every {
            let k = self.snaps.partition_point(|s| s.cycle <= target).max(1) - 1;
            if !(target >= c && self.snaps[k].cycle <= c) {
                self.restore(k);
            }
        }
        let mut quiet = Trace::default();
        while self.m.cycle() < target && self.m.halted().is_none() {
            self.step_with(&mut quiet);
        }
    }

    /// Runs until an instruction finishes; returns the cycle.
    pub fn step_instr(&mut self) -> u64 {
        let mut quiet = Trace::default();
        for _ in 0..10_000_000 {
            if self.m.halted().is_some() {
                break;
            }
            self.step_with(&mut quiet);
            if self.m.retired().is_some() {
                break;
            }
        }
        self.cycle()
    }

    /// Goes back to the last cycle before this one where an instruction finished.
    pub fn step_back_instr(&mut self) -> u64 {
        let cur = self.cycle();
        let mut end = cur;
        let mut quiet = Trace::default();
        loop {
            let k = self.snaps.partition_point(|s| s.cycle < end).max(1) - 1;
            let start = self.snaps[k].cycle;
            self.seek(start);
            let mut last = None;
            while self.cycle() < end && self.m.halted().is_none() {
                self.step_with(&mut quiet);
                if self.m.retired().is_some() && self.cycle() < cur {
                    last = Some(self.cycle());
                }
            }
            if let Some(c) = last {
                self.seek(c);
                return c;
            }
            if start == 0 {
                self.seek(0);
                return 0;
            }
            end = start;
        }
    }

    /// The events of cycles `from..to`, replayed; the cursor doesn't move.
    pub fn events(&mut self, from: u64, to: u64) -> &Trace {
        let hit = matches!(&self.cache, Some((f, t, _)) if *f == from && *t == to);
        if !hit {
            let cur = self.cycle();
            self.seek(from);
            let mut t = Trace::on();
            while self.cycle() < to && self.m.halted().is_none() {
                self.step_with(&mut t);
            }
            self.seek(cur);
            self.cache = Some((from, to, t));
        }
        &self.cache.as_ref().unwrap().2
    }

    /// The cursor just after the first event (forwards) or the last one (backwards) from `from`
    /// whose kind and text match. Forwards it looks up to 50 snapshot intervals past the
    /// furthest cycle reached.
    pub fn find(&mut self, from: u64, forward: bool, pred: &dyn Fn(&str, &str) -> bool) -> Option<u64> {
        let chunk = self.every;
        let hits = |t: &Trace, a: u64, b: u64| -> Vec<u64> {
            let p = t.points.iter().filter(|p| p.cycle >= a && p.cycle < b && pred(p.kind, &p.text)).map(|p| p.cycle);
            let r = t.runs.iter().filter(|r| r.from >= a && r.from < b && pred(r.kind, &r.text)).map(|r| r.from);
            p.chain(r).collect()
        };
        if forward {
            let limit = self.frontier.max(from) + FIND_AHEAD * chunk;
            let mut a = from;
            while a < limit {
                let b = a + chunk;
                let t = self.events(a, b).clone();
                if let Some(c) = hits(&t, a, b).into_iter().min() {
                    return Some(c + 1);
                }
                if self.m.halted().is_some() && self.frontier < b {
                    return None;
                }
                a = b;
            }
        } else {
            let mut b = from.saturating_sub(1);
            while b > 0 {
                let a = b.saturating_sub(chunk);
                let t = self.events(a, b).clone();
                if let Some(c) = hits(&t, a, b).into_iter().max() {
                    return Some(c + 1);
                }
                b = a;
            }
        }
        None
    }

    /// Changes an input at the cursor. Later snapshots are dropped: the future changed.
    pub fn set_input(&mut self, port: u32, value: u32) {
        let c = self.cycle();
        self.inputs.retain(|&(ic, p, _)| !(ic >= c && p == port));
        self.inputs.push((c, port, value));
        self.inputs.sort_by_key(|i| i.0);
        while self.snaps.len() > 1 && self.snaps.last().unwrap().cycle > c {
            let s = self.snaps.pop().unwrap();
            self.used -= s.size();
        }
        self.frontier = c;
        self.next_full = true;
        self.cache = None;
    }
}
```

In `find` backwards, a point at cycle `p` is found when `p < from - 1`, i.e. strictly before
the event the cursor is just after. That is why the test expects 251 when starting from 2000.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p necro-vm timeline`
Expected: 7 passed. If `steps_by_instruction` fails at the boundary case, check that
`step_back_instr` uses `partition_point(|s| s.cycle < end)`: the window must start strictly
before `end`.

- [ ] **Step 6: Commit**

```bash
git add crates/necro-vm
git commit -m "Keep snapshots of a run so any cycle can be revisited, stepping back by instruction included"
```

## Phase B: the PlayStation around the CPU

Every device below is a plain struct with:
- a `tick`, when it has one
- register `read`/`write` methods that take the offset inside the device's own register block
- a `Component` impl

Task 9 wires them together into `System`. Each task adds its modules to
`crates/necro-vm/src/psx/mod.rs`, which Task 4 creates.

### Task 4: PS-X EXE, symbols, JSON writer, timing table

**Files:**
- Create:
  - `crates/necro-vm/src/psx/mod.rs`, containing `pub mod exe; pub mod symbols; pub mod timing;` for now
  - `crates/necro-vm/src/psx/exe.rs`, `crates/necro-vm/src/psx/symbols.rs`, `crates/necro-vm/src/psx/timing.rs`
  - `crates/necro-vm/src/json.rs`
- Modify: `crates/necro-vm/src/lib.rs` (add `pub mod json; pub mod psx;`)

**Interfaces:**
- Produces:
  - `Exe { pc, gp, load, sp, text: Vec<u8> }`, `parse_exe(&[u8]) -> Result<Exe, String>`
  - `Symbols::parse(&str)`, `Symbols::name_of(u32) -> Option<String>`, `Symbols::is_empty()`
  - `json::{str, obj, arr, hex}`
  - `timing::{RAM_READ, RAM_WRITE, LINE_FILL_NEXT, IO_ACCESS, DMA_WORD, DIVIDE, CD_FIRST, CD_SECOND}`, `timing::mult(u32, bool) -> u32`, `timing::device_access(delay: u32, size: u32) -> u32`

- [ ] **Step 1: Write the failing tests**

`exe.rs` tests:

```rust
#[cfg(test)]
pub mod tests {
    use super::*;

    /// A PS-X EXE with the given entry point, load address and code (also used by later tests).
    pub fn exe_bytes(pc: u32, load: u32, text: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 0x800];
        b[..8].copy_from_slice(b"PS-X EXE");
        let mut put = |o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put(0x10, pc);
        put(0x14, 0x8001_8000);
        put(0x18, load);
        put(0x1C, text.len() as u32);
        put(0x30, 0x801F_FF00);
        put(0x34, 0xF0);
        b.extend_from_slice(text);
        b
    }

    #[test]
    fn reads_the_header() {
        let e = parse_exe(&exe_bytes(0x8001_0000, 0x8001_0000, &[1, 2, 3, 4])).unwrap();
        assert_eq!((e.pc, e.gp, e.load, e.sp), (0x8001_0000, 0x8001_8000, 0x8001_0000, 0x801F_FFF0));
        assert_eq!(e.text, vec![1, 2, 3, 4]);
    }

    #[test]
    fn refuses_other_files() {
        assert!(parse_exe(&[0u8; 0x900]).unwrap_err().contains("PS-X EXE"));
    }
}
```

`symbols.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_offsets_in_any_segment() {
        let s = Symbols::parse("bfc00000 T _reset\n00000500 t handler\n0000a000 D data\nnot a line\n");
        assert_eq!(s.name_of(0xBFC0_0000).as_deref(), Some("_reset"));
        assert_eq!(s.name_of(0xBFC0_001C).as_deref(), Some("_reset+0x1C"));
        assert_eq!(s.name_of(0x8000_0504).as_deref(), Some("handler+0x4"));
        assert_eq!(s.name_of(0x0000_A000), None, "data symbols are skipped");
        assert_eq!(s.name_of(0x10), None);
    }
}
```

`json.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_objects() {
        let o = obj(&[("a", "1".into()), ("b", str("x\"y\n")), ("c", arr(["1".to_string(), "2".into()]))]);
        assert_eq!(o, r#"{"a":1,"b":"x\"y\n","c":[1,2]}"#);
        assert_eq!(hex(0x1F), "\"0000001F\"");
    }
}
```

`timing.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiply_time_grows_with_the_operand() {
        assert_eq!(mult(100, true), 6);
        assert_eq!(mult(-100i32 as u32, true), 6);
        assert_eq!(mult(0x10_0000, true), 13);
        assert_eq!(mult(0x1000, false), 9);
    }

    #[test]
    fn device_access_counts_bus_units() {
        // the BIOS ROM as the BIOS sets it (13243Fh): 8-bit bus, access delay 3
        assert_eq!(device_access(0x0013_243F, 4), 4 * 5);
        assert_eq!(device_access(0x0013_243F | (1 << 12), 4), 2 * 5);
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm`
Expected: compile errors, because the modules don't exist yet.

- [ ] **Step 3: Implement**

`exe.rs`:

```rust
//! PS-X EXE: a 2048-byte header, then the code. The header gives the entry point (10h), $gp
//! (14h), where the code goes (18h) and its size (1Ch), and the stack: base (30h) + size (34h),
//! 0 to keep the loader's.

pub struct Exe {
    pub pc: u32,
    pub gp: u32,
    pub load: u32,
    /// Initial $sp and $fp; 0 when the header leaves them to the loader.
    pub sp: u32,
    pub text: Vec<u8>,
}

pub fn parse_exe(b: &[u8]) -> Result<Exe, String> {
    if b.len() < 0x800 || &b[..8] != b"PS-X EXE" {
        return Err("not a PS-X EXE: it doesn't start with \"PS-X EXE\"".into());
    }
    let w = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let end = (0x800 + w(0x1C) as usize).min(b.len());
    let sp = if w(0x30) != 0 { w(0x30).wrapping_add(w(0x34)) } else { 0 };
    Ok(Exe { pc: w(0x10), gp: w(0x14), load: w(0x18), sp, text: b[0x800..end].to_vec() })
}
```

`symbols.rs`:

```rust
//! Function names for code without source lines (OpenBIOS), from `nm` output: `address type
//! name` (only code symbols, types T/t/W/w, are kept) or `address name`. Addresses are compared
//! physically, so a name is found whichever segment (KUSEG, KSEG0, KSEG1) the code runs from.

#[derive(Default, Clone)]
pub struct Symbols {
    list: Vec<(u32, String)>,
}

fn physical(a: u32) -> u32 {
    a & 0x1FFF_FFFF
}

impl Symbols {
    pub fn parse(text: &str) -> Symbols {
        let mut list = vec![];
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 2 {
                continue;
            }
            let Ok(a) = u32::from_str_radix(f[0], 16) else { continue };
            if f.len() >= 3 && !matches!(f[1], "T" | "t" | "W" | "w") {
                continue;
            }
            list.push((physical(a), f[f.len() - 1].to_string()));
        }
        list.sort();
        Symbols { list }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// `name` or `name+0x1C`, for addresses up to 64 KB after a symbol.
    pub fn name_of(&self, addr: u32) -> Option<String> {
        let a = physical(addr);
        let i = self.list.partition_point(|s| s.0 <= a);
        let (base, name) = self.list.get(i.checked_sub(1)?)?;
        let off = a - base;
        if off > 0x1_0000 {
            return None;
        }
        Some(if off == 0 { name.clone() } else { format!("{name}+0x{off:X}") })
    }
}
```

`json.rs`:

```rust
//! Just enough JSON writing for the debugger's state and events (no serde in this crate).

pub fn str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// An object from (key, already-written JSON value) pairs.
pub fn obj(fields: &[(&str, String)]) -> String {
    let inner: Vec<String> = fields.iter().map(|(k, v)| format!("{}:{}", str(k), v)).collect();
    format!("{{{}}}", inner.join(","))
}

pub fn arr(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}

/// A 32-bit value as an 8-digit hex string.
pub fn hex(v: u32) -> String {
    format!("\"{v:08X}\"")
}
```

`timing.rs`:

```rust
//! How long things take, in CPU cycles. Values psx-spx pins down are plain; the others are
//! marked ESTIMATE, and the debugger's stall texts say so. tools/vm/compare.py reports how far
//! the totals drift from MAME's.

/// A word read from main RAM by the CPU (MEM stage, or the first word of a cache line fill).
pub const RAM_READ: u32 = 5; // ESTIMATE
/// A write-buffer entry drained into main RAM.
pub const RAM_WRITE: u32 = 1; // ESTIMATE
/// Each further word of an instruction cache line fill.
pub const LINE_FILL_NEXT: u32 = 1; // ESTIMATE
/// A register of the devices inside the CPU's I/O area (interrupts, DMA, timers, GPU, MDEC).
pub const IO_ACCESS: u32 = 2; // ESTIMATE
/// One word moved by DMA.
pub const DMA_WORD: u32 = 1; // ESTIMATE
/// DIV and DIVU, whatever the operands (psx-spx).
pub const DIVIDE: u32 = 36;
/// The CD-ROM controller's first response to a command, and the second after it.
pub const CD_FIRST: u64 = 25_000; // ESTIMATE
pub const CD_SECOND: u64 = 50_000; // ESTIMATE

/// MULT and MULTU: 6, 9 or 13 cycles by the size of rs (psx-spx). ESTIMATE: which operand
/// counts is checked against MAME by compare.py.
pub fn mult(rs: u32, signed: bool) -> u32 {
    let m = if signed && (rs as i32) < 0 { !rs } else { rs };
    if m < 0x800 {
        6
    } else if m < 0x10_0000 {
        9
    } else {
        13
    }
}

/// An access of `size` bytes to a device on the external bus (BIOS ROM, expansion areas, SPU,
/// CD-ROM), from its memory-control delay register: bit 12 selects a 16-bit bus (else 8-bit),
/// bits 4-7 are the access delay; each bus unit takes delay + 2 cycles. ESTIMATE: psx-spx's full
/// formula also counts the common delays (COM_DELAY), left out here.
pub fn device_access(delay: u32, size: u32) -> u32 {
    let unit = if delay & (1 << 12) != 0 { 2 } else { 1 };
    size.div_ceil(unit) * (((delay >> 4) & 0xF) + 2)
}
```

`DMA_WORD` is used by Task 8.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm`
Expected: all pass. Task 4 adds 6 tests.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Read PS-X EXE headers and nm symbol lists, and keep every PlayStation timing in one table"
```

### Task 5: interrupt controller, video timing, timers

**Files:**
- Create: `crates/necro-vm/src/psx/irq.rs`, `crates/necro-vm/src/psx/video.rs`,
  `crates/necro-vm/src/psx/timers.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs` (add `pub mod irq; pub mod timers; pub mod video;`)

**Interfaces:**
- Produces:
  - `irq::{VBLANK, GPU, CDROM, DMA, TIMER0, PAD, NAMES}`
  - `Irq { pub stat, pub mask }`: `raise(n, c, trace)`, `read(off)`, `write(off, v)`, `line()`, `take_raised() -> u16`
  - `Video`:
    - `pub line, pub frame, pub dots, pub hblank, pub vblank, pub hblank_start, pub vblank_start, pub odd`
    - `tick(divider: u32, vrange: (u32, u32), c, trace)`
  - `Timers { pub t: [Timer; 3] }`: `read(off)`, `write(off, v)`, `tick(&Video, &mut Irq, c, trace)`
  - All three implement `Component`.

- [ ] **Step 1: Write the failing tests**

`irq.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn raise_acknowledge_and_mask() {
        let mut i = Irq::default();
        let mut t = Trace::on();
        i.raise(VBLANK, 5, &mut t);
        i.raise(VBLANK, 6, &mut t); // already set: one event only
        assert_eq!(t.points.len(), 1);
        assert_eq!(t.points[0].text, "IRQ 0 (vblank) raised");
        assert!(!i.line(), "masked");
        i.write(4, 1);
        assert!(i.line());
        i.write(0, !1); // writing 0 to a bit acknowledges it
        assert_eq!(i.read(0), 0);
        assert!(!i.line());
        assert_eq!(i.take_raised(), 1);
        assert_eq!(i.take_raised(), 0);
    }
}
```

`video.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn a_frame_is_263_lines_of_3413_video_cycles() {
        let mut v = Video::default();
        let mut t = Trace::default();
        let mut vblanks = vec![];
        let mut dots = 0u64;
        for c in 0..2 * 571_212u64 {
            v.tick(8, (16, 256), c, &mut t);
            dots += v.dots as u64;
            if v.vblank_start {
                vblanks.push(c);
            }
        }
        // 263 * 3413 * 7 / 11 = 571,212.4 CPU cycles a frame; vblank starts at line 256
        assert_eq!(vblanks.len(), 2);
        assert!((vblanks[1] - vblanks[0]).abs_diff(571_212) <= 1);
        // 320 pixels wide: a dot every 8 video cycles
        assert!((dots as i64 - 2 * 571_212 * 11 / 7 / 8).abs() <= 1);
    }
}
```

`timers.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::irq::{Irq, TIMER0};
    use crate::Trace;

    /// Runs the timers for `cycles` cycles against a video timing that starts at line 0.
    fn run(ts: &mut Timers, irq: &mut Irq, cycles: u64) {
        let mut v = Video::default();
        let mut t = Trace::default();
        for c in 0..cycles {
            v.tick(8, (16, 256), c, &mut t);
            ts.tick(&v, irq, c, &mut t);
        }
    }

    #[test]
    fn timer2_counts_the_clock_divided_by_8_and_interrupts_at_its_target() {
        let mut ts = Timers::default();
        let mut irq = Irq::default();
        ts.write(0x28, 99); // target
        ts.write(0x24, (2 << 8) | (1 << 3) | (1 << 4) | (1 << 6)); // /8, reset at target, IRQ at target, repeat
        run(&mut ts, &mut irq, 8 * 99 - 1); // 98 counts
        assert_eq!(irq.stat, 0, "not yet");
        run(&mut ts, &mut irq, 1); // the 99th
        assert_eq!(irq.stat, 1 << (TIMER0 + 2));
        assert_eq!(ts.read(0x20), 0, "reset at the target");
        assert_ne!(ts.read(0x24) & (1 << 11), 0, "reached target");
        assert_eq!(ts.read(0x24) & (1 << 11), 0, "cleared by reading");
    }

    #[test]
    fn one_shot_fires_once() {
        let mut ts = Timers::default();
        let mut irq = Irq::default();
        ts.write(0x08, 10);
        ts.write(0x04, (1 << 3) | (1 << 4)); // reset at target, IRQ at target, one-shot
        run(&mut ts, &mut irq, 25);
        assert_eq!(irq.stat, 1 << TIMER0);
        irq.write(0, 0);
        run(&mut ts, &mut irq, 25);
        assert_eq!(irq.stat, 0);
    }

    #[test]
    fn timer1_can_count_hblanks() {
        let mut ts = Timers::default();
        let mut irq = Irq::default();
        ts.write(0x14, 1 << 8);
        run(&mut ts, &mut irq, 571_212);
        assert!((ts.read(0x10) as i64 - 263).abs() <= 1);
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm`
Expected: compile errors.

- [ ] **Step 3: Implement**

`irq.rs`:

```rust
//! The interrupt controller: I_STAT (1F801070h) has a bit per source, set when the source
//! fires and cleared by writing 0 to it; I_MASK (1F801074h) selects the ones that reach the
//! CPU, as its hardware interrupt 2 (Cause bit 10).

use crate::{Component, Lane, Reader, Trace, Writer};

pub const VBLANK: usize = 0;
pub const GPU: usize = 1;
pub const CDROM: usize = 2;
pub const DMA: usize = 3;
pub const TIMER0: usize = 4;
pub const PAD: usize = 7;
pub const NAMES: [&str; 11] =
    ["vblank", "GPU", "CD-ROM", "DMA", "timer 0", "timer 1", "timer 2", "pad and memory card", "SIO", "SPU", "lightpen"];

#[derive(Default, Clone)]
pub struct Irq {
    pub stat: u32,
    pub mask: u32,
    raised: u32,
}

impl Irq {
    pub fn raise(&mut self, n: usize, c: u64, trace: &mut Trace) {
        if self.stat & (1 << n) == 0 {
            trace.point(Lane::Irq, c, "irq", || format!("IRQ {n} ({}) raised", NAMES[n]));
        }
        self.stat |= 1 << n;
        self.raised |= 1 << n;
    }
    /// The sources raised since the last call (for breakpoints).
    pub fn take_raised(&mut self) -> u16 {
        std::mem::take(&mut self.raised) as u16
    }
    pub fn read(&self, off: u32) -> u32 {
        if off == 0 { self.stat } else { self.mask }
    }
    pub fn write(&mut self, off: u32, v: u32) {
        if off == 0 {
            self.stat &= v;
        } else {
            self.mask = v & 0x7FF;
        }
    }
    /// The line into the CPU.
    pub fn line(&self) -> bool {
        self.stat & self.mask != 0
    }
}

impl Component for Irq {
    fn save(&self, w: &mut Writer) {
        w.u32(self.stat);
        w.u32(self.mask);
        w.u32(self.raised);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.stat = r.u32();
        self.mask = r.u32();
        self.raised = r.u32();
    }
}
```

`video.rs`:

```rust
//! NTSC video timing. The video clock is 53.693 MHz, 11/7 of the CPU clock: positions are kept
//! in units of 1/7 video cycle, so a CPU cycle is exactly 11 units and nothing drifts. A line is
//! 3413 video cycles and a frame 263 lines. Vblank is outside the GPU's vertical display range
//! (GP1(07h), lines 16-256 by default). The dot clock divides the video clock by 10, 8, 5, 4 or 7
//! (256, 320, 512, 640 or 368 pixels wide); timer 0 can count it.

use crate::{Component, Reader, Trace, Writer};

pub const UNITS_PER_CPU_CYCLE: u32 = 11;
pub const LINE_UNITS: u32 = 3413 * 7;
pub const LINES: u32 = 263;
/// Hblank starts at video cycle 2560 of the line. ESTIMATE: it follows the GPU's horizontal
/// display range (GP1(06h)), not modelled.
pub const HBLANK_UNITS: u32 = 2560 * 7;

#[derive(Default, Clone)]
pub struct Video {
    pub units: u32,
    pub line: u32,
    pub frame: u64,
    dot_acc: u32,
    /// Dots this cycle (0 or 1).
    pub dots: u32,
    pub hblank: bool,
    pub vblank: bool,
    pub hblank_start: bool,
    pub vblank_start: bool,
    /// Odd line (GPUSTAT bit 31).
    pub odd: bool,
}

impl Video {
    pub fn tick(&mut self, divider: u32, (y1, y2): (u32, u32), _c: u64, _trace: &mut Trace) {
        self.vblank_start = false;
        self.units += UNITS_PER_CPU_CYCLE;
        self.dot_acc += UNITS_PER_CPU_CYCLE;
        self.dots = 0;
        while self.dot_acc >= divider * 7 {
            self.dot_acc -= divider * 7;
            self.dots += 1;
        }
        let hb = self.units >= HBLANK_UNITS;
        self.hblank_start = hb && !self.hblank;
        self.hblank = hb;
        if self.units >= LINE_UNITS {
            self.units -= LINE_UNITS;
            self.hblank = false;
            self.line += 1;
            if self.line == LINES {
                self.line = 0;
                self.frame += 1;
            }
            let vb = self.line < y1 || self.line >= y2;
            self.vblank_start = vb && !self.vblank;
            self.vblank = vb;
            self.odd = self.line & 1 == 1;
        }
    }
}

impl Component for Video {
    fn save(&self, w: &mut Writer) {
        w.u32(self.units);
        w.u32(self.line);
        w.u64(self.frame);
        w.u32(self.dot_acc);
        w.u32(self.dots);
        for b in [self.hblank, self.vblank, self.hblank_start, self.vblank_start, self.odd] {
            w.bool(b);
        }
    }
    fn restore(&mut self, r: &mut Reader) {
        self.units = r.u32();
        self.line = r.u32();
        self.frame = r.u64();
        self.dot_acc = r.u32();
        self.dots = r.u32();
        self.hblank = r.bool();
        self.vblank = r.bool();
        self.hblank_start = r.bool();
        self.vblank_start = r.bool();
        self.odd = r.bool();
    }
}
```

`timers.rs`:

```rust
//! The 3 timers (1F801100h + 10h each: count, mode, target). Mode bits:
//! 0 sync enable, 1-2 sync mode, 3 reset at target (else after FFFFh), 4 IRQ at target,
//! 5 IRQ at FFFFh, 6 repeat (else one-shot), 7 toggle (else pulse), 8-9 clock source,
//! 10 IRQ line (0 = requesting), 11 reached target, 12 reached FFFFh (both cleared by reading).
//! Writing the mode resets the count to 0. Sources: timer 0 counts the CPU clock or the dot
//! clock, timer 1 the CPU clock or hblanks, timer 2 the CPU clock or the CPU clock / 8.
//! Sync: timers 0 and 1 against hblank and vblank (0 pause in blank, 1 reset at blank start,
//! 2 reset at blank start and run only in blank, 3 wait for a blank then run freely); timer 2:
//! modes 0 and 3 stop it.

use super::irq::{Irq, TIMER0};
use super::video::Video;
use crate::{Component, Lane, Reader, Trace, Writer};

#[derive(Default, Clone)]
pub struct Timer {
    pub value: u32,
    pub mode: u32,
    pub target: u32,
    fired: bool,
    div8: u32,
}

#[derive(Default, Clone)]
pub struct Timers {
    pub t: [Timer; 3],
}

const SOURCES: [[&str; 4]; 3] = [
    ["CPU clock", "dot clock", "CPU clock", "dot clock"],
    ["CPU clock", "hblank", "CPU clock", "hblank"],
    ["CPU clock", "CPU clock", "CPU clock / 8", "CPU clock / 8"],
];

impl Timers {
    pub fn read(&mut self, off: u32) -> u32 {
        let i = (off >> 4) as usize;
        if i > 2 {
            return 0;
        }
        let t = &mut self.t[i];
        match off & 0xF {
            0 => t.value,
            4 => {
                let m = t.mode;
                t.mode &= !(3 << 11);
                m
            }
            8 => t.target,
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u32) {
        let i = (off >> 4) as usize;
        if i > 2 {
            return;
        }
        let t = &mut self.t[i];
        match off & 0xF {
            0 => t.value = v & 0xFFFF,
            4 => {
                t.mode = (v & 0x3FF) | (1 << 10);
                t.value = 0;
                t.fired = false;
                t.div8 = 0;
            }
            8 => t.target = v & 0xFFFF,
            _ => {}
        }
    }

    pub fn tick(&mut self, v: &Video, irq: &mut Irq, c: u64, trace: &mut Trace) {
        for (i, t) in self.t.iter_mut().enumerate() {
            let m = t.mode;
            let (blank, start) = match i {
                0 => (v.hblank, v.hblank_start),
                1 => (v.vblank, v.vblank_start),
                _ => (false, false),
            };
            let mut run = true;
            if m & 1 != 0 {
                match (i, (m >> 1) & 3) {
                    (0 | 1, 0) => run = !blank,
                    (0 | 1, 1) => {
                        if start {
                            t.value = 0;
                        }
                    }
                    (0 | 1, 2) => {
                        if start {
                            t.value = 0;
                        }
                        run = blank;
                    }
                    (0 | 1, _) => {
                        if start {
                            t.mode &= !1;
                        } else {
                            run = false;
                        }
                    }
                    (_, 0 | 3) => run = false,
                    _ => {}
                }
            }
            if !run {
                continue;
            }
            let src = (m >> 8) & 3;
            let n = match (i, src) {
                (0, 1 | 3) => v.dots,
                (1, 1 | 3) => v.hblank_start as u32,
                (2, 2 | 3) => {
                    t.div8 += 1;
                    if t.div8 == 8 {
                        t.div8 = 0;
                        1
                    } else {
                        0
                    }
                }
                _ => 1,
            };
            if trace.enabled {
                let (value, target) = (t.value, t.target);
                trace.span(Lane::Timer(i as u8), c, "count", m as u64, || {
                    format!("timer {i}: {} from {value}, target {target}", SOURCES[i][src as usize])
                });
            }
            for _ in 0..n {
                t.count(i, irq, c, trace);
            }
        }
    }
}

impl Timer {
    fn count(&mut self, i: usize, irq: &mut Irq, c: u64, trace: &mut Trace) {
        self.value = (self.value + 1) & 0xFFFF;
        let mut hit = false;
        if self.value == self.target {
            self.mode |= 1 << 11;
            hit |= self.mode & (1 << 4) != 0;
            if self.mode & (1 << 3) != 0 {
                self.value = 0;
            }
        }
        if self.value == 0xFFFF {
            self.mode |= 1 << 12;
            hit |= self.mode & (1 << 5) != 0;
        }
        if hit && (self.mode & (1 << 6) != 0 || !self.fired) {
            self.fired = true;
            if self.mode & (1 << 7) != 0 {
                self.mode ^= 1 << 10;
            } else {
                self.mode &= !(1 << 10);
            }
            if self.mode & (1 << 10) == 0 {
                irq.raise(TIMER0 + i, c, trace);
            }
            if self.mode & (1 << 7) == 0 {
                self.mode |= 1 << 10; // a pulse: back at once
            }
        }
    }
}

impl Component for Timers {
    fn save(&self, w: &mut Writer) {
        for t in &self.t {
            w.u32(t.value);
            w.u32(t.mode);
            w.u32(t.target);
            w.bool(t.fired);
            w.u32(t.div8);
        }
    }
    fn restore(&mut self, r: &mut Reader) {
        for t in &mut self.t {
            t.value = r.u32();
            t.mode = r.u32();
            t.target = r.u32();
            t.fired = r.bool();
            t.div8 = r.u32();
        }
    }
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm`
Expected: all pass. If the timer 2 test is off by one, check the order in `count`: the target check
comes after the increment, and the count resets on reaching the target, so the period is
target + 1 ticks of the source.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Add the PlayStation's interrupt controller, NTSC video timing and the three timers"
```

### Task 6: GPU stub

**Files:**
- Create: `crates/necro-vm/src/psx/gpu.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs` (`pub mod gpu;`)

**Interfaces:**
- Consumes: `Video` (Task 5).
- Produces: `Gpu` with:
  - `new()`, `pub vram: PagedMem` (1 MB)
  - `gp0(w, c, trace)`, `gp1(w, c, trace)`, `gpuread() -> u32`, `stat(&Video) -> u32`
  - `read(off, &Video) -> u32` and `write(off, v, c, trace)` for 1F801810h/1814h
  - `dot_divider() -> u32`, `vrange() -> (u32, u32)`, `take_irq() -> bool`
  - `pub started0: Option<u8>`, `pub started1: Option<u8>` (cleared by the system each cycle)
  - `pub fn describe(&[u32]) -> String`
  - `Component`

- [ ] **Step 1: Write the failing tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::video::Video;
    use crate::Trace;

    #[test]
    fn describes_commands() {
        let tri = [0x30F0_A000, 0x0014_000A, 0x0000_0000, 0x0028_012C, 0x0000_0000, 0x00DC_00A0];
        assert_eq!(describe(&tri), "Gouraud triangle (10,20) (300,40) (160,220)");
        let quad = [0x2C80_8080, 0, 0, 0x0000_0040, 0, 0x0040_0000, 0, 0x0040_0040, 0];
        assert_eq!(describe(&quad), "Flat textured quad (0,0) (64,0) (0,64) (64,64)");
        assert_eq!(describe(&[0x0200_FF00, 0x0010_0020, 0x0008_0010]), "Fill (32,16) 16x8 with colour 00FF00");
        assert_eq!(describe(&[0xA000_0000, 0x0000_0140, 0x0040_0040]), "CPU to VRAM (320,0) 64x64");
        assert_eq!(describe(&[0x6500_0000, 0xFFF0_0005, 0, 0x0010_0008]), "Textured rectangle (5,-16) 8x16");
    }

    #[test]
    fn counts_parameters_and_reports_each_command() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for w in [0x2800_00FF, 0, 0x0000_0010, 0x0010_0000, 0x0010_0010] {
            g.gp0(w, 7, &mut t);
        }
        assert_eq!(t.points.len(), 1);
        assert_eq!(t.points[0].text, "Flat quad (0,0) (16,0) (0,16) (16,16)");
        assert_eq!(g.started0, Some(0x28));
    }

    #[test]
    fn uploads_and_downloads_vram() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        for w in [0xA000_0000, 0x0002_0004, 0x0002_0002, 0x2222_1111, 0x4444_3333] {
            g.gp0(w, 0, &mut t);
        }
        assert_eq!(g.vram.read16((2 * 1024 + 4) * 2), 0x1111);
        assert_eq!(g.vram.read16((3 * 1024 + 5) * 2), 0x4444);
        for w in [0xC000_0000, 0x0002_0004, 0x0002_0002] {
            g.gp0(w, 0, &mut t);
        }
        assert_ne!(g.stat(&Video::default()) & (1 << 27), 0, "ready to send VRAM");
        assert_eq!(g.gpuread(), 0x2222_1111);
        assert_eq!(g.gpuread(), 0x4444_3333);
        assert_eq!(g.stat(&Video::default()) & (1 << 27), 0);
    }

    #[test]
    fn polylines_end_at_the_terminator() {
        let mut g = Gpu::new();
        let mut t = Trace::on();
        for w in [0x4800_FFFF, 0, 0x0010_0010, 0x0020_0000, 0x5555_5555, 0x0200_0000, 0, 0x0001_0001] {
            g.gp0(w, 0, &mut t);
        }
        assert_eq!(t.points[0].text, "Flat polyline, 3 points");
        assert_eq!(t.points[1].text, "Fill (0,0) 16x1 with colour 000000");
    }

    #[test]
    fn status_and_settings() {
        let mut g = Gpu::new();
        let mut t = Trace::default();
        let v = Video::default();
        assert_ne!(g.stat(&v) & (1 << 23), 0, "display off after reset");
        g.gp1(0x0300_0000, 0, &mut t);
        g.gp1(0x0400_0002, 0, &mut t);
        g.gp1(0x0800_0001, 0, &mut t);
        let s = g.stat(&v);
        assert_eq!(s & (1 << 23), 0);
        assert_eq!((s >> 29) & 3, 2);
        assert_eq!((s >> 17) & 3, 1);
        assert_eq!(s & ((1 << 26) | (1 << 28)), (1 << 26) | (1 << 28));
        assert_eq!(g.dot_divider(), 8);
        g.gp0(0x1F00_0000, 0, &mut t);
        assert!(g.take_irq());
        assert!(!g.take_irq(), "raised once");
        assert_ne!(g.stat(&v) & (1 << 24), 0, "the flag stays");
        g.gp1(0x0200_0000, 0, &mut t);
        assert_eq!(g.stat(&v) & (1 << 24), 0);
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm gpu`
Expected: compile errors.

- [ ] **Step 3: Implement**

```rust
//! GPU stub: it doesn't draw, but takes every GP0 and GP1 command, counts its parameters and
//! reports it as readable text ("Gouraud triangle (10,20) (300,40) (160,220)"). VRAM (1024x512
//! 16-bit pixels) holds what is uploaded (GP0(A0h)), filled (02h) or copied (80h), and can be read
//! back (C0h, then GPUREAD). GPUSTAT always says ready for commands and DMA.

use super::video::Video;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

#[derive(Clone, Copy, Default)]
struct Xfer {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    i: u32,
}

impl Xfer {
    fn from(words: &[u32]) -> Xfer {
        Xfer {
            x: words[1] & 0x3FF,
            y: (words[1] >> 16) & 0x1FF,
            w: ((words[2] & 0xFFFF).wrapping_sub(1) & 0x3FF) + 1,
            h: (((words[2] >> 16) & 0xFFFF).wrapping_sub(1) & 0x1FF) + 1,
            i: 0,
        }
    }
    /// The VRAM byte offset of the next halfword, and whether the transfer is over after it.
    fn next(&mut self) -> (usize, bool) {
        let (dx, dy) = (self.i % self.w, self.i / self.w);
        self.i += 1;
        (vram_at(self.x + dx, self.y + dy), self.i >= self.w * self.h)
    }
}

fn vram_at(x: u32, y: u32) -> usize {
    (((y & 511) * 1024 + (x & 1023)) * 2) as usize
}

pub struct Gpu {
    pub vram: PagedMem,
    fifo: Vec<u32>,
    need: usize,
    polyline: bool,
    upload: Option<Xfer>,
    download: Option<Xfer>,
    /// E1h..E6h as last written.
    e: [u32; 6],
    display_on: bool,
    dma_dir: u32,
    display_mode: u32,
    vrange_reg: u32,
    read_latch: u32,
    irq: bool,
    irq_raised: bool,
    pub started0: Option<u8>,
    pub started1: Option<u8>,
}

/// Words a GP0 command takes, itself included (usize::MAX: until the polyline terminator).
fn params(cmd: u32) -> usize {
    match cmd {
        0x02 => 3,
        0x20..=0x3F => {
            let (g, q, t) = (cmd & 0x10 != 0, cmd & 8 != 0, cmd & 4 != 0);
            let n = if q { 4 } else { 3 };
            1 + n * (1 + t as usize) + if g { n - 1 } else { 0 }
        }
        0x40..=0x5F => {
            if cmd & 8 != 0 {
                usize::MAX
            } else if cmd & 0x10 != 0 {
                4
            } else {
                3
            }
        }
        0x60..=0x7F => 2 + (cmd & 4 != 0) as usize + ((cmd >> 3) & 3 == 0) as usize,
        0x80..=0x9F => 4,
        0xA0..=0xDF => 3,
        _ => 1,
    }
}

fn xy(w: u32) -> String {
    let x = ((w & 0x7FF) as i32) << 21 >> 21;
    let y = (((w >> 16) & 0x7FF) as i32) << 21 >> 21;
    format!("({x},{y})")
}

fn rgb15(c: u32) -> u16 {
    (((c >> 3) & 0x1F) | (((c >> 11) & 0x1F) << 5) | (((c >> 19) & 0x1F) << 10)) as u16
}

fn capitalised(s: String) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// A GP0 command and its parameters as text.
pub fn describe(words: &[u32]) -> String {
    let w0 = words[0];
    let cmd = w0 >> 24;
    let attrs = |g: bool, t: bool, s: bool| {
        let mut a = vec![if g { "Gouraud" } else { "flat" }];
        if t {
            a.push("textured");
        }
        if s {
            a.push("semi-transparent");
        }
        a.join(" ")
    };
    let text = match cmd {
        0x00 => "nop".into(),
        0x01 => "clear texture cache".into(),
        0x02 => {
            let (w, h) = (((words[2] & 0x3FF) + 0xF) & !0xF, (words[2] >> 16) & 0x1FF);
            format!("fill {} {w}x{h} with colour {:06X}", xy(words[1] & 0x01FF_03F0), w0 & 0xFF_FFFF)
        }
        0x1F => "interrupt request".into(),
        0x20..=0x3F => {
            let (g, q, t) = (cmd & 0x10 != 0, cmd & 8 != 0, cmd & 4 != 0);
            let n = if q { 4 } else { 3 };
            let verts: Vec<String> =
                (0..n).map(|k| xy(words[1 + k * (1 + t as usize) + if g { k } else { 0 }])).collect();
            format!("{} {} {}", attrs(g, t, cmd & 2 != 0), if q { "quad" } else { "triangle" }, verts.join(" "))
        }
        0x40..=0x5F => {
            let g = cmd & 0x10 != 0;
            if cmd & 8 != 0 {
                let points = if g { words.len() / 2 } else { words.len() - 1 };
                format!("{} polyline, {points} points", attrs(g, false, cmd & 2 != 0))
            } else {
                format!("{} line {} {}", attrs(g, false, cmd & 2 != 0), xy(words[1]), xy(words[if g { 3 } else { 2 }]))
            }
        }
        0x60..=0x7F => {
            let t = cmd & 4 != 0;
            let size = match (cmd >> 3) & 3 {
                0 => {
                    let s = words[2 + t as usize];
                    format!("{}x{}", s & 0x3FF, (s >> 16) & 0x1FF)
                }
                1 => "1x1".into(),
                2 => "8x8".into(),
                _ => "16x16".into(),
            };
            format!("{}rectangle {} {size}", if t { "textured " } else { "" }, xy(words[1]))
        }
        0x80..=0x9F => {
            let s = words[3];
            format!("VRAM copy {} to {} {}x{}", xy(words[1]), xy(words[2]), s & 0xFFFF, s >> 16)
        }
        0xA0..=0xDF => {
            let x = Xfer::from(words);
            let what = if cmd < 0xC0 { "CPU to VRAM" } else { "VRAM to CPU" };
            format!("{what} ({},{}) {}x{}", x.x, x.y, x.w, x.h)
        }
        0xE1 => format!(
            "draw mode: texture page ({},{}), {} colours",
            (w0 & 0xF) * 64,
            ((w0 >> 4) & 1) * 256,
            ["16", "256", "15-bit", "15-bit"][((w0 >> 7) & 3) as usize]
        ),
        0xE2 => "texture window".into(),
        0xE3 => format!("drawing area top left ({},{})", w0 & 0x3FF, (w0 >> 10) & 0x3FF),
        0xE4 => format!("drawing area bottom right ({},{})", w0 & 0x3FF, (w0 >> 10) & 0x3FF),
        0xE5 => format!(
            "drawing offset ({},{})",
            ((w0 & 0x7FF) as i32) << 21 >> 21,
            (((w0 >> 11) & 0x7FF) as i32) << 21 >> 21
        ),
        0xE6 => "mask bits".into(),
        c => format!("unknown command {c:02X}h"),
    };
    capitalised(text)
}

impl Gpu {
    pub fn new() -> Gpu {
        let mut g = Gpu {
            vram: PagedMem::new(1024 * 512 * 2),
            fifo: vec![],
            need: 0,
            polyline: false,
            upload: None,
            download: None,
            e: [0; 6],
            display_on: false,
            dma_dir: 0,
            display_mode: 0,
            vrange_reg: 0,
            read_latch: 0,
            irq: false,
            irq_raised: false,
            started0: None,
            started1: None,
        };
        g.reset();
        g
    }

    fn reset(&mut self) {
        self.fifo.clear();
        self.polyline = false;
        self.upload = None;
        self.download = None;
        self.e = [0; 6];
        self.display_on = false;
        self.dma_dir = 0;
        self.display_mode = 0;
        self.vrange_reg = 0x10 | (0x100 << 10);
        self.irq = false;
        self.irq_raised = false;
    }

    pub fn gp0(&mut self, w: u32, c: u64, trace: &mut Trace) {
        if let Some(mut x) = self.upload {
            for half in [w & 0xFFFF, w >> 16] {
                let (a, done) = x.next();
                self.vram.write16(a, half as u16);
                if done {
                    self.upload = None;
                    return;
                }
            }
            self.upload = Some(x);
            return;
        }
        if self.polyline {
            if w & 0xF000_F000 == 0x5000_5000 && self.fifo.len() >= 3 {
                let words = std::mem::take(&mut self.fifo);
                trace.point(Lane::Gpu, c, "gp0", || describe(&words));
                self.polyline = false;
            } else {
                self.fifo.push(w);
            }
            return;
        }
        if self.fifo.is_empty() {
            let cmd = w >> 24;
            self.need = params(cmd);
            self.started0 = Some(cmd as u8);
            self.polyline = self.need == usize::MAX;
        }
        self.fifo.push(w);
        if self.fifo.len() == self.need {
            let words = std::mem::take(&mut self.fifo);
            trace.point(Lane::Gpu, c, "gp0", || describe(&words));
            self.execute(&words);
        }
    }

    fn execute(&mut self, words: &[u32]) {
        let w0 = words[0];
        match w0 >> 24 {
            0x02 => {
                let (x0, y0) = (words[1] & 0x3F0, (words[1] >> 16) & 0x1FF);
                let (w, h) = (((words[2] & 0x3FF) + 0xF) & !0xF, (words[2] >> 16) & 0x1FF);
                let colour = rgb15(w0);
                for y in 0..h {
                    for x in 0..w {
                        self.vram.write16(vram_at(x0 + x, y0 + y), colour);
                    }
                }
            }
            0x1F => self.irq = true,
            0x80..=0x9F => {
                let (sx, sy) = (words[1] & 0x3FF, (words[1] >> 16) & 0x1FF);
                let (dx, dy) = (words[2] & 0x3FF, (words[2] >> 16) & 0x1FF);
                let w = ((words[3] & 0xFFFF).wrapping_sub(1) & 0x3FF) + 1;
                let h = ((words[3] >> 16).wrapping_sub(1) & 0x1FF) + 1;
                for y in 0..h {
                    for x in 0..w {
                        let v = self.vram.read16(vram_at(sx + x, sy + y));
                        self.vram.write16(vram_at(dx + x, dy + y), v);
                    }
                }
            }
            0xA0..=0xBF => self.upload = Some(Xfer::from(words)),
            0xC0..=0xDF => self.download = Some(Xfer::from(words)),
            c @ 0xE1..=0xE6 => self.e[(c - 0xE1) as usize] = w0 & 0xFF_FFFF,
            _ => {}
        }
    }

    pub fn gp1(&mut self, w: u32, c: u64, trace: &mut Trace) {
        let cmd = (w >> 24) & 0x3F;
        self.started1 = Some(cmd as u8);
        let text = match cmd {
            0x00 => {
                self.reset();
                "reset".to_string()
            }
            0x01 => {
                self.fifo.clear();
                self.polyline = false;
                self.upload = None;
                "reset command buffer".into()
            }
            0x02 => {
                self.irq = false;
                self.irq_raised = false;
                "acknowledge interrupt".into()
            }
            0x03 => {
                self.display_on = w & 1 == 0;
                format!("display {}", if self.display_on { "on" } else { "off" })
            }
            0x04 => {
                self.dma_dir = w & 3;
                format!("DMA direction {}", ["off", "FIFO", "CPU to GPU", "GPU to CPU"][self.dma_dir as usize])
            }
            0x05 => format!("display start ({},{})", w & 0x3FF, (w >> 10) & 0x1FF),
            0x06 => format!("horizontal display range {}..{}", w & 0xFFF, (w >> 12) & 0xFFF),
            0x07 => {
                self.vrange_reg = w & 0xF_FFFF;
                format!("vertical display range {}..{}", w & 0x3FF, (w >> 10) & 0x3FF)
            }
            0x08 => {
                self.display_mode = w & 0xFF;
                let width = if w & 0x40 != 0 { 368 } else { [256, 320, 512, 640][(w & 3) as usize] };
                format!("display mode {width}x{}", if w & 4 != 0 { 480 } else { 240 })
            }
            0x10..=0x1F => {
                self.read_latch = match w & 7 {
                    2 => self.e[1],
                    3 => self.e[2] & 0xF_FFFF,
                    4 => self.e[3] & 0xF_FFFF,
                    5 => self.e[4] & 0x3F_FFFF,
                    7 => 2,
                    _ => self.read_latch,
                };
                "get GPU info".into()
            }
            c => format!("unknown command {c:02X}h"),
        };
        trace.point(Lane::Gpu, c, "gp1", || format!("GP1 {text}"));
    }

    pub fn gpuread(&mut self) -> u32 {
        let Some(mut x) = self.download else { return self.read_latch };
        let mut v = 0;
        for k in 0..2 {
            let (a, done) = x.next();
            v |= (self.vram.read16(a) as u32) << (16 * k);
            if done {
                self.download = None;
                return v;
            }
        }
        self.download = Some(x);
        v
    }

    pub fn stat(&self, video: &Video) -> u32 {
        let e1 = self.e[0];
        let m = self.display_mode;
        let mut s = e1 & 0x7FF;
        s |= (self.e[5] & 3) << 11;
        s |= ((e1 >> 11) & 1) << 15;
        s |= ((m >> 6) & 1) << 16 | (m & 3) << 17 | ((m >> 2) & 1) << 19 | ((m >> 3) & 1) << 20;
        s |= ((m >> 4) & 1) << 21 | ((m >> 5) & 1) << 22;
        s |= (!self.display_on as u32) << 23;
        s |= (self.irq as u32) << 24;
        let request = match self.dma_dir {
            0 => 0,
            3 => self.download.is_some() as u32,
            _ => 1,
        };
        s |= request << 25 | 1 << 26 | (self.download.is_some() as u32) << 27 | 1 << 28;
        s |= self.dma_dir << 29;
        s |= (video.odd as u32) << 31;
        s
    }

    pub fn read(&mut self, off: u32, video: &Video) -> u32 {
        if off < 4 { self.gpuread() } else { self.stat(video) }
    }

    pub fn write(&mut self, off: u32, v: u32, c: u64, trace: &mut Trace) {
        if off < 4 { self.gp0(v, c, trace) } else { self.gp1(v, c, trace) }
    }

    pub fn dot_divider(&self) -> u32 {
        let m = self.display_mode;
        if m & 0x40 != 0 { 7 } else { [10, 8, 5, 4][(m & 3) as usize] }
    }

    pub fn vrange(&self) -> (u32, u32) {
        (self.vrange_reg & 0x3FF, (self.vrange_reg >> 10) & 0x3FF)
    }

    /// True once when GP0(1Fh) asks for an interrupt; GPUSTAT bit 24 stays until GP1(02h).
    pub fn take_irq(&mut self) -> bool {
        let new = self.irq && !self.irq_raised;
        self.irq_raised = self.irq;
        new
    }
}

fn put_xfer(w: &mut Writer, x: &Option<Xfer>) {
    w.bool(x.is_some());
    let x = x.unwrap_or_default();
    for v in [x.x, x.y, x.w, x.h, x.i] {
        w.u32(v);
    }
}

fn get_xfer(r: &mut Reader) -> Option<Xfer> {
    let some = r.bool();
    let x = Xfer { x: r.u32(), y: r.u32(), w: r.u32(), h: r.u32(), i: r.u32() };
    some.then_some(x)
}

impl Component for Gpu {
    fn save(&self, w: &mut Writer) {
        w.u32(self.fifo.len() as u32);
        self.fifo.iter().for_each(|&v| w.u32(v));
        w.u64(self.need as u64);
        w.bool(self.polyline);
        put_xfer(w, &self.upload);
        put_xfer(w, &self.download);
        self.e.iter().for_each(|&v| w.u32(v));
        w.bool(self.display_on);
        for v in [self.dma_dir, self.display_mode, self.vrange_reg, self.read_latch] {
            w.u32(v);
        }
        w.bool(self.irq);
        w.bool(self.irq_raised);
    }
    fn restore(&mut self, r: &mut Reader) {
        let n = r.u32();
        self.fifo = (0..n).map(|_| r.u32()).collect();
        self.need = r.u64() as usize;
        self.polyline = r.bool();
        self.upload = get_xfer(r);
        self.download = get_xfer(r);
        for v in &mut self.e {
            *v = r.u32();
        }
        self.display_on = r.bool();
        self.dma_dir = r.u32();
        self.display_mode = r.u32();
        self.vrange_reg = r.u32();
        self.read_latch = r.u32();
        self.irq = r.bool();
        self.irq_raised = r.bool();
        self.started0 = None;
        self.started1 = None;
    }
}
```

`started0` and `started1` say what began in the current cycle. `System::end_tick` takes them every
cycle, so they are always `None` between cycles and are not saved.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm gpu`
Expected: 5 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Add a GPU stub that reports every command as text and keeps VRAM uploads"
```

### Task 7: SPU, MDEC, CD-ROM and pad port stubs

**Files:**
- Create: `crates/necro-vm/src/psx/spu.rs`, `crates/necro-vm/src/psx/mdec.rs`,
  `crates/necro-vm/src/psx/cdrom.rs`, `crates/necro-vm/src/psx/pad.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs` (add the four modules)

**Interfaces:**
- Consumes: `Irq` (Task 5), `timing::{CD_FIRST, CD_SECOND}` (Task 4).
- Produces:
  - `Spu::new()`, `pub ram: PagedMem` (512 KB), `read(off) -> u16`, `write(off, v: u16, c, trace)`, `dma_write(u32)`, `dma_read() -> u32`
  - `Mdec`: `read(off) -> u32`, `write(off, v, c, trace)`, `dma_write(w, c, trace)`, `dma_read() -> u32`
  - `Cdrom`: `read(off) -> u8`, `write(off, v: u8, c, trace)`, `tick(&mut Irq, c, trace)`, `dma_read() -> u32`; `cdrom::STAT_NO_DISC`
  - `Pad`: `read(off) -> u32`, `write(off, v, c, trace)`, `tick(c)`
  - All four implement `Component`.

- [ ] **Step 1: Write the failing tests**

`spu.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn key_on_names_voices_and_transfers_reach_sound_ram() {
        let mut s = Spu::new();
        let mut t = Trace::on();
        s.write(3 * 16 + 4, 0x1000, 0, &mut t); // voice 3 pitch
        s.write(3 * 16 + 6, 0x0202, 0, &mut t); // voice 3 start address / 8
        s.write(0x188, 1 << 3, 1, &mut t);
        assert_eq!(t.points.last().unwrap().text, "key on voice 3 (pitch 1000h, start 01010h)");
        s.write(0x1A6, 0x0200, 2, &mut t); // transfer address / 8
        s.write(0x1A8, 0xBEEF, 2, &mut t);
        assert_eq!(s.ram.read16(0x1000), 0xBEEF);
        s.write(0x1AA, 0x0020, 3, &mut t);
        assert_eq!(s.read(0x1AE) & 0x3F, 0x20, "SPUSTAT follows SPUCNT");
    }
}
```

`mdec.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn records_commands_and_skips_their_data() {
        let mut m = Mdec::default();
        let mut t = Trace::on();
        m.write(0, 0x3800_0004, 0, &mut t); // decode, 15-bit, 4 words
        assert_eq!(t.points[0].text, "MDEC decode macroblocks: 4 words of data, 15-bit output");
        assert_ne!(m.read(4) & (1 << 29), 0, "busy");
        for _ in 0..4 {
            m.dma_write(0x1234, 1, &mut t);
        }
        assert_eq!(t.points.len(), 1, "data words are not commands");
        assert_eq!(m.read(4) & (1 << 29), 0);
        m.write(0, 0x4000_0001, 2, &mut t);
        assert_eq!(t.points[1].text, "MDEC set quant tables (luma and chroma)");
    }
}
```

`cdrom.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::irq::{Irq, CDROM};
    use crate::Trace;

    fn run(cd: &mut Cdrom, irq: &mut Irq, from: u64, n: u64) {
        let mut t = Trace::default();
        for c in from..from + n {
            cd.tick(irq, c, &mut t);
        }
    }

    #[test]
    fn get_id_answers_no_disc_in_two_steps() {
        let mut cd = Cdrom::default();
        let mut irq = Irq::default();
        let mut t = Trace::on();
        cd.write(0, 1, 0, &mut t);
        cd.write(2, 0x1F, 0, &mut t); // enable all responses
        cd.write(0, 0, 0, &mut t);
        cd.write(1, 0x1A, 0, &mut t); // GetID
        assert_eq!(t.points[0].text, "CD-ROM command GetID");
        run(&mut cd, &mut irq, 1, 30_000);
        assert_ne!(irq.stat & (1 << CDROM), 0);
        cd.write(0, 1, 0, &mut t);
        assert_eq!(cd.read(3) & 7, 3, "INT3 first");
        assert_eq!(cd.read(1), STAT_NO_DISC);
        cd.write(3, 0x1F, 0, &mut t); // acknowledge
        irq.write(0, 0);
        run(&mut cd, &mut irq, 30_001, 60_000);
        assert_eq!(cd.read(3) & 7, 5, "then INT5: no disc");
        assert_eq!((cd.read(1), cd.read(1)), (0x08, 0x40));
    }

    #[test]
    fn status_register_reports_the_parameter_fifo() {
        let mut cd = Cdrom::default();
        assert_eq!(cd.read(0) & 0x18, 0x18, "parameter FIFO empty and not full");
        let mut t = Trace::default();
        cd.write(2, 0x20, 0, &mut t);
        assert_eq!(cd.read(0) & 0x08, 0, "a parameter waits");
    }
}
```

`pad.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[test]
    fn a_byte_sent_comes_back_as_ff_with_nothing_connected() {
        let mut p = Pad::default();
        let mut t = Trace::on();
        p.write(0xE, 0x88, 0, &mut t);
        p.write(0, 0x01, 10, &mut t);
        assert_eq!(p.read(4) & 2, 0, "nothing received yet");
        for c in 10..=10 + 0x88 * 8 {
            p.tick(c);
        }
        assert_ne!(p.read(4) & 2, 0);
        assert_eq!(p.read(0), 0xFF);
        assert_eq!(p.read(4) & (1 << 7), 0, "no /ACK");
        assert_eq!(t.points[0].text, "SIO0 sent 01h: nothing connected answers");
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm`
Expected: compile errors.

- [ ] **Step 3: Implement**

`spu.rs`:

```rust
//! SPU stub: every register is stored (1F801C00h-1F801FFFh, 16-bit), key on and key off are
//! reported per voice, and sound RAM (512 KB) is written and read by manual transfers (address
//! 1DA6h in 8-byte units, data FIFO 1DA8h) and by DMA 4. It makes no sound. SPUSTAT's low 6 bits
//! follow SPUCNT at once. Voice n's registers are at n*16: pitch at +4, start address / 8 at +6.

use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub struct Spu {
    pub regs: Vec<u16>,
    pub ram: PagedMem,
    addr: u32,
}

impl Spu {
    pub fn new() -> Spu {
        Spu { regs: vec![0; 512], ram: PagedMem::new(512 * 1024), addr: 0 }
    }

    pub fn read(&self, off: u32) -> u16 {
        match off {
            0x1AE => self.regs[0x1AA / 2] & 0x3F,
            _ => self.regs[(off as usize / 2) & 511],
        }
    }

    pub fn write(&mut self, off: u32, v: u16, c: u64, trace: &mut Trace) {
        self.regs[(off as usize / 2) & 511] = v;
        match off {
            0x188 | 0x18A | 0x18C | 0x18E => {
                let base = if off & 2 != 0 { 16 } else { 0 };
                let on = off < 0x18C;
                for b in 0..16 {
                    if v & (1 << b) != 0 {
                        let n = base + b;
                        let (pitch, start) = (self.regs[n * 8 + 2], self.regs[n * 8 + 3] as u32 * 8);
                        trace.point(Lane::Spu, c, if on { "key on" } else { "key off" }, || {
                            if on {
                                format!("key on voice {n} (pitch {pitch:X}h, start {start:05X}h)")
                            } else {
                                format!("key off voice {n}")
                            }
                        });
                    }
                }
            }
            0x1A6 => self.addr = v as u32 * 8,
            0x1A8 => {
                self.ram.write16((self.addr & 0x7_FFFE) as usize, v);
                self.addr = self.addr.wrapping_add(2);
            }
            0x1AA => trace.point(Lane::Spu, c, "control", || {
                let mode = ["off", "manual", "DMA write", "DMA read"][((v >> 4) & 3) as usize];
                format!("SPU control {v:04X}h: transfer {mode}")
            }),
            _ => {}
        }
    }

    pub fn dma_write(&mut self, w: u32) {
        for half in [w as u16, (w >> 16) as u16] {
            self.ram.write16((self.addr & 0x7_FFFE) as usize, half);
            self.addr = self.addr.wrapping_add(2);
        }
    }

    pub fn dma_read(&mut self) -> u32 {
        let lo = self.ram.read16((self.addr & 0x7_FFFE) as usize) as u32;
        let hi = self.ram.read16((self.addr.wrapping_add(2) & 0x7_FFFE) as usize) as u32;
        self.addr = self.addr.wrapping_add(4);
        lo | hi << 16
    }
}

impl Component for Spu {
    fn save(&self, w: &mut Writer) {
        self.regs.iter().for_each(|&v| w.u16(v));
        w.u32(self.addr);
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u16();
        }
        self.addr = r.u32();
    }
}
```

`mdec.rs`:

```rust
//! MDEC stub: commands written to 1F801820h (or by DMA 0) are reported, and their data words
//! skipped: 1 decode macroblocks (bits 0-15: data words; 27-28: 4, 8, 24 or 15-bit output),
//! 2 set quant tables (bit 0: luma and chroma), 3 set the scale table (32 words). Nothing is
//! decoded: reads (1F801820h, DMA 1) give zeros, as many as asked. Status (1F801824h): data-out
//! FIFO empty, busy while data is owed, DMA requests as enabled by control bits 30 and 29.

use crate::{Component, Lane, Reader, Trace, Writer};

#[derive(Default, Clone)]
pub struct Mdec {
    remaining: u32,
    control: u32,
}

impl Mdec {
    pub fn read(&self, off: u32) -> u32 {
        if off < 4 {
            return 0;
        }
        let mut s = 1 << 31;
        if self.remaining > 0 {
            s |= 1 << 29;
        }
        if self.control & (1 << 30) != 0 {
            s |= 1 << 28;
        }
        if self.control & (1 << 29) != 0 {
            s |= 1 << 27;
        }
        s | (self.remaining.wrapping_sub(1) & 0xFFFF)
    }

    pub fn write(&mut self, off: u32, v: u32, c: u64, trace: &mut Trace) {
        if off < 4 {
            return self.dma_write(v, c, trace);
        }
        if v & (1 << 31) != 0 {
            self.remaining = 0;
            trace.point(Lane::Mdec, c, "reset", || "MDEC reset".into());
        }
        self.control = v;
    }

    pub fn dma_write(&mut self, w: u32, c: u64, trace: &mut Trace) {
        if self.remaining > 0 {
            self.remaining -= 1;
            return;
        }
        let (text, n) = match w >> 29 {
            1 => {
                let depth = ["4-bit", "8-bit", "24-bit", "15-bit"][((w >> 27) & 3) as usize];
                (format!("MDEC decode macroblocks: {} words of data, {depth} output", w & 0xFFFF), w & 0xFFFF)
            }
            2 => {
                let both = w & 1 != 0;
                let which = if both { "luma and chroma" } else { "luma" };
                (format!("MDEC set quant tables ({which})"), if both { 32 } else { 16 })
            }
            3 => ("MDEC set scale table".to_string(), 32),
            n => (format!("MDEC command {n}: nothing"), 0),
        };
        self.remaining = n;
        trace.point(Lane::Mdec, c, "command", || text);
    }

    pub fn dma_read(&mut self) -> u32 {
        0
    }
}

impl Component for Mdec {
    fn save(&self, w: &mut Writer) {
        w.u32(self.remaining);
        w.u32(self.control);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.remaining = r.u32();
        self.control = r.u32();
    }
}
```

`cdrom.rs`:

```rust
//! CD-ROM controller with no disc, enough for a BIOS to boot past it. Registers 1F801800h-03h,
//! banked by the index (1800h bits 0-1). A command (1801h, index 0) with its parameters (1802h)
//! is answered later by one or two interrupts (INT3 "acknowledged", then INT2 "done" or INT5
//! "error"), each with response bytes (read at 1801h). The next response waits until the
//! previous one is acknowledged (1803h, index 1). The status byte says "shell open": no disc.

use super::irq::{Irq, CDROM};
use super::timing::{CD_FIRST, CD_SECOND};
use crate::{Component, Lane, Reader, Trace, Writer};
use std::collections::VecDeque;

pub const STAT_NO_DISC: u8 = 0x10;

#[derive(Default, Clone)]
pub struct Cdrom {
    index: u8,
    params: Vec<u8>,
    response: VecDeque<u8>,
    ie: u8,
    flags: u8,
    /// (cycle it is due, INT number, bytes)
    queue: VecDeque<(u64, u8, Vec<u8>)>,
}

fn name(cmd: u8) -> &'static str {
    match cmd {
        0x01 => "GetStat",
        0x02 => "Setloc",
        0x06 => "ReadN",
        0x07 => "MotorOn",
        0x08 => "Stop",
        0x09 => "Pause",
        0x0A => "Init",
        0x0E => "Setmode",
        0x15 => "SeekL",
        0x16 => "SeekP",
        0x19 => "Test",
        0x1A => "GetID",
        0x1B => "ReadS",
        0x1E => "ReadTOC",
        _ => "(other)",
    }
}

impl Cdrom {
    pub fn read(&mut self, off: u32) -> u8 {
        match off {
            0 => {
                self.index
                    | (self.params.is_empty() as u8) << 3
                    | ((self.params.len() < 16) as u8) << 4
                    | (!self.response.is_empty() as u8) << 5
            }
            1 => self.response.pop_front().unwrap_or(0),
            3 => 0xE0 | if self.index & 1 == 0 { self.ie } else { self.flags },
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u8, c: u64, trace: &mut Trace) {
        match (off, self.index) {
            (0, _) => self.index = v & 3,
            (1, 0) => self.command(v, c, trace),
            (2, 0) => self.params.push(v),
            (2, 1) => self.ie = v & 0x1F,
            (3, 1) => {
                self.flags &= !(v & 0x1F);
                if v & 0x40 != 0 {
                    self.params.clear();
                }
            }
            _ => {}
        }
    }

    fn command(&mut self, cmd: u8, c: u64, trace: &mut Trace) {
        let p = std::mem::take(&mut self.params);
        trace.point(Lane::Cd, c, "command", || {
            if p.is_empty() {
                format!("CD-ROM command {}", name(cmd))
            } else {
                format!("CD-ROM command {} {:02X?}", name(cmd), p)
            }
        });
        let s = STAT_NO_DISC;
        let (first, second): (Vec<u8>, Option<(u8, Vec<u8>)>) = match cmd {
            0x19 if p.first() == Some(&0x20) => (vec![0x94, 0x09, 0x19, 0xC0], None),
            0x1A => (vec![s], Some((5, vec![0x08, 0x40, 0, 0, 0, 0, 0, 0]))),
            0x07..=0x0A => (vec![s], Some((2, vec![s]))),
            0x06 | 0x15 | 0x16 | 0x1B | 0x1E => {
                self.queue.push_back((c + CD_FIRST, 5, vec![s | 1, 0x80]));
                return;
            }
            _ => (vec![s], None),
        };
        self.queue.push_back((c + CD_FIRST, 3, first));
        if let Some((int, bytes)) = second {
            self.queue.push_back((c + CD_FIRST + CD_SECOND, int, bytes));
        }
    }

    /// Delivers the next due response once the previous one is acknowledged.
    pub fn tick(&mut self, irq: &mut Irq, c: u64, trace: &mut Trace) {
        if self.flags != 0 {
            return;
        }
        if matches!(self.queue.front(), Some((at, _, _)) if *at <= c) {
            let (_, int, bytes) = self.queue.pop_front().unwrap();
            trace.point(Lane::Cd, c, "response", || format!("CD-ROM INT{int} {:02X?}", bytes));
            self.response = bytes.into();
            self.flags = int;
            if self.flags & self.ie != 0 {
                irq.raise(CDROM, c, trace);
            }
        }
    }

    pub fn dma_read(&mut self) -> u32 {
        0
    }
}

impl Component for Cdrom {
    fn save(&self, w: &mut Writer) {
        w.u8(self.index);
        w.bytes(&self.params);
        w.bytes(&self.response.iter().copied().collect::<Vec<u8>>());
        w.u8(self.ie);
        w.u8(self.flags);
        w.u32(self.queue.len() as u32);
        for (at, int, bytes) in &self.queue {
            w.u64(*at);
            w.u8(*int);
            w.bytes(bytes);
        }
    }
    fn restore(&mut self, r: &mut Reader) {
        self.index = r.u8();
        self.params = r.bytes().to_vec();
        self.response = r.bytes().iter().copied().collect();
        self.ie = r.u8();
        self.flags = r.u8();
        let n = r.u32();
        self.queue = (0..n).map(|_| (r.u64(), r.u8(), r.bytes().to_vec())).collect();
    }
}
```

`pad.rs`:

```rust
//! SIO0, the pad and memory card port (1F801040h-4Fh), with nothing connected: a byte written to
//! JOY_DATA is "sent" in 8 bit times (JOY_BAUD cycles each, ESTIMATE) and FFh comes back, and no
//! device pulls /ACK, so there is no interrupt 7. JOY_STAT: bit 0 ready to send, 1 a byte
//! received, 2 sending finished, 7 /ACK, 9 interrupt. JOY_CTRL bit 4 acknowledges, bit 6 resets.
//! SIO1 (1F801050h-5Fh) reads 0.

use crate::{Component, Lane, Reader, Trace, Writer};

#[derive(Default, Clone)]
pub struct Pad {
    ctrl: u32,
    mode: u32,
    baud: u32,
    rx: Option<u8>,
    sending: bool,
    done_at: u64,
    irq_flag: bool,
}

impl Pad {
    pub fn read(&mut self, off: u32) -> u32 {
        match off {
            0 => self.rx.take().unwrap_or(0xFF) as u32,
            4 => 1 | (self.rx.is_some() as u32) << 1 | ((!self.sending) as u32) << 2 | (self.irq_flag as u32) << 9,
            8 => self.mode,
            0xA => self.ctrl,
            0xE => self.baud,
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u32, c: u64, trace: &mut Trace) {
        match off {
            0 => {
                self.sending = true;
                self.done_at = c + (self.baud.max(1) as u64) * 8;
                let b = v & 0xFF;
                trace.point(Lane::Pad, c, "send", || format!("SIO0 sent {b:02X}h: nothing connected answers"));
            }
            8 => self.mode = v & 0xFFFF,
            0xA => {
                self.ctrl = v & 0xFFFF;
                if v & 0x10 != 0 {
                    self.irq_flag = false;
                }
                if v & 0x40 != 0 {
                    self.rx = None;
                    self.sending = false;
                }
            }
            0xE => self.baud = v & 0xFFFF,
            _ => {}
        }
    }

    pub fn tick(&mut self, c: u64) {
        if self.sending && c >= self.done_at {
            self.sending = false;
            self.rx = Some(0xFF);
        }
    }
}

impl Component for Pad {
    fn save(&self, w: &mut Writer) {
        for v in [self.ctrl, self.mode, self.baud] {
            w.u32(v);
        }
        w.opt_u32(self.rx.map(u32::from));
        w.bool(self.sending);
        w.u64(self.done_at);
        w.bool(self.irq_flag);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.ctrl = r.u32();
        self.mode = r.u32();
        self.baud = r.u32();
        self.rx = r.opt_u32().map(|v| v as u8);
        self.sending = r.bool();
        self.done_at = r.u64();
        self.irq_flag = r.bool();
    }
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Add SPU, MDEC, CD-ROM and pad port stubs: they report what they are asked, with no disc and no pad"
```

### Task 8: DMA

**Files:**
- Create: `crates/necro-vm/src/psx/dma.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs` (`pub mod dma;`)

**Interfaces:**
- Consumes: `Gpu`, `Spu`, `Mdec`, `Cdrom`, `Irq`, `PagedMem`.
- Produces:
  - `dma::NAMES`
  - `Ports<'a> { ram, gpu, spu, mdec, cd }`, all `&'a mut`
  - `Dma { pub ch: [Channel; 7], pub dpcr, pub dicr }` with `Default`:
    - `read(off) -> u32`, `write(off, v, &mut Irq, c, trace)`
    - `active(c, trace) -> Option<(usize, bool)>`, where the bool says the channel started this cycle
    - `step(n, &mut Ports, c, trace) -> bool`, true when the transfer is done
    - `finish(n, &mut Irq, c, trace)`
  - `Component`

- [ ] **Step 1: Write the failing tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::irq::DMA as IRQ_DMA;

    struct Rig {
        dma: Dma,
        ram: PagedMem,
        gpu: Gpu,
        spu: Spu,
        mdec: Mdec,
        cd: Cdrom,
        irq: Irq,
        t: Trace,
    }

    impl Rig {
        fn new() -> Rig {
            Rig {
                dma: Dma::default(),
                ram: PagedMem::new(2 << 20),
                gpu: Gpu::new(),
                spu: Spu::new(),
                mdec: Mdec::default(),
                cd: Cdrom::default(),
                irq: Irq::default(),
                t: Trace::on(),
            }
        }
        fn w(&mut self, off: u32, v: u32) {
            self.dma.write(off, v, &mut self.irq, 0, &mut self.t);
        }
        /// Runs until no channel wants the bus; returns the cycles used.
        fn run(&mut self) -> u64 {
            let mut c = 0;
            while let Some((n, _)) = self.dma.active(c, &mut self.t) {
                let mut p = Ports { ram: &mut self.ram, gpu: &mut self.gpu, spu: &mut self.spu, mdec: &mut self.mdec, cd: &mut self.cd };
                if self.dma.step(n, &mut p, c, &mut self.t) {
                    self.dma.finish(n, &mut self.irq, c, &mut self.t);
                }
                c += 1;
                assert!(c < 100_000, "DMA never finished");
            }
            c
        }
    }

    #[test]
    fn otc_clears_an_ordering_table_backwards() {
        let mut r = Rig::new();
        r.w(0x70, 0x0765_4321 | (8 << 24));
        r.w(0x60, 0x100 + 7 * 4);
        r.w(0x64, 8);
        r.w(0x68, 0x1100_0000);
        assert_eq!(r.run(), 8);
        assert_eq!(r.ram.read32(0x100), 0x00FF_FFFF);
        assert_eq!(r.ram.read32(0x104), 0x100);
        assert_eq!(r.ram.read32(0x11C), 0x118);
        assert_eq!(r.dma.read(0x68) & (1 << 24), 0, "done");
        assert_eq!(r.dma.read(0x68) & 2, 2, "OTC always steps backwards");
    }

    #[test]
    fn a_gpu_linked_list_sends_its_nodes_words() {
        let mut r = Rig::new();
        r.ram.write32(0x1000, (1 << 24) | 0x2000);
        r.ram.write32(0x1004, 0xE300_0000);
        r.ram.write32(0x2000, 0x00FF_FFFF);
        r.w(0x70, 0x0765_4321 | (8 << 8));
        r.w(0x74, (1 << 23) | (1 << 18)); // DMA2 interrupt enabled, master enabled
        r.w(0x20, 0x1000);
        r.w(0x24, 0);
        r.w(0x28, 0x0100_0401);
        assert_eq!(r.run(), 3, "header, one word, last header");
        assert!(r.t.points.iter().any(|p| p.text == "Drawing area top left (0,0)"));
        assert_ne!(r.dma.read(0x74) & (1 << 26), 0, "DMA2 flag");
        assert_ne!(r.dma.read(0x74) & (1 << 31), 0, "master flag");
        assert_eq!(r.irq.stat, 1 << IRQ_DMA);
        r.w(0x74, (1 << 23) | (1 << 18) | (1 << 26)); // writing 1 clears the flag
        assert_eq!(r.dma.read(0x74) & ((1 << 26) | (1 << 31)), 0);
    }

    #[test]
    fn request_mode_moves_blocks_and_counts_them_down() {
        let mut r = Rig::new();
        for k in 0..8 {
            r.ram.write32(0x3000 + 4 * k, 0x1111_1111 * k as u32);
        }
        r.w(0x70, 0x0765_4321 | (8 << 16)); // DMA4, SPU
        r.w(0x40, 0x3000);
        r.w(0x44, (2 << 16) | 4);
        r.w(0x48, 0x0100_0201);
        assert_eq!(r.run(), 8);
        assert_eq!(r.dma.read(0x44) >> 16, 0, "blocks counted down");
        assert_eq!(r.spu.ram.read32(4), 0x1111_1111);
    }

    #[test]
    fn the_higher_priority_channel_goes_first() {
        let mut r = Rig::new();
        r.w(0x70, (8 | 3) << 8 | (8 | 1) << 24); // DMA2 priority 3, DMA6 priority 1
        r.w(0x20, 0x100);
        r.w(0x24, 4);
        r.w(0x28, 0x1100_0001); // DMA2 manual, from RAM
        r.w(0x60, 0x200);
        r.w(0x64, 4);
        r.w(0x68, 0x1100_0000);
        assert_eq!(r.dma.active(0, &mut r.t), Some((6, true)));
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm dma`
Expected: compile errors.

- [ ] **Step 3: Implement**

```rust
//! The 7 DMA channels: 0 MDEC in, 1 MDEC out, 2 GPU, 3 CD-ROM, 4 SPU, 5 PIO, 6 OTC (ordering
//! table clear). Each has MADR (address), BCR (size) and CHCR (control) at 1F801080h + 10h*n;
//! DPCR (1F8010F0h) enables channels and sets priorities, DICR (1F8010F4h) their interrupts.
//! CHCR: bit 0 from RAM, bit 1 step backwards, bits 9-10 sync mode (0 all at once, 1 blocks as
//! the device asks, 2 linked list), bit 24 busy, bit 28 start (mode 0). A linked list (GPU) is
//! nodes of a header (word count in bits 24-31, next node in 0-23, end when bit 23 is set) and
//! that many words. OTC writes, from MADR down, the address of the word below; the last is
//! FFFFFFh. While a channel runs it owns the bus: one word per cycle (ESTIMATE), and the CPU waits
//! for any bus access it needs. Devices are always ready in this machine.

use super::cdrom::Cdrom;
use super::gpu::Gpu;
use super::irq::{Irq, DMA};
use super::mdec::Mdec;
use super::spu::Spu;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub const NAMES: [&str; 7] = ["MDEC in", "MDEC out", "GPU", "CD-ROM", "SPU", "PIO", "OTC"];

#[derive(Default, Clone, Copy)]
pub struct Channel {
    pub madr: u32,
    pub bcr: u32,
    pub chcr: u32,
    started: bool,
    remaining: u32,
    blocks: u32,
    in_node: bool,
    node_addr: u32,
    next: u32,
}

/// What DMA moves words to and from.
pub struct Ports<'a> {
    pub ram: &'a mut PagedMem,
    pub gpu: &'a mut Gpu,
    pub spu: &'a mut Spu,
    pub mdec: &'a mut Mdec,
    pub cd: &'a mut Cdrom,
}

impl Ports<'_> {
    fn to_device(&mut self, n: usize, w: u32, c: u64, trace: &mut Trace) {
        match n {
            0 => self.mdec.dma_write(w, c, trace),
            2 => self.gpu.gp0(w, c, trace),
            4 => self.spu.dma_write(w),
            _ => {}
        }
    }
    fn from_device(&mut self, n: usize) -> u32 {
        match n {
            1 => self.mdec.dma_read(),
            2 => self.gpu.gpuread(),
            3 => self.cd.dma_read(),
            4 => self.spu.dma_read(),
            _ => 0,
        }
    }
}

pub struct Dma {
    pub ch: [Channel; 7],
    pub dpcr: u32,
    pub dicr: u32,
}

impl Default for Dma {
    fn default() -> Self {
        Dma { ch: Default::default(), dpcr: 0x0765_4321, dicr: 0 }
    }
}

impl Dma {
    pub fn read(&self, off: u32) -> u32 {
        match off {
            0x70 => self.dpcr,
            0x74 => self.dicr,
            o if o < 0x70 => {
                let ch = &self.ch[(o >> 4) as usize];
                match o & 0xF {
                    0 => ch.madr,
                    4 => ch.bcr,
                    8 => ch.chcr,
                    _ => 0,
                }
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u32, irq: &mut Irq, c: u64, trace: &mut Trace) {
        match off {
            0x70 => self.dpcr = v,
            0x74 => {
                let flags = self.dicr & 0x7F00_0000 & !(v & 0x7F00_0000);
                self.dicr = (v & 0x00FF_803F) | flags;
                self.update(irq, c, trace);
            }
            o if o < 0x70 => {
                let n = (o >> 4) as usize;
                let ch = &mut self.ch[n];
                match o & 0xF {
                    0 => ch.madr = v & 0xFF_FFFF,
                    4 => ch.bcr = v,
                    8 => ch.chcr = if n == 6 { (v & 0x5100_0000) | 2 } else { v },
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn wants(&self, n: usize) -> bool {
        let ch = &self.ch[n];
        let go = (ch.chcr >> 9) & 3 != 0 || ch.chcr & (1 << 28) != 0 || ch.started;
        self.dpcr & (8 << (n * 4)) != 0 && ch.chcr & (1 << 24) != 0 && go
    }

    /// The channel that owns the bus this cycle, the highest priority one (lowest DPCR value; on
    /// a tie, the higher channel), and whether it starts now.
    pub fn active(&mut self, c: u64, trace: &mut Trace) -> Option<(usize, bool)> {
        let mut best: Option<(u32, usize)> = None;
        for n in 0..7 {
            if self.wants(n) {
                let p = (self.dpcr >> (n * 4)) & 7;
                if best.is_none_or(|(bp, _)| p <= bp) {
                    best = Some((p, n));
                }
            }
        }
        let (_, n) = best?;
        let new = !self.ch[n].started;
        if new {
            self.start(n, c, trace);
        }
        Some((n, new))
    }

    fn start(&mut self, n: usize, c: u64, trace: &mut Trace) {
        let ch = &mut self.ch[n];
        ch.started = true;
        ch.chcr &= !(1 << 28);
        let mode = (ch.chcr >> 9) & 3;
        let size = if ch.bcr & 0xFFFF == 0 { 0x1_0000 } else { ch.bcr & 0xFFFF };
        match mode {
            0 => {
                ch.remaining = size;
                ch.blocks = 1;
            }
            1 => {
                ch.remaining = ch.bcr & 0xFFFF;
                ch.blocks = ch.bcr >> 16;
            }
            _ => ch.in_node = false,
        }
        let (madr, bcr, dir) = (ch.madr, ch.bcr, if ch.chcr & 1 != 0 { "from RAM" } else { "to RAM" });
        trace.point(Lane::Dma(n as u8), c, "start", || match mode {
            0 => format!("DMA{n} {} start: {size} words {dir} at {madr:06X}", NAMES[n]),
            1 => format!("DMA{n} {} start: {} blocks of {} words {dir} at {madr:06X}", NAMES[n], bcr >> 16, bcr & 0xFFFF),
            _ => format!("DMA{n} {} start: linked list at {madr:06X}", NAMES[n]),
        });
    }

    /// Moves one word of channel `n` (or reads one linked-list header); true when it is done.
    pub fn step(&mut self, n: usize, p: &mut Ports, c: u64, trace: &mut Trace) -> bool {
        let ch = &mut self.ch[n];
        let from_ram = ch.chcr & 1 != 0;
        trace.span(Lane::Dma(n as u8), c, "transfer", 1, || {
            format!("DMA{n} {} {}", NAMES[n], if from_ram { "from RAM" } else { "to RAM" })
        });
        if (ch.chcr >> 9) & 3 == 2 {
            if !ch.in_node {
                let h = p.ram.read32((ch.madr & 0x1F_FFFC) as usize);
                ch.remaining = h >> 24;
                ch.next = h & 0xFF_FFFF;
                ch.node_addr = ch.madr.wrapping_add(4) & 0xFF_FFFF;
                ch.in_node = true;
                let (madr, words) = (ch.madr, ch.remaining);
                trace.point(Lane::Dma(n as u8), c, "node", || format!("DMA{n} linked list node {madr:06X}: {words} words"));
                if ch.remaining > 0 {
                    return false;
                }
            } else {
                let w = p.ram.read32((ch.node_addr & 0x1F_FFFC) as usize);
                ch.node_addr = ch.node_addr.wrapping_add(4) & 0xFF_FFFF;
                ch.remaining -= 1;
                let more = ch.remaining > 0;
                p.to_device(n, w, c, trace);
                if more {
                    return false;
                }
            }
            let ch = &mut self.ch[n];
            ch.in_node = false;
            ch.madr = ch.next;
            return ch.next & 0x80_0000 != 0;
        }
        if ch.remaining == 0 {
            return true;
        }
        let a = (ch.madr & 0x1F_FFFC) as usize;
        if from_ram {
            let w = p.ram.read32(a);
            p.to_device(n, w, c, trace);
        } else {
            let w = if n == 6 {
                if ch.remaining == 1 { 0xFF_FFFF } else { ch.madr.wrapping_sub(4) & 0x1F_FFFF }
            } else {
                p.from_device(n)
            };
            p.ram.write32(a, w);
        }
        let ch = &mut self.ch[n];
        ch.madr = if ch.chcr & 2 != 0 { ch.madr.wrapping_sub(4) } else { ch.madr.wrapping_add(4) } & 0xFF_FFFF;
        ch.remaining -= 1;
        if ch.remaining == 0 {
            ch.blocks = ch.blocks.saturating_sub(1);
            if (ch.chcr >> 9) & 3 == 1 {
                ch.bcr = (ch.bcr & 0xFFFF) | (ch.blocks << 16);
            }
            if ch.blocks == 0 {
                return true;
            }
            ch.remaining = ch.bcr & 0xFFFF;
        }
        false
    }

    pub fn finish(&mut self, n: usize, irq: &mut Irq, c: u64, trace: &mut Trace) {
        let ch = &mut self.ch[n];
        ch.chcr &= !(1 << 24);
        ch.started = false;
        trace.point(Lane::Dma(n as u8), c, "done", || format!("DMA{n} {} done", NAMES[n]));
        if self.dicr & (1 << (16 + n)) != 0 {
            self.dicr |= 1 << (24 + n);
        }
        self.update(irq, c, trace);
    }

    /// DICR bit 31: forced (bit 15), or enabled (bit 23) with a flagged channel whose interrupt is
    /// enabled. Raises IRQ 3 when it goes on.
    fn update(&mut self, irq: &mut Irq, c: u64, trace: &mut Trace) {
        let d = self.dicr;
        let on = d & (1 << 15) != 0 || (d & (1 << 23) != 0 && (d >> 16) & (d >> 24) & 0x7F != 0);
        let was = d & (1 << 31) != 0;
        if on {
            self.dicr |= 1 << 31;
        } else {
            self.dicr &= !(1 << 31);
        }
        if on && !was {
            irq.raise(DMA, c, trace);
        }
    }
}

impl Component for Dma {
    fn save(&self, w: &mut Writer) {
        for ch in &self.ch {
            for v in [ch.madr, ch.bcr, ch.chcr, ch.remaining, ch.blocks, ch.node_addr, ch.next] {
                w.u32(v);
            }
            w.bool(ch.started);
            w.bool(ch.in_node);
        }
        w.u32(self.dpcr);
        w.u32(self.dicr);
    }
    fn restore(&mut self, r: &mut Reader) {
        for ch in &mut self.ch {
            ch.madr = r.u32();
            ch.bcr = r.u32();
            ch.chcr = r.u32();
            ch.remaining = r.u32();
            ch.blocks = r.u32();
            ch.node_addr = r.u32();
            ch.next = r.u32();
            ch.started = r.bool();
            ch.in_node = r.bool();
        }
        self.dpcr = r.u32();
        self.dicr = r.u32();
    }
}
```

`Option::is_none_or` needs Rust 1.82. If the toolchain is older, use `best.map_or(true, |(bp, _)| p <= bp)`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm dma`
Expected: 4 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Add the seven DMA channels: blocks, requests, GPU linked lists and ordering table clears"
```

### Task 9: the bus and memory control (`System`)

**Files:**
- Create: `crates/necro-vm/src/psx/memctrl.rs`, `crates/necro-vm/src/psx/bus.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs` (`pub mod bus; pub mod memctrl;`)

**Interfaces:**
- Consumes: every device from Tasks 4–8.
- Produces:
  - `bus::physical(u32) -> u32`
  - `Owner::{Idle, Cpu, Dma(u8)}`
  - `Happened { irq_raised: u16, dma_started: u8, gp0: Option<u8>, gp1: Option<u8>, unmapped: Option<u32>, sideload: bool }`
  - `System`:
    - fields: `pub cycle`, `pub ram`, `pub bios`, `pub memctrl`, `pub irq`, `pub timers`, `pub video`, `pub dma`, `pub gpu`, `pub spu`, `pub mdec`, `pub cd`, `pub pad`, `pub cache_ctrl`, `pub open_bus`, `pub owner`, `pub happened`
    - `new(bios: Vec<u8>)`
    - `read(addr, size, trace) -> (value, cycles)`, `write(addr, size, value, mask, trace) -> cycles`
    - `tick(trace)`, called before the CPU; `end_tick(trace)`, called after it
    - `dma_active() -> bool`, `cpu_bus(trace, what)`
  - `Component`, which saves everything except RAM, VRAM, sound RAM and the BIOS.

- [ ] **Step 1: Write the failing tests** (bottom of `bus.rs`)

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn sys() -> System {
        System::new(vec![])
    }

    #[test]
    fn ram_is_mirrored_in_every_segment() {
        let mut s = sys();
        let mut t = Trace::default();
        s.write(0x8000_0010, 4, 0xCAFE_F00D, 0xFFFF_FFFF, &mut t);
        assert_eq!(s.read(0xA000_0010, 4, &mut t).0, 0xCAFE_F00D);
        assert_eq!(s.read(0x0020_0010, 4, &mut t).0, 0xCAFE_F00D, "2 MB mirrors up to 8 MB");
        assert_eq!(s.read(0x8000_0011, 1, &mut t).0, 0xF0);
        assert_eq!(s.read(0x8000_0010, 4, &mut t).1, timing::RAM_READ);
    }

    #[test]
    fn masked_writes_change_only_their_bytes() {
        let mut s = sys();
        let mut t = Trace::default();
        s.write(0x100, 4, 0x1122_3344, 0xFFFF_FFFF, &mut t);
        s.write(0x100, 4, 0xAABB_0000, 0xFFFF_0000, &mut t);
        assert_eq!(s.read(0x100, 4, &mut t).0, 0xAABB_3344);
    }

    #[test]
    fn bios_and_expansion() {
        let mut s = System::new(vec![0x78, 0x56, 0x34, 0x12]);
        let mut t = Trace::default();
        assert_eq!(s.read(0xBFC0_0000, 4, &mut t).0, 0x1234_5678);
        assert_eq!(s.read(0x1F00_0084, 1, &mut t).0, 0xFF, "no expansion ROM");
        s.write(0xBFC0_0000, 4, 0, 0xFFFF_FFFF, &mut t); // ROM: ignored
        assert_eq!(s.read(0xBFC0_0000, 4, &mut t).0, 0x1234_5678);
    }

    #[test]
    fn unmapped_accesses_are_flagged_and_read_the_open_bus() {
        let mut s = sys();
        let mut t = Trace::on();
        s.write(0x8000_0000, 4, 0x5A5A_5A5A, 0xFFFF_FFFF, &mut t);
        s.read(0x8000_0000, 4, &mut t);
        assert_eq!(s.read(0x1F90_0000, 4, &mut t).0, 0x5A5A_5A5A);
        s.write(0x1F90_0004, 4, 1, 0xFFFF_FFFF, &mut t);
        assert_eq!(s.happened.unmapped, Some(0x1F90_0004));
        assert_eq!(t.points.last().unwrap().text, "write to unmapped address 1F900004");
    }

    #[test]
    fn io_registers_reach_their_devices() {
        let mut s = sys();
        let mut t = Trace::default();
        s.write(0x1F80_1074, 4, 0x7FF, 0xFFFF_FFFF, &mut t);
        assert_eq!(s.read(0x1F80_1074, 4, &mut t).0, 0x7FF);
        assert_ne!(s.read(0x1F80_1814, 4, &mut t).0 & (1 << 26), 0, "GPUSTAT");
        s.write(0x1F80_1C00 + 0x1AA, 2, 0x20, 0xFFFF, &mut t);
        assert_eq!(s.read(0x1F80_1C00 + 0x1AE, 2, &mut t).0 & 0x3F, 0x20, "SPUSTAT");
        s.write(0x1F80_1110, 2, 0x1234, 0xFFFF, &mut t); // T1_COUNT
        assert_eq!(s.read(0x1F80_1110, 4, &mut t).0, 0x1234);
        assert_eq!(s.read(0x1F80_1060, 4, &mut t).0, 0xB88, "RAM_SIZE");
    }

    #[test]
    fn dma_owns_the_bus_while_it_runs() {
        let mut s = sys();
        let mut t = Trace::on();
        s.write(0x1F80_10F0, 4, 0x0765_4321 | (8 << 24), 0xFFFF_FFFF, &mut t);
        s.write(0x1F80_10E0, 4, 0x100 + 3 * 4, 0xFFFF_FFFF, &mut t);
        s.write(0x1F80_10E4, 4, 4, 0xFFFF_FFFF, &mut t);
        s.write(0x1F80_10E8, 4, 0x1100_0000, 0xFFFF_FFFF, &mut t);
        s.tick(&mut t);
        assert_eq!(s.owner, Owner::Dma(6));
        assert_eq!(s.happened.dma_started, 1 << 6);
        assert!(s.dma_active());
        for _ in 0..3 {
            s.end_tick(&mut t);
            s.cycle += 1;
            s.tick(&mut t);
        }
        s.end_tick(&mut t);
        s.cycle += 1;
        s.tick(&mut t);
        assert_eq!(s.owner, Owner::Idle);
        assert_eq!(s.ram.read32(0x100), 0xFF_FFFF);
    }

    #[test]
    fn vblank_raises_its_interrupt() {
        let mut s = sys();
        let mut t = Trace::default();
        let mut raised = false;
        for _ in 0..571_213 {
            s.tick(&mut t);
            s.end_tick(&mut t);
            raised |= s.happened.irq_raised & 1 != 0;
            s.cycle += 1;
        }
        assert!(raised);
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm bus`
Expected: compile errors.

- [ ] **Step 3: Implement**

`memctrl.rs`:

```rust
//! Memory control (1F801000h-1F801023h): the base addresses of expansion areas 1 and 2, then the
//! delay and size registers of expansion 1, expansion 3, the BIOS ROM, the SPU, the CD-ROM and
//! expansion 2, and the common delay; and RAM_SIZE (1F801060h). They start as the BIOS leaves
//! them, so a program loaded without a BIOS sees the usual values. Only the delays are used
//! (timing::device_access).

use crate::{Component, Reader, Writer};

pub const EXP1: usize = 2;
pub const EXP3: usize = 3;
pub const BIOS: usize = 4;
pub const SPU: usize = 5;
pub const CDROM: usize = 6;
pub const EXP2: usize = 7;

#[derive(Clone)]
pub struct MemCtrl {
    pub regs: [u32; 9],
    pub ram_size: u32,
}

impl Default for MemCtrl {
    fn default() -> Self {
        MemCtrl {
            regs: [
                0x1F00_0000, 0x1F80_2000, 0x0013_243F, 0x0000_3022, 0x0013_243F, 0x2009_31E1, 0x0002_0843,
                0x0007_0777, 0x0003_1125,
            ],
            ram_size: 0xB88,
        }
    }
}

impl MemCtrl {
    pub fn read(&self, off: u32) -> u32 {
        if off == 0x60 { self.ram_size } else { self.regs.get(off as usize / 4).copied().unwrap_or(0) }
    }
    pub fn write(&mut self, off: u32, v: u32) {
        if off == 0x60 {
            self.ram_size = v;
        } else if let Some(r) = self.regs.get_mut(off as usize / 4) {
            *r = v;
        }
    }
    pub fn delay(&self, i: usize) -> u32 {
        self.regs[i]
    }
}

impl Component for MemCtrl {
    fn save(&self, w: &mut Writer) {
        self.regs.iter().for_each(|&v| w.u32(v));
        w.u32(self.ram_size);
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u32();
        }
        self.ram_size = r.u32();
    }
}
```

`bus.rs`:

```rust
//! Everything outside the CPU, and the bus between them. Addresses are physical after masking
//! the segment (KUSEG, KSEG0 and KSEG1 all see the same 512 MB; KSEG2 only has the cache
//! control register at FFFE0130h). The map:
//!
//! - 00000000h main RAM, 2 MB, mirrored up to 8 MB
//! - 1F000000h expansion 1 (8 MB): nothing there, reads FFh
//! - 1F801000h I/O: memory control, pad (SIO0), interrupts, DMA, timers, CD-ROM, GPU, MDEC, SPU
//! - 1F802000h expansion 2: nothing, except the POST display at 1F802041h
//! - 1FC00000h BIOS ROM, 512 KB
//!
//! The scratchpad (1F800000h, 1 KB) is inside the CPU (see cpu). Unmapped reads give the last
//! value on the bus (open bus); unmapped writes are flagged (a breakpoint can stop on them).
//! Every cycle, `tick` runs the devices (video, timers, CD-ROM, pad) and DMA, which owns the bus
//! while it moves words; the CPU then ticks; `end_tick` gathers what happened for breakpoints.

use super::cdrom::Cdrom;
use super::dma::{Dma, Ports, NAMES as DMA_NAMES};
use super::gpu::Gpu;
use super::irq::{self, Irq};
use super::mdec::Mdec;
use super::memctrl::{self, MemCtrl};
use super::pad::Pad;
use super::spu::Spu;
use super::timers::Timers;
use super::timing;
use super::video::Video;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub fn physical(addr: u32) -> u32 {
    if addr >= 0xC000_0000 { addr } else { addr & 0x1FFF_FFFF }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Idle,
    Cpu,
    Dma(u8),
}

/// What happened this cycle, for breakpoints.
#[derive(Clone, Default, Debug)]
pub struct Happened {
    pub irq_raised: u16,
    pub dma_started: u8,
    pub gp0: Option<u8>,
    pub gp1: Option<u8>,
    pub unmapped: Option<u32>,
    pub sideload: bool,
}

pub struct System {
    pub cycle: u64,
    pub ram: PagedMem,
    pub bios: Vec<u8>,
    pub memctrl: MemCtrl,
    pub irq: Irq,
    pub timers: Timers,
    pub video: Video,
    pub dma: Dma,
    pub gpu: Gpu,
    pub spu: Spu,
    pub mdec: Mdec,
    pub cd: Cdrom,
    pub pad: Pad,
    pub cache_ctrl: u32,
    pub open_bus: u32,
    pub owner: Owner,
    pub happened: Happened,
    dma_wait: u32,
}

enum Region {
    Ram(usize),
    Exp1,
    Io(u32),
    Exp2(u32),
    Bios(usize),
    CacheCtrl,
    Unmapped,
}

fn region(p: u32) -> Region {
    match p {
        0x0000_0000..=0x007F_FFFF => Region::Ram((p & 0x1F_FFFF) as usize),
        0x1F00_0000..=0x1F7F_FFFF => Region::Exp1,
        0x1F80_1000..=0x1F80_1FFF => Region::Io(p - 0x1F80_1000),
        0x1F80_2000..=0x1F80_3FFF => Region::Exp2(p - 0x1F80_2000),
        0x1FC0_0000..=0x1FC7_FFFF => Region::Bios((p & 0x7_FFFF) as usize),
        0xFFFE_0130 => Region::CacheCtrl,
        _ => Region::Unmapped,
    }
}

fn ones(size: u32) -> u32 {
    if size >= 4 { 0xFFFF_FFFF } else { (1 << (8 * size)) - 1 }
}

impl System {
    pub fn new(bios: Vec<u8>) -> System {
        System {
            cycle: 0,
            ram: PagedMem::new(2 << 20),
            bios,
            memctrl: MemCtrl::default(),
            irq: Irq::default(),
            timers: Timers::default(),
            video: Video::default(),
            dma: Dma::default(),
            gpu: Gpu::new(),
            spu: Spu::new(),
            mdec: Mdec::default(),
            cd: Cdrom::default(),
            pad: Pad::default(),
            cache_ctrl: 0,
            open_bus: 0,
            owner: Owner::Idle,
            happened: Happened::default(),
            dma_wait: 0,
        }
    }

    /// Reads `size` bytes (1, 2 or 4, aligned) at a CPU address: the value and the cycles taken.
    pub fn read(&mut self, addr: u32, size: u32, trace: &mut Trace) -> (u32, u32) {
        let (v, cycles) = match region(physical(addr)) {
            Region::Ram(a) => {
                let v = match size {
                    1 => self.ram.read8(a) as u32,
                    2 => self.ram.read16(a) as u32,
                    _ => self.ram.read32(a),
                };
                (v, timing::RAM_READ)
            }
            Region::Bios(a) => {
                let mut v = 0;
                for k in 0..size as usize {
                    v |= (self.bios.get(a + k).copied().unwrap_or(0) as u32) << (8 * k);
                }
                (v, timing::device_access(self.memctrl.delay(memctrl::BIOS), size))
            }
            Region::Exp1 => (ones(size), timing::device_access(self.memctrl.delay(memctrl::EXP1), size)),
            Region::Exp2(_) => (ones(size), timing::device_access(self.memctrl.delay(memctrl::EXP2), size)),
            Region::Io(off) => self.io_read(off, size, trace),
            Region::CacheCtrl => (self.cache_ctrl, 1),
            Region::Unmapped => {
                self.flag_unmapped(addr, false, trace);
                (self.open_bus & ones(size), 1)
            }
        };
        self.open_bus = v;
        (v, cycles)
    }

    /// Writes `size` bytes (1, 2 or 4) at a CPU address; for RAM only the bytes in `mask` change
    /// (SWL/SWR). Returns the cycles taken.
    pub fn write(&mut self, addr: u32, size: u32, value: u32, mask: u32, trace: &mut Trace) -> u32 {
        self.open_bus = value;
        match region(physical(addr)) {
            Region::Ram(a) => {
                match size {
                    1 => self.ram.write8(a, value as u8),
                    2 => self.ram.write16(a, value as u16),
                    _ if mask == 0xFFFF_FFFF => self.ram.write32(a, value),
                    _ => {
                        for k in 0..4 {
                            if mask & (0xFF << (8 * k)) != 0 {
                                self.ram.write8(a + k, (value >> (8 * k)) as u8);
                            }
                        }
                    }
                }
                timing::RAM_WRITE
            }
            Region::Bios(_) => timing::device_access(self.memctrl.delay(memctrl::BIOS), size),
            Region::Exp1 => timing::device_access(self.memctrl.delay(memctrl::EXP1), size),
            Region::Exp2(off) => {
                if off == 0x41 {
                    let c = self.cycle;
                    trace.point(Lane::Bios, c, "post", || format!("POST display {:X}h", value & 0xF));
                }
                timing::device_access(self.memctrl.delay(memctrl::EXP2), size)
            }
            Region::Io(off) => self.io_write(off, size, value, trace),
            Region::CacheCtrl => {
                self.cache_ctrl = value;
                1
            }
            Region::Unmapped => {
                self.flag_unmapped(addr, true, trace);
                1
            }
        }
    }

    fn flag_unmapped(&mut self, addr: u32, write: bool, trace: &mut Trace) {
        self.happened.unmapped = Some(addr);
        let c = self.cycle;
        trace.point(Lane::Bus, c, "unmapped", || {
            format!("{} unmapped address {addr:08X}", if write { "write to" } else { "read from" })
        });
    }

    fn io_read(&mut self, off: u32, size: u32, trace: &mut Trace) -> (u32, u32) {
        let shift = (off & 3) * 8;
        let reg = off & !3;
        let io = timing::IO_ACCESS;
        match off {
            0x000..=0x023 | 0x060..=0x063 => (self.memctrl.read(reg) >> shift, io),
            0x040..=0x05F => (self.pad.read(off - 0x40), io),
            0x070..=0x077 => (self.irq.read(reg - 0x70) >> shift, io),
            0x080..=0x0FF => (self.dma.read(reg - 0x80) >> shift, io),
            0x100..=0x12F => (self.timers.read(reg - 0x100) >> shift, io),
            0x800..=0x803 => (self.cd.read(off - 0x800) as u32, timing::device_access(self.memctrl.delay(memctrl::CDROM), size)),
            0x810..=0x817 => (self.gpu.read(reg - 0x810, &self.video) >> shift, io),
            0x820..=0x827 => (self.mdec.read(reg - 0x820) >> shift, io),
            0xC00..=0xFFF => {
                let o = off - 0xC00;
                let v = self.spu.read(o) as u32 | if size == 4 { (self.spu.read(o + 2) as u32) << 16 } else { 0 };
                (v, timing::device_access(self.memctrl.delay(memctrl::SPU), size))
            }
            _ => {
                self.flag_unmapped(0x1F80_1000 + off, false, trace);
                (self.open_bus, io)
            }
        }
    }

    fn io_write(&mut self, off: u32, size: u32, value: u32, trace: &mut Trace) -> u32 {
        let c = self.cycle;
        let v = value << ((off & 3) * 8);
        let reg = off & !3;
        let io = timing::IO_ACCESS;
        match off {
            0x000..=0x023 | 0x060..=0x063 => self.memctrl.write(reg, v),
            0x040..=0x05F => self.pad.write(off - 0x40, value, c, trace),
            0x070..=0x077 => self.irq.write(reg - 0x70, v),
            0x080..=0x0FF => self.dma.write(reg - 0x80, v, &mut self.irq, c, trace),
            0x100..=0x12F => self.timers.write(reg - 0x100, v),
            0x800..=0x803 => {
                self.cd.write(off - 0x800, value as u8, c, trace);
                return timing::device_access(self.memctrl.delay(memctrl::CDROM), size);
            }
            0x810..=0x817 => self.gpu.write(reg - 0x810, v, c, trace),
            0x820..=0x827 => self.mdec.write(reg - 0x820, v, c, trace),
            0xC00..=0xFFF => {
                let o = off - 0xC00;
                self.spu.write(o, value as u16, c, trace);
                if size == 4 {
                    self.spu.write(o + 2, (value >> 16) as u16, c, trace);
                }
                return timing::device_access(self.memctrl.delay(memctrl::SPU), size);
            }
            _ => self.flag_unmapped(0x1F80_1000 + off, true, trace),
        }
        io
    }

    /// True when DMA owns the bus this cycle.
    pub fn dma_active(&self) -> bool {
        matches!(self.owner, Owner::Dma(_))
    }

    /// The CPU used the bus this cycle.
    pub fn cpu_bus(&mut self, trace: &mut Trace, what: &'static str) {
        self.owner = Owner::Cpu;
        let c = self.cycle;
        trace.span(Lane::Bus, c, "cpu", 0, || format!("CPU {what}"));
    }

    /// The devices' part of the cycle, before the CPU's.
    pub fn tick(&mut self, trace: &mut Trace) {
        let c = self.cycle;
        self.happened = Happened::default();
        self.video.tick(self.gpu.dot_divider(), self.gpu.vrange(), c, trace);
        if self.video.vblank_start {
            self.irq.raise(irq::VBLANK, c, trace);
        }
        self.timers.tick(&self.video, &mut self.irq, c, trace);
        self.cd.tick(&mut self.irq, c, trace);
        self.pad.tick(c);
        self.owner = Owner::Idle;
        if self.dma_wait > 0 {
            self.dma_wait -= 1;
            if let Some((n, _)) = self.dma.active(c, trace) {
                self.owner = Owner::Dma(n as u8);
            }
        } else if let Some((n, started)) = self.dma.active(c, trace) {
            if started {
                self.happened.dma_started |= 1 << n;
            }
            self.owner = Owner::Dma(n as u8);
            let mut ports = Ports { ram: &mut self.ram, gpu: &mut self.gpu, spu: &mut self.spu, mdec: &mut self.mdec, cd: &mut self.cd };
            if self.dma.step(n, &mut ports, c, trace) {
                self.dma.finish(n, &mut self.irq, c, trace);
            }
            self.dma_wait = timing::DMA_WORD - 1;
        }
        if let Owner::Dma(n) = self.owner {
            trace.span(Lane::Bus, c, "dma", n as u64 + 1, || format!("DMA{n} ({})", DMA_NAMES[n as usize]));
        }
    }

    /// After the CPU's part: what happened this cycle, for breakpoints.
    pub fn end_tick(&mut self, trace: &mut Trace) {
        let c = self.cycle;
        if self.gpu.take_irq() {
            self.irq.raise(irq::GPU, c, trace);
        }
        self.happened.gp0 = self.gpu.started0.take();
        self.happened.gp1 = self.gpu.started1.take();
        self.happened.irq_raised = self.irq.take_raised();
    }
}

impl Component for System {
    fn save(&self, w: &mut Writer) {
        w.u64(self.cycle);
        self.memctrl.save(w);
        self.irq.save(w);
        self.timers.save(w);
        self.video.save(w);
        self.dma.save(w);
        self.gpu.save(w);
        self.spu.save(w);
        self.mdec.save(w);
        self.cd.save(w);
        self.pad.save(w);
        w.u32(self.cache_ctrl);
        w.u32(self.open_bus);
        w.u8(match self.owner {
            Owner::Idle => 0,
            Owner::Cpu => 1,
            Owner::Dma(n) => 2 + n,
        });
        w.u32(self.dma_wait);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.cycle = r.u64();
        self.memctrl.restore(r);
        self.irq.restore(r);
        self.timers.restore(r);
        self.video.restore(r);
        self.dma.restore(r);
        self.gpu.restore(r);
        self.spu.restore(r);
        self.mdec.restore(r);
        self.cd.restore(r);
        self.pad.restore(r);
        self.cache_ctrl = r.u32();
        self.open_bus = r.u32();
        self.owner = match r.u8() {
            0 => Owner::Idle,
            1 => Owner::Cpu,
            n => Owner::Dma(n - 2),
        };
        self.dma_wait = r.u32();
        self.happened = Happened::default();
    }
}
```

In the DMA test, the OTC of 4 words takes 4 cycles. The first `tick` moves word 1, the loop moves
words 2–4 and finishes, and the last `tick` finds nothing to do: the owner is `Idle`. The
`irq_raised` mask reported by `end_tick` covers the whole cycle, because `take_raised` collects
every raise since the previous `end_tick`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm bus`
Expected: 7 passed. Run all crate tests too: `cargo test -p necro-vm`.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Wire the PlayStation's devices onto one bus with its memory map, access times and open bus"
```

## Phase C: the R3000A

### Task 10: decoding, disassembly and COP0

**Files:**
- Create: `crates/necro-vm/src/psx/cpu/mod.rs`, containing only `pub mod cop0; pub mod decode;` for now
- Create: `crates/necro-vm/src/psx/cpu/decode.rs`, `crates/necro-vm/src/psx/cpu/cop0.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs` (`pub mod cpu;`)

**Interfaces:**
- Produces:
  - `decode::REG`, `Instr(pub u32)`:
    - fields: `op`, `rs`, `rt`, `rd`, `shamt`, `funct`, `imm`, `simm`, `target`
    - predicates: `is_branch`, `is_muldiv_read`, `is_gte`
  - `decode::disasm(pc, word) -> String`
  - `Exc::{Int, AdEL, AdES, Ibe, Dbe, Sys, Bp, Ri, CpU, Ov}` with `name()`
  - `Cop0 { pub sr, pub cause, pub epc, pub badvaddr, other }` with:
    - `read(r)`, `write(r, v)`
    - `enter(exc, pc, delay, ce) -> vector`, `rfe()`
    - `irq(line: bool) -> bool`, which sets Cause bit 10 and says whether an interrupt is taken
    - `isolated() -> bool`
    - `Component`

- [ ] **Step 1: Write the failing tests**

`decode.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disassembles_in_necro_syntax() {
        assert_eq!(disasm(0, 0x2508_0004), "addiu $t0, $t0, 4");
        assert_eq!(disasm(0, 0), "nop");
        assert_eq!(disasm(0, 0x0100_0008), "jr $t0");
        assert_eq!(disasm(0, 0x8C88_FFFC), "lw $t0, -4($a0)");
        assert_eq!(disasm(0x8001_0008, (5 << 26) | (4 << 21) | (5 << 16) | 0xFFFD), "bne $a0, $a1, 0x80010000");
        assert_eq!(disasm(0x8001_0100, (2 << 26) | ((0x8001_0000 >> 2) & 0x03FF_FFFF)), "j 0x80010000");
        assert_eq!(disasm(0, (16 << 26) | (8 << 16) | (12 << 11)), "mfc0 $t0, $12");
        assert_eq!(disasm(0, 0x4200_0010), "rfe");
        assert_eq!(disasm(0, 0x0000_000C), "syscall");
        assert_eq!(disasm(0, (1 << 26) | (4 << 21) | (0x11 << 16) | 1), "bgezal $a0, 0x00000008");
        assert!(disasm(0, (18 << 26) | (1 << 25) | 0x18_0001).starts_with("cop2"));
    }

    #[test]
    fn classifies() {
        assert!(Instr(0x0100_0008).is_branch());
        assert!(Instr(0x1000_FFFF).is_branch());
        assert!(!Instr(0x2508_0004).is_branch());
        assert!(Instr(0x0000_5012).is_muldiv_read()); // mflo $t2
        assert!(Instr(18 << 26).is_gte());
        assert!(Instr(0x32 << 26).is_gte()); // lwc2
        assert!(!Instr(16 << 26).is_gte());
    }
}
```

`cop0.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_an_exception_saves_where_and_why() {
        let mut c = Cop0::default();
        c.sr = 0b0001; // interrupts on, kernel mode
        assert_eq!(c.enter(Exc::Sys, 0x8001_0010, false, 0), 0x8000_0080);
        assert_eq!(c.epc, 0x8001_0010);
        assert_eq!((c.cause >> 2) & 0x1F, 8);
        assert_eq!(c.sr & 0x3F, 0b0100, "the mode stack pushed: interrupts off");
        c.rfe();
        assert_eq!(c.sr & 0x3F, 0b0001);
    }

    #[test]
    fn in_a_delay_slot_epc_is_the_branch() {
        let mut c = Cop0::default();
        c.enter(Exc::Ov, 0x8001_0014, true, 0);
        assert_eq!(c.epc, 0x8001_0010);
        assert_ne!(c.cause & (1 << 31), 0);
        c.sr |= 1 << 22;
        assert_eq!(c.enter(Exc::Bp, 0, false, 0), 0xBFC0_0180, "BEV: the ROM vector");
    }

    #[test]
    fn interrupts_need_enable_mask_and_line() {
        let mut c = Cop0::default();
        assert!(!c.irq(true));
        c.sr = 1 | (1 << 10);
        assert!(c.irq(true));
        assert!(!c.irq(false));
        c.write(13, 1 << 8); // software interrupt 0, not enabled
        assert!(!c.irq(false));
        c.sr |= 1 << 8;
        assert!(c.irq(false));
        assert_eq!(c.read(15), 2, "PRId");
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm cpu`
Expected: compile errors.

- [ ] **Step 3: Implement**

`decode.rs`:

```rust
//! MIPS I instruction fields and a disassembler in necroassembler's syntax ($t0, branch targets
//! as addresses), for the pipeline view and trace texts.

pub const REG: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "s0", "s1",
    "s2", "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp", "ra",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instr(pub u32);

impl Instr {
    pub fn op(self) -> u32 {
        self.0 >> 26
    }
    pub fn rs(self) -> usize {
        ((self.0 >> 21) & 31) as usize
    }
    pub fn rt(self) -> usize {
        ((self.0 >> 16) & 31) as usize
    }
    pub fn rd(self) -> usize {
        ((self.0 >> 11) & 31) as usize
    }
    pub fn shamt(self) -> u32 {
        (self.0 >> 6) & 31
    }
    pub fn funct(self) -> u32 {
        self.0 & 63
    }
    pub fn imm(self) -> u32 {
        self.0 & 0xFFFF
    }
    pub fn simm(self) -> u32 {
        self.0 as i16 as i32 as u32
    }
    pub fn target(self) -> u32 {
        self.0 & 0x03FF_FFFF
    }
    /// Branches and jumps: the next instruction is in a delay slot.
    pub fn is_branch(self) -> bool {
        match self.op() {
            0 => matches!(self.funct(), 8 | 9),
            1..=7 => true,
            _ => false,
        }
    }
    /// MFHI and MFLO: they wait for a multiply or divide to finish.
    pub fn is_muldiv_read(self) -> bool {
        self.op() == 0 && matches!(self.funct(), 0x10 | 0x12)
    }
    /// GTE (COP2) instructions and LWC2/SWC2: not emulated yet.
    pub fn is_gte(self) -> bool {
        matches!(self.op(), 18 | 0x32 | 0x3A)
    }
}

pub fn disasm(pc: u32, w: u32) -> String {
    let i = Instr(w);
    let (rs, rt, rd) = (REG[i.rs()], REG[i.rt()], REG[i.rd()]);
    let simm = i.simm() as i32;
    let b = pc.wrapping_add(4).wrapping_add(i.simm() << 2);
    let mem = |name: &str| format!("{name} ${rt}, {simm}(${rs})");
    match i.op() {
        0 => match i.funct() {
            0 if w == 0 => "nop".into(),
            0 => format!("sll ${rd}, ${rt}, {}", i.shamt()),
            2 => format!("srl ${rd}, ${rt}, {}", i.shamt()),
            3 => format!("sra ${rd}, ${rt}, {}", i.shamt()),
            4 => format!("sllv ${rd}, ${rt}, ${rs}"),
            6 => format!("srlv ${rd}, ${rt}, ${rs}"),
            7 => format!("srav ${rd}, ${rt}, ${rs}"),
            8 => format!("jr ${rs}"),
            9 => format!("jalr ${rd}, ${rs}"),
            12 => "syscall".into(),
            13 => "break".into(),
            16 => format!("mfhi ${rd}"),
            17 => format!("mthi ${rs}"),
            18 => format!("mflo ${rd}"),
            19 => format!("mtlo ${rs}"),
            24 => format!("mult ${rs}, ${rt}"),
            25 => format!("multu ${rs}, ${rt}"),
            26 => format!("div ${rs}, ${rt}"),
            27 => format!("divu ${rs}, ${rt}"),
            f @ 32..=43 => {
                let n = ["add", "addu", "sub", "subu", "and", "or", "xor", "nor", "", "", "slt", "sltu"][(f - 32) as usize];
                if n.is_empty() { format!("reserved (special {f:02X}h)") } else { format!("{n} ${rd}, ${rs}, ${rt}") }
            }
            f => format!("reserved (special {f:02X}h)"),
        },
        1 => {
            let link = i.rt() & 0x1E == 0x10;
            let n = match (i.rt() & 1 != 0, link) {
                (false, false) => "bltz",
                (true, false) => "bgez",
                (false, true) => "bltzal",
                (true, true) => "bgezal",
            };
            format!("{n} ${rs}, 0x{b:08X}")
        }
        2 | 3 => {
            let t = (pc.wrapping_add(4) & 0xF000_0000) | (i.target() << 2);
            format!("{} 0x{t:08X}", if i.op() == 2 { "j" } else { "jal" })
        }
        4 => format!("beq ${rs}, ${rt}, 0x{b:08X}"),
        5 => format!("bne ${rs}, ${rt}, 0x{b:08X}"),
        6 => format!("blez ${rs}, 0x{b:08X}"),
        7 => format!("bgtz ${rs}, 0x{b:08X}"),
        8 => format!("addi ${rt}, ${rs}, {simm}"),
        9 => format!("addiu ${rt}, ${rs}, {simm}"),
        10 => format!("slti ${rt}, ${rs}, {simm}"),
        11 => format!("sltiu ${rt}, ${rs}, {simm}"),
        12 => format!("andi ${rt}, ${rs}, 0x{:X}", i.imm()),
        13 => format!("ori ${rt}, ${rs}, 0x{:X}", i.imm()),
        14 => format!("xori ${rt}, ${rs}, 0x{:X}", i.imm()),
        15 => format!("lui ${rt}, 0x{:X}", i.imm()),
        op @ 16..=19 => {
            let z = op - 16;
            if w & (1 << 25) != 0 {
                if z == 0 && i.funct() == 16 {
                    "rfe".into()
                } else {
                    format!("cop{z} 0x{:07X}", w & 0x1FF_FFFF)
                }
            } else {
                let n = match i.rs() {
                    0 => "mfc",
                    2 => "cfc",
                    4 => "mtc",
                    6 => "ctc",
                    _ => return format!("cop{z} 0x{:07X}", w & 0x3FF_FFFF),
                };
                format!("{n}{z} ${rt}, ${}", i.rd())
            }
        }
        0x20 => mem("lb"),
        0x21 => mem("lh"),
        0x22 => mem("lwl"),
        0x23 => mem("lw"),
        0x24 => mem("lbu"),
        0x25 => mem("lhu"),
        0x26 => mem("lwr"),
        0x28 => mem("sb"),
        0x29 => mem("sh"),
        0x2A => mem("swl"),
        0x2B => mem("sw"),
        0x2E => mem("swr"),
        op @ (0x30..=0x33 | 0x38..=0x3B) => {
            let n = if op < 0x38 { "lwc" } else { "swc" };
            format!("{n}{} ${}, {simm}(${rs})", op & 3, i.rt())
        }
        op => format!("reserved (opcode {op:02X}h)"),
    }
}
```

`cop0.rs`:

```rust
//! COP0, the system control coprocessor: Status (12: interrupt enable and mode stack in bits
//! 0-5, interrupt mask in 8-15, cache isolation in 16, boot vectors in 22), Cause (13: exception
//! code in 2-6, pending interrupts in 8-15 (bit 10 is the interrupt controller's line), branch
//! delay in 31), EPC (14), BadVaddr (8). An exception pushes the mode stack and jumps to 80000080h
//! (BFC00180h with BEV); RFE pops it.

use crate::{Component, Reader, Writer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exc {
    Int = 0,
    AdEL = 4,
    AdES = 5,
    Ibe = 6,
    Dbe = 7,
    Sys = 8,
    Bp = 9,
    Ri = 10,
    CpU = 11,
    Ov = 12,
}

impl Exc {
    pub fn name(self) -> &'static str {
        match self {
            Exc::Int => "interrupt",
            Exc::AdEL => "address error on load or fetch",
            Exc::AdES => "address error on store",
            Exc::Ibe => "bus error on fetch",
            Exc::Dbe => "bus error on data",
            Exc::Sys => "syscall",
            Exc::Bp => "break",
            Exc::Ri => "reserved instruction",
            Exc::CpU => "coprocessor unusable",
            Exc::Ov => "overflow",
        }
    }
}

#[derive(Clone, Default)]
pub struct Cop0 {
    pub sr: u32,
    pub cause: u32,
    pub epc: u32,
    pub badvaddr: u32,
    other: [u32; 16],
}

impl Cop0 {
    pub fn read(&self, r: usize) -> u32 {
        match r {
            8 => self.badvaddr,
            12 => self.sr,
            13 => self.cause,
            14 => self.epc,
            15 => 2,
            _ => self.other[r & 15],
        }
    }

    pub fn write(&mut self, r: usize, v: u32) {
        match r {
            12 => self.sr = v,
            13 => self.cause = (self.cause & !0x300) | (v & 0x300),
            8 | 14 | 15 => {}
            _ => self.other[r & 15] = v,
        }
    }

    /// Takes an exception at `pc` (in a branch delay slot: EPC is the branch); returns the
    /// vector.
    pub fn enter(&mut self, e: Exc, pc: u32, delay: bool, ce: u32) -> u32 {
        self.cause = (self.cause & !0xB000_007C) | ((e as u32) << 2) | ((ce & 3) << 28) | if delay { 1 << 31 } else { 0 };
        self.epc = if delay { pc.wrapping_sub(4) } else { pc };
        self.sr = (self.sr & !0x3F) | ((self.sr << 2) & 0x3F);
        if self.sr & (1 << 22) != 0 { 0xBFC0_0180 } else { 0x8000_0080 }
    }

    pub fn rfe(&mut self) {
        self.sr = (self.sr & !0x0F) | ((self.sr >> 2) & 0x0F);
    }

    /// Sets Cause bit 10 from the interrupt controller's line; true when an interrupt is taken.
    pub fn irq(&mut self, line: bool) -> bool {
        if line {
            self.cause |= 1 << 10;
        } else {
            self.cause &= !(1 << 10);
        }
        self.sr & 1 != 0 && self.sr & self.cause & 0xFF00 != 0
    }

    /// Status bit 16: stores go to the cache, not memory.
    pub fn isolated(&self) -> bool {
        self.sr & (1 << 16) != 0
    }
}

impl Component for Cop0 {
    fn save(&self, w: &mut Writer) {
        for v in [self.sr, self.cause, self.epc, self.badvaddr] {
            w.u32(v);
        }
        self.other.iter().for_each(|&v| w.u32(v));
    }
    fn restore(&mut self, r: &mut Reader) {
        self.sr = r.u32();
        self.cause = r.u32();
        self.epc = r.u32();
        self.badvaddr = r.u32();
        for v in &mut self.other {
            *v = r.u32();
        }
    }
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm cpu`
Expected: 5 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Decode and disassemble R3000A instructions, and add COP0's exceptions and interrupts"
```

### Task 11: instruction cache and write buffer

**Files:**
- Create: `crates/necro-vm/src/psx/cpu/icache.rs`, `crates/necro-vm/src/psx/cpu/wbuf.rs`
- Modify: `crates/necro-vm/src/psx/cpu/mod.rs` (`pub mod icache; pub mod wbuf;`)

**Interfaces:**
- Consumes: `System` (Task 9).
- Produces:
  - `icache::cached(pc, cache_ctrl) -> bool`
  - `ICache` with `new()`, `hit(pc)`, `word(pc)`, `fill(pc, &[u32])`, `invalidate(addr)` and `Component`
  - `WriteEntry { addr, size, value, mask }`
  - `WriteBuffer` with:
    - `default()`, `full()`, `is_empty()`, `push(e)`
    - `tick(&mut System, trace)`
    - `entries() -> impl Iterator<Item = &WriteEntry>`
    - `Component`

- [ ] **Step 1: Write the failing tests**

`icache.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_fill_from_the_missed_word_to_the_end() {
        let mut c = ICache::new();
        assert!(!c.hit(0x8001_0004));
        c.fill(0x8001_0004, &[11, 22, 33]);
        assert!(c.hit(0x8001_0004) && c.hit(0x8001_000C));
        assert!(!c.hit(0x8001_0000), "the word before the miss is not filled");
        assert_eq!(c.word(0x8001_0008), 22);
        assert!(!c.hit(0x8002_0004), "same line, other tag");
        c.invalidate(0x8001_0000);
        assert!(!c.hit(0x8001_0004));
    }

    #[test]
    fn only_kuseg_and_kseg0_are_cached_when_enabled() {
        assert!(cached(0x8001_0000, 1 << 11));
        assert!(cached(0x0001_0000, 1 << 11));
        assert!(!cached(0xA001_0000, 1 << 11));
        assert!(!cached(0x8001_0000, 0));
    }
}
```

`wbuf.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn entry(addr: u32, value: u32) -> WriteEntry {
        WriteEntry { addr, size: 4, value, mask: 0xFFFF_FFFF }
    }

    #[test]
    fn holds_four_and_drains_one_at_a_time() {
        let mut sys = System::new(vec![]);
        let mut t = Trace::default();
        let mut b = WriteBuffer::default();
        for k in 0..4 {
            b.push(entry(0x8000_0100 + 4 * k, k + 1));
        }
        assert!(b.full());
        b.tick(&mut sys, &mut t);
        assert!(!b.full());
        assert_eq!(sys.ram.read32(0x100), 1);
        assert_eq!(sys.ram.read32(0x104), 0, "one per drain");
        for _ in 0..3 {
            b.tick(&mut sys, &mut t);
        }
        assert!(b.is_empty());
        assert_eq!(sys.ram.read32(0x10C), 4);
    }

    #[test]
    fn a_slow_write_keeps_the_buffer_busy() {
        let mut sys = System::new(vec![]);
        let mut t = Trace::default();
        let mut b = WriteBuffer::default();
        b.push(entry(0x1F80_1074, 1)); // I_MASK: an I/O access, 2 cycles
        b.tick(&mut sys, &mut t);
        assert!(!b.is_empty(), "still writing");
        b.tick(&mut sys, &mut t);
        assert!(b.is_empty());
    }

    #[test]
    fn dma_holds_the_drain() {
        let mut sys = System::new(vec![]);
        let mut t = Trace::default();
        let mut b = WriteBuffer::default();
        b.push(entry(0x8000_0100, 7));
        sys.owner = crate::psx::bus::Owner::Dma(2);
        b.tick(&mut sys, &mut t);
        assert_eq!(sys.ram.read32(0x100), 0);
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm cpu`
Expected: compile errors.

- [ ] **Step 3: Implement**

`icache.rs`:

```rust
//! The 4 KB instruction cache: 256 lines of 4 words, direct-mapped, with a tag per line and a
//! valid bit per word. A miss fills the line from the missed word to its end. KUSEG and KSEG0
//! are cached when the cache control register (FFFE0130h) has bit 11 set; KSEG1 never is.
//! Stores with Status.IsC set (cache isolation, used by the BIOS to flush) invalidate the line.

use crate::{Component, Reader, Writer};

pub fn cached(pc: u32, cache_ctrl: u32) -> bool {
    pc < 0xA000_0000 && cache_ctrl & (1 << 11) != 0
}

pub struct ICache {
    tags: Vec<u32>,
    valid: Vec<u8>,
    data: Vec<u32>,
}

fn split(pc: u32) -> (usize, u32, usize) {
    let p = pc & 0x1FFF_FFFF;
    (((p >> 4) & 0xFF) as usize, p >> 12, ((p >> 2) & 3) as usize)
}

impl ICache {
    pub fn new() -> ICache {
        ICache { tags: vec![0; 256], valid: vec![0; 256], data: vec![0; 1024] }
    }
    pub fn hit(&self, pc: u32) -> bool {
        let (l, t, w) = split(pc);
        self.tags[l] == t && self.valid[l] & (1 << w) != 0
    }
    pub fn word(&self, pc: u32) -> u32 {
        let (l, _, w) = split(pc);
        self.data[l * 4 + w]
    }
    /// Stores `words` from `pc` on, within its line.
    pub fn fill(&mut self, pc: u32, words: &[u32]) {
        let (l, t, w) = split(pc);
        if self.tags[l] != t {
            self.tags[l] = t;
            self.valid[l] = 0;
        }
        for (k, &v) in words.iter().enumerate().take(4 - w) {
            self.data[l * 4 + w + k] = v;
            self.valid[l] |= 1 << (w + k);
        }
    }
    pub fn invalidate(&mut self, addr: u32) {
        let (l, _, _) = split(addr);
        self.valid[l] = 0;
    }
}

impl Component for ICache {
    fn save(&self, w: &mut Writer) {
        self.tags.iter().for_each(|&v| w.u32(v));
        w.bytes(&self.valid);
        self.data.iter().for_each(|&v| w.u32(v));
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.tags {
            *v = r.u32();
        }
        self.valid = r.bytes().to_vec();
        for v in &mut self.data {
            *v = r.u32();
        }
    }
}
```

`wbuf.rs`:

```rust
//! The 4-entry write buffer: stores go into it at once and it writes them out when the bus is
//! free (not owned by DMA), one at a time, each taking its access time. A store into a full
//! buffer waits; loads wait for it to empty (see cpu).

use crate::psx::bus::System;
use crate::{Component, Reader, Trace, Writer};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteEntry {
    pub addr: u32,
    pub size: u32,
    pub value: u32,
    /// The bytes written (SWL/SWR write part of a word).
    pub mask: u32,
}

#[derive(Default, Clone)]
pub struct WriteBuffer {
    q: VecDeque<WriteEntry>,
    busy: u32,
}

pub const SIZE: usize = 4;

impl WriteBuffer {
    pub fn full(&self) -> bool {
        self.q.len() >= SIZE
    }
    /// Nothing waiting and nothing being written.
    pub fn is_empty(&self) -> bool {
        self.q.is_empty() && self.busy == 0
    }
    pub fn push(&mut self, e: WriteEntry) {
        self.q.push_back(e);
    }
    pub fn entries(&self) -> impl Iterator<Item = &WriteEntry> {
        self.q.iter()
    }
    pub fn tick(&mut self, sys: &mut System, trace: &mut Trace) {
        if self.busy > 0 {
            self.busy -= 1;
            return;
        }
        if sys.dma_active() {
            return;
        }
        if let Some(e) = self.q.pop_front() {
            let cycles = sys.write(e.addr, e.size, e.value, e.mask, trace);
            sys.cpu_bus(trace, "write");
            self.busy = cycles.saturating_sub(1);
        }
    }
}

impl Component for WriteBuffer {
    fn save(&self, w: &mut Writer) {
        w.u32(self.busy);
        w.u32(self.q.len() as u32);
        for e in &self.q {
            for v in [e.addr, e.size, e.value, e.mask] {
                w.u32(v);
            }
        }
    }
    fn restore(&mut self, r: &mut Reader) {
        self.busy = r.u32();
        let n = r.u32();
        self.q = (0..n).map(|_| WriteEntry { addr: r.u32(), size: r.u32(), value: r.u32(), mask: r.u32() }).collect();
    }
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm cpu`
Expected: 10 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Add the R3000A's instruction cache and write buffer"
```

### Task 12: the pipeline

This is the heart of the debugger. Read the spec's "CPU" section before starting.

**The model, cycle by cycle.** The whole pipeline either waits (a stall, with a recorded cause)
or moves one step. When it moves:

1. The instruction leaving MEM enters WB. It *retires*: `retired = Some(pc)`.
2. The instruction leaving ALU enters MEM and does its memory access:
   - A load reads now. Its result becomes *pending* and reaches the register file at step 4.
   - A store goes into the write buffer.
   - `mfc0` reads COP0 here too, so it has a load delay like a load.
3. The instruction leaving RD enters ALU and executes. Its result is written to the register file
   at once, so the next instruction sees it (full bypass).
   - The branch link registers `$ra`/`rd` are written here too.
   - Exceptions raised here, and interrupts taken here (checked before executing), flush RD and
     IF and set `pc` to the vector. The instruction gets EPC.
4. The pending load value is committed, unless the instruction that executed in step 3 (the load's
   delay slot) wrote the same register; then the load is lost, as on the hardware. Because this
   comes after step 3, the delay slot sees the old value, and because it comes before step 5, a
   branch two instructions after the load sees the new one.
5. The instruction leaving IF enters RD. If it is a branch or jump it is resolved now, reading the
   register file: the target is kept for the fetch *after* the next one, and the next fetch is
   marked as a delay slot.
6. IF fetches at `pc`, from the instruction cache or the bus. Then `pc` becomes the branch target
   or `pc + 4`.

Each access takes its time: a load of L cycles or a fetch of F cycles queues L−1 or F−1 stall
cycles after this cycle.

**Before moving**, the pipeline checks what the next step needs, and stalls (recording the cause)
when:
- an `mfhi`/`mflo` about to execute finds the multiplier busy (MulDiv);
- a load about to do its access finds the write buffer not empty (WaitWriteBuffer), or DMA owning
  the bus (Dma);
- a store finds the write buffer full (WriteBufferFull);
- the fetch would miss the cache, or is uncached, while DMA owns the bus (Dma).

A GTE instruction in RD halts the CPU before anything moves: `gte = Some(pc)`.

**Files:**
- Create: `crates/necro-vm/src/psx/cpu/execute.rs`
- Modify: `crates/necro-vm/src/psx/cpu/mod.rs` (the `Cpu`)

**Interfaces:**
- Consumes: Tasks 9–11.
- Produces:
  - `Cpu` with:
    - `new()`, `pub regs`, `pub hi`, `pub lo`, `pub cop0`, `pub pc`, `pub stages: [Option<Slot>; 5]`
    - `pub icache`, `pub wbuf`, `pub scratch: PagedMem` (1 KB)
    - per cycle: `pub retired: Option<u32>`, `pub stall_now: Option<Stall>`, `pub mem_access: Option<(bool, u32)>`, `pub gte: Option<u32>`, `pub exception: Option<(Exc, u32)>`
    - `tick(&mut System, trace)`, `redirect(pc)`, `Component`
  - `Slot { pc, word, delay, fetch_error, mem: Option<MemOp>, wrote: Option<u8> }`
  - `MemOp { kind: MemKind, addr, reg: u8, value }`
  - `MemKind`
  - `Stall` with `text()`
  - `IF, RD, ALU, MEM, WB, STAGES`

- [ ] **Step 1: Write the failing tests** (bottom of `cpu/mod.rs`)

```rust
#[cfg(test)]
mod tests {
    use super::*;

    // encoders for the tests
    fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
        (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
    }
    fn r(funct: u32, rs: u32, rt: u32, rd: u32) -> u32 {
        (rs << 21) | (rt << 16) | (rd << 11) | funct
    }
    const NOP: u32 = 0;
    const HANG: u32 = 0x1000_FFFF; // b . (with a nop after it)
    const T0: u32 = 8;
    const T1: u32 = 9;
    const T2: u32 = 10;
    const T3: u32 = 11;
    const T4: u32 = 12;
    const S0: u32 = 16;
    const K0: u32 = 26;

    /// Code at 80010000h (cached), more code at `extra` (address, words); no BIOS.
    fn machine(code: &[u32], extra: &[(usize, &[u32])]) -> (Cpu, System) {
        let mut sys = System::new(vec![]);
        for (k, w) in code.iter().enumerate() {
            sys.ram.write32(0x1_0000 + 4 * k, *w);
        }
        for (at, words) in extra {
            for (k, w) in words.iter().enumerate() {
                sys.ram.write32(at + 4 * k, *w);
            }
        }
        sys.cache_ctrl = 0x0001_E988;
        let mut cpu = Cpu::new();
        cpu.cop0.sr = 0;
        cpu.redirect(0x8001_0000);
        (cpu, sys)
    }

    /// Runs `cycles` cycles; returns the stall causes seen.
    fn run(cpu: &mut Cpu, sys: &mut System, cycles: u64) -> Vec<Stall> {
        let mut t = Trace::default();
        let mut stalls = vec![];
        for _ in 0..cycles {
            sys.tick(&mut t);
            cpu.tick(sys, &mut t);
            sys.end_tick(&mut t);
            sys.cycle += 1;
            stalls.extend(cpu.stall_now);
        }
        stalls
    }

    #[test]
    fn results_are_bypassed_and_the_branch_delay_slot_runs() {
        let (mut cpu, mut sys) = machine(
            &[
                i(9, 0, T0, 5),  // addiu $t0, $zero, 5
                i(9, T0, T1, 3), // addiu $t1, $t0, 3: sees 5
                i(4, 0, 0, 2),   // beq $zero, $zero, +2
                i(9, 0, T2, 1),  // delay slot: runs
                i(9, 0, T2, 99), // skipped
                i(9, 0, T3, 7),
                HANG,
                NOP,
            ],
            &[],
        );
        run(&mut cpu, &mut sys, 300);
        assert_eq!((cpu.regs[T1 as usize], cpu.regs[T2 as usize], cpu.regs[T3 as usize]), (8, 1, 7));
    }

    #[test]
    fn the_load_delay_slot_sees_the_old_value() {
        let (mut cpu, mut sys) = machine(
            &[
                i(15, 0, S0, 0x8000),     // lui $s0, 8000h
                i(13, S0, S0, 0x2000),    // ori $s0, $s0, 2000h
                i(9, 0, T0, 1),           // $t0 = 1
                i(0x23, S0, T0, 0),       // lw $t0, 0($s0)
                r(33, T0, 0, T1),         // addu $t1, $t0, $zero: old value
                r(33, T0, 0, T2),         // addu $t2, $t0, $zero: loaded value
                i(0x23, S0, T3, 0),       // lw $t3, 0($s0)
                i(9, 0, T3, 7),           // delay slot writes $t3: the load is lost
                r(33, T3, 0, T4),         // $t4 = 7
                HANG,
                NOP,
            ],
            &[(0x2000, &[0x1234])],
        );
        run(&mut cpu, &mut sys, 400);
        assert_eq!(cpu.regs[T1 as usize], 1);
        assert_eq!(cpu.regs[T2 as usize], 0x1234);
        assert_eq!((cpu.regs[T3 as usize], cpu.regs[T4 as usize]), (7, 7));
    }

    #[test]
    fn mflo_waits_for_the_multiplier() {
        let (mut cpu, mut sys) =
            machine(&[i(9, 0, T0, 3), i(9, 0, T1, 7), r(24, T0, T1, 0), r(18, 0, 0, T2), HANG, NOP], &[]);
        let stalls = run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[T2 as usize], 21);
        assert_eq!(stalls.iter().filter(|s| **s == Stall::MulDiv).count(), 5, "6 cycles, one overlapped");
    }

    #[test]
    fn syscall_goes_to_the_vector_with_epc_and_cause() {
        let (mut cpu, mut sys) = machine(&[0x0000_000C, NOP, HANG, NOP], &[(0x80, &[i(9, 0, K0, 0x55), HANG, NOP])]);
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[K0 as usize], 0x55);
        assert_eq!(cpu.cop0.epc, 0x8001_0000);
        assert_eq!((cpu.cop0.cause >> 2) & 0x1F, 8);
    }

    #[test]
    fn an_exception_in_a_delay_slot_points_epc_at_the_branch() {
        let (mut cpu, mut sys) = machine(&[i(4, 0, 0, 2), 0x0000_000C, NOP, HANG, NOP], &[(0x80, &[HANG, NOP])]);
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.cop0.epc, 0x8001_0000);
        assert_ne!(cpu.cop0.cause & (1 << 31), 0);
    }

    #[test]
    fn overflow_traps_and_leaves_the_register() {
        let (mut cpu, mut sys) = machine(
            &[i(15, 0, T0, 0x7FFF), i(13, T0, T0, 0xFFFF), i(9, 0, T1, 5), i(8, T0, T1, 1), NOP, HANG, NOP],
            &[(0x80, &[HANG, NOP])],
        );
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[T1 as usize], 5);
        assert_eq!((cpu.cop0.cause >> 2) & 0x1F, 12);
        assert_eq!(cpu.cop0.epc, 0x8001_000C);
    }

    #[test]
    fn an_enabled_interrupt_is_taken_before_the_next_instruction() {
        let (mut cpu, mut sys) = machine(&[HANG, NOP], &[(0x80, &[i(9, 0, K0, 1), HANG, NOP])]);
        run(&mut cpu, &mut sys, 50);
        cpu.cop0.sr = 0x401; // IEc, IM2
        sys.irq.mask = 1;
        sys.irq.stat = 1;
        run(&mut cpu, &mut sys, 100);
        assert_eq!(cpu.regs[K0 as usize], 1);
        assert_eq!((cpu.cop0.cause >> 2) & 0x1F, 0);
        assert!(cpu.cop0.epc == 0x8001_0000 || cpu.cop0.epc == 0x8001_0004);
    }

    #[test]
    fn uncached_code_is_slower_and_cached_code_misses_once() {
        let loop_code = [i(9, T0, T0, 1), i(4, 0, 0, 0xFFFE), NOP]; // $t0++, b back
        let (mut cpu, mut sys) = machine(&loop_code, &[]);
        let stalls = run(&mut cpu, &mut sys, 2000);
        let cached = cpu.regs[T0 as usize];
        let misses = stalls.iter().filter(|s| **s == Stall::ICacheMiss).count();
        assert!(misses > 0 && misses < 20, "{misses} miss stalls");
        let (mut cpu, mut sys) = machine(&loop_code, &[]);
        cpu.redirect(0xA001_0000);
        run(&mut cpu, &mut sys, 2000);
        assert!(cpu.regs[T0 as usize] * 2 < cached, "uncached {} vs cached {cached}", cpu.regs[T0 as usize]);
    }

    #[test]
    fn slow_stores_fill_the_write_buffer_and_loads_wait_for_it() {
        let sw_mask = i(0x2B, S0, 0, 0x74); // sw $zero, 74h($s0): I_MASK
        let (mut cpu, mut sys) = machine(
            &[i(15, 0, S0, 0x1F80), i(13, S0, S0, 0x1000), sw_mask, sw_mask, sw_mask, sw_mask, sw_mask, sw_mask, i(0x23, S0, T0, 0x70), HANG, NOP],
            &[],
        );
        let stalls = run(&mut cpu, &mut sys, 300);
        assert!(stalls.contains(&Stall::WriteBufferFull));
        assert!(stalls.contains(&Stall::WaitWriteBuffer));
    }

    #[test]
    fn isolated_stores_invalidate_the_cache_and_skip_memory() {
        let mtc0_sr = |rt: u32| (16 << 26) | (4 << 21) | (rt << 16) | (12 << 11);
        let first = i(15, 0, T0, 1); // lui $t0, 1: Status.IsC
        let (mut cpu, mut sys) = machine(
            &[
                first,
                i(15, 0, S0, 0x8001), // lui $s0, 8001h
                mtc0_sr(T0),
                i(9, 0, T1, 7),
                i(0x2B, S0, T1, 0),      // sw $t1, 0($s0): invalidates the line of 80010000h
                i(0x2B, 0, T1, 0x2000),  // sw $t1, 2000h($zero)
                mtc0_sr(0),
                NOP,
                HANG,
                NOP,
            ],
            &[],
        );
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[T1 as usize], 7);
        assert_eq!(sys.ram.read32(0x2000), 0, "isolated: memory untouched");
        assert_eq!(sys.ram.read32(0x1_0000), first);
        assert!(!cpu.icache.hit(0x8001_0000), "the line was invalidated");
    }

    #[test]
    fn dma_owning_the_bus_stalls_fetches_and_loads_wait_for_memory() {
        let (mut cpu, mut sys) = machine(&[i(0x23, 0, T0, 0x100), NOP, HANG, NOP], &[(0x100, &[0x55])]);
        let mut t = Trace::default();
        // DMA6 (OT clear) of 64 words: enable it in DPCR, then start it
        sys.write(0x1F80_10F0, 4, 0x0765_4321 | (1 << 27), 0xFFFF_FFFF, &mut t);
        sys.write(0x1F80_10E0, 4, 0x8000_1000 + 63 * 4, 0xFFFF_FFFF, &mut t);
        sys.write(0x1F80_10E4, 4, 64, 0xFFFF_FFFF, &mut t);
        sys.write(0x1F80_10E8, 4, 0x1100_0002, 0xFFFF_FFFF, &mut t);
        let stalls = run(&mut cpu, &mut sys, 300);
        assert!(stalls.iter().filter(|s| **s == Stall::Dma).count() >= 32, "the first fetch waits for the transfer");
        assert!(stalls.contains(&Stall::Load));
        assert_eq!(cpu.regs[T0 as usize], 0x55);
    }

    #[test]
    fn a_gte_instruction_halts_the_cpu() {
        let (mut cpu, mut sys) = machine(&[NOP, 18 << 26 | 1 << 25 | 1, HANG, NOP], &[]);
        run(&mut cpu, &mut sys, 100);
        assert_eq!(cpu.gte, Some(0x8001_0004));
    }

    #[test]
    fn instructions_retire_in_order() {
        let (mut cpu, mut sys) = machine(&[NOP, NOP, NOP, HANG, NOP], &[]);
        let mut t = Trace::default();
        let mut seen = vec![];
        for _ in 0..100 {
            sys.tick(&mut t);
            cpu.tick(&mut sys, &mut t);
            sys.end_tick(&mut t);
            sys.cycle += 1;
            seen.extend(cpu.retired);
        }
        assert_eq!(&seen[..4], &[0x8001_0000, 0x8001_0004, 0x8001_0008, 0x8001_000C]);
    }

    #[test]
    fn save_and_restore_continue_identically() {
        let code = [i(9, T0, T0, 1), r(24, T0, T0, 0), r(18, 0, 0, T1), i(0x2B, 0, T1, 0x100), i(4, 0, 0, 0xFFFB), NOP];
        let (mut a, mut sa) = machine(&code, &[]);
        run(&mut a, &mut sa, 777);
        let mut w = Writer::new();
        a.save(&mut w);
        sa.save(&mut w);
        let (mut b, mut sb) = machine(&[], &[]);
        let mut rd = Reader::new(&w.buf);
        b.restore(&mut rd);
        sb.restore(&mut rd);
        sb.ram.write_slice(0, sa.ram.bytes());
        b.scratch.write_slice(0, a.scratch.bytes());
        run(&mut a, &mut sa, 500);
        run(&mut b, &mut sb, 500);
        assert_eq!(a.regs, b.regs);
        assert_eq!(sa.ram.bytes(), sb.ram.bytes());
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm cpu::tests`
Expected: compile errors, because `Cpu` doesn't exist yet.

- [ ] **Step 3: Implement `cpu/mod.rs`** (above the tests)

```rust
//! The R3000A, cycle by cycle: a 5-stage pipeline (IF fetch, RD decode and branch, ALU, MEM,
//! WB) with full result bypassing, a branch delay slot and a load delay slot. The whole pipeline
//! moves one step a cycle, or waits; every waiting cycle records why: an instruction cache miss
//! (filling a line), a load waiting for memory or for the write buffer to empty, a store finding
//! the write buffer full, MFHI/MFLO waiting for the multiplier, or DMA owning the bus. Results are
//! exact; times come from timing.rs. See the plan's Task 12 for the order of a cycle's work.
//! The 1 KB scratchpad (1F800000h, KUSEG and KSEG0) lives here: one cycle, no bus.

pub mod cop0;
pub mod decode;
mod execute;
pub mod icache;
pub mod wbuf;

use self::cop0::{Cop0, Exc};
use self::decode::{disasm, Instr};
use self::icache::ICache;
use self::wbuf::WriteBuffer;
use super::bus::System;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};
use std::collections::VecDeque;

pub const IF: usize = 0;
pub const RD: usize = 1;
pub const ALU: usize = 2;
pub const MEM: usize = 3;
pub const WB: usize = 4;
pub const STAGES: [&str; 5] = ["IF", "RD", "ALU", "MEM", "WB"];
const LANES: [Lane; 5] = [Lane::If, Lane::Rd, Lane::Alu, Lane::Mem, Lane::Wb];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stall {
    ICacheMiss,
    Load,
    WaitWriteBuffer,
    WriteBufferFull,
    MulDiv,
    Dma,
}

const STALLS: [Stall; 6] =
    [Stall::ICacheMiss, Stall::Load, Stall::WaitWriteBuffer, Stall::WriteBufferFull, Stall::MulDiv, Stall::Dma];

impl Stall {
    pub fn text(self) -> &'static str {
        match self {
            Stall::ICacheMiss => "instruction cache miss: filling the line (time: ESTIMATE)",
            Stall::Load => "load: waiting for memory (time: ESTIMATE)",
            Stall::WaitWriteBuffer => "load: waiting for the write buffer to empty",
            Stall::WriteBufferFull => "store: the write buffer is full",
            Stall::MulDiv => "MFHI/MFLO: the multiply or divide is still running",
            Stall::Dma => "the bus is owned by DMA",
        }
    }
    fn short(self) -> &'static str {
        match self {
            Stall::ICacheMiss => "line fill",
            _ => "load",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemKind {
    Lb,
    Lbu,
    Lh,
    Lhu,
    Lw,
    Lwl,
    Lwr,
    Sb,
    Sh,
    Sw,
    Swl,
    Swr,
    Mfc0,
}

const KINDS: [MemKind; 13] = [
    MemKind::Lb,
    MemKind::Lbu,
    MemKind::Lh,
    MemKind::Lhu,
    MemKind::Lw,
    MemKind::Lwl,
    MemKind::Lwr,
    MemKind::Sb,
    MemKind::Sh,
    MemKind::Sw,
    MemKind::Swl,
    MemKind::Swr,
    MemKind::Mfc0,
];

impl MemKind {
    pub fn is_store(self) -> bool {
        matches!(self, MemKind::Sb | MemKind::Sh | MemKind::Sw | MemKind::Swl | MemKind::Swr)
    }
}

/// A memory access decided in ALU and done in MEM (for MFC0, `addr` is the COP0 register).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemOp {
    pub kind: MemKind,
    pub addr: u32,
    pub reg: u8,
    pub value: u32,
}

/// An instruction in a pipeline stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    pub pc: u32,
    pub word: u32,
    /// In a branch delay slot.
    pub delay: bool,
    /// Fetched from a misaligned address: an address error when it reaches ALU.
    pub fetch_error: bool,
    pub mem: Option<MemOp>,
    /// The register its ALU stage wrote.
    pub wrote: Option<u8>,
}

pub fn is_scratch(addr: u32) -> bool {
    matches!(addr & 0xFFFF_FC00, 0x1F80_0000 | 0x9F80_0000)
}

pub struct Cpu {
    pub regs: [u32; 32],
    pub hi: u32,
    pub lo: u32,
    pub cop0: Cop0,
    /// The next fetch.
    pub pc: u32,
    branch: Option<u32>,
    next_delay: bool,
    pub stages: [Option<Slot>; 5],
    pub icache: ICache,
    pub wbuf: WriteBuffer,
    pub scratch: PagedMem,
    muldiv_until: u64,
    stalls: VecDeque<(Stall, u32)>,
    pending: Option<(u8, u32)>,
    pub retired: Option<u32>,
    pub stall_now: Option<Stall>,
    pub mem_access: Option<(bool, u32)>,
    pub exception: Option<(Exc, u32)>,
    pub gte: Option<u32>,
}

impl Cpu {
    pub fn new() -> Cpu {
        let mut cop0 = Cop0::default();
        cop0.sr = 1 << 22; // BEV after reset
        Cpu {
            regs: [0; 32],
            hi: 0,
            lo: 0,
            cop0,
            pc: 0xBFC0_0000,
            branch: None,
            next_delay: false,
            stages: [None; 5],
            icache: ICache::new(),
            wbuf: WriteBuffer::default(),
            scratch: PagedMem::new(1024),
            muldiv_until: 0,
            stalls: VecDeque::new(),
            pending: None,
            retired: None,
            stall_now: None,
            mem_access: None,
            exception: None,
            gte: None,
        }
    }

    /// Empties the pipeline and the cache and goes on at `pc` (loading a program).
    pub fn redirect(&mut self, pc: u32) {
        self.stages = [None; 5];
        self.stalls.clear();
        self.pending = None;
        self.branch = None;
        self.next_delay = false;
        self.icache = ICache::new();
        self.pc = pc;
    }

    fn set(&mut self, r: usize, v: u32) {
        if r != 0 {
            self.regs[r] = v;
        }
    }

    pub fn tick(&mut self, sys: &mut System, trace: &mut Trace) {
        let c = sys.cycle;
        self.retired = None;
        self.stall_now = None;
        self.mem_access = None;
        self.exception = None;
        if self.gte.is_some() {
            return;
        }
        self.wbuf.tick(sys, trace);
        let irq = self.cop0.irq(sys.irq.line());

        if let Some(f) = self.stalls.front_mut() {
            let cause = f.0;
            f.1 -= 1;
            if f.1 == 0 {
                self.stalls.pop_front();
            }
            return self.stalled(cause, sys, trace);
        }
        if let Some(s) = &self.stages[RD] {
            if Instr(s.word).is_gte() && !s.fetch_error {
                self.gte = Some(s.pc);
                return;
            }
            if Instr(s.word).is_muldiv_read() && c < self.muldiv_until {
                return self.stalled(Stall::MulDiv, sys, trace);
            }
        }
        if let Some(op) = self.stages[ALU].and_then(|s| s.mem) {
            if op.kind != MemKind::Mfc0 && !is_scratch(op.addr) && !self.cop0.isolated() {
                if op.kind.is_store() {
                    if self.wbuf.full() {
                        return self.stalled(Stall::WriteBufferFull, sys, trace);
                    }
                } else if !self.wbuf.is_empty() {
                    return self.stalled(Stall::WaitWriteBuffer, sys, trace);
                } else if sys.dma_active() {
                    return self.stalled(Stall::Dma, sys, trace);
                }
            }
        }
        if sys.dma_active() && !(icache::cached(self.pc, sys.cache_ctrl) && self.icache.hit(self.pc)) {
            return self.stalled(Stall::Dma, sys, trace);
        }

        // 1. MEM -> WB: the instruction retires
        let wb = self.stages[MEM].take();
        self.retired = wb.map(|s| s.pc);
        // 2. ALU -> MEM: the memory access
        let mut mem = self.stages[ALU].take();
        let mem_cycles = match mem.as_mut() {
            Some(s) => self.memory(s, sys, trace),
            None => 1,
        };
        // 3. RD -> ALU: interrupt, or execute
        let mut alu = self.stages[RD].take();
        let mut flushed = false;
        if let Some(s) = alu.as_mut() {
            let result = if irq { Err((Exc::Int, 0)) } else { self.execute(s, c) };
            if let Err((e, info)) = result {
                self.take_exception(e, s, info, c, trace);
                alu = None;
                flushed = true;
            }
        }
        // 4. the load's value reaches its register, unless its delay slot wrote it
        if let Some((reg, v)) = self.pending.take() {
            if alu.is_none_or(|s| s.wrote != Some(reg)) {
                self.set(reg as usize, v);
            }
        }
        // 5. IF -> RD: branches decide
        let mut rd = None;
        if flushed {
            self.stages[IF] = None;
            self.branch = None;
            self.next_delay = false;
        } else if let Some(s) = self.stages[IF].take() {
            if !s.fetch_error && Instr(s.word).is_branch() {
                self.next_delay = true;
                self.branch = self.resolve(&s);
            }
            rd = Some(s);
        }
        // 6. fetch
        let pc = self.pc;
        let delay = std::mem::take(&mut self.next_delay);
        let (fetched, fetch_cycles) = if pc & 3 != 0 {
            (Slot { pc, delay, fetch_error: true, ..Default::default() }, 1)
        } else {
            let (word, n) = self.fetch(pc, sys, trace);
            (Slot { pc, word, delay, ..Default::default() }, n)
        };
        self.pc = self.branch.take().unwrap_or(pc.wrapping_add(4));
        self.stages = [Some(fetched), rd, alu, mem, wb];
        if mem_cycles > 1 {
            self.stalls.push_back((Stall::Load, mem_cycles - 1));
        }
        if fetch_cycles > 1 {
            self.stalls.push_back((Stall::ICacheMiss, fetch_cycles - 1));
        }
        self.trace_stages(c, trace);
    }

    fn stalled(&mut self, cause: Stall, sys: &mut System, trace: &mut Trace) {
        let c = sys.cycle;
        self.stall_now = Some(cause);
        if matches!(cause, Stall::Load | Stall::ICacheMiss) {
            sys.cpu_bus(trace, cause.short());
        }
        trace.span(Lane::Stall, c, "stall", cause as u64, || cause.text().to_string());
        self.trace_stages(c, trace);
    }

    fn trace_stages(&self, c: u64, trace: &mut Trace) {
        if !trace.enabled {
            return;
        }
        for (k, s) in self.stages.iter().enumerate() {
            if let Some(s) = s {
                trace.span(LANES[k], c, "instr", s.pc as u64, || disasm(s.pc, s.word));
            }
        }
    }

    fn take_exception(&mut self, e: Exc, s: &Slot, info: u32, c: u64, trace: &mut Trace) {
        if matches!(e, Exc::AdEL | Exc::AdES) {
            self.cop0.badvaddr = info;
        }
        let ce = if e == Exc::CpU { info } else { 0 };
        self.pc = self.cop0.enter(e, s.pc, s.delay, ce);
        self.exception = Some((e, s.pc));
        let (pc, delay) = (s.pc, s.delay);
        trace.point(Lane::Alu, c, "exception", || {
            format!("{} at {pc:08X}{}", e.name(), if delay { " (in a delay slot)" } else { "" })
        });
    }

    /// IF: the word at `pc` and the cycles it took.
    fn fetch(&mut self, pc: u32, sys: &mut System, trace: &mut Trace) -> (u32, u32) {
        if icache::cached(pc, sys.cache_ctrl) {
            if self.icache.hit(pc) {
                return (self.icache.word(pc), 1);
            }
            let n = 4 - ((pc >> 2) & 3);
            let mut words = Vec::with_capacity(n as usize);
            let mut cycles = 0;
            for k in 0..n {
                let (v, t) = sys.read(pc + 4 * k, 4, trace);
                words.push(v);
                cycles += if k == 0 { t } else { super::timing::LINE_FILL_NEXT };
            }
            self.icache.fill(pc, &words);
            sys.cpu_bus(trace, "line fill");
            (words[0], cycles)
        } else {
            let (v, t) = sys.read(pc, 4, trace);
            sys.cpu_bus(trace, "fetch");
            (v, t)
        }
    }
}

fn put_slot(w: &mut Writer, s: &Option<Slot>) {
    w.bool(s.is_some());
    let s = s.unwrap_or_default();
    w.u32(s.pc);
    w.u32(s.word);
    w.bool(s.delay);
    w.bool(s.fetch_error);
    w.bool(s.mem.is_some());
    if let Some(m) = s.mem {
        w.u8(KINDS.iter().position(|k| *k == m.kind).unwrap() as u8);
        w.u32(m.addr);
        w.u8(m.reg);
        w.u32(m.value);
    }
    w.opt_u32(s.wrote.map(u32::from));
}

fn get_slot(r: &mut Reader) -> Option<Slot> {
    let some = r.bool();
    let mut s = Slot { pc: r.u32(), word: r.u32(), delay: r.bool(), fetch_error: r.bool(), ..Default::default() };
    if r.bool() {
        s.mem = Some(MemOp { kind: KINDS[r.u8() as usize], addr: r.u32(), reg: r.u8(), value: r.u32() });
    }
    s.wrote = r.opt_u32().map(|v| v as u8);
    some.then_some(s)
}

impl Component for Cpu {
    fn save(&self, w: &mut Writer) {
        self.regs.iter().for_each(|&v| w.u32(v));
        w.u32(self.hi);
        w.u32(self.lo);
        self.cop0.save(w);
        w.u32(self.pc);
        w.opt_u32(self.branch);
        w.bool(self.next_delay);
        self.stages.iter().for_each(|s| put_slot(w, s));
        self.icache.save(w);
        self.wbuf.save(w);
        w.u64(self.muldiv_until);
        w.u32(self.stalls.len() as u32);
        for (s, n) in &self.stalls {
            w.u8(STALLS.iter().position(|x| x == s).unwrap() as u8);
            w.u32(*n);
        }
        w.opt_u32(self.pending.map(|(r, _)| r as u32));
        w.u32(self.pending.map_or(0, |(_, v)| v));
        w.opt_u32(self.retired);
        w.opt_u32(self.gte);
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u32();
        }
        self.hi = r.u32();
        self.lo = r.u32();
        self.cop0.restore(r);
        self.pc = r.u32();
        self.branch = r.opt_u32();
        self.next_delay = r.bool();
        for s in &mut self.stages {
            *s = get_slot(r);
        }
        self.icache.restore(r);
        self.wbuf.restore(r);
        self.muldiv_until = r.u64();
        let n = r.u32();
        self.stalls = (0..n).map(|_| (STALLS[r.u8() as usize], r.u32())).collect();
        let reg = r.opt_u32();
        let v = r.u32();
        self.pending = reg.map(|reg| (reg as u8, v));
        self.retired = r.opt_u32();
        self.gte = r.opt_u32();
        self.stall_now = None;
        self.mem_access = None;
        self.exception = None;
    }
}
```

`pending` is always empty between cycles: it is set and committed within the same advancing
cycle. It is saved anyway, so a future change to the order can't silently break snapshots.
`retired` is saved because `step_back_instr` checks it right after a seek that may land exactly on
a snapshot.

- [ ] **Step 4: Implement `cpu/execute.rs`**

```rust
//! The work of the RD, ALU and MEM stages.

use super::cop0::Exc;
use super::decode::Instr;
use super::wbuf::WriteEntry;
use super::{is_scratch, Cpu, MemKind, MemOp, Slot};
use crate::psx::bus::System;
use crate::psx::timing;
use crate::{Lane, Trace};

impl Cpu {
    /// RD: a branch or jump's target if it is taken (the fetch after its delay slot goes there).
    pub(super) fn resolve(&self, s: &Slot) -> Option<u32> {
        let i = Instr(s.word);
        let (rs, rt) = (self.regs[i.rs()], self.regs[i.rt()]);
        let b = s.pc.wrapping_add(4).wrapping_add(i.simm() << 2);
        match i.op() {
            0 => Some(rs), // JR, JALR
            1 => {
                let take = if i.rt() & 1 != 0 { (rs as i32) >= 0 } else { (rs as i32) < 0 };
                take.then_some(b)
            }
            2 | 3 => Some((s.pc.wrapping_add(4) & 0xF000_0000) | (i.target() << 2)),
            4 => (rs == rt).then_some(b),
            5 => (rs != rt).then_some(b),
            6 => ((rs as i32) <= 0).then_some(b),
            7 => ((rs as i32) > 0).then_some(b),
            _ => None,
        }
    }

    /// ALU: results are written at once; memory accesses are prepared for MEM. Errors are
    /// exceptions, with BadVaddr (address errors) or the coprocessor number (CpU).
    pub(super) fn execute(&mut self, s: &mut Slot, c: u64) -> Result<(), (Exc, u32)> {
        if s.fetch_error {
            return Err((Exc::AdEL, s.pc));
        }
        let i = Instr(s.word);
        let (rs, rt) = (self.regs[i.rs()], self.regs[i.rt()]);
        let mut out: Option<(usize, u32)> = None;
        match i.op() {
            0 => match i.funct() {
                0 => out = Some((i.rd(), rt << i.shamt())),
                2 => out = Some((i.rd(), rt >> i.shamt())),
                3 => out = Some((i.rd(), ((rt as i32) >> i.shamt()) as u32)),
                4 => out = Some((i.rd(), rt << (rs & 31))),
                6 => out = Some((i.rd(), rt >> (rs & 31))),
                7 => out = Some((i.rd(), ((rt as i32) >> (rs & 31)) as u32)),
                8 => {}
                9 => out = Some((i.rd(), s.pc.wrapping_add(8))),
                12 => return Err((Exc::Sys, 0)),
                13 => return Err((Exc::Bp, 0)),
                16 => out = Some((i.rd(), self.hi)),
                17 => self.hi = rs,
                18 => out = Some((i.rd(), self.lo)),
                19 => self.lo = rs,
                24 => {
                    let p = (rs as i32 as i64) * (rt as i32 as i64);
                    (self.hi, self.lo) = ((p >> 32) as u32, p as u32);
                    self.muldiv_until = c + timing::mult(rs, true) as u64;
                }
                25 => {
                    let p = rs as u64 * rt as u64;
                    (self.hi, self.lo) = ((p >> 32) as u32, p as u32);
                    self.muldiv_until = c + timing::mult(rs, false) as u64;
                }
                26 => {
                    let (n, d) = (rs as i32, rt as i32);
                    (self.hi, self.lo) = if d == 0 {
                        (rs, if n >= 0 { 0xFFFF_FFFF } else { 1 })
                    } else if n == i32::MIN && d == -1 {
                        (0, 0x8000_0000)
                    } else {
                        ((n % d) as u32, (n / d) as u32)
                    };
                    self.muldiv_until = c + timing::DIVIDE as u64;
                }
                27 => {
                    (self.hi, self.lo) = if rt == 0 { (rs, 0xFFFF_FFFF) } else { (rs % rt, rs / rt) };
                    self.muldiv_until = c + timing::DIVIDE as u64;
                }
                32 => out = Some((i.rd(), (rs as i32).checked_add(rt as i32).ok_or((Exc::Ov, 0))? as u32)),
                33 => out = Some((i.rd(), rs.wrapping_add(rt))),
                34 => out = Some((i.rd(), (rs as i32).checked_sub(rt as i32).ok_or((Exc::Ov, 0))? as u32)),
                35 => out = Some((i.rd(), rs.wrapping_sub(rt))),
                36 => out = Some((i.rd(), rs & rt)),
                37 => out = Some((i.rd(), rs | rt)),
                38 => out = Some((i.rd(), rs ^ rt)),
                39 => out = Some((i.rd(), !(rs | rt))),
                42 => out = Some((i.rd(), ((rs as i32) < (rt as i32)) as u32)),
                43 => out = Some((i.rd(), (rs < rt) as u32)),
                _ => return Err((Exc::Ri, 0)),
            },
            1 => {
                if i.rt() & 0x1E == 0x10 {
                    out = Some((31, s.pc.wrapping_add(8)));
                }
            }
            2 | 4..=7 => {}
            3 => out = Some((31, s.pc.wrapping_add(8))),
            8 => out = Some((i.rt(), (rs as i32).checked_add(i.simm() as i32).ok_or((Exc::Ov, 0))? as u32)),
            9 => out = Some((i.rt(), rs.wrapping_add(i.simm()))),
            10 => out = Some((i.rt(), ((rs as i32) < (i.simm() as i32)) as u32)),
            11 => out = Some((i.rt(), (rs < i.simm()) as u32)),
            12 => out = Some((i.rt(), rs & i.imm())),
            13 => out = Some((i.rt(), rs | i.imm())),
            14 => out = Some((i.rt(), rs ^ i.imm())),
            15 => out = Some((i.rt(), i.imm() << 16)),
            16 => match i.rs() {
                0 => s.mem = Some(MemOp { kind: MemKind::Mfc0, addr: i.rd() as u32, reg: i.rt() as u8, value: 0 }),
                4 => self.cop0.write(i.rd(), rt),
                16..=31 if i.funct() == 16 => self.cop0.rfe(),
                _ => return Err((Exc::Ri, 0)),
            },
            op @ (17 | 19 | 0x30 | 0x31 | 0x33 | 0x38 | 0x39 | 0x3B) => return Err((Exc::CpU, op & 3)),
            op @ (0x20..=0x26 | 0x28..=0x2B | 0x2E) => {
                let addr = rs.wrapping_add(i.simm());
                let kind = match op {
                    0x20 => MemKind::Lb,
                    0x21 => MemKind::Lh,
                    0x22 => MemKind::Lwl,
                    0x23 => MemKind::Lw,
                    0x24 => MemKind::Lbu,
                    0x25 => MemKind::Lhu,
                    0x26 => MemKind::Lwr,
                    0x28 => MemKind::Sb,
                    0x29 => MemKind::Sh,
                    0x2A => MemKind::Swl,
                    0x2B => MemKind::Sw,
                    _ => MemKind::Swr,
                };
                let misaligned = match kind {
                    MemKind::Lh | MemKind::Lhu | MemKind::Sh => addr & 1 != 0,
                    MemKind::Lw | MemKind::Sw => addr & 3 != 0,
                    _ => false,
                };
                if misaligned {
                    return Err((if kind.is_store() { Exc::AdES } else { Exc::AdEL }, addr));
                }
                s.mem = Some(MemOp { kind, addr, reg: i.rt() as u8, value: rt });
            }
            _ => return Err((Exc::Ri, 0)),
        }
        if let Some((reg, v)) = out {
            self.set(reg, v);
            if reg != 0 {
                s.wrote = Some(reg as u8);
            }
        }
        Ok(())
    }

    /// MEM: loads read (the value is pending until after the next instruction's ALU stage) and
    /// stores go to the write buffer. Returns the cycles the access took.
    pub(super) fn memory(&mut self, s: &mut Slot, sys: &mut System, trace: &mut Trace) -> u32 {
        let Some(op) = s.mem else { return 1 };
        if op.kind == MemKind::Mfc0 {
            self.pending = Some((op.reg, self.cop0.read(op.addr as usize)));
            return 1;
        }
        self.mem_access = Some((op.kind.is_store(), op.addr));
        let shift = op.addr & 3;
        if op.kind.is_store() {
            let v = op.value;
            let (addr, size, value, mask) = match op.kind {
                MemKind::Sb => (op.addr, 1, v & 0xFF, 0xFF),
                MemKind::Sh => (op.addr, 2, v & 0xFFFF, 0xFFFF),
                MemKind::Sw => (op.addr, 4, v, 0xFFFF_FFFF),
                MemKind::Swl => (op.addr & !3, 4, v >> (24 - 8 * shift), 0xFFFF_FFFF >> (24 - 8 * shift)),
                _ => (op.addr & !3, 4, v << (8 * shift), 0xFFFF_FFFF << (8 * shift)),
            };
            if self.cop0.isolated() {
                self.icache.invalidate(addr);
                let c = sys.cycle;
                trace.point(Lane::Mem, c, "isolated", || format!("cache isolated: store to {addr:08X} invalidates its line"));
            } else if is_scratch(addr) {
                let a = (addr & 0x3FF) as usize;
                for k in 0..4 {
                    if mask & (0xFF << (8 * k)) != 0 && a + k < 1024 {
                        self.scratch.write8(a + k, (value >> (8 * k)) as u8);
                    }
                }
            } else {
                self.wbuf.push(WriteEntry { addr, size, value, mask });
            }
            return 1;
        }
        let size = match op.kind {
            MemKind::Lb | MemKind::Lbu => 1,
            MemKind::Lh | MemKind::Lhu => 2,
            _ => 4,
        };
        let at = if matches!(op.kind, MemKind::Lwl | MemKind::Lwr) { op.addr & !3 } else { op.addr };
        let (raw, cycles) = if self.cop0.isolated() {
            (0, 1)
        } else if is_scratch(at) {
            let a = (at & 0x3FF) as usize;
            let v = match size {
                1 => self.scratch.read8(a) as u32,
                2 => self.scratch.read16(a) as u32,
                _ => self.scratch.read32(a),
            };
            (v, 1)
        } else {
            let r = sys.read(at, size, trace);
            sys.cpu_bus(trace, "load");
            r
        };
        let cur = self.regs[op.reg as usize];
        let v = match op.kind {
            MemKind::Lb => raw as u8 as i8 as i32 as u32,
            MemKind::Lbu => raw & 0xFF,
            MemKind::Lh => raw as u16 as i16 as i32 as u32,
            MemKind::Lhu => raw & 0xFFFF,
            MemKind::Lwl => (cur & (0x00FF_FFFF >> (8 * shift))) | (raw << (24 - 8 * shift)),
            MemKind::Lwr => (cur & (0xFFFF_FF00u32.checked_shl(8 * (3 - shift)).unwrap_or(0))) | (raw >> (8 * shift)),
            _ => raw,
        };
        self.pending = Some((op.reg, v));
        cycles
    }
}
```

`set` is defined in `mod.rs` as `fn set(&mut self, r, v)`. Make it `pub(super)` (or private:
`execute.rs` is a child module, so a private method of `Cpu` is visible to it). `alu.is_none_or`
needs Rust 1.82; otherwise use `alu.map_or(true, |s| s.wrote != Some(reg))`.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p necro-vm cpu`
Expected: all pass. If a test fails, use `superpowers:systematic-debugging` before changing code:
- `mflo_waits_for_the_multiplier` counts exactly 5 stall cycles: the multiply starts in ALU at
  cycle c (`muldiv_until = c + 6`), and MFLO waits from c+1 to c+5.
- `the_load_delay_slot_sees_the_old_value` fails if step 4 runs before step 3.

- [ ] **Step 6: Commit**

```bash
git add crates/necro-vm
git commit -m "Run the R3000A cycle by cycle: five stages, delay slots, exceptions, interrupts and every stall's cause"
```

## Phase D: the machine

### Task 13: the PlayStation machine

**Files:**
- Modify: `crates/necro-vm/src/psx/mod.rs` (the module list stays; the `Psx` goes below it)

**Interfaces:**
- Consumes: `Cpu` (Task 12), `System` (Task 9), `parse_exe`, `Symbols` (Task 4), `Machine`, `Stop` (Task 3).
- Produces:
  - `Bios { pub rom: Vec<u8>, pub symbols: Symbols }`
  - `Psx`:
    - fields: `pub cpu`, `pub sys`, `pub symbols`, `pub exe: Exe`, `pub bios_mode: bool`, `pub sideloaded: bool`, `pub watchdog: u64` (default 5,000,000)
    - `Psx::new(exe: &[u8], bios: Option<Bios>) -> Result<Psx, String>`
    - `impl Machine for Psx`
    - `pub const SHELL: u32 = 0x8003_0000`

**What the machine does each cycle, in order:**
1. If it is halted, nothing.
2. `sys.tick`: devices and DMA.
3. In BIOS mode, before the side-load: if the CPU's next fetch is the shell entry (80030000h), side-load the EXE.
   - Copy its text to RAM and set `$gp`.
   - Set `$sp` and `$fp` when the header gives a stack.
   - Point the next fetch at the EXE's entry and empty the instruction cache.
   - Instructions already in the pipeline finish normally.
4. `cpu.tick`, then `sys.end_tick`.
5. Halt with a message when:
   - the CPU met a GTE instruction;
   - without a BIOS, an exception was taken and nothing is installed at the vector (the RAM word at 80h is 0, or BEV is set);
   - without a BIOS, an instruction at A0h, B0h, C0h or in BIOS ROM retired;
   - in BIOS mode before the side-load, the watchdog fired.
6. In BIOS mode, when the instruction at A0h, B0h or C0h retires, record a kernel call:
   - The function number is `$t1`. The handler's address is in the table at 200h, 874h or 674h.
   - Its name comes from `openbios.sym`.
7. `sys.cycle += 1`.

- [ ] **Step 1: Write the failing tests** (bottom of `psx/mod.rs`)

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::exe::tests::exe_bytes;
    use crate::Trace;

    fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
        (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
    }
    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    const HANG: u32 = 0x1000_FFFF;
    const T0: u32 = 8;
    const T1: u32 = 9;
    const T2: u32 = 10;
    const RA: u32 = 31;

    fn run(p: &mut Psx, cycles: u64, t: &mut Trace) -> Option<Stop> {
        for _ in 0..cycles {
            p.tick(t);
            if let Some(s) = p.take_stop() {
                return Some(s);
            }
        }
        None
    }

    #[test]
    fn without_a_bios_the_exe_starts_at_once() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[i(9, 0, T0, 5), HANG, 0]));
        let mut p = Psx::new(&exe, None).unwrap();
        assert_eq!(run(&mut p, 200, &mut Trace::default()), None);
        assert_eq!(p.cpu.regs[T0 as usize], 5);
        assert_eq!(p.cpu.regs[29], 0x801F_FF00, "$sp from the header");
        assert_eq!(p.cpu.regs[28], 0x8001_8000, "$gp from the header");
    }

    #[test]
    fn without_a_bios_a_syscall_with_no_handler_halts() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[0x0000_000C, 0, HANG, 0]));
        let mut p = Psx::new(&exe, None).unwrap();
        let Some(Stop::Error(e)) = run(&mut p, 200, &mut Trace::default()) else { panic!("no stop") };
        assert!(e.contains("syscall") && e.contains("80010000"), "{e}");
        assert!(p.halted().is_some());
    }

    #[test]
    fn without_a_bios_a_bios_call_halts() {
        // jal A0h: a BIOS function, which needs OpenBIOS
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[i(9, 0, T1, 0x3C), (3 << 26) | (0xA0 >> 2), 0, HANG, 0]));
        let mut p = Psx::new(&exe, None).unwrap();
        let Some(Stop::Error(e)) = run(&mut p, 400, &mut Trace::default()) else { panic!("no stop") };
        assert!(e.contains("A0:3C") && e.contains("OpenBIOS"), "{e}");
    }

    #[test]
    fn a_gte_instruction_halts() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[0, 18 << 26 | 1 << 25 | 1, HANG, 0]));
        let mut p = Psx::new(&exe, None).unwrap();
        let Some(Stop::Error(e)) = run(&mut p, 200, &mut Trace::default()) else { panic!("no stop") };
        assert!(e.contains("GTE") && e.contains("80010004"), "{e}");
    }

    /// A 512 KB "BIOS" made of `code` at BFC00000h.
    fn rom(code: &[u32]) -> Vec<u8> {
        let mut r = words(code);
        r.resize(512 * 1024, 0);
        r
    }

    #[test]
    fn with_a_bios_the_exe_is_side_loaded_at_the_shell_and_kernel_calls_are_named() {
        let code = rom(&[
            i(9, 0, T1, 0x3D),        // $t1 = 3Dh
            i(9, 0, T0, 0xB0),        // $t0 = B0h
            T0 << 21 | RA << 11 | 9,  // jalr $ra, $t0
            0,
            i(15, 0, T0, 0x8003),     // lui $t0, 8003h
            T0 << 21 | 8,             // jr $t0
            0,
        ]);
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[i(9, 0, T2, 7), HANG, 0]));
        let mut p = Psx::new(&exe, Some(Bios { rom: code, symbols: Symbols::parse("00001000 T putchar\n") })).unwrap();
        p.sys.ram.write32(0x874 + 4 * 0x3D, 0x0000_1000);
        p.sys.ram.write32(0xB0, RA << 21 | 8); // jr $ra
        let mut t = Trace::on();
        assert_eq!(run(&mut p, 20_000, &mut t), None);
        assert!(p.sideloaded);
        assert_eq!(p.cpu.regs[T2 as usize], 7, "the EXE ran");
        assert!(t.points.iter().any(|e| e.kind == "kcall" && e.text == "B0:3D putchar"), "{:?}", t.points);
        assert!(t.points.iter().any(|e| e.kind == "sideload"));
    }

    #[test]
    fn the_watchdog_names_the_loop() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[HANG, 0]));
        let mut p = Psx::new(&exe, Some(Bios { rom: rom(&[HANG, 0]), symbols: Symbols::parse("1FC00000 T _reset\n") })).unwrap();
        p.watchdog = 50_000;
        let Some(Stop::Error(e)) = run(&mut p, 200_000, &mut Trace::default()) else { panic!("no stop") };
        assert!(e.contains("BFC00000") && e.contains("_reset"), "{e}");
    }

    #[test]
    fn a_bios_must_be_512_kb() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[HANG, 0]));
        assert!(Psx::new(&exe, Some(Bios { rom: vec![0; 1000], symbols: Symbols::default() })).is_err());
        assert!(Psx::new(b"not an exe", None).is_err());
    }

    #[test]
    fn save_and_restore_continue_identically() {
        let code = [i(9, T0, T0, 1), 0x0108_0018, 0x0000_4812, i(0x2B, 0, T1, 0x100), i(4, 0, 0, 0xFFFB), 0];
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&code));
        let mut a = Psx::new(&exe, None).unwrap();
        let mut t = Trace::default();
        run(&mut a, 3_333, &mut t);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Psx::new(&exe, None).unwrap();
        b.restore(&mut Reader::new(&w.buf));
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        run(&mut a, 5_000, &mut t);
        run(&mut b, 5_000, &mut t);
        assert_eq!(a.state_hash(), b.state_hash());
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm psx::tests`
Expected: compile errors, because `Psx` doesn't exist yet.

- [ ] **Step 3: Implement** (in `psx/mod.rs`, below the module list)

```rust
//! The PlayStation: the CPU and the system, ticked once per CPU cycle. It starts either with
//! the EXE already in RAM (no BIOS: BIOS calls and unhandled exceptions stop the run with a
//! message), or at the reset vector of OpenBIOS, side-loading the EXE when the kernel jumps to
//! the shell at 80030000h, as MAME's and PCSX-Redux's fast boot do. With OpenBIOS, each call
//! through the A0h/B0h/C0h tables is recorded with its name, and a watchdog stops a kernel
//! stuck waiting for hardware the stubs don't model.

use self::bus::System;
use self::cpu::cop0::Exc;
use self::cpu::icache::ICache;
use self::cpu::Cpu;
use self::exe::{parse_exe, Exe};
use self::symbols::Symbols;
use crate::{Component, Lane, Machine, PagedMem, Reader, Stop, Trace, Writer};

pub const SHELL: u32 = 0x8003_0000;
const BIOS_SIZE: usize = 512 * 1024;
/// The kernel's function tables (A0h, B0h, C0h), in RAM.
const TABLES: [(u32, u32); 3] = [(0xA0, 0x200), (0xB0, 0x874), (0xC0, 0x674)];
/// A loop is "stuck" when its instructions stay within this many bytes (16 instructions).
const LOOP_BYTES: u32 = 64;
/// $sp without a BIOS, when the EXE's header gives no stack.
const DEFAULT_SP: u32 = 0x801F_FF00;

pub struct Bios {
    pub rom: Vec<u8>,
    pub symbols: Symbols,
}

pub struct Psx {
    pub cpu: Cpu,
    pub sys: System,
    pub symbols: Symbols,
    pub exe: Exe,
    pub bios_mode: bool,
    pub sideloaded: bool,
    /// Cycles a BIOS loop may last before the run stops.
    pub watchdog: u64,
    /// The retired PCs' range since `loop_since`.
    loop_lo: u32,
    loop_hi: u32,
    loop_since: u64,
    halted: Option<String>,
    stop: Option<Stop>,
}

fn phys(a: u32) -> u32 {
    a & 0x1FFF_FFFF
}

impl Psx {
    pub fn new(exe: &[u8], bios: Option<Bios>) -> Result<Psx, String> {
        let exe = parse_exe(exe)?;
        let (rom, symbols, bios_mode) = match bios {
            Some(b) if b.rom.len() != BIOS_SIZE => {
                return Err(format!("the BIOS must be {BIOS_SIZE} bytes, not {}", b.rom.len()))
            }
            Some(b) => (b.rom, b.symbols, true),
            None => (vec![], Symbols::default(), false),
        };
        let mut p = Psx {
            cpu: Cpu::new(),
            sys: System::new(rom),
            symbols,
            exe,
            bios_mode,
            sideloaded: false,
            watchdog: 5_000_000,
            loop_lo: 0,
            loop_hi: 0,
            loop_since: 0,
            halted: None,
            stop: None,
        };
        if !bios_mode {
            // what the BIOS would leave: cache on, interrupts off, vectors in RAM
            p.sys.cache_ctrl = 0x0001_E988;
            p.cpu.cop0.sr = 0;
            p.load_exe();
            p.cpu.redirect(p.exe.pc);
        }
        Ok(p)
    }

    /// Copies the EXE's text into RAM and sets $gp, $sp and $fp. A header without a stack keeps
    /// the kernel's; without a BIOS there is none, so the stack starts near the top of RAM.
    fn load_exe(&mut self) {
        let at = (phys(self.exe.load) & 0x1F_FFFF) as usize;
        let n = self.exe.text.len().min(self.sys.ram.len() - at);
        self.sys.ram.write_slice(at, &self.exe.text[..n]);
        self.cpu.regs[28] = self.exe.gp;
        let sp = if self.exe.sp != 0 { self.exe.sp } else if self.bios_mode { 0 } else { DEFAULT_SP };
        if sp != 0 {
            self.cpu.regs[29] = sp;
            self.cpu.regs[30] = sp;
        }
    }

    fn sideload(&mut self, trace: &mut Trace) {
        self.load_exe();
        self.cpu.pc = self.exe.pc;
        self.cpu.icache = ICache::new();
        self.sideloaded = true;
        self.sys.happened.sideload = true;
        let (c, pc, n) = (self.sys.cycle, self.exe.pc, self.exe.text.len());
        trace.point(Lane::Bios, c, "sideload", || format!("EXE side-loaded at the shell: {n} bytes, entry {pc:08X}"));
    }

    fn halt(&mut self, why: String) {
        self.stop = Some(Stop::Error(why.clone()));
        self.halted = Some(why);
    }

    /// "B0:3D putchar" for a call through the kernel's tables, the function number in $t1.
    fn kernel_call(&self, at: u32) -> Option<String> {
        let &(entry, table) = TABLES.iter().find(|t| t.0 == phys(at))?;
        let n = self.cpu.regs[9] & 0xFF;
        let target = self.sys.ram.read32((table + 4 * n) as usize);
        let name = self.symbols.name_of(target).map(|s| format!(" {s}")).unwrap_or_default();
        Some(format!("{entry:02X}:{n:02X}{name}"))
    }

    fn checks(&mut self, trace: &mut Trace) {
        let c = self.sys.cycle;
        if let Some(pc) = self.cpu.gte {
            return self.halt(format!("GTE instruction at {pc:08X}: the GTE (COP2) is not emulated yet"));
        }
        if let Some((e, pc)) = self.cpu.exception {
            let bev = self.cpu.cop0.sr & (1 << 22) != 0;
            if !self.bios_mode && (bev || self.sys.ram.read32(0x80) == 0) {
                return self.halt(format!(
                    "{} at {pc:08X} with no exception handler: there is no BIOS (enable \"Boot with OpenBIOS\") and nothing at 80000080h",
                    e.name()
                ));
            }
            if e == Exc::Int {
                trace.point(Lane::Irq, c, "interrupt", || format!("interrupt taken at {pc:08X}"));
            }
        }
        let Some(pc) = self.cpu.retired else { return };
        if let Some(call) = self.kernel_call(pc) {
            if !self.bios_mode {
                return self.halt(format!("BIOS call {call} at {pc:08X}: there is no BIOS; enable \"Boot with OpenBIOS\""));
            }
            trace.point(Lane::Bios, c, "kcall", || call);
        } else if !self.bios_mode && phys(pc) >= 0x1FC0_0000 && phys(pc) < 0x1FC8_0000 {
            return self.halt(format!("jump into the BIOS ROM ({pc:08X}): there is no BIOS; enable \"Boot with OpenBIOS\""));
        }
        if self.bios_mode && !self.sideloaded {
            let lo = self.loop_lo.min(pc);
            let hi = self.loop_hi.max(pc);
            if hi - lo >= LOOP_BYTES || self.loop_since == 0 {
                (self.loop_lo, self.loop_hi, self.loop_since) = (pc, pc, c.max(1));
            } else {
                (self.loop_lo, self.loop_hi) = (lo, hi);
                if c - self.loop_since >= self.watchdog {
                    let name = self.symbols.name_of(lo).map(|s| format!(" ({s})")).unwrap_or_default();
                    return self.halt(format!(
                        "the BIOS has looped between {lo:08X}{name} and {hi:08X} for {} cycles without reaching the shell: it is probably waiting for a device the stubs don't answer",
                        self.watchdog
                    ));
                }
            }
        }
    }
}

impl Machine for Psx {
    fn cycle(&self) -> u64 {
        self.sys.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.halted.is_some() {
            return;
        }
        self.sys.tick(trace);
        if self.bios_mode && !self.sideloaded && self.cpu.pc == SHELL {
            self.sideload(trace);
        }
        self.cpu.tick(&mut self.sys, trace);
        self.sys.end_tick(trace);
        self.checks(trace);
        self.sys.cycle += 1;
    }

    fn retired(&self) -> Option<u32> {
        self.cpu.retired
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn halted(&self) -> Option<String> {
        self.halted.clone()
    }

    fn save(&self, w: &mut Writer) {
        self.cpu.save(w);
        self.sys.save(w);
        w.bool(self.sideloaded);
        w.u32(self.loop_lo);
        w.u32(self.loop_hi);
        w.u64(self.loop_since);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cpu.restore(r);
        self.sys.restore(r);
        self.sideloaded = r.bool();
        self.loop_lo = r.u32();
        self.loop_hi = r.u32();
        self.loop_since = r.u64();
        let halted = r.bool();
        let why = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(why);
        self.stop = None;
    }

    /// RAM, scratchpad, VRAM, sound RAM.
    fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.sys.ram, &self.cpu.scratch, &self.sys.gpu.vram, &self.sys.spu.ram]
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.sys.ram, &mut self.cpu.scratch, &mut self.sys.gpu.vram, &mut self.sys.spu.ram]
    }
}
```

The side-load test calls B0h with `jalr`, as the kernel's callers do: a `jal` from the ROM would
keep the ROM's top address bits. The ROM is uncached and slow (each fetch takes the BIOS delay),
so the test runs 20,000 cycles.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm psx`
Expected: every `psx` test passes, the earlier modules' included.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Put the PlayStation together: load an EXE directly or boot OpenBIOS and side-load it at the shell"
```

### Task 14: breakpoints and the state view

**Files:**
- Create: `crates/necro-vm/src/psx/breakpoint.rs`, `crates/necro-vm/src/psx/state.rs`
- Modify: `crates/necro-vm/src/psx/mod.rs`:
  - add `pub mod breakpoint; mod state;`
  - add the field `pub breakpoints: Vec<Breakpoint>`, starting as `vec![Breakpoint::Unmapped]`
  - check the breakpoints at the end of `checks`

**Interfaces:**
- Consumes: `Psx` (Task 13), `json` (Task 4), `Gpu::stat`, `Timers`, `Dma`, `Irq`.
- Produces:
  - `Breakpoint::{Pc(u32), Read(u32, u32), Write(u32, u32), Irq(u8), DmaStart(u8), Gp0(u8), Gp1(u8), Unmapped, SideLoad}`
  - `Breakpoint::parse(&str) -> Result<Breakpoint, String>`
    - the text forms: `pc:80010000`, `read:801F0000-801F0003`, `write:...`, `irq:0`, `dma:2`, `gp0:28`, `gp1:08`, `unmapped`, `sideload`
    - numbers are hex, except the IRQ and DMA numbers
  - `Breakpoint::hit(&self, &Psx) -> Option<String>`
  - `Psx::state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String`

- [ ] **Step 1: Write the failing tests**

`breakpoint.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::exe::tests::exe_bytes;
    use crate::{Machine, Stop, Timeline};

    #[test]
    fn parses_every_form() {
        assert_eq!(Breakpoint::parse("pc:80010000"), Ok(Breakpoint::Pc(0x8001_0000)));
        assert_eq!(Breakpoint::parse("write:801F0000-801F0003"), Ok(Breakpoint::Write(0x801F_0000, 0x801F_0003)));
        assert_eq!(Breakpoint::parse("read:1F801070"), Ok(Breakpoint::Read(0x1F80_1070, 0x1F80_1070)));
        assert_eq!(Breakpoint::parse("irq:6"), Ok(Breakpoint::Irq(6)));
        assert_eq!(Breakpoint::parse("dma:2"), Ok(Breakpoint::DmaStart(2)));
        assert_eq!(Breakpoint::parse("gp0:28"), Ok(Breakpoint::Gp0(0x28)));
        assert_eq!(Breakpoint::parse("gp1:08"), Ok(Breakpoint::Gp1(0x08)));
        assert_eq!(Breakpoint::parse("unmapped"), Ok(Breakpoint::Unmapped));
        assert_eq!(Breakpoint::parse("sideload"), Ok(Breakpoint::SideLoad));
        assert!(Breakpoint::parse("irq:11").is_err());
        assert!(Breakpoint::parse("pc:zz").is_err());
    }

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn stops_on_a_write_then_on_a_pc() {
        // addiu $t0,$zero,1 ; sw $t0, 100h($zero) ; b . ; nop
        let code = [0x2408_0001, 0xAC08_0100, 0x1000_FFFF, 0];
        let p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &words(&code)), None).unwrap();
        let mut t = Timeline::new(p);
        // the store writes in MEM, a cycle before it retires
        t.m.breakpoints = vec![Breakpoint::Write(0x100, 0x103)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert!(why.contains("write") && why.contains("00000100"), "{why}");
        t.m.breakpoints = vec![Breakpoint::Pc(0x8001_0008)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert!(why.contains("80010008"), "{why}");
        assert_eq!(t.m.retired(), Some(0x8001_0008));
    }

    #[test]
    fn an_unmapped_write_stops_by_default() {
        // lui $t0, 1F90h ; sw $zero, 0($t0) ; b . ; nop
        let code = [0x3C08_1F90, 0xAD00_0000, 0x1000_FFFF, 0];
        let p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &words(&code)), None).unwrap();
        let mut t = Timeline::new(p);
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert!(why.contains("1F900000"), "{why}");
    }
}
```

`state.rs`:

```rust
#[cfg(test)]
mod tests {
    use crate::psx::exe::tests::exe_bytes;
    use crate::psx::Psx;
    use crate::{Machine, Trace};

    #[test]
    fn the_state_names_stages_registers_and_lines() {
        let code: Vec<u8> = [0x2408_0005u32, 0x1000_FFFF, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &code), None).unwrap();
        let mut t = Trace::default();
        for _ in 0..60 {
            p.tick(&mut t);
        }
        let s = p.state_json(&|pc| (pc == 0x8001_0000).then(|| ("main.s".to_string(), 3)));
        assert!(s.starts_with('{') && s.ends_with('}'));
        assert!(s.contains("\"regs\":[\"00000000\",\"00000000\""), "{s}");
        assert!(s.contains("\"t0\":\"00000005\""), "{s}");
        assert!(s.contains("\"stage\":\"IF\""));
        assert!(s.contains("\"gpustat\":"));
        assert!(s.contains("\"timers\":["));
        assert!(s.contains("\"bus\":"));
        let first = p.state_json(&|_| Some(("main.s".to_string(), 3)));
        assert!(first.contains("\"file\":\"main.s\",\"line\":3"), "{first}");
        assert_eq!(s.matches('{').count(), s.matches('}').count());
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm breakpoint state`
Expected: compile errors.

- [ ] **Step 3: Implement**

`breakpoint.rs`:

```rust
//! Breakpoints, checked after every cycle. An instruction address breaks when that instruction
//! retires (WB); a memory range when the CPU's MEM stage reads or writes in it; the others on
//! what the system reports for the cycle (bus::Happened). Unmapped accesses break by default,
//! so a stray pointer shows up where it happens.

use super::bus::physical;
use super::Psx;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Pc(u32),
    /// Inclusive range.
    Read(u32, u32),
    Write(u32, u32),
    Irq(u8),
    DmaStart(u8),
    Gp0(u8),
    Gp1(u8),
    Unmapped,
    SideLoad,
}

fn hex(s: &str) -> Result<u32, String> {
    u32::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|_| format!("'{s}' is not a hex number"))
}

fn range(s: &str) -> Result<(u32, u32), String> {
    match s.split_once('-') {
        Some((a, b)) => Ok((hex(a)?, hex(b)?)),
        None => hex(s).map(|a| (a, a)),
    }
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let small = |max: u8| -> Result<u8, String> {
            arg.parse::<u8>().ok().filter(|n| *n <= max).ok_or_else(|| format!("'{s}': expected a number up to {max}"))
        };
        Ok(match kind {
            "pc" => Breakpoint::Pc(hex(arg)?),
            "read" => range(arg).map(|(a, b)| Breakpoint::Read(a, b))?,
            "write" => range(arg).map(|(a, b)| Breakpoint::Write(a, b))?,
            "irq" => Breakpoint::Irq(small(10)?),
            "dma" => Breakpoint::DmaStart(small(6)?),
            "gp0" => Breakpoint::Gp0(hex(arg)? as u8),
            "gp1" => Breakpoint::Gp1(hex(arg)? as u8),
            "unmapped" => Breakpoint::Unmapped,
            "sideload" => Breakpoint::SideLoad,
            _ => return Err(format!("unknown breakpoint '{s}'")),
        })
    }

    /// Why it stops at this cycle, if it does.
    pub fn hit(&self, p: &Psx) -> Option<String> {
        let h = &p.sys.happened;
        let inside = |a: u32, lo: u32, hi: u32| (physical(lo)..=physical(hi)).contains(&physical(a));
        match *self {
            Breakpoint::Pc(a) => {
                let pc = p.cpu.retired?;
                (physical(pc) == physical(a)).then(|| format!("breakpoint at {pc:08X}"))
            }
            Breakpoint::Read(lo, hi) => match p.cpu.mem_access {
                Some((false, a)) if inside(a, lo, hi) => Some(format!("read at {a:08X}")),
                _ => None,
            },
            Breakpoint::Write(lo, hi) => match p.cpu.mem_access {
                Some((true, a)) if inside(a, lo, hi) => Some(format!("write at {a:08X}")),
                _ => None,
            },
            Breakpoint::Irq(n) => {
                (h.irq_raised & (1 << n) != 0).then(|| format!("IRQ {n} ({}) raised", super::irq::NAMES[n as usize]))
            }
            Breakpoint::DmaStart(n) => {
                (h.dma_started & (1 << n) != 0).then(|| format!("DMA{n} ({}) started", super::dma::NAMES[n as usize]))
            }
            Breakpoint::Gp0(c) => (h.gp0 == Some(c)).then(|| format!("GP0({c:02X}h)")),
            Breakpoint::Gp1(c) => (h.gp1 == Some(c)).then(|| format!("GP1({c:02X}h)")),
            Breakpoint::Unmapped => h.unmapped.map(|a| format!("access to unmapped address {a:08X}")),
            Breakpoint::SideLoad => h.sideload.then(|| "EXE side-loaded".to_string()),
        }
    }
}
```

In `psx/mod.rs`:

- Add the field `pub breakpoints: Vec<Breakpoint>` to `Psx`, set to `vec![Breakpoint::Unmapped]` in `new`. Breakpoints are settings, not machine state, so `save` and `restore` leave them alone.
- At the end of `checks` (also reached when no instruction retired), add the code below. Move the `let Some(pc) = self.cpu.retired else { return };` part into its own `fn retire_checks(&mut self, pc: u32, trace: &mut Trace)`, called from `checks`, so the breakpoint check below always runs:

```rust
        if self.halted.is_none() {
            if let Some(why) = self.breakpoints.iter().find_map(|b| b.hit(self)) {
                self.stop = Some(Stop::Breakpoint(why));
            }
        }
```

`state.rs`:

```rust
//! The machine's state at the cursor as JSON, for the debugger's right column: registers, COP0,
//! the 5 pipeline stages (instruction, source line or BIOS symbol, stall cause), the bus owner,
//! the write buffer, interrupts, timers, DMA and GPUSTAT.

use super::bus::Owner;
use super::cpu::decode::{disasm, REG};
use super::cpu::STAGES;
use super::dma::NAMES as DMA_NAMES;
use super::Psx;
use crate::json::{arr, hex, obj, str};

impl Psx {
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let cpu = &self.cpu;
        let sys = &self.sys;
        let regs = arr(cpu.regs.iter().map(|&r| hex(r)));
        let named = obj(&REG.iter().zip(cpu.regs.iter()).map(|(n, &v)| (*n, hex(v))).collect::<Vec<_>>());
        let stages = arr(cpu.stages.iter().enumerate().map(|(k, s)| match s {
            None => obj(&[("stage", str(STAGES[k]))]),
            Some(s) => {
                let mut f = vec![
                    ("stage", str(STAGES[k])),
                    ("pc", hex(s.pc)),
                    ("text", str(&disasm(s.pc, s.word))),
                    ("delay", s.delay.to_string()),
                ];
                match line_of(s.pc) {
                    Some((file, line)) => {
                        f.push(("file", str(&file)));
                        f.push(("line", line.to_string()));
                    }
                    None => {
                        if let Some(l) = self.symbols.name_of(s.pc) {
                            f.push(("label", str(&l)));
                        }
                    }
                }
                obj(&f)
            }
        }));
        let bus = match sys.owner {
            Owner::Idle => "idle".to_string(),
            Owner::Cpu => "CPU".to_string(),
            Owner::Dma(n) => format!("DMA{n} ({})", DMA_NAMES[n as usize]),
        };
        let wbuf = arr(cpu.wbuf.entries().map(|e| obj(&[("addr", hex(e.addr)), ("value", hex(e.value)), ("size", e.size.to_string())])));
        let timers = arr(sys.timers.t.iter().map(|t| obj(&[("value", hex(t.value)), ("mode", hex(t.mode)), ("target", hex(t.target))])));
        let dma = arr(sys.dma.ch.iter().map(|c| obj(&[("madr", hex(c.madr)), ("bcr", hex(c.bcr)), ("chcr", hex(c.chcr))])));
        let stall = cpu.stall_now.map(|s| str(s.text())).unwrap_or("null".into());
        let halted = self.halted.as_deref().map(str).unwrap_or("null".into());
        obj(&[
            ("cycle", sys.cycle.to_string()),
            ("frame", sys.video.frame.to_string()),
            ("scanline", sys.video.line.to_string()),
            ("pc", hex(cpu.pc)),
            ("regs", regs),
            ("named", named),
            ("hi", hex(cpu.hi)),
            ("lo", hex(cpu.lo)),
            (
                "cop0",
                obj(&[
                    ("sr", hex(cpu.cop0.sr)),
                    ("cause", hex(cpu.cop0.cause)),
                    ("epc", hex(cpu.cop0.epc)),
                    ("badvaddr", hex(cpu.cop0.badvaddr)),
                ]),
            ),
            ("stages", stages),
            ("stall", stall),
            ("bus", str(&bus)),
            ("wbuf", wbuf),
            ("irq", obj(&[("stat", hex(sys.irq.stat)), ("mask", hex(sys.irq.mask))])),
            ("timers", timers),
            ("dma", obj(&[("dpcr", hex(sys.dma.dpcr)), ("dicr", hex(sys.dma.dicr)), ("ch", dma)])),
            ("gpustat", hex(sys.gpu.stat(&sys.video))),
            ("bios", self.bios_mode.to_string()),
            ("sideloaded", self.sideloaded.to_string()),
            ("halted", halted),
        ])
    }
}
```

If `json::hex` is a `fn(u32) -> String`, passing `str` directly to `map` works for `Option<&str>`.
Otherwise use a closure: `.map(|s| str(s))`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p necro-vm`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/necro-vm
git commit -m "Stop on instructions, memory ranges, interrupts, DMA and GPU commands, and describe the whole machine as JSON"
```

### Task 15: test programs

These programs run on the machine and check its results the way a program would. Each writes 600Dh
to RESULT when every check passes, or the number of the first failing check.

**Files:**
- Create: `tests/vm/psx/check.inc`, `tests/vm/psx/cpu.s`, `tests/vm/psx/exceptions.s`,
  `tests/vm/psx/irq_timers.s`, `tests/vm/psx/dma.s`
- Create: `crates/necro-vm/tests/common/mod.rs`, `crates/necro-vm/tests/psx_programs.rs`

**Interfaces:**
- Consumes: `Psx`, `Timeline` (Tasks 3, 13).
- Produces: `common::assemble(path: &str) -> Vec<u8>` (repo-relative path, PS-X EXE),
  `common::repo(path) -> PathBuf`, `common::result(&Psx) -> u32`, `common::RESULT`.

- [ ] **Step 1: Write the test harness** (it fails until the programs exist)

`crates/necro-vm/tests/common/mod.rs`:

```rust
//! Shared by the integration tests: assembling the repo's PlayStation sources with necro.

#![allow(dead_code)]

use necroassembler::assembler_for;
use necroassembler::source::StdFs;
use necro_vm::psx::Psx;
use std::path::{Path, PathBuf};

/// Where the test programs write 600Dh, or the number of the check that failed.
pub const RESULT: usize = 0x1F_0000;
pub const PASS: u32 = 0x600D;

pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// Assembles a repo source for the `psx` target: a PS-X EXE.
pub fn assemble(path: &str) -> Vec<u8> {
    let full = repo(path);
    let src = std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{path}: {e}"));
    let fs = StdFs { include_paths: vec![full.parent().unwrap().to_path_buf()] };
    let asm = assembler_for("psx", &fs).unwrap();
    match asm.assemble_source(&full.to_string_lossy(), &src) {
        Ok(o) => o.bytes,
        Err(f) => panic!("{path} does not assemble:\n{}", f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n")),
    }
}

pub fn result(p: &Psx) -> u32 {
    p.sys.ram.read32(RESULT)
}

/// The OpenBIOS files, if `tools/bios/build-openbios.sh` has built them.
pub fn openbios() -> Option<necro_vm::psx::Bios> {
    let rom = std::fs::read(repo("build/bios/openbios.bin")).ok()?;
    let sym = std::fs::read_to_string(repo("build/bios/openbios.sym")).unwrap_or_default();
    Some(necro_vm::psx::Bios { rom, symbols: necro_vm::psx::symbols::Symbols::parse(&sym) })
}
```

`crates/necro-vm/tests/psx_programs.rs`:

```rust
//! Runs tests/vm/psx/*.s on the machine: each program checks itself and writes 600Dh, or the
//! number of the first failing check, to 801F0000h.

mod common;

use common::{assemble, result, PASS};
use necro_vm::psx::Psx;
use necro_vm::{Machine, Timeline};

fn check(name: &str) {
    let exe = assemble(&format!("tests/vm/psx/{name}.s"));
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    for _ in 0..200 {
        if let Some(s) = t.run(100_000) {
            panic!("{name}: stopped at cycle {}: {s:?}", t.cycle());
        }
        if result(&t.m) != 0 {
            break;
        }
    }
    assert_eq!(result(&t.m), PASS, "{name}: check {} failed (cycle {})", result(&t.m), t.cycle());
}

#[test]
fn cpu() {
    check("cpu");
}

#[test]
fn exceptions() {
    check("exceptions");
}

#[test]
fn irq_timers() {
    check("irq_timers");
}

#[test]
fn dma() {
    check("dma");
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p necro-vm --test psx_programs`
Expected: 4 failures, each saying the program file is missing.

- [ ] **Step 3: Write the programs**

`tests/vm/psx/check.inc`:

```asm
# Checks for the necro-vm test programs. `expect` compares a register with a value and, if they
# differ, reports the check's number; `pass` reports 600Dh. A report writes RESULT and stops
# there. $k0 and $k1 are used, so exception handlers must not expect them preserved.

RESULT = 0x801F0000

.macro expect reg, value, id
        li      $k1, value
        bne     reg, $k1, report
        li      $k0, id                 # delay slot: the check's number
.endmacro

.macro pass
        b       report
        li      $k0, 0x600D
.endmacro

# Placed once, after the checks.
.macro report_here
report: la      $k1, RESULT
        sw      $k0, 0($k1)
hang:   b       hang
        nop
.endmacro
```

`li $k0, id` is one instruction for every check number used here (under 8000h), so it fits the
delay slot. `0x600D` fits as well.

`tests/vm/psx/cpu.s`:

```asm
# necro-vm test: the R3000A's instructions. Arithmetic, both delay slots, partial-word loads
# and stores, multiply and divide, including the divide-by-zero results.

        .set    noreorder
        .include "check.inc"

start:  li      $t0, 5
        addiu   $t1, $t0, -7
        expect  $t1, -2, 1
        li      $t2, 0x0F0F
        andi    $t3, $t2, 0x00FF
        expect  $t3, 0x0F, 2
        nor     $t4, $zero, $zero
        expect  $t4, -1, 3
        srl     $t5, $t4, 28
        expect  $t5, 0xF, 4
        slt     $t6, $t4, $zero
        expect  $t6, 1, 5
        sltu    $t6, $t4, $zero
        expect  $t6, 0, 6

        # the branch delay slot runs, the instruction after it doesn't
        li      $t0, 0
        b       1f
        addiu   $t0, $t0, 1
        addiu   $t0, $t0, 10
1:
        expect  $t0, 1, 7

        # jal links past its delay slot, which runs first
        jal     add_one
        li      $v0, 3
        expect  $v0, 4, 8

        # the load delay slot sees the old value
        la      $s0, data
        li      $t0, 1
        lw      $t0, 0($s0)
        move    $t1, $t0
        expect  $t1, 1, 9
        expect  $t0, 0x12345678, 10
        # a load whose delay slot writes the same register is lost
        lw      $t2, 0($s0)
        li      $t2, 7
        expect  $t2, 7, 11

        # unaligned word from data+1: bytes 56 34 12 DD
        lwr     $t3, 1($s0)
        lwl     $t3, 4($s0)
        nop
        expect  $t3, 0xDD123456, 12

        # unaligned store of 11223344h at buf+1
        la      $s1, buf
        li      $t0, 0x11223344
        swr     $t0, 1($s1)
        swl     $t0, 4($s1)
        lw      $t1, 0($s1)
        lw      $t2, 4($s1)
        nop
        expect  $t1, 0x22334400, 13
        expect  $t2, 0x00000011, 14

        # sign and zero extension
        lb      $t0, 7($s0)
        lbu     $t1, 7($s0)
        lh      $t2, 6($s0)
        lhu     $t3, 6($s0)
        nop
        expect  $t0, 0xFFFFFFAA, 15
        expect  $t1, 0xAA, 16
        expect  $t2, 0xFFFFAABB, 17
        expect  $t3, 0xAABB, 18

        # multiply and divide (MFLO/MFHI wait for the result)
        li      $t0, -3
        li      $t1, 7
        mult    $t0, $t1
        mflo    $t2
        mfhi    $t3
        expect  $t2, -21, 19
        expect  $t3, -1, 20
        li      $t0, 22
        li      $t1, -5
        div     $t0, $t1
        mflo    $t2
        mfhi    $t3
        expect  $t2, -4, 21
        expect  $t3, 2, 22
        div     $t0, $zero
        mflo    $t2
        mfhi    $t3
        expect  $t2, -1, 23
        expect  $t3, 22, 24
        lui     $t0, 0x8000
        li      $t1, -1
        div     $t0, $t1
        mflo    $t2
        mfhi    $t3
        expect  $t2, 0x80000000, 25
        expect  $t3, 0, 26
        divu    $t1, $zero
        mflo    $t2
        nop
        expect  $t2, 0xFFFFFFFF, 27

        pass
        report_here

add_one:
        jr      $ra
        addiu   $v0, $v0, 1

        .align  4
data:   .word   0x12345678, 0xAABBCCDD
buf:    .word   0, 0
```

`tests/vm/psx/exceptions.s`:

```asm
# necro-vm test: exceptions. A handler at the vector (80000080h) records EPC, Cause and BadVaddr
# in $s5, $s6 and $s7 and returns after the faulting instruction.

        .set    noreorder
        .include "check.inc"

start:  la      $t0, vector             # the vector: "j handler; nop", written through KSEG1
        li      $t1, RAM_UNCACHED + 0x80
        lw      $t2, 0($t0)
        lw      $t3, 4($t0)
        sw      $t2, 0($t1)
        sw      $t3, 4($t1)

sys_at: syscall
        nop
        srl     $t0, $s6, 2
        andi    $t0, $t0, 0x1F
        expect  $t0, 8, 1
        expect  $s5, sys_at, 2

        li      $t0, 0x7FFFFFFF
        li      $t1, 9
ov_at:  addi    $t1, $t0, 1             # overflow: $t1 is left alone
        nop
        expect  $t1, 9, 3
        srl     $t0, $s6, 2
        andi    $t0, $t0, 0x1F
        expect  $t0, 12, 4
        expect  $s5, ov_at, 5

        la      $t0, data
ad_at:  lw      $t1, 1($t0)             # misaligned: address error on load
        nop
        srl     $t2, $s6, 2
        andi    $t2, $t2, 0x1F
        expect  $t2, 4, 6
        expect  $s7, data + 1, 7
        expect  $s5, ad_at, 8

bp_at:  break   0
        nop
        srl     $t0, $s6, 2
        andi    $t0, $t0, 0x1F
        expect  $t0, 9, 9
        expect  $s5, bp_at, 10

        pass
        report_here

vector: j       handler
        nop

# MFC0 has a load delay: each value is used two instructions later.
handler:
        mfc0    $s5, $14                # EPC
        mfc0    $s6, $13                # Cause
        mfc0    $s7, $8                 # BadVaddr
        addiu   $k0, $s5, 4
        jr      $k0
        rfe                             # delay slot: back to the previous mode

        .align  4
data:   .word   0, 0
```

`tests/vm/psx/irq_timers.s`:

```asm
# necro-vm test: timers and interrupts. Timer 2 reaches its target and raises IRQ 6, which is
# polled and acknowledged; vblank is polled; then a vblank interrupt reaches the CPU, whose
# handler counts it in $s4.

        .set    noreorder
        .include "check.inc"

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)
        sw      $zero, I_STAT-IO($fp)   # writing 0 acknowledges everything

        li      $t0, 1000
        sh      $t0, T2_TARGET-IO($fp)
        li      $t0, 0x0018             # reset at the target, IRQ at the target, once
        sh      $t0, T2_MODE-IO($fp)
1:      lw      $t1, I_STAT-IO($fp)
        nop
        andi    $t1, $t1, 0x40
        beqz    $t1, 1b
        nop
        expect  $t1, 0x40, 1
        lhu     $t2, T2_MODE-IO($fp)
        nop
        andi    $t2, $t2, 0x0800        # "target reached"
        expect  $t2, 0x0800, 2

        li      $t0, 0xFFBF             # acknowledge IRQ 6 only
        sw      $t0, I_STAT-IO($fp)
        lw      $t1, I_STAT-IO($fp)
        nop
        andi    $t1, $t1, 0x40
        expect  $t1, 0, 3

        sw      $zero, I_STAT-IO($fp)
2:      lw      $t1, I_STAT-IO($fp)     # wait for vblank
        nop
        andi    $t1, $t1, 1
        beqz    $t1, 2b
        nop
        expect  $t1, 1, 4

        # the vector, then vblank through to the CPU
        la      $t0, vector
        li      $t1, RAM_UNCACHED + 0x80
        lw      $t2, 0($t0)
        lw      $t3, 4($t0)
        sw      $t2, 0($t1)
        sw      $t3, 4($t1)
        li      $s4, 0
        sw      $zero, I_STAT-IO($fp)
        li      $t0, 1
        sw      $t0, I_MASK-IO($fp)
        li      $t0, 0x0401             # IM2 (the interrupt controller) and IEc
        mtc0    $t0, $12
3:      blez    $s4, 3b
        nop
        mtc0    $zero, $12              # interrupts off before checking
        nop
        sltiu   $t0, $s4, 1
        expect  $t0, 0, 5
        mfc0    $t0, $13                # Cause: the exception code was 0, an interrupt
        nop
        andi    $t0, $t0, 0x7C
        expect  $t0, 0, 6

        pass
        report_here

vector: j       irq
        nop

# Acknowledge, count, and return to the interrupted instruction (EPC itself).
irq:    la      $k0, IO
        sw      $zero, I_STAT-IO($k0)
        addiu   $s4, $s4, 1
        mfc0    $k1, $14
        nop
        jr      $k1
        rfe
```

`tests/vm/psx/dma.s`:

```asm
# necro-vm test: DMA. Channel 6 clears an 8-entry ordering table; channel 2 sends a two-packet
# linked list to the GPU and raises its DICR flag and the DMA interrupt.

        .set    noreorder
        .include "check.inc"

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)
        sw      $zero, I_STAT-IO($fp)
        lw      $t0, DPCR-IO($fp)
        lui     $t1, 0x0800             # channel 6 enable (bit 27)
        or      $t0, $t0, $t1
        ori     $t0, $t0, 0x0800        # channel 2 enable (bit 11)
        sw      $t0, DPCR-IO($fp)

        la      $t0, ot + 7 * 4         # OTC fills from the last entry down
        sw      $t0, D6_MADR-IO($fp)
        li      $t0, 8
        sw      $t0, D6_BCR-IO($fp)
        li      $t0, 0x11000002
        sw      $t0, D6_CHCR-IO($fp)
1:      lw      $t0, D6_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 1b
        nop
        la      $s0, ot
        lw      $t0, 0($s0)
        lw      $t1, 28($s0)
        nop
        expect  $t0, 0x00FFFFFF, 1
        expect  $t1, (ot + 24) & 0xFFFFFF, 2

        li      $t0, 0x04000002         # GP1(04h): DMA from the CPU to GP0
        sw      $t0, GP1-IO($fp)
        lui     $t0, 0x0084             # DICR: channel 2 interrupt and master enable
        sw      $t0, DICR-IO($fp)
        la      $t0, list
        sw      $t0, D2_MADR-IO($fp)
        sw      $zero, D2_BCR-IO($fp)
        li      $t0, 0x01000401         # linked list, from RAM, start
        sw      $t0, D2_CHCR-IO($fp)
2:      lw      $t0, D2_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 2b
        nop
        lw      $t0, DICR-IO($fp)
        lw      $t2, I_STAT-IO($fp)
        lui     $t1, 0x0400             # channel 2 flag (bit 26)
        and     $t1, $t0, $t1
        expect  $t1, 0x04000000, 3
        srl     $t1, $t0, 31            # master flag
        expect  $t1, 1, 4
        andi    $t2, $t2, 0x08          # I_STAT: DMA (bit 3)
        expect  $t2, 0x08, 5

        pass
        report_here

        .align  4
ot:     .space  8 * 4
list:   .word   (1 << 24) | (pkt2 & 0xFFFFFF)
        .word   0xE1000000              # GP0(E1h): draw mode
pkt2:   .word   (1 << 24) | 0xFFFFFF    # the end marker
        .word   0xE2000000              # GP0(E2h): texture window
```

- [ ] **Step 4: Run the programs**

Run: `cargo test -p necro-vm --test psx_programs`
Expected: 4 passed.
- If a program fails to assemble, check its syntax against `examples/psx/*.s`: `.space`, `.align` and the macro forms are used there.
- If a check fails, its number points to the `expect`. Use `superpowers:systematic-debugging`, and compare with psx-spx before changing the machine.
- The program may also be wrong. Run it in MAME (Task 17's `compare.py`), which decides.

- [ ] **Step 5: Commit**

```bash
git add tests/vm crates/necro-vm/tests
git commit -m "Add PlayStation test programs that check the CPU, exceptions, interrupts, timers and DMA on the machine"
```

### Task 16: the examples, and snapshots on a real program

**Files:**
- Create: `crates/necro-vm/tests/psx_examples.rs`, `crates/necro-vm/tests/psx_snapshots.rs`

**Interfaces:**
- Consumes: `common` (Task 15), `Timeline`, `Psx`, `Stop`.

- [ ] **Step 1: Write the tests**

`crates/necro-vm/tests/psx_examples.rs`:

```rust
//! Every examples/psx program runs for 2 frames without stopping, except on the GTE, which is not
//! emulated yet.

mod common;

use common::{assemble, repo};
use necro_vm::psx::Psx;
use necro_vm::{Stop, Timeline};

/// Two NTSC frames.
const CYCLES: u64 = 2 * 571_212;

#[test]
fn every_example_runs_two_frames() {
    let mut failures = vec![];
    let mut names: Vec<_> = std::fs::read_dir(repo("examples/psx"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "s"))
        .collect();
    names.sort();
    for path in names {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let exe = assemble(&format!("examples/psx/{name}"));
        let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
        match t.run(CYCLES) {
            None => {}
            Some(Stop::Error(e)) if e.contains("GTE") => {}
            Some(s) => failures.push(format!("{name}: cycle {}: {s:?}", t.cycle())),
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
```

`crates/necro-vm/tests/psx_snapshots.rs`:

```rust
//! The timeline on a real program: any cycle reached through a snapshot is the same machine as
//! reached by running, and stepping back over a frame visits the same instructions as forwards.

mod common;

use common::assemble;
use necro_vm::psx::Psx;
use necro_vm::{Machine, Timeline, Trace};

fn program() -> Vec<u8> {
    assemble("examples/psx/interrupts.s")
}

fn hash_by_running(exe: &[u8], cycles: u64) -> u64 {
    let mut p = Psx::new(exe, None).unwrap();
    let mut t = Trace::default();
    while p.cycle() < cycles {
        p.tick(&mut t);
    }
    p.state_hash()
}

#[test]
fn seeking_matches_running() {
    let exe = program();
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    t.run(1_500_000);
    for c in [0, 99_999, 100_000, 100_001, 777_777, 1_234_567] {
        t.seek(c);
        assert_eq!(t.m.state_hash(), hash_by_running(&exe, c), "cycle {c}");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let exe = program();
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    // a step back replays from the snapshot before it: dense snapshots keep a frame's worth of
    // steps (about 300,000) fast, and put many boundaries in the walk
    t.every = 2_000;
    let mut forward = vec![];
    while t.cycle() < 571_212 {
        forward.push((t.step_instr(), t.m.retired()));
    }
    forward.pop(); // the last one is the start of the walk back
    let mut back = vec![];
    while back.len() < forward.len() {
        let c = t.step_back_instr();
        back.push((c, t.m.retired()));
    }
    back.reverse();
    assert_eq!(forward, back);
}
```

`stepping_back_over_a_frame_matches_forwards` steps hundreds of thousands of times, so mark it
`#[cfg_attr(debug_assertions, ignore)]`. It runs with `cargo test -p necro-vm --release`.

- [ ] **Step 2: Run them**

Run: `cargo test -p necro-vm --release --test psx_examples --test psx_snapshots`
Expected: 3 passed.
- A failing example names the stop. "unmapped" points to a register the bus doesn't decode; check psx-spx and add it.
- `seeking_matches_running` failing at a snapshot boundary means a component doesn't save some of its state. Find it by hashing each component's `save` output separately.

- [ ] **Step 3: Commit**

```bash
git add crates/necro-vm/tests
git commit -m "Check that every PlayStation example runs on the machine, and that seeking and stepping back match running forwards"
```

## Phase E: tools, MAME and OpenBIOS

### Task 17: instruction traces, compared with MAME

**Files:**
- Create: `crates/necro-vm/src/bin/necro-vm.rs`, `crates/necro-vm/tests/cli.rs`
- Create: `tools/vm/compare.py`, `tools/vm/test_compare.py`

**Interfaces:**
- Consumes: `Psx`, `Bios`, `Symbols`, `Machine` (Tasks 3, 13).
- Produces:
  - the command `necro-vm trace PROGRAM.EXE [--bios openbios.bin --symbols openbios.sym] [--cycles N] [--out trace.txt] [--ram ram.bin]`. It writes `cycle pc` lines (decimal cycle, 8-digit hex PC), one per instruction that retires, from the EXE's entry on.
  - `compare.py`, with `parse_mame_trace(lines)`, `parse_vm_trace(lines)` and `collapse(pcs, max_block=8)`, each returning a list of `(cycle, pc)` or `pc` items.

- [ ] **Step 1: Write the failing tests**

`crates/necro-vm/tests/cli.rs`:

```rust
//! The necro-vm command: an instruction trace from the entry point, and a RAM dump.

mod common;

use std::process::Command;

#[test]
fn traces_from_the_entry_and_dumps_ram() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("cpu.exe");
    std::fs::write(&exe, common::assemble("tests/vm/psx/cpu.s")).unwrap();
    let (trace, ram) = (dir.join("trace.txt"), dir.join("ram.bin"));
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm"))
        .args(["trace", exe.to_str().unwrap(), "--cycles", "300000", "--out", trace.to_str().unwrap(), "--ram", ram.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = std::fs::read_to_string(&trace).unwrap();
    let first = text.lines().next().unwrap();
    let (cycle, pc) = first.split_once(' ').unwrap();
    assert!(cycle.parse::<u64>().is_ok());
    assert_eq!(pc, "80010000", "the trace starts at the entry point");
    let ram = std::fs::read(&ram).unwrap();
    assert_eq!(ram.len(), 2 << 20);
    let r = common::RESULT;
    assert_eq!(u32::from_le_bytes(ram[r..r + 4].try_into().unwrap()), common::PASS);
    std::fs::remove_dir_all(&dir).ok();
}
```

Check that `examples`' and `tests/vm`'s EXEs load at 80010000h. If the psx target puts the entry
elsewhere, assert against the header's entry (bytes 10h–13h of the EXE) instead.

`tools/vm/test_compare.py`:

```python
"""Unit tests for compare.py's parsing and loop folding: python tools/vm/test_compare.py"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import compare  # noqa: E402


class Parsing(unittest.TestCase):
    def test_mame_trace_with_cycle_prefixes(self):
        lines = ["1234", "80010000: addiu     $t0,$zero,$5", "1240 80010004: nop", "junk", "8001000C: j $80010000"]
        self.assertEqual(compare.parse_mame_trace(lines), [(1234, 0x80010000), (1240, 0x80010004), (None, 0x8001000C)])

    def test_vm_trace(self):
        self.assertEqual(compare.parse_vm_trace(["17 80010000", "", "25 80010004"]), [(17, 0x80010000), (25, 0x80010004)])


class Folding(unittest.TestCase):
    def test_a_repeated_block_is_kept_once(self):
        pcs = [1, 2, 3, 2, 3, 2, 3, 4]
        self.assertEqual(compare.collapse(pcs), [1, 2, 3, 4])

    def test_a_one_instruction_loop(self):
        self.assertEqual(compare.collapse([5, 9, 9, 9, 9, 6]), [5, 9, 6])

    def test_loops_of_different_lengths_match_after_folding(self):
        mame = [1, 2, 3] + [4, 5] * 100 + [6]
        ours = [1, 2, 3] + [4, 5] * 97 + [6]
        self.assertEqual(compare.collapse(mame), compare.collapse(ours))

    def test_long_blocks_are_not_folded(self):
        pcs = list(range(10)) * 2
        self.assertEqual(compare.collapse(pcs), pcs)


class FirstDifference(unittest.TestCase):
    def test_reports_the_index(self):
        self.assertEqual(compare.first_difference([1, 2, 3], [1, 2, 4]), 2)
        self.assertIsNone(compare.first_difference([1, 2], [1, 2, 3]))


if __name__ == "__main__":
    unittest.main()
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm --test cli` (fails: no `necro-vm` binary) and
`python tools/vm/test_compare.py` (fails: no module `compare`).

- [ ] **Step 3: Implement the command**

`crates/necro-vm/src/bin/necro-vm.rs`:

```rust
//! necro-vm on the command line, for comparing with MAME (tools/vm/compare.py):
//!
//!     necro-vm trace PROGRAM.EXE [--bios openbios.bin --symbols openbios.sym] [--cycles N]
//!                                [--out trace.txt] [--ram ram.bin]
//!
//! Runs the PlayStation for N cycles (default 2 frames) and writes "cycle pc" for every
//! instruction that finishes, from the first time the EXE's entry point does on, then the 2 MB
//! of RAM. Stops early, with the reason on stderr, if the machine halts.

use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::{Bios, Psx};
use necro_vm::{Machine, Trace};
use std::io::Write;
use std::process::exit;

fn fail(msg: &str) -> ! {
    eprintln!("necro-vm: {msg}");
    exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("trace") || args.len() < 2 {
        fail("usage: necro-vm trace PROGRAM.EXE [--bios FILE --symbols FILE] [--cycles N] [--out FILE] [--ram FILE]");
    }
    let mut opt = std::collections::HashMap::new();
    let mut k = 2;
    while k < args.len() {
        let Some(name) = args[k].strip_prefix("--") else { fail(&format!("unexpected argument '{}'", args[k])) };
        let Some(v) = args.get(k + 1) else { fail(&format!("--{name} needs a value")) };
        opt.insert(name.to_string(), v.clone());
        k += 2;
    }
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    let exe = read(&args[1]);
    let bios = opt.get("bios").map(|p| Bios {
        rom: read(p),
        symbols: opt.get("symbols").map(|s| Symbols::parse(&String::from_utf8_lossy(&read(s)))).unwrap_or_default(),
    });
    let cycles: u64 = opt.get("cycles").map(|c| c.parse().unwrap_or_else(|_| fail("--cycles: not a number"))).unwrap_or(2 * 571_212);
    let mut psx = Psx::new(&exe, bios).unwrap_or_else(|e| fail(&e));
    psx.breakpoints.clear();
    let entry = psx.exe.pc;
    let mut out: Box<dyn Write> = match opt.get("out") {
        Some(p) => Box::new(std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(&format!("{p}: {e}"))))),
        None => Box::new(std::io::BufWriter::new(std::io::stdout())),
    };
    let mut trace = Trace::default();
    let mut started = false;
    while psx.cycle() < cycles {
        psx.tick(&mut trace);
        if let Some(why) = psx.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", psx.cycle());
            break;
        }
        if let Some(pc) = psx.retired() {
            started |= pc == entry;
            if started {
                writeln!(out, "{} {pc:08X}", psx.cycle() - 1).unwrap();
            }
        }
    }
    out.flush().unwrap();
    if let Some(p) = opt.get("ram") {
        std::fs::write(p, psx.sys.ram.bytes()).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}
```

The cycle written is the one the instruction retired in (`cycle() - 1` after the tick). Keep
`necro_vm::psx::symbols` public: Task 4 declares `pub mod symbols`.

- [ ] **Step 4: Implement compare.py**

`tools/vm/compare.py`:

```python
#!/usr/bin/env python3
"""Runs a PlayStation program in necro-vm and in MAME and compares them: the instructions
executed, from the entry point on, and the RAM at the end. Cycle counts are compared too, but
only reported: MAME's timing is not exact either. Runs in the necro-tools Docker image:

    python3 tools/vm/compare.py --necro target/release/necro --vm target/release/necro-vm \\
        tests/vm/psx/cpu.s [--frames 2] [--bios build/bios/openbios.bin]

Without --bios, MAME boots the stand-in BIOS (tests/emulator/support/psx_bios.s) with the
program built in, and necro-vm loads the program directly. With --bios (OpenBIOS), both boot it
and side-load the program at the shell; 180 frames are added for the boot. Loops are folded
before comparing (a block of up to 8 instructions repeated is kept once), since a loop waiting
for hardware runs a different number of times when timing differs. Exits 1 if the instructions
differ, or the RAM does for a tests/vm program.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
FRAME = 571212
BOOT_FRAMES = 180

LUA = """
local dbg = manager.machine.debugger
dbg:command('bpset {ENTRY},1,{trace {TRACE},0,noloop,{tracelog "%d ",totalcycles};bpclear;g}')
dbg:command('g')
local frames = 0
sub = emu.add_machine_frame_notifier(function()
    frames = frames + 1
    if frames == {FRAMES} then
        dbg:command('trace off')
        local mem = manager.machine.devices[":maincpu"].spaces["program"]
        local f = io.open("{RAM}", "wb")
        for a = 0x80000000, 0x801FFFFC, 4 do
            f:write(string.pack("<I4", mem:read_u32(a)))
        end
        f:close()
        manager.machine:exit()
    end
end)
"""


def parse_mame_trace(lines):
    """(cycle or None, pc) per instruction. MAME writes "PC: disassembly"; the tracelog action
    writes the cycle count before it, on the same line or the one before."""
    out, pending = [], None
    for line in lines:
        m = re.match(r"\s*(?:(\d+)\s+)?([0-9A-Fa-f]{8}):", line)
        if m:
            cycle = int(m.group(1)) if m.group(1) else pending
            out.append((cycle, int(m.group(2), 16)))
            pending = None
        elif re.fullmatch(r"\s*\d+\s*", line):
            pending = int(line)
    return out


def parse_vm_trace(lines):
    out = []
    for line in lines:
        f = line.split()
        if len(f) == 2:
            out.append((int(f[0]), int(f[1], 16)))
    return out


def collapse(pcs, max_block=8):
    """Folds a block of up to max_block PCs repeated back to back into one copy."""
    out = []
    for pc in pcs:
        out.append(pc)
        for n in range(1, max_block + 1):
            if len(out) >= 2 * n and out[-n:] == out[-2 * n:-n]:
                del out[-n:]
                break
    return out


def first_difference(a, b):
    """The first index where a and b differ, or None if one is a prefix of the other."""
    for k, (x, y) in enumerate(zip(a, b)):
        if x != y:
            return k
    return None


def drift(vm, mame):
    """Lines comparing the cycles each took to reach the same instructions."""
    out = []
    v0, m0 = vm[0][0], mame[0][0]
    if m0 is None:
        return ["MAME's trace has no cycle counts"]
    step = max(1, min(len(vm), len(mame)) // 10)
    for k in range(0, min(len(vm), len(mame)), step):
        (vc, vpc), (mc, mpc) = vm[k], mame[k]
        if vpc != mpc or mc is None:
            break
        out.append(f"  instruction {k:>8} at {vpc:08X}: necro-vm {vc - v0:>10}  MAME {mc - m0:>10}")
    return out


def run(cmd, **kw):
    r = subprocess.run(cmd, capture_output=True, text=True, **kw)
    if r.returncode != 0:
        sys.exit(f"{' '.join(cmd)} failed:\n{r.stdout}\n{r.stderr}")
    return r


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("--vm", required=True)
    ap.add_argument("--frames", type=int, default=2)
    ap.add_argument("--bios", help="OpenBIOS's openbios.bin (with openbios.sym next to it)")
    ap.add_argument("program")
    args = ap.parse_args()
    strict_ram = "tests/vm/" in os.path.abspath(args.program).replace("\\", "/")
    frames = args.frames + (BOOT_FRAMES if args.bios else 0)
    with tempfile.TemporaryDirectory() as tmp:
        exe = os.path.join(tmp, "program.exe")
        run([os.path.abspath(args.necro), "-t", "psx", "-o", exe, args.program])
        entry = int.from_bytes(open(exe, "rb").read()[0x10:0x14], "little")

        vm_trace, vm_ram = os.path.join(tmp, "vm.txt"), os.path.join(tmp, "vm.bin")
        cmd = [os.path.abspath(args.vm), "trace", exe, "--cycles", str(frames * FRAME), "--out", vm_trace, "--ram", vm_ram]
        if args.bios:
            cmd += ["--bios", args.bios, "--symbols", os.path.splitext(args.bios)[0] + ".sym"]
        r = run(cmd)
        if r.stderr:
            print(r.stderr.strip())

        roms = os.path.join(tmp, "roms")
        os.makedirs(os.path.join(roms, "psu"))
        os.makedirs(os.path.join(roms, "psx_cd"))
        for d, name, size in [("psu", "ram.ic304", 1024), ("psu", "scea.ic304", 16384), ("psu", "test.ic304", 512),
                              ("psx_cd", "424660.bin", 16896)]:
            with open(os.path.join(roms, d, name), "wb") as f:
                f.write(bytes(size))
        if args.bios:
            shutil.copy(args.bios, os.path.join(roms, "psu", "ps-20a.bin"))
            media = ["-quik", exe]
        else:
            run([os.path.abspath(args.necro), "-t", "mips", "-I", tmp, "-o", os.path.join(roms, "psu", "ps-20a.bin"),
                 os.path.join(ROOT, "tests", "emulator", "support", "psx_bios.s")])
            media = []
        mame_trace, mame_ram = os.path.join(tmp, "mame.txt"), os.path.join(tmp, "mame.bin")
        lua = os.path.join(tmp, "compare.lua")
        with open(lua, "w") as f:
            f.write(LUA.replace("{ENTRY}", f"{entry:X}").replace("{TRACE}", mame_trace)
                    .replace("{FRAMES}", str(frames)).replace("{RAM}", mame_ram))
        subprocess.run(["mame", "psu", "-rompath", roms, *media, "-debug", "-debugger", "none",
                        "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
                        "-seconds_to_run", str(frames // 60 + 30), "-autoboot_script", lua],
                       capture_output=True, text=True, timeout=600)

        vm = parse_vm_trace(open(vm_trace).read().splitlines())
        mame = parse_mame_trace(open(mame_trace).read().splitlines()) if os.path.exists(mame_trace) else []
        if not mame:
            sys.exit("MAME wrote no trace: check the Lua script's debugger commands with `mame psu -debug`")
        a, b = collapse([pc for _, pc in vm]), collapse([pc for _, pc in mame])
        ok = True
        k = first_difference(a, b)
        if k is None:
            print(f"instructions match: {min(len(a), len(b))} after folding loops "
                  f"(necro-vm ran {len(vm)}, MAME {len(mame)})")
        else:
            ok = False
            print(f"instructions differ at {k} (after folding loops):")
            for j in range(max(0, k - 5), min(k + 6, len(a), len(b))):
                print(f"  {'>' if j == k else ' '} necro-vm {a[j]:08X}   MAME {b[j]:08X}")
        print("cycles to reach the same instructions:")
        print("\n".join(drift(vm, mame)))

        ra, rb = open(vm_ram, "rb").read(), open(mame_ram, "rb").read()
        diffs = [i for i in range(0, min(len(ra), len(rb)), 4) if ra[i:i + 4] != rb[i:i + 4]]
        if diffs:
            print(f"RAM differs in {len(diffs)} words, first at: " + ", ".join(f"{0x80000000 + i:08X}" for i in diffs[:8]))
            ok = ok and not strict_ram
        else:
            print("RAM matches")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
```

- [ ] **Step 5: Run the tests**

Run: `cargo test -p necro-vm --test cli` and `python tools/vm/test_compare.py`
Expected: 1 passed, and 7 tests OK.

- [ ] **Step 6: Compare against MAME on the build box**

Sync the tree (see Global constraints). Then, in `~/necro-build`:

```bash
cargo build --release -p necro-cli -p necro-vm
for p in tests/vm/psx/*.s examples/psx/*.s; do
  echo "== $p"
  docker run --rm --shm-size=1g -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools \
    python3 tools/vm/compare.py --necro target/release/necro --vm target/release/necro-vm "$p"
done
```

- The first run checks the Lua script's debugger commands. If MAME writes no trace, run `mame psu -debug` by hand and try the `bpset`/`trace` line in its console.
- MAME's PSX disassembly may print the PC in another form. Adjust `parse_mame_trace`'s pattern and its test together.
- Each difference is either a machine bug or a test program bug. Fix machine bugs here, test first (`superpowers:systematic-debugging`), and note the cycle drift in the commit message.

- [ ] **Step 7: Commit**

```bash
git add crates/necro-vm tools/vm
git commit -m "Compare the machine with MAME instruction by instruction, reporting how far the cycle counts drift"
```

### Task 18: building OpenBIOS

**Files:**
- Create: `tools/bios/build-openbios.sh`
- Modify: `tools/docker/Dockerfile` (the final stage's packages), `tools/build-web.sh`, `.gitignore`

**Interfaces:**
- Produces: `build/bios/openbios.bin` (524,288 bytes), `build/bios/openbios.sym` (`address name` lines) and `build/bios/LICENSE`. `tools/build-web.sh` copies them to `web/bios/`.

- [ ] **Step 1: Add the cross compiler to the image**

In `tools/docker/Dockerfile`, add `g++-mipsel-linux-gnu make git` to the final stage's
`apt-get install` list. Put them after `binutils-mips-linux-gnu`, so the MIPS tools stay together:

```dockerfile
      cc65 binutils-z80 binutils-m68k-linux-gnu binutils-mips-linux-gnu g++-mipsel-linux-gnu make git \
```

Add to the comment at the top: `OpenBIOS is built with the MIPS cross compiler (tools/bios/build-openbios.sh).`

- [ ] **Step 2: Write the build script**

`tools/bios/build-openbios.sh`:

```sh
#!/bin/sh
# Builds OpenBIOS, PCSX-Redux's free PlayStation BIOS (MIT licence), from source into build/bios:
# openbios.bin (512 KB), openbios.sym (its function names, "address name") and LICENSE. The
# debugger can boot it, and the emulator tests run under it in MAME. Runs in necro-tools:
#
#   docker run --rm -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools \
#       tools/bios/build-openbios.sh
set -e
cd "$(dirname "$0")/../.."
REPO=https://github.com/pcsx-redux/nugget.git
COMMIT=200ed60e1905d72ff0f49e95772689be0b2ba0e9
SRC=build/bios/nugget

mkdir -p build/bios
[ -d "$SRC/.git" ] || git init -q "$SRC"
git -C "$SRC" fetch -q --depth 1 "$REPO" "$COMMIT"
git -C "$SRC" checkout -q FETCH_HEAD
git -C "$SRC" submodule update -q --init --depth 1 --recursive
make -C "$SRC/openbios" PREFIX=mipsel-linux-gnu -j"$(nproc)"

cp "$SRC/openbios/openbios.bin" build/bios/openbios.bin
size=$(wc -c < build/bios/openbios.bin)
if [ "$size" -ne 524288 ]; then
    echo "openbios.bin is $size bytes, expected 524288" >&2
    exit 1
fi
mipsel-linux-gnu-nm "$SRC/openbios/openbios.elf" | awk '$2 ~ /^[TtWw]$/ { print $1, $3 }' > build/bios/openbios.sym
cp "$SRC/LICENSE" build/bios/LICENSE
echo "built build/bios/openbios.bin ($(wc -l < build/bios/openbios.sym) symbols)"
```

`build/` is already ignored by git.

- [ ] **Step 3: Ship it with the playground**

In `tools/build-web.sh`, before `ls -l web/pkg`:

```sh
# OpenBIOS for the debugger's "Boot with OpenBIOS" (built by tools/bios/build-openbios.sh)
if [ -f build/bios/openbios.bin ]; then
    mkdir -p web/bios
    cp build/bios/openbios.bin build/bios/openbios.sym build/bios/LICENSE web/bios/
fi
```

In `.gitignore`, after `web/examples/`, add `web/bios/`.

- [ ] **Step 4: Build it on the build box**

```bash
docker build -t necro-tools tools/docker
docker run --rm -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools tools/bios/build-openbios.sh
ls -l build/bios
head -3 build/bios/openbios.sym
```

Expected: `openbios.bin` of 524288 bytes, and a few hundred symbols, among them a reset entry.
- If `make` fails because the default shell (psyqo) needs something the image lacks, add `OPENBIOS_SHELL=shell` to the `make` line. That is the plain C shell; say so in the script's comment.
- If `make` wants `mipsel-none-elf-*`, check that `PREFIX` reached it: `make -n ... | head`.

Copy the three files back to the Windows checkout for the local tests:
`scp roberto@192.168.173.111:necro-build/build/bios/* build/bios/` (create `build/bios` first).

- [ ] **Step 5: Commit**

```bash
git add tools/bios tools/docker/Dockerfile tools/build-web.sh .gitignore
git commit -m "Build OpenBIOS from source in the tools image, and ship it with the playground"
```

### Task 19: booting OpenBIOS on the machine

**Files:**
- Create: `crates/necro-vm/tests/openbios.rs`

**Interfaces:**
- Consumes: `common::openbios()`, `assemble`, `result` (Task 15), `Breakpoint::SideLoad` (Task 14).

- [ ] **Step 1: Write the tests**

`crates/necro-vm/tests/openbios.rs`:

```rust
//! OpenBIOS on the machine: it boots to the shell, where the program is side-loaded, and the
//! test programs and examples then run as they do without a BIOS. Skipped (with a message) when
//! build/bios/openbios.bin hasn't been built; release builds only, since the boot takes tens of
//! millions of cycles.

mod common;

use common::{assemble, openbios, repo, result, PASS};
use necro_vm::psx::breakpoint::Breakpoint;
use necro_vm::psx::Psx;
use necro_vm::{Stop, Timeline};

const BOOT_LIMIT: u64 = 100_000_000;

/// The machine booted through OpenBIOS, stopped just after the side-load; None without OpenBIOS.
fn booted(source: &str) -> Option<Timeline<Psx>> {
    let Some(bios) = openbios() else {
        eprintln!("skipped: build/bios/openbios.bin is missing (tools/bios/build-openbios.sh builds it)");
        return None;
    };
    let mut t = Timeline::new(Psx::new(&assemble(source), Some(bios)).unwrap());
    t.m.breakpoints.push(Breakpoint::SideLoad);
    match t.run(BOOT_LIMIT) {
        Some(Stop::Breakpoint(why)) if why.contains("side-loaded") => {}
        other => panic!("OpenBIOS did not reach the shell: {other:?} at cycle {}", t.cycle()),
    }
    t.m.breakpoints.retain(|b| *b != Breakpoint::SideLoad);
    Some(t)
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn openbios_boots_to_the_shell_and_the_test_programs_pass() {
    for name in ["cpu", "exceptions", "irq_timers", "dma"] {
        let Some(mut t) = booted(&format!("tests/vm/psx/{name}.s")) else { return };
        eprintln!("{name}: side-loaded at cycle {}", t.cycle());
        for _ in 0..200 {
            if let Some(s) = t.run(100_000) {
                panic!("{name}: stopped at cycle {}: {s:?}", t.cycle());
            }
            if result(&t.m) != 0 {
                break;
            }
        }
        assert_eq!(result(&t.m), PASS, "{name}: check {} failed through OpenBIOS", result(&t.m));
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn every_example_runs_two_frames_through_openbios() {
    let mut names: Vec<String> = std::fs::read_dir(repo("examples/psx"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    let mut failures = vec![];
    for name in names {
        let Some(mut t) = booted(&format!("examples/psx/{name}")) else { return };
        match t.run(2 * 571_212) {
            None => {}
            Some(Stop::Error(e)) if e.contains("GTE") => {}
            Some(s) => failures.push(format!("{name}: cycle {}: {s:?}", t.cycle())),
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
```

- [ ] **Step 2: Run them**

Run: `cargo test -p necro-vm --release --test openbios -- --nocapture`
Expected: 2 passed, with the side-load cycle printed for each program.
- If the watchdog fires, its message names the BIOS function that loops. Read it in `build/bios/nugget/openbios`, find what it waits for, and make the stub answer as the hardware does. Add a unit test for that stub first.
- If the unmapped breakpoint fires, decode the register in `bus.rs` (psx-spx says what it is), test first.
- An example might use the kernel's exception handler differently from the stand-in BIOS. If so, fix the example only if it is wrong on real hardware too.

- [ ] **Step 3: Commit**

```bash
git add crates/necro-vm
git commit -m "Boot OpenBIOS on the machine and run the test programs and examples through it"
```

(Include any stub fixes the boot needed, with their tests, in this commit, and name them in the
message.)

### Task 20: emulator tests through OpenBIOS in MAME

**Files:**
- Modify: `tools/emulator/run_tests.py`, `tests/emulator/psx/cpu_test.s`

**Interfaces:**
- Produces: the test header line `; BIOS openbios` or `; BIOS both`. A one-word value picks the BIOS; the three-word form, `; BIOS target source dest`, still builds a ROM from `tests/emulator/support`. Tests whose OpenBIOS run can't happen (no `build/bios/openbios.bin`) print `SKIP`.

- [ ] **Step 1: Make cpu_test.s run under a real kernel**

OpenBIOS keeps its tables in the first 64 KB of RAM. `cpu_test.s` writes its results at 80000100h,
inside them. Move them to 80100000h:
- `RESULT = 0x80100000`
- the four `EXPECT` lines: `$80100000`, `$80100004`, `$80100010`, `$80100018`

Check that the stand-in BIOS still passes it:

```bash
docker run --rm --shm-size=1g -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools   python3 tools/emulator/run_tests.py --necro target/release/necro tests/emulator/psx/cpu_test.s
```

Expected: `PASS tests/emulator/psx/cpu_test.s`.

- [ ] **Step 2: Run the OpenBIOS variant**

In `tools/emulator/run_tests.py`:

1. Document the key in the module docstring, after `; BOOT`:

```
    ; BIOS openbios | both      PlayStation: run under OpenBIOS (build/bios/openbios.bin, from
                                tools/bios/build-openbios.sh) as MAME's BIOS, with the program
                                side-loaded by quickload at the shell; "both" also runs it as
                                BOOT/BIOS say. Skipped when OpenBIOS hasn't been built.
```

2. Add near the top:

```python
OPENBIOS = os.path.join(ROOT, "build", "bios", "openbios.bin")
# OpenBIOS takes about 3 seconds to boot to the shell
OPENBIOS_BOOT_FRAMES = 180


def bios_modes(meta):
    """How to run a test: under its own BOOT/BIOS ROMs ("own"), OpenBIOS, or both."""
    word = meta.get("bios", "").split()
    if len(word) == 1:
        return {"openbios": ["openbios"], "both": ["own", "openbios"]}[word[0]]
    return ["own"]
```

3. Give `run_test` a `mode` parameter, default `"own"`. At its start:

```python
    if mode == "openbios":
        return run_openbios(necro, path, rompath, tmp, meta)
```

and in the existing body, only build the three-word `BIOS` ROM when `len(bios) == 3`.

4. Add:

```python
def run_openbios(necro, path, rompath, tmp, meta):
    """The program as an EXE, side-loaded by MAME's quickload once OpenBIOS reaches its shell."""
    if not os.path.exists(OPENBIOS):
        return None, "build/bios/openbios.bin is missing: tools/bios/build-openbios.sh builds it"
    exe = os.path.join(tmp, "program.exe")
    r = subprocess.run([necro, "-t", meta["platform"], "-o", exe, path], capture_output=True, text=True)
    if r.returncode != 0:
        return False, "assembly failed:\n" + r.stderr
    bios_dir = os.path.join(tmp, "openbios-roms")
    os.makedirs(os.path.join(bios_dir, "psu"), exist_ok=True)
    shutil.copy(OPENBIOS, os.path.join(bios_dir, "psu", "ps-20a.bin"))
    frames = int(meta.get("frames", "60")) + OPENBIOS_BOOT_FRAMES
    checks = ", ".join(f"{{{a}, {len(d)}}}" for a, d in meta["expect"])
    lua = os.path.join(tmp, "check.lua")
    with open(lua, "w") as f:
        f.write(LUA.replace("{CHECKS}", "{" + checks + "}").replace("{FRAMES}", str(frames)))
    cmd = ["mame", *meta["driver"].split(), "-rompath", bios_dir + ";" + rompath, "-quik", exe,
           "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo", "-seconds_to_run", "90",
           "-autoboot_script", lua]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    got = {}
    for line in r.stdout.splitlines():
        m = re.match(r"MEM ([0-9A-F]+) (.*)", line)
        if m:
            got[int(m.group(1), 16)] = [int(b, 16) for b in m.group(2).split()]
    return compare(meta, got, r.stdout + r.stderr)
```

5. Add `; BIOS both` to `cpu_test.s`'s header, after the `; BOOT` line.

6. In `main`, run each mode and report it, counting skips apart:

```python
        skipped = 0
        runs = 0
        for t in tests:
            for mode in bios_modes(parse_header(t)):
                runs += 1
                ok, msg = run_test(necro, t, rompath, tmp, mode)
                label = os.path.relpath(t, ROOT) + (" (OpenBIOS)" if mode == "openbios" else "")
                if ok is None:
                    print(f"SKIP {label}: {msg}")
                    skipped += 1
                    continue
                print(f"{'PASS' if ok else 'FAIL'} {label}")
                if not ok:
                    print(msg)
                    failed += 1
    print(f"{runs - failed - skipped}/{runs} passed" + (f", {skipped} skipped" if skipped else ""))
```

The parsed header is read twice per test (once here, once in `run_test`), which is cheap; keep
`run_test`'s signature otherwise unchanged.

- [ ] **Step 3: Run the emulator tests on the build box**

```bash
docker run --rm --shm-size=1g -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools \
  python3 tools/emulator/run_tests.py --necro target/release/necro tests/emulator/psx/cpu_test.s
docker run --rm --shm-size=1g -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools \
  python3 tools/emulator/run_tests.py --necro target/release/necro
```

Expected: `PASS tests/emulator/psx/cpu_test.s` and `PASS tests/emulator/psx/cpu_test.s (OpenBIOS)`, then
every other test as before.
- If the OpenBIOS run reads zeros, the program never ran. Run MAME by hand with `-window` under Xvfb, or raise `OPENBIOS_BOOT_FRAMES`, and check that `-quik` loaded it (MAME logs the quickload).
- MAME may refuse `-quik` for `psu`. If so, use the `psx` driver family member that offers it (`mame psu -listmedia` shows the media), and note it in the docstring.

- [ ] **Step 4: Compare through OpenBIOS too**

```bash
docker run --rm --shm-size=1g -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools \
  python3 tools/vm/compare.py --necro target/release/necro --vm target/release/necro-vm \
  --bios build/bios/openbios.bin tests/vm/psx/cpu.s
```

Expected: instructions match from the entry point on.

- [ ] **Step 5: Commit**

```bash
git add tools/emulator/run_tests.py tests/emulator/psx/cpu_test.s
git commit -m "Run the PlayStation emulator tests under OpenBIOS in MAME as well, with the program side-loaded"
```

## Phase F: the debugger in the playground

### Task 21: the debugging session and its WASM API

The session logic lives in `necro-vm`, where Rust tests can reach it. `crates/necro-wasm` is
built with `test = false`. The WASM class only converts arguments.

**Files:**
- Create: `crates/necro-vm/src/psx/session.rs`, `crates/necro-wasm/src/debugger.rs`, `tools/web/tests/debugger.test.mjs`
- Modify:
  - `crates/necro-vm/src/psx/mod.rs` (`pub mod session;`)
  - `crates/necro-wasm/Cargo.toml` (add `necro-vm = { path = "../necro-vm" }` to `[dependencies]`)
  - `crates/necro-wasm/src/lib.rs` (`mod debugger;` and `pub use debugger::Debugger;`, plus a sentence on it in the module docs)

**Interfaces:**
- Consumes: `Psx`, `Bios`, `Breakpoint`, `state_json` (Tasks 13–14), `Timeline`, `merge`, `Lane` (Tasks 2–3).
- Produces:
  - `session::Line { file, line, address, length }`
  - `session::Session` with:
    - `new(exe, Option<Bios>, &[Line])`, `pub t`, `line_of(pc)`
    - `run(max) -> String`: JSON `{"cycle":N,"stop":null|{"kind":"breakpoint"|"error","text":...}}`
    - `step_cycle(i64) -> u64`, `step_instr(i64) -> u64`, `seek(u64)`
    - `set_breakpoints(&[String]) -> Result<(), String>`
    - `state() -> String`: `state_json` plus `"frontier"`
    - `memory(addr, len, space) -> Vec<u8>`, where `space` is `"cpu"`, `"vram"` or `"spu"`
    - `events(from, to, &[String], width) -> String`: JSON `{"runs":[...],"points":[...],"too_wide":bool}`
    - `find(kind, query, from, forward) -> Option<u64>`
  - `session::EVENTS_MAX`
  - In JS, `Debugger` with:
    - `Debugger.load(target, exe, listing, options)` and `Debugger.lanes()`
    - `run(max)`, `step_cycle(n)`, `step_instr(n)`, `seek(c)`, `set_breakpoints([...])`
    - `state()`, `memory(addr, len, space)`, `events(from, to, lanes, width)`
    - `find(kind, query, from, forward)` (undefined when nothing matches), `cycle()`, `frontier()`, `free()`
    - Cycles are JS numbers. Every JSON answer is a string for `JSON.parse`.

- [ ] **Step 1: Write the failing Rust tests** (bottom of `session.rs`)

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::exe::tests::exe_bytes;

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// li $t0, 0x12345 (two words, line 3); loop: addiu $t1, $t1, 1 (line 4); b loop; nop
    fn session() -> Session {
        let code = [0x3C08_0001, 0x3508_2345, 0x2529_0001, 0x1000_FFFE, 0];
        let listing = [
            Line { file: "main.s".into(), line: 3, address: 0x8001_0000, length: 8 },
            Line { file: "main.s".into(), line: 4, address: 0x8001_0008, length: 4 },
            Line { file: "main.s".into(), line: 2, address: 0x8001_0000, length: 0 }, // a label
        ];
        Session::new(&exe_bytes(0x8001_0000, 0x8001_0000, &words(&code)), None, &listing).unwrap()
    }

    #[test]
    fn lines_cover_every_word_and_every_segment() {
        let s = session();
        assert_eq!(s.line_of(0x8001_0004), Some(("main.s".into(), 3)));
        assert_eq!(s.line_of(0xA001_0008), Some(("main.s".into(), 4)));
        assert_eq!(s.line_of(0x8001_0010), None);
    }

    #[test]
    fn runs_steps_and_steps_back() {
        let mut s = session();
        assert_eq!(s.run(1000), "{\"cycle\":1000,\"stop\":null}");
        assert_eq!(s.step_cycle(-10), 990);
        assert_eq!(s.step_cycle(3), 993);
        let after = s.step_instr(1);
        assert!(after > 993);
        let before = s.step_instr(-2);
        assert!(before < after);
        s.set_breakpoints(&["unmapped".into(), "pc:80010008".into()]).unwrap();
        let r = s.run(10_000);
        assert!(r.contains("\"kind\":\"breakpoint\"") && r.contains("80010008"), "{r}");
        assert!(s.set_breakpoints(&["nonsense".into()]).is_err());
    }

    #[test]
    fn state_has_lines_and_the_frontier() {
        let mut s = session();
        s.run(500);
        let st = s.state();
        assert!(st.contains("\"file\":\"main.s\",\"line\":4"), "{st}");
        assert!(st.ends_with(",\"frontier\":500}"), "{st}");
    }

    #[test]
    fn memory_spaces() {
        let s = session();
        assert_eq!(s.memory(0x8001_0000, 4, "cpu"), vec![0x01, 0x00, 0x08, 0x3C]);
        assert_eq!(s.memory(0xA001_0000, 4, "cpu"), vec![0x01, 0x00, 0x08, 0x3C], "KSEG1 is the same RAM");
        assert_eq!(s.memory(0, 8, "vram").len(), 8);
        assert_eq!(s.memory(0x1F00_0000, 2, "cpu"), vec![0, 0], "nothing to show there");
    }

    #[test]
    fn events_by_lane_and_too_wide_ranges() {
        let mut s = session();
        s.t.every = 1000; // a search that finds nothing looks 50 intervals ahead: keep it short
        s.run(2000);
        let e = s.events(1000, 1100, &["WB".into(), "stall".into()], 100);
        assert!(e.contains("\"lane\":\"WB\""), "{e}");
        assert!(!e.contains("\"lane\":\"IF\""));
        assert!(e.ends_with("\"too_wide\":false}"));
        let wide = s.events(0, EVENTS_MAX + 5, &["WB".into()], 100);
        assert!(wide.contains("\"too_wide\":true"));
        assert_eq!(s.find("instr", "ADDIU", 0, true).map(|c| c > 0), Some(true), "case-insensitive");
        assert_eq!(s.find("instr", "no such text", 0, true), None);
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p necro-vm session`
Expected: compile errors.

- [ ] **Step 3: Implement `session.rs`** (above the tests)

```rust
//! A debugging session on a PlayStation program, as the playground's debugger uses it through
//! WASM (crates/necro-wasm/src/debugger.rs). It owns the timeline and the program's line table,
//! and answers in JSON.

use super::breakpoint::Breakpoint;
use super::bus::physical;
use super::{Bios, Psx};
use crate::json::{arr, obj, str};
use crate::{merge, Lane, Stop, Timeline};
use std::collections::HashMap;

/// The widest range `events` replays; wider views get nothing until zoomed in.
pub const EVENTS_MAX: u64 = 4_000_000;
/// The most points `events` returns.
const POINTS_MAX: usize = 5000;

/// One line of the assembler's listing.
pub struct Line {
    pub file: String,
    pub line: u32,
    pub address: u32,
    pub length: u32,
}

pub struct Session {
    pub t: Timeline<Psx>,
    /// Physical address of each word of code or data -> (file, line).
    lines: HashMap<u32, (String, u32)>,
}

impl Session {
    pub fn new(exe: &[u8], bios: Option<Bios>, listing: &[Line]) -> Result<Session, String> {
        let psx = Psx::new(exe, bios)?;
        let mut lines = HashMap::new();
        for l in listing.iter().filter(|l| l.length > 0) {
            for k in (0..l.length).step_by(4) {
                lines.entry(physical(l.address.wrapping_add(k))).or_insert_with(|| (l.file.clone(), l.line));
            }
        }
        Ok(Session { t: Timeline::new(psx), lines })
    }

    pub fn line_of(&self, pc: u32) -> Option<(String, u32)> {
        self.lines.get(&physical(pc)).cloned()
    }

    pub fn run(&mut self, max: u64) -> String {
        let stop = match self.t.run(max) {
            None => "null".to_string(),
            Some(Stop::Breakpoint(w)) => obj(&[("kind", str("breakpoint")), ("text", str(&w))]),
            Some(Stop::Error(w)) => obj(&[("kind", str("error")), ("text", str(&w))]),
        };
        obj(&[("cycle", self.t.cycle().to_string()), ("stop", stop)])
    }

    /// Forwards (stopping at a breakpoint) or backwards by `n` cycles.
    pub fn step_cycle(&mut self, n: i64) -> u64 {
        if n >= 0 {
            self.t.run(n as u64);
        } else {
            self.t.seek(self.t.cycle().saturating_sub(n.unsigned_abs()));
        }
        self.t.cycle()
    }

    pub fn step_instr(&mut self, n: i64) -> u64 {
        for _ in 0..n.unsigned_abs() {
            if n > 0 {
                self.t.step_instr();
            } else {
                self.t.step_back_instr();
            }
        }
        self.t.cycle()
    }

    pub fn seek(&mut self, cycle: u64) {
        self.t.seek(cycle);
    }

    /// Replaces the breakpoints (see Breakpoint::parse for the forms).
    pub fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.t.m.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }

    pub fn state(&self) -> String {
        let s = self.t.m.state_json(&|pc| self.line_of(pc));
        format!("{},\"frontier\":{}}}", &s[..s.len() - 1], self.t.frontier())
    }

    /// Bytes without side effects: "cpu" is the CPU's address space (RAM and its mirrors, the
    /// scratchpad, the BIOS ROM; anything else reads 0), "vram" and "spu" are offsets into VRAM
    /// and sound RAM.
    pub fn memory(&self, addr: u32, len: u32, space: &str) -> Vec<u8> {
        let p = &self.t.m;
        (0..len)
            .map(|k| {
                let a = addr.wrapping_add(k);
                match space {
                    "vram" => p.sys.gpu.vram.bytes().get(a as usize).copied().unwrap_or(0),
                    "spu" => p.sys.spu.ram.bytes().get(a as usize).copied().unwrap_or(0),
                    _ => match physical(a) {
                        ph @ 0..=0x7F_FFFF => p.sys.ram.read8((ph & 0x1F_FFFF) as usize),
                        ph @ 0x1F80_0000..=0x1F80_03FF => p.cpu.scratch.read8((ph & 0x3FF) as usize),
                        ph @ 0x1FC0_0000..=0x1FC7_FFFF => p.sys.bios.get((ph & 0x7_FFFF) as usize).copied().unwrap_or(0),
                        _ => 0,
                    },
                }
            })
            .collect()
    }

    /// The runs (merged to `width` pixels) and points of `lanes` in cycles `from..to`, up to
    /// the furthest cycle reached.
    pub fn events(&mut self, from: u64, to: u64, lanes: &[String], width: u32) -> String {
        let empty = |wide: bool| obj(&[("runs", "[]".into()), ("points", "[]".into()), ("too_wide", wide.to_string())]);
        if to.saturating_sub(from) > EVENTS_MAX {
            return empty(true);
        }
        let to = to.min(self.t.frontier().max(self.t.cycle()));
        if to <= from {
            return empty(false);
        }
        let want: Vec<Lane> = lanes.iter().filter_map(|l| Lane::parse(l)).collect();
        let trace = self.t.events(from, to);
        let runs: Vec<_> = trace.runs.iter().filter(|r| want.contains(&r.lane)).cloned().collect();
        let runs = arr(merge(&runs, from, to - 1, width).iter().map(|r| {
            obj(&[
                ("lane", str(&r.lane.name())),
                ("from", r.from.to_string()),
                ("to", r.to.to_string()),
                ("kind", str(r.kind)),
                ("text", str(&r.text)),
            ])
        }));
        let points = arr(trace.points.iter().filter(|p| want.contains(&p.lane)).take(POINTS_MAX).map(|p| {
            obj(&[("lane", str(&p.lane.name())), ("cycle", p.cycle.to_string()), ("kind", str(p.kind)), ("text", str(&p.text))])
        }));
        obj(&[("runs", runs), ("points", points), ("too_wide", "false".into())])
    }

    /// The cycle just after the next (or previous) event of `kind` (any if empty) whose text
    /// contains `query` (any case).
    pub fn find(&mut self, kind: &str, query: &str, from: u64, forward: bool) -> Option<u64> {
        let q = query.to_lowercase();
        self.t.find(from, forward, &|k, text| (kind.is_empty() || k == kind) && (q.is_empty() || text.to_lowercase().contains(&q)))
    }
}
```

- [ ] **Step 4: Run the Rust tests**

Run: `cargo test -p necro-vm session`
Expected: 5 passed.

- [ ] **Step 5: Implement the WASM class**

`crates/necro-wasm/src/debugger.rs`:

```rust
//! The debugger behind the playground's Debug button (web/debugger.js): a session on a
//! PlayStation program, cycle by cycle, with snapshots for going back. Cycles are numbers;
//! state, run results and events are JSON text (JSON.parse them). See necro_vm::psx::session.
//!
//! ```js
//! const r = assemble(source, "psx", {});
//! const d = Debugger.load("psx", r.bytes, r.listing, {});   // or { bios: { rom, symbols } }
//! d.set_breakpoints(["unmapped", "pc:80010010"]);
//! JSON.parse(d.run(1_000_000));   // { cycle, stop: null | { kind, text } }
//! d.step_instr(-1);               // one instruction back
//! JSON.parse(d.state());          // registers, the 5 stages, bus, timers, DMA...
//! ```

use js_sys::{Array, Reflect, Uint8Array};
use necro_vm::psx::session::{Line, Session};
use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::Bios;
use necro_vm::Lane;
use wasm_bindgen::prelude::*;

fn get(o: &JsValue, key: &str) -> JsValue {
    Reflect::get(o, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

#[wasm_bindgen]
pub struct Debugger {
    s: Session,
}

#[wasm_bindgen]
impl Debugger {
    /// A session on `exe` (a PS-X EXE). `listing` is assemble()'s, for source lines.
    /// `options.bios`, `{ rom: Uint8Array, symbols: string }`, boots OpenBIOS first.
    pub fn load(target: &str, exe: &[u8], listing: JsValue, options: JsValue) -> Result<Debugger, JsValue> {
        if target != "psx" {
            return Err(JsValue::from_str(&format!("the debugger only knows the PlayStation (psx) so far, not '{target}'")));
        }
        let lines: Vec<Line> = if Array::is_array(&listing) {
            Array::from(&listing)
                .iter()
                .filter_map(|e| {
                    Some(Line {
                        file: get(&e, "file").as_string()?,
                        line: get(&e, "line").as_f64()? as u32,
                        address: get(&e, "address").as_f64()? as u32,
                        length: get(&e, "length").as_f64()? as u32,
                    })
                })
                .collect()
        } else {
            vec![]
        };
        let b = if options.is_object() { get(&options, "bios") } else { JsValue::UNDEFINED };
        let bios = b.is_object().then(|| Bios {
            rom: Uint8Array::new(&get(&b, "rom")).to_vec(),
            symbols: Symbols::parse(&get(&b, "symbols").as_string().unwrap_or_default()),
        });
        Session::new(exe, bios, &lines).map(|s| Debugger { s }).map_err(|e| JsValue::from_str(&e))
    }

    /// The timeline's lane names, in display order.
    pub fn lanes() -> Vec<String> {
        Lane::all().iter().map(|l| l.name()).collect()
    }

    /// Runs up to `max_cycles`; JSON `{ cycle, stop }`.
    pub fn run(&mut self, max_cycles: f64) -> String {
        self.s.run(max_cycles as u64)
    }

    /// Steps `n` cycles, backwards when negative; the new cycle.
    pub fn step_cycle(&mut self, n: i32) -> f64 {
        self.s.step_cycle(n as i64) as f64
    }

    /// Steps `n` instructions (to where each one finishes), backwards when negative.
    pub fn step_instr(&mut self, n: i32) -> f64 {
        self.s.step_instr(n as i64) as f64
    }

    pub fn seek(&mut self, cycle: f64) {
        self.s.seek(cycle as u64)
    }

    /// `["unmapped", "pc:80010010", "write:801F0000-801F0003", "irq:0", "dma:2", "gp0:28", ...]`
    pub fn set_breakpoints(&mut self, list: Vec<String>) -> Result<(), JsValue> {
        self.s.set_breakpoints(&list).map_err(|e| JsValue::from_str(&e))
    }

    pub fn state(&self) -> String {
        self.s.state()
    }

    /// `len` bytes at `addr`; `space` is "cpu" (the default), "vram" or "spu".
    pub fn memory(&self, addr: u32, len: u32, space: Option<String>) -> Vec<u8> {
        self.s.memory(addr, len, space.as_deref().unwrap_or("cpu"))
    }

    /// JSON `{ runs: [{lane, from, to, kind, text}], points: [{lane, cycle, kind, text}], too_wide }`.
    pub fn events(&mut self, from: f64, to: f64, lanes: Vec<String>, width: u32) -> String {
        self.s.events(from as u64, to as u64, &lanes, width)
    }

    /// The cycle just after the next (or previous) matching event, or undefined.
    pub fn find(&mut self, kind: &str, query: &str, from: f64, forward: bool) -> Option<f64> {
        self.s.find(kind, query, from as u64, forward).map(|c| c as f64)
    }

    pub fn cycle(&self) -> f64 {
        self.s.t.cycle() as f64
    }

    pub fn frontier(&self) -> f64 {
        self.s.t.frontier() as f64
    }
}
```

- [ ] **Step 6: Write the JS test**

`tools/web/tests/debugger.test.mjs`:

```js
// The WASM Debugger on a real example: run to a breakpoint, step back, read state and events.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { necro, check, test, assert, assertEqual } from "../harness.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");

function session() {
  const r = check("psx", readFileSync(join(root, "examples/psx/interrupts.s"), "utf8"));
  return { r, d: necro.Debugger.load("psx", r.bytes, r.listing, {}) };
}

test("debugger: runs to a breakpoint on the interrupt handler", () => {
  const { r, d } = session();
  d.set_breakpoints(["unmapped", "pc:" + hex8(r.symbols.handler)]);
  const res = JSON.parse(d.run(3_000_000));
  assertEqual(res.stop?.kind, "breakpoint", "stop");
  const s = JSON.parse(d.state());
  assertEqual(s.stages[4].pc, hex8(r.symbols.handler), "WB");
  assertEqual(s.stages[4].file, "main.s", "file");
  assert(s.stages[4].line > 0, "a source line");
  assertEqual(s.frontier, d.cycle(), "frontier");
  d.free();
});

test("debugger: steps back and forth by instruction and by cycle", () => {
  const { d } = session();
  d.run(100_000);
  const here = JSON.parse(d.state());
  const back = d.step_instr(-1);
  assert(back < 100_000, "went back");
  const fwd = d.step_instr(1);
  assertEqual(fwd >= back, true, "forward again");
  d.seek(100_000);
  assertEqual(JSON.parse(d.state()).regs, here.regs, "the same registers after coming back");
  assertEqual(d.step_cycle(-7), 99_993, "a cycle step");
  d.free();
});

test("debugger: events, search and memory", () => {
  const { r, d } = session();
  d.run(700_000); // past the first vblank
  const ev = JSON.parse(d.events(1_000, 1_400, ["IF", "WB", "stall", "bus"], 200));
  assert(ev.runs.some((x) => x.lane === "WB"), "WB runs");
  assertEqual(ev.too_wide, false, "too_wide");
  const c = d.find("irq", "vblank", 0, true);
  assert(c > 0 && c <= 700_000, `vblank found at ${c}`);
  const code = d.memory(0x80010000, 4, "cpu");
  assertEqual(Array.from(code), Array.from(r.bytes.subarray(0x800, 0x804)), "RAM holds the code");
  assert(necro.Debugger.lanes().includes("DMA2"), "lanes");
  d.free();
});

test("debugger: only the PlayStation, and bad breakpoints are refused", () => {
  let err = null;
  try { necro.Debugger.load("nes", new Uint8Array(16), [], {}); } catch (e) { err = String(e); }
  assert(err && err.includes("psx"), err);
  const { d } = session();
  err = null;
  try { d.set_breakpoints(["bogus"]); } catch (e) { err = String(e); }
  assert(err && err.includes("bogus"), err);
  d.free();
});
```

- The handler symbol is `handler` in `examples/psx/interrupts.s`.
- IRQ points read "IRQ 0 (vblank) raised" if `irq::NAMES[0]` is "vblank". Use whatever Task 5's `NAMES` says.
- The EXE's code starts after its 2048-byte header, hence `subarray(0x800, …)`.

- [ ] **Step 7: Build and run the JS tests**

```bash
sh tools/build-web.sh
node tools/web/run_tests.mjs debugger
```

Expected: 4 PASS. (On Windows, run `build-web.sh` from Git Bash. It needs `wasm-bindgen-cli`
0.2.127, as the README says.) Then run the whole JS suite, `node tools/web/run_tests.mjs`, to check
nothing else changed.

- [ ] **Step 8: Commit**

```bash
git add crates/necro-vm crates/necro-wasm tools/web/tests/debugger.test.mjs
git commit -m "Give the playground a WASM Debugger: run, step both ways, breakpoints, state, memory, events and search"
```

### Task 22: the debugger view

**Files:**
- Create: `web/debugger.js`
- Modify: `web/index.html` (styles, the Debug button, the panels, the wiring), `tools/web/tests/debugger.test.mjs` (helper tests)

**Interfaces:**
- Consumes: the WASM `Debugger` (Task 21), `web/bios/*` (Task 18).
- Produces:
  - `openDebugger({ Debugger, $, exe, listing }) -> Promise<{ close }>` and `closeDebugger()`
  - helpers, also tested under node: `lineAddresses(listing, file)`, `zoom(view, at, factor, max)`, `dumpLines(base, bytes)`, `colourOf(kind)`, `hex8(v)`

- [ ] **Step 1: Write the failing helper tests** (append to `tools/web/tests/debugger.test.mjs`)

```js
import { lineAddresses, zoom, dumpLines, colourOf } from "../../../web/debugger.js";

test("debugger view: helpers", () => {
  const m = lineAddresses([
    { file: "main.s", line: 3, address: 0x80010000, length: 0 },
    { file: "main.s", line: 3, address: 0x80010000, length: 8 },
    { file: "main.s", line: 4, address: 0x80010008, length: 4 },
    { file: "lib.s", line: 1, address: 0x8001000c, length: 4 },
  ]);
  assertEqual([...m], [[3, 0x80010000], [4, 0x80010008]], "main.s lines with code");
  assertEqual(zoom([0, 1000], 500, 0.5, 10_000), [250, 750], "zoom in around the mouse");
  assertEqual(zoom([0, 1000], 0, 2, 1500), [0, 2000], "zoom out, clamped at 0");
  assertEqual(dumpLines(0x80010000, new Uint8Array([0x41, 0x42, 0, 0xff])), ["80010000  41 42 00 ff  AB.."], "dump");
  assertEqual(colourOf("stall"), "#ff6b5b", "stalls are red");
  assertEqual(colourOf("gp0"), colourOf("gp0"), "stable colours");
});
```

Run: `node tools/web/run_tests.mjs debugger`
Expected: the new test fails, because `web/debugger.js` doesn't exist yet.

- [ ] **Step 2: Write `web/debugger.js`**

```js
// The PlayStation debugger in the playground (layout B): the source on the left with the line
// of each pipeline stage tinted (WB the strongest), the machine's state on the right, and a
// timeline of every lane at the bottom. It asks the WASM Debugger (crates/necro-wasm/src/
// debugger.rs) for everything it shows and keeps no copy of the machine.
//
// Keys while it is open: ←/→ step by instruction, Shift+←/→ by cycle, F5 runs or stops, F9
// sets or clears a breakpoint on the caret's line.

export const STAGES = ["IF", "RD", "ALU", "MEM", "WB"];
/** Cycles per animation frame while running (about 15 ms of PlayStation time). */
export const RUN_CHUNK = 500_000;
const LANE_H = 16, LABEL_W = 64, RULER_H = 18;
const PALETTE = ["#6fc3ff", "#f2c14e", "#b9a3ff", "#ffb86c", "#c3e88d", "#ff9fd8"];

export const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");
const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

/** line -> first address of code on it, for one source file of assemble()'s listing. */
export function lineAddresses(listing, file = "main.s") {
  const m = new Map();
  for (const e of listing || []) if (e.file === file && e.length > 0 && !m.has(e.line)) m.set(e.line, e.address >>> 0);
  return m;
}

/** The cycle range [a, b] zoomed by `factor` around cycle `at`, within [0, max]. */
export function zoom([a, b], at, factor, max) {
  const w = Math.max(16, Math.round((b - a) * factor));
  let na = Math.round(at - (at - a) * (w / (b - a)));
  na = Math.max(0, Math.min(na, Math.max(0, max - w)));
  return [na, na + w];
}

/** Hex dump lines: address, bytes, ASCII. */
export function dumpLines(base, bytes) {
  const out = [];
  for (let i = 0; i < bytes.length; i += 16) {
    const row = Array.from(bytes.subarray(i, i + 16));
    const hex = row.map((b) => b.toString(16).padStart(2, "0")).join(" ");
    const text = row.map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : ".")).join("");
    out.push(`${hex8(base + i)}  ${hex}  ${text}`);
  }
  return out;
}

/** A run's colour on the timeline, by its kind. */
export function colourOf(kind) {
  if (kind === "stall") return "#ff6b5b";
  if (kind === "many") return "#8a8f86";
  if (kind === "instr") return "#7dff4f";
  let h = 0;
  for (const ch of kind) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return PALETTE[h % PALETTE.length];
}

/** OpenBIOS from web/bios (tools/build-web.sh copies it there), or null. */
async function loadBios() {
  try {
    const [rom, sym] = await Promise.all([fetch("bios/openbios.bin"), fetch("bios/openbios.sym")]);
    if (!rom.ok) return null;
    return { rom: new Uint8Array(await rom.arrayBuffer()), symbols: sym.ok ? await sym.text() : "" };
  } catch {
    return null;
  }
}

let current = null;

export function closeDebugger() {
  current?.close();
}

export async function openDebugger({ Debugger, $, exe, listing }) {
  closeDebugger();
  const ta = $("src"), canvas = $("dbgcanvas");
  const ac = new AbortController();
  const on = (el, ev, fn, opts = {}) => el.addEventListener(ev, fn, { ...opts, signal: ac.signal });
  const lineAddr = lineAddresses(listing);
  const breakpoints = new Map(); // line -> address
  const lanes = Debugger.lanes();
  let dbg = null, running = false, prev = null, tempLine = null, hits = [], drag = null;
  let view = [0, 20_000];

  const bios = await loadBios();
  const biosBox = $("dbgbios");
  biosBox.disabled = !bios;
  $("dbgbioslabel").title = bios
    ? "Restart through OpenBIOS: the kernel boots, then the program is side-loaded at its shell"
    : "web/bios/openbios.bin is missing: build it with tools/bios/build-openbios.sh, then run tools/build-web.sh";
  biosBox.checked = !!bios && localStorage.getItem("necro.openbios") === "1";

  function message(text, cls = "") {
    $("dbgstop").textContent = text;
    $("dbgstop").className = cls;
  }
  function showStop(stop) {
    if (!stop) return message("");
    message((stop.kind === "error" ? "Stopped: " : "Breakpoint: ") + stop.text, stop.kind === "error" ? "error" : "");
  }

  function start() {
    running = false;
    dbg?.free();
    dbg = null;
    dbg = Debugger.load("psx", exe, listing, biosBox.checked ? { bios } : {});
    prev = null;
    view = [0, 20_000];
    applyBreakpoints();
    message(biosBox.checked ? "Booting OpenBIOS: run (F5) to reach the program" : "");
    refresh();
  }

  function applyBreakpoints() {
    const list = ["unmapped", ...[...breakpoints.values()].map((a) => "pc:" + hex8(a))];
    if (tempLine !== null && lineAddr.has(tempLine)) list.push("pc:" + hex8(lineAddr.get(tempLine)));
    dbg.set_breakpoints(list);
  }

  function refresh({ light = false } = {}) {
    const s = JSON.parse(dbg.state());
    $("dbgpos").textContent = `cycle ${s.cycle.toLocaleString()} · frame ${s.frame} · line ${s.scanline}`;
    drawPipeline(s);
    drawRegs(s);
    drawSystem(s);
    drawMemory();
    drawLines(s, !running);
    if (!light) {
      drawHere(s);
      if (s.cycle < view[0] || s.cycle > view[1]) {
        const w = view[1] - view[0];
        const a = Math.max(0, s.cycle - Math.round(w * 0.8));
        view = [a, a + w];
      }
      drawTimeline(s);
    }
    prev = s;
  }

  function drawPipeline(s) {
    const rows = s.stages.map((st) => {
      const where = st.file ? `${st.file}:${st.line}` : st.label || "";
      const delay = st.delay ? ` <span class="t-dim">(delay slot)</span>` : "";
      return `<tr><td class="stage">${st.stage}</td><td>${st.pc ?? ""}</td><td>${esc(st.text ?? "—")}${delay}</td><td class="t-dim">${esc(where)}</td></tr>`;
    });
    rows.push(`<tr><td class="stage">stall</td><td colspan="3">${esc(s.stall ?? "none")}</td></tr>`);
    const wb = s.wbuf.length ? ` · write buffer: ${s.wbuf.map((w) => `${w.addr}=${w.value}`).join(", ")}` : "";
    rows.push(`<tr><td class="stage">bus</td><td colspan="3">${esc(s.bus + wb)}</td></tr>`);
    $("dbgpipe").innerHTML = rows.join("");
  }

  function drawRegs(s) {
    const p = prev;
    const cell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(5)}${v}</span>`;
    const items = Object.entries(s.named).map(([n, v]) => cell(n, v, p?.named[n]));
    items.push(cell("hi", s.hi, p?.hi), cell("lo", s.lo, p?.lo), cell("pc", s.pc, p?.pc));
    items.push(cell("sr", s.cop0.sr, p?.cop0.sr), cell("cause", s.cop0.cause, p?.cop0.cause), cell("epc", s.cop0.epc, p?.cop0.epc));
    $("dbgregs").innerHTML = items.join("");
  }

  function drawSystem(s) {
    const busy = s.dma.ch.map((c, n) => (parseInt(c.chcr, 16) & 0x01000000 ? `DMA${n} busy at ${c.madr}` : null)).filter(Boolean);
    $("dbgsys").textContent = [
      `I_STAT ${s.irq.stat}  I_MASK ${s.irq.mask}  GPUSTAT ${s.gpustat}`,
      s.timers.map((t, n) => `T${n} ${t.value.slice(4)}/${t.target.slice(4)} mode ${t.mode.slice(4)}`).join("  "),
      `DPCR ${s.dma.dpcr}  DICR ${s.dma.dicr}` + (busy.length ? "  " + busy.join(", ") : ""),
      s.bios ? (s.sideloaded ? "OpenBIOS: program side-loaded" : "OpenBIOS: booting") : "no BIOS",
    ].join("\n");
  }

  function drawMemory() {
    const addr = (parseInt($("dbgaddr").value, 16) || 0) >>> 0;
    $("dbgmem").textContent = dumpLines(addr, dbg.memory(addr, 256, $("dbgspace").value)).join("\n");
  }

  function drawHere(s) {
    const items = [];
    if (s.cycle > 0) {
      const ev = JSON.parse(dbg.events(s.cycle - 1, s.cycle, lanes, 1));
      for (const p of ev.points) items.push(`<li><span class="t-dim">${p.lane}</span> ${esc(p.text)}</li>`);
      for (const r of ev.runs) if (!STAGES.includes(r.lane)) items.push(`<li><span class="t-dim">${r.lane}</span> ${esc(r.text)}</li>`);
    }
    $("dbgevents").innerHTML = items.join("") || `<li class="t-dim">nothing else this cycle</li>`;
  }

  // the tint behind each stage's line, and the breakpoints'
  function drawLines(s, reveal) {
    const cs = getComputedStyle(ta);
    const lh = parseFloat(cs.lineHeight) || 20, top = parseFloat(cs.paddingTop) || 0;
    const bars = [...breakpoints.keys()].map((line) => [line, "dbg-bp"]);
    s.stages.forEach((st, k) => { if (st.file === "main.s") bars.push([st.line, "dbg-s" + k]); });
    $("dbglines").innerHTML = bars
      .map(([line, cls]) => `<div class="${cls}" style="top:${top + (line - 1) * lh - ta.scrollTop}px;height:${lh}px"></div>`)
      .join("");
    const focus = (s.stages[4]?.file === "main.s" ? s.stages[4] : s.stages.find((st) => st.file === "main.s"))?.line;
    if (reveal && focus) {
      const y = top + (focus - 1) * lh;
      if (y < ta.scrollTop || y + lh > ta.scrollTop + ta.clientHeight) {
        ta.scrollTop = Math.max(0, y - ta.clientHeight / 3);
        $("srchl").scrollTop = ta.scrollTop;
        drawLines(s, false);
      }
    }
  }

  function drawTimeline(s) {
    const dpr = window.devicePixelRatio || 1;
    const W = canvas.clientWidth, H = canvas.clientHeight;
    canvas.width = W * dpr;
    canvas.height = H * dpr;
    const g = canvas.getContext("2d");
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.fillStyle = "#10140f";
    g.fillRect(0, 0, W, H);
    g.font = "11px ui-monospace, Consolas, monospace";
    g.textBaseline = "middle";
    const [a, b] = view;
    const x = (c) => LABEL_W + ((c - a) / (b - a)) * (W - LABEL_W);
    g.fillStyle = "#8a8f86";
    for (let k = 0; k <= 4; k++) {
      const c = Math.round(a + ((b - a) * k) / 4);
      g.fillText(c.toLocaleString(), Math.min(x(c), W - 80), RULER_H / 2);
    }
    const row = new Map();
    lanes.forEach((l, i) => {
      const y = RULER_H + i * LANE_H;
      row.set(l, y);
      g.fillStyle = i % 2 ? "#181d16" : "#141913";
      g.fillRect(0, y, W, LANE_H);
      g.fillStyle = "#8a8f86";
      g.fillText(l, 4, y + LANE_H / 2);
    });
    hits = [];
    const ev = JSON.parse(dbg.events(a, Math.min(b, s.frontier), lanes, Math.max(1, Math.round(W - LABEL_W))));
    if (ev.too_wide) {
      g.fillStyle = "#f2c14e";
      g.fillText("zoom in to see events (4,000,000 cycles at most)", LABEL_W + 8, RULER_H + LANE_H / 2);
    }
    for (const r of ev.runs) {
      const y = row.get(r.lane);
      if (y === undefined) continue;
      const x0 = Math.max(LABEL_W, x(r.from)), x1 = Math.min(W, x(r.to + 1));
      g.fillStyle = colourOf(r.kind);
      g.fillRect(x0, y + 2, Math.max(1, x1 - x0 - 1), LANE_H - 4);
      if (x1 - x0 > 30) {
        g.save();
        g.beginPath();
        g.rect(x0, y, x1 - x0 - 2, LANE_H);
        g.clip();
        g.fillStyle = "#10140f";
        g.fillText(r.text, x0 + 3, y + LANE_H / 2);
        g.restore();
      }
      hits.push({ x0, x1, y, text: `${r.lane} ${r.from === r.to ? r.from : `${r.from}–${r.to}`}: ${r.text}` });
    }
    for (const p of ev.points) {
      const y = row.get(p.lane);
      if (y === undefined) continue;
      const px = x(p.cycle);
      g.fillStyle = "#ff9fd8";
      g.fillRect(px, y + 1, 2, LANE_H - 2);
      hits.push({ x0: px - 2, x1: px + 4, y, text: `${p.lane} ${p.cycle}: ${p.text}` });
    }
    if (s.frontier < b) {
      g.fillStyle = "#00000099";
      g.fillRect(x(s.frontier), RULER_H, W - x(s.frontier), H);
    }
    g.fillStyle = "#7dff4f";
    g.fillRect(x(s.cycle) - 1, RULER_H, 2, H);
  }
  const redrawTimeline = () => prev && drawTimeline(prev);
  const cycleAt = (px) => view[0] + ((px - LABEL_W) / (canvas.clientWidth - LABEL_W)) * (view[1] - view[0]);

  function step(f) {
    if (running) return;
    f();
    refresh();
  }

  function runLoop() {
    running = true;
    $("dbgrun").textContent = "Stop";
    message("");
    const tick = () => {
      if (!running) return;
      const r = JSON.parse(dbg.run(RUN_CHUNK));
      if (r.stop) {
        stop();
        showStop(r.stop);
        refresh();
        return;
      }
      refresh({ light: true });
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }

  function stop() {
    running = false;
    $("dbgrun").textContent = "Run";
    if (tempLine !== null) {
      tempLine = null;
      applyBreakpoints();
    }
  }

  const caretLine = () => ta.value.slice(0, ta.selectionStart).split("\n").length;

  function toggleBreakpoint(line) {
    let l = line;
    while (!lineAddr.has(l) && l < line + 20) l++; // the next line with code
    if (!lineAddr.has(l)) return;
    if (breakpoints.has(l)) breakpoints.delete(l);
    else breakpoints.set(l, lineAddr.get(l));
    applyBreakpoints();
    drawBreakpoints();
    if (prev) drawLines(prev, false);
  }

  function drawBreakpoints() {
    const ul = $("dbgbps");
    ul.innerHTML = "";
    if (!breakpoints.size) {
      ul.innerHTML = `<li class="t-dim">F9 on a line sets one</li>`;
      return;
    }
    for (const [l, a] of [...breakpoints].sort((p, q) => p[0] - q[0])) {
      const li = document.createElement("li");
      li.textContent = `line ${l} (${hex8(a)}) `;
      const rm = document.createElement("button");
      rm.textContent = "×";
      rm.title = "Remove";
      rm.onclick = () => toggleBreakpoint(l);
      li.append(rm);
      ul.append(li);
    }
  }

  function find(forward) {
    if (running) return;
    const c = dbg.find($("dbgkind").value, $("dbgquery").value, dbg.cycle(), forward);
    if (c === undefined || c === null) return message("no match", "");
    dbg.seek(c);
    message("");
    refresh();
  }

  function close() {
    running = false;
    ac.abort();
    dbg?.free();
    dbg = null;
    document.body.classList.remove("debugging");
    $("dbg").hidden = true;
    $("dbgtl").hidden = true;
    $("dbglines").innerHTML = "";
    ta.readOnly = false;
    current = null;
  }

  function safeStart() {
    try {
      start();
    } catch (e) {
      message(String(e), "error");
    }
  }

  document.body.classList.add("debugging");
  $("dbg").hidden = false;
  $("dbgtl").hidden = false;
  ta.readOnly = true;

  $("dbgbacki").onclick = () => step(() => dbg.step_instr(-1));
  $("dbgbackc").onclick = () => step(() => dbg.step_cycle(-1));
  $("dbgfwdc").onclick = () => step(() => dbg.step_cycle(1));
  $("dbgfwdi").onclick = () => step(() => dbg.step_instr(1));
  $("dbgrun").onclick = () => (running ? (stop(), refresh()) : runLoop());
  $("dbgcursor").onclick = () => {
    if (running) return;
    tempLine = caretLine();
    applyBreakpoints();
    runLoop();
  };
  $("dbgprev").onclick = () => find(false);
  $("dbgnext").onclick = () => find(true);
  $("dbgclose").onclick = close;
  on($("dbgquery"), "keydown", (e) => { if (e.key === "Enter") find(!e.shiftKey); });
  on(biosBox, "change", () => {
    localStorage.setItem("necro.openbios", biosBox.checked ? "1" : "0");
    safeStart();
  });
  on($("dbgaddr"), "change", drawMemory);
  on($("dbgspace"), "change", () => {
    $("dbgaddr").value = $("dbgspace").value === "cpu" ? "80010000" : "00000000";
    drawMemory();
  });
  on(ta, "scroll", () => prev && drawLines(prev, false));
  on(window, "resize", redrawTimeline);
  on(document, "keydown", (e) => {
    if (e.target.matches?.("input, select")) return;
    if (e.key === "F5") {
      e.preventDefault();
      running ? (stop(), refresh()) : runLoop();
    } else if (e.key === "F9") {
      e.preventDefault();
      toggleBreakpoint(caretLine());
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const n = e.key === "ArrowLeft" ? -1 : 1;
      step(() => (e.shiftKey ? dbg.step_cycle(n) : dbg.step_instr(n)));
    }
  });
  on(canvas, "wheel", (e) => {
    e.preventDefault();
    const r = canvas.getBoundingClientRect();
    view = zoom(view, cycleAt(e.clientX - r.left), e.deltaY > 0 ? 1.25 : 0.8, Math.max(dbg.frontier(), view[1]));
    redrawTimeline();
  }, { passive: false });
  on(canvas, "mousedown", (e) => { drag = { x: e.clientX, view: [...view], moved: false }; });
  on(window, "mousemove", (e) => {
    if (drag) {
      const dx = e.clientX - drag.x;
      if (Math.abs(dx) > 3) drag.moved = true;
      if (!drag.moved) return;
      const per = (drag.view[1] - drag.view[0]) / (canvas.clientWidth - LABEL_W);
      const a = Math.max(0, Math.round(drag.view[0] - dx * per));
      view = [a, a + drag.view[1] - drag.view[0]];
      redrawTimeline();
    } else if (e.target === canvas) {
      const r = canvas.getBoundingClientRect();
      const px = e.clientX - r.left, py = e.clientY - r.top;
      const h = hits.find((t) => px >= t.x0 && px <= t.x1 && py >= t.y && py < t.y + LANE_H);
      canvas.title = h ? h.text : "";
    }
  });
  on(window, "mouseup", (e) => {
    if (drag && !drag.moved && e.target === canvas && !running) {
      const r = canvas.getBoundingClientRect();
      const c = Math.round(cycleAt(e.clientX - r.left));
      if (c >= 0 && c <= dbg.frontier()) {
        dbg.seek(c);
        refresh();
      }
    }
    drag = null;
  });
  on($("dbgresize"), "mousedown", (e) => {
    e.preventDefault();
    const y0 = e.clientY, h0 = $("dbgtl").offsetHeight;
    const move = (ev) => { $("dbgtl").style.height = Math.max(80, h0 - (ev.clientY - y0)) + "px"; };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      redrawTimeline();
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  });

  drawBreakpoints();
  safeStart();
  current = { close };
  return current;
}
```

- [ ] **Step 3: Run the helper tests**

Run: `node tools/web/run_tests.mjs debugger`
Expected: 5 PASS.

- [ ] **Step 4: Add the view to `web/index.html`**

1. Styles: put these before the `@media (max-width: 800px)` line:

```css
  /* the debugger (web/debugger.js): layout B */
  body.debugging #right { display:none; }
  #dbg { border-left:1px solid var(--line); display:flex; flex-direction:column; min-height:0; min-width:0; }
  #dbg[hidden], #dbgtl[hidden] { display:none; }
  #dbgbar, #dbgfind { display:flex; flex-wrap:wrap; gap:6px; align-items:center; padding:6px 12px; border-bottom:1px solid var(--line); }
  #dbgbar button, #dbgfind button { padding:2px 8px; }
  #dbgpos { color:var(--dim); font-size:12px; margin-left:auto; }
  #dbgstop { padding:4px 12px; color:var(--warn); white-space:pre-wrap; border-bottom:1px solid var(--line); }
  #dbgstop:empty { display:none; } #dbgstop.error { color:var(--err); }
  #dbgpanels { flex:1; overflow:auto; padding:0 12px 12px; font-size:12px; }
  #dbgpanels h3 { font-size:12px; color:var(--glow); margin:10px 0 4px; font-weight:600; }
  #dbgpipe { border-collapse:collapse; } #dbgpipe td { padding:0 10px 0 0; white-space:pre; } #dbgpipe .stage { color:var(--dim); }
  #dbgregs { display:grid; grid-template-columns:repeat(4, max-content); gap:0 16px; white-space:pre; }
  #dbgregs .chg { color:var(--glow); }
  #dbgsys, #dbgmem { margin:0; white-space:pre; }
  #dbgevents, #dbgbps { margin:0; padding:0; list-style:none; }
  #dbgbps button { padding:0 6px; margin-left:4px; }
  #dbglines { position:absolute; inset:0; pointer-events:none; overflow:hidden; }
  #dbglines div { position:absolute; left:0; right:0; }
  .dbg-s0 { background:#7dff4f12; } .dbg-s1 { background:#7dff4f1c; } .dbg-s2 { background:#7dff4f2a; }
  .dbg-s3 { background:#7dff4f3a; } .dbg-s4 { background:#7dff4f60; }
  .dbg-bp { background:#ff6b5b30; box-shadow:inset 3px 0 var(--err); }
  #dbgtl { position:relative; height:240px; border-top:1px solid var(--line); flex:none; }
  #dbgresize { position:absolute; top:-3px; left:0; right:0; height:6px; cursor:ns-resize; z-index:1; }
  #dbgcanvas { width:100%; height:100%; display:block; }
```

2. The button: after `<button id="run" class="primary" disabled>Assemble</button>` add:

```html
  <button id="debug" disabled title="Run the program in the cycle-level debugger (PlayStation only, for now)">Debug</button>
```

3. The editor gets its tint layer first, under the coloured copy:

```html
  <div id="editor"><div id="dbglines"></div><pre id="srchl" aria-hidden="true"></pre><textarea id="src" spellcheck="false" wrap="off" aria-label="Source"></textarea></div>
```

4. After the `</section>` that closes `#right`, still inside `<main>`:

```html
  <section id="dbg" hidden>
    <div id="dbgbar">
      <button id="dbgbacki" title="Back one instruction (←)">⟸</button>
      <button id="dbgbackc" title="Back one cycle (Shift+←)">←</button>
      <button id="dbgfwdc" title="Forward one cycle (Shift+→)">→</button>
      <button id="dbgfwdi" title="Forward one instruction (→)">⟹</button>
      <button id="dbgrun" class="primary" title="Run until a breakpoint (F5)">Run</button>
      <button id="dbgcursor" title="Run to the line the caret is on">To caret</button>
      <label id="dbgbioslabel" class="t-check"><input type="checkbox" id="dbgbios"> Boot with OpenBIOS</label>
      <span id="dbgpos"></span>
      <button id="dbgclose">Close</button>
    </div>
    <div id="dbgfind">
      <select id="dbgkind" aria-label="Event kind">
        <option value="">any event</option><option value="irq">IRQ raised</option><option value="interrupt">interrupt taken</option>
        <option value="exception">exception</option><option value="kcall">BIOS call</option><option value="gp0">GP0</option>
        <option value="gp1">GP1</option><option value="start">DMA start</option><option value="stall">stall</option>
        <option value="unmapped">unmapped access</option><option value="instr">instruction</option>
      </select>
      <input id="dbgquery" type="text" placeholder="text to find (Enter: next, Shift+Enter: previous)">
      <button id="dbgprev" title="Previous match">◀</button><button id="dbgnext" title="Next match">▶</button>
    </div>
    <div id="dbgstop"></div>
    <div id="dbgpanels">
      <h3>Pipeline</h3><table id="dbgpipe"></table>
      <h3>Registers</h3><div id="dbgregs"></div>
      <h3>System</h3><pre id="dbgsys"></pre>
      <h3>Memory <select id="dbgspace"><option value="cpu">CPU (RAM, scratchpad, BIOS)</option><option value="vram">VRAM</option><option value="spu">sound RAM</option></select>
        <input id="dbgaddr" type="text" value="80010000" size="9" aria-label="Address"></h3>
      <pre id="dbgmem"></pre>
      <h3>This cycle</h3><ul id="dbgevents"></ul>
      <h3>Breakpoints</h3><ul id="dbgbps"></ul>
    </div>
  </section>
```

5. After `</main>`:

```html
<div id="dbgtl" hidden><div id="dbgresize" title="Drag to resize"></div><canvas id="dbgcanvas"></canvas></div>
```

6. The script:
   - Import `Debugger`: `import init, { assemble, targets, mnemonics, symbols, Debugger } from "./pkg/necro_wasm.js";`
   - Add `import { openDebugger, closeDebugger } from "./debugger.js";`
   - Near the other button wiring, after `$("run").onclick = run;`, add:

```js
// the cycle-level debugger (web/debugger.js), for the PlayStation so far
const debugReady = () => { $("debug").disabled = $("target").value !== "psx"; };
$("debug").onclick = () => {
  run();
  if (!lastResult?.ok) return;
  openDebugger({ Debugger, $, exe: lastResult.bytes, listing: lastResult.listing }).catch((e) => toast(String(e)));
};
```

   - Change `$("target").onchange` so it closes the debugger and updates the button:

```js
$("target").onchange = () => { closeDebugger(); $("src").value = EXAMPLES[$("target").value] || ""; fillExamples(); saveState(); run(); debugReady(); };
$("example").onchange = (e) => { closeDebugger(); loadExample(e); };
```

     (the second line replaces `$("example").onchange = loadExample;`)
   - After `$("run").disabled = false;`, add `debugReady();`.

- [ ] **Step 5: Try it in the browser**

```bash
sh tools/build-web.sh
python -m http.server -d web 8000
```

Open http://localhost:8000 in Chrome. Pick the PlayStation target and the `interrupts` example, then
press **Debug**. Check each of these, fixing what fails before moving on:
1. The pipeline panel shows 5 stages, and the editor tints their lines. After a → press the tints move down; ← brings them back, with the same registers as before.
2. Shift+→ moves one cycle. A stall row names its cause during a cache miss: the first few cycles.
3. F9 on the `handler:` line's first instruction sets a breakpoint (red bar, listed). F5 stops there with "Breakpoint: breakpoint at …".
4. The timeline shows IF…WB runs and a pink IRQ point at the vblank. The wheel zooms, dragging pans, and a click seeks.
5. Search: kind "IRQ raised", next: the cursor jumps just after the next vblank.
6. Memory: VRAM after a frame shows the drawn pixels. The CPU view at 80010000 shows the code.
7. With `web/bios` present, "Boot with OpenBIOS" restarts. F5 runs to the side-load (add `sideload`: set a breakpoint on the first line), and BIOS stages show symbol labels.
8. Close restores the editor and the output panel.

Take a screenshot of the debugger stopped at the handler for the commit message's reviewer, saved
under `media/` (never committed).

- [ ] **Step 6: Run all JS tests**

Run: `node tools/web/run_tests.mjs`
Expected: all PASS.

- [ ] **Step 7: Commit**

```bash
git add web/debugger.js web/index.html tools/web/tests/debugger.test.mjs
git commit -m "Add the debugger to the playground: source with the pipeline's lines, machine state, and a zoomable timeline of every lane"
```

### Task 23: documentation and the spec

**Files:**
- Modify: `README.md`, `docs/superpowers/specs/2026-12-07-psx-cycle-debugger-design.md`

- [ ] **Step 1: README**

After the "Browser (WebAssembly)" section's Tools paragraph, add:

```markdown
### Debugger

For the PlayStation, the playground's **Debug** button runs the program on a cycle-level machine
(`crates/necro-vm`): the editor tints the line of the instruction in each of the R3000A's five
pipeline stages, the right column shows the stages with the cause of any stall, the registers,
the system's state and memory (RAM, scratchpad, VRAM, sound RAM), and the bottom strip is a
timeline of the pipeline, the bus, DMA, interrupts, timers, the GPU, SPU, MDEC, CD-ROM and
controller ports. ←/→ step by instruction and Shift+←/→ by cycle, both ways (the machine keeps
snapshots and replays from them); F5 runs to a breakpoint, set with F9 on a line. The GTE isn't
emulated yet: a GTE instruction stops the run.

Programs start directly, without a BIOS, or through OpenBIOS, PCSX-Redux's free BIOS (MIT
licence), which `tools/bios/build-openbios.sh` builds from source in the tools image into
`build/bios` (`tools/build-web.sh` copies it to `web/bios`). The machine is checked by its own
tests (`cargo test -p necro-vm`), by test programs in `tests/vm/psx`, and against MAME with
`tools/vm/compare.py`, which compares the instructions executed and the RAM. The PlayStation
emulator tests also run under OpenBIOS in MAME.
```

In "How it is tested", add a bullet in the same style as the others:
`- the PlayStation debugger's machine: unit tests per component, test programs, and an
  instruction-by-instruction comparison with MAME (tools/vm/compare.py)`.

- [ ] **Step 2: Update the spec with what planning and building changed**

In `docs/superpowers/specs/2026-12-07-psx-cycle-debugger-design.md`:

1. In "Snapshots and replay", replace the bullet "**Trace events.** Recording during a run fills a ring buffer…" with:
   "**Trace events.** Runs record nothing. `events()` replays the range it is asked for from the nearest snapshot (at most 100,000 cycles of extra work) and caches the last window; a search replays one snapshot range at a time until it finds a match."
2. Replace "In debug builds, the timeline can verify every seek against a forward run." with:
   "`tests/psx_snapshots.rs` checks seeks against forward runs, and stepping back over a whole frame against stepping forwards."
3. In "Playground", replace "Clicking the gutter sets a breakpoint." with:
   "F9 on the caret's line sets or clears a breakpoint (the editor has no gutter); breakpoints are tinted in the editor and listed in the right column."
4. In "WASM API", add a sentence under the table:
   "A search result and a breakpoint leave the cursor just after the event (`cycle + 1`), so the panels show its effect. Breakpoints are strings (`pc:80010010`, `write:801F0000-801F0003`, `irq:0`, `dma:2`, `gp0:28`, `gp1:08`, `unmapped`, `sideload`); the playground maps source lines to addresses itself."
5. In "OpenBIOS", make the building bullet name the source the build uses. It checks out `https://github.com/pcsx-redux/nugget` at the pinned commit and runs `make -C openbios PREFIX=mipsel-linux-gnu`; the spec currently says pcsx-redux and `src/mips/openbios`.
6. In "Testing", after the MAME bullet, add: "Final registers aren't compared directly: the test programs store their results in RAM, which is."
7. In "WASM API", make the table match what was built:
   - `run` returns `{ cycle, stop }`, where `stop` is null or `{ kind: "breakpoint" | "error", text }`.
   - `memory(addr, len, space)` takes `space` as "cpu", "vram" or "spu".
   - `events` also returns `too_wide`, true past 4,000,000 cycles.
   - `Debugger.lanes()`, `cycle()` and `frontier()` exist.
8. In "OpenBIOS", replace the "No source lines" bullet's "in the source panel" with "in the pipeline panel, with its disassembly". The editor keeps showing the program's own source.

- [ ] **Step 3: Full check**

```bash
cargo test -p necro-vm
cargo test -p necro-vm --release
cargo test --workspace
node tools/web/run_tests.mjs
```

Expected: all pass. The release run includes the OpenBIOS and the frame-walk tests, which need
`build/bios`. Then, on the build box, run the emulator tests and the MAME comparisons once more
(Tasks 17 and 20).

- [ ] **Step 4: Commit**

```bash
git add README.md docs/superpowers/specs/2026-12-07-psx-cycle-debugger-design.md
git commit -m "Document the PlayStation debugger, and update its design with what building it decided"
```
