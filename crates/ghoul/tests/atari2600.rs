//! Compiled programs on necro-vm's Atari 2600.

mod common;

use common::*;
use necro_vm::atari2600::timing::{CPU_PER_LINE, LINES_NTSC};
use necro_vm::atari2600::Atari2600;
use necro_vm::{fnv64, Machine, Trace, FNV_START};

/// Runs a program for so many frames; also gives the cycle each began at.
fn run(rom: &[u8], what: &str, frames: u64) -> (Atari2600, Vec<u64>) {
    let mut m = Atari2600::new(rom).unwrap();
    let mut t = Trace::default();
    let mut starts = vec![];
    while (starts.len() as u64) < frames {
        let before = m.bus.tia.frame_count;
        m.tick(&mut t);
        assert!(m.take_stop().is_none() && m.halted().is_none(), "{what}: stopped at cycle {}", m.cycle());
        assert!(m.cycle() < (frames + 2) * LINES_NTSC * CPU_PER_LINE, "{what}: its frames don't end");
        if m.bus.tia.frame_count != before {
            starts.push(m.cycle());
        }
    }
    (m, starts)
}

/// The variables start at $80, and the stack is at the other end.
#[test]
fn a_program_runs() {
    let source = "let result: u16 @ $90\nfn fib(n: u8) -> u16 { let a1: u16 = 0\nlet b: u16 = 1\n\
                  for i in 0..n { let c = a1 + b\na1 = b\nb = c }\nreturn a1 }\n\
                  fn main() { if fib(20) == 6765 { result = 0x600D } else { result = 1 }\n\
                  while true { *VSYNC = 2\n*WSYNC = 0\n*VSYNC = 0\nfor i in 0..200 { *WSYNC = 0 } } }";
    let (m, _) = run(&build(source, "atari2600").bytes, source, 3);
    assert_eq!(u16::from_le_bytes([m.peek(0x90), m.peek(0x91)]), PASS);
}

/// A kernel in `asm`, with the game logic in Ghoul: every frame has 262 lines. Looked at on 2026-12-30:
/// bands of colour from green to brown over 192 lines, black above and below, and a white ship in them.
#[test]
fn stripes() {
    let rom = program("stripes.ghoul", "atari2600").bytes;
    assert_eq!(rom.len(), 0x1000);
    let (m, starts) = run(&rom, "stripes.ghoul", 60);
    let lines: Vec<u64> = starts.windows(2).map(|w| (w[1] - w[0]) / CPU_PER_LINE).collect();
    assert_eq!(lines, [LINES_NTSC; 59]);
    assert_eq!(fnv64(FNV_START, m.bus.tia.frame.bytes()), 6032633223206895397);
}
