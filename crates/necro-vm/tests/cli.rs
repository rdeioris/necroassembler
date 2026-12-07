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
