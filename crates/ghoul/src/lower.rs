//! Turns a checked function into three-address code. Things happen in the order `eval` gives them.

use crate::ast::{BinOp, UnOp};
use crate::check::fold;
use crate::hir::*;
use crate::ir::{self, Base, Block, Cond, End, Function, Ins, Op, Temp, TempInfo, Width};
use crate::target::Cpu;
use necroassembler::Span;

/// Where a place is: in a register, or in memory.
enum At {
    Temp(Temp),
    Memory(ir::Place),
}

/// A number of an array or struct being built: where it goes in it, and its value or where it is.
struct Part {
    offset: i64,
    width: Width,
    from: Result<ir::Value, ir::Place>,
}

struct Lower<'a> {
    p: &'a Program,
    f: &'a Func,
    out: Function,
    /// By local: what holds it.
    homes: Vec<Home>,
    /// The blocks in the order they are laid out, by the number they were made with.
    order: Vec<usize>,
    blocks: Vec<Option<Block>>,
    now: usize,
    ins: Vec<Ins>,
    /// False after a jump, where nothing gets to.
    live: bool,
    span: Span,
    depth: u32,
    /// Where `continue` and `break` go, for each open loop.
    loops: Vec<(usize, usize)>,
    /// The pinned locals in reach.
    pinned: Vec<usize>,
}

#[derive(Clone, Copy)]
enum Home {
    Temp(Temp),
    Slot(usize),
}

pub fn lower(p: &Program, func: usize) -> Function {
    let f = &p.funcs[func];
    let mut out = Function { func, temps: Vec::new(), params: Vec::new(), slots: Vec::new(), blocks: Vec::new() };
    let mut homes = Vec::new();
    for (i, l) in f.locals.iter().enumerate() {
        if l.addressed || !l.ty.is_scalar() {
            out.slots.push(ir::Slot { local: Some(i), size: p.size(&l.ty), seen: l.addressed });
            homes.push(Home::Slot(out.slots.len() - 1));
        } else {
            let (width, address) = (Width::of(p.size(&l.ty)), l.ty.is_address());
            let kept = l.pin.is_some() || l.in_asm;
            out.temps.push(TempInfo { width, address, local: Some(i), kept, counts: None });
            homes.push(Home::Temp(Temp(out.temps.len() as u32 - 1)));
        }
    }
    let pinned = (0..f.params).filter(|i| f.locals[*i].pin.is_some()).collect();
    let mut l = Lower {
        p,
        f,
        out,
        homes,
        order: vec![0],
        blocks: vec![None],
        now: 0,
        ins: Vec::new(),
        live: true,
        span: f.span,
        depth: 0,
        loops: Vec::new(),
        pinned,
    };
    for i in 0..f.params {
        match l.homes[i] {
            Home::Temp(t) => l.out.params.push(t),
            Home::Slot(s) => {
                let ty = &f.locals[i].ty;
                let width = Width::of(p.size(ty));
                let t = l.out.new_temp(width, ty.is_address());
                l.out.params.push(t);
                let to = ir::Place::slot(s);
                l.emit(Op::Store { width, to, a: ir::Value::Temp(t) });
            }
        }
    }
    l.block(&f.body);
    l.span = f.end;
    l.finish(End::Return(None));
    // number the blocks in the order they are laid out
    let mut number = vec![0; l.blocks.len()];
    l.order.iter().enumerate().for_each(|(new, old)| number[*old] = new);
    for old in &l.order {
        let mut b = l.blocks[*old].take().expect("a block without an end");
        match &mut b.end {
            End::Jump(to) => *to = number[*to],
            End::Branch { yes, no, .. } => (*yes, *no) = (number[*yes], number[*no]),
            End::Return(_) => {}
        }
        l.out.blocks.push(b);
    }
    l.out
}

/// True if the statements use a local, `asm` included.
fn mentions(p: &Program, stmts: &[Stmt], local: usize) -> bool {
    fn place(l: usize, x: &Place) -> bool {
        match &x.kind {
            PlaceKind::Local(i) => *i == l,
            PlaceKind::Var(_) | PlaceKind::Data(_) => false,
            PlaceKind::Deref(e, _) => expr(l, e),
            PlaceKind::Index(inner, e) => place(l, inner) || expr(l, e),
            PlaceKind::Offset(a, b) => expr(l, a) || expr(l, b),
            PlaceKind::Field(inner, _) => place(l, inner),
        }
    }
    fn expr(l: usize, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Num(_) | ExprKind::Address(_) => false,
            ExprKind::Load(x) | ExprKind::AddrOf(x) => place(l, x),
            ExprKind::Unary(_, a) | ExprKind::Convert(a) => expr(l, a),
            ExprKind::Binary(_, a, b) => expr(l, a) || expr(l, b),
            ExprKind::Call(_, args) => args.iter().any(|a| expr(l, a)),
            ExprKind::List(items) => items.iter().any(|i| expr(l, &i.1)),
        }
    }
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Let(_, Some(e)) | StmtKind::Expr(e) | StmtKind::Return(Some(e)) => expr(local, e),
        StmtKind::Assign(x, _, e) => place(local, x) || expr(local, e),
        StmtKind::If(c, yes, no) => expr(local, c) || mentions(p, yes, local) || mentions(p, no, local),
        StmtKind::While(c, body) => expr(local, c) || mentions(p, body, local),
        StmtKind::ForRange(_, a, b, body) => expr(local, a) || expr(local, b) || mentions(p, body, local),
        StmtKind::ForEach(_, x, body) => place(local, x) || mentions(p, body, local),
        StmtKind::Asm(a) => p.asms[*a].names.iter().any(|n| n.1 == AsmName::Local(local)),
        StmtKind::Block(b) => mentions(p, b, local),
        StmtKind::Let(_, None) | StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => false,
    })
}

impl Lower<'_> {
    // --- blocks ---------------------------------------------------------------------------------

    fn emit(&mut self, op: Op) {
        self.ins.push(Ins { op, span: self.span });
    }

    fn new_block(&mut self) -> usize {
        self.blocks.push(None);
        self.blocks.len() - 1
    }

    fn finish(&mut self, end: End) {
        let ins = std::mem::take(&mut self.ins);
        self.blocks[self.now] = Some(Block { ins, end, end_span: self.span, depth: self.depth });
        self.live = false;
    }

    fn jump(&mut self, to: usize) {
        self.finish(End::Jump(to));
    }

    /// Goes on in a block, which is laid out here.
    fn start(&mut self, b: usize) {
        self.order.push(b);
        self.now = b;
        self.live = true;
    }

    fn temp(&mut self, ty: &Ty) -> Temp {
        let width = self.width(ty);
        self.out.new_temp(width, ty.is_address())
    }

    fn width(&self, ty: &Ty) -> Width {
        Width::of(self.p.size(ty))
    }

    // --- statements -----------------------------------------------------------------------------

    fn block(&mut self, stmts: &[Stmt]) {
        let pinned = self.pinned.len();
        for s in stmts {
            if !self.live {
                // nothing gets here, but it is lowered all the same: a block needs an end
                let b = self.new_block();
                self.start(b);
            }
            self.span = s.span;
            self.statement(s);
        }
        if !self.live {
            let b = self.new_block();
            self.start(b);
        }
        self.pinned.truncate(pinned);
    }

    fn statement(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Let(i, e) => {
                match self.homes[*i] {
                    // `asm` may be the first to use it: nothing before this holds its value
                    Home::Temp(t) if e.is_none() && self.out.temps[t.0 as usize].kept => {
                        self.emit(Op::Fresh { dst: t });
                    }
                    _ if e.is_none() => {}
                    Home::Temp(t) => {
                        self.value_into(e.as_ref().unwrap(), t);
                    }
                    Home::Slot(slot) => {
                        let to = ir::Place::slot(slot);
                        self.assign(to, e.as_ref().unwrap());
                    }
                }
                if self.f.locals[*i].pin.is_some() {
                    self.pinned.push(*i);
                }
            }
            StmtKind::Assign(place, op, e) => {
                let at = self.place(place);
                match (at, op) {
                    (At::Temp(t), None) => self.value_into(e, t),
                    (At::Temp(t), Some(op)) => {
                        let b = self.value(e);
                        self.binary(*op, &place.ty, ir::Value::Temp(t), b, Some(t));
                    }
                    (At::Memory(to), None) => self.assign(to, e),
                    (At::Memory(to), Some(op)) => {
                        let b = self.value(e);
                        let a = self.load(to, &place.ty, None);
                        let a = self.binary(*op, &place.ty, a, b, None);
                        self.emit(Op::Store { width: self.width(&place.ty), to, a });
                    }
                }
            }
            StmtKind::Expr(e) => {
                let ExprKind::Call(func, args) = &e.kind else { return };
                let args = self.args(args);
                self.emit(Op::Call { func: *func, args, dst: None });
            }
            StmtKind::If(cond, yes, no) => {
                let (then, otherwise, end) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(cond, then, if no.is_empty() { end } else { otherwise });
                self.start(then);
                self.block(yes);
                self.jump(end);
                if !no.is_empty() {
                    self.start(otherwise);
                    self.block(no);
                    self.jump(end);
                } else {
                    self.blocks[otherwise] = None;
                }
                self.start(end);
            }
            StmtKind::While(cond, body) => {
                let (start, test, end) = (self.new_block(), self.new_block(), self.new_block());
                self.jump(test);
                self.depth += 1;
                self.start(start);
                self.looped(body, test, end);
                self.jump(test);
                self.start(test);
                self.span = s.span;
                self.branch(cond, start, end);
                self.depth -= 1;
                self.start(end);
            }
            StmtKind::ForRange(i, from, to, body) => self.for_range(*i, from, to, body),
            StmtKind::ForEach(i, items, body) => self.for_each(*i, items, body),
            StmtKind::Break => self.jump(self.loops.last().unwrap().1),
            StmtKind::Continue => self.jump(self.loops.last().unwrap().0),
            StmtKind::Return(e) => {
                let v = e.as_ref().map(|e| (self.value(e), self.width(&e.ty)));
                self.finish(End::Return(v));
            }
            StmtKind::Asm(a) => {
                let mut locals: Vec<usize> = self.pinned.clone();
                for (_, name) in &self.p.asms[*a].names {
                    if let AsmName::Local(l) = name {
                        if !locals.contains(l) {
                            locals.push(*l);
                        }
                    }
                }
                let temps = locals.into_iter().filter_map(|l| match self.homes[l] {
                    Home::Temp(t) => Some((l, t)),
                    Home::Slot(_) => None,
                });
                let locals = temps.collect();
                self.emit(Op::Asm { block: *a, locals });
            }
            StmtKind::Block(b) => self.block(b),
        }
    }

    fn looped(&mut self, body: &[Stmt], next: usize, end: usize) {
        self.loops.push((next, end));
        self.block(body);
        self.loops.pop();
    }

    /// What counts a loop: its variable, unless something else could change that through its address.
    fn counter(&mut self, i: usize) -> (Temp, Option<ir::Place>) {
        match self.homes[i] {
            Home::Temp(t) => (t, None),
            Home::Slot(slot) => {
                let ty = &self.f.locals[i].ty;
                (self.temp(ty), Some(ir::Place::slot(slot)))
            }
        }
    }

    fn for_range(&mut self, i: usize, from: &Expr, to: &Expr, body: &[Stmt]) {
        let span = self.span;
        let ty = &from.ty;
        let (width, signed) = (self.width(ty), ty.is_signed());
        let (first, mut last) = (self.value(from), self.value(to));
        let known = if let (ir::Value::Const(a), ir::Value::Const(b)) = (first, last) { Some((a, b)) } else { None };
        if known.is_some_and(|(a, b)| a >= b) {
            return;
        }
        let end = self.new_block();
        let guarded = known.is_none();
        if let (true, ir::Value::Temp(_)) = (guarded, last) {
            // the loop may change the variable the bound came from
            let t = self.temp(ty);
            self.emit(Op::Copy { width, dst: t, a: last });
            last = ir::Value::Temp(t);
        }
        if guarded {
            let start = self.new_block();
            let cond = Cond { op: BinOp::Lt, width, signed, a: first, b: last };
            self.finish(End::Branch { cond, yes: start, no: end });
            self.start(start);
        }
        let (n, shown) = self.counter(i);
        // a counter that the loop doesn't look at counts down, which is cheaper to test
        let down = shown.is_none() && !self.out.temps[n.0 as usize].kept && !mentions(self.p, body, i);
        self.out.temps[n.0 as usize].counts = known.map(|(a, b)| if down { (b - a, 0) } else { (a, b) });
        if down {
            let turns = match known {
                Some((a, b)) => ir::Value::Const(b - a),
                None => self.binary(BinOp::Sub, ty, last, first, None),
            };
            self.emit(Op::Copy { width, dst: n, a: turns });
        } else {
            self.emit(Op::Copy { width, dst: n, a: first });
        }
        let (start, next) = (self.new_block(), self.new_block());
        self.jump(start);
        self.depth += 1;
        self.start(start);
        if let Some(to) = shown {
            self.emit(Op::Store { width, to, a: ir::Value::Temp(n) });
        }
        self.looped(body, next, end);
        self.span = span;
        self.jump(next);
        self.start(next);
        let step = if down { BinOp::Sub } else { BinOp::Add };
        let a = ir::Value::Temp(n);
        self.emit(Op::Bin { op: step, width, signed, dst: n, a, b: ir::Value::Const(1) });
        let b = if down { ir::Value::Const(0) } else { last };
        let cond = Cond { op: BinOp::Ne, width, signed: false, a, b };
        self.finish(End::Branch { cond, yes: start, no: end });
        self.depth -= 1;
        self.start(end);
    }

    fn for_each(&mut self, i: usize, items: &Place, body: &[Stmt]) {
        let span = self.span;
        let At::Memory(place) = self.place(items) else { return };
        let Ty::Array(item, _) = &items.ty else { return };
        let (size, len) = (self.p.size(item) as i64, self.p.size(&items.ty) as i64);
        let first = self.address(place, &self.f.locals[i].ty, None);
        let (n, shown) = self.counter(i);
        let width = self.out.temps[n.0 as usize].width;
        // a far pointer stays in its bank, so only its other half changes
        let far = matches!(self.f.locals[i].ty, Ty::Far(_));
        let counted = if far { Width::B2 } else { width };
        let last = match first {
            ir::Value::Addr(s, o) => ir::Value::Addr(s, o + len),
            ir::Value::Const(n) => ir::Value::Const(n + len),
            ir::Value::Temp(_) => {
                let t = self.out.new_temp(counted, true);
                let b = ir::Value::Const(len);
                self.emit(Op::Bin { op: BinOp::Add, width: counted, signed: false, dst: t, a: first, b });
                ir::Value::Temp(t)
            }
        };
        self.emit(Op::Copy { width, dst: n, a: first });
        let (start, next, end) = (self.new_block(), self.new_block(), self.new_block());
        self.jump(start);
        self.depth += 1;
        self.start(start);
        if let Some(to) = shown {
            self.emit(Op::Store { width, to, a: ir::Value::Temp(n) });
        }
        self.looped(body, next, end);
        self.span = span;
        self.jump(next);
        self.start(next);
        let a = ir::Value::Temp(n);
        if far {
            self.emit(Op::AddressOf { dst: n, place: ir::Place::at(a).plus(size) });
        } else {
            self.emit(Op::Bin { op: BinOp::Add, width, signed: false, dst: n, a, b: ir::Value::Const(size) });
        }
        let cond = Cond { op: BinOp::Ne, width: counted, signed: false, a, b: last };
        self.finish(End::Branch { cond, yes: start, no: end });
        self.depth -= 1;
        self.start(end);
    }

    // --- values ---------------------------------------------------------------------------------

    fn value_into(&mut self, e: &Expr, t: Temp) {
        let v = self.expr(e, Some(t));
        if v != ir::Value::Temp(t) {
            self.emit(Op::Copy { width: self.width(&e.ty), dst: t, a: v });
        }
    }

    fn value(&mut self, e: &Expr) -> ir::Value {
        self.expr(e, None)
    }

    /// Works out a number, in `into` if it has to be put somewhere.
    fn expr(&mut self, e: &Expr, into: Option<Temp>) -> ir::Value {
        match &e.kind {
            ExprKind::Num(n) => ir::Value::Const(*n),
            ExprKind::Address(s) => ir::Value::Addr(*s, 0),
            ExprKind::Load(place) => match self.place(place) {
                At::Temp(t) => ir::Value::Temp(t),
                At::Memory(from) => self.load(from, &e.ty, into),
            },
            ExprKind::AddrOf(place) => match self.place(place) {
                At::Memory(place) => self.address(place, &e.ty, into),
                At::Temp(_) => unreachable!("a register has no address"),
            },
            ExprKind::Unary(UnOp::Not, _) | ExprKind::Binary(BinOp::Both | BinOp::Either, ..) => {
                if let ExprKind::Unary(_, a) = &e.kind {
                    let a = self.value(a);
                    let dst = into.unwrap_or_else(|| self.temp(&Ty::Bool));
                    let b = ir::Value::Const(1);
                    self.emit(Op::Bin { op: BinOp::Xor, width: Width::B1, signed: false, dst, a, b });
                    return ir::Value::Temp(dst);
                }
                let dst = into.unwrap_or_else(|| self.temp(&Ty::Bool));
                let (yes, no, end) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(e, yes, no);
                for (b, n) in [(yes, 1), (no, 0)] {
                    self.start(b);
                    self.emit(Op::Copy { width: Width::B1, dst, a: ir::Value::Const(n) });
                    self.jump(end);
                }
                self.start(end);
                ir::Value::Temp(dst)
            }
            ExprKind::Unary(op, a) => {
                let a = self.value(a);
                let dst = into.unwrap_or_else(|| self.temp(&e.ty));
                let width = self.width(&e.ty);
                self.emit(if *op == UnOp::Neg { Op::Neg { width, dst, a } } else { Op::Not { width, dst, a } });
                ir::Value::Temp(dst)
            }
            ExprKind::Binary(op, a, b) => {
                let ty = a.ty.clone();
                let a = self.value(a);
                let b = self.value(b);
                self.binary(*op, &ty, a, b, into)
            }
            ExprKind::Convert(inner) => {
                let a = self.value(inner);
                let (from, to) = (self.width(&inner.ty), self.width(&e.ty));
                if to <= from {
                    let ir::Value::Temp(_) = a else {
                        // the low bytes of an address known when the program is assembled
                        let dst = self.temp(&inner.ty);
                        self.emit(Op::Copy { width: from, dst, a });
                        return ir::Value::Temp(dst);
                    };
                    return a;
                }
                let dst = into.unwrap_or_else(|| self.temp(&e.ty));
                self.emit(Op::Widen { from, to, signed: inner.ty.is_signed(), dst, a });
                ir::Value::Temp(dst)
            }
            ExprKind::Call(func, args) => {
                let args = self.args(args);
                let dst = into.unwrap_or_else(|| self.temp(&e.ty));
                self.emit(Op::Call { func: *func, args, dst: Some(dst) });
                ir::Value::Temp(dst)
            }
            ExprKind::List(_) => unreachable!("a list is assigned part by part"),
        }
    }

    fn args(&mut self, args: &[Expr]) -> Vec<(ir::Value, Width)> {
        args.iter().map(|a| (self.value(a), self.width(&a.ty))).collect()
    }

    fn binary(&mut self, op: BinOp, ty: &Ty, a: ir::Value, b: ir::Value, into: Option<Temp>) -> ir::Value {
        let result = if op.compares() { &Ty::Bool } else { ty };
        let dst = into.unwrap_or_else(|| self.temp(result));
        self.emit(Op::Bin { op, width: self.width(ty), signed: ty.is_signed(), dst, a, b });
        ir::Value::Temp(dst)
    }

    fn load(&mut self, from: ir::Place, ty: &Ty, into: Option<Temp>) -> ir::Value {
        let dst = into.unwrap_or_else(|| self.temp(ty));
        self.emit(Op::Load { width: self.width(ty), dst, from });
        ir::Value::Temp(dst)
    }

    /// The address of a place, as a pointer of type `ty`.
    fn address(&mut self, place: ir::Place, ty: &Ty, into: Option<Temp>) -> ir::Value {
        match (place.base, place.index, place.offset) {
            (Base::Symbol(s), None, n) => ir::Value::Addr(s, n),
            (Base::Fixed, None, n) => ir::Value::Const(n),
            (Base::Pointer(t), None, 0) => ir::Value::Temp(t),
            _ => {
                let dst = into.unwrap_or_else(|| self.temp(ty));
                self.emit(Op::AddressOf { dst, place });
                ir::Value::Temp(dst)
            }
        }
    }

    /// Goes to `yes` or `no`.
    fn branch(&mut self, e: &Expr, yes: usize, no: usize) {
        match &e.kind {
            ExprKind::Unary(UnOp::Not, a) => self.branch(a, no, yes),
            ExprKind::Binary(op @ (BinOp::Both | BinOp::Either), a, b) => {
                let second = self.new_block();
                if *op == BinOp::Both {
                    self.branch(a, second, no);
                } else {
                    self.branch(a, yes, second);
                }
                self.start(second);
                self.branch(b, yes, no);
            }
            ExprKind::Binary(op, a, b) if op.compares() => {
                let (width, signed) = (self.width(&a.ty), a.ty.is_signed());
                let a = self.value(a);
                let b = self.value(b);
                self.finish(End::Branch { cond: Cond { op: *op, width, signed, a, b }, yes, no });
            }
            _ => {
                let a = self.value(e);
                let cond = Cond { op: BinOp::Ne, width: Width::B1, signed: false, a, b: ir::Value::Const(0) };
                self.finish(End::Branch { cond, yes, no });
            }
        }
    }

    // --- places ---------------------------------------------------------------------------------

    fn place(&mut self, place: &Place) -> At {
        At::Memory(match &place.kind {
            PlaceKind::Local(i) => match self.homes[*i] {
                Home::Temp(t) => return At::Temp(t),
                Home::Slot(s) => ir::Place::slot(s),
            },
            PlaceKind::Var(i) => match self.p.vars[*i].at {
                // the 68000 reaches it by name as well
                Some(at) if self.p.target.cpu != Cpu::M68000 => ir::Place::at(ir::Value::Const(at)),
                _ => ir::Place::at(ir::Value::Addr(Symbol::Var(*i), 0)),
            },
            PlaceKind::Data(i) => ir::Place::at(ir::Value::Addr(Symbol::Data(*i), 0)),
            PlaceKind::Deref(p, _) => self.pointed(p),
            PlaceKind::Offset(p, i) => {
                let at = self.pointed(p);
                self.indexed(at, i, &place.ty, 1 << 32, None)
            }
            PlaceKind::Index(inner, i) => {
                let At::Memory(at) = self.place(inner) else { unreachable!("an array in a register") };
                let Ty::Array(_, n) = inner.ty else { unreachable!("only arrays have elements") };
                self.indexed(at, i, &place.ty, self.whole(inner), Some(n))
            }
            PlaceKind::Field(inner, i) => {
                let At::Memory(at) = self.place(inner) else { unreachable!("a struct in a register") };
                let Ty::Struct(s) = inner.ty else { unreachable!("only structs have fields") };
                at.plus(self.p.structs[s].fields[*i].offset as i64)
            }
        })
    }

    /// What a pointer points to.
    fn pointed(&mut self, p: &Expr) -> ir::Place {
        match self.value(p) {
            // without what is above its width, which would be a bank
            ir::Value::Const(n) => ir::Place::at(ir::Value::Const(fold::wrap(n, self.p.size(&p.ty), false))),
            v => ir::Place::at(v),
        }
    }

    /// The size of what an array is part of, which holds every index into it.
    fn whole(&self, place: &Place) -> i64 {
        match &place.kind {
            PlaceKind::Index(inner, _) | PlaceKind::Field(inner, _) => self.whole(inner),
            PlaceKind::Offset(..) => 1 << 32,
            _ => self.p.size(&place.ty) as i64,
        }
    }

    /// Adds an index in elements of type `item`, one of `count` if that is known, inside something of
    /// `whole` bytes.
    fn indexed(&mut self, at: ir::Place, i: &Expr, item: &Ty, whole: i64, count: Option<u32>) -> ir::Place {
        let size = self.p.size(item) as i64;
        let from = self.width(&i.ty);
        let i = match self.value(i) {
            ir::Value::Const(n) => return at.plus(n * size),
            v => v,
        };
        // the narrowest width that holds the offset of every element
        let most = (1i64 << from.bits()) - 1;
        let last = count.map_or(most, |n| (n as i64 - 1).min(most)) * size;
        let last = if at.index.is_some() { whole - 1 } else { last };
        let width = match self.p.target.cpu {
            Cpu::Mos6502 | Cpu::Sm83 if last > 0xFF => Width::B2,
            Cpu::Mos6502 | Cpu::Sm83 => Width::B1,
            Cpu::M68000 if last > 0x7FFF => Width::B4,
            Cpu::M68000 => Width::B2,
            Cpu::Mips => Width::B4,
            Cpu::W65816 => Width::B2,
        };
        let i = self.widened(i, from, width);
        let mut index = self.out.new_temp(width, false);
        self.emit(Op::Bin { op: BinOp::Mul, width, signed: false, dst: index, a: i, b: ir::Value::Const(size) });
        if let Some((outer, w)) = at.index {
            let outer = self.widened(ir::Value::Temp(outer), w, width);
            let sum = self.out.new_temp(width, false);
            let b = ir::Value::Temp(index);
            self.emit(Op::Bin { op: BinOp::Add, width, signed: false, dst: sum, a: outer, b });
            index = sum;
        }
        ir::Place { index: Some((index, width)), most: last, ..at }
    }

    fn widened(&mut self, a: ir::Value, from: Width, to: Width) -> ir::Value {
        if to <= from {
            return a;
        }
        let dst = self.out.new_temp(to, false);
        self.emit(Op::Widen { from, to, signed: false, dst, a });
        ir::Value::Temp(dst)
    }

    // --- arrays and structs ---------------------------------------------------------------------

    /// Assigns anything to memory.
    fn assign(&mut self, to: ir::Place, e: &Expr) {
        if e.ty.is_scalar() {
            let a = self.value(e);
            self.emit(Op::Store { width: self.width(&e.ty), to, a });
            return;
        }
        if let ExprKind::Load(from) = &e.kind {
            let At::Memory(from) = self.place(from) else { unreachable!("an array in a register") };
            self.copy(to, from, &e.ty);
            return;
        }
        let mut parts = Vec::new();
        self.parts(e, 0, &mut parts);
        parts.sort_by_key(|p| p.offset);
        for p in parts {
            let a = match p.from {
                Ok(v) => v,
                Err(from) => {
                    let dst = self.out.new_temp(p.width, false);
                    self.emit(Op::Load { width: p.width, dst, from });
                    ir::Value::Temp(dst)
                }
            };
            self.emit(Op::Store { width: p.width, to: to.plus(p.offset), a });
        }
    }

    fn copy(&mut self, to: ir::Place, from: ir::Place, ty: &Ty) {
        let len = self.p.size(ty);
        let align = self.p.align(ty).max(self.aligned(&to).min(self.aligned(&from)));
        self.emit(Op::CopyMemory { to, from, len, align });
    }

    /// The most, up to what the CPU asks for, that a place is known to be a multiple of. Every variable,
    /// constant and local starts at a multiple of that.
    fn aligned(&self, p: &ir::Place) -> u32 {
        let at = match p.base {
            Base::Symbol(Symbol::Var(v)) => self.p.vars[v].at.unwrap_or(0),
            Base::Symbol(Symbol::Data(d)) => self.p.data[d].at.unwrap_or(0),
            Base::Symbol(Symbol::Func(_)) | Base::Pointer(_) => return 1,
            Base::Fixed | Base::Slot(_) => 0,
        };
        let most = self.p.target.cpu.align();
        if p.index.is_some() {
            return 1;
        }
        1 << (at + p.offset).trailing_zeros().min(most.trailing_zeros())
    }

    /// Works out the parts of an array or struct value, in the order written.
    fn parts(&mut self, e: &Expr, offset: i64, out: &mut Vec<Part>) {
        match &e.kind {
            ExprKind::List(items) => {
                for (i, item) in items {
                    let at = match &e.ty {
                        Ty::Struct(s) => self.p.structs[*s].fields[*i as usize].offset,
                        _ => i * self.p.size(&item.ty),
                    };
                    self.parts(item, offset + at as i64, out);
                }
            }
            ExprKind::Load(from) if !e.ty.is_scalar() => {
                // read now, as the assignment may change it
                let At::Memory(from) = self.place(from) else { unreachable!("an array in a register") };
                self.out.slots.push(ir::Slot { local: None, size: self.p.size(&e.ty), seen: false });
                let slot = ir::Place::slot(self.out.slots.len() - 1);
                self.copy(slot, from, &e.ty);
                self.spread(&e.ty, slot, offset, out);
            }
            _ => {
                let v = self.value(e);
                out.push(Part { offset, width: self.width(&e.ty), from: Ok(v) });
            }
        }
    }

    fn spread(&self, ty: &Ty, from: ir::Place, offset: i64, out: &mut Vec<Part>) {
        match ty {
            Ty::Array(item, n) => {
                let size = self.p.size(item) as i64;
                (0..*n as i64).for_each(|i| self.spread(item, from.plus(i * size), offset + i * size, out));
            }
            Ty::Struct(s) => {
                for f in &self.p.structs[*s].fields {
                    self.spread(&f.ty, from.plus(f.offset as i64), offset + f.offset as i64, out);
                }
            }
            _ => out.push(Part { offset, width: self.width(ty), from: Err(from) }),
        }
    }
}
