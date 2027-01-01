//! Gives every value a register, or a place on the stack when there are too many.

use super::ins::*;
use crate::backend::color::{self, Fail, Node, Shape, Step};
use crate::ir::Width;
use std::collections::HashMap;

/// Replaces the numbers of the values with registers.
pub fn allocate(code: &mut Code) -> Result<(), Fail> {
    loop {
        remove_unused(code);
        match color::allocate(&shape(code)) {
            Ok(regs) => {
                for b in &mut code.blocks {
                    for r in b.ins.iter_mut().flat_map(|i| i.regs_mut()) {
                        *r = Reg(regs[r.0 as usize]);
                    }
                    if let End::Branch { a, b, .. } = &mut b.end {
                        (*a, *b) = (Reg(regs[a.0 as usize]), Reg(regs[b.0 as usize]));
                    }
                }
                return Ok(());
            }
            Err(Fail::Spill(spilled)) => spill(code, &spilled.into_iter().map(Reg).collect::<Vec<_>>()),
            Err(fail) => return Err(fail),
        }
    }
}

fn shape(code: &Code) -> Shape {
    let numbers = |regs: Vec<Reg>| regs.into_iter().map(|r| r.0).collect();
    let real = (0..FIRST).map(|r| Node { class: 0, pin: Some(r), local: None, kept: false });
    let value = |v: &Virtual| Node { class: 0, pin: v.pin.map(|p| p.0), local: v.local, kept: v.kept };
    let step = |ins: &Ins| Step {
        reads: numbers(ins.reads()),
        writes: numbers(ins.writes()),
        copy: match (&ins.kind, ins.a, ins.dst) {
            (Kind::Move, Opnd::Reg(a), Some(b)) if a != ZERO => Some((a.0, b.0)),
            _ => None,
        },
        // the block runs with all of them
        apart: match &ins.kind {
            Kind::Asm(_, locals) => locals.iter().flat_map(|l| SCRATCH.iter().map(|s| (s.0, l.1 .0))).collect(),
            // it reads where to end after all the rest
            Kind::Copy(_) => ins.a.reg().into_iter().flat_map(|e| ins.defs.iter().map(move |d| (e.0, d.0))).collect(),
            _ => Vec::new(),
        },
        span: ins.span,
    };
    let blocks = code.blocks.iter().map(|b| color::Block {
        steps: b.ins.iter().map(step).collect(),
        next: match b.end {
            End::Jump(to) => vec![to],
            End::Branch { yes, no, .. } => vec![yes, no],
            End::Return => Vec::new(),
        },
        end_reads: numbers(b.end_reads()),
        depth: b.depth,
    });
    // what a function may change comes first: the others cost a save. `t` before `a` and `v`, which calls
    // need themselves
    let order = (8..16).chain(24..26).chain(2..8);
    Shape {
        nodes: real.chain(code.regs.iter().map(value)).collect(),
        first: FIRST as usize,
        blocks: blocks.collect(),
        colors: vec![order.chain(KEPT.map(|r| r.0)).collect()],
    }
}

/// Drops instructions that only give a value nobody reads.
fn remove_unused(code: &mut Code) {
    loop {
        let after = color::needed_after(&shape(code));
        let mut changed = false;
        for (b, mut live) in code.blocks.iter_mut().zip(after) {
            b.end_reads().iter().for_each(|r| live.add(r.0 as usize));
            let mut keep = vec![true; b.ins.len()];
            for (n, ins) in b.ins.iter().enumerate().rev() {
                let special =
                    matches!(ins.kind, Kind::Fresh | Kind::Copy(_) | Kind::Call(_) | Kind::Asm(..)) || ins.seen;
                if !special && ins.dst.is_some_and(|r| !r.is_real() && !live.has(r.0 as usize)) {
                    keep[n] = false;
                    changed = true;
                    continue;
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

/// Takes values out of their registers. Each use of one gets it in a register of its own, from the stack,
/// or worked out again if it is a constant.
fn spill(code: &mut Code, regs: &[Reg]) {
    let mut homes: HashMap<Reg, Result<Mem, Kind>> = HashMap::new();
    for r in regs {
        let home = match &code.virtual_of(*r).unwrap().constant {
            Some(k) => Err(k.clone()),
            None => {
                code.spills += 1;
                Ok(Mem { base: Base::Spill(code.spills - 1), offset: 0 })
            }
        };
        homes.insert(*r, home);
    }
    let get = |home: &Result<Mem, Kind>, to: Reg, span| match home {
        Ok(m) => {
            let kind = Kind::Load { width: Width::B4, signed: true };
            Ins { mem: Some(*m), ..Ins::new(kind, Some(to), Opnd::None, Opnd::None, span) }
        }
        Err(k) => Ins::new(k.clone(), Some(to), Opnd::None, Opnd::None, span),
    };
    for b in 0..code.blocks.len() {
        let old = std::mem::take(&mut code.blocks[b].ins);
        let mut new = Vec::with_capacity(old.len());
        for mut ins in old {
            let (reads, writes) = (ins.reads(), ins.writes());
            let mut through: Vec<(Reg, Reg)> = Vec::new();
            for r in reads.iter().chain(&writes) {
                if homes.contains_key(r) && !through.iter().any(|t| t.0 == *r) {
                    let small = code.new_reg();
                    code.regs.last_mut().unwrap().kept = true;
                    through.push((*r, small));
                }
            }
            if ins.kind.is_constant() && writes.iter().any(|r| matches!(homes.get(r), Some(Err(_)))) {
                continue;
            }
            for r in ins.regs_mut() {
                if let Some(t) = through.iter().find(|t| t.0 == *r) {
                    *r = t.1;
                }
            }
            let span = ins.span;
            new.extend(through.iter().filter(|t| reads.contains(&t.0)).map(|(r, t)| get(&homes[r], *t, span)));
            new.push(ins);
            for (r, t) in through.iter().filter(|t| writes.contains(&t.0)) {
                let Ok(m) = homes[r] else { continue };
                let store = Ins::new(Kind::Store(Width::B4), None, Opnd::Reg(*t), Opnd::None, span);
                new.push(Ins { mem: Some(m), ..store });
            }
        }
        let (mut end, span) = (code.blocks[b].end, code.blocks[b].end_span);
        if let End::Branch { a, b, .. } = &mut end {
            let same = a == b;
            for r in [&mut *a, &mut *b] {
                if let Some(home) = homes.get(r) {
                    let small = code.new_reg();
                    code.regs.last_mut().unwrap().kept = true;
                    new.push(get(home, small, span));
                    *r = small;
                }
            }
            if same {
                *b = *a;
            }
        }
        code.blocks[b].ins = new;
        code.blocks[b].end = end;
    }
}
