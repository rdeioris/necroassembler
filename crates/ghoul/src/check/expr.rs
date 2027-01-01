//! Expressions, places and conversions.

use super::*;
use crate::ast::{BinOp, ExprKind as Ast, UnOp};
use crate::hir::{Expr, ExprKind, Place, PlaceKind};
use crate::target::{Access, Holds};

/// An expression whose type may still be open; until it is settled, `e.ty` is only a stand-in.
#[derive(Clone, Debug)]
pub(super) struct Val {
    pub e: Expr,
    pub bare: Bare,
}

const RUNS_LATER: &str = "a function runs on the machine, so its result can't be part of a constant";

/// Why a far pointer can't be a near one.
const NO_BANK: &str = ": it has no room for the bank, which 'as u32' gives with the rest";

/// What a name in an expression stands for.
enum Named {
    Local(usize),
    Global(Global),
    Register(&'static str, crate::target::Register),
}

fn num(n: i64, ty: Ty, span: Span) -> Expr {
    Expr { kind: ExprKind::Num(n), ty, span }
}

fn typed(e: Expr) -> Val {
    Val { e, bare: Bare::No }
}

impl Checker<'_> {
    fn lookup(&self, name: &str, span: Span) -> Result<Named> {
        if let Some(b) = &self.body {
            if let Some((_, local)) = b.scope.iter().rev().find(|(n, _)| n == name) {
                return local.map(Named::Local).ok_or_else(silent);
            }
        }
        if let Some((g, _)) = self.names.get(name) {
            return Ok(Named::Global(*g));
        }
        match self.target.register(name) {
            Some((name, r)) => Ok(Named::Register(name, r)),
            None => err(span, format!("unknown name '{name}'")),
        }
    }

    /// True for a variable or a constant, which `sizeof` takes as it does a type.
    fn names_a_value(&self, name: &str) -> bool {
        self.body.as_ref().is_some_and(|b| b.scope.iter().any(|(n, _)| n == name))
            || matches!(self.names.get(name), Some((Global::Var(_) | Global::Const(_), _)))
    }

    /// A bare number that must stay within what the arithmetic on them can hold.
    fn number(&self, n: i128, mask: bool, span: Span) -> Result<Val> {
        match i64::try_from(n) {
            Ok(n) => Ok(Val { e: num(n, Ty::U32, span), bare: if mask { Bare::Mask } else { Bare::Number } }),
            Err(_) => err(span, "this number is too large"),
        }
    }

    /// Checks an expression. `want` is the type the surroundings ask for, which array values need.
    pub(super) fn value(&mut self, e: &ast::Expr, want: Option<&Ty>) -> Result<Val> {
        let span = e.span;
        // only an array or struct value passes it on to what it holds
        let declared = std::mem::take(&mut self.declared);
        Ok(match &e.kind {
            Ast::Num(n) => self.number(*n as i128, false, span)?,
            Ast::Bool(b) => typed(num(*b as i64, Ty::Bool, span)),
            Ast::Str(_) => return err(span, "text goes in an array of u8, as in [\"HELLO\", 0], in a file's name or in a cartridge field"),
            Ast::Asm(_) => return err(span, "an asm block can only be the whole value of a constant"),
            Ast::Name(n) => match self.lookup(n, span)? {
                Named::Register(_, r) => {
                    let holds = match r.holds {
                        Holds::U8 => Ty::U8,
                        Holds::U16 => Ty::U16,
                        Holds::U32 => Ty::U32,
                        Holds::Addr => Ty::Addr,
                    };
                    typed(num(r.address, Ty::Ptr(Box::new(holds)), span))
                }
                Named::Global(Global::Define(v)) => self.number(v as i128, false, span)?,
                Named::Global(Global::Const(i)) => match self.constant(i)? {
                    Constant::Scalar(v, ty, bare) => Val { e: num(v, ty, span), bare },
                    Constant::Address(Value::Address(s, 0), ty) => typed(Expr { kind: ExprKind::Address(s), ty, span }),
                    // the address of a part: the value is the same whoever names it
                    Constant::Address(..) => return self.value_of_address(i, span),
                    Constant::Data(_) => self.load(e)?,
                },
                Named::Global(Global::Struct(_)) => return err(span, format!("'{n}' is a type")),
                Named::Global(Global::Func(f)) => {
                    if matches!(self.callables[f], Callable::Fn(_)) {
                        return err(span, format!("'{n}' is a function: call it as '{n}(...)'"));
                    }
                    self.names_function(f);
                    typed(Expr { kind: ExprKind::Address(Symbol::Func(f)), ty: Ty::Addr, span })
                }
                Named::Global(Global::Var(_)) | Named::Local(_) => self.load(e)?,
            },
            Ast::Deref(_) | Ast::Field(..) | Ast::Arrow(..) | Ast::Index(..) => self.load(e)?,
            Ast::AddrOf(inner) => {
                let place = self.place_of(inner)?;
                self.in_reach(&place, true)?;
                self.take_address(&place)?;
                let ty = self.pointer_to(&place, place.ty.clone())?;
                match place.kind {
                    PlaceKind::Deref(p, _) => typed(Expr { ty, span, ..p }),
                    _ => typed(Expr { kind: ExprKind::AddrOf(Box::new(place)), ty, span }),
                }
            }
            Ast::Unary(op, inner) => self.unary(*op, inner, span)?,
            Ast::Binary(op, a, b) => self.binary(*op, a, b, span)?,
            Ast::Cast(inner, ty) => {
                let ty = self.ty(ty)?;
                let v = self.value(inner, None)?;
                typed(self.convert(v, ty, span)?)
            }
            Ast::Call(name, args) => match self.call(name, args, span)? {
                (kind, Some(ty)) => typed(Expr { kind, ty, span }),
                (_, None) => return err(span, format!("'{}' returns nothing", name.text)),
            },
            Ast::Array(items) => {
                let Some(Ty::Array(item, n)) = want else {
                    return match want {
                        Some(ty) => err(span, format!("expected {}, found an array", self.show(ty))),
                        None => err(span, "an array value needs a type to be known from where it goes"),
                    };
                };
                let count: usize = items.iter().map(|e| super::items_in(e, item)).sum();
                if count != *n as usize {
                    return err(span, format!("{} needs {n} values, not {count}", self.show(want.unwrap())));
                }
                let mut list = Vec::new();
                for e in items {
                    if let (Ast::Str(text), true) = (&e.kind, **item == Ty::U8) {
                        if let Some(c) = text.chars().find(|c| !c.is_ascii()) {
                            return err(e.span, format!("'{c}' is not an ASCII character"));
                        }
                        for c in text.bytes() {
                            list.push((list.len() as u32, num(c as i64, Ty::U8, e.span)));
                        }
                        continue;
                    }
                    self.declared = declared;
                    list.push((list.len() as u32, self.expect(e, item)?));
                }
                typed(Expr { kind: ExprKind::List(list), ty: want.unwrap().clone(), span })
            }
            Ast::Struct(name, fields) => self.struct_value(name, fields, declared, span)?,
            Ast::SizeOf(ty) => {
                let ty = match &ty.kind {
                    ast::TypeKind::Name(n) if self.names_a_value(n) => {
                        self.place_of(&ast::Expr { kind: Ast::Name(n.clone()), span: ty.span })?.ty
                    }
                    _ => self.ty(ty)?,
                };
                let size = self.size(&ty)?;
                self.number(size as i128, false, span)?
            }
            Ast::OffsetOf(ty, field) => {
                let ty = self.ty(ty)?;
                let i = self.field(&ty, field)?;
                let Ty::Struct(s) = ty else { return Err(silent()) };
                self.number(self.structs[s].fields[i].offset as i128, false, span)?
            }
        })
    }

    /// Checks an expression that must have type `ty`.
    pub(super) fn expect(&mut self, e: &ast::Expr, ty: &Ty) -> Result<Expr> {
        let declared = self.declared;
        let v = self.value(e, Some(ty))?;
        if declared && ty.is_address() && v.bare != Bare::No {
            return self.convert(v, ty.clone(), e.span);
        }
        self.fit(v, ty)
    }

    /// Checks the value of a declaration of type `ty`, where a number can be an address: the
    /// declaration says that it is one.
    pub(super) fn expect_declared(&mut self, e: &ast::Expr, ty: &Ty) -> Result<Expr> {
        self.declared = true;
        self.expect(e, ty)
    }

    fn value_of_address(&mut self, i: usize, span: Span) -> Result<Val> {
        let Constant::Address(Value::Address(s, offset), ty) = self.constant(i)? else { return Err(silent()) };
        let bytes = Box::new(Ty::U8);
        let bytes = if matches!(ty, Ty::Far(_)) { Ty::Far(bytes) } else { Ty::Ptr(bytes) };
        let whole = Expr { kind: ExprKind::Address(s), ty: bytes, span };
        let index = num(offset, Ty::U32, span);
        let place = Place { kind: PlaceKind::Offset(whole, index), ty: Ty::U8, span };
        Ok(typed(Expr { kind: ExprKind::AddrOf(Box::new(place)), ty, span }))
    }

    fn struct_value(
        &mut self,
        name: &ast::Name,
        fields: &[(ast::Name, ast::Expr)],
        declared: bool,
        span: Span,
    ) -> Result<Val> {
        let Some((Global::Struct(s), _)) = self.names.get(&name.text).copied() else {
            return err(name.span, format!("unknown struct '{}'", name.text));
        };
        self.layout(s)?;
        let mut list: Vec<(u32, Expr)> = Vec::new();
        for (field, value) in fields {
            let i = self.field(&Ty::Struct(s), field)?;
            if list.iter().any(|f| f.0 == i as u32) {
                return err(field.span, format!("'{}' is given twice", field.text));
            }
            let ty = self.structs[s].fields[i].ty.clone();
            self.declared = declared;
            list.push((i as u32, self.expect(value, &ty)?));
        }
        let missing: Vec<String> = (0..self.structs[s].fields.len())
            .filter(|i| !list.iter().any(|f| f.0 == *i as u32))
            .map(|i| format!("'{}'", self.structs[s].fields[i].name))
            .collect();
        if !missing.is_empty() {
            return err(span, format!("this {} has no value for {}", name.text, missing.join(", ")));
        }
        Ok(typed(Expr { kind: ExprKind::List(list), ty: Ty::Struct(s), span }))
    }

    /// Settles a value on type `ty`, or explains why it can't be of it.
    pub(super) fn fit(&mut self, v: Val, ty: &Ty) -> Result<Expr> {
        let Val { mut e, bare } = v;
        match (bare, ty, &e.kind) {
            (Bare::Number | Bare::Mask, Ty::Int { bytes, signed }, ExprKind::Num(n)) => {
                let (low, high) = fold::range(*bytes, *signed);
                let low_enough = if bare == Bare::Mask { -high - 1 } else { low };
                if *n < low_enough || *n > high {
                    return err(e.span, format!("{n} does not fit in {}, which holds {low} to {high}", self.show(ty)));
                }
                e.kind = ExprKind::Num(fold::wrap(*n, *bytes, *signed));
            }
            (Bare::Number | Bare::Mask, Ty::Addr | Ty::Ptr(_) | Ty::Far(_), _) => {
                return err(e.span, format!("expected {0}, found a number: convert it with 'as {0}'", self.show(ty)));
            }
            (Bare::Number | Bare::Mask, _, _) => {
                return err(e.span, format!("expected {}, found a number", self.show(ty)));
            }
            _ if e.ty == *ty => {}
            (_, Ty::Addr, _) if matches!(e.ty, Ty::Ptr(_)) => {}
            _ => {
                let hint = match (&e.ty, ty) {
                    (Ty::Far(_), Ty::Addr | Ty::Ptr(_)) => NO_BANK.to_string(),
                    (Ty::Int { .. }, Ty::Int { .. })
                    | (Ty::Addr | Ty::Ptr(_) | Ty::Far(_), Ty::Ptr(_) | Ty::Far(_)) => {
                        format!(": convert it with 'as {}'", self.show(ty))
                    }
                    (Ty::Struct(_), Ty::Ptr(to)) if **to == e.ty => ": take its address with '&'".into(),
                    _ => String::new(),
                };
                return err(e.span, format!("expected {}, found {}{hint}", self.show(ty), self.show(&e.ty)));
            }
        }
        e.ty = ty.clone();
        Ok(e)
    }

    pub(super) fn convert(&mut self, v: Val, ty: Ty, span: Span) -> Result<Expr> {
        if ty == Ty::Bool && v.e.ty != Ty::Bool {
            return err(span, "a number becomes a bool by comparing it: '!= 0'");
        }
        if !ty.is_scalar() || !v.e.ty.is_scalar() {
            let from = if v.bare != Bare::No { "a number".into() } else { self.show(&v.e.ty) };
            return err(span, format!("can't convert {from} to {}", self.show(&ty)));
        }
        if matches!((&v.e.ty, &ty), (Ty::Far(_), Ty::Addr | Ty::Ptr(_))) {
            let (from, to) = (self.show(&v.e.ty), self.show(&ty));
            return err(span, format!("can't convert {from} to {to}{NO_BANK}"));
        }
        if let ExprKind::Num(n) = v.e.kind {
            if v.bare != Bare::No && ty.is_address() {
                if n < 0 {
                    return err(v.e.span, "an address can't be negative");
                }
                let (most, near) = match ty {
                    Ty::Far(_) => (0xFF_FFFF, false),
                    _ => (fold::range(self.pointer(), false).1, self.target.cpu.has_far()),
                };
                if near && (most + 1..=0xFF_FFFF).contains(&n) {
                    return err(v.e.span, format!("${n:X} is not in the first bank: only a '*far' pointer reaches it"));
                }
                if n > most {
                    return err(v.e.span, format!("${n:X} is past the end of the machine's memory"));
                }
            }
            return Ok(num(fold::wrap_to(n, &ty, self.pointer()), ty, span));
        }
        match (&v.e.ty, &ty) {
            (Ty::Far(_), Ty::Far(_)) | (Ty::Addr | Ty::Ptr(_), Ty::Addr | Ty::Ptr(_)) => {
                return Ok(Expr { ty, span, ..v.e });
            }
            (from, to) if from == to => return Ok(Expr { ty, span, ..v.e }),
            _ => {}
        }
        Ok(Expr { kind: ExprKind::Convert(Box::new(v.e)), ty, span })
    }

    fn unary(&mut self, op: UnOp, inner: &ast::Expr, span: Span) -> Result<Val> {
        let v = self.value(inner, None)?;
        if op == UnOp::Not && v.bare != Bare::No {
            return err(span, "'!' needs a bool, not a number");
        }
        let right = if op == UnOp::Not { v.e.ty == Ty::Bool } else { v.e.ty.is_int() };
        if !right {
            let needs = if op == UnOp::Not { "a bool" } else { "a number" };
            return err(span, format!("'{}' needs {needs}, not {}", op.text(), self.show(&v.e.ty)));
        }
        let ExprKind::Num(n) = v.e.kind else {
            let ty = v.e.ty.clone();
            return Ok(typed(Expr { kind: ExprKind::Unary(op, Box::new(v.e)), ty, span }));
        };
        let r = match op {
            UnOp::Neg => -(n as i128),
            UnOp::BitNot => !n as i128,
            UnOp::Not => 1 - n as i128,
        };
        if v.bare == Bare::No {
            Ok(typed(num(fold::wrap_to(r as i64, &v.e.ty, self.pointer()), v.e.ty, span)))
        } else {
            self.number(r, op == UnOp::BitNot && v.bare != Bare::Mask, span)
        }
    }

    fn binary(&mut self, op: BinOp, a: &ast::Expr, b: &ast::Expr, span: Span) -> Result<Val> {
        if matches!(op, BinOp::Both | BinOp::Either) {
            let a = self.expect(a, &Ty::Bool)?;
            let b = self.expect(b, &Ty::Bool)?;
            return Ok(typed(self.operate(op, a, b, span)?));
        }
        let a = self.value(a, None)?;
        let b = self.value(b, None)?;
        let is_number = |v: &Val| matches!(v.bare, Bare::Number | Bare::Mask);
        if is_number(&a) && is_number(&b) {
            let (ExprKind::Num(x), ExprKind::Num(y)) = (&a.e.kind, &b.e.kind) else { return Err(silent()) };
            self.right_side(op, *y, 64, b.e.span)?;
            let r = fold::binary(op, *x, *y);
            if op.compares() {
                return Ok(typed(num(r as i64, Ty::Bool, span)));
            }
            let mask =
                matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) && (a.bare == Bare::Mask || b.bare == Bare::Mask);
            return self.number(r, mask, span);
        }
        // the open side takes the type of the other, if `op` works on that
        let (a, b) = match (is_number(&a), is_number(&b)) {
            (true, false) => {
                let ty = b.e.ty.clone();
                if ty.is_address() {
                    self.operands(op, &ty, &b.e, span)?;
                }
                (self.fit(a, &ty)?, b.e)
            }
            (false, true) => {
                let ty = a.e.ty.clone();
                if ty.is_address() {
                    self.operands(op, &ty, &b.e, span)?;
                }
                let b = self.fit(b, &ty)?;
                (a.e, b)
            }
            _ => (a.e, b.e),
        };
        let near = |ty: &Ty| matches!(ty, Ty::Addr | Ty::Ptr(_));
        let either = a.ty == Ty::Addr && near(&b.ty) || b.ty == Ty::Addr && near(&a.ty);
        if a.ty != b.ty && !either {
            let (x, y) = (self.show(&a.ty), self.show(&b.ty));
            return err(span, format!("the two sides have different types, {x} and {y}: convert one with 'as'"));
        }
        Ok(typed(self.operate(op, a, b, span)?))
    }

    /// Checks the right side's value for division and shifts of `bits` wide values.
    fn right_side(&self, op: BinOp, n: i64, bits: u32, span: Span) -> Result<()> {
        match op {
            BinOp::Div | BinOp::Rem if n == 0 => err(span, "division by zero"),
            BinOp::Shl | BinOp::Shr if n < 0 => err(span, "a shift can't be negative"),
            BinOp::Shl | BinOp::Shr if n >= bits as i64 => {
                err(span, format!("a shift by {n} leaves nothing of a value of {bits} bits"))
            }
            _ => Ok(()),
        }
    }

    /// Checks that `op` works on `ty`, whose right side is `b`.
    pub(super) fn operands(&self, op: BinOp, ty: &Ty, b: &Expr, span: Span) -> Result<()> {
        let works = match op {
            BinOp::Eq | BinOp::Ne => ty.is_scalar(),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => ty.is_int() || ty.is_address(),
            BinOp::Both | BinOp::Either => *ty == Ty::Bool,
            _ => ty.is_int(),
        };
        if !works {
            let hint = match ty {
                Ty::Addr | Ty::Ptr(_) | Ty::Far(_) => ": '&p[n]' is the address n elements on, and 'as' makes a number",
                Ty::Bool if !op.compares() => ": use '&&', '||' or '!='",
                _ => "",
            };
            return err(span, format!("'{}' does not work on {}{hint}", op.text(), self.show(ty)));
        }
        if let (ExprKind::Num(n), Ty::Int { bytes, .. }) = (&b.kind, ty) {
            self.right_side(op, *n, bytes * 8, b.span)?;
        }
        Ok(())
    }

    fn operate(&mut self, op: BinOp, a: Expr, b: Expr, span: Span) -> Result<Expr> {
        self.operands(op, &a.ty, &b, span)?;
        let ty = if op.compares() || a.ty == Ty::Bool { Ty::Bool } else { a.ty.clone() };
        if let (ExprKind::Num(x), ExprKind::Num(y)) = (&a.kind, &b.kind) {
            let n = fold::wrap_to(fold::binary(op, *x, *y) as i64, &ty, self.pointer());
            return Ok(num(n, ty, span));
        }
        Ok(Expr { kind: ExprKind::Binary(op, Box::new(a), Box::new(b)), ty, span })
    }

    /// A call's expression and what it returns.
    pub(super) fn call(&mut self, name: &ast::Name, args: &[ast::Expr], span: Span) -> Result<(ExprKind, Option<Ty>)> {
        let Named::Global(Global::Func(f)) = self.lookup(&name.text, name.span)? else {
            return err(name.span, format!("'{}' is not a function", name.text));
        };
        if matches!(self.callables[f], Callable::Interrupt(_)) {
            return err(name.span, format!("'{}' is an interrupt handler: only the machine calls it", name.text));
        }
        if name.text == "main" {
            return err(name.span, "'main' can't be called");
        }
        if self.body.is_none() {
            return err(span, RUNS_LATER);
        }
        let params: Vec<Ty> = self.funcs[f].locals[..self.funcs[f].params].iter().map(|l| l.ty.clone()).collect();
        if params.len() != args.len() {
            let s = if params.len() == 1 { "" } else { "s" };
            return err(span, format!("'{}' takes {} value{s}, not {}", name.text, params.len(), args.len()));
        }
        let mut list = Vec::new();
        for (e, ty) in args.iter().zip(&params) {
            list.push(self.expect(e, ty)?);
        }
        self.names_function(f);
        Ok((ExprKind::Call(f, list), self.funcs[f].ret.clone()))
    }

    /// Notes that the code being checked, or data, uses a function.
    pub(super) fn names_function(&mut self, f: usize) {
        let list = match &mut self.body {
            Some(b) => &mut b.calls,
            None => &mut self.roots,
        };
        if !list.contains(&f) {
            list.push(f);
        }
    }

    // --- places ---------------------------------------------------------------------------------

    fn field(&mut self, ty: &Ty, name: &ast::Name) -> Result<usize> {
        let Ty::Struct(s) = ty else {
            return err(name.span, format!("{} has no fields", self.show(ty)));
        };
        self.layout(*s)?;
        match self.structs[*s].fields.iter().position(|f| f.name == name.text) {
            Some(i) => Ok(i),
            None => err(name.span, format!("{} has no field '{}'", self.structs[*s].name, name.text)),
        }
    }

    fn is_place(&self, e: &ast::Expr) -> bool {
        match &e.kind {
            Ast::Deref(_) | Ast::Field(..) | Ast::Arrow(..) | Ast::Index(..) => true,
            Ast::Name(n) => match self.lookup(n, e.span) {
                Ok(Named::Local(_) | Named::Global(Global::Var(_))) => true,
                Ok(Named::Global(Global::Const(i))) => matches!(self.consts[i], State::Done(Constant::Data(_))),
                _ => false,
            },
            _ => false,
        }
    }

    /// A place to read or write.
    pub(super) fn place(&mut self, e: &ast::Expr) -> Result<Place> {
        let place = self.place_of(e)?;
        self.in_reach(&place, false)?;
        Ok(place)
    }

    /// Refuses what is in a ROM that the CPU doesn't see. Only its address may be of use, to a chip that does.
    fn in_reach(&self, place: &Place, address: bool) -> Result<()> {
        match &place.kind {
            PlaceKind::Index(inner, _) | PlaceKind::Field(inner, _) => self.in_reach(inner, address),
            PlaceKind::Data(d) => match (self.data[*d].rom, &self.data[*d].name) {
                (Some("chr"), n) => err(place.span, format!("'{n}' is in the tile ROM, which the CPU can't reach")),
                (Some(rom), n) if !address => {
                    err(place.span, format!("'{n}' is in {rom}, which the CPU can't reach: it can only use its address, '&{n}'"))
                }
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }

    fn place_of(&mut self, e: &ast::Expr) -> Result<Place> {
        let span = e.span;
        let (kind, ty) = match &e.kind {
            Ast::Name(n) => match self.lookup(n, span)? {
                Named::Local(i) => (PlaceKind::Local(i), self.body.as_ref().unwrap().locals[i].ty.clone()),
                Named::Global(Global::Var(i)) => (PlaceKind::Var(i), self.var_type(i)?),
                Named::Global(Global::Const(i)) => match self.constant(i)? {
                    Constant::Data(d) => {
                        (PlaceKind::Data(d), self.data[d].ty.clone())
                    }
                    _ => return err(span, format!("'{n}' is a constant, not a variable")),
                },
                Named::Global(Global::Define(_)) => return err(span, format!("'{n}' is a constant, not a variable")),
                Named::Global(Global::Struct(_)) => return err(span, format!("'{n}' is a type")),
                Named::Global(Global::Func(_)) => return err(span, format!("'{n}' is a function, not a variable")),
                Named::Register(..) => {
                    return err(span, format!("'{n}' is a register's address: '*{n}' is the register"))
                }
            },
            Ast::Deref(p) => {
                let (p, register) = self.pointer_value(p)?;
                let Some(to) = p.ty.target().cloned() else {
                    let hint = if p.ty == Ty::Addr { ": give it a type with 'as', as in '*(p as *u8)'" } else { "" };
                    return err(span, format!("'*' needs a pointer, not {}{hint}", self.show(&p.ty)));
                };
                match p.kind {
                    ExprKind::AddrOf(place) if place.ty == to => return Ok(*place),
                    _ => (PlaceKind::Deref(p, register), to),
                }
            }
            Ast::Field(inner, name) => {
                let inner = self.place_of(inner)?;
                if matches!(inner.ty.target(), Some(Ty::Struct(_))) {
                    return err(name.span, format!("this is a pointer: its field is '->{}'", name.text));
                }
                let i = self.field(&inner.ty, name)?;
                let Ty::Struct(s) = inner.ty else { return Err(silent()) };
                (PlaceKind::Field(Box::new(inner), i), self.structs[s].fields[i].ty.clone())
            }
            Ast::Arrow(p, name) => {
                let (p, _) = self.pointer_value(p)?;
                if matches!(p.ty, Ty::Struct(_)) {
                    return err(name.span, format!("this is not a pointer: its field is '.{}'", name.text));
                }
                let Some(to) = p.ty.target().cloned() else {
                    return err(name.span, format!("'->' needs a pointer to a struct, not {}", self.show(&p.ty)));
                };
                let i = self.field(&to, name)?;
                let Ty::Struct(s) = to else { return Err(silent()) };
                let inner = Place { span: p.span, kind: PlaceKind::Deref(p, None), ty: to };
                (PlaceKind::Field(Box::new(inner), i), self.structs[s].fields[i].ty.clone())
            }
            Ast::Index(inner, index) => {
                // a constant's kind is known once it is worked out
                if let Ast::Name(n) = &inner.kind {
                    if let Ok(Named::Global(Global::Const(i))) = self.lookup(n, inner.span) {
                        self.constant(i)?;
                    }
                }
                let place = if self.is_place(inner) { Some(self.place_of(inner)?) } else { None };
                match place {
                    Some(place) if matches!(place.ty, Ty::Array(..)) => {
                        let Ty::Array(item, n) = place.ty.clone() else { return Err(silent()) };
                        let i = self.index(index)?;
                        if let ExprKind::Num(k) = i.kind {
                            if k >= n as i64 {
                                return err(index.span, format!("there is no element {k} in {}", self.show(&place.ty)));
                            }
                        }
                        (PlaceKind::Index(Box::new(place), i), *item)
                    }
                    _ => {
                        let p = self.value(inner, None)?.e;
                        let Some(to) = p.ty.target().cloned() else {
                            return err(inner.span, format!("{} has no elements", self.show(&p.ty)));
                        };
                        self.size(&to)?;
                        (PlaceKind::Offset(p, self.index(index)?), to)
                    }
                }
            }
            _ => return err(span, "this is a value, not a variable"),
        };
        self.size(&ty)?;
        Ok(Place { kind, ty, span })
    }

    /// The value before `*` or `->`, with the register's name if it is a predefined one.
    fn pointer_value(&mut self, e: &ast::Expr) -> Result<(Expr, Option<&'static str>)> {
        let register = match &e.kind {
            Ast::Name(n) => match self.lookup(n, e.span)? {
                Named::Register(name, _) => Some(name),
                _ => None,
            },
            _ => None,
        };
        let v = self.value(e, None)?;
        if matches!(v.bare, Bare::Number | Bare::Mask) {
            return err(e.span, "a number is not a pointer: give it a type with 'as', as in '*(0x200 as *u8)'");
        }
        Ok((v.e, register))
    }

    fn index(&mut self, e: &ast::Expr) -> Result<Expr> {
        let v = self.value(e, None)?;
        if let (Bare::Number | Bare::Mask, ExprKind::Num(n)) = (v.bare, &v.e.kind) {
            let ty = match n {
                n if *n < 0 => return err(e.span, "an index can't be negative"),
                0..=0xFF => Ty::U8,
                0x100..=0xFFFF => Ty::U16,
                _ => Ty::U32,
            };
            return self.fit(v, &ty);
        }
        if v.bare != Bare::No || !matches!(v.e.ty, Ty::Int { signed: false, .. }) {
            return err(e.span, format!("an index is an unsigned number, not {}", self.show(&v.e.ty)));
        }
        Ok(v.e)
    }

    /// Reads a place.
    fn load(&mut self, e: &ast::Expr) -> Result<Val> {
        let place = self.place(e)?;
        self.readable(&place)?;
        let (ty, span) = (place.ty.clone(), place.span);
        Ok(typed(Expr { kind: ExprKind::Load(Box::new(place)), ty, span }))
    }

    pub(super) fn readable(&mut self, place: &Place) -> Result<()> {
        if let Some(name) = register_of(place) {
            if self.access(name) == Access::Write {
                return err(place.span, format!("'{name}' can only be written"));
            }
        }
        if let (Some(i), Some(b)) = (local_of(place), &self.body) {
            if !b.assigned[i] && b.live {
                return err(place.span, format!("'{}' has no value yet", b.locals[i].name));
            }
        }
        Ok(())
    }

    pub(super) fn access(&self, register: &str) -> Access {
        self.target.register(register).map_or(Access::Both, |r| r.1.access)
    }

    /// Notes that a place's address is used, which keeps a local in memory.
    pub(super) fn take_address(&mut self, place: &Place) -> Result<()> {
        if let (Some(i), Some(b)) = (local_of(place), &mut self.body) {
            if let Some(pin) = &b.locals[i].pin {
                let (name, pin) = (&b.locals[i].name, pin.clone());
                return err(place.span, format!("'{name}' is in {pin}, so it has no address"));
            }
            b.locals[i].addressed = true;
            b.assigned[i] = true;
        }
        Ok(())
    }

    // --- values at compile time -----------------------------------------------------------------

    /// The value of an expression that must be known at compile time.
    pub(super) fn constant_value(&mut self, e: &Expr) -> Result<Value> {
        match &e.kind {
            ExprKind::Num(n) => Ok(Value::Num(*n)),
            ExprKind::Address(s) => Ok(Value::Address(*s, 0)),
            ExprKind::List(items) => {
                let mut items: Vec<_> = items.iter().collect();
                items.sort_by_key(|i| i.0);
                Ok(Value::List(items.into_iter().map(|i| self.constant_value(&i.1)).collect::<Result<_>>()?))
            }
            ExprKind::AddrOf(place) => self.constant_address(place),
            ExprKind::Load(place) => self.constant_load(place),
            // a near address is the same with a bank
            ExprKind::Convert(near) if near.ty.is_address() && e.ty.is_address() => self.constant_value(near),
            _ => err(blame(e).0, blame(e).1),
        }
    }

    fn constant_load(&mut self, place: &Place) -> Result<Value> {
        let element = |v: Value, i: usize| match v {
            Value::List(mut l) if i < l.len() => Ok(l.swap_remove(i)),
            _ => err(place.span, "what an asm block gives is not known until the program is assembled"),
        };
        match &place.kind {
            PlaceKind::Data(d) => Ok(self.data[*d].value.clone()),
            PlaceKind::Index(p, Expr { kind: ExprKind::Num(i), .. }) => element(self.constant_load(p)?, *i as usize),
            PlaceKind::Field(p, i) => element(self.constant_load(p)?, *i),
            PlaceKind::Index(_, i) => err(blame(i).0, blame(i).1),
            PlaceKind::Deref(..) | PlaceKind::Offset(..) => {
                err(place.span, "what a pointer points to is not known at compile time")
            }
            PlaceKind::Local(_) | PlaceKind::Var(_) => {
                err(place.span, "a variable's value is not known at compile time")
            }
        }
    }

    fn constant_address(&mut self, place: &Place) -> Result<Value> {
        let shifted = |v: Value, by: i64| match v {
            Value::Address(s, o) => Value::Address(s, o + by),
            Value::Num(n) => Value::Num(n + by),
            v => v,
        };
        match &place.kind {
            PlaceKind::Var(i) => Ok(Value::Address(Symbol::Var(*i), 0)),
            PlaceKind::Data(i) => Ok(Value::Address(Symbol::Data(*i), 0)),
            PlaceKind::Deref(p, _) => self.constant_value(p),
            PlaceKind::Field(p, i) => {
                let Ty::Struct(s) = p.ty else { return Err(silent()) };
                let offset = self.structs[s].fields[*i].offset as i64;
                Ok(shifted(self.constant_address(p)?, offset))
            }
            PlaceKind::Index(p, i) => {
                let Value::Num(i) = self.constant_value(i)? else { return Err(silent()) };
                let size = self.size(&place.ty)? as i64;
                Ok(shifted(self.constant_address(p)?, i * size))
            }
            PlaceKind::Offset(p, i) => {
                let Value::Num(i) = self.constant_value(i)? else { return Err(silent()) };
                let size = self.size(&place.ty)? as i64;
                Ok(shifted(self.constant_value(p)?, i * size))
            }
            PlaceKind::Local(_) => err(place.span, "a function's own variable has no address at compile time"),
        }
    }
}

/// Which part of an expression keeps it from being known at compile time, and why.
fn blame(e: &Expr) -> (Span, &'static str) {
    match &e.kind {
        ExprKind::Call(..) => (e.span, RUNS_LATER),
        ExprKind::Load(_) => (e.span, "a variable's value is not known at compile time"),
        ExprKind::Unary(_, a) | ExprKind::Convert(a) if !matches!(a.kind, ExprKind::Num(_)) => blame(a),
        ExprKind::Binary(_, a, b) => {
            if matches!(a.kind, ExprKind::Num(_)) {
                blame(b)
            } else {
                blame(a)
            }
        }
        _ => (e.span, "this is not known until the program is assembled"),
    }
}

/// The predefined register a place is, if any.
pub(super) fn register_of(place: &Place) -> Option<&'static str> {
    match &place.kind {
        PlaceKind::Deref(_, name) => *name,
        PlaceKind::Index(p, _) | PlaceKind::Field(p, _) => register_of(p),
        _ => None,
    }
}

/// The local a place is or is part of, if any.
pub(super) fn local_of(place: &Place) -> Option<usize> {
    match &place.kind {
        PlaceKind::Local(i) => Some(*i),
        PlaceKind::Index(p, _) | PlaceKind::Field(p, _) => local_of(p),
        _ => None,
    }
}

/// The constant data a place is or is part of, if any.
pub(super) fn data_of(place: &Place) -> Option<usize> {
    match &place.kind {
        PlaceKind::Data(i) => Some(*i),
        PlaceKind::Index(p, _) | PlaceKind::Field(p, _) => data_of(p),
        _ => None,
    }
}
