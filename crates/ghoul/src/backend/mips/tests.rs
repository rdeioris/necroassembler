//! Compiled programs, run on the PlayStation's CPU and memory, against `eval`.

use crate::eval::{self, Access};
use crate::ir_tests::random;
use necro_vm::psx::bus::System;
use necro_vm::psx::cpu::cop0::Exc;
use necro_vm::psx::cpu::{Cpu, MEM};
use necro_vm::psx::exe::parse_exe;
use necro_vm::Trace;
use necroassembler::source::NoFs;

struct Built {
    asm: String,
    exe: Vec<u8>,
    symbols: Vec<(String, i64)>,
}

impl Built {
    fn symbol(&self, name: &str) -> u32 {
        // a name that the assembler has for something else gets a `_`
        let of = |name: &str| self.symbols.iter().find(|s| s.0 == name);
        let s = of(name).or_else(|| of(&format!("{name}_")));
        s.unwrap_or_else(|| panic!("no '{name}' in\n{}", self.asm)).1 as u32
    }
}

fn numbered(s: &str) -> String {
    s.lines().enumerate().map(|(i, l)| format!("{:4} {l}\n", i + 1)).collect()
}

fn build(source: &str) -> Built {
    let c = crate::compile("t.ghoul", source, "psx", &[], &NoFs)
        .unwrap_or_else(|f| panic!("{source}\n{:?}", f.diagnostics.iter().map(|d| d.to_string()).collect::<Vec<_>>()));
    let o = necroassembler::assemble_str(&c.asm, "psx", &NoFs)
        .unwrap_or_else(|f| panic!("{}\n{}", numbered(&c.asm), f.render()));
    assert!(o.warnings.is_empty(), "{}\n{:?}", numbered(&c.asm), o.warnings);
    Built { asm: c.asm, exe: o.bytes, symbols: o.symbols }
}

struct Machine {
    cpu: Cpu,
    sys: System,
    trace: Trace,
    main: u32,
    /// Accesses of `main` and what it calls to these addresses: write, address, bytes, value.
    logged: std::ops::Range<u32>,
    log: Vec<(bool, u32, u32, u32)>,
}

impl Machine {
    fn new(built: &Built) -> Machine {
        let exe = parse_exe(&built.exe).unwrap();
        let (mut cpu, mut sys) = (Cpu::new(), System::new(Vec::new()));
        // memory is not clear when a program starts, and nor are the registers
        let len = sys.ram.len();
        sys.ram.write_slice(0, &vec![0xA5; len]);
        cpu.regs[1..].fill(0xA5A5_A5A5);
        sys.ram.write_slice((exe.load & 0x1F_FFFF) as usize, &exe.text);
        sys.cache_ctrl = 0x0001_E988;
        (cpu.regs[28], cpu.regs[29]) = (exe.gp, exe.sp);
        cpu.cop0.sr = 0;
        cpu.redirect(exe.pc);
        let main = built.symbol("main");
        Machine { cpu, sys, trace: Trace::default(), main, logged: 0..0, log: Vec::new() }
    }

    fn word(&self, at: u32) -> u32 {
        self.sys.ram.read32((at & 0x1F_FFFF) as usize)
    }

    fn bytes(&self, at: u32, len: u32) -> &[u8] {
        &self.sys.ram.bytes()[(at & 0x1F_FFFF) as usize..][..len as usize]
    }

    /// One cycle; gives the address of an instruction that is done.
    fn tick(&mut self) -> Result<Option<u32>, String> {
        self.sys.cycle += 1;
        if self.sys.cycle > 30_000_000 {
            return Err("goes on for too long".into());
        }
        self.cpu.tick(&mut self.sys, &mut self.trace);
        if let Some(e) = self.cpu.exception.filter(|e| e.0 != Exc::Int) {
            return Err(format!("exception {e:x?} at {:x}", self.cpu.cop0.epc));
        }
        if let Some(at) = self.sys.happened.unmapped {
            return Err(format!("an access of {at:x}"));
        }
        if let (Some((write, at)), Some(slot)) = (self.cpu.mem_access, self.cpu.stages[MEM]) {
            if self.logged.contains(&at) && slot.pc >= self.main {
                let op = slot.mem.unwrap();
                let bytes = match format!("{:?}", op.kind).as_str() {
                    "Lb" | "Lbu" | "Sb" => 1,
                    "Lh" | "Lhu" | "Sh" => 2,
                    _ => 4,
                };
                let value = if write { op.value } else { self.word(at & !3) >> (8 * (at & 3)) };
                let value = if bytes == 4 { value } else { value & ((1 << (8 * bytes)) - 1) };
                self.log.push((write, at, bytes, value));
            }
        }
        Ok(self.cpu.retired)
    }

    fn step(&mut self) -> Result<u32, String> {
        loop {
            if let Some(at) = self.tick()? {
                return Ok(at);
            }
        }
    }

    /// True for a loop of one instruction.
    fn is_last(&self, at: u32) -> bool {
        self.word(at) == 0x0800_0000 | at >> 2 & 0x3FF_FFFF
    }

    /// Runs to the last loop.
    fn finish(&mut self) -> Result<(), String> {
        loop {
            let at = self.step()?;
            if self.is_last(at) {
                // what was written last may still be on its way
                (0..40).try_for_each(|_| self.tick().map(|_| ()))?;
                return Ok(());
            }
        }
    }
}

/// Checks the accesses the CPU made against those of the program. A copy can read and write in any order.
fn same_accesses(
    log: &[(bool, u32, u32, u32)],
    expected: &[Access],
    range: std::ops::Range<u32>,
) -> Result<(), String> {
    let mut log = log.iter().copied();
    let seen = |a: &Access| range.contains(&a.address);
    let mut i = 0;
    while i < expected.len() {
        let a = expected[i];
        i += 1;
        if !a.copy {
            if seen(&a) {
                let mask = if a.bytes == 4 { !0 } else { (1 << (8 * a.bytes)) - 1 };
                let want = (a.write, a.address, a.bytes, a.value & mask);
                match log.next() {
                    Some(got) if got == want => {}
                    got => return Err(format!("{got:x?} instead of {want:x?}")),
                }
            }
            continue;
        }
        let mut want: Vec<(bool, u32)> = (0..a.bytes).filter(|_| seen(&a)).map(|n| (a.write, a.address + n)).collect();
        if let Some(b) = expected.get(i).filter(|b| b.copy && b.write && !a.write && b.bytes == a.bytes) {
            want.extend((0..b.bytes).filter(|_| seen(b)).map(|n| (true, b.address + n)));
            i += 1;
        }
        while !want.is_empty() {
            let Some(got) = log.next() else { return Err(format!("{a:x?} is missing")) };
            for n in 0..got.2 {
                let Some(at) = want.iter().position(|w| *w == (got.0, got.1 + n)) else {
                    return Err(format!("{got:x?} instead of {a:x?}"));
                };
                want.swap_remove(at);
            }
        }
    }
    log.next().map_or(Ok(()), |l| Err(format!("{l:x?} is one too many")))
}

/// What running a program both ways gives.
#[derive(Debug, PartialEq)]
enum Outcome {
    Same,
    /// `eval` can't say: it goes on for too long, or isn't valid.
    Unknown(String),
    Different(String),
}

fn compare(source: &str) -> Outcome {
    let p = match crate::check("t.ghoul", source, "psx", &[], &NoFs) {
        Ok(p) => p,
        Err(f) => return Outcome::Unknown(f.diagnostics[0].to_string()),
    };
    let built = build(source);
    let places: Vec<u32> = p.vars.iter().map(|v| built.symbol(&v.name)).collect();
    let expected = match eval::run_with(&p, 20_000, Some(&places)) {
        Err(e) => return Outcome::Unknown(e),
        Ok(r) => r,
    };
    let different = |why: String| Outcome::Different(format!("{why}\n{source}\n{}", built.asm));
    let mut m = Machine::new(&built);
    let ends = p.vars.iter().zip(&places).map(|(v, at)| at + p.size(&v.ty));
    m.logged = built.symbol("variables")..ends.max().unwrap_or(0);
    if let Err(e) = m.finish() {
        return different(e);
    }
    for (i, v) in p.vars.iter().enumerate() {
        let bytes = m.bytes(places[i], p.size(&v.ty));
        if bytes != &expected.vars[i][..] {
            return different(format!("'{}' is {bytes:x?}, not {:x?}", v.name, expected.vars[i]));
        }
    }
    if let Err(e) = same_accesses(&m.log, &expected.accesses, m.logged.clone()) {
        return different(e);
    }
    Outcome::Same
}

/// Takes lines and blocks out of a program for as long as it still goes wrong.
fn shrink(source: &str) -> String {
    let wrong = |s: &str| matches!(std::panic::catch_unwind(|| compare(s)), Err(_) | Ok(Outcome::Different(_)));
    crate::ir_tests::shrink(source, &wrong)
}

pub fn same(source: &str) {
    match compare(source) {
        Outcome::Same => {}
        Outcome::Unknown(why) => panic!("{why}\n{source}"),
        Outcome::Different(why) => panic!("{why}"),
    }
}

fn random_programs(seeds: std::ops::Range<u64>) {
    let len = seeds.end - seeds.start;
    let mut run = 0;
    for seed in seeds {
        let source = random::program(seed);
        match std::panic::catch_unwind(|| compare(&source)) {
            Ok(Outcome::Same) => run += 1,
            Ok(Outcome::Unknown(why)) if why.ends_with("too long") => {}
            Ok(Outcome::Unknown(why)) => panic!("seed {seed}: {why}\n{source}"),
            _ => match compare(&shrink(&source)) {
                Outcome::Different(why) => panic!("seed {seed}: {why}"),
                _ => unreachable!("it goes wrong each time"),
            },
        }
    }
    assert!(run > len * 3 / 4, "only {run} of {len} programs ended");
}

#[test]
fn some_random_programs() {
    random_programs(0..300);
}

/// `GHOUL_SEEDS=1000..2000 cargo test --release -p ghoul many_random -- --ignored`
#[test]
#[ignore]
fn many_random_programs() {
    let seeds = std::env::var("GHOUL_SEEDS").unwrap_or("0..100000".into());
    let (from, to) = seeds.split_once("..").expect("two numbers");
    let (from, to): (u64, u64) = (from.parse().unwrap(), to.parse().unwrap());
    std::thread::scope(|s| {
        let step = (to - from).div_ceil(6);
        for part in (from..to).step_by(step as usize) {
            s.spawn(move || random_programs(part..to.min(part + step)));
        }
    });
}

/// Runs a program to its last loop, and gives the value of a variable, or of the first bytes of one.
fn values(source: &str) -> impl Fn(&str, u32) -> i64 {
    let built = build(source);
    let mut m = Machine::new(&built);
    m.finish().unwrap_or_else(|e| panic!("{e}\n{}", built.asm));
    move |name, bytes| m.bytes(built.symbol(name), bytes).iter().rev().fold(0, |v, b| v << 8 | *b as i64)
}

fn errors(source: &str) -> Vec<String> {
    match crate::compile("t.ghoul", source, "psx", &[], &NoFs) {
        Ok(c) => panic!("no error in\n{}", c.asm),
        Err(f) => f.diagnostics.iter().map(|d| format!("{}:{} {}", d.span.line, d.span.col, d.message)).collect(),
    }
}

/// The instructions of `f`, one a line.
fn code(source: &str) -> String {
    // it needs a caller to be compiled
    let asm = build(&format!(
        "{source}\nlet zz: u8\nfn main() {{ if zz != 0 {{ asm {{ jal f\nnop }} }}\nwhile true {{ }} }}"
    ))
    .asm;
    let lines = asm.lines().skip_while(|l| *l != "f:").skip(1);
    let lines =
        lines.take_while(|l| l.starts_with([' ', '.', '#'])).filter(|l| !l.starts_with('#') && !l.contains(".srcline"));
    let words = lines.map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
    words.collect::<Vec<_>>().join("\n")
}

const END: &str = "while true { } }";

#[test]
fn asm_blocks() {
    let v = values(&format!(
        "const STEP: u16 = 1000\nlet r: u16\nlet q: u32\nlet n: u8\nfn one() -> u16 {{ return 1 }}\n\
         fn main() {{ let a: u16 = 5\nlet k: u16\nlet i: u32 = 70000\n\
         asm {{\naddiu $t0,a,STEP # a STEP\nmove k,$t0\nli $v0,-1\nli $a0,-1; li $t9,-1\n.a: addiu a,a,-1\nbne a,$zero,.a\nnop\n}}\n\
         r = k + a + one()\n\
         asm {{\n.a: addiu i,i,1\nlbu $t0,n\nnop\naddiu $t0,$t0,1\nsb $t0,n\nandi $t0,$t0,8\nbeq $t0,$zero,.a\nnop\n}}\nq = i\n{END}"
    ));
    assert_eq!((v("r", 2), v("q", 4), v("n", 1)), (1006, 70008, 8));
}

/// What is around a block waits for its last instruction, and the block for what came before.
#[test]
fn asm_edges() {
    let v = values(&format!(
        "let r: u32 = 7\nlet s: u32\nlet t: u32\nfn main() {{ let a: u32 = 3\nlet k: u32\nasm {{ lw k,r }}\ns = k + a\n\
         let c = r\nasm {{ addiu c,c,1 }}\nt = c\nasm {{\nli $t0,6\nmult $t0,c\nmflo k }}\nt += k * c\n{END}"
    ));
    assert_eq!((v("s", 4), v("t", 4)), (10, 8 + 48 * 8));
}

/// A block gets its locals filling their registers, and may leave anything above their width.
#[test]
fn asm_widths() {
    let v = values(&format!(
        "let r: [i32; 4]\nlet q: [u32; 4]\n\
         fn main() {{ let a: i8 = 100\nlet k: u8 = 200\na += 100\nk += 100\nlet x: i32\nlet y: u32\n\
         asm {{\nmove x,a\nmove y,k\naddiu a,a,1000\naddiu k,k,1000\n}}\n\
         r[0] = x\nq[0] = y\nr[1] = a as i32\nq[1] = k as u32\nif a < 0 {{ r[2] = 1 }}\nif k == 20 {{ q[2] = 1 }}\n{END}"
    ));
    assert_eq!((v("r", 4) as i32, v("q", 4)), (-56, 44));
    assert_eq!(v("q", 8) >> 32, (44 + 1000) & 0xFF);
    let (r1, a) = (v("r", 8) >> 32, (-56i32 + 1000) as i8 as i32);
    assert_eq!(r1 as i32, a);
}

#[test]
fn asm_locals_survive_calls_and_loops() {
    let v = values(&format!(
        "let r: u32\nfn f(x: u16, y: u16) -> u16 {{ asm {{\naddu x,x,y\nli $v0,0\nli $a1,0\n}}\nreturn x }}\n\
         fn main() {{ let t: u32 = 0\nfor i in 0..10 {{ let k = i as u16\nasm {{ addiu k,k,1 }}\n\
         t += f(k, 100) as u32\nasm {{ addiu t,t,1 }} }}\nr = t\n{END}"
    ));
    assert_eq!(v("r", 4), 55 + 1000 + 10);
}

#[test]
fn an_asm_local_may_be_set_there_first() {
    let v =
        values(&format!("let r: u16\nfn main() {{ for i in 0..3 {{ let s: u16\nasm {{ li s,7 }}\nr += s }}\n{END}"));
    assert_eq!(v("r", 2), 21);
}

#[test]
fn pinned_registers() {
    let v = values(&format!(
        "let r: u32\nlet s: u16\n\
         fn mix(a: u16 in s3, p: *u16 in t2, c: u16) -> u32 in s5 {{ *p += 1\nreturn a as u32 * 10 + c as u32 }}\n\
         fn main() {{ let k: u16 in s4 = 3\ns = 8\nr = mix(k + 1, &s, 2)\n\
         asm {{\naddiu $sp,$sp,-8\nsw $s3,0($sp)\nsw $s5,4($sp)\nli $s3,9\nla $t2,s\nli $a0,5\njal mix\nnop\nmove $t0,$s5\n\
         lw $s3,0($sp)\nlw $s5,4($sp)\naddiu $sp,$sp,8\nlw $t1,r\nnop\naddu $t1,$t1,$t0\nsw $t1,r\n}}\n\
         r += k as u32\n{END}"
    ));
    assert_eq!((v("r", 4), v("s", 2)), (42 + 95 + 3, 10));
}

#[test]
fn arguments_swap_places() {
    let top = "let r: u32\nlet w: [u16; 3] = [1, 2, 3]\n\
               fn sub(a: u16, b: u16) -> u16 { return a - b }\n\
               fn swap(a: u16, b: u16) -> u16 { return sub(b, a) }\n\
               fn six(a: u8, b: u32, c: i8, d: u16, e: u32, f: bool) -> u32 {\n\
               if f { return six(c as u8, e, a as i8, d + 1, b, false) }\n\
               return a as u32 + b * 3 + c as u32 * 5 + d as u32 * 7 + e * 11 }\n\
               fn four(p: *u16, q: *u16, s: *u16, t: *u16) -> u16 { *p += *s\nreturn *p * 100 + *q * 10 + *t }\n\
               fn turn(p: *u16, q: *u16) -> u16 { return four(q, p, p, q) }\n\
               fn held(a: u16 in a1, b: u16 in a0) -> u16 { let c: u16 in s2 = a + b\nreturn sub(b, a) * c }\n\
               fn at(i: u16) -> *u16 { return &w[i] }";
    let run = |body: &str| same(&format!("{top}\nfn main() {{ {body}\n{END}"));
    run("r = swap(3, 10) as u32");
    run("r = held(3, 10) as u32");
    run("r = six(1, 100000, -3, 40, 5, true)");
    run("r = turn(&w[0], &w[2]) as u32");
    run("*at(1) = sub(*at(2), *at(0)) + swap(sub(9, 1), sub(7, 2))\nr = w[1] as u32");
}

#[test]
fn deep_calls() {
    same(&format!(
        "let r: u32\nfn fib(n: u8) -> u32 {{ if n < 2 {{ return n as u32 }}\nreturn fib(n - 1) + fib(n - 2) }}\n\
         fn main() {{ r = fib(12)\n{END}"
    ));
}

#[test]
fn more_values_than_registers() {
    let names: Vec<String> = (0..40).map(|i| format!("v{i}")).collect();
    let lets: String = names.iter().enumerate().map(|(i, n)| format!("let {n} = s * {} + {i}\n", i + 1)).collect();
    let turn: String =
        names.iter().zip(names.iter().skip(1)).map(|(a, b)| format!("{a} ^= {b} + i as u32\n")).collect();
    let sum = names.join(" + ");
    let source = format!(
        "let r: u32\nfn f(s: u32) -> u32 {{\n{lets}\nfor i in 0..5 {{\n{turn}\n}}\nreturn {sum} }}\nfn main() {{ r = f(3)\n{END}"
    );
    same(&source);
    let pointers: String = (0..30).map(|i| format!("let p{i} = &w[{i}]\n")).collect();
    let used: String = (0..30).map(|i| format!("*p{i} += *p{} + n\n", (i + 3) % 30)).collect();
    same(&format!(
        "let w: [u16; 30]\nfn f(n: u16) {{\n{pointers}for i in 0..4 {{\n{used}\n}} }}\nfn main() {{ f(2)\n{END}"
    ));
}

#[test]
fn copies() {
    for (ty, n) in [("u8", 7), ("u8", 300), ("u16", 9), ("u16", 1000), ("u32", 1), ("u32", 5000)] {
        same(&format!(
            "let a: [{ty}; {n}]\nlet b: [{ty}; {n}]\nfn main() {{ for i in 0..{n} {{ a[i] = i as {ty} + 1 }}\nb = a\n{END}"
        ));
    }
    same(&format!(
        "struct T {{ a: u8, w: [u16; 40] }}\nlet a: [T; 3]\nlet k: u8 = 1\nfn main() {{ a[k].w[39] = 5\na[k].a = 3\n\
         let l = a[k]\nl.w[0] = 4\na[k + 1] = l\na[k - 1] = a[k + 1]\n{END}"
    ));
}

/// Most of these are out of `$gp`'s reach.
#[test]
fn large_variables() {
    same(&format!(
        "let a: [u8; 50000]\nlet b: [u16; 40000]\nlet r: u8\nlet c: [u32; 20000]\n\
         fn f(p: *u8, i: u16) -> u8 {{ p[i] = 7\na[i + 1] = 9\nreturn p[i] + a[i + 1] }}\n\
         fn main() {{ r = f(&a[0], 40000)\nr += a[40000]\nb[39999] = 3\nb[r] = 4\nb[r] += b[39999]\n\
         c[0] = 1\nc[19999] = 2\nc[r] = c[0] + c[19999]\nr += (b[r] + c[r] as u16) as u8\nlet p = &c[17000]\nr += p[2999] as u8\n{END}"
    ));
}

/// A `for` loop may end one past what its variable holds.
#[test]
fn counters() {
    same(&format!(
        "let r: u32\nlet v: [u8; 256]\nlet w: [i32; 4]\nfn main() {{ for i in 0..256 {{ v[i] = i as u8 }}\n\
         for i in 0..256 {{ r += v[i] as u32 }}\nfor i in 0..0x100 {{ r += 1 }}\n\
         for i in -128 as i8..127 {{ w[0] += i as i32\nif i == -1 {{ w[1] += 1 }}\nif i < 3 {{ w[2] += 1 }} }}\n\
         for i in 5..r {{ if i > 20 {{ break }}\nw[3] += 1 }}\n{END}"
    ));
}

#[test]
fn starting_values() {
    let source = format!(
        "struct T {{ a: u8, w: [u16; 2], p: *u16 }}\nconst C: [u16; 3] = [7, 8, 9]\nlet pad: u8 = 1\n\
         let few: [u16; 40] = [0, 5, {}]\nlet many: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]\n\
         let t: T = T {{ a: 1, w: [2, 3], p: &few[1] }}\nlet h: [u8; 4] @ $1F800001 = [1, 2, 3, 4]\nlet z: [u8; 9] @ $80180001\n\
         let r: u16\nlet s: u8\nfn main() {{ r = *t.p + C[2]\ns = h[2]\n{END}",
        vec!["0"; 38].join(", ")
    );
    let v = values(&source);
    assert_eq!((v("pad", 2), v("few", 6), v("r", 2), v("s", 1)), (1, 5 << 16, 14, 3));
    assert_eq!((v("many", 8), v("t", 6)), (0x0807_0605_0403_0201, 0x0003_0002_0001));
    assert_eq!(v("z", 8), 0);
}

#[test]
fn register_errors() {
    let e = |s: &str| errors(&format!("{s}\nfn main() {{ f()\n{END}"));
    assert_eq!(
        e("let r: u16\nfn f() { let a: u16 in s3 = r\nlet b: u16 in s3 = r\nr = a + b }"),
        ["3:1 'b' (declared at t.ghoul:3) and 'a' (declared at t.ghoul:2) are both in $s3, and needed at the same time here"]
    );
    assert_eq!(
        e("let r: u16\nfn g() { }\nfn f() { let a: u16 in t0 = r\ng()\nr = a }"),
        ["4:1 this needs $t0, which holds 'a' (declared at t.ghoul:3)"]
    );
    let lets: String = (0..10).map(|i| format!("let v{i}: u16 = {i}\n")).collect();
    let uses: String = (0..10).map(|i| format!("addiu v{i},v{i},1\n")).collect();
    let all: Vec<String> = (0..10).map(|i| format!("'v{i}'")).collect();
    assert_eq!(
        e(&format!("fn f() {{\n{lets}asm {{\n{uses}}} }}")),
        [format!("2:5 there are not enough registers for what must be in one here: {}", all.join(", "))]
    );
    assert_eq!(
        e("fn f() { let a: [u8; 33000]\na[zz()] = 1 }\nfn zz() -> u16 { return 5 }"),
        ["1:4 the locals of 'f' take 33000 bytes of stack, and 32000 is the most"]
    );
}

#[test]
fn region_errors() {
    assert_eq!(
        errors(&format!(
            "let a: [u8; 1500000]\nlet b: [u16; 300000]\nlet c: u8\nfn main() {{ c = a[0] + b[0] as u8\n{END}"
        )),
        ["1:5 the variables and constant data take 2100004 bytes, 72500 more than there are for them on psx: \
          the largest are 'a' with 1500000, 'b' with 600000, 'c' with 1"]
    );
    let assembled = |source: &str| {
        let c = crate::compile("t.ghoul", source, "psx", &[], &NoFs).ok().unwrap();
        necroassembler::assemble_str(&c.asm, "psx", &NoFs).map_or_else(|f| f.render(), |_| String::new())
    };
    let near = assembled(&format!("let a: [u8; 2027500]\nfn main() {{ a[0] = 1\n{END}"));
    assert!(near.contains("the program and its variables leave less than 4 KB for the stack"), "{near}");
    let over = assembled(&format!("let a: [u8; 2000]\nlet b: u8 @ $80010400\nfn main() {{ b = a[1]\n{END}"));
    assert!(over.contains("'b' is where the program and its variables are"), "{over}");
    assert_eq!(assembled(&format!("let a: [u8; 2000]\nlet b: u8 @ $80011000\nfn main() {{ b = a[1]\n{END}")), "");
}

const HANDLER: &str = "let ticks: u16\nlet mixed: [u32; 4]\nlet r: u32\nlet w: [u16; 8]\nlet gte: [u32; 3]\n\
    fn stir(a: u32, b: u32, p: *u32, q: *u32) -> u32 { *p += b\n*q ^= a\nreturn a * b / 7 }\n\
    interrupt tick @ $80000080 { *I_STAT = 0\nticks += 1\n\
    let a = mixed[0]\nlet b = mixed[1]\nlet c = mixed[2]\nlet d = mixed[3]\nlet e = a ^ b\nlet f = c + d\nlet g = e * 3\nlet h = f - g\n\
    let i: *u32 in s0 = &mixed[0]\nlet j: *u32 in s1 = &mixed[1]\nlet k: *u32 in fp = &mixed[2]\n\
    mixed[0] = stir(a, b, &mixed[1], &mixed[2]) + c + d + e + f + g + h\n\
    *i += 1\n*j += 2\n*k += 3\n\
    asm {\nli $at,-1; li $v0,-1; li $v1,-1; li $a0,-1; li $a1,-1; li $a2,-1; li $a3,-1\nli $t0,-1; li $t1,-1; li $t2,-1; li $t3,-1\n\
    li $t4,-1; li $t5,-1; li $t6,-1; li $t7,-1; li $t8,-1; li $t9,-1; li $ra,-1\n} }\n\
    fn work(n: u16, p: *u16) -> u32 { let t: u32 = n as u32\nfor i in 0..8 { p[i] += n * i as u16\nt = t * 5 + p[i] as u32 / 3\n\
    if t % 1000 > 500 { t -= p[i] as u32 } }\nreturn t }\n\
    fn main() { asm {\nli $t0,0x40000401\nmtc0 $t0,$12\nnop\nnop\n}\nr = work(77, &w[0])\nr += work(3, &w[0])\n\
    asm {\nli $t0,0x00030002; mtc2 $t0,$9; mtc2 $t0,$10; mtc2 $t0,$11; ctc2 $t0,$0; ctc2 $t0,$2; ctc2 $t0,$4\n\
    nop\nsqr 0\nsqr 0\nmfc2 $t0,$25\nsqr 0\nlw $t1,gte\nmfc2 $t2,$26\naddu $t1,$t1,$t0\nsw $t1,gte\nsw $t2,gte+4\n\
    gpf 0\nbeq $t0,$zero,.a\ngpl 0\n.a: gpl 0\nmfc2 $t0,$25\nnop\nsw $t0,gte+8\n}\n\
    while true { } }";

/// An interrupt at any cycle changes nothing but what the handler changes, GTE commands included.
#[test]
fn interrupts_anywhere() {
    let built = build(HANDLER);
    let handler = built.symbol("tick");
    let run = |at: Option<u64>| {
        let mut m = Machine::new(&built);
        m.sys.ram.write32(0x80, 0x0800_0000 | handler >> 2 & 0x3FF_FFFF);
        m.sys.ram.write32(0x84, 0);
        m.sys.irq.mask = 1;
        let (mut n, mut on) = (0, false);
        loop {
            let pc = m.tick().unwrap_or_else(|e| panic!("{e} {at:?}\n{}", built.asm));
            on |= pc == Some(built.symbol("main"));
            n += on as u64;
            if Some(n) == at {
                m.sys.irq.stat = 1;
            }
            if on && pc.is_some_and(|pc| m.is_last(pc)) && m.sys.irq.stat == 0 {
                break;
            }
        }
        (0..40).for_each(|_| {
            m.tick().unwrap();
        });
        let get = |name: &str, len: u32| m.bytes(built.symbol(name), len).to_vec();
        (n, get("ticks", 1)[0], [get("r", 4), get("w", 16), get("gte", 12)].concat())
    };
    let (len, _, expected) = run(None);
    assert!(expected[20..].iter().any(|b| *b != 0), "the GTE gave nothing");
    let mut taken = 0;
    for at in 1..len {
        let (_, ticks, results) = run(Some(at));
        taken += ticks as u64;
        assert!(results == expected, "after cycle {at}: {results:x?} {expected:x?}\n{}", built.asm);
    }
    assert_eq!(taken, len - 1);
}

#[test]
fn chosen_instructions() {
    let t = |source: &str, expected: &str| assert_eq!(code(source), expected, "{source}");
    t("let n: u16\nfn f() { n += 1 }", "lhu $t0, n-gp($gp)\nnop\naddiu $t0, $t0, 1\njr $ra\nsh $t0, n-gp($gp)");
    t(
        "struct B { x: i16, y: i16 }\nlet bs: [B; 8]\nfn f(i: u8) { bs[i].y = 3 }",
        "sll $t0, $a0, 2\nli $t1, 3\naddu $t0, $gp, $t0\njr $ra\nsh $t1, bs+2-gp($t0)",
    );
    t(
        "fn f(p: *u16) -> u32 { let s: u32 = 0\nfor i in 0..100 { s += p[i] as u32 }\nreturn s }",
        "li $t2, 100\nli $v0, 0\nli $t0, 0\n.L1:\nsll $t1, $t0, 1\naddu $t1, $a0, $t1\nlhu $t1, 0($t1)\n\
         addiu $t0, $t0, 1\nbne $t0, $t2, .L1\naddu $v0, $v0, $t1\njr $ra\nnop",
    );
    t(
        "fn f() { while *GPUSTAT & 8 == 0 { } }",
        "lui $t1, 0x1F80\n.L1:\nlw $t0, %lo(GPUSTAT)($t1)\nnop\nandi $t0, $t0, 8\nbeq $t0, $zero, .L1\nnop\njr $ra\nnop",
    );
    t("fn f(a: i16, b: i16) -> i32 { return a as i32 * b as i32 }", "mult $a0, $a1\nmflo $v0\njr $ra\nnop");
    t("fn f(a: u8, b: u8) -> bool { return a < b }", "jr $ra\nsltu $v0, $a0, $a1");
    t(
        "fn f(a: i32) -> i32 { if a < 0 { return -a }\nreturn a }",
        "bgez $a0, .L1\nnop\njr $ra\nsubu $v0, $zero, $a0\n.L1:\njr $ra\nmove $v0, $a0",
    );
    t(
        "let t: u16\nfn f() { let now = t\nwhile t == now { } }",
        "lhu $t1, t-gp($gp)\n.L1:\nlhu $t0, t-gp($gp)\nnop\nbeq $t0, $t1, .L1\nnop\njr $ra\nnop",
    );
}

/// The bytes of `f`, and the instructions it runs.
fn cost(source: &str, call: &str) -> (u32, u64) {
    let built = build(&format!(
        "{source}\nfn after() {{ }}\nfn main() {{ {call}\nasm {{ jal after\nnop }}\nwhile true {{ }} }}"
    ));
    let from = built.symbol("f");
    let mut m = Machine::new(&built);
    let mut ran = 0;
    loop {
        let at = m.step().unwrap();
        ran += (from..built.symbol("after")).contains(&at) as u64;
        if m.is_last(at) {
            return (built.symbol("after") - from, ran);
        }
    }
}

/// A change here should be for the better, or worth it.
#[test]
fn bytes_and_instructions() {
    let update = "struct B { x: i16, y: i16, dx: i16, dy: i16 }\nlet a: B\n\
                  fn f(b: *B) { b->x += b->dx\nb->y += b->dy\nif b->x >= 312 { b->dx = -b->dx } }";
    let sum = "let a: [u16; 100]\nlet r: u16\nfn f() -> u16 { let s: u16 = 0\nfor x in a { s += *x }\nreturn s }";
    let multiply = "let r: u16\nfn f(a: u16, b: u16) -> u16 { return a * b + 3 }";
    let wait = "let r: u32\nfn f(n: u32) -> u32 { let s: u32 = 0\nfor i in 0..n { s += i * i / 3 }\nreturn s }";
    let costs = [cost(update, "f(&a)"), cost(sum, "r = f()"), cost(multiply, "r = f(5, 7)"), cost(wait, "r = f(9)")];
    assert_eq!(costs, [(84, 17), (40, 505), (20, 5), (64, 88)]);
}
