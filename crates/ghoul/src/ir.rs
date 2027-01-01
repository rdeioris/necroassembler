//! Three-address code: blocks of simple operations on an unlimited number of temporaries. It names no
//! CPU, and keeps every read and write of memory that the source asks for, in order.

use crate::ast::BinOp;
use crate::hir::Symbol;
use necroassembler::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Width {
    B1,
    B2,
    B4,
}

impl Width {
    pub fn of(bytes: u32) -> Width {
        match bytes {
            1 => Width::B1,
            2 => Width::B2,
            _ => Width::B4,
        }
    }

    pub fn bytes(self) -> u32 {
        match self {
            Width::B1 => 1,
            Width::B2 => 2,
            Width::B4 => 4,
        }
    }

    pub fn bits(self) -> u32 {
        8 * self.bytes()
    }
}

/// A value while the function runs. Reading one at a smaller width than it was written with gives its
/// low bytes; reading at a larger one is never done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Temp(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Value {
    Temp(Temp),
    /// Only the bits of the width it is used at count.
    Const(i64),
    /// Where something is, plus an offset.
    Addr(Symbol, i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Base {
    Symbol(Symbol),
    /// The offset alone is the address.
    Fixed,
    Pointer(Temp),
    /// A local in memory: an index in `Function::slots`.
    Slot(usize),
}

/// Memory at `base + index + offset`. The index has no sign and is in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub base: Base,
    pub index: Option<(Temp, Width)>,
    /// The most the index can be while it stays inside what it indexes.
    pub most: i64,
    pub offset: i64,
}

impl Place {
    /// What an address points to.
    pub fn at(v: Value) -> Place {
        let (base, offset) = match v {
            Value::Temp(t) => (Base::Pointer(t), 0),
            Value::Const(n) => (Base::Fixed, n),
            Value::Addr(s, n) => (Base::Symbol(s), n),
        };
        Place { base, index: None, most: 0, offset }
    }

    pub fn slot(slot: usize) -> Place {
        Place { base: Base::Slot(slot), index: None, most: 0, offset: 0 }
    }

    pub fn plus(self, bytes: i64) -> Place {
        Place { offset: self.offset + bytes, ..self }
    }

    pub fn temps(&self) -> impl Iterator<Item = Temp> {
        let base = if let Base::Pointer(t) = self.base { Some(t) } else { None };
        base.into_iter().chain(self.index.map(|i| i.0))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A comparison gives 0 or 1, one byte wide; `width` is that of its sides. Of a shift, both sides
    /// have the width.
    Bin {
        op: BinOp,
        width: Width,
        signed: bool,
        dst: Temp,
        a: Value,
        b: Value,
    },
    /// 16 by 16 bits, with all 32 bits of the product.
    MulWide {
        signed: bool,
        dst: Temp,
        a: Value,
        b: Value,
    },
    Neg {
        width: Width,
        dst: Temp,
        a: Value,
    },
    Not {
        width: Width,
        dst: Temp,
        a: Value,
    },
    /// Widens a value. Narrowing one is a copy.
    Widen {
        from: Width,
        to: Width,
        signed: bool,
        dst: Temp,
        a: Value,
    },
    Copy {
        width: Width,
        dst: Temp,
        a: Value,
    },
    /// A new local with no value yet.
    Fresh {
        dst: Temp,
    },
    AddressOf {
        dst: Temp,
        place: Place,
    },
    Load {
        width: Width,
        dst: Temp,
        from: Place,
    },
    Store {
        width: Width,
        to: Place,
        a: Value,
    },
    /// Copies an array or a struct. Both addresses are multiples of `align`.
    CopyMemory {
        to: Place,
        from: Place,
        len: u32,
        align: u32,
    },
    Call {
        func: usize,
        /// Each with the width of its parameter.
        args: Vec<(Value, Width)>,
        dst: Option<Temp>,
    },
    /// Can read and change the locals it names, by number, and the pinned ones.
    Asm {
        block: usize,
        locals: Vec<(usize, Temp)>,
    },
}

#[derive(Clone, Debug)]
pub struct Ins {
    pub op: Op,
    /// The statement it comes from.
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cond {
    /// A comparison.
    pub op: BinOp,
    pub width: Width,
    pub signed: bool,
    pub a: Value,
    pub b: Value,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Jump(usize),
    Branch { cond: Cond, yes: usize, no: usize },
    Return(Option<(Value, Width)>),
}

impl End {
    pub fn next(&self) -> impl Iterator<Item = usize> {
        let (a, b) = match self {
            End::Jump(b) => (Some(*b), None),
            End::Branch { yes, no, .. } => (Some(*yes), Some(*no)),
            End::Return(_) => (None, None),
        };
        a.into_iter().chain(b)
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub ins: Vec<Ins>,
    pub end: End,
    pub end_span: Span,
    /// How many loops it is in.
    pub depth: u32,
}

#[derive(Clone, Debug)]
pub struct TempInfo {
    pub width: Width,
    /// Holds an address, by its type.
    pub address: bool,
    /// The local it is, by number.
    pub local: Option<usize>,
    /// A pinned local, or one that `asm` names: it keeps a register of its own.
    pub kept: bool,
    /// It counts the turns of a `for` loop by ones, from the first number until it is the second. That can
    /// be one more than its width holds.
    pub counts: Option<(i64, i64)>,
}

/// A local in memory.
#[derive(Clone, Debug)]
pub struct Slot {
    pub local: Option<usize>,
    pub size: u32,
    /// Its address is taken, so its accesses are as those of a top-level variable.
    pub seen: bool,
}

/// One function's code. Blocks are in the order they are laid out, and the first is the entry.
#[derive(Clone, Debug)]
pub struct Function {
    pub func: usize,
    pub temps: Vec<TempInfo>,
    /// What each parameter arrives in.
    pub params: Vec<Temp>,
    pub slots: Vec<Slot>,
    pub blocks: Vec<Block>,
}

impl Function {
    pub fn new_temp(&mut self, width: Width, address: bool) -> Temp {
        self.temps.push(TempInfo { width, address, local: None, kept: false, counts: None });
        Temp(self.temps.len() as u32 - 1)
    }

    /// True if an access must happen as written: all but those of constant data and of locals whose
    /// address is not taken.
    pub fn seen(&self, p: &Place) -> bool {
        match p.base {
            Base::Symbol(Symbol::Data(_)) => false,
            Base::Slot(s) => self.slots[s].seen,
            _ => true,
        }
    }
}

impl Op {
    /// The temporary it gives a value, `asm` aside.
    pub fn dst(&self) -> Option<Temp> {
        match self {
            Op::Bin { dst, .. }
            | Op::MulWide { dst, .. }
            | Op::Neg { dst, .. }
            | Op::Not { dst, .. }
            | Op::Widen { dst, .. }
            | Op::Copy { dst, .. }
            | Op::Fresh { dst }
            | Op::AddressOf { dst, .. }
            | Op::Load { dst, .. } => Some(*dst),
            Op::Call { dst, .. } => *dst,
            Op::Store { .. } | Op::CopyMemory { .. } | Op::Asm { .. } => None,
        }
    }

    pub fn values(&self) -> Vec<Value> {
        match self {
            Op::Bin { a, b, .. } | Op::MulWide { a, b, .. } => vec![*a, *b],
            Op::Neg { a, .. } | Op::Not { a, .. } | Op::Widen { a, .. } | Op::Copy { a, .. } | Op::Store { a, .. } => {
                vec![*a]
            }
            Op::Call { args, .. } => args.iter().map(|a| a.0).collect(),
            _ => Vec::new(),
        }
    }

    /// The values it reads, each with the width it reads it at.
    pub fn values_mut(&mut self) -> Vec<(&mut Value, Width)> {
        match self {
            Op::Bin { a, b, width, .. } => vec![(a, *width), (b, *width)],
            Op::MulWide { a, b, .. } => vec![(a, Width::B2), (b, Width::B2)],
            Op::Neg { a, width, .. }
            | Op::Not { a, width, .. }
            | Op::Widen { a, from: width, .. }
            | Op::Copy { a, width, .. }
            | Op::Store { a, width, .. } => vec![(a, *width)],
            Op::Call { args, .. } => args.iter_mut().map(|a| (&mut a.0, a.1)).collect(),
            _ => Vec::new(),
        }
    }

    pub fn places(&self) -> Vec<Place> {
        match self {
            Op::AddressOf { place, .. } => vec![*place],
            Op::Load { from, .. } => vec![*from],
            Op::Store { to, .. } => vec![*to],
            Op::CopyMemory { to, from, .. } => vec![*to, *from],
            _ => Vec::new(),
        }
    }

    pub fn places_mut(&mut self) -> Vec<&mut Place> {
        match self {
            Op::AddressOf { place, .. } => vec![place],
            Op::Load { from, .. } => vec![from],
            Op::Store { to, .. } => vec![to],
            Op::CopyMemory { to, from, .. } => vec![to, from],
            _ => Vec::new(),
        }
    }

    /// Every temporary it reads.
    pub fn uses(&self) -> Vec<Temp> {
        let mut out: Vec<Temp> = self.values().into_iter().filter_map(Value::temp).collect();
        out.extend(self.places().iter().flat_map(|p| p.temps().collect::<Vec<_>>()));
        if let Op::Asm { locals, .. } = self {
            out.extend(locals.iter().map(|l| l.1));
        }
        out
    }

    /// Every temporary it changes.
    pub fn defs(&self) -> Vec<Temp> {
        match self {
            Op::Asm { locals, .. } => locals.iter().map(|l| l.1).collect(),
            op => op.dst().into_iter().collect(),
        }
    }
}

impl Value {
    pub fn temp(self) -> Option<Temp> {
        if let Value::Temp(t) = self {
            Some(t)
        } else {
            None
        }
    }
}

impl End {
    pub fn values(&self) -> Vec<Value> {
        match self {
            End::Branch { cond, .. } => vec![cond.a, cond.b],
            End::Return(v) => v.iter().map(|v| v.0).collect(),
            End::Jump(_) => Vec::new(),
        }
    }

    pub fn values_mut(&mut self) -> Vec<(&mut Value, Width)> {
        match self {
            End::Branch { cond, .. } => vec![(&mut cond.a, cond.width), (&mut cond.b, cond.width)],
            End::Return(v) => v.iter_mut().map(|v| (&mut v.0, v.1)).collect(),
            End::Jump(_) => Vec::new(),
        }
    }

    pub fn uses(&self) -> impl Iterator<Item = Temp> {
        self.values().into_iter().filter_map(Value::temp)
    }
}

// --- text, for the tests and for looking at --------------------------------------------------------

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Value::Temp(t) => write!(f, "t{}", t.0),
            Value::Const(n) => write!(f, "{n}"),
            Value::Addr(s, 0) => write!(f, "&{}", symbol(*s)),
            Value::Addr(s, n) => write!(f, "&{}{n:+}", symbol(*s)),
        }
    }
}

fn symbol(s: Symbol) -> String {
    match s {
        Symbol::Var(i) => format!("var{i}"),
        Symbol::Data(i) => format!("data{i}"),
        Symbol::Func(i) => format!("func{i}"),
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut parts = Vec::new();
        match self.base {
            Base::Symbol(s) => parts.push(symbol(s)),
            Base::Fixed => {}
            Base::Pointer(t) => parts.push(format!("t{}", t.0)),
            Base::Slot(s) => parts.push(format!("slot{s}")),
        }
        parts.extend(self.index.map(|(t, _)| format!("t{}", t.0)));
        if self.base == Base::Fixed {
            parts.push(format!("${:X}", self.offset));
        } else if self.offset != 0 {
            parts.push(self.offset.to_string());
        }
        write!(f, "[{}]", parts.join("+"))
    }
}

impl std::fmt::Display for Function {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let kind = |width: Width, signed: bool| format!("{}{}", if signed { 'i' } else { 'u' }, width.bits());
        for (i, b) in self.blocks.iter().enumerate() {
            writeln!(f, "b{i}:")?;
            for ins in &b.ins {
                let dst = ins.op.dst().map_or(String::new(), |t| format!("t{} = ", t.0));
                let text = match &ins.op {
                    Op::Bin { op, width, signed, a, b, .. } => {
                        format!("{a} {} {b} {}", op.text(), kind(*width, *signed))
                    }
                    Op::MulWide { signed, a, b, .. } => format!("{a} * {b} wide {}", kind(Width::B2, *signed)),
                    Op::Neg { width, a, .. } => format!("-{a} {}", kind(*width, false)),
                    Op::Not { width, a, .. } => format!("~{a} {}", kind(*width, false)),
                    Op::Widen { from, to, signed, a, .. } => {
                        format!("{a} {} to {}", kind(*from, *signed), kind(*to, *signed))
                    }
                    Op::Copy { width, a, .. } => format!("{a} {}", kind(*width, false)),
                    Op::Fresh { .. } => "nothing".into(),
                    Op::AddressOf { place, .. } => format!("&{place}"),
                    Op::Load { width, from, .. } => format!("{from} {}", kind(*width, false)),
                    Op::Store { width, to, a } => format!("{to} = {a} {}", kind(*width, false)),
                    Op::CopyMemory { to, from, len, .. } => format!("{to} = {from} {len} bytes"),
                    Op::Call { func, args, .. } => {
                        let args: Vec<String> = args.iter().map(|a| a.0.to_string()).collect();
                        format!("func{func}({})", args.join(", "))
                    }
                    Op::Asm { block, .. } => format!("asm{block}"),
                };
                writeln!(f, "  {dst}{text}")?;
            }
            match &b.end {
                End::Jump(to) => writeln!(f, "  jump b{to}")?,
                End::Branch { cond: c, yes, no } => {
                    writeln!(f, "  if {} {} {} {} b{yes} else b{no}", c.a, c.op.text(), c.b, kind(c.width, c.signed))?
                }
                End::Return(None) => writeln!(f, "  return")?,
                End::Return(Some((v, _))) => writeln!(f, "  return {v}")?,
            }
        }
        Ok(())
    }
}
