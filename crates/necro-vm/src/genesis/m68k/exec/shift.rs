//! The shifts and rotates: ASL, ASR, LSL, LSR, ROL, ROR, ROXL and ROXR, on a data register by an
//! immediate count (1 to 8) or by the count in another data register (modulo 64), and on a word in
//! memory by one.
//!
//! The arithmetic shifts and the logical ones move the bits out through C and X; ASL also sets V
//! when the sign changed at any step. The rotates ROL and ROR send the bit out round to the other
//! end and into C, leaving X; ROXL and ROXR rotate through X, a ring of one bit more than the
//! operand. A count of 0 clears C (ROXL and ROXR copy X into it) and V and leaves X.
//!
//! A register shift takes the prefetch, two idle clocks (four on a long) and two more for every
//! bit; the loop over the count is a `Jump` loop so the clocks follow it. Memory takes the word's
//! read, the prefetch and its write.

use super::{reg_x, PerSize, C, N, V, X, Z};
use crate::genesis::m68k::ea::{self, Mode, Size, LOAD_D, STORE_D};
use crate::genesis::m68k::{M68k, Op};

const SIZES: [Size; 3] = [Size::B, Size::W, Size::L];

/// The kinds, numbered as in the opcode's type field.
const AS: u8 = 0;
const LS: u8 = 1;
const ROX: u8 = 2;
const RO: u8 = 3;

/// `t.data` shifted by `t.src` bits (the count, up to 63): the result and the flags.
fn shift<const KIND: u8, const LEFT: bool, const S: u8>(c: &mut M68k) {
    let size = SIZES[S as usize];
    let w = size.mask().count_ones();
    let n = c.t.src as u64;
    let v = c.t.data as u64 & size.mask() as u64;
    let x = c.sr & X != 0;
    let mask = size.mask() as u64;
    let (mut r, mut over) = (v, false);
    let carry;
    let mut keeps_x = false;
    if n == 0 {
        // the flags of a count of 0: C is X on ROXL and ROXR, else clear
        carry = KIND == ROX && x;
        keeps_x = true;
    } else {
        match (KIND, LEFT) {
            (AS | LS, true) => {
                r = (v << n) & mask;
                carry = (v << n) >> w & 1 != 0;
                if KIND == AS {
                    over = if n >= w as u64 {
                        v != 0
                    } else {
                        // the top n+1 bits are not all alike
                        let t = v >> (w as u64 - 1 - n) & ((1 << (n + 1)) - 1);
                        t != 0 && t != (1 << (n + 1)) - 1
                    };
                }
            }
            (LS, false) => {
                r = v >> n;
                carry = v >> (n - 1) & 1 != 0;
            }
            (AS, false) => {
                let s = (v << (64 - w)) as i64 >> (64 - w);
                r = (s >> n) as u64 & mask;
                // past the width every bit shifted out is the sign, so C and X take it, as the
                // MC68000 manual has it and MAME 0.276 and BlastEm 1.0 run it (tests/vm/genesis/cpu.s
                // check 13); SingleStepTests' vectors clear them there (see m68k_vectors.rs)
                carry = if n >= w as u64 { s < 0 } else { v >> (n - 1) & 1 != 0 };
            }
            (RO, left) => {
                let m = (n % w as u64) as u32;
                r = if m == 0 {
                    v
                } else if left {
                    ((v << m) | (v >> (w - m))) & mask
                } else {
                    ((v >> m) | (v << (w - m))) & mask
                };
                carry = if left { r & 1 != 0 } else { r >> (w - 1) & 1 != 0 };
                keeps_x = true;
            }
            _ => {
                // ROX: the ring is X above the operand
                let k = w as u64 + 1;
                let ring = (1u64 << k) - 1;
                let comb = (x as u64) << w | v;
                let m = n % k;
                let rot =
                    if LEFT { (comb << m | comb >> (k - m)) & ring } else { (comb >> m | comb << (k - m)) & ring };
                r = rot & mask;
                carry = rot >> w & 1 != 0;
            }
        }
    }
    let mut sr = c.sr & !(N | Z | V | C);
    if r & size.msb() as u64 != 0 {
        sr |= N;
    }
    if r == 0 {
        sr |= Z;
    }
    if over {
        sr |= V;
    }
    if carry {
        sr |= C;
    }
    if !keeps_x {
        sr = if carry { sr | X } else { sr & !X };
    }
    c.sr = sr;
    c.t.data = r as u32;
}

/// By kind, then direction (right, left).
const SHIFT: [[PerSize; 2]; 4] = [
    [per_size!(shift, AS, false), per_size!(shift, AS, true)],
    [per_size!(shift, LS, false), per_size!(shift, LS, true)],
    [per_size!(shift, ROX, false), per_size!(shift, ROX, true)],
    [per_size!(shift, RO, false), per_size!(shift, RO, true)],
];

/// The op index of a `Jump` target, `n` ops past the current end of `ops`.
fn ahead(ops: &[Op], n: usize) -> u8 {
    u8::try_from(ops.len() + n).expect("a program under 256 ops")
}

/// The program of a shift or a rotate, or None when `op` is not one.
pub fn decode(op: u16) -> Option<Vec<Op>> {
    if op >> 12 != 0xE {
        return None;
    }
    let mut ops = vec![];
    let left = op >> 8 & 1;
    if op >> 6 & 3 == 3 {
        // on a word in memory, by one: the kind is in bits 10-9
        let ea = Mode::from_ea(op)?;
        if op & 0x0800 != 0 || !ea.is_memory() || !ea.is_data_alterable() {
            return None;
        }
        let kind = (op >> 9 & 3) as usize;
        ops.push(Op::Do(|c| c.t.src = 1));
        ea::address(&mut ops, ea, Size::W);
        ea::read(&mut ops, ea, Size::W, false);
        ops.extend([Op::Do(SHIFT[kind][left as usize][1]), Op::Ir, Op::Np]);
        ea::write_back(&mut ops, ea, Size::W);
        return Some(ops);
    }
    let size = Size::from_bits(op >> 6)?;
    let (kind, n, s) = ((op >> 3 & 3) as usize, (op & 7) as usize, size as usize);
    // the count: bits 11-9 (0 is 8), or Dn modulo 64
    if op & 0x20 == 0 {
        ops.push(Op::Do(|c| c.t.src = [8, 1, 2, 3, 4, 5, 6, 7][reg_x(c)]));
    } else {
        ops.push(Op::Do(|c| c.t.src = c.d[reg_x(c)] & 63));
    }
    ops.extend([
        Op::Do(|c| c.t.count = c.t.src),
        Op::Do(LOAD_D[n][s]),
        Op::Do(SHIFT[kind][left as usize][s]),
        Op::Do(STORE_D[n][s]),
        Op::Ir,
        Op::Np,
        Op::Idle(if size == Size::L { 4 } else { 2 }),
    ]);
    // two idle clocks per bit
    let end = ahead(&ops, 4);
    ops.push(Op::Jump(|c| c.t.count == 0, end));
    ops.extend([Op::Do(|c| c.t.count -= 1), Op::Idle(2)]);
    let top = end - 4;
    ops.push(Op::Jump(|_| true, top));
    debug_assert_eq!(ops.len(), end as usize);
    Some(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis::m68k::testbus::TestBus;
    use crate::genesis::m68k::tests::clocks_to_retire;

    fn exec(ird: u16, setup: impl Fn(&mut M68k)) -> (M68k, u64) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        setup(&mut cpu);
        cpu.begin_at(0x1000, ird, 0x4E71);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        (cpu, n)
    }

    #[test]
    fn a_register_shift_takes_two_clocks_per_bit() {
        for (count, clocks) in [(0u32, 8u64), (1, 10), (8, 24), (63, 134)] {
            let mut bus = TestBus::default();
            let mut cpu = M68k::new();
            cpu.d[1] = count;
            cpu.d[0] = 0x1234_5678;
            cpu.begin_at(0x1000, 0xE3A8, 0x4E71); // lsl.l d1,d0
            assert_eq!(clocks_to_retire(&mut cpu, &mut bus), clocks, "count {count}");
        }
        // lsl.w #1,d0: 6 + 2
        assert_eq!(exec(0xE348, |_| {}).1, 8);
    }

    #[test]
    fn asl_sets_v_when_the_sign_changes_and_x_follows_c() {
        // asl.b #1,d0 on $40: the sign changes
        let (cpu, _) = exec(0xE300, |c| c.d[0] = 0x40);
        assert_eq!((cpu.d[0], cpu.sr & 0x1F), (0x80, N | V));
        // asl.b #2,d0 on $C0: the sign changes at the second step; C = X = 1
        let (cpu, _) = exec(0xE500, |c| c.d[0] = 0xC0);
        assert_eq!((cpu.d[0], cpu.sr & 0x1F), (0, X | Z | V | C));
    }

    #[test]
    fn asr_at_and_past_the_width_shifts_the_sign_into_c_and_x() {
        // asr.b, asr.w and asr.l d1,d0 of a negative operand: all ones, C = X = the sign
        for (ird, d0, w) in [(0xE220u16, 0x80u32, 8u32), (0xE260, 0x8000, 16), (0xE2A0, 0x8000_0000, 32)] {
            let mask = ((1u64 << w) - 1) as u32;
            for count in [w, w + 1, 40, 63] {
                let (cpu, _) = exec(ird, |c| {
                    c.d[0] = d0;
                    c.d[1] = count;
                });
                assert_eq!((cpu.d[0] & mask, cpu.sr & 0x1F), (mask, X | N | C), "width {w}, count {count}");
            }
            // a positive operand: 0, C and X clear
            let (cpu, _) = exec(ird, |c| {
                c.d[0] = d0 >> 1;
                c.d[1] = w + 1;
                c.sr = 0x2710;
            });
            assert_eq!((cpu.d[0] & mask, cpu.sr & 0x1F), (0, Z), "width {w}, positive");
        }
    }

    #[test]
    fn a_count_of_zero_clears_c_but_roxl_copies_x() {
        // lsl.b d1,d0 with d1 = 0 and X, C set: C clears, X stays (d0 is 0, so Z)
        let (cpu, _) = exec(0xE328, |c| c.sr = 0x2711);
        assert_eq!(cpu.sr & 0x1F, X | Z);
        // roxl.b d1,d0: C = X
        let (cpu, _) = exec(0xE330, |c| c.sr = 0x2710);
        assert_eq!(cpu.sr & 0x1F, X | Z | C);
    }

    #[test]
    fn rotates_through_x_and_memory_shifts_by_one() {
        // roxr.b #1,d0 with X set: $01 -> $80, X = C = 1
        let (cpu, _) = exec(0xE210 | 0x0200, |c| {
            c.d[0] = 1;
            c.sr = 0x2710;
        });
        assert_eq!((cpu.d[0], cpu.sr & 0x1F), (0x80, X | N | C));
        // asr.w (a0): $8001 -> $C000, C = 1
        let mut bus = TestBus::default();
        bus.set_word(0x2000, 0x8001);
        let mut cpu = M68k::new();
        cpu.a[0] = 0x2000;
        cpu.begin_at(0x1000, 0xE0D0, 0x4E71);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!((bus.mem[&0x2000], bus.mem[&0x2001], n), (0xC0, 0x00, 12));
        assert_eq!(cpu.sr & 0x1F, X | N | C);
    }
}
