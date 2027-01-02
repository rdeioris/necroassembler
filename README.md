<p align="center"><img src="logo/necroassembler-logo.svg" alt="necroassembler" width="560"></p>

# necroassembler

Assemblers for old CPUs and consoles, written in Rust, with bindings for Python and WebAssembly
(so the same assembler runs in a browser).

> **Version 0.9 is a rewrite.** The original pure-Python framework (0.8 and earlier) lives on the [`legacy`](https://github.com/rdeioris/necroassembler/tree/legacy) branch.
> See [Migrating from the Python version](#migrating-from-the-python-version).

| Target | Kind | Notes |
|---|---|---|
| `6502` | CPU | MOS 6502, the official opcodes and the undocumented ones (`LAX`, `SLO`, `NOP #imm`...) |
| `65816` | CPU | WDC 65C816 (Super Nintendo), ca65 syntax, tracks the M/X flags with `.smart`; `.spc700` switches to the sound CPU |
| `spc700` | CPU | Sony SPC700, the Super Nintendo's sound CPU |
| `z80` | CPU | Zilog Z80, documented and undocumented instructions (IXH/IXL, SLL, DDCB copies) |
| `lr35902` | CPU | Sharp LR35902 / SM83 (Game Boy) |
| `68000` | CPU | Motorola 68000, every instruction and addressing mode, Motorola source format |
| `arm` | CPU | ARM7TDMI (ARMv4T) in ARM state, GNU syntax, literal pools; `.thumb` switches to Thumb |
| `thumb` | CPU | The same CPU starting in Thumb state |
| `mips` | CPU | MIPS I / R3000A, little-endian, GNU syntax and macros, GTE commands |
| `ppc` | CPU | PowerPC 750CL (Gekko / Broadway), GNU syntax and extended mnemonics, paired singles |
| `8086` | CPU | Intel 8086 / 8088, NASM syntax |
| `sh2` | CPU | Hitachi SH-2 (Saturn, 32X), big-endian, GNU syntax, literal pools |
| `nes` | platform | 6502 + iNES header, CHR tiles from BMP/PNG |
| `atari2600` | platform | 6507 + Atari 2600 cartridge (2K or 4K raw ROM), TIA and RIOT register symbols |
| `apple2` | platform | 6502 + Apple II+ DOS 3.3 binary file, soft switch symbols |
| `c64` | platform | 6510 + Commodore 64 PRG with `.basic_sys` for the BASIC `SYS` line, VIC-II, SID and CIA symbols |
| `gameboy` | platform | LR35902 + cartridge header, logo, header and global checksums, 2bpp tiles |
| `snes` | platform | 65C816 + Super Nintendo cartridge (LoROM / HiROM) with header, vectors and checksum, hardware register symbols |
| `sms` | platform | Z80 + `TMR SEGA` header with checksum, 4bpp tiles |
| `genesis` | platform | 68000 + Mega Drive / Genesis header, ROM end and checksum, 4bpp tiles |
| `neogeo` | platform | 68000 and Z80 + Neo Geo cartridge (`.neo`, or a file for each ROM), fix and sprite tiles, ADPCM samples from WAV, register and system ROM symbols |
| `amiga` | platform | 68000 + AmigaOS executable (code, data and bss hunks) with relocations, custom chip symbols |
| `gba` | platform | ARM7TDMI + Game Boy Advance header and complement check, 4bpp/8bpp tiles, I/O register symbols |
| `psx` | platform | R3000A + PlayStation executable (PS-X EXE), hardware register symbols |
| `gamecube` | platform | Gekko + GameCube / Wii executable (DOL), hardware register and SPR symbols |
| `dos` | platform | 8086 + MS-DOS .COM program, loaded at offset $100 |
| `saturn` | platform | SH-2 + Sega Saturn program with an IP.BIN-style header, as a cartridge image, hardware register symbols |

Every CPU of the legacy Python version is now ported (x86 as the 16-bit 8086 only).

## How it is tested

* **Unit tests** for the core and every CPU: `cargo test`.
* **Conformance** against reference assemblers, over every instruction form and many invalid ones
  ([tools/conformance](tools/conformance/conformance.py)): ca65 for the 6502 and the 65C816, WLA-DX
  for the SPC700, GNU as for the Z80, the 68000, ARM, Thumb, MIPS, PowerPC and the SH-2, rgbasm for
  the Game Boy, NASM for the 8086. Every form the reference accepts encodes identically, apart from
  the deliberate differences listed in the script (for example, the 68000 rejects `subq.b #1,a0`,
  which GNU as accepts although the CPU cannot execute it).
* **Emulator tests** ([tests/emulator](tests/emulator)): small programs (CRC-16, multiplication,
  macros, block moves…) are assembled into real ROMs, run in MAME (NES, Game Boy, Master System,
  Super Nintendo, Mega Drive, Amiga 500, Game Boy Advance, PlayStation, Saturn) or Dolphin (GameCube, read through its GDB
  stub), and their results are read back from RAM. MS-DOS programs run in DOSBox and write their
  results to a file.
  The Game Boy, Super Nintendo (its sound CPU), Amiga, GBA, PlayStation and Saturn need a system
  ROM: free stand-ins written for this assembler live in [tests/emulator/support](tests/emulator/support)
  (the Amiga one loads and relocates the test's AmigaOS executable, hunk by hunk, the PlayStation
  one the PS-X EXE and the Saturn one the program after its header, so the executable formats are
  tested too; the SNES one speaks the sound CPU's upload protocol).
* **Examples** ([examples](examples)): every platform has a short, commented program for each
  feature: `video`, `sprites`, `scroll`, `input`, `audio`, `interrupts` and `dma`, plus the
  platform's own specialities (Mode 7 and HDMA on the SNES, the copper and the blitter on the
  Amiga, the GTE on the PlayStation, the YM2612 and the Z80 on the Mega Drive, the YM2610's samples
  and the coins on the Neo Geo, the slave SH-2 on the Saturn, the AdLib on MS-DOS...). Where a platform has no such hardware (DMA on the Master
  System, sprites on a VGA card) the example shows the usual alternative and says so. Each one
  assembles in the playground's Examples menu, which the web tests check, and was run in its
  emulator with [tools/emulator/snap.py](tools/emulator/snap.py): it runs a program for a few
  seconds, presses buttons or keys at given times, and saves screenshots, a movie and how loud
  the sound was.

  ```
  python3 tools/emulator/snap.py --necro target/release/necro examples/nes/input.s \
      -o out/nes-input --seconds 6 --at 1,3,5 --press "P1 Right@2-4"
  ```
* **The debuggers' machines** (PlayStation, Mega Drive, Neo Geo, Master System and Game Gear): unit tests
  per component, test programs, and an instruction-by-instruction comparison with MAME, and BlastEm
  for the Sega machines (tools/vm/compare.py)
* **Ghoul**: random programs are compiled for the 68000, the 6502, the 65816 and the R3000 and compared with an evaluator of the source,
  every program of its guide is compiled, and its examples' pictures are pinned. The Mega Drive, Amiga, NES and Atari
  2600 ones were compared with MAME, BlastEm, vAmiga and FS-UAE (`tools/vm/compare.py` takes `.ghoul` files).

The tools run in a Docker image: `docker build -t necro-tools tools/docker` (give the emulator
tests `--shm-size=1g`, as Dolphin keeps the emulated memory in `/dev/shm`).

## Command line

Ready-to-run zips of `necro` for Linux, Windows and macOS are attached to every
[GitHub release](https://github.com/rdeioris/necroassembler/releases); or install it with cargo:

```sh
cargo install necro-cli        # or, from a checkout: cargo install --path crates/necro-cli
necro -t gameboy game.s -o game.gb
necro -t nes -I include -D DEBUG=1 --symbols game.sym --listing game.lst game.s
necro --targets
```

## Ghoul, a language for games

[Ghoul](docs/ghoul.md) is a small structured language that compiles to necroassembler source: typed variables,
structs, functions, loops, interrupt handlers and direct access to the hardware's registers, with `asm` blocks
where they are needed. It has no hidden machinery: what the compiler adds by itself is a short list. It builds for the
Mega Drive, the Neo Geo, the Amiga, the PlayStation, the Super Nintendo, the Game Boy, the NES, the Commodore 64, the
Atari 2600 and the Apple II+.

```
struct Ball { x: i16, y: i16, dx: i16, dy: i16 }

let balls: [Ball; 8]
let frames: u16

interrupt vblank @ $78 { frames += 1 }

fn move(b: *Ball) {
    b->x += b->dx
    if b->x > 304 || b->x < 0 { b->dx = -b->dx }
}
```

`necro` takes `.ghoul` files as it takes assembly, and `--asm` writes what they compile to:

```sh
necro -t nes -o bricks.nes examples/ghoul/bricks.nes.ghoul
necro -t nes --asm bricks.s -o bricks.nes examples/ghoul/bricks.nes.ghoul
```

[docs/ghoul.md](docs/ghoul.md) is its guide, and [examples/ghoul](examples/ghoul) has a small game for each machine, and a
bigger one, for one or two players against bots: Bomberpunk, for the [Neo Geo](examples/ghoul/bomberpunk.neogeo.ghoul), the
[Super Nintendo](examples/ghoul/bomberpunk.snes.ghoul), the [PlayStation](examples/ghoul/bomberpunk.psx.ghoul) and, for one
player, the [Game Boy Color](examples/ghoul/bomberpunk.gameboy.ghoul).
The playground and the VS Code extension build Ghoul too, and debug it by its own lines, with the assembly beside it.
For the Super Nintendo and the Game Boy both only build it, as VS Code does for the Amiga.

## Python

```sh
pip install necroassembler
```

Wheels are published for Linux (x86-64 and ARM64), Windows and macOS (Intel and Apple Silicon);
elsewhere pip builds it from source, which needs Rust. From a checkout: `pip install maturin`, then `cd crates/necro-py && maturin develop --release`.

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

The playground is online at https://rdeioris.github.io/necroassembler/, rebuilt from `master` on
every push. To run it locally:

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

`files` can also be a function that reads each file when `.include` or `.incbin` asks for it,
`(path, from) => ({ name, data })` (or null when it is missing), and a fourth argument names the
source and predefines symbols: `assemble(text, "nes", read, { name: "/work/game.s", defines: { DEBUG: 1 } })`.

The playground's **Tools** menu has asset and sound tools for the selected target: tile, map and
palette editors, image converters, sound designers, trackers and header builders for each console,
plus a memory map, a cycle counter, a table generator and a font builder for any target. Every tool
ends in source code for the target (tables, constants, `.incbin` of a project file) inserted into
the editor. Project files are kept in the browser and passed to the assembler for `.incbin` and
`.include`. [web/tools/README.md](web/tools/README.md) explains how the tools are built;
`node tools/web/run_tests.mjs` checks that what they emit assembles.

The playground is a desktop of four areas of tabs: the editor and the output on the left, the
machine's screen in the middle, the CPU and the chips on the right, and the timeline, the status,
the memory and the search at the bottom. Splitters resize the areas, and an area with no tabs folds
away. Drag a tab to another area to move it. Floating a tab lifts it over the areas as a window that
moves and resizes (drag it out onto an area's body, ⇱, or double-click it); dropping it on a tab
strip, or ⇲, docks it back. ⧉ detaches a tab into a browser window of its own, where it keeps
working: keys pressed there still step the debugger, and closing it docks the tab back. **Windows**
opens the mode's tabs and has **Reset layout**. The layout is remembered per mode: one for editing
and one for debugging each machine. Below 800 pixels of width, one panel shows at a time, chosen
from one strip of tabs.

### Debugger

For the PlayStation, the playground's **Debug** button runs the program on a cycle-level machine
(`crates/necro-vm`): the editor tints the line of the instruction in each of the R3000A's five
pipeline stages, the CPU tab shows the stages with the cause of any stall, the registers and the
system's state, Memory tabs show RAM, scratchpad, VRAM or sound RAM, the GPU, GTE and SPU tabs
show the GPU's VRAM or display, the GTE's registers and the SPU's voices, the Status tab why it
stopped and the breakpoints, and the Timeline tab is a timeline of the pipeline, the bus, DMA,
interrupts, timers, the GPU, SPU, an Audio lane with the SPU's output (the SPU tab plays it),
MDEC, CD-ROM and controller ports. ←/→ step by instruction and Shift+←/→ by cycle, both ways (the
machine keeps snapshots and replays from them); clicking the timeline jumps to a cycle and dragging
its ruler scrubs through time; F5 runs to a breakpoint, set with F9 on a line. The SPU's output is
recorded as the program runs (up to 10 minutes): paused, Shift+drag on the timeline selects a stretch
of it (Shift+click drops it), and the SPU tab's ▶ plays the selection, or the visible range
without one, once or in a loop, with a playhead on the timeline; WAV saves it. The debugger's
buttons are in the menu bar while it runs. The GTE is emulated bit for bit, checked against
ps1-tests' 1,150 hardware cases and MAME: a GTE lane shows each command for as long as it keeps the
GTE busy, and the GTE tab shows its registers. The SPU is emulated sample by sample (24 ADPCM
voices, ADSR, the reverb, the capture buffers, the SPU interrupt), checked against ps1-tests'
memory-transfer log and MAME; its breakpoints are `spuirq`, `keyon` and `voiceend`. See [the
PlayStation reference](docs/reference/psx.md) for its known gaps. `examples/psx/synth.s` is a small
synth played on the pad: a sawtooth arpeggio on voice 1, a lead on voice 3 (Cross, Square, Triangle,
Circle and R1 play notes, Up and Down change octave), reverb while L1 is held and a noise snare on
R2, with a scope drawn from the capture buffers of voices 1 and 3.

A digital pad is plugged into port 1. While the program runs, the arrow keys, Z X A S (Cross,
Circle, Square, Triangle), Q W E R (L1, R1, L2, R2), Enter (Start) and Backspace (Select) press it,
and so does a gamepad; the Pad 1 tab lights the buttons held at the cursor. Every change is
recorded at the cycle it happens and shows on the pad lane, so going back and running again replays
the same presses, until a key is pressed or let go: that records a new future from there. Paused, a
click on a button of the Pad 1 tab holds or lets go of it from the cursor on.
`examples/psx/input.s` shows the buttons and `steer.s` steers the bouncing ball with them.

The GPU draws into VRAM: triangles, quads, lines, rectangles, fills and copies, with Gouraud
shading, textures, transparency and dithering. Its drawing is checked bit for bit against the VRAM
images of ps1-tests' hardware runs (`crates/necro-vm/tests/gpu_hardware.rs`) and against MAME
(`tests/vm/psx/gpu.s` and `gpu_dma.s`). The timeline has a "GPU FIFO" lane, and the GPU tab shows
VRAM or the display, with the display area, the drawing area, the texture page, the CLUT and the
primitive being drawn outlined; hovering shows a pixel, and resizing the tab enlarges the view.
Under it, the FIFO's words are grouped by command, each with its role. A CPU write to the GPU's full
16-word FIFO is lost, and it stops the run (the `gpufull` breakpoint, always on); the PlayStation
examples wait for GPUSTAT bit 28 before each word. The search finds "GPU drawing" and "GP0 write
lost" events.

Programs start directly, without a BIOS, or through OpenBIOS, PCSX-Redux's free BIOS (MIT licence),
which `tools/bios/build-openbios.sh` builds from source in the tools image into `build/bios`
(`tools/build-web.sh` copies it to `web/bios`, and the published playground carries it). The machine
is checked by its own tests (`cargo test -p necro-vm`), by test programs in `tests/vm/psx`, and
against MAME with `tools/vm/compare.py`, which compares the instructions executed and the RAM. The
PlayStation emulator tests also run under OpenBIOS in MAME.

For the Mega Drive (`genesis`), **Debug** runs the program on a 68000 that is exact to the bus cycle
and a VDP with the timing of its access slots. The editor tints the line of the instruction running
strongly and the one already prefetched faintly; the CPU tab shows the instruction with its bus
cycle and what the 68000 waits for, D0-D7, A0-A7, USP, SSP, SR with its flags, IRD and IRC, the
system's lines (the interrupt level, the bus owner, the Z80's bus, reset and bank, the pad, TMSS),
and Memory tabs show memory (the 68000's space, VRAM, CRAM, VSRAM, the Z80's 64 KB as it sees
them and the frame buffer). The VDP panel switches between views over one canvas: Display, with the beam's line
and pixel marked; Plane A, Plane B and the window, unscrolled; Sprites, outlined over the display
and listed in link order; the 2048 tiles in a chosen palette; and CRAM. Hovering shows the pixel
with the tile, palette and priority of the plane or sprite it comes from, and resizing the tab
enlarges the view. Under it are the 24 registers decoded, the command latch, the FIFO's entries and
the DMA in progress. The Z80 tab shows the Z80's instruction, whether it runs, is halted, waits
for the 68000's bus or is stopped by the bus request or held in reset, its registers with the
alternate set, I, R, IM, the interrupt enables, MEMPTR and the INT line, and 24 lines of disassembly
around the PC with the current one marked: a click on a line sets or clears a `z80pc` breakpoint,
**Step Z80** runs until the next Z80 instruction retires (while the Z80 is held in reset or the
68000 holds its bus, until it runs again: the button's tooltip says so), an address opens a Memory
tab there, and "break on" adds `z80int` and `z80bank`. The Sound tab shows the YM2612's LFO,
its timers with their counters, channel 3's mode, the DAC and the busy flag; a row per channel with
its algorithm drawn as a small diagram (the carriers filled), feedback, pan, note and Hz, AMS and
FMS, and each operator's key, envelope phase and level as a bar; the DAC; and the PSG's three tones
(period, Hz, volume) and its noise (white or periodic, rate, volume). Silent channels and operators
are dimmed. Its ▶, ▶|, ■, loop and WAV play and save the sound as the PlayStation's SPU tab does
(Shift+drag on the timeline selects it), at the YM2612's 53,267 Hz, and its "break on" adds `ymkey`
(any channel or one) and `ymtimer` (A, B or both). The timeline's lanes are the 68000, the bus (with
its owner: the 68000 or a VDP DMA), its waits and exceptions, interrupts, VDP commands and register
writes, the access slots, the FIFO, DMA, the line (active, hblank, vblank), the Z80, the YM2612, the
PSG, an Audio lane with the YM2612's and the PSG's output, and the pad. Its 3-button pad answers to
the arrow keys, Z X C (A, B, C) and Enter (Start), a gamepad and the Pad 1 tab's buttons,
recorded and replayed as on the PlayStation; `examples/genesis/input.s` lights a label per button.
The Z80 runs T-state by T-state, with the 68000's bus shared through its bank window, and the YM2612
and the PSG play, mixed at the YM2612's 53,267 Hz; [the Mega Drive
reference](docs/reference/genesis.md) describes them, the timings still estimated and every
breakpoint. A TAS instruction's write is lost, as on the console. The breakpoints `unmapped` and
`tmss` (the VDP touched before TMSS is unlocked) are always on. The machine is checked by its own
tests and by the test programs in `tests/vm/genesis`, and against MAME and BlastEm 1.0 with
`tools/vm/compare.py --target genesis`, which compares the instructions executed, the cycles they
took, work RAM, VRAM, CRAM and VSRAM, with `--picture` MAME's picture, and with `--wav` both
references' sound; the timings no Sega document gives (DRAM refresh, the V counter's step) are
measured against BlastEm.

The Mega Drive's 68000 is also checked against SingleStepTests' vectors, which are never committed:
`python3 tools/vm/fetch-68000-tests.py` downloads them into `target/68000-tests`, and
`cargo test -p necro-vm --release --test m68k_vectors -- --nocapture` runs them (it skips when they
are missing; `M68K_ONLY=MOVE.w,LEA` runs only those files, `M68K_SHOW=5` prints five failures per file).
Its Z80 is checked the same way: `python3 tools/vm/fetch-z80-tests.py` downloads SingleStepTests' Z80
vectors into `target/z80-tests` and zexdoc and zexall into `target/zex`, and
`cargo test -p necro-vm --release --test z80_vectors --test z80_zex -- --nocapture` runs them
(`Z80_ONLY=00,ed_b0` runs only those files, `Z80_SHOW=5` prints five failures per file).

For the Neo Geo (`neogeo`), **Debug** runs the program on the home console (AES) or the arcade board
(MVS), with the region and the MVS's DIP switches, chosen in the Debug bar: the Mega Drive's 68000 and
Z80 cores with the Neo Geo's buses, the video chip with its slots, sprite lists, chains, shrinking
and timer, the YM2610 with its FM, SSG, ADPCM-A and ADPCM-B, the memory card, and on the MVS the
coins, backup RAM and clock. No ROM of SNK's is included: the system ROM, the board's sound program and
the shrink table are this project's own, and the real ones, given as files, take their place. The Video
window shows the picture with each pixel's sprite, the sprites with their chains, the fix map, the tiles
and the palettes; the Z80 window (the Mega Drive's, shared) its banks and the bytes between it and the
68000; the Sound window the YM2610's channels and each sample of the V ROM, plays and saves at 55,944 Hz
(55,556 on the MVS); the System window the latch, the watchdog, the cabinet, the system ROM's variables
and a memory card to put in, take out or load. The pad is on the arrows, Z X C V (A, B, C, D), Enter
(Start) and Backspace (Select). An access nothing answers, a video RAM access too soon after another and
the watchdog stop the run from the start. [The Neo Geo reference](docs/reference/neogeo.md) describes the
directives, the hardware, every breakpoint, the timings still estimated and the differences from MAME,
with which `tools/vm/compare.py --target neogeo` compares every program in `tests/vm/neogeo` and
`examples/neogeo` on both models: instructions, memories, picture and sound; with `--ref geolith` it
compares all but the instructions with Geolith 0.5.1.

For the Master System and the Game Gear (`sms`), **Debug** runs the program on a machine stepped
one Z80 T-state at a time: the first Master System, the Master System II or the Game Gear, NTSC or
PAL, Japanese or export, with or without the FM sound unit, chosen in the Debug bar and taken from
the ROM header's region code (`.cartridge_region`) until changed. It has the Sega mapper with its
cartridge RAM, a VDP timed by its access slots that loses a data port access coming too soon, as the
console does (the `vdplost` breakpoint, always on with `unmapped`), mode 4 and the TMS9918 modes,
the Game Gear's 160 x 144 window in 12-bit colours, the PSG with the Game Gear's stereo and the
YM2413. No BIOS runs: the cartridge starts in the state a stand-in BIOS leaves. The VDP window shows
the frame with its borders or cropped, the name table with the scroll window, the sprites, the 512
tiles and CRAM, or a TMS9918 mode's tables, with each pixel's source on hover and the registers,
counters and slot under it; the Z80 window (the Mega Drive's, shared) shows where the code runs
from (the ROM bank, or RAM); the Sound window shows port $F2, the PSG and the YM2413's channels and
user instrument and plays and saves at the run's rate (49,716 Hz, 49,262 on PAL). A source line's
breakpoint stops only when its own bank runs it. Pad 1 is on the arrows, Z X (1, 2), Enter (Pause,
or the Game Gear's Start) and, on the first Master System, Backspace (Reset), pad 2 on I J K L and N M. The timeline's lanes are
the Z80, the bus, interrupts, the VDP, its slots, the line, the mapper, the PSG, the FM chip, the
audio and the pads. [The Master System reference](docs/reference/sms.md) describes what is
emulated, the options, every breakpoint, the timings still estimated, and the comparison with MAME
and BlastEm 1.0 (`tools/vm/compare.py --target sms`), which every program in `tests/vm/sms` passes
on every model; the YM2413's built-in instruments are not yet checked against the chip's own ROM.

`necro-vm` also has a 65816, without a console around it: it runs the tests of what Ghoul compiles for the Super
Nintendo. `python3 tools/vm/fetch-65816-tests.py` downloads SingleStepTests' vectors for it into `target/65816-tests`,
and `cargo test -p necro-vm --release --test w65816_vectors -- --ignored` runs them
(`W65816_ONLY=a9,ad` runs only those opcodes).

The NES (`nes`), the Atari 2600 (`atari2600`), the Apple II+ (`apple2`) and the PAL Commodore 64
(`c64`) run on one 6502 core that is exact to the bus cycle, dummy reads and writes included, with
the undocumented opcodes (the unstable ANE and LXA as the vectors define them); a JAM stops the run
with an error. It is checked against SingleStepTests' 65x02 vectors, the NMOS `6502` set and the
NES's `nes6502` set (no decimal mode), 10,000 tests for each of the 256 opcodes in each, comparing
the registers, RAM and every cycle's bus access, and against Klaus Dormann's functional test and
Bruce Clark's decimal test. None of them is committed: `python3 tools/vm/fetch-6502-tests.py`
downloads them into `target/6502-tests`, and
`cargo test -p necro-vm --release --test mos6502_vectors --test mos6502_klaus -- --ignored` runs
them (`M6502_ONLY=a9,ad` runs only those opcodes, `M6502_SHOW=5` prints five failures per file). On every
machine **Debug** tints the line of the instruction running, and the CPU tab shows the instruction
that has run or is running with its cycle, the next one, the cycle's bus access (fetch, read, write
or dummy, and whether RDY holds the CPU), A, X, Y, S, P with its flags and PC, and the machine's
system. The timeline's lanes start with the 6502's: the instruction, the bus, RDY's stalls with
their cause and the interrupts, and end with an Audio lane and the pad. Besides F9 on a line, the
breakpoints are the chips' events, set from the windows' "break on" menus (and VS Code's
Breakpoints view); `set_breakpoints` also takes `read:A-B` and `write:A-B` address ranges, `irq` and
`nmi`. A sound window plays and saves its machine's sound as the SPU tab does. The playground runs
these machines a frame at a time. No copyrighted ROM is needed, and none is
downloaded: the Apple II and the C64 start from small stub ROMs written for necroassembler, with the
public-domain font8x8 as their characters. `necro-vm nes|atari2600|apple2|c64 FILE --frames N
--dump-frame OUT.PPM --ram OUT.BIN --wav OUT.WAV` runs them from the command line, and VS Code debugs
them too.

The NES is an NTSC console: the 2A03 at 1,789,773 Hz, the 2C02 PPU drawn dot by dot (three a CPU
cycle, the background's fetches and shifters, sprite evaluation with its overflow bug, sprite 0
hit, the $2002 read race, the odd frame's skipped dot), the APU's five channels with the frame
counter and the non-linear mixer, OAM DMA (513 or 514 cycles) and the DMC's DMA stalls, and
cartridges with mappers 0 to 3 (NROM, MMC1, UxROM, CNROM). Its PPU tab switches between the
picture with the beam, the sprites, the pattern tables in a chosen palette, the nametables with the
scroll window, and palette RAM, with OAM, the registers, loopy's v/t/x/w and the dot's fetch under
it; its APU tab shows the frame counter and each channel (the pulses' duty, envelope and sweep, the
triangle's linear counter, the noise's mode, the DMC's sample) and plays the sound at 44,744 Hz.
Memory tabs show the CPU's space, the PPU's 16 KB, OAM, palette RAM and the frame. The lanes are
the PPU's register accesses, its dots, the line, OAM DMA, the DMC, the APU and the mapper, and the
breakpoints `ppureg:N`, `vblank`, `sprite0`, `oamdma`, `apureg:NN`, `frameirq`, `dmcirq` and
`mapper`. Pad 1 is the arrow keys, Z (A), X (B), Enter (Start) and Shift (Select), or a gamepad.
`tests/vm/nes` measures the timings to the cycle (power-on, the $2002 race, NMI, sprite 0 hit,
overflow, the frame IRQ, OAM and DMC DMA, the odd frame), and `tools/vm/compare.py --target nes`
compares RAM, the picture and the sound with MAME, or with `--ref mesen` with Mesen2 2.1.1. Where
the two disagree with the NESdev wiki, the wiki is followed. MAME 0.276 is too coarse to settle the
fine timings (it sets sprite 0 hit once a line and has no $2002 race or DMC stalls); Mesen2 agrees
with necro-vm everywhere but the first $2002 read and vertical blank after power-on and a dot of
sprite 0 hit, it confirmed the DMA alignment and the DMC's delays, and every example's picture is
identical to Mesen2's. Estimates remain, marked in `nes/timing.rs` and `nes/apu/frame.rs`: where the PPU is at
power-on, the open bus's decay, sprite 0 hit's one-dot lag, which dot decides the odd frame's skip,
and the frame counter's state at power-on.

The Atari 2600 is an NTSC VCS: the 6507 at 1,193,182 Hz, the TIA at three colour clocks a cycle
(the playfield, the players with their copies and sizes, the missiles, the ball, HMOVE with its
comb and late moves, the collisions, WSYNC holding RDY, the two sound channels with their poly
counters, played at 31,399 Hz) and the RIOT's RAM, timer and ports, with a 2K or 4K cartridge. Its
TIA tab shows the picture with the beam and, under it, the current line as the registers make it
(the playfield's 40 bits and where each object draws), the registers decoded, the objects'
positions and motions, the collisions, HMOVE and the RIOT's timer; its TIA sound tab the two
channels' AUDC modes, dividers, volumes and counters. The lanes are the TIA's writes, the line, the
RIOT and the TIA's sound, the breakpoints `tiareg:NN`, `wsync`, `vsync`, `timer` and `collision`.
The joystick is the arrow keys and Space (fire), or a gamepad, and the Pad 1 tab has the console's
switches: RESET and SELECT are held as long as the click, the colour/B&W and difficulty switches
flip. `tests/vm/atari2600` measures objects' positions, RSYNC, the RIOT's timer and the collisions,
and `tools/vm/compare.py --target atari2600` compares them, the picture and the sound with MAME,
whose runs confirmed the TIA's write delay and where a reset during HBLANK puts an object, and set
HMOVE's first compare, when its latch clears, the HBLANK decode and the RESMP offsets; where no
document says, the collisions during VBLANK and under the HMOVE comb follow MAME. Estimates remain,
marked in `atari2600/timing.rs` and the TIA's files: a wide player's extra pixel, a double player's RESMP
offset, an HMOVE in cycle 17 (a clock off MAME's), the HMOVE counter after its last compare and the
motion pulses lost outside HBLANK, RSYNC, the timer's first decrement (MAME's timer runs 2 cycles
ahead), where the audio clocks fall in a line and the poly counters' power-on state.

The Apple II+ is a 48 KB machine without cards: the 6502 at 1,020,484 Hz with the line's long
cycle, the video scanner that reads RAM on every cycle (so reading a soft switch other than KBD,
or an empty slot, gives the floating bus), text, lo-res and hi-res with the NTSC artifact colours, mixed mode and both pages,
the speaker and the keyboard. A program (`necro -t apple2` writes a DOS 3.3 binary) starts from a
stub ROM that sets the text mode, blanks page 1 and jumps to its load address. Its Video tab shows
the picture with the beam, or the text page as characters, the lo-res page or the hi-res page (1 or
2) read from memory whatever the switches say, with the switches and each line's mode; its Speaker
tab the cone, the toggles and the filtered output, played at 44,370 Hz. Keys typed into the Keyboard
tab, or on the picture, while the program runs reach KBD: upper case, Return, the arrows, Esc and
Ctrl+A to Z. The lanes are the soft switches, the line and the speaker, the breakpoints
`switch:C0NN` and `speaker`. The CLI's `--rom` takes Apple's 12 KB ROM, which boots as a real II+
into Applesoft, and `--charrom` the character ROM (512 bytes or 2 KB); `Debugger.load` takes them
as `{ rom, charrom }`, VS Code's launch configuration as `"rom"` and `"charrom"` (file paths), and
the playground finds them at `web/roms/apple2.rom` and `web/roms/apple2-char.rom` (its "real ROMs"
box, beside Run, then restarts with them). MAME won't run the Apple II without Apple's ROM, so it isn't checked against
a reference run: its timings come from Sather's *Understanding the Apple II*, and the estimates are
marked in `apple2/timing.rs`: the scanner's position at power-on, the flashing characters' rate and
the speaker's DC-blocking filter.

The Commodore 64 is a PAL machine: the 6510 at 985,248 Hz with its port's banking, the 6569 VIC-II
cycle by cycle (badlines and sprite DMA holding BA, the border flip-flops, every graphics mode, eight
sprites with their collisions, the raster interrupt) drawing 504 x 312 pixels, of which the 403 x 284
visible are shown, the 6581 SID (three voices, the ADSR envelopes with their delay bug, the filter,
the volume register's digis) at 44,784 Hz, and two 6526 CIAs (timers, time of day, the keyboard
matrix, the joysticks, IRQ and NMI). A PRG (`necro -t c64`, with `.basic_sys`) runs from its `SYS`
address, or its load address, through a stub KERNAL that sets the machine up as the KERNAL leaves
it (CIA 1's 60 Hz IRQ, the screen at $0400) and sends the interrupts through $0314, $0316 and
$0318; the stub BASIC is empty. Its VIC-II tab shows the picture with the beam and the sprites
outlined, the screen as the mode draws it, the character set and each sprite, with the registers,
the sequencer (badline, display or idle, VC, RC), BA and the border; its SID tab each voice, its
envelope and the filter; its CIAs tab both CIAs' ports, timers, clocks and interrupts, the banking
and what the CPU sees at $A000, $D000 and $E000. Memory tabs show the CPU's view, the RAM, the
VIC-II's 16 KB, colour RAM and the frame. The lanes are the VIC-II, its DMA, the line, the SID, CIA
1, CIA 2 and the banking, the breakpoints `vicreg:NN`, `raster:NNN`, `badline`, `sidreg:NN`,
`gate:V`, `cia1:N`, `cia2:N`, `underflow:1A` to `2B` and `bank`. Joystick 2 is the arrow keys and
Ctrl (fire), or a gamepad; keys typed into the Keyboard tab, or on the picture, reach the matrix by
position (Shift+2 is `"`, Tab is CTRL, the left Alt C=, Esc RUN/STOP, Home CLR/HOME, F1 to F8), the
arrows there being the cursor keys. The CLI's `--kernal`, `--basic` and `--chargen` take
Commodore's ROMs, with which it boots into BASIC as a real C64 does; `Debugger.load` takes them as
`{ kernal, basic, chargen }`, VS Code's launch configuration as `"kernal"`, `"basic"` and
`"chargen"` (file paths), and the playground finds them at `web/roms/kernal.rom`, `basic.rom` and
`chargen.rom` (its "real ROMs" box). MAME won't run the C64 without them, so it isn't checked against a
reference run: its timings come from Bauer's VIC-II article and the CIA and SID datasheets, and those
only one document states are estimates, marked in `c64/timing.rs` and the chips' files: the CIAs'
start, load and interrupt delays and serial port, the cycle the raster compare and the sprite
display check happen in, the graphics' pixel delay, the SID's envelope periods, rate counter, bus
fade, cutoff curve, combined waveforms and output filter.

For the Amiga (`amiga`), **Debug** runs the program on a cycle-level A500 (OCS, PAL): the 68000,
Agnus with its DMA slots, the copper and the blitter, Denise, Paula and the two CIAs. No Kickstart
is shipped or loaded: it boots the project's stand-in ROM (`tests/emulator/support/amiga_boot.s`),
which loads the program's hunks and calls the first in user mode, as AmigaOS does (with its own
user stack; use TRAP or an interrupt to reach supervisor mode). The CPU tab adds a System section (INTENA
and INTREQ, the IPL level, the CIAs, the joystick and the mouse, the beam). The Chipset panel's
tabs are Display (the picture with the beam marked), DMA (the slot map by owner), Copper (the list,
its PC marked), Blitter, Bitplanes, Sprites and Colours. The Paula panel shows the interrupts and
the four channels, each with a strip of its block in chip RAM; it plays the timeline's selection
or the visible range at 44,061 Hz, saves it as WAV and breaks on AUD0-AUD3. The timeline's lanes
are the 68000, the bus, its waits and exceptions, the interrupts and the IPL level, the DMA slots,
the copper, the blitter, custom register writes, the line (vblank and display window lines), Paula,
the Audio waveform, CIA-A, CIA-B and the input. A joystick in port 2 answers to the arrow keys and Z
(fire), a gamepad and the Joystick tab; a mouse in port 1 follows the pointer once a click on the
Display takes it. Both are recorded and replayed as on the PlayStation; `examples/amiga/input.s`
moves a sprite with each. The machine is checked by its own tests and by the test programs in
`tests/vm/amiga`, and against vAmiga v6.0b2, FS-UAE 3.1.66 and MAME with
`tools/vm/compare.py --target amiga`, which compares the programs' results, chip RAM, MAME's trace
and with `--picture` the pictures; the timings no Commodore document gives are settled against vAmiga.

## Hardware reference

[docs/reference](docs/reference/README.md) has one document per target: the hardware, its memory
maps, the register names the assembler predefines, and every instruction of its CPUs with the syntax
the assembler accepts, its size and its clock cycles. The documents are generated from the data in
`tools/docs/data` by `node tools/docs/build.mjs`, which assembles every example (so the syntax and
the sizes are the assembler's own) and fails if the assembler knows an instruction the data leaves
out. Cycle counts and memory maps come from the sources each document lists.

The playground's **Reference** button shows the same documents, opened at the current target's
section, with a search box that filters the instruction and register tables. The build also copies
them to `web/reference` for it (`tools/build-web.sh` runs it when node is installed).
In the editor, Ctrl+click a word (or press F1 on it) to open the reference at that instruction or
register. The output's **Listing** view shows each line's address, bytes and cycle count: every
instruction is matched to its documented form, and selecting lines in the editor adds their cycles
up (variable terms such as a page crossing, `+p`, are kept as they are).

## Syntax colouring and editors

The playground colours its editor and listing with
[web/tools/highlight.js](web/tools/highlight.js): one set of rules for every CPU's dialect (its
comments, numbers, registers and directives), with the assembler's own mnemonic list and the
hardware register names of the target. The same rules generate TextMate grammars, which most
editors (VS Code, Sublime Text, JetBrains IDEs through TextMate bundles, GitHub's Linguist) can use:

```sh
node tools/editors/build.mjs            # writes editors/vscode/syntaxes/<cpu>.tmLanguage.json
node tools/editors/build.mjs --check    # fails if they are out of date
node tools/editors/compare.mjs          # the grammars colour like the playground (npm ci --prefix editors/vscode first)
```

[editors/vscode](editors/vscode/README.md) is a Visual Studio Code extension with those grammars,
one language per CPU picked from the file name (`game.nes.s`, `demo.amiga.s`), and the assembler
built in as WebAssembly: it builds, shows errors as you type and each line's address, bytes and
cycles, runs the output in an emulator, and has hover help from the hardware reference. It also
debugs PlayStation, Mega Drive, Neo Geo, Master System, Game Gear, NES, Atari 2600, Apple II+ and Commodore
64 programs in the necro-vm with VS Code's own debugger, stepping backwards included.

## Syntax

* Numbers: `123`, `$7F`, `0x7F`, `7Fh`, `%1010`, `0b1010`, `1010b`, `@17`, `0o17`, `'A'`.
* Expressions with C precedence: `+ - * / % << >> & | ^ ~ ! && || == != < <= > >=`, parentheses,
  `<x` / `>x` (low and high byte), `$` or `*` for the current address.
* Labels: `name:`; local labels `.loop` / `@loop` belong to the last global label. ARM, MIPS,
  PowerPC and the SH-2 also have GNU numeric labels: `1:` can be defined many times, `1b` refers to the nearest
  one before and `1f` to the nearest one after.
* Constants: `name = expr`, `name equ expr`, `name .set expr`. Assigning a name twice makes it a variable.
* Forward references are resolved by repeated passes, so `LDA value` picks zero page when `value`
  later turns out to be below $100. Force a size with `LDA.w` / `LDA a:value` (6502).
* Comments: `;`, `//`, `/* … */`. For MIPS, PowerPC and the SH-2, as in GNU as, `;` separates two
  statements on one line (`li r3, 0; blr`); at the start of a line it is still a comment. The SH-2
  also takes `!` comments, and `#` ones at the start of a line.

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
| `.logical addr` … `.endlogical` (`.phase` / `.dephase`) | assemble for the address the code will be copied to, while the bytes stay where they are; an `.org` region around the block goes on after it, and an `.org` inside changes only the address the code is assembled for |
| `.include "f"` / `.incbin "f" [,offset [,length]]` | source / binary inclusion |
| `.inccsv`, `.inccsv_le16`, `.incjson` | numbers from CSV or JSON |
| `.macro NAME a, b` … `.endmacro` | macros (`.endm` also closes one); the parameters are used as `a` or, as in GNU as, `\a`; `\@` makes labels unique per expansion |
| `.repeat n [, i]` … `.endrepeat` | repetition with an optional counter |
| `.if` / `.elif` / `.else` / `.endif`, `.define` | conditional assembly |
| `.srcline "f", n` | the lines that follow were generated from line `n` of `f`, and errors and listings say so; `.srcline` alone ends it |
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
* As in Devpac and vasm, `dc.w`, `dc.l`, `ds.w`, `ds.l`, `dcb.w` and `dcb.l` start at an even
  address, with the labels of their line: after an odd number of bytes a zero byte comes first.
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
  GNU's `.set noreorder` (`.set reorder` gets a warning). A macro that becomes more than one
  instruction in a delay slot (`li` or `la` with a 32-bit value) gets a warning, as only its first
  instruction runs before the branch.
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

### 8086 and MS-DOS

The `8086` and `dos` targets read NASM syntax for the 8086 and 8088 and produce the same bytes as
NASM: the shortest encodings, `83` with a sign-extended byte where it fits, and segment prefixes
only where written.

* Registers `al`..`bh`, `ax`..`di`, `es`/`cs`/`ss`/`ds`; memory as `[bx+si+disp]`, `[bp-2]`,
  `[1234h]`, with a segment either inside or before the brackets (`[es:di]`, `es:[di]`).
* `byte`, `word` and `dword` give a size where no register does (`inc byte [bx]`); `short`, `near`
  and `far` choose a jump (`jmp short x`, `call far [bx]`, `jmp 1234h:5678h`). Conditional jumps,
  `loop` and `jcxz` have only the short form, so a target out of range is an error (NASM silently
  inverts the condition around a near jump).
* Prefixes go on their own or before the instruction: `rep movsb`, `lock xchg [bx], ax`,
  `es lodsb`.
* `db`/`dw`/`dd`, `resb`/`resw`/`resd`, `times n …`, `incbin`, `align`, `org`, `bits 16` and
  `cpu 8086` work as in NASM, as do `$` and `$$` (the start of the program). Labels before `db` and
  the other data words need no colon; `.name` labels are local.
* The `dos` target writes a .COM program: DOS loads it at offset $100 with every segment register
  set to its segment, so sources that start with `org 100h` assemble unchanged. The image can be up
  to 65,024 bytes.

```
necro -t dos hello.s -o hello.com
dosbox hello.com
```

[examples/dos/logo.s](examples/dos/logo.s) draws the necroassembler logo in VGA mode 13h over a
plasma, with a scroller and the PlayStation demo's song on the PC speaker. Apart from the
scroller, all of the animation is palette cycling, so each frame needs very little CPU time.

```
necro -t dos examples/dos/logo.s -o logo.com
dosbox logo.com
```

### 65C816, SPC700 and the Super Nintendo

The `65816` target reads ca65 syntax. The width of an immediate depends on the M and X flags, which
an assembler cannot see: `.a8` / `.a16` and `.i8` / `.i16` (or `.accu` / `.index 8|16`) say what
they are, and after `.smart` necroassembler follows `rep` and `sep` with constant operands.
Addresses take the shortest form the instruction has (direct page, absolute, long); `z:`, `a:` and
`f:` before the operand, or `.b`, `.w` and `.l` after the mnemonic, force one. `mvn` and `mvp`
take two banks, as `#$7E` or as addresses (whose bank byte is used, as in ca65).

The `spc700` target, for the sound CPU, reads the usual syntax (WLA-DX, bass): `!$1234` is an
absolute address and a plain one is on the direct page, with `$12+x`, `[$12+x]`, `[$12]+y`, `(x)+`,
`$12.3` (a bit) and `/$12.3` (its complement). A small address is never quietly made absolute,
as the P flag can move the direct page.

The `snes` target writes a cartridge, LoROM by default. Assembly starts at $008000 and the bytes
go into the ROM in source order (`.org $018000 $01FFFF` fills a bank up to its end). `.cartridge`
asks for the internal header: at the end the ROM is padded to a power of two and the title
(`.cartridge_title`), map mode (`.cartridge_hirom`, `.cartridge_fastrom`), sizes
(`.cartridge_sram`), region, version, interrupt vectors (`.cartridge_reset`, `.cartridge_nmi`,
`.cartridge_irq`… and the `emu_` ones) and checksum are filled in. The sound CPU's code goes in the
same source after `.spc700`, inside `.logical $0200` … `.endlogical` so that it is assembled for
the address the boot ROM copies it to; `.p816` switches back.

```
        .cartridge
        .cartridge_title "HELLO"
        .cartridge_reset start
        .smart
start:  sei
        clc
        xce                     ; native mode
        rep #$30                ; 16-bit A, X, Y: the immediates below are 16-bit
        ldx #$1FFF
        txs
        sep #$20
        lda #$0F
        sta INIDISP             ; full brightness
```

`.smart` follows the source text, not the program's flow: after a `jsr` to a routine that ends in
another width, write the `rep` or `sep` again.

[examples/snes/logo.s](examples/snes/logo.s) is the MS-DOS logo demo for the Super Nintendo. The
screen comes on at once and the picture is drawn while it shows: the 65C816 draws the logo and
the title into the work RAM, then goes down the picture a row of tiles at a time, filling in the
plasma and turning the row into 8-bit bitplanes, which the vertical blank interrupt copies to
the VRAM as background 1 of mode 3. The scroller is background 2, with each new letter's tiles
built during the frame and copied in the vertical blank. The plasma, the light on the skull, the eyes and the gradients are colour RAM changes,
written by DMA in every vertical blank. The song is SPC700 code in the same source, uploaded
through the sound CPU's boot ROM: a saw bass, a square arpeggio and a triangle lead (both through
the DSP's echo), a sine kick that falls in pitch, and noise for the snare and hi-hat.

```
necro -t spc700 tests/emulator/support/snes_ipl.s -o roms/snes/spc700.rom
necro -t snes examples/snes/logo.s -o logo.sfc
mame snes -rompath roms -cart logo.sfc
```

MAME warns that `spc700.rom` has the wrong checksum, because it is our own stand-in for the boot
ROM, and runs it anyway.

### SH-2 and the Sega Saturn

The `sh2` and `saturn` targets read GNU as syntax for the SH-2 (big-endian), with the same bytes
as GNU as:

* Registers `r0`..`r15` (`sp`), `sr`, `gbr`, `vbr`, `mach`, `macl`, `pr`; operands `#imm`, `@rn`,
  `@rn+`, `@-rn`, `@(disp,rn)`, `@(r0,rn)`, `@(disp,gbr)`, `@(r0,gbr)` and `@(disp,pc)`;
  mnemonics with their size (`mov.l`, `mac.w`) and conditions (`cmp/eq`, `bf/s`).
* Branch targets and the labels of `mov.w label,rn`, `mov.l label,rn` and `mova label,r0` are
  addresses. Delay slots are never filled or checked: the instruction after a delayed branch
  runs before the branch is taken. An out-of-range conditional branch is an error (GNU as
  silently replaces it with a longer sequence).
* `mov.l #value,rn` and `mov.w #value,rn` load any constant from a literal pool, placed at the next
  `.ltorg` / `.pool` or at the end of the source; put it where it is not executed.
* `.word` is 16 bits and `.long` 32; `.align n` aligns to 2^n bytes, filling code with `nop`.
* The `saturn` target assembles the program for $06004000, in the work RAM, and writes a
  cartridge image: a 256-byte header laid out like a disc's IP.BIN (`.saturn_title`,
  `.saturn_product`, `.saturn_version`, `.saturn_date`, `.saturn_area`, `.saturn_stack`), then
  the program, padded to a power of two. The stand-in BIOS of the tests
  ([tests/emulator/support/saturn_bios.s](tests/emulator/support/saturn_bios.s)) copies it to the
  work RAM and starts it, the way the real BIOS starts a disc's first file; the real BIOS does not
  boot cartridges.

[examples/saturn/logo.s](examples/saturn/logo.s) is the MS-DOS logo demo for the Saturn. The
picture is a 256-colour VDP2 bitmap and the scroller a second bitmap moved by the VDP2's scroll
registers. The plasma, the light on the skull and the eyes are colour RAM changes made in every
vertical blank. The song plays on the SCSP, driven by the SH-2 alone with the 68000 left off: six
slots for a saw bass, a square arpeggio, a triangle lead with vibrato, a kick that falls in pitch,
and noise for the snare and hi-hat.

```
necro -t sh2 tests/emulator/support/saturn_bios.s -o roms/saturn/mpr-17933.bin
necro -t saturn examples/saturn/logo.s -o logo.bin
mame saturn -rompath roms -cart logo.bin
```

MAME also wants the CD block's ROMs (`cdb105.bin`, `cdb106.bin`, `ygr022.bin`) and `sega_100a.bin`
to exist; empty files of the right size will do, as the emulator tests do (MAME warns about their
checksums).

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

* `pip install necroassembler` installs the Rust-backed package. The old `Assembler*` classes are
  gone: call `necroassembler.assemble(source, target)` on the whole source instead. Code that needs
  them can stay on `pip install "necroassembler<0.9"`, whose source is on the
  [`legacy`](https://github.com/rdeioris/necroassembler/tree/legacy) branch.
* A number given to a branch (`BNE 5`, `JR 3`) is now the **target address**, as in every other
  assembler, not a raw displacement.
* `.db_to_ascii` always pads with zeros.
* The NES header no longer moves the current address: code after `.cartridge` starts at `.org`.
* `.section` and `.export` are accepted with a warning; ELF output is not ported yet.
* Errors are reported all together with file, line and column, instead of stopping at the first one.

## Releasing

Set the version in `Cargo.toml` (`[workspace.package]` and the `necroassembler` dependency of
`crates/necro-cli`), commit, then push a matching tag:

```sh
git tag -a v0.9.1 -m "necroassembler 0.9.1"
git push origin v0.9.1
```

The Release workflow tests the code, builds the Python wheels (Linux x86-64 and ARM64, Windows,
macOS Intel and Apple Silicon) and the source package, publishes them on PyPI and the crates on
crates.io, and makes a GitHub release with the wheels and zips of the `necro` command line tool. Running it by hand from the Actions tab
builds and tests everything without publishing.

The VS Code extension has a version of its own, in `editors/vscode/package.json`, and its own tag:

```sh
git tag -a vscode-v0.1.0 -m "necroassembler for VS Code 0.1.0"
git push origin vscode-v0.1.0
```

The VS Code extension workflow builds and tests it, attaches the `.vsix` to a GitHub release and
publishes it on the Visual Studio Marketplace and on Open VSX, when the `VSCE_PAT` and `OVSX_PAT`
secrets are set.

## License

MIT
