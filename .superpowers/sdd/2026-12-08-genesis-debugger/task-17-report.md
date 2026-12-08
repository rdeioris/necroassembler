# Task 17 report: the pad, the Z80's bus and the sound chips' registers

## What was done
- `io.rs`: ports 1-3 (data and control), TH-driven 3-button pad on port 1, serial registers read 0 and ignore writes,
  pad lane points (TH changes, every port 1 read, every `pad` change). `Io::read` is now `&mut self` with
  `(addr, trace, cycle)`; `Io::write(addr, v, trace, cycle)`. `pad` changes made through `Machine::input` (no trace
  there) are put on the timeline by `Io::trace_pad`, called at the start of every `Genesis::tick`.
- `z80.rs` (new): `Z80` with RAM, `busreq`, `reset` (true at power on), `bank`; `bus_held_by_68k`, `read/write_busreq`,
  `read/write_reset`, `write_bank`, `bank_address`. Moved out of bus.rs (placeholder removed). Saved/restored.
- `sound.rs` (new): `Sound` with YM2612 and PSG decoding into `Lane::Ym` / `Lane::Psg` points. Saved/restored.
- `bus.rs`: Z80 space ($A00000-$A0FFFF) decoded (RAM + mirror, YM at $A04000-3, bank at $A06000, PSG at $A07F11),
  BUSREQ/RESET, PSG at $C00011/$C00013, Z80-lane points. Both items left by Task 16's review fixed:
  1. $A11100/$A11200 writes match on both the even and the odd address (no more "nothing answers there").
  2. `peek8` returns Z80 RAM only while `bus_held_by_68k()`, same as the bus (which flags the access unmapped otherwise).
- `mod.rs`: `Genesis::input(0, v)` sets `io.pad = v as u8`; modules declared.
- `timing.rs`: `BUSREQ_GRANT_CLOCKS = 0`, marked ESTIMATE (no public document decides it; granted at once, which is
  also what the spec says).
- Tests: unit tests in io, z80, sound, bus (including the brief's three, verbatim); `tests/vm/genesis/pad.s` and
  `z80_bus.s`, with `pad` and `z80_bus` in `genesis_programs.rs` (`result_of` refactored into `run(path, frames, setup)`).

## Deviations from the brief / judgement calls
- Brief vs spec: no real disagreement found. Spec's "while the Z80 is stopped the bus is granted at once" is read as
  "BUSREQ is granted at once" (the brief's unit test requires bit 8 to read 1 again after release while still in reset,
  so `read_busreq` reflects `busreq` only; `bus_held_by_68k` is `busreq || reset`).
- The brief's example pad point "read 2Eh: Up B Start" is a TH-high read with bit 6 (TH, 1) included: the real value is
  `6Eh`, which is what the point shows. The program stores it ANDed with $3F (Ruling 2), so `$FF0002 = 2E 12` holds.
- A pad point lists every pressed button, not just those visible at the current TH level.
- `ym_write(port, ...)`: `port` is the low two bits of the address (0 = address, 1 = data of YM port 0; 2, 3 for port 1),
  as the brief's unit test uses it. A point is emitted for data writes only.
- PSG: a tone latch byte emits no point (the brief's test expects only the data byte's "tone 0 period 1ACh"); volume and
  noise latches do ("volume 0 15", "noise white, rate 1").
- A byte write at the even address of an I/O register is ignored (previously it wrote the register too).
- A word write into the Z80's space puts the high byte at the even address; a byte write to $A11101/$A11201 is ignored
  (it carries no bit 8). Both UNVERIFIED. Reads of $A11100/$A11200 give open bus except bit 8; the $A11200 read-back
  (1 = running) is UNVERIFIED.
- PSG writes at $C00011 count as VDP accesses for TMSS (they are in the VDP's range): before `'SEGA'` they raise the
  `tmss` breakpoint. z80_bus.s unlocks TMSS first.
- Other addresses of the Z80's space while the 68000 holds the bus (e.g. $A05000) read open bus and ignore writes; the
  YM is only decoded at $A04000-$A04003 (no mirrors).
- YM: UNVERIFIED are the mapping of the three channel-3 special-frequency registers to operators and the key-on
  operator bit order (bit 4 = op1 ... bit 7 = op4).
- The I/O word-read "byte on both halves" stays UNVERIFIED as Task 16 marked it.
- `Lane::all()` untouched.

## Verification
- `cargo test -p necro-vm --lib genesis`: 108 passed.
- `cargo test -p necro-vm --test genesis_programs`: 3 passed (cpu, pad, z80_bus).
- full `cargo test -p necro-vm`: all passed (366 lib tests plus every integration test).
- clippy: no warnings in genesis files. rustfmt run on my files only.
