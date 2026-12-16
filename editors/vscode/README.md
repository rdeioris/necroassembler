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
| `game.nes.s`, `game.atari2600.s`, `game.apple2.s`, `game.c64.s`, `code.6502.asm` | nes, atari2600, apple2, c64, 6502 | 6502 |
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

Press F5 on a PlayStation, Mega Drive, NES, Atari 2600, Apple II+ or Commodore 64 source to debug
it in the necro-vm, with VS Code's own debugger and no emulator needed. The file is built first; a
failed build shows in Problems and doesn't start. The machine is the target's, chosen as for a
build (a plain `.s` in the 6502 language is a NES program), or the launch configuration's
`"target"`. The Apple II and the C64 boot through small built-in ROMs, so a program needs no
system ROM: an Apple II binary runs from its load address, a C64 PRG through its `.basic_sys` line.

* Gutter breakpoints work in every necro language. A breakpoint stops once its line's instruction
  has run.
* Step Over runs a call through: on the PlayStation a `jal` and its delay slot, on the Mega Drive
  a `bsr` or `jsr`, on the 6502 machines a `JSR`, to the instruction after it; a branch to itself
  (`bra.s *`) is one step. Step Out runs to `$ra` on the PlayStation, and elsewhere until the
  function's return (`rts`, `rtr`, `rte` on the Mega Drive, `RTS` or `RTI` on the 6502) has run,
  recursion included, and the instruction after the call. Both run like Continue: Pause stops
  them.
* Step Back and Reverse Continue go backwards through the timeline.
* The Call Stack shows the PlayStation's pipeline, WB first; on the Mega Drive the instruction
  that has run, the one running and the one prefetched; on the 6502 machines the instruction that
  has run, the one running and the next one (or the RESET, NMI or IRQ sequence).
* The Variables view shows the PlayStation's CPU, COP0, GTE, interrupts and DMA, timers, GPU and
  SPU; the Mega Drive's 68000, its status (the beam, the bus owner, the interrupt level, TMSS),
  VDP, Z80, YM2612, PSG and pad. On the 6502 machines, the 6502 and the beam, then the NES's PPU,
  APU and pads; the 2600's TIA, its audio, the RIOT and the joystick and switches; the Apple II's
  video, speaker and keyboard; the C64's VIC-II, SID, both CIAs, the banking and the input.
* The Breakpoints view's checkboxes break, on the PlayStation, on unmapped accesses, SPU IRQs, key
  on, voice end, a full GPU FIFO, or an interrupt by number; on the Mega Drive on unmapped
  accesses, the VDP used while TMSS is locked, an interrupt level, a VDP register write, a VDP DMA,
  a Z80 address, a Z80 interrupt, the Z80's bank window, a YM2612 key on or timer overflow. The
  6502 machines have their chips' own: the NES's IRQ, NMI, vblank, sprite 0, OAM DMA, the APU's
  frame and DMC IRQs, a mapper bank switch and the PPU and APU register accesses; the 2600's TIA
  writes, WSYNC, VSYNC, the RIOT timer and collisions; the Apple II's soft switches and speaker;
  the C64's IRQ, NMI, raster lines, badlines, SID gates, CIA timers, banking and the VIC-II, SID
  and CIA register accesses.
* Hovering a symbol shows the word at its address (big-endian on the Mega Drive); on the 6502
  machines the byte there and the 16-bit word it starts.
* `"bios"` in a launch configuration takes the path of a BIOS ROM to boot through; the program
  stops when it is side-loaded. `"bios": "openbios"` works only in a build of the extension made
  after building OpenBIOS with `tools/bios/build-openbios.sh`; the published VSIX does not carry it.
* The Apple II and the C64 run on stub ROMs; give the machine's own as file paths in the launch
  configuration (`"rom"` and `"charrom"` for the Apple II, `"kernal"`, `"basic"` and `"chargen"`
  for the C64) and it boots as the real machine does.
* The status bar shows the cycle, frame, scanline and the cycles since the last stop.

Other editors can run `node dap/necro-dap.mjs --target psx` (or `genesis`, `nes`, `atari2600`,
`apple2`, `c64`) as a debug adapter. A target the debugger does not describe yet answers the launch with an error.

### The Machine panel

The Machine panel opens beside the editor when a session starts, or from the debug toolbar's
button (**necroassembler: Show the Machine**). It follows every stop, and refreshes a few times a
second while the program runs:

* **GPU**: VRAM, or only the display area, with the GPU's FIFO.
* **SPU**: the voices, sound RAM and a playback, once or in a loop, of the timeline's selection
  (Shift+drag on it; Shift+click drops it), its visible range or from the cursor on, with a playhead
  on the timeline.
* **VDP** (Mega Drive): the display, the planes, the window, the sprites, the tiles and CRAM,
  hovering says what is under the pointer, with the VDP's registers, latch, FIFO and DMA.
* **Z80** (Mega Drive): its registers and bus state, and a disassembly around its PC; a click on a
  line sets or clears a Z80 breakpoint there, and "break on" stops on a Z80 interrupt or a bank
  window access.
* **Sound** (Mega Drive): the YM2612's channels, operators, LFO, timers and DAC, and the PSG; the
  playback is the SPU's, at 53,267 Hz, and "break on" stops on a key on or a timer overflow.
* **PPU** and **APU** (NES): the picture, the pattern tables, the nametables with the scroll
  window, the palette and OAM; the APU's channels, with the playback.
* **TIA** and **TIA sound** (Atari 2600): the picture, this line's objects, the playfield, the
  collisions and the RIOT; the two sound channels, with the playback.
* **Video** and **Speaker** (Apple II): the picture and the text and graphics pages decoded; the
  speaker's clicks, with the playback.
* **VIC-II**, **SID** and **CIAs** (Commodore 64): the picture, the screen and character memory, the
  sprites and the beam; the SID's voices and filter, with the playback; both CIAs' ports, timers
  and interrupts.
* **Keyboard** (Apple II, Commodore 64): while the program runs, the keys typed in its box (or on
  the picture) go to the machine, one a frame; under it, what the keyboard holds. The Apple II
  takes upper case, Return, the arrows, Esc and Ctrl+A to Z; the C64 takes its keys by position
  (Shift+2 is `"`, Tab is CTRL, the left Alt C=, Esc RUN/STOP, Home CLR/HOME, F1 to F8), the arrows
  there being its cursor keys.
* **The timeline**: the mouse wheel zooms (so the lanes scroll with the scrollbar), dragging pans,
  and a click goes to that cycle, which the Call Stack, Variables and the highlighted line follow.
  While paused, dragging the ruler scrubs through time; the view follows the cursor while running.
* **Pad 1**: the keyboard and gamepads while running; paused, a click on a button holds or lets
  go of it from the cursor on. What the pad does is recorded on the timeline. The keys are the
  playground's: the arrows, Z X A S (Cross, Circle, Square, Triangle), Q W E R (L1, R1, L2, R2),
  Enter (Start) and Backspace (Select); on the Mega Drive the arrows, Z X C (A, B, C) and Enter
  (Start); on the NES the arrows, Z X (A, B), Enter (Start) and Shift (Select); the 2600's
  joystick is the arrows and Space (fire), the C64's in port 2 the arrows and Ctrl (fire). The
  2600's console switches are under it: a click flips one, and RESET and SELECT, while running, are
  pressed only as long as the click. Ctrl+key stays VS Code's, except on a machine that uses Ctrl
  while it runs: the C64's fire with a joystick key, the Apple II's Ctrl+A to Z typed in its box. A key goes back up where it went down (the pad or the keyboard),
  wherever the focus has moved; the keys still held are let go when the run stops or the panel
  loses the focus, and Shift doesn't press the pad while the pointer is over the timeline.

The breakpoints the panel's views set last as long as the panel: closing it takes them away.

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
