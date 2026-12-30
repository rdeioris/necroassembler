//! Makes a function's instructions fewer, by following what the registers and flags hold and what is still
//! needed. It drops no read that the program asks for, and no write to anything but homes.

use super::ins::*;
use crate::opt::Set;
use std::collections::{BTreeMap, HashMap};

/// A value that something is known to hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Src {
    Imm(Imm),
    Byte(Home, u32),
    /// What the instruction of this number gave when it last ran.
    Made(u32),
}

/// What is known at one point: the names of the value in each register, and of the one that the N and Z
/// flags tell of.
#[derive(Clone, Default, PartialEq)]
struct State {
    regs: [Vec<Src>; 3],
    flags: Vec<Src>,
    carry: Option<bool>,
    /// The bytes in memory that hold a known number.
    numbers: BTreeMap<(Home, u32), u8>,
}

fn meets(a: &[Src], b: &[Src]) -> bool {
    a.iter().any(|x| b.contains(x))
}

/// What a load gives, if it has a name.
fn known(ins: &Ins) -> Option<Src> {
    match ins.arg {
        _ if ins.keep => None,
        Arg::Imm(n) => Some(Src::Imm(n)),
        _ => ins.byte().map(|(h, b)| Src::Byte(h, b)),
    }
}

impl State {
    fn sets(&mut self) -> impl Iterator<Item = &mut Vec<Src>> {
        self.regs.iter_mut().chain([&mut self.flags])
    }

    fn join(&mut self, other: &State) -> bool {
        let before = self.clone();
        for (a, b) in self.regs.iter_mut().chain([&mut self.flags]).zip(other.regs.iter().chain([&other.flags])) {
            a.retain(|x| b.contains(x));
        }
        if self.carry != other.carry {
            self.carry = None;
        }
        self.numbers.retain(|k, n| other.numbers.get(k) == Some(n));
        *self != before
    }

    fn forget(&mut self, gone: impl Fn(&Src) -> bool) {
        self.sets().for_each(|s| s.retain(|x| !gone(x)));
    }

    fn reg(&self, r: Reg) -> &Vec<Src> {
        &self.regs[r as usize]
    }

    /// Forgets what an instruction made when it ran before, as it makes something new.
    fn fresh(&mut self, ins: &Ins) -> Src {
        let made = Src::Made(ins.id);
        self.forget(|x| *x == made);
        made
    }

    /// The names of what a load gives.
    fn loaded(&mut self, ins: &Ins) -> Vec<Src> {
        let src = known(ins);
        if let Some(s) = src.and_then(|src| self.regs.iter().find(|s| s.contains(&src))) {
            return s.clone();
        }
        let made = self.fresh(ins);
        src.into_iter().chain([made]).collect()
    }

    fn number(&self, r: Reg) -> Option<u8> {
        self.reg(r).iter().find_map(|s| if let Src::Imm(Imm::Num(n)) = s { Some(*n) } else { None })
    }

    /// Takes in what an instruction does.
    fn after(&mut self, ins: &Ins, func: usize) {
        if let Some(b) = ins.byte().filter(|_| ins.writes_byte()) {
            self.numbers.remove(&b);
        }
        match &ins.word {
            Word::Load(r) => {
                let loaded = self.loaded(ins);
                self.regs[*r as usize] = loaded.clone();
                self.flags = loaded;
            }
            Word::Store(r) => {
                let Some((h, b)) = ins.byte() else { return };
                let told = meets(&self.flags, self.reg(*r));
                let src = Src::Byte(h, b);
                if let Some(n) = self.number(*r) {
                    self.numbers.insert((h, b), n);
                }
                self.forget(|x| *x == src);
                self.regs[*r as usize].push(src);
                // a register that holds the same value holds this one's too
                for i in 0..3 {
                    if i != *r as usize && meets(&self.regs[i], &self.regs[*r as usize]) {
                        self.regs[i].push(src);
                    }
                }
                if told {
                    self.flags.push(src);
                }
            }
            Word::Move(from, to) => {
                self.regs[*to as usize] = self.reg(*from).clone();
                self.flags = self.reg(*from).clone();
            }
            Word::Up(r) | Word::Down(r) => {
                let by = if let Word::Up(_) = ins.word { 1 } else { 255 };
                let known = self.number(*r).map(|n| Src::Imm(Imm::Num(n.wrapping_add(by))));
                let new: Vec<Src> = [self.fresh(ins)].into_iter().chain(known).collect();
                self.regs[*r as usize] = new.clone();
                self.flags = new;
            }
            Word::And | Word::Ora | Word::Eor | Word::Adc | Word::Sbc => {
                let made = vec![self.fresh(ins)];
                self.regs[0] = made.clone();
                self.flags = made;
                if let Word::Adc | Word::Sbc = ins.word {
                    self.carry = None;
                }
            }
            Word::Compare(r) => {
                let zero = ins.arg == Arg::num(0);
                self.flags = if zero { self.reg(*r).clone() } else { Vec::new() };
                // nothing should lean on the carry, or the comparison would have to stay for it
                self.carry = None;
            }
            Word::Asl | Word::Lsr | Word::Rol | Word::Ror | Word::Inc | Word::Dec => {
                if !matches!(ins.word, Word::Inc | Word::Dec) {
                    self.carry = None;
                }
                if ins.arg == Arg::None {
                    let made = vec![self.fresh(ins)];
                    self.regs[0] = made.clone();
                    self.flags = made;
                } else if let Some((h, b)) = ins.byte() {
                    let src = Src::Byte(h, b);
                    self.forget(|x| *x == src);
                    self.flags = vec![src];
                } else {
                    self.flags.clear();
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
                self.flags.clear();
                self.carry = None;
                let touched = |h: &Home| c.reads.iter().chain(&c.writes).any(|x| x.0 == *h);
                self.forget(|x| match x {
                    Src::Byte(h @ Home::Temp(f, _), _) => *f != func || touched(h),
                    Src::Byte(..) => true,
                    _ => false,
                });
                self.numbers.retain(|(h, _), _| matches!(h, Home::Temp(f, _) if *f == func) && !touched(h));
            }
            Word::Mark => {}
        }
    }
}

/// What can be seen of an instruction from what is known before it.
#[derive(Clone, Copy, Default)]
struct Same {
    /// The register, the byte or the carry it changes already holds the value.
    value: bool,
    /// So do the N and Z flags.
    flags: bool,
}

fn look(s: &State, ins: &mut Ins) -> Same {
    if let Some(n) = ins.byte().filter(|_| !ins.writes_byte()).and_then(|b| s.numbers.get(&b)) {
        ins.arg = Arg::num(*n);
    }
    match ins.word {
        // these leave A as it is
        Word::Ora | Word::Eor if ins.arg == Arg::num(0) => Same { value: true, flags: meets(&s.flags, s.reg(Reg::A)) },
        Word::And if ins.arg == Arg::num(0xFF) => Same { value: true, flags: meets(&s.flags, s.reg(Reg::A)) },
        Word::Load(r) if !ins.keep => {
            let Some(src) = known(ins) else { return Same::default() };
            let value = s.reg(r).contains(&src);
            let holds = |r: Reg| s.reg(r).contains(&src);
            let names = REGS.into_iter().find(|r| holds(*r)).map(|r| s.reg(r).clone()).unwrap_or(vec![src]);
            let flags = meets(&s.flags, &names);
            if !value {
                let from = match r {
                    Reg::A => [Reg::X, Reg::Y].into_iter().find(|r| holds(*r)),
                    _ => Some(Reg::A).filter(|r| holds(*r)),
                };
                if let Some(from) = from {
                    (ins.word, ins.arg) = (Word::Move(from, r), Arg::None);
                } else if let (true, Src::Imm(Imm::Num(n))) = (r != Reg::A, src) {
                    if s.reg(r).contains(&Src::Imm(Imm::Num(n.wrapping_sub(1)))) {
                        (ins.word, ins.arg) = (Word::Up(r), Arg::None);
                    } else if s.reg(r).contains(&Src::Imm(Imm::Num(n.wrapping_add(1)))) {
                        (ins.word, ins.arg) = (Word::Down(r), Arg::None);
                    }
                }
            }
            Same { value, flags }
        }
        Word::Store(r) => {
            let value = ins.byte().is_some_and(|(h, b)| s.reg(r).contains(&Src::Byte(h, b)));
            Same { value, flags: true }
        }
        Word::Move(from, to) => Same { value: meets(s.reg(from), s.reg(to)), flags: meets(&s.flags, s.reg(from)) },
        Word::Compare(r) if ins.arg == Arg::num(0) => {
            Same { value: s.carry == Some(true), flags: meets(&s.flags, s.reg(r)) }
        }
        Word::Clc => Same { value: s.carry == Some(false), flags: true },
        Word::Sec => Same { value: s.carry == Some(true), flags: true },
        _ => Same::default(),
    }
}

/// Follows what is known through the function, and replaces loads of what another register holds.
fn forward(code: &mut Code) -> Vec<Vec<Same>> {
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

/// Numbers for the bytes of homes, after those of the registers and flags.
pub struct Bytes(HashMap<(Home, u32), usize>, Vec<(Home, u32)>);

pub const FIRST: usize = 6;

impl Bytes {
    pub fn of(code: &Code) -> Bytes {
        let mut b = Bytes(HashMap::new(), Vec::new());
        for ins in code.blocks.iter().flat_map(|b| &b.ins) {
            ins.byte().into_iter().for_each(|x| b.add(x));
            ins.pointer().into_iter().for_each(|h| (0..2).for_each(|n| b.add((h, n))));
            if let Word::Call(c) = &ins.word {
                c.reads.iter().chain(&c.writes).for_each(|(h, len)| (0..*len).for_each(|n| b.add((*h, n))));
            }
        }
        (0..code.result).for_each(|n| b.add((Home::Result(code.func), n)));
        b
    }

    fn add(&mut self, x: (Home, u32)) {
        if !self.0.contains_key(&x) {
            self.0.insert(x, FIRST + self.1.len());
            self.1.push(x);
        }
    }

    pub fn len(&self) -> usize {
        FIRST + self.1.len()
    }

    pub fn number(&self, x: (Home, u32)) -> usize {
        self.0[&x]
    }

    pub fn home(&self, n: usize) -> Home {
        self.1[n - FIRST].0
    }
}

pub fn flags_of(live: &Set) -> u8 {
    (0..FIRST).filter(|i| live.has(*i)).fold(0, |m, i| m | 1 << i)
}

/// Goes back over an instruction.
pub fn step_back(live: &mut Set, ins: &Ins, bytes: &Bytes) {
    let (reads, writes) = (ins.reads(), ins.writes());
    (0..FIRST).filter(|i| writes >> i & 1 != 0).for_each(|i| live.remove(i));
    if let Word::Call(c) = &ins.word {
        for (h, len) in &c.writes {
            (0..*len).for_each(|n| live.remove(bytes.number((*h, n))));
        }
        for (h, len) in &c.reads {
            (0..*len).for_each(|n| live.add(bytes.number((*h, n))));
        }
    }
    if let Some(x) = ins.byte() {
        if ins.writes_byte() {
            live.remove(bytes.number(x));
        }
        if ins.reads_byte() {
            live.add(bytes.number(x));
        }
    }
    if let Some(h) = ins.pointer() {
        (0..2).for_each(|n| live.add(bytes.number((h, n))));
    }
    (0..FIRST).filter(|i| reads >> i & 1 != 0).for_each(|i| live.add(i));
}

/// Adds what the end of a block needs.
pub fn end_needs(live: &mut Set, code: &Code, end: &End, bytes: &Bytes) {
    match end {
        End::Jump(_) => {}
        End::Branch { cc, .. } => (0..FIRST).filter(|i| cc.reads() >> i & 1 != 0).for_each(|i| live.add(i)),
        End::Return => {
            (0..3).filter(|i| code.gives >> i & 1 != 0).for_each(|i| live.add(i));
            (0..code.result).for_each(|n| live.add(bytes.number((Home::Result(code.func), n))));
        }
    }
}

/// What is needed where each block starts, with the instructions that `same` shows to be unneeded gone:
/// without one that gives what is there already, that has to come from before it.
fn needed(code: &Code, bytes: &Bytes, same: Option<&[Vec<Same>]>) -> Vec<Set> {
    let mut before = vec![Set::new(bytes.len()); code.blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for i in (0..code.blocks.len()).rev() {
            let mut live = after(code, i, &before, bytes);
            for (n, ins) in code.blocks[i].ins.iter().enumerate().rev() {
                if !same.is_some_and(|s| unneeded(ins, s[i][n], &live, bytes)) {
                    step_back(&mut live, ins, bytes);
                }
            }
            changed |= before[i].join(&live);
        }
    }
    before
}

/// What is needed where each block starts, of the code as it is.
pub fn needed_before(code: &Code, bytes: &Bytes) -> Vec<Set> {
    needed(code, bytes, None)
}

/// What is needed after the last instruction of a block.
pub fn after(code: &Code, block: usize, before: &[Set], bytes: &Bytes) -> Set {
    let mut live = Set::new(bytes.len());
    for next in code.blocks[block].end.next() {
        live.join(&before[next]);
    }
    end_needs(&mut live, code, &code.blocks[block].end, bytes);
    live
}

fn unneeded(ins: &Ins, same: Same, live: &Set, bytes: &Bytes) -> bool {
    let dead = |mask: u8| flags_of(live) & mask == 0;
    let flags = dead(NZ) || same.flags;
    let own = ins.byte();
    let byte = |x| !live.has(bytes.number(x));
    match &ins.word {
        _ if ins.keep => false,
        Word::Load(r) | Word::Move(_, r) => (dead(r.bit()) || same.value) && flags,
        Word::Store(_) => own.is_some_and(byte) || same.value,
        Word::Up(r) | Word::Down(r) => dead(r.bit() | NZ),
        Word::Compare(_) => (dead(C) || same.value) && flags,
        Word::Adc | Word::Sbc => dead(ins.writes()),
        Word::And | Word::Ora | Word::Eor => (dead(1) || same.value) && flags,
        Word::Asl | Word::Lsr | Word::Rol | Word::Ror | Word::Inc | Word::Dec => {
            dead(ins.writes()) && (ins.arg == Arg::None || own.is_some_and(byte))
        }
        Word::Clc | Word::Sec => dead(C) || same.value,
        Word::Call(_) => false,
        Word::Mark => true,
    }
}

/// Drops what nothing needs, and joins instructions that one can do. True if it did anything.
fn backward(code: &mut Code, same: Vec<Vec<Same>>) -> bool {
    let bytes = Bytes::of(code);
    let before = needed(code, &bytes, Some(&same));
    let mut changed = false;
    for i in 0..code.blocks.len() {
        let mut live = after(code, i, &before, &bytes);
        let old = std::mem::take(&mut code.blocks[i].ins);
        let mut new: Vec<(Ins, u8)> = Vec::with_capacity(old.len());
        for (ins, same) in old.into_iter().zip(&same[i]).rev() {
            if unneeded(&ins, *same, &live, &bytes) {
                changed = true;
                continue;
            }
            let after = flags_of(&live);
            let mut ins = ins;
            if ins.keep && ins.word == Word::Load(Reg::A) && after & (1 | NZ) == 0 {
                // it is read for nothing but to be read: A can keep what it has
                let free = [Reg::X, Reg::Y].into_iter().find(|r| after & r.bit() == 0 && loads(*r, ins.arg));
                if let Some(r) = free.filter(|r| ins.reads() & r.bit() == 0) {
                    ins.word = Word::Load(r);
                    changed = true;
                }
            }
            step_back(&mut live, &ins, &bytes);
            new.push((ins, after));
        }
        new.reverse();
        changed |= join(&mut new, &mut code.blocks[i].end);
        code.blocks[i].ins = new.into_iter().map(|x| x.0).collect();
    }
    changed
}

/// True if a register other than A can be loaded from there.
pub fn loads(r: Reg, arg: Arg) -> bool {
    let index = match arg {
        Arg::Imm(_) => None,
        Arg::Mem(m) => m.index,
        _ => return r == Reg::A,
    };
    r == Reg::A || index.is_none_or(|i| i != r)
}

/// `list` has what is needed of the registers and flags after each instruction.
fn join(list: &mut Vec<(Ins, u8)>, end: &mut End) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i + 1 < list.len() {
        let ((a, _), (b, live)) = (&list[i], &list[i + 1]);
        let dead = |mask: u8| live & mask == 0;
        let new = match (&a.word, &b.word) {
            (Word::Load(Reg::A), Word::Move(Reg::A, r)) if dead(1) && loads(*r, a.arg) => {
                Some((Word::Load(*r), a.arg, a.keep))
            }
            (Word::Move(r, Reg::A), Word::Store(Reg::A)) if dead(1 | NZ) && b.arg.plain() => {
                Some((Word::Store(*r), b.arg, false))
            }
            _ => None,
        };
        if let Some((word, arg, keep)) = new {
            let live = *live;
            let first = list.remove(i).0;
            list[i] = (Ins { word, arg, keep, ..first }, live);
            changed = true;
        } else {
            i += 1;
        }
    }
    // the sign needs no mask
    if let [.., (a, _), (b, live)] = &list[..] {
        let told = a.writes() & NZ != 0 && a.writes() & 1 != 0;
        if let (true, Word::And, true, End::Branch { cc: Cc::Eq | Cc::Ne, .. }) =
            (told, &b.word, b.arg == Arg::num(0x80) && live & 1 == 0 && !matches!(a.word, Word::Call(_)), &*end)
        {
            let End::Branch { cc, .. } = end else { unreachable!() };
            *cc = if *cc == Cc::Eq { Cc::Pl } else { Cc::Mi };
            list.pop();
            changed = true;
        }
    }
    changed
}

/// Leads jumps past empty blocks, joins blocks that follow each other, and drops those out of reach.
fn blocks(code: &mut Code) -> bool {
    let n = code.blocks.len();
    let mut changed = false;
    let target = |code: &Code, mut b: usize| {
        for _ in 0..n {
            match (&code.blocks[b].end, code.blocks[b].ins.is_empty()) {
                (End::Jump(to), true) if *to != b => b = *to,
                _ => break,
            }
        }
        b
    };
    for i in 0..n {
        let mut end = code.blocks[i].end;
        match &mut end {
            End::Jump(to) => *to = target(code, *to),
            End::Branch { yes, no, .. } => {
                (*yes, *no) = (target(code, *yes), target(code, *no));
                if yes == no {
                    end = End::Jump(*yes);
                }
            }
            End::Return => {}
        }
        changed |= end != code.blocks[i].end;
        code.blocks[i].end = end;
    }
    let mut ways = vec![0; n];
    let mut todo = vec![0];
    ways[0] = 1;
    while let Some(b) = todo.pop() {
        for next in code.blocks[b].end.next() {
            ways[next] += 1;
            if ways[next] == 1 {
                todo.push(next);
            }
        }
    }
    for i in 0..n {
        while let End::Jump(next) = code.blocks[i].end {
            if ways[i] == 0 || ways[next] != 1 || next == i || next == 0 {
                break;
            }
            let ins = std::mem::take(&mut code.blocks[next].ins);
            code.blocks[i].ins.extend(ins);
            (code.blocks[i].end, code.blocks[i].end_span) = (code.blocks[next].end, code.blocks[next].end_span);
            ways[next] = 0;
            changed = true;
        }
    }
    if ways.contains(&0) {
        changed = true;
        let mut number = vec![usize::MAX; n];
        for (count, i) in (0..n).filter(|i| ways[*i] > 0).enumerate() {
            number[i] = count;
        }
        let mut w = ways.iter();
        code.blocks.retain(|_| *w.next().unwrap() > 0);
        for b in &mut code.blocks {
            match &mut b.end {
                End::Jump(to) => *to = number[*to],
                End::Branch { yes, no, .. } => (*yes, *no) = (number[*yes], number[*no]),
                End::Return => {}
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
