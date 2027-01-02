//! The checked program: every name resolved, every expression with its type, every conversion explicit.

use crate::ast::{BinOp, UnOp};
use crate::lexer::AsmText;
use crate::target::{Target, Vector};
use necroassembler::{Diagnostic, Span};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Bool,
    Int {
        bytes: u32,
        signed: bool,
    },
    Addr,
    Ptr(Box<Ty>),
    /// A pointer with a bank, where the CPU has them.
    Far(Box<Ty>),
    Array(Box<Ty>, u32),
    /// An index in `Program::structs`.
    Struct(usize),
}

impl Ty {
    pub const U8: Ty = Ty::Int { bytes: 1, signed: false };
    pub const U16: Ty = Ty::Int { bytes: 2, signed: false };
    pub const U32: Ty = Ty::Int { bytes: 4, signed: false };

    pub fn is_int(&self) -> bool {
        matches!(self, Ty::Int { .. })
    }

    pub fn is_address(&self) -> bool {
        matches!(self, Ty::Addr | Ty::Ptr(_) | Ty::Far(_))
    }

    /// What a pointer points to.
    pub fn target(&self) -> Option<&Ty> {
        match self {
            Ty::Ptr(to) | Ty::Far(to) => Some(to),
            _ => None,
        }
    }

    /// True for what fits a register: everything but arrays and structs.
    pub fn is_scalar(&self) -> bool {
        !matches!(self, Ty::Array(..) | Ty::Struct(_))
    }

    pub fn is_signed(&self) -> bool {
        matches!(self, Ty::Int { signed: true, .. })
    }
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    pub offset: u32,
}

#[derive(Clone, Debug)]
pub struct Struct {
    pub name: String,
    pub fields: Vec<Field>,
    pub size: u32,
    pub align: u32,
}

/// A value known at compile time.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Normalised to its type: sign-extended if signed, zero-extended otherwise.
    Num(i64),
    /// Where something of the program is, plus an offset.
    Address(Symbol, i64),
    /// An array's elements or a struct's fields, all of them, in the order they are stored.
    List(Vec<Value>),
    /// The bytes an `asm` block gives: an index in `Program::asms`.
    Asm(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Symbol {
    Var(usize),
    Data(usize),
    Func(usize),
}

/// A top-level variable.
#[derive(Clone, Debug)]
pub struct Var {
    pub name: String,
    pub span: Span,
    pub ty: Ty,
    pub at: Option<i64>,
    pub zero_page: bool,
    /// Out of reach of a `*T`.
    pub far: bool,
    /// None starts at zero.
    pub value: Option<Value>,
}

/// A constant array or struct.
#[derive(Clone, Debug)]
pub struct Data {
    pub name: String,
    pub span: Span,
    pub ty: Ty,
    pub at: Option<i64>,
    /// The ROM it is in, where that is one out of the CPU's reach.
    pub rom: Option<&'static str>,
    /// The bank of the cartridge it is in.
    pub bank: Option<u32>,
    /// Out of reach of a `*T`.
    pub far: bool,
    pub value: Value,
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub span: Span,
    pub ty: Ty,
    /// The register it is pinned to, in lower case.
    pub pin: Option<String>,
    pub zero_page: bool,
    /// Its address is taken, so it lives in memory.
    pub addressed: bool,
    /// An `asm` block names it.
    pub in_asm: bool,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub span: Span,
    /// How many of the first locals are parameters.
    pub params: usize,
    pub ret: Option<Ty>,
    pub ret_pin: Option<String>,
    pub locals: Vec<Local>,
    pub body: Vec<Stmt>,
    /// The closing brace.
    pub end: Span,
    /// For an interrupt handler.
    pub vector: Option<&'static Vector>,
    /// The functions it calls, `asm` blocks included, each once.
    pub calls: Vec<usize>,
    /// Reached from `main`, a handler or data.
    pub used: bool,
}

/// An `asm` block with the program's names found in it, in order.
#[derive(Clone, Debug)]
pub struct Asm {
    pub text: AsmText,
    pub names: Vec<(Span, AsmName)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AsmName {
    /// A number, or the address of something.
    Value(Value),
    Local(usize),
}

pub struct Program {
    pub target: &'static Target,
    pub files: Vec<String>,
    /// What each file holds.
    pub texts: Vec<String>,
    pub cartridge: Vec<(String, Setting)>,
    pub structs: Vec<Struct>,
    pub vars: Vec<Var>,
    pub data: Vec<Data>,
    pub funcs: Vec<Func>,
    pub asms: Vec<Asm>,
    pub main: usize,
    pub warnings: Vec<Diagnostic>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Num(i64),
    Text(String),
    /// A function, by its number.
    Func(usize),
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    /// Gives a local its first value, if it has one there.
    Let(usize, Option<Expr>),
    /// `place = value`, or `place op= value`, which finds the place once.
    Assign(Place, Option<BinOp>, Expr),
    Expr(Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    /// The bounds are worked out once, before the loop. A constant end can be one more than the
    /// variable holds, as in `0..256`.
    ForRange(usize, Expr, Expr, Vec<Stmt>),
    /// The local points to each element of the array in turn.
    ForEach(usize, Place, Vec<Stmt>),
    Break,
    Continue,
    Return(Option<Expr>),
    Asm(usize),
    Block(Vec<Stmt>),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    /// Normalised as `Value::Num` is.
    Num(i64),
    /// A handler's address.
    Address(Symbol),
    Load(Box<Place>),
    AddrOf(Box<Place>),
    Unary(UnOp, Box<Expr>),
    /// Both sides have the same type, or one is `addr` and the other a pointer.
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// From the inner expression's type to this one's.
    Convert(Box<Expr>),
    Call(usize, Vec<Expr>),
    /// Values by element or field number, in the order written.
    List(Vec<(u32, Expr)>),
}

/// Something in memory, or a local.
#[derive(Clone, Debug)]
pub struct Place {
    pub kind: PlaceKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PlaceKind {
    Local(usize),
    Var(usize),
    Data(usize),
    /// Through a pointer. The name is the predefined register's, when it is one.
    Deref(Expr, Option<&'static str>),
    /// An element of an array.
    Index(Box<Place>, Expr),
    /// An element from a pointer on.
    Offset(Expr, Expr),
    /// A struct's field, by number.
    Field(Box<Place>, usize),
}

impl Program {
    pub fn size(&self, ty: &Ty) -> u32 {
        size(ty, self.target.cpu.pointer_size(), &self.structs)
    }

    /// True for what only a `*far` pointer reaches.
    pub fn is_far(&self, s: Symbol) -> bool {
        match s {
            Symbol::Var(i) => self.vars[i].far,
            Symbol::Data(i) => self.data[i].far,
            Symbol::Func(_) => false,
        }
    }

    /// What the address of a type's values is a multiple of.
    pub fn align(&self, ty: &Ty) -> u32 {
        match ty {
            Ty::Array(item, _) => self.align(item),
            Ty::Struct(s) => self.structs[*s].align,
            ty => self.size(ty).min(self.target.cpu.align()),
        }
    }
}

/// The bytes a type takes. The structs in it must have their layout.
pub fn size(ty: &Ty, pointer: u32, structs: &[Struct]) -> u32 {
    match ty {
        Ty::Bool => 1,
        Ty::Int { bytes, .. } => *bytes,
        Ty::Addr | Ty::Ptr(_) => pointer,
        // three are used, and two moves of 16 bits are quicker than three of 8
        Ty::Far(_) => 4,
        Ty::Array(item, n) => size(item, pointer, structs).saturating_mul(*n),
        Ty::Struct(s) => structs[*s].size,
    }
}
