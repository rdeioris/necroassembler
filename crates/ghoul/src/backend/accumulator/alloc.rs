//! Gives every variable, and what functions keep in memory, an address. Functions that are never active
//! together share theirs, and zero page goes to what is used most.

use super::code::*;
use super::live::{self, Units};
use super::prepare::Prepared;
use crate::backend::largest;
use crate::hir::{AsmName, Program, Var};
use crate::opt::Set;
use crate::target::Region;
use necroassembler::Diagnostic;
use std::collections::HashMap;

/// Where something is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    At(u32),
    /// Bytes from the end of the program, which only the assembler knows.
    After(u32),
}

pub struct Layout {
    pub vars: Vec<Spot>,
    pub homes: HashMap<Home, Spot>,
    /// The bytes that follow the program.
    pub after: u32,
}

/// All that is known of the functions, by number.
pub struct Input<'a, I> {
    pub p: &'a Program,
    pub prepared: &'a [Option<Prepared>],
    pub code: &'a [Option<Code<I>>],
    pub levels: &'a [u8],
    /// The bytes that the stack takes of the variables' memory, from its end.
    pub stack: u32,
}

struct Object {
    home: Home,
    size: u32,
    weight: f64,
    level: u8,
    /// It must be in zero page: as a pointer, or because the program says so.
    pointer: bool,
    asked: bool,
    /// The others that are in use at the same time. One of the two has the other.
    apart: Set,
}

impl<I: Step> Input<'_, I> {
    /// The slot of a local that `asm` names, if it has one.
    fn asm_slots(&self, func: usize, block: usize) -> Vec<Home> {
        let slots = &self.prepared[func].as_ref().expect("a function that is used").f.slots;
        let locals = self.p.asms[block].names.iter().filter_map(|n| match n.1 {
            AsmName::Local(l) => Some(l),
            _ => None,
        });
        locals.filter_map(|l| slots.iter().position(|s| s.local == Some(l))).map(|s| Home::Slot(func, s)).collect()
    }

    fn objects(&self) -> (Vec<Object>, HashMap<Home, usize>) {
        let weights = self.weights();
        let mut list: Vec<Object> = Vec::new();
        let mut number: HashMap<Home, usize> = HashMap::new();
        for code in self.code.iter().flatten() {
            for b in &code.blocks {
                let weight = weights[code.func] * 8f64.powi(b.depth.min(8) as i32);
                for ins in &b.ins {
                    let mut all = ins.homes();
                    if let Some(c) = ins.call() {
                        if let Runs::Asm(block) = c.runs {
                            all.extend(self.asm_slots(code.func, block).into_iter().map(|h| (h, 1)));
                        }
                    }
                    for (home, size) in all {
                        let i = *number.entry(home).or_insert_with(|| {
                            list.push(self.object(home));
                            list.len() - 1
                        });
                        list[i].size = list[i].size.max(size);
                        list[i].weight += weight;
                        list[i].pointer |= ins.pointer().is_some_and(|p| p.0 == home);
                    }
                }
            }
        }
        let n = list.len();
        list.iter_mut().for_each(|o| o.apart = Set::new(n));
        (list, number)
    }

    fn object(&self, home: Home) -> Object {
        let mut o = Object { home, size: 1, weight: 0.0, level: 0, pointer: false, asked: false, apart: Set::new(0) };
        match home {
            Home::Temp(f, t) => {
                o.level = self.levels[f];
                let pre = self.prepared[f].as_ref().expect("a function that is used");
                if let Some(info) = pre.f.temps.get(t as usize) {
                    // `asm` may use all of it, and follow it
                    if info.kept {
                        (o.size, o.pointer) = (info.width.bytes().max(I::UNIT), info.address && I::ZERO_PAGE_POINTERS);
                    }
                    o.asked = pre.zero_page[t as usize];
                }
            }
            Home::Slot(f, s) => {
                o.level = self.levels[f];
                let slot = &self.prepared[f].as_ref().expect("a function that is used").f.slots[s];
                o.size = slot.size;
                o.asked = slot.local.is_some_and(|l| self.p.funcs[f].locals[l].zero_page);
            }
            Home::Result(f) => o.level = self.levels[f],
            Home::Math(level, _) => o.level = level,
        }
        o
    }

    /// Roughly how often each function runs.
    fn weights(&self) -> Vec<f64> {
        let mut weights = vec![0.0; self.p.funcs.len()];
        for f in order(self.p).into_iter().rev() {
            if f == self.p.main || self.p.funcs[f].vector.is_some() {
                weights[f] += 1.0;
            }
            let Some(code) = &self.code[f] else { continue };
            for b in &code.blocks {
                let weight = weights[f] * 8f64.powi(b.depth.min(8) as i32);
                for g in b.ins.iter().flat_map(called) {
                    weights[g] += weight;
                }
            }
        }
        weights
    }

    /// Finds what is in use at the same time.
    fn interfere(&self, list: &mut [Object], number: &HashMap<Home, usize>) {
        let n = list.len();
        // what a function and all it calls use
        let mut reach: Vec<Set> = vec![Set::new(n); self.p.funcs.len()];
        for f in order(self.p) {
            let Some(code) = &self.code[f] else { continue };
            let mut own = Set::new(n);
            for ins in code.blocks.iter().flat_map(|b| &b.ins) {
                ins.homes().iter().for_each(|h| own.add(number[&h.0]));
                called(ins).for_each(|g| {
                    own.join(&reach[g]);
                });
                if let Some(c) = ins.call() {
                    if let Runs::Asm(block) = c.runs {
                        self.asm_slots(f, block).iter().for_each(|h| own.add(number[h]));
                    }
                }
            }
            reach[f] = own;
        }
        for code in self.code.iter().flatten() {
            let bytes = Units::of(code);
            let before = live::needed_before(code, &bytes);
            let objects = |live: &Set| {
                let mut out = Set::new(n);
                live.iter().filter(|i| *i >= live::FIRST).for_each(|i| out.add(number[&bytes.home(i)]));
                out
            };
            for i in 0..code.blocks.len() {
                let mut live = live::after(code, i, &before, &bytes);
                for ins in code.blocks[i].ins.iter().rev() {
                    let after = objects(&live);
                    let mut written: Vec<usize> = Vec::new();
                    if let Some((h, _)) = ins.unit().filter(|_| ins.writes_unit()) {
                        written.push(number[&h]);
                    }
                    if let Some(c) = ins.call() {
                        written.extend(c.writes.iter().map(|h| number[&h.0]));
                    }
                    for w in written {
                        list[w].apart.join(&after);
                    }
                    live::step_back(&mut live, ins, &bytes);
                    let Some(c) = ins.call() else { continue };
                    // what is needed after it was there before, or it gives it
                    let mut across = after;
                    if let Runs::Asm(_) = c.runs {
                        across.join(&objects(&live));
                        c.reads.iter().chain(&c.writes).for_each(|h| across.add(number[&h.0]));
                    } else {
                        c.writes.iter().for_each(|h| across.remove(number[&h.0]));
                    }
                    for g in called(ins) {
                        across.iter().for_each(|o| {
                            list[o].apart.join(&reach[g]);
                        });
                    }
                }
                if i == 0 {
                    // what it is passed is there together
                    let start = objects(&live);
                    start.iter().for_each(|o| {
                        list[o].apart.join(&start);
                    });
                }
            }
        }
        for o in list.iter_mut() {
            match o.home {
                Home::Slot(f, _) => {
                    o.apart.join(&reach[f]);
                }
                Home::Math(level, _) => {
                    (0..4).filter_map(|n| number.get(&Home::Math(level, n))).for_each(|i| o.apart.add(*i));
                }
                _ => {}
            }
        }
    }
}

/// The functions that an instruction starts.
pub fn called<I: Step>(ins: &I) -> impl Iterator<Item = usize> + '_ {
    let list = if let Some(c) = ins.call() { &c.funcs[..] } else { &[] };
    list.iter().copied()
}

/// The functions, each after those it calls.
pub fn order(p: &Program) -> Vec<usize> {
    fn visit(p: &Program, f: usize, seen: &mut [bool], out: &mut Vec<usize>) {
        if !std::mem::replace(&mut seen[f], true) {
            p.funcs[f].calls.iter().for_each(|g| visit(p, *g, seen, out));
            out.push(f);
        }
    }
    let mut out = Vec::new();
    let mut seen = vec![false; p.funcs.len()];
    (0..p.funcs.len()).for_each(|f| visit(p, f, &mut seen, &mut out));
    out
}

/// Memory with things in it, each with its first and its last address and one.
#[derive(Default)]
struct Placed(Vec<(u32, u32, Option<usize>)>);

impl Placed {
    /// The first address in a region where it goes over nothing that `clashes`.
    fn find(&self, region: Region, size: u32, clashes: impl Fn(Option<usize>) -> bool) -> Option<u32> {
        let mut at = region.start;
        while let Some(x) = self.0.iter().find(|x| at < x.1 && x.0 < at.saturating_add(size) && clashes(x.2)) {
            at = x.1;
        }
        (at.saturating_add(size) <= region.end).then_some(at)
    }
}

/// The name of an object for an error.
fn named<I: Step>(input: &Input<I>, home: Home) -> String {
    let local = |f: usize, l: Option<usize>| {
        let f = &input.p.funcs[f];
        l.map_or(format!("a value of '{}'", f.name), |l| format!("'{}' of '{}'", f.locals[l].name, f.name))
    };
    match home {
        Home::Temp(f, t) => {
            let temps = &input.prepared[f].as_ref().unwrap().f.temps;
            local(f, temps.get(t as usize).and_then(|t| t.local))
        }
        Home::Slot(f, s) => local(f, input.prepared[f].as_ref().unwrap().f.slots[s].local),
        Home::Result(f) => format!("the result of '{}'", input.p.funcs[f].name),
        Home::Math(..) => "multiplying and dividing".into(),
    }
}

/// Places what is `in far`, with each in one bank.
fn place_far(p: &Program, placed: &mut Placed, vars: &mut [Spot]) -> Result<(), Vec<Diagnostic>> {
    let Some((_, region)) = p.target.far else { return Ok(()) };
    let list: Vec<usize> = (0..p.vars.len()).filter(|i| p.vars[*i].at.is_none() && p.vars[*i].far).collect();
    let mut missing = 0;
    for i in &list {
        let size = p.size(&p.vars[*i].ty);
        let mut rest = region;
        let found = loop {
            let Some(at) = placed.find(rest, size, |_| true) else { break None };
            let bank = at >> 16;
            if size == 0 || (at + size - 1) >> 16 == bank {
                break Some(at);
            }
            rest.start = (bank + 1) << 16;
        };
        match found {
            Some(at) => {
                vars[*i] = Spot::At(at);
                placed.0.push((at, at + size, None));
            }
            None => missing += size,
        }
    }
    if missing == 0 {
        return Ok(());
    }
    let sizes: Vec<_> = list.iter().map(|i| (format!("'{}'", p.vars[*i].name), p.size(&p.vars[*i].ty))).collect();
    let first = list.iter().max_by_key(|i| p.size(&p.vars[**i].ty)).expect("one that did not fit");
    let message = format!(
        "there is no room for {missing} bytes of the variables in far on {}, each of which stays in one bank: the \
         largest are {}",
        p.target.name,
        largest(sizes)
    );
    Err(vec![Diagnostic::error(p.vars[*first].span, message)])
}

pub fn allocate<I: Step>(input: &Input<I>) -> Result<Layout, Vec<Diagnostic>> {
    let p = input.p;
    let name = p.target.name;
    let error = |span, message: String| Err(vec![Diagnostic::error(span, message)]);
    let fixed: Vec<(u32, u32)> = {
        let range = |at: i64, size: u32| (at as u32, at as u32 + size);
        let vars = p.vars.iter().filter_map(|v| v.at.map(|at| range(at, p.size(&v.ty))));
        let data = p.data.iter().filter(|d| d.rom.is_none()).filter_map(|d| d.at.map(|at| range(at, p.size(&d.ty))));
        vars.chain(data).collect()
    };
    let mut placed = Placed(fixed.iter().map(|(a, b)| (*a, *b, None)).collect());
    let zero = p.target.zero_page.expect("these CPUs have one");
    let mut region = p.target.variables;
    let shared = region == zero;
    let deep = input.stack.min(region.end - region.start);
    if shared {
        placed.0.push((region.end - deep, region.end, None));
    } else {
        region.end -= deep;
    }
    let mut vars = vec![Spot::At(0); p.vars.len()];
    // the top-level variables in zero page
    let mut missing = 0;
    for (i, v) in p.vars.iter().enumerate() {
        let size = p.size(&v.ty);
        if let Some(at) = v.at {
            vars[i] = Spot::At(at as u32);
        } else if v.zero_page {
            match placed.find(zero, size, |_| true) {
                Some(at) => {
                    vars[i] = Spot::At(at);
                    placed.0.push((at, at + size, None));
                }
                None => missing += size,
            }
        }
    }
    let sizes = |zero_page: bool| -> Vec<(String, u32)> {
        let own = p.vars.iter().filter(|v| v.at.is_none() && !v.far && (!zero_page || v.zero_page));
        own.map(|v| (format!("'{}'", v.name), p.size(&v.ty))).collect()
    };
    if missing > 0 {
        let first = p.vars.iter().filter(|v| v.zero_page).max_by_key(|v| p.size(&v.ty)).unwrap();
        let message = format!(
            "the variables in zero page need {missing} bytes more than there are for them on {name}: the largest are {}",
            largest(sizes(true))
        );
        return error(first.span, message);
    }
    place_far(p, &mut placed, &mut vars)?;
    let is_own = |v: &Var| v.at.is_none() && !v.zero_page && !v.far;
    let own: Vec<usize> = (0..p.vars.len()).filter(|i| is_own(&p.vars[*i])).collect();
    let taken = own.iter().fold(0u32, |n, i| n.saturating_add(p.size(&p.vars[*i].ty)));

    let (mut list, number) = input.objects();
    input.interfere(&mut list, &number);
    // where the variables come after the program, a place whose address is known is better
    let mut after = region.start == 0;
    if after {
        if let Some(gap) = gap(p.target.program, &fixed, taken) {
            (region, after) = (gap, false);
        }
    }
    let mut homes = HashMap::new();
    let mut errors = Vec::new();
    let mut lost: Vec<usize> = Vec::new();
    let mut by_use: Vec<usize> = (0..list.len()).collect();
    let rank = |o: &Object| (!o.pointer, !o.asked);
    by_use.sort_by(|a, b| {
        let (a, b) = (&list[*a], &list[*b]);
        let use_of = |o: &Object| o.weight / o.size as f64;
        rank(a).cmp(&rank(b)).then(use_of(b).total_cmp(&use_of(a))).then(a.home.cmp(&b.home))
    });
    let clash = |a: usize, b: Option<usize>| {
        b.is_none_or(|b| list[a].level != list[b].level || list[a].apart.has(b) || list[b].apart.has(a))
    };
    let place_vars = |placed: &mut Placed, vars: &mut [Spot]| {
        let (mut at, mut more) = (region.start, 0);
        for i in &own {
            let size = p.size(&p.vars[*i].ty);
            if after {
                vars[*i] = Spot::After(more);
                more += size;
                continue;
            }
            let rest = Region { start: at, end: u32::MAX };
            at = placed.find(rest, size, |_| true).expect("there is no end");
            vars[*i] = Spot::At(at);
            placed.0.push((at, at + size, None));
            at += size;
        }
        if after {
            placed.0.clear();
            placed.0.push((0, more, None));
        }
        (if after { 0 } else { at.saturating_sub(region.end) }, more)
    };
    // where they share zero page the variables come first
    let mut over = 0;
    for i in own.iter().filter(|_| shared) {
        let size = p.size(&p.vars[*i].ty);
        match placed.find(region, size, |_| true) {
            Some(at) => {
                vars[*i] = Spot::At(at);
                placed.0.push((at, at + size, None));
            }
            None => over += size,
        }
    }
    let mut rest = Vec::new();
    for o in by_use {
        match placed.find(zero, list[o].size, |b| clash(o, b)) {
            Some(at) => {
                homes.insert(list[o].home, Spot::At(at));
                placed.0.push((at, at + list[o].size, Some(o)));
            }
            None if shared => {
                over += list[o].size;
                homes.insert(list[o].home, Spot::At(0));
            }
            None if list[o].pointer || list[o].asked => lost.push(o),
            None => rest.push(o),
        }
    }
    let users =
        |list: &[Object]| -> Vec<(String, u32)> { list.iter().map(|o| (named(input, o.home), o.size)).collect() };
    if let Some(first) = lost.first() {
        let missing: u32 = lost.iter().map(|o| list[*o].size).sum();
        let mut all = sizes(true);
        all.extend(users(&list).into_iter().zip(&list).filter(|x| x.1.pointer || x.1.asked).map(|x| x.0));
        let func = match list[*first].home {
            Home::Temp(f, _) | Home::Slot(f, _) | Home::Result(f) => f,
            Home::Math(..) => p.main,
        };
        let message = format!(
            "zero page needs {missing} bytes more than there are in it on {name}, for pointers and what is `in zp`: \
             the largest there are {}",
            largest(all)
        );
        errors.push(Diagnostic::error(p.funcs[func].span, message));
        return Err(errors);
    }
    let mut more = 0;
    if !shared {
        (over, more) = place_vars(&mut placed, &mut vars);
        let from = if after { Region { start: 0, end: u32::MAX } } else { Region { end: u32::MAX, ..region } };
        for o in rest {
            let size = list[o].size;
            let at = placed.find(from, size, |b| clash(o, b)).expect("there is no end");
            placed.0.push((at, at + size, Some(o)));
            homes.insert(list[o].home, if after { Spot::After(at) } else { Spot::At(at) });
            if after {
                more = more.max(at + size);
            } else {
                over = over.max((at + size).saturating_sub(region.end));
            }
        }
    }
    if over > 0 {
        if shared {
            let free = region.start..region.end;
            let free = free.filter(|at| !placed.0.iter().any(|x| (x.0..x.1).contains(at))).count() as u32;
            over = over.saturating_sub(free).max(1);
        }
        let mut all = sizes(false);
        if shared {
            all.push(("the stack".into(), deep));
        }
        all.extend(users(&list));
        let largest_var = own.iter().map(|i| &p.vars[*i]).max_by_key(|v| p.size(&v.ty));
        let span = largest_var.map_or(p.funcs[p.main].span, |v| v.span);
        let what = if shared { "the variables, the locals and the stack" } else { "the variables and the locals" };
        let message = format!(
            "{what} need {over} bytes more than there are for them on {name}: the largest are {}",
            largest(all)
        );
        return error(span, message);
    }
    Ok(Layout { vars, homes, after: more })
}

/// Of the memory from the start of the program on, a part that ends or starts at something placed with
/// `@`, and has room for the variables. The last one is best, as the program needs the first.
fn gap(program: Region, fixed: &[(u32, u32)], size: u32) -> Option<Region> {
    let mut inside: Vec<(u32, u32)> =
        fixed.iter().copied().filter(|f| f.1 > program.start && f.0 < program.end).collect();
    inside.sort();
    let mut gaps = Vec::new();
    for (i, f) in inside.iter().enumerate() {
        let start = inside[..=i].iter().map(|f| f.1).max().unwrap_or(f.1);
        let end = inside.get(i + 1).map_or(program.end, |f| f.0);
        if end > start && end - start >= size {
            gaps.push(Region { start, end });
        }
    }
    gaps.pop()
}
