//! Chooses instructions for three-address code whose values have their places. What A and HL hold is kept in
//! mind, so that most values never go there and back.

use super::alloc::{self, Loc, Signature};
use super::ins::*;
use super::runtime::Routine as Own;
use crate::ast::BinOp;
use crate::backend::accumulator::prepare::plan;
use crate::hir::{self, AsmName, Program, Symbol};
use crate::ir::{self, Base, Cond, Function, Op, Place, Temp, Value, Width};
use crate::opt::Set;
use necroassembler::Span;
use std::collections::BTreeSet;

pub struct Context<'a> {
    pub p: &'a Program,
    /// Of the functions compiled so far: which of B to E each changes, and how it is called.
    pub changes: &'a [u16],
    pub signatures: &'a [Option<Signature>],
    pub levels: &'a [u8],
}

impl Context<'_> {
    pub fn signature(&self, f: usize) -> &Signature {
        self.signatures[f].as_ref().expect("a function comes after those it calls")
    }
}

/// An address made of a base, an index and a number, which HL can hold.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sum {
    base: Start,
    index: Option<(Temp, Width)>,
    offset: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    Number,
    At(At),
    Temp(Temp),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Byte {
    Of(Temp, u32),
    Num(u8),
}

/// What is known of the registers that hold nothing for long.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Known {
    a: Option<Byte>,
    hl: Option<Sum>,
    /// The zero flag says whether this register is zero.
    zero: Option<R>,
}

/// Where an operation leaves the bytes of 16 bits as it gets them in A.
#[derive(Clone, Copy, PartialEq)]
enum Out {
    Pair(Pair),
    Memory,
}

/// How to get to the first byte of something.
enum Way {
    /// Each byte by its address.
    Direct(At),
    /// One byte, through BC or DE.
    Pair(Pair),
    /// HL has the address.
    Hl,
}

pub struct Select<'a> {
    cx: &'a Context<'a>,
    f: &'a Function,
    loc: Vec<Loc>,
    after: Vec<Vec<Set>>,
    out: Vec<Ins>,
    span: Span,
    known: Known,
    at: (usize, usize),
    pub routines: BTreeSet<(u8, Own)>,
}

/// The code of a function, and the routines it runs with their levels.
pub fn select(cx: &Context, f: &Function, loc: Vec<Loc>, after: Vec<Vec<Set>>) -> (Code, BTreeSet<(u8, Own)>) {
    let mut s = Select {
        cx,
        f,
        loc,
        after,
        out: Vec::new(),
        span: Span::default(),
        known: Known::default(),
        at: (0, 0),
        routines: BTreeSet::new(),
    };
    let result = cx.signature(f.func);
    let bytes = result.width.filter(|w| *w == Width::B4).map_or(0, Width::bytes);
    let gives = match (result.width, result.ret.0) {
        (_, Some(l)) => l.bits(),
        (Some(Width::B1), _) => R::A.bit(),
        (Some(Width::B2), _) => Pair::HL.bits(),
        _ => 0,
    };
    let mut code = Code { func: f.func, blocks: Vec::new(), gives: gives as u8, result: bytes };
    let mut ways: Vec<Vec<usize>> = vec![Vec::new(); f.blocks.len()];
    f.blocks.iter().enumerate().for_each(|(i, b)| b.end.next().for_each(|n| ways[n].push(i)));
    let mut left: Vec<Known> = Vec::new();
    for (i, b) in f.blocks.iter().enumerate() {
        s.known = match ways[i][..] {
            [from] if i != 0 && from < i => left[from],
            _ => Known::default(),
        };
        let block = s.block(i, b);
        left.push(s.known);
        code.blocks.push(block);
    }
    (code, s.routines)
}

fn low(n: i64, k: u32) -> u8 {
    (n >> (8 * k)) as u8
}

fn wrap16(n: i64) -> i64 {
    n & 0xFFFF
}

const A: Arg = Arg::R(R::A);

fn num(n: u8) -> Arg {
    Arg::Imm(Imm::Num(n))
}

impl Select<'_> {
    // --- instructions ---------------------------------------------------------------------------

    fn ins(&mut self, word: Word) {
        self.ins_with(word, false, None)
    }

    fn ins_with(&mut self, word: Word, keep: bool, home: Option<(Home, u32)>) {
        let ins = Ins { word, span: self.span, keep, home };
        let (_, writes) = ins.effects();
        if writes & R::A.bit() != 0 {
            self.known.a = None;
        }
        if writes & Pair::HL.bits() != 0 {
            self.known.hl = None;
        }
        if writes & Z != 0 {
            self.known.zero = match &ins.word {
                Word::Alu(op, _) if *op != Alu::Cp => Some(R::A),
                Word::Inc(Arg::R(r)) | Word::Dec(Arg::R(r)) => Some(*r),
                _ => None,
            };
        } else if self.known.zero.is_some_and(|r| writes & r.bit() != 0) {
            self.known.zero = None;
        }
        self.out.push(ins);
    }

    /// To a register from anywhere, through A where that is the only way.
    fn ld(&mut self, to: R, from: Arg) {
        if from == Arg::R(to) {
            return;
        }
        if to != R::A && matches!(from, Arg::Mem(_) | Arg::Pair(_) | Arg::HlUp) {
            self.ins(Word::Ld(A, from));
            self.ins(Word::Ld(Arg::R(to), A));
        } else {
            self.ins(Word::Ld(Arg::R(to), from));
        }
    }

    fn alu(&mut self, op: Alu, x: Arg) {
        self.ins(Word::Alu(op, x));
    }

    // --- values ---------------------------------------------------------------------------------

    fn home(&self, t: Temp) -> Home {
        Home::Temp(self.f.func, t.0)
    }

    fn holds_in_hl(&self, v: Value) -> bool {
        let Value::Temp(t) = v else { return false };
        self.known.hl == Some(Sum { base: Start::Temp(t), index: None, offset: 0 })
    }

    /// A byte of a value where it is now, A aside.
    fn byte(&self, v: Value, k: u32) -> Arg {
        match v {
            Value::Const(n) => num(low(n, k)),
            Value::Addr(s, n) => match k {
                0 => Arg::Imm(Imm::Low(At::Symbol(s.into(), n))),
                1 => Arg::Imm(Imm::High(At::Symbol(s.into(), n))),
                _ => num(0),
            },
            Value::Temp(t) => match self.loc[t.0 as usize] {
                Loc::R(r) => Arg::R(r),
                Loc::Pair(p) => Arg::R(p.byte(k)),
                _ if k < 2 && self.holds_in_hl(v) => Arg::R(Pair::HL.byte(k)),
                _ => Arg::Mem(At::Home(self.home(t), k as i64)),
            },
        }
    }

    fn in_a(&self, v: Value, k: u32) -> bool {
        match (v, self.known.a) {
            (Value::Temp(t), Some(Byte::Of(u, j))) => t == u && j == k,
            (Value::Const(n), Some(Byte::Num(m))) => low(n, k) == m,
            _ => false,
        }
    }

    fn load_a(&mut self, v: Value, k: u32) {
        if self.in_a(v, k) {
            return;
        }
        let from = self.byte(v, k);
        self.ld(R::A, from);
        self.known.a = match v {
            Value::Temp(t) => Some(Byte::Of(t, k)),
            Value::Const(n) => Some(Byte::Num(low(n, k))),
            _ => None,
        };
    }

    /// Puts a byte in A whose place was found earlier.
    fn take(&mut self, from: Arg) {
        match (from, self.known.a) {
            (Arg::Imm(Imm::Num(n)), Some(Byte::Num(m))) if n == m => {}
            (Arg::Mem(At::Home(Home::Temp(f, t), k)), Some(Byte::Of(u, j)))
                if f == self.f.func && u.0 == t && j as i64 == k => {}
            _ => {
                self.ld(R::A, from);
                if let Arg::Imm(Imm::Num(n)) = from {
                    self.known.a = Some(Byte::Num(n));
                }
            }
        }
    }

    /// A temporary gets a new value.
    fn def(&mut self, t: Temp) {
        if matches!(self.known.a, Some(Byte::Of(u, _)) if u == t) {
            self.known.a = None;
        }
        let uses = |s: Sum| s.base == Start::Temp(t) || s.index.is_some_and(|i| i.0 == t);
        if self.known.hl.is_some_and(uses) {
            self.known.hl = None;
        }
    }

    /// A is byte `k` of a temporary from here on.
    fn put(&mut self, t: Temp, k: u32) {
        match self.loc[t.0 as usize] {
            Loc::None => {}
            Loc::R(r) => self.ins(Word::Ld(Arg::R(r), A)),
            Loc::Pair(p) => self.ins(Word::Ld(Arg::R(p.byte(k)), A)),
            Loc::Memory => {
                let at = At::Home(self.home(t), k as i64);
                self.ins(Word::Ld(Arg::Mem(at), A));
            }
        }
        self.known.a = Some(Byte::Of(t, k));
    }

    fn give8(&mut self, dst: Temp) {
        self.def(dst);
        self.put(dst, 0);
    }

    /// HL is a temporary of 16 bits from here on.
    fn give16(&mut self, dst: Temp) {
        self.def(dst);
        match self.loc[dst.0 as usize] {
            Loc::Pair(p) => {
                self.ld(p.byte(0), Arg::R(R::L));
                self.ld(p.byte(1), Arg::R(R::H));
            }
            Loc::Memory => {
                for k in 0..2 {
                    self.ld(R::A, Arg::R(Pair::HL.byte(k)));
                    self.put(dst, k);
                }
            }
            _ => {}
        }
        self.known.hl = Some(Sum { base: Start::Temp(dst), index: None, offset: 0 });
    }

    /// Where the bytes of a result go as they come.
    fn out16(&self, dst: Temp) -> Out {
        match self.loc[dst.0 as usize] {
            Loc::Pair(p) => Out::Pair(p),
            Loc::Memory if !self.wants_hl(dst) => Out::Memory,
            _ => Out::Pair(Pair::HL),
        }
    }

    fn put16(&mut self, out: Out, dst: Temp, k: u32) {
        match out {
            Out::Pair(p) => self.ins(Word::Ld(Arg::R(p.byte(k)), A)),
            Out::Memory => {
                let at = At::Home(self.home(dst), k as i64);
                self.ins(Word::Ld(Arg::Mem(at), A));
            }
        }
    }

    fn done16(&mut self, out: Out, dst: Temp) {
        let a = self.known.a;
        self.def(dst);
        if out == Out::Pair(Pair::HL) {
            self.give16(dst);
        } else if let Some(Byte::Num(_)) = a {
            self.known.a = a;
        }
    }

    /// True if a value is only used by the next operation, where it is best found in HL.
    fn wants_hl(&self, t: Temp) -> bool {
        let (i, k) = self.at;
        let b = &self.f.blocks[i];
        if k >= b.ins.len() {
            return false;
        }
        match b.ins.get(k + 1) {
            Some(next) => {
                let again = next.op.defs().contains(&t);
                if self.after[i][k + 1].has(t.0 as usize) && !again || !next.op.uses().contains(&t) {
                    return false;
                }
                match &next.op {
                    // the address needs HL itself
                    Op::Store { to, a, .. } if *a == Value::Temp(t) => {
                        to.index.is_none() && !matches!(to.base, Base::Pointer(_))
                    }
                    _ => true,
                }
            }
            None => b.end.uses().any(|u| u == t),
        }
    }

    /// A value of 16 bits in HL.
    fn to_hl(&mut self, v: Value) {
        match v {
            Value::Const(n) => self.sum(Sum { base: Start::Number, index: None, offset: wrap16(n) }),
            Value::Addr(s, n) => self.sum(Sum { base: Start::At(At::Symbol(s.into(), 0)), index: None, offset: n }),
            Value::Temp(t) => self.sum(Sum { base: Start::Temp(t), index: None, offset: 0 }),
        }
    }

    /// Adds a number to HL.
    fn step_hl(&mut self, by: i64) {
        let known = self.known.hl;
        for _ in 0..by.abs() {
            self.ins(if by < 0 { Word::Dec16(Pair::HL) } else { Word::Inc16(Pair::HL) });
        }
        self.known.hl = known.map(|s| Sum { offset: wrap16(s.offset + by), ..s });
    }

    /// Works out an address in HL.
    fn sum(&mut self, want: Sum) {
        let want = Sum { offset: wrap16(want.offset), ..want };
        let simple = want.index.is_none() && !matches!(want.base, Start::Temp(_));
        if let Some(now) = self.known.hl.filter(|s| s.base == want.base && s.index == want.index) {
            let by = wrap16(want.offset - now.offset) as u16 as i16 as i64;
            if by.abs() <= if simple { 1 } else { 3 } {
                return self.step_hl(by);
            }
        }
        let mut number = match want.base {
            Start::At(at) => at.plus(want.offset),
            _ => At::Fixed(want.offset),
        };
        let none = At::Fixed(0);
        let base = if let Start::Temp(t) = want.base { Some((t, Width::B2)) } else { None };
        let mut terms: Vec<(Temp, Width)> = base.into_iter().chain(want.index).collect();
        let is_pair = |s: &Self, t: &(Temp, Width)| t.1 == Width::B2 && matches!(s.loc[t.0 .0 as usize], Loc::Pair(_));
        let small = |at: At| matches!(at, At::Fixed(n) if (n as u16 as i16).unsigned_abs() <= 3);
        // from what HL has already
        let there = terms.iter().position(|t| t.1 == Width::B2 && self.holds_in_hl(Value::Temp(t.0)));
        let mut begun = false;
        if let Some(i) = there {
            let pairs = terms.iter().enumerate().any(|(j, t)| j != i && is_pair(self, t));
            if terms.len() > 1 || small(number) || pairs {
                terms.remove(i);
                begun = true;
            }
        }
        let (pairs, rest): (Vec<_>, Vec<_>) = terms.into_iter().partition(|t| is_pair(self, t));
        for (t, _) in pairs {
            let Loc::Pair(p) = self.loc[t.0 as usize] else { unreachable!("it was one") };
            if begun {
                self.ins(Word::AddHl(p));
            } else if small(number) {
                self.ld(R::L, Arg::R(p.byte(0)));
                self.ld(R::H, Arg::R(p.byte(1)));
            } else {
                self.ins(Word::Set16(Pair::HL, number));
                number = none;
                self.ins(Word::AddHl(p));
            }
            begun = true;
        }
        for (t, w) in rest {
            if begun {
                self.add_bytes(t, w);
            } else if small(number) {
                self.load_hl(t, w);
            } else {
                self.add_number_to(t, w, number);
                number = none;
            }
            begun = true;
        }
        if !begun {
            self.ins(Word::Set16(Pair::HL, number));
        } else if small(number) {
            let At::Fixed(n) = number else { unreachable!("only numbers are small") };
            self.known.hl = None;
            self.step_hl(n as u16 as i16 as i64);
        } else if number != none {
            self.load_plain(Arg::R(R::L));
            self.alu(Alu::Add, low_of(number));
            self.ld(R::L, A);
            self.load_plain(Arg::R(R::H));
            self.alu(Alu::Adc, high_of(number));
            self.ld(R::H, A);
        }
        self.known.hl = Some(want);
    }

    fn load_plain(&mut self, from: Arg) {
        self.ins(Word::Ld(A, from));
    }

    /// A value in HL from where it lives, with zeros above it if it is a byte.
    fn load_hl(&mut self, t: Temp, w: Width) {
        let v = Value::Temp(t);
        if w == Width::B1 {
            if self.in_a(v, 0) {
                self.ld(R::L, A);
            } else {
                let from = self.byte(v, 0);
                self.ld(R::L, from);
            }
            self.ld(R::H, num(0));
            return;
        }
        match self.loc[t.0 as usize] {
            Loc::Pair(p) => {
                self.ld(R::L, Arg::R(p.byte(0)));
                self.ld(R::H, Arg::R(p.byte(1)));
            }
            _ => {
                let h = self.home(t);
                self.ins(Word::Set16(Pair::HL, At::Home(h, 0)));
                self.ins_with(Word::Ld(A, Arg::HlUp), false, Some((h, 0)));
                self.ins_with(Word::Ld(Arg::R(R::H), Arg::Hl), false, Some((h, 1)));
                self.ld(R::L, A);
            }
        }
    }

    /// HL = a value + a number.
    fn add_number_to(&mut self, t: Temp, w: Width, number: At) {
        let v = Value::Temp(t);
        let whole = matches!(number, At::Fixed(n) if n & 0xFF == 0);
        let high = self.byte(v, 1);
        if whole {
            if self.in_a(v, 0) {
                self.ld(R::L, A);
            } else {
                let from = self.byte(v, 0);
                self.ld(R::L, from);
            }
            if w == Width::B1 {
                self.ld(R::H, high_of(number));
            } else {
                self.load_plain(high);
                self.alu(Alu::Add, high_of(number));
                self.ld(R::H, A);
            }
            return;
        }
        self.load_a(v, 0);
        self.alu(Alu::Add, low_of(number));
        self.ld(R::L, A);
        if w == Width::B1 {
            self.alu(Alu::Adc, high_of(number));
            self.alu(Alu::Sub, Arg::R(R::L));
        } else {
            self.load_plain(high);
            self.alu(Alu::Adc, high_of(number));
        }
        self.ld(R::H, A);
    }

    /// Adds a value to HL, which is not that value.
    fn add_bytes(&mut self, t: Temp, w: Width) {
        let v = Value::Temp(t);
        let high = self.byte(v, 1);
        self.load_a(v, 0);
        self.alu(Alu::Add, Arg::R(R::L));
        self.ld(R::L, A);
        if w == Width::B1 {
            self.alu(Alu::Adc, Arg::R(R::H));
            self.alu(Alu::Sub, Arg::R(R::L));
        } else {
            self.load_plain(high);
            self.alu(Alu::Adc, Arg::R(R::H));
        }
        self.ld(R::H, A);
    }

    // --- memory ---------------------------------------------------------------------------------

    /// The address of a place as HL would have it.
    fn sum_of(&self, p: &Place) -> Sum {
        let base = match p.base {
            Base::Symbol(s) => Start::At(At::Symbol(s.into(), 0)),
            Base::Fixed => Start::Number,
            Base::Pointer(t) => Start::Temp(t),
            Base::Slot(s) => Start::At(At::Home(Home::Slot(self.f.func, s), 0)),
        };
        Sum { base, index: p.index, offset: wrap16(p.offset) }
    }

    fn direct(&self, p: &Place) -> Option<At> {
        if p.index.is_some() {
            return None;
        }
        Some(match p.base {
            Base::Symbol(s) => At::Symbol(s.into(), p.offset),
            Base::Fixed => At::Fixed(wrap16(p.offset)),
            Base::Slot(s) => At::Home(Home::Slot(self.f.func, s), p.offset),
            Base::Pointer(_) => return None,
        })
    }

    fn way(&mut self, p: &Place, bytes: u32) -> Way {
        let want = self.sum_of(p);
        if self.known.hl == Some(want) {
            return Way::Hl;
        }
        if let Some(at) = self.direct(p) {
            if bytes == 1 || matches!(at, At::Fixed(n) if n >= 0xFF00) {
                return Way::Direct(at);
            }
        }
        if let (Base::Pointer(t), None, 0, 1) = (p.base, p.index, p.offset, bytes) {
            if let Loc::Pair(p) = self.loc[t.0 as usize] {
                return Way::Pair(p);
            }
        }
        self.sum(want);
        Way::Hl
    }

    fn load(&mut self, width: Width, dst: Temp, from: &Place) {
        let seen = self.f.seen(from);
        let n = width.bytes();
        let way = self.way(from, n);
        if n == 1 {
            let x = match way {
                Way::Direct(at) => Arg::Mem(at),
                Way::Pair(p) => Arg::Pair(p),
                Way::Hl => Arg::Hl,
            };
            self.ins_with(Word::Ld(A, x), seen, None);
            return self.give8(dst);
        }
        if let Way::Direct(at) = way {
            self.def(dst);
            for k in 0..n {
                self.ins_with(Word::Ld(A, Arg::Mem(at.plus(k as i64))), seen, None);
                self.put(dst, k);
            }
            return;
        }
        let known = self.known.hl;
        let loc = self.loc[dst.0 as usize];
        let last = self.at.1 + 1 == self.f.blocks[self.at.0].ins.len();
        let leaves = last && matches!(self.f.blocks[self.at.0].end, ir::End::Return(_));
        let goes_on = loc == Loc::Memory || leaves;
        if n == 2 && (loc == Loc::None || goes_on && self.wants_hl(dst)) {
            self.ins_with(Word::Ld(A, Arg::HlUp), seen, None);
            self.ins_with(Word::Ld(Arg::R(R::H), Arg::Hl), seen, None);
            self.ld(R::L, A);
            return self.give16(dst);
        }
        self.def(dst);
        for k in 0..n {
            match loc {
                Loc::Pair(p) => {
                    self.ins_with(Word::Ld(Arg::R(p.byte(k)), Arg::Hl), seen, None);
                    if k + 1 < n {
                        self.ins(Word::Inc16(Pair::HL));
                    }
                }
                _ => {
                    self.ins_with(Word::Ld(A, if k + 1 < n { Arg::HlUp } else { Arg::Hl }), seen, None);
                    self.put(dst, k);
                }
            }
        }
        self.moved(known, n - 1, &[dst]);
    }

    /// HL is as far as `by` from what it was, unless that depends on what has changed.
    fn moved(&mut self, was: Option<Sum>, by: u32, changed: &[Temp]) {
        let same = |s: &Sum| !changed.iter().any(|t| s.base == Start::Temp(*t) || s.index.is_some_and(|i| i.0 == *t));
        self.known.hl = was.filter(same).map(|s| Sum { offset: wrap16(s.offset + by as i64), ..s });
    }

    fn store(&mut self, width: Width, to: &Place, v: Value) {
        let n = width.bytes();
        if n == 2 && self.holds_in_hl(v) && self.byte(v, 0) == Arg::R(R::L) {
            if let Some(at) = self.direct(to) {
                for k in 0..2 {
                    self.load_a(v, k);
                    self.ins(Word::Ld(Arg::Mem(at.plus(k as i64)), A));
                }
                return;
            }
        }
        match self.way(to, n) {
            Way::Direct(at) => {
                for k in 0..n {
                    self.load_a(v, k);
                    self.ins(Word::Ld(Arg::Mem(at.plus(k as i64)), A));
                }
            }
            Way::Pair(p) => {
                self.load_a(v, 0);
                self.ins(Word::Ld(Arg::Pair(p), A));
            }
            Way::Hl => {
                let known = self.known.hl;
                for k in 0..n {
                    let last = k + 1 == n;
                    let from = self.byte(v, k);
                    let plain = matches!(from, Arg::R(_) | Arg::Imm(_));
                    if plain && last && !self.in_a(v, k) {
                        self.ins(Word::Ld(Arg::Hl, from));
                        continue;
                    }
                    if let (Arg::R(r), false) = (from, last) {
                        // as quick as through A, which keeps what it has
                        self.ins(Word::Ld(Arg::Hl, Arg::R(r)));
                        self.ins(Word::Inc16(Pair::HL));
                        continue;
                    }
                    self.load_a(v, k);
                    let a = self.known.a;
                    self.ins(Word::Ld(if last { Arg::Hl } else { Arg::HlUp }, A));
                    self.known.a = a;
                }
                self.moved(known, n - 1, &[]);
            }
        }
    }

    // --- operations -----------------------------------------------------------------------------

    /// An operand for arithmetic in A: a register, a number or the memory at HL, and which byte that is.
    fn operand(&mut self, v: Value, k: u32) -> (Arg, Option<(Home, u32)>) {
        match (self.byte(v, k), v) {
            (Arg::Mem(at), Value::Temp(t)) => {
                let base = At::Home(self.home(t), 0);
                let At::Home(h, n) = at else { unreachable!("values live in homes") };
                self.sum(Sum { base: Start::At(base), index: None, offset: n });
                (Arg::Hl, Some((h, k)))
            }
            (x, _) => (x, None),
        }
    }

    fn op_on_a(&mut self, op: Alu, x: (Arg, Option<(Home, u32)>)) {
        self.ins_with(Word::Alu(op, x.0), false, x.1);
    }

    fn bin8(&mut self, op: BinOp, dst: Temp, mut a: Value, mut b: Value) {
        let mut word = match op {
            BinOp::Add => Alu::Add,
            BinOp::Sub => Alu::Sub,
            BinOp::And => Alu::And,
            BinOp::Or => Alu::Or,
            _ => Alu::Xor,
        };
        if let (Alu::Sub, Value::Const(n)) = (word, b) {
            (word, b) = (Alu::Add, Value::Const(-n));
        }
        let memory = |s: &Self, v: Value| matches!(s.byte(v, 0), Arg::Mem(_));
        if word != Alu::Sub {
            let swap = self.in_a(b, 0) && !matches!(b, Value::Const(_))
                || !self.in_a(a, 0) && memory(self, b) && !memory(self, a);
            if swap || matches!(a, Value::Const(_)) {
                (a, b) = (b, a);
            }
        }
        let one = match b {
            Value::Const(n) if word == Alu::Add => low(n, 0) as i8,
            _ => 0,
        };
        if let (1 | -1, Value::Temp(t)) = (one, a) {
            let (from, to) = (self.loc[t.0 as usize], self.loc[dst.0 as usize]);
            if let (Loc::R(r), true) = (from, from == to) {
                self.def(dst);
                self.ins(if one > 0 { Word::Inc(Arg::R(r)) } else { Word::Dec(Arg::R(r)) });
                return;
            }
        }
        if one == 1 || one == -1 {
            self.load_a(a, 0);
            self.ins(if one > 0 { Word::Inc(A) } else { Word::Dec(A) });
            return self.give8(dst);
        }
        let x = if self.in_a(b, 0) && !self.in_a(a, 0) && memory(self, b) {
            // it has to make room
            self.ld(R::L, A);
            (Arg::R(R::L), None)
        } else {
            self.operand(b, 0)
        };
        self.load_a(a, 0);
        self.op_on_a(word, x);
        self.give8(dst);
    }

    fn bin16(&mut self, op: BinOp, dst: Temp, mut a: Value, mut b: Value) {
        let mut op = op;
        if let (BinOp::Sub, Value::Const(n)) = (op, b) {
            (op, b) = (BinOp::Add, Value::Const(wrap16(-n)));
        }
        if op != BinOp::Sub && matches!(a, Value::Const(_) | Value::Addr(..)) {
            (a, b) = (b, a);
        }
        let pair = |s: &Self, v: Value| match v {
            Value::Temp(t) => match s.loc[t.0 as usize] {
                Loc::Pair(p) => Some(p),
                _ => None,
            },
            _ => None,
        };
        if op == BinOp::Add {
            if let Value::Const(n) = b {
                let n = wrap16(n) as u16 as i16 as i64;
                if n.abs() <= 3 {
                    if let (Some(p), true) = (pair(self, a), pair(self, a) == pair(self, dst.into())) {
                        self.def(dst);
                        for _ in 0..n.abs() {
                            self.ins(if n > 0 { Word::Inc16(p) } else { Word::Dec16(p) });
                        }
                        return;
                    }
                    self.to_hl(a);
                    self.known.hl = None;
                    self.step_hl(n);
                    return self.give16(dst);
                }
            }
            if self.holds_in_hl(b) || pair(self, a).is_some() && pair(self, b).is_none() {
                (a, b) = (b, a);
            }
            if let Some(p) = pair(self, b) {
                self.to_hl(a);
                self.ins(Word::AddHl(p));
                return self.give16(dst);
            }
        }
        // a byte at a time, with the second side in registers or known
        if matches!(self.byte(b, 0), Arg::Mem(_)) {
            if op != BinOp::Sub && !matches!(self.byte(a, 0), Arg::Mem(_)) {
                (a, b) = (b, a);
            } else {
                self.to_hl(b);
            }
        }
        let [first, next] = self.words(op);
        let out = self.out16(dst);
        let sides = [0, 1].map(|k| (self.byte(a, k), self.byte(b, k)));
        let logic = !matches!(op, BinOp::Add | BinOp::Sub);
        for (k, (x, y)) in sides.into_iter().enumerate() {
            let k = k as u32;
            // a side that changes nothing, or leaves nothing
            let same = match (op, y) {
                (BinOp::And, Arg::Imm(Imm::Num(0))) => {
                    self.take(num(0));
                    self.put16(out, dst, k);
                    self.known.a = Some(Byte::Num(0));
                    continue;
                }
                (BinOp::And, Arg::Imm(Imm::Num(0xFF))) | (BinOp::Or | BinOp::Xor, Arg::Imm(Imm::Num(0))) => true,
                _ => false,
            };
            if self.in_a(a, k) && (k == 0 || logic) {
            } else {
                self.take(x);
            }
            if !same {
                self.alu(if k == 0 { first } else { next }, y);
            }
            self.put16(out, dst, k);
            self.known.a = None;
        }
        self.done16(out, dst);
    }

    /// Operations of 32 bits, whose values are all in memory.
    fn bin32(&mut self, op: BinOp, dst: Temp, mut a: Value, mut b: Value) {
        if op != BinOp::Sub && !matches!(a, Value::Temp(_)) {
            (a, b) = (b, a);
        }
        let [first, next] = self.words(op);
        self.def(dst);
        for k in 0..4 {
            self.load_a(a, k);
            let x = self.operand(b, k);
            self.op_on_a(if k == 0 { first } else { next }, x);
            self.put(dst, k);
        }
    }

    fn multiply_by(&mut self, width: Width, dst: Temp, a: Value, n: i64) {
        let n = n as u32 & if width == Width::B1 { 0xFF } else { 0xFFFF };
        if width == Width::B1 {
            if n == 0 {
                self.load_a(Value::Const(0), 0);
                return self.give8(dst);
            }
            let x = match self.byte(a, 0) {
                Arg::R(r) => Arg::R(r),
                _ if n.count_ones() == 1 => A,
                _ => {
                    self.load_a(a, 0);
                    let a = self.known.a;
                    self.ld(R::L, A);
                    self.known.a = a;
                    Arg::R(R::L)
                }
            };
            self.load_a(a, 0);
            for bit in (0..n.ilog2()).rev() {
                self.alu(Alu::Add, A);
                if n >> bit & 1 != 0 {
                    self.alu(Alu::Add, x);
                }
            }
            return self.give8(dst);
        }
        if n == 0 {
            self.to_hl(Value::Const(0));
            return self.give16(dst);
        }
        if n.count_ones() == 1 {
            return self.shift16(BinOp::Shl, false, dst, a, n.ilog2());
        }
        let loc = if let Value::Temp(t) = a { self.loc[t.0 as usize] } else { Loc::None };
        self.to_hl(a);
        let x = match loc {
            Loc::Pair(p) => p,
            _ => {
                self.ld(R::D, Arg::R(R::H));
                self.ld(R::E, Arg::R(R::L));
                Pair::DE
            }
        };
        // whole bytes of zeros at the end are cheaper after the rest
        let zeros = if n.trailing_zeros() >= 8 { 8 } else { 0 };
        let m = n >> zeros;
        for bit in (0..m.ilog2()).rev() {
            self.ins(Word::AddHl(Pair::HL));
            if m >> bit & 1 != 0 {
                self.ins(Word::AddHl(x));
            }
        }
        if zeros == 8 {
            self.ld(R::H, Arg::R(R::L));
            self.ld(R::L, num(0));
        }
        self.give16(dst);
    }

    fn shift8(&mut self, op: BinOp, signed: bool, dst: Temp, a: Value, n: u32) {
        self.load_a(a, 0);
        let mut n = n;
        match (op, signed) {
            (BinOp::Shl, _) => {
                if n >= 4 {
                    self.ins(Word::Turn(Turn::Swap, A));
                    self.alu(Alu::And, num(0xF0));
                    n -= 4;
                }
                (0..n).for_each(|_| self.alu(Alu::Add, A));
            }
            (_, false) => {
                if n >= 4 {
                    self.ins(Word::Turn(Turn::Swap, A));
                    self.alu(Alu::And, num(0x0F));
                    n -= 4;
                }
                (0..n).for_each(|_| self.ins(Word::Turn(Turn::Srl, A)));
            }
            _ if n == 7 => {
                self.alu(Alu::Add, A);
                self.alu(Alu::Sbc, A);
            }
            _ => (0..n).for_each(|_| self.ins(Word::Turn(Turn::Sra, A))),
        }
        self.give8(dst);
    }

    fn shift16(&mut self, op: BinOp, signed: bool, dst: Temp, a: Value, n: u32) {
        let (h, l) = (Arg::R(R::H), Arg::R(R::L));
        if op == BinOp::Shl {
            if n >= 8 {
                if n >= 12 {
                    self.load_a(a, 0);
                    self.ins(Word::Turn(Turn::Swap, A));
                    self.alu(Alu::And, num(0xF0));
                    (12..n).for_each(|_| self.alu(Alu::Add, A));
                    self.ld(R::H, A);
                } else {
                    let from = self.byte(a, 0);
                    self.ld(R::H, from);
                    (8..n).for_each(|_| self.ins(Word::Turn(Turn::Sla, h)));
                }
                self.ld(R::L, num(0));
            } else {
                self.to_hl(a);
                (0..n).for_each(|_| self.ins(Word::AddHl(Pair::HL)));
            }
            return self.give16(dst);
        }
        if n >= 8 {
            let from = self.byte(a, 1);
            self.take(from);
            if signed {
                (8..n).for_each(|_| self.ins(Word::Turn(Turn::Sra, A)));
                self.ld(R::L, A);
                self.alu(Alu::Add, A);
                self.alu(Alu::Sbc, A);
                self.ld(R::H, A);
            } else {
                let mut left = n - 8;
                if left >= 4 {
                    self.ins(Word::Turn(Turn::Swap, A));
                    self.alu(Alu::And, num(0x0F));
                    left -= 4;
                }
                (0..left).for_each(|_| self.ins(Word::Turn(Turn::Srl, A)));
                self.ld(R::L, A);
                self.ld(R::H, num(0));
            }
            return self.give16(dst);
        }
        self.to_hl(a);
        if n >= 4 {
            // up by the rest of a byte, and down by a whole one
            if signed {
                self.load_plain(h);
                self.alu(Alu::Add, A);
                self.alu(Alu::Sbc, A);
            } else {
                self.load_plain(num(0));
            }
            for _ in n..8 {
                self.ins(Word::AddHl(Pair::HL));
                self.ins(Word::Rla);
            }
            self.ld(R::L, h);
            self.ld(R::H, A);
        } else {
            self.load_plain(l);
            for _ in 0..n {
                self.ins(Word::Turn(if signed { Turn::Sra } else { Turn::Srl }, h));
                self.ins(Word::Rra);
            }
            self.ld(R::L, A);
        }
        self.give16(dst);
    }

    fn shift32(&mut self, op: BinOp, signed: bool, dst: Temp, a: Value, n: u32) {
        let (bytes, bits) = ((n / 8) as i32, n % 8);
        let home = self.home(dst);
        let up = op == BinOp::Shl;
        let sides = [0, 1, 2, 3].map(|k| self.byte(a, k));
        self.def(dst);
        // in the order that reads each byte before it is written over
        let order: Vec<i32> = if up { (0..4).rev().collect() } else { (0..4).collect() };
        for k in order {
            let from = if up { k - bytes } else { k + bytes };
            if (0..4).contains(&from) {
                self.take(sides[from as usize]);
            } else if signed && !up {
                // the last one read was the highest
                if k as i32 == 4 - bytes {
                    self.alu(Alu::Add, A);
                    self.alu(Alu::Sbc, A);
                }
            } else {
                self.take(num(0));
            }
            let known = self.known.a;
            self.ins(Word::Ld(Arg::Mem(At::Home(home, k as i64)), A));
            self.known.a = known.filter(|a| matches!(a, Byte::Num(_)));
        }
        for _ in 0..bits {
            for i in 0..4 {
                let k = if up { i } else { 3 - i };
                let word = match (up, i) {
                    (true, 0) => Turn::Sla,
                    (true, _) => Turn::Rl,
                    (false, 0) if signed => Turn::Sra,
                    (false, 0) => Turn::Srl,
                    _ => Turn::Rr,
                };
                self.sum(Sum { base: Start::At(At::Home(home, 0)), index: None, offset: k });
                self.ins_with(Word::Turn(word, Arg::Hl), false, Some((home, k as u32)));
            }
        }
        self.known.a = None;
    }

    // --- routines -------------------------------------------------------------------------------

    fn math(&self, n: u8) -> Home {
        Home::Math(self.cx.levels[self.f.func], n)
    }

    fn run(&mut self, r: Own, takes: u16, gives: u16) {
        let level = if r.in_memory() { self.cx.levels[self.f.func] } else { 0 };
        self.routines.insert((level, r));
        r.inner().into_iter().for_each(|i| {
            self.routines.insert((level, i));
        });
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        if r.in_memory() {
            reads.push((self.math(0), 4));
            writes.push((self.math(0), 4));
            if matches!(r, Own::Multiply32 | Own::DivideU32 | Own::DivideI32) {
                reads.push((self.math(1), 4));
                writes.extend([(self.math(1), 4), (self.math(2), 4)]);
            }
        }
        let changes = r.changes() | (R::A.bit() | Pair::HL.bits());
        let call = Call {
            runs: Runs::Own(level, r as u32),
            takes: takes as u8,
            gives: gives as u8,
            changes: changes as u8,
            reads,
            writes,
            funcs: Vec::new(),
        };
        self.ins(Word::Call(Box::new(call)));
        self.known = Known::default();
    }

    /// Puts bytes in registers, whatever order that takes.
    fn arrange(&mut self, moves: Vec<(R, Arg)>) {
        let mut left: Vec<(R, Arg)> = moves.into_iter().filter(|m| m.1 != Arg::R(m.0)).collect();
        // from registers first, as the others can need A
        while let Some(first) = left.iter().position(|m| matches!(m.1, Arg::R(_))) {
            let free = |m: &(R, Arg)| matches!(m.1, Arg::R(_)) && !left.iter().any(|o| o.1 == Arg::R(m.0));
            match left.iter().position(free) {
                Some(i) => {
                    let (to, from) = left.remove(i);
                    self.ld(to, from);
                }
                None => {
                    // they go round: one waits in A
                    let held = left[first].0;
                    self.ld(R::A, Arg::R(held));
                    left.iter_mut().filter(|m| m.1 == Arg::R(held)).for_each(|m| m.1 = A);
                }
            }
        }
        // both halves of a pair at once
        for p in [Pair::BC, Pair::DE, Pair::HL] {
            let half = |k: u32| left.iter().position(|m| m.0 == p.byte(k));
            let (Some(l), Some(h)) = (half(0), half(1)) else { continue };
            let whole = match (left[l].1, left[h].1) {
                (Arg::Imm(Imm::Num(l)), Arg::Imm(Imm::Num(h))) => Some(At::Fixed((h as i64) << 8 | l as i64)),
                (Arg::Imm(Imm::Low(a)), Arg::Imm(Imm::High(b))) if a == b => Some(a),
                _ => None,
            };
            if let Some(at) = whole {
                self.ins(Word::Set16(p, at));
                left.retain(|m| m.0 != p.byte(0) && m.0 != p.byte(1));
            }
        }
        left.sort_by_key(|m| matches!(m.1, Arg::Imm(_)));
        for (to, from) in left {
            self.ld(to, from);
        }
    }

    fn pair_moves(&self, p: Pair, v: Value) -> [(R, Arg); 2] {
        [0, 1].map(|k| (p.byte(k), self.byte(v, k)))
    }

    /// Copies 32 bits to memory of the compiler's own.
    fn fill(&mut self, home: Home, v: Value, bytes: u32) {
        for k in 0..bytes {
            self.load_a(v, k);
            self.ins(Word::Ld(Arg::Mem(At::Home(home, k as i64)), A));
        }
    }

    fn empty(&mut self, home: Home, dst: Temp) {
        self.def(dst);
        for k in 0..4 {
            self.ld(R::A, Arg::Mem(At::Home(home, k as i64)));
            self.put(dst, k);
        }
    }

    /// Runs the routine an operation needs. Gives where the result is: a byte in A, 16 bits in HL.
    fn by_routine(&mut self, r: Own, op: BinOp, dst: Temp, a: Value, b: Value) {
        let (ra, rh) = (R::A.bit(), R::H.bit());
        let hl = Pair::HL.bits();
        match r {
            Own::Multiply8 | Own::DivideU8 | Own::DivideI8 => {
                let mut sides = [(R::H, a, self.byte(a, 0)), (R::L, b, self.byte(b, 0))];
                // what is in A goes first, and through A last
                sides.sort_by_key(|s| !self.in_a(s.1, 0));
                for (to, v, from) in sides {
                    if self.in_a(v, 0) {
                        self.ld(to, A);
                    } else {
                        self.ld(to, from);
                    }
                }
                let gives = if op == BinOp::Div { rh } else { ra };
                self.run(r, hl, gives);
                if op == BinOp::Div {
                    self.ld(R::A, Arg::R(R::H));
                }
            }
            Own::Multiply16 | Own::MultiplyWide | Own::MultiplyWideSigned => {
                // the smaller number in BC is quicker
                let (a, b) = if matches!(b, Value::Const(0..=255)) { (b, a) } else { (a, b) };
                let moves = [self.pair_moves(Pair::BC, a), self.pair_moves(Pair::DE, b)].concat();
                self.arrange(moves);
                let wide = r != Own::Multiply16;
                self.run(r, VALUES, if wide { hl | Pair::BC.bits() } else { hl });
                if wide {
                    self.def(dst);
                    for (k, from) in [R::C, R::B, R::L, R::H].into_iter().enumerate() {
                        self.ld(R::A, Arg::R(from));
                        self.put(dst, k as u32);
                    }
                }
            }
            Own::DivideU16 | Own::DivideI16 => {
                let moves = [self.pair_moves(Pair::HL, a), self.pair_moves(Pair::DE, b)].concat();
                self.arrange(moves);
                let rest = op == BinOp::Rem;
                self.run(r, hl | Pair::DE.bits(), if rest { Pair::DE.bits() } else { hl });
                if rest {
                    self.ld(R::H, Arg::R(R::D));
                    self.ld(R::L, Arg::R(R::E));
                }
            }
            Own::Left8 | Own::Right8 | Own::RightSigned8 => {
                if self.in_a(b, 0) {
                    self.ld(R::H, A);
                } else {
                    // through A, which may hold the other
                    let from = self.byte(b, 0);
                    self.ld(R::H, from);
                }
                self.load_a(a, 0);
                self.run(r, ra | rh, ra);
            }
            Own::Left16 | Own::Right16 | Own::RightSigned16 => {
                self.to_hl(a);
                self.load_a(b, 0);
                self.run(r, ra | hl, hl);
            }
            Own::Left32 | Own::Right32 | Own::RightSigned32 => {
                self.fill(self.math(0), a, 4);
                self.load_a(b, 0);
                self.run(r, ra, 0);
                self.empty(self.math(0), dst);
            }
            _ => {
                self.fill(self.math(0), a, 4);
                self.fill(self.math(1), b, 4);
                self.run(r, 0, 0);
                self.empty(self.math(if op == BinOp::Div { 0 } else { 2 }), dst);
            }
        }
    }

    // --- comparisons ----------------------------------------------------------------------------

    /// Compares, and gives the condition that holds if it is true.
    fn compare(&mut self, c: &Cond) -> Cc {
        let (mut op, mut a, mut b) = (c.op, c.a, c.b);
        if matches!(a, Value::Const(_)) {
            (a, b) = (b, a);
            op = match op {
                BinOp::Lt => BinOp::Gt,
                BinOp::Gt => BinOp::Lt,
                BinOp::Le => BinOp::Ge,
                BinOp::Ge => BinOp::Le,
                op => op,
            };
        }
        let how = plan(op, c.width, c.signed, b);
        if how.swap {
            (a, b) = (b, a);
        }
        if let Some(n) = how.number {
            b = Value::Const(n);
        }
        let n = c.width.bytes();
        let (yes, no) = if matches!(how.op, BinOp::Eq | BinOp::Ne) { (Cc::Eq, Cc::Ne) } else { (Cc::Cs, Cc::Cc) };
        let holds = matches!(how.op, BinOp::Eq | BinOp::Lt);
        let given = if holds { yes } else { no };
        if yes == Cc::Eq {
            self.equal(n, a, b, how.number);
            return given;
        }
        if c.signed && how.number == Some(0) {
            // below 0 or not
            let sign = self.byte(a, n - 1);
            if let Arg::R(_) = sign {
                self.ins(Word::Bit(7, sign));
            } else {
                self.load_a(a, n - 1);
                self.ins(Word::Bit(7, A));
            }
            return if holds { Cc::Ne } else { Cc::Eq };
        }
        if c.signed {
            self.less_signed(n, a, b, how.number);
        } else {
            self.less(n, a, b);
        }
        given
    }

    /// Sets the zero flag if two values are equal.
    fn equal(&mut self, n: u32, a: Value, b: Value, number: Option<i64>) {
        let (mut a, mut b) = (a, b);
        if number.is_none() && self.in_a(b, 0) {
            (a, b) = (b, a);
        }
        if n == 1 {
            if number == Some(0) {
                let there = match self.byte(a, 0) {
                    _ if self.in_a(a, 0) => R::A,
                    Arg::R(r) => r,
                    _ => R::A,
                };
                if self.known.zero == Some(there) && (there != R::A || self.in_a(a, 0)) {
                    return;
                }
                self.load_a(a, 0);
                return self.test();
            }
            let x = self.operand(b, 0);
            self.load_a(a, 0);
            return self.op_on_a(Alu::Cp, x);
        }
        if let Some(number) = number {
            // the bytes that differ gather in one
            let bytes: Vec<u8> = (0..n).map(|k| low(number, k)).collect();
            if n == 2 && number == 0xFFFF {
                let x = self.operand(a, 1);
                self.load_a(a, 0);
                self.op_on_a(Alu::And, x);
                return self.ins(Word::Inc(A));
            }
            let mut order: Vec<u32> = (0..n).collect();
            order.sort_by_key(|k| bytes[*k as usize] == 0);
            let sides: Vec<Arg> = (0..n).map(|k| self.byte(a, k)).collect();
            let mut held = false;
            for k in &order {
                let byte = bytes[*k as usize];
                let from = sides[*k as usize];
                if held && byte == 0 {
                    if let Arg::Mem(At::Home(h, at)) = from {
                        self.sum(Sum { base: Start::At(At::Home(h, 0)), index: None, offset: at });
                        self.op_on_a(Alu::Or, (Arg::Hl, Some((h, *k))));
                    } else {
                        self.alu(Alu::Or, from);
                    }
                    continue;
                }
                if held {
                    self.ld(R::L, A);
                }
                self.take(from);
                if byte != 0 {
                    self.alu(Alu::Xor, num(byte));
                }
                if held {
                    self.alu(Alu::Or, Arg::R(R::L));
                }
                held = true;
            }
            return;
        }
        if n == 2 {
            if matches!(self.byte(b, 0), Arg::Mem(_)) {
                if matches!(self.byte(a, 0), Arg::Mem(_)) {
                    self.to_hl(b);
                } else {
                    (a, b) = (b, a);
                }
            }
            let (x, y) = ([0, 1].map(|k| self.byte(a, k)), [0, 1].map(|k| self.byte(b, k)));
            // L is free once its byte is done, or if neither side is in HL, unless the first is
            if x[0] == Arg::R(R::L) {
                self.take(x[0]);
                self.alu(Alu::Xor, y[0]);
                self.ld(R::L, A);
                self.load_plain(x[1]);
                self.alu(Alu::Xor, y[1]);
            } else {
                self.load_a(a, 0);
                self.alu(Alu::Xor, y[0]);
                self.ld(R::L, A);
                self.take(x[1]);
                self.alu(Alu::Xor, y[1]);
            }
            return self.alu(Alu::Or, Arg::R(R::L));
        }
        for k in 0..4 {
            let (x, y) = (self.byte(a, k), self.byte(b, k));
            self.ld(R::L, y);
            self.load_plain(x);
            self.alu(Alu::Xor, Arg::R(R::L));
            if k > 0 {
                self.alu(Alu::Or, Arg::R(R::H));
            }
            if k < 3 {
                self.ld(R::H, A);
            }
        }
    }

    /// Sets the zero flag by A.
    fn test(&mut self) {
        if self.known.zero != Some(R::A) {
            let a = self.known.a;
            self.alu(Alu::Or, A);
            self.known.a = a;
        }
    }

    /// Sets the carry if `a < b`, without signs.
    fn less(&mut self, n: u32, a: Value, b: Value) {
        if n == 1 {
            let x = if self.in_a(b, 0) && matches!(self.byte(b, 0), Arg::Mem(_)) {
                self.ld(R::L, A);
                (Arg::R(R::L), None)
            } else {
                self.operand(b, 0)
            };
            self.load_a(a, 0);
            return self.op_on_a(Alu::Cp, x);
        }
        if n == 2 && matches!(self.byte(b, 0), Arg::Mem(_)) {
            self.to_hl(b);
        }
        // zeros at the low end of a number take nothing away
        let first = match b {
            Value::Const(c) => (0..n).position(|k| low(c, k) != 0).unwrap_or(0) as u32,
            _ => 0,
        };
        for k in first..n {
            if n == 4 && matches!(b, Value::Temp(_)) {
                let x = self.operand(b, k);
                self.load_a(a, k);
                self.op_on_a(if k == first { Alu::Sub } else { Alu::Sbc }, x);
                continue;
            }
            let y = self.byte(b, k);
            self.load_a(a, k);
            let op = if k != first {
                Alu::Sbc
            } else if n - first == 1 {
                Alu::Cp
            } else {
                Alu::Sub
            };
            self.alu(op, y);
        }
    }

    /// The same with signs.
    fn less_signed(&mut self, n: u32, a: Value, b: Value, number: Option<i64>) {
        let flip = num(0x80);
        if n == 1 {
            let y = match number {
                Some(c) => num(low(c, 0) ^ 0x80),
                None => {
                    // the first side can be in A, but not stay there
                    let from = self.byte(b, 0);
                    if !self.in_a(b, 0) {
                        self.load_plain(from);
                    }
                    self.alu(Alu::Xor, flip);
                    self.ld(R::L, A);
                    Arg::R(R::L)
                }
            };
            self.load_a(a, 0);
            self.alu(Alu::Xor, flip);
            return self.alu(Alu::Cp, y);
        }
        let top = n - 1;
        if let Some(c) = number {
            let first = (0..n).position(|k| low(c, k) != 0).unwrap_or(0) as u32;
            let high = num(low(c, top) ^ 0x80);
            let sides: Vec<Arg> = (0..n).map(|k| self.byte(a, k)).collect();
            self.take(sides[top as usize]);
            self.alu(Alu::Xor, flip);
            if first >= top {
                return self.alu(Alu::Cp, high);
            }
            self.ld(R::H, A);
            for k in first..top {
                self.load_plain(sides[k as usize]);
                self.alu(if k == first { Alu::Sub } else { Alu::Sbc }, num(low(c, k)));
            }
            self.load_plain(Arg::R(R::H));
            return self.alu(Alu::Sbc, high);
        }
        if n == 2 && matches!(self.byte(b, 0), Arg::Mem(_)) {
            self.to_hl(b);
        }
        let (x, y) = if n == 2 {
            let mut x = [0, 1].map(|k| self.byte(a, k));
            let y = [0, 1].map(|k| self.byte(b, k));
            if let Arg::Mem(_) = x[0] {
                self.load_a(a, 0);
            } else {
                self.load_plain(x[0]);
            }
            self.alu(Alu::Sub, y[0]);
            self.load_plain(x[1]);
            if let Arg::Mem(_) = x[1] {
                // L has done its part
                self.ld(R::L, A);
                x[1] = Arg::R(R::L);
            }
            (x[1], y[1])
        } else {
            for k in 0..3 {
                let x = self.operand(b, k);
                self.load_a(a, k);
                self.op_on_a(if k == 0 { Alu::Sub } else { Alu::Sbc }, x);
            }
            let (x, y) = (self.byte(a, 3), self.byte(b, 3));
            self.ld(R::H, y);
            self.load_plain(x);
            self.ld(R::L, A);
            (Arg::R(R::L), Arg::R(R::H))
        };
        // the borrow is wrong where the signs differ
        self.alu(Alu::Sbc, y);
        self.ins(Word::Rra);
        self.alu(Alu::Xor, x);
        self.alu(Alu::Xor, y);
        self.alu(Alu::Add, A);
    }

    // --- operations in order --------------------------------------------------------------------

    /// Does something that changes registers values live in, and keeps those values on the stack meanwhile.
    fn keeping(&mut self, op: &Op, run: impl FnOnce(&mut Self)) {
        let mask = alloc::disturbs(self.cx, op);
        let defs = op.defs();
        let (i, k) = self.at;
        let live: Vec<usize> = self.after[i][k].iter().filter(|t| !defs.iter().any(|d| d.0 as usize == *t)).collect();
        let held = live.iter().fold(0, |m, t| m | self.loc[*t].bits());
        let in_asm = matches!(op, Op::Asm { .. });
        let save: Vec<Pair> = [Pair::BC, Pair::DE]
            .into_iter()
            .filter(|p| {
                !in_asm
                    && mask & held & p.bits() != 0
                    && live.iter().any(|t| self.loc[*t].bits() & p.bits() & mask != 0)
            })
            .collect();
        save.iter().for_each(|p| self.ins(Word::Push(*p)));
        run(self);
        save.iter().rev().for_each(|p| self.ins(Word::Pop(*p)));
    }

    fn call(&mut self, func: usize, args: &[(Value, Width)]) {
        let signature = self.cx.signature(func).clone();
        let mut moves = Vec::new();
        let mut reads = Vec::new();
        let mut takes = 0;
        let mut memory = Vec::new();
        for (i, (v, w)) in args.iter().enumerate() {
            match signature.params[i] {
                Loc::None => {}
                Loc::Memory => memory.push((Home::Temp(func, signature.temps[i].0), *v, w.bytes())),
                l => {
                    takes |= l.bits();
                    for k in 0..w.bytes() {
                        let to = if let Loc::Pair(p) = l {
                            p.byte(k)
                        } else if let Loc::R(r) = l {
                            r
                        } else {
                            unreachable!()
                        };
                        moves.push((to, *v, k));
                    }
                }
            }
        }
        // what is in A goes before something else does, if nothing needs the register it goes to
        let source = |s: &Self, v: Value, k: u32| s.byte(v, k);
        let sources: Vec<Arg> = moves.iter().map(|m| source(self, m.1, m.2)).collect();
        let ready = moves.iter().enumerate().position(|(i, m)| {
            self.in_a(m.1, m.2)
                && !matches!(m.1, Value::Const(_))
                && !sources.iter().enumerate().any(|(j, s)| j != i && *s == Arg::R(m.0))
                && !memory.iter().any(|x| (0..x.2).any(|k| self.byte(x.1, k) == Arg::R(m.0)))
        });
        if let Some(i) = ready {
            let (to, ..) = moves.remove(i);
            let a = self.known.a;
            self.ld(to, A);
            self.known.a = a;
        }
        memory.sort_by_key(|m| !self.in_a(m.1, 0));
        for (home, v, bytes) in memory {
            self.fill(home, v, bytes);
            reads.push((home, bytes));
        }
        let moves = moves.iter().map(|m| (m.0, source(self, m.1, m.2))).collect();
        self.arrange(moves);
        let result = Home::Result(func);
        let (gives, writes) = match (signature.width, signature.ret.0) {
            (Some(_), Some(l)) => (l.bits(), Vec::new()),
            (Some(Width::B1), _) => (R::A.bit(), Vec::new()),
            (Some(Width::B2), _) => (Pair::HL.bits(), Vec::new()),
            (Some(Width::B4), _) => (0, vec![(result, 4)]),
            (None, _) => (0, Vec::new()),
        };
        let changes = self.cx.changes[func] | (R::A.bit() | Pair::HL.bits());
        let call = Call {
            runs: Runs::Func(func),
            takes: takes as u8,
            gives: gives as u8,
            changes: changes as u8,
            reads,
            writes,
            funcs: vec![func],
        };
        self.ins(Word::Call(Box::new(call)));
        self.known = Known::default();
    }

    fn take_result(&mut self, func: usize, dst: Temp) {
        let signature = self.cx.signature(func).clone();
        match (signature.width.expect("it gives something"), signature.ret.0) {
            (Width::B1, l) => {
                if let Some(Loc::R(r)) = l {
                    self.ld(R::A, Arg::R(r));
                }
                self.give8(dst);
            }
            (Width::B2, l) => {
                if let Some(Loc::Pair(p)) = l {
                    self.ld(R::H, Arg::R(p.byte(1)));
                    self.ld(R::L, Arg::R(p.byte(0)));
                }
                self.give16(dst);
            }
            (Width::B4, _) => self.empty(Home::Result(func), dst),
        }
    }

    fn copy_memory(&mut self, to: &Place, from: &Place, len: u32) {
        let seen_from = self.f.seen(from);
        if let Some(at) = self.direct(to) {
            let want = self.sum_of(from);
            self.sum(want);
            self.ins(Word::Set16(Pair::DE, at));
        } else {
            let want = self.sum_of(to);
            self.sum(want);
            self.ld(R::D, Arg::R(R::H));
            self.ld(R::E, Arg::R(R::L));
            let want = self.sum_of(from);
            self.sum(want);
        }
        if len <= alloc::SHORT {
            for k in 0..len {
                let last = k + 1 == len;
                self.ins_with(Word::Ld(A, if last { Arg::Hl } else { Arg::HlUp }), seen_from, None);
                self.ins(Word::Ld(Arg::Pair(Pair::DE), A));
                if !last {
                    self.ins(Word::Inc16(Pair::DE));
                }
            }
            self.known = Known::default();
            return;
        }
        let high = (len >> 8) + (len & 0xFF != 0) as u32;
        self.ins(Word::Set16(Pair::BC, At::Fixed((high << 8 | len & 0xFF) as i64)));
        self.run(Own::Copy, VALUES | Pair::HL.bits(), 0);
    }

    fn widen(&mut self, from: Width, to: Width, signed: bool, dst: Temp, a: Value) {
        let n = from.bytes();
        if to == Width::B2 {
            let out = self.out16(dst);
            if !signed {
                if let Out::Pair(p) = out {
                    if self.in_a(a, 0) {
                        self.ld(p.byte(0), A);
                    } else {
                        let from = self.byte(a, 0);
                        self.ld(p.byte(0), from);
                    }
                    let known = self.known.a;
                    self.ld(p.byte(1), num(0));
                    self.known.a = known;
                    return self.done16(out, dst);
                }
            }
            self.load_a(a, 0);
            let known = self.known.a;
            self.put16(out, dst, 0);
            self.known.a = known;
            if signed {
                self.alu(Alu::Add, A);
                self.alu(Alu::Sbc, A);
            } else {
                self.take(num(0));
            }
            self.put16(out, dst, 1);
            return self.done16(out, dst);
        }
        let sides: Vec<Arg> = (0..n).map(|k| self.byte(a, k)).collect();
        let first = self.in_a(a, 0);
        self.def(dst);
        for k in 0..n {
            if k > 0 || !first {
                self.take(sides[k as usize]);
            }
            self.put(dst, k);
        }
        if signed {
            self.alu(Alu::Add, A);
            self.alu(Alu::Sbc, A);
        } else {
            self.take(num(0));
        }
        for k in n..4 {
            let at = At::Home(self.home(dst), k as i64);
            self.ins(Word::Ld(Arg::Mem(at), A));
        }
        self.known.a = if signed { None } else { Some(Byte::Num(0)) };
    }

    fn copy(&mut self, width: Width, dst: Temp, a: Value) {
        match width {
            Width::B1 => {
                if let (Loc::R(r), false) = (self.loc[dst.0 as usize], self.in_a(a, 0)) {
                    let from = self.byte(a, 0);
                    if matches!(from, Arg::R(_) | Arg::Imm(_)) {
                        self.def(dst);
                        return self.ld(r, from);
                    }
                }
                self.load_a(a, 0);
                self.give8(dst);
            }
            Width::B2 => {
                let loc = self.loc[dst.0 as usize];
                if self.holds_in_hl(a) && !matches!(self.byte(a, 0), Arg::R(R::B | R::C | R::D | R::E)) {
                    return self.give16(dst);
                }
                match loc {
                    Loc::Pair(p) => {
                        let moves = self.pair_moves(p, a).to_vec();
                        self.def(dst);
                        self.arrange(moves);
                    }
                    Loc::None => {}
                    _ if self.wants_hl(dst) => {
                        self.to_hl(a);
                        self.give16(dst);
                    }
                    _ => {
                        let sides = [0, 1].map(|k| self.byte(a, k));
                        let first = self.in_a(a, 0);
                        self.def(dst);
                        for (k, from) in sides.into_iter().enumerate() {
                            if k > 0 || !first {
                                self.take(from);
                            }
                            let known = self.known.a;
                            self.put(dst, k as u32);
                            if let Some(Byte::Num(_)) = known {
                                self.known.a = known;
                            }
                        }
                    }
                }
            }
            Width::B4 => {
                let sides = [0, 1, 2, 3].map(|k| self.byte(a, k));
                self.def(dst);
                for (k, from) in sides.into_iter().enumerate() {
                    self.take(from);
                    let known = self.known.a;
                    self.put(dst, k as u32);
                    if let Some(Byte::Num(_)) = known {
                        self.known.a = known;
                    }
                }
            }
        }
    }

    fn op(&mut self, op: &Op) {
        match op {
            Op::Bin { op: o, width, signed, dst, a, b } => {
                if o.compares() {
                    let cc = self.compare(&Cond { op: *o, width: *width, signed: *signed, a: *a, b: *b });
                    self.ins(Word::Flag(cc));
                    return self.give8(*dst);
                }
                if let Some(r) = alloc::routine(op) {
                    self.keeping(op, |s| s.by_routine(r, *o, *dst, *a, *b));
                    match width {
                        Width::B1 => self.give8(*dst),
                        Width::B2 => self.give16(*dst),
                        Width::B4 => {}
                    }
                    return;
                }
                let places = |b: &Value| if let Value::Const(n) = b { *n as u32 } else { unreachable!("a routine") };
                match (o, width) {
                    (BinOp::Mul, _) => {
                        let Value::Const(n) = b else { unreachable!("a routine") };
                        self.keeping(op, |s| s.multiply_by(*width, *dst, *a, *n));
                    }
                    (BinOp::Shl | BinOp::Shr, Width::B1) => self.shift8(*o, *signed, *dst, *a, places(b) & 7),
                    (BinOp::Shl | BinOp::Shr, Width::B2) => self.shift16(*o, *signed, *dst, *a, places(b) & 15),
                    (BinOp::Shl | BinOp::Shr, Width::B4) => self.shift32(*o, *signed, *dst, *a, places(b) & 31),
                    (_, Width::B1) => self.bin8(*o, *dst, *a, *b),
                    (_, Width::B2) => self.bin16(*o, *dst, *a, *b),
                    (_, Width::B4) => self.bin32(*o, *dst, *a, *b),
                }
            }
            Op::MulWide { dst, a, b, .. } => {
                let r = alloc::routine(op).expect("it has one");
                self.keeping(op, |s| s.by_routine(r, BinOp::Mul, *dst, *a, *b));
            }
            Op::Neg { width, dst, a } => match width {
                Width::B1 => {
                    self.load_a(*a, 0);
                    self.ins(Word::Cpl);
                    self.ins(Word::Inc(A));
                    self.give8(*dst);
                }
                Width::B2 => {
                    if matches!(self.byte(*a, 0), Arg::Mem(_)) {
                        self.to_hl(*a);
                    }
                    let (x, out) = ([0, 1].map(|k| self.byte(*a, k)), self.out16(*dst));
                    self.alu(Alu::Xor, A);
                    self.alu(Alu::Sub, x[0]);
                    self.put16(out, *dst, 0);
                    self.alu(Alu::Sbc, A);
                    self.alu(Alu::Sub, x[1]);
                    self.put16(out, *dst, 1);
                    self.done16(out, *dst);
                }
                Width::B4 => self.bin32(BinOp::Sub, *dst, Value::Const(0), *a),
            },
            Op::Not { width, dst, a } => match width {
                Width::B1 => {
                    self.load_a(*a, 0);
                    self.ins(Word::Cpl);
                    self.give8(*dst);
                }
                Width::B2 => {
                    let (x, out) = ([0, 1].map(|k| self.byte(*a, k)), self.out16(*dst));
                    for (k, from) in x.into_iter().enumerate() {
                        self.take(from);
                        self.ins(Word::Cpl);
                        self.put16(out, *dst, k as u32);
                    }
                    self.done16(out, *dst);
                }
                Width::B4 => {
                    self.def(*dst);
                    for k in 0..4 {
                        self.load_a(*a, k);
                        self.ins(Word::Cpl);
                        self.put(*dst, k);
                    }
                }
            },
            Op::Widen { from, to, signed, dst, a } => self.widen(*from, *to, *signed, *dst, *a),
            Op::Copy { width, dst, a } => self.copy(*width, *dst, *a),
            Op::Fresh { dst } => self.def(*dst),
            Op::AddressOf { dst, place } => {
                let want = self.sum_of(place);
                self.sum(want);
                self.give16(*dst);
            }
            Op::Load { width, dst, from } => self.load(*width, *dst, from),
            Op::Store { width, to, a } => self.store(*width, to, *a),
            Op::CopyMemory { to, from, len, .. } => self.keeping(op, |s| s.copy_memory(to, from, *len)),
            Op::Call { func, args, dst } => {
                self.keeping(op, |s| s.call(*func, args));
                if let Some(dst) = dst {
                    self.take_result(*func, *dst);
                }
            }
            Op::Asm { block, locals } => self.asm(*block, locals),
        }
    }

    fn asm(&mut self, block: usize, locals: &[(usize, Temp)]) {
        let mut pinned = 0;
        let mut homes = Vec::new();
        for (_, t) in locals {
            match self.loc[t.0 as usize] {
                Loc::Memory => homes.push((self.home(*t), self.f.temps[t.0 as usize].width.bytes())),
                l => pinned |= l.bits(),
            }
        }
        let called = self.cx.p.asms[block].names.iter().filter_map(|n| match n.1 {
            AsmName::Value(hir::Value::Address(Symbol::Func(f), _)) => Some(f),
            _ => None,
        });
        let called = called.filter(|f| self.cx.p.funcs[*f].vector.is_none());
        let call = Call {
            runs: Runs::Asm(block),
            takes: pinned as u8,
            gives: pinned as u8,
            changes: ALL as u8,
            reads: homes.clone(),
            writes: homes,
            funcs: called.collect(),
        };
        self.ins(Word::Call(Box::new(call)));
        self.known = Known::default();
    }

    /// The instruction for the lowest byte, and for the others.
    fn words(&self, op: BinOp) -> [Alu; 2] {
        match op {
            BinOp::Add => [Alu::Add, Alu::Adc],
            BinOp::Sub => [Alu::Sub, Alu::Sbc],
            BinOp::And => [Alu::And; 2],
            BinOp::Or => [Alu::Or; 2],
            _ => [Alu::Xor; 2],
        }
    }

    /// `place op= value` in place. Gives how many operations that was.
    fn in_place(&mut self, ins: &[ir::Ins]) -> usize {
        let (i, k) = self.at;
        let [ir::Ins { op: Op::Load { width, dst: t, from }, .. }, ir::Ins { op: middle, .. }, ir::Ins { op: Op::Store { width: w, to, a: Value::Temp(r) }, .. }, ..] =
            ins
        else {
            return 0;
        };
        let Op::Bin { op, width: m, dst, a, b, .. } = middle else { return 0 };
        let gone = !self.after[i][k + 2].has(r.0 as usize) && (t == r || !self.after[i][k + 1].has(t.0 as usize));
        if w != width || m != width || from != to || dst != r || !gone || from.temps().any(|x| x == *t || x == *r) {
            return 0;
        }
        let (op, b) = match (a, b) {
            (Value::Temp(x), b) if x == t && *b != Value::Temp(*t) => (*op, *b),
            (b, Value::Temp(x)) if x == t && *b != Value::Temp(*t) && *op != BinOp::Sub => (*op, *b),
            _ => return 0,
        };
        let (op, b) = match (op, b) {
            (BinOp::Sub, Value::Const(n)) => (BinOp::Add, Value::Const(-n)),
            x => x,
        };
        if matches!(op, BinOp::Mul | BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr) || op.compares() {
            return 0;
        }
        if *width == Width::B4 {
            if op == BinOp::Sub {
                return 0;
            }
            let want = self.sum_of(from);
            self.sum(want);
            let (known, seen) = (self.known.hl, self.f.seen(from));
            let words = self.words(op);
            for k in 0..4 {
                let from = match b {
                    Value::Temp(t) => Arg::Mem(At::Home(self.home(t), k as i64)),
                    b => self.byte(b, k),
                };
                self.take(from);
                self.ins_with(Word::Alu(words[(k > 0) as usize], Arg::Hl), seen, None);
                self.ins(Word::Ld(if k < 3 { Arg::HlUp } else { Arg::Hl }, A));
            }
            self.moved(known, 3, &[]);
            return 3;
        }
        let in_registers =
            (0..width.bytes()).all(|k| matches!(self.byte(b, k), Arg::Imm(_) | Arg::R(R::B | R::C | R::D | R::E)));
        let through_a = *width == Width::B1 && op != BinOp::Sub;
        if !in_registers && !through_a {
            return 0;
        }
        let want = self.sum_of(from);
        self.sum(want);
        let seen = self.f.seen(from);
        if let (Width::B1, Value::Const(n)) = (width, b) {
            let n = low(n, 0);
            let one = match op {
                BinOp::Add if n == 1 => Some(Word::Inc(Arg::Hl)),
                BinOp::Add if n == 0xFF => Some(Word::Dec(Arg::Hl)),
                BinOp::Or if n.count_ones() == 1 => Some(Word::Set(n.trailing_zeros() as u8, Arg::Hl)),
                BinOp::And if (!n).count_ones() == 1 => Some(Word::Res((!n).trailing_zeros() as u8, Arg::Hl)),
                _ => None,
            };
            if let Some(word) = one {
                self.ins_with(word, seen, None);
                return 3;
            }
        }
        let words = self.words(op);
        if *width == Width::B1 {
            if in_registers {
                let y = self.byte(b, 0);
                self.ins_with(Word::Ld(A, Arg::Hl), seen, None);
                self.alu(words[0], y);
            } else {
                self.load_a(b, 0);
                self.ins_with(Word::Alu(words[0], Arg::Hl), seen, None);
            }
            self.ins(Word::Ld(Arg::Hl, A));
            return 3;
        }
        let known = self.known.hl;
        for k in 0..2 {
            let y = self.byte(b, k);
            self.ins_with(Word::Ld(A, Arg::Hl), seen, None);
            self.alu(words[k as usize], y);
            self.ins(Word::Ld(if k == 0 { Arg::HlUp } else { Arg::Hl }, A));
        }
        self.moved(known, 1, &[]);
        3
    }

    fn block(&mut self, i: usize, b: &ir::Block) -> Block {
        // some bits of a byte tested at the end
        let mut count = b.ins.len();
        let mut test = None;
        if let (
            ir::End::Branch {
                cond: Cond { op: op @ (BinOp::Eq | BinOp::Ne), a: Value::Temp(t), b: Value::Const(0), .. },
                ..
            },
            Some(ir::Ins { op: Op::Bin { op: BinOp::And, width, dst, a, b: Value::Const(mask), .. }, .. }),
        ) = (&b.end, b.ins.last())
        {
            let bytes: Vec<u32> = (0..width.bytes()).filter(|k| low(*mask, *k) != 0).collect();
            let gone = b.end.next().all(|n| !self.needed_at(n, *t));
            if let ([k], true, true) = (&bytes[..], dst == t, gone) {
                test = Some((*a, *k, low(*mask, *k), *op));
                count -= 1;
            }
        }
        let mut k = 0;
        while k < count {
            self.at = (i, k);
            self.span = b.ins[k].span;
            let done = self.in_place(&b.ins[k..count]);
            if done == 0 {
                self.op(&b.ins[k].op);
            }
            k += done.max(1);
        }
        self.at = (i, b.ins.len());
        self.span = b.end_span;
        let end = match &b.end {
            ir::End::Jump(to) => End::Jump(*to),
            ir::End::Branch { cond, yes, no } => {
                let cc = match test {
                    Some((a, k, mask, op)) => {
                        let there = self.byte(a, k);
                        match there {
                            Arg::R(_) if mask.count_ones() == 1 && !self.in_a(a, k) => {
                                self.ins(Word::Bit(mask.trailing_zeros() as u8, there));
                            }
                            _ => {
                                self.load_a(a, k);
                                if mask == 0xFF {
                                    self.test();
                                } else {
                                    self.alu(Alu::And, num(mask));
                                }
                            }
                        }
                        if op == BinOp::Eq {
                            Cc::Eq
                        } else {
                            Cc::Ne
                        }
                    }
                    None => self.compare(cond),
                };
                End::Branch { cc, yes: *yes, no: *no }
            }
            ir::End::Return(v) => {
                if let Some((v, width)) = v {
                    self.leave(*v, *width);
                }
                End::Return
            }
        };
        Block { ins: std::mem::take(&mut self.out), end, end_span: b.end_span, depth: b.depth }
    }

    fn needed_at(&self, block: usize, t: Temp) -> bool {
        alloc::needed_before(self.f, &self.after, block).has(t.0 as usize)
    }

    fn leave(&mut self, v: Value, width: Width) {
        match (width, self.cx.signature(self.f.func).ret.0) {
            (Width::B1, None) => self.load_a(v, 0),
            (Width::B1, Some(l)) => {
                let Loc::R(r) = l else { unreachable!("a byte has one register") };
                if self.in_a(v, 0) {
                    self.ld(r, A);
                } else {
                    let from = self.byte(v, 0);
                    self.ld(r, from);
                }
            }
            (Width::B2, None) => self.to_hl(v),
            (Width::B2, Some(l)) => {
                let Loc::Pair(p) = l else { unreachable!("16 bits have a pair") };
                let moves = self.pair_moves(p, v).to_vec();
                self.arrange(moves);
            }
            (Width::B4, _) => self.fill(Home::Result(self.f.func), v, 4),
        }
    }
}

impl From<Temp> for Value {
    fn from(t: Temp) -> Value {
        Value::Temp(t)
    }
}

fn low_of(at: At) -> Arg {
    match at {
        At::Fixed(n) => num(low(n, 0)),
        at => Arg::Imm(Imm::Low(at)),
    }
}

fn high_of(at: At) -> Arg {
    match at {
        At::Fixed(n) => num(low(n, 1)),
        at => Arg::Imm(Imm::High(at)),
    }
}
