//! Turns the syntax tree into the checked program: names, types, constants, calls and `asm` blocks.

mod asm;
mod calls;
mod expr;
pub mod fold;
mod stmt;

use crate::ast::{self, Item};
use crate::hir::*;
use crate::parser::Parsed;
use crate::target::{Cpu, Target};
use necroassembler::diag::{err, Result};
use necroassembler::{Diagnostic, Span};
use std::collections::HashMap;

/// What a top-level name stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Global {
    /// Defined outside the source, with `-D`.
    Define(i64),
    Const(usize),
    Var(usize),
    Struct(usize),
    Func(usize),
}

/// Constants, struct layouts and the types of variables are worked out when first needed, so that
/// they can be declared in any order.
#[derive(Clone, Debug)]
enum State<T> {
    Todo,
    Busy,
    Done(T),
    /// Its error has been reported.
    Failed,
}

/// How a value whose type is still open was written.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bare {
    /// Its type is settled.
    No,
    Number,
    /// A number made with `~`: as `~0x0F` it fits a `u8`, as 0xF0.
    Mask,
}

#[derive(Clone, Debug)]
enum Constant {
    Scalar(i64, Ty, Bare),
    Address(Value, Ty),
    Data(usize),
}

enum Callable<'a> {
    Fn(&'a ast::Fn),
    Interrupt(&'a ast::Interrupt),
}

/// The function being checked.
#[derive(Default)]
struct Body {
    index: usize,
    locals: Vec<Local>,
    /// The locals whose block is open, and whether the name failed to be declared.
    scope: Vec<(String, Option<usize>)>,
    /// By local: whether it has a value on every way here.
    assigned: Vec<bool>,
    /// By local: whether a `for` loop counts it.
    counted: Vec<bool>,
    /// False after a statement that nothing gets past.
    live: bool,
    /// For each open loop, what was assigned at each `break`.
    breaks: Vec<Vec<Vec<bool>>>,
    calls: Vec<usize>,
    in_asm: Vec<(usize, Span)>,
}

struct Checker<'a> {
    target: &'static Target,
    files: Vec<String>,
    names: HashMap<String, (Global, Span)>,
    const_items: Vec<&'a ast::Const>,
    consts: Vec<State<Constant>>,
    struct_items: Vec<&'a ast::Struct>,
    layouts: Vec<State<()>>,
    structs: Vec<Struct>,
    var_items: Vec<&'a ast::Let>,
    var_types: Vec<State<Ty>>,
    data: Vec<Data>,
    callables: Vec<Callable<'a>>,
    funcs: Vec<Func>,
    asms: Vec<Asm>,
    body: Option<Body>,
    /// Functions named outside functions, by data or an initial value.
    roots: Vec<usize>,
    /// The next expression is a declaration's value.
    declared: bool,
    errors: Vec<Diagnostic>,
}

/// An error that only follows from one already reported.
fn silent() -> Diagnostic {
    Diagnostic::error(Span::default(), "")
}

const TYPES: &[&str] = &["u8", "i8", "u16", "i16", "u32", "i32", "bool", "addr"];

pub fn check(
    parsed: Parsed,
    target: &'static Target,
    defines: &[(String, i64)],
) -> std::result::Result<Program, (Vec<Diagnostic>, Vec<String>)> {
    let Parsed { items, files, texts, errors } = parsed;
    let mut c = Checker {
        target,
        files,
        names: HashMap::new(),
        const_items: Vec::new(),
        consts: Vec::new(),
        struct_items: Vec::new(),
        layouts: Vec::new(),
        structs: Vec::new(),
        var_items: Vec::new(),
        var_types: Vec::new(),
        data: Vec::new(),
        callables: Vec::new(),
        funcs: Vec::new(),
        asms: Vec::new(),
        body: None,
        roots: Vec::new(),
        declared: false,
        errors,
    };
    for (name, value) in defines {
        c.names.insert(name.clone(), (Global::Define(*value), Span::default()));
    }
    let mut cartridges = Vec::new();
    for item in &items {
        match item {
            Item::Cartridge(fields, span) => cartridges.push((fields, *span)),
            Item::Struct(s) => {
                c.declare(&s.name, Global::Struct(c.struct_items.len()));
                c.struct_items.push(s);
                c.layouts.push(State::Todo);
                c.structs.push(Struct { name: s.name.text.clone(), fields: Vec::new(), size: 0, align: 1 });
            }
            Item::Const(k) => {
                c.declare(&k.name, Global::Const(c.const_items.len()));
                c.const_items.push(k);
                c.consts.push(State::Todo);
            }
            Item::Let(l) => {
                c.declare(&l.name, Global::Var(c.var_items.len()));
                c.var_items.push(l);
                c.var_types.push(State::Todo);
            }
            Item::Fn(f) => {
                c.declare(&f.name, Global::Func(c.callables.len()));
                c.callables.push(Callable::Fn(f));
            }
            Item::Interrupt(i) => {
                c.declare(&i.name, Global::Func(c.callables.len()));
                c.callables.push(Callable::Interrupt(i));
            }
        }
    }
    // the signatures come first: a handler's name can be a constant's value
    for i in 0..c.callables.len() {
        c.signature(i);
    }
    for i in 0..c.consts.len() {
        let _ = c.constant(i);
    }
    for i in 0..c.layouts.len() {
        let _ = c.layout(i);
    }
    let vars = (0..c.var_items.len()).filter_map(|i| c.variable(i)).collect();
    let cartridge = c.cartridge(&cartridges);
    for i in 0..c.callables.len() {
        c.function(i);
    }
    let main = c.finish();
    if c.errors.is_empty() {
        if let Some(main) = main {
            let Checker { files, structs, data, funcs, asms, .. } = c;
            return Ok(Program {
                target,
                files,
                texts,
                cartridge,
                structs,
                vars,
                data,
                funcs,
                asms,
                main,
                warnings: Vec::new(),
            });
        }
    }
    c.errors.sort_by_key(|e| (e.span.file, e.span.line, e.span.col));
    Err((c.errors, c.files))
}

/// How many of an array's items a value between its brackets gives: text has one for each character.
fn items_in(value: &ast::Expr, item: &Ty) -> usize {
    match &value.kind {
        ast::ExprKind::Str(s) if *item == Ty::U8 => s.chars().count(),
        _ => 1,
    }
}

impl<'a> Checker<'a> {
    fn report(&mut self, e: Diagnostic) {
        if !e.message.is_empty() {
            self.errors.push(e);
        }
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.report(Diagnostic::error(span, message));
    }

    fn at(&self, span: Span) -> String {
        format!("{}:{}", self.files[span.file as usize], span.line)
    }

    fn declare(&mut self, name: &ast::Name, global: Global) {
        if TYPES.contains(&name.text.as_str()) {
            return self.error(name.span, format!("'{}' is a type", name.text));
        }
        match self.names.get(&name.text) {
            None => {
                self.names.insert(name.text.clone(), (global, name.span));
            }
            Some((Global::Define(_), _)) => {
                self.error(name.span, format!("'{}' is already defined with -D", name.text))
            }
            Some((_, first)) => {
                let message = format!("'{}' is already declared at {}", name.text, self.at(*first));
                self.error(name.span, message);
            }
        }
    }

    // --- types ----------------------------------------------------------------------------------

    /// The type of a declaration, which may leave an array's length to be counted in its value.
    fn declared_type(&mut self, t: &ast::Type, value: Option<&ast::Expr>) -> Result<Ty> {
        let ast::TypeKind::Array(item, None) = &t.kind else { return self.ty(t) };
        let item = self.ty(item)?;
        let Some(ast::Expr { kind: ast::ExprKind::Array(values), .. }) = value else {
            return match value {
                Some(ast::Expr { kind: ast::ExprKind::Asm(_), .. }) => {
                    err(t.span, "only the assembler knows how long an asm block is: give the array's length")
                }
                _ => err(t.span, "an array's length is only counted in a value between '[' and ']'"),
            };
        };
        let count: usize = values.iter().map(|v| items_in(v, &item)).sum();
        if count == 0 {
            return err(t.span, "an array has at least one value");
        }
        Ok(Ty::Array(Box::new(item), count as u32))
    }

    fn ty(&mut self, t: &ast::Type) -> Result<Ty> {
        Ok(match &t.kind {
            ast::TypeKind::Ptr(to) => Ty::Ptr(Box::new(self.ty(to)?)),
            ast::TypeKind::Far(to) => {
                if !self.target.cpu.has_far() {
                    return err(t.span, "only the Super Nintendo has memory that needs a '*far' pointer");
                }
                Ty::Far(Box::new(self.ty(to)?))
            }
            ast::TypeKind::Array(item, n) => {
                let item = self.ty(item)?;
                let Some(n) = n else {
                    return err(t.span, "this array needs its length: only the value of a declaration can give it");
                };
                let v = self.value(n, None)?;
                let Value::Num(count) = self.constant_value(&v.e)? else {
                    return err(n.span, "an array's length is a number");
                };
                if !v.e.ty.is_int() || !(1..=0x100_0000).contains(&count) {
                    return err(n.span, "an array's length is a number from 1 up");
                }
                Ty::Array(Box::new(item), count as u32)
            }
            ast::TypeKind::Name(n) => match n.as_str() {
                "u8" => Ty::U8,
                "i8" => Ty::Int { bytes: 1, signed: true },
                "u16" => Ty::U16,
                "i16" => Ty::Int { bytes: 2, signed: true },
                "u32" => Ty::U32,
                "i32" => Ty::Int { bytes: 4, signed: true },
                "bool" => Ty::Bool,
                "addr" => Ty::Addr,
                _ => match self.names.get(n) {
                    Some((Global::Struct(s), _)) => Ty::Struct(*s),
                    Some(_) => return err(t.span, format!("'{n}' is not a type")),
                    None => return err(t.span, format!("unknown type '{n}'")),
                },
            },
        })
    }

    /// The type as it is written in the source.
    fn show(&self, ty: &Ty) -> String {
        match ty {
            Ty::Bool => "bool".into(),
            Ty::Int { bytes, signed } => format!("{}{}", if *signed { 'i' } else { 'u' }, bytes * 8),
            Ty::Addr => "addr".into(),
            Ty::Ptr(to) => format!("*{}", self.show(to)),
            Ty::Far(to) => format!("*far {}", self.show(to)),
            Ty::Array(item, n) => format!("[{}; {n}]", self.show(item)),
            Ty::Struct(s) => self.structs[*s].name.clone(),
        }
    }

    fn pointer(&self) -> u32 {
        self.target.cpu.pointer_size()
    }

    fn size(&mut self, ty: &Ty) -> Result<u32> {
        let mut inner = ty;
        while let Ty::Array(item, _) = inner {
            inner = item;
        }
        if let Ty::Struct(s) = inner {
            self.layout(*s)?;
        }
        Ok(size(ty, self.pointer(), &self.structs))
    }

    fn align(&self, ty: &Ty) -> u32 {
        match ty {
            Ty::Array(item, _) => self.align(item),
            Ty::Struct(s) => self.structs[*s].align,
            _ => size(ty, self.pointer(), &self.structs).min(self.target.cpu.align()),
        }
    }

    /// Gives a struct's fields their offsets.
    fn layout(&mut self, i: usize) -> Result<()> {
        let item = self.struct_items[i];
        match self.layouts[i] {
            State::Done(()) => return Ok(()),
            State::Failed => return Err(silent()),
            State::Busy => return err(item.name.span, format!("struct '{}' contains itself", item.name.text)),
            State::Todo => self.layouts[i] = State::Busy,
        }
        let done = self.lay_out(item);
        self.layouts[i] = if done.is_ok() { State::Done(()) } else { State::Failed };
        match done {
            Ok((fields, size, align)) => {
                self.structs[i] = Struct { name: item.name.text.clone(), fields, size, align };
                Ok(())
            }
            Err(e) => {
                self.report(e);
                Err(silent())
            }
        }
    }

    fn lay_out(&mut self, item: &ast::Struct) -> Result<(Vec<Field>, u32, u32)> {
        let mut fields: Vec<Field> = Vec::new();
        let (mut at, mut align) = (0u32, 1);
        for (name, ty) in &item.fields {
            if fields.iter().any(|f| f.name == name.text) {
                return err(name.span, format!("struct '{}' has two fields named '{}'", item.name.text, name.text));
            }
            let ty = self.ty(ty)?;
            let size = self.size(&ty)?;
            let need = self.align(&ty);
            at = at.next_multiple_of(need);
            align = align.max(need);
            fields.push(Field { name: name.text.clone(), ty, offset: at });
            at = at.saturating_add(size).min(0x8000_0000);
        }
        if fields.is_empty() {
            return err(item.name.span, format!("struct '{}' has no fields", item.name.text));
        }
        Ok((fields, at.next_multiple_of(align), align))
    }

    // --- constants and variables ----------------------------------------------------------------

    fn constant(&mut self, i: usize) -> Result<Constant> {
        let item = self.const_items[i];
        match &self.consts[i] {
            State::Done(c) => return Ok(c.clone()),
            State::Failed => return Err(silent()),
            State::Busy => return err(item.name.span, format!("the value of '{}' depends on itself", item.name.text)),
            State::Todo => self.consts[i] = State::Busy,
        }
        // a constant is the same wherever it is first used from
        let body = self.body.take();
        let c = self.work_out(item);
        self.body = body;
        match c {
            Ok(c) => {
                self.consts[i] = State::Done(c.clone());
                Ok(c)
            }
            Err(e) => {
                self.consts[i] = State::Failed;
                self.report(e);
                Err(silent())
            }
        }
    }

    fn work_out(&mut self, item: &ast::Const) -> Result<Constant> {
        let name = &item.name;
        let ty = item.ty.as_ref().map(|t| self.declared_type(t, Some(&item.value))).transpose()?;
        let (value, ty) = if let ast::ExprKind::Asm(text) = &item.value.kind {
            match ty {
                Some(ty) if !ty.is_scalar() => (Value::Asm(self.asm_block(text)?), ty),
                Some(_) => return err(item.value.span, "an asm block supplies an array or a struct"),
                None => return err(name.span, format!("'{}' needs a type for the asm block to fill", name.text)),
            }
        } else {
            let (e, bare) = match &ty {
                Some(ty) => (self.expect_declared(&item.value, ty)?, Bare::No),
                None => {
                    let v = self.value(&item.value, None)?;
                    (v.e, v.bare)
                }
            };
            let value = self.constant_value(&e)?;
            if e.ty.is_scalar() {
                if let Some(at) = &item.at {
                    return err(at.span, "only an array or a struct is data that '@' can place");
                }
                if let Some(place) = &item.place {
                    return err(place.span, "only an array or a struct is data that 'in' can place");
                }
                return Ok(match value {
                    Value::Num(n) => Constant::Scalar(n, e.ty, bare),
                    value => Constant::Address(value, e.ty),
                });
            }
            (value, e.ty)
        };
        self.size(&ty)?;
        let at = self.fixed_address(&item.at)?;
        let (mut rom, mut bank, mut far) = (None, None, at.is_some_and(|at| at > 0xFFFF) && self.target.cpu.has_far());
        match &item.place {
            None => {}
            Some(p) if self.target.roms.contains(&p.text.as_str()) => {
                if let Some(at) = &item.at {
                    return err(
                        at.span,
                        format!("what is in '{}' goes one after the other: '@' can't place it", p.text),
                    );
                }
                rom = self.target.roms.iter().find(|r| **r == p.text).copied();
            }
            Some(p) if p.text == "chr" => return err(p.span, "only the NES has a tile ROM for 'chr' to name"),
            Some(p) if p.text == "bank" => bank = Some(self.in_bank(item, p, &ty)?),
            Some(p) if p.text == "far" => far = self.in_far(p)?,
            Some(p) => return err(p.span, format!("data can't be placed in '{}'", p.text)),
        };
        if far {
            self.one_bank(name, &ty, at, 0x8000)?;
        }
        self.data.push(Data { name: name.text.clone(), span: name.span, ty, at, rom, bank, far, value });
        Ok(Constant::Data(self.data.len() - 1))
    }

    fn fixed_address(&mut self, at: &Option<ast::Expr>) -> Result<Option<i64>> {
        let Some(at) = at else { return Ok(None) };
        let e = if self.target.cpu.has_far() {
            // past the first bank too
            self.declared = true;
            let v = self.value(at, None)?;
            match v.bare {
                Bare::No if v.e.ty.is_address() => v.e,
                Bare::No => self.fit(v, &Ty::Addr)?,
                _ => self.convert(v, Ty::Far(Box::new(Ty::U8)), at.span)?,
            }
        } else {
            self.expect_declared(at, &Ty::Addr)?
        };
        match self.constant_value(&e)? {
            Value::Num(n) => Ok(Some(n)),
            _ => err(at.span, "this address is not known until the program is assembled"),
        }
    }

    /// Checks `in bank(n)`, and gives the number.
    fn in_bank(&mut self, item: &ast::Const, place: &ast::Name, ty: &Ty) -> Result<u32> {
        let Some(region) = self.target.banks else {
            return err(place.span, "only the Game Boy has a cartridge with banks for 'bank' to name");
        };
        if let Some(at) = &item.at {
            return err(at.span, "what is in a bank goes one after the other: '@' can't place it");
        }
        let number = item.bank.as_ref().expect("the parser asks for one");
        let v = self.value(number, None)?;
        let n = match self.constant_value(&v.e)? {
            Value::Num(n @ 1..=511) => n as u32,
            _ => return err(number.span, "a bank is a number from 1 to 511"),
        };
        let (size, most) = (self.size(ty)?, region.end - region.start);
        if size > most {
            let text = format!("'{}' takes {size} bytes, and a bank has {most}", item.name.text);
            return err(item.name.span, text);
        }
        Ok(n)
    }

    /// Checks `in far`.
    fn in_far(&self, place: &ast::Name) -> Result<bool> {
        if self.target.cpu.has_far() {
            Ok(true)
        } else {
            err(place.span, "only the Super Nintendo has memory for 'far' to name")
        }
    }

    /// Checks that something far stays in a bank, of which `most` bytes are memory of its kind.
    fn one_bank(&mut self, name: &ast::Name, ty: &Ty, at: Option<i64>, most: i64) -> Result<()> {
        let size = self.size(ty)? as i64;
        if size > most {
            let text = format!("'{}' takes {size} bytes, and what is far has to fit in a bank: {most}", name.text);
            return err(name.span, text);
        }
        if at.is_some_and(|at| at % 0x1_0000 + size > 0x1_0000) {
            return err(name.span, format!("'{}' would go past the end of its bank", name.text));
        }
        Ok(())
    }

    /// True if a top-level variable is out of reach of a `*T`.
    fn var_is_far(&mut self, i: usize) -> Result<bool> {
        let item = self.var_items[i];
        if !self.target.cpu.has_far() {
            return Ok(false);
        }
        if item.place.as_ref().is_some_and(|p| p.text == "far") {
            return Ok(true);
        }
        // `variable` reports what is wrong with it
        let at = self.fixed_address(&item.at).map_err(|_| silent())?;
        Ok(at.is_some_and(|at| at > 0xFFFF))
    }

    /// True if only a `*far` pointer reaches a place.
    fn is_far(&mut self, place: &Place) -> Result<bool> {
        Ok(match &place.kind {
            PlaceKind::Local(_) => false,
            PlaceKind::Var(i) => self.var_is_far(*i)?,
            PlaceKind::Data(i) => self.data[*i].far,
            PlaceKind::Deref(p, _) | PlaceKind::Offset(p, _) => matches!(p.ty, Ty::Far(_)),
            PlaceKind::Index(inner, _) | PlaceKind::Field(inner, _) => self.is_far(inner)?,
        })
    }

    /// The type of the address of a place that holds `ty`.
    fn pointer_to(&mut self, place: &Place, ty: Ty) -> Result<Ty> {
        Ok(if self.is_far(place)? { Ty::Far(Box::new(ty)) } else { Ty::Ptr(Box::new(ty)) })
    }

    fn var_type(&mut self, i: usize) -> Result<Ty> {
        let item = self.var_items[i];
        match &self.var_types[i] {
            State::Done(ty) => return Ok(ty.clone()),
            State::Failed => return Err(silent()),
            State::Busy => return err(item.name.span, format!("the value of '{}' depends on itself", item.name.text)),
            State::Todo => self.var_types[i] = State::Busy,
        }
        let body = self.body.take();
        let ty = match (&item.ty, &item.value) {
            (Some(ty), value) => self.declared_type(ty, value.as_ref()),
            (None, Some(value)) => self.value(value, None).and_then(|v| self.settled(v, &item.name)).map(|e| e.ty),
            (None, None) => Err(silent()),
        };
        let ty = ty.and_then(|ty| self.size(&ty).map(|_| ty));
        self.body = body;
        match ty {
            Ok(ty) => {
                self.var_types[i] = State::Done(ty.clone());
                Ok(ty)
            }
            Err(e) => {
                self.var_types[i] = State::Failed;
                self.report(e);
                Err(silent())
            }
        }
    }

    /// The expression of a declaration without a type.
    fn settled(&mut self, v: expr::Val, name: &ast::Name) -> Result<Expr> {
        match v.bare {
            Bare::Number | Bare::Mask => {
                err(name.span, format!("'{0}' needs a type, as in '{0}: u8': a number alone has none", name.text))
            }
            _ => Ok(v.e),
        }
    }

    fn variable(&mut self, i: usize) -> Option<Var> {
        let item = self.var_items[i];
        let var = (|| {
            let ty = self.var_type(i)?;
            let at = self.fixed_address(&item.at)?;
            let zero_page = match &item.place {
                Some(p) if p.text == "far" => !self.in_far(p)?,
                place => self.zero_page(place)?,
            };
            let far = self.var_is_far(i)?;
            if far {
                self.one_bank(&item.name, &ty, at, 0x1_0000)?;
            }
            if let (Some(p), Some(_)) = (&item.place, at) {
                return err(p.span, "'@' already says where this is");
            }
            let value = match &item.value {
                Some(e) => {
                    let e = self.expect_declared(e, &ty)?;
                    Some(self.constant_value(&e)?)
                }
                None => None,
            };
            Ok(Var { name: item.name.text.clone(), span: item.name.span, ty, at, zero_page, far, value })
        })();
        var.map_err(|e| self.report(e)).ok()
    }

    /// The place of a variable that can't be in a register.
    fn zero_page(&mut self, place: &Option<ast::Name>) -> Result<bool> {
        match place {
            None => Ok(false),
            Some(p) if p.text == "zp" && self.target.zero_page.is_some() => Ok(true),
            Some(p) if p.text == "zp" => err(p.span, format!("the {} has no zero page", self.target.cpu.name())),
            Some(p) if self.target.cpu.can_pin(&p.text) => {
                err(p.span, "only a function's own variables can be in a register")
            }
            Some(p) => err(p.span, format!("a variable can't be placed in '{}'", p.text)),
        }
    }

    /// Checks `in register` for a value of type `ty`.
    fn pin(&self, pin: &ast::Name, ty: &Ty) -> Result<String> {
        if !self.target.cpu.can_pin(&pin.text) {
            let list = self.target.cpu.pins();
            return err(pin.span, format!("'{}' is not a register a value can be in: they are {list}", pin.text));
        }
        let fits = match self.target.cpu {
            Cpu::Mos6502 => matches!(ty, Ty::Bool | Ty::Int { bytes: 1, .. }),
            Cpu::W65816 => size(ty, self.pointer(), &self.structs) <= 2,
            Cpu::Sm83 => size(ty, self.pointer(), &self.structs) == pin.text.len() as u32,
            Cpu::M68000 => pin.text.starts_with('d') || ty.is_address() || matches!(ty, Ty::Int { bytes: 4, .. }),
            Cpu::Mips => true,
        };
        if !ty.is_scalar() || !fits {
            return err(pin.span, format!("a value of type {} can't be in {}", self.show(ty), pin.text));
        }
        Ok(pin.text.clone())
    }

    /// The function a field of the cartridge names, for the machine's own ROM to call.
    fn entry(&mut self, value: &ast::Expr) -> Result<usize> {
        if let ast::ExprKind::Name(n) = &value.kind {
            if let Some((Global::Func(i), _)) = self.names.get(n).copied() {
                match self.callables[i] {
                    Callable::Fn(f) if n != "main" && f.params.is_empty() && f.ret.is_none() => {
                        self.roots.push(i);
                        return Ok(i);
                    }
                    _ => return err(value.span, format!("'{n}' has to be a function that takes and returns nothing")),
                }
            }
        }
        err(value.span, "this field is a function's name")
    }

    fn cartridge(&mut self, blocks: &[(&Vec<(ast::Name, ast::Expr)>, Span)]) -> Vec<(String, Setting)> {
        let mut out: Vec<(String, Setting)> = Vec::new();
        for (i, (fields, span)) in blocks.iter().enumerate() {
            if self.target.cartridge.is_empty() {
                self.error(*span, format!("a program for {} has no cartridge header", self.target.name));
                continue;
            }
            if i > 0 {
                self.error(*span, format!("there is already a cartridge block at {}", self.at(blocks[0].1)));
                continue;
            }
            for (name, value) in fields.iter() {
                let entry = self.target.entries.contains(&name.text.as_str());
                if !entry && !self.target.cartridge.contains(&name.text.as_str()) {
                    let known = [self.target.cartridge, self.target.entries].concat().join(", ");
                    self.error(name.span, format!("unknown cartridge field '{}': they are {known}", name.text));
                    continue;
                }
                if out.iter().any(|f| f.0 == name.text) {
                    self.error(name.span, format!("'{}' is given twice", name.text));
                    continue;
                }
                if entry {
                    match self.entry(value) {
                        Ok(f) => out.push((name.text.clone(), Setting::Func(f))),
                        Err(e) => self.report(e),
                    }
                    continue;
                }
                if let ast::ExprKind::Str(s) = &value.kind {
                    out.push((name.text.clone(), Setting::Text(s.clone())));
                    continue;
                }
                match self.value(value, None).and_then(|v| Ok((self.constant_value(&v.e)?, v.e.ty))) {
                    Ok((Value::Num(n), Ty::Int { .. } | Ty::Bool)) => out.push((name.text.clone(), Setting::Num(n))),
                    Ok(_) => self.error(value.span, "a cartridge field is a number or text"),
                    Err(e) => self.report(e),
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
