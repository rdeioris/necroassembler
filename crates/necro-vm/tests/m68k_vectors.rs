//! SingleStepTests' 68000 vectors (fetched into target/68000-tests by
//! tools/vm/fetch-68000-tests.py; never committed): every instruction's registers, RAM, bus
//! cycles and length. Every file must pass completely, the tests in BAD_DATA excepted.

use necro_vm::genesis::m68k::bus::{Access, CpuBus, Kind, Reply};
use necro_vm::genesis::m68k::M68k;
use necro_vm::Trace;
use std::collections::HashMap;
use std::path::PathBuf;

/// Tests whose data is wrong (github.com/SingleStepTests/680x0/issues/4): (file, test name).
/// The two ASL.b tests, numbers 1583 and 1761 of the file.
const BAD_DATA: &[(&str, &str)] = &[("ASL.b", "e502 [ASL.b Q, D2] 1583"), ("ASL.b", "e502 [ASL.b Q, D2] 1761")];

/// Extra clocks the hardware takes over a test's figures: ADDQ.L and SUBQ.L #q,An take 8 clocks
/// (the manual, Yacht, BlastEm 1.0 measured with tools/vm/compare.py), the vectors 6. Their final
/// idle clocks and length are expected 2 longer.
fn extra_clocks(file: &str, name: &str) -> u32 {
    let op = name.split_whitespace().next().and_then(|o| u16::from_str_radix(o, 16).ok()).unwrap_or(0);
    // in the ADD.l and SUB.l files, 0101 qqq d 10 001 rrr: ADDQ or SUBQ, the long size, An direct
    if (file == "ADD.l" || file == "SUB.l") && op & 0xF0F8 == 0x5088 {
        2
    } else {
        0
    }
}

/// The one division by zero in the vectors: DIVU (d16,A7),D0 at C00h stacks C00h, the DIVU's own
/// address. The MC68000 manual has the next instruction's address stacked (C04h here, after the
/// displacement), and BlastEm 1.0 and MAME 0.276 stack it (tests/vm/genesis/exceptions.s); the
/// machine follows them, and this test is expected with C04h in the frame.
const DIV_ZERO: (&str, &str) = ("DIVU", "80ef [DIVU (d16, A7), D0] 5745");

/// ASR Dx,Dy by a count past the operand's width (9 to 63 on a byte, 17 to 63 on a word, 33 to 63
/// on a long) on a negative operand: the vectors clear C and X. The MC68000 manual has C and X "set
/// according to the last bit shifted out", which past the width is the sign, and MAME 0.276 and
/// BlastEm 1.0 both set them there (tests/vm/genesis/cpu.s check 13, SR $2719 after ASR.B by 9 and
/// 40, ASR.W by 17 and 40 and ASR.L by 33, 40 and 63 of a negative operand, where the vectors give
/// $2708). The machine follows them; these tests are expected with C and X set. The result itself,
/// all ones, agrees.
fn asr_past_width(t: &Test) -> Option<Test> {
    let op = t.init[19];
    // 1110 ccc 0 ss 1 00 rrr: ASR, the count in Dc, the size not 11 (a memory shift)
    if op & 0xF138 != 0xE020 || op >> 6 & 3 == 3 {
        return None;
    }
    let w = 8 << (op >> 6 & 3);
    let count = t.init[(op >> 9 & 7) as usize] % 64;
    let negative = t.init[(op & 7) as usize] >> (w - 1) & 1 != 0;
    if count <= w || !negative {
        return None;
    }
    let mut fin = t.fin.clone();
    assert_eq!(fin[17] & 0x11, 0, "{}: the vectors now set C or X past the width", t.name);
    fin[17] |= 0x11;
    Some(Test {
        name: t.name.clone(),
        init: t.init.clone(),
        fin,
        ram_i: t.ram_i.clone(),
        ram_f: t.ram_f.clone(),
        tx: t.tx.clone(),
        length: t.length,
    })
}

/// `t` as the hardware runs it, where it differs from the vectors (`DIV_ZERO`, `asr_past_width`).
fn as_hardware(file: &str, t: &Test) -> Option<Test> {
    if file.starts_with("ASR.") {
        return asr_past_width(t);
    }
    if (file, t.name.as_str()) != DIV_ZERO {
        return None;
    }
    let mut h = Test { name: t.name.clone(), init: t.init.clone(), fin: t.fin.clone(), ..Test::default() };
    h.ram_i = t.ram_i.clone();
    h.ram_f = t.ram_f.iter().map(|&(a, b)| if a == 0x7FF { (a, 0x04) } else { (a, b) }).collect();
    h.tx =
        t.tx.iter()
            .map(|x| match *x {
                Tx::Bus('w', n, fc, 0x7FE, false, 0x0C00) => Tx::Bus('w', n, fc, 0x7FE, false, 0x0C04),
                ref other => other.clone(),
            })
            .collect();
    h.length = t.length;
    assert_ne!(h.tx, t.tx, "the division by zero's frame write is where it was");
    Some(h)
}

/// Every file, with the task of the plan that makes it pass.
const PLANNED: &[(&str, u8)] = &[
    ("ABCD", 12),
    ("ADD.b", 9),
    ("ADD.l", 9),
    ("ADD.w", 9),
    ("ADDA.l", 9),
    ("ADDA.w", 9),
    ("ADDX.b", 9),
    ("ADDX.l", 9),
    ("ADDX.w", 9),
    ("AND.b", 10),
    ("AND.l", 10),
    ("AND.w", 10),
    ("ANDItoCCR", 10),
    ("ANDItoSR", 10),
    ("ASL.b", 11),
    ("ASL.l", 11),
    ("ASL.w", 11),
    ("ASR.b", 11),
    ("ASR.l", 11),
    ("ASR.w", 11),
    ("BCHG", 10),
    ("BCLR", 10),
    ("BSET", 10),
    ("BSR", 13),
    ("BTST", 10),
    ("Bcc", 13),
    ("CHK", 13),
    ("CLR.b", 8),
    ("CLR.l", 8),
    ("CLR.w", 8),
    ("CMP.b", 9),
    ("CMP.l", 9),
    ("CMP.w", 9),
    ("CMPA.l", 9),
    ("CMPA.w", 9),
    ("DBcc", 13),
    ("DIVS", 12),
    ("DIVU", 12),
    ("EOR.b", 10),
    ("EOR.l", 10),
    ("EOR.w", 10),
    ("EORItoCCR", 10),
    ("EORItoSR", 10),
    ("EXG", 8),
    ("EXT.l", 8),
    ("EXT.w", 8),
    ("JMP", 13),
    ("JSR", 13),
    ("LEA", 8),
    ("LINK", 8),
    ("LSL.b", 11),
    ("LSL.l", 11),
    ("LSL.w", 11),
    ("LSR.b", 11),
    ("LSR.l", 11),
    ("LSR.w", 11),
    ("MOVE.b", 8),
    ("MOVE.l", 8),
    ("MOVE.q", 8),
    ("MOVE.w", 8),
    ("MOVEA.l", 8),
    ("MOVEA.w", 8),
    ("MOVEM.l", 8),
    ("MOVEM.w", 8),
    ("MOVEP.l", 8),
    ("MOVEP.w", 8),
    ("MOVEfromSR", 8),
    ("MOVEfromUSP", 8),
    ("MOVEtoCCR", 8),
    ("MOVEtoSR", 8),
    ("MOVEtoUSP", 8),
    ("MULS", 12),
    ("MULU", 12),
    ("NBCD", 12),
    ("NEG.b", 9),
    ("NEG.l", 9),
    ("NEG.w", 9),
    ("NEGX.b", 9),
    ("NEGX.l", 9),
    ("NEGX.w", 9),
    ("NOP", 6),
    ("NOT.b", 10),
    ("NOT.l", 10),
    ("NOT.w", 10),
    ("OR.b", 10),
    ("OR.l", 10),
    ("OR.w", 10),
    ("ORItoCCR", 10),
    ("ORItoSR", 10),
    ("PEA", 8),
    ("RESET", 13),
    ("ROL.b", 11),
    ("ROL.l", 11),
    ("ROL.w", 11),
    ("ROR.b", 11),
    ("ROR.l", 11),
    ("ROR.w", 11),
    ("ROXL.b", 11),
    ("ROXL.l", 11),
    ("ROXL.w", 11),
    ("ROXR.b", 11),
    ("ROXR.l", 11),
    ("ROXR.w", 11),
    ("RTE", 13),
    ("RTR", 13),
    ("RTS", 13),
    ("SBCD", 12),
    ("SUB.b", 9),
    ("SUB.l", 9),
    ("SUB.w", 9),
    ("SUBA.l", 9),
    ("SUBA.w", 9),
    ("SUBX.b", 9),
    ("SUBX.l", 9),
    ("SUBX.w", 9),
    ("SWAP", 8),
    ("Scc", 10),
    ("TAS", 10),
    ("TRAP", 13),
    ("TRAPV", 13),
    ("TST.b", 8),
    ("TST.l", 8),
    ("TST.w", 8),
    ("UNLINK", 8),
];

#[derive(Debug, PartialEq, Clone)]
enum Tx {
    Idle(u32),
    /// (r/w/t, clocks, fc, addr, byte, value)
    Bus(char, u32, u8, u32, bool, u16),
}

#[derive(Default)]
struct Test {
    name: String,
    init: Vec<u32>,
    fin: Vec<u32>,
    ram_i: Vec<(u32, u8)>,
    ram_f: Vec<(u32, u8)>,
    tx: Vec<Tx>,
    length: u32,
}

fn hexes(s: &str) -> Vec<u32> {
    s.split_whitespace().map(|w| u32::from_str_radix(w, 16).unwrap()).collect()
}

fn pairs(s: &str) -> Vec<(u32, u8)> {
    hexes(s).chunks(2).map(|p| (p[0], p[1] as u8)).collect()
}

fn parse(text: &str) -> Vec<Test> {
    let mut v: Vec<Test> = vec![];
    for line in text.lines() {
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        match tag {
            "T" => v.push(Test { name: rest.to_string(), ..Default::default() }),
            "I" => v.last_mut().unwrap().init = hexes(rest),
            "F" => v.last_mut().unwrap().fin = hexes(rest),
            "RI" => v.last_mut().unwrap().ram_i = pairs(rest),
            "RF" => v.last_mut().unwrap().ram_f = pairs(rest),
            "L" => v.last_mut().unwrap().length = rest.parse().unwrap(),
            "X" => {
                let f: Vec<&str> = rest.split_whitespace().collect();
                let tx = if f[0] == "n" {
                    Tx::Idle(f[1].parse().unwrap())
                } else {
                    Tx::Bus(
                        f[0].chars().next().unwrap(),
                        f[1].parse().unwrap(),
                        f[2].parse().unwrap(),
                        u32::from_str_radix(f[3], 16).unwrap(),
                        f[4] == "b",
                        u16::from_str_radix(f[5], 16).unwrap(),
                    )
                };
                let txs = &mut v.last_mut().unwrap().tx;
                // the vectors list idle clocks in pieces (`n 2`, `n 4`); the bus merges a gap
                match (txs.last_mut(), &tx) {
                    (Some(Tx::Idle(a)), Tx::Idle(b)) => *a += b,
                    _ => txs.push(tx),
                }
            }
            _ => panic!("unknown line {line}"),
        }
    }
    v
}

/// The test bus: memory, and the transactions in SingleStepTests' form (idle clocks between bus
/// cycles merged into one Idle, a bus cycle's clocks counted from its first clock to its last).
#[derive(Default)]
struct Bus {
    mem: HashMap<u32, u8>,
    /// Each entry with whether it is a write (the vectors do not say, for 't' entries).
    tx: Vec<(Tx, bool)>,
    /// The clock the previous bus cycle ended on.
    last_end: u64,
}

impl Bus {
    fn byte(&self, a: u32) -> u8 {
        *self.mem.get(&(a & 0xFF_FFFF)).unwrap_or(&0)
    }
}

impl CpuBus for Bus {
    fn access(&mut self, a: &Access, _t: &mut Trace, cycle: u64) -> Reply {
        // the access is answered on the cycle's third clock: it started 2 clocks before
        let start = cycle.saturating_sub(2);
        if start > self.last_end {
            self.tx.push((Tx::Idle((start - self.last_end) as u32), false));
        }
        self.last_end = start + 4;
        let addr = a.addr & 0xFF_FFFF;
        let v = match (a.kind, a.byte) {
            (Kind::Write, true) => {
                self.mem.insert(addr, a.value as u8);
                a.value & 0xFF
            }
            (Kind::Write, false) => {
                self.mem.insert(addr, (a.value >> 8) as u8);
                self.mem.insert((addr + 1) & 0xFF_FFFF, a.value as u8);
                a.value
            }
            (_, true) => self.byte(addr) as u16,
            (_, false) => (self.byte(addr) as u16) << 8 | self.byte(addr + 1) as u16,
        };
        let kind = if a.rmw {
            't'
        } else if a.kind == Kind::Write {
            'w'
        } else {
            'r'
        };
        self.tx.push((Tx::Bus(kind, 4, a.fc, addr, a.byte, v), a.kind == Kind::Write));
        Reply::Ready(v)
    }
    fn ipl(&self) -> u8 {
        0
    }
    fn bus_requested(&self) -> bool {
        false
    }
}

/// TAS's read-modify-write is one 't' transaction in the vectors, with the clocks of the read, the
/// idle clocks between and the write (10 in all), and the value written. A 't' read, the idle
/// clocks after it if any, and a 't' write at the same address, function code and size become one
/// entry; any other 't' stays as it is.
fn merge_rmw(raw: Vec<(Tx, bool)>) -> Vec<Tx> {
    let mut tx: Vec<Tx> = vec![];
    // the index in `tx` of a 't' read that can still be joined, and the idle clocks since it
    let mut open: Option<(usize, u32)> = None;
    for (x, write) in raw {
        if let (Tx::Idle(n), Some((p, i))) = (&x, open) {
            open = Some((p, i + n));
            tx.push(x);
            continue;
        }
        if let (Tx::Bus('t', _, fc, a, byte, v), true, Some((p, idle))) = (&x, write, open) {
            if let Tx::Bus('t', c, fc0, a0, byte0, v0) = &mut tx[p] {
                if a0 == a && fc0 == fc && byte0 == byte {
                    *c = 8 + idle;
                    *v0 = *v;
                    tx.truncate(p + 1);
                    open = None;
                    continue;
                }
            }
        }
        open = match (&x, write) {
            (Tx::Bus('t', ..), false) => Some((tx.len(), 0)),
            _ => None,
        };
        tx.push(x);
    }
    tx
}

/// Runs one test; the error names the first difference.
fn run(t: &Test, extra: u32) -> Result<(), String> {
    let mut bus = Bus::default();
    for &(a, b) in &t.ram_i {
        bus.mem.insert(a, b);
    }
    let r = &t.init;
    let mut cpu = M68k::new();
    cpu.d.copy_from_slice(&r[0..8]);
    cpu.a[..7].copy_from_slice(&r[8..15]);
    cpu.usp = r[15];
    cpu.ssp = r[16];
    cpu.sr = r[17] as u16;
    cpu.a[7] = if cpu.sr & 0x2000 != 0 { cpu.ssp } else { cpu.usp };
    cpu.begin_at(r[18], r[19] as u16, r[20] as u16);
    let mut trace = Trace::default();
    let mut clocks = 0u64;
    loop {
        cpu.tick(&mut bus, &mut trace, clocks);
        clocks += 1;
        if cpu.retired.is_some() || cpu.halted.is_some() {
            break;
        }
        if clocks > 200_000 {
            return Err("never finished".into());
        }
    }
    if let Some(h) = &cpu.halted {
        return Err(format!("halted: {h}"));
    }
    if clocks > bus.last_end {
        bus.tx.push((Tx::Idle((clocks - bus.last_end) as u32), false));
    }
    let tx = merge_rmw(std::mem::take(&mut bus.tx));
    let f = &t.fin;
    let (usp, ssp) = if cpu.sr & 0x2000 != 0 { (cpu.usp, cpu.a[7]) } else { (cpu.a[7], cpu.ssp) };
    let got: Vec<u32> = cpu
        .d
        .iter()
        .chain(cpu.a[..7].iter())
        .copied()
        .chain([usp, ssp, cpu.sr as u32, cpu.ird_pc, cpu.ird as u32, cpu.irc as u32])
        .collect();
    const NAMES: [&str; 21] = [
        "d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "a0", "a1", "a2", "a3", "a4", "a5", "a6", "usp", "ssp", "sr",
        "pc", "ird", "irc",
    ];
    for k in 0..21 {
        if got[k] != f[k] {
            return Err(format!("{} is {:X}, expected {:X}", NAMES[k], got[k], f[k]));
        }
    }
    for &(a, b) in &t.ram_f {
        if bus.byte(a) != b {
            return Err(format!("RAM {a:06X} is {:02X}, expected {b:02X}", bus.byte(a)));
        }
    }
    let mut expected = t.tx.clone();
    if extra > 0 {
        match expected.last_mut() {
            Some(Tx::Idle(n)) => *n += extra,
            _ => expected.push(Tx::Idle(extra)),
        }
    }
    if tx != expected {
        return Err(format!("bus: {tx:?}\nexpected {expected:?}"));
    }
    if clocks as u32 != t.length + extra {
        return Err(format!("{clocks} clocks, expected {}", t.length + extra));
    }
    Ok(())
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/68000-tests")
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
        eprintln!("skipped: no vectors in {} (run tools/vm/fetch-68000-tests.py)", d.display());
        return None;
    }
    v.sort();
    Some(v)
}

fn stem(p: &std::path::Path) -> String {
    p.file_stem().unwrap().to_string_lossy().to_string()
}

#[test]
fn every_file_is_planned() {
    let Some(files) = files() else { return };
    let missing: Vec<String> = files.iter().map(|f| stem(f)).filter(|n| !PLANNED.iter().any(|p| p.0 == n)).collect();
    assert!(missing.is_empty(), "files no task covers: {missing:?}");
}

/// A partial fetch must not pass quietly: when there are vectors, every PLANNED file is there.
#[test]
fn every_planned_file_is_present() {
    let Some(files) = files() else { return };
    let names: Vec<String> = files.iter().map(|f| stem(f)).collect();
    let missing: Vec<&str> = PLANNED.iter().map(|p| p.0).filter(|m| !names.iter().any(|n| n == m)).collect();
    assert!(missing.is_empty(), "PLANNED files missing from {}: {missing:?}", dir().display());
}

/// Every file, or with `M68K_ONLY=MOVE.w,LEA` only those; `M68K_SHOW=<n>` prints the first n
/// failures of each file instead of one.
#[test]
fn vectors() {
    let Some(files) = files() else { return };
    let only = std::env::var("M68K_ONLY").unwrap_or_default();
    let only: Vec<&str> = only.split(',').filter(|s| !s.is_empty()).collect();
    let unknown: Vec<&&str> = only.iter().filter(|o| !files.iter().any(|f| stem(f) == **o)).collect();
    assert!(unknown.is_empty(), "M68K_ONLY names no file: {unknown:?}");
    let show: usize = std::env::var("M68K_SHOW").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut failed = vec![];
    for f in files {
        let name = stem(&f);
        if !only.is_empty() && !only.contains(&name.as_str()) {
            continue;
        }
        let tests = parse(&std::fs::read_to_string(&f).unwrap());
        let (mut fails, mut skips, mut shown) = (0, 0, vec![]);
        for t in &tests {
            let key = (name.as_str(), t.name.as_str());
            if BAD_DATA.contains(&key) {
                skips += 1;
                continue;
            }
            let hardware = as_hardware(&name, t);
            match run(hardware.as_ref().unwrap_or(t), extra_clocks(&name, &t.name)) {
                Ok(()) => {}
                Err(e) => {
                    fails += 1;
                    if shown.len() < show {
                        shown.push(format!("{}: {e}", t.name));
                    }
                }
            }
        }
        eprintln!(
            "{name}: {}/{} pass, {skips} skipped, {fails} fail{}",
            tests.len() - fails - skips,
            tests.len(),
            shown.iter().map(|f| format!("\n    {f}")).collect::<String>()
        );
        if fails > 0 {
            failed.push(format!("{name}: {}", shown.first().map_or("(M68K_SHOW=0)", |s| s.as_str())));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_idle_entries_parse_as_one() {
        let t = parse(
            "T x
X n 2
X n 4
X r 4 6 C04 w 4E71
X n 1
L 11
",
        );
        assert_eq!(t[0].tx, [Tx::Idle(6), Tx::Bus('r', 4, 6, 0xC04, false, 0x4E71), Tx::Idle(1)]);
    }

    #[test]
    fn a_tas_pair_is_one_entry_and_two_reads_are_not() {
        let r = |a| (Tx::Bus('t', 4, 5, a, true, 0x01), false);
        let w = |a| (Tx::Bus('t', 4, 5, a, true, 0x81), true);
        assert_eq!(
            merge_rmw(vec![r(0x2000), (Tx::Idle(2), false), w(0x2000)]),
            [Tx::Bus('t', 10, 5, 0x2000, true, 0x81)]
        );
        let two = merge_rmw(vec![r(0x2000), r(0x2000)]);
        assert_eq!(two.len(), 2, "a read followed by a read is not a read-modify-write");
        let apart = merge_rmw(vec![r(0x2000), w(0x2002)]);
        assert_eq!(apart.len(), 2, "different addresses are not one cycle");
    }
}
