//! The system latch ($3A0001-$3A001F, odd): a write's address chooses one of eight switches (bits 3-1) and its
//! new position (bit 4); the data is ignored. A reset puts all eight at 0 (it is a 74HC259).

/// A switch's bit in `Latch::bits`.
pub const SHADOW: u8 = 0;
pub const CART_VECTORS: u8 = 1;
pub const CARD_LOCK1: u8 = 2;
pub const CARD_UNLOCK2: u8 = 3;
pub const CARD_NORMAL: u8 = 4;
pub const CART_ROMS: u8 = 5;
pub const SRAM_UNLOCK: u8 = 6;
pub const PALETTE1: u8 = 7;

/// The registers' names, by address: the eight that clear a switch, then the eight that set it.
pub const NAMES: [&str; 16] = [
    "NOSHADOW",
    "SWPBIOS",
    "CRDUNLOCK1",
    "CRDLOCK2",
    "CRDREGSEL",
    "BRDFIX",
    "SRAMLOCK",
    "PALBANK0",
    "SHADOW",
    "SWPROM",
    "CRDLOCK1",
    "CRDUNLOCK2",
    "CRDNORMAL",
    "CRTFIX",
    "SRAMUNLOCK",
    "PALBANK1",
];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Latch {
    pub bits: u8,
}

impl Latch {
    /// A write at `addr`: the register's number in `NAMES`.
    pub fn write(&mut self, addr: u32) -> u8 {
        let bit = (addr >> 1 & 7) as u8;
        let set = (addr >> 4 & 1) as u8;
        self.bits = self.bits & !(1 << bit) | set << bit;
        set << 3 | bit
    }

    pub fn on(self, bit: u8) -> bool {
        self.bits >> bit & 1 != 0
    }

    /// Writes reach the memory card: neither lock holds.
    pub fn card_unlocked(self) -> bool {
        !self.on(CARD_LOCK1) && self.on(CARD_UNLOCK2)
    }
}

/// What the switches chosen do, for the `system` lane.
pub fn effect(n: u8) -> &'static str {
    [
        "the picture at its full brightness",
        "the vectors from the system ROM",
        "the card's first lock off",
        "the card's second lock on",
        "the card's registers",
        "the board's fix tiles and sound program",
        "backup RAM locked",
        "palette bank 0",
        "the picture darkened",
        "the vectors from the cartridge",
        "the card's first lock on",
        "the card's second lock off",
        "the card's memory",
        "the cartridge's fix tiles and sound program",
        "backup RAM unlocked",
        "palette bank 1",
    ][n as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_address_moves_one_switch() {
        for (k, name) in NAMES.iter().enumerate() {
            let addr = 0x3A_0001 | (k as u32 & 7) << 1 | (k as u32 >> 3) << 4;
            let mut l = Latch { bits: if k < 8 { 0xFF } else { 0 } };
            assert_eq!(l.write(addr) as usize, k, "{name} at {addr:06X}");
            assert_eq!(l.bits, if k < 8 { !(1 << k) } else { 1 << (k - 8) }, "{name}");
        }
        let mut l = Latch::default();
        l.write(0x3A_001F);
        assert!(l.on(PALETTE1), "$3A001F is bank 1");
        l.write(0x3A_000F);
        assert!(!l.on(PALETTE1), "$3A000F is bank 0");
    }

    #[test]
    fn the_card_has_two_locks() {
        let mut l = Latch::default();
        assert!(!l.card_unlocked(), "locked after a reset");
        l.write(0x3A_0017);
        assert!(l.card_unlocked());
        l.write(0x3A_0015);
        assert!(!l.card_unlocked());
        l.write(0x3A_0005);
        assert!(l.card_unlocked());
        l.write(0x3A_0007);
        assert!(!l.card_unlocked());
    }
}
