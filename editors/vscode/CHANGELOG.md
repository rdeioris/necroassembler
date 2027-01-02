# Changelog

## Unreleased

- [Ghoul](https://github.com/rdeioris/necroassembler/blob/master/docs/ghoul.md), a small language for games that
  compiles to assembly: colouring, errors as you type, building, each line's bytes and cycles, and hover help for
  registers and `asm` blocks, in files named `game.nes.ghoul` (or `genesis`, `neogeo`, `amiga`, `psx`, `snes`, `gameboy`, `c64`,
  `atari2600`, `apple2`).
- **Show the Generated Assembly** opens what a Ghoul program compiles to beside it, and follows the cursor.
- Debug Ghoul programs by their own lines: breakpoints, stepping, and the generated assembly beside them.
  **Step One Instruction** (Ctrl+F11) goes by instruction. The Amiga's, the Super Nintendo's and the Game Boy's programs can
  be built, not debugged.
- Step Out and Step Over work on Mega Drive programs whose stack starts at the very top of RAM.
- Debug PlayStation programs in the necro-vm: breakpoints, stepping forwards and backwards,
  registers, memory and the cycle count.
- The Machine panel beside a debug session: the GPU's VRAM, the SPU's voices with playback, the
  pad and a timeline to click through, following every stop and refreshing while running.
- Debug Mega Drive programs the same way: the 68000, VDP, Z80, YM2612 and PSG in Variables, Step
  Over and Step Out through `bsr`, `jsr` and `rts`, and the VDP, Z80 and Sound views in the
  Machine panel.
- Debug Master System and Game Gear programs: the launch's `model`, `video`, `region` and `fm`
  (each left out from the ROM header), the Z80, mapper, VDP, PSG, YM2413 and pads in Variables,
  breakpoints on banked code by its bank, Step Over and Step Out through `CALL`, `RST` and `RET`,
  and the VDP, Z80 and Sound views, both pads and the console's buttons in the Machine panel.
- Debug Neo Geo programs, AES and MVS: the 68000 and the Z80, the video chip, the YM2610, the memory
  card and the MVS's coins and clock, on a built-in system ROM (or your own, with `"system"`,
  `"sm1"`, `"sfix"` and `"lo"`), with the Video, Z80, Sound and System views in the Machine panel.
- Debug NES, Atari 2600, Apple II and Commodore 64 programs too: the 6502 and each machine's
  chips in Variables, Step Over and Step Out through `jsr` and `rts`, their chips' breakpoints, and
  the PPU and APU, TIA and TIA sound, Video and Speaker, VIC-II, SID and CIAs, Keyboard and console
  switches in the Machine panel. The Apple II and the C64 can boot with their own ROMs (`"rom"`,
  `"charrom"`, `"kernal"`, `"basic"`, `"chargen"` in the launch configuration).
- `*.atari2600`, `*.apple2` and `*.c64` sources (`.s`, `.asm`, `.inc`) open as 6502 assembly for
  their machine.

## 0.2.0

- The assembler is built in (the WebAssembly build the online playground uses): build from the
  editor's title bar, the command palette or Ctrl+Shift+B, with the output next to the source.
- Errors and warnings as you type, for the file and everything it includes.
- Each line's address, bytes and cycles, lined up in a column on the right, and the selected
  lines' cycles in the status bar.
- Build and Run (Ctrl+F5) with an emulator set per target.
- Settings for the main file, include directories, predefined symbols, the output and symbols
  files, and a `necro` task type for tasks.json.

## 0.1.0

- Syntax colouring for every CPU necroassembler supports: 6502, 65816, SPC700, Z80, Game Boy,
  68000, ARM/Thumb, MIPS, PowerPC, SH-2 and 8086, with each console's hardware register names.
- Hover help from the hardware reference: instructions with their encoding and cycles, and
  hardware registers with their address and bits.
