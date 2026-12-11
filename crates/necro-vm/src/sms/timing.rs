//! The Master System's and the Game Gear's clocks. One timeline cycle (a tick) is one Z80 T-state:
//! the master clock / 15. Every value names its source; a value no document settles is marked
//! ESTIMATE with the reason.

use super::options::Video;

/// Master clocks a second, NTSC: the 315-5124's crystal, 53.693175 MHz (15 × the NTSC colour
/// subcarrier, 3.579545 MHz; SMS Power's development notes, Charles MacDonald's msvdp.txt).
pub const MASTER_HZ_NTSC: u64 = 53_693_175;
/// Master clocks a second, PAL: 53.203424 MHz (12 × the PAL colour subcarrier, 4.43361875 MHz;
/// the same sources).
pub const MASTER_HZ_PAL: u64 = 53_203_424;
/// Master clocks per tick: the Z80 runs at master / 15, 3.579545 MHz NTSC, 3.546894 MHz PAL
/// (SMS Power).
pub const MCLK_PER_TICK: u32 = 15;
/// Master clocks per pixel: the VDP's pixel clock is master / 10 (msvdp.txt: 342 pixels in a line
/// of 3420 master clocks).
pub const MCLK_PER_PIXEL: u32 = 10;
/// Pixels per line, borders and blanking included (msvdp.txt).
pub const PIXELS_PER_LINE: u32 = 342;
/// Ticks per line: 342 × 10 / 15.
pub const TICKS_PER_LINE: u32 = PIXELS_PER_LINE * MCLK_PER_PIXEL / MCLK_PER_TICK;
/// Lines per frame, NTSC and PAL (msvdp.txt). The Game Gear is NTSC everywhere.
pub const LINES_NTSC: u32 = 262;
pub const LINES_PAL: u32 = 313;
/// Ticks per frame: 228 × 262 and 228 × 313.
pub const TICKS_PER_FRAME_NTSC: u64 = TICKS_PER_LINE as u64 * LINES_NTSC as u64;
pub const TICKS_PER_FRAME_PAL: u64 = TICKS_PER_LINE as u64 * LINES_PAL as u64;
/// Ticks per audio sample: the YM2413 takes the Z80's clock and makes a sample every 72 cycles
/// (Yamaha's YM2413 application manual: the sampling frequency is the clock / 72, 49.7 kHz from
/// 3.58 MHz). The PSG is mixed in at the same rate.
pub const SAMPLE_TICKS: u32 = 72;
/// Ticks per PSG step: the SN76489 divides its clock (the Z80's) by 16 (SMS Power's SN76489
/// notes).
pub const PSG_DIVIDER: u32 = 16;

/// The status register's bits 4-0 until a legacy mode's sprites set them (the fifth sprite's
/// number). ESTIMATE: msvdp.txt says the Master System's VDPs leave them as garbage; $1F (the last
/// sprite number, what a TMS9918 leaves after a line without a fifth sprite) is a choice, for Task
/// 26 to check against MAME.
pub const STATUS_LOW_START: u8 = 0x1F;

/// Lines per frame for `video`.
pub fn lines(video: Video) -> u32 {
    match video {
        Video::Ntsc => LINES_NTSC,
        Video::Pal => LINES_PAL,
    }
}

/// Ticks per frame for `video`.
pub fn ticks_per_frame(video: Video) -> u64 {
    match video {
        Video::Ntsc => TICKS_PER_FRAME_NTSC,
        Video::Pal => TICKS_PER_FRAME_PAL,
    }
}

/// The Z80's clock in Hz (the tick rate), rounded down.
pub fn cpu_hz(video: Video) -> u64 {
    match video {
        Video::Ntsc => MASTER_HZ_NTSC / MCLK_PER_TICK as u64,
        Video::Pal => MASTER_HZ_PAL / MCLK_PER_TICK as u64,
    }
}

/// The audio log's rate in Hz: the Z80's clock / 72, rounded to the nearest.
pub fn audio_rate(video: Video) -> u32 {
    let mclk = match video {
        Video::Ntsc => MASTER_HZ_NTSC,
        Video::Pal => MASTER_HZ_PAL,
    };
    let per = (MCLK_PER_TICK * SAMPLE_TICKS) as u64;
    ((mclk + per / 2) / per) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_228_t_states_and_a_frame_as_the_spec_says() {
        assert_eq!(TICKS_PER_LINE, 228);
        assert_eq!(PIXELS_PER_LINE * MCLK_PER_PIXEL, TICKS_PER_LINE * MCLK_PER_TICK, "a whole number of ticks");
        assert_eq!(ticks_per_frame(Video::Ntsc), 59_736);
        assert_eq!(ticks_per_frame(Video::Pal), 71_364);
        assert_eq!((lines(Video::Ntsc), lines(Video::Pal)), (262, 313));
    }

    #[test]
    fn the_clocks() {
        assert_eq!(cpu_hz(Video::Ntsc), 3_579_545);
        assert_eq!(cpu_hz(Video::Pal), 3_546_894);
        assert_eq!(audio_rate(Video::Ntsc), 49_716);
        assert_eq!(audio_rate(Video::Pal), 49_262);
        assert_eq!(SAMPLE_TICKS % PSG_DIVIDER, 8, "a PSG step doesn't divide a sample: the mix averages");
    }
}
