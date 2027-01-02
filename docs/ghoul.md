# Ghoul

Ghoul is a small language for writing games close to the metal. It has typed variables, structs, functions,
loops and interrupt handlers, and it writes to the hardware's registers directly. Its compiler produces
necroassembler source, which the assembler turns into a ROM or a program.

There is no magic in it. A line of source does what it says and nothing else, and the little that the compiler
adds by itself is [listed below](#what-the-compiler-adds).

| `-t` | Machine | CPU |
|---|---|---|
| `genesis` | Mega Drive / Genesis | 68000 |
| `neogeo` | Neo Geo, at home and in the arcade | 68000 |
| `amiga` | Amiga 500 | 68000 |
| `psx` | PlayStation | R3000 (MIPS) |
| `snes` | Super Nintendo | 65816 |
| `gameboy` | Game Boy and Game Boy Color | SM83 |
| `nes` | NES | 6502 |
| `c64` | Commodore 64 | 6502 |
| `atari2600` | Atari 2600 | 6502 |
| `apple2` | Apple II+ | 6502 |

This whole program, for the NES, turns the screen blue and counts frames:

```ghoul nes
cartridge { prg_roms: 1, chr_roms: 1 }

let frames: u8

interrupt nmi @ $FFFA { frames += 1 }   // sixty times a second

fn main() {
    *JOY2 = 0x40                        // no interrupts from the sound chip
    let stale = *PPUSTATUS              // the vblank flag may be set at power-on
    for i in 0..2 {                     // the PPU takes two frames to be ready
        while *PPUSTATUS & 0x80 == 0 {}
    }
    *PPUADDR = 0x3F                     // colour 0 is at $3F00 in the PPU's memory
    *PPUADDR = 0x00
    *PPUDATA = 0x12
    *PPUCTRL = 0x80                     // the PPU raises an NMI at each vblank
    while true {}
}
```

```sh
necro -t nes -o blue.nes blue.nes.ghoul
```

[examples/ghoul](../examples/ghoul) has a small game for each machine.

- [Building](#building)
- [Values and types](#values-and-types)
- [Variables and constants](#variables-and-constants)
- [Expressions](#expressions)
- [Control flow](#control-flow)
- [Functions](#functions)
- [Structs, arrays and pointers](#structs-arrays-and-pointers)
- [Hardware registers](#hardware-registers)
- [Placing things in memory](#placing-things-in-memory)
- [Assembly](#assembly)
- [Interrupts](#interrupts)
- [Writing fast code](#writing-fast-code)
- [What the compiler adds](#what-the-compiler-adds)
- [The machines](#the-machines)

## Building

`necro` compiles a file whose name ends in `.ghoul`, then assembles the result:

```sh
necro -t genesis -o game.md game.genesis.ghoul
necro -t genesis --asm game.s -D LEVELS=3 --symbols game.sym --listing game.lst -o game.md game.genesis.ghoul
```

`--asm` also writes the assembly, with each source line as a comment above its code. `-D` defines a constant. The
listing shows both the assembly's line and the program's.

The [playground](https://rdeioris.github.io/necroassembler/) builds, runs and debugs Ghoul for these
machines: choose Ghoul beside the target. For the Super Nintendo and the Game Boy it builds, and shows the errors and the
assembly, but doesn't run the program. In VS Code, the extension takes the target from the file's name,
such as `game.nes.ghoul`. It debugs programs by their Ghoul lines on every machine but the Amiga, the Super
Nintendo and the Game Boy, where it only builds them.

A program can be split over files. They share one set of names, and each file is read once:

```
use "player.ghoul"
use "level.ghoul"
```

## Values and types

| Type | |
|---|---|
| `u8 u16 u32` | unsigned numbers of 8, 16 and 32 bits |
| `i8 i16 i32` | signed ones |
| `bool` | `true` or `false` |
| `*T` | a pointer to a `T` |
| `*far T` | one that reaches every bank of the [Super Nintendo](#super-nintendo) |
| `addr` | an address, with no type behind it |
| `[T; N]` | an array of `N` values: `[T; ]` [counts them](#text-and-tables) |
| a struct's name | a [struct](#structs-arrays-and-pointers) |

`$3F` and `0x3F` are the same number, as in assembly. The type says what a number is, and `*` where memory is
read or written:

```ghoul nes
const SPEED: u8 = $02                   // a number
const SCORES: addr = $0700              // an address
const MASK: u8 = 0b1100_0000            // `_` may separate digits
const LETTER: u8 = 'A'
```

A number becomes an address where a declaration says that it is one, after [`@`](#placing-things-in-memory), and with `as`.
Anywhere else it is an error:

```ghoul nes
const PORT: *u8 = $4016                 // the declaration makes it a pointer

fn strobe(port: *u8) { *port = 1 }

fn start() {
    strobe(PORT)
    strobe($4016 as *u8)
    strobe($4016)                       // error: expected *u8, found a number: convert it with 'as *u8'
}
```

A pointer or an `addr` takes 16 bits on the 6502 and the 65816, and 32 on the others. Values of several bytes are stored in the
CPU's own order. `sizeof(T)` and `offsetof(T, field)` are worked out by the compiler, and `sizeof`
takes the name of an array or a variable too.

A statement ends at the end of its line, unless a bracket is open or the line ends in an operator. Comments are
`//` and `/* */`.

## Variables and constants

`let` declares a variable and `const` a value known when compiling:

```ghoul genesis
const LIVES: u8 = 3
const speeds: [i16; 4] = [1, 2, 4, 8]   // constant data stays in the ROM

let lives: u8 = LIVES                   // in RAM, set before `main` starts
let score: u32                          // in RAM, zero before `main` starts

fn step(level: u16) -> i16 {
    let speed = speeds[level]           // a local takes its type from the value,
    let bonus: i16 = 3                  // or gives it: a bare number has none of its own
    return speed + bonus
}
```

Top-level variables live in RAM, and every read or write of one in the source is a read or a write of memory, in
that order. An interrupt handler, DMA or the Amiga's copper always sees them up to date, with nothing to mark.

Locals can live in the CPU's registers. A local declared without a value holds whatever was there, and reading it
before giving it one is an error. A constant without a type, `const N = 3`, is a bare number: it takes the type of
where it is used.

Initial values and constants are numbers, addresses such as `&ball`, other constants, operators, and array and
struct values, or an [`asm` block](#data-from-files). A call runs on the machine, so it can't be one.

### Text and tables

Text between quotes goes in an array of `u8`, where it stands for its characters, one ASCII byte each. Numbers can
come before and after it:

```ghoul nes
const TITLE: [u8; ] = ["PRESS START", 0]
const LINES: [u8; ] = [
    3, "GAME OVER", 0,
    5, "TRY AGAIN", 0
]
const SPEEDS: [i8; ] = [1, 2, 4]
```

Nothing is added to the text: a zero at its end is there because the program writes it. With `[T; ]` the array is as
long as its value, which has to be written there between `[` and `]`. `sizeof(TITLE)` is then its size in bytes, 12
here.

## Expressions

The operators, from the tightest:

| | |
|---|---|
| `x[i]` `x.field` `p->field` `f(x)` | |
| `-x` `~x` `!x` `*p` `&x` | |
| `as` | changes the type |
| `*` `/` `%` | |
| `+` `-` | |
| `<<` `>>` | |
| `&` | |
| `^` | |
| `\|` | |
| `==` `!=` `<` `<=` `>` `>=` | |
| `&&` | stops at the first `false` |
| `\|\|` | stops at the first `true` |

`&`, `^` and `|` bind more tightly than comparisons, unlike in C, so `pad & 1 == 0` tests the bit.

Both sides of an operator must have the same type. Nothing is widened or changes sign by itself: `as` does it, and
a line shows where.

```ghoul c64
let x: u8
let far: u16

fn move(step: i8) {
    x += step as u8                     // the same bits, read as unsigned
    far = x as u16 * 2                  // widened before the multiplication
}
```

```ghoul c64
let x: u8
let far: u16

fn move() {
    far = x                             // error: expected u16, found u8: convert it with 'as u16'
}
```

Arithmetic wraps at the type's width. Division rounds towards zero, and `>>` keeps the sign of signed values.
Dividing by zero and shifting by the width or more are errors when the compiler can tell. When it can't, the result
is not defined.

## Control flow

```ghoul nes
let table: [u8; 16]
let total: u8

fn sum() {
    total = 0
    for i in 0..16 { total += table[i] }    // 0 to 15
    for e in table { *e = 0 }               // `e` points to each element in turn
}

fn find(value: u8) -> u8 {
    let i: u8 = 0
    while i < 16 {
        if table[i] == value { break }
        else if table[i] == 0xFF { return 0xFF }
        i += 1
    }
    return i
}
```

Conditions are `bool`: a number needs a comparison. `for i in a..b` works both bounds out once, stops before `b`,
and gives `i` their type. With two plain numbers that is the smallest unsigned type that holds the last value, so
`0..256` counts with a `u8`. `continue` goes on to the next turn.

## Functions

```ghoul amiga
fn clamp(x1: i16, low: i16, high: i16) -> i16 {
    if x1 < low { return low }
    if x1 > high { return high }
    return x1
}

fn main() {
    let column = clamp(400, 0, 319)
    while true {}
}
```

Parameters and results are numbers, `bool`, pointers and `addr`. Structs and arrays are passed by pointer. A
function may be used above its declaration. One that nothing calls is checked, then left out of the program.

`main` is where the program starts. It has nowhere to return to, so it has no `return` and ends with a `while true`
that has no `break`.

On the 6502 and the 65816 locals have fixed addresses, so a function can't call itself, directly or through others.

## Structs, arrays and pointers

```ghoul genesis
struct Ball { x: i16, y: i16, dx: i16, dy: i16 }

let balls: [Ball; 8]

fn move(b: *Ball) {                     // structs are passed by pointer
    b->x += b->dx                       // `->` goes through a pointer
    b->y += b->dy
}

fn start() {
    balls[0] = Ball { x: 100, y: 60, dx: 2, dy: 1 }
    balls[1] = balls[0]                 // copies it
    balls[1].x = 20                     // `.` works on the struct itself
    let first: *Ball = &balls[0]        // `&` is an address
    let copy = *first                   // `*` is what is there
    first->dx = -copy.dx
}

fn update() { for b in balls { move(b) } }
```

`.` and `->` are never exchangeable, so a line always shows whether it goes through a pointer. An index is any
unsigned type, and `p[i]` works on pointers too. A constant index outside its array is an error. When the program
runs, nothing is checked.

An array or struct value gives every element or field. In the header of an `if`, `while` or `for` it needs
parentheses around it.

Fields stay in the order written. On the 68000, fields wider than a byte start at even addresses, with padding where
needed. On the R3000 a `u16` starts at a multiple of 2, and a `u32`, a pointer or an `addr` at a multiple of 4. On the
6502 and the 65816 there is no padding.

## Hardware registers

The chosen machine's registers have the names necroassembler gives them, each a constant pointer of the register's
width. The name is the address, and `*` reaches the register:

```ghoul genesis
fn background(colour: u16) {
    let status = *VDP_CTRL              // reads a word
    *VDP_CTRL = 0x8700                  // writes one
}
```

```ghoul nes
fn show() {
    *PPUCTRL |= 0x80                    // error: 'PPUCTRL' can only be written: keep its value in a variable to change part of it
}
```

Each read and write through a pointer happens once, in the order written, at its width, or a byte at a time from the
lowest address where the CPU can't do that width. None is merged or dropped, so `let ignored = *VDP_CTRL` does read
the port. (On the 6502, the CPU itself reads the address first when it writes with an index.)

Others are declared the same way. A port that takes several widths is declared again at the other one:

```ghoul genesis
const VDP_COMMAND: *u32 = $C00004       // VDP_CTRL as one long

fn vram(address: u16) {
    *VDP_COMMAND = 0x40000000 | ((address & 0x3FFF) as u32 << 16) | (address >> 14) as u32
}
```

A register that holds an address is a `*addr`: `*COP1LC = &copper`. On the Amiga these names are the registers'
addresses, while in necroassembler, and so inside `asm`, they are offsets from `CUSTOM`.

[docs/reference](reference) describes the registers of each machine.

## Placing things in memory

The compiler places variables and data where there is room. `@` gives a place instead, and nothing else is put
there:

```ghoul nes
cartridge { chr_roms: 1 }

struct Sprite { y: u8, tile: u8, flags: u8, x: u8 }

let sprites: [Sprite; 64] @ $0200       // a whole page, for OAMDMA
let p: *u8 in zp                        // in zero page (the 65816's direct page too)

const tiles: [u8; 16] in chr = asm {    // in the NES's tile ROM, which the CPU can't read
    .db $3C, $7E, $FF, $FF, $FF, $FF, $7E, $3C
    .fill 8
}
```

The Neo Geo has four ROMs that only its other chips read: `in srom`, `mrom`, `vrom` and `crom`. What goes in one of them
follows what was declared there before it, and its address is its place in that ROM. That is all the program can use of it:

```ghoul neogeo
const empty: [u8; 128] in crom = asm { .fill 128 }
const block: [u8; 128] in crom = asm { .fill 128,$FF }

fn block_tile() -> u16 { return (&block as u32 >> 7) as u16 }    // 1: a tile is 128 bytes
fn first() -> u8 { return block[0] }    // error: 'block' is in crom, which the CPU can't reach: it can only use its address, '&block'
```

An `@` variable can be hardware, so each access to it is made whole. Without `@`, a 16-bit variable on the 6502 may
be changed a byte at a time, and the 65816 may read the byte after an 8-bit one along with it.

`in` with a register pins a local, a parameter or a result there. This is how hand-written code and Ghoul call each
other:

```ghoul nes
let ticks: u8

fn wait(turns: u8 in x) {
    asm {
    .loop:
        INC ticks
        DEX
        BNE .loop
    }
}

fn pause() { wait(100) }
```

If the code needs a register that a pinned variable holds, that is an error that names both places.

## Assembly

```ghoul atari2600
const STEP: u8 = 3
let tile: u8 = 65

fn next() -> u8 {
    let result: u8
    asm {
        LDA tile
        CLC
        ADC #STEP
        STA result
    }
    return result
}
```

An `asm` block is necroassembler source, with its own comments. It uses
the program's names directly:

- A constant number is its value, so it takes `#`.
- A top-level variable, constant data, a function or a handler is its address.
- A local is a memory address on the 6502 and the 65816, and a register on the others: `addq.w #1,speed` works, and so does
  `addiu speed,speed,1`.

A block follows the rule of a function call. It may change A, X, Y and the flags on the 6502 and the 65816, and `d0`, `d1`, `a0`,
`a1` and the flags on the 68000. On the R3000 those are `$v0`, `$v1`, `$a0` to `$a3`, `$t0` to `$t9`, `$at`, `$ra`, `HI`
and `LO`. It must leave the other registers as they were: saving them is up to it, and a
write to one that the compiler recognises, with no save, is an error.

Labels are local, with a colon (`.loop:`). Registers and mnemonics win over the program's names, so a variable called
`x` can't be used in a 6502 block, nor one called `b` in a PlayStation one.

On the 65816 a block starts with A, X and Y 16 bits wide, and has to end that way. It can change the widths with `REP`
and `SEP`, and the assembler follows them.

On the R3000 the program minds its own delay slots inside a block: the compiler keeps its code away from the block's
first and last instructions, but a block can't end in a branch or a jump.

### Data from files

As the value of a constant, a block gives its bytes. They must fill the type exactly, and the assembler checks that:

```
const tiles: [u8; 8192] in chr = asm { .tiles "font.png" }
const level: [u8; 960] = asm { .incbin "level.bin" }
```

Their length can't be left out, as only the assembler knows it. [Text](#text-and-tables) needs no block.

## Interrupts

A handler is declared with `interrupt`, and `@` gives the address of its vector:

```ghoul genesis
let frames: u16

interrupt vblank @ $78 { frames += 1 }

fn wait_frame() {
    let now = frames
    while frames == now {}
}
```

The compiler saves and restores the registers that the handler and what it calls use, and returns from it with
`RTE`, `RTI` or `RFE`. The program does the rest: it turns the source on in the video chip, lets the CPU take interrupts,
acknowledges each one where the machine asks for it, and tells sources apart when they share a vector.

On the cartridge machines the vectors are in ROM, and the compiler writes the handler's address there. On the C64
and the Amiga they are in RAM, and the program stores it when it is ready, with `*CINV = raster`: a handler's
name is its address. On the PlayStation what goes there is code: [a jump to the handler](#playstation). [Each machine](#the-machines) lists its vectors. Any other address is an error that lists them.

On the 6502 and the 65816, a function can't be used both by a handler and by the code it interrupts, as its locals have
fixed addresses. That is an error that names both. On the other CPUs it is allowed.

### Values that change in several steps

A handler can come between any two instructions. A `u16` on the 6502 takes two writes, so a handler can see it with
one byte new and the other old. So does a `u32` on the 65816. The same goes for two variables that only make sense together, on any CPU. The
compiler can't tell which code is safe, so it says nothing.

There are two ways around it. One is to keep interrupts out for a moment:

```ghoul c64
let target: u16

fn aim(at: u16) {
    asm { SEI }
    target = at
    asm { CLI }
}

interrupt timer @ $0314 {
    let ignored = *CIAICR               // acknowledges it
    target += 1
}
```

On the 68000 that is `asm { ori.w #$0700,sr }` and `asm { andi.w #$F8FF,sr }`, and on the PlayStation
`asm { mtc0 $zero,$12 }` and the two lines that turned interrupts on.

An NMI, on the NES, can't be kept out this way. There, write the value first and then a one-byte flag that says it is
whole. The handler looks at the flag:

```ghoul nes
let address: u16
let tile: u8
let ready: bool                         // set last, once the others are whole

fn put(at: u16, t: u8) {
    while ready {}                      // the handler hasn't taken the last one yet
    address = at
    tile = t
    ready = true
}

interrupt nmi @ $FFFA {
    if ready {
        *PPUADDR = (address >> 8) as u8
        *PPUADDR = address as u8
        *PPUDATA = tile
        ready = false
    }
}
```

This works because writes to top-level variables happen in the order written.

## Writing fast code

Each use of a top-level variable goes to memory. In a loop, copy it into a local first, and store it back at the end:

```ghoul genesis
let score: u16
let points: [u16; 32]

fn slow() { for p in points { score += *p } }       // reads and writes `score` 32 times

fn fast() {
    let sum = score                                 // in a register
    for p in points { sum += *p }
    score = sum
}
```

On the 6502:

- `u8` is much cheaper than anything wider, and unsigned comparisons are cheaper than signed ones.
- `items[i]` with a `u8` index is quick for arrays of bytes up to 256 long. Structs have to work the address out, so
  several small arrays can beat one array of structs.
- Pointers are the slowest way to reach a variable. Pass a small number instead where you can.
- The CPU has no multiplication or division. By a power of two they become shifts; otherwise a routine runs.

On the 65816:

- `u16` and `i16` are the cheapest. A `u8` costs the same to read from a variable, but work that needs exactly one byte, such
  as storing it or reaching a register, takes a change of A's width, 3 cycles each way. Keep such work together.
- `[T; N]` with an index, and a field through a near pointer, take one instruction. Through a far pointer they take two.
- It has no multiplication or division either.

On the Game Boy's SM83:

- `u8` is the cheapest, and a function's first few values are in registers. The others are in the high RAM.
- `items[i]` with a `u8` index is quick while the array has up to 256 bytes. Structs whose size is a power of two are quicker.
- A pointer costs the same as a variable. Several fields in the order they are declared are quicker than here and there.
- It has no multiplication or division either.

On the R3000:

- `u32` and `i32` are the cheapest. Narrower values need an instruction more where they may have grown past their width.
- The first 64 KB of variables are reached with one instruction, and the others with two. The largest go last.
- The scratchpad, `$1F800000` to `$1F8003FF`, answers sooner than RAM: `let matrix: [i16; 9] @ $1F800000`.
- A multiplication takes some 6 to 13 cycles and a division 36. By constants that are powers of two they become shifts.

The listing shows what each line became. The playground and VS Code show its cycles.

## What the compiler adds

- Before `main`: it sets the stack, turns off the 6502's decimal mode, takes the 65816 out of its 6502 mode, clears the top-level variables and stores their
  initial values. In ROM it also writes the reset vector and the others. Those without a handler point at an endless
  loop. On the Neo Geo the first two are the system ROM's, which starts the program later.
- In handlers: saving, restoring and returning, as described above.
- On the PlayStation: `$gp`, through the program's header; an instruction moved within its line, or a `nop`, where the
  CPU needs one after a load, a branch or a product; and in handlers, a step over an interrupted GTE command.
- On the Super Nintendo: `REP` and `SEP`, where the width of A changes; and in handlers, 16-bit registers and data bank 0.
- On the Game Boy: in ROM, a jump to each handler in place of its address.
- Routines to multiply, divide and shift, where the CPU has no instruction for it and the program needs one.

That is all. Everything else a machine needs is written in the program, usually at the top of `main`.

## The machines

`cartridge { ... }` sets the header. Each field is the assembler's `.cartridge_` directive of that name. Machines
without a header reject the block.

Running out of memory is an error that says by how much and lists the largest users.

### Mega Drive

| | |
|---|---|
| Program | from `$000200` |
| Variables | from `$FF0000`; the stack comes down from the top of RAM |
| Vectors, in ROM | `$64` to `$7C`, levels 1 to 7: `$70` is the hblank, `$78` the vblank |

Before the VDP is touched, consoles with TMSS want `SEGA` written to it. An interrupt has to be let through twice: by
a VDP register and by the CPU.

```ghoul genesis
cartridge { title: "MY GAME" }

let frames: u16

interrupt vblank @ $78 { frames += 1 }

fn main() {
    if *IO_VERSION & 0x0F != 0 { *TMSS = 0x53454741 }   // "SEGA"
    let status = *VDP_CTRL              // drops a half-written command
    *VDP_CTRL = 0x8004                  // mode set 1
    *VDP_CTRL = 0x8F02                  // two bytes on after each write
    // ... the other VDP registers, the tiles and the colours
    *VDP_CTRL = 0x8164                  // the display and the vblank interrupt on
    asm { andi.w #$F8FF,sr }            // the CPU takes interrupts from here
    while true {
        let now = frames
        while frames == now {}
        // ... the game, once a frame
    }
}
```

### Neo Geo

| | |
|---|---|
| Program and constants | `$000192` to `$0FFFFF` |
| Variables | `$100000` to `$10F2FF`, with the stack at their end; the system ROM has the rest |
| Vectors, in ROM | `$64` the vblank, `$68` the timer and `$6C` the reset's own |
| `in srom`, `mrom`, `vrom`, `crom` | the fix layer's tiles, the Z80's program, the samples and the sprites' tiles |

The cartridge takes `name`, `maker`, `year`, `genre`, `screenshot`, `ngh` and `eyecatcher`. Three more fields name functions
that the system ROM calls: `player_start`, `demo_end` and `coin_sound`. Each takes and returns nothing. The machine has
no reset of its own for a program: the system ROM starts `main` each time it wants something, which
`BIOS_USER_REQUEST` says, and the variables are cleared at each start. What has to last is kept by the system ROM.

A watchdog resets the machine if nothing writes to `REG_DIPSW` for eight frames. Video memory is reached through
registers, and the chip needs 12 cycles between two writes. Copying an array in a loop takes longer than that.

This program shows a square that the stick moves:

```ghoul neogeo
cartridge { name: "MOVING SQUARE", ngh: 0x1234 }

const SCB1: u16 = 0x0000                // places in video memory: each sprite's tiles
const SCB2: u16 = 0x8000                // its size
const SCB3: u16 = 0x8200                // its line and its height
const SCB4: u16 = 0x8400                // its column

const empty: [u8; 128] in crom = asm { .fill 128 }          // tile 0
const square: [u8; 128] in crom = asm { .fill 128,$FF }     // 16x16 pixels of colour 15

let x: i16 = 152
let y: i16 = 104
let frames: u16

interrupt vblank @ $64 {
    *REG_IRQACK = 4                     // acknowledges it
    *REG_DIPSW = 0                      // the watchdog
    frames += 1
}

fn video(at: u16, value: u16) {
    *REG_VRAMADDR = at
    *REG_VRAMRW = value
}

fn main() {
    PALETTES[16 + 15] = 0x0FA0          // palette 1, colour 15
    *BACKDROP = 0x0135
    *REG_VRAMMOD = 1                    // a word on after each write
    video(SCB1 + 64, (&square as u32 >> 7) as u16)          // sprite 1's tile
    video(SCB1 + 65, 0x0100)            // and its palette
    video(SCB2 + 1, 0x0FFF)             // full size
    asm { andi.w #$F8FF,sr }            // the CPU takes interrupts from here
    while true {
        let now = frames
        while frames == now {}
        video(SCB3 + 1, (496 - y) as u16 << 7 | 1)          // one tile high
        video(SCB4 + 1, x as u16 << 7)
        let pad = ~*REG_P1CNT           // a 1 for what is held
        if pad & 1 != 0 { y -= 2 }
        if pad & 2 != 0 { y += 2 }
        if pad & 4 != 0 { x -= 2 }
        if pad & 8 != 0 { x += 2 }
    }
}
```

The Z80's program is necroassembler source, in a file of its own, and `REG_SOUND` sends it commands:

```
const driver: [u8; 0x2000] in mrom = asm {
    .z80 "sound.s"
    .goto $2000                         // fills it up to its size
}
const boom: [u8; 9472] in vrom = asm { .adpcm_a "boom.wav" }
```

It can use the program's names, such as `boom`. A program without `srom` data gets the assembler's own font there, with each
character at its ASCII code.

[Bomberpunk](../examples/ghoul/bomberpunk.neogeo.ghoul) does what a whole game needs: the title and the demo, credits and
`player_start`, two players, sound, and sprites in the order of their rows.

### Amiga

| | |
|---|---|
| Program | in chip RAM, wherever AmigaOS loads it |
| Variables | in chip RAM too, with the stack |
| Vectors, in RAM | `$64` to `$7C`, levels 1 to 7: `$6C` is the vertical blank, the copper and the blitter |

The program takes the machine over: it turns off interrupts and DMA, and enters supervisor mode with a trap. It keeps
the stack it started with. The Amiga is never given back.

```ghoul amiga
const LEVEL3: *addr = $6C

let copper: [u32; 2]

fn copper_move(reg: addr, value: u16) -> u32 { return ((reg as u32 & 0x1FE) << 16) | value as u32 }

interrupt vblank @ $6C {
    *INTREQ = 0x0020                    // acknowledges it
}

fn main() {
    *INTENA = 0x7FFF                    // every interrupt and all DMA off
    *DMACON = 0x7FFF
    asm {
        move.l #.super,$80
        trap #0
    .super:
        move.w #$2700,sr
        move.l usp,a0
        move.l a0,sp
    }
    copper[0] = copper_move(COLOR00, 0x0113)
    copper[1] = 0xFFFFFFFE              // the end of the list
    *BPLCON0 = 0x0200                   // no bitplanes
    *COP1LC = &copper
    *COPJMP1 = 0
    *LEVEL3 = vblank
    *DMACON = 0x8280                    // copper DMA on
    *INTENA = 0xC020                    // the vertical blank interrupt on
    asm { andi.w #$F8FF,sr }
    while true {}
}
```

### PlayStation

| | |
|---|---|
| Program | from `$80010000`, a PS-X EXE |
| Variables | after the program; the stack comes down from `$801FFFF0`, and 4 KB are kept for it |
| Scratchpad | `$1F800000` to `$1F8003FF`, with `@` |
| Vector, in RAM | `$80000080`, for every interrupt |

One handler takes them all, and tells them apart with `I_STAT`. What the vector holds is code, so the program writes
a jump there, past the cache, which may still have what was there before. The BIOS starts the program with its own
interrupts on. After `hook` they are off, and the BIOS no longer sees any.

```ghoul psx
const VECTOR: *u32 = $A0000080          // the exception vector, past the cache

struct Square { x: i16, y: i16, dx: i16, dy: i16 }

let square: Square = Square { x: 40, y: 30, dx: 2, dy: 1 }
let frames: u32

interrupt exception @ $80000080 {
    let why = *I_STAT & *I_MASK
    *I_STAT = ~why                      // a 0 acknowledges
    if why & 1 != 0 { frames += 1 }     // the vertical blank
}

fn hook() {
    asm { mtc0 $zero,$12 }              // the CPU takes no interrupts
    *I_MASK = 0
    *I_STAT = 0
    VECTOR[0] = 0x08000000 | ((exception as u32 >> 2) & 0x03FFFFFF)     // j exception
    VECTOR[1] = 0                                                       // nop
    asm {                               // the cache may hold the old vector: run something else
        li   $t0,0xA000F080             // that uses the same place in it
        li   $t1,0x03E00008             // jr $ra
        sw   $t1,0($t0)
        sw   $zero,4($t0)
        li   $t0,0x8000F080
        jalr $t0
        nop
    }
}

fn command(word: u32) {
    while *GPUSTAT & 0x04000000 == 0 {} // the GPU takes a new command
    *GP0 = word
}

fn move(s: *Square) {
    s->x += s->dx
    s->y += s->dy
    if s->x <= 0 || s->x >= 304 { s->dx = -s->dx }
    if s->y <= 0 || s->y >= 224 { s->dy = -s->dy }
}

fn main() {
    hook()
    *GP1 = 0                            // reset
    *GP1 = 0x06C60260                   // where the picture is on the screen
    *GP1 = 0x07040010
    *GP1 = 0x08000001                   // 320x240
    command(0xE1000400)
    *I_MASK = 1                         // the vertical blank
    asm {
        li   $t0,0x0401
        mtc0 $t0,$12                    // the CPU takes interrupts from here
    }
    let top: u32 = 240                  // the buffer being drawn: line 0 or 240
    while true {
        command(0xE3000000 | top << 10)
        *GP0 = 0xE4000000 | (top + 239) << 10 | 319
        *GP0 = 0xE5000000 | top << 11
        command(0x02402010)             // clear it
        *GP0 = top << 16
        *GP0 = 0x00F00140
        move(&square)
        command(0x604080FF)             // the square
        *GP0 = (square.y as u32) << 16 | square.x as u32
        *GP0 = 0x00100010
        let now = frames
        while frames == now {}
        *GP1 = 0x03000000               // the display on, showing it
        *GP1 = 0x05000000 | top << 10
        top = 240 - top
    }
}
```

- **Registers.** The first four arguments are in `$a0` to `$a3`, and the others on the stack. The result is in `$v0`. A
  function leaves `$s0` to `$s7` and `$fp` as they were. `$k0` and `$k1` are the handlers'.
- **Widths.** A value narrower than 32 bits fills its register when it is passed, returned or used in `asm`, extended as
  its type says.
- **The GTE** is used in `asm`, and is turned on with bit 30 of the status register: `li $t0,0x40000401`. An interrupt
  that arrives at a GTE command returns past it, as the command has already run.
- **BIOS calls** work in `asm`. They expect 16 bytes free on the stack for their first four arguments.

[Bomberpunk](../examples/ghoul/bomberpunk.psx.ghoul) has the same rules and bots as on the Neo Geo, and its own video
and sound. It draws all of each frame again, with fire and lights added to what is behind them. Its pictures are packed,
and it sends them to video memory by DMA. A timer's interrupt plays its songs on the sound chip.

### Super Nintendo

| | |
|---|---|
| Program and constants | bank 0, `$8000` to `$FFBF` |
| `in far` constants | the banks after it, from `$018000`, with each in one bank: 32 KB at most |
| Variables | the direct page, `$00` to `$FF`, then `$0100` up; the stack comes down from `$1FFF` |
| `in far` variables | `$7E2000` to `$7FFFFF`, with each in one bank: 64 KB at most |
| Vectors, in ROM | `$FFEA` NMI, the vertical blank, and `$FFEE` IRQ |

The cartridge is a LoROM one. `cartridge` takes `title`, `region`, `version` and `sram`.

The CPU has 24-bit addresses, in banks of 64 KB. A pointer has 16 bits and reaches bank 0, where the program, its
variables and the registers are. What doesn't fit there is declared `in far`, and a `*far T` points to it:

```ghoul snes
const level: [u8; 30000] in far = asm { .fill 30000 }   // or .incbin
let map: [u16; 2048] in far

fn tile(at: u16) -> u8 { return level[at] }             // no pointer needed
fn first(from: *far u8) -> u8 { return *from }

fn start() {
    let a = first(&level[100])
    let b = first(&map[0] as *far u8)
    let near: *u8 = &level[0]           // error: expected *u8, found *far u8: it has no room for the bank, which 'as u32' gives with the rest
}
```

- `as` turns a near pointer into a far one, and not back.
- A far pointer takes 4 bytes, of which the CPU uses 3. `as u32` gives its 24-bit address, which DMA takes in two parts.
- An index or a step never changes the bank, as nothing is in two.
- `@` with an address past `$FFFF` makes a variable far: `let map: [u16; 2048] @ $7F0000`. Battery memory is a pointer, as the
  start would clear a variable: `const SAVE: *far u8 = $700000`.

The registers are all `u8`, a name for each half. A pair is declared again as `*u16`. This program shows a sprite and
moves it with the pad:

```ghoul snes
cartridge { title: "MOVING SPRITE" }

const PPU: *u8 = $2101
const VMADD: *u16 = $2116               // VMADDL and VMADDH as one
const A1T0: *u16 = $4302
const DAS0: *u16 = $4305
const PAD: *u16 = $4218                 // JOY1L and JOY1H

struct Sprite { x: u8, y: u8, tile: u8, flags: u8 }

const colours: [u16; 4] = [0, 0x7FFF, 0x001F, 0x03E0]
const tiles: [u8; 32] in far = asm {    // in a bank after the first
    .db $3C,$00,$7E,$00,$DB,$24,$DB,$24,$FF,$00,$FF,$00,$FF,$00,$DB,$00
    .fill 16
}

let ghost: Sprite = Sprite { x: 120, y: 100, tile: 0, flags: 0x30 }
let frames: u16

interrupt vblank @ $FFEA {
    let ignored = *RDNMI                // acknowledges it
    frames += 1
}

fn upload(from: *far u8, to: u16, len: u16) {
    *VMADD = to
    *DMAP0 = 1                          // two registers in turn
    *BBAD0 = 0x18                       // VMDATAL and VMDATAH
    *A1T0 = from as u32 as u16
    *A1B0 = (from as u32 >> 16) as u8   // the bank
    *DAS0 = len
    *MDMAEN = 1
}

fn main() {
    *INIDISP = 0x80                     // the screen off
    *NMITIMEN = 0
    for i in 0..0x33 {                  // the PPU's registers start with anything in them
        PPU[i] = 0
        PPU[i] = 0
    }
    *OAMADDL = 0
    *OAMADDH = 0
    for i in 0..128 {                   // every sprite below the screen
        *OAMDATA = 0
        *OAMDATA = 224
        *OAMDATA = 0
        *OAMDATA = 0
    }
    for i in 0..32 { *OAMDATA = 0 }
    *VMAIN = 0x80
    *CGADD = 128
    for c in colours {
        *CGDATA = *c as u8
        *CGDATA = (*c >> 8) as u8
    }
    upload(&tiles[0], 0, 32)
    *TM = 0x10                          // sprites only
    *NMITIMEN = 0x81                    // an NMI each vblank, and the pads read
    *INIDISP = 0x0F
    while true {
        let now = frames
        while frames == now {}
        *OAMADDL = 0
        *OAMADDH = 0
        *OAMDATA = ghost.x
        *OAMDATA = ghost.y
        *OAMDATA = ghost.tile
        *OAMDATA = ghost.flags
        while *HVBJOY & 1 != 0 {}       // the pads are being read
        let pad = *PAD
        if pad & 0x0100 != 0 { ghost.x += 1 }
        if pad & 0x0200 != 0 { ghost.x -= 1 }
    }
}
```

- **Registers.** The first value passed that takes up to 16 bits is in A and the second in X. The others go in the function's
  locals. The result is in A, with the high half of a 32-bit one in X. A `u8` is extended to 16 bits.
- **Widths.** A, X and Y are 16 bits wide at every call, return and `asm` block.
- **The data bank** and the direct page register are 0. A block that changes the bank puts it back, and never touches the
  other, as handlers rely on it.
- **Speed.** With a 1 in `MEMSEL`, banks `$80` up run faster than the same ones from `$00`. The program goes on there once it
  jumps, and so does a handler: `jml .fast|$800000` and the label `.fast:` in a block.

[Bomberpunk](../examples/ghoul/bomberpunk.snes.ghoul) has the same rules and bots as on the Neo Geo, and its own video. It
sends only what changed in each vertical blank, and gives the sound chip its program, an `in far` constant with `.spc700`
source.
- **The console's own multiplication and division** registers are the program's. The compiler uses routines, as a
  handler could come between the steps.
- **The sound CPU** runs programs of its own, which Ghoul doesn't compile.

### Game Boy and Game Boy Color

| | |
|---|---|
| Program and constants | `$0150` to `$7FFF`, or to `$3FFF` if there are constants `in bank` |
| `in bank(n)` constants | `$4000` to `$7FFF`, in bank n of the cartridge: 16 KB at most in each |
| Variables | `$C000` to `$DFFF`; the stack comes down from the end |
| `in zp` variables | the high RAM, `$FF80` to `$FFFE` |
| Vectors, in ROM | `$40` the vertical blank, `$48` the LCD, `$50` the timer, `$58` the serial port, `$60` the buttons |

`cartridge` takes `title`, `manufacturer`, `cgb`, `license`, `sgb`, `type`, `ram_size`, `destination`, `old_license` and
`version`. With `cgb: 0x80` the program runs on both machines and may use what the Color adds, and with `0xC0` it says that
it needs a Color. To tell them apart, `*VBK` reads `0xFF` on the first.

`main` starts with the LCD on, which only goes off in the vertical blank. This program shows a sprite and moves it with the
pad:

```ghoul gameboy
cartridge { title: "MOVING SPRITE" }

struct Sprite { y: u8, x: u8, tile: u8, flags: u8 }

const SPRITES: *Sprite = $FE00          // 40 of them
const TILES: *u8 = $8000
const MAP: *u8 = $9800

const tile: [u8; 16] = [
    0x3C, 0, 0x7E, 0, 0xDB, 0x24, 0xDB, 0x24, 0xFF, 0, 0xFF, 0, 0xFF, 0, 0xDB, 0,
]

let ghost: Sprite = Sprite { y: 80, x: 84, tile: 1, flags: 0 }      // from 16 lines over the screen, and 8 to its left
let frames: u8

interrupt vblank @ $40 { frames += 1 }

fn main() {
    while *LY != 144 {}                 // the LCD only goes off in the vertical blank
    *LCDC = 0
    for i in 0..16 {
        TILES[i] = 0                    // tile 0 is empty,
        TILES[i + 16] = tile[i]         // and 1 the ghost
    }
    for i in 0..1024 { MAP[i] = 0 }     // the maker's logo goes
    for i in 0..40 { SPRITES[i].y = 0 }
    *SCY = 0
    *BGP = 0xE4                         // each colour's shade, 0 the lightest
    *OBP0 = 0xE4
    *IE = 1                             // the vertical blank's interrupt
    *LCDC = 0x93                        // the LCD on, with the background and the sprites
    asm { EI }
    while true {
        let now = frames
        while frames == now {}
        *SPRITES = ghost                // sprites and tiles are only open in the blank
        *JOYP = 0x20                    // the pad, not the buttons
        let pad = *JOYP
        pad = *JOYP                     // it takes a moment to answer
        if pad & 1 == 0 { ghost.x += 1 }                    // a 0 is pressed
        if pad & 2 == 0 { ghost.x -= 1 }
        if pad & 4 == 0 { ghost.y -= 1 }
        if pad & 8 == 0 { ghost.y += 1 }
    }
}
```

A cartridge with more than 32 KB has banks, and `$4000` to `$7FFF` shows one of them at a time. A constant says which one it
is in, and is otherwise as any other: an array, whose address is a `*u8`. The program switches the banks:

```ghoul gameboy
cartridge { type: 0x19 }                // an MBC5: a write to $2000 chooses the bank

const ROM_BANK: *u8 = $2000

const map1: [u8; 12000] in bank(2) = asm { .fill 12000,1 }      // or .incbin
const map2: [u8; 12000] in bank(3) = asm { .fill 12000,2 }

let map: [u8; 360]

fn load(which: u8) {
    *ROM_BANK = which                   // from here on $4000 is this bank's
    for i in 0..360 as u16 { map[i] = map1[i] }             // map2 is at the same address
}

fn start() {
    load(2)
    load(3)
}
```

- Nothing checks that the right bank is in. A handler that switches banks puts back the one it found, which the program has
  to keep in a variable.
- Those of one bank follow each other in the order that they are declared.
- The program itself, and the constants without a bank, are in bank 0.

- **Registers.** Arguments and locals are in B, C, D and E, or in memory; A and HL are what every operation works with. A
  `u8` result is in A, a `u16` in HL. `in b`, `c`, `d`, `e`, `bc` and `de` pin.
- **`asm` blocks** can change every register but those of pinned locals, and leave the stack as it was.
- **Names** of registers are taken in `asm`: a variable called `b` or `hl` can't be used there.

[Bomberpunk](../examples/ghoul/bomberpunk.gameboy.ghoul) is for the Color. Its rules and bots are the Neo Geo's, for one player.
Blocks, bombs and fire are tiles of the background, as there can only be ten sprites on a line. Its pictures are in
four banks, and its handler copies what changed to video memory and plays the music.

### NES

| | |
|---|---|
| Program | from `$C000`, or from `$8000` with `prg_roms: 2` |
| Tiles | `in chr`, 8 KB for each of `chr_roms` |
| Variables | zero page, then `$0200` to `$07FF` |
| Vectors, in ROM | `$FFFA` NMI, `$FFFE` IRQ |

The sound chip's interrupts are turned off, and the PPU is left alone until it has warmed up.

```ghoul nes
cartridge { prg_roms: 1, chr_roms: 1 }

let frames: u8

interrupt nmi @ $FFFA { frames += 1 }

fn wait_vblank() { while *PPUSTATUS & 0x80 == 0 {} }

fn main() {
    *JOY2 = 0x40                        // no frame interrupts from the sound chip
    *DMC_FREQ = 0                       // nor from its samples
    *PPUCTRL = 0
    *PPUMASK = 0
    let stale = *PPUSTATUS              // the flag may be set at power-on: reading clears it
    wait_vblank()
    wait_vblank()
    // ... the palette and the picture, while the display is off
    *PPUCTRL = 0x80                     // an NMI at each vblank
    *PPUMASK = 0x1E                     // the display on
    while true {
        let now = frames
        while frames == now {}
        // ... the game, once a frame
    }
}
```

### Commodore 64

| | |
|---|---|
| Program | from `$0801`, with a BASIC line that starts it |
| Variables | zero page `$02` to `$8F`, then after the program, up to `$9FFF` |
| Vectors, in RAM | `$0314` (`CINV`) IRQ and `$0318` (`NMINV`) NMI, through the KERNAL; `$FFFE` and `$FFFA` with the KERNAL switched out |

The KERNAL's own interrupt comes from a CIA. Interrupts are masked and the CIAs' turned off before `CINV` is
replaced. BASIC's zero page is the program's, so it never returns to BASIC.

```ghoul c64
let frames: u8

interrupt raster @ $0314 {
    *VICIRQ = 1                         // acknowledges it
    frames += 1
}

fn main() {
    asm { SEI }
    *CIAICR = 0x7F                      // the CIAs' interrupts off,
    *CI2ICR = 0x7F
    let first = *CIAICR                 // and what they hold dropped
    let second = *CI2ICR
    *CINV = raster
    *SCROLY = 0x1B                      // bit 7 is bit 8 of the raster line
    *RASTER = 250
    *IRQMSK = 1
    asm { CLI }
    while true {
        let now = frames
        while frames == now {}
        // ... the game, once a frame
    }
}
```

### Atari 2600

| | |
|---|---|
| Program | `$F000` to `$FFFF` |
| Variables | `$80` to `$FF`, 128 bytes shared with the stack |
| Vectors | none: nothing raises an interrupt |

The program draws every line of the picture as the beam goes, 76 cycles each. Ghoul suits the game, which runs while
nothing is drawn, with the timer to know when that ends. The picture's own loop is usually `asm`.

```ghoul atari2600
fn wait_timer() { while *INTIM != 0 {} }

fn main() {
    while true {
        *VBLANK = 2
        *VSYNC = 2                      // three lines: the frame starts
        for i in 0..3 { *WSYNC = 0 }
        *VSYNC = 0
        *TIM64T = 43                    // 37 lines without a picture
        // ... the game, once a frame
        wait_timer()
        *WSYNC = 0
        *VBLANK = 0
        for line in 0..192 {
            *WSYNC = 0
            *COLUBK = line
        }
        *VBLANK = 2
        *TIM64T = 35                    // and 30 more
        wait_timer()
        *WSYNC = 0
    }
}
```

### Apple II+

| | |
|---|---|
| Program | from `$0803`; past `$1FFF` a warning says that the first hi-res page is there |
| Variables | zero page, then from `$6000` |
| Vectors | none: nothing raises an interrupt |

There is nothing to set up but the screen's mode. Zero page is the program's, so it never returns to the Monitor.

```ghoul apple2
const SCREEN: *u8 = $0400

fn main() {
    *TXTSET = 0                         // text, from the first page
    *LOWSCR = 0
    while true {
        let key = *KBD
        if key & 0x80 != 0 {            // a key is down
            *KBDSTRB = 0                // taken
            *SCREEN = key
        }
    }
}
```
