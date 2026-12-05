//! PowerPC 750CL ("Gekko" in the GameCube, "Broadway" in the Wii) in GNU as syntax, big-endian.
//!
//! - Registers are plain numbers (`addi 3,1,8`) or names: `r0`..`r31` (`sp` is r1, `rtoc` r2),
//!   `f0`..`f31`, `cr0`..`cr7`, with or without `%`. CR bit operands are expressions in which
//!   `cr0`..`cr7` and `lt`, `gt`, `eq`, `so`, `un` have their usual values (`4*cr1+eq`).
//! - Every 32-bit user and supervisor instruction of the 750, the floating point unit and the
//!   Gekko paired-single instructions (`ps_*`, `psq_l`/`psq_st`..., `dcbz_l`).
//! - The GNU extended mnemonics: `li`, `lis`, `la`, `mr`, `not`, `nop`, `sub`/`subi`...,
//!   `cmpw`/`cmplwi`..., the rotate and shift forms (`slwi`, `srwi`, `clrlwi`, `extrwi`,
//!   `inslwi`...), `rlwinm ra,rs,sh,mask`, the conditional branches (`beq`, `bnelr`, `bgectrl`,
//!   `bdnz`, `bdnzt`, `bt`/`bf`... with an optional CR field and a `+`/`-` prediction hint),
//!   traps (`twgti`, `trap`...), SPR moves (`mflr`, `mtctr`, `mtsprg 2,r3`, `mtibatu 0,r3`,
//!   `mftb`...) and the CR operations (`crset`, `crclr`, `crmove`, `crnot`).
//! - `x@l`, `x@h` and `x@ha` give the low half, high half and adjusted high half (for a
//!   sign-extended low half) of a value, for `lis r3,x@ha` / `addi r3,r3,x@l`.
//! - Branch operands are target addresses. `#` starts a comment; `.long` is 32 bits, `.short`
//!   and `.word` 16, `.align n` aligns to 2^n bytes.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::asm::{Ctx, Value};
use crate::cpu::{bad_operands, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::{Dialect, Tok, Token};
use crate::parse::Operand;

pub struct Ppc;

pub static PPC: Ppc = Ppc;

// ------------------------------------------------------------------------------- operand kinds

/// Checks on the base register of a load or store.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RaChk {
    None,
    /// Load with update: rA is neither r0 nor the loaded register.
    Load,
    /// Store (or floating point load) with update: rA is not r0.
    Store,
    /// lmw: rA is not one of the loaded registers.
    Lmw,
    /// lswx: the register is not rT.
    NotRt,
}

#[derive(Clone, Copy, Debug)]
enum K {
    /// General register at a shift.
    G(u32),
    /// The same general register in two fields (`mr ra,rs` is `or ra,rs,rs`).
    G2(u32, u32),
    /// rA (at 16) with a check against rT.
    Ra(RaChk),
    /// Floating point register.
    F(u32),
    /// CR field (3 bits).
    C(u32),
    /// Optional CR field (default cr0).
    OptC(u32),
    /// CR bit (5 bits), in one, two or three fields.
    Bit(u32),
    Bit2(u32, u32),
    Bit3,
    /// Signed 16-bit immediate.
    Si,
    /// Signed or unsigned 16-bit immediate (`addis`, `lis`).
    SiOpt,
    /// Unsigned 16-bit immediate.
    Ui,
    /// Signed 16-bit immediate, negated (`subi`).
    NegSi,
    /// Negated `SiOpt` (`subis`).
    NegSiOpt,
    /// `d(rA)` with a 16-bit displacement.
    D(RaChk),
    /// `d(rA)` with a 12-bit displacement (paired-single loads and stores).
    Dps(RaChk),
    /// Unsigned field: shift, bits.
    U(u32, u32),
    /// Optional `L` field of `cmp` (default 0).
    OptL,
    /// Byte count of `lswi`/`stswi` (1..32, 32 is encoded as 0); for `lswi` (true) rA cannot
    /// be one of the loaded registers.
    Nb(bool),
    /// Special purpose register number (10 bits, halves swapped).
    Spr,
    /// An SPR picked by an index: base + step * n, n in 0..=max.
    SprN(u32, u32, u32),
    /// Optional time base register of `mftb` (default 268).
    OptTbr,
    /// Optional branch hint of the LR and CTR branches (2 bits), left out from the end.
    OptBh,
    /// rB (at 11) with a check against rT.
    Rb(RaChk),
    /// Branch target: 14-bit displacement.
    Bd,
    /// Branch target: 24-bit displacement.
    Li,
}

impl K {
    fn optional(self) -> bool {
        matches!(self, K::OptC(_) | K::OptL | K::OptTbr | K::OptBh)
    }

    /// Optional operands that are left out from the end rather than from the start.
    fn trailing(self) -> bool {
        matches!(self, K::OptBh)
    }
}

/// How the operands are read.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// The operands in order.
    Ops(&'static [K]),
    /// `rlwinm`/`rlwimi` (`reg` false) and `rlwnm` (`reg` true): also with a 32-bit mask
    /// instead of MB, ME.
    Rlw(bool),
    /// Rotate and shift extended mnemonics.
    Rot(Rot),
    /// Conditional branch extended mnemonics. `cond` is the CR bit within the field for the
    /// forms that test one (with an optional CR field operand); `bi` is set for the forms that
    /// take a BI operand (`bt`, `bdnzt`...). `target` is false for the LR and CTR forms.
    Cond { cond: Option<u32>, bi: bool, target: bool },
    /// `bc BO,BI,target`, `bclr BO,BI`, `bcctr BO,BI`.
    Bc { target: bool },
}

#[derive(Clone, Copy, Debug)]
enum Rot {
    Extlwi,
    Extrwi,
    Inslwi,
    Insrwi,
    Rotlwi,
    Rotrwi,
    Slwi,
    Srwi,
    Clrlwi,
    Clrrwi,
    Clrlslwi,
}

#[derive(Clone, Copy, Debug)]
struct Ins {
    op: u32,
    form: Form,
    /// The branch target is absolute (AA set).
    abs: bool,
}

// ------------------------------------------------------------------------------- table

use K::*;

const RT_D: &[K] = &[G(21), D(RaChk::None)];
const RT_DU: &[K] = &[G(21), D(RaChk::Load)];
const RS_DU: &[K] = &[G(21), D(RaChk::Store)];
const RT_DM: &[K] = &[G(21), D(RaChk::Lmw)];
const FT_D: &[K] = &[F(21), D(RaChk::None)];
const FT_DU: &[K] = &[F(21), D(RaChk::Store)];
const RT_RA_RB: &[K] = &[G(21), G(16), G(11)];
const RT_RAU_RB: &[K] = &[G(21), Ra(RaChk::Load), G(11)];
const RS_RAU_RB: &[K] = &[G(21), Ra(RaChk::Store), G(11)];
const FT_RA_RB: &[K] = &[F(21), G(16), G(11)];
const FT_RAU_RB: &[K] = &[F(21), Ra(RaChk::Store), G(11)];
const RT_RA: &[K] = &[G(21), G(16)];
const RT_RA_SI: &[K] = &[G(21), G(16), Si];
const RA_RS_RB: &[K] = &[G(16), G(21), G(11)];
const RA_RS: &[K] = &[G(16), G(21)];
const RA_RS_UI: &[K] = &[G(16), G(21), Ui];
const RA_RS_SH: &[K] = &[G(16), G(21), U(11, 5)];
const RA_RB: &[K] = &[G(16), G(11)];
const RB: &[K] = &[G(11)];
const RT: &[K] = &[G(21)];
const RS: &[K] = &[G(21)];
const NONE: &[K] = &[];
const FT_FA_FB: &[K] = &[F(21), F(16), F(11)];
const FT_FA_FC: &[K] = &[F(21), F(16), F(6)];
const FT_FA_FC_FB: &[K] = &[F(21), F(16), F(6), F(11)];
const FT_FB: &[K] = &[F(21), F(11)];
const FT: &[K] = &[F(21)];
const BF_FA_FB: &[K] = &[C(23), F(16), F(11)];
const BT_BA_BB: &[K] = &[Bit(21), Bit(16), Bit(11)];

/// Variants a mnemonic has: a `.` form that sets CR0 (or CR1), an `o` form that sets XER[OV].
const RC: u8 = 1;
const OE: u8 = 2;

struct Table(HashMap<String, Ins>);

impl Table {
    fn add(&mut self, name: &str, op: u32, form: Form, flags: u8) {
        let ins = Ins { op, form, abs: false };
        self.0.insert(name.to_string(), ins);
        if flags & RC != 0 {
            self.0.insert(format!("{}.", name), Ins { op: op | 1, ..ins });
        }
        if flags & OE != 0 {
            self.0.insert(format!("{}o", name), Ins { op: op | 0x400, ..ins });
            self.0.insert(format!("{}o.", name), Ins { op: op | 0x401, ..ins });
        }
    }

    fn ops(&mut self, name: &str, op: u32, ops: &'static [K], flags: u8) {
        self.add(name, op, Form::Ops(ops), flags);
    }

    /// A branch with its `l` (link) and `a` (absolute) variants.
    fn branch(&mut self, name: &str, op: u32, form: Form, with_abs: bool) {
        for (suffix, lk, aa) in [("", 0, false), ("l", 1, false), ("a", 2, true), ("la", 3, true)] {
            if aa && !with_abs {
                continue;
            }
            self.0.insert(format!("{}{}", name, suffix), Ins { op: op | lk, form, abs: aa });
        }
    }
}

fn d(op: u32) -> u32 {
    op << 26
}

fn x(op: u32, xo: u32) -> u32 {
    op << 26 | xo << 1
}

fn x31(xo: u32) -> u32 {
    x(31, xo)
}

fn spr_field(n: u32) -> u32 {
    ((n & 0x1F) << 5 | (n >> 5)) << 11
}

/// Branch conditions: (name, BO for "branch if true", bit in the CR field).
const CONDS: &[(&str, u32, u32)] = &[
    ("lt", 12, 0),
    ("le", 4, 1),
    ("eq", 12, 2),
    ("ge", 4, 0),
    ("gt", 12, 1),
    ("nl", 4, 0),
    ("ne", 4, 2),
    ("ng", 4, 1),
    ("so", 12, 3),
    ("ns", 4, 3),
    ("un", 12, 3),
    ("nu", 4, 3),
];

/// Trap conditions (TO field).
const TRAPS: &[(&str, u32)] = &[
    ("lt", 16),
    ("le", 20),
    ("eq", 4),
    ("ge", 12),
    ("gt", 8),
    ("nl", 12),
    ("ne", 24),
    ("ng", 20),
    ("llt", 2),
    ("lle", 6),
    ("lge", 5),
    ("lgt", 1),
    ("lnl", 5),
    ("lng", 6),
];

/// Special purpose registers with their own `mt`/`mf` mnemonics: (name, number, can be read,
/// can be written).
const SPRS: &[(&str, u32, bool, bool)] = &[
    ("xer", 1, true, true),
    ("lr", 8, true, true),
    ("ctr", 9, true, true),
    ("dsisr", 18, true, true),
    ("dar", 19, true, true),
    ("dec", 22, true, true),
    ("sdr1", 25, true, true),
    ("srr0", 26, true, true),
    ("srr1", 27, true, true),
    ("sprg0", 272, true, true),
    ("sprg1", 273, true, true),
    ("sprg2", 274, true, true),
    ("sprg3", 275, true, true),
    ("ear", 282, true, true),
    ("tbl", 284, false, true),
    ("tbu", 285, false, true),
    ("pvr", 287, true, false),
];

fn table() -> &'static HashMap<String, Ins> {
    static T: OnceLock<HashMap<String, Ins>> = OnceLock::new();
    T.get_or_init(build)
}

fn build() -> HashMap<String, Ins> {
    let mut t = Table(HashMap::new());

    // ---- integer arithmetic
    t.ops("twi", d(3), &[U(21, 5), G(16), Si], 0);
    t.ops("mulli", d(7), RT_RA_SI, 0);
    t.ops("subfic", d(8), RT_RA_SI, 0);
    t.ops("cmpli", d(10), &[C(23), OptL, G(16), Ui], 0);
    t.ops("cmpi", d(11), &[C(23), OptL, G(16), Si], 0);
    t.ops("cmplwi", d(10), &[OptC(23), G(16), Ui], 0);
    t.ops("cmpwi", d(11), &[OptC(23), G(16), Si], 0);
    t.ops("addic", d(12), RT_RA_SI, 0);
    t.ops("addic.", d(13), RT_RA_SI, 0);
    t.ops("subic", d(12), &[G(21), G(16), NegSi], 0);
    t.ops("subic.", d(13), &[G(21), G(16), NegSi], 0);
    t.ops("addi", d(14), RT_RA_SI, 0);
    t.ops("li", d(14), &[G(21), Si], 0);
    t.ops("la", d(14), &[G(21), D(RaChk::None)], 0);
    t.ops("subi", d(14), &[G(21), G(16), NegSi], 0);
    t.ops("addis", d(15), &[G(21), G(16), SiOpt], 0);
    t.ops("lis", d(15), &[G(21), SiOpt], 0);
    t.ops("subis", d(15), &[G(21), G(16), NegSiOpt], 0);

    t.ops("cmp", x31(0), &[C(23), OptL, G(16), G(11)], 0);
    t.ops("cmpl", x31(32), &[C(23), OptL, G(16), G(11)], 0);
    t.ops("cmpw", x31(0), &[OptC(23), G(16), G(11)], 0);
    t.ops("cmplw", x31(32), &[OptC(23), G(16), G(11)], 0);
    t.ops("tw", x31(4), &[U(21, 5), G(16), G(11)], 0);
    t.ops("trap", x31(4) | 31 << 21, NONE, 0);
    for &(name, to) in TRAPS {
        t.ops(&format!("tw{}", name), x31(4) | to << 21, RA_RB, 0);
        t.ops(&format!("tw{}i", name), d(3) | to << 21, &[G(16), Si], 0);
    }
    t.ops("twu", x31(4) | 31 << 21, RA_RB, 0);
    t.ops("twui", d(3) | 31 << 21, &[G(16), Si], 0);

    for (name, xo) in [
        ("subfc", 8),
        ("addc", 10),
        ("subf", 40),
        ("subfe", 136),
        ("adde", 138),
        ("mullw", 235),
        ("add", 266),
        ("divwu", 459),
        ("divw", 491),
    ] {
        t.ops(name, x31(xo), RT_RA_RB, RC | OE);
    }
    // sub rd,ra,rb is subf rd,rb,ra
    t.ops("sub", x31(40), &[G(21), G(11), G(16)], RC | OE);
    t.ops("subc", x31(8), &[G(21), G(11), G(16)], RC | OE);
    for (name, xo) in [("neg", 104), ("subfze", 200), ("addze", 202), ("subfme", 232), ("addme", 234)] {
        t.ops(name, x31(xo), RT_RA, RC | OE);
    }
    t.ops("mulhwu", x31(11), RT_RA_RB, RC);
    t.ops("mulhw", x31(75), RT_RA_RB, RC);

    // ---- logical, shifts, rotates
    t.ops("ori", d(24), RA_RS_UI, 0);
    t.ops("oris", d(25), RA_RS_UI, 0);
    t.ops("xori", d(26), RA_RS_UI, 0);
    t.ops("xoris", d(27), RA_RS_UI, 0);
    t.ops("andi.", d(28), RA_RS_UI, 0);
    t.ops("andis.", d(29), RA_RS_UI, 0);
    t.ops("nop", d(24), NONE, 0);
    for (name, xo) in [
        ("slw", 24),
        ("and", 28),
        ("andc", 60),
        ("nor", 124),
        ("eqv", 284),
        ("xor", 316),
        ("orc", 412),
        ("or", 444),
        ("nand", 476),
        ("srw", 536),
        ("sraw", 792),
    ] {
        t.ops(name, x31(xo), RA_RS_RB, RC);
    }
    t.ops("srawi", x31(824), RA_RS_SH, RC);
    for (name, xo) in [("cntlzw", 26), ("extsh", 922), ("extsb", 954)] {
        t.ops(name, x31(xo), RA_RS, RC);
    }
    t.ops("mr", x31(444), &[G(16), G2(21, 11)], RC);
    t.ops("not", x31(124), &[G(16), G2(21, 11)], RC);
    t.add("rlwimi", d(20), Form::Rlw(false), RC);
    t.add("rlwinm", d(21), Form::Rlw(false), RC);
    t.add("rlwnm", d(23), Form::Rlw(true), RC);
    t.ops("rotlw", d(23) | 31 << 1, RA_RS_RB, RC);
    for (name, op, r) in [
        ("extlwi", 21, Rot::Extlwi),
        ("extrwi", 21, Rot::Extrwi),
        ("inslwi", 20, Rot::Inslwi),
        ("insrwi", 20, Rot::Insrwi),
        ("rotlwi", 21, Rot::Rotlwi),
        ("rotrwi", 21, Rot::Rotrwi),
        ("slwi", 21, Rot::Slwi),
        ("srwi", 21, Rot::Srwi),
        ("clrlwi", 21, Rot::Clrlwi),
        ("clrrwi", 21, Rot::Clrrwi),
        ("clrlslwi", 21, Rot::Clrlslwi),
    ] {
        t.add(name, d(op), Form::Rot(r), RC);
    }

    // ---- loads and stores
    for (name, op, ops) in [
        ("lwz", 32, RT_D),
        ("lwzu", 33, RT_DU),
        ("lbz", 34, RT_D),
        ("lbzu", 35, RT_DU),
        ("stw", 36, RT_D),
        ("stwu", 37, RS_DU),
        ("stb", 38, RT_D),
        ("stbu", 39, RS_DU),
        ("lhz", 40, RT_D),
        ("lhzu", 41, RT_DU),
        ("lha", 42, RT_D),
        ("lhau", 43, RT_DU),
        ("sth", 44, RT_D),
        ("sthu", 45, RS_DU),
        ("lmw", 46, RT_DM),
        ("stmw", 47, RT_D),
        ("lfs", 48, FT_D),
        ("lfsu", 49, FT_DU),
        ("lfd", 50, FT_D),
        ("lfdu", 51, FT_DU),
        ("stfs", 52, FT_D),
        ("stfsu", 53, FT_DU),
        ("stfd", 54, FT_D),
        ("stfdu", 55, FT_DU),
    ] {
        t.ops(name, d(op), ops, 0);
    }
    for (name, xo, ops) in [
        ("lwarx", 20, RT_RA_RB),
        ("lwzx", 23, RT_RA_RB),
        ("lwzux", 55, RT_RAU_RB),
        ("lbzx", 87, RT_RA_RB),
        ("lbzux", 119, RT_RAU_RB),
        ("stwx", 151, RT_RA_RB),
        ("stwux", 183, RS_RAU_RB),
        ("stbx", 215, RT_RA_RB),
        ("stbux", 247, RS_RAU_RB),
        ("lhzx", 279, RT_RA_RB),
        ("lhzux", 311, RT_RAU_RB),
        ("eciwx", 310, RT_RA_RB),
        ("lhax", 343, RT_RA_RB),
        ("lhaux", 375, RT_RAU_RB),
        ("sthx", 407, RT_RA_RB),
        ("ecowx", 438, RT_RA_RB),
        ("sthux", 439, RS_RAU_RB),
        ("lswx", 533, &[G(21), Ra(RaChk::NotRt), Rb(RaChk::NotRt)]),
        ("lwbrx", 534, RT_RA_RB),
        ("lfsx", 535, FT_RA_RB),
        ("lfsux", 567, FT_RAU_RB),
        ("lfdx", 599, FT_RA_RB),
        ("lfdux", 631, FT_RAU_RB),
        ("stswx", 661, RT_RA_RB),
        ("stwbrx", 662, RT_RA_RB),
        ("stfsx", 663, FT_RA_RB),
        ("stfsux", 695, FT_RAU_RB),
        ("stfdx", 727, FT_RA_RB),
        ("stfdux", 759, FT_RAU_RB),
        ("lhbrx", 790, RT_RA_RB),
        ("sthbrx", 918, RT_RA_RB),
        ("stfiwx", 983, FT_RA_RB),
    ] {
        t.ops(name, x31(xo), ops, 0);
    }
    t.ops("stwcx.", x31(150) | 1, RT_RA_RB, 0);
    t.ops("lswi", x31(597), &[G(21), G(16), Nb(true)], 0);
    t.ops("stswi", x31(725), &[G(21), G(16), Nb(false)], 0);

    // ---- cache, synchronisation, system
    for (name, xo) in [("dcbst", 54), ("dcbf", 86), ("dcbtst", 246), ("dcbt", 278), ("dcbi", 470), ("icbi", 982), ("dcbz", 1014)] {
        t.ops(name, x31(xo), RA_RB, 0);
    }
    t.ops("sync", x31(598), NONE, 0);
    t.ops("eieio", x31(854), NONE, 0);
    t.ops("tlbsync", x31(566), NONE, 0);
    t.ops("tlbie", x31(306), RB, 0);
    t.ops("isync", x(19, 150), NONE, 0);
    t.ops("rfi", x(19, 50), NONE, 0);
    t.ops("sc", d(17) | 2, NONE, 0);
    t.ops("mfcr", x31(19), RT, 0);
    t.ops("mtcrf", x31(144), &[U(12, 8), G(21)], 0);
    t.ops("mtcr", x31(144) | 0xFF << 12, RS, 0);
    t.ops("mcrxr", x31(512), &[C(23)], 0);
    t.ops("mfmsr", x31(83), RT, 0);
    t.ops("mtmsr", x31(146), RS, 0);
    t.ops("mfsr", x31(595), &[G(21), U(16, 4)], 0);
    t.ops("mtsr", x31(210), &[U(16, 4), G(21)], 0);
    t.ops("mfsrin", x31(659), &[G(21), G(11)], 0);
    t.ops("mtsrin", x31(242), &[G(21), G(11)], 0);
    t.ops("mfspr", x31(339), &[G(21), Spr], 0);
    t.ops("mtspr", x31(467), &[Spr, G(21)], 0);
    t.ops("mftb", x31(371), &[G(21), OptTbr], 0);
    t.ops("mftbu", x31(371) | spr_field(269), RT, 0);
    for &(name, n, read, write) in SPRS {
        if read {
            t.ops(&format!("mf{}", name), x31(339) | spr_field(n), RT, 0);
        }
        if write {
            t.ops(&format!("mt{}", name), x31(467) | spr_field(n), RS, 0);
        }
    }
    t.ops("mfsprg", x31(339), &[G(21), SprN(272, 1, 3)], 0);
    t.ops("mtsprg", x31(467), &[SprN(272, 1, 3), G(21)], 0);
    t.ops("mfibatu", x31(339), &[G(21), SprN(528, 2, 3)], 0);
    t.ops("mtibatu", x31(467), &[SprN(528, 2, 3), G(21)], 0);
    t.ops("mfibatl", x31(339), &[G(21), SprN(529, 2, 3)], 0);
    t.ops("mtibatl", x31(467), &[SprN(529, 2, 3), G(21)], 0);
    t.ops("mfdbatu", x31(339), &[G(21), SprN(536, 2, 3)], 0);
    t.ops("mtdbatu", x31(467), &[SprN(536, 2, 3), G(21)], 0);
    t.ops("mfdbatl", x31(339), &[G(21), SprN(537, 2, 3)], 0);
    t.ops("mtdbatl", x31(467), &[SprN(537, 2, 3), G(21)], 0);

    // ---- condition register
    t.ops("mcrf", x(19, 0), &[C(23), C(18)], 0);
    for (name, xo) in [("crnor", 33), ("crandc", 129), ("crxor", 193), ("crnand", 225), ("crand", 257), ("creqv", 289), ("crorc", 417), ("cror", 449)] {
        t.ops(name, x(19, xo), BT_BA_BB, 0);
    }
    t.ops("crset", x(19, 289), &[Bit3], 0);
    t.ops("crclr", x(19, 193), &[Bit3], 0);
    t.ops("crmove", x(19, 449), &[Bit(21), Bit2(16, 11)], 0);
    t.ops("crnot", x(19, 33), &[Bit(21), Bit2(16, 11)], 0);

    // ---- branches
    t.branch("b", d(18), Form::Ops(&[Li]), true);
    t.branch("bc", d(16), Form::Bc { target: true }, true);
    t.branch("bclr", x(19, 16), Form::Bc { target: false }, false);
    t.branch("bcctr", x(19, 528), Form::Bc { target: false }, false);
    t.branch("blr", x(19, 16) | 20 << 21, Form::Ops(&[OptBh]), false);
    t.branch("bctr", x(19, 528) | 20 << 21, Form::Ops(&[OptBh]), false);
    for &(name, bo, bit) in CONDS {
        let op = bo << 21 | bit << 16;
        t.branch(&format!("b{}", name), d(16) | op, Form::Cond { cond: Some(bit), bi: false, target: true }, true);
        t.branch(&format!("b{}lr", name), x(19, 16) | op, Form::Cond { cond: Some(bit), bi: false, target: false }, false);
        t.branch(&format!("b{}ctr", name), x(19, 528) | op, Form::Cond { cond: Some(bit), bi: false, target: false }, false);
    }
    for (name, bo, bi, ctr) in [
        ("dnz", 16, false, false),
        ("dz", 18, false, false),
        ("dnzt", 8, true, false),
        ("dnzf", 0, true, false),
        ("dzt", 10, true, false),
        ("dzf", 2, true, false),
        ("t", 12, true, true),
        ("f", 4, true, true),
    ] {
        t.branch(&format!("b{}", name), d(16) | bo << 21, Form::Cond { cond: None, bi, target: true }, true);
        t.branch(&format!("b{}lr", name), x(19, 16) | bo << 21, Form::Cond { cond: None, bi, target: false }, false);
        if ctr {
            t.branch(&format!("b{}ctr", name), x(19, 528) | bo << 21, Form::Cond { cond: None, bi, target: false }, false);
        }
    }

    // ---- floating point
    for (name, xo, ops) in [
        ("fdivs", 18, FT_FA_FB),
        ("fsubs", 20, FT_FA_FB),
        ("fadds", 21, FT_FA_FB),
        ("fres", 24, FT_FB),
        ("fmuls", 25, FT_FA_FC),
        ("fmsubs", 28, FT_FA_FC_FB),
        ("fmadds", 29, FT_FA_FC_FB),
        ("fnmsubs", 30, FT_FA_FC_FB),
        ("fnmadds", 31, FT_FA_FC_FB),
    ] {
        t.ops(name, x(59, xo), ops, RC);
    }
    for (name, xo, ops) in [
        ("fdiv", 18, FT_FA_FB),
        ("fsub", 20, FT_FA_FB),
        ("fadd", 21, FT_FA_FB),
        ("fsel", 23, FT_FA_FC_FB),
        ("fmul", 25, FT_FA_FC),
        ("frsqrte", 26, FT_FB),
        ("fmsub", 28, FT_FA_FC_FB),
        ("fmadd", 29, FT_FA_FC_FB),
        ("fnmsub", 30, FT_FA_FC_FB),
        ("fnmadd", 31, FT_FA_FC_FB),
    ] {
        t.ops(name, x(63, xo), ops, RC);
    }
    for (name, xo) in [("frsp", 12), ("fctiw", 14), ("fctiwz", 15), ("fneg", 40), ("fmr", 72), ("fnabs", 136), ("fabs", 264)] {
        t.ops(name, x(63, xo), FT_FB, RC);
    }
    t.ops("fcmpu", x(63, 0), BF_FA_FB, 0);
    t.ops("fcmpo", x(63, 32), BF_FA_FB, 0);
    t.ops("mffs", x(63, 583), FT, RC);
    t.ops("mcrfs", x(63, 64), &[C(23), C(18)], 0);
    t.ops("mtfsb0", x(63, 70), &[Bit(21)], RC);
    t.ops("mtfsb1", x(63, 38), &[Bit(21)], RC);
    t.ops("mtfsfi", x(63, 134), &[C(23), U(12, 4)], RC);
    t.ops("mtfsf", x(63, 711), &[U(17, 8), F(11)], RC);

    // ---- paired singles (Gekko)
    for (name, xo, ops) in [
        ("ps_div", 18, FT_FA_FB),
        ("ps_sub", 20, FT_FA_FB),
        ("ps_add", 21, FT_FA_FB),
        ("ps_sel", 23, FT_FA_FC_FB),
        ("ps_res", 24, FT_FB),
        ("ps_mul", 25, FT_FA_FC),
        ("ps_rsqrte", 26, FT_FB),
        ("ps_msub", 28, FT_FA_FC_FB),
        ("ps_madd", 29, FT_FA_FC_FB),
        ("ps_nmsub", 30, FT_FA_FC_FB),
        ("ps_nmadd", 31, FT_FA_FC_FB),
        ("ps_sum0", 10, FT_FA_FC_FB),
        ("ps_sum1", 11, FT_FA_FC_FB),
        ("ps_muls0", 12, FT_FA_FC),
        ("ps_muls1", 13, FT_FA_FC),
        ("ps_madds0", 14, FT_FA_FC_FB),
        ("ps_madds1", 15, FT_FA_FC_FB),
    ] {
        t.ops(name, x(4, xo), ops, RC);
    }
    for (name, xo) in [("ps_neg", 40), ("ps_mr", 72), ("ps_nabs", 136), ("ps_abs", 264)] {
        t.ops(name, x(4, xo), FT_FB, RC);
    }
    for (name, xo) in [("ps_merge00", 528), ("ps_merge01", 560), ("ps_merge10", 592), ("ps_merge11", 624)] {
        t.ops(name, x(4, xo), FT_FA_FB, RC);
    }
    for (name, xo) in [("ps_cmpu0", 0), ("ps_cmpo0", 32), ("ps_cmpu1", 64), ("ps_cmpo1", 96)] {
        t.ops(name, x(4, xo), BF_FA_FB, 0);
    }
    t.ops("dcbz_l", x(4, 1014), RA_RB, 0);
    const PSQ: &[K] = &[F(21), Dps(RaChk::None), U(15, 1), U(12, 3)];
    const PSQU: &[K] = &[F(21), Dps(RaChk::None), U(15, 1), U(12, 3)];
    const PSQX: &[K] = &[F(21), G(16), G(11), U(10, 1), U(7, 3)];
    const PSQUX: &[K] = &[F(21), G(16), G(11), U(10, 1), U(7, 3)];
    t.ops("psq_l", d(56), PSQ, 0);
    t.ops("psq_lu", d(57), PSQU, 0);
    t.ops("psq_st", d(60), PSQ, 0);
    t.ops("psq_stu", d(61), PSQU, 0);
    t.ops("psq_lx", x(4, 6), PSQX, 0);
    t.ops("psq_stx", x(4, 7), PSQX, 0);
    t.ops("psq_lux", x(4, 38), PSQUX, 0);
    t.ops("psq_stux", x(4, 39), PSQUX, 0);

    t.0
}

// ------------------------------------------------------------------------------- operands

/// A register name of a class (`r`, `f` or `c`), with or without `%`.
fn reg_name(t: &[Token]) -> Option<(char, u32)> {
    let t = match t {
        [p, rest @ ..] if p.is_punct("%") => rest,
        _ => t,
    };
    let [tok] = t else { return None };
    let s = tok.ident()?.to_ascii_lowercase();
    match s.as_str() {
        "sp" => return Some(('r', 1)),
        "rtoc" => return Some(('r', 2)),
        _ => {}
    }
    let (class, digits, max) = if let Some(d) = s.strip_prefix("cr") {
        ('c', d, 7)
    } else if let Some(d) = s.strip_prefix('r') {
        ('r', d, 31)
    } else {
        let d = s.strip_prefix('f')?;
        ('f', d, 31)
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || (digits.len() > 1 && digits.starts_with('0')) {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    (n <= max).then_some((class, n))
}

/// CR names in a CR operand expression: `cr0`..`cr7`, `lt`, `gt`, `eq`, `so`, `un`.
fn cr_value(s: &str) -> Option<i64> {
    let s = s.to_ascii_lowercase();
    match s.as_str() {
        "lt" => Some(0),
        "gt" => Some(1),
        "eq" => Some(2),
        "so" | "un" => Some(3),
        _ => {
            let d = s.strip_prefix("cr")?;
            match d.as_bytes() {
                [c @ b'0'..=b'7'] => Some((c - b'0') as i64),
                _ => None,
            }
        }
    }
}

fn with_cr_names(t: &[Token]) -> Vec<Token> {
    t.iter()
        .map(|tok| match tok.ident().and_then(cr_value) {
            Some(v) => Token { tok: Tok::Num(v), ..tok.clone() },
            None => tok.clone(),
        })
        .collect()
}

/// A `@l`, `@h` or `@ha` suffix: the expression and the part.
fn split_part(t: &[Token]) -> Option<(&[Token], &'static str)> {
    // `x@ha` is lexed as `x` and `@ha` (an `@` identifier), or as `x`, `@`, `ha`
    let (inner, name) = match t {
        [inner @ .., at, name] if at.is_punct("@") => (inner, name.ident()?.to_string()),
        [inner @ .., name] => (inner, name.ident()?.strip_prefix('@')?.to_string()),
        _ => return None,
    };
    if inner.is_empty() {
        return None;
    }
    let part = match name.to_ascii_lowercase().as_str() {
        "l" => "l",
        "h" => "h",
        "ha" => "ha",
        _ => return None,
    };
    Some((inner, part))
}

/// `d(rA)`: the displacement tokens (possibly empty) and the register tokens.
fn split_mem(t: &[Token]) -> Option<(&[Token], &[Token])> {
    let last = t.last()?;
    if !last.is_punct(")") {
        return None;
    }
    let mut depth = 0;
    for i in (0..t.len()).rev() {
        if t[i].is_punct(")") {
            depth += 1;
        } else if t[i].is_punct("(") {
            depth -= 1;
            if depth == 0 {
                return Some((&t[..i], &t[i + 1..t.len() - 1]));
            }
        }
    }
    None
}

struct Enc<'c, 'b> {
    ctx: &'c mut Ctx<'b>,
    span: Span,
    m: &'c str,
    w: u32,
    /// The registers in the RT and RA fields, for the base register checks.
    rt: u32,
    ra: u32,
}

impl Enc<'_, '_> {
    fn bad(&self) -> crate::diag::Diagnostic {
        bad_operands(self.ctx, &self.m.to_ascii_uppercase(), self.span)
    }

    fn value(&mut self, t: &[Token], span: Span) -> Result<Value> {
        if t.is_empty() {
            return Err(self.ctx.error(span, "missing operand"));
        }
        self.ctx.value_of(t, span)
    }

    /// A register of a class: its name or a number 0..31 (0..7 for CR fields).
    fn reg(&mut self, op: &Operand, class: char) -> Result<u32> {
        self.reg_tokens(&op.tokens, op.span, class)
    }

    fn reg_tokens(&mut self, t: &[Token], span: Span, class: char) -> Result<u32> {
        let kind = match class {
            'r' => "a general register",
            'f' => "a floating point register",
            _ => "a CR field",
        };
        if let Some((c, n)) = reg_name(t) {
            if c != class {
                return Err(self.ctx.error(span, format!("expected {}", kind)));
            }
            return Ok(n);
        }
        if t.first().is_some_and(|x| x.is_punct("%")) {
            return Err(self.ctx.error(span, format!("expected {}", kind)));
        }
        let max = if class == 'c' { 7 } else { 31 };
        let v = if class == 'c' { self.value(&with_cr_names(t), span)? } else { self.value(t, span)? };
        if !v.known {
            return Ok(0);
        }
        if !(0..=max).contains(&v.v) {
            return Err(self.ctx.error(span, format!("expected {} (0 to {})", kind, max)));
        }
        Ok(v.v as u32)
    }

    fn cr_bit(&mut self, op: &Operand) -> Result<u32> {
        if let Some((_, _)) = reg_name(&op.tokens) {
            return Err(self.ctx.error(op.span, "expected a CR bit (4*crN+lt/gt/eq/so)"));
        }
        let v = self.value(&with_cr_names(&op.tokens), op.span)?;
        Ok(self.ctx.check_range(v, 0, 31, op.span)? as u32)
    }

    fn unsigned(&mut self, op: &Operand, bits: u32) -> Result<u32> {
        let v = self.value(&op.tokens, op.span)?;
        Ok(self.ctx.check_range(v, 0, (1 << bits) - 1, op.span)? as u32)
    }

    /// A 16-bit immediate: `x@l`/`x@h`/`x@ha`, or a value in `min..=max` (negated first if
    /// `negate`).
    fn imm16(&mut self, t: &[Token], span: Span, min: i64, max: i64, negate: bool) -> Result<u32> {
        if let Some((inner, part)) = split_part(t) {
            let v = self.value(inner, span)?;
            let v = v.v;
            let p = match part {
                "l" => v & 0xFFFF,
                "h" => (v >> 16) & 0xFFFF,
                _ => ((v + 0x8000) >> 16) & 0xFFFF,
            };
            if !negate {
                return Ok(p as u32);
            }
            // as GNU as: the part is sign-extended, then negated
            let n = Value { v: -(p as u16 as i16 as i64), known: true };
            return Ok(self.ctx.check_range(n, min, max, span)? as u32 & 0xFFFF);
        }
        let v = self.value(t, span)?;
        let v = if negate { Value { v: -v.v, known: v.known } } else { v };
        Ok(self.ctx.check_range(v, min, max, span)? as u32 & 0xFFFF)
    }

    fn check_ra(&mut self, ra: u32, chk: RaChk, span: Span) -> Result<()> {
        let bad = match chk {
            RaChk::None => false,
            RaChk::Load => ra == 0 || ra == self.rt,
            RaChk::Store => ra == 0,
            RaChk::Lmw => ra >= self.rt,
            RaChk::NotRt => ra == self.rt,
        };
        if bad {
            let why = match chk {
                RaChk::Load => "the base register of a load with update cannot be r0 or the loaded register",
                RaChk::Store => "the base register of an update form cannot be r0",
                RaChk::NotRt => "the register cannot be the loaded register",
                _ => "the base register cannot be one of the loaded registers",
            };
            return Err(self.ctx.error(span, why));
        }
        Ok(())
    }

    fn mem(&mut self, op: &Operand, chk: RaChk, bits: u32) -> Result<()> {
        let Some((disp, base)) = split_mem(&op.tokens) else {
            return Err(self.ctx.error(op.span, "expected an offset and a base register: d(rA)"));
        };
        if disp.is_empty() {
            return Err(self.ctx.error(op.span, "expected an offset and a base register: d(rA)"));
        }
        let ra = self.reg_tokens(base, op.span, 'r')?;
        self.check_ra(ra, chk, op.span)?;
        let d = if bits == 16 {
            self.imm16(disp, op.span, -0x8000, 0x7FFF, false)?
        } else {
            // a 12-bit field takes `@l` as a sign-extended value
            let v = match split_part(disp) {
                Some((inner, part)) => {
                    let v = self.value(inner, op.span)?;
                    let p = match part {
                        "l" => v.v & 0xFFFF,
                        "h" => (v.v >> 16) & 0xFFFF,
                        _ => ((v.v + 0x8000) >> 16) & 0xFFFF,
                    };
                    Value { v: p as u16 as i16 as i64, known: v.known }
                }
                None => self.value(disp, op.span)?,
            };
            self.ctx.check_range(v, -(1 << (bits - 1)), (1 << (bits - 1)) - 1, op.span)? as u32 & ((1 << bits) - 1)
        };
        self.w |= ra << 16 | d;
        Ok(())
    }

    /// A branch displacement field for `target`: relative to this instruction unless `abs`.
    fn displacement(&mut self, op: &Operand, abs: bool, bits: u32) -> Result<u32> {
        let t = self.value(&op.tokens, op.span)?;
        let here = self.ctx.cursor();
        let off = if abs { t.v } else { t.v - here };
        if self.ctx.final_pass && off % 4 != 0 {
            return Err(self.ctx.error(op.span, "the branch target is not word aligned"));
        }
        let lim = 1i64 << (bits - 1);
        if t.known && !(-lim..lim).contains(&off) {
            let what = if abs { "absolute branch target out of range" } else { "branch target out of range" };
            return Err(self.ctx.error(op.span, format!("{} ({} bytes away, limit is {}..{})", what, off, -lim, lim - 4)));
        }
        Ok(off as u32 & ((lim as u32) * 2 - 4))
    }

    fn put(&mut self, k: K, op: &Operand, ins: &Ins) -> Result<()> {
        match k {
            G(s) => {
                let r = self.reg(op, 'r')?;
                if s == 21 {
                    self.rt = r;
                } else if s == 16 {
                    self.ra = r;
                }
                self.w |= r << s;
            }
            G2(a, b) => {
                let r = self.reg(op, 'r')?;
                self.w |= r << a | r << b;
            }
            Ra(chk) => {
                let r = self.reg(op, 'r')?;
                self.check_ra(r, chk, op.span)?;
                self.ra = r;
                self.w |= r << 16;
            }
            Rb(chk) => {
                let r = self.reg(op, 'r')?;
                self.check_ra(r, chk, op.span)?;
                self.w |= r << 11;
            }
            OptBh => {
                let v = self.unsigned(op, 2)?;
                self.w |= v << 11;
            }
            F(s) => {
                let r = self.reg(op, 'f')?;
                self.w |= r << s;
            }
            C(s) | OptC(s) => {
                let r = self.reg(op, 'c')?;
                self.w |= r << s;
            }
            Bit(s) => {
                let b = self.cr_bit(op)?;
                self.w |= b << s;
            }
            Bit2(a, b) => {
                let v = self.cr_bit(op)?;
                self.w |= v << a | v << b;
            }
            Bit3 => {
                let v = self.cr_bit(op)?;
                self.w |= v << 21 | v << 16 | v << 11;
            }
            Si => self.w |= self.imm16(&op.tokens, op.span, -0x8000, 0x7FFF, false)?,
            SiOpt => self.w |= self.imm16(&op.tokens, op.span, -0x8000, 0xFFFF, false)?,
            Ui => self.w |= self.imm16(&op.tokens, op.span, 0, 0xFFFF, false)?,
            NegSi => self.w |= self.imm16(&op.tokens, op.span, -0x8000, 0x7FFF, true)?,
            NegSiOpt => self.w |= self.imm16(&op.tokens, op.span, -0x8000, 0xFFFF, true)?,
            D(chk) => self.mem(op, chk, 16)?,
            Dps(chk) => self.mem(op, chk, 12)?,
            U(s, bits) => {
                let v = self.unsigned(op, bits)?;
                self.w |= v << s;
            }
            OptL => {
                let v = self.unsigned(op, 1)?;
                self.w |= v << 21;
            }
            Nb(load) => {
                let v = self.value(&op.tokens, op.span)?;
                let v = self.ctx.check_range(v, 1, 32, op.span)? as u32;
                // rA cannot be one of the loaded registers (which wrap around from r31 to r0)
                let n = v.div_ceil(4);
                if load && (0..n).any(|i| (self.rt + i) % 32 == self.ra) {
                    return Err(self.ctx.error(op.span, "the base register is one of the loaded registers"));
                }
                self.w |= (v & 31) << 11;
            }
            Spr | OptTbr => {
                let v = self.unsigned(op, 10)?;
                self.w |= spr_field(v);
            }
            SprN(base, step, max) => {
                let v = self.value(&op.tokens, op.span)?;
                let n = self.ctx.check_range(v, 0, max as i64, op.span)? as u32;
                self.w |= spr_field(base + step * n);
            }
            Bd => self.w |= self.displacement(op, ins.abs, 16)?,
            Li => self.w |= self.displacement(op, ins.abs, 26)?,
        }
        Ok(())
    }

    /// Operands in the order of `kinds`, leaving out optional ones (in order) when fewer are
    /// given.
    fn operands(&mut self, kinds: &[K], ops: &[Operand], ins: &Ins) -> Result<()> {
        let optional = kinds.iter().filter(|k| k.optional()).count();
        if ops.len() > kinds.len() || ops.len() + optional < kinds.len() {
            let n = kinds.len() - optional;
            let m = self.m;
            return Err(if optional == 0 {
                self.ctx.error(self.span, format!("{} takes {} operand{}", m, n, if n == 1 { "" } else { "s" }))
            } else {
                self.ctx.error(self.span, format!("{} takes {} to {} operands", m, n, kinds.len()))
            });
        }
        // left out: optional operands from the end (branch hints), then from the start
        let missing = kinds.len() - ops.len();
        let trailing = kinds.iter().rev().take_while(|k| k.trailing()).count().min(missing);
        let kinds = &kinds[..kinds.len() - trailing];
        let mut skip = missing - trailing;
        let mut it = ops.iter();
        for &k in kinds {
            if skip > 0 && k.optional() {
                skip -= 1;
                if let OptTbr = k {
                    self.w |= spr_field(268);
                }
                continue;
            }
            let op = it.next().ok_or_else(|| self.bad())?;
            self.put(k, op, ins)?;
        }
        Ok(())
    }
}

/// A 32-bit mask as MB and ME (a run of ones, possibly wrapping around).
fn mask_bounds(m: u32) -> Option<(u32, u32)> {
    if m == 0 {
        return None;
    }
    // bit 0 is the most significant bit
    for mb in 0..32 {
        for len in 1..=32u32 {
            let me = (mb + len - 1) % 32;
            let mut mask = 0u32;
            for i in 0..len {
                mask |= 0x8000_0000 >> ((mb + i) % 32);
            }
            if mask == m {
                return Some((mb, me));
            }
        }
    }
    None
}

fn encode(m: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    let lower = m.to_ascii_lowercase();
    let Some(&ins) = table().get(&lower) else {
        return Err(ctx.error(span, format!("unknown instruction '{}'", lower)));
    };
    let mut ops: Vec<Operand> = ops.to_vec();
    // a `+` or `-` written against the mnemonic is a prediction hint
    let mut hint = None;
    if let Some(first) = ops.first() {
        if let Some(t) = first.tokens.first() {
            if (t.is_punct("+") || t.is_punct("-")) && !t.space_before {
                if !matches!(ins.form, Form::Cond { .. }) {
                    return Err(ctx.error(span, format!("{} takes no prediction hint", lower)));
                }
                hint = Some(t.is_punct("+"));
                let rest = first.tokens[1..].to_vec();
                if rest.is_empty() {
                    if ops.len() > 1 {
                        return Err(ctx.error(span, "empty operand"));
                    }
                    ops.clear();
                } else {
                    let s = rest[0].span.to(rest[rest.len() - 1].span);
                    ops[0] = Operand { tokens: rest, span: s };
                }
            }
        }
    }
    let mut e = Enc { ctx, span, m: &lower, w: ins.op, rt: 0, ra: 0 };
    match ins.form {
        Form::Ops(kinds) => e.operands(kinds, &ops, &ins)?,
        Form::Rlw(reg) => {
            let third = if reg { G(11) } else { U(11, 5) };
            match ops.len() {
                5 => e.operands(&[G(16), G(21), third, U(6, 5), U(1, 5)], &ops, &ins)?,
                4 => {
                    e.operands(&[G(16), G(21), third], &ops[..3], &ins)?;
                    let v = e.value(&ops[3].tokens, ops[3].span)?;
                    let mask = e.ctx.check_range(v, -(1 << 31), (1 << 32) - 1, ops[3].span)? as u32;
                    let (mb, me) = if v.known {
                        mask_bounds(mask).ok_or_else(|| e.ctx.error(ops[3].span, "the mask is not a single run of ones"))?
                    } else {
                        (0, 31)
                    };
                    e.w |= mb << 6 | me << 1;
                }
                _ => return Err(e.ctx.error(span, format!("{} takes 4 or 5 operands", lower))),
            }
        }
        Form::Rot(r) => {
            let n_ops = if matches!(r, Rot::Extlwi | Rot::Extrwi | Rot::Inslwi | Rot::Insrwi | Rot::Clrlslwi) { 4 } else { 3 };
            if ops.len() != n_ops {
                return Err(e.ctx.error(span, format!("{} takes {} operands", lower, n_ops)));
            }
            e.operands(&[G(16), G(21)], &ops[..2], &ins)?;
            let num = |e: &mut Enc, k: usize, min: i64, max: i64| -> Result<i64> {
                let v = e.value(&ops[k].tokens, ops[k].span)?;
                if !v.known {
                    return Ok(min.max(0));
                }
                e.ctx.check_range(v, min, max, ops[k].span)
            };
            // the ranges and the wrap-around of the fields are those of GNU as
            let (sh, mb, me) = match r {
                Rot::Extlwi => {
                    let n = num(&mut e, 2, 0, 32)?;
                    let b = num(&mut e, 3, 0, 31)?;
                    (b, 0, n - 1)
                }
                Rot::Extrwi => {
                    let n = num(&mut e, 2, 0, 31)?;
                    let b = num(&mut e, 3, 0, 31)?;
                    (b + n, 32 - n, 31)
                }
                Rot::Inslwi => {
                    let n = num(&mut e, 2, 0, 32)?;
                    let b = num(&mut e, 3, 0, 31)?;
                    (32 - b, b, b + n - 1)
                }
                Rot::Insrwi => {
                    let n = num(&mut e, 2, 0, 32)?;
                    let b = num(&mut e, 3, 0, 31)?;
                    (32 - (b + n), b, b + n - 1)
                }
                Rot::Rotlwi => (num(&mut e, 2, 0, 31)?, 0, 31),
                Rot::Rotrwi => (32 - num(&mut e, 2, 0, 31)?, 0, 31),
                Rot::Slwi => {
                    let n = num(&mut e, 2, 0, 31)?;
                    (n, 0, 31 - n)
                }
                Rot::Srwi => {
                    let n = num(&mut e, 2, 0, 31)?;
                    (32 - n, n, 31)
                }
                Rot::Clrlwi => (0, num(&mut e, 2, 0, 31)?, 31),
                Rot::Clrrwi => (0, 0, 31 - num(&mut e, 2, 0, 31)?),
                Rot::Clrlslwi => {
                    let b = num(&mut e, 2, 0, 31)?;
                    let n = num(&mut e, 3, 0, 31)?;
                    (n, b - n, 31 - n)
                }
            };
            let f = |v: i64| (v & 31) as u32;
            e.w |= f(sh) << 11 | f(mb) << 6 | f(me) << 1;
        }
        Form::Cond { cond, bi, target } => {
            let mut kinds: Vec<K> = Vec::new();
            if cond.is_some() {
                kinds.push(OptC(18));
            }
            if bi {
                kinds.push(Bit(16));
            }
            if target {
                kinds.push(Bd);
            } else {
                kinds.push(OptBh);
            }
            e.operands(&kinds, &ops, &ins)?;
            if let Some(plus) = hint {
                let y = if target {
                    // as GNU as without -mpower4: the y bit reverses the static prediction,
                    // which is "taken" for backward branches
                    let backward = e.w & 0x8000 != 0;
                    plus != backward
                } else {
                    plus
                };
                if y {
                    e.w |= 1 << 21;
                }
            }
        }
        Form::Bc { target } => {
            let kinds: &[K] = if target { &[U(21, 5), Bit(16), Bd] } else { &[U(21, 5), Bit(16), OptBh] };
            e.operands(kinds, &ops, &ins)?;
            let bo = e.w >> 21 & 31;
            let valid = match bo & 0x14 {
                0 => true,
                0x04 => bo & 0x02 == 0,
                0x10 => bo & 0x08 == 0,
                _ => bo == 0x14,
            };
            if !valid {
                return Err(e.ctx.error(ops[0].span, format!("invalid BO value {}", bo)));
            }
            if !target && bo & 0x04 == 0 && ins.op >> 1 & 0x3FF == 528 {
                return Err(e.ctx.error(ops[0].span, "bcctr cannot decrement the count register"));
            }
        }
    }
    let w = e.w;
    ctx.emit_u32(w);
    Ok(())
}

impl Cpu for Ppc {
    fn name(&self) -> &'static str {
        "ppc"
    }

    fn description(&self) -> &'static str {
        "PowerPC 750CL (Gekko/Broadway) with paired singles, big-endian (GameCube, Wii)"
    }

    fn dialect(&self) -> Dialect {
        Dialect {
            dollar_hex: false,
            percent_bin: false,
            hash_comment: true,
            semicolon_separator: true,
            numeric_labels: true,
            ..Dialect::default()
        }
    }

    fn big_endian(&self) -> bool {
        true
    }

    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        encode(mnemonic, ops, span, ctx)
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "int" | "4byte" => crate::directives::data(ctx, args, 4, span, name),
            "short" | "hword" | "half" | "2byte" => crate::directives::data(ctx, args, 2, span, name),
            "align" | "p2align" | "balign" => {
                let Some(a) = args.first() else { return Some(Err(ctx.error(span, format!("'.{}' takes an alignment", name)))) };
                let v = match ctx.value(a) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                if !v.known || v.v < 0 || (name != "balign" && v.v > 16) {
                    return Some(Err(ctx.error(a.span, "invalid alignment")));
                }
                let n = if name == "balign" { v.v.max(1) } else { 1 << v.v };
                let pad = (n - ctx.cursor().rem_euclid(n)) % n;
                ctx.emit(&vec![0; pad as usize]);
                Ok(())
            }
            "set" if args.len() == 2 => match (args[0].ident(), ctx.value(&args[1])) {
                (Some(n), Ok(v)) => {
                    if v.known {
                        ctx.define(n, v.v, span, false)
                    } else {
                        Ok(())
                    }
                }
                (None, _) => Err(ctx.error(args[0].span, "'.set' takes a name and a value")),
                (_, Err(e)) => Err(e),
            },
            // GNU as housekeeping with no effect on a flat binary
            "globl" | "global" | "type" | "size" | "text" | "data" | "rodata" | "bss" | "file" | "ident" | "weak" | "hidden" | "local" | "extern"
            | "machine" | "gnu_attribute" | "previous" | "section" => Ok(()),
            _ => return None,
        })
    }

    fn mnemonics(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = table().keys().map(|k| k.as_str()).collect();
        v.sort_unstable();
        v
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn words(src: &str) -> Vec<u32> {
        match assemble_str(src, "ppc", &NoFs) {
            Ok(o) => o.bytes.chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect(),
            Err(e) => panic!("{}: {}", src, e.render()),
        }
    }

    fn w(src: &str) -> u32 {
        let v = words(src);
        assert_eq!(v.len(), 1, "{}", src);
        v[0]
    }

    #[test]
    fn basic() {
        assert_eq!(w("addi r3, r1, 8"), 0x3861_0008);
        assert_eq!(w("addi 3,1,8"), 0x3861_0008);
        assert_eq!(w("li r3, -1"), 0x3860_FFFF);
        assert_eq!(w("lis r3, 0x8000"), 0x3C60_8000);
        assert_eq!(w("add. r3, r4, r5"), 0x7C64_2A15);
        assert_eq!(w("addo r3, r4, r5"), 0x7C64_2E14);
        assert_eq!(w("sub r3, r4, r5"), 0x7C65_2050);
        assert_eq!(w("mr r31, r3"), 0x7C7F_1B78);
        assert_eq!(w("nop"), 0x6000_0000);
        assert_eq!(w("lwz r0, 4(r1)"), 0x8001_0004);
        assert_eq!(w("stwu r1, -16(sp)"), 0x9421_FFF0);
        assert_eq!(w("lfs f1, 0(%r3)"), 0xC023_0000);
        assert_eq!(w("cmpwi r3, 0"), 0x2C03_0000);
        assert_eq!(w("cmplw cr7, r3, r4"), 0x7F83_2040);
        assert_eq!(w("mflr r0"), 0x7C08_02A6);
        assert_eq!(w("mtctr r12"), 0x7D89_03A6);
        assert_eq!(w("mtsprg 2, r3"), 0x7C72_43A6);
        assert_eq!(w("mftb r3"), 0x7C6C_42E6);
        assert_eq!(w("blr"), 0x4E80_0020);
        assert_eq!(w("bctrl"), 0x4E80_0421);
        assert_eq!(w("sc"), 0x4400_0002);
        assert_eq!(w("rfi"), 0x4C00_0064);
    }

    #[test]
    fn rotates() {
        assert_eq!(w("slwi r3, r4, 2"), 0x5483_103A);
        assert_eq!(w("srwi r3, r4, 2"), 0x5483_F0BE);
        assert_eq!(w("clrlwi r3, r4, 16"), 0x5483_043E);
        assert_eq!(w("rlwinm r3, r4, 0, 16, 31"), 0x5483_043E);
        assert_eq!(w("rlwinm r3, r4, 0, 0xffff"), 0x5483_043E);
        assert_eq!(w("extrwi r3, r4, 8, 16"), 0x5483_C63E);
        assert_eq!(w("inslwi r3, r4, 8, 8"), 0x5083_C21E);
    }

    #[test]
    fn branches() {
        assert_eq!(words("x: nop\nb x"), vec![0x6000_0000, 0x4BFF_FFFC]);
        assert_eq!(words("bl y\nnop\ny: nop"), vec![0x4800_0009, 0x6000_0000, 0x6000_0000]);
        assert_eq!(words("x: beq x"), vec![0x4182_0000]);
        assert_eq!(words("x: bne cr1, x"), vec![0x4086_0000]);
        assert_eq!(words("x: bdnz x"), vec![0x4200_0000]);
        assert_eq!(words("beq+ y\ny: nop"), vec![0x41A2_0004, 0x6000_0000]);
        assert_eq!(words("x: beq- x"), vec![0x4182_0000]);
        assert_eq!(words("x: nop
beq- x"), vec![0x6000_0000, 0x41A2_FFFC]);
        assert_eq!(w("bnelr cr2"), 0x4C8A_0020);
        assert_eq!(w("beqlr+"), 0x4DA2_0020);
        assert_eq!(w("bdnzt 4*cr1+eq, ."), 0x4106_0000);
        assert_eq!(w("bc 12, 2, ."), 0x4182_0000);
        assert_eq!(w("ba 0x100"), 0x4800_0102);
        assert!(assemble_str("bc 6, 2, .", "ppc", &NoFs).is_err());
    }

    #[test]
    fn halves() {
        // y is at 0x80008000: @ha rounds up for the sign-extended @l
        assert_eq!(
            words(".org 0x80007ff4\nlis r3, y@ha\naddi r3, r3, y@l\nlwz r4, y@l(r3)\ny: .long 0"),
            vec![0x3C60_8001, 0x3863_8000, 0x8083_8000, 0]
        );
        assert_eq!(w("subi r3, r3, 0x12345678@l"), 0x3863_A988);
        assert_eq!(w("lis r3, 0x12345678@h"), 0x3C60_1234);
        assert_eq!(w("ori r3, r3, 0x12345678@l"), 0x6063_5678);
    }

    #[test]
    fn floating_point_and_paired_singles() {
        assert_eq!(w("fadd f1, f2, f3"), 0xFC22_182A);
        assert_eq!(w("fmuls f1, f2, f3"), 0xEC22_00F2);
        assert_eq!(w("fmadd. f1, f2, f3, f4"), 0xFC22_20FB);
        assert_eq!(w("fcmpu cr1, f1, f2"), 0xFC81_1000);
        assert_eq!(w("ps_add f1, f2, f3"), 0x1022_182A);
        assert_eq!(w("ps_merge10 f1, f2, f3"), 0x1022_1CA0);
        assert_eq!(w("psq_l f1, 8(r3), 0, 2"), 0xE023_2008);
        assert_eq!(w("psq_st f1, -8(r3), 1, 7"), 0xF023_FFF8);
        assert_eq!(w("psq_lx f1, r3, r4, 0, 1"), 0x1023_208C);
        assert_eq!(w("dcbz_l r3, r4"), 0x1003_27EC);
    }

    #[test]
    fn source_format() {
        assert_eq!(words("nop # comment\n.long 1\n.short 2, 3"), vec![0x6000_0000, 1, 0x0002_0003]);
        assert_eq!(words(".set n, 4\nli 3, n"), vec![0x3860_0004]);
        assert_eq!(w("crset 4*cr1+gt"), 0x4CA5_2A42);
        assert_eq!(w("crmove eq, so"), 0x4C43_1B82);
    }

    #[test]
    fn errors() {
        for src in [
            "addi r3, r1, 0x8000",
            "ori r3, r3, -1",
            "lwzu r3, 4(r3)",
            "lwzu r3, 4(r0)",
            "stwu r1, 4(0)",
            "lmw r3, 0(r5)",
            "add r3, f1, r2",
            "fadd f1, r2, f3",
            "rlwinm r3, r4, 0, 0x0f0f",
            "b+ .",
            "bcctr 16, 0",
            "li r3",
            "add r3, r4, r5, r6",
        ] {
            assert!(assemble_str(src, "ppc", &NoFs).is_err(), "{}", src);
        }
    }

    #[test]
    fn numeric_labels_and_separators() {
        // 1: twice; 1b is the nearest before, 1f the nearest after
        let src = "1: li r3, 0; addi r3, r3, 1
   bne 1b
   b 1f
1: blr
   b 1b";
        assert_eq!(words(src), vec![0x38600000, 0x38630001, 0x4082FFF8, 0x48000004, 0x4E800020, 0x4BFFFFFC]);
        // a ; at the start of a line is still a comment
        assert_eq!(words("; li r3, 1
nop"), vec![0x60000000]);
        assert!(assemble_str("b 2f", "ppc", &NoFs).is_err());
        assert!(assemble_str("2: b 3b", "ppc", &NoFs).is_err());
        // they work in macros, each expansion with its own
        let src = ".macro spin
1: bdnz 1b
.endmacro
spin
spin";
        assert_eq!(words(src), vec![0x4200_0000, 0x4200_0000]);
        // and are not listed as symbols
        let out = assemble_str("start: 1: b 1b", "ppc", &NoFs).unwrap();
        assert_eq!(out.symbols.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["start"]);
    }
}
