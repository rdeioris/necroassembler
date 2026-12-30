//! The 68000's part of a machine's state JSON, for the debugger's right column: the registers, SR
//! and its flags by name, IRD and IRC, the instruction running and the prefetched one with their
//! source lines, the one that retired on this cycle and the address after it, the bus cycle in
//! progress, the wait cause and the exception being processed. The
//! Mega Drive and the Amiga both give it as their `cpu` field.
//!
//! Every address and PC is 24 bits, written as 6 hex digits: only A23-A1 go out.

use super::bus::{CpuBus, Kind};
use super::disasm::disasm;
use super::{kind_name, M68k};
use crate::json::{arr, hex, obj, str};

const MASK: u32 = 0xFF_FFFF;

fn h4(v: u16) -> String {
    format!("\"{v:04X}\"")
}

fn h6(v: u32) -> String {
    format!("\"{:06X}\"", v & MASK)
}

/// SR's set flags by name, and the interrupt mask always: `S I=7 Z`.
pub fn flags(sr: u16) -> String {
    let mut f = vec![];
    if sr & 0x8000 != 0 {
        f.push("T".to_string());
    }
    if sr & 0x2000 != 0 {
        f.push("S".to_string());
    }
    f.push(format!("I={}", sr >> 8 & 7));
    for (bit, name) in [(4, "X"), (3, "N"), (2, "Z"), (1, "V"), (0, "C")] {
        if sr >> bit & 1 != 0 {
            f.push(name.to_string());
        }
    }
    f.join(" ")
}

/// The 68000 as the debugger's state JSON gives it (the Mega Drive's shape, unchanged): d, a, usp,
/// ssp, pc, sr, flags, ird, irc, instr {pc, text, file, line}, next {pc, file, line}, retired {pc,
/// text, after, file, line}, bus, wait, exception. Addresses are 24 bits; `line_of` takes a 24-bit address.
pub fn cpu_json(cpu: &M68k, bus: &impl CpuBus, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
    let source = |f: &mut Vec<(&str, String)>, pc: u32| {
        if let Some((file, line)) = line_of(pc & MASK) {
            f.push(("file", str(&file)));
            f.push(("line", line.to_string()));
        }
    };
    let running = cpu.opcode().map(|op| (cpu.instr_pc() & MASK, op));
    let instr = match running {
        None => "null".to_string(),
        Some((pc, op)) => {
            let mut f = vec![("pc", h6(pc)), ("text", str(&cpu.instr_text(op, bus)))];
            source(&mut f, pc);
            obj(&f)
        }
    };
    // the instruction in IRD, once the running one's `Ir` has latched it
    let next = if cpu.next_latched() {
        let mut f = vec![("pc", h6(cpu.ird_pc))];
        source(&mut f, cpu.ird_pc);
        obj(&f)
    } else {
        "null".to_string()
    };
    // the instruction that retired on this cycle (where a breakpoint or a step stops), and the
    // address after it, in address order (where a call returns to)
    let retired = match cpu.retired {
        None => "null".to_string(),
        Some(pc) => {
            let pc = pc & MASK;
            let (text, len) = disasm(pc, &|a| bus.peek(a & MASK).unwrap_or(0));
            let mut f = vec![("pc", h6(pc)), ("text", str(&text)), ("after", h6(pc + len))];
            source(&mut f, pc);
            obj(&f)
        }
    };
    // the cycle's clock: a cycle is 4 clocks, and wait clocks after the third while waiting
    let bus_cycle = match cpu.current {
        None => "null".to_string(),
        Some((a, clock)) => {
            let size = if a.byte { "b" } else { "w" };
            let k = clock as u32 + 1;
            let at =
                if cpu.waiting.is_some() && k >= 3 { format!("clock {k}, waiting") } else { format!("clock {k} of 4") };
            let what = if a.rmw && a.kind == Kind::Read { "tas" } else { kind_name(a.kind) };
            str(&format!("{what}.{size} {:06X} ({at})", a.addr & MASK))
        }
    };
    // A7 is the active one; the field of the active one is stale
    let (usp, ssp) = if cpu.supervisor() { (cpu.usp, cpu.a[7]) } else { (cpu.a[7], cpu.ssp) };
    let opt = |s: Option<String>| s.map_or_else(|| "null".to_string(), |s| str(&s));
    obj(&[
        ("d", arr(cpu.d.iter().map(|&v| hex(v)))),
        ("a", arr(cpu.a.iter().map(|&v| hex(v)))),
        ("usp", h6(usp)),
        ("ssp", h6(ssp)),
        ("pc", h6(cpu.pc)),
        ("sr", h4(cpu.sr)),
        ("flags", str(&flags(cpu.sr))),
        ("ird", h4(cpu.ird)),
        ("irc", h4(cpu.irc)),
        ("instr", instr),
        ("next", next),
        ("retired", retired),
        ("bus", bus_cycle),
        ("wait", opt(cpu.waiting.map(str::to_string))),
        ("exception", opt(cpu.processing())),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::m68k::testbus::TestBus;

    #[test]
    fn flags_name_the_set_bits_and_the_mask() {
        assert_eq!(flags(0x2704), "S I=7 Z");
        assert_eq!(flags(0x8011), "T I=0 X C");
    }

    #[test]
    fn a_fresh_core_is_in_reset() {
        let mut bus = TestBus::default();
        bus.set_long(0, 0x0000_1000);
        bus.set_long(4, 0x0000_0200);
        bus.set_word(0x200, 0x7005); // moveq #5,d0
        let cpu = M68k::new();
        let s = cpu_json(&cpu, &bus, &|_| None);
        assert!(s.contains("\"instr\":null"), "{s}");
        assert!(s.contains("\"exception\":\"reset\""), "{s}");
        assert!(s.contains("\"wait\":null"), "{s}");
    }
}
