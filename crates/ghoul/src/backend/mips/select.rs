//! Chooses R3000 instructions for three-address code, on registers without a number yet.

use super::ins::*;
use super::{signature, Arrives, Layout};
use crate::ast::BinOp;
use crate::backend::widths::{within, Rules, Widths};
use crate::hir::{Program, Symbol};
use crate::ir::{self, Function, Op, Place, Temp, Value, Width};
use necroassembler::Span;
use std::collections::HashMap;

pub const RULES: Rules = Rules { word: Width::B4, loads_extend: true, narrow_work: false };

/// An array or struct of up to this many parts is copied without a loop.
const STRAIGHT: i64 = 8;
/// The parts a loop copies in a turn.
const TURN: i64 = 4;

pub fn select(p: &Program, f: &Function, layout: &Layout) -> Code {
    let widths = Widths::new(p, f, RULES, &[]);
    let calls = f.blocks.iter().flat_map(|b| &b.ins).any(|i| matches!(i.op, Op::Call { .. } | Op::Asm { .. }));
    let (_, made) = Select::new(p, f, layout, &widths, Vec::new()).function();
    // what would be worked out again and again is kept in a register. With calls around that is one that
    // has to be saved
    let least = if calls { 10.0 } else { 2.0 };
    let mut shared: Vec<(Kind, f64)> = made.into_iter().filter(|(_, times)| *times >= least).collect();
    shared.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| format!("{:?}", a.0).cmp(&format!("{:?}", b.0))));
    let shared = shared.into_iter().map(|(k, _)| k).collect();
    Select::new(p, f, layout, &widths, shared).function().0
}

struct Select<'a> {
    p: &'a Program,
    f: &'a Function,
    layout: &'a Layout,
    widths: &'a Widths,
    code: Code,
    out: Vec<Ins>,
    span: Span,
    /// Constants in a register for the whole function.
    shared: Vec<(Kind, Reg)>,
    /// Constants in a register for the rest of the block.
    near: Vec<(Kind, Reg)>,
    /// Sums of a base and an index, for the rest of the block.
    sums: Vec<(Reg, Reg, Reg)>,
    /// How often each constant that is not shared is worked out.
    made: HashMap<Kind, f64>,
    depth: u32,
    /// True for symbols reached at several offsets.
    spread: Vec<Symbol>,
}

fn reg(t: Temp) -> Reg {
    Reg(FIRST + t.0)
}

/// True for what the instructions with a signed immediate take.
fn small(n: i64) -> bool {
    (-0x8000..0x8000).contains(&n)
}

/// The high half of an address, to add the low one to as a signed number.
fn high(n: i64) -> i64 {
    RULES.number((n + 0x8000) & !0xFFFF, Width::B4, true)
}

fn low(n: i64) -> i64 {
    n as i16 as i64
}

/// The symbols that more than one offset is used with. One register then does for all of them.
fn spread(f: &Function, layout: &Layout) -> Vec<Symbol> {
    let mut seen: HashMap<Symbol, i64> = HashMap::new();
    let mut out = Vec::new();
    for place in f.blocks.iter().flat_map(|b| &b.ins).flat_map(|i| i.op.places()) {
        let ir::Base::Symbol(s) = place.base else { continue };
        if layout.near(s, place.offset) {
            continue;
        }
        if *seen.entry(s).or_insert(place.offset) != place.offset && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

impl<'a> Select<'a> {
    fn new(p: &'a Program, f: &'a Function, layout: &'a Layout, widths: &'a Widths, shared: Vec<Kind>) -> Select<'a> {
        let locals = &p.funcs[f.func].locals;
        let value = |t: &ir::TempInfo| Virtual {
            pin: t.local.and_then(|l| locals[l].pin.as_deref()).map(Reg::parse),
            local: t.local,
            kept: t.kept,
            constant: None,
        };
        let mut code = Code {
            func: f.func,
            blocks: Vec::new(),
            regs: f.temps.iter().map(value).collect(),
            slots: f.slots.iter().map(|s| s.size).collect(),
            spills: 0,
            args: 0,
        };
        let mut give = |kind: Kind| {
            let r = code.new_reg();
            code.regs.last_mut().unwrap().constant = Some(kind.clone());
            (kind, r)
        };
        let shared = shared.into_iter().map(&mut give).collect();
        Select {
            p,
            f,
            layout,
            widths,
            code,
            out: Vec::new(),
            span: p.funcs[f.func].span,
            shared,
            near: Vec::new(),
            sums: Vec::new(),
            made: HashMap::new(),
            depth: 0,
            spread: spread(f, layout),
        }
    }

    fn function(mut self) -> (Code, HashMap<Kind, f64>) {
        // what comes before the first block, as that can be the start of a loop
        self.params();
        for (kind, r) in self.shared.clone() {
            self.push(Ins::new(kind, Some(r), Opnd::None, Opnd::None, self.span));
        }
        let start = Block {
            ins: std::mem::take(&mut self.out),
            end: End::Jump(1),
            end_span: self.span,
            depth: 0,
            end_uses: Vec::new(),
        };
        self.code.blocks.push(start);
        for (i, b) in self.f.blocks.iter().enumerate() {
            let block = self.block(i, b);
            self.code.blocks.push(block);
        }
        (self.code, self.made)
    }

    fn params(&mut self) {
        let signature = signature(self.p, self.f.func);
        let mut read = vec![false; self.f.temps.len()];
        for b in &self.f.blocks {
            b.ins.iter().flat_map(|i| i.op.uses()).chain(b.end.uses()).for_each(|t| read[t.0 as usize] = true);
        }
        for (t, arrives) in self.f.params.iter().zip(&signature.params) {
            if !read[t.0 as usize] && !self.f.temps[t.0 as usize].kept {
                continue;
            }
            match arrives {
                Arrives::Reg(r) => self.mv(*r, reg(*t)),
                Arrives::Stack(n) => {
                    self.load(Width::B4, true, Mem { base: Base::Param, offset: *n as i64 }, reg(*t), false)
                }
            }
        }
    }

    // --- instructions ---------------------------------------------------------------------------

    fn push(&mut self, ins: Ins) {
        for w in ins.writes() {
            self.sums.retain(|s| ![s.0, s.1, s.2].contains(&w));
        }
        self.out.push(ins);
    }

    fn mv(&mut self, a: Reg, to: Reg) {
        if a != to {
            self.push(Ins::new(Kind::Move, Some(to), Opnd::Reg(a), Opnd::None, self.span));
        }
    }

    fn alu(&mut self, op: Alu, a: Reg, b: Opnd, to: Reg) {
        self.push(Ins::new(Kind::Alu(op), Some(to), Opnd::Reg(a), b, self.span));
    }

    fn load(&mut self, width: Width, signed: bool, mem: Mem, to: Reg, seen: bool) {
        let ins = Ins::new(Kind::Load { width, signed }, Some(to), Opnd::None, Opnd::None, self.span);
        self.push(Ins { mem: Some(mem), seen, ..ins });
    }

    fn store(&mut self, width: Width, a: Reg, mem: Mem) {
        let ins = Ins::new(Kind::Store(width), None, Opnd::Reg(a), Opnd::None, self.span);
        self.push(Ins { mem: Some(mem), ..ins });
    }

    // --- constants ------------------------------------------------------------------------------

    /// A register with something known, which nothing may change.
    fn constant(&mut self, kind: Kind) -> Reg {
        if kind == Kind::Number(0) {
            return ZERO;
        }
        if let Some((_, r)) = self.shared.iter().chain(&self.near).find(|c| c.0 == kind) {
            return *r;
        }
        let r = self.code.new_reg();
        self.code.regs.last_mut().unwrap().constant = Some(kind.clone());
        *self.made.entry(kind.clone()).or_default() += 10f64.powi(self.depth.min(8) as i32);
        self.near.push((kind.clone(), r));
        self.push(Ins::new(kind, Some(r), Opnd::None, Opnd::None, self.span));
        r
    }

    /// Puts something known in a register of its own.
    fn constant_into(&mut self, kind: Kind, to: Reg) {
        match self.shared.iter().chain(&self.near).find(|c| c.0 == kind) {
            Some((_, r)) => self.mv(*r, to),
            None => self.push(Ins::new(kind, Some(to), Opnd::None, Opnd::None, self.span)),
        }
    }

    // --- values ---------------------------------------------------------------------------------

    /// A value whose bits above its width don't matter. A number has them as its type extends it.
    fn raw(&mut self, v: Value, width: Width, signed: bool) -> Reg {
        match v {
            Value::Temp(t) => reg(t),
            Value::Const(n) => self.constant(Kind::Number(RULES.number(n, width, signed))),
            Value::Addr(s, n) => self.constant(Kind::Address(s, n)),
        }
    }

    fn is_clean(&self, v: Value, width: Width, signed: bool) -> bool {
        match v {
            Value::Temp(t) => width == Width::B4 || within(self.widths.range(t), RULES.of(width, signed)),
            Value::Const(_) => true,
            Value::Addr(..) => width == Width::B4,
        }
    }

    /// A value that fills its register.
    fn extended(&mut self, v: Value, width: Width, signed: bool) -> Reg {
        let r = self.raw(v, width, signed);
        if self.is_clean(v, width, signed) {
            return r;
        }
        let to = self.code.new_reg();
        self.extend(r, width, signed, to);
        to
    }

    fn extend(&mut self, a: Reg, width: Width, signed: bool, to: Reg) {
        if !signed {
            let mask = (1i64 << width.bits()) - 1;
            return self.alu(Alu::And, a, Opnd::Imm(mask), to);
        }
        let by = Opnd::Imm(32 - width.bits() as i64);
        let t = self.code.new_reg();
        self.alu(Alu::Shl, a, by, t);
        self.alu(Alu::Asr, t, by, to);
    }

    /// The value, extended, in a register of its own.
    fn extended_into(&mut self, v: Value, width: Width, signed: bool, to: Reg) {
        match v {
            Value::Const(n) => self.constant_into(Kind::Number(RULES.number(n, width, signed)), to),
            Value::Addr(s, n) if width == Width::B4 => self.constant_into(Kind::Address(s, n), to),
            _ if self.is_clean(v, width, signed) => {
                let r = self.raw(v, width, signed);
                self.mv(r, to);
            }
            _ => {
                let r = self.raw(v, width, signed);
                self.extend(r, width, signed, to);
            }
        }
    }

    // --- places ---------------------------------------------------------------------------------

    fn sum(&mut self, base: Reg, index: Reg) -> Reg {
        if let Some(s) = self.sums.iter().find(|s| (s.0, s.1) == (base, index)) {
            return s.2;
        }
        let to = self.code.new_reg();
        self.alu(Alu::Add, base, Opnd::Reg(index), to);
        self.sums.push((base, index, to));
        to
    }

    /// Something at an offset from a register.
    fn from(&mut self, r: Reg, offset: i64, index: Option<Reg>) -> Mem {
        let offset = RULES.number(offset, Width::B4, true);
        let mut r = index.map_or(r, |i| self.sum(r, i));
        if !small(offset) {
            let far = self.constant(Kind::Number(high(offset)));
            r = self.sum(r, far);
        }
        Mem { base: Base::Reg(r), offset: if small(offset) { offset } else { low(offset) } }
    }

    fn mem(&mut self, place: &Place) -> Mem {
        let index = place.index.map(|(t, w)| self.extended(Value::Temp(t), w, false));
        let offset = place.offset;
        let (base, offset) = match place.base {
            ir::Base::Symbol(s) if self.layout.near(s, offset) => {
                (Base::Near(s, index.map_or(GP, |i| self.sum(GP, i))), offset)
            }
            ir::Base::Symbol(s) if self.spread.contains(&s) => {
                let r = self.constant(Kind::Address(s, 0));
                return self.from(r, offset, index);
            }
            ir::Base::Symbol(s) => {
                let r = self.constant(Kind::High(s, offset));
                (Base::Low(s, index.map_or(r, |i| self.sum(r, i))), offset)
            }
            ir::Base::Fixed => {
                let r = self.constant(Kind::Number(high(offset)));
                let r = match index {
                    Some(i) if r == ZERO => i,
                    Some(i) => self.sum(r, i),
                    None => r,
                };
                (Base::Fixed(r), offset)
            }
            ir::Base::Slot(s) => (Base::Slot(s, index.map_or(SP, |i| self.sum(SP, i))), offset),
            ir::Base::Pointer(t) => return self.from(reg(t), offset, index),
        };
        Mem { base, offset }
    }

    fn address(&mut self, place: &Place, to: Reg) {
        let index = place.index.map(|(t, w)| self.extended(Value::Temp(t), w, false));
        let known = match place.base {
            ir::Base::Symbol(s) => Kind::Address(s, place.offset),
            ir::Base::Fixed => Kind::Number(RULES.number(place.offset, Width::B4, true)),
            ir::Base::Slot(s) => Kind::Local(s, place.offset),
            ir::Base::Pointer(t) => {
                let m = self.from(reg(t), place.offset, index);
                let Base::Reg(r) = m.base else { unreachable!() };
                return match m.offset {
                    0 => self.mv(r, to),
                    n => self.alu(Alu::Add, r, Opnd::Imm(n), to),
                };
            }
        };
        match index {
            None => self.constant_into(known, to),
            Some(i) => {
                let r = self.constant(known);
                self.alu(Alu::Add, r, Opnd::Reg(i), to);
            }
        }
    }

    // --- blocks ---------------------------------------------------------------------------------

    fn block(&mut self, number: usize, b: &ir::Block) -> Block {
        self.near.clear();
        self.sums.clear();
        self.depth = b.depth;
        for ins in &b.ins {
            self.span = ins.span;
            self.op(&ins.op);
        }
        self.span = b.end_span;
        let mut end_uses = Vec::new();
        let end = match &b.end {
            ir::End::Jump(to) => End::Jump(to + 1),
            ir::End::Branch { cond, yes, no } => {
                let (cc, a, b) = match self.widths.stops.get(&number) {
                    Some(last) => {
                        let last = self.constant(Kind::Number(*last));
                        (Cc::Ne, reg(cond.a.temp().expect("a counter")), last)
                    }
                    None => self.test(cond),
                };
                End::Branch { cc, a, b, yes: yes + 1, no: no + 1 }
            }
            ir::End::Return(v) => {
                if let Some((v, width)) = v {
                    let to = signature(self.p, self.f.func).ret.expect("the function returns something");
                    let signed = self.p.funcs[self.f.func].ret.as_ref().is_some_and(|ty| ty.is_signed());
                    self.extended_into(*v, *width, signed, to);
                    end_uses.push(to);
                }
                End::Return
            }
        };
        Block { ins: std::mem::take(&mut self.out), end, end_span: b.end_span, depth: b.depth, end_uses }
    }

    fn op(&mut self, op: &Op) {
        let Some(t) = op.dst() else { return self.effect(op) };
        let i = t.0 as usize;
        if let (Some((first, _)), Op::Copy { a: Value::Const(_), .. }) = (self.widths.counts[i], op) {
            return self.constant_into(Kind::Number(first), reg(t));
        }
        // extended once here, rather than wherever it is used
        let info = &self.f.temps[i];
        let clean = RULES.of(info.width, self.widths.signed[i]);
        let dirty =
            self.widths.extended[i] && self.widths.result(self.p, self.f, op).is_some_and(|r| !within(r, clean));
        if !dirty {
            return self.work(op, t, reg(t));
        }
        let first = self.code.new_reg();
        self.work(op, t, first);
        self.extend(first, self.f.temps[i].width, self.widths.signed[i], reg(t));
    }

    /// What has a result: `t`, in `to`.
    fn work(&mut self, op: &Op, t: Temp, to: Reg) {
        match op {
            Op::Bin { op, width, signed, a, b, .. } => self.bin(*op, *width, *signed, to, *a, *b),
            Op::MulWide { signed, a, b, .. } => {
                let a = self.extended(*a, Width::B2, *signed);
                let b = self.extended(*b, Width::B2, *signed);
                self.two(Kind::Multiply, a, b, to);
            }
            Op::Neg { width, a, .. } => {
                let a = self.raw(*a, *width, true);
                self.alu(Alu::Sub, ZERO, Opnd::Reg(a), to);
            }
            Op::Not { width, a, .. } => {
                let a = self.raw(*a, *width, true);
                self.alu(Alu::Nor, a, Opnd::Reg(ZERO), to);
            }
            Op::Widen { from, signed, a, .. } => self.extended_into(*a, *from, *signed, to),
            Op::Copy { width, a, .. } => match a {
                Value::Const(n) => {
                    self.constant_into(Kind::Number(RULES.number(*n, *width, self.widths.signed[t.0 as usize])), to)
                }
                Value::Addr(s, n) => self.constant_into(Kind::Address(*s, *n), to),
                Value::Temp(a) => self.mv(reg(*a), to),
            },
            Op::Fresh { .. } => {
                let ins = Ins::new(Kind::Fresh, None, Opnd::None, Opnd::None, self.span);
                self.push(Ins { defs: vec![to], ..ins });
            }
            Op::AddressOf { place, .. } => self.address(place, to),
            Op::Load { width, from, .. } => {
                let m = self.mem(from);
                self.load(*width, self.widths.signed[t.0 as usize], m, to, self.f.seen(from));
            }
            Op::Call { func, args, .. } => {
                self.call(*func, args);
                let ret = signature(self.p, *func).ret.expect("the function returns something");
                self.mv(ret, to);
            }
            Op::Store { .. } | Op::CopyMemory { .. } | Op::Asm { .. } => unreachable!("they have no result"),
        }
    }

    fn effect(&mut self, op: &Op) {
        match op {
            Op::Store { width, to, a } => {
                let a = self.raw(*a, *width, true);
                let m = self.mem(to);
                self.store(*width, a, m);
            }
            Op::CopyMemory { to, from, len, align } => self.copy(to, from, *len as i64, *align),
            Op::Call { func, args, .. } => self.call(*func, args),
            Op::Asm { block, locals } => {
                for (l, t) in locals {
                    let signed = self.p.funcs[self.f.func].locals[*l].ty.is_signed();
                    let width = self.f.temps[t.0 as usize].width;
                    if !self.is_clean(Value::Temp(*t), width, signed) {
                        self.extend(reg(*t), width, signed, reg(*t));
                    }
                }
                let locals: Vec<(usize, Reg)> = locals.iter().map(|(l, t)| (*l, reg(*t))).collect();
                let uses: Vec<Reg> = locals.iter().map(|l| l.1).collect();
                let defs = uses.iter().copied().chain(SCRATCH).collect();
                let ins = Ins::new(Kind::Asm(*block, locals), None, Opnd::None, Opnd::None, self.span);
                self.forget();
                self.push(Ins { uses, defs, ..ins });
            }
            _ => unreachable!("it has a result"),
        }
    }

    /// Nothing worked out before is worth a register that lasts.
    fn forget(&mut self) {
        self.near.clear();
        self.sums.clear();
    }

    // --- operations -----------------------------------------------------------------------------

    fn two(&mut self, kind: Kind, a: Reg, b: Reg, to: Reg) {
        self.push(Ins::new(kind, Some(to), Opnd::Reg(a), Opnd::Reg(b), self.span));
    }

    fn bin(&mut self, op: BinOp, width: Width, signed: bool, to: Reg, a: Value, b: Value) {
        match op {
            BinOp::Add | BinOp::Sub => {
                let (a, b) = match (a, b) {
                    (Value::Const(_), Value::Temp(_)) if op == BinOp::Add => (b, a),
                    other => other,
                };
                let x = self.raw(a, width, true);
                if let Value::Const(n) = b {
                    let n = RULES.number(n, width, true);
                    let n = if op == BinOp::Add { n } else { -n };
                    if small(n) {
                        return self.alu(Alu::Add, x, Opnd::Imm(n), to);
                    }
                }
                let b = self.raw(b, width, true);
                self.alu(if op == BinOp::Add { Alu::Add } else { Alu::Sub }, x, Opnd::Reg(b), to);
            }
            BinOp::Mul => {
                let (a, b) = (self.raw(a, width, true), self.raw(b, width, true));
                self.two(Kind::Multiply, a, b, to);
            }
            BinOp::And | BinOp::Or | BinOp::Xor => {
                let op = match op {
                    BinOp::And => Alu::And,
                    BinOp::Or => Alu::Or,
                    _ => Alu::Xor,
                };
                let (a, b) = if matches!(a, Value::Const(_)) { (b, a) } else { (a, b) };
                let a = self.raw(a, width, false);
                let b = match b {
                    Value::Const(n) if (0..0x1_0000).contains(&RULES.number(n, width, false)) => {
                        Opnd::Imm(RULES.number(n, width, false))
                    }
                    b => Opnd::Reg(self.raw(b, width, false)),
                };
                self.alu(op, a, b, to);
            }
            BinOp::Shl => {
                let a = self.raw(a, width, true);
                let by = self.count(b, width);
                self.alu(Alu::Shl, a, by, to);
            }
            BinOp::Shr => {
                let kind = if signed { Alu::Asr } else { Alu::Shr };
                if let (false, Value::Const(n)) = (self.is_clean(a, width, signed), b) {
                    // to the top of the register first, which extends it on the way back
                    let more = 32 - width.bits() as i64;
                    let a = self.raw(a, width, signed);
                    let t = self.code.new_reg();
                    self.alu(Alu::Shl, a, Opnd::Imm(more), t);
                    return self.alu(kind, t, Opnd::Imm((more + (n & 31)).min(31)), to);
                }
                let a = self.extended(a, width, signed);
                let by = self.count(b, width);
                self.alu(kind, a, by, to);
            }
            BinOp::Div | BinOp::Rem => {
                let a = self.extended(a, width, signed);
                let b = self.extended(b, width, signed);
                self.two(Kind::Divide { signed, remainder: op == BinOp::Rem }, a, b, to);
            }
            op if op.compares() => self.compare(op, width, signed, to, a, b),
            _ => unreachable!("`&&` and `||` are branches"),
        }
    }

    /// How far to shift.
    fn count(&mut self, b: Value, width: Width) -> Opnd {
        match b {
            Value::Const(n) => Opnd::Imm(n & 31),
            b => Opnd::Reg(self.raw(b, width, false)),
        }
    }

    /// Two values to see whether they are equal: a register for each, or one that is 0 if they are.
    fn equal(&mut self, width: Width, a: Value, b: Value) -> (Reg, Value) {
        let signed = self.is_clean(a, width, true) && self.is_clean(b, width, true);
        let clean = signed || self.is_clean(a, width, false) && self.is_clean(b, width, false);
        let is_number = matches!(b, Value::Const(_));
        if clean || is_number {
            let a = self.extended(a, width, signed);
            return match b {
                Value::Const(n) => (a, Value::Const(RULES.number(n, width, signed))),
                b => (a, b),
            };
        }
        let (a, b) = (self.raw(a, width, false), self.raw(b, width, false));
        let (t, to) = (self.code.new_reg(), self.code.new_reg());
        self.alu(Alu::Xor, a, Opnd::Reg(b), t);
        self.extend(t, width, false, to);
        (to, Value::Const(0))
    }

    /// 1 or 0 in a register.
    fn compare(&mut self, op: BinOp, width: Width, signed: bool, to: Reg, a: Value, b: Value) {
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            let (a, b) = self.equal(width, a, b);
            let t = match b {
                Value::Const(0) => a,
                b => {
                    let t = self.code.new_reg();
                    match b {
                        Value::Const(n) if (0..0x1_0000).contains(&n) => self.alu(Alu::Xor, a, Opnd::Imm(n), t),
                        Value::Const(n) if small(-n) => self.alu(Alu::Add, a, Opnd::Imm(-n), t),
                        b => {
                            let b = self.raw(b, Width::B4, true);
                            self.alu(Alu::Xor, a, Opnd::Reg(b), t);
                        }
                    }
                    t
                }
            };
            return if op == BinOp::Eq {
                self.alu(Alu::LessUnsigned, t, Opnd::Imm(1), to)
            } else {
                self.alu(Alu::LessUnsigned, ZERO, Opnd::Reg(t), to)
            };
        }
        let t = self.code.new_reg();
        let opposite = self.less(op, width, signed, a, b, t);
        if opposite {
            self.alu(Alu::Xor, t, Opnd::Imm(1), to);
        } else {
            // straight where it goes
            let last = self.out.last_mut().expect("the comparison");
            last.dst = Some(to);
            self.sums.retain(|s| ![s.0, s.1, s.2].contains(&to));
        }
    }

    /// Puts 1 in `to` if the comparison holds, and 0 if not, or the other way around: true for that.
    fn less(&mut self, op: BinOp, width: Width, signed: bool, a: Value, b: Value, to: Reg) -> bool {
        let less = if signed { Alu::Less } else { Alu::LessUnsigned };
        if let Value::Const(n) = b {
            let n = RULES.number(n, width, signed);
            // `a <= n` is `a < n + 1`, if there is one
            let (n, opposite) = match op {
                BinOp::Lt => (n, false),
                BinOp::Ge => (n, true),
                BinOp::Le => (n + 1, false),
                _ => (n + 1, true),
            };
            let over = matches!(op, BinOp::Le | BinOp::Gt) && n == if signed { 0x8000_0000 } else { 0 };
            if small(n) && !over {
                let a = self.extended(a, width, signed);
                self.alu(less, a, Opnd::Imm(n), to);
                return opposite;
            }
        }
        let (a, b) = (self.extended(a, width, signed), self.extended(b, width, signed));
        let (x, y, opposite) = match op {
            BinOp::Lt => (a, b, false),
            BinOp::Ge => (a, b, true),
            BinOp::Gt => (b, a, false),
            _ => (b, a, true),
        };
        self.alu(less, x, Opnd::Reg(y), to);
        opposite
    }

    /// What a branch tests.
    fn test(&mut self, c: &ir::Cond) -> (Cc, Reg, Reg) {
        let ir::Cond { op, width, signed, a, b } = *c;
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            let cc = if op == BinOp::Eq { Cc::Eq } else { Cc::Ne };
            let (a, b) = self.equal(width, a, b);
            // what `equal` gives fills its register
            let b = self.raw(b, Width::B4, true);
            return (cc, a, b);
        }
        if let (true, Value::Const(0)) = (signed, b) {
            let cc = match op {
                BinOp::Lt => Cc::Less,
                BinOp::Le => Cc::LessEqual,
                BinOp::Gt => Cc::Greater,
                _ => Cc::GreaterEqual,
            };
            if self.is_clean(a, width, true) {
                return (cc, self.raw(a, width, true), ZERO);
            }
            // only its sign and whether it is 0 count
            let a = self.raw(a, width, true);
            let t = self.code.new_reg();
            self.alu(Alu::Shl, a, Opnd::Imm(32 - width.bits() as i64), t);
            return (cc, t, ZERO);
        }
        let t = self.code.new_reg();
        let opposite = self.less(op, width, signed, a, b, t);
        (if opposite { Cc::Eq } else { Cc::Ne }, t, ZERO)
    }

    // --- calls and copies -----------------------------------------------------------------------

    fn call(&mut self, func: usize, args: &[(Value, Width)]) {
        let signature = signature(self.p, func);
        self.code.args = self.code.args.max(signature.stack);
        let locals = &self.p.funcs[func].locals;
        let mut ready = Vec::new();
        for (((v, w), l), arrives) in args.iter().zip(locals).zip(&signature.params) {
            let signed = l.ty.is_signed();
            let known = !matches!(v, Value::Temp(_));
            ready.push(match arrives {
                // a number goes straight to its register
                Arrives::Reg(_) if known => Err((*v, *w, signed)),
                _ => {
                    let r = self.extended(*v, *w, signed);
                    let pinned = self.code.virtual_of(r).is_some_and(|v| v.pin.is_some());
                    Ok(if pinned {
                        // another argument may need its register
                        let other = self.code.new_reg();
                        self.mv(r, other);
                        other
                    } else {
                        r
                    })
                }
            });
        }
        let mut uses = Vec::new();
        for (r, arrives) in ready.iter().zip(&signature.params) {
            if let (Ok(r), Arrives::Stack(n)) = (r, arrives) {
                self.store(Width::B4, *r, Mem { base: Base::Arg, offset: *n as i64 });
            }
        }
        for (r, arrives) in ready.iter().zip(&signature.params) {
            let Arrives::Reg(to) = arrives else { continue };
            match r {
                Ok(r) => self.mv(*r, *to),
                Err((v, w, signed)) => self.extended_into(*v, *w, *signed, *to),
            }
            uses.push(*to);
        }
        let mut defs = SCRATCH.to_vec();
        defs.extend(signature.ret.filter(|r| !SCRATCH.contains(r)));
        self.forget();
        let ins = Ins::new(Kind::Call(func), None, Opnd::None, Opnd::None, self.span);
        self.push(Ins { uses, defs, ..ins });
    }

    fn copy(&mut self, to: &Place, from: &Place, len: i64, align: u32) {
        let width = Width::of(align.min(4));
        let size = width.bytes() as i64;
        let (from_seen, to_seen) = (self.f.seen(from), self.f.seen(to));
        let whole = len / size;
        let (mut source, mut target);
        let mut left = len;
        if whole <= STRAIGHT {
            // the offsets may cross what one register reaches
            let split = |p: &Place| {
                let (a, b) = (p.offset, p.offset + len);
                matches!(p.base, ir::Base::Symbol(_)) || high(a) == high(b)
            };
            source = if split(from) && self.reaches(from, len) { self.mem(from) } else { self.pointer(from) };
            target = if split(to) && self.reaches(to, len) { self.mem(to) } else { self.pointer(to) };
        } else {
            (source, target) = (self.pointer(from), self.pointer(to));
            let turn = TURN * size;
            let (Base::Reg(a), Base::Reg(b)) = (source.base, target.base) else { unreachable!() };
            let end = self.code.new_reg();
            let bytes = len / turn * turn;
            if small(bytes) {
                self.alu(Alu::Add, a, Opnd::Imm(bytes), end);
            } else {
                let bytes = self.constant(Kind::Number(bytes));
                self.alu(Alu::Add, a, Opnd::Reg(bytes), end);
            }
            let mut defs = vec![a, b];
            defs.extend((0..TURN).map(|_| self.code.new_reg()));
            let ins = Ins::new(Kind::Copy(width), None, Opnd::Reg(end), Opnd::None, self.span);
            self.push(Ins { uses: vec![a, b], defs, ..ins });
            // it needs them all at once
            let defs = self.out.last().unwrap().defs.clone();
            for r in defs.into_iter().chain([end]) {
                self.code.regs[(r.0 - FIRST) as usize].kept = true;
            }
            left -= bytes;
        }
        while left > 0 {
            // some reads and then their writes, so that no read has to be waited for
            let mut group = Vec::new();
            while left > 0 && group.len() < TURN as usize {
                let w = match left {
                    4.. if size == 4 => Width::B4,
                    2.. if size >= 2 => Width::B2,
                    _ => Width::B1,
                };
                let r = self.code.new_reg();
                self.load(w, false, source, r, from_seen || to_seen);
                group.push((w, r, target));
                let n = w.bytes() as i64;
                (source.offset, target.offset, left) = (source.offset + n, target.offset + n, left - n);
            }
            group.into_iter().for_each(|(w, r, m)| self.store(w, r, m));
        }
    }

    /// True if one register is enough for all the bytes of something.
    fn reaches(&self, p: &Place, len: i64) -> bool {
        match p.base {
            ir::Base::Symbol(s) => self.layout.near(s, p.offset) && self.layout.near(s, p.offset + len - 1),
            ir::Base::Pointer(_) => small(p.offset) && small(p.offset + len),
            ir::Base::Fixed | ir::Base::Slot(_) => true,
        }
    }

    /// A register of its own with the address of something.
    fn pointer(&mut self, p: &Place) -> Mem {
        let r = self.code.new_reg();
        self.address(p, r);
        Mem { base: Base::Reg(r), offset: 0 }
    }
}
