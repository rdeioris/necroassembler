//! The Apple II's timing constants, from Sather's *Understanding the Apple II* (chapter 3, "Timing
//! Generation and the Video Scanner"; chapter 5, "RAM in the Apple II"; chapter 8, "Video
//! Generation") unless an `ESTIMATE` says otherwise. MAME can't run the Apple II without Apple's
//! ROM, so none of them is checked by a run.
//!
//! - The 14.31818 MHz oscillator (14M) makes the 7M dot clock, the 3.58 MHz colour reference and
//!   the CPU cycle: 14 14M clocks, except the line's **long cycle**, 16. A line is 64 × 14 + 16 =
//!   912 14M clocks = 228 colour reference periods, a whole number, so every line starts in the same
//!   colour phase (65 cycles of 3.5 periods would alternate it). The CPU's mean clock is
//!   14,318,180 × 65 / 912 = 1,020,484 Hz.
//! - **The horizontal counter** (H0-H5 and HPE') has 65 states: $00, then $40-$7F. State $00, with
//!   HPE' low, is the long cycle; it presets the counter to $40. Picture is output from state $58
//!   (1011000) to $7F: 40 columns; the 25 states $00 and $40-$57 are horizontal blanking (HBL).
//! - **The vertical counter** (VA-VC, V0-V5) has 262 states, $FA-$1FF: it counts when the
//!   horizontal counter goes from $7F to $00 (the line starts with its long cycle) and presets to
//!   $FA after $1FF. Lines $100-$1BF are the 192 of the picture; V4 and V3 both set ($1C0-$1FF and
//!   $FA-$FF, 70 lines) is vertical blanking (VBL). A frame is 65 × 262 = 17,030 cycles.

/// The CPU's mean clock: 14,318,180 × 65 / 912.
pub const CPU_HZ: u64 = 1_020_484;
/// CPU cycles a line (the long one included).
pub const CYCLES_PER_LINE: u64 = 65;
/// Lines a frame.
pub const LINES: u64 = 262;
/// CPU cycles a frame.
pub const CYCLES_PER_FRAME: u64 = CYCLES_PER_LINE * LINES;
/// 14M clocks in a normal cycle and in the long one.
pub const CLOCKS_14M: u64 = 14;
pub const LONG_CLOCKS_14M: u64 = 16;

/// The horizontal counter's long state, and its first and last ordinary ones.
pub const H_LONG: u8 = 0x00;
pub const H_FIRST: u8 = 0x40;
pub const H_LAST: u8 = 0x7F;
/// The first displayed horizontal state.
pub const H_VISIBLE: u8 = 0x58;
/// The vertical counter's preset and last state.
pub const V_FIRST: u16 = 0xFA;
pub const V_LAST: u16 = 0x1FF;
/// The first displayed line, and the first one of VBL after them.
pub const V_VISIBLE: u16 = 0x100;
pub const V_BLANK: u16 = 0x1C0;

/// The picture: 40 bytes a line (280 dots of 7, 560 14M clocks), 192 lines.
pub const COLUMNS: usize = 40;
pub const ROWS: usize = 192;
/// Dots of 14M a line, as the view draws them.
pub const DOTS: usize = 560;

/// ESTIMATE (no document gives it; a real machine powers on anywhere): the scanner starts at the
/// long cycle of the first line of vertical blanking, so the first frame ends after exactly
/// `CYCLES_PER_FRAME` cycles.
pub const POWER_ON_H: u8 = H_LONG;
pub const POWER_ON_V: u16 = V_BLANK;

/// ESTIMATE: the flashing characters' rate. Sather (chapter 8) names a "2 Hz text flasher", a 555
/// timer free of the video timing; here it changes every 16 frames (1.87 Hz), in step with them.
pub const FLASH_FRAMES: u64 = 16;

/// An audio sample every 23 cycles: 1,020,484 / 23 = 44,368.9 Hz, played at the spec's 44,370 Hz
/// (0.003% fast, far below what an ear tells).
pub const SAMPLE_CYCLES: u64 = 23;
pub const SAMPLE_RATE: u32 = 44_370;
/// The speaker's level, in sample units, either side of 0.
pub const SPEAKER_AMPLITUDE: i32 = 12_000;
/// ESTIMATE: the DC-blocking high-pass the speaker's output goes through, y = x - x' + R × y',
/// R = 65,389 / 65,536 (a time constant of 10 ms at 44,370 Hz: a held speaker fades in a few tens
/// of milliseconds). The real one is the speaker's coupling capacitor and the cone; no document
/// gives its time constant.
pub const DC_BLOCK_R: i32 = 65_389;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_cycle_keeps_the_colour_phase_and_makes_the_clock() {
        let line_14m = (CYCLES_PER_LINE - 1) * CLOCKS_14M + LONG_CLOCKS_14M;
        assert_eq!(line_14m, 912);
        assert_eq!(line_14m % 4, 0, "a whole number of colour periods (4 14M clocks each)");
        assert_eq!(14_318_180 * CYCLES_PER_LINE / line_14m, CPU_HZ);
        assert_eq!(CYCLES_PER_FRAME, 17_030);
        assert_eq!(V_LAST - V_FIRST + 1, LINES as u16);
        assert_eq!((H_LAST - H_FIRST) as u64 + 2, CYCLES_PER_LINE);
        assert_eq!((H_LAST - H_VISIBLE + 1) as usize, COLUMNS);
        assert_eq!((V_BLANK - V_VISIBLE) as usize, ROWS);
        assert_eq!(CPU_HZ / SAMPLE_CYCLES, 44_368, "44,368.9 Hz");
        assert!(SAMPLE_RATE as u64 * SAMPLE_CYCLES - CPU_HZ < 30, "within 30 cycles of a second");
        let r = DC_BLOCK_R as f64 / 65_536.0;
        let tau = -1.0 / (SAMPLE_RATE as f64 * r.ln());
        assert!((tau - 0.010).abs() < 0.0005, "{tau}");
    }
}
