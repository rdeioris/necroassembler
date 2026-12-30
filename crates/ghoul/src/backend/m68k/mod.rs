//! The 68000: instructions, then registers, then text.

mod alloc;
mod ins;
mod peephole;
mod program;
mod runtime;
mod select;
#[cfg(test)]
pub mod tests;

pub use program::program;

use self::alloc::Problem;
use self::ins::*;
use crate::check::fold;
use crate::emit::Emitter;
use crate::hir::Program;
use crate::ir::{Function, Width};
use necroassembler::Diagnostic;
use std::collections::BTreeSet;

/// Where a value passed to a function arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrives {
    Reg(Reg),
    /// Bytes from the first value on the stack.
    Stack(u32),
}

/// The most bytes of locals in one function.
const MOST_STACK: u32 = 32000;

struct Signature {
    params: Vec<Arrives>,
    /// The bytes of those on the stack.
    stack: u32,
    ret: Option<Reg>,
}

/// The first two numbers go in `d0` and `d1`, the first two addresses in `a0` and `a1`, and the others on
/// the stack. Pinned ones go where they say, and leave the rest what is free.
fn signature(p: &Program, func: usize) -> Signature {
    let f = &p.funcs[func];
    let params = &f.locals[..f.params];
    let pins: Vec<Reg> = params.iter().filter_map(|l| l.pin.as_deref()).map(Reg::parse).collect();
    let free = |regs: [Reg; 2]| regs.into_iter().filter(|r| !pins.contains(r)).collect::<Vec<_>>().into_iter();
    let (mut numbers, mut addresses) = (free([D0, D1]), free([A0, A1]));
    let mut stack = 0;
    let params = params
        .iter()
        .map(|l| {
            let next = match &l.pin {
                Some(pin) => Some(Reg::parse(pin)),
                None if l.ty.is_address() => addresses.next(),
                None => numbers.next(),
            };
            next.map(Arrives::Reg).unwrap_or_else(|| {
                let at = stack;
                stack += p.size(&l.ty).next_multiple_of(2);
                Arrives::Stack(at)
            })
        })
        .collect();
    let ret = f.ret.as_ref().map(|ty| match &f.ret_pin {
        Some(pin) => Reg::parse(pin),
        None if ty.is_address() => A0,
        None => D0,
    });
    Signature { params, stack, ret }
}

/// What a function has on the stack, from `sp` up: values it passes on, values without a register, its
/// locals in memory, the registers it saved, the return address and what it was passed.
struct Frame {
    args: u32,
    slots: Vec<u32>,
    size: u32,
    saved: Vec<Reg>,
}

/// Writes one function.
fn function(p: &Program, f: &Function, e: &mut Emitter, used: &mut BTreeSet<Runtime>) -> Result<(), Diagnostic> {
    let func = &p.funcs[f.func];
    let mut code = select::select(p, f);
    alloc::allocate(&mut code, &|problem| explain(p, f.func, problem))?;
    let runs =
        |code: &Code| code.blocks.iter().flat_map(|b| &b.ins).any(|i| matches!(i.kind, Kind::Call(_) | Kind::Asm(..)));
    let mut changed: BTreeSet<Reg> = BTreeSet::new();
    for ins in code.blocks.iter().flat_map(|b| &b.ins) {
        changed.extend(ins.writes());
        if let Kind::Runtime(r) = ins.kind {
            used.insert(r);
        }
    }
    if func.vector.is_some() {
        if runs(&code) {
            changed.extend(SCRATCH);
        }
    } else if f.func == p.main {
        // there is nobody to give them back to
        changed.clear();
    } else {
        let ret = signature(p, f.func).ret;
        changed.retain(|r| !SCRATCH.contains(r) && Some(*r) != ret);
    }
    let args = code.args;
    let spills = args + 4 * code.spills as u32;
    let mut size = spills;
    let mut slots = Vec::new();
    for s in &code.slots {
        slots.push(size);
        size += s.next_multiple_of(2);
    }
    // what the CPU can reach from `sp`, with the registers saved and what was passed above it
    if size > MOST_STACK {
        let message = format!("the locals of '{}' take {size} bytes of stack, and {MOST_STACK} is the most", func.name);
        return Err(Diagnostic::error(func.span, message));
    }
    let frame = Frame { args, slots, size, saved: changed.into_iter().collect() };
    peephole::tidy(&mut code);
    e.function(f.func);
    e.at(func.span);
    let mut w = Writer { p, e, frame, code: &code, labels: Vec::new() };
    w.enter();
    w.blocks();
    Ok(())
}

fn explain(p: &Program, func: usize, problem: Problem) -> Diagnostic {
    let locals = &p.funcs[func].locals;
    let place = |l: usize| format!("{}:{}", p.files[locals[l].span.file as usize], locals[l].span.line);
    match problem {
        Problem::Clash { span, holds, other: Some(other), reg } => {
            let (a, b) = (&locals[holds].name, &locals[other].name);
            let message = format!(
                "'{b}' (declared at {}) and '{a}' (declared at {}) are both in {reg}, and needed at the same time here",
                place(other),
                place(holds)
            );
            Diagnostic::error(span, message)
        }
        Problem::Clash { span, holds, other: None, reg } => {
            let message =
                format!("this needs {reg}, which holds '{}' (declared at {})", locals[holds].name, place(holds));
            Diagnostic::error(span, message)
        }
        Problem::TooMany { locals: list } => {
            let names: Vec<String> = list.iter().map(|l| format!("'{}'", locals[*l].name)).collect();
            let span = list.first().map_or(p.funcs[func].span, |l| locals[*l].span);
            let message = format!(
                "there are not enough registers for what must be in one here: {}",
                if names.is_empty() { "the pinned variables leave none to work with".into() } else { names.join(", ") }
            );
            Diagnostic::error(span, message)
        }
    }
}

// --- text ------------------------------------------------------------------------------------------

struct Writer<'a, 'b> {
    p: &'a Program,
    e: &'a mut Emitter<'b>,
    frame: Frame,
    code: &'a Code,
    /// The number each block's or inner label has in the text.
    labels: Vec<Option<usize>>,
}

fn suffix(w: Width) -> &'static str {
    match w {
        Width::B1 => "b",
        Width::B2 => "w",
        Width::B4 => "l",
    }
}

/// A list for `movem`: `d2-d4/a2`.
fn list(regs: &[Reg]) -> String {
    let mut parts: Vec<(Reg, Reg)> = Vec::new();
    for r in regs {
        match parts.last_mut() {
            Some((_, last)) if last.0 + 1 == r.0 && r.0 != 8 => *last = *r,
            _ => parts.push((*r, *r)),
        }
    }
    let parts: Vec<String> =
        parts.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect();
    parts.join("/")
}

/// A number after `#`: in decimal if it is small, or else in hexadecimal.
fn number(n: i64, w: Width) -> String {
    let signed = fold::wrap(n, w.bytes(), true);
    if (-1024..1024).contains(&signed) {
        signed.to_string()
    } else {
        format!("${:X}", fold::wrap(n, w.bytes(), false))
    }
}

/// A number whose bits matter.
fn mask(n: i64, w: Width) -> String {
    match fold::wrap(n, w.bytes(), false) {
        n @ 0..=9 => n.to_string(),
        n => format!("${n:X}"),
    }
}

impl Writer<'_, '_> {
    fn ins(&mut self, word: &str, w: Width, operands: &str) {
        self.e.ins(&format!("{word}.{}", suffix(w)), operands);
    }

    fn enter(&mut self) {
        match self.frame.saved[..] {
            [] => {}
            [r] => self.ins("move", Width::B4, &format!("{r},-(sp)")),
            _ => self.ins("movem", Width::B4, &format!("{},-(sp)", list(&self.frame.saved))),
        }
        match self.frame.size {
            0 => {}
            n @ 1..=8 => self.ins("subq", Width::B4, &format!("#{n},sp")),
            n @ 9..=0x7FFF => self.e.ins("lea", &format!("-{n}(sp),sp")),
            n => self.ins("suba", Width::B4, &format!("#{n},sp")),
        }
    }

    fn leave(&mut self) {
        match self.frame.size {
            0 => {}
            n @ 1..=8 => self.ins("addq", Width::B4, &format!("#{n},sp")),
            n @ 9..=0x7FFF => self.e.ins("lea", &format!("{n}(sp),sp")),
            n => self.ins("adda", Width::B4, &format!("#{n},sp")),
        }
        match self.frame.saved[..] {
            [] => {}
            [r] => self.ins("move", Width::B4, &format!("(sp)+,{r}")),
            _ => self.ins("movem", Width::B4, &format!("(sp)+,{}", list(&self.frame.saved))),
        }
        let handler = self.p.funcs[self.code.func].vector.is_some();
        self.e.ins(if handler { "rte" } else { "rts" }, "");
    }

    fn label(&self, n: usize) -> String {
        format!(".L{}", self.labels[n].expect("a label that nothing was known to use"))
    }

    fn blocks(&mut self) {
        // number the labels that are used, in the order they come
        let mut used = vec![false; self.code.labels];
        for (i, b) in self.code.blocks.iter().enumerate() {
            match b.end {
                End::Jump(to) => used[to] |= to != i + 1,
                End::Branch { yes, no, .. } => {
                    used[yes] |= yes != i + 1;
                    used[no] |= no != i + 1;
                }
                End::Return => {}
            }
        }
        self.labels = vec![None; self.code.labels];
        let mut n = 0;
        let mut give = |labels: &mut Vec<Option<usize>>, l: usize| {
            n += 1;
            labels[l] = Some(n);
        };
        for (i, b) in self.code.blocks.iter().enumerate() {
            if used[i] {
                give(&mut self.labels, i);
            }
            for ins in &b.ins {
                if let Kind::Label(l) = ins.kind {
                    give(&mut self.labels, l);
                }
            }
        }
        let code = self.code;
        for (i, b) in code.blocks.iter().enumerate() {
            if self.labels[i].is_some() {
                let l = self.label(i);
                self.e.label(&l);
            }
            for ins in &b.ins {
                if !matches!(ins.kind, Kind::Asm(..) | Kind::Label(_) | Kind::Fresh) {
                    self.e.at(ins.span);
                }
                self.one(ins);
            }
            let next = i + 1;
            match b.end {
                End::Jump(to) if to == next => {}
                End::Jump(to) => {
                    self.e.at(b.end_span);
                    let l = self.label(to);
                    self.e.ins("bra", &l);
                }
                End::Branch { cc, yes, no } => {
                    self.e.at(b.end_span);
                    let (cc, to, other) = if yes == next { (cc.opposite(), no, yes) } else { (cc, yes, no) };
                    let l = self.label(to);
                    self.e.ins(&format!("b{}", cc.text()), &l);
                    if other != next {
                        let l = self.label(other);
                        self.e.ins("bra", &l);
                    }
                }
                End::Return => {
                    self.e.at(b.end_span);
                    self.leave();
                }
            }
        }
    }

    fn mem(&self, m: &Mem) -> String {
        let stack = |n: i64| if n == 0 { "(sp)".to_string() } else { format!("{n}(sp)") };
        let f = &self.frame;
        match m.base {
            Base::Symbol(s) => self.e.symbol(s, m.offset),
            Base::Fixed => self.e.fixed(m.offset),
            Base::Next(r) => format!("({r})+"),
            Base::Slot(i) => stack(f.slots[i] as i64 + m.offset),
            Base::Spill(i) => stack(f.args as i64 + 4 * i as i64 + m.offset),
            Base::Arg => stack(m.offset),
            Base::Param => stack((f.size + 4 * f.saved.len() as u32 + 4) as i64 + m.offset),
            Base::Reg(r) => {
                let offset = if m.offset == 0 { String::new() } else { m.offset.to_string() };
                match m.index {
                    Some((i, w)) => format!("{offset}({r},{i}.{})", suffix(w)),
                    None => format!("{offset}({r})"),
                }
            }
        }
    }

    fn operand(&self, ea: Ea, w: Width) -> String {
        match ea {
            Ea::None => String::new(),
            Ea::Reg(r) => r.to_string(),
            Ea::Imm(n) => format!("#{}", number(n, w)),
            Ea::Address(s, n) => format!("#{}", self.e.symbol(s, n)),
            Ea::Mem(m) => self.mem(&m),
        }
    }

    fn one(&mut self, ins: &Ins) {
        let w = ins.width;
        let to_address = matches!(ins.dst, Ea::Reg(r) if r.0 >= 8);
        let to_data = matches!(ins.dst, Ea::Reg(r) if r.0 < 8);
        let (src, dst) = (self.operand(ins.src, w), self.operand(ins.dst, w));
        let both = format!("{src},{dst}");
        let logic = |word: &str| match ins.src {
            Ea::Imm(n) => (format!("{word}i"), format!("#{},{dst}", mask(n, w))),
            Ea::Address(..) => (format!("{word}i"), both.clone()),
            _ => (word.to_string(), both.clone()),
        };
        match &ins.kind {
            Kind::Move | Kind::Insert => match ins.src {
                Ea::Imm(n @ -128..=127) if to_data => self.e.ins("moveq", &format!("#{n},{dst}")),
                _ if to_address => self.ins("movea", w, &both),
                _ => self.ins("move", w, &both),
            },
            Kind::Lea => match ins.src {
                Ea::Mem(Mem { base: Base::Reg(r), index: None, offset: 0 }) => {
                    self.ins("movea", w, &format!("{r},{dst}"))
                }
                _ => self.e.ins("lea", &both),
            },
            Kind::Add | Kind::Sub => match ins.src {
                Ea::Imm(n) => {
                    let n = if ins.kind == Kind::Add { n } else { -n };
                    let (word, by) = if n < 0 { ("sub", -n) } else { ("add", n) };
                    match by {
                        1..=8 => self.ins(&format!("{word}q"), w, &format!("#{by},{dst}")),
                        _ if to_address && (-0x8000..0x8000).contains(&n) => {
                            self.e.ins("lea", &format!("{n}({dst}),{dst}"))
                        }
                        _ if to_address => self.ins(&format!("{word}a"), w, &format!("#{},{dst}", number(by, w))),
                        _ => self.ins(&format!("{word}i"), w, &format!("#{},{dst}", number(by, w))),
                    }
                }
                _ => {
                    let word = if ins.kind == Kind::Add { "add" } else { "sub" };
                    let kind = match ins.src {
                        _ if to_address => "a",
                        Ea::Address(..) => "i",
                        _ => "",
                    };
                    self.ins(&format!("{word}{kind}"), w, &both);
                }
            },
            Kind::And | Kind::Or | Kind::Eor => {
                let (word, operands) = logic(match ins.kind {
                    Kind::And => "and",
                    Kind::Or => "or",
                    _ => "eor",
                });
                self.ins(&word, w, &operands);
            }
            Kind::Cmp => {
                let kind = match ins.src {
                    _ if to_address => "a",
                    Ea::Imm(_) | Ea::Address(..) => "i",
                    _ => "",
                };
                self.ins(&format!("cmp{kind}"), w, &both);
            }
            Kind::Tst => self.ins("tst", w, &dst),
            Kind::Btst => self.e.ins("btst", &both),
            Kind::Neg => self.ins("neg", w, &dst),
            Kind::Not => self.ins("not", w, &dst),
            Kind::Ext => self.ins("ext", w, &dst),
            Kind::Swap => self.e.ins("swap", &dst),
            Kind::ClearLow => self.ins("clr", Width::B2, &dst),
            Kind::Shl => self.ins("lsl", w, &both),
            Kind::Shr => self.ins("lsr", w, &both),
            Kind::Asr => self.ins("asr", w, &both),
            Kind::Sign => {
                self.ins("add", w, &format!("{dst},{dst}"));
                self.ins("subx", w, &format!("{dst},{dst}"));
            }
            Kind::Mulu => self.ins("mulu", Width::B2, &both),
            Kind::Muls => self.ins("muls", Width::B2, &both),
            Kind::Divu => self.ins("divu", Width::B2, &both),
            Kind::Divs => self.ins("divs", Width::B2, &both),
            Kind::Remainder => {
                // -32768 / -1 does not fit, and the CPU leaves the number alone
                self.e.ins("bvc.s", "*+4");
                self.e.ins("moveq", &format!("#0,{dst}"));
                self.e.ins("swap", &dst);
            }
            Kind::Set(cc) => self.e.ins(&format!("s{}", cc.text()), &dst),
            Kind::Loop(l) => {
                let l = self.label(*l);
                self.e.ins("dbf", &format!("{dst},{l}"));
            }
            Kind::Label(l) => {
                let l = self.label(*l);
                self.e.label(&l);
            }
            Kind::Fresh => {}
            Kind::Call(f) => {
                let name = self.e.symbol(crate::hir::Symbol::Func(*f), 0);
                self.e.ins("jsr", &name);
            }
            Kind::Runtime(r) => {
                let name = self.e.runtime(runtime::name(*r));
                self.e.ins("jsr", &name);
            }
            Kind::Asm(block, locals) => {
                let name = |l: usize| {
                    let found = locals.iter().find(|x| x.0 == l);
                    found.map(|x| x.1.to_string()).expect("a local that asm names has a register")
                };
                self.e.asm(*block, &name);
            }
        }
    }
}
