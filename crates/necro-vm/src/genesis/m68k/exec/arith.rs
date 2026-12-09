//! The arithmetic: ADD, ADDA, ADDI, ADDQ, ADDX, SUB, SUBA, SUBI, SUBQ, SUBX, CMP, CMPA, CMPI,
//! CMPM, NEG and NEGX. An addition or a subtraction sets X N Z V C (X is a copy of C); CMP and
//! CMPA leave X alone; ADDX, SUBX and NEGX add X in and clear Z only when the result isn't 0, so
//! a chain of them over a multi-precision number leaves Z set only when the whole of it is 0.
//! ADDA, SUBA and ADDQ/SUBQ to An set no flags and work on the whole register, a word source
//! sign-extended; CMPA compares the whole register too.
//!
//! The bus cycles are the operand's (the destination's read, for a read-modify-write, then the
//! closing prefetch, then its write: a long low word first), and the 68000 spends idle clocks
//! after the prefetch on a long to a register: SingleStepTests' vectors give each count.

use super::{reg_x, reg_y, PerSize};
pub use super::{C, N, V, X, Z};
use crate::genesis::m68k::ea::{self, Mode, Size, LOAD_D, STORE_D};
use crate::genesis::m68k::{At, M68k, Op, Sz};

const SIZES: [Size; 3] = [Size::B, Size::W, Size::L];

/// a + b (+ x): the result masked to `size` and the flags X N Z V C.
pub fn add_flags(size: Size, a: u32, b: u32, x: bool) -> (u32, u16) {
    let (m, msb) = (size.mask(), size.msb());
    let (a, b) = (a & m, b & m);
    let r = a.wrapping_add(b).wrapping_add(x as u32) & m;
    let mut f = 0;
    if r & msb != 0 {
        f |= N;
    }
    if r == 0 {
        f |= Z;
    }
    // the operands' signs agree and the result's differs
    if (!(a ^ b) & (a ^ r)) & msb != 0 {
        f |= V;
    }
    // the carry out of the top bit
    if ((a & b) | (!r & (a | b))) & msb != 0 {
        f |= C | X;
    }
    (r, f)
}

/// a - b (- x).
pub fn sub_flags(size: Size, a: u32, b: u32, x: bool) -> (u32, u16) {
    let (m, msb) = (size.mask(), size.msb());
    let (a, b) = (a & m, b & m);
    let r = a.wrapping_sub(b).wrapping_sub(x as u32) & m;
    let mut f = 0;
    if r & msb != 0 {
        f |= N;
    }
    if r == 0 {
        f |= Z;
    }
    // the operands' signs differ and the result's differs from a's
    if ((a ^ b) & (a ^ r)) & msb != 0 {
        f |= V;
    }
    // the borrow into the top bit
    if ((!a & b) | (r & (!a | b))) & msb != 0 {
        f |= C | X;
    }
    (r, f)
}

/// The operations on `t.data` (the destination) and `t.src` (the source).
const ADD: u8 = 0;
const SUB: u8 = 1;
const CMP: u8 = 2;
const ADDX: u8 = 3;
const SUBX: u8 = 4;
const NEG: u8 = 5;
const NEGX: u8 = 6;

/// `t.data <- t.data op t.src` at the size, with the flags (CMP keeps `t.data`).
fn alu<const OP: u8, const S: u8>(c: &mut M68k) {
    let size = SIZES[S as usize];
    let (d, s) = (c.t.data, c.t.src);
    let x = c.sr & X != 0;
    let (r, f) = match OP {
        ADD => add_flags(size, d, s, false),
        SUB | CMP => sub_flags(size, d, s, false),
        ADDX => add_flags(size, d, s, x),
        SUBX => sub_flags(size, d, s, x),
        NEG => sub_flags(size, 0, d, false),
        _ => sub_flags(size, 0, d, x),
    };
    match OP {
        CMP => c.sr = (c.sr & !(N | Z | V | C)) | (f & !X),
        ADDX | SUBX | NEGX => c.sr = (c.sr & !(X | N | Z | V | C)) | (f & !Z) | (c.sr & f & Z),
        _ => {
            c.sr = (c.sr & !(X | N | Z | V | C)) | f;
        }
    }
    if OP != CMP {
        c.t.data = r;
    }
}

const ALU: [PerSize; 7] = [
    per_size!(alu, ADD),
    per_size!(alu, SUB),
    per_size!(alu, CMP),
    per_size!(alu, ADDX),
    per_size!(alu, SUBX),
    per_size!(alu, NEG),
    per_size!(alu, NEGX),
];

/// ADDA, SUBA and CMPA on the An in bits 11-9, with `t.src` (a word sign-extended).
fn address_op<const OP: u8, const S: u8>(c: &mut M68k) {
    let s = if S == 1 { c.t.src as u16 as i16 as i32 as u32 } else { c.t.src };
    let n = reg_x(c);
    match OP {
        ADD => c.a[n] = c.a[n].wrapping_add(s),
        SUB => c.a[n] = c.a[n].wrapping_sub(s),
        _ => {
            let (_, f) = sub_flags(Size::L, c.a[n], s, false);
            c.sr = (c.sr & !(N | Z | V | C)) | (f & !X);
        }
    }
}

const ADDRESS_OP: [[fn(&mut M68k); 2]; 3] = [
    [address_op::<ADD, 1>, address_op::<ADD, 2>],
    [address_op::<SUB, 1>, address_op::<SUB, 2>],
    [address_op::<CMP, 1>, address_op::<CMP, 2>],
];

/// ADDQ and SUBQ's data, in bits 11-9: 1 to 8 (0 is 8).
fn quick(c: &M68k) -> u32 {
    match reg_x(c) {
        0 => 8,
        n => n as u32,
    }
}

/// The program of an arithmetic instruction, or None when `op` is not one.
pub fn decode(op: u16) -> Option<Vec<Op>> {
    let mut ops = vec![];
    let ea = Mode::from_ea(op);
    let size = Size::from_bits(op >> 6);
    match op >> 12 {
        // ADDI, SUBI, CMPI
        0 => {
            let kind = match op & 0x0F00 {
                0x0600 => ADD,
                0x0400 => SUB,
                0x0C00 => CMP,
                _ => return None,
            };
            let (size, ea) = (size?, ea?);
            if !ea.is_data_alterable() {
                return None;
            }
            immediate(&mut ops, ALU[kind as usize], kind == CMP, size, ea);
        }
        // ADDQ, SUBQ (size 11 is Scc and DBcc)
        5 => {
            let (size, ea) = (size?, ea?);
            let kind = if op & 0x0100 != 0 { SUB } else { ADD };
            if !(ea.is_data_alterable() || matches!(ea, Mode::A(_) if size != Size::B)) {
                return None;
            }
            add_quick(&mut ops, kind, size, ea);
        }
        // NEGX, NEG (size 11 is MOVE from SR and MOVE to CCR)
        4 => {
            let kind = match op & 0x0F00 {
                0x0000 => NEGX,
                0x0400 => NEG,
                _ => return None,
            };
            let (size, ea) = (size?, ea?);
            if !ea.is_data_alterable() {
                return None;
            }
            unary(&mut ops, ALU[kind as usize], size, ea);
        }
        0xD | 0x9 | 0xB => {
            let opmode = op >> 6 & 7;
            let ea = ea?;
            let kind = match op >> 12 {
                0xD => ADD,
                0x9 => SUB,
                _ => CMP,
            };
            let x = (op >> 9 & 7) as u8;
            match opmode {
                // <ea>,Dn
                0..=2 => {
                    let size = SIZES[opmode as usize];
                    if size == Size::B && matches!(ea, Mode::A(_)) {
                        return None;
                    }
                    to_register(&mut ops, ALU[kind as usize], kind == CMP, size, ea, x);
                }
                // ADDA, SUBA, CMPA
                3 | 7 => to_address(&mut ops, kind, if opmode == 3 { Size::W } else { Size::L }, ea),
                // CMPM (Ay)+,(Ax)+; the rest of line B is EOR (logic.rs)
                _ if kind == CMP => match ea {
                    Mode::A(y) => cmpm(&mut ops, SIZES[opmode as usize - 4], y, x),
                    _ => return None,
                },
                // ADD, SUB Dn,<ea>; with Dy or -(Ay) in the ea field, ADDX and SUBX
                _ => {
                    let size = SIZES[opmode as usize - 4];
                    let extended = if kind == ADD { ADDX } else { SUBX };
                    match ea {
                        Mode::D(y) => extended_registers(&mut ops, extended, size, y, x),
                        Mode::A(y) => extended_memory(&mut ops, extended, size, y, x),
                        _ if ea.is_memory() && ea.is_data_alterable() => {
                            from_register(&mut ops, ALU[kind as usize], size, ea)
                        }
                        _ => return None,
                    }
                }
            }
        }
        _ => return None,
    }
    Some(ops)
}

/// The closing prefetch of an operation on a data register, then the idle clocks a long takes.
pub(super) fn prefetch_then_idle(ops: &mut Vec<Op>, size: Size, idle: u8) {
    ops.extend([Op::Ir, Op::Np]);
    if size == Size::L {
        ops.push(Op::Idle(idle));
    }
}

/// ADD, SUB, CMP (`compare`), AND, OR <ea>,Dn: the source into `t.src`, Dn into `t.data`, then
/// `alu`. A long takes four idle clocks after the prefetch from a register or an immediate, two
/// from memory; CMP two from any.
pub(super) fn to_register(ops: &mut Vec<Op>, alu: PerSize, compare: bool, size: Size, src: Mode, x: u8) {
    let s = size as usize;
    ea::address(ops, src, size);
    ea::read(ops, src, size, true);
    ops.extend([Op::Do(LOAD_D[x as usize][s]), Op::Do(alu[s])]);
    if !compare {
        ops.push(Op::Do(STORE_D[x as usize][s]));
    }
    let idle = if compare || src.is_memory() { 2 } else { 4 };
    prefetch_then_idle(ops, size, idle);
}

/// ADDA, SUBA, CMPA <ea>,An. The vectors: ADDA and SUBA take four idle clocks after the
/// prefetch, but a long from memory two; CMPA two.
fn to_address(ops: &mut Vec<Op>, kind: u8, size: Size, src: Mode) {
    ea::address(ops, src, size);
    ea::read(ops, src, size, true);
    ops.push(Op::Do(ADDRESS_OP[kind as usize][size as usize - 1]));
    let idle = if kind == CMP || (size == Size::L && src.is_memory()) { 2 } else { 4 };
    ops.extend([Op::Ir, Op::Np, Op::Idle(idle)]);
}

/// A read-modify-write of `dst` with `t.src`: the operand, `alu`, the closing prefetch, then the
/// write (a long low word first).
fn modify(ops: &mut Vec<Op>, alu: PerSize, size: Size, dst: Mode) {
    ea::address(ops, dst, size);
    ea::read(ops, dst, size, false);
    ops.extend([Op::Do(alu[size as usize]), Op::Ir, Op::Np]);
    ea::write_back(ops, dst, size);
}

/// ADD, SUB, AND, OR, EOR Dn,<ea> (memory).
pub(super) fn from_register(ops: &mut Vec<Op>, alu: PerSize, size: Size, dst: Mode) {
    ops.push(Op::Do(|c| c.t.src = c.d[reg_x(c)]));
    modify(ops, alu, size, dst);
}

/// ADDI, SUBI, CMPI (`compare`), ANDI, ORI, EORI #<data>,<ea>: the immediate first, then the
/// operand. To Dn a long takes four idle clocks after the prefetch (CMPI two).
pub(super) fn immediate(ops: &mut Vec<Op>, alu: PerSize, compare: bool, size: Size, dst: Mode) {
    ea::read(ops, Mode::Imm, size, true);
    match dst {
        Mode::D(n) => {
            let s = size as usize;
            ops.extend([Op::Do(LOAD_D[n as usize][s]), Op::Do(alu[s])]);
            if !compare {
                ops.push(Op::Do(STORE_D[n as usize][s]));
            }
            prefetch_then_idle(ops, size, if compare { 2 } else { 4 });
        }
        _ if compare => {
            ea::address(ops, dst, size);
            ea::read(ops, dst, size, false);
            ops.extend([Op::Do(alu[size as usize]), Op::Ir, Op::Np]);
        }
        _ => modify(ops, alu, size, dst),
    }
}

/// ADDQ, SUBQ #<1-8>,<ea>. To An the whole register, no flags, and four idle clocks after the
/// prefetch for a word or a long (8 clocks). SingleStepTests' vectors give a long two (6 clocks);
/// the manual, Yacht and BlastEm 1.0 (measured with a loop of ADDQ.L #1,A0 under
/// tools/vm/compare.py) give 8, and crates/necro-vm/tests/m68k_vectors.rs expects those vectors 2
/// clocks longer.
fn add_quick(ops: &mut Vec<Op>, kind: u8, size: Size, dst: Mode) {
    let q = Op::Do(|c| c.t.src = quick(c));
    match dst {
        Mode::A(_) => {
            ops.push(Op::Do(if kind == ADD {
                |c| c.a[reg_y(c)] = c.a[reg_y(c)].wrapping_add(quick(c))
            } else {
                |c| c.a[reg_y(c)] = c.a[reg_y(c)].wrapping_sub(quick(c))
            }));
            ops.extend([Op::Ir, Op::Np, Op::Idle(4)]);
        }
        Mode::D(n) => {
            let s = size as usize;
            ops.extend([q, Op::Do(LOAD_D[n as usize][s]), Op::Do(ALU[kind as usize][s])]);
            ops.push(Op::Do(STORE_D[n as usize][s]));
            prefetch_then_idle(ops, size, 4);
        }
        _ => {
            ops.push(q);
            modify(ops, ALU[kind as usize], size, dst);
        }
    }
}

/// NEG, NEGX (0 - the operand (- X)) and NOT <ea>: `alu` on the operand alone. Dn.L takes two
/// idle clocks after the prefetch.
pub(super) fn unary(ops: &mut Vec<Op>, alu: PerSize, size: Size, dst: Mode) {
    match dst {
        Mode::D(n) => {
            let s = size as usize;
            ops.extend([Op::Do(LOAD_D[n as usize][s]), Op::Do(alu[s]), Op::Do(STORE_D[n as usize][s])]);
            prefetch_then_idle(ops, size, 2);
        }
        _ => modify(ops, alu, size, dst),
    }
}

/// ADDX, SUBX Dy,Dx: a long takes four idle clocks after the prefetch.
fn extended_registers(ops: &mut Vec<Op>, kind: u8, size: Size, y: u8, x: u8) {
    let s = size as usize;
    ops.extend([
        Op::Do(LOAD_D[y as usize][s]),
        Op::Do(|c| c.t.src = c.t.data),
        Op::Do(LOAD_D[x as usize][s]),
        Op::Do(ALU[kind as usize][s]),
        Op::Do(STORE_D[x as usize][s]),
    ]);
    prefetch_then_idle(ops, size, 4);
}

/// `An -= 2`, `t.ea <- An`: one word of a long read through -(An), the low word first.
fn down_y(c: &mut M68k) {
    let n = reg_y(c);
    c.a[n] = c.a[n].wrapping_sub(2);
    c.t.ea = c.a[n];
}
fn down_x(c: &mut M68k) {
    let n = reg_x(c);
    c.a[n] = c.a[n].wrapping_sub(2);
    c.t.ea = c.a[n];
}

/// ADDX, SUBX -(Ay),-(Ax): two idle clocks, the source, the destination, the closing prefetch,
/// the write. The vectors: a long is read a word at a time going down, the low word first, and
/// written low word, prefetch, high word.
fn extended_memory(ops: &mut Vec<Op>, kind: u8, size: Size, y: u8, x: u8) {
    if size == Size::L {
        let lo = Op::Read { at: At::Ea(0), sz: Sz::Word, hi: false };
        let hi = Op::Read { at: At::Ea(0), sz: Sz::Word, hi: true };
        ops.extend([
            Op::Idle(2),
            Op::Do(down_y),
            lo,
            Op::Do(down_y),
            hi,
            Op::Do(|c| c.t.src = c.t.data),
            Op::Do(down_x),
            lo,
            Op::Do(down_x),
            hi,
            Op::Do(ALU[kind as usize][2]),
            Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
            Op::Ir,
            Op::Np,
            Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
        ]);
        return;
    }
    ea::address(ops, Mode::PreDec(y), size);
    ea::read(ops, Mode::PreDec(y), size, true);
    ea::write_address(ops, Mode::PreDec(x), size);
    ea::read(ops, Mode::PreDec(x), size, false);
    ops.extend([Op::Do(ALU[kind as usize][size as usize]), Op::Ir, Op::Np]);
    ea::write(ops, Mode::PreDec(x), size);
}

/// CMPM (Ay)+,(Ax)+: the source, the destination, the prefetch.
fn cmpm(ops: &mut Vec<Op>, size: Size, y: u8, x: u8) {
    ea::address(ops, Mode::PostInc(y), size);
    ea::read(ops, Mode::PostInc(y), size, true);
    ea::address(ops, Mode::PostInc(x), size);
    ea::read(ops, Mode::PostInc(x), size, false);
    ops.extend([Op::Do(ALU[CMP as usize][size as usize]), Op::Ir, Op::Np]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis::m68k::testbus::TestBus;
    use crate::genesis::m68k::tests::clocks_to_retire;

    #[test]
    fn add_and_sub_flags() {
        assert_eq!(add_flags(Size::W, 0x7FFF, 1, false), (0x8000, N | V), "signed overflow");
        assert_eq!(add_flags(Size::W, 0xFFFF, 1, false), (0, Z | C | X), "carry out");
        assert_eq!(add_flags(Size::B, 0x0F, 0xF0, true), (0, Z | C | X), "with X in");
        assert_eq!(sub_flags(Size::B, 0, 1, false), (0xFF, N | C | X), "borrow");
        assert_eq!(sub_flags(Size::L, 0x8000_0000, 1, false), (0x7FFF_FFFF, V), "signed overflow");
    }

    fn run(ird: u16, irc: u16, setup: impl Fn(&mut M68k, &mut TestBus)) -> (M68k, TestBus, u64) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        setup(&mut cpu, &mut bus);
        cpu.begin_at(0x1000, ird, irc);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        (cpu, bus, n)
    }

    #[test]
    fn cmp_leaves_x_and_the_register() {
        // cmp.w d1,d0 with X set: 1 - 2 borrows
        let (cpu, _, n) = run(0xB041, 0x4E71, |c, _| {
            c.d[0] = 1;
            c.d[1] = 2;
            c.sr = 0x2710;
        });
        assert_eq!((cpu.d[0], cpu.sr & 0x1F, n), (1, X | N | C, 4));
    }

    #[test]
    fn addx_clears_z_only_on_a_nonzero_result() {
        // addx.b d1,d0: 0 + 0 + 0 keeps Z set, 0 + 1 clears it
        let (cpu, _, _) = run(0xD101, 0x4E71, |c, _| c.sr = 0x2704);
        assert_eq!(cpu.sr & Z, Z);
        let (cpu, _, _) = run(0xD101, 0x4E71, |c, _| {
            c.d[1] = 1;
            c.sr = 0x2704;
        });
        assert_eq!((cpu.d[0], cpu.sr & Z), (1, 0));
    }

    #[test]
    fn adda_word_sign_extends_and_sets_no_flags() {
        // adda.w d0,a0: 8 clocks
        let (cpu, _, n) = run(0xD0C0, 0x4E71, |c, _| {
            c.d[0] = 0xFFFF;
            c.a[0] = 0x1000;
            c.sr = 0x2700;
        });
        assert_eq!((cpu.a[0], cpu.sr, n), (0x0FFF, 0x2700, 8));
    }

    #[test]
    fn addq_to_memory_writes_a_long_back_low_word_first() {
        // addq.l #1,(a0)
        let (_, bus, n) = run(0x5290, 0x4E71, |c, b| {
            c.a[0] = 0x2000;
            b.set_long(0x2000, 0x0000_FFFF);
        });
        assert_eq!((bus.word(0x2000), bus.word(0x2002), n), (0x0001, 0x0000, 20));
        let writes: Vec<u32> =
            bus.log.iter().filter(|l| l.0 == crate::genesis::m68k::bus::Kind::Write).map(|l| l.1).collect();
        assert_eq!(writes, [0x2002, 0x2000]);
    }

    #[test]
    fn neg_and_subx_through_memory() {
        // neg.w d0
        let (cpu, _, _) = run(0x4440, 0x4E71, |c, _| c.d[0] = 1);
        assert_eq!((cpu.d[0], cpu.sr & 0x1F), (0xFFFF, X | N | C));
        // subx.l -(a1),-(a0): 30 clocks
        let (cpu, bus, n) = run(0x9189, 0x4E71, |c, b| {
            c.a[0] = 0x2004;
            c.a[1] = 0x3004;
            b.set_long(0x2000, 0x0001_0000);
            b.set_long(0x3000, 0x0000_0001);
        });
        assert_eq!((bus.word(0x2000), bus.word(0x2002), cpu.a[0], cpu.a[1], n), (0x0000, 0xFFFF, 0x2000, 0x3000, 30));
    }
}
