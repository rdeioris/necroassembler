//! 68000 instructions as the backend sees them until they are written out.

use crate::hir::Symbol;
use crate::ir::Width;
use necroassembler::Span;

/// 0 to 7 are d0 to d7 and 8 to 15 a0 to a7; the rest have no register yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reg(pub u32);

pub const D0: Reg = Reg(0);
pub const D1: Reg = Reg(1);
pub const A0: Reg = Reg(8);
pub const A1: Reg = Reg(9);
/// The first number that is not a register of the machine.
pub const FIRST: u32 = 16;
/// What a function call and an `asm` block can change.
pub const SCRATCH: [Reg; 4] = [D0, D1, A0, A1];

impl Reg {
    pub fn is_real(self) -> bool {
        self.0 < FIRST
    }

    pub fn parse(name: &str) -> Reg {
        let n = name[1..].parse::<u32>().expect("the checker allows registers only");
        Reg(if name.starts_with('a') { n + 8 } else { n })
    }
}

impl std::fmt::Display for Reg {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self.0 {
            15 => f.write_str("sp"),
            n @ 0..=7 => write!(f, "d{n}"),
            n @ 8..=14 => write!(f, "a{}", n - 8),
            n => write!(f, "r{n}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    Symbol(Symbol),
    Fixed,
    Reg(Reg),
    /// `(an)+`
    Next(Reg),
    /// A local in memory.
    Slot(usize),
    /// A value that got no register.
    Spill(usize),
    /// What a caller pushed for this function.
    Param,
    /// What this function passes on to those it calls.
    Arg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mem {
    pub base: Base,
    /// The register is sign-extended if it is a word.
    pub index: Option<(Reg, Width)>,
    pub offset: i64,
}

impl Mem {
    pub fn new(base: Base, offset: i64) -> Mem {
        Mem { base, index: None, offset }
    }

    pub fn regs(&self) -> impl Iterator<Item = Reg> {
        let base = if let Base::Reg(r) | Base::Next(r) = self.base { Some(r) } else { None };
        base.into_iter().chain(self.index.map(|i| i.0))
    }

    fn regs_mut(&mut self) -> impl Iterator<Item = &mut Reg> {
        let base = if let Base::Reg(r) | Base::Next(r) = &mut self.base { Some(r) } else { None };
        base.into_iter().chain(self.index.as_mut().map(|i| &mut i.0))
    }
}

/// An operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ea {
    None,
    Reg(Reg),
    Imm(i64),
    /// `#name+offset`
    Address(Symbol, i64),
    Mem(Mem),
}

impl Ea {
    pub fn reg(self) -> Option<Reg> {
        if let Ea::Reg(r) = self {
            Some(r)
        } else {
            None
        }
    }

    pub fn is_mem(self) -> bool {
        matches!(self, Ea::Mem(_))
    }
}

/// A condition, by the CPU's own names.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cc {
    Eq,
    Ne,
    /// Signed.
    Lt,
    Le,
    Gt,
    Ge,
    /// Unsigned.
    Cs,
    Ls,
    Hi,
    Cc,
    Mi,
    Pl,
}

impl Cc {
    pub fn text(self) -> &'static str {
        match self {
            Cc::Eq => "eq",
            Cc::Ne => "ne",
            Cc::Lt => "lt",
            Cc::Le => "le",
            Cc::Gt => "gt",
            Cc::Ge => "ge",
            Cc::Cs => "cs",
            Cc::Ls => "ls",
            Cc::Hi => "hi",
            Cc::Cc => "cc",
            Cc::Mi => "mi",
            Cc::Pl => "pl",
        }
    }

    pub fn opposite(self) -> Cc {
        match self {
            Cc::Eq => Cc::Ne,
            Cc::Ne => Cc::Eq,
            Cc::Lt => Cc::Ge,
            Cc::Ge => Cc::Lt,
            Cc::Le => Cc::Gt,
            Cc::Gt => Cc::Le,
            Cc::Cs => Cc::Cc,
            Cc::Cc => Cc::Cs,
            Cc::Ls => Cc::Hi,
            Cc::Hi => Cc::Ls,
            Cc::Mi => Cc::Pl,
            Cc::Pl => Cc::Mi,
        }
    }
}

/// The routines for what the 68000 has no instruction for. They take `d0` and `d1`, and change nothing
/// else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Runtime {
    Multiply,
    /// The quotient in `d0`, the remainder in `d1`.
    DivideUnsigned,
    DivideSigned,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Move,
    /// A move into the low part of a register whose upper part is kept.
    Insert,
    Lea,
    Add,
    Sub,
    And,
    Or,
    Eor,
    /// `cmp src,dst`
    Cmp,
    Tst,
    /// `btst #src,dst`
    Btst,
    Neg,
    Not,
    /// From the next smaller width to `width`.
    Ext,
    Swap,
    /// Clears the low word.
    ClearLow,
    Shl,
    Shr,
    Asr,
    /// All ones if negative, or else zero.
    Sign,
    Mulu,
    Muls,
    Divu,
    Divs,
    /// Moves the remainder of a signed division down. It is 0 where the quotient was too large.
    Remainder,
    /// 0xFF or 0 in a byte.
    Set(Cc),
    /// `dbf` to a label inside the block: the registers of its loop are needed until it ends.
    Loop(usize),
    Label(usize),
    /// Registers with no value yet.
    Fresh,
    Call(usize),
    Runtime(Runtime),
    /// With the register of each local it names.
    Asm(usize, Vec<(usize, Reg)>),
}

/// The end of a block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Jump(usize),
    Branch { cc: Cc, yes: usize, no: usize },
    Return,
}

#[derive(Clone, Debug)]
pub struct Ins {
    pub kind: Kind,
    pub width: Width,
    pub src: Ea,
    pub dst: Ea,
    /// Registers it reads and changes besides its operands'.
    pub uses: Vec<Reg>,
    pub defs: Vec<Reg>,
    pub span: Span,
    /// Reads memory that must be read even if nothing uses the value.
    pub seen: bool,
}

impl Ins {
    /// True if it changes its destination rather than giving it a new value.
    pub fn keeps_dst(&self) -> bool {
        use Kind::*;
        !matches!(self.kind, Move | Lea | Set(_))
    }

    /// True if it writes its destination.
    pub fn writes_dst(&self) -> bool {
        !matches!(self.kind, Kind::Cmp | Kind::Tst | Kind::Btst)
    }

    pub fn reads(&self) -> Vec<Reg> {
        let mut out = self.uses.clone();
        match self.src {
            Ea::Reg(r) => out.push(r),
            Ea::Mem(m) => out.extend(m.regs()),
            _ => {}
        }
        match self.dst {
            Ea::Reg(r) if self.keeps_dst() => out.push(r),
            Ea::Mem(m) => out.extend(m.regs()),
            _ => {}
        }
        out
    }

    pub fn writes(&self) -> Vec<Reg> {
        let mut out = self.defs.clone();
        if let (Ea::Reg(r), true) = (self.dst, self.writes_dst()) {
            out.push(r);
        }
        for ea in [self.src, self.dst] {
            if let Ea::Mem(Mem { base: Base::Next(r), .. }) = ea {
                out.push(r);
            }
        }
        out
    }

    /// Every register it names, to be changed.
    pub fn regs_mut(&mut self) -> Vec<&mut Reg> {
        let mut out: Vec<&mut Reg> = Vec::new();
        for ea in [&mut self.src, &mut self.dst] {
            match ea {
                Ea::Reg(r) => out.push(r),
                Ea::Mem(m) => out.extend(m.regs_mut()),
                _ => {}
            }
        }
        out.extend(&mut self.uses);
        out.extend(&mut self.defs);
        if let Kind::Asm(_, locals) = &mut self.kind {
            out.extend(locals.iter_mut().map(|l| &mut l.1));
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub ins: Vec<Ins>,
    pub end: End,
    pub end_span: Span,
    pub depth: u32,
    /// What the end reads: the register of the result.
    pub end_uses: Vec<Reg>,
}

/// What stands for a value that has no register yet.
#[derive(Clone, Debug)]
pub struct Virtual {
    /// An address register, or a data register.
    pub address: bool,
    pub width: Width,
    /// The register it must have.
    pub pin: Option<Reg>,
    /// The local it is.
    pub local: Option<usize>,
    /// It can't go to memory.
    pub kept: bool,
}

/// One function's instructions.
#[derive(Clone, Debug)]
pub struct Code {
    pub func: usize,
    pub blocks: Vec<Block>,
    pub regs: Vec<Virtual>,
    /// The sizes of the locals in memory.
    pub slots: Vec<u32>,
    pub spills: usize,
    /// The bytes it needs to pass values on the stack.
    pub args: u32,
    /// Labels inside blocks are numbered from here.
    pub labels: usize,
}

impl Code {
    pub fn virtual_of(&self, r: Reg) -> Option<&Virtual> {
        r.0.checked_sub(FIRST).map(|i| &self.regs[i as usize])
    }

    pub fn is_address(&self, r: Reg) -> bool {
        self.virtual_of(r).map_or(r.0 >= 8, |v| v.address)
    }

    pub fn new_reg(&mut self, address: bool, width: Width) -> Reg {
        self.regs.push(Virtual { address, width, pin: None, local: None, kept: false });
        Reg(FIRST + self.regs.len() as u32 - 1)
    }
}
