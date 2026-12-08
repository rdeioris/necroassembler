//! Amiga programs run through the stand-in Kickstart, checked against what MAME sees.

#[path = "common/amiga.rs"]
mod amiga_common;
use amiga_common::*;
use necro_vm::amiga::Amiga;
use necro_vm::{Machine, Trace};

#[test]
fn cpu_test_relocates_and_writes_what_mame_sees() {
    let m = run_frames("tests/emulator/amiga/cpu_test.s", 30);
    let got: Vec<u8> = (0..16).map(|i| m.sys.chip.read8(0x10000 + i)).collect();
    assert_eq!(got, [0x9A, 0xBC, 0x41, 0x4D, 0x49, 0x47, 0x41, 0x00, 0x12, 0x34, 0x42, 0x01, 0x00, 0x2D, 0x00, 0x06]);
    assert_eq!(m.sys.custom[0x180 / 2], 0x00F0, "COLOR00: green");
}

#[test]
fn the_program_starts_in_user_mode_on_its_own_stack() {
    let mut m = Amiga::new(&boot_rom(&assemble_amiga("tests/emulator/amiga/cpu_test.s"))).unwrap();
    let mut t = Trace::default();
    // the ROM loads the first hunk at $20000 and calls it
    for _ in 0..necro_vm::amiga::timing::TICKS_PER_FRAME * 10 {
        m.tick(&mut t);
        assert_eq!(m.halted(), None);
        // its first instruction (lea RESULT,a5) has started, not the jsr that calls it
        if m.cpu.ird_pc == 0x20000 && m.cpu.opcode().is_some_and(|op| op != 0x4E91) {
            assert_eq!(m.cpu.sr & 0x2000, 0, "user mode");
            assert_eq!(m.cpu.a[7], 0x7EFFC, "USP = $7F000, less jsr's return address");
            return;
        }
    }
    panic!("the program never started");
}
