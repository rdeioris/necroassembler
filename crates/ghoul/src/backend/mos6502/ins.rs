//! The 6502's instructions as the backend handles them, and what each one reads and changes.

pub use crate::backend::accumulator::code::*;
use crate::ir::Temp;
use necroassembler::Span;

/// A byte known when the program is assembled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Imm {
    Num(u8),
    Low(Address),
    High(Address),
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

pub type Block = crate::backend::accumulator::code::Block<Ins>;
pub type Code = crate::backend::accumulator::code::Code<Ins>;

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

impl Step for Ins {
    const UNIT: u32 = 1;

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
            Arg::Mem(Mem { index: Some(r), .. }) => r.bit(),
            Arg::Indirect(_) => Reg::Y.bit(),
            Arg::IndirectX(_) => Reg::X.bit(),
            _ => 0,
        };
        let a = if self.accumulator() { Reg::A.bit() } else { 0 };
        index
            | match &self.word {
                Word::Store(r) | Word::Move(r, _) | Word::Compare(r) | Word::Up(r) | Word::Down(r) => r.bit(),
                Word::Adc | Word::Sbc => Reg::A.bit() | C,
                Word::And | Word::Ora | Word::Eor => Reg::A.bit(),
                Word::Asl | Word::Lsr => a,
                Word::Rol | Word::Ror => a | C,
                Word::Call(c) => c.takes,
                Word::Load(_) | Word::Inc | Word::Dec | Word::Clc | Word::Sec | Word::Mark => 0,
            }
    }

    fn writes(&self) -> u8 {
        let a = if self.accumulator() { Reg::A.bit() } else { 0 };
        match &self.word {
            Word::Load(r) | Word::Move(_, r) | Word::Up(r) | Word::Down(r) => r.bit() | NZ,
            Word::Adc | Word::Sbc => Reg::A.bit() | C | NZ | V,
            Word::And | Word::Ora | Word::Eor => Reg::A.bit() | NZ,
            Word::Compare(_) => C | NZ,
            Word::Asl | Word::Lsr | Word::Rol | Word::Ror => a | C | NZ,
            Word::Inc | Word::Dec => NZ,
            Word::Clc | Word::Sec => C,
            Word::Call(c) => c.changes | C | NZ | V,
            Word::Store(_) | Word::Mark => 0,
        }
    }

    fn reads_unit(&self) -> bool {
        !matches!(self.word, Word::Store(_))
    }

    fn writes_unit(&self) -> bool {
        matches!(self.word, Word::Store(_) | Word::Inc | Word::Dec)
            || matches!(self.word, Word::Asl | Word::Lsr | Word::Rol | Word::Ror) && !self.accumulator()
    }

    fn pointer(&self) -> Option<(Home, u32)> {
        match self.arg {
            Arg::Indirect(h) | Arg::IndirectX(h) => Some((h, 2)),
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
            out.push((h, offset as u32 + 1));
        }
        if let Arg::Imm(Imm::Low(Address::Home(h, _)) | Imm::High(Address::Home(h, _))) = self.arg {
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
