//! The 68000's disassembler against the assembler, and its timing against the reference docs
//! (tools/docs/data/cpu/68000.json).

use necro_vm::genesis::m68k::bus::{Access, CpuBus, Kind, Reply};
use necro_vm::genesis::m68k::disasm::disasm;
use necro_vm::genesis::m68k::M68k;
use necro_vm::Trace;
use necroassembler::assembler_for;
use necroassembler::source::StdFs;
use std::collections::HashMap;

fn doc() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/docs/data/cpu/68000.json")).unwrap()
}

/// An example of the doc with its placeholders made concrete.
fn concrete(e: &str) -> String {
    e.replace("abs.W", "$1234")
        .replace("abs.L", "$123456")
        .replace("label", "*+8")
        .replace("#imm", "#3")
        .replace("#q", "#3")
        .replace("#disp", "#-8")
        .replace("d16", "16")
        .replace("d8", "8")
}

/// Every `"example": "..."` of the doc, with its placeholders made concrete.
fn examples(doc: &str) -> Vec<String> {
    doc.split("\"example\": \"").skip(1).map(|s| concrete(s.split('"').next().unwrap())).collect()
}

/// The bytes of one instruction, or None if the assembler refuses it. The `genesis` target gives
/// the bare bytes: it only builds a ROM header when the source asks for one with `.cartridge`.
fn assemble(line: &str) -> Option<Vec<u8>> {
    let fs = StdFs { include_paths: vec![] };
    let asm = assembler_for("genesis", &fs)?;
    asm.assemble_source("t.s", &format!("\t{line}\n")).ok().map(|o| o.bytes)
}

#[test]
fn disassembly_assembles_back_to_the_same_bytes() {
    let mut refused = vec![];
    for ex in examples(&doc()) {
        let Some(bytes) = assemble(&ex) else {
            refused.push(ex);
            continue;
        };
        let word = |a: u32| u16::from_be_bytes([bytes[a as usize], bytes[a as usize + 1]]);
        let (text, len) = disasm(0, &word);
        assert_eq!(len as usize, bytes.len(), "{ex} -> {text}");
        assert_eq!(assemble(&text), Some(bytes), "{ex} -> {text}");
    }
    assert!(refused.len() < 5, "examples the assembler refuses after substitution: {refused:?}");
}

/// A form of the doc: its syntax, example, cycles and notes.
struct Form {
    syntax: String,
    example: String,
    cycles: String,
    notes: String,
}

/// The value of `"key": "..."` in `obj`, or "".
fn field(obj: &str, key: &str) -> String {
    obj.split(&format!("\"{key}\": \"")).nth(1).map(|s| s.split('"').next().unwrap().to_string()).unwrap_or_default()
}

/// Every form, in order (each form is an object of its own, with no braces inside).
fn forms(doc: &str) -> Vec<Form> {
    doc.split("\"syntax\": \"")
        .skip(1)
        .map(|s| {
            let obj = format!("\"syntax\": \"{}", s.split('}').next().unwrap());
            Form {
                syntax: field(&obj, "syntax"),
                example: field(&obj, "example"),
                cycles: field(&obj, "cycles"),
                notes: field(&obj, "notes"),
            }
        })
        .collect()
}

/// A plain figure: "4" or "8 / 12".
fn plain(cycles: &str) -> Option<Vec<u32>> {
    let v: Vec<u32> = cycles.split(" / ").map(|f| f.parse().ok()).collect::<Option<_>>()?;
    (v.len() <= 2).then_some(v)
}

/// Memory, zeroes where nothing was put, answering every cycle without a wait.
#[derive(Default)]
struct Bus {
    mem: HashMap<u32, u8>,
}

impl Bus {
    fn byte(&self, a: u32) -> u8 {
        *self.mem.get(&(a & 0xFF_FFFF)).unwrap_or(&0)
    }
}

impl CpuBus for Bus {
    fn access(&mut self, a: &Access, _t: &mut Trace, _cycle: u64) -> Reply {
        let addr = a.addr & 0xFF_FFFF;
        Reply::Ready(match (a.kind, a.byte) {
            (Kind::Write, true) => {
                self.mem.insert(addr, a.value as u8);
                0
            }
            (Kind::Write, false) => {
                self.mem.insert(addr, (a.value >> 8) as u8);
                self.mem.insert((addr + 1) & 0xFF_FFFF, a.value as u8);
                0
            }
            (Kind::Iack, _) => 0xFFFF,
            (_, true) => self.byte(addr) as u16,
            (_, false) => (self.byte(addr) as u16) << 8 | self.byte(addr + 1) as u16,
        })
    }
    fn ipl(&self) -> u8 {
        0
    }
    fn bus_requested(&self) -> bool {
        false
    }
}

/// One run of a form: the example, the condition codes and D1 to start with, and the figure.
struct Case {
    example: String,
    ccr: u16,
    d1: u32,
    figure: u32,
    what: &'static str,
}

const Z: u16 = 0x04;
const V: u16 = 0x02;

/// The runs that check a form's figures. The second of two figures is a long's, or the case the
/// note names: taken / not taken (BEQ: Z set / clear), false / true (SEQ: Z clear / set), no
/// trap / trap (TRAPV: V clear / set), bit 0-15 / 16-31 (a bit operation on a register).
fn cases(f: &Form, figures: &[u32]) -> Result<Vec<Case>, String> {
    let ex = concrete(&f.example);
    let (a, b) = (figures[0], *figures.last().unwrap());
    let case = |example: &str, ccr, d1, figure, what| Case { example: example.to_string(), ccr, d1, figure, what };
    let mnemonic = ex.split(' ').next().unwrap();
    if figures.len() == 1 {
        return Ok(vec![case(&ex, 0, 0, a, "")]);
    }
    if f.notes.starts_with("taken / not taken") {
        if !mnemonic.starts_with("beq") {
            return Err("taken / not taken on a condition other than EQ".into());
        }
        return Ok(vec![case(&ex, Z, 0, a, " (taken)"), case(&ex, 0, 0, b, " (not taken)")]);
    }
    if f.notes.starts_with("false / true") {
        if mnemonic != "seq" {
            return Err("false / true on a condition other than EQ".into());
        }
        return Ok(vec![case(&ex, 0, 0, a, " (false)"), case(&ex, Z, 0, b, " (true)")]);
    }
    if f.notes.starts_with("no trap / trap") {
        return Ok(vec![case(&ex, 0, 0, a, " (no trap)"), case(&ex, V, 0, b, " (trap)")]);
    }
    if ["btst", "bchg", "bclr", "bset"].contains(&mnemonic) && ex.ends_with(",d0") {
        // the example's bit is 3 (#3) or D1's 0; the high half takes bit 19 or D1 = 16
        let high = ex.replace("#3,", "#19,");
        return Ok(vec![case(&ex, 0, 0, a, " (bit 0-15)"), case(&high, 0, 16, b, " (bit 16-31)")]);
    }
    // every size the syntax lists: byte and word take the first figure, long the second
    let sizes = f.syntax.split(' ').next().unwrap().to_ascii_lowercase();
    let Some((base, _)) = mnemonic.split_once('.') else {
        return Err("two figures but no size".into());
    };
    // MOVE.L #-128..127,Dn would be assembled as MOVEQ
    let ex = if base == "move" { ex.replace("#3,", "#$80,") } else { ex.clone() };
    let runs = [(".b", a), (".w", a), (".l", b)]
        .into_iter()
        .filter(|(s, _)| sizes.contains(s))
        .map(|(s, figure)| case(&ex.replacen(mnemonic, &format!("{base}{s}"), 1), 0, 0, figure, ""))
        .collect();
    Ok(runs)
}

/// The clocks the instruction takes, from its first clock to the one it retires on.
fn clocks(c: &Case) -> Result<u32, String> {
    let bytes = assemble(&c.example).ok_or("the assembler refuses it")?;
    let mut bus = Bus::default();
    for (i, b) in bytes.iter().enumerate() {
        bus.mem.insert(0x1000 + i as u32, *b);
    }
    let word = |i: usize| bytes.get(i).map_or(0, |&h| (h as u16) << 8 | *bytes.get(i + 1).unwrap_or(&0) as u16);
    let mut cpu = M68k::new();
    cpu.a[7] = 0xFF_0000;
    cpu.d[1] = c.d1;
    cpu.set_sr(0x2700 | c.ccr);
    cpu.begin_at(0x1000, word(0), word(2));
    let mut trace = Trace::default();
    for n in 0..10_000u64 {
        cpu.tick(&mut bus, &mut trace, n);
        if let Some(h) = &cpu.halted {
            return Err(format!("halted: {h}"));
        }
        if cpu.retired.is_some() {
            return Ok(n as u32 + 1);
        }
    }
    Err("never retired".into())
}

/// The cycle counts of `68000.json`'s forms that have a plain figure ("4", or "8 / 12" = byte and
/// word / long) against the machine, run with no wait. Forms with "+ea", "n", "+p" or a range are
/// skipped. Every difference is listed, then the test fails if there was one.
#[test]
fn documented_cycle_counts_match_the_machine() {
    let mut wrong = vec![];
    let mut skipped = vec![];
    let mut checked = 0;
    for f in forms(&doc()) {
        let Some(figures) = plain(&f.cycles) else {
            // only figures that depend on the operand (+ea, +4n, max.) or DBcc's three cases
            let dbcc = f.syntax.starts_with("DBcc") && f.cycles.split(" / ").count() == 3;
            if f.cycles.contains('+') || f.cycles.contains("max.") || dbcc {
                skipped.push(format!("{} ({})", f.syntax, f.cycles));
            } else {
                wrong.push(format!("{}: cycles {:?} is neither plain nor skippable", f.syntax, f.cycles));
            }
            continue;
        };
        let cases = match cases(&f, &figures) {
            Ok(c) => c,
            Err(e) => {
                wrong.push(format!("{}: {e}", f.example));
                continue;
            }
        };
        for c in cases {
            checked += 1;
            match clocks(&c) {
                Ok(n) if n == c.figure => {}
                Ok(n) => wrong.push(format!("{}{}: doc {}, machine {n}", c.example, c.what, c.figure)),
                Err(e) => wrong.push(format!("{}{}: {e}", c.example, c.what)),
            }
        }
    }
    println!("{checked} runs checked; skipped (no plain figure): {}", skipped.join(", "));
    assert!(checked > 100, "only {checked} runs");
    assert!(wrong.is_empty(), "{} differences:\n{}", wrong.len(), wrong.join("\n"));
}
