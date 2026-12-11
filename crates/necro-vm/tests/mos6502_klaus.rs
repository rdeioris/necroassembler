//! Klaus Dormann's 6502 tests (fetched into target/6502-tests/klaus by
//! tools/vm/fetch-6502-tests.py; GPL-3.0, never committed), run on the core over 64 KB of RAM.
//!
//! - The functional test: every documented opcode and addressing mode, the flags and the stack.
//!   It ends in a `JMP *` trap: the success trap, or one of many error traps whose address the
//!   listing explains.
//! - Bruce Clark's decimal test (public domain), which the script fetches as source: it is
//!   translated here into necroassembler's syntax and assembled at test time. It checks ADC and
//!   SBC in decimal mode over every operand pair and carry; ERROR = 0 when it passes.
//!
//!     cargo test --release -p necro-vm --test mos6502_klaus -- --ignored --nocapture

use necro_vm::mos6502::{Mos6502, Mos6502Bus, Tick, Variant};
use std::collections::HashMap;
use std::path::PathBuf;

/// The functional test's success trap, `jmp *` after `success` in 6502_functional_test.lst
/// (line 13377 of the listing at the pinned commit: `3469 : 4c6934  jmp *  ;test passed`).
const FUNCTIONAL_SUCCESS: u16 = 0x3469;
/// Where the functional test starts (`code_segment` in the listing).
const FUNCTIONAL_START: u16 = 0x0400;
/// A bound well over a passing run (the functional test takes about 96 million cycles, the decimal
/// test about 60 million), so a core that loops elsewhere still ends with a report.
const MAX_CYCLES: u64 = 200_000_000;

struct Ram(Vec<u8>);

impl Mos6502Bus for Ram {
    fn read(&mut self, addr: u16) -> u8 {
        self.0[addr as usize]
    }
    fn write(&mut self, addr: u16, v: u8) {
        self.0[addr as usize] = v;
    }
    fn irq(&self) -> bool {
        false
    }
    fn nmi(&self) -> bool {
        false
    }
    fn peek(&self, addr: u16) -> u8 {
        self.0[addr as usize]
    }
}

/// How a run ended.
#[derive(Debug, PartialEq)]
enum End {
    /// An instruction jumped to itself: the address of the trap.
    Trap(u16),
    /// The core jammed on an opcode at an address.
    Jammed(u8, u16),
    /// `MAX_CYCLES` ran out; the address of the last instruction.
    TooLong(u16),
}

/// Runs from `start` until an instruction leaves PC at its own address twice in a row (a `JMP *`
/// trap), the core jams, or `MAX_CYCLES` pass.
fn run(ram: &mut Ram, start: u16, variant: Variant) -> (End, u64) {
    let mut cpu = Mos6502::new(variant);
    cpu.set_pc(start);
    let mut same = 0;
    for cycle in 1..=MAX_CYCLES {
        match cpu.tick(ram) {
            Tick::Retired { pc } => {
                same = if cpu.pc == pc { same + 1 } else { 0 };
                if same == 2 {
                    return (End::Trap(pc), cycle);
                }
            }
            Tick::Jammed => return (End::Jammed(cpu.jammed.unwrap_or(0), cpu.instr_pc()), cycle),
            _ => {}
        }
    }
    (End::TooLong(cpu.instr_pc()), MAX_CYCLES)
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/6502-tests/klaus")
}

/// The listing's line for `addr`, to explain an error trap.
fn listing_line(addr: u16) -> String {
    let lst = std::fs::read_to_string(dir().join("6502_functional_test.lst")).unwrap_or_default();
    let key = format!("{addr:04x} :");
    lst.lines().find(|l| l.starts_with(&key)).map_or_else(|| "(not in the listing)".into(), |l| l.trim().into())
}

#[test]
#[ignore = "needs target/6502-tests/klaus (tools/vm/fetch-6502-tests.py); about 96 million cycles"]
fn functional() {
    let Ok(bin) = std::fs::read(dir().join("6502_functional_test.bin")) else {
        eprintln!("skipped: no functional test in {} (run tools/vm/fetch-6502-tests.py)", dir().display());
        return;
    };
    assert_eq!(bin.len(), 0x10000, "the functional test's image is 64 KB, loaded at $0000");
    let mut ram = Ram(bin);
    let (end, cycles) = run(&mut ram, FUNCTIONAL_START, Variant::Nmos);
    eprintln!("functional test: {end:x?} after {cycles} cycles");
    match end {
        End::Trap(FUNCTIONAL_SUCCESS) => {}
        End::Trap(pc) => panic!("error trap at ${pc:04X} after {cycles} cycles: {}", listing_line(pc)),
        End::Jammed(op, pc) => panic!("jammed on opcode {op:02X} at ${pc:04X} after {cycles} cycles"),
        End::TooLong(pc) => panic!("no trap in {cycles} cycles (last at ${pc:04X})"),
    }
}

/// The decimal test's source in necroassembler's syntax: its `if` blocks resolved with the
/// configuration at its top, the zero-page `ds` variables made equates, the `end_of_test` macro
/// (a 65C02 STP) replaced by a `JMP *` trap, directives given their dot and labels their colon.
fn translate(src: &str) -> String {
    let mut vars: HashMap<String, i64> = HashMap::new();
    let mut out = vec![];
    // the enclosing `if`s' values, the macro being skipped, the bss section's address
    let mut ifs: Vec<bool> = vec![];
    let (mut in_macro, mut bss) = (false, None::<i64>);
    for raw in src.lines() {
        let line = raw.split(';').next().unwrap().trim_end();
        let words: Vec<&str> = line.split_whitespace().collect();
        let first = words.first().map(|w| w.to_lowercase()).unwrap_or_default();
        match first.as_str() {
            "if" => {
                let (name, op, value) = (words[1], words[2], words[3].parse::<i64>().unwrap());
                let v = *vars.get(name).unwrap_or_else(|| panic!("unknown {name} in an if"));
                ifs.push(if op == "=" { v == value } else { v != value });
                continue;
            }
            "endif" => {
                ifs.pop();
                continue;
            }
            _ => {}
        }
        if ifs.contains(&false) {
            continue;
        }
        if in_macro {
            in_macro = first != "endm";
            continue;
        }
        match (words.as_slice(), first.as_str()) {
            ([], _) => {}
            ([_, "macro"], _) => in_macro = true,
            (_, "bss") => bss = Some(0),
            (_, "code") => bss = None,
            (_, "end") => {}
            (_, "end_of_test") => out.push("        JMP *".to_string()),
            ([_, value], "org") => match bss {
                Some(_) => bss = Some(value.parse().unwrap()),
                None => out.push(format!("        .org {value}")),
            },
            ([name, "ds", n], _) => {
                let at = bss.expect("ds only in the bss section");
                out.push(format!("{name} = {at}"));
                bss = Some(at + n.parse::<i64>().unwrap());
            }
            ([name, "=", value], _) => {
                vars.insert(name.to_string(), value.parse().unwrap());
                out.push(line.to_string());
            }
            // a label starts in column 0 and takes a colon here
            _ if !line.starts_with(char::is_whitespace) => {
                let (label, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                out.push(format!("{label}:{rest}"));
            }
            _ => out.push(line.to_string()),
        }
    }
    out.join("\n") + "\n"
}

#[test]
#[ignore = "needs target/6502-tests/klaus (tools/vm/fetch-6502-tests.py); about 60 million cycles"]
fn decimal() {
    let Ok(src) = std::fs::read_to_string(dir().join("6502_decimal_test.a65")) else {
        eprintln!("skipped: no decimal test in {} (run tools/vm/fetch-6502-tests.py)", dir().display());
        return;
    };
    let out = necroassembler::assemble_str(&translate(&src), "6502", &necroassembler::source::NoFs)
        .unwrap_or_else(|e| panic!("the translated decimal test doesn't assemble:\n{e}"));
    let sym = |n: &str| out.symbols.iter().find(|s| s.0 == n).unwrap_or_else(|| panic!("no symbol {n}")).1 as u16;
    let (test, done, error) = (sym("TEST"), sym("DONE"), sym("ERROR"));
    let mut ram = Ram(vec![0; 0x10000]);
    ram.0[test as usize..test as usize + out.bytes.len()].copy_from_slice(&out.bytes);
    let (end, cycles) = run(&mut ram, test, Variant::Nmos);
    eprintln!("decimal test: {end:x?} after {cycles} cycles, ERROR = {}", ram.0[error as usize]);
    match end {
        End::Trap(pc) if pc == done => assert_eq!(ram.0[error as usize], 0, "ERROR is set: a decimal result differs"),
        End::Trap(pc) => panic!("trapped at ${pc:04X}, not at DONE (${done:04X})"),
        End::Jammed(op, pc) => panic!("jammed on opcode {op:02X} at ${pc:04X} after {cycles} cycles"),
        End::TooLong(pc) => panic!("no end in {cycles} cycles (last at ${pc:04X})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_translation_resolves_ifs_macros_and_variables() {
        let src = "opt = 1\nend_of_test macro\n db $db\n endm\n bss\n org 0\nN1 ds 1 ; x\nN2 ds 2\n code\n \
                   org $200\nTEST lda N2\n if opt = 1\n ldx #1\n endif\n if opt != 1\n ldx #2\n endif\nDONE\n \
                   end_of_test\n end TEST\n";
        let t = translate(src);
        assert_eq!(
            t,
            "opt = 1\nN1 = 0\nN2 = 1\n        .org $200\nTEST:lda N2\n ldx #1\nDONE:\n        JMP *\n",
            "{t}"
        );
    }

    #[test]
    fn a_self_jump_is_a_trap() {
        let mut ram = Ram(vec![0; 0x10000]);
        ram.0[0x200..0x203].copy_from_slice(&[0x4C, 0x00, 0x02]);
        assert_eq!(run(&mut ram, 0x200, Variant::Nmos).0, End::Trap(0x200));
        ram.0[0x200] = 0x02;
        assert_eq!(run(&mut ram, 0x200, Variant::Nmos).0, End::Jammed(0x02, 0x200));
    }
}
