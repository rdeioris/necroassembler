//! The 68000's effective addresses. An instruction names an operand with a 3-bit mode and a 3-bit
//! register: a data or address register, memory through an address register (plain, with
//! post-increment, with pre-decrement, with a 16-bit displacement, with an 8-bit displacement and
//! an index register), an absolute address (a sign-extended word or a long), memory relative to
//! the PC (with a displacement, or a displacement and an index), or an immediate.
//!
//! Extension words (displacements, absolute addresses, immediates) come out of the prefetch queue:
//! the word is already in IRC when the mode needs it, and an `Np` refills IRC from PC. A PC-relative
//! address is relative to its extension word, which sits at PC - 2. The 68000 spends two idle
//! clocks before reading through -(An) (not before writing through it) and two before an indexed
//! address. A byte through (A7)+ or -(A7) moves A7 by 2, keeping the stack word-aligned.
//!
//! The operand moves through the temporaries: the address in `t.ea`, the value in `t.data`.
//! A long goes out and comes in as two word cycles, high word first; a long written through
//! -(An), or written back after it was read, goes low word first.

use super::{At, M68k, Op, Sz};

/// The 12 addressing modes, decoded from an instruction's mode and register fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    D(u8),
    A(u8),
    Ind(u8),
    PostInc(u8),
    PreDec(u8),
    Disp(u8),
    Index(u8),
    AbsW,
    AbsL,
    PcDisp,
    PcIndex,
    Imm,
}

impl Mode {
    pub fn decode(mode: u16, reg: u16) -> Option<Mode> {
        let r = (reg & 7) as u8;
        Some(match mode & 7 {
            0 => Mode::D(r),
            1 => Mode::A(r),
            2 => Mode::Ind(r),
            3 => Mode::PostInc(r),
            4 => Mode::PreDec(r),
            5 => Mode::Disp(r),
            6 => Mode::Index(r),
            _ => match r {
                0 => Mode::AbsW,
                1 => Mode::AbsL,
                2 => Mode::PcDisp,
                3 => Mode::PcIndex,
                4 => Mode::Imm,
                _ => return None,
            },
        })
    }

    /// The mode in an opcode's low six bits.
    pub fn from_ea(op: u16) -> Option<Mode> {
        Mode::decode(op >> 3, op)
    }

    /// The operand is in memory (not a register, not an immediate).
    pub fn is_memory(self) -> bool {
        !matches!(self, Mode::D(_) | Mode::A(_) | Mode::Imm)
    }

    /// The manual's "control" modes: memory with no side effect on a register.
    pub fn is_control(self) -> bool {
        matches!(
            self,
            Mode::Ind(_) | Mode::Disp(_) | Mode::Index(_) | Mode::AbsW | Mode::AbsL | Mode::PcDisp | Mode::PcIndex
        )
    }

    /// The manual's "data alterable" modes: anything but An, PC-relative and immediate.
    pub fn is_data_alterable(self) -> bool {
        !matches!(self, Mode::A(_) | Mode::PcDisp | Mode::PcIndex | Mode::Imm)
    }

    /// Anything but An: the "data" modes.
    pub fn is_data(self) -> bool {
        !matches!(self, Mode::A(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    B,
    W,
    L,
}

impl Size {
    /// The size in an instruction's 2-bit size field (00 byte, 01 word, 10 long).
    pub fn from_bits(s: u16) -> Option<Size> {
        match s & 3 {
            0 => Some(Size::B),
            1 => Some(Size::W),
            2 => Some(Size::L),
            _ => None,
        }
    }

    pub fn mask(self) -> u32 {
        mask(self as u8)
    }

    pub fn msb(self) -> u32 {
        !(mask(self as u8) >> 1) & mask(self as u8)
    }
}

const fn mask(s: u8) -> u32 {
    match s {
        0 => 0xFF,
        1 => 0xFFFF,
        _ => 0xFFFF_FFFF,
    }
}

/// How far (An)+ and -(An) move An: the size in bytes, but 2 for a byte on A7.
const fn step(n: usize, s: u8) -> u32 {
    match s {
        0 if n == 7 => 2,
        0 => 1,
        1 => 2,
        _ => 4,
    }
}

fn sext16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// The index of a brief extension word in IRC: the 8-bit displacement plus Dn or An, as a
/// sign-extended word or as a long.
fn index(c: &M68k) -> u32 {
    let ext = c.irc;
    let r = (ext >> 12 & 7) as usize;
    let x = if ext & 0x8000 != 0 { c.a[r] } else { c.d[r] };
    let x = if ext & 0x0800 != 0 { x } else { sext16(x as u16) };
    (ext as u8 as i8 as i32 as u32).wrapping_add(x)
}

fn load_d<const N: usize, const S: u8>(c: &mut M68k) {
    c.t.data = c.d[N] & mask(S);
}
fn store_d<const N: usize, const S: u8>(c: &mut M68k) {
    c.d[N] = (c.d[N] & !mask(S)) | (c.t.data & mask(S));
}
fn load_a<const N: usize, const S: u8>(c: &mut M68k) {
    c.t.data = c.a[N] & mask(S);
}
/// MOVEA and the other writes to An: a word is sign-extended to the whole register.
fn store_a<const N: usize, const S: u8>(c: &mut M68k) {
    c.a[N] = if S == 2 { c.t.data } else { sext16(c.t.data as u16) };
}
fn ind<const N: usize>(c: &mut M68k) {
    c.t.ea = c.a[N];
}
fn post_inc<const N: usize, const S: u8>(c: &mut M68k) {
    c.t.ea = c.a[N];
    c.a[N] = c.a[N].wrapping_add(step(N, S));
}
fn post_inc_after<const N: usize, const S: u8>(c: &mut M68k) {
    c.a[N] = c.a[N].wrapping_add(step(N, S));
}
fn pre_dec<const N: usize, const S: u8>(c: &mut M68k) {
    c.a[N] = c.a[N].wrapping_sub(step(N, S));
    c.t.ea = c.a[N];
}
fn disp<const N: usize>(c: &mut M68k) {
    c.t.ea = c.a[N].wrapping_add(sext16(c.irc));
}
fn indexed<const N: usize>(c: &mut M68k) {
    c.t.ea = c.a[N].wrapping_add(index(c));
}

macro_rules! per_reg {
    ($f:ident) => {
        [$f::<0>, $f::<1>, $f::<2>, $f::<3>, $f::<4>, $f::<5>, $f::<6>, $f::<7>]
    };
}
macro_rules! per_size {
    ($f:ident, $n:literal) => {
        [$f::<$n, 0>, $f::<$n, 1>, $f::<$n, 2>]
    };
}
macro_rules! per_reg_size {
    ($f:ident) => {
        [
            per_size!($f, 0),
            per_size!($f, 1),
            per_size!($f, 2),
            per_size!($f, 3),
            per_size!($f, 4),
            per_size!($f, 5),
            per_size!($f, 6),
            per_size!($f, 7),
        ]
    };
}

/// `t.data <- Dn` (masked to the size), by register and size.
pub const LOAD_D: [[fn(&mut M68k); 3]; 8] = per_reg_size!(load_d);
/// `Dn <- t.data`, only the size's low bits.
pub const STORE_D: [[fn(&mut M68k); 3]; 8] = per_reg_size!(store_d);
pub const LOAD_A: [[fn(&mut M68k); 3]; 8] = per_reg_size!(load_a);
/// `An <- t.data`, a word sign-extended.
pub const STORE_A: [[fn(&mut M68k); 3]; 8] = per_reg_size!(store_a);
/// `t.ea <- An`.
pub const IND: [fn(&mut M68k); 8] = per_reg!(ind);
const POST_INC: [[fn(&mut M68k); 3]; 8] = per_reg_size!(post_inc);
const PRE_DEC: [[fn(&mut M68k); 3]; 8] = per_reg_size!(pre_dec);
/// (An)+'s step alone, for a write that moves An only once it is done (MOVE).
pub const POST_INC_AFTER: [[fn(&mut M68k); 3]; 8] = per_reg_size!(post_inc_after);
/// `t.ea <- An + d16`, the displacement in IRC.
pub const DISP: [fn(&mut M68k); 8] = per_reg!(disp);
const INDEXED: [fn(&mut M68k); 8] = per_reg!(indexed);

/// Pushes the ops that compute `mode`'s address into `t.ea`: extension words through Np, the
/// idle clocks of -(An) and the indexed modes, An's update for (An)+ and -(An) (by 2 for a byte
/// on A7).
pub fn address(ops: &mut Vec<Op>, mode: Mode, size: Size) {
    address_(ops, mode, size, true);
}

/// `address` for an operand that is only written: -(An) takes no idle clocks then.
pub fn write_address(ops: &mut Vec<Op>, mode: Mode, size: Size) {
    address_(ops, mode, size, false);
}

fn address_(ops: &mut Vec<Op>, mode: Mode, size: Size, read: bool) {
    let s = size as usize;
    match mode {
        Mode::D(_) | Mode::A(_) | Mode::Imm => {}
        Mode::Ind(n) => ops.push(Op::Do(IND[n as usize])),
        Mode::PostInc(n) => ops.push(Op::Do(POST_INC[n as usize][s])),
        Mode::PreDec(n) => {
            if read {
                ops.push(Op::Idle(2));
            }
            ops.push(Op::Do(PRE_DEC[n as usize][s]));
        }
        Mode::Disp(n) => ops.extend([Op::Do(DISP[n as usize]), Op::Np]),
        Mode::Index(n) => ops.extend([Op::Idle(2), Op::Do(INDEXED[n as usize]), Op::Np]),
        Mode::AbsW => ops.extend([Op::Do(|c| c.t.ea = sext16(c.irc)), Op::Np]),
        Mode::AbsL => {
            abs_l_high(ops);
            abs_l_low(ops);
        }
        Mode::PcDisp => ops.extend([Op::Do(|c| c.t.ea = c.pc.wrapping_sub(2).wrapping_add(sext16(c.irc))), Op::Np]),
        Mode::PcIndex => {
            ops.extend([Op::Idle(2), Op::Do(|c| c.t.ea = c.pc.wrapping_sub(2).wrapping_add(index(c))), Op::Np])
        }
    }
}

/// Pushes the ops that compute the target of JMP or JSR (a control mode) into `t.ea`. Unlike
/// `address`, there is no prefetch past the last extension word, which stays in IRC: the queue is
/// refilled from the target. In its place the vectors show idle clocks: 2 with a displacement or
/// an absolute word, 6 with an index; an absolute long fetches its low word and takes none.
pub fn jump_address(ops: &mut Vec<Op>, mode: Mode) {
    match mode {
        Mode::Ind(n) => ops.push(Op::Do(IND[n as usize])),
        Mode::Disp(n) => ops.extend([Op::Idle(2), Op::Do(DISP[n as usize])]),
        Mode::Index(n) => ops.extend([Op::Idle(6), Op::Do(INDEXED[n as usize])]),
        Mode::AbsW => ops.extend([Op::Idle(2), Op::Do(|c| c.t.ea = sext16(c.irc))]),
        Mode::AbsL => {
            abs_l_high(ops);
            ops.push(Op::Do(|c| c.t.ea |= c.irc as u32));
        }
        Mode::PcDisp => {
            ops.extend([Op::Idle(2), Op::Do(|c| c.t.ea = c.pc.wrapping_sub(2).wrapping_add(sext16(c.irc)))])
        }
        Mode::PcIndex => ops.extend([Op::Idle(6), Op::Do(|c| c.t.ea = c.pc.wrapping_sub(2).wrapping_add(index(c)))]),
        _ => unreachable!("{mode:?} is not a control mode"),
    }
}

/// The first half of an absolute long address: the high word from IRC, then the prefetch that
/// brings the low word in.
pub fn abs_l_high(ops: &mut Vec<Op>) {
    ops.extend([Op::Do(|c| c.t.ea = (c.irc as u32) << 16), Op::Np]);
}

/// The second half: the low word, then the prefetch past it.
pub fn abs_l_low(ops: &mut Vec<Op>) {
    ops.extend([Op::Do(|c| c.t.ea |= c.irc as u32), Op::Np]);
}

/// Pushes the ops that read the operand into `t.data` (or `t.src` with `into_src`, keeping
/// `t.data`): nothing for a register, Np for an immediate (two for a long), Read (high word then
/// low word for a long) for memory.
pub fn read(ops: &mut Vec<Op>, mode: Mode, size: Size, into_src: bool) {
    let swap = Op::Do(|c| std::mem::swap(&mut c.t.data, &mut c.t.src));
    if into_src {
        ops.push(swap);
    }
    let s = size as usize;
    match mode {
        Mode::D(n) => ops.push(Op::Do(LOAD_D[n as usize][s])),
        Mode::A(n) => ops.push(Op::Do(LOAD_A[n as usize][s])),
        Mode::Imm => match size {
            // a byte immediate is the extension word's low byte
            Size::B => ops.extend([Op::Do(|c| c.t.data = c.irc as u32 & 0xFF), Op::Np]),
            Size::W => ops.extend([Op::Do(|c| c.t.data = c.irc as u32), Op::Np]),
            Size::L => ops.extend([
                Op::Do(|c| c.t.data = (c.irc as u32) << 16),
                Op::Np,
                Op::Do(|c| c.t.data |= c.irc as u32),
                Op::Np,
            ]),
        },
        _ => match size {
            Size::B => ops.push(Op::Read { at: At::Ea(0), sz: Sz::Byte, hi: false }),
            Size::W => ops.push(Op::Read { at: At::Ea(0), sz: Sz::Word, hi: false }),
            Size::L => ops.extend([
                Op::Read { at: At::Ea(0), sz: Sz::Word, hi: true },
                Op::Read { at: At::Ea(2), sz: Sz::Word, hi: false },
            ]),
        },
    }
    if into_src {
        ops.push(swap);
    }
}

/// Pushes the ops that write `t.data` to `mode`: Write ops, or a Do for a register.
pub fn write(ops: &mut Vec<Op>, mode: Mode, size: Size) {
    let s = size as usize;
    match mode {
        Mode::D(n) => ops.push(Op::Do(STORE_D[n as usize][s])),
        Mode::A(n) => ops.push(Op::Do(STORE_A[n as usize][s])),
        Mode::Imm | Mode::PcDisp | Mode::PcIndex => unreachable!("{mode:?} is not writable"),
        _ => match size {
            Size::B => ops.push(Op::Write { at: At::Ea(0), sz: Sz::Byte, hi: false }),
            Size::W => ops.push(Op::Write { at: At::Ea(0), sz: Sz::Word, hi: false }),
            // through -(An) a long goes low word first, as the address goes down
            Size::L if matches!(mode, Mode::PreDec(_)) => ops.extend([
                Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
                Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
            ]),
            Size::L => ops.extend([
                Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
                Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
            ]),
        },
    }
}

/// `write` for an operand read first and written back (CLR, and the read-modify-write
/// instructions): a long goes low word first whatever the mode, as the vectors show.
pub fn write_back(ops: &mut Vec<Op>, mode: Mode, size: Size) {
    match (mode, size) {
        (Mode::D(_) | Mode::A(_), _) | (_, Size::B | Size::W) => write(ops, mode, size),
        _ => ops.extend([
            Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
            Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
        ]),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testbus::TestBus;
    use super::super::tests::clocks_to_retire;
    use super::super::{bus::Kind, M68k};
    use super::*;

    /// The bus log (kind, address) and clocks of MOVE.W <src>,D0.
    fn move_w_to_d0(src: u16, irc: u16, setup: impl Fn(&mut M68k, &mut TestBus)) -> (Vec<(Kind, u32)>, u64) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        setup(&mut cpu, &mut bus);
        cpu.begin_at(0x1000, 0x3000 | src, irc);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        (bus.log.iter().map(|l| (l.0, l.1)).collect(), n)
    }

    #[test]
    fn source_modes_read_in_order() {
        // (An): the operand, then the closing prefetch: 8 clocks
        let (log, n) = move_w_to_d0(0o20, 0x4E71, |c, _| c.a[0] = 0x2000);
        assert_eq!((log, n), (vec![(Kind::Read, 0x2000), (Kind::Fetch, 0x1004)], 8));
        // -(An): two idle clocks first: 10 clocks
        let (log, n) = move_w_to_d0(0o40, 0x4E71, |c, _| c.a[0] = 0x2002);
        assert_eq!((log, n), (vec![(Kind::Read, 0x2000), (Kind::Fetch, 0x1004)], 10));
        // d16(An): the displacement is in IRC, refilled before the read: 12 clocks
        let (log, n) = move_w_to_d0(0o50, 0x0010, |c, _| c.a[0] = 0x2000);
        assert_eq!((log, n), (vec![(Kind::Fetch, 0x1004), (Kind::Read, 0x2010), (Kind::Fetch, 0x1006)], 12));
        // abs.L: two fetches, the read, the prefetch: 16 clocks
        assert_eq!(move_w_to_d0(0o71, 0x0000, |_, b| b.set_word(0x1004, 0x2000)).1, 16);
        // #imm: one fetch, then the prefetch: 8 clocks
        assert_eq!(move_w_to_d0(0o74, 0x1234, |_, _| {}).1, 8);
    }

    #[test]
    fn modes_decode_from_their_fields() {
        assert_eq!(Mode::decode(0, 3), Some(Mode::D(3)));
        assert_eq!(Mode::decode(6, 5), Some(Mode::Index(5)));
        assert_eq!(Mode::decode(7, 4), Some(Mode::Imm));
        assert_eq!(Mode::decode(7, 5), None);
        assert!(Mode::PcIndex.is_memory() && !Mode::Imm.is_memory() && !Mode::A(0).is_memory());
    }

    #[test]
    fn a_byte_through_a7_moves_it_by_two() {
        let mut bus = TestBus::default();
        bus.set_word(0x2000, 0x1234);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x2000;
        cpu.a[0] = 0x3001;
        cpu.begin_at(0x1000, 0x101F, 0x4E71); // move.b (a7)+,d0
        clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!((cpu.a[7], cpu.d[0] & 0xFF), (0x2002, 0x12));
        cpu.begin_at(0x1000, 0x1020, 0x4E71); // move.b -(a0),d0
        clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!(cpu.a[0], 0x3000);
    }

    #[test]
    fn the_index_is_a_sign_extended_word_or_a_long() {
        let mut bus = TestBus::default();
        bus.set_word(0x1FFE, 0xBEEF);
        bus.set_word(0x0002_1FFE, 0xCAFE);
        let mut cpu = M68k::new();
        cpu.a[1] = 0x2000;
        cpu.d[2] = 0x0001_FFF0;
        // move.w 14(a1,d2.w),d0: $2000 - 16 + 14
        cpu.begin_at(0x1000, 0x3031, 0x200E);
        clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!(cpu.d[0] & 0xFFFF, 0xBEEF);
        // move.w 14(a1,d2.l),d0: $2000 + $1FFF0 + 14
        cpu.begin_at(0x1000, 0x3031, 0x280E);
        clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!(cpu.d[0] & 0xFFFF, 0xCAFE);
    }
}
