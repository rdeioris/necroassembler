//! The status register's flags and the computations the opcodes' `Exec` steps share.
//!
//! P holds N V - B D I Z C from bit 7 down. Bits 5 and 4 are not latches on the chip: they read as
//! 1 when P is pushed by PHP and BRK, 1 and 0 when an interrupt pushes it. The core keeps bit 5 set
//! and B clear in P itself, as PLP and RTI leave them, and the pushes decide those two bits.
//!
//! **Decimal mode.** With D set, the NMOS 6502's ADC and SBC correct each nibble to BCD, as Bruce
//! Clark's "Decimal Mode" (6502.org) describes the chip:
//! - ADC adds the low nibbles with the carry and, past 9, adds 6 and carries into the high nibble;
//!   N and V come from the sum of the high nibbles at that point, before the high nibble's
//!   correction (+$60 past $9F, which also sets C); Z comes from the binary sum, as if D were clear.
//! - SBC's A is the nibble-corrected difference, but all four flags are the binary SBC's.
//!
//! The NES's 2A03 has the decimal circuit cut out: D is kept and pushed, but ADC and SBC are always
//! binary.

use super::{Mos6502, Variant};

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

    /// Sets or clears `flag`.
    pub(crate) fn set_flag(&mut self, flag: u8, on: bool) {
        self.p = if on { self.p | flag } else { self.p & !flag };
    }

    /// ADC and SBC take the decimal path: D set on a chip that has it.
    fn decimal(&self) -> bool {
        self.p & D != 0 && self.variant == Variant::Nmos
    }

    /// A + `m` + C.
    pub(crate) fn adc(&mut self, m: u8) {
        let (a, b, carry) = (self.a as u16, m as u16, (self.p & C) as u16);
        let sum = a + b + carry;
        if !self.decimal() {
            self.set_flag(V, !(a ^ b) & (a ^ sum) & 0x80 != 0);
            self.set_flag(C, sum > 0xFF);
            self.a = sum as u8;
            self.set_nz(self.a);
            return;
        }
        let mut lo = (a & 0x0F) + (b & 0x0F) + carry;
        if lo > 9 {
            lo = ((lo + 6) & 0x0F) + 0x10;
        }
        let mut r = (a & 0xF0) + (b & 0xF0) + lo;
        self.set_flag(Z, sum & 0xFF == 0);
        self.set_flag(N, r & 0x80 != 0);
        self.set_flag(V, !(a ^ b) & (a ^ r) & 0x80 != 0);
        if r > 0x9F {
            r += 0x60;
        }
        self.set_flag(C, r > 0xFF);
        self.a = r as u8;
    }

    /// A - `m` - !C.
    pub(crate) fn sbc(&mut self, m: u8) {
        let a = self.a;
        let borrow = (self.p & C == 0) as i16;
        let decimal = self.decimal();
        self.adc_binary_flags(!m);
        if decimal {
            let mut lo = (a & 0x0F) as i16 - (m & 0x0F) as i16 - borrow;
            if lo < 0 {
                lo = ((lo - 6) & 0x0F) - 0x10;
            }
            let mut r = (a & 0xF0) as i16 - (m & 0xF0) as i16 + lo;
            if r < 0 {
                r -= 0x60;
            }
            self.a = r as u8;
        }
    }

    /// The binary ADC of `m`, whatever D says: SBC is the ADC of the complement.
    fn adc_binary_flags(&mut self, m: u8) {
        let d = self.p & D;
        self.p &= !D;
        self.adc(m);
        self.p |= d;
    }

    /// CMP, CPX, CPY: `r` - `m` without borrow, only the flags kept.
    pub(crate) fn compare(&mut self, r: u8, m: u8) {
        self.set_flag(C, r >= m);
        self.set_nz(r.wrapping_sub(m));
    }

    /// BIT: Z from A AND `m`, N and V copy bits 7 and 6 of `m`.
    pub(crate) fn bit(&mut self, m: u8) {
        self.p = (self.p & !(N | V | Z)) | (m & (N | V)) | if self.a & m == 0 { Z } else { 0 };
    }

    pub(crate) fn asl(&mut self, v: u8) -> u8 {
        self.set_flag(C, v & 0x80 != 0);
        let r = v << 1;
        self.set_nz(r);
        r
    }

    pub(crate) fn lsr(&mut self, v: u8) -> u8 {
        self.set_flag(C, v & 1 != 0);
        let r = v >> 1;
        self.set_nz(r);
        r
    }

    pub(crate) fn rol(&mut self, v: u8) -> u8 {
        let r = v << 1 | self.p & C;
        self.set_flag(C, v & 0x80 != 0);
        self.set_nz(r);
        r
    }

    pub(crate) fn ror(&mut self, v: u8) -> u8 {
        let r = v >> 1 | (self.p & C) << 7;
        self.set_flag(C, v & 1 != 0);
        self.set_nz(r);
        r
    }

    /// ARR (undocumented): A AND `m`, rotated right through C. In binary, C is the result's bit 6
    /// and V is bit 6 XOR bit 5. In decimal (NMOS), N and Z come from the rotated byte, V from bit 6
    /// changing in the rotation, and each nibble of the AND is corrected as ADC would: the low one
    /// gets +6 if it was over 4 (counting its bit 0 twice), the high one +$60 and C set likewise.
    pub(crate) fn arr(&mut self, m: u8) {
        let t = self.a & m;
        let r = t >> 1 | (self.p & C) << 7;
        self.set_nz(r);
        if !self.decimal() {
            self.set_flag(C, r & 0x40 != 0);
            self.set_flag(V, (r >> 6 ^ r >> 5) & 1 != 0);
            self.a = r;
            return;
        }
        self.set_flag(V, (t ^ r) & 0x40 != 0);
        let mut r = r;
        if (t & 0x0F) + (t & 0x01) > 5 {
            r = (r & 0xF0) | (r.wrapping_add(6) & 0x0F);
        }
        let carry = (t >> 4) + (t >> 4 & 1) > 5;
        if carry {
            r = r.wrapping_add(0x60);
        }
        self.set_flag(C, carry);
        self.a = r;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mos6502::Variant;

    fn cpu(a: u8, p: u8) -> Mos6502 {
        let mut c = Mos6502::new(Variant::Nmos);
        (c.a, c.p) = (a, p | U);
        c
    }

    #[test]
    fn nz_follow_the_value_and_keep_the_rest() {
        let mut c = Mos6502::new(Variant::Nmos);
        c.p = C | V | Z;
        c.set_nz(0x80);
        assert_eq!(c.p, C | V | N);
        c.set_nz(0);
        assert_eq!(c.p, C | V | Z);
    }

    #[test]
    fn binary_adc_sets_carry_and_overflow() {
        let mut c = cpu(0x7F, 0);
        c.adc(0x01);
        assert_eq!((c.a, c.p & (N | V | Z | C)), (0x80, N | V));
        let mut c = cpu(0xFF, C);
        c.adc(0x00);
        assert_eq!((c.a, c.p & (N | V | Z | C)), (0x00, Z | C));
    }

    #[test]
    fn decimal_99_plus_1_is_0_with_carry() {
        let mut c = cpu(0x99, D);
        c.adc(0x01);
        // Z from the binary sum ($9A), N from the uncorrected high nibble ($A0)
        assert_eq!((c.a, c.p & (N | V | Z | C)), (0x00, N | C));
    }

    #[test]
    fn decimal_sbc_corrects_a_and_keeps_the_binary_flags() {
        let mut c = cpu(0x10, D | C);
        c.sbc(0x01);
        assert_eq!((c.a, c.p & (N | V | Z | C)), (0x09, C));
        let mut c = cpu(0x00, D | C);
        c.sbc(0x01);
        assert_eq!((c.a, c.p & (N | V | Z | C)), (0x99, N));
    }

    #[test]
    fn the_2a03_adds_in_binary_with_d_set() {
        let mut c = Mos6502::new(Variant::Ricoh2A03);
        (c.a, c.p) = (0x09, D | U);
        c.adc(0x01);
        assert_eq!((c.a, c.p & D), (0x0A, D));
    }

    #[test]
    fn compare_and_bit() {
        let mut c = cpu(0x40, 0);
        c.compare(0x40, 0x41);
        assert_eq!(c.p & (N | Z | C), N);
        c.bit(0xC0);
        assert_eq!(c.p & (N | V | Z), N | V);
        c.bit(0x80 | 0x3F);
        assert_eq!(c.p & (N | V | Z), N | Z);
    }

    #[test]
    fn rotates_go_through_carry() {
        let mut c = cpu(0, C);
        assert_eq!(c.rol(0x80), 0x01);
        assert_eq!(c.p & C, C);
        assert_eq!(c.ror(0x01), 0x80);
        assert_eq!(c.p & (C | N), C | N);
    }
}
