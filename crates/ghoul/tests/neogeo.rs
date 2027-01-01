//! Compiled programs on necro-vm's Neo Geo, which starts them from necroassembler's own system ROM.

mod common;

use common::*;
use necro_vm::neogeo::{lspc::render, timing::TICKS_PER_FRAME, Model, NeoGeo, Options, Region, Roms};
use necro_vm::{fnv64, Machine, Trace, FNV_START};

fn console(rom: &[u8], model: Model) -> NeoGeo {
    NeoGeo::new(rom, Options { model, region: Region::Us, dips: None }, Roms::default()).unwrap()
}

/// Runs some more frames. Nothing may stop the machine: video memory written too fast would, and the watchdog.
fn frames(m: &mut NeoGeo, n: u64) {
    let (mut t, end) = (Trace::default(), m.cycle() + n * TICKS_PER_FRAME);
    while m.cycle() < end {
        m.tick(&mut t);
        assert!(m.take_stop().is_none() && m.halted().is_none(), "stopped at {:06X}: {:?}", m.cpu.pc, m.halted());
    }
}

/// The first variable is at the start of RAM.
fn result(m: &NeoGeo) -> u16 {
    m.sys.ram.read16(0).swap_bytes()
}

const VBLANK: &str = "interrupt vblank @ $64 {\n*REG_IRQACK = 4\n*REG_DIPSW = 0\nframes += 1\n}\n";

#[test]
fn a_program_runs_and_sees_the_vertical_blank() {
    let rom = build(
        &format!(
            "let result: u16\nlet frames: u16\nconst squares: [u16; 5] = [0, 1, 4, 9, 16]\n{VBLANK}\
             fn square(x: u16) -> u16 {{ return x * x }}\n\
             fn main() {{ for i in 0..5 as u16 {{ if square(i) != squares[i] {{ result = i + 1 }} }}\n\
             asm {{ andi.w #$F8FF,sr }}\nwhile frames < 5 {{}}\nif result == 0 {{ result = 0x600D }}\nwhile true {{}} }}"
        ),
        "neogeo",
    );
    for model in [Model::Aes, Model::Mvs] {
        let mut m = console(&rom.bytes, model);
        frames(&mut m, 30);
        assert_eq!(result(&m), PASS);
    }
}

/// Each ROM has its data, one after the other, and a name there is its place in that ROM.
#[test]
fn data_in_every_rom() {
    let source = "let result: u16\n\
        const a: [u8; 128] in crom = asm { .fill 128 }\nconst b: [u8; 128] in crom = asm { .fill 128,$5A }\n\
        const font: [u8; 64] in srom = asm { .fill 64,$33 }\nconst voice: [u8; 256] in vrom = asm { .fill 256,$77 }\n\
        const driver: [u8; 4] in mrom = [0xF3, 0x18, 0xFE, 0x99]\n\
        fn main() { if &a as u32 == 0 && &b as u32 == 128 && &voice as u32 == 0 { result = 0x600D }\nwhile true {} }";
    let rom = build(source, "neogeo");
    let mut m = console(&rom.bytes, Model::Aes);
    frames(&mut m, 10);
    assert_eq!(result(&m), PASS);
    for part in [&[0x5A_u8; 128][..], &[0x33; 64], &[0x77; 256], &[0xF3, 0x18, 0xFE, 0x99]] {
        assert!(rom.bytes.windows(part.len()).any(|w| w == part), "{:02X}", part[0]);
    }
}

/// The system ROM calls the function that the cartridge names when Start is pressed, and it keeps its hands off
/// the program's registers.
#[test]
fn player_start() {
    let source = format!(
        "let result: u16\nlet frames: u16\nlet started: bool\ncartridge {{ name: \"START\", player_start: go }}\n\
         interrupt vblank @ $64 {{\n*REG_IRQACK = 4\n*REG_DIPSW = 0\nframes += 1\n\
         asm {{\nmovem.l d2-d7/a2-a6,-(sp)\njsr BIOS_SYSTEM_IO\nmovem.l (sp)+,d2-d7/a2-a6\n}}\n}}\n\
         fn go() {{ started = true\n*BIOS_USER_MODE = 2 }}\n\
         fn main() {{\n*BIOS_USER_MODE = 1\nasm {{ andi.w #$F8FF,sr }}\nlet n: u16 = 0\n\
         while !started {{ n += 1 }}\nif n > 100 {{ result = 0x600D }}\nwhile true {{}} }}"
    );
    let rom = build(&source, "neogeo");
    let mut m = console(&rom.bytes, Model::Aes);
    frames(&mut m, 20);
    assert_eq!(result(&m), 0);
    m.input(0, 0x100);
    frames(&mut m, 4);
    assert_eq!(result(&m), PASS);
}

/// The sprite of the guide. Looked at on 2027-01-01, in MAME too: an orange ball with a white spot on dark blue.
#[test]
fn a_sprite_that_the_stick_moves() {
    let rom = program("ball.neogeo.ghoul", "neogeo");
    let mut m = console(&rom.bytes, Model::Aes);
    frames(&mut m, 30);
    let rgb = render::picture(m.sys.lspc.frame_buffer.bytes());
    dump("ball", 320, 224, &rgb);
    assert_eq!(fnv64(FNV_START, &rgb), 8152070333453922541);
    let x = rom.symbols.iter().find(|s| s.0 == "x").unwrap().1 as usize & 0xFFFF;
    assert_eq!(m.sys.ram.read16(x).swap_bytes(), 152);
    m.input(0, 8); // right
    frames(&mut m, 10);
    assert_eq!(m.sys.ram.read16(x).swap_bytes(), 172);
}
