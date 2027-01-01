//! A whole program for the Super Nintendo: its start, functions, data and vectors, in the banks of a LoROM
//! cartridge.

use super::ins::{Home, Routine};
use super::{runtime, Built};
use crate::backend::accumulator::alloc::Spot;
use crate::backend::{largest, numbers};
use crate::emit::Emitter;
use crate::hir::*;
use crate::ir::Function;
use crate::target::Region;
use necroassembler::Diagnostic;

/// Variables with this many words or fewer to clear or to start with get them one by one.
const FEW: usize = 8;
/// Where the part of a bank that is ROM starts.
const ROM: u32 = 0x8000;
/// The vectors, by the names that the assembler has for them.
const VECTORS: [(&str, i64); 5] =
    [("nmi", 0xFFEA), ("irq", 0xFFEE), ("cop", 0xFFE4), ("brk", 0xFFE6), ("abort", 0xFFE8)];

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

pub fn program(p: &Program, code: &[Option<Function>], e: &mut Emitter) -> Result<()> {
    check_data(p)?;
    let b = super::build(p, code, e)?;
    e.comment(&format!("Made by Ghoul from {}, for {}.", p.files[0], p.target.name));
    e.line("");
    e.cartridge();
    let (reset, unused) = (e.unique("reset"), e.unique("unused_interrupt"));
    e.ins(".cartridge_reset", &reset);
    for (name, at) in VECTORS {
        let handler = p.funcs.iter().position(|f| f.vector.is_some_and(|v| v.address == at));
        let to = handler.map_or(unused.clone(), |f| e.symbol(Symbol::Func(f), 0));
        e.ins(&format!(".cartridge_{name}"), &to);
    }
    e.ins(".smart", "");
    b.equates(e);
    e.line("");
    e.ins(".org", "$008000 $00FFBF");
    e.label(&reset);
    e.ins("CLC", "");
    e.ins("XCE", "");
    e.ins("REP", "#$38");
    e.ins("LDX", "#$1FFF");
    e.ins("TXS", "");
    let images = b.start_values(e);
    // the start runs into `main`
    let others = (0..p.funcs.len()).filter(|i| *i != p.main);
    for f in std::iter::once(p.main).chain(others).filter(|f| b.code[*f].is_some()) {
        b.function(f, e);
    }
    b.routines(e);
    e.section("where the interrupts without a handler go");
    e.label(&unused);
    e.ins("JMP", &unused);
    let own = |d: &Data| d.at.is_none() && !d.far;
    let (far_images, images): (Vec<_>, Vec<_>) = images.into_iter().partition(|(i, _)| p.vars[*i].far);
    if p.data.iter().any(own) || !images.is_empty() {
        e.section("data");
    }
    for (i, d) in p.data.iter().enumerate().filter(|(_, d)| own(d)) {
        let name = e.symbol(Symbol::Data(i), 0);
        e.data(d, &name);
    }
    images.iter().for_each(|x| image(p, e, x));
    b.ends(e);
    placed(p, e, 0);
    banks(p, e, &far_images)
}

fn image(p: &Program, e: &mut Emitter, (i, name): &(usize, String)) {
    let v = &p.vars[*i];
    e.at(v.span);
    e.label(name);
    e.value(&v.ty, v.value.as_ref().unwrap());
}

/// Writes what is placed in a bank with `@`.
fn placed(p: &Program, e: &mut Emitter, bank: u32) {
    let mut list: Vec<usize> =
        (0..p.data.len()).filter(|i| p.data[*i].at.is_some_and(|at| at as u32 >> 16 == bank)).collect();
    list.sort_by_key(|i| p.data[*i].at);
    for i in list {
        e.at(p.data[i].span);
        e.ins(".goto", &format!("${:06X}", p.data[i].at.unwrap()));
        let name = e.symbol(Symbol::Data(i), 0);
        e.data(&p.data[i], &name);
    }
    e.own();
}

/// Writes what is `in far`, each in the first bank with room for it.
fn banks(p: &Program, e: &mut Emitter, images: &[(usize, String)]) -> Result<()> {
    let Some((region, _)) = p.target.far else { return Ok(()) };
    enum Thing<'a> {
        Data(usize),
        Image(&'a (usize, String)),
    }
    let own = (0..p.data.len()).filter(|i| p.data[*i].far && p.data[*i].at.is_none());
    let mut list: Vec<(u32, Thing)> = own.map(|i| (p.size(&p.data[i].ty), Thing::Data(i))).collect();
    list.extend(images.iter().map(|x| (p.size(&p.vars[x.0].ty), Thing::Image(x))));
    let fixed: Vec<u32> = p.data.iter().filter_map(|d| d.at).map(|at| at as u32).filter(|at| *at >= 0x1_0000).collect();
    let last = fixed.iter().map(|at| at >> 16).max().unwrap_or(0);
    // what comes before the first thing placed in a bank
    let mut all: Vec<(u32, u32, Vec<Thing>)> = Vec::new();
    for bank in region.start >> 16..region.end >> 16 {
        let first = fixed.iter().filter(|at| **at >> 16 == bank).min();
        all.push((bank, first.map_or(0x1_0000, |at| at & 0xFFFF) - ROM, Vec::new()));
    }
    for (size, thing) in list {
        let Some(bank) = all.iter_mut().find(|b| b.1 >= size) else {
            let span = match thing {
                Thing::Data(i) => p.data[i].span,
                Thing::Image(x) => p.vars[x.0].span,
            };
            let room = (region.end - region.start) >> 17;
            let message = format!("there is no room for this: what is in far takes more than the {room} MB there are");
            return Err(vec![Diagnostic::error(span, message)]);
        };
        bank.1 -= size;
        bank.2.push(thing);
    }
    let end = all.iter().filter(|b| !b.2.is_empty()).map(|b| b.0).max().unwrap_or(0).max(last);
    if end == 0 {
        return Ok(());
    }
    // the header is the assembler's
    e.section("the other banks");
    e.ins(".org", "$00FFC0 $00FFFF");
    for (bank, _, things) in all.into_iter().take_while(|b| b.0 <= end) {
        e.ins(".org", &format!("${bank:02X}8000 ${bank:02X}FFFF"));
        for thing in things {
            match thing {
                Thing::Data(i) => {
                    let name = e.symbol(Symbol::Data(i), 0);
                    e.data(&p.data[i], &name);
                }
                Thing::Image(x) => image(p, e, x),
            }
            e.own();
        }
        placed(p, e, bank);
    }
    Ok(())
}

/// The constant data must be where the program can be. Code that takes the last of the room is left to an
/// `.assert`.
fn check_data(p: &Program) -> Result<()> {
    let mut errors = Vec::new();
    let region = p.target.program;
    let far = p.target.far.expect("the machine has banks").0;
    for d in &p.data {
        let Some(at) = d.at else { continue };
        let (at, size) = (at as u32, p.size(&d.ty));
        let inside = |r: Region| at >= r.start && at + size <= r.end;
        if !inside(region) && !(inside(far) && at & 0xFFFF >= ROM) {
            let message = format!(
                "'{}' is outside the program's memory on {}, ${:04X} to ${:04X}, and $8000 to $FFFF of the banks from ${:02X}",
                d.name,
                p.target.name,
                region.start,
                region.end - 1,
                far.start >> 16
            );
            errors.push(Diagnostic::error(d.span, message));
        }
    }
    let room = region.end - region.start;
    let list: Vec<&Data> = p.data.iter().filter(|d| !d.far).collect();
    let taken = list.iter().fold(0u32, |n, d| n.saturating_add(p.size(&d.ty)));
    if taken > room {
        let first = list.iter().max_by_key(|d| p.size(&d.ty)).unwrap();
        let message = format!(
            "the constant data takes {taken} bytes, {} more than there are in bank 0 on {}: the largest are {}; \
             'in far' puts one in another bank",
            taken - room,
            p.target.name,
            largest(list.iter().map(|d| (format!("'{}'", d.name), p.size(&d.ty))).collect())
        );
        errors.push(Diagnostic::error(first.span, message));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Memory to clear: a name for its start, its address, and its bytes.
struct Part {
    name: String,
    at: u32,
    len: u32,
}

impl Part {
    fn plus(&self, n: u32) -> String {
        // an address past bank 0 needs its bank
        let bank = if self.at > 0xFFFF { "f:" } else { "" };
        if n == 0 {
            format!("{bank}{}", self.name)
        } else {
            format!("{bank}{}+{n}", self.name)
        }
    }
}

fn at(spot: Spot) -> u32 {
    match spot {
        Spot::At(at) => at,
        Spot::After(_) => unreachable!("every address is known"),
    }
}

impl Built<'_> {
    /// Names what has an address of its own.
    fn equates(&self, e: &mut Emitter) {
        let vars = self.layout.vars.iter().enumerate().map(|(i, s)| (e.symbol(Symbol::Var(i), 0), *s)).collect();
        let mut homes: Vec<_> = self.layout.homes.iter().map(|(h, s)| (*h, *s)).collect();
        homes.sort_by_key(|h| h.0);
        let homes = homes.into_iter().map(|(h, s)| (self.names[&h].clone(), s)).collect();
        let lists: [(&str, Vec<(String, Spot)>); 2] = [("variables", vars), ("locals", homes)];
        for (title, list) in lists.into_iter().filter(|l| !l.1.is_empty()) {
            e.section(title);
            for (name, spot) in list {
                let text = match at(spot) {
                    at if at < 0x100 => format!("${at:02X}"),
                    at if at < 0x1_0000 => format!("${at:04X}"),
                    at => format!("${at:06X}"),
                };
                e.line(&format!("{name:<15} = {text}"));
            }
        }
    }

    /// Checks where bank 0 ends, before what is placed with `@`.
    fn ends(&self, e: &mut Emitter) {
        let p = self.p;
        let region = p.target.program;
        e.own();
        let data = p.data.iter().filter_map(|d| Some((d.at? as u32, &d.name, d.span)));
        let first = data.filter(|x| x.0 < region.end).min_by_key(|x| x.0);
        if let Some((at, name, span)) = first {
            e.at(span);
            e.ins(".assert", &format!("*<=${at:04X},\"the program runs into '{name}' at ${at:04X}\""));
            return e.own();
        }
        let near: Vec<&Data> = p.data.iter().filter(|d| !d.far).collect();
        e.at(near.iter().max_by_key(|d| p.size(&d.ty)).map_or(p.funcs[p.main].span, |d| d.span));
        let list = largest(near.iter().map(|d| (format!("'{}'", d.name), p.size(&d.ty))).collect());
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
        let mut order: Vec<usize> = (0..p.vars.len()).filter(|i| p.size(&p.vars[*i].ty) > 0).collect();
        order.sort_by_key(|i| at(self.layout.vars[*i]));
        for i in order {
            let (len, at) = (p.size(&p.vars[i].ty), at(self.layout.vars[i]));
            if let Some(last) = parts.last_mut().filter(|l| at <= l.at + l.len && at >> 16 == l.at >> 16) {
                // what is placed with `@` can go over something else
                last.len = last.len.max(at + len - last.at);
                continue;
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
        let mut a: Option<String> = None;
        for part in self.parts(e) {
            self.clear(e, &part, &mut labels, &mut a);
        }
        let mut images = Vec::new();
        // the bytes on their own come last, all together
        let mut single: Vec<(usize, u32, String)> = Vec::new();
        for (i, v) in p.vars.iter().enumerate() {
            let Some(value) = &v.value else { continue };
            let mut parts = Vec::new();
            let listed = numbers(p, &v.ty, value, 0, &mut parts);
            let (mut words, mut bytes) = (Vec::new(), Vec::new());
            let hex = |n: i64| match n {
                n if n < 10 => format!("#{n}"),
                n if n < 0x100 => format!("#${n:02X}"),
                n => format!("#${n:04X}"),
            };
            let mut n = 0;
            while n < parts.len() {
                let (offset, size, value) = parts[n];
                n += 1;
                match value {
                    Value::Num(a) if size == 1 => match parts.get(n) {
                        // two bytes in a row are a word
                        Some((_, 1, Value::Num(b))) => {
                            words.push((offset, hex((a & 0xFF) | (b & 0xFF) << 8)));
                            n += 1;
                        }
                        _ => bytes.push((offset, hex(a & 0xFF))),
                    },
                    Value::Num(a) => {
                        (0..size / 2).for_each(|k| words.push((offset + 2 * k, hex(a >> (16 * k) & 0xFFFF))))
                    }
                    Value::Address(s, by) => {
                        let name = e.symbol(*s, *by);
                        let name = if *by == 0 { name } else { format!("({name})") };
                        let far = p.is_far(*s);
                        words.push((offset, if far { format!("#{name}&$FFFF") } else { format!("#{name}") }));
                        if far && size == 4 {
                            words.push((offset + 2, format!("#^{name}")));
                        }
                    }
                    _ => {}
                }
            }
            // without the zeros that are there
            words.retain(|w| w.1 != "#0");
            bytes.retain(|w| w.1 != "#0");
            let to = Part { name: e.symbol(Symbol::Var(i), 0), at: at(self.layout.vars[i]), len: p.size(&v.ty) };
            if listed && words.len() + bytes.len() <= FEW {
                if words.is_empty() && bytes.is_empty() {
                    continue;
                }
                e.at(v.span);
                for (offset, value) in words {
                    if a.as_ref() != Some(&value) {
                        e.ins("LDA", &value);
                    }
                    e.ins("STA", &to.plus(offset));
                    a = Some(value);
                }
                single.extend(bytes.into_iter().map(|(offset, value)| (i, offset, value)));
                continue;
            }
            e.at(v.span);
            let image = e.unique(&format!("{}_start", v.name));
            let low = |name: &str, far: bool| if far { format!("#{name}&$FFFF") } else { format!("#{name}") };
            let bank = |name: &str| if v.far || to.at > 0xFFFF { format!("#^{name}") } else { "#0".into() };
            e.ins("LDX", &low(&image, v.far));
            e.ins("LDY", &low(&to.name, to.at > 0xFFFF));
            e.ins("LDA", &format!("#${:04X}", to.len - 1));
            e.ins("MVN", &format!("{},{}", if v.far { bank(&image) } else { "#0".into() }, bank(&to.name)));
            if to.at > 0xFFFF {
                // it leaves the bank it writes to as the data bank
                e.ins("PHK", "");
                e.ins("PLB", "");
            }
            a = None;
            images.push((i, image));
        }
        if !single.is_empty() {
            e.ins("SEP", "#$20");
            let mut a = None;
            for (i, offset, value) in single {
                e.at(p.vars[i].span);
                let to = Part { name: e.symbol(Symbol::Var(i), 0), at: at(self.layout.vars[i]), len: 1 };
                if a.as_ref() != Some(&value) {
                    e.ins("LDA", &value);
                }
                e.ins("STA", &to.plus(offset));
                a = Some(value);
            }
            e.ins("REP", "#$20");
        }
        images
    }

    /// Clears memory.
    fn clear(&self, e: &mut Emitter, to: &Part, labels: &mut u32, a: &mut Option<String>) {
        let far = to.at > 0xFFFF;
        // only A reaches another bank
        let word = if far { "STA" } else { "STZ" };
        if far && a.as_deref() != Some("#0") {
            e.ins("LDA", "#0");
            *a = Some("#0".into());
        }
        if to.len == 1 {
            e.ins("SEP", "#$20");
            e.ins(word, &to.plus(0));
            e.ins("REP", "#$20");
            return;
        }
        let words = to.len / 2;
        if words as usize <= FEW {
            (0..words).for_each(|n| e.ins(word, &to.plus(2 * n)));
        } else {
            *labels += 1;
            let l = format!(".L{labels}");
            e.ins("LDX", "#0");
            e.label(&l);
            e.ins(word, &format!("{},X", to.plus(0)));
            e.ins("INX", "");
            e.ins("INX", "");
            if words < 0x8000 {
                e.ins("CPX", &format!("#${:04X}", 2 * words));
            }
            e.ins("BNE", &l);
        }
        if to.len % 2 == 1 {
            e.ins(word, &to.plus(to.len - 2));
        }
    }

    // --- the compiler's own routines ------------------------------------------------------------

    fn routines(&self, e: &mut Emitter) {
        for (level, r) in &self.routines {
            e.section(runtime::title(*r));
            self.wide(e, false);
            e.label(&self.routine_names[&(*level, *r)].clone());
            let part = |name: &str| {
                let n = ["A", "B", "REST", "SIGN"].iter().position(|x| *x == name)?;
                self.names.get(&Home::Math(*level, n as u8))
            };
            for l in runtime::body(*r).split(';') {
                if let Some(label) = l.strip_suffix(':') {
                    e.label(label);
                    continue;
                }
                let (word, operand) = l.split_once(' ').unwrap_or((l, ""));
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
