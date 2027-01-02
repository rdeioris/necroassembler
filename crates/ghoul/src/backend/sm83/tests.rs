//! Compiled programs, run on an SM83 with a cartridge of 32 KB and the Game Boy's memory, against `eval`.

use crate::eval::{self, Access};
use crate::ir_tests::random;
use necro_vm::sm83::{Bus, Cpu};
use necroassembler::source::NoFs;

struct Board {
    memory: Vec<u8>,
    /// Reads and writes in these addresses: write, address, value.
    log: Vec<(bool, u32, u8)>,
    logged: std::ops::Range<u32>,
    wild: Option<u16>,
}

impl Bus for Board {
    fn read(&mut self, at: u16) -> u8 {
        if (0x8000..0xC000).contains(&at) || (0xE000..0xFF00).contains(&at) {
            self.wild.get_or_insert(at);
        }
        let v = self.memory[at as usize];
        if self.logged.contains(&(at as u32)) {
            self.log.push((false, at as u32, v));
        }
        v
    }
    fn write(&mut self, at: u16, v: u8) {
        if at < 0xC000 || (0xE000..0xFF00).contains(&at) {
            self.wild.get_or_insert(at);
        }
        if self.logged.contains(&(at as u32)) {
            self.log.push((true, at as u32, v));
        }
        self.memory[at as usize] = v;
    }
}

struct Built {
    asm: String,
    bytes: Vec<u8>,
    symbols: Vec<(String, i64)>,
}

impl Built {
    fn symbol(&self, name: &str) -> u16 {
        let (name, offset) = name.split_once('+').unwrap_or((name, "0"));
        let s = self.symbols.iter().find(|s| s.0 == name);
        s.unwrap_or_else(|| panic!("no '{name}' in\n{}", self.asm)).1 as u16 + offset.parse::<u16>().unwrap()
    }
}

fn build(source: &str) -> Built {
    let c = crate::compile("t.ghoul", source, "gameboy", &[], &NoFs)
        .unwrap_or_else(|f| panic!("{source}\n{:?}", f.diagnostics.iter().map(|d| d.to_string()).collect::<Vec<_>>()));
    let o = necroassembler::assemble_str(&c.asm, "gameboy", &NoFs)
        .unwrap_or_else(|f| panic!("{}\n{}", numbered(&c.asm), f.render()));
    assert!(o.warnings.is_empty(), "{}\n{:?}", numbered(&c.asm), o.warnings);
    Built { asm: c.asm, bytes: o.bytes, symbols: o.symbols }
}

fn numbered(s: &str) -> String {
    s.lines().enumerate().map(|(i, l)| format!("{:4} {l}\n", i + 1)).collect()
}

struct Machine {
    cpu: Cpu,
    board: Board,
}

impl Machine {
    fn new(built: &Built) -> Machine {
        // memory is not clear when a machine starts
        let mut memory = vec![0xA5; 0x1_0000];
        memory[..0x8000].copy_from_slice(&built.bytes[..0x8000]);
        let board = Board { memory, log: Vec::new(), logged: 0..0, wild: None };
        let mut cpu = Cpu::new();
        cpu.r = [0xA5; 8];
        cpu.pc = built.symbol("reset");
        Machine { cpu, board }
    }

    /// Runs one instruction, and gives its address.
    fn step(&mut self) -> u16 {
        let pc = self.cpu.pc;
        self.cpu.step(&mut self.board);
        assert!(self.cpu.cycles < 40_000_000, "goes on for too long");
        pc
    }

    /// True if the instruction there is a loop of its own.
    fn is_last(&self, at: u16) -> bool {
        self.board.memory[at as usize..][..2] == [0x18, 0xFE]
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
    let p = match crate::check("t.ghoul", source, "gameboy", &[], &NoFs) {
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
    m.board.logged = 0xC000..sizes.max().unwrap_or(0xC000);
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
    if let Err(e) = same_accesses(&m.board.log, &expected.accesses, m.board.logged.clone()) {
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

/// Runs a program to its last loop, and gives the bytes of its variables.
fn values(source: &str) -> impl Fn(&str, u32) -> i64 {
    let built = build(source);
    let mut m = Machine::new(&built);
    m.finish().unwrap_or_else(|e| panic!("{e}\n{}", built.asm));
    move |name, bytes| {
        let at = built.symbol(name) as usize;
        m.board.memory[at..at + bytes as usize].iter().rev().fold(0, |v, b| v << 8 | *b as i64)
    }
}

fn errors(source: &str) -> Vec<String> {
    let list = match crate::compile("t.ghoul", source, "gameboy", &[], &NoFs) {
        Ok(c) => match necroassembler::assemble_str(&c.asm, "gameboy", &NoFs) {
            Ok(_) => panic!("no error in\n{}", c.asm),
            Err(f) => f.diagnostics,
        },
        Err(f) => f.diagnostics,
    };
    list.iter().map(|d| format!("{}:{} {}", d.span.line, d.span.col, d.message)).collect()
}

/// The instructions of `f`, one a line.
fn code(source: &str) -> String {
    let source = format!("{source}\nlet zz: u8\nfn main() {{ if zz != 0 {{ asm {{ CALL f }} }}\nwhile true {{ }} }}");
    let asm = build(&source).asm;
    let lines = asm.lines().skip_while(|l| *l != "f:").skip(1);
    let lines =
        lines.take_while(|l| l.starts_with([' ', '.', ';'])).filter(|l| !l.starts_with(';') && !l.contains(".srcline"));
    let words = lines.map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
    words.collect::<Vec<_>>().join("\n")
}

const END: &str = "while true { } }";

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
}

#[test]
fn far_jumps() {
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

#[test]
fn asm_blocks() {
    let v = values(&format!(
        "const STEP: u8 = 100\nconst BIG: u16 = 1000\nlet r: u16\nlet n: u8\nfn one() -> u8 {{ return 1 }}\n\
         fn main() {{ let v: u8 = 5\nlet sum: u16\nlet p: *u8 = &n\nlet buf: [u8; 3]\n\
         asm {{\nLD A,(v)\nADD A,<BIG\nLD (sum),A\nLD A,>BIG\nADC A,0\nLD (sum+1),A\nLD HL,v\n.a: DEC (HL)\nJR NZ,.a\n\
         LD HL,p\nLD A,(HL+)\nLD H,(HL)\nLD L,A\nLD (HL),STEP\nLD A,STEP\nLD (buf+2),A\n}}\n\
         r = sum + v as u16 + one() as u16 + buf[2] as u16\n\
         asm {{\n.a: LD HL,n\nINC (HL)\nLD A,(HL)\nAND 7\nJR NZ,.a\nLD HL,v\nINC (HL)\n}}\nr += v as u16\n{END}"
    ));
    assert_eq!((v("r", 2), v("n", 1)), (1107, 104));
}

/// A function that `asm` calls uses other memory than the locals around it.
#[test]
fn asm_calls() {
    let v = values(&format!(
        "let r: u16\nlet list: [u8; 4] = [1, 2, 3, 4]\n\
         fn total(p: *u8, n: u8) -> u8 {{ let s: u8 = 0\nfor i in 0..n {{ s += p[i] * 3 }}\nreturn s }}\n\
         fn all() {{ r += total(&list[0], 4) as u16 }}\n\
         fn main() {{ let v: u16 = 500\nlet w: u8 = 7\nasm {{\nLD HL,w\nINC (HL)\nCALL all\nCALL all\nLD HL,v\nINC (HL)\n}}\n\
         r += v + w as u16\n{END}"
    ));
    assert_eq!(v("r", 2), 60 + 501 + 8);
}

#[test]
fn pinned_registers() {
    let v = values(&format!(
        "let r: u16\nlet s: [u8; 4] = [1, 2, 3, 4]\n\
         fn put(t: u8 in b, col: u8 in e) -> u8 in c {{ s[col] = t\nreturn col + 5 }}\n\
         fn mix(a1: u8 in d, b1: u8, c1: u8, d1: u8) -> u8 {{ return a1 * 2 + b1 * 3 + c1 * 5 + d1 * 7 }}\n\
         fn twice(p: *u8 in de) -> u16 in bc {{ return p[0] as u16 * 2 }}\n\
         fn main() {{ if true {{ let i: u8 in c = 2\ns[i] = 9\nr = s[i] as u16 }}\n\
         r += put(77, 1) as u16\nr += mix(1, 2, 3, 4) as u16\n\
         let k: u8 in b = 3\nasm {{\nINC B\nLD E,A\n}}\nr += k as u16\n\
         asm {{\nLD B,55\nLD E,3\nCALL put\nLD A,(r)\nADD A,C\nLD (r),A\nLD DE,s\nCALL twice\nLD A,(r)\nADD A,C\nLD (r),A\n}}\n{END}"
    ));
    assert_eq!((v("r", 2), v("s", 4)), (9 + 6 + 2 + 6 + 15 + 28 + 4 + 8 + 2, 0x3709_4D01));
}

#[test]
fn large_indexes() {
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
         let t: T = T {{ a: 1, w: [2, 3], p: &few[1] }}\nlet fixed: [u8; 4] @ $D301 = [1, 2, 3, 4]\nlet clear: [u8; 9] @ $D400\n\
         let r: u16\nlet ones: [u8; 300] = [{}]\nlet none: [u8; 700]\nfn main() {{ r = *t.p + C[2] + quick\n{END}",
        vec!["0"; 38].join(", "),
        vec!["1"; 300].join(", ")
    );
    let v = values(&source);
    assert_eq!((v("pad", 1), v("few", 6), v("r", 2), v("quick", 2)), (1, 5 << 16, 714, 700));
    assert_eq!((v("many", 4), v("t", 5), v("fixed", 4)), (0x0403_0201, 0x00_0300_0201, 0x0403_0201));
    assert_eq!((v("clear", 7), v("ones", 4), v("ones+296", 4)), (0, 0x0101_0101, 0x0101_0101));
    assert_eq!((v("none", 7), v("none+693", 7)), (0, 0));
    let built = build(&source);
    assert!(built.symbol("quick") >= 0xFF80);
    assert!(built.asm.contains("LDH     (quick),A"), "{}", built.asm);
}

#[test]
fn register_errors() {
    let e = |s: &str| errors(&format!("{s}\nfn main() {{ f()\n{END}"));
    assert_eq!(
        e("let r: u8\nfn f() { let a1: u8 in c = r\nlet b1: u8 in c = r\nr = a1 + b1 }"),
        ["3:1 'b1' (declared at t.ghoul:3) and 'a1' (declared at t.ghoul:2) are both in c, and needed at the same time here"]
    );
    assert_eq!(e("fn f() { let b1: u8 in bc = 4 }"), ["1:24 a value of type u8 can't be in bc"]);
    assert_eq!(
        e("fn f() { let b1: u8 in a = 4 }"),
        ["1:24 'a' is not a register a value can be in: they are b, c, d, e, bc and de"]
    );
    assert_eq!(
        e("fn f() { let v: u8 in d = 4\nasm {\nLD A,(v)\n} }"),
        ["3:7 'v' is in D and not in memory: write D here"]
    );
}

#[test]
fn region_errors() {
    let main = format!("fn main() {{ {END}");
    assert_eq!(
        errors(&format!("let v: [u8; 8000]\nlet w: [u16; 300]\nlet c: u8\n{main}")),
        ["1:5 the variables and the locals need 473 bytes more than there are for them on gameboy: the largest are \
          'v' with 8000, 'w' with 600, 'c' with 1"]
    );
    assert_eq!(
        errors(&format!("const T: [u8; 32700] = asm {{ .fill 32700 }}\n{main}")),
        ["1:7 the constant data takes 32700 bytes, 268 more than there are on gameboy: the largest are 'T' with 32700"]
    );
    assert_eq!(
        errors(&format!("const T: [u8; 32430] = asm {{ .fill 32430 }}\nlet r: u8\nfn main() {{ r = T[1]\n{END}"))[0],
        "1:1 the program goes past $7FFF: its largest data are 'T' with 32430"
    );
    assert_eq!(
        errors(&format!("const T: [u8; 4] @ $0100 = [1, 2, 3, 4]\n{main}")),
        ["1:7 'T' is outside the program's memory on gameboy, $0150 to $7FFF"]
    );
}

#[test]
fn banks() {
    let main = format!("fn main() {{ {END}");
    let source = "cartridge { type: $19 }\nconst ROM_BANK: *u8 = $2000\nconst A1: [u8; 3] in bank(2) = [1, 2, 3]\n\
                  const SECOND: u8 = 2\nconst B1: [u8; 2] in bank(SECOND) = [4, 5]\nconst C1: [u8; 2] in bank(4) = [6, 7]\n\
                  const HERE: [u8; 2] = [8, 9]\nlet r: u8\n";
    let built = build(&format!("{source}fn main() {{ *ROM_BANK = 2\nr = B1[1] + HERE[0]\n{END}"));
    // with the program's bank a power of two
    assert_eq!(built.bytes.len(), 8 * 0x4000);
    assert_eq!(built.bytes[0x147..0x149], [0x19, 2]);
    assert_eq!(built.bytes[0x8000..0x8005], [1, 2, 3, 4, 5]);
    assert_eq!(built.bytes[0x1_0000..0x1_0002], [6, 7]);
    assert_eq!((built.symbol("B1"), built.symbol("C1")), (0x4003, 0x4000));
    assert!(built.symbol("HERE") < 0x4000);

    let e = |c: &str| errors(&format!("{c}\n{main}"));
    assert_eq!(
        e("const A1: [u8; 1] in bank(1) = [1]"),
        ["1:7 data in a bank needs a cartridge that can switch them: say which with 'type' in the cartridge block, \
          as in 'type: $19'"]
    );
    assert_eq!(e("const A1: [u8; 1] in bank(0) = [1]"), ["1:27 a bank is a number from 1 to 511"]);
    assert_eq!(
        e("const A1: [u8; 1] in bank = [1]")[0],
        "1:27 expected the bank's number, as in 'in bank(2)', found '='"
    );
    assert_eq!(
        e("const A1: [u8; 20000] in bank(1) = asm { .fill 20000 }"),
        ["1:7 'A1' takes 20000 bytes, and a bank has 16384"]
    );
    assert_eq!(
        e("cartridge { type: $19 }\nconst A1: [u8; 9000] in bank(1) = asm { .fill 9000 }\n\
           const B1: [u8; 9000] in bank(1) = asm { .fill 9000 }"),
        ["3:7 the data in bank 1 takes 18000 bytes, 1616 more than there are on gameboy: the largest are 'A1' with \
          9000, 'B1' with 9000"]
    );
    assert_eq!(e("let v: u8 in bank(1)"), ["1:14 a variable can't be placed in 'bank'"]);
}

#[test]
fn other_machines_have_no_banks() {
    let source = format!("const A1: [u8; 1] in bank(1) = [1]\nfn main() {{ {END}");
    let e = crate::compile("t.ghoul", &source, "nes", &[], &NoFs).unwrap_err();
    assert_eq!(e.diagnostics[0].message, "only the Game Boy has a cartridge with banks for 'bank' to name");
}

fn handler(vector: &str) -> String {
    format!(
        "{STIR}interrupt tick @ {vector} {{ ticks += 1\nfor i in 0..2 {{ mixed[i] = stir(mixed[i], mixed[2], &mixed[1], &mixed[3]) + ticks }} }}\n\
         fn main() {{ r = work(77, &w[0])\nr += work(3, &w[0])\n{END}"
    )
}

/// An interrupt after any instruction changes nothing but what the handler changes.
#[test]
fn interrupts_anywhere() {
    for vector in [0x40u16, 0x48, 0x50, 0x58, 0x60] {
        let built = build(&handler(&format!("${vector:02X}")));
        let text = built.asm.split("\ntick:\n").nth(1).unwrap().split("\n\n").next().unwrap();
        assert_eq!(text.matches("PUSH    AF").count(), 1, "{text}");
        assert!(text.contains("RETI") && !text.contains("RET\n"), "{text}");
        let run = |at: Option<u64>| {
            let mut m = Machine::new(&built);
            m.start_of(built.symbol("main"));
            let sp = m.cpu.sp;
            let mut n = 0;
            loop {
                n += 1;
                if Some(n) == at {
                    m.cpu.ime = true;
                    m.cpu.interrupt(&mut m.board, vector);
                }
                let pc = m.step();
                if m.cpu.sp == sp && m.is_last(pc) {
                    break;
                }
            }
            let get = |name: &str, len: usize| m.board.memory[built.symbol(name) as usize..][..len].to_vec();
            assert!(m.board.wild.is_none(), "${:X}", m.board.wild.unwrap());
            (n, get("ticks", 2)[0], [get("r", 2), get("w", 16)].concat())
        };
        let (len, ticks, expected) = run(None);
        assert_eq!(ticks, 0);
        for at in (1 + vector as u64 % 7..len).step_by(7) {
            let (_, ticks, results) = run(Some(at));
            assert_eq!(ticks, 1, "after instruction {at}");
            assert!(results == expected, "after instruction {at}\n{}", built.asm);
        }
    }
}

#[test]
fn interrupts_without_a_handler() {
    let built = build(&format!("interrupt tick @ $50 {{ asm {{ NOP }} }}\nfn main() {{ {END}"));
    let unused = built.symbol("unused_interrupt").to_le_bytes();
    for at in [0x40, 0x48, 0x58, 0x60] {
        assert_eq!(built.bytes[at..at + 3], [0xC3, unused[0], unused[1]]);
    }
    assert_eq!(built.bytes[built.symbol("unused_interrupt") as usize..][..2], [0x18, 0xFE]);
    let tick = built.symbol("tick").to_le_bytes();
    assert_eq!(built.bytes[0x50..0x53], [0xC3, tick[0], tick[1]]);
}

/// The bytes of `f`, and the machine cycles from its first instruction to its return.
fn cost(source: &str, call: &str) -> (u32, u64) {
    let built =
        build(&format!("{source}\nfn after() {{ }}\nfn main() {{ {call}\nasm {{ CALL after }}\nwhile true {{ }} }}"));
    let from = built.symbol("f");
    let mut m = Machine::new(&built);
    if !call.contains('f') {
        // for a handler
        m.start_of(built.symbol("main"));
        m.cpu.ime = true;
        m.cpu.interrupt(&mut m.board, from);
    }
    m.start_of(from);
    let (start, sp) = (m.cpu.cycles, m.cpu.sp);
    while m.cpu.sp <= sp {
        m.step();
    }
    ((built.symbol("after") - from) as u32, m.cpu.cycles - start)
}

/// A change here should be for the better, or worth it.
#[test]
fn bytes_and_cycles() {
    let update = "struct B { x: i16, y: i16, dx: i16, dy: i16 }\nlet a1: B\n\
                  fn f(b1: *B) { b1->x += b1->dx\nb1->y += b1->dy\nif b1->x >= 312 { b1->dx = -b1->dx } }";
    let sum = "let a1: [u16; 100]\nlet r: u16\nfn f() -> u16 { let s: u16 = 0\nfor i in a1 { s += *i }\nreturn s }";
    let long = "let r: u32\nfn f(a1: u32, b1: u32) -> u32 { return a1 + b1 - 1000000 }";
    let multiply = "let r: u16\nfn f(a1: u16, b1: u16) -> u16 { return a1 * b1 + 3 }";
    let handler = "let n: u16\nlet m: u16\ninterrupt f @ $40 { n += 1\nlet k = n\nif k & 7 == 0 { m = k * 4 } }";
    let costs = [
        cost(update, "f(&a1)"),
        cost(sum, "r = f()"),
        cost(long, "r = f(1, 2)"),
        cost(multiply, "r = f(5, 7)"),
        cost(handler, ""),
    ];
    assert_eq!(costs, [(67, 77), (29, 2611), (67, 101), (11, 123), (39, 54)]);
}

#[test]
fn chosen_instructions() {
    let t = |source: &str, expected: &str| assert_eq!(code(source), expected.replace("; ", "\n"), "\n{source}");
    t(
        "let n: u8\nfn f() { n += 1\nn -= 1\nn <<= 1 }",
        "LD HL,n; INC (HL); DEC (HL); LD A,(HL); ADD A,A; LD (HL),A; RET",
    );
    t("let n: u16\nfn f() { n += 1 }", "LD HL,n; LD A,(HL); ADD A,1; LD (HL+),A; LD A,(HL); ADC A,0; LD (HL),A; RET");
    t(
        "let n: u16\nfn f() { n -= 300 }",
        "LD HL,n; LD A,(HL); ADD A,$D4; LD (HL+),A; LD A,(HL); ADC A,$FE; LD (HL),A; RET",
    );
    t(
        "let n: u32\nfn f(x: u32) { n += x }",
        "LD HL,n; LDH A,(f_x); ADD A,(HL); LD (HL+),A; LDH A,(f_x+1); ADC A,(HL); LD (HL+),A; \
         LDH A,(f_x+2); ADC A,(HL); LD (HL+),A; LDH A,(f_x+3); ADC A,(HL); LD (HL),A; RET",
    );
    t("fn f(p: *u8) { *p += 1 }", "LD L,C; LD H,B; INC (HL); RET");
    t("let n: u8 @ $C300\nfn f() { n += 1 }", "LD HL,n; INC (HL); RET");
    t("let k: u8 in zp\nfn f() { k = k & 0x0F | 0x40 }", "LDH A,(k); AND $0F; OR $40; LDH (k),A; RET");
    t("let k: u8\nfn f() { k |= 0x40\nk &= 0x7F }", "LD HL,k; SET 6,(HL); RES 7,(HL); RET");
    t(
        "let q: [u8; 16]\nfn f(i: u8, v: u8) { q[i] = v\nq[i + 1] = v }",
        "LD A,D; ADD A,<q; LD L,A; ADC A,>q; SUB L; LD H,A; LD (HL),E; INC D; LD A,D; ADD A,<q; LD L,A; \
         ADC A,>q; SUB L; LD H,A; LD (HL),E; RET",
    );
    t(
        "let q: [u16; 16]\nfn f(i: u8) -> u16 { return q[i] }",
        "LD A,D; ADD A,A; ADD A,<q; LD L,A; ADC A,>q; SUB L; LD H,A; LD A,(HL+); LD H,(HL); LD L,A; RET",
    );
    t(
        "struct B { x: u8, y: u8 }\nlet bs: [B; 8]\nfn f(i: u8) { bs[i].y = 3 }",
        "LD A,D; ADD A,A; ADD A,<(bs+1); LD L,A; ADC A,>(bs+1); SUB L; LD H,A; LD (HL),3; RET",
    );
    t(
        "struct B { x: i16, y: i16, dx: i16 }\nfn f(s: *B) { s->x += s->dx }",
        "LD HL,4; ADD HL,BC; LD E,(HL); INC HL; LD D,(HL); LD L,C; LD H,B; LD A,(HL); ADD A,E; \
         LD (HL+),A; LD A,(HL); ADC A,D; LD (HL),A; RET",
    );
    t(
        "fn f(p: *u8, v: u8) { for i in 0..64 { p[i] = v } }",
        "LD D,0; .L1:; LD L,C; LD H,B; LD A,D; ADD A,L; LD L,A; ADC A,H; SUB L; LD H,A; LD (HL),E; \
         INC D; LD A,D; CP $40; JR NZ,.L1; RET",
    );
    t(
        "let a1: [u8; 40]\nfn f() -> u16 { let s: u16 = 0\nfor i in 0..40 { s += a1[i] as u16 }\nreturn s }",
        "LD BC,0; LD D,B; .L1:; LD A,D; ADD A,<a1; LD L,A; ADC A,>a1; SUB L; LD H,A; LD L,(HL); LD H,0; \
         ADD HL,BC; LD C,L; LD B,H; INC D; LD A,D; CP $28; JR NZ,.L1; RET",
    );
    t(
        "let a1: [u16; 9]\nfn f() -> u16 { let s: u16 = 0\nfor i in a1 { s += *i }\nreturn s }",
        "LD DE,0; LD BC,a1; .L1:; LD L,C; LD H,B; LD A,(HL+); LD H,(HL); LD L,A; ADD HL,DE; LD E,L; \
         LD D,H; INC BC; INC BC; LD A,C; XOR <(a1+18); LD L,A; LD A,B; XOR >(a1+18); OR L; JR NZ,.L1; \
         LD L,E; LD H,D; RET",
    );
    t("let q: [u8; 16]\nlet r: [u8; 16]\nfn f() { q = r }", "LD HL,r; LD DE,q; LD BC,$0110; JP copy_bytes");
    t("fn f() { while *LY != 144 { } }", ".L1:; LDH A,(LY); CP $90; JR NZ,.L1; RET");
    t("fn f() { while *STAT & 3 != 0 { } }", ".L1:; LDH A,(STAT); AND 3; JR NZ,.L1; RET");
    t("let t: u8\nfn f() { let now = t\nwhile t == now { } }", "LD A,(t); LD E,A; .L1:; LD A,(t); CP E; JR Z,.L1; RET");
    t(
        "let n: u16\nfn f() { if n & 0x10 != 0 { n = 0 } }",
        "LD HL,n; LD C,(HL); INC HL; LD B,(HL); BIT 4,C; RET Z; DEC HL; XOR A; LD (HL+),A; LD (HL),A; \
         RET",
    );
    t(
        "let n: u16\nfn f() { if n >= 1000 { n = 0 } }",
        "LD HL,n; LD C,(HL); INC HL; LD B,(HL); LD A,C; SUB $E8; LD A,B; SBC A,3; RET C; DEC HL; XOR A; \
         LD (HL+),A; LD (HL),A; RET",
    );
    t(
        "let n: i16\nfn f() { if n < 0 { n = 0 } }",
        "LD HL,n; LD C,(HL); INC HL; LD B,(HL); BIT 7,B; RET Z; DEC HL; XOR A; LD (HL+),A; LD (HL),A; \
         RET",
    );
    t(
        "let n: i16\nlet m: i16\nfn f() { if n < m { n = m } }",
        "LD HL,n; LD C,(HL); INC HL; LD B,(HL); LD HL,m; LD E,(HL); INC HL; LD D,(HL); LD A,C; SUB E; \
         LD A,B; SBC A,D; RRA; XOR B; XOR D; ADD A,A; RET NC; DEC HL; LD C,(HL); INC HL; LD B,(HL); \
         LD HL,n; LD (HL),C; INC HL; LD (HL),B; RET",
    );
    t("fn f(x: u8, y: u8) -> bool { return x < y }", "LD A,D; CP E; LD A,0; RLA; RET");
    t("fn f(x: u8, y: u8) -> bool { return x == y }", "LD A,D; CP E; LD A,1; JR Z,.L1; XOR A; .L1:; RET");
    t(
        "fn f(x: i8, y: i8) -> u8 { if x < y { return 1 }\nreturn 2 }",
        "LD A,E; XOR $80; LD L,A; LD A,D; XOR $80; CP L; JR NC,.L1; LD A,1; RET; .L1:; LD A,2; RET",
    );
    t("fn f(x: u8) -> u8 { return x * 10 }", "LD A,D; ADD A,A; ADD A,A; ADD A,D; ADD A,A; RET");
    t("fn f(x: u8, y: u8) -> u8 { return x * y }", "LD H,D; LD L,E; JP multiply_8");
    t("fn f(x: i16) -> i16 { return x / 10 }", "LD L,C; LD H,B; LD DE,$A; JP divide_i16");
    t(
        "fn f(x: u16) -> u16 { return x >> 8 | x << 12 }",
        "LD L,B; LD H,0; LD E,L; LD D,H; LD A,C; SWAP A; AND $F0; LD H,A; LD L,D; LD C,L; LD B,H; \
         LD A,E; OR C; LD E,A; LD A,D; OR B; LD D,A; LD L,E; LD H,D; RET",
    );
    t(
        "fn f(x: i16) -> i16 { return x >> 3 }",
        "LD L,C; LD H,B; LD A,L; SRA H; RRA; SRA H; RRA; SRA H; RRA; LD L,A; RET",
    );
    t(
        "fn f(x: u16) -> u16 { return x >> 6 }",
        "LD L,C; LD H,B; XOR A; ADD HL,HL; RLA; ADD HL,HL; RLA; LD L,H; LD H,A; RET",
    );
    t("fn f(x: u8, n: u8) -> u8 { return x << (n & 7) }", "LD A,D; AND 7; LD H,A; LD A,E; JP shift_left_8");
    t("fn f(x: i8) -> i16 { return x as i16 }", "LD A,B; LD C,A; ADD A,A; SBC A,A; LD B,A; LD L,C; LD H,B; RET");
    t(
        "let t: u8\nfn g(x: u8, y: u8) { t = x - y }\nfn f(x: u8, y: u8) { g(y, x)\ng(x, y) }",
        "LD D,C; LD E,B; CALL g; LD D,B; LD E,C; JP g",
    );
    t(
        "struct O { y: u8, x: u8, tile: u8, flags: u8 }\nlet oam: [O; 40]\nlet next: u8\n\
         fn f(x: u8, y: u8, tile: u8) { oam[next] = O { y: y + 16, x: x + 8, tile: tile, flags: 0 }\nnext += 1 }",
        "LD A,(next); ADD A,A; ADD A,A; LD D,A; LD A,B; ADD A,$10; LD B,A; LD A,E; ADD A,8; LD E,A; \
         LD A,D; ADD A,<oam_; LD L,A; ADC A,>oam_; SUB L; LD H,A; LD (HL),B; INC HL; LD (HL),E; INC HL; \
         LD (HL),C; INC HL; LD (HL),0; LD HL,next; INC (HL); RET",
    );
    t(
        "fn f(to: *u8, from: *u8, n: u16) { for i in 0..n { to[i] = from[i] } }",
        "LDH A,(f_n); LD HL,f_n+1; OR (HL); RET Z; LD BC,0; .L1:; LD L,C; LD H,B; LDH A,(f_from); \
         ADD A,L; LD L,A; LDH A,(f_from+1); ADC A,H; LD H,A; LD A,(HL); LD L,E; LD H,D; ADD HL,BC; \
         LD (HL),A; INC BC; LDH A,(f_n); XOR C; LD L,A; LDH A,(f_n+1); XOR B; OR L; JR NZ,.L1; RET",
    );
    t(
        "fn f(to: *u8, from: *u8, n: u8) { while n != 0 { *to = *from\nto = &to[1]\nfrom = &from[1]\nn -= 1 } }",
        "JR .L2; .L1:; LD A,(DE); LD (BC),A; INC BC; INC DE; LDH A,(f_n); DEC A; LDH (f_n),A; .L2:; \
         LDH A,(f_n); OR A; JR NZ,.L1; RET",
    );
    // as far from 0 as a number gets, either way
    t("fn f(i: u16) { (0x8000 as *u8)[i] = 1 }", "LD HL,$8000; ADD HL,BC; LD (HL),1; RET");
}
