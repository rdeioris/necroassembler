# Ghoul, a game language for necroassembler — design

Date: 2026-12-30. "Ghoul" (`.ghoul` files) is a working name.

## Goal

A small structured language for writing games close to the metal. It has typed variables, structs,
functions, loops and interrupt handlers, and it writes to the hardware's registers directly. Its
compiler produces necroassembler source, which the assembler turns into a ROM or program as it does
for hand-written code.

The first version generates code for the 68000 and the 6502, on the six machines necro-vm runs with
them. The language itself names no CPU or machine, so each later CPU is one more backend.

## Scope

In:

- The language described below.
- Backends for the 68000 (`genesis`, `amiga`) and the 6502 (`nes`, `c64`, `atari2600`, `apple2`).
- The `necro` command, the web playground and the VS Code extension, with debugging in Ghoul source
  lines.
- One example per machine, and documentation.

Out, for later specs:

- the other CPUs, including code for the Mega Drive's Z80 (its program can be included as data);
- bank switching;
- function pointers, enums, `match`, generics and floating point;
- fixed-point types, asset types, object pools, cycle budgets and functions that pause;
- choosing code by target inside one source file;
- local variables shown by name in the debugger;
- the Python package.

## The language

```
cartridge { title: "BOUNCE" }

struct Ball { x: i16, y: i16, dx: i16, dy: i16 }

const SPEED: i16 = 2
const tiles: [u8; 128] = asm { .tiles "ball.bmp" }

let balls: [Ball; 8]
let frames: u16

interrupt tick @ $78 { frames += 1 }

fn move(b: *Ball) {
    b->x += b->dx
    if b->x > 304 || b->x < 0 { b->dx = -b->dx }
}

fn main() {
    for i in 0..8 { balls[i].dx = SPEED }
    // ... set the video chip up here, and turn its interrupt on
    interrupts_on()
    while true {
        let now = frames
        while frames == now {}
        for b in balls { move(b) }
    }
}
```

### Source and names

- The target is chosen outside the source: `-t` on the command line, the target menu in the
  playground, the launch configuration in VS Code.
- `use "player.ghoul"` adds another file. All files share one set of names, and a file is read once
  however often it is named.
- A statement ends at the end of its line, unless a bracket is open or the line ends in an operator.
  There are no semicolons.
- Comments are `//` and `/* */`. Numbers are `123`, `0x7F` and `0b1010`, with `_` allowed between
  digits; `'A'` is a character's code.
- `$C00004` is an address, and only an address: `0x` numbers are data. Using one where the other belongs
  is an error. Inside `asm` blocks `$` keeps necroassembler's meaning, any hexadecimal number.
- Names may be used before they are declared at the top level. Functions that nothing calls are
  checked but left out of the output.

### Types

- `u8 i8 u16 i16 u32 i32 bool`, pointers `*T`, `addr`, arrays `[T; N]` and structs.
- `addr` is an address with no type behind it. Any pointer fits it. Going back to a pointer, or between
  an address and a number, takes `as`.
- A pointer or `addr` is 16 bits on the 6502 and 32 on the 68000.
- Values of more than one byte are stored in the CPU's own byte order.
- Struct fields stay in the order written. On the 68000, fields wider than a byte (and structs that
  hold one) start at even addresses, with padding where needed. On the 6502 there is no padding.
- `sizeof(T)` and `offsetof(T, field)` are compile-time values.

### Variables and constants

- `let` declares a variable, which can be changed. `let x: u8 = 3` gives the type; `let y = x` takes
  it from the value. A bare number has no type of its own, so `let z = 3` is an error.
- Top-level variables live in RAM. They start at zero, or at their initial value.
- `const` is a value known at compile time. A constant array or struct is data in ROM (in the
  program itself on machines that load into RAM).
- `[1, 2, 3]` is an array value and `Ball { x: 100, y: 60, dx: 2, dy: 1 }` a struct value. Each must give
  every element or field, and a comma may follow the last. They can nest.
- Initial values and constants use numbers, other constants, operators, and array and struct values, or an
  `asm` block. A function call always runs on the machine, so it can't be one.
- Struct and array assignment copies. Parameters and results are numbers, `bool`, pointers and `addr`; larger
  things are passed by pointer.

### Expressions

- `+ - * / %`, `& | ^ ~ << >>`, `== != < <= > >=`, `&& || !`, and assignment forms such as `+=`.
  Unlike in C, `&`, `|` and `^` bind more tightly than comparisons, so `flags & 1 == 0` tests the bit.
- Arithmetic wraps at the type's width. Both sides must have the same type, and only `as` changes a
  width or a sign. A number takes the type of the other side and must fit it.
- Division rounds towards zero. `>>` keeps the sign of signed values. `&&` and `||` stop early.
- Dividing by zero, and shifting by the width or more, are errors when known at compile time. At run
  time their result is not defined.
- `&x` is a variable's address, `*p` is what a pointer points to, and `p->field` is a field of it.
  `x.field` works on a struct only, so a line always shows whether it goes through a pointer. `x[i]`
  works on arrays and pointers. An index is any unsigned type. A constant index outside its array is an error; there are no checks at run time.

### Control flow

- `if` / `else if` / `else`, `while`, `break`, `continue`, `return`. Conditions are `bool`.
- `for i in a..b` counts from `a` up to but not including `b`. `i` has the bounds' type; with two
  plain numbers, it has the smallest unsigned type that holds the last value, so `0..256` uses a `u8`.
- `for e in items` walks an array with `e` a pointer to each element.

### Hardware and placement

- A hardware register is a constant pointer, and `*` reaches it: `*VDP_CTRL = 0x8174` writes a word and
  `*VDP_CTRL` reads one. The name alone is the address, as in assembly, so `move(COLOR00, 0x0113)` passes
  the register itself.
- The chosen machine's registers are available under the names the assembler already predefines, each as a
  pointer to its width. Registers that hold an address are `*addr`: `*COP1LC = &copper`. On the Amiga,
  where the assembler's names are offsets from `CUSTOM`, the Ghoul names are the registers' addresses.
- A program declares others the same way. A port that takes several widths is declared again at the other
  one: `const VDP_COMMAND: *u32 = $C00004` beside the predefined 16-bit `VDP_CTRL`.
- A predefined register that is read-only or write-only gives an error on the wrong access. This also
  catches `*PPUCTRL |= 0x80`.
- Every read and write through a pointer happens exactly once, in the order written and at its width, or
  a byte at a time from the lowest address where the CPU can't do that width. None is merged or dropped,
  so registers stay safe when passed to a function. Code that reads a field often copies it to a local.
- `@` puts a variable or data at an address: `let oam: [u8; 256] @ $0200`,
  `const sprite: [u8; 64] @ $2000 = ...`. Its accesses are kept exactly as written too, and nothing else is
  placed over it.
- Hardware such as DMA and the copper reads variables without the compiler seeing it. So once a variable's
  address is taken, writes to it are never dropped, and they finish before the next access through a
  pointer or to an `@` variable, and before an `asm` block.
- `in` gives a place: `let p: *u8 in zp` asks for zero page (6502 only), and
  `const font: [u8; 8192] in chr = asm { .tiles "font.png" }` puts data in the NES's tile ROM, which
  the CPU can't address.
- `in` with a register pins a local, a parameter or a result: `fn put(t: u8 in a, col: u8 in x)`.
  Pinned parameters are how hand-written code and Ghoul call each other. If code needs a register
  while a pinned variable holds it, that is an error naming both places.
- `cartridge { title: "PONG", prg_roms: 1 }` sets the header. Each field becomes the assembler's
  `.cartridge_` directive of that name. Machines without a header reject the block.

### `asm`

```
asm(in a = tile, in x = col, out y = next, clobber memory) {
    STA $0400,X
    LDY {row}
}
```

- The body is necroassembler source, unchanged except for `{name}`, which becomes the place of a
  Ghoul variable, constant or function.
- `in`, `out` and `clobber` state what the block reads and changes. `clobber memory` says it writes
  variables it doesn't name. A register the block changes without saying so is a bug the compiler can't
  see, except that it reports writes it can recognise from the instruction.
- Labels must be local (`.loop`), because a function can be compiled more than once.
- As the value of a `const`, a block supplies the bytes: `asm { .incbin "level.bin" }`. The assembler
  checks that they fill the type exactly. This is how files, tiles and other generated data come in.

### Interrupts

A handler is declared with `interrupt` instead of `fn`, and `@` gives the address of its vector:

```
interrupt tick @ $FFFA { frames += 1 }
```

| Machine | Vectors |
|---|---|
| `genesis`, `amiga` | `$64` to `$7C`: 68000 levels 1 to 7 |
| `nes` | `$FFFA` NMI, `$FFFE` IRQ |
| `c64` | `$0314` (`CINV`) IRQ and `$0318` (`NMINV`) NMI through the KERNAL; `$FFFE` and `$FFFA` with the KERNAL switched out |
| `atari2600`, `apple2` | none: nothing on these machines raises an interrupt |

- The address can be any constant expression. One that is not a vector on the target, or that has two
  handlers, is an error; the first lists the valid addresses.
- A handler has no parameter list, returns nothing and can't be called. Its body is like any function's.
- The compiler installs it. In ROM, it goes in the vector table. In RAM, startup writes it before
  `main`. A later CPU whose vectors hold code gets a jump there instead.
- The compiler saves and restores what the handler uses, functions it calls included, and returns with
  `RTE` or `RTI`. Through `$0314`, the KERNAL has already pushed A, X and Y, so the handler only pulls
  them. Through `$0318` it has pushed nothing.
- The program turns the source on, acknowledges it, and tells sources apart when they share a vector.
- `interrupts_on()` and `interrupts_off()` change the CPU's mask. They don't affect the 6502's NMI or
  the 68000's level 7.

**Shared variables.** The compiler sees the whole program, so it finds the variables that both a
handler and other code use. It rereads and rewrites them at each use, and keeps those accesses in
order. Nothing needs marking.

- A variable whose address is taken counts as shared if a handler can reach it through a pointer.
- Reading or writing a shared variable in several instructions gives a warning, because an interrupt
  can land in between. Examples are a `u16` on the 6502, or an update such as `x += 3` there.
  `interrupts_off()` around it silences the warning where it helps, so not for a handler on the NMI.

**Shared functions.** On the 6502, a function called from both `main` and a handler is compiled once
for each, with separate locals. The 68000 needs one copy, as locals are on the stack.

### Startup

The compiler writes the code that runs before `main`: it masks interrupts, sets the stack, clears RAM,
stores initial values and installs vectors in RAM. If `main` returns, the program stops in an endless
loop. A machine adds only what it can't run without:

- `genesis`: writes `SEGA` to TMSS where the console has it.
- `c64`: turns off the interrupts of both CIAs, since a handler at `$0314` replaces the KERNAL's.
- `amiga`: turns off DMA and interrupts, and enters supervisor mode through `TRAP #0`, as
  `examples/amiga/interrupts.s` does. The program never returns to AmigaOS.
- `nes`: turns off the PPU's NMI and rendering and the APU's interrupts. Waiting for the PPU to warm up
  is the program's job.

Video, sound and input setup is always the program's.

### Memory

| Machine | Program | Variables | Zero page |
|---|---|---|---|
| `genesis` | from `$000200` | from `$FF0000`; the stack comes down from the top | |
| `amiga` | chip RAM, relocated | a separate chip RAM hunk, with the stack | |
| `nes` | `$C000`, or `$8000` with `prg_roms: 2` | `$0200`-`$07FF` | `$00`-`$FF` |
| `c64` | from `$0801`, with a BASIC `SYS` line | after the program, up to `$9FFF` | `$02`-`$8F`, BASIC's own, as the program never returns to it |
| `atari2600` | `$F000`-`$FFFF` | `$80`-`$FF`, shared with the stack | the same |
| `apple2` | from `$0803` | from `$6000` | `$00`-`$FF`, as the program never returns to the Monitor |

- Running out of any region is an error that says by how much and lists the largest users.
- On the 6502 there is no recursion, so the compiler knows the deepest stack `main` and the handlers
  can reach, `asm` blocks aside. It keeps that space free, which matters on the Atari 2600.
- On the Apple II+, a program that grows past `$1FFF` gets a warning, as hi-res page 1 is there.

## The compiler

A new crate, `crates/ghoul`, which depends on `necroassembler` for diagnostics, file access, the
predefined names and the CPUs' reserved words.

```
source -> lexer, parser -> checker -> three-address code -> optimiser
                                                              |
                                          68000 backend  -----+-----  6502 backend
                                                              |
                                                  necroassembler source
```

- **Entry point.** `compile(source, target, files)` returns the assembly text and warnings, or
  diagnostics in the assembler's own `Diagnostic` form. It never assembles; callers pass the text on.
- **Checker.** Resolves names and types, evaluates constants, and builds the call graph. From the
  graph come unused functions, recursion on the 6502, shared variables and shared functions.
- **Three-address code.** Basic blocks of simple typed operations on an unlimited set of temporaries,
  with loads and stores separate and marked when they must be kept. It names no CPU.
- **Optimiser.** Constant folding, copy propagation, dead code removal, and multiplying or dividing by
  powers of two with shifts. Nothing moves past an access that must be kept.
- **68000 backend.** Chooses instructions and addressing modes from the three-address code, then
  assigns data and address registers by live range, spilling to the stack frame. Arguments go in
  `d0`-`d1` and `a0`-`a1`, then on the stack; a function keeps every other register's value.
- **6502 backend.** Tracks what A, X and Y hold to avoid reloads. Locals and temporaries have fixed
  addresses, in zero page first, by how often they are used; functions that are never active together
  share them. The first `u8` argument goes in A and the second in X, the rest in the function's
  locals. Pointers that are followed must be in zero page.
- **Peephole pass.** Each backend ends by removing redundant loads, moves and jumps.
- **Runtime routines.** Multiply, divide and wide shifts that the CPU lacks are written in
  necroassembler source, and included only when used. Each handler that needs one on the 6502 gets its
  own copy, as with shared functions.
- **Machines.** Each target has a table of its vectors, memory regions, startup code, and registers with
  widths and access. A test checks the register tables against the assembler's own names and values.

The output is meant to be read. Names are kept, with `_` added where one clashes with a register, a
mnemonic or a predefined name, and each source line appears as a comment above its code. It uses
necroassembler's own syntax only.

## The assembler

One new directive, for every target:

```
.srcline "game.ghoul", 42
```

The statements that follow come from that line, until the next `.srcline`. `.srcline` with no arguments ends
the mapping. (`.line` would be the obvious name, but existing 68000 sources use it as a local label.)
Each listing entry gains an optional `origin` beside its own position, and the symbols and
bytes are unchanged. An assembler error in mapped code is reported at its origin.

## Tools

**`necro`.** A `.ghoul` input is compiled and then assembled: `necro -t nes game.ghoul` writes the
ROM. `--asm FILE` writes the generated assembly as well. `-D NAME=VALUE` defines a constant, and
`--symbols` and `--listing` work as they do now, with the listing showing both positions.

**Playground.** The project can hold `.ghoul` files. Errors show as you type, and a view beside the
listing shows the generated assembly. Every target in the menu that Ghoul supports gets a starter
program. `necro-wasm` exposes the compiler next to `assemble`.

**VS Code.** Colouring for `.ghoul`, errors as you type, building, and debugging through the existing
debug adapter.

**Debugging.** The debuggers use an entry's `origin` when it has one:

- the running line is tinted in the Ghoul source;
- a breakpoint on a line stops where each separate run of the line's code starts, not at every
  instruction in it;
- stepping by instruction and by cycle is unchanged, and stepping by line runs until the line changes;
- the generated assembly stays available, with its own tint.

## Checking

- **Checker tests.** Each error and warning has a small source that causes it, with the exact message
  and position.
- **Programs that run.** Small programs store results in RAM, run in necro-vm on both CPUs, and are
  compared with the expected values. They cover every operator at every width, structs, pointers,
  loops, calls and placement.
- **Random programs.** Generated expressions and statements are compiled for both CPUs and compared with
  an evaluator that runs the checked source directly. Failing seeds are kept as tests.
- **Interrupts.** Programs whose handlers use every register and shared function run with a delay before
  `main`'s work that grows one step at a time, so the interrupt lands on each instruction. `main`'s
  results must never change. This runs on the NES, C64, Mega Drive and Amiga, for each kind of vector.
- **Hardware accesses.** The machines' traces show that registers, pointers and `@` variables are read and
  written exactly as often, and in the order, that the source says.
- **Code size and speed.** The bytes and cycles of a few fixed functions are pinned, so a change that
  makes them worse shows up.
- **Examples.** One per machine in `examples/ghoul/`, with its picture pinned as the other examples'
  are. The Mega Drive, Amiga, NES and Atari 2600 ones also run against the reference emulators on the
  build box. The Apple II+ and C64 can't run in MAME there without system ROMs.
- **Tools.** The playground's and extension's existing test scripts gain a Ghoul project: compile,
  report an error, set a breakpoint on a line and stop there.

## Documentation

- `docs/ghoul.md`: the language, with every machine's vectors, memory and startup.
- The README gains a Ghoul section, and the extension's README and changelog mention it.

## Build order

1. `.srcline` in the assembler, and `origin` in the listing.
2. The front end: lexer, parser, checker, three-address code and the evaluator used for testing.
3. The 68000 backend, with `genesis` and then `amiga`, and the command line.
4. The 6502 backend, with `nes`, `c64`, `atari2600` and `apple2`.
5. The playground, with source-level debugging.
6. VS Code.

Each step ends with its tests passing and can be merged on its own.

## Risks

- **6502 code quality.** Pointers and struct arrays are slow on this CPU whoever writes the code. The
  Atari 2600 leaves the least room: Ghoul code suits its game logic, and a picture kernel will usually
  be `asm`.
- **Pinning.** Pinned registers on the 6502 clash easily, since most operations need A. The error has
  to explain the clash well enough to act on.
- **Shared-variable analysis through pointers.** It errs towards treating a variable as shared. The cost
  is slower code, never wrong code, as long as `asm` blocks state what they change.
