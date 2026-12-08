//! Shared by the integration tests: assembling the repo's PlayStation and Mega Drive sources with
//! necro.

#![allow(dead_code)]

pub mod snapshots;

use necro_vm::psx::Psx;
use necroassembler::assembler_for;
use necroassembler::source::StdFs;
use std::path::{Path, PathBuf};

/// Where the test programs write 600Dh, or the number of the check that failed.
pub const RESULT: usize = 0x1F_0000;
pub const PASS: u32 = 0x600D;

pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// Assembles a repo source for the `psx` target: a PS-X EXE.
pub fn assemble(path: &str) -> Vec<u8> {
    assemble_for("psx", path)
}

/// Assembles a repo source for `target` (`psx`: a PS-X EXE; `genesis`: a cartridge ROM).
pub fn assemble_for(target: &str, path: &str) -> Vec<u8> {
    let full = repo(path);
    let src = std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{path}: {e}"));
    let fs = StdFs { include_paths: vec![full.parent().unwrap().to_path_buf()] };
    let asm = assembler_for(target, &fs).unwrap();
    match asm.assemble_source(&full.to_string_lossy(), &src) {
        Ok(o) => o.bytes,
        Err(f) => panic!(
            "{path} does not assemble:\n{}",
            f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n")
        ),
    }
}

pub fn result(p: &Psx) -> u32 {
    p.sys.ram.read32(RESULT)
}

/// The OpenBIOS files, if `tools/bios/build-openbios.sh` has built them.
pub fn openbios() -> Option<necro_vm::psx::Bios> {
    let rom = std::fs::read(repo("build/bios/openbios.bin")).ok()?;
    let sym = std::fs::read_to_string(repo("build/bios/openbios.sym")).unwrap_or_default();
    Some(necro_vm::psx::Bios { rom, symbols: necro_vm::psx::symbols::Symbols::parse(&sym) })
}
