//! The SM83 of the Game Boy: registers for values, then instructions, then text.

mod alloc;
mod ins;
mod passes;
mod program;
mod runtime;
mod select;
#[cfg(test)]
pub mod tests;

pub use program::program;

use self::alloc::{Loc, Ret, Signature};
use self::ins::*;
use self::runtime::Routine;
use super::accumulator::alloc::{self as memory, Input, Layout, Spot};
use super::accumulator::prepare::Prepared;
use super::accumulator::{after_level, levels};
use crate::emit::Emitter;
use crate::hir::{Program, Symbol};
use crate::target::Access;
use necroassembler::Diagnostic;
use std::collections::{BTreeSet, HashMap};

/// The bytes of the stack that are left for `asm` blocks.
const FOR_ASM: u32 = 64;

/// Everything the text is written from.
struct Built<'a> {
    p: &'a Program,
    prepared: Vec<Option<Prepared>>,
    code: Vec<Option<Code>>,
    layout: Layout,
    names: HashMap<Home, String>,
    /// The compiler's own routines that are used, with the level of interrupt each is for.
    routines: BTreeSet<(u8, Routine)>,
    routine_names: HashMap<(u8, u32), String>,
}

/// The registers a function changes.
fn changes(code: &Code) -> u16 {
    code.blocks.iter().flat_map(|b| &b.ins).fold(0, |m, i| m | i.effects().1) & ALL
}

/// The deepest the stack gets below `f`, in bytes, `asm` blocks aside.
fn stack(code: &[Option<Code>], routines: &BTreeSet<(u8, Routine)>, f: usize) -> u32 {
    let Some(c) = &code[f] else { return 0 };
    let mut most = 0;
    for b in &c.blocks {
        let mut deep = 0;
        for ins in &b.ins {
            let more = match &ins.word {
                Word::Push(_) => {
                    deep += 2;
                    0
                }
                Word::Pop(_) => {
                    deep -= 2;
                    0
                }
                Word::Call(c) => match c.runs {
                    Runs::Own(_, n) => 2 + routines.iter().find(|r| r.1 as u32 == n).map_or(0, |r| r.1.stack()),
                    _ => c.funcs.iter().map(|g| 2 + stack(code, routines, *g)).max().unwrap_or(0),
                },
                _ => 0,
            };
            most = most.max(deep + more);
        }
    }
    most
}

/// Compiles every function and gives everything its address.
fn build<'a>(
    p: &'a Program,
    code: &[Option<crate::ir::Function>],
    e: &mut Emitter,
) -> Result<Built<'a>, Vec<Diagnostic>> {
    let prepared: Vec<Option<Prepared>> =
        code.iter().map(|f| f.as_ref().map(|f| Prepared::plain(p, f.clone()))).collect();
    let levels = levels(p);
    let n = p.funcs.len();
    let (mut changed, mut signatures) = (vec![0; n], vec![None; n]);
    let mut done: Vec<Option<Code>> = vec![None; n];
    let mut routines = BTreeSet::new();
    let mut errors = Vec::new();
    for f in memory::order(p) {
        let Some(pre) = &prepared[f] else { continue };
        let func = &p.funcs[f];
        let after = alloc::needed(&pre.f);
        let cx = select::Context { p, changes: &changed, signatures: &signatures, levels: &levels };
        let loc = match alloc::allocate(&cx, &pre.f, &after) {
            Ok(loc) => loc,
            Err(d) => {
                errors.push(d);
                // its callers need to know how it is called
                vec![Loc::Memory; pre.f.temps.len()]
            }
        };
        signatures[f] = Some(Signature {
            params: pre.f.params.iter().map(|t| loc[t.0 as usize]).collect(),
            temps: pre.f.params.clone(),
            ret: Ret(func.ret_pin.as_deref().map(Loc::parse)),
            width: func.ret.as_ref().map(|ty| crate::ir::Width::of(p.size(ty))),
        });
        let cx = select::Context { p, changes: &changed, signatures: &signatures, levels: &levels };
        let (mut code, own) = select::select(&cx, &pre.f, loc, after);
        routines.extend(own);
        passes::tidy(&mut code);
        changed[f] = changes(&code);
        done[f] = Some(code);
    }
    if !errors.is_empty() {
        errors.sort_by_key(|e| (e.span.file, e.span.line, e.span.col));
        return Err(errors);
    }
    // a handler comes on top of whatever `main` is at, and never on another
    let handlers = (0..n).filter(|f| p.funcs[*f].vector.is_some());
    let handler = handlers.map(|f| 10 + stack(&done, &routines, f)).max().unwrap_or(0);
    let stack = stack(&done, &routines, p.main) + handler + FOR_ASM;
    let layout = memory::allocate(&Input { p, prepared: &prepared, code: &done, levels: &levels, stack })?;
    let mut b =
        Built { p, prepared, code: done, layout, names: HashMap::new(), routines, routine_names: HashMap::new() };
    b.name(e);
    Ok(b)
}

/// Where a function goes at the end of a block, with how far that is.
#[derive(Clone, Copy, PartialEq)]
enum Go {
    /// To the next block.
    On,
    To(usize),
    /// Back to the caller, without a jump.
    Back,
}

impl Built<'_> {
    fn name(&mut self, e: &mut Emitter) {
        let mut homes: Vec<Home> = self.layout.homes.keys().copied().collect();
        homes.sort();
        for h in homes {
            let own = |f: usize, what: String| format!("{}_{what}", self.p.funcs[f].name);
            let local = |f: usize, l: usize| own(f, self.p.funcs[f].locals[l].name.clone());
            let name = match h {
                Home::Temp(f, t) => {
                    let l = self.prepared[f].as_ref().unwrap().f.temps[t as usize].local;
                    l.map_or_else(|| own(f, format!("t{t}")), |l| local(f, l))
                }
                Home::Slot(f, s) => {
                    let l = self.prepared[f].as_ref().unwrap().f.slots[s].local;
                    l.map_or_else(|| own(f, format!("m{s}")), |l| local(f, l))
                }
                Home::Result(f) => own(f, "result".into()),
                Home::Math(level, n) => format!("{}{}", runtime::PARTS[n as usize], after_level(level)),
            };
            self.names.insert(h, e.unique(&name));
        }
        for (level, r) in &self.routines {
            let name = e.unique(&format!("{}{}", r.name(), after_level(*level)));
            self.routine_names.insert((*level, *r as u32), name);
        }
    }

    /// The text of an address, and true if the short instructions reach it.
    fn address(&self, e: &Emitter, at: At, access: Option<Access>) -> (String, bool) {
        let high = |spot: Spot, n: i64| matches!(spot, Spot::At(at) if at as i64 + n >= 0xFF00);
        match at {
            At::Symbol(s, n) => {
                let high = matches!(s, SymbolKey::Var(v) if high(self.layout.vars[v], n));
                (e.symbol(s.into(), n), high)
            }
            At::Home(h, 0) => (self.names[&h].clone(), high(self.layout.homes[&h], 0)),
            At::Home(h, n) => (format!("{}{n:+}", self.names[&h]), high(self.layout.homes[&h], n)),
            At::Fixed(at) => {
                // by the name of the variable placed there, or of the machine's register
                let of = |v: &crate::hir::Var| v.at.is_some_and(|a| (a..a + self.p.size(&v.ty) as i64).contains(&at));
                let text = match self.p.vars.iter().position(of) {
                    Some(i) => e.symbol(Symbol::Var(i), at - self.p.vars[i].at.unwrap()),
                    None => e.fixed_for(at, access),
                };
                (text, at >= 0xFF00)
            }
        }
    }

    fn arg(&self, e: &Emitter, x: Arg, access: Access) -> String {
        let wide = |a: String| if a.contains(['+', '-']) { format!("({a})") } else { a };
        let number = |n: u8| if n < 10 { n.to_string() } else { format!("${n:02X}") };
        match x {
            Arg::R(r) => r.text().into(),
            Arg::Imm(Imm::Num(n)) => number(n),
            Arg::Imm(Imm::Low(a)) => format!("<{}", wide(self.address(e, a, None).0)),
            Arg::Imm(Imm::High(a)) => format!(">{}", wide(self.address(e, a, None).0)),
            Arg::Hl => "(HL)".into(),
            Arg::HlUp => "(HL+)".into(),
            Arg::Pair(p) => format!("({})", p.text()),
            Arg::Mem(a) => format!("({})", self.address(e, a, Some(access)).0),
        }
    }

    /// The bytes of an instruction at most.
    fn bytes(&self, e: &Emitter, ins: &Ins) -> u32 {
        let number = |x: &Arg| matches!(x, Arg::Imm(_)) as u32;
        match &ins.word {
            Word::Ld(Arg::Mem(a), _) | Word::Ld(_, Arg::Mem(a)) => 3 - self.address(e, *a, None).1 as u32,
            Word::Ld(_, x) | Word::Alu(_, x) => 1 + number(x),
            Word::Set16(..) => 3,
            Word::Turn(..) | Word::Bit(..) | Word::Res(..) | Word::Set(..) => 2,
            Word::Flag(_) => 5,
            Word::Call(c) => match c.runs {
                Runs::Asm(block) => self.asm_size(block).unwrap_or(1000),
                _ => 3,
            },
            _ => 1,
        }
    }

    /// What a block of `asm` can take, or None if its directives could give any number of bytes.
    fn asm_size(&self, block: usize) -> Option<u32> {
        let text = &self.p.asms[block].text.text;
        let own = |l: &str| l.split(';').next().unwrap_or_default().to_string();
        let lines: Vec<String> = text.lines().map(own).filter(|l| !l.trim().is_empty()).collect();
        // a jump to a local label has a word with a dot too, but not at its start
        let directive = |l: &String| {
            let mut words = l.split_whitespace();
            let first = words.next().unwrap_or_default();
            let first = if first.ends_with(':') { words.next().unwrap_or_default() } else { first };
            first.starts_with('.') && !first.contains(':')
        };
        (!lines.iter().any(directive)).then_some(3 * lines.len() as u32)
    }

    /// Writes a function.
    fn function(&self, func: usize, e: &mut Emitter) {
        let code = self.code[func].as_ref().expect("a function that is used");
        let f = &self.p.funcs[func];
        e.function(func);
        e.at(f.span);
        let handler = f.vector.is_some();
        let mut saved: Vec<&str> = Vec::new();
        if handler {
            let all = code.blocks.iter().flat_map(|b| &b.ins).fold(0, |m, i| m | i.effects().1);
            let pairs = [(R::A.bit() | C | Z, "AF"), (Pair::BC.bits(), "BC"), (Pair::DE.bits(), "DE")];
            let pairs = pairs.into_iter().chain([(Pair::HL.bits(), "HL")]);
            saved = pairs.filter(|p| all & p.0 != 0).map(|p| p.1).collect();
            saved.iter().for_each(|p| e.ins("PUSH", p));
        }
        // a block that only returns is as short as a jump to it
        let back = |b: usize| !handler && code.blocks[b].ins.is_empty() && code.blocks[b].end == End::Return;
        let go = |from: usize, to: usize| {
            if back(to) {
                Go::Back
            } else if to == from + 1 {
                Go::On
            } else {
                Go::To(to)
            }
        };
        // where each block goes: first if the condition holds, and then otherwise
        let ends: Vec<(Option<(Cc, Go)>, Option<Go>)> = (0..code.blocks.len())
            .map(|i| match code.blocks[i].end {
                End::Return => (None, None),
                End::Jump(to) => (None, Some(go(i, to))),
                End::Branch { cc, yes, no } => {
                    let (a, b) = (go(i, yes), go(i, no));
                    if a == Go::On {
                        (Some((cc.opposite(), b)), Some(a))
                    } else {
                        (Some((cc, a)), Some(b))
                    }
                }
            })
            .collect();
        let used = |b: usize| ends.iter().any(|x| x.0.is_some_and(|x| x.1 == Go::To(b)) || x.1 == Some(Go::To(b)));
        let mut n = 0;
        let mut next = || {
            n += 1;
            format!(".L{n}")
        };
        let labels: Vec<String> = (0..ends.len()).map(|b| if used(b) { next() } else { String::new() }).collect();
        let near = self.near(e, code, &ends, 1 + saved.len() as u32);
        // a block that is only returned to from elsewhere is not written
        let reached = |b: usize| b == 0 || used(b) || ends[b - 1].1 == Some(Go::On) || !back(b);
        for (i, b) in code.blocks.iter().enumerate() {
            if !reached(i) {
                continue;
            }
            if used(i) {
                e.label(&labels[i]);
            }
            // the last function called can return for this one
            let calls = |ins: &Ins| matches!(&ins.word, Word::Call(c) if !matches!(c.runs, Runs::Asm(_)));
            let leaves = b.end == End::Return || ends[i] == (None, Some(Go::Back));
            let goes_on = leaves && !handler && b.ins.last().is_some_and(calls);
            for (k, ins) in b.ins.iter().enumerate() {
                let last = goes_on && k + 1 == b.ins.len();
                self.one(ins, func, e, if last { "JP" } else { "CALL" }, &mut next);
            }
            if goes_on {
                continue;
            }
            let (first, then) = ends[i];
            if first.is_some() || then != Some(Go::On) {
                e.at(b.end_span);
            }
            let jump = |k: usize| if near[i][k] { "JR" } else { "JP" };
            if let Some((cc, to)) = first {
                match to {
                    Go::Back => e.ins("RET", condition(cc)),
                    Go::To(to) => e.ins(jump(0), &format!("{},{}", condition(cc), labels[to])),
                    Go::On => {}
                }
            }
            match then {
                Some(Go::On) => {}
                Some(Go::Back) => e.ins("RET", ""),
                Some(Go::To(to)) => e.ins(jump(1), &labels[to]),
                None => {
                    saved.iter().rev().for_each(|p| e.ins("POP", p));
                    e.ins(if handler { "RETI" } else { "RET" }, "");
                }
            }
        }
    }

    /// For both jumps of each block, whether the short one reaches.
    fn near(&self, e: &Emitter, code: &Code, ends: &[(Option<(Cc, Go)>, Option<Go>)], leave: u32) -> Vec<[bool; 2]> {
        let sizes: Vec<u32> = code.blocks.iter().map(|b| b.ins.iter().map(|i| self.bytes(e, i)).sum()).collect();
        let mut near = vec![[true; 2]; ends.len()];
        loop {
            let mut at = 0;
            let (mut starts, mut jumps) = (Vec::new(), Vec::new());
            for (i, (first, then)) in ends.iter().enumerate() {
                starts.push(at);
                at += sizes[i];
                let size = |go: Go, near: bool| match go {
                    Go::On => 0,
                    Go::Back => 1,
                    Go::To(_) => 3 - near as u32,
                };
                at += first.map_or(0, |x| size(x.1, near[i][0]));
                let one = at;
                at += then.map_or(leave, |x| size(x, near[i][1]));
                jumps.push([one, at]);
            }
            let mut changed = false;
            for (i, (first, then)) in ends.iter().enumerate() {
                for (k, go) in [first.map(|x| x.1), *then].into_iter().enumerate() {
                    let Some(Go::To(to)) = go else { continue };
                    let by = starts[to] as i64 - jumps[i][k] as i64;
                    if near[i][k] && !(-128..=127).contains(&by) {
                        near[i][k] = false;
                        changed = true;
                    }
                }
            }
            if !changed {
                return near;
            }
        }
    }

    fn one(&self, ins: &Ins, func: usize, e: &mut Emitter, call: &str, label: &mut dyn FnMut() -> String) {
        if let Word::Call(c) = &ins.word {
            match c.runs {
                Runs::Func(g) => {
                    e.at(ins.span);
                    let name = e.symbol(Symbol::Func(g), 0);
                    e.ins(call, &name);
                }
                Runs::Own(level, n) => {
                    e.at(ins.span);
                    e.ins(call, &self.routine_names[&(level, n)]);
                }
                Runs::Asm(block) => e.asm(block, &|l| self.asm_local(func, l)),
                Runs::Routine(..) => unreachable!("a routine of other CPUs"),
            }
            return;
        }
        e.at(ins.span);
        let (word, text) = match &ins.word {
            Word::Ld(to, from) => {
                let high = |x: &Arg| matches!(x, Arg::Mem(a) if self.address(e, *a, None).1);
                let word = if high(to) || high(from) { "LDH" } else { "LD" };
                (word, format!("{},{}", self.arg(e, *to, Access::Write), self.arg(e, *from, Access::Read)))
            }
            Word::Set16(p, at) => {
                let text = match at {
                    At::Fixed(n @ 0..=9) => n.to_string(),
                    at => self.address(e, *at, None).0,
                };
                ("LD", format!("{},{text}", p.text()))
            }
            Word::Alu(op, x) => {
                let x = self.arg(e, *x, Access::Read);
                match op {
                    Alu::Add => ("ADD", format!("A,{x}")),
                    Alu::Adc => ("ADC", format!("A,{x}")),
                    Alu::Sbc => ("SBC", format!("A,{x}")),
                    Alu::Sub => ("SUB", x),
                    Alu::And => ("AND", x),
                    Alu::Xor => ("XOR", x),
                    Alu::Or => ("OR", x),
                    Alu::Cp => ("CP", x),
                }
            }
            Word::Inc(x) => ("INC", self.arg(e, *x, Access::Both)),
            Word::Dec(x) => ("DEC", self.arg(e, *x, Access::Both)),
            Word::Inc16(p) => ("INC", p.text().into()),
            Word::Dec16(p) => ("DEC", p.text().into()),
            Word::AddHl(p) => ("ADD", format!("HL,{}", p.text())),
            Word::Turn(t, x) => (["RL", "RR", "SLA", "SRA", "SWAP", "SRL"][*t as usize], self.arg(e, *x, Access::Both)),
            Word::Rla => ("RLA", String::new()),
            Word::Rra => ("RRA", String::new()),
            Word::Bit(n, x) => ("BIT", format!("{n},{}", self.arg(e, *x, Access::Read))),
            Word::Res(n, x) => ("RES", format!("{n},{}", self.arg(e, *x, Access::Both))),
            Word::Set(n, x) => ("SET", format!("{n},{}", self.arg(e, *x, Access::Both))),
            Word::Cpl => ("CPL", String::new()),
            Word::Push(p) => ("PUSH", p.text().into()),
            Word::Pop(p) => ("POP", p.text().into()),
            Word::Flag(cc) => return flag(*cc, e, label),
            Word::Call(_) => unreachable!("written already"),
        };
        e.ins(word, &text);
    }

    fn asm_local(&self, func: usize, local: usize) -> String {
        let f = &self.prepared[func].as_ref().unwrap().f;
        let home = match f.slots.iter().position(|s| s.local == Some(local)) {
            Some(s) => Home::Slot(func, s),
            None => {
                let t = f.temps.iter().position(|t| t.kept && t.local == Some(local));
                Home::Temp(func, t.expect("asm keeps the locals it names") as u32)
            }
        };
        self.names[&home].clone()
    }
}

fn condition(cc: Cc) -> &'static str {
    match cc {
        Cc::Eq => "Z",
        Cc::Ne => "NZ",
        Cc::Cs => "C",
        Cc::Cc => "NC",
        _ => unreachable!("this CPU has no others"),
    }
}

/// 1 in A if the condition holds, and 0 if not.
fn flag(cc: Cc, e: &mut Emitter, label: &mut dyn FnMut() -> String) {
    match cc {
        Cc::Cs | Cc::Cc => {
            if cc == Cc::Cc {
                e.ins("CCF", "");
            }
            e.ins("LD", "A,0");
            e.ins("RLA", "");
        }
        _ => {
            let over = label();
            e.ins("LD", if cc == Cc::Eq { "A,1" } else { "A,0" });
            e.ins("JR", &format!("Z,{over}"));
            if cc == Cc::Eq {
                e.ins("XOR", "A");
            } else {
                e.ins("INC", "A");
            }
            e.label(&over);
        }
    }
}
