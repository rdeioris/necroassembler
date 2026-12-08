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
/// 68000 clocks in a frame, rounded down (262 × 3420 / 7 = 128,005.7); only for sizing test runs:
/// the VDP counts the real frames.
pub const CPU_PER_FRAME: u64 = 128_005;
/// DRAM refresh: every `REFRESH_EVERY` 68000 clocks, an access to ROM or work RAM waits
/// `REFRESH_CLOCKS` more. ESTIMATE: Sega's documents don't give the figures; they follow BlastEm's
/// model once Task 26 measures them. Both 0 for now: no refresh.
pub const REFRESH_EVERY: u32 = 0;
pub const REFRESH_CLOCKS: u8 = 0;
/// 68000 clocks between a write of 1 to $A11100 bit 8 and the Z80 granting its bus. ESTIMATE: no
/// public document gives it (the Z80 finishes its current machine cycle first, a few Z80 clocks at
/// most; BlastEm grants after the Z80's current instruction). 0 for now: granted at once.
pub const BUSREQ_GRANT_CLOCKS: u32 = 0;
