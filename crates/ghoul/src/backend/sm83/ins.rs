//! The SM83's instructions as the backend handles them, and what each one reads and changes.

pub use crate::backend::accumulator::code::{Call, Cc, End, Home, Runs, Step, SymbolKey};
use crate::ir::Temp;
use necroassembler::Span;

/// The registers of eight bits, in the order of their bits in a mask. Number 6 is the memory at HL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum R {
    B = 0,
    C = 1,
    D = 2,
    E = 3,
    H = 4,
    L = 5,
    A = 7,
}

impl R {
    pub fn bit(self) -> u16 {
        1 << self as u16
    }

    pub fn text(self) -> &'static str {
        ["B", "C", "D", "E", "H", "L", "", "A"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pair {
    BC,
    DE,
    HL,
}

impl Pair {
    /// Its register with byte 0 or 1 of the value.
    pub fn byte(self, k: u32) -> R {
        let (high, low) = match self {
            Pair::BC => (R::B, R::C),
            Pair::DE => (R::D, R::E),
            Pair::HL => (R::H, R::L),
        };
        if k == 0 {
            low
        } else {
            high
        }
    }

    pub fn bits(self) -> u16 {
        self.byte(0).bit() | self.byte(1).bit()
    }

    pub fn text(self) -> &'static str {
        ["BC", "DE", "HL"][self as usize]
    }
}

pub const C: u16 = 0x100;
pub const Z: u16 = 0x200;
/// B, C, D and E, which values live in.
pub const VALUES: u16 = 0x0F;
/// Every register, but not the flags.
pub const ALL: u16 = 0xBF;

/// The address of something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum At {
    Symbol(SymbolKey, i64),
    Home(Home, i64),
    Fixed(i64),
}

impl At {
    pub fn plus(self, n: i64) -> At {
        match self {
            At::Symbol(s, o) => At::Symbol(s, o + n),
            At::Home(h, o) => At::Home(h, o + n),
            At::Fixed(o) => At::Fixed(o + n & 0xFFFF),
        }
    }
}

/// A byte known when the program is assembled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Imm {
    Num(u8),
    Low(At),
    High(At),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    R(R),
    Imm(Imm),
    /// The memory at HL, and the same with a step of HL after it. Only A goes with the second.
    Hl,
    HlUp,
    /// The memory at BC or DE, and at a known address. Only A goes there and comes from there.
    Pair(Pair),
    Mem(At),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alu {
    Add,
    Adc,
    Sub,
    Sbc,
    And,
    Xor,
    Or,
    Cp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Rl,
    Rr,
    Sla,
    Sra,
    Swap,
    Srl,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Word {
    /// To the first from the second.
    Ld(Arg, Arg),
    /// A number or an address in a pair.
    Set16(Pair, At),
    Alu(Alu, Arg),
    Inc(Arg),
    Dec(Arg),
    Inc16(Pair),
    Dec16(Pair),
    AddHl(Pair),
    Turn(Turn, Arg),
    /// The short rotations of A, through the carry.
    Rla,
    Rra,
    Bit(u8, Arg),
    Res(u8, Arg),
    Set(u8, Arg),
    Cpl,
    /// 1 in A if the condition holds, and 0 if not.
    Flag(Cc),
    Push(Pair),
    Pop(Pair),
    Call(Box<Call>),
}

pub type Block = crate::backend::accumulator::code::Block<Ins>;
pub type Code = crate::backend::accumulator::code::Code<Ins>;

#[derive(Clone, Debug)]
pub struct Ins {
    pub word: Word,
    pub span: Span,
    /// Reads something that the program must be seen to read.
    pub keep: bool,
    /// The byte of a value in memory that it reaches through HL.
    pub home: Option<(Home, u32)>,
}

/// The flags a condition looks at.
pub fn looks_at(cc: Cc) -> u16 {
    match cc {
        Cc::Cs | Cc::Cc => C,
        _ => Z,
    }
}

impl Arg {
    fn inside(self) -> u16 {
        match self {
            Arg::R(r) => r.bit(),
            Arg::Hl | Arg::HlUp => Pair::HL.bits(),
            Arg::Pair(p) => p.bits(),
            _ => 0,
        }
    }

    pub fn is_memory(self) -> bool {
        matches!(self, Arg::Hl | Arg::HlUp | Arg::Pair(_) | Arg::Mem(_))
    }
}

impl Ins {
    /// The registers and flags it reads, and those it changes.
    pub fn effects(&self) -> (u16, u16) {
        let a = R::A.bit();
        let hl = Pair::HL.bits();
        // what is changed in place
        let own = |x: Arg| if let Arg::R(r) = x { r.bit() } else { 0 };
        match &self.word {
            Word::Ld(to, from) => {
                let to_reads = if to.is_memory() { to.inside() } else { 0 };
                let steps = if *to == Arg::HlUp || *from == Arg::HlUp { hl } else { 0 };
                (to_reads | from.inside(), own(*to) | steps)
            }
            Word::Set16(p, _) => (0, p.bits()),
            Word::Alu(op, x) => {
                let carry = if matches!(op, Alu::Adc | Alu::Sbc) { C } else { 0 };
                // these give the same whatever A holds
                let none = matches!(op, Alu::Sub | Alu::Xor) && *x == Arg::R(R::A);
                // and these leave it as it is
                let same = matches!(op, Alu::Or | Alu::And) && *x == Arg::R(R::A);
                let result = if *op == Alu::Cp || same { 0 } else { a };
                (if none { 0 } else { a | carry | x.inside() }, result | C | Z)
            }
            Word::Inc(x) | Word::Dec(x) => (x.inside(), own(*x) | Z),
            Word::Inc16(p) | Word::Dec16(p) => (p.bits(), p.bits()),
            Word::AddHl(p) => (hl | p.bits(), hl | C),
            Word::Turn(t, x) => (x.inside() | if matches!(t, Turn::Rl | Turn::Rr) { C } else { 0 }, own(*x) | C | Z),
            Word::Rla | Word::Rra => (a | C, a | C | Z),
            Word::Bit(_, x) => (x.inside(), Z),
            Word::Res(_, x) | Word::Set(_, x) => (x.inside(), own(*x)),
            Word::Cpl => (a, a),
            Word::Flag(cc) => (looks_at(*cc), a | C | Z),
            Word::Push(p) => (p.bits(), 0),
            Word::Pop(p) => (0, p.bits()),
            Word::Call(c) => (c.takes as u16, c.changes as u16 | c.gives as u16 | C | Z),
        }
    }

    fn args(&self) -> [Option<Arg>; 2] {
        match &self.word {
            Word::Ld(a, b) => [Some(*a), Some(*b)],
            Word::Alu(_, x)
            | Word::Inc(x)
            | Word::Dec(x)
            | Word::Turn(_, x)
            | Word::Bit(_, x)
            | Word::Res(_, x)
            | Word::Set(_, x) => [Some(*x), None],
            _ => [None, None],
        }
    }
}

/// Only memory is followed through these, as they have more registers than `Step` knows of.
impl Step for Ins {
    const UNIT: u32 = 1;
    const ZERO_PAGE_POINTERS: bool = false;

    fn unit(&self) -> Option<(Home, u32)> {
        if self.home.is_some() {
            return self.home;
        }
        self.args().into_iter().flatten().find_map(|x| match x {
            Arg::Mem(At::Home(h, n)) if !matches!(h, Home::Slot(..)) => Some((h, n as u32)),
            _ => None,
        })
    }

    fn reads_unit(&self) -> bool {
        !matches!(&self.word, Word::Ld(to, _) if to.is_memory())
    }

    fn writes_unit(&self) -> bool {
        matches!(&self.word, Word::Ld(to, _) if to.is_memory())
            || matches!(&self.word, Word::Inc(x) | Word::Dec(x) | Word::Turn(_, x) | Word::Res(_, x)
                | Word::Set(_, x) if x.is_memory())
    }

    fn reads(&self) -> u8 {
        0
    }

    fn writes(&self) -> u8 {
        0
    }

    fn pointer(&self) -> Option<(Home, u32)> {
        None
    }

    fn call(&self) -> Option<&Call> {
        if let Word::Call(c) = &self.word {
            Some(c)
        } else {
            None
        }
    }

    fn homes(&self) -> Vec<(Home, u32)> {
        let mut out: Vec<(Home, u32)> = self.home.iter().map(|h| (h.0, h.1 + 1)).collect();
        let mut add = |at: &At| {
            if let At::Home(h, n) = at {
                out.push((*h, *n as u32 + 1));
            }
        };
        for x in self.args().into_iter().flatten() {
            if let Arg::Mem(at) | Arg::Imm(Imm::Low(at) | Imm::High(at)) = &x {
                add(at);
            }
        }
        if let Word::Set16(_, at) = &self.word {
            add(at);
        }
        if let Word::Call(c) = &self.word {
            out.extend(c.reads.iter().chain(&c.writes));
        }
        out
    }

    fn pins(&self) -> &[(Temp, bool)] {
        &[]
    }

    fn span(&self) -> Span {
        self.span
    }
}
