//! Every cause a bus can give the 68000 for a wait (`Reply::Wait`), so `M68k::waiting` can be saved
//! as an index into CAUSES. The core's own first, then the Mega Drive's, then the Amiga's. A cause
//! missing here can't be saved: add it, after the others (the order is the snapshot format).

/// The cause shown while another master holds the bus.
pub const BUS_GRANTED: &str = "bus granted to DMA";
/// The cause shown while STOP waits for an interrupt or a trace.
pub const STOPPED: &str = "stopped";
/// The Mega Drive's (the texts as they were in genesis/m68k/mod.rs): an IACK cycle, answered
/// with VPA, waiting for the E clock.
pub const VPA: &str = "IACK answered with VPA: waiting for the E clock";
/// A write to the VDP's data port waiting for room in the FIFO.
pub const VDP_FIFO_FULL: &str = "VDP FIFO full";
/// A read of the VDP's data port waiting for the FIFO to empty and the read-ahead to read its word.
pub const VDP_READ: &str = "VDP read";
/// An access to ROM or work RAM waiting for a DRAM refresh.
pub const REFRESH: &str = "DRAM refresh (estimate)";
// The Amiga's: the DMA channel holding the colour clock the 68000 wanted, the CIAs' E clock, and
// an odd colour clock.
/// An Amiga chip-bus access waiting while bitplane DMA holds the even colour clock.
pub const BITPLANE_DMA: &str = "bitplane DMA";
/// An Amiga chip-bus access waiting while the copper holds the even colour clock.
pub const COPPER: &str = "copper";
/// An Amiga chip-bus access waiting while the blitter holds the even colour clock.
pub const BLITTER: &str = "blitter";
/// An Amiga chip-bus access waiting while sprite DMA holds the colour clock.
pub const SPRITE_DMA: &str = "sprite DMA";
/// An Amiga chip-bus access waiting while audio DMA holds the colour clock.
pub const AUDIO_DMA: &str = "audio DMA";
/// An Amiga chip-bus access waiting while Agnus refreshes chip RAM.
pub const CHIP_REFRESH: &str = "refresh";
/// An Amiga chip-bus access waiting while disk DMA holds the colour clock.
pub const DISK_DMA: &str = "disk DMA";
/// An Amiga CIA access or interrupt acknowledge waiting for the E clock.
pub const E_CLOCK: &str = "E clock";
/// An Amiga chip-bus access waiting for the first tick of a colour clock.
pub const CCK_START: &str = "colour clock";
// The Mega Drive's Z80 holding the 68000's bus, added after the Amiga's.
/// The cause the Mega Drive's bus gives while the Z80's bank window holds the 68000's bus.
pub const Z80_BANK: &str = "Z80 bank access";
/// The cause the Mega Drive's bus gives while a Z80 access to the VDP's ports ($7F00-$7F1F)
/// holds the 68000's bus.
pub const Z80_VDP_PORT: &str = "Z80 VDP port access";

// The Neo Geo's: the memories in the cartridge and the card slot, which can be slower than the 68000.
/// An access to the first MB of the P ROM, on a board with a slow one.
pub const P_ROM: &str = "P ROM";
/// An access to the P ROM's bank at $200000.
pub const P2_ROM: &str = "P2 ROM";
/// An access to the memory card.
pub const MEMORY_CARD: &str = "memory card";

/// Every cause, in the order the snapshot saves them; "test" is the test bus's (`testbus`).
#[rustfmt::skip]
pub const CAUSES: &[&str] = &[
    BUS_GRANTED, "test", STOPPED, VPA, VDP_FIFO_FULL, VDP_READ, REFRESH,
    BITPLANE_DMA, COPPER, BLITTER, SPRITE_DMA, AUDIO_DMA, CHIP_REFRESH, DISK_DMA, E_CLOCK, CCK_START,
    Z80_BANK, Z80_VDP_PORT, P_ROM, P2_ROM, MEMORY_CARD,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cause_is_listed_once() {
        let mut c = CAUSES.to_vec();
        c.sort();
        c.dedup();
        assert_eq!(c.len(), CAUSES.len());
        assert!(CAUSES.len() < 255, "saved as a byte, 0xFF for none");
    }

    #[test]
    fn the_mega_drive_s_causes_keep_their_places() {
        assert_eq!(&CAUSES[..7], &[BUS_GRANTED, "test", STOPPED, VPA, VDP_FIFO_FULL, VDP_READ, REFRESH]);
    }
}
