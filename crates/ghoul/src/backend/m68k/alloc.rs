//! Gives every value a data or an address register, or a place on the stack when there are too many.

use super::ins::*;
use crate::backend::color::{self, Fail, Node, Shape, Step};
use crate::ir::Width;
use necroassembler::{Diagnostic, Span};
use std::collections::HashMap;

/// Replaces the numbers of the values with registers. The error is about a local, by number.
pub fn allocate(code: &mut Code, error: &dyn Fn(Problem) -> Diagnostic) -> Result<(), Diagnostic> {
    loop {
        remove_unused(code);
        match color::allocate(&shape(code)) {
            Ok(regs) => {
                for b in &mut code.blocks {
                    for r in b.ins.iter_mut().flat_map(|i| i.regs_mut()) {
                        *r = Reg(regs[r.0 as usize]);
                    }
                }
                return Ok(());
            }
            Err(Fail::Clash { span, holds, other, reg }) => {
                return Err(error(Problem::Clash { span, holds, other, reg: Reg(reg) }));
            }
            Err(Fail::TooMany) => {
                let kept = code.regs.iter().filter(|v| v.kept && v.local.is_some());
                let locals: Vec<usize> = kept.filter_map(|v| v.local).collect();
                return Err(error(Problem::TooMany { locals }));
            }
            Err(Fail::Spill(spilled)) => spill(code, &spilled.into_iter().map(Reg).collect::<Vec<_>>()),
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

/// Data registers are one class and address registers, but for the stack's, the other.
fn shape(code: &Code) -> Shape {
    let numbers = |regs: Vec<Reg>| regs.into_iter().map(|r| r.0).collect();
    let real = (0..FIRST).map(|r| Node { class: (r >= 8) as usize, pin: Some(r), local: None, kept: false });
    let values = code.regs.iter().map(|v| Node {
        class: v.address as usize,
        pin: v.pin.map(|p| p.0),
        local: v.local,
        kept: v.kept,
    });
    let step = |ins: &Ins| Step {
        reads: numbers(ins.reads()),
        writes: numbers(ins.writes()),
        copy: if ins.kind == Kind::Move { ins.src.reg().zip(ins.dst.reg()).map(|(a, b)| (a.0, b.0)) } else { None },
        // the block runs with all of them
        apart: match &ins.kind {
            Kind::Asm(_, locals) => locals.iter().flat_map(|l| SCRATCH.iter().map(|s| (s.0, l.1 .0))).collect(),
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
        end_reads: numbers(b.end_uses.clone()),
        depth: b.depth,
    });
    Shape {
        nodes: real.chain(values).collect(),
        first: FIRST as usize,
        blocks: blocks.collect(),
        colors: vec![(0..8).collect(), (8..15).collect()],
    }
}

/// Drops instructions that only give a value nobody reads.
fn remove_unused(code: &mut Code) {
    loop {
        let after = color::needed_after(&shape(code));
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
