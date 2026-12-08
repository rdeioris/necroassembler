# PlayStation GTE — design

Date: 2026-12-07. Builds on the PlayStation cycle debugger
(`2026-12-07-psx-cycle-debugger-design.md`).

## Goal

The debugger's PlayStation machine stops at the first GTE (COP2) instruction. This adds the whole
GTE: every register, every command, bit-exact results and FLAG, and each command's cycle count, so
3D programs run in the debugger and the time the CPU waits for the GTE shows up like every other
stall.

Out: the GTE's internal sequencing inside a command (nobody has published it). A command runs in one
step and then keeps the GTE busy for its documented cycle count; nothing outside the GTE can tell the
difference.

## Structure

`crates/necro-vm/src/psx/cpu/gte/`, owned by the CPU like the instruction cache and the write
buffer:

- `mod.rs` — the `Gte` component: 32 data and 32 control registers, `read(reg)`/`write(reg, v)` for
  the CPU's transfers, `command(word) -> cycles`, the busy countdown, and save/restore.
- `math.rs` — the arithmetic every command shares: 44-bit multiply-accumulate into MAC1–3 with the
  overflow flags, the `sf` shift (0 or 12), saturation into IR1–3 (with the `lm` bit), MAC0, the
  colour FIFO, SZ3/OTZ and SXY with their flags, and the perspective divide.
- `commands.rs` — the 22 commands on top of `math.rs`.

### Registers

The data registers (cop2r0–31) and the control registers (cop2r32–63), with the quirks programs
rely on:

- 16-bit registers (VZ0–2, IR0–3, the matrices' elements, H, DQA, ZSF3/4) read sign-extended,
  except where hardware zero-extends (SZ0–3 and OTZ).
- H reads back sign-extended even though it is unsigned (the known hardware bug).
- SXY0–2 are a 3-entry FIFO; writing SXYP (r15) pushes onto it; reading SXYP reads SXY2.
- SZ0–3 are a 4-entry FIFO; RGB0–2 a 3-entry colour FIFO.
- IRGB (r28) written sets IR1–3 from 5-bit colour fields (×80h); IRGB and ORGB (r29) read as the
  saturated 5-bit packing of IR1–3.
- LZCS (r30) written sets LZCR (r31) to the count of leading bits equal to LZCS's sign bit.
- RT33, L33, LR3 and the other matrices' odd last elements are 16-bit; writing their 32-bit
  control register keeps only the low half where hardware does.
- FLAG (r63): bits 12–30 as set by commands; bit 31 is the OR of bits 13–18 and 23–30 (the error
  bits); writing FLAG keeps bits 12–30 only.

### Commands

The command word's fields: `sf` (bit 19), `mx` / `v` / `cv` (MVMVA's matrix, vector and translation,
bits 17–18, 15–16, 13–14), `lm` (bit 10) and the function (bits 0–5). FLAG is cleared at the start
of every command.

| Function | Command | Cycles |
|---|---|---|
| 01h | RTPS | 15 |
| 06h | NCLIP | 8 |
| 0Ch | OP | 6 |
| 10h | DPCS | 8 |
| 11h | INTPL | 8 |
| 12h | MVMVA | 8 |
| 13h | NCDS | 19 |
| 14h | CDP | 13 |
| 16h | NCDT | 44 |
| 1Bh | NCCS | 17 |
| 1Ch | CC | 11 |
| 1Eh | NCS | 14 |
| 20h | NCT | 30 |
| 28h | SQR | 5 |
| 29h | DCPL | 8 |
| 2Ah | DPCT | 17 |
| 2Dh | AVSZ3 | 5 |
| 2Eh | AVSZ4 | 6 |
| 30h | RTPT | 23 |
| 3Dh | GPF | 5 |
| 3Eh | GPL | 5 |
| 3Fh | NCCT | 39 |

The cycle counts come from psx-spx and live in `timing.rs` as `GTE_CYCLES`, like every other timing.
Function 00h runs RTPS and 1Ah runs DCPL (as in MAME and DuckStation), with the real command's
cycles (ESTIMATE: psx-spx gives no count for them). Any other function that is no command changes
nothing but FLAG (cleared) and takes 1 cycle (ESTIMATE).

The divide (RTPS/RTPT): `H * 20000h / SZ3`, rounded, computed the way hardware does it — the
unsigned Newton–Raphson reciprocal with its 257-entry table — and limited to 1FFFFh with the divide
overflow flag (bit 17) when `H >= SZ3 * 2`. Bit-exact results depend on this; a plain division is
not enough.

MVMVA's undocumented `cv=2` (the far-colour vector) case follows psx-spx: the result uses only the
last two products, with the first product still setting the flags.

## The CPU and the GTE

- `mfc2` and `cfc2` load a CPU register with the same one-instruction load delay as `lw`; `mtc2`
  and `ctc2` write the GTE register at the instruction's write-back.
- `lwc2` and `swc2` use the normal memory path (cache, write buffer, bus, scratchpad), so they appear
  in memory breakpoints, the bus lane and the write buffer like `lw`/`sw`.
- With SR's CU2 bit clear, any COP2 instruction raises "coprocessor unusable" (CE = 2), as now.
- **Busy.** A command keeps the GTE busy for its cycle count, starting when it leaves the ALU stage.
  A new command, `mfc2`, `cfc2` or `swc2` reaching the ALU stage while the GTE is busy stalls the
  pipeline with the new stall cause `Stall::Gte` ("GTE busy"), the same way `mflo` waits for the
  multiplier. `mtc2`, `ctc2` and `lwc2` don't wait. psx-spx doesn't settle that last point; it is
  marked ESTIMATE in `timing.rs`.
- The "GTE instruction at …: not emulated yet" halt, `Cpu::gte` and its messages are removed.

## The debugger

- **A GTE lane** (`Lane::Gte`, after the pipeline lanes) shows each command as a run for as long as
  the GTE is busy, labelled with its name and fields (`RTPT sf=1 lm=0`, `MVMVA rt*v0+tr`). Transfers
  are not on it; they are CPU instructions.
- **Stall cause** "GTE busy" in the pipeline panel and the stall lane.
- **State JSON** gets a `gte` object: the 64 registers by name, FLAG decoded into its named bits,
  and the busy countdown. The playground shows it in a GTE panel, beside the GPU's.
- **Search** finds GTE commands by kind ("gte") and text, like other runs.
- The playground and README stop saying the GTE isn't emulated.

## Testing

1. **Hardware cases (ps1-tests).** `tools/vm/import-gte-tests.py` fetches
   `https://github.com/JaCzekanski/ps1-tests` at a pinned commit, parses `gte/test-all/tests.c`
   (1,150 cases: input registers, a command, expected registers) and writes
   `crates/necro-vm/tests/data/gte-test-all.bin`, committed with the repository's MIT `LICENSE` and
   a README naming the source and commit. `crates/necro-vm/tests/gte_hardware.rs` runs every case
   and compares all 64 registers, FLAG included, listing the first failures by case number, command
   and register. The repository says its results are meant to be verified against a real console
   but doesn't say how they were produced; MAME (2.) cross-checks them.
2. **MAME.** `tests/vm/psx/gte.s` runs every command with fixed edge cases (saturation at each
   limit, MAC overflow both ways, divide overflow, SZ3 = 0, `sf`/`lm` combinations, every MVMVA
   matrix/vector/translation) and with inputs from a seeded random generator, storing the result
   registers and FLAG in RAM. `compare.py` checks the instructions executed and the RAM against MAME
   on the build box, as for the other test programs. The `cube` and `gte` examples join the MAME
   comparison too.
3. **By hand.** Unit tests in `gte/` with a few cases per command worked out from psx-spx's
   formulas, so a failure points at the formula; plus the register quirks above.
4. **Timing.** Unit tests: each command keeps the GTE busy for its table count; `mfc2` right after
   RTPT stalls for the remaining cycles with `Stall::Gte`; `mtc2` during a command doesn't stall.
   The examples test now requires every PlayStation example to run its 2 frames with no stop at all.

## Decided while planning

- A GTE command in the ALU stage when an interrupt is taken still runs, and EPC points at it
  (psx-spx, "Interrupts vs GTE Commands"; DuckStation does the same).
- A command executes in its ALU cycle and keeps the GTE busy for the next N cycles (ESTIMATE).
- MTC2, CTC2 and LWC2 write the GTE at write-back; MFC2 and CFC2 read it at MEM with a load delay;
  SWC2 reads it at ALU. IRGB's extra delay is not modelled.
- SZ3 is the unshifted z SAR 12 for both sf values; the hardware cases agree.
- The MVMVA label carries sf and lm like the others: `MVMVA rt*v0+tr sf=1 lm=0`.
