//! The Sega mapper and the cartridge RAM (SMS Power's Mappers page).
//!
//! | Addresses   | What the cartridge answers                                                |
//! |-------------|---------------------------------------------------------------------------|
//! | $0000-$03FF | ROM bank 0, always (the reset and interrupt vectors)                      |
//! | $0400-$3FFF | slot 0: the bank in $FFFD (its last 15 KB)                                |
//! | $4000-$7FFF | slot 1: the bank in $FFFE                                                 |
//! | $8000-$BFFF | slot 2: the bank in $FFFF, or with $FFFC bit 3 the cartridge RAM's bank $FFFC bit 2 picks |
//! | $C000-$FFFF | nothing, or with $FFFC bit 4 the cartridge RAM's first 16 KB              |
//!
//! - A bank number is taken modulo the ROM's size in 16 KB banks, the size rounded up to a power of
//!   two (as a cartridge's address lines decode it: SMS Power notes that the mappers' extra bank
//!   bits mirror on a power-of-two ROM). A bank past the ROM's end reads $FF.
//! - $FFFC (control): bit 7 lets writes reach the ROM, where they do nothing (no flash); bit 4 maps
//!   the cartridge RAM over $C000-$FFFF; bit 3 maps it into slot 2; bit 2 picks which 16 KB bank of
//!   it slot 2 shows. Bits 1-0, the bank shift, are not emulated: SMS Power knows no software that
//!   uses them and calls their behaviour undefined on most ROM sizes.
//! - **Which cartridge RAM at $C000.** SMS Power says bit 4 maps "RAM" over the console's RAM and
//!   that bit 2 picks the bank "only for slot 2"; it doesn't say which 16 KB appears. Here it is
//!   the first 16 KB, whatever bit 2 says (bit 2 is slot 2's alone), one 16 KB bank filling the
//!   16 KB range without a mirror.
//! - The registers are written through: a write to $FFFC-$FFFF sets the register and writes the
//!   memory under it; a read gives that memory. The register takes the write whatever port $3E
//!   says (the mapper is on the cartridge's side of the bus and watches every write).
//! - A ROM of 48 KB or less has no mapper: $0000-$BFFF is the ROM as it is and the registers
//!   change nothing (their values are still kept, for the state).
//! - The cartridge RAM is 32 KB, always there.

use crate::{Component, Reader, Writer};

/// A ROM bank, and a cartridge RAM bank.
pub const BANK: usize = 0x4000;
/// The cartridge RAM's size.
pub const CART_RAM_SIZE: usize = 2 * BANK;
/// The largest ROM without a mapper.
pub const NO_MAPPER: usize = 48 * 1024;

/// Where an address's byte comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// The ROM, at this offset in the file (it may be past the ROM's end: the byte is $FF).
    Rom(u32),
    /// The console's RAM, at this offset in its 8 KB.
    Ram(u16),
    /// The cartridge RAM, at this offset in its 32 KB.
    CartRam(u16),
    /// Nothing: a device port $3E disabled, or the cartridge's empty $C000-$FFFF.
    #[default]
    None,
}

impl Source {
    /// The ROM bank of a ROM offset.
    pub fn bank(self) -> Option<u32> {
        match self {
            Source::Rom(o) => Some(o / BANK as u32),
            _ => None,
        }
    }

    pub fn save(self, w: &mut Writer) {
        let (tag, v) = match self {
            Source::Rom(o) => (0, o),
            Source::Ram(o) => (1, o as u32),
            Source::CartRam(o) => (2, o as u32),
            Source::None => (3, 0),
        };
        w.u8(tag);
        w.u32(v);
    }

    pub fn restore(r: &mut Reader) -> Source {
        let tag = r.u8();
        let v = r.u32();
        match tag {
            0 => Source::Rom(v),
            1 => Source::Ram(v as u16),
            2 => Source::CartRam(v as u16),
            _ => Source::None,
        }
    }
}

/// The mapper's registers and what the cartridge is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapper {
    /// $FFFC-$FFFF as last written: control, slot 0, slot 1, slot 2.
    pub regs: [u8; 4],
    /// The cartridge has a mapper: its ROM is over 48 KB.
    pub present: bool,
    /// The 16 KB banks the cartridge decodes: the ROM's size rounded up to a power of two.
    pub banks: u32,
}

impl Mapper {
    pub fn new(rom_len: usize) -> Mapper {
        let banks = rom_len.div_ceil(BANK).max(1).next_power_of_two() as u32;
        Mapper { regs: [0; 4], present: rom_len > NO_MAPPER, banks }
    }

    /// The bank slot `n` (0-2) shows.
    pub fn slot_bank(&self, n: usize) -> u32 {
        self.regs[1 + n] as u32 % self.banks
    }

    /// The cartridge RAM's bank in slot 2, if it is mapped there.
    pub fn ram_in_slot2(&self) -> Option<u16> {
        (self.present && self.regs[0] & 0x08 != 0).then_some((self.regs[0] >> 2 & 1) as u16)
    }

    /// The cartridge RAM is mapped over $C000-$FFFF.
    pub fn ram_over_c000(&self) -> bool {
        self.present && self.regs[0] & 0x10 != 0
    }

    /// What the cartridge answers at `addr` (port $3E aside): `None` at $C000-$FFFF unless its RAM
    /// is mapped there.
    pub fn cart(&self, addr: u16) -> Source {
        let a = addr as u32;
        if !self.present {
            return if addr < 0xC000 { Source::Rom(a) } else { Source::None };
        }
        let bank = BANK as u32;
        match addr {
            0x0000..=0x03FF => Source::Rom(a),
            0x0400..=0x3FFF => Source::Rom(self.slot_bank(0) * bank + a),
            0x4000..=0x7FFF => Source::Rom(self.slot_bank(1) * bank + a - 0x4000),
            0x8000..=0xBFFF => match self.ram_in_slot2() {
                Some(b) => Source::CartRam(b * BANK as u16 + (addr - 0x8000)),
                None => Source::Rom(self.slot_bank(2) * bank + a - 0x8000),
            },
            _ if self.ram_over_c000() => Source::CartRam(addr - 0xC000),
            _ => Source::None,
        }
    }

    /// A write to $FFFC + `n`: the register takes it. Returns the `mapper` lane's text.
    pub fn write(&mut self, n: usize, v: u8) -> String {
        self.regs[n] = v;
        let what = if n == 0 {
            let mut parts = vec![];
            match v & 0x08 {
                0 => parts.push("ROM in slot 2".to_string()),
                _ => parts.push(format!("cartridge RAM bank {} at $8000", v >> 2 & 1)),
            }
            if v & 0x10 != 0 {
                parts.push("cartridge RAM at $C000".into());
            }
            if v & 0x80 != 0 {
                parts.push("ROM writes enabled (they do nothing)".into());
            }
            if v & 0x03 != 0 {
                parts.push(format!("bank shift {} (not emulated)", v & 3));
            }
            format!("control = {v:02X}h: {}", parts.join(", "))
        } else {
            let slot = n - 1;
            let bank = self.slot_bank(slot);
            if bank != v as u32 {
                format!("slot {slot} = bank {v} (bank {bank}: the ROM has {} banks)", self.banks)
            } else {
                format!("slot {slot} = bank {v}")
            }
        };
        if self.present {
            what
        } else {
            format!("{what}: ignored, no mapper on a ROM of 48 KB or less")
        }
    }
}

impl Component for Mapper {
    /// The registers; what the cartridge is comes from the ROM.
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: usize = 1024;

    fn mapper(rom_len: usize, regs: [u8; 4]) -> Mapper {
        Mapper { regs, ..Mapper::new(rom_len) }
    }

    #[test]
    fn the_rom_is_rounded_up_to_a_power_of_two_in_banks() {
        assert_eq!(Mapper::new(512 * K).banks, 32);
        assert_eq!(Mapper::new(80 * K).banks, 8, "5 banks decode as 8");
        assert_eq!(Mapper::new(64 * K).banks, 4);
        assert_eq!(Mapper::new(1).banks, 1);
        assert!(Mapper::new(64 * K).present && Mapper::new(48 * K + 1).present);
        assert!(!Mapper::new(48 * K).present && !Mapper::new(32 * K).present);
    }

    #[test]
    fn the_first_kb_is_always_bank_0() {
        let m = mapper(512 * K, [0, 7, 8, 9]);
        assert_eq!(m.cart(0x0000), Source::Rom(0));
        assert_eq!(m.cart(0x03FF), Source::Rom(0x3FF));
        assert_eq!(m.cart(0x0400), Source::Rom(7 * 0x4000 + 0x400), "slot 0 from $0400");
    }

    #[test]
    fn the_three_slots_take_their_banks() {
        let m = mapper(512 * K, [0, 3, 4, 31]);
        assert_eq!(m.cart(0x3FFF), Source::Rom(3 * 0x4000 + 0x3FFF));
        assert_eq!(m.cart(0x4000), Source::Rom(4 * 0x4000));
        assert_eq!(m.cart(0x7FFF), Source::Rom(4 * 0x4000 + 0x3FFF));
        assert_eq!(m.cart(0x8000), Source::Rom(31 * 0x4000));
        assert_eq!(m.cart(0xBFFF), Source::Rom(31 * 0x4000 + 0x3FFF));
        assert_eq!(m.cart(0x8000).bank(), Some(31));
    }

    #[test]
    fn banks_wrap_at_the_rounded_size() {
        let m = mapper(512 * K, [0, 32, 33, 0xFF]);
        assert_eq!(
            (m.cart(0x0400), m.cart(0x4000), m.cart(0x8000)),
            (Source::Rom(0x400), Source::Rom(0x4000), Source::Rom(31 * 0x4000))
        );
        let m = mapper(80 * K, [0, 0, 1, 6]);
        assert_eq!(m.cart(0x8000), Source::Rom(6 * 0x4000), "past the ROM's end, inside the decoded size");
        let m = mapper(80 * K, [0, 0, 1, 9]);
        assert_eq!(m.cart(0x8000), Source::Rom(0x4000), "9 mod 8");
    }

    #[test]
    fn control_bit_3_maps_the_cartridge_ram_into_slot_2_by_bit_2() {
        let m = mapper(512 * K, [0x08, 0, 1, 5]);
        assert_eq!((m.cart(0x8000), m.cart(0xBFFF)), (Source::CartRam(0), Source::CartRam(0x3FFF)));
        let m = mapper(512 * K, [0x0C, 0, 1, 5]);
        assert_eq!((m.cart(0x8000), m.cart(0xBFFF)), (Source::CartRam(0x4000), Source::CartRam(0x7FFF)));
        let m = mapper(512 * K, [0x04, 0, 1, 5]);
        assert_eq!(m.cart(0x8000), Source::Rom(5 * 0x4000), "bit 2 alone: ROM");
        assert_eq!(m.cart(0x4000), Source::Rom(0x4000), "slot 1 unchanged");
    }

    #[test]
    fn control_bit_4_maps_the_first_16_kb_of_cartridge_ram_over_c000() {
        let m = mapper(512 * K, [0x00, 0, 1, 2]);
        assert_eq!(m.cart(0xC000), Source::None);
        for ctl in [0x10, 0x14] {
            let m = mapper(512 * K, [ctl, 0, 1, 2]);
            assert_eq!((m.cart(0xC000), m.cart(0xFFFF)), (Source::CartRam(0), Source::CartRam(0x3FFF)), "{ctl:02X}");
            assert_eq!(m.cart(0x8000), Source::Rom(2 * 0x4000));
        }
    }

    #[test]
    fn without_a_mapper_the_rom_is_straight_and_the_registers_do_nothing() {
        let m = mapper(48 * K, [0x18, 5, 6, 7]);
        assert_eq!(
            (m.cart(0x0400), m.cart(0x4000), m.cart(0xBFFF)),
            (Source::Rom(0x400), Source::Rom(0x4000), Source::Rom(0xBFFF))
        );
        assert_eq!(m.cart(0xC000), Source::None);
    }

    #[test]
    fn writes_are_decoded_for_the_lane() {
        let mut m = Mapper::new(512 * K);
        assert_eq!(m.write(3, 5), "slot 2 = bank 5");
        assert_eq!(m.write(1, 37), "slot 0 = bank 37 (bank 5: the ROM has 32 banks)");
        assert_eq!(m.write(0, 0x08), "control = 08h: cartridge RAM bank 0 at $8000");
        assert_eq!(m.write(0, 0x0C), "control = 0Ch: cartridge RAM bank 1 at $8000");
        assert_eq!(m.write(0, 0x00), "control = 00h: ROM in slot 2");
        assert_eq!(
            m.write(0, 0x93),
            "control = 93h: ROM in slot 2, cartridge RAM at $C000, ROM writes enabled (they do nothing), bank shift 3 (not emulated)"
        );
        assert_eq!(m.regs, [0x93, 37, 0, 5]);
        let mut m = Mapper::new(32 * K);
        assert_eq!(m.write(3, 1), "slot 2 = bank 1: ignored, no mapper on a ROM of 48 KB or less");
        assert_eq!(m.regs[3], 1, "kept");
    }

    #[test]
    fn save_and_restore() {
        let a = mapper(512 * K, [0x08, 1, 2, 3]);
        let mut w = Writer::new();
        a.save(&mut w);
        Source::CartRam(0x1234).save(&mut w);
        let mut b = Mapper::new(512 * K);
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert_eq!(Source::restore(&mut r), Source::CartRam(0x1234));
        assert!(r.done());
        assert_eq!(a, b);
    }
}
