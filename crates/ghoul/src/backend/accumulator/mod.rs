//! What the CPUs with an accumulator and two index registers have in common. Their values live in memory at
//! fixed addresses, the quickest first, and a few in the registers.

pub mod alloc;
pub mod code;
pub mod live;
pub mod prepare;

use self::code::*;
use self::prepare::Prepared;
use crate::hir::Program;
use crate::ir::Temp;
use crate::opt::Set;
use necroassembler::{Diagnostic, Span};

/// Two values that must have the same register at the same time.
pub struct Clash {
    span: Span,
    /// The value that is there, and the one that needs its register, if that is a local too.
    holds: Temp,
    other: Option<Temp>,
    reg: Reg,
}

/// Finds where something changes a register that holds a pinned value which is needed later.
pub fn clash<I: Step>(code: &Code<I>, pins: &[Option<Reg>]) -> Option<Clash> {
    let n = pins.len();
    let step = |live: &mut Set, ins: &I| {
        ins.pins().iter().filter(|x| x.1).for_each(|x| live.remove(x.0 .0 as usize));
        ins.pins().iter().filter(|x| !x.1).for_each(|x| live.add(x.0 .0 as usize));
    };
    let mut before = vec![Set::new(n); code.blocks.len()];
    let after = |before: &[Set], b: &Block<I>| {
        let mut live = Set::new(n);
        b.end.next().for_each(|next| {
            live.join(&before[next]);
        });
        live
    };
    let mut changed = true;
    while changed {
        changed = false;
        for (i, b) in code.blocks.iter().enumerate().rev() {
            let mut live = after(&before, b);
            b.ins.iter().rev().for_each(|ins| step(&mut live, ins));
            changed |= before[i].join(&live);
        }
    }
    for b in &code.blocks {
        let mut live = after(&before, b);
        for ins in b.ins.iter().rev() {
            let gives = |t: usize| ins.pins().iter().any(|x| x.1 && x.0 .0 as usize == t);
            for t in live.iter().filter(|t| !gives(*t)) {
                let reg = pins[t].expect("only pinned values are marked");
                let other = ins.pins().iter().find(|x| x.1 && pins[x.0 .0 as usize] == Some(reg)).map(|x| x.0);
                if other.is_some() || ins.writes() & reg.bit() != 0 {
                    return Some(Clash { span: ins.span(), holds: Temp(t as u32), other, reg });
                }
            }
            step(&mut live, ins);
        }
    }
    None
}

pub fn explain(p: &Program, pre: &Prepared, c: &Clash) -> Diagnostic {
    let local = |t: Temp| {
        let l = pre.f.temps[t.0 as usize].local.expect("only locals are pinned");
        let l = &p.funcs[pre.f.func].locals[l];
        (&l.name, format!("{}:{}", p.files[l.span.file as usize], l.span.line))
    };
    let (holds, at) = local(c.holds);
    let reg = c.reg.text().to_ascii_lowercase();
    let message = match c.other.map(local) {
        Some((name, place)) => format!(
            "'{name}' (declared at {place}) and '{holds}' (declared at {at}) are both in {reg}, and needed at the \
             same time here"
        ),
        None => format!("this needs {reg}, which holds '{holds}' (declared at {at})"),
    };
    Diagnostic::error(c.span, message)
}

/// The registers a function changes.
pub fn changes<I: Step>(code: &Code<I>) -> u8 {
    code.blocks.iter().flat_map(|b| &b.ins).fold(0, |m, i: &I| m | i.writes()) & ALL_REGS
}

/// The level of interrupt each function runs at; 0 for `main` and what it calls.
pub fn levels(p: &Program) -> Vec<u8> {
    let mut levels: Vec<u8> = p.funcs.iter().map(|f| f.vector.map_or(0, |v| v.level)).collect();
    for f in alloc::order(p).into_iter().rev() {
        for g in &p.funcs[f].calls {
            if p.funcs[*g].vector.is_none() {
                levels[*g] = levels[*g].max(levels[f]);
            }
        }
    }
    levels
}

pub fn after_level(level: u8) -> &'static str {
    match level {
        0 => "",
        7 => "_nmi",
        _ => "_irq",
    }
}
