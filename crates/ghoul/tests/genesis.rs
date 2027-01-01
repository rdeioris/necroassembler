//! Compiled programs on necro-vm's Mega Drive.

mod common;

use common::*;
use necro_vm::genesis::Genesis;
use necro_vm::{fnv64, Machine, Trace, FNV_START};

fn run(rom: &[u8], what: &str, until: impl Fn(&Genesis) -> bool) -> Genesis {
    let mut g = Genesis::new(rom).unwrap();
    let mut t = Trace::default();
    while !until(&g) {
        g.tick(&mut t);
        if let Some(s) = g.take_stop() {
            panic!("{what}: {s:?}");
        }
        assert!(g.halted().is_none(), "{what}: {:?}", g.halted());
        assert!(g.sys.vdp.frame < 100, "{what}: goes on for too long");
    }
    g
}

fn result(g: &Genesis) -> u16 {
    (g.peek(0xFF_0000) as u16) << 8 | g.peek(0xFF_0001) as u16
}

fn passes(source: &str) {
    let g = run(&build(source, "genesis").bytes, source, |g| result(g) != 0);
    assert_eq!(result(&g), PASS, "{source}");
}

#[test]
fn a_program_runs() {
    passes(
        "let result: u16\nlet n: u32\nconst squares: [u16; 5] = [0, 1, 4, 9, 16]\n\
         fn square(x: u16) -> u16 { return x * x }\n\
         fn main() { for i in 0..5 { if square(i as u16) != squares[i] { result = i as u16 + 1 } }\n\
         n = 100000\nn = n / 7 * 3\nif n != 42855 { result = 9 }\n\
         if result == 0 { result = 0x600D }\nwhile true {} }",
    );
}

/// The vblank handler runs once a frame, and `main` sees what it changes.
#[test]
fn vblank_handler() {
    passes(
        "let result: u16\nlet frames: u16\ninterrupt vblank @ $78 { frames += 1 }\n\
         fn main() { if *IO_VERSION & 0x0F != 0 { *TMSS = 0x53454741 }\nlet s = *VDP_CTRL\n\
         *VDP_CTRL = 0x8004\n*VDP_CTRL = 0x8164\nasm { andi.w #$F8FF,sr }\n\
         for i in 0..5 { let now = frames\nwhile frames == now {} }\n\
         if frames == 5 { result = 0x600D } else { result = frames }\nwhile true {} }",
    );
}

#[test]
fn a_data_file_and_a_placed_table() {
    passes(
        "let result: u16\nconst text: [u8; 6] = asm { dc.b \"GHOUL\",0 }\n\
         const table: [u16; 3] @ $1000 = [3, 2, 1]\nlet far: u16 @ $FF8000 = 5\n\
         fn main() { let a = &table[0] as addr\nif text[4] == 76 && table[2] == 1 && far == 5 && a == $1000 as addr {\n\
         result = 0x600D } else { result = 1 }\nwhile true {} }",
    );
}

/// The moving sprite. Looked at on 2026-12-30: a red ball with a black edge and a white spot on dark blue,
/// at 142, 81, which is where 21 moves of 2, 1 from 100, 60 take it.
#[test]
fn moving_sprite() {
    let rom = program("sprite.ghoul", "genesis");
    let g = run(&rom.bytes, "sprite.ghoul", |g| g.sys.vdp.frame == 31);
    let fb = g.sys.vdp.frame_buffer.bytes();
    let level = |w: &[u8], n: u32| (u16::from_be_bytes([w[0], w[1]]) >> n & 7) as u8 * 36;
    let rgb: Vec<u8> = fb.chunks(2).flat_map(|w| [level(w, 0), level(w, 3), level(w, 6)]).collect();
    dump("sprite", 320, 240, &rgb);
    assert_eq!(&rom.bytes[0x150..0x15D], b"MOVING SPRITE");
    assert_eq!(fnv64(FNV_START, fb), 10237796073634289188);
}
