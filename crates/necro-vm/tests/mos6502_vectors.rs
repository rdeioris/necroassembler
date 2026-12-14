//! SingleStepTests' 65x02 vectors (fetched into target/6502-tests by tools/vm/fetch-6502-tests.py;
//! never committed): each opcode's registers, RAM and bus cycles, for the NMOS 6502 (`6502`) and
//! the NES's 2A03 (`nes6502`, no decimal mode). Each cycle's access is compared as the vectors
//! list it: (address, value, read or write), a dummy read being a read and a read-modify-write's
//! dummy write a write.
//!
//!     python3 tools/vm/fetch-6502-tests.py [--only a9,ad]
//!     cargo test --release -p necro-vm --test mos6502_vectors -- --ignored
//!
//! The JAM opcodes never retire: their tests end after the cycles the vectors list, the core
//! jammed (it reads $FFFF from then on) with the registers and RAM the vectors give.
//!
//! `M6502_ONLY=a9,ad` limits the opcodes; `M6502_SHOW=<n>` prints the first n failures of each
//! file (5).

use necro_vm::mos6502::{Mos6502, Mos6502Bus, Tick, Variant};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A cycle as the vectors give it: address, value, write.
type Cycle = (u16, u8, bool);

#[derive(Default)]
struct Test {
    name: String,
    /// pc s a x y p
    init: Vec<u16>,
    fin: Vec<u16>,
    ram_i: Vec<(u16, u8)>,
    ram_f: Vec<(u16, u8)>,
    cycles: Vec<Cycle>,
}

fn hexes(s: &str) -> Vec<u16> {
    s.split_whitespace().map(|w| u16::from_str_radix(w, 16).unwrap()).collect()
}

fn pairs(s: &str) -> Vec<(u16, u8)> {
    hexes(s).chunks(2).map(|p| (p[0], p[1] as u8)).collect()
}

fn parse(text: &str) -> Vec<Test> {
    let mut v: Vec<Test> = vec![];
    for line in text.lines() {
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        if tag == "T" {
            v.push(Test { name: rest.to_string(), ..Default::default() });
            continue;
        }
        let t = v.last_mut().expect("a test starts with T");
        match tag {
            "I" => t.init = hexes(rest),
            "F" => t.fin = hexes(rest),
            "RI" => t.ram_i = pairs(rest),
            "RF" => t.ram_f = pairs(rest),
            "C" => {
                let f: Vec<&str> = rest.split_whitespace().collect();
                let hex = |w: &str| u16::from_str_radix(w, 16).unwrap();
                t.cycles = f.chunks(3).map(|c| (hex(c[0]), hex(c[1]) as u8, c[2] == "w")).collect();
            }
            _ => panic!("unknown line {line}"),
        }
    }
    v
}

/// 64 KB of RAM (the vectors' whole address space), and every access in order.
#[derive(Default)]
struct Bus {
    mem: HashMap<u16, u8>,
    log: Vec<Cycle>,
}

impl Mos6502Bus for Bus {
    fn read(&mut self, addr: u16) -> u8 {
        let v = self.peek(addr);
        self.log.push((addr, v, false));
        v
    }
    fn write(&mut self, addr: u16, v: u8) {
        self.mem.insert(addr, v);
        self.log.push((addr, v, true));
    }
    fn irq(&self) -> bool {
        false
    }
    fn nmi(&self) -> bool {
        false
    }
    fn peek(&self, addr: u16) -> u8 {
        *self.mem.get(&addr).unwrap_or(&0)
    }
}

fn show(c: &[Cycle]) -> String {
    c.iter().map(|&(a, v, w)| format!("{a:04X} {v:02X} {}", if w { 'w' } else { 'r' })).collect::<Vec<_>>().join(", ")
}

/// Runs one test; the error names the first difference.
fn run(t: &Test, variant: Variant) -> Result<(), String> {
    let mut bus = Bus::default();
    bus.mem.extend(t.ram_i.iter().copied());
    let mut cpu = Mos6502::new(variant);
    let r = &t.init;
    (cpu.s, cpu.a, cpu.x, cpu.y, cpu.p) = (r[1] as u8, r[2] as u8, r[3] as u8, r[4] as u8, r[5] as u8);
    cpu.set_pc(r[0]);
    // the instruction's cycles, and a few more to see it doesn't end. A JAM opcode never ends: the
    // vectors list its cycles up to a count of their choosing, so a jammed core ends the test there.
    let mut retired = false;
    for n in 0..t.cycles.len() + 8 {
        let tick = cpu.tick(&mut bus);
        match tick {
            Tick::Stalled { .. } => return Err("stalled with RDY high".into()),
            Tick::Interrupt { .. } => return Err("took an interrupt".into()),
            Tick::Busy | Tick::Retired { .. } | Tick::Jammed => {}
        }
        if bus.log.len() != n + 1 {
            return Err(format!("cycle {}: {} bus accesses", n + 1, bus.log.len() - n));
        }
        let (addr, value, write) = bus.log[n];
        if (cpu.last.addr, cpu.last.value, cpu.last.kind.is_write()) != (addr, value, write) {
            return Err(format!("cycle {}: `last` is {:?}, the bus saw {}", n + 1, cpu.last, show(&bus.log[n..])));
        }
        if let Tick::Retired { pc } = tick {
            if pc != r[0] {
                return Err(format!("retired at {pc:04X}"));
            }
            retired = true;
            break;
        }
        if tick == Tick::Jammed && n + 1 == t.cycles.len() {
            retired = true;
            break;
        }
    }
    if !retired {
        return Err(format!("not retired after {} cycles: {}", bus.log.len(), show(&bus.log)));
    }
    if bus.log != t.cycles {
        return Err(format!("bus: {}\nexpected {}", show(&bus.log), show(&t.cycles)));
    }
    let got = [cpu.pc, cpu.s as u16, cpu.a as u16, cpu.x as u16, cpu.y as u16, cpu.p as u16];
    for (k, name) in ["pc", "s", "a", "x", "y", "p"].iter().enumerate() {
        if got[k] != t.fin[k] {
            return Err(format!("{name} is {:X}, expected {:X}", got[k], t.fin[k]));
        }
    }
    for &(a, b) in &t.ram_f {
        if bus.peek(a) != b {
            return Err(format!("RAM {a:04X} is {:02X}, expected {b:02X}", bus.peek(a)));
        }
    }
    Ok(())
}

fn files(set: &str) -> Option<Vec<PathBuf>> {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/6502-tests").join(set);
    let mut v: Vec<_> = std::fs::read_dir(&d)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    if v.is_empty() {
        eprintln!("skipped: no vectors in {} (run tools/vm/fetch-6502-tests.py)", d.display());
        return None;
    }
    v.sort();
    Some(v)
}

fn stem(p: &Path) -> String {
    p.file_stem().unwrap().to_string_lossy().to_lowercase()
}

/// Runs every file of `set` present (or those `M6502_ONLY` names) and fails on any failing test.
fn vectors(set: &str, variant: Variant) {
    let Some(files) = files(set) else { return };
    let only = std::env::var("M6502_ONLY").unwrap_or_default().to_lowercase();
    let only: Vec<&str> = only.split(',').filter(|s| !s.is_empty()).collect();
    let show: usize = std::env::var("M6502_SHOW").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
    let mut failed = vec![];
    for f in files {
        let name = stem(&f);
        if !only.is_empty() && !only.contains(&name.as_str()) {
            continue;
        }
        let tests = parse(&std::fs::read_to_string(&f).unwrap());
        let mut shown = vec![];
        let mut fails = 0;
        for t in &tests {
            if let Err(e) = run(t, variant) {
                fails += 1;
                if shown.len() < show {
                    shown.push(format!("{}: {e}", t.name));
                }
            }
        }
        eprintln!(
            "{set} {name}: {}/{} pass{}",
            tests.len() - fails,
            tests.len(),
            shown.iter().map(|f| format!("\n    {f}")).collect::<String>()
        );
        if fails > 0 {
            failed.push(format!("{name}: {fails} fail"));
        }
    }
    assert!(failed.is_empty(), "{set}: {failed:#?}");
}

#[test]
#[ignore = "needs the vectors in target/6502-tests (tools/vm/fetch-6502-tests.py); slow in debug"]
fn nmos_vectors() {
    vectors("6502", Variant::Nmos);
}

#[test]
#[ignore = "needs the vectors in target/6502-tests (tools/vm/fetch-6502-tests.py); slow in debug"]
fn nes6502_vectors() {
    vectors("nes6502", Variant::Ricoh2A03);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_parses() {
        let t = parse(
            "T 8d 0d 22\nI 376C 73 FD E5 C4 65\nF 376F 73 FD E5 C4 65\nRI 376C 8D 376D D\nRF 220D FD\n\
             C 376C 8D r 220D FD w\n",
        );
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].init, [0x376C, 0x73, 0xFD, 0xE5, 0xC4, 0x65]);
        assert_eq!(t[0].ram_i, [(0x376C, 0x8D), (0x376D, 0x0D)]);
        assert_eq!(t[0].cycles, [(0x376C, 0x8D, false), (0x220D, 0xFD, true)]);
    }
}
