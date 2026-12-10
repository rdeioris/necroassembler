//! The Mega Drive's clocks (NTSC). One timeline cycle is one 68000 clock: 7 master clocks.

use super::vdp::slots::Slot::{self, External as E, HScroll as H, Name as N, Pattern as P, Refresh as R, Sprite as S};

/// Master clocks a second.
pub const MASTER_HZ: u64 = 53_693_175;
/// Master clocks per 68000 clock.
pub const MCLK_PER_CPU: u32 = 7;
/// Master clocks per line.
pub const MCLK_PER_LINE: u32 = 3420;
/// Lines per frame (NTSC).
pub const LINES: u32 = 262;
/// Clocks of a bus cycle with no wait.
pub const BUS_CYCLE: u8 = 4;
/// The clock of a bus cycle on which DTACK is sampled (0-based).
pub const DTACK_CLOCK: u8 = 2;
/// Idle clocks before reset reads its vectors. ESTIMATE, not settled against BlastEm 1.0 in Task
/// 26: its `cycle` is counted from its first instruction (the TMSS stand-in's), and an HV counter
/// read as a cartridge's first instruction reads 0000h in its md1va3 model, so neither shows
/// how long the reset takes.
pub const RESET_IDLE: u8 = 0;
/// Clocks the RESET instruction holds the RESET line asserted (MC68000 user's manual). The Mega
/// Drive wires the line to nothing the CPU sees, so they are idle clocks.
pub const RESET_LINE: u8 = 124;
/// Clocks of an autovectored interrupt's processing, from the instruction's end to the handler's
/// first opcode latched with its queue full, the IACK cycle taking four (MC68000 user's manual).
pub const INTERRUPT_CLOCKS: u8 = 44;
/// The wait clocks the Mega Drive's IACK cycle adds to those four: the VDP answers it with VPA, a
/// synchronous 6800-style cycle whose length depends on the E clock's phase. The bus gives them as
/// `Reply::Wait`; the Mega Drive's bus (`genesis::bus`) applies them, not the 68000. ESTIMATE: the
/// shortest E-synchronised cycle. Not settled against BlastEm 1.0 (tools/vm/compare.py): BlastEm
/// takes no interrupt while its debugger has a breakpoint on every instruction, so its trace can't
/// time the IACK, and exceptions.s's HV readings (BlastEm: E003h last in the loop, E01Dh first in
/// the handler; here E0F5h, E01Eh) only bracket it to the loop's 38 clocks, which both machines'
/// figures fit.
pub const IACK_VPA_WAIT: u8 = 6;
/// 68000 clocks in a frame, rounded down (262 × 3420 / 7 = 128,005.7); only for sizing test runs:
/// the VDP counts the real frames.
pub const CPU_PER_FRAME: u64 = 128_005;
/// DRAM refresh: a refresh comes every `REFRESH_EVERY` 68000 clocks, the first at cycle
/// `REFRESH_FIRST`, and the first access to ROM or work RAM that starts on or after one waits
/// `REFRESH_CLOCKS` clocks (once, however many refreshes went by). ESTIMATE: Sega's documents
/// don't give the figures; measured against BlastEm 1.0 with tests/vm/genesis/refresh.s, whose
/// ROM, RAM and register-only loops run about 1.6% slower there (2 clocks every 128), with the
/// refreshes 124 clocks into every 128 from the first instruction (cycle 24 here).
pub const REFRESH_EVERY: u64 = 128;
pub const REFRESH_FIRST: u64 = 24 + 124;
pub const REFRESH_CLOCKS: u8 = 2;
/// Master clocks per Z80 T-state: the Z80 runs at master / 15 (3.58 MHz), 7 T-states every 15
/// 68000 clocks. The bus request's grant takes no constant: the Z80 grants it when it stops before
/// its next memory or I/O cycle (`z80::Z80`'s BUSREQ, sampled at T1 of that cycle).
pub const MCLK_PER_Z80: u32 = 15;
/// Wait states a Z80 access to the 68000's bus (through the bank window at $8000-$FFFF, or to the
/// VDP's ports at $7F00-$7F1F) takes once it has the bus, on top of the wait for the 68000 to end
/// the bus cycle it is in. ESTIMATE: Sega's documents say only that the access is slow, and the
/// two references disagree. tools/vm/compare.py --target genesis with tests/vm/genesis/z80_bank.s
/// (2026-12-10), the Z80's loop of 47 T-states and one access counted over 48 lines (Z80 / 68000
/// loops; here with these values, BlastEm 1.0, MAME 0.276):
///
/// | the access                    | here     | BlastEm  | MAME     |
/// |-------------------------------|----------|----------|----------|
/// | Z80 RAM, the 68000 busy       | 231/1044 | 231/1048 | 231/1061 |
/// | ROM, 68000 busy               | 219/979  | 217/969  | 231/1059 |
/// | work RAM read / write, busy   | 219/979  | 218/969  | 232/1062 |
/// | ROM, 68000 quiet (MULU)       | 219/375  | 218/356  | 231/389  |
/// | VDP HV counter at $7F08, busy | 219/979  | 218/969  | 232/1062 |
/// | the same through the window   | 219/979  | 205/900  | 232/1062 |
///
/// MAME 0.276 charges neither side anything (its counts are the RAM loop's; it has no DRAM
/// refresh, hence its larger 68000 counts). BlastEm 1.0 charges the Z80 about 3.3 T-states an
/// access whatever the 68000 does, and the 68000 about 8 clocks, even while it runs MULU off the
/// bus. These two constants (2 and 7, with this machine's arbitration: the Z80 waits for the
/// 68000's bus cycle to end, the 68000 waits only if it wants its bus meanwhile) are the pair, of
/// 0-3 and 6-12 tried, closest to BlastEm's busy counts; the quiet 68000 can't lose what BlastEm's
/// does without stopping it off the bus, which the MC68000's BR/BG arbitration doesn't do.
///
/// The Z80's VDP port accesses take the same costs: only a read of the HV counter at $7F08 was
/// measured (BlastEm 1.0 times it as its window accesses); writes there, the PSG's at $7F11
/// included, are assumed to cost the same.
pub const Z80_BANK_WAIT: u8 = 2;
/// 68000 clocks the 68000 is kept off its bus from the clock a Z80 access takes it (and at least
/// until the access ends): a bus cycle it starts meanwhile waits ("Z80 bank access" or "Z80 VDP
/// port access" on the Wait lane). ESTIMATE, fitted to BlastEm 1.0 with `Z80_BANK_WAIT` (see there); MAME 0.276 has none.
pub const M68K_BANK_STALL: u8 = 7;
/// Master clocks the VDP holds the Z80's INT asserted from the pixel where the 68000's VINT is
/// raised (sampled at the end of each 68000 clock). ESTIMATE: the references disagree.
/// tests/vm/genesis/z80_int.s (tools/vm/compare.py, 2026-12-10) counts the interrupts a mode 1
/// handler that re-enables them takes while INT is held: BlastEm 1.0 takes 5, 3 and 3 with
/// handlers of 35, 59 and 83 T-states and 4 with an `EI; NOP; DI` loop of 56, which puts the
/// line's end 166-175 T-states after the first is taken; MAME 0.276 takes one an INT whatever
/// the handler (as if the line dropped when the Z80 acknowledges it). On the
/// VDP's timing BlastEm is followed: here the same counts come with any value from about 2550 to
/// 2660 master clocks, and this is its middle (174 T-states, about three quarters of a line). An
/// `EI; RET` handler (27 T-states a time with the acknowledge), as z80.s's, takes the INT 6 or 7
/// times, by where the first is taken; MAME's once.
pub const Z80_INT_MCLK: u32 = 2610;

// The VDP's beam. Index 0 of each pair is H32, index 1 H40. A pixel index counts from the pixel
// where the H counter reads 00h; the counter jumps (H32: 127h to 1D2h, H40: 16Ch to 1C9h, 9 bits,
// the HV counter shows bits 8-1) partway through the line, so a line has 342 pixels in H32 and 420
// in H40 (genvdp, Plutiedev).

/// Pixels in a line.
pub const PIXELS: [u16; 2] = [342, 420];
/// The last pixel before the H counter's jump, and where the counter goes after it (9 bits).
pub const H_JUMP: [(u16, u16); 2] = [(0x127, 0x1D2), (0x16C, 0x1C9)];
/// Active (drawn) pixels in a line, from the pixel where the H counter reads 00h.
pub const ACTIVE_PIXELS: [u16; 2] = [256, 320];
/// Master clocks a pixel: 10 in H32; 8 in H40, except the `H40_SLOW_PIXELS`.
pub const MCLK_PER_PIXEL: [u8; 2] = [10, 8];
/// The H40 pixels (from, to exclusive) that last 10 master clocks, so that 390 × 8 + 30 × 10 =
/// 3420 and a line stays 3420 master clocks in both modes. ESTIMATE: in H40 the pixel clock slows
/// during horizontal sync; which 30 pixels is not in Sega's documents. These are the first 30 after
/// the H counter's jump. Not settled by the comparison with BlastEm 1.0: refresh.s's H40 sweep (12
/// clocks a read) agrees with BlastEm 1.0 around the jump to within a read, too coarse to place the
/// 30 pixels.
pub const H40_SLOW_PIXELS: (u16, u16) = (365, 395);
/// The pixel where a line starts: `Vdp::line` increments there, and the `line` lane's spans begin.
/// ESTIMATE: the left border's first pixel, 13 pixels before the H counter's 00h. Not settled by
/// the comparison with BlastEm 1.0: nothing a program reads shows it now that the V counter steps
/// at `HINT_PIXEL`; only the picture's left border would, and BlastEm's debugger gives no picture.
pub const LINE_START_PIXEL: [u16; 2] = [329, 407];
/// The pixel of line 224 (V28) or 240 (V30) where VINT is raised. ESTIMATE: H counter 01h (H32) and
/// 02h (H40), the figures commonly given for the vertical interrupt. Not settled by BlastEm 1.0, as
/// `IACK_VPA_WAIT`; exceptions.s's last loop read before the VINT, E003h in BlastEm 1.0, fits.
pub const VINT_PIXEL: [u16; 2] = [2, 4];
/// The pixel where the HINT counter counts each line. ESTIMATE: H counter 85h (H32) and A5h
/// (H40), near the end of the active display; the V counter steps there too, which BlastEm 1.0
/// agrees with (refresh.s, below). The HINT itself is not timed against BlastEm (see
/// `IACK_VPA_WAIT`).
pub const HINT_PIXEL: [u16; 2] = [0x10A, 0x14A];
/// The line VINT is raised on, V28 and V30.
pub const VINT_LINE: [u16; 2] = [224, 240];
/// 68000 ticks the YM2612 stays busy after a data write: 32 of its internal cycles, each the 6
/// ticks of its prescaler. ESTIMATE: Yamaha's manuals give the wait as a count of master cycles
/// without fixing where it starts; Task 14 checks it against MAME and BlastEm.
pub const YM_BUSY_TICKS: u16 = 32 * 6;
/// The YM2612 DAC's ladder offset, in 9-bit levels: added to a channel's output ≥ 0 and taken
/// from one < 0 (`genesis::sound::ym::dac`). Silence is an output of 0, at +`YM_LADDER`, which the
/// mix takes away, so an output of −1 lands `1 + 2·YM_LADDER` levels below silence: the gap across
/// zero is `1 + 2·YM_LADDER` levels where every other step is 1. ESTIMATE: the die reading
/// (SpritesMind p=19743) gives the cause, a sign bit that switches the resistor matrix's
/// references, but no size; Aly James's recordings (p=19907) put a just-negative output at "a
/// negative voltage almost 50 times lower" than the clean maximum, 256 / 50 ≈ 5 levels below
/// silence: an offset of 2 puts −1 at −5 (3 would put it at −7). Task 14 settles it from recordings.
pub const YM_LADDER: i32 = 2;
/// The YM2612's $B4-$B6 (pan L+R, AMS and FMS 0) at power-on, on both ports. ESTIMATE: no Yamaha
/// or Sega document gives a reset value, but the references agree on L+R (emulators that reset
/// them to 0 left games that never write them, B.O.B.'s intro among them, silent); Task 14
/// checks it against MAME and BlastEm.
pub const YM_PAN_POWER_ON: u8 = 0xC0;
/// The PSG's level in the mix, in sixteenths of its centred output (±4096 for one channel at
/// volume 0) against the YM2612's sum of 9-bit levels × `sound::FM_GAIN` (±4080 for one
/// channel at full scale): 8 puts a PSG tone at its loudest at half a full-scale FM channel.
/// ESTIMATE: the spec asks for the relative level MAME and BlastEm agree on; until Task 14
/// measures both (and recordings), this is a guess that keeps four loud PSG channels and six loud
/// FM channels inside 16 bits.
pub const PSG_LEVEL: i32 = 8;
// Two more YM2612 behaviours stay ESTIMATE (they are not constants; `genesis::sound::ym` has them):
// - Timer B's divider of 16 samples restarts when B is loaded, so its first count comes 16 samples
//   after the load. Yamaha's manuals give only the period, not whether the divider runs freely
//   (which would make the first count come sooner); Task 14 settles it against MAME and BlastEm.
// - The status reads the same at port 1's addresses ($A04002/3, $4002/3) as at port 0's. The
//   manuals document the read at port 0's address only; Task 14 settles what port 1 gives.
// The phase generator's, envelope generator's and LFO's undocumented details are ESTIMATE too,
// each with its reason in its module doc (`genesis::sound::ym::{slot, lfo}`): how PM meets the
// 17-bit wrap of the detuned increment, the PM step shape, the AM triangle's phase (and AM with
// the LFO disabled), a disabled LFO held at 0, which value the 12-bit EG counter skips (it has
// 4095, GManiac's measurement) and its power-on value, where in an EG clock the phase changes are
// checked, and SL 15's sustain level ($3E0 here, $3FF by Nemesis). Task 14 records them. The
// envelope's rules otherwise follow Nemesis's corrected description (22 Feb 2009), and two more
// details are documented by his hardware tests on SpritesMind rather than estimated: the detune
// wrap at 17 bits, and a separate latch for each high F-number register ("[YM2612] Double-checking latching FNUM MSB", 2014), where MAME and
// Genesis Plus GX share one latch; Task 14 keeps the hardware's behaviour where they differ.
// The operators' output path (`genesis::sound::ym::slot`) and the pipeline (`genesis::sound::ym`)
// follow GManiac's tests (modulation: the outputs summed and shifted right by one; two feedback
// registers) and Sauraen's die reading (order 1-3-2-4 over channels 1-6, a 12-slot latency that
// makes the modulators' delays). ESTIMATE, with the reasons in those module docs: the negative half
// as a two's complement, the flooring shifts, which phase and attenuation an operator reads within
// its slot, a channel's sum taken from the carriers begun in the sample rather than those leaving
// the pipeline in it (possibly a sample earlier than the chip, or mixing two samples' carriers),
// and the channel's clamp to 14 bits (Eke's Sonic 3 fix, SpritesMind p=9005, not a hardware test).
// The V counter steps at `HINT_PIXEL` (H counter A5h in H40, 85h in H32), ahead of `line`, which
// steps at `LINE_START_PIXEL`: from there to the line's end the HV counter shows the next line.
// ESTIMATE, measured against BlastEm 1.0 with tests/vm/genesis/refresh.s's HV sweeps: the last
// read with the old V shows H counter A2h or A3h and the first with the new V A8h or A9h in H40,
// 83h and 87h in H32.

// The VDP's access slots. A slot is 2 pixels, so a line has 171 in H32 and 210 in H40; slot `n`
// starts at pixel `2n` (`Vdp::pixel`, counted from H counter 00h). In each slot the VDP does one
// memory access: a name, pattern, sprite or H-scroll fetch for drawing, a DRAM refresh, or an
// external access, the only slots in which the FIFO is drained and the read-ahead reads.
//
// The counts per line are documented: the external slots are the bytes a line of 68000-to-VRAM
// DMA moves in Sega Retro's DMA table (H32 16 active / 167 blank, H40 18 active / 205 blank), and
// the fetches follow from what a line draws (the planes' 2-cell columns, one more for the fine
// scroll, each a name and two pattern slots per plane; one H-scroll fetch; a sprite attribute
// slot per sprite and a pattern slot per 8 sprite pixels, at 20 sprites / 320 pixels in H40 and
// 16 / 256 in H32), which leaves 5 (H40) and 4 (H32) refresh slots. The column layout "A name,
// X, A pattern, A pattern, B name, X, B pattern, B pattern", with the sprite attribute,
// refresh and external slots in the X places, and the sprite patterns in horizontal blanking, is
// the one the public analyses of the VDP give (Nemesis' slot maps, Plutiedev).
//
// ESTIMATE: where exactly each X slot, the refresh slots and the blanking's external slots fall
// is not in a public document this table can name to the slot: refresh here is every fourth
// column's second X slot, and the blanking's external slots sit before the H-scroll fetch. Task
// 26 compares the FIFO's timing with BlastEm (tests/vm/genesis/vdp_fifo.s measures it).
//
// With the display off, or in vertical blanking, every slot is external except the refresh
// ones, which stay where they are in the active tables (`vdp::slots::table`). ESTIMATE: the same
// positions; Sega Retro gives only the counts.
//
// The FIFO takes two external slots for a VRAM word (a byte each) and one for a CRAM or VSRAM
// word (Sega's manual, genvdp). ESTIMATE: the read-ahead takes one external slot to read a word
// from any of the three memories.
//
// tools/vm/compare.py compared the FIFO with BlastEm 1.0 (vdp_fifo.s, traced): 8 VRAM words take
// 185 clocks from the start of an active line here and 193 in BlastEm, and 106 and 104 in vblank,
// but the two bursts start 5 H counter steps apart in the line (each machine's beam starts a little
// off the other's), so the slot positions and the costs above are not settled by it.

// The VDP's DMA (`vdp::dma`). Sega's manual and genvdp give what each kind does and Sega Retro's
// table the bandwidth (the external slots: a VRAM byte, or a CRAM or VSRAM word, each); the timing
// around the words is not in a public document. ESTIMATE, all of it. tools/vm/compare.py found
// BlastEm 1.0 slower (vdp_dma.s, traced): the instruction that starts a 68000-to-VDP DMA ends 27,
// 25 and 17 clocks later there for 32 VRAM, 64 CRAM and 40 VSRAM words (178, 187, 124 to 151, 162,
// 107 here), which a start latency or a slower first word would explain; one program can't tell
// which, so the figures below are not changed:
// - Start: BR is asserted on the clock the second control word is written. The 68000 grants it
//   whenever no bus cycle of its own runs (the MC68000 manual's arbitration; `M68k::bus_granted`)
//   and its internal clocks go on meanwhile. No latency between BR and BG, and the first word is
//   read on the next clock with the bus granted: the chip's arbitration takes a clock or so that
//   no document here pins down for the Mega Drive.
// - Source reads: one word a 68000 clock at most, whenever the FIFO has room, so the external
//   slots alone set the rate (a slot comes every 2.3 clocks at best, in H40 blanking). A read
//   takes no bus cycle's 4 clocks, and no word is read ahead of the FIFO.
// - The first words: nothing special happens to them (no repeated or lost first word).
// - End: BR is released on the clock the last word enters the FIFO, and status bit 1 clears
//   when the FIFO has drained it.
// - Fill: its first byte is written in the first external slot after the FIFO has drained the
//   data port write; a fill and a copy hold status bit 1 from the command to their last byte.
// - Copy: two external slots a byte, the read and then the write.

/// H32, display on, an active line: 16 columns of 2 cells (slots 0-127, pixels 0-255), the sprite
/// patterns and the H-scroll fetch in horizontal blanking, then the column the fine scroll brings
/// in. ESTIMATE (positions), see above.
#[rustfmt::skip]
pub const H32_ACTIVE_SLOTS: [Slot; 171] = [
    N, S, P, P, N, E, P, P, // cells 0-1: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 2-3: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 4-5: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 6-7: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 8-9: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 10-11: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 12-13: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 14-15: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 16-17: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 18-19: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 20-21: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 22-23: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 24-25: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 26-27: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 28-29: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 30-31: A name, sprite attributes, A patterns, B name, refresh, B patterns
    S, S, S, S, S, S, S, S, // sprite patterns 0-7
    S, S, S, S, S, S, S, S, // sprite patterns 8-15
    S, S, S, S, S, S, S, S, // sprite patterns 16-23
    S, S, S, S, S, S, S, S, // sprite patterns 24-31
    E, H, E, // external, the H-scroll fetch, external
    N, E, P, P, N, E, P, P, // the column the fine scroll brings in, before H counter 00h: as above, two external
];

/// H40, display on, an active line: 20 columns of 2 cells (slots 0-159, pixels 0-319), then as in
/// H32. ESTIMATE (positions), see above.
#[rustfmt::skip]
pub const H40_ACTIVE_SLOTS: [Slot; 210] = [
    N, S, P, P, N, E, P, P, // cells 0-1: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 2-3: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 4-5: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 6-7: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 8-9: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 10-11: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 12-13: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 14-15: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 16-17: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 18-19: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 20-21: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 22-23: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 24-25: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 26-27: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 28-29: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 30-31: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 32-33: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 34-35: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 36-37: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 38-39: A name, sprite attributes, A patterns, B name, refresh, B patterns
    S, S, S, S, S, S, S, S, // sprite patterns 0-7
    S, S, S, S, S, S, S, S, // sprite patterns 8-15
    S, S, S, S, S, S, S, S, // sprite patterns 16-23
    S, S, S, S, S, S, S, S, // sprite patterns 24-31
    S, S, S, S, S, S, S, S, // sprite patterns 32-39
    E, H, // external, the H-scroll fetch
    N, E, P, P, N, E, P, P, // the column the fine scroll brings in, before H counter 00h: as above, two external
];
