//! A whole program for the PlayStation: its start, functions, data and variables.

use super::{Built, Layout};
use crate::backend::{largest, numbers};
use crate::emit::Emitter;
use crate::hir::*;
use crate::ir::Function;
use necroassembler::Diagnostic;

/// The least room left for the stack.
const LEAST_STACK: u32 = 4096;
/// A variable with this many numbers or fewer to start with gets them one by one.
const FEW: usize = 8;
/// What `$gp` reaches, with signed offsets from its middle.
const REACH: u32 = 0x1_0000;
/// The same memory shows in several places.
const MEMORY: u32 = 0x1F_FFFF;

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

pub fn program(p: &Program, code: &[Option<Function>], e: &mut Emitter) -> Result<()> {
    e.comment(&format!("Made by Ghoul from {}, for {}.", p.files[0], p.target.name));
    let layout = layout(p)?;
    // what a handler saves depends on the functions it calls, so their registers come first
    let (mut built, mut errors) = (Vec::new(), Vec::new());
    for f in code {
        built.push(match f.as_ref().map(|f| super::build(p, f, &layout)) {
            None => None,
            Some(Ok(b)) => Some(b),
            Some(Err(d)) => {
                errors.push(d);
                None
            }
        });
    }
    if errors.is_empty() {
        functions(p, &built, &layout, e, &mut errors);
    }
    if !errors.is_empty() {
        errors.sort_by_key(|e| (e.span.file, e.span.line, e.span.col));
        return Err(errors);
    }
    Ok(())
}

fn functions(p: &Program, built: &[Option<Built>], layout: &Layout, e: &mut Emitter, errors: &mut Vec<Diagnostic>) {
    let (start, variables, gp) = (e.unique("start"), e.unique("variables"), e.unique("gp"));
    e.ins(".psx_entry", &start);
    e.ins(".psx_stack", &e.hex(p.target.program.end as i64, 1));
    e.ins(".psx_gp", &gp);
    e.line("");
    e.label(&start);
    let images = Start { p, layout, e, gp: &gp, labels: 0 }.values(&variables);
    // the start runs into `main`
    let others = (0..p.funcs.len()).filter(|i| *i != p.main);
    for i in std::iter::once(p.main).chain(others) {
        let Some(b) = &built[i] else { continue };
        match super::frame(p, built, i) {
            Ok(frame) => super::function(p, b, frame, layout, &gp, e),
            Err(d) => errors.push(d),
        }
    }
    let own = |d: &Data| d.at.is_none();
    if p.data.iter().any(own) || !images.is_empty() {
        e.section("data");
    }
    for (i, d) in p.data.iter().enumerate().filter(|(_, d)| own(d)) {
        let name = e.symbol(Symbol::Data(i), 0);
        e.data(d, &name);
    }
    for (i, name) in images {
        let v = &p.vars[i];
        e.at(v.span);
        e.align(4);
        e.label(&name);
        e.value(&v.ty, v.value.as_ref().unwrap());
    }
    let mut placed: Vec<usize> = (0..p.data.len()).filter(|i| p.data[*i].at.is_some()).collect();
    placed.sort_by_key(|i| p.data[*i].at);
    for i in placed {
        e.at(p.data[i].span);
        e.ins(".goto", &e.hex(p.data[i].at.unwrap(), 1));
        let name = e.symbol(Symbol::Data(i), 0);
        e.data(&p.data[i], &name);
    }
    e.section("variables, after the program");
    e.align(4);
    e.label(&variables);
    for (i, v) in p.vars.iter().enumerate() {
        let name = e.symbol(Symbol::Var(i), 0);
        let at = match (v.at, layout.places[i]) {
            (Some(at), _) => e.hex(at, 1),
            (None, Some(0)) => variables.clone(),
            (None, at) => format!("{variables}+{}", at.expect("every variable has a place")),
        };
        e.line(&format!("{name:<15} = {at}"));
    }
    e.line(&format!("{gp:<15} = {variables}+{}", e.hex(REACH as i64 / 2, 1)));
    // an error about the largest, or about `main`
    let things = p.vars.iter().filter(|v| v.at.is_none()).map(|v| (p.size(&v.ty), v.span));
    let things = things.chain(p.data.iter().map(|d| (p.size(&d.ty), d.span)));
    let span = things.max_by_key(|t| t.0).map_or(p.funcs[p.main].span, |t| t.1);
    e.at(span);
    let most = p.target.program.end - LEAST_STACK;
    let message = format!("the program and its variables leave less than {} KB for the stack", LEAST_STACK >> 10);
    e.ins(".assert", &format!("{variables}+{}<={}, \"{message}\"", layout.size, e.hex(most as i64, 1)));
    for v in &p.vars {
        let Some(at) = v.at.map(|at| at as u32) else { continue };
        let first = 0x8000_0000 | at & MEMORY;
        let size = p.size(&v.ty);
        // the scratchpad and the registers are somewhere else, and so is what is below the program
        if at & 0x1FFF_FFFF > MEMORY || first + size <= p.target.program.start {
            continue;
        }
        e.at(v.span);
        let message = format!("'{}' is where the program and its variables are", v.name);
        let end = format!("{variables}+{}", layout.size);
        e.ins(".assert", &format!("{end}<={}, \"{message}\"", e.hex(first as i64, 1)));
    }
    e.own();
}

/// Where each variable is, from the first. If one register doesn't reach them all, the largest go last.
fn layout(p: &Program) -> Result<Layout> {
    let mut errors = Vec::new();
    for v in &p.vars {
        let align = p.align(&v.ty) as i64;
        if v.at.is_some_and(|at| at % align != 0) {
            let message = format!(
                "'{}' has numbers of {align} bytes, which need an address that is a multiple of {align}",
                v.name
            );
            errors.push(Diagnostic::error(v.span, message));
        }
    }
    let mut own: Vec<usize> = (0..p.vars.len()).filter(|i| p.vars[*i].at.is_none()).collect();
    let size = |i: &usize| p.size(&p.vars[*i].ty).checked_next_multiple_of(4).unwrap_or(u32::MAX);
    let taken = own.iter().fold(0u32, |n, i| n.saturating_add(size(i)));
    if taken > REACH {
        own.sort_by_key(size);
    }
    let mut places = vec![None; p.vars.len()];
    let mut at = 0u32;
    for i in &own {
        places[*i] = Some(at);
        at = at.saturating_add(size(i));
    }
    // what is certain not to fit; the rest is left to an `.assert`
    let region = p.target.program;
    let data = p.data.iter().filter(|d| d.at.is_none()).fold(0u32, |n, d| n.saturating_add(p.size(&d.ty)));
    let room = region.end - region.start - LEAST_STACK;
    let all = taken.saturating_add(data);
    if all > room {
        let vars = own.iter().map(|i| (p.vars[*i].name.clone(), p.size(&p.vars[*i].ty), p.vars[*i].span));
        let data = p.data.iter().filter(|d| d.at.is_none()).map(|d| (d.name.clone(), p.size(&d.ty), d.span));
        let list: Vec<_> = vars.chain(data).collect();
        let first = list.iter().max_by_key(|x| x.1).expect("something takes them").2;
        let message = format!(
            "the variables and constant data take {all} bytes, {} more than there are for them on {}: the largest are {}",
            all - room,
            p.target.name,
            largest(list.iter().map(|x| (format!("'{}'", x.0), x.1)).collect())
        );
        errors.push(Diagnostic::error(first, message));
    }
    if errors.is_empty() {
        Ok(Layout { places, size: at })
    } else {
        Err(errors)
    }
}

/// What runs before `main`.
struct Start<'a, 'b> {
    p: &'a Program,
    layout: &'a Layout,
    e: &'a mut Emitter<'b>,
    gp: &'a str,
    labels: u32,
}

impl Start<'_, '_> {
    /// Clears the variables and stores their initial values. Gives those that are copied from an image, with
    /// its name.
    fn values(&mut self, variables: &str) -> Vec<(usize, String)> {
        let p = self.p;
        if self.layout.size > 0 {
            self.clear(variables, self.layout.size, "sw", 4);
        }
        for (i, v) in p.vars.iter().enumerate() {
            let Some(at) = v.at else { continue };
            let (name, size) = (self.e.symbol(Symbol::Var(i), 0), p.size(&v.ty));
            if at % 4 == 0 && size % 4 == 0 {
                self.clear(&name, size, "sw", 4);
            } else {
                self.clear(&name, size, "sb", 1);
            }
        }
        let mut images = Vec::new();
        for (i, v) in p.vars.iter().enumerate() {
            let Some(value) = &v.value else { continue };
            let mut parts = Vec::new();
            let listed = numbers(p, &v.ty, value, 0, &mut parts);
            parts.retain(|x| *x.2 != Value::Num(0));
            if listed && parts.is_empty() {
                continue;
            }
            self.e.at(v.span);
            if listed && parts.len() <= FEW {
                parts.into_iter().for_each(|(offset, size, value)| self.one(i, offset as i64, size, value));
                continue;
            }
            let image = self.e.unique(&format!("{}_start", v.name));
            self.copy(i, &image);
            images.push((i, image));
        }
        images
    }

    fn label(&mut self) -> String {
        self.labels += 1;
        format!(".L{}", self.labels)
    }

    fn clear(&mut self, name: &str, size: u32, store: &str, step: u32) {
        self.e.ins("la", &format!("$t0, {name}"));
        if size / step <= 2 {
            (0..size / step).for_each(|i| self.e.ins(store, &format!("$zero, {}($t0)", i * step)));
            return;
        }
        let l = self.label();
        self.e.ins("la", &format!("$t1, {name}+{size}"));
        self.e.label(&l);
        self.e.ins("addiu", &format!("$t0, $t0, {step}"));
        self.e.ins("bne", &format!("$t0, $t1, {l}"));
        self.e.ins(store, &format!("$zero, -{step}($t0)"));
    }

    fn one(&mut self, var: usize, offset: i64, size: u32, value: &Value) {
        let word = match size {
            1 => "sb",
            2 => "sh",
            _ => "sw",
        };
        match value {
            Value::Address(s, n) => {
                let name = self.e.symbol(*s, *n);
                self.e.ins("la", &format!("$t0, {name}"));
            }
            Value::Num(n) => {
                let n = super::decimal(self.e, super::select::RULES.number(*n, crate::ir::Width::of(size), true));
                self.e.ins("li", &format!("$t0, {n}"));
            }
            _ => unreachable!("lists are taken apart"),
        }
        let to = self.e.symbol(Symbol::Var(var), offset);
        if self.layout.near(Symbol::Var(var), offset) {
            self.e.ins(word, &format!("$t0, {to}-{}($gp)", self.gp));
        } else {
            self.e.ins("lui", &format!("$t1, %hi({to})"));
            self.e.ins(word, &format!("$t0, %lo({to})($t1)"));
        }
    }

    fn copy(&mut self, var: usize, image: &str) {
        let (name, size) = (self.e.symbol(Symbol::Var(var), 0), self.p.size(&self.p.vars[var].ty));
        let words = self.p.vars[var].at.is_none_or(|at| at % 4 == 0) && size % 4 == 0;
        let (load, store, step) = if words { ("lw", "sw", 4) } else { ("lbu", "sb", 1) };
        let l = self.label();
        self.e.ins("la", &format!("$t0, {image}"));
        self.e.ins("la", &format!("$t1, {name}"));
        self.e.ins("la", &format!("$t2, {image}+{size}"));
        self.e.label(&l);
        self.e.ins(load, "$t3, 0($t0)");
        self.e.ins("addiu", &format!("$t0, $t0, {step}"));
        self.e.ins(store, "$t3, 0($t1)");
        self.e.ins("bne", &format!("$t0, $t2, {l}"));
        self.e.ins("addiu", &format!("$t1, $t1, {step}"));
    }
}
