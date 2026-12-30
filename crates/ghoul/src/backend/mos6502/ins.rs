//! The 6502's instructions as the backend handles them, and what each one reads and changes.

use crate::hir::Symbol;
use crate::ir::Temp;
use necroassembler::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reg {
    A,
    X,
    Y,
}

use Reg::*;

pub const REGS: [Reg; 3] = [A, X, Y];

impl Reg {
    pub fn parse(name: &str) -> Reg {
        match name {
            "a" => A,
            "x" => X,
            _ => Y,
        }
    }

    pub fn bit(self) -> u8 {
        1 << self as u8
    }

    pub fn text(self) -> &'static str {
        ["A", "X", "Y"][self as usize]
    }
}

/// The bits after those of the registers, for what else an instruction can leave behind.
pub const C: u8 = 8;
pub const NZ: u8 = 16;
pub const V: u8 = 32;
pub const ALL_REGS: u8 = 7;

/// Something of a function that has a fixed address, or of the routines for arithmetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Home {
    /// A function and one of its temporaries.
    Temp(usize, u32),
    /// A function and one of its locals in memory.
    Slot(usize, usize),
    /// Where a function leaves a result of 32 bits.
    Result(usize),
    /// What the routines for arithmetic work on, for each level of interrupt.
    Math(u8, u8),
}

/// The address of something, plus an offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Address {
    Symbol(SymbolKey, i64),
    Home(Home, i64),
}

/// A `Symbol` that can be sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SymbolKey {
    Var(usize),
    Data(usize),
    Func(usize),
}

impl From<Symbol> for SymbolKey {
    fn from(s: Symbol) -> SymbolKey {
        match s {
            Symbol::Var(i) => SymbolKey::Var(i),
            Symbol::Data(i) => SymbolKey::Data(i),
            Symbol::Func(i) => SymbolKey::Func(i),
        }
    }
}

impl From<SymbolKey> for Symbol {
    fn from(s: SymbolKey) -> Symbol {
        match s {
            SymbolKey::Var(i) => Symbol::Var(i),
            SymbolKey::Data(i) => Symbol::Data(i),
            SymbolKey::Func(i) => Symbol::Func(i),
        }
    }
}

/// A byte known when the program is assembled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Imm {
    Num(u8),
    Low(Address),
    High(Address),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    Home(Home),
    Symbol(Symbol),
    /// The offset alone is the address.
    Fixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mem {
    pub base: Base,
    pub offset: i64,
    pub index: Option<Reg>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    None,
    Imm(Imm),
    Mem(Mem),
    /// `(p),Y`
    Indirect(Home),
    /// `(p,X)`, with 0 in X.
    IndirectX(Home),
}

impl Arg {
    pub fn home(h: Home, byte: u32) -> Arg {
        Arg::Mem(Mem { base: Base::Home(h), offset: byte as i64, index: None })
    }

    pub fn num(n: u8) -> Arg {
        Arg::Imm(Imm::Num(n))
    }

    pub fn plain(self) -> bool {
        matches!(self, Arg::Imm(_) | Arg::Mem(Mem { index: None, .. }))
    }
}

/// One of the compiler's own routines, by the bytes of what it works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Routine {
    Multiply(u32),
    DivideUnsigned(u32),
    DivideSigned(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    Func(usize),
    Routine(u8, Routine),
    Asm(usize),
}

/// Code that is somewhere else, or that only the program knows.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub runs: Runs,
    /// The registers it reads, those it leaves a result in, and all that it changes.
    pub takes: u8,
    pub gives: u8,
    pub changes: u8,
    /// Memory it reads and changes, with the bytes.
    pub reads: Vec<(Home, u32)>,
    pub writes: Vec<(Home, u32)>,
    /// The functions it starts.
    pub funcs: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Word {
    Load(Reg),
    Store(Reg),
    /// Between A and another register.
    Move(Reg, Reg),
    Adc,
    Sbc,
    And,
    Ora,
    Eor,
    Compare(Reg),
    /// Of A, without an operand, or of memory.
    Asl,
    Lsr,
    Rol,
    Ror,
    Inc,
    Dec,
    /// Of X or Y.
    Up(Reg),
    Down(Reg),
    Clc,
    Sec,
    Call(Box<Call>),
    /// Nothing: a pinned local has a value from here on.
    Mark,
}

#[derive(Clone, Debug)]
pub struct Ins {
    pub word: Word,
    pub arg: Arg,
    pub span: Span,
    /// Reads something that the program must be seen to read.
    pub keep: bool,
    /// The pinned locals it uses, and with true those it gives a value.
    pub pins: Vec<(Temp, bool)>,
    /// A number of its own in the function.
    pub id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum Cc {
    Eq,
    Ne,
    Cs,
    Cc,
    Mi,
    Pl,
    Vs,
    Vc,
}

impl Cc {
    pub fn opposite(self) -> Cc {
        match self {
            Cc::Eq => Cc::Ne,
            Cc::Ne => Cc::Eq,
            Cc::Cs => Cc::Cc,
            Cc::Cc => Cc::Cs,
            Cc::Mi => Cc::Pl,
            Cc::Pl => Cc::Mi,
            Cc::Vs => Cc::Vc,
            Cc::Vc => Cc::Vs,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Cc::Eq => "BEQ",
            Cc::Ne => "BNE",
            Cc::Cs => "BCS",
            Cc::Cc => "BCC",
            Cc::Mi => "BMI",
            Cc::Pl => "BPL",
            Cc::Vs => "BVS",
            Cc::Vc => "BVC",
        }
    }

    pub fn reads(self) -> u8 {
        match self {
            Cc::Eq | Cc::Ne | Cc::Mi | Cc::Pl => NZ,
            Cc::Cs | Cc::Cc => C,
            Cc::Vs | Cc::Vc => V,
        }
    }
}

/// Where a block goes, by the numbers of blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Jump(usize),
    Branch { cc: Cc, yes: usize, no: usize },
    Return,
}

impl End {
    pub fn next(&self) -> impl Iterator<Item = usize> {
        let (a, b) = match self {
            End::Jump(b) => (Some(*b), None),
            End::Branch { yes, no, .. } => (Some(*yes), Some(*no)),
            End::Return => (None, None),
        };
        a.into_iter().chain(b)
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub ins: Vec<Ins>,
    pub end: End,
    pub end_span: Span,
    pub depth: u32,
}

/// A function's code. The blocks are in the order they are laid out.
#[derive(Clone, Debug)]
pub struct Code {
    pub func: usize,
    pub blocks: Vec<Block>,
    /// The registers with the result, and its bytes in memory.
    pub gives: u8,
    pub result: u32,
}

impl Ins {
    /// The byte of a home that it reads or writes, without an index. Locals in memory are left out, as
    /// what changes them can't be told.
    pub fn byte(&self) -> Option<(Home, u32)> {
        match self.arg {
            Arg::Mem(Mem { base: Base::Home(h), offset, index: None }) if !matches!(h, Home::Slot(..)) => {
                Some((h, offset as u32))
            }
            _ => None,
        }
    }

    fn accumulator(&self) -> bool {
        self.arg == Arg::None
    }

    /// The registers and flags it needs.
    pub fn reads(&self) -> u8 {
        let index = match self.arg {
            Arg::Mem(Mem { index: Some(r), .. }) => r.bit(),
            Arg::Indirect(_) => Y.bit(),
            Arg::IndirectX(_) => X.bit(),
            _ => 0,
        };
        let a = if self.accumulator() { A.bit() } else { 0 };
        index
            | match &self.word {
                Word::Store(r) | Word::Move(r, _) | Word::Compare(r) | Word::Up(r) | Word::Down(r) => r.bit(),
                Word::Adc | Word::Sbc => A.bit() | C,
                Word::And | Word::Ora | Word::Eor => A.bit(),
                Word::Asl | Word::Lsr => a,
                Word::Rol | Word::Ror => a | C,
                Word::Call(c) => c.takes,
                Word::Load(_) | Word::Inc | Word::Dec | Word::Clc | Word::Sec | Word::Mark => 0,
            }
    }

    /// The registers and flags it changes.
    pub fn writes(&self) -> u8 {
        let a = if self.accumulator() { A.bit() } else { 0 };
        match &self.word {
            Word::Load(r) | Word::Move(_, r) | Word::Up(r) | Word::Down(r) => r.bit() | NZ,
            Word::Adc | Word::Sbc => A.bit() | C | NZ | V,
            Word::And | Word::Ora | Word::Eor => A.bit() | NZ,
            Word::Compare(_) => C | NZ,
            Word::Asl | Word::Lsr | Word::Rol | Word::Ror => a | C | NZ,
            Word::Inc | Word::Dec => NZ,
            Word::Clc | Word::Sec => C,
            Word::Call(c) => c.changes | C | NZ | V,
            Word::Store(_) | Word::Mark => 0,
        }
    }

    /// True if it reads the byte of `byte`.
    pub fn reads_byte(&self) -> bool {
        !matches!(self.word, Word::Store(_))
    }

    /// True if it changes the byte of `byte`.
    pub fn writes_byte(&self) -> bool {
        matches!(self.word, Word::Store(_) | Word::Inc | Word::Dec)
            || matches!(self.word, Word::Asl | Word::Lsr | Word::Rol | Word::Ror) && !self.accumulator()
    }

    /// The home it goes through as a pointer.
    pub fn pointer(&self) -> Option<Home> {
        match self.arg {
            Arg::Indirect(h) | Arg::IndirectX(h) => Some(h),
            _ => None,
        }
    }

    /// Roughly what it takes, with homes in zero page.
    pub fn cycles(&self) -> u64 {
        let by = match self.arg {
            Arg::None | Arg::Imm(_) => 2,
            Arg::Mem(Mem { base: Base::Home(h), index: None, .. }) if !matches!(h, Home::Slot(..)) => 3,
            Arg::Mem(_) => 4,
            Arg::Indirect(_) => 5,
            Arg::IndirectX(_) => 6,
        };
        match self.word {
            Word::Asl | Word::Lsr | Word::Rol | Word::Ror | Word::Inc | Word::Dec if !self.accumulator() => by + 2,
            Word::Call(_) => 12,
            Word::Mark => 0,
            _ => by,
        }
    }
}
