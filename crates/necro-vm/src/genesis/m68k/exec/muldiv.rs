//! The multiplications and divisions: MULU, MULS, DIVU and DIVS, a word source into a data
//! register. A multiplication takes the 32-bit product of the word source and Dn's low word; a
//! division divides the whole of Dn by the word source and leaves the remainder in Dn's high word
//! and the quotient in its low word. N and Z follow the product or the quotient, V and C clear
//! and X is kept. A quotient that does not fit in a word is an overflow: V set, C clear, and N, Z
//! and Dn unchanged (the vectors show N and Z kept). A division by zero raises exception 5.
//!
//! Their times depend on the data. The multiplier is a shift-and-add over the source's 16 bits:
//! MULU spends two clocks more for every 1 in the source, MULS for every pair of unlike adjacent
//! bits in the source with a 0 appended below it (Booth's recoding). The divider produces a
//! quotient bit per step, and a step's clocks depend on whether it subtracts. `divu_clocks` walks
//! DIVU's 15 steps one by one; `divs_clocks` is a formula over the operands' signs and the
//! quotient's bits, which comes to the same as walking DIVS's steps. The vectors agree with both.
//!
//! A multiplication's prefetch comes right after the operand, then the idle clocks; a division
//! idles first and prefetches last. The idle clocks are a `Jump` loop of two-clock steps over
//! `t.count`, so the program follows the data.

use super::{reg_x, C, N, V, Z};
use crate::genesis::m68k::ea::{self, Mode, Size};
use crate::genesis::m68k::{M68k, Op};

/// MULU's clocks with a register source: 38, and 2 for each 1 in the source.
pub fn mulu_clocks(src: u16) -> u32 {
    38 + 2 * src.count_ones()
}

/// MULS's clocks with a register source: 38, and 2 for each 01 or 10 pair in the source with a
/// 0 appended below its bit 0.
pub fn muls_clocks(src: u16) -> u32 {
    38 + 2 * (src ^ (src << 1)).count_ones()
}

/// DIVU's clocks with a register source, for a divisor that isn't 0. An overflow, found before
/// the first step, takes 10. Otherwise the divider shifts the dividend left 15 times; a step whose
/// shift carried out subtracts at once (2 clocks in all), any other compares first (6 clocks, 4
/// when it then subtracts). The setup and the last quotient bit take 76.
pub fn divu_clocks(dividend: u32, divisor: u16) -> u32 {
    let d = (divisor as u64) << 16;
    if dividend as u64 >= d {
        return 10;
    }
    let mut r = dividend as u64;
    let mut clocks = 76;
    for _ in 0..15 {
        let carry = r & 0x8000_0000 != 0;
        r = (r << 1) & 0xFFFF_FFFF;
        if carry {
            r = r.wrapping_sub(d) & 0xFFFF_FFFF;
        } else if r >= d {
            r -= d;
            clocks += 2;
        } else {
            clocks += 4;
        }
    }
    clocks
}

/// DIVS's clocks with a register source, for a divisor that isn't 0, as a formula rather than a
/// walk of the steps (the vectors agree with it). The signs cost first: 12 clocks, 14 with a
/// negative dividend; an overflow ends there, 4 clocks later. Otherwise the unsigned division of
/// the magnitudes costs 110 clocks more, plus 2 for each of the quotient magnitude's top 15 bits
/// that is 0, less 2 when both operands are positive and plus 2 for a positive divisor and a
/// negative dividend.
pub fn divs_clocks(dividend: u32, divisor: u16) -> u32 {
    let (n, d) = (dividend as i32, divisor as i16);
    let mut clocks = if n < 0 { 14 } else { 12 };
    if divs(dividend, divisor).is_none() {
        // The vectors end every overflow here, also a quotient whose magnitude fits in 16 bits
        // but not its sign, which the published step counts take through the whole division.
        return clocks + 4;
    }
    let q = n.unsigned_abs() / d.unsigned_abs() as u32;
    clocks += 110;
    if d >= 0 {
        if n >= 0 {
            clocks -= 2;
        } else {
            clocks += 2;
        }
    }
    // the top 15 of the quotient's 16 bits
    clocks + 2 * (!(q as u16) & 0xFFFE).count_ones()
}

/// DIVU: (quotient, remainder), or None on an overflow.
fn divu(dividend: u32, divisor: u16) -> Option<(u32, u32)> {
    let (q, r) = (dividend / divisor as u32, dividend % divisor as u32);
    (q <= 0xFFFF).then_some((q, r))
}

/// DIVS: (quotient, remainder) as words, the remainder with the dividend's sign, or None on an
/// overflow.
fn divs(dividend: u32, divisor: u16) -> Option<(u32, u32)> {
    let (a, b) = (dividend as i32 as i64, divisor as i16 as i64);
    let (q, r) = (a / b, a % b);
    i16::try_from(q).is_ok().then_some((q as u32 & 0xFFFF, r as u32 & 0xFFFF))
}

/// N and Z from `v` (`msb` its sign), V and C cleared, X kept.
fn nz(c: &mut M68k, v: u32, msb: u32) {
    let mut sr = c.sr & !(N | Z | V | C);
    if v & msb != 0 {
        sr |= N;
    }
    if v == 0 {
        sr |= Z;
    }
    c.sr = sr;
}

/// Dn <- Dn's low word times `t.data`'s; `t.count` <- the idle steps past the first 34 clocks.
fn mul<const SIGNED: bool>(c: &mut M68k) {
    let n = reg_x(c);
    let s = c.t.data as u16;
    let (r, clocks) = if SIGNED {
        ((c.d[n] as i16 as i32).wrapping_mul(s as i16 as i32) as u32, muls_clocks(s))
    } else {
        ((c.d[n] & 0xFFFF) * s as u32, mulu_clocks(s))
    };
    c.d[n] = r;
    nz(c, r, 0x8000_0000);
    c.t.count = (clocks - 38) / 2;
}

/// Dn / `t.data`: quotient and remainder into Dn, or V on an overflow, or exception 5 on a
/// divisor of 0; `t.count` <- the idle steps (two clocks each) before the closing prefetch.
fn div<const SIGNED: bool>(c: &mut M68k) {
    let n = reg_x(c);
    let (dividend, divisor) = (c.d[n], c.t.data as u16);
    if divisor == 0 {
        // its eight idle clocks are the exception's processing's; the vectors' one zero divisor
        // clears N, Z, V and C
        c.sr &= !(N | Z | V | C);
        c.raise(crate::genesis::m68k::exceptions::ZERO_DIVIDE);
        return;
    }
    let clocks = if SIGNED { divs_clocks(dividend, divisor) } else { divu_clocks(dividend, divisor) };
    c.t.count = (clocks - 4) / 2;
    let result = if SIGNED { divs(dividend, divisor) } else { divu(dividend, divisor) };
    match result {
        Some((q, r)) => {
            c.d[n] = r << 16 | q;
            nz(c, q, 0x8000);
        }
        // the vectors: N and Z are kept
        None => c.sr = (c.sr & !C) | V,
    }
}

/// The op index of a `Jump` target, `n` ops past the current end of `ops`.
fn ahead(ops: &[Op], n: usize) -> u8 {
    u8::try_from(ops.len() + n).expect("a program under 256 ops")
}

/// Two idle clocks for each step in `t.count`, as a loop.
fn idle_steps(ops: &mut Vec<Op>) {
    let end = ahead(ops, 4);
    ops.push(Op::Jump(|c| c.t.count == 0, end));
    ops.extend([Op::Do(|c| c.t.count -= 1), Op::Idle(2)]);
    let top = end - 4;
    ops.push(Op::Jump(|_| true, top));
    debug_assert_eq!(ops.len(), end as usize);
}

/// The program of a multiplication or a division, or None when `op` is not one.
pub fn decode(op: u16) -> Option<Vec<Op>> {
    let line = op >> 12;
    let opmode = op >> 6 & 7;
    if !matches!(line, 0x8 | 0xC) || !matches!(opmode, 3 | 7) {
        return None;
    }
    let src = Mode::from_ea(op)?;
    if !src.is_data() {
        return None;
    }
    let signed = opmode == 7;
    let mut ops = vec![];
    ea::address(&mut ops, src, Size::W);
    ea::read(&mut ops, src, Size::W, false);
    if line == 0xC {
        ops.extend([Op::Do(if signed { mul::<true> } else { mul::<false> }), Op::Ir, Op::Np, Op::Idle(34)]);
        idle_steps(&mut ops);
    } else {
        ops.push(Op::Do(if signed { div::<true> } else { div::<false> }));
        idle_steps(&mut ops);
        ops.extend([Op::Ir, Op::Np]);
    }
    Some(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis::m68k::testbus::TestBus;
    use crate::genesis::m68k::tests::clocks_to_retire;

    #[test]
    fn mulu_time_counts_the_ones_and_muls_the_transitions() {
        // MULU <ea>,Dn: 38 + 2 per 1 in the source; MULS: 38 + 2 per 01 or 10 pair in the source
        // with a 0 appended below it.
        assert_eq!(mulu_clocks(0x0000), 38);
        assert_eq!(mulu_clocks(0xFFFF), 70);
        assert_eq!(muls_clocks(0x0000), 38);
        assert_eq!(muls_clocks(0x5555), 70);
    }

    #[test]
    fn division_times_follow_the_quotient() {
        assert_eq!(divu_clocks(0x0001_0000, 1), 10, "overflow");
        assert_eq!(divs_clocks(0x0001_0000, 1), 16, "overflow");
        assert_eq!(divs_clocks(0xFFFF_0000, 1), 18, "overflow, negative dividend");
    }

    fn exec(ird: u16, setup: impl Fn(&mut M68k)) -> (M68k, u64) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        setup(&mut cpu);
        cpu.begin_at(0x1000, ird, 0x4E71);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        (cpu, n)
    }

    #[test]
    fn multiplications_and_divisions_by_register() {
        // mulu.w d1,d0: $FFFF * $FFFF
        let (cpu, n) = exec(0xC0C1, |c| {
            c.d[0] = 0x1234_FFFF;
            c.d[1] = 0xFFFF;
        });
        assert_eq!((cpu.d[0], cpu.sr & 0x1F, n), (0xFFFE_0001, N, 70));
        // muls.w d1,d0: -2 * 3
        let (cpu, n) = exec(0xC1C1, |c| {
            c.d[0] = 0xFFFE;
            c.d[1] = 3;
        });
        assert_eq!((cpu.d[0], cpu.sr & 0x1F, n), (0xFFFF_FFFA, N, muls_clocks(3) as u64));
        // divu.w d1,d0: 100 / 7
        let (cpu, n) = exec(0x80C1, |c| {
            c.d[0] = 100;
            c.d[1] = 7;
        });
        assert_eq!((cpu.d[0], n), (2 << 16 | 14, divu_clocks(100, 7) as u64));
        // divs.w d1,d0: -100 / 7
        let (cpu, _) = exec(0x81C1, |c| {
            c.d[0] = -100i32 as u32;
            c.d[1] = 7;
        });
        assert_eq!(cpu.d[0], 0xFFFE_FFF2);
        // divu.w d1,d0 overflows: d0 is kept
        let (cpu, n) = exec(0x80C1, |c| {
            c.d[0] = 0x0002_0000;
            c.d[1] = 1;
        });
        assert_eq!((cpu.d[0], cpu.sr & V, n), (0x0002_0000, V, 10));
    }

    #[test]
    fn divs_with_both_operands_negative() {
        // divs.w d1,d0, from DIVS's vectors: $EC5513DD / $9BB9 in 142 clocks
        let (cpu, n) = exec(0x81C1, |c| {
            c.d[0] = 0xEC55_13DD;
            c.d[1] = 0x9BB9;
        });
        assert_eq!((cpu.d[0], cpu.sr & 0x0F, n), (0xB490_3235, 0, 142));
        assert_eq!(divs_clocks(0xEC55_13DD, 0x9BB9), 142);
    }

    #[test]
    fn divu_by_zero_raises_exception_5() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.d[0] = 1234;
        cpu.begin_at(0x1000, 0x80C1, 0x4E71); // divu.w d1,d0 with d1 = 0
        cpu.a[7] = 0x8000;
        assert_eq!(crate::genesis::m68k::tests::exception(&mut cpu, &mut bus), (5, 0x1000));
        assert_eq!(cpu.d[0], 1234);
        assert_eq!(bus.word(0x7FFE), 0x1000, "the vectors: the dividing instruction's address");
    }
}
