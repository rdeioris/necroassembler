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
/// Clocks of an autovectored interrupt's processing, from the instruction's end to the handler's
/// first opcode latched with its queue full, the IACK cycle taking four (MC68000 user's manual).
pub const INTERRUPT_CLOCKS: u8 = 44;
/// The wait clocks the Mega Drive's IACK cycle adds to those four: the VDP answers it with VPA, a
/// synchronous 6800-style cycle whose length depends on the E clock's phase. The bus gives them as
/// `Reply::Wait`; the Mega Drive's bus (Task 16) applies them, not the 68000. ESTIMATE: the shortest E-synchronised cycle; settled against BlastEm in Task 26.
pub const IACK_VPA_WAIT: u8 = 6;
