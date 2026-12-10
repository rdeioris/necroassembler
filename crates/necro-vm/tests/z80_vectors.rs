//! SingleStepTests' Z80 vectors (fetched into target/z80-tests by tools/vm/fetch-z80-tests.py;
//! never committed): every opcode of every table, 1000 tests each, one instruction a test (one
//! pass of a repeating block instruction). Each test compares every register the vectors give
//! (Q and MEMPTR included), RAM, the I/O transactions, the T-state count and the bus activity T-state
//! by T-state, as far as the core shows it: the T-state each memory and I/O read and write is
//! answered on, its address and its data. Every file must pass completely.
//!
//! Not compared: the vectors' `p` (whether the last instruction was `LD A,I` or `LD A,R`), which the
//! core does not keep as a register (it looks at the instruction that ends when an INT is accepted,
//! see `z80/mod.rs`); the address bus on T-states without a transaction (the refresh address
//! included), which the bus trait does not see.

use necro_vm::z80::{Access, Tick, Z80Bus, Z80};
use std::path::PathBuf;

/// The number of files at the pinned commit.
const FILES: usize = 1604;

/// The vectors' register order (`I` and `F` lines).
const NAMES: [&str; 25] = [
    "pc", "sp", "a", "b", "c", "d", "e", "f", "h", "l", "i", "r", "ei", "wz", "ix", "iy", "af_", "bc_", "de_", "hl_",
    "im", "p", "q", "iff1", "iff2",
];
/// `p`, not compared (see the module doc).
const P_INDEX: usize = 21;

/// A bus transaction: the T-state (from 0) it is answered on, its kind (`r` `w` memory, `i` `o`
/// I/O), the address and the data.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Ev {
    t: usize,
    kind: char,
    addr: u16,
    data: u8,
}

#[derive(Default)]
struct Test {
    name: String,
    init: Vec<u16>,
    fin: Vec<u16>,
    ram_i: Vec<(u16, u8)>,
    ram_f: Vec<(u16, u8)>,
    /// One per T-state: address, data, pins.
    cycles: Vec<(Option<u16>, Option<u8>, String)>,
    /// (port, value, r or w)
    ports: Vec<(u16, u8, char)>,
}

fn hexes(s: &str) -> Vec<u16> {
    s.split_whitespace().map(|w| u16::from_str_radix(w, 16).unwrap()).collect()
}

fn pairs(s: &str) -> Vec<(u16, u8)> {
    hexes(s).chunks(2).map(|p| (p[0], p[1] as u8)).collect()
}

fn opt(s: &str) -> Option<u16> {
    (s != "-").then(|| u16::from_str_radix(s, 16).unwrap())
}

fn parse(text: &str) -> Vec<Test> {
    let mut v: Vec<Test> = vec![];
    for line in text.lines() {
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        let t = v.last_mut();
        match tag {
            "T" => v.push(Test { name: rest.to_string(), ..Default::default() }),
            "I" => t.unwrap().init = hexes(rest),
            "F" => t.unwrap().fin = hexes(rest),
            "RI" => t.unwrap().ram_i = pairs(rest),
            "RF" => t.unwrap().ram_f = pairs(rest),
            "C" => {
                t.unwrap().cycles = rest
                    .split_whitespace()
                    .map(|c| {
                        let f: Vec<&str> = c.split(',').collect();
                        (opt(f[0]), opt(f[1]).map(|d| d as u8), f[2].to_string())
                    })
                    .collect()
            }
            "P" => {
                let f: Vec<&str> = rest.split_whitespace().collect();
                t.unwrap().ports = f
                    .chunks(3)
                    .map(|p| {
                        let n = |s| u16::from_str_radix(s, 16).unwrap();
                        (n(p[0]), n(p[1]) as u8, p[2].chars().next().unwrap())
                    })
                    .collect();
            }
            _ => panic!("unknown line {line}"),
        }
    }
    v
}

/// The transactions the vectors record: a T-state whose pins show MREQ or IORQ with RD or WR. With
/// the vectors' "simplified memory access" a transaction's pins show on one T-state: a write's data
/// is on the bus on that T-state, a read's on the next.
fn expected(t: &Test) -> Vec<Ev> {
    let mut v = vec![];
    for (i, (a, d, pins)) in t.cycles.iter().enumerate() {
        let (rd, wr, mreq, iorq) = (pins.contains('r'), pins.contains('w'), pins.contains('m'), pins.contains('i'));
        if !(mreq || iorq) || !(rd || wr) {
            continue;
        }
        let data = if rd { t.cycles.get(i + 1).and_then(|c| c.1) } else { *d };
        let kind = match (mreq, rd) {
            (true, true) => 'r',
            (true, false) => 'w',
            (false, true) => 'i',
            (false, false) => 'o',
        };
        v.push(Ev { t: i, kind, addr: a.unwrap_or(0), data: data.unwrap_or(0) });
    }
    v
}

/// 64 KB of RAM, the vectors' I/O transactions to answer from, and a cycle trace: every
/// transaction with the T-state it is answered on (`t`, which the runner sets before each tick).
struct Bus {
    mem: Vec<u8>,
    ports: Vec<(u16, u8, char)>,
    next_port: usize,
    t: usize,
    trace: Vec<Ev>,
    port_trace: Vec<(u16, u8, char)>,
}

impl Bus {
    fn log(&mut self, kind: char, addr: u16, data: u8) {
        self.trace.push(Ev { t: self.t, kind, addr, data });
    }
}

impl Z80Bus for Bus {
    fn read(&mut self, addr: u16) -> Access {
        let v = self.mem[addr as usize];
        self.log('r', addr, v);
        Access::Ready(v)
    }
    fn write(&mut self, addr: u16, v: u8) -> Access {
        self.mem[addr as usize] = v;
        self.log('w', addr, v);
        Access::Ready(0)
    }
    fn io_read(&mut self, port: u16) -> Access {
        // the vectors' I/O reads answer in order; past them, the bus floats
        let v = match self.ports.get(self.next_port) {
            Some(&(_, v, 'r')) => v,
            _ => 0xFF,
        };
        self.next_port += 1;
        self.log('i', port, v);
        self.port_trace.push((port, v, 'r'));
        Access::Ready(v)
    }
    fn io_write(&mut self, port: u16, v: u8) -> Access {
        self.next_port += 1;
        self.log('o', port, v);
        self.port_trace.push((port, v, 'w'));
        Access::Ready(0)
    }
    fn int(&self) -> bool {
        false
    }
    fn nmi(&self) -> bool {
        false
    }
    fn busreq(&self) -> bool {
        false
    }
    fn peek(&self, addr: u16) -> u8 {
        self.mem[addr as usize]
    }
}

fn hi_lo(h: u16, l: u16) -> u16 {
    h << 8 | l
}

/// The registers in the vectors' order.
fn regs(c: &Z80) -> [u16; 25] {
    let b = |v: bool| v as u16;
    [
        c.pc,
        c.sp,
        c.af >> 8,
        c.bc >> 8,
        c.bc & 0xFF,
        c.de >> 8,
        c.de & 0xFF,
        c.af & 0xFF,
        c.hl >> 8,
        c.hl & 0xFF,
        c.i as u16,
        c.r as u16,
        b(c.ei),
        c.memptr,
        c.ix,
        c.iy,
        c.af2,
        c.bc2,
        c.de2,
        c.hl2,
        c.im as u16,
        0,
        c.q as u16,
        b(c.iff1),
        b(c.iff2),
    ]
}

/// Runs one test; the error names the first difference.
fn run(t: &Test) -> Result<(), String> {
    let mut bus =
        Bus { mem: vec![0; 0x10000], ports: t.ports.clone(), next_port: 0, t: 0, trace: vec![], port_trace: vec![] };
    for &(a, b) in &t.ram_i {
        bus.mem[a as usize] = b;
    }
    let r = &t.init;
    let mut c = Z80::new();
    c.sp = r[1];
    c.af = hi_lo(r[2], r[7]);
    c.bc = hi_lo(r[3], r[4]);
    c.de = hi_lo(r[5], r[6]);
    c.hl = hi_lo(r[8], r[9]);
    c.i = r[10] as u8;
    c.r = r[11] as u8;
    c.ei = r[12] != 0;
    c.memptr = r[13];
    c.ix = r[14];
    c.iy = r[15];
    c.af2 = r[16];
    c.bc2 = r[17];
    c.de2 = r[18];
    c.hl2 = r[19];
    c.im = r[20] as u8;
    c.q = r[22] as u8;
    c.iff1 = r[23] != 0;
    c.iff2 = r[24] != 0;
    c.set_pc(r[0]);
    let mut n = 0;
    loop {
        bus.t = n;
        let tick = c.tick(&mut bus);
        n += 1;
        if let Tick::Retired { .. } = tick {
            break;
        }
        if n > 100 {
            return Err("no instruction retired in 100 T-states".into());
        }
    }
    let got = regs(&c);
    for k in 0..NAMES.len() {
        if k != P_INDEX && got[k] != t.fin[k] {
            return Err(format!("{} is {:X}, expected {:X}", NAMES[k], got[k], t.fin[k]));
        }
    }
    for &(a, b) in &t.ram_f {
        if bus.mem[a as usize] != b {
            return Err(format!("RAM {a:04X} is {:02X}, expected {b:02X}", bus.mem[a as usize]));
        }
    }
    if bus.port_trace != t.ports {
        return Err(format!("ports {:X?}, expected {:X?}", bus.port_trace, t.ports));
    }
    let want = expected(t);
    if bus.trace != want {
        return Err(format!("bus: {:X?}\nexpected {want:X?}", bus.trace));
    }
    if n != t.cycles.len() {
        return Err(format!("{n} T-states, expected {}", t.cycles.len()));
    }
    Ok(())
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/z80-tests")
}

fn files() -> Option<Vec<PathBuf>> {
    let d = dir();
    let mut v: Vec<_> = std::fs::read_dir(&d)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    if v.is_empty() {
        eprintln!("skipped: no vectors in {} (run tools/vm/fetch-z80-tests.py)", d.display());
        return None;
    }
    v.sort();
    Some(v)
}

fn stem(p: &std::path::Path) -> String {
    p.file_stem().unwrap().to_string_lossy().to_string()
}

/// A partial fetch must not pass quietly: when there are vectors, all of them are there.
#[test]
fn every_file_is_present() {
    let Some(files) = files() else { return };
    assert_eq!(files.len(), FILES, "files in {} (a partial fetch? run the script again)", dir().display());
}

/// Every file, or with `Z80_ONLY=00,ed_b0` only those; `Z80_SHOW=<n>` prints the first n failures
/// of each file instead of one.
#[test]
fn vectors() {
    let Some(files) = files() else { return };
    let only = std::env::var("Z80_ONLY").unwrap_or_default();
    let only: Vec<&str> = only.split(',').filter(|s| !s.is_empty()).collect();
    let unknown: Vec<&&str> = only.iter().filter(|o| !files.iter().any(|f| stem(f) == **o)).collect();
    assert!(unknown.is_empty(), "Z80_ONLY names no file: {unknown:?}");
    let show: usize = std::env::var("Z80_SHOW").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let (mut failed, mut total, mut passed) = (vec![], 0, 0);
    for f in files {
        let name = stem(&f);
        if !only.is_empty() && !only.contains(&name.as_str()) {
            continue;
        }
        let tests = parse(&std::fs::read_to_string(&f).unwrap());
        let (mut fails, mut shown) = (0, vec![]);
        for t in &tests {
            if let Err(e) = run(t) {
                fails += 1;
                if shown.len() < show {
                    shown.push(format!("{}: {e}", t.name));
                }
            }
        }
        total += tests.len();
        passed += tests.len() - fails;
        if fails > 0 {
            eprintln!(
                "{name}: {}/{} pass{}",
                tests.len() - fails,
                tests.len(),
                shown.iter().map(|f| format!("\n    {f}")).collect::<String>()
            );
            failed.push(format!("{name}: {}", shown.first().map_or("(Z80_SHOW=0)", |s| s.as_str())));
        }
    }
    eprintln!("{passed}/{total} tests pass, {} files fail", failed.len());
    assert!(failed.is_empty(), "{failed:#?}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_takes_its_data_from_the_next_t_state_and_a_write_from_its_own() {
        let t = parse(
            "T x
I 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
F 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
RI
RF
C 10,-,---- 10,-,r-m- 0,3E,---- 20,7,-wm- 30,-,r--i 30,9,---- 40,5,-w-i
P 30 9 r 40 5 w
",
        );
        assert_eq!(
            expected(&t[0]),
            [
                Ev { t: 1, kind: 'r', addr: 0x10, data: 0x3E },
                Ev { t: 3, kind: 'w', addr: 0x20, data: 7 },
                Ev { t: 4, kind: 'i', addr: 0x30, data: 9 },
                Ev { t: 6, kind: 'o', addr: 0x40, data: 5 },
            ]
        );
        assert_eq!(t[0].ports, [(0x30, 9, 'r'), (0x40, 5, 'w')]);
    }
}
