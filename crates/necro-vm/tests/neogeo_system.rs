//! The Neo Geo's system ROM and board's sound program: the bytes the machine has are what their sources make.
//! After changing a source, write them again:
//!
//!     UPDATE_NEOGEO_ROMS=1 cargo test -p necro-vm --test neogeo_system

mod common;
use common::repo;
use necroassembler::source::StdFs;
use necroassembler::{assembler_for, Output};

fn build(src: &str) -> Output {
    let fs = StdFs { include_paths: vec![repo("tests/emulator/support")] };
    let asm = assembler_for("neogeo", &fs).unwrap();
    let name = repo("tests/emulator/support/rom.s");
    asm.assemble_source(&name.to_string_lossy(), src).unwrap_or_else(|f| {
        panic!("{}", f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n"))
    })
}

fn symbol(o: &Output, name: &str) -> usize {
    o.symbols.iter().find(|s| s.0 == name).unwrap_or_else(|| panic!("no {name}")).1 as usize
}

fn check(file: &str, built: &[u8]) {
    let path = repo("crates/necro-vm/src/neogeo/system").join(file);
    if std::env::var_os("UPDATE_NEOGEO_ROMS").is_some() {
        std::fs::write(&path, built).unwrap();
    }
    assert!(std::fs::read(&path).unwrap() == built, "{file} isn't what its source makes (see this file's top)");
}

#[test]
fn the_system_rom_is_its_sources() {
    let o = build(&std::fs::read_to_string(repo("tests/emulator/support/neogeo_system.s")).unwrap());
    // the program's ROM comes first in what the listing reads
    check("system.bin", &o.listed()[..symbol(&o, "system_end") - 0xC0_0000]);
}

#[test]
fn the_sound_rom_is_its_sources() {
    let o = build(" .mrom\n .z80 \"neogeo_sound.s\"\n");
    let at = |n: usize| u32::from_le_bytes(o.bytes[4 + n * 4..8 + n * 4].try_into().unwrap()) as usize;
    let m = 0x1000 + at(0) + at(1);
    check("sound.bin", &o.bytes[m..m + symbol(&o, "sound_end")]);
}
