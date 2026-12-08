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
/// The tick of the E clock's period (0-9) on which a CIA access completes. ESTIMATE: vAmiga.
pub const E_SYNC: u64 = 9;
/// Fewest ticks a CIA access waits past DTACK's sample. ESTIMATE: vAmiga.
pub const E_MIN_WAIT: u64 = 4;
/// Ticks between Paula's level changing and the 68000 seeing it on IPL. ESTIMATE: vAmiga.
pub const IPL_DELAY: u8 = 2;
/// CCKs between a WAIT matching and the copper's next fetch. ESTIMATE: vAmiga.
pub const COPPER_WAKE: u8 = 2;
/// CCKs after a BLTSIZE write before DMACONR's BBUSY reads set and the blit starts (the HRM
/// advises testing BBUSY twice: the first test can come too early). ESTIMATE: vAmiga.
pub const BBUSY_DELAY: u8 = 1;
/// Ticks per output sample: 7,093,790 / 161 = 44,061 Hz.
pub const SAMPLE_TICKS: u64 = 161;
/// Chip RAM.
pub const CHIP_RAM: usize = 512 * 1024;
/// A chip-RAM pointer (the copper's, the blitter's, bitplanes', sprites', audio's): 512 KB,
/// word-aligned.
pub const CHIP_MASK: u32 = 0x7_FFFE;
/// The slot map: one byte per CCK of a long frame.
pub const SLOT_MAP: usize = CCKS_PER_LINE as usize * LINES_LONG as usize;
/// Lines 0-25 are the vertical blank (the line lane's "vblank" runs).
pub const VBLANK_LINES: u16 = 26;

// The fixed slots (HRM Figure 6-9, "DMA time slot allocation"), as horizontal positions in CCKs.
// ESTIMATE until Task 24, which checks them against vAmiga.
/// Memory refresh.
pub const REFRESH_SLOTS: [u16; 4] = [0xE2, 0x01, 0x03, 0x05];
/// Disk DMA (idle in this milestone).
pub const DISK_SLOTS: [u16; 3] = [0x07, 0x09, 0x0B];
/// Audio channels 0-3.
pub const AUDIO_SLOTS: [u16; 4] = [0x0D, 0x0F, 0x11, 0x13];
/// Sprite n fetches its two words at SPRITE_SLOT + 4n and SPRITE_SLOT + 4n + 2.
pub const SPRITE_SLOT: u16 = 0x15;
/// The first line on which sprite DMA runs: each sprite fetches its first control words here.
/// ESTIMATE: vAmiga (Task 24): the line commonly given as the first with sprite DMA.
pub const SPRITE_FIRST_LINE: u16 = 0x19;
/// Low-res pixels from a sprite's HSTART to the pixel counter value of its first pixel: HSTART
/// $80 shows at the standard window's first pixel, $81 (the HRM's "128 + x").
/// ESTIMATE: vAmiga (Task 24): the exact phase of Denise's horizontal comparison.
pub const SPRITE_TO_PIXEL: u16 = 1;

/// Low-res pixels from the CCK a fetch unit starts on to the first pixel it shows:
/// HRM, "DDFSTRT = HSTART / 2 - 8.5" for low-res, so pixel = 2 * DDFSTRT + 17 (in DIW units).
/// ESTIMATE: vAmiga (Task 24): the HRM's formula leaves the exact one-pixel phase open.
pub const DDF_TO_PIXEL: u16 = 17;
/// Low-res pixels from a BPL1DAT write to the first pixel it shows (with no scroll): plane 1 is
/// fetched on a low-res unit's last CCK, 7 CCKs (14 pixels) after the unit starts. The same delay
/// gives the HRM's high-res "DDFSTRT = HSTART / 2 - 4.5", where plane 1 is 3 CCKs into the unit.
pub const BPLDAT_TO_PIXEL: u16 = DDF_TO_PIXEL - 14;
/// The frame buffer: low-res pixel positions FRAME_X0.. (in DIW units) and lines FRAME_Y0..,
/// two high-res columns per low-res pixel and two rows per line.
pub const FRAME_X0: u16 = 0x3C;
pub const FRAME_LORES: usize = 400;
pub const FRAME_Y0: u16 = 0x1A;
pub const FRAME_LINES: usize = 286;
pub const FRAME_W: usize = FRAME_LORES * 2;
pub const FRAME_H: usize = FRAME_LINES * 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clocks_agree() {
        assert_eq!(TICKS_PER_LINE, CCKS_PER_LINE as u64 * TICKS_PER_CCK);
        assert_eq!(TICKS_PER_FRAME, LINES_LONG as u64 * TICKS_PER_LINE);
        assert_eq!(CPU_HZ / E_DIV, 709_379);
        assert_eq!((CPU_HZ + SAMPLE_TICKS / 2) / SAMPLE_TICKS, 44_061, "rounded");
        assert_eq!(SLOT_MAP, 227 * 313);
        // the high-res formula, HSTART = 2 * DDFSTRT + 9, from plane 1's place in a high-res unit
        assert_eq!(2 * 3 + BPLDAT_TO_PIXEL, 9);
        assert_eq!(FRAME_Y0 as usize + FRAME_LINES, LINES_SHORT as usize);
    }
}
