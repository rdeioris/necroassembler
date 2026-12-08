//! The GTE (COP2), the PlayStation's geometry coprocessor. The CPU moves words in and out with
//! mfc2/mtc2 (data registers 0-31), cfc2/ctc2 (control registers 32-63 here) and lwc2/swc2, and
//! starts commands with `cop2 imm25`. Data registers: V0-V2 (16-bit x, y, z), RGBC, OTZ, IR0-IR3,
//! the screen XY FIFO (SXY0-2, pushed by writing SXYP), the Z FIFO (SZ0-3), the colour FIFO
//! (RGB0-2), MAC0-MAC3, IRGB/ORGB (IR1-3 as 5-bit colours) and LZCS/LZCR (count leading bits).
//! Control registers: the rotation, light and light colour matrices (RT, LLM, LCM, 3x3 signed
//! 1.3.12), the translation TR, background colour BK, far colour FC, the screen offset OFX/OFY,
//! the projection distance H, depth cueing DQA/DQB, the average-Z factors ZSF3/ZSF4, and FLAG.
//! 16-bit registers read sign-extended except SZ0-3 and OTZ; H reads sign-extended too, a known
//! hardware bug. A command runs in one step (math.rs, commands.rs) and then keeps the GTE busy for
//! its cycle count (timing.rs); the CPU waits for it like MFLO waits for the multiplier.

mod commands;
mod math;

pub use self::commands::describe;
use crate::psx::timing;
use crate::{Component, Reader, Writer};

/// FLAG's error bits, 30-23 and 18-13: bit 31 is their OR. IR3 (22), the colours (21-19) and IR0
/// (12) are not errors.
const FLAG_ERRORS: u32 = 0x7F87_E000;
/// FLAG's bits a command or a write can set; bit 31 is computed.
const FLAG_BITS: u32 = 0x7FFF_F000;

/// The 64 registers' names (psx-spx's), data then control.
pub const NAMES: [&str; 64] = [
    "vxy0", "vz0", "vxy1", "vz1", "vxy2", "vz2", "rgbc", "otz", "ir0", "ir1", "ir2", "ir3", "sxy0", "sxy1", "sxy2",
    "sxyp", "sz0", "sz1", "sz2", "sz3", "rgb0", "rgb1", "rgb2", "res1", "mac0", "mac1", "mac2", "mac3", "irgb", "orgb",
    "lzcs", "lzcr", "rt11rt12", "rt13rt21", "rt22rt23", "rt31rt32", "rt33", "trx", "try", "trz", "l11l12", "l13l21",
    "l22l23", "l31l32", "l33", "rbk", "gbk", "bbk", "lr1lr2", "lr3lg1", "lg2lg3", "lb1lb2", "lb3", "rfc", "gfc", "bfc",
    "ofx", "ofy", "h", "dqa", "dqb", "zsf3", "zsf4", "flag",
];

/// FLAG's named bits, from bit 31 down to bit 12.
pub const FLAG_NAMES: [(u32, &str); 20] = [
    (31, "error"),
    (30, "mac1+"),
    (29, "mac2+"),
    (28, "mac3+"),
    (27, "mac1-"),
    (26, "mac2-"),
    (25, "mac3-"),
    (24, "ir1"),
    (23, "ir2"),
    (22, "ir3"),
    (21, "r"),
    (20, "g"),
    (19, "b"),
    (18, "sz3/otz"),
    (17, "divide"),
    (16, "mac0+"),
    (15, "mac0-"),
    (14, "sx2"),
    (13, "sy2"),
    (12, "ir0"),
];

#[derive(Clone, Default)]
pub struct Gte {
    /// V0-V2: x, y, z.
    v: [[i16; 3]; 3],
    /// R, G, B, CODE.
    rgbc: [u8; 4],
    otz: u16,
    /// IR0-IR3.
    ir: [i16; 4],
    /// SXY0-SXY2: x, y.
    sxy: [[i16; 2]; 3],
    sz: [u16; 4],
    /// RGB0-RGB2: R, G, B, CODE.
    rgb: [[u8; 4]; 3],
    res1: u32,
    /// MAC0-MAC3.
    mac: [i32; 4],
    lzcs: u32,
    rt: [[i16; 3]; 3],
    tr: [i32; 3],
    llm: [[i16; 3]; 3],
    bk: [i32; 3],
    lcm: [[i16; 3]; 3],
    fc: [i32; 3],
    ofx: i32,
    ofy: i32,
    h: u16,
    dqa: i16,
    dqb: i32,
    zsf3: i16,
    zsf4: i16,
    flag: u32,
    /// Cycles the last command still keeps the GTE busy.
    busy: u32,
    /// The last command word, for the GTE lane's label.
    op: u32,
}

/// Two 16-bit halves as one register.
fn pair(lo: i16, hi: i16) -> u32 {
    lo as u16 as u32 | (hi as u16 as u32) << 16
}

/// FLAG with bit 31 set when any error bit is.
fn with_error(f: u32) -> u32 {
    f | if f & FLAG_ERRORS != 0 { 1 << 31 } else { 0 }
}

impl Gte {
    /// The matrix of control registers 32-36 (0), 40-44 (1) or 48-52 (2).
    fn matrix_mut(&mut self, k: u32) -> &mut [[i16; 3]; 3] {
        match k {
            0 => &mut self.rt,
            1 => &mut self.llm,
            _ => &mut self.lcm,
        }
    }

    fn matrix(&self, k: u32) -> &[[i16; 3]; 3] {
        match k {
            0 => &self.rt,
            1 => &self.llm,
            _ => &self.lcm,
        }
    }

    /// IRGB/ORGB as read: IR1-3 divided by 80h, each limited to 0-1Fh.
    fn orgb(&self) -> u32 {
        let c = |v: i16| ((v >> 7).clamp(0, 0x1F)) as u32;
        c(self.ir[1]) | c(self.ir[2]) << 5 | c(self.ir[3]) << 10
    }

    /// Register `reg` (0-31 data, 32-63 control) as mfc2/cfc2/swc2 see it.
    pub fn read(&self, reg: u32) -> u32 {
        let reg = reg & 63;
        let r = reg as usize;
        match reg {
            0 | 2 | 4 => pair(self.v[r / 2][0], self.v[r / 2][1]),
            1 | 3 | 5 => self.v[r / 2][2] as i32 as u32,
            6 => u32::from_le_bytes(self.rgbc),
            7 => self.otz as u32,
            8..=11 => self.ir[r - 8] as i32 as u32,
            12..=15 => pair(self.sxy[(r - 12).min(2)][0], self.sxy[(r - 12).min(2)][1]),
            16..=19 => self.sz[r - 16] as u32,
            20..=22 => u32::from_le_bytes(self.rgb[r - 20]),
            23 => self.res1,
            24..=27 => self.mac[r - 24] as u32,
            28 | 29 => self.orgb(),
            30 => self.lzcs,
            31 => {
                if self.lzcs & 0x8000_0000 != 0 {
                    self.lzcs.leading_ones()
                } else {
                    self.lzcs.leading_zeros()
                }
            }
            32..=36 | 40..=44 | 48..=52 => {
                let m = self.matrix((reg - 32) / 8);
                let e = |n: usize| m[n / 3][n % 3];
                match ((reg - 32) % 8) as usize {
                    4 => e(8) as i32 as u32,
                    k => pair(e(2 * k), e(2 * k + 1)),
                }
            }
            37..=39 => self.tr[r - 37] as u32,
            45..=47 => self.bk[r - 45] as u32,
            53..=55 => self.fc[r - 53] as u32,
            56 => self.ofx as u32,
            57 => self.ofy as u32,
            58 => self.h as i16 as i32 as u32,
            59 => self.dqa as i32 as u32,
            60 => self.dqb as u32,
            61 => self.zsf3 as i32 as u32,
            62 => self.zsf4 as i32 as u32,
            _ => self.flag,
        }
    }

    /// Writes register `reg` (0-31 data, 32-63 control) as mtc2/ctc2/lwc2 do. A 16-bit register
    /// keeps the low half; SXYP pushes onto the XY FIFO; IRGB sets IR1-3; ORGB and LZCR are
    /// read-only; FLAG keeps bits 12-30.
    pub fn write(&mut self, reg: u32, v: u32) {
        let (lo, hi) = (v as i16, (v >> 16) as i16);
        let r = (reg & 63) as usize;
        match reg & 63 {
            0 | 2 | 4 => (self.v[r / 2][0], self.v[r / 2][1]) = (lo, hi),
            1 | 3 | 5 => self.v[r / 2][2] = lo,
            6 => self.rgbc = v.to_le_bytes(),
            7 => self.otz = v as u16,
            8..=11 => self.ir[r - 8] = lo,
            12..=14 => self.sxy[r - 12] = [lo, hi],
            15 => self.sxy = [self.sxy[1], self.sxy[2], [lo, hi]],
            16..=19 => self.sz[r - 16] = v as u16,
            20..=22 => self.rgb[r - 20] = v.to_le_bytes(),
            23 => self.res1 = v,
            24..=27 => self.mac[r - 24] = v as i32,
            28 => {
                for k in 0..3 {
                    self.ir[k + 1] = (((v >> (5 * k)) & 0x1F) << 7) as i16;
                }
            }
            29 | 31 => {}
            30 => self.lzcs = v,
            32..=36 | 40..=44 | 48..=52 => {
                let k = (r - 32) % 8;
                let m = self.matrix_mut((reg & 63) / 8 - 4);
                if k == 4 {
                    m[2][2] = lo;
                } else {
                    m[(2 * k) / 3][(2 * k) % 3] = lo;
                    m[(2 * k + 1) / 3][(2 * k + 1) % 3] = hi;
                }
            }
            37..=39 => self.tr[r - 37] = v as i32,
            45..=47 => self.bk[r - 45] = v as i32,
            53..=55 => self.fc[r - 53] = v as i32,
            56 => self.ofx = v as i32,
            57 => self.ofy = v as i32,
            58 => self.h = v as u16,
            59 => self.dqa = lo,
            60 => self.dqb = v as i32,
            61 => self.zsf3 = lo,
            62 => self.zsf4 = lo,
            _ => self.flag = with_error(v & FLAG_BITS),
        }
    }

    /// Runs a command (the low 25 bits of a `cop2` instruction) at once: FLAG is cleared, then
    /// set by the arithmetic. The GTE is then busy for the returned number of cycles.
    pub fn command(&mut self, word: u32) -> u32 {
        self.flag = 0;
        self.run(word);
        self.flag = with_error(self.flag & FLAG_BITS);
        self.op = word & 0x1FF_FFFF;
        self.busy = timing::gte_cycles(word & 63);
        self.busy
    }

    /// One cycle passes: true if the GTE was busy during it.
    pub fn tick(&mut self) -> bool {
        let busy = self.busy > 0;
        self.busy = self.busy.saturating_sub(1);
        busy
    }

    /// Cycles the last command still keeps the GTE busy.
    pub fn busy(&self) -> u32 {
        self.busy
    }

    /// The last command word.
    pub fn op(&self) -> u32 {
        self.op
    }

    /// The names of FLAG's set bits, bit 31 first.
    pub fn flags(&self) -> Vec<&'static str> {
        FLAG_NAMES.iter().filter(|(b, _)| self.flag & (1 << b) != 0).map(|(_, n)| *n).collect()
    }
}

/// Saved as the 64 registers as read, then restored by writing them back, except those a read
/// derives from others (SXYP, IRGB, ORGB, LZCR), whose writes would have side effects.
impl Component for Gte {
    fn save(&self, w: &mut Writer) {
        for reg in 0..64 {
            w.u32(self.read(reg));
        }
        w.u32(self.busy);
        w.u32(self.op);
    }
    fn restore(&mut self, r: &mut Reader) {
        for reg in 0..64 {
            let v = r.u32();
            if !matches!(reg, 15 | 28 | 29 | 31) {
                self.write(reg, v);
            }
        }
        self.busy = r.u32();
        self.op = r.u32();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_bit_registers_read_sign_extended_except_sz_and_otz() {
        let mut g = Gte::default();
        g.write(1, 0x1234_8000); // VZ0
        g.write(9, 0x0000_8001); // IR1
        g.write(36, 0x1234_8765); // RT33
        g.write(44, 0x0000_F000); // L33
        g.write(52, 0x7777_7FFF); // LB3
        g.write(59, 0x0001_8000); // DQA
        g.write(16, 0xFFFF_8000); // SZ0
        g.write(7, 0x0001_8765); // OTZ
        assert_eq!(g.read(1), 0xFFFF_8000);
        assert_eq!(g.read(9), 0xFFFF_8001);
        assert_eq!(g.read(36), 0xFFFF_8765);
        assert_eq!(g.read(44), 0xFFFF_F000);
        assert_eq!(g.read(52), 0x0000_7FFF);
        assert_eq!(g.read(59), 0xFFFF_8000);
        assert_eq!(g.read(16), 0x0000_8000, "SZ0 zero-extended");
        assert_eq!(g.read(7), 0x0000_8765, "OTZ zero-extended");
    }

    #[test]
    fn h_reads_sign_extended_although_it_is_unsigned() {
        let mut g = Gte::default();
        g.write(58, 0x0000_8000);
        assert_eq!(g.read(58), 0xFFFF_8000);
        g.write(58, 0x1234_7FFF);
        assert_eq!(g.read(58), 0x0000_7FFF);
    }

    #[test]
    fn matrix_pairs_and_32_bit_registers_read_back_whole() {
        let mut g = Gte::default();
        let pairs = [(32, 0x8001_7FFF), (33, 0x1234_5678), (40, 0xFFFF_0001), (51, 0x0002_0003), (37, 0x8000_0000)];
        for (reg, v) in pairs {
            g.write(reg, v);
            assert_eq!(g.read(reg), v, "register {reg}");
        }
        for reg in [6, 20, 23, 24, 27, 60] {
            g.write(reg, 0xDEAD_BEEF);
            assert_eq!(g.read(reg), 0xDEAD_BEEF, "register {reg}");
        }
    }

    #[test]
    fn sxyp_pushes_onto_the_xy_fifo_and_reads_as_sxy2() {
        let mut g = Gte::default();
        g.write(12, 0x0001_0001);
        g.write(13, 0x0002_0002);
        g.write(14, 0x0003_0003);
        g.write(15, 0x0004_0004);
        assert_eq!((g.read(12), g.read(13), g.read(14)), (0x0002_0002, 0x0003_0003, 0x0004_0004));
        assert_eq!(g.read(15), 0x0004_0004);
    }

    #[test]
    fn irgb_sets_ir1_to_ir3_and_orgb_reads_them_back_saturated() {
        let mut g = Gte::default();
        g.write(28, 0xFFFF_FFFF);
        assert_eq!((g.read(9), g.read(10), g.read(11)), (0xF80, 0xF80, 0xF80), "5 bits times 80h");
        assert_eq!((g.read(28), g.read(29)), (0x7FFF, 0x7FFF));
        g.write(9, 0xFFFF_FFFB); // -5: 0
        g.write(10, 0x7FFF); // FFh: 1Fh
        g.write(11, 0x0100); // 2
        assert_eq!(g.read(29), 0x0800 | 0x03E0);
        g.write(29, 0); // read-only
        assert_eq!(g.read(29), 0x0BE0);
        assert_eq!(g.read(28), g.read(29));
    }

    #[test]
    fn lzcr_counts_the_leading_bits_equal_to_the_sign() {
        let mut g = Gte::default();
        for (v, n) in [(0, 32), (0xFFFF_FFFF, 32), (1, 31), (0x0000_1000, 19), (0xFFF0_0000, 12), (0x8000_0000, 1)] {
            g.write(30, v);
            assert_eq!(g.read(31), n, "LZCS {v:08X}");
        }
        g.write(31, 5); // read-only
        assert_eq!(g.read(31), 1);
        assert_eq!(g.read(30), 0x8000_0000);
    }

    #[test]
    fn flag_keeps_bits_12_to_30_and_bit_31_ors_the_errors() {
        let mut g = Gte::default();
        g.write(63, 0xFFFF_FFFF);
        assert_eq!(g.read(63), 0xFFFF_F000);
        g.write(63, 0x0000_1FFF); // IR0 saturated: not an error
        assert_eq!(g.read(63), 0x0000_1000);
        g.write(63, 0x0002_0000); // divide overflow: an error
        assert_eq!(g.read(63), 0x8002_0000);
        g.write(63, 0x0080_0000); // IR2 saturated: an error
        assert_eq!(g.read(63), 0x8080_0000);
        g.write(63, 0x0040_0000); // IR3 saturated: not one (bit 22 is outside 23-30)
        assert_eq!(g.read(63), 0x0040_0000);
        g.write(63, 0x0008_0000); // colour B saturated: not an error
        assert_eq!(g.read(63), 0x0008_0000);
        assert_eq!(g.flags(), ["b"]);
    }

    #[test]
    fn save_and_restore_give_back_every_register() {
        let mut a = Gte::default();
        for reg in 0..64 {
            a.write(reg, 0x9E37_79B9u32.wrapping_mul(reg + 1));
        }
        a.write(15, 0x1111_2222);
        a.busy = 7;
        a.op = 0x0008_0030;
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Gte::default();
        b.restore(&mut Reader::new(&w.buf));
        for reg in 0..64 {
            assert_eq!(b.read(reg), a.read(reg), "{}", NAMES[reg as usize]);
        }
        assert_eq!((b.busy(), b.op()), (7, 0x0008_0030));
    }

    #[test]
    fn the_busy_countdown_runs_down_once_a_cycle() {
        let mut g = Gte::default();
        assert!(!g.tick());
        g.busy = 2;
        assert!(g.tick());
        assert!(g.tick());
        assert!(!g.tick());
        assert_eq!(g.busy(), 0);
    }
}
