//! One backend for each CPU, from three-address code to assembly.

pub mod accumulator;
mod color;
pub mod m68k;
pub mod mips;
pub mod mos6502;
pub mod sm83;
pub mod w65816;
mod widths;

use crate::hir::{Program, Ty, Value};

/// The names and sizes of the three largest, for an error.
fn largest(mut list: Vec<(String, u32)>) -> String {
    list.sort_by_key(|x| std::cmp::Reverse(x.1));
    list.iter().take(3).map(|(name, size)| format!("{name} with {size}")).collect::<Vec<_>>().join(", ")
}

/// The numbers and addresses of a value, each with its offset and size. False if an `asm` block gives
/// some of them.
fn numbers<'a>(p: &Program, ty: &Ty, v: &'a Value, at: u32, out: &mut Vec<(u32, u32, &'a Value)>) -> bool {
    match (ty, v) {
        (_, Value::Asm(_)) => false,
        (Ty::Array(item, _), Value::List(items)) => {
            let size = p.size(item);
            items.iter().enumerate().all(|(i, v)| numbers(p, item, v, at + i as u32 * size, out))
        }
        (Ty::Struct(s), Value::List(items)) => {
            let fields = &p.structs[*s].fields;
            items.iter().zip(fields).all(|(v, f)| numbers(p, &f.ty, v, at + f.offset, out))
        }
        _ => {
            out.push((at, p.size(ty), v));
            true
        }
    }
}
