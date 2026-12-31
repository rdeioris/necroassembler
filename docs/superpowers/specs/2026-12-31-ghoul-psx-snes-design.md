# Ghoul on the PlayStation and the Super Nintendo — design

Date: 2026-12-31. Status: draft. The [questions](#questions) at the end are open; the text follows the
recommended answer to each.

This adds two targets to Ghoul: `psx` (MIPS R3000A) and `snes` (65816). The language stays as
[its spec](2026-12-30-ghoul-language-design.md) describes, with `$` and `0x` as two spellings of one number. This
document has only what is new or different.

## Scope

In:

- both targets from the command line, the playground and VS Code;
- a game for each in `examples/ghoul`, and a section for each in the guide.

Out, for later:

- PlayStation: the GTE as part of the language (it works in `asm`), the CD, and living beside the BIOS;
- Super Nintendo: code outside bank 0, HiROM, FastROM, and code for the sound CPU (its program can be
  included as data);
- an emulated Super Nintendo in `necro-vm`, so no running or debugging of SNES programs in the playground or VS Code.

## What the repository has

| | `psx` | `snes` |
|---|---|---|
| Assembler | yes, with 55 predefined names | yes, with 106 predefined names, LoROM header and vectors |
| Examples in assembly | 15 | 10 |
| Emulated in `necro-vm` | the whole machine | nothing, not even the CPU |
| Playground and VS Code | run and debug | assemble only |
| MAME on the build box | yes, with our stand-in BIOS or OpenBIOS | yes, with our own sound boot ROM |

## What changes in the language

| | `psx` | `snes` |
|---|---|---|
| `*T` and `addr` | 32 bits | 16 bits, in bank 0 |
| `*far T`, `in far` | no | yes |
| Byte order | low byte first | low byte first |
| Struct padding | fields start at a multiple of their size, up to 4 | none |
| `in zp` | no | yes: the direct page |
| Pins | `v0 v1 a0`-`a3 t0`-`t9 s0`-`s7 fp` | `a x y` |
| Recursion, and functions shared with a handler | allowed | an error, as on the 6502 |
| Hexadecimal in `asm` | `0x` only: `$` starts a register | `$` and `0x` |
| Comments in `asm` | `#`; a `;` separates instructions | `;` |

Pins are written without the `$` of MIPS assembly, because `$a0` is the number 160 in Ghoul.

## PlayStation

### Sample

```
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

`command` and the handler should come out close to this:

```
command:
        lui     $t0, 0x1F80
        lui     $t2, 0x0400
.L1:    lw      $t1, 0x1814($t0)
        nop
        and     $t1, $t1, $t2
        beq     $t1, $zero, .L1
        nop
        jr      $ra
        sw      $a0, 0x1810($t0)
exception:
        addiu   $sp, $sp, -16
        sw      $t0, 0($sp)
        sw      $t1, 4($sp)
        sw      $t2, 8($sp)
        ; ... the body
        lw      $t0, 0($sp)
        lw      $t1, 4($sp)
        lw      $t2, 8($sp)
        addiu   $sp, $sp, 16
        mfc0    $k0, $14
        nop
        lw      $k1, 0($k0)             # a GTE command there has already run
        nop
        srl     $k1, $k1, 25
        xori    $k1, $k1, 0x25
        bne     $k1, $zero, .L2
        nop
        addiu   $k0, $k0, 4
.L2:    jr      $k0
        rfe
```

I compiled this whole program by hand and ran it. In `necro-vm` the square and the frame count are right, with and without
OpenBIOS, and in MAME the picture is right. Today's compiler also accepts the source, once its registers are declared and
the handler's address is one of the Mega Drive's.

### Memory and start

| | |
|---|---|
| Program | from `$80010000`, a PS-X EXE |
| Variables | after the program, up to the stack |
| Stack | down from `$801FFFF0`; at least 4 KB are kept for it |
| Scratchpad | `$1F800000`, 1 KB: placed with `@`, as in `let matrix: [i16; 9] @ $1F800000` |

- The EXE's header sets the stack and `$gp`. `$gp` points into the variables, so the first 64 KB of them are reached
  with one instruction instead of two. The largest go last.
- Before `main` the compiler clears the variables and stores their initial values. It does that itself: the header can
  ask the BIOS to clear them, but `necro-vm` and our stand-in BIOS ignore that.
- The BIOS starts the program with its own interrupts on. As on the C64, the program turns them off.
- There is no `cartridge` block.

### Interrupts

The R3000 has one vector for everything: `$80000080`, in RAM. A Ghoul program has one handler there and tells the
sources apart with `I_STAT`. A made-up vector for each source would break the rule that `@` is a real address.

What is stored there is code, not an address, so `*VECTOR = exception` can't work. The program writes a jump, as `hook`
does above. Two things need care, and the guide will explain them:

- The write goes through `$A0000080`, the same memory without the cache.
- The cache can still hold the BIOS's old code. The BIOS has a call to flush it, but `necro-vm` without OpenBIOS stops at any
  BIOS call. The seven lines above work with either. My runs also passed without them, so this protects against
  what the hardware documentation says and not something I have seen fail.

After this the BIOS no longer sees interrupts, so its calls that wait for one don't work.

The handler saves only the registers that it and the functions it calls use, on the stack of the code it interrupts. It
saves `HI` and `LO` if something in it multiplies or divides. `$k0` and `$k1` belong to handlers: no other
code uses them.

**GTE commands.** When an interrupt arrives at a GTE command, the command runs, and the address to return to is still the
command's own. Returning there would run it twice, so every handler steps over it, as the BIOS does. That is the
last part of the handler above. I haven't run a program with GTE commands through it yet.

### Calls and registers

| Registers | Use |
|---|---|
| `a0`-`a3` | the first four arguments; the rest go on the stack |
| `v0` | the result |
| `v0 v1 a0`-`a3 t0`-`t9`, `HI`, `LO` | a function may change them |
| `s0`-`s7`, `fp` | a function leaves them as they were |
| `at` | the assembler's |
| `gp`, `k0`, `k1` | fixed, as above |

A value narrower than 32 bits fills the whole register when it is passed, returned or used by an `asm` block, extended as its
type says. A pinned parameter follows this too, so hand-written code can use it at once.

This is the usual MIPS convention, except that the caller leaves no 16 bytes for the first four arguments. BIOS
functions expect them, so an `asm` block that calls one makes the room itself.

### Delay slots

- **After a load**, the next instruction still sees the old value. The compiler puts something else there, or a `nop`.
- **After a branch or jump**, the next instruction always runs. The compiler moves an earlier one there, or puts a `nop`.
- Only an instruction of the same source line is moved, so breakpoints and stepping stay exact. Reads and writes of memory
  that the source asks for never change order.
- `mult` and `div` are kept two instructions away from an earlier `mflo` or `mfhi`, as the CPU needs.

The CPU multiplies and divides, so this target needs no routines.

### `asm`

- A local is a register: `addiu speed,speed,1`. A top-level variable is a label: `lw $t0,score`.
- A block may change what a function may change. A write to `s0`-`s7`, `fp`, `gp`, `sp`, `k0` or `k1` that the compiler
  recognises, with no save, is an error.
- Inside a block the delay slots are the programmer's. At its edges they are the compiler's: a load just before or at the end
  of a block gets its `nop`. A block that ends in a branch or jump is an error, as its delay slot would be outside.

### Registers of the machine

Most are 32 bits wide. The timers, the SPU and most of `JOY_` are 16, and `JOY_DATA` and `CDROM` are 8. `D0_MADR` and the
like hold an address, so `*D2_MADR = &list` works. `GP0`/`GPUREAD` and `GP1`/`GPUSTAT` are pairs at one
address, one written and one read. `RAM`, `RAM_UNCACHED`, `SCRATCHPAD`, `IO` and `BIOS` are places, not registers.

## Super Nintendo

### Sample

```
cartridge { title: "MOVING SPRITE" }

const PPU: *u8 = $2101
const VMADD: *u16 = $2116               // VMADDL and VMADDH as one
const A1T0: *u16 = $4302
const DAS0: *u16 = $4305
const JOY1: *u16 = $4218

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
        let pad = *JOY1
        if pad & 0x0100 != 0 { ghost.x += 1 }
        if pad & 0x0200 != 0 { ghost.x -= 1 }
    }
}
```

`upload` and the handler should come out close to this:

```
upload: STA VMADD
        TXY
        SEP #$20
        LDA #1
        STA DMAP0
        LDA #$18
        STA BBAD0
        LDX upload_from
        STX A1T0
        LDA upload_from+2
        STA A1B0
        STY DAS0
        LDA #1
        STA MDMAEN
        REP #$20
        RTS
vblank: REP #$30
        PHA
        PHB
        PHK
        PLB
        SEP #$20
        LDA RDNMI
        REP #$20
        INC frames
        PLB
        PLA
        RTI
```

I compiled this one by hand too. In MAME the sprite appears, and moves right while the pad's
right button is held. Today's compiler accepts the source too, without `far` and with its registers declared.

### Memory and start

| | |
|---|---|
| Program and constants | bank 0, `$8000` to `$FFBF`: 32,704 bytes |
| `in far` constants | the banks after it, from `$018000`; each stays in one bank, so 32 KB at most |
| Variables | the direct page `$00`-`$FF`, then `$0100` up |
| Stack | down from `$1FFF`; the compiler knows how deep it gets, `asm` aside |
| `in far` variables | `$7E2000` to `$7FFFFF`: 120 KB |

- The cartridge is LoROM. `cartridge` takes `title`, `region`, `version` and `sram`.
- The 65816 starts as a 6502. Before `main` the compiler does `CLC`, `XCE` and `REP #$38`, which leaves native mode, 16-bit
  registers and no decimal mode. It then sets the stack, clears the variables and stores their initial values.
- The direct page register and the data bank are 0 from reset, and compiled code keeps them so. All of the registers, the first
  8 KB of RAM and bank 0's ROM are then within reach of a 16-bit address.
- The rest is the program's: the screen off, the PPU's registers, video memory.

### Pointers and banks

`*T` and `addr` are 16 bits and reach bank 0, where variables, registers and most constants are. What doesn't fit there is
declared `in far`, and a pointer to it is a `*far T`:

```
const level: [u8; 30000] in far = asm { .incbin "level.bin" }
let map: [u16; 2048] in far

fn tile(at: u16) -> u8 { return level[at] }             // no pointer needed: LDA f:level,X
fn first(from: *far u8) -> u8 { return *from }          // LDA [from]
```

- `&level[0]` is a `*far u8`. Using it as a `*u8` is an error. `as` turns a near pointer into a far one.
- A far pointer takes 4 bytes in memory, of which the CPU uses 3. That keeps it to two 16-bit moves. `as u32` gives the
  24-bit address, which DMA needs.
- Adding to a far pointer never changes its bank, since nothing crosses one.
- `@` with an address past `$FFFF` makes a thing far too: `let map: [u16; 2048] @ $7F0000`. Battery memory is a pointer, so that
  the start doesn't clear it: `const SAVE: *far u8 = $700000`.

### 8 and 16 bits

- X and Y are always 16 bits wide. A is 16 bits, and 8 while the program works on bytes that need an exact access, such as a
  register.
- The compiler follows the width through each function and writes `REP` and `SEP` only where it changes. All three are 16 bits
  wide at every call, return and `asm` block.
- A `u16` is read or written by one instruction, so a handler never sees half of one. A `u32` still takes two.

### Interrupts

| Address | Interrupt |
|---|---|
| `$FFEA` | NMI, the vertical blank |
| `$FFEE` | IRQ, the timer or the cartridge |

These are the native mode vectors, in ROM. `COP`, `BRK` and `ABORT` have vectors too, but nothing raises them unasked, so
they go to the endless loop with the others that have no handler.

A handler starts with whatever widths it interrupted. It sets them to 16 bits, saves those of A, X and Y that it uses, and
saves the data bank and sets it to 0. The bank is there because an `asm` block can be in the middle of an `MVN` to `$7E`, and an
NMI can't be masked. `RTI` puts the widths back.

### Calls and registers

- The first argument of up to 16 bits goes in A and the second in X. The rest go in the function's locals.
- A result of 16 bits or less comes back in A. A 32-bit result or a far pointer has its high half in X.
- A `u8` in A or X is extended to 16 bits, as on the PlayStation.
- `in a`, `in x` and `in y` take values of 8 or 16 bits.
- Locals have fixed addresses, in the direct page first, by how often they are used. Recursion is an error, and so is a function
  shared by a handler and the code it interrupts. The CPU can keep locals on its stack instead, but every access costs
  a cycle more, and it has no pointer mode for one that is as cheap.

### `asm`

- A local is a memory address, as on the 6502.
- A block starts with 16-bit A, X and Y. It can change the widths with `REP` and `SEP`, and has to put them back before it ends. The compiler
  follows those two, and a block that ends with others is an error.
- It may change A, X, Y and the flags, and must leave the data bank as it was. The direct page register must stay 0 all the time, as handlers rely on it.

### Multiplying and dividing

The CPU has neither. The console has registers for 8-bit multiplication and 16-by-8 division, but the compiler doesn't use them: a
handler that did the same would break the result halfway. It uses routines, as on the 6502, and a program can use the
registers itself.

### Registers of the machine

All are `u8`, as the assembler names each half. Pairs are declared again as `u16`, like `VMADD` above. The names from `MPYL` to
`STAT78`, and from `RDNMI` to `JOY2H`, are read-only. `WRAM` is a place, not a register.

## The compiler

- **PlayStation.** A backend of its own, `backend/mips`. The 68000's register allocation colours a graph of what is needed at the same time,
  which suits 32 registers as well as 16, so it moves to a shared module that both use.
- **Super Nintendo.** A backend of its own, `backend/w65816`. The 6502's writes everything as single bytes, and that decision is
  in all of its instruction selection. Its output would run here, but a 16-bit addition would take seven instructions and not
  four. Two parts carry over and become shared: the preparation of three-address code for few registers, and the
  placing of locals at fixed addresses.
- **Shared middle.** `far` in the lexer, types, checker and three-address code; alignment up to 4; the reading of `asm` blocks learns
  each CPU's comments; the emitter learns MIPS's comments, numbers and data directives. The checks that ask today for "the 6502" ask
  instead for "locals at fixed addresses".

## Checking

**PlayStation**, as the existing targets, all on `necro-vm`: programs that run, random programs against the evaluator, an interrupt at each
instruction, the order of accesses, and pinned costs. The CPU there models the delay slots, so a missing `nop` fails a test. Some
runs are repeated with OpenBIOS. The example's picture is pinned and compared with MAME.

**Super Nintendo.** A 65816 is added to `necro-vm` as a CPU only, with plain memory around it. No picture, sound or DMA. This is how the
68000 and 6502 backends are already tested: a CPU and some memory, not the whole machine. It allows the same tests as the
others, inside `cargo test`. The CPU itself is checked against published test vectors, as the 6502, 68000 and Z80 are. The
example and a few whole programs run in MAME on the build box, with the pad and the picture.

**Both**: every program in the guide is compiled by a test, and the playground's and VS Code's tests gain a project for each.
The PlayStation's also stops at a breakpoint. The SNES's checks that errors and the assembly show.

## Build order

1. The shared middle: `fixed locals` and alignment as properties of a CPU, comments in `asm`, the shared allocator.
2. The MIPS backend and `psx` on the command line, with its tests.
3. The PlayStation's example, guide section, playground and VS Code.
4. The 65816 in `necro-vm`, for tests.
5. `far`, the 65816 backend and `snes` on the command line, with its tests.
6. The SNES's example, guide section, playground and VS Code.

Each step ends with its tests passing. The PlayStation is finished before the SNES starts.

## Questions

1. **How is SNES output tested?** Nothing in the repository runs a 65816.
   - *a (recommended)*: add only the CPU to `necro-vm`, for tests, and use MAME for whole programs.
   - *b*: MAME only. Nothing is added to `necro-vm`, but the thorough tests then need Docker and don't run in `cargo test`.
   - *c*: a whole emulated Super Nintendo with its debugger. That is a project of its own, like the Mega Drive's.
2. **How wide is a pointer on the SNES?**
   - *a (recommended)*: 16 bits, with `*far T` for what is outside bank 0. The source shows where the slower, larger pointers are.
   - *b*: 24 bits everywhere. One kind of pointer and no new word, but every pointer costs more, even to a variable next door.
   - *c*: 16 bits only. Nothing new, but data in other banks can only be named or sent by DMA, never passed to a function.
3. **Who installs the PlayStation's handler?**
   - *a (recommended)*: the program writes the jump at `$80000080`, as in `hook`. It is the rule for vectors in RAM on the C64 and Amiga.
   - *b*: the compiler does it before `main`. The source is shorter, but the compiler takes the machine from the BIOS unasked.
4. **Are these additions by the compiler all right?** The spec lists what the compiler adds, and these are new:
   - PlayStation: `$gp` set through the EXE's header; every handler steps over an interrupted GTE command.
   - SNES: `CLC`, `XCE`, `REP #$38` at the start; every handler sets the widths, and saves the data bank and sets it to 0.
