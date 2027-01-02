//! The syntax tree, as written: nothing is resolved or checked.

use crate::lexer::AsmText;
use necroassembler::Span;

#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Item {
    Cartridge(Vec<(Name, Expr)>, Span),
    Struct(Struct),
    Const(Const),
    Let(Let),
    Fn(Fn),
    Interrupt(Interrupt),
}

#[derive(Clone, Debug)]
pub struct Struct {
    pub name: Name,
    pub fields: Vec<(Name, Type)>,
}

#[derive(Clone, Debug)]
pub struct Const {
    pub name: Name,
    pub ty: Option<Type>,
    pub at: Option<Expr>,
    /// `in chr`
    pub place: Option<Name>,
    /// The number of `in bank(n)`.
    pub bank: Option<Expr>,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub struct Let {
    pub name: Name,
    pub ty: Option<Type>,
    pub at: Option<Expr>,
    /// `in zp`, or a register's name for a local
    pub place: Option<Name>,
    pub value: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Name,
    pub ty: Type,
    pub pin: Option<Name>,
}

#[derive(Clone, Debug)]
pub struct Fn {
    pub name: Name,
    pub params: Vec<Param>,
    pub ret: Option<(Type, Option<Name>)>,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Interrupt {
    pub name: Name,
    pub at: Expr,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    /// The closing brace.
    pub end: Span,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let(Let),
    /// `target = value`, or `target op= value`
    Assign(Expr, Option<BinOp>, Expr),
    Expr(Expr),
    If(Expr, Block, Option<Block>),
    While(Expr, Block),
    /// `for name in from..to`
    ForRange(Name, Expr, Expr, Block),
    /// `for name in items`
    ForEach(Name, Expr, Block),
    Break,
    Continue,
    Return(Option<Expr>),
    Asm(AsmText),
    Block(Block),
}

#[derive(Clone, Debug)]
pub struct Type {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    Name(String),
    Ptr(Box<Type>),
    /// `*far T`.
    Far(Box<Type>),
    /// `[T; n]`, or `[T; ]`, whose length is its value's.
    Array(Box<Type>, Option<Box<Expr>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// `&&`
    Both,
    /// `||`
    Either,
}

impl BinOp {
    pub fn text(self) -> &'static str {
        use BinOp::*;
        match self {
            Add => "+",
            Sub => "-",
            Mul => "*",
            Div => "/",
            Rem => "%",
            And => "&",
            Or => "|",
            Xor => "^",
            Shl => "<<",
            Shr => ">>",
            Eq => "==",
            Ne => "!=",
            Lt => "<",
            Le => "<=",
            Gt => ">",
            Ge => ">=",
            Both => "&&",
            Either => "||",
        }
    }

    pub fn compares(self) -> bool {
        use BinOp::*;
        matches!(self, Eq | Ne | Lt | Le | Gt | Ge)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    /// `~`
    BitNot,
    /// `!`
    Not,
}

impl UnOp {
    pub fn text(self) -> &'static str {
        match self {
            UnOp::Neg => "-",
            UnOp::BitNot => "~",
            UnOp::Not => "!",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Num(i64),
    Bool(bool),
    Str(String),
    Name(String),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// `*p`
    Deref(Box<Expr>),
    /// `&x`
    AddrOf(Box<Expr>),
    Cast(Box<Expr>, Type),
    /// `x.field`
    Field(Box<Expr>, Name),
    /// `p->field`
    Arrow(Box<Expr>, Name),
    Index(Box<Expr>, Box<Expr>),
    Call(Name, Vec<Expr>),
    Struct(Name, Vec<(Name, Expr)>),
    Array(Vec<Expr>),
    Asm(AsmText),
    SizeOf(Type),
    OffsetOf(Type, Name),
}
