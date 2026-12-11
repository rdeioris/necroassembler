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
/// ("PPU frame timing" studies one of the alignments); not yet checked against MAME.
pub const POWER_ON_DOT: u32 = 31;

/// The PPU's I/O latch (its open bus) forgets a bit this many CPU cycles after the bit was last
/// driven. ESTIMATE: the NESdev wiki's "PPU registers" says a bit "decays after 3ms to 30ms, faster
/// when the PPU is warm"; this takes the cold PPU's 30 ms of CPU cycles, for every bit.
pub const PPU_OPEN_BUS_DECAY: u64 = CPU_HZ * 3 / 100;

/// OAM DMA's get (read) cycles are the CPU cycles with this parity, counted from power-on; its put
/// (write) cycles the others. ESTIMATE: the NESdev wiki's "DMA" puts gets on the first half of an
/// APU cycle and puts on the second, and says the CPU and the APU power up in either of the two
/// alignments at random; this picks the one with gets on even cycles.
pub const OAM_DMA_GET_PARITY: u64 = 0;

/// The pre-render line's dot whose rendering state decides an odd frame's skipped dot: with
/// rendering on at this dot of an odd frame, the line ends after dot 339 (the wiki's "PPU frame
/// timing": "(339,261)" jumps to "(0,0)"). ESTIMATE: the wiki doesn't say on which dot the enable
/// is looked at; the dot the jump happens on.
pub const ODD_FRAME_SKIP_DOT: u16 = 339;
