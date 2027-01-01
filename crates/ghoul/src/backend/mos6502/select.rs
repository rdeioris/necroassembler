//! Chooses instructions for three-address code. It loads and stores freely, as `passes` drops what turns
//! out to be there already.

use super::ins::{self, *};
use crate::ast::BinOp;
use crate::backend::accumulator::prepare::{own, plan, Prepared};
use crate::hir::Program;
use crate::ir::{self, Cond, Op, Place, Temp, Value, Width};
use necroassembler::Span;

/// Where a value passed to a function arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrives {
    Reg(Reg),
    /// In the parameter's own place, with its bytes.
    Home(Home, u32),
}

pub struct Signature {
    pub params: Vec<Arrives>,
    /// The registers with the result, the low byte's first; none for one of 32 bits.
    pub ret: Vec<Reg>,
    /// The bytes of the result.
    pub bytes: u32,
}

/// The first value of one byte goes in A and the second in X, and the others where the function keeps
/// them. Pinned ones go where they say, and leave the rest what is free. A result is in A, with its high
/// byte in X, or in memory if it has 32 bits.
pub fn signature(p: &Program, func: usize, prepared: &Prepared) -> Signature {
    let f = &p.funcs[func];
    let params = &f.locals[..f.params];
    let pins: Vec<Reg> = params.iter().filter_map(|l| l.pin.as_deref()).map(Reg::parse).collect();
    let mut free = [Reg::A, Reg::X].into_iter().filter(|r| !pins.contains(r));
    let params = params
        .iter()
        .zip(&prepared.f.params)
        .map(|(l, t)| {
            let size = p.size(&l.ty);
            let next = match &l.pin {
                Some(pin) => Some(Reg::parse(pin)),
                None if size == 1 => free.next(),
                None => None,
            };
            next.map_or(Arrives::Home(Home::Temp(func, t.0), size), Arrives::Reg)
        })
        .collect();
    let bytes = f.ret.as_ref().map_or(0, |ty| p.size(ty));
    let ret = match (bytes, &f.ret_pin) {
        (1, Some(pin)) => vec![Reg::parse(pin)],
        (1, None) => vec![Reg::A],
        (2, _) => vec![Reg::A, Reg::X],
        _ => Vec::new(),
    };
    Signature { params, ret, bytes }
}

/// What selecting needs to know of the rest of the program.
pub struct Context<'a> {
    pub p: &'a Program,
    pub prepared: &'a [Option<Prepared>],
    /// The registers each function changes, for those already done.
    pub changes: &'a [u8],
    /// The interrupt level each function runs at.
    pub levels: &'a [u8],
}

/// A place whose address is worked out as far as registers other than X and Y go.
#[derive(Clone, Copy, Debug)]
enum Ready {
    Direct(Base, i64),
    /// With an index of one byte.
    Indexed(Base, i64, Temp),
    /// Through a pointer, at an offset.
    Through(Temp, i64),
    /// Through a pointer, with an index of one byte and at most one more.
    ThroughIndexed(Temp, Temp),
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Read,
    Write,
    /// Reads and writes with one instruction.
    Change,
}

#[derive(Clone, Copy)]
enum Out {
    Temp(Temp),
    Place(Ready),
}

/// What a pointer was made of: the base, the index, and the offset.
type Made = (ir::Base, Option<(Temp, Width)>, i64);

struct Select<'a> {
    cx: &'a Context<'a>,
    pre: &'a Prepared,
    func: usize,
    pins: Vec<Option<Reg>>,
    /// The widths of the temporaries, with those made here.
    widths: Vec<Width>,
    blocks: Vec<(usize, Block)>,
    labels: usize,
    now: usize,
    ins: Vec<Ins>,
    span: Span,
    depth: u32,
    id: u32,
    /// The registers of pinned locals that this operation uses or that hold a value after it.
    busy: u8,
    /// What X and Y were last loaded with.
    index: [Option<Temp>; 2],
    /// The byte last stored from A.
    in_a: Option<Temp>,
    /// Pointers that hold in this block.
    pointers: Vec<(Made, Temp)>,
    /// Pinned locals that the next instruction uses.
    pending: Vec<Temp>,
    /// Folded reads of this operation, and copies of pinned locals.
    readies: Vec<(Temp, Ready)>,
    copies: Vec<(Temp, Temp)>,
}

/// `pins` are the registers given to temporaries, those of pinned locals included.
pub fn select(cx: &Context, func: usize, pins: Vec<Option<Reg>>) -> Code {
    let pre = cx.prepared[func].as_ref().expect("a function that is used");
    let f = &pre.f;
    let mut s = Select {
        cx,
        pre,
        func,
        pins,
        widths: f.temps.iter().map(|t| t.width).collect(),
        blocks: Vec::new(),
        labels: f.blocks.len(),
        now: 0,
        ins: Vec::new(),
        span: cx.p.funcs[func].span,
        depth: 0,
        id: 0,
        busy: 0,
        index: [None; 2],
        in_a: None,
        pointers: Vec::new(),
        pending: Vec::new(),
        readies: Vec::new(),
        copies: Vec::new(),
    };
    let after = pre.needed_after();
    for (i, b) in f.blocks.iter().enumerate() {
        s.depth = b.depth;
        s.pointers.clear();
        if i == 0 {
            // loops may come back to the first block, but not to what comes before it
            let l = s.label();
            s.start(l);
            s.params();
            s.finish(End::Jump(0));
        }
        s.start(i);
        // the registers in use after each operation
        let mut live = after[i].clone();
        let of = |s: &Select, live: &crate::opt::Set| live.iter().filter_map(|t| s.pins[t]).fold(0, |m, r| m | r.bit());
        let end_after = of(&s, &live);
        pre.end_uses(&b.end).iter().for_each(|t| live.add(t.0 as usize));
        let at_end = of(&s, &live) | end_after;
        let mut busy = Vec::new();
        for ins in b.ins.iter().rev() {
            let after = of(&s, &live);
            pre.step_back(&mut live, &ins.op);
            busy.push(after | of(&s, &live));
        }
        for ins in &b.ins {
            s.span = ins.span;
            s.busy = busy.pop().expect("one for each");
            s.op(&ins.op);
            for t in pre.defs(&ins.op) {
                s.index.iter_mut().filter(|x| **x == Some(t)).for_each(|x| *x = None);
                s.pointers
                    .retain(|((base, index, _), _)| *base != ir::Base::Pointer(t) && index.is_none_or(|i| i.0 != t));
            }
        }
        s.span = b.end_span;
        s.busy = at_end;
        s.end(&b.end);
    }
    s.done()
}

/// The high bit of a byte, spread over all of it.
const SIGN: [(Word, Arg); 4] = [
    (Word::Asl, Arg::None),
    (Word::Load(Reg::A), Arg::Imm(Imm::Num(0))),
    (Word::Adc, Arg::Imm(Imm::Num(0xFF))),
    (Word::Eor, Arg::Imm(Imm::Num(0xFF))),
];

fn byte(n: i64, k: u32) -> u8 {
    (n >> (8 * k)) as u8
}

impl Select<'_> {
    // --- blocks ---------------------------------------------------------------------------------

    fn label(&mut self) -> usize {
        self.labels += 1;
        self.labels - 1
    }

    fn start(&mut self, label: usize) {
        self.now = label;
        self.index = [None; 2];
        self.in_a = None;
    }

    fn finish(&mut self, end: End) {
        let ins = std::mem::take(&mut self.ins);
        self.blocks.push((self.now, Block { ins, end, end_span: self.span, depth: self.depth }));
    }

    /// Goes to `to` if the condition holds, or else on.
    fn skip(&mut self, cc: Cc, to: usize) {
        let next = self.label();
        self.finish(End::Branch { cc, yes: to, no: next });
        self.start(next);
    }

    /// Goes on at a label, which other code leads to as well.
    fn meet(&mut self, label: usize) {
        self.finish(End::Jump(label));
        self.start(label);
    }

    fn done(self) -> Code {
        let mut number = vec![usize::MAX; self.labels];
        self.blocks.iter().enumerate().for_each(|(i, b)| number[b.0] = i);
        let mut blocks: Vec<Block> = self.blocks.into_iter().map(|b| b.1).collect();
        for b in &mut blocks {
            match &mut b.end {
                End::Jump(to) => *to = number[*to],
                End::Branch { yes, no, .. } => (*yes, *no) = (number[*yes], number[*no]),
                End::Return => {}
            }
        }
        let sig = signature(self.cx.p, self.func, self.pre);
        let gives = sig.ret.iter().fold(0, |m, r| m | r.bit());
        let result = if sig.bytes == 4 { 4 } else { 0 };
        Code { func: self.func, blocks, gives, result }
    }

    // --- instructions ---------------------------------------------------------------------------

    fn put(&mut self, word: Word, arg: Arg) {
        let pins = std::mem::take(&mut self.pending).into_iter().map(|t| (t, false)).collect();
        self.id += 1;
        self.ins.push(Ins { word, arg, span: self.span, keep: false, pins, id: self.id });
    }

    fn put_all(&mut self, list: &[(Word, Arg)]) {
        list.iter().for_each(|(w, a)| self.put(w.clone(), *a));
    }

    fn plain(&mut self, word: Word) {
        self.put(word, Arg::None);
    }

    fn keep_last(&mut self) {
        self.ins.last_mut().expect("just put").keep = true;
    }

    /// The register of a pinned local has its new value.
    fn gives(&mut self, t: Temp) {
        let r = self.pins[t.0 as usize].expect("a pinned local");
        if self.ins.last().is_none_or(|i| i.writes() & r.bit() == 0) {
            self.plain(Word::Mark);
        }
        self.ins.last_mut().unwrap().pins.push((t, true));
    }

    fn scratch(&mut self, width: Width) -> Temp {
        self.widths.push(width);
        self.pins.push(None);
        Temp(self.widths.len() as u32 - 1)
    }

    fn home(&self, t: Temp, k: u32) -> Arg {
        Arg::home(Home::Temp(self.func, t.0), k)
    }

    fn pin(&self, t: Temp) -> Option<Reg> {
        self.pins[t.0 as usize]
    }

    fn folded(&self, t: Temp) -> Option<Place> {
        self.pre.folded.get(t.0 as usize).copied().flatten()
    }

    fn is_free(&self, r: Reg) -> bool {
        self.busy & r.bit() == 0
    }

    fn load_index(&mut self, r: Reg, t: Temp) {
        let from = self.home(t, 0);
        self.put(Word::Load(r), from);
        self.index[r as usize - 1] = Some(t);
    }

    fn lost(&mut self, r: Reg) {
        match r {
            Reg::A => self.in_a = None,
            _ => self.index[r as usize - 1] = None,
        }
    }

    // --- places ---------------------------------------------------------------------------------

    fn base(&self, b: ir::Base) -> Base {
        match b {
            ir::Base::Symbol(s) => Base::Symbol(s),
            ir::Base::Fixed => Base::Fixed,
            ir::Base::Slot(s) => Base::Home(Home::Slot(self.func, s)),
            ir::Base::Pointer(_) => unreachable!("a pointer is not a base"),
        }
    }

    /// One byte of the address of `base` plus an offset.
    fn address(&self, b: ir::Base, offset: i64, k: u32) -> Imm {
        let a = match b {
            ir::Base::Symbol(s) => Address::Symbol(s.into(), offset),
            ir::Base::Slot(s) => Address::Home(Home::Slot(self.func, s), offset),
            _ => return Imm::Num(byte(offset, k)),
        };
        match k {
            0 => Imm::Low(a),
            1 => Imm::High(a),
            _ => Imm::Num(0),
        }
    }

    /// Works out an address in `dst`.
    fn point(&mut self, dst: Temp, (base, index, offset): Made) {
        let rest = match (base, index) {
            (ir::Base::Pointer(p), None) => {
                self.add_to(dst, |s, k| s.home(p, k), Value::Const(offset));
                0
            }
            (ir::Base::Pointer(p), Some((i, w))) => {
                let i = self.unpinned(i);
                self.add_index(dst, |s, k| s.home(p, k), i, w);
                offset
            }
            (base, Some((i, w))) => {
                let i = self.unpinned(i);
                self.add_index(dst, |s, k| Arg::Imm(s.address(base, offset, k)), i, w);
                0
            }
            (base, None) => {
                for k in 0..2 {
                    let from = Arg::Imm(self.address(base, offset, k));
                    self.put(Word::Load(Reg::A), from);
                    let to = self.home(dst, k);
                    self.put(Word::Store(Reg::A), to);
                }
                0
            }
        };
        if rest != 0 {
            self.add_to(dst, |s, k| s.home(dst, k), Value::Const(rest));
        }
        self.in_a = None;
    }

    fn add_to(&mut self, dst: Temp, from: impl Fn(&Self, u32) -> Arg, n: Value) {
        let Value::Const(n) = n else { unreachable!() };
        let mut carry = false;
        for k in 0..2 {
            let a = from(self, k);
            self.put(Word::Load(Reg::A), a);
            if carry || byte(n, k) != 0 {
                if !carry {
                    self.plain(Word::Clc);
                }
                self.put(Word::Adc, Arg::num(byte(n, k)));
                carry = true;
            }
            let to = self.home(dst, k);
            self.put(Word::Store(Reg::A), to);
        }
    }

    fn add_index(&mut self, dst: Temp, from: impl Fn(&Self, u32) -> Arg, i: Temp, w: Width) {
        for k in 0..2 {
            let a = from(self, k);
            self.put(Word::Load(Reg::A), a);
            if k == 0 {
                self.plain(Word::Clc);
            }
            let by = if k < w.bytes() { self.home(i, k) } else { Arg::num(0) };
            self.put(Word::Adc, by);
            let to = self.home(dst, k);
            self.put(Word::Store(Reg::A), to);
        }
    }

    /// A temporary with the same value that is in memory.
    fn unpinned(&mut self, t: Temp) -> Temp {
        let Some(r) = self.pin(t) else { return t };
        if let Some(c) = self.copies.iter().find(|c| c.0 == t) {
            return c.1;
        }
        let copy = self.scratch(Width::B1);
        self.pending.push(t);
        let to = self.home(copy, 0);
        self.put(Word::Store(r), to);
        self.copies.push((t, copy));
        copy
    }

    /// Works out what it takes to reach `bytes` bytes of a place. It may change A.
    fn ready(&mut self, place: &Place, bytes: u32) -> Ready {
        let most = |p: &Place| p.offset + p.most + bytes as i64 - 1;
        match (place.base, place.index) {
            (ir::Base::Pointer(p), None) => {
                if place.offset >= 0 && most(place) < 256 {
                    return Ready::Through(p, place.offset);
                }
                let q = self.pointer((place.base, None, place.offset));
                Ready::Through(q, 0)
            }
            (base, None) => Ready::Direct(self.base(base), place.offset),
            (ir::Base::Pointer(p), Some((i, Width::B1)))
                if place.offset == 0 && bytes <= 2 && most(place) < 256 && self.pin(i) != Some(Reg::A) =>
            {
                Ready::ThroughIndexed(p, i)
            }
            (ir::Base::Pointer(_), Some(_)) => self.through(place, bytes),
            (base, Some((i, Width::B1))) => {
                let i = if self.pin(i) == Some(Reg::A) { self.unpinned(i) } else { i };
                Ready::Indexed(self.base(base), place.offset, i)
            }
            _ => self.through(place, bytes),
        }
    }

    fn through(&mut self, place: &Place, bytes: u32) -> Ready {
        // the offset stays out of the pointer, so that other fields can use it too
        if (0..=256 - bytes as i64).contains(&place.offset) {
            let q = self.pointer((place.base, place.index, 0));
            return Ready::Through(q, place.offset);
        }
        let q = self.pointer((place.base, place.index, place.offset));
        Ready::Through(q, 0)
    }

    fn pointer(&mut self, made: Made) -> Temp {
        if let Some(p) = self.pointers.iter().find(|p| p.0 == made) {
            return p.1;
        }
        let q = self.scratch(Width::B2);
        self.point(q, made);
        self.pointers.push((made, q));
        q
    }

    /// The register for an index, with it loaded.
    fn indexed(&mut self, t: Temp, way: Way) -> Reg {
        if let Some(r) = self.pin(t) {
            if r == Reg::X || r == Reg::Y && way != Way::Change {
                self.pending.push(t);
                return r;
            }
            let copy = self.unpinned(t);
            self.load_index(Reg::X, copy);
            return Reg::X;
        }
        if way != Way::Change {
            if self.index[1] == Some(t) && self.is_free(Reg::Y) {
                return Reg::Y;
            }
            let other = self.index[0].is_some_and(|x| x != t) && self.index[1].is_none();
            if self.is_free(Reg::Y) && (other || !self.is_free(Reg::X)) {
                self.load_index(Reg::Y, t);
                return Reg::Y;
            }
        }
        self.load_index(Reg::X, t);
        Reg::X
    }

    /// The operand for one byte of a place, with X or Y set for it. It leaves A and the carry alone.
    fn at(&mut self, r: Ready, k: u32, bytes: u32, way: Way) -> Arg {
        match r {
            Ready::Direct(base, offset) => Arg::Mem(Mem { base, offset: offset + k as i64, index: None }),
            Ready::Indexed(base, offset, i) => {
                let index = Some(self.indexed(i, way));
                Arg::Mem(Mem { base, offset: offset + k as i64, index })
            }
            Ready::Through(p, offset) => {
                let y = offset + k as i64;
                let p = Home::Temp(self.func, p.0);
                // `STA (p),Y` reads the address before it writes, which a hardware register can feel
                if y == 0 && (way == Way::Write && bytes == 1 || !self.is_free(Reg::Y) && self.is_free(Reg::X)) {
                    self.put(Word::Load(Reg::X), Arg::num(0));
                    self.lost(Reg::X);
                    return Arg::IndirectX(p);
                }
                self.put(Word::Load(Reg::Y), Arg::num(y as u8));
                self.lost(Reg::Y);
                Arg::Indirect(p)
            }
            Ready::ThroughIndexed(p, i) => {
                if k == 0 && self.pin(i) == Some(Reg::Y) {
                    self.pending.push(i);
                } else {
                    let i = self.unpinned(i);
                    self.load_index(Reg::Y, i);
                    if k > 0 {
                        self.plain(Word::Up(Reg::Y));
                        self.lost(Reg::Y);
                    }
                }
                Arg::Indirect(Home::Temp(self.func, p.0))
            }
        }
    }

    // --- values ---------------------------------------------------------------------------------

    /// Gets the values of an operation ready to be read, with the addresses of those in memory.
    fn operands(&mut self, values: &[(Value, u32)]) {
        self.readies.clear();
        self.copies.clear();
        for (v, bytes) in values {
            let (v, bytes) = match self.narrow(*v) {
                Some((v, w)) => (v, w.bytes()),
                None => (*v, *bytes),
            };
            if let Some((t, place)) = v.temp().and_then(|t| Some((t, self.folded(t)?))) {
                let r = self.ready(&place, bytes);
                self.readies.push((t, r));
            }
        }
    }

    fn out(&mut self, dst: Temp, bytes: u32) -> Out {
        match self.pre.sunk.get(dst.0 as usize).copied().flatten() {
            Some(place) => Out::Place(self.ready(&place, bytes)),
            None => Out::Temp(dst),
        }
    }

    fn narrow(&self, v: Value) -> Option<(Value, Width)> {
        v.temp().and_then(|t| self.pre.narrow.get(t.0 as usize).copied().flatten())
    }

    /// The value that a byte comes from: above one that got zeros there it is 0.
    fn part(&self, v: Value, k: u32, bytes: u32) -> (Value, u32) {
        match self.narrow(v) {
            Some((_, w)) if k >= w.bytes() => (Value::Const(0), bytes),
            Some((v, w)) => (v, w.bytes()),
            None => (v, bytes),
        }
    }

    /// One byte of a value as an operand; a pinned local's comes from a copy.
    fn arg(&mut self, v: Value, k: u32, bytes: u32) -> (Arg, bool) {
        let (v, bytes) = self.part(v, k, bytes);
        match v {
            Value::Const(n) => (Arg::num(byte(n, k)), false),
            Value::Addr(s, n) => (Arg::Imm(self.address(ir::Base::Symbol(s), n, k)), false),
            Value::Temp(t) => match self.folded(t) {
                Some(place) => {
                    let r = self.readies.iter().find(|r| r.0 == t).expect("it was made ready").1;
                    (self.at(r, k, bytes, Way::Read), self.pre.seen(&place))
                }
                None => {
                    let t = self.unpinned(t);
                    (self.home(t, k), false)
                }
            },
        }
    }

    fn apply(&mut self, word: Word, v: Value, k: u32, bytes: u32) {
        let (arg, seen) = self.arg(v, k, bytes);
        self.put(word, arg);
        if seen {
            self.keep_last();
        }
    }

    /// Puts one byte of a value in a register. The register's own pinned local stays where it is.
    fn load(&mut self, r: Reg, v: Value, k: u32, bytes: u32) {
        let (v, bytes) = self.part(v, k, bytes);
        if let Some((t, from)) = v.temp().and_then(|t| Some((t, self.pin(t)?))) {
            if from == r {
                self.pending.push(t);
                return;
            }
            if from == Reg::A || r == Reg::A {
                self.pending.push(t);
                self.plain(Word::Move(from, r));
                self.lost(r);
                return;
            }
        }
        let (arg, seen) = self.arg(v, k, bytes);
        if passes_load(r, arg) {
            self.put(Word::Load(r), arg);
            if seen {
                self.keep_last();
            }
        } else {
            self.put(Word::Load(Reg::A), arg);
            if seen {
                self.keep_last();
            }
            self.plain(Word::Move(Reg::A, r));
            self.lost(Reg::A);
        }
        self.lost(r);
    }

    fn lda(&mut self, v: Value, k: u32, bytes: u32) {
        self.load(Reg::A, v, k, bytes);
    }

    /// Stores A as one byte of a result.
    fn sta(&mut self, out: Out, k: u32, bytes: u32) {
        match out {
            Out::Temp(t) => match self.pin(t) {
                Some(Reg::A) => self.gives(t),
                Some(r) => {
                    self.plain(Word::Move(Reg::A, r));
                    self.gives(t);
                    self.lost(r);
                }
                None => {
                    let to = self.home(t, k);
                    self.put(Word::Store(Reg::A), to);
                    self.in_a = (bytes == 1).then_some(t);
                }
            },
            Out::Place(r) => {
                let to = self.at(r, k, bytes, Way::Write);
                self.put(Word::Store(Reg::A), to);
            }
        }
    }

    /// Copies one byte of a value to a result.
    fn mov(&mut self, out: Out, v: Value, k: u32, bytes: u32) {
        if let Out::Temp(t) = out {
            if let Some(r) = self.pin(t) {
                self.load(r, v, k, bytes);
                if self.pending.contains(&t) {
                    self.pending.clear();
                    return;
                }
                return self.gives(t);
            }
        }
        let from = v.temp().and_then(|t| self.pin(t));
        let plain = match out {
            Out::Temp(t) => Some(self.home(t, k)),
            Out::Place(Ready::Direct(base, offset)) => {
                Some(Arg::Mem(Mem { base, offset: offset + k as i64, index: None }))
            }
            _ => None,
        };
        // a register that holds it, or one that is free when A is not
        let through = match (plain, from) {
            (Some(_), Some(r)) => r,
            (Some(_), None) if !self.is_free(Reg::A) => {
                [Reg::X, Reg::Y].into_iter().find(|r| self.is_free(*r)).unwrap_or(Reg::A)
            }
            _ => Reg::A,
        };
        self.load(through, v, k, bytes);
        match plain {
            Some(to) if through != Reg::A => self.put(Word::Store(through), to),
            _ => self.sta(out, k, bytes),
        }
    }

    // --- the start and the end ------------------------------------------------------------------

    fn params(&mut self) {
        let sig = signature(self.cx.p, self.func, self.pre);
        let params = self.pre.f.params.clone();
        for (t, a) in params.iter().zip(&sig.params) {
            match a {
                Arrives::Reg(r) if self.pin(*t) == Some(*r) => {
                    self.plain(Word::Mark);
                    self.ins.last_mut().unwrap().pins.push((*t, true));
                }
                Arrives::Reg(r) => {
                    let to = self.home(*t, 0);
                    self.put(Word::Store(*r), to);
                }
                Arrives::Home(..) => {}
            }
        }
        for (t, a) in params.iter().zip(&sig.params) {
            if let Some(r) = self.pin(*t).filter(|r| *a != Arrives::Reg(*r)) {
                let from = self.home(*t, 0);
                self.put(Word::Load(r), from);
                self.gives(*t);
            }
        }
    }

    fn end(&mut self, end: &ir::End) {
        match end {
            ir::End::Jump(to) => self.finish(End::Jump(*to)),
            ir::End::Branch { cond: c, yes, no } => {
                let bytes = c.width.bytes();
                self.operands(&[(c.a, bytes), (c.b, bytes)]);
                self.test(c, *yes, *no);
            }
            ir::End::Return(v) => {
                if let Some((v, w)) = v {
                    let bytes = w.bytes();
                    self.operands(&[(*v, bytes)]);
                    let ret = signature(self.cx.p, self.func, self.pre).ret;
                    if bytes == 4 {
                        for k in 0..4 {
                            self.lda(*v, k, bytes);
                            self.put(Word::Store(Reg::A), Arg::home(Home::Result(self.func), k));
                        }
                    }
                    for (k, r) in ret.into_iter().enumerate() {
                        self.load(r, *v, k as u32, bytes);
                    }
                    if !self.pending.is_empty() {
                        self.plain(Word::Mark);
                    }
                }
                self.finish(End::Return);
            }
        }
    }

    // --- comparisons ----------------------------------------------------------------------------

    /// Ends the block, going to `yes` if the comparison holds and to `no` if not.
    fn test(&mut self, c: &Cond, yes: usize, no: usize) {
        let bytes = c.width.bytes();
        let plan = plan(c.op, c.width, c.signed, c.b);
        let (mut a, mut b) = if plan.swap { (c.b, c.a) } else { (c.a, c.b) };
        if let Some(n) = plan.number {
            b = Value::Const(n);
        }
        // the sides go where they can be compared directly
        if matches!(plan.op, BinOp::Eq | BinOp::Ne) && self.is_pinned(b) && !self.is_pinned(a) {
            (a, b) = (b, a);
        }
        let (yes, no) = if matches!(plan.op, BinOp::Ne | BinOp::Ge) { (no, yes) } else { (yes, no) };
        // from here on it is `==` or `<`
        if matches!(plan.op, BinOp::Eq | BinOp::Ne) {
            return self.equal(a, b, bytes, yes, no);
        }
        self.less(a, b, bytes, c.signed, yes, no);
    }

    fn is_pinned(&self, v: Value) -> bool {
        v.temp().is_some_and(|t| self.pin(t).is_some())
    }

    /// Compares one byte.
    fn compare(&mut self, a: Value, b: Value, k: u32, bytes: u32) {
        let pin = a.temp().and_then(|t| Some((t, self.pin(t)?)));
        match pin {
            Some((t, r)) if r != Reg::A => {
                let (arg, seen) = self.arg(b, k, bytes);
                self.pending.push(t);
                if matches!(arg, Arg::Imm(_) | Arg::Mem(Mem { index: None, .. })) {
                    self.put(Word::Compare(r), arg);
                } else {
                    self.plain(Word::Move(r, Reg::A));
                    self.put(Word::Compare(Reg::A), arg);
                }
                if seen {
                    self.keep_last();
                }
            }
            _ => {
                // a copy of a pinned `b` comes before A is loaded
                self.unfold_pin(b);
                self.lda(a, k, bytes);
                self.apply(Word::Compare(Reg::A), b, k, bytes);
            }
        }
    }

    fn equal(&mut self, a: Value, b: Value, bytes: u32, yes: usize, no: usize) {
        if b == Value::Const(0) && bytes > 1 {
            self.lda(a, 0, bytes);
            (1..bytes).for_each(|k| self.apply(Word::Ora, a, k, bytes));
            return self.finish(End::Branch { cc: Cc::Eq, yes, no });
        }
        for k in 0..bytes {
            self.compare(a, b, k, bytes);
            if k + 1 < bytes {
                self.skip(Cc::Ne, no);
            }
        }
        self.finish(End::Branch { cc: Cc::Eq, yes, no });
    }

    /// Leaves the carry clear if `a < b`, for unsigned numbers and for signed ones against a constant.
    fn borrow(&mut self, a: Value, b: Value, bytes: u32, signed: bool) {
        for k in 0..bytes {
            let word = if k == 0 { Word::Compare(Reg::A) } else { Word::Sbc };
            match b {
                Value::Const(n) if signed && k + 1 == bytes => {
                    // with the sign the other way round, signed numbers are in the order of unsigned ones
                    self.lda(a, k, bytes);
                    self.put(Word::Eor, Arg::num(0x80));
                    self.put(word, Arg::num(byte(n, k) ^ 0x80));
                }
                _ if k == 0 => self.compare(a, b, k, bytes),
                _ => {
                    self.lda(a, k, bytes);
                    self.apply(word, b, k, bytes);
                }
            }
        }
        self.in_a = None;
    }

    fn less(&mut self, a: Value, b: Value, bytes: u32, signed: bool, yes: usize, no: usize) {
        if signed && b == Value::Const(0) {
            self.lda(a, bytes - 1, bytes);
            if !self.pending.is_empty() {
                self.put(Word::Compare(Reg::A), Arg::num(0));
            }
            return self.finish(End::Branch { cc: Cc::Mi, yes, no });
        }
        if !signed || matches!(b, Value::Const(_)) {
            self.borrow(a, b, bytes, signed);
            return self.finish(End::Branch { cc: Cc::Cc, yes, no });
        }
        self.unfold_pin(b);
        for k in 0..bytes {
            self.lda(a, k, bytes);
            if bytes == 1 {
                self.plain(Word::Sec);
            }
            let word = if k == 0 && bytes > 1 { Word::Compare(Reg::A) } else { Word::Sbc };
            self.apply(word, b, k, bytes);
        }
        // the sign is wrong if it went out of range
        let over = self.label();
        let told = self.label();
        self.finish(End::Branch { cc: Cc::Vc, yes: told, no: over });
        self.start(over);
        self.put(Word::Eor, Arg::num(0x80));
        self.meet(told);
        self.finish(End::Branch { cc: Cc::Mi, yes, no });
    }

    /// A comparison as a number, 0 or 1.
    fn truth(&mut self, c: &Cond, out: Out) {
        let plan = plan(c.op, c.width, c.signed, c.b);
        let zero = plan.number == Some(0);
        let order = !matches!(plan.op, BinOp::Eq | BinOp::Ne);
        if order && (!c.signed || plan.number.is_some() && !zero) {
            let (a, b) = if plan.swap { (c.b, c.a) } else { (c.a, plan.number.map_or(c.b, Value::Const)) };
            self.borrow(a, b, c.width.bytes(), c.signed);
            self.put(Word::Load(Reg::A), Arg::num(0));
            self.plain(Word::Rol);
            if plan.op == BinOp::Lt {
                self.put(Word::Eor, Arg::num(1));
            }
            return self.sta(out, 0, 1);
        }
        let (yes, no, end) = (self.label(), self.label(), self.label());
        self.test(c, yes, no);
        for (l, n) in [(yes, 1), (no, 0)] {
            self.start(l);
            self.put(Word::Load(Reg::A), Arg::num(n));
            self.finish(End::Jump(end));
        }
        self.start(end);
        self.sta(out, 0, 1);
    }

    // --- operations -----------------------------------------------------------------------------

    fn op(&mut self, op: &Op) {
        match op {
            Op::Bin { op, width, signed, dst, a, b } => self.binary(*op, *width, *signed, *dst, *a, *b),
            Op::MulWide { signed, dst, a, b } => {
                self.operands(&[(*a, 2), (*b, 2)]);
                let out = self.out(*dst, 4);
                for (v, part) in [(*a, 0), (*b, 1)] {
                    self.widen(v, 2, 4, *signed, |s, k| {
                        let to = s.math(part, k);
                        s.put(Word::Store(Reg::A), to);
                    });
                }
                self.routine(Routine::Multiply(4));
                self.result(out, 2, 4);
            }
            Op::Neg { width, dst, a } => {
                let bytes = width.bytes();
                self.operands(&[(*a, bytes)]);
                let out = self.out(*dst, bytes);
                self.unfold_pin(*a);
                self.plain(Word::Sec);
                for k in 0..bytes {
                    self.put(Word::Load(Reg::A), Arg::num(0));
                    self.apply(Word::Sbc, *a, k, bytes);
                    self.sta(out, k, bytes);
                }
            }
            Op::Not { width, dst, a } => {
                let bytes = width.bytes();
                self.operands(&[(*a, bytes)]);
                let out = self.out(*dst, bytes);
                for k in 0..bytes {
                    self.lda(*a, k, bytes);
                    self.put(Word::Eor, Arg::num(0xFF));
                    self.sta(out, k, bytes);
                }
            }
            Op::Copy { width, dst, a } => {
                let bytes = width.bytes();
                self.operands(&[(*a, bytes)]);
                let out = self.out(*dst, bytes);
                (0..bytes).for_each(|k| self.mov(out, *a, k, bytes));
            }
            Op::Widen { from, to, signed, dst, a } => {
                self.operands(&[(*a, from.bytes())]);
                let out = self.out(*dst, to.bytes());
                self.widen(*a, from.bytes(), to.bytes(), *signed, |s, k| s.sta(out, k, to.bytes()));
            }
            Op::Fresh { dst } => {
                if self.pin(*dst).is_some() {
                    self.plain(Word::Mark);
                    self.ins.last_mut().unwrap().pins.push((*dst, true));
                }
            }
            Op::AddressOf { dst, place } => {
                self.operands(&[]);
                self.point(*dst, (place.base, place.index, place.offset));
            }
            Op::Load { width, dst, from } => {
                let bytes = width.bytes();
                self.operands(&[]);
                let seen = self.pre.seen(from);
                let from = self.ready(from, bytes);
                for k in 0..bytes {
                    let arg = self.at(from, k, bytes, Way::Read);
                    let pin = self.pin(*dst).filter(|r| *r != Reg::A && passes_load(*r, arg));
                    self.put(Word::Load(pin.unwrap_or(Reg::A)), arg);
                    if seen {
                        self.keep_last();
                    }
                    match pin {
                        Some(r) => {
                            self.gives(*dst);
                            self.lost(r);
                        }
                        None => self.sta(Out::Temp(*dst), k, bytes),
                    }
                }
            }
            Op::Store { width, to, a } => {
                let bytes = width.bytes();
                self.operands(&[(*a, bytes)]);
                let out = Out::Place(self.ready(to, bytes));
                if bytes == 2 && a.temp().is_some_and(|t| self.folded(t).is_some()) {
                    // both bytes are read before either is written
                    let high = [Reg::X, Reg::Y].into_iter().find(|r| self.is_free(*r)).unwrap_or(Reg::X);
                    self.lda(*a, 0, 2);
                    self.load(high, *a, 1, 2);
                    self.sta(out, 0, 2);
                    let Out::Place(r) = out else { unreachable!() };
                    let to = self.at(r, 1, 2, Way::Write);
                    return self.put(Word::Store(high), to);
                }
                (0..bytes).for_each(|k| self.mov(out, *a, k, bytes));
            }
            Op::CopyMemory { to, from, len, .. } => {
                self.operands(&[]);
                self.copy(to, from, *len);
            }
            Op::Call { func, args, dst } => self.call(*func, args, *dst),
            Op::Asm { block, locals } => self.asm(*block, locals),
        }
    }

    /// Puts a pinned value in memory, before the registers are needed for something else.
    fn unfold_pin(&mut self, v: Value) {
        if let Some(t) = self.pre.inner(v).temp().filter(|t| self.pin(*t).is_some()) {
            self.unpinned(t);
        }
    }

    fn widen(&mut self, v: Value, from: u32, to: u32, signed: bool, mut store: impl FnMut(&mut Self, u32)) {
        for k in 0..from {
            self.lda(v, k, from);
            store(self, k);
        }
        if signed {
            self.put_all(&SIGN);
        } else {
            self.put(Word::Load(Reg::A), Arg::num(0));
        }
        (from..to).for_each(|k| store(self, k));
        self.in_a = None;
    }

    fn math(&self, part: u8, k: u32) -> Arg {
        Arg::home(Home::Math(self.cx.levels[self.func], part), k)
    }

    fn routine(&mut self, r: Routine) {
        let level = self.cx.levels[self.func];
        let part = |n: u8, bytes: u32| (Home::Math(level, n), bytes);
        let (changes, reads, writes, bytes) = match r {
            Routine::Multiply(1) => (1, vec![part(0, 1), part(1, 1)], vec![part(0, 1), part(1, 1)], 1),
            Routine::Multiply(n) => (1, vec![part(0, n), part(1, n)], vec![part(0, n), part(1, n), part(2, n)], n),
            Routine::DivideUnsigned(n) => {
                (3, vec![part(0, n), part(1, n)], vec![part(0, n), part(1, n), part(2, n)], n)
            }
            Routine::DivideSigned(n) => {
                (3, vec![part(0, n), part(1, n)], vec![part(0, n), part(1, n), part(2, n), part(3, 2)], n)
            }
        };
        let gives = if bytes == 1 && matches!(r, Routine::Multiply(_)) { 1 } else { 0 };
        let runs = Runs::Routine(level, r);
        let call = ins::Call { runs, takes: 0, gives, changes, reads, writes, funcs: Vec::new() };
        self.plain(Word::Call(Box::new(call)));
        self.in_a = None;
        self.index[0] = None;
    }

    fn result(&mut self, out: Out, part: u8, bytes: u32) {
        for k in 0..bytes {
            let from = self.math(part, k);
            self.put(Word::Load(Reg::A), from);
            self.sta(out, k, bytes);
        }
    }

    fn binary(&mut self, op: BinOp, width: Width, signed: bool, dst: Temp, mut a: Value, mut b: Value) {
        let bytes = width.bytes();
        self.operands(&[(a, bytes), (b, bytes)]);
        let out = self.out(dst, if op.compares() { 1 } else { bytes });
        if op.compares() {
            return self.truth(&Cond { op, width, signed, a, b }, out);
        }
        match op {
            BinOp::Mul | BinOp::Div | BinOp::Rem => {
                for (v, part) in [(a, 0), (b, 1)] {
                    for k in 0..bytes {
                        self.lda(v, k, bytes);
                        let to = self.math(part, k);
                        self.put(Word::Store(Reg::A), to);
                    }
                }
                match op {
                    BinOp::Mul => {
                        self.routine(Routine::Multiply(bytes));
                        if bytes == 1 {
                            return self.sta(out, 0, 1);
                        }
                        return self.result(out, 2, bytes);
                    }
                    _ if signed => self.routine(Routine::DivideSigned(bytes)),
                    _ => self.routine(Routine::DivideUnsigned(bytes)),
                }
                return self.result(out, if op == BinOp::Div { 0 } else { 2 }, bytes);
            }
            BinOp::Shl | BinOp::Shr => return self.shift(op, bytes, signed, dst, out, a, b),
            _ => {}
        }
        // one operand may be in A already
        let turns = op != BinOp::Sub && bytes == 1;
        let here = |s: &Self, v: Value| v.temp().is_some_and(|t| s.in_a == Some(t) && s.folded(t).is_none());
        let folded = |s: &Self, v: Value| v.temp().is_some_and(|t| s.folded(t).is_some());
        if turns && !folded(self, a) && !matches!(b, Value::Const(_)) {
            let pinned = |s: &Self, v: Value| v.temp().and_then(|t| s.pin(t));
            let swap = here(self, b) || pinned(self, b) == Some(Reg::A);
            if swap || pinned(self, b).is_some() && pinned(self, a).is_none() {
                (a, b) = (b, a);
            }
        }
        if let (BinOp::Add | BinOp::Sub, Value::Const(n)) = (op, b) {
            // the same with a small number
            let mask = (1i64 << width.bits()) - 1;
            let n = n & mask;
            let less = (op == BinOp::Sub) != (n > mask >> 1);
            let n = if n > mask >> 1 { mask + 1 - n } else { n };
            if self.step(less, n, bytes, dst, out, a) {
                self.in_a = None;
                return;
            }
            return self.sum(if less { BinOp::Sub } else { BinOp::Add }, bytes, out, a, Value::Const(n));
        }
        if let BinOp::Add | BinOp::Sub = op {
            return self.sum(op, bytes, out, a, b);
        }
        self.unfold_pin(b);
        let word = match op {
            BinOp::And => Word::And,
            BinOp::Or => Word::Ora,
            _ => Word::Eor,
        };
        for k in 0..bytes {
            let n = if let Value::Const(n) = self.part(b, k, bytes).0 { Some(byte(n, k)) } else { None };
            self.lda(a, k, bytes);
            match (op, n) {
                (BinOp::And, Some(0xFF)) | (BinOp::Or | BinOp::Xor, Some(0)) => {}
                (BinOp::And, Some(0)) => self.put(Word::Load(Reg::A), Arg::num(0)),
                (BinOp::Or, Some(0xFF)) => self.put(Word::Load(Reg::A), Arg::num(0xFF)),
                _ => self.apply(word.clone(), b, k, bytes),
            }
            self.sta(out, k, bytes);
        }
    }

    /// Adds a carry to the bytes of a temporary from one on.
    fn up(&mut self, t: Temp, from: u32, bytes: u32, done: usize) {
        for k in from..bytes {
            let to = self.home(t, k);
            self.put(Word::Inc, to);
            if k + 1 < bytes {
                self.skip(Cc::Ne, done);
            }
        }
    }

    fn sum(&mut self, op: BinOp, bytes: u32, out: Out, a: Value, b: Value) {
        self.unfold_pin(b);
        if let (BinOp::Add, Some((_, Width::B1)), Out::Temp(t)) = (op, self.narrow(b), out) {
            // the bytes above only change by the carry
            if a == Value::Temp(t) && bytes > 1 {
                self.lda(a, 0, bytes);
                self.plain(Word::Clc);
                self.apply(Word::Adc, b, 0, bytes);
                self.sta(out, 0, bytes);
                let done = self.label();
                self.skip(Cc::Cc, done);
                self.up(t, 1, bytes, done);
                return self.meet(done);
            }
        }
        let (start, word) = if op == BinOp::Add { (Word::Clc, Word::Adc) } else { (Word::Sec, Word::Sbc) };
        let mut going = false;
        let in_a = self.pre.inner(b).temp().filter(|t| self.in_a == Some(*t) && self.folded(*t).is_none());
        for k in 0..bytes {
            if let (0, BinOp::Add, Some(t)) = (k, op, in_a) {
                // the other way round, as this one is there already
                let from = self.home(t, 0);
                self.put(Word::Load(Reg::A), from);
                self.plain(Word::Clc);
                self.apply(Word::Adc, a, 0, bytes);
                self.sta(out, 0, bytes);
                going = true;
                continue;
            }
            self.lda(a, k, bytes);
            // low bytes of 0 change nothing
            if going || !matches!(b, Value::Const(n) if byte(n, k) == 0) {
                if !going {
                    self.plain(start.clone());
                }
                self.apply(word.clone(), b, k, bytes);
                going = true;
            }
            self.sta(out, k, bytes);
        }
    }

    /// Where a result takes the place of its operand: the operands for changing it there.
    fn in_place(&self, dst: Temp, a: Value) -> Option<Ready> {
        let t = a.temp()?;
        match (self.folded(t), self.pre.sunk.get(dst.0 as usize).copied().flatten()) {
            (Some(from), Some(to)) if from == to && own(&to) => {
                self.readies.iter().find(|r| r.0 == t).map(|r| r.1).filter(|r| self.can_change(r))
            }
            (None, None) if t == dst && self.pin(t).is_none() => {
                Some(Ready::Direct(Base::Home(Home::Temp(self.func, t.0)), 0))
            }
            _ => None,
        }
    }

    fn can_change(&self, r: &Ready) -> bool {
        match r {
            Ready::Direct(..) => true,
            Ready::Indexed(_, _, i) => self.pin(*i) == Some(Reg::X) || self.is_free(Reg::X),
            _ => false,
        }
    }

    fn change(&mut self, word: Word, r: Ready, k: u32, bytes: u32) {
        let arg = self.at(r, k, bytes, Way::Change);
        self.put(word, arg);
    }

    /// Adds or takes away a small number where it is, if that is shorter.
    fn step(&mut self, less: bool, n: i64, bytes: u32, dst: Temp, out: Out, a: Value) -> bool {
        // in X or Y
        if let (Out::Temp(t), Value::Temp(from)) = (out, a) {
            if let Some(r @ (Reg::X | Reg::Y)) = self.pin(t) {
                if from == t && n <= 3 {
                    for _ in 0..n {
                        self.pending.push(t);
                        self.plain(if less { Word::Down(r) } else { Word::Up(r) });
                        self.gives(t);
                    }
                    self.lost(r);
                    return true;
                }
            }
        }
        let Some(place) = self.in_place(dst, a) else { return false };
        let temp = matches!(out, Out::Temp(_));
        if bytes == 1 && n == 1 {
            self.change(if less { Word::Dec } else { Word::Inc }, place, 0, 1);
            return true;
        }
        if bytes == 1 || n > 255 || less && bytes > 2 {
            return false;
        }
        let done = self.label();
        if n == 1 && !less {
            for k in 0..bytes {
                self.change(Word::Inc, place, k, bytes);
                if k + 1 < bytes {
                    self.skip(Cc::Ne, done);
                }
            }
            self.meet(done);
            return true;
        }
        // these leave out bytes that stay as they are, or read one twice
        if !temp {
            return false;
        }
        if n == 1 {
            self.lda(a, 0, bytes);
            self.skip(Cc::Ne, done);
            self.change(Word::Dec, place, 1, bytes);
            self.meet(done);
            self.change(Word::Dec, place, 0, bytes);
            return true;
        }
        self.lda(a, 0, bytes);
        self.plain(if less { Word::Sec } else { Word::Clc });
        self.put(if less { Word::Sbc } else { Word::Adc }, Arg::num(n as u8));
        self.sta(out, 0, bytes);
        self.skip(if less { Cc::Cs } else { Cc::Cc }, done);
        for k in 1..bytes {
            self.change(if less { Word::Dec } else { Word::Inc }, place, k, bytes);
            if k + 1 < bytes {
                self.skip(Cc::Ne, done);
            }
        }
        self.meet(done);
        true
    }

    // --- shifts ---------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn shift(&mut self, op: BinOp, bytes: u32, signed: bool, dst: Temp, out: Out, a: Value, b: Value) {
        let left = op == BinOp::Shl;
        if let Value::Const(n) = b {
            let n = n as u32;
            if bytes == 1 {
                return self.shift_byte(left, signed, n, dst, out, a);
            }
            return self.shift_wide(left, signed, n, bytes, dst, a);
        }
        // the count comes first, as the result may go over it, and reading the value may need Y
        let placed = a.temp().and_then(|t| self.readies.iter().find(|r| r.0 == t));
        let needs_y = placed.is_some_and(|r| !matches!(r.1, Ready::Direct(..)));
        let free = match needs_y {
            true => (self.is_free(Reg::X) && self.is_free(Reg::Y)).then_some(Reg::X),
            false => [Reg::X, Reg::Y].into_iter().find(|r| self.is_free(*r)),
        };
        let count = match free {
            Some(r) => {
                self.load(r, b, 0, bytes);
                self.busy |= r.bit();
                Err(r)
            }
            None => {
                let c = self.scratch(Width::B1);
                self.lda(b, 0, bytes);
                self.sta(Out::Temp(c), 0, 1);
                Ok(c)
            }
        };
        let first = if left { 0 } else { bytes - 1 };
        if bytes > 1 {
            for k in (0..bytes).filter(|k| *k != first) {
                self.mov(Out::Temp(dst), a, k, bytes);
            }
        }
        self.lda(a, first, bytes);
        let (turn, end) = (self.label(), self.label());
        self.depth += 1;
        match count {
            Err(r) => self.put(Word::Compare(r), Arg::num(0)),
            Ok(c) => {
                // A holds a byte of the value
                let (inc, dec) = (self.home(c, 0), self.home(c, 0));
                self.put(Word::Inc, inc);
                self.put(Word::Dec, dec);
            }
        }
        self.finish(End::Branch { cc: Cc::Eq, yes: end, no: turn });
        self.start(turn);
        self.shift_once(left, signed, 0, bytes, dst);
        match count {
            Err(r) => self.plain(Word::Down(r)),
            Ok(c) => {
                let c = self.home(c, 0);
                self.put(Word::Dec, c);
            }
        }
        self.finish(End::Branch { cc: Cc::Ne, yes: turn, no: end });
        self.depth -= 1;
        self.start(end);
        self.sta(if bytes == 1 { out } else { Out::Temp(dst) }, first, bytes);
    }

    /// Shifts by one a value whose first byte on the way, the lowest to the left and the highest to the
    /// right, is in A and the others in `dst`. Bytes from the end that `empty` counts are left out.
    fn shift_once(&mut self, left: bool, signed: bool, empty: u32, bytes: u32, dst: Temp) {
        if left {
            self.plain(Word::Asl);
            for k in empty + 1..bytes {
                let to = self.home(dst, k);
                self.put(Word::Rol, to);
            }
            return;
        }
        if signed {
            self.put(Word::Compare(Reg::A), Arg::num(0x80));
            self.plain(Word::Ror);
        } else {
            self.plain(Word::Lsr);
        }
        for k in (0..bytes - empty - 1).rev() {
            let to = self.home(dst, k);
            self.put(Word::Ror, to);
        }
    }

    fn shift_byte(&mut self, left: bool, signed: bool, n: u32, dst: Temp, out: Out, a: Value) {
        if let (1, false, Some(place)) = (n, signed, self.in_place(dst, a)) {
            return self.change(if left { Word::Asl } else { Word::Lsr }, place, 0, 1);
        }
        self.lda(a, 0, 1);
        match (left, signed, n) {
            (true, _, 7) | (false, false, 7) => {
                let (first, last) = if left { (Word::Lsr, Word::Ror) } else { (Word::Asl, Word::Rol) };
                self.put_all(&[(first, Arg::None), (Word::Load(Reg::A), Arg::num(0)), (last, Arg::None)]);
            }
            (true, _, 6) | (false, false, 6) => {
                (0..3).for_each(|_| self.plain(if left { Word::Ror } else { Word::Rol }));
                self.put(Word::And, Arg::num(if left { 0xC0 } else { 3 }));
            }
            (false, true, 7) => self.put_all(&SIGN),
            _ => (0..n).for_each(|_| self.shift_once(left, signed, 0, 1, dst)),
        }
        self.sta(out, 0, 1);
    }

    fn shift_wide(&mut self, left: bool, signed: bool, n: u32, bytes: u32, dst: Temp, a: Value) {
        let (whole, bits) = (n / 8, n % 8);
        let out = Out::Temp(dst);
        let kept = bytes - whole;
        let first = if left { whole } else { kept - 1 };
        if left {
            for k in (whole..bytes).rev() {
                self.shifted(out, k, a, k - whole, bytes);
            }
            for k in 0..whole {
                self.mov(out, Value::Const(0), k, bytes);
            }
        } else {
            for k in 0..kept {
                self.shifted(out, k, a, k + whole, bytes);
            }
            if whole > 0 {
                if signed {
                    self.lda(Value::Temp(dst), kept - 1, bytes);
                    self.put_all(&SIGN);
                } else {
                    self.put(Word::Load(Reg::A), Arg::num(0));
                }
                (kept..bytes).for_each(|k| self.sta(out, k, bytes));
            }
        }
        if bits == 0 {
            return;
        }
        self.lda(Value::Temp(dst), first, bytes);
        let free = [Reg::X, Reg::Y].into_iter().find(|r| self.is_free(*r));
        match free {
            Some(r) if bits * kept > 9 => {
                self.put(Word::Load(r), Arg::num(bits as u8));
                self.lost(r);
                let (turn, end) = (self.label(), self.label());
                self.depth += 1;
                self.meet(turn);
                self.shift_once(left, signed, whole, bytes, dst);
                self.plain(Word::Down(r));
                self.finish(End::Branch { cc: Cc::Ne, yes: turn, no: end });
                self.depth -= 1;
                self.start(end);
            }
            _ => (0..bits).for_each(|_| self.shift_once(left, signed, whole, bytes, dst)),
        }
        self.sta(out, first, bytes);
    }

    fn shifted(&mut self, out: Out, k: u32, a: Value, from: u32, bytes: u32) {
        self.lda(a, from, bytes);
        self.sta(out, k, bytes);
    }

    // --- larger things --------------------------------------------------------------------------

    fn copy(&mut self, to: &Place, from: &Place, len: u32) {
        let seen = self.pre.seen(from);
        let simple = |p: &Place| p.index.is_none() && (!matches!(p.base, ir::Base::Pointer(_)) || p.offset == 0);
        if len <= 8 {
            let (from, to) = (self.ready(from, len.max(2)), self.ready(to, len.max(2)));
            let indexed = |r: &Ready| matches!(r, Ready::ThroughIndexed(..));
            if !indexed(&from) && !indexed(&to) {
                for k in 0..len {
                    let arg = self.at(from, k, len.max(2), Way::Read);
                    self.put(Word::Load(Reg::A), arg);
                    if seen {
                        self.keep_last();
                    }
                    let arg = self.at(to, k, len.max(2), Way::Write);
                    self.put(Word::Store(Reg::A), arg);
                }
                return;
            }
        }
        let whole = len > 256;
        let side = |s: &mut Self, p: &Place| {
            if simple(p) && !whole {
                if let ir::Base::Pointer(t) = p.base {
                    return Err(t);
                }
                return Ok((s.base(p.base), p.offset));
            }
            let q = s.scratch(Width::B2);
            s.point(q, (p.base, p.index, p.offset));
            Err(q)
        };
        let from = side(self, from);
        let to = side(self, to);
        let func = self.func;
        let arg = |x: Result<(Base, i64), Temp>| match x {
            Ok((base, offset)) => Arg::Mem(Mem { base, offset, index: Some(Reg::Y) }),
            Err(t) => Arg::Indirect(Home::Temp(func, t.0)),
        };
        self.index = [None; 2];
        let pages = len / 256;
        let rest = len % 256;
        self.put(Word::Load(Reg::Y), Arg::num(0));
        if whole {
            self.put(Word::Load(Reg::X), Arg::num(pages as u8));
        }
        self.depth += 1;
        let turn = |s: &mut Self, last: u32| {
            let (l, next) = (s.label(), s.label());
            s.meet(l);
            s.put(Word::Load(Reg::A), arg(from));
            if seen {
                s.keep_last();
            }
            s.put(Word::Store(Reg::A), arg(to));
            s.plain(Word::Up(Reg::Y));
            if last != 0 {
                s.put(Word::Compare(Reg::Y), Arg::num(last as u8));
            }
            s.finish(End::Branch { cc: Cc::Ne, yes: l, no: next });
            s.start(next);
            l
        };
        if !whole {
            turn(self, rest);
        } else {
            let l = turn(self, 0);
            for t in [from, to] {
                let Err(t) = t else { unreachable!("a pointer goes over the pages") };
                let high = self.home(t, 1);
                self.put(Word::Inc, high);
            }
            self.plain(Word::Down(Reg::X));
            self.skip(Cc::Ne, l);
            if rest > 0 {
                turn(self, rest);
            }
        }
        self.depth -= 1;
        let next = self.label();
        self.meet(next);
    }

    fn call(&mut self, func: usize, args: &[(Value, Width)], dst: Option<Temp>) {
        let cx = self.cx;
        let list: Vec<(Value, u32)> = args.iter().map(|a| (a.0, a.1.bytes())).collect();
        self.operands(&list);
        let callee = cx.prepared[func].as_ref().expect("a function that is used");
        let sig = signature(cx.p, func, callee);
        // pinned locals step aside, as the registers fill up
        args.iter().for_each(|a| self.unfold_pin(a.0));
        let mut reads = Vec::new();
        let mut takes = 0;
        let value = |s: &Self, v: Value| match v {
            Value::Temp(t) => Value::Temp(s.copies.iter().find(|c| c.0 == t).map_or(t, |c| c.1)),
            v => v,
        };
        for ((v, w), a) in args.iter().zip(&sig.params) {
            let Arrives::Home(h, bytes) = a else { continue };
            let v = value(self, *v);
            for k in 0..*bytes {
                self.lda(v, k, w.bytes());
                self.put(Word::Store(Reg::A), Arg::home(*h, k));
            }
            reads.push((*h, *bytes));
        }
        for wanted in [Reg::Y, Reg::X, Reg::A] {
            for ((v, w), _) in args.iter().zip(&sig.params).filter(|x| *x.1 == Arrives::Reg(wanted)) {
                let v = value(self, *v);
                self.load(wanted, v, 0, w.bytes());
                takes |= wanted.bit();
            }
        }
        let writes = if sig.bytes == 4 { vec![(Home::Result(func), 4)] } else { Vec::new() };
        let gives = sig.ret.iter().fold(0, |m, r| m | r.bit());
        let changes = cx.changes[func] | gives;
        let call = ins::Call { runs: Runs::Func(func), takes, gives, changes, reads, writes, funcs: vec![func] };
        self.plain(Word::Call(Box::new(call)));
        self.index = [None; 2];
        self.in_a = None;
        let Some(dst) = dst else { return };
        let out = Out::Temp(dst);
        if sig.bytes == 4 {
            for k in 0..4 {
                self.put(Word::Load(Reg::A), Arg::home(Home::Result(func), k));
                self.sta(out, k, 4);
            }
            return;
        }
        for (k, r) in sig.ret.iter().enumerate() {
            match self.pin(dst) {
                Some(pin) if pin == *r => self.gives(dst),
                Some(pin) => {
                    if *r != Reg::A && pin != Reg::A {
                        self.plain(Word::Move(*r, Reg::A));
                        self.plain(Word::Move(Reg::A, pin));
                    } else {
                        self.plain(Word::Move(*r, pin));
                    }
                    self.gives(dst);
                }
                None => {
                    let to = self.home(dst, k as u32);
                    self.put(Word::Store(*r), to);
                    if *r == Reg::A && sig.bytes == 1 {
                        self.in_a = Some(dst);
                    }
                }
            }
        }
    }

    fn asm(&mut self, block: usize, locals: &[(usize, Temp)]) {
        let mut call = ins::Call {
            runs: Runs::Asm(block),
            takes: 0,
            gives: 0,
            changes: ALL_REGS,
            reads: Vec::new(),
            writes: Vec::new(),
            funcs: Vec::new(),
        };
        let mut pins = Vec::new();
        for (_, t) in locals {
            match self.pin(*t) {
                Some(r) => {
                    call.takes |= r.bit();
                    call.gives |= r.bit();
                    pins.extend([(*t, false), (*t, true)]);
                }
                None => {
                    let h = (Home::Temp(self.func, t.0), self.widths[t.0 as usize].bytes());
                    call.reads.push(h);
                    call.writes.push(h);
                }
            }
        }
        for (_, name) in &self.cx.p.asms[block].names {
            if let crate::hir::AsmName::Value(crate::hir::Value::Address(crate::hir::Symbol::Func(f), _)) = name {
                if self.cx.p.funcs[*f].vector.is_none() {
                    call.funcs.push(*f);
                }
            }
        }
        self.plain(Word::Call(Box::new(call)));
        self.ins.last_mut().unwrap().pins = pins;
        self.index = [None; 2];
        self.in_a = None;
        self.pointers.clear();
    }
}

fn passes_load(r: Reg, arg: Arg) -> bool {
    super::passes::loads(r, arg)
}
