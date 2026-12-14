//! The C64's (PAL) timing constants. The clock is the 6569 VIC-II's: its 17.734475 MHz crystal
//! (four times the PAL colour carrier) divided by 18 is the CPU's φ2, 985,248 Hz; the VIC-II
//! draws 8 pixels a cycle, 63 cycles a line, 312 lines a frame (Bauer, *The MOS 6567/6569 video
//! controller*, §2.1 and §3.2).
//!
//! The 6526 CIA's pipeline delays come from its datasheet and the published "CIA timing" notes
//! (descriptions only). MAME can't run the C64 here (no ROMs on the build box), so a delay that
//! only one of those documents states is an `ESTIMATE`. Every delay is at least 1 (`cia.rs` keeps
//! them in shift registers).

/// The PAL crystal, 17.734475 MHz, over 18.
pub const CPU_HZ: u64 = 985_248;
/// CPU cycles a line.
pub const CYCLES_PER_LINE: u64 = 63;
/// Lines a frame.
pub const LINES: u64 = 312;
/// CPU cycles a frame: 19,656 (50.12 frames a second).
pub const CYCLES_PER_FRAME: u64 = CYCLES_PER_LINE * LINES;

/// The TOD clocks' input: the 50 Hz mains, through the power supply. Both CIAs get the same
/// pulses, every 19,704.96 cycles on average: the machine adds `TOD_HZ` to a phase each cycle and
/// pulses when it passes `CPU_HZ` (so every run is the same; a real machine's mains drift).
pub const TOD_HZ: u64 = 50;

/// The CIA delays below are those of the original MOS 6526 in a PAL C64 (the "breadbin"); the
/// later 6526A/8521's interrupt timing differs, and isn't modelled.
///
/// ESTIMATE (the published "CIA timing" notes, which describe the 6526; the only source stating
/// it): a timer counts for the first time on the cycle after the one whose write
/// set START, and stops likewise one cycle after START is cleared.
pub const CIA_START_DELAY: u32 = 1;
/// ESTIMATE (the same notes, the only source stating it): a force load (CRx bit 4, or the high
/// byte written while the timer is stopped) moves the latch into the counter at the end of the
/// cycle after the write. That cycle the counter doesn't count.
pub const CIA_LOAD_DELAY: u32 = 1;
/// ESTIMATE (the 6526 datasheet doesn't say; the same notes, for the 6526, not the 6526A/8521):
/// the /IRQ pin goes low one cycle after the ICR's flag is set (the flag itself is readable on
/// the next cycle).
pub const CIA_IRQ_DELAY: u32 = 1;
/// ESTIMATE: the serial port in output mode sends a bit every two timer A underflows; after 8 bits
/// (16 underflows) the SP flag is set. Nothing is wired to the CNT/SP pins.
pub const CIA_SDR_UNDERFLOWS: u8 = 16;

/// The placeholder picture (`vic::text_picture`, until the VIC-II's sequencer draws the frame):
/// the 320x200 display window inside a border of these sizes.
pub const TEXT_BORDER_X: usize = 32;
pub const TEXT_BORDER_Y: usize = 36;
pub const TEXT_WIDTH: usize = 320 + 2 * TEXT_BORDER_X;
pub const TEXT_HEIGHT: usize = 200 + 2 * TEXT_BORDER_Y;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clocks_are_the_pal_crystals() {
        assert_eq!(17_734_475 / 18, CPU_HZ);
        assert_eq!(CYCLES_PER_FRAME, 19_656);
        // 50.12 frames a second
        assert_eq!(CPU_HZ * 100 / CYCLES_PER_FRAME, 5012);
        assert_eq!(CPU_HZ / TOD_HZ, 19_704);
        const { assert!(CIA_START_DELAY >= 1 && CIA_LOAD_DELAY >= 1 && CIA_IRQ_DELAY >= 1) };
    }
}
