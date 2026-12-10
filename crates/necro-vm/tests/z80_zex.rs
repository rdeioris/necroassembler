//! zexdoc and zexall, Frank Cringle's Z80 instruction exercisers (fetched into target/zex by
//! tools/vm/fetch-z80-tests.py; never committed), on a CP/M stub: 64 KB of RAM, the .com at $0100,
//! a `RET` at $0005 (the BDOS entry) with the word after it the top of the stack the program takes,
//! BDOS functions 2 (print E) and 9 (print the string at DE up to `$`) answered when the Z80 is
//! about to run $0005, and a jump to $0000 (warm boot) ending the run. zexdoc checks the documented
//! flags, zexall all of them (Y and X included). Each runs billions of T-states, so the tests are
//! ignored unless built in release (`cargo test -p necro-vm --release --test z80_zex`). They skip
//! when the files are missing.

use necro_vm::z80::{Access, Tick, Z80Bus, Z80};
use std::path::PathBuf;

struct Cpm {
    mem: Vec<u8>,
}

impl Z80Bus for Cpm {
    fn read(&mut self, addr: u16) -> Access {
        Access::Ready(self.mem[addr as usize])
    }
    fn write(&mut self, addr: u16, v: u8) -> Access {
        self.mem[addr as usize] = v;
        Access::Ready(0)
    }
    fn io_read(&mut self, _port: u16) -> Access {
        Access::Ready(0xFF)
    }
    fn io_write(&mut self, _port: u16, _v: u8) -> Access {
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

/// Runs a .com to its warm boot; what it printed (also printed as it goes: a run takes minutes).
fn run_com(com: &[u8]) -> String {
    let mut bus = Cpm { mem: vec![0; 0x10000] };
    bus.mem[0x100..0x100 + com.len()].copy_from_slice(com);
    // BDOS: RET, and the word at 6 (the BDOS address, which a program takes as its top of memory)
    bus.mem[5] = 0xC9;
    bus.mem[6] = 0x00;
    bus.mem[7] = 0xF0;
    let mut c = Z80::new();
    c.sp = 0xF000;
    c.set_pc(0x100);
    let mut out = String::new();
    loop {
        if let Tick::Retired { .. } = c.tick(&mut bus) {
            match c.pc {
                0x0000 => return out,
                0x0005 => match c.bc as u8 {
                    2 => {
                        out.push(c.de as u8 as char);
                        eprint!("{}", c.de as u8 as char);
                    }
                    9 => {
                        let mut a = c.de;
                        while bus.mem[a as usize] != b'$' {
                            out.push(bus.mem[a as usize] as char);
                            eprint!("{}", bus.mem[a as usize] as char);
                            a = a.wrapping_add(1);
                        }
                    }
                    f => panic!("BDOS function {f} not emulated"),
                },
                _ => {}
            }
        }
    }
}

fn exerciser(name: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/zex").join(name);
    let Ok(com) = std::fs::read(&path) else {
        eprintln!("skipped: no {} (run tools/vm/fetch-z80-tests.py)", path.display());
        return;
    };
    let out = run_com(&com);
    assert!(!out.contains("ERROR"), "{name} reports errors:\n{out}");
    // the result lines: "<name>.... OK" or "<name>.... ERROR **** crc expected:... found:..."
    let results: Vec<&str> = out.lines().filter(|l| l.contains("....")).collect();
    assert!(results.len() >= 60, "{name}: {} result lines", results.len());
    for l in &results {
        assert!(l.trim_end().ends_with("OK"), "{name}: {l}");
    }
    assert!(out.contains("Tests complete"), "{name} did not finish:\n{out}");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "billions of T-states: run in release")]
fn zexdoc() {
    exerciser("zexdoc.com");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "billions of T-states: run in release")]
fn zexall() {
    exerciser("zexall.com");
}
