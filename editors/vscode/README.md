# necroassembler for Visual Studio Code

Write, build and run programs for retro consoles and computers with
[necroassembler](https://github.com/rdeioris/necroassembler), from inside VS Code. The assembler is
built in (the same WebAssembly build as the [online playground](https://rdeioris.github.io/necroassembler/)),
so there is nothing else to install.

- **Build** with the button in the editor's title bar, **necroassembler: Build** from the command
  palette, or Ctrl+Shift+B (a `necro` build task). The output goes next to the source with the
  target's extension: `game.nes.s` makes `game.nes`, `demo.amiga.s` makes `demo.exe`.
- **Errors as you type**, in the editor and the Problems panel, for the file and everything it
  includes.
- **Address, bytes and cycles** after each line, and the cycles of the selected lines in the status
  bar (variable terms such as a page crossing, `+p`, are kept as they are).
- **Build and Run** (Ctrl+F5): builds, then starts the emulator you set for the target.
- **Hover help** from the hardware reference: an instruction's forms, encoding and cycles, a hardware
  register's address and bits.
- **Syntax colouring** for every CPU necroassembler supports: 6502, 65816, SPC700, Z80, Game Boy
  (LR35902), 68000, ARM/Thumb, MIPS, PowerPC, SH-2 and 8086, with every console's hardware register
  names (`PPUCTRL`, `COLOR00`, `REG_DISPCNT`, `GP0`…).

## Choosing the target

Each CPU is a language of its own (`6502 (necroassembler)`, `68000 (necroassembler)`…), and the
target comes from the file name, before the extension:

| File name | Target | Language |
|---|---|---|
| `game.nes.s`, `code.6502.asm` | nes, 6502 | 6502 |
| `game.snes.s`, `code.65816.s` | snes, 65816 | 65816 |
| `music.spc700.s` | spc700 | SPC700 |
| `game.sms.s`, `code.z80.s` | sms, z80 | Z80 |
| `game.gameboy.s`, `code.lr35902.s` | gameboy, lr35902 | Game Boy |
| `game.genesis.s`, `demo.amiga.s`, `code.68000.s` | genesis, amiga, 68000 | 68000 |
| `game.gba.s`, `code.arm.s`, `code.thumb.s` | gba, arm, thumb | ARM / Thumb |
| `game.psx.s`, `code.mips.s` | psx, mips | MIPS |
| `game.gamecube.s`, `code.ppc.s` | gamecube, ppc | PowerPC |
| `game.saturn.s`, `code.sh2.s` | saturn, sh2 | SH-2 |
| `prog.dos.asm`, `code.8086.asm` | dos, 8086 | 8086 |

`.inc` files work the same way. For other names, pick the language from the status bar or map them
in your settings, and set the target:

```json
"files.associations": { "*.s": "necro-6502" },
"necro.target": "nes"
```

## Debugging

Press F5 on a PlayStation source to debug it in the necro-vm, with VS Code's own debugger and
no emulator needed. The file is built first; a failed build shows in Problems and doesn't start.

* Gutter breakpoints work in every necro language. Step Over treats a call and its delay slot as
  one step.
* Step Back and Reverse Continue go backwards through the timeline.
* The Call Stack shows the pipeline, WB first.
* The Variables view shows the CPU, COP0, GTE, interrupts and DMA, timers, GPU and SPU.
* The Breakpoints view's checkboxes break on unmapped accesses, SPU IRQs, key on, voice end, a
  full GPU FIFO, or an interrupt by number.
* `"bios"` in a launch configuration takes the path of a BIOS ROM to boot through; the program
  stops when it is side-loaded. `"bios": "openbios"` works only in a build of the extension made
  after building OpenBIOS with `tools/bios/build-openbios.sh`; the published VSIX does not carry it.
* The status bar shows the cycle, frame, scanline and the cycles since the last stop.

Other editors can run `node dap/necro-dap.mjs --target psx` as a debug adapter.

### The Machine panel

The Machine panel opens beside the editor when a session starts, or from the debug toolbar's
button (**necroassembler: Show the Machine**). It follows every stop, and refreshes a few times a
second while the program runs:

* **GPU**: VRAM, or only the display area, with the GPU's FIFO.
* **SPU**: the voices, sound RAM and a playback, once or in a loop, of the timeline's selection
  (Shift+drag on it; Shift+click drops it), its visible range or from the cursor on, with a playhead
  on the timeline.
* **The timeline**: the mouse wheel zooms (so the lanes scroll with the scrollbar), dragging pans,
  and a click goes to that cycle, which the Call Stack, Variables and the highlighted line follow.
  While paused, dragging the ruler scrubs through time; the view follows the cursor while running.
* **Pad 1**: the keyboard and gamepads while running; paused, a click on a button holds or lets
  go of it from the cursor on. What the pad does is recorded on the timeline. The keys are the
  playground's: the arrows, Z X A S (Cross, Circle, Square, Triangle), Q W E R (L1, R1, L2, R2),
  Enter (Start) and Backspace (Select).

Closing the panel doesn't end the session; when the session ends the panel dims, and the
next session (a restart too) takes it over. Turn
`necro.debug.showMachine` off to open it only from the button.

## Settings

| Setting | |
|---|---|
| `necro.target` | The target for every file (`nes`, `amiga`, `gba`…), instead of the file name's. |
| `necro.mainFile` | For a program split over several files: the one a build assembles (relative to the workspace folder). Errors then show in every file it includes. |
| `necro.includePaths` | Where `.include` and `.incbin` look after the including file's folder (like `-I`). |
| `necro.defines` | Predefined symbols (like `-D`): `{ "DEBUG": 1 }`. |
| `necro.outputFile` | Where the output goes: `${workspaceFolder}/build/${fileBasenameNoExtension}.nes`. |
| `necro.symbolsFile` | Also write the symbols, for an emulator's debugger: `${workspaceFolder}/build/game.sym`. |
| `necro.run` | The emulator for each target (`*` for any), with `${output}` for the built file. |
| `necro.lineInfo` | `full` (address, bytes and cycles), `cycles`, or `off`. **necroassembler: Toggle Line Addresses, Bytes and Cycles** cycles through them. |
| `necro.lineInfoColumn` | The column that information is lined up at (60), or further right if a line is longer. |
| `necro.liveCheck`, `necro.liveCheckDelay` | Assemble while typing, and how long after the last key. |
| `necro.debug.showMachine` | Open the Machine panel when a debug session starts (on by default). |

For example, in `.vscode/settings.json`:

```json
{
  "necro.mainFile": "src/main.nes.s",
  "necro.includePaths": ["include"],
  "necro.outputFile": "${workspaceFolder}/build/game.nes",
  "necro.run": {
    "nes": "Mesen \"${output}\"",
    "gba": "mgba-qt \"${output}\"",
    "gamecube": "Dolphin -e \"${output}\"",
    "dos": "dosbox \"${output}\""
  }
}
```

In a folder VS Code does not trust, `necro.run`, the output and symbols files, `necro.mainFile` and
`necro.includePaths` come only from your user settings, not from the folder's.

A `tasks.json` task can build a given file:

```json
{ "version": "2.0.0", "tasks": [{ "type": "necro", "file": "src/main.nes.s", "group": "build" }] }
```

## Building the extension from the repository

```sh
sh tools/build-web.sh                # the assembler as WebAssembly, and the hardware reference
cd editors/vscode
npm ci
npm run build                        # grammars, language settings, and lib/ (assembler, reference)
npm test                             # the grammars colour like the playground; builds work
npx @vscode/vsce package             # necroassembler-<version>.vsix
code --install-extension necroassembler-<version>.vsix
```

The grammars in `syntaxes/` are generated by `tools/editors/build.mjs` from
`web/tools/highlight.js`, the playground's own colouring: change the rules there, not in the JSON.
`src/core.mjs` is how the extension uses the assembler, tested under node by `tools/editors/test.mjs`.
