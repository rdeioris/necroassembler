//! Where the stand-in Kickstart (`tests/emulator/support/amiga_boot.s`) loads an executable's hunks,
//! and how that maps the assembler's listing addresses to what the 68000 sees. The ROM reads the
//! HUNK_HEADER and puts the hunks one after the other from [`LOAD`], each `size_in_longs * 4` bytes
//! with the memory-attribute flags (bits 30-31 of the size) masked off. The assembler's listing gives
//! each statement's hunk and its address inside it.

use super::timing::CHIP_RAM;

/// Where the stand-in ROM puts each hunk: one after the other from LOAD.
pub const LOAD: u32 = 0x20000;

const HUNK_HEADER: u32 = 0x3F3;

/// The load address and the size in bytes of every hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunks {
    pub bases: Vec<u32>,
    pub sizes: Vec<u32>,
}

impl Hunks {
    /// Parses a HUNK_HEADER as the ROM does. Errors on anything the ROM refuses (not a header,
    /// resident library names, a size with the extended memory-attribute flag), and on hunks that
    /// do not fit in chip RAM.
    pub fn parse(exe: &[u8]) -> Result<Hunks, String> {
        let long = |i: usize| -> Result<u32, String> {
            exe.get(i * 4..i * 4 + 4)
                .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                .ok_or_else(|| "the executable ends inside its HUNK_HEADER".to_string())
        };
        if long(0)? != HUNK_HEADER {
            return Err("not a HUNK_HEADER".into());
        }
        if long(1)? != 0 {
            return Err("resident library names are not supported".into());
        }
        let count = long(2)? as usize;
        let (mut bases, mut sizes) = (Vec::new(), Vec::new());
        let mut at = LOAD;
        for n in 0..count {
            let word = long(5 + n)?;
            if word >> 30 == 3 {
                return Err(format!("hunk {n} has an extended memory-attribute size"));
            }
            let size = (word & 0x3FFF_FFFF) * 4;
            bases.push(at);
            sizes.push(size);
            at = at
                .checked_add(size)
                .filter(|&end| end as usize <= CHIP_RAM)
                .ok_or_else(|| format!("hunk {n} ({size} bytes at {at:06X}) does not fit in chip RAM"))?;
        }
        Ok(Hunks { bases, sizes })
    }

    /// The 68000's address for an address of the assembler's listing: the listing gives each statement's
    /// section (hunk) and its address within it. `None` past the end of the hunk.
    pub fn runtime(&self, section: usize, address: u32) -> Option<u32> {
        (address < *self.sizes.get(section)?).then(|| self.bases[section] + address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    #[test]
    fn hunks_follow_each_other_from_load() {
        let h = Hunks::parse(&header(&[0x3F3, 0, 2, 0, 1, 3, 2 | 1 << 30])).unwrap();
        assert_eq!(h.bases, [0x20000, 0x2000C]);
        assert_eq!(h.sizes, [12, 8]);
        assert_eq!(h.runtime(1, 4), Some(0x2_0010));
        assert_eq!(h.runtime(2, 0), None, "no such hunk");
        assert_eq!(h.runtime(0, 12), None, "past the end of hunk 0");
    }

    #[test]
    fn what_the_rom_refuses_is_an_error() {
        assert!(Hunks::parse(&header(&[0x3F2, 0, 1, 0, 0, 1])).is_err(), "not a header");
        assert!(Hunks::parse(&header(&[0x3F3, 4, 1, 0, 0, 1])).is_err(), "library names");
        assert!(Hunks::parse(&header(&[0x3F3, 0, 1, 0, 0, 3 << 30 | 1])).is_err(), "extended flag");
        assert!(Hunks::parse(&header(&[0x3F3, 0, 2, 0, 1, 1])).is_err(), "truncated");
    }

    #[test]
    fn hunks_past_chip_ram_are_an_error() {
        // the last hunk ends exactly at the end of chip RAM
        let fits = (0x8_0000 - LOAD) / 4;
        assert!(Hunks::parse(&header(&[0x3F3, 0, 1, 0, 0, fits])).is_ok());
        assert!(Hunks::parse(&header(&[0x3F3, 0, 1, 0, 0, fits + 1])).is_err(), "one long too many");
        // two huge hunks would overflow the load address
        let huge = 0x3FFF_FFFF;
        assert!(Hunks::parse(&header(&[0x3F3, 0, 2, 0, 1, huge, huge])).is_err(), "overflow");
    }
}
