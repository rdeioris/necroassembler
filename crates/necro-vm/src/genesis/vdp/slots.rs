//! The VDP's access slots: what the VDP does with VRAM in each 2-pixel slot of a line.
//!
//! The VDP's memory is busy drawing most of the time: in each slot it fetches a plane's name
//! table entries or patterns, a sprite's attributes or patterns, the H-scroll values, or lets
//! the DRAM refresh. Only the external slots are left to the 68000's side: the FIFO drains one
//! entry's byte or word in each, and the read-ahead reads in one when the FIFO is empty. In an
//! active line with the display on there are few of them (16 in H32, 18 in H40); in vertical
//! blanking or with the display off almost every slot is external (167 and 205).
//!
//! The tables are in `timing.rs`, with where their counts and positions come from (the positions
//! are an ESTIMATE). Slot `n` starts at pixel `2n`, so the slot always follows the pixel counter,
//! even when H32 and H40 switch in the middle of a line: past the end of the narrower table
//! (after a switch from H40 to H32) there is no slot until the counter wraps.

use crate::genesis::timing::{H32_ACTIVE_SLOTS, H40_ACTIVE_SLOTS};

/// What the VDP does in a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The 68000's side: a FIFO entry drained, or the read-ahead.
    External,
    /// DRAM refresh.
    Refresh,
    /// A plane's name table entries (two cells).
    Name,
    /// A plane's pattern data (a cell's row).
    Pattern,
    /// A sprite's attributes or a row of its pattern.
    Sprite,
    /// The line's H-scroll values.
    HScroll,
    /// Nothing: past the end of the table after a switch from H40 to H32.
    Idle,
}

impl Slot {
    /// Its name on the `slots` lane.
    pub fn name(self) -> &'static str {
        match self {
            Slot::External => "external",
            Slot::Refresh => "refresh",
            Slot::Name => "name",
            Slot::Pattern => "pattern",
            Slot::Sprite => "sprite",
            Slot::HScroll => "H-scroll",
            Slot::Idle => "idle",
        }
    }
}

/// A blanking line: every slot external but the refresh ones, which stay where the active line has
/// them.
const fn blank<const N: usize>(active: &[Slot; N]) -> [Slot; N] {
    let mut t = [Slot::External; N];
    let mut i = 0;
    while i < N {
        if matches!(active[i], Slot::Refresh) {
            t[i] = Slot::Refresh;
        }
        i += 1;
    }
    t
}

const H32_BLANK_SLOTS: [Slot; 171] = blank(&H32_ACTIVE_SLOTS);
const H40_BLANK_SLOTS: [Slot; 210] = blank(&H40_ACTIVE_SLOTS);

/// What the VDP does in each slot (a slot is 2 pixels) of a line: H32 has 171, H40 has 210.
/// `active` is a line of the active display with the display on.
pub fn table(h40: bool, active: bool) -> &'static [Slot] {
    match (h40, active) {
        (false, true) => &H32_ACTIVE_SLOTS,
        (false, false) => &H32_BLANK_SLOTS,
        (true, true) => &H40_ACTIVE_SLOTS,
        (true, false) => &H40_BLANK_SLOTS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_slots_per_line_match_the_documented_dma_bandwidth() {
        // Sega Retro's DMA table: bytes a line of 68000-to-VRAM DMA: H32 16 active / 167 blank,
        // H40 18 active / 205 blank. Each external slot moves one VRAM byte.
        let ext = |h40, active| table(h40, active).iter().filter(|s| **s == Slot::External).count();
        assert_eq!(ext(false, true), 16);
        assert_eq!(ext(false, false), 167);
        assert_eq!(ext(true, true), 18);
        assert_eq!(ext(true, false), 205);
        assert_eq!(table(false, true).len(), 171);
        assert_eq!(table(true, true).len(), 210);
    }

    #[test]
    fn the_active_tables_fetch_what_a_line_draws() {
        let count = |h40, s| table(h40, true).iter().filter(|&&k| k == s).count();
        // H32: 17 columns of 2 cells, 16 sprites and 32 sprite pattern rows, 4 refresh
        assert_eq!(
            [Slot::Name, Slot::Pattern, Slot::Sprite, Slot::HScroll, Slot::Refresh].map(|s| count(false, s)),
            [34, 68, 48, 1, 4]
        );
        // H40: 21 columns, 20 sprites and 40 sprite pattern rows, 5 refresh
        assert_eq!(
            [Slot::Name, Slot::Pattern, Slot::Sprite, Slot::HScroll, Slot::Refresh].map(|s| count(true, s)),
            [42, 84, 60, 1, 5]
        );
        for h40 in [false, true] {
            let (a, b) = (table(h40, true), table(h40, false));
            for (i, s) in a.iter().enumerate() {
                assert_eq!(*s == Slot::Refresh, b[i] == Slot::Refresh, "refresh at slot {i} in both");
            }
        }
    }
}
