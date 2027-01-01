//! Arithmetic on values known at compile time.

use crate::ast::{BinOp, UnOp};
use crate::hir::Ty;

/// Wraps `v` to the type's width, sign-extended if it is signed.
pub fn wrap(v: i64, bytes: u32, signed: bool) -> i64 {
    let shift = 64 - 8 * bytes;
    if signed {
        v << shift >> shift
    } else {
        ((v as u64) << shift >> shift) as i64
    }
}

/// Wraps to a scalar type, whose pointers take `pointer` bytes.
pub fn wrap_to(v: i64, ty: &Ty, pointer: u32) -> i64 {
    match ty {
        Ty::Int { bytes, signed } => wrap(v, *bytes, *signed),
        Ty::Bool => v & 1,
        Ty::Far(_) => wrap(v, 4, false),
        _ => wrap(v, pointer, false),
    }
}

/// The smallest and largest value of an integer type.
pub fn range(bytes: u32, signed: bool) -> (i64, i64) {
    let bits = 8 * bytes;
    if signed {
        (-(1 << (bits - 1)), (1 << (bits - 1)) - 1)
    } else {
        (0, (1 << bits) - 1)
    }
}

pub fn unary(op: UnOp, v: i64) -> Option<i64> {
    match op {
        UnOp::Neg => v.checked_neg(),
        UnOp::BitNot => Some(!v),
        UnOp::Not => Some(1 - v),
    }
}

/// The exact result, to be wrapped to a type or, for bare numbers, checked. Division by zero and the
/// size of shifts are checked before.
pub fn binary(op: BinOp, a: i64, b: i64) -> i128 {
    use BinOp::*;
    let (a, b) = (a as i128, b as i128);
    match op {
        Add => a + b,
        Sub => a - b,
        Mul => a * b,
        Div => a / b,
        Rem => a % b,
        And => a & b,
        Or => a | b,
        Xor => a ^ b,
        Shl => a << b,
        Shr => a >> b,
        Eq => (a == b) as i128,
        Ne => (a != b) as i128,
        Lt => (a < b) as i128,
        Le => (a <= b) as i128,
        Gt => (a > b) as i128,
        Ge => (a >= b) as i128,
        Both => a & b,
        Either => a | b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_and_ranges() {
        assert_eq!(wrap(300, 1, false), 44);
        assert_eq!(wrap(200, 1, true), -56);
        assert_eq!(wrap(-1, 4, false), 0xFFFF_FFFF);
        assert_eq!(wrap(0x8000_0000, 4, true), -0x8000_0000);
        assert_eq!(wrap_to(0x1_2345, &Ty::Addr, 2), 0x2345);
        assert_eq!(range(1, true), (-128, 127));
        assert_eq!(range(4, false), (0, 0xFFFF_FFFF));
    }

    #[test]
    fn operators() {
        assert_eq!(binary(BinOp::Div, -7, 2), -3);
        assert_eq!(binary(BinOp::Rem, -7, 2), -1);
        assert_eq!(binary(BinOp::Shr, -8, 1), -4);
        assert_eq!(binary(BinOp::Shl, 1, 62), 1 << 62);
        assert_eq!(wrap(binary(BinOp::Mul, 0xFFFF_FFFF, 0xFFFF_FFFF) as i64, 4, false), 1);
        assert_eq!(unary(UnOp::Not, 0), Some(1));
        assert_eq!(unary(UnOp::BitNot, 0x0F), Some(-16));
    }
}
