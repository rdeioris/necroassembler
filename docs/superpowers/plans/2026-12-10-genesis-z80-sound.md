# Mega Drive Z80, sound and the rest of the debugger — Implementation Plan

> **For agentic workers:** implement task by task. Each task ends with its tests passing and a
> commit. A reviewer checks each task against this plan and the spec before the next starts.

**Goal:** a cycle-accurate, machine-agnostic Z80; the Mega Drive's Z80 side, YM2612 and PSG; their
audio heard and drawn as the PlayStation SPU's is; Z80 and Sound windows; the Mega Drive in VS Code.

**Architecture:** the Z80 core lives in `crates/necro-vm/src/z80/` behind a bus trait; the Mega
Drive implements it in `genesis/z80bus.rs`. The sound chips live in `genesis/sound/` and hand a
stereo sample to the generic `Timeline` every 144 ticks through `Machine::take_sample`. The web's
audio code becomes one module driven by each machine's description.

**Tech stack:** Rust (necro-vm, necro-wasm), plain ES modules (web/, editors/vscode/), Python
(tools/vm), MAME 0.276 and BlastEm 1.0 in the build box's `necro-tools` Docker image.

**Spec:** `docs/superpowers/specs/2026-12-10-genesis-z80-sound-design.md` (binding). Background:
`2026-12-08-genesis-debugger-design.md`, `2026-12-08-psx-spu-design.md`,
`2026-12-10-genesis-z80-source-design.md` (on master; relies on `z80pc` and `z80step`).

## Global Constraints

- Commits: high-level, human-readable messages; never a `Co-Authored-By` trailer.
- Never commit `media/`, `.superpowers/`, `target/` or `web/pkg/`; never `git add -f`. Do not push.
- Never run a bare `cargo fmt`; format only touched Rust files with
  `rustfmt --edition 2021 --config max_width=120,use_small_heuristics=Max <files>`.
- Keep clear of `crates/necro-vm/src/psx/spu*` except where Task 15 changes how the web reads the
  rate (no Rust SPU change).
- Examples and test programs use necroassembler's own syntax (no GNU-as directives).
- Generated docs come from `tools/docs/data` via `node tools/docs/build.mjs`.
- Web tests: `node tools/web/run_tests.mjs`. VS Code adapter tests: `node tools/editors/test-debug.mjs`
  and `node tools/editors/test-panel.mjs`. compare.py tests: `python -I tools/vm/test_compare.py`.
- Build box: `ssh roberto@192.168.173.111`, working directory `~/necro-build-md`; MAME and BlastEm
  run in the `necro-tools` image. Release vector runs and comparisons happen there.
- No code from other emulators (MAME/ymfm, BlastEm, Nuked-OPN2, any Z80 core). Tables come from
  documented formulas.
- Third-party test data (SingleStepTests Z80, zexdoc, zexall) is downloaded into `target/` by a
  script and never committed.
- Timing values MAME and BlastEm cannot settle stay `ESTIMATE` with the reason in `timing.rs`.
- Every addressable unit gets save/restore that replays bit-exactly, tested mid-operation.

---

### Task 1: The Z80 core's frame

**Files:** create `crates/necro-vm/src/z80/{mod.rs,bus.rs}`; modify `crates/necro-vm/src/lib.rs`
(`pub mod z80;`).

**Interfaces — produces:**

```rust
pub enum Access { Ready(u8), Wait }            // bus answers
pub trait Z80Bus {
    fn read(&mut self, addr: u16) -> Access;   // memory read, one attempt per T-state
    fn write(&mut self, addr: u16, v: u8) -> Access; // Ready(_) value ignored
    fn io_read(&mut self, port: u16) -> Access;
    fn io_write(&mut self, port: u16, v: u8) -> Access;
    fn int(&self) -> bool;     // INT line asserted
    fn nmi(&self) -> bool;     // NMI line (edge detected by the core)
    fn busreq(&self) -> bool;  // stop before the next memory or I/O machine cycle
    fn peek(&self, addr: u16) -> u8; // no side effects
}
pub struct Z80 { pub af, bc, de, hl, af2, bc2, de2, hl2, ix, iy, sp, pc: u16, pub i, r: u8,
                 pub iff1, iff2: bool, pub im: u8, pub memptr: u16, pub halted: bool, ... }
impl Z80 { pub fn new() -> Z80; pub fn reset(&mut self);
           pub fn tick(&mut self, bus: &mut impl Z80Bus) -> Tick;  // one T-state
           pub fn instr_pc(&self) -> u16; pub fn state_json(&self) -> String; }
pub enum Tick { Busy, Retired { pc: u16 }, Interrupt { vector: u16 }, BusStopped }
impl Component for Z80 { ... }
```

Machine cycles are a program per instruction (M1 opcode fetch 4 T with refresh: R's low 7 bits
increment; memory read 3 T; memory write 3 T; I/O 4 T; internal n T), so `tick` can stop and resume
at any T-state and a snapshot can be taken anywhere. A `Wait` answer repeats that T-state. With
`busreq()` true, the core stops at the start of the next memory or I/O machine cycle and returns
`BusStopped` until it is released.

Reset: PC 0, IFF1/IFF2 false, IM 0, I and R 0, SP and AF $FFFF, others unchanged (documented
power-on values aside).

- [ ] Write tests in `z80/mod.rs` with a `TestBus` (64 KB RAM, configurable waits, int, busreq):
  NOP takes 4 T and increments R by 1 (bit 7 kept); `LD A,n` (7 T), `LD (nn),A` (13 T, MEMPTR =
  (A<<8)|((nn+1)&$FF)), `JP nn` (10 T, MEMPTR = nn), `HALT` (repeats M1 with PC held, R counting),
  a `Wait` on each kind of cycle adds exactly one T-state per Wait, busreq stops before the next
  memory cycle and resumes, save and restore at every T-state of `LD (nn),A` replays identically.
- [ ] Run `cargo test -p necro-vm z80::` — fails (module missing).
- [ ] Implement the frame and those instructions; the rest of the opcode space decodes to an
  `Unimplemented` program that panics in tests only through an explicit test (Tasks 2-3 fill it).
- [ ] Tests pass; commit.

### Task 2: Unprefixed instructions

**Files:** create `crates/necro-vm/src/z80/{decode.rs,exec.rs}`; modify `z80/mod.rs`.

Every unprefixed opcode ($00-$FF except the prefixes $CB, $DD, $ED, $FD): 8- and 16-bit loads,
`EX AF,AF'`, `EXX`, `EX DE,HL`, `EX (SP),HL`, ALU with A (ADD, ADC, SUB, SBC, AND, XOR, OR, CP),
INC/DEC 8 and 16 bit, `DAA`, `CPL`, `SCF`, `CCF`, `RLCA`, `RRCA`, `RLA`, `RRA`, `DJNZ`, `JR`,
`JP`, `CALL`, `RET`, `RST`, conditionals, `PUSH`/`POP`, `DI`/`EI`, `IN A,(n)`, `OUT (n),A`,
`LD SP,HL`, `JP (HL)`.

Flags per *The Undocumented Z80 Documented*: S Z Y H X P/V N C with Y (bit 5) and X (bit 3) from
the result (from the operand for `CP`; SCF/CCF take them from A, "Q" register behaviour not
modelled unless the vectors require it — if they do, model Q as the documented "flags changed by
the last instruction"). MEMPTR as `memptr_eng.txt` lists for each instruction. Timing per the Zilog
manual's T-state table (conditional CALL/RET/JR/DJNZ taken and not taken).

- [ ] Table-driven tests: for each group a few cases with exact A, F, MEMPTR and T-state counts
  (e.g. `ADD A,B` with A=$7F B=1 → A=$80 F=$94; `SUB` $00-$01 → $FF F=$BB; `DAA` after `ADD`
  $15+$27 → $42; `CP $28` with A=$10 → F Y/X from $28; `CALL nn` 17 T; `RET cc` 5/11 T;
  `DJNZ` 13/8 T; `EX (SP),HL` 19 T, MEMPTR = new HL).
- [ ] Implement; tests pass; commit.

### Task 3: Prefixes, block instructions, interrupts

**Files:** modify `z80/{decode.rs,exec.rs,mod.rs}`.

- CB: rotates/shifts including undocumented `SLL`, `BIT` (Y/X from the operand; from MEMPTR's high
  byte for `BIT n,(HL)`), `RES`, `SET`.
- ED: `IN r,(C)`, `OUT (C),r` (including `IN (C)`/`OUT (C),0`), `SBC/ADC HL,rr`, `LD (nn),rr`,
  `NEG` and its mirrors, `RETN`/`RETI` and mirrors (IFF1 ← IFF2), `IM 0/1/2` and mirrors,
  `LD I,A`, `LD R,A`, `LD A,I`/`LD A,R` (P/V ← IFF2), `RRD`, `RLD`, the block instructions
  `LDI/LDD/LDIR/LDDR`, `CPI/CPD/CPIR/CPDR`, `INI/IND/INIR/INDR`, `OUTI/OUTD/OTIR/OTDR` with their
  documented undocumented flags (and the repeat's 5 extra T-states and PC−2), undefined ED opcodes
  as 8-T NOPs.
- DD/FD: IX/IY replacing HL, `(IX+d)` with its 5-T internal cycle, IXH/IXL/IYH/IYL, DDCB/FDCB with
  the undocumented copy to a register, repeated prefixes each costing 4 T and R increment, a prefix
  before a non-HL instruction acting as a NOP prefix.
- R increments once per M1 (twice for prefixed opcodes; DDCB/FDCB: twice).
- Interrupts at the end of an instruction when IFF1 and INT (not after `EI` — its one-instruction
  delay — nor after a prefix): IM 0 executes the data bus byte (the bus returns $FF: `RST 38h`,
  13 T), IM 1 `RST 38h` (13 T), IM 2 reads the vector at (I<<8)|$FF (19 T). NMI on a rising edge
  (11 T, IFF1 cleared, IFF2 kept). Both leave HALT and push the address after the HALT. `LD A,I/R` during an accepted interrupt's instruction: P/V reads 0 (documented NMOS bug).
- [ ] Tests for each listed behaviour (flags, MEMPTR, T counts, R, interrupt timing and stack).
- [ ] Implement; tests pass; commit.

### Task 4: Vectors and exercisers

**Files:** create `tools/vm/fetch-z80-tests.py`, `crates/necro-vm/tests/z80_vectors.rs`,
`crates/necro-vm/tests/z80_zex.rs`; modify `README.md` (one line beside the 68000 fetch line).

- `fetch-z80-tests.py` downloads SingleStepTests' Z80 JSON vectors (github.com/SingleStepTests/z80,
  pinned commit, recorded in the script) into `target/z80-tests/`, and zexdoc.com and zexall.com
  (from a pinned public source, SHA-256 checked) into `target/zex/`. Same structure, flags and
  messages as `fetch-68000-tests.py`. If the vectors' repository has a licence allowing
  redistribution, note it in the script's docstring; they are still not committed.
- `z80_vectors.rs`: like `m68k_vectors.rs` — skips with a message when the data is absent; every
  file must pass; compares all registers, RAM, and the per-cycle bus activity the vectors record
  (address, data, read/write/IO pattern per T-state) as far as the core exposes it (expose a
  `cycle trace` hook on `TestBus`); exceptions narrow, named, documented.
- `z80_zex.rs`: a CP/M stub bus — 64 KB RAM, the .com at $0100, $0005 holding `RET` with the test
  intercepting BDOS function 2 (print E) and 9 (print string at DE to `$`), a jump to $0000 ending
  the run. `#[ignore]` unless built in release (or gated like the 68000 release vectors); requires
  the output to contain no "ERROR" and every line "OK".
- [ ] Run fetch, debug-build test (`cargo test -p necro-vm --test z80_vectors`) locally on a
  subset; full vectors and both exercisers in release on the box. Fix the core until all pass.
- [ ] Commit (script, tests, core fixes).

### Task 5: The disassembler

**Files:** create `crates/necro-vm/src/z80/dasm.rs`.

`pub fn dasm(peek: impl Fn(u16) -> u8, pc: u16) -> (String, u16)` — text in necroassembler's Z80
syntax (check `crates/necroassembler/src/cpu/z80.rs` for spelling: hex as `$1F`, `(IX+$05)`) and
the length. Every opcode including undocumented ones (`SLL`, `IXH`, ED NOP mirrors shown as
`DB $ED,$xx`).
- [ ] Tests: one per prefix group plus the odd ones; a round trip — for every documented opcode
  that necroassembler can assemble, assembling the disassembly gives the same bytes (use the
  necroassembler crate as a dev-dependency if it is not one already; otherwise a fixed table).
- [ ] Implement; commit.

### Task 6: The Z80 inside the Mega Drive

**Files:** create `crates/necro-vm/src/genesis/z80bus.rs`; modify `genesis/z80.rs` (keeps busreq,
reset, bank, granted, RAM; gains the core and the master-clock remainder), `genesis/mod.rs`,
`genesis/bus.rs`, `genesis/vdp/mod.rs` (Z80 INT line), `genesis/timing.rs`, `genesis/state.rs`,
`genesis/breakpoint.rs`, `genesis/lanes.rs` (no new lane yet), `genesis/debuggable.rs`.

- Clock: per tick add 7 master clocks to the remainder; while ≥ 15, subtract 15 and tick the Z80
  once. Order within a tick: VDP, Z80, (sound in Task 13), 68000.
- `z80bus.rs` implements `Z80Bus` with the spec's map: RAM and mirror; $4000-$5FFF the YM (Task 9
  wires real reads; until then status reads 0); $6000-$60FF bank shift, reads $FF; $7F00-$7F1F the
  VDP ports and PSG at $7F11; $8000-$FFFF the bank window onto the 68000 bus; else $FF + unmapped.
- Bank window arbitration: the access answers `Wait` until the 68000 is between bus cycles, then
  takes the bus; the 68000 is held off (its next bus cycle waits) until the access ends. Wait
  counts: constants `Z80_BANK_WAIT` (Z80 side) and `M68K_BANK_STALL` (68000 side) in `timing.rs`,
  ESTIMATE with reasons until Task 7 measures them. The 68000's Wait lane gets a run "Z80 bank
  access" for its lost clocks.
- Bus request/reset: `busreq()` true while the 68000 requested the bus; the existing `granted`
  latch becomes "the core reported `BusStopped`" (or the Z80 is in reset). Reset asserted resets
  the core and holds it; released, it runs from 0.
- INT: the VDP asserts the Z80's INT at the start of vertical blank (the line where the 68000's
  VINT is raised) for `Z80_INT_LINES` = one line's worth of master clocks (ESTIMATE until Task 7).
- Z80 lane: a run per instruction ("$0038 RST $38"-style text from `dasm`), points for interrupts
  taken, runs for bank-window waits, plus the existing bus request/reset/bank events.
- State JSON `z80`: the spec's fields. Breakpoints: `z80pc:XXXX`, `z80int`, `z80bank` (with an
  optional 68000 range `z80bank:A00000-A0FFFF`), `z80step` (one-shot; removed when it hits).
  `Breakpoint::parse` and the error texts as for the others.
- Snapshots: the core, the remainder, the INT counter.
- [ ] Tests: the Z80 runs 7 T-states per 15 ticks over 15,000 ticks exactly; `tests/vm/genesis/
  z80_bus.s` and `examples/genesis/z80.s` still pass their existing checks (update the frame-30
  hash of `z80.s` deliberately once the PSG writes are seen on the PSG lane — the picture shows
  the step being played, so it may change; explain in the commit); each new breakpoint stops where
  it should; a bank-window read from the Z80 returns the 68000-side value and stalls the 68000;
  busreq stops the Z80 between machine cycles and the grant reads back only then; save/restore
  mid-Z80-instruction replays the same Z80 trace.
- [ ] Implement; `cargo test -p necro-vm` passes; commit.

### Task 7: The Z80 against MAME and BlastEm

**Files:** create `tests/vm/genesis/{z80_cpu.s,z80_bank.s,z80_int.s}`; modify `tools/vm/compare.py`
(known differences if any), `tools/vm/test_compare.py`, `genesis/timing.rs`,
`crates/necro-vm/tests/genesis_programs.rs`.

- `z80_cpu.s`: the 68000 loads a hand-assembled Z80 routine (bytes with the mnemonics in comments,
  as `z80.s` does) that runs flag and MEMPTR-revealing sequences (e.g. `BIT 0,(HL)` after
  `LD A,(nn)`, `CPI`, `INI`, `DAA` over all A for both N states, `SCF/CCF` after flag-setting ops)
  and stores AF after each in Z80 RAM; the 68000 then copies Z80 RAM to work RAM.
- `z80_bank.s`: the Z80 reads and writes work RAM and ROM through the bank window in a timed loop
  while the 68000 counts its own loop iterations; both counts land in RAM. Measures
  `Z80_BANK_WAIT` and `M68K_BANK_STALL`.
- `z80_int.s`: the Z80 in IM 1 counts interrupts per frame and samples, in a tight loop, how many
  iterations INT stays asserted; also EI-delay and DI cases. Measures `Z80_INT_LINES`.
- Run `compare.py --target genesis` on the box for each; set the constants to what both references
  agree on (else keep ESTIMATE with the disagreement stated); pin remaining differences by RAM
  range in `KNOWN_*` with the side the documentation backs.
- Add the three programs to `genesis_programs.rs` with their RAM expectations.
- [ ] Comparisons pass on the box (paste results in the report); local tests pass; commit.

### Task 8: The PSG

**Files:** create `crates/necro-vm/src/genesis/sound/{mod.rs,psg.rs}` (moving `sound.rs` to
`sound/mod.rs` unchanged first, in its own commit); modify `genesis/z80bus.rs`, `genesis/bus.rs`
only for routing.

- Clocked from the Z80 clock (master/15), internal divider 16: each tone counter reloads from its
  10-bit period (period 0 acts as 1 — check against MAME/BlastEm in Task 14; Sega's chip outputs
  a constant +1 for periods 0 and 1), toggles its output; volume from the 2 dB table (15 = off);
  noise: 16-bit LFSR, initial $8000, white = taps bits 0 and 3 (XOR) shifted in at bit 15,
  periodic = bit 0 only; rate 0-2 → period $10, $20, $40, 3 → tone 2's period; writing the noise
  register resets the LFSR.
- `Psg::step()` per PSG clock; `Psg::output()` the 4 channels' sum as an i32; a running sum and
  count for the averaging Task 13 does.
- [ ] Unit tests: a tone of period 254 toggles every 254 PSG clocks; volume table values; the
  white noise's first 32 output bits from $8000; periodic noise period 16; latch/data protocol
  (existing decoding tests still pass); save/restore mid-period.
- [ ] Implement; commit.

### Task 9: The YM2612's registers, timers and status

**Files:** create `crates/necro-vm/src/genesis/sound/ym/mod.rs`; modify `sound/mod.rs`,
`genesis/bus.rs` and `genesis/z80bus.rs` (reads return the status).

- Clocked once per 68000 tick; prescaler 6; a sample every 144 ticks (24 slots × 6).
- Writes: address and data per port; part I global registers $21-$2B; per-channel and per-operator
  registers as the existing decoding already maps them; a data write sets busy for 32 internal
  cycles (32 × 6 ticks; check in Task 14), during which writes still land (the chip does not
  block; programs poll).
- Timers: A 10 bits ($24-$25), counts once per sample (every 144 ticks) from its load to 1024;
  B 8 bits ($26), once per 16 samples; $27 bits: load A/B, enable flags A/B, reset flags A/B,
  ch3 mode (bits 7-6: normal, special, CSM). Overflow reloads and sets the status flag when the
  enable bit is set. CSM: timer A's overflow keys on channel 3's operators and off again.
- Status read (any port address): bit 7 busy, bit 1 timer B, bit 0 timer A. Reading status from
  port 1 addresses behaves the same (document if MAME/BlastEm differ).
- [ ] Unit tests: timer A load 1023 overflows after 1 sample, load 0 after 1024; timer B after 16
  samples per count; reset flags; busy length; CSM key-on at overflow.
- [ ] Implement; commit.

### Task 10: Phase generator and LFO

**Files:** create `sound/ym/{slot.rs,lfo.rs,tables.rs}`.

- Phase: 20-bit accumulator; increment = (fnum << block) >> 1, detune from the documented 32×4
  table indexed by key code (block<<2 | fnum bits 10,9,8 → note per the manual), sign by DT bit 2,
  the detuned increment wrapping as documented, × MUL (0 → ½). Channel 3 special mode: operators 1-3 take
  $A8-$AA/$AC-$AE.
- LFO: $22 bit 3 enable, rate 0-7 → the documented sample periods (108, 77, 71, 67, 62, 44, 8, 5);
  a 7-bit counter; AM wave per the documented triangle; PM from the documented 8 FMS depth table
  applied to fnum bits 10-4.
- `tables.rs`: the 256-entry log-sine (quarter wave) and 256-entry exponent tables generated at
  compile time or first use from the formulas `round(-log2(sin((i+0.5)π/512))·256)` and
  `round((2^(i/256))·1024)`-style as the OPN documentation gives them; the detune table; the
  envelope increment table (Task 11).
- [ ] Unit tests: phase increment for A4 (fnum 1081, block 4, MUL 1, DT 0); each detune sign; MUL
  0; LFO step lengths per rate; PM at FMS 7 on a high fnum; table endpoints.
- [ ] Implement; commit.

### Task 11: Envelope generator and SSG-EG

**Files:** modify `sound/ym/slot.rs`, `tables.rs`.

- 10-bit attenuation; the global EG counter advances once every third sample, as the OPN2
  documentation gives it; rate = 2×R +
  key-scale (KS from $50 bits 7-6 and the key code) clamped to 63; the shift/increment tables by
  rate; attack's exponential curve `att += (~att × inc) >> 4`; decay, sustain (SL: 15 → 31×32),
  release; key on resets the phase and starts attack (at rate ≥ 62 jumps to 0); key off → release.
- SSG-EG ($90 bit 3 enable, bits 2-0 modes): increments ×4 when active, repeat/alternate/hold
  and the inversion applied to the output attenuation as documented.
- TL added at output (×8 in attenuation units); AM from the LFO when the operator's AM bit is set.
- [ ] Unit tests: attack to 0 from 1023 at rate 62 instantly and at a mid rate in the documented
  number of samples; decay to SL; release; KS raising the rate; SSG-EG modes 8-15 shapes over two
  periods; key on during release.
- [ ] Implement; commit.

### Task 12: Operators, algorithms and the pipeline

**Files:** modify `sound/ym/{slot.rs,mod.rs}`.

- Operator output: phase (top 10 bits) + modulation → log-sine lookup with the quarter-wave
  symmetry → + attenuation<<2 → exponent lookup → 14-bit signed output.
- Feedback (channel's op 1): the sum of its last two outputs >> (10 − FB) when FB ≠ 0.
- The eight algorithms' connections, with the documented one-sample delays where a modulator's
  previous output is used (the pipeline order 1, 3, 2, 4 per channel and the slot order across
  channels, so the delays fall out of the order, not special cases).
- Channel output: the carriers' sum clamped to 14 bits (the 9-bit DAC truncation in Task 13).
- Slots step one per prescaled cycle (6 ticks) in the chip's slot order; register writes affect
  the slot that runs after them, so a write mid-sample changes only later slots.
- [ ] Unit tests: algorithm 7 (all carriers) of four known operator outputs; algorithm 0 chain
  with one modulator's delay; feedback 7 vs 0 on a sine; a write landing between two slots of the
  same channel changes only the later slot.
- [ ] Implement; commit.

### Task 13: The DAC, the mix and the debugger plumbing for sound

**Files:** create `sound/ym/dac.rs`; modify `sound/mod.rs`, `genesis/mod.rs` (`take_sample`),
`genesis/debuggable.rs` (`SAMPLE_CYCLES = 144`), `genesis/state.rs` (`sound`), `genesis/lanes.rs`
(add `Lane::Audio` after `Lane::Psg`), `genesis/breakpoint.rs` (`ymkey`, `ymkey:N`, `ymtimer`,
`ymtimer:A|B`), `genesis/timing.rs`.

- DAC: $2A value, $2B bit 7 replaces channel 6 with (value − 128) << 6.
- Output: each channel's 14-bit output truncated to 9 bits, the ladder offset (a constant added to
  non-negative and subtracted from negative outputs, as documented for the YM2612's multiplexed
  DAC; also applied to muted outputs) applied per channel, L/R pan from $B4 bits 7-6; the six
  channels summed per side.
- PSG average over the 144 ticks mixed at the relative level MAME and BlastEm agree on (constant
  `PSG_LEVEL` in `timing.rs`, ESTIMATE until Task 14), clamped to i16.
- `take_sample` returns the stereo sample every 144 ticks.
- YM lane: key on/off points ("ch2 key on 1 2 3 4"), timer overflow points, DAC on/off, a busy
  run after each data write. State JSON `sound`: the spec's fields.
- Snapshots: every slot's phase and envelope, the pipeline position, LFO, timers, busy, DAC,
  output accumulators, the PSG.
- [ ] Tests: a sine at A4 on algorithm 7 with one carrier produces samples whose zero crossings
  match 440 Hz ±1 Hz over a second; the DAC reproduces a ramp; pan masks a side; `ymkey:2` stops
  at channel 2's key on; `ymtimer:A` at timer A's overflow; replay from a snapshot taken
  mid-sample gives the same audio log; `state_json` fields present.
- [ ] Implement; commit.

### Task 14: Sound against MAME and BlastEm, and the FM example

**Files:** create `tests/vm/genesis/ym_timers.s`, `examples/genesis/fm.s`; modify
`tools/vm/compare.py` (`--wav` for genesis: MAME `-wavwrite`, BlastEm's WAV output if its headless
mode allows, else MAME only, noted), `tools/vm/test_compare.py`, `genesis/timing.rs`,
`crates/necro-vm/tests/{genesis_examples.rs,genesis_snapshots.rs,genesis_programs.rs}`.

- `ym_timers.s`: timer A and B at several loads, polled from the 68000 and the Z80, the busy flag
  sampled in a tight loop after a write, the status read through each port address; results in
  RAM. Settle the busy length and timer behaviour against both references.
- `--wav` on `fm.s` and `z80.s`: correlation report for genesis, as for the PlayStation; settle
  `PSG_LEVEL` and the ladder constant from the recordings where both references agree.
- `fm.s`: a short FM tune in necroassembler syntax (68000 writes the YM2612, polling busy; one
  channel uses the DAC for a drum sample), with a picture that shows the playing step so its
  frame-30 hash is meaningful; header comment explains it. Add it to the examples' hashes and to
  `genesis_snapshots` (run, go back, replay: same state and same audio log).
- [ ] Comparisons pass on the box; report the correlations; local tests pass; commit.

### Task 15: Audio shared by every machine (web)

**Files:** create `web/audio.js`; modify `web/spu-view.js`, `web/panels/psx-spu.js`,
`web/panels/timeline.js`, `web/timeline-view.js`, `web/debugger.js`, `editors/vscode/panel/
machine.js` (import paths only here; behaviour in Task 18), `crates/necro-vm/src/psx/debuggable.rs`
(description gains `"audio":{"cycles":768,"rate":44100}`), `crates/necro-vm/src/genesis/
debuggable.rs` (`"audio":{"cycles":144,"rate":53267}` — 53693175/7/144 rounded), the web's own
machine descriptions in `web/psx-view.js`/`web/md-view.js` if they describe the machines; tests in
`tools/web/tests/`.

- `web/audio.js` exports `playSamples(samples, rate, out, {loop, onended})`, `wavOf(samples,
  rate)`, the selection model the timeline uses (Shift+drag, ▶ once/loop with playhead, ■, WAV)
  parameterised by `{cycles, rate}`, and `drawPeaks`. `spu-view.js` keeps only SPU-specific code
  and re-exports nothing it no longer owns; all callers import from `audio.js`.
- The rate and cycles come from the session's description; nothing hard-codes 44100 or 768.
- [ ] Web tests: existing SPU/timeline/session tests pass unchanged in behaviour; a new test plays
  a genesis-described selection and checks the buffer's sample rate is 53267 and the playhead
  maps cycles with 144 per sample; `wavOf` writes the given rate in the header.
- [ ] Controller browser check (PlayStation): selection, loop, WAV unchanged. Commit.

### Task 16: The Z80 window

**Files:** create `web/panels/md-z80.js`; modify `web/panels/index.js`, `web/md-view.js` (Z80
state, breakpoint menu entries `z80int`, `z80bank`, `ymkey`, `ymtimer`, the `z80pc` and `z80step`
breakpoints it sets), `web/debugger.js` only if the session needs a hook, `README.md` (window
list), tests `tools/web/tests/mdz80.test.mjs`.

- Registers and flags, alternate set, I, R, IM, IFF1/IFF2, MEMPTR; INT line and bus state
  (running, waiting for the 68000 bus, stopped by bus request, held in reset); a disassembly of
  ~24 lines around PC read through the `z80` memory space (WASM `memory(addr, n, "z80")` — extend
  the `z80` space to the Z80's whole 64 KB view with peeks, documented, if it is only RAM now),
  decoded in JS or via a new WASM `z80_dasm(addr, n)` returning lines (prefer the WASM call so
  there is one disassembler); the current line marked; click toggles `z80pc:XXXX`; **Step Z80**
  adds `z80step` and runs; addresses open the memory window's `z80` space.
- Listed in the Windows menu for the Mega Drive, saved in layouts.
- [ ] Web tests: renders registers from a state fixture, toggling a line adds/removes the
  breakpoint string, Step Z80 sends `z80step`. Controller browser check on `z80.s`. Commit.

### Task 17: The Sound window and the Audio lane

**Files:** create `web/panels/md-sound.js`; modify `web/panels/index.js`, `web/md-view.js`,
`README.md`, tests `tools/web/tests/mdsound.test.mjs`.

- Header: LFO, timers with counters, ch3 mode, DAC, busy; ▶ visible range and ▶| cursor to
  frontier (shared audio). Six channel rows: algorithm diagram (8 small fixed SVG/canvas glyphs),
  feedback, pan, note + Hz, AMS/FMS, four operators each with key, phase and a level bar. DAC row.
  PSG: three tones (period, Hz, volume bar), noise (mode, rate, volume). Silent channels and
  operators dimmed.
- The timeline shows the Audio lane for the Mega Drive with the waveform and the selection tools.
- [ ] Web tests: rows from a fixture, dimming, play buttons call the shared audio with 53267.
  Controller browser check on `fm.s`: audio plays, selection loops, WAV saves. Commit.

### Task 18: The Mega Drive in VS Code

**Files:** modify `crates/necro-vm/src/genesis/debuggable.rs` (`DESCRIPTION`: status keys, scopes
68000 / Status / VDP / Z80 / YM2612 / PSG / Pad, breakpoints, `step`, views `vdp`, `z80`, `sound`,
`pad`, `timeline`, memories, audio), `crates/necro-wasm/src/debugger.rs` (tests),
`editors/vscode/dap/{session.mjs,necro-dap.mjs,...}`, `editors/vscode/panel/{machine.js,
machine.html}`, `editors/vscode/README.md`, tests in `tools/editors/`.

- `step` form `{"call":"^(jsr|bsr)","returnAt":"cpu.retired.after","return":"^(rts|rtr|rte)","returnStack":"cpu.a.7"}` (Step Out runs to a `return:SP` breakpoint): the adapter's step over runs to the
  address in that state path; the PlayStation's `returnAfter`/`returnRegister` form unchanged.
- The adapter stores the launch `target` and uses it for `lanes`, `spaces`, `input`; `necro-dap
  --target X` without a description answers the launch with a DAP error.
- The Machine panel mounts the VDP, Z80 and Sound views (sharing the web modules as the GPU/SPU
  ones are shared), the pad and the timeline with the shared audio.
- [ ] Tests: adapter launch on a genesis program, variables show the scopes, step over a `bsr`
  lands after it, breakpoints from the description list; panel test renders the three views.
  Commit.

### Task 19: Documentation and final checks

**Files:** `docs/reference/genesis.md`, `README.md`, `tools/docs/data/...` (YM2612 and PSG
registers, Z80 map, if missing; regenerate with `node tools/docs/build.mjs`), the playground's text
about the Z80/sound not running.

- Describe the Z80 and sound emulation, the estimates left in `timing.rs`, the windows, the
  breakpoints, and the fetch script for the Z80 vectors and exercisers.
- Final: `cargo test --workspace`, `node tools/web/run_tests.mjs`, the VS Code tests,
  `python -I tools/vm/test_compare.py`, `node tools/docs/build.mjs --check`; on the box the
  release 68000 and Z80 vectors, zexdoc/zexall, and the comparison of every `tests/vm/genesis`
  program and the examples. Controller browser check of the PlayStation debugger (unchanged) and
  the Mega Drive's Z80 and Sound windows.
- [ ] Commit.
