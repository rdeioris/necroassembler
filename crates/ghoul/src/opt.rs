//! Makes three-address code shorter: works out what is known at compile time, passes values on, and
//! drops what nothing uses. It touches no read or write of memory that the source asks for.

use crate::ast::BinOp;
use crate::check::fold;
use crate::hir::Program;
use crate::ir::*;
use std::collections::HashMap;

pub fn optimise(f: &mut Function, p: &Program) {
    // each round can uncover something for the next; a few are enough for any real function
    for _ in 0..12 {
        let mut o = Pass::new(f, p);
        o.blocks(f);
        let mut changed = o.changed;
        changed |= remove_unused(f);
        changed |= tidy(f);
        if !changed {
            break;
        }
    }
}

// --- values ----------------------------------------------------------------------------------------

/// What is known of the temporaries at one point.
#[derive(Clone, Default)]
struct Known {
    /// The same value, held elsewhere or known.
    same: HashMap<Temp, Value>,
    /// Temporaries that hold the address of a place.
    places: HashMap<Temp, Place>,
    /// Operations whose result is in a temporary. Their own `dst` is not looked at.
    made: Vec<(Op, Temp)>,
}

impl Known {
    /// Forgets what depends on a temporary that changes.
    fn forget(&mut self, t: Temp) {
        self.same.remove(&t);
        self.same.retain(|_, v| *v != Value::Temp(t));
        self.places.remove(&t);
        self.places.retain(|_, p| p.temps().all(|x| x != t));
        self.made.retain(|(op, dst)| *dst != t && !op.uses().contains(&t));
    }
}

struct Pass<'a> {
    p: &'a Program,
    pointer: Width,
    /// Of each temporary. On a CPU with banks, one of 32 bits that is an address has a bank.
    widths: Vec<Width>,
    /// True for temporaries given a value in one place only, which nothing else can change.
    once: Vec<bool>,
    /// Holds everywhere.
    global: Known,
    local: Known,
    changed: bool,
}

/// The operation without its result, to compare with others.
fn bare(op: &Op) -> Op {
    let mut op = op.clone();
    match &mut op {
        Op::Bin { dst, .. }
        | Op::MulWide { dst, .. }
        | Op::Neg { dst, .. }
        | Op::Not { dst, .. }
        | Op::Widen { dst, .. }
        | Op::AddressOf { dst, .. } => *dst = Temp(u32::MAX),
        _ => {}
    }
    op
}

/// True for operations that only work out a value.
fn is_pure(op: &Op) -> bool {
    matches!(
        op,
        Op::Bin { .. }
            | Op::MulWide { .. }
            | Op::Neg { .. }
            | Op::Not { .. }
            | Op::Widen { .. }
            | Op::Copy { .. }
            | Op::AddressOf { .. }
    )
}

fn unsigned(n: i64, w: Width) -> i64 {
    fold::wrap(n, w.bytes(), false)
}

fn power_of_two(n: i64) -> Option<i64> {
    (n > 0 && n.count_ones() == 1).then(|| n.trailing_zeros() as i64)
}

/// The comparison with its sides swapped.
fn flipped(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Gt => BinOp::Lt,
        BinOp::Le => BinOp::Ge,
        BinOp::Ge => BinOp::Le,
        op => op,
    }
}

pub fn opposite(op: BinOp) -> BinOp {
    match op {
        BinOp::Eq => BinOp::Ne,
        BinOp::Ne => BinOp::Eq,
        BinOp::Lt => BinOp::Ge,
        BinOp::Ge => BinOp::Lt,
        BinOp::Gt => BinOp::Le,
        BinOp::Le => BinOp::Gt,
        op => op,
    }
}

/// Works out an operation on two numbers, if it is defined.
fn compute(op: BinOp, a: i64, b: i64, width: Width, signed: bool) -> Option<i64> {
    let (a, b) = (fold::wrap(a, width.bytes(), signed), fold::wrap(b, width.bytes(), signed));
    match op {
        BinOp::Div | BinOp::Rem if b == 0 => None,
        BinOp::Shl | BinOp::Shr if !(0..width.bits() as i64).contains(&b) => None,
        _ => Some(fold::wrap(fold::binary(op, a, b) as i64, width.bytes(), signed)),
    }
}

impl<'a> Pass<'a> {
    fn new(f: &Function, p: &'a Program) -> Pass<'a> {
        let mut count = vec![0; f.temps.len()];
        f.params.iter().for_each(|t| count[t.0 as usize] += 1);
        for ins in f.blocks.iter().flat_map(|b| &b.ins) {
            ins.op.defs().iter().for_each(|t| count[t.0 as usize] += 1);
        }
        let once: Vec<bool> = count.iter().zip(&f.temps).map(|(n, t)| *n == 1 && !t.kept).collect();
        let pointer = Width::of(p.target.cpu.pointer_size());
        let widths = f.temps.iter().map(|t| t.width).collect();
        let (global, local) = (Known::default(), Known::default());
        let mut pass = Pass { p, pointer, widths, once, global, local, changed: false };
        // the only value of a temporary reaches all its uses, as none comes before it
        let fixed = |t: Temp| pass.once[t.0 as usize];
        let mut global = Known::default();
        for ins in f.blocks.iter().flat_map(|b| &b.ins) {
            match &ins.op {
                Op::Copy { dst, a, .. } if fixed(*dst) && a.temp().is_none_or(fixed) => {
                    global.same.insert(*dst, *a);
                }
                Op::AddressOf { dst, place } if fixed(*dst) && place.index.is_none() && place.temps().all(fixed) => {
                    global.places.insert(*dst, *place);
                }
                _ => {}
            }
        }
        pass.global = global;
        pass
    }

    fn known(&self, t: Temp) -> Option<Value> {
        let v = self.local.same.get(&t).or_else(|| self.global.same.get(&t))?;
        Some(*v)
    }

    /// The operation that gave a temporary its value, if it would still give the same.
    fn maker(&self, t: Temp) -> Option<&Op> {
        self.local.made.iter().find(|m| m.1 == t).map(|m| &m.0)
    }

    fn value(&mut self, v: &mut Value, width: Width) {
        while let Some(new) = v.temp().and_then(|t| self.known(t)) {
            // part of an address is not known until the program is assembled
            if matches!(new, Value::Addr(..)) && width != self.pointer && !(self.far() && width == Width::B4) {
                break;
            }
            *v = new;
            self.changed = true;
        }
    }

    fn far(&self) -> bool {
        self.p.target.cpu.has_far()
    }

    fn width(&self, t: Temp) -> Width {
        self.widths[t.0 as usize]
    }

    /// The width of an address that goes in a temporary.
    fn address(&self, t: Temp) -> Width {
        if self.far() && self.width(t) == Width::B4 {
            Width::B4
        } else {
            self.pointer
        }
    }

    /// True if a place is the same with another base: with the same bank, or none.
    fn same_bank(&self, t: Temp, base: Base) -> bool {
        match base {
            _ if !self.far() => true,
            Base::Pointer(new) => self.width(new) == self.width(t),
            Base::Symbol(s) => self.width(t) == Width::B4 || !self.p.is_far(s),
            Base::Fixed | Base::Slot(_) => true,
        }
    }

    /// A known address and more, in the same bank if there are any.
    fn fixed(&self, at: i64, more: i64) -> i64 {
        if self.far() {
            at & 0xFF_0000 | (at + more) & 0xFFFF
        } else {
            unsigned(at + more, self.pointer)
        }
    }

    fn place(&mut self, p: &mut Place) {
        while let Base::Pointer(t) = p.base {
            let new = match self.known(t) {
                Some(v) => Place::at(v),
                None => match self.local.places.get(&t).or_else(|| self.global.places.get(&t)) {
                    Some(place) if place.index.is_none() => *place,
                    _ => break,
                },
            };
            if !self.same_bank(t, new.base) {
                break;
            }
            p.base = new.base;
            p.offset = match new.base {
                Base::Fixed => self.fixed(unsigned(new.offset, self.address(t)), p.offset),
                _ => p.offset + new.offset,
            };
            self.changed = true;
        }
        if p.base == Base::Fixed {
            p.offset = self.fixed(p.offset, 0);
        }
        while let Some((t, w)) = p.index {
            match self.known(t) {
                Some(Value::Temp(new)) => p.index = Some((new, w)),
                Some(Value::Const(n)) => {
                    p.index = None;
                    p.offset = match p.base {
                        Base::Fixed if self.far() => self.fixed(p.offset, unsigned(n, w)),
                        _ => p.offset + unsigned(n, w),
                    };
                }
                _ => break,
            }
            self.changed = true;
        }
    }

    fn blocks(&mut self, f: &mut Function) {
        for b in 0..f.blocks.len() {
            self.local = Known::default();
            let old = std::mem::take(&mut f.blocks[b].ins);
            let mut new: Vec<Ins> = Vec::with_capacity(old.len());
            for mut ins in old {
                for (v, w) in ins.op.values_mut() {
                    self.value(v, w);
                }
                for p in ins.op.places_mut() {
                    self.place(p);
                }
                let from = new.len();
                self.simplify(ins.op, &mut |op| new.push(Ins { op, span: ins.span }), f);
                for made in &mut new[from..] {
                    self.note(&mut made.op);
                }
            }
            f.blocks[b].ins = new;
            for (v, w) in f.blocks[b].end.values_mut() {
                self.value(v, w);
            }
            self.end(&mut f.blocks[b].end);
        }
    }

    /// Takes in what an operation does, or replaces it if its result is at hand.
    fn note(&mut self, op: &mut Op) {
        if is_pure(op) && !matches!(op, Op::Copy { .. }) {
            let key = bare(op);
            let dst = op.dst().unwrap();
            if let Some((_, t)) = self.local.made.iter().find(|m| m.0 == key) {
                if *t != dst {
                    let width = match op {
                        Op::Bin { op, .. } if op.compares() => Width::B1,
                        Op::Bin { width, .. } | Op::Neg { width, .. } | Op::Not { width, .. } => *width,
                        Op::Widen { to, .. } => *to,
                        Op::MulWide { .. } => Width::B4,
                        _ => self.address(dst),
                    };
                    *op = Op::Copy { width, dst, a: Value::Temp(*t) };
                    self.changed = true;
                }
            }
        }
        for t in op.defs() {
            self.local.forget(t);
        }
        match op {
            Op::Copy { dst, a, .. } if *a != Value::Temp(*dst) => {
                self.local.same.insert(*dst, *a);
            }
            _ if is_pure(op) && !op.uses().contains(&op.dst().unwrap()) => {
                let dst = op.dst().unwrap();
                if let Op::AddressOf { place, .. } = op {
                    self.local.places.insert(dst, *place);
                }
                if let Op::Bin {
                    op: o @ (BinOp::Add | BinOp::Sub), width, a: Value::Temp(a), b: Value::Const(n), ..
                } = op
                {
                    if *width == self.pointer && self.same_bank(dst, Base::Pointer(*a)) {
                        let n = fold::wrap(*n, width.bytes(), true);
                        let offset = if *o == BinOp::Add { n } else { -n };
                        self.local.places.insert(dst, Place::at(Value::Temp(*a)).plus(offset));
                    }
                }
                self.local.made.push((bare(op), dst));
            }
            _ => {}
        }
    }

    fn end(&mut self, end: &mut End) {
        let End::Branch { cond, yes, no } = end else { return };
        // a comparison kept as a bool and tested here
        while let (BinOp::Ne | BinOp::Eq, Value::Temp(t), Value::Const(0)) = (cond.op, cond.a, cond.b) {
            let Some(Op::Bin { op, width, signed, a, b, .. }) = self.maker(t) else { break };
            let new = match op {
                op if op.compares() => {
                    let op = if cond.op == BinOp::Eq { opposite(*op) } else { *op };
                    Cond { op, width: *width, signed: *signed, a: *a, b: *b }
                }
                // `!x`
                BinOp::Xor if *b == Value::Const(1) && self.is_bool(*a) => {
                    Cond { op: opposite(cond.op), a: *a, ..*cond }
                }
                _ => break,
            };
            *cond = new;
            self.changed = true;
        }
        if cond.a.temp().is_none() && cond.b.temp().is_some() {
            *cond = Cond { op: flipped(cond.op), a: cond.b, b: cond.a, ..*cond };
        }
        let (yes, no) = (*yes, *no);
        match self.compare(cond.op, cond.width, cond.signed, cond.a, cond.b) {
            Some(Ok(result)) => {
                *end = End::Jump(if result { yes } else { no });
                self.changed = true;
            }
            Some(Err(op)) => {
                cond.op = op;
                cond.b = Value::Const(0);
                self.changed = true;
            }
            None => {}
        }
    }

    /// True if a value is known to be 0 or 1.
    fn is_bool(&self, v: Value) -> bool {
        match v.temp().and_then(|t| self.maker(t)) {
            Some(Op::Bin { op, a, b, .. }) => {
                op.compares() || *op == BinOp::Xor && *b == Value::Const(1) && self.is_bool(*a)
            }
            _ => false,
        }
    }

    /// The result of a comparison if it is known, or a comparison with 0 that gives the same.
    fn compare(&self, op: BinOp, w: Width, signed: bool, a: Value, b: Value) -> Option<Result<bool, BinOp>> {
        if let (Value::Const(a), Value::Const(b)) = (a, b) {
            return compute(op, a, b, w, signed).map(|n| Ok(n & 1 != 0));
        }
        if a == b {
            return Some(Ok(matches!(op, BinOp::Eq | BinOp::Le | BinOp::Ge)));
        }
        if let (false, Value::Const(n)) = (signed, b) {
            return match (op, unsigned(n, w)) {
                (BinOp::Lt, 0) => Some(Ok(false)),
                (BinOp::Ge, 0) => Some(Ok(true)),
                (BinOp::Gt, 0) | (BinOp::Ge, 1) => Some(Err(BinOp::Ne)),
                (BinOp::Le, 0) | (BinOp::Lt, 1) => Some(Err(BinOp::Eq)),
                _ => None,
            };
        }
        None
    }

    /// Writes an operation in the shortest way, through `out`.
    fn simplify(&mut self, op: Op, out: &mut dyn FnMut(Op), f: &mut Function) {
        match op {
            Op::Bin { op, width, signed, dst, a, b } => {
                let before = Op::Bin { op, width, signed, dst, a, b };
                let mut made = Vec::new();
                self.arithmetic(op, width, signed, dst, a, b, &mut |op| made.push(op), f);
                self.changed |= made.len() != 1 || made[0] != before;
                made.into_iter().for_each(out);
            }
            Op::Neg { width, dst, a: Value::Const(n) } => {
                self.changed = true;
                out(Op::Copy { width, dst, a: Value::Const(unsigned(-n, width)) });
            }
            Op::Not { width, dst, a: Value::Const(n) } => {
                self.changed = true;
                out(Op::Copy { width, dst, a: Value::Const(unsigned(!n, width)) });
            }
            Op::Widen { from, to, signed, dst, a: Value::Const(n) } => {
                self.changed = true;
                let n = unsigned(fold::wrap(n, from.bytes(), signed), to);
                out(Op::Copy { width: to, dst, a: Value::Const(n) });
            }
            Op::Widen { to: Width::B4, signed: false, dst, a: a @ Value::Addr(s, _), .. }
                if self.far() && !self.p.is_far(s) =>
            {
                self.changed = true;
                out(Op::Copy { width: Width::B4, dst, a });
            }
            // the bank stays when a far pointer moves, so it is no addition
            op @ Op::AddressOf { dst, place: Place { base: Base::Pointer(_), index: None, offset, .. } }
                if self.address(dst) != self.pointer && offset != 0 =>
            {
                out(op)
            }
            Op::AddressOf { dst, place } if place.index.is_none() && !matches!(place.base, Base::Slot(_)) => {
                self.changed = true;
                let width = self.address(dst);
                out(match place.base {
                    Base::Symbol(s) => Op::Copy { width, dst, a: Value::Addr(s, place.offset) },
                    Base::Fixed => Op::Copy { width, dst, a: Value::Const(place.offset) },
                    Base::Pointer(t) => {
                        let (a, b) = (Value::Temp(t), Value::Const(place.offset));
                        Op::Bin { op: BinOp::Add, width, signed: false, dst, a, b }
                    }
                    Base::Slot(_) => unreachable!(),
                });
            }
            op => out(op),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn arithmetic(
        &mut self,
        op: BinOp,
        width: Width,
        signed: bool,
        dst: Temp,
        a: Value,
        b: Value,
        out: &mut dyn FnMut(Op),
        f: &mut Function,
    ) {
        use BinOp::*;
        let copy = |a: Value| Op::Copy { width, dst, a };
        let bin = |op: BinOp, dst: Temp, a: Value, b: Value| Op::Bin { op, width, signed, dst, a, b };
        // the number on the right
        if a.temp().is_none() && b.temp().is_some() {
            if matches!(op, Add | Mul | And | Or | Xor) {
                return self.arithmetic(op, width, signed, dst, b, a, out, f);
            }
            if op.compares() {
                return self.arithmetic(flipped(op), width, signed, dst, b, a, out, f);
            }
        }
        if op.compares() {
            return out(match self.compare(op, width, signed, a, b) {
                Some(Ok(r)) => Op::Copy { width: Width::B1, dst, a: Value::Const(r as i64) },
                Some(Err(op)) => bin(op, dst, a, Value::Const(0)),
                None => bin(op, dst, a, b),
            });
        }
        if let (Value::Const(x), Value::Const(y)) = (a, b) {
            if let Some(n) = compute(op, x, y, width, signed) {
                return out(copy(Value::Const(unsigned(n, width))));
            }
        }
        if let (Value::Addr(s, o), Value::Const(n), Add | Sub) = (a, b, op) {
            if width == self.pointer || self.far() && width == Width::B4 {
                let n = fold::wrap(n, width.bytes(), true);
                return out(copy(Value::Addr(s, if op == Add { o + n } else { o - n })));
            }
        }
        if a == b {
            match op {
                Sub | Xor => return out(copy(Value::Const(0))),
                And | Or => return out(copy(a)),
                _ => {}
            }
        }
        if let (Mul, Width::B4) = (op, width) {
            if let Some(op) = self.wide(dst, a, b) {
                return out(op);
            }
        }
        let Value::Const(n) = b else { return out(bin(op, dst, a, b)) };
        let ones = unsigned(-1, width);
        let n = unsigned(n, width);
        match (op, n) {
            (Add | Sub | Or | Xor | Shl | Shr, 0) | (Mul | Div, 1) => return out(copy(a)),
            (Mul | And, 0) | (Rem, 1) => return out(copy(Value::Const(0))),
            (And, n) if n == ones => return out(copy(a)),
            (Or, n) if n == ones => return out(copy(Value::Const(ones))),
            (Xor, n) if n == ones => return out(Op::Not { width, dst, a }),
            (Mul, n) if n == ones => return out(Op::Neg { width, dst, a }),
            (Div, n) if n == ones && signed => return out(Op::Neg { width, dst, a }),
            (Rem, n) if n == ones && signed => return out(copy(Value::Const(0))),
            _ => {}
        }
        // two in a row
        if let (Add | Sub | And | Or | Xor, Some(Op::Bin { op: first, width: w, a: x, b: Value::Const(m), .. })) =
            (op, a.temp().and_then(|t| self.maker(t)))
        {
            let joined = match (*first, op) {
                _ if *w != width => None,
                (Add, Add) => Some((Add, m + n)),
                (Sub, Sub) => Some((Sub, m + n)),
                (Add, Sub) => Some((Add, m - n)),
                (Sub, Add) => Some((Add, n - m)),
                (And, And) => Some((And, m & n)),
                (Or, Or) => Some((Or, m | n)),
                (Xor, Xor) => Some((Xor, m ^ n)),
                _ => None,
            };
            if let Some((op, n)) = joined {
                return out(bin(op, dst, *x, Value::Const(unsigned(n, width))));
            }
        }
        let bits = width.bits() as i64;
        let mut temp = || Temp(self.temp(f, width).0);
        match (op, power_of_two(n)) {
            (Mul, Some(k)) => out(bin(Shl, dst, a, Value::Const(k))),
            (Div, Some(k)) if !signed => out(bin(Shr, dst, a, Value::Const(k))),
            (Rem, Some(_)) if !signed => out(bin(And, dst, a, Value::Const(n - 1))),
            // towards zero: a negative number needs 2^k - 1 more before the shift
            (Div | Rem, Some(k)) if signed && k < bits - 1 => {
                let (sign, more, sum) = (temp(), temp(), temp());
                out(bin(Shr, sign, a, Value::Const(bits - 1)));
                out(bin(And, more, Value::Temp(sign), Value::Const(n - 1)));
                out(bin(Add, sum, a, Value::Temp(more)));
                if op == Div {
                    out(bin(Shr, dst, Value::Temp(sum), Value::Const(k)));
                } else {
                    let whole = temp();
                    out(bin(And, whole, Value::Temp(sum), Value::Const(unsigned(-n, width))));
                    out(bin(Sub, dst, a, Value::Temp(whole)));
                }
            }
            (Mul, None) => {
                let steps = multiply_steps(n, width);
                if steps.is_empty() {
                    return out(bin(op, dst, a, b));
                }
                let mut so_far = a;
                for (i, (op, k)) in steps.iter().enumerate() {
                    let to = if i + 1 == steps.len() { dst } else { temp() };
                    out(bin(*op, to, so_far, if *op == Shl { Value::Const(*k) } else { a }));
                    so_far = Value::Temp(to);
                }
            }
            _ => out(bin(op, dst, a, b)),
        }
    }

    fn temp(&mut self, f: &mut Function, width: Width) -> Temp {
        self.once.push(false);
        self.widths.push(width);
        f.new_temp(width, false)
    }

    /// A 32-bit product whose sides both come from 16 bits.
    fn wide(&self, dst: Temp, a: Value, b: Value) -> Option<Op> {
        let half = |v: Value| match v.temp().and_then(|t| self.maker(t)) {
            Some(Op::Widen { from: Width::B2, to: Width::B4, signed, a, .. }) => Some((*signed, *a)),
            _ => None,
        };
        let (signed, x) = half(a)?;
        let y = match (half(b), b) {
            (Some((s, y)), _) if s == signed => y,
            (None, Value::Const(n)) => {
                let n = fold::wrap(n, 4, signed);
                let (low, high) = fold::range(2, signed);
                // a few shifts are quicker
                if !(low..=high).contains(&n) || power_of_two(n).is_some() || n == 0 {
                    return None;
                }
                Value::Const(n)
            }
            _ => return None,
        };
        Some(Op::MulWide { signed, dst, a: x, b: y })
    }
}

/// Multiplies by a constant with shifts, and additions or subtractions of the number itself: `x * 6` is
/// `(x << 1 + x) << 1`. Empty if it takes too many.
fn multiply_steps(n: i64, width: Width) -> Vec<(BinOp, i64)> {
    let low = n.trailing_zeros() as i64;
    let odd = n >> low;
    let mut steps = Vec::new();
    if (odd + 1).count_ones() == 1 && odd > 3 {
        // one less than a power of two
        steps.push((BinOp::Shl, (odd + 1).trailing_zeros() as i64));
        steps.push((BinOp::Sub, 0));
    } else {
        // the bits from the top down
        let mut at = 63 - odd.leading_zeros() as i64;
        while at > 0 {
            let next = (0..at).rev().find(|i| odd >> i & 1 == 1).unwrap();
            steps.push((BinOp::Shl, at - next));
            steps.push((BinOp::Add, 0));
            at = next;
        }
    }
    if low > 0 {
        steps.push((BinOp::Shl, low));
    }
    let most = if width == Width::B4 { 7 } else { 3 };
    if steps.len() > most {
        steps.clear();
    }
    steps
}

// --- what nothing uses -----------------------------------------------------------------------------

/// A set of temporaries.
#[derive(Clone, PartialEq, Debug)]
pub struct Set(Vec<u64>);

impl Set {
    pub fn new(len: usize) -> Set {
        Set(vec![0; len.div_ceil(64)])
    }

    pub fn has(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 == 1
    }

    pub fn add(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    pub fn remove(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }

    /// Adds all of another set. True if that changed this one.
    pub fn join(&mut self, other: &Set) -> bool {
        let mut changed = false;
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            changed |= *b & !*a != 0;
            *a |= b;
        }
        changed
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(i, &word)| {
            let mut word = word;
            std::iter::from_fn(move || {
                (word != 0).then(|| {
                    let bit = word.trailing_zeros() as usize;
                    word &= word - 1;
                    64 * i + bit
                })
            })
        })
    }
}

/// The temporaries needed at the end of each block.
pub fn needed_after(f: &Function) -> Vec<Set> {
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
            b.end.uses().for_each(|t| live.add(t.0 as usize));
            for ins in b.ins.iter().rev() {
                ins.op.defs().iter().for_each(|t| live.remove(t.0 as usize));
                ins.op.uses().iter().for_each(|t| live.add(t.0 as usize));
            }
            changed |= before[i].join(&live);
        }
    }
    after
}

fn remove_unused(f: &mut Function) -> bool {
    let after = needed_after(f);
    let mut changed = false;
    for (i, mut live) in after.into_iter().enumerate() {
        let mut ins = std::mem::take(&mut f.blocks[i].ins);
        f.blocks[i].end.uses().for_each(|t| live.add(t.0 as usize));
        let mut keep = vec![true; ins.len()];
        for (n, x) in ins.iter_mut().enumerate().rev() {
            if let Some(dst) = x.op.dst().filter(|t| !live.has(t.0 as usize)) {
                let unseen =
                    matches!(&x.op, Op::Load { from, .. } if !f.seen(from)) || matches!(x.op, Op::Fresh { .. });
                if is_pure(&x.op) || unseen {
                    keep[n] = false;
                    changed = true;
                    continue;
                }
                if let Op::Call { dst: d, .. } = &mut x.op {
                    debug_assert_eq!(*d, Some(dst));
                    *d = None;
                    changed = true;
                }
            }
            if matches!(&x.op, Op::Copy { dst, a, .. } if *a == Value::Temp(*dst)) {
                keep[n] = false;
                continue;
            }
            x.op.defs().iter().for_each(|t| live.remove(t.0 as usize));
            x.op.uses().iter().for_each(|t| live.add(t.0 as usize));
        }
        let mut keep = keep.into_iter();
        ins.retain(|_| keep.next().unwrap());
        f.blocks[i].ins = ins;
    }
    changed
}

// --- blocks ----------------------------------------------------------------------------------------

/// Leads jumps past empty blocks, joins blocks that follow each other, and drops those out of reach.
fn tidy(f: &mut Function) -> bool {
    let mut changed = false;
    let target = |f: &Function, mut b: usize| {
        for _ in 0..f.blocks.len() {
            match (&f.blocks[b].end, f.blocks[b].ins.is_empty()) {
                (End::Jump(to), true) if *to != b => b = *to,
                _ => break,
            }
        }
        b
    };
    for i in 0..f.blocks.len() {
        let mut end = f.blocks[i].end;
        match &mut end {
            End::Jump(to) => *to = target(f, *to),
            End::Branch { yes, no, .. } => {
                (*yes, *no) = (target(f, *yes), target(f, *no));
                if yes == no {
                    end = End::Jump(*yes);
                }
            }
            End::Return(_) => {}
        }
        changed |= end != f.blocks[i].end;
        f.blocks[i].end = end;
    }
    // how many ways lead to each block, from those within reach
    let mut ways = vec![0; f.blocks.len()];
    let mut todo = vec![0];
    ways[0] = 1;
    while let Some(b) = todo.pop() {
        for next in f.blocks[b].end.next() {
            ways[next] += 1;
            if ways[next] == 1 {
                todo.push(next);
            }
        }
    }
    for i in 0..f.blocks.len() {
        while let End::Jump(next) = f.blocks[i].end {
            if ways[i] == 0 || ways[next] != 1 || next == i || next == 0 {
                break;
            }
            let ins = std::mem::take(&mut f.blocks[next].ins);
            f.blocks[i].ins.extend(ins);
            (f.blocks[i].end, f.blocks[i].end_span) = (f.blocks[next].end, f.blocks[next].end_span);
            ways[next] = 0;
        }
    }
    if ways.contains(&0) {
        changed = true;
        let mut number = vec![usize::MAX; f.blocks.len()];
        let mut n = 0;
        for (i, w) in ways.iter().enumerate() {
            if *w > 0 {
                number[i] = n;
                n += 1;
            }
        }
        let mut w = ways.iter();
        f.blocks.retain(|_| *w.next().unwrap() > 0);
        for b in &mut f.blocks {
            match &mut b.end {
                End::Jump(to) => *to = number[*to],
                End::Branch { yes, no, .. } => (*yes, *no) = (number[*yes], number[*no]),
                End::Return(_) => {}
            }
        }
    }
    changed
}
