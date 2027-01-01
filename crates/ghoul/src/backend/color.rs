//! Gives values registers by colouring the graph of those needed at the same time. A backend describes
//! its function as a `Shape`, and puts in memory the values this asks for.

use crate::hir::Program;
use crate::opt::Set;
use necroassembler::{Diagnostic, Span};

/// One instruction: the values it reads and gives, by number.
#[derive(Clone, Debug, Default)]
pub struct Step {
    pub reads: Vec<u32>,
    pub writes: Vec<u32>,
    /// From one value to another, for a move.
    pub copy: Option<(u32, u32)>,
    /// Pairs that can't share a register here, whatever they are needed for after it.
    pub apart: Vec<(u32, u32)>,
    pub span: Span,
}

#[derive(Clone, Debug, Default)]
pub struct Block {
    pub steps: Vec<Step>,
    pub next: Vec<usize>,
    pub end_reads: Vec<u32>,
    /// How many loops it is in.
    pub depth: u32,
}

/// A value, or a register of the machine.
#[derive(Clone, Debug)]
pub struct Node {
    /// Values of different classes never share a register: an index in `Shape::colors`.
    pub class: usize,
    /// The register it must have. A machine's register has itself.
    pub pin: Option<u32>,
    /// The local it is.
    pub local: Option<usize>,
    /// It can't go to memory.
    pub kept: bool,
}

/// A function, for choosing registers.
pub struct Shape {
    /// The machine's registers, and then the values.
    pub nodes: Vec<Node>,
    /// How many of them are registers.
    pub first: usize,
    pub blocks: Vec<Block>,
    /// For each class, its registers in the order they are tried.
    pub colors: Vec<Vec<u32>>,
}

pub enum Fail {
    /// These values must go to memory.
    Spill(Vec<u32>),
    /// Two locals, or a local and something else, that must have the same register at the same time.
    Clash { span: Span, holds: usize, other: Option<usize>, reg: u32 },
    /// What must be in registers doesn't fit: these locals.
    TooMany(Vec<usize>),
}

/// What is needed after each block.
pub fn needed_after(s: &Shape) -> Vec<Set> {
    let mut after = vec![Set::new(s.nodes.len()); s.blocks.len()];
    let mut before = after.clone();
    let mut changed = true;
    while changed {
        changed = false;
        for (i, b) in s.blocks.iter().enumerate().rev() {
            for next in &b.next {
                after[i].join(&before[*next]);
            }
            let mut live = after[i].clone();
            b.end_reads.iter().for_each(|r| live.add(*r as usize));
            for step in b.steps.iter().rev() {
                step.writes.iter().for_each(|r| live.remove(*r as usize));
                step.reads.iter().for_each(|r| live.add(*r as usize));
            }
            changed |= before[i].join(&live);
        }
    }
    after
}

/// The register of each value.
pub fn allocate(s: &Shape) -> Result<Vec<u32>, Fail> {
    let (graph, same) = join(s, Graph::new(s)?);
    match color(s, &graph, &same) {
        Err(spilled) if spilled.is_empty() => {
            Err(Fail::TooMany(s.nodes.iter().filter(|n| n.kept).filter_map(|n| n.local).collect()))
        }
        done => done.map_err(Fail::Spill),
    }
}

/// Which values are needed at the same time, and so can't share a register.
struct Graph {
    sets: Vec<Set>,
    lists: Vec<Vec<u32>>,
}

impl Graph {
    fn new(s: &Shape) -> Result<Graph, Fail> {
        let len = s.nodes.len();
        let mut g = Graph { sets: vec![Set::new(len); len], lists: vec![Vec::new(); len] };
        // the first in the source is the one to tell
        let mut clash: Option<(Span, usize, Option<usize>, u32)> = None;
        let mut meet = |a: u32, b: u32, span: Span| {
            let (x, y) = (&s.nodes[a as usize], &s.nodes[b as usize]);
            if a == b || x.class != y.class {
                return;
            }
            if let Some(reg) = x.pin.filter(|_| x.pin == y.pin) {
                let (holds, other) = if y.local.is_some() { (y.local, x.local) } else { (x.local, None) };
                if let Some(holds) = holds {
                    if clash.as_ref().is_none_or(|c| (span.file, span.line) < (c.0.file, c.0.line)) {
                        clash = Some((span, holds, other, reg));
                    }
                }
            }
            g.meet(a as usize, b as usize);
        };
        for (b, mut live) in s.blocks.iter().zip(needed_after(s)) {
            b.end_reads.iter().for_each(|r| live.add(*r as usize));
            for step in b.steps.iter().rev() {
                // a move's two sides can share a register
                let from = step.copy.map(|c| c.0);
                for w in &step.writes {
                    for l in live.iter().filter(|l| Some(*l as u32) != from) {
                        meet(*w, l as u32, step.span);
                    }
                    step.writes.iter().for_each(|o| meet(*w, *o, step.span));
                }
                step.apart.iter().for_each(|(a, b)| meet(*a, *b, step.span));
                step.writes.iter().for_each(|r| live.remove(*r as usize));
                step.reads.iter().for_each(|r| live.add(*r as usize));
            }
        }
        match clash {
            None => Ok(g),
            Some((span, holds, other, reg)) => Err(Fail::Clash { span, holds, other, reg }),
        }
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

fn root(same: &[u32], r: u32) -> usize {
    let mut r = r as usize;
    while same[r] as usize != r {
        r = same[r] as usize;
    }
    r
}

/// The number of registers a value can have.
fn colors(s: &Shape, r: usize) -> usize {
    s.colors[s.nodes[r].class].len()
}

/// Lets the two sides of a move share a register where that makes nothing harder.
fn join(s: &Shape, mut g: Graph) -> (Graph, Vec<u32>) {
    let mut same: Vec<u32> = (0..s.nodes.len() as u32).collect();
    let plain = |r: usize| r >= s.first && s.nodes[r].pin.is_none() && !s.nodes[r].kept;
    let mut blocks: Vec<&Block> = s.blocks.iter().collect();
    blocks.sort_by_key(|b| std::cmp::Reverse(b.depth));
    for (a, b) in blocks.iter().flat_map(|b| &b.steps).filter_map(|i| i.copy) {
        let (a, b) = (root(&same, a), root(&same, b));
        if a == b || !plain(a) || !plain(b) || g.sets[a].has(b) || s.nodes[a].class != s.nodes[b].class {
            continue;
        }
        let k = colors(s, a);
        let mut both = g.sets[a].clone();
        both.join(&g.sets[b]);
        let busy = both.iter().filter(|n| *n < s.first || root(&same, *n as u32) == *n && g.lists[*n].len() >= k);
        if busy.count() >= k {
            continue;
        }
        let (into, gone) = (a, b);
        same[gone] = into as u32;
        for n in g.lists[gone].clone() {
            if root(&same, n) == n as usize {
                g.meet(into, n as usize);
            }
        }
    }
    (g, same)
}

/// The register of each value, or the values to put in memory; none if that would not help.
fn color(s: &Shape, g: &Graph, same: &[u32]) -> Result<Vec<u32>, Vec<u32>> {
    let (len, first) = (s.nodes.len(), s.first);
    let is_root = |r: usize| same[r] as usize == r;
    // what it would cost to have a value in memory
    let mut cost = vec![0f64; len];
    let mut used = vec![false; len];
    let mut moves: Vec<Vec<usize>> = vec![Vec::new(); len];
    for b in &s.blocks {
        let weight = 10f64.powi(b.depth.min(8) as i32);
        for step in &b.steps {
            for r in step.reads.iter().chain(&step.writes) {
                let r = root(same, *r);
                cost[r] += weight;
                used[r] = true;
            }
            if let Some((a, b)) = step.copy {
                let (a, b) = (root(same, a), root(same, b));
                moves[a].push(b);
                moves[b].push(a);
            }
        }
    }
    for i in (first..len).filter(|i| s.nodes[*i].kept) {
        cost[root(same, i as u32)] = f64::INFINITY;
    }
    let pin = |r: usize| s.nodes[r].pin;
    let neighbours = |r: usize| g.lists[r].iter().map(|n| *n as usize).filter(|n| is_root(*n));
    let mut degree: Vec<usize> = (0..len).map(|r| neighbours(r).count()).collect();
    let mut left: Vec<usize> = (first..len).filter(|r| is_root(*r) && used[*r] && pin(*r).is_none()).collect();
    let mut stack = Vec::new();
    while !left.is_empty() {
        let easy = left.iter().position(|r| degree[*r] < colors(s, *r));
        let at = easy.unwrap_or_else(|| {
            let score = |r: usize| cost[r] / degree[r] as f64;
            let order = (0..left.len()).min_by(|a, b| score(left[*a]).total_cmp(&score(left[*b])));
            order.unwrap()
        });
        let r = left.swap_remove(at);
        neighbours(r).for_each(|n| degree[n] = degree[n].saturating_sub(1));
        stack.push(r);
    }
    let mut colored: Vec<Option<u32>> = (0..len).map(pin).collect();
    let mut spilled = Vec::new();
    let mut hopeless = false;
    while let Some(r) = stack.pop() {
        let list = &s.colors[s.nodes[r].class];
        let mut free = vec![true; first];
        neighbours(r).filter_map(|n| colored[n]).for_each(|c| free[c as usize] = false);
        let mut wanted = moves[r].iter().filter_map(|m| colored[*m]);
        let wanted = wanted.find(|c| free[*c as usize] && list.contains(c));
        match wanted.or_else(|| list.iter().copied().find(|c| free[*c as usize])) {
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
        return Err((first as u32..len as u32).filter(|r| spilled.contains(&root(same, *r))).collect());
    }
    Ok((0..len as u32).map(|r| colored[root(same, r)].unwrap_or(0)).collect())
}

/// The error for a function whose locals can't all have their registers.
pub fn explain(p: &Program, func: usize, fail: Fail, register: &dyn Fn(u32) -> String) -> Diagnostic {
    let locals = &p.funcs[func].locals;
    let place = |l: usize| format!("{}:{}", p.files[locals[l].span.file as usize], locals[l].span.line);
    match fail {
        Fail::Clash { span, holds, other: Some(other), reg } => {
            let reg = register(reg);
            let (a, b) = (&locals[holds].name, &locals[other].name);
            let message = format!(
                "'{b}' (declared at {}) and '{a}' (declared at {}) are both in {reg}, and needed at the same time here",
                place(other),
                place(holds)
            );
            Diagnostic::error(span, message)
        }
        Fail::Clash { span, holds, other: None, reg } => {
            let reg = register(reg);
            let message =
                format!("this needs {reg}, which holds '{}' (declared at {})", locals[holds].name, place(holds));
            Diagnostic::error(span, message)
        }
        Fail::TooMany(list) => {
            let names: Vec<String> = list.iter().map(|l| format!("'{}'", locals[*l].name)).collect();
            let span = list.first().map_or(p.funcs[func].span, |l| locals[*l].span);
            let message = format!(
                "there are not enough registers for what must be in one here: {}",
                if names.is_empty() { "the pinned variables leave none to work with".into() } else { names.join(", ") }
            );
            Diagnostic::error(span, message)
        }
        Fail::Spill(_) => unreachable!("the backend puts these in memory"),
    }
}
