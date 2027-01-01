//! What of the registers, the flags and the homes is needed where, and the order of blocks.

use super::code::*;
use crate::opt::Set;
use std::collections::HashMap;

/// The offsets of the units in so many bytes.
pub fn units<I: Step>(len: u32) -> impl Iterator<Item = u32> {
    (0..len).step_by(I::UNIT as usize)
}

/// Numbers for the units of homes, after those of the registers and flags.
pub struct Units(HashMap<(Home, u32), usize>, Vec<(Home, u32)>);

pub const FIRST: usize = 6;

impl Units {
    pub fn of<I: Step>(code: &Code<I>) -> Units {
        let mut b = Units(HashMap::new(), Vec::new());
        for ins in code.blocks.iter().flat_map(|b| &b.ins) {
            ins.unit().into_iter().for_each(|x| b.add(x));
            ins.pointer().into_iter().for_each(|(h, len)| units::<I>(len).for_each(|n| b.add((h, n))));
            if let Some(c) = ins.call() {
                c.reads.iter().chain(&c.writes).for_each(|(h, len)| units::<I>(*len).for_each(|n| b.add((*h, n))));
            }
        }
        units::<I>(code.result).for_each(|n| b.add((Home::Result(code.func), n)));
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
pub fn step_back<I: Step>(live: &mut Set, ins: &I, units_of: &Units) {
    let (reads, writes) = (ins.reads(), ins.writes());
    (0..FIRST).filter(|i| writes >> i & 1 != 0).for_each(|i| live.remove(i));
    if let Some(c) = ins.call() {
        for (h, len) in &c.writes {
            units::<I>(*len).for_each(|n| live.remove(units_of.number((*h, n))));
        }
        for (h, len) in &c.reads {
            units::<I>(*len).for_each(|n| live.add(units_of.number((*h, n))));
        }
    }
    if let Some(x) = ins.unit() {
        if ins.writes_unit() {
            live.remove(units_of.number(x));
        }
        if ins.reads_unit() {
            live.add(units_of.number(x));
        }
    }
    if let Some((h, len)) = ins.pointer() {
        units::<I>(len).for_each(|n| live.add(units_of.number((h, n))));
    }
    (0..FIRST).filter(|i| reads >> i & 1 != 0).for_each(|i| live.add(i));
}

/// Adds what the end of a block needs.
pub fn end_needs<I: Step>(live: &mut Set, code: &Code<I>, end: &End, units_of: &Units) {
    match end {
        End::Jump(_) => {}
        End::Branch { cc, .. } => (0..FIRST).filter(|i| cc.reads() >> i & 1 != 0).for_each(|i| live.add(i)),
        End::Return => {
            (0..3).filter(|i| code.gives >> i & 1 != 0).for_each(|i| live.add(i));
            units::<I>(code.result).for_each(|n| live.add(units_of.number((Home::Result(code.func), n))));
        }
    }
}

/// What is needed where each block starts. `step` goes back over an instruction, by its block and its number
/// in that.
pub fn needed<I: Step>(code: &Code<I>, units_of: &Units, step: impl Fn(&mut Set, usize, usize)) -> Vec<Set> {
    let mut before = vec![Set::new(units_of.len()); code.blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for i in (0..code.blocks.len()).rev() {
            let mut live = after(code, i, &before, units_of);
            (0..code.blocks[i].ins.len()).rev().for_each(|n| step(&mut live, i, n));
            changed |= before[i].join(&live);
        }
    }
    before
}

/// The same of the code as it is.
pub fn needed_before<I: Step>(code: &Code<I>, units_of: &Units) -> Vec<Set> {
    needed(code, units_of, |live, b, n| step_back(live, &code.blocks[b].ins[n], units_of))
}

/// What is needed after the last instruction of a block.
pub fn after<I: Step>(code: &Code<I>, block: usize, before: &[Set], units_of: &Units) -> Set {
    let mut live = Set::new(units_of.len());
    for next in code.blocks[block].end.next() {
        live.join(&before[next]);
    }
    end_needs(&mut live, code, &code.blocks[block].end, units_of);
    live
}

/// Leads jumps past empty blocks, joins blocks that follow each other, and drops those out of reach.
pub fn blocks<I: Step>(code: &mut Code<I>) -> bool {
    let n = code.blocks.len();
    let mut changed = false;
    let target = |code: &Code<I>, mut b: usize| {
        let mut way = vec![b];
        while let (End::Jump(to), true) = (&code.blocks[b].end, code.blocks[b].ins.is_empty()) {
            b = *to;
            // blocks that only go round are as good as the first of them
            if let Some(from) = way.iter().position(|x| *x == b) {
                return *way[from..].iter().min().expect("one at least");
            }
            way.push(b);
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
