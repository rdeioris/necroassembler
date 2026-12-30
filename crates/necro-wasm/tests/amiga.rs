//! The Amiga's plain-Rust side of the playground: the stand-in Kickstart it builds and the
//! listing's runtime addresses. The test links the crate natively (its `wasm_bindgen` items
//! link, they are only not called), so it reaches `amiga.rs` through `necro_wasm`.

use necro_vm::amiga::hunks::Hunks;
use necro_wasm::{amiga_rom, runtime_addresses};
use necroassembler::source::{MemoryFs, StdFs};
use necroassembler::{assembler_for, ListingEntry};
use std::path::{Path, PathBuf};

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// Assembles a repo source for `amiga`: the executable and its listing.
fn assemble(path: &str) -> (Vec<u8>, Vec<ListingEntry>) {
    let full = repo(path);
    let src = std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{path}: {e}"));
    let fs = StdFs { include_paths: vec![full.parent().unwrap().to_path_buf()] };
    let o = assembler_for("amiga", &fs).unwrap().assemble_source(&full.to_string_lossy(), &src).unwrap();
    (o.bytes, o.listing)
}

#[test]
fn the_rom_is_the_one_the_tests_build() {
    let (exe, _) = assemble("examples/amiga/copper.s");
    let rom = amiga_rom(&exe).unwrap();
    assert_eq!(rom.len(), 256 * 1024);
    assert!(rom.windows(exe.len()).any(|w| w == exe), "the ROM holds the program");
    // as crates/necro-vm/tests/common/amiga.rs's boot_rom builds it, from the file on disk
    let src = std::fs::read_to_string(repo("tests/emulator/support/amiga_boot.s")).unwrap();
    let mut fs = MemoryFs::new();
    fs.insert("program.exe".to_string(), exe.clone());
    let expected = assembler_for("68000", &fs).unwrap().assemble_source("amiga_boot.s", &src).unwrap().bytes;
    assert!(rom == expected, "the ROM differs from the one the tests build");
}

#[test]
fn listing_addresses_are_the_hunks_load_addresses() {
    let (exe, listing) = assemble("tests/emulator/amiga/sections_test.s");
    let entries: Vec<(usize, u32)> = listing.iter().map(|e| (e.section, e.address as u32)).collect();
    let got = runtime_addresses("amiga", &exe, &entries).unwrap();
    assert_eq!(got.len(), listing.len());
    let hunks = Hunks::parse(&exe).unwrap();
    for (e, g) in listing.iter().zip(&got) {
        if e.len > 0 {
            assert_eq!(*g, hunks.runtime(e.section, e.address as u32), "{:?}", e.span);
        }
    }
    let base = runtime_addresses("amiga", &exe, &[(1, 0)]).unwrap()[0];
    assert_eq!(base, Some(hunks.bases[1]), "the second hunk's base");
    assert!(base != Some(0) && base != Some(0x0100_0000));
    assert_eq!(runtime_addresses("genesis", &[], &[(0, 0x200)]), Ok(vec![Some(0x200)]));
    assert_eq!(runtime_addresses("sms", &[], &[(0, 0x38)]), Ok(vec![Some(0x38)]), "every other target as listed");
}
