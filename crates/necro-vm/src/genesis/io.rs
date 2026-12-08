//! The I/O chip at $A10000-$A1001F and TMSS at $A14000. The registers are bytes at odd addresses:
//! $A10001 is the version register, $A10003-$A1000D the ports' data and control (Task 17).
//!
//! The version register reads `A1h`: bit 7 set, an overseas (US) console; bit 6 clear, NTSC;
//! bit 5 set, no expansion unit (Mega CD) attached; bits 3-0 = 1, a console with TMSS.
//!
//! TMSS (the Trademark Security System) keeps the VDP locked until the 68000 writes the long word
//! `'SEGA'` to $A14000, as two word writes or four byte writes. The register holds what was
//! written; the VDP is unlocked while it holds `'SEGA'`.

use crate::{Component, Reader, Writer};

/// The version register: overseas, NTSC, no expansion unit, TMSS.
pub const VERSION: u8 = 0xA1;
/// What TMSS wants written to $A14000.
pub const SEGA: [u8; 4] = *b"SEGA";

#[derive(Clone, Default)]
pub struct Io {
    /// The TMSS register, $A14000-$A14003, in address order.
    pub tmss: [u8; 4],
    /// `'SEGA'` is in the TMSS register: the VDP answers.
    pub tmss_unlocked: bool,
}

impl Io {
    pub fn new() -> Io {
        Io::default()
    }

    /// The register at `addr` ($A10000-$A1001F). Only the version register exists so far; the
    /// ports (Task 17) read 0.
    pub fn read(&self, addr: u32) -> u8 {
        match addr & 0x1F {
            0x01 => VERSION,
            _ => 0,
        }
    }

    /// A byte written at `addr` ($A10000-$A1001F): the ports (Task 17).
    pub fn write(&mut self, _addr: u32, _value: u8) {}

    /// A byte written to TMSS at `addr` ($A14000-$A14003).
    pub fn write_tmss(&mut self, addr: u32, value: u8) {
        self.tmss[(addr & 3) as usize] = value;
        self.tmss_unlocked = self.tmss == SEGA;
    }
}

impl Component for Io {
    fn save(&self, w: &mut Writer) {
        for b in self.tmss {
            w.u8(b);
        }
        w.bool(self.tmss_unlocked);
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in self.tmss.iter_mut() {
            *b = r.u8();
        }
        self.tmss_unlocked = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sega_written_a_byte_at_a_time_unlocks_and_anything_else_locks_again() {
        let mut io = Io::new();
        for (k, b) in SEGA.iter().enumerate() {
            assert!(!io.tmss_unlocked);
            io.write_tmss(0xA1_4000 + k as u32, *b);
        }
        assert!(io.tmss_unlocked);
        io.write_tmss(0xA1_4003, b'X');
        assert!(!io.tmss_unlocked);
    }

    #[test]
    fn the_version_register() {
        assert_eq!(Io::new().read(0xA1_0001), 0xA1);
    }
}
