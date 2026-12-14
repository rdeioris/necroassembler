//! The NES's clocks (NTSC, after the NESdev wiki's "Cycle reference chart", "PPU frame timing" and
//! "PPU power up state"). One timeline cycle is one CPU cycle: the 21.477272 MHz master clock / 12.
//! The PPU makes a dot every 4 master clocks, so 3 dots per CPU cycle.

/// CPU cycles a second (21,477,272 / 12, rounded).
pub const CPU_HZ: u64 = 1_789_773;
/// PPU dots per CPU cycle.
pub const DOTS_PER_CPU: u32 = 3;
/// Dots in a line (0-340).
pub const DOTS: u16 = 341;
/// Lines in a frame (0-261).
pub const LINES: u16 = 262;
/// Visible lines: 0-239.
pub const VISIBLE_LINES: u16 = 240;
/// The post-render line, idle.
pub const POST_RENDER_LINE: u16 = 240;
/// The line whose dot 1 sets the vertical blank flag.
pub const VBLANK_LINE: u16 = 241;
/// The pre-render line: dot 1 clears the vertical blank, sprite 0 and overflow flags (and the
/// power-on reset signal); it fetches like a visible line and copies the vertical scroll.
pub const PRE_RENDER_LINE: u16 = 261;
/// Dots in a frame with rendering off (341 × 262); an odd frame with rendering on has one fewer.
pub const DOTS_PER_FRAME: u32 = DOTS as u32 * LINES as u32;
/// CPU cycles in a frame, rounded up (89,342 / 3 = 29,780.67); only for sizing runs: the PPU counts
/// the real frames.
pub const CPU_PER_FRAME: u64 = 29_781;

/// Where the PPU is at power-on, in dots from line 0 dot 0, when the CPU's first cycle (the first of
/// RESET's seven) starts. ESTIMATE: the NESdev wiki's "PPU power up state" says the vertical blank
/// flag first reads set around CPU cycle 27,384 and the register writes are taken from about cycle
/// 29,658. With the PPU 31 dots in, a read in cycle 27,384 is the first to see line 241 dot 1, and
/// a write in cycle 29,658 the first after line 261 dot 1: both figures exactly. The page doesn't say
/// whether its cycles count RESET's seven, nor how the CPU and PPU clocks are aligned within a cycle
/// ("PPU frame timing" studies one of the alignments). Neither reference settles it
/// (tests/vm/nes/power.s): MAME 0.276's first vertical blank comes about 2,500 cycles later than the
/// wiki's; Mesen2 2.1.1 starts its PPU 27 dots behind this one (line 0 dot 25 at the first
/// instruction, here dot 52), so its flag first reads set about 9 cycles after the wiki's figure.
pub const POWER_ON_DOT: u32 = 31;

/// The PPU's I/O latch (its open bus) forgets a bit this many CPU cycles after the bit was last
/// driven. ESTIMATE: the NESdev wiki's "PPU registers" says a bit "decays after 3ms to 30ms, faster
/// when the PPU is warm"; this takes the cold PPU's 30 ms of CPU cycles, for every bit. No test
/// program measures it (neither MAME nor Mesen2 has been compared).
pub const PPU_OPEN_BUS_DECAY: u64 = CPU_HZ * 3 / 100;

/// The APU's "get" cycles (the first half of an APU cycle, two CPU cycles) are the CPU cycles with
/// this parity, counted from power-on; the "put" cycles (the second half) the others. DMA reads on
/// get cycles and writes on put cycles; the pulses' timers count on get cycles.
/// The NESdev wiki's "DMA" says the CPU and the APU power up in either of the two alignments at
/// random; this picks the one with gets on even cycles, checked against Mesen2 2.1.1, which powers
/// up in the same one (tests/vm/nes/oamdma.s: 513 and 514 cycles; dmcdma.s; frameirq.s). MAME 0.276
/// has no get/put cycles to compare with.
pub const GET_PARITY: u64 = 0;

/// A $4017 write restarts the frame counter (its cycle 0) this many CPU cycles after the write's
/// cycle: 4 when written on a get cycle, 3 on a put cycle, so always on the first get cycle at least
/// 3 cycles on. The wiki's "APU Frame Counter" says 3 if the write is "during" an APU cycle and 4 if
/// it is between two, and its step table starts the sequence on a get cycle; writes a cycle apart
/// restart it on the same cycle (the jitter blargg's apu_test 4-jitter checks). Checked against
/// Mesen2 2.1.1 (tests/vm/nes/frameirq.s: the flag reads set 29832 cycles after a get write, 29831
/// after a put write); MAME 0.276's flag comes at the same cycle for both parities.
pub const FRAME_WRITE_DELAY: [u64; 2] = [4, 3];

/// The frame counter's steps in CPU cycles after it is reset (the wiki's "APU Frame Counter": APU
/// cycles 3728.5, 7456.5, 11185.5, 14914, 14914.5, 14915 and 18640.5, 18641). The 4-step sequence:
/// a quarter frame, a quarter and a half, a quarter, then the IRQ flag on three cycles in a row, the
/// second with a quarter and a half; it restarts on the third. The 5-step sequence has no IRQ, its
/// last quarter and half at 37,281, and restarts at 37,282.
pub const FRAME_STEPS_4: [u32; 4] = [7457, 14913, 22371, 29829];
/// The 4-step sequence's cycles that set the frame IRQ flag.
pub const FRAME_IRQ_4: [u32; 3] = [29828, 29829, 29830];
/// The 4-step sequence restarts (its cycle 0) on this cycle.
pub const FRAME_PERIOD_4: u32 = 29830;
/// The 5-step sequence's quarter frames; the second and the fourth are half frames too.
pub const FRAME_STEPS_5: [u32; 4] = [7457, 14913, 22371, 37281];
/// The 5-step sequence restarts on this cycle.
pub const FRAME_PERIOD_5: u32 = 37282;

/// The noise channel's periods in CPU cycles (NTSC; the wiki's "APU Noise").
pub const NOISE_PERIODS: [u16; 16] = [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068];
/// The DMC's periods in CPU cycles (NTSC; the wiki's "APU DMC").
pub const DMC_RATES: [u16; 16] = [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54];

/// A load DMA (the DMC's first fetch after a $4015 write starts a sample with the buffer empty)
/// halts the CPU from the first get cycle at least this many CPU cycles after the write's cycle.
/// The wiki's "DMA" gives the halt as the 3rd or 4th CPU cycle after the write ("during the 2nd APU
/// cycle after the write"); this is the first get cycle from write + 3. Checked against Mesen2 2.1.1
/// (tests/vm/nes/dmcdma.s: 3 cycles a load at both parities, 4 a reload); MAME 0.276 has no DMC
/// stalls.
pub const DMC_LOAD_DELAY: u64 = 3;

/// A reload DMA (the DMC's fetch after its output unit empties the buffer) halts the CPU from the
/// first put cycle at least this many CPU cycles after the cycle the buffer empties. The wiki says a
/// reload halts on a put cycle, without its latency from the emptying; this takes the first put
/// cycle after it. Checked against Mesen2 2.1.1 (tests/vm/nes/dmcdma.s: 17 bytes cost 3 + 16 x 4).
pub const DMC_RELOAD_DELAY: u64 = 1;

/// Sprite 0 hit's flag sets this many dots after the dot whose pixel hit (pixel x is drawn on dot
/// x + 1, so the flag sets on dot x + 2). ESTIMATE: the wiki's "PPU rendering" says only that a hit
/// is "treated as starting at cycle 2" (x = 0); the same one-dot lag is assumed for every x. Neither
/// reference settles it (tests/vm/nes/sprite0.s): MAME 0.276 sets the flag once a line, at the same
/// time for every x; Mesen2 2.1.1's comes a dot earlier, as if on the pixel's own dot x + 1 (its
/// read a cycle earlier for x = 40, the same for 41 and 42), which would put x = 0's at cycle 1,
/// against the wiki.
pub const SPRITE0_HIT_LAG: u8 = 1;
// the flag counts down from the lag on the dots after the pixel's: 0 would never set it
const _: () = assert!(SPRITE0_HIT_LAG >= 1);

/// CPU cycles per audio sample: 1,789,773 / 40 = 44,744 Hz.
pub const SAMPLE_CYCLES: u64 = 40;
/// The audio sample rate.
pub const SAMPLE_RATE: u32 = 44_744;

/// The pre-render line's dot whose rendering state decides an odd frame's skipped dot: with
/// rendering on at this dot of an odd frame, the line ends after dot 339 (the wiki's "PPU frame
/// timing": "(339,261)" jumps to "(0,0)"). ESTIMATE: the wiki doesn't say on which dot the enable
/// is looked at; the dot the jump happens on. MAME 0.276 and Mesen2 2.1.1 agree on the skip itself
/// (tests/vm/nes/oddframe.s), which doesn't look at the dot.
pub const ODD_FRAME_SKIP_DOT: u16 = 339;
