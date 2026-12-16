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
/// The tick of the E clock's period (0-9) on which a CIA access completes. ESTIMATE, unchanged:
/// no value of this and `E_MIN_WAIT` (0-9 by 4-8, tried) makes the VM agree with vAmiga v6.0b2
/// on blitter_line.s's first beam read (5 CCKs, one E period, early with every one) and on
/// copper.s's three handler positions at once; these stay where they were.
pub const E_SYNC: u64 = 9;
/// Fewest ticks a CIA access waits past DTACK's sample. ESTIMATE, unchanged (see `E_SYNC`).
pub const E_MIN_WAIT: u64 = 4;
/// Ticks between Paula's level changing and the 68000 seeing it on IPL. ESTIMATE (was 2): with
/// the copper's wake settled (`COPPER_WAKE`, 2 CCKs = 4 ticks earlier) 6 keeps copper.s's first
/// interrupt where vAmiga v6.0b2 has it ($8058); 2 put it at $8053. The interrupt's latency is
/// one E period off in copper.s's second and third checks ($8057, $8056 against vAmiga's $8058
/// and $8058; MAME 0.276 gives $80A8 $80A5 $80A6, FS-UAE 3.1.66 $8056 $8055 $8055): the VM, MAME
/// and FS-UAE sync the interrupt acknowledge to the E clock, vAmiga's positions do not move.
/// The value is fitted to that single figure (copper.s's first COPER start) and absorbs the
/// copper's earlier wake; the other interrupt latencies are unsettled (cpu_contention.s's VERTB
/// start is 1-2 CCKs off vAmiga), so a later reference check may move it.
pub const IPL_DELAY: u8 = 6;
/// CCKs between a WAIT matching and the copper's next fetch: 0, the fetch is in the CCK that
/// matches. ESTIMATE, matches vAmiga v6.0b2 (was 2): its DMA debugger shows the copper's fetches
/// at h $50, $52, $54, $56 after a WAIT for h $50 (the MOVE, then the next WAIT).
pub const COPPER_WAKE: u8 = 0;
/// CCKs after a BLTSIZE write before DMACONR's BBUSY reads set and the blit starts (the HRM
/// advises testing BBUSY twice: the first test can come too early). ESTIMATE, unchanged and
/// unsettled: blitter.s's first clear is polled 258 times here and in FS-UAE 3.1.66, 259 times in
/// vAmiga v6.0b2 (a sweep of the delay in Task 24 kept 1).
pub const BBUSY_DELAY: u8 = 1;
/// Ticks after power-on before the 68000 starts its reset sequence (the chipset runs from tick
/// 0). vAmiga v6.0b2 starts the 68000's first instruction at tick 70, after a start delay of 30
/// and the 40 clocks of the reset; the VM's 68000 takes 24 for the reset, so 46. ESTIMATE, matches
/// vAmiga v6.0b2 in the length of everything after it (blitter_line.s's star: 6,546 CCKs, as in
/// vAmiga), not in the first beam read, which is 5 CCKs early (VPOSR $E35A, vAmiga $E35F).
pub const CPU_START: u64 = 46;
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
// ESTIMATE: refresh's match vAmiga v6.0b2's DMA debugger ($E2, $01, $03, $05), and so do the
// bitplanes' and the blitter's slots between them; disk, audio and sprites are unchecked there
// (sprites.s's picture matches vAmiga's).
/// Memory refresh.
pub const REFRESH_SLOTS: [u16; 4] = [0xE2, 0x01, 0x03, 0x05];
/// Disk DMA (idle in this milestone).
pub const DISK_SLOTS: [u16; 3] = [0x07, 0x09, 0x0B];
/// Audio channels 0-3.
pub const AUDIO_SLOTS: [u16; 4] = [0x0D, 0x0F, 0x11, 0x13];
/// Sprite n fetches its two words at SPRITE_SLOT + 4n and SPRITE_SLOT + 4n + 2.
pub const SPRITE_SLOT: u16 = 0x15;
/// The first line on which sprite DMA runs: each sprite fetches its first control words here.
/// ESTIMATE: the line commonly given as the first with sprite DMA; unsettled (no program here
/// shows a sprite that high).
pub const SPRITE_FIRST_LINE: u16 = 0x19;
/// Low-res pixels from a sprite's HSTART to the pixel counter value of its first pixel: HSTART
/// $80 shows at the standard window's first pixel, $81 (the HRM's "128 + x").
/// ESTIMATE, matches vAmiga v6.0b2 against the bitplanes: sprites.s's and examples/amiga/
/// sprites.s's pictures differ from vAmiga's only in its last column.
pub const SPRITE_TO_PIXEL: u16 = 1;

/// Low-res pixels from the CCK a fetch unit starts on to the first pixel it shows:
/// HRM, "DDFSTRT = HSTART / 2 - 8.5" for low-res, so pixel = 2 * DDFSTRT + 17 (in DIW units).
/// ESTIMATE: the HRM's formula leaves the exact one-pixel phase open. Against the copper and the
/// sprites it matches vAmiga v6.0b2 (copper.s's picture differs in 4 pixels, sprites.s's only in
/// the last column); against the beam itself no screenshot can tell (unsettled).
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
