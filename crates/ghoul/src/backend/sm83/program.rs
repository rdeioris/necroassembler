//! A whole program for the Game Boy: its vectors, header, start, functions, data, banks and variables.

use super::{runtime, Built, Home};
use crate::backend::accumulator::alloc::Spot;
use crate::backend::{largest, numbers};
use crate::emit::Emitter;
use crate::hir::*;
use crate::ir::Function;
use crate::target::Region;
use necroassembler::Diagnostic;

/// Variables with this many bytes or fewer to clear or to start with get them one by one.
const FEW: usize = 8;

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

pub fn program(p: &Program, code: &[Option<Function>], e: &mut Emitter) -> Result<()> {
    let banks = p.data.iter().filter_map(|d| d.bank).max();
    let region = Region { end: if banks.is_some() { 0x4000 } else { 0x8000 }, ..p.target.program };
    check_data(p, region, banks)?;
    let b = super::build(p, code, e)?;
    e.comment(&format!("Made by Ghoul from {}, for {}.", p.files[0], p.target.name));
    b.equates(e);
    let (reset, unused) = (e.unique("reset"), e.unique("unused_interrupt"));
    e.section("the interrupts");
    e.ins(".org", &format!("$0000 ${:04X}", region.end - 1));
    let mut needs_unused = false;
    for v in p.target.vectors {
        let handler = p.funcs.iter().position(|f| f.vector.is_some_and(|x| x.address == v.address));
        needs_unused |= handler.is_none();
        let name = handler.map_or(unused.clone(), |f| e.symbol(Symbol::Func(f), 0));
        e.ins(".goto", &format!("${:04X}", v.address));
        e.ins("JP", &name);
    }
    e.section("the header");
    e.ins(".goto", "$0100");
    e.ins(".cartridge", &reset);
    e.cartridge_fields();
    e.line("");
    e.label(&reset);
    e.ins("LD", &format!("SP,${:04X}", p.target.variables.end));
    let images = b.start_values(e);
    // the start runs into `main`
    let others = (0..p.funcs.len()).filter(|i| *i != p.main);
    for f in std::iter::once(p.main).chain(others).filter(|f| b.code[*f].is_some()) {
        b.function(f, e);
    }
    b.routines(e);
    if needs_unused {
        e.section("where the interrupts without a handler go");
        e.label(&unused);
        e.ins("JR", &unused);
    }
    let own = |d: &Data| d.at.is_none() && d.bank.is_none();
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
        e.label(&name);
        e.value(&v.ty, v.value.as_ref().unwrap());
    }
    b.ends(e, region);
    let mut placed: Vec<usize> = (0..p.data.len()).filter(|i| p.data[*i].at.is_some()).collect();
    placed.sort_by_key(|i| p.data[*i].at);
    for i in placed {
        e.at(p.data[i].span);
        e.ins(".goto", &format!("${:04X}", p.data[i].at.unwrap()));
        let name = e.symbol(Symbol::Data(i), 0);
        e.data(&p.data[i], &name);
    }
    e.own();
    if let Some(last) = banks {
        // a cartridge has a power of two of them, the program's included
        for n in 1..(last + 1).next_power_of_two() {
            e.section(&format!("bank {n}"));
            e.ins(".org", "$4000 $7FFF");
            for (i, d) in p.data.iter().enumerate().filter(|(_, d)| d.bank == Some(n)) {
                let name = e.symbol(Symbol::Data(i), 0);
                e.data(d, &name);
            }
            e.own();
        }
    }
    Ok(())
}

/// The constant data must be where the program can be, or fit in its bank. Code that takes the last of the
/// room is left to an `.assert`.
fn check_data(p: &Program, region: Region, banks: Option<u32>) -> Result<()> {
    let mut errors = Vec::new();
    for d in &p.data {
        let Some(at) = d.at else { continue };
        if at < region.start as i64 || at + p.size(&d.ty) as i64 > region.end as i64 {
            let message = format!(
                "'{}' is outside the program's memory on {}, ${:04X} to ${:04X}",
                d.name,
                p.target.name,
                region.start,
                region.end - 1
            );
            errors.push(Diagnostic::error(d.span, message));
        }
    }
    if let Some(d) = p.data.iter().find(|d| d.bank.is_some()) {
        if !p.cartridge.iter().any(|c| c.0 == "type") {
            let message = "data in a bank needs a cartridge that can switch them: say which with 'type' in the \
                           cartridge block, as in 'type: $19'";
            errors.push(Diagnostic::error(d.span, message));
        }
    }
    for bank in std::iter::once(None).chain((1..=banks.unwrap_or(0)).map(Some)) {
        let room = if bank.is_some() { 0x4000 } else { region.end - region.start };
        let list: Vec<&Data> = p.data.iter().filter(|d| d.bank == bank).collect();
        let taken = list.iter().fold(0u32, |n, d| n.saturating_add(p.size(&d.ty)));
        if taken > room {
            let first = list.iter().max_by_key(|d| p.size(&d.ty)).unwrap();
            let message = format!(
                "the {} takes {taken} bytes, {} more than there are on {}: the largest are {}",
                bank.map_or("constant data".into(), |n| format!("data in bank {n}")),
                taken - room,
                p.target.name,
                largest(list.iter().map(|d| (format!("'{}'", d.name), p.size(&d.ty))).collect())
            );
            errors.push(Diagnostic::error(first.span, message));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Memory to clear: a name for its start, the address, and its bytes.
struct Part {
    name: String,
    at: u32,
    len: u32,
}

fn at(spot: Spot) -> u32 {
    match spot {
        Spot::At(at) => at,
        Spot::After(_) => unreachable!("the variables are not after the program"),
    }
}

impl Built<'_> {
    fn equates(&self, e: &mut Emitter) {
        let vars: Vec<(String, Spot)> =
            self.layout.vars.iter().enumerate().map(|(i, s)| (e.symbol(Symbol::Var(i), 0), *s)).collect();
        let mut homes: Vec<_> = self.layout.homes.iter().map(|(h, s)| (*h, *s)).collect();
        homes.sort_by_key(|h| h.0);
        let homes: Vec<_> = homes.into_iter().map(|(h, s)| (self.names[&h].clone(), s)).collect();
        for (title, list) in [("variables", vars), ("locals", homes)] {
            if !list.is_empty() {
                e.section(title);
                list.iter().for_each(|(name, s)| e.line(&format!("{name:<15} = ${:04X}", at(*s))));
            }
        }
    }

    /// Checks where the program ends, before what is placed with `@`.
    fn ends(&self, e: &mut Emitter, region: Region) {
        let p = self.p;
        e.own();
        let first = p.data.iter().filter_map(|d| Some((d.at?, &d.name, d.span))).min_by_key(|x| x.0);
        if let Some((at, name, span)) = first {
            e.at(span);
            e.ins(".assert", &format!("*<=${at:04X},\"the program runs into '{name}' at ${at:04X}\""));
            e.own();
            return;
        }
        let data: Vec<&Data> = p.data.iter().filter(|d| d.bank.is_none()).collect();
        let most = data.iter().max_by_key(|d| p.size(&d.ty));
        e.at(most.map_or(p.funcs[p.main].span, |d| d.span));
        let list = largest(data.iter().map(|d| (format!("'{}'", d.name), p.size(&d.ty))).collect());
        let list = if list.is_empty() { String::new() } else { format!(": its largest data are {list}") };
        let message = format!("the program goes past ${:04X}{list}", region.end - 1);
        e.ins(".assert", &format!("*<=${:04X},\"{message}\"", region.end));
        e.own();
    }

    // --- the start ------------------------------------------------------------------------------

    /// The memory of the top-level variables, with neighbours as one.
    fn parts(&self, e: &Emitter) -> Vec<Part> {
        let p = self.p;
        let mut parts: Vec<Part> = Vec::new();
        let mut order: Vec<usize> = (0..p.vars.len()).collect();
        order.sort_by_key(|i| at(self.layout.vars[*i]));
        for i in order {
            let (at, len) = (at(self.layout.vars[i]), p.size(&p.vars[i].ty));
            match parts.last_mut() {
                // what is placed with `@` can go over something else
                Some(last) if at <= last.at + last.len => last.len = last.len.max(at + len - last.at),
                _ => parts.push(Part { name: e.symbol(Symbol::Var(i), 0), at, len }),
            }
        }
        parts
    }

    /// Clears the variables and stores their initial values. Gives those that are copied from an image,
    /// with its name.
    fn start_values(&self, e: &mut Emitter) -> Vec<(usize, String)> {
        let p = self.p;
        let mut labels = 0;
        let mut a = None;
        for part in self.parts(e) {
            self.repeat(e, None, &part, &mut labels, &mut a);
        }
        let mut images = Vec::new();
        for (i, v) in p.vars.iter().enumerate() {
            let Some(value) = &v.value else { continue };
            let mut parts = Vec::new();
            let listed = numbers(p, &v.ty, value, 0, &mut parts);
            // one byte at a time, without the zeros that are there
            let mut bytes: Vec<(u32, String)> = Vec::new();
            for (offset, size, value) in &parts {
                for k in 0..*size {
                    match value {
                        Value::Num(n) if (n >> (8 * k)) as u8 == 0 => {}
                        Value::Num(n) => {
                            let n = (n >> (8 * k)) as u8;
                            bytes.push((offset + k, if n < 10 { n.to_string() } else { format!("${n:02X}") }));
                        }
                        Value::Address(s, n) if k < 2 => {
                            let name = e.symbol(*s, *n);
                            let name = if *n == 0 { name } else { format!("({name})") };
                            bytes.push((offset + k, format!("{}{name}", if k == 0 { '<' } else { '>' })));
                        }
                        _ => {}
                    }
                }
            }
            if listed && bytes.is_empty() {
                continue;
            }
            e.at(v.span);
            let from = at(self.layout.vars[i]);
            if listed && bytes.len() <= FEW {
                for (offset, value) in bytes {
                    if a.as_ref() != Some(&value) {
                        e.ins("LD", &format!("A,{value}"));
                    }
                    let to = e.symbol(Symbol::Var(i), offset as i64);
                    e.ins(word(from + offset), &format!("({to}),A"));
                    a = Some(value);
                }
                continue;
            }
            let image = e.unique(&format!("{}_start", v.name));
            let part = Part { name: e.symbol(Symbol::Var(i), 0), at: from, len: p.size(&v.ty) };
            self.repeat(e, Some(&image), &part, &mut labels, &mut a);
            images.push((i, image));
        }
        images
    }

    /// Clears memory, or copies an image to it.
    fn repeat(&self, e: &mut Emitter, from: Option<&str>, to: &Part, labels: &mut u32, a: &mut Option<String>) {
        let zero = Some("0".to_string());
        let few = from.is_none() && to.len as usize <= FEW;
        // the longer loop counts in B and C alone, and A stays
        if from.is_none() && *a != zero {
            e.ins("XOR", "A");
        }
        *a = if from.is_none() { zero } else { None };
        if few {
            for n in 0..to.len {
                let name = if n == 0 { to.name.clone() } else { format!("{}+{n}", to.name) };
                e.ins(word(to.at + n), &format!("({name}),A"));
            }
            return;
        }
        *labels += 1;
        let l = format!(".L{labels}");
        e.ins("LD", &format!("HL,{}", to.name));
        if let Some(from) = from {
            e.ins("LD", &format!("DE,{from}"));
        }
        let long = to.len > 256;
        if long {
            // B counts a part of 256 as a whole one
            e.ins("LD", &format!("BC,${:04X}", to.len.div_ceil(256) << 8 | to.len & 0xFF));
        } else {
            e.ins("LD", &format!("C,{}", to.len & 0xFF));
        }
        e.label(&l);
        if from.is_some() {
            e.ins("LD", "A,(DE)");
            e.ins("INC", "DE");
        }
        e.ins("LD", "(HL+),A");
        e.ins("DEC", "C");
        e.ins("JR", &format!("NZ,{l}"));
        if long {
            e.ins("DEC", "B");
            e.ins("JR", &format!("NZ,{l}"));
        }
    }

    // --- the compiler's own routines ------------------------------------------------------------

    fn routines(&self, e: &mut Emitter) {
        for (level, r) in &self.routines {
            e.section(r.title());
            e.label(&self.routine_names[&(*level, *r as u32)].clone());
            for l in runtime::body(*r) {
                if let Some(label) = l.strip_suffix(':') {
                    e.label(label);
                    continue;
                }
                let (word, operand) = l.split_once(' ').unwrap_or((&l, ""));
                let mut operand = operand.to_string();
                if operand == "UNSIGNED" {
                    let inner = r.inner().expect("only these call another");
                    operand = self.routine_names[&(*level, inner as u32)].clone();
                }
                // the longest name first, as the others are parts of it
                for (n, part) in [(2, "REST+"), (0, "A+"), (1, "B+")] {
                    let Some(at) = operand.find(part) else { continue };
                    let name = &self.names[&Home::Math(*level, n)];
                    operand.replace_range(at..at + part.len(), &format!("{name}+"));
                    operand = operand.replace("+0", "");
                    break;
                }
                e.ins(word, &operand);
            }
        }
    }
}

/// The instruction that writes A to an address.
fn word(at: u32) -> &'static str {
    if at >= 0xFF00 {
        "LDH"
    } else {
        "LD"
    }
}
