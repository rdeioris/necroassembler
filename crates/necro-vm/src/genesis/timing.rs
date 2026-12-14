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
/// The Z80's VDP port accesses take the same costs: a read of the HV counter at $7F08 was
/// measured (BlastEm 1.0 times it as its window accesses); other accesses there are assumed to
/// cost the same, except the PSG's writes ($7F10-$7F17), which are taken to cost nothing.
/// ESTIMATE, from BlastEm 1.0 alone: tests/vm/genesis/ym_timers.s (2026-12-10) counts a Z80 loop
/// of 37 T-states through 24 samples of timer A, 45 times writing its RAM and 44 writing the PSG
/// in BlastEm (about 0.8 T-states a write, within the loops' jitter: far less than its 3.3 for
/// the window); MAME 0.276's 44 and 44 say nothing, as it charges no Z80 access to the 68000's
/// bus anything. With this wait it ran 43 and 40 here, now 43 and 42. The 68000's side is
/// assumed (not measured): a PSG write doesn't stall it.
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
/// ticks of its prescaler (a write by the Z80, made before the chip's tick in the same 68000
/// tick, is busy 191 ticks after it). ESTIMATE, bracketed by the references: tests/vm/genesis/
/// ym_timers.s (tools/vm/compare.py, 2026-12-10) reads the status every 12 clocks after a data
/// write, 0 to 3 NOPs (4 clocks each) later each time. The reads that see it busy: 14, 14, 13, 13
/// here; 14, 14, 14, 13 in MAME 0.276 (its busy ends 4 clocks later, to 4); 14, 13, 13, 13 in
/// BlastEm 1.0 (4 sooner). From the Z80, 18 T-states apart, all three see 5.
pub const YM_BUSY_TICKS: u16 = 32 * 6;
/// The YM2612 DAC's ladder offsets, in 9-bit levels: `YM_LADDER` added to a channel's output ≥ 0
/// and `YM_LADDER_NEGATIVE` taken from one < 0 (`genesis::sound::ym::dac`), so the step from 0
/// down to −1 is 1 + 4 + 3 = 8 levels where every other step is 1. The die reading (SpritesMind
/// p=19743) gives the cause, a sign bit that switches the resistor matrix's references, but no
/// size. Measured: tools/vm/compare.py --wav with tests/vm/genesis/sound_levels.s (2026-12-10)
/// records 200 Hz DAC squares in both references. In levels of a DAC step ($80-$81, two 9-bit
/// levels), the square across zero ($7F-$80) is 4.48 in MAME 0.276 and 4.74 in BlastEm 1.0, and
/// fitting $00-$FF and $60-$A0 against the step gives the two offsets' sum as 6.96 and 6.83
/// levels in MAME and 6.9 in BlastEm: 7, where the references agree. Its split is MAME's: its
/// silence sits 24 levels (six channels at +4) above its zero, which only that sum and the 4
/// explain (BlastEm's output has a constant of its own). The mix takes the silence away, so only
/// the sum is heard here. Not settled, the references disagreeing: whether a side a channel is
/// panned off carries the offset of the channel's sign. MAME's right side stays still while the
/// DAC, panned left, swings ($00-$FF; amplitude 0), BlastEm's swings by about 15 levels; here it
/// carries the silent value, as MAME's.
pub const YM_LADDER: i32 = 4;
/// The ladder's offset below zero: see `YM_LADDER`.
pub const YM_LADDER_NEGATIVE: i32 = 3;
/// The YM2612's $B4-$B6 (pan L+R, AMS and FMS 0) at power-on, on both ports. No Yamaha or Sega
/// document gives a reset value; MAME 0.276 and BlastEm 1.0 agree on L+R: tests/vm/genesis/
/// sound_levels.s (tools/vm/compare.py --wav, 2026-12-10) plays the DAC before writing $B6 and
/// both play it on both sides, at the level it has after $B6 = $C0.
pub const YM_PAN_POWER_ON: u8 = 0xC0;
/// The PSG's level in the mix, in sixteenths of its centred output (±4096 for one channel at
/// volume 0) against the YM2612's sum of 9-bit levels × `sound::FM_GAIN` (±4080 for one
/// channel at full scale). ESTIMATE, the references disagreeing: sound_levels.s (compare.py
/// --wav, 2026-12-10) puts the PSG's 200 Hz tone at volume 0 against the DAC's $00-$FF square
/// (517 levels): its swing is 0.376 of the square's in MAME 0.276 and 0.215 in BlastEm 1.0, which
/// would be 6.1 and 3.5 here. 5 (0.31) sits between them; it was 8 (0.50), louder than both.
pub const PSG_LEVEL: i32 = 5;
// The PSG's tone at period 0 or 1 (Sega's PSG holds its output, `genesis::sound::psg`) is settled:
// sound_levels.s switches the volume of a period 0 and a period 1 tone between 0 and 15 at 200 Hz,
// and in MAME 0.276 and BlastEm 1.0 as here the square swings half as far as a 200 Hz tone's at
// the same volume (0.50 in each), periods 0 and 1 alike.
//
// The YM2612's timers and status, settled with tests/vm/genesis/ym_timers.s (2026-12-10):
// - Timer B's divider of 16 samples runs freely: a load doesn't restart it, so B's first count
//   comes at the divider's next turn. Loaded 0, 4, 8 and 12 samples after one of B's overflows,
//   the first overflow came 78, 56, 34, 12 polling loops (5.5 a sample) after the load in MAME
//   0.276 and 73, 52, 31, 9 in BlastEm 1.0; 87, 87, 87, 86 here when a load restarted it, now 76,
//   54, 32, 10.
// - Timer A's period: from one overflow to the next all three agree, 1024 − A samples (128, 130
//   and 123 loops at 1000 here, in MAME 0.276 and in BlastEm 1.0, whose loops are longer).
//   ESTIMATE, the references disagreeing: the phase of its first count after a load. Loaded right
//   after timer B's overflow, it overflows at the next sample's end here and in MAME 0.276 (5 and
//   6 loops for a load of 1023; 10, 22, 130, 544 and 12, 23, 134, 555 for 1022-924), a sample
//   later in BlastEm 1.0 (10; 15, 26, 131, 529). Both model it, so Ruling Z1 (BlastEm where MAME
//   doesn't model a timing) doesn't decide; MAME is followed as it matches the documented count
//   (once a sample from the load), which this model already had, and nothing documents BlastEm's
//   extra sample.
// - CSM: a timer A overflow keys channel 3 on with only its load bit set (not its enable bit),
//   as both references do (sound_levels.s: channel 3 sounds with $27 = $81 as with $85).
// ESTIMATE, the references disagreeing: the status at port 1's addresses. Here, as in BlastEm
// 1.0, every address reads it ($80 busy, $03 both flags, at $A04000-$A04003 and $4000-$4003);
// MAME 0.276 reads 0 at all but $A04000 and $4000 (a KNOWN difference in compare.py).
//
// The LFO, from sound_levels.s (compare.py --wav, 2026-12-10; `genesis::sound::ym::lfo`):
// - Settled: the AM triangle starts at its peak (the most attenuation) and falls. An AM-on
//   operator at AMS 3 with the LFO never enabled (segment 12) plays at 0.271 of its level with AM
//   off in MAME 0.276 and 0.270 in BlastEm 1.0 (−11.4 dB; 0.265 here at the documented 11.8 dB),
//   and an LFO switched on starts its tremolo from that trough in both. It was 0 at counter 0
//   here, so an AM-on operator wasn't attenuated with the LFO off.
// - ESTIMATE, the references against a hardware report: what a disable does to the counter. Here,
//   as both references play it, it goes back to 0 (AM at the trough). Segment 14 switches the
//   LFO off after a second of tremolo, its AM partway up from the trough: the level jumps straight
//   to segment 12's, from 1470 to 936 in MAME 0.276 (segment 12: 935) and from 3335 to 1848 in
//   BlastEm 1.0 (1850), from 2247 to 1427 here (1430), and holds. Eke, relaying Nemesis's
//   hardware tests (SpritesMind, "New Documentation: An authoritative reference on the YM2612",
//   p=9175, 2009), has the counter held where it stopped while disabled, and reset when enabled
//   again; neither reference does so, and the references are followed.
// - PM: a 3327 Hz tone at FMS 7 (F-number 2047, block 6) and a 3329 Hz one (1024, block 7), their
//   pitch measured cycle by cycle: both references move F-number 1024 by 0, 0, 16, 24, 32, 32,
//   40, 48 over the quarter wave's 8 steps (0, 0, 2, 3, 4, 4, 5, 6 sixths of the peak; this was
//   linear), and 2047 by 0, 0, 31, 47, 63, 63, 79, 95 below it (FMS 7's peak 3/4 of F-number
//   bits 10-4: 79.4 cents, the documented 80). Above it 2047 wraps: the moved F-number keeps 11
//   bits (both fall to about 150 Hz there; it kept 12 bits here, rising to 3484 Hz). Recorded at
//   F-numbers 1024 and 2047 only: how F-numbers between round step by step, and the shape at FMS
//   1-6, are ESTIMATE (the model scales the peak's steps in proportion).
// - The F-number's high byte latch: each register has its own, as Nemesis's hardware tests have it
//   and BlastEm 1.0 plays it (channel 2's $A5, then channel 1's $A4, then channel 2's $A1: 880 Hz);
//   MAME 0.276 shares one between the channels (220 Hz, channel 1's block). The hardware's is kept.
//
// What the recordings can't settle stays ESTIMATE (reasons in the module docs:
// `genesis::sound::ym`, `ym::slot`, `ym::tables`): one-sample timings (a channel's sum taken from
// the carriers begun in the sample rather than those leaving the pipeline in it, a register write
// between two slots, which phase and attenuation an operator reads within its slot, the EG
// counter's skipped value, its power-on value and where in an EG clock the phase changes are
// checked: each moves a sound by one 19 µs sample, and the recordings start at different times, so
// nothing places an event to a sample), and sub-level ones (the negative half as a two's
// complement, the flooring shifts, the 14-bit channel clamp, SL 15's level, $3E0 here and $3FF by
// Nemesis: under one 9-bit DAC level, or 93 dB down, which the 16-bit recordings don't resolve).
// Where the YM2612's model comes from otherwise: the envelope's rules follow Nemesis's corrected
// description (22 Feb 2009); the detune wrap at 17 bits and the per-register F-number latch his
// hardware tests on SpritesMind ("[YM2612] Double-checking latching FNUM MSB", 2014); the
// operators' output path and the pipeline GManiac's tests (modulation: the outputs summed and
// shifted right by one; two feedback registers) and Sauraen's die reading (order 1-3-2-4 over
// channels 1-6, a 12-slot latency that makes the modulators' delays). The channel's clamp to 14
// bits is Eke's Sonic 3 fix (SpritesMind p=9005), not a hardware test. The V counter steps at
// `HINT_PIXEL` (H counter A5h in H40, 85h in H32), ahead of `line`, which steps at
// `LINE_START_PIXEL`: from there to the line's end the HV counter shows the next line. ESTIMATE,
// measured against BlastEm 1.0 with tests/vm/genesis/refresh.s's HV sweeps: the last read with the
// old V shows H counter A2h or A3h and the first with the new V A8h or A9h in H40, 83h and 87h in
// H32.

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
