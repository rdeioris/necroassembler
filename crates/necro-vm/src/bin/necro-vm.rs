//! necro-vm on the command line, for comparing with MAME (tools/vm/compare.py):
//!
//!     necro-vm trace PROGRAM.EXE [--bios openbios.bin --symbols openbios.sym] [--cycles N]
//!                                [--out trace.txt] [--ram ram.bin]
//!
//! Runs the PlayStation for N cycles (default 2 frames) and writes "cycle pc" for every
//! instruction that finishes, from the first time the EXE's entry point does on, then the 2 MB
//! of RAM. Stops early, with the reason on stderr, if the machine halts.

use necro_vm::psx::symbols::Symbols;
use necro_vm::psx::{Bios, Psx};
use necro_vm::{Machine, Trace};
use std::io::Write;
use std::process::exit;

fn fail(msg: &str) -> ! {
    eprintln!("necro-vm: {msg}");
    exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("trace") || args.len() < 2 {
        fail("usage: necro-vm trace PROGRAM.EXE [--bios FILE --symbols FILE] [--cycles N] [--out FILE] [--ram FILE]");
    }
    let mut opt = std::collections::HashMap::new();
    let mut k = 2;
    while k < args.len() {
        let Some(name) = args[k].strip_prefix("--") else { fail(&format!("unexpected argument '{}'", args[k])) };
        let Some(v) = args.get(k + 1) else { fail(&format!("--{name} needs a value")) };
        opt.insert(name.to_string(), v.clone());
        k += 2;
    }
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    let exe = read(&args[1]);
    let bios = opt.get("bios").map(|p| Bios {
        rom: read(p),
        symbols: opt.get("symbols").map(|s| Symbols::parse(&String::from_utf8_lossy(&read(s)))).unwrap_or_default(),
    });
    let cycles: u64 = opt.get("cycles").map(|c| c.parse().unwrap_or_else(|_| fail("--cycles: not a number"))).unwrap_or(2 * 571_212);
    let mut psx = Psx::new(&exe, bios).unwrap_or_else(|e| fail(&e));
    psx.breakpoints.clear();
    let entry = psx.exe.pc;
    let mut out: Box<dyn Write> = match opt.get("out") {
        Some(p) => Box::new(std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(&format!("{p}: {e}"))))),
        None => Box::new(std::io::BufWriter::new(std::io::stdout())),
    };
    let mut trace = Trace::default();
    let mut started = false;
    while psx.cycle() < cycles {
        psx.tick(&mut trace);
        if let Some(why) = psx.halted() {
            eprintln!("necro-vm: stopped at cycle {}: {why}", psx.cycle());
            break;
        }
        if let Some(pc) = psx.retired() {
            started |= pc == entry;
            if started {
                writeln!(out, "{} {pc:08X}", psx.cycle() - 1).unwrap();
            }
        }
    }
    out.flush().unwrap();
    if let Some(p) = opt.get("ram") {
        std::fs::write(p, psx.sys.ram.bytes()).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    }
}
