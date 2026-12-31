//! The Neo Geo's clocks. One timeline cycle (a tick) is one 68000 clock, two master clocks (mclk);
//! the video chip, the Z80 and the YM2610 all divide the same master clock (NeoGeo Development
//! Wiki, Clock and Display timing). A figure no document gives is an ESTIMATE, with its reason.

use super::options::Model;

/// Ticks of a pixel (4 mclk).
pub const TICKS_PER_PIXEL: u32 = 2;
/// Pixels of a line: 28 of sync, 28 of back porch, 320 of picture, 8 of front porch.
pub const PIXELS: u32 = 384;
/// The line's first pixel of picture.
pub const FIRST_PIXEL: u32 = 56;
/// The picture's width.
pub const WIDTH: u32 = 320;
pub const LINES: u32 = 264;
pub const TICKS_PER_LINE: u32 = PIXELS * TICKS_PER_PIXEL;
pub const TICKS_PER_FRAME: u64 = TICKS_PER_LINE as u64 * LINES as u64;
/// The raster counter on a frame's first line (the vertical sync's); it counts to $1FF.
pub const FIRST_RASTER: u16 = 0x0F8;
/// The raster counter's values on the picture's first line and on the first line after it.
pub const FIRST_VISIBLE: u16 = 0x110;
pub const FIRST_BLANK: u16 = 0x1F0;

/// Ticks of a Z80 T-state (6 mclk).
pub const TICKS_PER_T: u32 = 3;
/// Ticks of a slot of the YM2610's FM pipeline: 6 of its clocks (mclk / 3).
pub const TICKS_PER_SLOT: u32 = 9;
/// Ticks between two audio samples: 144 of the YM2610's clocks.
pub const TICKS_PER_SAMPLE: u32 = 216;

/// Ticks of one round of the LSPC's VRAM slots (16 mclk): 96 rounds a line, one a sprite rendered.
pub const TICKS_PER_ROUND: u32 = 8;
/// The tick of a round on which the slow VRAM's 68000 slot ends: the third of its four 4 mclk slots.
pub const SLOW_CPU_SLOT: u32 = 5;
/// The tick on which the fast VRAM's 68000 slot, the round's last, ends.
pub const FAST_CPU_SLOT: u32 = 7;
/// Ticks an access waits in the LSPC before a slot can serve it. ESTIMATE: SNK asks for 12 clocks between
/// two writes, a round is 8, and the 4 left are what the slot must see before it starts.
pub const VRAM_SYNC: u64 = 4;
/// SNK's least 68000 clocks between VRAM accesses (the wiki's VRAM page): from an address or a data write to
/// a read, from a data write to a new address, and from a data write to the next.
pub const VRAM_GAP: u64 = 16;
pub const VRAM_WRITE_GAP: u64 = 12;

/// Wait clocks of the P ROM's two areas. The cartridge's ROMWAIT and PWAIT pins choose 0 or 1, and 0 to 2.
/// ESTIMATE: no wait in the first, one in the banks; many boards tie every pin for full speed, and we have no
/// board to ask.
pub const P1_WAIT: u8 = 0;
pub const P2_WAIT: u8 = 1;
/// Wait clocks of the memory card (the wiki's Wait cycle page).
pub const CARD_WAIT: u8 = 2;
/// Wait clocks of an interrupt acknowledge, answered with VPA and so tied to the E clock. ESTIMATE: the
/// shortest such cycle, as on the Mega Drive.
pub const IACK_VPA_WAIT: u8 = 6;

/// Ticks the watchdog lets go by without a write to REG_DIPSW. ESTIMATE: 3,244,030 mclk, about 8 frames
/// (mvstech.txt's figure for the reset's length, which the wiki marks unverified; it also tells of a 128 ms
/// loop that sometimes resets). MAME 0.276's is the same.
pub const WATCHDOG_TICKS: u64 = 3_244_030 / 2;

/// The master clock, in Hz.
pub fn master_hz(model: Model) -> u32 {
    match model {
        Model::Aes => 24_167_829,
        Model::Mvs => 24_000_000,
    }
}

/// Audio samples a second.
pub fn audio_rate(model: Model) -> u32 {
    let per_sample = TICKS_PER_SAMPLE * 2;
    (master_hz(model) + per_sample / 2) / per_sample
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clocks_agree() {
        assert_eq!(TICKS_PER_LINE, 768);
        assert_eq!(TICKS_PER_FRAME, 202_752);
        assert_eq!(FIRST_RASTER as u32 + LINES, 0x200, "the raster counter ends at $1FF");
        assert_eq!(TICKS_PER_LINE / TICKS_PER_ROUND, 96);
        assert_eq!(TICKS_PER_SLOT * 24, TICKS_PER_SAMPLE);
        assert_eq!((audio_rate(Model::Mvs), audio_rate(Model::Aes)), (55_556, 55_944));
    }
}
