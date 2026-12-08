//! Shared by the Amiga integration tests: assembling Amiga sources and the stand-in Kickstart.
#![allow(dead_code)]

use necro_vm::amiga::Amiga;
use necro_vm::{Machine, Trace};
use necroassembler::source::{FileProvider, MemoryFs, StdFs};
use necroassembler::{assembler_for, ListingEntry};
use std::path::{Path, PathBuf};

pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

fn assemble_with(target: &str, name: &str, src: &str, fs: &dyn FileProvider) -> Vec<u8> {
    let asm = assembler_for(target, fs).unwrap();
    match asm.assemble_source(name, src) {
        Ok(o) => o.bytes,
        Err(f) => panic!(
            "{name} does not assemble:\n{}",
            f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n")
        ),
    }
}

/// Assembles a repo source for the `amiga` target: an AmigaOS hunk executable.
pub fn assemble_amiga(path: &str) -> Vec<u8> {
    let full = repo(path);
    let src = std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{path}: {e}"));
    let fs = StdFs { include_paths: vec![full.parent().unwrap().to_path_buf()] };
    assemble_with("amiga", &full.to_string_lossy(), &src, &fs)
}

/// Like `assemble_amiga`, with the assembler's listing too.
pub fn assemble_amiga_listing(path: &str) -> (Vec<u8>, Vec<ListingEntry>) {
    let full = repo(path);
    let src = std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{path}: {e}"));
    let fs = StdFs { include_paths: vec![full.parent().unwrap().to_path_buf()] };
    let asm = assembler_for("amiga", &fs).unwrap();
    match asm.assemble_source(&full.to_string_lossy(), &src) {
        Ok(o) => (o.bytes, o.listing),
        Err(f) => panic!(
            "{path} does not assemble:
{}",
            f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join(
                "
"
            )
        ),
    }
}

/// The stand-in Kickstart (tests/emulator/support/amiga_boot.s) with `exe` inside: 256 KB.
pub fn boot_rom(exe: &[u8]) -> Vec<u8> {
    let src = std::fs::read_to_string(repo("tests/emulator/support/amiga_boot.s")).unwrap();
    let mut fs = MemoryFs::new();
    fs.insert("program.exe".to_string(), exe.to_vec());
    assemble_with("68000", "amiga_boot.s", &src, &fs)
}

/// Assembles `path`, boots it through the ROM and runs `frames` frames (stops on a halt).
pub fn run_frames(path: &str, frames: u64) -> Amiga {
    let mut m = Amiga::new(&boot_rom(&assemble_amiga(path))).unwrap();
    let mut t = Trace::default();
    for _ in 0..frames * necro_vm::amiga::timing::TICKS_PER_FRAME {
        m.tick(&mut t);
        if let Some(h) = m.halted() {
            panic!("{path} halted: {h}");
        }
    }
    m
}
