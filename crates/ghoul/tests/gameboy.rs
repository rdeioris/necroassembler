//! Compiled programs on necro-vm's SM83, with as much of a Game Boy around it as they need. Their pictures were
//! looked at in MAME.

mod common;
#[path = "common/gameboy.rs"]
mod console;

use common::*;
use console::GameBoy;
use necroassembler::Output;

fn at(o: &Output, name: &str) -> u16 {
    o.symbols.iter().find(|s| s.0 == name).unwrap_or_else(|| panic!("no '{name}'")).1 as u16
}

fn passes(source: &str) -> Output {
    let o = build(source, "gameboy");
    let mut m = GameBoy::new(&o.bytes, false);
    m.run(10);
    assert_eq!(m.word(at(&o, "result")), PASS, "{source}");
    o
}

#[test]
fn a_program_runs() {
    let o = passes(
        "let result: u16\nlet n: u32\nconst squares: [u16; 5] = [0, 1, 4, 9, 16]\n\
         fn square(x1: u16) -> u16 { return x1 * x1 }\n\
         fn main() { for i in 0..5 { if square(i as u16) != squares[i] { result = i as u16 + 1 } }\n\
         n = 100000\nn = n / 7 * 3\nif n != 42855 { result = 9 }\n\
         if result == 0 { result = 0x600D }\nwhile true {} }",
    );
    assert_eq!(o.bytes.len(), 0x8000);
}

/// The handler runs once a frame, and `main` sees what it changes.
#[test]
fn vblank_handler() {
    passes(
        "let result: u16\nlet frames: u16\ninterrupt vblank @ $40 { frames += 1 }\n\
         fn main() { *IF = 0\n*IE = 1\nasm { EI }\nfor i in 0..5 { let now = frames\nwhile frames == now {} }\n\
         if frames == 5 { result = 0x600D } else { result = frames }\nwhile true {} }",
    );
}

/// The program switches the banks. The constants in them are as any others.
#[test]
fn banks() {
    let o = passes(
        "cartridge { type: 0x19 }\nconst ROM_BANK: *u8 = $2000\nlet result: u16\n\
         const a1: [u8; 300] in bank(2) = asm { .fill 299,1\n.db 2 }\nconst after1: [u16; 2] in bank(2) = [3, 4]\n\
         const b1: [u8; 16384] in bank(5) = asm { .fill 16384,5 }\n\
         fn sum(from: *u8, n: u16) -> u16 { let s: u16 = 0\nfor i in 0..n { s += from[i] as u16 }\nreturn s }\n\
         fn main() { *ROM_BANK = 2\nlet s = sum(&a1[0], sizeof(a1)) + after1[1]\n*ROM_BANK = 5\n\
         s += sum(&b1[16000], 384)\nif s == 301 + 4 + 1920 { result = 0x600D } else { result = s }\nwhile true {} }",
    );
    // a power of two of them, which the header says
    assert_eq!((o.bytes.len(), o.bytes[0x147], o.bytes[0x148]), (0x20000, 0x19, 2));
    assert_eq!((o.bytes[0x8000], o.bytes[0x812B], o.bytes[0x812C], o.bytes[0x14000]), (1, 2, 3, 5));
}

/// The sample of the guide: a sprite that the pad moves.
#[test]
fn moving_sprite() {
    let o = program("ghost.gameboy.ghoul", "gameboy");
    assert_eq!(&o.bytes[0x134..0x141], b"MOVING SPRITE");
    for color in [false, true] {
        let mut m = GameBoy::new(&o.bytes, color);
        m.run(10);
        let sprite = |m: &GameBoy| m.bytes(0xFE00, 4).to_vec();
        assert_eq!(sprite(&m), [80, 84, 1, 0]);
        assert!(m.bytes(0xFE04, 156).chunks(4).all(|s| s[0] == 0), "the others are over the screen");
        assert!(m.board.vram[..16].iter().chain(&m.board.vram[0x1800..0x1C00]).all(|b| *b == 0));
        assert_eq!(m.board.vram[16..20], [0x3C, 0, 0x7E, 0]);
        m.board.pad = 1;
        m.run(20);
        // what the last frame changed is shown in the next
        assert_eq!(sprite(&m), [80, 93, 1, 0]);
        m.board.pad = 4;
        m.run(30);
        assert_eq!(sprite(&m), [71, 94, 1, 0]);
    }
}
