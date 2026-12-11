//! The 68000's own timings (MC68000 user's manual), the same on every machine that uses this core;
//! a machine's bus adds its waits (`Reply::Wait`) on top of them.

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
