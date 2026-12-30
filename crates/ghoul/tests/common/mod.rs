//! Shared by the tests that run compiled programs in necro-vm's machines.

#![allow(dead_code)]

use necroassembler::source::NoFs;
use necroassembler::Output;
use std::path::{Path, PathBuf};

pub const PASS: u16 = 0x600D;

pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// Compiles and assembles a program.
pub fn build(source: &str, target: &str) -> Output {
    let c = ghoul::compile("test.ghoul", source, target, &[], &NoFs).unwrap_or_else(|f| {
        panic!("{}", f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n"))
    });
    necroassembler::assemble_str(&c.asm, target, &NoFs).unwrap_or_else(|f| panic!("{}\n{}", f.render(), c.asm))
}

/// Compiles and assembles one of `tests/programs`.
pub fn program(name: &str, target: &str) -> Output {
    let path = repo("crates/ghoul/tests/programs").join(name);
    build(&std::fs::read_to_string(path).unwrap(), target)
}

/// Writes a picture as `target/ghoul-frames/<name>.ppm` if `NECRO_DUMP_FRAMES` asks for it.
pub fn dump(name: &str, width: usize, height: usize, rgb: &[u8]) {
    if std::env::var("NECRO_DUMP_FRAMES").is_err() {
        return;
    }
    let dir = repo("target/ghoul-frames");
    std::fs::create_dir_all(&dir).unwrap();
    let head = format!("P6\n{width} {height}\n255\n").into_bytes();
    std::fs::write(dir.join(format!("{name}.ppm")), [&head, rgb].concat()).unwrap();
}
