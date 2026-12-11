//! The status register's flags and the computations the opcodes' `Exec` steps share.
//!
//! P holds N V - B D I Z C from bit 7 down. Bits 5 and 4 are not latches on the chip: they read as
//! 1 when P is pushed by PHP and BRK, 1 and 0 when an interrupt pushes it. The core keeps the byte
//! it was given and lets the pushes decide those two bits.

use super::Mos6502;

/// Carry.
pub const C: u8 = 0x01;
/// Zero.
pub const Z: u8 = 0x02;
/// IRQ disable.
pub const I: u8 = 0x04;
/// Decimal mode (ignored by the 2A03's ADC and SBC).
pub const D: u8 = 0x08;
/// Break: only in a pushed copy of P.
pub const B: u8 = 0x10;
/// Bit 5, always 1 in a pushed copy of P.
pub const U: u8 = 0x20;
/// Overflow.
pub const V: u8 = 0x40;
/// Negative.
pub const N: u8 = 0x80;

impl Mos6502 {
    /// N and Z from a result, the other flags kept.
    pub(crate) fn set_nz(&mut self, v: u8) {
        self.p = (self.p & !(N | Z)) | (v & N) | if v == 0 { Z } else { 0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mos6502::Variant;

    #[test]
    fn nz_follow_the_value_and_keep_the_rest() {
        let mut c = Mos6502::new(Variant::Nmos);
        c.p = C | V | Z;
        c.set_nz(0x80);
        assert_eq!(c.p, C | V | N);
        c.set_nz(0);
        assert_eq!(c.p, C | V | Z);
    }
}
