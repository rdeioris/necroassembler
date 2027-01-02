//! Makes a function's instructions fewer, by following what the registers hold and what is still needed. It
//! drops no read that the program asks for, and no write to anything but the compiler's own memory.

use super::ins::*;
use crate::backend::accumulator::live::{self, Units};
use crate::opt::Set;
use std::collections::BTreeMap;

/// A value that something is known to hold.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Src {
    Imm(Imm),
    Byte(Home, u32),
    /// What the instruction of this number gave when it last ran.
    Made(usize),
}

/// What is known at one point: the names of the value in each register, and of the one that the zero flag
/// tells of.
#[derive(Clone, Default, PartialEq)]
struct State {
    regs: [Vec<Src>; 8],
    zero: Vec<Src>,
    /// The bytes in memory that hold a known number.
    numbers: BTreeMap<(Home, u32), u8>,
}

const REGS: [R; 7] = [R::A, R::B, R::C, R::D, R::E, R::H, R::L];

fn meets(a: &[Src], b: &[Src]) -> bool {
    a.iter().any(|x| b.contains(x))
}

/// The numbers and addresses that go in both halves of a pair.
fn halves(at: At) -> [Imm; 2] {
    match at {
        At::Fixed(n) => [Imm::Num(n as u8), Imm::Num((n >> 8) as u8)],
        at => [Imm::Low(at), Imm::High(at)],
    }
}

impl State {
    fn join(&mut self, other: &State) -> bool {
        let before = self.clone();
        self.regs.iter_mut().zip(&other.regs).for_each(|(a, b)| a.retain(|x| b.contains(x)));
        self.zero.retain(|x| other.zero.contains(x));
        self.numbers.retain(|k, n| other.numbers.get(k) == Some(n));
        *self != before
    }

    fn forget(&mut self, gone: impl Fn(&Src) -> bool) {
        self.regs.iter_mut().for_each(|s| s.retain(|x| !gone(x)));
        self.zero.retain(|x| !gone(x));
    }

    fn reg(&self, r: R) -> &Vec<Src> {
        &self.regs[r as usize]
    }

    fn number(&self, r: R) -> Option<u8> {
        self.reg(r).iter().find_map(|s| if let Src::Imm(Imm::Num(n)) = s { Some(*n) } else { None })
    }

    /// A register that holds a value.
    fn holder(&self, src: Src) -> Option<R> {
        REGS.into_iter().find(|r| self.reg(*r).contains(&src))
    }

    /// The names of what an operand gives.
    fn names(&self, ins: &Ins, from: Arg) -> Vec<Src> {
        let src = match from {
            _ if ins.keep => return Vec::new(),
            Arg::R(r) => return self.reg(r).clone(),
            Arg::Imm(n) => Src::Imm(n),
            _ => match ins.unit().filter(|_| !ins.writes_unit()) {
                Some((h, k)) => Src::Byte(h, k),
                None => return Vec::new(),
            },
        };
        self.holder(src).map_or(vec![src], |r| self.reg(r).clone())
    }

    /// Takes in what an instruction does; `n` is its number.
    fn after(&mut self, ins: &Ins, n: usize, func: usize) {
        let made = Src::Made(n);
        let (_, writes) = ins.effects();
        match &ins.word {
            Word::Ld(Arg::R(r), from) => {
                let mut names = self.names(ins, *from);
                if names.is_empty() {
                    self.forget(|x| *x == made);
                    names = vec![made];
                }
                if *from == Arg::HlUp {
                    self.regs[R::H as usize].clear();
                    self.regs[R::L as usize].clear();
                }
                self.regs[*r as usize] = names;
                return;
            }
            Word::Set16(p, at) => {
                for (k, half) in halves(*at).into_iter().enumerate() {
                    self.regs[p.byte(k as u32) as usize] = vec![Src::Imm(half)];
                }
                return;
            }
            Word::Alu(Alu::Xor, Arg::R(R::A)) => {
                let zero = vec![Src::Imm(Imm::Num(0))];
                self.regs[R::A as usize] = zero.clone();
                self.zero = zero;
                return;
            }
            // these tell of A as it is
            Word::Alu(Alu::Or | Alu::And, Arg::R(R::A)) | Word::Alu(Alu::Cp, Arg::Imm(Imm::Num(0))) => {
                self.zero = self.reg(R::A).clone();
                return;
            }
            Word::Call(c) => {
                let touched = |h: &Home| c.reads.iter().chain(&c.writes).any(|x| x.0 == *h);
                self.forget(|x| match x {
                    Src::Byte(h @ Home::Temp(f, _), _) => *f != func || touched(h),
                    Src::Byte(..) => true,
                    _ => false,
                });
                self.numbers.retain(|(h, _), _| matches!(h, Home::Temp(f, _) if *f == func) && !touched(h));
            }
            _ => {}
        }
        if let Some((h, k)) = ins.unit().filter(|_| ins.writes_unit()) {
            let src = Src::Byte(h, k);
            self.numbers.remove(&(h, k));
            self.forget(|x| *x == src);
            if let Word::Ld(_, from) = &ins.word {
                let (names, number) = match from {
                    Arg::R(r) => (self.reg(*r).clone(), self.number(*r)),
                    Arg::Imm(Imm::Num(n)) => (vec![Src::Imm(Imm::Num(*n))], Some(*n)),
                    _ => (Vec::new(), None),
                };
                number.into_iter().for_each(|n| {
                    self.numbers.insert((h, k), n);
                });
                // whatever holds the value holds that of this byte too
                for r in REGS {
                    if meets(&self.regs[r as usize], &names) || *from == Arg::R(r) {
                        self.regs[r as usize].push(src);
                    }
                }
                if meets(&self.zero, &names) {
                    self.zero.push(src);
                }
            }
        }
        if writes == 0 {
            return;
        }
        self.forget(|x| *x == made);
        for r in REGS {
            if writes & r.bit() != 0 {
                self.regs[r as usize].clear();
            }
        }
        if writes & Z != 0 {
            self.zero.clear();
        }
        // results of one register, which the zero flag tells of
        let told = match &ins.word {
            Word::Alu(op, _) if *op != Alu::Cp => Some(R::A),
            Word::Inc(Arg::R(r)) | Word::Dec(Arg::R(r)) | Word::Turn(_, Arg::R(r)) => Some(*r),
            _ => None,
        };
        if let Some(r) = told {
            self.regs[r as usize] = vec![made];
            self.zero = vec![made];
        } else if let Word::Cpl | Word::Flag(_) | Word::Rla | Word::Rra = &ins.word {
            self.regs[R::A as usize] = vec![made];
        }
    }
}

/// What can be seen of an instruction from what is known before it: that it changes nothing but maybe the
/// flags, and that it changes the zero flag to what it is.
#[derive(Clone, Copy, Default)]
struct Same {
    value: bool,
    zero: bool,
}

/// Takes operands from better places.
fn look(s: &State, ins: &mut Ins) -> Same {
    let unit = ins.unit().filter(|_| !ins.writes_unit() && !ins.keep);
    let held = unit.and_then(|(h, k)| s.holder(Src::Byte(h, k)));
    let number = unit.and_then(|b| s.numbers.get(&b)).copied();
    match &mut ins.word {
        Word::Ld(Arg::R(r), from) if *from != Arg::HlUp && !ins.keep => {
            let src = match *from {
                Arg::R(other) => return Same { value: meets(s.reg(*r), s.reg(other)), zero: true },
                Arg::Imm(n) => Some(Src::Imm(n)),
                _ => unit.map(|(h, k)| Src::Byte(h, k)),
            };
            let Some(src) = src else { return Same::default() };
            if s.reg(*r).contains(&src) {
                return Same { value: true, zero: true };
            }
            if let Some(other) = s.holder(src) {
                (*from, ins.home) = (Arg::R(other), None);
            } else if let Some(n) = number {
                (*from, ins.home) = (Arg::Imm(Imm::Num(n)), None);
            }
            Same::default()
        }
        Word::Ld(to, Arg::R(r)) if to.is_memory() => {
            let same = ins.unit().is_some_and(|(h, k)| s.reg(*r_of(&ins.word)).contains(&Src::Byte(h, k)));
            let steps = matches!(ins.word, Word::Ld(Arg::HlUp, _));
            Same { value: same && !steps, zero: true }
        }
        Word::Set16(p, at) => {
            let held = |(k, half): (usize, Imm)| s.reg(p.byte(k as u32)).contains(&Src::Imm(half));
            Same { value: halves(*at).into_iter().enumerate().all(held), zero: true }
        }
        Word::Alu(op, x) => {
            if *x == Arg::Hl && unit.is_some() {
                if let Some(n) = number {
                    (*x, ins.home) = (Arg::Imm(Imm::Num(n)), None);
                } else if let Some(r) = held {
                    (*x, ins.home) = (Arg::R(r), None);
                }
            }
            // what leaves A as it is only tells of it
            let plain =
                matches!((*op, *x), (Alu::Or | Alu::Xor, Arg::Imm(Imm::Num(0))) | (Alu::And, Arg::Imm(Imm::Num(0xFF))));
            if plain {
                (*op, *x) = (Alu::Or, Arg::R(R::A));
            }
            let tests = matches!(op, Alu::Or | Alu::And) && *x == Arg::R(R::A);
            Same { value: tests, zero: tests && meets(&s.zero, s.reg(R::A)) }
        }
        _ => Same::default(),
    }
}

/// The register that a write takes its value from.
fn r_of(word: &Word) -> &R {
    match word {
        Word::Ld(_, Arg::R(r)) => r,
        _ => unreachable!("only asked of these"),
    }
}

/// Follows what is known through the function.
fn forward(code: &mut Code) -> Vec<Vec<Same>> {
    let number = |b: usize, i: usize| b << 16 | i;
    let mut before: Vec<Option<State>> = vec![None; code.blocks.len()];
    before[0] = Some(State::default());
    let mut todo = vec![0];
    while let Some(b) = todo.pop() {
        let mut s = before[b].clone().expect("a block that was reached");
        code.blocks[b].ins.iter().enumerate().for_each(|(i, ins)| s.after(ins, number(b, i), code.func));
        for next in code.blocks[b].end.next() {
            let changed = match &mut before[next] {
                Some(old) => old.join(&s),
                none => {
                    *none = Some(s.clone());
                    true
                }
            };
            if changed && !todo.contains(&next) {
                todo.push(next);
            }
        }
    }
    let mut all = Vec::new();
    for (b, (block, s)) in code.blocks.iter_mut().zip(before).enumerate() {
        let mut s = s.unwrap_or_default();
        let mut same = Vec::new();
        for (i, ins) in block.ins.iter_mut().enumerate() {
            same.push(look(&s, ins));
            s.after(ins, number(b, i), code.func);
        }
        all.push(same);
    }
    all
}

// --- what is needed --------------------------------------------------------------------------------

/// The registers and flags, and the bytes in memory, that are needed at one point.
#[derive(Clone)]
struct Live {
    regs: u16,
    homes: Set,
}

fn unneeded(ins: &Ins, same: Same, live: &Live, units: &Units) -> bool {
    let (_, writes) = ins.effects();
    if matches!(ins.word, Word::Call(_) | Word::Push(_) | Word::Pop(_)) || ins.keep {
        return false;
    }
    let flags = writes & (C | Z) & live.regs & !if same.zero { Z } else { 0 };
    if same.value && flags == 0 {
        return true;
    }
    if writes & live.regs != 0 {
        return false;
    }
    if !ins.writes_unit() {
        return true;
    }
    ins.unit().is_some_and(|x| !live.homes.has(units.number(x)))
}

fn step_back(live: &mut Live, ins: &Ins, units: &Units) {
    let (reads, writes) = ins.effects();
    live.regs = live.regs & !writes | reads;
    live::step_back(&mut live.homes, ins, units);
}

fn at_end(code: &Code, block: usize, before: &[Live], units: &Units) -> Live {
    let mut live = Live { regs: 0, homes: Set::new(units.len()) };
    let b = &code.blocks[block];
    for next in b.end.next() {
        live.regs |= before[next].regs;
        live.homes.join(&before[next].homes);
    }
    match b.end {
        End::Jump(_) => {}
        End::Branch { cc, .. } => live.regs |= looks_at(cc),
        End::Return => {
            live.regs |= code.gives as u16;
            live::units::<Ins>(code.result).for_each(|n| live.homes.add(units.number((Home::Result(code.func), n))));
        }
    }
    live
}

/// What is needed where each block starts, without the instructions that nothing needs.
fn needed(code: &Code, same: &[Vec<Same>], units: &Units) -> Vec<Live> {
    let mut before = vec![Live { regs: 0, homes: Set::new(units.len()) }; code.blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for (i, b) in code.blocks.iter().enumerate().rev() {
            let mut live = at_end(code, i, &before, units);
            for (ins, same) in b.ins.iter().zip(&same[i]).rev() {
                if !unneeded(ins, *same, &live, units) {
                    step_back(&mut live, ins, units);
                }
            }
            changed |= before[i].homes.join(&live.homes) || before[i].regs | live.regs != before[i].regs;
            before[i].regs |= live.regs;
        }
    }
    before
}

/// Does no more than what is needed after it.
fn lessen(ins: &mut Ins, after: u16) -> bool {
    let steps = after & Pair::HL.bits() != 0;
    let new = match ins.word {
        Word::Ld(Arg::R(R::A), Arg::HlUp) if !steps => Word::Ld(Arg::R(R::A), Arg::Hl),
        Word::Ld(Arg::R(R::A), Arg::HlUp) if after & R::A.bit() == 0 && !ins.keep => {
            ins.home = None;
            Word::Inc16(Pair::HL)
        }
        Word::Ld(Arg::HlUp, x) if !steps => Word::Ld(Arg::Hl, x),
        Word::Set16(p, at) => {
            let used = [0, 1].map(|k| after & p.byte(k).bit() != 0);
            let k = match used {
                [true, false] => 0,
                [false, true] => 1,
                _ => return false,
            };
            Word::Ld(Arg::R(p.byte(k)), Arg::Imm(halves(at)[k as usize]))
        }
        _ => return false,
    };
    ins.word = new;
    true
}

/// Drops what nothing needs, and joins instructions that one can do. True if it did anything.
fn backward(code: &mut Code, same: Vec<Vec<Same>>) -> bool {
    let units = Units::of(code);
    let before = needed(code, &same, &units);
    let mut changed = false;
    for i in 0..code.blocks.len() {
        let mut live = at_end(code, i, &before, &units);
        let old = std::mem::take(&mut code.blocks[i].ins);
        let mut new: Vec<(Ins, u16)> = Vec::with_capacity(old.len());
        for (mut ins, same) in old.into_iter().zip(&same[i]).rev() {
            if unneeded(&ins, *same, &live, &units) {
                changed = true;
                continue;
            }
            changed |= lessen(&mut ins, live.regs);
            let after = live.regs;
            step_back(&mut live, &ins, &units);
            new.push((ins, after));
        }
        new.reverse();
        changed |= join(&mut new);
        code.blocks[i].ins = new.into_iter().map(|x| x.0).collect();
    }
    changed
}

/// Joins instructions; `list` has the registers and flags that are needed after each.
fn join(list: &mut Vec<(Ins, u16)>) -> bool {
    let count = list.len();
    let mut i = 0;
    while i + 1 < list.len() {
        let after = list[i + 1].1;
        let dead = |mask: u16| after & mask == 0;
        let new = match (&list[i].0.word, &list[i + 1].0.word) {
            // through A for nothing
            (Word::Ld(Arg::R(R::A), x @ (Arg::R(_) | Arg::Imm(_) | Arg::Hl)), Word::Ld(Arg::R(r), Arg::R(R::A)))
                if dead(R::A.bit()) =>
            {
                Some(Word::Ld(Arg::R(*r), *x))
            }
            // both halves of a pair
            (Word::Ld(Arg::R(a), Arg::Imm(x)), Word::Ld(Arg::R(b), Arg::Imm(y))) => {
                let pair = |p: &Pair| (p.byte(0), p.byte(1)) == (*a, *b) || (p.byte(1), p.byte(0)) == (*a, *b);
                let pair = [Pair::BC, Pair::DE, Pair::HL].into_iter().find(pair);
                pair.and_then(|p| {
                    let (l, h) = if p.byte(0) == *a { (*x, *y) } else { (*y, *x) };
                    let at = match (l, h) {
                        (Imm::Num(l), Imm::Num(h)) => At::Fixed((h as i64) << 8 | l as i64),
                        (Imm::Low(l), Imm::High(h)) if l == h => l,
                        _ => return None,
                    };
                    Some(Word::Set16(p, at))
                })
            }
            _ => None,
        };
        if let Some(word) = new {
            let first = list.remove(i).0;
            list[i].0 = Ins { word, ..first };
            continue;
        }
        if let Word::Ld(Arg::R(R::A), Arg::Hl) | Word::Ld(Arg::Hl, Arg::R(R::A)) = &list[i].0.word {
            // a step of HL that comes later
            let hl = Pair::HL.bits();
            let touches = |x: &(Ins, u16)| {
                let (r, w) = x.0.effects();
                (r | w) & hl != 0
            };
            let next = (i + 1..list.len()).find(|j| touches(&list[*j]));
            if let Some(j) = next.filter(|j| list[*j].0.word == Word::Inc16(Pair::HL)) {
                list.remove(j);
                list[i].0.word = match &list[i].0.word {
                    Word::Ld(Arg::Hl, x) => Word::Ld(Arg::HlUp, *x),
                    _ => Word::Ld(Arg::R(R::A), Arg::HlUp),
                };
                list[i..j].iter_mut().for_each(|x| x.1 |= hl);
            }
        }
        if let Word::Pop(p) = list[i].0.word {
            // from the stack and back again
            let other = |x: &(Ins, u16)| {
                let (r, w) = x.0.effects();
                (r | w) & p.bits() != 0 || matches!(x.0.word, Word::Push(_) | Word::Pop(_))
            };
            let next = (i + 1..list.len()).find(|j| other(&list[*j]));
            if let Some(j) = next.filter(|j| list[*j].0.word == Word::Push(p) && list[*j].1 & p.bits() == 0) {
                list.remove(j);
                list.remove(i);
                i = i.saturating_sub(1);
                continue;
            }
        }
        i += 1;
    }
    list.len() != count
}

pub fn tidy(code: &mut Code) {
    for _ in 0..12 {
        let mut changed = live::blocks(code);
        let same = forward(code);
        changed |= backward(code, same);
        if !changed {
            break;
        }
    }
    finish(code);
}

/// Shorter ways that change the flags, where nothing needs those.
fn finish(code: &mut Code) {
    let units = Units::of(code);
    let same: Vec<Vec<Same>> = code.blocks.iter().map(|b| vec![Same::default(); b.ins.len()]).collect();
    let before = needed(code, &same, &units);
    for i in 0..code.blocks.len() {
        let mut live = at_end(code, i, &before, &units);
        for n in (0..code.blocks[i].ins.len()).rev() {
            let ins = &mut code.blocks[i].ins[n];
            if ins.word == Word::Ld(Arg::R(R::A), Arg::Imm(Imm::Num(0))) && live.regs & (C | Z) == 0 {
                ins.word = Word::Alu(Alu::Xor, Arg::R(R::A));
            }
            step_back(&mut live, ins, &units);
        }
    }
}
