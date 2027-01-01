//! What registers hold above the width of their values. An operation leaves anything there, and a use that
//! looks at the whole register, such as a comparison, needs it extended. To extend only where that changes
//! something, this works out the range of each register's 32 bits, as a signed number.

use crate::ast::BinOp;
use crate::check::fold;
use crate::hir::{Program, Ty};
use crate::ir::*;
use std::collections::HashMap;

pub type Range = (i64, i64);

/// Nothing is known.
pub const ANY: Range = (-0x8000_0000, 0x7FFF_FFFF);

pub struct Widths {
    /// By temporary; none for those that no code reached yet.
    ranges: Vec<Option<Range>>,
    /// Those read more often with their sign.
    pub signed: Vec<bool>,
    /// Extended whenever they get a value, rather than at each use.
    pub extended: Vec<bool>,
    /// Counters of loops that hold exactly what they count.
    pub counts: Vec<Option<(i64, i64)>>,
    /// The blocks that end with the test of such a loop, with the number the counter stops at.
    pub stops: HashMap<usize, i64>,
}

pub fn of(width: Width, signed: bool) -> Range {
    match width {
        Width::B4 => ANY,
        w => fold::range(w.bytes(), signed),
    }
}

pub fn within(a: Range, b: Range) -> bool {
    a.0 >= b.0 && a.1 <= b.1
}

/// A number as a register holds it: its low bytes, extended.
pub fn number(n: i64, width: Width, signed: bool) -> i64 {
    fold::wrap(fold::wrap(n, width.bytes(), signed), 4, true)
}

fn join(a: Range, b: Range) -> Range {
    (a.0.min(b.0), a.1.max(b.1))
}

/// The range if a result never leaves 32 bits, or else any.
fn fits(r: Range) -> Range {
    if within(r, ANY) {
        r
    } else {
        ANY
    }
}

/// How many bits the numbers of a range take, without the sign.
fn bits(r: Range) -> u32 {
    let of = |n: i64| 64 - (if n < 0 { !n } else { n }).leading_zeros();
    of(r.0).max(of(r.1))
}

pub fn is_signed(ty: &Ty) -> bool {
    ty.is_signed()
}

/// The values an operation needs extended, with the width and sign.
fn needs(p: &Program, op: &Op) -> Vec<(Value, Width, bool)> {
    match op {
        Op::Bin { op: BinOp::Shr, width, signed, a, .. } => vec![(*a, *width, *signed)],
        Op::Bin { op, width, signed, a, b, .. } if op.compares() || matches!(op, BinOp::Div | BinOp::Rem) => {
            vec![(*a, *width, *signed), (*b, *width, *signed)]
        }
        Op::MulWide { signed, a, b, .. } => vec![(*a, Width::B2, *signed), (*b, Width::B2, *signed)],
        Op::Widen { from, signed, a, .. } => vec![(*a, *from, *signed)],
        Op::Call { func, args, .. } => {
            let params = &p.funcs[*func].locals;
            args.iter().zip(params).map(|((v, w), l)| (*v, *w, is_signed(&l.ty))).collect()
        }
        op => {
            let index = |p: Place| p.index.map(|(t, w)| (Value::Temp(t), w, false));
            op.places().into_iter().filter_map(index).collect()
        }
    }
}

fn end_needs(p: &Program, func: usize, end: &End) -> Vec<(Value, Width, bool)> {
    match end {
        End::Branch { cond, .. } => vec![(cond.a, cond.width, cond.signed), (cond.b, cond.width, cond.signed)],
        End::Return(Some((v, w))) => vec![(*v, *w, p.funcs[func].ret.as_ref().is_some_and(is_signed))],
        _ => Vec::new(),
    }
}

impl Widths {
    pub fn new(p: &Program, f: &Function) -> Widths {
        let len = f.temps.len();
        let locals = &p.funcs[f.func].locals;
        let mut needed = vec![[0f64; 2]; len];
        let mut given = vec![(0f64, 0); len];
        let mut in_asm = vec![false; len];
        for b in &f.blocks {
            let weight = 10f64.powi(b.depth.min(8) as i32);
            let list = b.ins.iter().flat_map(|i| needs(p, &i.op)).chain(end_needs(p, f.func, &b.end));
            for (v, _, signed) in list {
                v.temp().into_iter().for_each(|t| needed[t.0 as usize][signed as usize] += weight);
            }
            for ins in &b.ins {
                for t in ins.op.defs() {
                    given[t.0 as usize].0 += weight;
                    given[t.0 as usize].1 += 1;
                }
                if let Op::Asm { locals, .. } = &ins.op {
                    locals.iter().for_each(|l| in_asm[l.1 .0 as usize] = true);
                }
            }
        }
        let sign = |(i, t): (usize, &TempInfo)| match t.local {
            Some(l) => is_signed(&locals[l].ty),
            None => needed[i][1] > needed[i][0],
        };
        let signed = f.temps.iter().enumerate().map(sign).collect();
        let none = vec![None; len];
        let Counters { counts, next, stops } = counters(f);
        let mut w = Widths { ranges: none.clone(), signed, extended: vec![false; len], counts, stops };
        w.flow(p, f);
        for (i, t) in f.temps.iter().enumerate() {
            let clean = w.ranges[i].is_none_or(|r| within(r, of(t.width, w.signed[i])));
            if clean || in_asm[i] || w.counts[i].is_some() || next[i] {
                continue;
            }
            let (uses, (defs, n)) = (needed[i][w.signed[i] as usize], given[i]);
            w.extended[i] = uses > defs || uses == defs && n > 1;
        }
        w.ranges = none;
        w.flow(p, f);
        w
    }

    /// Works out the ranges, going round loops a few times before giving up on what still grows.
    fn flow(&mut self, p: &Program, f: &Function) {
        for (i, t) in f.params.iter().enumerate() {
            let ty = &p.funcs[f.func].locals[i].ty;
            self.ranges[t.0 as usize] = Some(of(Width::of(p.size(ty)), is_signed(ty)));
        }
        for turn in 0.. {
            let mut changed = false;
            for ins in f.blocks.iter().flat_map(|b| &b.ins) {
                let give = |t: Temp, r: Range, changed: &mut bool, w: &mut Widths| {
                    let i = t.0 as usize;
                    let new = w.ranges[i].map_or(r, |old| join(old, r));
                    if w.ranges[i] != Some(new) {
                        w.ranges[i] = Some(if turn < 4 { new } else { ANY });
                        *changed = true;
                    }
                };
                if let Op::Asm { locals, .. } = &ins.op {
                    locals.iter().for_each(|l| give(l.1, ANY, &mut changed, self));
                } else if let (Some(t), Some(mut r)) = (ins.op.dst(), self.result(p, f, &ins.op)) {
                    let i = t.0 as usize;
                    if self.extended[i] {
                        r = self.clean(r, f.temps[i].width, self.signed[i]);
                    }
                    give(t, r, &mut changed, self);
                }
            }
            if !changed {
                return;
            }
        }
    }

    /// A range after extending.
    fn clean(&self, r: Range, width: Width, signed: bool) -> Range {
        if within(r, of(width, signed)) {
            r
        } else {
            of(width, signed)
        }
    }

    /// What the register of a temporary can hold.
    pub fn range(&self, t: Temp) -> Range {
        match self.counts[t.0 as usize] {
            Some((a, b)) if a < b => (a, b - 1),
            Some((a, b)) => (b + 1, a),
            None => self.ranges[t.0 as usize].unwrap_or(ANY),
        }
    }

    /// What an operation leaves in the register of its result, before extending it. None if nothing got there
    /// yet.
    pub fn result(&self, p: &Program, f: &Function, op: &Op) -> Option<Range> {
        let raw = |v: Value, w: Width, signed: bool| match v {
            Value::Temp(t) if self.counts[t.0 as usize].is_some() => Some(self.range(t)),
            Value::Temp(t) => self.ranges[t.0 as usize],
            Value::Const(n) => Some((number(n, w, signed), number(n, w, signed))),
            Value::Addr(..) => Some(ANY),
        };
        let extended = |v: Value, w: Width, signed: bool| raw(v, w, signed).map(|r| self.clean(r, w, signed));
        Some(match op {
            Op::Bin { op, .. } if op.compares() => (0, 1),
            Op::Bin { op: op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), width, a, b, .. } => {
                let (a, b) = (raw(*a, *width, true)?, raw(*b, *width, true)?);
                match op {
                    BinOp::Add => fits((a.0 + b.0, a.1 + b.1)),
                    BinOp::Sub => fits((a.0 - b.1, a.1 - b.0)),
                    _ => product(a, b),
                }
            }
            Op::Bin { op: op @ (BinOp::And | BinOp::Or | BinOp::Xor), width, a, b, .. } => {
                let (a, b) = (raw(*a, *width, false)?, raw(*b, *width, false)?);
                let most = (1i64 << bits(a).max(bits(b))) - 1;
                match (op, a.0 >= 0, b.0 >= 0) {
                    (BinOp::And, true, true) => (0, a.1.min(b.1)),
                    (BinOp::And, true, false) => (0, a.1),
                    (BinOp::And, false, true) => (0, b.1),
                    (_, true, true) => (0, most),
                    _ => (!most, most),
                }
            }
            Op::Bin { op: BinOp::Shl, width, a, b, .. } => match (raw(*a, *width, true)?, b) {
                (a, Value::Const(n)) => fits((a.0 << (n & 31), a.1 << (n & 31))),
                _ => ANY,
            },
            Op::Bin { op: BinOp::Shr, width, signed, a, b, .. } => {
                let a = extended(*a, *width, *signed)?;
                match b {
                    Value::Const(n) if *width == Width::B4 && !signed && n & 31 != 0 => (0, 0xFFFF_FFFF >> (n & 31)),
                    _ if *width == Width::B4 && !signed => ANY,
                    Value::Const(n) => (a.0 >> (n & 31), a.1 >> (n & 31)),
                    _ => (a.0.min(0), a.1.max(0)),
                }
            }
            Op::Bin { op: op @ (BinOp::Div | BinOp::Rem), width, signed, a, .. } => {
                let a = extended(*a, *width, *signed)?;
                let most = a.0.abs().max(a.1.abs());
                match op {
                    _ if *width == Width::B4 => ANY,
                    _ if !signed => (0, a.1),
                    BinOp::Rem => (if a.0 < 0 { -most } else { 0 }, a.1.max(0)),
                    _ => (-most, most),
                }
            }
            Op::Bin { .. } => ANY,
            Op::MulWide { signed, a, b, .. } => {
                product(extended(*a, Width::B2, *signed)?, extended(*b, Width::B2, *signed)?)
            }
            Op::Neg { width, a, .. } => {
                let a = raw(*a, *width, true)?;
                fits((-a.1, -a.0))
            }
            Op::Not { width, a, .. } => {
                let a = raw(*a, *width, true)?;
                (!a.1, !a.0)
            }
            Op::Widen { from, signed, a, .. } => extended(*a, *from, *signed)?,
            Op::Copy { width, dst, a } => raw(*a, *width, self.signed[dst.0 as usize])?,
            Op::Load { width, dst, .. } => of(*width, self.signed[dst.0 as usize]),
            Op::Call { func, .. } => {
                let ty = p.funcs[*func].ret.as_ref()?;
                of(Width::of(p.size(ty)), is_signed(ty))
            }
            Op::AddressOf { .. } | Op::Fresh { .. } => ANY,
            Op::Store { .. } | Op::CopyMemory { .. } | Op::Asm { .. } => return None,
        })
        .inspect(|_| debug_assert!(f.temps.len() == self.ranges.len()))
    }
}

fn product(a: Range, b: Range) -> Range {
    let all = [a.0 * b.0, a.0 * b.1, a.1 * b.0, a.1 * b.1];
    fits((*all.iter().min().unwrap(), *all.iter().max().unwrap()))
}

#[derive(Default)]
struct Counters {
    counts: Vec<Option<(i64, i64)>>,
    /// True for what holds the next number of one of them.
    next: Vec<bool>,
    stops: HashMap<usize, i64>,
}

/// The loop counters that are still only set, stepped and tested as they were lowered, by temporary.
fn counters(f: &Function) -> Counters {
    let fits = |c: &(i64, i64)| within((c.0.min(c.1), c.0.max(c.1)), ANY);
    let mut out = Counters { next: vec![false; f.temps.len()], ..Counters::default() };
    let all = || f.blocks.iter().flat_map(|b| &b.ins);
    for (n, info) in f.temps.iter().enumerate() {
        let t = Temp(n as u32);
        let (counts, next) = match info.counts.filter(|c| !info.kept && fits(c)) {
            Some(c) => {
                step(f, t, all().filter(|i| i.op.defs().contains(&t)).count()).map_or((None, None), |(block, next)| {
                    out.stops.insert(block, c.1);
                    (Some(c), next)
                })
            }
            None => (None, None),
        };
        out.counts.push(counts);
        next.into_iter().for_each(|t| out.next[t.0 as usize] = true);
    }
    out
}

/// Where a counter takes its next number, right before the test, and what had that number before it if
/// something else needed it too.
fn step(f: &Function, t: Temp, defs: usize) -> Option<(usize, Option<Temp>)> {
    let steps = |op: &Op| matches!(op, Op::Bin { op: BinOp::Add | BinOp::Sub, a, b: Value::Const(1), .. } if *a == Value::Temp(t));
    let sets = |op: &Op| matches!(op, Op::Copy { dst, a: Value::Const(_), .. } if *dst == t);
    let starts = f.blocks.iter().flat_map(|b| &b.ins).filter(|i| sets(&i.op)).count();
    if (defs, starts) != (2, 1) {
        return None;
    }
    for (n, b) in f.blocks.iter().enumerate() {
        let Some(last) = b.ins.last().filter(|i| i.op.dst() == Some(t) && !sets(&i.op)) else { continue };
        let End::Branch { cond: Cond { op: BinOp::Ne, a: Value::Temp(tested), b: Value::Const(_), .. }, .. } = b.end
        else {
            return None;
        };
        return match last.op {
            _ if steps(&last.op) => (tested == t).then_some((n, None)),
            Op::Copy { a: Value::Temp(next), .. } if tested == t || tested == next => {
                let mut made = f.blocks.iter().flat_map(|b| &b.ins).filter(|i| i.op.defs().contains(&next));
                let one = made.next().is_some_and(|i| steps(&i.op)) && made.next().is_none();
                (one && !f.params.contains(&next)).then_some((n, Some(next)))
            }
            _ => None,
        };
    }
    None
}
