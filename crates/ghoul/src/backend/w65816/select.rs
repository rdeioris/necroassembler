//! Chooses instructions for three-address code. It loads and stores freely, as `passes` drops what turns
//! out to be there already.

use super::demand::{spills, Demand};
use super::ins::{self, *};
use crate::ast::BinOp;
use crate::backend::accumulator::prepare::{own, plan, Prepared};
use crate::backend::widths::{within, Range, Rules};
use crate::hir::{Program, Symbol};
use crate::ir::{self, Cond, Op, Place, Temp, Value, Width};
use necroassembler::Span;

pub const RULES: Rules = Rules { word: Width::B2, loads_extend: false, narrow_work: true };

/// Where a value passed to a function arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrives {
    Reg(Reg),
    /// In the parameter's own place, with its bytes.
    Home(Home, u32),
}

pub struct Signature {
    pub params: Vec<Arrives>,
    /// The registers with the result, the low half's first.
    pub ret: Vec<Reg>,
}

/// The first value of up to 16 bits goes in A and the second in X, and the others where the function keeps
/// them. Pinned ones go where they say, and leave the rest what is free. A result is in A, with its high
/// half in X if it has 32 bits.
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
                None if size <= 2 => free.next(),
                None => None,
            };
            next.map_or(Arrives::Home(Home::Temp(func, t.0), size), Arrives::Reg)
        })
        .collect();
    let ret = match (f.ret.as_ref().map_or(0, |ty| p.size(ty)), &f.ret_pin) {
        (0, _) => Vec::new(),
        (4, _) => vec![Reg::A, Reg::X],
        (_, Some(pin)) => vec![Reg::parse(pin)],
        (_, None) => vec![Reg::A],
    };
    Signature { params, ret }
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
    /// True for what has a bank.
    Direct(Base, i64, bool),
    /// With an index.
    Indexed(Base, i64, Temp, bool),
    /// Through a pointer, at an offset.
    Through(Temp, i64),
    /// Through a pointer, with an index.
    ThroughIndexed(Temp, Temp),
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Read,
    Write,
    /// With an instruction that only has X as an index, and no pointers.
    Change,
}

#[derive(Clone, Copy)]
enum Out {
    Temp(Temp),
    Place(Ready),
}

/// What a value of one byte needs above it.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    /// Nothing.
    Low,
    /// What is there. True for numbers with a sign.
    Raw(bool),
    /// It has to be extended, with a sign or with zeros.
    Clean(bool),
}

/// What a pointer was made of: the base, the index, and the offset.
type Made = (ir::Base, Option<(Temp, Width)>, i64);

struct Select<'a> {
    cx: &'a Context<'a>,
    pre: &'a Prepared,
    demand: &'a Demand,
    func: usize,
    pins: Vec<Option<Reg>>,
    /// The widths of the temporaries, with those made here, and the ranges of these.
    widths: Vec<Width>,
    ranges: Vec<Range>,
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
    /// What was last stored from A.
    in_a: Option<Temp>,
    /// Pointers that hold in this block.
    pointers: Vec<(Made, Temp)>,
    /// Pinned locals that the next instruction uses.
    pending: Vec<Temp>,
    /// Folded reads of this operation, and copies of pinned locals.
    readies: Vec<(Temp, Ready)>,
    copies: Vec<(Temp, Temp)>,
    /// Of a result of one byte: it has to be extended, or its high byte is relied on.
    extend: bool,
    strict: bool,
}

/// `pins` are the registers given to temporaries, those of pinned locals included.
pub fn select(cx: &Context, demand: &Demand, func: usize, pins: Vec<Option<Reg>>) -> Code {
    let pre = cx.prepared[func].as_ref().expect("a function that is used");
    let f = &pre.f;
    let mut s = Select {
        cx,
        pre,
        demand,
        func,
        pins,
        widths: f.temps.iter().map(|t| t.width).collect(),
        ranges: Vec::new(),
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
        extend: false,
        strict: false,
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
        s.end(i, &b.end);
    }
    s.done()
}

/// The sign of a number in A, spread over all of it.
const SIGN: [(Word, Arg); 4] = [
    (Word::Asl, Arg::None),
    (Word::Load(Reg::A), Arg::Imm(Imm::Num(0))),
    (Word::Adc, Arg::Imm(Imm::Num(0xFFFF))),
    (Word::Eor, Arg::Imm(Imm::Num(0xFFFF))),
];

/// 16 of the bits of a number.
fn half(n: i64, k: u32) -> u16 {
    (n >> (16 * k)) as u16
}

/// How many 16-bit parts a value has.
fn parts(w: Width) -> u32 {
    w.bytes().div_ceil(2)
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
        Code { func: self.func, blocks, gives, result: 0 }
    }

    // --- instructions ---------------------------------------------------------------------------

    fn put(&mut self, word: Word, arg: Arg, size: Size) {
        let pins = std::mem::take(&mut self.pending).into_iter().map(|t| (t, false)).collect();
        self.id += 1;
        self.ins.push(Ins { word, arg, size, span: self.span, keep: false, pins, id: self.id });
    }

    fn plain(&mut self, word: Word, size: Size) {
        self.put(word, Arg::None, size);
    }

    /// The register of a pinned local has its new value.
    fn gives(&mut self, t: Temp) {
        let r = self.pins[t.0 as usize].expect("a pinned local");
        if self.ins.last().is_none_or(|i| i.writes() & r.bit() == 0) {
            self.plain(Word::Mark, Size::Either);
        }
        self.ins.last_mut().unwrap().pins.push((t, true));
    }

    fn scratch(&mut self, width: Width, range: Range) -> Temp {
        self.widths.push(width);
        self.pins.push(None);
        self.ranges.push(range);
        Temp(self.widths.len() as u32 - 1)
    }

    fn home(&self, t: Temp, k: u32) -> Arg {
        Arg::home(Home::Temp(self.func, t.0), 2 * k)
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
        self.put(Word::Load(r), from, Size::Word);
        self.index[r as usize - 1] = Some(t);
    }

    fn lost(&mut self, r: Reg) {
        match r {
            Reg::A => self.in_a = None,
            _ => self.index[r as usize - 1] = None,
        }
    }

    // --- what is above a byte -------------------------------------------------------------------

    fn range(&self, t: Temp) -> Range {
        let made = self.pre.f.temps.len();
        match t.0 as usize {
            i if i >= made => self.ranges[i - made],
            _ => self.demand.widths.range(t),
        }
    }

    fn is_clean(&self, v: Value, signed: bool) -> bool {
        match v {
            Value::Const(_) => true,
            Value::Addr(..) => false,
            Value::Temp(t) => self.folded(t).is_none() && within(self.range(t), RULES.of(Width::B1, signed)),
        }
    }

    /// Extends the byte in A.
    fn extended(&mut self, signed: bool) {
        self.put(Word::And, Arg::num(0xFF), Size::Word);
        if signed {
            self.put(Word::Eor, Arg::num(0x80), Size::Word);
            self.plain(Word::Sec, Size::Either);
            self.put(Word::Sbc, Arg::num(0x80), Size::Word);
        }
        self.in_a = None;
    }

    /// The width of the work on a result of one byte.
    fn work(&self) -> Size {
        if self.strict {
            Size::Word
        } else {
            Size::Either
        }
    }

    fn work_on(&self, w: Width) -> Size {
        if w == Width::B1 {
            self.work()
        } else {
            Size::Word
        }
    }

    /// What the operands of such work need above them.
    fn fit(&self, signed: bool) -> Fit {
        if self.strict {
            Fit::Raw(signed)
        } else {
            Fit::Low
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

    /// True for a place that needs its bank to be reached.
    fn is_far(&self, b: ir::Base, offset: i64) -> bool {
        match b {
            ir::Base::Symbol(s) => self.cx.p.is_far(s),
            ir::Base::Fixed => offset & 0xFF_0000 != 0,
            ir::Base::Slot(_) => false,
            ir::Base::Pointer(p) => self.widths[p.0 as usize] == Width::B4,
        }
    }

    /// One half of the address of `base` plus an offset.
    fn address(&self, b: ir::Base, offset: i64, k: u32) -> Imm {
        let a = match b {
            ir::Base::Symbol(s) if k == 0 || self.cx.p.is_far(s) => Address::Symbol(s.into(), offset),
            ir::Base::Slot(s) if k == 0 => Address::Home(Home::Slot(self.func, s), offset),
            ir::Base::Fixed => return Imm::Num(half(offset, k)),
            _ => return Imm::Num(0),
        };
        if k == 0 {
            Imm::Low(a)
        } else {
            Imm::Bank(a)
        }
    }

    /// An index whose 16 bits are all its own.
    fn index_of(&mut self, (t, w): (Temp, Width)) -> Temp {
        if w != Width::B1 || self.is_clean(Value::Temp(t), false) {
            return t;
        }
        let copy = self.scratch(Width::B2, RULES.of(Width::B1, false));
        self.lda(Value::Temp(t), 0, w, Fit::Clean(false));
        let to = self.home(copy, 0);
        self.put(Word::Store(Reg::A), to, Size::Word);
        copy
    }

    /// Adds a number to A.
    fn add(&mut self, n: u16) {
        match n {
            0 => {}
            1 => self.plain(Word::Up(Reg::A), Size::Word),
            0xFFFF => self.plain(Word::Down(Reg::A), Size::Word),
            _ => {
                self.plain(Word::Clc, Size::Either);
                self.put(Word::Adc, Arg::num(n), Size::Word);
            }
        }
    }

    /// Works out an address in `dst`.
    fn point(&mut self, dst: Temp, (base, index, offset): Made) {
        let far = self.widths[dst.0 as usize] == Width::B4 && self.is_far(base, offset);
        let index = index.map(|i| self.index_of(i));
        let out = Out::Temp(dst);
        if let (ir::Base::Pointer(p), None, None) = (base, index, self.pin(dst)) {
            if p == dst && matches!(half(offset, 0), 1 | 0xFFFF) {
                let to = self.home(dst, 0);
                self.put(if half(offset, 0) == 1 { Word::Inc } else { Word::Dec }, to, Size::Word);
                self.in_a = None;
                return;
            }
        }
        match (base, index) {
            (ir::Base::Pointer(p), index) => {
                self.unfold_pin(Value::Temp(p));
                self.lda(Value::Temp(p), 0, Width::B2, Fit::Low);
                if let Some(i) = index {
                    self.plain(Word::Clc, Size::Either);
                    self.apply(Word::Adc, Value::Temp(i), 0, Width::B2, Size::Word);
                }
                self.add(half(offset, 0));
            }
            (base, Some(i)) => {
                self.lda(Value::Temp(i), 0, Width::B2, Fit::Low);
                self.plain(Word::Clc, Size::Either);
                let by = Arg::Imm(self.address(base, offset, 0));
                self.put(Word::Adc, by, Size::Word);
            }
            (base, None) => {
                let from = Arg::Imm(self.address(base, offset, 0));
                self.put(Word::Load(Reg::A), from, Size::Word);
            }
        }
        self.sta(out, 0, Width::B2);
        if far {
            match base {
                ir::Base::Pointer(p) if p == dst => {}
                ir::Base::Pointer(p) => {
                    let from = self.home(p, 1);
                    self.put(Word::Load(Reg::A), from, Size::Word);
                    self.sta(out, 1, Width::B4);
                }
                base => {
                    let from = Arg::Imm(self.address(base, offset, 1));
                    self.put(Word::Load(Reg::A), from, Size::Word);
                    self.sta(out, 1, Width::B4);
                }
            }
        }
        self.in_a = None;
    }

    /// A temporary with the same value that is in memory.
    fn unpinned(&mut self, t: Temp) -> Temp {
        let Some(r) = self.pin(t) else { return t };
        if let Some(c) = self.copies.iter().find(|c| c.0 == t) {
            return c.1;
        }
        let (width, range) = (self.widths[t.0 as usize], self.range(t));
        let copy = self.scratch(width, range);
        self.pending.push(t);
        let to = self.home(copy, 0);
        self.put(Word::Store(r), to, Size::Word);
        self.copies.push((t, copy));
        copy
    }

    /// Works out what it takes to reach a place. It may change A.
    fn ready(&mut self, place: &Place) -> Ready {
        let far = self.is_far(place.base, place.offset);
        let index = place.index.map(|i| self.index_of(i));
        let whole = (place.base, index.map(|i| (i, Width::B2)), place.offset);
        match (place.base, index) {
            // a register with an index goes on into the next bank, so none can be below 0
            _ if place.offset < 0 && (index.is_some() || matches!(place.base, ir::Base::Pointer(_))) => {
                Ready::Through(self.pointer(whole), 0)
            }
            (ir::Base::Pointer(p), None) => Ready::Through(p, place.offset),
            (ir::Base::Pointer(p), Some(i)) if place.offset == 0 && self.pin(i) != Some(Reg::A) => {
                let p = self.unpinned(p);
                Ready::ThroughIndexed(p, i)
            }
            // the offset stays out of the pointer, so that other fields can use it too
            (ir::Base::Pointer(_), Some(_)) => Ready::Through(self.pointer((whole.0, whole.1, 0)), place.offset),
            (base, None) => Ready::Direct(self.base(base), place.offset, far),
            (base, Some(i)) => {
                let i = if self.pin(i) == Some(Reg::A) { self.unpinned(i) } else { i };
                Ready::Indexed(self.base(base), place.offset, i, far)
            }
        }
    }

    fn pointer(&mut self, made: Made) -> Temp {
        if let Some(p) = self.pointers.iter().find(|p| p.0 == made) {
            return p.1;
        }
        let width = if self.is_far(made.0, made.2) { Width::B4 } else { Width::B2 };
        let q = self.scratch(width, RULES.any());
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

    /// True if X or Y has it.
    fn is_loaded(&self, t: Temp) -> bool {
        self.pin(t).is_some_and(|r| r != Reg::A)
            || self.index[0] == Some(t) && self.is_free(Reg::X)
            || self.index[1] == Some(t) && self.is_free(Reg::Y)
    }

    /// The operand for one half of a place, with X or Y set for it. It leaves A and the carry alone.
    fn at(&mut self, r: Ready, k: u32, w: Width, way: Way) -> Arg {
        let more = 2 * k as i64;
        match r {
            Ready::Direct(base, offset, far) => {
                let m = Mem { base, offset: offset + more, index: None };
                if far {
                    Arg::Long(m)
                } else {
                    Arg::Mem(m)
                }
            }
            Ready::Indexed(base, offset, i, far) => {
                let index = Some(self.indexed(i, if far { Way::Change } else { way }));
                let m = Mem { base, offset: offset + more, index };
                if far {
                    Arg::Long(m)
                } else {
                    Arg::Mem(m)
                }
            }
            Ready::Through(p, offset) if self.is_far(ir::Base::Pointer(p), 0) => {
                let (home, offset) = (Home::Temp(self.func, p.0), offset + more);
                if offset != 0 {
                    self.put(Word::Load(Reg::Y), Arg::num(offset as u16), Size::Word);
                    self.lost(Reg::Y);
                }
                Arg::Far(home, offset != 0)
            }
            Ready::Through(p, offset) => {
                let offset = offset + more;
                if offset == 0 && w != Width::B4 && way != Way::Change && !self.is_loaded(p) && self.pin(p).is_none() {
                    return Arg::Near(Home::Temp(self.func, p.0), false);
                }
                let index = Some(self.indexed(p, way));
                Arg::Mem(Mem { base: Base::Fixed, offset, index })
            }
            Ready::ThroughIndexed(p, i) => {
                if k == 0 && self.pin(i) == Some(Reg::Y) {
                    self.pending.push(i);
                } else {
                    let i = self.unpinned(i);
                    self.load_index(Reg::Y, i);
                    for _ in 0..2 * k {
                        self.plain(Word::Up(Reg::Y), Size::Word);
                        self.lost(Reg::Y);
                    }
                }
                let home = Home::Temp(self.func, p.0);
                if self.is_far(ir::Base::Pointer(p), 0) {
                    Arg::Far(home, true)
                } else {
                    Arg::Near(home, true)
                }
            }
        }
    }

    // --- values ---------------------------------------------------------------------------------

    /// Gets the values of an operation ready to be read, with the addresses of those in memory.
    fn operands(&mut self, values: &[Value]) {
        self.readies.clear();
        self.copies.clear();
        for v in values {
            let v = self.pre.inner(*v);
            if let Some((t, place)) = v.temp().and_then(|t| Some((t, self.folded(t)?))) {
                let r = self.ready(&place);
                self.readies.push((t, r));
            }
        }
    }

    fn out(&mut self, dst: Temp) -> Out {
        match self.pre.sunk.get(dst.0 as usize).copied().flatten() {
            Some(place) => Out::Place(self.ready(&place)),
            None => Out::Temp(dst),
        }
    }

    fn narrow(&self, v: Value) -> Option<(Value, Width)> {
        v.temp().and_then(|t| self.pre.narrow.get(t.0 as usize).copied().flatten())
    }

    /// The value that a half comes from: above one that got zeros there it is 0.
    fn part(&self, v: Value, k: u32, w: Width) -> (Value, Width) {
        match self.narrow(v) {
            Some((_, w)) if k >= parts(w) => (Value::Const(0), Width::B2),
            Some((v, w)) => (v, w),
            None => (v, w),
        }
    }

    /// One half of a value as an operand, and true if it has to be read on its own, as a byte.
    fn arg(&mut self, v: Value, k: u32, w: Width, signed: Option<bool>) -> (Arg, bool, bool) {
        let (v, w) = self.part(v, k, w);
        match v {
            Value::Const(n) if w == Width::B1 => {
                let n = signed.map_or(n & 0xFF, |s| RULES.number(n, w, s));
                (Arg::num(n as u16), false, false)
            }
            Value::Const(n) => (Arg::num(half(n, k)), false, false),
            Value::Addr(s, n) => (Arg::Imm(self.address(ir::Base::Symbol(s), n, k)), false, false),
            Value::Temp(t) => match self.folded(t) {
                Some(place) => {
                    let r = self.readies.iter().find(|r| r.0 == t).expect("it was made ready").1;
                    let byte = w == Width::B1 && !spills(&place);
                    (self.at(r, k, w, Way::Read), byte, self.pre.seen(&place))
                }
                None => {
                    let t = self.unpinned(t);
                    (self.home(t, k), false, false)
                }
            },
        }
    }

    /// An instruction on A with one half of a value.
    fn apply(&mut self, word: Word, v: Value, k: u32, w: Width, size: Size) {
        self.apply_as(word, v, k, w, size, Some(false));
    }

    fn apply_as(&mut self, word: Word, v: Value, k: u32, w: Width, size: Size, signed: Option<bool>) {
        let (arg, byte, seen) = self.arg(v, k, w, signed);
        debug_assert!(!byte || size != Size::Word, "a byte read as a word");
        self.put(word, arg, if byte { Size::Byte } else { size });
        self.ins.last_mut().unwrap().keep = seen;
    }

    /// Puts one half of a value in a register. The register's own pinned local stays where it is.
    fn load(&mut self, r: Reg, v: Value, k: u32, w: Width, fit: Fit) {
        let (v, w) = self.part(v, k, w);
        let sign = match fit {
            Fit::Low => None,
            Fit::Raw(s) | Fit::Clean(s) => Some(s),
        };
        let extend = match fit {
            Fit::Clean(s) if w == Width::B1 && !self.is_clean(v, s) => Some(s),
            _ => None,
        };
        if let (Some(s), true) = (extend, r != Reg::A) {
            self.load(Reg::A, v, k, w, Fit::Clean(s));
            self.plain(Word::Move(Reg::A, r), Size::Word);
            self.lost(Reg::A);
            return self.lost(r);
        }
        let size = match fit {
            Fit::Low if w == Width::B1 => Size::Either,
            Fit::Clean(_) if extend.is_some() => Size::Either,
            _ => Size::Word,
        };
        let pinned = v.temp().and_then(|t| Some((t, self.pin(t)?)));
        match pinned {
            Some((t, from)) if from == r => self.pending.push(t),
            Some((t, from)) => {
                self.pending.push(t);
                self.plain(Word::Move(from, r), size);
                self.lost(r);
            }
            None => {
                let (arg, byte, seen) = self.arg(v, k, w, sign);
                let through = if loads(r, arg) && (r == Reg::A || !byte) { r } else { Reg::A };
                self.put(Word::Load(through), arg, if byte { Size::Byte } else { size });
                self.ins.last_mut().unwrap().keep = seen;
                if through != r {
                    self.plain(Word::Move(Reg::A, r), size);
                    self.lost(Reg::A);
                }
                self.lost(r);
            }
        }
        if let Some(s) = extend {
            self.extended(s);
        }
    }

    fn lda(&mut self, v: Value, k: u32, w: Width, fit: Fit) {
        self.load(Reg::A, v, k, w, fit);
    }

    /// Stores A as one half of a result. One of a byte that needs it is extended first.
    fn sta(&mut self, out: Out, k: u32, w: Width) {
        match out {
            Out::Temp(t) => {
                let mut size = Size::Word;
                if w == Width::B1 {
                    if self.extend {
                        self.extended(self.demand.widths.signed[t.0 as usize]);
                    } else if !self.strict {
                        size = Size::Either;
                    }
                }
                match self.pin(t) {
                    Some(Reg::A) => self.gives(t),
                    Some(r) => {
                        self.plain(Word::Move(Reg::A, r), size);
                        self.gives(t);
                        self.lost(r);
                    }
                    None => {
                        let to = self.home(t, k);
                        self.put(Word::Store(Reg::A), to, size);
                        self.in_a = (w != Width::B4).then_some(t);
                    }
                }
            }
            Out::Place(r) => {
                let to = self.at(r, k, w, Way::Write);
                self.put(Word::Store(Reg::A), to, if w == Width::B1 { Size::Byte } else { Size::Word });
            }
        }
    }

    /// Stores 0 where one instruction can.
    fn zero(&mut self, out: Out, k: u32, w: Width) -> bool {
        let (to, size) = match out {
            Out::Temp(t) if self.pin(t).is_none() => (self.home(t, k), Size::Word),
            Out::Temp(_) => return false,
            Out::Place(r) => {
                let fits = match r {
                    Ready::Direct(_, _, far) => !far,
                    Ready::Indexed(.., i, far) => !far && self.reaches(i),
                    Ready::Through(p, _) => !self.is_far(ir::Base::Pointer(p), 0) && self.reaches(p),
                    Ready::ThroughIndexed(..) => false,
                };
                if !fits {
                    return false;
                }
                (self.at(r, k, w, Way::Change), if w == Width::B1 { Size::Byte } else { Size::Word })
            }
        };
        self.put(Word::Zero, to, size);
        true
    }

    /// True if X can have it.
    fn reaches(&self, t: Temp) -> bool {
        self.pin(t) == Some(Reg::X) || self.is_free(Reg::X)
    }

    /// Copies one half of a value to a result.
    fn mov(&mut self, out: Out, v: Value, k: u32, w: Width) {
        let fit = match out {
            Out::Temp(t) if self.extend => Fit::Clean(self.demand.widths.signed[t.0 as usize]),
            Out::Temp(t) => self.fit(self.demand.widths.signed[t.0 as usize]),
            Out::Place(_) => Fit::Low,
        };
        if let Out::Temp(t) = out {
            if let Some(r) = self.pin(t) {
                self.load(r, v, k, w, fit);
                if self.pending.contains(&t) {
                    self.pending.clear();
                    return;
                }
                return self.gives(t);
            }
        }
        if let Value::Const(n) = self.part(v, k, w).0 {
            let bits = if w == Width::B1 { 0xFF } else { 0xFFFF };
            if half(n, k) & bits == 0 && self.zero(out, k, w) {
                return;
            }
        }
        let from = v.temp().and_then(|t| self.pin(t));
        let byte = w == Width::B1;
        let plain = match out {
            Out::Temp(t) => Some(self.home(t, k)),
            Out::Place(Ready::Direct(base, offset, false)) if !byte => {
                Some(Arg::Mem(Mem { base, offset: offset + 2 * k as i64, index: None }))
            }
            _ => None,
        };
        // a register that holds it, or one that is free when A is not
        let through = match (plain, from) {
            _ if matches!(fit, Fit::Clean(_)) => Reg::A,
            (Some(_), Some(r)) => r,
            (Some(_), None) if !self.is_free(Reg::A) => {
                [Reg::X, Reg::Y].into_iter().find(|r| self.is_free(*r)).unwrap_or(Reg::A)
            }
            _ => Reg::A,
        };
        self.load(through, v, k, w, fit);
        // it was extended on the way, and has to stay so
        let (extend, strict) = (self.extend, self.strict);
        (self.extend, self.strict) = (false, strict || extend);
        match plain {
            Some(to) if through != Reg::A => {
                let size = if byte { self.work() } else { Size::Word };
                self.put(Word::Store(through), to, size);
            }
            _ => self.sta(out, k, w),
        }
        (self.extend, self.strict) = (extend, strict);
    }

    // --- the start and the end ------------------------------------------------------------------

    fn params(&mut self) {
        let sig = signature(self.cx.p, self.func, self.pre);
        let params = self.pre.f.params.clone();
        for (t, a) in params.iter().zip(&sig.params) {
            match a {
                Arrives::Reg(r) if self.pin(*t) == Some(*r) => {
                    self.plain(Word::Mark, Size::Either);
                    self.ins.last_mut().unwrap().pins.push((*t, true));
                }
                Arrives::Reg(r) => {
                    let to = self.home(*t, 0);
                    self.put(Word::Store(*r), to, Size::Word);
                }
                Arrives::Home(..) => {}
            }
        }
        for (t, a) in params.iter().zip(&sig.params) {
            if let Some(r) = self.pin(*t).filter(|r| *a != Arrives::Reg(*r)) {
                let from = self.home(*t, 0);
                self.put(Word::Load(r), from, Size::Word);
                self.gives(*t);
            }
        }
    }

    fn end(&mut self, block: usize, end: &ir::End) {
        match end {
            ir::End::Jump(to) => self.finish(End::Jump(*to)),
            ir::End::Branch { cond: c, yes, no } => {
                let mut c = *c;
                // a counter goes one over its last number, which a byte may not hold
                if let (Width::B1, Some(stop)) = (c.width, self.demand.widths.stops.get(&block)) {
                    let kept = c.a.temp().is_some_and(|t| self.demand.high[t.0 as usize]);
                    (c.width, c.b) = (if kept { Width::B2 } else { Width::B1 }, Value::Const(*stop));
                }
                self.operands(&[c.a, c.b]);
                self.test(&c, *yes, *no);
            }
            ir::End::Return(v) => {
                if let Some((v, w)) = v {
                    self.operands(&[*v]);
                    let ret = signature(self.cx.p, self.func, self.pre).ret;
                    let signed = self.cx.p.funcs[self.func].ret.as_ref().is_some_and(|ty| ty.is_signed());
                    if *w == Width::B4 && self.is_read(*v) {
                        if let Some(t) = self.both(*v, Reg::X) {
                            self.lda(Value::Temp(t), 0, Width::B2, Fit::Low);
                        }
                        return self.finish(End::Return);
                    }
                    // A is last, as others go through it
                    for (k, r) in ret.into_iter().enumerate().rev() {
                        self.load(r, *v, k as u32, *w, Fit::Clean(signed));
                    }
                    if !self.pending.is_empty() {
                        self.plain(Word::Mark, Size::Either);
                    }
                }
                self.finish(End::Return);
            }
        }
    }

    // --- comparisons ----------------------------------------------------------------------------

    /// Ends the block, going to `yes` if the comparison holds and to `no` if not.
    fn test(&mut self, c: &Cond, yes: usize, no: usize) {
        let w = c.width;
        let whole = w != Width::B1 || self.demand.whole(self.pre, c);
        let plan = plan(c.op, w, c.signed, c.b);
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
            return self.equal(a, b, w, (whole, c.signed), yes, no);
        }
        self.less(a, b, w, (whole, c.signed), yes, no);
    }

    fn is_pinned(&self, v: Value) -> bool {
        v.temp().is_some_and(|t| self.pin(t).is_some())
    }

    /// The width of a comparison, and what its sides need.
    fn compared(w: Width, (whole, signed): (bool, bool)) -> (Size, Fit) {
        match (w, whole) {
            (Width::B1, true) => (Size::Word, Fit::Raw(signed)),
            (Width::B1, false) => (Size::Byte, Fit::Low),
            _ => (Size::Word, Fit::Low),
        }
    }

    /// Compares one half.
    fn compare(&mut self, a: Value, b: Value, k: u32, w: Width, how: (bool, bool)) {
        let (size, fit) = Self::compared(w, how);
        let sign = if let Fit::Raw(s) = fit { Some(s) } else { None };
        let pin = a.temp().and_then(|t| Some((t, self.pin(t)?)));
        match pin {
            Some((t, r)) if r != Reg::A => {
                let (arg, byte, seen) = self.arg(b, k, w, sign);
                self.pending.push(t);
                if size != Size::Byte && !byte && matches!(arg, Arg::Imm(_) | Arg::Mem(Mem { index: None, .. })) {
                    self.put(Word::Compare(r), arg, Size::Word);
                } else {
                    self.plain(Word::Move(r, Reg::A), size);
                    self.lost(Reg::A);
                    self.put(Word::Compare(Reg::A), arg, if byte { Size::Byte } else { size });
                }
                self.ins.last_mut().unwrap().keep = seen;
            }
            _ => {
                // a copy of a pinned `b` comes before A is loaded
                self.unfold_pin(b);
                self.lda(a, k, w, fit);
                self.apply_as(Word::Compare(Reg::A), b, k, w, size, sign);
            }
        }
    }

    fn equal(&mut self, a: Value, b: Value, w: Width, how: (bool, bool), yes: usize, no: usize) {
        if b == Value::Const(0) && w == Width::B4 {
            self.lda(a, 0, w, Fit::Low);
            self.apply(Word::Ora, a, 1, w, Size::Word);
            return self.finish(End::Branch { cc: Cc::Eq, yes, no });
        }
        for k in 0..parts(w) {
            self.compare(a, b, k, w, how);
            if k + 1 < parts(w) {
                self.skip(Cc::Ne, no);
            }
        }
        self.finish(End::Branch { cc: Cc::Eq, yes, no });
    }

    /// Leaves the carry clear if `a < b`, for unsigned numbers and for signed ones against a constant.
    fn borrow(&mut self, a: Value, b: Value, w: Width, how: (bool, bool)) {
        let (size, fit) = Self::compared(w, how);
        let top = if w == Width::B1 { 0x80 } else { 0x8000 };
        for k in 0..parts(w) {
            let word = if k == 0 { Word::Compare(Reg::A) } else { Word::Sbc };
            match b {
                Value::Const(n) if how.1 && k + 1 == parts(w) => {
                    // with the sign the other way round, signed numbers are in the order of unsigned ones
                    self.lda(a, k, w, fit);
                    self.put(Word::Eor, Arg::num(top), size);
                    let n = half(n, k) ^ top;
                    self.put(word, Arg::num(if w == Width::B1 { n & 0xFF } else { n }), size);
                }
                _ if k == 0 => self.compare(a, b, k, w, how),
                _ => {
                    self.lda(a, k, w, fit);
                    self.apply(word, b, k, w, size);
                }
            }
        }
        self.in_a = None;
    }

    fn less(&mut self, a: Value, b: Value, w: Width, how: (bool, bool), yes: usize, no: usize) {
        let (size, fit) = Self::compared(w, how);
        if how.1 && b == Value::Const(0) {
            self.lda(a, parts(w) - 1, w, fit);
            self.put(Word::Compare(Reg::A), Arg::num(0), size);
            return self.finish(End::Branch { cc: Cc::Mi, yes, no });
        }
        if !how.1 || matches!(b, Value::Const(_)) {
            self.borrow(a, b, w, how);
            return self.finish(End::Branch { cc: Cc::Cc, yes, no });
        }
        self.unfold_pin(b);
        for k in 0..parts(w) {
            self.lda(a, k, w, fit);
            if w != Width::B4 {
                self.plain(Word::Sec, Size::Either);
            }
            let word = if k == 0 && w == Width::B4 { Word::Compare(Reg::A) } else { Word::Sbc };
            self.apply(word, b, k, w, size);
        }
        // the sign is wrong if it went out of range
        let over = self.label();
        let told = self.label();
        self.finish(End::Branch { cc: Cc::Vc, yes: told, no: over });
        self.start(over);
        self.put(Word::Eor, Arg::num(if w == Width::B1 { 0x80 } else { 0x8000 }), size);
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
            let whole = c.width != Width::B1 || self.demand.whole(self.pre, c);
            self.borrow(a, b, c.width, (whole, c.signed));
            let size = self.work();
            self.put(Word::Load(Reg::A), Arg::num(0), size);
            self.plain(Word::Rol, size);
            if plan.op == BinOp::Lt {
                self.put(Word::Eor, Arg::num(1), size);
            }
            return self.sta(out, 0, Width::B1);
        }
        let (yes, no, end) = (self.label(), self.label(), self.label());
        self.test(c, yes, no);
        let size = self.work();
        for (l, n) in [(yes, 1), (no, 0)] {
            self.start(l);
            self.put(Word::Load(Reg::A), Arg::num(n), size);
            self.finish(End::Jump(end));
        }
        self.start(end);
        self.sta(out, 0, Width::B1);
    }

    // --- operations -----------------------------------------------------------------------------

    fn op(&mut self, op: &Op) {
        let (p, pre) = (self.cx.p, self.pre);
        self.strict = self.demand.strict(p, pre, op);
        self.extend = self.demand.extends(p, pre, op);
        match op {
            Op::Bin { op, width, signed, dst, a, b } => self.binary(*op, *width, *signed, *dst, *a, *b),
            Op::MulWide { signed, dst, a, b } => {
                self.operands(&[*a, *b]);
                let out = self.out(*dst);
                for (v, part) in [(*a, 0), (*b, 1)] {
                    self.widen(v, Width::B2, Width::B4, *signed, |s, k| {
                        let to = s.math(part, k);
                        s.put(Word::Store(Reg::A), to, Size::Word);
                    });
                }
                self.routine(Routine::Multiply(4));
                self.result(out, 2, Width::B4);
            }
            Op::Neg { width: w, dst, a } => {
                self.operands(&[*a]);
                let out = self.out(*dst);
                self.unfold_pin(*a);
                self.plain(Word::Sec, Size::Either);
                let size = self.work_on(*w);
                for k in 0..parts(*w) {
                    self.put(Word::Load(Reg::A), Arg::num(0), size);
                    self.apply_as(Word::Sbc, *a, k, *w, size, Some(true));
                    self.sta(out, k, *w);
                }
            }
            Op::Not { width: w, dst, a } => {
                self.operands(&[*a]);
                let out = self.out(*dst);
                let (size, fit) = (self.work_on(*w), self.fit(true));
                for k in 0..parts(*w) {
                    self.lda(*a, k, *w, fit);
                    self.put(Word::Eor, Arg::num(0xFFFF), size);
                    self.sta(out, k, *w);
                }
            }
            Op::Copy { width: w, dst, a } => {
                self.operands(&[*a]);
                let out = self.out(*dst);
                // a counter starts with what it counts from, which its width may not tell
                let first = self.demand.widths.counts[dst.0 as usize].map(|c| c.0);
                if let (Width::B1, Some(n), Value::Const(_)) = (*w, first, a) {
                    return self.mov(out, Value::Const(n), 0, Width::B2);
                }
                (0..parts(*w)).for_each(|k| self.mov(out, *a, k, *w));
            }
            Op::Widen { from, to, signed, dst, a } => {
                self.operands(&[*a]);
                let out = self.out(*dst);
                self.widen(*a, *from, *to, *signed, |s, k| s.sta(out, k, *to));
            }
            Op::Fresh { dst } => {
                if self.pin(*dst).is_some() {
                    self.plain(Word::Mark, Size::Either);
                    self.ins.last_mut().unwrap().pins.push((*dst, true));
                }
            }
            Op::AddressOf { dst, place } => {
                self.operands(&[]);
                self.point(*dst, (place.base, place.index, place.offset));
            }
            Op::Load { width: w, dst, from } => {
                self.operands(&[]);
                let seen = self.pre.seen(from);
                let byte = *w == Width::B1 && !spills(from);
                let from = self.ready(from);
                let size = match *w {
                    Width::B1 if byte => Size::Byte,
                    Width::B1 => Size::Either,
                    _ => Size::Word,
                };
                for k in 0..parts(*w) {
                    let arg = self.at(from, k, *w, Way::Read);
                    let whole = size != Size::Byte && !self.extend;
                    let pin = self.pin(*dst).filter(|r| *r != Reg::A && loads(*r, arg) && whole);
                    self.put(Word::Load(pin.unwrap_or(Reg::A)), arg, size);
                    self.ins.last_mut().unwrap().keep = seen;
                    match pin {
                        Some(r) => {
                            self.gives(*dst);
                            self.lost(r);
                        }
                        None => self.sta(Out::Temp(*dst), k, *w),
                    }
                }
            }
            Op::Store { width: w, to, a } => {
                self.operands(&[*a]);
                let out = Out::Place(self.ready(to));
                if *w == Width::B4 && self.is_read(*a) {
                    // both halves are read before either is written
                    let high = [Reg::X, Reg::Y].into_iter().find(|r| self.is_free(*r)).unwrap_or(Reg::X);
                    if let Some(t) = self.both(*a, high) {
                        // A has the high half still
                        let high = self.scratch(Width::B2, RULES.any());
                        self.sta(Out::Temp(high), 0, Width::B2);
                        self.lda(Value::Temp(t), 0, Width::B2, Fit::Low);
                        self.sta(out, 0, *w);
                        self.lda(Value::Temp(high), 0, Width::B2, Fit::Low);
                        return self.sta(out, 1, *w);
                    }
                    self.sta(out, 0, *w);
                    let Out::Place(r) = out else { unreachable!("a store goes to memory") };
                    let to = self.at(r, 1, *w, Way::Write);
                    if to.plain() {
                        return self.put(Word::Store(high), to, Size::Word);
                    }
                    self.plain(Word::Move(high, Reg::A), Size::Word);
                    self.lost(Reg::A);
                    return self.put(Word::Store(Reg::A), to, Size::Word);
                }
                (0..parts(*w)).for_each(|k| self.mov(out, *a, k, *w));
            }
            Op::CopyMemory { to, from, len, .. } => {
                self.operands(&[]);
                self.copy(to, from, *len);
            }
            Op::Call { func, args, dst } => self.call(*func, args, *dst),
            Op::Asm { block, locals } => self.asm(*block, locals),
        }
    }

    /// True for a value that is read from memory where it is used.
    fn is_read(&self, v: Value) -> bool {
        v.temp().is_some_and(|t| self.folded(t).is_some())
    }

    /// Reads a long value from memory, the low half first, which goes to A, and the high one to `high`.
    /// Gives where the low half is if A was needed for the other.
    fn both(&mut self, v: Value, high: Reg) -> Option<Temp> {
        self.lda(v, 0, Width::B4, Fit::Low);
        let (arg, _, seen) = self.arg(v, 1, Width::B4, None);
        if loads(high, arg) {
            self.put(Word::Load(high), arg, Size::Word);
            self.ins.last_mut().unwrap().keep = seen;
            self.lost(high);
            return None;
        }
        let low = self.scratch(Width::B2, RULES.any());
        self.sta(Out::Temp(low), 0, Width::B2);
        self.put(Word::Load(Reg::A), arg, Size::Word);
        self.ins.last_mut().unwrap().keep = seen;
        self.plain(Word::Move(Reg::A, high), Size::Word);
        self.lost(high);
        self.in_a = None;
        Some(low)
    }

    /// Puts a pinned value in memory, before the registers are needed for something else.
    fn unfold_pin(&mut self, v: Value) {
        if let Some(t) = self.pre.inner(v).temp().filter(|t| self.pin(*t).is_some()) {
            self.unpinned(t);
        }
    }

    fn widen(&mut self, v: Value, from: Width, to: Width, signed: bool, mut store: impl FnMut(&mut Self, u32)) {
        self.lda(v, 0, from, Fit::Clean(signed));
        store(self, 0);
        if to == Width::B4 {
            if signed {
                self.sign();
            } else {
                self.put(Word::Load(Reg::A), Arg::num(0), Size::Word);
            }
            store(self, 1);
        }
        self.in_a = None;
    }

    fn sign(&mut self) {
        SIGN.iter().for_each(|(w, a)| self.put(w.clone(), *a, Size::Word));
    }

    fn math(&self, part: u8, k: u32) -> Arg {
        Arg::home(Home::Math(self.cx.levels[self.func], part), 2 * k)
    }

    fn routine(&mut self, r: Routine) {
        let level = self.cx.levels[self.func];
        let part = |n: u8, bytes: u32| (Home::Math(level, n), bytes);
        let (changes, reads, writes) = match r {
            Routine::Multiply(2) => (1, vec![part(0, 2), part(1, 2)], vec![part(0, 2), part(1, 2)]),
            Routine::Multiply(n) => (1, vec![part(0, n), part(1, n)], vec![part(0, n), part(1, n), part(2, n)]),
            Routine::DivideUnsigned(n) => (3, vec![part(0, n), part(1, n)], vec![part(0, n), part(1, n), part(2, n)]),
            Routine::DivideSigned(n) => {
                (3, vec![part(0, n), part(1, n)], vec![part(0, n), part(1, n), part(2, n), part(3, 4)])
            }
        };
        let gives = (r == Routine::Multiply(2)) as u8;
        let runs = Runs::Routine(level, r);
        let call = ins::Call { runs, takes: 0, gives, changes, reads, writes, funcs: Vec::new() };
        self.plain(Word::Call(Box::new(call)), Size::Word);
        self.in_a = None;
        self.index[0] = None;
    }

    fn result(&mut self, out: Out, part: u8, w: Width) {
        for k in 0..parts(w) {
            let from = self.math(part, k);
            let size = self.work_on(w);
            self.put(Word::Load(Reg::A), from, size);
            self.sta(out, k, w);
        }
    }

    fn binary(&mut self, op: BinOp, w: Width, signed: bool, dst: Temp, mut a: Value, mut b: Value) {
        self.operands(&[a, b]);
        let out = self.out(dst);
        if op.compares() {
            return self.truth(&Cond { op, width: w, signed, a, b }, out);
        }
        match op {
            BinOp::Mul | BinOp::Div | BinOp::Rem => {
                self.unfold_pin(a);
                self.unfold_pin(b);
                for (v, part) in [(a, 0), (b, 1)] {
                    for k in 0..parts(w) {
                        let fit = match op {
                            BinOp::Mul if self.strict => Fit::Raw(true),
                            // less is left to do for a byte without anything above it
                            BinOp::Mul => Fit::Clean(false),
                            _ => Fit::Clean(signed),
                        };
                        self.lda(v, k, w, fit);
                        let to = self.math(part, k);
                        self.put(Word::Store(Reg::A), to, Size::Word);
                    }
                }
                let bytes = 2 * parts(w);
                match op {
                    BinOp::Mul => {
                        self.routine(Routine::Multiply(bytes));
                        if bytes == 2 {
                            return self.sta(out, 0, w);
                        }
                        return self.result(out, 2, w);
                    }
                    _ if signed => self.routine(Routine::DivideSigned(bytes)),
                    _ => self.routine(Routine::DivideUnsigned(bytes)),
                }
                return self.result(out, if op == BinOp::Div { 0 } else { 2 }, w);
            }
            BinOp::Shl | BinOp::Shr => return self.shift(op, w, signed, dst, out, a, b),
            _ => {}
        }
        // one operand may be in A already
        let turns = op != BinOp::Sub && w != Width::B4;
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
            let mask = (1i64 << w.bits()) - 1;
            let n = n & mask;
            // 128 stays, as what it does above a byte is not the same the other way round
            let turned = n > (mask >> 1) + 1;
            let less = (op == BinOp::Sub) != turned;
            let n = if turned { mask + 1 - n } else { n };
            if self.step(less, n, w, dst, out, a) {
                self.in_a = None;
                return;
            }
            return self.sum(if less { BinOp::Sub } else { BinOp::Add }, w, out, a, Value::Const(n));
        }
        if let BinOp::Add | BinOp::Sub = op {
            return self.sum(op, w, out, a, b);
        }
        self.unfold_pin(b);
        let word = match op {
            BinOp::And => Word::And,
            BinOp::Or => Word::Ora,
            _ => Word::Eor,
        };
        let (size, fit) = (self.work_on(w), self.fit(false));
        let b = self.separate(b, w);
        for k in 0..parts(w) {
            let n = if let Value::Const(n) = self.part(b, k, w).0 { Some(half(n, k)) } else { None };
            let n = if w == Width::B1 { None } else { n };
            // memory is read even if nothing comes of it
            if (op, n) == (BinOp::And, Some(0)) && !self.is_read(a) && self.zero(out, k, w) {
                continue;
            }
            self.lda(a, k, w, fit);
            match (op, n) {
                (BinOp::And, Some(0xFFFF)) | (BinOp::Or | BinOp::Xor, Some(0)) => {}
                (BinOp::And, Some(0)) => self.put(Word::Load(Reg::A), Arg::num(0), Size::Word),
                _ => self.apply(word.clone(), b, k, w, size),
            }
            self.sta(out, k, w);
        }
    }

    /// A byte of memory that is read on its own can't take part in work on words: it is read first. What it
    /// goes with is never read from memory then, as nothing would be known of the result. Gives what to use.
    fn separate(&mut self, b: Value, w: Width) -> Value {
        let alone = b.temp().and_then(|t| self.folded(t)).is_some_and(|p| !spills(&p));
        if !(self.strict && w == Width::B1 && alone) {
            return b;
        }
        let copy = self.scratch(Width::B2, RULES.any());
        self.lda(b, 0, w, Fit::Low);
        self.sta(Out::Temp(copy), 0, Width::B2);
        Value::Temp(copy)
    }

    fn sum(&mut self, op: BinOp, w: Width, out: Out, a: Value, b: Value) {
        self.unfold_pin(b);
        if let (BinOp::Add, Some(_), Out::Temp(t)) = (op, self.narrow(b), out) {
            // the half above only changes by the carry
            if a == Value::Temp(t) && w == Width::B4 {
                self.lda(a, 0, w, Fit::Low);
                self.plain(Word::Clc, Size::Either);
                self.apply(Word::Adc, b, 0, w, Size::Word);
                self.sta(out, 0, w);
                let done = self.label();
                self.skip(Cc::Cc, done);
                let to = self.home(t, 1);
                self.put(Word::Inc, to, Size::Word);
                return self.meet(done);
            }
        }
        let (start, word) = if op == BinOp::Add { (Word::Clc, Word::Adc) } else { (Word::Sec, Word::Sbc) };
        let (size, fit) = (self.work_on(w), self.fit(true));
        let mut going = false;
        let in_a = self.pre.inner(b).temp().filter(|t| self.in_a == Some(*t) && self.folded(*t).is_none());
        for k in 0..parts(w) {
            if let (0, BinOp::Add, Some(t), Width::B4) = (k, op, in_a, w) {
                // the other way round, as this one is there already
                let from = self.home(t, 0);
                self.put(Word::Load(Reg::A), from, Size::Word);
                self.plain(Word::Clc, Size::Either);
                self.apply(Word::Adc, a, 0, w, Size::Word);
                self.sta(out, 0, w);
                going = true;
                continue;
            }
            self.lda(a, k, w, fit);
            match b {
                // low halves of 0 change nothing
                Value::Const(n) if !going && half(n, k) == 0 => {}
                Value::Const(1) if w != Width::B4 => {
                    self.plain(if op == BinOp::Add { Word::Up(Reg::A) } else { Word::Down(Reg::A) }, size);
                }
                _ => {
                    if !going {
                        self.plain(start.clone(), Size::Either);
                    }
                    self.apply_as(word.clone(), b, k, w, size, Some(true));
                    going = true;
                }
            }
            self.sta(out, k, w);
        }
    }

    /// Where a result takes the place of its operand: the operands for changing it there.
    fn in_place(&self, dst: Temp, a: Value) -> Option<Ready> {
        let t = a.temp()?;
        match (self.folded(t), self.pre.sunk.get(dst.0 as usize).copied().flatten()) {
            (Some(from), Some(to)) if from == to && own(&to) => {
                self.readies.iter().find(|r| r.0 == t).map(|r| r.1).filter(|r| self.can_change(r))
            }
            (None, None) if t == dst && self.pin(t).is_none() && !self.extend => {
                Some(Ready::Direct(Base::Home(Home::Temp(self.func, t.0)), 0, false))
            }
            _ => None,
        }
    }

    fn can_change(&self, r: &Ready) -> bool {
        match r {
            Ready::Direct(_, _, far) => !far,
            Ready::Indexed(_, _, i, far) => !far && (self.pin(*i) == Some(Reg::X) || self.is_free(Reg::X)),
            _ => false,
        }
    }

    fn change(&mut self, word: Word, r: Ready, k: u32, w: Width) {
        let arg = self.at(r, k, w, Way::Change);
        let ours = matches!(r, Ready::Direct(Base::Home(Home::Temp(..)), ..));
        let size = match w {
            Width::B1 if ours => self.work(),
            Width::B1 => Size::Byte,
            _ => Size::Word,
        };
        self.put(word, arg, size);
    }

    /// Adds or takes away a small number where it is, if that is shorter.
    fn step(&mut self, less: bool, n: i64, w: Width, dst: Temp, out: Out, a: Value) -> bool {
        // in X or Y
        if let (Out::Temp(t), Value::Temp(from), false) = (out, a, self.extend) {
            if let Some(r @ (Reg::X | Reg::Y)) = self.pin(t) {
                if from == t && n <= 4 {
                    for _ in 0..n {
                        self.pending.push(t);
                        self.plain(if less { Word::Down(r) } else { Word::Up(r) }, Size::Word);
                        self.gives(t);
                    }
                    self.lost(r);
                    return true;
                }
            }
        }
        let Some(place) = self.in_place(dst, a) else { return false };
        if w != Width::B4 {
            if n == 1 {
                self.change(if less { Word::Dec } else { Word::Inc }, place, 0, w);
            }
            return n == 1;
        }
        let done = self.label();
        if n == 1 && !less {
            self.change(Word::Inc, place, 0, w);
            self.skip(Cc::Ne, done);
            self.change(Word::Inc, place, 1, w);
            self.meet(done);
            return true;
        }
        // these leave out a half that stays as it is, or read one twice
        if !matches!(out, Out::Temp(_)) || n > 0xFFFF {
            return false;
        }
        self.lda(a, 0, w, Fit::Low);
        if n == 1 {
            self.put(Word::Compare(Reg::A), Arg::num(0), Size::Word);
            self.skip(Cc::Ne, done);
            self.change(Word::Dec, place, 1, w);
            self.meet(done);
            self.change(Word::Dec, place, 0, w);
            return true;
        }
        self.plain(if less { Word::Sec } else { Word::Clc }, Size::Either);
        self.put(if less { Word::Sbc } else { Word::Adc }, Arg::num(n as u16), Size::Word);
        self.sta(out, 0, w);
        self.skip(if less { Cc::Cs } else { Cc::Cc }, done);
        self.change(if less { Word::Dec } else { Word::Inc }, place, 1, w);
        self.meet(done);
        true
    }

    // --- shifts ---------------------------------------------------------------------------------

    /// The width of a shift and what it needs: a byte is shifted to the right on its own, or extended.
    fn shifting(&self, left: bool, w: Width, signed: bool) -> (Size, Fit) {
        match (w, left) {
            (Width::B1, true) => (self.work(), self.fit(true)),
            (Width::B1, false) if self.strict => (Size::Word, Fit::Clean(signed)),
            (Width::B1, false) => (Size::Byte, Fit::Low),
            _ => (Size::Word, Fit::Low),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shift(&mut self, op: BinOp, w: Width, signed: bool, dst: Temp, out: Out, a: Value, b: Value) {
        let left = op == BinOp::Shl;
        if let Value::Const(n) = b {
            let n = n as u32;
            if w != Width::B4 {
                return self.shift_word(left, signed, n, w, dst, out, a);
            }
            return self.shift_long(left, signed, n, dst, a);
        }
        // the count comes first, as the result may go over it, and reading the value may need a register
        let placed = a.temp().and_then(|t| self.readies.iter().find(|r| r.0 == t));
        let needs = placed.is_some_and(|r| !matches!(r.1, Ready::Direct(..)));
        let free: Vec<Reg> = [Reg::X, Reg::Y].into_iter().filter(|r| self.is_free(*r)).collect();
        let (size, fit) = self.shifting(left, w, signed);
        let long = w == Width::B4;
        let count = match free[..] {
            [r, ..] if !needs => {
                self.load(r, b, 0, w, Fit::Clean(false));
                self.busy |= r.bit();
                Err(r)
            }
            _ => {
                let c = self.scratch(Width::B2, RULES.any());
                self.lda(b, 0, w, Fit::Clean(false));
                self.sta(Out::Temp(c), 0, Width::B2);
                Ok(c)
            }
        };
        let first = if left { 0 } else { parts(w) - 1 };
        if long {
            self.mov(Out::Temp(dst), a, 1 - first, w);
        }
        self.lda(a, first, w, fit);
        self.in_a = None;
        let (turn, end) = (self.label(), self.label());
        self.depth += 1;
        match count {
            Err(r) => self.put(Word::Compare(r), Arg::num(0), Size::Word),
            Ok(c) => {
                // A holds a part of the value
                let c = self.home(c, 0);
                self.put(Word::Inc, c, Size::Word);
                self.put(Word::Dec, c, Size::Word);
            }
        }
        self.finish(End::Branch { cc: Cc::Eq, yes: end, no: turn });
        self.start(turn);
        self.shift_once(left, signed, long.then_some(dst), size);
        match count {
            Err(r) => self.plain(Word::Down(r), Size::Word),
            Ok(c) => {
                let c = self.home(c, 0);
                self.put(Word::Dec, c, Size::Word);
            }
        }
        self.finish(End::Branch { cc: Cc::Ne, yes: turn, no: end });
        self.depth -= 1;
        self.start(end);
        self.sta(if long { Out::Temp(dst) } else { out }, first, w);
    }

    /// Shifts A by one, and on into the other half of a long value, which is in `dst`.
    fn shift_once(&mut self, left: bool, signed: bool, dst: Option<Temp>, size: Size) {
        if left {
            self.plain(Word::Asl, size);
        } else if signed {
            self.put(Word::Compare(Reg::A), Arg::num(if size == Size::Byte { 0x80 } else { 0x8000 }), size);
            self.plain(Word::Ror, size);
        } else {
            self.plain(Word::Lsr, size);
        }
        if let Some(t) = dst {
            let to = self.home(t, left as u32);
            self.put(if left { Word::Rol } else { Word::Ror }, to, Size::Word);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shift_word(&mut self, left: bool, signed: bool, n: u32, w: Width, dst: Temp, out: Out, a: Value) {
        let (size, fit) = self.shifting(left, w, signed);
        let plain = w != Width::B1 || left || size == Size::Byte && matches!(out, Out::Place(_));
        if let (true, 1, false, Some(place)) = (plain, n, signed && !left, self.in_place(dst, a)) {
            return self.change(if left { Word::Asl } else { Word::Lsr }, place, 0, w);
        }
        self.lda(a, 0, w, fit);
        self.in_a = None;
        let byte = w == Width::B1;
        match (left, signed) {
            (false, true) if size == Size::Byte && n == 7 => {
                SIGN.iter().for_each(|(word, arg)| self.put(word.clone(), *arg, Size::Byte))
            }
            (false, false) if size == Size::Byte && n == 7 => {
                self.plain(Word::Asl, size);
                self.put(Word::Load(Reg::A), Arg::num(0), size);
                self.plain(Word::Rol, size);
            }
            (true, _) if !byte && n == 15 => {
                self.plain(Word::Lsr, size);
                self.put(Word::Load(Reg::A), Arg::num(0), size);
                self.plain(Word::Ror, size);
            }
            (false, false) if !byte && n == 15 => {
                self.plain(Word::Asl, size);
                self.put(Word::Load(Reg::A), Arg::num(0), size);
                self.plain(Word::Rol, size);
            }
            (false, true) if !byte && n == 15 => self.sign(),
            _ if !byte && n >= 8 => self.shift_far(left, signed, n),
            _ => (0..n).for_each(|_| self.shift_once(left, signed, None, size)),
        }
        self.sta(out, 0, w);
    }

    /// Shifts the word in A by 8 or more, with its halves changing places.
    fn shift_far(&mut self, left: bool, signed: bool, n: u32) {
        self.plain(Word::Swap, Size::Word);
        if left {
            self.put(Word::And, Arg::num(0xFF00), Size::Word);
        } else {
            self.extended(signed);
        }
        (8..n).for_each(|_| self.shift_once(left, signed, None, Size::Word));
    }

    fn shift_long(&mut self, left: bool, signed: bool, n: u32, dst: Temp, a: Value) {
        let w = Width::B4;
        let out = Out::Temp(dst);
        if n >= 16 {
            // one half moves to the other
            let (to, from) = if left { (1, 0) } else { (0, 1) };
            self.lda(a, from, w, Fit::Low);
            let rest = n - 16;
            match (left, signed, rest) {
                (false, true, 15) => self.sign(),
                _ if rest >= 8 => self.shift_far(left, signed, rest),
                _ => (0..rest).for_each(|_| self.shift_once(left, signed, None, Size::Word)),
            }
            self.sta(out, to, w);
            if !left && signed {
                self.sign();
                self.sta(out, 1, w);
            } else {
                self.mov(out, Value::Const(0), from, w);
            }
            return;
        }
        let (first, other) = if left { (0, 1) } else { (1, 0) };
        let mut rest = n;
        let mut a = a;
        if n >= 8 {
            // a byte moves from each half to the next
            let half = self.scratch(Width::B2, RULES.any());
            let to = self.home(half, 0);
            let (near, over) = if left { (0xFF00u16, 0x00FF) } else { (0x00FF, 0xFF00) };
            self.lda(a, other, w, Fit::Low);
            self.plain(Word::Swap, Size::Word);
            self.put(Word::And, Arg::num(near), Size::Word);
            self.put(Word::Store(Reg::A), to, Size::Word);
            self.lda(a, first, w, Fit::Low);
            self.plain(Word::Swap, Size::Word);
            let all = self.scratch(Width::B2, RULES.any());
            let whole = self.home(all, 0);
            self.put(Word::Store(Reg::A), whole, Size::Word);
            self.put(Word::And, Arg::num(over), Size::Word);
            self.put(Word::Ora, to, Size::Word);
            self.sta(out, other, w);
            self.put(Word::Load(Reg::A), whole, Size::Word);
            if left {
                self.put(Word::And, Arg::num(0xFF00), Size::Word);
            } else {
                self.extended(signed);
            }
            self.sta(out, first, w);
            rest -= 8;
            a = Value::Temp(dst);
        }
        if rest == 0 {
            return;
        }
        if a != Value::Temp(dst) {
            self.mov(out, a, other, w);
        }
        self.lda(a, first, w, Fit::Low);
        self.in_a = None;
        let free = [Reg::X, Reg::Y].into_iter().find(|r| self.is_free(*r));
        match free {
            Some(r) if rest > 4 => {
                self.put(Word::Load(r), Arg::num(rest as u16), Size::Word);
                self.lost(r);
                let (turn, end) = (self.label(), self.label());
                self.depth += 1;
                self.meet(turn);
                self.shift_once(left, signed, Some(dst), Size::Word);
                self.plain(Word::Down(r), Size::Word);
                self.finish(End::Branch { cc: Cc::Ne, yes: turn, no: end });
                self.depth -= 1;
                self.start(end);
            }
            _ => (0..rest).for_each(|_| self.shift_once(left, signed, Some(dst), Size::Word)),
        }
        self.sta(out, first, w);
    }

    // --- larger things --------------------------------------------------------------------------

    fn copy(&mut self, to: &Place, from: &Place, len: u32) {
        let seen = self.pre.seen(from);
        let (words, odd) = (len / 2, len % 2 == 1);
        if len <= 8 {
            let (from, to) = (self.ready(from), self.ready(to));
            let indexed = |r: &Ready| matches!(r, Ready::ThroughIndexed(..));
            if !indexed(&from) && !indexed(&to) {
                for k in 0..words + odd as u32 {
                    let w = if k < words { Width::B4 } else { Width::B1 };
                    let size = if k < words { Size::Word } else { Size::Byte };
                    let arg = self.at(from, k, w, Way::Read);
                    self.put(Word::Load(Reg::A), arg, size);
                    self.ins.last_mut().unwrap().keep = seen;
                    let arg = self.at(to, k, w, Way::Write);
                    self.put(Word::Store(Reg::A), arg, size);
                }
                self.in_a = None;
                return;
            }
        }
        let bank = |s: &Self, p: &Place| match p.base {
            ir::Base::Pointer(_) if s.is_far(p.base, 0) => Err(()),
            ir::Base::Symbol(x) if s.cx.p.is_far(x) => Ok(Some(Address::Symbol(x.into(), 0))),
            ir::Base::Fixed if p.offset > 0xFFFF => Err(()),
            _ => Ok(None),
        };
        if let (Ok(source), Ok(dest)) = (bank(self, from), bank(self, to)) {
            // the addresses are worked out first, as that takes A
            let mut sides = Vec::new();
            for p in [from, to] {
                sides.push(match (p.base, p.index, p.offset) {
                    (ir::Base::Pointer(t), None, 0) => Ok(self.unpinned(t)),
                    (base, None, n) if !matches!(base, ir::Base::Pointer(_)) => Err(self.address(base, n, 0)),
                    (base, i, n) => {
                        let q = self.scratch(Width::B2, RULES.any());
                        self.point(q, (base, i, n));
                        Ok(q)
                    }
                });
            }
            for (r, side) in [Reg::X, Reg::Y].into_iter().zip(sides) {
                let arg = side.map_or_else(Arg::Imm, |t| self.home(t, 0));
                self.put(Word::Load(r), arg, Size::Word);
            }
            self.put(Word::Load(Reg::A), Arg::num((len - 1) as u16), Size::Word);
            self.plain(Word::Copy { from: source, to: dest }, Size::Word);
            self.index = [None; 2];
            self.in_a = None;
            return;
        }
        // a bank that only the running program knows: a loop through pointers
        let side = |s: &mut Self, p: &Place| {
            if let (ir::Base::Pointer(t), None, 0) = (p.base, p.index, p.offset) {
                return s.unpinned(t);
            }
            let q = s.scratch(if s.is_far(p.base, p.offset) { Width::B4 } else { Width::B2 }, RULES.any());
            s.point(q, (p.base, p.index, p.offset));
            q
        };
        let sides = [side(self, from), side(self, to)].map(|t| {
            let home = Home::Temp(self.func, t.0);
            if self.widths[t.0 as usize] == Width::B4 {
                Arg::Far(home, true)
            } else {
                Arg::Near(home, true)
            }
        });
        let one = |s: &mut Self, size: Size| {
            s.put(Word::Load(Reg::A), sides[0], size);
            s.ins.last_mut().unwrap().keep = seen;
            s.put(Word::Store(Reg::A), sides[1], size);
        };
        self.index = [None; 2];
        self.put(Word::Load(Reg::Y), Arg::num(0), Size::Word);
        if words > 0 {
            self.depth += 1;
            let (turn, next) = (self.label(), self.label());
            self.meet(turn);
            one(self, Size::Word);
            self.plain(Word::Up(Reg::Y), Size::Word);
            self.plain(Word::Up(Reg::Y), Size::Word);
            self.put(Word::Compare(Reg::Y), Arg::num((2 * words) as u16), Size::Word);
            self.finish(End::Branch { cc: Cc::Ne, yes: turn, no: next });
            self.depth -= 1;
            self.start(next);
        }
        if odd {
            one(self, Size::Byte);
        }
        self.in_a = None;
    }

    fn call(&mut self, func: usize, args: &[(Value, Width)], dst: Option<Temp>) {
        let cx = self.cx;
        let list: Vec<Value> = args.iter().map(|a| a.0).collect();
        self.operands(&list);
        let callee = cx.prepared[func].as_ref().expect("a function that is used");
        let sig = signature(cx.p, func, callee);
        let signs: Vec<Fit> = cx.p.funcs[func].locals.iter().map(|l| Fit::Clean(l.ty.is_signed())).collect();
        // pinned locals step aside, as the registers fill up
        args.iter().for_each(|a| self.unfold_pin(a.0));
        let mut reads = Vec::new();
        let mut takes = 0;
        let value = |s: &Self, v: Value| match v {
            Value::Temp(t) => Value::Temp(s.copies.iter().find(|c| c.0 == t).map_or(t, |c| c.1)),
            v => v,
        };
        for (((v, w), a), fit) in args.iter().zip(&sig.params).zip(&signs) {
            let Arrives::Home(h, bytes) = a else { continue };
            let v = value(self, *v);
            for k in 0..parts(*w) {
                self.lda(v, k, *w, *fit);
                self.put(Word::Store(Reg::A), Arg::home(*h, 2 * k), Size::Word);
            }
            reads.push((*h, *bytes));
        }
        for wanted in [Reg::Y, Reg::X, Reg::A] {
            let all = args.iter().zip(&sig.params).zip(&signs);
            for (((v, w), _), fit) in all.filter(|x| *x.0 .1 == Arrives::Reg(wanted)) {
                let v = value(self, *v);
                self.load(wanted, v, 0, *w, *fit);
                takes |= wanted.bit();
            }
        }
        let gives = sig.ret.iter().fold(0, |m, r| m | r.bit());
        let changes = cx.changes[func] | gives;
        let writes = Vec::new();
        let call = ins::Call { runs: Runs::Func(func), takes, gives, changes, reads, writes, funcs: vec![func] };
        self.plain(Word::Call(Box::new(call)), Size::Word);
        self.index = [None; 2];
        self.in_a = None;
        let Some(dst) = dst else { return };
        if self.extend {
            // it comes back extended, if not as it is wanted here
            if sig.ret[0] != Reg::A {
                self.plain(Word::Move(sig.ret[0], Reg::A), Size::Word);
            }
            return self.sta(Out::Temp(dst), 0, Width::B1);
        }
        for (k, r) in sig.ret.iter().enumerate() {
            match self.pin(dst) {
                Some(pin) if pin == *r => self.gives(dst),
                Some(pin) => {
                    self.plain(Word::Move(*r, pin), Size::Word);
                    self.gives(dst);
                }
                None => {
                    let to = self.home(dst, k as u32);
                    self.put(Word::Store(*r), to, Size::Word);
                    if *r == Reg::A && sig.ret.len() == 1 {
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
            if let crate::hir::AsmName::Value(crate::hir::Value::Address(Symbol::Func(f), _)) = name {
                if self.cx.p.funcs[*f].vector.is_none() {
                    call.funcs.push(*f);
                }
            }
        }
        self.plain(Word::Call(Box::new(call)), Size::Word);
        self.ins.last_mut().unwrap().pins = pins;
        self.index = [None; 2];
        self.in_a = None;
        self.pointers.clear();
    }
}
