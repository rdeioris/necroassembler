# Changelog

## Unreleased

- Debug PlayStation programs in the necro-vm: breakpoints, stepping forwards and backwards,
  registers, memory and the cycle count.
- The Machine panel beside a debug session: the GPU's VRAM, the SPU's voices with playback, the
  pad and a timeline to click through, following every stop and refreshing while running.
- Debug Mega Drive programs the same way: the 68000, VDP, Z80, YM2612 and PSG in Variables, Step
  Over and Step Out through `bsr`, `jsr` and `rts`, and the VDP, Z80 and Sound views in the
  Machine panel.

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
