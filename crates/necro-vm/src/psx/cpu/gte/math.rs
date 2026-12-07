//! The arithmetic every GTE command shares (psx-spx, "GTE Saturation" and "GTE Division"):
//!
//! - MAC1-3 accumulate in 44 bits: after each addition a result beyond 43 bits sets the MAC's
//!   overflow flag (FLAG bits 30-28 positive, 27-25 negative) and wraps; the MAC register gets
//!   the sum shifted right by `sf * 12` (`shift`), its low 32 bits.
//! - IR1-3 take a MAC limited to -8000h..7FFFh, or 0..7FFFh with `lm` (FLAG bits 24-22).
//! - MAC0 is 32 bits (FLAG 16 positive, 15 negative); IR0 is limited to 0..1000h (FLAG 12).
//! - The colour FIFO gets MAC1-3 / 16, each limited to 0..FFh (FLAG 21-19), with RGBC's CODE.
//! - SZ3 and OTZ are limited to 0..FFFFh (FLAG 18), SX2 and SY2 to -400h..3FFh (FLAG 14, 13).
//! - The perspective divide H * 20000h / SZ3 is done as hardware does it: an unsigned
//!   Newton-Raphson reciprocal seeded from a 257-entry table, limited to 1FFFFh with FLAG 17 when
//!   H >= SZ3 * 2.

use super::Gte;

/// The divide's seed table (psx-spx): max(0, (40000h / (i + 100h) + 1) / 2 - 101h).
pub(super) const UNR: [u8; 257] = unr();

const fn unr() -> [u8; 257] {
    let mut t = [0u8; 257];
    let mut i = 0;
    while i < 257 {
        let v = (0x40000 / (i as i32 + 0x100) + 1) / 2 - 0x101;
        t[i] = if v > 0 { v as u8 } else { 0 };
        i += 1;
    }
    t
}

impl Gte {
    pub(super) fn set_flag(&mut self, bit: u32) {
        self.flag |= 1 << bit;
    }

    /// MACn's accumulator (n = 1-3) after an addition: flags a result beyond 43 bits and wraps it
    /// to 44 bits.
    pub(super) fn mac44(&mut self, n: usize, v: i64) -> i64 {
        if v > (1 << 43) - 1 {
            self.set_flag(31 - n as u32);
        } else if v < -(1 << 43) {
            self.set_flag(28 - n as u32);
        }
        (v << 20) >> 20
    }

    /// MACn = `v` SAR `shift`, checking `v` for overflow first.
    pub(super) fn set_mac(&mut self, n: usize, v: i64, shift: u32) {
        self.mac44(n, v);
        self.mac[n] = (v >> shift) as i32;
    }

    /// IRn (n = 1-3) = `v`, limited to -8000h..7FFFh, or 0..7FFFh with `lm`.
    pub(super) fn set_ir(&mut self, n: usize, v: i32, lm: bool) {
        let lo = if lm { 0 } else { -0x8000 };
        if v < lo || v > 0x7FFF {
            self.set_flag(25 - n as u32);
        }
        self.ir[n] = v.clamp(lo, 0x7FFF) as i16;
    }

    /// MACn = `v` SAR `shift`, then IRn = MACn.
    pub(super) fn set_mac_ir(&mut self, n: usize, v: i64, shift: u32, lm: bool) {
        self.set_mac(n, v, shift);
        self.set_ir(n, self.mac[n], lm);
    }

    /// MAC0 = `v`, flagging a value beyond 32 bits signed.
    pub(super) fn set_mac0(&mut self, v: i64) {
        if v > i32::MAX as i64 {
            self.set_flag(16);
        } else if v < i32::MIN as i64 {
            self.set_flag(15);
        }
        self.mac[0] = v as i32;
    }

    /// IR0 = `v`, limited to 0..1000h.
    pub(super) fn set_ir0(&mut self, v: i64) {
        if !(0..=0x1000).contains(&v) {
            self.set_flag(12);
        }
        self.ir[0] = v.clamp(0, 0x1000) as i16;
    }

    /// Pushes `v`, limited to 0..FFFFh, onto the Z FIFO as SZ3.
    pub(super) fn push_sz(&mut self, v: i64) {
        if !(0..=0xFFFF).contains(&v) {
            self.set_flag(18);
        }
        self.sz = [self.sz[1], self.sz[2], self.sz[3], v.clamp(0, 0xFFFF) as u16];
    }

    /// OTZ = `v` SAR 12, limited to 0..FFFFh; MAC0 = `v` (AVSZ3, AVSZ4).
    pub(super) fn set_otz(&mut self, v: i64) {
        self.set_mac0(v);
        let z = v >> 12;
        if !(0..=0xFFFF).contains(&z) {
            self.set_flag(18);
        }
        self.otz = z.clamp(0, 0xFFFF) as u16;
    }

    /// Pushes (`x`, `y`), each limited to -400h..3FFh, onto the XY FIFO as SXY2.
    pub(super) fn push_sxy(&mut self, x: i64, y: i64) {
        if !(-0x400..=0x3FF).contains(&x) {
            self.set_flag(14);
        }
        if !(-0x400..=0x3FF).contains(&y) {
            self.set_flag(13);
        }
        let p = [x.clamp(-0x400, 0x3FF) as i16, y.clamp(-0x400, 0x3FF) as i16];
        self.sxy = [self.sxy[1], self.sxy[2], p];
    }

    /// Pushes MAC1-3 / 16, each limited to 0..FFh, and RGBC's CODE onto the colour FIFO.
    pub(super) fn push_colour(&mut self) {
        let mut c = [0u8, 0, 0, self.rgbc[3]];
        for k in 0..3 {
            let v = self.mac[k + 1] >> 4;
            if !(0..=0xFF).contains(&v) {
                self.set_flag(21 - k as u32);
            }
            c[k] = v.clamp(0, 0xFF) as u8;
        }
        self.rgb = [self.rgb[1], self.rgb[2], c];
    }

    /// (H * 20000h / SZ3 + 1) / 2 the way hardware computes it, or 1FFFFh with FLAG 17 when
    /// H >= SZ3 * 2 (SZ3 = 0 included).
    pub(super) fn divide(&mut self) -> u32 {
        let (h, sz3) = (self.h as u32, self.sz[3] as u32);
        if h >= sz3 * 2 {
            self.set_flag(17);
            return 0x1FFFF;
        }
        let z = (sz3 as u16).leading_zeros();
        let n = (h << z) as u64;
        let d = (sz3 << z) as i64;
        let u = UNR[((d - 0x7FC0) >> 7) as usize] as i64 + 0x101;
        let d = (0x200_0080 - d * u) >> 8;
        let d = (0x80 + d * u) >> 8;
        ((n * d as u64 + 0x8000) >> 16).min(0x1FFFF) as u32
    }

    /// MAC1-3 = (T * 1000h + M * V) SAR `shift`, then IR1-3 = MAC1-3, checking for overflow after
    /// each addition.
    pub(super) fn mul_mat_vec(&mut self, m: [[i16; 3]; 3], v: [i16; 3], t: [i32; 3], shift: u32, lm: bool) {
        for i in 0..3 {
            let mut acc = self.mac44(i + 1, ((t[i] as i64) << 12) + m[i][0] as i64 * v[0] as i64);
            acc = self.mac44(i + 1, acc + m[i][1] as i64 * v[1] as i64);
            acc = self.mac44(i + 1, acc + m[i][2] as i64 * v[2] as i64);
            self.set_mac_ir(i + 1, acc, shift, lm);
        }
    }

    /// Depth cueing, MAC1-3 = `base` + (FC * 1000h - `base`) * IR0, in two steps: IR1-3 =
    /// (FC * 1000h - `base`) SAR `shift`, limited as if lm were 0; then MAC1-3 = (IR * IR0 +
    /// `base`) SAR `shift` and IR1-3 = MAC1-3 with `lm`.
    pub(super) fn far_colour(&mut self, base: [i64; 3], shift: u32, lm: bool) {
        for i in 0..3 {
            let d = self.mac44(i + 1, ((self.fc[i] as i64) << 12) - base[i]);
            self.set_mac(i + 1, d, shift);
            self.set_ir(i + 1, self.mac[i + 1], false);
        }
        for i in 0..3 {
            let acc = self.mac44(i + 1, self.ir[i + 1] as i64 * self.ir[0] as i64 + base[i]);
            self.set_mac_ir(i + 1, acc, shift, lm);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn div(h: u32, sz3: u32) -> (u32, u32) {
        let mut g = Gte::default();
        g.write(58, h);
        g.write(19, sz3);
        let q = g.divide();
        (q, g.flag)
    }

    #[test]
    fn the_unr_table_follows_its_formula() {
        assert_eq!(UNR.len(), 257);
        assert_eq!((UNR[0], UNR[0x80], UNR[0x100]), (0xFF, 84, 0));
    }

    #[test]
    fn the_divide_rounds_like_hardware() {
        assert_eq!(div(1000, 1000), (0x10000, 0), "H/SZ3 = 1.0 in 16.16");
        assert_eq!(div(0x100, 0x1000), (0x1000, 0));
        assert_eq!(div(1, 0xFFFF), (1, 0));
        assert_eq!(div(0, 1), (0, 0));
        assert_eq!(div(0x7FFF, 0x4000), (0x1FFFC, 0), "just below the limit");
        // where the reciprocal is off by one from (H * 20000h / SZ3 + 1) / 2
        assert_eq!(div(1000, 501), (0x1FEFB, 0), "exact rounding gives 1FEFAh");
        assert_eq!(div(37, 19), (0x1F286, 0), "exact rounding gives 1F287h");
    }

    #[test]
    fn the_divide_overflows_when_h_is_at_least_twice_sz3() {
        assert_eq!(div(1000, 500), (0x1FFFF, 1 << 17));
        assert_eq!(div(5, 0), (0x1FFFF, 1 << 17), "SZ3 = 0");
        assert_eq!(div(0, 0), (0x1FFFF, 1 << 17), "H = SZ3 = 0 too");
    }

    #[test]
    fn mac_overflow_is_flagged_both_ways_and_wraps_to_44_bits() {
        let mut g = Gte::default();
        assert_eq!(g.mac44(1, (1 << 43) - 1), (1 << 43) - 1);
        assert_eq!(g.flag, 0);
        assert_eq!(g.mac44(1, 1 << 43), -(1 << 43), "wraps");
        assert_eq!(g.flag, 1 << 30, "MAC1 positive");
        g.flag = 0;
        assert_eq!(g.mac44(3, -(1 << 43) - 1), (1 << 43) - 1);
        assert_eq!(g.flag, 1 << 25, "MAC3 negative");
        g.flag = 0;
        g.set_mac(2, 0x1234_5678_9000, 12);
        assert_eq!(g.mac[2], 0x2345_6789, "SAR 12, low 32 bits");
        assert_eq!(g.flag, 1 << 29, "the unshifted value overflowed");
    }

    #[test]
    fn ir_saturates_by_lm() {
        let mut g = Gte::default();
        g.set_ir(1, -5, false);
        assert_eq!((g.ir[1], g.flag), (-5, 0));
        g.set_ir(1, -5, true);
        assert_eq!((g.ir[1], g.flag), (0, 1 << 24));
        g.flag = 0;
        g.set_ir(2, -0x8001, false);
        assert_eq!((g.ir[2], g.flag), (-0x8000, 1 << 23));
        g.flag = 0;
        g.set_ir(3, 0x8000, true);
        assert_eq!((g.ir[3], g.flag), (0x7FFF, 1 << 22));
    }

    #[test]
    fn mac0_and_ir0_limits() {
        let mut g = Gte::default();
        g.set_mac0(0x8000_0000);
        assert_eq!((g.mac[0], g.flag), (i32::MIN, 1 << 16), "wraps to 32 bits");
        g.flag = 0;
        g.set_mac0(-0x8000_0001);
        assert_eq!(g.flag, 1 << 15);
        g.flag = 0;
        g.set_ir0(0x1001);
        assert_eq!((g.ir[0], g.flag), (0x1000, 1 << 12));
        g.flag = 0;
        g.set_ir0(-1);
        assert_eq!((g.ir[0], g.flag), (0, 1 << 12));
    }

    #[test]
    fn fifos_push_with_their_limits() {
        let mut g = Gte::default();
        g.write(6, 0x5500_0000); // CODE 55h
        g.mac = [0, 0x100, -16, 0x1000];
        g.push_colour();
        assert_eq!(g.read(22), 0x55FF_0010, "R 10h, G 0 (saturated), B FFh (saturated)");
        assert_eq!(g.flag, (1 << 20) | (1 << 19));
        g.flag = 0;
        g.push_sz(0x10000);
        g.push_sz(-1);
        g.push_sz(7);
        assert_eq!((g.read(17), g.read(18), g.read(19)), (0xFFFF, 0, 7));
        assert_eq!(g.flag, 1 << 18);
        g.flag = 0;
        g.push_sxy(0x400, -0x401);
        assert_eq!(g.read(14), 0xFC00_03FF);
        assert_eq!(g.flag, (1 << 14) | (1 << 13));
        g.flag = 0;
        g.set_otz(0x1_0000_0000);
        assert_eq!((g.otz, g.flag), (0xFFFF, (1 << 18) | (1 << 16)));
    }
}
