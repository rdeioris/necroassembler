//! Gives every value a data or an address register, or a place on the stack when there are too many.

use super::ins::*;
use crate::ir::Width;
use crate::opt::Set;
use necroassembler::{Diagnostic, Span};
use std::collections::HashMap;

/// Two values that must have the same register at the same time.
struct Clash {
    span: Span,
    /// The value that is there, and the one that needs its register, if that is a local too.
    holds: usize,
    other: Option<usize>,
    reg: Reg,
}

/// Replaces the numbers of the values with registers. The error is about a local, by number.
pub fn allocate(code: &mut Code, error: &dyn Fn(Problem) -> Diagnostic) -> Result<(), Diagnostic> {
    loop {
        remove_unused(code);
        let graph = match Graph::new(code) {
            Ok(g) => g,
            Err(c) => return Err(error(Problem::Clash { span: c.span, holds: c.holds, other: c.other, reg: c.reg })),
        };
        let joined = join(code, graph);
        let (graph, same) = joined;
        match color(code, &graph, &same) {
            Ok(regs) => {
                for b in &mut code.blocks {
                    for r in b.ins.iter_mut().flat_map(|i| i.regs_mut()) {
                        *r = regs[r.0 as usize];
                    }
                }
                return Ok(());
            }
            Err(spilled) if spilled.is_empty() => {
                let kept = code.regs.iter().filter(|v| v.kept && v.local.is_some());
                let locals: Vec<usize> = kept.filter_map(|v| v.local).collect();
                return Err(error(Problem::TooMany { locals }));
            }
            Err(spilled) => spill(code, &spilled),
        }
    }
}

pub enum Problem {
    Clash {
        span: Span,
        holds: usize,
        other: Option<usize>,
        reg: Reg,
    },
    /// The locals that must be in registers.
    TooMany {
        locals: Vec<usize>,
    },
}

/// What is needed after each block.
fn needed_after(code: &Code) -> Vec<Set> {
    let len = FIRST as usize + code.regs.len();
    let mut after = vec![Set::new(len); code.blocks.len()];
    let mut before = after.clone();
    let mut changed = true;
    while changed {
        changed = false;
        for (i, b) in code.blocks.iter().enumerate().rev() {
            for next in next(&b.end) {
                after[i].join(&before[next]);
            }
            let mut live = after[i].clone();
            b.end_uses.iter().for_each(|r| live.add(r.0 as usize));
            for ins in b.ins.iter().rev() {
                ins.writes().iter().for_each(|r| live.remove(r.0 as usize));
                ins.reads().iter().for_each(|r| live.add(r.0 as usize));
            }
            changed |= before[i].join(&live);
        }
    }
    after
}

fn next(end: &End) -> Vec<usize> {
    match end {
        End::Jump(to) => vec![*to],
        End::Branch { yes, no, .. } => vec![*yes, *no],
        End::Return => Vec::new(),
    }
}

/// Drops instructions that only give a value nobody reads.
fn remove_unused(code: &mut Code) {
    loop {
        let after = needed_after(code);
        let mut changed = false;
        for (b, mut live) in code.blocks.iter_mut().zip(after) {
            b.end_uses.iter().for_each(|r| live.add(r.0 as usize));
            let mut keep = vec![true; b.ins.len()];
            for (n, ins) in b.ins.iter_mut().enumerate().rev() {
                let special = matches!(
                    ins.kind,
                    Kind::Fresh | Kind::Loop(_) | Kind::Label(_) | Kind::Call(_) | Kind::Runtime(_) | Kind::Asm(..)
                );
                let unused = matches!(ins.dst, Ea::Reg(r) if !r.is_real() && !live.has(r.0 as usize));
                let steps = matches!(ins.src, Ea::Mem(Mem { base: Base::Next(_), .. }));
                if unused && !special && !steps && ins.writes_dst() {
                    if !ins.seen {
                        keep[n] = false;
                        changed = true;
                        continue;
                    }
                    if ins.kind == Kind::Move {
                        // the read alone
                        (ins.kind, ins.dst, ins.src) = (Kind::Tst, ins.src, Ea::None);
                        changed = true;
                    }
                }
                ins.writes().iter().for_each(|r| live.remove(r.0 as usize));
                ins.reads().iter().for_each(|r| live.add(r.0 as usize));
            }
            let mut keep = keep.into_iter();
            b.ins.retain(|_| keep.next().unwrap());
        }
        if !changed {
            return;
        }
    }
}

/// Which values are needed at the same time, and so can't share a register.
struct Graph {
    sets: Vec<Set>,
    lists: Vec<Vec<u32>>,
}

impl Graph {
    fn new(code: &Code) -> Result<Graph, Clash> {
        let len = FIRST as usize + code.regs.len();
        let mut g = Graph { sets: vec![Set::new(len); len], lists: vec![Vec::new(); len] };
        let real = |r: usize| {
            let v = Reg(r as u32);
            code.virtual_of(v).map_or(Some(v), |v| v.pin)
        };
        let mut clash = None;
        let meet = |g: &mut Graph, a: usize, b: usize, span: Span, clash: &mut Option<Clash>| {
            if a == b || code.is_address(Reg(a as u32)) != code.is_address(Reg(b as u32)) {
                return;
            }
            let (x, y) = (real(a), real(b));
            if let Some(reg) = x.filter(|_| x == y) {
                let local = |r: usize| code.virtual_of(Reg(r as u32)).and_then(|v| v.local);
                let (holds, other) = if local(b).is_some() { (local(b), local(a)) } else { (local(a), None) };
                if let Some(holds) = holds {
                    // the first in the source is the one to tell
                    if clash.as_ref().is_none_or(|c| (span.file, span.line) < (c.span.file, c.span.line)) {
                        *clash = Some(Clash { span, holds, other, reg });
                    }
                }
            }
            g.meet(a, b);
        };
        for (b, mut live) in code.blocks.iter().zip(needed_after(code)) {
            b.end_uses.iter().for_each(|r| live.add(r.0 as usize));
            for ins in b.ins.iter().rev() {
                let writes = ins.writes();
                // a move's two sides can share a register
                let from = if ins.kind == Kind::Move { ins.src.reg() } else { None };
                for w in &writes {
                    for l in live.iter().filter(|l| Some(Reg(*l as u32)) != from) {
                        meet(&mut g, w.0 as usize, l, ins.span, &mut clash);
                    }
                    writes.iter().for_each(|o| meet(&mut g, w.0 as usize, o.0 as usize, ins.span, &mut clash));
                }
                if let Kind::Asm(_, locals) = &ins.kind {
                    // the block runs with all of them
                    for (_, r) in locals {
                        SCRATCH.iter().for_each(|s| meet(&mut g, s.0 as usize, r.0 as usize, ins.span, &mut clash));
                    }
                }
                writes.iter().for_each(|r| live.remove(r.0 as usize));
                ins.reads().iter().for_each(|r| live.add(r.0 as usize));
            }
        }
        clash.map_or(Ok(g), Err)
    }

    fn meet(&mut self, a: usize, b: usize) {
        if a != b && !self.sets[a].has(b) {
            self.sets[a].add(b);
            self.sets[b].add(a);
            self.lists[a].push(b as u32);
            self.lists[b].push(a as u32);
        }
    }
}

fn root(same: &[u32], mut r: usize) -> usize {
    while same[r] as usize != r {
        r = same[r] as usize;
    }
    r
}

/// The number of registers of a value's kind; a7 is the stack.
fn colors(code: &Code, r: usize) -> usize {
    if code.is_address(Reg(r as u32)) {
        7
    } else {
        8
    }
}

/// Lets the two sides of a move share a register where that makes nothing harder.
fn join(code: &Code, mut g: Graph) -> (Graph, Vec<u32>) {
    let mut same: Vec<u32> = (0..g.lists.len() as u32).collect();
    let plain = |r: usize| code.virtual_of(Reg(r as u32)).is_some_and(|v| v.pin.is_none());
    let mut blocks: Vec<&Block> = code.blocks.iter().collect();
    blocks.sort_by_key(|b| std::cmp::Reverse(b.depth));
    for ins in blocks.iter().flat_map(|b| &b.ins).filter(|i| i.kind == Kind::Move) {
        let (Some(a), Some(b)) = (ins.src.reg(), ins.dst.reg()) else { continue };
        let (a, b) = (root(&same, a.0 as usize), root(&same, b.0 as usize));
        let kept = |r: usize| r >= FIRST as usize && code.regs[r - FIRST as usize].kept;
        if a == b || !plain(a) || !plain(b) || kept(a) || kept(b) || g.sets[a].has(b) {
            continue;
        }
        if code.is_address(Reg(a as u32)) != code.is_address(Reg(b as u32)) {
            continue;
        }
        let k = colors(code, a);
        let mut both = g.sets[a].clone();
        both.join(&g.sets[b]);
        let busy = both.iter().filter(|n| *n < FIRST as usize || root(&same, *n) == *n && g.lists[*n].len() >= k);
        if busy.count() >= k {
            continue;
        }
        let (into, gone) = (a, b);
        same[gone] = into as u32;
        for n in g.lists[gone].clone() {
            if root(&same, n as usize) == n as usize {
                g.meet(into, n as usize);
            }
        }
    }
    (g, same)
}

/// The register of each value, or the values to put on the stack; none if that would not help.
fn color(code: &Code, g: &Graph, same: &[u32]) -> Result<Vec<Reg>, Vec<Reg>> {
    let len = g.lists.len();
    let first = FIRST as usize;
    let is_root = |r: usize| same[r] as usize == r;
    // what it would cost to have a value in memory
    let mut cost = vec![0f64; len];
    let mut used = vec![false; len];
    let mut moves: Vec<Vec<usize>> = vec![Vec::new(); len];
    for b in &code.blocks {
        let weight = 10f64.powi(b.depth.min(8) as i32);
        for ins in &b.ins {
            for r in ins.reads().iter().chain(&ins.writes()) {
                let r = root(same, r.0 as usize);
                cost[r] += weight;
                used[r] = true;
            }
            if let (Kind::Move, Some(a), Some(b)) = (&ins.kind, ins.src.reg(), ins.dst.reg()) {
                let (a, b) = (root(same, a.0 as usize), root(same, b.0 as usize));
                moves[a].push(b);
                moves[b].push(a);
            }
        }
    }
    for i in first..len {
        if code.regs[i - first].kept {
            cost[root(same, i)] = f64::INFINITY;
        }
    }
    let pin = |r: usize| if r < first { Some(r) } else { code.regs[r - first].pin.map(|p| p.0 as usize) };
    let neighbours = |r: usize| g.lists[r].iter().map(|n| *n as usize).filter(|n| is_root(*n));
    let mut degree: Vec<usize> = (0..len).map(|r| neighbours(r).count()).collect();
    let mut left: Vec<usize> = (first..len).filter(|r| is_root(*r) && used[*r] && pin(*r).is_none()).collect();
    let mut removed = vec![false; len];
    let mut stack = Vec::new();
    while !left.is_empty() {
        let easy = left.iter().position(|r| degree[*r] < colors(code, *r));
        let at = easy.unwrap_or_else(|| {
            let score = |r: usize| cost[r] / degree[r] as f64;
            let order = (0..left.len()).min_by(|a, b| score(left[*a]).total_cmp(&score(left[*b])));
            order.unwrap()
        });
        let r = left.swap_remove(at);
        removed[r] = true;
        neighbours(r).for_each(|n| degree[n] = degree[n].saturating_sub(1));
        stack.push(r);
    }
    let mut colored: Vec<Option<usize>> = (0..len).map(pin).collect();
    let mut spilled = Vec::new();
    let mut hopeless = false;
    while let Some(r) = stack.pop() {
        let base = if code.is_address(Reg(r as u32)) { 8 } else { 0 };
        let mut free = [true; 16];
        neighbours(r).filter_map(|n| colored[n]).for_each(|c| free[c] = false);
        let wanted = moves[r].iter().filter_map(|m| colored[*m]).find(|c| free[*c] && (base..base + 8).contains(c));
        match wanted.filter(|c| *c != 15).or_else(|| (base..base + colors(code, r)).find(|c| free[*c])) {
            Some(c) => colored[r] = Some(c),
            None if cost[r].is_infinite() => hopeless = true,
            None => spilled.push(r),
        }
    }
    if hopeless && spilled.is_empty() {
        // make room for what can't go to memory
        let other = (first..len).filter(|r| is_root(*r) && used[*r] && pin(*r).is_none() && cost[*r].is_finite());
        match other.min_by(|a, b| cost[*a].total_cmp(&cost[*b])) {
            Some(r) => spilled.push(r),
            None => return Err(Vec::new()),
        }
    }
    if !spilled.is_empty() {
        // with everything that shares its register
        let all = (first..len).filter(|r| spilled.contains(&root(same, *r)));
        return Err(all.map(|r| Reg(r as u32)).collect());
    }
    Ok((0..len).map(|r| Reg(colored[root(same, r)].unwrap_or(0) as u32)).collect())
}

/// Puts values on the stack. Each use of one reads it there, itself or through a register of its own.
fn spill(code: &mut Code, regs: &[Reg]) {
    let mut homes: HashMap<Reg, usize> = HashMap::new();
    for r in regs {
        homes.insert(*r, code.spills);
        code.spills += 1;
    }
    for b in 0..code.blocks.len() {
        let old = std::mem::take(&mut code.blocks[b].ins);
        let mut new = Vec::with_capacity(old.len());
        for mut ins in old {
            // the low bytes of what is there
            let home = |code: &Code, r: Reg, width: Width| {
                let whole = code.virtual_of(r).unwrap().width;
                Ea::Mem(Mem::new(Base::Spill(homes[&r]), whole.bytes() as i64 - width.bytes() as i64))
            };
            use Kind::*;
            let spilled = |ea: Ea| ea.reg().filter(|r| homes.contains_key(r));
            let other_mem = ins.src.is_mem() || ins.dst.is_mem();
            if let Some(r) = spilled(ins.src) {
                let to_mem = other_mem && ins.kind != Move;
                let direct = match ins.kind {
                    Move | Insert | Add | Sub | And | Or | Cmp => true,
                    // these read a word, whatever is asked of the result
                    Mulu | Muls | Divu | Divs => ins.width >= Width::B2,
                    _ => false,
                };
                if direct && !to_mem && Some(r) != spilled(ins.dst) && ins.width <= code.virtual_of(r).unwrap().width {
                    ins.src = home(code, r, ins.width);
                }
            }
            if let Some(r) = spilled(ins.dst) {
                let whole = code.virtual_of(r).unwrap().width;
                let data = |ea: Ea| ea.reg().is_some_and(|r| !homes.contains_key(&r) && !code.is_address(r));
                let number = matches!(ins.src, Ea::Imm(_) | Ea::Address(..));
                let direct = match ins.kind {
                    Move => ins.width == whole,
                    Add | Sub | And | Or | Eor => data(ins.src) || number,
                    Cmp => number,
                    Tst | Neg | Not => true,
                    _ => false,
                };
                if direct && ins.width <= whole {
                    ins.dst = home(code, r, ins.width);
                }
            }
            // whatever is left goes through a register
            let (reads, writes) = (ins.reads(), ins.writes());
            let mut through: Vec<(Reg, Reg)> = Vec::new();
            for r in reads.iter().chain(&writes) {
                if homes.contains_key(r) && !through.iter().any(|t| t.0 == *r) {
                    let v = code.virtual_of(*r).unwrap().clone();
                    let small = code.new_reg(v.address, v.width);
                    code.regs.last_mut().unwrap().kept = true;
                    through.push((*r, small));
                }
            }
            for r in ins.regs_mut() {
                if let Some(t) = through.iter().find(|t| t.0 == *r) {
                    *r = t.1;
                }
            }
            let plain = |src: Ea, dst: Ea, width: Width| Ins {
                kind: Move,
                width,
                src,
                dst,
                uses: Vec::new(),
                defs: Vec::new(),
                span: ins.span,
                seen: false,
            };
            for (r, small) in through.iter().filter(|t| reads.contains(&t.0)) {
                let width = code.virtual_of(*r).unwrap().width;
                new.push(plain(home(code, *r, width), Ea::Reg(*small), width));
            }
            let after: Vec<Ins> = through
                .iter()
                .filter(|t| writes.contains(&t.0))
                .map(|(r, small)| {
                    let width = code.virtual_of(*r).unwrap().width;
                    plain(Ea::Reg(*small), home(code, *r, width), width)
                })
                .collect();
            new.push(ins);
            new.extend(after);
        }
        code.blocks[b].ins = new;
    }
}
