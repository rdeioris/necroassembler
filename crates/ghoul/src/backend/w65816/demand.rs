//! Which values of one byte need something known in the byte above them. Registers and homes hold 16 bits,
//! and work that only looks at the low byte can leave anything in the high one.

use super::select::RULES;
use crate::ast::BinOp;
use crate::backend::accumulator::prepare::{own, Prepared};
use crate::backend::widths::{within, Widths};
use crate::hir::{Program, Symbol};
use crate::ir::*;

/// True if nothing can tell that the byte after this one is read too.
pub fn spills(place: &Place) -> bool {
    own(place) || matches!(place.base, Base::Symbol(Symbol::Data(_)))
}

/// True for a byte of memory that has to be read on its own.
pub fn is_exact(pre: &Prepared, v: Value) -> bool {
    v.temp().and_then(|t| pre.folded[t.0 as usize]).is_some_and(|p| !spills(&p))
}

pub struct Demand {
    pub widths: Widths,
    /// By temporary: something relies on its high byte, which is then as `widths` says.
    pub high: Vec<bool>,
}

impl Demand {
    pub fn new(p: &Program, pre: &Prepared) -> Demand {
        let f = &pre.f;
        let n = f.temps.len();
        // `asm` can leave anything above a byte, and a read that moved elsewhere gives no value here
        let mut in_asm = vec![false; n];
        for ins in f.blocks.iter().flat_map(|b| &b.ins) {
            if let Op::Asm { locals, .. } = &ins.op {
                locals.iter().for_each(|l| in_asm[l.1 .0 as usize] = true);
            }
        }
        let unknown: Vec<bool> = (0..n).map(|t| in_asm[t] || pre.folded[t].is_some()).collect();
        let mut widths = Widths::new(p, f, RULES, &unknown);
        for t in (0..n).filter(|t| in_asm[*t] && pre.pins[*t].is_some()) {
            widths.extended[t] = f.temps[t].width == Width::B1;
        }
        let mut d = Demand { widths, high: vec![false; n] };
        d.free(p, pre);
        loop {
            let before = d.high.clone();
            for b in &f.blocks {
                b.ins.iter().for_each(|i| d.op(p, pre, &i.op));
                match &b.end {
                    End::Branch { cond, .. } => d.cond(pre, cond),
                    End::Return(Some((v, _))) => d.value(pre, *v, true),
                    _ => {}
                }
            }
            if d.high == before {
                return d;
            }
        }
    }

    /// Keeps what is above the bytes that are extended by the way they are made, as that takes nothing.
    fn free(&mut self, p: &Program, pre: &Prepared) {
        let mut all: Vec<Option<bool>> = vec![None; self.high.len()];
        pre.f.params.iter().for_each(|t| all[t.0 as usize] = Some(true));
        for op in pre.f.blocks.iter().flat_map(|b| &b.ins).map(|i| &i.op) {
            for t in op.defs() {
                let clean = RULES.of(Width::B1, self.widths.signed[t.0 as usize]);
                let alone = op.values().iter().any(|v| is_exact(pre, *v));
                let fits = !alone && self.widths.result(p, &pre.f, op).is_some_and(|r| within(r, clean));
                let all = &mut all[t.0 as usize];
                *all = Some(all.unwrap_or(true) && fits);
            }
        }
        for (i, free) in all.into_iter().enumerate() {
            self.high[i] = free == Some(true) && pre.f.temps[i].width == Width::B1;
        }
    }

    /// True if a value's 16 bits are kept, and are its own.
    fn is_clean(&self, pre: &Prepared, v: Value, signed: bool) -> bool {
        match v {
            Value::Const(_) => true,
            Value::Addr(..) => false,
            Value::Temp(t) => {
                let there = pre.folded[t.0 as usize].is_none() && self.high[t.0 as usize];
                there && within(self.widths.range(t), RULES.of(Width::B1, signed))
            }
        }
    }

    /// True if values of one byte are compared as they are in 16 bits, which takes no change of width.
    pub fn whole(&self, pre: &Prepared, c: &Cond) -> bool {
        let equal = matches!(c.op, BinOp::Eq | BinOp::Ne);
        (equal || !c.signed) && self.is_clean(pre, c.a, c.signed) && self.is_clean(pre, c.b, c.signed)
    }

    /// True if something relies on all 16 bits of what an operation on bytes gives, as it comes.
    pub fn strict(&self, p: &Program, pre: &Prepared, op: &Op) -> bool {
        let Some(t) = op.dst() else { return false };
        let i = t.0 as usize;
        pre.sunk[i].is_none() && self.high[i] && !self.extends(p, pre, op) && self.known(p, pre, op)
    }

    fn known(&self, p: &Program, pre: &Prepared, op: &Op) -> bool {
        self.widths.result(p, &pre.f, op).is_some_and(|r| r != RULES.any())
    }

    /// True if the result of an operation on bytes is extended when it is there.
    pub fn extends(&self, p: &Program, pre: &Prepared, op: &Op) -> bool {
        let Some(t) = op.dst() else { return false };
        let i = t.0 as usize;
        let clean = RULES.of(Width::B1, self.widths.signed[i]);
        let is_clean = || self.widths.result(p, &pre.f, op).is_some_and(|r| within(r, clean));
        pre.sunk[i].is_none() && self.widths.extended[i] && !is_clean()
    }

    fn value(&mut self, pre: &Prepared, v: Value, needed: bool) {
        let Some(t) = pre.inner(v).temp().filter(|_| needed) else { return };
        if pre.folded[t.0 as usize].is_none() {
            self.high[t.0 as usize] = true;
        }
    }

    fn cond(&mut self, pre: &Prepared, c: &Cond) {
        let whole = c.width != Width::B1 || self.whole(pre, c);
        self.value(pre, c.a, whole);
        self.value(pre, c.b, whole);
    }

    fn op(&mut self, p: &Program, pre: &Prepared, op: &Op) {
        let strict = self.strict(p, pre, op);
        match op {
            Op::Bin { op, width, signed, a, b, .. } if op.compares() => {
                self.cond(pre, &Cond { op: *op, width: *width, signed: *signed, a: *a, b: *b })
            }
            Op::Bin { op: BinOp::Shl | BinOp::Shr, width, a, b, .. } => {
                self.value(pre, *a, strict || *width != Width::B1);
                self.value(pre, *b, true);
            }
            Op::Bin { op: BinOp::Mul | BinOp::Div | BinOp::Rem, a, b, .. } | Op::MulWide { a, b, .. } => {
                self.value(pre, *a, true);
                self.value(pre, *b, true);
            }
            Op::Bin { width, a, b, .. } => {
                self.value(pre, *a, strict || *width != Width::B1);
                self.value(pre, *b, strict || *width != Width::B1);
            }
            Op::Neg { width, a, .. } | Op::Not { width, a, .. } | Op::Copy { width, a, .. } => {
                self.value(pre, *a, strict || *width != Width::B1)
            }
            Op::Store { width, a, .. } => self.value(pre, *a, *width != Width::B1),
            Op::Widen { a, .. } => self.value(pre, *a, true),
            Op::Call { args, .. } => args.iter().for_each(|a| self.value(pre, a.0, true)),
            Op::Asm { locals, .. } => {
                for (_, t) in locals.iter().filter(|l| pre.pins[l.1 .0 as usize].is_some()) {
                    self.value(pre, Value::Temp(*t), true);
                }
            }
            Op::Fresh { .. } | Op::AddressOf { .. } | Op::Load { .. } | Op::CopyMemory { .. } => {}
        }
        // pointers and indexes, with those of the reads and writes that moved here
        let mut all: Vec<Place> = op.places();
        let moved = |v: &Value| pre.inner(*v).temp().and_then(|t| pre.folded[t.0 as usize]);
        all.extend(op.values().iter().filter_map(moved));
        all.extend(op.defs().iter().filter_map(|t| pre.sunk[t.0 as usize]));
        all.iter().flat_map(|p| p.temps().collect::<Vec<_>>()).for_each(|t| self.high[t.0 as usize] = true);
    }
}
