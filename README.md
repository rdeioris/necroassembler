<p align="center"><img src="logo/necroassembler-logo.svg" alt="necroassembler" width="560"></p>

# necroassembler

Assemblers for old CPUs and consoles, written in Rust, with bindings for Python and WebAssembly
(so the same assembler runs in a browser).

> **Version 0.9 is a rewrite.** The original pure-Python framework lives in [`legacy/`](legacy/).
> See [Migrating from the Python version](#migrating-from-the-python-version).

| Target | Kind | Notes |
|---|---|---|
| `6502` | CPU | MOS 6502, all official opcodes |
| `z80` | CPU | Zilog Z80, documented and undocumented instructions (IXH/IXL, SLL, DDCB copies) |
| `lr35902` | CPU | Sharp LR35902 / SM83 (Game Boy) |
| `68000` | CPU | Motorola 68000, every instruction and addressing mode, Motorola source format |
| `arm` | CPU | ARM7TDMI (ARMv4T) in ARM state, GNU syntax, literal pools; `.thumb` switches to Thumb |
| `thumb` | CPU | The same CPU starting in Thumb state |
| `mips` | CPU | MIPS I / R3000A, little-endian, GNU syntax and macros, GTE commands |
| `ppc` | CPU | PowerPC 750CL (Gekko / Broadway), GNU syntax and extended mnemonics, paired singles |
| `nes` | platform | 6502 + iNES header, CHR tiles from BMP/PNG |
| `gameboy` | platform | LR35902 + cartridge header, logo, header and global checksums, 2bpp tiles |
| `sms` | platform | Z80 + `TMR SEGA` header with checksum, 4bpp tiles |
| `genesis` | platform | 68000 + Mega Drive / Genesis header, ROM end and checksum, 4bpp tiles |
| `amiga` | platform | 68000 + AmigaOS executable (code, data and bss hunks) with relocations, custom chip symbols |
| `gba` | platform | ARM7TDMI + Game Boy Advance header and complement check, 4bpp/8bpp tiles, I/O register symbols |
| `psx` | platform | R3000A + PlayStation executable (PS-X EXE), hardware register symbols |
| `gamecube` | platform | Gekko + GameCube / Wii executable (DOL), hardware register and SPR symbols |

x86 from the legacy version is still to be ported.

## How it is tested

* **Unit tests** for the core and every CPU: `cargo test`.
* **Conformance** against reference assemblers, over every instruction form and many invalid ones
  ([tools/conformance](tools/conformance/conformance.py)): ca65 for the 6502, GNU as for the Z80, the
  68000, ARM, Thumb, MIPS and PowerPC, rgbasm for the Game Boy. Every form the reference accepts encodes identically, apart from
  the deliberate differences listed in the script (for example, the 68000 rejects `subq.b #1,a0`,
  which GNU as accepts although the CPU cannot execute it).
* **Emulator tests** ([tests/emulator](tests/emulator)): small programs (CRC-16, multiplication,
  macros, block moves…) are assembled into real ROMs, run in MAME (NES, Game Boy, Master System,
  Mega Drive, Amiga 500, Game Boy Advance, PlayStation) or Dolphin (GameCube, read through its GDB
  stub), and their results are read back from RAM.
  The Game Boy, Amiga, GBA and PlayStation need a boot ROM: free stand-ins written for this assembler live in
  [tests/emulator/support](tests/emulator/support) (the Amiga one loads and relocates the test's
  AmigaOS executable, hunk by hunk, and the PlayStation one the PS-X EXE, so the executable formats
  are tested too).

The tools run in a Docker image: `docker build -t necro-tools tools/docker` (give the emulator
tests `--shm-size=1g`, as Dolphin keeps the emulated memory in `/dev/shm`).

## Command line

```sh
cargo install --path crates/necro-cli
necro -t gameboy game.s -o game.gb
necro -t nes -I include -D DEBUG=1 --symbols game.sym --listing game.lst game.s
necro --targets
```

## Python

```sh
pip install maturin
cd crates/necro-py && maturin develop --release
```

```python
>>> from necroassembler import assemble
>>> r = assemble("LDA #$11\nSTA $1111", "6502")
>>> r.bytes
b'\xa9\x11\x8d\x11\x11'
>>> assemble("start: JP start\n.include \"lib.s\"", "z80", files={"lib.s": b"NOP"}).symbols
{'start': 0}
>>> assemble("LDA (", "6502")
necroassembler.AssemblyError: <input>:1:5: error: expected a value
```

Without `files`, includes are read from disk (relative to the source, then `include_paths`).
`python -m necroassembler -t nes game.s` works too.

## Browser (WebAssembly)

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.127
sh tools/build-web.sh          # builds web/pkg
python -m http.server -d web   # the playground in web/index.html
```

```js
import init, { assemble, targets, mnemonics } from "./pkg/necro_wasm.js";
await init();
const r = assemble(source, "gameboy", { "tiles.png": pngBytes, "lib.s": "NOP" });
if (r.ok) save(r.bytes);                       // Uint8Array, plus r.symbols, r.listing, r.warnings
else for (const d of r.diagnostics) mark(d.line, d.column, d.length, d.message);
```

## Syntax

* Numbers: `123`, `$7F`, `0x7F`, `7Fh`, `%1010`, `0b1010`, `1010b`, `@17`, `0o17`, `'A'`.
* Expressions with C precedence: `+ - * / % << >> & | ^ ~ ! && || == != < <= > >=`, parentheses,
  `<x` / `>x` (low and high byte), `$` or `*` for the current address.
* Labels: `name:`; local labels `.loop` / `@loop` belong to the last global label.
* Constants: `name = expr`, `name equ expr`, `name .set expr`. Assigning a name twice makes it a variable.
* Forward references are resolved by repeated passes, so `LDA value` picks zero page when `value`
  later turns out to be below $100. Force a size with `LDA.w` / `LDA a:value` (6502).
* Comments: `;`, `//`, `/* … */`.

### Directives

| Directive | Meaning |
|---|---|
| `.org addr [end]` | set the address; with `end`, the region is padded up to it |
| `.goto addr` / `.pad` | fill up to an address |
| `.align n` | fill up to a multiple of `n` |
| `.db` `.dw` `.dd` `.dq` (`.byte`, `.word`, `.long`, `defb`, `dc.b`…) | data, little or big endian as the CPU is |
| `.float` / `.double` (`.single`, `dc.s`, `dc.d`) | IEEE 754 values: decimals (`1.25`, `-1.5e-3`) or integer expressions |
| `.ascii` / `.asciiz` | strings, with `\n \t \0 \xHH` escapes |
| `.fill n [,v]` / `.ds` | `n` bytes of `v` (default `.fillvalue`, 0) |
| `.ram n` | reserve address space without emitting bytes |
| `.include "f"` / `.incbin "f" [,offset [,length]]` | source / binary inclusion |
| `.inccsv`, `.inccsv_le16`, `.incjson` | numbers from CSV or JSON |
| `.macro NAME a, b` … `.endmacro` | macros; `\@` makes labels unique per expansion |
| `.repeat n [, i]` … `.endrepeat` | repetition with an optional counter |
| `.if` / `.elif` / `.else` / `.endif`, `.define` | conditional assembly |
| `.error`, `.warning`, `.assert expr [, msg]` | diagnostics |
| `.db_to_ascii`, `.dw_to_ascii` | numbers as decimal text |

Platforms add `.cartridge*` directives for their headers and `.tiles "image"` to convert indexed BMP or
palette PNG images.

### 68000: Motorola source format

The `68000`, `genesis` and `amiga` targets read sources written for Devpac, asm68k or vasm:

```asm
* comment line
CUSTOM  equ     $dff000
        rsreset
obj_x   rs.w    1               structure offsets: obj_x = 0
obj_y   rs.w    1               obj_y = 2

PUSH    macro
        move.\0 \1,-(sp)        \1..\9 are the arguments, \0 the size (PUSH.L)
        endm

start   lea     CUSTOM,a6       a label in column 1 needs no colon
        PUSH.l  d0              anything after the operands is a comment
        ifne    DEBUG
        move.w  #$0F00,$180(a6)
        endc
.loop   dbra    d0,.loop        local label
        rts
        dc.b    'it''s',0       single-quoted strings; 'DOS' is also a number
        even
        end
```

* Directives work with or without a dot (`org`, `include`, `incbin`, `incdir`, `even`, `cnop`,
  `rept`/`endr`, `if`/`ifeq`/`ifne`/`ifgt`/`ifge`/`iflt`/`ifle`/`ifd`/`ifnd`/`else`/`endc`,
  `macro`/`endm`, `NARG`, `rsreset`/`rsset`/`rs.b`/`rs.w`/`rs.l`, `dc`/`ds`/`dcb`, `end`). `xdef`,
  `xref` and `opt` are accepted and ignored; `section` makes separate hunks on the `amiga` target
  and is ignored elsewhere.
* `name equr d0` names a register and `name reg d0-d3/a0` a register list for `movem`.
* `incdir "dir"` adds a directory where `include` and `incbin` look for files.
* `*` starts a comment at the beginning of a line or after the operands.
* Addressing modes: `d0`, `a0`, `(a0)`, `(a0)+`, `-(a0)`, `8(a0)` or `(8,a0)`, `8(a0,d1.w)` or
  `(8,a0,d1.l)`, `$1234.w`, `$12345678.l` (or plain, picked by value), `label(pc)`,
  `label(pc,d0.w)`, `#value`; `sp` is `a7`; a `%` before register names (`%d0`) is accepted.
* An index register without a size is `.W`, as Motorola defines it (GNU as uses `.L`).
* Unsized branches are short when the target is in range, otherwise word; `.s`/`.b` and `.w`
  force a size. As with the other CPUs, a numeric branch or PC-relative operand is an address.
* As GNU as and vasm do, `ADD`/`SUB #1..8` become `ADDQ`/`SUBQ`, `MOVE.L #-128..127,Dn` becomes
  `MOVEQ` and `0(An)` becomes `(An)`; absolute addresses that fit in a sign-extended word use the
  short form.

### Amiga executables

AmigaOS loads a program wherever it finds memory, so the `amiga` target writes hunks with RELOC32
tables. Without `section` the whole program is one code hunk in chip RAM. `section name,type[,mem]`
starts (or resumes) a hunk: the type is `code`, `data` or `bss`, the memory `chip`, `fast` or
omitted for any; `code_c`, `data_f`, `bss_c` and the bare `code`/`data`/`bss` lines are shorthands.
A bss hunk can only reserve space (`ds`).

Every absolute address of a label must be a 32-bit value the loader can fix: labels are always
assembled as long absolute addresses, `MOVEQ`/`ADDQ` are not used for label values, and the
assembler reports anything else that depends on the load address (`dc.w label`, `label>>16`, a
PC-relative reference to another hunk). `.org` cannot be used.

[examples/amiga/copper.s](examples/amiga/copper.s) is a complete demo: copper bars and a
four-channel Paula tune.

### ARM and the Game Boy Advance

The `arm`, `thumb` and `gba` targets read GNU as syntax for the ARM7TDMI:

```asm
        .cartridge                      @ GBA header at the start of the ROM
        .cartridge_title "DEMO"
        .arm
start:  ldr     r0, =REG_DISPCNT        @ literal pool, or mov/mvn when the value fits
        mov     r1, #0x0403
        strh    r1, [r0]
        adr     r0, main + 1
        bx      r0                      @ to Thumb
        .ltorg

        .thumb
main:   push    {r4, lr}
        ldr     r4, =VRAM
        ...
```

* Conditions and the `s` suffix go in either order (`addeqs` or `addseq`); all ARMv4T instructions,
  including `mrs`/`msr`, long multiplies, halfword and signed loads, `swp`, `ldm`/`stm` with every
  addressing mode, and `push`/`pop`.
* Immediates that need it use the GNU swaps (`mov r0, #-1` is `mvn r0, #0`, `add` of a negative
  value is `sub`, and so on).
* `ldr rd, =value` uses `mov`/`mvn` when it can, otherwise a literal pool, written at `.ltorg`/`.pool`
  or at the end of the source.
* `.arm`/`.thumb`/`.code 16|32`, `.word` (32-bit), `.hword`, `.align` (power of two), `.balign`;
  `@` starts a comment.
* The `gba` target starts at 0x08000000 and computes the header complement check;
  `.cartridge_logo "file"` copies the 156-byte Nintendo logo from a file you supply (it is not
  included). `.tiles` converts images to 4bpp tiles, `.tiles8` to 8bpp.

### MIPS and the PlayStation

The `mips` and `psx` targets read GNU as syntax for the R3000A:

```asm
        .set    noreorder
start:  la      $a0, GP1                # psx hardware registers are predefined
        lui     $t0, 0x0300             # GP1(03h): display on
        sw      $t0, 0($a0)
        li      $t1, 0x12345678         # lui + ori; li/la pick the shortest form
        lw      $t2, table($t3)         # lui $at + addu + lw for a label
        blt     $t2, $t1, start         # slt $at + bne
        nop                             # delay slots are yours to fill
        rtps                            # GTE commands by name
table:  .word   1, 2, 3
```

* Instructions are never reordered: write what goes in each branch and load delay slot, as with
  GNU's `.set noreorder` (`.set reorder` gets a warning).
* The GNU macros expand exactly as GNU as does (`li`, `la`, `move`, `b`, `blt`/`bgeu`..., `mul`,
  `abs`, `seq`..., `rol`/`ror`, `ulw`/`usw`, loads and stores from a label or a 32-bit address, ALU
  instructions with large immediates) and use `$at`. Labels always take two instructions
  (`lui` + `addiu`), so the code size never depends on where it ends up.
* `%hi(x)` and `%lo(x)` split an address for `lui` and a 16-bit offset.
* `div rs, rt` is the plain instruction (GNU as adds a divide-by-zero check to that form); the
  three-operand `div`/`rem` macros are not available.
* GTE: `rtps`, `rtpt`, `nclip`, `op`, `dpcs`, `intpl`, `mvmva sf, mx, v, cv, lm`, `ncds`, `cdp`,
  `ncdt`, `nccs`, `cc`, `ncs`, `nct`, `sqr`, `dcpl`, `dpct`, `avsz3`, `avsz4`, `gpf`, `gpl`, `ncct`
  (with optional `sf` and `lm` operands; `sf` defaults to 1), `cop2 n`, `mfc2`/`mtc2`/`cfc2`/`ctc2`,
  `lwc2`/`swc2`.
* `#` starts a comment; `.word` is 32 bits, `.half` 16, `.align n` aligns to 2^n bytes.
* The `psx` target writes a PS-X EXE: code from $80010000 after the 2048-byte header, started at its
  first byte with the stack at $801FFFF0. `.psx_entry`, `.psx_stack`, `.psx_gp`, `.psx_bss` and
  `.psx_region na|eu|jp` change the header. Kernel calls go through the BIOS as usual
  (`li $t1, n` / `jal 0xA0`).

[examples/psx/cube.s](examples/psx/cube.s) is a complete demo without BIOS calls: a cube rotated
and projected by the GTE, drawn as Gouraud-shaded triangles, with six-voice SPU music.

```
necro -t psx examples/psx/cube.s -o cube.exe
```

### PowerPC, the GameCube and the Wii

The `ppc` and `gamecube` targets read GNU as syntax for the 750CL (Gekko in the GameCube, Broadway
in the Wii):

```asm
start:  lis     r3, table@ha            # @ha/@l split an address for lis + addi or a load
        addi    r3, r3, table@l
        li      r4, 8
        mtctr   r4
loop:   lwzu    r5, 4(r3)
        cmpwi   cr1, r5, 0
        beq-    cr1, done               # an optional CR field and prediction hint
        rlwinm  r5, r5, 2, 0x3fc        # a mask instead of MB, ME
        bdnz    loop
done:   psq_l   f1, 0(r3), 0, 0         # paired singles
        ps_add  f1, f1, f1
        blr
table:  .long   1, 2, 3
```

* Registers are numbers (`addi 3,1,8`) or names: `r0`..`r31` (`sp`, `rtoc`), `f0`..`f31`, `cr0`..`cr7`,
  with or without `%`. In CR bit operands `cr0`..`cr7`, `lt`, `gt`, `eq`, `so` and `un` have their
  values (`crand 4*cr6+eq, 4*cr2+eq, 4*cr5+lt`).
* All the 750CL instructions (integer, floating point, supervisor, cache) with their `.` and `o`
  forms, the Gekko paired-single instructions, and GNU's extended mnemonics: `li`, `lis`, `la`,
  `mr`, `not`, `sub`, `subi`, `cmpw`/`cmplwi`, `slwi`, `srwi`, `clrlwi`, `extrwi`, `inslwi`
  and the other rotates, every conditional branch (`bne`, `bgelr`, `bltctrl`, `bdnz`, `bdnzt`, `bt`,
  `bf`... with `+`/`-` hints), traps, `mflr`/`mtctr`/`mtsprg`/`mtibatu`/`mftb` and the other SPR moves,
  `crset`/`crclr`/`crmove`/`crnot`.
* Unlike GNU as, a register name of the wrong kind (`add f1, r2, r3`) is an error, and `mftb` is
  accepted for the 750.
* `#` starts a comment; `.long` is 32 bits, `.short` and `.word` 16, `.align n` aligns to 2^n bytes.
* The `gamecube` target writes a DOL: code from $80003100 after the 256-byte header, started at its
  first byte. `.dol_entry` and `.dol_bss start, size` change the header. Hardware registers (`VI`,
  `PI`, `VI_TFBL`, `GX_FIFO`...) and the Gekko SPRs (`HID0`, `HID2`, `GQR0`..`GQR7`...) are
  predefined. Wii programs use the same format (`-t wii` is the same target): Dolphin runs a DOL as
  a Wii program when its code uses `HID4`.

[examples/wii/cube.s](examples/wii/cube.s) is a complete demo for the Wii without an SDK: it sets
up the GPU through the write-gather pipe with its own command macros, rotates the cube with a
matrix in the transform unit, and plays the PlayStation demo's song, synthesized by the CPU into an
audio DMA ring buffer. `tools/emulator/record.py -t wii` records it in Dolphin.

```
necro -t wii examples/wii/cube.s -o cube.dol
```

## A Game Boy example

![BGB Emulator Screenshot](docs/bgb00001.png)

This is [examples/gameboy/logo_scroll.s](examples/gameboy/logo_scroll.s):

```asm
.org $0000 $7fff ; the size of the cartridge must be 32k (second bank at $4000 can be bank-switched)

.goto $100 ; cartridge header must be at $100
.cartridge
.cartridge_title "NECROBOY"

.goto $150 ; start of the program
LD SP, $FFFE ; setup stack


CALL turn_off_lcd ; before accesing vram we need to turn off the lcd

; file tiles
LD HL, start_of_tiles
LD BC, end_of_tiles-start_of_tiles ; label math is so handy...
LD DE, VRAM
fill_tiles:
LD A, (HL+)
LD (DE), A
INC DE
DEC BC
LD A, B
OR C
JR NZ, fill_tiles

; clear tilemap
LD HL, TMAP0
LD BC, 32*32 ; integers and labels have math by default
clear_tilemap:
LD A, 28 ; '28' is the empty tile (see below)
LD (HL+), A
DEC BC
LD A, B
OR C
JR NZ, clear_tilemap

; fill tilemap
LD HL, start_of_tilemap
LD BC, end_of_tilemap-start_of_tilemap
LD DE, TMAP0
fill_tilemap:
LD A, (HL+)
LD (DE), A
INC DE
DEC BC
LD A, B
OR C
JR NZ, fill_tilemap

CALL turn_on_lcd

XOR A
LD (scroll), A
loop:
CALL wait_vblank
LD A, (scroll)
LD (SCX), A ; increment scroll x
LD (SCY), A ; increment scroll y
INC A
LD (scroll), A
JP loop

wait_vblank:
	LD A, (LY)
	CP 144
	JP NZ, wait_vblank
	RET

turn_off_lcd:
	CALL wait_vblank
	XOR A
	LD (LCDC), A
	RET

turn_on_lcd:
	LD A, %10010001 ; enable lcd and background
	LD (LCDC), A
	RET

start_of_tiles:
.tiles "docs/necroassembler_112x16.bmp"
.fill 16 ; this is the tile 28 (empty)
end_of_tiles:

start_of_tilemap: ; the 112x16 logo is 14x2 tiles, at the top left of the 32x32 map
.repeat 14, i
.db i
.endrepeat
.fill 18, 28
.repeat 14, i
.db 14 + i
.endrepeat
end_of_tilemap:

scroll = $C000 ; a byte of work RAM

```

```sh
necro -t gameboy examples/gameboy/logo_scroll.s -o logo.gb
```

`.cartridge` writes the header (and points the entry at `$150`); the logo, ROM size and both
checksums are filled in when assembly ends. `.tiles` converts the 4 colour image to Game Boy tiles.

## Migrating from the Python version

* `pip install necroassembler` will install the Rust-backed package once 0.9 is released. The old
  classes still exist in `necroassembler.legacy` (`AssemblerMOS6502`, `AssemblerZ80`,
  `AssemblerLR35902`, `AssemblerGameboy`, `AssemblerNES`, `AssemblerSegaMasterSystem`,
  `AssemblerThumb`, `AssemblerPowerPC`, and the PlayStation one as `AssemblerPSX`), along with new
  ones for the new
  targets, but source is
  assembled as a whole when `link()` is called.
* A number given to a branch (`BNE 5`, `JR 3`) is now the **target address**, as in every other
  assembler, not a raw displacement.
* `.db_to_ascii` always pads with zeros.
* The NES header no longer moves the current address: code after `.cartridge` starts at `.org`.
* `.section` and `.export` are accepted with a warning; ELF output is not ported yet.
* Errors are reported all together with file, line and column, instead of stopping at the first one.

## License

MIT
