//! Three-address code made ready for a CPU with few registers: reads that go straight into the operation
//! that uses them, results that go straight to memory, and values that can share a place.

use super::code::Reg;
use crate::ast::BinOp;
use crate::hir::{Program, Symbol};
use crate::ir::*;
use crate::opt::Set;

/// A function ready for `select`.
#[derive(Clone)]
pub struct Prepared {
    pub f: Function,
    /// By temporary: where it is read when it is used.
    pub folded: Vec<Option<Place>>,
    /// By temporary: the narrower value it is, with zeros above it, when that is read instead.
    pub narrow: Vec<Option<(Value, Width)>>,
    /// By temporary: where it goes as it is worked out.
    pub sunk: Vec<Option<Place>>,
    /// By temporary: the register of a pinned local.
    pub pins: Vec<Option<Reg>>,
    /// By temporary: the program asks for zero page.
    pub zero_page: Vec<bool>,
    /// The bytes that one instruction works on.
    unit: u32,
}

/// How a comparison is done, which decides the order its sides are read in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// `==`, `!=`, `<` or `>=`, after changing sides if `swap`.
    pub op: BinOp,
    pub swap: bool,
    /// The number on the right, if there is one, as an unsigned one.
    pub number: Option<i64>,
}

pub fn plan(op: BinOp, width: Width, signed: bool, b: Value) -> Plan {
    let mask = (1i64 << width.bits()) - 1;
    let number = if let Value::Const(n) = b { Some(n & mask) } else { None };
    let most = if signed { mask >> 1 } else { mask };
    let (op, by) = match op {
        BinOp::Gt => (BinOp::Ge, 1),
        BinOp::Le => (BinOp::Lt, 1),
        op => return Plan { op, swap: false, number },
    };
    match number {
        Some(n) if n != most => Plan { op, swap: false, number: Some((n + by) & mask) },
        // `a > b` is `b < a`
        _ => Plan { op: if op == BinOp::Ge { BinOp::Lt } else { BinOp::Ge }, swap: true, number: None },
    }
}

impl Prepared {
    /// A function as it is, for a CPU that reads and writes memory as the operations say.
    pub fn plain(p: &Program, f: Function) -> Prepared {
        let n = f.temps.len();
        let locals = &p.funcs[f.func].locals;
        let zero_page = f.temps.iter().map(|t| t.local.is_some_and(|l| locals[l].zero_page)).collect();
        let none = || vec![None; n];
        Prepared { f, folded: none(), narrow: vec![None; n], sunk: none(), pins: vec![None; n], zero_page, unit: 1 }
    }

    pub fn seen(&self, p: &Place) -> bool {
        self.f.seen(p)
    }

    /// True for what takes more than one instruction to read.
    fn wide(&self, width: Width) -> bool {
        width.bytes() > self.unit
    }

    /// The value that is read for this one.
    pub fn inner(&self, v: Value) -> Value {
        v.temp().and_then(|t| self.narrow.get(t.0 as usize).copied().flatten()).map_or(v, |n| n.0)
    }

    /// What is read for a temporary.
    fn read_for(&self, t: Temp, out: &mut Vec<Temp>) {
        let Some(t) = self.inner(Value::Temp(t)).temp() else { return };
        match &self.folded[t.0 as usize] {
            Some(p) => out.extend(p.temps()),
            None => out.push(t),
        }
    }

    /// Every temporary an operation reads, with those of the reads and writes that moved into it.
    pub fn uses(&self, op: &Op) -> Vec<Temp> {
        let mut out = Vec::new();
        op.uses().into_iter().for_each(|t| self.read_for(t, &mut out));
        for p in op.defs().iter().filter_map(|t| self.sunk[t.0 as usize].as_ref()) {
            out.extend(p.temps());
        }
        out
    }

    pub fn defs(&self, op: &Op) -> Vec<Temp> {
        op.defs().into_iter().filter(|t| self.sunk[t.0 as usize].is_none()).collect()
    }

    pub fn end_uses(&self, end: &End) -> Vec<Temp> {
        let mut out = Vec::new();
        end.uses().for_each(|t| self.read_for(t, &mut out));
        out
    }

    /// The temporaries needed after each block.
    pub fn needed_after(&self) -> Vec<Set> {
        let f = &self.f;
        let mut after = vec![Set::new(f.temps.len()); f.blocks.len()];
        let mut before = after.clone();
        let mut changed = true;
        while changed {
            changed = false;
            for (i, b) in f.blocks.iter().enumerate().rev() {
                for next in b.end.next() {
                    after[i].join(&before[next]);
                }
                let mut live = after[i].clone();
                self.end_uses(&b.end).iter().for_each(|t| live.add(t.0 as usize));
                b.ins.iter().rev().for_each(|ins| self.step_back(&mut live, &ins.op));
                changed |= before[i].join(&live);
            }
        }
        after
    }

    pub fn step_back(&self, live: &mut Set, op: &Op) {
        self.defs(op).iter().for_each(|t| live.remove(t.0 as usize));
        self.uses(op).iter().for_each(|t| live.add(t.0 as usize));
    }
}

pub fn prepare(p: &Program, f: Function, unit: u32) -> Prepared {
    let locals = &p.funcs[f.func].locals;
    let local = |t: &TempInfo| t.local.map(|l| &locals[l]);
    let pins = f.temps.iter().map(|t| local(t).and_then(|l| l.pin.as_deref()).map(Reg::parse)).collect();
    let zero_page = f.temps.iter().map(|t| local(t).is_some_and(|l| l.zero_page)).collect();
    let n = f.temps.len();
    let mut out =
        Prepared { f, folded: vec![None; n], narrow: vec![None; n], sunk: vec![None; n], pins, zero_page, unit };
    let count = count(&out.f);
    ranges(&mut out.f, &count);
    let count = if unit > 1 { indexes(&mut out.f, count) } else { count };
    for b in 0..out.f.blocks.len() {
        fold(&mut out, b, &count);
        narrow(&mut out, b, &count);
        sink(&mut out, b, &count);
    }
    share(&mut out);
    out
}

/// By temporary: how often it gets a value, and how often it is used.
fn count(f: &Function) -> Vec<(u32, u32)> {
    let mut count = vec![(0, 0); f.temps.len()];
    f.params.iter().for_each(|t| count[t.0 as usize].0 += 1);
    for b in &f.blocks {
        for ins in &b.ins {
            ins.op.defs().iter().for_each(|t| count[t.0 as usize].0 += 1);
            ins.op.uses().iter().for_each(|t| count[t.0 as usize].1 += 1);
        }
        b.end.uses().for_each(|t| count[t.0 as usize].1 += 1);
    }
    count
}

/// Finds how large each index can be from how it was worked out.
fn ranges(f: &mut Function, count: &[(u32, u32)]) {
    let mut most: Vec<i64> = f.temps.iter().map(|t| (1i64 << t.width.bits()) - 1).collect();
    let once = |t: Temp| count[t.0 as usize].0 == 1 && !f.temps[t.0 as usize].kept;
    for _ in 0..4 {
        for ins in f.blocks.iter().flat_map(|b| &b.ins) {
            let of = |v: Value| match v {
                Value::Temp(t) => most[t.0 as usize],
                Value::Const(n) if n >= 0 => n,
                _ => i64::MAX >> 8,
            };
            let (dst, n) = match &ins.op {
                Op::Bin { op: BinOp::And, dst, a, b, .. } => (*dst, of(*a).min(of(*b))),
                Op::Bin { op: BinOp::Shl, dst, a, b: Value::Const(k @ 0..=16), .. } => (*dst, of(*a) << k),
                Op::Bin { op: BinOp::Shr, signed: false, dst, a, b: Value::Const(k @ 0..=31), .. } => {
                    (*dst, of(*a) >> k)
                }
                Op::Bin { op: BinOp::Add, signed: false, dst, a, b, .. } => (*dst, of(*a) + of(*b)),
                Op::Copy { dst, a, .. } | Op::Widen { signed: false, dst, a, .. } => (*dst, of(*a)),
                _ => continue,
            };
            // reading a wide value as a narrow one doesn't make it larger than it was
            if once(dst) && n < most[dst.0 as usize] {
                most[dst.0 as usize] = n;
            }
        }
    }
    for p in f.blocks.iter_mut().flat_map(|b| &mut b.ins).flat_map(|i| i.op.places_mut()) {
        if let Some((t, w)) = p.index {
            p.most = p.most.min(most[t.0 as usize]).min((1 << w.bits()) - 1);
        }
    }
}

// --- reads and writes that move --------------------------------------------------------------------

/// An address known when the program is assembled.
fn direct(p: &Place) -> bool {
    p.index.is_none() && !matches!(p.base, Base::Pointer(_))
}

impl Prepared {
    fn is_folded(&self, v: Value) -> Option<Place> {
        self.inner(v).temp().and_then(|t| self.folded[t.0 as usize])
    }

    fn reads(&self, v: Value) -> bool {
        self.is_folded(v).is_some_and(|p| self.seen(&p))
    }

    fn sinks(&self, op: &Op) -> bool {
        op.defs().iter().any(|t| self.sunk[t.0 as usize].is_some())
    }

    /// True if an operation reads or writes what the program must be seen to.
    fn touches(&self, op: &Op) -> bool {
        matches!(op, Op::Call { .. } | Op::Asm { .. })
            || !matches!(op, Op::AddressOf { .. }) && op.places().iter().any(|p| self.seen(p))
            || op.values().iter().any(|v| self.reads(*v))
    }

    /// True if a comparison can read `t` from memory itself, each byte once and from the lowest up.
    fn compares(&self, op: BinOp, width: Width, signed: bool, a: Value, b: Value, t: Temp) -> bool {
        let plan = plan(op, width, signed, b);
        let first = a == Value::Temp(t);
        let other = if first { b } else { a };
        if self.wide(width) {
            let equal = matches!(plan.op, BinOp::Eq | BinOp::Ne);
            let known = plan.number == Some(0);
            return !self.reads(other) && !(signed && known) && if equal { first && known } else { true };
        }
        // the two are read in the order they were in
        !self.reads(other) || first != plan.swap
    }

    /// True if the operation can read the operand `t` from memory itself, and the order of things stays.
    /// It may change sides for that.
    fn takes(&self, op: &mut Op, t: Temp, from: &Place) -> bool {
        let t = Value::Temp(t);
        match op {
            Op::Bin { op, width, signed, a, b, dst } => {
                if a == b {
                    return false;
                }
                let first = *a == t;
                if op.compares() {
                    return self.compares(*op, *width, *signed, *a, *b, t.temp().unwrap());
                }
                let other = if first { *b } else { *a };
                if self.reads(other) && !first {
                    // this one is read before the other
                    let turns = matches!(op, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or | BinOp::Xor);
                    if !turns {
                        return false;
                    }
                    if self.wide(*width) && *op != BinOp::Mul {
                        return false;
                    }
                    std::mem::swap(a, b);
                    return true;
                }
                let wide = self.wide(*width);
                // the result must not go over what is still to be read
                if wide && from.temps().any(|x| x == *dst) {
                    return false;
                }
                match op {
                    BinOp::Shl | BinOp::Shr => !wide && !self.reads(other),
                    BinOp::Mul | BinOp::Div | BinOp::Rem => true,
                    _ => !wide || !self.reads(other),
                }
            }
            Op::MulWide { a, b, .. } => a != b && (*a == t || !self.reads(*a)),
            Op::Neg { width, dst, .. } | Op::Not { width, dst, .. } | Op::Copy { width, dst, .. } => {
                !self.wide(*width) || from.temps().all(|x| x != *dst)
            }
            Op::Widen { dst, .. } => from.temps().all(|x| x != *dst),
            Op::Store { width, to, .. } => match width.bytes() / self.unit {
                0 | 1 => true,
                2 => direct(to) && direct(from),
                _ => false,
            },
            _ => false,
        }
    }

    fn ends_with(&self, end: &End, t: Temp, from: &Place) -> bool {
        match end {
            End::Branch { cond: c, .. } => c.a != c.b && self.compares(c.op, c.width, c.signed, c.a, c.b, t),
            End::Return(Some((_, w))) => w.bytes() != 2 * self.unit || direct(from),
            _ => false,
        }
    }
}

/// Moves reads into the operations that use their value, where nothing in between can tell.
fn fold(p: &mut Prepared, block: usize, count: &[(u32, u32)]) {
    let mut gone = vec![false; p.f.blocks[block].ins.len()];
    for i in (0..gone.len()).rev() {
        let (width, dst, from) = match &p.f.blocks[block].ins[i].op {
            Op::Load { width, dst, from } => (*width, *dst, *from),
            _ => continue,
        };
        if count[dst.0 as usize] != (1, 1) || p.f.temps[dst.0 as usize].kept {
            continue;
        }
        let seen = p.seen(&from);
        let data = matches!(from.base, Base::Symbol(Symbol::Data(_)));
        let used = |op: &Op| op.uses().contains(&dst);
        let mut at = i + 1;
        let mut fine = true;
        while at < gone.len() && !used(&p.f.blocks[block].ins[at].op) {
            let op = &p.f.blocks[block].ins[at].op;
            let writes = matches!(op, Op::Store { .. } | Op::CopyMemory { .. } | Op::Call { .. } | Op::Asm { .. });
            if !gone[at] && (seen && p.touches(op) || writes && !data) {
                fine = false;
            }
            fine &= op.defs().iter().all(|t| !from.temps().any(|x| x == *t));
            at += 1;
        }
        if !fine {
            continue;
        }
        let taken = if at < gone.len() {
            let mut op = p.f.blocks[block].ins[at].op.clone();
            let width_fits = op.values_mut().iter().any(|(v, w)| **v == Value::Temp(dst) && *w == width);
            let inside = op.places().iter().any(|x| x.temps().any(|t| t == dst));
            let taken = width_fits && !inside && p.takes(&mut op, dst, &from);
            if taken {
                p.f.blocks[block].ins[at].op = op;
            }
            taken
        } else {
            let end = &mut p.f.blocks[block].end;
            let width_fits = end.values_mut().iter().any(|(v, w)| **v == Value::Temp(dst) && *w == width);
            let end = p.f.blocks[block].end;
            width_fits && p.ends_with(&end, dst, &from)
        };
        if taken {
            p.folded[dst.0 as usize] = Some(from);
            gone[i] = true;
        }
    }
    let mut gone = gone.into_iter();
    p.f.blocks[block].ins.retain(|_| !gone.next().unwrap());
}

/// Uses a byte as an index itself, and not a copy with zeros above it, where the byte stays anyway.
fn indexes(f: &mut Function, before: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    for b in &mut f.blocks {
        for i in 0..b.ins.len() {
            let Op::Widen { from: Width::B1, to: Width::B2, signed: false, dst, a: Value::Temp(a) } = b.ins[i].op
            else {
                continue;
            };
            let (defs, uses) = before[dst.0 as usize];
            if defs != 1 || before[a.0 as usize].1 < 2 || f.temps[dst.0 as usize].kept {
                continue;
            }
            // as long as the byte is the same
            let end = b.ins[i + 1..].iter().position(|x| x.op.defs().contains(&a)).map_or(b.ins.len(), |n| i + n + 2);
            let mut list: Vec<Op> = b.ins[i + 1..end].iter().map(|x| x.op.clone()).collect();
            let places = list.iter_mut().flat_map(|op| op.places_mut());
            let indexes = places.filter_map(|p| p.index.as_mut()).filter(|x| x.0 == dst);
            if indexes.map(|x| *x = (a, Width::B1)).count() as u32 == uses {
                b.ins[i + 1..end].iter_mut().zip(list).for_each(|(x, op)| x.op = op);
                b.ins[i].op = Op::Fresh { dst };
            }
        }
        b.ins.retain(|i| !matches!(i.op, Op::Fresh { dst } if f.temps[dst.0 as usize].local.is_none()));
    }
    count(f)
}

/// Lets sums and comparisons read a value without a sign as it was before it got zeros above it.
fn narrow(p: &mut Prepared, block: usize, count: &[(u32, u32)]) {
    let mut i = 0;
    while i < p.f.blocks[block].ins.len() {
        i += 1;
        let list = &p.f.blocks[block].ins;
        let Op::Widen { from, to, signed: false, dst, a } = &list[i - 1].op else { continue };
        let (from, to, dst, a) = (*from, *to, *dst, *a);
        // a part of what one instruction works on has no zeros of its own
        if from.bytes() < p.unit
            || count[dst.0 as usize] != (1, 1)
            || p.f.temps[dst.0 as usize].kept
            || a.temp().is_none()
        {
            continue;
        }
        let place = p.is_folded(a);
        let mut read = Vec::new();
        p.read_for(a.temp().unwrap(), &mut read);
        let seen = p.reads(a);
        let Some(at) = (i..list.len()).find(|at| list[*at].op.uses().contains(&dst)) else { continue };
        let quiet = list[i..at].iter().all(|ins| {
            let writes = matches!(ins.op, Op::Store { .. } | Op::CopyMemory { .. } | Op::Call { .. } | Op::Asm { .. })
                || p.sinks(&ins.op);
            let same = !ins.op.defs().iter().any(|t| read.contains(t));
            same && !(seen && p.touches(&ins.op)) && !(place.is_some() && writes)
        });
        let mut op = list[at].op.clone();
        let fits = match &mut op {
            Op::Bin { op, width, a, b, .. } => {
                let of = Value::Temp(dst);
                let other = if *a == of { *b } else { *a };
                let sums = matches!(op, BinOp::Add | BinOp::And | BinOp::Or | BinOp::Xor);
                let known = matches!(other, Value::Const(_));
                let good = *width == to && a != b && (sums || *op == BinOp::Sub || op.compares() && !known);
                if good && sums && *a == of && !p.reads(other) {
                    std::mem::swap(a, b);
                }
                good
            }
            _ => false,
        };
        let fits = fits && place.is_none_or(|place| p.takes(&mut op, dst, &place));
        if quiet && fits {
            p.f.blocks[block].ins[at].op = op;
            p.narrow[dst.0 as usize] = Some((a, from));
            i -= 1;
            p.f.blocks[block].ins.remove(i);
        }
    }
}

/// Leads results straight to the memory they are stored in next.
fn sink(p: &mut Prepared, block: usize, count: &[(u32, u32)]) {
    let mut i = 0;
    while i + 1 < p.f.blocks[block].ins.len() {
        i += 1;
        let list = &p.f.blocks[block].ins;
        let Op::Store { width, to, a: Value::Temp(t) } = &list[i].op else { continue };
        let (width, to, t) = (*width, *to, *t);
        let op = &list[i - 1].op;
        let once = count[t.0 as usize] == (1, 1) && !p.f.temps[t.0 as usize].kept;
        if op.dst() != Some(t) || !once || p.folded[t.0 as usize].is_some() {
            continue;
        }
        let wide = p.wide(width);
        let wide_read = op.values().iter().any(|v| p.reads(*v) && wide);
        let fits = match op {
            Op::Bin { op, .. } if op.compares() => !wide,
            Op::Bin { op, width: w, a, b, .. } => {
                *w == width
                    && match op {
                        BinOp::Shl | BinOp::Shr if wide => false,
                        // a variable of the compiler's placing can change a byte at a time
                        BinOp::Add | BinOp::Sub | BinOp::And | BinOp::Or | BinOp::Xor if wide_read => {
                            let same = p.is_folded(*a) == Some(to);
                            (same || p.is_folded(*b) == Some(to)) && own(&to)
                        }
                        _ => true,
                    }
            }
            Op::MulWide { .. } => width == Width::B4,
            Op::Neg { width: w, .. } | Op::Not { width: w, .. } => *w == width && !wide_read,
            Op::Widen { to: w, a, .. } => *w == width && !p.reads(*a),
            _ => false,
        };
        if fits {
            p.sunk[t.0 as usize] = Some(to);
            p.f.blocks[block].ins.remove(i);
        }
    }
}

/// True for memory of the compiler's placing, where a value can be changed in place.
pub fn own(place: &Place) -> bool {
    matches!(place.base, Base::Symbol(Symbol::Var(_)) | Base::Slot(_))
}

// --- values that share a place ---------------------------------------------------------------------

/// Every place, with those that moved into an operation.
fn all_places(p: &Prepared) -> Vec<Place> {
    let own = p.f.blocks.iter().flat_map(|b| &b.ins).flat_map(|i| i.op.places());
    own.chain(p.folded.iter().chain(&p.sunk).flatten().copied()).collect()
}

/// Gives values that are copies or changed forms of one another the same number, where both are never
/// needed at once.
fn share(p: &mut Prepared) {
    let n = p.f.temps.len();
    let mut apart = vec![Set::new(n); n];
    let mut keep_apart = |a: usize, b: usize| {
        if a != b {
            apart[a].add(b);
            apart[b].add(a);
        }
    };
    let after = p.needed_after();
    for (b, mut live) in p.f.blocks.iter().zip(after) {
        p.end_uses(&b.end).iter().for_each(|t| live.add(t.0 as usize));
        for ins in b.ins.iter().rev() {
            let defs = p.defs(&ins.op);
            for d in &defs {
                let same = if let Op::Copy { a: Value::Temp(a), .. } = &ins.op { Some(a.0 as usize) } else { None };
                live.iter().filter(|l| Some(*l) != same).for_each(|l| keep_apart(d.0 as usize, l));
            }
            // a wide value must not go over the address it is read from
            if let Op::Load { width, dst, from } = &ins.op {
                if p.wide(*width) {
                    from.temps().for_each(|t| keep_apart(dst.0 as usize, t.0 as usize));
                }
            }
            if let [d] = defs[..] {
                for from in ins.op.values().iter().filter_map(|v| p.is_folded(*v)) {
                    from.temps().for_each(|t| keep_apart(d.0 as usize, t.0 as usize));
                }
            }
            p.step_back(&mut live, &ins.op);
        }
        if std::ptr::eq(b, &p.f.blocks[0]) {
            let start: Vec<usize> = live.iter().chain(p.f.params.iter().map(|t| t.0 as usize)).collect();
            for t in &p.f.params {
                start.iter().for_each(|l| keep_apart(t.0 as usize, *l));
            }
        }
    }
    let mut now: Vec<usize> = (0..n).collect();
    fn find(now: &[usize], mut t: usize) -> usize {
        while now[t] != t {
            t = now[t];
        }
        t
    }
    let mut pairs: Vec<(u32, usize, usize)> = Vec::new();
    for b in &p.f.blocks {
        for ins in &b.ins {
            let (dst, a) = match &ins.op {
                Op::Bin { op, dst, a: Value::Temp(a), .. } if !op.compares() => (dst, a),
                Op::Copy { dst, a: Value::Temp(a), .. }
                | Op::Neg { dst, a: Value::Temp(a), .. }
                | Op::Not { dst, a: Value::Temp(a), .. }
                | Op::Widen { dst, a: Value::Temp(a), .. } => (dst, a),
                _ => continue,
            };
            pairs.push((b.depth, dst.0 as usize, a.0 as usize));
        }
    }
    pairs.sort_by_key(|x| std::cmp::Reverse(x.0));
    let alone = |p: &Prepared, t: usize| {
        p.f.temps[t].kept
            || p.pins[t].is_some()
            || p.folded[t].is_some()
            || p.narrow[t].is_some()
            || p.sunk[t].is_some()
    };
    // where a pointer's width says what it is, it keeps that, and so does a value that leaves room above it
    let mut pointers = vec![false; n];
    for place in all_places(p).iter().filter(|_| p.unit > 1) {
        if let Base::Pointer(t) = place.base {
            pointers[t.0 as usize] = true;
        }
    }
    for (_, a, b) in pairs {
        if alone(p, a) || alone(p, b) {
            continue;
        }
        let (a, b) = (find(&now, a), find(&now, b));
        let widths = [a, b].map(|t| p.f.temps[t].width);
        let part = widths.iter().any(|w| w.bytes() < p.unit);
        let differ = widths[0] != widths[1] && (pointers[a] || pointers[b] || part);
        if a == b || apart[a].has(b) || differ {
            continue;
        }
        now[b] = a;
        pointers[a] |= pointers[b];
        let other = apart[b].clone();
        for t in other.iter() {
            apart[t].add(a);
            apart[a].add(t);
        }
        let (w, address, local) = (p.f.temps[b].width, p.f.temps[b].address, p.f.temps[b].local);
        let t = &mut p.f.temps[a];
        t.width = t.width.max(w);
        t.address |= address;
        t.local = t.local.or(local);
        p.zero_page[a] |= p.zero_page[b];
    }
    let to = |t: &mut Temp| *t = Temp(find(&now, t.0 as usize) as u32);
    let place = |x: &mut Place| {
        if let Base::Pointer(t) = &mut x.base {
            to(t);
        }
        if let Some((t, _)) = &mut x.index {
            to(t);
        }
    };
    p.folded.iter_mut().flatten().for_each(place);
    p.sunk.iter_mut().flatten().for_each(place);
    p.narrow.iter_mut().flatten().for_each(|n| {
        if let Value::Temp(t) = &mut n.0 {
            to(t);
        }
    });
    p.f.params.iter_mut().for_each(to);
    for b in &mut p.f.blocks {
        for ins in &mut b.ins {
            for (v, _) in ins.op.values_mut() {
                if let Value::Temp(t) = v {
                    to(t);
                }
            }
            ins.op.places_mut().into_iter().for_each(place);
            match &mut ins.op {
                Op::Bin { dst, .. }
                | Op::MulWide { dst, .. }
                | Op::Neg { dst, .. }
                | Op::Not { dst, .. }
                | Op::Widen { dst, .. }
                | Op::Copy { dst, .. }
                | Op::Fresh { dst }
                | Op::AddressOf { dst, .. }
                | Op::Load { dst, .. }
                | Op::Call { dst: Some(dst), .. } => to(dst),
                Op::Asm { locals, .. } => locals.iter_mut().for_each(|l| to(&mut l.1)),
                Op::Store { .. } | Op::CopyMemory { .. } | Op::Call { dst: None, .. } => {}
            }
        }
        for (v, _) in b.end.values_mut() {
            if let Value::Temp(t) = v {
                to(t);
            }
        }
        b.ins.retain(|i| !matches!(&i.op, Op::Copy { dst, a, .. } if *a == Value::Temp(*dst)));
    }
}
