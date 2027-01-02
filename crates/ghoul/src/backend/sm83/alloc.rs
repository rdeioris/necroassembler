//! Where a function's values live: in B, C, D and E, one or two of them each, or in memory. A and HL are what
//! the code works with, and hold nothing for long.

use super::ins::*;
use super::runtime::Routine;
use super::select::Context;
use crate::ast::BinOp;

use crate::ir::{Base, Function, Op, Temp, Value, Width};
use crate::opt::Set;
use necroassembler::{Diagnostic, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loc {
    /// Nothing ever reads it.
    None,
    R(R),
    Pair(Pair),
    Memory,
}

impl Loc {
    pub fn bits(self) -> u16 {
        match self {
            Loc::R(r) => r.bit(),
            Loc::Pair(p) => p.bits(),
            _ => 0,
        }
    }

    pub fn parse(pin: &str) -> Loc {
        match pin {
            "b" => Loc::R(R::B),
            "c" => Loc::R(R::C),
            "d" => Loc::R(R::D),
            "e" => Loc::R(R::E),
            "bc" => Loc::Pair(Pair::BC),
            _ => Loc::Pair(Pair::DE),
        }
    }
}

/// What is needed after each operation of a function, by block.
pub fn needed(f: &Function) -> Vec<Vec<Set>> {
    let n = f.temps.len();
    let mut before = vec![Set::new(n); f.blocks.len()];
    let mut all: Vec<Vec<Set>> = f.blocks.iter().map(|_| Vec::new()).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (i, b) in f.blocks.iter().enumerate().rev() {
            let mut live = Set::new(n);
            b.end.next().for_each(|next| {
                live.join(&before[next]);
            });
            b.end.uses().for_each(|t| live.add(t.0 as usize));
            let mut list = Vec::with_capacity(b.ins.len());
            for ins in b.ins.iter().rev() {
                list.push(live.clone());
                step_back(&mut live, &ins.op);
            }
            list.reverse();
            all[i] = list;
            changed |= before[i].join(&live);
        }
    }
    all
}

pub fn step_back(live: &mut Set, op: &Op) {
    op.defs().iter().for_each(|t| live.remove(t.0 as usize));
    op.uses().iter().for_each(|t| live.add(t.0 as usize));
}

/// The routine that an operation runs, if its CPU has nothing for it.
pub fn routine(op: &Op) -> Option<Routine> {
    let Op::Bin { op, width, signed, b, .. } = op else {
        return match op {
            Op::MulWide { signed: true, .. } => Some(Routine::MultiplyWideSigned),
            Op::MulWide { .. } => Some(Routine::MultiplyWide),
            _ => None,
        };
    };
    let known = matches!(b, Value::Const(_));
    Some(match (op, width, signed) {
        (BinOp::Mul, Width::B1, _) if !known => Routine::Multiply8,
        (BinOp::Mul, Width::B2, _) if !known => Routine::Multiply16,
        (BinOp::Mul, Width::B4, _) => Routine::Multiply32,
        (BinOp::Div | BinOp::Rem, Width::B1, false) => Routine::DivideU8,
        (BinOp::Div | BinOp::Rem, Width::B1, true) => Routine::DivideI8,
        (BinOp::Div | BinOp::Rem, Width::B2, false) => Routine::DivideU16,
        (BinOp::Div | BinOp::Rem, Width::B2, true) => Routine::DivideI16,
        (BinOp::Div | BinOp::Rem, Width::B4, false) => Routine::DivideU32,
        (BinOp::Div | BinOp::Rem, Width::B4, true) => Routine::DivideI32,
        (BinOp::Shl, Width::B1, _) if !known => Routine::Left8,
        (BinOp::Shl, Width::B2, _) if !known => Routine::Left16,
        (BinOp::Shl, Width::B4, _) if !known => Routine::Left32,
        (BinOp::Shr, Width::B1, false) if !known => Routine::Right8,
        (BinOp::Shr, Width::B2, false) if !known => Routine::Right16,
        (BinOp::Shr, Width::B4, false) if !known => Routine::Right32,
        (BinOp::Shr, Width::B1, true) if !known => Routine::RightSigned8,
        (BinOp::Shr, Width::B2, true) if !known => Routine::RightSigned16,
        (BinOp::Shr, Width::B4, true) if !known => Routine::RightSigned32,
        _ => return None,
    })
}

/// Copies of this many bytes or fewer are written out.
pub const SHORT: u32 = 6;

/// Which of B to E an operation changes on its way, besides what it gives.
pub fn disturbs(cx: &Context, op: &Op) -> u16 {
    if let Some(r) = routine(op) {
        return r.changes() | takes(r);
    }
    match op {
        // the value itself has to stay while HL doubles
        Op::Bin { op: BinOp::Mul, width: Width::B2, a, b: Value::Const(n), .. } => {
            let n = *n as u16;
            let there = matches!(a, Value::Const(_)) || n.count_ones() < 2;
            if there {
                0
            } else {
                Pair::DE.bits()
            }
        }
        Op::CopyMemory { len, .. } if *len > SHORT => VALUES,
        Op::CopyMemory { .. } => Pair::DE.bits(),
        Op::Call { func, .. } => cx.changes[*func] | cx.signature(*func).params.iter().fold(0, |m, l| m | l.bits()),
        Op::Asm { .. } => VALUES,
        _ => 0,
    }
}

/// Which of B to E a routine takes its values in.
fn takes(r: Routine) -> u16 {
    match r {
        Routine::Multiply16 | Routine::MultiplyWide | Routine::MultiplyWideSigned => VALUES,
        Routine::DivideU16 | Routine::DivideI16 => Pair::DE.bits(),
        _ => 0,
    }
}

/// True if what lives across an operation can be put on the stack around it.
fn can_save(cx: &Context, op: &Op) -> bool {
    match op {
        Op::Asm { .. } => false,
        Op::Call { func, .. } => cx.signature(*func).ret.bits() == 0,
        _ => true,
    }
}

const SINGLE: [R; 4] = [R::C, R::B, R::E, R::D];
const DOUBLE: [Pair; 2] = [Pair::DE, Pair::BC];

pub fn allocate(cx: &Context, f: &Function, after: &[Vec<Set>]) -> Result<Vec<Loc>, Diagnostic> {
    let n = f.temps.len();
    let locals = &cx.p.funcs[f.func].locals;
    let pins: Vec<Option<Loc>> =
        f.temps.iter().map(|t| t.local.and_then(|l| locals[l].pin.as_deref()).map(Loc::parse)).collect();
    let mut apart = vec![Set::new(n); n];
    let mut meet = |a: usize, b: usize| {
        if a != b {
            apart[a].add(b);
            apart[b].add(a);
        }
    };
    let mut gain = vec![0f64; n];
    let mut used = vec![false; n];
    // registers a value can't have
    let mut never = vec![0u16; n];
    // what it costs to have it in each pair, BC and DE
    let mut saving = vec![[0f64; 2]; n];
    let mut likes: Vec<Vec<(f64, Result<u16, usize>)>> = vec![Vec::new(); n];
    for (i, b) in f.blocks.iter().enumerate() {
        let weight = 8f64.powi(b.depth.min(8) as i32);
        for (k, ins) in b.ins.iter().enumerate() {
            let live = &after[i][k];
            let (defs, uses) = (ins.op.defs(), ins.op.uses());
            let same = match &ins.op {
                Op::Copy { a: Value::Temp(a), .. } => Some(a.0 as usize),
                _ => None,
            };
            for d in &defs {
                live.iter().filter(|l| Some(*l) != same).for_each(|l| meet(d.0 as usize, l));
                defs.iter().for_each(|e| meet(d.0 as usize, e.0 as usize));
            }
            uses.iter().for_each(|t| used[t.0 as usize] = true);
            // a value that only goes from one operation to the next stays in A or HL most of the time
            let next_only = |t: Temp| {
                let t = t.0 as usize;
                let goes_on = |k: usize| after[i].get(k).is_some_and(|l: &Set| l.has(t));
                let next_uses = match b.ins.get(k + 1) {
                    Some(next) => next.op.uses().iter().any(|u| u.0 as usize == t),
                    None => b.end.uses().any(|u| u.0 as usize == t),
                };
                let redefined = b.ins.get(k + 1).is_some_and(|x| x.op.defs().iter().any(|u| u.0 as usize == t));
                next_uses
                    && (redefined || if k + 1 < b.ins.len() { !goes_on(k + 1) } else { !goes_out(f, after, i, t) })
            };
            let by = |t: Temp| if f.temps[t.0 as usize].width == Width::B1 { 2.0 } else { 6.0 };
            for d in &defs {
                let part = if next_only(*d) { 0.2 } else { 1.0 };
                gain[d.0 as usize] += weight * by(*d) * part;
            }
            for u in &uses {
                let fresh = k > 0 && b.ins[k - 1].op.defs().contains(u) && !live.has(u.0 as usize);
                gain[u.0 as usize] += weight * by(*u) * if fresh { 0.2 } else { 1.0 };
            }
            let mask = disturbs(cx, &ins.op);
            if mask != 0 {
                let given = |t: usize| defs.iter().any(|d| d.0 as usize == t);
                let pinned = |t: usize| matches!(ins.op, Op::Asm { .. }) && pins[t].is_some();
                for t in live.iter().filter(|t| !given(*t) && !pinned(*t)) {
                    if can_save(cx, &ins.op) {
                        for (x, pair) in [Pair::BC, Pair::DE].into_iter().enumerate() {
                            if mask & pair.bits() != 0 {
                                saving[t][x] += 7.0 * weight;
                            }
                        }
                    } else {
                        never[t] |= VALUES;
                    }
                }
                // these work out addresses after they start to change registers
                if matches!(ins.op, Op::CopyMemory { .. }) {
                    uses.iter().for_each(|t| never[t.0 as usize] |= mask);
                }
            }
            match &ins.op {
                Op::Copy { dst, a: Value::Temp(a), .. } | Op::Widen { dst, a: Value::Temp(a), .. } => {
                    likes[dst.0 as usize].push((weight, Err(a.0 as usize)));
                    likes[a.0 as usize].push((weight, Err(dst.0 as usize)));
                }
                Op::Bin { dst, a: Value::Temp(a), .. } => {
                    likes[dst.0 as usize].push((weight * 0.5, Err(a.0 as usize)));
                    likes[a.0 as usize].push((weight * 0.5, Err(dst.0 as usize)));
                }
                Op::Call { func, args, .. } => {
                    for ((v, _), l) in args.iter().zip(&cx.signature(*func).params) {
                        if let (Value::Temp(t), true) = (v, l.bits() != 0) {
                            likes[t.0 as usize].push((weight, Ok(l.bits())));
                        }
                    }
                }
                _ => {}
            }
            // following a pointer in memory takes the most
            for p in ins.op.places() {
                if let Base::Pointer(t) = p.base {
                    gain[t.0 as usize] += 3.0 * weight;
                }
            }
        }
        b.end.uses().for_each(|t| {
            used[t.0 as usize] = true;
            gain[t.0 as usize] += weight * if f.temps[t.0 as usize].width == Width::B1 { 2.0 } else { 6.0 };
        });
    }
    // what it is passed is there together
    let mut start = needed_before(f, after, 0);
    f.params.iter().for_each(|t| start.add(t.0 as usize));
    for t in &f.params {
        start.iter().for_each(|l| meet(t.0 as usize, l));
    }
    let zero_page = |t: usize| f.temps[t].local.is_some_and(|l| locals[l].zero_page);
    let mut loc: Vec<Option<Loc>> = vec![None; n];
    for t in 0..n {
        let info = &f.temps[t];
        loc[t] = match pins[t] {
            Some(l) => Some(l),
            None if zero_page(t) || info.kept || info.width == Width::B4 => Some(Loc::Memory),
            None if !used[t] => Some(Loc::None),
            None => None,
        };
    }
    clash(cx, f, after, &pins)?;
    let mut list: Vec<usize> = (0..n).filter(|t| loc[*t].is_none()).collect();
    let density = |t: &usize| gain[*t] / (apart[*t].iter().count() as f64 + 4.0);
    list.sort_by(|a, b| density(b).total_cmp(&density(a)).then(a.cmp(b)));
    for t in list {
        let taken = apart[t].iter().filter_map(|o| loc[o]).fold(never[t], |m, l| m | l.bits());
        let wide = f.temps[t].width == Width::B2;
        let choices: Vec<Loc> = if wide { DOUBLE.map(Loc::Pair).to_vec() } else { SINGLE.map(Loc::R).to_vec() };
        let worth = |l: &Loc| {
            let mut score = gain[t] * if wide { 1.0 } else { 1.5 };
            for (i, pair) in [Pair::BC, Pair::DE].into_iter().enumerate() {
                if l.bits() & pair.bits() != 0 {
                    score -= saving[t][i];
                    // the other half of a pair in use leaves the other pair whole
                    let half = (pair.bits() & !l.bits()) & taken != 0;
                    score += if half { 0.5 } else { 0.0 };
                }
            }
            let liked = likes[t].iter().filter(|x| match x.1 {
                Ok(bits) => bits & l.bits() != 0,
                Err(o) => loc[o].is_some_and(|o| o.bits() & l.bits() != 0),
            });
            (score, score + liked.map(|x| x.0 * 4.0).sum::<f64>())
        };
        let best = choices.iter().filter(|l| l.bits() & taken == 0).map(|l| (worth(l), *l));
        let best = best.filter(|x| x.0 .0 > 0.0).max_by(|a, b| a.0 .1.total_cmp(&b.0 .1));
        loc[t] = Some(best.map_or(Loc::Memory, |x| x.1));
    }
    Ok(loc.into_iter().map(|l| l.unwrap()).collect())
}

/// True if a value is needed after a block.
fn goes_out(f: &Function, after: &[Vec<Set>], block: usize, t: usize) -> bool {
    f.blocks[block].end.next().any(|next| needed_before(f, after, next).has(t))
}

/// What is needed where a block starts.
pub fn needed_before(f: &Function, after: &[Vec<Set>], block: usize) -> Set {
    let mut way = vec![block];
    let mut live = Set::new(f.temps.len());
    // past blocks without operations, which only go on
    while let Some(b) = way.pop() {
        match f.blocks[b].ins.first() {
            Some(ins) => {
                let mut here = after[b][0].clone();
                step_back(&mut here, &ins.op);
                live.join(&here);
            }
            None => {
                f.blocks[b].end.uses().for_each(|t| live.add(t.0 as usize));
                let new: Vec<usize> = f.blocks[b].end.next().filter(|n| *n > b).collect();
                // one that goes back may need anything
                if new.len() < f.blocks[b].end.next().count() {
                    (0..f.temps.len()).for_each(|t| live.add(t));
                }
                way.extend(new);
            }
        }
    }
    live
}

/// Finds pinned values that need the same register at the same time, or whose register something else needs.
fn clash(cx: &Context, f: &Function, after: &[Vec<Set>], pins: &[Option<Loc>]) -> Result<(), Diagnostic> {
    if pins.iter().all(Option::is_none) {
        return Ok(());
    }
    let locals = &cx.p.funcs[f.func].locals;
    let local = |t: usize| {
        let l = &locals[f.temps[t].local.expect("only locals are pinned")];
        (&l.name, format!("{}:{}", cx.p.files[l.span.file as usize], l.span.line))
    };
    let name = |bits: u16| {
        let pair = [Pair::BC, Pair::DE].into_iter().find(|p| p.bits() == bits);
        let one = SINGLE.into_iter().find(|r| r.bit() & bits != 0).expect("a register");
        pair.map_or(one.text(), |p| p.text()).to_ascii_lowercase()
    };
    for (i, t) in f.params.iter().enumerate() {
        for o in &f.params[..i] {
            let (Some(x), Some(y)) = (pins[t.0 as usize], pins[o.0 as usize]) else { continue };
            if x.bits() & y.bits() != 0 {
                return Err(needs(cx.p.funcs[f.func].span, &name(x.bits() & y.bits()), local(o.0 as usize)));
            }
        }
    }
    for (i, b) in f.blocks.iter().enumerate() {
        for (k, ins) in b.ins.iter().enumerate() {
            let defs = ins.op.defs();
            let given = |t: usize| defs.iter().any(|d| d.0 as usize == t);
            let in_asm = matches!(ins.op, Op::Asm { .. });
            for t in after[i][k].iter().filter(|t| !given(*t)) {
                let Some(l) = pins[t] else { continue };
                for d in &defs {
                    let other = pins[d.0 as usize].filter(|o| o.bits() & l.bits() != 0);
                    if let Some(other) = other {
                        let ((a, at), (b, place)) = (local(d.0 as usize), local(t));
                        let message = format!(
                            "'{a}' (declared at {at}) and '{b}' (declared at {place}) are both in {}, and needed at \
                             the same time here",
                            name(other.bits() & l.bits())
                        );
                        return Err(Diagnostic::error(ins.span, message));
                    }
                }
                let mask = if in_asm { 0 } else { disturbs(cx, &ins.op) };
                if mask & l.bits() != 0 && !can_save(cx, &ins.op) {
                    return Err(needs(ins.span, &name(mask & l.bits()), local(t)));
                }
            }
            if matches!(ins.op, Op::CopyMemory { .. }) {
                let mask = disturbs(cx, &ins.op);
                for t in ins.op.uses() {
                    if let Some(l) = pins[t.0 as usize].filter(|l| l.bits() & mask != 0) {
                        return Err(needs(ins.span, &name(mask & l.bits()), local(t.0 as usize)));
                    }
                }
            }
        }
    }
    Ok(())
}

fn needs(span: Span, register: &str, (name, place): (&String, String)) -> Diagnostic {
    Diagnostic::error(span, format!("this needs {register}, which holds '{name}' (declared at {place})"))
}

/// How a function is called: where its parameters and its result are.
#[derive(Clone, Debug, Default)]
pub struct Signature {
    /// With the value in the function that each one is.
    pub params: Vec<Loc>,
    pub temps: Vec<Temp>,
    /// The register of a pinned result.
    pub ret: Ret,
    pub width: Option<Width>,
}

/// A result is in A, HL or memory by its width, or where the program pins it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ret(pub Option<Loc>);

impl Ret {
    pub fn bits(self) -> u16 {
        self.0.map_or(0, Loc::bits)
    }
}
