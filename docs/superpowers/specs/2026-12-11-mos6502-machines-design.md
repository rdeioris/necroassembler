# 6502 machines cycle debugger — design

Date: 2026-12-11.

## Goal

Cycle-level emulation and debugging, in the playground and in VS Code, of four machines built
around the MOS 6502: the NES, the Atari 2600, the Apple II+ and the Commodore 64. They work like
the PlayStation and the Mega Drive do. The debugger shows what the machine does on every CPU
cycle: the bus cycle the 6502 is in, why it is stalled (DMA, a badline, WSYNC), what the video and
sound chips do, and when interrupts fire. It draws the picture and plays the sound. It steps
forwards and backwards by a cycle or an instruction, and it jumps to any cycle.

All four machines share one 6502 core, `crate::mos6502`. It sits behind a bus trait, the way the
Z80 core (`crate::z80`, branch `claude/megadrive-debugger-05705d`) and the shared 68000 core
(`crate::m68k`, branch `claude/amiga-debugger-99feb6`) do. Each machine is its own module on that
core.

## Scope

In:

- **The 6502 core.**
  - Cycle-exact, with every documented and undocumented opcode.
  - Two variants: the NMOS 6502 (decimal mode) and the Ricoh 2A03 (no decimal mode).
  - The 6507 is the NMOS core with the machine's bus decoding 13 address lines.
  - A disassembler.
- **The NES, NTSC.**
  - 2C02 PPU at dot level.
  - 2A03 APU: two pulses, triangle, noise, DMC and the frame counter.
  - OAM DMA and DMC DMA stalls.
  - Two standard pads.
  - Mappers 0 (NROM), 1 (MMC1), 2 (UxROM) and 3 (CNROM).
- **The Atari 2600, NTSC.**
  - TIA: playfield, two players, two missiles, the ball, collisions, HMOVE, WSYNC and two audio
    channels.
  - RIOT (6532): 128 bytes of RAM, the timer, and ports A and B.
  - A joystick and the console switches.
  - 2K and 4K cartridges, with no bank switching.
- **The Apple II+.**
  - 48 KB of RAM.
  - Text, lo-res and hi-res, with NTSC artifact colour, page 1 and 2, and mixed mode.
  - The soft switches, the speaker, the keyboard, and the floating bus on video reads.
  - No Disk II and no language card.
- **The Commodore 64, PAL (6569 VIC-II, 6581 SID).**
  - The VIC-II, cycle by cycle:
    - badlines and sprite DMA, which stall the CPU through BA/RDY;
    - the raster IRQ and the sprite collision IRQs;
    - every graphics mode;
    - borders, including the vertical and side border tricks.
  - The SID: three voices with every waveform, ring modulation, sync, ADSR, and the filter.
  - CIA 1 and 2: timers A and B, TOD, the ports with the keyboard and joystick matrix, and the
    interrupts (IRQ from CIA 1, NMI from CIA 2).
  - The 6510's port at $00/$01 and the memory banking it drives.
  - The VIC bank selected through CIA 2.
  - Colour RAM.
  - PRG loading.
- **On every machine:**
  - lanes, breakpoints, the state, the picture and the audio, in the playground and in VS Code;
  - the audio log, the Audio lane, a sound-chip window, selection playback and WAV export, as the
    PlayStation SPU does (`2026-12-08-psx-spu-design.md`).
- **In the assembler:**
  - mnemonics for the undocumented opcodes;
  - targets `atari2600`, `apple2` and `c64`;
  - examples for each.

Out, for later specs:

- the 65C02 and the Apple IIe;
- Disk II and the language card;
- the Atari 8-bit line (ANTIC/GTIA/POKEY);
- PAL NES and the NTSC C64;
- MMC3 and other mappers;
- 2600 bank switching (F8, F6, ...);
- the C64's 1541 drive, tape and REU;
- the 8580 SID;
- light pens and paddles.

## Legal ground rules

- Behaviour comes from public documentation and is checked against MAME as a black box. The
  sources are:
  - MOS's datasheets and programming manual;
  - the "NMOS 6510 Unintended Opcodes" document (Groepaz);
  - the NESdev wiki;
  - the Stella Programmer's Guide;
  - Andrew Towers' TIA hardware notes;
  - *Understanding the Apple II* (Sather);
  - Christian Bauer's *The MOS 6567/6569 video controller*;
  - the SID datasheet and reSID's published notes, as a description and never as code.
- No copyrighted system ROM is shipped or downloaded. The machines boot from **stub ROMs** written
  for this project:
  - The C64's stub sets the hardware up as the KERNAL leaves it: $01 = $37, CIA 1 timer A at 60 Hz
    for the IRQ, the VIC-II and SID registers, screen at $0400, and the IRQ/NMI vectors through
    $0314/$0318. Then it jumps to the program.
  - The Apple II's stub clears the text page, sets the text mode, and jumps to the program.
- Text modes need a character generator. The machines use an 8x8 public-domain font (font8x8,
  Daniel Hepper, public domain) laid out in the C64's and the Apple's character codes.
- The real ROMs (KERNAL, BASIC, CHARGEN; the Apple II+ ROM and its character ROM) can be given as
  load options, as the PSX BIOS can, and are then used in place of the stubs.
- Test data is downloaded at test time, never committed:
  - SingleStepTests 65x02 (MIT), pinned to commit `2f6980a2d95757486c7bee24355c360e40e2a224`;
  - Klaus Dormann's functional and decimal tests (GPL-3.0), pinned to commit
    `7954e2dbb49c469ea286070bf46cdd71aeb29e4b`.
- MAME is used only as an outside program on the build box, never linked. The build box has no
  Apple II or C64 system ROMs, so those two machines are checked against MAME only where no ROM is
  needed (see "Checking").

## Structure

```
crates/necro-vm/src/
  mos6502/        the core: mod.rs (registers, sequencer), bus.rs (Mos6502Bus), ops.rs (the
                  micro-step programs), alu.rs (ADC/SBC with decimal), dasm.rs, tests.rs
  chips/          a font8x8 module used by two machines (font.rs)
  nes/            mod.rs, bus.rs, ppu/ (regs, render, sprites), apu/ (pulse, triangle, noise,
                  dmc, frame), mapper.rs, pad.rs, lanes.rs, breakpoint.rs, state.rs,
                  debuggable.rs
  atari2600/      mod.rs, bus.rs, tia/ (video, audio), riot.rs, input.rs, lanes.rs,
                  breakpoint.rs, state.rs, debuggable.rs
  apple2/         mod.rs, bus.rs, video.rs, speaker.rs, keyboard.rs, stub.rs, lanes.rs,
                  breakpoint.rs, state.rs, debuggable.rs
  c64/            mod.rs, bus.rs, vic/ (sequencer, graphics, sprites, border), sid/ (voice,
                  envelope, filter), cia.rs, stub.rs, keyboard.rs, lanes.rs, breakpoint.rs,
                  state.rs, debuggable.rs
```

Shared files change as little as possible:

- `lib.rs`: the new modules;
- `trace.rs`: new `Lane` variants;
- `crates/necro-wasm/src/debugger.rs`: four arms in `load`, `lanes`, `spaces` and `describe`;
- `web/app.js`: four entries in `MACHINES`;
- `bin/necro-vm.rs`: the targets;
- the README: one paragraph per machine.

`chips/` is the same folder name the Master System branch uses (`chips/sn76489.rs`), so the two
merge side by side.

## The 6502 core

**The bus.**

```rust
pub trait Mos6502Bus {
    /// A read cycle (an opcode fetch or a dummy read included).
    fn read(&mut self, addr: u16) -> u8;
    fn write(&mut self, addr: u16, v: u8);
    /// RDY is low: a read cycle doesn't happen and repeats on the next cycle. Write cycles
    /// ignore it (the NMOS 6502 finishes its writes).
    fn rdy(&self) -> bool { true }
    fn irq(&self) -> bool;
    /// The NMI line; the core takes an NMI on its falling (asserting) edge.
    fn nmi(&self) -> bool;
    /// The byte at `addr` without side effects (the disassembler, the debugger).
    fn peek(&self, addr: u16) -> u8;
}
```

**The sequencer.**

- One `tick` is one cycle, and every cycle is exactly one bus access, as on the chip.
- Each opcode is a program of micro-steps, taken from the per-cycle tables in the 64doc and
  "Unintended Opcodes" documents, covering:
  - every addressing mode's dummy reads and writes;
  - the RMW double write;
  - the page-crossing extra cycle.
- The core's state is the step index plus a few latches (address, data, base, opcode). A snapshot
  can therefore be taken between any two cycles. `tick` returns `Busy`, `Retired { pc }`,
  `Interrupt { vector }` or `Stalled` (RDY low).

**Interrupts.**

- IRQ and NMI are sampled on the second-to-last cycle of each instruction.
- A taken branch with no page cross delays the poll by one instruction (the branch quirk).
- An NMI that comes during the first cycles of BRK or IRQ processing hijacks the vector
  ($FFFA instead of $FFFE).
- CLI, SEI and PLP change I after the poll, so their effect is one instruction late.
- RESET runs the 7-cycle sequence (three dummy stack reads, S - 3).

**Decimal mode** follows the NMOS flags for ADC and SBC, including N, V and Z from the binary
result where the chip computes them that way. The 2A03 variant ignores D.

**Undocumented opcodes.**

- The stable ones: SLO, RLA, SRE, RRA, SAX, LAX, DCP, ISC, ANC, ALR, ARR, SBX, LAS, the NOPs with
  operands, and SBC $EB.
- The unstable ones, emulated as the SingleStepTests vectors expect:
  - ANE and LXA with the magic constant the vectors use (it varies by chip and temperature; the
    constant is a named setting);
  - SHA, SHX, SHY and TAS, including the high-byte AND and the page-cross address corruption.
- JAM (the 12 KIL opcodes) stops the core: the machine halts with an error naming the opcode and
  its address.

**Disassembly** in necroassembler's syntax. The undocumented opcodes use the mnemonics the
assembler accepts.

## The machines

One `Machine::tick` is one CPU cycle on every machine. The other chips do their share of the cycle
inside it, so a snapshot falls between two CPU cycles.

### NES (`nes`)

**Clocks.**
- The CPU runs at 21.477272 MHz / 12 = 1.789773 MHz.
- The PPU makes 3 dots per CPU cycle.
- The PPU starts at a fixed dot after reset. Its phase relative to the CPU is fixed, with the
  phase marked as an estimate until checked against MAME.

**PPU.**
- Dot-level emulation of a scanline's fetches:
  - nametable, attribute and two pattern fetches per tile;
  - sprite evaluation over dots 65-256;
  - the sprite pattern fetches over dots 257-320.
- The loopy v/t/x/w scroll registers, updated on their documented dots.
- Sprite 0 hit and sprite overflow, including the hardware's diagonal-scan overflow bug.
- The odd-frame skipped dot with rendering on.
- The VBL flag/NMI race when $2002 is read near dot 1 of line 241.
- The $2007 read buffer, palette RAM with its mirrors, and PPU open bus with decay.
- The picture is the 256x240 index buffer, drawn with a 2C02 palette (an original table, generated
  from the documented NTSC decoding, not copied from a palette file).

**APU.**
- Pulses with sweep, the triangle with its linear counter, noise, and DMC with its sample fetch.
- The frame counter in 4- and 5-step modes, and its IRQ.
- The length counters, and the $4017 write delay.
- The mixer uses the documented non-linear formulas.

**DMA.**
- OAM DMA ($4014) halts the CPU through RDY for 513 or 514 cycles (alignment).
- DMC fetches steal 1 to 4 cycles, depending on the cycle they hit.
- The DMA read conflicts with $4016/$4017 and $2007 are reproduced as documented.

**Cartridge.**
- iNES 1.0 and NES 2.0 headers.
- Mapper 0; mapper 1 with its serial shift register and the consecutive-write ignore; mappers 2
  and 3.
- Mirroring from the header or the mapper. CHR RAM when the header has no CHR ROM.

**Input.** Two standard pads on $4016/$4017, with the strobe and the shift register.

**Audio sample.** Every 40 CPU cycles: 1,789,773 / 40 = 44,744 Hz. The APU's output is averaged over
those cycles.

### Atari 2600 (`atari2600`)

**Clocks.**
- The CPU (a 6507) runs at 3.579545 MHz / 3 = 1.193182 MHz.
- The TIA makes 3 colour clocks per CPU cycle; a line is 228 colour clocks, which is 76 CPU cycles.

**TIA video.**
- The playfield, two players, two missiles and the ball, with their positions counting on the
  colour clock as on the chip:
  - RESPx strobe delays;
  - HMOVE's comb ("HMOVE bars") and its late-HMOVE effects, the documented ones;
  - VDELP and VDELBL;
  - NUSIZ copies and size;
  - REFP.
- Collision latches.
- WSYNC holds RDY low until the start of the next line.
- VSYNC and VBLANK. The picture is 160 x the lines between VSYNCs (up to 312), with an original
  NTSC palette table.

**TIA audio.**
- Two channels: AUDC (the 16 polynomial and divider modes), AUDF and AUDV.
- They are clocked twice a line as on the chip, at 31,399 Hz.
- The audio sample is one per half line (every 38 CPU cycles, 31,399 Hz), so it is exact.

**RIOT (6532).**
- 128 bytes of RAM.
- The interval timer: TIM1T, TIM8T, TIM64T and T1024T, its underflow to the 1-cycle rate, and the
  INTIM/TIMINT reads.
- Port A: the joystick. Port B: the console switches.

**Cartridge.** 2K or 4K, seen at $1000-$1FFF; 2K is mirrored. The address space is 13 bits.

### Apple II+ (`apple2`)

**Clocks.**
- The CPU runs at 1.0205 MHz: 65 cycles a line, the 65th "long" cycle being 2 colour clocks longer.
- 262 lines.
- The video scanner advances with the CPU cycle and makes the floating bus: a read of a soft switch
  or of an unmapped address returns what the scanner fetched that cycle.

**Memory.**
- 48 KB of RAM at $0000-$BFFF.
- I/O at $C000-$C0FF: keyboard, strobe, speaker, the graphics, text, mixed, page and hires soft
  switches, and the annunciators.
- The ROM at $D000-$FFFF is the stub, or the real ROM when it is given.

**Video.**
- Text uses the character generator, with inverse and flash.
- Lo-res.
- Hi-res, with NTSC artifact colour from the bit pattern and the palette bit's half-dot delay.
- Mixed mode and pages 1 and 2.
- The picture is 280x192 in monochrome dots, coloured in the view (a 560x192 RGBA image), so the
  frame buffer stays the scanner's raw bytes.

**Speaker.** Each access to $C030 toggles it. The audio sample is every 23 CPU cycles (44,370 Hz):
the speaker's level averaged over those cycles, through a DC-blocking filter so a held speaker
fades as it does through the real capacitor.

**Keyboard.** Keys come in through `input` as the ASCII code with the strobe at $C000/$C010.

**Program.** A DOS 3.3 binary file: a 2-byte load address and a 2-byte length, then the bytes. The
stub jumps to the load address.

### Commodore 64 (`c64`)

**Clocks.**
- PAL: 17.734475 MHz / 18 = 985,248 Hz.
- 63 cycles a line, 312 lines.
- The VIC-II draws 8 pixels per cycle.

**VIC-II (6569)**, after Christian Bauer's document, cycle by cycle:

- Each cycle's two half-cycle accesses: the VIC's in phase 1 (character or bitmap data, sprite
  pointers and data, refresh, idle), and in phase 2 the CPU's or, on badlines and sprite fetches,
  the VIC's c-access and s-accesses.
- BA goes low 3 cycles before the VIC takes phase 2. The 6502's RDY is BA, so a read stalls and
  writes continue for up to 3 cycles, as on the chip.
- Badlines: the DEN check on line $30 and YSCROLL, so FLD and FLI work.
- The display/idle state, VC, VCBASE and RC.
- Sprites:
  - the MC/MCBASE counters, Y expansion's flip-flop, the display and DMA checks on their cycles;
  - X positions in pixels, with the documented sprite X order;
  - sprite-sprite and sprite-background collisions and their IRQs.
- All graphics modes, the invalid ones included (black), and the colours.
- The border unit with its main and vertical flip-flops on their documented compare cycles, so
  opening the borders works.
- The raster IRQ, including the compare on line 0's cycle 1.
- The light pen is out.

**SID (6581).**
- Three voices:
  - the 24-bit phase accumulator;
  - the four waveforms and their combined waveforms, as the documented AND approximation;
  - ring modulation, sync, and the test bit;
  - noise from the 23-bit LFSR, clocked on bit 19.
- ADSR with the rate counter, its period table, the exponential decay steps and the ADSR delay bug.
- The filter: a two-integrator state-variable filter with the 6581's cutoff curve as a published
  approximation, resonance, and the mode bits. The filter's curve is marked as an estimate.
- The volume register, with its DC offset (the $D418 digi trick works).
- OSC3 and ENV3 reads. The paddle registers read $FF.
- The SID is clocked every CPU cycle. The audio sample is every 22 cycles (44,784 Hz), as the
  average of those cycles.

**CIA 1 and 2 (6526).**
- Timers A and B, with their modes: one-shot, continuous, B counting A's underflows, force load,
  and the documented 1-cycle pipeline delays.
- TOD with alarm, from the 50 Hz mains.
- ICR with the read-clears behaviour and the documented 1-cycle IRQ delay.
- The ports: CIA 1 has the keyboard matrix and the joysticks; CIA 2 has the VIC bank (PA0-1).
- CIA 1's interrupt drives IRQ; CIA 2's drives NMI.

**Memory.**
- 64 KB of RAM.
- The 6510 port ($00 direction, $01 data) with LORAM, HIRAM and CHAREN, which select BASIC, KERNAL,
  CHARGEN and I/O as on the PLA.
- The VIC sees the RAM in 16 KB banks, with CHARGEN at $1000/$9000.
- Colour RAM is 4 bits; the high nibble reads from the floating bus.

**Program.** A PRG: 2-byte load address, then the bytes.
- If the program starts with a BASIC line `SYS nnnn`, the stub jumps to nnnn.
- Otherwise it jumps to the load address.

**Input.** The joystick in port 2 and the keyboard matrix through `input`.

## Lanes

Every machine shows these lanes:

- `6502`: one run per instruction;
- `bus`: each cycle's access, as read/write/fetch/dummy with its address and value;
- `stall`: cycles RDY holds the CPU, with the cause;
- `IRQ`: IRQ and NMI lines, with their source, and the vector taken;
- `Audio`: the waveform;
- `pad`: input changes.

The new lanes are `Lane::Mos6502` (named "6502"), `Lane::Stall` (shared with the PSX), and the
chips' lanes below.

| Machine | Its own lanes |
|---|---|
| NES | `PPU` (register accesses, decoded), `dots` (the fetch on each dot: NT/AT/PT/sprite/idle), `line` (visible, post-render, vblank, pre-render), `OAM DMA`, `DMC`, `APU` (register writes, decoded, and frame counter steps), `mapper` (bank switches) |
| 2600 | `TIA` (register writes, decoded: positions, HMOVE, graphics), `line` (VSYNC, VBLANK, visible, the beam's colour clock), `RIOT` (timer writes, underflow, port reads), `TIA audio` |
| Apple II | `switches` (soft switch accesses), `line` (the scanner's line and whether it is in the visible area), `speaker` (toggles) |
| C64 | `VIC-II` (register writes, decoded, and the reads that change something; the raster and collision interrupts), `VIC DMA` (a run per stretch BA is held for one cause: a badline or sprite N; each half-cycle's access is in the state's `vic.access`), `line` (the raster line, whether it starts as a badline, the border flip-flops), `SID` (register writes, decoded: gate, waveform, ADSR, filter; gate on/off), `CIA 1`, `CIA 2` (register writes and the reads with side effects, timer underflows, the interrupt), `bank` (the $01 port's LORAM/HIRAM/CHAREN and the VIC bank) |

## Breakpoints

The same string forms as the other machines:
- `pc:C000`, `read:0200-02FF`, `write:2000-2007`, `irq`, `nmi`;
- `jam`, always on;
- the chips' events:

| Machine | Breakpoints |
|---|---|
| NES | `ppureg:N` (a PPU register access), `vblank`, `sprite0` (sprite 0 hit), `oamdma`, `apureg:N`, `frameirq`, `dmcirq`, `mapper` |
| 2600 | `tiareg:NN`, `wsync`, `vsync`, `timer` (the RIOT timer underflow), `collision` |
| Apple II | `switch:C0NN`, `speaker` |
| C64 | `vicreg:NN`, `raster:NNN` (the raster line reached), `badline`, `sidreg:NN`, `gate:V` (voice V's gate on), `cia1:N`, `cia2:N` (a register access), `cia1`, `cia2` (an interrupt raised), `underflow:1A`-`2B`, `bank` (a $01 or VIC bank change) |

The C64's bare `cia1` and `cia2` exist in the string API only (`set_breakpoints` and the
playground): the description lists `cia1` and `cia2` with a register condition, and a VS Code filter
that has a condition can't be set without one; the CIAs' interrupts are `irq` and `nmi` there.

## Snapshots

- `memories()` holds what changes:
  - NES: the 2 KB RAM, VRAM 2 KB, palette RAM, OAM, CHR RAM and the cartridge's PRG RAM when there
    are any, and the frame buffer;
  - 2600: the RIOT RAM and the frame buffer;
  - Apple II: the 48 KB of RAM;
  - C64: the RAM, colour RAM and the frame buffer.
- Cartridges, ROMs and the stubs are not in `memories()`.
- The snapshot interval is 100,000 CPU cycles on every machine (about 50-100 ms of their time).
  `EVENTS_MAX` and `FIND_BUDGET` are the defaults. They are tuned if replaying a frame is slow in
  the browser.

## Audio

Each machine yields a stereo sample at its fixed interval; the left and right channels are equal on
these mono machines. The shared `Timeline` audio log, `Debugger.audio`/`audio_peaks`, the Audio lane,
and the selection playback and WAV export are used unchanged.

| Machine | `"audio":{"cycles","rate"}` | Chip window |
|---|---|---|
| NES | 40, 44744 | APU: each channel's registers decoded, period, length counter, envelope/linear counter level bar, sweep, the DMC's address and bytes left, the frame counter mode |
| 2600 | 38, 31399 | TIA audio: both channels' AUDC (named), AUDF, AUDV and the poly counters |
| Apple II | 23, 44370 | Speaker: toggles per frame, the current level, the last toggle's cycle |
| C64 | 22, 44784 | SID: each voice's frequency, pulse width, waveform, gate, ADSR phase and envelope level bar, the filter's cutoff, resonance, routing and mode, the volume |

Each chip window has the play buttons: the visible range, and the cursor to the frontier.

## WASM, playground and VS Code

- `Debugger.load(target, bytes, listing, options)` takes `"nes"`, `"atari2600"`, `"apple2"` and
  `"c64"`. The options are `{ kernal, basic, chargen }` for the C64 and `{ rom, charrom }` for the
  Apple II.
- `Debugger.describe(target)` returns each machine's `DESCRIPTION`: frames, status, scopes,
  breakpoints, step (call `^jsr`, return `^(rts|rti)`, the return stack from S at $0100 | S),
  memory (`little` endian), chunk (one frame of CPU cycles), views, memories and audio. VS Code
  needs nothing machine-specific beyond it.
- The memory spaces:

| Machine | Spaces |
|---|---|
| NES | `cpu`, `ppu` (the PPU's 16 KB as it sees it), `oam`, `palette`, `frame` |
| 2600 | `cpu` (13-bit), `tia` (the registers' latched values), `frame` |
| Apple II | `cpu`, `frame` |
| C64 | `cpu` (as the CPU sees it with the current banking), `ram`, `vic` (the VIC's 16 KB as it sees it), `color`, `frame` |

- The web views, one per machine, each with the interface `md-view.js` has (`target`, `cpu`,
  `spaces`, `labels`, `kinds`, `cpuSections`, `sourceLines`, `focusLine`, `position`, ...):
  - `nes-view.js`, with the windows `panels/nes-ppu.js` (pattern tables, nametables with the scroll
    window, the palette, the OAM list and the dot's fetch) and `panels/nes-apu.js`;
  - `a26-view.js`, with `panels/a26-tia.js` (the objects' positions on the line, the playfield, the
    collisions, the RIOT timer) and `panels/a26-audio.js`;
  - `apple2-view.js`, with `panels/apple2-video.js` (the mode, the page, the text and graphics
    memory decoded) and `panels/apple2-speaker.js`;
  - `c64-view.js`, with `panels/c64-vic.js` (the registers decoded, the screen and character
    memory, the sprites, the badline and border state, the beam), `panels/c64-sid.js` and
    `panels/c64-cia.js`.
- The pads map keys to each machine's input (`pad.js`). The Apple II and C64 take typed keys.

## The assembler

- **Undocumented opcodes:** SLO, RLA, SRE, RRA, SAX, LAX, DCP, ISC, ANC, ALR, ARR, SBX, LAS, SHA,
  SHX, SHY, TAS, ANE, LXA, JAM, and NOP with operands, in their documented addressing modes. They
  are behind the plain `6502` CPU, since the NES and C64 programs need them.
- **Targets:**
  - `atari2600` (aliases `a26`, `vcs`): a raw ROM, 2K or 4K, padded, the `.org` at $F000 or $F800;
  - `apple2` (alias `appleii`): a DOS 3.3 binary file with its 4-byte header;
  - `c64` (alias `commodore64`): a PRG with a 2-byte load address, and a `.basic_sys` directive
    that writes the `10 SYS nnnn` BASIC stub at $0801.
- **Examples** in `examples/atari2600`, `examples/apple2` and `examples/c64`, in necroassembler's
  own syntax:
  - 2600: a kernel with playfield, players, sound and the joystick;
  - Apple II: text, lo-res, hi-res, the speaker and the keyboard;
  - C64: text, raster bars on a raster IRQ, sprites, bitmap, a SID tune, the joystick and the
    keyboard.
- The NES examples already exist.
- The playground gets the four targets' starter programs.

## Testing

- **The core**, through `tests/mos6502_vectors.rs`:
  - SingleStepTests `6502` (NMOS) and `nes6502` (2A03): every opcode file, every test's registers,
    RAM and per-cycle bus activity.
  - `tools/vm/fetch-6502-tests.py` fetches the vectors into `target/6502-tests`, and the tests skip
    when they are absent, as the 68000's do.
  - Klaus Dormann's `6502_functional_test` (it ends in a known PC loop) and his decimal test,
    fetched by the same script.
- **Unit tests** for:
  - the interrupt timing (the branch quirk, hijacking, CLI/SEI latency);
  - RDY stalling reads but not writes;
  - RESET;
  - save/restore at every cycle of an instruction.
- **Each chip** gets unit tests from the documented behaviour, for example:
  - the PPU's VBL race;
  - the APU's frame counter steps;
  - the TIA's RESP0 delay;
  - the RIOT's timer underflow;
  - the VIC-II's badline stall pattern (40 cycles plus the 3 BA cycles);
  - sprite DMA cycles;
  - the SID's ADSR rates;
  - the CIA's timer delays.
- **Each machine** gets example tests (`tests/nes_examples.rs`, ...): every example assembles,
  runs a number of frames without an error, and its RAM and frame hash match a recorded value.
- **Snapshot tests** check the seek and step-back harness on each machine.
- **Checking against MAME** on the build box (192.168.173.111), with Lua scripts in `tools/vm/`
  that dump RAM and chip state at chosen cycles:
  - The NES (`nes`) and the 2600 (`a2600`) run our examples in MAME, and their RAM and registers
    are compared frame by frame, with `compare.py`'s report and `--wav` correlation.
  - The Apple II and the C64 can't run in MAME without system ROMs. Their timings come from the
    documents above, and are compared with MAME's source as a reading of the chip, not as a run.
    Every timing not checked by a run is marked "estimate" in a comment and in the README.
- **The full suite** must pass:
  - `cargo test`
  - `sh tools/build-web.sh`
  - `node tools/web/run_tests.mjs`
  - `node tools/editors/test-panel.mjs`
  - `node tools/editors/test-debug.mjs`
  - `node tools/editors/build.mjs --check`

## Order

1. The core, with the vectors and Klaus's tests passing, and the undocumented mnemonics in the
   assembler.
2. NES: the machine, the debugger, the web view and windows, VS Code, the MAME check.
3. Atari 2600, the same way, with its assembler target and examples.
4. Apple II+, the same way.
5. C64, the same way.

Each machine is complete (tests, playground, VS Code) before the next starts.
