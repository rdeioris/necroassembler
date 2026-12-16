//! The necro-vm command: an instruction trace from the entry point, and a RAM dump.

mod common;

use std::process::Command;

#[test]
fn traces_from_the_entry_and_dumps_ram() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("cpu.exe");
    std::fs::write(&exe, common::assemble("tests/vm/psx/cpu.s")).unwrap();
    let (trace, ram) = (dir.join("trace.txt"), dir.join("ram.bin"));
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm"))
        .args(["trace", exe.to_str().unwrap(), "--cycles", "300000", "--out", trace.to_str().unwrap(), "--ram", ram.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = std::fs::read_to_string(&trace).unwrap();
    let first = text.lines().next().unwrap();
    let (cycle, pc) = first.split_once(' ').unwrap();
    assert!(cycle.parse::<u64>().is_ok());
    assert_eq!(pc, "80010000", "the trace starts at the entry point");
    let ram = std::fs::read(&ram).unwrap();
    assert_eq!(ram.len(), 2 << 20);
    let r = common::RESULT;
    assert_eq!(u32::from_le_bytes(ram[r..r + 4].try_into().unwrap()), common::PASS);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn genesis_traces_from_reset_and_dumps_the_memories() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-genesis-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("cpu.bin");
    std::fs::write(&rom, common::assemble_for("genesis", "tests/vm/genesis/cpu.s")).unwrap();
    let (trace, dump) = (dir.join("pcs.txt"), dir.join("dump"));
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm"))
        .args(["--target", "genesis", rom.to_str().unwrap(), "--frames", "2"])
        .args(["--trace", trace.to_str().unwrap(), "--dump", dump.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = std::fs::read_to_string(&trace).unwrap();
    let mut lines = text.lines();
    let start = lines.next().unwrap().strip_prefix("# first instruction starts at cycle ").unwrap();
    let (cycle, pc) = lines.next().unwrap().split_once(' ').unwrap();
    assert!(start.parse::<u64>().unwrap() < cycle.parse::<u64>().unwrap(), "it starts before it finishes");
    assert!(cycle.parse::<u64>().is_ok());
    let rom = std::fs::read(&rom).unwrap();
    assert_eq!(u32::from_str_radix(pc, 16).unwrap(), u32::from_be_bytes(rom[4..8].try_into().unwrap()), "reset's PC");
    let size = |n: &str| std::fs::metadata(dump.join(n)).unwrap().len();
    assert_eq!(
        [size("ram.bin"), size("vram.bin"), size("cram.bin"), size("vsram.bin"), size("frame.bin")],
        [65536, 65536, 128, 80, 320 * 240 * 2]
    );
    let ram = std::fs::read(dump.join("ram.bin")).unwrap();
    assert_eq!(u16::from_be_bytes([ram[0], ram[1]]) as u32, common::PASS);
    std::fs::remove_dir_all(&dir).ok();
}

/// `--target nes` (and the other 6502 machines) runs the machine's subcommand; an unknown target
/// names them all.
#[test]
fn the_6502_machines_answer_to_target_too() {
    let dir = std::env::temp_dir().join(format!("necro-vm-cli-6502-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("c64.prg");
    std::fs::write(&rom, common::assemble_for("c64", "examples/c64/text.s")).unwrap();
    let ram = dir.join("ram.bin");
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm"))
        .args(["--target", "c64", rom.to_str().unwrap(), "--frames", "1", "--ram", ram.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::metadata(&ram).unwrap().len(), 65536, "the C64's RAM");
    let out = Command::new(env!("CARGO_BIN_EXE_necro-vm")).args(["--target", "snes", "x"]).output().unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("psx, genesis, nes, atari2600, apple2 or c64"), "{err}");
    std::fs::remove_dir_all(&dir).ok();
}
