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

/// **The VIC-II's beam** (Bauer §3.4, the 6569's table). Its X coordinates, the ones the sprites
/// and the border unit compare against, run from 0 to $1F7 (504 a line) and cycle 1 begins at
/// $194: cycle `c` (1-63, Bauer's numbering) draws X = $194 + 8 (c - 1), wrapping at $1F8.
pub const FIRST_X: u16 = 0x194;
/// Where the X coordinates wrap: 63 cycles of 8 pixels.
pub const X_WRAP: u16 = 0x1F8;

/// **The frame buffer**: every pixel of every line, 504 x 312, one colour code (0-15) a byte. A
/// row is a raster line; its column 0 is cycle 1's first pixel (X = $194).
pub const FRAME_WIDTH: usize = 504;
pub const FRAME_HEIGHT: usize = 312;
/// **The visible area** (Bauer §3.4: 284 visible lines, the vertical blank from line 300 to line
/// 15; 403 visible pixels from X = $1E0): lines 16-299, and 403 pixels from X $1E0 (column 76) to
/// X $17A. (Bauer's table also gives $17C as the last visible X, which would make 405; the 403 is
/// kept.) The CLI's dump and the view crop the frame to it.
pub const VISIBLE_X: usize = (0x1E0 - FIRST_X) as usize;
pub const VISIBLE_Y: usize = 16;
pub const VISIBLE_WIDTH: usize = 403;
pub const VISIBLE_HEIGHT: usize = 284;

/// **The cycle table** (Bauer §3.6.3, the 6569; cycles 1-63). The badline range: a line from $30
/// to $F7 whose low 3 bits are YSCROLL, with DEN set on some cycle of line $30, is a badline.
pub const BADLINE_FIRST: u16 = 0x30;
pub const BADLINE_LAST: u16 = 0xF7;
/// On a badline, BA is low from cycle 12 (3 cycles before the first c-access) to cycle 54.
pub const BA_BADLINE_FIRST: u8 = 12;
/// The c-accesses (phase 2) on a badline.
pub const C_ACCESS_FIRST: u8 = 15;
pub const C_ACCESS_LAST: u8 = 54;
/// The g-accesses (phase 1), on every line.
pub const G_ACCESS_FIRST: u8 = 16;
pub const G_ACCESS_LAST: u8 = 55;
/// The five DRAM refreshes (phase 1).
pub const REFRESH_FIRST: u8 = 11;
pub const REFRESH_LAST: u8 = 15;
/// VC is loaded from VCBASE (and RC cleared on a badline) in cycle 14; RC is checked in cycle 58.
pub const VC_LOAD_CYCLE: u8 = 14;
pub const RC_CHECK_CYCLE: u8 = 58;
/// Sprite `n`'s p-access (phase 1) is in cycle `SPRITE_P_CYCLES[n]`; its three s-accesses are in
/// that cycle's phase 2 and both phases of the next.
pub const SPRITE_P_CYCLES: [u8; 8] = [58, 60, 62, 1, 3, 5, 7, 9];
/// BA goes low 3 cycles before the VIC-II takes phase 2 (the CPU may still finish up to 3 writes),
/// so AEC is the VIC's from BA's fourth low cycle.
pub const BA_TO_AEC: u8 = 3;
/// The sprite DMA checks (cycles 55 and 56), Y expansion's flip-flop flips in 55; MCBASE steps in
/// cycles 15 and 16; the display check in 58. ESTIMATE: the display also goes off in cycle 58 of a
/// line whose DMA is off, where Bauer's rule 8 turns it off with the DMA in cycle 16 (which would
/// cut a sprite's 21st line short at X $14; `vic::sprites`).
pub const SPRITE_DMA_CYCLES: [u8; 2] = [55, 56];
pub const MCBASE_CYCLES: [u8; 2] = [15, 16];
pub const SPRITE_DISPLAY_CYCLE: u8 = 58;
/// The raster compare runs in a line's first cycle, cycle 1; in line 0 a cycle later, in cycle 2,
/// which is also when RASTER goes from 311 to 0 (§3.12). ESTIMATE: Bauer's text says "cycle 0",
/// numbering his tables from 1; it is read as the first cycle, the one whose IRQ edge he takes as
/// the start of the line.
pub const RASTER_IRQ_CYCLE: u8 = 1;
pub const RASTER_IRQ_CYCLE_LINE0: u8 = 2;
/// The vertical border's comparisons in cycle 63 (Bauer §3.9).
pub const BORDER_CYCLE: u8 = 63;
/// The border's compare values (Bauer §3.9): the top and bottom lines for RSEL = 0 and 1, the left
/// and right X coordinates for CSEL = 0 and 1.
pub const BORDER_TOP: [u16; 2] = [0x37, 0x33];
pub const BORDER_BOTTOM: [u16; 2] = [0xF7, 0xFB];
pub const BORDER_LEFT: [u16; 2] = [0x1F, 0x18];
pub const BORDER_RIGHT: [u16; 2] = [0x14F, 0x158];
/// The graphics data sequencer's first pixel, X = $18 with XSCROLL 0, is the 5th of cycle 16's
/// (X $14-$1B), the cycle of its g-access: a byte fetched in a cycle starts `GFX_DELAY` + XSCROLL
/// pixels after that cycle's first. ESTIMATE: Bauer gives the X coordinates (the 40-column window
/// from $18) and a 12-pixel delay from fetch to the video output that the sprites share, but not
/// the pixel of the cycle; this only matters to mid-line register changes.
pub const GFX_DELAY: u16 = 4;

/// **The SID's audio sample**: every 22 cycles, the mean of the SID's output over them. 985,248 / 22
/// is 44,784 exactly.
pub const SAMPLE_CYCLES: u64 = 22;
pub const SAMPLE_RATE: u32 = 44_784;

/// **The SID's envelope rates** (`sid::envelope`): the cycles between two steps of the 15-bit rate
/// counter for each 4-bit attack, decay or release value. The 6581 datasheet gives the attack times
/// at a 1.0 MHz clock, 255 steps from 0 to 255: 2, 8, 16, 24, 38, 56, 68, 80, 100, 250, 500 ms, 0.8,
/// 1, 3, 5 and 8 s (decay and release take three times as long, through the exponential counter).
/// ESTIMATE: the periods are the ones described from the chip's die, which are those times / 255
/// within 2% except for rate 0 (9 cycles, the datasheet's 2 ms being 7.8).
pub const SID_RATE_PERIODS: [u16; 16] =
    [9, 32, 63, 95, 149, 220, 267, 313, 392, 977, 1954, 3126, 3907, 11720, 19532, 31251];
/// The rate counter is 15 bits: a period set below its count makes it run on to its last state
/// and wrap (the "ADSR delay bug"). ESTIMATE: published descriptions of the die make it a 15-bit
/// LFSR, 32,767 states, not a binary counter; modelled as a count whose last state, $7FFF, is
/// followed by 1 (0 is reached only by the reset on a step), so a wrap takes 32,767 cycles.
pub const SID_RATE_LAST: u16 = 0x7FFF;
/// **The exponential counter**: in the decay and the release, the envelope steps once every N
/// rate counter periods, N set when the level reaches one of these values (in either direction).
pub const SID_EXP_PERIODS: [(u8, u8); 7] = [(255, 1), (93, 2), (54, 4), (26, 8), (14, 16), (6, 30), (0, 1)];
/// ESTIMATE: a write-only register, read, gives the last byte written to the SID, which fades on
/// the chip as its bus's capacitance discharges; here it is kept for this many cycles (about 8 ms),
/// then reads 0. Descriptions of the 6581 put the fade at a few thousand cycles, unmeasured here.
pub const SID_BUS_FADE: u32 = 0x2000;
/// ESTIMATE: the output's coupling capacitor, a DC-blocking one-pole high-pass with a 10 ms time
/// constant (16 Hz), y = x - x' + R × y', R = 1 - 1 / (0.01 s × 44,784 Hz). No document gives the
/// C64's; the volume register's steps still pass (the $D418 digis).
pub const SID_DC_BLOCK_R: f64 = 1.0 - 1.0 / (0.01 * SAMPLE_RATE as f64);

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
        assert_eq!(SAMPLE_CYCLES * SAMPLE_RATE as u64, CPU_HZ, "44,784 Hz exactly");
    }

    /// The rate periods against the datasheet's attack times at 1.0 MHz (255 steps): within 2%,
    /// rate 0 apart (9 cycles a step is 2.3 ms, the datasheet's 2 ms rounded).
    #[test]
    fn the_sid_rates_are_the_datasheets_times() {
        let ms = [2.0, 8.0, 16.0, 24.0, 38.0, 56.0, 68.0, 80.0, 100.0, 250.0, 500.0, 800.0, 1e3, 3e3, 5e3, 8e3];
        for (rate, (&p, t)) in SID_RATE_PERIODS.iter().zip(ms).enumerate().skip(1) {
            let got = p as f64 * 255.0 / 1000.0;
            assert!((got / t - 1.0).abs() < 0.021, "rate {rate}: {got} ms, not {t}");
        }
        assert!(SID_RATE_PERIODS.iter().all(|&p| p > 0 && p <= SID_RATE_LAST));
    }

    #[test]
    fn the_beam_and_the_visible_area() {
        assert_eq!(FRAME_WIDTH as u64, CYCLES_PER_LINE * 8);
        assert_eq!(FRAME_HEIGHT as u64, LINES);
        assert_eq!(X_WRAP as usize, FRAME_WIDTH);
        // cycle 16, the first g-access's, is X $14-$1B: the window's first pixel, $18, is its 5th
        assert_eq!((FIRST_X + 15 * 8) % X_WRAP + GFX_DELAY, BORDER_LEFT[1]);
        // the visible area: lines 16-299, X $1E0 to $17A
        assert_eq!((VISIBLE_X, VISIBLE_Y + VISIBLE_HEIGHT), (76, 300));
        assert_eq!((FIRST_X as usize + VISIBLE_X + VISIBLE_WIDTH - 1) % X_WRAP as usize, 0x17A);
    }
}
