//! The GTE's 22 commands (psx-spx, "GTE Coordinate Calculation Commands", "GTE General Purpose
//! Calculation Commands", "GTE Color Calculation Commands"), on top of math.rs. The command word:
//! `sf` (bit 19) shifts results right by 12, `mx`/`v`/`cv` (bits 17-18, 15-16, 13-14) pick
//! MVMVA's matrix, vector and translation, `lm` (bit 10) limits IR1-3 to positive values, and
//! the function is bits 0-5. Function 00h runs RTPS and 1Ah runs DCPL (as MAME and DuckStation do);
//! any other function that is no command changes nothing but FLAG (cleared).

use super::Gte;

/// How NCS/NCCS/NCDS finish after the light matrices: push the light as the colour, multiply it
/// with RGBC, or also cue it towards the far colour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Light {
    Plain,
    Colour,
    Depth,
}

/// A command word as the GTE lane labels it: `RTPT sf=1 lm=0`, `MVMVA rt*v0+tr sf=1 lm=0`.
pub fn describe(word: u32) -> String {
    let (sf, lm, f) = ((word >> 19) & 1, (word >> 10) & 1, word & 63);
    let name = match f {
        0x00 => return format!("RTPS sf={sf} lm={lm} (function 00h)"),
        0x1A => return format!("DCPL sf={sf} lm={lm} (function 1Ah)"),
        0x01 => "RTPS",
        0x06 => return "NCLIP".into(),
        0x0C => "OP",
        0x10 => "DPCS",
        0x11 => "INTPL",
        0x12 => {
            let mx = ["rt", "llm", "lcm", "bad"][((word >> 17) & 3) as usize];
            let v = ["v0", "v1", "v2", "ir"][((word >> 15) & 3) as usize];
            let cv = ["+tr", "+bk", "+fc", ""][((word >> 13) & 3) as usize];
            return format!("MVMVA {mx}*{v}{cv} sf={sf} lm={lm}");
        }
        0x13 => "NCDS",
        0x14 => "CDP",
        0x16 => "NCDT",
        0x1B => "NCCS",
        0x1C => "CC",
        0x1E => "NCS",
        0x20 => "NCT",
        0x28 => "SQR",
        0x29 => "DCPL",
        0x2A => "DPCT",
        0x2D => return "AVSZ3".into(),
        0x2E => return "AVSZ4".into(),
        0x30 => "RTPT",
        0x3D => "GPF",
        0x3E => "GPL",
        0x3F => "NCCT",
        _ => return format!("GTE function {f:02X}h (not a command)"),
    };
    format!("{name} sf={sf} lm={lm}")
}

impl Gte {
    /// The arithmetic of command `word`; FLAG was cleared by `command`.
    pub(super) fn run(&mut self, word: u32) {
        let shift = if word & (1 << 19) != 0 { 12 } else { 0 };
        let lm = word & (1 << 10) != 0;
        match word & 63 {
            0x00 | 0x01 => self.rtp(0, shift, lm, true),
            0x06 => self.nclip(),
            0x0C => self.outer_product(shift, lm),
            0x10 => self.dpc(self.rgbc, shift, lm),
            0x11 => self.intpl(shift, lm),
            0x12 => self.mvmva(word, shift, lm),
            0x13 => self.nc(0, shift, lm, Light::Depth),
            0x14 => self.cc(shift, lm, true),
            0x16 => (0..3).for_each(|n| self.nc(n, shift, lm, Light::Depth)),
            0x1B => self.nc(0, shift, lm, Light::Colour),
            0x1C => self.cc(shift, lm, false),
            0x1E => self.nc(0, shift, lm, Light::Plain),
            0x20 => (0..3).for_each(|n| self.nc(n, shift, lm, Light::Plain)),
            0x28 => self.sqr(shift, lm),
            0x1A | 0x29 => self.colour(shift, lm, true),
            0x2A => (0..3).for_each(|_| self.dpc(self.rgb[0], shift, lm)),
            0x2D => self.set_otz(self.zsf3 as i64 * (self.sz[1] as i64 + self.sz[2] as i64 + self.sz[3] as i64)),
            0x2E => {
                let sum: i64 = self.sz.iter().map(|&z| z as i64).sum();
                self.set_otz(self.zsf4 as i64 * sum)
            }
            0x30 => (0..3).for_each(|n| self.rtp(n, shift, lm, n == 2)),
            0x3D => self.gp(shift, lm, false),
            0x3E => self.gp(shift, lm, true),
            0x3F => (0..3).for_each(|n| self.nc(n, shift, lm, Light::Colour)),
            _ => {}
        }
    }

    /// RTPS on vector `n` (RTPT runs it on V0-V2, depth cueing only the last): MAC1-3 = (TR *
    /// 1000h + RT * Vn) SAR `shift`; SZ3 = MAC3 before the shift, SAR 12; SX2/SY2 = (OFX/OFY +
    /// IR1/IR2 * H/SZ3) / 10000h; MAC0 = DQB + DQA * H/SZ3, IR0 = MAC0 / 1000h. IR3's flag is
    /// checked as if lm were 0, on the unshifted MAC3 SAR 12, whatever `sf` and `lm` say.
    fn rtp(&mut self, n: usize, shift: u32, lm: bool, last: bool) {
        let v = self.v[n];
        let mut z = 0;
        for i in 0..3 {
            let m = self.rt[i];
            let mut acc = self.mac44(i + 1, ((self.tr[i] as i64) << 12) + m[0] as i64 * v[0] as i64);
            acc = self.mac44(i + 1, acc + m[1] as i64 * v[1] as i64);
            acc = self.mac44(i + 1, acc + m[2] as i64 * v[2] as i64);
            self.mac[i + 1] = (acc >> shift) as i32;
            z = acc;
        }
        self.set_ir(1, self.mac[1], lm);
        self.set_ir(2, self.mac[2], lm);
        if !(-0x8000..=0x7FFF).contains(&(z >> 12)) {
            self.set_flag(22);
        }
        self.ir[3] = self.mac[3].clamp(if lm { 0 } else { -0x8000 }, 0x7FFF) as i16;
        self.push_sz(z >> 12);
        let q = self.divide() as i64;
        let x = q * self.ir[1] as i64 + self.ofx as i64;
        let y = q * self.ir[2] as i64 + self.ofy as i64;
        self.set_mac0(x);
        self.set_mac0(y);
        self.push_sxy(x >> 16, y >> 16);
        if last {
            let d = q * self.dqa as i64 + self.dqb as i64;
            self.set_mac0(d);
            self.set_ir0(d >> 12);
        }
    }

    /// MAC0 = SX0*SY1 + SX1*SY2 + SX2*SY0 - SX0*SY2 - SX1*SY0 - SX2*SY1: the winding of the
    /// triangle in the XY FIFO.
    fn nclip(&mut self) {
        let [[x0, y0], [x1, y1], [x2, y2]] = self.sxy.map(|p| p.map(|c| c as i64));
        self.set_mac0(x0 * y1 + x1 * y2 + x2 * y0 - x0 * y2 - x1 * y0 - x2 * y1);
    }

    /// The outer product of RT's diagonal (D1, D2, D3) and IR1-3.
    fn outer_product(&mut self, shift: u32, lm: bool) {
        let d = [self.rt[0][0], self.rt[1][1], self.rt[2][2]].map(|x| x as i64);
        let ir = self.ir.map(|x| x as i64);
        self.set_mac(1, ir[3] * d[1] - ir[2] * d[2], shift);
        self.set_mac(2, ir[1] * d[2] - ir[3] * d[0], shift);
        self.set_mac(3, ir[2] * d[0] - ir[1] * d[1], shift);
        for n in 1..4 {
            self.set_ir(n, self.mac[n], lm);
        }
    }

    /// MAC1-3 = IR1-3 squared, SAR `shift`.
    fn sqr(&mut self, shift: u32, lm: bool) {
        for n in 1..4 {
            let x = self.ir[n] as i64;
            self.set_mac_ir(n, x * x, shift, lm);
        }
    }

    /// MAC1-3 = (T * 1000h + M * V) SAR `shift`, with M = RT, LLM, LCM or (mx = 3) the garbage
    /// matrix [-R*10h, R*10h, IR0; RT13 x3; RT22 x3]; V = V0-V2 or IR1-3; T = TR, BK, FC or none.
    /// With FC (cv = 2) hardware loses the translation and the first column: MAC1-3 = (M12*Vy +
    /// M13*Vz...) SAR `shift`, while the lost part still sets MAC's flags and IR's (as if lm=0).
    fn mvmva(&mut self, word: u32, shift: u32, lm: bool) {
        let m = match (word >> 17) & 3 {
            0 => self.rt,
            1 => self.llm,
            2 => self.lcm,
            _ => {
                let r = (self.rgbc[0] as i16) << 4;
                [[-r, r, self.ir[0]], [self.rt[0][2]; 3], [self.rt[1][1]; 3]]
            }
        };
        let v = match (word >> 15) & 3 {
            3 => [self.ir[1], self.ir[2], self.ir[3]],
            k => self.v[k as usize],
        };
        let cv = (word >> 13) & 3;
        let t = match cv {
            0 => self.tr,
            1 => self.bk,
            2 => self.fc,
            _ => [0; 3],
        };
        if cv != 2 {
            return self.mul_mat_vec(m, v, t, shift, lm);
        }
        for i in 0..3 {
            let lost = self.mac44(i + 1, ((t[i] as i64) << 12) + m[i][0] as i64 * v[0] as i64);
            self.set_ir(i + 1, (lost >> shift) as i32, false);
            let acc = self.mac44(i + 1, m[i][1] as i64 * v[1] as i64);
            let acc = self.mac44(i + 1, acc + m[i][2] as i64 * v[2] as i64);
            self.set_mac_ir(i + 1, acc, shift, lm);
        }
    }

    /// GPF (`add` false): MAC1-3 = IR1-3 * IR0 SAR `shift`; GPL (`add`): MAC1-3 = (MAC1-3 SHL
    /// `shift` + IR1-3 * IR0) SAR `shift`. Both push the colour.
    fn gp(&mut self, shift: u32, lm: bool, add: bool) {
        for n in 1..4 {
            let base = if add { (self.mac[n] as i64) << shift } else { 0 };
            let acc = self.mac44(n, base + self.ir[n] as i64 * self.ir[0] as i64);
            self.set_mac_ir(n, acc, shift, lm);
        }
        self.push_colour();
    }

    /// NCS on vector `n` (NCT: V0-V2): IR1-3 = LLM * Vn SAR `shift` (the light), then IR1-3 =
    /// (BK * 1000h + LCM * IR) SAR `shift` (its colour). NCCS also multiplies it with RGBC, NCDS
    /// also cues that towards the far colour (`colour`). The colour FIFO gets the result.
    fn nc(&mut self, n: usize, shift: u32, lm: bool, light: Light) {
        self.mul_mat_vec(self.llm, self.v[n], [0; 3], shift, lm);
        self.mul_mat_vec(self.lcm, [self.ir[1], self.ir[2], self.ir[3]], self.bk, shift, lm);
        match light {
            Light::Plain => self.push_colour(),
            Light::Colour => self.colour(shift, lm, false),
            Light::Depth => self.colour(shift, lm, true),
        }
    }

    /// CC (`far` false) and CDP (`far`): IR1-3 = (BK * 1000h + LCM * IR) SAR `shift`, then
    /// `colour`.
    fn cc(&mut self, shift: u32, lm: bool, far: bool) {
        self.mul_mat_vec(self.lcm, [self.ir[1], self.ir[2], self.ir[3]], self.bk, shift, lm);
        self.colour(shift, lm, far);
    }

    /// MAC1-3 = [R*IR1, G*IR2, B*IR3] SHL 4 (RGBC's colour), cued towards the far colour by IR0
    /// when `far` (DCPL, CDP, NCDS), SAR `shift`; IR1-3 = MAC1-3; the colour FIFO gets it.
    fn colour(&mut self, shift: u32, lm: bool, far: bool) {
        let base: [i64; 3] = std::array::from_fn(|i| (self.rgbc[i] as i64 * self.ir[i + 1] as i64) << 4);
        if far {
            self.far_colour(base, shift, lm);
        } else {
            for i in 0..3 {
                self.set_mac_ir(i + 1, base[i], shift, lm);
            }
        }
        self.push_colour();
    }

    /// DPCS (RGBC's colour) and each of DPCT's three steps (RGB0, the FIFO's oldest): MAC1-3 =
    /// [R, G, B] SHL 16 cued towards the far colour by IR0; the colour FIFO gets it.
    fn dpc(&mut self, rgb: [u8; 4], shift: u32, lm: bool) {
        let base: [i64; 3] = std::array::from_fn(|i| (rgb[i] as i64) << 16);
        self.far_colour(base, shift, lm);
        self.push_colour();
    }

    /// INTPL: MAC1-3 = IR1-3 SHL 12 cued towards the far colour by IR0; the colour FIFO gets it.
    fn intpl(&mut self, shift: u32, lm: bool) {
        let base: [i64; 3] = std::array::from_fn(|i| (self.ir[i + 1] as i64) << 12);
        self.far_colour(base, shift, lm);
        self.push_colour();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SF: u32 = 1 << 19;
    const LM: u32 = 1 << 10;
    /// RT = identity (1.0 is 1000h).
    const RT_ONE: [(u32, u32); 5] = [(32, 0x1000), (33, 0), (34, 0x1000), (35, 0), (36, 0x1000)];
    /// H = 1000, the screen centre at (160, 120), DQA = -80h, DQB = 1.0 (8.24).
    const SCREEN: [(u32, u32); 5] = [(58, 1000), (56, 160 << 16), (57, 120 << 16), (59, 0xFF80), (60, 0x100_0000)];

    fn gte(regs: &[(u32, u32)]) -> Gte {
        let mut g = Gte::default();
        for &(r, v) in regs {
            g.write(r, v);
        }
        g
    }

    fn xy(x: i16, y: i16) -> u32 {
        x as u16 as u32 | (y as u16 as u32) << 16
    }

    #[test]
    fn rtps_rotates_translates_and_projects() {
        let mut g = gte(&[&RT_ONE[..], &SCREEN, &[(0, xy(100, -50)), (1, 1000)]].concat());
        assert_eq!(g.command(SF | 0x01), 15);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [100, -50i32 as u32, 1000], "MAC1-3");
        assert_eq!([g.read(9), g.read(10), g.read(11)], [100, -50i32 as u32, 1000], "IR1-3");
        assert_eq!(g.read(19), 1000, "SZ3");
        assert_eq!(g.read(14), xy(260, 70), "SX2 = 160 + 100 * 1000/1000, SY2 = 120 - 50");
        assert_eq!(g.read(24), 0x80_0000, "MAC0 = DQB + DQA * 1.0");
        assert_eq!(g.read(8), 0x800, "IR0 = MAC0 / 1000h");
        assert_eq!(g.read(63), 0);
    }

    #[test]
    fn rtps_divide_overflow_saturates_the_quotient_and_the_screen() {
        let mut g = gte(&[&RT_ONE[..], &SCREEN, &[(0, xy(2000, 0)), (1, 100)]].concat());
        g.command(SF | 0x01);
        // H >= 2 * SZ3: the quotient is 1FFFFh; SX = 160 + 2000 * 1FFFFh / 10000h = 4159
        assert_eq!(g.read(14), xy(0x3FF, 120));
        assert_eq!(g.read(24), 128, "MAC0 = 1000000h - 80h * 1FFFFh");
        assert_eq!(g.read(8), 0);
        assert_eq!(g.read(63), (1 << 31) | (1 << 17) | (1 << 14));
    }

    #[test]
    fn rtps_checks_ir3_as_if_lm_were_0() {
        let regs = [&RT_ONE[..], &SCREEN, &[(0, 0), (1, (-100i32) as u32)]].concat();
        let mut g = gte(&regs);
        g.command(SF | LM | 0x01);
        assert_eq!(g.read(11), 0, "IR3 limited by lm");
        assert_eq!(g.read(63) & (1 << 22), 0, "but MAC3 = -100 fits -8000h..7FFFh: no IR3 flag");
        assert_eq!(g.read(19), 0, "SZ3 limited to 0");
        assert_eq!(g.read(63), (1 << 31) | (1 << 18) | (1 << 17), "SZ3 and the divide");
        let mut g = gte(&regs);
        g.command(SF | LM | 0x12 | 3 << 13); // MVMVA rt*v0, lm=1: the usual rule
        assert_eq!(g.read(11), 0);
        assert_eq!(g.read(63), 1 << 22);
    }

    #[test]
    fn rtpt_projects_three_points_and_depth_cues_the_last() {
        let vs = [(0, xy(100, -50)), (1, 1000), (2, xy(100, 100)), (3, 2000), (4, xy(-100, 0)), (5, 800)];
        let mut g = gte(&[&RT_ONE[..], &SCREEN, &vs].concat());
        assert_eq!(g.command(SF | 0x30), 23);
        assert_eq!([g.read(12), g.read(13), g.read(14)], [xy(260, 70), xy(210, 170), xy(35, 120)]);
        assert_eq!([g.read(17), g.read(18), g.read(19)], [1000, 2000, 800]);
        assert_eq!(g.read(24), 0x60_0000, "MAC0 = DQB + DQA * 1000/800");
        assert_eq!(g.read(8), 0x600);
        assert_eq!(g.read(63), 0);
    }

    #[test]
    fn nclip_gives_the_winding_of_the_xy_fifo() {
        let mut g = gte(&[(12, xy(0, 0)), (13, xy(10, 0)), (14, xy(0, 10))]);
        assert_eq!(g.command(0x06), 8);
        assert_eq!(g.read(24), 100);
        let mut g = gte(&[(12, xy(0, 0)), (13, xy(0, 10)), (14, xy(10, 0))]);
        g.command(0x06);
        assert_eq!(g.read(24), -100i32 as u32);
    }

    #[test]
    fn avsz3_and_avsz4_average_z_into_otz() {
        let mut g = gte(&[(16, 400), (17, 100), (18, 200), (19, 300), (61, 0x555), (62, 0x400)]);
        assert_eq!(g.command(0x2D), 5);
        assert_eq!((g.read(24), g.read(7)), (819_000, 199), "MAC0 = 555h * 600, OTZ = MAC0 / 1000h");
        assert_eq!(g.command(0x2E), 6);
        assert_eq!((g.read(24), g.read(7)), (1_024_000, 250));
        let mut g = gte(&[(17, 100), (61, 0xFFFF)]); // ZSF3 = -1
        g.command(0x2D);
        assert_eq!((g.read(7), g.read(63)), (0, (1 << 31) | (1 << 18)), "OTZ limited to 0");
    }

    #[test]
    fn op_is_the_outer_product_of_rt_s_diagonal_and_ir() {
        let regs = [&RT_ONE[..], &[(9, 100), (10, 200), (11, 300)]].concat();
        let mut g = gte(&regs);
        assert_eq!(g.command(SF | 0x0C), 6);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [100, -200i32 as u32, 100]);
        assert_eq!(g.read(63), 0);
        let mut g = gte(&regs);
        g.command(SF | LM | 0x0C);
        assert_eq!(g.read(10), 0, "IR2 limited to 0 by lm");
        assert_eq!(g.read(63), (1 << 31) | (1 << 23));
    }

    #[test]
    fn sqr_squares_ir() {
        let regs = [(9, 3), (10, -4i32 as u32), (11, 0x100)];
        let mut g = gte(&regs);
        assert_eq!(g.command(0x28), 5);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [9, 16, 0x10000]);
        assert_eq!([g.read(9), g.read(10), g.read(11)], [9, 16, 0x7FFF]);
        assert_eq!(g.read(63), 1 << 22, "IR3 saturated, not an error bit");
        let mut g = gte(&regs);
        g.command(SF | 0x28);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0, 0, 0x10]);
    }

    #[test]
    fn mvmva_picks_matrix_vector_and_translation() {
        let mvmva = |mx: u32, v: u32, cv: u32| 0x12 | mx << 17 | v << 15 | cv << 13;
        let mut g = gte(&[&RT_ONE[..], &[(0, xy(100, 200)), (1, 300), (37, 1), (38, 2), (39, 3)]].concat());
        assert_eq!(g.command(SF | mvmva(0, 0, 0)), 8);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [101, 202, 303], "RT * V0 + TR");
        let mut g = gte(&[(40, 0x2000), (42, 0x2000), (44, 0x2000), (2, xy(1, 2)), (3, 3)]);
        g.command(mvmva(1, 1, 3));
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0x2000, 0x4000, 0x6000], "LLM * V1, no translation, sf=0");
        let lcm = [(48, 0x1000), (50, 0x1000), (52, 0x1000)];
        let mut g = gte(&[&lcm[..], &[(9, 10), (10, 20), (11, 30), (45, 5), (46, 5), (47, 5)]].concat());
        g.command(SF | mvmva(2, 3, 1));
        assert_eq!([g.read(25), g.read(26), g.read(27)], [15, 25, 35], "LCM * IR + BK");
        // mx = 3: [-R*10h, R*10h, IR0; RT13 x3; RT22 x3]
        let mut g = gte(&[(6, 1), (8, 0x10), (33, 2), (34, 3), (9, 1), (10, 1), (11, 1)]);
        g.command(mvmva(3, 3, 3));
        assert_eq!([g.read(25), g.read(26), g.read(27)], [16, 6, 9], "the garbage matrix");
    }

    #[test]
    fn mvmva_with_the_far_colour_loses_it_and_the_first_column() {
        let regs = [&RT_ONE[..], &[(0, xy(100, 200)), (1, 300), (53, 1000), (54, 2000), (55, 3000)]].concat();
        let mut g = gte(&regs);
        g.command(SF | 0x12 | 2 << 13);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0, 200, 300], "not 1100, 2200, 3300");
        assert_eq!(g.read(63), 0);
        // the lost part still sets the flags: FC1 * 1000h + 1000h * 100 is past 43 bits
        let mut g = gte(&[&regs[..], &[(53, 0x7FFF_FFFF)]].concat());
        g.command(SF | 0x12 | 2 << 13);
        assert_eq!((g.read(25), g.read(9)), (0, 0));
        assert_eq!(g.read(63), (1 << 31) | (1 << 30) | (1 << 24));
    }

    #[test]
    fn gpf_and_gpl_weight_ir_by_ir0() {
        let regs = [(6, 0x2A00_0000), (8, 0x800), (9, 100), (10, 200), (11, 300)];
        let mut g = gte(&regs);
        assert_eq!(g.command(SF | 0x3D), 5);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [50, 100, 150]);
        assert_eq!(g.read(22), 0x2A09_0603, "the colour FIFO gets MAC / 16 and CODE");
        let mut g = gte(&[&regs[..], &[(25, 1000), (26, 2000), (27, 3000)]].concat());
        assert_eq!(g.command(SF | 0x3E), 5);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [1050, 2100, 3150], "MAC + IR * IR0");
        assert_eq!(g.read(22), 0x2AC4_8341);
    }

    #[test]
    fn an_unknown_function_only_clears_flag() {
        let mut g = gte(&[&RT_ONE[..], &SCREEN, &[(0, xy(1, 2)), (9, 5), (63, 0x0002_0000)]].concat());
        let before: Vec<u32> = (0..63).map(|r| g.read(r)).collect();
        assert_eq!(g.command(SF | 0x07), 1);
        assert_eq!((0..63).map(|r| g.read(r)).collect::<Vec<_>>(), before);
        assert_eq!(g.read(63), 0);
    }

    #[test]
    fn functions_00h_and_1ah_run_rtps_and_dcpl() {
        let regs = [
            &RT_ONE[..],
            &SCREEN,
            &[(0, xy(100, -50)), (1, 1000), (6, 0x2040_6080), (8, 0x800), (9, 0x1234), (10, 0x7FFF), (11, 0x80)],
            &[(21, 0x1234), (53, 0xFF0), (54, 0x20), (55, 0x7FFF_FFFF), (63, 0xFFFF_FFFF)],
        ]
        .concat();
        for (alias, real) in [(0x00, 0x01), (0x1A, 0x29)] {
            for flags in [0, SF, LM, SF | LM] {
                let (mut a, mut b) = (gte(&regs), gte(&regs));
                assert_eq!(a.command(flags | alias), b.command(flags | real));
                assert!((0..64).all(|r| a.read(r) == b.read(r)), "function {alias:02X}h, flags {flags:X}");
            }
        }
    }

    #[test]
    fn functions_00h_and_1ah_are_labelled_with_the_function_used() {
        assert_eq!(describe(SF | 0x00), "RTPS sf=1 lm=0 (function 00h)");
        assert_eq!(describe(LM | 0x1A), "DCPL sf=0 lm=1 (function 1Ah)");
    }

    #[test]
    fn a_command_keeps_the_gte_busy_for_its_cycles() {
        let mut g = Gte::default();
        assert_eq!(g.command(SF | 0x30), 23);
        assert_eq!((g.busy(), g.op()), (23, SF | 0x30));
        for _ in 0..23 {
            assert!(g.tick());
        }
        assert!(!g.tick());
    }

    #[test]
    fn commands_are_described_with_their_fields() {
        assert_eq!(describe(SF | 0x30), "RTPT sf=1 lm=0");
        assert_eq!(describe(LM | 0x1E), "NCS sf=0 lm=1");
        assert_eq!(describe(SF | 0x12), "MVMVA rt*v0+tr sf=1 lm=0");
        assert_eq!(describe(LM | 0x12 | 1 << 17 | 3 << 15 | 3 << 13), "MVMVA llm*ir sf=0 lm=1");
        assert_eq!(describe(SF | 0x06), "NCLIP");
        assert_eq!(describe(0x07), "GTE function 07h (not a command)");
    }

    /// LLM = LCM = identity, BK = (10h, 20h, 30h), RGBC = (80h, 40h, 20h) with CODE 55h.
    const LIGHTS: [(u32, u32); 10] = [
        (40, 0x1000),
        (42, 0x1000),
        (44, 0x1000),
        (48, 0x1000),
        (50, 0x1000),
        (52, 0x1000),
        (45, 0x10),
        (46, 0x20),
        (47, 0x30),
        (6, 0x5520_4080),
    ];

    #[test]
    fn ncs_lights_a_normal() {
        let mut g = gte(&[&LIGHTS[..], &[(0, 0x1000), (1, 0)]].concat());
        assert_eq!(g.command(SF | 0x1E), 14);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0x1010, 0x20, 0x30], "BK + LCM * (LLM * V0)");
        assert_eq!(g.read(22), 0x5503_02FF, "R 101h saturated to FFh");
        assert_eq!(g.read(63), 1 << 21);
    }

    #[test]
    fn nct_lights_v0_to_v2() {
        let mut g = gte(&[&LIGHTS[..], &[(0, 0x1000), (1, 0), (2, 0x1000 << 16), (3, 0), (4, 0), (5, 0x800)]].concat());
        assert_eq!(g.command(SF | 0x20), 30);
        assert_eq!([g.read(20), g.read(21), g.read(22)], [0x5503_02FF, 0x5503_FF01, 0x5583_0201]);
        assert_eq!(g.read(63), (1 << 21) | (1 << 20));
    }

    #[test]
    fn nccs_multiplies_the_light_by_rgbc() {
        let mut g = gte(&[&LIGHTS[..], &[(0, 0x1000), (1, 0)]].concat());
        assert_eq!(g.command(SF | 0x1B), 17);
        // [R * IR1, G * IR2, B * IR3] SHL 4 SAR 12: 80h * 1010h, 40h * 20h, 20h * 30h
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0x808, 8, 6]);
        assert_eq!(g.read(22), 0x5500_0080);
        assert_eq!(g.read(63), 0);
    }

    #[test]
    fn ncds_cues_towards_the_far_colour_with_ir_limited_as_if_lm_were_0() {
        // FC = black, IR0 = half: halfway from (808h, 8, 6); lm=1, but the step towards FC goes
        // negative without a flag
        let mut g = gte(&[&LIGHTS[..], &[(0, 0x1000), (1, 0), (8, 0x800)]].concat());
        assert_eq!(g.command(SF | LM | 0x13), 19);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0x404, 4, 3]);
        assert_eq!(g.read(22), 0x5500_0040);
        assert_eq!(g.read(63), 0);
    }

    #[test]
    fn the_triple_forms_equal_three_single_ones() {
        let regs = [
            &LIGHTS[..],
            &[(0, xy(0x800, -0x400)), (1, 0x300), (2, xy(-0x1000, 0x123)), (3, 0x7FF)],
            &[(4, xy(5, 0xC00)), (5, -0x900i32 as u32)],
            &[(8, 0x678), (53, 0x456), (54, 0x89A), (55, 0x123), (41, 0x0123_0456), (49, 0x0FFF_F000)],
        ]
        .concat();
        for (triple, single) in [(0x20, 0x1E), (0x3F, 0x1B), (0x16, 0x13)] {
            let mut t = gte(&regs);
            t.command(SF | triple);
            for n in 0..3u32 {
                let mut s = gte(&regs);
                s.write(0, s.read(2 * n));
                s.write(1, s.read(2 * n + 1));
                s.command(SF | single);
                assert_eq!(t.read(20 + n), s.read(22), "{} on V{n}", describe(SF | triple));
            }
        }
    }

    #[test]
    fn cc_and_cdp_colour_ir_through_the_light_colour_matrix() {
        let regs = [(48, 0x1000), (50, 0x1000), (52, 0x1000), (6, 0x0180_8080), (9, 0x1000), (10, 0x800), (11, 0)];
        let mut g = gte(&regs);
        assert_eq!(g.command(SF | 0x1C), 11);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0x800, 0x400, 0]);
        assert_eq!(g.read(22), 0x0100_4080);
        // IR0 = 1.0: all the way to the far colour
        let mut g = gte(&[&regs[..], &[(8, 0x1000), (53, 0x100), (54, 0x200), (55, 0x300)]].concat());
        assert_eq!(g.command(SF | 0x14), 13);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0x100, 0x200, 0x300]);
        assert_eq!(g.read(22), 0x0130_2010);
    }

    #[test]
    fn dcpl_cues_rgbc_times_ir() {
        let mut g = gte(&[(6, 0x0080_8080), (8, 0x800), (9, 0x1000), (10, 0x1000), (11, 0x1000)]);
        assert_eq!(g.command(SF | 0x29), 8);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0x400, 0x400, 0x400], "halfway from 800h to black");
        assert_eq!(g.read(22), 0x0040_4040);
    }

    #[test]
    fn dpcs_and_dpct_cue_colours_towards_the_far_colour() {
        let mut g = gte(&[(6, 0x0780_8080), (8, 0x800), (53, 0xFF0), (54, 0), (55, 0x800)]);
        assert_eq!(g.command(SF | 0x10), 8);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0xBF8, 0x400, 0x800], "halfway from 800h to FC");
        assert_eq!(g.read(22), 0x0780_40BF);
        // DPCT: each step takes RGB0, the FIFO's oldest, and CODE from RGBC
        let mut g = gte(&[(6, 0x0900_0000), (8, 0x800), (20, 0x80), (21, 0x8000), (22, 0x80_0000)]);
        assert_eq!(g.command(SF | 0x2A), 17);
        assert_eq!([g.read(20), g.read(21), g.read(22)], [0x0900_0040, 0x0900_4000, 0x0940_0000]);
    }

    #[test]
    fn intpl_interpolates_ir_and_the_far_colour() {
        let mut g = gte(&[(8, 0x800), (9, 0x100), (10, 0x200), (11, 0x300), (53, 0x300), (54, 0x200), (55, 0x100)]);
        assert_eq!(g.command(SF | 0x11), 8);
        assert_eq!([g.read(25), g.read(26), g.read(27)], [0x200, 0x200, 0x200]);
        assert_eq!(g.read(22), 0x0020_2020);
    }
}
