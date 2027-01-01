//! The PlayStation's R3000: instructions, then registers, then text.

mod alloc;
mod ins;
mod program;
mod schedule;
mod select;
#[cfg(test)]
pub mod tests;
mod widths;

pub use program::program;

use self::ins::*;
use self::schedule::{Ends, Line, What, LINK};
use super::color;
use crate::emit::Emitter;
use crate::hir::{Program, Symbol};
use crate::ir::{Function, Width};
use crate::target::Access;
use necroassembler::cpu::Cpu;
use necroassembler::lexer::{tokenize, Tok};
use necroassembler::{Diagnostic, Span};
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

/// The first four values go in `a0` to `a3`, and the others on the stack. Pinned ones go where they say,
/// and leave the rest what is free.
fn signature(p: &Program, func: usize) -> Signature {
    let f = &p.funcs[func];
    let params = &f.locals[..f.params];
    let pins: Vec<Reg> = params.iter().filter_map(|l| l.pin.as_deref()).map(Reg::parse).collect();
    let mut free = (0..4).map(|n| Reg(A0.0 + n)).filter(|r| !pins.contains(r));
    let mut stack = 0;
    let params = params
        .iter()
        .map(|l| match &l.pin {
            Some(pin) => Arrives::Reg(Reg::parse(pin)),
            None => free.next().map(Arrives::Reg).unwrap_or_else(|| {
                stack += 4;
                Arrives::Stack(stack - 4)
            }),
        })
        .collect();
    let ret = f.ret.as_ref().map(|_| f.ret_pin.as_deref().map_or(V0, Reg::parse));
    Signature { params, stack, ret }
}

/// Where the variables are, from the first one.
struct Layout {
    /// None for those placed with `@`.
    places: Vec<Option<u32>>,
    size: u32,
}

impl Layout {
    /// True for what `$gp` reaches in one instruction.
    fn near(&self, s: Symbol, offset: i64) -> bool {
        let Symbol::Var(i) = s else { return false };
        self.places[i].is_some_and(|at| (0..0x1_0000).contains(&(at as i64 + offset)))
    }
}

/// A function with its registers.
struct Built {
    code: Code,
    /// Every register it changes, `HI` and `LO` too, before it gives any back.
    changed: BTreeSet<Reg>,
    /// It calls something, so its return address needs a place.
    calls: bool,
}

fn build(p: &Program, f: &Function, layout: &Layout) -> Result<Built, Diagnostic> {
    let mut code = select::select(p, f, layout);
    let register = |r| Reg(r).to_string();
    alloc::allocate(&mut code).map_err(|fail| color::explain(p, f.func, fail, &register))?;
    let (mut changed, mut calls) = (BTreeSet::new(), false);
    for b in &mut code.blocks {
        b.ins.retain(|i| !(i.kind == Kind::Move && i.a == Opnd::Reg(i.dst.unwrap())) && i.kind != Kind::Fresh);
        for ins in &b.ins {
            match ins.kind {
                // nobody knows what is in it
                Kind::Asm(..) => changed.extend([Reg(1), HI, LO]),
                Kind::Multiply | Kind::Divide { .. } => changed.extend([HI, LO]),
                _ => {}
            }
            if matches!(ins.kind, Kind::Call(_) | Kind::Asm(..)) {
                calls = true;
            }
            // what else a call changes is known from the function itself
            let call = matches!(ins.kind, Kind::Call(_));
            changed.extend(ins.writes().into_iter().filter(|r| !call || !SCRATCH.contains(r)));
        }
        changed.extend(b.end_uses.iter().copied());
    }
    Ok(Built { code, changed, calls })
}

/// What a function has on the stack, from `$sp` up: values it passes on, values without a register, its
/// locals in memory, the registers it saved, and what it was passed.
struct Frame {
    args: u32,
    slots: Vec<u32>,
    size: u32,
    /// Each with its place.
    saved: Vec<(Reg, u32)>,
    /// Where `HI` is, and `LO` after it, for a handler that changes them.
    product: Option<u32>,
}

fn frame(p: &Program, built: &[Option<Built>], func: usize) -> Result<Frame, Diagnostic> {
    let f = &p.funcs[func];
    let b = built[func].as_ref().unwrap();
    let mut saved: Vec<Reg> = Vec::new();
    let mut product = false;
    if f.vector.is_some() {
        // everything that it and what it calls change. What `asm` calls is in the list too
        let (mut all, mut left) = (vec![func], vec![func]);
        while let Some(i) = left.pop() {
            for c in &p.funcs[i].calls {
                if !all.contains(c) {
                    all.push(*c);
                    left.push(*c);
                }
            }
        }
        let mut changed: BTreeSet<Reg> = b.changed.clone();
        for i in all.iter().filter_map(|i| built[*i].as_ref()) {
            // the others give back what they have to
            changed.extend(i.changed.iter().filter(|r| !KEPT.contains(r)));
        }
        product = changed.contains(&HI);
        saved.extend(changed.into_iter().filter(|r| r.0 < HI.0));
    } else if func != p.main {
        let ret = signature(p, func).ret;
        saved.extend(b.changed.iter().filter(|r| KEPT.contains(r) && Some(**r) != ret));
    }
    if b.calls && func != p.main {
        // first back, so that the others come between it and the jump
        saved.insert(0, RA);
    }
    let args = b.code.args;
    let mut at = args + 4 * b.code.spills as u32;
    let mut slots = Vec::new();
    for s in &b.code.slots {
        slots.push(at);
        at += s.next_multiple_of(4);
    }
    if at > MOST_STACK {
        let message = format!("the locals of '{}' take {at} bytes of stack, and {MOST_STACK} is the most", f.name);
        return Err(Diagnostic::error(f.span, message));
    }
    let product = product.then(|| {
        at += 8;
        at - 8
    });
    let saved = saved.into_iter().map(|r| {
        at += 4;
        (r, at - 4)
    });
    let saved = saved.collect();
    Ok(Frame { args, slots, size: at.next_multiple_of(8), saved, product })
}

// --- text ------------------------------------------------------------------------------------------

struct Writer<'a, 'b> {
    p: &'a Program,
    e: &'a mut Emitter<'b>,
    frame: Frame,
    code: &'a Code,
    /// The name of what `$gp` holds.
    gp: &'a str,
    layout: &'a Layout,
    lines: Vec<Line>,
    /// The number each block's label has in the text.
    labels: Vec<Option<usize>>,
    /// How many labels there are.
    count: usize,
    span: Span,
}

/// A number as an operand: in decimal if it is small, or else in hexadecimal.
fn decimal(e: &Emitter, n: i64) -> String {
    if (-1024..1024).contains(&n) {
        n.to_string()
    } else {
        e.hex(n as u32 as i64, 1)
    }
}

/// Writes one function.
fn function(
    p: &Program,
    b: &Built,
    frame: Frame,
    layout: &Layout,
    gp: &str,
    e: &mut Emitter,
) {
    let func = &p.funcs[b.code.func];
    e.function(b.code.func);
    e.at(func.span);
    let (code, lines, labels) = (&b.code, Vec::new(), vec![None; b.code.blocks.len()]);
    let mut w = Writer { p, e, frame, code, gp, layout, lines, labels, count: 0, span: func.span };
    w.enter();
    w.blocks();
    let mut lines = w.lines;
    schedule::fill(&mut lines);
    for l in &lines {
        match &l.what {
            What::Label => e.label(&l.operands),
            What::Asm { block, locals, .. } => {
                let name = |l: usize| {
                    let found = locals.iter().find(|x| x.0 == l);
                    found.map(|x| x.1.to_string()).expect("a local that asm names has a register")
                };
                e.asm(*block, &name);
            }
            _ => {
                e.at(l.span);
                e.ins(l.word, &l.operands);
            }
        }
    }
}

fn bits(regs: impl IntoIterator<Item = Reg>) -> u64 {
    regs.into_iter().filter(|r| *r != ZERO).fold(0, |s, r| s | r.bit())
}

impl Writer<'_, '_> {
    fn line(&mut self, word: &'static str, operands: String, reads: &[Reg], writes: &[Reg]) -> &mut Line {
        let what = match word {
            "lb" | "lbu" | "lh" | "lhu" | "lw" | "mfc0" => What::Load,
            "sb" | "sh" | "sw" => What::Store,
            "beq" | "bne" | "bltz" | "bgez" | "blez" | "bgtz" | "j" | "jal" | "jr" => What::Jump,
            _ => What::Plain,
        };
        let (reads, writes) = (bits(reads.iter().copied()), bits(writes.iter().copied()));
        self.lines.push(Line { what, word, operands, span: self.span, reads, writes, single: true });
        self.lines.last_mut().unwrap()
    }

    fn stack(&mut self, word: &'static str, r: Reg, at: u32) {
        let (reads, writes) = if word == "sw" { (vec![r, SP], vec![]) } else { (vec![SP], vec![r]) };
        self.line(word, format!("{r}, {at}({SP})"), &reads, &writes);
    }

    fn enter(&mut self) {
        if self.frame.size == 0 {
            return;
        }
        self.line("addiu", format!("{SP}, {SP}, -{}", self.frame.size), &[SP], &[SP]);
        for (r, at) in self.frame.saved.clone() {
            self.stack("sw", r, at);
        }
        if let Some(at) = self.frame.product {
            for (word, r, at) in [("mfhi", HI, at), ("mflo", LO, at + 4)] {
                self.line(word, K1.to_string(), &[r], &[K1]);
                self.stack("sw", K1, at);
            }
        }
    }

    fn leave(&mut self) {
        if let Some(at) = self.frame.product {
            for (word, r, at) in [("mthi", HI, at), ("mtlo", LO, at + 4)] {
                self.stack("lw", K1, at);
                self.line(word, K1.to_string(), &[K1], &[r]);
            }
        }
        for (r, at) in self.frame.saved.clone() {
            self.stack("lw", r, at);
        }
        if self.frame.size > 0 {
            self.line("addiu", format!("{SP}, {SP}, {}", self.frame.size), &[SP], &[SP]);
        }
        if self.p.funcs[self.code.func].vector.is_none() {
            self.line("jr", RA.to_string(), &[RA], &[]);
            return;
        }
        // an interrupt at a GTE command comes after it has run, with its own address to go back to
        let past = self.new_label();
        self.line("mfc0", format!("{K0}, $14"), &[], &[K0]);
        self.line("lw", format!("{K1}, 0({K0})"), &[K0], &[K1]);
        self.line("srl", format!("{K1}, {K1}, 25"), &[K1], &[K1]);
        self.line("xori", format!("{K1}, {K1}, 0x25"), &[K1], &[K1]);
        self.line("bne", format!("{K1}, {ZERO}, {past}"), &[K1], &[]);
        self.line("addiu", format!("{K0}, {K0}, 4"), &[K0], &[K0]);
        let span = self.span;
        self.lines.push(Line::label(past, span));
        self.line("jr", K0.to_string(), &[K0], &[]);
        self.line("rfe", String::new(), &[], &[]);
    }

    fn new_label(&mut self) -> String {
        self.count += 1;
        format!(".L{}", self.count)
    }

    fn label(&self, block: usize) -> String {
        format!(".L{}", self.labels[block].expect("a label that nothing was known to use"))
    }

    fn blocks(&mut self) {
        // number the labels that are used, in the order they come
        let code = self.code;
        let mut used = vec![false; code.blocks.len()];
        for (i, b) in code.blocks.iter().enumerate() {
            match b.end {
                End::Jump(to) => used[to] |= to != i + 1,
                End::Branch { yes, no, .. } => {
                    used[yes] |= yes != i + 1;
                    used[no] |= no != i + 1;
                }
                End::Return => {}
            }
        }
        for (i, used) in used.iter().enumerate() {
            if *used {
                self.count += 1;
                self.labels[i] = Some(self.count);
            }
        }
        for (i, b) in code.blocks.iter().enumerate() {
            if self.labels[i].is_some() {
                let l = self.label(i);
                let span = b.ins.first().map_or(b.end_span, |i| i.span);
                self.lines.push(Line::label(l, span));
            }
            for ins in &b.ins {
                self.span = ins.span;
                self.one(ins);
            }
            self.span = b.end_span;
            let next = i + 1;
            match b.end {
                End::Jump(to) => self.jump(to, next),
                End::Branch { cc, a, b, yes, no } => {
                    let (cc, to, other) = if yes == next { (cc.opposite(), no, yes) } else { (cc, yes, no) };
                    let to = self.label(to);
                    let (word, operands) = match cc {
                        Cc::Eq => ("beq", format!("{a}, {b}, {to}")),
                        Cc::Ne => ("bne", format!("{a}, {b}, {to}")),
                        Cc::Less => ("bltz", format!("{a}, {to}")),
                        Cc::LessEqual => ("blez", format!("{a}, {to}")),
                        Cc::Greater => ("bgtz", format!("{a}, {to}")),
                        Cc::GreaterEqual => ("bgez", format!("{a}, {to}")),
                    };
                    self.line(word, operands, &[a, b], &[]);
                    self.jump(other, next);
                }
                End::Return => self.leave(),
            }
        }
    }

    fn jump(&mut self, to: usize, next: usize) {
        if to != next {
            let to = self.label(to);
            self.line("j", to, &[], &[]);
        }
    }

    /// A place in memory, and the register it needs.
    fn mem(&self, m: &Mem, access: Access) -> (String, Reg) {
        let f = &self.frame;
        let stack = |n: i64, r: Reg| (format!("{n}({r})"), r);
        match m.base {
            Base::Reg(r) => stack(m.offset, r),
            Base::Near(s, r) => (format!("{}-{}({r})", self.e.symbol(s, m.offset), self.gp), r),
            Base::Low(s, r) => (format!("%lo({})({r})", self.e.symbol(s, m.offset)), r),
            Base::Fixed(r) => {
                let at = m.offset as u32 as i64;
                let name = self.e.fixed_for(at, Some(access));
                if name.starts_with("0x") {
                    return stack(at as i16 as i64, r);
                }
                (format!("%lo({name})({r})"), r)
            }
            Base::Slot(i, r) => stack(f.slots[i] as i64 + m.offset, r),
            Base::Spill(i) => stack(f.args as i64 + 4 * i as i64 + m.offset, SP),
            Base::Arg => stack(m.offset, SP),
            Base::Param => stack(f.size as i64 + m.offset, SP),
        }
    }

    fn one(&mut self, ins: &Ins) {
        let a = ins.a.reg().unwrap_or(ZERO);
        let d = ins.dst.unwrap_or(ZERO);
        match &ins.kind {
            Kind::Move => {
                self.line("move", format!("{d}, {a}"), &[a], &[d]);
            }
            Kind::Number(n) => {
                let u = *n as u32;
                if u & 0xFFFF == 0 && u != 0 {
                    self.line("lui", format!("{d}, {}", self.e.hex((u >> 16) as i64, 1)), &[], &[d]);
                } else {
                    let single = (-0x8000..0x1_0000).contains(n);
                    self.line("li", format!("{d}, {}", decimal(self.e, *n)), &[], &[d]).single = single;
                }
            }
            Kind::Address(s, n) => {
                let name = self.e.symbol(*s, *n);
                if self.layout.near(*s, *n) {
                    self.line("addiu", format!("{d}, {GP}, {name}-{}", self.gp), &[GP], &[d]);
                } else {
                    self.line("la", format!("{d}, {name}"), &[], &[d]).single = false;
                }
            }
            Kind::High(s, n) => {
                let name = self.e.symbol(*s, *n);
                self.line("lui", format!("{d}, %hi({name})"), &[], &[d]);
            }
            Kind::Local(slot, n) => {
                let at = self.frame.slots[*slot] as i64 + n;
                self.line("addiu", format!("{d}, {SP}, {at}"), &[SP], &[d]);
            }
            Kind::Alu(op) => self.alu(*op, d, a, ins.b),
            Kind::Multiply | Kind::Divide { .. } => {
                let b = ins.b.reg().unwrap();
                let (word, get, from) = match ins.kind {
                    Kind::Divide { signed: true, remainder: true } => ("div", "mfhi", HI),
                    Kind::Divide { signed: true, remainder: false } => ("div", "mflo", LO),
                    Kind::Divide { signed: false, remainder: true } => ("divu", "mfhi", HI),
                    Kind::Divide { signed: false, remainder: false } => ("divu", "mflo", LO),
                    // the low half is the same with and without a sign
                    _ => ("mult", "mflo", LO),
                };
                self.line(word, format!("{a}, {b}"), &[a, b], &[HI, LO]);
                self.line(get, d.to_string(), &[from], &[d]);
            }
            Kind::Load { width, signed } => {
                let word = match (width, signed) {
                    (Width::B1, true) => "lb",
                    (Width::B1, false) => "lbu",
                    (Width::B2, true) => "lh",
                    (Width::B2, false) => "lhu",
                    (Width::B4, _) => "lw",
                };
                let (at, r) = self.mem(&ins.mem.unwrap(), Access::Read);
                self.line(word, format!("{d}, {at}"), &[r], &[d]);
            }
            Kind::Store(width) => {
                let word = match width {
                    Width::B1 => "sb",
                    Width::B2 => "sh",
                    Width::B4 => "sw",
                };
                let (at, r) = self.mem(&ins.mem.unwrap(), Access::Write);
                self.line(word, format!("{a}, {at}"), &[a, r], &[]);
            }
            Kind::Copy(width) => self.copy(*width, a, &ins.defs),
            Kind::Fresh => {}
            Kind::Call(f) => {
                let name = self.e.symbol(Symbol::Func(*f), 0);
                let l = self.line("jal", name, &[], &[]);
                l.reads = bits(ins.reads());
                l.writes = LINK | bits(ins.writes()) | bits([HI, LO]);
            }
            Kind::Asm(block, locals) => {
                let ends = self.ends(*block);
                let what = What::Asm { block: *block, locals: locals.clone(), ends };
                let (word, operands, span) = ("", String::new(), ins.span);
                self.lines.push(Line { what, word, operands, span, reads: !0, writes: !0, single: false });
            }
        }
    }

    fn alu(&mut self, op: Alu, d: Reg, a: Reg, b: Opnd) {
        let (plain, number) = match op {
            Alu::Add => ("addu", "addiu"),
            Alu::Sub => ("subu", "addiu"),
            Alu::And => ("and", "andi"),
            Alu::Or => ("or", "ori"),
            Alu::Xor => ("xor", "xori"),
            Alu::Nor => ("nor", "nor"),
            Alu::Shl => ("sllv", "sll"),
            Alu::Shr => ("srlv", "srl"),
            Alu::Asr => ("srav", "sra"),
            Alu::Less => ("slt", "slti"),
            Alu::LessUnsigned => ("sltu", "sltiu"),
        };
        match b {
            Opnd::Reg(b) => self.line(plain, format!("{d}, {a}, {b}"), &[a, b], &[d]),
            Opnd::Imm(n) => {
                // a mask reads better in hexadecimal
                let logic = matches!(op, Alu::And | Alu::Or | Alu::Xor) && n > 9;
                let n = if logic { self.e.hex(n, 1) } else { n.to_string() };
                self.line(number, format!("{d}, {a}, {n}"), &[a], &[d])
            }
            Opnd::None => unreachable!("an operation on one value"),
        };
    }

    fn copy(&mut self, width: Width, end: Reg, regs: &[Reg]) {
        let (from, to, through) = (regs[0], regs[1], &regs[2..]);
        let (load, store) = match width {
            Width::B1 => ("lbu", "sb"),
            Width::B2 => ("lhu", "sh"),
            Width::B4 => ("lw", "sw"),
        };
        let size = width.bytes() as usize;
        let turn = size * through.len();
        let (top, span) = (self.new_label(), self.span);
        self.lines.push(Line::label(top.clone(), span));
        for (i, r) in through.iter().enumerate() {
            self.line(load, format!("{r}, {}({from})", i * size), &[from], &[*r]);
        }
        self.line("addiu", format!("{from}, {from}, {turn}"), &[from], &[from]);
        for (i, r) in through.iter().enumerate() {
            self.line(store, format!("{r}, {}({to})", i * size), &[*r, to], &[]);
        }
        self.line("addiu", format!("{to}, {to}, {turn}"), &[to], &[to]);
        self.line("bne", format!("{from}, {end}, {top}"), &[from, end], &[]);
    }

    /// What the code after an `asm` block has to wait for.
    fn ends(&self, block: usize) -> Ends {
        let dialect = necroassembler::cpu::mips::MIPS.dialect();
        let text = &self.p.asms[block].text;
        let tokens = tokenize(&text.text, text.file, &dialect).expect("the checker has read this block");
        let mut last = String::new();
        for line in tokens.split(|t| t.tok == Tok::Newline) {
            let after = line.iter().rposition(|t| t.is_punct(":")).map_or(0, |i| i + 1);
            if let Some(word) = line.get(after).and_then(|t| t.ident()) {
                last = word.to_ascii_lowercase();
            }
        }
        match last.as_str() {
            "mfhi" | "mflo" | "mul" => Ends::Product,
            "la" | "li" | "lui" => Ends::Plain,
            _ if last.starts_with("mfc") || last.starts_with("cfc") || last.starts_with('l') => Ends::Load,
            _ => Ends::Plain,
        }
    }
}
