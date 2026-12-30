//! Compiled programs on necro-vm's Amiga.

#[path = "../../necro-vm/tests/common/amiga.rs"]
mod boot;
mod common;

use common::*;
use necro_vm::amiga::timing::{FRAME_H, FRAME_W, TICKS_PER_FRAME};
use necro_vm::amiga::Amiga;
use necro_vm::{fnv64, Machine, Trace, FNV_START};

fn run(program: &[u8], what: &str, frames: u64) -> Amiga {
    let mut m = Amiga::new(&boot::boot_rom(program)).unwrap();
    let mut t = Trace::default();
    for _ in 0..frames * TICKS_PER_FRAME {
        m.tick(&mut t);
        assert!(m.halted().is_none(), "{what}: {:?}", m.halted());
        if let Some(u) = &m.sys.happened.unmapped {
            panic!("{what} at {:06X}: {u}", m.cpu.instr_pc() & 0xFF_FFFF);
        }
    }
    m
}

/// A result goes where a test can find it: the program is loaded wherever there is room.
#[test]
fn a_program_runs() {
    let source = "let n: u32\nlet w: [u16; 4] = [1, 2, 3, 4]\nconst squares: [u16; 5] = [0, 1, 4, 9, 16]\n\
        let last: *u16 = &w[3]\nlet result: u16 @ $70000\n\
        fn sum(p: *u16, len: u8) -> u32 { let s: u32\ns = 0\nfor i in 0..len { s += p[i] as u32 }\nreturn s }\n\
        fn main() { n = sum(&w[0], 4) * 100000 / 7\nresult = 1\n\
        if n == 142857 && squares[4] == 16 && *last == 4 { result = 0x600D }\nwhile true {} }";
    let m = run(&build(source, "amiga").bytes, source, 3);
    assert_eq!((m.sys.chip.read8(0x7_0000) as u16) << 8 | m.sys.chip.read8(0x7_0001) as u16, PASS);
}

/// The copper's bar, in two frames: it moves a line down each frame. Looked at on 2026-12-30: a green bar
/// across the screen on dark blue, 20 lines lower in the second picture.
#[test]
fn copper_bar() {
    let program = program("copper.ghoul", "amiga").bytes;
    let hashes = [5, 25].map(|frames| {
        let m = run(&program, "copper.ghoul", frames);
        let fb = m.sys.denise.frame.bytes();
        let color = |px: &[u8]| u16::from_le_bytes([px[0], px[1]]);
        let rgb = |c: u16| [(c >> 8 & 15) as u8 * 17, (c >> 4 & 15) as u8 * 17, (c & 15) as u8 * 17];
        let picture: Vec<u8> = fb.chunks(2).flat_map(|px| rgb(color(px))).collect();
        dump(&format!("copper-{frames}"), FRAME_W, FRAME_H, &picture);
        fnv64(FNV_START, fb)
    });
    assert_eq!(hashes, [6142159427002435621, 772933375936055333]);
}
