//! A whole program for a machine with a 6502: its start, functions, data, vectors and variables.

use super::ins::Routine;
use super::{runtime, Built};
use crate::backend::accumulator::alloc::Spot;
use crate::backend::{largest, numbers};
use crate::emit::Emitter;
use crate::hir::*;
use crate::ir::Function;
use crate::target::Region;
use necroassembler::Diagnostic;

/// Variables with this many bytes or fewer to clear or to start with get them one by one.
const FEW: usize = 8;
/// The pages that one loop reaches, each with an instruction of its own.
const PAGES: u32 = 6;

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

pub fn program(p: &Program, code: &[Option<Function>], e: &mut Emitter) -> Result<()> {
    let region = region(p)?;
    check_data(p, region)?;
    let b = super::build(p, code, e)?;
    e.comment(&format!("Made by Ghoul from {}, for {}.", p.files[0], p.target.name));
    if p.target.name == "nes" {
        e.line("");
        e.cartridge();
        if !p.cartridge.iter().any(|c| c.0 == "prg_roms") {
            e.ins(".cartridge_prg_roms", "1");
        }
    }
    let variables = e.unique("variables");
    b.equates(e, &variables, false);
    e.line("");
    e.ins(".org", &format!("${:04X}", region.start));
    if p.target.name == "c64" {
        e.ins(".basic_sys", "");
    }
    let (reset, unused) = (e.unique("reset"), e.unique("unused_interrupt"));
    e.label(&reset);
    e.ins("CLD", "");
    e.ins("LDX", "#$FF");
    e.ins("TXS", "");
    let images = b.start_values(e);
    // the start runs into `main`
    let others = (0..p.funcs.len()).filter(|i| *i != p.main);
    for f in std::iter::once(p.main).chain(others).filter(|f| b.code[*f].is_some()) {
        b.function(f, e);
    }
    b.routines(e);
    let vectors = p.target.program.end == 0xFFFA;
    let handler = |at: i64| p.funcs.iter().position(|f| f.vector.is_some_and(|v| v.address == at));
    let needs_unused = vectors && (handler(0xFFFA).is_none() || handler(0xFFFE).is_none());
    if needs_unused {
        e.section("where the interrupts without a handler go");
        e.label(&unused);
        e.ins("JMP", &unused);
    }
    let own = |d: &Data| d.at.is_none() && d.rom.is_none();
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
    if vectors {
        e.section("the vectors: NMI, reset and IRQ");
        e.ins(".goto", "$FFFA");
        let name = |e: &Emitter, at| handler(at).map_or(unused.clone(), |f| e.symbol(Symbol::Func(f), 0));
        let list = [name(e, 0xFFFA), reset, name(e, 0xFFFE)];
        e.ins(".dw", &list.join(", "));
    }
    b.equates(e, &variables, true);
    // the header says how many there are, so they are all here, even without data
    let tile_roms = setting(p, "chr_roms").unwrap_or(0);
    if tile_roms > 0 {
        e.section("the tiles");
        e.ins(".org", "$0000 $1FFF");
        for (i, d) in p.data.iter().enumerate().filter(|(_, d)| d.rom.is_some()) {
            let name = e.symbol(Symbol::Data(i), 0);
            e.data(d, &name);
        }
        e.own();
        (1..tile_roms).for_each(|_| e.ins(".org", "$0000 $1FFF"));
    }
    Ok(())
}

/// A number of the `cartridge` block.
fn setting(p: &Program, name: &str) -> Option<i64> {
    p.cartridge.iter().find(|c| c.0 == name).map(|c| if let Setting::Num(n) = c.1 { n } else { 0 })
}

/// The memory of the program; on the NES the cartridge says how much there is.
fn region(p: &Program) -> Result<Region> {
    let error = |message: String| Err(vec![Diagnostic::error(p.funcs[p.main].span, message)]);
    let region = p.target.program;
    if p.data.iter().any(|d| d.rom.is_some()) && setting(p, "chr_roms").is_none_or(|n| n == 0) {
        let d = p.data.iter().find(|d| d.rom.is_some()).unwrap();
        let message = "data in chr needs a tile ROM: add 'chr_roms: 1' to the cartridge block";
        return Err(vec![Diagnostic::error(d.span, message)]);
    }
    match setting(p, "prg_roms") {
        None | Some(1) => Ok(region),
        Some(2) => Ok(Region { start: 0x8000, ..region }),
        Some(n) => error(format!("a Ghoul program has 1 or 2 'prg_roms', not {n}")),
    }
}

/// The constant data must be where the program can be. Code that takes the last of the room is left to an
/// `.assert`.
fn check_data(p: &Program, region: Region) -> Result<()> {
    let mut errors = Vec::new();
    for d in p.data.iter().filter(|d| d.rom.is_none()) {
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
    for (chr, room) in [(false, region.end - region.start), (true, 0x2000)] {
        let list: Vec<&Data> = p.data.iter().filter(|d| d.rom.is_some() == chr).collect();
        let taken = list.iter().fold(0u32, |n, d| n.saturating_add(p.size(&d.ty)));
        if taken > room {
            let first = list.iter().max_by_key(|d| p.size(&d.ty)).unwrap();
            let message = format!(
                "the {} takes {taken} bytes, {} more than there are on {}: the largest are {}",
                if chr { "data in chr" } else { "constant data" },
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

/// Memory to clear: a name for its start, the address if it is known, and its bytes.
struct Part {
    name: String,
    at: Option<u32>,
    len: u32,
}

impl Built<'_> {
    /// Names what has a known address, or with `after` what comes after the program.
    fn equates(&self, e: &mut Emitter, variables: &str, after: bool) {
        let p = self.p;
        if after && self.layout.after == 0 {
            return;
        }
        let mut vars: Vec<(String, Spot)> = Vec::new();
        for (i, spot) in self.layout.vars.iter().enumerate() {
            vars.push((e.symbol(Symbol::Var(i), 0), *spot));
        }
        let mut homes: Vec<_> = self.layout.homes.iter().map(|(h, s)| (*h, *s)).collect();
        homes.sort_by_key(|h| h.0);
        let homes = homes.into_iter().map(|(h, s)| (self.names[&h].clone(), s)).collect();
        if after {
            e.section("the memory after the program");
            e.label(variables);
        }
        for (title, list) in [("variables", vars), ("locals", homes)] {
            let list: Vec<_> = list.into_iter().filter(|x| matches!(x.1, Spot::After(_)) == after).collect();
            if list.is_empty() {
                continue;
            }
            if !after {
                e.section(title);
            }
            for (name, spot) in list {
                match spot {
                    Spot::At(at) if at < 0x100 => e.line(&format!("{name:<15} = ${at:02X}")),
                    Spot::At(at) => e.line(&format!("{name:<15} = ${at:04X}")),
                    Spot::After(0) => e.line(&format!("{name:<15} = {variables}")),
                    Spot::After(n) => e.line(&format!("{name:<15} = {variables}+{n}")),
                }
            }
        }
        if after {
            let (end, len) = (p.target.variables.end, self.layout.after);
            let by_size = p.vars.iter().filter(|v| v.at.is_none()).max_by_key(|v| p.size(&v.ty));
            e.at(by_size.map_or(p.funcs[p.main].span, |v| v.span));
            let list = p.vars.iter().filter(|v| v.at.is_none() && !v.zero_page);
            let list = largest(list.map(|v| (format!("'{}'", v.name), p.size(&v.ty))).collect());
            let list = if list.is_empty() { String::new() } else { format!(": the largest are {list}") };
            let message = format!("the {len} bytes of variables after the program go past ${:04X}{list}", end - 1);
            e.ins(".assert", &format!("{variables}+{len}<=${end:X},\"{message}\""));
            e.own();
        }
    }

    /// Checks where the program ends, before what is placed with `@`.
    fn ends(&self, e: &mut Emitter, region: Region) {
        let p = self.p;
        e.own();
        // what is placed after its start
        let vars = p.vars.iter().filter_map(|v| Some((v.at? as u32, &v.name, v.span)));
        let data = p.data.iter().filter_map(|d| Some((d.at? as u32, &d.name, d.span)));
        let first = vars.chain(data).filter(|x| (region.start..region.end).contains(&x.0)).min_by_key(|x| x.0);
        if p.target.name == "apple2" {
            e.ins(".if", "*>$2000");
            e.at(p.funcs[p.main].span);
            let message = "the program goes past $1FFF, into the first page of hi-res graphics";
            e.ins(".warning", &format!("\"{message}\""));
            e.own();
            e.ins(".endif", "");
        }
        if let Some((at, name, span)) = first {
            e.at(span);
            e.ins(".assert", &format!("*<=${at:04X},\"the program runs into '{name}' at ${at:04X}\""));
            e.own();
            return;
        }
        let largest_data = p.data.iter().filter(|d| d.rom.is_none()).max_by_key(|d| p.size(&d.ty));
        e.at(largest_data.map_or(p.funcs[p.main].span, |d| d.span));
        let list =
            largest(p.data.iter().filter(|d| d.rom.is_none()).map(|d| (format!("'{}'", d.name), p.size(&d.ty))).collect());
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
        order.sort_by_key(|i| match self.layout.vars[*i] {
            Spot::At(at) => (0, at),
            Spot::After(n) => (1, n),
        });
        for i in order {
            let len = p.size(&p.vars[i].ty);
            let at = match self.layout.vars[i] {
                Spot::At(at) => Some(at),
                Spot::After(_) => None,
            };
            if let Some(last) = parts.last_mut() {
                let follows = match (last.at, at) {
                    (Some(a), Some(b)) => b <= a + last.len,
                    (a, b) => a == b,
                };
                if follows {
                    // what is placed with `@` can go over something else
                    let end = at.zip(last.at).map_or(last.len + len, |(b, a)| b + len - a);
                    last.len = last.len.max(end);
                    continue;
                }
            }
            parts.push(Part { name: e.symbol(Symbol::Var(i), 0), at, len });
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
                            bytes.push((offset + k, if n < 10 { format!("#{n}") } else { format!("#${n:02X}") }));
                        }
                        Value::Address(s, n) if k < 2 => {
                            let name = e.symbol(*s, *n);
                            let name = if *n == 0 { name } else { format!("({name})") };
                            bytes.push((offset + k, format!("#{}{name}", if k == 0 { '<' } else { '>' })));
                        }
                        _ => {}
                    }
                }
            }
            if listed && bytes.is_empty() {
                continue;
            }
            e.at(v.span);
            if listed && bytes.len() <= FEW {
                for (offset, value) in bytes {
                    if a.as_ref() != Some(&value) {
                        e.ins("LDA", &value);
                    }
                    let to = e.symbol(Symbol::Var(i), offset as i64);
                    e.ins("STA", &to);
                    a = Some(value);
                }
                continue;
            }
            let image = e.unique(&format!("{}_start", v.name));
            let at = match self.layout.vars[i] {
                Spot::At(at) => Some(at),
                Spot::After(_) => None,
            };
            let part = Part { name: e.symbol(Symbol::Var(i), 0), at, len: p.size(&v.ty) };
            self.repeat(e, Some(&image), &part, &mut labels, &mut a);
            images.push((i, image));
        }
        images
    }

    /// Clears memory, or copies an image to it.
    fn repeat(&self, e: &mut Emitter, from: Option<&str>, to: &Part, labels: &mut u32, a: &mut Option<String>) {
        let zero = Some("#0".to_string());
        if from.is_none() && *a != zero {
            e.ins("LDA", "#0");
        }
        *a = if from.is_none() { zero } else { None };
        let plus = |name: &str, n: u32| if n == 0 { name.to_string() } else { format!("{name}+{n}") };
        if from.is_none() && to.len as usize <= FEW {
            (0..to.len).for_each(|n| e.ins("STA", &plus(&to.name, n)));
            return;
        }
        let mut label = || {
            *labels += 1;
            format!(".L{labels}")
        };
        let whole = to.len / 256;
        let rest = to.len % 256;
        let short = to.at.is_some_and(|at| at < 0x100);
        let mut turn = |e: &mut Emitter, from_page: u32, pages: u32, len: u32| {
            let l = label();
            e.ins("LDX", "#0");
            e.label(&l);
            for n in from_page..from_page + pages {
                if let Some(from) = from {
                    e.ins("LDA", &format!("{},X", plus(from, 256 * n)));
                }
                e.ins("STA", &format!("{},X", plus(&to.name, 256 * n)));
            }
            e.ins("INX", "");
            if len < 256 {
                e.ins("CPX", &format!("#{len}"));
            }
            e.ins("BNE", &l);
            l
        };
        debug_assert!(!short || whole <= 1);
        if whole <= PAGES {
            if whole > 0 {
                turn(e, 0, whole, 256);
            }
        } else {
            // the program is in RAM where there is this much of it: the loop goes on by changing itself
            e.ins("LDY", &format!("#{whole}"));
            let l = turn(e, 0, 1, 256);
            if from.is_some() {
                e.ins("INC", &format!("{l}+2"));
                e.ins("INC", &format!("{l}+5"));
            } else {
                e.ins("INC", &format!("{l}+2"));
            }
            e.ins("DEY", "");
            e.ins("BNE", &l);
        }
        if rest > 0 {
            turn(e, whole, 1, rest);
        }
    }

    // --- the compiler's own routines ------------------------------------------------------------

    fn routines(&self, e: &mut Emitter) {
        for (level, r) in &self.routines {
            e.section(runtime::title(*r));
            e.label(&self.routine_names[&(*level, *r)].clone());
            let part = |name: &str| {
                let n = ["A", "B", "REST", "SIGN"].iter().position(|x| *x == name)?;
                self.names.get(&super::Home::Math(*level, n as u8))
            };
            for l in runtime::body(*r) {
                if let Some(label) = l.strip_suffix(':') {
                    e.label(label);
                    continue;
                }
                let (word, operand) = l.split_once(' ').unwrap_or((&l, ""));
                let operand = match operand.split_once('+') {
                    Some((name, "0")) if part(name).is_some() => part(name).unwrap().clone(),
                    Some((name, n)) if part(name).is_some() => format!("{}+{n}", part(name).unwrap()),
                    _ if operand == "UNSIGNED" => {
                        let Routine::DivideSigned(n) = r else { unreachable!("the only one that calls another") };
                        self.routine_names[&(*level, Routine::DivideUnsigned(*n))].clone()
                    }
                    _ => operand.to_string(),
                };
                e.ins(word, &operand);
            }
        }
    }
}
