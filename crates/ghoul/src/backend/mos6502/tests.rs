//! Compiled programs, run on a 6502 with a NES cartridge and 2 KB of memory, against `eval`.

use crate::eval::{self, Access};
use crate::ir_tests::random;
use necro_vm::mos6502::bus::Mos6502Bus;
use necro_vm::mos6502::{BusKind, Mos6502, Tick, Variant};
use necroassembler::source::NoFs;

struct Board {
    /// All the CPU reaches: memory, and the program at its place.
    memory: Vec<u8>,
    /// Where memory that can be written ends, and where the program starts.
    ram: u32,
    rom: u32,
    irq: bool,
    nmi: bool,
    wild: Option<u16>,
}

impl Mos6502Bus for Board {
    fn read(&mut self, at: u16) -> u8 {
        if (self.ram..self.rom).contains(&(at as u32)) {
            self.wild.get_or_insert(at);
        }
        self.memory[at as usize]
    }
    fn write(&mut self, at: u16, v: u8) {
        if at as u32 >= self.ram {
            self.wild.get_or_insert(at);
        }
        self.memory[at as usize] = v;
    }
    fn irq(&self) -> bool {
        self.irq
    }
    fn nmi(&self) -> bool {
        self.nmi
    }
    fn peek(&self, at: u16) -> u8 {
        self.memory[at as usize]
    }
}

struct Built {
    asm: String,
    /// The program, and where it goes.
    bytes: Vec<u8>,
    at: usize,
    symbols: Vec<(String, i64)>,
}

impl Built {
    fn symbol(&self, name: &str) -> u16 {
        let (name, offset) = name.split_once('+').unwrap_or((name, "0"));
        let s = self.symbols.iter().find(|s| s.0 == name);
        s.unwrap_or_else(|| panic!("no '{name}' in\n{}", self.asm)).1 as u16 + offset.parse::<u16>().unwrap()
    }
}

fn build_for(source: &str, target: &str) -> Built {
    let c = crate::compile("t.ghoul", source, target, &[], &NoFs)
        .unwrap_or_else(|f| panic!("{source}\n{:?}", f.diagnostics.iter().map(|d| d.to_string()).collect::<Vec<_>>()));
    let o = necroassembler::assemble_str(&c.asm, target, &NoFs)
        .unwrap_or_else(|f| panic!("{}\n{}", numbered(&c.asm), f.render()));
    assert!(o.warnings.is_empty(), "{}\n{:?}", numbered(&c.asm), o.warnings);
    let (bytes, at) = match target {
        "nes" => (o.bytes[16..].to_vec(), 0x1_0000 - 0x4000 * o.bytes[4] as usize),
        "c64" => (o.bytes[2..].to_vec(), 0x801),
        "apple2" => (o.bytes[4..].to_vec(), 0x803),
        _ => (o.bytes, 0xF000),
    };
    Built { asm: c.asm, bytes, at, symbols: o.symbols }
}

fn build(source: &str) -> Built {
    build_for(source, "nes")
}

fn numbered(s: &str) -> String {
    s.lines().enumerate().map(|(i, l)| format!("{:4} {l}\n", i + 1)).collect()
}

struct Machine {
    cpu: Mos6502,
    board: Board,
    clock: u64,
    /// Reads and writes in these addresses: write, address, value.
    log: Vec<(bool, u32, u8)>,
    logged: std::ops::Range<u32>,
}

impl Machine {
    fn new(built: &Built) -> Machine {
        // memory is not clear when a machine starts
        let mut memory = vec![0xA5; 0x1_0000];
        let end = (built.at + built.bytes.len()).min(0x1_0000);
        memory[built.at..end].copy_from_slice(&built.bytes[..end - built.at]);
        let rom = built.at as u32;
        let ram = if rom >= 0x8000 { 0x800 } else { 0xD000 };
        let board = Board { memory, ram, rom, irq: false, nmi: false, wild: None };
        let mut cpu = Mos6502::new(Variant::Ricoh2A03);
        cpu.set_pc(built.symbol("reset"));
        Machine { cpu, board, clock: 0, log: Vec::new(), logged: 0..0 }
    }

    fn tick(&mut self) -> Tick {
        self.clock += 1;
        assert!(self.clock < 12_000_000, "goes on for too long");
        let t = self.cpu.tick(&mut self.board);
        let op = self.cpu.last;
        if matches!(op.kind, BusKind::Read | BusKind::Write) && self.logged.contains(&(op.addr as u32)) {
            self.log.push((op.kind == BusKind::Write, op.addr as u32, op.value));
        }
        assert!(self.cpu.jammed.is_none(), "the CPU jammed");
        t
    }

    /// Runs one instruction, and gives its address.
    fn step(&mut self) -> u16 {
        loop {
            if let Tick::Retired { pc } = self.tick() {
                return pc;
            }
        }
    }

    /// True if the instruction there is a loop of its own.
    fn is_last(&self, at: u16) -> bool {
        let m = &self.board.memory[at as usize..];
        m[0] == 0x4C && m[1] == at as u8 && m[2] == (at >> 8) as u8
    }

    /// Runs to an address.
    fn start_of(&mut self, at: u16) {
        while self.cpu.pc != at {
            self.step();
        }
    }

    /// Runs to a loop of one instruction.
    fn finish(&mut self) -> Result<(), String> {
        loop {
            let at = self.step();
            if let Some(w) = self.board.wild {
                return Err(format!("an access of ${w:X} at ${at:X}"));
            }
            if self.is_last(at) {
                return Ok(());
            }
        }
    }
}

/// Checks the accesses the CPU made against those of the program, byte by byte and in order. Two things
/// may differ: a variable that is read and then written can change a byte at a time, without the bytes at
/// its end that stay as they are, and a copy reads and writes in turns.
fn same_accesses(log: &[(bool, u32, u8)], expected: &[Access], range: std::ops::Range<u32>) -> Result<(), String> {
    let mut at = 0;
    let seen = |a: &Access| range.contains(&a.address);
    let byte = |a: &Access, n: u32| {
        let value = (!a.copy).then(|| (a.value >> (8 * n)) as u8);
        (a.write, a.address + n, value)
    };
    let fits = |w: &(bool, u32, Option<u8>), got: Option<&(bool, u32, u8)>| {
        got.is_some_and(|got| w.0 == got.0 && w.1 == got.1 && w.2.is_none_or(|v| v == got.2))
    };
    let mut i = 0;
    while i < expected.len() {
        let a = expected[i];
        i += 1;
        let next = expected.get(i).copied();
        if let Some(b) = next.filter(|b| a.copy && !a.write && b.copy && b.write && a.bytes == b.bytes) {
            i += 1;
            for n in 0..a.bytes {
                for x in [&a, &b].into_iter().filter(|x| seen(x)) {
                    if !fits(&byte(x, n), log.get(at)) {
                        return Err(format!("{:x?} instead of byte {n} of {x:x?}", log.get(at)));
                    }
                    at += 1;
                }
            }
            continue;
        }
        if !seen(&a) {
            continue;
        }
        let changed = next.filter(|b| !a.write && b.write && !b.copy && a.address == b.address && a.bytes == b.bytes);
        let changed = changed.filter(|b| a.bytes > 1 && fits(&byte(b, 0), log.get(at + 1)));
        if let Some(b) = changed {
            i += 1;
            for n in 0..a.bytes {
                if fits(&byte(&a, n), log.get(at)) && fits(&byte(&b, n), log.get(at + 1)) {
                    at += 2;
                } else if a.value >> (8 * n) == b.value >> (8 * n) {
                    break;
                } else {
                    return Err(format!("{:x?} instead of byte {n} of {a:x?} and {b:x?}", log.get(at)));
                }
            }
            continue;
        }
        for n in 0..a.bytes {
            if !fits(&byte(&a, n), log.get(at)) {
                return Err(format!("{:x?} instead of byte {n} of {a:x?}", log.get(at)));
            }
            at += 1;
        }
    }
    log.get(at).map_or(Ok(()), |l| Err(format!("{l:x?} is one too many")))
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
    let source =
        &if source.contains("cartridge") { source.into() } else { format!("{source}\ncartridge {{ prg_roms: 2 }}") };
    let p = match crate::check("t.ghoul", source, "nes", &[], &NoFs) {
        Ok(p) => p,
        Err(f) => return Outcome::Unknown(f.diagnostics[0].to_string()),
    };
    let expected = match eval::run(&p, 20_000) {
        Err(e) => return Outcome::Unknown(e),
        Ok(r) => r,
    };
    let built = build(source);
    let different = |why: String| Outcome::Different(format!("{why}\n{source}\n{}", built.asm));
    let mut m = Machine::new(&built);
    m.start_of(built.symbol("main"));
    let sizes = p.vars.iter().zip(&expected.addresses).map(|(v, at)| at + p.size(&v.ty));
    m.logged = 0x200..sizes.max().unwrap_or(0x200);
    if let Err(e) = m.finish() {
        return different(e);
    }
    for (i, v) in p.vars.iter().enumerate() {
        let at = expected.addresses[i] as usize;
        let bytes = &m.board.memory[at..at + p.size(&v.ty) as usize];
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
            Ok(Outcome::Different(why)) if std::env::var("GHOUL_WHOLE").is_ok() => panic!("seed {seed}: {why}"),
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
    random_programs(0..200);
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

/// Where the variables come after the program, or start from a known address in memory.
#[test]
fn programs_on_the_other_machines() {
    for (target, seeds) in [("c64", 0..60), ("apple2", 60..120)] {
        for seed in seeds {
            let source = random::program(seed);
            let p = crate::check("t.ghoul", &source, target, &[], &NoFs).unwrap_or_else(|f| panic!("{source}\n{f}"));
            let Ok(expected) = eval::run(&p, 20_000) else { continue };
            let built = build_for(&source, target);
            let mut m = Machine::new(&built);
            m.finish().unwrap_or_else(|e| panic!("{e}\n{source}\n{}", built.asm));
            for (i, v) in p.vars.iter().enumerate() {
                let at = built.symbol(&v.name) as usize;
                let bytes = &m.board.memory[at..at + p.size(&v.ty) as usize];
                assert!(bytes == &expected.vars[i][..], "seed {seed}: '{}'\n{source}\n{}", v.name, built.asm);
            }
        }
    }
}

/// Runs a program to its last loop, and gives the bytes of its variables.
fn values_on(source: &str, target: &str) -> impl Fn(&str, u32) -> i64 {
    let built = build_for(source, target);
    let mut m = Machine::new(&built);
    m.finish().unwrap_or_else(|e| panic!("{e}\n{}", built.asm));
    move |name, bytes| {
        let at = built.symbol(name) as usize;
        m.board.memory[at..at + bytes as usize].iter().rev().fold(0, |v, b| v << 8 | *b as i64)
    }
}

fn values(source: &str) -> impl Fn(&str, u32) -> i64 {
    values_on(source, "nes")
}

fn errors_on(source: &str, target: &str) -> Vec<String> {
    let list = match crate::compile("t.ghoul", source, target, &[], &NoFs) {
        Ok(c) => match necroassembler::assemble_str(&c.asm, target, &NoFs) {
            Ok(_) => panic!("no error in\n{}", c.asm),
            Err(f) => f.diagnostics,
        },
        Err(f) => f.diagnostics,
    };
    list.iter().map(|d| format!("{}:{} {}", d.span.line, d.span.col, d.message)).collect()
}

fn errors(source: &str) -> Vec<String> {
    errors_on(source, "nes")
}

/// The instructions of `f`, one a line.
fn code(source: &str) -> String {
    let source = format!("{source}\nlet zz: u8\nfn main() {{ if zz != 0 {{ asm {{ JSR f }} }}\nwhile true {{ }} }}");
    let asm = build(&source).asm;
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
        "const STEP: u8 = 100\nconst BIG: u16 = 1000\nlet r: u16\nlet n: u8\nfn one() -> u8 {{ return 1 }}\n\
         fn main() {{ let v: u8 = 5\nlet b: u16\nlet p: *u8 = &n\nlet buf: [u8; 3]\n\
         asm {{\nLDA #<BIG\nCLC\nADC v\nSTA b\nLDA #>BIG\nADC #0\nSTA b+1\n.a: DEC v\nBNE .a\nLDY #0\nLDA #STEP\nSTA (p),Y\nLDX #2\nSTA buf,X\n}}\n\
         r = b + v as u16 + one() as u16 + buf[2] as u16\n\
         asm {{\n.a: INC n\nLDA n\nAND #7\nBNE .a\nLDA #1\nPHA\nINC v\nPLA\n}}\nr += v as u16\n{END}"
    ));
    assert_eq!((v("r", 2), v("n", 1)), (1107, 104));
}

#[test]
fn asm_locals_survive_calls_and_loops() {
    let v = values(&format!(
        "let r: u16\nfn f(v: u16, w: u16) -> u16 {{ asm {{\nLDA v\nCLC\nADC w\nSTA v\nLDA v+1\nADC w+1\nSTA v+1\nLDX #0\nLDY #0\n}}\nreturn v }}\n\
         fn main() {{ let t: u16 = 0\nfor i in 0..10 {{ let k = i as u16\nasm {{\nINC k\n}}\n\
         t += f(k, 100)\nasm {{\nINC t\nBNE .on\nINC t+1\n.on:\n}} }}\nr = t\n{END}"
    ));
    assert_eq!(v("r", 2), 55 + 1000 + 10);
}

/// A function that `asm` calls uses other memory than the locals around it.
#[test]
fn asm_calls() {
    let v = values(&format!(
        "let r: u16\nlet list: [u8; 4] = [1, 2, 3, 4]\n\
         fn total(p: *u8, n: u8) -> u8 {{ let s: u8 = 0\nfor i in 0..n {{ s += p[i] * 3 }}\nreturn s }}\n\
         fn all() {{ r += total(&list[0], 4) as u16 }}\n\
         fn main() {{ let v: u16 = 500\nlet w: u8 = 7\nasm {{\nINC w\nJSR all\nJSR all\nINC v\n}}\nr += v + w as u16\n{END}"
    ));
    assert_eq!(v("r", 2), 60 + 501 + 8);
}

#[test]
fn pinned_registers() {
    let v = values(&format!(
        "let r: u16\nlet s: [u8; 4] = [1, 2, 3, 4]\n\
         fn put(t: u8 in a, col: u8 in x) -> u8 in y {{ s[col] = t\nreturn col + 5 }}\n\
         fn mix(a1: u8 in y, b1: u8, c1: u8, d1: u8) -> u8 {{ return a1 * 2 + b1 * 3 + c1 * 5 + d1 * 7 }}\n\
         fn main() {{ if true {{ let i: u8 in x = 2\ns[i] = 9\nr = s[i] as u16 }}\n\
         r += put(77, 1) as u16\nr += mix(1, 2, 3, 4) as u16\n\
         asm {{\nLDA #55\nLDX #3\nJSR put\nTYA\nCLC\nADC r\nSTA r\n}}\n{END}"
    ));
    assert_eq!((v("r", 2), v("s", 4)), (9 + 6 + 2 + 6 + 15 + 28 + 8, 0x3709_4D01));
}

#[test]
fn arguments_swap_places() {
    let top = "let r: u16\nlet w: [u16; 3] = [1, 2, 3]\n\
               fn sub(a: u8, b: u8) -> u8 { return a - b }\n\
               fn swap(a: u8, b: u8) -> u8 { return sub(b, a) }\n\
               fn wide(a: u16, b: u16) -> u16 { return a - b }\n\
               fn turned(a: u16, b: u16) -> u16 { return wide(b, a) }\n\
               fn six(a: u8, b: u32, c: i8, d: u16, e: u8, f: bool) -> u32 {\n\
               if f { return b * 3 + d as u32 }\nreturn a as u32 + b * 3 + c as u32 * 5 + d as u32 * 7 + e as u32 * 11 }\n\
               fn four(p: *u16, q: *u16, s: *u16, t: *u16) -> u16 { *p += *s\nreturn *p * 100 + *q * 10 + *t }\n\
               fn turn(p: *u16, q: *u16) -> u16 { return four(q, p, p, q) }\n\
               fn at(i: u16) -> *u16 { return &w[i] }";
    let run = |body: &str| same(&format!("{top}\nfn main() {{ {body}\n{END}"));
    run("r = swap(3, 10) as u16 + swap(sub(9, 1), sub(7, 2)) as u16");
    run("r = turned(3, 1000)");
    run("r = six(1, 100000, -3, 40, 5, false) as u16");
    run("r = turn(&w[0], &w[2])");
    run("*at(1) = wide(*at(2), *at(0)) + turned(wide(9, 1), wide(7, 2))\nr = w[1]");
}

#[test]
fn copies() {
    for (ty, n) in [("u8", 1), ("u8", 7), ("u8", 200), ("u8", 256), ("u8", 300), ("u16", 9), ("u16", 256), ("u32", 1)] {
        same(&format!(
            "let a: [{ty}; {n}]\nlet b: [{ty}; {n}]\nfn main() {{ for i in 0..{n} {{ a[i] = i as {ty} + 1 }}\nb = a\n{END}"
        ));
    }
    same(&format!(
        "struct T {{ a: u8, w: [u16; 40] }}\nlet a: [T; 3]\nlet k: u8 = 1\nfn main() {{ a[k].w[39] = 5\na[k].a = 3\n\
         let l = a[k]\nl.w[0] = 4\na[k + 1] = l\na[k - 1] = a[k + 1]\n{END}"
    ));
    let v = values_on(
        &format!("let a: [u16; 2000]\nlet b: [u16; 2000]\nfn main() {{ for i in 0..2000 {{ a[i] = i }}\nb = a\n{END}"),
        "apple2",
    );
    assert_eq!((v("b", 6), v("b+3994", 6)), (0x0002_0001_0000, 0x07CF_07CE_07CD));
}

#[test]
fn large_indexes() {
    let v = values_on(
        &format!(
            "let a: [u8; 10000]\nlet r: u8\nfn f(p: *u8, i: u16) -> u8 {{ p[i] = 7\na[i + 1] = 9\nreturn p[i] + a[i + 1] }}\n\
             fn main() {{ r = f(&a[0], 9000)\nr += a[9000] + a[9999]\n{END}"
        ),
        "apple2",
    );
    assert_eq!(v("r", 1), 23);
    same(&format!(
        "struct T {{ p: [u8; 300], q: u16 }}\nlet t: [T; 3]\nlet w: [u16; 200]\nlet r: u16\n\
         fn f(i: u8, p: *T) {{ t[i].q = 500\np[i].p[299] = i\nw[i + 100] = 3\nr = t[i].q + p[i].p[299] as u16 + w[i + 100] }}\n\
         fn main() {{ f(1, &t[0])\nf(2, &t[1])\n{END}"
    ));
}

#[test]
fn starting_values() {
    let source = format!(
        "struct T {{ a: u8, w: [u16; 2], p: *u16 }}\nconst C: [u16; 3] = [7, 8, 9]\nlet pad: u8 = 1\nlet quick: u16 in zp = 700\n\
         let few: [u16; 40] = [0, 5, {}]\nlet many: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]\n\
         let t: T = T {{ a: 1, w: [2, 3], p: &few[1] }}\nlet h: [u8; 4] @ $0301 = [1, 2, 3, 4]\nlet z: [u8; 9] @ $0400\n\
         let r: u16\nlet ones: [u8; 300] = [{}]\nfn main() {{ r = *t.p + C[2] + quick\n{END}",
        vec!["0"; 38].join(", "),
        vec!["1"; 300].join(", ")
    );
    let v = values(&source);
    assert_eq!((v("pad", 1), v("few", 6), v("r", 2), v("quick", 2)), (1, 5 << 16, 714, 700));
    assert_eq!((v("many", 4), v("t", 5), v("h", 4)), (0x0403_0201, 0x00_0300_0201, 0x0403_0201));
    assert_eq!((v("z", 7), v("ones", 4), v("ones+296", 4)), (0, 0x0101_0101, 0x0101_0101));
    // the C64 clears what comes after the program, and copies more than a few pages
    let v = values_on(
        &format!("let aa: [u8; 3000]\nlet bb: [u8; 2100] = [{}]\nlet s: u16\nfn main() {{ for i in 0..3000 {{ s += aa[i] as u16 }}\n{END}", vec!["3"; 2100].join(", ")),
        "c64",
    );
    assert_eq!(
        (v("s", 2), v("aa+2990", 4), v("bb", 4), v("bb+2096", 4), v("bb+2100", 1)),
        (0, 0, 0x0303_0303, 0x0303_0303, 0)
    );
}

#[test]
fn register_errors() {
    let e = |s: &str| errors(&format!("{s}\nfn main() {{ f()\n{END}"));
    assert_eq!(
        e("let r: u8\nfn f() { let a1: u8 in x = r\nlet b: u8 in x = r\nr = a1 + b }"),
        ["3:1 'b' (declared at t.ghoul:3) and 'a1' (declared at t.ghoul:2) are both in x, and needed at the same time here"]
    );
    assert_eq!(
        e("let r: u8\nfn g() { r = 0 }\nfn f() { let b: u8 in a = r\ng()\nr = b }"),
        ["4:1 this needs a, which holds 'b' (declared at t.ghoul:3)"]
    );
    assert_eq!(
        e("fn f() { let b: u8 in x = 4\nasm {\nLDA b\n} }"),
        ["3:5 'b' is in X and not in memory: write X here"]
    );
}

#[test]
fn region_errors() {
    let main = format!("fn main() {{ {END}");
    assert_eq!(
        errors(&format!("let v: [u8; 1000]\nlet w: [u16; 300]\nlet c: u8\n{main}")),
        ["1:5 the variables and the locals need 65 bytes more than there are for them on nes: the largest are \
          'v' with 1000, 'w' with 600, 'c' with 1"]
    );
    assert_eq!(
        errors(&format!("let v: [u8; 200] in zp\nlet w: [u8; 57] in zp\n{main}")),
        ["1:5 the variables in zero page need 57 bytes more than there are for them on nes: the largest are \
          'v' with 200, 'w' with 57"]
    );
    assert_eq!(
        errors(&format!(
            "let v: [u8; 255] in zp\nfn f(p: *u8) -> u8 {{ return *p }}\nfn main() {{ v[f(&v[1])] = 1\n{END}"
        )),
        ["2:4 zero page needs 2 bytes more than there are in it on nes, for pointers and what is `in zp`: the \
          largest there are 'v' with 255, 'p' of 'f' with 2"]
    );
    assert_eq!(
        errors_on(
            &format!("let v: [u8; 120]\nlet w: [u8; 10]\nfn f() {{ v[0] = 1 }}\nfn main() {{ f()\n{END}"),
            "atari2600"
        ),
        ["1:5 the variables, the locals and the stack need 4 bytes more than there are for them on atari2600: the \
          largest are 'v' with 120, 'w' with 10, 'the stack' with 2"
            .replace("'the stack'", "the stack")]
    );
    assert_eq!(
        errors(&format!(
            "const T: [u8; 16000] = asm {{ .fill 16000 }}\nconst U: [u8; 500] = asm {{ .fill 500 }}\n{main}"
        )),
        ["1:7 the constant data takes 16500 bytes, 122 more than there are on nes: the largest are 'T' with 16000, \
          'U' with 500"]
    );
    assert_eq!(
        errors(&format!("const T: [u8; 16370] = asm {{ .fill 16370 }}\nfn main() {{ *PPUCTRL = T[1]\n{END}"))[0],
        "1:1 the program goes past $FFF9: its largest data are 'T' with 16370"
    );
    assert_eq!(
        errors(&format!("const T: [u8; 4] @ $2000 = [1, 2, 3, 4]\nfn main() {{ *PPUCTRL = T[1]\n{END}")),
        ["1:7 'T' is outside the program's memory on nes, $C000 to $FFF9"]
    );
    assert_eq!(
        errors(&format!("const T: [u8; 4] in chr = [1, 2, 3, 4]\n{main}")),
        ["1:7 data in chr needs a tile ROM: add 'chr_roms: 1' to the cartridge block"]
    );
    assert_eq!(
        errors(&format!("cartridge {{ prg_roms: 4 }}\n{main}")),
        ["2:4 a Ghoul program has 1 or 2 'prg_roms', not 4"]
    );
}

/// The address each name has, for those of the compiler's own too.
fn addresses(source: &str, names: &[&str]) -> Vec<u16> {
    let built = build(source);
    names.iter().map(|n| built.symbol(n)).collect()
}

#[test]
fn functions_share_memory() {
    let handler = "interrupt nmi @ $FFFA { let n: u16 = m\nn += 300\nm = n }\ninterrupt irq @ $FFFE { let o: u16 = m\no *= o\nm = o }\n";
    let source = format!(
        "let m: u16\n{handler}\
         fn one(p: *u16) {{ let k: u16 = *p\n*p = k * k }}\nfn two(q: *u16) {{ *q += 2 }}\n\
         fn over(r: *u16) {{ one(r)\ntwo(r) }}\nfn main() {{ over(&m)\n{END}"
    );
    let a = addresses(&source, &["one_p", "two_q", "over_r", "math_a", "math_a_irq", "nmi_n", "irq_o"]);
    // these two never run together, but `over` goes on with its own
    assert_eq!(a[0], a[1]);
    let apart = [a[0], a[2], a[3], a[4], a[5], a[6]];
    for (i, x) in apart.iter().enumerate() {
        assert!(apart[..i].iter().all(|y| x.abs_diff(*y) >= 2), "{a:x?}");
    }
    let asm = build(&source).asm;
    assert!(asm.contains("JSR     multiply_16_irq") && asm.contains("JSR     multiply_16\n"), "{asm}");
}

#[test]
fn locals_that_do_not_fit_zero_page() {
    let v = values(&format!(
        "let z: [u8; 250] in zp\nlet r: u32\nfn f(s: u32) -> u32 {{ let b: [u32; 20]\nb[19] = 1\nlet t = s * 3\nlet u = s + 7\nlet v = s ^ t\n\
         for i in 0..20 {{ b[i] = s + i as u32\nt += b[i] * u\nv ^= t }}\nreturn t + u + v + b[19] }}\nfn main() {{ z[3] = 1\nr = f(3)\n{END}"
    ));
    let (s, mut t, u) = (3, 9, 10);
    let mut w = s ^ t;
    for i in 0..20 {
        t += (s + i) * u;
        w ^= t;
    }
    assert_eq!((v("r", 4), v("z", 4)), (t + u + w + s + 19, 1 << 24));
}

/// Zero page would come round at its end.
#[test]
fn indexes_over_the_end_of_zero_page() {
    let v = values(&format!(
        "let a2: [u8; 64] @ $00E0\nlet r: u8\nfn f(i: u8) {{ a2[i] = i\nr = a2[i] + a2[0] }}\nfn main() {{ f(40)\n{END}"
    ));
    assert_eq!((v("r", 1), v("a2+40", 1)), (40, 40));
}

#[test]
fn far_branches() {
    let turns: String = (0..40).map(|i| format!("a[{i}] += n\n")).collect();
    same(&format!(
        "let a: [u8; 40]\nfn f(n: u8) {{ if n > 2 {{\n{turns}}} else {{ a[0] = n }}\nwhile n > 0 {{ n -= 1\n{turns}}} }}\n\
         fn main() {{ f(1)\nf(3)\n{END}"
    ));
}

const STIR: &str = "let ticks: u16\nlet mixed: [u16; 4]\nlet r: u16\nlet w: [u16; 8]\n\
    fn stir(a1: u16, b1: u16, p: *u16, q: *u16) -> u16 { *p += b1\n*q ^= a1\nreturn a1 * b1 / 7 }\n\
    fn work(n: u16, p: *u16) -> u16 { let t: u16 = n\nfor i in 0..8 { p[i] += n * i as u16\nt = t * 5 + p[i] / 3\n\
    if t % 1000 > 500 { t -= p[i] } }\nreturn t }\n";

fn handler(vector: &str) -> String {
    format!(
        "{STIR}interrupt tick @ {vector} {{ ticks += 1\nfor i in 0..2 {{ mixed[i] = stir(mixed[i], mixed[2], &mixed[1], &mixed[3]) + ticks }} }}\n\
         fn main() {{ r = work(77, &w[0])\nr += work(3, &w[0])\n{END}"
    )
}

/// An interrupt after any instruction changes nothing but what the handler changes.
fn interrupt_anywhere(target: &str, vector: u16, pushed: bool) {
    let built = build_for(&handler(&format!("${vector:04X}")), target);
    let text = built.asm.split("\ntick:\n").nth(1).unwrap().split("\n\n").next().unwrap();
    assert!(["TAX", "TAY", "PLA", "RTI"].iter().all(|w| text.contains(w)), "it does not use every register\n{text}");
    assert_eq!(text.matches("PHA").count(), if pushed { 0 } else { 3 }, "{text}");
    let nmi = matches!(vector, 0x318 | 0xFFFA);
    let run = |at: Option<u64>| {
        let mut m = Machine::new(&built);
        let tick = built.symbol("tick").to_le_bytes();
        let hardware = if nmi { 0xFFFA } else { 0xFFFE };
        if target == "c64" {
            // what the KERNAL does before it goes through the vector
            let kernal: &[u8] = if pushed { &[0x48, 0x8A, 0x48, 0x98, 0x48, 0x6C] } else { &[0x6C] };
            let kernal = [kernal, &vector.to_le_bytes()].concat();
            m.board.memory[0xE000..0xE000 + kernal.len()].copy_from_slice(&kernal);
            let to = if vector < 0x400 { [0x00, 0xE0] } else { tick };
            m.board.memory[hardware..hardware + 2].copy_from_slice(&to);
            if vector < 0x400 {
                m.board.memory[vector as usize..][..2].copy_from_slice(&tick);
            }
        }
        m.cpu.p &= !4;
        m.start_of(built.symbol("main"));
        // the CPU takes interrupts from here on
        m.cpu.p &= !4;
        let s = m.cpu.s;
        let mut n = 0;
        loop {
            n += 1;
            let now = Some(n) == at;
            (m.board.nmi, m.board.irq) = (now && nmi, now && !nmi);
            let before = m.cpu.s;
            if now {
                // into the handler, and out of it
                while m.cpu.s == before || m.cpu.instr_pc() != built.symbol("tick") {
                    m.tick();
                    m.board.irq &= m.cpu.p & 4 == 0;
                }
                (m.board.nmi, m.board.irq) = (false, false);
            }
            let pc = m.step();
            if m.cpu.s == s && m.is_last(pc) {
                break;
            }
        }
        let get = |name: &str, len: usize| m.board.memory[built.symbol(name) as usize..][..len].to_vec();
        assert!(m.board.wild.is_none(), "${:X}", m.board.wild.unwrap());
        (n, get("ticks", 2)[0], [get("r", 2), get("w", 16)].concat())
    };
    let (len, ticks, expected) = run(None);
    assert_eq!(ticks, 0);
    // all of them take long; every seventh meets each instruction of the loops
    for at in (1..len).step_by(7) {
        let (_, ticks, results) = run(Some(at));
        assert_eq!(ticks, 1, "after instruction {at}");
        assert!(results == expected, "after instruction {at}\n{}", built.asm);
    }
}

#[test]
fn interrupts_anywhere_on_the_nes() {
    interrupt_anywhere("nes", 0xFFFA, false);
    interrupt_anywhere("nes", 0xFFFE, false);
}

#[test]
fn interrupts_anywhere_on_the_c64() {
    interrupt_anywhere("c64", 0x0314, true);
    interrupt_anywhere("c64", 0x0318, false);
}

#[test]
fn interrupts_anywhere_without_the_kernal() {
    interrupt_anywhere("c64", 0xFFFA, false);
    interrupt_anywhere("c64", 0xFFFE, false);
}

/// The bytes of `f`, and the cycles from its first instruction to its return.
fn cost(source: &str, call: &str) -> (u32, u64) {
    let built =
        build(&format!("{source}\nfn after() {{ }}\nfn main() {{ {call}\nasm {{ JSR after }}\nwhile true {{ }} }}"));
    let from = built.symbol("f");
    let mut m = Machine::new(&built);
    if !call.contains('f') {
        // for a handler
        m.start_of(built.symbol("main"));
        m.board.nmi = true;
    }
    while m.cpu.pc != from || m.cpu.instr_pc() != from {
        m.tick();
    }
    let (start, sp) = (m.clock, m.cpu.s);
    while m.cpu.s <= sp {
        m.step();
    }
    ((built.symbol("after") - from) as u32, m.clock - start)
}

/// A change here should be for the better, or worth it.
#[test]
fn bytes_and_cycles() {
    let update = "struct B { x: i16, y: i16, dx: i16, dy: i16 }\nlet a1: B\n\
                  fn f(b: *B) { b->x += b->dx\nb->y += b->dy\nif b->x >= 312 { b->dx = -b->dx } }";
    let sum = "let a1: [u16; 100]\nlet r: u16\nfn f() -> u16 { let s: u16 = 0\nfor e in a1 { s += *e }\nreturn s }";
    let long = "let r: u32\nfn f(a: u32, b: u32) -> u32 { return a + b - 1000000 }";
    let multiply = "let r: u16\nfn f(a: u16, b: u16) -> u16 { return a * b + 3 }";
    let handler = "let n: u16\nlet m: u16\ninterrupt f @ $FFFA { n += 1\nlet k = n\nif k & 7 == 0 { m = k * 4 } }";
    let costs = [
        cost(update, "f(&a1)"),
        cost(sum, "r = f()"),
        cost(long, "r = f(1, 2)"),
        cost(multiply, "r = f(5, 7)"),
        cost(handler, ""),
    ];
    assert_eq!(costs, [(115, 169), (56, 4636), (67, 102), (39, 215), (43, 44)]);
}

#[test]
fn chosen_instructions() {
    let t = |source: &str, expected: &str| assert_eq!(code(source), expected.replace("; ", "\n"), "\n{source}");
    t("let n: u8\nfn f() { n += 1\nn -= 1\nn <<= 1 }", "INC n; DEC n; ASL n; RTS");
    t("let n: u16\nfn f() { n += 1 }", "INC n; BNE .L1; INC n+1; .L1:; RTS");
    t("let n: u16\nfn f() { n -= 1 }", "LDA n; SEC; SBC #1; STA n; LDA n+1; SBC #0; STA n+1; RTS");
    t(
        "let n: u32\nfn f(a: u32) { n += a }",
        "LDA n; CLC; ADC f_a; STA n; LDA n+1; ADC f_a+1; STA n+1; LDA n+2; ADC f_a+2; STA n+2; \
         LDA n+3; ADC f_a+3; STA n+3; RTS",
    );
    t("fn f(p: *u8) { *p += 1 }", "LDY #0; LDA (f_p),Y; CLC; ADC #1; LDX #0; STA (f_p,X); RTS");
    t("let n: u8 @ $0300\nfn f() { n += 1 }", "LDA n; CLC; ADC #1; STA n; RTS");
    t("let z: u8 in zp\nfn f() { z = z & 0x0F | 0x40 }", "LDA z; AND #$0F; ORA #$40; STA z; RTS");
    t("let c: [u8; 16]\nfn f(i: u8, v: u8) { c[i] = v\nc[i + 1] = v }", "TAY; TXA; STA c,Y; INY; STA c,Y; RTS");
    t(
        "let c: [u16; 16]\nfn f(i: u8) -> u16 { return c[i] }",
        "ASL; TAX; LDA c,X; STA f_t2; LDA c+1,X; STA f_t2+1; LDA f_t2; LDX f_t2+1; RTS",
    );
    t("struct B { x: u8, y: u8 }\nlet bs: [B; 8]\nfn f(i: u8) { bs[i].y = 3 }", "ASL; TAX; LDA #3; STA bs+1,X; RTS");
    t(
        "struct B { x: i16, y: i16, dx: i16 }\nfn f(b: *B) { b->x += b->dx }",
        "LDY #4; LDA (f_b),Y; STA f_t1; INY; LDA (f_b),Y; STA f_t1+1; LDY #0; LDA (f_b),Y; CLC; \
         ADC f_t1; STA f_t3; INY; LDA (f_b),Y; ADC f_t1+1; STA f_t3+1; LDA f_t3; DEY; STA (f_b),Y; \
         LDA f_t3+1; INY; STA (f_b),Y; RTS",
    );
    t("fn f(p: *u8, v: u8) { for i in 0..64 { p[i] = v } }", "LDY #0; .L1:; STA (f_p),Y; INY; CPY #$40; BNE .L1; RTS");
    t(
        "let a1: [u8; 40]\nfn f() -> u16 { let s: u16 = 0\nfor i in 0..40 { s += a1[i] as u16 }\nreturn s }",
        "LDA #0; STA f_s+1; TAX; .L1:; CLC; ADC a1,X; BCC .L2; INC f_s+1; .L2:; INX; CPX #$28; \
         BNE .L1; LDX f_s+1; RTS",
    );
    t(
        "let a1: [u16; 9]\nfn f() -> u16 { let s: u16 = 0\nfor e in a1 { s += *e }\nreturn s }",
        "LDA #0; STA f_s; STA f_s+1; LDA #<a1; STA f_e; LDA #>a1; STA f_e+1; .L1:; LDA f_s; CLC; \
         LDY #0; ADC (f_e),Y; STA f_s; LDA f_s+1; INY; ADC (f_e),Y; STA f_s+1; LDA f_e; CLC; ADC #2; \
         STA f_e; BCC .L2; INC f_e+1; .L2:; CMP #<(a1+18); BNE .L1; LDA f_e+1; CMP #>(a1+18); BNE .L1; \
         LDA f_s; LDX f_s+1; RTS",
    );
    t(
        "let c: [u8; 16]\nlet d: [u8; 16]\nfn f() { c = d }",
        "LDY #0; .L1:; LDA d,Y; STA c,Y; INY; CPY #$10; BNE .L1; RTS",
    );
    t("fn f() { while *PPUSTATUS & 0x80 == 0 { } }", ".L1:; LDA PPUSTATUS; BPL .L1; RTS");
    t("let t: u8\nfn f() { let now = t\nwhile t == now { } }", "LDX t; .L1:; CPX t; BEQ .L1; RTS");
    t(
        "let n: u16\nfn f() { if n & 0x10 != 0 { n = 0 } }",
        "LDA n; AND #$10; STA f_t1; LDX n+1; LDA f_t1; BEQ .L1; LDA #0; STA n; STA n+1; .L1:; RTS",
    );
    t(
        "let n: u16\nfn f() { if n >= 1000 { n = 0 } }",
        "LDA n; CMP #$E8; LDA n+1; SBC #3; BCC .L1; LDA #0; STA n; STA n+1; .L1:; RTS",
    );
    t("let n: i16\nfn f() { if n < 0 { n = 0 } }", "LDX n; LDA n+1; BPL .L1; LDA #0; STA n; STA n+1; .L1:; RTS");
    t(
        "let n: i16\nlet m: i16\nfn f() { if n < m { n = m } }",
        "LDA n; STA f_t0; LDA n+1; STA f_t0+1; LDA f_t0; CMP m; LDA f_t0+1; SBC m+1; BVC .L1; \
         EOR #$80; .L1:; BPL .L2; LDA m; LDX m+1; STA n; STX n+1; .L2:; RTS",
    );
    t("fn f(a: u8, b: u8) -> bool { return a < b }", "STX f_b; CMP f_b; LDA #0; ROL; EOR #1; RTS");
    t(
        "fn f(a: i8, b: i8) -> u8 { if a < b { return 1 }\nreturn 2 }",
        "STX f_b; SEC; SBC f_b; BVC .L1; EOR #$80; .L1:; BPL .L2; LDA #1; RTS; .L2:; LDA #2; RTS",
    );
    t("fn f(a: u8) -> u8 { return a * 10 }", "STA f_a; ASL; ASL; CLC; ADC f_a; ASL; RTS");
    t("fn f(a: u8, b: u8) -> u8 { return a * b }", "STA math_a; STX math_b; JMP multiply_8");
    t(
        "fn f(a: i16) -> i16 { return a / 10 }",
        "LDA f_a; STA math_a; LDA f_a+1; STA math_a+1; LDA #$0A; STA math_b; LDA #0; STA math_b+1; \
         JSR divide_i16; LDA math_a; STA f_a; LDA math_a+1; STA f_a+1; LDA f_a; LDX f_a+1; RTS",
    );
    t(
        "fn f(a: u16) -> u16 { return a >> 8 | a << 12 }",
        "LDA f_a+1; STA f_t3; LDA f_a; ASL; ASL; ASL; ASL; STA f_a+1; LDA #0; ORA f_a+1; STA f_t3+1; \
         LDA f_t3; LDX f_t3+1; RTS",
    );
    t(
        "fn f(a: i16) -> i16 { return a >> 3 }",
        "LDA f_a+1; CMP #$80; ROR; ROR f_a; CMP #$80; ROR; ROR f_a; CMP #$80; ROR; ROR f_a; STA f_a+1; \
         LDA f_a; LDX f_a+1; RTS",
    );
    t(
        "fn f(a: u8, n: u8) -> u8 { return a << (n & 7) }",
        "STA f_a; TXA; AND #7; TAX; LDA f_a; CPX #0; BEQ .L2; .L1:; ASL; DEX; BNE .L1; .L2:; RTS",
    );
    t(
        "fn f(a: i8) -> i16 { return a as i16 }",
        "STA f_a; ASL; LDA #0; ADC #$FF; EOR #$FF; STA f_a+1; LDA f_a; LDX f_a+1; RTS",
    );
    t(
        "let t: u8\nfn g(a: u8, b: u8) { t = a - b }\nfn f(a: u8, b: u8) { g(b, a)\ng(a, b) }",
        "STX f_b; TAY; TAX; LDA f_b; JSR g; LDX f_b; TYA; JMP g",
    );
    t("fn f(i: u8 in x, v: u8 in a) { let c: *u8 = $0300\nc[i] = v }", "STA $0300,X; RTS");
}
