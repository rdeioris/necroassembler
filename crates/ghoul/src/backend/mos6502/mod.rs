//! The 6502: instructions on one byte at a time, then registers and addresses, then text.

mod alloc;
mod ins;
mod passes;
mod prepare;
mod program;
mod runtime;
mod select;
#[cfg(test)]
pub mod tests;

pub use program::program;

use self::alloc::{Input, Layout, Spot};
use self::ins::*;
use self::prepare::Prepared;
use crate::emit::Emitter;
use crate::hir::{Program, Symbol};
use crate::ir::{Temp, Width};
use crate::opt::Set;
use crate::target::{Access, Entry};
use necroassembler::{Diagnostic, Span};
use std::collections::{BTreeSet, HashMap};

/// How many values are tried in X and Y, in each function.
const TRIED: usize = 10;

/// Two values that must have the same register at the same time.
struct Clash {
    span: Span,
    /// The value that is there, and the one that needs its register, if that is a local too.
    holds: Temp,
    other: Option<Temp>,
    reg: Reg,
}

/// Finds where something changes a register that holds a pinned value which is needed later.
fn clash(code: &Code, pins: &[Option<Reg>]) -> Option<Clash> {
    let n = pins.len();
    let step = |live: &mut Set, ins: &Ins| {
        ins.pins.iter().filter(|x| x.1).for_each(|x| live.remove(x.0 .0 as usize));
        ins.pins.iter().filter(|x| !x.1).for_each(|x| live.add(x.0 .0 as usize));
    };
    let mut before = vec![Set::new(n); code.blocks.len()];
    let after = |before: &[Set], b: &Block| {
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
            let gives = |t: usize| ins.pins.iter().any(|x| x.1 && x.0 .0 as usize == t);
            for t in live.iter().filter(|t| !gives(*t)) {
                let reg = pins[t].expect("only pinned values are marked");
                let other = ins.pins.iter().find(|x| x.1 && pins[x.0 .0 as usize] == Some(reg)).map(|x| x.0);
                if other.is_some() || ins.writes() & reg.bit() != 0 {
                    return Some(Clash { span: ins.span, holds: Temp(t as u32), other, reg });
                }
            }
            step(&mut live, ins);
        }
    }
    None
}

fn explain(p: &Program, pre: &Prepared, c: &Clash) -> Diagnostic {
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
fn changes(code: &Code) -> u8 {
    code.blocks.iter().flat_map(|b| &b.ins).fold(0, |m, i| m | i.writes()) & ALL_REGS
}

/// Roughly what running a function takes, and then what it takes up.
fn cost(p: &Program, code: &Code) -> (u64, usize) {
    let scale = |b: &Block| 8u64.pow(b.depth.min(8));
    let one = |b: &Block| b.ins.iter().map(Ins::cycles).sum::<u64>() + if b.end == End::Return { 0 } else { 3 };
    let mut all: u64 = code.blocks.iter().map(|b| one(b) * scale(b)).sum();
    if p.funcs[code.func].vector.is_some_and(|v| v.entry == Entry::Direct) {
        let c = changes(code);
        all += [(1, 7), (2, 11), (4, 11)].iter().filter(|x| c & x.0 != 0).map(|x| x.1).sum::<u64>();
    }
    (all, code.blocks.iter().map(|b| b.ins.len() + 1).sum())
}

/// Chooses a function's instructions, and which values stay in X and Y all along.
fn function(cx: &select::Context, func: usize) -> Result<Code, Diagnostic> {
    let pre = cx.prepared[func].as_ref().expect("a function that is used");
    let mut pins = pre.pins.clone();
    let mut best = select::select(cx, func, pins.clone());
    if let Some(c) = clash(&best, &pins) {
        return Err(explain(cx.p, pre, &c));
    }
    passes::tidy(&mut best);
    let mut least = cost(cx.p, &best);
    // the values of one byte that are used most
    let mut weights = vec![0u64; pre.f.temps.len()];
    for b in &best.blocks {
        for ins in &b.ins {
            if let Some((Home::Temp(f, t), 0)) = ins.byte().filter(|x| matches!(x.0, Home::Temp(..))) {
                if f == func && (t as usize) < weights.len() {
                    weights[t as usize] += 8u64.pow(b.depth.min(8));
                }
            }
        }
    }
    let able = |t: usize| {
        let info = &pre.f.temps[t];
        let there = pre.folded[t].is_none() && pre.sunk[t].is_none() && pre.pins[t].is_none();
        info.width == Width::B1 && !info.kept && !pre.zero_page[t] && there && weights[t] > 0
    };
    let mut list: Vec<usize> = (0..weights.len()).filter(|t| able(*t)).collect();
    list.sort_by_key(|t| std::cmp::Reverse(weights[*t]));
    for t in list.into_iter().take(TRIED) {
        for r in [Reg::X, Reg::Y] {
            let mut with = pins.clone();
            with[t] = Some(r);
            let mut code = select::select(cx, func, with.clone());
            if clash(&code, &with).is_some() {
                continue;
            }
            passes::tidy(&mut code);
            let c = cost(cx.p, &code);
            if c < least {
                (best, least, pins) = (code, c, with);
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
    layout: Layout,
    names: HashMap<Home, String>,
    /// The compiler's own routines that are used, with the level of interrupt each is for.
    routines: BTreeSet<(u8, Routine)>,
    routine_names: HashMap<(u8, Routine), String>,
}

/// Compiles every function and gives everything its address.
fn build<'a>(
    p: &'a Program,
    code: &[Option<crate::ir::Function>],
    e: &mut Emitter,
) -> Result<Built<'a>, Vec<Diagnostic>> {
    let prepared: Vec<Option<Prepared>> =
        code.iter().map(|f| f.as_ref().map(|f| prepare::prepare(p, f.clone()))).collect();
    let levels = levels(p);
    let mut changed = vec![0; p.funcs.len()];
    let mut done: Vec<Option<Code>> = vec![None; p.funcs.len()];
    let mut errors = Vec::new();
    for f in alloc::order(p).into_iter().filter(|f| prepared[*f].is_some()) {
        let cx = select::Context { p, prepared: &prepared, changes: &changed, levels: &levels };
        match function(&cx, f) {
            Ok(code) => {
                changed[f] = changes(&code);
                done[f] = Some(code);
            }
            Err(d) => errors.push(d),
        }
    }
    if !errors.is_empty() {
        errors.sort_by_key(|e| (e.span.file, e.span.line, e.span.col));
        return Err(errors);
    }
    let layout = alloc::allocate(&Input { p, prepared: &prepared, code: &done, levels: &levels })?;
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
    let mut b =
        Built { p, prepared, code: done, layout, names: HashMap::new(), routines, routine_names: HashMap::new() };
    b.name(e);
    Ok(b)
}

/// The level of interrupt each function runs at; 0 for `main` and what it calls.
fn levels(p: &Program) -> Vec<u8> {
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

fn after_level(level: u8) -> &'static str {
    match level {
        0 => "",
        7 => "_nmi",
        _ => "_irq",
    }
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
                Home::Result(f) => own(f, "result".into()),
                Home::Math(level, n) => format!("{}{}", runtime::PARTS[n as usize], after_level(level)),
            };
            self.names.insert(h, e.unique(&name));
        }
        for (level, r) in &self.routines {
            let name = e.unique(&format!("{}{}", runtime::name(*r), after_level(*level)));
            self.routine_names.insert((*level, *r), name);
        }
    }

    fn in_zero_page(&self, spot: Spot) -> bool {
        matches!(spot, Spot::At(at) if at < 0x100)
    }

    fn address(&self, e: &Emitter, a: Address) -> String {
        match a {
            Address::Symbol(s, n) => e.symbol(s.into(), n),
            Address::Home(h, 0) => self.names[&h].clone(),
            Address::Home(h, n) => format!("{}{n:+}", self.names[&h]),
        }
    }

    /// An operand, and the bytes of the instruction with it at most.
    fn arg(&self, e: &Emitter, arg: Arg, access: Access) -> (String, u32, bool) {
        let wide = |a: String| if a.contains(['+', '-']) { format!("({a})") } else { a };
        match arg {
            Arg::None => (String::new(), 1, false),
            Arg::Imm(Imm::Num(n)) => (if n < 10 { format!("#{n}") } else { format!("#${n:02X}") }, 2, false),
            Arg::Imm(Imm::Low(a)) => (format!("#<{}", wide(self.address(e, a))), 2, false),
            Arg::Imm(Imm::High(a)) => (format!("#>{}", wide(self.address(e, a))), 2, false),
            Arg::Indirect(h) => (format!("({}),Y", self.names[&h]), 2, false),
            Arg::IndirectX(h) => (format!("({},X)", self.names[&h]), 2, false),
            Arg::Mem(m) => {
                let index = m.index.map_or(String::new(), |r| format!(",{}", r.text()));
                let (text, zero_page, force) = match m.base {
                    Base::Home(h) => {
                        let text = self.address(e, Address::Home(h, m.offset));
                        (text, self.in_zero_page(self.layout.homes[&h]), false)
                    }
                    Base::Symbol(s) => {
                        let zero_page = matches!(s, Symbol::Var(v) if self.in_zero_page(self.layout.vars[v]));
                        (e.symbol(s, m.offset), zero_page, false)
                    }
                    Base::Fixed => {
                        let at = m.offset & 0xFFFF;
                        // in zero page an index would come round at its end
                        (self.fixed(e, at, access), at < 0x100 && m.index.is_none(), at < 0x100 && m.index.is_some())
                    }
                };
                let short = zero_page && m.index != Some(Reg::Y);
                (format!("{text}{index}"), if short { 2 } else { 3 }, force)
            }
        }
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
            Word::Move(Reg::A, r) => by(r, ["NOP", "TAX", "TAY"]),
            Word::Move(r, _) => by(r, ["NOP", "TXA", "TYA"]),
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
            Word::Up(r) => by(r, ["NOP", "INX", "INY"]),
            Word::Down(r) => by(r, ["NOP", "DEX", "DEY"]),
            Word::Clc => "CLC",
            Word::Sec => "SEC",
            Word::Call(_) => "JSR",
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
        (!lines.iter().any(directive)).then_some(3 * lines.len() as u32)
    }

    /// Writes a function.
    fn function(&self, func: usize, e: &mut Emitter) {
        let code = self.code[func].as_ref().expect("a function that is used");
        let f = &self.p.funcs[func];
        e.function(func);
        e.at(f.span);
        let changed = changes(code);
        let mut leave: Vec<&str> = Vec::new();
        match f.vector.map(|v| v.entry) {
            Some(Entry::Direct) => {
                let save = [("TXA", "TAX", Reg::X), ("TYA", "TAY", Reg::Y)];
                let save: Vec<_> = save.into_iter().filter(|s| changed & s.2.bit() != 0).collect();
                if changed != 0 {
                    e.ins("PHA", "");
                }
                for (word, back, _) in &save {
                    e.ins(word, "");
                    e.ins("PHA", "");
                    leave.splice(0..0, ["PLA", *back]);
                }
                if changed != 0 {
                    leave.push("PLA");
                }
                leave.push("RTI");
            }
            // the KERNAL has pushed them
            Some(Entry::AxyPushed) => leave = vec!["PLA", "TAY", "PLA", "TAX", "PLA", "RTI"],
            None => leave.push("RTS"),
        }
        let far = self.far(e, code, leave.len() as u32);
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
    fn far(&self, e: &Emitter, code: &Code, leave: u32) -> Vec<bool> {
        let size = |ins: &Ins| match &ins.word {
            Word::Call(c) => match c.runs {
                Runs::Asm(block) => self.asm_size(block).unwrap_or(1000),
                _ => 3,
            },
            _ => self.arg(e, ins.arg, Access::Both).1,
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
        if let Word::Call(c) = &ins.word {
            match c.runs {
                Runs::Func(g) => {
                    e.at(ins.span);
                    let name = e.symbol(Symbol::Func(g), 0);
                    e.ins(call, &name);
                }
                Runs::Routine(level, r) => {
                    e.at(ins.span);
                    e.ins(call, &self.routine_names[&(level, r)]);
                }
                Runs::Asm(block) => e.asm(block, &|l| self.asm_local(func, l)),
            }
            return;
        }
        e.at(ins.span);
        let access = if let Word::Store(_) = ins.word { Access::Write } else { Access::Read };
        let (text, _, force) = self.arg(e, ins.arg, access);
        let word = Self::word(&ins.word);
        if force {
            e.ins(&format!("{word}.w"), &text);
        } else {
            e.ins(word, &text);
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
