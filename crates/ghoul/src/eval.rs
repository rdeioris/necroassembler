//! Runs a checked program directly, to compare the compiled one with. It has no hardware, handlers or
//! `asm`, and stops at `main`'s last loop.
//!
//! The order of things, which compiled code keeps: operands and arguments from left to right; an
//! assignment finds its place first, then works out the value, then reads the place if it is one of
//! the `op=` forms, and writes it.

use crate::ast::{BinOp, UnOp};
use crate::check::fold;
use crate::hir::*;
use crate::target::Cpu;
use std::collections::HashMap;

/// A read or write of a top-level variable, of a local whose address is taken, or through a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub write: bool,
    pub address: u32,
    pub bytes: u32,
    /// Of up to 4 bytes; 0 for a copied array or struct.
    pub value: u32,
    /// Of an array or struct copied whole.
    pub copy: bool,
}

#[derive(Debug)]
pub struct Run {
    /// Each top-level variable's bytes, in the order of `Program::vars`.
    pub vars: Vec<Vec<u8>>,
    pub accesses: Vec<Access>,
    /// Where each variable is.
    pub addresses: Vec<u32>,
    /// Memory as it was before `main`, and where the data is in it.
    pub start: (HashMap<u32, u8>, Vec<u32>),
}

/// Why a program has no result: it goes on for too long, or does something not defined.
pub type Stop = String;

/// What a value is while it is worked out.
#[derive(Clone, Debug)]
enum Val {
    Num(i64),
    /// An array or a struct, as it is stored. True if it was read whole rather than written out.
    Bytes(Vec<u8>, bool),
}

enum Next {
    Go,
    Break,
    Continue,
    Return(Option<i64>),
}

/// Where a place is.
#[derive(Clone, Copy)]
enum At {
    /// A local in no memory.
    Local(usize),
    Memory {
        address: u32,
        seen: bool,
    },
}

#[derive(Clone, Copy)]
enum Slot {
    Value(i64),
    /// True if its address is taken.
    Memory(u32, bool),
}

struct Machine<'a> {
    p: &'a Program,
    memory: HashMap<u32, u8>,
    vars: Vec<u32>,
    data: Vec<u32>,
    accesses: Vec<Access>,
    steps: u64,
    /// The first free address for locals in memory.
    free: u32,
    calls: u32,
    /// The function that runs.
    now: usize,
}

type Out<T> = Result<T, Stop>;

/// Runs `main` up to its last loop, for at most `steps` statements and loop turns.
pub fn run(p: &Program, steps: u64) -> Out<Run> {
    run_with(p, steps, None)
}

/// The same with each variable at the address given, where a compiled program has it.
pub fn run_with(p: &Program, steps: u64, places: Option<&[u32]>) -> Out<Run> {
    let wide = p.target.cpu.pointer_size() == 4;
    let align = p.target.cpu.align();
    let mut m = Machine {
        p,
        memory: HashMap::new(),
        vars: Vec::new(),
        data: Vec::new(),
        accesses: Vec::new(),
        steps,
        free: if wide { 0x80_0000 } else { 0x9000 },
        calls: 0,
        now: p.main,
    };
    let mut next = match p.target.variables.start {
        0 if wide => 0x1_0000,
        0 => 0x4000,
        start => start,
    };
    let mut far = p.target.far.map_or((0, 0), |f| (f.0.start, f.1.start));
    // the next address in far memory for so many bytes, which stay in a bank
    let in_bank = |next: &mut u32, size: u32, first: u32| {
        if *next % 0x1_0000 + size > 0x1_0000 {
            *next = next.next_multiple_of(0x1_0000) + first;
        }
        std::mem::replace(next, *next + size)
    };
    for v in &p.vars {
        let address = match v.at {
            Some(at) => at as u32,
            None if v.far => in_bank(&mut far.1, p.size(&v.ty), 0),
            None => {
                let here = next;
                next = after(here, p.size(&v.ty), align);
                here
            }
        };
        m.vars.push(address);
    }
    if let Some(places) = places {
        m.vars = places.to_vec();
    }
    let mut next = match p.target.variables.start {
        _ if wide => 0x1000,
        0xC000 => 0x4000,
        _ => 0xC000,
    };
    for d in &p.data {
        let address = match d.at {
            Some(at) => at as u32,
            None if d.far => in_bank(&mut far.0, p.size(&d.ty), 0x8000),
            None => {
                let here = next;
                next = after(here, p.size(&d.ty), align);
                here
            }
        };
        m.data.push(address);
    }
    for (i, d) in p.data.iter().enumerate() {
        m.initial(m.data[i], &d.ty, Some(&d.value))?;
    }
    for (i, v) in p.vars.iter().enumerate() {
        m.initial(m.vars[i], &v.ty, v.value.as_ref())?;
    }
    let start = (m.memory.clone(), m.data.clone());
    let main = &p.funcs[p.main];
    let body = main.body.split_last().map_or(&[][..], |(_, rest)| rest);
    let mut frame = m.frame(main, &[]);
    m.block(body, &mut frame)?;
    let vars = p.vars.iter().zip(&m.vars).map(|(v, at)| m.bytes(*at, p.size(&v.ty))).collect::<Out<_>>()?;
    Ok(Run { vars, accesses: m.accesses, addresses: m.vars, start })
}

fn after(at: u32, size: u32, align: u32) -> u32 {
    (at + size).next_multiple_of(align)
}

impl Machine<'_> {
    // --- memory ---------------------------------------------------------------------------------

    fn bytes(&self, at: u32, len: u32) -> Out<Vec<u8>> {
        (at..at + len)
            .map(|a| self.memory.get(&a).copied().ok_or_else(|| format!("${a:X} is read before it is written")))
            .collect()
    }

    fn store(&mut self, at: u32, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.memory.insert(at + i as u32, *b);
        }
    }

    /// Clears memory for a value, and stores the value over it.
    fn initial(&mut self, at: u32, ty: &Ty, value: Option<&Value>) -> Out<()> {
        self.store(at, &vec![0; self.p.size(ty) as usize]);
        match (value, ty) {
            (None, _) => Ok(()),
            (Some(Value::List(items)), Ty::Array(item, _)) => {
                let size = self.p.size(item);
                items.iter().enumerate().try_for_each(|(i, v)| self.initial(at + i as u32 * size, item, Some(v)))
            }
            (Some(Value::List(items)), Ty::Struct(s)) => {
                let fields = &self.p.structs[*s].fields;
                items.iter().zip(fields).try_for_each(|(v, f)| self.initial(at + f.offset, &f.ty, Some(v)))
            }
            (Some(Value::Asm(_)), _) => Err("asm gives the data".into()),
            (Some(Value::Num(n)), _) => {
                let bytes = self.encode(*n, ty);
                self.store(at, &bytes);
                Ok(())
            }
            (Some(Value::Address(s, offset)), _) => {
                let bytes = self.encode(self.symbol(*s) as i64 + offset, ty);
                self.store(at, &bytes);
                Ok(())
            }
            (Some(Value::List(_)), _) => Err("a list where a number goes".into()),
        }
    }

    fn symbol(&self, s: Symbol) -> u32 {
        match s {
            Symbol::Var(i) => self.vars[i],
            Symbol::Data(i) => self.data[i],
            Symbol::Func(i) => 0x400 + 2 * i as u32,
        }
    }

    fn encode(&self, n: i64, ty: &Ty) -> Vec<u8> {
        let size = self.p.size(ty) as usize;
        if self.p.target.cpu.big_endian() {
            n.to_be_bytes()[8 - size..].to_vec()
        } else {
            n.to_le_bytes()[..size].to_vec()
        }
    }

    fn decode(&self, bytes: &[u8], ty: &Ty) -> i64 {
        let add = |n: i64, b: &u8| n << 8 | *b as i64;
        let n =
            if self.p.target.cpu.big_endian() { bytes.iter().fold(0, add) } else { bytes.iter().rev().fold(0, add) };
        fold::wrap_to(n, ty, self.p.target.cpu.pointer_size())
    }

    fn note(&mut self, write: bool, address: u32, bytes: u32, value: Option<i64>) -> Out<()> {
        match self.p.target.cpu {
            Cpu::M68000 if bytes > 1 && address % 2 == 1 => return Err(format!("${address:X} is odd")),
            Cpu::Mips if value.is_some() && !address.is_multiple_of(bytes) => {
                return Err(format!("${address:X} is not a multiple of {bytes}"));
            }
            _ => {}
        }
        self.accesses.push(Access { write, address, bytes, value: value.unwrap_or(0) as u32, copy: value.is_none() });
        Ok(())
    }

    fn read(&mut self, at: At, ty: &Ty, frame: &[Slot]) -> Out<Val> {
        let (address, seen) = match at {
            At::Local(i) => match frame[i] {
                Slot::Value(n) => return Ok(Val::Num(n)),
                Slot::Memory(address, seen) => (address, seen),
            },
            At::Memory { address, seen } => (address, seen),
        };
        let bytes = self.bytes(address, self.p.size(ty))?;
        let value = if ty.is_scalar() { Val::Num(self.decode(&bytes, ty)) } else { Val::Bytes(bytes, true) };
        if seen {
            self.note(false, address, self.p.size(ty), if let Val::Num(n) = value { Some(n) } else { None })?;
        }
        Ok(value)
    }

    fn write(&mut self, at: At, ty: &Ty, value: Val, frame: &mut [Slot]) -> Out<()> {
        let (address, seen) = match at {
            At::Local(i) => match (&mut frame[i], &value) {
                (Slot::Value(slot), Val::Num(n)) => {
                    *slot = *n;
                    return Ok(());
                }
                (Slot::Memory(address, seen), _) => (*address, *seen),
                _ => return Err("an array in a register".into()),
            },
            At::Memory { address, seen } => (address, seen),
        };
        match value {
            Val::Num(n) => {
                let bytes = self.encode(n, ty);
                self.store(address, &bytes);
                if seen {
                    self.note(true, address, bytes.len() as u32, Some(n))?;
                }
            }
            Val::Bytes(bytes, true) => {
                self.store(address, &bytes);
                if seen {
                    self.note(true, address, bytes.len() as u32, None)?;
                }
            }
            Val::Bytes(bytes, false) => self.write_parts(address, ty, &bytes, seen)?,
        }
        Ok(())
    }

    /// Writes each number of an array or struct, leaving the padding alone.
    fn write_parts(&mut self, at: u32, ty: &Ty, bytes: &[u8], seen: bool) -> Out<()> {
        match ty {
            Ty::Array(item, n) => {
                let size = self.p.size(item);
                (0..*n).try_for_each(|i| self.write_parts(at + i * size, item, &bytes[(i * size) as usize..], seen))
            }
            Ty::Struct(s) => {
                let p = self.p;
                let mut fields = p.structs[*s].fields.iter();
                fields.try_for_each(|f| self.write_parts(at + f.offset, &f.ty, &bytes[f.offset as usize..], seen))
            }
            _ => {
                let n = self.decode(&bytes[..self.p.size(ty) as usize], ty);
                let at = At::Memory { address: at, seen };
                self.write(at, ty, Val::Num(n), &mut [])
            }
        }
    }

    // --- code -----------------------------------------------------------------------------------

    fn frame(&mut self, f: &Func, args: &[i64]) -> Vec<Slot> {
        let mut frame = Vec::new();
        for (i, l) in f.locals.iter().enumerate() {
            if !l.addressed && l.ty.is_scalar() {
                frame.push(Slot::Value(args.get(i).copied().unwrap_or(0)));
                continue;
            }
            let address = self.free;
            self.free = after(self.free, self.p.size(&l.ty), self.p.target.cpu.align().max(2));
            for a in address..self.free {
                self.memory.remove(&a);
            }
            if let Some(n) = args.get(i) {
                let bytes = self.encode(*n, &l.ty);
                self.store(address, &bytes);
                let size = bytes.len() as u32;
                self.accesses.push(Access { write: true, address, bytes: size, value: *n as u32, copy: false });
            }
            frame.push(Slot::Memory(address, l.addressed));
        }
        frame
    }

    fn call(&mut self, f: usize, args: &[i64]) -> Out<Option<i64>> {
        if self.calls == 100 {
            return Err("the calls go too deep".into());
        }
        let p = self.p;
        let free = self.free;
        self.calls += 1;
        let from = std::mem::replace(&mut self.now, f);
        let mut frame = self.frame(&p.funcs[f], args);
        let next = self.block(&p.funcs[f].body, &mut frame)?;
        self.now = from;
        self.calls -= 1;
        self.free = free;
        Ok(if let Next::Return(n) = next { n } else { None })
    }

    fn step(&mut self) -> Out<()> {
        self.steps = self.steps.checked_sub(1).ok_or("the program goes on for too long")?;
        Ok(())
    }

    fn block(&mut self, stmts: &[Stmt], frame: &mut Vec<Slot>) -> Out<Next> {
        for s in stmts {
            self.step()?;
            match self.statement(s, frame)? {
                Next::Go => {}
                next => return Ok(next),
            }
        }
        Ok(Next::Go)
    }

    /// Runs a loop's body once. Some if the loop ends.
    fn turn(&mut self, body: &[Stmt], frame: &mut Vec<Slot>) -> Out<Option<Next>> {
        self.step()?;
        Ok(match self.block(body, frame)? {
            Next::Go | Next::Continue => None,
            Next::Break => Some(Next::Go),
            next => Some(next),
        })
    }

    fn statement(&mut self, s: &Stmt, frame: &mut Vec<Slot>) -> Out<Next> {
        match &s.kind {
            StmtKind::Let(_, None) => {}
            StmtKind::Let(i, Some(e)) => {
                let v = self.value(e, frame)?;
                self.write(self.local(*i, frame), &e.ty, v, frame)?;
            }
            StmtKind::Assign(place, op, e) => {
                let at = self.place(place, frame)?;
                let mut v = self.value(e, frame)?;
                if let (Some(op), Val::Num(b)) = (op, &v) {
                    let Val::Num(a) = self.read(at, &place.ty, frame)? else { return Err("not a number".into()) };
                    v = Val::Num(self.operate(*op, a, *b, &place.ty, &place.ty)?);
                }
                self.write(at, &place.ty, v, frame)?;
            }
            StmtKind::Expr(e) => {
                let ExprKind::Call(f, args) = &e.kind else { return Err("not a call".into()) };
                let args = self.args(args, frame)?;
                self.call(*f, &args)?;
            }
            StmtKind::If(cond, yes, no) => {
                let body = if self.number(cond, frame)? != 0 { yes } else { no };
                return self.block(body, frame);
            }
            StmtKind::While(cond, body) => {
                while self.number(cond, frame)? != 0 {
                    if let Some(next) = self.turn(body, frame)? {
                        return Ok(next);
                    }
                }
            }
            StmtKind::ForRange(i, from, to, body) => {
                let ty = &from.ty;
                let (from, to) = (self.number(from, frame)?, self.number(to, frame)?);
                for n in from..to {
                    self.write(self.local(*i, frame), ty, Val::Num(n), frame)?;
                    if let Some(next) = self.turn(body, frame)? {
                        return Ok(next);
                    }
                }
            }
            StmtKind::ForEach(i, items, body) => {
                let At::Memory { address, .. } = self.place(items, frame)? else { return Err("not in memory".into()) };
                let Ty::Array(item, n) = &items.ty else { return Err("not an array".into()) };
                let pointer = self.p.funcs[self.now].locals[*i].ty.clone();
                for k in 0..*n {
                    let at = address + k * self.p.size(item);
                    self.write(self.local(*i, frame), &pointer, Val::Num(at as i64), frame)?;
                    if let Some(next) = self.turn(body, frame)? {
                        return Ok(next);
                    }
                }
            }
            StmtKind::Break => return Ok(Next::Break),
            StmtKind::Continue => return Ok(Next::Continue),
            StmtKind::Return(e) => {
                let n = e.as_ref().map(|e| self.number(e, frame)).transpose()?;
                return Ok(Next::Return(n));
            }
            StmtKind::Asm(_) => return Err("the program has asm".into()),
            StmtKind::Block(b) => return self.block(b, frame),
        }
        Ok(Next::Go)
    }

    fn args(&mut self, args: &[Expr], frame: &mut Vec<Slot>) -> Out<Vec<i64>> {
        args.iter().map(|e| self.number(e, frame)).collect()
    }

    fn number(&mut self, e: &Expr, frame: &mut Vec<Slot>) -> Out<i64> {
        match self.value(e, frame)? {
            Val::Num(n) => Ok(n),
            Val::Bytes(..) => Err("an array where a number goes".into()),
        }
    }

    fn value(&mut self, e: &Expr, frame: &mut Vec<Slot>) -> Out<Val> {
        Ok(Val::Num(match &e.kind {
            ExprKind::Num(n) => *n,
            ExprKind::Address(s) => self.symbol(*s) as i64,
            ExprKind::Load(place) => {
                let at = self.place(place, frame)?;
                return self.read(at, &e.ty, frame);
            }
            ExprKind::AddrOf(place) => match self.place(place, frame)? {
                At::Memory { address, .. } => address as i64,
                At::Local(_) => return Err("a register has no address".into()),
            },
            ExprKind::Unary(op, a) => {
                let n = self.number(a, frame)?;
                let n = match op {
                    UnOp::Neg => -n,
                    UnOp::BitNot => !n,
                    UnOp::Not => 1 - n,
                };
                fold::wrap_to(n, &e.ty, self.p.target.cpu.pointer_size())
            }
            ExprKind::Binary(op @ (BinOp::Both | BinOp::Either), a, b) => {
                let a = self.number(a, frame)?;
                if (a != 0) == (*op == BinOp::Either) {
                    a
                } else {
                    self.number(b, frame)?
                }
            }
            ExprKind::Binary(op, a, b) => {
                let (x, y) = (self.number(a, frame)?, self.number(b, frame)?);
                self.operate(*op, x, y, &a.ty, &e.ty)?
            }
            ExprKind::Convert(a) => {
                let n = self.number(a, frame)?;
                fold::wrap_to(n, &e.ty, self.p.target.cpu.pointer_size())
            }
            ExprKind::Call(f, args) => {
                let args = self.args(args, frame)?;
                self.call(*f, &args)?.ok_or("no result")?
            }
            ExprKind::List(items) => {
                let mut bytes = vec![0; self.p.size(&e.ty) as usize];
                for (i, item) in items {
                    let offset = match &e.ty {
                        Ty::Struct(s) => self.p.structs[*s].fields[*i as usize].offset,
                        _ => i * self.p.size(&item.ty),
                    } as usize;
                    let part = match self.value(item, frame)? {
                        Val::Num(n) => self.encode(n, &item.ty),
                        Val::Bytes(b, _) => b,
                    };
                    bytes[offset..offset + part.len()].copy_from_slice(&part);
                }
                return Ok(Val::Bytes(bytes, false));
            }
        }))
    }

    fn operate(&self, op: BinOp, a: i64, b: i64, ty: &Ty, result: &Ty) -> Out<i64> {
        match op {
            BinOp::Div | BinOp::Rem if b == 0 => return Err("division by zero".into()),
            BinOp::Shl | BinOp::Shr if !(0..8 * self.p.size(ty) as i64).contains(&b) => {
                return Err(format!("a shift by {b}"));
            }
            _ => {}
        }
        Ok(fold::wrap_to(fold::binary(op, a, b) as i64, result, self.p.target.cpu.pointer_size()))
    }

    fn local(&self, i: usize, frame: &[Slot]) -> At {
        match frame[i] {
            Slot::Memory(address, seen) => At::Memory { address, seen },
            Slot::Value(_) => At::Local(i),
        }
    }

    fn place(&mut self, place: &Place, frame: &mut Vec<Slot>) -> Out<At> {
        let pointer = |n: i64| At::Memory { address: n as u32, seen: true };
        let further = |at: At, by: i64, p: &Program| match at {
            At::Memory { address, seen } => {
                let n = fold::wrap_to(address as i64 + by, &Ty::Addr, p.target.cpu.pointer_size());
                // the bank stays
                let bank = if p.target.cpu.has_far() { address & 0xFFFF_0000 } else { 0 };
                At::Memory { address: bank | n as u32, seen }
            }
            at => at,
        };
        Ok(match &place.kind {
            PlaceKind::Local(i) => self.local(*i, frame),
            PlaceKind::Var(i) => pointer(self.vars[*i] as i64),
            PlaceKind::Data(i) => At::Memory { address: self.data[*i], seen: false },
            PlaceKind::Deref(p, _) => pointer(self.number(p, frame)?),
            PlaceKind::Offset(p, i) => {
                let (p, i) = (self.number(p, frame)?, self.number(i, frame)?);
                further(pointer(p), i * self.p.size(&place.ty) as i64, self.p)
            }
            PlaceKind::Index(inner, i) => {
                let at = self.place(inner, frame)?;
                let i = self.number(i, frame)?;
                if let Ty::Array(_, n) = &inner.ty {
                    if i >= *n as i64 {
                        return Err(format!("there is no element {i}"));
                    }
                }
                further(at, i * self.p.size(&place.ty) as i64, self.p)
            }
            PlaceKind::Field(inner, i) => {
                let Ty::Struct(s) = inner.ty else { return Err("not a struct".into()) };
                let at = self.place(inner, frame)?;
                further(at, self.p.structs[s].fields[*i].offset as i64, self.p)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use necroassembler::source::NoFs;

    fn program(target: &str, top: &str, body: &str) -> Program {
        let source = format!("{top}\nfn main() {{\n{body}\nwhile true {{ }} }}");
        crate::check("t.ghoul", &source, target, &[], &NoFs).unwrap_or_else(|f| {
            panic!("{source}\n{:?}", f.diagnostics.iter().map(|d| d.to_string()).collect::<Vec<_>>())
        })
    }

    fn try_run(target: &str, top: &str, body: &str) -> Out<Run> {
        run(&program(target, top, body), 100_000)
    }

    /// The bytes of the first variable, on both CPUs.
    fn both(top: &str, body: &str) -> (Vec<u8>, Vec<u8>) {
        let first = |t: &str| try_run(t, top, body).unwrap_or_else(|e| panic!("{t}: {body}: {e}")).vars.swap_remove(0);
        (first("genesis"), first("nes"))
    }

    /// The first variable as a number, which both CPUs must agree on.
    fn number(top: &str, body: &str) -> u32 {
        let (big, mut little) = both(top, body);
        little.reverse();
        assert_eq!(big, little, "{body}");
        big.iter().fold(0, |n, b| n << 8 | *b as u32)
    }

    #[test]
    fn every_operator_at_every_width() {
        use BinOp::*;
        let ops = [Add, Sub, Mul, Div, Rem, And, Or, Xor, Shl, Shr, Eq, Ne, Lt, Le, Gt, Ge];
        for (name, bits, signed) in [
            ("u8", 8, false),
            ("i8", 8, true),
            ("u16", 16, false),
            ("i16", 16, true),
            ("u32", 32, false),
            ("i32", 32, true),
        ] {
            let mask: i128 = (1 << bits) - 1;
            let signed_value = |n: i128| if signed && n >> (bits - 1) & 1 == 1 { n - (1 << bits) } else { n };
            let edges = [0, 1, 2, 7, mask >> 1, (mask >> 1) + 1, mask - 1, mask].map(signed_value);
            for op in ops {
                for a in edges {
                    for b in edges {
                        if matches!(op, Div | Rem) && b == 0 || matches!(op, Shl | Shr) && !(0..bits).contains(&b) {
                            continue;
                        }
                        // worked out here in a different way from the evaluator's
                        let expected = match op {
                            Add => a + b,
                            Sub => a - b,
                            Mul => a * b,
                            Div => (a.abs() / b.abs()) * a.signum() * b.signum(),
                            Rem => (a.abs() % b.abs()) * a.signum(),
                            And => a & b,
                            Or => a | b,
                            Xor => a ^ b,
                            Shl => a * (1 << b),
                            Shr => a.div_euclid(1 << b),
                            Eq => (a == b) as i128,
                            Ne => (a != b) as i128,
                            Lt => (a < b) as i128,
                            Le => (a <= b) as i128,
                            Gt => (a > b) as i128,
                            _ => (a >= b) as i128,
                        };
                        let ty = if op.compares() { "bool" } else { name };
                        let expected = (expected & if op.compares() { 1 } else { mask }) as u32;
                        let run = |body: &str, top: &str| {
                            number(&format!("let r: {ty}\nlet x: {name} = {a}\nlet y: {name} = {b}{top}"), body)
                        };
                        let text = op.text();
                        assert_eq!(run(&format!("r = x {text} y"), ""), expected, "{a} {text} {b} as {name}");
                        // and at compile time
                        let constants =
                            format!("\nconst X: {name} = {a}\nconst Y: {name} = {b}\nconst R: {ty} = X {text} Y");
                        assert_eq!(run("r = R", &constants), expected, "constant {a} {text} {b} as {name}");
                    }
                }
            }
        }
    }

    #[test]
    fn unary_and_conversions() {
        assert_eq!(number("let r: i16\nlet a: i8 = -128", "r = -a as i16"), 0xFF80);
        assert_eq!(number("let r: u16\nlet a: i8 = -2", "r = a as u16"), 0xFFFE);
        assert_eq!(number("let r: u16\nlet a: u8 = 0xFE", "r = a as i16 as u16"), 0xFE);
        assert_eq!(number("let r: u8\nlet a: u32 = 0x12345678", "r = ~(a as u8)"), 0x87);
        assert_eq!(number("let r: u8\nlet b: bool = true", "r = b as u8 + (!b) as u8"), 1);
    }

    #[test]
    fn stopping_early() {
        let top = "let n: u8\nfn t() -> bool { n += 1\nreturn true }\nfn f() -> bool { n += 16\nreturn false }";
        assert_eq!(number(top, "if f() && t() || t() { n += 2 }"), 0x13);
        assert_eq!(number(top, "if t() || f() { }\nif f() && t() { }"), 0x11);
    }

    #[test]
    fn byte_orders_and_layout() {
        let (big, little) =
            both("struct S { a: u8, b: u16, c: u32 }\nlet s: S", "s = S { c: 0x01020304, a: 9, b: 0x0506 }");
        assert_eq!(big, [9, 0, 5, 6, 1, 2, 3, 4]);
        assert_eq!(little, [9, 6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn pointers_arrays_and_loops() {
        let top = "let sum: u16\nstruct B { x: u8, n: u16 }\nlet bs: [B; 3] = [B { x: 1, n: 10 }, B { x: 2, n: 20 }, B { x: 3, n: 30 }]\n\
                   fn add(b: *B, p: *u16) { *p += b->n + b->x as u16 }";
        assert_eq!(number(top, "for b in bs { add(b, &sum) }"), 66);
        assert_eq!(number(top, "for i in 0..3 { if i == 1 { continue }\nsum += bs[i].n }"), 40);
        assert_eq!(number(top, "let i: u8 = 0\nwhile true { i += 1\nif i == 200 { break } }\nsum = i as u16"), 200);
        assert_eq!(number(top, "for i in 0..256 { sum += i as u16 }"), 32640);
        assert_eq!(number(top, "let p = &bs[1]\nsum = p[1].n"), 30);
        assert_eq!(number(top, "let c = bs[2]\nbs[2].n = 0\nlet q = &c\nsum = q->n"), 30);
        assert_eq!(number(top, "let a: [u16; 2] = [7, 8]\nsum = a[0]\na = [a[1], a[0]]\nsum = sum * 16 + a[0]"), 0x78);
    }

    #[test]
    fn accesses_in_order() {
        let r = try_run(
            "nes",
            "let a: u8 = 1\nlet b: [u8; 2] = [5, 6]\nfn f() -> u8 { return a }",
            "b[f()] += a\nlet c = b[0] + b[1]\nb = [c, c]\na = 0",
        )
        .unwrap();
        let (a, b) = (r.addresses[0], r.addresses[1]);
        let list: Vec<_> = r.accesses.iter().map(|x| (x.write, x.address, x.value)).collect();
        assert_eq!(
            list,
            [
                (false, a, 1),
                (false, a, 1),
                (false, b + 1, 6),
                (true, b + 1, 7),
                (false, b, 5),
                (false, b + 1, 7),
                (true, b, 12),
                (true, b + 1, 12),
                (true, a, 0)
            ]
        );
    }

    #[test]
    fn what_has_no_result() {
        let stop = |top: &str, body: &str| try_run("genesis", top, body).err().unwrap();
        assert_eq!(stop("let a: u8", "a = 1 / a"), "division by zero");
        assert_eq!(stop("let a: u8 = 8", "a = a << a"), "a shift by 8");
        assert_eq!(stop("let a: u8", "while a == 0 { }"), "the program goes on for too long");
        assert_eq!(stop("fn f() { f() }", "f()"), "the calls go too deep");
        assert_eq!(stop("let a: [u8; 4]\nlet i: u8 = 4", "a[i] = 1"), "there is no element 4");
        assert_eq!(stop("let a: [u8; 4]", "*(&a[1] as *u16) = 1"), "$FF0001 is odd");
        assert_eq!(stop("", "asm { nop }"), "the program has asm");
    }
}
