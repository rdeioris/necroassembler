//! Compiled programs on necro-vm's 65816, with as much of a Super Nintendo around it as they need. Their
//! pictures were looked at in MAME.

mod common;
#[path = "common/snes.rs"]
mod console;

use common::*;
use console::Snes;
use necroassembler::Output;

fn at(o: &Output, name: &str) -> u32 {
    o.symbols.iter().find(|s| s.0 == name).unwrap_or_else(|| panic!("no '{name}'")).1 as u32
}

fn passes(source: &str) {
    let o = build(source, "snes");
    let mut m = Snes::new(&o.bytes);
    m.run(8);
    assert_eq!(m.word(at(&o, "result")), PASS, "{source}");
}

#[test]
fn a_program_runs() {
    passes(
        "let result: u16\nlet n: u32\nconst squares: [u16; 5] in far = [0, 1, 4, 9, 16]\n\
         fn square(x1: u16) -> u16 { return x1 * x1 }\n\
         fn main() { for i in 0..5 { if square(i as u16) != squares[i] { result = i as u16 + 1 } }\n\
         n = 100000\nn = n / 7 * 3\nif n != 42855 { result = 9 }\n\
         if result == 0 { result = 0x600D }\nwhile true {} }",
    );
}

/// The NMI handler runs once a frame, and `main` sees what it changes.
#[test]
fn nmi_handler() {
    passes(
        "let result: u16\nlet frames: u16\ninterrupt vblank @ $FFEA { let ignored = *RDNMI\nframes += 1 }\n\
         fn main() { *NMITIMEN = 0x80\nfor i in 0..5 { let now = frames\nwhile frames == now {} }\n\
         if frames == 5 { result = 0x600D } else { result = frames }\nwhile true {} }",
    );
}

/// The sample of the design: a sprite in the middle that the pad moves.
#[test]
fn moving_sprite() {
    let o = program("ghost.ghoul", "snes");
    assert_eq!(&o.bytes[0x7FC0..0x7FD5], b"MOVING SPRITE        ");
    let mut m = Snes::new(&o.bytes);
    m.run(20);
    let sprite = |m: &Snes| m.board.sprites[..4].to_vec();
    assert_eq!(sprite(&m), [120, 100, 0, 0x30]);
    assert!(m.board.sprites[4..512].chunks(4).all(|s| s[1] == 224), "the others are below the screen");
    assert_eq!(m.board.colours[256..264], [0, 0, 0xFF, 0x7F, 0x1F, 0, 0xE0, 3]);
    assert_eq!(m.board.vram[..32], o.bytes[0x8000..0x8020]);
    assert_eq!((m.board.reg(0x2100), m.board.reg(0x212C)), (15, 16));
    m.board.pad = 0x0100;
    m.run(30);
    // what the last frame changed is shown in the next
    assert_eq!(sprite(&m), [129, 100, 0, 0x30]);
    m.board.pad = 0x0200;
    m.run(50);
    assert_eq!(sprite(&m), [111, 100, 0, 0x30]);
}
