#[path = "common/amiga.rs"]
mod amiga_common;
use amiga_common::*;

#[test]
fn the_boot_rom_is_256_kb_with_its_reset_vectors_and_the_program_inside() {
    let exe = assemble_amiga("tests/emulator/amiga/cpu_test.s");
    let rom = boot_rom(&exe);
    assert_eq!(rom.len(), 256 * 1024);
    let long = |a: usize| u32::from_be_bytes(rom[a..a + 4].try_into().unwrap());
    assert_eq!(long(0), 0x0008_0000, "SSP: the top of chip RAM");
    assert_eq!(long(4) & 0xFF_0000, 0xFC_0000, "PC in the ROM");
    assert!(rom.windows(exe.len()).any(|w| w == exe), "the executable is included");
}
