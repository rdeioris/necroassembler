//! Shared by the tests that run compiled programs in necro-vm's machines.

#![allow(dead_code)]

use necroassembler::source::{FileProvider, NoFs, StdFs};
use necroassembler::Output;
use std::path::{Path, PathBuf};

pub const PASS: u16 = 0x600D;

pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// Compiles and assembles a program.
pub fn build(source: &str, target: &str) -> Output {
    build_as("test.ghoul", source, target, &NoFs)
}

/// The same for a program in a file, which can use others beside it. None of it has a warning.
pub fn build_file(path: &Path, target: &str) -> Output {
    build_as(&path.to_string_lossy(), &std::fs::read_to_string(path).unwrap(), target, &StdFs::default())
}

fn build_as(name: &str, source: &str, target: &str, fs: &dyn FileProvider) -> Output {
    let c = ghoul::compile(name, source, target, &[], fs).unwrap_or_else(|f| {
        panic!("{}", f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n"))
    });
    assert!(name == "test.ghoul" || c.warnings.is_empty(), "{name}: {} warnings", c.warnings.len());
    necroassembler::assemble_str(&c.asm, target, fs).unwrap_or_else(|f| panic!("{}\n{}", f.render(), c.asm))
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

/// The picture on the screen: 320x240 from where the display starts.
pub fn psx_picture(p: &necro_vm::psx::Psx) -> Vec<u8> {
    let d = p.sys.gpu.display();
    assert!(d.on && (d.width, d.height) == (320, 240), "{d:?}");
    let places = (0..240).flat_map(|y| (0..320).map(move |x| ((d.start.1 + y) * 1024 + d.start.0 + x) as usize * 2));
    let level = |w: u16, n: u32| ((w >> n & 31) * 255 / 31) as u8;
    places.map(|at| p.sys.gpu.vram.read16(at)).flat_map(|w| [level(w, 0), level(w, 5), level(w, 10)]).collect()
}
