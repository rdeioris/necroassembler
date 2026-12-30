//! Compiled programs, run on a 68000 with a cartridge and 64 KB of memory, against `eval`.

use crate::eval::{self, Access};
use crate::ir_tests::random;
use necro_vm::m68k::bus::{self, CpuBus, Reply};
use necro_vm::m68k::M68k;
use necro_vm::Trace;
use necroassembler::source::NoFs;

const RAM: u32 = 0xFF_0000;

struct Board {
    rom: Vec<u8>,
    ram: Vec<u8>,
    ipl: u8,
    /// Reads and writes below this address and from `RAM`: write, address, value of a byte.
    log: Vec<(bool, u32, u8)>,
    logged: u32,
    wild: Option<u32>,
}

impl Board {
    fn byte(&mut self, at: u32) -> u8 {
        if at >= RAM {
            self.ram[(at - RAM) as usize]
        } else if let Some(b) = self.rom.get(at as usize) {
            *b
        } else {
            self.wild.get_or_insert(at);
            0
        }
    }
}

impl CpuBus for Board {
    fn access(&mut self, a: &bus::Access, _: &mut Trace, _: u64) -> Reply {
        let at = a.addr & 0xFF_FFFF;
        let len = if a.byte { 1 } else { 2 };
        let mut value = 0;
        for i in 0..len {
            let at = at + i;
            let write = a.kind == bus::Kind::Write;
            let b = match a.kind {
                bus::Kind::Iack => return Reply::Ready(0xFFFF),
                bus::Kind::Write => {
                    let b = (a.value >> (8 * (len - 1 - i))) as u8;
                    if at >= RAM {
                        self.ram[(at - RAM) as usize] = b;
                    } else {
                        self.wild.get_or_insert(at);
                    }
                    b
                }
                // the CPU reads ahead of what it runs, but not from there
                _ => self.byte(at),
            };
            if (RAM..self.logged).contains(&at) && a.kind != bus::Kind::Fetch {
                self.log.push((write, at, b));
            }
            value = value << 8 | b as u16;
        }
        Reply::Ready(value)
    }
    fn ipl(&self) -> u8 {
        self.ipl
    }
    fn bus_requested(&self) -> bool {
        false
    }
}

struct Built {
    asm: String,
    rom: Vec<u8>,
    symbols: Vec<(String, i64)>,
}

impl Built {
    fn symbol(&self, name: &str) -> u32 {
        let s = self.symbols.iter().find(|s| s.0 == name);
        s.unwrap_or_else(|| panic!("no '{name}' in\n{}", self.asm)).1 as u32
    }
}

fn build(source: &str) -> Built {
    let c = crate::compile("t.ghoul", source, "genesis", &[], &NoFs)
        .unwrap_or_else(|f| panic!("{source}\n{:?}", f.diagnostics.iter().map(|d| d.to_string()).collect::<Vec<_>>()));
    let o = necroassembler::assemble_str(&c.asm, "genesis", &NoFs)
        .unwrap_or_else(|f| panic!("{}\n{}", numbered(&c.asm), f.render()));
    assert!(o.warnings.is_empty(), "{}\n{:?}", numbered(&c.asm), o.warnings);
    Built { asm: c.asm, rom: o.bytes, symbols: o.symbols }
}

fn numbered(s: &str) -> String {
    s.lines().enumerate().map(|(i, l)| format!("{:4} {l}\n", i + 1)).collect()
}

struct Machine {
    cpu: M68k,
    board: Board,
    clock: u64,
    trace: Trace,
}

impl Machine {
    fn new(rom: Vec<u8>) -> Machine {
        // memory is not clear when a machine starts
        let board = Board { rom, ram: vec![0xA5; 0x1_0000], ipl: 0, log: Vec::new(), logged: 0, wild: None };
        Machine { cpu: M68k::new(), board, clock: 0, trace: Trace::default() }
    }

    /// Runs one instruction, and gives its address.
    fn step(&mut self) -> u32 {
        loop {
            self.tick();
            if let Some(at) = self.cpu.retired {
                return at;
            }
        }
    }

    fn tick(&mut self) {
        self.clock += 1;
        assert!(self.clock < 20_000_000, "goes on for too long");
        self.cpu.tick(&mut self.board, &mut self.trace, self.clock);
        assert!(self.cpu.halted.is_none(), "the CPU halted");
    }

    /// Runs to the first clock of an instruction.
    fn start_of(&mut self, at: u32) {
        while self.cpu.instr_pc() != at || self.cpu.opcode().is_none() {
            self.tick();
        }
    }

    /// Runs to a loop of one instruction.
    fn finish(&mut self) -> Result<(), String> {
        loop {
            let at = self.step();
            if let Some(e) = self.cpu.last_exception {
                return Err(format!("exception {e:x?}"));
            }
            if let Some(w) = self.board.wild {
                return Err(format!("an access of ${w:X} at ${at:X}"));
            }
            if self.board.rom[at as usize..][..2] == [0x60, 0xFE] {
                return Ok(());
            }
        }
    }
}

/// Checks the accesses the CPU made against those of the program, byte by byte. A copy reads and writes
/// in turns, and an instruction may write the low word of 32 bits first.
fn same_accesses(log: &[(bool, u32, u8)], expected: &[Access], end: u32) -> Result<(), String> {
    let mut log = log.iter().copied().peekable();
    let seen = |a: &Access| (RAM..end).contains(&a.address);
    let mut i = 0;
    while i < expected.len() {
        let a = expected[i];
        i += 1;
        let mut group = vec![a];
        if a.copy && !a.write && expected.get(i).is_some_and(|b| b.copy && b.write && b.bytes == a.bytes) {
            group.push(expected[i]);
            i += 1;
        }
        group.retain(seen);
        let mut want: Vec<(bool, u32, Option<u8>)> = Vec::new();
        for a in &group {
            for n in 0..a.bytes {
                let value = (!a.copy).then(|| (a.value >> (8 * (a.bytes - 1 - n))) as u8);
                want.push((a.write, a.address + n, value));
            }
        }
        for _ in 0..want.len() {
            let Some(got) = log.next() else { return Err(format!("{a:x?} is missing")) };
            let at = want.iter().position(|w| w.0 == got.0 && w.1 == got.1 && w.2.is_none_or(|v| v == got.2));
            match at {
                Some(at) => want.swap_remove(at),
                None => return Err(format!("{got:x?} instead of {a:x?}")),
            };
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
    let p = match crate::check("t.ghoul", source, "genesis", &[], &NoFs) {
        Ok(p) => p,
        Err(f) => return Outcome::Unknown(f.diagnostics[0].to_string()),
    };
    let expected = match eval::run(&p, 20_000) {
        Err(e) => return Outcome::Unknown(e),
        Ok(r) => r,
    };
    let built = build(source);
    let different = |why: String| Outcome::Different(format!("{why}\n{source}\n{}", built.asm));
    let mut m = Machine::new(built.rom.clone());
    m.start_of(built.symbol("main"));
    let sizes = p.vars.iter().zip(&expected.addresses).map(|(v, at)| at + p.size(&v.ty));
    let end = sizes.max().unwrap_or(RAM);
    m.board.logged = end;
    if let Err(e) = m.finish() {
        return different(e);
    }
    for (i, v) in p.vars.iter().enumerate() {
        let at = (expected.addresses[i] - RAM) as usize;
        let bytes = &m.board.ram[at..at + p.size(&v.ty) as usize];
        if bytes != &expected.vars[i][..] {
            return different(format!("'{}' is {bytes:x?}, not {:x?}", v.name, expected.vars[i]));
        }
    }
    if let Err(e) = same_accesses(&m.board.log, &expected.accesses, end) {
        return different(e);
    }
    Outcome::Same
}

/// Takes lines and blocks out of a program for as long as it still goes wrong.
fn shrink(source: &str) -> String {
    let wrong = |s: &str| matches!(std::panic::catch_unwind(|| compare(s)), Err(_) | Ok(Outcome::Different(_)));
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

/// Addresses there are only known once a program is loaded, which some instructions can't have.
#[test]
fn programs_assemble_for_the_amiga() {
    let bare = "fn main() { while true { } }".to_string();
    for source in (0..100).map(random::program).chain([bare]) {
        let c = crate::compile("t.ghoul", &source, "amiga", &[], &NoFs).unwrap_or_else(|f| panic!("{source}\n{f}"));
        necroassembler::assemble_str(&c.asm, "amiga", &NoFs)
            .unwrap_or_else(|f| panic!("{}\n{}", numbered(&c.asm), f.render()));
    }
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

/// Runs a program to its last loop, and gives the bytes of its variables.
fn values(source: &str) -> impl Fn(&str, u32) -> i64 {
    let built = build(source);
    let mut m = Machine::new(built.rom.clone());
    m.finish().unwrap_or_else(|e| panic!("{e}\n{}", built.asm));
    move |name, bytes| {
        let at = (built.symbol(name) - RAM) as usize;
        m.board.ram[at..at + bytes as usize].iter().fold(0, |v, b| v << 8 | *b as i64)
    }
}

fn errors(source: &str) -> Vec<String> {
    match crate::compile("t.ghoul", source, "genesis", &[], &NoFs) {
        Ok(c) => panic!("no error in\n{}", c.asm),
        Err(f) => f.diagnostics.iter().map(|d| format!("{}:{} {}", d.span.line, d.span.col, d.message)).collect(),
    }
}

/// The instructions of `f`, one a line.
fn code(source: &str) -> String {
    let source = format!("{source}\nfn main() {{ while true {{ }} }}");
    // it needs a caller to be compiled
    let asm = build(&source.replace("fn main() {", "let zz: u8\nfn main() { if zz != 0 { asm { jsr f } }\n")).asm;
    let lines = asm.lines().skip_while(|l| *l != "f:").skip(1);
    let lines =
        lines.take_while(|l| l.starts_with([' ', '.', ';'])).filter(|l| !l.starts_with(';') && !l.contains(".srcline"));
    let words = lines.map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
    words.collect::<Vec<_>>().join("\n")
}

const END: &str = "while true { } }";

#[test]
fn asm_blocks() {
    let v = values(&format!(
        "const STEP: u16 = 1000\nlet r: u16\nlet q: u32\nlet n: u8\nfn one() -> u16 {{ return 1 }}\n\
         fn main() {{ let a: u16 = 5\nlet b: u16\nlet i: u32 = 70000\n\
         asm {{\nmove.w a,d0\nadd.w #STEP,d0 ; a STEP\nmove.w d0,b\nmoveq #-1,d1\nmovea.l d1,a0\nmovea.l d1,a1\n.a: subq.w #1,a\nbne .a\n}}\n\
         r = b + a + one()\n\
         asm {{\n.a: addq.l #1,i\naddq.b #1,n\nbtst #3,n+0\nbeq .a\n}}\nq = i\n{END}"
    ));
    assert_eq!((v("r", 2), v("q", 4), v("n", 1)), (1006, 70008, 8));
}

#[test]
fn asm_locals_survive_calls_and_loops() {
    let v = values(&format!(
        "let r: u32\nfn f(x: u16, y: u16) -> u16 {{ asm {{\nadd.w y,x\nmoveq #0,d0\nmoveq #0,d1\n}}\nreturn x }}\n\
         fn main() {{ let t: u32 = 0\nfor i in 0..10 {{ let k = i as u16\nasm {{\naddq.w #1,k\n}}\n\
         t += f(k, 100) as u32\nasm {{\naddq.l #1,t\n}} }}\nr = t\n{END}"
    ));
    assert_eq!(v("r", 4), 55 + 1000 + 10);
}

#[test]
fn an_asm_local_may_be_set_there_first() {
    let v = values(&format!(
        "let r: u16\nfn main() {{ for i in 0..3 {{ let s: u16\nasm {{\nmove.w #7,s\n}}\nr += s }}\n{END}"
    ));
    assert_eq!(v("r", 2), 21);
}

#[test]
fn pinned_registers() {
    let v = values(&format!(
        "let r: u32\nlet s: u16\n\
         fn mix(a: u16 in d3, p: *u16 in a2, c: u16) -> u32 in d5 {{ *p += 1\nreturn a as u32 * 10 + c as u32 }}\n\
         fn main() {{ let k: u16 in d4 = 3\ns = 8\nr = mix(k + 1, &s, 2)\n\
         asm {{\nmovem.l d2-d7/a2-a6,-(sp)\nmove.w #9,d3\nlea s,a2\nmoveq #5,d0\njsr mix\nmove.l d5,d0\nmovem.l (sp)+,d2-d7/a2-a6\nadd.l d0,r\n}}\n\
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
               fn at(i: u16) -> *u16 { return &w[i] }";
    let run = |body: &str| same(&format!("{top}\nfn main() {{ {body}\n{END}"));
    run("r = swap(3, 10) as u32");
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
    let names: Vec<String> = (0..24).map(|i| format!("v{i}")).collect();
    let lets: String = names.iter().enumerate().map(|(i, n)| format!("let {n} = s * {} + {i}\n", i + 1)).collect();
    let turn: String =
        names.iter().zip(names.iter().skip(1)).map(|(a, b)| format!("{a} ^= {b} + i as u32\n")).collect();
    let sum = names.join(" + ");
    let source = format!(
        "let r: u32\nfn f(s: u32) -> u32 {{\n{lets}\nfor i in 0..5 {{\n{turn}\n}}\nreturn {sum} }}\nfn main() {{ r = f(3)\n{END}"
    );
    same(&source);
    let pointers: String = (0..10).map(|i| format!("let p{i} = &w[{i}]\n")).collect();
    let used: String = (0..10).map(|i| format!("*p{i} += *p{} + n\n", (i + 3) % 10)).collect();
    same(&format!(
        "let w: [u16; 10]\nfn f(n: u16) {{\n{pointers}for i in 0..4 {{\n{used}\n}} }}\nfn main() {{ f(2)\n{END}"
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

/// The CPU reads a 16-bit index as signed.
#[test]
fn large_indexes() {
    same(&format!(
        "let a: [u8; 50000]\nlet r: u8\nfn f(p: *u8, i: u16) -> u8 {{ p[i] = 7\na[i + 1] = 9\nreturn p[i] + a[i + 1] }}\n\
         fn main() {{ r = f(&a[0], 40000)\nr += a[40000]\n{END}"
    ));
}

#[test]
fn starting_values() {
    let source = format!(
        "struct T {{ a: u8, w: [u16; 2], p: *u16 }}\nconst C: [u16; 3] = [7, 8, 9]\nlet pad: u8 = 1\n\
         let few: [u16; 40] = [0, 5, {}]\nlet many: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]\n\
         let t: T = T {{ a: 1, w: [2, 3], p: &few[1] }}\nlet h: [u8; 4] @ $FF8001 = [1, 2, 3, 4]\nlet z: [u8; 9] @ $FF9001\n\
         let r: u16\nfn main() {{ r = *t.p + C[2]\n{END}",
        vec!["0"; 38].join(", ")
    );
    let v = values(&source);
    assert_eq!((v("pad", 2), v("few", 6), v("r", 2)), (0x100, 5 << 16, 14));
    assert_eq!((v("many", 8), v("t", 6), v("h", 4)), (0x0102_0304_0506_0708, 0x0100_0002_0003, 0x0102_0304));
    assert_eq!((v("z", 8), values(&source)("many", 14) & 0xFF), (0, 0));
}

#[test]
fn register_errors() {
    let e = |s: &str| errors(&format!("{s}\nfn main() {{ f()\n{END}"));
    assert_eq!(
        e("let r: u16\nfn f() { let a: u16 in d3 = r\nlet b: u16 in d3 = r\nr = a + b }"),
        ["3:1 'b' (declared at t.ghoul:3) and 'a' (declared at t.ghoul:2) are both in d3, and needed at the same time here"]
    );
    assert_eq!(
        e("let r: u16\nfn g() { }\nfn f() { let a: u16 in d0 = r\ng()\nr = a }"),
        ["4:1 this needs d0, which holds 'a' (declared at t.ghoul:3)"]
    );
    let lets: String = (0..9).map(|i| format!("let v{i}: u16 = {i}\n")).collect();
    let uses: String = (0..9).map(|i| format!("addq.w #1,v{i}\n")).collect();
    let all: Vec<String> = (0..9).map(|i| format!("'v{i}'")).collect();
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
            "let a: [u8; 40000]\nlet b: [u16; 13000]\nlet c: u8\nfn main() {{ c = a[0] + b[0] as u8\n{END}"
        )),
        ["2:5 the variables take 66002 bytes, 1490 more than there are for them on genesis: the largest are \
          'a' with 40000, 'b' with 26000, 'c' with 1"
            .replace("2:5", "1:5")]
    );
}

const HANDLER: &str = "let ticks: u16\nlet mixed: [u32; 4]\nlet r: u32\nlet w: [u16; 8]\n\
    fn stir(a: u32, b: u32, p: *u32, q: *u32) -> u32 { *p += b\n*q ^= a\nreturn a * b / 7 }\n\
    interrupt tick @ $78 { ticks += 1\n\
    let a = mixed[0]\nlet b = mixed[1]\nlet c = mixed[2]\nlet d = mixed[3]\nlet e = a ^ b\nlet f = c + d\nlet g = e * 3\nlet h = f - g\n\
    let i: *u32 in a2 = &mixed[0]\nlet j: *u32 in a3 = &mixed[1]\nlet k: *u32 in a4 = &mixed[2]\n\
    let l: *u32 in a5 = &mixed[3]\nlet m: *u32 in a6 = &mixed[0]\n\
    mixed[0] = stir(a, b, &mixed[1], &mixed[2]) + c + d + e + f + g + h\n\
    *i += 1\n*j += 2\n*k += 3\n*l += 4\n*m += 5\n\
    asm {\nmoveq #-1,d0\nmoveq #-1,d1\nmovea.l d0,a0\nmovea.l d0,a1\n} }\n\
    fn work(n: u16, p: *u16) -> u32 { let t: u32 = n as u32\nfor i in 0..8 { p[i] += n * i as u16\nt = t * 5 + p[i] as u32 / 3\n\
    if t % 1000 > 500 { t -= p[i] as u32 } }\nreturn t }\n\
    fn main() { asm { andi.w #$F8FF,sr }\nr = work(77, &w[0])\nr += work(3, &w[0])\nwhile true { } }";

/// An interrupt after any instruction changes nothing but what the handler changes.
#[test]
fn interrupts_anywhere() {
    let built = build(HANDLER);
    let handler = built.asm.split("\ntick:\n").nth(1).unwrap();
    assert!(handler.contains("movem.l d0-d7/a0-a6,-(sp)"), "it does not use every register\n{handler}");
    let run = |at: Option<u64>| {
        let mut m = Machine::new(built.rom.clone());
        let mut n = 0;
        let main = built.symbol("main");
        let mut on = false;
        loop {
            let pc = m.step();
            on |= pc == main;
            n += on as u64;
            m.board.ipl = if Some(n) == at { 6 } else { 0 };
            if on && built.rom[pc as usize..][..2] == [0x60, 0xFE] {
                break;
            }
        }
        let get = |name: &str, len: usize| {
            let at = (built.symbol(name) - RAM) as usize;
            m.board.ram[at..at + len].to_vec()
        };
        assert!(m.board.wild.is_none());
        (n, get("ticks", 2), [get("r", 4), get("w", 16)].concat())
    };
    let (len, _, expected) = run(None);
    let mut taken = 0;
    for at in 1..len {
        let (_, ticks, results) = run(Some(at));
        taken += ticks[1] as u64;
        assert!(results == expected, "after instruction {at}\n{}", built.asm);
    }
    assert!(taken + 2 >= len - 1, "{taken} of {len}");
}

#[test]
fn chosen_instructions() {
    let t = |source: &str, expected: &str| assert_eq!(code(source), expected.replace("; ", "\n"), "\n{source}");
    t("let n: u16\nfn f() { n += 1 }", "addq.w #1,n; rts");
    t("let n: u32\nfn f(a: u32) { n = n - a\nn = -n\nn |= 5 }", "sub.l d0,n; neg.l n; ori.l #5,n; rts");
    t(
        "struct B { x: i16, y: i16, dx: i16, dy: i16 }\n\
         fn f(b: *B) { b->x += b->dx\n\
         b->y += b->dy\n\
         if b->x <= 0 || b->x >= 312 { b->dx = -b->dx } }",
        "move.w 4(a0),d0; add.w d0,(a0); move.w 6(a0),d0; add.w d0,2(a0); tst.w (a0); ble .L1; \
         cmpi.w #312,(a0); blt .L2; .L1:; neg.w 4(a0); .L2:; rts",
    );
    t(
        "struct B { x: i16, y: i16 }\nlet bs: [B; 8]\nfn f(i: u8) { bs[i].y = 3 }",
        "move.b d0,d1; moveq #0,d0; move.b d1,d0; lsl.w #2,d0; lea bs+2,a0; move.w #3,(a0,d0.w); rts",
    );
    t(
        "fn f(p: *u16) -> u32 { let s: u32 = 0\nfor i in 0..100 { s += p[i] as u32 }\nreturn s }",
        "movem.l d2-d3,-(sp); moveq #0,d0; moveq #0,d1; .L1:; moveq #0,d2; move.b d1,d2; \
         add.w d2,d2; moveq #0,d3; move.w (a0,d2.w),d3; add.l d3,d0; addq.b #1,d1; cmpi.b #100,d1; \
         bne .L1; movem.l (sp)+,d2-d3; rts",
    );
    t(
        "let a: [u16; 9]\nfn f() -> u16 { let s: u16 = 0\nfor x in a { s += *x }\nreturn s }",
        "moveq #0,d0; lea a,a0; .L1:; add.w (a0),d0; addq.l #2,a0; cmpa.l #a+18,a0; bne .L1; rts",
    );
    t(
        "fn f() { for i in 0..0x8000 { *VDP_DATA = 0 } }",
        "move.w #$8000,d0; .L1:; move.w #0,VDP_DATA; subq.w #1,d0; bne .L1; rts",
    );
    t("fn f(a: u16) { *VDP_CTRL = 0x8000 | a }", "ori.w #$8000,d0; move.w d0,VDP_CTRL; rts");
    t("fn f() { while *VDP_CTRL & 8 == 0 { } }", ".L1:; move.w VDP_CTRL,d0; btst #3,d0; beq .L1; rts");
    t("let n: u8\nfn f() { if n & 0x10 != 0 { n = 0 } }", "btst #4,n; beq .L1; move.b #0,n; .L1:; rts");
    t("fn f(a: i16, b: i16) -> i32 { return a as i32 * b as i32 }", "muls.w d1,d0; rts");
    t(
        "fn f(a: u16) -> u16 { return a * 10 + a / 10 }",
        "move.l d2,-(sp); move.w d0,d2; lsl.w #2,d0; add.w d2,d0; add.w d0,d0; moveq #0,d1; \
         move.w d2,d1; divu.w #10,d1; add.w d1,d0; move.l (sp)+,d2; rts",
    );
    t("fn f(a: i16) -> i16 { return a / 10 % 3 }", "ext.l d0; divs.w #10,d0; ext.l d0; divs.w #3,d0; swap d0; rts");
    t(
        "fn f(a: u32) -> u32 { return a >> 16 | a << 20 }",
        "move.l d0,d1; clr.w d0; swap d0; lsl.w #4,d1; swap d1; clr.w d1; or.l d1,d0; rts",
    );
    t(
        "fn f(a: i32) -> i32 { return a >> 31 ^ a >> 18 }",
        "move.l d0,d1; add.l d0,d0; subx.l d0,d0; swap d1; asr.w #2,d1; ext.l d1; eor.l d1,d0; rts",
    );
    t("fn f(a: u8, b: u8) -> bool { return a < b }", "cmp.b d1,d0; scs d0; neg.b d0; rts");
    t("fn f(a: u8) -> u16 { return a as u16 }", "move.b d0,d1; moveq #0,d0; move.b d1,d0; rts");
    t("fn f(a: i32) -> i32 { if a < 0 { return -a }\nreturn a }", "tst.l d0; bpl .L1; neg.l d0; rts; .L1:; rts");
    t(
        "const VC: *u32 = $C00004\n\
         fn f(address: u16) { *VC = 0x40000000 | ((address & 0x3FFF) as u32 << 16) | ((address >> 14) as u32) }",
        "move.l d2,-(sp); move.w d0,d2; andi.w #$3FFF,d0; moveq #0,d1; move.w d0,d1; swap d1; \
         clr.w d1; ori.l #$40000000,d1; moveq #14,d0; lsr.w d0,d2; moveq #0,d0; move.w d2,d0; \
         or.l d0,d1; move.l d1,VDP_CTRL; move.l (sp)+,d2; rts",
    );
    t(
        "let t: u16\nfn g(a: u16) { t = a }\nfn f(a: u16, b: u16) { g(b)\ng(a) }",
        "move.l d2,-(sp); move.w d0,d2; move.w d1,d0; jsr g; move.w d2,d0; jsr g; move.l (sp)+,d2; rts",
    );
    t(
        "let c: [u8; 16]\nfn f(i: u16, v: u8) { c[i] = v\nc[i + 1] = v }",
        "lea c,a0; move.b d1,(a0,d0.w); addq.w #1,d0; lea c,a0; move.b d1,(a0,d0.w); rts",
    );
    t(
        "let c: [u8; 16]\nlet d: [u8; 16]\nfn f() { c = d }",
        "move.l d,c; move.l d+4,c+4; move.l d+8,c+8; move.l d+12,c+12; rts",
    );
    t("let t: u16\nfn f() { let now = t\nwhile t == now { } }", "move.w t,d0; .L1:; cmp.w t,d0; beq .L1; rts");
}

/// The bytes of `f`, and the cycles from its first instruction to its return.
fn cost(source: &str, call: &str) -> (u32, u64) {
    let built =
        build(&format!("{source}\nfn after() {{ }}\nfn main() {{ {call}\nasm {{ jsr after }}\nwhile true {{ }} }}"));
    let from = built.symbol("f");
    let mut m = Machine::new(built.rom.clone());
    m.board.ipl = 6;
    m.start_of(from);
    let (start, sp) = (m.clock, m.cpu.a[7]);
    while m.cpu.a[7] <= sp {
        m.step();
    }
    (built.symbol("after") - from, m.clock - start)
}

/// A change here should be for the better, or worth it.
#[test]
fn bytes_and_cycles() {
    let update = "struct B { x: i16, y: i16, dx: i16, dy: i16 }\nlet a: B\n\
                  fn f(b: *B) { b->x += b->dx\nb->y += b->dy\nif b->x >= 312 { b->dx = -b->dx } }";
    let sum = "let a: [u16; 100]\nlet r: u16\nfn f() -> u16 { let s: u16 = 0\nfor x in a { s += *x }\nreturn s }";
    let long = "let r: u32\nfn f(a: u32, b: u32) -> u32 { return a + b - 1000000 }";
    let multiply = "let r: u16\nfn f(a: u16, b: u16) -> u16 { return a * b + 3 }";
    let handler = "let n: u16\nlet m: u16\ninterrupt f @ $78 { n += 1\nlet k = n\nif k & 7 == 0 { m = k * 4 } }";
    let costs = [
        cost(update, "f(&a)"),
        cost(sum, "r = f()"),
        cost(long, "r = f(1, 2)"),
        cost(multiply, "r = f(5, 7)"),
        cost(handler, "asm { andi.w #$F8FF,sr }"),
    ];
    assert_eq!(costs, [(26, 90), (22, 4030), (10, 40), (6, 64), (38, 130)]);
}
