//! The A500's clocks (PAL). One timeline cycle (a tick) is one 68000 clock: 4 master clocks.

/// Master clocks a second (PAL).
pub const MASTER_HZ: u64 = 28_375_160;
/// 68000 clocks (ticks) a second.
pub const CPU_HZ: u64 = MASTER_HZ / 4;
/// Ticks per colour clock (one DMA slot).
pub const TICKS_PER_CCK: u64 = 2;
/// Colour clocks per line: horizontal positions $00-$E2.
pub const CCKS_PER_LINE: u16 = 227;
/// Lines in a long frame and in an interlaced short frame.
pub const LINES_LONG: u16 = 313;
pub const LINES_SHORT: u16 = 312;
pub const TICKS_PER_LINE: u64 = 454;
pub const TICKS_PER_FRAME: u64 = 142_102;
/// Ticks per E clock (the CIAs' clock, 709,379 Hz).
pub const E_DIV: u64 = 10;
/// Chip RAM.
pub const CHIP_RAM: usize = 512 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clocks_agree() {
        assert_eq!(TICKS_PER_LINE, CCKS_PER_LINE as u64 * TICKS_PER_CCK);
        assert_eq!(TICKS_PER_FRAME, LINES_LONG as u64 * TICKS_PER_LINE);
        assert_eq!(CPU_HZ / E_DIV, 709_379);
    }
}
