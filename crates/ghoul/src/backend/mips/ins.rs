//! R3000 instructions as the backend sees them until they are written out.

use crate::hir::Symbol;
use crate::ir::Width;
use necroassembler::Span;

/// 0 to 31 are the CPU's own; the rest have no register yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reg(pub u32);

pub const ZERO: Reg = Reg(0);
pub const V0: Reg = Reg(2);
pub const A0: Reg = Reg(4);
pub const K0: Reg = Reg(26);
pub const K1: Reg = Reg(27);
pub const GP: Reg = Reg(28);
pub const SP: Reg = Reg(29);
pub const RA: Reg = Reg(31);
/// Where the CPU leaves products and quotients, for the delay slots only.
pub const HI: Reg = Reg(32);
pub const LO: Reg = Reg(33);
/// The first number that is not a register of the machine.
pub const FIRST: u32 = 32;

const NAMES: [&str; 34] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "s0", "s1", "s2",
    "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp", "ra", "hi", "lo",
];

/// What a function call and an `asm` block can change: `v0`, `v1`, `a0`-`a3` and `t0`-`t9`.
pub const SCRATCH: [Reg; 16] = {
    let mut all = [Reg(0); 16];
    let mut i = 0;
    while i < 14 {
        all[i] = Reg(i as u32 + 2);
        i += 1;
    }
    all[14] = Reg(24);
    all[15] = Reg(25);
    all
};

/// What a function leaves as it was: `s0`-`s7` and `fp`.
pub const KEPT: [Reg; 9] = [Reg(16), Reg(17), Reg(18), Reg(19), Reg(20), Reg(21), Reg(22), Reg(23), Reg(30)];

impl Reg {
    pub fn is_real(self) -> bool {
        self.0 < FIRST
    }

    /// From a name without its `$`.
    pub fn parse(name: &str) -> Reg {
        Reg(NAMES.iter().position(|n| *n == name).expect("the checker allows registers only") as u32)
    }

    /// Its bit in a set of registers.
    pub fn bit(self) -> u64 {
        1 << self.0
    }
}

impl std::fmt::Display for Reg {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "${}", NAMES[self.0 as usize])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Base {
    Reg(Reg),
    /// A variable near `$gp`, from that register or from it with an index added.
    Near(Symbol, Reg),
    /// The low half of something's address, from a register with the high one.
    Low(Symbol, Reg),
    /// The offset is a whole address: its low half, from a register with the high one.
    Fixed(Reg),
    /// A local in memory, from `$sp` or from it with an index added.
    Slot(usize, Reg),
    /// A value that got no register.
    Spill(usize),
    /// What a caller put on the stack for this function.
    Param,
    /// What this function passes on to those it calls.
    Arg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mem {
    pub base: Base,
    pub offset: i64,
}

impl Mem {
    pub fn reg(&self) -> Option<Reg> {
        match self.base {
            Base::Reg(r) | Base::Near(_, r) | Base::Low(_, r) | Base::Fixed(r) | Base::Slot(_, r) => Some(r),
            Base::Spill(_) | Base::Param | Base::Arg => None,
        }
    }

    fn reg_mut(&mut self) -> Option<&mut Reg> {
        match &mut self.base {
            Base::Reg(r) | Base::Near(_, r) | Base::Low(_, r) | Base::Fixed(r) | Base::Slot(_, r) => Some(r),
            Base::Spill(_) | Base::Param | Base::Arg => None,
        }
    }
}

/// An operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Opnd {
    None,
    Reg(Reg),
    /// A number that fits the instruction.
    Imm(i64),
}

impl Opnd {
    pub fn reg(self) -> Option<Reg> {
        if let Opnd::Reg(r) = self {
            Some(r)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Alu {
    Add,
    Sub,
    And,
    Or,
    Xor,
    Nor,
    Shl,
    Shr,
    Asr,
    /// 1 if less, or else 0.
    Less,
    LessUnsigned,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Move,
    /// Any number of 32 bits, as a signed one.
    Number(i64),
    /// An address.
    Address(Symbol, i64),
    /// The high half of one, for `Base::Low`.
    High(Symbol, i64),
    /// The address of a local in memory.
    Local(usize, i64),
    Alu(Alu),
    Multiply,
    Divide {
        signed: bool,
        remainder: bool,
    },
    Load {
        width: Width,
        signed: bool,
    },
    /// Of `a`.
    Store(Width),
    /// From the address in `uses[0]` to the one in `uses[1]`, which both move on until the first is that in
    /// `a`. `defs` has them too, and the registers that hold what is copied in each turn.
    Copy(Width),
    /// A register with no value yet.
    Fresh,
    Call(usize),
    /// With the register of each local it names.
    Asm(usize, Vec<(usize, Reg)>),
}

impl Kind {
    /// True for what is the same wherever it is worked out.
    pub fn is_constant(&self) -> bool {
        matches!(self, Kind::Number(_) | Kind::Address(..) | Kind::High(..) | Kind::Local(..))
    }
}

/// What a branch tests. All but the first two are of `a` against zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cc {
    Eq,
    Ne,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Cc {
    pub fn opposite(self) -> Cc {
        match self {
            Cc::Eq => Cc::Ne,
            Cc::Ne => Cc::Eq,
            Cc::Less => Cc::GreaterEqual,
            Cc::GreaterEqual => Cc::Less,
            Cc::LessEqual => Cc::Greater,
            Cc::Greater => Cc::LessEqual,
        }
    }
}

/// The end of a block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Jump(usize),
    Branch { cc: Cc, a: Reg, b: Reg, yes: usize, no: usize },
    Return,
}

#[derive(Clone, Debug)]
pub struct Ins {
    pub kind: Kind,
    pub dst: Option<Reg>,
    pub a: Opnd,
    pub b: Opnd,
    pub mem: Option<Mem>,
    /// Registers it reads and changes besides its operands'.
    pub uses: Vec<Reg>,
    pub defs: Vec<Reg>,
    pub span: Span,
    /// Reads memory that must be read even if nothing uses the value.
    pub seen: bool,
}

impl Ins {
    pub fn new(kind: Kind, dst: Option<Reg>, a: Opnd, b: Opnd, span: Span) -> Ins {
        Ins { kind, dst, a, b, mem: None, uses: Vec::new(), defs: Vec::new(), span, seen: false }
    }

    pub fn reads(&self) -> Vec<Reg> {
        let mut out = self.uses.clone();
        out.extend([self.a.reg(), self.b.reg(), self.mem.and_then(|m| m.reg())].into_iter().flatten());
        out.retain(|r| !matches!(*r, ZERO | SP | GP));
        out
    }

    pub fn writes(&self) -> Vec<Reg> {
        self.defs.iter().copied().chain(self.dst).collect()
    }

    /// Every register it names, to be changed.
    pub fn regs_mut(&mut self) -> Vec<&mut Reg> {
        let mut out: Vec<&mut Reg> = Vec::new();
        for o in [&mut self.a, &mut self.b] {
            if let Opnd::Reg(r) = o {
                out.push(r);
            }
        }
        out.extend(self.mem.as_mut().and_then(|m| m.reg_mut()));
        out.extend(&mut self.dst);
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
    /// What a return leaves for the caller: the register of the result.
    pub end_uses: Vec<Reg>,
}

impl Block {
    /// The registers its end reads.
    pub fn end_reads(&self) -> Vec<Reg> {
        let mut out = self.end_uses.clone();
        if let End::Branch { a, b, .. } = self.end {
            out.extend([a, b].into_iter().filter(|r| *r != ZERO));
        }
        out
    }
}

/// What stands for a value that has no register yet.
#[derive(Clone, Debug, Default)]
pub struct Virtual {
    /// The register it must have.
    pub pin: Option<Reg>,
    /// The local it is.
    pub local: Option<usize>,
    /// It can't go to memory.
    pub kept: bool,
    /// What it always holds: it is worked out again rather than kept in memory.
    pub constant: Option<Kind>,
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
}

impl Code {
    pub fn virtual_of(&self, r: Reg) -> Option<&Virtual> {
        r.0.checked_sub(FIRST).map(|i| &self.regs[i as usize])
    }

    pub fn new_reg(&mut self) -> Reg {
        self.regs.push(Virtual::default());
        Reg(FIRST + self.regs.len() as u32 - 1)
    }
}
