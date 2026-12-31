# Ghoul language — Implementation Plan

> **For agentic workers:** implement task by task. Each task ends with its tests passing and a
> commit. A reviewer checks each task against this plan and the spec before the next starts.

**Goal:** a `.ghoul` source compiles to readable necroassembler source and then to a ROM or program for
`genesis`, `amiga`, `nes`, `c64`, `atari2600` and `apple2`, from the `necro` command, the playground and
VS Code, and is debugged in its own source lines.

**Architecture:** a new crate, `crates/ghoul`: lexer, parser, checker, three-address code, a small
optimiser, and one backend per CPU that writes text. It never assembles; callers pass the text to
`necroassembler`. The assembler gains one directive, `.srcline`, which carries Ghoul's lines into the
listing, and the debuggers follow it.

**Tech stack:** Rust with no new outside dependencies, plain ES modules (`web/`, `editors/vscode/`).

**Spec:** `docs/superpowers/specs/2026-12-30-ghoul-language-design.md` (binding). Where this plan and
the spec disagree, the spec wins and the plan is corrected in the same commit.

**Branch:** `claude/game-dsl-000a79`. Phases A to F can each be merged on their own.

## Global Constraints

- Commits: high-level, human-readable messages; never a `Co-Authored-By` or other trailer.
- Never commit `media/`, `.superpowers/`, `target/` or `web/pkg/`; never `git add -f`. Do not push.
- Never run a bare `cargo fmt`; format only touched Rust files with
  `rustfmt --edition 2021 --config max_width=120,use_small_heuristics=Max <files>`, never on `lib.rs` or
  a parent `mod.rs` it would recurse from.
- **No magic.** The compiler adds only what the spec lists under "What the compiler adds". A task that
  finds it needs more stops and asks the user.
- Generated assembly, examples and docs use necroassembler's own syntax (no GNU-as directives).
- Existing sources assemble to the same bytes, and every existing test and pinned hash stays.
- `necro-vm`'s machines don't change. Only `session.rs` and the debugger around it do, in Phase E.
- An error or warning that the spec describes gets a test with its exact text and position.
- Long builds, Docker tools and emulator comparisons run on the build box,
  `ssh roberto@192.168.173.111`, in a working directory of their own, `~/necro-build-ghoul`.

## Interfaces

These names are used across tasks; change them here first.

```rust
// crates/ghoul/src/lib.rs
pub struct Compiled { pub asm: String, pub warnings: Vec<Diagnostic>, pub files: Vec<String> }
pub fn compile(name: &str, source: &str, target: &str, defines: &[(String, i64)],
               fs: &dyn FileProvider) -> Result<Compiled, Failure>;   // necroassembler's Failure
pub fn supports(target: &str) -> bool;

// ir.rs — one function's code, naming no CPU
pub enum Width { B1, B2, B4 }
pub struct Temp(pub u32);                   // may be read narrower than it was written, never wider
pub enum Value { Temp(Temp), Const(i64), Addr(Symbol, i64) }        // Addr: a symbol plus an offset
pub enum Base { Symbol(Symbol), Fixed, Pointer(Temp), Slot(usize) } // Slot: a local in memory
pub struct Place { base: Base, index: Option<(Temp, Width)>, offset: i64, most: i64 }
                                            // the index is in bytes; `most` is the largest it can be
pub enum Op {
    Bin { op: BinOp, width: Width, signed: bool, dst: Temp, a: Value, b: Value },
    MulWide { signed: bool, dst: Temp, a: Value, b: Value },        // 16 by 16 bits, 32 of result
    Neg, Not, Copy { width: Width, dst: Temp, a: Value },
    Widen { from: Width, to: Width, signed: bool, dst: Temp, a: Value },
    Fresh { dst: Temp },                                            // a local with no value yet
    AddressOf { dst: Temp, place: Place },
    Load { width: Width, dst: Temp, from: Place },                  // always kept, always in order
    Store { width: Width, to: Place, a: Value },                    // always kept, always in order
    CopyMemory { to: Place, from: Place, len: u32, even: bool },    // struct and array assignment
    Call { func: usize, args: Vec<(Value, Width)>, dst: Option<Temp> },
    Asm { block: usize, locals: Vec<(usize, Temp)> },
}
pub enum End { Jump(usize), Branch { cond: Cond, yes: usize, no: usize }, Return(Option<(Value, Width)>) }

// backend/{m68k,mos6502}: a whole program, to text; lib.rs calls the one for the target's CPU
pub fn program(p: &Program, code: &[Option<Function>], e: &mut Emitter) -> Result<(), Vec<Diagnostic>>;

// target/mod.rs
pub struct Target {
    pub name: &'static str, pub cpu: CpuKind,
    pub registers: &'static [Register],      // name, address, width or addr, access (R, W, RW)
    pub vectors: &'static [Vector],          // address, where it is held, what has been pushed already
    pub regions: &'static [Region],          // code, variables, zero page, chr
    pub cartridge: &'static [&'static str],  // accepted fields
}
```

---

## Phase A — the assembler

### Task 1: `.srcline` and the listing's origin

**Files:** `crates/necroassembler/src/{asm.rs,directives.rs,parse.rs,motorola.rs}`,
`crates/necro-cli/src/main.rs`, `crates/necro-wasm/src/lib.rs`, `crates/necro-py/src/lib.rs` (compiles
unchanged), README's directive table.

- `.srcline "file", n` sets the origin of the statements after it; `.srcline` alone clears it. It emits
  nothing and gets no listing entry. It works in Motorola syntax too.
- `ListingEntry` gains `origin: Option<Span>`. Its file is an index into `Output::files`, where origin
  names are appended after the assembler's own; column 1, length 0.
- An error or warning in mapped code has the origin as its span and the assembly's position as the first
  `expanded_from`. This covers errors found while parsing as well as in the passes.
- The CLI's `--listing` appends ` <- file:line` to a mapped entry. `assemble()` in WASM adds
  `originFile` and `originLine` to one.
- Tests: mapping over several files, cleared mapping, a parse error and a range error in mapped code, a
  macro expanded in mapped code, the Amiga's sections, and `.line` still a local label.
- **Done:** `cargo test --workspace` passes; every example assembles to the same bytes
  (`node tools/docs/build.mjs --check`).

## Phase B — the front end

### Task 2: The crate, the lexer and the syntax tree

**Files:** create `crates/ghoul/{Cargo.toml,src/lib.rs,src/lexer.rs,src/ast.rs}`; the workspace
`Cargo.toml`.

- Tokens: names, `0x`/`0b`/decimal numbers with `_`, `$` addresses, characters, strings, operators
  (`->`, `..`, `@` included), newlines. Comments are dropped but lines are counted.
- A newline ends a statement unless a bracket is open or the line's last token is an operator.
- An `asm { ... }` body is one token holding its raw text and first line. The matching brace is found
  while skipping necroassembler's comments, strings and character constants, so `; }` doesn't end it.
- Tests: every token, numbers out of range, the newline rule, braces inside `asm` comments and strings.

### Task 3: The parser

**Files:** `src/parser.rs`.

- Everything in the spec's language section: `cartridge`, `use`, `struct`, `const`, `let`, `fn`,
  `interrupt`, all statements and expressions, `in` places and pins, `@` addresses.
- Precedence, tightest first: postfix (`->`, `.`, `[]`, calls), unary, `as`, `* / %`, `+ -`, `<< >>`, `&`,
  `^`, `|`, comparisons, `&&`, `||`. Comparisons don't chain.
- `use` reads through the `FileProvider`, each resolved file once.
- After an error, parsing goes on at the next statement or top-level item, so one run reports several.
- `Name { ... }` in an `if`, `while` or `for` header starts the body, not a struct value; a struct value
  there needs parentheses.
- Tests: a tree dump per construct, each precedence level, recovery, the three programs of the appendix
  kept in `crates/ghoul/tests/programs/`.

### Task 4: Targets and their registers

**Files:** `src/target/{mod.rs,genesis.rs,amiga.rs,nes.rs,c64.rs,atari2600.rs,apple2.rs}`.

- The tables in the spec: vectors, regions, cartridge fields, and every predefined register with its
  width and access. On the Amiga, addresses are `CUSTOM` plus the assembler's offset; `xxxLC` and `xxxPT`
  are `*addr`. Offsets that are not registers, such as library calls, are left out.
- Access follows `docs/reference`. A name used both ways at one address, such as the NES's `JOY2`, is RW.
- Tests: every entry agrees with `Platform::symbols()` in name and value, and every symbol is in the
  table or in a list of those left out with the reason.

### Task 5: Names, types and constants

**Files:** `src/check/{mod.rs,types.rs,consts.rs}`, `src/hir.rs`.

- Produces the checked tree: every expression with its type, every name resolved, every `as` explicit.
- Struct layout and padding per CPU; `sizeof`, `offsetof`; the type of a bare number and of a `for`
  range; `$` against `0x`; pointers to `addr`; `.` against `->`; no struct parameters or results.
- Constants: operators and other constants in any order, cycles reported; a function call in one is an
  error. `-D` defines a constant, which the source can't declare again.
- Register constants: wrong access is an error, `*PPUCTRL |= 0x80` included.
- Tests: one source per error in the spec, plus layout tables for both CPUs.

### Task 6: Functions, handlers and `main`

**Files:** `src/check/calls.rs`, `src/check/asm.rs`.

- `main` exists, has no `return`, and ends in a `while true` with no `break`.
- Handlers: a vector the target has, one per vector, no call to a handler. On `atari2600` and `apple2` the
  error says why.
- The call graph: unused functions marked. For the 6502, recursion and a function reachable from a handler
  and from code it can interrupt are errors naming the callers. An NMI handler can interrupt an IRQ one.
- `asm` blocks: names found with `necroassembler::lexer` and resolved, with the CPU's registers and
  mnemonics winning; labels must be local; on the 68000, a write to a register that must be kept and
  isn't saved is an error (the destination operand, `movem` included, checked by name).
- A function named in an `asm` block counts as used and called.
- Tests: each rule both ways.

### Task 7: The evaluator

**Files:** `src/eval.rs` (`#[doc(hidden)] pub`).

- Runs a checked program without `asm`, hardware or handlers, on a byte array laid out as the target lays
  out memory, and returns the top-level variables' bytes. A step limit stops endless programs; reaching
  `main`'s final loop ends the run.
- It records every read and write of top-level variables and through pointers, in order.
- Tests: every operator at every width with edge values, both byte orders, structs, pointers, loops.
- **Done:** Phase B compiles nothing yet, but `ghoul::check` accepts the three programs of Task 3.

## Phase C — the 68000

### Task 8: Three-address code and the optimiser

**Files:** `src/{ir.rs,lower.rs,opt.rs}`.

- Lowering keeps every load and store the source asks for, in order. `x += 1` on a top-level variable is
  a load, an add and a store that a backend may join into one instruction with the same accesses.
- The optimiser folds constants, propagates copies, drops unused temporaries and empty blocks, and turns
  multiplying and dividing by powers of two into shifts, with the rounding right for signed division. It
  works on temporaries only and never touches `Load`, `Store`, `CopyMemory`, `Call` or `Asm`.
- Tests: text dumps of small functions; an IR interpreter in the tests gives the same results and the same
  access record as Task 7's evaluator, before and after optimising.

### Task 9: Emitting assembly

**Files:** `src/emit.rs`.

- Writes instructions, labels, data and comments with one layout, `.srcline` before each change of line,
  and the source line as a comment above its code.
- Names: kept, with `_` added on a clash with a register, mnemonic or predefined name.
- `asm` blocks: names replaced by their places through the lexer's positions, the rest untouched, each
  line mapped to its own source line. Lines are indented so that Motorola syntax never reads one as a
  label; labels need their colon.
- `asm` data: the block, then an `.assert` that it filled the type, with a message naming the constant.
- Tests: names that clash, comments and strings left alone in `asm`, positions of errors inside a block.

### Task 10: 68000 instruction selection

**Files:** `src/backend/{mod.rs,m68k/select.rs}`.

- IR to 68000 instructions over unlimited registers, split into data and address ones: addressing modes
  for fields, indexes and constants; `addq`, `subq`, `moveq`; joining a load, an operation and a store on
  the same place into one memory instruction; compare and branch, signed and unsigned.
- A joined instruction must make the accesses the source asks for. `clr` and `Scc` on memory are not used,
  as the 68000 reads before writing with them.
- `mulu`, `muls`, `divu`, `divs` where they fit; runtime routines for 32-bit multiply and divide, written
  in necroassembler source in `m68k/runtime.s` and included only when used.
- Tests: expected instructions for a table of small functions.

### Task 11: 68000 registers, frames and calls

**Files:** `src/backend/m68k/{alloc.rs,frame.rs,peephole.rs}`.

- Linear scan over live ranges. `d0`, `d1`, `a0`, `a1` don't survive a call or an `asm` block; `d2`-`d7`
  and `a2`-`a6` are saved by the function that uses them.
- Locals named in an `asm` block get a register that survives calls, or an error saying how many are
  needed. Pinned locals, parameters and results keep their register, and a clash names both places.
- Arguments: the first two numbers in `d0`-`d1`, the first two pointers in `a0`-`a1`, the rest on the
  stack. Results in `d0`, or `a0` for an address. Locals whose address is taken live in the frame.
- Handlers save what they and the functions they call use, and end with `RTE`.
- The peephole removes register moves to themselves, reloads of spilled locals and jumps to the next line.
- Tests: programs that need spilling, deep calls, every argument pattern.

### Task 12: The Mega Drive

**Files:** `src/target/genesis.rs`, `crates/ghoul/tests/{common/mod.rs,genesis.rs}`.

- The vector table, header, code from `$000200`, constant data, variables from `$FF0000`, the start code
  exactly as the spec lists it, and one shared loop for vectors without a handler.
- Running out of a region is an error with the excess and the largest users.
- Tests in necro-vm (a dev-dependency): programs that write results to RAM and end with `$600D`, as
  `tests/vm/genesis` does; the vblank handler; the sprite example's picture.
- **Done:** the moving sprite runs in necro-vm, with its picture looked at and pinned.

### Task 13: The command line

**Files:** `crates/necro-cli/{Cargo.toml,src/main.rs}`.

- A `.ghoul` input is compiled, then assembled. `--asm FILE` writes the generated assembly, also when
  assembling it fails. `-D`, `-I`, `--symbols` and `--listing` work. An unsupported target is an error
  listing those that are.
- An assembler error at a line with no origin is reported as a compiler bug, with the assembly's position.
- Tests: the command on a good program, a Ghoul error and an error inside `asm`.

### Task 14: The Amiga

**Files:** `src/target/amiga.rs`, `crates/ghoul/tests/amiga.rs`.

- One chip RAM code hunk with the code and constants, one chip RAM bss hunk with the variables and stack.
  `const` data starts at even addresses.
- The handler is stored by the program; `*LEVEL3 = vblank` needs the relocation the assembler already does.
- Tests: results in RAM, the copper example's picture on several frames, supervisor entry as in the spec.

### Task 15: Random programs and interrupts on the 68000

**Files:** `src/backend/m68k/tests.rs`.

- A generator, seeded and with no outside crate, writes valid programs: expressions at every width,
  nested control flow, calls, arrays, structs and pointers, no undefined results. Final memory must match
  the evaluator's, and the machine's accesses to the program's variables must match its record.
- A short run in the normal tests; a long one, `#[ignore]`d, on the build box. A failing seed becomes a
  test.
- Interrupts: a program whose handler uses every register runs with a growing delay before `main`'s work,
  until the interrupt has landed on every instruction of a loop. Results never change.
- Pinned bytes and cycles for five functions: a struct update, an array loop, a 32-bit sum, a multiply, a
  handler.
- **Done:** 100,000 random programs pass on the build box.

## Phase D — the 6502

### Task 16: 6502 memory for locals

**Files:** `src/backend/mos6502/alloc.rs`.

- Fixed addresses for locals, temporaries and parameters, shared between functions that are never active
  together, from the call graph. `main` and each handler have separate areas.
- Zero page order: pointers that are followed (required), `in zp`, then by uses weighted by loop depth.
- The deepest stack of `main` plus the handlers that can nest, kept free of variables on the Atari 2600.
- Tests: sharing, two handlers, zero page full of pointers, the Atari 2600's 128 bytes running out.

### Task 17: 6502 instruction selection

**Files:** `src/backend/mos6502/{select.rs,state.rs,peephole.rs,runtime.s}`.

- One byte at a time, low byte first. The state tracks which local or constant A, X and Y hold; it
  forgets them at labels, calls and `asm`. Top-level variables and pointers are always reloaded.
- Indexed addressing for arrays and arrays of small structs, `(zp),Y` for pointers, `INC`/`DEC` on memory
  only for variables the compiler placed: the 6502 writes twice, so never through pointers or on `@` variables.
- 16-bit increments, compares and branches, signed compares through V, branches out of range inverted
  over a `JMP`.
- Runtime routines for multiply, divide and variable shifts; a handler's use gets its own copy.
- Arguments: the first `u8` in A, the second in X. Pins to A, X and Y with the clash error.
- Tests: expected instructions for the table of functions of Task 10.

### Task 18: The NES

**Files:** `src/target/nes.rs`, `crates/ghoul/tests/nes.rs`.

- `cartridge` with `prg_roms` 1 or 2, `chr_roms`, `mirroring`; `in chr` data after the program; vectors.
- The start code and output match the appendix's NES listing: `CLD`, stack, variables, `main`
  running straight on, an unused handler loop, the vector table.
- Tests: results in RAM, the NMI, a sprite example with OAM DMA from `@ $0200`, its picture pinned.

### Task 19: The Commodore 64

**Files:** `src/target/c64.rs`, `crates/ghoul/tests/c64.rs`.

- `.basic_sys` start, variables after the program, `const ... @` data at its address.
- Handlers for `CINV` (registers already pushed), `NMINV` (not pushed), `$FFFE` and `$FFFA`.
- Tests: all four handlers with the stack and registers checked, a raster interrupt example.

### Task 20: The Atari 2600 and the Apple II+

**Files:** `src/target/{atari2600.rs,apple2.rs}`, `crates/ghoul/tests/{atari2600.rs,apple2.rs}`.

- The 2600: 4 KB at `$F000`, 128 bytes shared with the stack, a kernel written in `asm` that uses the
  program's variables. The Apple II+: program at `$0803`, variables from `$6000`, the hi-res warning.
- Tests: an example each, pictures pinned; the 2600's lines stay at 262 a frame.

### Task 21: Random programs and interrupts on the 6502

- Task 15's generator and tests on the 6502: random programs on the NES, interrupts on the NES (NMI) and
  the C64 (each vector), and the same five pinned functions.
- **Done:** 100,000 random programs pass on the build box.

## Phase E — the playground

### Task 22: Lines from the origin

**Files:** `crates/necro-vm/src/session.rs`, `crates/necro-wasm/src/{debugger.rs,lib.rs}`,
`web/debugger.js`.

- `session::Line` carries the optional origin. The state gives the running instruction's assembly line and
  its origin.
- A breakpoint on a Ghoul line covers the first address of each separate run of that line's code. Step
  Over and Step Out are unchanged; a new step by line runs until the origin's line changes.
- WASM exposes `compile_ghoul(source, target, files, options)`, returning `{ ok, asm, warnings }` or
  diagnostics in the shape `assemble` uses.
- Tests: a line split in two runs, a loop, a line with no code, programs with no origin unchanged.

### Task 23: Editing and debugging Ghoul in the playground

**Files:** `web/{app.js,index.html,debugger.js}`, `web/tools/highlight.js`, `tools/web/tests/`.

- `.ghoul` files in the project; the editor's colouring; errors as you type at their Ghoul position.
- An Assembly view of the generated source, read-only, tinted beside the Ghoul line while debugging.
- A starter program for each supported target, and the examples in the list; the choice is not offered for
  other targets.
- Tests: compile, an error, a breakpoint on a line, the running line in both views.
- **Done:** checked in a browser on `genesis` and `nes`, and `node tools/web/run_tests.mjs` passes.

## Phase F — VS Code, examples and documentation

### Task 24: VS Code

**Files:** `editors/vscode/{package.json,extension.js,debug.js}`, `src/core.mjs`, `dap/`, `syntaxes/`,
`language-configuration/`, `tools/editors/`.

- The `ghoul` language: colouring with the assembler's inside `asm`, comments, brackets, diagnostics as
  you type, the build command, and launching a `.ghoul` program with breakpoints and line steps.
- **Done:** `test.mjs`, `test-debug.mjs` and `test-panel.mjs` pass with a Ghoul project in each.

### Task 25: Examples and reference emulators

**Files:** `examples/ghoul/`, `tools/vm/compare.py`, `tools/vm/compare_a2600.py`.

- One commented game-like example per machine, each doing its machine's setup in the open.
- The comparison tools accept `.ghoul`. The Mega Drive, Amiga, NES and Atari 2600 examples run against the
  reference emulators on the build box; differences are explained or fixed.

### Task 26: Documentation

**Files:** `docs/ghoul.md`, `README.md`, `editors/vscode/{README.md,CHANGELOG.md}`.

- The language with an example for each feature; each machine's vectors, memory and setup; what the
  compiler adds; masking interrupts around values changed in several steps; copying into locals for speed.
- Every program in the document is compiled by a test.

## Settled here

Details the spec leaves open, chosen while planning:

- A struct value in an `if`, `while` or `for` header needs parentheses (Task 3).
- Labels in `asm` blocks need their colon, on the 68000 too (Task 9).
- A local declared without a value holds whatever was there; reading it before any assignment that the
  checker can follow is an error. Being named in an `asm` block counts as an assignment (Task 5).
- The 6502's `INC` and `DEC` write twice. They are used on variables the compiler places in RAM, and
  never through pointers or on `@` variables, which may be hardware (Task 17).
- A constant without a type, `const N = 3` or `-D N=3`, is a bare number: it takes the type of where it
  is used, as `3` would. `const A = $C000` is an `addr` (Task 5).
- On the 6502, a variable the compiler places can change a byte at a time: `x += y` reads and writes its low
  byte, then its high byte. `x += 1` on 16 bits is `INC`, `BNE`, `INC`, which leaves the high byte alone when
  it doesn't change. An `@` variable, a register or a pointer is always read whole, then written whole (Task 17).
- On the 6502, a write through a plain pointer to one byte is `STA (p,X)`, which makes no other access. A write
  with an index or an offset is `STA (p),Y` or `STA table,X`, where the CPU itself reads an address first; no
  instruction does without (Task 17).
- A handler is taken not to interrupt itself. An NMI can interrupt an IRQ, so the two share no memory (Task 16).
- An `asm` block can't use a local pinned to a 6502 register: it says `X`, as the local is nowhere else (Task 17).
- `~` of a bare number fits an unsigned type that holds the number: `x & ~0x0F` works on a `u8` (Task 5).
- A local can't have the name of a top-level one or of another local in reach. A program's name may be
  one of the machine's registers; the register is then out of reach, and `asm` can't use the name (Task 5).
- Initial values and constants can also hold addresses: `&ball`, `&tiles[16]`, a handler's name (Task 5).
- In `a..b` both bounds are worked out once, before the loop, and `i` can't be assigned. A handler's name
  is a value of type `addr`; a function's name is not a value (Tasks 5 and 6).
- `x op= v` finds `x`'s place, works out `v`, then reads and writes `x`. Everything else goes from left to
  right (Task 7).
- Expressions, types and blocks nest at most 64 deep (Task 3).

## As built

What differs from the plan, and why:

- Task 4: one file, `src/target.rs`. A register's name and address are read from the assembler's own table
  instead of being repeated, so only its width and access are written here. `BLTDDAT` and `DSKDATR`, which
  only the DMA writes, are left out with the chip bases and the library calls.
- Tasks 5 and 6: `src/check/{mod,expr,stmt,calls,asm,fold}.rs`, tests in `check/tests.rs`.
- Task 9: assertions are written without spaces, as an operand of Motorola syntax ends at the first.
- Tasks 10 and 11: registers are given by colouring the graph of values needed at the same time, not by a
  scan over ranges, as pins and calls are then registers like the others. A function's code goes through
  `m68k/{select,alloc,peephole}.rs`, and `mod.rs` has its frame and text. `runtime.rs` holds the routines
  as source. One function's locals can take 32000 bytes of stack at most, what the CPU reaches from `sp`.
- Tasks 12 and 14: `m68k/program.rs` lays out both machines, which differ in little. Data too large for a
  cartridge is an error that says by how much. When only the code goes past the end, the compiler can't
  tell by how much, as it doesn't assemble: an `.assert` reports it at the largest data.
- Task 12: 1024 bytes are kept for the stack beside the variables. Task 14: the Amiga's stack has 4096.
- Task 13: `necro` depends on the `ghoul` crate, so a release publishes that too. An unsupported target's
  error lists the six there are.
- Task 15: the random programs, the interrupts and the pinned costs are in `src/backend/m68k/tests.rs`, as
  they need the evaluator, which isn't public. They run on necro-vm's 68000 with a cartridge and 64 KB,
  much faster than the whole Mega Drive.
- Tasks 16 and 17: a function goes through `mos6502/{prepare,select,passes,alloc}.rs`. `prepare` finds what
  can be an operand or a result in place, `select` writes instructions on bytes that have no address yet,
  `passes` follows what A, X, Y and memory hold, and `alloc` gives the addresses last, when it is known what is
  needed at the same time. One-byte locals are also tried in X and Y, and stay there if the code gets cheaper.
  `mod.rs` writes the text and `runtime.rs` holds the routines as source.
- Tasks 18 to 20: `mos6502/program.rs` lays out the four machines. A program has 1 or 2 `prg_roms`; every one of
  the `chr_roms` is written, even without data. What needs the program's length is left to the assembler: an
  `.assert` for the end of memory or the first `@` thing, and a `.warning` for the Apple II+'s hi-res page.
- Task 18: the program agreed for the NES never got its NMI. The PPU's vblank flag can be set at power-on, so
  the first wait ended at once and `PPUCTRL` was written while the PPU still ignores it. It now reads
  `PPUSTATUS` once before the waits, as the examples in assembly do.
- Task 21: the tests are in `src/backend/mos6502/tests.rs`, on necro-vm's 6502 with plain memory. They compare
  every access in order, not only results. The C64's handlers run on the same board, through its vectors.
- Task 22: the state lists the origins of the lines it names (`origins`) at its end, so no machine changed. The
  starts of a line's runs are found from the listing in `web/debugger.js` (`originRuns`); lines that gave only
  data have none. A step by line only goes forward. `targets()` says which targets have Ghoul.
- Task 23: the page's logic for Ghoul is in `web/ghoul.js` (with the starters), and the assembly is a panel of
  its own, `web/panels/assembly.js`. The language is chosen beside the target, and each keeps its source. Where an
  instruction has just finished, both sources show that one's line: the 68000's panels already show the next.
  The project gained an "Add file…" button, as nothing else put a `.ghoul` file in it. `tools/web/examples.mjs`
  takes the examples in `examples/ghoul`, which Task 25 fills.
- Task 24: the target comes from the name, `game.nes.ghoul`, or from `necro.target`: there is no default. What
  follows a program back to its source is shared with the playground in `web/origins.js`. The debugger steps by line,
  and `necro.stepInstruction` by instruction. The generated assembly is a read-only editor. The extension has no
  description of the Amiga's machine, so its programs are built but not debugged there. The debugger's "until this
  function returns" never ended on the Mega Drive with the stack where Ghoul puts it, at the very top of RAM: fixed in
  `genesis/breakpoint.rs`, which is the debugger's condition and not the machine.
- Task 25: the examples are named `<name>.<target>.ghoul`, as VS Code wants them, and the playground reads the target
  the same way. Their pictures and their answers to the player's input are pinned in `crates/ghoul/tests/examples.rs`.
  What differs from the reference emulators:
  - NES: MAME is one frame ahead and doesn't clear RAM at power-on; its picture is ours of the next frame, pixel
    for pixel. Mesen2 wasn't run: the build box's image doesn't have it at the moment.
  - Mega Drive: MAME's picture, RAM and video memory are the same. BlastEm stops one frame earlier.
  - Atari 2600: MAME shows the average of two frames, and is two frames ahead in RAM; every pixel follows from that.
  - Amiga: vAmiga's and MAME's chip RAM is the same, and FS-UAE's differs by the frame it runs more. FS-UAE's picture is
    the same. vAmiga shows the two darkest blues as black, and MAME draws the sprite a pixel to the right.
  - `compare.py` had the wrong place for MAME's Amiga screenshots, found on a picture made of horizontal bars. With the
    right one, `examples/amiga/copper.s` has no different pixel.
- Task 26: a test compiles each program in `docs/ghoul.md` for the machine its block names; a line with `// error:`
  must give that error.
- After Task 26: `$` and `0x` are one number written two ways, where `$` used to be an address and `0x` data. The
  declaration says what a number is: it becomes an address as the value of a `const` or `let` of a pointer type or
  `addr`, after `@`, and with `as`. Tasks 1 and 3 to 5 describe the old rule.

## Appendix: the programs agreed with the user

The Mega Drive's moving sprite:

```
cartridge { title: "MOVING SPRITE" }

const VDP_COMMAND: *u32 = $C00004
const VDP_LONG: *u32 = $C00000
const SPRITES: u16 = 0xF000
const BALL_TILE: u16 = 1

const vdp_setup: [u16; 14] = [
    0x8004, 0x8104, 0x8230, 0x8300, 0x8407, 0x8578, 0x8700,
    0x8B00, 0x8C81, 0x8D3D, 0x8F02, 0x9001, 0x9100, 0x9200,
]
const palette: [u16; 4] = [0x0400, 0x0000, 0x000E, 0x0EEE]
const ball_art: [u32; 8] = [
    0x00111100, 0x01222210, 0x12332221, 0x12322221,
    0x12222221, 0x12222221, 0x01222210, 0x00111100,
]

struct Ball { x: i16, y: i16, dx: i16, dy: i16 }

let ball: Ball = Ball { x: 100, y: 60, dx: 2, dy: 1 }
let frames: u16

interrupt vblank @ $78 { frames += 1 }

fn vram(address: u16) {
    *VDP_COMMAND = 0x40000000 | ((address & 0x3FFF) as u32 << 16) | ((address >> 14) as u32)
}

fn setup() {
    if *IO_VERSION & 0x0F != 0 { *TMSS = 0x53454741 }   // "SEGA"
    let status = *VDP_CTRL
    for r in vdp_setup { *VDP_CTRL = *r }
    vram(0)
    for i in 0..0x8000 { *VDP_DATA = 0 }
    *VDP_COMMAND = 0x40000010
    for i in 0..40 { *VDP_DATA = 0 }
    *VDP_COMMAND = 0xC0000000
    for c in palette { *VDP_DATA = *c }
    vram(BALL_TILE * 32)
    for row in ball_art { *VDP_LONG = *row }
}

fn update(b: *Ball) {
    b->x += b->dx
    b->y += b->dy
    if b->x <= 0 || b->x >= 312 { b->dx = -b->dx }
    if b->y <= 0 || b->y >= 216 { b->dy = -b->dy }
}

fn draw(b: *Ball) {
    vram(SPRITES)
    *VDP_DATA = (b->y + 128) as u16
    *VDP_DATA = 0
    *VDP_DATA = BALL_TILE
    *VDP_DATA = (b->x + 128) as u16
}

fn main() {
    setup()
    draw(&ball)
    *VDP_CTRL = 0x8164
    asm { andi.w #$F8FF,sr }
    while true {
        update(&ball)
        let now = frames
        while frames == now {}
        draw(&ball)
    }
}
```

The Amiga's copper bar:

```
const LEVEL3: *addr = $6C
const TOP: u16 = 60
const END: u32 = 0xFFFFFFFE
const bar: [u16; 6] = [0x0040, 0x0080, 0x00F0, 0x0080, 0x0040, 0x0113]

let copper: [u32; 14]
let bar_y: u16 = TOP
let down: bool = true

fn move(reg: addr, value: u16) -> u32 { return ((reg as u32 & 0x1FE) << 16) | value as u32 }
fn wait(line: u16) -> u32 { return (line as u32 << 24) | 0x0007FFFE }

fn build_copper() {
    copper[0] = move(COLOR00, 0x0113)
    for i in 0..6 {
        copper[i * 2 + 1] = wait(TOP + i as u16)
        copper[i * 2 + 2] = move(COLOR00, bar[i])
    }
    copper[13] = END
}

interrupt vblank @ $6C {
    *INTREQ = 0x0020
    if down { bar_y += 1 } else { bar_y -= 1 }
    if bar_y == 200 { down = false }
    if bar_y == TOP { down = true }
    for i in 0..6 { copper[i * 2 + 1] = wait(bar_y + i as u16) }
}

fn main() {
    *INTENA = 0x7FFF
    *DMACON = 0x7FFF
    asm {
        move.l #.super,$80
        trap #0
    .super:
        move.w #$2700,sr
        move.l usp,a0
        move.l a0,sp
    }
    *LEVEL3 = vblank
    build_copper()
    *BPLCON0 = 0x0200
    *COP1LC = &copper
    *COPJMP1 = 0
    *DMACON = 0x8280
    *INTENA = 0xC020
    asm { andi.w #$F8FF,sr }
    while true {}
}
```

The NES's start, and the output it should give (tile data left out):

```
cartridge { prg_roms: 1, chr_roms: 1 }

let frames: u8

interrupt nmi @ $FFFA { frames += 1 }

fn main() {
    *JOY2 = 0x40
    *DMC_FREQ = 0
    *PPUCTRL = 0
    *PPUMASK = 0
    let stale = *PPUSTATUS      // the flag can be set at power-on: reading clears it
    while *PPUSTATUS & 0x80 == 0 {}
    while *PPUSTATUS & 0x80 == 0 {}
    *PPUCTRL = 0x80
    while true {}
}
```

```
.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1
.org $C000
frames = $0200
reset:
    CLD
    LDX #$FF
    TXS
    LDA #0
    STA frames
main:
    LDA #$40
    STA JOY2
    LDA #0
    STA DMC_FREQ
    STA PPUCTRL
    STA PPUMASK
    LDA PPUSTATUS
.wait1:
    LDA PPUSTATUS
    BPL .wait1
.wait2:
    LDA PPUSTATUS
    BPL .wait2
    LDA #$80
    STA PPUCTRL
.forever:
    JMP .forever
nmi:
    INC frames
    RTI
unused:
    JMP unused
.goto $FFFA
    .dw nmi, reset, unused
```
