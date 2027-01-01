//! A whole program for a machine with a 68000: its start, functions, data and variables.

use super::runtime;
use crate::backend::{largest, numbers};
use crate::emit::Emitter;
use crate::hir::*;
use crate::ir::Function;
use necroassembler::Diagnostic;
use std::collections::BTreeSet;

/// The least room left for the stack beside the variables, and what the Amiga's stack takes.
const LEAST_STACK: u32 = 1024;
const AMIGA_STACK: u32 = 4096;
/// A variable with this many numbers or fewer to start with gets them one by one.
const FEW: usize = 8;

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

pub fn program(p: &Program, code: &[Option<Function>], e: &mut Emitter) -> Result<()> {
    e.comment(&format!("Made by Ghoul from {}, for {}.", p.files[0], p.target.name));
    let amiga = p.target.name == "amiga";
    let places = places(p)?;
    if amiga {
        // hunks: where they load is not known
        if let Some(d) = p.data.iter().find(|d| d.at.is_some()) {
            let message = "the Amiga loads a program wherever there is room, so its data can't be placed";
            return Err(vec![Diagnostic::error(d.span, message)]);
        }
        placed(p, &places, e, true);
        e.line("");
        e.ins("section", "program,code_c");
    } else {
        placed(p, &places, e, false);
    }
    let (start, stack) = (e.unique("start"), e.unique("stack"));
    let unused = e.unique("unused_interrupt");
    if !amiga {
        vectors(p, e, &start, &unused);
    }
    e.line("");
    e.label(&start);
    if amiga {
        e.ins("lea", &format!("{stack},sp"));
    }
    if !amiga {
        room_for_data(p)?;
    }
    let images = start_values(p, &places, e, amiga);
    // the start runs into `main`
    let mut used = BTreeSet::new();
    let mut errors = Vec::new();
    let others = (0..p.funcs.len()).filter(|i| *i != p.main);
    for f in std::iter::once(p.main).chain(others).filter_map(|i| code[i].as_ref()) {
        if let Err(d) = super::function(p, f, e, &mut used) {
            errors.push(d);
        }
    }
    if !errors.is_empty() {
        errors.sort_by_key(|e| (e.span.file, e.span.line, e.span.col));
        return Err(errors);
    }
    if used.contains(&super::Runtime::DivideSigned) {
        used.insert(super::Runtime::DivideUnsigned);
    }
    for r in runtime::ALL.into_iter().filter(|r| used.contains(r)) {
        e.section(runtime::title(r));
        let name = e.runtime(runtime::name(r));
        e.label(&name);
        let other = e.runtime(runtime::name(super::Runtime::DivideUnsigned));
        e.line(runtime::body(r).trim_start_matches('\n').trim_end().replace("UNSIGNED", &other).as_str());
    }
    if !amiga {
        e.section("where the interrupts without a handler go");
        e.label(&unused);
        e.ins("bra", &unused);
    }
    if p.data.iter().any(|d| d.rom.is_none()) || !images.is_empty() {
        e.section("data");
    }
    for (i, d) in p.data.iter().enumerate().filter(|(_, d)| d.at.is_none() && d.rom.is_none()) {
        let name = e.symbol(Symbol::Data(i), 0);
        e.data(d, &name);
    }
    for (i, name) in images {
        let v = &p.vars[i];
        e.at(v.span);
        e.ins("even", "");
        e.label(&name);
        e.value(&v.ty, v.value.as_ref().unwrap());
    }
    let mut fixed: Vec<usize> = (0..p.data.len()).filter(|i| p.data[*i].at.is_some()).collect();
    fixed.sort_by_key(|i| p.data[*i].at);
    for i in fixed {
        e.at(p.data[i].span);
        e.ins(".goto", &format!("${:X}", p.data[i].at.unwrap()));
        let name = e.symbol(Symbol::Data(i), 0);
        e.data(&p.data[i], &name);
    }
    e.own();
    if amiga {
        e.line("");
        e.ins("section", "variables,bss_c");
        for (i, v) in p.vars.iter().enumerate().filter(|(_, v)| v.at.is_none()) {
            let name = e.symbol(Symbol::Var(i), 0);
            e.label(&name);
            e.ins("ds.b", &p.size(&v.ty).next_multiple_of(2).to_string());
        }
        e.ins("ds.b", &AMIGA_STACK.to_string());
        e.label(&stack);
    } else {
        let end = p.target.program.end;
        // an error about the largest data, or about `main`
        let largest = p.data.iter().filter(|d| d.rom.is_none()).max_by_key(|d| p.size(&d.ty)).map_or(p.funcs[p.main].span, |d| d.span);
        e.ins("even", "");
        e.at(largest);
        let message = format!("the program does not fit in the {} KB of a cartridge", end >> 10);
        // no spaces: an operand of Motorola syntax ends at the first
        e.ins(".assert", &format!("*<=${end:X},\"{message}\""));
        e.own();
        roms(p, e);
    }
    Ok(())
}

/// The data of the other chips' ROMs.
fn roms(p: &Program, e: &mut Emitter) {
    for rom in p.target.roms {
        let list: Vec<usize> = (0..p.data.len()).filter(|i| p.data[*i].rom == Some(*rom)).collect();
        if list.is_empty() {
            continue;
        }
        e.section(&format!("what goes in {rom}"));
        e.ins(&format!(".{rom}"), "");
        for i in list {
            let name = e.symbol(Symbol::Data(i), 0);
            e.data(&p.data[i], &name);
        }
        e.own();
    }
}

/// The constant data alone may not fit; code that takes the last of the room is left to an `.assert`.
fn room_for_data(p: &Program) -> Result<()> {
    let region = p.target.program;
    let own = |d: &&Data| d.at.is_none() && d.rom.is_none();
    let taken = p.data.iter().filter(own).fold(0u32, |n, d| n.saturating_add(p.size(&d.ty)));
    let room = region.end - region.start;
    let Some(first) = p.data.iter().filter(own).max_by_key(|d| p.size(&d.ty)).filter(|_| taken > room) else {
        return Ok(());
    };
    let message = format!(
        "the constant data takes {taken} bytes, {} more than there are on {}: the largest are {}",
        taken - room,
        p.target.name,
        largest(p.data.iter().filter(own).map(|d| (format!("'{}'", d.name), p.size(&d.ty))).collect())
    );
    Err(vec![Diagnostic::error(first.span, message)])
}

/// Where each variable is; on the Amiga, how far from the first.
fn places(p: &Program) -> Result<Vec<u32>> {
    let amiga = p.target.name == "amiga";
    let region = p.target.variables;
    let fixed: Vec<(u32, u32)> =
        p.vars.iter().filter_map(|v| v.at.map(|at| (at as u32, (at as u32).saturating_add(p.size(&v.ty))))).collect();
    let mut at = region.start;
    let mut places = Vec::new();
    let mut errors = Vec::new();
    for v in &p.vars {
        let size = p.size(&v.ty).next_multiple_of(2);
        if let Some(fixed) = v.at {
            if fixed % 2 != 0 && even(p, &v.ty) {
                let message = format!("'{}' has numbers of more than a byte, which need an even address", v.name);
                errors.push(Diagnostic::error(v.span, message));
            }
            places.push(fixed as u32);
            continue;
        }
        while let Some(f) = fixed.iter().find(|f| !amiga && at < f.1 && f.0 < at.saturating_add(size)) {
            at = f.1.next_multiple_of(2);
        }
        places.push(at);
        at = at.saturating_add(size);
    }
    let room = region.end - region.start - if amiga { 0 } else { LEAST_STACK };
    let taken = at - region.start;
    if taken > room {
        let own = p.vars.iter().filter(|v| v.at.is_none());
        let first = own.clone().max_by_key(|v| p.size(&v.ty)).expect("something takes them");
        let list = largest(own.map(|v| (format!("'{}'", v.name), p.size(&v.ty))).collect());
        let message = format!(
            "the variables take {taken} bytes, {} more than there are for them on {}: the largest are {}",
            taken - room,
            p.target.name,
            list
        );
        errors.push(Diagnostic::error(first.span, message));
    }
    if errors.is_empty() {
        Ok(places)
    } else {
        Err(errors)
    }
}

fn even(p: &Program, ty: &Ty) -> bool {
    match ty {
        Ty::Array(item, _) => even(p, item),
        Ty::Struct(s) => p.structs[*s].align > 1,
        ty => p.size(ty) > 1,
    }
}

/// Names the variables whose address is known: all, or those placed with `@`.
fn placed(p: &Program, places: &[u32], e: &mut Emitter, only: bool) {
    let list: Vec<usize> = (0..p.vars.len()).filter(|i| !only || p.vars[*i].at.is_some()).collect();
    if !list.is_empty() {
        e.section("variables");
    }
    for i in list {
        let name = e.symbol(Symbol::Var(i), 0);
        e.line(&format!("{name:<15} equ     ${:X}", places[i]));
    }
}

fn vectors(p: &Program, e: &mut Emitter, start: &str, unused: &str) {
    e.section("the stack, the start and the other vectors");
    let neogeo = p.target.name == "neogeo";
    if neogeo {
        // the system ROM starts first, and has the RAM above the stack
        e.ins("dc.l", &format!("${:X},$C00402", p.target.variables.end));
    } else {
        e.ins("dc.l", &format!("$01000000,{start}"));
    }
    let handler = |n: i64| {
        let i = p.funcs.iter().position(|f| f.vector.is_some_and(|v| v.address == 4 * n));
        i.map(Symbol::Func)
    };
    let mut n = 2;
    while n < 64 {
        let name = handler(n).map_or(unused.to_string(), |s| e.symbol(s, 0));
        let same = (n..64).take_while(|m| handler(*m) == handler(n)).count() as i64;
        if same == 1 {
            e.ins("dc.l", &name);
        } else {
            e.ins("dcb.l", &format!("{same},{name}"));
        }
        n += same;
    }
    e.line("");
    if !neogeo {
        return e.cartridge();
    }
    // what the system ROM calls, in the header's order, up to the last one the program has
    let entry = |n: &str| {
        p.cartridge.iter().find_map(|(name, s)| match s {
            Setting::Func(f) if name == n => Some(*f),
            _ => None,
        })
    };
    let last = p.target.entries.iter().rposition(|n| entry(n).is_some()).map_or(0, |i| i + 1);
    // the header has an `rts` at $140, for those a program doesn't have
    let others = p.target.entries[..last].iter();
    let others = others.map(|n| entry(n).map_or("$140".to_string(), |f| e.symbol(Symbol::Func(f), 0)));
    let list: Vec<String> = std::iter::once(start.to_string()).chain(others).collect();
    e.ins(".cartridge", &list.join(","));
    e.cartridge_fields();
}

/// Clears the variables and stores their initial values. Gives those that are copied from an image, with
/// its name.
fn start_values(p: &Program, places: &[u32], e: &mut Emitter, amiga: bool) -> Vec<(usize, String)> {
    let mut labels = 0;
    let mut label = || {
        labels += 1;
        format!(".L{labels}")
    };
    let own: Vec<usize> = (0..p.vars.len()).filter(|i| p.vars[*i].at.is_none()).collect();
    if let (Some(first), Some(last)) = (own.first(), own.last()) {
        let end = places[*last] + p.size(&p.vars[*last].ty);
        let len = end - places[*first];
        // what is placed with `@` between them is a variable too, and starts at zero as well
        clear(e, *first, len.next_multiple_of(4), true, &mut label);
    }
    for (i, v) in p.vars.iter().enumerate() {
        let inside = own.first().zip(own.last()).is_some_and(|(a, b)| (places[*a]..places[*b]).contains(&places[i]));
        if v.at.is_some() && (amiga || !inside) {
            let size = p.size(&v.ty);
            clear(e, i, size, places[i].is_multiple_of(2) && size.is_multiple_of(4), &mut label);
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
        e.at(v.span);
        if listed && parts.len() <= FEW {
            for (offset, size, value) in parts {
                let to = e.symbol(Symbol::Var(i), offset as i64);
                let word = match size {
                    1 => "move.b",
                    2 => "move.w",
                    _ => "move.l",
                };
                let value = match value {
                    Value::Address(s, n) => e.symbol(*s, *n),
                    Value::Num(n) if n.abs() < 1024 => n.to_string(),
                    Value::Num(n) => format!("${:X}", crate::check::fold::wrap(*n, size, false)),
                    _ => unreachable!("lists are taken apart"),
                };
                e.ins(word, &format!("#{value},{to}"));
            }
            continue;
        }
        let image = e.unique(&format!("{}_start", v.name));
        let size = p.size(&v.ty);
        let name = e.symbol(Symbol::Var(i), 0);
        e.ins("lea", &format!("{image},a0"));
        e.ins("lea", &format!("{name},a1"));
        let mut left = size;
        if places[i].is_multiple_of(2) && size >= 4 {
            repeat(e, "move.l", "(a0)+,(a1)+", size / 4, &mut label);
            left = size % 4;
        }
        if left > 0 {
            repeat(e, "move.b", "(a0)+,(a1)+", left, &mut label);
        }
        images.push((i, image));
    }
    images
}

fn clear(e: &mut Emitter, var: usize, len: u32, longs: bool, label: &mut dyn FnMut() -> String) {
    let name = e.symbol(Symbol::Var(var), 0);
    e.ins("lea", &format!("{name},a0"));
    e.ins("moveq", "#0,d0");
    if longs {
        repeat(e, "move.l", "d0,(a0)+", len / 4, label);
    } else {
        repeat(e, "move.b", "d0,(a0)+", len, label);
    }
}

fn repeat(e: &mut Emitter, word: &str, operands: &str, times: u32, label: &mut dyn FnMut() -> String) {
    if times <= 2 {
        (0..times).for_each(|_| e.ins(word, operands));
        return;
    }
    let l = label();
    match times {
        3..=128 => e.ins("moveq", &format!("#{times}-1,d1")),
        129..=0x1_0000 => e.ins("move.w", &format!("#{times}-1,d1")),
        _ => e.ins("move.l", &format!("#{times},d1")),
    }
    e.label(&l);
    e.ins(word, operands);
    if times <= 0x1_0000 {
        e.ins("dbf", &format!("d1,{l}"));
    } else {
        e.ins("subq.l", "#1,d1");
        e.ins("bne", &l);
    }
}
