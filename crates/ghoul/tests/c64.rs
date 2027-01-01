//! Compiled programs on necro-vm's Commodore 64.

mod common;

use common::*;
use necro_vm::c64::timing::{VISIBLE_HEIGHT, VISIBLE_WIDTH};
use necro_vm::c64::{Roms, C64};
use necro_vm::{fnv64, Machine, Trace, FNV_START};

fn run(prg: &[u8], what: &str, until: impl Fn(&C64) -> bool) -> C64 {
    let mut m = C64::new(prg, Roms::default()).unwrap();
    let mut t = Trace::default();
    while !until(&m) {
        m.tick(&mut t);
        assert!(m.take_stop().is_none() && m.halted().is_none(), "{what}: stopped at cycle {}", m.cycle());
        assert!(m.bus.vic.frame_count < 200, "{what}: goes on for too long");
    }
    m
}

fn passes(source: &str) {
    let result = |m: &C64| u16::from_le_bytes([m.peek(0xC000), m.peek(0xC001)]);
    let m = run(&build(source, "c64").bytes, source, |m| m.bus.vic.frame_count == 3);
    assert_eq!(result(&m), PASS, "{source}");
}

/// With a table at an address of its own and a variable that starts with a value.
#[test]
fn a_program_runs() {
    passes(
        "let result: u16 @ $C000\nconst table: [u16; 3] @ $3000 = [3, 2, 1]\nlet w: [u16; 4] = [1, 2, 3, 4]\n\
         let last: *u16 = &w[3]\n\
         fn main() { result = 0\nlet a1 = &table[0] as addr\n\
         if table[1] == 2 && a1 == $3000 as addr && *last == 4 { result = 0x600D } else { result = 1 }\nwhile true {} }",
    );
}

/// The program can't run into what has an address of its own.
#[test]
fn a_program_that_runs_into_a_table() {
    let source = "const big: [u8; 300] = asm { .fill 300,1 }\nconst table: [u8; 3] @ $0900 = [3, 2, 1]\n\
                  let n: u8\nfn main() { n = big[n] + table[1]\nwhile true {} }";
    let c = ghoul::compile("t.ghoul", source, "c64", &[], &necroassembler::source::NoFs).ok().unwrap();
    let e = necroassembler::assemble_str(&c.asm, "c64", &necroassembler::source::NoFs).unwrap_err().render();
    assert!(e.contains("the program runs into 'table' at $0900"), "{e}");
}

/// The raster interrupt's bars. Looked at on 2026-12-30: two bars in brown, orange and yellow across the
/// picture and its border, over and under a white "GHOUL ON THE C64", on blue.
#[test]
fn raster_bars() {
    let m = run(&program("raster.ghoul", "c64").bytes, "raster.ghoul", |m| m.bus.vic.frame_count == 60);
    let rgb = m.picture();
    dump("raster", VISIBLE_WIDTH, VISIBLE_HEIGHT, &rgb);
    assert_eq!(fnv64(FNV_START, &rgb), 13024054328293421914);
}
