//! Compiled programs, run on a 65816 with a Super Nintendo's memory and cartridge, against `eval`.

use crate::eval::{self, Access};
use crate::ir_tests::random;
use necro_vm::w65816::{Bus, Cpu, Interrupt};
use necroassembler::source::NoFs;

type Logged = (bool, u32, u8, u32);

/// 128 KB of memory in banks $7E and $7F, whose start is in bank 0 too, and ROM in the upper half of the
/// banks below.
struct Board {
    ram: Vec<u8>,
    rom: Vec<u8>,
    wild: Option<u32>,
    /// Reads and writes of `main` and what it calls in these addresses: write, address, value, and the
    /// number of the instruction.
    log: Vec<Logged>,
    now: u32,
    logged: std::ops::Range<u32>,
}

impl Board {
    fn in_ram(at: u32) -> Option<usize> {
        match at {
            0..0x2000 => Some(at as usize),
            0x7E_0000..0x80_0000 => Some(at as usize - 0x7E_0000),
            _ => None,
        }
    }

    fn peek(&self, at: u32) -> Option<u8> {
        if let Some(i) = Board::in_ram(at) {
            return Some(self.ram[i]);
        }
        (at & 0x8000 != 0).then(|| *self.rom.get((at >> 16 << 15 | at & 0x7FFF) as usize).unwrap_or(&0))
    }
}

impl Bus for Board {
    fn read(&mut self, at: u32) -> u8 {
        let v = self.peek(at);
        if v.is_none() {
            self.wild.get_or_insert(at);
        }
        if self.logged.contains(&at) {
            self.log.push((false, at, v.unwrap_or(0), self.now));
        }
        v.unwrap_or(0)
    }

    fn write(&mut self, at: u32, v: u8) {
        if self.logged.contains(&at) {
            self.log.push((true, at, v, self.now));
        }
        match Board::in_ram(at) {
            Some(i) => self.ram[i] = v,
            None => {
                self.wild.get_or_insert(at);
            }
        }
    }
}

struct Built {
    asm: String,
    rom: Vec<u8>,
    symbols: Vec<(String, i64)>,
}

impl Built {
    fn symbol(&self, name: &str) -> u32 {
        let (name, offset) = name.split_once('+').unwrap_or((name, "0"));
        // a name that the assembler has for something else gets a `_`
        let of = |name: &str| self.symbols.iter().find(|s| s.0 == name);
        let s = of(name).or_else(|| of(&format!("{name}_")));
        s.unwrap_or_else(|| panic!("no '{name}' in\n{}", self.asm)).1 as u32 + offset.parse::<u32>().unwrap()
    }
}

fn numbered(s: &str) -> String {
    s.lines().enumerate().map(|(i, l)| format!("{:4} {l}\n", i + 1)).collect()
}

fn build(source: &str) -> Built {
    let c = crate::compile("t.ghoul", source, "snes", &[], &NoFs)
        .unwrap_or_else(|f| panic!("{source}\n{:?}", f.diagnostics.iter().map(|d| d.to_string()).collect::<Vec<_>>()));
    let o = necroassembler::assemble_str(&c.asm, "snes", &NoFs)
        .unwrap_or_else(|f| panic!("{}\n{}", numbered(&c.asm), f.render()));
    assert!(o.warnings.is_empty(), "{}\n{:?}", numbered(&c.asm), o.warnings);
    Built { asm: c.asm, rom: o.bytes, symbols: o.symbols }
}

struct Machine {
    cpu: Cpu,
    board: Board,
}

impl Machine {
    fn new(built: &Built) -> Machine {
        // memory is not clear when a machine starts
        let (ram, rom) = (vec![0xA5; 0x2_0000], built.rom.clone());
        let mut board = Board { ram, rom, wild: None, log: Vec::new(), now: 0, logged: 0..0 };
        let cpu = Cpu::new(&mut board);
        Machine { cpu, board }
    }

    /// Runs one instruction, and gives its address.
    fn step(&mut self) -> Result<u32, String> {
        let at = self.cpu.at();
        self.board.now += 1;
        self.cpu.step(&mut self.board);
        match self.board.wild {
            Some(w) => Err(format!("an access of ${w:X} at ${at:X}")),
            None if self.cpu.cycles > 12_000_000 => Err("goes on for too long".into()),
            None => Ok(at),
        }
    }

    /// True if the instruction there is a loop of its own.
    fn is_last(&self, at: u32) -> bool {
        let m = [0, 1, 2].map(|n| self.board.peek(at + n).unwrap_or(0));
        m == [0x4C, at as u8, (at >> 8) as u8]
    }

    fn start_of(&mut self, at: u32) -> Result<(), String> {
        while self.cpu.at() != at {
            self.step()?;
        }
        Ok(())
    }

    /// Runs to a loop of one instruction.
    fn finish(&mut self) -> Result<(), String> {
        loop {
            let at = self.step()?;
            if self.is_last(at) {
                return Ok(());
            }
        }
    }

    fn bytes(&self, at: u32, len: u32) -> &[u8] {
        &self.board.ram[Board::in_ram(at).expect("memory")..][..len as usize]
    }
}

/// Checks the accesses the CPU made against those of the program. These may differ: a byte of the
/// compiler's placing can be read with the one after it; instructions that change a word write its high
/// byte first; a long value that is read and then written can change half by half, without a high half
/// that stays as it is; and a copy can read and write in turns.
fn same_accesses(log: &[Logged], expected: &[Access], range: std::ops::Range<u32>) -> Result<(), String> {
    let mut at = 0;
    let seen = |a: &Access| range.contains(&a.address);
    // a byte, or a word in either order if it is written; gives how much of the log that is
    let part = |a: &Access, n: u32, len: u32, at: usize| -> Option<usize> {
        let byte = |k: u32| (a.write, a.address + n + k, (a.value >> (8 * (n + k))) as u8);
        let got: Vec<_> = log.get(at..at + len as usize)?.iter().map(|l| (l.0, l.1, l.2)).collect();
        let fits = match len {
            1 => got[0] == byte(0),
            _ => got == [byte(0), byte(1)] || a.write && got == [byte(1), byte(0)],
        };
        fits.then_some(len as usize)
    };
    let mut i = 0;
    while i < expected.len() {
        let a = expected[i];
        i += 1;
        let next = expected.get(i).copied();
        if a.copy {
            let b = next.filter(|b| !a.write && b.copy && b.write && a.bytes == b.bytes);
            i += b.is_some() as usize;
            let sides: Vec<Access> = [Some(a), b].into_iter().flatten().filter(seen).collect();
            let mut done = vec![0; sides.len()];
            while done.iter().zip(&sides).any(|(n, s)| *n < s.bytes) {
                let Some(got) = log.get(at) else { return Err(format!("{a:x?} is missing")) };
                let side = sides.iter().position(|s| s.write == got.0);
                let Some(side) = side.filter(|s| sides[*s].address + done[*s] == got.1) else {
                    return Err(format!("{got:x?} instead of {a:x?}, {done:?}"));
                };
                done[side] += 1;
                at += 1;
            }
            continue;
        }
        if !seen(&a) {
            continue;
        }
        let missing = |at: usize| format!("{:x?} instead of {a:x?}", log.get(at));
        let len = a.bytes.min(2);
        let changed = next.filter(|b| !a.write && b.write && !b.copy && a.address == b.address && a.bytes == b.bytes);
        if let (Some(b), 4) = (changed, a.bytes) {
            let first = part(&a, 0, 2, at).ok_or_else(|| missing(at))?;
            if let Some(n) = part(&b, 0, 2, at + first) {
                i += 1;
                at += first + n;
                match part(&a, 2, 2, at).and_then(|n| Some(n + part(&b, 2, 2, at + n)?)) {
                    Some(n) => at += n,
                    None if a.value >> 16 == b.value >> 16 => {}
                    None => return Err(missing(at)),
                }
                continue;
            }
        }
        for n in (0..a.bytes).step_by(2) {
            at += part(&a, n, len, at).ok_or_else(|| missing(at))?;
        }
        // the byte after it came with it
        let more = |l: &Logged| !l.0 && l.1 == a.address + 1 && l.3 == log[at - 1].3;
        at += (a.bytes == 1 && !a.write && log.get(at).is_some_and(more)) as usize;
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
    let p = match crate::check("t.ghoul", source, "snes", &[], &NoFs) {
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
    if let Err(e) = m.start_of(built.symbol("main")) {
        return different(e);
    }
    let near = p.vars.iter().zip(&places).filter(|x| *x.1 < 0x2000).map(|(v, at)| at + p.size(&v.ty));
    m.board.logged = 0x100..near.max().unwrap_or(0x100);
    if let Err(e) = m.finish() {
        return different(e);
    }
    for (i, v) in p.vars.iter().enumerate() {
        let bytes = m.bytes(places[i], p.size(&v.ty));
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

/// Puts some of a random program's arrays in other banks. The pointers it has are all near ones, so those
/// it points to stay.
fn with_far(source: &str) -> String {
    let far = |l: &str| {
        let name = l.strip_prefix("let ").or(l.strip_prefix("const ")).and_then(|l| l.split_once(": ["));
        name.is_some_and(|(name, _)| !source.contains(&format!("&{name}[")) && !source.contains(&format!("in {name} ")))
    };
    let put = |l: &str| match l.split_once(" = ") {
        _ if !far(l) => l.to_string(),
        Some((a, b)) => format!("{a} in far = {b}"),
        None => format!("{l} in far"),
    };
    source.lines().map(put).collect::<Vec<_>>().join("\n")
}

fn random_programs(seeds: std::ops::Range<u64>) {
    let len = seeds.end - seeds.start;
    let mut run = 0;
    for seed in seeds {
        let source = random::program(seed);
        let source = if seed % 4 == 3 { with_far(&source) } else { source };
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

/// `GHOUL_SEEDS=1000..2000 cargo test --release -p ghoul w65816::tests::many_random -- --ignored`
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

/// Runs a program to its last loop, and gives the value of a variable, or of some bytes of one.
fn values(source: &str) -> impl Fn(&str, u32) -> i64 {
    let built = build(source);
    let mut m = Machine::new(&built);
    m.finish().unwrap_or_else(|e| panic!("{e}\n{}", built.asm));
    move |name, bytes| m.bytes(built.symbol(name), bytes).iter().rev().fold(0, |v, b| v << 8 | *b as i64)
}

fn errors(source: &str) -> Vec<String> {
    let list = match crate::compile("t.ghoul", source, "snes", &[], &NoFs) {
        Ok(c) => match necroassembler::assemble_str(&c.asm, "snes", &NoFs) {
            Ok(_) => panic!("no error in\n{}", c.asm),
            Err(f) => f.diagnostics,
        },
        Err(f) => f.diagnostics,
    };
    list.iter().map(|d| format!("{}:{} {}", d.span.line, d.span.col, d.message)).collect()
}

/// The instructions of `f`, one a line. Its name is a prefix for the assembler, so it gets a `_`.
fn code(source: &str) -> String {
    let source = format!("{source}\nlet zz: u8\nfn main() {{ if zz != 0 {{ asm {{ JSR f }} }}\nwhile true {{ }} }}");
    let asm = build(&source).asm;
    let lines = asm.lines().skip_while(|l| *l != "f_:").skip(1);
    let lines =
        lines.take_while(|l| l.starts_with([' ', '.', ';'])).filter(|l| !l.starts_with(';') && !l.contains(".srcline"));
    let words = lines.map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
    words.collect::<Vec<_>>().join("\n")
}

const END: &str = "while true { } }";

#[test]
fn asm_blocks() {
    let v = values(&format!(
        "const STEP: u16 = 1000\nlet r: u16\nlet q: u32\nlet n: u8\nlet far1: u16 in far\nfn one() -> u16 {{ return 1 }}\n\
         fn main() {{ let a1: u16 = 5\nlet k: u16\nlet i: u32 = 70000\nlet b: u8 = 200\nb += 100\n\
         asm {{\nLDA a1 ; a1 STEP\nCLC\nADC #STEP\nSTA k\n.a: DEC a1\nBNE .a\nSEP #$20\nLDA b\nINC\nSTA b\nREP #$20\n\
         LDX #$FFFF\nTXY\n}}\n\
         r = k + a1 + one() + b as u16\n\
         asm {{\n.a: INC i\nBNE .b\nINC i+2\n.b:\nSEP #$30\nLDX n\nINX\nSTX n\nREP #$30\nLDA n\nAND #8\nBEQ .a\n\
         LDA #77\nSTA f:far1\n}}\nq = i + far1 as u32\n{END}"
    ));
    assert_eq!((v("r", 2), v("q", 4), v("n", 1)), (1006 + 45, 70008 + 77, 8));
}

/// A block can leave anything above a byte, and finds its pinned locals extended.
#[test]
fn asm_widths() {
    let v = values(&format!(
        "let r: [i16; 4]\nlet q: [u16; 4]\n\
         fn main() {{ let a: i8 in x = 100\nlet k: u8 in y = 200\na += 100\nk += 100\n\
         asm {{\nSTX r\nSTY q\nTXA\nCLC\nADC #1000\nTAX\nTYA\nCLC\nADC #1000\nTAY\n}}\n\
         r[1] = a as i16\nq[1] = k as u16\nif a < 0 {{ r[2] = 1 }}\nif k == 20 {{ q[2] = 1 }}\n{END}"
    ));
    assert_eq!((v("r", 2) as i16, v("q", 2)), (-56, 44));
    assert_eq!(v("q+2", 2), (44 + 1000) & 0xFF);
    assert_eq!(v("r+2", 2) as i16, (-56i32 + 1000) as i8 as i16);
}

#[test]
fn asm_locals_survive_calls_and_loops() {
    let v = values(&format!(
        "let r: u16\nfn f(v: u16, w: u16) -> u16 {{ asm {{\nLDA v\nCLC\nADC w\nSTA v\nLDX #0\nLDY #0\n}}\nreturn v }}\n\
         fn main() {{ let t: u16 = 0\nfor i in 0..10 {{ let k = i as u16\nasm {{\nINC k\n}}\n\
         t += f(k, 100)\nasm {{\nINC t\n}} }}\nr = t\n{END}"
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
         fn put(t: u8 in a, col: u16 in x) -> u8 in y {{ s[col] = t\nreturn col as u8 + 5 }}\n\
         fn mix(a1: u8 in y, b1: u8, c1: u16, d1: u8) -> u16 {{ return a1 as u16 * 2 + b1 as u16 * 3 + c1 * 5 + d1 as u16 * 7 }}\n\
         fn main() {{ if true {{ let i: u16 in x = 2\ns[i] = 9\nr = s[i] as u16 }}\n\
         r += put(77, 1) as u16\nr += mix(1, 2, 300, 4)\n\
         asm {{\nLDA #55\nLDX #3\nJSR put\nTYA\nCLC\nADC r\nSTA r\n}}\n{END}"
    ));
    assert_eq!((v("r", 2), v("s", 4)), (9 + 6 + 2 + 6 + 1500 + 28 + 8, 0x3709_4D01));
    same(&format!(
        "let r: u16\nlet w: u8 = 250\nfn main() {{ if true {{ let i: u8 in a = w\ni += 10\nif i < 20 {{ i -= 7 }}\n\
         if i == 253 {{ r = 7 }}\ni >>= 1\nw = i }}\nlet k: i16 in a = -300\nk += 1\nk >>= 2\nr += k as u16\n{END}"
    ));
    for r in ["x", "y"] {
        same(&format!(
            "let r: [u16; 4]\nlet w: u8 = 250\n\
             fn main() {{ if true {{ let i: u8 in {r} = w\ni += 10\nr[i & 3] = i as u16\n\
             if i < 20 {{ i -= 7 }}\nif i == 253 {{ r[1] = 7 }}\ni >>= 1\nw = i }}\n\
             let k: i16 in {r} = -300\nk += 1\nk >>= 2\nr[2] = k as u16\n{END}"
        ));
    }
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
    let sizes = [("u8", 1), ("u8", 7), ("u8", 8), ("u8", 9), ("u8", 200), ("u8", 301), ("u16", 9), ("u32", 1)];
    for (ty, n) in sizes {
        for (a, b) in [("", ""), (" in far", ""), ("", " in far"), (" in far", " in far")] {
            same(&format!(
                "let a: [{ty}; {n}]{a}\nlet b: [{ty}; {n}]{b}\nlet t: u16\n\
                 fn main() {{ for i in 0..{n} {{ a[i] = i as {ty} + 1 }}\nb = a\nt = 5\n{END}"
            ));
        }
    }
    same(&format!(
        "struct T {{ a: u8, w: [u16; 40] }}\nlet a: [T; 3]\nlet k: u8 = 1\nfn main() {{ a[k].w[39] = 5\na[k].a = 3\n\
         let l = a[k]\nl.w[0] = 4\na[k + 1] = l\na[k - 1] = a[k + 1]\n{END}"
    ));
    // through pointers, where only the running program knows the bank
    for n in [3, 8, 9, 50, 51] {
        same(&format!(
            "struct T {{ a: [u8; {n}] }}\nlet a: [T; 3]\nlet b: [T; 2] in far\n\
             fn put(to: *far T, from: *far T) {{ *to = *from }}\nfn near(to: *T, from: *far T) {{ *to = *from }}\n\
             fn main() {{ for i in 0..{n} {{ a[1].a[i] = i as u8 + 1 }}\n\
             put(&b[1], &a[1] as *far T)\nput(&b[0], &b[1])\nnear(&a[2], &b[0])\nnear(&a[0], &b[1])\n{END}"
        ));
    }
}

#[test]
fn far_memory() {
    let v = values(&format!(
        "const words: [u16; 4] in far = [10, 20, 30, 40]\nconst last: [u8; 32768] in far = asm {{\n.fill 32767,1\n.db 99\n}}\n\
         const one1: [u8; 3] @ $039000 = [7, 8, 9]\nlet many: [u16; 20000] in far\nlet more: [u8; 30000] in far\n\
         let start: [u16; 12] in far = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]\nlet few1: u16 in far = 513\n\
         let fixed: [u8; 4] @ $7F8000\nlet where1: *far u16 = &words[1]\nlet r: [u32; 8]\n\
         fn sum(p: *far u16, n: u16) -> u32 {{ let s: u32 = 0\nfor i in 0..n {{ s += p[i] as u32 }}\nreturn s }}\n\
         fn next1(p: *far u16) -> *far u16 {{ return &p[1] }}\n\
         fn main() {{ let i: u16 = 19999\nmany[i] = 500\nmany[0] = few1\nmore[i] = 5\nfixed[2] = last[32767] + one1[1]\n\
         r[0] = sum(&words[0], 4)\nr[1] = sum(&start[0], 12) + fixed[2] as u32\n\
         r[2] = *next1(where1) as u32 * 1000 + *where1 as u32\nr[3] = &fixed[1] as u32\nr[4] = many[19999] as u32\n\
         let p = &more[19992]\np = &p[7]\n*p += 3\nr[5] = more[19999] as u32 + *p as u32\n\
         let q: *far u8 = $7E0000 as *far u8\nr[6] = (where1 > &words[0]) as u32\n{END}"
    ));
    let r: Vec<i64> = (0..7).map(|n| v(&format!("r+{}", 4 * n), 4)).collect();
    assert_eq!(r, [100, 78 + 107, 30020, 0x7F8001, 500, 16, 1]);
    assert_eq!((v("many", 2), v("start+22", 2)), (513, 12));
    same(&format!(
        "struct T {{ a: u8, b: u16, c: u32 }}\nlet list: [T; 5] in far\nlet r: u32\nlet k: u8 = 3\n\
         fn change(t: *far T, n: u8) {{ t->a += n\nt->b -= 1\nt->c = t->c * 3 + t->b as u32\nt[n].b = 9 }}\n\
         fn main() {{ list[k].c = 100000\nchange(&list[k], 1)\nchange(&list[0], k)\nlist[k].c += 1\n\
         for t in list {{ r += t->c + t->b as u32 + t->a as u32 }}\n{END}"
    ));
}

#[test]
fn large_indexes() {
    let v = values(&format!(
        "let a: [u8; 7000]\nlet r: u8\nfn f(p: *u8, i: u16) -> u8 {{ p[i] = 7\na[i + 1] = 9\nreturn p[i] + a[i + 1] }}\n\
         fn main() {{ r = f(&a[0], 6000)\nr += a[6000] + a[6999]\n{END}"
    ));
    assert_eq!(v("r", 1), 23);
    same(&format!(
        "struct T {{ p: [u8; 300], q: u16 }}\nlet t: [T; 3]\nlet w: [u16; 200]\nlet r: u16\n\
         fn f(i: u8, p: *T) {{ t[i].q = 500\np[i].p[299] = i\nw[i + 100] = 3\nr = t[i].q + p[i].p[299] as u16 + w[i + 100] }}\n\
         fn back(p: *u16, i: u16) -> u16 {{ return p[i - 1] + (&p[i])[1] }}\n\
         fn main() {{ f(1, &t[0])\nf(2, &t[1])\nr += back(&w[101], 1)\n{END}"
    ));
}

/// Work on bytes in 16 bits, where what comes above them counts.
#[test]
fn bytes_in_words() {
    same(&format!(
        "let r: [u16; 5]\nfn main() {{ for i in 252..256 {{ r[0] += ((i as u8 + 128) >> 6) as u16\n\
         r[1] += ((i as u8 - 128) >> 3) as u16\nr[2] += (i as u8 - 200) as u16 }}\n\
         let w: i32 = -100000\nr[3] = ((w >> 11) as i8 / 7) as u16\nr[4] = ((w >> 9) as u8 >> 1) as u16\n{END}"
    ));
}

#[test]
fn starting_values() {
    let source = format!(
        "struct T {{ a: u8, w: [u16; 2], p: *u16 }}\nconst C: [u16; 3] = [7, 8, 9]\nlet pad: u8 = 1\nlet quick: u16 in zp = 700\n\
         let few: [u16; 40] = [0, 5, {}]\nlet many: [u8; 23] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23]\n\
         let t: T = T {{ a: 1, w: [2, 3], p: &few[1] }}\nlet h: [u8; 4] @ $0301 = [1, 2, 3, 4]\nlet z: [u8; 9] @ $0400\n\
         let r: u16\nlet ones: [u8; 300] = [{}]\nlet other: [u8; 65536] in far\nlet single: u8 in far\nfn main() {{ r = *t.p + C[2] + quick\n{END}",
        vec!["0"; 38].join(", "),
        vec!["1"; 300].join(", ")
    );
    let v = values(&source);
    assert_eq!((v("pad", 1), v("few", 6), v("r", 2), v("quick", 2)), (1, 5 << 16, 714, 700));
    assert_eq!((v("many", 4), v("many+19", 4), v("t", 5)), (0x0403_0201, 0x1716_1514, 0x00_0300_0201));
    assert_eq!((v("h", 4), v("z", 7), v("z+8", 1)), (0x0403_0201, 0, 0));
    assert_eq!((v("ones", 4), v("ones+296", 4)), (0x0101_0101, 0x0101_0101));
    assert_eq!((v("other", 4), v("other+65532", 4), v("single", 1)), (0, 0, 0));
}

#[test]
fn register_errors() {
    let e = |s: &str| errors(&format!("{s}\nfn main() {{ f()\n{END}"));
    assert_eq!(
        e("let r: u8\nfn f() { let a1: u8 in x = r\nlet b: u8 in x = r\nr = a1 + b }"),
        ["3:1 'b' (declared at t.ghoul:3) and 'a1' (declared at t.ghoul:2) are both in x, and needed at the same time here"]
    );
    assert_eq!(
        e("let r: u8\nfn g() { r = r * 3 }\nfn f() { let b: u8 in a = r\ng()\nr = b }"),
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
        errors(&format!("let v: [u8; 7000]\nlet w: [u16; 600]\nlet c: u8\n{main}")),
        ["1:5 the variables and the locals need 265 bytes more than there are for them on snes: the largest are \
          'v' with 7000, 'w' with 1200, 'c' with 1"]
    );
    assert_eq!(
        errors(&format!("let v: [u8; 40000] in far\nlet w: [u8; 30000] in far\nlet x: [u8; 30000] in far\nlet y: [u8; 30000] in far\n{main}")),
        ["1:5 there is no room for 30000 bytes of the variables in far on snes, each of which stays in one bank: the \
          largest are 'v' with 40000, 'w' with 30000, 'x' with 30000"]
    );
    assert_eq!(
        errors(&format!(
            "const T: [u8; 32000] = asm {{ .fill 32000 }}\nconst U: [u8; 1000] = asm {{ .fill 1000 }}\n{main}"
        )),
        ["1:7 the constant data takes 33000 bytes, 296 more than there are in bank 0 on snes: the largest are 'T' \
          with 32000, 'U' with 1000; 'in far' puts one in another bank"]
    );
    assert_eq!(
        errors(&format!("const T: [u8; 32690] = asm {{ .fill 32690 }}\nfn main() {{ *INIDISP = T[1]\n{END}"))[0],
        "1:1 the program goes past $FFBF: its largest data are 'T' with 32690"
    );
    assert_eq!(
        errors(&format!("const T: [u8; 4] @ $2000 = [1, 2, 3, 4]\nfn main() {{ *INIDISP = T[1]\n{END}")),
        ["1:7 'T' is outside the program's memory on snes, $8000 to $FFBF, and $8000 to $FFFF of the banks from $01"]
    );
}

/// The address each name has, for those of the compiler's own too.
fn addresses(source: &str, names: &[&str]) -> Vec<u32> {
    let built = build(source);
    names.iter().map(|n| built.symbol(n)).collect()
}

#[test]
fn functions_share_memory() {
    let handler = "interrupt nmi @ $FFEA { let n: u16 = m\nn += 300\nm = n }\ninterrupt irq @ $FFEE { let o: u16 = m\no *= o\nm = o }\n";
    let source = format!(
        "let m: u16\n{handler}fn hold(k: *u16, by: u16) {{ asm {{\nLDX k\nLDA by\nSTA 0,X\n}} }}\n\
         fn other(q: *u16, n: u16) {{ asm {{\nLDX q\nLDA n\nSTA 0,X\n}} }}\n\
         fn over(r: *u16) {{ hold(r, 3)\nother(r, 4)\nm *= *r }}\nfn main() {{ over(&m)\n{END}"
    );
    let a = addresses(&source, &["hold_k", "other_q", "over_r", "math_a", "math_a_irq"]);
    // these two never run together, but `over` goes on with its own
    assert_eq!(a[0], a[1]);
    for (i, x) in [a[0], a[2], a[4]].iter().enumerate() {
        assert!([a[0], a[2], a[4]][..i].iter().all(|y| x.abs_diff(*y) >= 2), "{a:x?}");
    }
    let asm = build(&source).asm;
    assert!(asm.contains("JSR     multiply_16_irq") && asm.contains("JSR     multiply_16\n"), "{asm}");
}

#[test]
fn locals_that_do_not_fit_the_direct_page() {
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

#[test]
fn far_branches() {
    let turns: String = (0..40).map(|i| format!("a[{i}] += n\n")).collect();
    same(&format!(
        "let a: [u8; 40]\nfn f(n: u8) {{ if n > 2 {{\n{turns}}} else {{ a[0] = n }}\nwhile n > 0 {{ n -= 1\n{turns}}} }}\n\
         fn main() {{ f(1)\nf(3)\n{END}"
    ));
}

const STIR: &str = "let ticks: u16\nlet mixed: [u16; 4]\nlet r: u16\nlet w: [u16; 8]\nlet all: [u8; 20] in far\n\
    struct Part { v: [u8; 20] }\nlet parts: [Part; 2] in far\n\
    fn stir(a1: u16, b1: u16, p: *u16, q: *u16) -> u16 { *p += b1\n*q ^= a1\nreturn a1 * b1 / 7 }\n\
    fn work(n: u16, p: *u16) -> u16 { let t: u16 = n\nlet small: u8 = n as u8\nfor i in 0..8 { p[i] += n * i as u16\nt = t * 5 + p[i] / 3\n\
    small += p[i] as u8\nparts[0].v[i] = small\nif t % 1000 > 500 { t -= p[i] } }\nparts[1] = parts[0]\n\
    return t + parts[1].v[7] as u16 }\n";

/// An interrupt after any instruction changes nothing but what the handler changes.
fn interrupt_anywhere(vector: &str, kind: Interrupt) {
    let source = format!(
        "{STIR}interrupt tick @ {vector} {{ ticks += 1\nfor i in 0..2 {{ mixed[i] = stir(mixed[i], mixed[2], &mixed[1], &mixed[3]) + ticks }} }}\n\
         fn main() {{ r = work(77, &w[0])\nr += work(3, &w[0])\n{END}"
    );
    let built = build(&source);
    let text = built.asm.split("\ntick:\n").nth(1).unwrap().split("\n\n").next().unwrap();
    assert!(["PHA", "PHX", "PHY", "PLB", "RTI"].iter().all(|w| text.contains(w)), "{text}");
    let run = |at: Option<u64>| {
        let mut m = Machine::new(&built);
        m.start_of(built.symbol("main")).unwrap();
        let mut p = m.cpu.p;
        p &= !4;
        m.cpu.set_p(p);
        let s = m.cpu.s;
        let mut n = 0;
        loop {
            n += 1;
            if Some(n) == at {
                let (at, before) = (m.cpu.at(), m.cpu.s);
                m.cpu.interrupt(&mut m.board, kind);
                while m.cpu.s != before || m.cpu.at() != at {
                    m.step().unwrap();
                }
            }
            let pc = m.step().unwrap();
            if m.cpu.s == s && m.is_last(pc) {
                break;
            }
        }
        let get = |name: &str, len: u32| m.bytes(built.symbol(name), len).to_vec();
        (n, get("ticks", 2)[0], [get("r", 2), get("w", 16), get("parts", 40)].concat())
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
fn interrupts_anywhere() {
    interrupt_anywhere("$FFEA", Interrupt::Nmi);
    interrupt_anywhere("$FFEE", Interrupt::Irq);
}

/// The bytes of `f`, and the cycles from its first instruction to its return.
fn cost(source: &str, call: &str) -> (u32, u64) {
    let built =
        build(&format!("{source}\nfn after() {{ }}\nfn main() {{ {call}\nasm {{ JSR after }}\nwhile true {{ }} }}"));
    let from = built.symbol("f");
    let mut m = Machine::new(&built);
    if !call.contains('f') {
        // for a handler
        m.start_of(built.symbol("main")).unwrap();
        m.cpu.interrupt(&mut m.board, Interrupt::Nmi);
    }
    m.start_of(from).unwrap();
    let (start, sp) = (m.cpu.cycles, m.cpu.s);
    while m.cpu.s <= sp {
        m.step().unwrap();
    }
    (built.symbol("after") - from, m.cpu.cycles - start)
}

/// A change here should be for the better, or worth it.
#[test]
fn bytes_and_cycles() {
    let update = "struct B { x: i16, y: i16, dx: i16, dy: i16 }\nlet a1: B\n\
                  fn f(b: *B) { b->x += b->dx\nb->y += b->dy\nif b->x >= 312 { b->dx = -b->dx } }";
    let sum = "let a1: [u16; 100]\nlet r: u16\nfn f() -> u16 { let s: u16 = 0\nfor e in a1 { s += *e }\nreturn s }";
    let long = "let r: u32\nfn f(a: u32, b: u32) -> u32 { return a + b - 1000000 }";
    let multiply = "let r: u16\nfn f(a: u16, b: u16) -> u16 { return a * b + 3 }";
    let handler = "let n: u16\nlet m: u16\ninterrupt f @ $FFEA { n += 1\nlet k = n\nif k & 7 == 0 { m = k * 4 } }";
    let costs = [
        cost(update, "f(&a1)"),
        cost(sum, "r = f()"),
        cost(long, "r = f(1, 2)"),
        cost(multiply, "r = f(5, 7)"),
        cost(handler, ""),
    ];
    assert_eq!(costs, [(33, 56), (19, 2111), (30, 58), (12, 113), (29, 56)]);
}

#[test]
fn chosen_instructions() {
    let t = |source: &str, expected: &str| assert_eq!(code(source), expected.replace("; ", "\n"), "\n{source}");
    t("let n: u8\nfn f() { n += 1\nn -= 1\nn <<= 1 }", "SEP #$20; INC n; DEC n; ASL n; REP #$20; RTS");
    t("let n: u16\nfn f() { n += 1\nn -= 3\nn >>= 1 }", "INC n; LDA n; SEC; SBC #3; STA n; LSR n; RTS");
    t(
        "let n: u32\nfn f(a: u32) { n += a\nn += 1 }",
        "LDA n; CLC; ADC f_a; STA n; LDA n+2; ADC f_a+2; STA n+2; INC n; BNE .L1; INC n+2; .L1:; RTS",
    );
    t("fn f(p: *u8) { *p += 1 }", "TAX; SEP #$20; LDA 0,X; INC; STA 0,X; REP #$20; RTS");
    t("let c: [u16; 16]\nfn f(i: u8) -> u16 { return c[i] }", "ASL; TAX; LDA c,X; RTS");
    t(
        "struct B { x: u8, y: u8 }\nlet bs: [B; 8]\nfn f(i: u8) { bs[i].y = 3 }",
        "ASL; TAX; LDA #3; SEP #$20; STA bs+1,X; REP #$20; RTS",
    );
    t(
        "struct B { x: i16, y: i16, dx: i16 }\nfn f(b: *B) { b->x += b->dx }",
        "TAX; LDA 4,X; CLC; ADC 0,X; STA 0,X; RTS",
    );
    t(
        "fn f(p: *u8, v: u8) { for i in 0..64 { p[i] = v } }",
        "STA f_p; LDY #0; SEP #$20; .L1:; TXA; STA (f_p),Y; INY; CPY #$40; BNE .L1; REP #$20; RTS",
    );
    t(
        "let a1: [u16; 9]\nfn f() -> u16 { let s: u16 = 0\nfor e in a1 { s += *e }\nreturn s }",
        "LDY #0; LDX #a1; .L1:; TYA; CLC; ADC 0,X; TAY; INX; INX; CPX #a1+18; BNE .L1; RTS",
    );
    t("let c: [u8; 16]\nlet d: [u8; 16]\nfn f() { c = d }", "LDX #d; LDY #c; LDA #$0F; MVN #0,#0; RTS");
    t("fn f() { while *HVBJOY & 0x80 == 0 { } }", "SEP #$20; .L1:; LDA HVBJOY; BPL .L1; REP #$20; RTS");
    t("let n: u16\nfn f() { if n & 0x10 != 0 { n = 0 } }", "LDA n; AND #$10; BEQ .L1; STZ n; .L1:; RTS");
    t(
        "let n: i16\nlet m: i16\nfn f() { if n < m { n = m } }",
        "LDA n; SEC; SBC m; BVC .L1; EOR #$8000; .L1:; BPL .L2; LDX m; STX n; .L2:; RTS",
    );
    t("fn f(a: u8, b: u8) -> bool { return a < b }", "STX f_b; CMP f_b; LDA #0; ROL; EOR #1; RTS");
    t("fn f(a: u8) -> u8 { return a * 10 }", "STA f_a; ASL; ASL; CLC; ADC f_a; ASL; AND #$FF; RTS");
    t("fn f(a: u16, b: u16) -> u16 { return a * b }", "STA math_a; STX math_b; JMP multiply_16");
    t("fn f(a: i16) -> i16 { return a >> 3 }", "CMP #$8000; ROR; CMP #$8000; ROR; CMP #$8000; ROR; RTS");
    t("fn f(a: i8) -> i16 { return a as i16 }", "RTS");
    t("fn f(p: *far u8, n: u16) -> u8 { return p[n] }", "TAY; SEP #$20; LDA [f_p],Y; REP #$20; AND #$FF; RTS");
    t("let map: [u16; 1024] in far\nfn f(x: u16) -> u16 { return map[x] }", "ASL; TAX; LDA f:map,X; RTS");
}

/// What the design shows for the registers of a transfer and for a handler.
#[test]
fn a_transfer_and_a_handler() {
    let source = "const VMADD: *u16 = $2116\nconst A1T0: *u16 = $4302\nconst DAS0: *u16 = $4305\nlet frames: u16\n\
                  interrupt vblank @ $FFEA { let ignored = *RDNMI\nframes += 1 }\n\
                  fn f(from: *far u8, to: u16, len: u16) { *VMADD = to\n*DMAP0 = 1\n*BBAD0 = 0x18\n*A1T0 = from as u32 as u16\n\
                  *A1B0 = (from as u32 >> 16) as u8\n*DAS0 = len\n*MDMAEN = 1 }";
    let lines = code(source).replace('\n', "; ");
    assert_eq!(
        lines,
        "STA VMADDL; LDA #1; SEP #$20; STA DMAP0; LDA #$18; STA BBAD0; LDY f_from; STY A1T0L; LDA f_from+2; \
         STA A1B0; STX DAS0L; LDA #1; STA MDMAEN; REP #$20; RTS"
    );
    let asm = build(&format!("{source}\nfn main() {{ {END}")).asm;
    let handler = asm.split("\nvblank:\n").nth(1).unwrap().split("\n\n").next().unwrap();
    let lines = handler.lines().filter(|l| l.starts_with(' ') && !l.contains(".srcline"));
    let words: Vec<String> = lines.map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let expected = "REP #$30; PHA; PHB; PHK; PLB; SEP #$20; LDA RDNMI; REP #$20; INC frames; PLB; PLA; RTI";
    assert_eq!(words.join("; "), expected);
}

/// Prints what `f` becomes in each of the programs of `GHOUL_SHOW`, with `---` between them.
#[test]
#[ignore]
fn show() {
    for source in std::env::var("GHOUL_SHOW").unwrap().split("---") {
        println!("{}\n    {}\n", source.trim(), code(source.trim()).replace('\n', "; "));
    }
}
