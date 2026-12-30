//! Compiled programs on necro-vm's NES.

mod common;

use common::*;
use necro_vm::nes::Nes;
use necro_vm::{fnv64, Machine, Trace, FNV_START};
use necroassembler::Output;

fn run(rom: &[u8], what: &str, until: impl Fn(&Nes) -> bool) -> Nes {
    let mut n = Nes::new(rom).unwrap();
    let mut t = Trace::default();
    while !until(&n) {
        n.tick(&mut t);
        assert!(n.take_stop().is_none() && n.halted().is_none(), "{what}: stopped at cycle {}", n.cycle());
        assert!(n.bus.ppu.frame_count < 200, "{what}: goes on for too long");
    }
    n
}

fn passes(source: &str) {
    let result = |n: &Nes| u16::from_le_bytes([n.peek(0x700), n.peek(0x701)]);
    let n = run(&build(source, "nes").bytes, source, |n| n.bus.ppu.frame_count == 5);
    assert_eq!(result(&n), PASS, "{source}");
}

#[test]
fn a_program_runs() {
    passes(
        "let result: u16 @ $0700\nlet n: u32\nconst squares: [u16; 5] = [0, 1, 4, 9, 16]\n\
         fn square(x1: u16) -> u16 { return x1 * x1 }\n\
         fn main() { for i in 0..5 { if square(i as u16) != squares[i] { result = i as u16 + 1 } }\n\
         n = 100000\nn = n / 7 * 3\nif n != 42855 { result = 9 }\n\
         if result == 0 { result = 0x600D }\nwhile true {} }",
    );
}

/// The NMI handler runs once a frame, and `main` sees what it changes.
#[test]
fn nmi_handler() {
    let source = std::fs::read_to_string(repo("crates/ghoul/tests/programs/nes_start.ghoul")).unwrap();
    let source = source.replacen("prg_roms: 1", "prg_roms: 2", 1);
    let Output { bytes: rom, symbols, .. } = build(&source, "nes");
    let at = symbols.iter().find(|s| s.0 == "frames").unwrap().1 as u16;
    assert_eq!((rom[4], rom[5], rom.len()), (2, 1, 16 + 0x8000 + 0x2000));
    let more = build(&source.replacen("chr_roms: 1", "chr_roms: 2", 1), "nes").bytes;
    assert_eq!((more[5], more.len()), (2, 16 + 0x8000 + 0x4000));
    let n = run(&rom, "nes_start.ghoul", |n| n.bus.ppu.frame_count == 30);
    let first = n.peek(at);
    let n = run(&rom, "nes_start.ghoul", |n| n.bus.ppu.frame_count == 40);
    assert_eq!(n.peek(at) - first, 10);
}

/// The bouncing balls, copied to the PPU by OAM DMA from `@ $0200`. Looked at on 2026-12-30: four red
/// balls with white edges on dark blue, two of them just touching.
#[test]
fn bouncing_balls() {
    let rom = program("bounce.ghoul", "nes").bytes;
    let n = run(&rom, "bounce.ghoul", |n| n.bus.ppu.frame_count == 100);
    assert_eq!(fnv64(FNV_START, n.bus.ppu.frame.bytes()), 3154548549308554541);
}
