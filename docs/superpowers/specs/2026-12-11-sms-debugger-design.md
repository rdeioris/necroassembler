# Master System and Game Gear cycle debugger — design

Date: 2026-12-11. Builds on the Mega Drive debugger (`2026-12-08-genesis-debugger-design.md`) and
its Z80 and sound milestone (`2026-12-10-genesis-z80-sound-design.md`), whose standalone Z80 core,
PSG and shared audio it reuses. The audio follows the PlayStation SPU's design
(`2026-12-08-psx-spu-design.md`): every machine's debugger audio works the same way.

## Goal

The playground's Debug button and the VS Code debugger for the target `sms`: the Sega Master System
(both models), its Japanese FM sound unit, and the Game Gear. It shows what the machine does on
every Z80 T-state: each machine cycle and the device it reaches, each VDP access slot and what it
fetched, a write the VDP lost because it came too soon, the beam, the frame and line interrupts,
the mapper's banks, and the sound chips; it draws the picture border included and plays the sound.
It steps forwards and backwards by a T-state or an instruction and jumps to any cycle.

## Scope

In:

- Three models: the **Master System** (VDP 315-5124, as the Mark III and the Japanese Master
  System), the **Master System II** (315-5246) and the **Game Gear** (315-5378).
- **NTSC and PAL** for both Master Systems; the Game Gear has one timing (NTSC's) everywhere.
- **Japanese and export** regions (the I/O port's nationalisation bits, the Game Gear's region
  bit).
- The Z80 at the master clock / 15 on the console's bus, the **Sega mapper** with its cartridge
  RAM, and plain 32 KB and 48 KB cartridges.
- The **VDP**, slot-exact, with mode 4 and the TMS9918 modes 0-3 (Graphic I, Graphic II, Text,
  Multicolor) on every model, the 224- and 240-line modes where the model has them, sprites, line
  and frame interrupts, the H and V counters, and a pixel-by-pixel renderer.
- The **SN76489 PSG**, moved out of `genesis/` so the Mega Drive and these machines share one,
  with the Game Gear's stereo register.
- The **YM2413 (OPLL)**, chip-exact: the FM sound unit (ports $F0-$F2), with its built-in
  instruments and rhythm mode.
- Two 2-button pads, the Pause button (NMI), the Master System's Reset button, the Game Gear's
  Start button.
- No BIOS: the cartridge runs from $0000 in the state a BIOS leaves (see "Start").
- The playground's windows, the VS Code debugger through a machine description, the MAME and
  BlastEm comparison, the docs.

Out, for later milestones with their own specs:

- The Codemasters and Korean mappers, and other cartridge hardware (EEPROM, the 4 PAK).
- The Light Phaser, the Paddle, the Sports Pad, the 3-D glasses, the keyboard (SC-3000).
- The Game Gear's serial link (ports $01-$05 read and written as registers, nothing connected)
  and its Master System compatibility mode (a cartridge pin, not software).
- A BIOS (Sega's or a stand-in) running before the cartridge.
- The SG-1000 and SC-3000 as machines (their programs run in the legacy modes, which are in).
- Per-channel audio for muting or soloing channels on playback (as for the SPU).

## Legal ground rules

As for the Mega Drive:

- Behaviour comes from public documentation: SMS Power's development documents, Charles
  MacDonald's *Sega Master System VDP documentation* (msvdp.txt) and *Game Gear Hardware Reference*,
  Texas Instruments' TMS9918A data manual (the legacy modes), the SMS Power SN76489 notes, Yamaha's
  YM2413 application manual, the public findings on the YM2413 published from its die (the
  instrument ROM's contents, the envelope and phase details), Sega Retro. It is checked against MAME
  and BlastEm as black boxes.
- No code is taken from other emulators (MAME, BlastEm, Emulicious, Meka, Genesis Plus GX,
  emu2413, Nuked-OPLL, ymfm). The YM2413's sine and exponent tables are generated from the
  documented formulas; its instrument table is written from the published die findings, and the
  comparison checks it against the copy MAME asks for (`ym2413_instruments.bin`, CRC 6f582d01)
  without that file ever being committed.
- No Sega ROMs or third-party test ROMs are used or shipped. The test programs are written for this
  project. MAME's Master System drivers need a BIOS: the comparison gives them a stand-in written
  for this project (`tests/emulator/support/sms_bios.s`), as the Mega Drive's TMSS is.
- BlastEm (GPLv3) stays an outside program in the tools image, never linked.

## Machines and options

`Debugger.load("sms", rom, listing, options)` and the VS Code launch take:

| Option | Values | Default |
|---|---|---|
| `model` | `sms1`, `sms2`, `gg` | from the header, else `sms2` |
| `video` | `ntsc`, `pal` (`gg`: `ntsc` only) | `ntsc` |
| `region` | `export`, `japan` | from the header, else `export` |
| `fm` | `false`, `true` (`gg`: `false` only) | from the header, else `false` |

Each option left out is taken from the header on its own, whatever the others given are, except
that a Game Gear takes `ntsc` and no FM when `video` or `fm` is left out (as built,
`Options::with_overrides`, shared by `Debugger.load`, `necro-vm` and so the VS Code launch:
`model: "gg"` alone on a code 3 header runs without the FM unit; `fm: true` or `video: "pal"`
given with it is still refused). The defaults come from the "TMR SEGA" header's region code (the
high nibble of the header's last byte, $7FFF where necroassembler's `.cartridge_region` writes
it; as built, a header at $3FF0 or $1FF0, where SMS Power's ROM header page says a small ROM may
have it, is read too, $7FF0 first): 3 (SMS Japan) is `sms1` `japan` with FM, as the
Japanese Master System; 4 (SMS export) `sms2` `export`; 5 (GG Japan) `gg` `japan`; 6 and 7 (GG
export, international) `gg` `export`. A ROM without a header is `sms2` `export`. An
option the model can't have (PAL or FM on the Game Gear) is a load error saying so. The options
are in the state JSON and in every snapshot, and the playground's Debug menu offers them.

## Clock

One tick is one Z80 T-state: the master clock (53.693175 MHz NTSC, 53.203424 MHz PAL) divided by
15, 3.579545 or 3.546894 MHz. The VDP counts master clocks exactly, 15 per tick, and steps a pixel
every 10 (342 pixels a line, 228 T-states). The PSG steps every 16 T-states. The YM2413 takes the
Z80's clock and steps one of its 18 operator slots every 4 T-states, a sample every 72. The order
within a tick: the VDP, the sound chips, then the Z80.

A frame is 228 x 262 = 59,736 T-states NTSC and 228 x 313 = 71,364 PAL.

## Structure

```
crates/necro-vm/src/
  chips/
    mod.rs
    sn76489.rs        the PSG, moved from genesis/sound/psg.rs, with the Game Gear's stereo
    ym2413/           the OPLL
      mod.rs            registers, the write path, the instruments and rhythm, the output
      slot.rs           the operator pipeline: phase, envelope, the operator, feedback
      patches.rs        the built-in instrument table
  sms/
    mod.rs            Sms: owns and ticks every component, loads the ROM, the options
    bus.rs            the Z80Bus: the memory map, the mapper, the I/O port decoding
    mapper.rs         the Sega mapper and the cartridge RAM
    io.rs             the pads, Pause, Reset, Start, port $3F's TH/TR, the region, GG ports $00-$06
    vdp/
      mod.rs            registers, status, the control port's latch, the read buffer, interrupts
      counters.rs       the H and V counters per model, height and video, the H latch
      slots.rs          the access slots of a line, per mode, display on and off
      render.rs         the pixel pipeline: mode 4, the legacy modes, sprites, the GG window
    sound.rs          the PSG and the YM2413, the audio control port, the mix
    timing.rs         every timing constant, with its source or ESTIMATE and why
    lanes.rs          the lanes, in display order
    breakpoint.rs     breakpoint strings
    state.rs          the state JSON
    debuggable.rs     Debuggable: spaces, the description
web/panels/
  z80.js              the Z80 window, generalised from md-z80.js (the Mega Drive keeps using it)
  sms-vdp.js          the VDP window
  sms-sound.js        the Sound window: PSG and YM2413
```

`genesis/sound/psg.rs` goes; `genesis/sound` uses `chips::sn76489`. Nothing else in `genesis/`
changes. The Z80 core (`z80/`) is used unchanged; if it needs anything, that is a separate commit
with its own tests, and the 1,604,000 vectors and zexdoc/zexall keep passing.

## Shared changes

- **The line table follows the mapper.** One Z80 address holds different code in different banks,
  so the Master System keys its line table by where the bytes come from: a ROM offset for
  cartridge code (the listing's `offset`, which necroassembler already records), $C000-$DFFF for
  RAM code. The `Line` a session gets gains `offset`, and the listing side has
  `listing_key(line, k)`, the address on the PlayStation and the Mega Drive (their behaviour
  doesn't change) and the ROM offset here. As built, `Debuggable::line_key(key)` stays static: the
  Master System computes each instruction's key itself in its state JSON (the ROM offset it was
  fetched from, or `RAM_KEY | address` for code in RAM) and passes it to the line lookup, and
  `listing_key` keys a listing line by its offset below $C000 and by `RAM_KEY | address` at or
  above. The gutter's breakpoints become `rom:OFFSET` for cartridge lines and `pc:ADDR` for lines
  assembled at $C000 or above (the description's `lineBreakRomBelow`, 49152; see "Breakpoints").
- **The audio rate may differ per run.** The audio log takes a sample every 72 T-states (one
  YM2413 sample, the PSG mixed in), so its rate is the Z80's clock / 72: 49,716 Hz NTSC, 49,262 Hz
  PAL. The description gives the NTSC rate; the state gains `audiorate`, and the shared
  `web/audio.js` plays and saves at the state's rate when there is one. The PlayStation and the
  Mega Drive don't set it and don't change.
- **The Z80 window** becomes `web/panels/z80.js`, told by its view which state path holds the Z80
  (`z80` on the Mega Drive, `cpu` here) and which memory space to disassemble from (`z80`, `cpu`);
  the Mega Drive's window looks and works as now.
- **The PSG** moves to `chips/sn76489.rs` with its tests; the Mega Drive's state, lanes, audio and
  frames stay identical (its tests and examples' hashes pin that). As built, its snapshots don't:
  the PSG's save also writes the Game Gear's `stereo` register and the left and right sums, so a
  Mega Drive snapshot's bytes and `state_hash` differ from before the move while what it runs,
  plays and draws doesn't.
- **The pad** table in `web/pad.js` gains the Master System's (Up, Down, Left, Right, 1, 2, Pause,
  Reset) and the Game Gear's (the same with Start for Pause, no Reset), with pad 2 on the
  keyboard's second mapping and a second gamepad. As built, Reset is the first Master System's
  only: `sms2` has a table of its own without it, and the `pad` lane tells Reset on `sms1` only.

## The Z80 on the console's bus

The Z80 core runs as on the Mega Drive, through `sms/bus.rs`'s `Z80Bus`. The Master System has no
wait states: every access answers `Ready`. BUSREQ is never asserted. `int_ack` is $FF (the bus is
pulled up): mode 1 is the norm, modes 0 and 2 do what the Z80 does with $FF.

### Memory map

- **$0000-$03FF** the cartridge's first 1 KB, always ROM bank 0.
- **$0400-$3FFF** slot 0, the bank in $FFFD.
- **$4000-$7FFF** slot 1, the bank in $FFFE.
- **$8000-$BFFF** slot 2, the bank in $FFFF, or the cartridge RAM's bank ($FFFC bit 2) when $FFFC
  bit 3 is set.
- **$C000-$DFFF** the 8 KB RAM, mirrored at **$E000-$FFFF**.
- **$FFFC-$FFFF** the mapper's registers: a write goes to the register and to the RAM under it; a
  read gives the RAM.

The Sega mapper: banks are taken modulo the ROM's size in 16 KB banks (a ROM's size is rounded up
to a power of two, as a cartridge's address lines decode it); $FFFC bit 4 maps the cartridge RAM
over $C000-$FFFF; bit 7 lets writes reach the ROM area, where they do nothing (no flash). The
cartridge RAM is 32 KB, present when the program uses it (it is always there; it is shown in the
memory window and saved in snapshots once written). A ROM of 48 KB or less has no mapper: the
registers are ignored and $0000-$BFFF is the ROM as it is.

Port $3E (memory control) is decoded, every bit active low (SMS Power's Port3E page): bit 7 the
expansion slot, 6 the cartridge, 5 the card slot, 4 the RAM, 3 the BIOS, 2 the I/O chip (the pads
read $FF when it is off). The Game Gear ignores port $3E. Reading a disabled device gives $FF and
is an `unmapped` access. The start value is the one a BIOS leaves when it starts the cartridge.

### I/O ports

The Master System decodes A7, A6 and A0 only:

| Ports | Read | Write |
|---|---|---|
| $00-$3F even | $FF (`unmapped`) | $3E memory control |
| $00-$3F odd | $FF (`unmapped`) | $3F I/O control: TH and TR as inputs or outputs, their levels |
| $40-$7F even | V counter | PSG |
| $40-$7F odd | H counter (latched) | PSG |
| $80-$BF even | VDP data | VDP data |
| $80-$BF odd | VDP status | VDP control |
| $C0-$FF even | I/O port A ($DC): pad 1, pad 2's Up and Down | nothing |
| $C0-$FF odd | I/O port B ($DD): pad 2, Reset (SMS1), TH and TR read back | nothing |

With the FM unit on, ports $F0 (address) and $F1 (data) are the YM2413's (write only) and $F2 is
the audio control register: bits 1-0 choose the PSG, the FM or both, and a read returns them
(the detection programs use) — on the Japanese Master System these three take priority over the
$C0-$FF decoding, and $F2's read-back is exactly what the detection relies on, so the tests pin it
against MAME's `smsj`. $F2 answers with the I/O chip disabled (the detection disables it). Without
the unit (as built) $F2 is never an `unmapped` read: an export console reads %10 in bits 1-0 (SMS
Power's Audio Control Port page) over the pads' $DC, a Japanese one port A ($DC), and either gives
$FF with the I/O chip disabled, so the detection finds no unit without stopping.

The Game Gear adds, below $40 (where it decodes fully): $00 (Start, inverted, in bit 7; the region
in bit 6; NTSC in bit 5), $01-$05 (the serial port's registers, read back, nothing connected) and
$06 (the PSG's stereo register). Port $3E and the Reset button are not there.

Port $3F: on an export console TH and TR, set as outputs, read back at port $DD bits 7 and 6 what
was written; on a Japanese console TH reads 0 when it is an output (SMS Power's PeripheralPorts
page; the Mark III has no TH line), while TR reads back on every console — the nationalisation
check every export program does. A change of TH from output-low to high latches the H counter, as a light
gun does.

### Interrupts

The VDP's INT (frame and line interrupts, see "The VDP") is level-sensitive and stays asserted
until the status port is read (frame) or register 0/1's enable is cleared. The Pause button pulls
NMI: the Z80 takes it on the press's edge, at $0066. The Game Gear has no NMI source.

### Start

No BIOS runs; the cartridge starts at $0000 with what the stand-in BIOS (`sms_bios.s`, which MAME
runs in the comparison) leaves: the Z80 reset (PC 0, IM 0, interrupts disabled, SP $DFF0 as the
BIOS's last stack), the mapper at 0/1/2 with $FFFC 0, port $3E enabling the cartridge, RAM and I/O
chip, port $3F all inputs, the VDP's registers as that BIOS sets them, RAM cleared. The spec's
tests check the two starts are the same state by comparing a run of `sms_bios.s` then the program
in MAME with our start.

## The VDP

- **Memories.** 16 KB VRAM; CRAM: 32 colours of 6 bits (Master System) or 32 of 12 bits, 64 bytes
  (Game Gear).
- **Control port.** The two-byte command latch (the first byte is held, the second completes it;
  reading the status or the data port clears the latch), the 14-bit address and the 2-bit code:
  0 VRAM read (fills the read buffer at once and increments), 1 VRAM write, 2 register write,
  3 CRAM write. On the Game Gear a CRAM write to an even address only latches the byte, the odd one
  writes both.
- **Data port.** Reads give the buffer and refill it; writes go to VRAM or CRAM and also load the
  buffer; the address increments and wraps at 16 KB.
- **Status.** Frame interrupt pending, sprite overflow, sprite collision; the low five bits as
  each model gives them (the fifth sprite's number in the legacy modes); a read clears the flags
  and the latch.
- **Registers.** 0-10, decoded: mode bits M1-M4, the 224- and 240-line modes (SMS II and Game Gear
  only), the line interrupt's enable and counter (10), the frame interrupt's enable, the early
  clock shift, the left column blank, the scroll locks, display enable, sprite size and zoom, the
  name, colour, pattern, sprite attribute and sprite pattern table addresses, the backdrop, the
  scroll registers (latched at the documented points of the line).
- **Model differences.** The 315-5124 has no 224/240-line modes, uses register 2 bit 0 as a mask
  on the name table address, and zooms only the first four sprites of a line. The legacy modes'
  palette is each model's fixed one. The Game Gear shows 160 x 144 of the 256 x 192 picture
  (columns 48-207, lines 24-167) and its CRAM is 12-bit. Each difference has a test.
- **Counters.** The V counter's sequence for every height and video (NTSC 192: $00-$DA then
  $D5-$FF, and so on, from msvdp.txt), the H counter (the 9-bit pixel counter's top 8 bits, $00-$93
  then $E9-$FF), and the H latch.
- **Access slots.** For each line, display on and off, mode 4 and the legacy modes: which pixel
  slots fetch the name table, the patterns and the sprites, which refresh, and which are free for
  the CPU. A data-port access takes the next free slot; one that comes before the previous was
  served is lost the way the hardware loses it (the written byte doesn't reach VRAM, a read gets
  stale data), and the `vdplost` breakpoint stops there. The table comes from the documentation
  where it says, and is otherwise an ESTIMATE in `timing.rs` with the reference that was followed;
  BlastEm (which times its Master System VDP by slots) is checked, MAME (which doesn't) is not.
- **Interrupts.** The line counter: loaded from register 10 on every line outside the active
  display, decremented on each active line and the one after, raising the line interrupt when it
  underflows. The frame interrupt: at the line after the active display. Both raised at their
  documented pixel, ESTIMATE where the documentation doesn't say. As built, the line counter counts
  as the line starts, with the V counter's step (`LINE_COUNTER_PIXEL`), settled by MAME and BlastEm
  agreeing (Task 26); the frame interrupt's pixel stays an ESTIMATE, as they disagree.
- **Drawing.** A pixel at a time, from the VDP's state when the pixel is drawn and the data its
  slots fetched: mid-line CRAM writes show where they land, a scroll register written mid-line
  takes effect where the hardware latches it.
  - Mode 4: the background with horizontal and vertical scroll, the scroll locks, the per-tile
    priority and flips, the left column blank; sprites (8 or 16 high, zoom, 8 per line with the
    overflow flag, collision, the $D0 terminator in 192-line mode, the early clock shift).
  - Modes 0-3: Graphic I, Graphic II, Text, Multicolor, with the TMS sprites (4 per line, the
    fifth sprite flag and number, early clock, magnify).
  - The border in the backdrop colour, blanking dark, display off.
- **Frame buffer.** Every pixel position of every line, 342 x 313 at most, 2 bytes each (the
  colour, and whether it is border, blank or active), in a `PagedMem` served as the space `frame`,
  so the borders' raster effects and the beam are visible. The Display tab crops to the active
  area or shows it all.

## The PSG

`chips/sn76489.rs` is the Mega Drive's PSG, moved: the 16-bit noise register with Sega's taps, the
2 dB volume table, the latch and data bytes. It gains the Game Gear's stereo register (port $06:
each channel to the left, the right, both or neither), which the Mega Drive leaves at all on. On
the Master System it is in the VDP chip and written through ports $40-$7F.

## The YM2413

`chips/ym2413/`, chip-exact like the YM2612:

- **Registers**: the user instrument ($00-$07), rhythm mode and its keys ($0E), the test register
  ($0F, its bits that change the output as documented), and for nine channels F-number low
  ($10-$18), F-number high, block, key and sustain ($20-$28), instrument and volume ($30-$38).
  Writes are an address write to $F0 and a data write to $F1; the timing between writes the
  manual asks for is not enforced (the chip latches anyway), but a write that comes too soon is
  shown on the FM lane.
- **Instruments**: the 15 built-in ones and the rhythm sounds from `patches.rs`, plus the user
  instrument.
- **Slots**: 18 operator slots in the chip's order, one every 4 T-states: phase (F-number, block,
  multiple, vibrato), envelope (attack, decay, sustain, release, the sustain flag, damping at key
  on, key scale rate and level, the envelope clock), the modulator's feedback, the carrier, the
  half-wave rectification, tremolo; rhythm mode's bass drum, snare, tom, cymbal and hi-hat with
  their shared phase and noise.
- **Output**: the 9-bit DAC multiplexing the channels in time, as the chip does, rhythm channels
  counted twice, averaged over the 72-T-state sample.

The mix: at each 72-T-state sample the PSG's average and the YM2413's output, as `$F2` selects,
scaled by the relative levels MAME and BlastEm use where they agree (an ESTIMATE otherwise), into a
16-bit stereo sample; the Game Gear's PSG is panned by port $06.

## Lanes

| Lane | Shows |
|---|---|
| `Z80` | one run per instruction (the disassembly, with the bank it came from), points for INT and NMI taken |
| `bus` | each machine cycle: fetch, read, write, in, out, with the address or port, the value and the device (ROM bank N, RAM, cartridge RAM, VDP, PSG, FM, I/O) |
| `IRQ` | INT raised and cleared (frame, line), NMI (Pause) |
| `VDP` | port accesses and register writes, decoded ("reg 1 = E2h: display on, frame int on, 8x16 sprites") |
| `slots` | each access slot and what it did; lost accesses marked |
| `line` | active display, borders, blanking, with the line number and the line counter |
| `mapper` | bank register writes, decoded ("slot 2 = bank 5", "cartridge RAM bank 0 at $8000") |
| `PSG` | writes, decoded, as on the Mega Drive |
| `FM` | YM2413 writes decoded ("ch3 instrument 4 (flute) volume 2", the application manual's numbering), key on and off points, rhythm hits |
| `Audio` | the waveform from the audio log |
| `pad` | buttons changing, Pause, Reset, Start, port $3F changes, reads |

`Lane::Mapper` and `Lane::Fm` are new; the others are shared.

## Breakpoints

Strings, as on the other machines:

- `pc:0038` (any bank), `rom:01A2C0` (the instruction at that ROM offset; the gutter's breakpoints
  for cartridge lines, `pc:` for lines at $C000 and above), `read:C000-C0FF`, `write:C000-C0FF`,
  `in:BE` / `in:7E-7F`, `out:BF`.
- `int` (the Z80 takes INT), `nmi`, `vdpint:frame`, `vdpint:line` (raised).
- `vdpreg:01`, `vdplost` (offered, on by default), `mapper` / `mapper:2` (a slot's bank written) /
  `mapper:ctl` (the control register, as built).
- `fmkey` / `fmkey:N` (channel 1-9, or `fmkey:BD` and the other rhythm sounds).
- `unmapped` (on by default): an `unmapped` access as defined above.
- `return:SP` (Step Out) and `step` (one-shot, for stepping), in the Mega Drive's forms.

## State JSON

`machine: "sms"`, `options` (model, video, region, fm), `frame`, `scanline`, `pixel`, `audiorate`;
`cpu`: the Z80 core's state (as the Mega Drive's `z80`) with `retired` and the bank each of `pc`'s
instruction came from; `mapper` (control, the three slots, cartridge RAM mapping), `memctl` ($3E),
`ioctl` ($3F); `vdp`: registers decoded, the latch, the address and code, the read buffer, status,
the counters and the H latch, the line counter, the INT line, the slot in progress; `sound`: `psg`
(as the Mega Drive's, with `stereo`), `fm` (on, `regs`, `addr`, rhythm, nine channels with
instrument (name), volume, F-number, block, note and Hz, key, sustain, and two operators with phase
and level), `control` ($F2); `pad` (both pads, Pause, Reset, Start).

## Snapshots

The memories that change: RAM, cartridge RAM, VRAM, CRAM, the frame buffer. The ROM is not in
`memories()`. The Z80 (mid-instruction), the VDP (latch, buffer, counters, slot position, the
sprite buffers of the line being drawn), the PSG and the YM2413 (every slot's phase and envelope,
the pipeline position, the noise, the output accumulator) are saved and restored, so a replay gives
the same state and the same audio log. A snapshot every 100,000 T-states; the events window
(500,000) and the search budget as the other machines', tuned if a frame replays too slowly.

## WASM API

- `Debugger.load("sms", rom, listing, { model, video, region, fm })`; an impossible combination is
  an error.
- `memory(addr, len, space)`: `cpu` (the Z80's 64 KB without side effects: ports read nothing, the
  mapper registers read the RAM), `rom` (by offset), `ram`, `cartram`, `vram`, `cram`, `frame`.
- `lanes`, `spaces`, `describe("sms")`, `input` (pad 1, pad 2, the console's buttons) as for the
  other machines.

## Playground

- The Debug button is enabled for `sms`; the Debug menu has the options, defaulting from the header.
- **Z80** window (`z80.js`, shared): registers, flags, the alternate set, I, R, IM, IFF1/2, the INT
  and NMI lines, the disassembly around the PC with the bank shown, `pc` breakpoints by click.
- **VDP** window (`sms-vdp.js`): tabs Display (the whole frame with borders, or cropped; the Game
  Gear's window outlined; the beam), Name table (with the scroll window outlined), Sprites (outlined,
  in table order, the line's eight marked), Tiles (VRAM with a chosen palette), CRAM; in a legacy
  mode, the pattern, colour and name tables of that mode. Hovering shows the pixel, tile, palette and
  priority. Under the picture: the registers decoded, the latch, the counters, the line counter,
  the slot in progress.
- **Sound** window (`sms-sound.js`): the PSG's tones and noise (period, Hz, volume bar, the Game
  Gear's pan), and with FM on the YM2413's nine channels (or six and the rhythm sounds): instrument,
  note and Hz, volume, key and sustain, each operator's phase and level; the user instrument
  decoded; silent channels dimmed; ▶, ▶|, selection playback, loop, ■ and WAV through the shared
  audio.
- **Memory**, **registers**, **find**, **timeline**, **pad** windows: the shared ones, with the
  spaces above.

## VS Code

`Sms` gets a `DESCRIPTION`: status (cycle, frame, line), frames (`cpu.retired`, `cpu.instr`),
scopes (Z80, Mapper, VDP, PSG, YM2413, Pad, Status), the breakpoint list, `step`
`{"call":"^(CALL|RST)","returnAt":"cpu.retired.after","return":"^(RET|RETI|RETN)","returnStack":"cpu.sp"}`,
`memory: "cpu"`, `endian: "little"`, `chunk` a frame (59,736), the views (`vdp`, `z80`, `sound`,
`pad`, `timeline`), the VDP view's memories, and `audio` (72 cycles, 49,716 Hz). The launch
configuration takes the options above. The Machine panel mounts the same windows.

## Testing

1. **By hand.** Unit tests from the documentation, so a failure points at one rule: the mapper
   (slots, the fixed first 1 KB, cartridge RAM, sizes and wrapping, no mapper under 48 KB), port
   decoding per model, $3E and $3F with the region read-back, the H latch; the VDP's latch, buffer,
   status clearing, each counter sequence, interrupts' lines and pixels, the slot tables and a lost
   write, each renderer feature per model; the PSG's stereo; the YM2413's phase increment for an
   F-number and block, each envelope phase, an instrument's output, rhythm, the instrument table.
2. **The Z80 core** keeps its vectors and exercisers; nothing in it changes unless a separate
   commit says why.
3. **Test programs** in `tests/vm/sms/*.s`, each writing pass and fail bytes to RAM that a Rust
   test reads: `mapper.s`, `ports.s` (per model and region), `vdp_ports.s`, `vdp_counters.s`
   (NTSC and PAL, every height), `vdp_int.s` (frame and line interrupt timing measured with the
   counters), `vdp_access.s` (writes at each spacing in active display and blanking: which land),
   `vdp_render.s` (known scenes), `vdp_legacy.s`, `pad.s`, `pause.s`, `fm.s` (detection through
   $F2, instruments, rhythm), `gg.s` (ports $00-$06, the CRAM latch, the window).
4. **MAME and BlastEm.** `tools/vm/compare.py --target sms [--model --video --region --fm]` on the
   build box: MAME's `sms1`, `sms`, `sms1pal`, `smspal`, `smsj` (FM), `gamegear` and `gamegeaj`
   drivers with the stand-in BIOS, a Lua script dumping RAM, VRAM and CRAM after N frames and the
   trace; BlastEm 1.0 with `-m sms` / `-m gg` where its debugger allows. Compared: the instruction
   trace (loops folded), the memories, the picture (`--picture`, MAME's snapshot against the frame
   buffer's active area), and `--wav` (MAME's `-wavwrite` correlated with the audio log, as a
   report). `KNOWN_MAME_DIFFERENCES` and one for BlastEm excuse known emulator errors, with the
   reference that decides each. Where they disagree on VDP timing, BlastEm is trusted and the
   disagreement is recorded. The stand-in BIOS's start state is compared with ours. As built:
   `python3 tools/vm/compare.py --target sms --necro target/release/necro --vm
   target/release/necro-vm [--model sms1|sms2|gg] [--video ntsc|pal] [--region export|japan]
   [--fm|--no-fm] [--frames N] [--picture] [--wav] [--keep DIR] [--no-blastem] PROGRAM.s` in the
   tools image, the options left out from the ROM's header; MAME's `smsj` gets necro-vm's own
   instrument table (`necro-vm --dump-opll-patches`), as the real file isn't available; BlastEm
   runs NTSC only, for the trace and RAM, with no inputs; `necro-vm --input F:N:BITS` presses the
   buttons MAME's script presses.
5. **Examples.** Every `examples/sms/*.s` runs 60 frames (3 in the plan) with no stop, on the
   machine its header names and as long on every other model and on PAL, its frame buffer's and
   audio log's hashes pinned (as built); a Game Gear cartridge runs only on `gg`, and `fm.s`, whose
   detection reads $F2, only on the Master Systems; new `examples/sms/fm.s` (a tune on the YM2413 with rhythm) and
   `examples/sms/gamegear.s` (the window, 12-bit colours, stereo). Each is compared with MAME.
6. **Snapshots.** `tests/sms_snapshots.rs` with the generic harness: a seek equals a forward run,
   stepping back over a frame matches the forward run, and a sound example replays to the same
   audio log; one case per model and for PAL.
7. **The Mega Drive** keeps every test and hash after the PSG moves.
8. **Web and VS Code.** `tools/web/run_tests.mjs`: load an example, run to a breakpoint, step back,
   check `state()` and `events()`, decode a name table and the tiles in `sms-vdp.js`, play the audio
   at the state's rate, replay a pad press; the Z80 window works on both machines; the VS Code
   adapter's tests run `describe("sms")`.

Done means `cargo test --workspace`, the release Z80 vectors and exercisers, `node
tools/web/run_tests.mjs`, the VS Code adapter's tests, and `compare.py --target sms` on every test
program and example on the build box pass, with differences only where the known lists say why.

## Documentation

As built, these are in `docs/reference/sms.md` ("The machine in the debugger", "Estimates",
"Checking against MAME and BlastEm", "The debugger's windows and breakpoints"). The YM2413's
instrument table is unverified there: its CRC (CD808AE9) differs from MAME's file's (6F582D01).

- `docs/reference/sms.md` (through `tools/docs/data` and `node tools/docs/build.mjs`): the YM2413's
  registers and instruments, port $F2, the Game Gear's ports, the VDP's counters and timing, what
  the debugger emulates and its estimates.
- The README's Debugger section and the playground's text gain the Master System and Game Gear.
- `timing.rs` lists every ESTIMATE with its reason, as on the Mega Drive.
