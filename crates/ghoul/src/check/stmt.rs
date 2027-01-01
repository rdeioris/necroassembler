//! Functions and statements, and which locals have a value where.

use super::expr::{data_of, local_of, register_of};
use super::*;
use crate::ast::{BinOp, StmtKind as Ast};
use crate::hir::{ExprKind, Place, Stmt, StmtKind};
use crate::target::Access;

/// Which locals have a value, and whether anything gets here.
type Flow = (Vec<bool>, bool);

/// What holds after two ways meet.
fn join(a: Flow, b: Flow) -> Flow {
    match (a.1, b.1) {
        (true, true) => (a.0.iter().zip(&b.0).map(|(a, b)| *a && *b).collect(), true),
        (true, false) => a,
        _ => b,
    }
}

impl<'a> Checker<'a> {
    /// Works out a function's parameters and result, or a handler's vector.
    pub(super) fn signature(&mut self, i: usize) {
        let mut func = Func {
            name: String::new(),
            span: Span::default(),
            params: 0,
            ret: None,
            ret_pin: None,
            locals: Vec::new(),
            body: Vec::new(),
            end: Span::default(),
            vector: None,
            calls: Vec::new(),
            used: false,
        };
        match self.callables[i] {
            Callable::Fn(f) => {
                (func.name, func.span, func.end) = (f.name.text.clone(), f.name.span, f.body.end);
                func.params = f.params.len();
                for p in &f.params {
                    let (ty, pin) = self.parameter(p, &func.locals).unwrap_or_else(|e| {
                        self.report(e);
                        (Ty::U8, None)
                    });
                    func.locals.push(local(&p.name, ty, pin));
                }
                if let Some((ty, pin)) = &f.ret {
                    match self.ty(ty) {
                        Ok(t) if !t.is_scalar() => {
                            let t = self.show(&t);
                            self.error(ty.span, format!("a function can't return {t}: pass it a pointer to fill"));
                        }
                        Ok(t) => {
                            match pin.as_ref().map(|p| self.pin(p, &t)).transpose() {
                                Ok(pin) => func.ret_pin = pin,
                                Err(e) => self.report(e),
                            }
                            func.ret = Some(t);
                        }
                        Err(e) => self.report(e),
                    }
                }
            }
            Callable::Interrupt(h) => {
                (func.name, func.span, func.end) = (h.name.text.clone(), h.name.span, h.body.end);
            }
        }
        self.funcs.push(func);
    }

    fn parameter(&mut self, p: &ast::Param, before: &[Local]) -> Result<(Ty, Option<String>)> {
        let ty = self.ty(&p.ty)?;
        if !ty.is_scalar() {
            let t = self.show(&ty);
            return err(p.ty.span, format!("a parameter can't be {t}: pass a pointer, '*{t}'"));
        }
        let pin = p.pin.as_ref().map(|r| self.pin(r, &ty)).transpose()?;
        if let Some(other) = before.iter().find(|l| pin.is_some() && l.pin == pin) {
            return err(
                p.pin.as_ref().unwrap().span,
                format!("'{}' is already in {}", other.name, p.pin.as_ref().unwrap().text),
            );
        }
        Ok((ty, pin))
    }

    /// Checks a function's body.
    pub(super) fn function(&mut self, i: usize) {
        let body = match self.callables[i] {
            Callable::Fn(f) => &f.body,
            Callable::Interrupt(h) => {
                self.handler(i, h);
                &h.body
            }
        };
        let locals = self.funcs[i].locals.clone();
        self.body = Some(Body { index: i, live: true, ..Body::default() });
        for l in locals {
            let name = ast::Name { text: l.name.clone(), span: l.span };
            self.add_local(&name, Some(l), true, false);
        }
        let stmts = self.statements(body);
        let b = self.body.take().unwrap();
        if let (true, Some(ty)) = (b.live, &self.funcs[i].ret) {
            let message = format!("'{}' can end without returning a {}", self.funcs[i].name, self.show(ty));
            self.error(body.end, message);
        }
        if !self.target.cpu.fixed_locals() {
            for (l, span) in &b.in_asm {
                let l = &b.locals[*l];
                if l.addressed || !l.ty.is_scalar() {
                    let why = if l.ty.is_scalar() { "its address is taken" } else { "it is not a single value" };
                    self.error(*span, format!("asm can't use '{}', as it lives on the stack: {why}", l.name));
                }
            }
        }
        let f = &mut self.funcs[i];
        (f.locals, f.body, f.calls) = (b.locals, stmts, b.calls);
    }

    /// Declares a local, or with None a name whose declaration failed.
    fn add_local(&mut self, name: &ast::Name, l: Option<Local>, assigned: bool, counted: bool) -> usize {
        let index = self.body.as_ref().unwrap().locals.len();
        let earlier = self.body.as_ref().unwrap().scope.iter().find(|s| s.0 == name.text).and_then(|s| s.1);
        let earlier = earlier.map(|i| self.body.as_ref().unwrap().locals[i].span);
        let earlier =
            earlier.or_else(|| self.names.get(&name.text).filter(|g| !matches!(g.0, Global::Define(_))).map(|g| g.1));
        if let Some(first) = earlier {
            self.error(name.span, format!("'{}' is already declared at {}", name.text, self.at(first)));
        } else if self.names.contains_key(&name.text) {
            self.error(name.span, format!("'{}' is already defined with -D", name.text));
        } else if TYPES.contains(&name.text.as_str()) {
            self.error(name.span, format!("'{}' is a type", name.text));
        }
        let b = self.body.as_mut().unwrap();
        b.scope.push((name.text.clone(), l.is_some().then_some(index)));
        if let Some(l) = l {
            b.locals.push(l);
            b.assigned.push(assigned);
            b.counted.push(counted);
        }
        index
    }

    fn flow(&self) -> Flow {
        let b = self.body.as_ref().unwrap();
        (b.assigned.clone(), b.live)
    }

    /// Goes back to an earlier point. Locals declared since are out of reach, whatever they hold.
    fn set_flow(&mut self, (mut assigned, live): Flow) {
        let b = self.body.as_mut().unwrap();
        assigned.resize(b.locals.len(), true);
        (b.assigned, b.live) = (assigned, live);
    }

    pub(super) fn statements(&mut self, block: &ast::Block) -> Vec<Stmt> {
        let open = self.body.as_ref().unwrap().scope.len();
        let mut out = Vec::new();
        for s in &block.stmts {
            match self.statement(s) {
                Ok(kind) => out.push(Stmt { kind, span: s.span }),
                Err(e) => self.report(e),
            }
        }
        self.body.as_mut().unwrap().scope.truncate(open);
        out
    }

    fn statement(&mut self, s: &ast::Stmt) -> Result<StmtKind> {
        Ok(match &s.kind {
            Ast::Let(l) => match self.let_local(l) {
                Ok((i, e)) => StmtKind::Let(i, e),
                Err(e) => {
                    // with its type known, the rest of the function can still be checked
                    let ty = l.ty.as_ref().and_then(|t| self.declared_type(t, l.value.as_ref()).ok());
                    self.add_local(&l.name, ty.map(|ty| local(&l.name, ty, None)), true, false);
                    return Err(e);
                }
            },
            Ast::Assign(target, op, value) => self.assign(target, *op, value, s.span)?,
            Ast::Expr(e) => {
                let ast::ExprKind::Call(name, args) = &e.kind else { return Err(silent()) };
                let (kind, ty) = self.call(name, args, e.span)?;
                // a stand-in type for a call that returns nothing
                StmtKind::Expr(Expr { kind, ty: ty.unwrap_or(Ty::Bool), span: e.span })
            }
            Ast::If(cond, yes, no) => {
                let cond = self.expect(cond, &Ty::Bool);
                let before = self.flow();
                let yes = self.statements(yes);
                let after = self.flow();
                self.set_flow(before);
                let no = no.as_ref().map_or(Vec::new(), |no| self.statements(no));
                let mut after = after;
                let now = self.flow();
                after.0.resize(now.0.len(), true);
                self.set_flow(join(after, now));
                StmtKind::If(cond?, yes, no)
            }
            Ast::While(cond, body) => {
                let cond = self.expect(cond, &Ty::Bool);
                let before = self.flow();
                let (body, breaks) = self.looped(body);
                let endless = matches!(&cond, Ok(Expr { kind: ExprKind::Num(1), .. }));
                let mut after = if endless { (before.0, false) } else { before };
                let len = self.body.as_ref().unwrap().locals.len();
                after.0.resize(len, true);
                for mut b in breaks {
                    b.resize(len, true);
                    after = join(after, (b, true));
                }
                self.set_flow(after);
                StmtKind::While(cond?, body)
            }
            Ast::ForRange(name, from, to, body) => {
                let range = self.range(from, to);
                let (l, range) = match range {
                    Ok((from, to)) => (Some(local(name, from.ty.clone(), None)), Ok((from, to))),
                    Err(e) => (None, Err(e)),
                };
                let (i, body) = self.for_body(name, l, body);
                let (from, to) = range?;
                StmtKind::ForRange(i, from, to, body)
            }
            Ast::ForEach(name, items, body) => {
                let items = self.elements(items);
                let (l, items) = match items {
                    Ok((place, item)) => match self.pointer_to(&place, item) {
                        Ok(ty) => (Some(local(name, ty, None)), Ok(place)),
                        Err(e) => (None, Err(e)),
                    },
                    Err(e) => (None, Err(e)),
                };
                let (i, body) = self.for_body(name, l, body);
                StmtKind::ForEach(i, items?, body)
            }
            Ast::Break | Ast::Continue => {
                let b = self.body.as_mut().unwrap();
                let word = if matches!(s.kind, Ast::Break) { "break" } else { "continue" };
                if b.breaks.is_empty() {
                    return err(s.span, format!("'{word}' is only for loops"));
                }
                if word == "break" && b.live {
                    let assigned = b.assigned.clone();
                    b.breaks.last_mut().unwrap().push(assigned);
                }
                b.live = false;
                if word == "break" {
                    StmtKind::Break
                } else {
                    StmtKind::Continue
                }
            }
            Ast::Return(value) => {
                let f = self.body.as_ref().unwrap().index;
                self.body.as_mut().unwrap().live = false;
                let (name, ret) = (self.funcs[f].name.clone(), self.funcs[f].ret.clone());
                if name == "main" {
                    return err(s.span, "'main' has nowhere to return to: it ends with 'while true { ... }'");
                }
                match (value, ret) {
                    (None, None) => StmtKind::Return(None),
                    (Some(e), Some(ty)) => {
                        // what follows the value is out of reach, the value is not
                        self.body.as_mut().unwrap().live = true;
                        let e = self.expect(e, &ty);
                        self.body.as_mut().unwrap().live = false;
                        StmtKind::Return(Some(e?))
                    }
                    (Some(e), None) => return err(e.span, format!("'{name}' returns nothing")),
                    (None, Some(ty)) => return err(s.span, format!("'{name}' returns a {}", self.show(&ty))),
                }
            }
            Ast::Asm(text) => StmtKind::Asm(self.asm_block(text)?),
            Ast::Block(b) => StmtKind::Block(self.statements(b)),
        })
    }

    /// A loop's body, with what was assigned at each `break` out of it.
    fn looped(&mut self, body: &ast::Block) -> (Vec<Stmt>, Vec<Vec<bool>>) {
        self.body.as_mut().unwrap().breaks.push(Vec::new());
        let stmts = self.statements(body);
        (stmts, self.body.as_mut().unwrap().breaks.pop().unwrap())
    }

    fn for_body(&mut self, name: &ast::Name, l: Option<Local>, body: &ast::Block) -> (usize, Vec<Stmt>) {
        let open = self.body.as_ref().unwrap().scope.len();
        let i = self.add_local(name, l, true, true);
        let before = self.flow();
        let (stmts, _) = self.looped(body);
        // the loop may not run at all
        self.set_flow(before);
        self.body.as_mut().unwrap().scope.truncate(open);
        (i, stmts)
    }

    fn range(&mut self, from: &ast::Expr, to: &ast::Expr) -> Result<(Expr, Expr)> {
        let (a, b) = (self.value(from, None)?, self.value(to, None)?);
        let bare = |v: &super::expr::Val| matches!(v.bare, Bare::Number | Bare::Mask);
        if let (true, true, ExprKind::Num(x), ExprKind::Num(y)) = (bare(&a), bare(&b), &a.e.kind, &b.e.kind) {
            let (x, y) = (*x, *y);
            if x < 0 || y < 0 {
                return err(from.span, "a range below zero needs a type, as in '-3 as i8'");
            }
            let ty = match (y - 1).max(x) {
                ..=0xFF => Ty::U8,
                0x100..=0xFFFF => Ty::U16,
                0x1_0000..=0xFFFF_FFFF => Ty::U32,
                _ => return err(to.span, "this range is too large"),
            };
            return Ok((Expr { ty: ty.clone(), ..a.e }, Expr { ty, ..b.e }));
        }
        let (a, b) = if bare(&a) {
            let ty = b.e.ty.clone();
            (self.fit(a, &ty)?, b.e)
        } else if bare(&b) {
            let ty = a.e.ty.clone();
            let b = self.fit(b, &ty)?;
            (a.e, b)
        } else {
            (a.e, b.e)
        };
        if !a.ty.is_int() {
            return err(from.span, format!("a range counts numbers, not {}", self.show(&a.ty)));
        }
        if a.ty != b.ty {
            let (x, y) = (self.show(&a.ty), self.show(&b.ty));
            return err(from.span, format!("the range goes from {x} to {y}: convert one with 'as'"));
        }
        Ok((a, b))
    }

    /// The array a `for` walks, with the type of its elements.
    fn elements(&mut self, e: &ast::Expr) -> Result<(Place, Ty)> {
        let place = self.place(e)?;
        let Ty::Array(item, _) = place.ty.clone() else {
            return err(e.span, format!("'for' walks an array or a range, not {}", self.show(&place.ty)));
        };
        self.take_address(&place)?;
        Ok((place, *item))
    }

    fn let_local(&mut self, l: &ast::Let) -> Result<(usize, Option<Expr>)> {
        let ty = l.ty.as_ref().map(|t| self.declared_type(t, l.value.as_ref())).transpose()?;
        if let Some(at) = &l.at {
            return err(at.span, "only a top-level variable can be placed with '@'");
        }
        let value = match (&l.value, &ty) {
            (Some(e), Some(ty)) => Some(self.expect_declared(e, ty)?),
            (Some(e), None) => {
                let v = self.value(e, None)?;
                Some(self.settled(v, &l.name)?)
            }
            (None, _) => None,
        };
        let Some(ty) = ty.or_else(|| value.as_ref().map(|v| v.ty.clone())) else { return Err(silent()) };
        self.size(&ty)?;
        let mut new = local(&l.name, ty, None);
        match &l.place {
            Some(p) if self.target.cpu.can_pin(&p.text) => new.pin = Some(self.pin(p, &new.ty)?),
            Some(p) if p.text == "zp" => new.zero_page = self.zero_page(&l.place)?,
            Some(p) => {
                self.pin(p, &new.ty)?;
            }
            None => {}
        }
        let i = self.add_local(&l.name, Some(new), value.is_some(), false);
        Ok((i, value))
    }

    fn assign(&mut self, target: &ast::Expr, op: Option<BinOp>, value: &ast::Expr, span: Span) -> Result<StmtKind> {
        let place = self.place(target)?;
        if let Some(d) = data_of(&place) {
            return err(target.span, format!("'{}' is a constant", self.data[d].name));
        }
        if let Some(name) = register_of(&place) {
            match self.access(name) {
                Access::Read => return err(target.span, format!("'{name}' can only be read")),
                Access::Write if op.is_some() => {
                    let message =
                        format!("'{name}' can only be written: keep its value in a variable to change part of it");
                    return err(target.span, message);
                }
                _ => {}
            }
        }
        let local = local_of(&place);
        if let Some(i) = local {
            let b = self.body.as_ref().unwrap();
            if b.counted[i] {
                return err(target.span, format!("'{}' belongs to its 'for' loop, which changes it", b.locals[i].name));
            }
        }
        if op.is_some() {
            self.readable(&place)?;
        }
        let value = self.expect(value, &place.ty)?;
        if let Some(op) = op {
            self.operands(op, &place.ty, &value, span)?;
        }
        if let Some(i) = local {
            self.body.as_mut().unwrap().assigned[i] = true;
        }
        Ok(StmtKind::Assign(place, op, value))
    }
}

fn local(name: &ast::Name, ty: Ty, pin: Option<String>) -> Local {
    Local { name: name.text.clone(), span: name.span, ty, pin, zero_page: false, addressed: false, in_asm: false }
}
