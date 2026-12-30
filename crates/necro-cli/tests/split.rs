//! `necro --split DIR`: a cartridge's ROMs, one file each.

use std::process::{Command, Output};

fn necro(target: &str, dir: &std::path::Path) -> Output {
    let source = dir.join("game.s");
    std::fs::write(&source, " dc.w $1234\n").unwrap();
    Command::new(env!("CARGO_BIN_EXE_necro"))
        .args(["-t", target, "-o"])
        .arg(dir.join("out"))
        .arg("--listing")
        .arg(dir.join("listing"))
        .arg("--split")
        .arg(dir.join("roms"))
        .arg(source)
        .output()
        .unwrap()
}

#[test]
fn writes_the_rom_files_next_to_the_cartridge() {
    let dir = std::env::temp_dir().join(format!("necro-split-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = necro("mvs", &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut names: Vec<_> =
        std::fs::read_dir(dir.join("roms")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["c1.bin", "c2.bin", "m1.bin", "p1.bin", "s1.bin"]);
    let (neo, p1) = (std::fs::read(dir.join("out")).unwrap(), std::fs::read(dir.join("roms/p1.bin")).unwrap());
    assert_eq!((&neo[..3], &p1[..2], &neo[0x1000..0x1002]), (&b"NEO"[..], &[0x34, 0x12][..], &[0x34, 0x12][..]));
    // the listing shows the bytes as the program has them
    let listing = std::fs::read_to_string(dir.join("listing")).unwrap();
    assert!(listing.contains("000000  12 34 "), "{listing}");

    let out = necro("genesis", &dir);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("'genesis' has no ROM files"));
    std::fs::remove_dir_all(&dir).unwrap();
}
