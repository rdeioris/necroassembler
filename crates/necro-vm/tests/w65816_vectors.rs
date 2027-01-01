//! SingleStepTests' 65816 vectors (fetched into target/65816-tests by tools/vm/fetch-65816-tests.py; never
//! committed): each opcode's registers, RAM and number of cycles, in native mode and emulating the 6502.
//!
//!     python3 tools/vm/fetch-65816-tests.py [--only a9,ad]
//!     cargo test --release -p necro-vm --test w65816_vectors -- --ignored
//!
//! `W65816_ONLY=a9,ad` limits the opcodes.

use necro_vm::w65816::{Bus, Cpu};
use std::collections::HashMap;

#[derive(Default)]
struct Memory(HashMap<u32, u8>);

impl Bus for Memory {
    fn read(&mut self, at: u32) -> u8 {
        *self.0.get(&at).unwrap_or(&0)
    }
    fn write(&mut self, at: u32, value: u8) {
        self.0.insert(at, value);
    }
}

#[derive(Default)]
struct Test {
    name: String,
    /// pc s p a x y dbr d pbr e
    before: Vec<u32>,
    after: Vec<u32>,
    ram: Vec<u32>,
    ram_after: Vec<u32>,
    cycles: u64,
}

fn parse(text: &str) -> Vec<Test> {
    let mut tests: Vec<Test> = vec![];
    for line in text.lines() {
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        if tag == "T" {
            tests.push(Test { name: rest.to_string(), ..Test::default() });
            continue;
        }
        let t = tests.last_mut().expect("a test starts with T");
        let hex = || rest.split_whitespace().map(|w| u32::from_str_radix(w, 16).unwrap()).collect();
        match tag {
            "I" => t.before = hex(),
            "F" => t.after = hex(),
            "RI" => t.ram = hex(),
            "RF" => t.ram_after = hex(),
            "C" => t.cycles = rest.parse().unwrap(),
            _ => panic!("unknown line {line}"),
        }
    }
    tests
}

fn run(t: &Test, moves: bool) -> Result<(), String> {
    let mut m = Memory(t.ram.chunks(2).map(|p| (p[0], p[1] as u8)).collect());
    let mut cpu = Cpu::new(&mut Memory::default());
    let r = &t.before;
    (cpu.pc, cpu.s, cpu.p, cpu.a, cpu.x) = (r[0] as u16, r[1] as u16, r[2] as u8, r[3] as u16, r[4] as u16);
    (cpu.y, cpu.dbr, cpu.d, cpu.pbr, cpu.e) = (r[5] as u16, r[6] as u8, r[7] as u16, r[8] as u8, r[9] != 0);
    if cpu.e {
        // the tests start with a pointer that an emulated 6502's stack can't have
        cpu.s = 0x100 | cpu.s & 0xFF;
    }
    cpu.step(&mut m);
    while moves && cpu.cycles < t.cycles {
        cpu.step(&mut m);
    }
    let after = [cpu.pc as u32, cpu.s as u32, cpu.p as u32, cpu.a as u32, cpu.x as u32, cpu.y as u32];
    let after = [&after[..], &[cpu.dbr as u32, cpu.d as u32, cpu.pbr as u32, cpu.e as u32]].concat();
    if after != t.after {
        return Err(format!("{after:X?}, not {:X?}, from {:X?}", t.after, t.before));
    }
    if let Some(p) = t.ram_after.chunks(2).find(|p| m.read(p[0]) as u32 != p[1]) {
        return Err(format!("{:X} at {:X}, not {:X}", m.read(p[0]), p[0], p[1]));
    }
    // the vectors count a cycle of waiting after WAI and STP
    if cpu.cycles != t.cycles - (cpu.waiting || cpu.stopped) as u64 {
        return Err(format!("{} cycles, not {}, from {:X?}", cpu.cycles, t.cycles, t.before));
    }
    Ok(())
}

#[test]
#[ignore = "needs the vectors in target/65816-tests (tools/vm/fetch-65816-tests.py)"]
fn vectors() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/65816-tests");
    let only = std::env::var("W65816_ONLY").unwrap_or_default().to_lowercase();
    let mut files: Vec<_> = std::fs::read_dir(&dir).expect("the vectors").map(|e| e.unwrap().path()).collect();
    files.sort();
    let mut wrong = vec![];
    let mut count = 0;
    for f in files.iter().filter(|f| f.extension().is_some_and(|x| x == "txt")) {
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        if !only.is_empty() && !only.split(',').any(|o| name.starts_with(o)) {
            continue;
        }
        let tests = parse(&std::fs::read_to_string(f).unwrap());
        count += tests.len();
        let moves = name.starts_with("44") || name.starts_with("54");
        let failed: Vec<String> =
            tests.iter().filter_map(|t| run(t, moves).err().map(|e| format!("{}: {e}", t.name))).collect();
        if let Some(first) = failed.first() {
            wrong.push(format!("{name}: {} of {} fail, first {first}", failed.len(), tests.len()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(count > 0, "no vectors in {}", dir.display());
    eprintln!("{count} tests pass");
}
