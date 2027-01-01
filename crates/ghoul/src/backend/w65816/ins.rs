//! The 65816's instructions as the backend handles them, and what each one reads and changes. X and Y
//! are always 16 bits wide, and A is 16 or 8.

pub use crate::backend::accumulator::code::*;
use crate::ir::Temp;
use necroassembler::Span;

/// How wide A must be for an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Byte,
    Word,
    /// Either will do, as only the low byte matters or nothing else can be there.
    Either,
}

/// Something known when the program is assembled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Imm {
    Num(u16),
    /// An address without its bank.
    Low(Address),
    Bank(Address),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    None,
    Imm(Imm),
    /// In bank 0.
    Mem(Mem),
    /// With its bank; the index can only be X.
    Long(Mem),
    /// `(p)`, or with true `(p),Y`
    Near(Home, bool),
    /// `[p]`, or with true `[p],Y`
    Far(Home, bool),
}

impl Arg {
    pub fn home(h: Home, byte: u32) -> Arg {
        Arg::Mem(Mem { base: Base::Home(h), offset: byte as i64, index: None })
    }

    pub fn num(n: u16) -> Arg {
        Arg::Imm(Imm::Num(n))
    }

    /// True if X and Y can be stored there.
    pub fn plain(self) -> bool {
        matches!(self, Arg::Mem(Mem { index: None, .. }))
    }

    /// True if `STZ` and the instructions that change memory can reach it.
    pub fn changes(self) -> bool {
        matches!(self, Arg::Mem(Mem { index: None | Some(Reg::X), .. }))
    }
}

/// True if a register can be loaded from there.
pub fn loads(r: Reg, arg: Arg) -> bool {
    match arg {
        _ if r == Reg::A => true,
        Arg::Imm(_) => true,
        Arg::Mem(m) => m.index != Some(r),
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Word {
    Load(Reg),
    Store(Reg),
    /// Stores 0.
    Zero,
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
    /// Of a register.
    Up(Reg),
    Down(Reg),
    /// Changes round the two halves of A.
    Swap,
    Clc,
    Sec,
    Call(Box<Call>),
    /// Copies A + 1 bytes from X on to Y on, each in the bank of an address, or else in bank 0.
    Copy {
        from: Option<Address>,
        to: Option<Address>,
    },
    /// Makes A 8 bits wide, or 16.
    Narrow,
    Widen,
    /// Nothing: a pinned local has a value from here on.
    Mark,
}

pub type Block = crate::backend::accumulator::code::Block<Ins>;
pub type Code = crate::backend::accumulator::code::Code<Ins>;

#[derive(Clone, Debug)]
pub struct Ins {
    pub word: Word,
    pub arg: Arg,
    /// For X and Y, `Either` says that only the low byte matters.
    pub size: Size,
    pub span: Span,
    /// Reads something that the program must be seen to read.
    pub keep: bool,
    /// The pinned locals it uses, and with true those it gives a value.
    pub pins: Vec<(Temp, bool)>,
    /// A number of its own in the function.
    pub id: u32,
}

impl Step for Ins {
    const UNIT: u32 = 2;

    fn unit(&self) -> Option<(Home, u32)> {
        match self.arg {
            Arg::Mem(Mem { base: Base::Home(h), offset, index: None }) if !matches!(h, Home::Slot(..)) => {
                Some((h, offset as u32))
            }
            _ => None,
        }
    }

    fn reads(&self) -> u8 {
        let index = match self.arg {
            Arg::Mem(Mem { index: Some(r), .. }) | Arg::Long(Mem { index: Some(r), .. }) => r.bit(),
            Arg::Near(_, true) | Arg::Far(_, true) => Reg::Y.bit(),
            _ => 0,
        };
        let a = if self.accumulator() { Reg::A.bit() } else { 0 };
        index
            | match &self.word {
                Word::Store(r) | Word::Move(r, _) | Word::Compare(r) | Word::Up(r) | Word::Down(r) => r.bit(),
                Word::Adc | Word::Sbc => Reg::A.bit() | C,
                Word::And | Word::Ora | Word::Eor | Word::Swap => Reg::A.bit(),
                Word::Asl | Word::Lsr => a,
                Word::Rol | Word::Ror => a | C,
                Word::Call(c) => c.takes,
                Word::Copy { .. } => ALL_REGS,
                Word::Load(_) | Word::Zero | Word::Inc | Word::Dec | Word::Clc | Word::Sec => 0,
                Word::Narrow | Word::Widen | Word::Mark => 0,
            }
    }

    fn writes(&self) -> u8 {
        let a = if self.accumulator() { Reg::A.bit() } else { 0 };
        match &self.word {
            Word::Load(r) | Word::Move(_, r) | Word::Up(r) | Word::Down(r) => r.bit() | NZ,
            Word::Adc | Word::Sbc => Reg::A.bit() | C | NZ | V,
            Word::And | Word::Ora | Word::Eor | Word::Swap => Reg::A.bit() | NZ,
            Word::Compare(_) => C | NZ,
            Word::Asl | Word::Lsr | Word::Rol | Word::Ror => a | C | NZ,
            Word::Inc | Word::Dec => NZ,
            Word::Clc | Word::Sec => C,
            Word::Call(c) => c.changes | C | NZ | V,
            // `PLB` changes the flags
            Word::Copy { .. } => ALL_REGS | NZ,
            Word::Store(_) | Word::Zero | Word::Narrow | Word::Widen | Word::Mark => 0,
        }
    }

    fn reads_unit(&self) -> bool {
        !matches!(self.word, Word::Store(_) | Word::Zero)
    }

    fn writes_unit(&self) -> bool {
        matches!(self.word, Word::Store(_) | Word::Zero | Word::Inc | Word::Dec)
            || matches!(self.word, Word::Asl | Word::Lsr | Word::Rol | Word::Ror) && !self.accumulator()
    }

    fn pointer(&self) -> Option<(Home, u32)> {
        match self.arg {
            Arg::Near(h, _) => Some((h, 2)),
            Arg::Far(h, _) => Some((h, 4)),
            _ => None,
        }
    }

    fn call(&self) -> Option<&Call> {
        if let Word::Call(c) = &self.word {
            Some(c)
        } else {
            None
        }
    }

    fn homes(&self) -> Vec<(Home, u32)> {
        let mut out = Vec::new();
        if let Arg::Mem(Mem { base: Base::Home(h), offset, .. }) = self.arg {
            // a local in memory has its own size
            out.push((h, if let Home::Slot(..) = h { 1 } else { offset as u32 + 2 }));
        }
        if let Arg::Imm(Imm::Low(Address::Home(h, _)) | Imm::Bank(Address::Home(h, _))) = self.arg {
            out.push((h, 1));
        }
        out.extend(self.pointer());
        if let Word::Call(c) = &self.word {
            out.extend(c.reads.iter().chain(&c.writes));
        }
        out
    }

    fn pins(&self) -> &[(Temp, bool)] {
        &self.pins
    }

    fn span(&self) -> Span {
        self.span
    }
}

impl Ins {
    fn accumulator(&self) -> bool {
        self.arg == Arg::None
    }

    /// True for a width of A of 8 bits, false for 16, and none if it does not matter.
    pub fn mode(&self) -> Option<bool> {
        match &self.word {
            Word::Load(r) | Word::Store(r) | Word::Compare(r) | Word::Up(r) | Word::Down(r) if *r != Reg::A => None,
            // these copy all 16 bits whatever the width of A
            Word::Move(_, r) if *r != Reg::A => None,
            Word::Swap | Word::Clc | Word::Sec | Word::Narrow | Word::Widen | Word::Mark => None,
            Word::Call(_) | Word::Copy { .. } => Some(false),
            _ => match self.size {
                Size::Byte => Some(true),
                Size::Word => Some(false),
                Size::Either => None,
            },
        }
    }

    /// Roughly what it takes, with homes in the direct page.
    pub fn cycles(&self, byte: bool) -> u64 {
        let ours = match &self.word {
            Word::Load(r) | Word::Store(r) | Word::Compare(r) => *r != Reg::A,
            _ => false,
        };
        let more = (ours || !byte) as u64;
        let by = match self.arg {
            Arg::None => 2,
            Arg::Imm(_) => 2 + more,
            Arg::Mem(Mem { base: Base::Home(h), index: None, .. }) if !matches!(h, Home::Slot(..)) => 3 + more,
            Arg::Mem(Mem { index: None, .. }) => 4 + more,
            Arg::Mem(_) | Arg::Long(_) | Arg::Near(..) => 5 + more,
            Arg::Far(..) => 6 + more,
        };
        match self.word {
            Word::Asl | Word::Lsr | Word::Rol | Word::Ror | Word::Inc | Word::Dec if !self.accumulator() => {
                by + 2 + more
            }
            Word::Call(_) => 12,
            Word::Copy { .. } => 14,
            Word::Narrow | Word::Widen | Word::Swap => 3,
            Word::Mark => 0,
            _ => by,
        }
    }

    /// The bytes it takes at most.
    pub fn bytes(&self) -> u32 {
        match (&self.word, self.arg) {
            (Word::Mark, _) => 0,
            (Word::Call(_), _) => 3,
            (Word::Copy { .. }, _) => 5,
            (Word::Narrow | Word::Widen, _) => 2,
            (_, Arg::None) => 1,
            (_, Arg::Near(..) | Arg::Far(..)) => 2,
            (_, Arg::Imm(_) | Arg::Mem(_)) => 3,
            (_, Arg::Long(_)) => 4,
        }
    }
}
