//! What the code for a CPU with an accumulator and two index registers is made of, whatever its
//! instructions.

use crate::hir::Symbol;
use crate::ir::Temp;
use necroassembler::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reg {
    A,
    X,
    Y,
}

pub const REGS: [Reg; 3] = [Reg::A, Reg::X, Reg::Y];

impl Reg {
    pub fn parse(name: &str) -> Reg {
        match name {
            "a" => Reg::A,
            "x" => Reg::X,
            _ => Reg::Y,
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
    /// A routine of a CPU that has others, by its number.
    Own(u8, u32),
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
pub struct Block<I> {
    pub ins: Vec<I>,
    pub end: End,
    pub end_span: Span,
    pub depth: u32,
}

/// A function's code. The blocks are in the order they are laid out.
#[derive(Clone, Debug)]
pub struct Code<I> {
    pub func: usize,
    pub blocks: Vec<Block<I>>,
    /// The registers with the result, and its bytes in memory.
    pub gives: u8,
    pub result: u32,
}

/// An instruction, as far as following values through the code goes. Memory is followed in units: what one
/// instruction reads or writes of it, by the offset of its first byte.
pub trait Step {
    /// The bytes of a unit.
    const UNIT: u32;
    /// True if an address in memory is only followed in zero page.
    const ZERO_PAGE_POINTERS: bool = true;
    /// The registers and flags it needs, and those it changes.
    fn reads(&self) -> u8;
    fn writes(&self) -> u8;
    /// The unit of a home that it reads or writes, without an index. Locals in memory are left out, as what
    /// changes them can't be told.
    fn unit(&self) -> Option<(Home, u32)>;
    fn reads_unit(&self) -> bool;
    fn writes_unit(&self) -> bool;
    /// The home it goes through as a pointer, with the bytes of that.
    fn pointer(&self) -> Option<(Home, u32)>;
    fn call(&self) -> Option<&Call>;
    /// Every home it names, with the bytes up to the last it uses.
    fn homes(&self) -> Vec<(Home, u32)>;
    /// The pinned locals it uses, and with true those it gives a value.
    fn pins(&self) -> &[(Temp, bool)];
    fn span(&self) -> Span;
}
