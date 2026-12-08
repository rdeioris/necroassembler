//! The decimal arithmetic: ABCD, SBCD and NBCD, on bytes holding two binary-coded decimal digits.
//! The 68000 adds or subtracts in binary, with X, then corrects each digit that carried (or
//! borrowed) or went past 9 by 6. X and C are the decimal carry; Z, as with ADDX, is cleared by a
//! result that isn't 0 and otherwise kept, so a chain over a long decimal number leaves it set only
//! when the whole of it is 0. N is the result's bit 7. V is set when the correction turned bit 7
//! from 0 to 1 (adding) or from 1 to 0 (subtracting): only inputs that are not decimal do that.
//!
//! ABCD and SBCD work on Dy,Dx (the prefetch, then two idle clocks) or on -(Ay),-(Ax) (two idle
//! clocks, the source, the destination, the prefetch, the write); NBCD (0 - the operand - X) on
//! any data alterable operand.

use super::{reg_x, reg_y, C, N, V, X, Z};
use crate::genesis::m68k::ea::{self, Mode, Size, LOAD_D, STORE_D};
use crate::genesis::m68k::{M68k, Op};

/// `d + s + x` in decimal: the result and the flags X N Z V C (Z set when the result is 0).
pub fn abcd(d: u8, s: u8, x: bool) -> (u8, u16) {
    let bin = d as u16 + s as u16 + x as u16;
    // the low digit is corrected when its sum went past 9, the high one when the binary sum went
    // past $99
    let mut fix = 0u16;
    if (d & 0xF) as u16 + (s & 0xF) as u16 + x as u16 > 9 {
        fix |= 0x06;
    }
    let carry = bin > 0x99;
    if carry {
        fix |= 0x60;
    }
    let r = bin + fix;
    let res = r as u8;
    let mut f = 0;
    if carry {
        f |= X | C;
    }
    if res & 0x80 != 0 {
        f |= N;
    }
    if res == 0 {
        f |= Z;
    }
    if (bin as u8) & 0x80 == 0 && res & 0x80 != 0 {
        f |= V;
    }
    (res, f)
}

/// `d - s - x` in decimal.
pub fn sbcd(d: u8, s: u8, x: bool) -> (u8, u16) {
    let bin = (d as u16).wrapping_sub(s as u16).wrapping_sub(x as u16);
    // the low digit borrowed, the high one when the whole byte did
    let low_borrow = ((d & 0xF) as u16) < (s & 0xF) as u16 + x as u16;
    let high_borrow = bin & 0x100 != 0;
    let mut fix = 0u16;
    if low_borrow {
        fix |= 0x06;
    }
    if high_borrow {
        fix |= 0x60;
    }
    let r = bin.wrapping_sub(fix);
    let res = r as u8;
    let carry = high_borrow || (r & 0x100 != 0);
    let mut f = 0;
    if carry {
        f |= X | C;
    }
    if res & 0x80 != 0 {
        f |= N;
    }
    if res == 0 {
        f |= Z;
    }
    if (bin as u8) & 0x80 != 0 && res & 0x80 == 0 {
        f |= V;
    }
    (res, f)
}

const ADD: u8 = 0;
const SUB: u8 = 1;
const NEG: u8 = 2;

/// `t.data <- t.data op t.src` (NBCD: `0 - t.data`) with the flags, Z only ever cleared.
fn bcd<const OP: u8>(c: &mut M68k) {
    let x = c.sr & X != 0;
    let (d, s) = (c.t.data as u8, c.t.src as u8);
    let (r, f) = match OP {
        ADD => abcd(d, s, x),
        SUB => sbcd(d, s, x),
        _ => sbcd(0, d, x),
    };
    c.sr = (c.sr & !(X | N | Z | V | C)) | (f & !Z) | (c.sr & f & Z);
    c.t.data = r as u32;
}

const BCD: [fn(&mut M68k); 3] = [bcd::<ADD>, bcd::<SUB>, bcd::<NEG>];

/// The program of a decimal instruction, or None when `op` is not one.
pub fn decode(op: u16) -> Option<Vec<Op>> {
    let mut ops = vec![];
    match op {
        // ABCD and SBCD: Dy,Dx, or with bit 3 -(Ay),-(Ax)
        _ if op & 0xB1F0 == 0x8100 => {
            let kind = if op >> 12 == 0xC { ADD } else { SUB };
            let (x, y) = ((op >> 9 & 7) as u8, (op & 7) as u8);
            if op & 8 == 0 {
                ops.extend([
                    Op::Do(|c| c.t.src = c.d[reg_y(c)] & 0xFF),
                    Op::Do(|c| c.t.data = c.d[reg_x(c)] & 0xFF),
                    Op::Do(BCD[kind as usize]),
                    Op::Do(|c| c.d[reg_x(c)] = (c.d[reg_x(c)] & !0xFF) | c.t.data),
                    Op::Ir,
                    Op::Np,
                    Op::Idle(2),
                ]);
            } else {
                ea::address(&mut ops, Mode::PreDec(y), Size::B);
                ea::read(&mut ops, Mode::PreDec(y), Size::B, true);
                ea::write_address(&mut ops, Mode::PreDec(x), Size::B);
                ea::read(&mut ops, Mode::PreDec(x), Size::B, false);
                ops.extend([Op::Do(BCD[kind as usize]), Op::Ir, Op::Np]);
                ea::write(&mut ops, Mode::PreDec(x), Size::B);
            }
        }
        // NBCD
        _ if op & 0xFFC0 == 0x4800 => {
            let ea = Mode::from_ea(op)?;
            if !ea.is_data_alterable() {
                return None;
            }
            match ea {
                Mode::D(n) => ops.extend([
                    Op::Do(LOAD_D[n as usize][0]),
                    Op::Do(BCD[NEG as usize]),
                    Op::Do(STORE_D[n as usize][0]),
                    Op::Ir,
                    Op::Np,
                    Op::Idle(2),
                ]),
                _ => {
                    ea::address(&mut ops, ea, Size::B);
                    ea::read(&mut ops, ea, Size::B, false);
                    ops.extend([Op::Do(BCD[NEG as usize]), Op::Ir, Op::Np]);
                    ea::write_back(&mut ops, ea, Size::B);
                }
            }
        }
        _ => return None,
    }
    Some(ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_addition_and_subtraction() {
        assert_eq!(abcd(0x19, 0x28, false), (0x47, 0));
        assert_eq!(abcd(0x99, 0x01, false), (0x00, X | C | Z));
        assert_eq!(abcd(0x45, 0x54, true), (0x00, X | C | Z));
        assert_eq!(sbcd(0x47, 0x28, false), (0x19, 0));
        assert_eq!(sbcd(0x00, 0x01, false), (0x99, X | N | C));
        assert_eq!(sbcd(0x00, 0x00, true), (0x99, X | N | C), "NBCD of 0 with X");
    }

    #[test]
    fn z_is_only_ever_cleared() {
        let mut cpu = M68k::new();
        let mut run = |data: u32, src: u32, sr: u16| {
            cpu.t.data = data;
            cpu.t.src = src;
            cpu.sr = sr;
            bcd::<ADD>(&mut cpu);
            cpu.sr & Z
        };
        assert_eq!(run(0, 0, 0x2704), Z, "a 0 result keeps Z set");
        assert_eq!(run(0, 0, 0x2700), 0, "a 0 result leaves Z clear");
        assert_eq!(run(0x12, 0x01, 0x2704), 0, "a result that isn't 0 clears Z");
    }
}
