//! The Mega Drive's clocks (NTSC). One timeline cycle is one 68000 clock: 7 master clocks.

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
/// Idle clocks before reset reads its vectors. ESTIMATE: settled against BlastEm in Task 26.
pub const RESET_IDLE: u8 = 0;
/// Clocks the RESET instruction holds the RESET line asserted (MC68000 user's manual). The Mega
/// Drive wires the line to nothing the CPU sees, so they are idle clocks.
pub const RESET_LINE: u8 = 124;
