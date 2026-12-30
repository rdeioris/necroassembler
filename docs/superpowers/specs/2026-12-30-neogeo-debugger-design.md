# Neo Geo target and cycle debugger — design

Date: 2026-12-30. Builds on the Mega Drive debugger (`2026-12-08-genesis-debugger-design.md`), its
Z80 and sound milestone (`2026-12-10-genesis-z80-sound-design.md`), the Master System's banked line
table (`2026-12-11-sms-debugger-design.md`) and the shared 68000 the Amiga's debugger brought. The
audio follows the PlayStation SPU's design (`2026-12-08-psx-spu-design.md`). It builds the
assembler half of `2026-12-10-genesis-z80-source-design.md`.

## Goal

necroassembler gets a target, `neogeo`, that builds a whole cartridge from one source, and the
playground's Debug button, the CLI's `necro-vm` and the VS Code debugger run it: the home console
(AES) and the arcade board (MVS). The debugger shows what the machine does on every 68000 clock:
each bus cycle and its waits, the video chip building sprite lines two lines ahead, a VRAM access
made too soon, the sprites a line dropped, the interrupts, the Z80 and its banks, the commands
between the two CPUs, and the YM2610; it draws the picture and plays the sound. It steps forwards
and backwards by a clock or an instruction and jumps to any cycle.

## Scope

In:

- Two models: the **AES** and a one-slot **MVS**, NTSC, in the Japanese, US and European regions.
- The **68000** at 12 MHz (`crate::m68k`), the cartridge's P ROM up to 2 MB, and the simple P2
  banking of 1 MB banks.
- The **video chips** (LSPC and its partners), slot by slot: sprites with shrinking and chains, the
  96-sprite limit, the fix layer, auto-animation, both palette banks, shadow, the raster counter and
  the timer interrupt.
- The **Z80** at 4 MHz (`crate::z80`) with its four ROM windows, the command latch, NMI and reply.
- The **YM2610**: 4 FM channels, 3 SSG channels with noise and envelope, 6 ADPCM-A channels, 1
  ADPCM-B channel, both timers.
- The system latch, the pads, the memory card; on the MVS the coins, DIP switches, backup RAM,
  the clock chip and the watchdog.
- **Our own system ROM**, fix font, sound ROM and shrink table, and the real ones as an option.
- The assembler: the target, one section per ROM, `.neo` output, split files, sprite and fix tile
  conversion, ADPCM encoding, and `.z80 "file"` for this target and the Mega Drive.

Out:

- The Neo Geo CD.
- Encrypted cartridges, and boards with special chips (NEO-CMC fix banking, NEO-SMA, PVC, the link
  cable's).
- PAL consoles, multi-slot MVS cabinets, the mahjong controller, the Hyper Neo Geo 64.
- The Z80 file's Source window and VS Code's second thread: they stay in
  `2026-12-10-genesis-z80-source-design.md`. Until then Z80 code is debugged from its disassembly.
- The YM2610B's two more FM channels.

## Legal ground rules

- Behaviour comes from public documentation: SNK's *Neo-Geo Hardware Specification* (1989-91), the Neo Geo
  Development Wiki, Yamaha's OPN-family
  manuals, published ADPCM descriptions, and conversion tools' accounts of the `.neo` format. It
  is checked against MAME, and Geolith if it proves usable, as black boxes. ngdevkit's replacement
  system ROM (LGPL) is not copied or read.
- No code is taken from other emulators.
- No commercial ROM or firmware is used, committed or fetched. The system ROM, fix font, sound ROM
  and shrink table the debugger starts with are written for this project.
- A timing or level that no document gives is an ESTIMATE in `timing.rs`, with its reason.
- **The security code.** SNK's own system ROM only starts a cartridge whose header points ($182) at a
  piece of code identical to its internal copy. That code is SNK's, so necroassembler doesn't ship
  it: our system ROM doesn't ask for it, and `.cartridge_security "file"` puts the user's own copy
  in place for real hardware. The reference says so.

## Machines and options

`Debugger.load("neogeo", rom, listing, options)`, `necro-vm --target neogeo` and the VS Code launch
take a `.neo` file and:

| Option | Values | Default |
|---|---|---|
| `model` | `aes`, `mvs` | `aes` |
| `region` | `japan`, `us`, `europe` | `us` |
| `dips` | the MVS's eight switches, a byte | all off |
| `roms` | real ROMs: `system` (the chosen model's), `sm1`, `sfix`, `lo` | none |

`dips` with `aes` is a load error. A real system ROM replaces ours for its model; each other file
replaces ours on its own. The playground looks for them in `web/roms/neogeo/` (`aes.rom`, `mvs.rom`, `sound.rom`, `fix.rom`, `shrink.rom`), which is never committed, as
it does for the Apple II and the C64. The options are in the state JSON and every snapshot.

## Clock

One tick is one 68000 clock, two master clocks (mclk): 12 MHz on the MVS (24 MHz), 12.0839145 MHz on
the AES (24.167829 MHz). Everything derives from mclk:

| Part | Clock | Per tick |
|---|---|---|
| Pixel | mclk / 4 | one every 2 ticks |
| Line | 1536 mclk, 384 pixels | 768 ticks |
| Frame | 264 lines | 202,752 ticks |
| Z80 | mclk / 6 | a T-state every 3 ticks |
| YM2610 | mclk / 3 | a sample every 216 ticks |

So a frame is 59.1856 Hz on the MVS and 59.599 Hz on the AES (the wiki's Framerate page). Within a
tick the order is: the video, the YM2610, the Z80, then the 68000.

## Structure

```
crates/necro-vm/src/
  chips/
    opn/              the FM core the YM2612 and the YM2610 share, moved from genesis/sound/ym
      mod.rs            the slot pipeline, keys, frequencies, timers, busy
      slot.rs           the operator: phase, envelope, feedback, SSG-EG
      lfo.rs  tables.rs
    ssg.rs            the SSG: three tones, noise, envelope
    adpcm_a.rs        the six ADPCM-A channels
    adpcm_b.rs        the ADPCM-B channel (Delta-T)
  neogeo/
    mod.rs            NeoGeo: owns and ticks every component, the options
    cart.rs           the .neo file, its ROM areas, P2's banks
    bus.rs            the 68000's CpuBus: the memory map and its waits
    latch.rs          the system latch ($3A0001-$3A001F)
    io.rs             pads, coins, DIPs, backup RAM, the clock chip, the watchdog
    card.rs           the memory card
    lspc/
      mod.rs            the registers, VRAM access, the interrupts, the timer
      slots.rs          a line's VRAM slots
      sprites.rs        parsing a line's sprites, the active lists, the line buffers
      render.rs         shrinking, the fix layer, palettes, the pixel
    z80bus.rs         the Z80Bus: the windows, the ports, the latches, NMI
    ym2610.rs         the YM2610: the shared FM, SSG and ADPCM, its registers, the mix
    system/           our system ROM, fix font, sound ROM (built) and the shrink table
    timing.rs         every timing constant, with its source or ESTIMATE and why
    lanes.rs  breakpoint.rs  state.rs  debuggable.rs
crates/necroassembler/src/
  platform/neogeo.rs  the target
  adpcm.rs            the ADPCM-A and ADPCM-B encoders, the WAV reader
tests/emulator/support/
  neogeo_system.s  neogeo_sound.s   the sources of system/'s ROMs
web/panels/
  neogeo-lspc.js  neogeo-sound.js  neogeo-system.js
```

## Shared changes

Each lands as its own commit, with the machines that use the code pinned first (state JSON, audio
log and frame hashes, snapshot bytes).

- **The FM core.** `genesis/sound/ym` moves to `chips/opn`. It is tied to the Mega Drive by four
  constants only (the busy length, the power-on pans, the DAC ladder's two), which become the
  owner's. The YM2612 keeps its DAC (`dac.rs`) in `genesis/`; the YM2610 has an external DAC and
  no ladder. The two chips differ in the channels fitted, the clock per slot (the YM2612's slot is 6
  Mega Drive ticks, the YM2610's 9 ticks here), and registers $2A-$2B. The Mega Drive's audio, state
  and snapshots stay identical.
- **The 68000's wait causes.** `causes.rs` gains `P ROM`, `P2 ROM` and `memory card`, after the
  last one there (the order is the snapshot format).
- **The line table** uses the Master System's `listing_key`: a P ROM line is keyed by its offset, so
  code in different P2 banks stays apart; code assembled for RAM is keyed by address. The gutter
  sets `rom:OFFSET` or `pc:ADDR` accordingly.
- **The Z80 window** (`web/panels/z80.js`) is used as it is, with this machine's paths.
- **The listing's CPU.** Entries gain `cpu`, as the Z80 source design has it; the debuggers' line
  tables skip the entries that aren't the main CPU's.

## The assembler

### The target

`necro -t neogeo -o game.neo game.s`; also named `aes`, `mvs`, `ng`. The CPU is the 68000. The
hardware registers and the system ROM's documented calls and variables are predefined symbols, by
the wiki's names (`REG_VRAMADDR`, `REG_LSPCMODE`, `BIOS_SYSTEM_INT1`, `BIOS_USER_REQUEST`, ...).

### A section per ROM

| Directive | ROM | Labels count from |
|---|---|---|
| `.prom` (the start) | P, the 68000's program | $000000; past 1 MB, see below |
| `.srom` | S, the fix tiles | 0 |
| `.mrom` | M, the Z80's program | 0 |
| `.vrom` | V, the ADPCM samples | 0 |
| `.crom` | C, the sprite tiles | 0 |

Each switches to its ROM and goes on where that ROM stopped, so the parts can be mixed freely in the
source. Labels are visible everywhere. In S, V and C a label is a byte offset: `label / 32` is a fix
tile's number, `label / 128` a sprite tile's, `label >> 8` an ADPCM address.

The first 1 MB of P is at $000000. `.prom 1`, `.prom 2`, ... open the 1 MB banks seen at $200000, one
at a time. A plain 2 MB cartridge is `.prom` and `.prom 1`.

Any directive that emits bytes works in every section; an instruction outside P is an error.

### The header

- `.cartridge user[, player_start[, demo_end[, coin_sound]]]` at $100 writes the header: "NEO-GEO",
  the size (filled in at the end), and the four jumps; an entry left out jumps to an `rts` in the
  header.
- `.cartridge_ngh`, `.cartridge_eyecatcher`, `.cartridge_backup label, size`,
  `.cartridge_dips_jp`, `_us`, `_eu` and `.cartridge_security` fill in the rest.
- `.cartridge_name`, `_maker`, `_year`, `_genre`, `_screenshot` are the `.neo` file's fields.

The vector table is the program's, as on the Mega Drive.

### Data

- `.tiles "image"` in `.crom`: 16x16 tiles, left to right and top to bottom, in the sprite format.
- `.tiles "image"` in `.srom`: 8x8 tiles in the fix format. Anywhere else it is an error.
- `.adpcm_a "file.wav"` and `.adpcm_b "file.wav"` in `.vrom`: a mono 16-bit WAV, encoded. Each
  sample starts on a 256-byte boundary and is padded to one; an ADPCM-A sample that would cross a
  1 MB page moves to the next. ADPCM-A plays at 18.5 kHz only, so a WAV at another rate is a warning
  naming both rates. ADPCM-B takes any rate up to 55.5 kHz.
- `.z80 "file"[, address]` in `.mrom`: assembles the file with the Z80 back end at the current place in
  M, for the Z80 address given, or the M offset when that is below $F800 and none is given. On the
  Mega Drive the directive is as its own spec has it. Its shared part (the CPU switch, one symbol
  table, the errors' lines, the listing's `cpu`) is built here.

### Output

The output is the `.neo` file: a 4 KB header, then P (byte-swapped, as ROM dumps are), S, M, V1, V2
and C (C1 and C2 byte by byte). V2 is empty: ADPCM-A and
ADPCM-B share V1, as on later cartridges. ROMs are padded to the sizes boards use. A program without
S tiles gets our fix font in S, so text works with no assets.

`--split DIR` also writes `p1.bin`, `p2.bin` (when there are banks), `s1.bin`, `m1.bin`, `v1.bin`,
`c1.bin` and `c2.bin`, each byte-ordered as MAME's software list loads it. The `Platform` trait gains
`split(&[u8]) -> Vec<(String, Vec<u8>)>`, empty by default; the option is an error on targets
without it.

## The 68000's bus

| Addresses | What | Waits |
|---|---|---|
| $000000-$0FFFFF | P ROM (its first 128 bytes, the vectors, from the system ROM or the cartridge) | 0-1 |
| $100000-$10FFFF | work RAM, 64 KB, mirrored to $1FFFFF | 0 |
| $200000-$2FFFFF | P ROM's bank; a write selects it | 0-3 |
| $300000-$3FFFFF | registers | 0 |
| $400000-$7FFFFF | palette RAM, 8 KB of the selected bank, mirrored | 0 |
| $800000-$BFFFFF | memory card | 2 |
| $C00000-$CFFFFF | system ROM, 128 KB, mirrored | 0 |
| $D00000-$DFFFFF | backup RAM, 64 KB, MVS only | 0 |

The cartridge board sets the P ROM's waits. We take 0 for P1 and 1 for P2 (ESTIMATE, checked against
MAME), and `timing.rs` says why. An access to nothing reads the open bus and is an `unmapped` access.
A write to palette RAM during the active display shows as snow on the hardware; the debugger draws the
picture without it and marks the write on the `video` lane.

### Registers

Inputs are active low. SNK's specification names the input and sound registers byte access.

| Address | Read | Write |
|---|---|---|
| $300000 | pad 1: D C B A right left down up, bits 7-0 | - |
| $300001 | the MVS's DIP switches | kicks the watchdog |
| $300081 | MVS: test button (7), slot type (6) | - |
| $320000 | the Z80's reply | the command for the Z80 |
| $320001 | clock data (7) and pulse (6), slots (5), coins 4 and 3, service (2), coins 2 and 1 | - |
| $340000 | pad 2 | - |
| $380000 | 7 the MVS, 6 card protected, 5-4 card inserted (00), 3-0 select and start of pads 2 and 1 | - |
| $380001-$380041 odd | - | pad outputs, card bank, slot, the LEDs |
| $380051 | - | clock chip: strobe (2), clock (1), data (0) |
| $380061-$3800E7 odd | - | coin counters and lockouts |
| $3A0001-$3A001F odd | - | the system latch: the address chooses the switch, the data is ignored |
| $3C0000-$3C000E | VRAM address, data, modulo; $3C0006 the mode | the same, the timer, `REG_IRQACK`, `REG_TIMERSTOP` |

The latch's pairs: normal picture or shadow, system or cartridge vectors, the card's two locks and its
register, the board's or the cartridge's S and M ROMs, backup RAM locked or not, palette bank 0 ($3A000F) or
1 ($3A001F). SNK's specification and the wiki's register page agree on the palette's; the wiki's definitions
file has them reversed.

`$3C0006` differs by direction. Read: the raster counter (bits 15-7), the video standard (3), the
auto-animation counter (2-0). Written: the auto-animation speed (15-8), the timer's bits (7-4), auto-animation
off (3). The raster counter goes $0F8-$0FF through the vertical sync, $100-$10F the top border,
$110-$1EF the 224 active lines, $1F0-$1FF the bottom border.

Mirrors follow the wiki's decode masks, which it marks unverified, so the comparison checks them.

### Interrupts

- **Level 1**, the vertical blank, as the blanking begins (SNK's specification; we take raster $1F0, an ESTIMATE as
  no document gives the number); **level 2**, the timer; **level 3**, pending after a reset. Each stays
  asserted until its bit is written to `REG_IRQACK` (2, 1 and 0). They are autovectored: $64, $68,
  $6C.
- **The timer** is 32 bits, counting down once a pixel. `REG_LSPCMODE` chooses when it reloads from
  `REG_TIMERHIGH` and `REG_TIMERLOW`: on a write to the low half (bit 5), at the first blank line
  (bit 6), at zero (bit 7), and enables its interrupt (bit 4).
- **The watchdog** resets the machine when `REG_DIPSW` hasn't been written for about 8
  frames (the wiki marks its figure unverified, so an ESTIMATE). The `watchdog` breakpoint, on by
  default, stops there first. SNK asks for a write every 100 ms.
- `REG_TIMERSTOP` only matters on PAL consoles: it is kept and shown, and does nothing.

## The video chips

### VRAM

Word addresses: SCB1 $0000-$6FFF (64 words a sprite: tile, then palette, tile bits 19-16, auto-animation
and flips), the fix map $7000-$74FF, SCB2 $8000 (shrinking), SCB3 $8200 (Y, chain bit, height), SCB4
$8400 (X), and the chip's own lists of the sprites on the even and odd lines at $8600 and $8680.

The 68000 reaches it through `REG_VRAMADDR`, `REG_VRAMRW` and `REG_VRAMMOD`. The LSPC serves each
access in a slot of its own, so the program must leave time: 16 clocks from setting an address to a
read, 12 from a write to the next (the wiki's VRAM page). An access that comes sooner isn't served in
time. A read gives the old buffer, a write replaces the one waiting (what the hardware does exactly
isn't documented: ESTIMATE). The `vramfast` breakpoint, on by default, stops there and the `video`
lane marks it.

### A line

For line N the LSPC:

1. in line N-2, goes through sprites 1-381 in SCB3 and SCB4 and puts the first 96 that cross the line
   on the active list;
2. in line N-1, reads each listed sprite's tile and shrinking and draws its 16 pixels at most into a
   line buffer;
3. in line N, shows the buffer, reading the fix map and tiles as the beam goes.

So a write takes effect a line or two later, as on the hardware, and the debugger shows it. The slots
come from the wiki's Rendering logic page, which calls itself a draft: the ones it doesn't settle are
ESTIMATEs. The active lists are written to VRAM, where a program can read them.

### Sprites

- **Position.** The top is at 496 - Y; X and Y wrap at 512. The height is 0-32 tiles; 33 is 32 tiles that
  repeat when shrunk.
- **Chains.** A sprite with the chain bit takes Y, height and vertical shrinking from the one before and
  sits at its right edge, after its horizontal shrinking.
- **Vertical shrinking** through the shrink table: 256 tables of 256 bytes, each byte a tile (0-15) and a
  row; the lower half of a tall sprite reads the table backwards with both complemented.
- **Horizontal shrinking** by the 16 patterns of kept pixels on the wiki's Sprite shrinking page. The
  wiki took them from MAME's source; we use them as published facts about the chip, not as code, and SNK's
  specification says only that there are 16 levels.
- **Auto-animation.** A 3-bit counter replaces the tile number's low 2 or 3 bits; it steps every
  `speed + 1` frames; `REG_LSPCMODE` bit 3 stops it.
- **The limit.** Past 96 on a line, sprites are dropped and the `sprites` lane says which. The
  `spriteoverflow` breakpoint stops there (off by default, as programs do this on purpose).

### The picture

The fix layer is over the sprites, a later sprite over an earlier one, colour 0 transparent, and
behind them the backdrop, the last colour of the palette bank. A colour is 5 bits a component and a dark
bit they share; shadow halves the picture. Colours are read as the pixel is drawn, so a palette
change in mid-line shows where it lands.

The frame buffer is 384 x 264 pixels of 4 bytes (colour, source layer, sprite number) in a `PagedMem`,
the space `frame`. The Video window crops it to 320 x 224 or shows it all.

### The shrink table

SNK's table isn't ours to ship. Ours is generated by a rule in `system/`: shrinking value `s` keeps
`s + 1` of the 256 rows, adding a row to each tile in turn, the tiles in bit-reversed order (0, 8, 4,
12, ...) and the rows in the same order with their top bit turned (8, 0, 12, 4, ...). That gives every line
of the wiki's one worked example ($1B: line 0 is $00, line 26 $E8, line 27 $F8). Which rows the real table keeps isn't documented beyond that, so a shrunk sprite may
differ by a row from the console's (ESTIMATE). With the user's own `lo` file the picture is exact. In comparisons MAME is given our table, so both draw with
the same one.

## The Z80

`z80bus.rs`: $0000-$7FFF is the start of M; four windows follow, at $8000 (16 KB), $C000 (8 KB), $E000
(4 KB) and $F000 (2 KB); RAM is $F800-$FFFF. Memory has no waits.

| Port (low byte) | Read | Write |
|---|---|---|
| $00 | the 68000's command; clears the NMI | clears the command |
| $04-$07 | YM2610 | YM2610 |
| $08-$0B | selects a window's bank, from the address's high byte ($F000, $E000, $C000, $8000) | $08 enables the NMI, $18 disables it |
| $0C | - | the reply to the 68000 |

A 68000 write to `REG_SOUND` latches the command and raises the NMI if it is enabled. The YM2610's timers
drive INT. The banks are undefined at power-on; we start them so that $0000-$F7FF shows M's first 62 KB
in order, and the `z80bank` breakpoint can catch a driver that relies on it. The system latch selects the
cartridge's M ROM or the board's sound ROM (MVS).

## The YM2610

One sample every 144 of its clocks, 216 ticks: 55,556 Hz on the MVS, 55,944 Hz on the AES. The state gives
it as `audiorate`, as the Master System does.

- **FM**: `chips/opn` with four of the core's six channels fitted (key codes 1, 2, 5 and 6, called FM 1-4),
  the LFO, FM 2's per-operator mode and CSM, timers A and B with their interrupts.
- **SSG** (`chips/ssg.rs`): three tones, noise, the envelope's shapes, volumes in 3 dB steps. A tone
  is M / 64 TP, the noise M / 64 NP and an envelope's cycle M / 1024 EP, as the YM2608's manual and MAME have them
  (the wiki's page gives twice these).
- **ADPCM-A** (`chips/adpcm_a.rs`): six channels at 8 MHz / 432, one nibble each in turn; start and stop in
  256-byte units, the master and channel volumes, pan, a 12-bit accumulator that wraps.
- **ADPCM-B** (`chips/adpcm_b.rs`): Delta-T at the rate Delta-N sets, up to one step a sample, 16 bits,
  interpolated, with repeat, pan and volume.
- **End flags** ($1C masks and clears them) and the status on ports $04 and $06.
- **V ROM reads** are shown one by one on the `ADPCM` lane, with their address.
- **Writes** that come before the chip has taken the last one are marked on the `YM2610` lane.

The codecs, both high nibble first, each nibble `n` a change of `(2 * (n & 7) + 1) * step / 8`, negative with
bit 3:

- **ADPCM-A**: 49 steps from 16 to 1552, the step's index moving by -1, -1, -1, -1, 2, 5, 7 or 9; the 12-bit sum
  wraps (the wiki's and a public-domain encoder's account, and MAME's sound; one other says it saturates).
- **ADPCM-B**: the step starts at 127, is multiplied by 57, 57, 57, 57, 77, 102, 128 or 153 over 64 and kept in
  127-24576; the 16-bit sum saturates (Yamaha's manuals). The interpolation is linear, its rounding an ESTIMATE.

The timers count once a sample (A) and once every 16 (B), as on the YM2612 and as the wiki gives them;
Yamaha's YM2608 manual reads as twice that rate; MAME runs `ym_timers.s` as here. The manual asks for 17 clocks
after an FM or ADPCM-A address write and 83 after its data (47 from $A0 on, 576 after ADPCM-A's keys); the SSG
and ADPCM-B need none.

The YM2610's DAC is outside the chip, after the sum of all channels, so an FM channel is not limited to 14 bits
as on the YM2612: MAME's sound of FM 2 with four carriers agrees.

The mix is 16-bit stereo: FM and ADPCM panned, SSG in the middle, at levels set from MAME's recordings
(ESTIMATE). One entry per sample goes to the audio log.

## The system ROM

A program calls the system ROM every frame, so one must be there. `neogeo_system.s`, written for this
project from the wiki's descriptions of the calls, is assembled into `system/system.bin`; a test checks
that the committed bytes are what necroassembler builds from the source. The same file, byte-swapped,
starts MAME's `aes` and `neogeo`: tried on the build box with MAME 0.276, which only warns about the
checksums.

It does what a program can rely on:

- **Start**: the hardware set up (palettes, VRAM cleared, the fix layer blank, the watchdog kicked), RAM
  cleared, the system variables filled in (`BIOS_SYSTEM_MODE`, `BIOS_MVS_FLAG`, `BIOS_COUNTRY_CODE`), the
  vectors switched to the cartridge, then `USER` with request 0, then 2 (the AES asks for 1 between them when
  the header wants the boot animation; the MVS asks for 3 when a coin comes in).
- **Calls**: `SYSTEM_INT1` (the watchdog, `SYSTEM_IO`, coins, the start buttons), `SYSTEM_INT2`,
  `SYSTEM_RETURN`, `SYSTEM_IO` (the pads' variables), `CREDIT_CHECK`, `CREDIT_DOWN`, `READ_CALENDAR`,
  `SETUP_CALENDAR`, `CARD`, `CARD_ERROR`, `HOW_TO_PLAY`, `FIX_CLEAR`, `LSP_1ST`, `MESS_OUT`,
  `CONTROLLER_SETUP`.
- **Left out**: the boot animation, the service menus, the soft DIP menus, bookkeeping. A call to one of
  these returns at once.

A header that isn't a Neo Geo's, or a missing `USER`, stops the load with an error saying which.

`neogeo_sound.s` is the board's sound ROM on the MVS: it answers the system's commands and plays nothing.
Commands $01, $02 and $03 are the system's; the reference shows what a driver must do for them.

## Lanes

| Lane | Shows |
|---|---|
| `68k`, `bus`, `wait`, `exception` | the 68000's, as on the Mega Drive, with this machine's devices and causes |
| `IRQ` | the three levels raised, taken and acknowledged; the timer's reloads |
| `video` | register accesses decoded ("VRAM $8200 = ..., sprite 1 Y"), palette writes, too-early accesses |
| `slots` | each VRAM slot of the line and what it did |
| `sprites` | per line, how many are on the list, and those dropped |
| `line` | active display, borders, blanking, the line number |
| `Z80`, `Z80 bus` | the Z80's instructions and accesses, the window's bank |
| `sound cmd` | commands, NMIs and replies |
| `YM2610` | writes decoded, key on and off, timers |
| `ADPCM` | V ROM reads, sample starts and ends |
| `Audio` | the waveform from the audio log |
| `system` | the system latch, P2's bank, the watchdog, the card, the clock chip |
| `pad` | buttons, coins and starts changing, reads |

## Breakpoints

- `pc:ADDR`, `rom:OFFSET`, `read:A-B`, `write:A-B`, `irq:1`-`irq:3`, `exception`, `unmapped` (on by
  default), as on the other 68000 machines.
- `vram:A-B` (a VRAM word written), `vramfast` (on by default), `lspcreg:06`, `spriteoverflow`, `timer`.
- `bank` (P2's), `watchdog` (on by default), `bios:NAME` (a system call), `latch:NAME`.
- `z80pc:ADDR`, `z80read:`, `z80write:`, `z80bank`, `nmi`, `soundcmd` / `soundcmd:NN`, `reply`.
- `fmkey` / `fmkey:N`, `adpcma` / `adpcma:N`, `adpcmb` (a key on), `sampleend` / `sampleend:N`,
  `ymreg:PNN` (port, register).
- `step`, `z80step`, `return:SP`, one-shot, as elsewhere.

## State and snapshots

The state JSON has `machine: "neogeo"`, `options`, `frame`, `scanline`, `pixel`, `audiorate`, `cpu` (the
shared `cpu_json`), `cart` (sizes, bank), `latch`, `lspc` (address, modulo, mode, timer, raster,
animation, the line's list), `z80` (the core, banks, command, reply, NMI), `ym` (FM, SSG, both ADPCMs),
`io`, `card`, `rtc`.

Snapshots hold work RAM, VRAM, both palette banks, Z80 RAM, backup RAM, the card, the frame buffer and
every component in mid-operation. The ROMs, tens of megabytes at most, are shared and never copied. A
replay gives the same state and the same audio log. A snapshot is taken every 100,000 ticks and the events
window is 500,000, tuned if a replay is slow.

Spaces: `cpu` (no side effects), `rom` (P by offset), `ram`, `vram`, `palette`, `z80`, `mrom`, `srom`,
`crom`, `vrom`, `backup`, `card`, `frame`.

## Playground and VS Code

- **Video** (`neogeo-lspc.js`): the picture with the beam, cropped or whole; the sprites as a table and
  outlined, with chains joined; the fix map; the sprite and fix tiles in a chosen palette; both palette
  banks. Hovering a pixel names its sprite, tile, palette and colour.
- **Sound** (`neogeo-sound.js`): FM channels (note, Hz, volume, algorithm, operators), SSG, ADPCM-A and
  ADPCM-B (sample addresses, position, volume, pan, rate); play, loop, stop, selection playback and WAV
  through the shared audio, and a V ROM sample played on its own.
- **System** (`neogeo-system.js`): the DIP switches as they are read; the latch; the system's variables by
  name; the clock; the card (insert, remove, load, and in the playground save); the watchdog. The pads, coins,
  start, select, service and test buttons are in the Pads window, the switches in the Debug bar.
- **Z80**, **Memory**, **registers**, **find**, **timeline**, **pad**: the shared ones.
- The Debug menu offers the options. The playground's output offers the `.neo` file.
- **VS Code**: `NeoGeo` gets a `DESCRIPTION` (scopes: 68000, LSPC, Z80, FM, SSG, ADPCM, System), the
  options in the launch configuration, and the same windows in the Machine panel.

## Testing

1. **The assembler.** The sections, header, `.neo` bytes, split files, both tile formats against tiles
   worked out by hand from the wiki's description, both encoders (decoding gives back the WAV within the
   codec's error), `.z80` on both machines (the Mega Drive's `z80.s` assembles to the same bytes), and every
   error message.
2. **By hand**, from the documentation: the memory map, each latch bit, waits; VRAM addressing and spacing;
   the raster counter; each sprite rule, the 96th and 97th sprite, chains, height 33, both shrinkings; the
   timer's three reloads; the windows and ports; each SSG shape; both decoders; end flags; the timers.
3. **Test programs** in `tests/vm/neogeo/*.s`, each leaving pass or fail bytes in RAM: `map`, `waits`,
   `irq`, `timer`, `raster`, `vram`, `sprites`, `chain`, `shrink`, `limit`, `autoanim`, `fix`, `palette`,
   `z80_banks`, `sound_cmd`, `ym_timers`, `fm`, `ssg`, `adpcm_a`, `adpcm_b`, `bios_calls`, `card`,
   `mvs_io`, `watchdog`.
4. **MAME.** `tools/vm/compare.py --target neogeo [--model aes|mvs] [--picture] [--wav]`: the split files
   as a software-list entry, our system files in its ROM path, the instruction trace of the 68000 and the
   Z80, the memories, the picture, the audio. MAME doesn't time the video by slots, so that part rests on the
   documentation. Every known difference is listed with what decides it.
5. **Geolith, if it can be used.** It takes `.neo` files but is a library that needs its own frontend, documents no
   headless mode and doesn't say whether it checks the system ROM's checksum. The plan has one task that finds
   out, on the build box. If it works, it is the second reference for the picture and sound; if not, MAME is the
   only one, and the reference page says so. (It works, with a driver of ours in place of a frontend: `--ref geolith`.)
6. **Examples** in `examples/neogeo/`: `hello.s` (fix text), `sprite.s`, `scroll.s` (a chained background),
   `shrink.s`, `raster.s` (the timer), `input.s`, `fm.s`, `adpcm.s`, `music.s` (a Z80 driver in its own
   file) and `mvs.s` (coins and starts). Each runs 60 frames on both models with its frame and audio hashes
   pinned, and is compared with MAME. Their assets are made for this project.
7. **Snapshots**: a seek equals a forward run, on both models, audio included.
8. **Speed**: a frame must run in the browser at a rate that keeps a one-second seek usable, measured
   against the Mega Drive's.
9. **Everything else** still passes: the workspace, the release vectors, the web, panel and adapter tests.

Done means all of these pass, and `compare.py --target neogeo` passes on every test program and example on
the build box, with differences only where the list says why.

## Documentation

`docs/reference/neogeo.md`, generated from `tools/docs/data/platform/neogeo.json` with `node
tools/docs/build.mjs`: the target and its directives, the memory map and registers, VRAM, the sprite rules,
the Z80's map, the YM2610, the system ROM's calls, what the debugger emulates, its estimates and known
differences. The Mega Drive's reference gains `.z80`. The README and the playground's text gain the Neo Geo.

## Build order

1. The FM core's move and the assembler: `.z80`, the target, sections, output, tiles, ADPCM.
2. The 68000's side: the cartridge, bus, latch, interrupts, pads and our system ROM.
3. The video chips.
4. The Z80 and the YM2610.
5. The MVS: coins, DIPs, backup RAM, the clock, the card, the watchdog.
6. The playground and VS Code.
7. Comparisons, examples, documentation.

Each stage ends with every test suite passing. A program runs in `necro-vm` from stage 2, and draws from
stage 3.
