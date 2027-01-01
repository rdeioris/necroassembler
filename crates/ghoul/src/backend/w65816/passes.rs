//! Makes a function's instructions fewer, by following what the registers hold and what is still needed,
//! and then chooses where A is 8 bits wide. It drops no read that the program asks for, and no write to
//! anything but homes.

use super::ins::*;
use crate::backend::accumulator::live::*;
use crate::opt::Set;
use std::collections::BTreeMap;

/// A value that something is known to hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Src {
    Imm(Imm),
    Unit(Home, u32),
    /// What the instruction of this number gave when it last ran.
    Made(u32),
}

/// A name of a register's value, for all 16 bits or only the low byte.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fact {
    src: Src,
    full: bool,
}

/// What is known at one point.
#[derive(Clone, Default, PartialEq)]
struct State {
    regs: [Vec<Fact>; 3],
    carry: Option<bool>,
    /// What in memory holds a known number, and if all 16 bits of it are known.
    numbers: BTreeMap<(Home, u32), (u16, bool)>,
}

fn same(a: Src, b: Src, full: bool) -> bool {
    match (a, b) {
        (Src::Imm(Imm::Num(a)), Src::Imm(Imm::Num(b))) if !full => a as u8 == b as u8,
        _ => a == b,
    }
}

fn has(list: &[Fact], src: Src, full: bool) -> bool {
    list.iter().any(|f| (f.full || !full) && same(f.src, src, full))
}

fn meets(a: &[Fact], b: &[Fact], full: bool) -> bool {
    a.iter().any(|f| (f.full || !full) && has(b, f.src, full))
}

/// What a load gives, if it has a name.
fn known(ins: &Ins) -> Option<Src> {
    match ins.arg {
        _ if ins.keep => None,
        Arg::Imm(n) => Some(Src::Imm(n)),
        _ => ins.unit().map(|(h, b)| Src::Unit(h, b)),
    }
}

impl State {
    fn join(&mut self, other: &State) -> bool {
        let before = self.clone();
        for (a, b) in self.regs.iter_mut().zip(&other.regs) {
            a.retain_mut(|f| match b.iter().find(|x| x.src == f.src) {
                Some(x) => {
                    f.full &= x.full;
                    true
                }
                None => false,
            });
        }
        if self.carry != other.carry {
            self.carry = None;
        }
        self.numbers.retain(|k, n| match other.numbers.get(k) {
            Some(m) if m.0 == n.0 => {
                n.1 &= m.1;
                true
            }
            _ => false,
        });
        *self != before
    }

    fn forget(&mut self, gone: impl Fn(&Src) -> bool) {
        self.regs.iter_mut().for_each(|s| s.retain(|f| !gone(&f.src)));
    }

    fn reg(&self, r: Reg) -> &Vec<Fact> {
        &self.regs[r as usize]
    }

    /// Forgets what an instruction made when it ran before, as it makes something new.
    fn fresh(&mut self, ins: &Ins) -> Fact {
        let src = Src::Made(ins.id);
        self.forget(|x| *x == src);
        Fact { src, full: true }
    }

    fn loaded(&mut self, ins: &Ins, full: bool) -> Vec<Fact> {
        if let Some(src) = known(ins) {
            for need in [true, false] {
                if let Some(s) = self.regs.iter().find(|s| has(s, src, need)) {
                    return s.iter().map(|f| Fact { full: f.full && full && need, ..*f }).collect();
                }
            }
            let made = self.fresh(ins);
            return vec![Fact { src, full }, made];
        }
        vec![self.fresh(ins)]
    }

    fn number(&self, r: Reg) -> Option<(u16, bool)> {
        let of = |f: &Fact| if let Src::Imm(Imm::Num(n)) = f.src { Some((n, f.full)) } else { None };
        self.reg(r).iter().filter_map(of).max_by_key(|n| n.1)
    }

    /// Takes in what an instruction does.
    fn after(&mut self, ins: &Ins, func: usize) {
        if let Some(b) = ins.unit().filter(|_| ins.writes_unit()) {
            self.numbers.remove(&b);
        }
        let wide = |r: Reg| r != Reg::A || ins.size == Size::Word;
        match &ins.word {
            Word::Load(r) => self.regs[*r as usize] = self.loaded(ins, wide(*r)),
            Word::Store(r) => {
                let Some((h, b)) = ins.unit() else { return };
                let (src, full) = (Src::Unit(h, b), wide(*r));
                if let Some((n, whole)) = self.number(*r) {
                    self.numbers.insert((h, b), (n, whole && full));
                }
                self.forget(|x| *x == src);
                let stored = self.reg(*r).clone();
                self.regs[*r as usize].push(Fact { src, full });
                // a register that holds the same value holds this one's too
                for i in (0..3).filter(|i| *i != *r as usize) {
                    if meets(&self.regs[i], &stored, true) {
                        self.regs[i].push(Fact { src, full });
                    } else if meets(&self.regs[i], &stored, false) {
                        self.regs[i].push(Fact { src, full: false });
                    }
                }
            }
            Word::Zero => {
                let Some((h, b)) = ins.unit() else { return };
                self.forget(|x| *x == Src::Unit(h, b));
                self.numbers.insert((h, b), (0, ins.size == Size::Word));
            }
            Word::Move(from, to) => {
                let full = wide(*to);
                if self.reg(*from).is_empty() {
                    self.regs[*from as usize] = vec![self.fresh(ins)];
                }
                self.regs[*to as usize] = self.reg(*from).iter().map(|f| Fact { full: f.full && full, ..*f }).collect();
            }
            Word::Up(r) | Word::Down(r) => {
                let by = if let Word::Up(_) = ins.word { 1 } else { 0xFFFF };
                let known = self
                    .number(*r)
                    .map(|(n, full)| Fact { src: Src::Imm(Imm::Num(n.wrapping_add(by))), full: full && wide(*r) });
                self.regs[*r as usize] = [self.fresh(ins)].into_iter().chain(known).collect();
            }
            Word::And | Word::Ora | Word::Eor | Word::Adc | Word::Sbc | Word::Swap => {
                self.regs[0] = vec![self.fresh(ins)];
                if let Word::Adc | Word::Sbc = ins.word {
                    self.carry = None;
                }
            }
            // nothing should lean on the carry, or the comparison would have to stay for it
            Word::Compare(_) => self.carry = None,
            Word::Asl | Word::Lsr | Word::Rol | Word::Ror | Word::Inc | Word::Dec => {
                if !matches!(ins.word, Word::Inc | Word::Dec) {
                    self.carry = None;
                }
                if ins.arg == Arg::None {
                    self.regs[0] = vec![self.fresh(ins)];
                } else if let Some((h, b)) = ins.unit() {
                    self.forget(|x| *x == Src::Unit(h, b));
                }
            }
            Word::Clc => self.carry = Some(false),
            Word::Sec => self.carry = Some(true),
            Word::Call(c) => {
                for r in REGS {
                    if c.changes & r.bit() != 0 {
                        self.regs[r as usize].clear();
                    }
                }
                self.carry = None;
                let touched = |h: &Home| c.reads.iter().chain(&c.writes).any(|x| x.0 == *h);
                self.forget(|x| match x {
                    Src::Unit(h @ Home::Temp(f, _), _) => *f != func || touched(h),
                    Src::Unit(..) => true,
                    _ => false,
                });
                self.numbers.retain(|(h, _), _| matches!(h, Home::Temp(f, _) if *f == func) && !touched(h));
            }
            Word::Copy { .. } => self.regs.iter_mut().for_each(Vec::clear),
            Word::Narrow | Word::Widen | Word::Mark => {}
        }
    }
}

/// True if what an instruction changes, flags aside, is so already. It can turn it into a better one.
fn look(s: &State, ins: &mut Ins) -> bool {
    let full = ins.size == Size::Word;
    if let Some((n, whole)) = ins.unit().filter(|_| !ins.writes_unit()).and_then(|b| s.numbers.get(&b)) {
        if *whole || !full {
            ins.arg = Arg::num(*n);
        }
    }
    let low = |n: u16| if full { n } else { n | 0xFF00 };
    match ins.word {
        // these leave A as it is
        Word::Ora | Word::Eor => matches!(ins.arg, Arg::Imm(Imm::Num(n)) if n & !low(0) == 0 && (full || n as u8 == 0)),
        Word::And => matches!(ins.arg, Arg::Imm(Imm::Num(n)) if low(n) == 0xFFFF),
        Word::Load(r) if !ins.keep => {
            let Some(src) = known(ins) else { return false };
            let holds = |r: Reg| has(s.reg(r), src, full);
            if holds(r) {
                return true;
            }
            if let Some(from) = REGS.into_iter().find(|x| holds(*x)) {
                (ins.word, ins.arg) = (Word::Move(from, r), Arg::None);
            } else if let (true, Src::Imm(Imm::Num(n))) = (r != Reg::A, src) {
                if has(s.reg(r), Src::Imm(Imm::Num(n.wrapping_sub(1))), true) {
                    (ins.word, ins.arg) = (Word::Up(r), Arg::None);
                } else if has(s.reg(r), Src::Imm(Imm::Num(n.wrapping_add(1))), true) {
                    (ins.word, ins.arg) = (Word::Down(r), Arg::None);
                }
            }
            false
        }
        Word::Store(r) => ins.unit().is_some_and(|(h, b)| has(s.reg(r), Src::Unit(h, b), full)),
        Word::Zero => {
            ins.unit().is_some_and(|b| s.numbers.get(&b).is_some_and(|n| *n == (0, true) || !full && n.0 as u8 == 0))
        }
        Word::Move(from, to) => meets(s.reg(from), s.reg(to), full),
        Word::Clc => s.carry == Some(false),
        Word::Sec => s.carry == Some(true),
        _ => false,
    }
}

/// Follows what is known through the function, and replaces loads of what another register holds.
fn forward(code: &mut Code) -> Vec<Vec<bool>> {
    let mut before: Vec<Option<State>> = vec![None; code.blocks.len()];
    before[0] = Some(State::default());
    let mut todo = vec![0];
    while let Some(b) = todo.pop() {
        let mut s = before[b].clone().expect("a block that was reached");
        code.blocks[b].ins.iter().for_each(|i| s.after(i, code.func));
        let end = code.blocks[b].end;
        for (n, next) in end.next().enumerate() {
            let mut s = s.clone();
            if let End::Branch { cc: cc @ (Cc::Cs | Cc::Cc), yes, no } = end {
                if yes != no {
                    s.carry = Some((cc == Cc::Cs) == (n == 0));
                }
            }
            let changed = match &mut before[next] {
                Some(old) => old.join(&s),
                none => {
                    *none = Some(s);
                    true
                }
            };
            if changed && !todo.contains(&next) {
                todo.push(next);
            }
        }
    }
    let mut all = Vec::new();
    for (b, s) in code.blocks.iter_mut().zip(before) {
        let mut s = s.unwrap_or_default();
        let mut same = Vec::new();
        for ins in &mut b.ins {
            same.push(look(&s, ins));
            s.after(ins, code.func);
        }
        all.push(same);
    }
    all
}

// --- what is needed --------------------------------------------------------------------------------

fn unneeded(ins: &Ins, same: bool, live: &Set, units: &Units) -> bool {
    let dead = |mask: u8| flags_of(live) & mask == 0;
    let own = ins.unit();
    let gone = |x| !live.has(units.number(x));
    match &ins.word {
        _ if ins.keep => false,
        Word::Load(r) | Word::Move(_, r) => (dead(r.bit()) || same) && dead(NZ),
        Word::Store(_) | Word::Zero => own.is_some_and(gone) || same,
        Word::Up(_) | Word::Down(_) | Word::Compare(_) | Word::Adc | Word::Sbc | Word::Swap => dead(ins.writes()),
        Word::And | Word::Ora | Word::Eor => (dead(1) || same) && dead(NZ),
        Word::Asl | Word::Lsr | Word::Rol | Word::Ror | Word::Inc | Word::Dec => {
            dead(ins.writes()) && (ins.arg == Arg::None || own.is_some_and(gone))
        }
        Word::Clc | Word::Sec => dead(C) || same,
        Word::Call(_) | Word::Copy { .. } | Word::Narrow | Word::Widen => false,
        Word::Mark => true,
    }
}

/// Drops what nothing needs, and joins instructions that one can do. True if it did anything.
fn backward(code: &mut Code, same: Vec<Vec<bool>>) -> bool {
    let units = Units::of(code);
    let before = needed(code, &units, |live, b, n| {
        let ins = &code.blocks[b].ins[n];
        if !unneeded(ins, same[b][n], live, &units) {
            step_back(live, ins, &units);
        }
    });
    let mut changed = false;
    for i in 0..code.blocks.len() {
        let mut live = after(code, i, &before, &units);
        let old = std::mem::take(&mut code.blocks[i].ins);
        let mut new: Vec<(Ins, u8)> = Vec::with_capacity(old.len());
        for (mut ins, same) in old.into_iter().zip(&same[i]).rev() {
            if unneeded(&ins, *same, &live, &units) {
                changed = true;
                continue;
            }
            let after = flags_of(&live);
            // what is there already needs no more than a test
            if let (true, false, Word::Load(r) | Word::Move(_, r)) = (*same && after & C == 0, ins.keep, &ins.word) {
                (ins.word, ins.arg) = (Word::Compare(*r), Arg::num(0));
                changed = true;
            }
            step_back(&mut live, &ins, &units);
            new.push((ins, after));
        }
        new.reverse();
        changed |= join(&mut new, &mut code.blocks[i].end);
        changed |= tests(&mut new);
        changed |= low(&mut new);
        code.blocks[i].ins = new.into_iter().map(|x| x.0).collect();
    }
    changed
}

/// `list` has what is needed of the registers and flags after each instruction.
fn join(list: &mut Vec<(Ins, u8)>, end: &mut End) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i + 1 < list.len() {
        let ((a, _), (b, live)) = (&list[i], &list[i + 1]);
        let dead = |mask: u8| live & mask == 0;
        let new = match (&a.word, &b.word) {
            (Word::Load(Reg::A), Word::Move(Reg::A, r)) if dead(1) && loads(*r, a.arg) && a.size != Size::Byte => {
                Some((Word::Load(*r), a.arg, b.size, a.keep))
            }
            (Word::Move(r, Reg::A), Word::Store(Reg::A))
                if dead(1 | NZ)
                    && b.arg.plain()
                    && (b.size == Size::Word || b.size == Size::Either && b.unit().is_some()) =>
            {
                Some((Word::Store(*r), b.arg, b.size, false))
            }
            (Word::Load(Reg::A), Word::Store(Reg::A)) if dead(1 | NZ) && a.arg == Arg::num(0) && b.arg.changes() => {
                Some((Word::Zero, b.arg, b.size, false))
            }
            // both masks at once
            (Word::And, Word::And) if a.size != Size::Byte && b.size != Size::Byte => match (a.arg, b.arg) {
                (Arg::Imm(Imm::Num(m)), Arg::Imm(Imm::Num(n))) => Some((Word::And, Arg::num(m & n), b.size, false)),
                _ => None,
            },
            _ => None,
        };
        if let Some((word, arg, size, keep)) = new {
            let live = *live;
            let first = list.remove(i).0;
            list[i] = (Ins { word, arg, size, keep, ..first }, live);
            changed = true;
        } else {
            i += 1;
        }
    }
    // the sign needs no mask
    if let [.., (a, _), (b, live)] = &mut list[..] {
        let told = a.writes() & (NZ | 1) == NZ | 1 && !matches!(a.word, Word::Call(_) | Word::Swap);
        let fits = match (b.size, b.arg) {
            (Size::Word, Arg::Imm(Imm::Num(0x8000))) if a.size != Size::Byte => Some(Size::Word),
            (Size::Byte, Arg::Imm(Imm::Num(n))) if n as u8 == 0x80 && a.size != Size::Word => Some(Size::Byte),
            (Size::Word, Arg::Imm(Imm::Num(0x80))) if a.size != Size::Word => Some(Size::Byte),
            _ => None,
        };
        if let (true, true, Some(size), End::Branch { cc: cc @ (Cc::Eq | Cc::Ne), .. }) =
            (told, b.word == Word::And && *live & 1 == 0, fits, end)
        {
            *cc = if *cc == Cc::Eq { Cc::Pl } else { Cc::Mi };
            a.size = size;
            list.pop();
            changed = true;
        }
    }
    changed
}

/// Drops comparisons with 0 where the flags tell already.
fn tests(list: &mut Vec<(Ins, u8)>) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i < list.len() {
        let (ins, live) = &list[i];
        let size = ins.size;
        let r = match ins.word {
            Word::Compare(r) if ins.arg == Arg::num(0) && live & C == 0 => r,
            _ => {
                i += 1;
                continue;
            }
        };
        let from = (0..i).rev().find(|j| list[*j].0.writes() & (NZ | r.bit()) != 0);
        let fits = from.and_then(|j| {
            let a = &list[j].0;
            let gives = a.writes() & (NZ | r.bit()) == NZ | r.bit()
                && !matches!(a.word, Word::Swap | Word::Call(_) | Word::Copy { .. });
            match (gives, r, size, a.size) {
                (false, ..) => None,
                (_, Reg::X | Reg::Y, ..) | (_, _, Size::Either, _) => Some((j, a.size)),
                (_, _, want, now) if now == want || now == Size::Either => Some((j, want)),
                _ => None,
            }
        });
        if let Some((j, size)) = fits {
            list[j].0.size = size;
            list[j..i].iter_mut().for_each(|x| x.1 |= NZ);
            list.remove(i);
            changed = true;
        } else {
            i += 1;
        }
    }
    changed
}

/// Leaves the width open where only the low byte of what A has is stored in the end.
fn low(list: &mut [(Ins, u8)]) -> bool {
    let mut changed = false;
    for i in (1..list.len()).rev() {
        let (ins, live) = &list[i];
        if ins.word != Word::Store(Reg::A) || ins.size != Size::Byte || live & 1 != 0 {
            continue;
        }
        for (ins, live) in list[..i].iter_mut().rev() {
            let work = matches!(
                ins.word,
                Word::Load(Reg::A) | Word::Adc | Word::Sbc | Word::And | Word::Ora | Word::Eor | Word::Asl
            ) || matches!(ins.word, Word::Up(Reg::A) | Word::Down(Reg::A) | Word::Move(_, Reg::A));
            let open = matches!(ins.word, Word::Clc | Word::Sec);
            // one that changes memory does so with all of it
            let fits = ins.word != Word::Asl || ins.arg == Arg::None;
            if !open && (!work || ins.keep || !fits || *live & ins.writes() & (NZ | C) != 0) {
                break;
            }
            if ins.size == Size::Word && !open {
                ins.size = Size::Either;
                changed = true;
            }
            if matches!(ins.word, Word::Load(_) | Word::Move(..)) {
                break;
            }
        }
    }
    changed
}

pub fn tidy(code: &mut Code) {
    for _ in 0..12 {
        let mut changed = blocks(code);
        let same = forward(code);
        changed |= backward(code, same);
        if !changed {
            break;
        }
    }
}

// --- the width of A --------------------------------------------------------------------------------

/// Moves words from one place to another with X or Y where those are free, so that A can stay narrow.
fn lead_round(code: &mut Code) {
    let units = Units::of(code);
    let before = needed_before(code, &units);
    for i in 0..code.blocks.len() {
        let mut live = after(code, i, &before, &units);
        let mut all = Vec::new();
        for ins in code.blocks[i].ins.iter().rev() {
            all.push(flags_of(&live));
            step_back(&mut live, ins, &units);
        }
        all.reverse();
        let list = &mut code.blocks[i].ins;
        for n in 1..list.len() {
            let (a, b) = (&list[n - 1], &list[n]);
            let words = a.size != Size::Byte && b.size == Size::Word && b.arg.plain();
            if a.word != Word::Load(Reg::A) || b.word != Word::Store(Reg::A) || !words || all[n] & (1 | NZ) != 0 {
                continue;
            }
            let free = [Reg::X, Reg::Y].into_iter().find(|r| all[n] & r.bit() == 0 && loads(*r, a.arg));
            if let Some(r) = free {
                list[n - 1].word = Word::Load(r);
                list[n].word = Word::Store(r);
            }
        }
    }
}

const SWITCH: u64 = 3;

/// What the changes of width in a block take.
fn switches(b: &Block, from: bool, to: bool) -> u64 {
    let mut now = from;
    let mut cost = 0;
    for next in b.ins.iter().filter_map(Ins::mode).chain([to]) {
        cost += SWITCH * (next != now) as u64;
        now = next;
    }
    cost
}

fn weight(b: &Block) -> u64 {
    8u64.pow(b.depth.min(8))
}

/// Chooses the width of A at the start of each block, and adds the instructions that change it. Gives true
/// for the blocks that start with 8 bits.
pub fn modes(code: &mut Code) -> Vec<bool> {
    lead_round(code);
    let n = code.blocks.len();
    // blocks that are reached from the same one start alike
    let mut group: Vec<usize> = (0..n).collect();
    fn find(group: &[usize], mut i: usize) -> usize {
        while group[i] != i {
            i = group[i];
        }
        i
    }
    for b in &code.blocks {
        let next: Vec<usize> = b.end.next().collect();
        if let [a, b] = next[..] {
            let (a, b) = (find(&group, a), find(&group, b));
            group[a.max(b)] = a.min(b);
        }
    }
    let group: Vec<usize> = (0..n).map(|i| find(&group, i)).collect();
    let to = |modes: &[bool], b: &Block| b.end.next().next().is_some_and(|next| modes[group[next]]);
    let cost = |modes: &[bool]| -> u64 {
        code.blocks.iter().enumerate().map(|(i, b)| weight(b) * switches(b, modes[group[i]], to(modes, b))).sum()
    };
    let all: Vec<usize> = (0..n).filter(|i| group[*i] == *i && *i != 0).collect();
    let mut best: Option<(u64, Vec<bool>)> = None;
    for start in [false, true] {
        let mut modes = vec![start; n];
        modes[0] = false;
        let mut least = cost(&modes);
        loop {
            let before = least;
            for g in &all {
                modes[*g] = !modes[*g];
                let c = cost(&modes);
                if c < least {
                    least = c;
                } else {
                    modes[*g] = !modes[*g];
                }
            }
            if least == before {
                break;
            }
        }
        if best.as_ref().is_none_or(|b| least < b.0) {
            best = Some((least, modes));
        }
    }
    let modes = best.expect("two were tried").1;
    let modes_of: Vec<bool> = (0..n).map(|i| modes[group[i]]).collect();
    let ends: Vec<bool> = code.blocks.iter().map(|b| to(&modes, b)).collect();
    for (i, b) in code.blocks.iter_mut().enumerate() {
        let mut now = modes_of[i];
        let mut out = Vec::with_capacity(b.ins.len() + 2);
        let change = |out: &mut Vec<Ins>, byte: bool, span| {
            let word = if byte { Word::Narrow } else { Word::Widen };
            out.push(Ins { word, arg: Arg::None, size: Size::Either, span, keep: false, pins: Vec::new(), id: 0 });
        };
        for ins in std::mem::take(&mut b.ins) {
            if let Some(byte) = ins.mode().filter(|m| *m != now) {
                change(&mut out, byte, ins.span);
                now = byte;
            }
            out.push(ins);
        }
        if now != ends[i] {
            change(&mut out, ends[i], b.end_span);
        }
        b.ins = out;
    }
    modes_of
}

/// Roughly what running a function takes, and then what it takes up, with the widths chosen.
pub fn cost(code: &Code, modes: &[bool]) -> (u64, usize) {
    let mut all = 0;
    for (b, mode) in code.blocks.iter().zip(modes) {
        let mut byte = *mode;
        let mut one = if b.end == End::Return { 0 } else { 3 };
        for ins in &b.ins {
            match ins.word {
                Word::Narrow => byte = true,
                Word::Widen => byte = false,
                _ => {}
            }
            one += ins.cycles(byte);
        }
        all += one * weight(b);
    }
    (all, code.blocks.iter().map(|b| b.ins.iter().map(|i| i.bytes() as usize).sum::<usize>() + 2).sum())
}
