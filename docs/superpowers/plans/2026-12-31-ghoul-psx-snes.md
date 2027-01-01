# Ghoul on the PlayStation and the Super Nintendo — Implementation Plan

> Implement task by task. Each task ends with its tests passing and a commit.

**Goal:** a `.ghoul` source compiles for `psx` and `snes` from the `necro` command, the playground and VS Code, with an
example game, a guide section and tests for each.

**Spec:** `docs/superpowers/specs/2026-12-31-ghoul-psx-snes-design.md` (binding), on top of
`docs/superpowers/specs/2026-12-30-ghoul-language-design.md`. Where this plan and a spec disagree, the spec wins and the plan
is corrected in the same commit.

**Branch:** `claude/ghoul-psx-snes-d6356a`. Phases 1 to 3, and 4 to 6, can each be merged on their own.

## Global constraints

Those of `2026-12-30-ghoul-language.md`, and:

- **No magic.** The compiler adds only what the two specs list. A task that finds it needs more stops and asks the user.
- The six existing targets give the same assembly as before, byte for byte, for every example and random program.
- The Super Nintendo's CPU is the only thing added to `necro-vm`. Its existing machines don't change.
- Builds, Docker tools and MAME run on the build box, in `~/necro-build-ghoul-psx-snes`, with at most `-j 6`.

## Interfaces

```rust
// target.rs — what the checker, the evaluator and the lowering ask of a CPU, instead of its name
pub enum Cpu { M68000, Mos6502, Mips, W65816 }
impl Cpu {
    pub fn pointer_size(self) -> u32;      // near pointers and `addr`
    pub fn big_endian(self) -> bool;
    pub fn align(self) -> u32;             // the most a number is aligned to: 2, 1, 4, 1
    pub fn fixed_locals(self) -> bool;     // no recursion, nothing shared with a handler
    pub fn index(self, last: i64) -> Width;// the width an index into something of that size is worked out in
}

// backend/color.rs — the graph colouring of the 68000 backend, for any CPU
pub struct Step { reads: Vec<u32>, writes: Vec<u32>, copy: Option<(u32, u32)>, beside: Vec<u32>, span: Span }
pub struct Block { steps: Vec<Step>, next: Vec<usize>, end_uses: Vec<u32>, depth: u32 }
pub struct Node { class: u8, pin: Option<u32>, local: Option<usize>, kept: bool }
pub struct Shape { real: Vec<Node>, nodes: Vec<Node>, blocks: Vec<Block>, colors: Vec<Vec<u32>> /* by class */ }
pub fn color(s: &Shape) -> Result<Vec<u32>, Fail>;
pub enum Fail { Spill(Vec<u32>), Clash { .. }, TooMany }

// ir.rs
Op::CopyMemory { to, from, len, align: u32 }   // was `even: bool`
```

## Phase 1 — the shared middle

### Task 1: What a CPU is like
`target.rs`, `check/{mod,asm,calls,stmt}.rs`, `emit.rs`, `eval.rs`, `lower.rs`, `ir.rs`, `lexer.rs`. Alignment up to 4, `fixed_locals`,
and a table for each CPU of register names, comments, number prefix and data directives. `asm` blocks are read knowing the
target's comments: `#` on MIPS, where `;` separates instructions.

### Task 2: The shared allocator
`backend/color.rs` out of `backend/m68k/alloc.rs`. **Done:** the assembly of 2,000 random programs and every example is unchanged.

## Phase 2 — the PlayStation's compiler

### Task 3: The target
`target.rs`: memory, the vector `$80000080`, every register with its width and access, with the tests the other targets have.

### Task 4: Instructions — `backend/mips/{ins,select}.rs`
- One `Ins` is one or two machine instructions. Block 0 is the compiler's own: parameters and constants kept in registers.
- **Widths.** A register holds a value's low bits; what is above is known only as a range. A use that needs the value extended
  asks whether the range says it is already, and only otherwise extends it. Calls, returns and `asm` blocks always need it.
- **Constants and addresses** that take `lui` are shared inside a block, and kept for the whole function where loops use them.
- Variables within 64 KB of `$gp` take one instruction.

### Task 5: Registers, frames and calls — `backend/mips/{alloc,mod}.rs`
Colouring through the shared module, values without a register on the stack, arguments in `a0`-`a3` then on the stack,
`s0`-`s7` and `fp` saved by whoever uses them, clashes of pins reported as on the 68000.

### Task 6: Delay slots — `backend/mips/schedule.rs`
Works on what each machine instruction reads, writes and touches in memory, within one source line. Never a load in a branch's slot.
Load, `HI`/`LO`, and the edges of `asm` blocks get `nop` where nothing fits.

### Task 7: The program — `backend/mips/program.rs`
Header, clearing and initial values, handler entry and exit with the GTE step, data, variables with the largest last, errors when
memory runs out. Checks on `asm`: writes to kept registers, a block ending in a branch.

### Task 8: Tests and the command line
Random programs, interrupts after each instruction, order of accesses, pinned instructions and costs on `necro-vm`'s R3000; whole
programs in `crates/ghoul/tests/psx.rs`; a handler that interrupts GTE commands; `necro --target psx x.ghoul`.
**Done:** 100,000 random programs pass on the build box.

## Phase 3 — the PlayStation everywhere

### Task 9: Example, guide, playground, VS Code
`examples/ghoul/<name>.psx.ghoul` with its picture pinned and compared with MAME; a section in `docs/ghoul.md`; a starter in the
playground with breakpoints and stepping; a VS Code project in its tests.

## Phase 4 — a 65816 for tests

### Task 10: `crates/necro-vm/src/w65816`
The CPU alone, an instruction at a time, over a bus trait: native and emulation modes, every instruction, NMI and IRQ. Checked
against published vectors with a script beside the other three in `tools/vm`; a few cases of our own in the normal tests.

## Phase 5 — the Super Nintendo's compiler

### Task 11: `far`
Lexer, parser, types, checker, evaluator, lowering: `*far T`, `in far`, `@` past `$FFFF`, `as` from near to far and to `u32`. A far
pointer is a 32-bit value whose arithmetic touches only the low half.

### Task 12: The shared parts of the 6502
`prepare.rs` and the placing of locals move out of `backend/mos6502` for both. **Done:** the 6502's assembly is unchanged.

### Task 13: The backend — `backend/w65816`
Selection on A, X and Y with their contents and A's width tracked; `REP` and `SEP` written only where the width changes, all 16 bits at
calls, returns and `asm` blocks; far accesses; routines for multiplying and dividing, a copy for handlers; handlers as the spec says.

### Task 14: The program, the command line, the tests
LoROM header, vectors, banks; tests as in Task 8 on the 65816 of Task 10; whole programs in MAME.
**Done:** 100,000 random programs pass on the build box.

## Phase 6 — the Super Nintendo everywhere

### Task 15: Example, guide, playground, VS Code
As Task 9, without running or debugging in the playground and VS Code. The picture and the pad are checked in MAME.

## As built

What turned out different:

- **Widths.** What a narrow value leaves above its bits is worked out once for the R3000 and the 65816, in `backend/widths.rs`.
  On the 65816 a byte's home is two bytes, and the upper one holds something only where a use needs it (`w65816/demand.rs`).
- **Reads of variables.** The 65816 may read the byte after an 8-bit variable with it, in 16-bit mode. Accesses through pointers and
  to registers and `@` variables are exact.
- **Testing whole SNES programs.** Besides MAME, `crates/ghoul/tests/common/snes.rs` has what the sample and the example use of the
  console (video memory, sprites, DMA, the NMI and the pad) around the 65816, so that they run in `cargo test`. It draws nothing:
  the picture was checked in MAME.
- **Random programs** found two mistakes that the chosen ones missed: 128 taken from a byte whose upper half counts, and blocks
  that only go round one another. The second was also in the 6502's output, as an endless loop that took a few bytes
  more than it had to.
- **The pad's pair** is `PAD` and not `JOY1` in the examples, as `JOY1` is a register of the NES and VS Code colours Ghoul the same for
  every machine.
