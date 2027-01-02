//! The 65816 of the Super Nintendo: instructions on 16 bits at a time, or 8 where a byte has to stay on
//! its own, then registers and addresses, then text.

mod demand;
mod ins;
mod passes;
mod program;
mod runtime;
mod select;
#[cfg(test)]
pub mod tests;

pub use program::program;

use self::demand::Demand;
use self::ins::*;
use super::accumulator::alloc::{self, Input, Layout};
use super::accumulator::prepare::{self, Prepared};
use super::accumulator::{after_level, changes, clash, explain, levels};
use crate::emit::Emitter;
use crate::hir::{Program, Symbol};
use crate::ir::Width;
use crate::target::Access;
use necroassembler::Diagnostic;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};

/// How many values are tried in X and Y, in each function.
const TRIED: usize = 10;

/// A function's code, with the blocks that start with A 8 bits wide.
struct Done {
    code: Code,
    modes: Vec<bool>,
    cost: (u64, usize),
}

fn finish(p: &Program, mut code: Code) -> Done {
    passes::tidy(&mut code);
    let modes = passes::modes(&mut code);
    let mut cost = passes::cost(&code, &modes);
    if p.funcs[code.func].vector.is_some() {
        cost.0 += 9 * changes(&code).count_ones() as u64;
    }
    Done { code, modes, cost }
}

/// Chooses a function's instructions, and which values stay in X and Y all along.
fn function(cx: &select::Context, func: usize) -> Result<Done, Diagnostic> {
    let pre = cx.prepared[func].as_ref().expect("a function that is used");
    let demand = Demand::new(cx.p, pre);
    let mut pins = pre.pins.clone();
    let code = select::select(cx, &demand, func, pins.clone());
    if let Some(c) = clash(&code, &pins) {
        return Err(explain(cx.p, pre, &c));
    }
    let mut best = finish(cx.p, code);
    // the values that are used most
    let mut weights = vec![0u64; pre.f.temps.len()];
    for b in &best.code.blocks {
        for ins in &b.ins {
            let used = ins.unit().map(|x| x.0).or(ins.pointer().map(|x| x.0));
            if let Some(Home::Temp(f, t)) = used {
                if f == func && (t as usize) < weights.len() {
                    weights[t as usize] += 8u64.pow(b.depth.min(8));
                }
            }
        }
    }
    let able = |t: usize| {
        let info = &pre.f.temps[t];
        let there = pre.folded[t].is_none() && pre.sunk[t].is_none() && pre.pins[t].is_none();
        info.width != Width::B4 && !info.kept && !pre.zero_page[t] && there && weights[t] > 0
    };
    let mut list: Vec<usize> = (0..weights.len()).filter(|t| able(*t)).collect();
    list.sort_by_key(|t| std::cmp::Reverse(weights[*t]));
    for t in list.into_iter().take(TRIED) {
        for r in [Reg::X, Reg::Y] {
            let mut with = pins.clone();
            with[t] = Some(r);
            let code = select::select(cx, &demand, func, with.clone());
            if clash(&code, &with).is_some() {
                continue;
            }
            let new = finish(cx.p, code);
            if new.cost < best.cost {
                (best, pins) = (new, with);
            }
        }
    }
    Ok(best)
}

/// Everything the text is written from.
struct Built<'a> {
    p: &'a Program,
    prepared: Vec<Option<Prepared>>,
    code: Vec<Option<Code>>,
    modes: Vec<Vec<bool>>,
    layout: Layout,
    names: HashMap<Home, String>,
    /// The compiler's own routines that are used, with the level of interrupt each is for.
    routines: BTreeSet<(u8, Routine)>,
    routine_names: HashMap<(u8, Routine), String>,
    /// True while the assembler takes A to be 8 bits wide, which it follows from one line to the next.
    narrow: Cell<bool>,
}

/// The registers a handler saves, with the instructions for it.
const SAVES: [(&str, &str, Reg); 3] = [("PHA", "PLA", Reg::A), ("PHX", "PLX", Reg::X), ("PHY", "PLY", Reg::Y)];

/// The deepest the stack gets below `f`, in bytes, `asm` blocks aside.
fn stack(code: &[Option<Code>], f: usize) -> u32 {
    let Some(c) = &code[f] else { return 0 };
    let deep = |ins: &Ins| match &ins.word {
        Word::Call(c) => match c.runs {
            Runs::Routine(_, Routine::DivideSigned(_)) => 4,
            Runs::Routine(..) => 2,
            _ => c.funcs.iter().map(|g| 2 + stack(code, *g)).max().unwrap_or(0),
        },
        Word::Copy { to: Some(_), .. } => 1,
        _ => 0,
    };
    c.blocks.iter().flat_map(|b| &b.ins).map(deep).max().unwrap_or(0)
}

/// The same for the whole program, with each handler over the others.
fn whole_stack(p: &Program, code: &[Option<Code>]) -> u32 {
    let handlers = (0..p.funcs.len()).filter(|f| p.funcs[*f].vector.is_some());
    // the CPU pushes the bank, the address and the flags, and the handler its registers and the data bank
    stack(code, p.main) + handlers.map(|f| 4 + 7 + stack(code, f)).sum::<u32>()
}

/// Compiles every function and gives everything its address.
fn build<'a>(
    p: &'a Program,
    code: &[Option<crate::ir::Function>],
    e: &mut Emitter,
) -> Result<Built<'a>, Vec<Diagnostic>> {
    let prepared: Vec<Option<Prepared>> =
        code.iter().map(|f| f.as_ref().map(|f| prepare::prepare(p, f.clone(), Ins::UNIT))).collect();
    let levels = levels(p);
    let mut changed = vec![0; p.funcs.len()];
    let mut done: Vec<Option<Code>> = vec![None; p.funcs.len()];
    let mut modes = vec![Vec::new(); p.funcs.len()];
    let mut errors = Vec::new();
    for f in alloc::order(p).into_iter().filter(|f| prepared[*f].is_some()) {
        let cx = select::Context { p, prepared: &prepared, changes: &changed, levels: &levels };
        match function(&cx, f) {
            Ok(one) => {
                changed[f] = changes(&one.code);
                done[f] = Some(one.code);
                modes[f] = one.modes;
            }
            Err(d) => errors.push(d),
        }
    }
    if !errors.is_empty() {
        errors.sort_by_key(|e| (e.span.file, e.span.line, e.span.col));
        return Err(errors);
    }
    let stack = whole_stack(p, &done);
    let layout = alloc::allocate(&Input { p, prepared: &prepared, code: &done, levels: &levels, stack })?;
    let mut routines = BTreeSet::new();
    for ins in done.iter().flatten().flat_map(|c| &c.blocks).flat_map(|b| &b.ins) {
        if let Word::Call(c) = &ins.word {
            if let Runs::Routine(level, r) = c.runs {
                routines.insert((level, r));
                if let Routine::DivideSigned(n) = r {
                    routines.insert((level, Routine::DivideUnsigned(n)));
                }
            }
        }
    }
    let mut b = Built {
        p,
        prepared,
        code: done,
        modes,
        layout,
        names: HashMap::new(),
        routines,
        routine_names: HashMap::new(),
        narrow: Cell::new(false),
    };
    b.name(e);
    Ok(b)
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
                    let temps = &self.prepared[f].as_ref().unwrap().f.temps;
                    let l = temps.get(t as usize).and_then(|t| t.local);
                    l.map_or_else(|| own(f, format!("t{t}")), |l| local(f, l))
                }
                Home::Slot(f, s) => {
                    let l = self.prepared[f].as_ref().unwrap().f.slots[s].local;
                    l.map_or_else(|| own(f, format!("m{s}")), |l| local(f, l))
                }
                Home::Result(_) => unreachable!("results are in registers"),
                Home::Math(level, n) => format!("{}{}", runtime::PARTS[n as usize], after_level(level)),
            };
            self.names.insert(h, e.unique(&name));
        }
        for (level, r) in &self.routines {
            let name = e.unique(&format!("{}{}", runtime::name(*r), after_level(*level)));
            self.routine_names.insert((*level, *r), name);
        }
    }

    fn address(&self, e: &Emitter, a: Address) -> String {
        match a {
            Address::Symbol(s, n) => e.symbol(s.into(), n),
            Address::Home(h, 0) => self.names[&h].clone(),
            Address::Home(h, n) => format!("{}{n:+}", self.names[&h]),
        }
    }

    fn arg(&self, e: &Emitter, arg: Arg, access: Access, byte: bool) -> String {
        let wide = |a: String| if a.contains(['+', '-']) { format!("({a})") } else { a };
        match arg {
            Arg::None => String::new(),
            Arg::Imm(Imm::Num(n)) => match if byte { n & 0xFF } else { n } {
                n if n < 10 => format!("#{n}"),
                n if n < 0x100 => format!("#${n:02X}"),
                n => format!("#${n:04X}"),
            },
            Arg::Imm(Imm::Low(a)) => {
                let far = matches!(a, Address::Symbol(s, _) if self.p.is_far(s.into()));
                let text = wide(self.address(e, a));
                match (byte, far) {
                    (true, _) => format!("#<{text}"),
                    (_, true) => format!("#{text}&$FFFF"),
                    _ => format!("#{}", self.address(e, a)),
                }
            }
            Arg::Imm(Imm::Bank(a)) => format!("#^{}", wide(self.address(e, a))),
            Arg::Near(h, y) => format!("({}){}", self.names[&h], if y { ",Y" } else { "" }),
            Arg::Far(h, y) => format!("[{}]{}", self.names[&h], if y { ",Y" } else { "" }),
            Arg::Mem(m) => self.place(e, m, access),
            Arg::Long(m) => format!("f:{}", self.place(e, m, access)),
        }
    }

    fn place(&self, e: &Emitter, m: Mem, access: Access) -> String {
        let index = m.index.map_or(String::new(), |r| format!(",{}", r.text()));
        let text = match m.base {
            Base::Home(h) => self.address(e, Address::Home(h, m.offset)),
            Base::Symbol(s) => e.symbol(s, m.offset),
            // an offset from a pointer in X or Y
            Base::Fixed if m.index.is_some() && m.offset < 0x100 => m.offset.to_string(),
            Base::Fixed => self.fixed(e, m.offset & 0xFF_FFFF, access),
        };
        text + &index
    }

    /// An address, by the name of the variable placed there, or of the machine's register.
    fn fixed(&self, e: &Emitter, at: i64, access: Access) -> String {
        let of = |v: &crate::hir::Var| v.at.is_some_and(|a| (a..a + self.p.size(&v.ty) as i64).contains(&at));
        match self.p.vars.iter().position(of) {
            Some(i) => e.symbol(Symbol::Var(i), at - self.p.vars[i].at.unwrap()),
            None => e.fixed_for(at, Some(access)),
        }
    }

    fn word(word: &Word) -> &'static str {
        let by = |r: &Reg, names: [&'static str; 3]| names[*r as usize];
        match word {
            Word::Load(r) => by(r, ["LDA", "LDX", "LDY"]),
            Word::Store(r) => by(r, ["STA", "STX", "STY"]),
            Word::Zero => "STZ",
            Word::Move(Reg::A, r) => by(r, ["NOP", "TAX", "TAY"]),
            Word::Move(Reg::X, r) => by(r, ["TXA", "NOP", "TXY"]),
            Word::Move(Reg::Y, r) => by(r, ["TYA", "TYX", "NOP"]),
            Word::Adc => "ADC",
            Word::Sbc => "SBC",
            Word::And => "AND",
            Word::Ora => "ORA",
            Word::Eor => "EOR",
            Word::Compare(r) => by(r, ["CMP", "CPX", "CPY"]),
            Word::Asl => "ASL",
            Word::Lsr => "LSR",
            Word::Rol => "ROL",
            Word::Ror => "ROR",
            Word::Inc => "INC",
            Word::Dec => "DEC",
            Word::Up(r) => by(r, ["INC", "INX", "INY"]),
            Word::Down(r) => by(r, ["DEC", "DEX", "DEY"]),
            Word::Swap => "XBA",
            Word::Clc => "CLC",
            Word::Sec => "SEC",
            Word::Call(_) => "JSR",
            Word::Copy { .. } => "MVN",
            Word::Narrow => "SEP",
            Word::Widen => "REP",
            Word::Mark => unreachable!("marks are gone"),
        }
    }

    /// What a block of `asm` can take, or None if its directives could give any number of bytes.
    fn asm_size(&self, block: usize) -> Option<u32> {
        let text = &self.p.asms[block].text.text;
        let words = |l: &str| l.split_whitespace().any(|w| w.starts_with('.') && !w.contains(':'));
        let own = |l: &str| l.split(';').next().unwrap_or_default().to_string();
        let lines: Vec<String> = text.lines().map(own).filter(|l| !l.trim().is_empty()).collect();
        // a branch to a local label has a word with a dot too, but not at its start
        let directive = |l: &String| {
            let rest = l.trim_start().trim_start_matches(|c: char| c != ' ').trim_start();
            let first = l.split_whitespace().next().unwrap_or_default();
            words(first) || first.ends_with(':') && words(rest.split_whitespace().next().unwrap_or_default())
        };
        (!lines.iter().any(directive)).then_some(4 * lines.len() as u32)
    }

    /// Tells the assembler how wide A is where it could not follow it.
    fn wide(&self, e: &mut Emitter, narrow: bool) {
        if self.narrow.replace(narrow) != narrow {
            e.ins(if narrow { ".a8" } else { ".a16" }, "");
        }
    }

    /// Writes a function.
    fn function(&self, func: usize, e: &mut Emitter) {
        let code = self.code[func].as_ref().expect("a function that is used");
        let modes = &self.modes[func];
        let f = &self.p.funcs[func];
        e.function(func);
        e.at(f.span);
        let mut leave: Vec<&str> = Vec::new();
        if f.vector.is_some() {
            let changed = changes(code);
            e.ins("REP", "#$30");
            self.narrow.set(false);
            for (save, back, _) in SAVES.iter().filter(|s| changed & s.2.bit() != 0) {
                e.ins(save, "");
                leave.insert(0, back);
            }
            // what it interrupts can have another data bank for a while
            ["PHB", "PHK", "PLB"].iter().for_each(|w| e.ins(w, ""));
            leave.insert(0, "PLB");
            leave.push("RTI");
        } else {
            leave.push("RTS");
        }
        let far = self.far(code, leave.len() as u32);
        // number the labels that are used, in the order they come
        let mut used = vec![false; code.blocks.len()];
        for (i, b) in code.blocks.iter().enumerate() {
            match b.end {
                End::Jump(to) => used[to] |= to != i + 1,
                End::Branch { yes, no, .. } => {
                    used[yes] |= yes != i + 1 || far[i];
                    used[no] |= no != i + 1 || far[i];
                }
                End::Return => {}
            }
        }
        let mut n = 0;
        let mut next = || {
            n += 1;
            format!(".L{n}")
        };
        let labels: Vec<String> = used.iter().map(|u| if *u { next() } else { String::new() }).collect();
        for (i, b) in code.blocks.iter().enumerate() {
            if used[i] {
                e.label(&labels[i]);
            }
            self.wide(e, modes[i]);
            let (last, before) = b.ins.split_last().map_or((None, &[][..]), |(l, rest)| (Some(l), rest));
            before.iter().for_each(|ins| self.one(ins, func, e, "JSR"));
            // the last function called can return for this one
            let calls = |ins: &Ins| matches!(&ins.word, Word::Call(c) if !matches!(c.runs, Runs::Asm(_)));
            let goes_on = b.end == End::Return && f.vector.is_none() && last.is_some_and(calls);
            if let Some(ins) = last {
                self.one(ins, func, e, if goes_on { "JMP" } else { "JSR" });
            }
            match b.end {
                End::Return if goes_on => {}
                End::Jump(to) if to == i + 1 => {}
                End::Jump(to) => {
                    e.at(b.end_span);
                    e.ins("JMP", &labels[to]);
                }
                End::Branch { cc, yes, no } => {
                    e.at(b.end_span);
                    let (cc, to, other) = if yes == i + 1 { (cc.opposite(), no, yes) } else { (cc, yes, no) };
                    if !far[i] {
                        e.ins(cc.text(), &labels[to]);
                    } else if other == i + 1 {
                        e.ins(cc.opposite().text(), &labels[other]);
                        e.ins("JMP", &labels[to]);
                    } else {
                        let over = next();
                        e.ins(cc.opposite().text(), &over);
                        e.ins("JMP", &labels[to]);
                        e.label(&over);
                    }
                    if other != i + 1 {
                        e.ins("JMP", &labels[other]);
                    }
                }
                End::Return => {
                    e.at(b.end_span);
                    leave.iter().for_each(|l| e.ins(l, ""));
                }
            }
        }
    }

    /// The blocks that end in a branch to somewhere it can't reach.
    fn far(&self, code: &Code, leave: u32) -> Vec<bool> {
        let size = |ins: &Ins| match &ins.word {
            Word::Call(c) => match c.runs {
                Runs::Asm(block) => self.asm_size(block).unwrap_or(1000),
                _ => 3,
            },
            _ => ins.bytes(),
        };
        let sizes: Vec<u32> = code.blocks.iter().map(|b| b.ins.iter().map(size).sum()).collect();
        let mut far = vec![false; code.blocks.len()];
        loop {
            // where each block starts, and where it branches from
            let mut at = 0;
            let mut starts = Vec::new();
            let mut ends = Vec::new();
            for (i, b) in code.blocks.iter().enumerate() {
                starts.push(at);
                at += sizes[i];
                ends.push(at);
                at += match b.end {
                    End::Jump(to) => 3 * (to != i + 1) as u32,
                    End::Branch { yes, no, .. } => 2 + 3 * far[i] as u32 + 3 * (yes != i + 1 && no != i + 1) as u32,
                    End::Return => leave,
                };
            }
            let mut changed = false;
            for (i, b) in code.blocks.iter().enumerate() {
                let End::Branch { yes, no, .. } = b.end else { continue };
                let to = if yes == i + 1 { no } else { yes };
                let by = starts[to] as i64 - (ends[i] as i64 + 2);
                if !far[i] && !(-128..=127).contains(&by) {
                    far[i] = true;
                    changed = true;
                }
            }
            if !changed {
                return far;
            }
        }
    }

    fn one(&self, ins: &Ins, func: usize, e: &mut Emitter, call: &str) {
        match &ins.word {
            Word::Call(c) => match c.runs {
                Runs::Func(g) => {
                    e.at(ins.span);
                    let name = e.symbol(Symbol::Func(g), 0);
                    e.ins(call, &name);
                }
                Runs::Routine(level, r) => {
                    e.at(ins.span);
                    e.ins(call, &self.routine_names[&(level, r)]);
                }
                Runs::Own(..) => unreachable!("a routine of another CPU"),
                Runs::Asm(block) => e.asm(block, &|l| self.asm_local(func, l)),
            },
            Word::Copy { from, to } => {
                e.at(ins.span);
                let bank = |e: &Emitter, a: &Option<Address>| match a {
                    Some(a) => format!("#^{}", self.address(e, *a)),
                    None => "#0".into(),
                };
                // it leaves the bank it writes to as the data bank
                if to.is_some() {
                    e.ins("PHB", "");
                }
                let text = format!("{},{}", bank(e, from), bank(e, to));
                e.ins("MVN", &text);
                if to.is_some() {
                    e.ins("PLB", "");
                }
            }
            Word::Narrow | Word::Widen => {
                e.ins(Self::word(&ins.word), "#$20");
                self.narrow.set(ins.word == Word::Narrow);
            }
            word => {
                e.at(ins.span);
                let access = if let Word::Store(_) | Word::Zero = word { Access::Write } else { Access::Read };
                let index = matches!(word, Word::Load(r) | Word::Compare(r) if *r != Reg::A);
                let text = self.arg(e, ins.arg, access, self.narrow.get() && !index);
                e.ins(Self::word(word), &text);
            }
        }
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
