//! Chooses 68000 instructions for three-address code, on registers without a number yet.

use super::ins::*;
use super::{signature, Arrives};
use crate::ast::BinOp;
use crate::check::fold;
use crate::hir::Program;
use crate::ir::{self, Cond, Function, Op, Place, Temp, Value, Width};
use necroassembler::Span;

pub fn select(p: &Program, f: &Function) -> Code {
    let mut code = Code {
        func: f.func,
        blocks: Vec::new(),
        regs: Vec::new(),
        slots: f.slots.iter().map(|s| s.size).collect(),
        spills: 0,
        args: 0,
        labels: f.blocks.len(),
    };
    let locals = &p.funcs[f.func].locals;
    let addresses = address_registers(f);
    for (t, address) in f.temps.iter().zip(addresses) {
        let pin = t.local.and_then(|l| locals[l].pin.as_deref()).map(Reg::parse);
        let address = pin.map_or(address, |r| r.0 >= 8);
        code.regs.push(Virtual { address, width: t.width, pin, local: t.local, kept: t.kept });
    }
    let mut uses = vec![0; f.temps.len()];
    let mut defs = vec![0; f.temps.len()];
    f.params.iter().for_each(|t| defs[t.0 as usize] += 1);
    for b in &f.blocks {
        for i in &b.ins {
            i.op.uses().iter().for_each(|t| uses[t.0 as usize] += 1);
            i.op.defs().iter().for_each(|t| defs[t.0 as usize] += 1);
        }
        b.end.uses().for_each(|t| uses[t.0 as usize] += 1);
    }
    let mut s = Select { p, f, code, out: Vec::new(), span: Span::default(), folded: Vec::new(), seen: false };
    for (i, b) in f.blocks.iter().enumerate() {
        if i == 0 {
            s.span = p.funcs[f.func].span;
            s.params(&uses);
        }
        let block = s.block(b, &uses, &defs);
        s.code.blocks.push(block);
    }
    s.code
}

/// Which temporaries go in address registers: those that something is reached through, and other
/// addresses that no operation of data registers uses.
fn address_registers(f: &Function) -> Vec<bool> {
    let mut reached = vec![false; f.temps.len()];
    let mut worked = vec![false; f.temps.len()];
    for ins in f.blocks.iter().flat_map(|b| &b.ins) {
        for p in ins.op.places() {
            if let ir::Base::Pointer(t) = p.base {
                reached[t.0 as usize] = true;
            }
        }
        let on_data = match &ins.op {
            Op::Bin { op, .. } => !matches!(op, BinOp::Add | BinOp::Sub) && !op.compares(),
            Op::MulWide { .. } | Op::Neg { .. } | Op::Not { .. } | Op::Widen { .. } => true,
            _ => false,
        };
        if on_data {
            let all = ins.op.uses().into_iter().chain(ins.op.dst());
            all.for_each(|t| worked[t.0 as usize] = true);
        }
    }
    let temps = f.temps.iter().enumerate();
    temps.map(|(i, t)| t.width == Width::B4 && (reached[i] || t.address && !worked[i])).collect()
}

fn condition(op: BinOp, signed: bool) -> Cc {
    match (op, signed) {
        (BinOp::Eq, _) => Cc::Eq,
        (BinOp::Ne, _) => Cc::Ne,
        (BinOp::Lt, true) => Cc::Lt,
        (BinOp::Le, true) => Cc::Le,
        (BinOp::Gt, true) => Cc::Gt,
        (BinOp::Ge, true) => Cc::Ge,
        (BinOp::Lt, false) => Cc::Cs,
        (BinOp::Le, false) => Cc::Ls,
        (BinOp::Gt, false) => Cc::Hi,
        (BinOp::Ge, false) => Cc::Cc,
        _ => unreachable!("not a comparison"),
    }
}

/// The same comparison with its sides swapped.
fn swapped(cc: Cc) -> Cc {
    match cc {
        Cc::Lt => Cc::Gt,
        Cc::Gt => Cc::Lt,
        Cc::Le => Cc::Ge,
        Cc::Ge => Cc::Le,
        Cc::Cs => Cc::Hi,
        Cc::Hi => Cc::Cs,
        Cc::Ls => Cc::Cc,
        Cc::Cc => Cc::Ls,
        cc => cc,
    }
}

struct Select<'a> {
    p: &'a Program,
    f: &'a Function,
    code: Code,
    out: Vec<Ins>,
    span: Span,
    /// Values read by the instruction that uses them.
    folded: Vec<(Temp, Place)>,
    /// The place worked out last must be accessed.
    seen: bool,
}

fn reg(t: Temp) -> Reg {
    Reg(FIRST + t.0)
}

fn touches_memory(op: &Op) -> bool {
    matches!(op, Op::Load { .. } | Op::Store { .. } | Op::CopyMemory { .. } | Op::Call { .. } | Op::Asm { .. })
}

impl Select<'_> {
    // --- instructions ---------------------------------------------------------------------------

    fn emit(&mut self, kind: Kind, width: Width, src: Ea, dst: Ea) {
        let mem = src.is_mem() || dst.is_mem();
        let seen = mem && std::mem::take(&mut self.seen);
        self.out.push(Ins { kind, width, src, dst, uses: Vec::new(), defs: Vec::new(), span: self.span, seen });
    }

    fn special(&mut self, kind: Kind, uses: Vec<Reg>, defs: Vec<Reg>) {
        let (src, dst) = (Ea::None, Ea::None);
        self.out.push(Ins { kind, width: Width::B4, src, dst, uses, defs, span: self.span, seen: false });
    }

    fn data_reg(&mut self, width: Width) -> Reg {
        self.code.new_reg(false, width)
    }

    fn is_address(&self, ea: Ea) -> bool {
        ea.reg().is_some_and(|r| self.code.is_address(r))
    }

    fn mv(&mut self, width: Width, src: Ea, dst: Ea) {
        // a byte can't come from an address register
        let src = if width == Width::B1 && self.is_address(src) { Ea::Reg(self.data(src, width)) } else { src };
        self.emit(Kind::Move, width, src, dst);
    }

    /// The operand in a data register.
    fn data(&mut self, ea: Ea, width: Width) -> Reg {
        match ea {
            Ea::Reg(r) if !self.code.is_address(r) => r,
            _ => {
                let r = self.data_reg(width);
                let whole = self.is_address(ea);
                self.emit(Kind::Move, if whole { Width::B4 } else { width }, ea, Ea::Reg(r));
                if whole {
                    self.code.regs[(r.0 - FIRST) as usize].width = Width::B4;
                }
                r
            }
        }
    }

    fn address(&mut self, ea: Ea) -> Reg {
        match ea {
            Ea::Reg(r) if self.code.is_address(r) => r,
            _ => {
                let r = self.code.new_reg(true, Width::B4);
                self.load_address(ea, r);
                r
            }
        }
    }

    /// Puts a 32-bit value in an address register.
    fn load_address(&mut self, ea: Ea, to: Reg) {
        match ea {
            Ea::Address(s, n) => self.emit(Kind::Lea, Width::B4, Ea::Mem(Mem::new(Base::Symbol(s), n)), Ea::Reg(to)),
            Ea::Imm(n) => {
                let n = fold::wrap(n, 4, false);
                self.emit(Kind::Lea, Width::B4, Ea::Mem(Mem::new(Base::Fixed, n)), Ea::Reg(to))
            }
            _ => self.emit(Kind::Move, Width::B4, ea, Ea::Reg(to)),
        }
    }

    // --- operands -------------------------------------------------------------------------------

    fn value(&mut self, v: Value, width: Width) -> Ea {
        match v {
            Value::Temp(t) => match self.folded.iter().find(|f| f.0 == t) {
                Some((_, place)) => {
                    let place = *place;
                    Ea::Mem(self.mem(&place))
                }
                None => Ea::Reg(reg(t)),
            },
            Value::Const(n) => Ea::Imm(fold::wrap(n, width.bytes(), true)),
            Value::Addr(s, n) => Ea::Address(s, n),
        }
    }

    fn mem(&mut self, p: &Place) -> Mem {
        let mut offset = p.offset;
        let mut base = match p.base {
            ir::Base::Symbol(s) => Base::Symbol(s),
            ir::Base::Fixed => Base::Fixed,
            ir::Base::Slot(s) => Base::Slot(s),
            ir::Base::Pointer(t) => Base::Reg(self.address(Ea::Reg(reg(t)))),
        };
        if let Base::Reg(r) = base {
            offset = fold::wrap(offset, 4, true);
            if !(-0x8000..0x8000).contains(&offset) {
                let far = self.code.new_reg(true, Width::B4);
                self.emit(Kind::Move, Width::B4, Ea::Reg(r), Ea::Reg(far));
                self.emit(Kind::Add, Width::B4, Ea::Imm(offset), Ea::Reg(far));
                (base, offset) = (Base::Reg(far), 0);
            }
        }
        let index = p.index.map(|(t, w)| {
            let small = matches!(base, Base::Reg(_)) && (-0x80..0x80).contains(&offset);
            if !small {
                let near = self.code.new_reg(true, Width::B4);
                self.emit(Kind::Lea, Width::B4, Ea::Mem(Mem::new(base, offset)), Ea::Reg(near));
                (base, offset) = (Base::Reg(near), 0);
            }
            (reg(t), w)
        });
        self.seen = self.f.seen(p);
        Mem { base, index, offset }
    }

    // --- blocks ---------------------------------------------------------------------------------

    fn params(&mut self, uses: &[usize]) {
        let signature = signature(self.p, self.f.func);
        for (t, arrives) in self.f.params.iter().zip(&signature.params) {
            let width = self.f.temps[t.0 as usize].width;
            if uses[t.0 as usize] == 0 && !self.f.temps[t.0 as usize].kept {
                continue;
            }
            let from = match arrives {
                Arrives::Reg(r) => Ea::Reg(*r),
                Arrives::Stack(n) => Ea::Mem(Mem::new(Base::Param, *n as i64)),
            };
            // a byte that comes in an address register can't be: only addresses do
            self.emit(Kind::Move, width, from, Ea::Reg(reg(*t)));
        }
    }

    fn block(&mut self, b: &ir::Block, uses: &[usize], defs: &[usize]) -> Block {
        self.folded.clear();
        let single = |t: Temp| {
            let i = t.0 as usize;
            uses[i] == 1 && defs[i] == 1 && !self.f.temps[i].kept
        };
        // a bit tested at the end of the block
        let mut ins = &b.ins[..];
        let mut bit = None;
        if let (
            ir::End::Branch {
                cond: Cond { op: op @ (BinOp::Eq | BinOp::Ne), a: Value::Temp(t), b: Value::Const(0), .. },
                ..
            },
            Some(ir::Ins { op: Op::Bin { op: BinOp::And, width, dst, a, b: Value::Const(mask), .. }, .. }),
        ) = (&b.end, b.ins.last())
        {
            let mask = fold::wrap(*mask, width.bytes(), false);
            if dst == t && single(*t) && mask.count_ones() == 1 {
                bit = Some((condition(*op, false), *a, *width, mask.trailing_zeros() as i64));
                ins = &b.ins[..b.ins.len() - 1];
            }
        }
        // reads that their only use can do itself
        let mut skip = vec![false; b.ins.len()];
        for (i, x) in b.ins.iter().enumerate() {
            let Op::Load { width, dst, from } = &x.op else { continue };
            if !single(*dst) {
                continue;
            }
            for (j, y) in b.ins.iter().enumerate().skip(i + 1) {
                if y.op.uses().contains(dst) {
                    let mut y = y.op.clone();
                    let direct = y.values_mut().iter().any(|(v, w)| **v == Value::Temp(*dst) && w == width);
                    skip[i] = direct;
                    break;
                }
                if touches_memory(&y.op) || y.op.defs().iter().any(|d| from.temps().any(|t| t == *d)) {
                    break;
                }
                if j + 1 == b.ins.len() {
                    let mut end = b.end;
                    skip[i] = end.values_mut().iter().any(|(v, w)| **v == Value::Temp(*dst) && w == width);
                }
            }
            if i + 1 == b.ins.len() {
                let mut end = b.end;
                skip[i] = end.values_mut().iter().any(|(v, w)| **v == Value::Temp(*dst) && w == width);
            }
            if skip[i] {
                self.folded.push((*dst, *from));
            }
        }
        let mut i = 0;
        while i < ins.len() {
            self.span = ins[i].span;
            if let [Ins3::Load(w, t, from), Ins3::Other(op), Ins3::Store(w2, to, r), ..] = &triple(&ins[i..])[..] {
                if w == w2
                    && from == to
                    && op.dst() == Some(*r)
                    && single(*t)
                    && single(*r)
                    && self.in_place(op, *t, *w, to)
                {
                    i += 3;
                    continue;
                }
            }
            if !skip[i] {
                self.op(&ins[i].op);
            }
            i += 1;
        }
        self.span = b.end_span;
        let mut end_uses = Vec::new();
        let end = match b.end {
            ir::End::Jump(to) => End::Jump(to),
            ir::End::Branch { yes, no, .. } if bit.is_some() => {
                let (cc, a, width, n) = bit.unwrap();
                let ea = match self.value(a, width) {
                    ea @ Ea::Mem(_) if width == Width::B1 => ea,
                    ea => Ea::Reg(self.data(ea, width)),
                };
                self.emit(Kind::Btst, Width::B1, Ea::Imm(n), ea);
                End::Branch { cc, yes, no }
            }
            ir::End::Branch { cond, yes, no } => {
                let cc = self.compare(cond.op, cond.width, cond.signed, cond.a, cond.b);
                End::Branch { cc, yes, no }
            }
            ir::End::Return(v) => {
                if let Some((v, width)) = v {
                    let to = signature(self.p, self.f.func).ret.expect("the function returns something");
                    let ea = self.value(v, width);
                    if to.0 >= 8 {
                        self.load_address(ea, to);
                    } else {
                        self.mv(width, ea, Ea::Reg(to));
                    }
                    end_uses.push(to);
                }
                End::Return
            }
        };
        Block { ins: std::mem::take(&mut self.out), end, end_span: b.end_span, depth: b.depth, end_uses }
    }

    /// `place op= value` as one instruction, which reads and writes the place as the three do. False if
    /// there is none.
    fn in_place(&mut self, op: &Op, read: Temp, width: Width, place: &Place) -> bool {
        let (kind, other) = match op {
            Op::Neg { width: w, a, .. } if *w == width && *a == Value::Temp(read) => (Kind::Neg, None),
            Op::Not { width: w, a, .. } if *w == width && *a == Value::Temp(read) => (Kind::Not, None),
            Op::Bin { op, width: w, a, b, .. } if *w == width => {
                let kind = match op {
                    BinOp::Add => Kind::Add,
                    BinOp::Sub => Kind::Sub,
                    BinOp::And => Kind::And,
                    BinOp::Or => Kind::Or,
                    BinOp::Xor => Kind::Eor,
                    _ => return false,
                };
                match (a, b) {
                    (Value::Temp(t), other) if *t == read => (kind, Some(*other)),
                    (other, Value::Temp(t)) if *t == read && *op != BinOp::Sub => (kind, Some(*other)),
                    _ => return false,
                }
            }
            _ => return false,
        };
        let src = match other {
            None => Ea::None,
            Some(v) => match self.value(v, width) {
                ea @ (Ea::Imm(_) | Ea::Address(..)) => ea,
                ea => Ea::Reg(self.data(ea, width)),
            },
        };
        let m = self.mem(place);
        self.emit(kind, width, src, Ea::Mem(m));
        true
    }

    fn op(&mut self, op: &Op) {
        match op {
            Op::Bin { op, width, signed, dst, a, b } => self.bin(*op, *width, *signed, reg(*dst), *a, *b),
            Op::MulWide { signed, dst, a, b } => {
                let kind = if *signed { Kind::Muls } else { Kind::Mulu };
                self.two(kind, Width::B2, reg(*dst), *a, *b, true);
                self.widen_result(reg(*dst));
            }
            Op::Neg { width, dst, a } | Op::Not { width, dst, a } => {
                let kind = if matches!(op, Op::Neg { .. }) { Kind::Neg } else { Kind::Not };
                let a = self.value(*a, *width);
                self.on_data(reg(*dst), *width, |s, d| {
                    s.mv(*width, a, Ea::Reg(d));
                    s.emit(kind, *width, Ea::None, Ea::Reg(d));
                });
            }
            Op::Widen { from, to, signed, dst, a } => {
                let a = self.value(*a, *from);
                self.on_data(reg(*dst), *to, |s, d| s.widen(*from, *to, *signed, a, d));
            }
            Op::Copy { width, dst, a } => {
                let a = self.value(*a, *width);
                self.put(*width, a, reg(*dst));
            }
            Op::AddressOf { dst, place } => {
                let m = self.mem(place);
                self.seen = false;
                let dst = reg(*dst);
                let to = if self.code.is_address(dst) { dst } else { self.code.new_reg(true, Width::B4) };
                self.emit(Kind::Lea, Width::B4, Ea::Mem(m), Ea::Reg(to));
                if to != dst {
                    self.emit(Kind::Move, Width::B4, Ea::Reg(to), Ea::Reg(dst));
                }
            }
            Op::Load { width, dst, from } => {
                let m = self.mem(from);
                self.emit(Kind::Move, *width, Ea::Mem(m), Ea::Reg(reg(*dst)));
            }
            Op::Store { width, to, a } => {
                let a = self.value(*a, *width);
                let seen = std::mem::take(&mut self.seen);
                let a = match a {
                    // shorter through a register
                    Ea::Imm(-128..=127) if *width == Width::B4 => Ea::Reg(self.data(a, *width)),
                    Ea::Reg(_) if *width == Width::B1 && self.is_address(a) => Ea::Reg(self.data(a, *width)),
                    a => a,
                };
                let m = self.mem(to);
                self.seen |= seen;
                self.emit(Kind::Move, *width, a, Ea::Mem(m));
            }
            Op::Fresh { dst } => self.special(Kind::Fresh, Vec::new(), vec![reg(*dst)]),
            Op::CopyMemory { to, from, len, align } => self.copy(to, from, *len as i64, *align > 1),
            Op::Call { func, args, dst } => self.call(*func, args, *dst),
            Op::Asm { block, locals } => {
                let locals: Vec<(usize, Reg)> = locals.iter().map(|(l, t)| (*l, reg(*t))).collect();
                let regs: Vec<Reg> = locals.iter().map(|l| l.1).collect();
                let changed = regs.iter().copied().chain(SCRATCH).collect();
                self.special(Kind::Asm(*block, locals), regs, changed);
            }
        }
    }

    fn put(&mut self, width: Width, src: Ea, dst: Reg) {
        if self.code.is_address(dst) {
            self.load_address(src, dst);
        } else {
            self.mv(width, src, Ea::Reg(dst));
        }
    }

    /// Works out something in a data register, and moves it to `dst` if that is an address register.
    fn on_data(&mut self, dst: Reg, width: Width, work: impl FnOnce(&mut Self, Reg)) {
        if !self.code.is_address(dst) {
            return work(self, dst);
        }
        let d = self.data_reg(width);
        work(self, d);
        self.emit(Kind::Move, Width::B4, Ea::Reg(d), Ea::Reg(dst));
    }

    fn widen(&mut self, from: Width, to: Width, signed: bool, a: Ea, d: Reg) {
        if let Ea::Imm(n) = a {
            let n = fold::wrap(fold::wrap(n, from.bytes(), signed), to.bytes(), true);
            return self.emit(Kind::Move, to, Ea::Imm(n), Ea::Reg(d));
        }
        if signed {
            self.mv(from, a, Ea::Reg(d));
            if from == Width::B1 {
                self.emit(Kind::Ext, Width::B2, Ea::None, Ea::Reg(d));
            }
            if to == Width::B4 {
                self.emit(Kind::Ext, Width::B4, Ea::None, Ea::Reg(d));
            }
            return;
        }
        let a = if from == Width::B1 && self.is_address(a) { Ea::Reg(self.data(a, from)) } else { a };
        let seen = std::mem::take(&mut self.seen);
        self.emit(Kind::Move, Width::B4, Ea::Imm(0), Ea::Reg(d));
        self.seen = seen;
        self.emit(Kind::Insert, from, a, Ea::Reg(d));
    }

    fn widen_result(&mut self, r: Reg) {
        if !r.is_real() {
            self.code.regs[(r.0 - FIRST) as usize].width = Width::B4;
        }
    }

    /// `dst = a kind b`, both in registers of data unless they can be otherwise.
    fn two(&mut self, kind: Kind, width: Width, dst: Reg, a: Value, b: Value, either_way: bool) {
        let (mut a, mut b) = (self.value(a, width), self.value(b, width));
        let seen = self.seen;
        if either_way && b == Ea::Reg(dst) {
            std::mem::swap(&mut a, &mut b);
        }
        let from_data = !matches!(kind, Kind::Add | Kind::Sub);
        if self.is_address(b) && (from_data || width == Width::B1) || kind == Kind::Eor && b.is_mem() {
            b = Ea::Reg(self.data(b, width));
        }
        let word_only = matches!(kind, Kind::Mulu | Kind::Muls) && width == Width::B1 && b.is_mem();
        let small = matches!(b, Ea::Imm(-128..=127))
            && !(matches!(kind, Kind::Add | Kind::Sub) && matches!(b, Ea::Imm(-8..=8)))
            && !matches!(kind, Kind::Mulu | Kind::Muls)
            && width == Width::B4;
        if word_only || small {
            b = Ea::Reg(self.data(b, width));
        }
        let uses_dst = match b {
            Ea::Reg(r) => r == dst,
            Ea::Mem(m) => m.regs().any(|r| r == dst),
            _ => false,
        };
        self.seen = seen;
        if uses_dst && a != Ea::Reg(dst) {
            let d = self.data_reg(width);
            self.mv(width, a, Ea::Reg(d));
            self.seen = seen;
            self.emit(kind, width, b, Ea::Reg(d));
            self.emit(Kind::Move, width, Ea::Reg(d), Ea::Reg(dst));
            return;
        }
        if a != Ea::Reg(dst) {
            self.mv(width, a, Ea::Reg(dst));
            self.seen = seen;
        }
        self.emit(kind, width, b, Ea::Reg(dst));
    }

    fn bin(&mut self, op: BinOp, width: Width, signed: bool, dst: Reg, a: Value, b: Value) {
        if op.compares() {
            let cc = self.compare(op, width, signed, a, b);
            self.emit(Kind::Set(cc), Width::B1, Ea::None, Ea::Reg(dst));
            self.emit(Kind::Neg, Width::B1, Ea::None, Ea::Reg(dst));
            return;
        }
        if self.code.is_address(dst) && matches!(op, BinOp::Add | BinOp::Sub) {
            return self.address_sum(op, dst, a, b);
        }
        self.on_data(dst, width, |s, d| match op {
            BinOp::Add => s.two(Kind::Add, width, d, a, b, true),
            BinOp::Sub => s.two(Kind::Sub, width, d, a, b, false),
            BinOp::And => s.two(Kind::And, width, d, a, b, true),
            BinOp::Or => s.two(Kind::Or, width, d, a, b, true),
            BinOp::Xor => s.two(Kind::Eor, width, d, a, b, true),
            BinOp::Mul if width == Width::B4 => s.runtime(Runtime::Multiply, D0, d, a, b),
            // the low half of the product is the same for all signs, and so for bytes
            BinOp::Mul => {
                s.two(Kind::Mulu, width, d, a, b, true);
                s.widen_result(d);
            }
            BinOp::Div | BinOp::Rem => s.divide(op == BinOp::Rem, width, signed, d, a, b),
            BinOp::Shl | BinOp::Shr => s.shift(op == BinOp::Shl, width, signed, d, a, b),
            _ => unreachable!("a condition is not worked out here"),
        });
    }

    fn address_sum(&mut self, op: BinOp, dst: Reg, a: Value, b: Value) {
        let (mut a, mut b) = (self.value(a, Width::B4), self.value(b, Width::B4));
        if op == BinOp::Add && b == Ea::Reg(dst) {
            std::mem::swap(&mut a, &mut b);
        }
        let seen = std::mem::take(&mut self.seen);
        if let (Ea::Reg(r), Ea::Imm(n)) = (a, b) {
            let n = if op == BinOp::Add { n } else { -n };
            if r != dst && self.code.is_address(r) && (-0x8000..0x8000).contains(&n) {
                return self.emit(Kind::Lea, Width::B4, Ea::Mem(Mem::new(Base::Reg(r), n)), Ea::Reg(dst));
            }
        }
        let used = b == Ea::Reg(dst) || matches!(b, Ea::Mem(m) if m.regs().any(|r| r == dst));
        let to = if used && a != Ea::Reg(dst) { self.code.new_reg(true, Width::B4) } else { dst };
        self.seen = seen;
        if a != Ea::Reg(to) {
            self.load_address(a, to);
            self.seen = seen;
        }
        self.emit(if op == BinOp::Add { Kind::Add } else { Kind::Sub }, Width::B4, b, Ea::Reg(to));
        if to != dst {
            self.emit(Kind::Move, Width::B4, Ea::Reg(to), Ea::Reg(dst));
        }
    }

    fn runtime(&mut self, what: Runtime, result: Reg, dst: Reg, a: Value, b: Value) {
        let (a, b) = (self.value(a, Width::B4), self.value(b, Width::B4));
        let seen = self.seen;
        let (a, b) = (self.apart(a, Width::B4), self.apart(b, Width::B4));
        self.seen = seen;
        self.emit(Kind::Move, Width::B4, a, Ea::Reg(D0));
        self.seen = seen;
        self.emit(Kind::Move, Width::B4, b, Ea::Reg(D1));
        self.special(Kind::Runtime(what), vec![D0, D1], vec![D0, D1]);
        self.emit(Kind::Move, Width::B4, Ea::Reg(result), Ea::Reg(dst));
    }

    /// The operand, copied if it is in a register of its own, so that filling the registers of a call
    /// can't overwrite it first.
    fn apart(&mut self, ea: Ea, width: Width) -> Ea {
        let pinned = |s: &Self, r: Reg| s.code.virtual_of(r).is_some_and(|v| v.pin.is_some());
        match ea {
            Ea::Reg(r) if pinned(self, r) => {
                let new = self.code.new_reg(self.code.is_address(r), width);
                self.emit(Kind::Move, width, ea, Ea::Reg(new));
                Ea::Reg(new)
            }
            Ea::Mem(m) if m.regs().any(|r| pinned(self, r)) => Ea::Reg(self.data(ea, width)),
            ea => ea,
        }
    }

    fn divide(&mut self, remainder: bool, width: Width, signed: bool, d: Reg, a: Value, b: Value) {
        if width == Width::B4 {
            let what = if signed { Runtime::DivideSigned } else { Runtime::DivideUnsigned };
            return self.runtime(what, if remainder { D1 } else { D0 }, d, a, b);
        }
        let (a, b) = (self.value(a, width), self.value(b, width));
        let mut by = match b {
            Ea::Imm(n) => Ea::Imm(fold::wrap(n, width.bytes(), signed)),
            Ea::Reg(_) | Ea::Mem(_) if width == Width::B1 => {
                let r = self.data_reg(Width::B2);
                self.widen(width, Width::B2, signed, b, r);
                Ea::Reg(r)
            }
            b if self.is_address(b) => Ea::Reg(self.data(b, width)),
            b => b,
        };
        if let Ea::Mem(m) = by {
            if m.regs().any(|r| r == d) {
                by = Ea::Reg(self.data(by, width));
            }
        }
        // apart from `d`, which `b` may be
        let t = self.data_reg(Width::B4);
        // the overflow flag must get from the division to the remainder
        self.code.regs[(t.0 - FIRST) as usize].kept = remainder;
        self.widen(width, Width::B4, signed, a, t);
        self.seen = by.is_mem();
        self.emit(if signed { Kind::Divs } else { Kind::Divu }, Width::B2, by, Ea::Reg(t));
        if remainder && signed && !matches!(by, Ea::Imm(_)) && width == Width::B2 {
            self.emit(Kind::Remainder, Width::B4, Ea::None, Ea::Reg(t));
        } else if remainder {
            self.emit(Kind::Swap, Width::B4, Ea::None, Ea::Reg(t));
        }
        self.emit(Kind::Move, width, Ea::Reg(t), Ea::Reg(d));
    }

    fn shift(&mut self, left: bool, width: Width, signed: bool, d: Reg, a: Value, b: Value) {
        let kind = match (left, signed) {
            (true, _) => Kind::Shl,
            (false, false) => Kind::Shr,
            (false, true) => Kind::Asr,
        };
        let bits = width.bits() as i64;
        let (a, b) = (self.value(a, width), self.value(b, width));
        let seen = std::mem::take(&mut self.seen);
        let count = match b {
            Ea::Imm(n) => n & (bits - 1),
            b => {
                self.seen = seen && b.is_mem();
                let mut by = self.data(b, width);
                if by == d && a != Ea::Reg(d) {
                    let other = self.data_reg(width);
                    self.emit(Kind::Move, width, Ea::Reg(by), Ea::Reg(other));
                    by = other;
                }
                self.seen = seen && a.is_mem();
                if a != Ea::Reg(d) {
                    self.mv(width, a, Ea::Reg(d));
                }
                self.emit(kind, width, Ea::Reg(by), Ea::Reg(d));
                return;
            }
        };
        self.seen = seen;
        if a != Ea::Reg(d) {
            self.mv(width, a, Ea::Reg(d));
        }
        let on = Ea::Reg(d);
        if count == bits - 1 && kind == Kind::Asr {
            return self.emit(Kind::Sign, width, Ea::None, on);
        }
        if width == Width::B4 && count >= 16 {
            let rest = count - 16;
            let by = |s: &mut Self, kind: Kind| {
                if rest > 0 {
                    let n = if rest > 8 { Ea::Reg(s.data(Ea::Imm(rest), Width::B1)) } else { Ea::Imm(rest) };
                    s.emit(kind, Width::B2, n, on);
                }
            };
            match kind {
                Kind::Shl => {
                    by(self, Kind::Shl);
                    self.emit(Kind::Swap, Width::B4, Ea::None, on);
                    self.emit(Kind::ClearLow, Width::B2, Ea::None, on);
                }
                Kind::Shr => {
                    self.emit(Kind::ClearLow, Width::B2, Ea::None, on);
                    self.emit(Kind::Swap, Width::B4, Ea::None, on);
                    by(self, Kind::Shr);
                }
                _ => {
                    self.emit(Kind::Swap, Width::B4, Ea::None, on);
                    by(self, Kind::Asr);
                    self.emit(Kind::Ext, Width::B4, Ea::None, on);
                }
            }
            return;
        }
        if count == 1 && left {
            return self.emit(Kind::Add, width, on, on);
        }
        let n = if count > 8 { Ea::Reg(self.data(Ea::Imm(count), Width::B1)) } else { Ea::Imm(count) };
        self.emit(kind, width, n, on);
    }

    /// Compares, and gives the condition to test.
    fn compare(&mut self, op: BinOp, width: Width, signed: bool, a: Value, b: Value) -> Cc {
        let cc = condition(op, signed);
        let (a, b) = (self.value(a, width), self.value(b, width));
        // to the left, what a comparison can have there
        let (mut a, mut b, cc) = match (a, b) {
            (Ea::Imm(_) | Ea::Address(..), Ea::Reg(_) | Ea::Mem(_)) | (Ea::Mem(_), Ea::Reg(_)) => (b, a, swapped(cc)),
            _ => (a, b, cc),
        };
        if matches!(a, Ea::Imm(_) | Ea::Address(..)) || self.is_address(a) && width != Width::B4 {
            a = Ea::Reg(self.data(a, width));
        }
        if b == Ea::Imm(0) {
            if self.is_address(a) {
                a = Ea::Reg(self.data(a, width));
            }
            self.emit(Kind::Tst, width, Ea::None, a);
            return match cc {
                Cc::Lt => Cc::Mi,
                Cc::Ge => Cc::Pl,
                cc => cc,
            };
        }
        let small = width == Width::B4 && matches!(b, Ea::Imm(-128..=127)) && !a.is_mem() && !self.is_address(a);
        if small || width == Width::B1 && self.is_address(b) {
            b = Ea::Reg(self.data(b, width));
        }
        self.emit(Kind::Cmp, width, b, a);
        cc
    }

    // --- calls and copies -----------------------------------------------------------------------

    fn call(&mut self, func: usize, args: &[(Value, Width)], dst: Option<Temp>) {
        let signature = signature(self.p, func);
        self.code.args = self.code.args.max(signature.stack);
        let mut ready = Vec::new();
        for (v, w) in args {
            let ea = self.value(*v, *w);
            let seen = self.seen;
            let ea = self.apart(ea, *w);
            self.seen = seen;
            ready.push(ea);
        }
        let mut uses = Vec::new();
        // the stack first, as it needs registers on the way there
        for ((ea, (_, w)), arrives) in ready.iter().zip(args).zip(&signature.params) {
            if let Arrives::Stack(n) = arrives {
                self.mv(*w, *ea, Ea::Mem(Mem::new(Base::Arg, *n as i64)));
            }
        }
        for ((ea, (_, w)), arrives) in ready.iter().zip(args).zip(&signature.params) {
            if let Arrives::Reg(r) = arrives {
                self.seen = ea.is_mem();
                self.put(*w, *ea, *r);
                uses.push(*r);
            }
        }
        let mut defs = SCRATCH.to_vec();
        defs.extend(signature.ret.filter(|r| !SCRATCH.contains(r)));
        self.special(Kind::Call(func), uses, defs);
        if let (Some(t), Some(r)) = (dst, signature.ret) {
            let width = Width::of(self.p.size(self.p.funcs[func].ret.as_ref().unwrap()));
            self.put(width, Ea::Reg(r), reg(t));
        }
    }

    fn copy(&mut self, to: &Place, from: &Place, len: i64, even: bool) {
        let step = if even { 4 } else { 1 };
        let (from_seen, to_seen) = (self.f.seen(from), self.f.seen(to));
        let near = |p: &Place| p.index.is_none() && p.offset.abs() < 0x7F00;
        let (mut source, mut target);
        if near(from) && near(to) && len / step + len % step <= 6 {
            source = self.mem(from);
            target = self.mem(to);
            let mut left = len;
            while left > 0 {
                let width = match left {
                    4.. if even => Width::B4,
                    2.. if even => Width::B2,
                    _ => Width::B1,
                };
                self.seen = from_seen || to_seen;
                self.emit(Kind::Move, width, Ea::Mem(source), Ea::Mem(target));
                let n = width.bytes() as i64;
                (source.offset, target.offset, left) = (source.offset + n, target.offset + n, left - n);
            }
            return;
        }
        let pointer = |s: &mut Self, p: &Place| {
            let m = s.mem(p);
            s.seen = false;
            let r = s.code.new_reg(true, Width::B4);
            s.emit(Kind::Lea, Width::B4, Ea::Mem(m), Ea::Reg(r));
            r
        };
        let (a, b) = (pointer(self, from), pointer(self, to));
        source = Mem::new(Base::Next(a), 0);
        target = Mem::new(Base::Next(b), 0);
        let width = if even { Width::B4 } else { Width::B1 };
        // as many turns of up to 65536 as it takes
        let mut turns = len / step;
        while turns > 0 {
            let now = turns.min(0x1_0000);
            let count = self.data_reg(Width::B2);
            self.emit(Kind::Move, if now <= 128 { Width::B4 } else { Width::B2 }, Ea::Imm(now - 1), Ea::Reg(count));
            self.widen_result(count);
            // `dbf` can't count in memory
            self.code.regs[(count.0 - FIRST) as usize].kept = true;
            let label = self.code.labels;
            self.code.labels += 1;
            self.special(Kind::Label(label), Vec::new(), Vec::new());
            self.seen = true;
            self.emit(Kind::Move, width, Ea::Mem(source), Ea::Mem(target));
            self.special(Kind::Loop(label), vec![count, a, b], vec![count]);
            self.out.last_mut().unwrap().dst = Ea::Reg(count);
            turns -= now;
        }
        for width in [Width::B2, Width::B1] {
            if even && len & width.bytes() as i64 != 0 {
                self.seen = true;
                self.emit(Kind::Move, width, Ea::Mem(source), Ea::Mem(target));
            }
        }
    }
}

/// What starts a list of instructions, to look for a read, an operation and a write.
enum Ins3<'a> {
    Load(Width, Temp, Place),
    Other(&'a Op),
    Store(Width, Place, Temp),
}

fn triple(ins: &[ir::Ins]) -> Vec<Ins3<'_>> {
    let kinds = ins.iter().take(3).map(|i| match &i.op {
        Op::Load { width, dst, from } => Ins3::Load(*width, *dst, *from),
        Op::Store { width, to, a: Value::Temp(t) } => Ins3::Store(*width, *to, *t),
        op => Ins3::Other(op),
    });
    kinds.collect()
}
