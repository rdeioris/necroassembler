//! Compiled programs on necro-vm's PlayStation.

mod common;

use common::*;
use necro_vm::psx::{Bios, Psx};
use necro_vm::{fnv64, Machine, Trace, FNV_START};
use necroassembler::Output;

/// The address of a variable or a function in RAM.
fn at(o: &Output, name: &str) -> usize {
    let s = o.symbols.iter().find(|s| s.0 == name).unwrap_or_else(|| panic!("no '{name}'"));
    s.1 as usize & 0x1F_FFFF
}

fn run(mut p: Psx, what: &str, frames: u32, until: impl Fn(&Psx) -> bool) -> Psx {
    let mut t = Trace::default();
    while !until(&p) {
        p.tick(&mut t);
        if let Some(s) = p.take_stop() {
            panic!("{what}: {s:?}");
        }
        assert!(p.cycle() < 560_000 * frames as u64, "{what}: goes on for too long");
    }
    p
}

fn result(p: &Psx, at: usize) -> u16 {
    p.sys.ram.read16(at)
}

fn passes(source: &str) {
    let o = build(source, "psx");
    let at = at(&o, "result");
    let p = Psx::new(&o.bytes, None).unwrap();
    let p = run(p, source, 100, |p| p.cycle() > 1000 && result(p, at) != 0);
    assert_eq!(result(&p, at), PASS, "{source}");
}

/// The exception vector, and how the CPU is told to take interrupts.
const HOOK: &str = "const VECTOR: *u32 = $A0000080\n\
    fn hook(to: addr) { asm { mtc0 $zero,$12 }\n*I_MASK = 0\n*I_STAT = 0\n\
    VECTOR[0] = 0x08000000 | ((to as u32 >> 2) & 0x03FFFFFF)\nVECTOR[1] = 0\n*I_MASK = 1\n\
    asm { li $t0,0x40000401; mtc0 $t0,$12; nop; nop } }\n";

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

/// The handler runs once a frame, and `main` sees what it changes.
#[test]
fn vblank_handler() {
    passes(&format!(
        "{HOOK}let result: u16\nlet frames: u16\n\
         interrupt vblank @ $80000080 {{ *I_STAT = 0\nframes += 1 }}\n\
         fn main() {{ hook(vblank as addr)\n\
         for i in 0..5 {{ let now = frames\nwhile frames == now {{}} }}\n\
         if frames == 5 {{ result = 0x600D }} else {{ result = frames }}\nwhile true {{}} }}"
    ));
}

/// A timer interrupts a loop of GTE commands again and again: none runs twice, or is lost.
#[test]
fn a_handler_between_gte_commands() {
    passes(&format!(
        "{HOOK}let result: u16\nlet ticks: u32\nlet sum: u32\n\
         interrupt tick @ $80000080 {{ *I_STAT = 0\nticks += 1 }}\n\
         fn main() {{ hook(tick as addr)\n*T2_TARGET = 211\n*T2_MODE = 0x58\n*I_MASK = 0x40\n\
         for i in 0..2000 {{\n\
         asm {{\nli $t0,1\nmtc2 $t0,$8\nmtc2 $t0,$9\nmtc2 $zero,$25\nmtc2 $zero,$26\nmtc2 $zero,$27\nnop\nnop\n\
         gpl 0\ngpl 0\ngpl 0\ngpl 0\ngpl 0\ngpl 0\ngpl 0\ngpl 0\nmfc2 $t0,$25\nlw $t1,sum\nnop\naddu $t1,$t1,$t0\nsw $t1,sum\n}}\n}}\n\
         *I_MASK = 0\nif sum == 256000 && ticks > 300 {{ result = 0x600D }} else {{ result = sum as u16\nif sum == 256000 {{ result = ticks as u16 }} }}\nwhile true {{}} }}"
    ));
}

#[test]
fn a_data_file_and_a_placed_variable() {
    passes(
        "let result: u16\nconst text: [u8; 6] = asm { .db \"GHOUL\",0 }\n\
         let fast: [u16; 2] @ $1F800000 = [5, 6]\nlet far: [u16; 20000]\n\
         fn main() { let p = &far[19999]\n*p = 7\n\
         if text[4] == 76 && fast[1] == 6 && far[19999] == 7 && &fast[0] as addr == $1F800000 as addr {\n\
         result = 0x600D } else { result = 1 }\nwhile true {} }",
    );
}

/// The picture on the screen: 320x240 from where the display starts.
fn picture(p: &Psx) -> Vec<u8> {
    let d = p.sys.gpu.display();
    assert!(d.on && (d.width, d.height) == (320, 240), "{d:?}");
    let places = (0..240).flat_map(|y| (0..320).map(move |x| ((d.start.1 + y) * 1024 + d.start.0 + x) as usize * 2));
    let level = |w: u16, n: u32| ((w >> n & 31) * 255 / 31) as u8;
    places.map(|at| p.sys.gpu.vram.read16(at)).flat_map(|w| [level(w, 0), level(w, 5), level(w, 10)]).collect()
}

/// The moving square, with the program started by itself and by OpenBIOS if it is built.
#[test]
fn moving_square() {
    let o = program("square.ghoul", "psx");
    let frames = at(&o, "frames");
    let show = |bios: Option<Bios>| {
        let bios_frames = if bios.is_some() { 1000 } else { 0 };
        let p = Psx::new(&o.bytes, bios).unwrap();
        let shown = |p: &Psx| (!p.bios_mode || p.sideloaded) && p.sys.ram.read32(frames) == 30;
        // what is drawn is shown once the next frame starts
        let p = run(p, "square.ghoul", 40 + bios_frames, |p| p.cycle() > 10_000 && shown(p));
        let until = p.cycle() + 20_000;
        picture(&run(p, "square.ghoul", 41 + bios_frames, |p| p.cycle() >= until))
    };
    let rgb = show(None);
    dump("square", 320, 240, &rgb);
    assert_eq!(fnv64(FNV_START, &rgb), 4738517553173972773);
    let rom = std::fs::read(repo("build/bios/openbios.bin"));
    match rom {
        Ok(_) if cfg!(debug_assertions) => {}
        Ok(rom) => {
            let symbols = std::fs::read_to_string(repo("build/bios/openbios.sym")).unwrap_or_default();
            assert_eq!(show(Some(Bios { rom, symbols: necro_vm::psx::symbols::Symbols::parse(&symbols) })), rgb);
        }
        Err(_) => eprintln!("without OpenBIOS: build/bios/openbios.bin is missing"),
    }
}
