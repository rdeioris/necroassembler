//! Three-address code run as it is, against the checked program run by `eval`.

use crate::check::fold;
use crate::eval::{self, Access};
use crate::hir::{Program, Symbol};
use crate::ir::*;
use crate::{lower, opt};
use necroassembler::source::NoFs;
use std::collections::HashMap;

struct Machine<'a> {
    p: &'a Program,
    code: Vec<Function>,
    memory: HashMap<u32, u8>,
    vars: Vec<u32>,
    data: Vec<u32>,
    free: u32,
    accesses: Vec<Access>,
    steps: u32,
}

impl Machine<'_> {
    fn symbol(&self, s: Symbol) -> i64 {
        match s {
            Symbol::Var(i) => self.vars[i] as i64,
            Symbol::Data(i) => self.data[i] as i64,
            Symbol::Func(i) => 0x400 + 2 * i as i64,
        }
    }

    fn read(&self, at: u32, n: u32) -> i64 {
        let byte = |i: u32| self.memory.get(&(at + i)).copied().unwrap_or(0xEE) as i64;
        if self.p.target.cpu.big_endian() {
            (0..n).fold(0, |v, i| v << 8 | byte(i))
        } else {
            (0..n).rev().fold(0, |v, i| v << 8 | byte(i))
        }
    }

    fn write(&mut self, at: u32, n: u32, v: i64) {
        for i in 0..n {
            let shift = 8 * if self.p.target.cpu.big_endian() { n - 1 - i } else { i };
            self.memory.insert(at + i, (v >> shift) as u8);
        }
    }

    fn call(&mut self, func: usize, args: &[i64]) -> i64 {
        let f = self.code[func].clone();
        let mut temps = vec![0x5A5A_5A5A_5A5Ai64; f.temps.len()];
        let free = self.free;
        let mut slots = Vec::new();
        // named ones first, where `eval` has them
        for s in &f.slots {
            slots.push(self.free);
            self.free = (self.free + s.size).next_multiple_of(self.p.target.cpu.align().max(2));
        }
        f.params.iter().zip(args).for_each(|(t, v)| temps[t.0 as usize] = *v);
        let mut b = 0;
        loop {
            for ins in &f.blocks[b].ins {
                self.run(&f, &ins.op, &mut temps, &slots);
            }
            self.steps += 1;
            assert!(self.steps < 1_000_000, "goes on for too long\n{f}");
            let value = |m: &Self, v: Value| m.value(v, &temps);
            match &f.blocks[b].end {
                End::Jump(to) => b = *to,
                End::Branch { cond: c, yes, no } => {
                    let bytes = c.width.bytes();
                    let x = fold::wrap(value(self, c.a), bytes, c.signed);
                    let y = fold::wrap(value(self, c.b), bytes, c.signed);
                    b = if fold::binary(c.op, x, y) != 0 { *yes } else { *no };
                }
                End::Return(v) => {
                    self.free = free;
                    return v.map_or(0, |v| value(self, v.0));
                }
            }
        }
    }

    fn value(&self, v: Value, temps: &[i64]) -> i64 {
        match v {
            Value::Temp(t) => temps[t.0 as usize],
            Value::Const(n) => n,
            Value::Addr(s, n) => self.symbol(s) + n,
        }
    }

    fn place(&self, p: &Place, temps: &[i64], slots: &[u32]) -> u32 {
        let base = match p.base {
            Base::Symbol(s) => self.symbol(s),
            Base::Fixed => 0,
            Base::Pointer(t) => temps[t.0 as usize],
            Base::Slot(s) => slots[s] as i64,
        };
        let index = p.index.map_or(0, |(t, w)| fold::wrap(temps[t.0 as usize], w.bytes(), false));
        fold::wrap(base + index + p.offset, self.p.target.cpu.pointer_size(), false) as u32
    }

    fn note(&mut self, f: &Function, p: &Place, write: bool, address: u32, bytes: u32, value: i64) {
        if f.seen(p) {
            self.accesses.push(Access { write, address, bytes, value: value as u32, copy: false });
        }
    }

    fn run(&mut self, f: &Function, op: &Op, temps: &mut [i64], slots: &[u32]) {
        // what is above a value's width must not matter
        let junk = |v: i64, w: Width| fold::wrap(v, w.bytes(), false) | 0x7B7B_7B7B_7B7Bi64 << w.bits();
        match op {
            Op::Bin { op, width, signed, dst, a, b } => {
                let x = fold::wrap(self.value(*a, temps), width.bytes(), *signed);
                let y = fold::wrap(self.value(*b, temps), width.bytes(), *signed);
                let w = if op.compares() { Width::B1 } else { *width };
                temps[dst.0 as usize] = junk(fold::binary(*op, x, y) as i64, w);
            }
            Op::MulWide { signed, dst, a, b } => {
                let x = fold::wrap(self.value(*a, temps), 2, *signed);
                let y = fold::wrap(self.value(*b, temps), 2, *signed);
                temps[dst.0 as usize] = junk(x * y, Width::B4);
            }
            Op::Neg { width, dst, a } => temps[dst.0 as usize] = junk(-self.value(*a, temps), *width),
            Op::Not { width, dst, a } => temps[dst.0 as usize] = junk(!self.value(*a, temps), *width),
            Op::Widen { from, to, signed, dst, a } => {
                temps[dst.0 as usize] = junk(fold::wrap(self.value(*a, temps), from.bytes(), *signed), *to)
            }
            Op::Copy { width, dst, a } => temps[dst.0 as usize] = junk(self.value(*a, temps), *width),
            Op::AddressOf { dst, place } => temps[dst.0 as usize] = self.place(place, temps, slots) as i64,
            Op::Load { width, dst, from } => {
                let at = self.place(from, temps, slots);
                let v = self.read(at, width.bytes());
                self.note(f, from, false, at, width.bytes(), v);
                temps[dst.0 as usize] = junk(v, *width);
            }
            Op::Store { width, to, a } => {
                let at = self.place(to, temps, slots);
                let v = fold::wrap(self.value(*a, temps), width.bytes(), false);
                self.write(at, width.bytes(), v);
                self.note(f, to, true, at, width.bytes(), v);
            }
            Op::CopyMemory { to, from, len, .. } => {
                let (to_at, from_at) = (self.place(to, temps, slots), self.place(from, temps, slots));
                self.note(f, from, false, from_at, *len, 0);
                let bytes: Vec<i64> = (0..*len).map(|i| self.read(from_at + i, 1)).collect();
                bytes.iter().enumerate().for_each(|(i, b)| self.write(to_at + i as u32, 1, *b));
                self.note(f, to, true, to_at, *len, 0);
            }
            Op::Call { func, args, dst } => {
                let args: Vec<i64> = args.iter().map(|(v, w)| junk(self.value(*v, temps), *w)).collect();
                let r = self.call(*func, &args);
                if let Some(t) = dst {
                    temps[t.0 as usize] = r;
                }
            }
            Op::Asm { .. } | Op::Fresh { .. } => panic!("asm"),
        }
    }
}

fn masked(list: &[Access]) -> Vec<(bool, u32, u32, u32)> {
    let mask = |a: &Access| if a.bytes < 4 { a.value & ((1 << (8 * a.bytes)) - 1) } else { a.value };
    list.iter().map(|a| (a.write, a.address, a.bytes, mask(a))).collect()
}

/// Runs a program in three ways, which must agree on every variable and access. False if the 6502 can't
/// have it, or it goes on for too long.
fn compare(target: &str, source: &str) -> bool {
    let mut p = crate::check("t.ghoul", source, target, &[], &NoFs)
        .unwrap_or_else(|f| panic!("{source}\n{:?}", f.diagnostics.iter().map(|d| d.to_string()).collect::<Vec<_>>()));
    let expected = match eval::run(&p, 20_000) {
        Err(e) if e.ends_with("too long") => return false,
        r => r.unwrap_or_else(|e| panic!("{e}\n{source}")),
    };
    let main = p.main;
    p.funcs[main].body.pop();
    for optimised in [false, true] {
        let mut code: Vec<Function> = (0..p.funcs.len()).map(|i| lower::lower(&p, i)).collect();
        if optimised {
            code.iter_mut().for_each(|f| opt::optimise(f, &p));
        }
        let text: String = code.iter().map(|f| format!("{}:\n{f}", p.funcs[f.func].name)).collect();
        let (memory, data) = expected.start.clone();
        let mut m = Machine {
            p: &p,
            code,
            memory,
            vars: expected.addresses.clone(),
            data,
            free: if p.target.cpu.pointer_size() == 4 { 0x80_0000 } else { 0x9000 },
            accesses: Vec::new(),
            steps: 0,
        };
        m.call(main, &[]);
        for (i, v) in p.vars.iter().enumerate() {
            let bytes: Vec<u8> = (0..p.size(&v.ty)).map(|n| m.read(m.vars[i] + n, 1) as u8).collect();
            assert_eq!(bytes, expected.vars[i], "'{}', optimised: {optimised}\n{source}\n{text}", v.name);
        }
        let (a, b) = (masked(&m.accesses), masked(&expected.accesses));
        assert!(a == b, "accesses, optimised: {optimised}\n{source}\n{text}\n{a:x?}\n{b:x?}");
    }
    true
}

fn both(top: &str, body: &str) {
    let source = format!("{top}\nfn main() {{\n{body}\nwhile true {{ }} }}");
    assert!(compare("genesis", &source) && compare("nes", &source) && compare("snes", &source));
    crate::backend::m68k::tests::same(&source);
    crate::backend::mos6502::tests::same(&source);
    crate::backend::mips::tests::same(&source);
    crate::backend::w65816::tests::same(&source);
}

/// The optimised code of `f`.
fn text(target: &str, source: &str) -> String {
    let source = format!("{source}\nfn main() {{ while true {{ }} }}");
    let p = crate::check("t.ghoul", &source, target, &[], &NoFs).unwrap_or_else(|f| panic!("{:?}", f.diagnostics));
    let i = p.funcs.iter().position(|f| f.name == "f").unwrap();
    let mut f = lower::lower(&p, i);
    opt::optimise(&mut f, &p);
    f.to_string()
}

#[test]
fn operators_and_constants() {
    for ty in ["u8", "i8", "u16", "i16", "u32", "i32"] {
        let signed = ty.starts_with('i');
        let bits: u32 = ty[1..].parse().unwrap();
        let mut body = String::new();
        let mut n = 0;
        let numbers: Vec<i64> = if signed {
            vec![0, 1, -1, 2, 7, -8, 100, -128, 127, 1 << (bits - 2), -(1 << (bits - 1))]
        } else {
            vec![0, 1, 2, 3, 6, 8, 10, 100, 128, 255, (1 << bits) - 1]
        };
        for op in ["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "==", "!=", "<", "<=", ">", ">="] {
            for k in &numbers {
                if matches!(op, "/" | "%") && *k == 0 || matches!(op, "<<" | ">>") && !(0..bits as i64).contains(k) {
                    continue;
                }
                for v in ["x", "y", "z"] {
                    let r = if op.contains(['=', '<', '>']) && op.len() < 3 && !matches!(op, "<<" | ">>") {
                        format!("b = {v} {op} {k}\nif {v} {op} {k} {{ r += 1 }}\n")
                    } else {
                        format!("r = {v} {op} {k}\n")
                    };
                    body += &r;
                    n += 1;
                }
            }
        }
        assert!(n > 100);
        let (x, y) = if signed { ("-5", (1i64 << (bits - 1)) - 1) } else { ("5", (1i64 << bits) - 1) };
        let z = if signed { -(1i64 << (bits - 1)) } else { 0 };
        let top = format!(
            "let r: {ty}\nlet b: bool\nlet sx: {ty} = {x}\nlet sy: {ty} = {y}\nlet sz: {ty} = {z}\n\
             fn go(x: {ty}, y: {ty}, z: {ty}) {{\n{body}\n}}"
        );
        both(&top, "go(sx, sy, sz)");
    }
}

#[test]
fn control_flow() {
    let top = "let n: u16\nlet a: [u8; 5] = [3, 1, 4, 1, 5]\nlet w: i8\n\
               fn t() -> bool { n += 1\nreturn true }\nfn k(x: u8) -> bool { n += 16\nreturn x > 2 }";
    both(top, "for i in 0..5 { if a[i] == 1 { continue }\nn += a[i] as u16\nif a[i] == 4 { break } }");
    both(top, "for x in a { if k(*x) && t() || *x == 1 { *x += 1 } else { *x = 0 } }");
    both(top, "for i in 0..256 { n += 3 }\nfor i in 250..256 { n += i as u16 }\nfor i in 5..5 { n = 0 }");
    both(top, "let e = a[2]\nfor i in a[1]..e { e -= 1\nn += i as u16 }\nfor i in e..a[1] { n = 9 }\nfor i in 0..e { n += 7 }");
    both(
        top,
        "let i: u8 = 9\nwhile i != 0 { i -= 1\nlet j = i\nwhile true { j += 1\nif j > 6 { break } }\nn += j as u16 }",
    );
    both(top, "let b = a[0] > 2 && t()\nlet c = !b || k(a[1])\nif b != c { n += 100 }\nif !(b && c) { n += 200 }");
    both(top, "w = -3 as i8\nfor i in w..4 { n += i as u8 as u16 }\nfor i in w..127 { w = 5\nn += 1 }");
    both(
        "let n: u16\nfn f(x: u8) -> u8 { if x > 3 { return x }\nwhile true { x += 1\nif x == 7 { return 2 * x } } }",
        "n = f(5) as u16 * 100 + f(1) as u16",
    );
}

#[test]
fn memory() {
    let top =
        "struct P { x: i16, y: i16 }\nstruct B { p: P, k: u8, v: [u16; 3] }\nlet bs: [B; 4]\nlet n: u32\nlet q: B\n\
               const T: [[u8; 3]; 2] = [[1, 2, 3], [4, 5, 6]]\nlet i: u8 = 2\nlet ps: [*B; 2] = [&bs[1], &q]\n\
               fn set(b: *B, k: u8) { b->k = k\nb->p = P { y: k as i16, x: -1 }\nb->v[k & 1] += 7 }";
    both(top, "for b in bs { set(b, i)\ni += 1 }\nq = bs[i - 4]\nbs[0] = q\nbs[1].p = bs[2].p");
    both(top, "for r in 0..2 { for c in 0..3 { n = n * 10 + T[r][c] as u32\nbs[r].v[c] = n as u16 } }");
    both(top, "let l = bs[1]\nl.k = 4\nlet m: [P; 2] = [l.p, P { x: 1, y: 2 }]\nm = [m[1], m[0]]\nbs[2].p = m[0]\nbs[2].k = l.k");
    both(
        top,
        "let x: u16 = 5\nlet p = &x\n*p += 1\nx = x + *p\nn = x as u32\nset(ps[1], 9)\nps[0]->v[i] = 8\nps[0][1].k = 3",
    );
    both(top, "let p = &bs[1].v[0]\nfor j in 0..3 { p[j] = j as u16 }\nlet a = &p[1] as addr\nn = *(a as *u16) as u32");
    both("let r: u16\nfn f(x: u16, y: u8) -> u16 { let p = &x\n*p += y as u16\nreturn x }", "r = f(300, 9)");
    both("let r: [u8; 6]\nlet k: u8", "for i in 0..3 { let p = &i\nr[i * 2 + 1] = *p\nk = i }\nr[k] = 5");
}

#[test]
fn short_code() {
    let genesis = |s: &str| text("genesis", s);
    // a field of an element, and a product of a power of two
    assert_eq!(
        genesis("struct B { x: i16, y: i16 }\nlet bs: [B; 8]\nfn f(i: u8) { bs[i].y = 3 }"),
        "b0:\n  t1 = t0 u8 to u16\n  t2 = t1 << 2 u16\n  [var0+t2+2] = 3 u16\n  return\n"
    );
    // a wait for an interrupt reads the variable each time, and nothing else
    assert_eq!(
        genesis("let n: u16\nfn f() { let now = n\nwhile n == now { } }"),
        "b0:\n  t0 = [var0] u16\n  jump b1\nb1:\n  t1 = [var0] u16\n  if t1 == t0 u16 b1 else b2\nb2:\n  return\n"
    );
    // a loop that doesn't look at its counter
    assert_eq!(
        genesis("fn f() { for i in 0..40 { *VDP_DATA = 0 } }"),
        "b0:\n  t0 = 40 u8\n  jump b1\nb1:\n  [$C00000] = 0 u16\n  t0 = t0 - 1 u8\n  if t0 != 0 u8 b1 else b2\nb2:\n  return\n"
    );
    // a value nobody looks at is still read from a register
    assert_eq!(genesis("fn f() { let s = *VDP_CTRL }"), "b0:\n  t0 = [$C00004] u16\n  return\n");
    // 16 by 16 bits
    assert_eq!(
        genesis("fn f(a: i16, b: i16) -> i32 { return a as i32 * b as i32 }"),
        "b0:\n  t4 = t0 * t1 wide i16\n  return t4\n"
    );
    // dividing by a power of two
    assert_eq!(
        genesis("fn f(a: u16) -> u16 { return a / 8 + a % 8 }"),
        "b0:\n  t1 = t0 >> 3 u16\n  t2 = t0 & 7 u16\n  t3 = t1 + t2 u16\n  return t3\n"
    );
}

#[path = "../tests/common/random.rs"]
pub mod random;

#[test]
fn random_programs() {
    let mut run = 0;
    for seed in 0..400 {
        let source = random::program(seed);
        for target in ["genesis", "nes", "snes"] {
            run += compare(target, &source) as u32;
        }
    }
    assert!(run > 900, "{run}");
}

/// Takes lines and blocks out of a program for as long as it is still `wrong`.
pub fn shrink(source: &str, wrong: &dyn Fn(&str) -> bool) -> String {
    let mut lines: Vec<String> = source.lines().map(str::to_string).collect();
    loop {
        let before = lines.len();
        let mut i = 0;
        while i < lines.len() {
            let depth = |l: &str| l.matches('{').count() as i32 - l.matches('}').count() as i32;
            let mut open = 0;
            let block = lines[i..].iter().position(|l| {
                open += depth(l);
                open <= 0
            });
            let end = i + block.unwrap_or(0) + 1;
            // the block, or just what is around it
            let whole: Vec<String> = [&lines[..i], &lines[end..]].concat();
            let inside: Vec<String> = [&lines[..i], &lines[(i + 1).min(end - 1)..end - 1], &lines[end..]].concat();
            let better = [whole, inside].into_iter().find(|l| l.len() < lines.len() && wrong(&l.join("\n")));
            match better {
                Some(b) => lines = b,
                None => i += 1,
            }
        }
        if lines.len() == before {
            return lines.join("\n");
        }
    }
}
