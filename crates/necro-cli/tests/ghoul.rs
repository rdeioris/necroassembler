//! `necro` on Ghoul programs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A folder of its own for a test's files.
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(dir.join("art")).unwrap();
    dir
}

fn necro(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_necro")).current_dir(dir).args(args).output().unwrap()
}

fn errors(o: &Output) -> String {
    assert!(!o.status.success());
    String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n")
}

const GAME: &str =
    "use \"art/ball.ghoul\"\nlet n: u16\nfn main() {\n    n = SPEED + ball[2] as u16\n    while true {}\n}\n";
const BALL: &str = "const ball: [u8; 4] = asm { incbin \"ball.bin\" }\n";

#[test]
fn a_program_with_its_files() {
    let dir = folder("program");
    std::fs::write(dir.join("game.ghoul"), GAME).unwrap();
    std::fs::write(dir.join("art/ball.ghoul"), BALL).unwrap();
    std::fs::write(dir.join("art/ball.bin"), [0xDE, 0xAD, 0xBE, 0xEF]).unwrap();
    let args = [
        "-t",
        "genesis",
        "-D",
        "SPEED=3",
        "--asm",
        "game.s",
        "--symbols",
        "game.sym",
        "--listing",
        "game.lst",
        "game.ghoul",
    ];
    let o = necro(&dir, &args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
    let text = |name: &str| String::from_utf8(read(name)).unwrap();
    let rom = read("game.bin");
    assert!(rom.windows(4).any(|w| w == [0xDE, 0xAD, 0xBE, 0xEF]));
    assert!(text("game.s").contains("addq.w  #3,"), "{}", text("game.s"));
    assert!(text("game.sym").contains("00FF0000 n\n"), "{}", text("game.sym"));
    assert!(text("game.lst").contains(" <- game.ghoul:4\n"), "{}", text("game.lst"));
    // what it writes is a program for `necro` too
    std::fs::copy(dir.join("game.s"), dir.join("again.s")).unwrap();
    assert!(necro(&dir, &["-t", "genesis", "again.s"]).status.success());
    assert_eq!(read("again.bin"), rom);
}

#[test]
fn errors_in_the_program() {
    let dir = folder("errors");
    std::fs::write(dir.join("bad.ghoul"), "fn main() {\n    let x: u8 = 300\n    while true {}\n}\n").unwrap();
    assert!(errors(&necro(&dir, &["-t", "genesis", "bad.ghoul"])).starts_with("bad.ghoul:2:17: error: "));
    std::fs::write(
        dir.join("block.ghoul"),
        "fn main() {\n    asm {\n        moveq #300,d0\n    }\n    while true {}\n}\n",
    )
    .unwrap();
    let e = errors(&necro(&dir, &["-t", "genesis", "--asm", "block.s", "block.ghoul"]));
    assert!(e.starts_with("block.ghoul:3:") && !e.contains("bug"), "{e}");
    // the assembly is there to look at
    assert!(dir.join("block.s").exists());
}

#[test]
fn wrong_uses() {
    let dir = folder("uses");
    std::fs::write(dir.join("game.ghoul"), "fn main() {\n    while true {}\n}\n").unwrap();
    std::fs::write(dir.join("game.s"), " nop\n").unwrap();
    let e = errors(&necro(&dir, &["-t", "z80", "game.ghoul"]));
    assert_eq!(
        e,
        "necro: Ghoul does not compile for 'z80': it does for genesis, amiga, nes, c64, atari2600, psx, apple2, snes, neogeo, gameboy\n"
    );
    let e = errors(&necro(&dir, &["-t", "genesis", "--asm", "x.s", "game.s"]));
    assert!(e.contains("--asm is for .ghoul programs"), "{e}");
}

#[test]
fn a_program_for_the_playstation() {
    let dir = folder("psx");
    std::fs::write(dir.join("game.ghoul"), "let n: u16\nfn main() {\n    n = 3\n    while true {}\n}\n").unwrap();
    let o = necro(&dir, &["--target", "psx", "--asm", "game.s", "-o", "game.exe", "game.ghoul"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(std::fs::read(dir.join("game.exe")).unwrap().starts_with(b"PS-X EXE"));
    assert!(std::fs::read_to_string(dir.join("game.s")).unwrap().contains("n-gp($gp)"));
}

#[test]
fn a_program_for_the_super_nintendo() {
    let dir = folder("snes");
    let source = "const T: [u8; 2] in far = [1, 2]\nlet n: u8\nfn main() {\n    n = T[1]\n    while true {}\n}\n";
    std::fs::write(dir.join("game.ghoul"), source).unwrap();
    let o = necro(&dir, &["--target", "snes", "--asm", "game.s", "-o", "game.sfc", "game.ghoul"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // two banks, with the header at the end of the first
    let rom = std::fs::read(dir.join("game.sfc")).unwrap();
    assert_eq!((rom.len(), rom[0x7FD5], &rom[0x8000..0x8002]), (0x10000, 0x20, &[1, 2][..]));
    assert!(std::fs::read_to_string(dir.join("game.s")).unwrap().contains("f:T+1"));
}
