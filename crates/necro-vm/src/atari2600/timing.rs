//! The Atari 2600's clocks (NTSC) and every timing constant of its TIA and RIOT, after the Stella
//! Programmer's Guide and Andrew Towers' "Atari 2600 TIA Hardware Notes". One timeline cycle is one
//! CPU cycle: the 3.579545 MHz colour clock divided by 3. The TIA counts colour clocks, three per
//! CPU cycle, 228 a line.
//!
//! Colour clocks are counted from the start of a line (the TIA's horizontal sync counter wrapping
//! to 0), so the visible pixel x is drawn on clock 68 + x. A CPU cycle starting a line (the one
//! after WSYNC releases RDY) covers clocks 0-2, its next 3-5 and so on: the CPU and the line stay
//! aligned, as 228 is 76 CPU cycles.

/// CPU cycles a second (3,579,545 / 3, rounded).
pub const CPU_HZ: u64 = 1_193_182;
/// TIA colour clocks per CPU cycle.
pub const CLOCKS_PER_CPU: u8 = 3;
/// Colour clocks in a line: 57 counts of the horizontal sync counter, 4 clocks each.
pub const CLOCKS_PER_LINE: u8 = 228;
/// CPU cycles in a line.
pub const CPU_PER_LINE: u64 = 76;
/// The visible pixels in a line.
pub const WIDTH: usize = 160;
/// The lines of an NTSC frame (3 of VSYNC, 37 of VBLANK, 192 of picture, 30 of overscan, in the
/// Stella guide's recommended frame): how long a run of N frames is when a program doesn't end its
/// frames itself.
pub const LINES_NTSC: u64 = 262;
/// The most lines the frame buffer keeps (a PAL frame's 312); lines past it are not drawn.
pub const LINES_MAX: usize = 312;

/// The clocks of HBLANK at the start of a line: pixel 0 is clock 68 (Towers: the RHB decode at
/// count 16, clock 64, plus 4 clocks of output).
pub const HBLANK_CLOCKS: u8 = 68;
/// With the HMOVE latch set, HBLANK ends 8 clocks later, on clock 76 (Towers: the late RHB decode
/// at count 18): the first 8 pixels are black, the "HMOVE bar" (the comb).
pub const HMOVE_HBLANK_CLOCKS: u8 = 76;
/// The clock whose decode chooses between the two ends of HBLANK: the HMOVE latch must be set
/// by then. Towers puts the RHB decode at count 16, clock 64; MAME's runs (tests/vm/atari2600/
/// positions.s) extend the HBLANK for an HMOVE written in cycle 19 (in effect on clock 60) and not
/// for one in cycle 20 (clock 63), so the decode is taken on clock 62, between the two. (A write
/// takes effect on a multiple of 3, so 60, 61 or 62 behave the same.)
pub const HBLANK_DECODE: u8 = 62;

/// A register write in a CPU cycle takes effect this many colour clocks after the cycle's first
/// clock: a write in the cycle covering clocks 3k-3k+2 acts from clock 3k + 3. Towers' table counts
/// a write ending CPU cycle 23 as CLK 69 (pixel 1), which this matches; where within the cycle the
/// TIA latches the write he doesn't say, and MAME agrees cycle for cycle (tests/vm/atari2600/
/// positions.s: RESP0, RESM0 and RESBL written in each cycle around HBLANK's end, and late). WSYNC
/// is the exception: RDY goes low at once, so the CPU's next read is held.
pub const WRITE_DELAY: u8 = 3;

/// The playfield's bits are fetched this many clocks before they are shown (Towers: generation
/// starts at the RHB decode, clock 64, and pixel 0 is shown at clock 68). So a PF write must take
/// effect by clock 64 + 4 × n for playfield bit n (of 40) to show it.
pub const PLAYFIELD_LEAD: u8 = 4;

/// A player's graphics start this many pixels after its RESPx takes effect (Towers: 4 clocks of
/// reset, 4 of decode, 1 of latch, the playfield's 4 clocks of output taken off: 5).
pub const PLAYER_DELAY: u8 = 5;
/// A missile's and the ball's start delay: the player's without the extra clock (Towers).
pub const MISSILE_DELAY: u8 = 4;
/// The ball's: as a missile's; RESBL sends a start signal at once, so the ball is drawn on the
/// line of the reset too (Towers).
pub const BALL_DELAY: u8 = 4;
/// A double- or quad-width player starts one pixel later than a normal one. ESTIMATE: Towers
/// describes the stretched modes' clocking without the figure; the one-pixel shift is what
/// AtariAge's programming notes report.
pub const WIDE_PLAYER_EXTRA: u8 = 1;
/// The close, medium and far copies start 16, 32 and 64 pixels after the main one (Towers: the
/// counter's decodes at counts 3, 7 and 15).
pub const COPY_CLOSE: u8 = 16;
pub const COPY_MEDIUM: u8 = 32;
pub const COPY_FAR: u8 = 64;
/// A reset during HBLANK: the object counter is held, and starts as if reset this many clocks
/// before pixel 0, so a player appears at pixel 3 and a missile or the ball at pixel 2. Towers'
/// notes say pixel 1, in his text and in his table (a RESP0 ending on CPU cycle 22, "22 66 - 1");
/// pixel 3 is what the AtariAge programming notes and forum measurements report for a player, and
/// what MAME does (tests/vm/atari2600/positions.s: P0 reset in cycles 2-20, M0 and BL in 2-20).
pub const HBLANK_RESET_LEAD: u8 = 2;
/// With RESMPx set, the missile is locked to its player's "centre": it starts this many pixels
/// after the player's first one, for a normal, double and quad player. The Stella Programmer's
/// Guide says only "the centre of the player"; Towers has the reset come when the player's scan
/// counter reaches 4, which would be pixels 4, 8 and 16. These are MAME's (tests/vm/atari2600/
/// positions.s, M0 locked to P0 normal, double and quad). ESTIMATE: 4 for a double player, not
/// its centre, is MAME's only; no documentation gives it.
pub const RESMP_CENTRE: [u8; 3] = [4, 4, 10];

/// HMOVE (Towers): a 4-bit ripple counter starts at 15 and counts down once every 4 clocks; each
/// object's "more motion" latch, set by the strobe, sends one extra clock to its position
/// counter at each compare until the counter equals the object's HMxx value (its D7 inverted, so
/// -8..+7 are 0..15 extra clocks, each a pixel to the left). The first compare comes this many
/// clocks after the write takes effect. Towers puts it "15 CLK after STA HMOVE begins", which
/// counted from the start of a 3-cycle STA would be 6 clocks after the write; MAME's runs
/// (tests/vm/atari2600/positions.s) fit 10: an HMOVE written in cycle 10, 60 or 70 of a line moves
/// $70 (7 left) by 9, 6 and 13 clocks, as compares from 10 clocks on give (those after HBLANK
/// lost), and the usual STA WSYNC / STA HMOVE (the write in cycle 2) still gets all 15 before HBLANK
/// ends on clock 76. ESTIMATE where MAME differs by a clock: an HMOVE in cycle 17 gets 3 here, 4 in
/// MAME (the hardware's compares fall on the line's 4-clock phases, which a fixed offset from the
/// write only approximates).
pub const HMOVE_FIRST_COMPARE: u8 = 10;
/// HMOVE's latch (the one that makes the next HBLANK the late one) clears on this clock: Towers'
/// SHB decode, count 56, which starts HBLANK at the line's end. An HMOVE taking effect after it
/// extends the next line's HBLANK: MAME's runs (tests/vm/atari2600/positions.s) put the comb on the
/// next line for an HMOVE written in cycle 74 (in effect on clock 225), not for one in cycle 73
/// (clock 222).
pub const HMOVE_LATCH_CLEAR: u8 = 224;
/// Clocks between two compares.
pub const HMOVE_COMPARE_EVERY: u8 = 4;
/// Compares in an HMOVE (the counter's states, 15 down to 0). A latch clears only on its
/// comparator's match (Towers): if HMxx changes during the compares to a value the counter has
/// passed (an HMCLR some 20 cycles after the HMOVE), the latch stays set and its object goes on
/// getting an extra clock every 4 clocks, on later lines too, until the next HMOVE (the "Cosmic
/// Ark stars"). ESTIMATE: the counter is taken to stop on its last state rather than wrap to 15
/// again; a wrapping counter would match every value within 16 more compares and clear the latch,
/// and the effect programs rely on couldn't happen.
pub const HMOVE_COMPARES: u8 = 16;
/// ESTIMATE: an extra motion clock sent while the object's counter is already clocked (outside
/// HBLANK, a "visible" HMOVE, and a latch left set as above) is lost, so a latch left set moves its
/// object 17 pixels left a line (the pulses in HBLANK's 68 clocks). Towers says the extra pulses
/// go on in the visible part too and suspects they "plug" gaps in the motion clock there; not
/// verified, so not emulated. Only an HMOVE right after WSYNC (the comb,
/// and a move of HMxx's value to the left) and one on cycle 73-74 (no comb, 8 + the value to the
/// left) are documented cases; the others follow from the same mechanism and are ESTIMATE.
pub const HMOVE_VISIBLE_PULSES_LOST: bool = true;

/// The RIOT's timer intervals, chosen by the write's address (TIM1T, TIM8T, TIM64T, T1024T).
pub const TIMER_INTERVALS: [u16; 4] = [1, 8, 64, 1024];
/// A timer write loads the value, which is decremented at the end of the write's own cycle (so a
/// read on the next cycle sees N - 1) and then once per interval; the decrement past 0 sets the
/// flag, $FF, and from then the timer counts once a cycle. The flag sets N × interval + 1 cycles
/// after the write. ESTIMATE: the 6532 datasheet and the Stella guide say the timer is
/// "decremented immediately" after the write without saying within which cycle; and that the
/// 1-cycle rate after the underflow lasts until the timer is written again (a read clears the
/// flag but keeps the 1-cycle rate) is the Stella guide's reading, not checked. MAME runs 2 cycles
/// ahead of this from the write on, and 2 more from the first INTIM read after an underflow
/// (tests/vm/atari2600/riot.s); no documentation gives either, so this isn't changed for it.
pub const TIMER_FIRST_DECREMENT: u16 = 1;

/// The audio clock's two pulses in a line, as colour clocks: horizontal counts 9 and 37 of the
/// 57, so the pulses are 28 and 29 counts apart (an AtariAge analysis of the TIA's schematics: the
/// phase 2 audio clock comes "every 28 or 29 horizontal counts", twice in 57). That makes the
/// channels' clock 3,579,545 / 228 × 2 = 31,399 Hz. ESTIMATE: the spacing is documented, the
/// counts the pair sits at aren't; nothing a program can hear depends on them, only where a
/// register write mid-line falls relative to the next pulse.
pub const AUDIO_CLOCKS: [u8; 2] = [9 * 4, 37 * 4];
/// CPU cycles per audio sample: half a line, so every sample holds exactly one audio clock.
pub const SAMPLE_CYCLES: u64 = 38;
/// The audio sample rate: 1,193,182 / 38.
pub const SAMPLE_RATE: u32 = 31_399;
/// In the "div 31" modes (AUDC 6, 10, 14) the 5-bit counter's output is high for 13 of its 31
/// steps (Eckhard Stolberg's "Sound Frequency and Waveform Guide": 1111111111111000000000000000000).
pub const DIV31_HIGH: u8 = 13;
